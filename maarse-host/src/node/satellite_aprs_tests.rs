//! Whole-network tests of the satellite link and the APRS gateway, with real
//! `Node`s joined by in-process links.
//!
//! Run them (and read the numbers they print):
//!
//! ```text
//! cargo test -p maarse-host --bin maarse-host satellite_aprs_tests -- --nocapture --test-threads=1
//! ```
//!
//! The satellite is `SimSky` with a fixed seed (7) on a virtual clock that
//! advances 5 s per step, so the pass windows, latencies and budgets are the
//! same in every run. The nodes' own timers and key material are real (random
//! keys), so packet bytes differ between runs; the checked results do not.

use super::*;
use maarse_hostrules::satlink::{Budget, PassSchedule, SatCaps, SatLink, Side as SkySide, SimModem, SimSky, SkyConfig};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};

const SEED: u64 = 7;
/// Virtual seconds per step.
const STEP_S: u64 = 5;

struct Side {
    n: Node,
    ev: Receiver<Vec<u8>>,
    _dir: PathBuf,
}

fn side(name: &str, f: impl FnOnce(&mut Config)) -> Side {
    let dir = std::env::temp_dir().join(format!("maarse-sat-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let mut c = file_interop_tests::cfg(dir.clone());
    c.data_dir = dir.clone();
    f(&mut c);
    let mut n = Node::new(&c).unwrap();
    let (etx, ev) = channel();
    n.clients.insert(1, etx);
    Side { n, ev, _dir: dir }
}

/// Registers a link on `n` and returns what the node sends on it.
fn link(n: &mut Node, id: LinkId, name: &str) -> Receiver<Vec<u8>> {
    let (ltx, lrx) = channel();
    n.handle(In::LinkUp { id, name: name.into(), tx: ltx.into() });
    lrx
}

fn events(rx: &Receiver<Vec<u8>>) -> Vec<Event> {
    rx.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect()
}

fn ptype(p: &[u8]) -> PacketType {
    Header::decode(p).map(|(h, _)| h.ptype).unwrap()
}

/// A remote node R (satellite only), a ground host G (satellite + internet) and a far node F (internet).
struct Net {
    r: Side,
    g: Side,
    f: Side,
    r_sat_rx: Receiver<Vec<u8>>,
    g_sat_rx: Receiver<Vec<u8>>,
    g_tcp_rx: Receiver<Vec<u8>>,
    f_tcp_rx: Receiver<Vec<u8>>,
    r_sat: SatLink<SimModem>,
    g_sat: SatLink<SimModem>,
    sky: SimSky,
    now: u64,
    /// What R's node offered the satellite link, and what G's end received: (virtual second, packet type).
    offered: Vec<(u64, PacketType)>,
    arrived: Vec<(u64, PacketType)>,
    /// Events at F, with the virtual second they appeared.
    f_events: Vec<(u64, Event)>,
}

fn net(tag: &str, loss: u8) -> Net {
    let (mut r, mut g, mut f) = (side(&format!("{tag}-r"), |_| {}), side(&format!("{tag}-g"), |_| {}), side(&format!("{tag}-f"), |_| {}));
    let sky = SimSky::new(SkyConfig {
        caps: SatCaps { max_up: 340, max_down: 270 },
        passes: PassSchedule { period_s: 600, length_s: 120, offset_s: 100 },
        latency_s: 20,
        loss_percent: loss,
        seed: SEED,
    });
    let budget = Budget { per_window: 20, window_s: 3600 };
    let (mut r_sat, mut g_sat) = (SatLink::new(sky.modem(SkySide::Device), budget), SatLink::new(sky.modem(SkySide::Ground), budget));
    r_sat.urgent_channel = Some(bulletin::channel());
    g_sat.urgent_channel = Some(bulletin::channel());
    // Contacts that know each other (the keys were exchanged before the trip).
    r.n.known.insert(f.n.addr, f.n.identity.public());
    f.n.known.insert(r.n.addr, r.n.identity.public());
    let r_sat_rx = link(&mut r.n, 1, "satellite sim");
    let g_sat_rx = link(&mut g.n, 1, "satellite sim");
    let g_tcp_rx = link(&mut g.n, 2, "tcp in 10.0.0.2:5000");
    let f_tcp_rx = link(&mut f.n, 1, "tcp out 10.0.0.1:4242");
    Net { r, g, f, r_sat_rx, g_sat_rx, g_tcp_rx, f_tcp_rx, r_sat, g_sat, sky, now: 0, offered: vec![], arrived: vec![], f_events: vec![] }
}

impl Net {
    fn step(&mut self) {
        self.now += STEP_S;
        for p in self.r_sat_rx.try_iter().collect::<Vec<_>>() {
            self.offered.push((self.now, ptype(&p)));
            self.r_sat.submit(&p);
        }
        for p in self.g_sat_rx.try_iter().collect::<Vec<_>>() {
            self.g_sat.submit(&p);
        }
        for p in self.r_sat.tick(self.now) {
            self.r.n.handle(In::Packet { data: p, snr: 10, link: 1, open_channel: None });
        }
        for p in self.g_sat.tick(self.now) {
            self.arrived.push((self.now, ptype(&p)));
            self.g.n.handle(In::Packet { data: p, snr: 10, link: 1, open_channel: None });
        }
        // The internet link between G and F is instant.
        let hello = crate::links::REGION_HELLO;
        for p in self.g_tcp_rx.try_iter().collect::<Vec<_>>() {
            if !p.starts_with(&hello) {
                self.f.n.handle(In::Packet { data: p, snr: 10, link: 1, open_channel: None });
            }
        }
        for p in self.f_tcp_rx.try_iter().collect::<Vec<_>>() {
            if !p.starts_with(&hello) {
                self.g.n.handle(In::Packet { data: p, snr: 10, link: 2, open_channel: None });
            }
        }
        for s in [&mut self.r, &mut self.g, &mut self.f] {
            s.n.fire_timers();
        }
        let now = self.now;
        self.f_events.extend(self.f.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).map(|e| (now, e)));
        std::thread::sleep(Duration::from_millis(1));
    }

    fn run_until(&mut self, limit_s: u64, mut done: impl FnMut(&Net) -> bool) -> bool {
        while self.now < limit_s {
            self.step();
            if done(self) {
                return true;
            }
        }
        false
    }

    fn f_got_text(&self, wanted: &str) -> Option<u64> {
        self.f_events.iter().find_map(|(t, e)| match e {
            Event::DirectReceived { text, .. } if text.as_slice() == wanted.as_bytes() => Some(*t),
            _ => None,
        })
    }
}

fn count(v: &[(u64, PacketType)], t: PacketType) -> usize {
    v.iter().filter(|(_, p)| *p == t).count()
}

/// A message sent from the remote node reaches the far node, delayed to the
/// pass windows; chatter, file chunks and floods are kept off the link.
#[test]
fn a_message_crosses_the_satellite_and_bulk_stays_off() {
    let mut w = net("cross", 0);
    // Junk the node must keep off the satellite link: a flooded channel
    // message, a file chunk and a flood of someone else's route search.
    let chatter = encode(&Header::new(PacketType::Channel, Address([5; 16])), b"chatter").unwrap().to_vec();
    let chunk = encode(&Header::new(PacketType::Fragment, f_addr(&w)), &[7u8; 200]).unwrap().to_vec();
    let mut passing = Header::new(PacketType::PathRequest, Address([6; 16]));
    passing.hops = 3;
    let flood = encode(&passing, b"search").unwrap().to_vec();
    for p in [&chatter, &chunk, &flood] {
        w.r.n.send_links(p);
    }
    let dest = f_addr(&w);
    w.r.n.command(1, Command::SendDirect { req: 1, dest, text: text(b"hello from the field") });

    let arrived = w.run_until(6000, |w| w.f_got_text("hello from the field").is_some());
    let at = w.f_got_text("hello from the field");
    println!("SEED {SEED}: delivered at virtual second {at:?} (passes: 100-220, 700-820, ...; latency 20 s)");
    println!("offered to the satellite by R: {:?}", w.offered);
    println!("arrived at the ground end: {:?}", w.arrived);
    println!("budget used: R sent {} messages, G sent {}", w.r_sat.sent_messages, w.g_sat.sent_messages);
    assert!(arrived, "the message never reached the far node");

    // Delayed: nothing can leave before the first pass opens at second 100, and then 20 s of latency.
    let at = at.unwrap();
    assert!(at >= 120, "delivered at {at}: faster than the pass and latency allow");
    // Only the allowed kinds were offered to the link (the node's filter), and no bulk or chatter arrived.
    for (t, p) in &w.offered {
        assert!(
            matches!(p, PacketType::Announce | PacketType::PathRequest | PacketType::Data | PacketType::Ack | PacketType::PathResponse | PacketType::Carry),
            "{p:?} offered to the satellite at {t}"
        );
    }
    assert_eq!(count(&w.offered, PacketType::Fragment), 0, "a file chunk was offered to the satellite");
    assert_eq!(count(&w.offered, PacketType::Channel), 0, "chatter was offered to the satellite");
    assert_eq!(count(&w.arrived, PacketType::Fragment) + count(&w.arrived, PacketType::Channel), 0);
    // Passing route searches (hops > 0) stay off: the only request R offered is its own.
    assert!(count(&w.offered, PacketType::PathRequest) <= 2, "{:?}", w.offered);
}

fn f_addr(w: &Net) -> Address {
    w.f.n.addr
}

/// An alert sent from the remote node leaves before an older direct message
/// when the budget lets only one message through.
#[test]
fn alerts_cross_first_when_the_budget_is_tight() {
    let mut w = net("alert", 0);
    // Let the announces and searches of the start-up pass first.
    w.run_until(400, |_| false);
    w.r_sat = {
        let mut l = SatLink::new(w.sky.modem(SkySide::Device), Budget { per_window: 1, window_s: 100_000 });
        l.urgent_channel = Some(bulletin::channel());
        l
    };
    w.g_sat = {
        let mut l = SatLink::new(w.sky.modem(SkySide::Ground), Budget { per_window: 50, window_s: 100_000 });
        l.urgent_channel = Some(bulletin::channel());
        l
    };
    w.arrived.clear();
    let dest = f_addr(&w);
    let routed = encode(&Header::new(PacketType::Data, dest).with_path(maarse_core::packet::Path::from_slice(&[1, 2]).unwrap()), b"older direct").unwrap().to_vec();
    let alert = encode(&Header::new(PacketType::Channel, bulletin::channel()), b"alert body").unwrap().to_vec();
    w.r.n.send_links(&routed);
    w.r.n.send_links(&alert);
    w.run_until(1000, |w| !w.arrived.is_empty());
    println!("first packet at the ground end: {:?}", w.arrived);
    assert_eq!(w.arrived.first().map(|(_, p)| *p), Some(PacketType::Channel), "the alert was not first");
}

/// A file to a recipient reached over the satellite is refused with a plain explanation.
#[test]
fn files_are_refused_over_a_satellite_link() {
    let mut w = side("files", |_| {});
    let peer = Address([4; 16]);
    let _rx = link(&mut w.n, 1, "satellite sim");
    w.n.known.insert(peer, Identity::generate(&mut rand_core::OsRng).public());
    w.n.heard_via.insert(peer, (1, false, 1));
    w.n.command(1, Command::GetFileLimit { dest: peer });
    w.n.command(1, Command::FileBegin { req: 3, dest: peer, size: 2000, mime: text(b"image/webp"), name: text(b"a.webp") });
    let ev = events(&w.ev);
    let limit = ev.iter().find_map(|e| match e {
        Event::FileLimit { max_bytes, .. } => Some(*max_bytes),
        _ => None,
    });
    assert_eq!(limit, Some(0), "{ev:?}");
    let msg = ev.iter().find_map(|e| match e {
        Event::Error { req: 3, text, .. } => Some(String::from_utf8_lossy(text).to_string()),
        _ => None,
    });
    assert!(msg.as_deref().is_some_and(|m| m.contains("satellite")), "{ev:?}");
}

/// A scan is not sent to a satellite link (it is not a radio of our surroundings).
#[test]
fn a_satellite_link_is_not_a_local_radio() {
    assert!(quiet::local_radio("serial COM3"));
    assert!(!quiet::local_radio("satellite sim"));
    assert!(!crate::extra_links::is_backbone("satellite sim"));
}

// ---------- APRS gateway ----------

/// A mock APRS-IS server on loopback: after the login it pushes `push` and
/// reports every line it receives.
fn mock_aprs_is(push: Vec<String>) -> (String, Receiver<String>) {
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
        for l in push {
            s.write_all(format!("{l}\r\n").as_bytes()).unwrap();
        }
        loop {
            let mut l = String::new();
            if r.read_line(&mut l).unwrap_or(0) == 0 {
                return;
            }
            let _ = seen_tx.send(l.trim_end().to_string());
        }
    });
    (addr, seen_rx)
}

