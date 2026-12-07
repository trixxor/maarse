//! APRS in the Denmark simulator: a gateway on a host, a simulated APRS-IS
//! cloud with a few fake stations, and optionally a simulated KISS TNC with a
//! VHF area around the gateway.
//!
//! Real code: everything the gateway decides is `maarse_hostrules::aprs`:
//! the object report of a Må:rse node and its privacy and rate rules
//! (`Gateway::position_line`), the callsign and message checks and the ack
//! (`Gateway::inbound`), the 67-character split of channel text
//! (`Gateway::outbound_message`), TNC2 parsing, and the AX.25 frame codec for
//! the KISS side. Every line in the APRS log passed through that code.
//!
//! Model (written here): the stations and the cloud (who beacons, where they
//! move, that the cloud accepts reports and answers acks), the VHF range (a
//! plain distance), which Må:rse nodes the gateway knows (those in its
//! connected network) and the channel text convention (`@CALL text` goes to
//! APRS, everything else stays on the mesh). There is no APRS-IS login, TCP
//! or filter: the log shows the lines only.

use super::*;
use maarse_core::appdata::{Position, Precision};
use maarse_hostrules::aprs::{self, Body, Callsign, Gateway, GatewayConfig};
use std::collections::BTreeMap;

/// The "aprs" channel of the simulator (the other choice is the public one).
pub const APRS_CHANNEL: Address = Address([0xa9; 16]);
pub const APRS_TICK_MS: u64 = 10_000;
/// Simulated time 0 is this Unix time (only the HHMMSS of object reports shows).
const UNIX_BASE: u64 = 1_800_000_000;
const LOG_CAP: usize = 4000;
/// Beacon of a station that moves is no more often than this.
const MIN_BEACON_S: u64 = 20;

#[derive(Clone, Debug)]
pub struct LogLine {
    pub i: u64,
    pub t: u64,
    /// "is-in", "is-out", "rf-in", "rf-out", or "rf-miss" (a VHF frame nobody could hear).
    pub dir: &'static str,
    pub line: String,
    pub note: String,
}

#[derive(Default, Clone, Debug)]
pub struct GwStats {
    pub positions_out: u64,
    pub objects_out: u64,
    pub msgs_in: u64,
    pub acks_out: u64,
    pub msgs_out: u64,
    pub acks_in: u64,
    pub rf_out: u64,
    pub rf_in: u64,
    pub mesh_rx: u64,
    /// Nodes that were never sent because of their privacy setting.
    pub blocked: std::collections::BTreeSet<usize>,
    pub not_for_us: u64,
}

pub struct Gw {
    pub node: usize,
    gw: Gateway,
    pub channel: Address,
    pub channel_name: &'static str,
    pub rf: bool,
    rf_range_m: f64,
    next_id: u32,
    pub stats: GwStats,
}

pub struct Station {
    pub spec: AprsStation,
    pub call: Callsign,
    pub lat: f64,
    pub lon: f64,
    next_beacon_ms: u64,
    says_done: Vec<bool>,
    pub last_line: String,
    pub last_t: u64,
    pub msgs_sent: u64,
    pub acked: u64,
    pub heard_by_rf: bool,
}

#[derive(Clone, Debug)]
pub struct Object {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub t: u64,
    pub line: String,
    pub comment: String,
    pub reports: u64,
}

#[derive(Default)]
pub struct AprsSim {
    pub gws: Vec<Gw>,
    pub stations: Vec<Station>,
    log: std::collections::VecDeque<LogLine>,
    log_next: u64,
    pub objects: BTreeMap<String, Object>,
    pub accepted_by_cloud: u64,
    comp: Vec<i32>,
    comp_at: u64,
    msg_id: u32,
}

fn hex(a: &Address) -> String {
    a.0.iter().map(|b| format!("{b:02x}")).collect()
}

fn precision_of(s: &str) -> Precision {
    match s {
        "km10" => Precision::Km10,
        "km1" => Precision::Km1,
        "precise" => Precision::Precise,
        _ => Precision::Off,
    }
}

