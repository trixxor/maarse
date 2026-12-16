//! Web client over HTTP and the companion protocol over WebSocket (same port).

use crate::{In, next_id};
use std::io::{self, Cursor, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
use maarse_core::companion::FrameDecoder;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Error as WsError, Message};

/// The web client is built into the program, so there is only one file to run.
const INDEX_HTML: &str = include_str!("../../maarse-client/index.html");
/// maarse-server's dashboard: telemetry and everything passing through.
const SERVER_HTML: &str = include_str!("../../maarse-client/server.html");
/// The web flasher: installs firmware over USB (Web Serial) on blank boards.
const FLASH_HTML: &str = include_str!("../../maarse-client/flash.html");

/// The access key for remote access: read from `<data>/access-key.txt`
/// or created (32 hex characters) the first time.
pub fn access_token(data_dir: &std::path::Path) -> String {
    let p = data_dir.join("access-key.txt");
    if let Ok(bytes) = std::fs::read(&p) {
        let t = String::from_utf8_lossy(&bytes).trim().to_string();
        if t.len() >= 16 && t.bytes().all(|b| b.is_ascii_graphic()) {
            return t;
        }
        // Damaged (a crash can leave zero bytes): it must not be a key.
        let copy = data_dir.join("access-key.damaged");
        let _ = std::fs::rename(&p, &copy);
        eprintln!("The access key in {} was damaged: a new one is made (the old file is {})", p.display(), copy.display());
    }
    use rand_core::RngCore;
    let mut b = [0u8; 16];
    rand_core::OsRng.fill_bytes(&mut b);
    let t: String = b.iter().map(|x| format!("{x:02x}")).collect();
    if let Err(e) = crate::private_file::write(&p, format!("{t}\n").as_bytes(), true) {
        eprintln!("The access key could not be written to {}: {e}", p.display());
    }
    t
}

const MAX_WEB_CONNECTIONS: usize = 64;
const MAX_HTTP_HEAD: usize = 16 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);

struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn spawn(addr: SocketAddr, token: String, data_dir: PathBuf, tx: Sender<In>) -> io::Result<()> {
    let listener = crate::settings::bind(addr)?;
    let token = Arc::new(token);
    crate::clients::init(&data_dir);
    let data_dir = Arc::new(data_dir);
    let active = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if active.load(Ordering::Relaxed) >= MAX_WEB_CONNECTIONS { continue; }
            active.fetch_add(1, Ordering::Relaxed);
            let slot = ConnectionSlot(active.clone());
            let (tx, token, data_dir) = (tx.clone(), token.clone(), data_dir.clone());
            let _ = thread::Builder::new().name("web-client".into()).spawn(move || {
                let _slot = slot;
                handle(stream, &token, &data_dir, tx);
            });
        }
    });
    Ok(())
}

fn local_ip(stream: &TcpStream) -> Option<IpAddr> {
    let local = stream.local_addr().ok()?.ip();
    let peer = stream.peer_addr().ok()?.ip();
    (peer.is_loopback() || peer == local).then_some(local)
}

fn set_deadline(stream: &TcpStream, deadline: Instant) -> io::Result<()> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() { return Err(io::ErrorKind::TimedOut.into()); }
    stream.set_read_timeout(Some(remaining))
}

fn read_head(stream: &mut TcpStream, deadline: Instant) -> io::Result<(Vec<u8>, usize)> {
    let mut request = Vec::with_capacity(1024);
    let mut buffer = [0; 1024];
    while request.len() < MAX_HTTP_HEAD {
        set_deadline(stream, deadline)?;
        let limit = (MAX_HTTP_HEAD - request.len()).min(buffer.len());
        let n = stream.read(&mut buffer[..limit])?;
        if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
        let start = request.len().saturating_sub(3);
        request.extend_from_slice(&buffer[..n]);
        if let Some(end) = request[start..].windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            return Ok((request, start + end + 4));
        }
    }
    Err(io::ErrorKind::InvalidData.into())
}

// Hand the already-read bytes to tungstenite, including any frame bytes read
// together with the handshake. HTTP handlers reuse the same request buffer.
struct UpgradeStream {
    socket: TcpStream,
    prefix: Cursor<Vec<u8>>,
}

impl Read for UpgradeStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.prefix.read(buffer)?;
        if count > 0 { Ok(count) } else { self.socket.read(buffer) }
    }
}

impl Write for UpgradeStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> { self.socket.write(bytes) }
    fn flush(&mut self) -> io::Result<()> { self.socket.flush() }
}

/// CORS for the public feeds. A page on the open internet (the Real network view) that reads this server by its LAN address needs the private-network answer too, or the browser blocks the call.
const PUBLIC_CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Private-Network: true\r\n";

fn handle(mut stream: TcpStream, token: &str, data_dir: &Path, tx: Sender<In>) {
    if stream.set_write_timeout(Some(HTTP_TIMEOUT)).is_err() { return; }
    let Ok((request, end)) = read_head(&mut stream, Instant::now() + HTTP_TIMEOUT) else { return };
    let Ok(head) = std::str::from_utf8(&request[..end]) else { return };
    let mut request_line = head.lines().next().unwrap_or("").split_whitespace();
    let (Some(method), Some(target)) = (request_line.next(), request_line.next()) else { return };
    let path = target.split('?').next().unwrap_or("");
    // War driving writes as well as reads, so it has its own preflight; only maarse-server has it.
    if path.starts_with(crate::wardriving::api::PREFIX) && crate::server_mode() {
        let (method, target) = (method.to_string(), target.to_string());
        return wardriving_http(stream, request, end, &method, &target);
    }
    if method == "OPTIONS" && path.starts_with("/api/public/") {
        return send(&mut stream, "204 No Content", "text/plain", &format!("{PUBLIC_CORS}Access-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Max-Age: 86400\r\n"), b"");
    }
    if method == "GET" && path == "/api/public/network" {
        let (status, body) = if crate::observe::public_enabled() {
            ("200 OK", crate::observe::public_feed())
        } else {
            ("404 Not Found", "{\"error\":\"this host does not share a network feed\"}".to_string())
        };
        return send(&mut stream, status, "application/json", PUBLIC_CORS, body.as_bytes());
    }
    if method == "GET" && path == "/api/public/history" {
        let since = target.split_once('?').map_or("", |(_, q)| q).split('&').find_map(|kv| kv.strip_prefix("since=")).and_then(|v| v.parse().ok()).unwrap_or(0);
        let (status, body) = if PUBLIC_MAP.load(Ordering::Relaxed) && PUBLIC_TRAFFIC.load(Ordering::Relaxed) && crate::public_history::enabled() {
            ("200 OK", crate::public_history::json(since))
        } else {
            ("404 Not Found", "{\"error\":\"this host does not keep a public history\"}".to_string())
        };
        return send(&mut stream, status, "application/json", PUBLIC_CORS, body.as_bytes());
    }
    if method == "GET" && path == "/api/public/traffic" {
        let (status, body) = if PUBLIC_MAP.load(Ordering::Relaxed) && PUBLIC_TRAFFIC.load(Ordering::Relaxed) {
            ("200 OK", crate::debug::public_traffic())
        } else {
            ("404 Not Found", "{\"error\":\"this host does not share public traffic\"}".to_string())
        };
        return send(&mut stream, status, "application/json", PUBLIC_CORS, body.as_bytes());
    }
    if method == "GET" && path == "/api/public/map" {
        return if PUBLIC_MAP.load(Ordering::Relaxed) {
            send(&mut stream, "200 OK", "application/json", PUBLIC_CORS, crate::debug::public_map().as_bytes())
        } else {
            send(&mut stream, "404 Not Found", "application/json", PUBLIC_CORS, "{\"error\":\"this host does not share a public map (--public-map)\"}".as_bytes())
        };
    }
    let upgrade = method == "GET" && header(head, "upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    if crate::server_mode() {
        if upgrade && path == "/meshcore/session" {
            let _ = stream.set_read_timeout(Some(HTTP_TIMEOUT));
            return crate::meshcore_access::session(UpgradeStream { socket: stream, prefix: Cursor::new(request) }, data_dir);
        }
        return server_http(stream, request, end, data_dir, &tx);
    }
    if upgrade {
        if path != "/ws" {
            return reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not found.");
        }
        return websocket(UpgradeStream { socket: stream, prefix: Cursor::new(request) }, token, tx);
    }
    http(stream, request, end, token, data_dir);
}

