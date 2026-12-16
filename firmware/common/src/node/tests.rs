//! Two radio nodes on the PC: their packets are handed to each other and the
//! clock is moved by hand. Covers what the radios decide about messages, not
//! the radio itself.
//!
//! Run in `firmware/common`:
//! `cargo test --lib --config 'patch.crates-io.lora-phy.path="../vendor/lora-phy"'`
//!
//! The channels between the tasks and the clock are global, so the tests take
//! turns (see [`alone`]).

extern crate std;

use super::*;
use crate::bus::{BLE_OUT, RADIO_CANCEL, USB_IN};
use embassy_time::MockDriver;
use maarse_core::mail::MAX_DEPOSITED;
use rand_core::OsRng;
use std::boxed::Box;
use std::collections::VecDeque;
use std::vec::Vec;

/// Flash in memory: only what this test needs to be kept.
#[derive(Default)]
struct Store {
    replays: Vec<(u64, [u8; 8])>,
    contacts: Vec<[u8; 64]>,
    /// The post office part: mail kept for others.
    mailbox: Vec<(Address, Vec<u8>)>,
    /// No room for more.
    full: bool,
    admins: Vec<Address>,
    limits: Vec<(Address, u32)>,
    /// The update stored for after the restart.
    starter: Option<(Address, Option<Path>)>,
    /// This run is a trial of new firmware, or the update was rolled back.
    trial: bool,
    rolled_back: bool,
    /// `OtaPort::confirm` calls.
    confirmed: Vec<bool>,
    /// The board can be updated.
    ota: bool,
}

impl maarse_crypto::ota::Staging for Store {
    fn erase_block(&mut self, _o: u32) -> Result<(), ()> {
        Err(())
    }
    fn write(&mut self, _o: u32, _d: &[u8]) -> Result<(), ()> {
        Err(())
    }
    fn read(&mut self, _o: u32, _b: &mut [u8]) -> Result<(), ()> {
        Err(())
    }
    fn erase_meta(&mut self) -> Result<(), ()> {
        Err(())
    }
    fn write_meta(&mut self, _o: u32, _d: &[u8]) -> Result<(), ()> {
        Err(())
    }
    fn read_meta(&mut self, _o: u32, _b: &mut [u8]) -> Result<(), ()> {
        Err(())
    }
}

impl crate::ota::OtaPort for Store {
    fn board(&self) -> u16 {
        maarse_crypto::ota::board::HELTEC_V4
    }
    fn capacity(&self) -> u32 {
        0
    }
    fn install(&mut self, _m: &maarse_crypto::ota::Manifest) -> &'static str {
        "no"
    }
    fn on_trial(&self) -> bool {
        self.trial
    }
    fn rolled_back(&self) -> bool {
        self.rolled_back
    }
    fn confirm(&mut self, keep: bool) -> bool {
        self.confirmed.push(keep);
        self.trial = false;
        true
    }
}

impl Settings for Store {
    fn save_mail_keys(&mut self, _keys: &[u8; mailkey::STORED_LEN]) -> bool {
        true
    }
    fn replay_add(&mut self, id: u64, proof: &[u8; 8]) {
        self.replays.push((id, *proof));
    }
    fn known_load(&mut self, f: &mut dyn FnMut(&[u8; 64])) {
        for c in &self.contacts {
            f(c);
        }
    }
    fn known_add(&mut self, id: &[u8; 64]) -> bool {
        self.contacts.push(*id);
        true
    }
    fn mail_add(&mut self, recipient: &Address, sealed: &[u8]) -> Option<u32> {
        if self.full {
            return None;
        }
        self.mailbox.push((*recipient, sealed.to_vec()));
        Some(self.mailbox.len() as u32)
    }
    fn save_radio(&mut self, _cfg: &RadioConfig) {}
    fn save_sensor_server(&mut self, _link: &[u8]) -> bool {
        true
    }
    fn save_admins(&mut self, admins: &[Address]) {
        self.admins = admins.to_vec();
    }
    fn load_admins(&mut self) -> heapless::Vec<Address, 4> {
        self.admins.iter().copied().collect()
    }
    fn load_control_limits(&mut self) -> Option<heapless::Vec<(Address, u32), 4>> {
        Some(self.limits.iter().copied().collect())
    }
    fn save_control_limits(&mut self, limits: &[(Address, u32)]) -> bool {
        self.limits = limits.to_vec();
        true
    }
    fn save_update_starter(&mut self, starter: Option<(Address, Option<&Path>)>) {
        self.starter = starter.map(|(a, p)| (a, p.cloned()));
    }
    fn load_update_starter(&mut self) -> Option<(Address, Option<Path>)> {
        self.starter.clone()
    }
    fn ota(&mut self) -> Option<&mut dyn crate::ota::OtaPort> {
        if self.ota { Some(self) } else { None }
    }
}

type Radio = FwNode<OsRng, Store>;

struct Air {
    nodes: [&'static mut Radio; 2],
    /// Packets under way: (arrival, to, packet, router id).
    queue: VecDeque<(Instant, usize, Pkt, u64)>,
    /// Events each node has told its app.
    events: [Vec<Event>; 2],
    /// Packets reach the second node.
    b_hears: bool,
    /// The first copy of this many data packets to the second node is lost.
    lose_data: usize,
    /// The packets lost that way (their later copies arrive).
    lost: Vec<Pkt>,
    /// Every file chunk and path request of the first node, with the time.
    sent_by_a: Vec<(Instant, PacketType, Pkt)>,
    /// The first copy of the chunk this many new ones from now is lost.
    lose_fragment: Option<usize>,
    /// Everything the second node sends is lost until then.
    deaf_a_until: Option<Instant>,
    /// Data and path request packets the second node has sent.
    sent_by_b: Vec<(Instant, PacketType)>,
}

/// One test at a time, each starting with empty channels.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
    while USB_IN.try_receive().is_ok() {}
    while USB_OUT.try_receive().is_ok() {}
    while BLE_OUT.try_receive().is_ok() {}
    while RADIO_TX.try_receive().is_ok() {}
    while RADIO_CANCEL.try_receive().is_ok() {}
    crate::bus::USB_LAST_RX.store(0, Relaxed);
    guard
}

fn node() -> &'static mut Radio {
    node_with(Identity::generate(&mut OsRng), Store::default())
}

fn node_with(identity: Identity, flash: Store) -> &'static mut Radio {
    let mem = Box::leak(Box::<Radio>::new_uninit());
    FwNode::new_in(mem, identity, OsRng, flash, RadioConfig::EU_DEFAULT, true)
}

impl Air {
    /// What node `i` has just put out: packets for the other, events for its app.
    fn collect(&mut self, i: usize) {
        while let Ok(id) = RADIO_CANCEL.try_receive() {
            self.queue.retain(|q| q.3 != id || q.1 == i);
        }
        while let Ok(t) = RADIO_TX.try_receive() {
            if i == 0
                && let Ok(p) = maarse_core::packet::Packet::decode(&t.packet)
                && matches!(p.header.ptype, PacketType::Fragment | PacketType::PathRequest)
            {
                let new = !self.sent_by_a.iter().any(|s| s.2 == t.packet);
                self.sent_by_a.push((Instant::now(), p.header.ptype, t.packet.clone()));
                if p.header.ptype == PacketType::Fragment
                    && new
                    && let Some(n) = self.lose_fragment
                {
                    self.lose_fragment = n.checked_sub(1);
                    if n == 0 {
                        // Never reaches the other node.
                        continue;
                    }
                }
            }
            if i == 1 {
                if let Ok(p) = maarse_core::packet::Packet::decode(&t.packet)
                    && matches!(p.header.ptype, PacketType::Data | PacketType::PathRequest)
                {
                    self.sent_by_b.push((Instant::now(), p.header.ptype));
                }
                if self.deaf_a_until.is_some_and(|t| Instant::now() < t) {
                    continue;
                }
            }
            let at = Instant::now() + Duration::from_millis(u64::from(t.delay_ms) + 300);
            self.queue.push_back((at, 1 - i, t.packet, t.id));
        }
        while let Ok(f) = USB_OUT.try_receive() {
            if let Some(e) = Event::decode(&f[2..]).ok() {
                self.events[i].push(e);
            }
        }
        while BLE_OUT.try_receive().is_ok() {}
    }