fn lat_text(lat: f64) -> String {
    let (h, a) = (if lat < 0.0 { 'S' } else { 'N' }, lat.abs());
    format!("{:02}{:05.2}{h}", a.floor() as u32, (a - a.floor()) * 60.0)
}

fn lon_text(lon: f64) -> String {
    let (h, a) = (if lon < 0.0 { 'W' } else { 'E' }, lon.abs());
    format!("{:03}{:05.2}{h}", a.floor() as u32, (a - a.floor()) * 60.0)
}

/// A plain APRS position report (`!` type) of a fake station.
fn station_info(lat: f64, lon: f64, symbol: &str, comment: &str) -> String {
    let mut s = symbol.chars();
    let (t, c) = (s.next().unwrap_or('/'), s.next().unwrap_or('>'));
    format!("!{}{t}{}{c}{}", lat_text(lat), lon_text(lon), comment)
}

/// Position along `route` (ping-pong) after `dist_m` metres.
fn along(route: &[(f64, f64)], dist_m: f64) -> (f64, f64) {
    let mut legs: Vec<f64> = Vec::new();
    for w in route.windows(2) {
        legs.push((w[0].0 - w[1].0).hypot(w[0].1 - w[1].1));
    }
    let total: f64 = legs.iter().sum();
    if total <= 0.0 {
        return route[0];
    }
    let cycle = 2.0 * total;
    let mut d = dist_m % cycle;
    if d > total {
        d = cycle - d;
    }
    for (k, len) in legs.iter().enumerate() {
        if d <= *len || k == legs.len() - 1 {
            let f = if *len > 0.0 { (d / len).min(1.0) } else { 0.0 };
            return (route[k].0 + (route[k + 1].0 - route[k].0) * f, route[k].1 + (route[k + 1].1 - route[k].1) * f);
        }
        d -= len;
    }
    route[route.len() - 1]
}

impl AprsSim {
    fn push(&mut self, t: u64, dir: &'static str, line: String, note: impl Into<String>) {
        self.log_next += 1;
        self.log.push_back(LogLine { i: self.log_next, t, dir, line, note: note.into() });
        while self.log.len() > LOG_CAP {
            self.log.pop_front();
        }
    }
}

impl Engine {
    pub(crate) fn aprs_init(&mut self) {
        let mut a = AprsSim::default();
        for (node, spec) in self.sc.nodes.iter().enumerate() {
            let Some(cfg) = &spec.aprs else { continue };
            let Ok(call) = Callsign::parse(&cfg.call) else { continue };
            let mut gc = GatewayConfig::new(call);
            gc.finest = match precision_of(&cfg.finest) {
                Precision::Off => Precision::Km1,
                p => p,
            };
            gc.min_interval_ms = cfg.min_interval_s.max(1) * 1000;
            let (channel, channel_name) = if cfg.channel == "aprs" { (APRS_CHANNEL, "aprs") } else { (self.public_channel, "public") };
            a.gws.push(Gw { node, gw: Gateway::new(gc), channel, channel_name, rf: cfg.rf, rf_range_m: cfg.rf_range_km.max(1.0) * 1000.0, next_id: 1, stats: GwStats::default() });
        }
        if a.gws.is_empty() {
            self.aprs = a;
            return;
        }
        for n in self.nodes.iter_mut() {
            let _ = n.router.subscribe(APRS_CHANNEL);
        }
        let mut specs = self.sc.aprs_stations.clone();
        if specs.is_empty() {
            specs = default_stations(self.nodes[a.gws[0].node].x, self.nodes[a.gws[0].node].y);
        }
        for spec in specs {
            let Ok(call) = Callsign::parse(&spec.call) else { continue };
            let n = spec.says.len();
            a.stations.push(Station { lat: spec.lat, lon: spec.lon, next_beacon_ms: 1000 + (a.stations.len() as u64) * 3000, says_done: vec![false; n], call, last_line: String::new(), last_t: 0, msgs_sent: 0, acked: 0, heard_by_rf: false, spec });
        }
        let calls: Vec<Callsign> = a.gws.iter().map(|g| g.gw.cfg.call.clone()).collect();
        for c in calls {
            let login = format!("user {} pass {} vers maarse-sim 1.0", aprs::call_text(&c), aprs::passcode(&c.call));
            a.push(0, "is-out", login, "APRS-IS login (passcode of the public algorithm)");
            a.push(0, "is-in", format!("# logresp {} verified, server SIM-CLOUD", aprs::call_text(&c)), "simulated APRS-IS server");
        }
        self.aprs = a;
        self.schedule(APRS_TICK_MS, Ev::AprsTick);
    }