fn http(mut stream: TcpStream, req: Vec<u8>, head_end: usize, token: &str, data_dir: &Path) {
    let line = String::from_utf8_lossy(&req[..head_end]).into_owned();
    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or("GET").to_string();
    let target = words.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // The Android app for phones nearby: one file, only while sharing is on (see shareapp.rs); no access key.
    if path.starts_with(crate::shareapp::PREFIX) {
        return crate::shareapp::serve(&mut stream, &method, path, data_dir);
    }
    if path.starts_with("/api/") {
        return api(stream, &method, path, query, &line, req, token, data_dir);
    }
    // The offline map: public, read-only data (see docs/map.md), so no access key; fixed names only.
    if crate::map::is_map_path(path) {
        return crate::map::serve(&mut stream, &method, path, query, &line, data_dir);
    }
    if let Some((ctype, body)) = crate::i18n::route(path, data_dir) {
        return send(&mut stream, "200 OK", ctype, "", &body);
    }
    let sw;
    let (status, ctype, body): (&str, &str, &[u8]) = match path {
        "/" | "/index.html" => ("200 OK", "text/html; charset=utf-8", INDEX_HTML.as_bytes()),
        "/flash" | "/flash.html" => ("200 OK", "text/html; charset=utf-8", FLASH_HTML.as_bytes()),
        "/manifest.webmanifest" => ("200 OK", "application/manifest+json", MANIFEST.as_bytes()),
        "/sw.js" => {
            sw = service_worker();
            ("200 OK", "text/javascript; charset=utf-8", sw.as_bytes())
        }
        "/icon.svg" => ("200 OK", "image/svg+xml", ICON_SVG.as_bytes()),
        "/icon-192.png" => ("200 OK", "image/png", ICON_192),
        "/icon-512.png" => ("200 OK", "image/png", ICON_512),
        _ => ("404 Not Found", "text/plain; charset=utf-8", "Not found".as_bytes()),
    };
    send(&mut stream, status, ctype, "", body);
}

// ---------- maarse-server: war driving ----------

const WARDRIVING_CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Private-Network: true\r\nAccess-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\n";
/// A full batch over a poor mobile connection takes longer than other requests.
const WARDRIVING_BODY_TIMEOUT: Duration = Duration::from_secs(30);

/// A request below `/api/public/wardriving/`: no login, any origin.
fn wardriving_http(mut stream: TcpStream, mut request: Vec<u8>, head_end: usize, method: &str, target: &str) {
    use crate::wardriving::api;
    if method == "OPTIONS" {
        let headers = format!("{WARDRIVING_CORS}Access-Control-Max-Age: 86400\r\n");
        return send(&mut stream, "204 No Content", "text/plain", &headers, b"");
    }
    let head = String::from_utf8_lossy(&request[..head_end]).into_owned();
    let Ok(peer) = stream.peer_addr() else { return };
    let forwarded = header_list(&head, "x-forwarded-for");
    let client = api::client_address(peer.ip(), forwarded.as_deref(), api::trusted_proxy());
    let body = if method == "POST" || method == "PATCH" {
        match request_body(&mut stream, &mut request, head_end, api::MAX_BODY, WARDRIVING_BODY_TIMEOUT) {
            Ok(body) => body.to_vec(),
            Err(error) => {
                let status = if error == BODY_TOO_LARGE { "413 Payload Too Large" } else { "400 Bad Request" };
                let (status, content, body) = api::error(status, error);
                send(&mut stream, status, content, WARDRIVING_CORS, &body);
                return discard_rest(stream);
            }
        }
    } else {
        Vec::new()
    };
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let (status, content, body) = api::handle(method, target, header(&head, "authorization"), &body, client, now_ms);
    send(&mut stream, status, content, WARDRIVING_CORS, &body);
}

/// Reads away what a refused sender is still sending (a little, for a short while): closing with unread data
/// resets the connection, and then the sender may never see why it was refused.
fn discard_rest(mut stream: TcpStream) {
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut buffer = [0; 4096];
    let mut left = 1usize << 20;
    while left > 0 && set_deadline(&stream, deadline).is_ok() {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => left = left.saturating_sub(count),
        }
    }
}

// ---------- maarse-server: login and dashboard ----------

/// The war driving page of the dashboard and its settings fields, added to the dashboard's own page.
const WARDRIVING_JS: &str = include_str!("wardriving/dashboard.js");

fn server_page() -> String {
    SERVER_HTML.replacen("</body>", &format!("<script>\n{WARDRIVING_JS}</script>\n</body>"), 1)
}

pub(crate) fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn send(stream: &mut TcpStream, status: &str, ctype: &str, extra: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: strict-origin-when-cross-origin\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

const BODY_TOO_LARGE: &str = "Request body is too large";

fn request_body<'a>(stream: &mut TcpStream, request: &'a mut Vec<u8>, head_end: usize, max: usize, timeout: Duration) -> Result<&'a [u8], &'static str> {
    let head = std::str::from_utf8(&request[..head_end]).map_err(|_| "Invalid headers")?;
    let mut lengths = head.lines().skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then_some(value.trim())
    });
    let len = lengths.next().ok_or("Missing Content-Length")?.parse::<usize>().map_err(|_| "Invalid Content-Length")?;
    if lengths.next().is_some() || header(head, "transfer-encoding").is_some() { return Err("Ambiguous request body"); }
    if len > max { return Err(BODY_TOO_LARGE); }
    let end = head_end + len;
    let deadline = Instant::now() + timeout;
    let mut buffer = [0; 4096];
    while request.len() < end {
        set_deadline(stream, deadline).map_err(|_| "Incomplete request body")?;
        let limit = (end - request.len()).min(buffer.len());
        let count = stream.read(&mut buffer[..limit]).map_err(|_| "Incomplete request body")?;
        if count == 0 { return Err("Incomplete request body"); }
        request.extend_from_slice(&buffer[..count]);
    }
    Ok(&request[head_end..end])
}

/// Notes a read-only token in use: one admin event per address per hour, so a tool that asks often does not fill the log.
fn readonly_note(ip: std::net::IpAddr) {
    use std::collections::HashMap;
    static LAST: std::sync::Mutex<Option<HashMap<std::net::IpAddr, Instant>>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let map = last.get_or_insert_with(HashMap::new);
    if map.get(&ip).is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
        map.insert(ip, Instant::now());
        crate::debug::push("admin", serde_json::json!({"op": "read-only token used", "ip": ip.to_string()}));
    }
}

