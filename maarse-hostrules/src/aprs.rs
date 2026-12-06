//! APRS gateway: Må:rse positions and short messages to and from APRS.
//!
//! Pure codec and mapping (no I/O). The APRS-IS client thread is in `maarse-host`.
//!
//! * **Out:** a Må:rse node's position becomes an APRS *object* sent from the
//!   gateway's own callsign (`;M1a2b3c4d*...`). The gateway operator is the
//!   licensed station; nobody else's callsign is used. Positions follow the
//!   node's own privacy precision and are never sent for `Precision::Off`.
//! * **In:** an APRS message addressed to the gateway's callsign is handed to
//!   the host as text; the gateway answers with an APRS ack.
//! * **Wire:** TNC2 text lines (APRS-IS) or AX.25 UI frames (KISS TNC, see
//!   `framing`). Both carry the same [`Packet`].
//!
//! The visible product name is written `Maarse` in object comments: APRS is
//! 7-bit ASCII on the air and TNCs mangle non-ASCII bytes, so the `å` and `:`
//! of the product name cannot be used here (see CLAUDE.md).
//!

use maarse_core::appdata::{Position, Precision};
use std::collections::HashMap;

/// An AX.25 callsign with SSID, e.g. `OZ1ABC-7`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callsign {
    pub call: String,
    pub ssid: u8,
}

impl Callsign {
    pub fn parse(s: &str) -> Result<Callsign, String> {
        let s = s.trim().to_ascii_uppercase();
        let (call, ssid) = match s.split_once('-') {
            Some((c, n)) => (c.to_string(), n.parse::<u8>().map_err(|_| format!("invalid SSID in '{s}'"))?),
            None => (s.clone(), 0),
        };
        if call.is_empty() || call.len() > 6 || !call.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(format!("invalid callsign '{s}' (1-6 letters/digits)"));
        }
        if ssid > 15 {
            return Err(format!("invalid SSID in '{s}' (0-15)"));
        }
        Ok(Callsign { call, ssid })
    }

    pub fn encode(&self, last: bool, out: &mut Vec<u8>) {
        let mut c = [b' '; 6];
        c[..self.call.len()].copy_from_slice(self.call.as_bytes());
        out.extend(c.iter().map(|b| b << 1));
        out.push(0x60 | (self.ssid << 1) | last as u8);
    }
}

/// Experimental APRS "tocall" (APZxxx is reserved for experiments).
pub const TOCALL: &str = "APZMRS";
/// Longest APRS message text.
pub const MAX_TEXT: usize = 67;

/// One decoded APRS packet. Only what the gateway needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    /// A position report (also from an object or an item): degrees.
    Position { lat: f64, lon: f64, symbol: (char, char), name: Option<String>, comment: String },
    /// A message addressed to `to`; `id` is the message number if the sender wants an ack.
    Message { to: String, text: String, id: Option<String> },
    Ack { to: String, id: String },
    Rej { to: String, id: String },
    /// Anything else (weather, telemetry, status ...), kept raw.
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub from: String,
    pub dest: String,
    pub path: Vec<String>,
    pub body: Body,
}

// ---------- positions ----------

fn lat_text(lat: f64) -> String {
    let h = if lat < 0.0 { 'S' } else { 'N' };
    let a = lat.abs();
    let mut d = a.floor() as u32;
    let mut m = ((a - d as f64) * 60.0 * 100.0).round() / 100.0;
    if m >= 60.0 {
        m = 0.0;
        d += 1;
    }
    format!("{d:02}{m:05.2}{h}")
}

fn lon_text(lon: f64) -> String {
    let h = if lon < 0.0 { 'W' } else { 'E' };
    let a = lon.abs();
    let mut d = a.floor() as u32;
    let mut m = ((a - d as f64) * 60.0 * 100.0).round() / 100.0;
    if m >= 60.0 {
        m = 0.0;
        d += 1;
    }
    format!("{d:03}{m:05.2}{h}")
}

fn parse_lat(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() != 8 || b[4] != b'.' {
        return None;
    }
    let d: f64 = s.get(0..2)?.parse().ok()?;
    let m: f64 = s.get(2..7)?.parse().ok()?;
    let v = d + m / 60.0;
    match b[7] {
        b'N' => Some(v),
        b'S' => Some(-v),
        _ => None,
    }
}