    pub(crate) fn aprs_on(&self) -> bool {
        !self.aprs.gws.is_empty()
    }

    /// One step: stations move, beacon and talk; the gateways report nodes.
    pub(crate) fn aprs_tick(&mut self) {
        let now = self.now;
        // Stations.
        for si in 0..self.aprs.stations.len() {
            let (lat, lon) = {
                let s = &self.aprs.stations[si];
                if s.spec.route.len() >= 2 && s.spec.speed_kmh > 0.0 {
                    let pts: Vec<(f64, f64)> = s.spec.route.iter().map(|p| to_xy(p[0], p[1])).collect();
                    let (x, y) = along(&pts, s.spec.speed_kmh / 3.6 * now as f64 / 1000.0);
                    to_ll(x, y)
                } else {
                    (s.spec.lat, s.spec.lon)
                }
            };
            self.aprs.stations[si].lat = lat;
            self.aprs.stations[si].lon = lon;
            if now >= self.aprs.stations[si].next_beacon_ms {
                let every = self.aprs.stations[si].spec.beacon_s.max(MIN_BEACON_S) * 1000;
                self.aprs.stations[si].next_beacon_ms = now + every;
                self.aprs_station_beacon(si);
            }
            let says = self.aprs.stations[si].spec.says.clone();
            for (k, say) in says.iter().enumerate() {
                if !self.aprs.stations[si].says_done[k] && now as f64 >= say.t_s * 1000.0 {
                    self.aprs.stations[si].says_done[k] = true;
                    self.aprs_station_says(si, &say.to, &say.text);
                }
            }
        }
        // Gateways report Må:rse nodes.
        if self.aprs.comp_at == 0 || now >= self.aprs.comp_at + 60_000 {
            self.aprs.comp = self.components();
            self.aprs.comp_at = now.max(1);
        }
        for gi in 0..self.aprs.gws.len() {
            self.aprs_report_nodes(gi);
        }
        self.schedule(self.now + APRS_TICK_MS, Ev::AprsTick);
    }

    fn aprs_station_beacon(&mut self, si: usize) {
        let now = self.now;
        let (call, info, rf_only, lat, lon) = {
            let s = &self.aprs.stations[si];
            (s.call.clone(), station_info(s.lat, s.lon, &s.spec.symbol, &s.spec.comment), s.spec.rf_only, s.lat, s.lon)
        };
        let line = aprs::tnc2_line(&call, &["TCPIP*"], &info).replace(">APZMRS", ">APRS");
        self.aprs.stations[si].last_line = line.clone();
        self.aprs.stations[si].last_t = now;
        if !rf_only {
            self.aprs.push(now, "is-in", line, "beacon from the cloud");
            return;
        }
        // VHF only: heard by each gateway whose TNC is in range.
        let (sx, sy) = to_xy(lat, lon);
        let mut heard = false;
        for gi in 0..self.aprs.gws.len() {
            let g = &self.aprs.gws[gi];
            let n = &self.nodes[g.node];
            if g.rf && (n.x - sx).hypot(n.y - sy) <= g.rf_range_m {
                heard = true;
                let rf_line = aprs::tnc2_line(&call, &["WIDE1-1"], &info).replace(">APZMRS", ">APRS");
                self.aprs.gws[gi].stats.rf_in += 1;
                self.aprs.push(now, "rf-in", rf_line, format!("heard on the TNC of node {}", self.aprs.gws[gi].node));
            }
        }
        self.aprs.stations[si].heard_by_rf = heard;
    }

