//! The node's part of a fast update (see `maarse_core::fastota`): checking and
//! erasing before the radio switches, writing the blocks as target, and
//! handing the host's blocks to the radio as sender.

use super::{OtaManager, OtaPort, fw_version};
use crate::fastradio::{Buf, Down, FAST_DOWN, FAST_JOB, Job, Up};
use crate::node::emit;
use embassy_time::{Duration, Instant};
use maarse_core::Address;
use maarse_core::companion::{Command, Event, FAST_NONE, OTA_ALLOW_DOWNGRADE, OTA_APPLY, ota_state, text};
use maarse_core::fastota::{self, BLOCK, End, Profile, Stored};
use maarse_crypto::ota::{Manifest, OtaError, Policy, State as Rx, board};

/// Time from "ready" to the radio switch, so that the reply gets out first.
const SWITCH_LOCAL: Duration = Duration::from_millis(300);
const SWITCH_REMOTE: Duration = Duration::from_secs(8);
/// The wanted block is asked for again when the host has been quiet this long.
const NUDGE: Duration = Duration::from_secs(1);

/// What the node remembers of the target role until the radio switches.
struct Plan {
    req: u16,
    session: u16,
    profile: u8,
    dbm: i8,
    apply: bool,
    /// The administrator to answer (address and command counter).
    remote: Option<(Address, u32)>,
}

struct Filling {
    block: u16,
    buf: Buf,
    have: usize,
    len: usize,
}

struct Sending {
    req: u16,
    session: u16,
    blocks: u16,
    block: u16,
    sent: u32,
    again: u32,
    /// The block coming in from the host.
    filling: Option<Filling>,
    /// A block that is complete but not yet asked for.
    ready: Option<(u16, usize, Buf)>,
    /// The block the radio is waiting for.
    asked: Option<u16>,
    nudge: Instant,
}

enum Phase {
    Idle,
    Erasing(Plan),
    Switching(Plan, Instant),
    Receiving(Plan),
    Sending(Sending),
}

pub(super) struct State {
    phase: Phase,
    /// The buffers not lent to the radio.
    spare: [Option<Buf>; 2],
    have_buffers: bool,
    reply: Option<(Address, u32, Event)>,
}

impl State {
    pub(super) fn new() -> Self {
        State { phase: Phase::Idle, spare: [None, None], have_buffers: false, reply: None }
    }

    pub(super) fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        match &self.phase {
            Phase::Erasing(_) => Some(Instant::now()),
            Phase::Switching(_, at) => Some(*at),
            Phase::Sending(s) if s.filling.is_some() => Some(s.nudge),
            _ => None,
        }
    }

    fn take(&mut self) -> Option<Buf> {
        self.spare.iter_mut().find_map(Option::take)
    }

    fn put(&mut self, buf: Buf) {
        if let Some(slot) = self.spare.iter_mut().find(|s| s.is_none()) {
            *slot = Some(buf);
        }
    }

    /// Gets the board's buffers the first time. False when there are none or
    /// one has not come back.
    fn buffers(&mut self, port: &mut dyn OtaPort) -> bool {
        if !self.have_buffers
            && let Some([a, b]) = port.fast_buffers()
        {
            self.spare = [Some(a), Some(b)];
            self.have_buffers = true;
        }
        self.spare.iter().all(Option::is_some)
    }
}

fn end_text(end: End) -> &'static str {
    match end {
        End::Done => "The whole image has arrived",
        End::Silent => "Nothing heard from the other radio",
        End::TooLong => "The session took too long",
        End::Budget => "Not enough airtime left this hour (duty cycle)",
        End::Radio => "The radio failed",
        End::Failed => "The transfer failed",
    }
}

fn sender_event(s: &Sending, state: u8, msg: &str) -> Event {
    let (want, have) = s.filling.as_ref().map_or((FAST_NONE, 0), |f| (f.block, f.have as u16));
    Event::FastOta {
        req: s.req,
        state,
        block: s.block,
        blocks: s.blocks,
        want,
        have,
        sent: s.sent,
        again: s.again,
        text: text(msg.as_bytes()),
    }
}

