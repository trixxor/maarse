//! APRS-IS client thread for the APRS gateway. The codec and the gateway
//! rules are in `maarse_hostrules::aprs` (shared with the simulator).
#![allow(dead_code)]

use maarse_core::appdata::{Position, Precision};
use maarse_hostrules::aprs::{Callsign, Gateway, GatewayConfig, Packet, TOCALL, ax25_encode, call_text, parse_tnc2};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

// ---------- the gateway inside the node ----------

/// What the person has set (`--aprs-*`).
#[derive(Clone, Debug)]
pub struct AprsConfig {
    /// APRS-IS server, `host:port`.
    pub is_addr: Option<String>,
    pub call: Callsign,
    /// `None` = receive only.
    pub passcode: Option<u16>,
    pub filter: String,
    pub finest: Precision,
    /// The Må:rse channel APRS messages go into (name, with or without `#`).
    pub channel: Option<String>,
    /// Also use an attached KISS TNC as an APRS port.
    pub kiss: bool,
}

/// Counters the settings page shows. Shared with the client thread.
#[derive(Default, Debug)]
pub struct AprsStatus {
    pub connected: AtomicBool,
    pub last_report_unix: AtomicU64,
    pub reports_out: AtomicU32,
    pub hidden: AtomicU32,
    pub messages_in: AtomicU32,
    pub messages_out: AtomicU32,
}

static STATUS: OnceLock<Arc<AprsStatus>> = OnceLock::new();

/// The status object for the settings page: `null` when the gateway is off.
pub fn status_json() -> String {
    let Some(s) = STATUS.get() else { return "null".into() };
    format!(
        "{{\"connected\":{},\"last_report_unix\":{},\"reports_out\":{},\"hidden\":{},\"messages_in\":{},\"messages_out\":{}}}",
        s.connected.load(Ordering::Relaxed),
        s.last_report_unix.load(Ordering::Relaxed),
        s.reports_out.load(Ordering::Relaxed),
        s.hidden.load(Ordering::Relaxed),
        s.messages_in.load(Ordering::Relaxed),
        s.messages_out.load(Ordering::Relaxed),
    )
}

/// The node's side of the gateway: policy, the APRS-IS queue and the counters.
pub struct Aprs {
    gateway: Gateway,
    cfg: AprsConfig,
    to_is: Option<Sender<String>>,
    /// Taken by [`Aprs::start`].
    pending: Option<(Receiver<String>, Sender<String>, Receiver<String>)>,
    pub status: Arc<AprsStatus>,
    next_id: u32,
    seen: Vec<(String, String, Option<String>)>,
    /// When the last messages to APRS went out (a limit: it is the operator's callsign).
    sent: std::collections::VecDeque<Instant>,
}