    fn aprs_station_says(&mut self, si: usize, to: &str, text: &str) {
        let now = self.now;
        self.aprs.msg_id += 1;
        let id = self.aprs.msg_id.to_string();
        let call = self.aprs.stations[si].call.clone();
        let rf_only = self.aprs.stations[si].spec.rf_only;
        let (sx, sy) = to_xy(self.aprs.stations[si].lat, self.aprs.stations[si].lon);
        self.aprs.stations[si].msgs_sent += 1;
        for gi in 0..self.aprs.gws.len() {
            let gcall = aprs::call_text(&self.aprs.gws[gi].gw.cfg.call);
            let to_text = if to.is_empty() { gcall.clone() } else { to.to_string() };
            let info = aprs::message_info(&to_text, text, Some(&id));
            let via_rf = rf_only;
            if via_rf {
                let n = &self.nodes[self.aprs.gws[gi].node];
                if !(self.aprs.gws[gi].rf && (n.x - sx).hypot(n.y - sy) <= self.aprs.gws[gi].rf_range_m) {
                    self.aprs.push(now, "rf-miss", aprs::tnc2_line(&call, &["WIDE1-1"], &info), "not heard: no TNC in range");
                    continue;
                }
            }
            let line = aprs::tnc2_line(&call, &[if via_rf { "WIDE1-1" } else { "TCPIP*" }], &info);
            self.aprs.push(now, if via_rf { "rf-in" } else { "is-in" }, line.clone(), if via_rf { "message over VHF" } else { "message from the cloud" });
            // The gateway sees it as text (through the AX.25 decoder when on RF).
            let pkt = if via_rf {
                let Ok(dest) = Callsign::parse("APRS") else { continue };
                let frame = aprs::ax25_encode(&call, &dest, &[], &info);
                aprs::ax25_decode(&frame)
            } else {
                aprs::parse_tnc2(&line)
            };
            let Some(pkt) = pkt else { continue };
            match self.aprs.gws[gi].gw.inbound(&pkt) {
                Some((from, text, ack)) => {
                    self.aprs.gws[gi].stats.msgs_in += 1;
                    if let Some(ack) = ack {
                        self.aprs.gws[gi].stats.acks_out += 1;
                        let shown = if via_rf { ack.replace("TCPIP*", "WIDE1-1") } else { ack.clone() };
                        self.aprs.push(now, if via_rf { "rf-out" } else { "is-out" }, shown, "ack");
                        if let Some(Body::Ack { .. }) = aprs::parse_tnc2(&ack).map(|p| p.body) {
                            self.aprs.stations[si].acked += 1;
                        }
                    }
                    let node = self.aprs.gws[gi].node;
                    let channel = self.aprs.gws[gi].channel;
                    let payload = format!("[APRS {from}] {text}").into_bytes();
                    if self.nodes[node].alive()
                        && let Ok(actions) = self.nodes[node].router.send_channel(channel, &payload)
                    {
                        self.apply(node, actions.into_iter().collect(), None);
                    }
                }
                None => self.aprs.gws[gi].stats.not_for_us += 1,
            }
        }
    }

