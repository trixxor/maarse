//! Passing the Android app to phones near this computer, without internet.
//!
//! While sharing is switched on (by the web client page "Share Må:rse with a phone"), one file is served
//! at `/share/app/<token>.apk`: the Android app, found next to the host program (`maarse.apk`) or in
//! `<data>/android/`. No access key is needed for that one path; nothing else is reachable. Sharing
//! switches itself off after 30 minutes, when the page is left, and at restart. A small listener of its own
//! (all addresses, serving only this path) makes the link work although the web client itself listens on
//! the loopback address only.

use sha2::{Digest, Sha256};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Sharing switches itself off after this many seconds.
static TTL_SECS: AtomicU64 = AtomicU64::new(30 * 60);
/// The path prefix of the one served file.
pub const PREFIX: &str = "/share/app/";
const MAX_DOWNLOADS: usize = 6;
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

struct Active {
    token: String,
    expires: Instant,
    generation: u64,
    port: u16,
}

static STATE: Mutex<Option<Active>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static DOWNLOADS: AtomicUsize = AtomicUsize::new(0);

fn state() -> std::sync::MutexGuard<'static, Option<Active>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The app file to share: `maarse.apk` next to the program, else the newest `*.apk` in `<data>/android/`.
pub fn find_apk(exe_dir: Option<&Path>, data_dir: &Path) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let p = dir.join("maarse.apk");
        if p.is_file() { return Some(p); }
    }
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(android_dir(data_dir)).ok()?.flatten() {
        let p = entry.path();
        let is_apk = p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("apk"));
        if !is_apk || !p.is_file() { continue; }
        let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(t, _)| modified > *t) { best = Some((modified, p)); }
    }
    best.map(|(_, p)| p)
}

pub fn android_dir(data_dir: &Path) -> PathBuf { data_dir.join("android") }

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

/// Is sharing on right now (and not expired)? An expired share is switched off here.
fn live_token() -> Option<String> {
    let mut s = state();
    match s.as_ref() {
        Some(a) if Instant::now() < a.expires => Some(a.token.clone()),
        Some(_) => { *s = None; GENERATION.fetch_add(1, Ordering::Relaxed); None }
        None => None,
    }
}

fn random_token() -> String {
    use rand_core::RngCore;
    let mut b = [0u8; 16];
    rand_core::OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Switches sharing on: a new token, 30 minutes. Returns false when there is no app file to share.
pub fn enable(data_dir: &Path, exe_dir: Option<&Path>, port: u16) -> bool {
    if find_apk(exe_dir, data_dir).is_none() { return false; }
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    *state() = Some(Active { token: random_token(), expires: Instant::now() + Duration::from_secs(TTL_SECS.load(Ordering::Relaxed)), generation, port });
    true
}

pub fn disable() {
    let mut s = state();
    if s.take().is_some() {
        GENERATION.fetch_add(1, Ordering::Relaxed);
        crate::settings::report("  Sharing the Android app: switched off", false);
    }
}

/// Starts the listener of its own; it stops by itself when sharing is switched off or replaced.
/// Returns the port. Tries 8088 first so the link is steady, then any free port.
fn start_listener() -> io::Result<u16> {
    let listener = TcpListener::bind(("0.0.0.0", 8088)).or_else(|_| TcpListener::bind(("0.0.0.0", 0)))?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let generation = GENERATION.load(Ordering::Relaxed);
    std::thread::Builder::new().name("share-app".into()).spawn(move || {
        loop {
            if GENERATION.load(Ordering::Relaxed) != generation || live_token().is_none() { return; }
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    std::thread::spawn(move || serve_connection(stream));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(200)),
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    })?;
    Ok(port)
}

/// Reads one request on the share listener and answers it.
fn serve_connection(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 2048];
    let mut len = 0;
    while len < buf.len() {
        match stream.read(&mut buf[len..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => { len += n; if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") { break; } }
        }
    }
    let head = String::from_utf8_lossy(&buf[..len]);
    let mut words = head.lines().next().unwrap_or("").split_whitespace();
    let (Some(method), Some(target)) = (words.next(), words.next()) else { return };
    let path = target.split('?').next().unwrap_or("");
    let Some(data_dir) = DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    serve(&mut stream, method, path, &data_dir);
}

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

pub enum Decision {
    File { path: PathBuf, name: String },
    NotFound,
}

/// What a request for `path` gets. Only `GET /share/app/<the current token>.apk` gets the file, never a
/// name taken from the request.
pub fn decide(method: &str, path: &str, data_dir: &Path, exe_dir: Option<&Path>) -> Decision {
    let Some(rest) = path.strip_prefix(PREFIX) else { return Decision::NotFound };
    let Some(given) = rest.strip_suffix(".apk") else { return Decision::NotFound };
    if method != "GET" { return Decision::NotFound; }
    let Some(token) = live_token() else { return Decision::NotFound };
    if given.len() != token.len() || !given.bytes().zip(token.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)).eq(&0) {
        return Decision::NotFound;
    }
    match find_apk(exe_dir, data_dir) {
        Some(path) => {
            let name = path.file_name().and_then(|n| n.to_str()).filter(|n| n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))).unwrap_or("Maarse.apk").to_string();
            Decision::File { path, name }
        }
        None => Decision::NotFound,
    }
}

