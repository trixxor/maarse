//! Sensor node: runs a measuring program (`maarse_core::sensor::program`) in
//! cycles.
//!
//! One cycle: the board runs the program's steps, the node looks at the limits,
//! sends the bytes as they are to its owners as encrypted direct messages,
//! waits for the acknowledgements and then, on battery, sleeps until the next
//! cycle. Reports that are not acknowledged stay in a short queue and go along
//! with the next cycle. Turning bytes into values is the receiver's job.
//!
//! Owners are persons: the node keeps each owner's master public identity and
//! the latest signed device list (`maarse_crypto::person`). A device in a
//! list is an owner's device: it may send commands, and reports go to it.
//! A newer list (sent as a `PERSON::LIST` message) replaces the old one,
//! which is also how a lost phone is removed.

use super::SENSOR;
use super::{FwNode, Settings, emit, log};
use crate::bus;
use core::sync::atomic::Ordering::Relaxed;
use embassy_time::{Duration, Instant};
use heapless::Vec;
use maarse_core::Address;
use maarse_core::companion::{Event, Text};
use maarse_core::content;
use maarse_core::sensor::daily::{DAY_LEN, Day, MAX_DAY};
use maarse_core::sensor::server::{Link, OP_SEALED};
use maarse_crypto::sealed_box;
use maarse_core::sensor::program::{MAX_CAL, MAX_RAW, MAX_REPORT, OP_CALIB, Program, Report, WATCH_LEN, Watch};
use maarse_core::sensor::{self, MAX_RECIPE, RecipeAssembler, Status, op};
use maarse_crypto::PublicIdentity;
use maarse_crypto::person::DeviceList;
use rand_core::{CryptoRng, RngCore};

/// How long the board may take to run the program.
const SAMPLE_WAIT: Duration = Duration::from_secs(14);
/// How long a node stays awake for acknowledgements after it has sent.
const ACK_WAIT: Duration = Duration::from_secs(40);
/// Awake at least this long after a cycle, so replies to a mail sync can arrive.
const MIN_AWAKE: Duration = Duration::from_secs(8);
/// Ask the post offices for mail (new programs wait there) this often.
const MAIL_EVERY: Duration = Duration::from_secs(3600);
/// Only sleep if the next cycle is at least this far away.
const MIN_SLEEP_S: u64 = 20;
/// Reports kept while nobody answers.
const QUEUE: usize = 4;
/// A program with outputs stays awake this long after a cycle starts, so that a
/// command that waits for the node (the host sends it after a report) can arrive.
const OUTPUT_LISTEN: Duration = Duration::from_secs(12);
const CHUNK: usize = 180;
pub(super) const OWNERS_MAX: usize = 4 * (2 + 64 + 1 + 137);
/// The `uid` of the calibration message in `pending`.
const CALIB: u8 = 0;
/// The `uid` of the daily summary in `pending`.
const DAY: u8 = 255;
/// The recipient slot of a server, after the four owners.
const SERVER: usize = 4;
const SERVER_BIT: u8 = 1 << SERVER;
/// Without an acknowledgement from the server this long, the owners get it.
const SERVER_WAIT: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub(super) struct Owner {
    master: PublicIdentity,
    list: Option<DeviceList>,
}

impl Owner {
    fn person(&self) -> Address {
        self.master.address()
    }
    fn has(&self, device: &Address) -> bool {
        self.list.as_ref().is_some_and(|l| l.active().any(|d| d == *device))
    }
}

enum Phase {
    Idle,
    Sampling(Instant),
    /// Sent; waiting for acknowledgements until `until`.
    Sending { since: Instant, until: Instant },
}

/// A report that not every owner has yet.
struct Queued {
    uid: u8,
    t_s: u32,
    /// Owners (bit per slot) that have not acknowledged it.
    to: u8,
    raised: u8,
    changed: u8,
    failed: u16,
    raw: Vec<u8, MAX_RAW>,
}

/// What an output (a relay) is doing. It is off after every start.
#[derive(Clone, Copy, Default)]
struct OutState {
    on: bool,
    /// When it was switched on: the longest time counts from here.
    since: Option<Instant>,
    /// When it goes off by itself (`None`: it stays on until it is switched off).
    until: Option<Instant>,
}

/// When an output goes off. It was switched on at `since`, and `secs` is asked
/// for at `now` (0 = until switched off). The longest time (0 = none) always rules.
fn out_until(now: Instant, since: Instant, secs: u16, max_s: u16) -> Option<Instant> {
    let asked = (secs > 0).then(|| now + Duration::from_secs(secs as u64));
    let longest = (max_s > 0).then(|| since + Duration::from_secs(max_s as u64));
    match (asked, longest) {
        (Some(a), Some(l)) => Some(a.min(l)),
        (a, l) => a.or(l),
    }
}

struct Pending {
    id: u64,
    owner: u8,
    uid: u8,
    /// Sent in an earlier cycle: it is sent again, and a late acknowledgement
    /// still counts.
    late: bool,
}

pub(super) struct Sensor {
    owners: [Option<Owner>; 4],
    program: Vec<u8, MAX_RECIPE>,
    watch: Watch,
    /// Where reports go instead of to the owners.
    server: Option<Link>,
    /// The day that is running, and the summary of the last one until the server has it.
    day: Day,
    day_msg: Vec<u8, MAX_DAY>,
    asm: RecipeAssembler,
    /// `ADD_OWNER` data that is coming in pieces: the bytes, how many pieces there are and which have come (a bit each).
    owner_buf: Vec<u8, { 1 + 64 + 128 }>,
    owner_pieces: (u8, u8),
    last_error: u8,
    phase: Phase,
    next_cycle: Instant,
    cycles: u16,
    seq: u8,
    uid: u8,
    /// Send readings in the next cycle (a new program, a start), not only when
    /// its turn comes.
    tell_now: bool,
    queue: Vec<Queued, QUEUE>,
    cal: Vec<u8, MAX_CAL>,
    /// Owners that have not had the calibration yet.
    cal_to: u8,
    /// The calibration has been handed out since the program arrived.
    cal_done: bool,
    pending: Vec<Pending, 12>,
    force: bool,
    last_mail: Option<Instant>,
    /// The radio and most timers are off until `next_cycle`.
    pub(super) sleeping: bool,
    /// No sleep before this (time to connect over USB after a start).
    grace_until: Instant,
    /// The pin that woke the chip from deep sleep (reported at boot), until it is handled.
    boot_wake: Option<u8>,
    /// The wake pin that fired, until the next cycle has read it: the event may
    /// be over by then (a flap that opened for a second), so the cycle takes
    /// the pin as 1.
    wake_pin: Option<u8>,
    /// The significant part of the state last written to flash.
    saved_sig: Vec<u8, 512>,
    outs: [OutState; sensor::MAX_OUTPUTS],
    /// An output changed or was commanded: the next cycle reports even if no report is due.
    out_report: bool,
}