    /// The gateway sends an object report for every node it knows and may.
    fn aprs_report_nodes(&mut self, gi: usize) {
        let now = self.now;
        let gnode = self.aprs.gws[gi].node;
        if !self.nodes[gnode].alive() {
            return;
        }
        let gcomp = self.aprs.comp.get(gnode).copied().unwrap_or(-1);
        let unix = UNIX_BASE + now / 1000;
        for i in 0..self.nodes.len() {
            let precision = precision_of(&self.sc.nodes[i].precision);
            if i == gnode && precision == Precision::Off {
                continue;
            }
            if !self.nodes[i].alive() || self.aprs.comp.get(i).copied().unwrap_or(-1) != gcomp {
                continue;
            }
            let (lat, lon) = to_ll(self.nodes[i].x, self.nodes[i].y);
            let p = Position { precision, lat_e7: (lat * 1e7) as i32, lon_e7: (lon * 1e7) as i32 };
            let name = if self.sc.nodes[i].label.is_empty() { self.nodes[i].kind.name().to_string() } else { self.sc.nodes[i].label.clone() };
            let addr = hex(&self.nodes[i].router.addr);
            let Some(line) = self.aprs.gws[gi].gw.position_line(now, unix, &addr, &name, &p) else {
                if precision == Precision::Off || (precision as u8) > (self.aprs.gws[gi].gw.cfg.finest as u8) {
                    self.aprs.gws[gi].stats.blocked.insert(i);
                }
                continue;
            };
            self.aprs.gws[gi].stats.positions_out += 1;
            self.aprs.accepted_by_cloud += 1;
            self.aprs.push(now, "is-out", line.clone(), format!("object for node {i} ({})", self.sc.nodes[i].precision));
            // The cloud accepts it and shows it on its map: read back through the real parser.
            if let Some(pk) = aprs::parse_tnc2(&line)
                && let Body::Position { lat, lon, name: Some(n), comment, .. } = pk.body
            {
                let key = n.trim().to_string();
                let o = self.aprs.objects.entry(key.clone()).or_insert(Object { name: key, lat, lon, t: now, line: String::new(), comment: String::new(), reports: 0 });
                o.lat = lat;
                o.lon = lon;
                o.t = now;
                o.line = line.clone();
                o.comment = comment;
                o.reports += 1;
                self.aprs.gws[gi].stats.objects_out = self.aprs.objects.len() as u64;
            }
            if self.aprs.gws[gi].rf {
                let call = self.aprs.gws[gi].gw.cfg.call.clone();
                if let (Some((_, info)), Ok(dest)) = (line.split_once(':'), Callsign::parse(aprs::TOCALL)) {
                    let digi = Callsign::parse("WIDE1-1").ok();
                    let frame = aprs::ax25_encode(&call, &dest, digi.as_slice(), info);
                    let ok = aprs::ax25_decode(&frame).is_some_and(|pk| pk.body == aprs::parse_info(info));
                    let rf_line = aprs::tnc2_line(&call, &["WIDE1-1"], info);
                    self.aprs.gws[gi].stats.rf_out += 1;
                    self.aprs.push(now, "rf-out", rf_line, format!("KISS frame of {} bytes{}", frame.len() + 2, if ok { "" } else { " (decode mismatch)" }));
                }
            }
        }
    }

    /// A channel message reached `node`: the gateway turns `@CALL text` into APRS
    /// messages; text that came from APRS is only counted.
    pub(crate) fn aprs_on_deliver(&mut self, node: usize, ptype: PacketType, dest: Address, payload: &[u8]) {
        if ptype != PacketType::Channel || self.aprs.gws.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(payload).into_owned();
        for gi in 0..self.aprs.gws.len() {
            if self.aprs.gws[gi].channel != dest {
                continue;
            }
            if text.starts_with("[APRS ") {
                self.aprs.gws[gi].stats.mesh_rx += 1;
                continue;
            }
            if self.aprs.gws[gi].node == node {
                self.aprs_channel_out(gi, &text);
            }
        }
    }

