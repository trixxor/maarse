//! Quiet sending and the active scan
//! (docs/superpowers/specs/2026-11-30-quiet-repeaters-scan-design.md).
//!
//! On the radio the host announces only every few hours (`--send-every`); on internet links it announces every ten
//! minutes as before, and passes another node's announce from the internet on to the radio at most once per interval
//! unless what it says changed.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use maarse_core::Address;
use maarse_core::companion::{Event, NO_UP_SNR, RadioConfig};
use maarse_core::packet::{Header, PacketType};
use maarse_core::router::Role;
use rand_core::{OsRng, RngCore};

use super::{Node, Only};

/// A radio of our own surroundings: not an internet link, not a long-distance trunk and not a satellite link. Only these carry scans.
pub(super) fn local_radio(link: &str) -> bool {
    !crate::extra_links::is_backbone(link) && !link.starts_with("trunk ") && !crate::satellite::is_satellite(link)
}

/// A node's key is asked for at most this often after it answered a scan.
const KEY_ASK_EVERY: Duration = Duration::from_secs(60);

/// How often a node sends by itself: the chosen time, or 6 h for a node that forwards and 12 h for a client.
pub(super) fn interval(chosen_s: Option<u32>, role: Role) -> Duration {
    let by_role = if role.forwards() { RadioConfig::FORWARDER_ANNOUNCE_S } else { RadioConfig::DEFAULT_ANNOUNCE_S };
    Duration::from_secs(chosen_s.unwrap_or(by_role) as u64)
}

/// What an announce says about its node: its app data, without the time, signature and stamp.
fn announce_says(payload: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    // Public keys (64), time (4), length (1), app data.
    let len = payload.get(68).copied().unwrap_or(0) as usize;
    payload.get(69..69 + len).unwrap_or_default().hash(&mut h);
    h.finish()
}

impl Node {
    pub(super) fn send_interval(&self) -> Duration {
        interval(self.send_every_s, self.router.role)
    }

    /// The announce that is due by the clock: internet links every time, the radio at its own interval.
    pub(super) fn periodic_announce(&mut self) {
        let only = if Instant::now() >= self.next_radio_announce { Only::All } else { Only::Backbone };
        self.announce_on(only);
        self.hello_to_internet();
    }

    /// Our neighbours on the internet hear from us as often as before (mail waiting, post office, time): there it
    /// costs no airtime. The radio gets none.
    pub(super) fn hello_to_internet(&mut self) {
        for action in self.router.hello_now(self.now_ms()) {
            if let maarse_core::Action::Transmit { packet, .. } = action {
                self.send_links_only(&packet, Only::Backbone);
            }
        }
    }

    /// An announce has just gone out on the radio: plan the next one and let a post office say what is waiting.
    pub(super) fn radio_announced(&mut self) {
        // Until a node that forwards is heard, every 15 minutes, so that a lonely node is found quickly.
        let found = self.router.neighbors.iter().any(|n| n.role.is_some_and(Role::forwards));
        let every = if found { self.send_interval() } else { Duration::from_secs(RadioConfig::BOOT_ANNOUNCE_S as u64).min(self.send_interval()) };
        // ±10 %, so nodes do not fall into step.
        let percent = 90 + OsRng.next_u32() % 21;
        self.next_radio_announce = Instant::now() + every * percent / 100;
        let actions = self.router.after_announce(self.now_ms());
        self.apply(actions.into_iter().collect());
    }

    /// Should this announce, which came over the internet, stay off our radio? Yes if the same node's announce went
    /// out there within the interval and says the same.
    pub(super) fn passed_on_recently(&mut self, packet: &[u8]) -> bool {
        let Some(link) = self.rx_link else { return false };
        if !self.links.get(&link).is_some_and(|(n, _)| crate::extra_links::is_backbone(n)) {
            return false;
        }
        let Ok((h, used)) = Header::decode(packet) else { return false };
        if h.ptype != PacketType::Announce || h.dest == self.addr {
            return false;
        }
        let says = announce_says(&packet[used..]);
        let every = self.send_interval() * 9 / 10;
        self.passed_on.retain(|_, (at, _)| at.elapsed() < every);
        if self.passed_on.get(&h.dest).is_some_and(|(_, before)| *before == says) {
            return true;
        }
        self.passed_on.insert(h.dest, (Instant::now(), says));
        false
    }

