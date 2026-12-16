//! Firmware update on the node: the commands `OtaBegin`/`OtaChunk`/
//! `OtaEnd`/`OtaStatus` locally (USB/Bluetooth) and via `Remote` (administrators
//! only). The checks themselves (signature, board, version, SHA-256,
//! resuming) are in `maarse_crypto::ota`; the board provides the staging area
//! and installation through [`OtaPort`].
//!
//! The release key is built in with `MAARSE_RELEASE_PUBKEY=<64 hex>` and
//! the version with `MAARSE_FW_VERSION=x.y.z` (otherwise the crate version).
//! OTA is disabled when the release key is absent or invalid.

mod fast;

use crate::fastradio::Buf;
use embassy_time::{Duration, Instant};
use maarse_core::Address;
use maarse_core::companion::{Command, Event, OTA_ALLOW_DOWNGRADE, ota_state, text};
use maarse_crypto::ota::{self, Manifest, OtaError, Policy, Receiver, Staging, State};

/// The board's part: staging area (see [`Staging`]) and installation.
pub trait OtaPort: Staging {
    fn board(&self) -> u16;
    /// The size of the staging area in bytes.
    fn capacity(&self) -> u32;
    /// Installs the verified image in the staging area and restarts.
    /// Only returns on error.
    fn install(&mut self, m: &Manifest) -> &'static str;
    /// True on a board with two firmware slots, so a new firmware runs on
    /// trial and can be rolled back.
    fn has_rollback(&self) -> bool {
        false
    }
    /// True when this run is a trial of a new firmware (not yet confirmed).
    /// Boards without rollback never have a trial.
    fn on_trial(&self) -> bool {
        false
    }
    /// True when the last update was rolled back to this firmware.
    fn rolled_back(&self) -> bool {
        false
    }
    /// Ends the trial. `keep`: mark the running firmware good. Otherwise
    /// mark it bad and restart into the previous one (does not return).
    /// Returns false if the mark could not be written.
    fn confirm(&mut self, _keep: bool) -> bool {
        false
    }
    /// Two buffers of `fastota::WIRE` bytes for fast updates, asked for
    /// once and then kept. `None`: no memory, or the board has no fast update.
    fn fast_buffers(&mut self) -> Option<[Buf; 2]> {
        None
    }
}

/// How long a new firmware may run on trial without `OtaConfirm`.
pub const TRIAL_SECS: u64 = 15 * 60;

/// After a restart caused by an update, the node tells the administrator who
/// started it what it runs, without being asked. The seconds before each
/// report, counted from the one before; it stops as soon as that administrator
/// is heard.
const REPORT_WAIT: [u64; 4] = [4, 15, 30, 60];

/// The release key the firmware trusts.
fn release_key() -> Option<[u8; 32]> {
    let key = option_env!("MAARSE_RELEASE_PUBKEY").and_then(ota::parse_hex32)?;
    ota::valid_release_key(&key).then_some(key)
}

/// The running firmware's version (major << 16 | minor << 8 | patch).
pub fn fw_version() -> u32 {
    option_env!("MAARSE_FW_VERSION")
        .and_then(ota::parse_version)
        .or_else(|| ota::parse_version(env!("CARGO_PKG_VERSION")))
        .unwrap_or(0)
}

/// Time from `OtaEnd { apply }` to installation, so the reply gets out first.
const INSTALL_DELAY_LOCAL: Duration = Duration::from_secs(2);
const INSTALL_DELAY_REMOTE: Duration = Duration::from_secs(10);

pub struct OtaManager {
    rx: Receiver,
    key: Option<[u8; 32]>,
    install_at: Option<Instant>,
    /// The end of the firmware trial (none when not on trial).
    trial_until: Option<Instant>,
    /// A requested rollback, delayed so the reply gets out first.
    reject_at: Option<Instant>,
    /// The last update was rolled back (until the next `OtaBegin`).
    rolled_back: bool,
    /// Who started the update over the radio: the one being installed, or,
    /// after the restart, the one to report to.
    by: Option<Address>,
    /// The next report to `by`, and how many have gone.
    report_at: Option<Instant>,
    reports: u8,
    /// The board ID, learned from the port the first time a command arrives
    /// (0 on a board that cannot be updated).
    board: u16,
    fast: fast::State,
}

