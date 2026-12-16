//! maarse-sim: simulator for Må:rse networks.
//!
//! Places repeaters and clients in an area, simulates LoRa radio with
//! range, collisions, half-duplex, listen-before-talk and duty cycle,
//! and runs `maarse_core::Router` unchanged in every node.
//!
//! For comparison it can also run "flood" mode, where all nodes
//! (clients too) repeat everything with a hop limit, like Meshtastic.
//!
//! Example:
//!   cargo run --release -p maarse-sim -- --nodes 120 --repeaters 30 --messages 60
//!   cargo run --release -p maarse-sim -- --mode flood --hop-limit 7
#![forbid(unsafe_code)]

mod trace;

use rand::rngs::SmallRng;
use rand::{Rng, SeedableRng};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use maarse_core::dedup::packet_id;
use maarse_core::duty::DutyCycle;
use maarse_core::packet::{Header, Packet, encode};
use maarse_core::router::{Buf, ack_token};
use maarse_core::{Action, Address, PacketType, Role, Router};

type Node = Router<256, 1024>;

// ---------- configuration ----------

#[derive(Clone, Debug)]
struct Config {
    nodes: usize,
    repeaters: usize,
    area_km: f64,
    messages: usize,
    channel_messages: usize,
    /// Extra bytes in every channel message (what a sender signature would add).
    channel_extra: usize,
    /// Group study: "plain" (flooded channel), "room" (post to a room that floods it once) or "each"
    /// (post to a room that sends it to every member by itself). Empty: no group.
    group: String,
    /// Group history study (with `--group plain`): "none", "hello" (a post
    /// office's hello carries a fingerprint; a member that misses something
    /// asks it), "ask" (a member asks when it comes back on, and every
    /// `ask_hours`) or "both".
    history: String,
    offices: usize,
    /// Share of the time a member's radio is on, percent.
    member_up: f64,
    hello_min: u64,
    ask_hours: f64,
    /// Least time between two requests of a member, minutes.
    gap_min: u64,
    members: usize,
    posts: usize,
    /// The room adds a 64 byte signature to every this many posts (0: never).
    sign_every: usize,
    /// Long road study: "e2e" (the sender resends the whole way) or "hold" (every anchor keeps the
    /// message and passes it to the next one). Empty: off. Use with --highway --car-kmh 0.
    custody: String,
    /// Share of the time each repeater is on, percent.
    up: f64,
    retry_min: u64,
    give_up_min: u64,
    /// Minutes after posting at which the whole way is tried again, instead of every `retry_min`.
    schedule: Vec<u64>,
    seed: u64,
    sf: u8,
    /// Flood slot sized from the SF (`qos::slot_ms`) instead of the fixed
    /// 200 ms. Worse at SF11/SF12 unless `--timeouts scaled` is also given.
    sf_slot: bool,
    /// Scale the ack, path retry and hop timeouts with the slot
    /// (`Router::set_slot`).
    scale_timeouts: bool,
    /// Path request quota and longer flood delays under high channel load.
    load_control: bool,
    /// Turn off local repair (behaviour before it).
    no_repair: bool,
    /// Repeaters that go silent at `kill_at_s` (failure injection).
    kill: usize,
    kill_at_s: u64,
    duty_permille: u32,
    mode: Mode,
    hop_limit: u8,
    tx_dbm: f64,
    repeater_gain_db: f64,
    duration_s: u64,
    /// Motorway: repeaters on a line, a car drives past.
    highway: bool,
    road_km: f64,
    car_kmh: f64,
    /// The repeaters' positions along the road (km); empty = evenly spread.
    repeater_km: Vec<f64>,
    /// The base stands at the start of the road (the car drives away from it).
    base_start: bool,
    /// Every Nth repeater gets the anchor role (0 = none).
    anchor_every: usize,
    /// Forest: all non-repeaters walk around, and the forest attenuates extra.
    forest: bool,
    /// Extra attenuation in forest (dB per km).
    forest_db_km: f64,
    walk_kmh: f64,
    /// Role for all participants (non-repeaters) in forest mode.
    group_role: Role,
    relay_hops: Option<u8>,
    /// Forest with a hill: repeater 12 km away, base by the repeater and one man
    /// on a hill in the middle of the forest (`None` = he walks around like the others).
    hill: bool,
    hill_role: Option<Role>,
    /// Extra antenna gain for the man on the hill (height, line of sight).
    hill_gain_db: f64,
    /// Flood suppression for relays: 0 = normal, 1 = bridge (relays that hear a
    /// repeater directly do not stay quiet), 2 = no suppression for relays.
    suppress: u8,
    /// Carry (store-carry-forward) in the router: copies per message that
    /// could not be delivered; 0 = off (see `Router` "Carry").
    carry_copies: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Maarse,
    Flood,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            nodes: 120,
            repeaters: 30,
            area_km: 30.0,
            messages: 60,
            channel_messages: 10,
            channel_extra: 0,
            group: String::new(),
            history: "none".into(),
            offices: 2,
            member_up: 100.0,
            hello_min: 10,
            ask_hours: 6.0,
            gap_min: 60,
            members: 10,
            posts: 30,
            sign_every: 0,
            custody: String::new(),
            up: 100.0,
            retry_min: 10,
            give_up_min: 720,
            schedule: Vec::new(),
            seed: 1,
            sf: 9,
            sf_slot: false,
            scale_timeouts: false,
            load_control: false,
            no_repair: false,
            kill: 0,
            kill_at_s: 300,
            duty_permille: 100,
            mode: Mode::Maarse,
            hop_limit: 7,
            tx_dbm: 20.0,
            repeater_gain_db: 6.0,
            duration_s: 900,
            highway: false,
            road_km: 100.0,
            car_kmh: 110.0,
            repeater_km: Vec::new(),
            base_start: false,
            anchor_every: 0,
            forest: false,
            forest_db_km: 10.0,
            walk_kmh: 5.0,
            group_role: Role::Relay,
            relay_hops: None,
            hill: false,
            hill_role: Some(Role::Relay),
            hill_gain_db: 10.0,
            suppress: 0,
            carry_copies: 0,
        }
    }
}

fn parse_args() -> Config {
    let mut c = Config::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let v = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--nodes" => c.nodes = v.parse().expect("--nodes"),
            "--repeaters" => c.repeaters = v.parse().expect("--repeaters"),
            "--area-km" => c.area_km = v.parse().expect("--area-km"),
            "--messages" => c.messages = v.parse().expect("--messages"),
            "--channel-messages" => c.channel_messages = v.parse().expect("--channel-messages"),
            "--group" => c.group = v.to_string(),
            "--history" => c.history = v.to_string(),
            "--offices" => c.offices = v.parse().expect("--offices"),
            "--member-up" => c.member_up = v.parse().expect("--member-up (percent)"),
            "--hello-min" => c.hello_min = v.parse().expect("--hello-min"),
            "--ask-hours" => c.ask_hours = v.parse().expect("--ask-hours"),
            "--gap-min" => c.gap_min = v.parse().expect("--gap-min"),
            "--custody" => c.custody = v.to_string(),
            "--up" => c.up = v.parse().expect("--up (percent)"),
            "--schedule" => c.schedule = v.split(',').map(|x| x.parse().expect("--schedule (minutes)")).collect(),
            "--retry-min" => c.retry_min = v.parse().expect("--retry-min"),
            "--give-up-min" => c.give_up_min = v.parse().expect("--give-up-min"),
            "--members" => c.members = v.parse().expect("--members"),
            "--posts" => c.posts = v.parse().expect("--posts"),
            "--sign-every" => c.sign_every = v.parse().expect("--sign-every"),
            "--channel-extra" => c.channel_extra = v.parse().expect("--channel-extra (bytes)"),
            "--seed" => c.seed = v.parse().expect("--seed"),
            "--sf" => c.sf = v.parse().expect("--sf"),
            "--slot" => c.sf_slot = v == "sf",
            "--timeouts" => c.scale_timeouts = v == "scaled",
            "--load-control" => c.load_control = v == "on",
            "--repair" => c.no_repair = v == "off",
            "--kill" => c.kill = v.parse().expect("--kill (repeaters)"),
            "--kill-at" => c.kill_at_s = v.parse().expect("--kill-at (seconds)"),
            "--duty" => c.duty_permille = v.parse().expect("--duty (promille)"),
            "--hop-limit" => c.hop_limit = v.parse().expect("--hop-limit"),
            "--duration" => c.duration_s = v.parse().expect("--duration"),
            "--road-km" => c.road_km = v.parse().expect("--road-km"),
            "--car-kmh" => c.car_kmh = v.parse().expect("--car-kmh"),
            "--carry" => c.carry_copies = v.parse().expect("--carry (copies)"),
            "--suppress" => {
                c.suppress = match v.as_str() {
                    "normal" => 0,
                    "legacy" => 9,
                    "bridge" => 1,
                    "none" => 2,
                    "bridge-relay" => 3,
                    "bridge-weak" => 4,
                    "bridge-weak-relay" => 5,
                    "bridge-relay-late" => 6,
                    "bridge-edge" => 7,
                    "bridge-edge-relay" => 8,
                    _ => panic!("--suppress normal|bridge|none"),
                }
            }
            "--hill-gain" => c.hill_gain_db = v.parse().expect("--hill-gain"),
            "--hill-role" => {
                c.hill_role = match v.as_str() {
                    "client" => Some(Role::Client),
                    "relay" => Some(Role::Relay),
                    "repeater" => Some(Role::Repeater),
                    "none" => None,
                    _ => panic!("--hill-role client|relay|repeater|none"),
                }
            }
            "--forest-db-km" => c.forest_db_km = v.parse().expect("--forest-db-km"),
            "--walk-kmh" => c.walk_kmh = v.parse().expect("--walk-kmh"),
            "--relay-hops" => c.relay_hops = Some(v.parse().expect("--relay-hops")),
            "--role" => {
                c.group_role = match v.as_str() {
                    "client" => Role::Client,
                    "relay" => Role::Relay,
                    "repeater" => Role::Repeater,
                    _ => panic!("--role client|relay|repeater"),
                }
            }
            "--anchor-every" => c.anchor_every = v.parse().expect("--anchor-every"),
            "--repeater-gain" => c.repeater_gain_db = v.parse().expect("--repeater-gain (dB)"),
            "--repeater-km" => {
                c.repeater_km = v.split(',').map(|x| x.trim().parse().expect("--repeater-km")).collect();
                c.repeaters = c.repeater_km.len();
                c.highway = true;
            }
            "--trace-json" => trace::open(&v),
            "--hill" => {
                c.hill = true;
                c.forest = true;
                c.repeaters = 1;
                i += 1;
                continue;
            }
            "--forest" => {
                c.forest = true;
                c.repeaters = c.hill as usize;
                i += 1;
                continue;
            }
            "--base-start" => {
                c.base_start = true;
                i += 1;
                continue;
            }
            "--highway" => {
                c.highway = true;
                i += 1;
                continue;
            }
            "--mode" => {
                c.mode = match v.as_str() {
                    "maarse" => Mode::Maarse,
                    "flood" => Mode::Flood,
                    _ => panic!("--mode maarse|flood"),
                }
            }
            "--help" | "-h" => {
                println!(
                    "maarse-sim [--nodes N] [--repeaters R] [--area-km A] [--messages M]\n\
                     \x20        [--channel-messages K] [--channel-extra bytes] [--seed S] [--sf 7-12] [--duty permille]\n\
                     \x20        [--mode maarse|flood] [--hop-limit H] [--duration seconds]\n\
                     \x20        [--highway [--road-km 100] [--car-kmh 110] [--base-start]]\n\
                     \x20        [--repeater-km 0,30,...] [--repeater-gain dB] [--anchor-every N]\n\
                     \x20        [--forest [--forest-db-km 10] [--walk-kmh 5] [--role client|relay|repeater] [--relay-hops H]]\n\
                     \x20        [--hill [--hill-role relay|client|repeater|none] [--hill-gain 10]]\n\
                     \x20        [--carry copies] [--suppress normal|legacy|bridge|bridge-relay|bridge-weak|bridge-weak-relay|none]   (flood suppression for relays in the forest)\n\
                     \x20        [--slot sf [--timeouts scaled]] [--load-control on]\n\
                     \x20        [--trace-json file|-]   (event trace for maarse-lab)"
                );
                std::process::exit(0);
            }
            other => panic!("unknown argument: {other}"),
        }
        i += 2;
    }
    assert!(c.repeaters <= c.nodes, "more repeaters than nodes");
    c
}