    /// A node answered a scan: tell the clients, and if a person asked, ask for its name when we do not know it.
    pub(super) fn on_scan_answer(&mut self, from: Address, role: Role, snr: i8, up_snr: Option<i8>, moving: bool) {
        let rssi = self.router.neighbors.get(from.path_id()).map_or(0, |n| n.rssi);
        self.broadcast(&Event::ScanAnswer { addr: from, role: role.as_u8(), snr, rssi, up_snr: up_snr.unwrap_or(NO_UP_SNR), moving });
        let asked_for = self.client_scan.is_some_and(|t| t.elapsed() < Duration::from_secs(10));
        if asked_for && !self.announce_cache.contains_key(&from) {
            self.ask_key(from);
        }
    }

    /// Asks the network who `a` is (a key request), at most once a minute for
    /// the same node.
    pub(super) fn ask_key(&mut self, a: Address) {
        self.key_asked.retain(|_, at| at.elapsed() < KEY_ASK_EVERY);
        if !self.key_asked.contains_key(&a) {
            self.key_asked.insert(a, Instant::now());
            let actions = self.router.request_key(a);
            self.apply(actions.into_iter().collect());
        }
    }

    /// The settings of a radio we scan with, when its modem has told them.
    pub(super) fn scan_radio(&self) -> Option<RadioConfig> {
        self.modem_radios.iter().find(|(id, _)| self.links.get(id).is_some_and(|(n, _)| local_radio(n))).map(|(_, c)| *c)
    }

    /// Asks the radio nodes in reach to answer, under the passing name `alias` if given; false if we asked moments
    /// ago or have no radio to ask over.
    pub(super) fn scan(&mut self, alias: Option<Address>) -> bool {
        let radio = self.links.values().any(|(n, _)| local_radio(n));
        let now = self.now_ms();
        let actions = match alias {
            Some(alias) => self.router.scan_as(alias, now),
            None => self.router.scan(now),
        };
        let sent = radio && !actions.is_empty();
        self.apply(actions.into_iter().collect());
        sent
    }