impl Default for OtaManager {
    fn default() -> Self {
        Self::new()
    }
}

impl OtaManager {
    pub fn new() -> Self {
        OtaManager {
            rx: Receiver::new(),
            key: release_key(),
            install_at: None,
            trial_until: None,
            reject_at: None,
            rolled_back: false,
            by: None,
            report_at: None,
            reports: 0,
            board: 0,
            fast: fast::State::new(),
        }
    }

    /// Called once at start-up: picks up a trial or a rollback from the board.
    pub fn start(&mut self, port: Option<&mut dyn OtaPort>) {
        if let Some(p) = port {
            self.board = p.board();
            self.rolled_back = p.rolled_back();
            if p.on_trial() {
                self.trial_until = Some(Instant::now() + Duration::from_secs(TRIAL_SECS));
            }
        }
    }

    /// True while a new firmware runs on trial.
    pub fn on_trial(&self) -> bool {
        self.trial_until.is_some()
    }

    pub fn deadline(&self) -> Option<Instant> {
        [self.install_at, self.trial_until, self.reject_at, self.report_at, self.fast.deadline()].into_iter().flatten().min()
    }

    /// The administrator behind the installation that is about to start:
    /// `Some(None)` for an update over a cable or Bluetooth, `None` when
    /// nothing is being installed.
    pub fn installing_for(&self) -> Option<Option<Address>> {
        self.install_at.map(|_| self.by)
    }

    /// An accepted `OtaEnd { apply }` came over the radio from `admin`.
    pub fn started_by(&mut self, admin: Address) {
        self.by = Some(admin);
    }

    /// Called once after the restart, with who started the update. True when
    /// there is something to tell: a firmware on trial or a rollback.
    pub fn report_to(&mut self, admin: Address, jitter_ms: u64) -> bool {
        let news = self.trial_until.is_some() || self.rolled_back;
        if news {
            self.by = Some(admin);
            self.reports = 0;
            self.report_at = Some(Instant::now() + Duration::from_millis(REPORT_WAIT[0] * 1000 + jitter_ms));
        }
        news
    }

    /// A command from `admin` was read: it knows we are up.
    pub fn heard_from(&mut self, admin: Address) {
        if self.by == Some(admin) {
            self.report_at = None;
        }
    }

    /// The report that is due now, if any: who gets it and the state.
    pub fn take_report(&mut self) -> Option<(Address, Event)> {
        if self.report_at.is_none_or(|t| Instant::now() < t) {
            return None;
        }
        self.reports += 1;
        self.report_at = REPORT_WAIT.get(usize::from(self.reports)).map(|s| Instant::now() + Duration::from_secs(*s));
        Some((self.by?, self.current(0, "Running again")))
    }

    fn state(&self, req: u16, code: u8, msg: &str) -> Event {
        let m = self.rx.manifest;
        // On trial, `next` holds the seconds left.
        let next = match (code, self.trial_until) {
            (ota_state::TRIAL, Some(t)) => t.saturating_duration_since(Instant::now()).as_secs() as u32,
            _ => self.rx.next,
        };
        Event::OtaState {
            req,
            state: code,
            next,
            size: m.map_or(0, |m| m.size),
            version: m.map_or(0, |m| m.version),
            current: fw_version(),
            text: text(msg.as_bytes()),
        }
    }

    /// The answer to `OtaStatus` that tells a host which board this is (none on a
    /// board that cannot be updated).
    pub fn info(&self) -> Option<Event> {
        (self.board != 0).then_some(Event::OtaInfo { board: self.board })
    }

    fn current(&self, req: u16, msg: &str) -> Event {
        let code = if self.install_at.is_some() {
            ota_state::INSTALLING
        } else if self.trial_until.is_some() {
            ota_state::TRIAL
        } else {
            match self.rx.state {
                State::Idle if self.rolled_back => ota_state::ROLLED_BACK,
                State::Idle => ota_state::IDLE,
                State::Receiving => ota_state::RECEIVING,
                State::Verified => ota_state::VERIFIED,
            }
        };
        self.state(req, code, msg)
    }