    fn run(&mut self, secs: u64) {
        for _ in 0..secs * 10 {
            MockDriver::get().advance(Duration::from_millis(100));
            for i in 0..2 {
                if self.nodes[i].stamping.is_some() {
                    self.nodes[i].stamp_step();
                    self.collect(i);
                }
                if Instant::now() >= self.nodes[i].next_deadline() {
                    self.nodes[i].on_timer();
                    self.collect(i);
                }
            }
            let now = Instant::now();
            while let Some(n) = self.queue.iter().position(|q| q.0 <= now) {
                let Some((_, to, packet, _)) = self.queue.remove(n) else { break };
                if to == 1 && !self.b_hears {
                    continue;
                }
                let data = maarse_core::packet::Packet::decode(&packet).is_ok_and(|p| p.header.ptype == PacketType::Data);
                if to == 1 && data && self.lose_data > 0 && !self.lost.contains(&packet) {
                    self.lose_data -= 1;
                    self.lost.push(packet);
                    continue;
                }
                self.nodes[to].on_radio(packet, 8);
                self.collect(to);
            }
        }
    }

    fn command(&mut self, i: usize, c: Command) {
        let encoded = c.encode();
        let frame = heapless::Vec::from_slice(&encoded[2..]).unwrap();
        self.nodes[i].on_frame(frame);
        self.collect(i);
    }

    fn shown(&self, i: usize, words: &[u8]) -> usize {
        self.events[i].iter().filter(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(words))).count()
    }

    fn sent(&self, req_wanted: u16) -> Option<u64> {
        self.events[0].iter().find_map(|e| match e {
            Event::Sent { req, msg_id } if *req == req_wanted => Some(*msg_id),
            _ => None,
        })
    }

    fn acked(&self, id: u64) -> bool {
        self.events[0].iter().any(|e| matches!(e, Event::Acked { msg_id } if *msg_id == id))
    }

    fn deposited(&self, id: u64) -> bool {
        self.events[0].iter().any(|e| matches!(e, Event::Deposited { msg_id } if *msg_id == id))
    }

    /// Gives node `i` the packet and says whether it signed for bundle `id`.
    fn signs(&mut self, i: usize, packet: Pkt, id: u64) -> bool {
        self.queue.clear();
        self.nodes[i].on_radio(packet, 8);
        self.collect(i);
        let key = self.nodes[i].identity.public();
        self.queue.iter().any(|q| {
            maarse_core::packet::Packet::decode(&q.2)
                .is_ok_and(|p| p.header.ptype == PacketType::Ack && p.payload.try_into().is_ok_and(|s| key.verify_delivery(id, s)))
        })
    }

    fn refused(&self, req_wanted: u16) -> bool {
        self.events[0].iter().any(|e| matches!(e, Event::Error { req, code, .. } if *req == req_wanted && *code == error_code::QUEUE_FULL))
    }
}

/// Two radios that have heard each other and have a session both ways.
fn talking() -> Air {
    MockDriver::get().advance(Duration::from_secs(3600));
    let mut air = Air { nodes: [node(), node()], queue: VecDeque::new(), events: Default::default(), b_hears: true, lose_data: 0, lost: Vec::new(), sent_by_a: Vec::new(), lose_fragment: None, deaf_a_until: None, sent_by_b: Vec::new() };
    let (a, b) = (air.nodes[0].addr, air.nodes[1].addr);
    air.command(0, Command::SetTime { unix: 1_795_000_000 });
    air.command(1, Command::SetTime { unix: 1_795_000_000 });
    air.run(90);
    assert!(air.nodes[0].known.contains_key(&b) && air.nodes[1].known.contains_key(&a), "no announces");
    for round in 0..3u16 {
        air.command(0, Command::SendDirect { req: 900 + round, dest: b, text: text(b"warm up") });
        air.run(10);
        air.command(1, Command::SendDirect { req: 950 + round, dest: a, text: text(b"warm up too") });
        air.run(10);
    }
    assert_eq!((air.shown(1, b"warm up"), air.shown(0, b"warm up too")), (3, 3));
    air.events = Default::default();
    air
}

/// Sends `count` messages to the second radio at once.
fn burst(air: &mut Air, count: u16) {
    let b = air.nodes[1].addr;
    for req in 1..=count {
        let words = std::format!("burst message {req:03}.");
        air.command(0, Command::SendDirect { req, dest: b, text: text(words.as_bytes()) });
    }
}

/// Every command got an answer; what was accepted arrived once and was
/// confirmed, the rest was refused. Returns how many were accepted.
fn all_accounted_for(air: &Air, count: u16) -> usize {
    let (mut accepted, mut missing, mut unconfirmed) = (0, Vec::new(), Vec::new());
    for req in 1..=count {
        let shown = air.shown(1, std::format!("burst message {req:03}.").as_bytes());
        match air.sent(req) {
            Some(id) => {
                accepted += 1;
                if shown != 1 {
                    missing.push(req);
                }
                if !air.acked(id) {
                    unconfirmed.push(req);
                }
            }
            None => assert!(air.refused(req), "{req}: neither accepted nor refused"),
        }
    }
    assert!(missing.is_empty() && unconfirmed.is_empty(), "accepted {accepted}; not shown once {missing:?}; unconfirmed {unconfirmed:?}");
    accepted
}

#[test]
fn messages_lost_in_a_row_can_still_be_read_when_they_are_sent_again() {
    let _alone = alone();
    let mut air = talking();
    // More in a row than the recipient keeps keys for (8).
    air.lose_data = 12;
    burst(&mut air, 20);
    air.run(200);
    assert_eq!(all_accounted_for(&air, 20), 20);
}

#[test]
fn a_burst_to_a_radio_that_is_away_for_a_moment_loses_nothing_it_accepted() {
    let _alone = alone();
    let mut air = talking();
    air.b_hears = false;
    burst(&mut air, 50);
    air.run(10);
    air.b_hears = true;
    air.run(400);
    let accepted = all_accounted_for(&air, 50);
    assert!(accepted >= 20, "only {accepted} accepted");
    // Room again: an ordinary message goes at once.
    let b = air.nodes[1].addr;
    air.command(0, Command::SendDirect { req: 500, dest: b, text: text(b"afterwards") });
    air.run(5);
    assert!(air.acked(air.sent(500).expect("refused after the burst")));
}

/// Runs the node's main loop for one turn of the executor.
fn turn(run: &mut core::pin::Pin<&mut impl core::future::Future>) {
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    assert!(run.as_mut().poll(&mut cx).is_pending());
}

fn command_frame(c: Command) -> crate::bus::Frame {
    heapless::Vec::from_slice(&c.encode()[2..]).unwrap()
}

#[test]
fn the_node_lets_the_other_tasks_run_between_commands() {
    let _alone = alone();
    let radio = node();
    for _ in 0..4 {
        USB_IN.try_send(command_frame(Command::GetStats)).unwrap();
    }
    let mut run = core::pin::pin!(radio.run());
    turn(&mut run);
    assert!(USB_IN.len() >= 3, "{} commands handled in one turn", 4 - USB_IN.len());
    for _ in 0..40 {
        turn(&mut run);
        MockDriver::get().advance(Duration::from_millis(5));
        while USB_OUT.try_receive().is_ok() {}
    }
    assert_eq!(USB_IN.len(), 0);
}

#[test]
fn a_command_waits_until_its_reply_has_room() {
    let _alone = alone();
    MockDriver::get().advance(Duration::from_secs(10));
    let radio = node();
    // A client on USB that is slow to read.
    crate::bus::USB_LAST_RX.store(Instant::now().as_secs() as u32, Relaxed);
    let filler = Event::Log { text: text(b"old") }.encode();
    while USB_OUT.try_send(filler.clone()).is_ok() {}
    USB_IN.try_send(command_frame(Command::GetRadio)).unwrap();
    let mut run = core::pin::pin!(radio.run());
    for _ in 0..20 {
        turn(&mut run);
        MockDriver::get().advance(Duration::from_millis(10));
    }
    assert_eq!(USB_IN.len(), 1, "taken although its reply cannot be queued");
    // The client reads: the command is handled and the reply is there.
    while USB_OUT.try_receive().is_ok() {}
    for _ in 0..5 {
        turn(&mut run);
        MockDriver::get().advance(Duration::from_millis(10));
    }
    assert_eq!(USB_IN.len(), 0);
    let mut answered = false;
    while let Ok(f) = USB_OUT.try_receive() {
        answered |= matches!(Event::decode(&f[2..]), Ok(Event::Radio(_)));
    }
    assert!(answered, "no reply");

    // A client that has stopped reading does not block the node for good.
    while USB_OUT.try_send(filler.clone()).is_ok() {}
    USB_IN.try_send(command_frame(Command::GetRadio)).unwrap();
    for _ in 0..200 {
        turn(&mut run);
        MockDriver::get().advance(Duration::from_millis(10));
    }
    assert_eq!(USB_IN.len(), 0, "still waiting after 2 s");
}