fn server_http(mut stream: TcpStream, mut req: Vec<u8>, head_end: usize, data_dir: &Path, node_tx: &Sender<In>) {
    let head = String::from_utf8_lossy(&req[..head_end]).into_owned();
    let mut words = head.split_whitespace();
    let method = words.next().unwrap_or("GET").to_string();
    let target = words.next().unwrap_or("/").to_string();
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    let ip = stream.peer_addr().map(|a| a.ip()).unwrap_or(std::net::IpAddr::from([0, 0, 0, 0]));
    let html = "text/html; charset=utf-8";
    let jsn = "application/json; charset=utf-8";
    if path == "/login" && method == "POST" {
        let body = match request_body(&mut stream, &mut req, head_end, 4096, HTTP_TIMEOUT) {
            Ok(body) => body,
            Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
        };
        let text = String::from_utf8_lossy(body);
        let pw = text.split('&').find_map(|kv| kv.strip_prefix("password=")).map(url_decode).unwrap_or_default();
        return match crate::admin::login(data_dir, ip, &pw) {
            Some(tok) => {
                crate::debug::push("admin", serde_json::json!({"op": "login", "ip": ip.to_string()}));
                send(&mut stream, "303 See Other", html, &format!("Location: /\r\nSet-Cookie: {}\r\n", crate::admin::cookie(&tok)), b"")
            }
            None => {
                crate::debug::push("admin", serde_json::json!({"op": "failed login", "ip": ip.to_string()}));
                let msg = if crate::admin::locked(ip) { "Too many wrong passwords: locked for 15 minutes." } else { "Wrong password." };
                let page = crate::admin::LOGIN_HTML.replace("<!--ERR-->", &format!("<div class=\"err\">{msg}</div>"));
                send(&mut stream, "401 Unauthorized", html, "", page.as_bytes())
            }
        };
    }
    if path == "/login" {
        return send(&mut stream, "200 OK", html, "", crate::admin::LOGIN_HTML.as_bytes());
    }
    if method == "GET" {
        if let Some((ctype, body)) = crate::i18n::route(path, data_dir) {
            return send(&mut stream, "200 OK", ctype, "", &body);
        }
    }
    let Some(session) = crate::admin::session(&head) else {
        // A read-only token (Authorization: Bearer ...) may GET the listed paths and nothing else: no login, no
        // writing, no settings. Used by the MCP; see docs/guides/mcp-server.md.
        if let Some(token) = header(&head, "authorization").and_then(|v| v.strip_prefix("Bearer ")) {
            if !crate::admin::readonly_token_ok(data_dir, token.trim()) {
                return send(&mut stream, "401 Unauthorized", jsn, "", b"{\"error\":\"bad token\"}");
            }
            if method != "GET" || !crate::admin::READONLY_PATHS.contains(&path) {
                return send(&mut stream, "403 Forbidden", jsn, "", b"{\"error\":\"a read-only token cannot do that\"}");
            }
            readonly_note(ip);
            let since = query.split('&').find_map(|kv| kv.strip_prefix("since=")).and_then(|v| v.parse().ok()).unwrap_or(0);
            return match path {
                "/api/telemetry" => send(&mut stream, "200 OK", jsn, "", crate::debug::telemetry().as_bytes()),
                "/api/debug/snapshot" => send(&mut stream, "200 OK", jsn, "", crate::debug::snapshot().as_bytes()),
                "/api/debug/events" => send(&mut stream, "200 OK", jsn, "", crate::debug::events_json(since).as_bytes()),
                "/api/debug/log" => send(&mut stream, "200 OK", "application/x-ndjson", "", &crate::debug::journal_bytes()),
                "/api/service/status" => send(&mut stream, "200 OK", jsn, "", crate::service::status_json(data_dir).as_bytes()),
                _ => send(&mut stream, "200 OK", jsn, "", crate::service::log_json(since).as_bytes()),
            };
        }
        if path.starts_with("/api/") {
            return send(&mut stream, "401 Unauthorized", jsn, "", b"{\"error\":\"login required\"}");
        }
        return send(&mut stream, "303 See Other", html, "Location: /login\r\n", b"");
    };
    match (method.as_str(), path) {
        ("GET", "/logout") => {
            crate::admin::logout(&session);
            send(&mut stream, "303 See Other", html, "Location: /login\r\nSet-Cookie: maarse_session=; Max-Age=0; Path=/\r\n", b"")
        }
        ("GET", "/") | ("GET", "/index.html") => send(&mut stream, "200 OK", html, "", server_page().as_bytes()),
        // The war driving contributors (the dashboard's War driving tab).
        ("GET", "/api/wardriving/contributors") => {
            let (status, content, body) = crate::wardriving::api::admin("GET", path, b"");
            send(&mut stream, status, content, "", &body)
        }
        ("POST", "/api/wardriving/contributor") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", jsn, "", b"{\"error\":\"Wrong origin.\"}");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 4096, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return send(&mut stream, "400 Bad Request", jsn, "", serde_json::json!({"error": error}).to_string().as_bytes()),
            };
            let (status, content, answer) = crate::wardriving::api::admin("POST", path, body);
            if status.starts_with("200") {
                let request: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
                let op = format!("war driving: {} {}", request["action"].as_str().unwrap_or("?"), request["id"].as_str().unwrap_or("?"));
                crate::debug::push("admin", serde_json::json!({"op": op, "ip": ip.to_string()}));
            }
            send(&mut stream, status, content, "", &answer)
        }
        // The read-only token for tools that only look (the MCP): status, make a new one (shown once), remove it.
        ("GET", "/api/readonly-token") => {
            let body = serde_json::json!({"exists": crate::admin::readonly_exists(data_dir)}).to_string();
            send(&mut stream, "200 OK", jsn, "", body.as_bytes())
        }
        ("POST", "/api/readonly-token") | ("POST", "/api/readonly-token/revoke") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", jsn, "", b"{\"error\":\"wrong origin\"}");
            }
            if path.ends_with("/revoke") {
                crate::admin::revoke_readonly_token(data_dir);
                crate::debug::push("admin", serde_json::json!({"op": "read-only token removed", "ip": ip.to_string()}));
                return send(&mut stream, "200 OK", jsn, "", b"{\"exists\":false}");
            }
            match crate::admin::create_readonly_token(data_dir) {
                Ok(token) => {
                    crate::debug::push("admin", serde_json::json!({"op": "read-only token made", "ip": ip.to_string()}));
                    send(&mut stream, "200 OK", jsn, "", serde_json::json!({"exists": true, "token": token}).to_string().as_bytes())
                }
                Err(e) => send(&mut stream, "500 Internal Server Error", jsn, "", serde_json::json!({"error": e.to_string()}).to_string().as_bytes()),
            }
        }
        ("GET", "/icon.svg") => send(&mut stream, "200 OK", "image/svg+xml", "", ICON_SVG.as_bytes()),
        ("GET", "/api/debug/snapshot") => send(&mut stream, "200 OK", jsn, "", crate::debug::snapshot().as_bytes()),
        ("GET", "/api/debug/log") => send(&mut stream, "200 OK", "application/x-ndjson", "Content-Disposition: attachment; filename=\"maarse-traffic.jsonl\"
", &crate::debug::journal_bytes()),
        ("GET", "/api/telemetry") => send(&mut stream, "200 OK", jsn, "", crate::debug::telemetry().as_bytes()),
        ("GET", "/api/debug/events") => {
            let since = query.split('&').find_map(|kv| kv.strip_prefix("since=")).and_then(|v| v.parse().ok()).unwrap_or(0);
            send(&mut stream, "200 OK", jsn, "", crate::debug::events_json(since).as_bytes())
        }
        ("GET", "/api/service/log") => {
            let since = query.split('&').find_map(|kv| kv.strip_prefix("since=")).and_then(|v| v.parse().ok()).unwrap_or(0);
            send(&mut stream, "200 OK", jsn, "", crate::service::log_json(since).as_bytes())
        }
        ("GET", "/api/service/status") => send(&mut stream, "200 OK", jsn, "", crate::service::status_json(data_dir).as_bytes()),
        // Replaced by the Connections page of the dashboard.
        ("GET", "/meshcore-access") => send(&mut stream, "303 See Other", html, "Location: /\r\n", b""),
        ("GET", "/api/meshcore") => {
            let grants = match crate::meshcore_access::grants(data_dir) {
                Ok(grants) => grants,
                Err(_) => return reply(&mut stream, "500 Internal Server Error", jsn, "{\"error\":\"Could not read MeshCore grants.\"}"),
            };
            let body = serde_json::json!({"gateway": crate::meshcore_gateway::status(), "grants": grants});
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body.to_string())
        }
        // A person's MeshCore key or export, uploaded by the operator.
        ("POST", "/api/meshcore/import") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|origin| origin != format!("http://{host}") && origin != format!("https://{host}")) {
                return reply(&mut stream, "403 Forbidden", jsn, "{\"error\":\"Wrong origin.\"}");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 2 * crate::meshcore_import::MAX_BYTES, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", jsn, &serde_json::json!({"error": error}).to_string()),
            };
            let request: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
            let (Some(person), Some(data)) = (request["person"].as_str(), request["data"].as_str()) else {
                return reply(&mut stream, "400 Bad Request", jsn, "{\"error\":\"Send JSON with person and data.\"}");
            };
            match crate::meshcore_access::import_identity(data_dir, person, data) {
                Ok(answer) => {
                    if answer["imported"].is_object() {
                        crate::debug::push("admin", serde_json::json!({"op": "MeshCore identity imported", "person": person, "ip": ip.to_string()}));
                    }
                    reply(&mut stream, "200 OK", jsn, &answer.to_string())
                }
                Err(error) => reply(&mut stream, "400 Bad Request", jsn, &serde_json::json!({"error": error.to_string()}).to_string()),
            }
        }
        ("POST", "/api/meshcore/grant") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|origin| origin != format!("http://{host}") && origin != format!("https://{host}")) {
                return reply(&mut stream, "403 Forbidden", "application/json; charset=utf-8", "{\"error\":\"Wrong origin.\"}");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 512, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &serde_json::json!({"error": error}).to_string()),
            };
            let Ok(request) = serde_json::from_slice::<serde_json::Value>(body) else {
                return reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", "{\"error\":\"Send JSON with person and allowed.\"}");
            };
            let (Some(person), Some(allowed)) = (request["person"].as_str(), request["allowed"].as_bool()) else {
                return reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", "{\"error\":\"Send JSON with person and allowed.\"}");
            };
            match crate::meshcore_access::set_grant(data_dir, person, allowed) {
                Ok(()) => {
                    let grants = crate::meshcore_access::grants(data_dir).unwrap_or_default();
                    reply(&mut stream, "200 OK", "application/json; charset=utf-8", &serde_json::json!({"grants": grants}).to_string())
                }
                Err(err) if err.kind() == std::io::ErrorKind::InvalidInput => {
                    reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &serde_json::json!({"error": err.to_string()}).to_string())
                }
                Err(_) => reply(&mut stream, "500 Internal Server Error", jsn, "{\"error\":\"Could not save MeshCore grants.\"}"),
            }
        }
        ("GET", "/api/settings") => send(&mut stream, "200 OK", jsn, "", crate::settings::status_json(data_dir).as_bytes()),
        // Is this node sharing pages? Only a repeater, relay or anchor does (a client does not); --no-pages switches it off.
        ("GET", "/api/pages/status") => {
            let state = crate::node::pages_state();
            let name = ["unknown", "sharing", "needs_role", "off"][state.min(3) as usize];
            let body = serde_json::json!({"state": name, "index": crate::pagefiles::read(data_dir, "index.mu").is_ok()});
            send(&mut stream, "200 OK", jsn, "", body.to_string().as_bytes())
        }
        // The page server's files (the dashboard's Pages tab).
        ("GET", "/api/pages/files") => send(&mut stream, "200 OK", jsn, "", crate::pagefiles::list(data_dir).to_string().as_bytes()),
        ("GET", "/api/pages/file") => {
            let rel = url_decode(query.split('&').find_map(|kv| kv.strip_prefix("path=")).unwrap_or(""));
            match crate::pagefiles::read(data_dir, &rel) {
                Ok(d) => send(&mut stream, "200 OK", "application/octet-stream", "", &d),
                Err(e) => send(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "", e.as_bytes()),
            }
        }
        ("PUT", "/api/pages/file") | ("DELETE", "/api/pages/file") | ("POST", "/api/pages/mkdir") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "", b"wrong origin");
            }
            let rel = url_decode(query.split('&').find_map(|kv| kv.strip_prefix("path=")).unwrap_or(""));
            let result = match method.as_str() {
                "PUT" => {
                    let body = match request_body(&mut stream, &mut req, head_end, crate::pagefiles::MAX_FILE, Duration::from_secs(30)) {
                        Ok(body) => body,
                        Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
                    };
                    crate::pagefiles::write(data_dir, &rel, body)
                }
                "DELETE" => crate::pagefiles::delete(data_dir, &rel),
                _ => crate::pagefiles::mkdir(data_dir, &rel),
            };
            match result {
                Ok(()) => {
                    crate::debug::push("admin", serde_json::json!({"op": format!("pages: {method} {rel}"), "ip": ip.to_string()}));
                    send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", b"ok")
                }
                Err(e) => send(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "", e.as_bytes()),
            }
        }
        // Force a fresh announce on every link (the dashboard's Backbone tab), e.g. after a change or to test reach.
        ("POST", "/api/announce") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "", b"wrong origin");
            }
            let _ = node_tx.send(In::AnnounceNow);
            crate::debug::push("admin", serde_json::json!({"op": "announce now", "ip": ip.to_string()}));
            send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", b"Announce sent on every link")
        }
        ("POST", "/api/forget-node") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "", b"wrong origin");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 4096, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
            let addr = v["addr"].as_str().unwrap_or("");
            if addr.len() != 32 || !addr.bytes().all(|b| b.is_ascii_hexdigit()) {
                return send(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "", b"not a node address");
            }
            let _ = node_tx.send(In::ForgetNode(addr.to_ascii_lowercase()));
            crate::debug::push("admin", serde_json::json!({"op": format!("node removed: {addr}"), "ip": ip.to_string()}));
            send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", b"Removed")
        }
        ("GET", "/api/guard") => {
            let devices: serde_json::Value = serde_json::from_str(&crate::links::devices_json()).unwrap_or_default();
            let body = serde_json::json!({"guard": crate::guard::json(), "links": devices["devices"]});
            send(&mut stream, "200 OK", jsn, "", body.to_string().as_bytes())
        }
        ("POST", "/api/guard") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "", b"wrong origin");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 4096, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
            let target = v["target"].as_str().unwrap_or("").trim().to_string();
            let result: Result<String, String> = match v["op"].as_str().unwrap_or("") {
                "block" => crate::guard::block(&target).map(|_| format!("{target} blocked")),
                "unblock" => Ok(if crate::guard::unblock(&target) { format!("{target} unblocked") } else { format!("{target} was not blocked") }),
                op @ ("disconnect" | "disconnect_block") => match v["id"].as_u64().and_then(|i| crate::links::disconnect(i as u32).map(|ip| (i, ip))) {
                    Some((i, ip)) if op == "disconnect_block" => crate::guard::block(&ip.to_string()).map(|_| format!("link {i} closed and {ip} blocked")),
                    Some((i, ip)) => Ok(format!("link {i} to {ip} closed")),
                    None => Err("no such TCP link (or it cannot be closed)".into()),
                },
                _ => Err("unknown operation".into()),
            };
            match result {
                Ok(m) => {
                    crate::debug::push("admin", serde_json::json!({"op": m, "ip": ip.to_string()}));
                    send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", m.as_bytes())
                }
                Err(e) => send(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "", e.as_bytes()),
            }
        }
        ("POST", "/api/settings") | ("POST", "/api/admin/password") => {
            // Same-origin only (the session cookie is SameSite=Strict too).
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "", b"wrong origin");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 64 * 1024, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            let text = String::from_utf8_lossy(body);
            if path == "/api/admin/password" {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                let (old, new) = (v["old"].as_str().unwrap_or(""), v["new"].as_str().unwrap_or(""));
                if !crate::admin::check_password(data_dir, old) {
                    std::thread::sleep(Duration::from_secs(1));
                    return send(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "", b"The current password is wrong.");
                }
                if new.chars().count() < 10 {
                    return send(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "", b"The new password needs at least 10 characters.");
                }
                return match crate::admin::set_password(data_dir, new) {
                    Ok(()) => {
                        let _ = std::fs::remove_file(data_dir.join("admin-password.txt"));
                        crate::debug::push("admin", serde_json::json!({"op": "password changed", "ip": ip.to_string()}));
                        send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", b"Password changed.")
                    }
                    Err(e) => send(&mut stream, "500 Internal Server Error", "text/plain; charset=utf-8", "", e.to_string().as_bytes()),
                };
            }
            match crate::settings::save(data_dir, &text) {
                Ok(()) => {
                    crate::debug::push("admin", serde_json::json!({"op": "settings saved, restarting", "ip": ip.to_string()}));
                    send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", b"Saved. Restarting ...");
                    drop(stream);
                    thread::sleep(Duration::from_millis(400));
                    crate::settings::restart();
                }
                Err(e) => send(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "", e.as_bytes()),
            }
        }
        ("GET", "/api/meshcore/gateway") => {
            send(&mut stream, "200 OK", jsn, "", crate::meshcore_gateway::config_json(data_dir).to_string().as_bytes())
        }
        ("POST", "/api/meshcore/gateway/pairing") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", jsn, "", b"{\"error\":\"Wrong origin.\"}");
            }
            match crate::meshcore_gateway::create_pairing(data_dir) {
                Ok((code, expires)) => {
                    crate::debug::push("admin", serde_json::json!({"op": "gateway pairing code created", "ip": ip.to_string()}));
                    send(&mut stream, "200 OK", jsn, "", serde_json::json!({"code": code, "expires": expires}).to_string().as_bytes())
                }
                Err(error) => send(&mut stream, "400 Bad Request", jsn, "", serde_json::json!({"error": error}).to_string().as_bytes()),
            }
        }
        ("POST", "/api/meshcore/gateway/token") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", jsn, "", b"{\"error\":\"Wrong origin.\"}");
            }
            match crate::meshcore_gateway::create_token(data_dir) {
                Ok(token) => send(&mut stream, "200 OK", jsn, "", serde_json::json!({"token": token}).to_string().as_bytes()),
                Err(error) => send(&mut stream, "500 Internal Server Error", jsn, "", serde_json::json!({"error": error}).to_string().as_bytes()),
            }
        }
        ("POST", "/api/meshcore/gateway") => {
            let host = header(&head, "host").unwrap_or("");
            if header(&head, "origin").is_some_and(|o| o != format!("http://{host}") && o != format!("https://{host}")) {
                return send(&mut stream, "403 Forbidden", jsn, "", b"{\"error\":\"Wrong origin.\"}");
            }
            let body = match request_body(&mut stream, &mut req, head_end, 64 * 1024, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return send(&mut stream, "400 Bad Request", jsn, "", serde_json::json!({"error": error}).to_string().as_bytes()),
            };
            let Ok(update) = serde_json::from_slice::<serde_json::Value>(body) else {
                return send(&mut stream, "400 Bad Request", jsn, "", b"{\"error\":\"Send the gateway settings as JSON.\"}");
            };
            match crate::meshcore_gateway::save_config(data_dir, &update) {
                Ok(()) => {
                    crate::debug::push("admin", serde_json::json!({"op": "gateway settings saved, restarting", "ip": ip.to_string()}));
                    send(&mut stream, "200 OK", "text/plain; charset=utf-8", "", b"Saved. Restarting ...");
                    drop(stream);
                    thread::sleep(Duration::from_millis(400));
                    crate::settings::restart();
                }
                Err(error) => send(&mut stream, "400 Bad Request", jsn, "", serde_json::json!({"error": error}).to_string().as_bytes()),
            }
        }
        (_, p) if p.starts_with("/api/firmware") => {
            let body: Vec<u8> = if method == "POST" {
                match request_body(&mut stream, &mut req, head_end, 3 * 1024 * 1024 + 1024, HTTP_TIMEOUT) {
                    Ok(body) => body.to_vec(),
                    Err(error) => return send(&mut stream, "400 Bad Request", jsn, "", serde_json::json!({"error": error}).to_string().as_bytes()),
                }
            } else {
                Vec::new()
            };
            match crate::fwupdate::api(&method, p, query, &body) {
                Some((status, json)) => send(&mut stream, status, jsn, "", json.as_bytes()),
                None => send(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "", b"Not found"),
            }
        }
        _ => send(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "", b"Not found"),
    }
}

