//! Satellite link: a slow, delayed, expensive link type for message-sized
//! satellite modems (Trillium, Iridium SBD, Swarm and similar).
//!
//! Such a modem is very unlike LoRa or TCP: a message is a few hundred bytes
//! at most, it only goes out while a satellite is overhead (a *pass*), it
//! arrives minutes later, and every message costs money. This module keeps
//! everything that does not depend on one vendor's modem:
//!
//! * [`SatModem`]: the small interface a vendor driver implements.
//! * [`SatLink`]: store-and-forward on top of any modem. Packets wait in an
//!   outbox ordered by Må:rse priority (`qos::priority`), are split into
//!   fragments that fit the modem, are sent only when the modem can send and
//!   the message budget allows, and are reassembled at the other end.
//! * [`SimSky`] / [`SimModem`]: a simulated satellite and ground station with
//!   pass windows, latency and loss, so the behavior can be tested without
//!   hardware.
//!
//! A real driver only has to implement [`SatModem`]; the simulator uses
//! [`SimModem`].

use maarse_core::qos;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What a modem can do, for the layer on top.
#[derive(Clone, Copy, Debug)]
pub struct SatCaps {
    /// Largest message that can be sent up.
    pub max_up: usize,
    /// Largest message that can arrive.
    pub max_down: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SatError {
    /// No satellite in view (or no network): try again later.
    NoPass,
    TooBig,
}

/// The interface of a satellite modem driver. All times are seconds on one clock.
pub trait SatModem {
    fn caps(&self) -> SatCaps;
    /// True when a message sent now has a chance to go out.
    fn can_send(&self, now: u64) -> bool;
    fn send(&mut self, now: u64, data: &[u8]) -> Result<(), SatError>;
    /// Messages that have arrived since the last call.
    fn poll(&mut self, now: u64) -> Vec<Vec<u8>>;
}

/// A boxed driver is a driver, so the host can choose one at run time.
impl<T: SatModem + ?Sized> SatModem for Box<T> {
    fn caps(&self) -> SatCaps {
        (**self).caps()
    }
    fn can_send(&self, now: u64) -> bool {
        (**self).can_send(now)
    }
    fn send(&mut self, now: u64, data: &[u8]) -> Result<(), SatError> {
        (**self).send(now, data)
    }
    fn poll(&mut self, now: u64) -> Vec<Vec<u8>> {
        (**self).poll(now)
    }
}

// ---------- what may cross a satellite link ----------

/// True when `packet` may be sent on a satellite link. The link is slow,
/// delayed and costs money per message, so only a few kinds cross it:
///
/// * acknowledgements, path responses and carry "delivered" notices
///   ([`qos::PRIO_CONTROL`]);
/// * direct messages that are already routed (they have a path, so they
///   are meant for one next hop, not flooded), carried messages and mailbox
///   deposits ([`qos::PRIO_DIRECT`]);
/// * signed alerts on the bulletin channel (`urgent_channel`);
/// * our own announce (`own`), so the other end learns our key and route;
/// * a route search or key request we start ourselves or that a node on our own side (a phone behind this host) started (hops 0 or 1), so a first message can find
///   its way; the answer comes back routed.
///
/// Everything else stays off: file chunks and other bulk, channel chatter,
/// path requests and other floods, trace routes, scans and IP tunnel datagrams.
pub fn allowed(packet: &[u8], urgent_channel: &maarse_core::Address, own: &maarse_core::Address) -> bool {
    use maarse_core::packet::{Header, PacketType};
    let Ok((h, _)) = Header::decode(packet) else { return false };
    match h.ptype {
        PacketType::Announce | PacketType::Hello => return h.dest == *own,
        // A route search we start ourselves (hops 0) is one message; the answer comes back routed.
        // A search passing through from the other side is a flood and stays off.
        PacketType::PathRequest | PacketType::KeyRequest => return h.hops <= 1,
        PacketType::Datagram => return false,
        PacketType::Data | PacketType::Deposit | PacketType::Carry if h.path.is_none() && qos::priority(packet) != qos::PRIO_CONTROL => {
            return false;
        }
        _ => {}
    }
    qos::priority_with(packet, urgent_channel) <= qos::PRIO_DIRECT
}

// ---------- fragmentation ----------

const MAGIC: u8 = 0x5A;
/// Magic, message number, fragment index, fragment count.
const HEADER: usize = 4;

fn fragment(msg_no: u8, pkt: &[u8], max: usize) -> Option<Vec<Vec<u8>>> {
    let room = max.checked_sub(HEADER).filter(|r| *r > 0)?;
    let n = pkt.len().div_ceil(room).max(1);
    if n > 255 {
        return None;
    }
    Some(
        pkt.chunks(room.max(1))
            .enumerate()
            .map(|(i, c)| {
                let mut f = vec![MAGIC, msg_no, i as u8, n as u8];
                f.extend_from_slice(c);
                f
            })
            .collect(),
    )
}

struct Partial {
    parts: Vec<Option<Vec<u8>>>,
    started: u64,
}

/// A half-built packet is dropped after this long (a lost fragment is not coming back).
const REASSEMBLY_TIMEOUT_S: u64 = 6 * 3600;

// ---------- the store-and-forward layer ----------

struct Queued {
    prio: u8,
    seq: u64,
    frags: Vec<Vec<u8>>,
    next: usize,
}

/// Limit on messages sent in a window, because they cost money.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub per_window: u32,
    pub window_s: u64,
}

