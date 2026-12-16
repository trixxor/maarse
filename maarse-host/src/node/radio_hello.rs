//! The announce sent because a radio link came up.
//!
//! A link can come and go every few seconds (a phone's Bluetooth radio at the edge of reach), and each announce costs
//! airtime here and, passed on by others, far beyond. So a link says hello only when its radio has really answered on
//! it, and only when that radio has not been in touch for [`AWAY`].

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::{Node, Only};
use crate::LinkId;

/// A radio that was gone for less than this has nothing new to tell its neighbours: the clock's announces are enough.
const AWAY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct RadioHello {
    /// Links whose radio has not answered yet.
    silent: HashSet<LinkId>,
    /// When the radio of each link name was last in touch (set when its link goes down).
    lost: HashMap<String, Instant>,
}

/// The same radio keeps its key across reconnects. A Wi-Fi modem connects from a new port every time.
fn key(name: &str) -> &str {
    match name.strip_prefix("wifi-modem ") {
        Some(_) => name.rsplit_once(':').map_or(name, |(host, _)| host),
        None => name,
    }
}

impl Node {
    /// A radio link came up. Behind a modem bridge (`--modem-tcp`) the connection can be there while the radio is not,
    /// so that kind waits for the radio's first answer; the others are the radio itself.
    pub(super) fn radio_link_up(&mut self, id: LinkId) {
        self.radio_hello.silent.insert(id);
        if !self.links.get(&id).is_some_and(|(n, _)| n.starts_with("modem ")) {
            self.radio_answered(id);
        }
    }

    /// Something came from the radio on this link.
    pub(super) fn radio_answered(&mut self, id: LinkId) {
        if !self.radio_hello.silent.remove(&id) {
            return;
        }
        let Some((name, _)) = self.links.get(&id) else { return };
        if self.radio_hello.lost.get(key(name)).is_none_or(|t| t.elapsed() >= AWAY) {
            self.announce_on(Only::All);
            self.mail_sync_for_link();
        }
    }

    /// Call before the link is removed.
    pub(super) fn radio_link_down(&mut self, id: LinkId) {
        // A link on which the radio never answered says nothing about when the radio was last there.
        if self.radio_hello.silent.remove(&id) {
            return;
        }
        if let Some((name, _)) = self.links.get(&id)
            && !crate::extra_links::is_backbone(name)
        {
            self.radio_hello.lost.insert(key(name).to_string(), Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::file_interop_tests::cfg;
    use crate::node::In;
    use maarse_core::packet::{Header, PacketType};
    use rand_core::{OsRng, RngCore};
    use std::sync::mpsc::{Receiver, channel};

    const BRIDGE: &str = "modem 127.0.0.1:47081";

    fn node(name: &str) -> (Node, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("maarse-hello-{name}-{}", OsRng.next_u64()));
        (Node::new(&cfg(dir.clone())).unwrap(), dir)
    }

    fn up(n: &mut Node, id: LinkId, name: &str) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        n.handle(In::LinkUp { id, name: name.into(), tx: tx.into() });
        rx
    }

    /// The radio answers the host's question about its counters.
    fn answer(n: &mut Node, link: LinkId) {
        let frame = maarse_core::companion::Event::Stats { items: Default::default() }.encode()[2..].to_vec();
        n.handle(In::ModemFrame { link, frame });
    }

    fn announces(rx: &Receiver<Vec<u8>>) -> usize {
        rx.try_iter().filter(|p| Header::decode(p).is_ok_and(|(h, _)| h.ptype == PacketType::Announce)).count()
    }

    #[test]
    fn a_flapping_bluetooth_link_announces_once() {
        let (mut n, dir) = node("flap");
        let mut sent = 0;
        for id in 1..20 {
            let rx = up(&mut n, id, BRIDGE);
            answer(&mut n, id);
            answer(&mut n, id);
            sent += announces(&rx);
            n.handle(In::LinkDown { id });
        }
        assert_eq!(sent, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bridge_without_its_radio_announces_nothing_anywhere() {
        let (mut n, dir) = node("absent");
        let internet = up(&mut n, 100, "tcp out 10.0.0.1:1");
        announces(&internet);
        for id in 1..10 {
            let rx = up(&mut n, id, BRIDGE);
            assert_eq!(announces(&rx), 0);
            n.handle(In::LinkDown { id });
        }
        assert_eq!(announces(&internet), 0, "attempts to reach the radio are not news for the internet either");
        // The radio appears: one hello.
        let rx = up(&mut n, 10, BRIDGE);
        answer(&mut n, 10);
        assert_eq!(announces(&rx), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_radio_that_was_away_for_long_says_hello_again() {
        let (mut n, dir) = node("away");
        let rx = up(&mut n, 1, "serial COM9");
        assert_eq!(announces(&rx), 1, "a USB radio is there as soon as its port opens");
        n.handle(In::LinkDown { id: 1 });
        let rx = up(&mut n, 2, "serial COM9");
        assert_eq!(announces(&rx), 0);
        n.handle(In::LinkDown { id: 2 });
        // Time cannot be moved forward, so the memory of the loss is moved back (not possible just after a boot).
        let Some(long_ago) = Instant::now().checked_sub(AWAY) else { return };
        n.radio_hello.lost.insert("serial COM9".into(), long_ago);
        let rx = up(&mut n, 3, "serial COM9");
        assert_eq!(announces(&rx), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wifi_modem_on_a_new_port_is_the_same_radio() {
        let (mut n, dir) = node("wifi");
        let rx = up(&mut n, 1, "wifi-modem 10.0.0.9:50001");
        assert_eq!(announces(&rx), 1);
        n.handle(In::LinkDown { id: 1 });
        let rx = up(&mut n, 2, "wifi-modem 10.0.0.9:50002");
        assert_eq!(announces(&rx), 0);
        // Another radio has not said hello yet.
        let rx = up(&mut n, 3, "wifi-modem 10.0.0.10:50003");
        assert_eq!(announces(&rx), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