fn parse_lon(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() != 9 || b[5] != b'.' {
        return None;
    }
    let d: f64 = s.get(0..3)?.parse().ok()?;
    let m: f64 = s.get(3..8)?.parse().ok()?;
    let v = d + m / 60.0;
    match b[8] {
        b'E' => Some(v),
        b'W' => Some(-v),
        _ => None,
    }
}

fn base91(s: &[u8]) -> Option<u32> {
    let mut v = 0u32;
    for &c in s {
        if !(33..=124).contains(&c) {
            return None;
        }
        v = v * 91 + (c - 33) as u32;
    }
    Some(v)
}

/// Position part of an info field: uncompressed or compressed. Returns
/// (lat, lon, symbol, rest after the position and symbol code).
fn parse_position(s: &str) -> Option<(f64, f64, (char, char), &str)> {
    let b = s.as_bytes();
    // Compressed: symbol table, 4 + 4 base-91 characters, symbol code, 3 more.
    if b.len() >= 13 && !b[0].is_ascii_digit() && (b[0] == b'/' || b[0] == b'\\' || b[0].is_ascii_alphabetic()) {
        let y = base91(&b[1..5])?;
        let x = base91(&b[5..9])?;
        let lat = 90.0 - y as f64 / 380_926.0;
        let lon = -180.0 + x as f64 / 190_463.0;
        return Some((lat, lon, (b[0] as char, b[9] as char), s.get(13..)?));
    }
    // Uncompressed: lat(8) table(1) lon(9) code(1).
    if b.len() >= 19 {
        let lat = parse_lat(s.get(0..8)?)?;
        let lon = parse_lon(s.get(9..18)?)?;
        return Some((lat, lon, (b[8] as char, b[18] as char), s.get(19..)?));
    }
    None
}

/// Parses an APRS information field.
pub fn parse_info(info: &str) -> Body {
    let other = || Body::Other(info.to_string());
    let Some(kind) = info.chars().next() else { return other() };
    let rest = &info[kind.len_utf8()..];
    match kind {
        '!' | '=' => match parse_position(rest) {
            Some((lat, lon, symbol, c)) => Body::Position { lat, lon, symbol, name: None, comment: c.to_string() },
            None => other(),
        },
        '/' | '@' => {
            // 7-character timestamp first.
            match rest.get(7..).and_then(parse_position) {
                Some((lat, lon, symbol, c)) => Body::Position { lat, lon, symbol, name: None, comment: c.to_string() },
                None => other(),
            }
        }
        ';' => {
            // Object: name(9) '*' or '_' timestamp(7) position.
            let name = rest.get(0..9).map(|n| n.trim_end().to_string());
            match (name, rest.get(17..).and_then(parse_position)) {
                (Some(n), Some((lat, lon, symbol, c))) if rest.get(9..10).is_some_and(|m| m == "*" || m == "_") => {
                    Body::Position { lat, lon, symbol, name: Some(n), comment: c.to_string() }
                }
                _ => other(),
            }
        }
        ':' => {
            let (Some(to), Some(sep), Some(text)) = (rest.get(0..9), rest.get(9..10), rest.get(10..)) else { return other() };
            if sep != ":" {
                return other();
            }
            let to = to.trim_end().to_string();
            if let Some(id) = text.strip_prefix("ack") {
                return Body::Ack { to, id: id.to_string() };
            }
            if let Some(id) = text.strip_prefix("rej") {
                return Body::Rej { to, id: id.to_string() };
            }
            let (text, id) = match text.rsplit_once('{') {
                Some((t, i)) if !i.is_empty() && i.len() <= 5 => (t.to_string(), Some(i.to_string())),
                _ => (text.to_string(), None),
            };
            Body::Message { to, text, id }
        }
        _ => other(),
    }
}

// ---------- TNC2 lines (APRS-IS) ----------

/// `SRC>DEST,PATH:info`.
pub fn parse_tnc2(line: &str) -> Option<Packet> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (head, info) = line.split_once(':')?;
    let (from, rest) = head.split_once('>')?;
    let mut parts = rest.split(',');
    let dest = parts.next()?.to_string();
    if from.is_empty() || dest.is_empty() {
        return None;
    }
    Some(Packet { from: from.to_string(), dest, path: parts.map(str::to_string).collect(), body: parse_info(info) })
}