pub struct SatLink<M: SatModem> {
    pub modem: M,
    outbox: Vec<Queued>,
    next_msg: u8,
    seq: u64,
    reasm: HashMap<u8, Partial>,
    budget: Budget,
    window_start: u64,
    used: u32,
    /// Packets dropped because the outbox was full.
    pub dropped: u32,
    /// Messages handed to the modem.
    pub sent_messages: u32,
    /// Packets completely received.
    pub received: u32,
    /// Packets on this channel (the signed alert channel) go before everything else.
    pub urgent_channel: Option<maarse_core::Address>,
}

/// Most packets waiting at once; the least important are dropped first.
const OUTBOX_MAX: usize = 64;

impl<M: SatModem> SatLink<M> {
    pub fn new(modem: M, budget: Budget) -> Self {
        SatLink { modem, outbox: Vec::new(), next_msg: 0, seq: 0, reasm: HashMap::new(), budget, window_start: 0, used: 0, dropped: 0, sent_messages: 0, received: 0, urgent_channel: None }
    }

    /// Queues a Må:rse packet. Returns false if it can never be sent (it
    /// needs more than 255 fragments).
    pub fn submit(&mut self, pkt: &[u8]) -> bool {
        let prio = match &self.urgent_channel {
            Some(c) if qos::priority(pkt) == qos::PRIO_CHANNEL && qos::priority_with(pkt, c) == qos::PRIO_DIRECT => 0,
            _ => qos::priority(pkt),
        };
        self.submit_with(pkt, prio)
    }

    /// Like [`SatLink::submit`] with a priority chosen by the caller, e.g.
    /// `qos::priority_with` so that signed alerts on the bulletin channel go
    /// before ordinary direct messages.
    pub fn submit_with(&mut self, pkt: &[u8], prio: u8) -> bool {
        let msg_no = self.next_msg;
        self.next_msg = self.next_msg.wrapping_add(1);
        let Some(frags) = fragment(msg_no, pkt, self.modem.caps().max_up) else { return false };
        self.seq += 1;
        self.outbox.push(Queued { prio, seq: self.seq, frags, next: 0 });
        // Most important first, then oldest first.
        self.outbox.sort_by_key(|q| (q.prio, q.seq));
        while self.outbox.len() > OUTBOX_MAX {
            self.outbox.pop();
            self.dropped += 1;
        }
        true
    }

    pub fn queued(&self) -> usize {
        self.outbox.len()
    }

    /// Messages handed to the modem in the current budget window.
    pub fn used(&self) -> u32 {
        self.used
    }