/// The part of a saved state that decides whether it must be written to flash
/// again: everything but the sequence number, which changes with every report.
/// The count of readings past a limit must survive a deep sleep, or a limit
/// that needs two in a row would never be reached.
fn significant(blob: &[u8]) -> Vec<u8, 512> {
    let mut v: Vec<u8, 512> = Vec::from_slice(blob).unwrap_or_default();
    if let Some(seq) = v.get_mut(3) {
        *seq = 0;
    }
    // Nor the running day: it changes every cycle and would wear the flash out,
    // so a board that loses its memory in deep sleep gets no daily summary.
    if let Some(day) = v.get_mut(7 + WATCH_LEN..7 + WATCH_LEN + DAY_LEN) {
        day.fill(0);
    }
    v
}

/// Which wake-up a time belongs to. Cycles are planned at multiples of the
/// interval, so the turn of a timed report follows from the clock alone and
/// nothing has to be remembered through a deep sleep.
fn slot(now_s: u32, interval_s: u32) -> u32 {
    (now_s + interval_s / 2) / interval_s.max(1)
}

pub(super) fn mono_s() -> u32 {
    bus::MONO_BASE_S.load(Relaxed).wrapping_add(Instant::now().as_secs() as u32)
}

impl Sensor {
    pub(super) fn new() -> Self {
        Sensor {
            owners: [None, None, None, None],
            program: Vec::new(),
            watch: Watch::default(),
            server: None,
            day: Day::default(),
            day_msg: Vec::new(),
            asm: RecipeAssembler::default(),
            owner_buf: Vec::new(),
            owner_pieces: (0, 0),
            last_error: 0,
            phase: Phase::Idle,
            next_cycle: Instant::now() + Duration::from_secs(10),
            cycles: 0,
            seq: 0,
            uid: 0,
            tell_now: true,
            queue: Vec::new(),
            cal: Vec::new(),
            cal_to: 0,
            cal_done: false,
            pending: Vec::new(),
            force: false,
            last_mail: None,
            sleeping: false,
            grace_until: Instant::now() + Duration::from_secs(bus::SENSOR_GRACE_S.load(Relaxed) as u64),
            boot_wake: None,
            wake_pin: None,
            saved_sig: Vec::new(),
            outs: [OutState::default(); sensor::MAX_OUTPUTS],
            out_report: false,
        }
    }

    fn any_output_on(&self) -> bool {
        self.outs.iter().any(|o| o.on)
    }

    fn has_outputs(&self) -> bool {
        self.parsed().is_some_and(|p| !p.outputs().is_empty())
    }

    fn parsed(&self) -> Option<Program<'_>> {
        Program::parse(&self.program).ok()
    }

    /// Seconds from one cycle to the next (0 without a program).
    fn interval_s(&self) -> u16 {
        self.parsed().map_or(0, |p| p.interval_s)
    }

    /// The person that owns `device`, if any.
    pub(super) fn owner_person(&self, device: &Address) -> Option<Address> {
        if !SENSOR {
            return None;
        }
        self.owners.iter().flatten().find(|o| o.has(device)).map(|o| o.person())
    }

    pub(super) fn is_owner_person(&self, person: &Address) -> bool {
        if !SENSOR {
            return false;
        }
        self.owners.iter().flatten().any(|o| o.person() == *person)
    }

    pub(super) fn owner_count(&self) -> u8 {
        if !SENSOR {
            return 0;
        }
        self.owners.iter().flatten().count() as u8
    }

    /// When the sensor next needs the node's attention.
    pub(super) fn deadline(&self) -> Option<Instant> {
        if !SENSOR || self.program.is_empty() {
            return None;
        }
        // A cycle that is asked for waits for the one that is running.
        if self.force && matches!(self.phase, Phase::Idle) {
            return Some(Instant::now());
        }
        let next = match &self.phase {
            Phase::Idle => self.next_cycle,
            Phase::Sampling(t) => *t + SAMPLE_WAIT,
            Phase::Sending { until, .. } => (*until).min(Instant::now() + Duration::from_secs(5)),
        };
        // An output that goes off by itself must not wait for the next cycle.
        Some(self.outs.iter().filter_map(|o| o.until).fold(next, Instant::min))
    }

    fn owners_blob(&self) -> Vec<u8, OWNERS_MAX> {
        let mut v = Vec::new();
        for (slot, o) in self.owners.iter().enumerate() {
            let Some(o) = o else { continue };
            let list = o.list.as_ref().map(|l| l.to_bytes()).unwrap_or_default();
            let _ = v.extend_from_slice(&[1, slot as u8]);
            let _ = v.extend_from_slice(&o.master.to_bytes());
            let _ = v.push(list.len() as u8);
            let _ = v.extend_from_slice(&list);
        }
        v
    }

    fn load_owners(&mut self, mut b: &[u8]) {
        self.owners = [None, None, None, None];
        while b.len() >= 2 + 64 + 1 {
            let slot = b[1] as usize;
            let master = PublicIdentity::from_bytes(&b[2..66]);
            let n = b[66] as usize;
            let Some(list_bytes) = b.get(67..67 + n) else { break };
            if let (Some(master), true) = (master, slot < 4) {
                let list = DeviceList::verify(&master, list_bytes).ok();
                self.owners[slot] = Some(Owner { master, list });
            }
            b = &b[67 + n..];
        }
    }
}

/// The answer to a sensor command on a board without sensor setups.
pub(super) const NO_SENSORS: &str = "This board has no sensor setups";

impl<R: RngCore + CryptoRng, S: Settings> FwNode<R, S> {
    /// Loads the program and the owners from flash, and what a deep sleep kept.
    pub(super) fn sensor_load(&mut self) {
        if !SENSOR {
            return;
        }
        let blob = self.settings.load_owners();
        self.sensor.load_owners(&blob);
        self.sensor.server = Link::from_bytes(&self.settings.load_sensor_server());
        let bytes = self.settings.load_sensor_recipe();
        if bus::SENSOR_PERSIST.load(Relaxed) {
            let state = self.settings.load_sensor_state();
            self.sensor.saved_sig = significant(&state);
            bus::SENSOR_STATE.lock(|s| *s.borrow_mut() = state);
        }
        if Program::parse(&bytes).is_ok() {
            self.sensor.program = bytes;
            self.sensor_restore();
            let w = bus::BOOT_WAKE_PIN.load(Relaxed);
            if w >= 0 {
                self.sensor.boot_wake = Some(w as u8);
            }
        }
    }