#[test]
fn a_packet_the_radio_task_cannot_take_is_counted() {
    let _alone = alone();
    let radio = node();
    let before = RSTATS.dropped.load(Relaxed);
    for i in 0..10u8 {
        radio.transmit(heapless::Vec::from_slice(&[i; 20]).unwrap(), 0, 0);
    }
    let queued = std::iter::from_fn(|| RADIO_TX.try_receive().ok()).count();
    assert_eq!(queued as u32 + RSTATS.dropped.load(Relaxed) - before, 10);
}

/// A message to a contact of the first node that is never there, with the
/// second node as its post office. Returns the message ID.
fn send_to_absent(air: &mut Air, req: u16) -> u64 {
    let absent = Identity::generate(&mut OsRng);
    let b = air.nodes[1].addr;
    assert!(air.nodes[0].known.insert(absent.address(), (absent.public(), 0)).is_ok());
    air.nodes[0].home_po = Some((0, Some(b)));
    air.command(0, Command::SendDirect { req, dest: absent.address(), text: text(b"for later") });
    air.sent(req).expect("not sent")
}

#[test]
fn a_contact_used_again_keeps_its_place_among_the_pinned() {
    let _alone = alone();
    let n = node();
    let people: Vec<_> = (0..PINNED_MAX + 2).map(|_| Identity::generate(&mut OsRng).public()).collect();
    for p in &people {
        assert!(n.known.insert(p.address(), (*p, 0)).is_ok());
    }
    let who = |i: usize| people[i].address();
    for i in 0..PINNED_MAX {
        n.pin(who(i));
    }
    // The first contact is written to again: it is now the one used last.
    n.pin(who(0));
    n.pin(who(PINNED_MAX));
    assert!(n.pinned.contains(&who(0)), "the contact in use lost its place");
    assert!(!n.pinned.contains(&who(1)), "the one longest unused kept its place");
    n.pin(who(PINNED_MAX + 1));
    assert!(n.pinned.contains(&who(0)) && !n.pinned.contains(&who(2)));
    assert_eq!(n.pinned.len(), PINNED_MAX);
}

#[test]
fn a_deposit_nobody_answers_does_not_end_the_message() {
    let _alone = alone();
    let mut air = talking();
    let b = air.nodes[1].addr;
    // A post office that never answers (it does not exist).
    air.nodes[0].home_po = Some((0, Some(Address([9; 16]))));
    air.b_hears = false;
    air.command(0, Command::SendDirect { req: 1, dest: b, text: text(b"nobody home") });
    let id = air.sent(1).expect("not sent");
    // Just past the time the copy is offered to the post office, B is back.
    air.run(50);
    air.b_hears = true;
    air.run(600);
    assert_eq!(air.shown(1, b"nobody home"), 1, "not sent again");
    assert!(air.acked(id), "not confirmed");
    assert!(!air.deposited(id), "the app was told a post office has it");
}

#[test]
fn the_app_hears_deposited_when_the_post_office_answers() {
    let _alone = alone();
    let mut air = talking();
    let id = send_to_absent(&mut air, 1);
    air.run(40);
    assert!(!air.deposited(id), "before it was offered");
    air.run(80);
    assert!(air.deposited(id), "the app was not told");
    assert_eq!(air.nodes[1].settings.mailbox.len(), 1, "not stored");
    assert!(!air.nodes[0].outbox.iter().any(|e| e.0 == id), "still sent directly");
    assert!(air.nodes[0].posted.iter().any(|p| p.msg_id == id), "a receipt would not count");
}

#[test]
fn a_post_office_without_room_does_not_take_a_message() {
    let _alone = alone();
    let mut air = talking();
    air.nodes[1].settings.full = true;
    let id = send_to_absent(&mut air, 1);
    air.run(150);
    assert!(!air.deposited(id), "the app was told the post office has it");
    assert!(air.nodes[0].outbox.iter().any(|e| e.0 == id), "the copy was dropped");
    // Room again: the next offer is taken, once.
    air.nodes[1].settings.full = false;
    air.run(250);
    assert!(air.deposited(id), "not taken when there was room");
    assert_eq!(air.nodes[1].settings.mailbox.len(), 1);
}

#[test]
fn a_message_at_a_post_office_is_shown_once_also_when_this_radio_carries_it() {
    let _alone = alone();
    for copies in [0u8, 4] {
        let mut air = talking();
        let b = air.nodes[1].addr;
        air.nodes[0].router.carry_copies = copies;
        air.nodes[0].home_po = Some((0, Some(Address([9; 16]))));
        air.b_hears = false;
        air.command(0, Command::SendDirect { req: 1, dest: b, text: text(b"only once please") });
        let id = air.sent(1).expect("not sent");
        let sealed = air.nodes[0].outbox.iter().find(|e| e.0 == id).expect("no copy").2.clone();
        air.run(70);
        // This post office does not exist: its acknowledgement is made up.
        let offer = air.nodes[0].offered.iter().find(|o| o.1 == id).expect("not offered").0;
        assert!(air.nodes[0].post_office_has(offer));
        air.events[1].clear();
        air.b_hears = true;
        air.run(900);
        air.nodes[1].on_data(&sealed, 1);
        air.collect(1);
        air.run(60);
        assert_eq!(air.shown(1, b"only once please"), 1, "carry {copies}");
        assert!(air.acked(id) || air.events[0].iter().any(|e| matches!(e, Event::CarryAcked { msg_id } if *msg_id == id)), "carry {copies}: no mark");
    }
}

#[test]
fn a_radio_said_to_move_counts_as_moving_and_so_does_one_whose_position_moves() {
    let _alone = alone();
    let mut air = talking();
    let mut s = maarse_core::companion::Sharing { precision: 3, lat_e7: 561_000_000, lon_e7: 102_000_000, telemetry: false, moves: false, carry: false };
    // A radio of its own: a repeater is where it is put.
    air.command(0, Command::SetRole { role: 0 });
    air.command(0, Command::SetSharing(s));
    air.run(20);
    assert!(!air.nodes[0].router.mobile);
    s.moves = true;
    air.command(0, Command::SetSharing(s));
    assert!(air.nodes[0].router.mobile, "at once");
    s.moves = false;
    air.command(0, Command::SetSharing(s));
    assert!(!air.nodes[0].router.mobile);
    // Half a kilometre north.
    s.lat_e7 += 50_000;
    air.command(0, Command::SetSharing(s));
    assert!(air.nodes[0].router.mobile, "it moved");
    air.run(1000);
    assert!(!air.nodes[0].router.mobile, "parked for a quarter of an hour");
}

#[test]
fn the_sender_hears_not_delivered_yet_also_when_its_post_office_is_out_of_reach() {
    let _alone = alone();
    let mut air = talking();
    // A post office it once heard, not in reach now.
    air.nodes[0].home_po = Some((0, Some(Address([9; 16]))));
    air.b_hears = false;
    let id = send_to_absent(&mut air, 1);
    air.run(300);
    let told = air.events[0].iter().filter(|e| matches!(e, Event::Held { msg_id } if *msg_id == id)).count();
    assert_eq!(told, 1);
}

#[test]
fn an_offer_that_never_reached_the_post_office_is_dropped_when_the_message_arrives() {
    let _alone = alone();
    let mut air = talking();
    air.nodes[0].home_po = Some((0, Some(Address([9; 16]))));
    let b = air.nodes[1].addr;
    air.b_hears = false;
    air.command(0, Command::SendDirect { req: 1, dest: b, text: text(b"not by the post office") });
    let id = air.sent(1).expect("not sent");
    air.run(50);
    let offer = air.nodes[0].offered.iter().find(|o| o.1 == id).expect("not offered").0;
    let router = &air.nodes[0].router;
    assert!(router.is_queued(offer) || router.is_sending(offer));
    air.b_hears = true;
    air.run(900);
    assert!(air.acked(id));
    let router = &air.nodes[0].router;
    assert!(!router.is_queued(offer) && !router.is_sending(offer), "the copy could still go out");
    assert!(air.nodes[0].offered.is_empty());
}

#[test]
fn a_deposit_that_was_lost_is_offered_again() {
    let _alone = alone();
    let mut air = talking();
    air.b_hears = false;
    let id = send_to_absent(&mut air, 1);
    // The post office is out of reach for longer than the router tries.
    air.run(200);
    assert!(!air.deposited(id));
    air.b_hears = true;
    air.run(250);
    assert!(air.deposited(id), "not offered again");
    assert_eq!(air.nodes[1].settings.mailbox.len(), 1);
}