    /// Fragments still waiting in the outbox (a packet may need several).
    pub fn queued_fragments(&self) -> usize {
        self.outbox.iter().map(|q| q.frags.len() - q.next).sum()
    }

    /// Sends what the modem and the budget allow, and returns the packets
    /// that have been completely received.
    pub fn tick(&mut self, now: u64) -> Vec<Vec<u8>> {
        if now >= self.window_start + self.budget.window_s {
            self.window_start = now;
            self.used = 0;
        }
        while self.used < self.budget.per_window && self.modem.can_send(now) {
            let Some(q) = self.outbox.first_mut() else { break };
            match self.modem.send(now, &q.frags[q.next]) {
                Ok(()) => {
                    self.used += 1;
                    self.sent_messages += 1;
                    q.next += 1;
                    if q.next == q.frags.len() {
                        self.outbox.remove(0);
                    }
                }
                Err(SatError::NoPass) => break,
                Err(SatError::TooBig) => {
                    self.outbox.remove(0);
                    self.dropped += 1;
                }
            }
        }
        let mut done = Vec::new();
        for m in self.modem.poll(now) {
            if let Some(p) = self.accept(now, &m) {
                self.received += 1;
                done.push(p);
            }
        }
        self.reasm.retain(|_, p| now.saturating_sub(p.started) < REASSEMBLY_TIMEOUT_S);
        done
    }

    fn accept(&mut self, now: u64, m: &[u8]) -> Option<Vec<u8>> {
        let [magic, no, idx, n, body @ ..] = m else { return None };
        if *magic != MAGIC || *n == 0 || idx >= n {
            return None;
        }
        let p = self.reasm.entry(*no).or_insert_with(|| Partial { parts: vec![None; *n as usize], started: now });
        if p.parts.len() != *n as usize {
            // A new message with a reused number: start over.
            *p = Partial { parts: vec![None; *n as usize], started: now };
        }
        p.parts[*idx as usize] = Some(body.to_vec());
        if p.parts.iter().all(Option::is_some) {
            let p = self.reasm.remove(no)?;
            let pkt: Vec<u8> = p.parts.into_iter().flatten().flatten().collect();
            return (!pkt.is_empty() && pkt.len() <= maarse_core::MAX_PACKET).then_some(pkt);
        }
        None
    }
}

// ---------- simulated satellite ----------

/// When a satellite is overhead: a window of `length_s` every `period_s`,
/// starting at `offset_s`.
#[derive(Clone, Copy, Debug)]
pub struct PassSchedule {
    pub period_s: u64,
    pub length_s: u64,
    pub offset_s: u64,
}