    /// Takes the state a deep sleep kept in `bus::SENSOR_STATE`:
    /// `3 | program crc | seq | calibration owed | calibration done | 0 | watch | day | summary length | summary | n | reports`.
    fn sensor_restore(&mut self) {
        let blob: Vec<u8, 512> = bus::SENSOR_STATE.lock(|s| s.borrow().clone());
        // The program must be the one the state belongs to.
        let head = 7 + WATCH_LEN + DAY_LEN;
        if blob.len() < head + 2 || blob[0] != 3 || blob[1..3] != sensor::crc16(&self.sensor.program).to_le_bytes() {
            return;
        }
        let s = &mut self.sensor;
        s.seq = blob[3];
        s.cal_to = blob[4];
        s.cal_done = blob[5] != 0;
        s.tell_now = false;
        s.watch = Watch::from_bytes(&blob[7..7 + WATCH_LEN]).unwrap_or_default();
        s.day = Day::from_bytes(&blob[7 + WATCH_LEN..head]).unwrap_or_default();
        let n = blob[head] as usize;
        let Some(day_msg) = blob.get(head + 1..head + 1 + n) else { return };
        s.day_msg = Vec::from_slice(day_msg).unwrap_or_default();
        let Some(&reports) = blob.get(head + 1 + n) else { return };
        let mut b = &blob[head + 2 + n..];
        for _ in 0..reports {
            if b.len() < 10 || b.len() < 10 + b[9] as usize {
                break;
            }
            let n = b[9] as usize;
            s.uid = if s.uid >= DAY - 1 { 1 } else { s.uid + 1 };
            let _ = s.queue.push(Queued {
                uid: s.uid,
                t_s: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                to: b[4],
                raised: b[5],
                changed: b[6],
                failed: u16::from_le_bytes([b[7], b[8]]),
                raw: Vec::from_slice(&b[10..10 + n]).unwrap_or_default(),
            });
            b = &b[10 + n..];
        }
        // The first cycle after a deep sleep starts soon.
        s.next_cycle = Instant::now() + Duration::from_secs(4);
    }

    /// Keeps the state for a deep sleep (the board copies it to memory that
    /// survives).
    fn sensor_save(&mut self) {
        let mut blob: Vec<u8, 512> = Vec::new();
        {
            let s = &self.sensor;
            let _ = blob.push(3);
            let _ = blob.extend_from_slice(&sensor::crc16(&s.program).to_le_bytes());
            let _ = blob.extend_from_slice(&[s.seq, s.cal_to, s.cal_done as u8, 0]);
            let _ = blob.extend_from_slice(&s.watch.to_bytes());
            let _ = blob.extend_from_slice(&s.day.to_bytes());
            let _ = blob.push(s.day_msg.len() as u8);
            let _ = blob.extend_from_slice(&s.day_msg);
            let _ = blob.push(s.queue.len() as u8);
            for q in &s.queue {
                let _ = blob.extend_from_slice(&q.t_s.to_le_bytes());
                let _ = blob.extend_from_slice(&[q.to, q.raised, q.changed]);
                let _ = blob.extend_from_slice(&q.failed.to_le_bytes());
                let _ = blob.push(q.raw.len() as u8);
                let _ = blob.extend_from_slice(&q.raw);
            }
        }
        if bus::SENSOR_PERSIST.load(Relaxed) {
            let sig = significant(&blob);
            if sig != self.sensor.saved_sig && self.settings.save_sensor_state(&blob) {
                self.sensor.saved_sig = sig;
            }
        }
        bus::SENSOR_STATE.lock(|st| *st.borrow_mut() = blob);
    }

    fn sensor_status(&self) -> Status {
        let s = &self.sensor;
        let mut flags = 0;
        if !s.program.is_empty() {
            flags |= sensor::status::HAS_RECIPE;
        }
        if s.parsed().is_some_and(|p| p.sleeps()) {
            flags |= sensor::status::SLEEPS;
        }
        if crate::power::EXT_POWER.load(Relaxed) == 1 {
            flags |= sensor::status::ON_USB;
        }
        if self.unix_now().is_some() {
            flags |= sensor::status::CLOCK_SET;
        }
        Status {
            error: s.last_error,
            flags,
            recipe_len: s.program.len() as u16,
            recipe_crc: sensor::crc16(&s.program),
            interval_s: s.interval_s(),
            battery_mv: crate::power::BATTERY_MV.load(Relaxed).min(u16::MAX as u32) as u16,
            owners: s.owner_count(),
            cycles: s.cycles,
        }
    }