/// Answers a request for the shared file (or a plain 404). Used by the share listener and by the web client's own port.
pub fn serve(stream: &mut TcpStream, method: &str, path: &str, data_dir: &Path) {
    let peer = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    match decide(method, path, data_dir, exe_dir().as_deref()) {
        Decision::File { path, name } => {
            let Ok(mut file) = std::fs::File::open(&path) else { return not_found(stream) };
            let size = file.metadata().map(|m| m.len()).unwrap_or(0);
            if DOWNLOADS.fetch_add(1, Ordering::Relaxed) >= MAX_DOWNLOADS {
                DOWNLOADS.fetch_sub(1, Ordering::Relaxed);
                let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nRetry-After: 10\r\nConnection: close\r\n\r\n");
                return;
            }
            let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.android.package-archive\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Length: {size}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n"
            );
            let sent = stream.write_all(head.as_bytes()).and_then(|_| io::copy(&mut file, stream));
            DOWNLOADS.fetch_sub(1, Ordering::Relaxed);
            match sent {
                Ok(n) if n == size => crate::settings::report(format!("  Sharing the Android app: {name} ({}) sent to {peer}", crate::shareapp::size_text(size)), false),
                _ => crate::settings::report(format!("  Sharing the Android app: the download to {peer} did not finish"), false),
            }
        }
        Decision::NotFound => not_found(stream),
    }
}

