//! The node: routing, encryption, announces and companion commands.
//!
//! Modem mode: when a maarse-host sends the frame `0x41`, the host takes over
//! routing, and the node is only a radio. `0x40 | packet` is sent over LoRa, and
//! everything received is sent to the host as `0xC0 | snr | packet`.

mod ext;
mod guard;
mod identity;
mod mailkey;
pub use mailkey::STORED_LEN as MAIL_KEYS_LEN;
mod power_report;
mod rec;
mod sensor;
#[cfg(feature = "tones")]
mod tones;
#[cfg(test)]
mod tests;

use crate::bus::{
    Frame, Pkt, RADIO_CANCEL, RADIO_CFG, RADIO_RX, RADIO_TX, RSTATS, TxReq, USB_IN, USB_OUT,
};
use crate::health;
use core::sync::atomic::Ordering::Relaxed;
use crate::fastradio::FAST_UP;
use embassy_futures::select::{Either3, Either4, Either5, select3, select4, select5};
use embassy_futures::yield_now;
use embassy_time::{Duration, Instant, Timer};
use heapless::{FnvIndexMap, FnvIndexSet};
use rand_core::{CryptoRng, RngCore};
use maarse_core::companion::{Command, Event, PROTOCOL_VERSION, error_code, text};
use maarse_core::companion::{NO_UP_SNR, RadioConfig, Stats, stat};
use maarse_core::appdata;
use maarse_core::content::{self, Content};
use maarse_core::packet::{Header, Path, encode};
use maarse_core::router::Proof;
use maarse_core::stamp::StampSearch;
use maarse_core::{Action, Address, PacketType, Role, Router};
use maarse_crypto::ratchet::{self, FixedStore, Format, MAX_FS_TEXT};
use maarse_crypto::seal::{self, CryptoError};
use maarse_crypto::{
    Identity, PublicIdentity, channel_address, hashtag_key, public_channel_key, verify_announce,
};

mod files;


/// A USB client counts as gone after this long without a frame.
const CLIENT_GONE_S: u32 = 60;
/// Attempts per slice when an announce stamp is computed. 256 SHA-256 blocks
/// take about 20 ms on a 64 MHz Cortex-M4; then the executor gets a turn.
const STAMP_CHUNK: u32 = 256;
/// Forward secrecy sessions in RAM (about 650 bytes each). They are not stored in
/// flash: flash is not erased securely (old keys could be recovered) and
/// wears from frequent writes. After a restart the node starts a new session
/// when it gets a message it cannot read (see `resync`).
const SESSIONS: usize = 8;
/// A new session because of an unreadable message at most this often per contact.
const RESYNC_EVERY: Duration = Duration::from_secs(60);

type Name = heapless::String<40>;
    /// Region names, comma separated (e.g. `dk,nordjylland`).
pub type RegionNames = heapless::Vec<u8, 120>;

/// SNR given to packets from the Wi-Fi backbone link (same as maarse-host's TCP).
const NET_SNR: i8 = 10;

/// Shown in a conversation when a message from that contact could not be
/// decrypted (it arrived too late or the session was lost).
const UNREADABLE_NOTICE: &str =
    "[A message from this contact could not be decrypted. A new encryption session was started; ask them to send it again.]";

/// Contacts kept in RAM, and how many of them are pinned (the people one
/// writes to or hears from: never evicted, the only ones kept in flash).
/// In maarse-sim a national net shows 1-2 % of messages with 64 contacts
/// evicting the oldest, 93-95 % with pinning (docs/denmark/README.md).
const PINNED_MAX: usize = 32;
/// Post offices (see `maarse_core::mail`): unacknowledged messages kept for
/// a deposit, how long one waits for a post office, and how often we ask
/// for mail anyway.
// As many waiting messages as carried ones where the board has the RAM for more.
const OUTBOX: usize = if maarse_core::router::CARRY_MAX > 8 { maarse_core::router::CARRY_MAX } else { 4 };
const OUTBOX_GIVE_UP: Duration = Duration::from_secs(600);
/// A message the post office has not acknowledged is offered to it again.
const DEPOSIT_AGAIN: Duration = Duration::from_secs(180);
/// An offer nobody answered for this long: another post office is tried.
const DEPOSIT_SILENT: Duration = Duration::from_secs(60);
/// Messages left at a post office whose receipt we still know how to check
/// (the newest; until the node restarts). 32 bytes each, instead of the
/// sealed copy.
const POSTED: usize = 16;

/// A message left at a post office.
struct Posted {
    msg_id: u64,
    /// The ID its receipt names, and the proof it must carry (`None`: the
    /// recipient is too old to prove delivery).
    receipt: u64,
    proof: Option<Proof>,
}
const MAIL_SYNC_EVERY: Duration = Duration::from_secs(6 * 3600);
const MAIL_SYNC_MIN: Duration = Duration::from_secs(60);

/// How long a message waits for its recipient's key (key request).
const KEY_WAIT: Duration = Duration::from_secs(60);
/// Mobile mode: the best repeater changed this many times within
/// `MOBILE_WINDOW` (a car passing repeaters); off again after `MOBILE_CALM`
/// without a change.
const MOBILE_HANDOVERS: usize = 3;
const MOBILE_WINDOW: Duration = Duration::from_secs(600);
const MOBILE_CALM: Duration = Duration::from_secs(900);

/// Stored role value for automatic forest mode (beyond the router's roles 0-3).
/// The rules of auto are in `maarse_core::autorole`, shared with the host.
pub use maarse_core::autorole::ROLE_AUTO;
use maarse_core::autorole::{AutoRole, RELAY_CARRY_COPIES};

/// Where radio settings are stored (flash on the board).
pub trait Settings {
    /// Stores the weekly mail keys. `false`: not stored (the node then has none).
    fn save_mail_keys(&mut self, _keys: &[u8; mailkey::STORED_LEN]) -> bool {
        false
    }
    /// The stored mail keys; all zeros when there are none.
    fn load_mail_keys(&mut self) -> [u8; mailkey::STORED_LEN] {
        [0; mailkey::STORED_LEN]
    }
    /// Remembers an opened packet across restarts (see `node/guard.rs`).
    fn replay_add(&mut self, _id: u64, _proof: &[u8; 8]) {}
    /// The remembered packets, oldest first.
    fn replay_load(&mut self, _f: &mut dyn FnMut(u64, [u8; 8])) {}
    fn save_radio(&mut self, cfg: &RadioConfig);
    fn save_admins(&mut self, admins: &[Address]);
    fn load_admins(&mut self) -> heapless::Vec<Address, 4>;
    fn load_control_limits(&mut self) -> Option<heapless::Vec<(Address, u32), 4>> {
        None
    }
    /// Remembers across the restart who started the update being installed,
    /// and the route to it (`None`: nobody to tell). Default: not stored.
    fn save_update_starter(&mut self, _starter: Option<(Address, Option<&Path>)>) {}
    fn load_update_starter(&mut self) -> Option<(Address, Option<Path>)> {
        None
    }
    fn save_control_limits(&mut self, _limits: &[(Address, u32)]) -> bool {
        false
    }
    /// Stores the node's role. Default: not stored.
    fn save_role(&mut self, _role: u8) {}
    /// Stored role; the default (and older flash without a role) is repeater.
    fn load_role(&mut self) -> u8 {
        Role::Repeater.as_u8()
    }
    /// Stores the region list and `strict`. Default: not stored.
    fn save_regions(&mut self, _strict: bool, _names: &[u8]) {}
    /// Stored regions; the default (and older flash) is none.
    fn load_regions(&mut self) -> (bool, RegionNames) {
        (false, RegionNames::new())
    }
    /// Replaces the stored identity (64 secret bytes). Returns
    /// `false` if it could not be stored. Default: cannot.
    fn save_identity(&mut self, _secret: &[u8; 64]) -> bool {
        false
    }
    /// Stores sharing settings (position/telemetry). Default: not stored.
    fn save_sharing(&mut self, _s: &maarse_core::companion::Sharing) {}
    /// Stored sharing settings; the default is no sharing.
    fn load_sharing(&mut self) -> maarse_core::companion::Sharing {
        Default::default()
    }
    /// Stores the display name (empty = none). Default: not stored.
    fn save_name(&mut self, _name: &[u8]) {}
    /// Stored display name; the default is none.
    fn load_name(&mut self) -> maarse_core::appdata::Name {
        Default::default()
    }
    /// Stores the site of a fixed node. Default: not stored.
    fn save_site(&mut self, _site: &maarse_core::appdata::Site) {}
    /// Stored site; the default is none.
    fn load_site(&mut self) -> maarse_core::appdata::Site {
        Default::default()
    }
    /// Saves the Wi-Fi backbone settings. Default: not saved.
    fn save_wifi(&mut self, _w: &maarse_core::companion::WifiSettings) {}
    /// Stores the Wi-Fi modem key (`None` = none). Default: not stored.
    fn save_modem_key(&mut self, _key: Option<[u8; 32]>) {}
    /// The Bluetooth code (`None` removes it).
    fn save_ble_pin(&mut self, _pin: Option<u32>) {}
    fn load_ble_pin(&mut self) -> Option<u32> {
        None
    }
    /// The Bluetooth name the person chose (empty removes it: the factory name).
    fn save_ble_name(&mut self, _name: &[u8]) {}
    fn load_ble_name(&mut self) -> heapless::Vec<u8, { maarse_core::blepair::MAX_NAME }> {
        heapless::Vec::new()
    }
    /// The phones paired with the code.
    fn save_ble_bonds(&mut self, _bonds: &maarse_core::blepair::Bonds) {}
    fn load_ble_bonds(&mut self) -> maarse_core::blepair::Bonds {
        maarse_core::blepair::Bonds::new()
    }
    /// The stored buzzer tones; leaves `out` as it is when there are none.
    #[cfg(feature = "tones")]
    fn load_tones(&mut self, _out: &mut [u8; maarse_core::tones::LEN]) {}
    /// Stores the buzzer tones; false when they could not be stored.
    #[cfg(feature = "tones")]
    fn save_tones(&mut self, _block: &[u8; maarse_core::tones::LEN]) -> bool {
        false
    }

    /// The stored Wi-Fi modem key.
    fn load_modem_key(&mut self) -> Option<[u8; 32]> {
        None
    }
    /// Saved Wi-Fi backbone settings; default is off.
    fn load_wifi(&mut self) -> maarse_core::companion::WifiSettings {
        Default::default()
    }
    /// Stores the sensor recipe (empty = none). Returns `false` if it could
    /// not be stored. Default: cannot.
    fn save_sensor_recipe(&mut self, _recipe: &[u8]) -> bool {
        false
    }
    /// The stored sensor recipe; empty if none.
    fn load_sensor_recipe(&mut self) -> heapless::Vec<u8, 256> {
        heapless::Vec::new()
    }
    /// Stores the sensor owners (see node/sensor.rs). Default: cannot.
    fn save_owners(&mut self, _owners: &[u8]) -> bool {
        false
    }
    fn load_owners(&mut self) -> heapless::Vec<u8, 816> {
        heapless::Vec::new()
    }
    /// Keeps where a sensor sends its reports (empty: to its owners).
    fn save_sensor_server(&mut self, _link: &[u8]) -> bool {
        false
    }
    fn load_sensor_server(&mut self) -> heapless::Vec<u8, 72> {
        heapless::Vec::new()
    }
    /// What a sensor node needs after a deep sleep (see node/sensor.rs).
    fn save_sensor_state(&mut self, _state: &[u8]) -> bool {
        false
    }
    fn load_sensor_state(&mut self) -> heapless::Vec<u8, 512> {
        heapless::Vec::new()
    }

    // ----- mailbox (optional; default: none) -----

    /// Stores an encrypted message for `recipient`. Returns an ID.
    fn mail_add(&mut self, _recipient: &Address, _sealed: &[u8]) -> Option<u32> {
        None
    }
    /// Calls `f(id, message)` for every stored message for `recipient`.
    fn mail_for(&mut self, _recipient: &Address, _f: &mut dyn FnMut(u32, &[u8])) {}
    fn mail_remove(&mut self, _id: u32) {}
    /// (number of recipients, number of messages)
    fn mail_count(&mut self) -> (u32, u32) {
        (0, 0)
    }

    /// Known contacts (public identities) kept across reboots. Default: not kept.
    fn known_load(&mut self, _f: &mut dyn FnMut(&[u8; 64])) {}
    /// Adds one contact; `false` if there is no room (then `known_reset`).
    fn known_add(&mut self, _id: &[u8; 64]) -> bool {
        false
    }
    /// Replaces the stored contacts with these.
    fn known_reset(&mut self, _ids: &mut dyn Iterator<Item = [u8; 64]>) {}

    /// Staging area and installation for firmware updates (see
    /// [`crate::ota`]). Default: not supported.
    fn ota(&mut self) -> Option<&mut dyn crate::ota::OtaPort> {
        None
    }
}

pub struct FwNode<R: RngCore + CryptoRng, S: Settings> {
    /// In its own static (about 53 KB): built inside the node, its temporary
    /// copies overflowed the ESP32-S3's stack at boot.
    router: &'static mut Router<256, 1024>,
    identity: Identity,
    addr: Address,
    known: FnvIndexMap<Address, (PublicIdentity, u32), 128>,
    /// Contacts we have written to or heard from (kept in flash, never
    /// evicted from `known`).
    pinned: heapless::Vec<Address, PINNED_MAX>,
    /// Messages waiting for their recipient's key: (request, recipient,
    /// plaintext, since).
    await_key: heapless::Vec<(u16, Address, heapless::Vec<u8, 200>, Instant), 4>,
    /// Last key request (whom, when) and last answer to one.
    key_asked: Option<(Address, Instant)>,
    key_answered: Option<Instant>,
    /// Mobile mode: best repeater now, and recent changes of it.
    best_repeater: Option<u16>,
    handovers: heapless::Vec<Instant, MOBILE_HANDOVERS>,
    /// The repeater handovers say we are on the way.
    passing: bool,
    movement: maarse_core::scan::Movement,
    next_mobile_check: Instant,
    /// Sent messages not acknowledged yet: (msg ID, recipient, the message
    /// sealed for a post office (static seal), sent, deposited).
    outbox: heapless::Vec<(u64, Address, heapless::Vec<u8, 255>, Instant), OUTBOX>,
    posted: heapless::Vec<Posted, POSTED>,
    /// Messages of `outbox` offered to a post office and not yet acknowledged
    /// by it: the offer's packet ID, the message ID and when it was sent.
    offered: heapless::Vec<(u64, u64, Instant), OUTBOX>,
    /// Messages of `outbox` the app has been told are not delivered yet.
    waiting_told: heapless::Vec<u64, OUTBOX>,
    /// Messages pushed out of `outbox` while still being sent: (ID, sent at).
    uncopied: heapless::Vec<(u64, Instant), 32>,
    /// The latest session messages not yet acknowledged, with the sending
    /// chain each used (see `ratchet::Session::confirm`).
    sent_chains: heapless::Vec<(u64, Address, [u8; 8]), 8>,
    /// Receipt IDs of mail a post office delivered to us, until it is opened.
    receipt_wanted: heapless::Vec<u64, 4>,
    /// What other nodes can read (`appdata::CAP_*`), from their announces.
    caps: heapless::FnvIndexMap<Address, u8, 64>,
    /// Mail IDs of messages we received lately (sent along in a MailSync).
    got_mail: heapless::Vec<u32, 8>,
    /// Our home post office (path ID, address) and the last mail sync.
    home_po: Option<(u16, Option<Address>)>,
    last_sync: Option<Instant>,
    /// Contacts that can do forward secrecy (announce or FS message).
    fs_peers: FnvIndexSet<Address, 64>,
    sessions: FixedStore<SESSIONS>,
    resynced: FnvIndexMap<Address, Instant, 8>,
    /// Sessions being tested and packets seen lately.
    guard: guard::Guard,
    /// Weekly keys for mail kept by post offices.
    mailkeys: mailkey::MailKeys,
    /// When we last announced because a compact message could not be read.
    lost_session_announce: Option<Instant>,
    channels: heapless::Vec<(Address, [u8; 32], Name), 8>,
    rng: R,
    modem: bool,
    /// LoRa modem for a host over Wi-Fi (fixed at boot; USB commands do not
    /// end it, unlike `modem`).
    wifi_modem: bool,
    /// Next time the Wi-Fi modem sends its counters to the host.
    next_net_stats: Instant,
    /// Wi-Fi modem whose link has been down for `MODEM_FALLBACK_AFTER`:
    /// it works as an ordinary node (routing, announces, hellos) until the
    /// link is back, so the LoRa group around it is not left without it.
    modem_fallback: bool,
    link_down_since: Option<Instant>,
    radio_ok: bool,
    next_announce: Instant,
    /// A repeater or anchor has been heard since the start: announce at the
    /// configured interval (`RadioConfig::announce_interval_s`: by default 6 h
    /// for a node that forwards, 12 h otherwise) instead of every 15 minutes.
    announce_settled: bool,
    /// The first announce since the start has been sent (it is never put
    /// off by settling, so a new node is known at once).
    announced: bool,
    /// We were an edge bridge at the last check: becoming one is announced.
    was_bridge: bool,
    /// When a client last asked for a scan: names are asked for its answers.
    client_scan: Option<Instant>,
    /// Tells when we have moved far enough to scan again (a GPS board).
    move_trigger: maarse_core::scan::MoveTrigger,
    /// Automatic forest mode (role "auto"): the router is a client while a
    /// repeater or anchor is in range and a relay when none has been for a while.
    auto_role: bool,
    auto: AutoRole,
    next_auto_check: Instant,
    /// The edge bridge choice our last announce carried (or will carry).
    told_choice: Option<u16>,
    settings: S,
    radio: RadioConfig,
    /// A remote radio change on trial (flash keeps the old settings until `ConfirmRadio` comes).
    radio_trial: maarse_core::radiotrial::RadioTrial,
    started: Instant,
    admins: heapless::Vec<Address, 4>,
    control_seen: FnvIndexMap<Address, u32, 4>,
    control_limits: heapless::Vec<(Address, u32), 4>,
    control_counters_ready: bool,
    /// Unix time at start-up, once the client has told us the time.
    boot_unix: Option<u32>,
    /// Mail from the mailbox that has been sent and awaits acknowledgement: msg_id -> mail ID.
    mail_inflight: FnvIndexMap<u64, u32, 16>,
    mail_delivered: u32,
    /// Announce whose proof of work is being computed (see `run`).
    stamping: Option<(maarse_crypto::AnnounceBuf, StampSearch)>,
    region_names: RegionNames,
    /// Pictures and files (see [`files`]).
    files: files::Files,
    /// Diagnostics, battery and sharing (see node/ext.rs).
    ext: ext::Ext,
    /// Sensor recipe, owners and cycles (see node/sensor.rs).
    sensor: sensor::Sensor,
    ota: crate::ota::OtaManager,
    /// Last counter in an outgoing control command (must increase strictly).
    last_control: u32,
    /// Power use since boot (see node/power_report.rs).
    usage: power_report::Usage,
    /// A spectrum recording on this radio (see node/rec.rs).
    rec: rec::Rec,
    /// Direct messages from senders we do not know yet (no announce heard,
    /// e.g. right after a reboot without stored contacts): opened when the
    /// sender's announce arrives. (payload, hops)
    pending_rx: heapless::Vec<(heapless::Vec<u8, 256>, u8), PENDING_RX>,
    /// A new contact was heard: the kept messages are opened from the timer, not inside the announce, whose stack is
    /// already deep (opening one there overflowed the ESP32's stack: curve25519 on top of announce verification).
    open_pending_due: bool,
}