    /// A sensor command from the connected client (`local`) or from an owner
    /// far away. Returns the answers as (`op::EV_*`, data).
    pub(super) fn sensor_exec(&mut self, local: bool, op: u8, data: &[u8]) -> Vec<(u8, Text), 6> {
        if !SENSOR {
            return Default::default();
        }
        let mut out: Vec<(u8, Text), 6> = Vec::new();
        let status = |me: &Self| (op::EV_STATUS, Text::from_slice(&me.sensor_status().to_bytes()).unwrap_or_default());
        match op {
            op::GET_RECIPE => {
                let total = self.sensor.program.len();
                if total == 0 {
                    let _ = out.push(status(self));
                }
                for (i, piece) in self.sensor.program.chunks(CHUNK).enumerate() {
                    let mut d = Text::new();
                    let _ = d.extend_from_slice(&((i * CHUNK) as u16).to_le_bytes());
                    let _ = d.extend_from_slice(&(total as u16).to_le_bytes());
                    let _ = d.extend_from_slice(piece);
                    let _ = out.push((op::EV_RECIPE, d));
                }
            }
            op::WRITE_RECIPE if data.len() >= 4 => {
                let (offset, total) = (u16::from_le_bytes([data[0], data[1]]), u16::from_le_bytes([data[2], data[3]]));
                // A setup of no length removes the one there is: the node is a sensor no more. The owners stay.
                let done = if total == 0 && offset == 0 { Ok(Some(Default::default())) } else { self.sensor.asm.push(offset, total, &data[4..]) };
                match done {
                    Ok(None) => {}
                    Ok(Some(bytes)) => {
                        self.sensor.last_error = if self.settings.save_sensor_recipe(&bytes) {
                            // A board sets its I2C bus and analogue input up at boot.
                            if sensor::recipe_pin_plan(&self.sensor.program) != sensor::recipe_pin_plan(&bytes) || sensor::recipe_outputs(&self.sensor.program) != sensor::recipe_outputs(&bytes) {
                                bus::RESTART.signal(());
                            }
                            self.sensor.program = bytes;
                            self.sensor.outs = Default::default();
                            self.sensor.watch = Watch::default();
                            self.sensor.day = Day::default();
                            self.sensor.day_msg.clear();
                            self.sensor.queue.clear();
                            self.sensor.pending.clear();
                            self.sensor.cal.clear();
                            self.sensor.cal_to = 0;
                            self.sensor.cal_done = false;
                            self.sensor.tell_now = true;
                            // Run the new program soon, to show it works.
                            self.sensor.next_cycle = Instant::now() + Duration::from_secs(3);
                            log("Sensor setup saved");
                            sensor::error::NONE
                        } else {
                            sensor::error::STORAGE
                        };
                        let _ = out.push(status(self));
                    }
                    Err(code) => {
                        self.sensor.last_error = code;
                        let _ = out.push(status(self));
                    }
                }
            }
            op::SERVER => {
                let link = Link::from_bytes(data);
                if !data.is_empty() && link.is_none() {
                    self.sensor.last_error = sensor::error::INVALID;
                } else if self.settings.save_sensor_server(data) {
                    // Another receiver: nothing that waits fits it.
                    if self.sensor.server != link {
                        self.sensor.day = Day::default();
                        self.sensor.day_msg.clear();
                        self.sensor.queue.clear();
                        self.sensor.pending.clear();
                        self.sensor.cal_to = 0;
                        self.sensor.cal_done = false;
                        self.sensor.tell_now = true;
                    }
                    self.sensor.server = link;
                    self.sensor.last_error = sensor::error::NONE;
                } else {
                    self.sensor.last_error = sensor::error::STORAGE;
                }
                let _ = out.push(status(self));
            }
            op::READ_NOW => {
                self.sensor.force = true;
                // Somebody is looking: send the calibration along again.
                self.sensor.cal_done = false;
                self.sensor.tell_now = true;
                let _ = out.push(status(self));
            }
            op::GET_STATUS => {
                let _ = out.push(status(self));
            }
            op::SET_OUTPUT => {
                self.sensor.last_error = match sensor::parse_set_output(data) {
                    Some((index, on, secs)) if self.sensor_set_output(Instant::now(), index, on, secs) => sensor::error::NONE,
                    _ => sensor::error::INVALID,
                };
                let _ = out.push(status(self));
            }
            op::ADD_OWNER if data.len() >= 65 => {
                let slot = data[0] as usize;
                self.sensor_add_owner(slot, &data[1..]);
                let _ = out.push(self.owners_event());
            }
            op::ADD_OWNER_PIECE if data.len() > 2 => {
                let (index, count, bytes) = (data[0] as usize, data[1], &data[2..]);
                let at = index * maarse_core::sensor::OWNER_PIECE;
                if count == 0 || count > 2 || index >= count as usize || bytes.len() > maarse_core::sensor::OWNER_PIECE || at + bytes.len() > self.sensor.owner_buf.capacity() {
                    self.sensor.last_error = sensor::error::INVALID;
                } else {
                    // A new set of pieces starts over.
                    if self.sensor.owner_pieces.0 != count {
                        self.sensor.owner_buf.clear();
                        self.sensor.owner_pieces = (count, 0);
                    }
                    while self.sensor.owner_buf.len() < at + bytes.len() {
                        let _ = self.sensor.owner_buf.push(0);
                    }
                    self.sensor.owner_buf[at..at + bytes.len()].copy_from_slice(bytes);
                    self.sensor.owner_pieces.1 |= 1 << index;
                    if self.sensor.owner_pieces.1 == (1u8 << count) - 1 {
                        let whole = core::mem::take(&mut self.sensor.owner_buf);
                        self.sensor.owner_pieces = (0, 0);
                        if whole.len() >= 66 {
                            self.sensor_add_owner(whole[0] as usize, &whole[1..]);
                        } else {
                            self.sensor.last_error = sensor::error::INVALID;
                        }
                    }
                }
                let _ = out.push(self.owners_event());
            }
            op::REMOVE_OWNER if !data.is_empty() => {
                if let Some(o) = self.sensor.owners.get_mut(data[0] as usize) {
                    *o = None;
                }
                self.sensor.last_error = self.sensor_save_owners();
                let _ = out.push(self.owners_event());
            }
            op::GET_OWNERS => {
                let _ = out.push(self.owners_event());
            }
            _ => {
                self.sensor.last_error = sensor::error::INVALID;
                let _ = out.push(status(self));
            }
        }
        let _ = local;
        out
    }

    /// Makes the person behind `master (64) | device list (optional)` an owner. A person who is one already keeps
    /// their slot, so that a newer device list replaces the old one; `slot` is used for a new person.
    fn sensor_add_owner(&mut self, slot: usize, data: &[u8]) {
        let master = PublicIdentity::from_bytes(&data[..64]);
        let list = master.as_ref().and_then(|m| DeviceList::verify(m, &data[64..]).ok());
        match master {
            Some(master) if (data.len() == 64 || list.is_some()) => {
                let existing = self.sensor.owners.iter().position(|o| o.as_ref().is_some_and(|o| o.person() == master.address()));
                let slot = existing.unwrap_or(slot);
                if slot < 4 {
                    self.sensor.owners[slot] = Some(Owner { master, list });
                    self.sensor.last_error = self.sensor_save_owners();
                } else {
                    self.sensor.last_error = sensor::error::INVALID;
                }
            }
            _ => self.sensor.last_error = sensor::error::INVALID,
        }
    }

    /// Switches output `index`. `secs` is how long it stays on: `None` the
    /// output's default, 0 until it is switched off; the output's longest time
    /// always rules. A repeated "on" only moves the end of the time. Returns
    /// false if there is no such output.
    fn sensor_set_output(&mut self, now: Instant, index: u8, on: bool, secs: Option<u16>) -> bool {
        let Some(spec) = self.sensor.parsed().and_then(|p| p.outputs().get(index as usize).copied()) else { return false };
        let o = &mut self.sensor.outs[index as usize];
        if on {
            let since = if o.on { o.since.unwrap_or(now) } else { now };
            *o = OutState { on: true, since: Some(since), until: out_until(now, since, secs.unwrap_or(spec.default_s), spec.max_s) };
        } else {
            *o = OutState::default();
        }
        // The state is told at once, also for a command that changed nothing: it is how the sender sees that it arrived.
        self.sensor.out_report = true;
        self.sensor.force = true;
        self.sensor_drive_outputs();
        true
    }