pub fn tnc2_line(from: &Callsign, path: &[&str], info: &str) -> String {
    let mut s = format!("{}>{TOCALL}", call_text(from));
    for p in path {
        s.push(',');
        s.push_str(p);
    }
    s.push(':');
    s.push_str(info);
    s
}

pub fn call_text(c: &Callsign) -> String {
    if c.ssid == 0 { c.call.clone() } else { format!("{}-{}", c.call, c.ssid) }
}

// ---------- information fields we send ----------

fn ascii_clean(s: &str, max: usize) -> String {
    s.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' }).filter(|c| *c != '|' && *c != '~').take(max).collect()
}

/// Object name for a Må:rse node: `M` and the first 8 hex digits of its
/// address, exactly 9 characters.
pub fn object_name(addr_hex: &str) -> String {
    let mut n = String::from("M");
    n.extend(addr_hex.chars().filter(|c| c.is_ascii_hexdigit()).take(8));
    format!("{n:<9}")
}

/// A live object report: `;NAME*HHMMSSh<position><comment>`.
pub fn object_info(addr_hex: &str, name: &str, p: &Position, now_unix: u64, symbol: (char, char)) -> Option<String> {
    let q = p.quantised()?;
    let s = now_unix % 86_400;
    let comment = ascii_clean(&format!("Maarse {name}"), 40);
    Some(format!(
        ";{}*{:02}{:02}{:02}h{}{}{}{}{comment}",
        object_name(addr_hex),
        s / 3600,
        s % 3600 / 60,
        s % 60,
        lat_text(q.lat_e7 as f64 / 1e7),
        symbol.0,
        lon_text(q.lon_e7 as f64 / 1e7),
        symbol.1
    ))
}

pub fn message_info(to: &str, text: &str, id: Option<&str>) -> String {
    let mut s = format!(":{:<9}:{}", ascii_clean(to, 9), ascii_clean(text, MAX_TEXT));
    if let Some(id) = id {
        s.push('{');
        s.push_str(&ascii_clean(id, 5));
    }
    s
}

pub fn ack_info(to: &str, id: &str) -> String {
    format!(":{:<9}:ack{}", ascii_clean(to, 9), ascii_clean(id, 5))
}

/// The APRS-IS passcode for a callsign (public algorithm; no secret).
pub fn passcode(call: &str) -> u16 {
    let base = call.split('-').next().unwrap_or("").to_ascii_uppercase();
    let mut h: u16 = 0x73e2;
    for (i, b) in base.bytes().enumerate() {
        h ^= (b as u16) << if i % 2 == 0 { 8 } else { 0 };
    }
    h & 0x7fff
}

// ---------- AX.25 UI frames (KISS TNC) ----------

/// An AX.25 UI frame (without KISS framing): destination, source, digipeaters, control 0x03, PID 0xF0, info.
pub fn ax25_encode(from: &Callsign, dest: &Callsign, digis: &[Callsign], info: &str) -> Vec<u8> {
    let mut f = Vec::new();
    dest.encode(false, &mut f);
    from.encode(digis.is_empty(), &mut f);
    for (i, d) in digis.iter().enumerate() {
        d.encode(i + 1 == digis.len(), &mut f);
    }
    f.extend_from_slice(&[0x03, 0xF0]);
    f.extend_from_slice(info.as_bytes());
    f
}

fn ax25_call(b: &[u8]) -> Option<String> {
    let name: String = b[..6].iter().map(|c| (c >> 1) as char).collect::<String>().trim_end().to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let ssid = (b[6] >> 1) & 0x0F;
    Some(if ssid == 0 { name } else { format!("{name}-{ssid}") })
}

pub fn ax25_decode(f: &[u8]) -> Option<Packet> {
    let mut calls = Vec::new();
    let mut i = 0;
    loop {
        let a = f.get(i..i + 7)?;
        calls.push(ax25_call(a)?);
        i += 7;
        if a[6] & 1 == 1 {
            break;
        }
        if calls.len() >= 10 {
            return None;
        }
    }
    if calls.len() < 2 || f.get(i)? & 0xEF != 0x03 || *f.get(i + 1)? != 0xF0 {
        return None;
    }
    let info = String::from_utf8_lossy(&f[i + 2..]).into_owned();
    Some(Packet { dest: calls[0].clone(), from: calls[1].clone(), path: calls[2..].to_vec(), body: parse_info(&info) })
}

// ---------- gateway policy ----------