/// Messages from unknown senders kept until their announce.
const PENDING_RX: usize = 4;


fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// Room a client's queue must have before its next command is taken: for the
/// reply and an event or two beside it.
const REPLY_ROOM: usize = 4;
/// A client that does not read holds a command back no longer than this.
const REPLY_WAIT: Duration = Duration::from_secs(1);

/// A USB host used this node, has been silent for a while, and no Bluetooth client is there instead.
fn usb_host_gone() -> bool {
    let usb = crate::bus::USB_LAST_RX.load(Relaxed);
    usb != 0 && !crate::bus::BLE_CONNECTED.load(Relaxed) && (Instant::now().as_secs() as u32).saturating_sub(usb) >= CLIENT_GONE_S
}

/// Can the clients that are there take a reply?
fn reply_room() -> bool {
    let usb = match crate::bus::USB_LAST_RX.load(Relaxed) {
        0 => false,
        t => (Instant::now().as_secs() as u32).saturating_sub(t) < 30,
    };
    !(usb && USB_OUT.free_capacity() < REPLY_ROOM) && !(crate::bus::BLE_CONNECTED.load(Relaxed) && crate::bus::BLE_OUT.free_capacity() < REPLY_ROOM)
}

/// The next command from a client. The other tasks get a turn first (a send is
/// a lot of work, and commands can follow each other without a pause), and the
/// command waits until its reply can be queued, so that it is not dropped.
/// `since`: when the waiting command was first held back.
async fn next_command(since: &mut Option<Instant>) -> Frame {
    yield_now().await;
    USB_IN.ready_to_receive().await;
    let began = *since.get_or_insert_with(Instant::now);
    while !reply_room() && began.elapsed() < REPLY_WAIT {
        Timer::after_millis(2).await;
    }
    let frame = USB_IN.receive().await;
    *since = None;
    frame
}

pub(crate) fn emit(ev: &Event) {
    let f = ev.encode();
    let _ = crate::bus::BLE_OUT.try_send(f.clone());
    let _ = USB_OUT.try_send(f);
}

pub(crate) fn log(msg: &str) {
    emit(&Event::Log {
        text: text(msg.as_bytes()),
    });
}

fn err(req: u16, code: u8, msg: &str) {
    emit(&Event::Error {
        req,
        code,
        text: text(msg.as_bytes()),
    });
}

/// A Wi-Fi modem works as an ordinary node after its link has been down this long.
const MODEM_FALLBACK_AFTER: Duration = Duration::from_secs(60);
/// Is Wi-Fi built in? Code behind `if WIFI` is left out of builds without it.
const WIFI: bool = cfg!(feature = "wifi");

/// Are sensor setups built in?
const SENSOR: bool = cfg!(feature = "sensor");

/// What the board's run of the sensor program gave.
type Sensed = (
    heapless::Vec<u8, { maarse_core::sensor::program::MAX_RAW }>,
    heapless::Vec<u8, { maarse_core::sensor::program::MAX_CAL }>,
    u16,
);

/// The next run of the sensor program (never one without sensors).
async fn sense_done() -> Sensed {
    #[cfg(feature = "sensor")]
    {
        let r = crate::bus::SENSE_DONE.receive().await;
        return (r.raw, r.cal, r.failed);
    }
    #[cfg(not(feature = "sensor"))]
    core::future::pending().await
}

/// A wake pin that fired (never without sensors).
async fn pin_wake() -> u8 {
    #[cfg(feature = "sensor")]
    return crate::bus::PIN_WAKE.wait().await;
    #[cfg(not(feature = "sensor"))]
    core::future::pending().await
}

/// Is a screen's code built in?
const DISPLAY: bool = cfg!(feature = "display");

/// The next command from the screen's settings page (never one without a screen).
async fn display_cmd() -> u8 {
    #[cfg(feature = "display")]
    return crate::bus::DISPLAY_CMD.receive().await;
    #[cfg(not(feature = "display"))]
    core::future::pending().await
}

/// The next packet from the Wi-Fi link (never one without Wi-Fi).
async fn net_rx() -> Pkt {
    #[cfg(feature = "wifi")]
    return crate::bus::NET_RX.receive().await;
    #[cfg(not(feature = "wifi"))]
    core::future::pending().await
}

/// The button's wish to switch between Bluetooth and Wi-Fi.
async fn toggle_wanted() {
    #[cfg(feature = "wifi")]
    return crate::bus::TOGGLE_RADIO.wait().await;
    #[cfg(not(feature = "wifi"))]
    core::future::pending().await
}

/// Is the Wi-Fi link in this state (`companion::wifi_state`)? Kept to a plain
/// comparison, so that builds in which the state is never set drop the code.
fn wifi_is(state: u8) -> bool {
    WIFI && crate::bus::WIFI_STATE.load(Relaxed) == state as u32
}

impl<R: RngCore + CryptoRng, S: Settings> FwNode<R, S> {
    /// A node returned by value (it is built in place and then moved; see
    /// [`FwNode::new_in`] where stack is short).
    pub fn new(identity: Identity, rng: R, settings: S, radio: RadioConfig, radio_ok: bool) -> Self {
        let mut slot = core::mem::MaybeUninit::uninit();
        Self::new_in(&mut slot, identity, rng, settings, radio, radio_ok);
        // SAFETY: new_in has written the node into the slot.
        unsafe { slot.assume_init() }
    }