impl Sending {
    /// Asks the host for `block`, into `buf`.
    fn fill(&mut self, block: u16, buf: Buf) {
        self.filling = Some(Filling { block, buf, have: 0, len: 0 });
        self.nudge = Instant::now() + NUDGE;
        emit(&sender_event(self, ota_state::FAST_SENDING, ""));
    }

    /// Passes the block the radio waits for, once it is here, and asks the
    /// host for the one after it.
    fn serve(&mut self, spare: &mut State) {
        let Some(asked) = self.asked else { return };
        if self.ready.as_ref().is_some_and(|r| r.0 == asked) {
            if let Some((block, len, buf)) = self.ready.take() {
                let _ = FAST_DOWN.try_send(Down::Block { block, len, buf });
                self.asked = None;
            }
            if asked + 1 < self.blocks
                && self.filling.is_none()
                && let Some(buf) = spare.take()
            {
                self.fill(asked + 1, buf);
            }
        } else if self.filling.as_ref().is_none_or(|f| f.block != asked) {
            let buf = match (self.filling.take(), self.ready.take()) {
                (Some(f), ready) => {
                    if let Some((_, _, b)) = ready {
                        spare.put(b);
                    }
                    Some(f.buf)
                }
                (None, Some((_, _, b))) => Some(b),
                (None, None) => spare.take(),
            };
            if let Some(buf) = buf {
                self.fill(asked, buf);
            }
        }
    }
}

impl OtaManager {
    /// The administrator of a fast update whose radio switch is due now.
    pub fn switching_for(&self) -> Option<Address> {
        match &self.fast.phase {
            Phase::Switching(plan, at) if Instant::now() >= *at => plan.remote.map(|r| r.0),
            _ => None,
        }
    }

    /// The reply to an administrator that became ready after the command.
    pub fn take_remote_reply(&mut self) -> Option<(Address, u32, Event)> {
        self.fast.reply.take()
    }

    /// `FastOtaStart`: this node is the target. `remote`: the administrator
    /// and counter when it came over the radio. Returns the first answer
    /// (none for an accepted remote command: that one is told when ready).
    pub fn fast_start(&mut self, port: Option<&mut dyn OtaPort>, cmd: &Command, remote: Option<(Address, u32)>, own_dbm: i8) -> Option<Event> {
        let &Command::FastOtaStart { req, session, profile, dbm, flags, ref manifest } = cmd else { return None };
        let Some(port) = port else {
            return Some(self.state(req, ota_state::UNSUPPORTED, "This board cannot be updated over the air"));
        };
        let dbm = fastota::session_dbm(dbm, own_dbm);
        self.board = port.board();
        let error = |m: &Self, msg: &str| Some(m.state(req, ota_state::ERROR, msg));
        if self.trial_until.is_some() {
            return error(self, "Confirm or roll back the new firmware first");
        }
        let Some(key) = self.key else {
            return Some(self.state(req, ota_state::UNSUPPORTED, "OTA is disabled without a valid release key"));
        };
        if self.install_at.is_some() || self.fast.busy() {
            return error(self, "An update is already running");
        }
        if Profile::get(profile).is_none() {
            return error(self, "Unknown radio profile");
        }
        if !self.fast.buffers(port) {
            return error(self, "Not enough memory for a fast update");
        }
        self.rolled_back = false;
        let policy = Policy { public_key: key, board: port.board(), current_version: fw_version(), capacity: port.capacity() };
        let downgrade = flags & OTA_ALLOW_DOWNGRADE != 0 && remote.is_none();
        // A hash mismatch here means the record of an earlier attempt no longer fits what is in flash
        // (after a USB flash, say). That record is gone now, so begin again instead of failing the attempt.
        let started = Manifest::parse(manifest).and_then(|m| match self.rx.begin(port, m, &policy, downgrade) {
            Err(OtaError::HashMismatch) => self.rx.begin(port, m, &policy, downgrade),
            other => other,
        });
        if let Err(e) = started {
            return error(self, e.text());
        }
        self.fast.phase = Phase::Erasing(Plan { req, session, profile, dbm, apply: flags & OTA_APPLY != 0, remote });
        remote.is_none().then(|| self.state(req, ota_state::FAST_ERASING, "Erasing"))
    }

