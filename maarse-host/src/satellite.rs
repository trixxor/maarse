//! Satellite link (`--satellite <driver>[:args]`): a slow, delayed link that
//! carries only priority traffic and is never backbone.
//!
//! The store-and-forward layer (`maarse_hostrules::satlink::SatLink`: priority
//! order, fragments, message budget) is shared with the simulator. Here it is
//! put on a link of the host: the node's packets go in, completely received
//! packets come out as `In::Packet`. Which packets may use the link at all is
//! decided in the node with `maarse_hostrules::satlink::allowed`.
//!
//! Drivers:
//!
//! * `sim:<key=value,...>`: a mock satellite for tests and demonstrations.
//!   Two hosts talk through a TCP "ground station": one host has
//!   `role=ground,listen=<addr>` (always reachable, like a ground station on
//!   the internet), the other `role=device,connect=<addr>` (reachable only
//!   during a pass). Pass windows come from the clock (unix seconds), so both
//!   hosts agree. Keys: `role`, `listen`, `connect`, `period`, `length`,
//!   `offset`, `latency` (seconds), `loss` (percent), `seed`, `budget`
//!   (`messages/seconds`), `up`, `down` (largest message in bytes).
//! * `trillium`: the slot for the Trillium modem. The modem's interface is not
//!   known, so no vendor protocol is invented here: choosing it gives a clear
//!   error. A real driver implements `SatModem` and is added in [`open`].

use crate::links::{TCP_SNR, note_rx, note_tx, register, unregister};
use crate::{In, next_id};
use maarse_hostrules::satlink::{Budget, PassSchedule, SatCaps, SatError, SatLink, SatModem};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// The link's name. It must not start with `tcp`, `udp ` or `serial-link fast `
/// (those count as backbone, see `extra_links::is_backbone`); the node
/// recognises satellite links by this prefix.
pub const LINK_PREFIX: &str = "satellite ";

/// True for a satellite link's name.
pub fn is_satellite(name: &str) -> bool {
    name.starts_with(LINK_PREFIX)
}

// ---------- the setting ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Reachable only during a pass.
    Device,
    /// Always reachable.
    Ground,
}

#[derive(Clone, Debug)]
pub struct SimSpec {
    pub role: Role,
    pub listen: Option<String>,
    pub connect: Option<String>,
    pub passes: PassSchedule,
    pub latency_s: u64,
    pub loss_percent: u8,
    pub seed: u64,
    pub budget: Budget,
    pub caps: SatCaps,
}

/// Parses `sim:<key=value,...>` (the part after `sim:`).
pub fn parse_sim(args: &str) -> Result<SimSpec, String> {
    let mut s = SimSpec {
        role: Role::Device,
        listen: None,
        connect: None,
        passes: PassSchedule { period_s: 5400, length_s: 600, offset_s: 0 },
        latency_s: 60,
        loss_percent: 0,
        seed: 1,
        budget: Budget { per_window: 20, window_s: 3600 },
        caps: SatCaps { max_up: 340, max_down: 270 },
    };
    for kv in args.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        let (k, v) = kv.split_once('=').ok_or_else(|| format!("--satellite sim: '{kv}' is not key=value"))?;
        let num = |what: &str| v.parse::<u64>().map_err(|_| format!("--satellite sim: {what} must be a number, not '{v}'"));
        match k {
            "role" => {
                s.role = match v {
                    "device" => Role::Device,
                    "ground" => Role::Ground,
                    _ => return Err("--satellite sim: role must be device or ground".into()),
                }
            }
            "listen" => s.listen = Some(v.to_string()),
            "connect" => s.connect = Some(v.to_string()),
            "period" => s.passes.period_s = num("period")?.max(1),
            "length" => s.passes.length_s = num("length")?,
            "offset" => s.passes.offset_s = num("offset")?,
            "latency" => s.latency_s = num("latency")?,
            "loss" => s.loss_percent = num("loss")?.min(100) as u8,
            "seed" => s.seed = num("seed")?,
            "up" => s.caps.max_up = num("up")? as usize,
            "down" => s.caps.max_down = num("down")? as usize,
            "budget" => {
                let (n, w) = v.split_once('/').ok_or("--satellite sim: budget is messages/seconds, e.g. 20/3600")?;
                s.budget = Budget {
                    per_window: n.parse().map_err(|_| "--satellite sim: budget messages must be a number")?,
                    window_s: w.parse::<u64>().map_err(|_| "--satellite sim: budget seconds must be a number")?.max(1),
                };
            }
            _ => return Err(format!("--satellite sim: unknown key '{k}'")),
        }
    }
    if s.listen.is_some() == s.connect.is_some() {
        return Err("--satellite sim needs exactly one of listen=<addr> (ground station) or connect=<addr> (device)".into());
    }
    Ok(s)
}