/// Two messages to a node that is away, with a radio that has room for the
/// copy of one only.
fn one_too_many(air: &mut Air) -> Vec<(u64, std::string::String)> {
    let b = air.nodes[1].addr;
    air.b_hears = false;
    (1..=2u16)
        .map(|req| {
            let words = std::format!("waiting {req:03}.");
            air.command(0, Command::SendDirect { req, dest: b, text: text(words.as_bytes()) });
            air.run(3);
            // The rest of the room is taken by others.
            while air.nodes[0].outbox.len() < OUTBOX {
                let other = u64::from(req) << 32 | air.nodes[0].outbox.len() as u64;
                assert!(air.nodes[0].outbox.push((other, Address([7; 16]), Default::default(), Instant::now())).is_ok());
            }
            // With the second message the first has been pushed out: the others
            // have done their part and go.
            if req == 2 {
                air.nodes[0].outbox.retain(|e| e.1 != Address([7; 16]));
            }
            (air.sent(req).expect("not sent"), words)
        })
        .collect()
}

fn given_up(air: &Air, id: u64) -> bool {
    air.events[0].iter().any(|e| matches!(e, Event::Undelivered { msg_id } if *msg_id == id))
}

#[test]
fn a_full_outbox_does_not_give_up_a_message_that_is_still_being_sent() {
    let _alone = alone();
    let mut air = talking();
    let sent = one_too_many(&mut air);
    assert!(!given_up(&air, sent[0].0), "told while it is still being sent");
    air.b_hears = true;
    air.run(900);
    for (id, words) in &sent {
        assert_eq!(air.shown(1, words.as_bytes()), 1, "{words}");
        assert!(air.acked(*id) && !given_up(&air, *id), "{words}");
    }
}

#[test]
fn every_message_of_a_full_outbox_arrives_if_the_recipient_is_back_within_the_window() {
    let _alone = alone();
    let mut air = talking();
    let sent = one_too_many(&mut air);
    air.run(2000);
    for (id, _) in &sent {
        assert!(!given_up(&air, *id), "still being tried");
    }
    air.b_hears = true;
    air.run(2000);
    for (id, words) in &sent {
        assert_eq!(air.shown(1, words.as_bytes()), 1, "{words}");
        assert!(air.acked(*id) && !given_up(&air, *id), "{words}");
    }
}

#[test]
fn every_message_of_a_full_outbox_is_given_up_once_and_never_shown_later() {
    let _alone = alone();
    let mut air = talking();
    let sent = one_too_many(&mut air);
    // Past the four hours a written message is tried.
    air.run(15_000);
    air.b_hears = true;
    air.run(300);
    for (id, words) in &sent {
        let told = air.events[0].iter().filter(|e| matches!(e, Event::Undelivered { msg_id } if msg_id == id)).count();
        assert_eq!((told, air.shown(1, words.as_bytes())), (1, 0), "{words}");
    }
}

#[test]
fn offers_of_pushed_out_messages_make_room_for_new_ones() {
    let _alone = alone();
    let mut air = talking();
    air.b_hears = false;
    // As many as a radio keeps copies of, all offered and none answered ...
    for req in 1..=4 {
        send_to_absent(&mut air, req);
    }
    air.run(60);
    // ... and as many again, which push the first ones out.
    let newer: Vec<u64> = (5..=8).map(|req| send_to_absent(&mut air, req)).collect();
    air.run(60);
    air.b_hears = true;
    air.run(300);
    let told: Vec<bool> = newer.iter().map(|id| air.deposited(*id)).collect();
    assert_eq!(told, [true; 4]);
}

#[test]
fn a_bundle_with_a_message_that_cannot_be_opened_yet_is_not_signed_for() {
    let _alone = alone();
    let mut air = talking();
    let b = air.nodes[1].addr;
    let stranger = Identity::generate(&mut OsRng);
    let mut sealed = [0u8; 255];
    let to = air.nodes[1].identity.public();
    let n = maarse_crypto::seal::seal_direct(&stranger, &to, &mut OsRng, &[content::TEXT, b'm', b'a', b'i', b'l'], &mut sealed).unwrap();
    let mut items = std::vec![n as u8];
    items.extend_from_slice(&sealed[..n]);
    let mut body: heapless::Vec<u8, 300> = heapless::Vec::new();
    assert!(maarse_core::mail::build(&mut body, &b, maarse_core::mail::OP_BUNDLE, &items));
    assert!(maarse_core::stamp::append(PacketType::Deposit, &b, &mut body));
    let header = maarse_core::packet::Header::new(PacketType::Deposit, b).with_path(maarse_core::packet::Path::new());
    let packet = encode(&header, &body).unwrap();
    let id = maarse_core::dedup::packet_id(PacketType::Deposit, &b, &body);

    assert!(!air.signs(1, packet.clone(), id), "signed although the message is only held in memory");
    assert!(air.nodes[1].known.insert(stranger.address(), (stranger.public(), 0)).is_ok());
    // The post office sends the bundle again.
    assert!(air.signs(1, packet, id), "not signed although the message was opened");
    assert_eq!(air.shown(1, b"mail"), 1);
}