// ---------- settings (/api/…) ----------

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// Every value of a header that may occur more than once, in order, joined with commas.
fn header_list(head: &str, name: &str) -> Option<String> {
    let values: Vec<&str> = head
        .split("\r\n")
        .skip(1)
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
        })
        .collect();
    (!values.is_empty()).then(|| values.join(","))
}

fn reply(stream: &mut TcpStream, status: &str, ctype: &str, body: &str) {
    send(stream, status, ctype,
        "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n",
        body.as_bytes());
}

#[allow(clippy::too_many_arguments)]
fn api(mut stream: TcpStream, method: &str, path: &str, query: &str, head: &str, mut req: Vec<u8>, token: &str, data_dir: &Path) {
    let head_end = head.len();
    let provided = bearer(header(head, "authorization")).or_else(|| legacy_token(query));
    let ok = allowed(provided, header(head, "host"), header(head, "origin"), local_ip(&stream), stream.peer_addr().ok().map(|a| a.ip()), token);
    if method == "OPTIONS" {
        return reply(&mut stream, "204 No Content", "text/plain", "");
    }
    // A new device has no key yet: it proves itself with the pairing code (clients.rs).
    if method == "POST" && path == "/api/clients/enroll" {
        let body = match request_body(&mut stream, &mut req, head_end, 1024, HTTP_TIMEOUT) {
            Ok(body) => body,
            Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
        };
        let v: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::Value::Null);
        let code = v.get("code").and_then(|c| c.as_str()).unwrap_or("");
        let name = v.get("name").and_then(|c| c.as_str()).unwrap_or("");
        return match crate::clients::enroll(code, name) {
            Ok((id, key)) => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &format!("{{\"id\":\"{id}\",\"key\":\"{key}\"}}")),
            Err(crate::clients::EnrollError::BadCode) => reply(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "The code is wrong or has run out"),
            Err(crate::clients::EnrollError::Full) => reply(&mut stream, "409 Conflict", "text/plain; charset=utf-8", "This computer already has as many devices as it allows"),
        };
    }
    if !ok {
        return reply(&mut stream, "403 Forbidden", "text/plain; charset=utf-8", "Access key missing or wrong");
    }
    let restart_soon = |mut stream: TcpStream| {
        reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "ok");
        drop(stream);
        thread::sleep(Duration::from_millis(300));
        crate::settings::restart();
    };
    match (method, path) {
        ("GET", "/api/settings") => {
            let body = crate::settings::status_json(data_dir);
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body)
        }
        ("POST", "/api/settings") => {
            let body = match request_body(&mut stream, &mut req, head_end, 64 * 1024, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            let text = String::from_utf8_lossy(body);
            match crate::settings::save(data_dir, &text) {
                Ok(()) => restart_soon(stream),
                Err(e) => reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", &e),
            }
        }
        ("POST", "/api/restart") => restart_soon(stream),
        ("GET", "/api/share/app") => {
            let port = stream.local_addr().map_or(0, |a| a.port());
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::shareapp::status_json(data_dir, port))
        }
        ("POST", "/api/share/app") => {
            let body = match request_body(&mut stream, &mut req, head_end, 1024, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            let on = serde_json::from_slice::<serde_json::Value>(body).ok().and_then(|v| v.get("on").and_then(|o| o.as_bool())).unwrap_or(false);
            match crate::shareapp::set(data_dir, on) {
                Ok(()) => {
                    let port = stream.local_addr().map_or(0, |a| a.port());
                    reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::shareapp::status_json(data_dir, port))
                }
                Err(e) => reply(&mut stream, "409 Conflict", "text/plain; charset=utf-8", &e),
            }
        }
        ("GET", "/api/service/status") => {
            let body = crate::service::status_json(data_dir);
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body)
        }
        ("GET", "/api/service/log") => {
            let since = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("since="))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let body = crate::service::log_json(since);
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body)
        }
        ("POST", "/api/service/restart") => restart_soon(stream),
        ("POST", "/api/service/stop") => {
            reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "ok");
            drop(stream);
            thread::sleep(Duration::from_millis(300));
            crate::service::stop();
        }
        ("POST", "/api/service/update") if crate::settings::launcher() => {
            reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "ok");
            drop(stream);
            thread::sleep(Duration::from_millis(300));
            crate::service::update();
        }
        // Linked devices: the master's encrypted backup (node/person.rs), and
        // a backup to restore from (the code goes over the WebSocket).
        ("GET", "/api/account-backup") => match std::fs::read(data_dir.join(crate::node::BACKUP_FILE)) {
            Ok(b) => send(&mut stream, "200 OK", "application/octet-stream", "Content-Disposition: attachment; filename=\"maarse-account.maarse\"\r\n", &b),
            Err(_) => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "No backup has been made"),
        },
        ("POST", "/api/account-restore") => {
            let body = match request_body(&mut stream, &mut req, head_end, 4096, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            match std::fs::write(data_dir.join(crate::node::RESTORE_FILE), body) {
                Ok(()) => reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "ok"),
                Err(e) => reply(&mut stream, "500 Internal Server Error", "text/plain; charset=utf-8", &e.to_string()),
            }
        }
        // The Traffic view (debug.rs): events since a number, the tables, and the whole journal to save.
        ("GET", "/api/debug/events") => {
            let since = query.split('&').find_map(|kv| kv.strip_prefix("since=")).and_then(|v| v.parse().ok()).unwrap_or(0);
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::debug::events_json(since))
        }
        ("GET", "/api/debug/snapshot") => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::debug::snapshot()),
        ("GET", "/api/debug/log") => send(
            &mut stream,
            "200 OK",
            "application/x-ndjson",
            "Content-Disposition: attachment; filename=\"maarse-traffic.jsonl\"\r\n",
            &crate::debug::journal_bytes(),
        ),
        // Approved devices (clients.rs): the list, a pairing code for a new one, removing one.
        ("GET", "/api/clients") => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::clients::list_json()),
        // The MeshCore gateway of this host (Settings > MeshCore gateway): a Wi-Fi radio that reaches MeshCore for us.
        ("GET", "/api/meshcore/gateway") => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::meshcore_gateway::config_json(data_dir).to_string()),
        ("GET", "/api/meshcore/gateway/status") => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::meshcore_gateway::status().to_string()),
        ("POST", "/api/meshcore/gateway/pairing") => match crate::meshcore_gateway::create_pairing(data_dir) {
            Ok((code, expires)) => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &serde_json::json!({"code": code, "expires": expires}).to_string()),
            Err(error) => reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &serde_json::json!({"error": error}).to_string()),
        },
        ("POST", "/api/meshcore/gateway/token") => match crate::meshcore_gateway::create_token(data_dir) {
            Ok(token) => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &serde_json::json!({"token": token}).to_string()),
            Err(error) => reply(&mut stream, "500 Internal Server Error", "application/json; charset=utf-8", &serde_json::json!({"error": error}).to_string()),
        },
        ("POST", "/api/meshcore/gateway") => {
            let body = match request_body(&mut stream, &mut req, head_end, 64 * 1024, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &serde_json::json!({"error": error}).to_string()),
            };
            let Ok(update) = serde_json::from_slice::<serde_json::Value>(body) else {
                return reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", "{\"error\":\"Send the gateway settings as JSON.\"}");
            };
            match crate::meshcore_gateway::save_config(data_dir, &update) {
                Ok(()) => {
                    reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "Saved. Restarting ...");
                    thread::sleep(Duration::from_millis(400));
                    crate::settings::restart();
                }
                Err(error) => reply(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &serde_json::json!({"error": error}).to_string()),
            }
        }
        // APRS stations heard (the map layer). Read only; the gateway sends nothing because of it.
        ("GET", "/api/aprs/stations") => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::aprs::stations_json()),
        // This host's page files (Settings > Share pages). A client-role node does not share them: see /api/pages/status.
        ("GET", "/api/pages/status") => {
            let name = ["unknown", "sharing", "needs_role", "off"][crate::node::pages_state().min(3) as usize];
            let body = serde_json::json!({"state": name, "index": crate::pagefiles::read(data_dir, "index.mu").is_ok()});
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body.to_string())
        }
        ("GET", "/api/pages/files") => reply(&mut stream, "200 OK", "application/json; charset=utf-8", &crate::pagefiles::list(data_dir).to_string()),
        ("GET", "/api/pages/file") => {
            let rel = url_decode(query.split('&').find_map(|kv| kv.strip_prefix("path=")).unwrap_or(""));
            match crate::pagefiles::read(data_dir, &rel) {
                Ok(d) => send(&mut stream, "200 OK", "application/octet-stream", "", &d),
                Err(e) => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", e),
            }
        }
        // A file received from a contact (kept in <data>/files), for the history: the clients ask for it by
        // conversation and file name, because the history keeps only the name.
        ("GET", "/api/files/received") => {
            let get = |key: &str| url_decode(query.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('='))).unwrap_or(""));
            let (conv, name, mime) = (get("conv"), get("name"), get("mime"));
            if conv.len() < 8 || !conv.is_char_boundary(8) || !conv[..8].chars().all(|c| c.is_ascii_hexdigit()) {
                return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "Which conversation?");
            }
            let stored = format!("{}-{}", conv[..8].to_ascii_lowercase(), crate::node::safe_name(name.as_bytes()));
            match std::fs::read(data_dir.join("files").join(stored)) {
                Ok(d) => {
                    // Only types a screen shows without running anything are shown; the rest is a download.
                    let shown = matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "audio/ogg" | "audio/mpeg" | "audio/mp4" | "audio/webm" | "audio/wav" | "video/mp4" | "video/webm");
                    let (ctype, extra) = if shown { (mime.as_str(), "Content-Security-Policy: sandbox; default-src 'none'\r\n") } else { ("application/octet-stream", "Content-Security-Policy: sandbox\r\nContent-Disposition: attachment\r\n") };
                    send(&mut stream, "200 OK", ctype, extra, &d)
                }
                Err(_) => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "The file is not on this host"),
            }
        }
        ("PUT", "/api/pages/file") | ("DELETE", "/api/pages/file") | ("POST", "/api/pages/mkdir") => {
            let rel = url_decode(query.split('&').find_map(|kv| kv.strip_prefix("path=")).unwrap_or(""));
            let result = match method {
                "PUT" => {
                    let body = match request_body(&mut stream, &mut req, head_end, crate::pagefiles::MAX_FILE, Duration::from_secs(30)) {
                        Ok(body) => body,
                        Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
                    };
                    crate::pagefiles::write(data_dir, &rel, body)
                }
                "DELETE" => crate::pagefiles::delete(data_dir, &rel),
                _ => crate::pagefiles::mkdir(data_dir, &rel),
            };
            match result {
                Ok(()) => reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "ok"),
                Err(e) => reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", &e),
            }
        }
        ("POST", "/api/clients/pair") => {
            let (code, expires) = crate::clients::new_code();
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &format!("{{\"code\":\"{code}\",\"expires\":{expires}}}"))
        }
        ("POST", "/api/clients/remove") => {
            let id = query.split('&').find_map(|kv| kv.strip_prefix("id=")).unwrap_or("");
            if crate::clients::remove(id) {
                reply(&mut stream, "200 OK", "text/plain; charset=utf-8", "ok")
            } else {
                reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "No such device")
            }
        }
        ("GET", "/api/radios") => {
            let body = crate::links::radios_json();
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body)
        }
        ("GET", "/api/devices") => {
            let body = crate::links::devices_json();
            reply(&mut stream, "200 OK", "application/json; charset=utf-8", &body)
        }
        // Firmware updates of the attached nodes (src/fwupdate.rs).
        (_, p) if p.starts_with("/api/firmware") => {
            let body: Vec<u8> = if method == "POST" {
                match request_body(&mut stream, &mut req, head_end, 3 * 1024 * 1024 + 1024, HTTP_TIMEOUT) {
                    Ok(body) => body.to_vec(),
                    Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
                }
            } else {
                Vec::new()
            };
            match crate::fwupdate::api(method, p, query, &body) {
                Some((status, json)) => reply(&mut stream, status, "application/json; charset=utf-8", &json),
                None => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not found"),
            }
        }
        // The offline map of Denmark: status, download, delete (src/map.rs). The tiles themselves are at /map/.
        (_, p) if p.starts_with("/api/map/") => {
            let body: Vec<u8> = if method == "POST" {
                match request_body(&mut stream, &mut req, head_end, 256 * 1024, HTTP_TIMEOUT) {
                    Ok(body) => body.to_vec(),
                    Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
                }
            } else {
                Vec::new()
            };
            match crate::map::api(method, p, query, &body) {
                Some((status, json)) => reply(&mut stream, status, "application/json; charset=utf-8", &json),
                None => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not found"),
            }
        }
        // Sensor nodes: history, designer help (src/sensors.rs).
        // Games between contacts (games.rs).
        ("POST", "/api/games") => {
            let body = match request_body(&mut stream, &mut req, head_end, 4 * 1024, HTTP_TIMEOUT) {
                Ok(body) => body,
                Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
            };
            let (status, json) = crate::games::api(data_dir, body);
            reply(&mut stream, status, "application/json; charset=utf-8", &json)
        }
        (_, p) if p.starts_with("/api/sensors") => {
            let body: Vec<u8> = if matches!(method, "POST" | "PUT") {
                match request_body(&mut stream, &mut req, head_end, 256 * 1024, HTTP_TIMEOUT) {
                    Ok(body) => body.to_vec(),
                    Err(error) => return reply(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", error),
                }
            } else {
                Vec::new()
            };
            match crate::sensors::api(method, p, query, &body) {
                Some((status, json)) => reply(&mut stream, status, "application/json; charset=utf-8", &json),
                None => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not found"),
            }
        }
        _ => reply(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not found"),
    }
}