    /// Tells the board how every output is to be driven now.
    fn sensor_drive_outputs(&mut self) {
        #[cfg(feature = "sensor")]
        {
            let Some(p) = self.sensor.parsed() else { return };
            let list: Vec<(u8, bool, bool), { sensor::MAX_OUTPUTS }> =
                p.outputs().iter().map(|o| (o.pin, o.active_low, self.sensor.outs[o.index as usize].on)).collect();
            bus::OUT_DRIVE.signal(list);
        }
    }

    /// Switches off the outputs whose time is up.
    pub(super) fn sensor_outputs_step(&mut self, now: Instant) {
        let mut off = false;
        for o in self.sensor.outs.iter_mut() {
            if o.on && o.until.is_some_and(|u| now >= u) {
                *o = OutState::default();
                off = true;
            }
        }
        if off {
            self.sensor.out_report = true;
            self.sensor.force = true;
            self.sensor_drive_outputs();
            log("Sensor: an output went off");
        }
    }

    fn sensor_save_owners(&mut self) -> u8 {
        let blob = self.sensor.owners_blob();
        if self.settings.save_owners(&blob) { sensor::error::NONE } else { sensor::error::STORAGE }
    }

    fn owners_event(&self) -> (u8, Text) {
        let mut d = Text::new();
        for (slot, o) in self.sensor.owners.iter().enumerate() {
            let Some(o) = o else { continue };
            let _ = d.push(slot as u8);
            let _ = d.extend_from_slice(&o.person().0);
            let (version, n) = o.list.as_ref().map_or((0, 0), |l| (l.version, l.devices.len() as u8));
            let _ = d.extend_from_slice(&version.to_le_bytes());
            let _ = d.push(n);
        }
        (op::EV_OWNERS, d)
    }

    /// A sensor command from the connected client. Returns the command if it
    /// is not one.
    pub(super) fn sensor_command(&mut self, cmd: maarse_core::companion::Command) -> Option<maarse_core::companion::Command> {
        use maarse_core::companion::Command;
        match cmd {
            // Without sensors only our own setup is refused: a setup for
            // another node is still sent on (below).
            Command::Sensor { req, dest, .. } if !SENSOR && (dest.0 == [0u8; 16] || dest == self.addr) => {
                super::err(req, maarse_core::companion::error_code::BAD_FRAME, NO_SENSORS);
                None
            }
            Command::Sensor { dest, op, data, .. } if dest.0 == [0u8; 16] || dest == self.addr => {
                for (ev, d) in self.sensor_exec(true, op, &data) {
                    emit(&Event::Sensor { node: Address([0; 16]), op: ev, data: d });
                }
                None
            }
            // For another node: send it as a control command (like `Remote`).
            Command::Sensor { req, dest, op, data } => {
                let inner = Command::Sensor { req, dest: Address([0; 16]), op, data }.encode();
                let Ok(frame) = Text::from_slice(&inner[2..]) else {
                    super::err(req, maarse_core::companion::error_code::TOO_LARGE, "The command is too long");
                    return None;
                };
                Some(Command::Remote { req, dest, frame })
            }
            other => Some(other),
        }
    }

    /// A signed device list that arrived as a message: if it belongs to an
    /// owner and is newer, it replaces the old one (a lost phone is removed by
    /// sending a list that revokes it).
    pub(super) fn sensor_person_list(&mut self, bytes: &[u8]) {
        if !SENSOR {
            return;
        }
        let mut changed = false;
        for o in self.sensor.owners.iter_mut().flatten() {
            if let Ok(list) = DeviceList::verify(&o.master, bytes)
                && o.list.as_ref().is_none_or(|old| list.version > old.version)
            {
                o.list = Some(list);
                changed = true;
            }
        }
        if changed {
            let code = self.sensor_save_owners();
            log(if code == 0 { "Owner device list updated" } else { "Owner device list could not be saved" });
        }
    }

    /// A wake pin fired (a reed switch, a button): something happened that the
    /// program waits for, so a cycle runs now instead of at the next timer.
    pub(super) fn sensor_pin_wake(&mut self, pin: u8) {
        if !SENSOR || !self.sensor.parsed().is_some_and(|p| p.wake_pins().iter().any(|w| w.0 == pin)) {
            return;
        }
        self.sensor.wake_pin = Some(pin);
        self.sensor.force = true;
        if self.sensor.sleeping {
            self.sensor.sleeping = false;
            bus::RADIO_SLEEP.signal(false);
        }
        log("Sensor: woken by a pin");
    }

    // ------------------------------------------------------------ cycles

    /// Called from the node's timer.
    pub(super) fn sensor_tick(&mut self) {
        if !SENSOR || self.sensor.program.is_empty() {
            return;
        }
        let now = Instant::now();
        self.sensor_outputs_step(now);
        if let Some(pin) = self.sensor.boot_wake.take() {
            self.sensor_pin_wake(pin);
        }
        match self.sensor.phase {
            Phase::Idle => {
                let on_usb = crate::power::EXT_POWER.load(Relaxed) == 1;
                // Plugged in while asleep: wake up and stay awake.
                if self.sensor.sleeping && on_usb {
                    self.sensor.sleeping = false;
                    bus::RADIO_SLEEP.signal(false);
                }
                if now >= self.sensor.next_cycle || self.sensor.force {
                    if self.sensor.sleeping {
                        self.sensor.sleeping = false;
                        bus::RADIO_SLEEP.signal(false);
                    }
                    self.sensor.force = false;
                    #[cfg(feature = "sensor")]
                    {
                        while bus::SENSE_DONE.try_receive().is_ok() {}
                        bus::SENSE_REQ.signal(self.sensor.program.clone());
                    }
                    self.sensor.phase = Phase::Sampling(now);
                }
            }
            Phase::Sampling(since) => {
                if now >= since + SAMPLE_WAIT {
                    log("Sensor: the board did not answer");
                    self.sensor.phase = Phase::Idle;
                    self.sensor.next_cycle = now + Duration::from_secs(self.sensor.interval_s() as u64);
                }
            }
            Phase::Sending { since, until } => {
                if now >= since + SERVER_WAIT {
                    self.sensor_server_fallback();
                }
                self.sensor_send_all();
                let idle = self.sensor.pending.iter().all(|p| p.late) && self.sensor.queue.is_empty() && self.sensor.cal_to == 0 && self.sensor.day_msg.is_empty();
                let awake = if self.sensor.has_outputs() { OUTPUT_LISTEN } else { MIN_AWAKE };
                if (idle && now >= since + awake) || now >= until {
                    self.sensor_finish();
                }
            }
        }
    }