#[test]
fn two_radios_post_office_mail_receipts_replays_and_forged_packets() {
    let _alone = alone();
    MockDriver::get().advance(Duration::from_secs(3600));
    let mut air = Air { nodes: [node(), node()], queue: VecDeque::new(), events: Default::default(), b_hears: true, lose_data: 0, lost: Vec::new(), sent_by_a: Vec::new(), lose_fragment: None, deaf_a_until: None, sent_by_b: Vec::new() };
    let (a, b) = (air.nodes[0].addr, air.nodes[1].addr);
    air.command(0, Command::SetTime { unix: 1_795_000_000 });
    air.command(1, Command::SetTime { unix: 1_795_000_000 });
    air.run(90);
    assert!(air.nodes[0].known.contains_key(&b) && air.nodes[1].known.contains_key(&a), "no announces");

    // A conversation, so that there is a session and the keys are told.
    air.command(0, Command::SendDirect { req: 1, dest: b, text: text(b"hello") });
    air.run(60);
    air.command(1, Command::SendDirect { req: 2, dest: a, text: text(b"hi") });
    air.run(120);
    assert_eq!((air.shown(1, b"hello"), air.shown(0, b"hi")), (1, 1));
    assert!(air.acked(air.sent(1).unwrap()), "not acknowledged");

    // B is away: the copy A would leave at a post office is delivered later.
    // Short: sealed to B's weekly key. Long: too long for that, static.
    let long = [b'x'; 125];
    for (req, words, weekly) in [(3u16, &b"weekly mail"[..], true), (4, &long[..], false)] {
        air.b_hears = false;
        air.command(0, Command::SendDirect { req, dest: b, text: text(words) });
        let id = air.sent(req).expect("not sent");
        // The router gives up; the copy is still remembered.
        air.run(200);
        let sealed = air.nodes[0].outbox.iter().find(|e| e.0 == id).expect("no copy kept").2.clone();
        if weekly {
            assert_eq!(sealed[0], maarse_crypto::person::INBOX, "not sealed to the weekly key");
        } else {
            assert_eq!(sealed.len(), MAX_DEPOSITED, "the longest form a radio can deposit");
        }
        assert!(!air.acked(id), "acknowledged while B was away");
        air.b_hears = true;
        air.nodes[1].on_data(&sealed, 1);
        air.collect(1);
        air.run(60);
        assert_eq!(air.shown(1, words), 1, "weekly {weekly}: not shown");
        assert!(air.acked(id), "weekly {weekly}: the sender got no receipt");
        assert!(!air.nodes[0].outbox.iter().any(|e| e.0 == id));
        // The same mail again (a second post office, or a recording).
        air.nodes[1].on_data(&sealed, 1);
        air.collect(1);
        air.run(10);
        assert_eq!(air.shown(1, words), 1, "weekly {weekly}: shown twice");
        assert!(!air.nodes[1].settings.replays.is_empty(), "not kept across restarts");
    }

    // Left at a post office: the receipt counts long after the sealed copy is
    // gone, and only with the recipient's proof.
    air.nodes[0].home_po = Some((0, Some(Address([9; 16]))));
    air.b_hears = false;
    air.command(0, Command::SendDirect { req: 20, dest: b, text: text(b"for the post office") });
    let id = air.sent(20).expect("not sent");
    let sealed = air.nodes[0].outbox.iter().find(|e| e.0 == id).expect("no copy kept").2.clone();
    air.run(70);
    // This post office does not exist, so its acknowledgement is made up here.
    let offer = air.nodes[0].offered.iter().find(|o| o.1 == id).expect("not offered").0;
    assert!(air.nodes[0].post_office_has(offer));
    assert!(!air.nodes[0].outbox.iter().any(|e| e.0 == id), "the copy was not handed over");
    // As long as B is away only the post office has anything to do, and only
    // the recipient's proof makes its receipt count.
    air.events[1].clear();
    air.run(1500);
    let receipt = maarse_core::mail::receipt_id(&b, &sealed);
    assert_eq!(air.nodes[0].receipt_for(receipt, None), None, "a receipt anyone can make");
    assert_eq!(air.nodes[0].receipt_for(receipt, Some(7)), None);
    assert!(!air.acked(id));
    // B is back and A finds it: A sends the post office's copy once itself.
    air.b_hears = true;
    air.run(600);
    assert_eq!(air.shown(1, b"for the post office"), 1, "not sent when the recipient was found");
    assert!(air.acked(id), "no delivered mark");
    assert!(air.nodes[0].posted.is_empty());
    // The post office delivers the same bytes later: not shown twice.
    air.nodes[1].on_data(&sealed, 1);
    air.collect(1);
    air.run(60);
    assert_eq!(air.shown(1, b"for the post office"), 1, "shown twice");
    air.nodes[0].home_po = None;

    // Mail a post office sends as ordinary data (too long for a bundle) is
    // acknowledged too, also when it comes again.
    {
        let mut out = [0u8; 255];
        let key = air.nodes[0].mailkeys.key_for_test(&b).expect("A has B's key");
        let mut plain = std::vec![content::TEXT];
        plain.extend_from_slice(&[b'y'; 124]);
        let n = maarse_crypto::person::seal_inbox(&air.nodes[0].identity, &b, &key, &mut OsRng, &plain, &mut out).unwrap();
        assert!(n > maarse_core::mail::MAX_BUNDLED);
        let header = maarse_core::packet::Header::new(PacketType::Data, b).with_path(maarse_core::packet::Path::new());
        let packet = encode(&header, &out[..n]).unwrap();
        let token = maarse_core::router::ack_token(maarse_core::dedup::packet_id(PacketType::Data, &b, &out[..n]));
        for round in 0..3 {
            air.queue.clear();
            air.events[1].clear();
            air.nodes[1].on_radio(packet.clone(), 8);
            air.collect(1);
            let acks: Vec<usize> = air
                .queue
                .iter()
                .filter_map(|q| maarse_core::packet::Packet::decode(&q.2).ok())
                .filter(|p| p.header.ptype == PacketType::Ack && p.header.dest == token)
                .map(|p| p.payload.len())
                .collect();
            assert_eq!(acks, [8], "round {round}");
            air.run(30);
        }
    }

    // A bundle from a post office is answered with B's signature.
    let mut body: heapless::Vec<u8, 300> = heapless::Vec::new();
    assert!(maarse_core::mail::build(&mut body, &b, maarse_core::mail::OP_BUNDLE, &[3, 1, 2, 3]));
    assert!(maarse_core::stamp::append(PacketType::Deposit, &b, &mut body));
    let header = maarse_core::packet::Header::new(PacketType::Deposit, b).with_path(maarse_core::packet::Path::new());
    let packet = encode(&header, &body).unwrap();
    let id = maarse_core::dedup::packet_id(PacketType::Deposit, &b, &body);
    air.queue.clear();
    air.nodes[1].on_radio(packet, 8);
    air.collect(1);
    let b_key = air.nodes[1].identity.public();
    let signed = air.queue.iter().any(|q| {
        maarse_core::packet::Packet::decode(&q.2)
            .is_ok_and(|p| p.header.ptype == PacketType::Ack && p.payload.try_into().is_ok_and(|s| b_key.verify_delivery(id, s)))
    });
    assert!(signed, "the bundle was not signed for");

    // The first message after an absence arrives: nothing was acknowledged
    // meanwhile, so it still has the long form.
    air.command(0, Command::SendDirect { req: 30, dest: b, text: text(b"back again") });
    air.run(90);
    assert_eq!(air.shown(1, b"back again"), 1, "unreadable after the absence");
    air.command(0, Command::SendDirect { req: 31, dest: b, text: text(b"and again") });
    air.run(90);
    assert_eq!(air.shown(1, b"and again"), 1);

    // A forged packet that claims to be from A does not throw the session away.
    let stranger = Identity::generate(&mut OsRng);
    let b_public = air.nodes[1].identity.public();
    let mut out = [0u8; 255];
    let (n, _) = ratchet::seal(&stranger, &b_public, &mut FixedStore::<2>::new(), true, &mut OsRng, &[content::TEXT, b'z'], &mut out).unwrap();
    ratchet::forge_sender_for_test(&air.nodes[1].identity, &mut out[..n], &a);
    air.events[1].clear();
    air.nodes[1].on_data(&out[..n], 1);
    air.collect(1);
    air.run(60);
    assert_eq!(air.shown(1, UNREADABLE_NOTICE.as_bytes()), 0, "the session was replaced");
    air.command(0, Command::SendDirect { req: 5, dest: b, text: text(b"still here") });
    air.run(90);
    assert_eq!(air.shown(1, b"still here"), 1);
    assert!(air.acked(air.sent(5).unwrap()));

    a_usb_modem_whose_host_went_silent_is_a_node_again();
    restart_scenario(&mut air);
    scan_scenario(&mut air);
    a_file_goes_one_chunk_at_a_time();
    #[cfg(feature = "sensor")]
    {
        a_modem_keeps_reading_its_sensor();
        a_sensor_reports_to_its_server_and_to_its_owner_when_that_is_silent();
        a_sleeping_sensor_node_wakes_its_radio_in_modem_mode();
    }
}

/// A client scans and a repeater answers, saying how well it heard the client.
fn scan_scenario(air: &mut Air) {
    air.b_hears = true;
    air.command(1, Command::SetRole { role: 1 });
    // Past both radios' scans after the start and any earlier one.
    air.run(60);
    air.events[0].clear();
    air.command(0, Command::Scan { alias: None });
    air.run(8);
    assert!(air.events[0].contains(&Event::ScanStarted { sent: true, radio: Some(RadioConfig::EU_DEFAULT) }));
    let b = air.nodes[1].addr;
    let answers: Vec<&Event> = air.events[0].iter().filter(|e| matches!(e, Event::ScanAnswer { addr, .. } if *addr == b)).collect();
    assert!(matches!(answers.first(), Some(Event::ScanAnswer { role: 1, snr: 8, up_snr: 8, moving: false, .. })), "{answers:?}");
    // Under a passing name the answer still says how well we were heard.
    air.run(20);
    air.events[0].clear();
    air.command(0, Command::Scan { alias: Some(Address([0x5a; 16])) });
    air.run(8);
    assert!(air.events[0].iter().any(|e| matches!(e, Event::ScanAnswer { addr, up_snr: 8, .. } if *addr == b)), "{:?}", air.events[0]);
}

/// The first node starts sending a file of `size` bytes to the second.
fn send_file(air: &mut Air, size: usize) {
    // The sender is a friend of the recipient's app.
    let a = air.nodes[0].addr;
    air.command(1, Command::SetFriends { first: true, addrs: text(&a.0) });
    send_file_from_anyone(air, size);
}

fn send_file_from_anyone(air: &mut Air, size: usize) {
    air.events = Default::default();
    air.sent_by_a.clear();
    let b = air.nodes[1].addr;
    air.command(0, Command::FileBegin { req: 700, dest: b, size: size as u32, mime: text(b"text/plain"), name: text(b"t.txt") });
    for (i, part) in std::vec![b'x'; size].chunks(200).enumerate() {
        air.command(0, Command::FileData { req: 700, offset: (i * 200) as u32, data: text(part) });
    }
    air.command(0, Command::FileEnd { req: 700 });
}

/// `secs` pass, with the file timer once a second (the main loop has it,
/// `Air::run` does not).
fn file_seconds(air: &mut Air, secs: u64) {
    for _ in 0..secs {
        air.run(1);
        for i in 0..2 {
            air.nodes[i].file_tick();
            air.collect(i);
        }
    }
}

#[test]
fn a_strangers_file_is_not_sent_before_it_is_taken() {
    let _alone = alone();
    let mut air = talking();
    send_file_from_anyone(&mut air, 600);
    file_seconds(&mut air, 60);
    let ask = air.events[1].iter().find_map(|e| match e {
        Event::FileAsk { file_id } => Some(*file_id),
        _ => None,
    });
    let ask = ask.expect("not asked");
    assert!(air.sent_by_a.iter().all(|s| s.1 != PacketType::Fragment), "sent before the yes");
    assert!(!file_arrived(&air));
    air.command(1, Command::AcceptFile { file_id: ask });
    file_seconds(&mut air, 40);
    assert!(file_arrived(&air), "taken, but it did not arrive");

    // Declined: the sender hears it and nothing is sent.
    send_file_from_anyone(&mut air, 600);
    file_seconds(&mut air, 10);
    let ask = air.events[1].iter().find_map(|e| match e {
        Event::FileAsk { file_id } => Some(*file_id),
        _ => None,
    });
    air.command(1, Command::CancelFile { file_id: ask.expect("not asked") });
    file_seconds(&mut air, 20);
    assert!(air.events[0].iter().any(|e| matches!(e, Event::FileDone { ok: false, outgoing: true, .. })));
    assert!(air.sent_by_a.iter().all(|s| s.1 != PacketType::Fragment), "sent although declined");
}