// ---------- PWA: manifest, service worker and icons ----------

const MANIFEST: &str = include_str!("../../maarse-client/manifest.webmanifest");
const SW_JS: &str = include_str!("../../maarse-client/sw.js");
const ICON_SVG: &str = include_str!("../../maarse-client/icon.svg");
const ICON_192: &[u8] = include_bytes!("../../maarse-client/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../../maarse-client/icon-512.png");

/// The service worker gets a cache version derived from the contents of the built-in files.
/// That way the browser discovers a new client by itself when maarse-host is updated.
fn service_worker() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a
    for part in [INDEX_HTML.as_bytes(), crate::i18n::SCRIPT.as_bytes(), MANIFEST.as_bytes(), SW_JS.as_bytes(), ICON_SVG.as_bytes(), ICON_192, ICON_512] {
        for &b in part {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    SW_JS.replacen("\"maarse-v1\"", &format!("\"maarse-{h:016x}\""), 1)
}

/// Who may control the node over WebSocket?
///
/// * From this computer (loopback or its own IP) and from a page with the same host: yes, as
///   before. The Origin check prevents a web site you visit from sending
///   messages in your name via localhost.
/// * Remote clients must supply the access key. Native clients use a bearer
///   header and browsers offer a credential with the WebSocket subprotocol.
///
/// Backbone mode and `--require-key` apply the same policy to loopback.
pub static REQUIRE_KEY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `--trust-ingress`: the Home Assistant Supervisor (172.30.32.2) is let in without the access key. It has
/// already asked the person to log in to Home Assistant (the add-on's side menu entry).
pub static TRUST_INGRESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const INGRESS_PEER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(172, 30, 32, 2));
/// Temporary migration switch for clients that send the key in the request URL.
pub static ALLOW_LEGACY_WEB_TOKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `--public-map`: serve `/api/public/map` to everyone.
pub static PUBLIC_MAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `--public-traffic`: collect and publish aggregate traffic counts.
pub static PUBLIC_TRAFFIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn bearer(header: Option<&str>) -> Option<&str> {
    header?.strip_prefix("Bearer ")
}