/// A driver chosen in `--satellite`.
pub enum Driver {
    Sim(SimSpec),
}

/// Checks the setting at start-up, so a mistake is reported at once.
pub fn parse(spec: &str) -> Result<Driver, String> {
    let (name, args) = spec.split_once(':').unwrap_or((spec, ""));
    match name.trim() {
        "sim" => Ok(Driver::Sim(parse_sim(args)?)),
        "trillium" => Err("--satellite trillium: the Trillium driver is not available yet. The modem's interface is not known, so nothing is guessed; \
                           use --satellite sim:... to try the link without hardware"
            .into()),
        other => Err(format!("--satellite: unknown driver '{other}' (available: sim)")),
    }
}

/// Opens the modem of a driver. A vendor driver goes here: it returns
/// something that implements `SatModem`, and a flag that says whether the
/// modem has a connection (shown on the settings page).
pub fn open(driver: Driver) -> (Box<dyn SatModem + Send>, Arc<AtomicBool>) {
    match driver {
        Driver::Sim(spec) => {
            let m = TcpSkyModem::start(spec);
            let flag = m.connected.clone();
            (Box::new(m), flag)
        }
    }
}

// ---------- the mock satellite over TCP ----------

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

struct InFlight {
    due: u64,
    data: Vec<u8>,
}

/// One end of a mock satellite: messages cross a TCP connection to the other
/// host, with the latency, loss and pass windows of the spec.
pub struct TcpSkyModem {
    spec: SimSpec,
    inbox: Arc<Mutex<Vec<InFlight>>>,
    out: Sender<Vec<u8>>,
    connected: Arc<AtomicBool>,
    rng: u64,
}

impl TcpSkyModem {
    pub fn start(spec: SimSpec) -> Self {
        let inbox = Arc::new(Mutex::new(Vec::new()));
        let connected = Arc::new(AtomicBool::new(false));
        let (out, out_rx) = channel();
        {
            let (spec, inbox, connected) = (spec.clone(), inbox.clone(), connected.clone());
            thread::spawn(move || net(spec, inbox, out_rx, connected));
        }
        let rng = spec.seed | 1;
        TcpSkyModem { spec, inbox, out, connected, rng }
    }

    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
}

impl SatModem for TcpSkyModem {
    fn caps(&self) -> SatCaps {
        self.spec.caps
    }

    fn can_send(&self, now: u64) -> bool {
        self.connected() && (self.spec.role == Role::Ground || self.spec.passes.open(now))
    }

    fn send(&mut self, now: u64, data: &[u8]) -> Result<(), SatError> {
        let max = if self.spec.role == Role::Device { self.spec.caps.max_up } else { self.spec.caps.max_down };
        if data.len() > max {
            return Err(SatError::TooBig);
        }
        if !self.can_send(now) {
            return Err(SatError::NoPass);
        }
        // xorshift: the same seed gives the same losses.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        if (self.rng % 100) < self.spec.loss_percent as u64 {
            return Ok(()); // The modem took it; the sky lost it.
        }
        let _ = self.out.send(data.to_vec());
        Ok(())
    }

    fn poll(&mut self, now: u64) -> Vec<Vec<u8>> {
        // To the device only during a pass; to the ground station any time.
        if self.spec.role == Role::Device && !self.spec.passes.open(now) {
            return Vec::new();
        }
        let mut q = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        let (due, wait): (Vec<_>, Vec<_>) = q.drain(..).partition(|m| m.due <= now);
        *q = wait;
        due.into_iter().map(|m| m.data).collect()
    }
}