/// Most messages to APRS stations per 10 minutes.
const OUT_PER_10_MIN: usize = 20;

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Aprs {
    pub fn new(cfg: AprsConfig) -> Self {
        let mut gcfg = GatewayConfig::new(cfg.call.clone());
        gcfg.finest = cfg.finest;
        let status = Arc::new(AprsStatus::default());
        let _ = STATUS.set(status.clone());
        let (to_is, pending) = if cfg.is_addr.is_some() {
            let (tx_out, rx_out) = channel();
            let (tx_in, rx_in) = channel();
            (Some(tx_out), Some((rx_out, tx_in, rx_in)))
        } else {
            (None, None)
        };
        // `pending` holds (to_aprs receiver, from_aprs sender, from_aprs receiver).
        Aprs { gateway: Gateway::new(gcfg), cfg, to_is, pending, status, next_id: 1, seen: Vec::new(), sent: Default::default() }
    }

    pub fn channel_name(&self) -> Option<&str> {
        self.cfg.channel.as_deref()
    }

    /// Starts the APRS-IS client and the thread that hands received packets to the node.
    pub fn start(&mut self, node: Sender<crate::In>) {
        let Some((to_aprs, from_tx, from_rx)) = self.pending.take() else { return };
        let Some(addr) = self.cfg.is_addr.clone() else { return };
        let ic = AprsIsConfig { addr, call: self.cfg.call.clone(), passcode: self.cfg.passcode, filter: self.cfg.filter.clone(), status: Some(self.status.clone()) };
        std::thread::spawn(move || run_aprs_is(ic, to_aprs, from_tx));
        std::thread::spawn(move || {
            while let Ok(line) = from_rx.recv() {
                if let Some(p) = parse_tnc2(&line)
                    && node.send(crate::In::Aprs(Box::new(p))).is_err()
                {
                    return;
                }
            }
        });
    }

    /// Sends one TNC2 line to every APRS port.
    fn emit(&self, line: String) {
        if self.cfg.kiss
            && let Some((_, info)) = line.split_once(':')
        {
            let frame = ax25_encode(&self.cfg.call, &Callsign::parse(TOCALL).unwrap(), &[Callsign::parse("WIDE1-1").unwrap()], info);
            crate::extra_links::aprs_kiss_send(frame);
        }
        if self.passcode_ok()
            && let Some(tx) = &self.to_is
        {
            let _ = tx.send(line);
        }
    }

    /// Only a station with a passcode may send to APRS-IS. A KISS TNC sends
    /// on the radio, where the operator's licence is the limit.
    fn passcode_ok(&self) -> bool {
        self.cfg.passcode.is_some()
    }

    /// A node's position from its announce. Hidden positions never leave here.
    pub fn position(&mut self, now_ms: u64, addr_hex: &str, name: &str, p: &Position) {
        match self.gateway.position_line(now_ms, unix_now(), addr_hex, name, p) {
            Some(line) => {
                self.status.reports_out.fetch_add(1, Ordering::Relaxed);
                self.status.last_report_unix.store(unix_now(), Ordering::Relaxed);
                self.emit(line);
            }
            None => {
                // Counted: positions finer than the person allows. (Hidden ones and
                // ones held back by the rate limit are not counted.)
                if (p.precision as u8) > (self.cfg.finest as u8) {
                    self.status.hidden.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    /// A packet from APRS. Returns the sender and text when it is a message for us
    /// (and sends the ack the sender asked for).
    pub fn inbound(&mut self, pkt: &Packet) -> Option<(String, String)> {
        let (from, text, ack) = self.gateway.inbound(pkt)?;
        // The same message may arrive over APRS-IS and the TNC: show it once.
        let key = (from.clone(), text.clone(), match &pkt.body {
            maarse_hostrules::aprs::Body::Message { id, .. } => id.clone(),
            _ => None,
        });
        if let Some(a) = ack {
            self.emit(a);
        }
        if self.seen.contains(&key) {
            return None;
        }
        self.seen.push(key);
        if self.seen.len() > 32 {
            self.seen.remove(0);
        }
        self.status.messages_in.fetch_add(1, Ordering::Relaxed);
        Some((from, text))
    }

    /// Channel text that starts with `@CALL ` goes to that APRS station.
    /// Returns true when it was an APRS message.
    pub fn outbound(&mut self, text: &str) -> bool {
        let Some(rest) = text.strip_prefix('@') else { return false };
        let Some((to, body)) = rest.split_once(' ') else { return false };
        let to = to.trim().to_ascii_uppercase();
        if Callsign::parse(&to).is_err() || body.trim().is_empty() {
            return false;
        }
        let now = Instant::now();
        while self.sent.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(600)) {
            self.sent.pop_front();
        }
        if self.sent.len() >= OUT_PER_10_MIN {
            return true; // Too many: dropped, but it was meant for APRS.
        }
        self.sent.push_back(now);
        let lines = self.gateway.outbound_message(&to, body.trim(), self.next_id);
        self.next_id = (self.next_id + lines.len() as u32) % 99_999 + 1;
        self.status.messages_out.fetch_add(1, Ordering::Relaxed);
        for l in lines {
            self.emit(l);
        }
        true
    }
}

// ---------- stations heard (read-only map layer) ----------

/// Most stations kept.
const MAX_STATIONS: usize = 500;
/// How long a station stays after it was last heard.
const STATION_TTL: Duration = Duration::from_secs(2 * 3600);
/// Longest comment kept.
const MAX_COMMENT: usize = 60;

struct Station {
    call: String,
    lat: f64,
    lon: f64,
    symbol: String,
    comment: String,
    heard: Instant,
    via: &'static str,
}

static STATIONS: std::sync::Mutex<Vec<Station>> = std::sync::Mutex::new(Vec::new());

/// Printable ASCII only, trimmed and shortened.
fn clean_comment(s: &str) -> String {
    let t: String = s.chars().map(|c| if (' '..='~').contains(&c) { c } else { ' ' }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(MAX_COMMENT).collect()
}

/// Remembers a position packet for the map. Receive only: nothing is sent.
/// Our own gateway objects (`M` + 8 hex digits) are skipped.
pub fn note_station(pkt: &Packet) {
    note_station_at(pkt, Instant::now());
}

fn note_station_at(pkt: &Packet, now: Instant) {
    let maarse_hostrules::aprs::Body::Position { lat, lon, symbol, name, comment } = &pkt.body else { return };
    if !(-90.0..=90.0).contains(lat) || !(-180.0..=180.0).contains(lon) {
        return;
    }
    let call = name.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&pkt.from).to_string();
    let own = call.len() == 9 && call.starts_with('M') && call[1..].chars().all(|c| c.is_ascii_hexdigit());
    if own || call.is_empty() {
        return;
    }
    // APRS-IS lines carry `TCPIP*` or a `qA?` element in the path; a TNC frame does not.
    let via = if pkt.path.iter().any(|p| p.starts_with("qA") || p.starts_with("TCPIP")) { "aprs-is" } else { "vhf" };
    let st = Station { call, lat: *lat, lon: *lon, symbol: format!("{}{}", symbol.0, symbol.1), comment: clean_comment(comment), heard: now, via };
    let Ok(mut v) = STATIONS.lock() else { return };
    v.retain(|s| now.duration_since(s.heard) < STATION_TTL && s.call != st.call);
    v.push(st);
    if v.len() > MAX_STATIONS {
        let extra = v.len() - MAX_STATIONS;
        v.drain(..extra);
    }
}

fn json_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// `GET /api/aprs/stations`: newest first.
pub fn stations_json() -> String {
    let now = Instant::now();
    let mut out = String::from("{\"stations\":[");
    if let Ok(v) = STATIONS.lock() {
        let mut first = true;
        for s in v.iter().rev().filter(|s| now.duration_since(s.heard) < STATION_TTL) {
            if !first {
                out.push(',');
            }
            first = false;
            out += &format!(
                "{{\"call\":\"{}\",\"lat\":{:.5},\"lon\":{:.5},\"symbol\":\"{}\",\"comment\":\"{}\",\"age_s\":{},\"via\":\"{}\"}}",
                json_escape(&s.call), s.lat, s.lon, json_escape(&s.symbol), json_escape(&s.comment), now.duration_since(s.heard).as_secs(), s.via
            );
        }
    }
    out + "]}"
}

/// Tests that touch the shared table take this, so the flood test cannot evict another test's station.
#[cfg(test)]
pub(crate) static STATIONS_TEST_GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ---------- APRS-IS client ----------

#[derive(Clone, Debug)]
pub struct AprsIsConfig {
    /// "host:port", e.g. `rotate.aprs2.net:14580`.
    pub addr: String,
    pub call: Callsign,
    /// `None` = receive only (passcode -1).
    pub passcode: Option<u16>,
    /// Server-side filter, e.g. `m/50` (stations within 50 km) or `g/OZ1ABC-7`.
    pub filter: String,
    /// Where to report the state of the connection.
    pub status: Option<Arc<AprsStatus>>,
}

/// Runs the client until `to_aprs` is closed: connects, logs in, sends the
/// queued lines, forwards received packet lines to `from_aprs`, reconnects
/// after a failure.
pub fn run_aprs_is(cfg: AprsIsConfig, to_aprs: Receiver<String>, from_aprs: Sender<String>) {
    loop {
        match session(&cfg, &to_aprs, &from_aprs) {
            Ok(()) => return, // The sender side is gone: stop.
            Err(_) => {
                if let Some(s) = &cfg.status {
                    s.connected.store(false, Ordering::Relaxed);
                }
                // Lines queued while the server was away are dropped: they are stale positions.
                if let Err(RecvTimeoutError::Disconnected) = to_aprs.recv_timeout(Duration::from_secs(5)) {
                    return;
                }
            }
        }
    }
}

fn session(cfg: &AprsIsConfig, to_aprs: &Receiver<String>, from_aprs: &Sender<String>) -> std::io::Result<()> {
    if let Some(s) = &cfg.status {
        s.connected.store(false, Ordering::Relaxed);
    }
    let sock = TcpStream::connect(&cfg.addr)?;
    sock.set_read_timeout(Some(Duration::from_millis(100)))?;
    let mut w = sock.try_clone()?;
    let mut r = BufReader::new(sock);
    let pass = cfg.passcode.map_or(-1, |p| p as i32);
    let mut login = format!("user {} pass {pass} vers maarse 0", call_text(&cfg.call));
    if !cfg.filter.is_empty() {
        login += &format!(" filter {}", cfg.filter);
    }
    w.write_all(format!("{login}\r\n").as_bytes())?;
    if let Some(s) = &cfg.status {
        s.connected.store(true, Ordering::Relaxed);
    }
    let mut line = String::new();
    loop {
        match r.read_line(&mut line) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => {
                let l = std::mem::take(&mut line);
                if !l.starts_with('#') && from_aprs.send(l.trim_end().to_string()).is_err() {
                    return Ok(());
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {}
            Err(e) => return Err(e),
        }
        loop {
            match to_aprs.try_recv() {
                Ok(l) if cfg.passcode.is_some() => w.write_all(format!("{l}\r\n").as_bytes())?,
                Ok(_) => {} // Receive-only: nothing is sent.
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;
    use maarse_hostrules::aprs::*;
    use maarse_core::appdata::Precision;

    fn call(s: &str) -> Callsign { Callsign::parse(s).unwrap() }
    fn pos(lat: f64, lon: f64, precision: Precision) -> maarse_core::appdata::Position {
        maarse_core::appdata::Position { precision, lat_e7: (lat * 1e7) as i32, lon_e7: (lon * 1e7) as i32 }
    }

    #[test]
    fn ax25_over_kiss_round_trip() {
        let info = message_info("OZ2DEF", "hi", Some("1"));
        let f = ax25_encode(&call("OZ1ABC-7"), &call(TOCALL), &[call("WIDE1-1")], &info);
        let mut kiss = vec![crate::framing::KISS_DATA];
        kiss.extend_from_slice(&f);
        let wire = crate::framing::stuff(&kiss);
        let mut u = crate::framing::Unstuffer::new();
        u.push(&wire);
        let body = u.next_body().unwrap();
        let p = ax25_decode(&body[1..]).unwrap();
        assert_eq!((p.from.as_str(), p.path.as_slice()), ("OZ1ABC-7", &["WIDE1-1".to_string()][..]));
        assert_eq!(p.body, Body::Message { to: "OZ2DEF".into(), text: "hi".into(), id: Some("1".into()) });
    }

    /// Simulation: a mock APRS-IS server on loopback; the gateway logs in,
    /// sends a position object, receives a message for it and acks it.
    #[test]
    fn simulated_aprs_is_session() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (seen_tx, seen_rx) = channel::<String>();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            s.write_all(b"# mock-aprs-is 1.0\r\n").unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut login = String::new();
            r.read_line(&mut login).unwrap();
            seen_tx.send(login.trim_end().to_string()).unwrap();
            s.write_all(b"# logresp OZ1ABC-7 verified, server MOCK\r\n").unwrap();
            let mut l = String::new();
            r.read_line(&mut l).unwrap(); // The position object.
            seen_tx.send(l.trim_end().to_string()).unwrap();
            s.write_all(b"OZ9XYZ>APRS,TCPIP*::OZ1ABC-7 :ping{3\r\n").unwrap();
            l.clear();
            r.read_line(&mut l).unwrap(); // The ack.
            seen_tx.send(l.trim_end().to_string()).unwrap();
            let mut rest = Vec::new();
            let _ = r.read_to_end(&mut rest);
        });
        let call = call("OZ1ABC-7");
        let mut gw = Gateway::new(GatewayConfig::new(call.clone()));
        let (to_tx, to_rx) = channel();
        let (from_tx, from_rx) = channel();
        let cfg = AprsIsConfig { addr, call: call.clone(), passcode: Some(passcode("OZ1ABC-7")), filter: "g/OZ1ABC-7".into(), status: None };
        let h = std::thread::spawn(move || run_aprs_is(cfg, to_rx, from_tx));

        let login = seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(login.starts_with("user OZ1ABC-7 pass ") && login.ends_with("filter g/OZ1ABC-7"), "{login}");
        let line = gw.position_line(1000, 1000, "aabbccdd1122", "Anna", &pos(56.15, 10.2, Precision::Km1)).unwrap();
        to_tx.send(line).unwrap();
        let sent = seen_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(parse_tnc2(&sent).unwrap().body, Body::Position { name: Some(n), .. } if n == "Maabbccdd"));

        let got = from_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let (_, text, ack) = gw.inbound(&parse_tnc2(&got).unwrap()).unwrap();
        assert_eq!(text, "ping");
        to_tx.send(ack.unwrap()).unwrap();
        assert!(seen_rx.recv_timeout(Duration::from_secs(5)).unwrap().ends_with(":ack3"));
        drop(to_tx);
        h.join().unwrap();
    }

    #[test]
    fn receive_only_sends_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (seen_tx, seen_rx) = channel::<String>();
        std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let r = BufReader::new(s);
            for l in r.lines().map_while(Result::ok) {
                let _ = seen_tx.send(l);
            }
        });
        let (to_tx, to_rx) = channel();
        let (from_tx, _from_rx) = channel();
        let cfg = AprsIsConfig { addr, call: call("OZ1ABC-7"), passcode: None, filter: String::new(), status: None };
        let h = std::thread::spawn(move || run_aprs_is(cfg, to_rx, from_tx));
        assert!(seen_rx.recv_timeout(Duration::from_secs(5)).unwrap().contains("pass -1"));
        to_tx.send("OZ1ABC-7>APZMRS:>should not be sent".into()).unwrap();
        assert!(seen_rx.recv_timeout(Duration::from_millis(500)).is_err());
        drop(to_tx);
        h.join().unwrap();
    }

    #[test]
    fn stations_table_rules() {
        let _g = STATIONS_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
        let line = |from: &str, path: &str, info: &str| parse_tnc2(&format!("{from}>APRS,{path}:{info}")).unwrap();
        // Plain position with a comment that has control characters, quotes and a long tail.
        let long = "x".repeat(200);
        note_station(&line("OZ9UNIT-7", "TCPIP*", &format!("!5609.00N/01012.00E[Hi \"you\"	{long}")));
        // The same call again: the newest wins and there is one entry.
        note_station(&line("OZ9UNIT-7", "WIDE1-1", "!5610.00N/01012.00E[second"));
        // An object, and one of our own gateway objects, which is skipped.
        note_station(&line("OZ9OBJ", "qAC,T2X", ";OZ9OBJECT*111111z5611.00N/01013.00E-obj"));
        note_station(&line("OZ1ABC-7", "TCPIP*", ";Maabbccdd*111111z5611.00N/01013.00E-own"));
        let v: serde_json::Value = serde_json::from_str(&stations_json()).unwrap();
        let all = v["stations"].as_array().unwrap();
        let unit = all.iter().filter(|s| s["call"] == "OZ9UNIT-7").collect::<Vec<_>>();
        assert_eq!(unit.len(), 1);
        assert_eq!(unit[0]["comment"], "second");
        assert_eq!(unit[0]["via"], "vhf");
        assert_eq!(unit[0]["symbol"], "/[");
        assert!((unit[0]["lat"].as_f64().unwrap() - 56.1667).abs() < 0.001);
        assert!(all.iter().any(|s| s["call"] == "OZ9OBJECT" && s["via"] == "aprs-is"));
        assert!(!all.iter().any(|s| s["call"] == "Maabbccdd"));
        // Comment cleaning and escaping.
        note_station(&line("OZ9CLEAN", "TCPIP*", &format!("!5609.00N/01012.00E[Hi \"you\"	{long}")));
        let v: serde_json::Value = serde_json::from_str(&stations_json()).unwrap();
        let c = v["stations"].as_array().unwrap().iter().find(|s| s["call"] == "OZ9CLEAN").unwrap()["comment"].as_str().unwrap().to_string();
        assert!(c.starts_with("Hi \"you\" xxx") && c.len() == MAX_COMMENT && c.is_ascii(), "{c}");
    }

    #[test]
    fn stations_expire_and_are_bounded() {
        let _g = STATIONS_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
        let old = Instant::now().checked_sub(Duration::from_secs(3 * 3600));
        if let Some(old) = old {
            note_station_at(&parse_tnc2("OZ9OLD>APRS,TCPIP*:!5609.00N/01012.00E[old").unwrap(), old);
            let v: serde_json::Value = serde_json::from_str(&stations_json()).unwrap();
            assert!(!v["stations"].as_array().unwrap().iter().any(|s| s["call"] == "OZ9OLD"));
        }
        for i in 0..(MAX_STATIONS + 20) {
            note_station(&parse_tnc2(&format!("OZ7B{i}>APRS,TCPIP*:!5609.00N/01012.00E[b")).unwrap());
        }
        let v: serde_json::Value = serde_json::from_str(&stations_json()).unwrap();
        let all = v["stations"].as_array().unwrap();
        assert!(all.len() <= MAX_STATIONS);
        assert!(all.iter().any(|s| s["call"] == format!("OZ7B{}", MAX_STATIONS + 19)), "newest must stay");
    }
}
