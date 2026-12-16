//! Handing our own messages to a post office, and asking for our own mail.
//!
//! **Our messages.** Our own post office takes a copy and delivers it when the recipient turns up. That copy is on
//! this device only, so the app is told [`Event::Held`] ("not delivered yet"), not "waiting in a post office". The
//! latter ([`Event::Deposited`]) needs another host to confirm that it holds the message; we try until one does. A
//! maarse-server is a post office that stays on, so its own copy counts. What is still on its way is kept in
//! `outbox.bin` from the moment it is queued, so that a restart does not lose it or end the attempts.
//!
//! **Our mail.** Post offices deliver when they hear us. One that does not hear us (no packet link to where we are,
//! or our announce was lost) only delivers when asked: replica hosts over the internet, which costs no airtime, and
//! post offices nearby with a `MailSync`, rate limited.

use std::fs;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use maarse_core::Address;
use maarse_core::companion::Event;
use maarse_core::dedup::packet_id;
use maarse_core::packet::PacketType;
use maarse_core::router::{RETRY_AT_MS, RETRY_LAST_MS, RETRY_WINDOW_MS};

use super::{Node, Only, OutMsg, short};
use crate::LinkId;

/// How soon to look again when no other post office is known.
const NO_OFFICE_RETRY: Duration = Duration::from_secs(15);
/// The longest time between two attempts to hand a copy on (they double from a minute).
const RETRY_MAX: Duration = Duration::from_secs(15 * 60);
/// A new internet link is tried this much later, when the first lookups are done.
const AFTER_LINK: Duration = Duration::from_secs(5);
const OWN_MAIL_AFTER_LINK: Duration = Duration::from_secs(20);
/// At most one question to the replicas, and one `MailSync` because of a link, in this time.
const ASK_MIN: Duration = Duration::from_secs(10 * 60);
/// A post office's hello that names us is answered at most this often (as the firmware does).
const HINT_MIN: Duration = Duration::from_secs(60);
const ASK_EVERY: Duration = Duration::from_secs(6 * 3600);

const HELD: u8 = 1;
const DEPOSITED: u8 = 2;
const TOLD: u8 = 4;
const PROOF: u8 = 8;
/// ID (8) | recipient (16) | sent (8) | flags (1) | proof (8) | length (2)
const HEADER: usize = 43;
const FILE: &str = "outbox.bin";

#[derive(Default)]
pub(super) struct Asking {
    /// An internet link came up: ask the replicas at this time.
    replicas_due: Option<Instant>,
    replicas_last: Option<Instant>,
    radio_last: Option<Instant>,
    /// The post office we named last.
    home: Option<u16>,
}

impl Node {
    /// A message from one of our users has not been acknowledged in time: we keep a copy and hand copies to the
    /// recipient's replica hosts, until one of them confirms it.
    pub(super) fn try_deposit(&mut self, msg_id: u64) {
        let Some(m) = self.outbox.get(&msg_id) else { return };
        if m.deposited || !Self::fits_deposit(m.mail_sealed.len()) || !Self::valid_mail_size(&m.mail_sealed) {
            return;
        }
        let (dest, sealed, mut held) = (m.dest, m.mail_sealed.clone(), m.held);
        let others = !self.mail_replicas(&dest).is_empty();
        if let Some(m) = self.outbox.get_mut(&msg_id) {
            let wait = if others {
                m.tries = m.tries.saturating_add(1);
                (Duration::from_secs(60) * (1 << (m.tries - 1).min(4))).min(RETRY_MAX)
            } else {
                NO_OFFICE_RETRY
            };
            m.next_deposit = Some(Instant::now() + wait);
        }
        if !held {
            held = self.store_mail_local(dest, sealed.clone(), true, false);
            if held {
                if let Some(m) = self.outbox.get_mut(&msg_id) {
                    m.held = true;
                }
                // Our post office delivers it from here: one path at a time.
                let now = self.now_ms();
                self.router.post_office_holds(msg_id, dest, &sealed, false, now);
            }
        } else if !self.mailbox.get(&dest).is_some_and(|b| b.contains_key(&packet_id(PacketType::Data, &dest, &sealed))) {
            // Our copy has been delivered (or has expired): there is nothing to hand on.
            return;
        }
        if held && self.backbone {
            self.mark_mail_deposited(msg_id);
            self.replicate_mail(dest, sealed, None);
            return;
        }
        if let Some(m) = self.outbox.get_mut(&msg_id)
            && !m.told
        {
            m.told = true;
            self.log(format!("message to {}: not delivered yet, no other post office has it", short(&dest)));
            self.broadcast(&Event::Held { msg_id });
            self.save_outbox();
        }
        self.replicate_mail(dest, sealed, Some(msg_id));
    }

