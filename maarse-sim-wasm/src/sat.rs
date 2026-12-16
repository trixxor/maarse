//! Satellite links in the Denmark simulator.
//!
//! A `kind: "sat"` link joins a remote terminal (link end `a`) and a ground
//! station (end `b`, a normal backbone host). It is not a radio link and not
//! a backbone link: nothing contends for a channel, nothing is sent while no
//! satellite is overhead, and every message costs budget.
//!
//! Real code: the store-and-forward layer, fragmentation, reassembly, the
//! per-window message budget, the pass schedule, latency and loss are
//! `maarse_hostrules::satlink` (`SatLink`, `SimSky`, `SimModem`), driven by
//! simulated time. One `SatLink` per end, so each end has its own outbox,
//! priority order and budget.
//!
//! What may cross the link is decided first by the host's own rule
//! (`maarse_hostrules::satlink::allowed`, shared code). On top of it the
//! simulator models (not shared with the host): rate limits for announces and
//! requests, the check that a routed packet is for the other end, and the
//! de-duplication of a retried packet that is already waiting.

use super::*;
use maarse_hostrules::satlink::{Budget, PassSchedule, SatCaps, SatLink, Side, SimModem, SimSky, SkyConfig};
use std::collections::BTreeMap;

/// How often the links are driven (simulated time).
pub const SAT_TICK_MS: u64 = 5_000;
/// A path or key request for the same destination crosses the link at most this often.
const REQUEST_EVERY_MS: u64 = 600_000;
/// An end's own announce crosses the link at most this often.
const ANNOUNCE_EVERY_MS: u64 = 3 * 3600 * 1000;
/// A waiting entry older than this is forgotten (it can no longer be matched).
const PENDING_KEEP_MS: u64 = 12 * 3600 * 1000;

/// Counters of one direction (0: terminal to ground, 1: ground to terminal).
#[derive(Default, Clone, Debug)]
pub struct DirStats {
    /// Packets accepted onto the link.
    pub submitted: u64,
    /// A retry of a packet that was already waiting or in flight.
    pub duplicates: u64,
    /// Packets that need more fragments than the modem allows.
    pub too_big: u64,
    /// Packets kept off the link by the policy, by reason.
    pub kept_off: BTreeMap<&'static str, u64>,
    /// Packets accepted onto the link, by packet type.
    pub by_type: BTreeMap<&'static str, u64>,
    /// Packets that arrived complete, and the total / worst delay (ms).
    pub delivered: u64,
    pub delay_sum_ms: u64,
    pub delay_max_ms: u64,
}

pub struct SatChan {
    pub link: usize,
    pub spec: SatSpec,
    sky: SimSky,
    pass: PassSchedule,
    /// 0: the terminal's end (node a), 1: the ground station's end (node b).
    ends: [SatLink<SimModem>; 2],
    /// Packet id -> when it was accepted, per sending direction.
    pending: [HashMap<u64, u64>; 2],
    pub stats: [DirStats; 2],
    /// Requests that crossed: (sending node, destination node) -> when.
    requests: HashMap<(usize, usize), u64>,
}

#[derive(Default)]
pub struct SatSim {
    pub chans: Vec<SatChan>,
    pub by_link: HashMap<usize, usize>,
}

impl SatChan {
    fn new(link: usize, spec: SatSpec, seed: u64) -> SatChan {
        let pass = PassSchedule { period_s: spec.period_s.max(1), length_s: spec.length_s, offset_s: spec.offset_s };
        let caps = SatCaps { max_up: spec.max_up.max(5), max_down: spec.max_down.max(5) };
        let sky = SimSky::new(SkyConfig { caps, passes: pass, latency_s: spec.latency_s, loss_percent: spec.loss_percent.min(100), seed: seed ^ ((link as u64 + 1) * 0x9E37_79B9) });
        let budget = Budget { per_window: spec.budget, window_s: spec.budget_window_s.max(1) };
        let ends = [SatLink::new(sky.modem(Side::Device), budget), SatLink::new(sky.modem(Side::Ground), budget)];
        SatChan { link, spec, sky, pass, ends, pending: Default::default(), stats: Default::default(), requests: HashMap::default() }
    }

    /// A satellite is overhead at simulated second `t_s`.
    pub fn open(&self, t_s: u64) -> bool {
        self.pass.open(t_s)
    }

    /// Seconds until the pass state changes (a window closes or opens).
    pub fn change_in(&self, t_s: u64) -> u64 {
        let (p, l, o) = (self.pass.period_s, self.pass.length_s, self.pass.offset_s);
        if l == 0 {
            return u64::MAX;
        }
        if l >= p {
            return u64::MAX;
        }
        if t_s < o {
            return o - t_s;
        }
        let ph = (t_s - o) % p;
        if ph < l { l - ph } else { p - ph }
    }
}