fn file_arrived(air: &Air) -> bool {
    (0..2).all(|i| air.events[i].iter().any(|e| matches!(e, Event::FileDone { ok: true, outgoing, .. } if *outgoing == (i == 0))))
}

/// A chunk goes when the one before it is acknowledged; a lost one is sent again
/// after seconds, along the same route.
fn a_file_goes_one_chunk_at_a_time() {
    let mut air = talking();
    // Six chunks; the first copy of the third is lost.
    air.lose_fragment = Some(2);
    send_file(&mut air, 1000);
    file_seconds(&mut air, 30);
    assert!(file_arrived(&air), "the file did not arrive within 30 s");
    let sent = &air.sent_by_a;
    assert!(sent.iter().all(|s| s.1 == PacketType::Fragment), "a new route was asked for");
    assert_eq!(sent.len(), 7, "six chunks and one resend");
    // An acknowledgement takes at least 600 ms to come back in this test.
    for w in sent.windows(2) {
        assert!(w[1].0 - w[0].0 >= Duration::from_millis(600), "sent before the acknowledgement");
    }
    assert!(sent[2].2 == sent[3].2, "the lost chunk comes next");
    let waited = sent[3].0 - sent[2].0;
    assert!(waited >= Duration::from_secs(5) && waited <= Duration::from_secs(8), "waited {} ms", waited.as_millis());

    // The recipient goes away in the middle: a new route is still looked for, and
    // the file arrives when it is back.
    send_file(&mut air, 1000);
    file_seconds(&mut air, 2);
    air.b_hears = false;
    file_seconds(&mut air, 60);
    assert!(air.sent_by_a.iter().any(|s| s.1 == PacketType::PathRequest), "no new route was asked for");
    air.b_hears = true;
    file_seconds(&mut air, 120);
    assert!(file_arrived(&air), "the file did not arrive after the pause");
}

/// What the first node's app has been told about the file it sends.
fn file_told(air: &Air) -> Option<bool> {
    air.events[0].iter().find_map(|e| match e {
        Event::FileDone { outgoing: true, ok, .. } => Some(*ok),
        _ => None,
    })
}

#[test]
fn a_file_the_recipient_lost_is_not_reported_delivered() {
    let _alone = alone();
    let mut air = talking();
    send_file(&mut air, 1000);
    file_seconds(&mut air, 3);
    assert!(air.nodes[1].files.incoming.is_some(), "not on its way");
    // As after a restart of the recipient: what it had is gone, the chunks
    // that follow are acknowledged all the same.
    air.nodes[1].files.incoming = None;
    file_seconds(&mut air, 30);
    assert_eq!(file_told(&air), None, "told before the recipient said it has the file");
    file_seconds(&mut air, 150);
    assert_eq!(file_told(&air), Some(false));
}

#[test]
fn a_file_the_recipient_cancels_is_reported_failed() {
    let _alone = alone();
    let mut air = talking();
    send_file(&mut air, 1000);
    file_seconds(&mut air, 3);
    let id = air.nodes[1].files.incoming.as_ref().expect("not on its way").file_id();
    let a = air.nodes[0].addr;
    let sent = air.nodes[1].send_plain(a, &maarse_core::content::file_cancel(id, true));
    assert!(sent.is_ok());
    air.collect(1);
    file_seconds(&mut air, 10);
    assert_eq!(file_told(&air), Some(false));
    assert!(!air.nodes[0].file_sending(), "still sending");
}

/// What node `i` has been told about the end of a file: whether it arrived, and why.
fn file_end(air: &Air, i: usize) -> Option<(bool, bool, std::string::String)> {
    air.events[i].iter().find_map(|e| match e {
        Event::FileDone { ok, outgoing, text, .. } => Some((*ok, *outgoing, std::string::String::from_utf8_lossy(text).into_owned())),
        _ => None,
    })
}

/// A file on its way, and its ID.
fn file_on_its_way(air: &mut Air) -> u64 {
    send_file(air, 2000);
    file_seconds(air, 3);
    air.nodes[1].files.incoming.as_ref().expect("not on its way").file_id()
}

#[test]
fn the_app_of_the_sender_can_stop_a_file() {
    let _alone = alone();
    let mut air = talking();
    let id = file_on_its_way(&mut air);
    air.command(0, Command::CancelFile { file_id: id });
    file_seconds(&mut air, 20);
    assert_eq!(file_end(&air, 0), Some((false, true, "cancelled".into())));
    assert!(!air.nodes[0].file_sending(), "still sending");
    assert_eq!(file_end(&air, 1), Some((false, false, "cancelled by the sender".into())));
    assert!(air.nodes[1].files.incoming.is_none());
}

#[test]
fn the_app_of_the_recipient_can_stop_a_file() {
    let _alone = alone();
    let mut air = talking();
    let id = file_on_its_way(&mut air);
    air.command(1, Command::CancelFile { file_id: id });
    file_seconds(&mut air, 20);
    assert_eq!(file_end(&air, 1), Some((false, false, "cancelled".into())));
    assert!(air.nodes[1].files.incoming.is_none(), "taken again");
    assert_eq!(file_end(&air, 0), Some((false, true, "cancelled by the recipient".into())));
    assert!(!air.nodes[0].file_sending(), "still sending");
    // The next file is taken as usual.
    send_file(&mut air, 1000);
    file_seconds(&mut air, 40);
    assert!(file_arrived(&air));
}

#[test]
fn stopping_another_file_changes_nothing() {
    let _alone = alone();
    let mut air = talking();
    let id = file_on_its_way(&mut air);
    air.command(0, Command::CancelFile { file_id: id ^ 1 });
    air.command(1, Command::CancelFile { file_id: id ^ 1 });
    file_seconds(&mut air, 60);
    assert!(file_arrived(&air));
}

/// The second node restarts (it keeps its identity and contacts, not its
/// sessions); the first one goes on writing.
fn restart_scenario(air: &mut Air) {
    for (req, w) in [(50u16, &b"warm one"[..]), (51, b"warm two")] {
        air.command(0, Command::SendDirect { req, dest: air.nodes[1].addr, text: text(w) });
        air.run(30);
        air.command(1, Command::SendDirect { req: req + 5, dest: air.nodes[0].addr, text: text(w) });
        air.run(30);
    }
    let secret = air.nodes[1].identity.to_secret_bytes();
    let flash = core::mem::take(&mut air.nodes[1].settings);
    air.nodes[1] = node_with(Identity::from_secret_bytes(&secret), flash);
    air.queue.clear();
    air.command(1, Command::SetTime { unix: 1_795_010_000 });
    air.run(40);
    let b = air.nodes[1].addr;
    let mut arrived = 0;
    for i in 0..4u16 {
        let words = std::format!("after restart {i}");
        air.events[1].clear();
        air.command(0, Command::SendDirect { req: 60 + i, dest: b, text: text(words.as_bytes()) });
        air.run(75);
        arrived += usize::from(air.shown(1, words.as_bytes()) > 0);
    }
    assert!(arrived >= 3, "only {arrived} of 4 arrived after the restart");
}

fn a_usb_modem_whose_host_went_silent_is_a_node_again() {
    let n = node();
    MockDriver::get().advance(Duration::from_secs(5));
    let heard = || crate::bus::USB_LAST_RX.store(Instant::now().as_secs() as u32, Relaxed);
    let pass = |n: &mut Radio, secs: u64| {
        for _ in 0..secs {
            MockDriver::get().advance(Duration::from_secs(1));
            if Instant::now() >= n.next_deadline() {
                n.on_timer();
            }
        }
    };
    heard();
    n.on_frame(heapless::Vec::from_slice(&[0x41]).unwrap());
    // A host that keeps asking keeps its modem.
    for _ in 0..12 {
        pass(n, 10);
        heard();
    }
    assert!(n.modem, "the host is there: still its modem");
    // Silence for longer than a minute (the timer may be up to a tick late).
    pass(n, 180);
    assert!(!n.modem, "the host is gone: an ordinary node");
    // The host is back.
    heard();
    n.on_frame(heapless::Vec::from_slice(&[0x41]).unwrap());
    assert!(n.modem);
    crate::bus::USB_LAST_RX.store(0, Relaxed);
}

#[cfg(feature = "sensor")]
fn a_modem_keeps_reading_its_sensor() {
    let n = node();
    n.test_sleep();
    n.on_frame(heapless::Vec::from_slice(&[0x41]).unwrap());
    crate::bus::SENSE_REQ.reset();
    let mut read = false;
    for _ in 0..120 {
        MockDriver::get().advance(Duration::from_secs(1));
        if Instant::now() >= n.next_deadline() {
            n.on_timer();
        }
        read |= crate::bus::SENSE_REQ.try_take().is_some();
    }
    assert!(read, "the sensor was not read in modem mode");
}