    /// Handles an OTA command and returns the reply. `remote`: came via
    /// radio from an administrator (then "allow older version" is ignored).
    pub fn handle(&mut self, port: Option<&mut dyn OtaPort>, cmd: &Command, remote: bool) -> Event {
        let req = match cmd {
            Command::OtaBegin { req, .. }
            | Command::OtaChunk { req, .. }
            | Command::OtaEnd { req, .. }
            | Command::OtaConfirm { req, .. } => *req,
            _ => 0,
        };
        let Some(port) = port else {
            return self.state(req, ota_state::UNSUPPORTED, "This board cannot be updated over the air");
        };
        self.board = port.board();
        if let Command::OtaConfirm { keep, .. } = cmd {
            if self.trial_until.is_none() {
                return self.current(req, "No firmware trial is running");
            }
            if *keep {
                if !port.confirm(true) {
                    // The trial keeps running: a later Confirm may still work,
                    // and a restart rolls back as before.
                    return self.state(req, ota_state::ERROR, "Could not save the confirmation; try again");
                }
                self.trial_until = None;
                self.reject_at = None;
                return self.current(req, "Firmware confirmed");
            }
            let delay = if remote { INSTALL_DELAY_REMOTE } else { INSTALL_DELAY_LOCAL };
            self.reject_at.get_or_insert(Instant::now() + delay);
            return self.current(req, "Rolling back to the previous firmware");
        }
        if matches!(cmd, Command::OtaBegin { .. }) && self.trial_until.is_some() {
            return self.state(req, ota_state::ERROR, "Confirm or roll back the new firmware first");
        }
        let Some(key) = self.key else {
            return self.state(req, ota_state::UNSUPPORTED, "OTA is disabled without a valid release key");
        };
        if self.install_at.is_some() && !matches!(cmd, Command::OtaStatus) {
            return self.current(req, "Installing - wait for the restart");
        }
        if self.fast.busy() && !matches!(cmd, Command::OtaStatus) {
            return self.state(req, ota_state::ERROR, "A fast update is running");
        }
        let res = match cmd {
            Command::OtaBegin { flags, manifest, .. } => {
                self.rolled_back = false;
                let policy = Policy {
                    public_key: key,
                    board: port.board(),
                    current_version: fw_version(),
                    capacity: port.capacity(),
                };
                let downgrade = flags & OTA_ALLOW_DOWNGRADE != 0 && !remote;
                Manifest::parse(manifest)
                    .and_then(|m| self.rx.begin(port, m, &policy, downgrade))
                    .map(|_| "Ready")
            }
            Command::OtaChunk { offset, data, .. } => self.rx.chunk(port, *offset, data).map(|_| ""),
            Command::OtaEnd { apply, .. } => self.rx.end().map(|_| {
                if *apply {
                    // A remote one is noted by `started_by`.
                    self.by = None;
                    let delay = if remote { INSTALL_DELAY_REMOTE } else { INSTALL_DELAY_LOCAL };
                    self.install_at = Some(Instant::now() + delay);
                    "Installing and restarting"
                } else {
                    "Verified; send OtaEnd with apply to install"
                }
            }),
            _ => Ok(""),
        };
        match res {
            Ok(msg) => self.current(req, msg),
            // Wrong offset: the reply tells where the client should continue.
            Err(OtaError::WrongOffset) => self.current(req, OtaError::WrongOffset.text()),
            Err(e) => self.state(req, ota_state::ERROR, e.text()),
        }
    }

    /// Called when [`Self::deadline`] is reached. Returns an error text if
    /// the installation could not start (otherwise the node restarts).
    pub fn on_timer(&mut self, mut port: Option<&mut dyn OtaPort>) -> Option<&'static str> {
        self.fast_timer(port.as_deref_mut());
        let now = Instant::now();
        let expired = self.trial_until.is_some_and(|t| now >= t);
        let rejected = self.reject_at.is_some_and(|t| now >= t);
        if expired || rejected {
            // Does not return on a board with rollback.
            self.trial_until = None;
            self.reject_at = None;
            return match port {
                Some(p) => {
                    p.confirm(false);
                    Some("Rollback failed")
                }
                None => Some("Rollback aborted: no OTA port"),
            };
        }
        let at = self.install_at?;
        if now < at {
            return None;
        }
        self.install_at = None;
        let Some(port) = port else {
            return Some("Installation aborted: no staging area");
        };
        match self.rx.recheck(port) {
            Ok(m) => Some(port.install(&m)),
            Err(e) => Some(e.text()),
        }
    }
}