    fn aprs_channel_out(&mut self, gi: usize, text: &str) {
        let Some(rest) = text.strip_prefix('@') else { return };
        let Some((to, body)) = rest.split_once(' ') else { return };
        if Callsign::parse(to).is_err() || body.trim().is_empty() {
            return;
        }
        let now = self.now;
        let first = self.aprs.gws[gi].next_id;
        let lines = self.aprs.gws[gi].gw.outbound_message(to, body.trim(), first);
        self.aprs.gws[gi].next_id += lines.len() as u32;
        let station = self.aprs.stations.iter().position(|s| s.call.call.eq_ignore_ascii_case(to.split('-').next().unwrap_or("")) && aprs::call_text(&s.call).eq_ignore_ascii_case(to));
        let (gnode, rf) = (self.aprs.gws[gi].node, self.aprs.gws[gi].rf);
        let in_rf = station.is_some_and(|s| {
            let st = &self.aprs.stations[s];
            let (sx, sy) = to_xy(st.lat, st.lon);
            let n = &self.nodes[gnode];
            st.spec.rf_only && rf && (n.x - sx).hypot(n.y - sy) <= self.aprs.gws[gi].rf_range_m
        });
        let rf_only = station.is_some_and(|s| self.aprs.stations[s].spec.rf_only);
        for line in lines {
            self.aprs.gws[gi].stats.msgs_out += 1;
            let shown = if in_rf { line.replace("TCPIP*", "WIDE1-1") } else { line.clone() };
            if rf_only && !in_rf {
                self.aprs.push(now, "rf-miss", shown, "not sent: the station is VHF only and out of range of the TNC");
                continue;
            }
            self.aprs.push(now, if in_rf { "rf-out" } else { "is-out" }, shown, "channel text for an APRS station");
            // The station acknowledges at once; the gateway reads the ack with the real parser.
            if let (Some(s), Some(pk)) = (station, aprs::parse_tnc2(&line))
                && let Body::Message { id: Some(id), .. } = pk.body
            {
                let scall = self.aprs.stations[s].call.clone();
                let ack = aprs::tnc2_line(&scall, &[if in_rf { "WIDE1-1" } else { "TCPIP*" }], &aprs::ack_info(&aprs::call_text(&self.aprs.gws[gi].gw.cfg.call), &id));
                if let Some(Body::Ack { .. }) = aprs::parse_tnc2(&ack).map(|p| p.body) {
                    self.aprs.gws[gi].stats.acks_in += 1;
                    self.aprs.stations[s].acked += 1;
                    self.aprs.push(now, if in_rf { "rf-in" } else { "is-in" }, ack, "ack");
                }
            }
        }
    }

    /// A person types `text` on the mesh channel of gateway `gi` from `node`.
    pub fn aprs_chat(&mut self, node: usize, gi: usize, text: &str) -> Value {
        let Some(g) = self.aprs.gws.get(gi) else { return json!({"error": "no such gateway"}) };
        let channel = g.channel;
        if node >= self.nodes.len() || !self.nodes[node].alive() {
            return json!({"error": "node is not alive"});
        }
        let ok = match self.nodes[node].router.send_channel(channel, text.as_bytes()) {
            Ok(actions) => {
                self.apply(node, actions.into_iter().collect(), None);
                true
            }
            Err(_) => false,
        };
        // The sending node never gets its own packet delivered: if it is the gateway, act now.
        if ok && self.aprs.gws[gi].node == node {
            self.aprs_channel_out(gi, text);
        }
        json!({"sent": ok})
    }

    /// A station sends a message now (`to` empty: the gateway's callsign).
    pub fn aprs_say(&mut self, call: &str, to: &str, text: &str) -> Value {
        let Some(si) = self.aprs.stations.iter().position(|s| aprs::call_text(&s.call).eq_ignore_ascii_case(call)) else { return json!({"error": "no such station"}) };
        self.aprs_station_says(si, to, text);
        json!({"ok": true})
    }