// ---------- radio ----------

// The radio model lives in the library (`maarse_sim::radio`) so the Denmark
// simulator (maarse-sim-wasm) uses exactly the same numbers.
use maarse_sim::radio::Radio;

// ---------- simulator ----------

struct SimNode {
    router: Node,
    flood_seen: HashSet<u64>,
    pos: (f64, f64),
    repeater: bool,
    duty: DutyCycle,
    airtime_us: u64,
    /// Switched off by failure injection: neither sends nor receives.
    dead: bool,
}

struct Tx {
    sender: usize,
    start: u64,
    end: u64,
    packet: Buf,
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
enum Event {
    /// Try to send (CAD + duty cycle). `tries` counts backoffs.
    TryTx {
        node: usize,
        packet: Buf,
        tries: u8,
        id: u64,
    },
    Tick {
        node: usize,
    },
    TxEnd {
        tx: usize,
    },
    SendDirect {
        msg: usize,
    },
    SendChannel {
        from: usize,
        n: usize,
    },
    CheckAck {
        msg: usize,
        attempt: u8,
    },
    /// Move the car (motorway).
    Move,
    /// A repeater loses or gets back its power.
    Toggle {
        node: usize,
    },
    /// A holder (the sender or an anchor) tries to pass a message on.
    CustodyTry {
        post: usize,
        holder: usize,
        n: u32,
    },
    GroupFlood {
        from: usize,
        post: usize,
    },
    /// A member's radio goes off or comes on.
    MemberToggle {
        node: usize,
    },
    OfficeHello {
        office: usize,
    },
    /// A member asks for what it misses (after a random wait).
    Ask {
        member: usize,
        /// Only if something of this is still missing (empty: always).
        missing: Vec<usize>,
    },
    Answer {
        office: usize,
        post: usize,
    },
}

struct Msg {
    from: usize,
    to: usize,
    payload: Vec<u8>,
    id: u64,
    sent_ms: u64,
    delivered_ms: Option<u64>,
    acked: bool,
    /// Group study: the post this belongs to, and whether it goes to the room.
    group: Option<(usize, bool)>,
}

#[derive(Default)]
struct Stats {
    tx_count: u64,
    collisions: u64,
    duty_drops: u64,
    channel_busy_drops: u64,
    routes_learned: u64,
    channel_sent: u64,
    channel_deliveries: u64,
    suppressed: u64,
    hop_retries: u64,
    by_type: std::collections::BTreeMap<String, u64>,
}

/// The group history study.
#[derive(Default)]
struct History {
    /// Per post office: the posts it has, in the order it got them, and when
    /// it last sent each again.
    offices: HashMap<usize, (Vec<usize>, HashMap<usize, u64>)>,
    last_ask: HashMap<usize, u64>,
    /// Posts that were never written (their author was off to the end).
    unsent: HashSet<usize>,
    nonce: u64,
    /// When a post office last heard another send a post again.
    heard: HashMap<(usize, usize), u64>,
    hellos: u64,
    asks: u64,
    answers: u64,
    air_hello_us: u64,
    air_ask_us: u64,
    air_answer_us: u64,
}

struct Sim {
    cfg: Config,
    radio: Radio,
    rng: SmallRng,
    nodes: Vec<SimNode>,
    gain: Vec<Vec<f64>>,
    txs: Vec<Tx>,
    queue: BinaryHeap<Reverse<(u64, u64, usize)>>,
    events: HashMap<usize, Event>,
    seq: u64,
    now: u64,
    msgs: Vec<Msg>,
    stats: Stats,
    public_channel: Address,
    group: Vec<usize>,
    room: usize,
    /// Per post: who wrote it and when; and when each member got it.
    post_from: Vec<(usize, u64)>,
    hist: History,
    got: HashMap<(usize, usize), u64>,
    held: HashSet<(usize, usize)>,
    /// Attempts per (post, holder), to see whether one was acknowledged.
    tries: HashMap<(usize, usize), Vec<usize>>,
    done: HashMap<usize, u64>,
    /// Forest: each participant's next target.
    waypoints: Vec<(f64, f64)>,
    /// Bridges in `--suppress bridge-relay`: ignore duplicates from relays.
    bridges: Vec<bool>,
    cancelled: HashSet<(usize, u64)>,
    /// Reply ID -> (highest hop reached, path length, number of transmissions)
    resp_track: HashMap<u64, (u8, u8, u32)>,
    flood_pending: HashSet<(usize, u64)>,
    next_tick: Vec<u64>,
    /// Diagnostics of source-routed hops (see `trace_hop`).
    hop_trace: std::collections::BTreeMap<String, u32>,
}

impl Sim {
    fn new(cfg: Config) -> Self {
        let mut rng = SmallRng::seed_from_u64(cfg.seed);
        let mut radio = Radio::new(cfg.sf, cfg.tx_dbm);
        let _ = &mut radio; // the forest's attenuation is computed in Sim::link_rx
        let side = cfg.area_km * 1000.0;
        let public_channel = Address([0xc0; 16]);
        let mut nodes = Vec::new();
        for i in 0..cfg.nodes {
            let repeater = i < cfg.repeaters;
            let mut addr = [0u8; 16];
            rng.fill(&mut addr[..]);
            let role = if repeater && cfg.anchor_every > 0 && i % cfg.anchor_every == cfg.anchor_every - 1 {
                Role::Anchor
            } else if repeater {
                Role::Repeater
            } else if cfg.forest {
                cfg.group_role
            } else {
                Role::Client
            };
            let mut router = Node::new(Address(addr), role);
            let _ = router.subscribe(public_channel);
            if cfg.highway && i == cfg.nodes - 1 {
                router.mobile = true; // the car
            }
            router.carry_copies = cfg.carry_copies;
            router.local_repair = !cfg.no_repair;
            if cfg.sf_slot {
                router.set_slot(maarse_core::qos::slot_ms(&radio.lora), cfg.scale_timeouts);
            }
            router.load_control = cfg.load_control;
            if cfg.forest && !repeater {
                router.mobile = true;
                if let Some(h) = cfg.relay_hops {
                    router.relay_hops = h;
                }
            }
            nodes.push(SimNode {
                router,
                flood_seen: HashSet::new(),
                pos: if cfg.highway {
                    let road = cfg.road_km * 1000.0;
                    if repeater {
                        // Evenly spread along the road, a little off the carriageway.
                        match cfg.repeater_km.get(i) {
                            Some(km) => (km * 1000.0, 300.0),
                            None => (i as f64 * road / (cfg.repeaters.max(2) - 1) as f64, 300.0),
                        }
                    } else if i == cfg.nodes - 1 {
                        (0.0, 0.0) // the car starts at the beginning of the road
                    } else if i == cfg.repeaters {
                        // fixed node at the end of the road (or the start with --base-start)
                        (if cfg.base_start { 0.0 } else { road }, 1500.0)
                    } else {
                        (rng.gen_range(0.0..road), rng.gen_range(-3000.0..3000.0))
                    }
                } else {
                    (rng.gen_range(0.0..side), rng.gen_range(0.0..side))
                },
                repeater,
                duty: DutyCycle::new(cfg.duty_permille, 0),
                airtime_us: 0,
                dead: false,
            });
        }
        // Link budget between all pairs (repeaters stand high and have better antennas).
        let n = nodes.len();
        let mut gain = vec![vec![f64::NEG_INFINITY; n]; n];
        for a in 0..n {
            for b in 0..n {
                if a == b {
                    continue;
                }
                let (pa, pb) = (nodes[a].pos, nodes[b].pos);
                let d = ((pa.0 - pb.0).powi(2) + (pa.1 - pb.1).powi(2)).sqrt();
                let g = cfg.repeater_gain_db
                    * (nodes[a].repeater as u8 + nodes[b].repeater as u8) as f64;
                gain[a][b] = radio.rx_dbm(d, g);
            }
        }
        Sim {
            cfg,
            radio,
            rng,
            nodes,
            gain,
            txs: Vec::new(),
            queue: BinaryHeap::new(),
            events: HashMap::new(),
            seq: 0,
            now: 0,
            msgs: Vec::new(),
            stats: Stats::default(),
            public_channel,
            group: Vec::new(),
            room: 0,
            post_from: Vec::new(),
            hist: History::default(),
            got: HashMap::new(),
            held: HashSet::new(),
            tries: HashMap::new(),
            done: HashMap::new(),
            waypoints: Vec::new(),
            bridges: Vec::new(),
            cancelled: HashSet::new(),
            resp_track: HashMap::new(),
            flood_pending: HashSet::new(),
            next_tick: vec![u64::MAX; n],
            hop_trace: Default::default(),
        }
    }