    /// The board has run the program.
    pub(super) fn sensor_samples(&mut self, mut raw: Vec<u8, MAX_RAW>, cal: Vec<u8, MAX_CAL>, failed: u16) {
        if !SENSOR {
            return;
        }
        let Phase::Sampling(_) = self.sensor.phase else { return };
        let now_s = mono_s();
        let program = self.sensor.program.clone();
        let Ok(p) = Program::parse(&program) else { return };
        // The pin that woke the node counts as 1 in this cycle, also if it is back to 0.
        let woken = self.sensor.wake_pin.take();
        if let Some(at) = woken.and_then(|pin| p.pin_byte(pin))
            && let Some(b) = raw.get_mut(at)
        {
            *b = 1;
        }
        let changed = self.sensor.watch.step(&p, now_s, &raw, failed);
        let raised = self.sensor.watch.raised;
        self.sensor.cycles = self.sensor.cycles.wrapping_add(1);
        // A pin that wakes the node in between is not a turn of its own.
        // To a server not more often than it takes them.
        let every = if self.sensor.server.is_some() { Link::every(p.every, p.interval_s) } else { p.every as u32 };
        let turn = woken.is_none() && slot(now_s, self.sensor.interval_s() as u32).is_multiple_of(every.max(1));
        // An output that was switched is always told.
        let due = (every > 0 && (self.sensor.tell_now || turn)) || self.sensor.out_report;
        self.sensor.tell_now = false;
        self.sensor.out_report = false;
        let mut to = if due || changed != 0 { p.report_to } else { 0 };
        if changed != 0 {
            to |= p.alarm_to;
        }
        let to = match &self.sensor.server {
            // The history on a server is the first owner's. Friends added later cannot read it, so they get the readings directly.
            Some(_) if to != 0 => SERVER_BIT | self.sensor_recipients(to) & !1,
            _ => self.sensor_recipients(to),
        };
        if let Some(link) = &self.sensor.server {
            self.sensor.day.add(&link.fields, now_s, &raw);
            if let Some(m) = self.sensor.day.close(link.fields.len(), now_s, sensor::crc16(&program)) {
                self.sensor.day_msg = m;
                self.sensor.pending.retain(|p| p.uid != DAY);
            }
        }
        if changed != 0 {
            log("Sensor: a limit was passed or is back");
        }
        // Calibration goes out once for every new program.
        if !cal.is_empty() && !self.sensor.cal_done {
            self.sensor.cal = cal;
            self.sensor.cal_done = true;
            self.sensor.cal_to = if self.sensor.server.is_some() { SERVER_BIT } else { self.sensor_recipients(p.report_to | p.alarm_to) };
            self.sensor_emit(&self.sensor_calib());
        }
        // Connected clients see every cycle at once.
        let report = Report { seq: self.sensor.seq, crc: sensor::crc16(&program), age_s: 0, raised, changed, failed, raw: &raw };
        self.sensor_emit(&report.encode());
        if to != 0 {
            if self.sensor.queue.is_full() {
                // A change is worth more than a plain reading.
                let at = self.sensor.queue.iter().position(|q| q.changed == 0).unwrap_or(0);
                self.sensor.queue.remove(at);
            }
            self.sensor.uid = if self.sensor.uid >= DAY - 1 { 1 } else { self.sensor.uid + 1 };
            let uid = self.sensor.uid;
            let _ = self.sensor.queue.push(Queued { uid, t_s: now_s, to, raised, changed, failed, raw });
        }
        let now = Instant::now();
        self.sensor.phase = Phase::Sending { since: now, until: now + ACK_WAIT };
        // Ask for mail (a new program may wait in a post office) about once an hour.
        if self.sensor.last_mail.is_none_or(|t| t.elapsed() >= MAIL_EVERY) {
            self.sensor.last_mail = Some(now);
            self.mail_sync();
        }
        self.sensor_send_all();
    }

    fn sensor_emit(&self, msg: &[u8]) {
        emit(&Event::Sensor { node: Address([0; 16]), op: op::EV_MESSAGE, data: Text::from_slice(msg).unwrap_or_default() });
    }

    fn sensor_calib(&self) -> Vec<u8, { 3 + MAX_CAL }> {
        let mut v = Vec::new();
        let _ = v.push(OP_CALIB);
        let _ = v.extend_from_slice(&sensor::crc16(&self.sensor.program).to_le_bytes());
        let _ = v.extend_from_slice(&self.sensor.cal);
        v
    }

    /// The server has not answered: what waits for it goes to the owners
    /// instead. The daily summary waits for the server.
    fn sensor_server_fallback(&mut self) {
        let Some(p) = Program::parse(&self.sensor.program).ok() else { return };
        let owners = self.sensor_recipients(p.report_to | p.alarm_to);
        if owners == 0 || self.sensor.server.is_none() {
            return;
        }
        let waits = self.sensor.cal_to & SERVER_BIT != 0 || self.sensor.queue.iter().any(|q| q.to & SERVER_BIT != 0);
        if !waits {
            return;
        }
        log("Sensor: the server does not answer, sending to the owners");
        self.sensor.pending.retain(|x| x.owner as usize != SERVER || x.uid == DAY);
        if self.sensor.cal_to & SERVER_BIT != 0 {
            self.sensor.cal_to = owners;
        }
        for q in self.sensor.queue.iter_mut().filter(|q| q.to & SERVER_BIT != 0) {
            q.to = owners;
        }
    }

    /// Recipient mask: the owner slots that exist.
    fn sensor_recipients(&self, to: u8) -> u8 {
        (0..4).filter(|&slot| self.sensor.owners[slot].is_some()).fold(0, |m, slot| m | (to & 1 << slot))
    }

    /// The owner's device to send to: the one heard most recently. If none is
    /// known yet, asks the network for the first one's key.
    fn sensor_owner_device(&mut self, slot: usize) -> Option<Address> {
        if slot == SERVER {
            let server = Address(self.sensor.server.as_ref()?.server);
            if self.known.get(&server).is_none() {
                self.ask_key(server);
                return None;
            }
            return Some(server);
        }
        let list = self.sensor.owners[slot].as_ref()?.list.clone()?;
        let best = list.active().filter_map(|a| self.known.get(&a).map(|(_, t)| (*t, a))).max_by_key(|(t, _)| *t).map(|(_, a)| a);
        if best.is_none()
            && let Some(first) = list.active().next()
        {
            self.ask_key(first);
        }
        best
    }