    /// Messages of ours that nobody else holds and that are not acknowledged.
    /// The router sends them again by itself; one that waits in our own post
    /// office is tried from there at the same times. After the window the app
    /// is told it was not delivered (our post office still hands it over if
    /// the recipient turns up).
    pub(super) fn retry_outgoing(&mut self) {
        let window = Duration::from_millis(RETRY_WINDOW_MS);
        let mut again = Vec::new();
        let mut over = Vec::new();
        for (id, m) in &mut self.outbox {
            if m.deposited || m.given_up {
                continue;
            }
            let age = m.sent.elapsed().unwrap_or_default();
            if age >= window && !self.router.is_carrying(*id) {
                m.given_up = true;
                over.push((*id, m.dest));
                continue;
            }
            let passed = RETRY_AT_MS.iter().chain([&RETRY_LAST_MS]).filter(|t| age >= Duration::from_millis(**t)).count() as u8;
            if m.held && passed > m.again && age < window {
                m.again = passed;
                again.push(m.dest);
            }
        }
        again.sort_by_key(|a| a.0);
        again.dedup();
        for dest in again {
            self.flush_mailbox(dest);
        }
        for (id, dest) in over {
            self.log(format!("message to {}: not delivered in {} hours", short(&dest), RETRY_WINDOW_MS / 3_600_000));
            self.broadcast(&Event::Undelivered { msg_id: id });
        }
    }

    /// Another host (or this server) has the message and delivers it from here.
    pub(super) fn mark_mail_deposited(&mut self, msg_id: u64) {
        if let Some(m) = self.outbox.get_mut(&msg_id)
            && !m.deposited
        {
            m.deposited = true;
            let now = self.now_ms();
            // Only the post office's bytes travel from now on. Once more from us
            // if we find the recipient; a server delivers from its own post office.
            if let Some(m) = self.outbox.get(&msg_id) {
                let (dest, sealed, proof) = (m.dest, m.mail_sealed.clone(), m.mail_proof);
                if let Some(p) = proof {
                    self.router.expect_proof(packet_id(PacketType::Data, &dest, &sealed), p);
                }
                self.router.post_office_holds(msg_id, dest, &sealed, !self.backbone, now);
            }
            self.counters.deposits += 1;
            self.broadcast(&Event::Deposited { msg_id });
            self.save_outbox();
        }
    }

    /// A message of one of our users is on its way. It is saved at once: a restart before the first handover (45 s)
    /// must not lose it.
    pub(super) fn queue_outgoing(&mut self, msg_id: u64, m: OutMsg) {
        self.outbox.insert(msg_id, m);
        self.save_outbox();
    }

    /// The message needs nothing more from us.
    pub(super) fn forget_outgoing(&mut self, msg_id: u64) {
        if self.outbox.remove(&msg_id).is_some() {
            self.save_outbox();
        }
    }

    pub(super) fn save_outbox(&self) {
        let mut b = Vec::new();
        for (id, m) in &self.outbox {
            let flags = (u8::from(m.held) * HELD)
                | (u8::from(m.deposited) * DEPOSITED)
                | (u8::from(m.told) * TOLD)
                | (u8::from(m.mail_proof.is_some()) * PROOF);
            b.extend_from_slice(&id.to_le_bytes());
            b.extend_from_slice(&m.dest.0);
            b.extend_from_slice(&m.sent.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().to_le_bytes());
            b.push(flags);
            b.extend_from_slice(&m.mail_proof.unwrap_or_default());
            b.extend_from_slice(&(m.mail_sealed.len() as u16).to_le_bytes());
            b.extend_from_slice(&m.mail_sealed);
        }
        if let Err(e) = crate::private_file::write(&self.data_dir.join(FILE), &b, false) {
            eprintln!("Could not save {FILE}: {e}");
        }
    }