    fn schedule(&mut self, at: u64, ev: Event) {
        let key = self.seq as usize;
        self.seq += 1;
        self.events.insert(key, ev);
        self.queue.push(Reverse((at, self.seq, key)));
    }

    fn audible(&self, from: usize, to: usize) -> bool {
        self.radio.snr(self.gain[from][to]) >= self.radio.snr_min
    }

    fn setup_traffic(&mut self) {
        if self.cfg.highway {
            return self.setup_highway();
        }
        if self.cfg.hill {
            self.setup_hill();
        } else if self.cfg.forest {
            self.recompute_links();
        }
        let clients: Vec<usize> = (self.cfg.repeaters..self.cfg.nodes).collect();
        let hill = self.hill_nodes();
        assert!(clients.len() >= 2, "there must be at least two clients");
        let span = self.cfg.duration_s * 1000 * 2 / 3;
        for m in 0..self.cfg.messages {
            let (from, to) = if let Some((base, h)) = hill {
                // Base <-> a random man in the forest (not the one on the hill).
                let mut w = base;
                while w == base || (w == h && self.cfg.hill_role.is_some()) {
                    w = clients[self.rng.gen_range(0..clients.len())];
                }
                if m % 2 == 0 { (base, w) } else { (w, base) }
            } else {
                let from = clients[self.rng.gen_range(0..clients.len())];
                let mut to = from;
                while to == from {
                    to = clients[self.rng.gen_range(0..clients.len())];
                }
                (from, to)
            };
            let mut payload = format!("message {m} from {from} to {to}: ").into_bytes();
            payload.resize(60, b'.');
            let id = packet_id(PacketType::Data, &self.nodes[to].router.addr, &payload);
            self.msgs.push(Msg {
                from,
                to,
                payload,
                id,
                sent_ms: 0,
                delivered_ms: None,
                acked: false,
                group: None,
            });
            let at = self.rng.gen_range(1000..span.max(1001));
            self.schedule(at, Event::SendDirect { msg: m });
        }
        for n in 0..self.cfg.channel_messages {
            let from = clients[self.rng.gen_range(0..clients.len())];
            let at = self.rng.gen_range(1000..span.max(1001));
            self.schedule(at, Event::SendChannel { from, n });
        }
        if !self.cfg.group.is_empty() {
            self.setup_group(&clients, span);
        }
        if self.cfg.forest {
            self.schedule(5000, Event::Move);
        }
    }

    /// The members, the room (the repeater nearest the middle) and who posts when.
    fn setup_group(&mut self, clients: &[usize], span: u64) {
        let n = self.cfg.repeaters.max(1);
        let cx = self.nodes.iter().map(|s| s.pos.0).sum::<f64>() / self.nodes.len() as f64;
        let cy = self.nodes.iter().map(|s| s.pos.1).sum::<f64>() / self.nodes.len() as f64;
        let off = |i: usize| (self.nodes[i].pos.0 - cx).powi(2) + (self.nodes[i].pos.1 - cy).powi(2);
        self.room = (0..n).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0);
        while self.group.len() < self.cfg.members.min(clients.len()) {
            let c = clients[self.rng.gen_range(0..clients.len())];
            if !self.group.contains(&c) && c != self.room {
                self.group.push(c);
            }
        }
        while self.hist.offices.len() < self.cfg.offices.min(clients.len() - self.group.len()) {
            let c = clients[self.rng.gen_range(0..clients.len())];
            if !self.group.contains(&c) && c != self.room {
                self.hist.offices.entry(c).or_default();
            }
        }
        let offices: Vec<usize> = { let mut v: Vec<usize> = self.hist.offices.keys().copied().collect(); v.sort(); v };
        if matches!(self.cfg.history.as_str(), "hello" | "both") {
            for office in offices {
                let at = self.rng.gen_range(1000..self.cfg.hello_min * 60_000);
                self.schedule(at, Event::OfficeHello { office });
            }
        }
        if self.cfg.member_up < 100.0 {
            for m in self.group.clone() {
                let on = self.rng.gen_range(0.0..100.0) < self.cfg.member_up;
                self.nodes[m].dead = !on;
                let at = self.member_outage(on);
                self.schedule(at, Event::MemberToggle { node: m });
            }
        }
        if matches!(self.cfg.history.as_str(), "ask" | "both") {
            for m in self.group.clone() {
                let at = self.rng.gen_range(1000..(self.cfg.ask_hours * 3_600_000.0) as u64);
                self.schedule(at, Event::Ask { member: m, missing: Vec::new() });
            }
        }
        for k in 0..self.cfg.posts {
            let from = self.group[self.rng.gen_range(0..self.group.len())];
            // The last quarter is left for posts to arrive.
            let at = self.rng.gen_range(1000..(span * 3 / 4).max(1001));
            self.post_from.push((from, at));
            if self.cfg.group == "plain" {
                self.schedule(at, Event::GroupFlood { from, post: k });
            } else {
                let msg = self.add_group_msg(from, self.room, k, true);
                self.schedule(at, Event::SendDirect { msg });
            }
        }
    }

    fn add_group_msg(&mut self, from: usize, to: usize, post: usize, up: bool) -> usize {
        let mut payload = format!("post {post} to {to} up {up}: ").into_bytes();
        payload.resize(56, b'.');
        let id = packet_id(PacketType::Data, &self.nodes[to].router.addr, &payload);
        self.msgs.push(Msg { from, to, payload, id, sent_ms: 0, delivered_ms: None, acked: false, group: Some((post, up)) });
        self.msgs.len() - 1
    }

    /// Time until a member's radio changes: off for 30 minutes on average.
    fn member_outage(&mut self, on: bool) -> u64 {
        let off = 30.0 * 60_000.0;
        let mean = if on { off * self.cfg.member_up / (100.0 - self.cfg.member_up) } else { off };
        (-mean * (1.0 - self.rng.gen_range(0.0..1.0f64)).ln()) as u64 + 1
    }

    /// The newest posts a post office has: what its fingerprint stands for.
    fn newest(&self, office: usize) -> Vec<usize> {
        let posts = &self.hist.offices[&office].0;
        posts[posts.len().saturating_sub(5)..].to_vec()
    }

    fn lacks(&self, member: usize, post: usize) -> bool {
        self.post_from[post].0 != member && !self.got.contains_key(&(post, member))
    }

    /// A history packet: a `MailSync`, so the routers flood it `hops` far
    /// (at most 2) and drop copies. A nonce makes every one new.
    fn history_send(&mut self, from: usize, tag: &str, what: usize, len: usize) {
        if self.nodes[from].dead {
            return;
        }
        self.hist.nonce += 1;
        let mut payload = format!("{tag} {what} {} ", self.hist.nonce).into_bytes();
        payload.resize(len - maarse_core::stamp::STAMP_LEN, b'.');
        let addr = self.nodes[from].router.addr;
        let header = Header::new(PacketType::MailSync, addr);
        // A MailSync carries a stamp, or the routers drop it.
        let mut stamped = maarse_core::router::Buf::from_slice(&payload).expect("fits");
        assert!(maarse_core::stamp::append(PacketType::MailSync, &addr, &mut stamped));
        if let Ok(packet) = encode(&header, &stamped) {
            let id = self.hist.nonce;
            let delay = self.rng.gen_range(0..500);
            self.schedule(self.now + delay, Event::TryTx { node: from, packet, tries: 0, id });
        }
    }

    /// A member heard a post office's fingerprint.
    fn history_hello_heard(&mut self, member: usize, office: usize) {
        if !self.group.contains(&member) {
            return;
        }
        let missing: Vec<usize> = self.newest(office).into_iter().filter(|p| self.lacks(member, *p)).collect();
        let gap = self.cfg.gap_min * 60_000;
        if missing.is_empty() || self.hist.last_ask.get(&member).is_some_and(|t| self.now < t + gap) {
            return;
        }
        self.hist.last_ask.insert(member, self.now);
        let at = self.now + self.rng.gen_range(1000..30_000);
        self.schedule(at, Event::Ask { member, missing });
    }