    pub fn aprs_state(&self) -> Value {
        let a = &self.aprs;
        let gateways: Vec<Value> = a
            .gws
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let s = &g.stats;
                json!({"index": i, "node": g.node, "call": aprs::call_text(&g.gw.cfg.call), "channel": g.channel_name, "rf": g.rf, "rf_range_km": g.rf_range_m / 1000.0,
                    "finest": format!("{:?}", g.gw.cfg.finest), "min_interval_s": g.gw.cfg.min_interval_ms / 1000,
                    "positions_out": s.positions_out, "objects": s.objects_out, "msgs_in": s.msgs_in, "acks_out": s.acks_out,
                    "msgs_out": s.msgs_out, "acks_in": s.acks_in, "rf_out": s.rf_out, "rf_in": s.rf_in, "mesh_rx": s.mesh_rx,
                    "blocked": s.blocked.iter().copied().collect::<Vec<_>>(), "not_for_us": s.not_for_us})
            })
            .collect();
        let stations: Vec<Value> = a
            .stations
            .iter()
            .map(|s| json!({"call": aprs::call_text(&s.call), "lat": s.lat, "lon": s.lon, "symbol": s.spec.symbol, "comment": s.spec.comment, "rf_only": s.spec.rf_only,
                "last_line": s.last_line, "last_t": s.last_t, "msgs_sent": s.msgs_sent, "acked": s.acked, "heard_by_rf": s.heard_by_rf}))
            .collect();
        let objects: Vec<Value> = a.objects.values().map(|o| json!({"name": o.name, "lat": o.lat, "lon": o.lon, "t": o.t, "line": o.line, "comment": o.comment, "reports": o.reports})).collect();
        json!({"t": self.now, "on": !a.gws.is_empty(), "gateways": gateways, "stations": stations, "objects": objects, "log_next": a.log_next, "accepted_by_cloud": a.accepted_by_cloud})
    }

    /// What a phone on `node` reads from GET /api/aprs/stations: the stations its
    /// host's APRS gateway has heard (`on` is false when the node runs no gateway).
    pub fn phone_aprs(&self, node: usize) -> Value {
        if !self.aprs.gws.iter().any(|g| g.node == node) {
            return json!({"on": false, "stations": []});
        }
        let stations: Vec<Value> = self
            .aprs
            .stations
            .iter()
            .filter(|s| s.last_t > 0 && (!s.spec.rf_only || s.heard_by_rf))
            .map(|s| {
                json!({"call": aprs::call_text(&s.call), "lat": s.lat, "lon": s.lon, "symbol": s.spec.symbol, "comment": s.spec.comment,
                    "age_s": self.now.saturating_sub(s.last_t) / 1000, "via": if s.spec.rf_only { "vhf" } else { "aprs-is" }})
            })
            .collect();
        json!({"on": true, "stations": stations})
    }

    /// Log lines after number `since`, at most `max`.
    pub fn aprs_log(&self, since: u64, max: usize) -> Value {
        let lines: Vec<Value> = self.aprs.log.iter().filter(|l| l.i > since).take(max).map(|l| json!({"i": l.i, "t": l.t, "dir": l.dir, "line": l.line, "note": l.note})).collect();
        json!({"lines": lines, "next": self.aprs.log_next})
    }
}

/// A few stations around the first gateway (a car on the move, a weather
/// station, a VHF-only home station and a station that sends a message).
fn default_stations(x: f64, y: f64) -> Vec<AprsStation> {
    let at = |dx: f64, dy: f64| to_ll(x + dx * 1000.0, y + dy * 1000.0);
    let (clat, clon) = at(-25.0, -15.0);
    let (dlat, dlon) = at(30.0, 12.0);
    let (wlat, wlon) = at(12.0, 18.0);
    let (hlat, hlon) = at(6.0, -4.0);
    let (flat, flon) = at(-35.0, 25.0);
    vec![
        AprsStation { call: "OZ7SIM-9".into(), lat: clat, lon: clon, route: vec![[clat, clon], [dlat, dlon]], speed_kmh: 70.0, beacon_s: 120, comment: "Mobile".into(), symbol: "/>".into(), ..Default::default() },
        AprsStation { call: "OZ2WX".into(), lat: wlat, lon: wlon, beacon_s: 600, comment: "Weather station".into(), symbol: "/_".into(), ..Default::default() },
        AprsStation { call: "OZ5HAM".into(), lat: hlat, lon: hlon, beacon_s: 300, comment: "Home station on VHF".into(), symbol: "/-".into(), rf_only: true, says: vec![AprsSay { t_s: 400.0, text: "Hello from VHF".into(), to: String::new() }], ..Default::default() },
        AprsStation { call: "OZ9XYZ-7".into(), lat: flat, lon: flon, beacon_s: 900, comment: "Friend of the mesh".into(), symbol: "/[".into(), says: vec![AprsSay { t_s: 200.0, text: "Anyone on the mesh?".into(), to: String::new() }], ..Default::default() },
    ]
}