    fn sensor_in_flight(&self, owner: usize, uid: u8) -> bool {
        self.sensor.pending.iter().any(|p| !p.late && p.owner as usize == owner && p.uid == uid)
    }

    /// Remembers a message that waits for its acknowledgement. When there is no
    /// room, the oldest one of an earlier cycle is forgotten.
    fn sensor_track(&mut self, id: u64, slot: usize, uid: u8) {
        if self.sensor.pending.is_full()
            && let Some(i) = self.sensor.pending.iter().position(|p| p.late)
        {
            self.sensor.pending.remove(i);
        }
        let _ = self.sensor.pending.push(Pending { id, owner: slot as u8, uid, late: false });
    }

    /// Sends what is waiting to the owners, once per message in flight.
    fn sensor_send_all(&mut self) {
        // As the host's modem the node sends nothing of its own; what waits is sent afterwards.
        if self.host_routes() || self.sensor.program.is_empty() {
            return;
        }
        let now_s = mono_s();
        let crc = sensor::crc16(&self.sensor.program);
        for slot in 0..=SERVER {
            if slot < SERVER && self.sensor.owners[slot].is_none() {
                continue;
            }
            if slot == SERVER && !self.sensor.day_msg.is_empty() && !self.sensor_in_flight(slot, DAY) {
                let msg = self.sensor.day_msg.clone();
                if let Some(dest) = self.sensor_owner_device(slot)
                    && let Some(id) = self.sensor_send(dest, slot, false, &msg)
                {
                    self.sensor_track(id, slot, DAY);
                }
            }
            if self.sensor.cal_to >> slot & 1 != 0 && !self.sensor_in_flight(slot, CALIB) {
                let Some(dest) = self.sensor_owner_device(slot) else { continue };
                let msg = self.sensor_calib();
                if let Some(id) = self.sensor_send(dest, slot, false, &msg) {
                    self.sensor_track(id, slot, CALIB);
                }
            }
            for i in 0..self.sensor.queue.len() {
                let uid = self.sensor.queue[i].uid;
                if self.sensor.queue[i].to >> slot & 1 == 0 || self.sensor_in_flight(slot, uid) {
                    continue;
                }
                let Some(dest) = self.sensor_owner_device(slot) else { break };
                let q = &self.sensor.queue[i];
                let age_s = now_s.saturating_sub(q.t_s).min(u16::MAX as u32) as u16;
                let msg: Vec<u8, MAX_REPORT> =
                    Report { seq: self.sensor.seq, crc, age_s, raised: q.raised, changed: q.changed, failed: q.failed, raw: &q.raw }.encode();
                let alarm = q.changed != 0;
                let Some(id) = self.sensor_send(dest, slot, alarm, &msg) else { break };
                self.sensor.seq = self.sensor.seq.wrapping_add(1);
                self.sensor_track(id, slot, uid);
            }
        }
    }

    /// A message for an owner goes as it is; one for a server is locked so
    /// that only the owner's devices can read it.
    fn sensor_send(&mut self, dest: Address, slot: usize, alarm: bool, msg: &[u8]) -> Option<u64> {
        if self.sensor.pending.is_full() && self.sensor.pending.iter().all(|p| !p.late) {
            return None;
        }
        let mut plain: Vec<u8, 160> = Vec::new();
        plain.push(content::SENSOR).ok()?;
        if slot == SERVER {
            let key = self.sensor.server.as_ref()?.key;
            let mut sealed = [0u8; MAX_DAY + sealed_box::OVERHEAD];
            let n = sealed_box::seal(&key, &mut self.rng, msg, &mut sealed).ok()?;
            plain.extend_from_slice(&[OP_SEALED, alarm as u8]).ok()?;
            plain.extend_from_slice(&sealed[..n]).ok()?;
        } else {
            plain.extend_from_slice(msg).ok()?;
        }
        self.send_content_ret(0, dest, &plain)
    }

    /// An end-to-end acknowledgement (or a delivery receipt) for `msg_id`.
    pub(super) fn sensor_on_ack(&mut self, msg_id: u64) {
        if !SENSOR {
            return;
        }
        let Some(i) = self.sensor.pending.iter().position(|p| p.id == msg_id) else { return };
        let p = self.sensor.pending.remove(i);
        // Other sendings of the same message need no acknowledgement any more.
        self.sensor.pending.retain(|x| x.owner != p.owner || x.uid != p.uid);
        let bit = 1u8 << p.owner;
        if p.uid == CALIB {
            self.sensor.cal_to &= !bit;
            return;
        }
        if p.uid == DAY {
            self.sensor.day_msg.clear();
            return;
        }
        for q in self.sensor.queue.iter_mut().filter(|q| q.uid == p.uid) {
            q.to &= !bit;
        }
        self.sensor.queue.retain(|q| q.to != 0);
    }

    /// The cycle is over: plan the next one and, on battery, go to sleep.
    fn sensor_finish(&mut self) {
        let now = Instant::now();
        // Messages still in flight are tried again next cycle.
        self.sensor.pending.iter_mut().for_each(|p| p.late = true);
        let interval = self.sensor.interval_s().max(sensor::MIN_INTERVAL_S) as u32;
        let at = (slot(mono_s(), interval) + 1) * interval;
        self.sensor.next_cycle = now + Duration::from_secs(at.saturating_sub(mono_s()).max(1) as u64);
        self.sensor.phase = Phase::Idle;
        let wants_sleep = self.sensor.parsed().is_some_and(|p| p.sleeps());
        let on_usb = crate::power::EXT_POWER.load(Relaxed) == 1;
        let secs = self.sensor.next_cycle.saturating_duration_since(now).as_secs();
        // A restart during a firmware trial would roll the update back, so no deep sleep then.
        // An output that is on keeps the node awake (a relay pin is not held in deep sleep), and so does a cycle that is asked for.
        let busy = self.sensor.any_output_on() || self.sensor.force || self.sensor.out_report;
        if wants_sleep && !busy && !self.ota.on_trial() && !on_usb && !self.host_routes() && !self.client_present() && secs >= MIN_SLEEP_S && now >= self.sensor.grace_until {
            self.sensor_save();
            let pins = self.sensor.parsed().map(|p| p.wake_pins()).unwrap_or_default();
            bus::WAKE_PINS.lock(|w| *w.borrow_mut() = pins);
            self.sensor.sleeping = true;
            bus::RADIO_SLEEP.signal(true);
            bus::SLEEP_REQ.signal(secs as u32);
            log("Sensor: sleeping");
        }
    }
}