#[cfg(feature = "sensor")]
fn a_sleeping_sensor_node_wakes_its_radio_in_modem_mode() {
    for modem in [false, true] {
        let n = node();
        n.test_sleep();
        crate::bus::RADIO_SLEEP.reset();
        if modem {
            n.on_frame(heapless::Vec::from_slice(&[0x41]).unwrap());
        }
        let mut woke = None;
        for s in 0..3600 {
            MockDriver::get().advance(Duration::from_secs(1));
            if Instant::now() >= n.next_deadline() {
                n.on_timer();
            }
            if crate::bus::RADIO_SLEEP.try_take() == Some(false) {
                woke = Some(s);
                break;
            }
        }
        assert!(woke.is_some(), "modem {modem}: the radio stays asleep");
    }
}

#[cfg(feature = "sensor")]
fn a_sensor_reports_to_its_server_and_to_its_owner_when_that_is_silent() {
    let n = node();
    let master = Identity::from_secret_bytes(&[3; 64]).public();
    assert_eq!(n.test_server_report(master), (1 << 4, 1));
}

#[cfg(feature = "sensor")]
#[test]
fn a_late_acknowledgement_still_counts_for_a_sensor_report() {
    assert_eq!(node().test_late_ack(), (1, 0));
}

fn events_out() -> Vec<Event> {
    let mut v = Vec::new();
    while let Ok(f) = USB_OUT.try_receive() {
        if let Ok(e) = Event::decode(&f[2..]) {
            v.push(e);
        }
    }
    v
}

#[test]
fn joining_a_channel_again_changes_its_area_and_the_app_hears_it() {
    let _alone = alone();
    let n = node();
    let join = |n: &mut Radio, name: &str| {
        let f = heapless::Vec::from_slice(&Command::JoinChannel { name: text(name.as_bytes()) }.encode()[2..]).unwrap();
        n.on_frame(f);
    };
    join(n, "#test@nordjylland");
    join(n, "#test@midtjylland");
    join(n, "#test");
    let joined: Vec<_> = events_out()
        .into_iter()
        .filter_map(|e| match e {
            Event::ChannelJoined { channel, name } => Some((channel, std::string::String::from_utf8_lossy(&name).into_owned())),
            _ => None,
        })
        .collect();
    let joined: Vec<_> = joined.into_iter().filter(|j| j.1 != "public").collect();
    let names: Vec<_> = joined.iter().map(|j| j.1.as_str()).collect();
    assert_eq!(names, ["#test@nordjylland", "#test@midtjylland", "#test"]);
    assert!(joined.iter().all(|j| j.0 == joined[0].0), "the area must not change the channel address");
    assert_eq!(n.channels.iter().filter(|c| c.2.starts_with("#test")).count(), 1);
}

#[test]
fn a_received_channel_message_carries_the_area_it_was_sent_to() {
    let _alone = alone();
    let n = node();
    let f = heapless::Vec::from_slice(&Command::JoinChannel { name: text(b"#test@nordjylland") }.encode()[2..]).unwrap();
    n.on_frame(f);
    let _ = events_out();
    let key = hashtag_key("#test");
    let ch = channel_address(&key);
    let from = Identity::generate(&mut OsRng).address();
    let mut out = [0u8; 255];
    let len = seal::seal_channel(&key, &from, [1; 8], b"hi", &mut out).unwrap();
    let region = maarse_core::region::region_id("nordjylland");
    n.on_deliver_in(PacketType::Channel, ch, &out[..len], 2, region);
    let got = events_out();
    assert!(
        got.iter().any(|e| matches!(e, Event::ChannelReceived { region: r, hops: 2, .. } if *r == region && *r != 0)),
        "{got:?}"
    );
}

// ---------- the report after a firmware update ----------

/// The second radio restarts as after an update started by the first one.
fn updated(rolled_back: bool, admin: bool) -> Air {
    let mut air = talking();
    let a = air.nodes[0].addr;
    let secret = air.nodes[1].identity.to_secret_bytes();
    let mut flash = core::mem::take(&mut air.nodes[1].settings);
    // The administrator's key is in flash, as after a command from it.
    flash.contacts.push(air.nodes[0].identity.public().to_bytes());
    flash.admins = if admin { std::vec![a] } else { Vec::new() };
    flash.starter = Some((a, Some(Path::new())));
    (flash.ota, flash.trial, flash.rolled_back) = (true, !rolled_back, rolled_back);
    air.queue.clear();
    air.events = Default::default();
    air.sent_by_b.clear();
    air.nodes[1] = node_with(Identity::from_secret_bytes(&secret), flash);
    air
}