impl Engine {
    /// Builds a `SatChan` for every `sat` link and schedules the first tick.
    pub(crate) fn sat_init(&mut self) {
        let mut chans = Vec::new();
        let mut by_link = HashMap::default();
        for (k, l) in self.sc.links.iter().enumerate() {
            if l.kind == "sat" && l.a < self.nodes.len() && l.b < self.nodes.len() && l.a != l.b {
                by_link.insert(k, chans.len());
                chans.push(SatChan::new(k, l.sat.clone().unwrap_or_default(), self.sc.seed));
            }
        }
        if !chans.is_empty() {
            self.schedule(SAT_TICK_MS, Ev::SatTick);
        }
        self.sat = SatSim { chans, by_link };
    }

    /// May this packet, sent by `node`, go onto satellite link `k`? `Err`
    /// names why not. Model of what the host will do for a link that is slow,
    /// expensive and never backbone: directed traffic and alerts cross;
    /// floods, bulk and files stay off.
    fn sat_policy(&mut self, ci: usize, node: usize, peer: usize, p: &Packet, raw: &[u8]) -> Result<(), &'static str> {
        use PacketType as T;
        // The host's own rule comes first (shared code): what may cross at all.
        if !maarse_hostrules::satlink::allowed(raw, &self.bulletin_channel, &self.nodes[node].router.addr) {
            return Err(match p.header.ptype {
                T::Fragment => "bulk and files",
                T::PathRequest => "host rule: passing route search",
                T::KeyRequest => "host rule: key request",
                T::Data => "host rule: unrouted data",
                T::Channel => "host rule: channel chat",
                T::Announce | T::Hello => "host rule: other's announce",
                _ => "host rule",
            });
        }
        let routed = p.header.path.is_some() && p.header.ptype != T::PathRequest;
        if routed {
            let next = p.header.path.as_ref().and_then(|path| path.get(p.header.hops as usize)).copied();
            let to_peer = match next {
                Some(n) => n == self.nodes[peer].router.id,
                None => self.nodes[peer].router.role == Role::Anchor || self.nodes[peer].kind == Kind::Host,
            };
            if !to_peer {
                return Err("not for the other end");
            }
            return match p.header.ptype {
                T::Data | T::Ack | T::PathResponse | T::Deposit => Ok(()),
                T::Fragment => Err("bulk and files"),
                _ => Err("other"),
            };
        }
        match p.header.ptype {
            // Signed alerts always cross, and go first.
            T::Channel if p.header.dest == self.bulletin_channel => Ok(()),
            T::Channel => Err("flood"),
            // Only the end's own announce, and not more often than every few
            // hours: keys of others come by key request.
            T::Announce if p.header.dest == self.nodes[node].router.addr => {
                let now = self.now;
                let ch = &mut self.sat.chans[ci];
                if ch.requests.get(&(node, usize::MAX)).is_some_and(|&t| now < t + ANNOUNCE_EVERY_MS) {
                    return Err("repeated announce");
                }
                ch.requests.insert((node, usize::MAX), now);
                Ok(())
            }
            T::Hello | T::Announce => Err("flood"),
            T::PathRequest | T::KeyRequest => {
                let Some(&d) = self.addr_idx.get(&p.header.dest) else { return Err("flood") };
                let now = self.now;
                let ch = &mut self.sat.chans[ci];
                if ch.requests.get(&(node, d)).is_some_and(|&t| now < t + REQUEST_EVERY_MS) {
                    return Err("repeated request");
                }
                ch.requests.insert((node, d), now);
                Ok(())
            }
            T::Fragment => Err("bulk and files"),
            _ => Err("flood"),
        }
    }

    /// A node's router sent `packet`: put it on satellite link `k` if the policy allows.
    pub(crate) fn sat_send(&mut self, k: usize, node: usize, p: &Packet, packet: &Buf) {
        let Some(&ci) = self.sat.by_link.get(&k) else { return };
        let (a, b) = (self.links[k].a, self.links[k].b);
        let (dir, peer) = if node == a { (0, b) } else { (1, a) };
        if node != a && node != b {
            return;
        }
        if let Err(why) = self.sat_policy(ci, node, peer, p, packet) {
            *self.sat.chans[ci].stats[dir].kept_off.entry(why).or_insert(0) += 1;
            return;
        }
        let pid = packet_id(p.header.ptype, &p.header.dest, p.payload);
        let now = self.now;
        let prio = maarse_core::qos::priority_with(packet, &self.bulletin_channel);
        let ch = &mut self.sat.chans[ci];
        ch.pending[dir].retain(|_, t| now < *t + PENDING_KEEP_MS);
        // Already waiting or in flight (one full pass cycle plus slack): a
        // router retry would only cost budget. Later it is let through again,
        // because the first copy may have been lost.
        let dedupe_ms = (ch.spec.period_s + ch.spec.latency_s + 300) * 1000;
        if ch.pending[dir].get(&pid).is_some_and(|&t| now < t + dedupe_ms) {
            ch.stats[dir].duplicates += 1;
            return;
        }
        if !ch.ends[dir].submit_with(packet, prio) {
            ch.stats[dir].too_big += 1;
            return;
        }
        ch.pending[dir].insert(pid, now);
        ch.stats[dir].submitted += 1;
        let name = if p.header.ptype == PacketType::Channel && p.header.dest == self.bulletin_channel { "Alert" } else { ptype_name(p.header.ptype) };
        *self.sat.chans[ci].stats[dir].by_type.entry(name).or_insert(0) += 1;
    }

    /// Drives every satellite link one step and delivers what has arrived.
    pub(crate) fn sat_tick(&mut self) {
        let t_s = self.now / 1000;
        for ci in 0..self.sat.chans.len() {
            let k = self.sat.chans[ci].link;
            if !self.link_ok(k) {
                continue;
            }
            let (a, b) = (self.links[k].a, self.links[k].b);
            for dir in 0..2 {
                let arrived = self.sat.chans[ci].ends[dir].tick(t_s);
                // End `dir` is node a (0) or b (1); what it receives was sent in the other direction.
                let (to, from) = if dir == 0 { (a, b) } else { (b, a) };
                for bytes in arrived {
                    self.sat_receive(ci, k, 1 - dir, from, to, &bytes);
                }
            }
        }
        self.schedule(self.now + SAT_TICK_MS, Ev::SatTick);
    }

    fn sat_receive(&mut self, ci: usize, k: usize, sent_dir: usize, from: usize, to: usize, bytes: &[u8]) {
        let Ok(p) = Packet::decode(bytes) else { return };
        let Some(packet) = Buf::from_slice(bytes).ok() else { return };
        let pid = packet_id(p.header.ptype, &p.header.dest, p.payload);
        let now = self.now;
        {
            let ch = &mut self.sat.chans[ci];
            if let Some(t0) = ch.pending[sent_dir].remove(&pid) {
                let d = now.saturating_sub(t0);
                let s = &mut ch.stats[sent_dir];
                s.delivered += 1;
                s.delay_sum_ms += d;
                s.delay_max_ms = s.delay_max_ms.max(d);
            }
        }
        self.links[k].packets += 1;
        if !self.nodes[to].alive() {
            return;
        }
        let tag = self.tags.get(&pid).copied();
        let tj = self.tag_json(pid);
        self.tr(format!("{{\"t\":{},\"ev\":\"sat\",\"link\":{k},\"from\":{from},\"to\":{to},\"pid\":\"{pid:016x}\"{tj}}}", self.now));
        let before = self.nodes[to].router.stats;
        let actions = self.nodes[to].router.on_receive(&packet, TCP_SNR, self.now);
        self.after_router(to, before, tag);
        // Not the backbone, like a trunk: a request that comes in over the
        // link is a local flood on this side.
        self.trunk_ctx = true;
        self.apply(to, actions.into_iter().collect(), tag);
        self.trunk_ctx = false;
    }

    /// State of every satellite link for the page (command `sat`).
    pub fn sat_state(&self) -> Value {
        let t_s = self.now / 1000;
        let links: Vec<Value> = self
            .sat
            .chans
            .iter()
            .map(|c| {
                let l = &self.links[c.link];
                let dirs: Vec<Value> = (0..2)
                    .map(|d| {
                        let s = &c.stats[d];
                        let off: u64 = s.kept_off.values().sum();
                        json!({
                            "queued": c.ends[d].queued(),
                            "fragments": c.ends[d].queued_fragments(),
                            "sent": c.ends[d].sent_messages,
                            "dropped": c.ends[d].dropped,
                            "budget_used": c.ends[d].used(),
                            "submitted": s.submitted,
                            "duplicates": s.duplicates,
                            "too_big": s.too_big,
                            "kept_off": off,
                            "by_type": s.by_type.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
                            "kept_off_by": s.kept_off.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
                            "delivered": s.delivered,
                            "delay_avg_s": if s.delivered > 0 { s.delay_sum_ms as f64 / s.delivered as f64 / 1000.0 } else { 0.0 },
                            "delay_max_s": s.delay_max_ms as f64 / 1000.0,
                        })
                    })
                    .collect();
                json!({
                    "link": c.link, "a": l.a, "b": l.b, "label": l.label, "modem": c.spec.modem,
                    "up": self.link_ok(c.link),
                    "open": c.open(t_s), "change_in_s": c.change_in(t_s),
                    "period_s": c.spec.period_s, "length_s": c.spec.length_s, "offset_s": c.spec.offset_s,
                    "max_up": c.spec.max_up, "max_down": c.spec.max_down, "latency_s": c.spec.latency_s,
                    "loss_percent": c.spec.loss_percent, "budget": c.spec.budget, "budget_window_s": c.spec.budget_window_s,
                    "lost": c.sky.lost(),
                    "up_dir": dirs[0], "down_dir": dirs[1],
                })
            })
            .collect();
        json!({"t": self.now, "links": links})
    }
}