#[cfg(all(test, feature = "sensor"))]
impl<R: RngCore + CryptoRng, S: Settings> FwNode<R, S> {
    /// One report of a sensor with an owner and a server: who it waits for at
    /// first, and after the server has stayed silent.
    pub(super) fn test_server_report(&mut self, master: PublicIdentity) -> (u8, u8) {
        use maarse_core::sensor::program::{Head, Step, encode};
        let head = Head { interval_s: 60, report_to: 1, alarm_to: 1, every: 1, ..Default::default() };
        self.sensor.program = Vec::from_slice(&encode(&head, &[(Step::ChipTemp, false)], &[], &[]).unwrap()).unwrap();
        self.sensor.owners[0] = Some(Owner { master, list: None });
        let link = Link { server: [9; 16], key: sealed_box::public_key(&[5; 32]), fields: Default::default() };
        let out = self.sensor_exec(true, op::SERVER, &link.to_bytes());
        assert_eq!((out.len(), self.sensor.last_error), (1, sensor::error::NONE));
        self.sensor.phase = Phase::Sampling(Instant::now());
        self.sensor_samples(Vec::from_slice(&[215, 0]).unwrap(), Vec::new(), 0);
        let before = self.sensor.queue[0].to;
        self.sensor_server_fallback();
        (before, self.sensor.queue[0].to)
    }

    /// A program with one relay on pin 0 (`every` is 0: only an output change is reported).
    pub(super) fn test_relay_program(&mut self, default_s: u16, max_s: u16, sleeps: bool) {
        use maarse_core::sensor::program::{Head, Step, encode};
        let head = Head { flags: sleeps as u8, interval_s: 600, report_to: 1, alarm_to: 1, every: 0 };
        let steps = [(Step::Output { pin: 0, flags: 0, default_s, max_s }, false)];
        self.sensor.program = Vec::from_slice(&encode(&head, &steps, &[], &[]).unwrap()).unwrap();
        self.sensor.outs = Default::default();
        self.sensor.next_cycle = Instant::now() + Duration::from_secs(600);
        self.sensor.grace_until = Instant::now();
    }

    /// A remote command as it arrives over the air, after decryption.
    pub(super) fn test_remote(&mut self, from: Address, counter: u32, op: u8, data: &[u8]) {
        use maarse_core::companion::Command;
        let cmd = Command::Sensor { req: 0, dest: Address([0; 16]), op, data: Text::from_slice(data).unwrap() };
        self.on_control(from, counter, &cmd.encode()[2..]);
    }

    /// A report whose acknowledgement comes after the cycle has ended: how many
    /// reports wait before and after it.
    pub(super) fn test_late_ack(&mut self) -> (usize, usize) {
        self.sensor.queue.clear();
        let _ = self.sensor.queue.push(Queued { uid: 1, t_s: 0, to: 1, raised: 0, changed: 1, failed: 0, raw: Vec::new() });
        self.sensor_track(7, 0, 1);
        self.sensor_finish();
        let waiting = self.sensor.queue.len();
        // Sent again in the next cycle; the answer to the first sending arrives.
        assert!(!self.sensor_in_flight(0, 1));
        self.sensor_track(8, 0, 1);
        self.sensor_on_ack(7);
        assert!(self.sensor.pending.is_empty());
        (waiting, self.sensor.queue.len())
    }

    pub(super) fn test_admin(&mut self, who: Address) {
        let _ = self.admins.push(who);
    }

    pub(super) fn test_owners(&self) -> usize {
        self.sensor.owner_count() as usize
    }

    pub(super) fn test_out_on(&self) -> bool {
        self.sensor.outs[0].on
    }

    pub(super) fn test_out_tick(&mut self) {
        let now = Instant::now();
        self.sensor_outputs_step(now);
    }

    /// Runs the end of a cycle and says whether the node went to sleep.
    pub(super) fn test_finish_sleeps(&mut self) -> bool {
        self.sensor.phase = Phase::Sending { since: Instant::now(), until: Instant::now() };
        self.sensor.force = false;
        self.sensor.out_report = false;
        self.sensor_finish();
        self.sensor.sleeping
    }

    /// One cycle's report, to a server: how many reports wait, and with which byte.
    pub(super) fn test_relay_report(&mut self) -> (usize, Option<u8>) {
        let link = Link { server: [9; 16], key: sealed_box::public_key(&[5; 32]), fields: Default::default() };
        let _ = self.sensor_exec(true, op::SERVER, &link.to_bytes());
        self.sensor.queue.clear();
        self.sensor.phase = Phase::Sampling(Instant::now());
        let state = self.sensor.outs[0].on as u8;
        self.sensor_samples(Vec::from_slice(&[state]).unwrap(), Vec::new(), 0);
        (self.sensor.queue.len(), self.sensor.queue.first().and_then(|q| q.raw.first().copied()))
    }

    pub(super) fn test_sleep(&mut self) {
        self.sensor.program = Vec::from_slice(&maarse_core::sensor::program::encode(&maarse_core::sensor::program::Head { flags: 1, interval_s: 60, ..Default::default() }, &[], &[], &[]).unwrap()).unwrap();
        self.sensor.sleeping = true;
        self.sensor.next_cycle = Instant::now() + Duration::from_secs(60);
    }
}

#[cfg(all(test, feature = "sensor"))]
mod tests {
    use super::*;

    #[test]
    fn timed_reports_need_nothing_remembered_through_a_sleep() {
        // A wake every minute, a few seconds late each time, a report every fifth.
        for interval in [30u32, 60, 3600] {
            let mut now = 1000;
            let mut turns = 0;
            for _ in 0..100 {
                now = (slot(now, interval) + 1) * interval;
                // Restart after deep sleep and reading the sensors.
                let read_at = now + 6;
                turns += slot(read_at, interval).is_multiple_of(5) as u32;
                now = read_at + 8;
            }
            assert_eq!(turns, 20, "interval {interval}");
        }
    }

    #[test]
    fn the_count_past_a_limit_survives_a_sleep() {
        let mut a = [0u8; 8 + WATCH_LEN];
        let mut b = a;
        b[3] = 9;
        assert_eq!(significant(&a), significant(&b), "the sequence number alone is not written");
        a[7 + 2] = 1;
        assert_ne!(significant(&a), significant(&b), "one reading past the limit is");
    }
}