    /// Builds the node directly in `dest` (e.g. a `StaticCell`'s memory)
    /// and loads its settings and contacts there. Built on the stack and
    /// then copied, the node (about 27 KB) took about 60 KB of stack on the
    /// ESP32-S3 at start-up and left 4.5 KB; the PHY calibration interrupt
    /// that came then ran past the end of the stack and crashed the board.
    // Never inlined: inlined into the task that calls it, its start-up locals (about 42 KB) became part of that task's
    // stack frame, reserved on every poll for as long as the node runs, and left no room for a remote command.
    #[inline(never)]
    pub fn new_in<'a>(
        dest: &'a mut core::mem::MaybeUninit<Self>,
        identity: Identity,
        rng: R,
        settings: S,
        radio: RadioConfig,
        radio_ok: bool,
    ) -> &'a mut Self {
        let addr = identity.address();
        crate::bus::MY_SHORT.store(
            u32::from_be_bytes([addr.0[0], addr.0[1], addr.0[2], addr.0[3]]),
            Relaxed,
        );
        // The role is chosen in the app (`SetRole`) and loaded from flash below;
        // the default is repeater (mains power).
        #[cfg(not(test))]
        let router = {
            static ROUTER: static_cell::StaticCell<Router<256, 1024>> = static_cell::StaticCell::new();
            ROUTER.init_with(|| Router::new(addr, Role::Repeater))
        };
        // The PC tests run two nodes in one program.
        #[cfg(test)]
        let router = {
            extern crate std;
            std::boxed::Box::leak(std::boxed::Box::new(Router::<256, 1024>::new(addr, Role::Repeater)))
        };
        let n = dest.write(FwNode {
            router,
            identity,
            addr,
            known: FnvIndexMap::new(),
            pinned: heapless::Vec::new(),
            await_key: heapless::Vec::new(),
            key_asked: None,
            key_answered: None,
            best_repeater: None,
            handovers: heapless::Vec::new(),
            passing: false,
            movement: maarse_core::scan::Movement::new(),
            next_mobile_check: Instant::now() + Duration::from_secs(15),
            outbox: heapless::Vec::new(),
            posted: heapless::Vec::new(),
            offered: heapless::Vec::new(),
            waiting_told: heapless::Vec::new(),
            uncopied: heapless::Vec::new(),
            sent_chains: heapless::Vec::new(),
            receipt_wanted: heapless::Vec::new(),
            got_mail: heapless::Vec::new(),
            caps: heapless::FnvIndexMap::new(),
            home_po: None,
            last_sync: None,
            fs_peers: FnvIndexSet::new(),
            sessions: FixedStore::new(),
            resynced: FnvIndexMap::new(),
            guard: guard::Guard::default(),
            mailkeys: mailkey::MailKeys::default(),
            lost_session_announce: None,
            channels: heapless::Vec::new(),
            rng,
            modem: false,
            wifi_modem: crate::bus::WIFI_MODEM.load(Relaxed),
            next_net_stats: Instant::now() + Duration::from_secs(20),
            modem_fallback: false,
            link_down_since: None,
            radio_ok,
            next_announce: Instant::now() + Duration::from_secs(5),
            announce_settled: false,
            announced: false,
            was_bridge: false,
            client_scan: None,
            move_trigger: maarse_core::scan::MoveTrigger::new(),
            auto_role: false,
            auto: AutoRole::new(0),
            next_auto_check: Instant::now() + Duration::from_secs(15),
            told_choice: None,
            settings,
            radio,
            radio_trial: maarse_core::radiotrial::RadioTrial::new(),
            started: Instant::now(),
            admins: heapless::Vec::new(),
            control_seen: FnvIndexMap::new(),
            control_limits: heapless::Vec::new(),
            control_counters_ready: false,
            boot_unix: None,
            mail_inflight: FnvIndexMap::new(),
            mail_delivered: 0,
            stamping: None,
            region_names: RegionNames::new(),
            files: files::Files::new(),
            ext: ext::Ext::new(),
            sensor: sensor::Sensor::new(),
            ota: crate::ota::OtaManager::new(),
            last_control: 0,
            usage: power_report::Usage::new(),
            rec: rec::Rec::new(),
            pending_rx: heapless::Vec::new(),
            open_pending_due: false,
        });
        // The first announce 5-35 s after the start, at random: after a power
        // cut many nodes start at the same moment and would collide.
        n.next_announce = Instant::now() + Duration::from_millis(5000 + n.rng.next_u64() % 30_000);
        // A new firmware on trial or a rolled-back update (see `ota`).
        {
            let FwNode { settings, ota, .. } = &mut *n;
            ota.start(settings.ota());
        }
        // Contacts stored in flash: a reboot does not forget them.
        {
            let FwNode { settings, known, pinned, .. } = &mut *n;
            settings.known_load(&mut |b| {
                if let Some(p) = PublicIdentity::from_bytes(b) {
                    let _ = known.insert(p.address(), (p, 0));
                    if !pinned.contains(&p.address()) {
                        let _ = pinned.push(p.address());
                    }
                }
            });
        }
        // Neighbor hellos (role, coverage, bridge choice, motion) on a
        // Trickle timer: neighbors know within seconds what announces 12 h
        // apart would tell them only much later.
        n.router.hello = true;
        // Quiet: a scan after a start, one hello after an important change and
        // answers to scans; no timed hellos.
        n.router.quiet = true;
        // A message is acknowledged when it has been opened (see `on_data`).
        n.router.app_acks = true;
        n.router.app_stores = true;
        // A mail bundle is acknowledged with our signature.
        n.router.signed_acks = true;
        if n.wifi_modem() {
            // The host's antenna: the host routes and says hello, not us.
            n.router.hello = false;
        }
        // Expanding ring search: a node heard within 4 hops lately is looked
        // for there first (maarse-sim: 16 % less airtime nationally).
        n.router.ring = 4;
        {
        }
        crate::bus::KNOWN_NODES.store(n.known.len() as u32, Relaxed);
        n.ext.sharing = n.settings.load_sharing();
        n.ext.name = n.settings.load_name();
        n.ext.site = n.settings.load_site();
        let (strict, names) = n.settings.load_regions();
        n.apply_regions(strict, names);
        n.sensor_load();
        n.admins = n.settings.load_admins();
        n.mailkeys = mailkey::MailKeys::load(&n.settings.load_mail_keys());
        let guard = &mut n.guard;
        n.settings.replay_load(&mut |id, proof| guard.restore(id, proof));
        if let Some(mut limits) = n.settings.load_control_limits() {
            limits.retain(|(admin, _)| n.admins.contains(admin) || n.sensor.is_owner_person(admin));
            for &(admin, limit) in &limits {
                let _ = n.control_seen.insert(admin, limit);
            }
            n.control_limits = limits;
            n.control_counters_ready = true;
        }
        let role = n.settings.load_role();
        n.apply_role_value(role);
        n.apply_radio_timing();
        n.join("public");
        n.ota_boot();
        n
    }

    /// After a restart caused by an update over the radio: the administrator
    /// who started it is told what runs now (see `ota_report`).
    #[inline(never)]
    fn ota_boot(&mut self) {
        let Some((admin, path)) = self.settings.load_update_starter() else { return };
        let jitter = self.rng.next_u64() % 2000;
        let news = self.ota.report_to(admin, jitter);
        // Kept only while the trial runs, so that going back is told too.
        if !self.ota.on_trial() {
            self.settings.save_update_starter(None);
        }
        // The route from before the restart saves a search of the whole network.
        if news && let Some(path) = path {
            self.router.add_route(admin, path, now_ms());
        }
    }

    /// An installation is about to restart us: store who it is for.
    fn ota_remember(&mut self) {
        if let Some(by) = self.ota.installing_for() {
            self.ota_store(by);
        }
    }

    /// Stores who started the update and the route to it. Also done before a
    /// fast update switches the radio: whatever of ours is not acknowledged
    /// while it is away makes the router forget the route.
    #[inline(never)]
    fn ota_store(&mut self, by: Option<Address>) {
        let path = by.and_then(|a| self.router.routes().get(&a)).map(|r| r.path.clone());
        // Without a route now, the one stored before is the better record.
        if path.is_none() && by.is_some() && self.settings.load_update_starter().map(|s| s.0) == by {
            return;
        }
        self.settings.save_update_starter(by.map(|a| (a, path.as_ref())));
    }

    /// A message from the radio task during a fast update.
    fn on_fast_up(&mut self, up: crate::fastradio::Up) {
        self.ota.on_fast(self.settings.ota(), up);
        self.ota_remember();
    }

    /// Sizes the flood slot from the radio settings and scales the ack,
    /// path retry and hop timeouts with it (`Router::set_slot`). In
    /// maarse-sim this beat the fixed 200 ms slot at SF11/SF12 and was equal
    /// at SF9; the SF slot without scaled timeouts was worse.
    fn apply_radio_timing(&mut self) {
        let slot = maarse_core::qos::slot_ms(&self.radio.airtime());
        self.router.set_slot(slot, true);
    }

    /// Puts radio settings into use now. With `save` they are also written to flash; without it flash keeps
    /// the old ones (a remote change on trial).
    fn use_radio(&mut self, cfg: RadioConfig, save: bool) {
        self.power_account();
        self.radio = cfg;
        if self.announce_settled && self.announced {
            self.reschedule_announce();
        }
        self.apply_radio_timing();
        if save {
            self.settings.save_radio(&cfg);
        }
        RADIO_CFG.signal(cfg);
    }

    /// A remote administrator changes the radio settings: they apply now but are not saved until
    /// `ConfirmRadio` comes. The trial starts from what flash holds, so a second change does not make an
    /// unconfirmed one permanent. `minutes` 0 = 5, at most 30.
    fn start_radio_trial(&mut self, cfg: RadioConfig, minutes: u8) {
        self.radio_trial.start(self.radio, now_ms(), minutes);
        self.use_radio(cfg, false);
    }

    /// `ConfirmRadio`: keep what is on trial. Without a trial it does nothing (a repeated confirmation).
    fn confirm_radio(&mut self) {
        if self.radio_trial.confirm() {
            let cfg = self.radio;
            self.settings.save_radio(&cfg);
            log("Radio settings confirmed and saved");
        }
    }

    /// The trial ran out without a confirmation: back to the settings in flash.
    fn radio_trial_tick(&mut self) {
        if let maarse_core::radiotrial::Tick::Revert(saved) = self.radio_trial.tick(now_ms()) {
            self.use_radio(saved, false);
            log("Radio change not confirmed: back to the saved settings");
        }
    }

    /// Seconds left of a radio trial (0 = none).
    fn radio_trial_left_s(&self) -> i32 {
        self.radio_trial.left_s(now_ms()) as i32
    }

    /// The stats asked for by key, from both sets, in one frame. `local` also lets the position through (only
    /// for a directly attached companion).
    #[inline(never)] // keeps its two stats buffers out of the frame of the (stack-tight) command handlers
    fn stats_for(&mut self, keys: &[u8], local: bool) -> Stats {
        let mut out = Stats::new();
        let mut take = |items: Stats| {
            for (k, v) in items {
                if keys.contains(&k) && out.iter().all(|(o, _)| *o != k) {
                    let _ = out.push((k, v));
                }
            }
        };
        take(self.stats());
        take(self.more_stats());
        if local {
            take(self.local_stats());
        }
        out
    }

    /// The main loop. If an announce stamp is being computed (about
    /// 4,096 attempts, 0.3 s on an nRF52840), it is done in slices of
    /// [`STAMP_CHUNK`] attempts. Between the slices we give the executor a turn with
    /// `yield_now`, so radio, USB and Bluetooth wait no more than about 20 ms,
    /// and received packets and commands are handled as normal.
    pub async fn run(&mut self) -> ! {
        let mut held_back = None;
        loop {
            // A board with a GPS module powers it only while a position is shared.
            crate::gps::WANTED.store(self.ext.sharing.precision != 0, core::sync::atomic::Ordering::Relaxed);
            if self.stamping.is_some() {
                health::NODE.expect(health::now_s(), 0);
                self.stamp_step();
                match select4(RADIO_RX.receive(), next_command(&mut held_back), select5(net_rx(), toggle_wanted(), display_cmd(), sense_done(), select3(pin_wake(), crate::bus::BLE_BOND.wait(), FAST_UP.receive())), yield_now()).await {
                    Either4::First((pkt, snr)) => self.on_radio(pkt, snr),
                    Either4::Second(frame) => self.on_frame(frame),
                    Either4::Third(Either5::First(pkt)) => {
                        if WIFI {
                            self.on_net(pkt)
                        }
                    }
                    Either4::Third(Either5::Second(())) => {
                        if WIFI {
                            self.toggle_radio()
                        }
                    }
                    Either4::Third(Either5::Third(c)) => {
                        if DISPLAY {
                            self.on_display_cmd(c)
                        }
                    }
                    Either4::Third(Either5::Fourth(values)) => {
                        if SENSOR {
                            self.sensor_samples(values.0, values.1, values.2)
                        }
                    }
                    Either4::Third(Either5::Fifth(Either3::First(pin))) => {
                        if SENSOR {
                            self.sensor_pin_wake(pin)
                        }
                    }
                    Either4::Third(Either5::Fifth(Either3::Second(bond))) => self.keep_bond(bond),
                    Either4::Third(Either5::Fifth(Either3::Third(up))) => self.on_fast_up(up),
                    Either4::Fourth(()) => {
                        if Instant::now() >= self.next_deadline() {
                            self.on_timer();
                        }
                    }
                }
                continue;
            }
            let deadline = self.next_deadline();
            health::NODE.expect(health::now_s(), deadline.saturating_duration_since(Instant::now()).as_secs() as u32);
            match select4(RADIO_RX.receive(), next_command(&mut held_back), select5(net_rx(), toggle_wanted(), display_cmd(), sense_done(), select3(pin_wake(), crate::bus::BLE_BOND.wait(), FAST_UP.receive())), Timer::at(deadline)).await {
                Either4::First((pkt, snr)) => self.on_radio(pkt, snr),
                Either4::Second(frame) => self.on_frame(frame),
                Either4::Third(Either5::First(pkt)) => {
                        if WIFI {
                            self.on_net(pkt)
                        }
                    }
                Either4::Third(Either5::Second(())) => {
                        if WIFI {
                            self.toggle_radio()
                        }
                    }
                Either4::Third(Either5::Third(c)) => {
                        if DISPLAY {
                            self.on_display_cmd(c)
                        }
                    }
                    Either4::Third(Either5::Fourth(values)) => {
                        if SENSOR {
                            self.sensor_samples(values.0, values.1, values.2)
                        }
                    }
                    Either4::Third(Either5::Fifth(Either3::First(pin))) => {
                        if SENSOR {
                            self.sensor_pin_wake(pin)
                        }
                    }
                    Either4::Third(Either5::Fifth(Either3::Second(bond))) => self.keep_bond(bond),
                    Either4::Third(Either5::Fifth(Either3::Third(up))) => self.on_fast_up(up),
                Either4::Fourth(()) => self.on_timer(),
            }
        }
    }

    /// One slice of the stamp search. Sends the announce when the stamp is found.
    #[inline(never)] // inlined into `run`, its router actions stayed on the node task's stack for good (4.4 KB on ESP32)
    fn stamp_step(&mut self) {
        let Some((payload, search)) = self.stamping.as_mut() else {
            return;
        };
        let Some(stamp) = search.step(STAMP_CHUNK) else {
            return;
        };
        let mut payload = payload.clone();
        self.stamping = None;
        if payload.extend_from_slice(&stamp).is_ok()
            && let Ok(pkt) = encode(&Header::new(PacketType::Announce, self.addr), &payload)
        {
            self.transmit(pkt, 0, 0);
            // A post office with mail waiting says so after its announce.
            let actions = self.router.after_announce(now_ms());
            self.apply(actions);
        }
    }

    fn next_deadline(&self) -> Instant {
        if self.host_routes() {
            // Only our own timers: the router is not used as the host's modem, so its own would stay due.
            let mut d = self.next_mobile_check.min(self.ext.next_power);
            if self.acting_modem() {
                d = d.min(self.next_net_stats);
            } else if let Some(t) = self.sensor.deadline() {
                d = d.min(t);
            }
            if let Some(t) = self.ota.deadline() {
                d = d.min(t);
            }
            if let Some(t) = self.rec.deadline() {
                d = d.min(t);
            }
            return d;
        }
        if self.sensor.sleeping {
            // Asleep: only the sensor's own wake-up and the battery check.
            return self.sensor.deadline().map_or(self.ext.next_power, |t| t.min(self.ext.next_power));
        }
        let mut d = self.next_announce.min(self.ext.next_power);
        if self.open_pending_due {
            d = Instant::now();
        }
        if let Some(t) = self.sensor.deadline() {
            d = d.min(t);
        }
        if self.auto_role {
            d = d.min(self.next_auto_check);
        }
        d = d.min(self.next_mobile_check);
        if let Some(t) = self.router.next_deadline() {
            let t = Instant::from_millis(t);
            if t < d {
                d = t;
            }
        }
        if let Some(t) = self.files.deadline()
            && t < d
        {
            d = t;
        }
        if let Some(t) = self.ota.deadline() {
            d = d.min(t);
        }
        if let Some(t) = self.rec.deadline() {
            d = d.min(t);
        }
        d
    }

    /// Set up as the host's modem over Wi-Fi.
    fn wifi_modem(&self) -> bool {
        WIFI && self.wifi_modem
    }

    /// Working as the host's Wi-Fi modem right now (not fallen back).
    fn acting_modem(&self) -> bool {
        self.wifi_modem() && !self.modem_fallback
    }

    /// This node is the host's modem, over USB, Bluetooth or Wi-Fi: the host routes, and nothing of
    /// our own goes on the air.
    fn host_routes(&self) -> bool {
        self.modem || self.acting_modem()
    }

    /// A Wi-Fi modem whose link has been down a while works as an ordinary
    /// node; when the link is back, it is the host's modem again.
    fn modem_fallback_step(&mut self) {
        let linked = wifi_is(maarse_core::companion::wifi_state::LINKED);
        if linked {
            self.link_down_since = None;
            if self.modem_fallback {
                self.modem_fallback = false;
                self.router.hello = false;
                crate::bus::MODEM_FALLBACK.store(false, Relaxed);
                log("Wi-Fi link back: the host's modem again");
            }
            return;
        }
        let since = *self.link_down_since.get_or_insert_with(Instant::now);
        if !self.modem_fallback && since.elapsed() >= MODEM_FALLBACK_AFTER {
            self.modem_fallback = true;
            self.router.hello = true;
            crate::bus::MODEM_FALLBACK.store(true, Relaxed);
            // Tell the neighbours soon who we are (5-35 s, as after a start).
            self.next_announce = Instant::now() + Duration::from_millis(5000 + self.rng.next_u64() % 30_000);
            log("Wi-Fi link down for 60 s: working as an ordinary node until it is back");
        }
    }

    /// What the display pages show: role, radio settings, name, neighbours.
    fn update_display_info(&mut self) {
        use crate::bus::{NEIGHBORS_SHOW, NODE_NAME, RADIO_BW, RADIO_FREQ, RADIO_MISC, ROLE_SHOW};
        let setting = if self.auto_role { ROLE_AUTO as u32 } else { self.router.role.as_u8() as u32 };
        ROLE_SHOW.store(setting | (self.router.role.as_u8() as u32) << 8, Relaxed);
        let r = &self.radio;
        RADIO_FREQ.store(r.freq_hz, Relaxed);
        RADIO_BW.store(r.bw_hz, Relaxed);
        let duty = (r.duty_permille as u32).min(255);
        RADIO_MISC.store(r.sf as u32 | (r.cr as u32) << 8 | (r.tx_power_dbm as u8 as u32) << 16 | duty << 24, Relaxed);
        NODE_NAME.lock(|n| {
            let mut n = n.borrow_mut();
            n.clear();
            let _ = n.push_str(core::str::from_utf8(&self.ext.name).unwrap_or(""));
        });
        let now = now_ms();
        NEIGHBORS_SHOW.lock(|v| {
            let mut v = v.borrow_mut();
            v.clear();
            for nb in self.router.neighbors.sorted().iter().take(4) {
                let id = match nb.addr {
                    Some(a) => u32::from_be_bytes([a.0[0], a.0[1], a.0[2], a.0[3]]),
                    None => nb.id as u32,
                };
                let age = (now.saturating_sub(nb.last_ms) / 1000) as u32;
                let _ = v.push((id, nb.rssi, nb.snr, age));
            }
        });
    }

    /// A command from the display's settings page.
    fn on_display_cmd(&mut self, cmd: u8) {
        use crate::bus::{DCMD_ANNOUNCE, DCMD_ROLE};
        match cmd {
            c if c >= DCMD_ROLE && c <= DCMD_ROLE + ROLE_AUTO => match self.set_role(c - DCMD_ROLE) {
                Ok(msg) => log(msg),
                Err(e) => log(e),
            },
            DCMD_ANNOUNCE if !self.modem && !self.acting_modem() => {
                self.announce();
                log("Announce sent (from the display)");
            }
            _ => {}
        }
        self.update_display_info();
    }

    fn on_timer(&mut self) {
        if DISPLAY {
            self.update_display_info();
        }
        self.radio_trial_tick();
        if core::mem::take(&mut self.open_pending_due) {
            self.open_pending();
        }
        if self.rec.deadline().is_some() {
            self.rec_tick();
        }
        // The phone that used us as its LoRa modem over Bluetooth is gone:
        // route on our own again.
        if crate::bus::BLE_LOST.swap(false, Relaxed) && self.modem && !self.wifi_modem() {
            self.set_modem(false, &[]);
            log("Bluetooth client gone: an ordinary node again (not a modem)");
        }
        // The computer that used us as its LoRa modem over USB has gone silent (a host asks every 10 s):
        // back to the saved role. It is the host's modem again as soon as the host is back.
        if self.modem && !self.wifi_modem() && usb_host_gone() {
            self.set_modem(false, &[]);
            log("USB host silent: an ordinary node again (not a modem)");
        }
        if self.wifi_modem() {
            self.modem_fallback_step();
        }
        if self.host_routes() {
            // The host routes: only our counters, power and updates here.
            if self.acting_modem() {
                self.push_net_stats();
            } else {
                // A USB or Bluetooth modem still runs its sensor setup (readings, rules, outputs); nothing is sent.
                self.sensor_tick();
            }
            self.power_tick();
            self.ota_timer();
            self.next_mobile_check = Instant::now() + Duration::from_secs(5);
            return;
        }
        if self.sensor.sleeping {
            self.power_tick();
            self.sensor_tick();
            return;
        }
        self.hold_direct_step();
        let actions = self.router.tick(now_ms());
        self.apply(actions);
        self.file_tick();
        self.power_tick();
        self.sensor_tick();
        self.check_settled();
        if Instant::now() >= self.next_mobile_check {
            self.next_mobile_check = Instant::now() + Duration::from_secs(15);
            self.mobile_step();
            // A GPS board that has moved asks who is in reach there.
            if let Some((lat, lon)) = crate::gps::fix()
                && !self.modem
                && !self.acting_modem()
                && self.move_trigger.due(lat, lon, now_ms())
            {
                let actions = self.router.scan(now_ms());
                self.apply(actions);
            }
            self.mail_step();
            self.mailkey_step();
            if let Some(a) = self.await_key.first().map(|e| e.1) {
                // Also expires messages whose key never came.
                self.release_await_key_expired(a);
            }
        }
        // Nodes without coverage choose among the bridges they hear, so a new
        // bridge announces itself soon.
        let bridge = self.router.is_edge_bridge(now_ms());
        if bridge && !self.was_bridge {
            let soon = Instant::now() + Duration::from_millis(5_000 + self.rng.next_u64() % 30_000);
            self.next_announce = self.next_announce.min(soon);
        }
        self.was_bridge = bridge;
        if self.auto_role && Instant::now() >= self.next_auto_check {
            self.next_auto_check = Instant::now() + Duration::from_secs(15);
            self.auto_role_step();
        }
        if Instant::now() >= self.next_announce {
            self.announce();
            self.announced = true;
            let every = if self.announce_settled {
                self.radio.announce_interval_s(self.router.role.forwards())
            } else {
                RadioConfig::BOOT_ANNOUNCE_S
            };
            self.next_announce = Instant::now() + self.jittered(every);
        }
        self.ota_timer();
    }

    /// Wi-Fi modem: the host gets our counters every 30 s, as over USB.
    fn push_net_stats(&mut self) {
        if Instant::now() < self.next_net_stats {
            return;
        }
        self.next_net_stats = Instant::now() + Duration::from_secs(30);
        let frames = [Event::Stats { items: self.stats() }.encode(), Event::Stats { items: self.more_stats() }.encode(), Event::Radio(self.radio).encode()];
        for f in frames {
            if let Ok(v) = heapless::Vec::from_slice(&f[2..]) {
                let _ = crate::bus::NET_STATS.try_send(v);
            }
        }
    }

    fn transmit(&self, packet: Pkt, delay_ms: u32, id: u64) {
        // The backbone link gets every packet at once; flood delays and
        // cancellation only matter on the shared radio channel.
        #[cfg(feature = "wifi")]
        {
            let linked = crate::bus::WIFI_STATE.load(Relaxed) == maarse_core::companion::wifi_state::LINKED as u32;
            // A scan is for radios in direct reach: never over the backbone.
            if !self.wifi_modem() && linked && !maarse_core::scan::is_scan(&packet) {
                let _ = crate::bus::NET_TX.try_send((packet.clone(), 0));
            }
        }
        let job = TxReq {
            packet,
            delay_ms,
            id,
        };
        if RADIO_TX.try_send(job).is_err() {
            RSTATS.dropped.fetch_add(1, Relaxed);
        }
    }

    fn announce(&mut self) {
        let ts = self.unix_now().unwrap_or((now_ms() / 1000) as u32);
        let app = self.app_data();
        let Some(payload) = self.identity.announce(ts, &app) else {
            return;
        };
        // The stamp is computed in the background by `run` (see `stamp_step`). A new
        // announce replaces one that is not finished yet.
        if let Some(search) = StampSearch::new(PacketType::Announce, &self.addr, &payload) {
            self.stamping = Some((payload, search));
        }
    }

    fn apply(&mut self, actions: maarse_core::router::Actions) {
        for a in actions {
            match a {
                Action::Transmit {
                    packet,
                    delay_ms,
                    id,
                } => self.transmit(packet, delay_ms, id),
                Action::Cancel { id } => {
                    let _ = RADIO_CANCEL.try_send(id);
                }
                Action::Deliver {
                    ptype,
                    dest,
                    payload,
                    hops,
                    region,
                } => self.on_deliver_in(ptype, dest, &payload, hops, region),
                Action::RouteLearned { dest, hops } => {
                    emit(&Event::RouteLearned { dest, hops });
                    self.flush_mail(dest);
                }
                Action::CarryAcked { msg_id } => {
                    // Handled like an acknowledgement, but the app is told
                    // "carried" (only relays carry, see `apply_role`).
                    let msg_id = self.posted.iter().find(|e| e.receipt == msg_id).map_or(msg_id, |e| e.msg_id);
                    self.confirm_chain(msg_id);
                    if let Some(id) = self.mail_inflight.remove(&msg_id) {
                        self.settings.mail_remove(id);
                        self.mail_delivered += 1;
                    } else if !self.file_on_ack(msg_id) && !self.probe_acked(msg_id) && !self.mailkeys.acked(msg_id) {
                        self.forget_sent(msg_id);
                        emit(&Event::CarryAcked { msg_id });
                    }
                }
                Action::SignedAck { .. } => {}
                Action::ScanAnswer { from, role, snr_db, up_snr_db, moving } => {
                    let rssi = self.router.neighbors.get(from.path_id()).map_or(0, |n| n.rssi);
                    emit(&Event::ScanAnswer { addr: from, role: role.as_u8(), snr: snr_db, rssi, up_snr: up_snr_db.unwrap_or(NO_UP_SNR), moving });
                    // A person who scans wants names: ask for those we miss.
                    if self.client_scan.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) && self.known.get(&from).is_none() {
                        self.ask_key(from);
                    }
                }
                Action::Acked { msg_id } => {
                    // The post office's copy, sent by us when we found the recipient.
                    let msg_id = self.posted.iter().find(|e| e.receipt == msg_id).map_or(msg_id, |e| e.msg_id);
                    self.confirm_chain(msg_id);
                    self.sensor_on_ack(msg_id);
                    self.forget_sent(msg_id);
                    if let Some(id) = self.mail_inflight.remove(&msg_id) {
                        self.settings.mail_remove(id);
                        self.mail_delivered += 1;
                    } else if !self.post_office_has(msg_id) && !self.file_on_ack(msg_id) && !self.probe_acked(msg_id) && !self.mailkeys.acked(msg_id) {
                        self.emit_info();
                        emit(&Event::Acked { msg_id });
                    }
                }
            }
        }
    }

    fn ota_timer(&mut self) {
        if let Some(admin) = self.ota.switching_for() {
            self.ota_store(Some(admin));
        }
        if let Some(e) = self.ota.on_timer(self.settings.ota()) {
            log(e);
        }
        // An answer that waited, or the report after an update (counter 0).
        if let Some((to, counter, ev)) = self.ota.take_remote_reply().or_else(|| self.ota_report()) {
            let f = ev.encode();
            let _ = self.send_plain(to, &content::control(content::CONTROL_REPLY, counter, &f[2..]));
        }
    }

    // ---------- radio ----------

    /// The report that is due after an update, if its receiver is still an
    /// administrator. It starts a new encryption session, so that the
    /// administrator's next command can be read at once.
    fn ota_report(&mut self) -> Option<(Address, u32, Event)> {
        let (to, ev) = self.ota.take_report()?;
        if self.host_routes() || (!self.admins.contains(&to) && self.sensor.owner_person(&to).is_none()) {
            return None;
        }
        self.mark_fs(to);
        Some((to, 0, ev))
    }

    /// A packet from the Wi-Fi backbone link. TCP is treated as a perfect
    /// link, as maarse-host does.
    fn on_net(&mut self, pkt: Pkt) {
        if self.wifi_modem() {
            // From the host: send it over LoRa as it is.
            let _ = RADIO_TX.try_send(TxReq { packet: pkt, delay_ms: 0, id: 0 });
            return;
        }
        if self.modem || maarse_core::scan::is_scan(&pkt) {
            return;
        }
        let actions = self.router.on_receive(&pkt, NET_SNR, now_ms());
        self.router.info.via = maarse_core::router::VIA_INTERNET;
        self.apply(actions);
        self.router.info.known = false;
    }

    /// The button asks to switch between Bluetooth and Wi-Fi: flip the saved
    /// mode and restart (only one radio runs at a time).
    fn toggle_radio(&mut self) {
        use crate::bus::{NOTE_ONE_RADIO, NOTE_TO_BLE, NOTE_TO_WIFI, NOTE_WIFI_NOT_SET_UP, note};
        if !crate::bus::WIFI_SUPPORTED.load(Relaxed) {
            note(NOTE_ONE_RADIO, 4);
            return;
        }
        let mut w = self.settings.load_wifi();
        if !w.enabled && (w.ssid.is_empty() || w.peer.is_empty()) {
            note(NOTE_WIFI_NOT_SET_UP, 5);
            log("Wi-Fi is not set up; set it up over USB first");
            return;
        }
        w.enabled = !w.enabled;
        self.settings.save_wifi(&w);
        note(if w.enabled { NOTE_TO_WIFI } else { NOTE_TO_BLE }, 5);
        log(if w.enabled { "Button: switching to Wi-Fi" } else { "Button: switching to Bluetooth" });
        let ev = self.wifi_event();
        emit(&ev);
        crate::bus::RESTART.signal(());
    }

    fn wifi_event(&mut self) -> Event {
        let w = self.settings.load_wifi();
        let ip = crate::bus::WIFI_IP.load(Relaxed).to_be_bytes();
        Event::Wifi {
            enabled: w.enabled,
            modem: w.modem,
            state: crate::bus::WIFI_STATE.load(Relaxed) as u8,
            ip,
            ssid: w.ssid,
            peer: w.peer,
        }
    }

    fn on_radio(&mut self, pkt: Pkt, snr: i8) {
        if self.acting_modem() {
            // To the host over Wi-Fi; dropped while the link is down.
            #[cfg(feature = "wifi")]
            if wifi_is(maarse_core::companion::wifi_state::LINKED) {
                let _ = crate::bus::NET_TX.try_send((pkt, snr));
            }
            return;
        }
        if self.modem {
            let mut f = maarse_core::companion::FrameBuf::new();
            let len = (pkt.len() + 2) as u16;
            let _ = f.extend_from_slice(&len.to_le_bytes());
            let _ = f.push(0xC0);
            let _ = f.push(snr as u8);
            let _ = f.extend_from_slice(&pkt);
            // The host may be on USB or (the phone node) on Bluetooth.
            if crate::bus::BLE_CONNECTED.load(Relaxed) {
                let _ = crate::bus::BLE_OUT.try_send(f.clone());
            }
            let _ = USB_OUT.try_send(f);
            return;
        }
        self.router.rx_rssi = RSTATS.last_rssi.load(Relaxed) as i16;
        let bad = self.router.stats.bad_stamps;
        let actions = self.router.on_receive(&pkt, snr, now_ms());
        if self.router.stats.bad_stamps != bad {
            log_bad_stamp(&pkt, snr);
        }
        // After apply: an announce's role field reaches the router there.
        self.apply(actions);
        self.router.info.known = false;
        self.check_settled();
    }

    /// Once a repeater or anchor is in range after the start, announce at the
    /// long interval from then on.
    fn check_settled(&mut self) {
        let choice = self.router.chosen_bridge(now_ms());
        if !self.announce_settled && (self.router.hears_repeater(now_ms()) || choice.is_some()) {
            self.announce_settled = true;
            if self.announced {
                self.reschedule_announce();
            }
            log(if choice.is_some() {
                "An edge bridge connects us to the network: announcing at the long interval from now on"
            } else {
                "A repeater is in range: announcing at the long interval from now on"
            });
        }
        if choice != self.told_choice {
            // The chosen bridge learns from our announce that it is needed.
            self.told_choice = choice;
            if self.announced {
                let soon = Instant::now() + Duration::from_millis(5000 + self.rng.next_u64() % 30_000);
                self.next_announce = self.next_announce.min(soon);
            }
        }
    }

    fn on_deliver(&mut self, ptype: PacketType, dest: Address, payload: &[u8], hops: u8) {
        self.on_deliver_in(ptype, dest, payload, hops, 0);
    }

    /// `region`: the region the packet was sent to (0 = none).
    fn on_deliver_in(&mut self, ptype: PacketType, dest: Address, payload: &[u8], hops: u8, region: u16) {
        match ptype {
            PacketType::KeyRequest if dest == self.addr => {
                // Someone needs our key: announce soon (at most every 30 s).
                if self.key_answered.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
                    self.key_answered = Some(Instant::now());
                    let soon = Instant::now() + Duration::from_millis(500 + self.rng.next_u64() % 2500);
                    self.next_announce = self.next_announce.min(soon);
                    log("Asked for our key: announcing");
                }
            }
            PacketType::Announce if dest != self.addr => {
                if let Ok(a) = verify_announce(&dest, payload) {
                    let previous = self.known.get(&dest);
                    if previous.is_some_and(|(_, timestamp)| *timestamp > a.timestamp) {
                        return;
                    }
                    let new = previous.is_none();
                    if self.known.insert(dest, (a.identity, a.timestamp)).is_err() {
                        // Full: forget the oldest contact that is not pinned
                        // (strangers go first; the people we talk to stay).
                        let pinned = &self.pinned;
                        if let Some(k) = self.known.keys().find(|k| !pinned.contains(k)).copied() {
                            self.known.remove(&k);
                        }
                        let _ = self.known.insert(dest, (a.identity, a.timestamp));
                    }
                    if new && !self.pending_rx.is_empty() {
                        log("New contact: kept messages will be opened");
                        self.open_pending_due = true;
                    }
                    self.release_await_key(dest);
                    if ratchet::announces_fs(a.app_data) {
                        self.mark_fs(dest);
                    }
                    // An announce can mean a restart: the next message to it goes in the long form.
                    if let Some(s) = ratchet::SessionStore::get_mut(&mut self.sessions, &dest) {
                        s.force_full();
                    }
                    self.on_app_data(dest, hops, a.app_data);
                    crate::bus::KNOWN_NODES.store(self.known.len() as u32, Relaxed);
                    emit(&Event::Heard { addr: dest, hops, identity: Some(a.identity.to_bytes()) });
                    self.flush_mail(dest);
                }
            }
            PacketType::Data => {
                self.on_data(payload, hops);
            }
            PacketType::Fragment => self.file_chunk(payload),
            PacketType::Probe => self.on_trace(dest, payload),
            PacketType::Deposit => {
                // We are a post office for someone else. Radio nodes do not
                // offer it (mail class 0: hosts keep mail, repeaters only
                // carry it), but a STORE sent to us is kept in the small
                // flash mailbox, and SYNC delivers it.
                use maarse_core::mail::{self, Deposit};
                match Deposit::parse(payload) {
                    Some(d) if d.op == mail::OP_STORE => {
                        // Acknowledged only if it is in the mailbox.
                        let stored = self.settings.mail_add(&d.recipient, d.body).is_some();
                        self.answer_stores(stored);
                        if stored {
                            self.flush_mail(d.recipient);
                        } else {
                            log("The mailbox is full");
                        }
                    }
                    Some(d) if d.op == mail::OP_SYNC => self.flush_mail(d.recipient),
                    Some(d) if d.op == mail::OP_BUNDLE && d.recipient == self.addr => {
                        // Several messages for us in one packet.
                        let items: heapless::Vec<heapless::Vec<u8, 255>, 4> =
                            d.bundle().filter_map(|m| heapless::Vec::from_slice(m).ok()).take(4).collect();
                        let mut kept = true;
                        self.router.info.via = maarse_core::router::VIA_POST_OFFICE;
                        for m in items {
                            // Mail from a post office: the sender gets a receipt once it opens.
                            if self.receipt_wanted.is_full() {
                                self.receipt_wanted.remove(0);
                            }
                            let _ = self.receipt_wanted.push(mail::receipt_id(&self.addr, &m));
                            kept &= self.on_data(&m, hops);
                        }
                        self.answer_bundles(kept);
                    }
                    // A recipient says it got mail we deposited: the same as an ack.
                    Some(d) if d.op == mail::OP_RECEIPT && d.recipient == self.addr => {
                        // A receipt is the message's ID, followed by the
                        // proof from a recipient that has one.
                        let words: heapless::Vec<u64, 8> = d.receipts().take(8).collect();
                        for (i, id) in words.iter().enumerate() {
                            if let Some(msg_id) = self.receipt_for(*id, words.get(i + 1).copied()) {
                                self.router.info = maarse_core::router::MsgInfo { known: true, via: maarse_core::router::VIA_POST_OFFICE, ..Default::default() };
                                self.forget_sent(msg_id);
                                self.sensor_on_ack(msg_id);
                                self.emit_info();
                                emit(&Event::Acked { msg_id });
                            }
                        }
                    }
                    Some(_) => {}
                    None => {
                        // Older senders: recipient | sealed.
                        if let Some(recipient) = Address::from_slice(payload) {
                            if self.settings.mail_add(&recipient, &payload[16..]).is_some() {
                                self.flush_mail(recipient);
                            } else {
                                log("The mailbox is full");
                            }
                        }
                    }
                }
            }
            PacketType::Channel => {
                let Some((_, key, _)) = self.channels.iter().find(|(a, _, _)| *a == dest) else {
                    return;
                };
                let mut out = [0u8; 256];
                if let Ok((from, n)) = seal::open_channel(key, payload, &mut out)
                    && from != self.addr
                {
                    crate::bus::note_message(&from, &out[..n]);
                    #[cfg(feature = "tones")]
                    self.ring_message(maarse_core::tones::kind::CHANNEL, &out[..n]);
                    self.emit_info();
                    emit(&Event::ChannelReceived {
                        channel: dest,
                        from,
                        hops,
                        region,
                        text: text(&out[..n]),
                    });
                }
            }
            _ => {}
        }
    }

    // ---------- USB ----------

    /// Starts or ends modem mode. `host`: the host's address from the modem
    /// command (may be empty), shown on the display as the ID in use.
    fn set_modem(&mut self, on: bool, host: &[u8]) {
        self.modem = on;
        // A modem listens: a sleeping sensor node wakes its radio.
        if on && self.sensor.sleeping {
            self.sensor.sleeping = false;
            crate::bus::RADIO_SLEEP.signal(false);
        }
        let short = match (on, host) {
            (false, _) => 0,
            (true, [a, b, c, d, ..]) => u32::from_be_bytes([*a, *b, *c, *d]).max(1),
            (true, _) => u32::MAX,
        };
        crate::bus::MODEM_HOST_SHORT.store(short, Relaxed);
    }

    fn on_frame(&mut self, frame: Frame) {
        match frame.first() {
            Some(0x41) => {
                // A fresh modem command wins over a "Bluetooth client gone"
                // left from before a quick reconnect (on_timer may not have
                // run yet; it would end modem mode right after this).
                crate::bus::BLE_LOST.store(false, Relaxed);
                self.set_modem(true, &frame[1..]);
                return;
            }
            Some(0x40) => {
                if let Ok(pkt) = Pkt::from_slice(&frame[1..]) {
                    self.transmit(pkt, 0, 0);
                }
                return;
            }
            _ => {}
        }
        let Ok(cmd) = Command::decode(&frame) else {
            return err(0, error_code::BAD_FRAME, "invalid frame");
        };
        // The radio's name, GPS details and spectrum sweeps are answered without leaving modem mode.
        match cmd {
            // A host asks for the name every few seconds while it uses the radio as its modem.
            Command::GetName => {
                emit(&Event::Name { name: text(&self.ext.name) });
                return;
            }
            Command::GetGps => {
                if crate::gps::HAS_MODULE.load(Relaxed) {
                    emit(&Event::Gps { data: crate::gps::info(Instant::now().as_secs() as u32).to_bytes() });
                }
                return;
            }
            Command::Sweep { start_khz, step_khz, count, sweeps } => {
                crate::bus::SWEEP.signal(crate::bus::SweepReq { start_khz, step_khz, count, sweeps });
                return;
            }
            Command::SweepRecStart { start_khz, step_khz, duration_s, interval_ds, thr_db } => {
                let ev = self.rec_start(None, 0, start_khz, step_khz, duration_s, interval_ds, thr_db);
                emit(&ev);
                return;
            }
            Command::SweepRecStop => {
                let ev = self.rec_stop();
                emit(&ev);
                return;
            }
            Command::SweepRecStatus => {
                emit(&self.rec_status());
                return;
            }
            // Radios without a buzzer stay silent about tones.
            Command::GetTones | Command::SetTone { .. } | Command::SetToneKinds { .. } | Command::PlayTone { .. } => {
                #[cfg(feature = "tones")]
                self.tone_command(&cmd);
                return;
            }
            _ => {}
        }
        let Some(cmd) = self.ext_command(cmd).and_then(|c| self.power_command(c)).and_then(|c| self.sensor_command(c)) else {
            self.set_modem(false, &[]);
            return;
        };
        // Status and radio settings may be fetched without leaving modem mode; so
        // may a modem send a fast update.
        if !matches!(
            cmd,
            Command::FastOtaSend { .. } | Command::FastOtaBlock { .. } | Command::OtaStatus | Command::GetStats | Command::GetStatsKeys { .. } | Command::GetRadio | Command::SetRadio(_) | Command::SetRadioTrial { .. } | Command::ConfirmRadio | Command::SetRole { .. }
        ) {
            self.set_modem(false, &[]);
        }
        match cmd {
            Command::FastOtaStart { .. } => {
                if let Some(ev) = self.ota.fast_start(self.settings.ota(), &cmd, None, self.radio.tx_power_dbm) {
                    emit(&ev);
                }
            }
            Command::FastOtaSend { .. } => {
                if let Some(ev) = self.ota.fast_send(self.settings.ota(), &cmd, self.radio.tx_power_dbm) {
                    emit(&ev);
                }
            }
            Command::FastOtaBlock { .. } => self.ota.fast_data(&cmd),
            Command::GetStats => {
                emit(&Event::Stats { items: self.stats() });
                emit(&Event::Stats { items: self.more_stats() });
                emit(&Event::Stats { items: self.local_stats() });
            }
            Command::GetStatsKeys { keys } => emit(&Event::Stats { items: self.stats_for(&keys, true) }),
            Command::GetRadio => emit(&Event::Radio(self.radio)),
            // Over USB or Bluetooth the person is at the device: applied and saved at once. A trial
            // length is for remote changes only.
            Command::SetRadio(cfg) | Command::SetRadioTrial { cfg, .. } => match cfg.validate() {
                Ok(()) => {
                    self.radio_trial.clear();
                    self.use_radio(cfg, true);
                    emit(&Event::Radio(cfg));
                    log("Radio settings saved");
                }
                Err(e) => err(0, error_code::BAD_FRAME, e),
            },
            Command::ConfirmRadio => {
                self.confirm_radio();
                emit(&Event::Radio(self.radio));
            }
            Command::SetRole { role } => match self.set_role(role) {
                Ok(name) => {
                    emit(&Event::Stats { items: self.stats() });
                    emit(&Event::Stats { items: self.more_stats() });
                    log(name);
                }
                Err(e) => err(0, error_code::BAD_FRAME, e),
            },
            Command::GetInfo => {
                emit(&Event::Info {
                    addr: self.addr,
                    repeater: self.router.role.forwards(),
                    version: PROTOCOL_VERSION,
                    max_text: (MAX_FS_TEXT - 1) as u8,
                    max_file: maarse_crypto::files::MAX_FILE as u32,
                    identity: Some(self.identity.public().to_bytes()),
                });
                for (ch, _, name) in &self.channels {
                    emit(&Event::ChannelJoined {
                        channel: *ch,
                        name: text(name.as_bytes()),
                    });
                }
                for (a, (id, _)) in self.known.iter() {
                    emit(&Event::Heard { addr: *a, hops: 0, identity: Some(id.to_bytes()) });
                }
                if !self.radio_ok {
                    log("The radio does not answer - check the board choice");
                }
                self.file_client_connected();
            }
            Command::AnnounceNow => {
                self.announce();
                log("The announce is sent when the proof of work has been computed");
            }
            Command::JoinChannel { name } => {
                let name = core::str::from_utf8(&name).unwrap_or("");
                self.join(name);
            }
            Command::JoinPrivateChannel { key, name } => {
                let name = core::str::from_utf8(&name).unwrap_or("");
                self.join_private(name, key);
            }
            Command::SendDirect {
                req,
                dest,
                text: msg,
            } => self.send_content(req, dest, &content::text(&msg)),
            Command::SendCall { .. } => err(0, error_code::NOT_OVER_TCP, "Calls need maarse-host (TCP)"),
            // Linked devices are built in maarse-host first.
            Command::LinkDevice { req, .. } | Command::PersonSetup { req, .. } => {
                err(req, error_code::NOT_OVER_TCP, "Linked devices need maarse-host (phone as node or a PC)")
            }
            Command::GetPerson => err(0, error_code::NOT_OVER_TCP, "Linked devices need maarse-host"),
            Command::CancelFile { file_id } => self.file_stop(file_id),
            Command::AcceptFile { file_id } => self.file_accept(file_id),
            Command::SetFriends { first, addrs } => self.set_friends(first, &addrs),
            // Handled by `sensor_command` before this match.
            Command::Sensor { .. } => {}
            Command::Group { req, .. } => err(req, error_code::NOT_OVER_TCP, "Groups with members need the phone or maarse-host as the node"),
            Command::SendAlert { req, .. } => err(req, error_code::NOT_OVER_TCP, "Alerts are issued by maarse-host with an issuer key"),
            Command::RequestPage { req, dest, path } => match content::page_request(&path) {
                Some(plain) => self.send_content(req, dest, &plain),
                None => err(req, error_code::TOO_LARGE, "Invalid path"),
            },
            Command::PostBoard { req, dest, path, text } => match content::board_post(&path, &text) {
                Some(plain) => self.send_content(req, dest, &plain),
                None => err(req, error_code::TOO_LARGE, "Invalid path or note too long"),
            },
            Command::SendChannel {
                req,
                channel,
                text: msg,
            } => {
                let Some((_, key, nm)) = self.channels.iter().find(|(a, _, _)| *a == channel) else {
                    return err(req, error_code::NOT_IN_CHANNEL, "Not a member of the channel");
                };
                let key = *key;
                let region = maarse_core::region::region_id(maarse_core::region::split_channel(nm).1);
                let mut nonce = [0u8; 8];
                self.rng.fill_bytes(&mut nonce);
                let mut ct = [0u8; 255];
                let res = seal::seal_channel(&key, &self.addr, nonce, &msg, &mut ct)
                    .ok()
                    .and_then(|n| self.router.send_channel_in(channel, region, &ct[..n]).ok());
                match res {
                    Some(actions) => {
                        emit(&Event::Sent { req, msg_id: 0 });
                        self.apply(actions);
                    }
                    None => err(req, error_code::TOO_LARGE, "The message is too long"),
                }
            }
            Command::Remote { req, dest, frame } => {
                if !matches!(
                    Command::decode(&frame),
                    Ok(Command::GetStats
                        | Command::GetStatsKeys { .. }
                        | Command::GetRadio
                        | Command::SetRadio(_)
                        | Command::SetRadioTrial { .. }
                        | Command::ConfirmRadio
                        | Command::SetBlePin { .. }
                        | Command::GetBlePin
                        | Command::SetBleName { .. }
                        | Command::GetBleName
                        | Command::SetName { .. }
                        | Command::GetName
                        | Command::SetRegions { .. }
                        | Command::GetRegions
                        | Command::SetSharing(_)
                        | Command::GetSharing
                        | Command::SetSite(_)
                        | Command::GetSite
                        | Command::GetNeighbors
                        | Command::SetRole { .. }
                        | Command::OtaBegin { .. }
                        | Command::OtaChunk { .. }
                        | Command::OtaEnd { .. }
                        | Command::OtaStatus
                        | Command::OtaConfirm { .. }
                        | Command::FastOtaStart { .. }
                        | Command::Sensor { .. }
                        | Command::SweepRecStart { .. }
                        | Command::SweepRecStop
                        | Command::SweepRecStatus)
                ) {
                    return err(req, error_code::BAD_FRAME, "Only status, radio, neighbours, role, Bluetooth code, firmware, sensors and spectrum recordings can be controlled remotely");
                }
                let Some(now) = self.unix_now() else {
                    return err(req, error_code::BAD_FRAME, "The clock is not set (connect again)");
                };
                // Must increase strictly: firmware chunks can come several per second.
                let counter = now.max(self.last_control.wrapping_add(1));
                self.last_control = counter;
                let plain = content::control(content::CONTROL, counter, &frame);
                match self.send_plain(dest, &plain) {
                    Ok(msg_id) => emit(&Event::Sent { req, msg_id }),
                    Err(e) => err(req, error_code::UNKNOWN_DEST, e),
                }
            }
            Command::SetAdmins { admins } => {
                self.admins = admins;
                self.settings.save_admins(&self.admins);
                self.control_limits.retain(|(admin, _)| self.admins.contains(admin) || self.sensor.is_owner_person(admin));
                // Counters that cannot be read (left over from another firmware) block remote changes. Whoever sets
                // the administrators here at the node may start them afresh.
                if !self.control_counters_ready && self.settings.save_control_limits(&[]) {
                    self.control_limits.clear();
                    self.control_counters_ready = true;
                    log("Unreadable remote command counters were cleared");
                }
                let mut i = self.control_seen.len();
                while i > 0 {
                    i -= 1;
                    if let Some(admin) = self.control_seen.keys().nth(i).copied()
                        && !self.admins.contains(&admin)
                        && !self.sensor.is_owner_person(&admin)
                    {
                        self.control_seen.remove(&admin);
                    }
                }
                emit(&Event::Admins { admins: self.admins.clone() });
            }
            Command::GetAdmins => emit(&Event::Admins { admins: self.admins.clone() }),
            Command::SetRegions { strict, names } => {
                let names = RegionNames::from_slice(&names[..names.len().min(120)]).unwrap_or_default();
                self.apply_regions(strict, names);
                self.settings.save_regions(strict, &self.region_names);
                emit(&self.regions_event());
                log("Regions saved");
            }
            Command::GetRegions => emit(&self.regions_event()),
            Command::GetWifi => {
                let ev = self.wifi_event();
                emit(&ev);
            }
            Command::SetBlePin { pin } => match self.set_ble_code(pin) {
                Ok(()) => emit(&Event::BlePin { own: true }),
                Err(e) => err(0, error_code::BAD_FRAME, e),
            },
            Command::GetBlePin => emit(&Event::BlePin { own: crate::bus::ble_pin_is_own() }),
            Command::SetBleName { name } => match self.set_ble_name(&name) {
                Ok(n) => emit(&Event::BleName { name: n }),
                Err(e) => err(0, error_code::BAD_FRAME, e),
            },
            Command::GetBleName => emit(&Event::BleName { name: self.ble_name_text() }),
            Command::SetModemKey { passphrase } => {
                if !WIFI || !crate::bus::WIFI_SUPPORTED.load(Relaxed) {
                    return err(0, error_code::BAD_FRAME, "This board has no Wi-Fi");
                }
                let key = (!passphrase.is_empty()).then(|| maarse_core::modemauth::key(&passphrase));
                self.settings.save_modem_key(key);
                log(if key.is_some() { "Modem key saved; used after the next restart" } else { "Modem key removed" });
            }
            Command::SetWifi(w) => {
                if !WIFI || !crate::bus::WIFI_SUPPORTED.load(Relaxed) {
                    return err(0, error_code::BAD_FRAME, "This board has no Wi-Fi");
                }
                // An empty password for the same network keeps the saved one,
                // so the host can be changed without typing it again.
                let mut w = w;
                let old = self.settings.load_wifi();
                if w.password.is_empty() && w.ssid == old.ssid {
                    w.password = old.password;
                }
                self.settings.save_wifi(&w);
                let ev = self.wifi_event();
                emit(&ev);
                log("Wi-Fi saved; restarting to apply");
                crate::bus::RESTART.signal(());
            }
            // Only the host knows the route well enough to answer; the client falls
            // back to `Info.max_file` (8 KB on firmware).
            Command::GetFileLimit { .. } => err(0, error_code::BAD_FRAME, "unknown command"),
            Command::SetTime { unix } => {
                self.boot_unix = Some(unix.saturating_sub(self.started.elapsed().as_secs() as u32));
                // Stratum 1: passed on to neighbours in our hellos.
                self.router.clock.set(unix, now_ms(), 1);
            }
            Command::OtaBegin { .. } | Command::OtaChunk { .. } | Command::OtaEnd { .. } | Command::OtaStatus | Command::OtaConfirm { .. } => {
                let ev = self.ota.handle(self.settings.ota(), &cmd, false);
                self.ota_remember();
                emit(&ev);
                // `OtaStatus` also says which board this is, so a host picks the right image.
                let info = if matches!(cmd, Command::OtaStatus) { self.ota.info() } else { None };
                if let Some(i) = &info {
                    emit(i);
                }
                // A host on the Wi-Fi link updates the node too (see esp/src/wifi.rs).
                #[cfg(feature = "wifi")]
                if wifi_is(maarse_core::companion::wifi_state::LINKED) {
                    let _ = crate::bus::NET_EVT.try_send(ev.encode());
                    if let Some(i) = &info {
                        let _ = crate::bus::NET_EVT.try_send(i.encode());
                    }
                }
            }
            // Handled in node/ext.rs.
            Command::TraceRoute { .. }
            | Command::GetNeighbors
            | Command::Scan { .. }
            | Command::SetSharing(_)
            | Command::GetSharing
            | Command::SetName { .. }
            | Command::GetName
            | Command::SetSite(_)
            | Command::GetSite
            | Command::GetPower
            | Command::GetGps
            | Command::Sweep { .. }
            | Command::SweepRecStart { .. }
            | Command::SweepRecStop
            | Command::SweepRecStatus
            | Command::GetTones
            | Command::SetTone { .. }
            | Command::SetToneKinds { .. }
            | Command::PlayTone { .. }
            | Command::DhtCheck { .. } => {}
            Command::FileBegin { req, dest, size, mime, name } => {
                self.file_begin(req, dest, size, &mime, &name)
            }
            Command::FileData { req, offset, data } => self.file_data(req, offset, &data),
            Command::FileEnd { req } => self.file_end(req),
            Command::SetIdentity { confirm, secret } => self.set_identity(confirm, &secret),
        }
    }

    /// The proof `dest` must give for the sealed message `sealed`, if it is
    /// a node that proves delivery. Not inlined: a key exchange takes stack.
    #[inline(never)]
    fn proof_from(&self, dest: &Address, sealed: &[u8]) -> Option<Proof> {
        if self.caps.get(dest).is_none_or(|c| c & appdata::CAP_PROOF == 0) {
            return None;
        }
        self.identity.receipt_proof(&self.known.get(dest)?.0, dest, sealed)
    }

    /// Our proof to `sender` that we opened its message `sealed`.
    #[inline(never)]
    fn proof_to(&self, sender: &Address, sealed: &[u8]) -> Option<Proof> {
        self.identity.receipt_proof(&self.known.get(sender)?.0, &self.addr, sealed)
    }

    /// The message with packet ID `id` has been dealt with: the router may
    /// acknowledge it.
    fn acknowledge(&mut self, id: u64, proof: Option<Proof>) {
        let actions = self.router.acknowledge(id, proof, now_ms());
        self.apply(actions);
    }

    /// A new Bluetooth code: saved, and the paired phones are forgotten (the
    /// Bluetooth task keeps the one that changed it). Refuses the factory
    /// code. The code is never logged or sent back.
    fn set_ble_code(&mut self, pin: u32) -> Result<(), &'static str> {
        if !maarse_core::blepair::is_own_pin(pin) {
            return Err("Choose a Bluetooth code other than 123456");
        }
        self.settings.save_ble_pin(Some(pin));
        self.settings.save_ble_bonds(&Default::default());
        crate::bus::set_ble_pin(Some(pin));
        crate::bus::BLE_PIN_CHANGED.signal(());
        log("Bluetooth code saved; other phones must pair again");
        Ok(())
    }

    /// A new Bluetooth name: saved and advertised at once. Empty = the factory name.
    fn set_ble_name(&mut self, name: &[u8]) -> Result<maarse_core::companion::Text, &'static str> {
        let clean = maarse_core::blepair::clean_name(name).ok_or("A Bluetooth name uses letters, digits and common symbols only, up to 20 characters")?;
        self.settings.save_ble_name(&clean);
        crate::bus::set_ble_name(&clean);
        crate::bus::BLE_NAME_CHANGED.signal(());
        log("Bluetooth name saved");
        Ok(text(&clean))
    }

    fn ble_name_text(&self) -> maarse_core::companion::Text {
        let mut buf = [0u8; maarse_core::blepair::MAX_NAME];
        let n = crate::bus::ble_name(&mut buf);
        text(&buf[..n])
    }

    /// A phone paired with the code: remembered across restarts.
    fn keep_bond(&mut self, bond: maarse_core::blepair::Bond) {
        let mut bonds = self.settings.load_ble_bonds();
        bonds.add(bond);
        self.settings.save_ble_bonds(&bonds);
        log("Bluetooth: a phone is paired");
    }

    /// Tries to deliver mail to `recipient` (if we have any).
    fn flush_mail(&mut self, recipient: Address) {
        let mut items: heapless::Vec<(u32, heapless::Vec<u8, 255>), 4> = heapless::Vec::new();
        self.settings.mail_for(&recipient, &mut |id, sealed| {
            let _ = items.push((id, heapless::Vec::from_slice(sealed).unwrap_or_default()));
        });
        for (id, sealed) in items {
            if self.mail_inflight.values().any(|v| *v == id) {
                continue;
            }
            let mut token = [0u8; 16];
            self.rng.fill_bytes(&mut token);
            if let Ok((msg_id, actions)) = self.router.send_direct(recipient, &sealed, token, now_ms()) {
                let _ = self.mail_inflight.insert(msg_id, id);
                self.apply(actions);
            }
        }
    }

    fn unix_now(&self) -> Option<u32> {
        // Set by a phone or PC, or else learned from neighbours' hellos.
        self.boot_unix
            .map(|b| b + self.started.elapsed().as_secs() as u32)
            .or_else(|| self.router.clock.now(now_ms()).map(|(t, _)| t))
    }

    /// Encrypts with forward secrecy if the other party can, otherwise static.
    /// Encrypts and sends a direct message (text or page request).
    fn send_content(&mut self, req: u16, dest: Address, plain: &[u8]) {
        self.send_content_ret(req, dest, plain);
    }

    /// Like `send_content`; returns the message ID if the message was sent.
    fn send_content_ret(&mut self, req: u16, dest: Address, plain: &[u8]) -> Option<u64> {
        // Text is compressed for a node that says it can read it (about 40 %
        // shorter for short chat messages).
        let z;
        let plain = if self.caps.get(&dest).is_some_and(|c| c & appdata::CAP_TEXTZ != 0) {
            z = content::compress(plain);
            &z[..]
        } else {
            plain
        };
        let Some(recipient) = self.known.get(&dest).map(|(id, _)| *id) else {
            // Ask the network for the key; the message goes when it comes.
            let Ok(p) = heapless::Vec::from_slice(plain) else {
                err(req, error_code::TOO_LARGE, "The message is too long");
                return None;
            };
            if self.await_key.is_full() {
                let (r, ..) = self.await_key.remove(0);
                err(r, error_code::UNKNOWN_DEST, "The recipient's key did not come");
            }
            let _ = self.await_key.push((req, dest, p, Instant::now()));
            self.ask_key(dest);
            log("The recipient has not been heard yet: asking the network for its key");
            return None;
        };
        // Asked before sealing: a refused message uses no message key.
        if !self.router.paced_room(&dest) {
            err(req, error_code::QUEUE_FULL, "The queue is full");
            return None;
        }
        self.pin(dest);
        let mut ct = [0u8; 255];
        let Ok((n, format)) = self.seal(&recipient, plain, &mut ct) else {
            err(req, error_code::TOO_LARGE, "The message is too long");
            return None;
        };
        let mut token = [0u8; 16];
        self.rng.fill_bytes(&mut token);
        match self.router.send_paced(dest, &ct[..n], token, now_ms()) {
            Ok((msg_id, actions)) => {
                if let Some(p) = self.proof_from(&dest, &ct[..n]) {
                    self.router.expect_proof(msg_id, p);
                }
                // A person wrote it: tried for four hours.
                self.router.keep_trying(msg_id);
                self.note_chain(msg_id, dest, format);
                emit(&Event::Sent { req, msg_id });
                self.apply(actions);
                // A copy for a post office, sealed without a session (a ratchet
                // message delivered days later may not open): to the weekly
                // key of the recipient if we have it, else static.
                let mut st = [0u8; 255];
                let sealed = match self.mail_seal_to_key(&dest, plain, &mut st) {
                    Some(m) => Some(m),
                    None => ratchet::seal(&self.identity, &recipient, &mut self.sessions, false, &mut self.rng, plain, &mut st).ok().map(|(m, _)| m),
                };
                self.mailkeys.want(dest);
                if let Some(m) = sealed {
                    if self.outbox.is_full() {
                        // The oldest makes room: the sender must hear that
                        // nothing more is done for it, unless others carry it.
                        let (old, _, _, since) = self.outbox.remove(0);
                        self.cancel_offers(old);
                        self.no_copy_left(old, since);
                    }
                    let _ = self.outbox.push((msg_id, dest, heapless::Vec::from_slice(&st[..m]).unwrap_or_default(), Instant::now()));
                }
                Some(msg_id)
            }
            Err(_) => {
                err(req, error_code::QUEUE_FULL, "The queue is full");
                None
            }
        }
    }

    fn seal(
        &mut self,
        recipient: &PublicIdentity,
        plain: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, Format), CryptoError> {
        let dest = recipient.address();
        let fs_ok = self.fs_peers.contains(&dest) || self.sessions.contains(&dest);
        let compact_ok = self.caps.get(&dest).is_some_and(|c| c & appdata::CAP_COMPACT != 0);
        ratchet::seal_compact(&self.identity, recipient, &mut self.sessions, fs_ok, compact_ok, &mut self.rng, plain, out)
    }

    /// `secs` with ±10 % randomness, so nodes do not announce in step.
    fn jittered(&mut self, secs: u32) -> Duration {
        let ms = secs as u64 * 1000;
        let span = (ms / 5).max(1);
        Duration::from_millis(ms - ms / 10 + self.rng.next_u64() % span)
    }

    /// After settling or a new interval: the next announce at a random moment
    /// within the interval, so many nodes that settle together spread out.
    fn reschedule_announce(&mut self) {
        let ms = self.radio.announce_interval_s(self.router.role.forwards()) as u64 * 1000;
        let wait = ms / 10 + self.rng.next_u64() % (ms - ms / 10).max(1);
        self.next_announce = Instant::now() + Duration::from_millis(wait);
    }

    /// Opens kept messages from senders that were unknown (a new contact has
    /// just been heard). Those still unknown are kept again.
    fn open_pending(&mut self) {
        if self.pending_rx.is_empty() {
            return;
        }
        // Opened later: the details of the packet at hand are not theirs.
        self.router.info.known = false;
        let kept = core::mem::take(&mut self.pending_rx);
        log("Opening kept messages");
        let addr = self.addr;
        for (p, hops) in kept {
            self.on_deliver(PacketType::Data, addr, &p, hops);
        }
    }

    fn mark_fs(&mut self, a: Address) {
        if self.fs_peers.insert(a).is_err() {
            self.fs_peers.clear();
            let _ = self.fs_peers.insert(a);
        }
    }

    /// A new session with `peer` and an empty resync message, so the other party switches.
    // Not inlined: the inliner would put its 2 KB of locals into the frame of the receive path (ESP32 stack).
    #[inline(never)]
    fn resync(&mut self, peer: Address) {
        let Some(id) = self.known.get(&peer).map(|(id, _)| *id) else {
            // After a restart we may have forgotten the key too: ask for it, so
            // that the sender's next try starts the new session. Without this an
            // administrator could not reach a node again after it restarted.
            self.ask_key(peer);
            return;
        };
        if self.resynced.get(&peer).is_some_and(|t| t.elapsed() < RESYNC_EVERY) {
            return;
        }
        if self.resynced.insert(peer, Instant::now()).is_err() {
            self.resynced.clear();
            let _ = self.resynced.insert(peer, Instant::now());
        }
        if ratchet::reset(&self.identity, &id, &mut self.sessions, &mut self.rng).is_ok() {
            self.mark_fs(peer);
            let _ = self.send_plain(peer, &[content::RESYNC]);
        }
    }

    /// Encrypts and sends a direct message.
    fn send_plain(&mut self, dest: Address, plain: &[u8]) -> Result<u64, &'static str> {
        let Some(recipient) = self.known.get(&dest).map(|(id, _)| *id) else {
            // Remote commands come this way: ask for the key, so that the next try works.
            self.ask_key(dest);
            return Err("The recipient has not been heard yet");
        };
        let mut ct = [0u8; 255];
        let (n, format) = self.seal(&recipient, plain, &mut ct).map_err(|_| "The message is too long")?;
        let mut token = [0u8; 16];
        self.rng.fill_bytes(&mut token);
        let (msg_id, actions) = self
            .router
            .send_direct(dest, &ct[..n], token, now_ms())
            .map_err(|_| "The queue is full")?;
        if let Some(p) = self.proof_from(&dest, &ct[..n]) {
            self.router.expect_proof(msg_id, p);
        }
        self.note_chain(msg_id, dest, format);
        self.apply(actions);
        Ok(msg_id)
    }

    /// Persist a high-water mark before allowing a state-changing remote command.
    /// One flash write reserves a short range, including commands in one OTA transfer.
    fn reserve_control_counter(&mut self, from: Address, counter: u32) -> bool {
        const RESERVATION: u32 = 60;
        if !self.control_counters_ready { return false; }
        let mut updated = self.control_limits.clone();
        if let Some((_, limit)) = updated.iter_mut().find(|(admin, _)| *admin == from) {
            if counter <= *limit {
                return true;
            }
            *limit = counter.saturating_add(RESERVATION);
        } else if updated.push((from, counter.saturating_add(RESERVATION))).is_err() {
            return false;
        }
        if !self.settings.save_control_limits(&updated) {
            return false;
        }
        self.control_limits = updated;
        true
    }

    /// A control command over radio. The sender is proven by the encryption
    /// and must be on the list of administrators.
    fn on_control(&mut self, from: Address, counter: u32, frame: &[u8]) {
        let reply = |node: &mut Self, ev: Event| {
            let f = ev.encode();
            let plain = content::control(content::CONTROL_REPLY, counter, &f[2..]);
            let _ = node.send_plain(from, &plain);
        };
        let deny = |msg: &str| Event::Error { req: 0, code: error_code::BAD_FRAME, text: text(msg.as_bytes()) };
        // A device of an owner (a person) is an administrator; the counter is
        // the person's, shared by all their devices.
        log("Remote command received");
        let owner = self.sensor.owner_person(&from);
        let key = owner.unwrap_or(from);
        if owner.is_none() && !self.admins.contains(&from) {
            return reply(self, deny("You are not an administrator of this node"));
        }
        // An administrator's key is kept in flash, so that it can still reach the node after a restart.
        self.pin(from);
        // The counter (the sender's clock) must increase; if we know the time, it may
        // be at most 10 minutes from ours.
        let last = self.control_seen.get(&key).copied().unwrap_or(0);
        let fresh = self.unix_now().is_none_or(|now| counter.abs_diff(now) <= 600);
        if counter <= last || !fresh {
            // A remote command that is old or comes from a clock far from ours is dropped without a reply.
            log(if counter <= last { "Remote command ignored: its counter is not newer than the last one" } else { "Remote command ignored: the sender's clock differs from ours by more than 10 minutes" });
            return;
        }
        let command = Command::decode(frame);
        let updates_node = matches!(&command,
            Ok(Command::SetRadio(_) | Command::SetRadioTrial { .. } | Command::ConfirmRadio | Command::SetRole { .. } | Command::SetBlePin { .. } | Command::OtaBegin { .. }
                | Command::SetBleName { .. } | Command::SetName { .. } | Command::SetRegions { .. } | Command::SetSharing(_) | Command::SetSite(_)
                | Command::OtaChunk { .. } | Command::OtaEnd { .. } | Command::OtaConfirm { .. } | Command::FastOtaStart { .. }))
            || matches!(&command, Ok(Command::Sensor { op, .. })
                if matches!(*op, maarse_core::sensor::op::WRITE_RECIPE | maarse_core::sensor::op::ADD_OWNER | maarse_core::sensor::op::ADD_OWNER_PIECE | maarse_core::sensor::op::REMOVE_OWNER));
        if updates_node && !self.reserve_control_counter(key, counter) {
            return reply(self, deny("Could not reserve a persistent remote command counter: save the administrators again at the node"));
        }
        let _ = self.control_seen.insert(key, counter);
        self.ota.heard_from(from);
        match command {
            Ok(Command::GetStats) => {
                let items = self.stats();
                let more = self.more_stats();
                for chunk in items.chunks(25).chain(more.chunks(25)) {
                    reply(self, Event::Stats { items: chunk.iter().copied().collect() });
                }
            }
            Ok(Command::GetStatsKeys { keys }) => {
                // The position is never sent to a remote administrator, so no local set here.
                let items = self.stats_for(&keys, false);
                reply(self, Event::Stats { items });
            }
            Ok(Command::GetNeighbors) => {
                let ev = self.remote_neighbors();
                reply(self, ev);
            }
            Ok(Command::GetRadio) => reply(self, Event::Radio(self.radio)),
            // A remote change is only a trial: it is saved when `ConfirmRadio` comes, else the node goes back.
            Ok(Command::SetRadio(cfg)) => match cfg.validate() {
                Ok(()) => {
                    // Reply first with the old settings active, so the reply
                    // can arrive; then switch.
                    reply(self, Event::Radio(cfg));
                    self.start_radio_trial(cfg, 0);
                }
                Err(e) => reply(self, deny(e)),
            },
            Ok(Command::SetRadioTrial { cfg, minutes }) => match cfg.validate() {
                Ok(()) => {
                    reply(self, Event::Radio(cfg));
                    self.start_radio_trial(cfg, minutes);
                }
                Err(e) => reply(self, deny(e)),
            },
            Ok(Command::ConfirmRadio) => {
                self.confirm_radio();
                reply(self, Event::Radio(self.radio));
            }
            Ok(Command::SetBlePin { pin }) => match self.set_ble_code(pin) {
                Ok(()) => reply(self, Event::BlePin { own: true }),
                Err(e) => reply(self, deny(e)),
            },
            Ok(Command::GetBlePin) => reply(self, Event::BlePin { own: crate::bus::ble_pin_is_own() }),
            Ok(Command::SetBleName { name }) => match self.set_ble_name(&name) {
                Ok(n) => reply(self, Event::BleName { name: n }),
                Err(e) => reply(self, deny(e)),
            },
            Ok(Command::GetBleName) => {
                let n = self.ble_name_text();
                reply(self, Event::BleName { name: n })
            }
            // The node's own name, regions, sharing and site: everything but the radio can be managed from afar.
            Ok(Command::SetName { name }) => {
                self.ext.name = appdata::clean_name(&name).unwrap_or_default();
                self.settings.save_name(&self.ext.name);
                let n = text(&self.ext.name);
                reply(self, Event::Name { name: n });
            }
            Ok(Command::GetName) => {
                let n = text(&self.ext.name);
                reply(self, Event::Name { name: n });
            }
            Ok(Command::SetRegions { strict, names }) => {
                let names = RegionNames::from_slice(&names[..names.len().min(120)]).unwrap_or_default();
                self.apply_regions(strict, names);
                self.settings.save_regions(strict, &self.region_names);
                let ev = self.regions_event();
                reply(self, ev);
            }
            Ok(Command::GetRegions) => {
                let ev = self.regions_event();
                reply(self, ev);
            }
            Ok(Command::SetSharing(s)) => {
                self.ext.sharing = s;
                self.settings.save_sharing(&s);
                reply(self, Event::Sharing(s));
            }
            Ok(Command::GetSharing) => {
                let s = self.ext.sharing;
                reply(self, Event::Sharing(s));
            }
            Ok(Command::SetSite(site)) => {
                self.ext.site = site;
                self.settings.save_site(&self.ext.site);
                let ev = Event::Site(appdata::Site { tx_dbm: self.radio.tx_power_dbm, ..self.ext.site.clone() });
                reply(self, ev);
            }
            Ok(Command::GetSite) => {
                let ev = Event::Site(appdata::Site { tx_dbm: self.radio.tx_power_dbm, ..self.ext.site.clone() });
                reply(self, ev);
            }
            Ok(Command::SetRole { role }) => match self.set_role(role) {
                Ok(_) => {
                    let items = self.stats();
                    let more = self.more_stats();
                    for chunk in items.chunks(25).chain(more.chunks(25)) {
                        reply(self, Event::Stats { items: chunk.iter().copied().collect() });
                    }
                }
                Err(e) => reply(self, deny(e)),
            },
            Ok(Command::SweepRecStart { start_khz, step_khz, duration_s, interval_ds, thr_db }) => {
                let ev = self.rec_start(Some(from), counter, start_khz, step_khz, duration_s, interval_ds, thr_db);
                reply(self, ev);
            }
            Ok(Command::SweepRecStop) => {
                let ev = self.rec_stop();
                reply(self, ev);
            }
            Ok(Command::SweepRecStatus) => {
                let ev = self.rec_status();
                reply(self, ev);
            }
            Ok(Command::Sensor { .. }) if !SENSOR => reply(self, deny(sensor::NO_SENSORS)),
            Ok(Command::Sensor { op, data, .. }) => {
                for (ev, d) in self.sensor_exec(false, op, &data) {
                    reply(self, Event::Sensor { node: Address([0; 16]), op: ev, data: d });
                }
            }
            Ok(
                c @ (Command::OtaBegin { .. }
                | Command::OtaChunk { .. }
                | Command::OtaEnd { .. }
                | Command::OtaStatus
                | Command::OtaConfirm { .. }),
            ) => {
                let ev = self.ota.handle(self.settings.ota(), &c, true);
                if matches!(c, Command::OtaEnd { apply: true, .. }) {
                    self.ota.started_by(from);
                    self.ota_remember();
                }
                reply(self, ev);
                // The board too (the version is in the state), so that nobody has to be asked which one it is.
                if matches!(c, Command::OtaStatus)
                    && let Some(info) = self.ota.info()
                {
                    reply(self, info);
                }
            }
            Ok(c @ Command::FastOtaStart { .. }) => {
                // Accepted: the answer comes when the staging area is erased.
                if let Some(ev) = self.ota.fast_start(self.settings.ota(), &c, Some((from, counter)), self.radio.tx_power_dbm) {
                    reply(self, ev);
                }
            }
            _ => reply(self, deny("The command cannot be controlled remotely")),
        }
    }

    /// Sets the router's regions from a comma separated list of names.
    fn apply_regions(&mut self, strict: bool, names: RegionNames) {
        let s = core::str::from_utf8(&names).unwrap_or("");
        self.router.regions = maarse_core::region::parse_list(s);
        self.router.strict_region = strict;
        // Store normalised: lowercase, without spaces, at most 8.
        let mut norm = RegionNames::new();
        for n in maarse_core::region::names(s).take(maarse_core::region::MAX_REGIONS) {
            if !norm.is_empty() {
                let _ = norm.push(b',');
            }
            for c in n.chars().flat_map(char::to_lowercase) {
                let mut b = [0u8; 4];
                let _ = norm.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            }
        }
        self.region_names = norm;
    }

    fn regions_event(&self) -> Event {
        Event::Regions {
            strict: self.router.strict_region,
            names: text(&self.region_names),
        }
    }

    /// Sets the router's role. Relays (forest mode, handhelds on the move)
    /// also carry messages they cannot deliver: in the simulator, 4 copies
    /// gave +14-16 points delivered for about +10 % airtime. Repeaters and
    /// clients do not carry. Smart carry (copies only to neighbours that
    /// move, routing on arrival, no 5-minute re-route loop): in the crisis
    /// simulation the same delivery for 31 % less airtime
    fn apply_role(&mut self, role: Role) {
        self.router.set_role(role);
        self.router.carry_copies = if role == Role::Relay { RELAY_CARRY_COPIES } else { 0 };
        self.router.carry_smart = true;
    }

    /// Changes role and stores it in flash. Returns a log text.
    /// A direct message (or one taken out of a mail bundle): open, expand
    /// compressed text, and hand it to the app. `false`: it is only kept in
    /// memory (its sender is unknown), so a post office must keep its copy.
    fn on_data(&mut self, payload: &[u8], hops: u8) -> bool {
                let rid = maarse_core::mail::receipt_id(&self.addr, payload);
                if self.replayed(rid) {
                    return true;
                }
                let mut out = [0u8; 256];
                let mut weekly = false;
                let res = match self.mail_open(payload, &mut out) {
                    Some(Ok(o)) => {
                        weekly = true;
                        Ok(o)
                    }
                    // Not opened with the weekly key: the ordinary formats (a
                    // compact message starts with the same byte). A message
                    // that only the key fits, from a node we do not know,
                    // waits for its announce.
                    inbox => {
                        let known = &self.known;
                        let other = ratchet::open(
                            &self.identity,
                            payload,
                            &mut self.sessions,
                            |a| known.get(a).map(|(id, _)| *id),
                            &mut out,
                        );
                        match (other, inbox) {
                            (Err(_), Some(Err(stranger))) => Err(stranger),
                            (other, _) => other,
                        }
                    }
                };
                if let Ok(o) = &res
                    && o.format != Format::Static
                {
                    self.mark_fs(o.from);
                }
                if let Ok(o) = &res {
                    // Opened: now the sender may hear that it arrived.
                    let proof = self.proof_to(&o.from, payload);
                    self.remember(rid, proof, o.format != Format::Ratchet);
                    self.guard.opened(o.from);
                    self.mailkeys.want(o.from);
                    self.acknowledge(rid, proof);
                    // Mail from a post office: a bundle, or a form only a
                    // post office delivers (the weekly key, or a static
                    // message too long for a bundle).
                    let wanted = self.receipt_wanted.iter().position(|r| *r == rid);
                    if let Some(i) = wanted {
                        self.receipt_wanted.swap_remove(i);
                    }
                    let post = weekly || (o.format == Format::Static && payload.len() > maarse_core::mail::MAX_BUNDLED);
                    if wanted.is_some() || post {
                        // The receipt: the message's ID and the proof.
                        let mut body: heapless::Vec<u8, 16> = heapless::Vec::new();
                        let _ = body.extend_from_slice(&rid.to_le_bytes());
                        let _ = body.extend_from_slice(proof.as_ref().map_or(&[], |p| &p[..]));
                        self.send_deposit(o.from, o.from, maarse_core::mail::OP_RECEIPT, &body);
                    }
                }
                if res.is_ok() {
                    let id = maarse_core::mail::mail_id(&self.addr, payload);
                    if self.got_mail.is_full() {
                        self.got_mail.remove(0);
                    }
                    let _ = self.got_mail.push(id);
                }
                // Compressed text is expanded before anything else looks at it.
                let res = match res {
                    Ok(mut o) if out.first() == Some(&content::TEXT_Z) => {
                        if let Some(v) = content::expand(&out[..o.len]) {
                            let m = v.len().min(out.len());
                            out[..m].copy_from_slice(&v[..m]);
                            o.len = m;
                        }
                        Ok(o)
                    }
                    other => other,
                };
                match res.map(|o| (o.from, o.len)) {
                    Ok((from, n)) => match content::parse(&out[..n]) {
                        Some(Content::Resync) => log("The contact started a new encryption session"),
                        Some(Content::Text(t)) => {
                            self.pin(from);
                            crate::bus::note_message(&from, t);
                            #[cfg(feature = "tones")]
                            self.ring_message(maarse_core::tones::kind::DIRECT, t);
                            self.emit_info();
                            emit(&Event::DirectReceived {
                                from,
                                hops,
                                text: text(t),
                            })
                        }
                        Some(Content::FileOffer(offer)) => self.file_offer(from, offer),
                        Some(Content::FileRequest(id, base, count, _)) => self.file_confirmed(from, id, base, count),
                        Some(Content::FileCancel(id, by_recipient)) => self.file_cancelled(from, id, by_recipient),
                        Some(Content::Control(counter, frame)) => {
                            let mut f: heapless::Vec<u8, 256> = heapless::Vec::new();
                            let _ = f.extend_from_slice(frame);
                            self.on_control(from, counter, &f);
                        }
                        Some(Content::ControlReply(_, frame)) => {
                            emit(&Event::RemoteReply { from, frame: text(frame) })
                        }
                        Some(Content::PageRequest(_)) => log("Page request: this node has no pages"),
                        Some(Content::Person(content::person::LIST, list)) => self.sensor_person_list(list),
                        Some(Content::Person(content::person::DEVICE_INBOX, key)) => self.on_device_inbox(from, key),
                        _ => {}
                    },
                    Err(CryptoError::UnknownSender(sender)) => {
                        // Keep it until the sender's announce arrives, and
                        // ask for it. The route may confirm it now (a sender
                        // that expects a proof goes on waiting).
                        self.acknowledge(rid, None);
                        // A post office may send it again meanwhile: kept once.
                        if !self.pending_rx.iter().any(|(p, _)| p.as_slice() == payload) {
                            if self.pending_rx.is_full() {
                                self.pending_rx.remove(0);
                            }
                            if let Ok(p) = heapless::Vec::from_slice(payload) {
                                let _ = self.pending_rx.push((p, hops));
                            }
                        }
                        self.ask_key(sender);
                        log("Message from an unknown sender: kept, asking for its key");
                        return false;
                    }
                    // Only `Desync`: with no session at all there is nothing to throw away.
                    Err(CryptoError::Desync(a)) if !self.session_is_lost(a) => {}
                    Err(CryptoError::NoSession(a) | CryptoError::Desync(a)) => {
                        log("Message could not be read (the encryption session is lost)");
                        // Show it in the conversation too, so the loss is not
                        // silent, but once per new session, not once per packet.
                        if !self.resynced.get(&a).is_some_and(|t| t.elapsed() < RESYNC_EVERY) {
                            emit(&Event::DirectReceived { from: a, hops, text: text(UNREADABLE_NOTICE.as_bytes()) });
                        }
                        self.resync(a);
                    }
                    Err(CryptoError::Decrypt) => {
                        log("Message could not be read (wrong key or damaged)");
                        // A compact message from a session we do not have (we restarted?):
                        // the sender is unknown, so announce soon; the announce makes the
                        // sender switch to the long form, which starts a new session.
                        if payload.first() == Some(&ratchet::COMPACT)
                            && self.lost_session_announce.is_none_or(|t| t.elapsed() > Duration::from_secs(30))
                        {
                            self.lost_session_announce = Some(Instant::now());
                            self.next_announce = Instant::now() + Duration::from_millis(1000);
                        }
                    }
                    Err(CryptoError::Malformed) => log("Message could not be read (malformed)"),
                    Err(_) => {}
                }
                true
    }

    /// Pins a contact we write to or hear from: never evicted, kept in flash
    /// (the only contacts written there, so the flash hardly wears).
    fn pin(&mut self, a: Address) {
        if let Some(i) = self.pinned.iter().position(|p| *p == a) {
            // Used again: the last to make room. Flash gets the new order when the list is next rewritten,
            // so that talking to somebody does not wear it.
            self.pinned.remove(i);
            let _ = self.pinned.push(a);
            return;
        }
        let Some(id) = self.known.get(&a).map(|(id, _)| *id) else { return };
        if self.pinned.is_full() {
            // The one unused longest makes room; rewrite the sector with the rest.
            self.pinned.remove(0);
            let _ = self.pinned.push(a);
            let FwNode { settings, known, pinned, .. } = self;
            settings.known_reset(&mut pinned.iter().filter_map(|p| known.get(p)).map(|(id, _)| id.to_bytes()));
            return;
        }
        let _ = self.pinned.push(a);
        if !self.settings.known_add(&id.to_bytes()) {
            let FwNode { settings, known, pinned, .. } = self;
            settings.known_reset(&mut pinned.iter().filter_map(|p| known.get(p)).map(|(id, _)| id.to_bytes()));
        }
    }

    /// Asks the network who `a` is (key request), at most every 30 s for
    /// the same contact.
    fn ask_key(&mut self, a: Address) {
        if self.key_asked.is_some_and(|(w, t)| w == a && t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.key_asked = Some((a, Instant::now()));
        let actions = self.router.request_key(a);
        self.apply(actions);
    }

    /// Gives up on messages whose key did not come in time.
    fn release_await_key_expired(&mut self, _a: Address) {
        let mut i = 0;
        while i < self.await_key.len() {
            if self.await_key[i].3.elapsed() >= KEY_WAIT {
                let (req, ..) = self.await_key.remove(i);
                err(req, error_code::UNKNOWN_DEST, "The recipient's key did not come");
            } else {
                i += 1;
            }
        }
    }

    /// `a`'s key has come: send what waited for it; give up on old ones.
    fn release_await_key(&mut self, a: Address) {
        let mut i = 0;
        while i < self.await_key.len() {
            if self.await_key[i].1 == a {
                let (req, dest, plain, _) = self.await_key.remove(i);
                self.send_content(req, dest, &plain);
            } else if self.await_key[i].3.elapsed() >= KEY_WAIT {
                let (req, ..) = self.await_key.remove(i);
                err(req, error_code::UNKNOWN_DEST, "The recipient's key did not come");
            } else {
                i += 1;
            }
        }
    }

    /// Remembers which chain the session message `msg_id` to `dest` used.
    fn note_chain(&mut self, msg_id: u64, dest: Address, format: Format) {
        if format == Format::Static {
            return;
        }
        let Some((chain, _)) = ratchet::SessionStore::get_mut(&mut self.sessions, &dest).and_then(|s| s.send_position()) else { return };
        if self.sent_chains.is_full() {
            self.sent_chains.remove(0);
        }
        let _ = self.sent_chains.push((msg_id, dest, chain));
    }

    /// The recipient itself has `msg_id` (not a post office): it has the
    /// sending chain, so short messages are safe on it.
    fn confirm_chain(&mut self, msg_id: u64) {
        let Some(i) = self.sent_chains.iter().position(|e| e.0 == msg_id) else { return };
        let (_, peer, chain) = self.sent_chains.remove(i);
        if let Some(s) = ratchet::SessionStore::get_mut(&mut self.sessions, &peer) {
            s.confirm(chain);
        }
    }

    /// Answers the deposit just handled: `stored` or not.
    #[inline(never)]
    fn answer_stores(&mut self, stored: bool) {
        while let Some(id) = self.router.store_wanted() {
            let actions = self.router.answer_store(id, stored, now_ms());
            self.apply(actions);
        }
    }

    /// Answers the mail bundles just handled. If all of it is `kept`, signs, so
    /// the post office can delete them; otherwise it keeps them and sends them
    /// again. Not inlined: signing takes stack.
    #[inline(never)]
    fn answer_bundles(&mut self, kept: bool) {
        while let Some(id) = self.router.signature_wanted() {
            if !kept {
                self.router.refuse_signature(id);
                continue;
            }
            let signature = self.identity.sign_delivery(id);
            let actions = self.router.acknowledge_signed(id, signature, now_ms());
            self.apply(actions);
        }
    }

    /// Message `msg_id`, sent at `since`, lost its post office copy to a newer
    /// one. While it is still being sent the sender is not told anything yet.
    #[inline(never)]
    fn no_copy_left(&mut self, msg_id: u64, since: Instant) {
        let lost = if !self.router.is_sending(msg_id) && !self.router.is_carrying(msg_id) {
            Some(msg_id)
        } else {
            let oldest = self.uncopied.is_full().then(|| self.uncopied.remove(0).0);
            let _ = self.uncopied.push((msg_id, since));
            oldest
        };
        if let Some(msg_id) = lost {
            self.give_up_uncopied(msg_id);
        }
    }

    fn give_up_uncopied(&mut self, msg_id: u64) {
        self.router.give_up(msg_id);
        emit(&Event::Undelivered { msg_id });
        log("Message given up: too many waiting");
    }

    /// Message `msg_id` is delivered: nothing more to wait for.
    fn forget_sent(&mut self, msg_id: u64) {
        self.uncopied.retain(|e| e.0 != msg_id);
        self.outbox.retain(|e| e.0 != msg_id);
        self.cancel_offers(msg_id);
        while let Some(i) = self.posted.iter().position(|e| e.msg_id == msg_id) {
            let receipt = self.posted.remove(i).receipt;
            self.router.give_up(receipt);
        }
    }

    /// Which of our messages a receipt (its ID and the word after it) confirms.
    #[inline(never)]
    fn receipt_for(&self, id: u64, word: Option<u64>) -> Option<u64> {
        let proves = |p: Option<Proof>| p.is_none_or(|p| word == Some(u64::from_le_bytes(p)));
        if let Some(e) = self.posted.iter().find(|e| e.receipt == id) {
            return proves(e.proof).then_some(e.msg_id);
        }
        let e = self.outbox.iter().find(|e| maarse_core::mail::receipt_id(&e.1, &e.2) == id)?;
        proves(self.proof_from(&e.1, &e.2)).then_some(e.0)
    }

    /// Post offices, the client side (see `maarse_core::mail`): keep our home
    /// post office up to date (the best one our neighbors' hellos name),
    /// drop unacknowledged messages there after 45 s, and ask for our mail
    /// when we start, when the home office changes (then also ask the
    /// previous one), when its hello says mail is waiting, and every 6 hours.
    fn mail_step(&mut self) {
        let now = now_ms();
        let best = self.router.best_post_office(now).map(|(id, a, _)| (id, a));
        if best.is_some() && best.map(|b| b.0) != self.home_po.map(|h| h.0) {
            let prev = self.home_po.and_then(|h| h.1);
            self.home_po = best;
            log("New home post office");
            self.mail_sync();
            if let Some(p) = prev
                && Some(p) != best.and_then(|b| b.1)
            {
                // Moved: the previous office delivers what it holds, over
                // whatever route reaches us now.
                let mut body: heapless::Vec<u8, 32> = heapless::Vec::new();
                maarse_core::mail::id_body(&mut body, self.got_mail.iter().copied(), 8);
                self.send_deposit(p, self.addr, maarse_core::mail::OP_SYNC, &body);
            }
        }
        let since = self.last_sync.map(|t| t.elapsed());
        let hint = self.router.take_mail_hint();
        if self.home_po.is_some()
            && (since.is_none() && self.started.elapsed() > Duration::from_secs(40)
                || hint && since.is_none_or(|s| s >= MAIL_SYNC_MIN)
                || since.is_some_and(|s| s >= MAIL_SYNC_EVERY))
        {
            self.mail_sync();
        }
        // Our post office does not answer: move to another one and offer again.
        if let Some((po, _)) = self.home_po
            && self.offered.iter().any(|o| o.2.elapsed() >= DEPOSIT_SILENT)
            && self.router.post_office_silent(po, now)
        {
            while let Some(&(_, msg_id, _)) = self.offered.first() {
                self.cancel_offers(msg_id);
            }
            log("Post office not answering: trying another one");
        }
        // Still carried means still tried: told only when that is over too.
        while let Some(i) = self.uncopied.iter().position(|e| e.1.elapsed() >= OUTBOX_GIVE_UP && !self.router.is_carrying(e.0)) {
            let msg_id = self.uncopied.remove(i).0;
            self.give_up_uncopied(msg_id);
        }
        // Unacknowledged messages go to the post office.
        let home = self.home_po.and_then(|h| h.1);
        let mut i = 0;
        while i < self.outbox.len() {
            let (msg_id, dest, _, sent) = &self.outbox[i];
            let (msg_id, age) = (*msg_id, sent.elapsed());
            if age >= OUTBOX_GIVE_UP && !self.router.is_carrying(msg_id) {
                self.outbox.remove(i);
                self.cancel_offers(msg_id);
                self.router.give_up(msg_id);
                emit(&Event::Undelivered { msg_id });
                log("Message not delivered: no answer and no post office");
                continue;
            }
            // The resends are over and no post office has confirmed it (we may
            // have one that is out of reach): say so once. The router keeps
            // trying (see `Router::keep_trying`).
            if self.router.is_carrying(msg_id) && !self.waiting_told.contains(&msg_id) {
                if self.waiting_told.is_full() {
                    self.waiting_told.remove(0);
                }
                let _ = self.waiting_told.push(msg_id);
                emit(&Event::Held { msg_id });
            }
            if self.outbox[i].2.len() <= maarse_core::mail::MAX_DEPOSITED
                && age >= Duration::from_millis(maarse_core::mail::DEPOSIT_AFTER_MS)
                && let Some(po) = home
                && po != *dest
                && !self.offered.iter().any(|o| o.1 == msg_id && o.2.elapsed() < DEPOSIT_AGAIN)
            {
                self.offer_deposit(po, i);
            }
            i += 1;
        }
    }

    /// Drops the offers of message `msg_id` to a post office that have not
    /// arrived: one that could not be sent yet (the office was out of reach)
    /// must not leave a copy there after the message is done with, or the
    /// recipient would get it a second time.
    fn cancel_offers(&mut self, msg_id: u64) {
        while let Some(i) = self.offered.iter().position(|o| o.1 == msg_id) {
            let (offer, _, _) = self.offered.remove(i);
            self.router.give_up(offer);
        }
    }

    /// Offers message `outbox[i]` to post office `po`. It stays in the outbox,
    /// and is sent directly as before, until the post office acknowledges.
    #[inline(never)]
    fn offer_deposit(&mut self, po: Address, i: usize) {
        let (msg_id, dest, sealed, _) = self.outbox[i].clone();
        // Offers of messages pushed out of the outbox make room.
        let outbox = &self.outbox;
        self.offered.retain(|o| outbox.iter().any(|e| e.0 == o.1));
        self.cancel_offers(msg_id);
        if let Some(offer) = self.send_deposit(po, dest, maarse_core::mail::OP_STORE, &sealed) {
            let _ = self.offered.push((offer, msg_id, Instant::now()));
            log("Recipient not answering: message offered to our post office");
        }
    }

    /// An acknowledgement: is it the post office's, for a message offered to
    /// it? Then the post office delivers the message from now on.
    #[inline(never)]
    fn post_office_has(&mut self, offer: u64) -> bool {
        let Some(&(_, msg_id, _)) = self.offered.iter().find(|o| o.0 == offer) else {
            return false;
        };
        self.offered.retain(|o| o.1 != msg_id);
        let Some(i) = self.outbox.iter().position(|e| e.0 == msg_id) else {
            return true;
        };
        let (_, dest, sealed, _) = self.outbox.remove(i);
        if self.posted.is_full() {
            self.posted.remove(0);
        }
        let receipt = maarse_core::mail::receipt_id(&dest, &sealed);
        let proof = self.proof_from(&dest, &sealed);
        let _ = self.posted.push(Posted { msg_id, receipt, proof });
        // Only the post office's bytes travel from now on; once more from us
        // if we find the recipient.
        if let Some(p) = proof {
            self.router.expect_proof(receipt, p);
        }
        self.router.post_office_holds(msg_id, dest, &sealed, true, now_ms());
        emit(&Event::Deposited { msg_id });
        log("Message left at our post office");
        true
    }

    /// Is a client (phone or PC) connected: Bluetooth, or a USB frame in the
    /// last minute (the web client and apps poll every 5-20 s)?
    fn client_present(&self) -> bool {
        if crate::bus::BLE_CONNECTED.load(Relaxed) {
            return true;
        }
        let usb = crate::bus::USB_LAST_RX.load(Relaxed);
        usb != 0 && (Instant::now().as_secs() as u32).saturating_sub(usb) < CLIENT_GONE_S
    }

    /// A handheld used as a phone's own node (companion, not a modem) with
    /// no phone connected: direct messages are not acknowledged, so senders
    /// keep them (retries, post office, carry) instead of us acknowledging
    /// messages the phone never gets (frames for a client are dropped when
    /// it connects). When a client connects: deliver again and ask the post
    /// offices. Repeaters, relays and claimed sensors always acknowledge.
    fn hold_direct_step(&mut self) {
        // A claimed sensor reads its messages itself: it never has a client.
        let hold = !self.modem && self.router.role == Role::Client && !self.client_present() && self.sensor.owner_count() == 0;
        if hold == self.router.hold_direct {
            return;
        }
        self.router.hold_direct = hold;
        if hold {
            log("No client connected: direct messages wait at the post office until one connects");
        } else {
            log("Client connected: delivering messages again and asking the post offices");
            self.mail_sync();
        }
    }

    /// "Do you have mail for me?" to the post offices within 2 hops.
    fn mail_sync(&mut self) {
        self.last_sync = Some(Instant::now());
        let ids: heapless::Vec<u32, 8> = self.got_mail.clone();
        let actions = self.router.request_mail(self.home_po.map(|h| h.0), &ids);
        self.apply(actions);
    }

    /// Sends a `Deposit` (`recipient | op | body`) to post office `po`.
    /// Returns the packet's ID, which its acknowledgement names.
    fn send_deposit(&mut self, po: Address, recipient: Address, op: u8, body: &[u8]) -> Option<u64> {
        let mut p: heapless::Vec<u8, 300> = heapless::Vec::new();
        if !maarse_core::mail::build(&mut p, &recipient, op, body) {
            return None;
        }
        let mut token = [0u8; 16];
        self.rng.fill_bytes(&mut token);
        // Written this way to keep one copy of the actions on the stack: with
        // `?` this frame was 2 KB larger on the ESP32.
        let mut sent = None;
        if let Ok((id, actions)) = self.router.send_typed(PacketType::Deposit, po, &p, token, now_ms()) {
            self.apply(actions);
            sent = Some(id);
        }
        sent
    }

    /// The details of the message in the next event, when we know them.
    fn emit_info(&self) {
        let i = &self.router.info;
        if i.known {
            emit(&Event::MessageInfo { via: i.via, snr: i.snr, tries: i.tries, secs: 0, path: text(&i.path_bytes()) });
        }
    }

    /// Mobile mode: a node whose best repeater keeps changing is moving (a
    /// car). It says so in hellos and announces, so routes to it go stale
    /// fast, refreshes its own routes, and never acts as an edge bridge.
    fn mobile_step(&mut self) {
        let now_ms = now_ms();
        // Our GPS, or the position the phone gave us.
        let s = self.ext.sharing;
        let (lat, lon) = match crate::gps::fix() {
            Some(fix) => fix,
            None if s.precision != 0 => (s.lat_e7, s.lon_e7),
            None => (0, 0),
        };
        let gps = self.movement.update(lat, lon, now_ms) && !self.ext.site.is_set();
        // The person says this radio moves: nothing else to work out.
        if s.moves {
            self.router.mobile = true;
            return;
        }
        // A repeater or anchor is fixed by definition. Hearing several
        // repeaters with nearly equal SNR makes the best one flip back and
        // forth, which must not mark a fixed site as moving (it would then
        // vanish from the public map).
        if matches!(self.router.role, Role::Repeater | Role::Anchor) {
            if self.router.mobile {
                self.router.mobile = false;
                log("Fixed role: mobile mode off");
            }
            self.handovers.clear();
            self.passing = false;
            return;
        }
        let best = self
            .router
            .neighbors
            .iter()
            .filter(|n| matches!(n.role, Some(Role::Repeater | Role::Anchor)) && now_ms.saturating_sub(n.last_ms) < maarse_core::router::EDGE_WINDOW_MS)
            .max_by_key(|n| n.snr)
            .map(|n| n.id);
        if best.is_some() && best != self.best_repeater {
            if self.best_repeater.is_some() {
                if self.handovers.is_full() {
                    self.handovers.remove(0);
                }
                let _ = self.handovers.push(Instant::now());
            }
            self.best_repeater = best;
        }
        let recent = self.handovers.iter().filter(|t| t.elapsed() < MOBILE_WINDOW).count();
        let calm = self.handovers.last().is_none_or(|t| t.elapsed() >= MOBILE_CALM);
        if recent >= MOBILE_HANDOVERS {
            self.passing = true;
        } else if calm {
            self.passing = false;
        }
        let mobile = self.passing || gps;
        if mobile != self.router.mobile {
            self.router.mobile = mobile;
            log(if mobile { "On the move: mobile mode on" } else { "Staying put: mobile mode off" });
        }
    }

    fn set_role(&mut self, role: u8) -> Result<&'static str, &'static str> {
        if role != ROLE_AUTO && Role::from_u8(role).is_none() {
            return Err("Unknown role (0 = client, 1 = repeater, 2 = relay, 3 = anchor, 4 = auto)");
        }
        self.apply_role_value(role);
        self.settings.save_role(role);
        Ok(match Role::from_u8(role) {
            Some(Role::Client) => "Role saved: client",
            Some(Role::Repeater) => "Role saved: repeater",
            Some(Role::Relay) => "Role saved: relay",
            Some(Role::Anchor) => "Role saved: anchor",
            None => "Role saved: auto (relays when no repeater is in range)",
        })
    }

    /// A stored role value: a router role, or [`ROLE_AUTO`].
    fn apply_role_value(&mut self, role: u8) {
        self.auto_role = role == ROLE_AUTO;
        // Edge bridges forward path requests only across the edge.
        self.router.boundary = self.auto_role;
        if self.auto_role {
            // Start as a client; forest mode only if no repeater shows up.
            self.auto = AutoRole::new(now_ms());
            self.next_auto_check = Instant::now() + Duration::from_secs(15);
            self.apply_role(Role::Client);
        } else {
            self.apply_role(Role::from_u8(role).unwrap_or(Role::Repeater));
        }
    }

    /// Automatic forest mode, one check (the rules are in `maarse_core::autorole`).
    fn auto_role_step(&mut self) {
        let mut rng = || self.rng.next_u32();
        let now = now_ms();
        let change = self.auto.step(&self.router, now, &mut rng);
        if let Some((role, why)) = change {
            self.apply_role(role);
            log(why.text());
            // Neighbors learn our role (and whether we bridge) only from
            // announces, which are 12 h apart once settled: tell them soon.
            let soon = Instant::now() + Duration::from_millis(5000 + self.rng.next_u64() % 30_000);
            self.next_announce = self.next_announce.min(soon);
        }
    }

    fn stats(&self) -> Stats {
        let r = self.router.stats;
        let rs = &RSTATS;
        let u = |a: &core::sync::atomic::AtomicU32| a.load(Relaxed).min(i32::MAX as u32) as i32;
        let mut items = Stats::new();
        self.power_stats(&mut items);
        let mut put = |k: u8, v: i32| {
            let _ = items.push((k, v));
        };
        put(stat::UPTIME_S, self.started.elapsed().as_secs() as i32);
        put(stat::ROLE, if self.auto_role { ROLE_AUTO as i32 } else { self.router.role.as_u8() as i32 });
        put(stat::KNOWN_NODES, self.known.len() as i32);
        put(stat::ROUTES, self.router.routes().len() as i32);
        put(stat::CHANNELS, self.channels.len() as i32);
        put(stat::RX_PACKETS, r.rx_packets as i32);
        put(stat::RX_INVALID, r.rx_invalid as i32);
        put(stat::RX_DUPLICATES, r.rx_duplicates as i32);
        put(stat::FORWARDED, r.forwarded as i32);
        put(stat::ORIGINATED, r.originated as i32);
        put(stat::DELIVERED, r.delivered as i32);
        put(stat::ACKED, r.acked as i32);
        put(stat::ROUTES_LEARNED, r.routes_learned as i32);
        put(stat::PATH_REQUESTS, r.path_requests as i32);
        put(stat::HOP_RETRIES, r.hop_retries as i32);
        put(stat::FLOODS_CANCELLED, r.floods_cancelled as i32);
        put(stat::BAD_STAMPS, r.bad_stamps as i32);
        put(stat::RADIO_RX_OK, u(&rs.rx_ok));
        put(stat::RADIO_RX_ERR, u(&rs.rx_err));
        put(stat::RADIO_TX_OK, u(&rs.tx_ok));
        put(stat::RADIO_TX_ERR, u(&rs.tx_err));
        put(stat::RADIO_DROPPED, u(&rs.dropped));
        if rs.rx_ok.load(Relaxed) > 0 {
            put(stat::LAST_RSSI_DBM, rs.last_rssi.load(Relaxed));
            put(stat::LAST_SNR_DB, rs.last_snr.load(Relaxed));
            put(stat::AVG_RSSI_DBM, rs.avg_rssi_x16.load(Relaxed) / 16);
            put(stat::AVG_SNR_DB, rs.avg_snr_x16.load(Relaxed) / 16);
            put(stat::MIN_RSSI_DBM, rs.min_rssi.load(Relaxed));
            put(stat::MAX_RSSI_DBM, rs.max_rssi.load(Relaxed));
        }
        put(stat::CAD_BUSY, u(&rs.cad_busy));
        put(stat::DUTY_DEFERRED, u(&rs.duty_deferred));
        put(stat::AIRTIME_MS, u(&rs.airtime_ms));
        put(stat::DUTY_USED_PERMILLE, u(&rs.duty_used_permille));
        put(stat::RADIO_BYTES_RX, u(&rs.bytes_rx));
        put(stat::RADIO_BYTES_TX, u(&rs.bytes_tx));
        put(stat::TX_QUEUE, u(&rs.tx_queue));
        put(stat::RADIO_STAGE, u(&rs.stage));
        put(stat::RADIO_LOOPS, u(&rs.loops));
        for (i, d) in crate::bus::RADIO_DIAG.iter().enumerate() {
            put(55 + i as u8, d.load(Relaxed) as i32);
        }
        put(stat::FREQ_KHZ, (self.radio.freq_hz / 1000) as i32);
        put(stat::SF, self.radio.sf as i32);
        put(stat::BW_KHZ, (self.radio.bw_hz / 1000) as i32);
        put(stat::TX_POWER_DBM, self.radio.tx_power_dbm as i32);
        self.ext_stats(&mut items);
        items
    }

    /// The second stats frame (the first one is full): post office and the
    /// router counters added since.
    fn more_stats(&mut self) -> Stats {
        let mut items = Stats::new();
        if self.settings.ota().is_some_and(|p| p.has_rollback()) {
            let _ = items.push((stat::FIRMWARE_SLOTS, 2));
        }
        let (r, m) = self.settings.mail_count();
        let st = self.router.stats;
        for (k, v) in [
            (stat::MAILBOX_RECIPIENTS, r as i32),
            (stat::MAILBOX_MESSAGES, m as i32),
            (stat::MAIL_DELIVERED, self.mail_delivered as i32),
            (stat::HELLOS, st.hellos as i32),
            (stat::KEY_REQUESTS, st.key_requests as i32),
            (stat::LOCAL_REPAIRS, st.local_repairs as i32),
            (stat::CARRIED, self.router.carried_count() as i32),
            (stat::PINNED, self.pinned.len() as i32),
            (stat::MOBILE, self.router.mobile as i32),
            (stat::QUOTA_DROPPED, st.quota_dropped as i32),
            (stat::AWAIT_KEY, self.await_key.len() as i32),
            (stat::OUTBOX, self.outbox.len() as i32),
            (stat::MODEM_FALLBACK, self.modem_fallback as i32),
            (stat::RADIO_TRIAL_S, self.radio_trial_left_s()),
        ] {
            let _ = items.push((k, v));
        }
        if self.auto_role {
            let _ = items.push((stat::ROLE_NOW, self.router.role.as_u8() as i32));
        }
        self.link_stats(&mut items);
        self.battery_stats(&mut items);
        items
    }

    fn join(&mut self, name: &str) {
        // `name@region`: the region tags messages we send to the channel.
        let (lower, region) = maarse_core::region::split_channel(name);
        let (label, key): (&str, [u8; 32]) = match lower {
            "" | "public" | "#public" => {
                ("public", public_channel_key())
            }
            n => (n, {
                // Hashtag channels are always lowercase and with '#'.
                let mut s: heapless::String<24> = heapless::String::new();
                if !n.starts_with('#') {
                    let _ = s.push('#');
                }
                for c in n.chars() {
                    for l in c.to_lowercase() {
                        let _ = s.push(l);
                    }
                }
                hashtag_key(&s)
            }),
        };
        let mut nm = Name::new();
        if label != "public" && !label.starts_with('#') {
            let _ = nm.push('#');
        }
        let region_part = if region.is_empty() { None } else { Some(region) };
        for c in label.chars().chain(region_part.into_iter().flat_map(|r| core::iter::once('@').chain(r.chars()))) {
            for l in c.to_lowercase() {
                let _ = nm.push(l);
            }
        }
        self.join_key(nm, key);
    }

    /// Private channel: the key is random and comes from an invitation. The name
    /// is only for display (truncated to 24 bytes).
    fn join_private(&mut self, name: &str, key: [u8; 32]) {
        let mut nm = Name::new();
        for c in name.trim().chars() {
            if nm.push(c).is_err() {
                break;
            }
        }
        if nm.is_empty() {
            let _ = nm.push_str("privat");
        }
        self.join_key(nm, key);
    }

    fn join_key(&mut self, nm: Name, key: [u8; 32]) {
        let addr = channel_address(&key);
        if let Some(ch) = self.channels.iter_mut().find(|(a, _, _)| *a == addr) {
            // Already a member: update the name (and with it the region).
            ch.2 = nm;
        } else {
            if self.channels.push((addr, key, nm)).is_err() {

                return log("At most 8 channels on this node");
            }
            let _ = self.router.subscribe(addr);
        }
        if let Some((_, _, nm)) = self.channels.iter().find(|(a, _, _)| *a == addr) {
            emit(&Event::ChannelJoined {
                channel: addr,
                name: text(nm.as_bytes()),
            });
        }
    }
}

/// Logs a packet the router dropped for a bad proof-of-work stamp, with what
/// is needed to tell a wrong stamp from a damaged or padded packet.
fn log_bad_stamp(pkt: &[u8], snr: i8) {
    use core::fmt::Write as _;
    let mut s: heapless::String<160> = heapless::String::new();
    let ptype = pkt.first().map_or(0xFF, |f| (f >> 2) & 0x0F);
    let _ = write!(s, "Dropped a packet with a bad stamp: type {ptype}, {} bytes, SNR {snr}, ends", pkt.len());
    for b in &pkt[pkt.len().saturating_sub(8)..] {
        let _ = write!(s, " {b:02x}");
    }
    log(&s);
}