    pub(super) fn load_outbox(&mut self) {
        let b = fs::read(self.data_dir.join(FILE)).unwrap_or_default();
        let mut rest = &b[..];
        while let Some((head, tail)) = rest.split_at_checked(HEADER) {
            let word = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().unwrap_or_default());
            let len = u16::from_le_bytes([head[41], head[42]]) as usize;
            let (Some((sealed, next)), Some(dest)) = (tail.split_at_checked(len), Address::from_slice(&head[8..24])) else { break };
            let flags = head[32];
            let proof = (flags & PROOF != 0).then(|| head[33..41].try_into().unwrap_or_default());
            let mut m = OutMsg::new(dest, proof, sealed.to_vec());
            m.sent = UNIX_EPOCH + Duration::from_secs(word(24));
            m.held = flags & HELD != 0;
            m.deposited = flags & DEPOSITED != 0;
            m.told = flags & TOLD != 0;
            self.outbox.insert(word(0), m);
            rest = next;
        }
    }

    /// An internet link came up.
    pub(super) fn internet_link_up(&mut self) {
        let soon = Instant::now() + AFTER_LINK;
        for m in self.outbox.values_mut().filter(|m| m.told && !m.deposited) {
            if m.next_deposit.is_some_and(|t| t > soon) {
                m.next_deposit = Some(soon);
            }
        }
        self.asking.replicas_due.get_or_insert(Instant::now() + OWN_MAIL_AFTER_LINK);
    }

    /// Housekeeping: ask for our own mail when it is time.
    pub(super) fn ask_for_mail(&mut self) {
        let due = self.asking.replicas_due.is_some_and(|t| Instant::now() >= t)
            && self.asking.replicas_last.is_none_or(|t| t.elapsed() >= ASK_MIN)
            || self.asking.replicas_last.is_some_and(|t| t.elapsed() >= ASK_EVERY);
        if due
            && self.tx.is_some()
            && self.links.values().any(|(n, _)| crate::extra_links::is_backbone(n))
            && !self.mail_replicas(&self.addr).is_empty()
        {
            self.asking.replicas_due = None;
            self.asking.replicas_last = Some(Instant::now());
            self.fetch_mail(self.addr, Vec::new());
        }
        // Over the radio, as a radio node does: a new home post office, and every six hours.
        let home = self.router.best_post_office(self.now_ms()).map(|h| h.0);
        if home.is_some() && home != self.asking.home || self.asking.radio_last.is_some_and(|t| t.elapsed() >= ASK_EVERY) {
            self.radio_mail_sync(ASK_MIN);
        }
    }

    /// "Do you have mail for me?" over the radio, unless asked less than `min` ago.
    fn radio_mail_sync(&mut self, min: Duration) {
        if self.asking.radio_last.is_some_and(|t| t.elapsed() < min)
            || !self.links.values().any(|(n, _)| super::quiet::local_radio(n))
        {
            return;
        }
        let now = self.now_ms();
        let home = self.router.best_post_office(now).map(|h| h.0);
        self.asking.home = home;
        self.asking.radio_last = Some(Instant::now());
        let actions = self.router.request_mail(home, &[]);
        self.apply(actions.into_iter().collect());
    }

    /// A radio link came up that had been gone long enough to say hello.
    pub(super) fn mail_sync_for_link(&mut self) {
        self.radio_mail_sync(ASK_MIN);
    }

    /// A post office's hello or answer on `link` says it has mail for us.
    pub(super) fn mail_hint(&mut self, link: LinkId) {
        if !self.links.get(&link).is_some_and(|(n, _)| crate::extra_links::is_backbone(n)) {
            return self.radio_mail_sync(HINT_MIN);
        }
        // Heard on the internet: answer there, at no cost in airtime.
        let home = self.router.best_post_office(self.now_ms()).map(|h| h.0);
        for action in self.router.request_mail(home, &[]) {
            if let maarse_core::Action::Transmit { packet, .. } = action {
                self.send_links_only(&packet, Only::Backbone);
            }
        }
    }

    /// Our own mail, fetched from the replicas. They keep their copies until they expire, so what we have read is
    /// skipped (no second message, no second receipt).
    pub(super) fn open_own_mail(&mut self, items: Vec<Vec<u8>>) {
        let mut new = 0;
        for sealed in items {
            let rid = maarse_core::mail::receipt_id(&self.addr, &sealed);
            if !Self::valid_mail_size(&sealed) || self.seen.sender(rid).is_some() {
                continue;
            }
            if self.receipt_wanted.len() >= 256 {
                self.receipt_wanted.clear();
            }
            self.receipt_wanted.insert(rid);
            self.router.info = maarse_core::router::MsgInfo { known: true, via: maarse_core::router::VIA_POST_OFFICE, ..Default::default() };
            self.open_direct(sealed, 0, true);
            self.router.info.known = false;
            new += 1;
        }
        if new > 0 {
            self.log(format!("fetched {new} message(s) for us from the post offices"));
        }
    }
}