    /// Our position changed: scan once we have moved far enough.
    pub(super) fn moved_to(&mut self, lat_e7: i32, lon_e7: i32) {
        if (lat_e7, lon_e7) != (0, 0) && self.move_trigger.due(lat_e7, lon_e7, self.now_ms()) {
            let _ = self.scan(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::file_interop_tests::cfg;
    use crate::node::In;
    use maarse_core::packet::encode;
    use std::sync::mpsc::{Receiver, channel};

    /// A host with an internet link (1) and a radio (2), and what each is sent.
    fn host(name: &str) -> (Node, Receiver<Vec<u8>>, Receiver<Vec<u8>>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("maarse-quiet-{name}-{}", OsRng.next_u64()));
        let mut n = Node::new(&cfg(dir.clone())).unwrap();
        let (ta, ra) = channel();
        let (tb, rb) = channel();
        n.links.insert(1, ("tcp in 10.0.0.1:1".into(), ta.into()));
        n.links.insert(2, ("serial COM9".into(), tb.into()));
        (n, ra, rb, dir)
    }

    fn of_type(rx: &Receiver<Vec<u8>>, ptype: PacketType) -> usize {
        rx.try_iter().filter(|p| Header::decode(p).is_ok_and(|(h, _)| h.ptype == ptype)).count()
    }

    #[test]
    fn only_the_first_of_the_periodic_announces_goes_on_the_radio() {
        let (mut n, net, radio, dir) = host("periodic");
        n.periodic_announce();
        assert_eq!((of_type(&net, PacketType::Announce), of_type(&radio, PacketType::Announce)), (1, 1));
        n.periodic_announce();
        n.periodic_announce();
        assert_eq!((of_type(&net, PacketType::Announce), of_type(&radio, PacketType::Announce)), (2, 0));
        // Something changed: that goes everywhere at once.
        n.announce();
        assert_eq!(of_type(&radio, PacketType::Announce), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_announce_from_the_internet_reaches_the_radio_once_per_interval() {
        let (mut n, _net, _radio, dir) = host("passed");
        let from = |app: &[u8], time: u8| {
            let mut p = vec![9; 64];
            p.extend([time; 4]);
            p.push(app.len() as u8);
            p.extend(app);
            p.extend([0; 69]);
            encode(&Header::new(PacketType::Announce, Address([5; 16])), &p).unwrap()
        };
        n.rx_link = Some(1);
        assert!(!n.passed_on_recently(&from(b"a", 1)), "the first goes out");
        assert!(n.passed_on_recently(&from(b"a", 2)));
        assert!(!n.passed_on_recently(&from(b"b", 3)), "it says something new");
        // One heard on the radio is forwarded as before.
        n.rx_link = Some(2);
        assert!(!n.passed_on_recently(&from(b"b", 4)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A scan asked by another radio, as the packet it sends.
    fn somebody_asks() -> (maarse_core::PathId, Vec<u8>) {
        let mut other = maarse_core::Router::<32, 64>::new(Address([0x2a; 16]), Role::Client);
        let ask = other.scan(1_000);
        let packet = ask.iter().find_map(|a| match a {
            maarse_core::Action::Transmit { packet, .. } => Some(packet.to_vec()),
            _ => None,
        });
        (other.id, packet.unwrap())
    }

    fn answers_after(n: &mut Node) -> usize {
        let later = n.now_ms() + 10_000;
        n.router
            .tick(later)
            .iter()
            .filter(|a| matches!(a, maarse_core::Action::Transmit { packet, .. } if maarse_core::scan::is_scan(packet) && packet[18] != 0))
            .count()
    }

    #[test]
    fn internet_neighbours_still_hear_a_hello_and_the_radio_none() {
        let (mut n, net, radio, dir) = host("internet-hello");
        n.periodic_announce();
        let _ = (net.try_iter().count(), radio.try_iter().count());
        n.periodic_announce();
        assert_eq!((of_type(&net, PacketType::Hello), of_type(&radio, PacketType::Hello)), (1, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_direct_probe_goes_out_once_on_our_own_radio_only() {
        let (mut n, net, radio, dir) = host("direct-probe");
        let (tc, trunk) = channel();
        n.links.insert(3, ("trunk COM7".into(), tc.into()));
        // The target was last heard over the internet, through a repeater.
        let dest = Address([7; 16]);
        n.heard_via.insert(dest, (1, true, 1));
        n.router.add_route(dest, maarse_core::packet::Path::from_slice(&[0x1234]).unwrap(), n.now_ms());
        assert!(n.ext_command(1, maarse_core::companion::Command::TraceRoute { req: 4, dest, via: maarse_core::companion::TRACE_DIRECT }).is_none());
        let sent: Vec<_> = radio.try_iter().filter_map(|p| Header::decode(&p).ok().map(|(h, _)| h)).collect();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].ptype == PacketType::Probe && sent[0].path.as_ref().is_some_and(|p| p.is_empty()));
        assert_eq!((net.try_iter().count(), trunk.try_iter().count()), (0, 0));
        assert!(n.router.has_route(&dest), "the known route stays");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scans_travel_by_radio_only() {
        let (mut n, net, radio, dir) = host("radio-only");
        let (tc, trunk) = channel();
        n.links.insert(3, ("trunk COM7".into(), tc.into()));
        assert!(n.scan(None));
        assert_eq!((of_type(&net, PacketType::Hello), of_type(&trunk, PacketType::Hello), of_type(&radio, PacketType::Hello)), (0, 0, 1));
        // A question that comes over the internet or a long-distance trunk is not for us.
        let (id, ask) = somebody_asks();
        for link in [1, 3] {
            n.handle(In::Packet { data: ask.clone(), snr: 8, link, open_channel: None });
            assert!(n.router.neighbors.get(id).is_none(), "link {link}");
        }
        assert_eq!(answers_after(&mut n), 0);
        // The same heard on the radio is answered.
        n.handle(In::Packet { data: ask, snr: 8, link: 2, open_channel: None });
        assert!(n.router.neighbors.get(id).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_started_scan_says_what_the_modem_radio_is_set_to() {
        let (mut n, _net, _radio, dir) = host("modem");
        let (tx, client) = channel();
        n.clients.insert(1, tx);
        let frame = Event::Radio(RadioConfig::EU_DEFAULT).encode();
        n.handle(In::ModemFrame { link: 2, frame: frame[2..].to_vec() });
        let started = |client: &Receiver<Vec<u8>>| {
            client.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).find(|e| matches!(e, Event::ScanStarted { .. }))
        };
        let _ = n.ext_command(1, maarse_core::companion::Command::Scan { alias: None });
        assert_eq!(started(&client), Some(Event::ScanStarted { sent: true, radio: Some(RadioConfig::EU_DEFAULT) }));
        let _ = std::fs::remove_dir_all(dir);
        // Without a radio nothing goes out.
        let (mut n, _net, _radio, dir) = host("no-radio");
        n.links.remove(&2);
        let (tx, client) = channel();
        n.clients.insert(1, tx);
        let _ = n.ext_command(1, maarse_core::companion::Command::Scan { alias: None });
        assert_eq!(started(&client), Some(Event::ScanStarted { sent: false, radio: None }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_scan_answer_reaches_the_clients_and_an_unknown_name_is_asked_once() {
        let (mut n, _net, radio, dir) = host("answer");
        let (tx, client) = channel();
        n.clients.insert(1, tx);
        let who = Address([6; 16]);
        // Nobody asked (the scan after a start): no airtime is spent on a name.
        n.on_scan_answer(who, Role::Repeater, 4, None, false);
        assert_eq!(of_type(&radio, PacketType::KeyRequest), 0);
        client.try_iter().count();
        n.client_scan = Some(Instant::now());
        n.on_scan_answer(who, Role::Repeater, 5, Some(-3), true);
        n.on_scan_answer(who, Role::Repeater, 6, None, false);
        let events: Vec<Event> = client.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).filter(|e| matches!(e, Event::ScanAnswer { .. })).collect();
        assert_eq!(
            events,
            [
                Event::ScanAnswer { addr: who, role: 1, snr: 5, rssi: 0, up_snr: -3, moving: true },
                Event::ScanAnswer { addr: who, role: 1, snr: 6, rssi: 0, up_snr: NO_UP_SNR, moving: false },
            ]
        );
        assert_eq!(of_type(&radio, PacketType::KeyRequest), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn forwarding_nodes_send_every_six_hours_unless_told_otherwise() {
        assert_eq!(interval(None, Role::Anchor), Duration::from_secs(6 * 3600));
        assert_eq!(interval(None, Role::Repeater), Duration::from_secs(6 * 3600));
        assert_eq!(interval(None, Role::Client), Duration::from_secs(12 * 3600));
        assert_eq!(interval(Some(900), Role::Anchor), Duration::from_secs(900));
    }

    #[test]
    fn announce_content_ignores_time_signature_and_stamp() {
        let announce = |time: u8, app: &[u8], tail: u8| {
            let mut p = vec![9; 64];
            p.extend([time; 4]);
            p.push(app.len() as u8);
            p.extend(app);
            p.extend([tail; 69]);
            p
        };
        assert_eq!(announce_says(&announce(1, b"name", 2)), announce_says(&announce(7, b"name", 8)));
        assert_ne!(announce_says(&announce(1, b"name", 2)), announce_says(&announce(1, b"nama", 2)));
    }
}