impl PassSchedule {
    pub fn open(&self, now: u64) -> bool {
        now >= self.offset_s && (now - self.offset_s) % self.period_s < self.length_s
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SkyConfig {
    pub caps: SatCaps,
    pub passes: PassSchedule,
    /// Time from send to arrival, seconds.
    pub latency_s: u64,
    /// Share of messages lost, 0-100 (deterministic from `seed`).
    pub loss_percent: u8,
    pub seed: u64,
}

struct InFlight {
    due: u64,
    data: Vec<u8>,
}

#[derive(Default)]
struct SkyState {
    to_ground: Vec<InFlight>,
    to_device: Vec<InFlight>,
    rng: u64,
    pub lost: u32,
}

/// A simulated satellite between a device and a ground station.
#[derive(Clone)]
pub struct SimSky {
    cfg: SkyConfig,
    state: Arc<Mutex<SkyState>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Device,
    Ground,
}

impl SimSky {
    pub fn new(cfg: SkyConfig) -> Self {
        SimSky { cfg, state: Arc::new(Mutex::new(SkyState { rng: cfg.seed | 1, ..Default::default() })) }
    }

    pub fn modem(&self, side: Side) -> SimModem {
        SimModem { sky: self.clone(), side }
    }

    pub fn lost(&self) -> u32 {
        self.state.lock().unwrap().lost
    }
}

/// One end of a [`SimSky`]. The device end only sends and receives during a
/// pass; the ground station is on the internet and is always reachable, but
/// a message for the device waits until a pass.
pub struct SimModem {
    sky: SimSky,
    side: Side,
}

impl SatModem for SimModem {
    fn caps(&self) -> SatCaps {
        self.sky.cfg.caps
    }

    fn can_send(&self, now: u64) -> bool {
        self.side == Side::Ground || self.sky.cfg.passes.open(now)
    }

    fn send(&mut self, now: u64, data: &[u8]) -> Result<(), SatError> {
        let cfg = self.sky.cfg;
        let max = if self.side == Side::Device { cfg.caps.max_up } else { cfg.caps.max_down };
        if data.len() > max {
            return Err(SatError::TooBig);
        }
        if !self.can_send(now) {
            return Err(SatError::NoPass);
        }
        let mut s = self.sky.state.lock().unwrap();
        // xorshift: the same seed gives the same losses.
        s.rng ^= s.rng << 13;
        s.rng ^= s.rng >> 7;
        s.rng ^= s.rng << 17;
        if (s.rng % 100) < cfg.loss_percent as u64 {
            s.lost += 1;
            return Ok(()); // The modem accepted it; the sky lost it.
        }
        let m = InFlight { due: now + cfg.latency_s, data: data.to_vec() };
        match self.side {
            Side::Device => s.to_ground.push(m),
            Side::Ground => s.to_device.push(m),
        }
        Ok(())
    }

    fn poll(&mut self, now: u64) -> Vec<Vec<u8>> {
        let open = self.can_send(now);
        let mut s = self.sky.state.lock().unwrap();
        let q = match self.side {
            Side::Device => &mut s.to_device,
            Side::Ground => &mut s.to_ground,
        };
        // To the device only during a pass; to the ground station any time.
        if self.side == Side::Device && !open {
            return Vec::new();
        }
        let (due, wait): (Vec<_>, Vec<_>) = q.drain(..).partition(|m| m.due <= now);
        *q = wait;
        due.into_iter().map(|m| m.data).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maarse_core::MAX_PACKET;

    fn sky(loss: u8, up: usize) -> SimSky {
        SimSky::new(SkyConfig {
            caps: SatCaps { max_up: up, max_down: 270 },
            passes: PassSchedule { period_s: 5400, length_s: 600, offset_s: 1000 },
            latency_s: 60,
            loss_percent: loss,
            seed: 7,
        })
    }

    const BUDGET: Budget = Budget { per_window: 100, window_s: 86_400 };

    /// A packet whose first byte gives a priority class: copied from what qos expects.
    fn packet(prio_byte: u8, len: usize) -> Vec<u8> {
        let mut p = vec![prio_byte; len];
        p[0] = prio_byte;
        p
    }

    fn run(dev: &mut SatLink<SimModem>, ground: &mut SatLink<SimModem>, from: u64, to: u64) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let (mut at_ground, mut at_device) = (Vec::new(), Vec::new());
        for t in (from..to).step_by(10) {
            at_ground.extend(ground.tick(t));
            at_device.extend(dev.tick(t));
        }
        (at_ground, at_device)
    }

    /// Rule: only priority control, routed direct messages, alerts and our own announce may cross.
    #[test]
    fn only_priority_traffic_may_use_a_satellite_link() {
        use maarse_core::Address;
        use maarse_core::packet::{Header, PacketType, Path, encode};
        let (own, other, bulletin) = (Address([1; 16]), Address([2; 16]), Address([9; 16]));
        let enc = |h: Header| encode(&h, b"payload").unwrap().to_vec();
        let routed = |t| enc(Header::new(t, other).with_path(Path::from_slice(&[7, 8]).unwrap()));
        let ok = |p: &[u8]| allowed(p, &bulletin, &own);
        // Allowed.
        assert!(ok(&routed(PacketType::Data)), "routed direct message");
        assert!(ok(&routed(PacketType::Ack)), "acknowledgement");
        assert!(ok(&enc(Header::new(PacketType::Ack, other))), "ack without path");
        assert!(ok(&enc(Header::new(PacketType::Channel, bulletin))), "alert on the bulletin channel");
        assert!(ok(&enc(Header::new(PacketType::Announce, own))), "own announce");
        assert!(ok(&routed(PacketType::Deposit)), "mailbox deposit");
        // Refused: bulk, floods, chatter, tunnel.
        assert!(!ok(&routed(PacketType::Fragment)), "file chunk");
        assert!(!ok(&enc(Header::new(PacketType::Fragment, other))), "file chunk without path");
        assert!(!ok(&enc(Header::new(PacketType::Data, other))), "a flooded direct message");
        assert!(!ok(&enc(Header::new(PacketType::Channel, other))), "ordinary channel text");
        assert!(ok(&enc(Header::new(PacketType::PathRequest, other))), "our own route search");
        let mut passing = Header::new(PacketType::PathRequest, other);
        passing.hops = 2;
        assert!(!ok(&enc(passing)), "a route search passing through");
        assert!(!ok(&enc(Header::new(PacketType::Announce, other))), "someone else's announce");
        assert!(!ok(&enc(Header::new(PacketType::Probe, other))), "trace route");
        assert!(!ok(&routed(PacketType::Datagram)), "IP tunnel");
        assert!(!ok(b"\x00garbage"), "not a packet");
    }

    #[test]
    fn fragments_fit_the_modem_and_reassemble() {
        let pkt: Vec<u8> = (0..MAX_PACKET as u32).map(|i| i as u8).collect();
        let f = fragment(3, &pkt, 100).unwrap();
        assert_eq!(f.len(), 3);
        assert!(f.iter().all(|x| x.len() <= 100));
        assert!(fragment(3, &pkt, HEADER).is_none());
    }

    #[test]
    fn nothing_leaves_without_a_pass() {
        let s = sky(0, 100);
        let mut dev = SatLink::new(s.modem(Side::Device), BUDGET);
        let mut ground = SatLink::new(s.modem(Side::Ground), BUDGET);
        let pkt = packet(5, 200);
        assert!(dev.submit(&pkt));
        let (g, _) = run(&mut dev, &mut ground, 0, 990);
        assert!(g.is_empty());
        assert_eq!(dev.sent_messages, 0);
        assert_eq!(dev.queued(), 1);
        // The first pass opens at 1000; fragments arrive 60 s later.
        let (g, _) = run(&mut dev, &mut ground, 990, 1200);
        assert_eq!(g, vec![pkt]);
        assert_eq!(dev.queued(), 0);
    }

    #[test]
    fn works_both_ways_and_downlink_waits_for_a_pass() {
        let s = sky(0, 340);
        let mut dev = SatLink::new(s.modem(Side::Device), BUDGET);
        let mut ground = SatLink::new(s.modem(Side::Ground), BUDGET);
        let down = packet(5, 250);
        ground.submit(&down); // Sent at once (internet side) but held by the sky.
        let (_, d) = run(&mut dev, &mut ground, 0, 990);
        assert!(d.is_empty(), "no delivery without a pass");
        let (_, d) = run(&mut dev, &mut ground, 990, 1100);
        assert_eq!(d, vec![down]);
    }

    #[test]
    fn important_packets_go_first() {
        let s = sky(0, 340);
        let mut dev = SatLink::new(s.modem(Side::Device), Budget { per_window: 1, window_s: 86_400 });
        let low = packet(0xFE, 100);
        let high = packet(0, 100);
        let (pl, ph) = (qos::priority(&low), qos::priority(&high));
        dev.submit(&low);
        dev.submit(&high);
        let mut ground = SatLink::new(s.modem(Side::Ground), BUDGET);
        // Budget of one message per day: only the most important goes.
        let (g, _) = run(&mut dev, &mut ground, 990, 1300);
        assert_eq!(g.len(), 1);
        assert_eq!(qos::priority(&g[0]), pl.min(ph), "priorities low={pl} high={ph}");
        assert_eq!(dev.queued(), 1);
    }

    /// An alert (a packet on the urgent channel) leaves before an older direct message and a path request.
    #[test]
    fn alerts_go_first() {
        use maarse_core::Address;
        use maarse_core::packet::{Header, PacketType, Path, encode};
        let bulletin = Address([9; 16]);
        let enc = |h: Header| encode(&h, b"payload").unwrap().to_vec();
        let direct = enc(Header::new(PacketType::Data, Address([2; 16])).with_path(Path::from_slice(&[1]).unwrap()));
        let request = enc(Header::new(PacketType::PathRequest, Address([2; 16])));
        let alert = enc(Header::new(PacketType::Channel, bulletin));
        let s = sky(0, 340);
        let mut dev = SatLink::new(s.modem(Side::Device), Budget { per_window: 1, window_s: 86_400 });
        dev.urgent_channel = Some(bulletin);
        dev.submit(&request);
        dev.submit(&direct);
        dev.submit(&alert);
        let mut ground = SatLink::new(s.modem(Side::Ground), BUDGET);
        let (g, _) = run(&mut dev, &mut ground, 990, 1300);
        assert_eq!(g, vec![alert], "the alert was not first");
    }

    #[test]
    fn budget_resets_each_window() {
        let s = sky(0, 340);
        let mut dev = SatLink::new(s.modem(Side::Device), Budget { per_window: 1, window_s: 3000 });
        let mut ground = SatLink::new(s.modem(Side::Ground), BUDGET);
        for i in 0..3u8 {
            dev.submit(&packet(5, 50 + i as usize));
        }
        // Pass 1 at 1000 (window 0): one message.
        let (g, _) = run(&mut dev, &mut ground, 0, 2000);
        assert_eq!(g.len(), 1);
        assert_eq!(dev.queued(), 2);
        // One message per window: the second pass (6400) sends one more, not two.
        let (g, _) = run(&mut dev, &mut ground, 2000, 7200);
        assert_eq!(g.len(), 1);
        assert_eq!(dev.queued(), 1);
    }

    #[test]
    fn lost_fragment_never_completes_and_is_cleaned_up() {
        let s = sky(40, 80);
        let mut dev = SatLink::new(s.modem(Side::Device), BUDGET);
        let mut ground = SatLink::new(s.modem(Side::Ground), BUDGET);
        for i in 0..20u8 {
            dev.submit(&packet(5, 200 + i as usize % 40));
        }
        let (g, _) = run(&mut dev, &mut ground, 0, 6 * 5400);
        assert!(s.lost() > 0, "the simulation lost something");
        assert!(g.len() < 20, "a packet missing a fragment is not delivered");
        // Every delivered packet is intact (right length and content).
        assert!(g.iter().all(|p| p.iter().all(|b| *b == 5)));
        // The incomplete ones are forgotten after the timeout.
        let _ = run(&mut dev, &mut ground, 6 * 5400, 6 * 5400 + REASSEMBLY_TIMEOUT_S + 100);
        assert!(ground.reasm.is_empty());
    }

    #[test]
    fn full_outbox_drops_the_least_important() {
        let s = sky(0, 340);
        let mut dev = SatLink::new(s.modem(Side::Device), BUDGET);
        for _ in 0..(OUTBOX_MAX + 5) {
            dev.submit(&packet(0xFE, 20));
        }
        assert_eq!(dev.queued(), OUTBOX_MAX);
        assert_eq!(dev.dropped, 5);
    }

    #[test]
    fn same_seed_same_losses() {
        let count = |seed| {
            let s = SimSky::new(SkyConfig { seed, ..SimSky::new(SkyConfig { caps: SatCaps { max_up: 100, max_down: 100 }, passes: PassSchedule { period_s: 100, length_s: 100, offset_s: 0 }, latency_s: 1, loss_percent: 30, seed: 1 }).cfg });
            let mut m = s.modem(Side::Device);
            for t in 0..200 {
                m.send(t, b"x").unwrap();
            }
            s.lost()
        };
        assert_eq!(count(5), count(5));
        assert!(count(5) > 20 && count(5) < 100);
    }
}