    /// `FastOtaSend`: this node sends the host's blocks over the air.
    pub fn fast_send(&mut self, port: Option<&mut dyn OtaPort>, cmd: &Command, own_dbm: i8) -> Option<Event> {
        let &Command::FastOtaSend { req, session, profile, dbm, blocks, wire_bytes } = cmd else { return None };
        let dbm = fastota::session_dbm(dbm, own_dbm);
        let s = Sending { req, session, blocks, block: 0, sent: 0, again: 0, filling: None, ready: None, asked: None, nudge: Instant::now() };
        let error = if self.install_at.is_some() || self.fast.busy() {
            Some("An update is already running")
        } else if blocks == 0 || Profile::get(profile).is_none() {
            Some("Invalid parameters")
        } else if !port.is_some_and(|p| self.fast.buffers(p)) {
            Some("Not enough memory for a fast update")
        } else {
            None
        };
        if let Some(msg) = error {
            return Some(sender_event(&s, ota_state::ERROR, msg));
        }
        let ev = sender_event(&s, ota_state::FAST_SENDING, "Looking for the other radio");
        self.fast.phase = Phase::Sending(s);
        FAST_JOB.signal(Job::Send { session, profile, dbm, blocks, wire_bytes });
        Some(ev)
    }

    /// `FastOtaBlock`: a part of the block the sender asked for.
    pub fn fast_data(&mut self, cmd: &Command) {
        let &Command::FastOtaBlock { session, block, offset, len, ref data } = cmd else { return };
        let Phase::Sending(s) = &mut self.fast.phase else { return };
        let Some(f) = &mut s.filling else { return };
        let end = f.have + data.len();
        if s.session != session || f.block != block || offset as usize != f.have || end > len as usize || len as usize > f.buf.len() || data.is_empty() {
            return;
        }
        f.buf[f.have..end].copy_from_slice(data);
        f.have = end;
        f.len = len as usize;
        s.nudge = Instant::now() + NUDGE;
        // A block that was damaged on the cable or over Bluetooth is asked for again: the
        // receiver would reject it every time it was sent.
        if end == f.len && fastota::open(&f.buf[..end]).is_none() {
            f.have = 0;
            return;
        }
        if end == f.len
            && let Some(f) = s.filling.take()
        {
            s.ready = Some((f.block, f.len, f.buf));
            // Cannot borrow the phase and the buffers at once: move it out.
            let Phase::Sending(mut s) = core::mem::replace(&mut self.fast.phase, Phase::Idle) else { return };
            s.serve(&mut self.fast);
            self.fast.phase = Phase::Sending(s);
        }
    }