    /// A member asks, if it may and there is still a reason.
    fn history_ask(&mut self, member: usize, missing: Vec<usize>) {
        let periodic = missing.is_empty();
        if periodic && matches!(self.cfg.history.as_str(), "ask" | "both") {
            let at = self.now + (self.cfg.ask_hours * 3_600_000.0) as u64;
            self.schedule(at, Event::Ask { member, missing: Vec::new() });
        }
        if self.nodes[member].dead || (!periodic && !missing.iter().any(|p| self.lacks(member, *p))) {
            return;
        }
        self.hist.last_ask.insert(member, self.now);
        self.hist.asks += 1;
        // Group (4) and the newest five message IDs (20) on top of a MailSync.
        self.history_send(member, "HA", member, 16 + 24);
    }

    fn history_receive(&mut self, node: usize, payload: &[u8]) {
        let text = String::from_utf8_lossy(payload);
        let mut words = text.split(' ');
        let (Some(tag), Some(Ok(what))) = (words.next(), words.next().map(str::parse::<usize>)) else { return };
        match tag {
            "HP" => {
                if self.group.contains(&node) {
                    self.got.entry((what, node)).or_insert(self.now);
                } else if let Some((posts, _)) = self.hist.offices.get_mut(&node) {
                    if !posts.contains(&what) {
                        posts.push(what);
                    }
                    self.hist.heard.insert((node, what), self.now);
                }
            }
            "HA" if self.hist.offices.contains_key(&node) => {
                // The request says what the member holds.
                let send: Vec<usize> = self.newest(node).into_iter().filter(|p| self.lacks(what, *p)).collect();
                // A random start, so that another post office can be first.
                let mut wait = self.rng.gen_range(1000..30_000);
                for post in send {
                    let sent = &mut self.hist.offices.get_mut(&node).expect("an office").1;
                    if sent.get(&post).is_some_and(|t| self.now < t + 600_000) {
                        continue;
                    }
                    sent.insert(post, self.now);
                    self.schedule(self.now + wait, Event::Answer { office: node, post });
                    wait += 4000;
                }
            }
            _ => {}
        }
    }

    /// The room has a post: pass it on.
    fn room_got(&mut self, post: usize) {
        let from = self.post_from[post].0;
        if self.cfg.group == "room" {
            self.schedule(self.now + 100, Event::GroupFlood { from: self.room, post });
        } else {
            let others: Vec<usize> = self.group.iter().copied().filter(|m| *m != from).collect();
            for (i, m) in others.into_iter().enumerate() {
                let msg = self.add_group_msg(self.room, m, post, false);
                self.schedule(self.now + 100 + i as u64 * 2000, Event::SendDirect { msg });
            }
        }
    }

    /// Index of the base and the man on the hill (only with `--hill`).
    fn hill_nodes(&self) -> Option<(usize, usize)> {
        self.cfg.hill.then(|| (self.cfg.repeaters, self.cfg.nodes - 1))
    }

    /// Is the man on the hill standing still (and not just walking around)?
    fn on_hill(&self, i: usize) -> bool {
        self.cfg.hill_role.is_some() && self.hill_nodes().is_some_and(|(_, h)| h == i)
    }

    /// Does the node walk around in the forest?
    fn walker(&self, i: usize) -> bool {
        if self.nodes[i].repeater || self.on_hill(i) {
            return false;
        }
        self.hill_nodes().is_none_or(|(base, _)| i != base)
    }

    /// Received power from a to b. The forest only attenuates when at least one of them
    /// stands in the forest; from the hill down into the forest it attenuates half as much.
    fn link_rx(&self, a: usize, b: usize) -> f64 {
        let (pa, pb) = (self.nodes[a].pos, self.nodes[b].pos);
        let d = ((pa.0 - pb.0).powi(2) + (pa.1 - pb.1).powi(2)).sqrt();
        let mut g = self.cfg.repeater_gain_db * (self.nodes[a].repeater as u8 + self.nodes[b].repeater as u8) as f64;
        let hill = self.on_hill(a) || self.on_hill(b);
        if hill {
            g += self.cfg.hill_gain_db;
        }
        let forest = match (self.walker(a), self.walker(b)) {
            (true, true) => 1.0,
            (true, false) | (false, true) if hill => 0.5,
            (true, false) | (false, true) => 1.0,
            (false, false) if self.cfg.hill => 0.0,
            (false, false) => 1.0,
        };
        self.radio.rx_dbm(d, g) - self.cfg.forest_db_km / 1000.0 * d * forest
    }

    /// The hill scenario: place repeater, base and the man on the hill.
    fn setup_hill(&mut self) {
        let side = self.cfg.area_km * 1000.0;
        let (base, hill) = self.hill_nodes().unwrap();
        self.nodes[0].pos = (side + 12_000.0, side / 2.0);
        self.nodes[base].pos = (side + 12_300.0, side / 2.0 + 200.0);
        self.nodes[base].router.mobile = false;
        self.nodes[base].router.role = Role::Client;
        if let Some(r) = self.cfg.hill_role {
            self.nodes[hill].pos = (side / 2.0, side / 2.0);
            self.nodes[hill].router.role = r;
            self.nodes[hill].router.mobile = false;
        }
        self.recompute_links();
    }

    fn recompute_links(&mut self) {
        let n = self.nodes.len();
        for a in 0..n {
            for b in a + 1..n {
                let rx = self.link_rx(a, b);
                self.gain[a][b] = rx;
                self.gain[b][a] = rx;
            }
        }
        self.apply_suppress();
    }

    /// Bridge mode (proposal): a relay that hears a repeater directly is
    /// exempt from flood suppression. The simulator uses the link budget as
    /// "heard"; on hardware it would be an announce with a role field.
    fn apply_suppress(&mut self) {
        let n = self.nodes.len();
        // Real behaviour: nodes learn their repeater neighbours from 0-hop
        // announces with the role field. The simulator does not send
        // announces, so it hands each node what such an announce would say.
        if self.cfg.suppress == 0 {
            let now = self.now;
            // What each node would put in its announce right now.
            let reports: Vec<(u16, Role, bool)> = (0..n)
                .map(|j| {
                    let rt = &self.nodes[j].router;
                    (rt.addr.path_id(), rt.role, rt.hears_repeater(now))
                })
                .collect();
            for i in 0..n {
                for j in 0..n {
                    if j == i || !(self.audible(j, i) && self.audible(i, j)) {
                        continue;
                    }
                    let (id, role, hears) = reports[j];
                    let snr = self.radio.snr(self.gain[j][i]).clamp(-30.0, 30.0) as i8;
                    let rt = &mut self.nodes[i].router;
                    rt.neighbors.heard(id, None, snr, 0, now);
                    rt.neighbors.set_role(id, role, Some(hears));
                }
            }
        }
        for i in 0..n {
            if self.nodes[i].router.role != Role::Relay {
                continue;
            }
            let hears_rep = (0..n).any(|r| r != i && self.nodes[r].repeater && self.audible(r, i) && self.audible(i, r));
            // Best SNR to a repeater; "weak" = below the router's limit for
            // weak copies (the edge of coverage).
            let best = (0..n)
                .filter(|&r| r != i && self.nodes[r].repeater && self.audible(r, i) && self.audible(i, r))
                .map(|r| self.radio.snr(self.gain[r][i]))
                .fold(f64::NEG_INFINITY, f64::max);
            // Edge: we hear a repeater, and at least one of our neighbours (not a
            // repeater) hears no repeater. Then we are needed as a bridge.
            let edge = hears_rep
                && (0..n).any(|j| {
                    j != i
                        && !self.nodes[j].repeater
                        && self.audible(j, i)
                        && self.audible(i, j)
                        && !(0..n).any(|r| self.nodes[r].repeater && self.audible(j, r) && self.audible(r, j))
                });
            let limit = std::env::var("BRIDGE_SNR").ok().and_then(|v| v.parse().ok()).unwrap_or(self.nodes[i].router.weak_snr_db as f64);
            let weak = hears_rep && best < limit;
            if self.bridges.len() != n {
                self.bridges = vec![false; n];
            }
            self.bridges[i] = (matches!(self.cfg.suppress, 3 | 6) && hears_rep)
                || (self.cfg.suppress == 5 && weak)
                || (self.cfg.suppress == 8 && edge);
            let late = std::env::var("BRIDGE_LATE_SLOTS").ok().and_then(|v| v.parse().ok()).unwrap_or(8u32);
            self.nodes[i].router.extra_flood_delay_ms =
                if self.cfg.suppress == 6 && hears_rep { late * maarse_core::router::DEFAULT_SLOT_MS } else { 0 };
            let quiet = match self.cfg.suppress {
                1 => hears_rep,
                4 => weak,
                7 => edge,
                2 => true,
                _ => false,
            };
            self.nodes[i].router.suppress_after = if quiet { u8::MAX } else { 1 };
        }
    }

    /// Forest: each participant walks towards a random target and picks a new one on
    /// arrival. Links to and from the participants are recomputed every 5 seconds.
    fn move_walkers(&mut self) {
        let side = self.cfg.area_km * 1000.0;
        let n = self.nodes.len();
        if self.waypoints.is_empty() {
            for _ in 0..n {
                let w = (self.rng.gen_range(0.0..side), self.rng.gen_range(0.0..side));
                self.waypoints.push(w);
            }
        }
        let step = self.cfg.walk_kmh / 3.6 * 5.0;
        for i in 0..n {
            if !self.walker(i) {
                continue;
            }
            let (p, w) = (self.nodes[i].pos, self.waypoints[i]);
            let (dx, dy) = (w.0 - p.0, w.1 - p.1);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= step {
                self.nodes[i].pos = w;
                self.waypoints[i] = (self.rng.gen_range(0.0..side), self.rng.gen_range(0.0..side));
            } else {
                self.nodes[i].pos = (p.0 + dx / d * step, p.1 + dy / d * step);
            }
            trace::moved(self.now, i, self.nodes[i].pos);
        }
        self.recompute_links();
        self.schedule(self.now + 5000, Event::Move);
    }