fn legacy_token(query: &str) -> Option<&str> {
    if !ALLOW_LEGACY_WEB_TOKEN.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    query.split('&').find_map(|parameter| parameter.strip_prefix("token="))
}

fn allowed(given: Option<&str>, host: Option<&str>, origin: Option<&str>, local: Option<IpAddr>, peer: Option<IpAddr>, token: &str) -> bool {
    if TRUST_INGRESS.load(Ordering::Relaxed) && peer == Some(INGRESS_PEER) {
        return true;
    }
    if !token.is_empty() && given.is_some_and(|given| ct_eq(given.as_bytes(), token.as_bytes())) {
        return true;
    }
    // A device approved by pairing has its own key (see clients.rs).
    if given.is_some_and(crate::clients::verify) {
        return true;
    }
    let Some(local) = local else { return false };
    let Some(host) = host else { return false };
    local_authority(host, local) && origin.is_none_or(|origin| origin == format!("http://{host}"))
        && !REQUIRE_KEY.load(Ordering::Relaxed)
}

/// Constant-time comparison (the key must not be guessable character by character).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn local_authority(host: &str, local: IpAddr) -> bool {
    let Ok(authority) = host.parse::<tungstenite::http::uri::Authority>() else { return false };
    let name = authority.host();
    (local.is_loopback() && name.eq_ignore_ascii_case("localhost"))
        || name.trim_matches(['[', ']']).parse::<IpAddr>().is_ok_and(|ip| ip == local)
}