/// How long a message we sent is remembered: as long as a copy may wait, if we are trying to deliver it or have left
/// it at a post office, so that its receipt can still be matched.
pub(super) fn still_ours(m: &OutMsg) -> bool {
    let keep = if m.told || m.deposited { super::MAILBOX_TTL } else { Duration::from_millis(RETRY_WINDOW_MS) + Duration::from_secs(600) };
    SystemTime::now().duration_since(m.sent).unwrap_or_default() < keep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::file_interop_tests::cfg;
    use crate::node::{In, Pending};
    use maarse_core::packet::Header;
    use rand_core::{OsRng, RngCore};
    use std::sync::mpsc::{Receiver, channel};

    fn folder(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("maarse-handover-{name}-{}", OsRng.next_u64()))
    }

    fn node(dir: &std::path::Path, server: bool) -> (Node, Receiver<Vec<u8>>) {
        let mut c = cfg(dir.to_path_buf());
        c.backbone = server;
        let mut n = Node::new(&c).unwrap();
        let (tx, rx) = channel();
        n.clients.insert(1, tx);
        (n, rx)
    }

    fn events(rx: &Receiver<Vec<u8>>) -> Vec<Event> {
        rx.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect()
    }

    fn unanswered(n: &mut Node, msg_id: u64) {
        n.outbox.insert(msg_id, OutMsg::new(Address([8; 16]), None, b"sealed for someone away".to_vec()));
        n.awaiting.insert(msg_id, Pending::Message);
        n.try_deposit(msg_id);
    }

    #[test]
    fn our_own_copy_alone_is_not_a_post_office_unless_we_are_a_server() {
        for server in [false, true] {
            let dir = folder("own");
            let (mut n, rx) = node(&dir, server);
            unanswered(&mut n, 5);
            let got = events(&rx);
            assert_eq!(got.iter().any(|e| matches!(e, Event::Deposited { msg_id: 5 })), server, "server {server}: {got:?}");
            assert_eq!(got.iter().any(|e| matches!(e, Event::Held { msg_id: 5 })), !server, "server {server}: {got:?}");
            // Another host says it has it.
            n.handle(In::MailReplicated { msg_id: 5 });
            assert_eq!(events(&rx).iter().any(|e| matches!(e, Event::Deposited { .. })), !server);
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_message_nobody_took_is_reported_not_delivered_after_four_hours_once() {
        let dir = folder("window");
        let (mut n, rx) = node(&dir, false);
        unanswered(&mut n, 5);
        let _ = events(&rx);
        for (age, told) in [(3 * 3600, 0), (4 * 3600 + 1, 1)] {
            n.outbox.get_mut(&5).unwrap().sent = SystemTime::now() - Duration::from_secs(age);
            n.retry_outgoing();
            n.retry_outgoing();
            assert_eq!(events(&rx).iter().filter(|e| matches!(e, Event::Undelivered { msg_id: 5 })).count(), told, "after {age} s");
        }
    }

    #[test]
    fn an_acknowledgement_of_the_post_offices_copy_counts_for_the_message() {
        let dir = folder("copy-ack");
        let (mut n, rx) = node(&dir, false);
        let (dest, sealed) = (Address([8; 16]), b"the post office's copy".to_vec());
        n.outbox.insert(5, OutMsg { deposited: true, ..OutMsg::new(dest, None, sealed.clone()) });
        n.apply(vec![maarse_core::router::Action::Acked { msg_id: maarse_core::mail::receipt_id(&dest, &sealed) }]);
        assert!(events(&rx).iter().any(|e| matches!(e, Event::Acked { msg_id: 5 })));
        assert!(!n.outbox.contains_key(&5));
    }

    #[test]
    fn carrying_for_others_is_off_until_switched_on() {
        let dir = folder("carry-on");
        let (mut n, _rx) = node(&dir, false);
        n.mobile_step();
        assert_eq!((n.router.carry_copies, n.router.carry_max), (0, maarse_core::router::CARRY_MAX));
        n.ext.sharing.carry = true;
        n.mobile_step();
        assert_eq!((n.router.carry_copies, n.router.carry_max), (4, 128));
    }

    #[test]
    fn a_message_still_on_its_way_is_remembered_after_a_restart() {
        let dir = folder("restart");
        let (mut n, rx) = node(&dir, false);
        unanswered(&mut n, 5);
        // Told once, however often it is tried.
        n.try_deposit(5);
        assert_eq!(events(&rx).iter().filter(|e| matches!(e, Event::Held { .. })).count(), 1);
        drop(n);
        let (mut n, rx) = node(&dir, false);
        let m = &n.outbox[&5];
        assert!(m.held && m.told && !m.deposited && still_ours(m));
        n.handle(In::MailReplicated { msg_id: 5 });
        assert!(events(&rx).iter().any(|e| matches!(e, Event::Deposited { msg_id: 5 })));
        drop(n);
        let (mut n, _rx) = node(&dir, false);
        assert!(n.outbox[&5].deposited);
        n.forget_outgoing(5);
        drop(n);
        assert!(node(&dir, false).0.outbox.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_message_is_saved_as_soon_as_it_is_queued() {
        let dir = folder("queued");
        let (mut n, _rx) = node(&dir, false);
        n.queue_outgoing(7, OutMsg::new(Address([8; 16]), None, b"sealed, not yet 45 s old".to_vec()));
        drop(n);
        let (mut n, rx) = node(&dir, false);
        let m = &n.outbox[&7];
        assert!(!m.told && !m.held && still_ours(m));
        // After the usual wait it is handed on as before.
        n.try_deposit(7);
        assert!(events(&rx).iter().any(|e| matches!(e, Event::Held { msg_id: 7 })));
        n.forget_outgoing(7);
        drop(n);
        assert!(node(&dir, false).0.outbox.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    fn up(n: &mut Node, id: LinkId, name: &str) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        n.handle(In::LinkUp { id, name: name.into(), tx: tx.into() });
        rx
    }

    fn syncs(rx: &Receiver<Vec<u8>>) -> usize {
        rx.try_iter().filter(|p| Header::decode(p).is_ok_and(|(h, _)| h.ptype == PacketType::MailSync)).count()
    }

    #[test]
    fn a_flapping_radio_link_asks_for_mail_once() {
        let dir = folder("flap");
        let (mut n, _rx) = node(&dir, false);
        let mut sent = 0;
        for id in 1..20 {
            let rx = up(&mut n, id, "serial COM9");
            sent += syncs(&rx);
            n.handle(In::LinkDown { id });
        }
        assert_eq!(sent, 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hint_is_answered_where_it_was_heard_and_not_too_often() {
        let dir = folder("hint");
        let (mut n, _rx) = node(&dir, false);
        let radio = up(&mut n, 1, "serial COM9");
        assert_eq!(syncs(&radio), 1, "asked when the radio came");
        let internet = up(&mut n, 2, "tcp out 10.0.0.1:1");
        syncs(&internet);
        // From the internet: no airtime.
        n.mail_hint(2);
        assert_eq!((syncs(&radio), syncs(&internet)), (0, 1));
        // From the radio just after asking: not again.
        n.mail_hint(1);
        assert_eq!(syncs(&radio), 0);
        let Some(before) = Instant::now().checked_sub(HINT_MIN) else { return };
        n.asking.radio_last = Some(before);
        n.mail_hint(1);
        assert_eq!(syncs(&radio), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn mail_already_read_is_not_shown_again_when_fetched() {
        let dir = folder("fetched");
        let (mut n, rx) = node(&dir, false);
        let friend = maarse_crypto::Identity::generate(&mut OsRng);
        n.known.insert(friend.address(), friend.public());
        let mut sealed = [0u8; 255];
        let to = n.identity.public();
        let len = maarse_crypto::seal::seal_direct(&friend, &to, &mut OsRng, b"\x00while you were away", &mut sealed).unwrap();
        for _ in 0..2 {
            n.handle(In::MailFetched { recipient: n.addr, items: vec![sealed[..len].to_vec()] });
        }
        let shown = events(&rx).iter().filter(|e| matches!(e, Event::DirectReceived { .. })).count();
        assert_eq!(shown, 1);
        assert!(!n.mailbox.contains_key(&n.addr), "our own mail is not kept as mail for others");
        let _ = fs::remove_dir_all(dir);
    }
}