    /// Motorway: the fixed node at the end of the road and the car write in turn.
    fn setup_highway(&mut self) {
        let car = self.cfg.nodes - 1;
        let base = self.cfg.repeaters;
        assert!(car > base, "the motorway needs at least two clients");
        let span = self.cfg.duration_s * 1000 * 9 / 10;
        let n = self.cfg.messages.max(1) as u64;
        for m in 0..self.cfg.messages {
            let (from, to) = if m % 2 == 0 { (base, car) } else { (car, base) };
            let mut payload = format!("message {m} from {from} to {to}: ").into_bytes();
            payload.resize(60, b'.');
            let id = packet_id(PacketType::Data, &self.nodes[to].router.addr, &payload);
            self.msgs.push(Msg {
                from,
                to,
                payload,
                id,
                sent_ms: 0,
                delivered_ms: None,
                acked: false,
                group: None,
            });
            self.schedule(5000 + m as u64 * span / n, Event::SendDirect { msg: m });
        }
        self.schedule(2000, Event::Move);
        if !self.cfg.custody.is_empty() {
            self.setup_custody();
        }
    }

    fn outage(&mut self, up: bool) -> u64 {
        // Off for 30 minutes on average; on for as long as gives the wanted share.
        let off = 30.0 * 60_000.0;
        let mean = if up { off * self.cfg.up / (100.0 - self.cfg.up) } else { off };
        (-mean * (1.0 - self.rng.gen_range(0.0..1.0f64)).ln()) as u64 + 1
    }

    fn setup_custody(&mut self) {
        if self.cfg.up < 100.0 {
            for r in 0..self.cfg.repeaters {
                let up = self.rng.gen_range(0.0..100.0) < self.cfg.up;
                self.nodes[r].dead = !up;
                let at = self.outage(up);
                self.schedule(at, Event::Toggle { node: r });
            }
        }
        let car = self.cfg.nodes - 1;
        for k in 0..self.cfg.posts {
            // Posted during the first two hours.
            let at = 60_000 + self.rng.gen_range(0..7_200_000u64);
            self.post_from.push((car, at));
            self.held.insert((k, car));
            self.schedule(at, Event::CustodyTry { post: k, holder: car, n: 0 });
        }
    }

    fn custody_try(&mut self, post: usize, holder: usize, n: u32) {
        let base = self.cfg.repeaters;
        let start = self.post_from[post].1;
        let acked = self.tries.get(&(post, holder)).is_some_and(|v| v.iter().any(|&m| self.msgs[m].acked));
        if acked || self.done.contains_key(&post) || self.now > start + self.cfg.give_up_min * 60_000 {
            return;
        }
        if !self.nodes[holder].dead {
            let to = if self.cfg.custody == "e2e" {
                base
            } else {
                // The next anchor along the road; every other try the one after it.
                let next = if holder >= self.cfg.repeaters { 0 } else { holder + 1 };
                let next = next + (n % 2) as usize;
                if next >= self.cfg.repeaters { base } else { next }
            };
            let mut payload = format!("c {post} {holder} {n} ").into_bytes();
            payload.resize(60, b'.');
            let dest = self.nodes[to].router.addr;
            let id = packet_id(PacketType::Data, &dest, &payload);
            self.msgs.push(Msg { from: holder, to, payload, id, sent_ms: 0, delivered_ms: None, acked: false, group: Some((post, true)) });
            let msg = self.msgs.len() - 1;
            self.tries.entry((post, holder)).or_default().push(msg);
            if n > 0 {
                self.nodes[holder].router.forget_route(&dest);
            }
            self.send_direct(msg, 0);
        }
        let next = if self.cfg.schedule.is_empty() {
            Some(self.now + self.cfg.retry_min * 60_000)
        } else {
            self.cfg.schedule.get(n as usize).map(|m| start + m * 60_000)
        };
        if let Some(at) = next {
            self.schedule(at.max(self.now + 1000), Event::CustodyTry { post, holder, n: n + 1 });
        }
    }

    fn move_car(&mut self) {
        let car = self.cfg.nodes - 1;
        let road = self.cfg.road_km * 1000.0;
        let step = self.cfg.car_kmh / 3.6 * 2.0;
        self.nodes[car].pos.0 = (self.nodes[car].pos.0 + step).min(road);
        trace::moved(self.now, car, self.nodes[car].pos);
        for o in 0..self.nodes.len() {
            if o == car {
                continue;
            }
            let (pa, pb) = (self.nodes[car].pos, self.nodes[o].pos);
            let d = ((pa.0 - pb.0).powi(2) + (pa.1 - pb.1).powi(2)).sqrt();
            let g = self.cfg.repeater_gain_db * self.nodes[o].repeater as u8 as f64;
            let rx = self.radio.rx_dbm(d, g);
            self.gain[car][o] = rx;
            self.gain[o][car] = rx;
        }
        if self.cfg.carry_copies > 0 {
            // The simulator sends no announces; give the routers what they
            // would learn from them (neighbours and their roles).
            self.apply_suppress();
        }
        self.schedule(self.now + 2000, Event::Move);
    }

    fn token(&mut self) -> [u8; 16] {
        let mut t = [0u8; 16];
        self.rng.fill(&mut t[..]);
        t
    }

    fn run(&mut self) {
        self.setup_traffic();
        self.trace_setup();
        let end = self.cfg.duration_s * 1000;
        let kill_at = self.cfg.kill_at_s * 1000;
        let mut killed = self.cfg.kill == 0;
        while let Some(Reverse((at, _, key))) = self.queue.pop() {
            if at > end {
                break;
            }
            self.now = at;
            if !killed && at >= kill_at {
                killed = true;
                self.kill_repeaters();
            }
            let Some(ev) = self.events.remove(&key) else {
                continue;
            };
            self.handle(ev);
        }
    }

    fn handle(&mut self, ev: Event) {
        match ev {
            Event::SendDirect { msg } => self.send_direct(msg, 0),
            Event::Move if self.cfg.forest => self.move_walkers(),
            Event::Move => self.move_car(),
            Event::CheckAck { msg, attempt } => {
                let m = &self.msgs[msg];
                // In Må:rse mode the router itself handles retransmission and
                // route repair; the simulator does not interfere.
                if m.acked || attempt >= 2 || self.cfg.mode == Mode::Maarse {
                    return;
                }
                // No acknowledgement: forget the route and try again (the route is repaired).
                let (from, to) = (m.from, m.to);
                let dest = self.nodes[to].router.addr;
                if self.cfg.mode == Mode::Maarse {
                    self.nodes[from].router.forget_route(&dest);
                }
                self.send_direct(msg, attempt + 1);
            }
            Event::Toggle { node } => {
                let up = self.nodes[node].dead;
                self.nodes[node].dead = !up;
                let wait = self.outage(up);
                self.schedule(self.now + wait, Event::Toggle { node });
            }
            Event::CustodyTry { post, holder, n } => self.custody_try(post, holder, n),
            Event::MemberToggle { node } => {
                let on = self.nodes[node].dead;
                self.nodes[node].dead = !on;
                let wait = self.member_outage(on);
                self.schedule(self.now + wait, Event::MemberToggle { node });
                if on && matches!(self.cfg.history.as_str(), "ask" | "both") {
                    // Back on: ask, when the radio has settled.
                    self.schedule(self.now + 30_000, Event::Ask { member: node, missing: vec![usize::MAX] });
                }
            }
            Event::OfficeHello { office } => {
                let iv = self.cfg.hello_min * 60_000;
                let next = self.now + self.rng.gen_range(iv / 2..iv * 3 / 2);
                self.schedule(next, Event::OfficeHello { office });
                if !self.newest(office).is_empty() {
                    self.hist.hellos += 1;
                    // A hello (about 22 bytes) with group (4) and fingerprint (4).
                    self.history_send(office, "HH", office, 30 - 19);
                }
            }
            Event::Ask { member, missing } => {
                if missing.first() == Some(&usize::MAX) {
                    // Came back on: ask whatever we think we miss.
                    if !self.nodes[member].dead {
                        self.hist.last_ask.insert(member, self.now);
                        self.hist.asks += 1;
                        self.history_send(member, "HA", member, 16 + 24);
                    }
                } else {
                    self.history_ask(member, missing);
                }
            }
            // Another post office was first: the member has heard it too.
            Event::Answer { office, post } if self.hist.heard.get(&(office, post)).is_some_and(|t| self.now < t + 60_000) => {}
            Event::Answer { office, post } => {
                self.hist.answers += 1;
                // The stored packet in a new one: a copy of the old would be
                // dropped as a duplicate by every repeater that had it.
                let signed = self.cfg.sign_every > 0 && post % self.cfg.sign_every == 0;
                self.history_send(office, "HP", post, 40 + 8 + if signed { 96 } else { 0 });
            }
            Event::GroupFlood { from, post } if self.nodes[from].dead => {
                // Written when the radio is on again.
                if self.now + 600_000 < self.cfg.duration_s * 1000 * 3 / 4 {
                    self.post_from[post].1 = self.now + 300_000;
                    self.schedule(self.now + 300_000, Event::GroupFlood { from, post });
                } else {
                    self.hist.unsent.insert(post);
                }
            }
            Event::GroupFlood { from, post } => {
                let mut payload = format!("group post {post} ").into_bytes();
                let signed = self.cfg.sign_every > 0 && post % self.cfg.sign_every == 0;
                // A signature (64) and the IDs of the four messages before it that it also covers (4 x 8).
                payload.resize(40 + if signed { 96 } else { 0 }, b'.');
                let ch = self.public_channel;
                if let Ok(actions) = self.nodes[from].router.send_channel(ch, &payload) {
                    self.apply(from, actions.into_iter().collect());
                }
            }
            Event::SendChannel { from, n } => {
                let mut payload = format!("channel message {n} from {from}").into_bytes();
                payload.resize(40 + self.cfg.channel_extra, b'.');
                self.stats.channel_sent += 1;
                let ch = self.public_channel;
                match self.cfg.mode {
                    Mode::Maarse => {
                        if let Ok(actions) = self.nodes[from].router.send_channel(ch, &payload) {
                            self.apply(from, actions.into_iter().collect());
                        }
                    }
                    Mode::Flood => self.flood_originate(from, PacketType::Channel, ch, &payload),
                }
            }
            Event::TryTx {
                node,
                packet,
                tries,
                id,
            } => self.try_tx(node, packet, tries, id),
            Event::Tick { node } => {
                self.next_tick[node] = u64::MAX;
                let actions = self.nodes[node].router.tick(self.now);
                self.stats.hop_retries += actions.len() as u64;
                self.apply(node, actions.into_iter().collect());
            }
            Event::TxEnd { tx } => self.tx_end(tx),
        }
    }