/// What the gateway sends out, and how often.
#[derive(Clone, Debug)]
pub struct GatewayConfig {
    pub call: Callsign,
    /// Positions finer than this are not sent (default: 1 km).
    pub finest: Precision,
    /// Minimum time between two reports of one node.
    pub min_interval_ms: u64,
    /// APRS symbol: table and code (default: a small radio, `/r`... here `/[` human).
    pub symbol: (char, char),
}

impl GatewayConfig {
    pub fn new(call: Callsign) -> Self {
        GatewayConfig { call, finest: Precision::Km1, min_interval_ms: 600_000, symbol: ('/', '[') }
    }
}

/// Decides what to send for a position and keeps the per-node timers.
pub struct Gateway {
    pub cfg: GatewayConfig,
    last: HashMap<String, u64>,
}

impl Gateway {
    pub fn new(cfg: GatewayConfig) -> Self {
        Gateway { cfg, last: HashMap::new() }
    }

    fn allowed(&self, p: Precision) -> bool {
        p != Precision::Off && (p as u8) <= (self.cfg.finest as u8)
    }

    /// The TNC2 line to send for a node's position, or `None` when privacy,
    /// or the rate limit, says no.
    pub fn position_line(&mut self, now_ms: u64, now_unix: u64, addr_hex: &str, name: &str, p: &Position) -> Option<String> {
        if !self.allowed(p.precision) {
            return None;
        }
        if let Some(t) = self.last.get(addr_hex)
            && now_ms.saturating_sub(*t) < self.cfg.min_interval_ms
        {
            return None;
        }
        let info = object_info(addr_hex, name, p, now_unix, self.cfg.symbol)?;
        self.last.insert(addr_hex.to_string(), now_ms);
        Some(tnc2_line(&self.cfg.call, &["TCPIP*"], &info))
    }

    /// A message from APRS for this gateway: the text for Må:rse, plus the
    /// ack line to send back when the sender asked for one.
    pub fn inbound(&self, pkt: &Packet) -> Option<(String, String, Option<String>)> {
        let Body::Message { to, text, id } = &pkt.body else { return None };
        if !to.eq_ignore_ascii_case(&call_text(&self.cfg.call)) {
            return None;
        }
        let ack = id.as_ref().map(|id| tnc2_line(&self.cfg.call, &["TCPIP*"], &ack_info(&pkt.from, id)));
        Some((pkt.from.clone(), text.clone(), ack))
    }