fn position_app_data(precision: u8, lat: f64, lon: f64) -> Vec<u8> {
    let mut p = side(&format!("pos{precision}"), |_| {});
    p.n.ext.sharing = maarse_core::companion::Sharing { precision, lat_e7: (lat * 1e7) as i32, lon_e7: (lon * 1e7) as i32, telemetry: false, moves: false, carry: false };
    p.n.app_data()
}

fn wait_line(rx: &Receiver<String>, what: &str, f: impl Fn(&str) -> bool) -> String {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if let Ok(l) = rx.recv_timeout(Duration::from_millis(100))
            && f(&l)
        {
            return l;
        }
    }
    panic!("no line on APRS-IS: {what}");
}

/// A Må:rse position appears as an APRS object under the gateway's callsign;
/// a position the person hides (or that is finer than allowed) never goes out;
/// an APRS message for the gateway shows up in the Må:rse channel, and a
/// channel text `@CALL text` goes to APRS.
#[test]
fn aprs_gateway_end_to_end() {
    let inbound = format!("OZ2DEF>APRS,TCPIP*:{}", maarse_hostrules::aprs::message_info("OZ1ABC-7", "hello gateway", Some("12")));
    let (addr, seen) = mock_aprs_is(vec![inbound]);
    let mut g = side("aprs-g", |c| {
        c.aprs = Some(crate::aprs::AprsConfig {
            is_addr: Some(addr.clone()),
            call: maarse_hostrules::aprs::Callsign::parse("OZ1ABC-7").unwrap(),
            passcode: Some(maarse_hostrules::aprs::passcode("OZ1ABC-7")),
            filter: "g/OZ1ABC-7".into(),
            finest: maarse_core::appdata::Precision::Km1,
            channel: Some("#aprs-test".into()),
            kiss: false,
        });
    });
    // A second node in the same channel, joined to the gateway by a link.
    let mut h = side("aprs-h", |_| {});
    for s in [&mut g, &mut h] {
        s.n.command(1, Command::JoinChannel { name: text(b"#aprs-test") });
    }
    let g_out = link(&mut g.n, 1, "tcp in 10.0.0.9:1");
    let h_out = link(&mut h.n, 1, "tcp out 10.0.0.9:2");
    let (tx, rx) = channel::<In>();
    g.n.ext.aprs.as_mut().unwrap().start(tx);
    let login = wait_line(&seen, "login", |l| l.starts_with("user "));
    println!("login line: {login}");
    assert!(login.contains("user OZ1ABC-7 pass ") && login.contains("filter g/OZ1ABC-7"), "{login}");

    // 1. Positions: the 1 km position goes out as an object; the hidden one and the precise one never do.
    let (km1, off, precise) = (Address([0x11; 16]), Address([0x22; 16]), Address([0x33; 16]));
    g.n.on_app_data(off, 1, &position_app_data(0, 56.1629, 10.2039));
    g.n.on_app_data(precise, 1, &position_app_data(3, 56.162939, 10.203921));
    g.n.on_app_data(km1, 1, &position_app_data(2, 56.1629, 10.2039));
    let obj = wait_line(&seen, "object", |l| l.contains(";M"));
    println!("object line: {obj}");
    assert!(obj.starts_with("OZ1ABC-7>APZMRS"), "{obj}");
    assert!(obj.contains("M11111111"), "wrong node: {obj}");
    // Give a wrongly sent hidden position time to show up, then check that none did.
    std::thread::sleep(Duration::from_millis(300));
    let extra: Vec<String> = seen.try_iter().collect();
    assert!(!extra.iter().any(|l| l.contains("M22222222") || l.contains("M33333333")), "a hidden or too precise position went out: {extra:?}");
    let st = g.n.ext.aprs.as_ref().unwrap().status.clone();
    assert_eq!((st.reports_out.load(std::sync::atomic::Ordering::Relaxed), st.hidden.load(std::sync::atomic::Ordering::Relaxed)), (1, 1));

    // 2. An APRS message for the gateway goes into the channel, and is acked on APRS.
    let packet = rx.recv_timeout(Duration::from_secs(10)).expect("no packet from APRS-IS");
    let In::Aprs(p) = packet else { panic!("not an APRS packet") };
    g.n.on_aprs(*p);
    let ack = wait_line(&seen, "ack", |l| l.contains(":OZ2DEF   :ack12"));
    println!("ack line: {ack}");
    for p in g_out.try_iter().collect::<Vec<_>>() {
        h.n.handle(In::Packet { data: p, snr: 10, link: 1, open_channel: None });
    }
    let got: Vec<Event> = events(&h.ev);
    let shown = got.iter().find_map(|e| match e {
        Event::ChannelReceived { text, .. } => Some(String::from_utf8_lossy(text).to_string()),
        _ => None,
    });
    println!("channel text at the other node: {shown:?}");
    assert_eq!(shown.as_deref(), Some("[APRS OZ2DEF] hello gateway"));

    // 3. Channel text that starts with @CALL goes to that APRS station; other text does not.
    let g_chan = *g.n.channels.iter().find(|(_, (n, _))| n == "#aprs-test").map(|(a, _)| a).unwrap();
    h.n.command(1, Command::SendChannel { req: 9, channel: g_chan, text: text(b"just a chat line") });
    h.n.command(1, Command::SendChannel { req: 10, channel: g_chan, text: text(b"@OZ2DEF see you at the harbour") });
    for p in h_out.try_iter().collect::<Vec<_>>() {
        g.n.handle(In::Packet { data: p, snr: 10, link: 1, open_channel: None });
    }
    let msg = wait_line(&seen, "outbound message", |l| l.contains(":OZ2DEF   :"));
    println!("outbound line: {msg}");
    assert!(msg.contains("see you at the harbour"), "{msg}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!seen.try_iter().any(|l| l.contains("just a chat line")), "ordinary channel text went to APRS");
}

/// Without a passcode the gateway only receives.
#[test]
fn aprs_without_passcode_sends_nothing() {
    let (addr, seen) = mock_aprs_is(vec![]);
    let mut g = side("aprs-ro", |c| {
        c.aprs = Some(crate::aprs::AprsConfig {
            is_addr: Some(addr),
            call: maarse_hostrules::aprs::Callsign::parse("OZ1ABC-7").unwrap(),
            passcode: None,
            filter: String::new(),
            finest: maarse_core::appdata::Precision::Km1,
            channel: None,
            kiss: false,
        });
    });
    let (tx, _rx) = channel::<In>();
    g.n.ext.aprs.as_mut().unwrap().start(tx);
    let login = wait_line(&seen, "login", |l| l.starts_with("user "));
    assert!(login.contains("pass -1"), "{login}");
    g.n.on_app_data(Address([0x11; 16]), 1, &position_app_data(2, 56.1629, 10.2039));
    std::thread::sleep(Duration::from_millis(500));
    assert!(seen.try_iter().next().is_none(), "a receive-only gateway sent a line");
}

/// Position packets heard on APRS-IS reach the stations table (the map layer)
/// and nothing goes back out because of them.
#[test]
fn aprs_stations_heard_for_the_map() {
    let _g = crate::aprs::STATIONS_TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let pos = "OZ9MAP-9>APRS,TCPIP*,qAC,T2TEST:!5609.00N/01012.00E[Map layer test".to_string();
    let (addr, seen) = mock_aprs_is(vec![pos]);
    let mut g = side("aprs-map", |c| {
        c.aprs = Some(crate::aprs::AprsConfig {
            is_addr: Some(addr),
            call: maarse_hostrules::aprs::Callsign::parse("OZ1ABC-7").unwrap(),
            passcode: None,
            filter: String::new(),
            finest: maarse_core::appdata::Precision::Km1,
            channel: None,
            kiss: false,
        });
    });
    let (tx, rx) = channel::<In>();
    g.n.ext.aprs.as_mut().unwrap().start(tx);
    wait_line(&seen, "login", |l| l.starts_with("user "));
    let In::Aprs(p) = rx.recv_timeout(Duration::from_secs(10)).expect("no packet from APRS-IS") else { panic!("not an APRS packet") };
    g.n.on_aprs(*p);
    let v: serde_json::Value = serde_json::from_str(&crate::aprs::stations_json()).unwrap();
    let s = v["stations"].as_array().unwrap().iter().find(|s| s["call"] == "OZ9MAP-9").expect("station missing");
    assert_eq!((s["via"].as_str(), s["symbol"].as_str(), s["comment"].as_str()), (Some("aprs-is"), Some("/["), Some("Map layer test")));
    assert!(s["age_s"].as_u64().unwrap() < 30);
    std::thread::sleep(Duration::from_millis(300));
    assert!(seen.try_iter().next().is_none(), "something was sent because of a heard station");
}