    fn send_direct(&mut self, msg: usize, attempt: u8) {
        let (from, to) = (self.msgs[msg].from, self.msgs[msg].to);
        trace::send(self.now, msg, from, to);
        let payload = self.msgs[msg].payload.clone();
        let dest = self.nodes[to].router.addr;
        if attempt == 0 {
            self.msgs[msg].sent_ms = self.now;
        }
        match self.cfg.mode {
            Mode::Maarse => {
                let token = self.token();
                let actions = if attempt == 0 {
                    match self.nodes[from]
                        .router
                        .send_direct(dest, &payload, token, self.now)
                    {
                        Ok((_, a)) => a.into_iter().collect(),
                        Err(_) => Vec::new(),
                    }
                } else {
                    // The message is still in the queue if the route was never found;
                    // otherwise it is sent anew.
                    let mut a: Vec<Action> = self.nodes[from]
                        .router
                        .retry_path(dest, token, self.now)
                        .into_iter()
                        .collect();
                    let token2 = self.token();
                    if let Ok((_, b)) = self.nodes[from]
                        .router
                        .send_direct(dest, &payload, token2, self.now)
                    {
                        a.extend(b);
                    }
                    a
                };
                self.apply(from, actions);
            }
            Mode::Flood => self.flood_originate(from, PacketType::Data, dest, &payload),
        }
        self.schedule(self.now + 60_000, Event::CheckAck { msg, attempt });
    }