type Ws = tungstenite::WebSocket<UpgradeStream>;

/// WebSocket handshake with access check (see [`allowed`]).
fn accept(stream: UpgradeStream, token: &str) -> Option<Ws> {
    let peer = stream.socket.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    // Local: loopback, or the same machine via its own network address
    // (e.g. a browser on the PC opening http://<the-pc's-ip>:8080/).
    let local = local_ip(&stream.socket);
    let peer_ip = stream.socket.peer_addr().ok().map(|a| a.ip());
    #[allow(clippy::result_large_err)] // the signature is given by tungstenite
    let check = |req: &Request, mut resp: Response| -> Result<Response, ErrorResponse> {
        let origin = req.headers().get("origin").and_then(|v| v.to_str().ok()).unwrap_or("-");
        let h = req.headers();
        let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok());
        let protocols = get("sec-websocket-protocol").unwrap_or("");
        let offered = |name| protocols.split(',').any(|p| p.trim() == name);
        let app_protocol = offered("maarse");
        let provided = bearer(get("authorization"))
            .or_else(|| {
                if app_protocol {
                    protocols.split(',').find_map(|p| p.trim().strip_prefix("maarse-key."))
                } else {
                    None
                }
            })
            .or_else(|| legacy_token(req.uri().query().unwrap_or("")));
        if allowed(provided, get("host"), get("origin"), local, peer_ip, token) {
            if app_protocol {
                resp.headers_mut().insert("sec-websocket-protocol", tungstenite::http::HeaderValue::from_static("maarse"));
            }
            if local.is_none() {
                println!("[web] client connected from {peer} (origin {origin}, {})", req.uri().path());
            }
            Ok(resp)
        } else {
            let has = provided.is_some();
            println!("[web] rejected {peer} (origin {origin}, {})", if has { "wrong key" } else { "no key" });
            let mut r = ErrorResponse::new(Some("Access key missing or wrong".into()));
            *r.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
            Err(r)
        }
    };
    let config = tungstenite::protocol::WebSocketConfig {
        max_message_size: Some(64 * 1024), max_frame_size: Some(64 * 1024),
        ..Default::default()
    };
    let ws = tungstenite::accept_hdr_with_config(stream, check, Some(config)).ok()?;
    let _ = ws.get_ref().socket.set_read_timeout(Some(Duration::from_millis(30)));
    Some(ws)
}

fn websocket(stream: UpgradeStream, token: &str, tx: Sender<In>) {
    let Some(mut ws) = accept(stream, token) else { return };
    let id = next_id();
    let (ctx, crx) = channel::<Vec<u8>>();
    if tx.send(In::ClientUp { id, tx: ctx }).is_err() {
        return;
    }
    let mut dec = FrameDecoder::new();
    'outer: loop {
        match ws.read() {
            Ok(Message::Binary(b)) => {
                dec.push(&b);
                while let Some(f) = dec.next_frame() {
                    if tx
                        .send(In::ClientFrame {
                            id,
                            frame: f.to_vec(),
                        })
                        .is_err()
                    {
                        break 'outer;
                    }
                }
            }
            Ok(Message::Close(frame)) => {
                println!("[web] client {id} closed the socket: {frame:?}");
                break;
            }
            Ok(_) => {}
            Err(WsError::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => {
                println!("[web] client {id} read failed: {e}");
                break;
            }
        }
        while let Ok(frame) = crx.try_recv() {
            if let Err(e) = ws.send(Message::Binary(frame)) {
                println!("[web] client {id} write failed: {e}");
                break 'outer;
            }
        }
    }
    let _ = tx.send(In::ClientDown { id });
}


#[cfg(test)]
mod tests {
    /// Only the Home Assistant Supervisor, and only when asked for, is let in without the key.
    #[test]
    fn the_ingress_peer_is_trusted_only_when_switched_on() {
        use super::*;
        let ip = |s: &str| Some(s.parse::<IpAddr>().unwrap());
        let ask = |peer| allowed(None, Some("172.30.33.7:8080"), Some("http://192.168.1.180:8123"), ip("172.30.33.7"), peer, "secret-secret-secret");
        TRUST_INGRESS.store(false, Ordering::Relaxed);
        assert!(!ask(ip("172.30.32.2")), "off: the Supervisor needs the key too");
        TRUST_INGRESS.store(true, Ordering::Relaxed);
        assert!(ask(ip("172.30.32.2")), "on: the Supervisor is let in");
        assert!(!ask(ip("172.30.32.1")), "the Docker gateway is not the Supervisor");
        assert!(!ask(ip("192.168.1.50")), "a computer on the network still needs the key");
        assert!(!ask(None));
        TRUST_INGRESS.store(false, Ordering::Relaxed);
    }

    use super::*;
    use std::net::TcpListener;