fn not_found(stream: &mut TcpStream) {
    let body = "Not found";
    let _ = stream.write_all(format!("HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000 { format!("{} MB", (bytes + 500_000) / 1_000_000) } else { format!("{} KB", (bytes + 500) / 1_000) }
}

// ---------- the web client's page ----------

/// `GET /api/share/app`: the state of sharing, for the page.
pub fn status_json(data_dir: &Path, web_port: u16) -> String {
    status_with(data_dir, exe_dir().as_deref(), web_port, &lan_addresses())
}

pub fn status_with(data_dir: &Path, exe_dir: Option<&Path>, web_port: u16, addresses: &[Ipv4Addr]) -> String {
    let apk = find_apk(exe_dir, data_dir);
    let mut v = serde_json::json!({
        "found": apk.is_some(),
        "folder": android_dir(data_dir).display().to_string(),
        "on": false,
    });
    if let Some(p) = &apk {
        v["file"] = p.file_name().map(|n| n.to_string_lossy().into_owned()).into();
        v["size"] = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0).into();
        match signing_fingerprint(p) {
            Some(f) => { v["fingerprint"] = f.into(); v["fingerprint_kind"] = "certificate".into(); }
            None => if let Some(f) = file_sha256(p) { v["fingerprint"] = f.into(); v["fingerprint_kind"] = "file".into(); },
        }
    }
    if let Some(token) = live_token() {
        let (left, port) = state().as_ref().map(|a| (a.expires.saturating_duration_since(Instant::now()).as_secs(), a.port)).unwrap_or((0, web_port));
        v["on"] = true.into();
        v["seconds_left"] = left.into();
        v["links"] = addresses.iter().map(|ip| format!("http://{ip}:{port}{PREFIX}{token}.apk")).collect::<Vec<_>>().into();
    }
    v.to_string()
}

/// `POST /api/share/app`: switch sharing on or off. Returns an error text in plain words.
pub fn set(data_dir: &Path, on: bool) -> Result<(), String> {
    if !on { disable(); return Ok(()); }
    *DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(data_dir.to_path_buf());
    if live_token().is_some() { return Ok(()); }
    if !enable(data_dir, exe_dir().as_deref(), 0) { return Err("There is no Android app file to share yet.".into()); }
    match start_listener() {
        Ok(port) => {
            if let Some(a) = state().as_mut() { a.port = port; }
            crate::settings::report(format!("  Sharing the Android app: switched on, port {port}, off again in {} minutes", TTL_SECS.load(Ordering::Relaxed) / 60), false);
            Ok(())
        }
        Err(e) => { disable(); Err(format!("Sharing could not start: {e}")) }
    }
}

/// One network adapter of this computer, as far as the share links need to know.
#[derive(Debug, Clone, PartialEq)]
pub struct Adapter { pub name: String, pub ips: Vec<Ipv4Addr>, pub has_gateway: bool }

/// Names of adapters that only exist inside this computer (virtual machines, containers, VPNs): a phone cannot reach them.
fn is_virtual_adapter(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    const WORDS: [&str; 21] = [
        "virtualbox", "vboxnet", "host-only", "hyper-v", "vethernet", "wsl", "docker", "veth", "virbr", "vmware", "vmnet",
        "loopback", "tap-", "tap ", "tun", "vpn", "wireguard", "zerotier", "tailscale", "npcap", "pseudo",
    ];
    WORDS.iter().any(|w| n.contains(w))
        || n == "lo" || n.starts_with("br-") || n.starts_with("tap") || n.starts_with("wg") || n.starts_with("utun") || n.starts_with("zt")
}

/// The addresses a phone can reach: adapters with a default gateway, plus the Windows mobile hotspot (192.168.137.x)
/// which has none. Virtual adapters, loopback and link-local addresses are left out.
pub fn reachable_addresses(adapters: &[Adapter]) -> Vec<Ipv4Addr> {
    let mut found: Vec<Ipv4Addr> = Vec::new();
    for a in adapters {
        if is_virtual_adapter(&a.name) { continue; }
        for ip in &a.ips {
            let o = ip.octets();
            let hotspot = o[0] == 192 && o[1] == 168 && o[2] == 137;
            if (a.has_gateway || hotspot) && !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() && !found.contains(ip) {
                found.push(*ip);
            }
        }
    }
    found
}

/// Reads the text of `ipconfig` (English or not: it goes by the layout, and the words "IPv4" and "Gateway" are looked up
/// in the line, with "Standard-gateway" style variants matched by "ateway").
pub fn parse_ipconfig(text: &str) -> Vec<Adapter> {
    let mut out: Vec<Adapter> = Vec::new();
    let mut in_gateway = false;
    for line in text.lines() {
        if line.trim().is_empty() { continue; }
        if !line.starts_with(' ') && line.trim_end().ends_with(':') {
            // "Ethernet adapter Name:" starts a section.
            let header = line.trim_end().trim_end_matches(':');
            let name = header.split_once(" adapter ").map(|(_, n)| n).unwrap_or(header);
            out.push(Adapter { name: name.to_string(), ips: Vec::new(), has_gateway: false });
            in_gateway = false;
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        let (key, value) = match line.split_once(':') { Some((k, v)) => (k, v.trim()), None => ("", line.trim()) };
        let ipv4 = |v: &str| v.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(|w| w.parse::<Ipv4Addr>().ok());
        if line.contains("IPv4") {
            in_gateway = false;
            if let Some(ip) = ipv4(value) { cur.ips.push(ip); }
        } else if key.to_ascii_lowercase().contains("ateway") {
            in_gateway = true;
            if ipv4(value).is_some_and(|g| !g.is_unspecified()) { cur.has_gateway = true; }
        } else if in_gateway && key.is_empty() {
            // The second line of a gateway entry (IPv6 and IPv4 gateways are listed one under the other).
            if ipv4(value).is_some_and(|g| !g.is_unspecified()) { cur.has_gateway = true; }
        } else {
            in_gateway = false;
        }
    }
    out
}

/// Reads `ip -o -4 addr show` (one line per address) and `ip -4 route show default` (which devices have a gateway).
pub fn parse_ip_addr(addr_text: &str, route_text: &str) -> Vec<Adapter> {
    let gateway_devs: Vec<&str> = route_text.lines().filter_map(|l| {
        let w: Vec<&str> = l.split_whitespace().collect();
        w.iter().position(|x| *x == "dev").and_then(|i| w.get(i + 1).copied())
    }).collect();
    let mut out: Vec<Adapter> = Vec::new();
    for line in addr_text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let Some(i) = w.iter().position(|x| *x == "inet") else { continue };
        let (Some(dev), Some(cidr)) = (w.get(1), w.get(i + 1)) else { continue };
        let dev = dev.trim_end_matches(':');
        let Ok(ip) = cidr.split('/').next().unwrap_or("").parse::<Ipv4Addr>() else { continue };
        match out.iter_mut().find(|a| a.name == dev) {
            Some(a) => a.ips.push(ip),
            None => out.push(Adapter { name: dev.to_string(), ips: vec![ip], has_gateway: gateway_devs.contains(&dev) }),
        }
    }
    out
}

/// This computer's IPv4 addresses that a phone on the same network (or on this computer's hotspot) can reach.
pub fn lan_addresses() -> Vec<Ipv4Addr> {
    let adapters = if cfg!(windows) {
        parse_ipconfig(&command_output("ipconfig", &[]))
    } else {
        parse_ip_addr(&command_output("ip", &["-o", "-4", "addr", "show"]), &command_output("ip", &["-4", "route", "show", "default"]))
    };
    let mut found = reachable_addresses(&adapters);
    if found.is_empty() {
        // The system tools gave nothing usable: fall back to the address the system routes outward from.
        if let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if s.connect("192.0.2.1:9").is_ok() {
                if let Ok(SocketAddr::V4(a)) = s.local_addr() {
                    let ip = *a.ip();
                    if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() { found.push(ip); }
                }
            }
        }
    }
    found
}