    /// A Må:rse text for an APRS station, split into 67-character messages.
    pub fn outbound_message(&self, to: &str, text: &str, first_id: u32) -> Vec<String> {
        let clean = ascii_clean(text, 4 * MAX_TEXT);
        let chars: Vec<char> = clean.chars().collect();
        chars
            .chunks(MAX_TEXT)
            .enumerate()
            .map(|(i, c)| {
                let t: String = c.iter().collect();
                tnc2_line(&self.cfg.call, &["TCPIP*"], &message_info(to, &t, Some(&(first_id + i as u32).to_string())))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maarse_core::appdata::Position;

    fn call(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    fn pos(lat: f64, lon: f64, precision: Precision) -> Position {
        Position { precision, lat_e7: (lat * 1e7) as i32, lon_e7: (lon * 1e7) as i32 }
    }

    #[test]
    fn passcode_known_values() {
        // Well-known values of the public algorithm.
        assert_eq!(passcode("N0CALL"), 13023);
        assert_eq!(passcode("n0call-7"), 13023);
    }

    #[test]
    fn object_round_trip() {
        let p = pos(56.155, 10.215, Precision::Precise);
        let info = object_info("1a2b3c4d5e6f", "Anna", &p, 3 * 3600 + 25 * 60 + 9, ('/', '[')).unwrap();
        assert!(info.starts_with(";M1a2b3c4d*032509h5609.30N/01012.90E["), "{info}");
        match parse_info(&info) {
            Body::Position { lat, lon, name, comment, symbol } => {
                assert!((lat - 56.155).abs() < 0.001 && (lon - 10.215).abs() < 0.001);
                assert_eq!(name.as_deref(), Some("M1a2b3c4d"));
                assert_eq!(comment, "Maarse Anna");
                assert_eq!(symbol, ('/', '['));
            }
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn parses_positions_in_the_wild() {
        // Uncompressed with a timestamp, and compressed (from the APRS spec).
        let b = parse_info("@092345z4903.50N/07201.75W>Test");
        assert!(matches!(b, Body::Position { lat, lon, .. } if (lat - 49.0583).abs() < 0.001 && (lon + 72.029).abs() < 0.001));
        let b = parse_info("=/5L!!<*e7>7P[");
        match b {
            Body::Position { lat, lon, .. } => assert!((lat - 49.5).abs() < 0.01 && (lon + 72.75).abs() < 0.01, "{lat} {lon}"),
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn messages_and_acks() {
        let m = message_info("OZ1ABC-7", "hello", Some("42"));
        assert_eq!(m, ":OZ1ABC-7 :hello{42");
        assert_eq!(parse_info(&m), Body::Message { to: "OZ1ABC-7".into(), text: "hello".into(), id: Some("42".into()) });
        assert_eq!(parse_info(&ack_info("OZ1ABC-7", "42")), Body::Ack { to: "OZ1ABC-7".into(), id: "42".into() });
        assert!(message_info("X", &"a".repeat(200), None).len() <= 1 + 9 + 1 + MAX_TEXT);
    }

    #[test]
    fn tnc2_round_trip() {
        let l = tnc2_line(&call("OZ1ABC-7"), &["TCPIP*"], ":OZ2DEF   :hi");
        assert_eq!(l, "OZ1ABC-7>APZMRS,TCPIP*::OZ2DEF   :hi");
        let p = parse_tnc2(&l).unwrap();
        assert_eq!((p.from.as_str(), p.dest.as_str(), p.path.len()), ("OZ1ABC-7", "APZMRS", 1));
        assert!(parse_tnc2("garbage").is_none());
    }

    #[test]
    fn ax25_round_trip() {
        let info = message_info("OZ2DEF", "hi", Some("1"));
        let f = ax25_encode(&call("OZ1ABC-7"), &call(TOCALL), &[call("WIDE1-1")], &info);
        let p = ax25_decode(&f).unwrap();
        assert_eq!((p.from.as_str(), p.path.as_slice()), ("OZ1ABC-7", &["WIDE1-1".to_string()][..]));
        assert_eq!(p.body, Body::Message { to: "OZ2DEF".into(), text: "hi".into(), id: Some("1".into()) });
        assert!(ax25_decode(&f[..10]).is_none());
    }

    #[test]
    fn privacy_and_rate_limit() {
        let mut g = Gateway::new(GatewayConfig::new(call("OZ1ABC-7")));
        let t0 = 0u64;
        // Off and precise positions never leave the host (default: 1 km at best).
        assert!(g.position_line(t0, 0, "aabbccdd", "A", &pos(56.0, 10.0, Precision::Off)).is_none());
        assert!(g.position_line(t0, 0, "aabbccdd", "A", &pos(56.0, 10.0, Precision::Precise)).is_none());
        assert!(g.position_line(t0, 0, "aabbccdd", "A", &pos(56.0, 10.0, Precision::Km1)).is_some());
        assert!(g.position_line(t0 + 60_000, 60, "aabbccdd", "A", &pos(56.0, 10.0, Precision::Km1)).is_none());
        assert!(g.position_line(t0 + 601_000, 601, "aabbccdd", "A", &pos(56.0, 10.0, Precision::Km1)).is_some());
        // Another node has its own timer.
        assert!(g.position_line(t0, 0, "11223344", "B", &pos(56.0, 10.0, Precision::Km10)).is_some());
    }

    #[test]
    fn inbound_only_for_the_gateway() {
        let g = Gateway::new(GatewayConfig::new(call("OZ1ABC-7")));
        let to_us = parse_tnc2("OZ9XYZ>APRS,TCPIP*::OZ1ABC-7 :call me{17").unwrap();
        let (from, text, ack) = g.inbound(&to_us).unwrap();
        assert_eq!((from.as_str(), text.as_str()), ("OZ9XYZ", "call me"));
        assert_eq!(ack.unwrap(), "OZ1ABC-7>APZMRS,TCPIP*::OZ9XYZ   :ack17");
        let other = parse_tnc2("OZ9XYZ>APRS,TCPIP*::OZ5AAA   :hi").unwrap();
        assert!(g.inbound(&other).is_none());
        assert_eq!(g.outbound_message("OZ9XYZ", &"x".repeat(150), 1).len(), 3);
    }

}