/// The firmware states the first radio's app got from the second, unasked or not.
fn states(air: &Air) -> Vec<u8> {
    let b = air.nodes[1].addr;
    air.events[0]
        .iter()
        .filter_map(|e| match e {
            Event::RemoteReply { from, frame } if *from == b => match Event::decode(frame) {
                Ok(Event::OtaState { state, .. }) => Some(state),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn remote(air: &mut Air, c: Command) {
    let dest = air.nodes[1].addr;
    air.command(0, Command::Remote { req: 1, dest, frame: text(&c.encode()[2..]) });
}

use maarse_core::companion::ota_state;

#[test]
fn a_node_on_trial_reports_to_the_administrator_and_is_confirmed_at_once() {
    let _one = alone();
    let mut air = updated(false, true);
    air.run(10);
    assert_eq!(states(&air), [ota_state::TRIAL], "no report within 10 s");
    // It went along the stored route: no search of the network.
    assert!(air.sent_by_b.iter().all(|s| s.1 == PacketType::Data), "{:?}", air.sent_by_b);
    remote(&mut air, Command::OtaConfirm { req: 0, keep: true });
    air.run(8);
    assert_eq!(states(&air), [ota_state::TRIAL, ota_state::IDLE]);
    assert_eq!(air.nodes[1].settings.confirmed, [true]);
    // Heard from: no more reports.
    air.run(150);
    assert_eq!(states(&air).len(), 2);
}

#[test]
fn a_lost_report_is_sent_again() {
    let _one = alone();
    let mut air = updated(false, true);
    air.deaf_a_until = Some(Instant::now() + Duration::from_secs(12));
    air.run(30);
    assert!(states(&air).contains(&ota_state::TRIAL), "never reported");
    remote(&mut air, Command::OtaConfirm { req: 0, keep: true });
    air.run(8);
    assert_eq!(states(&air).last(), Some(&ota_state::IDLE));
}

#[test]
fn a_question_is_answered_when_every_report_was_lost() {
    let _one = alone();
    let mut air = updated(false, true);
    air.deaf_a_until = Some(Instant::now() + Duration::from_secs(300));
    air.run(300);
    assert!(states(&air).is_empty());
    // As the host does before it waits for the node: a new session, so that
    // the restarted node can read the first question.
    let b = air.nodes[1].identity.public();
    let node = &mut *air.nodes[0];
    ratchet::reset(&node.identity, &b, &mut node.sessions, &mut OsRng).unwrap();
    for _ in 0..3 {
        remote(&mut air, Command::OtaStatus);
        air.run(20);
    }
    // The state in the answer depends on the release key built into the tests.
    assert!(!states(&air).is_empty(), "the node could not be reached again");
}

#[test]
fn a_trial_the_administrator_never_answers_is_rolled_back() {
    let _one = alone();
    let mut air = updated(false, true);
    air.deaf_a_until = Some(Instant::now() + Duration::from_secs(2000));
    air.run(crate::ota::TRIAL_SECS + 5);
    assert_eq!(air.nodes[1].settings.confirmed, [false]);
    // A handful of reports and the router's own retries, no more.
    assert!(air.sent_by_b.len() <= 16, "{} packets", air.sent_by_b.len());
}

#[test]
fn a_rollback_is_reported_once_the_old_firmware_is_back() {
    let _one = alone();
    let mut air = updated(true, true);
    assert!(air.nodes[1].settings.starter.is_none(), "kept after a rollback");
    air.run(10);
    assert_eq!(states(&air), [ota_state::ROLLED_BACK]);
}

#[test]
fn the_route_stored_before_the_radio_switch_outlives_the_one_in_the_router() {
    let _one = alone();
    let mut air = talking();
    let a = air.nodes[0].addr;
    let b = &mut *air.nodes[1];
    assert!(b.router.has_route(&a));
    b.ota_store(Some(a));
    b.router.forget_route(&a);
    // At the installation there is no route any more.
    b.ota_store(Some(a));
    assert!(b.settings.starter.as_ref().is_some_and(|s| s.0 == a && s.1.is_some()), "{:?}", b.settings.starter);
    // An update over a cable forgets it.
    b.ota_store(None);
    assert!(b.settings.starter.is_none());
}

#[test]
fn only_an_administrator_gets_the_report() {
    let _one = alone();
    let mut air = updated(false, false);
    air.run(150);
    assert!(states(&air).is_empty() && air.sent_by_b.is_empty(), "{:?}", air.sent_by_b);
}

#[test]
fn a_restart_that_was_no_update_tells_nothing_and_forgets_the_starter() {
    let _one = alone();
    let mut air = updated(false, true);
    let secret = air.nodes[1].identity.to_secret_bytes();
    let mut flash = core::mem::take(&mut air.nodes[1].settings);
    (flash.trial, flash.rolled_back) = (false, false);
    air.sent_by_b.clear();
    air.nodes[1] = node_with(Identity::from_secret_bytes(&secret), flash);
    air.run(150);
    assert!(states(&air).is_empty() && air.nodes[1].settings.starter.is_none());
}

// ---------------------------------------------------------------- relay

#[cfg(feature = "sensor")]
mod relay {
    use super::*;
    use maarse_core::sensor::{op, set_output_data};

    fn secs(n: u64) {
        MockDriver::get().advance(Duration::from_secs(n));
    }

    fn relay_node(default_s: u16, max_s: u16, sleeps: bool) -> (&'static mut Radio, Address) {
        let n = node();
        let admin = Address([7; 16]);
        n.test_relay_program(default_s, max_s, sleeps);
        n.test_admin(admin);
        crate::bus::OUT_DRIVE.reset();
        (n, admin)
    }

    #[test]
    fn an_owner_comes_in_two_pieces_and_a_known_person_keeps_their_slot() {
        use maarse_core::sensor::OWNER_PIECE;
        let _alone = alone();
        let (n, admin) = relay_node(60, 0, false);
        let master = Identity::generate(&mut OsRng);
        let list = maarse_crypto::person::DeviceList::issue(&master, 1, 0, false, &[Address([9; 16])]).unwrap();
        let mut whole: heapless::Vec<u8, 250> = heapless::Vec::new();
        let _ = whole.push(2u8);
        let _ = whole.extend_from_slice(&master.public().to_bytes());
        let _ = whole.extend_from_slice(&list.to_bytes());
        assert!(whole.len() > OWNER_PIECE && whole.len() <= 2 * OWNER_PIECE + 1, "two pieces are enough: {}", whole.len());
        let (a, b) = whole.split_at(OWNER_PIECE);
        let piece = |i: u8, bytes: &[u8]| { let mut d: heapless::Vec<u8, 250> = heapless::Vec::new(); let _ = d.extend_from_slice(&[i, 2]); let _ = d.extend_from_slice(bytes); d };
        // Out of order, and one piece alone does nothing.
        n.test_remote(admin, 1, op::ADD_OWNER_PIECE, &piece(1, b));
        assert_eq!(n.test_owners(), 0);
        n.test_remote(admin, 2, op::ADD_OWNER_PIECE, &piece(0, a));
        assert_eq!(n.test_owners(), 1);
        // The same person again, in another slot number: the slot is kept, nobody is added.
        let mut again = whole.clone();
        again[0] = 3;
        let (a, b) = again.split_at(OWNER_PIECE);
        n.test_remote(admin, 3, op::ADD_OWNER_PIECE, &piece(0, a));
        n.test_remote(admin, 4, op::ADD_OWNER_PIECE, &piece(1, b));
        assert_eq!(n.test_owners(), 1);
    }

    #[test]
    fn an_administrator_switches_the_relay_on_for_its_default_time() {
        let _alone = alone();
        let (n, admin) = relay_node(60, 0, false);
        n.test_remote(admin, 1, op::SET_OUTPUT, &set_output_data(0, true, None));
        assert!(n.test_out_on());
        assert_eq!(crate::bus::OUT_DRIVE.try_take().unwrap().as_slice(), &[(0, false, true)], "the board is told to drive the pin");
        secs(59);
        n.test_out_tick();
        assert!(n.test_out_on(), "still on after 59 s");
        secs(2);
        n.test_out_tick();
        assert!(!n.test_out_on(), "off after 60 s");
        assert_eq!(crate::bus::OUT_DRIVE.try_take().unwrap().as_slice(), &[(0, false, false)]);
    }

    #[test]
    fn seconds_in_the_command_override_the_default() {
        let _alone = alone();
        let (n, admin) = relay_node(60, 0, false);
        n.test_remote(admin, 1, op::SET_OUTPUT, &set_output_data(0, true, Some(5)));
        secs(4);
        n.test_out_tick();
        assert!(n.test_out_on());
        secs(2);
        n.test_out_tick();
        assert!(!n.test_out_on());
        // Off by hand, before the time is up.
        n.test_remote(admin, 2, op::SET_OUTPUT, &set_output_data(0, true, Some(500)));
        n.test_remote(admin, 3, op::SET_OUTPUT, &set_output_data(0, false, None));
        assert!(!n.test_out_on());
    }

    #[test]
    fn zero_seconds_means_constant_unless_a_longest_time_is_set() {
        let _alone = alone();
        let (n, admin) = relay_node(60, 0, false);
        n.test_remote(admin, 1, op::SET_OUTPUT, &set_output_data(0, true, Some(0)));
        secs(7200);
        n.test_out_tick();
        assert!(n.test_out_on(), "constant: still on after two hours");
        let (n, admin) = relay_node(0, 600, false);
        n.test_remote(admin, 1, op::SET_OUTPUT, &set_output_data(0, true, None));
        secs(599);
        n.test_out_tick();
        assert!(n.test_out_on());
        secs(2);
        n.test_out_tick();
        assert!(!n.test_out_on(), "the longest time ends a constant on");
    }

    #[test]
    fn the_longest_time_clamps_every_request_and_a_repeat_cannot_stretch_it() {
        let _alone = alone();
        let (n, admin) = relay_node(60, 600, false);
        n.test_remote(admin, 1, op::SET_OUTPUT, &set_output_data(0, true, Some(3600)));
        secs(601);
        n.test_out_tick();
        assert!(!n.test_out_on(), "3600 s asked, 600 s allowed");
        // On for 300 s, and the same command again after 500 s (its answer was lost).
        n.test_remote(admin, 2, op::SET_OUTPUT, &set_output_data(0, true, Some(300)));
        secs(500);
        n.test_remote(admin, 3, op::SET_OUTPUT, &set_output_data(0, true, Some(300)));
        n.test_out_tick();
        assert!(n.test_out_on());
        secs(99);
        n.test_out_tick();
        assert!(n.test_out_on(), "600 s after the first switch-on, not yet");
        secs(2);
        n.test_out_tick();
        assert!(!n.test_out_on(), "a repeat does not move the longest time");
    }

    #[test]
    fn a_stranger_and_a_replayed_command_change_nothing() {
        let _alone = alone();
        let (n, admin) = relay_node(60, 0, false);
        n.test_remote(Address([9; 16]), 1, op::SET_OUTPUT, &set_output_data(0, true, None));
        assert!(!n.test_out_on(), "not an administrator or an owner");
        n.test_remote(admin, 5, op::SET_OUTPUT, &set_output_data(0, true, None));
        n.test_remote(admin, 6, op::SET_OUTPUT, &set_output_data(0, false, None));
        assert!(!n.test_out_on());
        n.test_remote(admin, 6, op::SET_OUTPUT, &set_output_data(0, true, None));
        assert!(!n.test_out_on(), "the same counter again is dropped");
        n.test_remote(admin, 7, op::SET_OUTPUT, &set_output_data(3, true, None));
        assert!(!n.test_out_on(), "no output 3");
        n.test_remote(admin, 8, op::SET_OUTPUT, &[0, 7]);
        assert!(!n.test_out_on(), "a state that is neither 0 nor 1");
    }

    #[test]
    fn no_deep_sleep_while_an_output_is_on_and_the_state_is_reported() {
        let _alone = alone();
        let (n, admin) = relay_node(60, 0, true);
        assert!(n.test_finish_sleeps(), "an idle battery node sleeps: this is the control for the next lines");
        let (n, admin2) = relay_node(60, 0, true);
        let _ = admin;
        n.test_remote(admin2, 1, op::SET_OUTPUT, &set_output_data(0, true, None));
        assert!(!n.test_finish_sleeps(), "a relay that is on keeps the node awake");
        // A report goes out for the change although no report is due, and it holds the state.
        let (n, admin3) = relay_node(60, 0, true);
        n.test_remote(admin3, 1, op::SET_OUTPUT, &set_output_data(0, true, None));
        assert_eq!(n.test_relay_report(), (1, Some(1)));
    }
}