fn command_output(program: &str, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; cmd.creation_flags(0x0800_0000); }
    cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

fn file_sha256(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Some(hex(&h.finalize()))
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

// ---------- the signing certificate of an APK ----------

/// SHA-256 of the first signer's certificate in the APK Signing Block (scheme v2 or v3): the same value
/// the phone shows, and `apksigner verify --print-certs` prints as "certificate SHA-256 digest".
pub fn signing_fingerprint(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // The end-of-central-directory record is in the last 64 KB.
    let tail = len.min(66_000);
    f.seek(SeekFrom::Start(len - tail)).ok()?;
    let mut t = vec![0u8; tail as usize];
    f.read_exact(&mut t).ok()?;
    let eocd = t.windows(4).rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])?;
    let cd_offset = u32::from_le_bytes(t.get(eocd + 16..eocd + 20)?.try_into().ok()?) as u64;
    if cd_offset < 32 { return None; }
    f.seek(SeekFrom::Start(cd_offset - 24)).ok()?;
    let mut foot = [0u8; 24];
    f.read_exact(&mut foot).ok()?;
    if &foot[8..] != b"APK Sig Block 42" { return None; }
    let size = u64::from_le_bytes(foot[..8].try_into().ok()?);
    if size < 24 || size > 32 << 20 || size + 8 > cd_offset { return None; }
    f.seek(SeekFrom::Start(cd_offset - size - 8)).ok()?;
    let mut block = vec![0u8; (size - 16) as usize + 8];
    f.read_exact(&mut block).ok()?;
    cert_from_block(&block[8..])
}