    /// Carries out a router's actions.
    fn apply(&mut self, node: usize, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::Transmit {
                    packet,
                    delay_ms,
                    id,
                } => {
                    let slot = self.nodes[node].router.slot_ms.max(1) as u64;
                    let jitter = self.rng.gen_range(0..slot);
                    self.schedule(
                        self.now + delay_ms as u64 + jitter,
                        Event::TryTx {
                            node,
                            packet,
                            tries: 0,
                            id,
                        },
                    );
                }
                Action::Cancel { id } => {
                    self.cancelled.insert((node, id));
                }
                Action::Deliver {
                    ptype,
                    dest,
                    payload,
                    ..
                } => self.on_deliver(node, ptype, dest, &payload),
                Action::RouteLearned { .. } => self.stats.routes_learned += 1,
                // Only asked for by post offices that check signatures.
                Action::SignedAck { .. } => {}
                Action::ScanAnswer { .. } => {}
                Action::Acked { msg_id } | Action::CarryAcked { msg_id } => {
                    if let Some((i, m)) = self
                        .msgs
                        .iter_mut()
                        .enumerate()
                        .find(|(_, m)| m.id == msg_id && m.from == node)
                    {
                        if !m.acked {
                            trace::ack(self.now, i);
                        }
                        m.acked = true;
                    }
                }
            }
        }
        // Schedule retransmission of hops that were not heard being forwarded.
        if let Some(d) = self.nodes[node].router.next_deadline()
            && d < self.next_tick[node]
        {
            self.next_tick[node] = d;
            self.schedule(d.max(self.now), Event::Tick { node });
        }
    }

    fn on_deliver(&mut self, node: usize, ptype: PacketType, dest: Address, payload: &[u8]) {
        match ptype {
            PacketType::MailSync => self.history_receive(node, payload),
            PacketType::Data => {
                let id = packet_id(PacketType::Data, &dest, payload);
                if let Some((i, m)) = self
                    .msgs
                    .iter_mut()
                    .enumerate()
                    .find(|(_, m)| m.id == id && m.to == node)
                    && m.delivered_ms.is_none()
                {
                    m.delivered_ms = Some(self.now);
                    trace::deliver(self.now, i, node);
                    match m.group {
                        Some((post, true)) if !self.cfg.custody.is_empty() => {
                            if node == self.cfg.repeaters {
                                self.done.entry(post).or_insert(self.now);
                            } else if self.held.insert((post, node)) {
                                self.schedule(self.now + 2000, Event::CustodyTry { post, holder: node, n: 0 });
                            }
                        }
                        Some((post, true)) => self.room_got(post),
                        Some((post, false)) => {
                            self.got.entry((post, node)).or_insert(self.now);
                        }
                        None => {}
                    }
                }
            }
            PacketType::Channel if dest == self.public_channel => {
                self.stats.channel_deliveries += 1;
                if !self.group.is_empty()
                    && let Some(post) = std::str::from_utf8(payload)
                        .ok()
                        .and_then(|s| s.strip_prefix("group post "))
                        .and_then(|s| s.split(' ').next())
                        .and_then(|s| s.parse::<usize>().ok())
                {
                    if self.group.contains(&node) {
                        self.got.entry((post, node)).or_insert(self.now);
                    } else if let Some((posts, _)) = self.hist.offices.get_mut(&node)
                        && !posts.contains(&post)
                    {
                        posts.push(post);
                    }
                }
            }
            _ => {}
        }
    }

    fn channel_busy(&self, node: usize) -> bool {
        self.txs
            .iter()
            .rev()
            .take_while(|t| t.end + 20_000 > self.now)
            .any(|t| {
                t.start <= self.now
                    && self.now < t.end
                    && (t.sender == node || self.audible(t.sender, node))
            })
    }

    /// Failure injection: `--kill` random repeaters go silent.
    fn kill_repeaters(&mut self) {
        let mut reps: Vec<usize> = (0..self.nodes.len()).filter(|&i| self.nodes[i].repeater).collect();
        for _ in 0..self.cfg.kill.min(reps.len()) {
            let i = self.rng.gen_range(0..reps.len());
            let r = reps.swap_remove(i);
            self.nodes[r].dead = true;
        }
    }

    fn try_tx(&mut self, node: usize, packet: Buf, tries: u8, id: u64) {
        if self.nodes[node].dead {
            return;
        }
        if self.cancelled.remove(&(node, id)) {
            self.stats.suppressed += 1;
            return;
        }
        self.flood_pending.remove(&(node, id));
        if self.channel_busy(node) {
            trace::defer(self.now, node, "busy");
            if tries >= 8 {
                self.stats.channel_busy_drops += 1;
                return;
            }
            let backoff = self.rng.gen_range(100..600);
            self.schedule(
                self.now + backoff,
                Event::TryTx {
                    node,
                    packet,
                    tries: tries + 1,
                    id,
                },
            );
            return;
        }
        let airtime = self.radio.lora.airtime_us(packet.len());
        if let Ok(p) = Packet::decode(&packet)
            && p.header.ptype == PacketType::MailSync
        {
            let us = airtime as u64;
            match p.payload.get(..2) {
                // Only the 8 bytes added to a hello cost anything.
                Some(b"HH") => self.hist.air_hello_us += us.saturating_sub(self.radio.lora.airtime_us(packet.len() - 8) as u64),
                Some(b"HA") => self.hist.air_ask_us += us,
                Some(b"HP") => self.hist.air_answer_us += us,
                _ => {}
            }
        }
        if !self.nodes[node].duty.try_consume(self.now, airtime) {
            let wait = self.nodes[node].duty.wait_ms(self.now, airtime);
            trace::defer(self.now, node, "duty");
            if wait > 120_000 || tries >= 8 {
                self.stats.duty_drops += 1;
                return;
            }
            self.schedule(
                self.now + wait,
                Event::TryTx {
                    node,
                    packet,
                    tries: tries + 1,
                    id,
                },
            );
            return;
        }
        self.nodes[node].airtime_us += airtime as u64;
        self.nodes[node].router.note_airtime(self.now, airtime.div_ceil(1000));
        self.stats.tx_count += 1;
        if let Ok(p) = Packet::decode(&packet) {
            *self
                .stats
                .by_type
                .entry(format!("{:?}", p.header.ptype))
                .or_default() += 1;
            if matches!(p.header.ptype, PacketType::PathResponse | PacketType::Ack) {
                let id = packet_id(p.header.ptype, &p.header.dest, p.payload);
                let len = p.header.path.as_ref().map_or(0, |x| x.len()) as u8;
                let e = self.resp_track.entry(id).or_insert((0, len, 0));
                e.0 = e.0.max(p.header.hops);
                e.2 += 1;
            }
            if p.header.ptype == PacketType::PathResponse && p.header.hops == 0 {
                *self.stats.by_type.entry("PathResponse-start".into()).or_default() += 1;
            }
            if p.header.ptype == PacketType::PathResponse
                && p.header.path.as_ref().is_some_and(|x| x.len() == p.header.hops as usize)
            {
                *self.stats.by_type.entry("PathResponse-last-hop".into()).or_default() += 1;
            }
        }
        let end = self.now + (airtime as u64).div_ceil(1000);
        self.txs.push(Tx {
            sender: node,
            start: self.now,
            end,
            packet,
        });
        let id = self.txs.len() - 1;
        if trace::on() {
            let p = Packet::decode(&self.txs[id].packet).map_or("?".into(), |p| format!("{:?}", p.header.ptype));
            trace::tx(self.now, node, id, end, airtime, &p);
        }
        self.schedule(end, Event::TxEnd { tx: id });
    }

    fn tx_end(&mut self, tx: usize) {
        let (sender, start, end) = (self.txs[tx].sender, self.txs[tx].start, self.txs[tx].end);
        let packet = self.txs[tx].packet.clone();
        // Other transmissions that overlap in time.
        let overlapping: Vec<usize> = self
            .txs
            .iter()
            .enumerate()
            .filter(|(i, o)| *i != tx && o.start < end && o.end > start && o.end + 20_000 > start)
            .map(|(_, o)| o.sender)
            .collect();
        if std::env::var("DEBUG_ACK").is_ok() {
            self.trace_hop(tx, &overlapping);
        }
        let mut rx = trace::Rx::default();
        for r in 0..self.nodes.len() {
            if r == sender || self.nodes[r].dead || !self.audible(sender, r) {
                continue;
            }
            self.nodes[r].router.note_airtime(start, ((end - start) as u32).max(1));
            let p = self.gain[sender][r];
            // Half-duplex: the receiver was sending itself. Collision: another transmission
            // is audible and not at least 6 dB weaker (capture effect).
            let lost = overlapping.iter().any(|&o| {
                o == r
                    || (o != sender
                        && self.radio.snr(self.gain[o][r]) >= self.radio.snr_min - 6.0
                        && self.gain[o][r] > p - 6.0)
            });
            if lost && std::env::var("NO_COLL").is_err() {
                self.stats.collisions += 1;
                rx.coll(r);
                continue;
            }
            rx.ok(r);
            let mut snr = self.radio.snr(p).clamp(-30.0, 30.0) as i8;
            // Bridge rule (proposal): a duplicate from a relay does not count in
            // the bridge's flood suppression; a duplicate from a repeater does.
            if self.bridges.get(r).copied().unwrap_or(false)
                && self.nodes[sender].router.role == Role::Relay
                && self.nodes[r].router.seen(&packet)
            {
                snr = -30;
            }
            match self.cfg.mode {
                Mode::Maarse => {
                    if let Some(office) = history_hello(&packet) {
                        self.history_hello_heard(r, office);
                        continue;
                    }
                    let actions = self.nodes[r].router.on_receive(&packet, snr, self.now);
                    self.apply(r, actions.into_iter().collect());
                }
                Mode::Flood => self.flood_receive(r, &packet, snr),
            }
        }
        rx.emit(self.now, tx);
    }

    /// Initial picture for the event trace: positions and audible links.
    fn trace_setup(&self) {
        if !trace::on() {
            return;
        }
        let c = &self.cfg;
        let nodes: Vec<(f64, f64, &str)> = self
            .nodes
            .iter()
            .map(|n| {
                let r = if n.router.mobile { "car" } else if n.repeater { "r" } else { "c" };
                (n.pos.0, n.pos.1, r)
            })
            .collect();
        let mut links = Vec::new();
        for a in 0..self.nodes.len() {
            for b in a + 1..self.nodes.len() {
                if self.audible(a, b) || self.audible(b, a) {
                    links.push((a, b, self.radio.snr(self.gain[a][b])));
                }
            }
        }
        let size = if c.highway {
            (c.road_km * 1000.0, 6000.0)
        } else {
            (c.area_km * 1000.0, c.area_km * 1000.0)
        };
        let mode = if c.mode == Mode::Maarse { "maarse" } else { "flood" };
        trace::setup(mode, c.highway, size, c.duration_s * 1000, &nodes, &links);
    }

    /// Diagnostics (DEBUG_ACK): for a source-routed hop, did the next repeater
    /// on the path hear the packet, and if not, what drowned it? Split by
    /// the link's SNR margin above the sensitivity limit.
    fn trace_hop(&mut self, tx: usize, overlapping: &[usize]) {
        let (sender, start, end) = (self.txs[tx].sender, self.txs[tx].start, self.txs[tx].end);
        let Ok(p) = Packet::decode(&self.txs[tx].packet) else { return };
        let Some(path) = p.header.path.as_ref() else { return };
        let Some(&next) = path.get(p.header.hops as usize) else { return };
        let Some(r) = self.nodes.iter().position(|n| n.router.id == next) else { return };
        let p_rx = self.gain[sender][r];
        let why = if !self.audible(sender, r) {
            "inaudible".to_string()
        } else if overlapping.contains(&r) {
            "half-duplex".into()
        } else if let Some(o) = self.txs.iter().enumerate().find(|(i, o)| {
            *i != tx
                && o.start < end
                && o.end > start
                && o.sender != sender
                && self.radio.snr(self.gain[o.sender][r]) >= self.radio.snr_min - 6.0
                && self.gain[o.sender][r] > p_rx - 6.0
        }) {
            let t = Packet::decode(&o.1.packet).map(|q| format!("{:?}", q.header.ptype));
            format!("collision with {}", t.unwrap_or_default())
        } else {
            "ok".into()
        };
        let margin = ((self.radio.snr(p_rx) - self.radio.snr_min) / 5.0).floor() as i32 * 5;
        let key = format!("{:?}, margin {margin:>2}-{} dB: {why}", p.header.ptype, margin + 5);
        *self.hop_trace.entry(key).or_default() += 1;
    }

    // ---------- flood mode (comparison, Meshtastic-like) ----------

    fn flood_originate(&mut self, from: usize, ptype: PacketType, dest: Address, payload: &[u8]) {
        let header = Header::new(ptype, dest);
        if let Ok(packet) = encode(&header, payload) {
            let id = packet_id(ptype, &dest, payload);
            self.nodes[from].flood_seen.insert(id);
            self.schedule(
                self.now,
                Event::TryTx {
                    node: from,
                    packet,
                    tries: 0,
                    id,
                },
            );
        }
    }

    fn flood_receive(&mut self, r: usize, buf: &[u8], snr: i8) {
        let Ok(pkt) = Packet::decode(buf) else { return };
        let h = &pkt.header;
        let id = packet_id(h.ptype, &h.dest, pkt.payload);
        if !self.nodes[r].flood_seen.insert(id) {
            // Like Meshtastic: if we hear someone else forward it, we drop ours.
            if self.flood_pending.remove(&(r, id)) {
                self.cancelled.insert((r, id));
            }
            return;
        }
        let me = self.nodes[r].router.addr;
        if h.ptype == PacketType::Data && h.dest == me {
            self.on_deliver(r, PacketType::Data, h.dest, pkt.payload);
            // The acknowledgement is flooded back.
            let ack = ack_token(id);
            self.flood_originate(r, PacketType::Ack, ack, &[]);
            return;
        }
        if h.ptype == PacketType::Ack
            && let Some((i, m)) = self
                .msgs
                .iter_mut()
                .enumerate()
                .find(|(_, m)| ack_token(m.id) == h.dest && m.from == r)
        {
            if !m.acked {
                trace::ack(self.now, i);
            }
            m.acked = true;
            return;
        }
        if h.ptype == PacketType::Channel {
            self.on_deliver(r, PacketType::Channel, h.dest, pkt.payload);
        }
        if h.hops + 1 >= self.cfg.hop_limit {
            return;
        }
        let mut header = h.clone();
        header.hops += 1;
        if let Ok(packet) = encode(&header, pkt.payload) {
            let slot = maarse_core::router::DEFAULT_SLOT_MS as u64;
            let bucket = ((snr as i64).clamp(-20, 19) + 20) as u64 / 5;
            let delay = bucket * slot + self.rng.gen_range(0..slot);
            self.flood_pending.insert((r, id));
            self.schedule(
                self.now + delay,
                Event::TryTx {
                    node: r,
                    packet,
                    tries: 0,
                    id,
                },
            );
        }
    }

    // ---------- report ----------

    fn report(&self) {
        let c = &self.cfg;
        let n = self.msgs.len().max(1) as f64;
        let delivered: Vec<&Msg> = self
            .msgs
            .iter()
            .filter(|m| m.delivered_ms.is_some())
            .collect();
        let acked = self.msgs.iter().filter(|m| m.acked).count();
        let mut lat: Vec<u64> = delivered
            .iter()
            .map(|m| m.delivered_ms.unwrap() - m.sent_ms)
            .collect();
        lat.sort_unstable();
        let median = lat.get(lat.len() / 2).copied().unwrap_or(0);
        let p90 = lat.get(lat.len() * 9 / 10).copied().unwrap_or(0);
        let total_air: u64 = self.nodes.iter().map(|x| x.airtime_us).sum();
        let budget_us = c.duty_permille as u64 * c.duration_s * 1000;
        let busiest = self.nodes.iter().map(|x| x.airtime_us).max().unwrap_or(0);
        let neighbours: f64 = (0..self.nodes.len())
            .map(|a| {
                (0..self.nodes.len())
                    .filter(|&b| a != b && self.audible(a, b))
                    .count() as f64
            })
            .sum::<f64>()
            / self.nodes.len() as f64;
        let receivers = (c.nodes - 1) as u64 * self.stats.channel_sent.max(1);

        println!("Må:rse simulator — mode: {:?}", c.mode);
        println!(
            "  {} nodes ({} repeaters) on {:.0}×{:.0} km, SF{}, duty cycle {:.1} %, {} s, seed {}",
            c.nodes,
            c.repeaters,
            c.area_km,
            c.area_km,
            c.sf,
            c.duty_permille as f64 / 10.0,
            c.duration_s,
            c.seed
        );
        println!("  Average number of neighbours per node: {neighbours:.1}");
        println!();
        println!("Direct messages ({}):", self.msgs.len());
        if c.highway {
            let car = c.nodes - 1;
            let to_car = self.msgs.iter().filter(|m| m.to == car);
            let (n1, d1) = to_car.fold((0, 0), |(n, d), m| {
                (n + 1, d + m.delivered_ms.is_some() as usize)
            });
            let from_car = self.msgs.iter().filter(|m| m.from == car);
            let (n2, d2) = from_car.fold((0, 0), |(n, d), m| {
                (n + 1, d + m.delivered_ms.is_some() as usize)
            });
            println!("  To the car: {d1}/{n1} delivered, from the car: {d2}/{n2} delivered");
        }
        println!(
            "  Delivered:      {:>5.1} %",
            delivered.len() as f64 / n * 100.0
        );
        println!("  Acknowledged:   {:>5.1} %", acked as f64 / n * 100.0);
        println!(
            "  Latency:        median {:.1} s, 90 % below {:.1} s",
            median as f64 / 1000.0,
            p90 as f64 / 1000.0
        );
        if c.mode == Mode::Maarse {
            println!("  Routes found:   {}", self.stats.routes_learned);
        }
        if c.carry_copies > 0 {
            println!(
                "  Carried:        {} delivered by carrying, {} handoffs, {} delivered notices ({} copies)",
                self.nodes.iter().map(|n| n.router.stats.carry_delivered).sum::<u32>(),
                self.nodes.iter().map(|n| n.router.stats.carry_handoffs).sum::<u32>(),
                self.nodes.iter().map(|n| n.router.stats.carry_notices).sum::<u32>(),
                c.carry_copies
            );
        }
        println!();
        println!("Channel messages ({}):", self.stats.channel_sent);
        println!(
            "  Reached on avg  {:>5.1} % of the other nodes",
            self.stats.channel_deliveries as f64 / receivers as f64 * 100.0
        );
        println!();
        if std::env::var("DEBUG_ACK").is_ok() {
            let mut hist: std::collections::BTreeMap<String, u32> = Default::default();
            for (maxh, len, tx) in self.resp_track.values() {
                let k = if maxh == len { "reached the last hop".to_string() } else if *tx > 6 { format!("stopped at {maxh}/{len} after >6 transmissions") } else { format!("stopped at {maxh}/{len} after {tx} transmissions") };
                *hist.entry(k).or_default() += 1;
            }
            for (k, v) in hist.iter().take(12) {
                println!("  [debug] reply {k}: {v}");
            }
            let acked: u32 = self.nodes.iter().map(|n| n.router.stats.acked).sum();
            let rl: u32 = self
                .nodes
                .iter()
                .map(|n| n.router.stats.routes_learned)
                .sum();
            let reach = self.msgs.iter().filter(|m| {
                let mut seen = vec![false; self.nodes.len()];
                let mut st = vec![m.from];
                seen[m.from] = true;
                while let Some(x) = st.pop() {
                    if x == m.to { return true; }
                    if x != m.from && !self.nodes[x].repeater { continue; }
                    for (y, sy) in seen.iter_mut().enumerate() {
                        if !*sy && self.audible(x, y) && self.audible(y, x) {
                            *sy = true;
                            st.push(y);
                        }
                    }
                }
                false
            }).count();
            for (k, v) in &self.hop_trace {
                println!("  [debug] hop {k}: {v}");
            }
            println!("  [debug] reachable messages (graph): {reach}/{}", self.msgs.len());
            let pr: u32 = self.nodes.iter().map(|n| n.router.stats.path_requests).sum();
            let hr: u32 = self.nodes.iter().map(|n| n.router.stats.hop_retries).sum();
            println!("  [debug] path requests started: {pr}, hops retransmitted: {hr}");
            println!("  [debug] Acked actions in total: {acked}, routes learned: {rl}");
            for m in self
                .msgs
                .iter()
                .filter(|m| m.delivered_ms.is_some() && !m.acked)
                .take(5)
            {
                println!(
                    "  [debug] without acknowledgement: {} -> {} sent {} delivered {:?}",
                    m.from, m.to, m.sent_ms, m.delivered_ms
                );
            }
        }
        if std::env::var("DEBUG_CARRY").is_ok() {
            for m in self.msgs.iter().filter(|m| m.delivered_ms.is_none()) {
                println!("  [carry] lost {} -> {} sent {:.0} s", m.from, m.to, m.sent_ms as f64 / 1000.0);
            }
            for (i, n) in self.nodes.iter().enumerate() {
                if n.router.carried_count() > 0 || n.router.stats.carry_handoffs > 0 {
                    println!(
                        "  [carry] node {i}: carries {}, handoffs {}, x {:.0} m",
                        n.router.carried_count(),
                        n.router.stats.carry_handoffs,
                        n.pos.0
                    );
                }
            }
        }
        if !self.group.is_empty() {
            let want = self.post_from.len() * (self.group.len() - 1);
            let mut times: Vec<u64> = self
                .got
                .iter()
                .filter(|((post, node), _)| self.post_from[*post].0 != *node)
                .map(|((post, _), at)| at.saturating_sub(self.post_from[*post].1))
                .collect();
            times.sort_unstable();
            let at = |q: usize| times.get(times.len() * q / 10).map_or(0.0, |v| *v as f64 / 1000.0);
            println!(
                "Group: got {} of {} = {:.1} %, median {:.1} s, 90 % below {:.1} s, airtime {:.1} s",
                times.len(),
                want,
                times.len() as f64 / want.max(1) as f64 * 100.0,
                at(5),
                at(9),
                total_air as f64 / 1e6
            );
        }
        if !self.cfg.custody.is_empty() {
            let mut times: Vec<u64> = self.done.iter().map(|(p, at)| at.saturating_sub(self.post_from[*p].1)).collect();
            times.sort_unstable();
            let within = |ms: u64| times.iter().filter(|&&v| v <= ms).count() as f64 / self.cfg.posts.max(1) as f64 * 100.0;
            println!(
                "Steps: 10m {:.0} 30m {:.0} 1h {:.0} 2h {:.0} 4h {:.0} 8h {:.0} 12h {:.0}",
                within(600_000), within(1_830_000), within(3_630_000), within(7_230_000), within(14_430_000), within(28_830_000), within(43_230_000)
            );
            println!(
                "Custody: within10 {:.1} within60 {:.1} total {:.1} median {:.1} airtime {:.1}",
                within(600_000),
                within(3_600_000),
                within(u64::MAX),
                times.get(times.len() / 2).map_or(0.0, |v| *v as f64 / 60_000.0),
                total_air as f64 / 1e6
            );
        }
        if !self.group.is_empty() {
            let (mut want, mut got, mut late) = (0u32, 0u32, 0u32);
            for (k, (from, at)) in self.post_from.iter().enumerate() {
                if self.hist.unsent.contains(&k) {
                    continue;
                }
                for m in self.group.iter().filter(|m| *m != from) {
                    want += 1;
                    if let Some(t) = self.got.get(&(k, *m)) {
                        got += 1;
                        late += u32::from(t.saturating_sub(*at) > 60_000);
                    }
                }
            }
            // The fingerprint bytes are only counted for what they add.
            let h = &self.hist;
            let hello_full: u64 = h.hellos * self.radio.lora.airtime_us(30) as u64 - h.air_hello_us;
            println!(
                "STUDY history={} got={:.1} late={:.1} airtime_s={:.1} hello_s={:.1} ask_s={:.1} answer_s={:.1} hellos={} asks={} answers={} posts={}",
                c.history,
                got as f64 * 100.0 / want.max(1) as f64,
                late as f64 * 100.0 / want.max(1) as f64,
                (total_air.saturating_sub(hello_full)) as f64 / 1e6,
                h.air_hello_us as f64 / 1e6,
                h.air_ask_us as f64 / 1e6,
                h.air_answer_us as f64 / 1e6,
                h.hellos,
                h.asks,
                h.answers,
                self.post_from.len() - h.unsent.len(),
            );
        }
        println!("Radio:");
        println!("  Transmissions:  {}", self.stats.tx_count);
        println!("  Total airtime:  {:.1} s", total_air as f64 / 1e6);
        println!(
            "  Busiest node:   {:.1} s = {:.0} % of its budget",
            busiest as f64 / 1e6,
            busiest as f64 / budget_us.max(1) as f64 * 100.0
        );
        println!(
            "  Lost to collisions (per receiver): {}",
            self.stats.collisions
        );
        println!(
            "  Dropped due to duty cycle: {}, due to busy channel: {}",
            self.stats.duty_drops, self.stats.channel_busy_drops
        );
        println!(
            "  Forwards cancelled (area covered): {}",
            self.stats.suppressed
        );
        if c.mode == Mode::Maarse {
            println!("  Retransmitted hops: {}", self.stats.hop_retries);
        }
        let types: Vec<String> = self
            .stats
            .by_type
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect();
        println!("  Transmissions per type: {}", types.join(", "));
    }
}

/// The post office of a fingerprint hello (group history study).
fn history_hello(packet: &[u8]) -> Option<usize> {
    let p = Packet::decode(packet).ok()?;
    let text = String::from_utf8_lossy(p.payload);
    let mut words = text.split(' ');
    (p.header.ptype == PacketType::MailSync && words.next() == Some("HH")).then(|| words.next()?.parse().ok())?
}

fn main() {
    let cfg = parse_args();
    let mut sim = Sim::new(cfg);
    sim.run();
    trace::finish();
    sim.report();
}