    /// An access key damaged by a crash or the disk (zero bytes, a cut line)
    /// must not become a key: it is set aside and a new one made.
    #[test]
    fn a_damaged_access_key_is_replaced() {
        let dir = std::env::temp_dir().join(format!("maarse-web-key-{}", std::process::id()));
        for damaged in [&[0u8; 33][..], b"0123456789ab", b"                    ", b"0123456789abcdef0123456789ab \x01\x02"] {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("access-key.txt");
            std::fs::write(&file, damaged).unwrap();
            let key = access_token(&dir);
            assert!(key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()), "{damaged:?} gave {key:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), key);
            assert_eq!(std::fs::read(dir.join("access-key.damaged")).unwrap(), damaged, "no copy kept");
            assert_eq!(access_token(&dir), key, "not the same at the next start");
        }
        // A key someone wrote there by hand is theirs.
        std::fs::write(dir.join("access-key.txt"), "my-own-long-access-key\n").unwrap();
        assert_eq!(access_token(&dir), "my-own-long-access-key");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The gateway routes are used by the server dashboard, so they must be
    /// served by `server_http` behind the admin login. They were once placed in
    /// the PC host's `api` only, where the server never routes them.
    #[test]
    fn server_dashboard_serves_gateway_routes() {
        let dir = std::env::temp_dir().join(format!("maarse-web-gateway-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _alone = crate::admin::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::admin::set_password(&dir, "a long test password").unwrap();
        let session = crate::admin::login(&dir, IpAddr::from([127, 0, 0, 1]), "a long test password").unwrap();
        let cookie = format!("Cookie: maarse_session={session}\r\n");

        let config = dashboard_request(&dir, &format!("GET /api/meshcore/gateway HTTP/1.1\r\nHost: localhost\r\n{cookie}\r\n"));
        assert!(config.starts_with("HTTP/1.1 200"), "{config}");
        assert!(config.contains("\"listen\""), "{config}");

        let token = dashboard_request(&dir, &format!(
            "POST /api/meshcore/gateway/token HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\n{cookie}Content-Length: 0\r\n\r\n"
        ));
        assert!(token.starts_with("HTTP/1.1 200"), "{token}");
        assert!(token.contains("\"token\""), "{token}");

        let other_origin = dashboard_request(&dir, &format!(
            "POST /api/meshcore/gateway/token HTTP/1.1\r\nHost: localhost\r\nOrigin: http://evil.example\r\n{cookie}Content-Length: 0\r\n\r\n"
        ));
        assert!(other_origin.starts_with("HTTP/1.1 403"), "{other_origin}");

        // A pairing code needs the gateway name and port to be saved first.
        let pairing = dashboard_request(&dir, &format!(
            "POST /api/meshcore/gateway/pairing HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\n{cookie}Content-Length: 0\r\n\r\n"
        ));
        assert!(pairing.starts_with("HTTP/1.1 400"), "{pairing}");
        assert!(pairing.contains("Save the gateway name and port first"), "{pairing}");
        let pairing_other_origin = dashboard_request(&dir, &format!(
            "POST /api/meshcore/gateway/pairing HTTP/1.1\r\nHost: localhost\r\nOrigin: http://evil.example\r\n{cookie}Content-Length: 0\r\n\r\n"
        ));
        assert!(pairing_other_origin.starts_with("HTTP/1.1 403"), "{pairing_other_origin}");

        let no_login = dashboard_request(&dir, "GET /api/meshcore/gateway HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(no_login.starts_with("HTTP/1.1 401"), "{no_login}");
        std::fs::remove_dir_all(&dir).ok();
    }

    fn dashboard_request(dir: &Path, request: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let request = request.to_string();
        let client = thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        });
        let (mut stream, _) = listener.accept().unwrap();
        let (request, head_end) = read_head(&mut stream, Instant::now() + HTTP_TIMEOUT).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        server_http(stream, request, head_end, dir, &tx);
        client.join().unwrap()
    }

    #[test]
    fn admin_actions_need_a_login() {
        let dir = std::env::temp_dir().join(format!("maarse-web-wardriving-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _alone = crate::admin::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::admin::set_password(&dir, "a long test password").unwrap();
        let session = crate::admin::login(&dir, IpAddr::from([127, 0, 0, 1]), "a long test password").unwrap();
        let cookie = format!("Cookie: maarse_session={session}\r\n");
        crate::wardriving::api::init(&dir, true, 500, None, 60).unwrap();
        let (_, _, made) = crate::wardriving::api::handle(
            "POST", "/api/public/wardriving/contributor", None, br#"{"nickname":"Driver"}"#, IpAddr::from([192, 0, 2, 1]), 1_795_000_000_000,
        );
        let id = serde_json::from_slice::<serde_json::Value>(&made).unwrap()["id"].as_str().unwrap().to_string();
        let list = format!("GET /api/wardriving/contributors HTTP/1.1\r\nHost: localhost\r\n{cookie}\r\n");
        let act = |headers: &str, body: String| {
            dashboard_request(&dir, &format!(
                "POST /api/wardriving/contributor HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len()
            ))
        };
        let own = format!("Origin: http://localhost\r\n{cookie}");
        let block = format!(r#"{{"id":"{id}","action":"block"}}"#);

        let no_login = dashboard_request(&dir, "GET /api/wardriving/contributors HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(no_login.starts_with("HTTP/1.1 401"), "{no_login}");
        let no_login = act("", block.clone());
        assert!(no_login.starts_with("HTTP/1.1 401"), "{no_login}");
        let other_origin = act(&format!("Origin: http://evil.example\r\n{cookie}"), block.clone());
        assert!(other_origin.starts_with("HTTP/1.1 403"), "{other_origin}");
        let listed = dashboard_request(&dir, &list);
        assert!(listed.starts_with("HTTP/1.1 200"), "{listed}");
        assert!(listed.contains(r#""nickname":"Driver""#) && listed.contains(r#""blocked":false"#), "{listed}");
        assert!(!listed.contains("key_hash"), "{listed}");

        assert!(act(&own, block).starts_with("HTTP/1.1 200"));
        assert!(dashboard_request(&dir, &list).contains(r#""blocked":true"#));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"unblock"}}"#)).starts_with("HTTP/1.1 200"));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"rename","nickname":"x"}}"#)).starts_with("HTTP/1.1 400"));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"rename"}}"#)).starts_with("HTTP/1.1 400"));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"rename","nickname":"Walker"}}"#)).starts_with("HTTP/1.1 200"));
        assert!(dashboard_request(&dir, &list).contains(r#""nickname":"Walker""#));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"explode"}}"#)).starts_with("HTTP/1.1 400"));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"delete"}}"#)).starts_with("HTTP/1.1 200"));
        assert!(act(&own, format!(r#"{{"id":"{id}","action":"delete"}}"#)).starts_with("HTTP/1.1 404"));
        assert!(dashboard_request(&dir, &list).contains(r#""contributors":[]"#));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn war_driving_requests_have_their_own_cors_and_body_limit() {
        let ask = |request: &str| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let sent = request.to_string();
            let client = thread::spawn(move || {
                let mut stream = TcpStream::connect(address).unwrap();
                stream.write_all(sent.as_bytes()).unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                response
            });
            let (mut stream, _) = listener.accept().unwrap();
            let (request, head_end) = read_head(&mut stream, Instant::now() + HTTP_TIMEOUT).unwrap();
            let mut words = std::str::from_utf8(&request[..head_end]).unwrap().split_whitespace();
            let (method, target) = (words.next().unwrap().to_string(), words.next().unwrap().to_string());
            wardriving_http(stream, request, head_end, &method, &target);
            client.join().unwrap()
        };
        let preflight = ask("OPTIONS /api/public/wardriving/mine HTTP/1.1\r\nOrigin: https://example.org\r\n\r\n");
        assert!(preflight.starts_with("HTTP/1.1 204"), "{preflight}");
        let large = ask(&format!("POST /api/public/wardriving/points HTTP/1.1\r\nContent-Length: {}\r\n\r\n{{", 128 * 1024 + 1));
        assert!(large.starts_with("HTTP/1.1 413"), "{large}");
        let unsized_body = ask("POST /api/public/wardriving/points HTTP/1.1\r\n\r\n");
        assert!(unsized_body.starts_with("HTTP/1.1 400"), "{unsized_body}");
        for answer in [preflight, large, unsized_body] {
            assert!(answer.contains("Access-Control-Allow-Origin: *\r\n"), "{answer}");
            assert!(answer.contains("Access-Control-Allow-Methods: GET, POST, PATCH, DELETE, OPTIONS\r\n"), "{answer}");
            assert!(answer.contains("Access-Control-Allow-Headers: Authorization, Content-Type\r\n"), "{answer}");
        }
    }

    #[test]
    fn forwarded_headers_are_read_together_so_the_proxys_own_comes_last() {
        let head = "GET / HTTP/1.1\r\nX-Forwarded-For: 1.2.3.4\r\nHost: a\r\nx-forwarded-for: 203.0.113.9\r\n\r\n";
        assert_eq!(header_list(head, "x-forwarded-for").as_deref(), Some("1.2.3.4,203.0.113.9"));
        assert_eq!(header_list(head, "origin"), None);
    }

    #[test]
    fn the_dashboard_has_the_war_driving_page() {
        let page = server_page();
        assert_eq!(page.matches("</body>").count(), 1);
        let script = page.find(WARDRIVING_JS).expect("the war driving script is in the page");
        assert!(script < page.find("</body>").unwrap());
        // The script adds to these; if the page renames one, the script must follow.
        for name in ["const PAGES = ", "const FIELDS = [", "function show(p)", "function table(", "id=\"nav\"", "<main>", "--public-history-hours"] {
            assert!(page[..script].contains(name), "{name}");
        }
    }

    #[test]
    fn tokenless_authorities_identify_the_local_listener() {
        let v4 = "127.0.0.1".parse().unwrap();
        let v6 = "::1".parse().unwrap();
        let lan = "192.0.2.17".parse().unwrap();
        assert!(local_authority("localhost:8080", v4));
        assert!(local_authority("[::1]:8080", v6));
        assert!(local_authority("192.0.2.17:8080", lan));
        assert!(!local_authority("host.example:8080", v4));
        assert!(!local_authority("localhost:8080", lan));
        assert!(!local_authority("192.0.2.18:8080", lan));
    }

    #[test]
    fn request_parsing_preserves_body_and_handles_incomplete_uploads() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client = thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(b"PUT /api/pages/file HTTP/1.1\r\nContent-Length: 5\r\n").unwrap();
            stream.write_all(b"\r\nabc").unwrap();
        });
        let (mut stream, _) = listener.accept().unwrap();
        let (mut request, head_end) = read_head(&mut stream, Instant::now() + HTTP_TIMEOUT).unwrap();
        assert_eq!(request_body(&mut stream, &mut request, head_end, 64, HTTP_TIMEOUT), Err("Incomplete request body"));
        client.join().unwrap();
    }
}