/// Keeps one TCP connection to the other host (listening or connecting) and
/// moves length-prefixed messages over it.
fn net(spec: SimSpec, inbox: Arc<Mutex<Vec<InFlight>>>, out_rx: Receiver<Vec<u8>>, connected: Arc<AtomicBool>) {
    let listener = spec.listen.as_ref().map(|a| TcpListener::bind(a).map_err(|e| eprintln!("[satellite] could not listen on {a}: {e}")).ok());
    loop {
        let stream = match (&listener, &spec.connect) {
            (Some(Some(l)), _) => l.accept().map(|(s, _)| s).ok(),
            (Some(None), _) => return,
            (None, Some(addr)) => TcpStream::connect(addr).ok(),
            _ => return,
        };
        let Some(stream) = stream else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        let _ = stream.set_nodelay(true);
        // Stale messages from before a reconnect are not delivered.
        while out_rx.try_recv().is_ok() {}
        connected.store(true, Ordering::Relaxed);
        let alive = Arc::new(AtomicBool::new(true));
        if let Ok(mut rd) = stream.try_clone() {
            let (inbox, alive, latency) = (inbox.clone(), alive.clone(), spec.latency_s);
            thread::spawn(move || {
                loop {
                    let mut len = [0u8; 2];
                    if rd.read_exact(&mut len).is_err() {
                        break;
                    }
                    let mut data = vec![0u8; u16::from_be_bytes(len) as usize];
                    if rd.read_exact(&mut data).is_err() {
                        break;
                    }
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).push(InFlight { due: unix_now() + latency, data });
                }
                alive.store(false, Ordering::Relaxed);
            });
        }
        let mut wr = stream;
        while alive.load(Ordering::Relaxed) {
            match out_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(data) => {
                    let mut frame = (data.len() as u16).to_be_bytes().to_vec();
                    frame.extend(data);
                    if wr.write_all(&frame).is_err() {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        connected.store(false, Ordering::Relaxed);
        let _ = wr.shutdown(std::net::Shutdown::Both);
    }
}

// ---------- the link ----------

#[derive(Clone, Debug, Default)]
struct Snapshot {
    driver: String,
    connected: bool,
    pass_open: Option<bool>,
    queued: usize,
    sent: u32,
    received: u32,
    dropped: u32,
}

static STATUS: Mutex<Option<Snapshot>> = Mutex::new(None);

/// The state of the satellite link for the settings page: `null` when it is off.
pub fn status_json() -> String {
    let Some(s) = STATUS.lock().ok().and_then(|g| g.clone()) else { return "null".into() };
    serde_json::json!({
        "driver": s.driver,
        "connected": s.connected,
        "pass_open": s.pass_open,
        "queued": s.queued,
        "sent": s.sent,
        "received": s.received,
        "dropped": s.dropped,
    })
    .to_string()
}

/// Starts the satellite link. The link is registered like any other link and
/// is up for as long as the host runs: packets wait in its outbox for a pass.
pub fn spawn(spec: &str, tx: Sender<In>) -> Result<(), String> {
    let driver = parse(spec)?;
    let (budget, passes, name) = match &driver {
        Driver::Sim(s) => (s.budget, Some((s.role, s.passes)), format!("{LINK_PREFIX}sim")),
    };
    let (modem, up) = open(driver);
    let driver_name = name.trim_start_matches(LINK_PREFIX).to_string();
    thread::spawn(move || {
        let id = next_id();
        let (wtx, wrx) = channel::<Vec<u8>>();
        register(id, &name, "satellite");
        if tx.send(In::LinkUp { id, name, tx: wtx.into() }).is_err() {
            unregister(id);
            return;
        }
        let mut link = SatLink::new(modem, budget);
        link.urgent_channel = Some(maarse_crypto::bulletin::channel());
        loop {
            while let Ok(pkt) = wrx.try_recv() {
                if link.submit(&pkt) {
                    note_tx(id);
                }
            }
            let now = unix_now();
            for data in link.tick(now) {
                note_rx(id, None);
                if tx.send(In::Packet { link: id, data, snr: TCP_SNR, open_channel: None }).is_err() {
                    unregister(id);
                    return;
                }
            }
            if let Ok(mut g) = STATUS.lock() {
                *g = Some(Snapshot {
                    driver: driver_name.clone(),
                    connected: up.load(Ordering::Relaxed),
                    pass_open: passes.map(|(role, p)| role == Role::Ground || p.open(now)),
                    queued: link.queued(),
                    sent: link.sent_messages,
                    received: link.received,
                    dropped: link.dropped,
                });
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_checked_at_start_up() {
        let s = parse_sim("role=ground,listen=127.0.0.1:0,period=10,length=4,latency=1,loss=5,seed=3,budget=4/60,up=100").unwrap();
        assert_eq!((s.role, s.passes.period_s, s.passes.length_s, s.latency_s, s.loss_percent, s.seed), (Role::Ground, 10, 4, 1, 5, 3));
        assert_eq!((s.budget.per_window, s.budget.window_s, s.caps.max_up), (4, 60, 100));
        assert!(parse_sim("period=10").is_err(), "needs listen or connect");
        assert!(parse_sim("listen=a:1,connect=b:2").is_err(), "not both");
        assert!(parse_sim("listen=a:1,bogus=1").is_err());
        assert!(parse_sim("listen=a:1,loss=x").is_err());
        match parse("trillium") {
            Err(e) => assert!(e.contains("not available"), "{e}"),
            Ok(_) => panic!("trillium must not exist yet"),
        }
        assert!(parse("sim:listen=127.0.0.1:0").is_ok());
        assert!(parse("iridium").is_err());
    }

    #[test]
    fn a_satellite_link_is_never_backbone() {
        assert!(is_satellite("satellite sim") && !crate::extra_links::is_backbone("satellite sim"));
    }

    /// Two ends of the mock satellite over loopback: a message waits for the
    /// pass, then arrives after the latency.
    #[test]
    fn mock_sky_over_tcp() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        drop(l);
        let base = |role, listen: Option<String>, connect: Option<String>| SimSpec {
            role,
            listen,
            connect,
            passes: PassSchedule { period_s: 1_000_000, length_s: 1_000_000, offset_s: 0 },
            latency_s: 0,
            loss_percent: 0,
            seed: 1,
            budget: Budget { per_window: 10, window_s: 3600 },
            caps: SatCaps { max_up: 200, max_down: 200 },
        };
        let mut ground = SatLink::new(TcpSkyModem::start(base(Role::Ground, Some(addr.clone()), None)), Budget { per_window: 10, window_s: 3600 });
        let mut device = SatLink::new(TcpSkyModem::start(base(Role::Device, None, Some(addr))), Budget { per_window: 10, window_s: 3600 });
        let started = std::time::Instant::now();
        while !(ground.modem.connected() && device.modem.connected()) {
            assert!(started.elapsed() < Duration::from_secs(10), "no connection");
            thread::sleep(Duration::from_millis(50));
        }
        let pkt: Vec<u8> = (0..120u8).collect();
        assert!(device.submit(&pkt));
        let mut got = Vec::new();
        while got.is_empty() && started.elapsed() < Duration::from_secs(10) {
            device.tick(unix_now());
            got = ground.tick(unix_now());
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(got, vec![pkt]);
    }
}