fn u32le(b: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize) }

/// `pairs`: the id-value pairs of the signing block (without the size fields around them).
fn cert_from_block(pairs: &[u8]) -> Option<String> {
    let mut at = 0;
    while at + 12 <= pairs.len() {
        let len = u64::from_le_bytes(pairs[at..at + 8].try_into().ok()?) as usize;
        let id = u32le(pairs, at + 8)?;
        let value = pairs.get(at + 12..at + 8 + len)?;
        if id == 0x7109871a || id == 0xf05368c0 {
            if let Some(cert) = first_certificate(value) { return Some(hex(&Sha256::digest(cert))); }
        }
        at += 8 + len;
    }
    None
}

/// signers (u32 length) > signer (u32 length) > signed data (u32 length) > digests (u32 length), certificates (u32 length) > certificate (u32 length).
fn first_certificate(value: &[u8]) -> Option<&[u8]> {
    let signers = value.get(4..4 + u32le(value, 0)?)?;
    let signer = signers.get(4..4 + u32le(signers, 0)?)?;
    let signed = signer.get(4..4 + u32le(signer, 0)?)?;
    let digests = u32le(signed, 0)?;
    let certs_at = 4 + digests;
    let certs = signed.get(certs_at + 4..certs_at + 4 + u32le(signed, certs_at)?)?;
    certs.get(4..4 + u32le(certs, 0)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPCONFIG: &str = "Windows IP Configuration\r
\r
Ethernet adapter Ethernet 2:\r
\r
   Connection-specific DNS Suffix  . :\r
   Link-local IPv6 Address . . . . . : fe80::1%7\r
   IPv4 Address. . . . . . . . . . . : 192.168.20.50\r
   Subnet Mask . . . . . . . . . . . : 255.255.255.0\r
   Default Gateway . . . . . . . . . : fe80::2%7\r
                                       192.168.20.1\r
\r
Ethernet adapter VirtualBox Host-Only Network:\r
\r
   IPv4 Address. . . . . . . . . . . : 192.168.56.1\r
   Subnet Mask . . . . . . . . . . . : 255.255.255.0\r
   Default Gateway . . . . . . . . . :\r
\r
Ethernet adapter vEthernet (WSL):\r
\r
   IPv4 Address. . . . . . . . . . . : 172.28.0.1\r
   Default Gateway . . . . . . . . . : 172.28.0.254\r
\r
Wireless LAN adapter Local Area Connection* 2:\r
\r
   IPv4 Address. . . . . . . . . . . : 192.168.137.1\r
   Subnet Mask . . . . . . . . . . . : 255.255.255.0\r
   Default Gateway . . . . . . . . . :\r
\r
Wireless LAN adapter Wi-Fi:\r
\r
   Autoconfiguration IPv4 Address. . : 169.254.3.4\r
   Default Gateway . . . . . . . . . : 192.168.1.1\r
\r
Ethernet adapter Isolated:\r
\r
   IPv4 Address. . . . . . . . . . . : 10.9.9.9\r
   Default Gateway . . . . . . . . . :\r
";

    #[test]
    fn windows_lists_only_reachable_addresses() {
        let ips = reachable_addresses(&parse_ipconfig(IPCONFIG));
        assert_eq!(ips, vec![Ipv4Addr::new(192, 168, 20, 50), Ipv4Addr::new(192, 168, 137, 1)]);
    }

    #[test]
    fn linux_lists_only_reachable_addresses() {
        let addr = "1: lo    inet 127.0.0.1/8 scope host lo\n2: eth0    inet 192.168.1.5/24 brd 192.168.1.255 scope global eth0\n3: docker0    inet 172.17.0.1/16 scope global docker0\n4: wg0    inet 10.8.0.2/24 scope global wg0\n5: virbr0    inet 192.168.122.1/24 scope global virbr0\n";
        let route = "default via 192.168.1.1 dev eth0 proto dhcp metric 100\ndefault dev wg0 scope link\n";
        let ips = reachable_addresses(&parse_ip_addr(addr, route));
        assert_eq!(ips, vec![Ipv4Addr::new(192, 168, 1, 5)]);
    }
    use std::io::{Read as _, Write as _};

    static LOCK: Mutex<()> = Mutex::new(());

    fn dirs(tag: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("maarse-share-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (data, exe) = (base.join("data"), base.join("exe"));
        std::fs::create_dir_all(data.join("android")).unwrap();
        std::fs::create_dir_all(&exe).unwrap();
        (data, exe)
    }

    fn is_file(d: &Decision) -> bool { matches!(d, Decision::File { .. }) }

    #[test]
    fn off_by_default_and_wrong_token_is_404() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (data, exe) = dirs("off");
        std::fs::write(data.join("android/a.apk"), b"apk").unwrap();
        *state() = None;
        let token = "0".repeat(32);
        assert!(!is_file(&decide("GET", &format!("{PREFIX}{token}.apk"), &data, Some(&exe))), "off by default");
        assert!(enable(&data, Some(&exe), 1));
        let real = state().as_ref().unwrap().token.clone();
        assert_eq!(real.len(), 32);
        assert!(is_file(&decide("GET", &format!("{PREFIX}{real}.apk"), &data, Some(&exe))));
        assert!(!is_file(&decide("GET", &format!("{PREFIX}{token}.apk"), &data, Some(&exe))), "wrong token");
        assert!(!is_file(&decide("GET", &format!("{PREFIX}{}.apk", &real[..31]), &data, Some(&exe))), "short token");
        assert!(!is_file(&decide("POST", &format!("{PREFIX}{real}.apk"), &data, Some(&exe))), "only GET");
        disable();
        assert!(!is_file(&decide("GET", &format!("{PREFIX}{real}.apk"), &data, Some(&exe))), "off again");
    }

    #[test]
    fn serves_only_the_one_file_never_a_path_from_the_request() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (data, exe) = dirs("path");
        std::fs::write(data.join("android/a.apk"), b"apk").unwrap();
        std::fs::write(data.join("secret.apk"), b"secret").unwrap();
        *state() = None;
        assert!(enable(&data, Some(&exe), 1));
        let real = state().as_ref().unwrap().token.clone();
        for bad in [
            format!("{PREFIX}../secret.apk"), format!("{PREFIX}{real}/../../secret.apk"), format!("{PREFIX}..%2fsecret.apk"),
            format!("{PREFIX}{real}.apk/x"), format!("/share/{real}.apk"), "/api/settings".to_string(), format!("{PREFIX}a.apk"),
        ] {
            assert!(!is_file(&decide("GET", &bad, &data, Some(&exe))), "{bad}");
        }
        match decide("GET", &format!("{PREFIX}{real}.apk"), &data, Some(&exe)) {
            Decision::File { path, name } => { assert_eq!(path, data.join("android/a.apk")); assert_eq!(name, "a.apk"); }
            Decision::NotFound => panic!("not served"),
        }
        disable();
    }

    #[test]
    fn it_switches_itself_off_after_the_time() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (data, exe) = dirs("ttl");
        std::fs::write(data.join("android/a.apk"), b"apk").unwrap();
        *state() = None;
        TTL_SECS.store(0, Ordering::Relaxed);
        assert!(enable(&data, Some(&exe), 1));
        let real = state().as_ref().unwrap().token.clone();
        assert!(!is_file(&decide("GET", &format!("{PREFIX}{real}.apk"), &data, Some(&exe))), "expired");
        assert!(state().is_none(), "switched off");
        TTL_SECS.store(30 * 60, Ordering::Relaxed);
    }

    #[test]
    fn nothing_to_share_means_it_cannot_be_switched_on() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (data, exe) = dirs("none");
        *state() = None;
        assert!(!enable(&data, Some(&exe), 1));
        assert!(state().is_none());
        let s: serde_json::Value = serde_json::from_str(&status_with(&data, Some(&exe), 1, &[])).unwrap();
        assert_eq!(s["found"], false);
        assert!(s["folder"].as_str().unwrap().ends_with("android"));
    }

    #[test]
    fn the_file_next_to_the_program_wins_then_the_newest_in_the_data_folder() {
        let (data, exe) = dirs("find");
        std::fs::write(data.join("android/old.apk"), b"1").unwrap();
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(data.join("android/new.apk"), b"2").unwrap();
        std::fs::write(data.join("android/readme.txt"), b"3").unwrap();
        assert_eq!(find_apk(Some(&exe), &data), Some(data.join("android/new.apk")));
        std::fs::write(exe.join("maarse.apk"), b"4").unwrap();
        assert_eq!(find_apk(Some(&exe), &data), Some(exe.join("maarse.apk")));
    }

    /// The whole answer over a socket: type, file name, size and bytes.
    #[test]
    fn the_download_has_the_right_headers_and_bytes() {
        let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (data, exe) = dirs("http");
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(data.join("android/Maarse-0.0.1.apk"), &body).unwrap();
        *state() = None;
        assert!(enable(&data, Some(&exe), 1));
        let real = state().as_ref().unwrap().token.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let data2 = data.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).unwrap();
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = head.split_whitespace().nth(1).unwrap().to_string();
                serve(&mut s, "GET", &path, &data2);
            }
        });
        let get = |path: String| {
            let mut c = TcpStream::connect(addr).unwrap();
            c.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
            let mut out = Vec::new();
            c.read_to_end(&mut out).unwrap();
            out
        };
        let ok = get(format!("{PREFIX}{real}.apk"));
        let split = ok.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&ok[..split]).into_owned();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("Content-Type: application/vnd.android.package-archive"), "{head}");
        assert!(head.contains("Content-Disposition: attachment; filename=\"Maarse-0.0.1.apk\""), "{head}");
        assert_eq!(&ok[split..], &body[..]);
        let missing = get(format!("{PREFIX}{}.apk", "f".repeat(32)));
        assert!(String::from_utf8_lossy(&missing).starts_with("HTTP/1.1 404"));
        server.join().unwrap();
        disable();
    }

    /// A signing block built by hand: the fingerprint is the SHA-256 of the certificate bytes.
    #[test]
    fn the_signing_certificate_is_read_from_the_signing_block() {
        let cert = b"fake certificate bytes".to_vec();
        let with_len = |b: &[u8]| { let mut v = (b.len() as u32).to_le_bytes().to_vec(); v.extend_from_slice(b); v };
        let signed = [with_len(b"digests"), with_len(&with_len(&cert)), with_len(b"attrs")].concat();
        let signer = [with_len(&signed), with_len(b"sigs"), with_len(b"pubkey")].concat();
        let v2 = with_len(&with_len(&signer));
        let mut pairs = Vec::new();
        for (id, val) in [(0x42726577u32, b"padding".to_vec()), (0x7109871au32, v2)] {
            pairs.extend_from_slice(&((val.len() + 4) as u64).to_le_bytes());
            pairs.extend_from_slice(&id.to_le_bytes());
            pairs.extend_from_slice(&val);
        }
        let size = pairs.len() as u64 + 24;
        let mut apk = vec![b'P', b'K', 3, 4, 0, 0, 0, 0];
        apk.extend_from_slice(&size.to_le_bytes());
        apk.extend_from_slice(&pairs);
        apk.extend_from_slice(&size.to_le_bytes());
        apk.extend_from_slice(b"APK Sig Block 42");
        let cd = apk.len() as u32;
        apk.extend_from_slice(b"PK\x01\x02central");
        let mut eocd = vec![0x50, 0x4b, 5, 6];
        eocd.extend_from_slice(&[0u8; 12]);
        eocd.extend_from_slice(&cd.to_le_bytes());
        eocd.extend_from_slice(&[0u8; 2]);
        apk.extend_from_slice(&eocd);
        let (data, _) = dirs("sig");
        let p = data.join("android/t.apk");
        std::fs::write(&p, &apk).unwrap();
        assert_eq!(signing_fingerprint(&p), Some(hex(&Sha256::digest(&cert))));
        std::fs::write(&p, b"not an apk at all").unwrap();
        assert_eq!(signing_fingerprint(&p), None);
    }
}