    /// Work that waits for time: one erase step, the radio switch, or asking
    /// the host again.
    pub(super) fn fast_timer(&mut self, port: Option<&mut (dyn OtaPort + '_)>) {
        match core::mem::replace(&mut self.fast.phase, Phase::Idle) {
            Phase::Erasing(plan) => {
                let done = match port {
                    Some(p) => self.rx.erase_ahead(p),
                    None => Err(OtaError::Flash),
                };
                match done {
                    Ok(false) => self.fast.phase = Phase::Erasing(plan),
                    Ok(true) => {
                        let first = self.rx.next as usize / BLOCK;
                        let mut ev = self.state(plan.req, ota_state::FAST_READY, "Switching to the fast link");
                        if let Event::OtaState { next, .. } = &mut ev {
                            *next = first as u32;
                        }
                        let delay = match plan.remote {
                            Some((from, counter)) => {
                                self.fast.reply = Some((from, counter, ev));
                                SWITCH_REMOTE
                            }
                            None => {
                                emit(&ev);
                                SWITCH_LOCAL
                            }
                        };
                        self.fast.phase = Phase::Switching(plan, Instant::now() + delay);
                    }
                    Err(e) => {
                        let ev = self.state(plan.req, ota_state::ERROR, e.text());
                        match plan.remote {
                            Some((from, counter)) => self.fast.reply = Some((from, counter, ev)),
                            None => emit(&ev),
                        }
                    }
                }
            }
            Phase::Switching(plan, at) if Instant::now() >= at => {
                let size = self.rx.manifest.map_or(0, |m| m.size) as usize;
                let first = (self.rx.next as usize / BLOCK) as u16;
                if let Some(buf) = self.fast.take() {
                    FAST_JOB.signal(Job::Receive {
                        session: plan.session,
                        profile: plan.profile,
                        dbm: plan.dbm,
                        blocks: size.div_ceil(BLOCK) as u16,
                        first,
                        buf,
                    });
                    self.fast.phase = Phase::Receiving(plan);
                }
            }
            Phase::Sending(mut s) => {
                if s.filling.is_some() && Instant::now() >= s.nudge {
                    s.nudge = Instant::now() + NUDGE;
                    emit(&sender_event(&s, ota_state::FAST_SENDING, ""));
                }
                self.fast.phase = Phase::Sending(s);
            }
            other => self.fast.phase = other,
        }
    }

    /// Writes block `block`.
    fn fast_store(&mut self, port: &mut dyn OtaPort, block: u16, data: &[u8]) -> Stored {
        let Some(m) = self.rx.manifest else { return Stored::Failed };
        let at = block as usize * BLOCK;
        let want = BLOCK.min((m.size as usize).saturating_sub(at));
        let Some(data) = fastota::open(data).filter(|d| want > 0 && d.len() == want) else { return Stored::Again };
        // An interrupted attempt may have written the start of this block.
        let Some(skip) = (self.rx.next as usize).checked_sub(at) else { return Stored::Failed };
        if skip >= data.len() {
            return Stored::Done;
        }
        match self.rx.chunk(port, self.rx.next, &data[skip..]) {
            Ok(_) => Stored::Done,
            Err(e) => {
                crate::node::log(e.text());
                Stored::Failed
            }
        }
    }

    /// A message from the radio task.
    pub fn on_fast(&mut self, port: Option<&mut dyn OtaPort>, up: Up) {
        match up {
            Up::Store { block, len, buf } => {
                let result = match port {
                    Some(p) => self.fast_store(p, block, &buf[..len.min(buf.len())]),
                    None => Stored::Failed,
                };
                let _ = FAST_DOWN.try_send(Down::Stored { result, buf });
            }
            Up::Free(buf) => {
                self.fast.put(buf);
            }
            Up::Need(block) => {
                let Phase::Sending(mut s) = core::mem::replace(&mut self.fast.phase, Phase::Idle) else { return };
                s.asked = Some(block);
                s.serve(&mut self.fast);
                self.fast.phase = Phase::Sending(s);
            }
            Up::Progress { block, sent, again } => {
                if let Phase::Sending(s) = &mut self.fast.phase {
                    (s.sent, s.again) = (sent, again);
                    if s.block != block {
                        s.block = block;
                        emit(&sender_event(s, ota_state::FAST_SENDING, ""));
                    }
                }
            }
            Up::Ended { end, buf } => {
                if let Some(b) = buf {
                    self.fast.put(b);
                }
                match core::mem::replace(&mut self.fast.phase, Phase::Idle) {
                    Phase::Sending(mut s) => {
                        for b in [s.filling.take().map(|f| f.buf), s.ready.take().map(|r| r.2)].into_iter().flatten() {
                            self.fast.put(b);
                        }
                        let state = if end == End::Done { ota_state::FAST_DONE } else { ota_state::ERROR };
                        if end == End::Done {
                            s.block = s.blocks;
                        }
                        emit(&sender_event(&s, state, end_text(end)));
                    }
                    Phase::Receiving(plan) => {
                        let complete = self.rx.state == Rx::Verified;
                        if complete && plan.apply {
                            self.by = plan.remote.map(|r| r.0);
                            self.install_at = Some(Instant::now() + Duration::from_millis(500));
                        }
                        let msg = if complete { "Fast update received and verified" } else { end_text(end) };
                        crate::node::log(msg);
                        emit(&self.current(plan.req, msg));
                    }
                    other => self.fast.phase = other,
                }
            }
        }
    }
}
