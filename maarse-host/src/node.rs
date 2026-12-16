//! The node's main loop: routing, encryption, announces, files, mailboxes and
//! web clients.

mod ext;
mod pages;
mod pagelock;
mod calltest;
mod backbone;
mod tun;
mod hist;
mod person;
mod mailkey;
mod sensor_history;
pub(crate) use sensor_history::SLOTS as HISTORY_SLOTS;
mod sensors;
pub(crate) use person::{BACKUP_FILE, RESTORE_FILE};
/// 0 not known, 1 sharing pages, 2 waiting for a role, 3 off (see `pages::PAGES_STATE`).
pub(crate) fn pages_state() -> u8 { pages::PAGES_STATE.load(std::sync::atomic::Ordering::Relaxed) }
mod seq;
mod seen;
mod identity;
mod datafiles;
mod alerts;
mod debugview;
mod announce_freshness;
mod reach;
mod quiet;
mod radio_hello;
mod handover;
mod groups;
mod traffic;
#[cfg(test)]
mod satellite_aprs_tests;

use crate::dht::{self, Contact, Record};
use crate::filebox::{self, Boxed, FileBox, LORA_MAX_FILE, PathKind};
use crate::{ClientId, Config, In, LinkId, LinkSender};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use maarse_core::companion::{Command, Event, MAX_TEXT, Stats, error_code, ota_state, stat, text};
use maarse_core::content::{self, Content, FileOffer, Small};
use maarse_core::packet::{Header, Packet, encode};
use maarse_core::stamp;
use maarse_core::router::{MAX_DIRECT_PAYLOAD, Proof};
use maarse_core::{Action, Address, PacketType, Router};
use maarse_crypto::bulletin;
use maarse_crypto::ratchet::{self, Format, MAX_FS_TEXT};
use maarse_crypto::seal::{self, CHUNK_DATA, CryptoError};
use maarse_crypto::{
    Identity, PublicIdentity, channel_address, hashtag_key, public_channel_key, verify_announce,
};

/// How often we send an announce.
const ANNOUNCE_EVERY: Duration = Duration::from_secs(600);
/// Messages from unknown senders are kept while we wait for an announce.
const PENDING_MAX: usize = 32;
/// How often files and mailboxes are checked.
const HOUSEKEEPING_EVERY: Duration = Duration::from_secs(2);
/// Chunks of a file that may be in flight at once over the internet.
const FILE_WINDOW: usize = 8;
/// ... and when LoRa may be on the way: one at a time. A LoRa radio is half
/// duplex, and a chunk takes about 1.2 s on air (SF9): a burst of 8 kept the
/// sending radio deaf to the acks for ~10 s, the acks were lost, the route
/// was "repaired" and everything was sent again (the phone node's modem).
const FILE_WINDOW_LORA: usize = 1;
/// A chunk is resent if it is not acknowledged within this time.
const CHUNK_TIMEOUT: Duration = Duration::from_secs(20);
/// ... when LoRa may be on the way, where chunks go one at a time: a round
/// trip on one hop is 2-3 s (chunk 1.2 s + ack 0.2 s on air at SF9), and a
/// lost chunk must not stall the file for 20 s.
const CHUNK_TIMEOUT_LORA: Duration = Duration::from_secs(8);

/// The resend timeout over LoRa from the measured round trip (the idea from
/// Reticulum's Resource: timeouts from measured speed, not fixed values):
/// 2.5 x smoothed RTT + 0.5 s, within 2.5..20 s; 8 s before the first sample.
fn lora_chunk_timeout(srtt: Option<Duration>) -> Duration {
    srtt.map_or(CHUNK_TIMEOUT_LORA, |r| {
        (r * 5 / 2 + Duration::from_millis(500)).clamp(Duration::from_millis(2500), CHUNK_TIMEOUT)
    })
}

/// Updates a smoothed round trip with a new sample (1/4 weight).
fn smooth_rtt(srtt: &mut Option<Duration>, sample: Duration) {
    *srtt = Some(match *srtt {
        None => sample,
        Some(r) => (r * 3 + sample) / 4,
    });
}

/// Pull transfers: first batch, largest batch direct and behind relays.
const PULL_WINDOW_START: u8 = 4;
const PULL_WINDOW_MAX: u8 = 8;
const PULL_WINDOW_MAX_RELAYED: u8 = 2;
/// Requests in a row without a chunk before the recipient gives up asking
/// (the sender then offers again or puts the file in its mailbox).
const PULL_MAX_RETRIES: u8 = 12;
/// Pull requests are sealed with the file key like chunks, with an index
/// from here up (a fresh one per request, so no nonce is used twice; chunk
/// indices stay below it: 32768 chunks are far more than the largest file).
const PULL_REQ_INDEX: u16 = 0x8000;

/// A pull sender that hears no request for this long offers the file again
/// (the recipient answers with a request for what it is missing).
const PULL_STALL: Duration = Duration::from_secs(30);

/// Own beacons (Hello, Announce) wait this long at most for a LoRa file
/// transfer: they collided with chunks and acks on the half-duplex radio.
const BEACON_DEFER_MAX: Duration = Duration::from_secs(120);
/// A file is abandoned when nothing more of it, or of a file ahead of it to
/// the same recipient, has arrived for this long.
const FILE_TIMEOUT: Duration = Duration::from_secs(600);
/// A recipient that says when it has a whole file has this long to say so after
/// the last chunk was acknowledged (its message is resent like any other).
const FILE_CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_INCOMING_FILES: usize = 32;
/// Friends of our apps, kept so their files are fetched with no app open.
const MAX_FRIENDS: usize = 1000;
const FRIENDS_FILE: &str = "friends.txt";
const MAX_INCOMING_FILES_PER_SENDER: usize = 8;
/// A page answer the reader has not taken by then is dropped (the app
/// stops waiting for a page after a minute, for a picture after two).
const PAGE_REPLY_TIMEOUT: Duration = Duration::from_secs(150);
/// Post office and backbone timings: the standard profile from
/// maarse-hostrules (the simulator can load others; the host runs this one).
const RULES: maarse_hostrules::rules::Rules = maarse_hostrules::rules::Rules::STANDARD;
/// Test rigs only (debug builds, `MAARSE_TEST_RELAYED_ONLY=1`): drop radio packets heard straight from their
/// sender (no hop yet), so that two hosts on one desk reach each other only through a repeater
/// (tools/msgtrace). Collisions and carrier sense stay as they are on the desk.
fn deaf_to_direct(packet: &[u8]) -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| cfg!(debug_assertions) && std::env::var_os("MAARSE_TEST_RELAYED_ONLY").is_some());
    *ON && Header::decode(packet).is_ok_and(|(h, _)| h.hops == 0 && h.ptype != PacketType::Hello)
}

/// Without an acknowledgement within this time a message is put in the recipient's mailbox.
const DEPOSIT_AFTER: Duration = Duration::from_millis(RULES.deposit_after_ms);
/// The mailbox keeps at most this many messages per recipient, for this long.
const MAX_MAIL_JOBS: usize = 16;
const FETCHED_MAIL_CEILING: u64 = 4 * 1024 * 1024;
const MAIL_RECORD_OVERHEAD: u64 = 16 + 8 + 2;
const MAILBOX_PER_RECIPIENT: usize = RULES.mailbox_per_recipient;
const MAILBOX_TTL: Duration = Duration::from_millis(RULES.mailbox_ttl_ms);
/// How often the DHT is maintained (bootstrap, publications, expiry).
const DHT_EVERY: Duration = Duration::from_millis(RULES.dht_every_ms);
/// The same address is looked up at most this often.
const DHT_LOOKUP_EVERY: Duration = Duration::from_millis(RULES.dht_lookup_every_ms);
/// At most this many gateways are connected to via DHT lookups.
const DHT_MAX_DYNAMIC: usize = 32;
/// A link's kind for telemetry: "radio", "trunk" or "backbone".
fn link_kind(name: &str) -> &'static str {
    if name.starts_with("trunk ") {
        "trunk"
    } else if crate::extra_links::is_backbone(name) {
        "backbone"
    } else {
        "radio"
    }
}

/// Backbone nodes seen before (one "address-hex endpoint" per line).
const DHT_CONTACTS_FILE: &str = "dht-contacts.txt";
/// Announce field: the mailbox's address.
const APP_POSTBOX: u8 = 0x01;
/// A new FS session is sent at most this often to the same contact (resync).
const RESYNC_EVERY: Duration = Duration::from_secs(60);
/// A packet that does not fit the session with a contact proves nothing:
/// anyone can make one look like it comes from them. So the session is first
/// tested with `SESSION_PROBE`. Only when that has not been acknowledged
/// after this long, and another unreadable packet comes, is a new session made.
const PROBE_WAIT: Duration = Duration::from_secs(60);
/// An unanswered probe older than this says nothing any more: probe again.
const PROBE_LIFETIME: Duration = Duration::from_secs(3600);
/// Kept mail sent this long ago and not acknowledged may be sent again.
const MAIL_AGAIN: Duration = Duration::from_secs(30);
/// Kept messages sent to one recipient in a round, and how many of those that need a packet each.
const MAIL_ROUND: usize = 8;
const MAIL_ROUND_SINGLE: usize = 3;

/// One kept message on its way to one device: when it was last sent, and how often.
#[derive(Default)]
struct MailTry {
    sent: Option<Instant>,
    times: u32,
}

/// Time between two channel messages of our own on the radio, and the longest
/// one of them is ever held back.
const CHANNEL_GAP: Duration = Duration::from_secs(3);
const CHANNEL_WAIT_MAX: Duration = Duration::from_secs(15);

/// How long to hold a channel message of our own, and books its place in line.
fn channel_wait(free: &mut Option<Instant>, now: Instant) -> Duration {
    let at = free.map_or(now, |t| t.clamp(now, now + CHANNEL_WAIT_MAX));
    *free = Some(at + CHANNEL_GAP);
    at - now
}

enum Timer {
    Tx { packet: Vec<u8>, id: u64, only: Only, why: Option<&'static str> },
    Tick,
    Announce,
    Housekeeping,
    Dht,
    Observe,
    CallTest,
    /// A chunk of this file may be due for resending (LoRa timeout).
    FileCheck(u64),
    /// A pull request for this incoming file may be due again.
    PullCheck(u64),
}

/// Which links a packet goes out on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Only {
    All,
    /// TCP/UDP/fast serial host links only (bordercast: a request from the
    /// backbone for a node not heard over our radio stays off the air).
    Backbone,
    /// LoRa modems and slow links only (a cached announce answering a key
    /// request heard over the radio).
    Radio,
    /// Our own radios, whatever link the destination was last heard on (a direct probe).
    LocalRadio,
    /// This one link only (a trunk summary).
    Link(LinkId),
}

/// Bordercast: a second request for the same destination within this time
/// goes on the radio anyway (the node may be here but unheard).
const BORDERCAST_REPEAT: Duration = Duration::from_millis(RULES.bordercast_repeat_ms);
/// Key requests are answered from the announce cache at most this often per
/// destination.
const KEY_ANSWER_EVERY: Duration = Duration::from_millis(RULES.key_answer_every_ms);
/// Post office: how long a recipient counts as present after a sync, how
/// often we ask the replicas for a recipient we hear, and the first retry
/// of a delivery (then doubling, see `Rules::mail_retry_after`).
const MAIL_PRESENT: Duration = Duration::from_millis(RULES.mail_present_ms);
const MAIL_FETCH_EVERY: Duration = Duration::from_millis(RULES.mail_fetch_every_ms);
const MAIL_RETRY_FIRST: Duration = Duration::from_millis(RULES.mail_retry_first_ms);
/// Route searches for waiting messages when a repeater comes back: at most
/// this many, and not again within this time.
const RELAY_BACK_SEARCHES: usize = 4;
const RELAY_BACK_EVERY: Duration = Duration::from_secs(5 * 60);
/// Trunks: a request for a node heard over our own radio crosses only on a
/// second request within this time.
const TRUNK_REPEAT: Duration = Duration::from_secs(120);

/// A file that a client is transferring to the node.
struct Upload {
    dest: Address,
    size: u32,
    mime: Small,
    name: Small,
    data: Vec<u8>,
}

struct OutFile {
    dest: Address,
    data: Vec<u8>,
    key: [u8; 32],
    chunks: u16,
    offer: Vec<u8>,
    offer_acked: bool,
    offer_sent: Instant,
    acked: Vec<bool>,
    done: u16,
    in_flight: HashMap<u16, Instant>,
    /// Smoothed round trip (offer or chunk -> its ack), for the resend
    /// timeout over LoRa.
    srtt: Option<Duration>,
    /// Push (we send, each chunk acknowledged) or pull (the recipient asks
    /// for batches); see `SendMode`.
    mode: SendMode,
    created: Instant,
    /// When more of a file to this recipient last arrived (also another file's:
    /// files go one at a time), else when this one was queued.
    progress: Instant,
    /// The file's size in bytes (plaintext).
    size: u32,
    /// The sealed offer as it was sent (for the file mailbox).
    sealed_offer: Vec<u8>,
    /// Sealed chunks from the file mailbox (otherwise they are sealed on the way).
    sealed_chunks: Option<Vec<Vec<u8>>>,
    /// Delivered from the file mailbox.
    from_box: bool,
    /// An answer to a page request (a page or a page picture): never put
    /// in the file mailbox, and dropped when the reader does not take it
    /// soon (the reader has stopped waiting; later it would only turn up
    /// as a stray file).
    page: bool,
    /// Every chunk is acknowledged; the recipient says by this time that it
    /// has the whole file.
    confirm_by: Option<Instant>,
}

/// How an outgoing file is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendMode {
    /// Offered: nothing is sent until the recipient says it wants the file
    /// (it may have to ask its user first).
    Hold,
    /// We send, one window at a time, each chunk acknowledged end to end.
    Push,
    /// The recipient asks for batches; the time of its latest request.
    Pull(Instant),
}

/// The recipient's side of a pull transfer.
struct PullRx {
    /// Chunks asked for per request (adapts: +1 per clean batch, -1 on a timeout).
    window: u8,
    /// Chunks asked for in the latest request and not yet here.
    asked: Vec<u16>,
    /// When the latest request counts as lost (or its batch as cut short).
    deadline: Instant,
    /// Requests in a row without a chunk arriving.
    retries: u8,
    /// Estimated time per chunk on air plus gaps (from arrivals).
    chunk_ms: u32,
    /// Latest chunk arrival in this batch (for `chunk_ms`).
    last_rx: Option<Instant>,
    /// The batch had a timeout (the window then does not grow).
    troubled: bool,
}

struct InFile {
    from: Address,
    /// The sending device (requests and cancels go here; `from` may be its person).
    sender: Address,
    /// Pull transfer state (the sender takes requests and we are on LoRa).
    pull: Option<PullRx>,
    /// Requests sealed so far (their index is PULL_REQ_INDEX + this).
    req_seq: u16,
    offer: FileOffer,
    parts: Vec<Option<Vec<u8>>>,
    got: u16,
    /// Taken (from a friend or our own device, asked for, or by our user).
    /// Nothing is asked for and no chunk is kept before.
    accepted: bool,
    /// Latest offer or chunk: a half-received file is dropped after
    /// FILE_TIMEOUT without either (not after FILE_TIMEOUT in total: over
    /// LoRa a file from the sender's file mailbox may be resent much later).
    active: Instant,
}

/// Stored messages sent together.
struct Bundle {
    /// Whom they are kept for, and the node they were sent to (a device, for
    /// mail kept for a person).
    kept_for: Address,
    to: Address,
    ids: Vec<u64>,
    /// Counts as delivered only with a signed acknowledgement.
    signed: bool,
    /// It has had one.
    checked: bool,
}

/// What an acknowledgement belongs to.
enum Pending {
    Message,
    FileOffer(u64),
    FileChunk(u64, u16),
    MailDelivery(Address),
    /// A bundle of stored messages kept for an address (their IDs).
    MailBundle(Bundle),
    /// Control command to a remote node (never put in a mailbox).
    Control,
    /// Our weekly mail key to a contact (see `mailkey.rs`).
    MailKey(Address),
    /// A test of the session with a contact (see [`PROBE_WAIT`]).
    Probe(Address),
    /// A control message of a private group (see `groups.rs`).
    Group(u64),
}

/// Shown in a conversation when a message from that contact could not be
/// decrypted (it arrived too late or the session was lost).
const UNREADABLE_NOTICE: &str =
    "[A message from this contact could not be decrypted. A new encryption session was started; ask them to send it again.]";

/// A sent direct message that may need to go to the mailbox.
struct OutMsg {
    dest: Address,
    /// What a receipt for the mailbox copy must show (`None`: the recipient
    /// is too old to prove delivery).
    mail_proof: Option<Proof>,
    /// The message in the static format, for the mailbox. A mailbox can
    /// hold it for days, and a forward-secrecy message that late may fall
    /// outside the recipient's skipped-key window and never open.
    mail_sealed: Vec<u8>,
    sent: SystemTime,
    /// A copy is in our own post office.
    held: bool,
    /// A post office that stays on has it.
    deposited: bool,
    /// The app has been told that it is not delivered yet.
    told: bool,
    /// Attempts to hand a copy to other post offices.
    tries: u8,
    next_deposit: Option<Instant>,
    /// Scheduled attempts made from our own post office's copy.
    again: u8,
    /// The app has been told that we stopped trying.
    given_up: bool,
}

impl OutMsg {
    fn new(dest: Address, mail_proof: Option<Proof>, mail_sealed: Vec<u8>) -> Self {
        Self { dest, mail_proof, mail_sealed, sent: SystemTime::now(), held: false, deposited: false, told: false, tries: 0, next_deposit: None, again: 0, given_up: false }
    }
}

struct Mail {
    sealed: Vec<u8>,
    stored: SystemTime,
}

#[derive(Default)]
struct Counters {
    bytes_in: u64,
    bytes_out: u64,
    packets_in: u64,
    packets_out: u64,
    deposits: u32,
    mail_delivered: u32,
    errors: u32,
    last_snr: Option<i8>,
}

pub struct Node {
    identity: std::sync::Arc<Identity>,
    addr: Address,
    /// Boxed: the router is about 150 KB, too big to move around on the stack.
    router: Box<Router<1024, 4096>>,
    known: HashMap<Address, PublicIdentity>,
    /// Contacts that advertise forward secrecy in their announce.
    fs_peers: HashSet<Address>,
    /// Forward secrecy sessions (stored in `sessions.bin`).
    sessions: crate::sessions::Sessions,
    /// When we last started a new session because of an unreadable message.
    resynced: HashMap<Address, Instant>,
    /// Contacts whose session is being tested, and since when ([`PROBE_WAIT`]).
    suspects: HashMap<Address, Instant>,
    /// When we last announced because a compact message could not be read.
    lost_session_announce: Option<Instant>,
    postboxes: HashMap<Address, Address>,
    my_postbox: Option<Address>,
    asking: handover::Asking,
    /// Channel address -> (name, key)
    channels: HashMap<Address, (String, [u8; 32])>,
    links: HashMap<LinkId, (String, LinkSender)>,
    /// Regions that backbone peers have reported (strict, ids). Links without
    /// a hello (older hosts, serial) are not here and get everything.
    link_regions: HashMap<LinkId, (bool, Vec<u16>)>,
    /// Our region names (lower case).
    region_names: Vec<String>,
    clients: HashMap<ClientId, Sender<Vec<u8>>>,
    timers: BinaryHeap<Reverse<(Instant, u64)>>,
    timer_items: HashMap<u64, Timer>,
    seq: u64,
    tick_at: Option<u64>,
    cancelled: HashSet<u64>,
    pending_rx: Vec<(Vec<u8>, u8)>,
    awaiting: HashMap<u64, Pending>,
    /// Sent session messages not yet acknowledged: which sending chain each
    /// used (see `ratchet::Session::confirm`).
    sent_chains: HashMap<u64, (Address, [u8; 8])>,
    outbox: HashMap<u64, OutMsg>,
    uploads: HashMap<(ClientId, u16), Upload>,
    pages: pages::Pages,
    /// IP tunnel: adapter (if `--tun`), reassembly of pieces and sequence number.
    tun_tx: Option<Sender<Vec<u8>>>,
    tunnel: crate::tunnel::Tunnel,
    /// Allow tunnel traffic over LoRa (`--tun-lora`).
    tun_lora: bool,
    out_files: HashMap<u64, OutFile>,
    in_files: HashMap<u64, InFile>,
    /// Our apps' friends: their files are fetched without asking.
    friends: std::collections::HashSet<Address>,
    mailbox: HashMap<Address, HashMap<u64, Mail>>,
    /// Mail for a person delivered to one of its devices: the delivery's
    /// message ID -> the stored mail's ID (see node/person.rs).
    mail_alias: HashMap<u64, u64>,
    /// Kept mail on its way, by mail ID and the node it was sent to, and when (see [`Node::due_mail`]).
    mail_flying: HashMap<(u64, Address), MailTry>,
    /// When the radio is free for the next channel message of our own (`channel_wait`).
    own_channel_free: Option<Instant>,
    /// Receipt IDs of mail a post office delivered to us (a `BUNDLE`) that we
    /// have not yet opened: when it opens, its sender gets a delivery receipt.
    receipt_wanted: std::collections::HashSet<u64>,
    max_file: u32,
    // ---------- file limits and file mailbox (see filebox.rs) ----------
    /// The link the packet we are processing came in on.
    rx_link: Option<LinkId>,
    /// SNR of the packet being handled (for the telemetry census).
    rx_snr: Option<i8>,
    /// maarse-server's telemetry (None on an ordinary host).
    tele: Option<Box<crate::telemetry::Telemetry>>,
    observers: crate::observe::Observers,
    public_channels: Vec<crate::observe::PublicChannel>,
    share_open_channels: bool,
    public_traffic: bool,
    open_channels: std::collections::VecDeque<crate::observe::PublicChannel>,
    public_rx_announce: Option<crate::observe::Sample>,
    next_tele: Instant,
    next_tele_save: Instant,
    last_forwarded: u32,
    /// Where each address was last heard: link, TCP?, hops.
    heard_via: HashMap<Address, (LinkId, bool, u8)>,
    /// The time in the latest announce heard on our own radio or a trunk.
    radio_heard: HashMap<Address, u32>,
    /// Every announce we have heard (payload without stamp), to answer key
    /// requests: a host keeps all of them, a radio node cannot.
    announce_cache: HashMap<Address, Vec<u8>>,
    /// Senders of channel messages we looked up in the DHT only to learn their name (no gateway is connected for them).
    name_lookups: HashMap<Address, Instant>,
    /// Quiet sending (node/quiet.rs): the chosen interval (`--send-every`), when the radio gets our next announce,
    /// announces passed from the internet to the radio, keys asked for after scan answers, and our movement.
    send_every_s: Option<u32>,
    next_radio_announce: Instant,
    passed_on: HashMap<Address, (Instant, u64)>,
    key_asked: HashMap<Address, Instant>,
    /// When a client last asked for a scan: names are asked for its answers.
    client_scan: Option<Instant>,
    /// What each modem radio last said it is set to.
    modem_radios: HashMap<LinkId, maarse_core::companion::RadioConfig>,
    move_trigger: maarse_core::scan::MoveTrigger,
    movement: maarse_core::scan::Movement,
    announce_freshness: announce_freshness::AnnounceFreshness,
    /// Bordercast: requests from the backbone kept off the radio, by
    /// destination, and key requests answered, by destination.
    bc_dropped: HashMap<Address, Instant>,
    /// Which link a path ID was last heard on (its own 0-hop hello or
    /// announce, or as the previous hop of a routed packet), so a routed
    /// packet goes only to the link of its next hop.
    pid_link: HashMap<u16, (LinkId, Instant)>,
    /// Routed packets sent to one link lately: a second send of the same
    /// packet (a hop retry) goes to every link, in case the guess was wrong.
    targeted: HashMap<u64, Instant>,
    key_answered: HashMap<Address, Instant>,
    bordercast: bool,
    /// Post office: recipients present (synced lately), replicas asked,
    /// delivery retries (next try, step).
    present: HashMap<Address, Instant>,
    fetch_asked: HashMap<Address, Instant>,
    mail_retry: HashMap<Address, (Instant, u32)>,
    /// When a returning repeater last started route searches for waiting mail.
    relay_back_tried: Option<Instant>,
    /// Trunks: the addresses heard at the far end of each trunk link, and
    /// requests kept off a trunk (by destination).
    trunk_peers: HashMap<LinkId, HashSet<Address>>,
    trunk_dropped: HashMap<Address, Instant>,
    /// Backbone: keep this many backbone links (`--min-peers`), status lines.
    min_peers: usize,
    backbone: bool,
    next_peer_try: Instant,
    next_status: Instant,
    next_contacts_save: Instant,
    /// Packets and bytes per link (rx, tx, rx bytes, tx bytes) for the debug view.
    link_stats: HashMap<LinkId, [u64; 4]>,
    saved_contacts: usize,
    /// What other servers offer: from DHT `Caps` answers, and per link from
    /// their link hello.
    caps_of: HashMap<Address, (dht::Caps, Instant)>,
    link_caps: HashMap<LinkId, dht::Caps>,
    next_caps_poll: Instant,
    no_post_office: bool,
    history: sensor_history::History,
    /// The packet being handled came over a radio link.
    rx_radio: bool,
    no_relay: bool,
    mail_quota: u64,
    mail_replica_ids: HashSet<Address>,
    mail_jobs: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Who is behind each trunk (the far end's Bloom filter), and when we
    /// next send ours.
    trunk_bloom: HashMap<LinkId, (Vec<u8>, Instant)>,
    next_summary: Instant,
    /// Automatic forest mode, when the host's role is auto (rules in `maarse_core::autorole`).
    auto: Option<maarse_core::autorole::AutoRole>,
    /// What other nodes can read (`appdata::CAP_*`).
    caps: HashMap<Address, u8>,
    filebox: FileBox,
    /// The latest sealed message from `send_sealed`.
    last_sealed: Vec<u8>,
    data_dir: PathBuf,
    start: Instant,
    counters: Counters,
    /// Who may administer this node over radio/backbone.
    admins: Vec<Address>,
    /// Last counter in an outgoing control command (must increase strictly).
    last_control: u32,
    /// The route to the node being updated over the mesh, from when it said
    /// it was ready (see `node_restarting`).
    update_route: Option<(Address, maarse_core::packet::Path)>,
    /// Latest control counter per administrator (against replay).
    control_seen: HashMap<Address, u32>,
    /// Latest received messages, so a client that connects later also
    /// gets them (e.g. messages fetched from the mailbox right after startup).
    inbox: std::collections::VecDeque<Event>,
    /// For threads (DHT lookups) and new connections.
    tx: Option<Sender<In>>,
    dht: Dht,
    /// Diagnostics, sharing and MQTT (see node/ext.rs).
    ext: ext::Ext,
    /// The Traffic view: reasons, our messages on their way (node/traffic.rs).
    traffic: traffic::Traffic,
    /// Message history for several screens (see history.rs and node/hist.rs).
    hist: hist::Hist,
    /// Linked devices: our person, other devices' certificates (node/person.rs).
    persons: person::Persons,
    /// Weekly keys for mail kept by post offices (a node without an account).
    mailkeys: mailkey::MailKeys,
    groups: groups::NodeGroups,
    /// Nodes whose announce says they sign for mail bundles.
    signs: std::collections::HashSet<Address>,
    /// Nodes whose announce says they say when they have a whole file.
    file_confirmers: std::collections::HashSet<Address>,
    /// Hosts found in the DHT (reached over TCP, if through a relay).
    dht_hosts: HashSet<Address>,
    /// Files whose wait for a TCP route has been logged.
    file_wait_logged: HashSet<u64>,
    /// Since when our own beacons wait for a LoRa file transfer.
    beacon_deferred_since: Option<Instant>,
    /// Incoming files completed lately (a late offer is answered, not taken again).
    files_done: HashMap<u64, Instant>,
    /// Incoming files stopped lately, by us or the sender: a late offer must
    /// not start them again (the sender is told to stop once more).
    files_cancelled: HashMap<u64, Instant>,
    /// Pull transfers over LoRa on (off only to compare in tests).
    file_pull: bool,
    /// Answers calls by itself when `<data>/calltest/` exists.
    call_test: calltest::CallTest,
    /// When each link came up (backbone menu).
    link_up: HashMap<LinkId, Instant>,
    radio_hello: radio_hello::RadioHello,
    /// Sequence numbers per conversation (node/seq.rs).
    seqs: seq::Seqs,
    /// Messages already received (against replays).
    seen: seen::Seen,
    /// Identities whose signed bulletins and alerts we show (`--bulletin-key`).
    bulletin_keys: Vec<PublicIdentity>,
    /// Alerts v2: roots, certificates, replay guard, issuer key (node/alerts.rs).
    alerts: alerts::Alerts,
}

/// The backbone DHT's state (see dht.rs).
struct Dht {
    table: dht::Table,
    store: dht::Store,
    /// Our public endpoint; without it we publish nothing.
    public_ep: Option<String>,
    /// Seeds (known only by endpoint).
    seeds: Vec<String>,
    allowed_endpoints: Vec<String>,
    /// Endpoints we already have a packet connection to (or are getting one).
    peers: HashSet<String>,
    /// Gateways we connected to because of a lookup.
    dynamic: HashSet<String>,
    /// Addresses heard on a link (see node/reach.rs).
    heard: HashMap<Address, reach::Heard>,
    /// When we last looked up an address (against repeated lookups).
    looked_up: HashMap<Address, Instant>,
    last_bootstrap: Option<Instant>,
    /// Messages to unknown recipients waiting for a lookup.
    waiting: HashMap<Address, Vec<(ClientId, u16, Vec<u8>)>>,
    lookups: u32,
    found: u32,
}

fn unix_now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

/// For the log: which encryption format a direct message used.
fn format_name(f: Format) -> &'static str {
    match f {
        Format::Static => "static, without forward secrecy",
        Format::Init => "forward secrecy: init",
        Format::Ratchet => "forward secrecy",
    }
}

fn short(a: &Address) -> String {
    a.to_string()[..8].to_string()
}

fn token() -> [u8; 16] {
    let mut t = [0u8; 16];
    OsRng.fill_bytes(&mut t);
    t
}

/// Reads a private channel from `channels.txt`: `!<64 hex chars> <name>`.
fn parse_private_line(line: &str) -> Option<(String, [u8; 32])> {
    let rest = line.strip_prefix('!')?;
    let (hex, name) = rest.split_once(' ').unwrap_or((rest, ""));
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some((name.to_string(), key))
}

/// `public` -> the public channel, everything else -> `#name`.
fn normalize_channel(name: &str) -> (String, [u8; 32]) {
    let n = name.trim().to_lowercase();
    if matches!(
        n.as_str(),
        "public" | "#public" | ""
    ) {
        ("public".into(), public_channel_key())
    } else {
        let n = if n.starts_with('#') {
            n
        } else {
            format!("#{n}")
        };
        let key = hashtag_key(&n);
        (n, key)
    }
}

/// File name without paths and odd characters.
pub(crate) fn safe_name(name: &[u8]) -> String {
    let s: String = String::from_utf8_lossy(name)
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
        .collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() { "file".into() } else { s }
}

fn small(b: &[u8]) -> Small {
    Small::from_slice(&b[..b.len().min(64)]).unwrap_or_default()
}

impl Node {
    pub fn new(cfg: &Config) -> std::io::Result<Self> {
        fs::create_dir_all(&cfg.data_dir)?;
        // Other users of this computer keep out: keys, sessions and history.
        if let Err(e) = crate::private_file::restrict_dir(&cfg.data_dir) {
            eprintln!("could not restrict the data folder to its owner: {e}");
        }
        let identity = match identity::read_identity(&cfg.data_dir)? {
            Some(identity) => identity,
            None => {
                let id = Identity::generate(&mut OsRng);
                identity::write_identity(&cfg.data_dir, &id.to_secret_bytes())?;
                id
            }
        };
        let addr = identity.address();
        // The role chosen under Settings; by default an anchor (it splits long routes at the host, so a
        // path can be 12 hops on each side of the backbone), and for a phone node a client.
        let mut router = Router::new(addr, cfg.host_role().router_role());
        // Edge bridges forward path requests only across the edge (auto only, as on a radio).
        router.boundary = cfg.host_role() == crate::HostRole::Auto;
        // Hellos tell the radio nodes nearby that a repeater/anchor is here,
        // and that we are a large post office. Quiet: only after a start, after
        // an important change and as answers to scans.
        router.hello = true;
        router.quiet = true;
        // A message is acknowledged when it has been opened (see open_direct).
        router.app_acks = true;
        router.app_stores = true;
        // A mail bundle is acknowledged with our signature.
        router.signed_acks = true;
        // A host keeps mail (it has a disk), unless told not to.
        router.mail_class = if cfg.no_post_office { maarse_core::mail::CLASS_NONE } else { maarse_core::mail::CLASS_LARGE };
        router.ring = 4;
        // A host forwards every path request: its links are mostly TCP (no airtime to save), and it is
        // often the one way between two networks. Radio nodes drop one request in five (see the router).
        router.request_fwd_permille = 1000;
        // Only fast links here: short time slots, otherwise every hop waits needlessly.
        router.slot_ms = 5;

        let mut node = Node {
            identity: identity.into(),
            addr,
            router: Box::new(router),
            known: HashMap::new(),
            fs_peers: HashSet::new(),
            sessions: crate::sessions::Sessions::load(cfg.data_dir.join("sessions.bin")),
            resynced: HashMap::new(),
            suspects: HashMap::new(),
            lost_session_announce: None,
            postboxes: HashMap::new(),
            my_postbox: cfg.postbox,
            channels: HashMap::new(),
            links: HashMap::new(),
            link_regions: HashMap::new(),
            region_names: Vec::new(),
            clients: HashMap::new(),
            timers: BinaryHeap::new(),
            timer_items: HashMap::new(),
            seq: 0,
            tick_at: None,
            cancelled: HashSet::new(),
            pending_rx: Vec::new(),
            awaiting: HashMap::new(),
            sent_chains: HashMap::new(),
            outbox: HashMap::new(),
            uploads: HashMap::new(),
            pages: pages::Pages::new(cfg),
            tun_tx: None,
            tunnel: Default::default(),
            tun_lora: cfg.tun_lora,
            out_files: HashMap::new(),
            in_files: HashMap::new(),
            friends: Default::default(),
            mailbox: HashMap::new(),
            mail_alias: HashMap::new(),
            mail_flying: HashMap::new(),
            own_channel_free: None,
            receipt_wanted: std::collections::HashSet::new(),
            max_file: cfg.max_file,
            rx_link: None,
            rx_snr: None,
            tele: (cfg.backbone || cfg.public_map).then(|| Box::new(crate::telemetry::Telemetry::load(&cfg.data_dir.join("telemetry.json")))),
            observers: crate::observe::Observers::new(cfg.observe_to.clone(), &cfg.observe_allow, cfg.observe_open, matches!(cfg.role, Some(crate::HostRole::Repeater) | Some(crate::HostRole::Relay) | Some(crate::HostRole::Auto) | Some(crate::HostRole::Anchor)) || cfg.repeater_role, cfg.observe_default),
            public_channels: cfg.public_channels.clone(),
            share_open_channels: cfg.share_open_channels,
            public_traffic: cfg.public_traffic,
            open_channels: std::collections::VecDeque::new(),
            public_rx_announce: None,
            next_tele: Instant::now() + Duration::from_secs(5),
            next_tele_save: Instant::now() + Duration::from_secs(300),
            last_forwarded: 0,
            heard_via: HashMap::new(),
            radio_heard: HashMap::new(),
            announce_cache: HashMap::new(),
            name_lookups: HashMap::new(),
            send_every_s: cfg.send_every_s,
            next_radio_announce: Instant::now(),
            passed_on: HashMap::new(),
            key_asked: HashMap::new(),
            client_scan: None,
            modem_radios: HashMap::new(),
            move_trigger: Default::default(),
            movement: Default::default(),
            announce_freshness: announce_freshness::AnnounceFreshness::open(&cfg.data_dir.join("announce-freshness.bin"), unix_now())?,
            bc_dropped: HashMap::new(),
            pid_link: HashMap::new(),
            targeted: HashMap::new(),
            key_answered: HashMap::new(),
            bordercast: !cfg.no_bordercast,
            present: HashMap::new(),
            fetch_asked: HashMap::new(),
            mail_retry: HashMap::new(),
            relay_back_tried: None,
            trunk_peers: HashMap::new(),
            trunk_dropped: HashMap::new(),
            min_peers: cfg.min_peers,
            backbone: cfg.backbone,
            next_peer_try: Instant::now() + Duration::from_secs(20),
            next_status: Instant::now() + Duration::from_secs(60),
            next_contacts_save: Instant::now() + Duration::from_secs(30),
            saved_contacts: 0,
            caps_of: HashMap::new(),
            link_caps: HashMap::new(),
            next_caps_poll: Instant::now() + Duration::from_secs(30),
            no_post_office: cfg.no_post_office,
            history: sensor_history::History::new(&cfg.data_dir, cfg.sensor_history_mb),
            rx_radio: false,
            no_relay: cfg.no_relay,
            mail_quota: cfg.mail_quota_mb as u64 * 1024 * 1024,
            mail_replica_ids: cfg.mail_replica_ids.iter().copied().collect(),
            mail_jobs: Default::default(),
            link_stats: HashMap::new(),
            trunk_bloom: HashMap::new(),
            next_summary: Instant::now() + Duration::from_secs(60),
            auto: (cfg.host_role() == crate::HostRole::Auto).then(|| maarse_core::autorole::AutoRole::new(0)),
            caps: HashMap::new(),
            filebox: FileBox::open(
                cfg.data_dir.join("file-mailbox"),
                cfg.max_file,
                cfg.filebox_per_recipient,
                cfg.filebox_total,
            ),
            last_sealed: Vec::new(),
            data_dir: cfg.data_dir.clone(),
            start: Instant::now(),
            counters: Counters::default(),
            admins: Vec::new(),
            last_control: 0,
            update_route: None,
            control_seen: HashMap::new(),
            inbox: std::collections::VecDeque::new(),
            tx: None,
            dht: Dht {
                table: dht::Table::new(addr),
                store: dht::Store::new(),
                public_ep: cfg.public_addr.clone(),
                seeds: cfg
                    .dht_seeds
                    .iter()
                    .chain(cfg.peers.iter())
                    .cloned()
                    .collect(),
                allowed_endpoints: cfg.dht_seeds.iter().chain(&cfg.peers)
                    .chain(&cfg.dht_private_endpoints).cloned().collect(),
                peers: cfg.peers.iter().cloned().collect(),
                dynamic: HashSet::new(),
                heard: HashMap::new(),
                looked_up: HashMap::new(),
                last_bootstrap: None,
                waiting: HashMap::new(),
                lookups: 0,
                found: 0,
            },
            traffic: traffic::Traffic::default(),
            ext: {
                let mut e = ext::Ext::load(
                    &cfg.data_dir,
                    cfg.mqtt.clone().map(|m| crate::mqtt::Mqtt::spawn(m, format!("maarse-{}", short(&addr)))),
                );
                e.aprs = cfg.aprs.clone().map(crate::aprs::Aprs::new);
                e
            },
            hist: hist::Hist::open(&cfg.data_dir, cfg.history_days),
            persons: person::Persons::load(&cfg.data_dir, &addr),
            mailkeys: mailkey::MailKeys::load(&cfg.data_dir),
            groups: groups::NodeGroups::load(&cfg.data_dir),
            signs: Default::default(),
            file_confirmers: Default::default(),
            dht_hosts: HashSet::new(),
            file_wait_logged: HashSet::new(),
            beacon_deferred_since: None,
            files_done: HashMap::new(),
            files_cancelled: HashMap::new(),
            file_pull: true,
            call_test: calltest::CallTest::load(&cfg.data_dir),
            link_up: HashMap::new(),
            radio_hello: Default::default(),
            asking: Default::default(),
            seqs: seq::Seqs::load(&cfg.data_dir),
            seen: seen::Seen::load(&cfg.data_dir),
            bulletin_keys: cfg.bulletin_keys.clone(),
            alerts: alerts::Alerts::load(cfg)?,
        };
        node.sensors_open();
        // Backbone nodes seen before: a restart finds the network again even
        // when every seed is gone.
        for c in dht::load_contacts(&node.data_dir.join(DHT_CONTACTS_FILE)) {
            if node.dht.public_ep.as_ref() != Some(&c.ep) {
                if !node.dht.seeds.contains(&c.ep) {
                    node.dht.seeds.push(c.ep.clone());
                }
                node.dht.table.insert(c);
            }
        }
        let saved = datafiles::read_text(&node.data_dir, "admins.txt");
        node.admins = saved.lines().filter_map(parse_addr).collect();
        if node.sessions.restored_old_file {
            node.log("sessions.bin does not fit what this computer has written (a restored backup or a moved data folder?): all encryption sessions start again");
        }
        if node.sessions.unprotected {
            node.log("no folder for the restore protection file (set MAARSE_STATE_DIR): encryption sessions are not kept across restarts");
        }
        for p in datafiles::read_contacts(&node.data_dir) {
            node.known.insert(p.address(), p);
        }
        // What other nodes can do (file pull, compressed text, ...), from
        // their announces. Kept on disk: announces come every 10 minutes
        // (later during a file transfer), and without the caps a restarted
        // node took files the slow push way until it heard one.
        let saved = fs::read_to_string(node.data_dir.join(FRIENDS_FILE)).unwrap_or_default();
        node.friends = saved.lines().filter_map(parse_addr).collect();
        let saved = fs::read_to_string(node.data_dir.join(CAPS_FILE)).unwrap_or_default();
        for line in saved.lines() {
            if let Some((a, c)) = line.split_once(' ')
                && let (Some(a), Ok(c)) = (parse_addr(a), c.trim().parse::<u8>())
            {
                node.caps.insert(a, c);
            }
        }
        let saved = datafiles::read_text(&node.data_dir, "channels.txt");
        node.join_channel("public", false);
        if !node.bulletin_keys.is_empty() || node.alerts.active() {
            node.join_channel(bulletin::CHANNEL_NAME, false);
        }
        for line in saved.lines().filter(|l| !l.trim().is_empty()) {
            if let Some((name, key)) = parse_private_line(line) {
                node.join_private_channel(&name, key, false);
            } else {
                node.join_channel(line, false);
            }
        }
        node.load_mailbox();
        node.load_outbox();
        node.group_listen();
        // Regions: the command line wins over the saved ones (regions.txt: one name
        // per line, and optionally the line "!strict").
        if cfg.regions.is_empty() && !cfg.strict_region {
            let saved = datafiles::read_text(&node.data_dir, "regions.txt");
            let strict = saved.lines().any(|l| l.trim() == "!strict");
            let names: Vec<&str> = saved.lines().filter(|l| !l.trim().starts_with('!')).collect();
            node.set_regions(&names.join(","), strict);
        } else {
            node.set_regions(&cfg.regions.join(","), cfg.strict_region);
        }
        node.publish_pages_state();
        Ok(node)
    }

    pub fn address(&self) -> Address {
        self.addr
    }

    pub fn public_identity(&self) -> PublicIdentity {
        self.identity.public()
    }

    /// Our alert issuer key, if we have one.
    pub fn issuer_public(&self) -> Option<PublicIdentity> {
        self.alerts.issuer_public()
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn schedule(&mut self, after: Duration, t: Timer) {
        self.seq += 1;
        self.timer_items.insert(self.seq, t);
        self.timers
            .push(Reverse((Instant::now() + after, self.seq)));
    }

    fn log(&self, msg: impl AsRef<str>) {
        println!("[node] {}", msg.as_ref());
        crate::debug::push("log", serde_json::json!({ "text": msg.as_ref() }));
    }

    // ---------- main loop ----------

    pub fn run(mut self, rx: Receiver<In>, tx: Sender<In>) {
        if let Some(a) = self.ext.aprs.as_mut() {
            a.start(tx.clone());
        }
        self.tx = Some(tx);
        self.schedule(Duration::from_secs(1), Timer::Announce);
        self.schedule(Duration::from_millis(500), Timer::Dht);
        self.schedule(HOUSEKEEPING_EVERY, Timer::Housekeeping);
        if self.observers.target.is_some() {
            self.schedule(crate::observe::FLUSH, Timer::Observe);
        }
        loop {
            let wait = self
                .timers
                .peek()
                .map(|Reverse((t, _))| t.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_secs(1));
            match rx.recv_timeout(wait) {
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(wait.min(Duration::from_millis(200)));
                }
            }
            self.fire_timers();
        }
    }

    fn fire_timers(&mut self) {
        let now = Instant::now();
        while let Some(Reverse((t, seq))) = self.timers.peek().copied() {
            if t > now {
                break;
            }
            self.timers.pop();
            match self.timer_items.remove(&seq) {
                Some(Timer::Tx { packet, id, only, why }) => {
                    if self.cancelled.remove(&id) {
                        crate::debug::push("router", serde_json::json!({"action": "not sent", "pid": format!("{id:016x}"), "why": "flood cancelled: neighbours already sent it"}));
                    } else if !self.defer_beacon(&packet, id, only) {
                        self.send_links_why(&packet, only, why);
                    }
                }
                Some(Timer::FileCheck(file_id)) => self.file_resend_check(file_id),
                Some(Timer::PullCheck(file_id)) => self.pull_check(file_id),
                Some(Timer::Tick) => {
                    self.tick_at = None;
                    let actions = self.router.tick(self.now_ms());
                    self.apply(actions.into_iter().collect());
                }
                Some(Timer::Announce) => {
                    self.periodic_announce();
                    self.schedule(ANNOUNCE_EVERY, Timer::Announce);
                }
                Some(Timer::Housekeeping) => {
                    self.housekeeping();
                    self.schedule(HOUSEKEEPING_EVERY, Timer::Housekeeping);
                }
                Some(Timer::CallTest) => self.call_test_tick(),
                Some(Timer::Dht) => {
                    self.dht_maintain();
                    self.schedule(DHT_EVERY, Timer::Dht);
                }
                Some(Timer::Observe) => {
                    self.flush_observations();
                    self.schedule(crate::observe::FLUSH, Timer::Observe);
                }
                None => {}
            }
        }
    }

    fn handle(&mut self, msg: In) {
        match msg {
            In::Aprs(p) => self.on_aprs(*p),
            In::LinkUp { id, name, tx } => {
                self.log(format!("link up: {name}"));
                self.link_up.insert(id, Instant::now());
                if crate::extra_links::is_backbone(&name) {
                    self.group_link_up();
                    self.internet_link_up();
                    let _ = tx.send(self.region_hello());
                    // A backbone link came up (perhaps a split healed):
                    // republish everything we can reach at the next maintenance.
                    for heard in self.dht.heard.values_mut() {
                        heard.published = None;
                    }
                }
                let backbone = crate::extra_links::is_backbone(&name);
                self.links.insert(id, (name, tx));
                if backbone {
                    self.announce_on(Only::Backbone);
                    self.hello_to_internet();
                } else {
                    self.radio_link_up(id);
                }
                self.broadcast_log(format!("Link up ({} in total)", self.links.len()));
            }
            In::LinkRegions { id, strict, regions } => {
                if let Some((name, _)) = self.links.get(&id) {
                    self.log(format!("{name}: regions {regions:04x?}{}", if strict { " (strict)" } else { "" }));
                }
                self.link_regions.insert(id, (strict, regions));
            }
            In::LinkDown { id } => {
                self.radio_link_down(id);
                self.pid_link.retain(|_, (l, _)| *l != id);
                self.modem_radios.remove(&id);
                self.link_regions.remove(&id);
                self.link_up.remove(&id);
                self.link_caps.remove(&id);
                self.heard_via.retain(|_, v| v.0 != id);
                if let Some((name, _)) = self.links.remove(&id) {
                    self.log(format!("link down: {name}"));
                    self.broadcast_log(format!("Link down ({} left)", self.links.len()));
                }
            }
            In::ObservationReport(report) => self.observers.receive(&self.identity, &report, &self.known),
            In::ForgetNode(addr) => self.forget_node(&addr),
            In::AnnounceNow => {
                self.announce();
                self.broadcast_log("Announce sent (asked for in the dashboard)".to_string());
            }
            In::Packet { data, snr, link, open_channel } => {
                self.rx_radio = self.links.get(&link).is_some_and(|(n, _)| !crate::extra_links::is_backbone(n));
                // Blocked nodes (guard.rs): nothing to, from or about them.
                if let Ok((h, _)) = Header::decode(&data)
                    && crate::guard::node_blocked(&h.dest)
                {
                    return;
                }
                self.radio_answered(link);
                if self.links.get(&link).is_some_and(|(n, _)| quiet::local_radio(n)) && deaf_to_direct(&data) {
                    return;
                }
                self.counters.packets_in += 1;
                self.counters.bytes_in += data.len() as u64;
                // A scan is for radios in direct reach: one from the internet is not answered, listed or passed on.
                if maarse_core::scan::is_scan(&data) && !self.links.get(&link).is_some_and(|(n, _)| quiet::local_radio(n)) {
                    return;
                }
                if let Ok(packet) = Packet::decode(&data) {
                    if let Some(channel) = open_channel.filter(|channel| channel.is_for(&packet.header)) {
                        self.open_channels.retain(|known| known.route() != channel.route());
                        self.open_channels.truncate(255);
                        self.open_channels.push_front(channel);
                    }
                    let announce = self.public_traffic && packet.header.ptype == PacketType::Announce;
                    let open = self.record_open_channel(&packet);
                    if (announce || open || self.observers.enabled())
                        && let Some((name, _)) = self.links.get(&link)
                    {
                        let measured = ["serial ", "wifi-modem", "modem ", "trunk "].iter().any(|prefix| name.starts_with(prefix)).then_some(snr);
                        let sample = crate::observe::Sample::new(&packet, link_kind(name), false, measured);
                        if announce {
                            self.public_rx_announce = Some(sample);
                        }
                        self.observers.record(self.addr, sample, !announce && (open || self.observers.collecting()));
                    }
                }
                self.learn_pid_link(&data, link);
                {
                    let c = self.link_stats.entry(link).or_default();
                    c[0] += 1;
                    c[2] += data.len() as u64;
                    let mut f = crate::debug::packet_fields(&data);
                    f["link"] = self.links.get(&link).map(|(n, _)| n.clone()).unwrap_or_default().into();
                    // The SNR means something only on a radio link (an internet link reports a fixed value).
                    f["snr"] = if self.links.get(&link).is_some_and(|(n, _)| link_kind(n) == "radio") { snr.into() } else { serde_json::Value::Null };
                    let named = self.links.get(&link).map(|(n, _)| (n.clone(), link_kind(n)));
                    if crate::web::PUBLIC_TRAFFIC.load(std::sync::atomic::Ordering::Relaxed)
                        && f.get("pid").is_some()
                        && let Some((_, kind)) = &named
                    {
                        crate::debug::count_public_packet(false, kind);
                        crate::public_history::count(false, kind, f.get("ptype").and_then(|v| v.as_str()).unwrap_or("?"));
                    }
                    crate::debug::push("rx", f);
                    if let (Some(t), Some(n)) = (self.tele.as_mut(), named) {
                        t.packet(false, &[n], &data, Some(snr));
                    }
                }
                if self
                    .links
                    .get(&link)
                    .is_some_and(|(n, _)| n.starts_with("serial ") || n.starts_with("wifi-modem"))
                {
                    // A LoRa modem (USB or Wi-Fi): the SNR is real.
                    self.counters.last_snr = Some(snr);
                }
                // Only route requests with a valid proof of work trigger lookups.
                if let Ok(p) = Packet::decode(&data)
                    && p.header.ptype == PacketType::PathRequest
                    && stamp::verify(p.header.ptype, &p.header.dest, p.payload).is_ok()
                {
                    let h = p.header;
                    self.dht_maybe_lookup(h.dest);
                }
                if self.links.get(&link).is_some_and(|(n, _)| n.starts_with("trunk "))
                    && let Ok(p) = Packet::decode(&data)
                    && p.header.hops == 0
                {
                    match p.header.ptype {
                        PacketType::Hello | PacketType::Announce => {
                            self.trunk_peers.entry(link).or_default().insert(p.header.dest);
                        }
                        PacketType::Summary if p.payload.len() >= maarse_core::bloom::BYTES => {
                            self.trunk_bloom.insert(link, (p.payload.to_vec(), Instant::now()));
                        }
                        _ => {}
                    }
                }
                let now = self.now_ms();
                let before = self.router.stats;
                let actions = self.router.on_receive(&data, snr, now);
                // Anything but a radio modem or a LoRa trunk came over the internet.
                if !self.links.get(&link).is_some_and(|(n, _)| ["serial ", "wifi-modem", "trunk "].iter().any(|p| n.starts_with(p))) {
                    self.router.info.via = maarse_core::router::VIA_INTERNET;
                }
                self.traffic_rx_outcome(&data, &before, &actions);
                self.rx_link = Some(link);
                self.rx_snr = Some(snr);
                self.apply(actions.into_iter().collect());
                self.router.info.known = false;
                self.rx_link = None;
                self.public_rx_announce = None;
                if self.router.take_mail_hint() {
                    self.mail_hint(link);
                }
                if self.router.take_relay_back() {
                    self.retry_waiting_soon();
                }
            }
            In::ClientUp { id, tx } => {
                self.clients.insert(id, tx);
                self.greet(id);
            }
            In::ClientDown { id } => {
                self.clients.remove(&id);
                self.uploads.retain(|(c, _), _| *c != id);
            }
            In::DhtRequest { data, challenge, reply } => {
                let response = self.dht_serve(&data);
                let response = match challenge {
                    Some(challenge) => dht::sign_reply(&self.identity, &challenge, &data, response),
                    None => response,
                };
                let _ = reply.send(response);
            }
            In::TunPacket(p) => self.on_tun_packet(&p),
            In::LinkCaps { id, caps } => {
                if let Some((name, _)) = self.links.get(&id) {
                    self.log(format!(
                        "{name}: {} v{}{}{}{}",
                        if caps.server { "server" } else { "host" },
                        caps.version,
                        if caps.radio { ", radio" } else { "" },
                        if caps.post_office { ", post office" } else { ", no post office" },
                        if caps.relay { ", relay" } else { "" }
                    ));
                }
                self.link_caps.insert(id, caps);
            }
            In::DhtCaps { id, caps } => {
                if let Some(c) = caps {
                    self.caps_of.insert(id, (c, Instant::now()));
                }
            }
            In::ModemFrame { link, frame } => {
                self.radio_answered(link);
                let name = self.links.get(&link).map(|(n, _)| n.clone()).unwrap_or_default();
                match Event::decode(&frame) {
                    Ok(Event::Stats { items }) => {
                        let items: Vec<(u8, i32)> = items.iter().map(|(k, v)| (*k, *v)).collect();
                        crate::debug::push("modem", serde_json::json!({"link": name, "stats": items.len()}));
                        self.traffic.modem.insert(link, (items.clone(), Instant::now()));
                        if let Some(t) = self.tele.as_mut() {
                            t.modem_stats(&name, &items);
                        }
                    }
                    // GPS details, spectrum rows and a spectrum recording (state, and the file the radio hands over) go to
                    // the clients as they are. A radio in modem mode does not receive files from the air, so a file
                    // event from it can only be its own recording.
                    Ok(ev @ (Event::Gps { .. } | Event::Sweep { .. } | Event::SweepRecState { .. } | Event::Tone { .. } | Event::ToneKinds { .. } | Event::FileIncoming { .. } | Event::FileChunk { .. } | Event::FileDone { .. })) => {
                        let f = ev.encode().to_vec();
                        for tx in self.clients.values() {
                            let _ = tx.send(f.clone());
                        }
                    }
                    Ok(Event::Radio(cfg)) => {
                        self.modem_radios.insert(link, cfg);
                        if let Some(t) = self.tele.as_mut() {
                            t.modem_radio(&name, format!("{:.3} MHz, SF{}, BW {} kHz, CR4/{}, {} dBm, duty {} ‰", cfg.freq_hz as f64 / 1e6, cfg.sf, cfg.bw_hz / 1000, cfg.cr, cfg.tx_power_dbm, cfg.duty_permille));
                        }
                    }
                    _ => {}
                }
            }
            In::MailReplicated { msg_id } => self.mark_mail_deposited(msg_id),
            In::GroupStored { done } => self.group_stored(done),
            In::HistorySent { sent, registered } => self.history_sent(sent, registered),
            In::HistoryFetched { server, slot, after, key, items } => self.history_fetched(server, slot, after, key, items),
            In::GroupFetched { id, replica, key, items } => self.group_fetched(id, replica, key, items),
            In::MailFetched { recipient, items } if self.person_mail_fetched(recipient, &items) => {}
            In::MailFetched { recipient, items } if recipient == self.addr => self.open_own_mail(items),
            In::MailFetched { recipient, items } => {
                let n = items.len();
                for sealed in items {
                    // Fetched to hand over to a recipient on our radio: kept
                    // for delivery even without a post office here.
                    self.store_mail_local(recipient, sealed, false, true);
                }
                if n > 0 {
                    self.log(format!("post office: fetched {n} message(s) for {} from the replicas", short(&recipient)));
                    self.flush_mailbox(recipient);
                }
            }
            In::DhtDone {
                target,
                publish,
                result,
            } => self.dht_done(target, publish, result),
            In::DhtCheckDone { client, req, lines } => {
                let n = lines.len();
                for (i, (level, text)) in lines.into_iter().enumerate() {
                    self.send_client(client, &Event::DhtLine { req, level, last: i + 1 == n, text: maarse_core::companion::text(text.as_bytes()) });
                }
            }
            In::NodeRestarting { node } => self.node_restarting(node),
            In::ClientFrame { id, frame } if is_get_backbones(&frame) => self.backbones(id),
            In::ClientFrame { id, frame } if crate::history::is_history_command(&frame) => {
                self.hist_command(id, &frame)
            }
            In::ClientFrame { id, frame } => match Command::decode(&frame) {
                Ok(cmd) => self.command(id, cmd),
                Err(_) => self.send_client(
                    id,
                    &Event::Error {
                        req: 0,
                        code: error_code::BAD_FRAME,
                        text: text(b"invalid frame"),
                    },
                ),
            },
        }
    }

    // ---------- transmission ----------

    /// Notes which link a path ID is behind (see `pid_link`).
    fn learn_pid_link(&mut self, data: &[u8], link: LinkId) {
        let Ok((h, _)) = Header::decode(data) else { return };
        let pid = match (&h.path, h.ptype) {
            (None, PacketType::Hello | PacketType::Announce) if h.hops == 0 => Some(h.dest.path_id()),
            // A route search records its forwarders: the last one sent it to us.
            (Some(p), PacketType::PathRequest) => p.last().copied(),
            // Source routed: `hops` is the next forwarder's index, so the
            // previous one is just before it.
            (Some(p), _) if h.hops > 0 => p.get(h.hops as usize - 1).copied(),
            _ => None,
        };
        if let Some(pid) = pid {
            if self.pid_link.len() > 50_000 {
                self.pid_link.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(3600));
            }
            self.pid_link.insert(pid, (link, Instant::now()));
        }
    }

    /// The one link a routed packet should go out on, if it is known: the
    /// next forwarder's (`path[hops]`), or the destination's at the end of
    /// the path. Floods and route searches go everywhere as before.
    fn next_hop_link(&self, h: &Header) -> Option<LinkId> {
        let path = h.path.as_ref()?;
        if h.ptype == PacketType::PathRequest {
            return None;
        }
        let fresh = |l: &(LinkId, Instant)| (l.1.elapsed() < Duration::from_secs(1800) && self.links.contains_key(&l.0)).then_some(l.0);
        match path.get(h.hops as usize) {
            Some(pid) => self.pid_link.get(pid).and_then(fresh),
            None => self.heard_via.get(&h.dest).filter(|v| self.links.contains_key(&v.0)).map(|v| v.0),
        }
    }

    #[cfg(test)]
    fn send_links(&mut self, packet: &[u8]) {
        self.send_links_only(packet, Only::All);
    }

    /// Bordercast (after ZRP): should a request that came in over the
    /// backbone stay off our radio? Yes unless its destination was heard
    /// over our own radio, or this is a second request for it.
    fn backbone_only(&mut self, packet: &[u8]) -> bool {
        if !self.bordercast {
            return false;
        }
        let Some(link) = self.rx_link else { return false };
        if !self.links.get(&link).is_some_and(|(n, _)| crate::extra_links::is_backbone(n)) {
            return false;
        }
        let Ok((h, _)) = Header::decode(packet) else { return false };
        if !matches!(h.ptype, PacketType::PathRequest | PacketType::KeyRequest) {
            return false;
        }
        if self.heard_via.get(&h.dest).is_some_and(|(_, tcp, _)| !tcp) {
            return false;
        }
        self.bc_dropped.retain(|_, t| t.elapsed() < BORDERCAST_REPEAT);
        if self.bc_dropped.remove(&h.dest).is_some() {
            return false;
        }
        self.bc_dropped.insert(h.dest, Instant::now());
        true
    }

    /// A key request heard over the radio for a node whose announce we
    /// keep: send that announce on the radio (the node itself may be far).
    fn answer_key_request(&mut self, dest: Address) {
        let from_radio = self
            .rx_link
            .and_then(|l| self.links.get(&l))
            .is_some_and(|(n, _)| !crate::extra_links::is_backbone(n));
        if !from_radio || self.key_answered.get(&dest).is_some_and(|t| t.elapsed() < KEY_ANSWER_EVERY) {
            return;
        }
        let Some(payload) = self.announce_cache.get(&dest) else { return };
        let mut body = maarse_core::router::Buf::from_slice(payload).unwrap_or_default();
        if !stamp::append(PacketType::Announce, &dest, &mut body) {
            return;
        }
        let Ok(packet) = maarse_core::packet::encode(&Header::new(PacketType::Announce, dest), &body) else { return };
        self.key_answered.insert(dest, Instant::now());
        self.log(format!("key request for {}: sent its announce", short(&dest)));
        self.send_links_only(&packet, Only::Radio);
    }

    /// Trunks (long-distance LoRa links) are a backup, like a floating
    /// static route: routed packets cross only when the trunk is their next
    /// hop, alerts and bulletins always, our own hellos and announces, and
    /// path or key requests only when TCP cannot reach the other end and
    /// the destination is not known on this side (else on a second
    /// request). Nothing else: a 10 % LoRa channel carries about one packet
    /// every two seconds. maarse-sim (docs/denmark/README.md, "Long-distance
    /// LoRa trunks"): without internet a third more messages across the
    /// water, with losses near zero; letting every flood across saturates it.
    fn trunk_allows(&mut self, link: LinkId, packet: &[u8]) -> bool {
        let Ok(p) = Packet::decode(packet) else { return false };
        let h = &p.header;
        let peers = self.trunk_peers.get(&link).cloned().unwrap_or_default();
        if let Some(path) = &h.path
            && h.ptype != PacketType::PathRequest
        {
            // Next hop at the far end, or the path is used up: then it is for
            // the anchor at the far end (two hosts facing each other across a
            // trunk are anchors with an empty leg between them).
            return match path.get(h.hops as usize) {
                Some(next) => peers.iter().any(|a| a.path_id() == *next),
                None => !peers.is_empty(),
            };
        }
        match h.ptype {
            PacketType::Hello | PacketType::Announce => h.dest == self.addr,
            PacketType::Channel => h.dest == bulletin::channel(),
            PacketType::PathRequest | PacketType::KeyRequest => {
                // TCP reaches the other end: stay off the trunk.
                let tcp_up = self.links.values().any(|(n, _)| crate::extra_links::is_backbone(n));
                if tcp_up && peers.iter().any(|a| self.heard_via.get(a).is_some_and(|(_, tcp, _)| *tcp)) {
                    return false;
                }
                // The far end's summary says who is behind the trunk.
                if let Some((bits, t)) = self.trunk_bloom.get(&link)
                    && t.elapsed() < Duration::from_secs(1800)
                {
                    if maarse_core::bloom::contains(bits, &h.dest) {
                        return true;
                    }
                    self.trunk_dropped.retain(|_, t| t.elapsed() < TRUNK_REPEAT);
                    if self.trunk_dropped.remove(&h.dest).is_some() {
                        return true;
                    }
                    self.trunk_dropped.insert(h.dest, Instant::now());
                    return false;
                }
                let here = self
                    .heard_via
                    .get(&h.dest)
                    .is_some_and(|(l, tcp, _)| !*tcp && *l != link && !self.links.get(l).is_some_and(|(n, _)| n.starts_with("trunk ")));
                if !here {
                    return true;
                }
                self.trunk_dropped.retain(|_, t| t.elapsed() < TRUNK_REPEAT);
                if self.trunk_dropped.remove(&h.dest).is_some() {
                    return true;
                }
                self.trunk_dropped.insert(h.dest, Instant::now());
                false
            }
            _ => false,
        }
    }

    fn open_channel_name(&self, header: &Header) -> Option<crate::observe::PublicChannel> {
        if header.ptype != PacketType::Channel || header.path.is_some() {
            return None;
        }
        self.channels.get(&header.dest)
            .and_then(|(name, key)| crate::observe::PublicChannel::from_local(name, key, header))
            .or_else(|| self.open_channels.iter().find(|channel| channel.is_for(header)).cloned())
    }

    fn record_open_channel(&self, packet: &Packet<'_>) -> bool {
        if packet.header.ptype != PacketType::Channel {
            return false;
        }
        if let Some(channel) = self.public_channels.iter().find(|channel| channel.is_for(&packet.header)) {
            return channel.record(packet);
        }
        self.share_open_channels
            && self.open_channel_name(&packet.header)
                .or_else(|| crate::observe::PublicChannel::builtin(&packet.header))
                .is_some_and(|channel| channel.record(packet))
    }

    /// A trace route asked to use only the radio or only the internet links
    /// (companion command 0x20, `via`) keeps its path request and probe on that kind of
    /// link for a minute; everything else goes where it always went.
    fn forced_only(&mut self, packet: &[u8], only: Only) -> Only {
        if only != Only::All || self.ext.forced.is_empty() {
            return only;
        }
        self.ext.forced.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(60));
        let Ok((h, _)) = Header::decode(packet) else { return only };
        if !matches!(h.ptype, PacketType::PathRequest | PacketType::Probe) {
            return only;
        }
        self.ext.forced.get(&h.dest).map_or(only, |(o, _)| *o)
    }

    fn send_links_only(&mut self, packet: &[u8], only: Only) {
        self.send_links_why(packet, only, None);
    }

    /// [`Node::send_links_only`] with the caller's reason for the choice of
    /// links, for the Traffic view (node/traffic.rs). The reason, and why
    /// each link that was left out was left out, go into the `tx` event.
    fn send_links_why(&mut self, packet: &[u8], only: Only, why: Option<&'static str>) {
        let asked = only;
        let only = self.forced_only(packet, only);
        // Decide for the trunks first (needs &mut self).
        let trunk_ids: Vec<LinkId> = self.links.iter().filter(|(_, (n, _))| n.starts_with("trunk ")).map(|(id, _)| *id).collect();
        let mut trunk_skip: HashSet<LinkId> = HashSet::new();
        for id in trunk_ids {
            if only == Only::Link(id) {
                continue;
            }
            if only == Only::Backbone || !self.trunk_allows(id, packet) {
                trunk_skip.insert(id);
            }
        }
        let header = Header::decode(packet).ok().map(|(h, _)| h);
        // A routed packet goes only to the link of its next hop, if known
        // (before, it went out on every backbone link).
        let mut target = header.as_ref().filter(|_| only != Only::LocalRadio).and_then(|h| self.next_hop_link(h));
        let mut retry = false;
        if target.is_some() {
            let pid = maarse_core::dedup::packet_id(header.as_ref().unwrap().ptype, &header.as_ref().unwrap().dest, packet);
            self.targeted.retain(|_, t| t.elapsed() < Duration::from_secs(10));
            if self.targeted.insert(pid, Instant::now()).is_some() {
                target = None; // a retry: everywhere, as before
                retry = true;
            }
        }
        let region = header.as_ref().map_or(0, |h| h.region);
        // File chunks to a recipient reached over TCP are not sent out over
        // a LoRa modem (they would only occupy the channel).
        let tcp_only = header
            .as_ref()
            .is_some_and(|h| h.ptype == PacketType::Fragment && self.path_kind(&h.dest) == PathKind::Tcp);
        let mut sent_to: Vec<(LinkId, String)> = Vec::new();
        // Links left out, and why (the Traffic view).
        let mut skipped: Vec<(String, String)> = Vec::new();
        let scan = maarse_core::scan::is_scan(packet);
        let descriptor = header.as_ref().and_then(|header| self.open_channel_name(header)).map(|channel| channel.frame());
        let decoded = if self.observers.enabled() || self.share_open_channels || !self.public_channels.is_empty() {
            Packet::decode(packet).ok()
        } else {
            None
        };
        let mut open = None;
        let (own, urgent) = (self.addr, bulletin::channel());
        for (id, (name, tx)) in &self.links {
            let mut skip = |why: &str| skipped.push((name.clone(), why.to_string()));
            // A satellite link is very slow and costs money per message: only priority traffic crosses it.
            if crate::satellite::is_satellite(name) && !maarse_hostrules::satlink::allowed(packet, &urgent, &own) {
                skip("satellite: only acknowledgements, routed direct messages, alerts and our own announce cross it");
                continue;
            }
            if only == Only::LocalRadio && !quiet::local_radio(name) {
                skip("a direct probe stays on our own radios");
                continue;
            }
            if trunk_skip.contains(id) {
                skip(if only == Only::Backbone { "trunk: internet links only" } else { "trunk: a backup link; only routed packets, alerts and needed searches cross it" });
                continue;
            }
            if target.is_some_and(|t| t != *id) && only != Only::Link(*id) {
                skip("not the next hop's link");
                continue;
            }
            if let Only::Link(l) = only
                && l != *id
            {
                skip("meant for one other link only");
                continue;
            }
            let backbone = crate::extra_links::is_backbone(name);
            // Scans go to radios in our own surroundings only.
            if scan && !quiet::local_radio(name) {
                skip("scans stay on our own radios");
                continue;
            }
            if (tcp_only || only == Only::Backbone) && !backbone {
                skip("kept off the radio");
                continue;
            }
            if only == Only::Radio && backbone {
                skip("radio links only");
                continue;
            }
            // Floods with a region only to peers that serve the region.
            if region != 0
                && let Some((strict, regions)) = self.link_regions.get(id)
                && !maarse_core::region::forwards(regions, *strict, region)
            {
                skip(&format!("the peer does not serve region {region}"));
                continue;
            }
            let queued = if let Some(name) = &descriptor
                && self.link_caps.get(id).is_some_and(|caps| caps.open_channel_names)
            {
                tx.send_named_channel(packet.to_vec(), name.clone())
            } else {
                tx.send(packet.to_vec()).is_ok()
            };
            if queued && let Some(decoded) = &decoded {
                let open = *open.get_or_insert_with(|| self.record_open_channel(decoded));
                if open || self.observers.enabled() {
                    let sample = crate::observe::Sample::new(decoded, link_kind(name), true, None);
                    self.observers.record(self.addr, sample, open || self.observers.collecting());
                }
            }
            if queued && header.is_some() && crate::web::PUBLIC_TRAFFIC.load(std::sync::atomic::Ordering::Relaxed) {
                crate::debug::count_public_packet(true, link_kind(name));
                if let Some(h) = &header {
                    crate::public_history::count(true, link_kind(name), &format!("{:?}", h.ptype));
                }
            }
            if !queued {
                skipped.push((name.clone(), "the link's queue is full or closed".into()));
            }
            self.counters.packets_out += 1;
            self.counters.bytes_out += packet.len() as u64;
            sent_to.push((*id, name.clone()));
        }
        if crate::debug::enabled() {
            let mut f = crate::debug::packet_fields(packet);
            let failed = |n: &String| skipped.iter().any(|(s, _)| s == n);
            f["links"] = sent_to.iter().filter(|(_, n)| !failed(n)).map(|(_, n)| n.clone()).collect::<Vec<_>>().into();
            f["link_kinds"] = sent_to.iter().filter(|(_, n)| !failed(n)).map(|(_, n)| link_kind(n)).collect::<Vec<_>>().into();
            f["skipped"] = skipped.iter().map(|(n, w)| serde_json::json!({"link": n, "why": w})).collect::<Vec<_>>().into();
            f["skipped_trunks"] = trunk_skip.len().into();
            f["own"] = self.rx_link.is_none().into();
            f["from_link"] = self.link_name(self.rx_link).into();
            let target_name = target.and_then(|t| self.links.get(&t)).map(|(n, _)| n.clone());
            let reason: String = if let Some(w) = why {
                w.into()
            } else if let Only::Link(_) = only {
                "one link only (a trunk summary)".into()
            } else if only != asked {
                format!("a trace route asked to use only the {} links", if only == Only::Radio { "radio" } else { "internet" })
            } else if let Some(name) = target_name {
                match header.as_ref().and_then(|h| h.path.as_ref().map(|p| (p.get(h.hops as usize).copied(), h.dest))) {
                    Some((Some(next), _)) => format!("routed: the next hop {next:04x} was last heard on {name}, so only there"),
                    _ => format!("routed: the destination was last heard on {name}, so only there"),
                }
            } else if retry {
                "a resend of a routed packet: on every link, in case the first link failed".into()
            } else if tcp_only {
                "a file chunk to a recipient reached over the internet: internet links only, to keep the radio free".into()
            } else if only == Only::Radio {
                "radio links only (an announce from our cache, answering a key search heard on the radio)".into()
            } else if only == Only::Backbone {
                "internet links only".into()
            } else if only == Only::LocalRadio {
                "a direct probe: on our own radios".into()
            } else if header.as_ref().is_some_and(|h| h.ptype == PacketType::PathRequest) {
                "route search: on every link at once; the first reply decides the route".into()
            } else if header.as_ref().is_some_and(|h| h.path.is_some()) {
                "routed, but the next hop is not tied to one of our links: on every link".into()
            } else if scan {
                "scan: on our own radios".into()
            } else {
                "flood (no route needed): on every link".into()
            };
            f["why"] = if self.links.is_empty() { "no link is up: nothing was sent".into() } else { reason.into() };
            crate::debug::push("tx", f);
        }
        if let Some(t) = self.tele.as_mut()
            && !sent_to.is_empty()
        {
            let named: Vec<(String, &'static str)> = sent_to.iter().map(|(_, n)| (n.clone(), link_kind(n))).collect();
            t.packet(true, &named, packet, None);
        }
        // A routed packet that went only to its next hop over TCP has arrived there. That link cannot be
        // overheard, so the router would otherwise send it again after the hop timeout.
        if let Some(h) = &header
            && let Some(path) = &h.path
            && (h.hops as usize) < path.len()
            && let Some((_, name)) = sent_to.iter().find(|(id, _)| Some(*id) == target)
            && name.starts_with("tcp")
            && !skipped.iter().any(|(failed, _)| failed == name)
            && let Ok(decoded) = Packet::decode(packet)
        {
            self.router.hop_delivered(maarse_core::dedup::packet_id(h.ptype, &h.dest, decoded.payload));
        }
        for (id, _) in sent_to {
            let c = self.link_stats.entry(id).or_default();
            c[1] += 1;
            c[3] += packet.len() as u64;
        }
    }

    /// Sends a channel or group message of our own. It is flooded once and never
    /// resent, so over a radio it does not start while the one before it may still
    /// be repeated by the neighbours.
    fn apply_channel(&mut self, mut actions: Vec<Action>) {
        if self.links.values().any(|(name, _)| quiet::local_radio(name)) {
            let wait = channel_wait(&mut self.own_channel_free, Instant::now()).as_millis() as u32;
            for a in &mut actions {
                if let Action::Transmit { delay_ms, .. } = a {
                    *delay_ms += wait;
                }
            }
        }
        self.apply(actions);
    }

    fn apply(&mut self, actions: Vec<Action>) {
        for a in &actions {
            let ev = match a {
                Action::Transmit { packet, delay_ms, id } if *delay_ms > 0 => Some(serde_json::json!({
                    "action": "planned",
                    "pid": format!("{id:016x}"),
                    "ptype": Header::decode(packet).ok().map(|(h, _)| format!("{:?}", h.ptype)),
                    "delay_ms": delay_ms,
                    "why": format!("sent after {delay_ms} ms (a flood waits for a time slot, so that neighbours that already sent it can cancel ours)"),
                })),
                Action::Transmit { .. } => None,
                Action::Deliver { ptype, dest, hops, payload, .. } => {
                    Some(serde_json::json!({"action": "deliver", "ptype": format!("{ptype:?}"), "dest": crate::debug::hex(&dest.0), "hops": hops, "size": payload.len(), "link": self.link_name(self.rx_link)}))
                }
                // The ack event (node/traffic.rs) says more.
                Action::Acked { .. } => None,
                Action::RouteLearned { dest, hops } => Some(serde_json::json!({"action": "route learned", "dest": crate::debug::hex(&dest.0), "hops": hops, "link": self.link_name(self.rx_link), "reach": self.reach_of(dest)})),
                Action::Cancel { id } => Some(serde_json::json!({"action": "flood cancelled (neighbours already sent it)", "pid": format!("{id:016x}")})),
                other => {
                    let s = format!("{other:?}");
                    Some(serde_json::json!({"action": s.chars().take(80).collect::<String>()}))
                }
            };
            if let Some(t) = self.tele.as_mut() {
                match a {
                    Action::Transmit { .. } => {}
                    Action::Deliver { .. } => t.router_event("delivered"),
                    Action::Acked { .. } => t.router_event("our message acknowledged"),
                    Action::RouteLearned { .. } => t.router_event("route learned"),
                    Action::Cancel { .. } => t.router_event("flood cancelled"),
                    other => t.router_event(format!("{other:?}").split([' ', '{', '(']).next().unwrap_or("other")),
                }
            }
            if let Some(e) = ev {
                crate::debug::push("router", e);
            }
        }
        for a in actions {
            match a {
                Action::Transmit {
                    packet,
                    delay_ms,
                    id,
                } => {
                    if let Ok((h, _)) = Header::decode(&packet)
                        && h.ptype == PacketType::PathRequest
                    {
                        if self.rx_link.is_none() && crate::debug::enabled() {
                            crate::debug::push("router", serde_json::json!({
                                "action": "route search",
                                "dest": crate::debug::hex(&h.dest.0),
                                "pid": format!("{id:016x}"),
                                "why": "no usable route: a path request goes out, and the DHT is asked where the node is",
                                "reach": self.reach_of(&h.dest),
                            }));
                        }
                        self.dht_maybe_lookup(h.dest);
                    }
                    let bordercast = self.backbone_only(&packet);
                    let quiet = !bordercast && self.passed_on_recently(&packet);
                    let only = if bordercast || quiet { Only::Backbone } else { Only::All };
                    let why = if bordercast {
                        Some(traffic::WHY_BORDERCAST)
                    } else if quiet {
                        Some(traffic::WHY_PASSED_ON)
                    } else {
                        None
                    };
                    if self.defer_beacon(&packet, id, only) {
                        // waits for the file transfer (see defer_beacon)
                    } else if delay_ms == 0 {
                        self.send_links_why(&packet, only, why);
                    } else {
                        let t = Timer::Tx {
                            packet: packet.to_vec(),
                            id,
                            only,
                            why,
                        };
                        self.schedule(Duration::from_millis(delay_ms as u64), t);
                    }
                }
                Action::Cancel { id } => {
                    self.cancelled.insert(id);
                }
                Action::Deliver {
                    ptype,
                    dest,
                    payload,
                    hops,
                    region,
                } => self.on_deliver_in(ptype, dest, &payload, hops, region),
                Action::RouteLearned { dest, hops } => {
                    self.broadcast(&Event::RouteLearned { dest, hops });
                    self.flush_mailbox(dest);
                }
                Action::Acked { msg_id } => {
                    let msg_id = self.original_of(msg_id);
                    self.traffic_acked(msg_id);
                    self.confirm_chain(msg_id);
                    self.drop_own_copy(msg_id);
                    self.on_acked(msg_id)
                }
                Action::CarryAcked { msg_id } => {
                    let msg_id = self.original_of(msg_id);
                    self.confirm_chain(msg_id);
                    self.on_carry_acked(msg_id)
                }
                Action::SignedAck { msg_id, signature } => self.on_signed_ack(msg_id, &signature),
                Action::ScanAnswer { from, role, snr_db, up_snr_db, moving } => self.on_scan_answer(from, role, snr_db, up_snr_db, moving),
            }
        }
        if let Some(d) = self.router.next_deadline()
            && self.tick_at.is_none_or(|t| d < t)
        {
            self.tick_at = Some(d);
            let after = Duration::from_millis(d.saturating_sub(self.now_ms()));
            self.schedule(after, Timer::Tick);
        }
    }

    /// Announce everywhere: something changed, or somebody asked.
    fn announce(&mut self) {
        self.announce_on(Only::All);
    }

    fn announce_on(&mut self, only: Only) {
        let app = self.app_data();
        let Some(payload) = self.identity.announce(unix_now(), &app) else {
            return;
        };
        // Proof of work (about 4,096 attempts, under 1 ms on a PC).
        let mut stamped = payload.clone();
        if !stamp::append(PacketType::Announce, &self.addr, &mut stamped) {
            return;
        }
        let header = Header::new(PacketType::Announce, self.addr);
        if let Ok(pkt) = encode(&header, &stamped) {
            self.send_links_only(&pkt, only);
        }
        self.note_self(payload.to_vec());
        if only != Only::Backbone {
            self.radio_announced();
        }
    }

    /// Encrypts and sends a direct message. Returns the message's ID.
    fn send_sealed(
        &mut self,
        dest: Address,
        plain: &[u8],
        kind: Pending,
    ) -> Result<u64, &'static str> {
        let recipient = *self
            .known
            .get(&dest)
            .ok_or("The recipient has not been heard yet (no announce)")?;
        // Text is compressed for a node that says it can read it.
        let z;
        let plain = if self.caps.get(&dest).is_some_and(|c| c & maarse_core::appdata::CAP_TEXTZ != 0) {
            z = content::compress(plain);
            &z[..]
        } else {
            plain
        };
        // Messages are numbered for nodes that read it, when it still fits.
        let numbered;
        let plain = if matches!(kind, Pending::Message)
            && matches!(plain.first(), Some(&content::TEXT) | Some(&content::TEXT_Z))
            && plain.len() + 5 <= MAX_FS_TEXT
            && self.caps.get(&dest).is_some_and(|c| c & maarse_core::appdata::CAP_SEQ != 0)
        {
            let mut v = vec![content::SEQ];
            v.extend_from_slice(&self.seqs.next(&dest).to_le_bytes());
            v.extend_from_slice(plain);
            numbered = v;
            &numbered[..]
        } else {
            plain
        };
        let mut ct = [0u8; 255];
        let fs_ok = self.fs_peers.contains(&dest) || self.sessions.contains(&dest);
        // Compact messages (22 bytes of overhead instead of 69) for a node that reads them.
        let compact_ok = self.caps.get(&dest).is_some_and(|c| c & maarse_core::appdata::CAP_COMPACT != 0);
        let (n, format) = ratchet::seal_compact(
            &self.identity,
            &recipient,
            &mut self.sessions,
            fs_ok,
            compact_ok,
            &mut OsRng,
            plain,
            &mut ct,
        )
        .map_err(|_| "The message is too long")?;
        self.keep_send_state(dest, format)?;
        self.last_sealed = ct[..n].to_vec();
        if matches!(kind, Pending::Message) {
            self.log(format!("message to {} ({})", short(&dest), format_name(format)));
        }
        let now = self.now_ms();
        let (msg_id, actions) = self
            .router
            .send_direct(dest, &ct[..n], token(), now)
            .map_err(|_| "The queue is full, try again shortly")?;
        self.expect_proof(&dest, &ct[..n], msg_id);
        if matches!(kind, Pending::Message) {
            // A person wrote it: tried for four hours.
            self.router.keep_trying(msg_id);
        }
        self.traffic_send(dest, msg_id, &kind, n);
        if format != Format::Static
            && let Some(chain) = self.sessions.send_chain(&dest)
        {
            if self.sent_chains.len() >= 4096 {
                self.sent_chains.clear();
            }
            self.sent_chains.insert(msg_id, (dest, chain));
        }
        if matches!(kind, Pending::Message) {
            let mail_sealed = if format == Format::Static {
                ct[..n].to_vec()
            } else {
                let mut st = [0u8; 255];
                match ratchet::seal(&self.identity, &recipient, &mut self.sessions, false, &mut OsRng, plain, &mut st) {
                    Ok((m, _)) => st[..m].to_vec(),
                    Err(_) => ct[..n].to_vec(),
                }
            };
            // To the contact's weekly key when it has told us one (forward secrecy).
            let mail_sealed = self.mail_seal_to_key(&dest, plain).unwrap_or(mail_sealed);
            let mail_proof = self.proof_from(&dest, &mail_sealed);
            self.queue_outgoing(msg_id, OutMsg::new(dest, mail_proof, mail_sealed));
        }
        let is_message = matches!(kind, Pending::Message);
        self.awaiting.insert(msg_id, kind);
        self.apply(actions.into_iter().collect());
        if is_message {
            // Our weekly mail key, once a week per contact (see mailkey.rs).
            // After the message, so that it does not wait for the key.
            self.mailkey_introduce(dest);
        }
        Ok(msg_id)
    }

    /// A packet from `peer` did not fit our session. `true`: the session is
    /// really broken, replace it. Otherwise it is tested (or still being
    /// tested) and kept.
    fn session_is_lost(&mut self, peer: Address) -> bool {
        match self.suspects.get(&peer).map(Instant::elapsed) {
            Some(age) if age < PROBE_WAIT => false,
            Some(age) if age < PROBE_LIFETIME => {
                self.suspects.remove(&peer);
                true
            }
            _ => {
                let probe = [content::PERSON, content::person::SESSION_PROBE];
                if self.send_sealed(peer, &probe, Pending::Probe(peer)).is_ok() {
                    if self.suspects.len() >= 4096 {
                        self.suspects.clear();
                    }
                    self.suspects.insert(peer, Instant::now());
                    self.log(format!("unreadable message from {}: testing the session", short(&peer)));
                }
                false
            }
        }
    }

    /// The proof `dest` must give for the sealed message `sealed`, if it
    /// is a node that proves delivery.
    fn proof_from(&self, dest: &Address, sealed: &[u8]) -> Option<Proof> {
        if self.caps.get(dest).is_none_or(|c| c & maarse_core::appdata::CAP_PROOF == 0) {
            return None;
        }
        self.identity.receipt_proof(self.known.get(dest)?, dest, sealed)
    }

    /// Tells the router that only `dest`'s proof counts for our message
    /// `msg_id` (the sealed bytes `sealed`).
    fn expect_proof(&mut self, dest: &Address, sealed: &[u8], msg_id: u64) {
        if let Some(p) = self.proof_from(dest, sealed) {
            self.router.expect_proof(msg_id, p);
        }
    }

    /// Our proof to `sender` that we opened its message `sealed`.
    fn proof_to(&self, sender: &Address, sealed: &[u8]) -> Option<Proof> {
        self.identity.receipt_proof(self.known.get(sender)?, &self.addr, sealed)
    }

    /// The message with packet ID `id` has been dealt with: the router may
    /// acknowledge it.
    fn acknowledge(&mut self, id: u64, proof: Option<Proof>) {
        let now = self.now_ms();
        let actions = self.router.acknowledge(id, proof, now);
        self.apply(actions.into_iter().collect());
    }

    /// Saves the session after sealing and before sending. A session message
    /// whose state is not safely on the disk must not leave: after a restart
    /// the same key would be used again (see sessions.rs).
    fn keep_send_state(&mut self, dest: Address, format: Format) -> Result<(), &'static str> {
        if format == Format::Static {
            self.sessions.save();
            return Ok(());
        }
        self.sessions.commit_send(&dest).map_err(|e| {
            self.log(format!("could not save the encryption state: {e}"));
            "Could not save the encryption state (disk full or read-only?); the message was not sent"
        })
    }

    /// Call audio: sealed like a message but sent as a datagram, without
    /// end-to-end acknowledgement or resending. A late audio packet is
    /// worthless, and acknowledging 17 packets a second filled the send
    /// queue so packets were dropped (choppy calls). Falls back to an
    /// ordinary message for a peer that does not take call datagrams.
    fn send_call_audio(&mut self, dest: Address, plain: &[u8]) -> Result<(), &'static str> {
        if !self.caps.get(&dest).is_some_and(|c| c & maarse_core::appdata::CAP_CALL_DG != 0) {
            return self.send_sealed(dest, plain, Pending::Control).map(|_| ());
        }
        let recipient = *self.known.get(&dest).ok_or("The recipient has not been heard yet (no announce)")?;
        let mut ct = [0u8; 255];
        let fs_ok = self.fs_peers.contains(&dest) || self.sessions.contains(&dest);
        let (n, format) = ratchet::seal(&self.identity, &recipient, &mut self.sessions, fs_ok, &mut OsRng, plain, &mut ct)
            .map_err(|_| "The message is too long")?;
        self.keep_send_state(dest, format)?;
        let mut dg = maarse_core::appdata::CALL_DATAGRAM.to_vec();
        dg.extend_from_slice(&ct[..n]);
        let now = self.now_ms();
        let (_, actions) = self
            .router
            .send_typed(PacketType::Datagram, dest, &dg, token(), now)
            .map_err(|e| match e {
                maarse_core::router::SendError::TooLarge => "The call packet is too large",
                _ => "The queue is full, try again shortly",
            })?;
        self.apply(actions.into_iter().collect());
        Ok(())
    }

    /// Sealed content as a datagram (no end-to-end acknowledgement; the
    /// pull transfer resends by itself), like call audio. Falls back to an
    /// ordinary message for a peer that does not take sealed datagrams.
    fn send_sealed_datagram(&mut self, dest: Address, plain: &[u8]) -> Result<(), &'static str> {
        self.send_call_audio(dest, plain)
    }

    /// The recipient itself has `msg_id` (not a post office): it has the
    /// sending chain the message used, so short messages are safe on it.
    fn confirm_chain(&mut self, msg_id: u64) {
        if let Some((peer, chain)) = self.sent_chains.remove(&msg_id) {
            self.sessions.confirm(&peer, chain);
        }
    }

    /// The recipient itself has acknowledged a message we also left in our own
    /// post office: that copy would only show it a second time. Not for a
    /// recipient that cannot prove it (anyone could then delete the mail).
    fn drop_own_copy(&mut self, msg_id: u64) {
        let Some(m) = self.outbox.get(&msg_id).filter(|m| (m.held || m.deposited) && m.mail_proof.is_some()) else { return };
        let (dest, id) = (m.dest, maarse_core::dedup::packet_id(PacketType::Data, &m.dest, &m.mail_sealed));
        let Some(mails) = self.mailbox.get_mut(&dest) else { return };
        if mails.remove(&id).is_none() {
            return;
        }
        if mails.is_empty() {
            self.mailbox.remove(&dest);
        }
        self.save_mailbox();
        self.update_tim();
    }

    /// The recipient of a bundle signed for it: delete the mail.
    fn on_signed_ack(&mut self, msg_id: u64, signature: &maarse_core::router::Signature) {
        let Some(Pending::MailBundle(b)) = self.awaiting.get_mut(&msg_id) else { return };
        if !self.known.get(&b.to).is_some_and(|id| id.verify_delivery(msg_id, signature)) {
            self.counters.errors += 1;
            return;
        }
        b.checked = true;
        let now = self.now_ms();
        let actions = self.router.accept(msg_id, now);
        self.apply(actions.into_iter().collect());
    }

    /// Sends the stored messages `mails` (id, sealed) kept for `kept_for` to
    /// the node `to`, as many per packet as fit.
    fn send_bundles(&mut self, kept_for: Address, to: Address, mails: &[(u64, Vec<u8>)]) {
        let signed = self.signs.contains(&to);
        let max = MAX_DIRECT_PAYLOAD - stamp::STAMP_LEN;
        let mut i = 0;
        while i < mails.len() {
            let mut body: maarse_core::router::Buf = maarse_core::router::Buf::new();
            let mut ids = Vec::new();
            while i < mails.len() && maarse_core::mail::bundle_push(&mut body, &mails[i].1, max) {
                ids.push(mails[i].0);
                i += 1;
            }
            let mut p: maarse_core::router::Buf = maarse_core::router::Buf::new();
            if ids.is_empty() || !maarse_core::mail::build(&mut p, &to, maarse_core::mail::OP_BUNDLE, &body) {
                i += usize::from(ids.is_empty());
                continue;
            }
            let now = self.now_ms();
            if let Ok((msg_id, actions)) = self.router.send_typed(PacketType::Deposit, to, &p, token(), now) {
                if signed {
                    self.router.expect_signature(msg_id);
                }
                self.awaiting.insert(msg_id, Pending::MailBundle(Bundle { kept_for, to, ids, signed, checked: false }));
                self.apply(actions.into_iter().collect());
            }
        }
    }

    /// A message delivered by carrying: like an acknowledgement, but the
    /// app is told "delivered (carried)".
    fn on_carry_acked(&mut self, msg_id: u64) {
        match self.awaiting.get(&msg_id) {
            Some(Pending::Message) | None => {
                self.awaiting.remove(&msg_id);
                self.forget_outgoing(msg_id);
                self.broadcast(&Event::CarryAcked { msg_id });
            }
            Some(_) => self.on_acked(msg_id),
        }
    }

    /// The message an acknowledgement is for. A copy sealed for a post office
    /// that we sent ourselves has an ID of its own.
    fn original_of(&self, acked: u64) -> u64 {
        if self.awaiting.contains_key(&acked) {
            return acked;
        }
        self.outbox
            .iter()
            .find(|(_, m)| (m.held || m.deposited) && maarse_core::mail::receipt_id(&m.dest, &m.mail_sealed) == acked)
            .map_or(acked, |(id, _)| *id)
    }

    fn on_acked(&mut self, msg_id: u64) {
        match self.awaiting.remove(&msg_id) {
            Some(Pending::Control) => {}
            Some(Pending::MailKey(peer)) => self.mailkeys.acked(&peer),
            Some(Pending::Group(token)) => self.group_acked(token),
            Some(Pending::Probe(peer)) => {
                if self.suspects.remove(&peer).is_some() {
                    self.log(format!("the session with {} works: the unreadable packet is ignored", short(&peer)));
                }
            }
            Some(Pending::Message) | None => {
                self.forget_outgoing(msg_id);
                self.broadcast_info();
                self.broadcast(&Event::Acked { msg_id });
            }
            Some(Pending::FileOffer(file_id)) => {
                if let Some(f) = self.out_files.get_mut(&file_id) {
                    f.offer_acked = true;
                    let sample = f.offer_sent.elapsed();
                    smooth_rtt(&mut f.srtt, sample);
                }
                self.pump_file(file_id);
            }
            Some(Pending::FileChunk(file_id, idx)) => self.chunk_acked(file_id, idx),
            // A plain acknowledgement where a signed one is due: anyone can
            // make it. The mail is kept and sent again later.
            Some(Pending::MailBundle(b)) if b.signed && !b.checked => {}
            Some(Pending::MailBundle(Bundle { kept_for: recipient, ids, .. })) => {
                let mut done = Vec::new();
                if let Some(m) = self.mailbox.get_mut(&recipient) {
                    for id in &ids {
                        if let Some(mail) = m.remove(id) {
                            done.push((*id, unix_ms(mail.stored)));
                        }
                    }
                }
                if let Some(t) = self.tele.as_mut() {
                    t.mail_delivered(&recipient, &done);
                }
                self.counters.mail_delivered += ids.len() as u32;
                self.save_mailbox();
                self.update_tim();
                self.flush_mailbox(recipient);
            }
            Some(Pending::MailDelivery(recipient)) => {
                // Mail for a person was sent to one of its devices under another ID.
                let msg_id = self.mail_alias.remove(&msg_id).unwrap_or(msg_id);
                if let Some(mail) = self.mailbox.get_mut(&recipient).and_then(|m| m.remove(&msg_id))
                    && let Some(t) = self.tele.as_mut()
                {
                    t.mail_delivered(&recipient, &[(msg_id, unix_ms(mail.stored))]);
                }
                self.update_tim();
                self.counters.mail_delivered += 1;
                self.log(format!("mailbox: delivered to {}", short(&recipient)));
                self.save_mailbox();
                self.flush_mailbox(recipient);
            }
        }
    }

    // ---------- reception ----------

    #[cfg(test)]
    fn on_deliver(&mut self, ptype: PacketType, dest: Address, payload: &[u8], hops: u8) {
        self.on_deliver_in(ptype, dest, payload, hops, 0);
    }

    /// `region`: the region the packet was sent to (0 = none).
    fn on_deliver_in(&mut self, ptype: PacketType, dest: Address, payload: &[u8], hops: u8, region: u16) {
        match ptype {
            PacketType::Announce if dest != self.addr => { self.on_announce(dest, payload, hops); }
            // Someone asks who we are: announce. Who another node is: answer
            // from the announces we keep.
            PacketType::KeyRequest if dest == self.addr => self.announce(),
            PacketType::KeyRequest => self.answer_key_request(dest),
            PacketType::MailSync => self.on_mail_sync(dest, payload),
            PacketType::Data => {
                self.open_direct(payload.to_vec(), hops, true);
            }
            PacketType::Fragment => self.on_chunk(payload),
            PacketType::Deposit => self.on_deposit(payload, hops),
            // Call audio: opened like a direct message, but never acknowledged.
            PacketType::Datagram if payload.starts_with(&maarse_core::appdata::CALL_DATAGRAM) => {
                self.open_direct(payload[8..].to_vec(), hops, true);
            }
            // A chunk of a file we pull (its id is one we are receiving).
            PacketType::Datagram
                if seal::chunk_header(payload).is_some_and(|(id, _)| self.in_files.contains_key(&id)) =>
            {
                self.on_chunk(payload)
            }
            // A pull request for a file we send (sealed with its key).
            PacketType::Datagram
                if seal::chunk_header(payload)
                    .is_some_and(|(id, idx)| idx >= PULL_REQ_INDEX && self.out_files.contains_key(&id)) =>
            {
                self.on_sealed_request(payload)
            }
            PacketType::Datagram => self.on_tun_datagram(payload),
            PacketType::Probe => self.on_trace(dest, payload),
            PacketType::Channel => {
                if self.group_channel(dest, payload, hops, region) {
                    return;
                }
                let Some((_, key)) = self.channels.get(&dest) else {
                    return;
                };
                let id = maarse_core::dedup::packet_id(PacketType::Channel, &dest, payload);
                if self.seen.sender(id).is_some() {
                    return;
                }
                let mut out = [0u8; 256];
                let opened = seal::open_channel(key, payload, &mut out);
                if let Ok((from, _)) = &opened {
                    self.seen.add(id, *from);
                }
                match opened {
                    Ok((from, n)) if from != self.addr && dest == bulletin::channel() => {
                        self.on_bulletin(from, hops, &out[..n]);
                    }
                    Ok((from, n)) if from != self.addr => {
                        // A device of a person is shown as the person. One of
                        // our own devices wrote it: it is our own message,
                        // shown on this screen as sent by us.
                        let peer = self.person_peer(&from);
                        if self.is_own_person(&peer) {
                            self.hist_sent(0, crate::history::KIND_CHANNEL, dest, 0, &out[..n]);
                            return;
                        }
                        self.mqtt_channel(&dest, &from, hops, &out[..n]);
                        self.aprs_outbound(&dest, &out[..n]);
                        self.lookup_sender_name(from);
                        self.broadcast_info();
                        self.broadcast(&Event::ChannelReceived {
                            channel: dest,
                            from: peer,
                            hops,
                            region,
                            text: text(&out[..n]),
                        });
                    }
                    Ok(_) => {}
                    Err(e) => self.log(format!("channel message could not be opened: {e:?}")),
                }
            }
            _ => {}
        }
    }

    fn on_announce(&mut self, dest: Address, payload: &[u8], hops: u8) -> bool {
        match verify_announce(&dest, payload) {
            Ok(a) => {
                match self.announce_freshness.accept(dest, a.timestamp, unix_now()) {
                    Ok(true) => {}
                    Ok(false) => return false,
                    Err(error) => {
                        self.log(format!("could not persist announce freshness: {error}"));
                        return false;
                    }
                }
                if a.app_data.len() >= 17 && a.app_data[0] == APP_POSTBOX
                    && let Some(p) = Address::from_slice(&a.app_data[1..17]) {
                        self.postboxes.insert(dest, p);
                    }
                if ratchet::announces_fs(a.app_data) {
                    self.fs_peers.insert(dest);
                }
                // An announce can mean a restart: the next message to it goes in the long form.
                if let Some(s) = ratchet::SessionStore::get_mut(&mut self.sessions, &dest) {
                    s.force_full();
                }
                self.announce_cache.insert(dest, payload.to_vec());
                let app = maarse_core::appdata::parse(a.app_data);
                if let Some(sample) = self.public_rx_announce.take() {
                    let mobile = app.role_flags.is_some_and(|flags| flags & maarse_core::appdata::ROLE_MOBILE != 0);
                    let subject = (app.position.is_some() && !mobile).then_some(dest);
                    self.observers.publish_announce(self.addr, sample, subject);
                }
                if self.tele.is_some() {
                    let (via, backbone) = self
                        .rx_link
                        .and_then(|l| self.links.get(&l))
                        .map(|(n, _)| (n.clone(), crate::extra_links::is_backbone(n)))
                        .unwrap_or_else(|| ("(local)".into(), false));
                    let snr = self.rx_snr;
                    if let Some(t) = self.tele.as_mut() {
                        t.announce(&dest, &app, hops, &via, backbone, snr);
                    }
                }
                self.on_app_data(dest, hops, a.app_data);
                self.person_on_announce(dest, a.app_data);
                if self.known.insert(dest, a.identity).is_none() {
                    self.log(format!("new node heard: {}", short(&dest)));
                    if let Ok(mut f) = fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(self.data_dir.join("known.bin"))
                    {
                        let _ = f.write_all(&a.identity.to_bytes());
                    }
                }
                if let Some(link) = self.rx_link {
                    let tcp = self.links.get(&link).is_some_and(|(n, _)| crate::extra_links::is_backbone(n));
                    self.heard_via.insert(dest, (link, tcp, hops));
                    if !tcp {
                        self.radio_heard.insert(dest, a.timestamp);
                    }
                    // Heard over our radio: maybe the replicas hold mail for
                    // it ("X is here", like a mobile network registering a
                    // phone).
                    if !tcp && self.fetch_asked.get(&dest).is_none_or(|t| t.elapsed() >= MAIL_FETCH_EVERY) {
                        self.fetch_mail(dest, Vec::new());
                    }
                }
                self.broadcast(&Event::Heard { addr: dest, hops, identity: Some(a.identity.to_bytes()) });
                self.group_heard(dest);
                // Only what came in on a link: an announce found by a DHT
                // lookup is another gateway's to publish.
                if self.dht.public_ep.is_some()
                    && let Some(link) = self.rx_link
                {
                    self.note_heard(link, dest, payload, a.timestamp, hops);
                }
                self.retry_pending();
                self.flush_mailbox(dest);
                true
            }
            Err(e) => {
                self.log(format!("rejected announce from {}: {e:?}", short(&dest)));
                false
            }
        }
    }

    /// Opens a direct message. `false`: it is only kept in memory until its
    /// sender is known, so a post office must keep its copy.
    fn open_direct(&mut self, payload: Vec<u8>, hops: u8, first_time: bool) -> bool {
        // A message we have had before (a recording sent again, or the same
        // mail from a second post office): only the receipt is repeated.
        let rid = maarse_core::mail::receipt_id(&self.addr, &payload);
        if let Some(sender) = self.seen.sender(rid) {
            let proof = self.proof_to(&sender, &payload);
            self.acknowledge(rid, proof);
            let long = payload.len() > maarse_core::mail::MAX_BUNDLED && !matches!(payload.first(), Some(&(ratchet::INIT | ratchet::RATCHET)));
            if self.receipt_wanted.remove(&rid) || long {
                self.send_receipt(sender, rid, proof);
            }
            self.log(format!("a message from {} that we already have was ignored", short(&sender)));
            return true;
        }
        // Mail for our person, encrypted to its inbox key (node/person.rs).
        let inbox_stranger = match self.try_open_inbox(&payload, hops) {
            // To our own weekly key: the sender gets its proof and a receipt
            // (only a post office delivers this form).
            Some(Ok(o)) if o.person == self.addr => {
                self.seen.add(rid, o.from);
                let proof = self.proof_to(&o.from, &payload);
                self.acknowledge(rid, proof);
                self.receipt_wanted.remove(&rid);
                self.send_receipt(o.from, rid, proof);
                return true;
            }
            // To our account: the sender keeps the copy under the person, so
            // the receipt names it that way, with this device's proof.
            Some(Ok(o)) => {
                self.seen.add(rid, self.addr);
                self.acknowledge(rid, None);
                if o.from != self.addr {
                    let id = maarse_core::mail::receipt_id(&o.person, &payload);
                    let proof = self.proof_to(&o.from, &payload);
                    self.send_receipt(o.from, id, proof);
                }
                return true;
            }
            // It may wait for an announce, but only if nothing else reads it:
            // a compact ratchet message starts with the same byte.
            Some(Err(CryptoError::UnknownSender(a))) => Some(a),
            // Not an inbox message after all: the other formats.
            _ => None,
        };
        let mut out = [0u8; 256];
        let known = &self.known;
        let res = ratchet::open(
            &self.identity,
            &payload,
            &mut self.sessions,
            |a| known.get(a).copied(),
            &mut out,
        );
        self.sessions.save();
        if let (Some(a), Err(_)) = (inbox_stranger, &res) {
            self.acknowledge(rid, None);
            if first_time {
                self.log(format!("inbox message from unknown {}: waiting for announce", short(&a)));
            }
            self.keep_for_sender(a, payload, hops);
            return false;
        }
        match res {
            Ok(o) => {
                // Something from the contact opened: the session is fine.
                self.suspects.remove(&o.from);
                if o.format != Format::Static {
                    // It supports forward secrecy, even if we have not heard so.
                    self.fs_peers.insert(o.from);
                }
                // Call audio is too much to remember and worthless later. A
                // file offer in the static format is sent again as it is, to
                // start the file again, and changes nothing else.
                let again = match content::parse(&out[..o.len]) {
                    Some(Content::Call(_)) => true,
                    Some(Content::FileOffer(_)) => o.format == Format::Static,
                    _ => false,
                };
                if !again {
                    self.seen.add(rid, o.from);
                }
                // Opened: now the sender may hear that it arrived.
                let proof = self.proof_to(&o.from, &payload);
                self.acknowledge(rid, proof);
                // Mail from a post office: tell the sender it arrived. A
                // message too long for a bundle comes as ordinary data.
                let long = o.format == Format::Static && payload.len() > maarse_core::mail::MAX_BUNDLED;
                if self.receipt_wanted.remove(&rid) || long {
                    self.send_receipt(o.from, rid, proof);
                }
                // The sender may want to leave mail for us later: our weekly key.
                self.mailkey_introduce(o.from);
                self.on_content(o.from, &out[..o.len], hops, o.format)
            }
            Err(CryptoError::UnknownSender(a)) => {
                // Kept until its announce is heard; the route may confirm it
                // now (a sender that expects a proof goes on waiting).
                self.acknowledge(rid, None);
                if first_time {
                    self.log(format!(
                        "message from unknown {}: waiting for announce",
                        short(&a)
                    ));
                }
                self.keep_for_sender(a, payload, hops);
                return false;
            }
            // Only `Desync`: with no session at all there is nothing to throw away.
            Err(CryptoError::Desync(a)) if !self.session_is_lost(a) => {
                self.counters.errors += 1;
            }
            Err(CryptoError::NoSession(a) | CryptoError::Desync(a)) => {
                self.counters.errors += 1;
                self.log(format!(
                    "message from {} could not be read (the session is lost or out of step)",
                    short(&a)
                ));
                // Show it in the conversation too, so the loss is not silent,
                // but once per new session: a burst of old packets (a file
                // transfer, queued messages) gives one notice, not one each.
                if !self.resynced.get(&a).is_some_and(|t| t.elapsed() < RESYNC_EVERY) {
                    self.broadcast(&Event::DirectReceived { from: a, hops, text: text(UNREADABLE_NOTICE.as_bytes()) });
                }
                self.resync(a);
            }
            Err(CryptoError::Decrypt) if payload.first() == Some(&ratchet::COMPACT) => {
                self.counters.errors += 1;
                self.log("compact message could not be read (the session may be lost): announcing, so the sender switches to the long form".to_string());
                if self.lost_session_announce.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                    self.lost_session_announce = Some(Instant::now());
                    self.announce();
                }
            }
            Err(e) => {
                self.counters.errors += 1;
                self.log(format!("message could not be opened: {e:?}"));
            }
        }
        true
    }

    /// Keeps a message until its sender's announce arrives, and asks for it. A
    /// post office may send the same one again meanwhile: it is kept once.
    fn keep_for_sender(&mut self, sender: Address, payload: Vec<u8>, hops: u8) {
        if !self.pending_rx.iter().any(|(p, _)| *p == payload) {
            if self.pending_rx.len() >= PENDING_MAX {
                self.pending_rx.remove(0);
            }
            self.pending_rx.push((payload, hops));
        }
        self.ask_key(sender);
    }

    /// Starts a new FS session with `peer` and sends an empty resync message,
    /// so the peer switches to it (at most every [`RESYNC_EVERY`]).
    fn resync(&mut self, peer: Address) {
        let Some(id) = self.known.get(&peer).copied() else {
            return;
        };
        if self.resynced.get(&peer).is_some_and(|t| t.elapsed() < RESYNC_EVERY) {
            return;
        }
        self.resynced.insert(peer, Instant::now());
        if ratchet::reset(&self.identity, &id, &mut self.sessions, &mut OsRng).is_ok() {
            self.fs_peers.insert(peer);
            let _ = self.send_sealed(peer, &[content::RESYNC], Pending::Control);
        }
    }

    /// A node we are updating over the mesh is about to restart. A new
    /// session now means that it can read the first command we send after it,
    /// and the counter is moved past what it reserved for the commands before
    /// the restart (up to 60 s), which it would otherwise ignore. The route is
    /// put back: whatever of ours was not acknowledged while the radios were
    /// away has made the router forget it, and a search now would collide with
    /// the node's replies.
    fn node_restarting(&mut self, node: Address) {
        self.last_control = self.last_control.max(unix_now() + 60);
        if let Some((_, path)) = self.update_route.take().filter(|r| r.0 == node) {
            let now = self.now_ms();
            self.router.add_route(node, path, now);
        }
        let Some(id) = self.known.get(&node).copied() else { return };
        if ratchet::reset(&self.identity, &id, &mut self.sessions, &mut OsRng).is_ok() {
            self.fs_peers.insert(node);
        }
    }

    /// A message on the bulletin channel: shown only if it is signed by a
    /// trusted identity (`--bulletin-key`); everything else is dropped.
    fn on_content(&mut self, from: Address, plain: &[u8], hops: u8, format: Format) {
        let expanded = content::expand(plain);
        let plain: &[u8] = expanded.as_deref().unwrap_or(plain);
        match content::parse(plain) {
            Some(Content::PageRequest(path)) => self.on_page_request(from, &path),
            Some(Content::BoardPost(path, note)) => {
                if let Err(e) = self.on_board_post(from, &String::from_utf8_lossy(&path), note) {
                    self.log(format!("note from {} not kept: {e}", short(&from)));
                }
            }
            Some(Content::Call(data)) => self.on_call(from, data),
            Some(Content::Ip(data)) => self.on_tun_control(from, data),
            Some(Content::Resync) => {
                self.log(format!("{} started a new encryption session", short(&from)));
            }
            Some(Content::Text(t)) => {
                self.log(format!(
                    "message from {} ({hops} hops, {})",
                    short(&from),
                    format_name(format)
                ));
                // A device of a person is shown as the person.
                let peer = self.person_peer(&from);
                self.broadcast_info();
                self.broadcast(&Event::DirectReceived {
                    from: peer,
                    hops,
                    text: text(t),
                });
                self.person_received(peer, from, t);
            }
            Some(Content::Person(o, data)) => self.on_person(from, o, data),
            Some(Content::Group(body)) => self.on_group(from, body),
            Some(Content::Seq(n, inner)) => {
                if !self.seqs.first_time(from, plain) {
                    return;
                }
                self.seq_received(from, n, hops);
                let inner = inner.to_vec();
                self.on_content(from, &inner, hops, format);
            }
            Some(Content::FileOffer(offer)) => self.on_file_offer(from, offer),
            Some(Content::FileCancel(file_id, by_recipient)) => self.on_file_cancel(from, file_id, by_recipient),
            Some(Content::FileRequest(file_id, base, count, missing)) => self.on_file_request(Some(from), file_id, base, count, missing),
            Some(Content::Control(counter, frame)) => self.on_control(from, counter, frame),
            Some(Content::ControlReply(_, frame)) => {
                self.traffic_remote_reply(from);
                if !self.on_sensor_reply(from, frame) {
                    if let Ok(Event::Error { text: msg, .. }) = Event::decode(frame) {
                        self.log(format!("remote {} refused: {}", short(&from), String::from_utf8_lossy(&msg)));
                    }
                    if matches!(Event::decode(frame), Ok(Event::OtaState { state: ota_state::FAST_READY, .. })) {
                        self.update_route = self.router.routes().get(&from).map(|r| (from, r.path.clone()));
                    }
                    crate::fwupdate::on_remote(from, frame);
                    self.broadcast(&Event::RemoteReply { from, frame: text(frame) });
                }
            }
            Some(Content::Sensor(data)) => self.on_sensor(from, data),
            Some(Content::Unknown(t)) => self.log(format!("unknown content type {t}")),
            None => {}
        }
    }

    fn retry_pending(&mut self) {
        // Opened later: the details of the packet at hand are not theirs.
        self.router.info.known = false;
        let pending = std::mem::take(&mut self.pending_rx);
        for (p, hops) in pending {
            // If the sender is still unknown, it is put back in the queue.
            self.open_direct(p, hops, false);
        }
    }

    // ---------- files ----------

    fn start_file(&mut self, id: ClientId, req: u16) {
        let Some(up) = self.uploads.remove(&(id, req)) else {
            return self.send_client(
                id,
                &err_ev(req, error_code::NO_FILE, "No file being uploaded"),
            );
        };
        if up.data.len() != up.size as usize {
            return self.send_client(
                id,
                &err_ev(req, error_code::NO_FILE, "The file was not transferred completely"),
            );
        }
        let (dest, size) = (up.dest, up.size);
        let meta = crate::history::file_content(size, &up.mime, &up.name);
        match self.send_file_bytes(dest, up.data, up.mime, up.name) {
            Ok((file_id, chunks)) => {
                self.hist_sent(id, crate::history::KIND_FILE, dest, 0, &meta);
                self.send_client(id, &Event::FileStarted { req, file_id, chunks });
            }
            Err((code, e)) => self.send_client(id, &err_ev(req, code, e)),
        }
    }

    /// Sends `data` as a file to `dest` (offer and then chunks).
    /// Returns (file ID, number of chunks).
    pub(crate) fn send_file_bytes(
        &mut self,
        dest: Address,
        data: Vec<u8>,
        mime: content::Small,
        name: content::Small,
    ) -> Result<(u64, u16), (u8, &'static str)> {
        self.send_file_bytes_noted(dest, data, mime, name, None)
    }

    /// As [`Self::send_file_bytes`]. With `copy_of` the file is a copy for one of our own devices of a file
    /// received from that contact: the device is told first, so it shows the file in that conversation.
    pub(crate) fn send_file_bytes_noted(
        &mut self,
        dest: Address,
        data: Vec<u8>,
        mime: content::Small,
        name: content::Small,
        copy_of: Option<Address>,
    ) -> Result<(u64, u16), (u8, &'static str)> {
        let size = data.len() as u32;
        let chunks = data.len().div_ceil(CHUNK_DATA).max(1);
        if chunks > u16::MAX as usize {
            return Err((error_code::FILE_TOO_LARGE, "The file is too large"));
        }
        let mut file_id_b = [0u8; 8];
        OsRng.fill_bytes(&mut file_id_b);
        let file_id = u64::from_le_bytes(file_id_b);
        let mut key = [0u8; 32];
        OsRng.fill_bytes(&mut key);
        let digest = Sha256::digest(&data);
        let offer = FileOffer {
            file_id,
            size,
            chunks: chunks as u16,
            chunk_size: CHUNK_DATA as u8,
            key,
            hash: digest[..16].try_into().unwrap_or_default(),
            mime,
            name,
        };
        let plain = offer.encode();
        if let Some(peer) = copy_of {
            let mut note = vec![content::PERSON, content::person::SIBLING_FILE];
            note.extend_from_slice(&peer.0);
            note.extend_from_slice(&file_id.to_le_bytes());
            let _ = self.send_sealed(dest, &note, Pending::Control);
        }
        self.send_sealed(dest, &plain, Pending::FileOffer(file_id))
            .map_err(|e| (error_code::UNKNOWN_DEST, e))?;
        self.out_files.insert(
            file_id,
            OutFile {
                dest,
                data,
                key,
                chunks: chunks as u16,
                offer: plain.to_vec(),
                offer_acked: false,
                offer_sent: Instant::now(),
                acked: vec![false; chunks],
                done: 0,
                in_flight: HashMap::new(),
                srtt: None,
                mode: SendMode::Hold,
                created: Instant::now(),
                progress: Instant::now(),
                size,
                sealed_offer: std::mem::take(&mut self.last_sealed),
                sealed_chunks: None,
                from_box: false,
                page: false,
                confirm_by: None,
            },
        );
        self.log(format!("sending file ({chunks} chunks) to {}", short(&dest)));
        Ok((file_id, chunks as u16))
    }

    /// A LoRa chunk's timer fired: resend what is overdue.
    fn file_resend_check(&mut self, file_id: u64) {
        let Some(f) = self.out_files.get_mut(&file_id) else {
            return;
        };
        let timeout = lora_chunk_timeout(f.srtt);
        let now = Instant::now();
        f.in_flight.retain(|_, sent| now.duration_since(*sent) < timeout);
        self.pump_file(file_id);
    }

    /// A file transfer over LoRa is going on (chunks out or in lately).
    fn lora_file_busy(&self) -> bool {
        let now = Instant::now();
        self.out_files.values().any(|f| f.offer_acked && f.done < f.chunks && self.path_kind(&f.dest) != PathKind::Tcp)
            || self.in_files.values().any(|f| {
                now.duration_since(f.active) < Duration::from_secs(15) && self.path_kind(&f.from) != PathKind::Tcp
            })
    }

    /// Our own Hello or Announce while a LoRa file transfer is going on:
    /// put it off (checked again in 10 s, sent after BEACON_DEFER_MAX at
    /// the latest) so it does not collide with chunks and acks.
    fn defer_beacon(&mut self, packet: &[u8], id: u64, only: Only) -> bool {
        let Ok((h, _)) = Header::decode(packet) else { return false };
        if !matches!(h.ptype, PacketType::Hello | PacketType::Announce) || h.dest != self.addr || h.hops != 0 {
            return false;
        }
        if !self.lora_file_busy() {
            self.beacon_deferred_since = None;
            return false;
        }
        let since = *self.beacon_deferred_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= BEACON_DEFER_MAX {
            self.beacon_deferred_since = None;
            return false;
        }
        self.schedule(Duration::from_secs(10), Timer::Tx { packet: packet.to_vec(), id, only, why: Some("waited for a file transfer to finish") });
        true
    }

    /// Sends more chunks as long as the window allows.
    fn pump_file(&mut self, file_id: u64) {
        loop {
            let Some(f) = self.out_files.get(&file_id) else {
                return;
            };
            let tcp = self.path_kind(&f.dest) == PathKind::Tcp;
            let window = if tcp { FILE_WINDOW } else { FILE_WINDOW_LORA };
            if !f.offer_acked || f.in_flight.len() >= window {
                return;
            }
            // Pull: the recipient asks; we send only what it asks for.
            if f.mode != SendMode::Push {
                return;
            }
            // One file at a time to each recipient, the oldest first, over
            // any route. Over LoRa two files in parallel put two chunks on the
            // air and the radio talks over the acks; over TCP several big
            // files at once overfill the router's send queue and stall. The
            // rest follow (housekeeping pumps every file).
            {
                let mine = (f.created, file_id);
                let dest = f.dest;
                if self.out_files.iter().any(|(id, o)| *id != file_id && o.dest == dest && o.confirm_by.is_none() && (o.created, *id) < mine) {
                    return;
                }
            }
            // Over 8 KB only along a route we know is TCP all the way.
            if f.size > LORA_MAX_FILE && self.path_kind(&f.dest) != PathKind::Tcp {
                if self.file_wait_logged.insert(file_id) {
                    self.log(format!("file to {} waits: no route known to be internet all the way (over 8 KB is not sent over LoRa)", short(&f.dest)));
                }
                return;
            }
            let Some(idx) =
                (0..f.chunks).find(|i| !f.acked[*i as usize] && !f.in_flight.contains_key(i))
            else {
                return;
            };
            let mut ct = [0u8; 255];
            let n = if let Some(c) = f.sealed_chunks.as_ref() {
                let c = &c[idx as usize];
                ct[..c.len()].copy_from_slice(c);
                c.len()
            } else {
                let start = idx as usize * CHUNK_DATA;
                let end = (start + CHUNK_DATA).min(f.data.len());
                let Ok(n) = seal::seal_chunk(&f.key, file_id, idx, &f.data[start..end], &mut ct) else {
                    return;
                };
                n
            };
            let dest = f.dest;
            let now = self.now_ms();
            match self.router.send_fragment(dest, &ct[..n], now) {
                Ok((msg_id, actions)) => {
                    self.awaiting
                        .insert(msg_id, Pending::FileChunk(file_id, idx));
                    let mut check = None;
                    if let Some(f) = self.out_files.get_mut(&file_id) {
                        f.in_flight.insert(idx, Instant::now());
                        check = Some((f.dest, f.srtt));
                    }
                    if let Some((dest, srtt)) = check
                        && self.path_kind(&dest) != PathKind::Tcp
                    {
                        self.schedule(lora_chunk_timeout(srtt) + Duration::from_millis(50), Timer::FileCheck(file_id));
                    }
                    self.apply(actions.into_iter().collect());
                }
                Err(_) => return, // No route right now; retried later.
            }
        }
    }

    fn chunk_acked(&mut self, file_id: u64, idx: u16) {
        let Some(f) = self.out_files.get_mut(&file_id) else {
            return;
        };
        if let Some(sent) = f.in_flight.remove(&idx) {
            smooth_rtt(&mut f.srtt, sent.elapsed());
        }
        let new = !f.acked[idx as usize];
        if new {
            f.acked[idx as usize] = true;
            f.done += 1;
        }
        let (done, total, dest) = (f.done, f.chunks, f.dest);
        if new {
            self.files_progressed(dest);
        }
        let Some(f) = self.out_files.get(&file_id) else {
            return;
        };
        let _ = f;
        self.broadcast(&Event::FileProgress {
            file_id,
            done,
            total,
            outgoing: true,
        });
        if done == total {
            self.file_all_acked(file_id);
        } else {
            self.pump_file(file_id);
        }
    }

    /// More of a file has reached `dest`: neither it nor the files waiting
    /// behind it are stuck.
    fn files_progressed(&mut self, dest: Address) {
        let now = Instant::now();
        for f in self.out_files.values_mut().filter(|f| f.dest == dest) {
            f.progress = now;
        }
    }

    /// Every chunk of a pushed file is acknowledged. An acknowledgement says that
    /// a chunk reached the node, not that the file was taken: a recipient that
    /// can say so is waited for.
    fn file_all_acked(&mut self, file_id: u64) {
        let Some(f) = self.out_files.get_mut(&file_id) else {
            return;
        };
        if !self.file_confirmers.contains(&f.dest) {
            return self.file_delivered(file_id);
        }
        if f.confirm_by.is_none() {
            f.confirm_by = Some(Instant::now() + FILE_CONFIRM_TIMEOUT);
            let dest = f.dest;
            self.log(format!("file to {}: every chunk acknowledged, waiting for the recipient to say it has the file", short(&dest)));
            // The next file to the same recipient need not wait for that.
            let next: Vec<u64> = self.out_files.iter().filter(|(id, o)| **id != file_id && o.dest == dest).map(|(id, _)| *id).collect();
            for id in next {
                self.pump_file(id);
            }
        }
    }

    /// Every chunk of an outgoing file has arrived.
    fn file_delivered(&mut self, file_id: u64) {
        {
            let finished = self.out_files.remove(&file_id);
            let boxed = finished.as_ref().is_some_and(|f| f.from_box);
            if boxed {
                self.filebox.remove(file_id);
            }
            self.log(if boxed { "file delivered from the file mailbox" } else { "file delivered" });
            self.broadcast(&Event::FileDone {
                file_id,
                ok: true,
                outgoing: true,
                text: text(if boxed { b"delivered from mailbox" } else { b"delivered" }),
            });
            // The next file to the same recipient (waiting its turn over LoRa).
            if let Some(dest) = finished.map(|f| f.dest) {
                let next: Vec<u64> = self.out_files.iter().filter(|(_, o)| o.dest == dest).map(|(id, _)| *id).collect();
                for id in next {
                    self.pump_file(id);
                }
            }
        }
    }

    /// The user stops a file, outgoing or incoming; the other side is told
    /// (FILE_CANCEL), so it stops too.
    fn cancel_file(&mut self, file_id: u64) {
        // Outgoing: being sent, or kept in the file mailbox.
        let dest = self.out_files.remove(&file_id).map(|f| f.dest).or_else(|| self.filebox.recipient(file_id));
        if let Some(dest) = dest {
            self.filebox.remove(file_id);
            self.log(format!("file {file_id:016x} to {} cancelled by the user", short(&dest)));
            let _ = self.send_sealed(dest, &content::file_cancel(file_id, false), Pending::Control);
            self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: true, text: text(b"cancelled") });
            return;
        }
        // Incoming: drop what we have and ask the sender to stop.
        if let Some(f) = self.in_files.remove(&file_id) {
            self.files_cancelled.insert(file_id, Instant::now());
            self.log(format!("file {file_id:016x} from {} cancelled by the user", short(&f.from)));
            let _ = self.send_sealed(f.from, &content::file_cancel(file_id, true), Pending::Control);
            self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: false, text: text(b"cancelled") });
        }
    }

    /// The other side stopped a file transfer.
    fn on_file_cancel(&mut self, from: Address, file_id: u64, by_recipient: bool) {
        if by_recipient {
            let ours = self.out_files.get(&file_id).map(|f| f.dest).or_else(|| self.filebox.recipient(file_id));
            if ours.is_some_and(|d| d == from || self.person_peer(&d) == self.person_peer(&from)) {
                self.out_files.remove(&file_id);
                self.filebox.remove(file_id);
                self.log(format!("file {file_id:016x} cancelled by the recipient {}", short(&from)));
                self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: true, text: text(b"cancelled by the recipient") });
            }
        } else if self.in_files.get(&file_id).is_some_and(|f| f.from == from || f.from == self.person_peer(&from)) {
            self.in_files.remove(&file_id);
            self.files_cancelled.insert(file_id, Instant::now());
            self.log(format!("file {file_id:016x} cancelled by the sender {}", short(&from)));
            self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: false, text: text(b"cancelled by the sender") });
        }
    }

    fn on_file_offer(&mut self, from: Address, offer: FileOffer) {
        let chunk_size = usize::from(offer.chunk_size);
        if offer.size > self.max_file
            || chunk_size == 0
            || chunk_size > CHUNK_DATA
            || usize::from(offer.chunks) != (offer.size as usize).div_ceil(chunk_size).max(1)
        {
            self.log(format!(
                "file from {} rejected (too large or invalid)",
                short(&from)
            ));
            let _ = self.send_sealed(from, &content::file_cancel(offer.file_id, true), Pending::Control);
            return;
        }
        let sender = from;
        let file_id = offer.file_id;
        // A page we did not ask for (an old answer, say from the sender's
        // file mailbox): pages belong on the Pages screen, never in a chat
        // as a file. Tell the sender to stop, so it drops it.
        if pages::is_page_file(&offer.mime, &offer.name) && !self.page_was_asked(&sender, &offer.name) {
            if !self.files_cancelled.contains_key(&file_id) {
                self.log(format!("page '{}' from {} not asked for; refused", String::from_utf8_lossy(&offer.name), short(&sender)));
            }
            self.files_cancelled.insert(file_id, Instant::now());
            let _ = self.send_sealed(sender, &content::file_cancel(file_id, true), Pending::Control);
            return;
        }
        // Stopped (an offer resent before the stop reached the sender, or the
        // sender missed our stop): tell it to stop again, do not start over.
        if self.files_cancelled.contains_key(&file_id) {
            self.log(format!("file {file_id:016x} offered again after it was stopped; telling {} to stop", short(&sender)));
            let _ = self.send_sealed(sender, &content::file_cancel(file_id, true), Pending::Control);
            return;
        }
        // Already received (the sender missed our final request): tell it again.
        if self.files_done.contains_key(&file_id) {
            if self.pull_capable(&sender) {
                let _ = self.send_sealed_datagram(sender, &content::file_request(file_id, offer.chunks, 0, 0));
            } else {
                let _ = self.send_sealed(sender, &content::file_request(file_id, offer.chunks, 0, 0), Pending::Control);
            }
            return;
        }
        // Offered again (resent, e.g. from the sender's file mailbox): keep
        // the chunks we have, so only the rest has to come (pull: ask for it).
        if let Some(f) = self.in_files.get_mut(&file_id) {
            if f.sender != sender || f.offer != offer { return; }
            f.active = Instant::now();
            let (got, total, accepted) = (f.got, f.offer.chunks, f.accepted);
            self.log(format!("file offered again by {}: {got} of {total} chunks already here", short(&from)));
            if accepted {
                self.fetch_file(file_id);
            }
            return;
        }
        if self.in_files.len() >= MAX_INCOMING_FILES
            || self.in_files.values().filter(|file| file.sender == sender).count() >= MAX_INCOMING_FILES_PER_SENDER {
            let _ = self.send_sealed(sender, &content::file_cancel(file_id, true), Pending::Control);
            return;
        }
        let accepted = self.takes_files_from(&sender)
            || pages::is_page_file(&offer.mime, &offer.name);
        // A file from a device of a person shows in the person's conversation. A copy from our own
        // device shows in the conversation with the contact it came from.
        let from = match self.sibling_file_peer(&sender, offer.file_id) {
            Some(peer) => peer,
            None => self.person_peer(&from),
        };
        self.broadcast(&Event::FileIncoming {
            file_id: offer.file_id,
            from,
            size: offer.size,
            mime: text(&offer.mime),
            name: text(&offer.name),
        });
        self.log(format!(
            "file on its way from {}: {} bytes",
            short(&from),
            offer.size
        ));
        self.in_files.insert(
            offer.file_id,
            InFile {
                from,
                parts: vec![None; offer.chunks as usize],
                got: 0,
                active: Instant::now(),
                sender,
                pull: None,
                req_seq: 0,
                accepted,
                offer,
            },
        );
        if accepted {
            self.fetch_file(file_id);
        } else {
            self.broadcast(&Event::FileAsk { file_id });
        }
    }

    /// Is a file from `sender` fetched without asking? From a friend of our
    /// apps or one of our own devices.
    fn takes_files_from(&self, sender: &Address) -> bool {
        let person = self.person_peer(sender);
        self.friends.contains(sender) || self.friends.contains(&person) || self.is_sibling(sender) || self.is_own_person(&person)
    }

    /// Tells the sender of an accepted file to send it: by requests where the
    /// pull way works, else with one "send it".
    fn fetch_file(&mut self, file_id: u64) {
        let Some(f) = self.in_files.get(&file_id) else { return };
        let sender = f.sender;
        if self.pull_capable(&sender) {
            self.pull_start(file_id);
        } else {
            let go = content::file_request(file_id, 0, content::FILE_GO, 0);
            let _ = self.send_sealed(sender, &go, Pending::Control);
        }
    }

    /// Our user takes an offered file.
    fn accept_file(&mut self, file_id: u64) {
        let Some(f) = self.in_files.get_mut(&file_id).filter(|f| !f.accepted) else { return };
        f.accepted = true;
        f.active = Instant::now();
        let total = f.offer.chunks;
        // The other screens drop their question.
        self.broadcast(&Event::FileProgress { file_id, done: 0, total, outgoing: false });
        self.fetch_file(file_id);
    }

    /// An app's friends. Waiting files from them are taken; the app is told
    /// about the others (it may just have connected).
    fn set_friends(&mut self, id: ClientId, first: bool, addrs: &[u8]) {
        if first {
            self.friends.clear();
        }
        self.friends.extend(addrs.chunks_exact(16).filter_map(Address::from_slice).take(MAX_FRIENDS.saturating_sub(self.friends.len())));
        let lines: Vec<String> = self.friends.iter().map(|a| a.to_string()).collect();
        let _ = crate::private_file::write(&self.data_dir.join(FRIENDS_FILE), lines.join("\n").as_bytes(), true);
        let waiting: Vec<(u64, Address)> = self.in_files.iter().filter(|(_, f)| !f.accepted).map(|(id, f)| (*id, f.sender)).collect();
        for (file_id, sender) in waiting {
            if self.takes_files_from(&sender) {
                self.accept_file(file_id);
            } else if let Some(f) = self.in_files.get(&file_id) {
                let offered = Event::FileIncoming { file_id, from: f.from, size: f.offer.size, mime: text(&f.offer.mime), name: text(&f.offer.name) };
                self.send_client(id, &offered);
                self.send_client(id, &Event::FileAsk { file_id });
            }
        }
    }

    /// The other side takes files the pull way and we reach it over LoRa.
    fn pull_capable(&self, peer: &Address) -> bool {
        self.file_pull
            && self.caps.get(peer).is_some_and(|c| c & maarse_core::appdata::CAP_FILE_PULL != 0)
            && self.path_kind(peer) != PathKind::Tcp
    }

    /// Starts (or resumes) asking for an incoming file, if its sender takes
    /// requests. One pull at a time per sender (two would put our requests
    /// on the air while the sender sends the other file's batch).
    fn pull_start(&mut self, file_id: u64) {
        let Some(f) = self.in_files.get(&file_id).filter(|f| f.accepted) else { return };
        let sender = f.sender;
        if !self.pull_capable(&sender) {
            return;
        }
        let busy = self.in_files.iter().any(|(id, o)| *id != file_id && o.sender == sender && o.pull.is_some());
        if busy {
            return; // started when the other file is done (finish_incoming)
        }
        let relayed = self.heard_via.get(&sender).is_some_and(|(_, _, h)| *h > 0);
        let start = if relayed { PULL_WINDOW_MAX_RELAYED } else { PULL_WINDOW_START };
        let chunk_ms = maarse_core::companion::RadioConfig::EU_DEFAULT.airtime().airtime_us(maarse_core::MAX_PACKET) / 1000 + 150;
        let f = self.in_files.get_mut(&file_id).unwrap();
        if f.pull.is_none() {
            f.pull = Some(PullRx {
                window: start,
                asked: Vec::new(),
                deadline: Instant::now(),
                retries: 0,
                chunk_ms,
                last_rx: None,
                troubled: false,
            });
        }
        self.pull_request(file_id);
    }

    /// Asks the sender for the next batch of missing chunks.
    fn pull_request(&mut self, file_id: u64) {
        let Some(f) = self.in_files.get_mut(&file_id) else { return };
        let Some(p) = f.pull.as_mut() else { return };
        let total = f.offer.chunks;
        let base = (0..total).find(|i| f.parts[*i as usize].is_none()).unwrap_or(total);
        let mut missing = 0u32;
        let mut asked = Vec::new();
        for i in 0..content::FILE_REQUEST_SPAN {
            let idx = base + i;
            if idx >= total {
                break;
            }
            if f.parts[idx as usize].is_none() {
                missing |= 1 << i;
                if asked.len() < p.window as usize {
                    asked.push(idx);
                }
            }
        }
        // Expect the first chunk of the batch within two chunk times plus
        // the request's own trip (each chunk then moves the deadline on).
        let wait = Duration::from_millis(p.chunk_ms as u64 * 2 + 1500 + p.retries as u64 * 500);
        p.deadline = Instant::now() + wait;
        p.asked = asked;
        p.last_rx = None;
        let count = p.window;
        let sender = f.sender;
        self.schedule(wait + Duration::from_millis(20), Timer::PullCheck(file_id));
        self.send_pull_request(file_id, sender, base, count, missing);
    }

    /// A request sealed with the file key (about 60 bytes on air instead of
    /// 112 as a sealed message: it is sent once per batch).
    fn send_pull_request(&mut self, file_id: u64, sender: Address, base: u16, count: u8, missing: u32) {
        let Some(f) = self.in_files.get_mut(&file_id) else { return };
        if f.req_seq >= PULL_REQ_INDEX {
            return; // 32768 requests for one file: never in practice
        }
        let idx = PULL_REQ_INDEX + f.req_seq;
        f.req_seq += 1;
        let key = f.offer.key;
        let mut ct = [0u8; 64];
        let Ok(n) = seal::seal_chunk(&key, file_id, idx, &content::file_request(file_id, base, count, missing), &mut ct) else {
            return;
        };
        let now = self.now_ms();
        if let Ok((_, actions)) = self.router.send_typed(PacketType::Datagram, sender, &ct[..n], token(), now) {
            self.apply(actions.into_iter().collect());
        }
    }

    /// A pull request's time is up: ask again (smaller batch), or give up.
    fn pull_check(&mut self, file_id: u64) {
        let Some(f) = self.in_files.get_mut(&file_id) else { return };
        let Some(p) = f.pull.as_mut() else { return };
        if Instant::now() < p.deadline {
            return; // a newer request is under way
        }
        p.retries += 1;
        p.troubled = true;
        p.window = (p.window.saturating_sub(1)).max(2);
        if p.retries > PULL_MAX_RETRIES {
            // The sender offers again (or keeps the file in its mailbox);
            // we then resume from what we have.
            f.pull = None;
            self.log(format!("file {file_id:016x}: no answer to our requests, waiting for the sender"));
            return;
        }
        self.pull_request(file_id);
    }

    /// A chunk of a pulled file arrived.
    fn pull_on_chunk(&mut self, file_id: u64, idx: u16) {
        let Some(f) = self.in_files.get_mut(&file_id) else { return };
        let Some(p) = f.pull.as_mut() else { return };
        let now = Instant::now();
        if let Some(prev) = p.last_rx {
            // Gap between two chunks of one batch: airtime plus spacing.
            let gap = now.duration_since(prev).as_millis().min(10_000) as u32;
            p.chunk_ms = (p.chunk_ms * 3 + gap) / 4;
        }
        p.last_rx = Some(now);
        p.retries = 0;
        let last_of_batch = p.asked.last().is_some_and(|l| idx >= *l);
        p.asked.retain(|i| *i != idx);
        if !p.asked.is_empty() && last_of_batch {
            // The batch is over but some of it was lost: ask for the gaps now.
            p.troubled = true;
            self.pull_request(file_id);
            return;
        }
        if p.asked.is_empty() {
            // The whole batch is here: next one at once, a bit bigger if clean.
            let relayed = self.heard_via.get(&f.sender).is_some_and(|(_, _, h)| *h > 0);
            let max = if relayed { PULL_WINDOW_MAX_RELAYED } else { PULL_WINDOW_MAX };
            if !p.troubled {
                p.window = (p.window + 1).min(max);
            }
            p.troubled = false;
            if f.got < f.offer.chunks {
                self.pull_request(file_id);
            }
        } else {
            // More of this batch to come: the next chunk within two chunk
            // times (one lost chunk in between is fine; the batch's last one
            // then triggers the next request).
            p.deadline = now + Duration::from_millis(p.chunk_ms as u64 * 2 + 500);
            let wait = p.deadline.duration_since(now);
            self.schedule(wait + Duration::from_millis(20), Timer::PullCheck(file_id));
        }
    }

    /// A request sealed with the file key: only the recipient has the key.
    fn on_sealed_request(&mut self, payload: &[u8]) {
        let Some((file_id, _)) = seal::chunk_header(payload) else { return };
        let Some(key) = self.out_files.get(&file_id).map(|f| f.key) else { return };
        let mut out = [0u8; 64];
        let Ok(n) = seal::open_chunk(&key, payload, &mut out) else { return };
        if let Some(Content::FileRequest(id, base, count, missing)) = content::parse(&out[..n])
            && id == file_id
        {
            self.on_file_request(None, file_id, base, count, missing);
        }
    }

    /// The recipient asks for chunks (we send the pull way). `from`: the
    /// sender of a sealed message (checked); None for a request sealed with
    /// the file key.
    fn on_file_request(&mut self, from: Option<Address>, file_id: u64, base: u16, count: u8, missing: u32) {
        let Some(dest) = self.out_files.get(&file_id).map(|f| f.dest) else {
            return;
        };
        if let Some(from) = from
            && dest != from
            && self.person_peer(&dest) != self.person_peer(&from)
        {
            return;
        }
        let f = self.out_files.get_mut(&file_id).unwrap();
        // "Send it your way": the recipient takes the file but does not ask
        // for it piece by piece.
        if count == content::FILE_GO {
            if f.mode == SendMode::Hold {
                f.mode = SendMode::Push;
                f.offer_acked = true;
                self.files_progressed(dest);
                self.pump_file(file_id);
            }
            return;
        }
        f.mode = SendMode::Pull(Instant::now());
        f.in_flight.clear();
        // Everything below base, and what the request does not list as missing, has arrived.
        let before = f.done;
        for i in 0..f.chunks {
            let here = i < base
                || (i - base < content::FILE_REQUEST_SPAN && missing & (1 << (i - base)) == 0);
            if here && !f.acked[i as usize] {
                f.acked[i as usize] = true;
                f.done += 1;
            }
        }
        let (done, total, f_confirm_by) = (f.done, f.chunks, f.confirm_by);
        if done > before {
            self.files_progressed(dest);
        }
        self.broadcast(&Event::FileProgress { file_id, done, total, outgoing: true });
        // While we wait for its word, only a request from the end counts as it:
        // one that lists missing chunks says the recipient does not have them.
        if base >= total || done >= total && f_confirm_by.is_none() {
            self.file_delivered(file_id);
            return;
        }
        let want: Vec<u16> = (0..content::FILE_REQUEST_SPAN)
            .filter(|i| missing & (1 << i) != 0)
            .filter_map(|i| base.checked_add(i))
            .filter(|i| *i < total)
            .take(count.max(1) as usize)
            .collect();
        for idx in want {
            let Some(ct) = self.sealed_chunk(file_id, idx) else { return };
            let now = self.now_ms();
            if let Ok((_, actions)) = self.router.send_typed(PacketType::Datagram, dest, &ct, token(), now) {
                self.apply(actions.into_iter().collect());
            }
        }
    }

    /// A chunk sealed for sending (from the file mailbox, or sealed now).
    fn sealed_chunk(&self, file_id: u64, idx: u16) -> Option<Vec<u8>> {
        let f = self.out_files.get(&file_id)?;
        if let Some(c) = f.sealed_chunks.as_ref() {
            return c.get(idx as usize).cloned();
        }
        let start = idx as usize * CHUNK_DATA;
        let end = (start + CHUNK_DATA).min(f.data.len());
        let mut ct = [0u8; 255];
        let n = seal::seal_chunk(&f.key, file_id, idx, f.data.get(start..end)?, &mut ct).ok()?;
        Some(ct[..n].to_vec())
    }

    fn on_chunk(&mut self, payload: &[u8]) {
        let Some((file_id, idx)) = seal::chunk_header(payload) else {
            return;
        };
        let Some(f) = self.in_files.get_mut(&file_id) else {
            return;
        };
        if !f.accepted || idx as usize >= f.parts.len() || f.parts[idx as usize].is_some() {
            return;
        }
        let mut out = [0u8; 255];
        let Ok(n) = seal::open_chunk(&f.offer.key, payload, &mut out) else {
            return;
        };
        let chunk_size = usize::from(f.offer.chunk_size);
        let offset = usize::from(idx) * chunk_size;
        let expected = (f.offer.size as usize).saturating_sub(offset).min(chunk_size);
        if n != expected { return; }
        f.parts[idx as usize] = Some(out[..n].to_vec());
        f.got += 1;
        f.active = Instant::now();
        let (got, total) = (f.got, f.offer.chunks);
        // A page or a page picture: the clients get each piece at once, so
        // they can draw the page while the rest comes (the whole file follows
        // at the end as for any file; the clients place pieces by offset).
        if pages::is_page_file(&f.offer.mime, &f.offer.name) {
            let off = idx as usize * f.offer.chunk_size as usize;
            for (k, part) in out[..n].chunks(MAX_TEXT).enumerate() {
                self.broadcast(&Event::FileChunk { file_id, offset: (off + k * MAX_TEXT) as u32, data: text(part) });
            }
        }
        self.broadcast(&Event::FileProgress {
            file_id,
            done: got,
            total,
            outgoing: false,
        });
        if got == total {
            self.finish_incoming(file_id);
        } else {
            self.pull_on_chunk(file_id, idx);
        }
    }

    fn finish_incoming(&mut self, file_id: u64) {
        let Some(f) = self.in_files.remove(&file_id) else { return; };
        let data: Vec<u8> = f.parts.into_iter().flatten().flatten().collect();
        let valid = data.len() == f.offer.size as usize && Sha256::digest(&data)[..16] == f.offer.hash;
        let sender = f.sender;
        // Written before anyone is told: a file we could not keep is not
        // delivered.
        let name = format!("{}-{}", short(&f.from), safe_name(&f.offer.name));
        let written = valid.then(|| {
            let dir = self.data_dir.join("files");
            fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join(&name), &data))
        });
        let kept = matches!(written, Some(Ok(())));
        // A completion receipt must only acknowledge an intact file.
        if kept {
            self.files_done.insert(file_id, Instant::now());
            if f.pull.is_some() {
                let idx = PULL_REQ_INDEX + f.req_seq.min(PULL_REQ_INDEX - 1);
                let mut ct = [0u8; 64];
                if let Ok(n) = seal::seal_chunk(&f.offer.key, file_id, idx, &content::file_request(file_id, f.offer.chunks, 0, 0), &mut ct) {
                    let now = self.now_ms();
                    if let Ok((_, actions)) = self.router.send_typed(PacketType::Datagram, sender, &ct[..n], token(), now) {
                        self.apply(actions.into_iter().collect());
                    }
                }
            }
        }
        if f.pull.is_some() {
            let next = self.in_files.iter().filter(|(_, other)| other.sender == sender && other.accepted).map(|(id, _)| *id).min();
            if let Some(id) = next { self.pull_start(id); }
        }
        if !kept {
            let why: &[u8] = match written {
                Some(Err(e)) => {
                    self.log(format!("file {name} could not be written: {e}"));
                    self.files_cancelled.insert(file_id, Instant::now());
                    b"could not be saved"
                }
                _ => b"checksum mismatch",
            };
            let _ = self.send_sealed(sender, &content::file_cancel(file_id, true), Pending::Control);
            self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: false, text: text(why) });
            return;
        }
        // Sent chunk by chunk: say that all of it is here (a pull transfer said
        // so above).
        if f.pull.is_none() {
            let _ = self.send_sealed(sender, &content::file_request(file_id, f.offer.chunks, 0, 0), Pending::Control);
        }
        self.log(format!("file received: {name} ({} bytes)", data.len()));
        for (i, part) in data.chunks(MAX_TEXT).enumerate() {
            self.broadcast(&Event::FileChunk {
                file_id,
                offset: (i * MAX_TEXT) as u32,
                data: text(part),
            });
        }
        self.broadcast(&Event::FileDone {
            file_id,
            ok: true,
            outgoing: false,
            text: text(name.as_bytes()),
        });
        // A file from a contact (not a copy from our own device, and not a page): our other devices get it too.
        if !self.is_sibling(&sender) && !pages::is_page_file(&f.offer.mime, &f.offer.name) {
            self.person_file_copy(f.from, &f.offer.mime, &f.offer.name, &data);
        }
    }

    // ---------- file limits and file mailbox (see filebox.rs) ----------

    /// The route type to `dest` based on where it was last heard.
    fn path_kind(&self, dest: &Address) -> PathKind {
        // A host found in the DHT (say behind NAT, through a relay; we may
        // never have heard its announce), or any node heard when we have
        // no radio at all (a phone node) and have heard over the backbone:
        // nothing on the way can be LoRa.
        // Ourselves (the owner looking at their own pages): no link at all,
        // nothing on the way is LoRa.
        if *dest == self.addr {
            return PathKind::Tcp;
        }
        let no_radio = !self.links.values().any(|(n, _)| !crate::extra_links::is_backbone(n));
        let heard = self.heard_via.get(dest);
        // Last heard on our own radio: not a TCP host, whatever the DHT
        // says. A DHT record outlives the internet connection (a phone that
        // was online earlier and is now only on LoRa); trusting it kept
        // file chunks off the radio, so pages never arrived.
        let on_our_radio = heard.is_some_and(|(l, tcp, _)| !*tcp && self.links.contains_key(l));
        if (self.dht_hosts.contains(dest) && !on_our_radio) || (no_radio && heard.is_some()) {
            return PathKind::Tcp;
        }
        if heard.is_none() {
            return PathKind::Unknown;
        }
        let in_dht = |a: &Address| self.dht.table.closest(a, 1).first().is_some_and(|c| c.id == *a);
        // Known backbone hosts: direct TCP neighbours (0 hops) and DHT contacts.
        let host_ids: HashSet<u16> = self
            .heard_via
            .iter()
            .filter(|(a, (_, tcp, hops))| *tcp && (*hops == 0 || in_dht(a)))
            .map(|(a, _)| a.path_id())
            .collect();
        let route = self.router.routes().get(dest).map(|r| r.path.clone());
        let dest_is_host = heard.is_some_and(|(_, tcp, hops)| *tcp && *hops == 0) || in_dht(dest);
        filebox::classify(&filebox::PathFacts {
            heard_tcp: heard.map(|h| h.1),
            route: route.as_deref(),
            dest_is_host,
            host_ids: &host_ids,
        })
    }

    /// True when the recipient was last heard over a satellite link.
    fn via_satellite(&self, dest: &Address) -> bool {
        self.heard_via.get(dest).and_then(|(l, _, _)| self.links.get(l)).is_some_and(|(n, _)| crate::satellite::is_satellite(n))
    }

    fn file_limit(&self, dest: &Address) -> filebox::Limit {
        // Files never cross a satellite link (see `satlink::allowed`).
        if self.via_satellite(dest) {
            return filebox::Limit { max_bytes: 0, via_lora: true, mailbox: false, est_airtime_s: 0 };
        }
        // The host does not know the modem's radio settings; the EU default
        // (SF9, 125 kHz, 10 % duty cycle) is used to estimate the airtime.
        let radio = maarse_core::companion::RadioConfig::EU_DEFAULT;
        filebox::limit(self.path_kind(dest), self.max_file, self.filebox.enabled(), &radio)
    }

    /// Puts an outgoing file in the file mailbox (sealed offer and chunks).
    fn deposit_file(&mut self, file_id: u64) -> bool {
        let Some(f) = self.out_files.get(&file_id) else {
            return false;
        };
        let mut chunks = Vec::with_capacity(f.chunks as usize);
        for idx in 0..f.chunks {
            let start = idx as usize * CHUNK_DATA;
            let end = (start + CHUNK_DATA).min(f.data.len());
            let mut ct = [0u8; 255];
            let Ok(n) = seal::seal_chunk(&f.key, file_id, idx, &f.data[start..end], &mut ct) else {
                return false;
            };
            chunks.push(ct[..n].to_vec());
        }
        let b = Boxed {
            recipient: f.dest,
            file_id,
            stored: filebox::unix_secs(SystemTime::now()),
            size: f.size,
            offer: f.sealed_offer.clone(),
            chunks,
        };
        match self.filebox.deposit(&b) {
            Ok(()) => {
                self.out_files.remove(&file_id);
                self.counters.deposits += 1;
                self.log(format!(
                    "recipient not answering; file ({} bytes) put in the file mailbox for {}",
                    b.size,
                    short(&b.recipient)
                ));
                self.broadcast(&Event::FileDone {
                    file_id,
                    ok: true,
                    outgoing: true,
                    text: text("put in mailbox".as_bytes()),
                });
                true
            }
            Err(e) => {
                self.log(format!("file could not be put in the file mailbox: {}", e.message()));
                false
            }
        }
    }

    /// Tries to deliver waiting files to `recipient`. Files over 8 KB
    /// wait until the recipient is reached over TCP.
    fn flush_filebox(&mut self, recipient: Address) {
        let waiting = self.filebox.waiting_for(&recipient);
        if waiting.is_empty() || !self.known.contains_key(&recipient) {
            return;
        }
        let kind = self.path_kind(&recipient);
        for file_id in waiting {
            if self.out_files.contains_key(&file_id) {
                continue;
            }
            let Some(b) = self.filebox.load(file_id) else {
                continue;
            };
            if b.size > LORA_MAX_FILE && kind != PathKind::Tcp {
                self.log(format!(
                    "file mailbox: file for {} ({} bytes) waiting for a TCP route",
                    short(&recipient),
                    b.size
                ));
                continue;
            }
            let now = self.now_ms();
            let Ok((msg_id, actions)) = self.router.send_direct(recipient, &b.offer, token(), now) else {
                continue;
            };
            self.expect_proof(&recipient, &b.offer, msg_id);
            self.log(format!("file mailbox: delivering file ({} bytes) to {}", b.size, short(&recipient)));
            let n = b.chunks.len();
            self.out_files.insert(
                file_id,
                OutFile {
                    dest: recipient,
                    data: Vec::new(),
                    key: [0; 32],
                    chunks: n as u16,
                    offer: Vec::new(),
                    offer_acked: false,
                    offer_sent: Instant::now(),
                    acked: vec![false; n],
                    done: 0,
                    in_flight: HashMap::new(),
                    srtt: None,
                    mode: SendMode::Hold,
                    created: Instant::now(),
                    progress: Instant::now(),
                    size: b.size,
                    sealed_offer: b.offer,
                    sealed_chunks: Some(b.chunks),
                    from_box: true,
                    page: false,
                    confirm_by: None,
                },
            );
            self.awaiting.insert(msg_id, Pending::FileOffer(file_id));
            self.apply(actions.into_iter().collect());
        }
    }

    // ---------- mailbox ----------

    /// A `Deposit`: STORE (a sender or a small post office hands us a
    /// message), SYNC (deliver a recipient's mail, wherever it is now) or
    /// DELIVERED (delete). Older senders send `recipient | sealed` without an
    /// op byte; that is stored as before.
    fn on_deposit(&mut self, payload: &[u8], hops: u8) {
        use maarse_core::mail::{self, Deposit};
        let Some(d) = Deposit::parse(payload) else {
            if let Some(recipient) = Address::from_slice(payload) {
                self.store_mail(recipient, payload[16..].to_vec(), true);
            }
            return;
        };
        match d.op {
            mail::OP_STORE => {
                // Acknowledged only if we keep it: the sender otherwise goes on.
                let stored = self.store_mail(d.recipient, d.body.to_vec(), true);
                while let Some(id) = self.router.store_wanted() {
                    let now = self.now_ms();
                    let actions = self.router.answer_store(id, stored, now);
                    self.apply(actions.into_iter().collect());
                }
            }
            mail::OP_SYNC => {
                let have: Vec<u32> = d.ids().collect();
                self.present.insert(d.recipient, Instant::now());
                self.flush_mailbox(d.recipient);
                self.fetch_mail(d.recipient, have);
            }
            mail::OP_BUNDLE if d.recipient == self.addr => {
                let items: Vec<Vec<u8>> = d.bundle().map(|m| m.to_vec()).collect();
                let mut kept = true;
                self.router.info.via = maarse_core::router::VIA_POST_OFFICE;
                for m in items {
                    if self.receipt_wanted.len() >= 256 {
                        self.receipt_wanted.clear();
                    }
                    self.receipt_wanted.insert(mail::receipt_id(&self.addr, &m));
                    kept &= self.open_direct(m, hops, true);
                }
                // The signature lets the post office delete what it sent: not
                // for a message we only hold in memory.
                while let Some(id) = self.router.signature_wanted() {
                    if !kept {
                        self.router.refuse_signature(id);
                        continue;
                    }
                    let signature = self.identity.sign_delivery(id);
                    let now = self.now_ms();
                    let actions = self.router.acknowledge_signed(id, signature, now);
                    self.apply(actions.into_iter().collect());
                }
            }
            // A recipient says it got mail we deposited: the same as an ack.
            mail::OP_RECEIPT if d.recipient == self.addr => {
                // A receipt is the message's ID, followed by the proof from a
                // recipient that has one.
                let words: Vec<u64> = d.receipts().collect();
                for (i, id) in words.iter().enumerate() {
                    let found = self
                        .outbox
                        .iter()
                        .find(|(_, m)| mail::receipt_id(&m.dest, &m.mail_sealed) == *id)
                        .filter(|(_, m)| self.receipt_proves(m, words.get(i + 1).copied()))
                        .map(|(msg_id, _)| *msg_id);
                    if let Some(msg_id) = found {
                        self.log(format!("delivery receipt for message {msg_id:016x}"));
                        self.router.info = maarse_core::router::MsgInfo { known: true, via: maarse_core::router::VIA_POST_OFFICE, ..Default::default() };
                        self.on_acked(msg_id);
                    }
                }
            }
            _ => {}
        }
    }

    /// Does the word after a receipt ID prove that the recipient of `m` has
    /// it? For mail to a person, any of its checked devices may prove it.
    fn receipt_proves(&self, m: &OutMsg, word: Option<u64>) -> bool {
        let matches = |p: Proof| word == Some(u64::from_le_bytes(p));
        let devices = self.person_proofs(&m.dest, &m.mail_sealed);
        if devices.is_empty() {
            m.mail_proof.is_none_or(matches)
        } else {
            devices.into_iter().any(matches)
        }
    }

    /// Tells `sender` that its mail, delivered by a post office, reached us.
    fn send_receipt(&mut self, sender: Address, id: u64, proof: Option<Proof>) {
        let mut p: maarse_core::router::Buf = maarse_core::router::Buf::new();
        let mut body = id.to_le_bytes().to_vec();
        body.extend_from_slice(proof.as_ref().map_or(&[], |p| &p[..]));
        if !maarse_core::mail::build(&mut p, &sender, maarse_core::mail::OP_RECEIPT, &body) {
            return;
        }
        let now = self.now_ms();
        if let Ok((msg_id, actions)) = self.router.send_typed(PacketType::Deposit, sender, &p, token(), now) {
            self.awaiting.insert(msg_id, Pending::Control);
            self.apply(actions.into_iter().collect());
        }
    }

    /// Accepts mail locally and optionally sends copies to replica hosts.
    fn store_mail(&mut self, recipient: Address, sealed: Vec<u8>, replicate: bool) -> bool {
        if !Self::valid_mail_size(&sealed) {
            return false;
        }
        let stored = self.store_mail_local(recipient, sealed.clone(), replicate, false);
        if replicate {
            self.replicate_mail(recipient, sealed, None);
        }
        stored
    }

    fn replicate_mail(&self, recipient: Address, sealed: Vec<u8>, confirm: Option<u64>) {
        let replicas = self.mail_replicas(&recipient);
        if replicas.is_empty() {
            return;
        }
        let identity = self.identity.clone();
        let my_ep = self.dht.public_ep.clone();
        let configured = self.dht.allowed_endpoints.clone();
        let reply = confirm.zip(self.tx.clone());
        let allow_legacy = self.mail_replica_ids.is_empty();
        self.start_mail_job(move || {
            let request = dht::Req::MailStore { recipient, sealed };
            let mut reply = reply;
            for c in replicas {
                let response = dht::rpc(&c, &configured, &identity, my_ep.as_deref(), &request, allow_legacy);
                if matches!(response, Some((_, dht::Resp::Stored(true))))
                    && let Some((msg_id, tx)) = reply.take()
                {
                    let _ = tx.send(In::MailReplicated { msg_id });
                }
            }
        });
    }

    fn valid_mail_size(sealed: &[u8]) -> bool {
        !sealed.is_empty() && sealed.len() <= MAX_DIRECT_PAYLOAD
    }

    /// Does a sealed message of `len` bytes fit in a deposit at a post office?
    fn fits_deposit(len: usize) -> bool {
        len + 16 <= MAX_DIRECT_PAYLOAD
    }

    fn store_mail_local(&mut self, recipient: Address, sealed: Vec<u8>, replicate: bool, fetched: bool) -> bool {
        if !Self::valid_mail_size(&sealed) || (self.no_post_office && !fetched) {
            return false;
        }
        let id = maarse_core::dedup::packet_id(PacketType::Data, &recipient, &sealed);
        let existing = self.mailbox.get(&recipient);
        if existing.is_some_and(|box_| box_.contains_key(&id)) {
            return true;
        }
        if existing.is_some_and(|box_| box_.len() >= MAILBOX_PER_RECIPIENT) {
            self.log(format!("mailbox full for {}", short(&recipient)));
            return false;
        }
        // Fetched mail shares the main budget and has a finite ceiling even
        // when ordinary post storage is explicitly configured as unlimited.
        let quota = match (fetched, self.mail_quota) {
            (true, 0) => FETCHED_MAIL_CEILING,
            (true, quota) => quota.min(FETCHED_MAIL_CEILING),
            (false, quota) => quota,
        };
        if quota > 0 && self.mail_bytes() + MAIL_RECORD_OVERHEAD + sealed.len() as u64 > quota {
            self.log(format!("post office: quota full for {}", short(&recipient)));
            return false;
        }

        let box_ = self.mailbox.entry(recipient).or_default();
        box_.insert(id, Mail { sealed, stored: SystemTime::now() });
        let count = box_.len();
        if !self.save_mailbox() {
            let box_ = self.mailbox.get_mut(&recipient).unwrap();
            box_.remove(&id);
            if box_.is_empty() {
                self.mailbox.remove(&recipient);
            }
            return false;
        }

        if let Some(t) = self.tele.as_mut() {
            t.mail(if replicate { "stored (sent here)" } else { "stored (copy from another host)" });
            t.mail_stored(id, &recipient, !replicate);
        }
        self.log(format!("post office: stored message for {} ({count} in total)", short(&recipient)));
        self.update_tim();
        self.mail_retry.entry(recipient).or_insert((Instant::now() + MAIL_RETRY_FIRST, 0));
        if !fetched {
            self.flush_mailbox(recipient);
        }
        true
    }

    /// Limit network work generated by inbound mail, with no unbounded queue.
    fn start_mail_job(&self, job: impl FnOnce() + Send + 'static) -> bool {
        use std::sync::atomic::Ordering::Relaxed;

        struct Slot(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl Drop for Slot {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Relaxed);
            }
        }

        if self.mail_jobs.try_update(Relaxed, Relaxed, |active| {
            (active < MAX_MAIL_JOBS).then_some(active + 1)
        }).is_err() {
            return false;
        }
        let slot = Slot(self.mail_jobs.clone());
        std::thread::Builder::new().spawn(move || {
            let _slot = slot;
            job();
        }).is_ok()
    }

    fn mail_replicas(&self, recipient: &Address) -> Vec<Contact> {
        // Only hosts that keep mail (unknown counts as yes, as before). The
        // recipient itself is not a post office for its own mail.
        let mut contacts: Vec<Contact> = self
            .dht
            .table
            .all()
            .into_iter()
            .filter(|c| c.id != *recipient)
            .filter(|c| self.mail_replica_ids.is_empty() || self.mail_replica_ids.contains(&c.id))
            .filter(|c| self.caps_of.get(&c.id).is_none_or(|(k, _)| k.post_office))
            .collect();
        let mut addrs: Vec<Address> = contacts.iter().map(|c| c.id).collect();
        if self.dht.public_ep.is_some() && !self.no_post_office
            && (self.mail_replica_ids.is_empty() || self.mail_replica_ids.contains(&self.addr))
        {
            addrs.push(self.addr);
        }
        // Rendezvous hashing: the REPLICAS highest scores (as mail::replicas).
        addrs.sort_by_key(|a| std::cmp::Reverse(maarse_core::mail::score(a, recipient)));
        addrs.dedup();
        let pick: Vec<Address> = addrs.into_iter().take(maarse_core::mail::REPLICAS).collect();
        contacts.retain(|c| pick.contains(&c.id) && c.id != self.addr);
        contacts
    }

    /// Has the backbone heard `recipient`: in the DHT's heard table, or
    /// heard by us over a TCP link?
    fn backbone_knows(&self, recipient: &Address) -> bool {
        self.dht.heard.get(recipient).is_some_and(|h| h.alive(Instant::now()))
            || self.dht.store.get(recipient).is_some_and(|r| r.gw != self.addr)
            || self.heard_via.get(recipient).is_some_and(|(_, tcp, _)| *tcp)
    }

    /// Asks the replicas for `recipient`'s mail (answers come back as
    /// `In::MailFetched`), at most every `MAIL_FETCH_EVERY` per recipient
    /// unless the recipient has just synced.
    fn fetch_mail(&mut self, recipient: Address, have: Vec<u32>) {
        let Some(tx) = self.tx.clone() else { return };
        let replicas = self.mail_replicas(&recipient);
        if replicas.is_empty() {
            return;
        }
        if self.fetch_asked.get(&recipient).is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        let identity = self.identity.clone();
        let my_ep = self.dht.public_ep.clone();
        let configured = self.dht.allowed_endpoints.clone();
        let allow_legacy = self.mail_replica_ids.is_empty();
        if self.start_mail_job(move || {
            let mut items: Vec<Vec<u8>> = Vec::new();
            for c in replicas {
                if let Some((_, dht::Resp::Mail(v))) = dht::rpc(&c, &configured, &identity, my_ep.as_deref(), &dht::Req::MailFetch { recipient, have: have.clone() }, allow_legacy) {
                    for m in v {
                        if !items.contains(&m) {
                            items.push(m);
                        }
                    }
                }
            }
            let _ = tx.send(In::MailFetched { recipient, items });
        }) {
            self.fetch_asked.insert(recipient, Instant::now());
        }
    }

    /// Recipients with mail waiting, told in our hellos ("mail waiting").
    fn update_tim(&mut self) {
        let ids: Vec<u16> = self.mailbox.iter().filter(|(_, m)| !m.is_empty()).map(|(a, _)| a.path_id()).take(4).collect();
        self.router.mail_waiting.clear();
        for id in ids {
            let _ = self.router.mail_waiting.push(id);
        }
    }

    /// A `MailSync` heard over the radio: the asker is here. Deliver what we
    /// hold; if it named us its home post office, fetch the copies first.
    fn on_mail_sync(&mut self, asker: Address, payload: &[u8]) {
        let (home, have) = maarse_core::mail::parse_sync(payload);
        let holds = self.mailbox.get(&asker).is_some_and(|m| !m.is_empty());
        let named = home == Some(self.addr.path_id());
        // A device of a person: the person's mail too.
        self.person_mail_sync(asker, named);
        if !holds && !named {
            return;
        }
        self.present.insert(asker, Instant::now());
        self.mail_asked_for(asker);
        self.flush_mailbox(asker);
        if named {
            self.fetch_mail(asker, have.to_vec());
        }
    }

    /// Tries to deliver waiting mail to `recipient`.
    fn flush_mailbox(&mut self, recipient: Address) {
        crate::debug::push("mail", serde_json::json!({"op": "deliver waiting mail", "recipient": crate::debug::hex(&recipient.0), "waiting": self.mailbox.get(&recipient).map_or(0, |m| m.len())}));
        if let Some(t) = self.tele.as_mut() {
            t.mail("delivery attempt");
        }
        // Mail kept for a person goes to one of its devices.
        if !self.known.contains_key(&recipient) && self.flush_person_mail(recipient, None) {
            return;
        }
        self.flush_filebox(recipient);
        let Some(mails) = self.mailbox.get(&recipient) else {
            return;
        };
        if mails.is_empty()
            || !self.router.has_route(&recipient) && !self.known.contains_key(&recipient)
        {
            return;
        }
        // A recipient that reads bundles gets several messages per packet.
        // Also for a single message: a bundle is how the recipient learns the
        // mail came from a post office and sends the sender a delivery
        // receipt. A message too long for a bundle goes as ordinary data.
        let bundles = self.caps.get(&recipient).is_some_and(|c| c & maarse_core::appdata::CAP_BUNDLE != 0);
        let (all, single) = self.due_mail(recipient, recipient, bundles);
        self.send_bundles(recipient, recipient, &all);
        if single.is_empty() {
            return;
        }
        self.log(format!(
            "mailbox: trying to deliver {} message(s) to {}",
            single.len(),
            short(&recipient)
        ));
        for (stored, sealed) in single {
            let now = self.now_ms();
            if let Ok((msg_id, actions)) = self.router.send_direct(recipient, &sealed, token(), now)
            {
                self.awaiting
                    .insert(msg_id, Pending::MailDelivery(recipient));
                self.mail_alias.insert(msg_id, stored);
                self.apply(actions.into_iter().collect());
            }
        }
    }

    /// The part of the mail kept for `recipient` that is sent to `to` now, as (bundled, on their own).
    /// Oldest first, so that what waited arrives in the order it was written. A round is small and
    /// what was just sent there is not sent again: everything at once fills the air on LoRa, and the
    /// copies then collide with each other. The rest follows as acknowledgements come in. What has
    /// been tried less often goes first: a few messages whose acknowledgement is lost every time
    /// must not keep the newer ones from being sent at all.
    fn due_mail(&mut self, recipient: Address, to: Address, bundles: bool) -> (Vec<(u64, Vec<u8>)>, Vec<(u64, Vec<u8>)>) {
        let Some(mails) = self.mailbox.get(&recipient) else { return Default::default() };
        let tried = |id: u64| self.mail_flying.get(&(id, to));
        let mut waiting: Vec<(&u64, &Mail)> = mails
            .iter()
            .filter(|(id, _)| tried(**id).is_none_or(|t| t.sent.is_none_or(|at| at.elapsed() >= MAIL_AGAIN)))
            .collect();
        waiting.sort_by_key(|(id, m)| (tried(**id).map_or(0, |t| t.times), m.stored));
        let (mut all, mut single): (Vec<(u64, Vec<u8>)>, Vec<(u64, Vec<u8>)>) = waiting
            .into_iter()
            .take(MAIL_ROUND)
            .map(|(id, m)| (*id, m.sealed.clone()))
            .partition(|(_, sealed)| bundles && sealed.len() <= maarse_core::mail::MAX_BUNDLED);
        all.truncate(MAIL_ROUND);
        single.truncate(MAIL_ROUND_SINGLE);
        let now = Instant::now();
        for (id, _) in all.iter().chain(&single) {
            let t = self.mail_flying.entry((*id, to)).or_default();
            t.sent = Some(now);
            t.times = t.times.saturating_add(1);
        }
        // Mail that is gone (delivered or too old) is forgotten here too.
        if self.mail_flying.len() > 4096 {
            let mailbox = &self.mailbox;
            self.mail_flying.retain(|(id, _), _| mailbox.values().any(|m| m.contains_key(id)));
        }
        (all, single)
    }

    /// The recipient asks for its mail: what was on its way did not get there.
    fn mail_asked_for(&mut self, recipient: Address) {
        let Some(mails) = self.mailbox.get(&recipient) else { return };
        for ((id, _), t) in self.mail_flying.iter_mut() {
            if mails.contains_key(id) {
                t.sent = None;
            }
        }
    }

    fn save_mailbox(&self) -> bool {
        let path = self.data_dir.join("mailbox.bin");
        let temp = path.with_extension("tmp");
        let result = (|| -> std::io::Result<()> {
            use std::io::Write;

            let mut writer = std::io::BufWriter::new(fs::File::create(&temp)?);
            // Format: recipient (16) | stored (u64 sec.) | length (u16) | message
            for (recipient, mails) in &self.mailbox {
                for mail in mails.values() {
                    let stored = mail.stored.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
                    writer.write_all(&recipient.0)?;
                    writer.write_all(&stored.to_le_bytes())?;
                    writer.write_all(&(mail.sealed.len() as u16).to_le_bytes())?;
                    writer.write_all(&mail.sealed)?;
                }
            }
            writer.flush()?;
            writer.get_ref().sync_all()?;
            drop(writer);
            fs::rename(&temp, &path)
        })();
        if let Err(err) = result {
            let _ = fs::remove_file(&temp);
            eprintln!("Could not save mailbox {}: {err}", path.display());
            return false;
        }
        true
    }

    fn load_mailbox(&mut self) {
        let Ok(b) = fs::read(self.data_dir.join("mailbox.bin")) else {
            return;
        };
        let mut i = 0;
        while i + 26 <= b.len() {
            let r = Address::from_slice(&b[i..i + 16]).unwrap_or_default();
            let t = u64::from_le_bytes(b[i + 16..i + 24].try_into().unwrap_or_default());
            let n = u16::from_le_bytes([b[i + 24], b[i + 25]]) as usize;
            let Some(sealed) = b.get(i + 26..i + 26 + n) else {
                break;
            };
            let id = maarse_core::dedup::packet_id(PacketType::Data, &r, sealed);
            self.mailbox.entry(r).or_default().insert(
                id,
                Mail {
                    sealed: sealed.to_vec(),
                    stored: UNIX_EPOCH + Duration::from_secs(t),
                },
            );
            i += 26 + n;
        }
        if i != b.len() {
            datafiles::keep_copy(&self.data_dir, "mailbox.bin", &b);
        }
        // Kept mail is announced as waiting and tried again, as when it arrived.
        let first = Instant::now() + MAIL_RETRY_FIRST;
        for recipient in self.mailbox.keys() {
            self.mail_retry.entry(*recipient).or_insert((first, 0));
        }
        self.update_tim();
    }

    /// A way out appeared (a repeater came back): look for a route to those
    /// whose messages wait, instead of sitting until the next scheduled retry.
    /// The route, once learned, delivers them. A few at a time and not often:
    /// a route search is a flood.
    fn retry_waiting_soon(&mut self) {
        if self.relay_back_tried.is_some_and(|t| t.elapsed() < RELAY_BACK_EVERY) {
            return;
        }
        let mut waiting: Vec<(SystemTime, Address)> = self
            .mailbox
            .iter()
            .filter(|(r, mails)| !mails.is_empty() && !self.router.has_route(r) && !self.backbone_knows(r))
            .filter_map(|(r, mails)| mails.values().map(|m| m.stored).min().map(|oldest| (oldest, *r)))
            .collect();
        if waiting.is_empty() {
            return;
        }
        waiting.sort_by_key(|w| w.0);
        self.relay_back_tried = Some(Instant::now());
        for (_, recipient) in waiting.into_iter().take(RELAY_BACK_SEARCHES) {
            let now = self.now_ms();
            let actions = self.router.retry_path(recipient, token(), now);
            self.apply(actions.into_iter().collect());
        }
    }

    // ---------- maintenance ----------

    /// Moving (a car, a phone on the way): said in our announces, and routes to
    /// us go stale fast. By the person's setting, or by our own positions.
    fn mobile_step(&mut self) {
        let now = self.now_ms();
        let s = self.ext.sharing;
        let (lat, lon) = if s.precision == 0 { (0, 0) } else { (s.lat_e7, s.lon_e7) };
        let gps = self.movement.update(lat, lon, now)
            && !matches!(self.router.role, maarse_core::router::Role::Repeater | maarse_core::router::Role::Anchor)
            && !self.ext.site.is_set();
        self.router.mobile = s.moves || gps;
        // Carrying for others, if the person switched it on: four copies, as a
        // relay radio, to neighbours that move, and room for many.
        let relaying = self.router.role == maarse_core::router::Role::Relay;
        self.router.carry_copies = if s.carry || relaying { maarse_core::autorole::RELAY_CARRY_COPIES } else { 0 };
        self.router.carry_smart = s.carry || relaying;
        self.router.carry_max = if s.carry { maarse_core::router::CARRY_CAP } else { maarse_core::router::CARRY_MAX };
    }

    /// Automatic forest mode (role auto), every 15 s: client while a repeater is in range, relay when none is.
    fn auto_role_step(&mut self) {
        let now = self.now_ms();
        let Some(auto) = self.auto.as_mut().filter(|a| a.due(now)) else {
            return;
        };
        if let Some((role, why)) = auto.step(&self.router, now, || OsRng.next_u32()) {
            self.router.set_role(role);
            self.mobile_step();
            eprintln!("{}", why.text());
            // Neighbours learn our role only from announces: tell them soon.
            self.announce();
        }
    }

    fn housekeeping(&mut self) {
        self.auto_role_step();
        self.mobile_step();
        self.backbone_upkeep();
        if crate::debug::enabled() {
            self.debug_snapshot();
            crate::debug::flush();
        }
        // Telemetry exists on maarse-server and with --public-map.
        self.telemetry_upkeep();
        // Every 10 minutes: tell each trunk's far end who is on our side.
        if Instant::now() >= self.next_summary {
            self.next_summary = Instant::now() + Duration::from_secs(600);
            let trunks: Vec<LinkId> = self.links.iter().filter(|(_, (n, _))| n.starts_with("trunk ")).map(|(id, _)| *id).collect();
            for link in trunks {
                let mut bits = [0u8; maarse_core::bloom::BYTES];
                for (a, (l, tcp, _)) in &self.heard_via {
                    if !*tcp && *l != link && !self.links.get(l).is_some_and(|(n, _)| n.starts_with("trunk ")) {
                        maarse_core::bloom::insert(&mut bits, a);
                    }
                }
                maarse_core::bloom::insert(&mut bits, &self.addr);
                if let Ok(pkt) = encode(&Header::new(PacketType::Summary, self.addr), &bits) {
                    self.send_links_only(&pkt, Only::Link(link));
                }
            }
        }
        // Post office: without the backbone, try again to deliver what we
        // hold after 5, 15 and 35 minutes, then wait for the recipient to ask.
        // With the backbone, presence ("X is here") and syncs deliver more
        // cheaply (maarse-sim: unlimited retries cost 40 % more airtime).
        let backbone = self.links.values().any(|(n, _)| crate::extra_links::is_backbone(n));
        let due: Vec<Address> = self.mail_retry.iter().filter(|(_, (t, _))| Instant::now() >= *t).map(|(a, _)| *a).collect();
        for r in due {
            let step = self.mail_retry[&r].1 + 1;
            let next = RULES.mail_retry_after(step);
            // Presence only delivers for a recipient the backbone has heard;
            // one behind a trunk or a radio-only host never shows up there,
            // so keep retrying (maarse-sim preset bornholm_alone).
            let cheap = backbone && self.backbone_knows(&r);
            let Some(next) = next.filter(|_| !cheap && self.mailbox.get(&r).is_some_and(|m| !m.is_empty())) else {
                self.mail_retry.remove(&r);
                continue;
            };
            self.mail_retry.insert(r, (Instant::now() + Duration::from_millis(next), step));
            self.flush_mailbox(r);
        }
        self.present.retain(|_, t| t.elapsed() < MAIL_PRESENT);
        self.tun_tick();
        self.hist_maintain();
        self.person_maintain();
        self.mailkey_maintain();
        self.group_maintain();
        self.history_maintain();
        self.sensors_tick();
        self.seqs.save();
        // A host has the system clock (NTP): stratum 1 in our hellos.
        let now = self.now_ms();
        self.router.clock.set(unix_now(), now, 1);
        let now = Instant::now();
        // Messages without an acknowledgement: put them in the recipient's mailbox.
        // MAARSE_DEPOSIT_AFTER_S makes it possible to test the mailbox quickly.
        let after = std::env::var("MAARSE_DEPOSIT_AFTER_S")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(Duration::from_secs)
            .unwrap_or(DEPOSIT_AFTER);
        let late: Vec<u64> = self
            .outbox
            .iter()
            .filter(|(_, m)| !m.deposited && m.sent.elapsed().unwrap_or_default() > after
                && m.next_deposit.is_none_or(|retry| now >= retry))
            .map(|(id, _)| *id)
            .collect();
        for id in late {
            self.try_deposit(id);
        }
        self.retry_outgoing();
        let before = self.outbox.len();
        self.outbox.retain(|_, m| handover::still_ours(m));
        if self.outbox.len() < before {
            self.save_outbox();
        }
        self.ask_for_mail();

        // Files: resend chunks without an acknowledgement. If the recipient does not answer,
        // the file is put in the file mailbox (if enabled), otherwise it is abandoned.
        let ids: Vec<u64> = self.out_files.keys().copied().collect();
        for file_id in ids {
            let Some(f) = self.out_files.get(&file_id) else {
                continue;
            };
            if let Some(by) = f.confirm_by {
                if now >= by {
                    let dest = f.dest;
                    // From the file mailbox: it stays there and is tried again.
                    let boxed = self.out_files.remove(&file_id).is_some_and(|f| f.from_box);
                    self.log(format!("file to {}: the recipient did not say it has the file", short(&dest)));
                    if !boxed {
                        self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: true, text: text(b"not confirmed by the recipient") });
                    }
                }
                continue;
            }
            let age = now.duration_since(f.created);
            let late = !f.offer_acked && age > after;
            let stalled = now.duration_since(f.progress) > FILE_TIMEOUT;
            if f.page && age > PAGE_REPLY_TIMEOUT {
                let dest = f.dest;
                self.out_files.remove(&file_id);
                self.log(format!("page to {} not taken; dropped", short(&dest)));
                self.broadcast(&Event::FileDone { file_id, ok: false, outgoing: true, text: text(b"page not taken") });
                continue;
            }
            if !f.from_box && !f.page && self.filebox.enabled() && (late || stalled) && self.deposit_file(file_id) {
                continue;
            }
            if stalled {
                // From the file mailbox: the file stays and is tried again
                // the next time the recipient shows up.
                if self.out_files.remove(&file_id).is_some_and(|f| f.from_box) {
                    continue;
                }
                self.broadcast(&Event::FileDone {
                    file_id,
                    ok: false,
                    outgoing: true,
                    text: text(b"the recipient did not answer"),
                });
                continue;
            }
            // Pull: no request for a while (lost, or the recipient gave up
            // asking): offer again; the recipient answers with what it lacks.
            if let Some(f) = self.out_files.get_mut(&file_id)
                && let SendMode::Pull(last) = f.mode
                && now.duration_since(last) > PULL_STALL
            {
                f.mode = SendMode::Hold;
                f.offer_acked = false;
                f.offer_sent = now - CHUNK_TIMEOUT - Duration::from_secs(1);
            }
            let mut resend_offer = None;
            let tcp = self.out_files.get(&file_id).is_some_and(|f| self.path_kind(&f.dest) == PathKind::Tcp);
            let srtt = self.out_files.get(&file_id).and_then(|f| f.srtt);
            let timeout = if tcp { CHUNK_TIMEOUT } else { lora_chunk_timeout(srtt) };
            if let Some(f) = self.out_files.get_mut(&file_id) {
                f.in_flight
                    .retain(|_, sent| now.duration_since(*sent) < timeout);
                if !f.offer_acked && now.duration_since(f.offer_sent) > timeout {
                    f.offer_sent = now;
                    resend_offer = Some((f.dest, f.offer.clone(), f.from_box, f.sealed_offer.clone()));
                }
            }
            match resend_offer {
                Some((dest, _, true, sealed)) => {
                    let t = self.now_ms();
                    if let Ok((msg_id, actions)) = self.router.send_direct(dest, &sealed, token(), t) {
                        self.expect_proof(&dest, &sealed, msg_id);
                        self.awaiting.insert(msg_id, Pending::FileOffer(file_id));
                        self.apply(actions.into_iter().collect());
                    }
                }
                Some((dest, offer, false, _)) => {
                    if self.send_sealed(dest, &offer, Pending::FileOffer(file_id)).is_ok() {
                        let sealed = std::mem::take(&mut self.last_sealed);
                        if let Some(f) = self.out_files.get_mut(&file_id) {
                            f.sealed_offer = sealed;
                        }
                    }
                }
                None => {}
            }
            self.pump_file(file_id);
        }
        // Old files in the file mailbox.
        for (r, id) in self.filebox.expire(SystemTime::now()) {
            self.log(format!("file mailbox: file {id:016x} for {} expired after 7 days", short(&r)));
        }
        self.files_done.retain(|_, t| now.duration_since(*t) < Duration::from_secs(24 * 3600));
        self.files_cancelled.retain(|_, t| now.duration_since(*t) < Duration::from_secs(24 * 3600));
        // Half-finished incoming files.
        let stale: Vec<u64> = self
            .in_files
            .iter()
            .filter(|(_, f)| now.duration_since(f.active) > FILE_TIMEOUT)
            .map(|(id, _)| *id)
            .collect();
        for file_id in stale {
            self.in_files.remove(&file_id);
            self.broadcast(&Event::FileDone {
                file_id,
                ok: false,
                outgoing: false,
                text: text(b"transfer aborted"),
            });
        }
        // Old mail.
        let before = self.mailbox.values().map(|m| m.len()).sum::<usize>();
        for mails in self.mailbox.values_mut() {
            mails.retain(|_, m| m.stored.elapsed().map(|e| e < MAILBOX_TTL).unwrap_or(true));
        }
        self.mailbox.retain(|_, m| !m.is_empty());
        if self.mailbox.values().map(|m| m.len()).sum::<usize>() != before {
            self.save_mailbox();
        }
    }

    // ---------- web clients ----------

    fn send_client(&self, id: ClientId, ev: &Event) {
        if let Some(tx) = self.clients.get(&id) {
            let _ = tx.send(ev.encode().to_vec());
        }
    }

    /// The tone a radio with a buzzer plays for this event, if it is one to hear.
    fn ring_radios(&self, ev: &Event) {
        use maarse_core::tones::{kind, mentions};
        let k = match ev {
            Event::DirectReceived { .. } => kind::DIRECT,
            Event::ChannelReceived { channel, text, .. } => {
                if mentions(text, &self.ext.name) {
                    kind::MENTION
                } else if self.groups.is_group(&channel.0) {
                    kind::GROUP
                } else {
                    kind::CHANNEL
                }
            }
            Event::Alert { .. } => kind::WARNING,
            _ => return,
        };
        crate::fwupdate::ring_radios(k);
    }

    fn broadcast(&mut self, ev: &Event) {
        self.hist_observe(ev);
        self.ring_radios(ev);
        if matches!(ev, Event::DirectReceived { .. } | Event::ChannelReceived { .. }) {
            if self.inbox.len() >= 100 {
                self.inbox.pop_front();
            }
            self.inbox.push_back(ev.clone());
        }
        let f = ev.encode().to_vec();
        for tx in self.clients.values() {
            let _ = tx.send(f.clone());
        }
    }

    /// The details of the message in the next event, when we know them.
    fn broadcast_info(&mut self) {
        let i = &self.router.info;
        if !i.known {
            return;
        }
        let ev = Event::MessageInfo { via: i.via, snr: i.snr, tries: i.tries, secs: 0, path: text(&i.path_bytes()) };
        self.broadcast(&ev);
    }

    fn broadcast_log(&mut self, msg: String) {
        self.broadcast(&Event::Log {
            text: text(msg.as_bytes()),
        });
    }

    fn greet(&self, id: ClientId) {
        self.group_greet(id);
        self.send_client(id, &self.info());
        for (ch, (name, _)) in &self.channels {
            self.send_client(
                id,
                &Event::ChannelJoined {
                    channel: *ch,
                    name: text(name.as_bytes()),
                },
            );
        }
        for (a, pk) in &self.known {
            self.send_client(id, &Event::Heard { addr: *a, hops: 0, identity: Some(pk.to_bytes()) });
        }
        self.hist_greet(id);
        for ev in &self.inbox {
            self.send_client(id, ev);
        }
        let msg = format!(
            "Connected to maarse-host. {} link(s) up.",
            self.links.len()
        );
        self.send_client(
            id,
            &Event::Log {
                text: text(msg.as_bytes()),
            },
        );
    }

    fn info(&self) -> Event {
        Event::Info {
            addr: self.addr,
            repeater: true,
            version: maarse_core::companion::PROTOCOL_VERSION,
            max_text: (MAX_FS_TEXT - 1) as u8,
            max_file: self.max_file,
            identity: Some(self.identity.public().to_bytes()),
        }
    }

    fn region_hello(&self) -> Vec<u8> {
        crate::links::region_hello_with_caps(self.router.strict_region, &self.router.regions, &self.my_caps())
    }

    fn flush_observations(&mut self) {
        let Some(target) = self.observers.target.as_ref() else { return };
        let Some((_, (_, tx))) = self.links.iter().find(|(id, (name, _))| {
            *name == target.link && self.link_caps.get(id).is_some_and(|caps| caps.observe)
        }) else { return };
        if let Some(report) = self.observers.report(&self.identity) {
            tx.send_observations(report);
        }
    }

    /// Bytes of mail kept for others.
    fn mail_bytes(&self) -> u64 {
        self.mailbox.values().flat_map(|m| m.values()).map(|mail| MAIL_RECORD_OVERHEAD + mail.sealed.len() as u64).sum()
    }

    /// What this host offers the backbone (see `dht::Caps`).
    fn my_caps(&self) -> dht::Caps {
        let free = if self.mail_quota == 0 { u32::MAX } else { (self.mail_quota.saturating_sub(self.mail_bytes()) / (1024 * 1024)) as u32 };
        dht::Caps {
            version: crate::VERSION.to_string(),
            server: self.backbone,
            radio: self.links.values().any(|(n, _)| link_kind(n) != "backbone"),
            regions: self.router.regions.iter().copied().collect(),
            post_office: !self.no_post_office && (self.mail_quota == 0 || self.mail_bytes() < self.mail_quota),
            mail_free_mb: free,
            relay: !self.no_relay && self.dht.public_ep.is_some(),
            call_test: self.call_test.enabled(),
            observe: self.observers.collecting(),
            open_channel_names: true,
        }
    }

    /// Sets regions (comma-separated) and tells backbone peers.
    fn set_regions(&mut self, names: &str, strict: bool) {
        self.region_names = maarse_core::region::names(names)
            .map(str::to_lowercase)
            .take(maarse_core::region::MAX_REGIONS)
            .collect();
        self.router.regions = maarse_core::region::parse_list(&self.region_names.join(","));
        self.router.strict_region = strict;
        let hello = self.region_hello();
        for (name, tx) in self.links.values() {
            if crate::extra_links::is_backbone(&name) {
                let _ = tx.send(hello.clone());
            }
        }
    }

    fn regions_event(&self) -> Event {
        let names = self.region_names.join(",");
        Event::Regions {
            strict: self.router.strict_region,
            names: text(&names.as_bytes()[..names.len().min(MAX_TEXT)]),
        }
    }

    fn join_channel(&mut self, name: &str, save: bool) -> (Address, String) {
        // `name@region`: the region tags messages we send to the channel.
        let (base, region) = maarse_core::region::split_channel(name);
        let (mut name, key) = normalize_channel(base);
        if !region.is_empty() {
            name = format!("{name}@{}", region.to_lowercase());
        }
        self.join_key(name, key, save)
    }

    /// Private channel with a random key from an invitation.
    fn join_private_channel(&mut self, name: &str, key: [u8; 32], save: bool) -> (Address, String) {
        let mut name: String = name.trim().chars().filter(|c| !c.is_control()).collect();
        if name.is_empty() {
            name = "private".into();
        }
        self.join_key(name, key, save)
    }

    fn join_key(&mut self, name: String, key: [u8; 32], save: bool) -> (Address, String) {
        let ch = channel_address(&key);
        let _ = self.router.subscribe(ch);
        let old = self.channels.insert(ch, (name.clone(), key));
        let new = old.is_none_or(|(n, _)| n != name);
        if save && new {
            // One line per channel: the name for public/hashtag channels,
            // `!<key in hex> <name>` for private ones.
            let lines: Vec<String> = self
                .channels
                .values()
                .filter(|(n, k)| n != "public" || *k != public_channel_key())
                .map(|(n, k)| {
                    if normalize_channel(maarse_core::region::split_channel(n).0).1 == *k {
                        n.clone()
                    } else {
                        let hex: String = k.iter().map(|b| format!("{b:02x}")).collect();
                        format!("!{hex} {n}")
                    }
                })
                .collect();
            let _ = crate::private_file::write(&self.data_dir.join("channels.txt"), lines.join("\n").as_bytes(), true);
        }
        (ch, name)
    }

    fn command(&mut self, id: ClientId, cmd: Command) {
        let Some(cmd) = self.person_command(id, cmd) else { return };
        let Some(cmd) = self.sensor_command(id, cmd) else { return };
        let Some(cmd) = self.group_command(id, cmd) else { return };
        let Some(cmd) = self.ext_command(id, cmd) else { return };
        let Some(cmd) = self.page_command(id, cmd) else { return };
        match cmd {
            // Handled by `group_command` above.
            Command::Group { .. } => {}
            Command::GetInfo => {
                self.send_client(id, &self.info());
                self.send_known_nodes(id);
            }
            Command::AnnounceNow => {
                self.announce();
                self.send_client(id, &Event::Log { text: text(b"Announce sent") });
            }
            Command::JoinChannel { name } => {
                let name = String::from_utf8_lossy(&name).to_string();
                let (ch, name) = self.join_channel(&name, true);
                self.broadcast(&Event::ChannelJoined {
                    channel: ch,
                    name: text(name.as_bytes()),
                });
            }
            Command::JoinPrivateChannel { key, name } => {
                let name = String::from_utf8_lossy(&name).to_string();
                let (ch, name) = self.join_private_channel(&name, key, true);
                self.broadcast(&Event::ChannelJoined {
                    channel: ch,
                    name: text(name.as_bytes()),
                });
            }
            Command::SendDirect { req, dest, text: msg } => {
                if msg.len() > MAX_FS_TEXT - 1 {
                    return self.send_client(id, &err_ev(req, error_code::TOO_LARGE, "The message is too long"));
                }
                if !self.known.contains_key(&dest) && self.dht_can_lookup() {
                    // Unknown recipient: look it up in the backbone DHT and send afterwards.
                    self.dht.waiting.entry(dest).or_default().push((id, req, msg.to_vec()));
                    self.dht.looked_up.remove(&dest);
                    self.dht_maybe_lookup(dest);
                    let t = format!("Looking up {} in the DHT …", short(&dest));
                    return self.send_client(id, &Event::Log { text: text(t.as_bytes()) });
                }
                match self.send_sealed(dest, &content::text(&msg), Pending::Message) {
                    Ok(msg_id) => {
                        self.send_client(id, &Event::Sent { req, msg_id });
                        self.hist_sent(id, crate::history::KIND_DIRECT, dest, msg_id, &msg);
                        self.person_sent(dest, &msg);
                    }
                    Err(e) => self.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, e)),
                }
            }
            Command::SendChannel { req, channel, text: msg } => {
                let Some((chname, key)) = self.channels.get(&channel).cloned() else {
                    return self.send_client(id, &err_ev(req, error_code::NOT_IN_CHANNEL, "Not a member of the channel"));
                };
                let region = maarse_core::region::region_id(maarse_core::region::split_channel(&chname).1);
                let mut nonce = [0u8; 8];
                OsRng.fill_bytes(&mut nonce);
                let mut ct = [0u8; 255];
                // Nothing typed on the bulletin channel is signed: alerts are
                // issued on purpose with SendAlert and a separate issuer key.
                if channel == bulletin::channel() {
                    return self.send_client(id, &err_ev(req, error_code::NOT_IN_CHANNEL, "Alerts are issued with the alert form (an issuer key is needed)"));
                }
                let body: &[u8] = &msg;
                let res = seal::seal_channel(&key, &self.addr, nonce, body, &mut ct)
                    .ok()
                    .and_then(|n| self.router.send_channel_in(channel, region, &ct[..n]).ok());
                match res {
                    Some(actions) => {
                        // The Traffic view lines up a channel message by the client's request number and the packet ID.
                        let pid = actions.iter().find_map(|a| match a {
                            Action::Transmit { id, .. } => Some(format!("{id:016x}")),
                            _ => None,
                        });
                        crate::debug::push("send", serde_json::json!({
                            "what": "channel message",
                            "channel": chname,
                            "dest": crate::debug::hex(&channel.0),
                            "pid": pid,
                            "req": req,
                            "size": msg.len(),
                            "why": "a channel message is a flood: it goes out on every link at once, and repeaters pass it on",
                        }));
                        self.send_client(id, &Event::Sent { req, msg_id: 0 });
                        self.hist_sent(id, crate::history::KIND_CHANNEL, channel, 0, &msg);
                        self.aprs_outbound(&channel, &msg);
                        self.apply_channel(actions.into_iter().collect());
                    }
                    None => self.send_client(id, &err_ev(req, error_code::TOO_LARGE, "The message is too long")),
                }
            }
            Command::GetFileLimit { dest } => {
                let l = self.file_limit(&dest);
                self.send_client(
                    id,
                    &Event::FileLimit {
                        dest,
                        max_bytes: l.max_bytes,
                        via_lora: l.via_lora,
                        mailbox: l.mailbox,
                        est_airtime_s: l.est_airtime_s,
                    },
                );
            }
            Command::FileBegin { req, dest, size, mime, name } => {
                let l = self.file_limit(&dest);
                if size > l.max_bytes {
                    let m = if self.via_satellite(&dest) {
                        "Files cannot be sent over a satellite link: only short priority messages cross it".to_string()
                    } else if l.via_lora && !l.mailbox {
                        format!(
                            "The file is too large: the recipient is only reached over LoRa, where the limit is {} KB",
                            l.max_bytes / 1024
                        )
                    } else {
                        format!("The file is too large (at most {} KB)", l.max_bytes / 1024)
                    };
                    return self.send_client(id, &err_ev(req, error_code::FILE_TOO_LARGE, &m));
                }
                if !self.known.contains_key(&dest) {
                    return self.send_client(
                        id,
                        &err_ev(req, error_code::UNKNOWN_DEST, "The recipient has not been heard yet (no announce)"),
                    );
                }
                self.uploads.insert(
                    (id, req),
                    Upload {
                        dest,
                        size,
                        mime: small(&mime),
                        name: small(&name),
                        data: Vec::with_capacity(size as usize),
                    },
                );
            }
            Command::FileData { req, offset, data } => {
                if let Some(u) = self.uploads.get_mut(&(id, req))
                    && offset as usize == u.data.len()
                    && u.data.len() + data.len() <= u.size as usize
                {
                    u.data.extend_from_slice(&data);
                }
            }
            Command::FileEnd { req } => self.start_file(id, req),
            Command::Remote { req, dest, frame } => {
                let ok = matches!(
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
                );
                if !ok {
                    return self.send_client(id, &err_ev(req, error_code::BAD_FRAME, "Only status, radio, neighbours, role, name, regions, position sharing, site, Bluetooth code and name, firmware, sensors and spectrum recordings can be controlled remotely"));
                }
                // The counter follows the clock, so it also increases after a restart,
                // but always increases (firmware chunks can come several per second).
                let counter = unix_now().max(self.last_control.wrapping_add(1));
                self.last_control = counter;
                let plain = content::control(content::CONTROL, counter, &frame);
                match self.send_sealed(dest, &plain, Pending::Control) {
                    Ok(msg_id) => {
                        self.traffic_remote(dest, msg_id, &frame);
                        self.send_client(id, &Event::Sent { req, msg_id })
                    }
                    Err(e) => self.send_client(id, &err_ev(req, error_code::UNKNOWN_DEST, e)),
                }
            }
            Command::SetAdmins { admins } => {
                self.admins = admins.to_vec();
                let lines: Vec<String> = self.admins.iter().map(|a| a.to_string()).collect();
                datafiles::write(&self.data_dir, "admins.txt", &lines.join("\n"));
                self.log(format!("{} administrator(s) saved", self.admins.len()));
                self.send_client(id, &self.admins_event());
            }
            Command::GetAdmins => self.send_client(id, &self.admins_event()),
            Command::SetRegions { strict, names } => {
                let names = String::from_utf8_lossy(&names).to_string();
                self.set_regions(&names, strict);
                let mut lines = self.region_names.clone();
                if strict {
                    lines.push("!strict".into());
                }
                datafiles::write(&self.data_dir, "regions.txt", &lines.join("\n"));
                self.log(format!("regions: {:?}{}", self.region_names, if strict { " (strict)" } else { "" }));
                self.send_client(id, &self.regions_event());
            }
            Command::GetRegions => self.send_client(id, &self.regions_event()),
            Command::OtaBegin { req, .. } | Command::OtaChunk { req, .. } | Command::OtaEnd { req, .. } | Command::OtaConfirm { req, .. } => {
                self.send_client(id, &ota_unsupported(req))
            }
            Command::OtaStatus => self.send_client(id, &ota_unsupported(0)),
            // The fast update is a matter between radios (see `fwupdate`).
            Command::FastOtaStart { req, .. } | Command::FastOtaSend { req, .. } => self.send_client(id, &ota_unsupported(req)),
            Command::FastOtaBlock { .. } => {}
            Command::SetIdentity { confirm, secret } => self.set_identity(id, confirm, secret),

            Command::SetTime { .. } => {} // maarse-host has its own clock
            Command::SetWifi(_) | Command::GetWifi | Command::SetModemKey { .. } => self.send_client(
                id,
                &err_ev(0, error_code::BAD_FRAME, "maarse-host uses the computer's network; Wi-Fi settings are for ESP32 nodes."),
            ),
            Command::SetBlePin { .. } | Command::GetBlePin | Command::SetBleName { .. } | Command::GetBleName => self.send_client(
                id,
                &err_ev(0, error_code::BAD_FRAME, "maarse-host has no Bluetooth code or name. Set them on the radio node over USB or Bluetooth, or remotely as its administrator."),
            ),
            Command::GetPower => self.send_client(
                id,
                &err_ev(
                    0,
                    error_code::BAD_FRAME,
                    "The power report comes from the radio node itself. Connect to it via USB or Bluetooth.",
                ),
            ),
            Command::GetRadio | Command::SetRadio(_) | Command::SetRadioTrial { .. } | Command::ConfirmRadio => self.send_client(
                id,
                &err_ev(
                    0,
                    error_code::BAD_FRAME,
                    "maarse-host has no radio of its own. Connect to the node via USB to change radio settings.",
                ),
            ),
            Command::SetRole { .. } => self.send_client(
                id,
                &err_ev(
                    0,
                    error_code::BAD_FRAME,
                    "maarse-host is a gateway and always has the repeater role. Connect to the node via USB to choose a role.",
                ),
            ),
            // Only the radio knows: passed on to the USB and Bluetooth radios.
            Command::GetGps | Command::Sweep { .. } | Command::SweepRecStart { .. } | Command::SweepRecStop | Command::SweepRecStatus => crate::fwupdate::to_radios(&cmd.encode()),
            // Tones live on the radio with the buzzer. A request to ring for a notification
            // follows the same rules as the host's own.
            Command::PlayTone { kind, .. } if kind != maarse_core::tones::PLAY_NOTES => crate::fwupdate::ring_radios(kind),
            Command::GetTones | Command::SetTone { .. } | Command::SetToneKinds { .. } | Command::PlayTone { .. } => crate::fwupdate::to_radios(&cmd.encode()),
            Command::GetStats => {
                let host = self.stats();
                let extra = self.radio_stats(&host);
                let ev = Event::Stats { items: host };
                self.send_client(id, &ev);
                // The radio's own counters (GPS, Bluetooth, USB, battery) in frames of their own.
                for chunk in extra.chunks(40) {
                    self.send_client(id, &Event::Stats { items: chunk.iter().copied().collect() });
                }
            }
            Command::GetStatsKeys { keys } => {
                let host = self.stats();
                let extra = self.radio_stats(&host);
                let items: Vec<(u8, i32)> = host.into_iter().chain(extra).filter(|(k, _)| keys.contains(k)).collect();
                self.send_client(id, &Event::Stats { items: items.into_iter().take(59).collect() });
            }
            // Handled in node/ext.rs.
            Command::TraceRoute { .. }
            | Command::DhtCheck { .. }
            | Command::GetNeighbors
            | Command::Scan { .. }
            | Command::SetSharing(_)
            | Command::GetSharing
            | Command::SetName { .. }
            | Command::GetName
            | Command::SetSite(_)
            | Command::GetSite
            | Command::RequestPage { .. }
            | Command::PostBoard { .. }
            | Command::SendCall { .. } => {}
            Command::SendAlert { req, meta, text: body } => match self.send_alert(&meta, &body) {
                Ok(serial) => self.send_client(id, &Event::Sent { req, msg_id: serial as u64 }),
                Err((code, e)) => self.send_client(id, &err_ev(req, code, e)),
            },
            // Handled in node/person.rs before we get here.
            Command::LinkDevice { .. } | Command::GetPerson | Command::PersonSetup { .. } => {}
            Command::CancelFile { file_id } => self.cancel_file(file_id),
            Command::AcceptFile { file_id } => self.accept_file(file_id),
            Command::SetFriends { first, addrs } => self.set_friends(id, first, &addrs),
            // Handled in node/sensors.rs before we get here.
            Command::Sensor { .. } => {}
        }
    }
}

pub(crate) fn parse_addr(s: &str) -> Option<Address> {
    let s = s.trim();
    if s.len() != 32 {
        return None;
    }
    let b: Vec<u8> = (0..32).step_by(2).filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    Address::from_slice(&b)
}

/// Other nodes' capabilities: one "address caps" line each.
const CAPS_FILE: &str = "caps.txt";

impl Node {
    fn save_caps(&self) {
        let lines: Vec<String> = self.caps.iter().map(|(a, c)| format!("{a} {c}")).collect();
        let _ = fs::write(self.data_dir.join(CAPS_FILE), lines.join("\n"));
    }

    fn admins_event(&self) -> Event {
        Event::Admins { admins: self.admins.iter().copied().take(4).collect() }
    }

    /// A control command from another node. The sender is proven by
    /// the encryption; it must be on the list of administrators.
    fn on_control(&mut self, from: Address, counter: u32, frame: &[u8]) {
        let reply = |node: &mut Node, ev: Event| {
            let f = ev.encode();
            let plain = content::control(content::CONTROL_REPLY, counter, &f[2..]);
            let _ = node.send_sealed(from, &plain, Pending::Control);
        };
        if !self.admins.contains(&from) {
            self.log(format!("control command from {} rejected: not an administrator", short(&from)));
            return reply(self, err_ev(0, error_code::BAD_FRAME, "You are not an administrator of this node"));
        }
        let now = unix_now();
        let last = self.control_seen.get(&from).copied().unwrap_or(0);
        // The counter is the sender's clock: it must increase and be at most 10 min old.
        if counter <= last || counter.abs_diff(now) > 600 {
            self.log(format!("control command from {} rejected: old or replayed", short(&from)));
            return;
        }
        self.control_seen.insert(from, counter);
        match Command::decode(frame) {
            Ok(Command::GetStats) => {
                let items = self.stats();
                for chunk in items.chunks(25) {
                    reply(self, Event::Stats { items: chunk.iter().copied().collect() });
                }
            }
            Ok(Command::GetStatsKeys { keys }) => {
                let items: Vec<(u8, i32)> = self.stats().into_iter().filter(|(k, _)| keys.contains(k)).collect();
                reply(self, Event::Stats { items: items.into_iter().take(59).collect() });
            }
            Ok(Command::GetRadio | Command::SetRadio(_) | Command::SetRadioTrial { .. } | Command::ConfirmRadio) => {
                reply(self, err_ev(0, error_code::BAD_FRAME, "maarse-host has no radio of its own"));
            }
            Ok(Command::SetRole { .. }) => {
                reply(self, err_ev(0, error_code::BAD_FRAME, "maarse-host always has the repeater role"));
            }
            Ok(
                Command::SetBleName { .. }
                | Command::GetBleName
                | Command::SetName { .. }
                | Command::GetName
                | Command::SetRegions { .. }
                | Command::GetRegions
                | Command::SetSharing(_)
                | Command::GetSharing
                | Command::SetSite(_)
                | Command::GetSite,
            ) => reply(self, err_ev(0, error_code::BAD_FRAME, "maarse-host is a server: its name, regions, sharing and site are changed on the host itself (its settings page), not from afar")),
            _ => reply(self, err_ev(0, error_code::BAD_FRAME, "The command cannot be controlled remotely")),
        }
    }

    /// The attached LoRa radio's own counters, without the keys this host reports itself.
    fn radio_stats(&self, host: &Stats) -> Vec<(u8, i32)> {
        let (_, _, own) = crate::links::radio_summary();
        own.into_iter()
            .filter(|(k, _)| matches!(*k, 30..=59 | 80..=113 | 116..=117 | 119..=125) && !host.iter().any(|(h, _)| h == k))
            .collect()
    }

    fn stats(&self) -> Stats {
        let r = self.router.stats;
        let c = &self.counters;
        let clamp = |v: u64| v.min(i32::MAX as u64) as i32;
        let mut items: Vec<(u8, i32)> = vec![
            (stat::UPTIME_S, self.start.elapsed().as_secs() as i32),
            (stat::ROLE, if self.auto.is_some() { maarse_core::autorole::ROLE_AUTO as i32 } else { self.router.role.as_u8() as i32 }),
            (stat::KNOWN_NODES, self.known.len() as i32),
            (stat::ROUTES, self.router.routes().len() as i32),
            (stat::CHANNELS, self.channels.len() as i32),
            (stat::LINKS, self.links.len() as i32),
            (stat::CLIENTS, self.clients.len() as i32),
            (stat::RX_PACKETS, r.rx_packets as i32),
            (stat::RX_INVALID, r.rx_invalid as i32),
            (stat::RX_DUPLICATES, r.rx_duplicates as i32),
            (stat::FORWARDED, r.forwarded as i32),
            (stat::ORIGINATED, r.originated as i32),
            (stat::DELIVERED, r.delivered as i32),
            (stat::ACKED, r.acked as i32),
            (stat::ROUTES_LEARNED, r.routes_learned as i32),
            (stat::PATH_REQUESTS, r.path_requests as i32),
            (stat::HOP_RETRIES, r.hop_retries as i32),
            (stat::FLOODS_CANCELLED, r.floods_cancelled as i32),
            (stat::BAD_STAMPS, r.bad_stamps as i32),
            (stat::LINK_PACKETS_IN, clamp(c.packets_in)),
            (stat::LINK_PACKETS_OUT, clamp(c.packets_out)),
            (stat::LINK_BYTES_IN, clamp(c.bytes_in)),
            (stat::LINK_BYTES_OUT, clamp(c.bytes_out)),
            (stat::MAILBOX_RECIPIENTS, self.mailbox.len() as i32),
            (
                stat::MAILBOX_MESSAGES,
                self.mailbox.values().map(|m| m.len()).sum::<usize>() as i32,
            ),
            (stat::OUTBOX_WAITING, self.outbox.len() as i32),
            (stat::DEPOSITS_MADE, c.deposits as i32),
            (stat::MAIL_DELIVERED, c.mail_delivered as i32),
            (stat::FILES_OUT, self.out_files.len() as i32),
            (stat::FILES_IN, self.in_files.len() as i32),
            (stat::ERRORS, c.errors as i32),
            (stat::DHT_CONTACTS, self.dht.table.len() as i32),
            (stat::DHT_RECORDS, self.dht.store.len() as i32),
            (stat::DHT_LOOKUPS, self.dht.lookups as i32),
            (stat::DHT_FOUND, self.dht.found as i32),
            (stat::DHT_PEERS, self.dht.dynamic.len() as i32),
        ];
        if let Some(snr) = c.last_snr {
            items.push((stat::LAST_SNR_DB, snr as i32));
        }
        let (radios, idle, own) = crate::links::radio_summary();
        items.push((stat::RADIOS_CONNECTED, radios as i32));
        if let Some(s) = idle {
            items.push((stat::RADIO_IDLE_S, s.min(i32::MAX as u64) as i32));
        }
        if self.auto.is_some() {
            items.push((stat::ROLE_NOW, self.router.role.as_u8() as i32));
        }
        self.ext_stats(&mut items);
        Node::leave_power_to_radio(&mut items, &own);
        items.into_iter().collect()
    }
}

fn err_ev(req: u16, code: u8, msg: &str) -> Event {
    Event::Error {
        req,
        code,
        text: text(msg.as_bytes()),
    }
}

// ---------- backbone DHT ----------

impl Node {
    /// Answers a DHT request from another host.
    fn dht_serve(&mut self, data: &[u8]) -> Vec<u8> {
        if let Some((from, ep, req)) = dht::decode_req(data) {
            let r = format!("{req:?}");
            crate::debug::push("dht", serde_json::json!({"op": "request served", "from": crate::debug::hex(&from.0), "ep": ep, "req": r.chars().take(100).collect::<String>()}));
            if let Some(t) = self.tele.as_mut() {
                t.dht(&format!("served {}", r.split([' ', '{', '(']).next().unwrap_or("?")));
            }
        }
        let me = self.addr;
        let Some((from, from_ep, req)) = dht::decode_req(data) else {
            return dht::encode_resp(&me, &dht::Resp::Stored(false));
        };
        if crate::guard::node_blocked(&from) {
            return dht::encode_resp(&me, &dht::Resp::Stored(false));
        }
        let rsp_contact = match (&from_ep, &req) {
            (Some(ep), dht::Req::Store(record))
                if record.gw == from && &record.ep == ep && record.verified_gateway() =>
            {
                Some(Contact { id: from, ep: ep.clone() })
            }
            _ => None,
        };
        let resp = match req {
            dht::Req::Ping => dht::Resp::Pong,
            dht::Req::FindNode(t) => dht::Resp::Nodes(self.dht_closest(&t)),
            dht::Req::FindValue(t) => match self.dht.store.get(&t) {
                Some(r) => dht::Resp::Value(r),
                None => dht::Resp::Nodes(self.dht_closest(&t)),
            },
            dht::Req::Store(r) => {
                let ok = self.dht.store.put(r.clone());
                if ok {
                    self.note_moved_elsewhere(&r);
                    if let Some(contact) = rsp_contact {
                        self.dht.table.insert(contact);
                    }
                }
                dht::Resp::Stored(ok)
            }
            dht::Req::MailStore { recipient, sealed } => {
                // Refused (Stored(false)) without a post office or over the quota.
                dht::Resp::Stored(self.store_mail(recipient, sealed, false))
            }
            dht::Req::Caps => dht::Resp::Caps(self.my_caps()),
            dht::Req::GroupStore { public, time, signature, sealed } => {
                dht::Resp::Stored(!self.no_post_office && self.group_serve_store(from, &public, time, &signature, &sealed))
            }
            dht::Req::GroupFetch { public, time, signature, after } => {
                dht::Resp::GroupItems(self.group_serve_fetch(&public, time, &signature, after))
            }
            dht::Req::HistoryStore { public, slot, time, signature, sealed } => {
                dht::Resp::Stored(self.history_serve_store(from, &public, slot, time, &signature, &sealed))
            }
            dht::Req::HistoryFetch { public, slot, time, signature, after } => {
                dht::Resp::GroupItems(self.history_serve_fetch(&public, slot, time, &signature, after))
            }
            dht::Req::HistoryRegister { public, slot, time, signature, sensor } => {
                dht::Resp::Stored(self.history_serve_register(&public, slot, time, &signature, sensor))
            }
            dht::Req::MailFetch { recipient, have } => dht::Resp::Mail(
                self.mailbox
                    .get(&recipient)
                    .map(|m| m.iter().filter(|(id, _)| !have.contains(&((**id >> 32) as u32))).map(|(_, v)| v.sealed.clone()).collect())
                    .unwrap_or_default(),
            ),
            // Legacy peers may still send this unauthenticated operation.
            dht::Req::MailDelivered { .. } => dht::Resp::Stored(false),
        };
        dht::encode_resp(&me, &resp)
    }

    /// The closest contacts, including ourselves if we are public.
    fn dht_closest(&self, t: &Address) -> Vec<Contact> {
        let mut v = self.dht.table.closest(t, dht::K);
        if let Some(ep) = &self.dht.public_ep {
            v.push(Contact {
                id: self.addr,
                ep: ep.clone(),
            });
            v.sort_by_key(|c| dht::distance(&c.id, t));
            v.truncate(dht::K);
        }
        v
    }

    /// Start list for a lookup: closest known + seeds.
    fn dht_start(&self, target: &Address) -> Vec<Contact> {
        let mut v = self.dht.table.closest(target, dht::K);
        if v.len() < dht::K {
            for s in &self.dht.seeds {
                if Some(s) != self.dht.public_ep.as_ref() && !v.iter().any(|c| &c.ep == s) {
                    v.push(Contact {
                        id: Address::default(),
                        ep: s.clone(),
                    });
                }
            }
        }
        v
    }

    /// Runs a lookup in a thread. `publish`: store the record at the closest nodes afterwards.
    fn dht_spawn(&mut self, target: Address, want_value: bool, publish: Option<Record>) {
        let Some(tx) = self.tx.clone() else {
            return;
        };
        let start = self.dht_start(&target);
        if start.is_empty() {
            return;
        }
        let me = self.addr;
        let identity = self.identity.clone();
        let my_ep = self.dht.public_ep.clone();
        let configured = self.dht.allowed_endpoints.clone();
        // Small backbone: store on every known host (see dht.rs "Full replication").
        let everyone = if publish.is_some() && self.dht.table.len() <= dht::FULL_REPLICA_MAX {
            self.dht.table.all()
        } else {
            Vec::new()
        };
        std::thread::spawn(move || {
            let ask = |c: &Contact, r: &dht::Req| dht::rpc(c, &configured, &identity, my_ep.as_deref(), r, true);
            let result = dht::lookup(&me, start, &target, want_value, ask);
            let is_publish = publish.is_some();
            if let Some(rec) = publish {
                let mut done: HashSet<String> = HashSet::new();
                for c in result.closest.iter().chain(everyone.iter()) {
                    if done.insert(c.ep.clone()) {
                        let _ = dht::rpc(c, &configured, &identity, my_ep.as_deref(), &dht::Req::Store(rec.clone()), true);
                    }
                }
            }
            let _ = tx.send(In::DhtDone {
                target,
                publish: is_publish,
                result,
            });
        });
    }

    fn dht_done(&mut self, target: Address, publish: bool, result: dht::Lookup) {
        let asked = if publish { None } else { self.traffic.dht_asked.remove(&target) };
        crate::debug::push("dht", serde_json::json!({
            "op": if publish { "publish done" } else if result.record.is_some() { "lookup found" } else { "lookup found nothing" },
            "target": crate::debug::hex(&target.0),
            "found": result.record.as_ref().map(|r| r.ep.clone()),
            "gateway": result.record.as_ref().map(|r| crate::debug::hex(&r.gw.0)),
            "after_ms": asked.map(|t| t.elapsed().as_millis() as u64),
        }));
        if let Some(t) = self.tele.as_mut() {
            t.dht(if publish { "published" } else if result.record.is_some() { "lookup found" } else { "lookup not found" });
        }
        for id in &result.dead {
            self.dht.table.remove(id);
        }
        for c in result.alive {
            self.dht.table.insert(c);
        }
        if publish {
            return;
        }
        let waiting = self.dht.waiting.remove(&target).unwrap_or_default();
        let name_only = self.name_lookups.remove(&target).is_some();
        if let Some(rec) = result.record {
            self.dht.found += 1;
            self.log(format!(
                "DHT: {} can be reached via {} ({})",
                short(&target),
                short(&rec.gw),
                rec.ep
            ));
            self.note_moved_elsewhere(&rec);
            // A host in the DHT is reached over TCP (through its gateway) -
            // unless we hear it over our own radio: a DHT record can be old
            // (a phone that was online earlier), and trusting it sent our
            // acks to the backbone while the phone was right here on LoRa.
            let trusted_route = rec.verified_gateway() || self.dht.allowed_endpoints.contains(&rec.ep);
            let on_our_radio = self.heard_via.get(&rec.dest).is_some_and(|(l, tcp, _)| !*tcp && self.links.contains_key(l));
            let eligible_host = !on_our_radio && (rec.hops == 0 || self.known.contains_key(&rec.dest));
            // The announce is genuine (checked in lookup): we now know the
            // keys. It did not come in on a link: no rx_link, or on_announce
            // would note the node as heard on whatever link the latest
            // packet used (often the backbone).
            let rx = self.rx_link.take();
            let accepted = self.on_announce(rec.dest, &rec.announce, rec.hops.saturating_add(1));
            self.rx_link = rx;
            if accepted && trusted_route && !name_only {
                if eligible_host {
                    self.dht_hosts.insert(rec.dest);
                }
                self.dht_connect(&rec);
            }
        }
        for (id, req, msg) in waiting {
            match self.send_sealed(target, &content::text(&msg), Pending::Message) {
                Ok(msg_id) => {
                    self.send_client(id, &Event::Sent { req, msg_id });
                    self.hist_sent(id, crate::history::KIND_DIRECT, target, msg_id, &msg);
                }
                Err(_) => self.send_client(
                    id,
                    &err_ev(req, error_code::UNKNOWN_DEST, "The address was not found in the DHT"),
                ),
            }
        }
    }

    fn dht_can_lookup(&self) -> bool {
        self.tx.is_some() && (!self.dht.seeds.is_empty() || self.dht.table.len() > 0)
    }

    /// Connects directly to the gateway from a DHT record.
    fn dht_connect(&mut self, rec: &Record) {
        if rec.gw == self.addr
            || self.dht.public_ep.as_ref() == Some(&rec.ep)
            || self.dht.peers.contains(&rec.ep)
            || self.dht.dynamic.len() >= DHT_MAX_DYNAMIC
        {
            return;
        }
        let Some(tx) = self.tx.clone() else {
            return;
        };
        self.dht.peers.insert(rec.ep.clone());
        self.dht.dynamic.insert(rec.ep.clone());
        self.broadcast_log(format!("Connecting to gateway {} (found in the DHT)", rec.ep));
        crate::links::spawn_discovered_tcp_peer(rec.ep.clone(), self.dht.allowed_endpoints.clone(), tx);
    }

    /// A channel message came from an address whose announce we have never seen, so no name is known: ask the DHT
    /// for it (a record carries the signed announce, and with it the name). Only for the name: no gateway is
    /// connected for it, and at most a few such lookups are open at a time (the sender field is not authenticated,
    /// so anyone with the channel key could name many made-up addresses).
    fn lookup_sender_name(&mut self, from: Address) {
        let now = Instant::now();
        self.name_lookups.retain(|_, t| now.duration_since(*t) < Duration::from_secs(60));
        if self.announce_cache.contains_key(&from) || self.name_lookups.contains_key(&from) || self.name_lookups.len() >= 8 {
            return;
        }
        self.name_lookups.insert(from, now);
        self.dht_maybe_lookup(from);
    }

    /// Looks up an unknown address if we do not already know a route.
    fn dht_maybe_lookup(&mut self, dest: Address) {
        self.dht_maybe_lookup_at(dest, Instant::now());
    }

    fn dht_maybe_lookup_at(&mut self, dest: Address, now: Instant) {
        if dest == self.addr
            || self.router.has_route(&dest)
            || self.dht.heard.get(&dest).is_some_and(|h| h.alive(now))
            || self.channels.contains_key(&dest)
        {
            return;
        }
        if let Some(t) = self.dht.looked_up.get(&dest).filter(|t| t.elapsed() < DHT_LOOKUP_EVERY) {
            // Only for our own searches (a server passes on many).
            if self.rx_link.is_some() {
                return;
            }
            crate::debug::push("dht", serde_json::json!({
                "op": "lookup not repeated",
                "target": crate::debug::hex(&dest.0),
                "why": format!("asked {} s ago; asked again after {} s at the earliest", t.elapsed().as_secs(), DHT_LOOKUP_EVERY.as_secs()),
            }));
            return;
        }
        self.dht.looked_up.insert(dest, Instant::now());
        self.dht.lookups += 1;
        if let Some(rec) = self.dht.store.get(&dest).filter(|r| r.gw != self.addr) {
            crate::debug::push("dht", serde_json::json!({"op": "lookup answered from our own store", "target": crate::debug::hex(&dest.0), "found": rec.ep}));
            // We store another gateway's record ourselves.
            let result = dht::Lookup {
                record: Some(rec),
                ..Default::default()
            };
            return self.dht_done(dest, false, result);
        }
        if !self.dht_can_lookup() {
            crate::debug::push("dht", serde_json::json!({"op": "lookup not possible", "target": crate::debug::hex(&dest.0), "why": "no DHT contacts (no internet link, or the backbone has not answered yet)"}));
            return;
        }
        crate::debug::push("dht", serde_json::json!({"op": "lookup started", "target": crate::debug::hex(&dest.0), "why": "where is this node? asking the backbone's DHT"}));
        self.traffic.dht_asked.insert(dest, Instant::now());
        self.dht_spawn(dest, true, None);
    }

    /// Backbone upkeep: keep `min_peers` backbone links open (to nodes from
    /// the DHT, spread over the ID space), save the known nodes, and print a
    /// status line every 10 minutes.
    fn backbone_upkeep(&mut self) {
        let now = Instant::now();
        let up: Vec<String> = self
            .links
            .values()
            .filter(|(n, _)| crate::extra_links::is_backbone(n))
            .map(|(n, _)| n.clone())
            .collect();
        if self.min_peers > 0 && up.len() < self.min_peers && now >= self.next_peer_try {
            self.next_peer_try = now + Duration::from_secs(60);
            if let Some(tx) = self.tx.clone() {
                // Spread: the closest contact in every other bucket first.
                let mut cands = self.dht.table.spread();
                cands.retain(|c| !self.dht.peers.contains(&c.ep) && self.dht.public_ep.as_ref() != Some(&c.ep));
                for c in cands.into_iter().take(self.min_peers - up.len()) {
                    self.dht.peers.insert(c.ep.clone());
                    self.broadcast_log(format!("Backbone: connecting to {} to keep {} links", c.ep, self.min_peers));
                    crate::links::spawn_discovered_tcp_peer(c.ep, self.dht.allowed_endpoints.clone(), tx.clone());
                }
            }
        }
        // Saved when the table changed (checked every 30 s) and every 10 min.
        // Ask a few DHT nodes what they offer (again after 30 minutes).
        if now >= self.next_caps_poll {
            self.next_caps_poll = now + Duration::from_secs(60);
            if let Some(tx) = self.tx.clone() {
                let due: Vec<Contact> = self
                    .dht
                    .table
                    .all()
                    .into_iter()
                    .filter(|c| self.caps_of.get(&c.id).is_none_or(|(_, t)| t.elapsed() > Duration::from_secs(1800)))
                    .take(6)
                    .collect();
                let my_ep = self.dht.public_ep.clone();
                for c in due {
                    let tx = tx.clone();
                    let my_ep = my_ep.clone();
                    let configured = self.dht.allowed_endpoints.clone();
                    let identity = self.identity.clone();
                    std::thread::spawn(move || {
                        let caps = match dht::rpc(&c, &configured, &identity, my_ep.as_deref(), &dht::Req::Caps, true) {
                            Some((_, dht::Resp::Caps(k))) => Some(k),
                            _ => None,
                        };
                        let _ = tx.send(In::DhtCaps { id: c.id, caps });
                    });
                }
            }
        }
        if now >= self.next_contacts_save {
            self.next_contacts_save = now + Duration::from_secs(30);
            let all = self.dht.table.all();
            if all.len() != self.saved_contacts || now >= self.next_status {
                self.saved_contacts = all.len();
                dht::save_contacts(&self.data_dir.join(DHT_CONTACTS_FILE), &all);
            }
        }
        if self.backbone && now >= self.next_status {
            self.next_status = now + Duration::from_secs(600);
            println!(
                "[status] links {} (backbone {}), DHT nodes {}, records {}, reachable addresses {}, forwarded {}, mail kept {}",
                self.links.len(),
                up.len(),
                self.dht.table.len(),
                self.dht.store.len(),
                self.dht.heard.values().filter(|h| h.alive(now)).count(),
                self.router.stats.forwarded,
                self.mailbox.values().map(|m| m.len()).sum::<usize>(),
            );
        }
    }

    /// The public map: this host and position-sharing nodes, except flagged mobiles.
    /// See `--public-map`.
    fn public_map(&self) -> serde_json::Value {
        let pos = self.ext.sharing.position().map(|p| (p.lat_e7 as f64 / 1e7, p.lon_e7 as f64 / 1e7));
        let site = &self.ext.site;
        let nodes = self.tele.as_ref().map(|t| t.public_nodes()).unwrap_or_default();
        serde_json::json!({
            "version": 1,
            "host": {"addr": crate::debug::hex(&self.addr.0), "name": self.ext.name, "lat": pos.map(|p| p.0), "lon": pos.map(|p| p.1),
                "height_m": site.is_set().then(|| site.height_dm as f32 / 10.0), "gain_dbi": site.is_set().then(|| site.gain_hdb as f32 / 2.0),
                "tx_dbm": site.is_set().then_some(site.tx_dbm), "owner": (!site.owner.is_empty()).then(|| String::from_utf8_lossy(&site.owner).into_owned())},
            "nodes": nodes,
            "links": [],
        })
    }

    fn forget_node(&mut self, addr: &str) {
        let Some(t) = self.tele.as_mut() else { return };
        t.nodes.remove(addr);
        t.save(&self.data_dir.join("telemetry.json"));
        crate::public_history::forget(addr);
        // The dashboard and the public map are written again at once.
        self.next_tele = Instant::now();
        self.telemetry_upkeep();
    }

    /// maarse-server: forwarded counts into the minute series, the
    /// telemetry JSON for the dashboard every 10 s, saved every 5 min.
    fn telemetry_upkeep(&mut self) {
        let fw = self.router.stats.forwarded;
        let me = self.ext.sharing.position().map(|p| (p.lat_e7 as f64 / 1e7, p.lon_e7 as f64 / 1e7));
        let now = Instant::now();
        let Some(t) = self.tele.as_mut() else { return };
        for _ in 0..fw.saturating_sub(self.last_forwarded).min(10_000) {
            t.forwarded();
        }
        self.last_forwarded = fw;
        if now >= self.next_tele {
            self.next_tele = now + Duration::from_secs(10);
            crate::debug::set_telemetry(t.json(me).to_string());
            if crate::web::PUBLIC_MAP.load(std::sync::atomic::Ordering::Relaxed) {
                let map = self.public_map();
                crate::debug::set_public_map(map.to_string());
            }
            if now >= self.next_tele_save {
                self.next_tele_save = now + Duration::from_secs(300);
                if let Some(t) = self.tele.as_ref() {
                    t.save(&self.data_dir.join("telemetry.json"));
                }
            }
            return;
        }
        if now >= self.next_tele_save {
            self.next_tele_save = now + Duration::from_secs(300);
            t.save(&self.data_dir.join("telemetry.json"));
        }
    }

    /// Bootstrap, publications and cleanup.
    fn dht_maintain(&mut self) {
        self.dht_maintain_at(Instant::now());
    }

    fn dht_maintain_at(&mut self, now: Instant) {
        self.dht.store.expire();
        self.dht
            .looked_up
            .retain(|_, t| t.elapsed() < DHT_LOOKUP_EVERY * 4);
        // Bootstrap: look ourselves up so we learn our neighbours in the ID space.
        let want = self.dht.table.len() < dht::K;
        let due = self
            .dht
            .last_bootstrap
            .is_none_or(|t| t.elapsed() > Duration::from_secs(if want { 15 } else { 600 }));
        if due && !self.dht.seeds.is_empty() || due && self.dht.table.len() > 0 {
            self.dht.last_bootstrap = Some(Instant::now());
            self.dht_spawn(self.addr, false, None);
        }
        // Publish the addresses we can reach (only as a public host).
        let Some(ep) = self.dht.public_ep.clone() else {
            return;
        };
        let no_relay = self.no_relay;
        let heard_via = &self.heard_via;
        let me = self.addr;
        let due: Vec<Address> = self
            .dht
            .heard
            .iter()
            // Without relaying, only what we reach over our own radio.
            .filter(|(a, _)| !no_relay || **a == me || heard_via.get(a).is_some_and(|(_, tcp, _)| !*tcp))
            .filter(|(_, h)| h.alive(now) && h.published.is_none_or(|t| now.saturating_duration_since(t) > dht::REPUBLISH))
            .map(|(a, _)| *a)
            .take(16)
            .collect();
        for dest in due {
            let Some(heard) = self.dht.heard.get_mut(&dest) else {
                continue;
            };
            heard.published = Some(now);
            let rec = Record::signed(&self.identity, dest, ep.clone(), heard.hops, heard.announce.clone());
            self.dht.store.put(rec.clone());
            self.dht_spawn(dest, false, Some(rec));
        }
    }
}

#[cfg(test)]
mod damaged_data_tests {
    use super::*;

    fn folder(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("maarse-damaged-{tag}-{}", OsRng.next_u64()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn start(dir: &std::path::Path) -> Node {
        Node::new(&file_interop_tests::cfg(dir.to_path_buf())).unwrap()
    }

    fn has_channel(n: &Node, name: &str) -> bool {
        n.channels.values().any(|c| c.0 == name)
    }

    /// A damaged text file is copied before anything writes over it, and the
    /// lines that can still be read are used.
    #[test]
    fn a_damaged_channel_list_is_kept_and_the_readable_lines_used() {
        for (tag, bytes) in [("zeros", &b"hike\n\0\0\0\0"[..]), ("utf8", &b"hike\n\xff\xfe\n"[..])] {
            let dir = folder(tag);
            fs::write(dir.join("channels.txt"), bytes).unwrap();
            let n = start(&dir);
            assert!(has_channel(&n, "#hike"), "{tag}");
            assert_eq!(fs::read(dir.join("channels.txt.damaged")).unwrap(), bytes, "{tag}");
            assert_eq!(n.channels.len(), 2, "{tag}: nothing made from the damage");
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn damaged_admin_region_and_name_files_are_kept() {
        let dir = folder("texts");
        let admin = Address([7; 16]);
        let files = [("admins.txt", format!("{admin}\n\0\0")), ("regions.txt", "north\n\0".into()), ("name.txt", "\0\0\0".into()), ("sharing.txt", "\0\0".into()), ("site.txt", "\0".into())];
        for (name, content) in &files {
            fs::write(dir.join(name), content).unwrap();
        }
        let n = start(&dir);
        assert_eq!(n.admins, vec![admin]);
        for (name, content) in &files {
            assert_eq!(fs::read(dir.join(format!("{name}.damaged"))).unwrap(), content.as_bytes(), "{name}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn healthy_files_leave_no_copies() {
        let dir = folder("healthy");
        fs::write(dir.join("channels.txt"), "public\nhike\n").unwrap();
        fs::write(dir.join("name.txt"), "Må:rse\n").unwrap();
        fs::write(dir.join("known.bin"), Identity::generate(&mut OsRng).public().to_bytes()).unwrap();
        drop(start(&dir));
        let copies: Vec<String> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|f| f.ends_with(".damaged")).collect();
        assert!(copies.is_empty(), "{copies:?}");
        let _ = fs::remove_dir_all(dir);
    }

    /// A cut off contact would put every contact added later out of step.
    #[test]
    fn a_cut_off_contact_list_is_kept_and_repaired() {
        let dir = folder("known");
        let who = Identity::generate(&mut OsRng).public();
        let mut bytes = who.to_bytes().to_vec();
        bytes.extend_from_slice(&[0; 64]);
        bytes.extend_from_slice(&[9; 10]);
        fs::write(dir.join("known.bin"), &bytes).unwrap();
        let n = start(&dir);
        assert_eq!(n.known.len(), 1);
        assert!(n.known.contains_key(&who.address()));
        assert_eq!(fs::read(dir.join("known.bin")).unwrap(), who.to_bytes().to_vec());
        assert_eq!(fs::read(dir.join("known.bin.damaged")).unwrap(), bytes);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cut_off_mailbox_is_kept() {
        let dir = folder("mailbox");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[3; 16]);
        bytes.extend_from_slice(&unix_now_for_test().to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(b"mail");
        bytes.extend_from_slice(&[5; 20]);
        fs::write(dir.join("mailbox.bin"), &bytes).unwrap();
        let n = start(&dir);
        assert_eq!(n.mailbox.len(), 1);
        assert_eq!(fs::read(dir.join("mailbox.bin.damaged")).unwrap(), bytes);
        let _ = fs::remove_dir_all(dir);
    }

    fn unix_now_for_test() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    }

    /// Certificates are appended like contacts: a cut off one would put every later one out of step.
    #[test]
    fn a_cut_off_certificate_list_is_kept_and_repaired() {
        let dir = folder("certs");
        let master = Identity::generate(&mut OsRng);
        let device = Identity::generate(&mut OsRng).public().address();
        let mut good = device.0.to_vec();
        good.extend_from_slice(&maarse_crypto::person::DeviceCert::issue(&master, &device, 1, 100).to_bytes());
        let mut bytes = good.clone();
        bytes.extend_from_slice(&[9; 10]);
        fs::write(dir.join("device-certs.bin"), &bytes).unwrap();
        let n = start(&dir);
        assert_eq!(n.persons.person_of(&device), Some(master.public().address()));
        assert_eq!(fs::read(dir.join("device-certs.bin")).unwrap(), good);
        assert_eq!(fs::read(dir.join("device-certs.bin.damaged")).unwrap(), bytes);
        let _ = fs::remove_dir_all(dir);
    }

    /// Mail kept over a restart is announced as waiting and tried again, like mail that has just arrived.
    #[test]
    fn mail_kept_over_a_restart_is_announced_and_tried_again() {
        let dir = folder("mailwait");
        let recipient = Address([3; 16]);
        let mut bytes = recipient.0.to_vec();
        bytes.extend_from_slice(&unix_now_for_test().to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(b"mail");
        fs::write(dir.join("mailbox.bin"), &bytes).unwrap();
        let n = start(&dir);
        assert!(n.mail_retry.contains_key(&recipient), "no retry is planned");
        assert!(n.router.mail_waiting.contains(&recipient.path_id()), "hellos do not say that mail waits");
        let _ = fs::remove_dir_all(dir);
    }

    /// A numbered message that has been shown stays shown after a restart, also when the program was stopped
    /// right after showing it.
    #[test]
    fn a_shown_message_is_not_shown_again_after_a_restart() {
        let dir = folder("shown");
        let from = Address([7; 16]);
        let mut n = start(&dir);
        assert!(n.seqs.first_time(from, b"numbered one"));
        drop(n);
        n = start(&dir);
        assert!(!n.seqs.first_time(from, b"numbered one"), "shown again after the restart");
        assert!(n.seqs.first_time(from, b"numbered two"));
        assert!(n.seqs.first_time(Address([8; 16]), b"numbered one"), "another sender");
        drop(n);
        let _ = fs::remove_dir_all(dir);
    }

    /// The memory of shown messages does not grow without end, and a cut off record does not spoil it.
    #[test]
    fn the_list_of_shown_messages_stays_bounded_and_survives_a_cut() {
        let dir = folder("shownmany");
        let from = Address([7; 16]);
        let mut n = start(&dir);
        for i in 0..2000u32 {
            assert!(n.seqs.first_time(from, &i.to_le_bytes()));
        }
        drop(n);
        let path = dir.join("shown.bin");
        let len = fs::metadata(&path).unwrap().len();
        assert!(len <= 2 * 512 * 24, "{len}");
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend_from_slice(&[1; 5]);
        fs::write(&path, bytes).unwrap();
        n = start(&dir);
        assert_eq!(fs::metadata(&path).unwrap().len() % 24, 0, "later records would be read out of step");
        assert!(!n.seqs.first_time(from, &1999u32.to_le_bytes()), "the latest is forgotten");
        assert!(!n.seqs.first_time(from, &1600u32.to_le_bytes()), "one of the latest 512 is forgotten");
        assert!(n.seqs.first_time(from, &1u32.to_le_bytes()), "an old one is kept for ever");
        drop(n);
        n = start(&dir);
        assert!(!n.seqs.first_time(from, &1u32.to_le_bytes()), "added after the repair and lost");
        drop(n);
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
pub(super) mod file_interop_tests {
    //! The firmware's file sender (`maarse_crypto::files`) against the host's receiver.
    use super::*;
    use maarse_crypto::files::{AckResult, Outgoing};

    pub(super) fn cfg(dir: PathBuf) -> Config {
        Config {
            data_dir: dir,
            http: None,
            listen: None,
            peers: Vec::new(),
            serial: None,
            baud: 115_200,
            serial_links: Vec::new(),
            kiss: Vec::new(),
            kiss_tcp: Vec::new(),
            kiss_opts: Default::default(),
            udp_listen: None,
            udp_peers: Vec::new(),
            udp_broadcast: None,
            open_browser: false,
            require_key: false,
            no_lan_announce: false,
            allow_legacy_web_token: false,
            trust_ingress: false,
            public_map: false,
            map_url: None,
            public_traffic: false,
            public_history_hours: 24,
            wardriving_uploads: false,
            wardriving_limit_mb: 500,
            wardriving_proxy: None,
            wardriving_delay_min: 60,
            observe_to: None,
            observe_allow: Vec::new(),
            observe_open: false,
            observe_default: false,
            no_observe: false,
            public_channels: Vec::new(),
            share_open_channels: false,
            max_file: 1024 * 1024,
            filebox_per_recipient: 20 << 20,
            filebox_total: 200 << 20,
            postbox: None,
            public_addr: None,
            dht_seeds: Vec::new(),
            dht_private_endpoints: Vec::new(),
            seed_dns: Vec::new(),
            min_peers: 0,
            backbone: false,
            no_post_office: false,
            no_relay: false,
            mail_quota_mb: 0,
            sensor_history_mb: 0,
            mail_replica_ids: Vec::new(),
            no_pages: false,
            pages_burst_lora: 5,
            pages_burst_net: 60,
            board_keep: 50,
            board_every: 60,
            no_previews: false,
            modem_key: None,
            modem_ips: Vec::new(),
            modem_tcp: Vec::new(),
            block: Vec::new(),
            regions: Vec::new(),
            strict_region: false,
            role: None,
            repeater_role: false,
            trunks: Vec::new(),
            no_bordercast: false,
            send_every_s: None,
            meshcore_gateway: None,
            meshcore_worker: std::net::SocketAddr::from(([127, 0, 0, 1], 5057)),
            mqtt: None,
            aprs: None,
            satellite: None,
            history_days: None,
            tun: false,
            wintun: None,
            tun_lora: false,
            service: false,
            bulletin_keys: Vec::new(),
            alert_roots: Vec::new(),
            issuer_key: None,
            issuer_cert: None,
        }
    }

    #[test]
    fn only_a_node_with_a_role_shares_pages() {
        use crate::HostRole;
        let unique = OsRng.next_u64();
        let node_with = |role: HostRole, no_pages: bool| {
            let dir = std::env::temp_dir().join(format!("maarse-pagerole-{unique}-{role:?}-{no_pages}"));
            let mut c = cfg(dir.clone());
            c.role = Some(role);
            c.no_pages = no_pages;
            std::fs::create_dir_all(dir.join("pages")).unwrap();
            std::fs::write(dir.join("pages").join("index.mu"), "# Hello
").unwrap();
            let node = Node::new(&c).unwrap();
            let on = node.pages_on();
            let markup = node.page_markup("index");
            // The node's own value: the global PAGES_STATE is also written by nodes in tests running at the same time.
            let state = node.pages_state_value();
            let _ = std::fs::remove_dir_all(&dir);
            (on, markup.contains("Hello"), state)
        };
        assert_eq!(node_with(HostRole::Client, false), (false, false, 2), "a client shares nothing and says it needs a role");
        assert_eq!(node_with(HostRole::Repeater, false), (true, true, 1));
        assert_eq!(node_with(HostRole::Anchor, false), (true, true, 1));
        assert_eq!(node_with(HostRole::Anchor, true), (false, false, 3), "--no-pages still switches it off");
    }

    #[test]
    fn host_role_follows_the_setting_and_the_kind_of_host() {
        use crate::HostRole;
        use maarse_core::Role;
        let unique = OsRng.next_u64();
        let role_of = |role: Option<HostRole>, repeater_role: bool| {
            let mut c = cfg(std::env::temp_dir().join(format!("maarse-role-{unique}-{role:?}-{repeater_role}")));
            c.role = role;
            c.repeater_role = repeater_role;
            let node = Node::new(&c).unwrap();
            let _ = std::fs::remove_dir_all(&c.data_dir);
            node.router.role
        };
        // An ordinary host is an anchor, as before; the choice and the older flag decide otherwise.
        assert_eq!(role_of(None, false), Role::Anchor);
        assert_eq!(role_of(Some(HostRole::Client), false), Role::Client);
        assert_eq!(role_of(Some(HostRole::Repeater), false), Role::Repeater);
        assert_eq!(role_of(None, true), Role::Repeater);
        assert_eq!(role_of(Some(HostRole::Anchor), true), Role::Anchor);
        // A phone node is a client until the owner chooses another role.
        crate::set_phone_mode(true);
        assert_eq!(role_of(None, false), Role::Client);
        assert_eq!(role_of(Some(HostRole::Anchor), false), Role::Anchor);
        assert_eq!(role_of(Some(HostRole::Repeater), false), Role::Repeater);
        crate::set_phone_mode(false);
        assert_eq!(HostRole::parse(" Client "), Some(HostRole::Client));
        assert_eq!(HostRole::parse("relay"), Some(HostRole::Relay));
        assert_eq!(HostRole::parse("AUTO"), Some(HostRole::Auto));
        assert_eq!(HostRole::parse("forest"), None);
        assert_eq!(role_of(Some(HostRole::Relay), false), Role::Relay);
        assert_eq!(role_of(Some(HostRole::Auto), false), Role::Client, "auto starts as a client");
    }

    #[test]
    fn an_auto_host_relays_when_no_repeater_is_in_range() {
        use crate::HostRole;
        use maarse_core::Role;
        let unique = OsRng.next_u64();
        let mut c = cfg(std::env::temp_dir().join(format!("maarse-auto-{unique}")));
        c.role = Some(HostRole::Auto);
        let mut node = Node::new(&c).unwrap();
        let _ = std::fs::remove_dir_all(&c.data_dir);
        assert_eq!(node.router.role, Role::Client);
        assert!(node.router.boundary, "auto bridges only across the edge");
        assert!(node.pages_on(), "an auto node is not a client, so it shares pages");
        node.auto_role_step();
        assert_eq!(node.router.role, Role::Client, "not before the first check is due");
        node.start = Instant::now() - Duration::from_secs(130);
        node.auto_role_step();
        assert_eq!(node.router.role, Role::Relay, "two minutes without a repeater");
        assert!(node.router.carry_copies > 0, "a relay carries");
        assert!(node.stats().iter().any(|&(k, v)| k == stat::ROLE && v == maarse_core::autorole::ROLE_AUTO as i32), "the role shown is auto");
        assert!(node.stats().iter().any(|&(k, v)| k == stat::ROLE_NOW && v == Role::Relay.as_u8() as i32), "and it says it relays now");
    }

    #[test]
    fn incoming_files_bound_bookkeeping_and_validate_sizes() {
        let unique = OsRng.next_u64();
        let dir = std::env::temp_dir().join(format!("maarse-file-bounds-{unique}"));
        let mut node = Node::new(&cfg(dir.clone())).unwrap();
        let sender = Address([4; 16]);
        let data = b"short file";
        let (_, mut offer) = Outgoing::new(1, [9; 32], node.addr, data, b"text/plain", b"test.txt", 0).unwrap();
        offer.chunks = 2;
        node.friends.insert(sender);
        node.on_file_offer(sender, offer.clone());
        assert!(node.in_files.is_empty());
        offer.chunks = 1;
        for id in 1..=MAX_INCOMING_FILES_PER_SENDER as u64 + 1 {
            offer.file_id = id;
            node.on_file_offer(sender, offer.clone());
        }
        assert_eq!(node.in_files.len(), MAX_INCOMING_FILES_PER_SENDER);
        let mut sealed = [0; 255];
        let used = seal::seal_chunk(&offer.key, 1, 0, b"short", &mut sealed).unwrap();
        node.on_chunk(&sealed[..used]);
        assert_eq!(node.in_files[&1].got, 0);
        let used = seal::seal_chunk(&offer.key, 1, 0, data, &mut sealed).unwrap();
        node.on_chunk(&sealed[..used]);
        assert!(!node.in_files.contains_key(&1));
        let _ = fs::remove_dir_all(dir);
    }

    /// A file our other device received from a contact is copied to us: it shows in the conversation with
    /// that contact, not with the person we are ourselves, and is not copied on from here.
    #[test]
    fn a_file_copy_from_our_other_device_shows_with_the_contact() {
        let dir = std::env::temp_dir().join(format!("maarse-file-copy-{}", std::process::id()));
        let mut node = Node::new(&cfg(dir.clone())).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        node.clients.insert(1, tx);
        let (sibling, contact) = (Address([5; 16]), Address([6; 16]));
        node.link_with_sibling_for_test(sibling);
        assert!(node.is_sibling(&sibling) && !node.is_sibling(&contact) && !node.is_sibling(&node.addr.clone()));

        let data = b"a small picture".to_vec();
        let (_, offer) = Outgoing::new(41, [9; 32], node.addr, &data, b"image/png", b"p.png", 0).unwrap();
        // Without the note the file would show as from ourselves; a stranger's note is ignored.
        let mut note = contact.0.to_vec();
        note.extend_from_slice(&41u64.to_le_bytes());
        node.on_person(contact, content::person::SIBLING_FILE, &note);
        assert_eq!(node.sibling_file_peer(&sibling, 41), None);
        node.on_person(sibling, content::person::SIBLING_FILE, &note);
        assert_eq!(node.sibling_file_peer(&sibling, 41), Some(contact));
        assert_eq!(node.sibling_file_peer(&contact, 41), None);

        node.on_file_offer(sibling, offer.clone());
        let evs: Vec<Event> = rx.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect();
        assert!(
            evs.iter().any(|e| matches!(e, Event::FileIncoming { from, file_id: 41, .. } if *from == contact)),
            "the copy should show as a file from the contact"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn firmware_sender_to_host_receiver() {
        let dir = std::env::temp_dir().join(format!("maarse-file-{}", std::process::id()));
        let mut node = Node::new(&cfg(dir.clone())).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        node.clients.insert(1, tx);

        let data: Vec<u8> = (0..8000u32).map(|i| (i * 7 % 256) as u8).collect();
        let from = Address([4; 16]);
        let (mut out, offer) =
            Outgoing::new(77, [9; 32], node.addr, &data, b"image/webp", b"map.webp", 0).unwrap();
        // The offer goes the same way as over radio: encoded and parsed.
        let enc = offer.encode();
        let Some(Content::FileOffer(parsed)) = content::parse(&enc) else { panic!() };
        node.friends.insert(from);
        node.on_file_offer(from, parsed);
        out.offer_sent(1, 0);
        assert_eq!(out.on_ack(1, 0), Some(AckResult::OfferAcked));
        out.go(0);
        let mut msg = 1;
        while !out.finished() {
            while let Some(i) = out.next_chunk() {
                msg += 1;
                let mut ct = [0u8; 255];
                let n = out.seal_chunk(i, &data, &mut ct).unwrap();
                out.chunk_sent(i, msg, 0);
                node.on_chunk(&ct[..n]);
                out.on_ack(msg, 0);
            }
        }
        let mut got = Vec::new();
        let mut done = None;
        for f in rx.try_iter() {
            match Event::decode(&f[2..]).unwrap() {
                Event::FileChunk { file_id: 77, offset, data } => {
                    assert_eq!(offset as usize, got.len());
                    got.extend_from_slice(&data);
                }
                Event::FileDone { file_id: 77, ok, .. } => done = Some(ok),
                _ => {}
            }
        }
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(done, Some(true));
        assert_eq!(got, data);
    }
}

/// maarse-host cannot itself be updated over the air (it is updated as an
/// ordinary program), but forwards firmware to remote nodes with `Remote`.
fn ota_unsupported(req: u16) -> Event {
    Event::OtaState {
        req,
        state: maarse_core::companion::ota_state::UNSUPPORTED,
        next: 0,
        size: 0,
        version: 0,
        current: 0,
        text: maarse_core::companion::text("maarse-host is not updated over the air; use Remote for a node".as_bytes()),
    }
}

#[cfg(test)]
mod filebox_node_tests {
    //! File limits by route and the file mailbox (see filebox.rs).
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn node(name: &str) -> (Node, Receiver<Vec<u8>>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("maarse-fb-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut c = file_interop_tests::cfg(dir.clone());
        c.data_dir = dir.clone();
        let mut n = Node::new(&c).unwrap();
        let (tx, rx) = channel();
        n.clients.insert(1, tx);
        (n, rx, dir)
    }

    fn events(rx: &Receiver<Vec<u8>>) -> Vec<Event> {
        rx.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect()
    }

    fn know(a: &mut Node, b: &Node) {
        a.known.insert(b.addr, b.identity.public());
    }

    /// `peer` is heard with `hops` hops over a link named `link`.
    fn heard(n: &mut Node, peer: Address, link: &str, hops: u8) {
        let (tx, _rx) = channel();
        let id = n.links.len() as LinkId + 1;
        n.links.insert(id, (link.to_string(), tx.into()));
        n.heard_via.insert(peer, (id, crate::extra_links::is_backbone(link), hops));
    }

    fn begin(n: &mut Node, req: u16, dest: Address, size: u32) {
        n.command(1, Command::FileBegin { req, dest, size, mime: text(b"image/webp"), name: text(b"b.webp") });
    }

    fn upload(n: &mut Node, req: u16, dest: Address, data: &[u8]) {
        begin(n, req, dest, data.len() as u32);
        for (i, c) in data.chunks(MAX_TEXT).enumerate() {
            n.command(1, Command::FileData { req, offset: (i * MAX_TEXT) as u32, data: text(c) });
        }
        n.command(1, Command::FileEnd { req });
    }

    /// Two files to the same recipient, both queued longer ago than the file time. The recipient takes the
    /// first; `progress` is how the sender hears of it.
    fn old_files_that_are_arriving(tag: &str, progress: impl FnOnce(&mut Node, Address, u64)) {
        let (mut a, rx, dir) = node(tag);
        let (b, _rxb, dir_b) = node(&format!("{tag}-b"));
        know(&mut a, &b);
        upload(&mut a, 1, b.addr, &vec![5u8; 2000]);
        upload(&mut a, 2, b.addr, &vec![6u8; 2000]);
        let ids: Vec<u64> = events(&rx)
            .iter()
            .filter_map(|e| match e {
                Event::FileStarted { file_id, .. } => Some(*file_id),
                _ => None,
            })
            .collect();
        assert_eq!(ids.len(), 2);
        for id in &ids {
            let f = a.out_files.get_mut(id).unwrap();
            f.created -= FILE_TIMEOUT + Duration::from_secs(1);
            f.offer_acked = true;
        }
        progress(&mut a, b.addr, ids[0]);
        a.housekeeping();
        assert!(a.out_files.contains_key(&ids[0]), "a file that is arriving was given up");
        assert!(a.out_files.contains_key(&ids[1]), "a file waiting behind it was given up");
        assert!(!events(&rx).iter().any(|e| matches!(e, Event::FileDone { .. })));
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir_b);
    }

    #[test]
    fn an_acknowledged_chunk_counts_as_progress() {
        old_files_that_are_arriving("progress-ack", |a, _, id| a.chunk_acked(id, 0));
    }

    #[test]
    fn a_request_that_shows_more_has_arrived_counts_as_progress() {
        // The recipient has the first chunk and asks for the second.
        old_files_that_are_arriving("progress-pull", |a, from, id| a.on_file_request(Some(from), id, 1, 1, 1));
    }

    /// A file of which nothing more arrives is still given up, also when the recipient goes on answering.
    #[test]
    fn a_file_that_stands_still_is_given_up() {
        let (mut a, rx, dir) = node("stalled");
        let (b, _rxb, dir_b) = node("stalled-b");
        know(&mut a, &b);
        upload(&mut a, 1, b.addr, &vec![5u8; 2000]);
        let id = events(&rx)
            .iter()
            .find_map(|e| match e {
                Event::FileStarted { file_id, .. } => Some(*file_id),
                _ => None,
            })
            .unwrap();
        a.chunk_acked(id, 0);
        let f = a.out_files.get_mut(&id).unwrap();
        f.offer_acked = true;
        f.progress -= FILE_TIMEOUT + Duration::from_secs(1);
        // The same chunk again, and a request that shows nothing new.
        a.chunk_acked(id, 0);
        a.on_file_request(Some(b.addr), id, 1, 1, u32::MAX);
        a.housekeeping();
        assert!(!a.out_files.contains_key(&id), "a file that stands still is kept for ever");
        assert!(events(&rx).iter().any(|e| matches!(e, Event::FileDone { outgoing: true, .. })));
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir_b);
    }

    #[test]
    fn trunk_is_a_backup_and_carries_only_what_must_cross() {
        let (mut n, _rx, dir) = node("trunk");
        let far = Address([9; 16]);
        heard(&mut n, far, "trunk COM9", 0);
        let trunk = n.heard_via[&far].0;
        n.trunk_peers.entry(trunk).or_default().insert(far);
        let pr = |dest: Address| {
            let mut p: maarse_core::router::Buf = maarse_core::router::Buf::from_slice(&[7; 16]).unwrap();
            assert!(stamp::append(PacketType::PathRequest, &dest, &mut p));
            encode(&Header::new(PacketType::PathRequest, dest), &p).unwrap()
        };
        let elsewhere = Address([5; 16]);
        // No TCP: a request for a node not known here crosses.
        assert!(n.trunk_allows(trunk, &pr(elsewhere)));
        // A node heard over our own radio: only on the second request.
        let local = Address([6; 16]);
        heard(&mut n, local, "serial COM6", 0);
        assert!(!n.trunk_allows(trunk, &pr(local)));
        assert!(n.trunk_allows(trunk, &pr(local)));
        // Someone else's announce never crosses; our own hello does.
        let other_ann = encode(&Header::new(PacketType::Announce, elsewhere), &[0; 8]).unwrap();
        assert!(!n.trunk_allows(trunk, &other_ann));
        let hello = encode(&Header::new(PacketType::Hello, n.addr), &[0, 0, 0xFF, 0xFF]).unwrap();
        assert!(n.trunk_allows(trunk, &hello));
        // TCP reaches the far end: requests stay off the trunk.
        heard(&mut n, far, "tcp out 127.0.0.1:4242", 0);
        assert!(!n.trunk_allows(trunk, &pr(elsewhere)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn deposit_stores_and_refuses_unsigned_remote_deletion() {
        use maarse_core::mail;
        let (mut n, _rx, dir) = node("postoffice");
        let r = Address([3; 16]);
        let mut p: Vec<u8> = Vec::new();
        p.extend_from_slice(&r.0);
        p.push(mail::OP_STORE);
        p.extend_from_slice(b"sealed message");
        n.on_deposit(&p, 0);
        assert_eq!(n.mailbox.get(&r).map(|m| m.len()), Some(1));
        assert!(n.router.mail_waiting.contains(&r.path_id()), "told in our hello");
        let id = (maarse_core::dedup::packet_id(PacketType::Data, &r, b"sealed message") >> 32) as u32;
        let mut d: Vec<u8> = r.0.to_vec();
        d.push(mail::OP_DELIVERED);
        d.extend_from_slice(&id.to_be_bytes());
        n.on_deposit(&d, 0);
        assert_eq!(n.mailbox.get(&r).map(|m| m.len()), Some(1));
        assert!(n.router.mail_waiting.contains(&r.path_id()));
        let request = dht::encode_req(&Address([4; 16]), None, &dht::Req::MailDelivered {
            recipient: r,
            ids: vec![id],
        });
        assert_eq!(dht::decode_resp(&n.dht_serve(&request)), Some((n.addr, dht::Resp::Stored(false))));
        assert_eq!(n.mailbox.get(&r).map(|m| m.len()), Some(1));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn delivery_receipt_from_recipient_marks_deposited_message_delivered() {
        use maarse_core::mail;
        let (mut n, rx, dir) = node("receipt");
        let recipient = Address([8; 16]);
        let sealed = b"sealed for the post office".to_vec();
        let msg_id = 0x1234_5678_9abc_def0u64;
        n.outbox.insert(msg_id, OutMsg { deposited: true, ..OutMsg::new(recipient, None, sealed.clone()) });
        n.awaiting.insert(msg_id, Pending::Message);
        events(&rx);

        // A receipt for something we never sent changes nothing.
        let mut p: Vec<u8> = n.addr.0.to_vec();
        p.push(mail::OP_RECEIPT);
        p.extend_from_slice(&mail::receipt_id(&recipient, b"other").to_le_bytes());
        n.on_deposit(&p, 1);
        assert!(n.outbox.contains_key(&msg_id));
        assert!(events(&rx).is_empty());

        // The receipt for our copy: the app is told "acked" and the message is done.
        let mut p: Vec<u8> = n.addr.0.to_vec();
        p.push(mail::OP_RECEIPT);
        p.extend_from_slice(&mail::receipt_id(&recipient, &sealed).to_le_bytes());
        n.on_deposit(&p, 1);
        assert!(n.outbox.is_empty());
        assert!(!n.awaiting.contains_key(&msg_id));
        assert!(events(&rx).iter().any(|e| matches!(e, Event::Acked { msg_id: m } if *m == msg_id)));

        // A receipt addressed to someone else is not ours to act on.
        n.outbox.insert(msg_id, OutMsg { deposited: true, ..OutMsg::new(recipient, None, sealed.clone()) });
        let mut p: Vec<u8> = Address([1; 16]).0.to_vec();
        p.push(mail::OP_RECEIPT);
        p.extend_from_slice(&mail::receipt_id(&recipient, &sealed).to_le_bytes());
        n.on_deposit(&p, 1);
        assert!(n.outbox.contains_key(&msg_id));
        let _ = fs::remove_dir_all(dir);
    }

    /// For a recipient that proves delivery, a receipt without its proof
    /// (anyone can make one from what is on the air) changes nothing.
    #[test]
    fn a_receipt_without_the_proof_is_ignored() {
        use maarse_core::mail;
        let (mut n, rx, dir) = node("receiptproof");
        let recipient = Address([8; 16]);
        let sealed = b"sealed for the post office".to_vec();
        let proof = [3u8; 8];
        let msg_id = 7u64;
        n.outbox.insert(msg_id, OutMsg { deposited: true, ..OutMsg::new(recipient, Some(proof), sealed.clone()) });
        n.awaiting.insert(msg_id, Pending::Message);
        events(&rx);
        let receipt = |extra: &[u8]| {
            let mut p: Vec<u8> = n.addr.0.to_vec();
            p.push(mail::OP_RECEIPT);
            p.extend_from_slice(&mail::receipt_id(&recipient, &sealed).to_le_bytes());
            p.extend_from_slice(extra);
            p
        };
        let (bare, wrong, right) = (receipt(&[]), receipt(&[4; 8]), receipt(&proof));
        n.on_deposit(&bare, 1);
        n.on_deposit(&wrong, 1);
        assert!(n.outbox.contains_key(&msg_id));
        assert!(events(&rx).is_empty());
        n.on_deposit(&right, 1);
        assert!(n.outbox.is_empty());
        assert!(events(&rx).iter().any(|e| matches!(e, Event::Acked { msg_id: m } if *m == msg_id)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn path_kinds_from_links() {
        let (mut n, _rx, dir) = node("kinds");
        let (tcp, lora, radio_behind_host, none) =
            (Address([1; 16]), Address([2; 16]), Address([3; 16]), Address([4; 16]));
        heard(&mut n, tcp, "tcp out 127.0.0.1:4242", 0);
        heard(&mut n, lora, "serial COM3", 0);
        heard(&mut n, radio_behind_host, "tcp in 10.0.0.2:5000", 1);
        assert_eq!(n.path_kind(&tcp), PathKind::Tcp);
        assert_eq!(n.path_kind(&lora), PathKind::Lora);
        assert_eq!(n.path_kind(&radio_behind_host), PathKind::Lora);
        assert_eq!(n.path_kind(&none), PathKind::Unknown);
        // The link goes down: then we no longer know where the recipient is.
        let id = n.heard_via[&tcp].0;
        n.handle(In::LinkDown { id });
        assert_eq!(n.path_kind(&tcp), PathKind::Unknown);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn old_dht_record_does_not_keep_a_radio_node_off_the_radio() {
        let (mut n, _rx, dir) = node("dht-radio");
        let phone = Address([5; 16]);
        // The phone was online: found in the DHT, heard over the backbone.
        heard(&mut n, phone, "tcp out 127.0.0.1:4242", 1);
        n.dht_hosts.insert(phone);
        assert_eq!(n.path_kind(&phone), PathKind::Tcp);
        // It lost the internet and is now heard on our radio only.
        heard(&mut n, phone, "serial COM3", 0);
        assert_eq!(n.path_kind(&phone), PathKind::Lora);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn own_page_is_answered_at_once() {
        let (mut n, rx, dir) = node("own-page");
        fs::create_dir_all(dir.join("pages")).unwrap();
        fs::write(dir.join("pages").join("demo.mu"), "# Demo\n").unwrap();
        n.command(1, Command::RequestPage { req: 7, dest: n.addr, path: text(b"demo") });
        let ev = events(&rx);
        let me = n.addr;
        assert!(ev.iter().any(|e| matches!(e, Event::FileIncoming { from, name, .. } if *from == me && name.as_slice() == b"demo")), "no page from ourselves");
        assert!(ev.iter().any(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. })), "page not finished");
        assert!(n.out_files.is_empty(), "nothing goes over a link");
        // Our own pages are not "over LoRa" (pictures load at once).
        assert!(!n.file_limit(&me).via_lora, "own node counted as LoRa");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn caps_survive_a_restart() {
        let (mut n, _rx, dir) = node("caps-restart");
        let pc = Address([6; 16]);
        n.caps.insert(pc, maarse_core::appdata::CAP_FILE_PULL);
        n.save_caps();
        drop(n);
        let mut c = file_interop_tests::cfg(dir.clone());
        c.data_dir = dir.clone();
        let n = Node::new(&c).unwrap();
        assert_eq!(n.caps.get(&pc), Some(&maarse_core::appdata::CAP_FILE_PULL), "pull still known after a restart");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn file_limit_and_file_begin_by_path() {
        let (mut a, rx, dir) = node("limit");
        let (b, _rxb, dir_b) = node("limit-b");
        know(&mut a, &b);
        heard(&mut a, b.addr, "serial COM3", 1);
        a.command(1, Command::GetFileLimit { dest: b.addr });
        let ev = events(&rx);
        let Some(Event::FileLimit { max_bytes, via_lora, mailbox, est_airtime_s, .. }) =
            ev.iter().find(|e| matches!(e, Event::FileLimit { .. })).cloned()
        else {
            panic!("{ev:?}")
        };
        assert_eq!((max_bytes, via_lora, mailbox), (8192, true, false));
        assert!(est_airtime_s > 0);
        // Too large for LoRa: rejected with an explanation.
        begin(&mut a, 7, b.addr, 20_000);
        let ev = events(&rx);
        let err = ev.iter().find_map(|e| match e {
            Event::Error { req: 7, code, text } => Some((*code, String::from_utf8_lossy(text).to_string())),
            _ => None,
        });
        let (code, msg) = err.expect("no error");
        assert_eq!(code, error_code::FILE_TOO_LARGE);
        assert!(msg.contains("LoRa") && msg.contains("8 KB"), "{msg}");
        // 8 KB is fine.
        begin(&mut a, 8, b.addr, 8192);
        assert!(!events(&rx).iter().any(|e| matches!(e, Event::Error { .. })));
        // Over TCP: up to 1 MB.
        heard(&mut a, b.addr, "tcp out 127.0.0.1:4242", 0);
        begin(&mut a, 9, b.addr, 1024 * 1024);
        assert!(!events(&rx).iter().any(|e| matches!(e, Event::Error { .. })));
        begin(&mut a, 10, b.addr, 1024 * 1024 + 1);
        assert!(events(&rx).iter().any(|e| matches!(e, Event::Error { req: 10, .. })));
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir_b);
    }

    #[test]
    fn large_file_not_sent_over_lora() {
        let (mut a, rx, dir) = node("gate");
        let (b, _rxb, dir_b) = node("gate-b");
        know(&mut a, &b);
        heard(&mut a, b.addr, "tcp out 127.0.0.1:4242", 0);
        upload(&mut a, 1, b.addr, &vec![5u8; 20_000]);
        let file_id = events(&rx)
            .iter()
            .find_map(|e| match e {
                Event::FileStarted { file_id, .. } => Some(*file_id),
                _ => None,
            })
            .unwrap();
        // The route switches to LoRa before the offer is acknowledged.
        heard(&mut a, b.addr, "serial COM3", 0);
        a.out_files.get_mut(&file_id).unwrap().offer_acked = true;
        a.pump_file(file_id);
        assert!(a.out_files[&file_id].in_flight.is_empty(), "chunks sent over LoRa");
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir_b);
    }

    #[test]
    fn deposit_then_deliver_over_tcp() {
        let (mut a, rx, dir) = node("dep");
        let (mut b, rxb, dir_b) = node("dep-b");
        know(&mut a, &b);
        know(&mut b, &a);
        // B is offline (no knowledge of the route): 1 MB via the mailbox.
        a.command(1, Command::GetFileLimit { dest: b.addr });
        assert!(events(&rx).iter().any(|e| matches!(
            e,
            Event::FileLimit { max_bytes: 1048576, mailbox: true, .. }
        )));
        let data: Vec<u8> = (0..20_000u32).map(|i| (i * 13 % 251) as u8).collect();
        upload(&mut a, 1, b.addr, &data);
        let file_id = events(&rx)
            .iter()
            .find_map(|e| match e {
                Event::FileStarted { file_id, .. } => Some(*file_id),
                _ => None,
            })
            .unwrap();
        assert!(a.deposit_file(file_id));
        assert!(events(&rx).iter().any(|e| matches!(
            e,
            Event::FileDone { ok: true, outgoing: true, text, .. } if &text[..] == "put in mailbox".as_bytes()
        )));
        assert_eq!(a.filebox.waiting_for(&b.addr), vec![file_id]);
        // B comes back, but only over LoRa: the file (20 KB) stays.
        heard(&mut a, b.addr, "serial COM3", 0);
        a.flush_filebox(b.addr);
        assert!(!a.out_files.contains_key(&file_id));
        // B is back over TCP: the offer and chunks are sent from the mailbox.
        heard(&mut a, b.addr, "tcp out 127.0.0.1:4242", 0);
        a.flush_filebox(b.addr);
        assert!(a.out_files[&file_id].from_box);
        let boxed = a.filebox.load(file_id).unwrap();
        // B can open the offer and chunks (encrypted end to end from A).
        b.friends.insert(a.addr);
        b.open_direct(boxed.offer.clone(), 1, true);
        for c in &boxed.chunks {
            b.on_chunk(c);
        }
        let mut got = Vec::new();
        let mut ok = None;
        for e in events(&rxb) {
            match e {
                Event::FileChunk { file_id: f, data, .. } if f == file_id => got.extend_from_slice(&data),
                Event::FileDone { file_id: f, ok: o, .. } if f == file_id => ok = Some(o),
                _ => {}
            }
        }
        assert_eq!(ok, Some(true));
        assert_eq!(got, data);
        // The acknowledgements reach A: the file is deleted from the mailbox.
        let offer_ids: Vec<u64> = a
            .awaiting
            .iter()
            .filter(|(_, p)| matches!(p, Pending::FileOffer(f) if *f == file_id))
            .map(|(id, _)| *id)
            .collect();
        for id in offer_ids {
            a.on_acked(id);
        }
        // (Without a route in the test the chunks are not sent; the acknowledgements are given directly.)
        for idx in 0..boxed.chunks.len() as u16 {
            a.chunk_acked(file_id, idx);
        }
        assert!(!a.out_files.contains_key(&file_id));
        assert!(a.filebox.waiting_for(&b.addr).is_empty());
        assert!(events(&rx).iter().any(|e| matches!(
            e,
            Event::FileDone { ok: true, text, .. } if &text[..] == b"delivered from mailbox"
        )));
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir_b);
    }
}

#[cfg(test)]
mod channel_area_tests {
    //! A channel's area (region): changed by joining again, shown on received messages.
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn node(name: &str) -> (Node, Receiver<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("maarse-area-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut n = Node::new(&file_interop_tests::cfg(dir)).unwrap();
        let (tx, rx) = channel();
        n.clients.insert(1, tx);
        (n, rx)
    }

    fn joined(rx: &Receiver<Vec<u8>>) -> Vec<(Address, String)> {
        rx.try_iter()
            .filter_map(|f| Event::decode(&f[2..]).ok())
            .filter_map(|e| match e {
                Event::ChannelJoined { channel, name } => Some((channel, String::from_utf8_lossy(&name).into_owned())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn joining_again_changes_the_area_and_saves_it() {
        let (mut n, rx) = node("rejoin");
        let join = |n: &mut Node, name: &str| n.command(1, Command::JoinChannel { name: text(name.as_bytes()) });
        join(&mut n, "#test@nordjylland");
        join(&mut n, "#test@midtjylland");
        join(&mut n, "#test");
        let got = joined(&rx);
        assert_eq!(got.len(), 3);
        assert!(got.iter().all(|(a, _)| *a == got[0].0), "the area must not change the channel address");
        assert_eq!(got[0].1, "#test@nordjylland");
        assert_eq!(got[1].1, "#test@midtjylland");
        assert_eq!(got[2].1, "#test");
        // One entry, now without area, and the file has the same single line.
        assert_eq!(n.channels.values().filter(|(name, _)| name.starts_with("#test")).count(), 1);
        let saved = fs::read_to_string(n.data_dir.join("channels.txt")).unwrap();
        assert_eq!(saved.lines().filter(|l| l.starts_with("#test")).collect::<Vec<_>>(), ["#test"]);
        join(&mut n, "#test@sjaelland");
        let saved = fs::read_to_string(n.data_dir.join("channels.txt")).unwrap();
        assert!(saved.lines().any(|l| l == "#test@sjaelland"), "{saved}");
    }

    #[test]
    fn a_received_message_shows_and_keeps_its_area() {
        // A received message makes the radios beep through the global device list, which the
        // firmware update tests fill with fake radios: run one at a time with them.
        let _one = crate::fwupdate::tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let (mut n, rx) = node("recv");
        n.hist = hist::Hist::open(&n.data_dir, Some(30));
        n.command(1, Command::JoinChannel { name: text(b"#test") });
        let (_, key) = normalize_channel("#test");
        let ch = channel_address(&key);
        let from = Address([9; 16]);
        // No name lookup: it would send a command to every radio (shared state between tests).
        n.name_lookups.insert(from, Instant::now());
        let mut out = [0u8; 255];
        let len = seal::seal_channel(&key, &from, [1; 8], b"hello", &mut out).unwrap();
        n.on_deliver_in(PacketType::Channel, ch, &out[..len], 1, 0x1234);
        let ev: Vec<Event> = rx.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect();
        assert!(
            ev.iter().any(|e| matches!(e, Event::ChannelReceived { region: 0x1234, hops: 1, .. })),
            "{ev:?}"
        );
        let h = n.hist.store.as_ref().expect("history is on");
        let (items, _) = h.page(Some(ch), 0, 10);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].region, 0x1234);
    }
}

#[cfg(test)]
mod bulletin_tests {
    //! Signed bulletins on the #bulletin channel (see maarse_crypto::bulletin).
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn node(name: &str, trusted: Vec<PublicIdentity>) -> (Node, Receiver<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("maarse-bul-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut c = file_interop_tests::cfg(dir);
        c.bulletin_keys = trusted;
        let mut n = Node::new(&c).unwrap();
        let (tx, rx) = channel();
        n.clients.insert(1, tx);
        (n, rx)
    }

    /// A channel payload on #bulletin from `from`, signed by `signer` (v1).
    fn sealed(from: &Node, signer: &Node, text: &[u8]) -> Vec<u8> {
        let mut plain = [0u8; 255];
        let n = bulletin::sign(&signer.identity, unix_now(), text, &mut plain).unwrap();
        let mut ct = [0u8; 255];
        let m = seal::seal_channel(&bulletin::channel_key(), &from.addr, [1; 8], &plain[..n], &mut ct).unwrap();
        ct[..m].to_vec()
    }

    fn shown(rx: &Receiver<Vec<u8>>) -> Vec<String> {
        rx.try_iter()
            .filter_map(|f| Event::decode(&f[2..]).ok())
            .filter_map(|e| match e {
                Event::Alert { text, trust, .. } if trust == maarse_core::companion::alert_trust::LEGACY => {
                    Some(String::from_utf8_lossy(&text).into_owned())
                }
                Event::ChannelReceived { .. } | Event::Alert { .. } => panic!("unexpected event {e:?}"),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_trusted_bulletins_are_shown() {
        let (auth, _) = node("auth", Vec::new());
        let (mallory, _) = node("mallory", Vec::new());
        let (mut b, rx) = node("b", vec![auth.identity.public()]);
        let ch = bulletin::channel();
        assert!(b.channels.contains_key(&ch), "joined #bulletin");

        // An old v1 bulletin is shown as an alert event (never as chat text),
        // once.
        let p = sealed(&auth, &auth, b"Bridge closed");
        b.on_deliver(PacketType::Channel, ch, &p, 2);
        b.on_deliver(PacketType::Channel, ch, &p, 2);
        assert_eq!(shown(&rx), vec!["Bridge closed".to_string()]);

        // An untrusted sender, and a forgery under the trusted address.
        b.on_deliver(PacketType::Channel, ch, &sealed(&mallory, &mallory, b"Fake"), 2);
        b.on_deliver(PacketType::Channel, ch, &sealed(&auth, &mallory, b"Fake"), 2);
        assert!(shown(&rx).is_empty());
    }

    #[test]
    fn no_bulletin_channel_without_keys() {
        let (n, _) = node("nokeys", Vec::new());
        assert!(!n.channels.contains_key(&bulletin::channel()));
    }
}


#[cfg(test)]
mod caps_tests {
    //! What a host offers the backbone (dht::Caps) and that it keeps to it.
    use super::*;

    fn node(name: &str, f: impl FnOnce(&mut Config)) -> Node {
        let dir = std::env::temp_dir().join(format!("maarse-caps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut c = file_interop_tests::cfg(dir);
        f(&mut c);
        Node::new(&c).unwrap()
    }

    fn ask(n: &mut Node, req: dht::Req) -> dht::Resp {
        let b = dht::encode_req(&Address([9; 16]), None, &req);
        dht::decode_resp(&n.dht_serve(&b)).unwrap().1
    }

    #[test]
    fn no_post_office_refuses_copies_and_says_so() {
        let mut n = node("npo", |c| c.no_post_office = true);
        let dht::Resp::Caps(c) = ask(&mut n, dht::Req::Caps) else { panic!("no caps") };
        assert!(!c.post_office);
        assert_eq!(n.router.mail_class, maarse_core::mail::CLASS_NONE, "hellos say no post office");
        let r = ask(&mut n, dht::Req::MailStore { recipient: Address([3; 16]), sealed: vec![1; 40] });
        assert_eq!(r, dht::Resp::Stored(false));
        assert!(n.mailbox.is_empty());
    }

    #[test]
    fn quota_is_kept_and_told() {
        let mut n = node("quota", |c| c.mail_quota_mb = 1);
        n.mail_quota = 300; // bytes, small for the test
        let msg = |b: u8| vec![b; 100];
        assert_eq!(ask(&mut n, dht::Req::MailStore { recipient: Address([3; 16]), sealed: msg(1) }), dht::Resp::Stored(true));
        assert_eq!(ask(&mut n, dht::Req::MailStore { recipient: Address([4; 16]), sealed: msg(2) }), dht::Resp::Stored(true));
        assert_eq!(ask(&mut n, dht::Req::MailStore { recipient: Address([5; 16]), sealed: msg(3) }), dht::Resp::Stored(false), "over the quota");
        n.handle(In::MailFetched { recipient: Address([5; 16]), items: vec![msg(3)] });
        assert!(!n.mailbox.contains_key(&Address([5; 16])), "fetched mail must honor the quota");
        let dht::Resp::Caps(c) = ask(&mut n, dht::Req::Caps) else { panic!() };
        assert!(c.post_office && c.mail_free_mb == 0, "still a post office, but full");
    }


    #[test]
    fn failed_mailbox_write_is_not_acknowledged() {
        let mut n = node("disk-failure", |_| {});
        let recipient = Address([3; 16]);
        fs::create_dir(n.data_dir.join("mailbox.tmp")).unwrap();
        assert_eq!(ask(&mut n, dht::Req::MailStore { recipient, sealed: vec![1; 40] }), dht::Resp::Stored(false));
        assert!(!n.mailbox.contains_key(&recipient));
        assert!(!n.data_dir.join("mailbox.bin").exists());
    }

    #[test]
    fn replica_allowlist_restricts_the_placement_pool() {
        let approved = Address([7; 16]);
        let mut n = node("restricted-replicas", |cfg| cfg.mail_replica_ids = vec![approved]);
        n.dht.table.insert(Contact { id: approved, ep: "8.8.8.8:4242".into() });
        n.dht.table.insert(Contact { id: Address([1; 16]), ep: "9.9.9.9:4242".into() });
        assert_eq!(n.mail_replicas(&Address([3; 16])).into_iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![approved]);
    }

    #[test]
    fn replicas_skip_hosts_without_a_post_office() {
        let mut n = node("rep", |_| {});
        for i in 1..=5u8 {
            n.dht.table.insert(Contact { id: Address([i; 16]), ep: format!("10.0.{i}.1:4242") });
        }
        let r = Address([0x77; 16]);
        let before: Vec<Address> = n.mail_replicas(&r).iter().map(|c| c.id).collect();
        let banned = before[0];
        n.caps_of.insert(banned, (dht::Caps { post_office: false, ..Default::default() }, Instant::now()));
        let after: Vec<Address> = n.mail_replicas(&r).iter().map(|c| c.id).collect();
        assert!(!after.contains(&banned));
        assert_eq!(after.len(), before.len());
    }
}

#[cfg(test)]
mod next_hop_tests {
    //! Routed packets go only to the next hop's link (and a retry everywhere).
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn node() -> (Node, Receiver<Vec<u8>>, Receiver<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("maarse-nexthop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut n = Node::new(&file_interop_tests::cfg(dir)).unwrap();
        let (ta, ra) = channel();
        let (tb, rb) = channel();
        n.links.insert(1, ("tcp in 10.0.0.1:1".into(), ta.into()));
        n.links.insert(2, ("tcp in 10.0.0.2:1".into(), tb.into()));
        (n, ra, rb)
    }

    #[test]
    fn routed_packet_goes_to_one_link_and_a_retry_to_all() {
        let (mut n, ra, rb) = node();
        // Path ID 0x2222 was the previous hop of a packet that came in on link 2.
        let mut h = Header::new(PacketType::Data, Address([5; 16])).with_path(heapless::Vec::from_slice(&[0x2222, 0x3333]).unwrap());
        h.hops = 1;
        n.learn_pid_link(&encode(&h, b"x").unwrap(), 2);
        // Our own packet whose next hop is 0x2222.
        let mut out = Header::new(PacketType::Data, Address([6; 16])).with_path(heapless::Vec::from_slice(&[0x2222]).unwrap());
        out.hops = 0;
        let pkt = encode(&out, b"hello").unwrap();
        n.send_links(&pkt);
        assert_eq!((ra.try_iter().count(), rb.try_iter().count()), (0, 1), "only the next hop's link");
        n.send_links(&pkt);
        assert_eq!((ra.try_iter().count(), rb.try_iter().count()), (1, 1), "a retry goes everywhere");
        // A flood still goes everywhere.
        n.send_links(&encode(&Header::new(PacketType::Announce, Address([7; 16])), b"a").unwrap());
        assert_eq!((ra.try_iter().count(), rb.try_iter().count()), (1, 1));
        // Unknown next hop: everywhere.
        let mut u = Header::new(PacketType::Data, Address([8; 16])).with_path(heapless::Vec::from_slice(&[0x4444]).unwrap());
        u.hops = 0;
        n.send_links(&encode(&u, b"y").unwrap());
        assert_eq!((ra.try_iter().count(), rb.try_iter().count()), (1, 1));
    }
}

#[cfg(test)]
mod traffic_tests {
    //! The Traffic view: each packet's `tx` event says which links it went on and why (node/traffic.rs).
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn node() -> (Node, Receiver<Vec<u8>>, Receiver<Vec<u8>>) {
        let dir = std::env::temp_dir().join(format!("maarse-traffic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut n = Node::new(&file_interop_tests::cfg(dir)).unwrap();
        let (ta, ra) = channel();
        let (tb, rb) = channel();
        n.links.insert(1, ("serial COM9".into(), ta.into()));
        n.links.insert(2, ("tcp out nj01.example:4242".into(), tb.into()));
        (n, ra, rb)
    }

    fn tx_event(pkt: &[u8], nth: usize) -> serde_json::Value {
        let pid = crate::debug::packet_fields(pkt)["pid"].clone();
        crate::debug::all_events()
            .into_iter()
            .filter(|e| e["kind"] == "tx" && e["pid"] == pid)
            .nth(nth)
            .expect("a tx event for the packet")
    }

    #[test]
    fn a_routed_packet_sent_over_tcp_to_its_next_hop_is_not_retransmitted() {
        let (mut n, _ra, _rb) = node();
        let me = u16::from_be_bytes([n.addr.0[0], n.addr.0[1]]);
        // Path ID 0x2b2b was last heard on the radio link (1), 0x2c2c on the TCP link (2).
        for (hop, link) in [(0x2b2b_u16, 1), (0x2c2c, 2)] {
            let mut h = Header::new(PacketType::Data, Address([0x61; 16])).with_path(heapless::Vec::from_slice(&[hop, 0x3333]).unwrap());
            h.hops = 1;
            n.learn_pid_link(&encode(&h, b"learn").unwrap(), link);
        }
        for (hop, retried) in [(0x2b2b_u16, true), (0x2c2c, false)] {
            // Passed on by us as a repeater, so the router waits to overhear the next hop.
            let h = Header::new(PacketType::Data, Address([hop as u8; 16])).with_path(heapless::Vec::from_slice(&[me, hop, 0x3333]).unwrap());
            let sent: Vec<_> = n.router.on_receive(&encode(&h, b"hop test").unwrap(), 0, 0)
                .into_iter()
                .filter_map(|a| match a { Action::Transmit { packet, .. } => Some(packet), _ => None })
                .collect();
            assert_eq!(sent.len(), 1);
            n.send_links(&sent[0]);
            let again = n.router.tick(60_000).into_iter().any(|a| matches!(a, Action::Transmit { packet, .. } if packet == sent[0]));
            assert_eq!(again, retried, "next hop {hop:04x}");
        }
    }

    #[test]
    fn tx_events_say_which_links_and_why() {
        let (mut n, _ra, _rb) = node();
        // Path ID 0x2a2a was last heard on the internet link (2).
        let mut h = Header::new(PacketType::Data, Address([0x51; 16])).with_path(heapless::Vec::from_slice(&[0x2a2a, 0x3333]).unwrap());
        h.hops = 1;
        n.learn_pid_link(&encode(&h, b"x").unwrap(), 2);
        let mut out = Header::new(PacketType::Data, Address([0x52; 16])).with_path(heapless::Vec::from_slice(&[0x2a2a]).unwrap());
        out.hops = 0;
        let pkt = encode(&out, b"traffic test").unwrap();
        n.send_links(&pkt);
        let e = tx_event(&pkt, 0);
        assert_eq!(e["links"], serde_json::json!(["tcp out nj01.example:4242"]));
        assert!(e["why"].as_str().unwrap().starts_with("routed: the next hop 2a2a was last heard on tcp out nj01.example:4242"), "{e}");
        assert_eq!(e["skipped"][0]["link"], "serial COM9");
        assert_eq!(e["skipped"][0]["why"], "not the next hop's link");
        assert_eq!(e["own"], true);
        // The same packet again within 10 s: a resend, on every link.
        n.send_links(&pkt);
        let e = tx_event(&pkt, 1);
        assert_eq!(e["links"].as_array().unwrap().len(), 2);
        assert!(e["why"].as_str().unwrap().starts_with("a resend of a routed packet"), "{e}");
        // A flood: every link.
        let flood = encode(&Header::new(PacketType::Announce, Address([0x53; 16])), b"traffic flood").unwrap();
        n.send_links(&flood);
        let e = tx_event(&flood, 0);
        assert_eq!(e["links"].as_array().unwrap().len(), 2);
        assert_eq!(e["why"], "flood (no route needed): on every link");
        // Kept off the radio: the radio link is left out with its reason.
        let kept = encode(&Header::new(PacketType::Announce, Address([0x54; 16])), b"traffic kept").unwrap();
        n.send_links_why(&kept, Only::Backbone, Some(traffic::WHY_BORDERCAST));
        let e = tx_event(&kept, 0);
        assert_eq!(e["links"], serde_json::json!(["tcp out nj01.example:4242"]));
        assert_eq!(e["skipped"][0]["why"], "kept off the radio");
        assert!(e["why"].as_str().unwrap().starts_with("bordercast"));
    }

    #[test]
    fn reach_says_how_a_contact_is_reached() {
        let (mut n, _ra, _rb) = node();
        let far = Address([0x61; 16]);
        assert!(n.reach_of(&far)["summary"].as_str().unwrap().starts_with("not heard yet"));
        // Heard straight over the internet link: a host on the internet.
        n.heard_via.insert(far, (2, true, 0));
        let s = n.reach_of(&far)["summary"].as_str().unwrap().to_string();
        assert!(s.starts_with("no route yet; last heard on tcp out nj01.example:4242 (internet, direct)"), "{s}");
        assert_eq!(n.reach_of(&far)["path_kind"], "internet");
        // One hop behind a host on the internet: a radio node behind that host.
        n.heard_via.insert(far, (2, true, 1));
        assert!(n.reach_of(&far)["summary"].as_str().unwrap().contains("(internet, 1 hop(s))"));
        assert_eq!(n.reach_of(&far)["path_kind"], "radio");
    }
}

/// `t` as unix ms (0 before 1970).
fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod radio_file_e2e_tests {
    //! Two hosts on one radio-like link (as the phone node's Bluetooth modem):
    //! a file under the LoRa limit must arrive, chunk by chunk.
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    struct Side {
        n: Node,
        out: Receiver<Vec<u8>>,
        ev: Receiver<Vec<u8>>,
        _dir: PathBuf,
    }

    fn side(name: &str) -> Side {
        let dir = std::env::temp_dir().join(format!("maarse-e2e-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut c = file_interop_tests::cfg(dir.clone());
        c.data_dir = dir.clone();
        let mut n = Node::new(&c).unwrap();
        let (etx, ev) = channel();
        n.clients.insert(1, etx);
        let (ltx, out) = channel();
        n.handle(In::LinkUp { id: 1, name: "modem 127.0.0.1:47081".into(), tx: ltx.into() });
        n.radio_answered(1);
        // Resends and file timeouts run in housekeeping (Node::run schedules it).
        n.schedule(HOUSEKEEPING_EVERY, Timer::Housekeeping);
        Side { n, out, ev, _dir: dir }
    }

    /// Moves packets both ways and fires timers for `secs` of real time;
    /// `lose` drops every n-th packet (0 = none). Stops early when `done`.
    fn run(a: &mut Side, b: &mut Side, secs: u64, lose: usize, done: &mut dyn FnMut(&[Event], &[Event]) -> bool) -> (Vec<Event>, Vec<Event>) {
        let (mut ea, mut eb) = (Vec::new(), Vec::new());
        let end = Instant::now() + Duration::from_secs(secs);
        let mut count = 0usize;
        while Instant::now() < end {
            for (from, to) in [(0, 1), (1, 0)] {
                let pkts: Vec<Vec<u8>> = if from == 0 { a.out.try_iter().collect() } else { b.out.try_iter().collect() };
                for p in pkts {
                    count += 1;
                    if lose > 0 && count % lose == 0 {
                        continue;
                    }
                    let dst = if to == 0 { &mut a.n } else { &mut b.n };
                    dst.handle(In::Packet { data: p, snr: 8, link: 1, open_channel: None });
                }
            }
            a.n.fire_timers();
            b.n.fire_timers();
            ea.extend(a.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()));
            eb.extend(b.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()));
            if done(&ea, &eb) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (ea, eb)
    }

    /// A post office's bundle with a message that cannot be opened yet (its
    /// sender is unknown): the office must keep it until it can.
    #[test]
    fn a_bundle_is_not_signed_for_while_a_message_waits_for_its_sender() {
        let (mut a, mut b) = (side("bundle-a"), side("bundle-b"));
        run(&mut a, &mut b, 3, 0, &mut |_, _| false);
        let stranger = Identity::generate(&mut rand_core::OsRng);
        let mut sealed = [0u8; 255];
        let to = b.n.identity.public();
        let len = maarse_crypto::seal::seal_direct(&stranger, &to, &mut rand_core::OsRng, b"\x00mail", &mut sealed).unwrap();
        let dest = b.n.addr;
        assert!(a.n.store_mail(dest, sealed[..len].to_vec(), false));
        a.n.flush_mailbox(dest);
        run(&mut a, &mut b, 3, 0, &mut |_, _| false);
        let waiting = |n: &Node| n.mailbox.get(&dest).map_or(0, |m| m.len());
        assert_eq!(waiting(&a.n), 1, "the post office deleted a message nobody has read");
        assert_eq!(b.n.pending_rx.len(), 1);
        assert!(b.n.key_asked.contains_key(&stranger.address()), "the sender key was not asked for");

        // The sender becomes known, and the post office delivers again.
        b.n.known.insert(stranger.address(), stranger.public());
        a.n.mail_asked_for(dest);
        a.n.flush_mailbox(dest);
        let (_, eb) = run(&mut a, &mut b, 5, 0, &mut |_, _| false);
        assert!(eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })), "{eb:?}");
        assert_eq!(waiting(&a.n), 0, "read, but not signed for");
    }

    /// Two hosts that send files the push way, as with a radio node.
    fn push_pair(tag: &str) -> (Side, Side) {
        let (mut a, mut b) = (side(&format!("{tag}-a")), side(&format!("{tag}-b")));
        run(&mut a, &mut b, 3, 0, &mut |_, _| false);
        a.n.file_pull = false;
        b.n.file_pull = false;
        befriend(&mut a, &mut b);
        (a, b)
    }

    /// Each names the other in its app: files are fetched without a question.
    fn befriend(a: &mut Side, b: &mut Side) {
        let (at_a, at_b) = (a.n.addr, b.n.addr);
        a.n.friends.insert(at_b);
        b.n.friends.insert(at_a);
    }

    #[test]
    fn a_strangers_file_waits_for_a_yes_and_a_no_sends_nothing() {
        let (mut a, mut b) = (side("ask-a"), side("ask-b"));
        run(&mut a, &mut b, 3, 0, &mut |_, _| false);
        let asked = |eb: &[Event]| eb.iter().find_map(|e| match e {
            Event::FileAsk { file_id } => Some(*file_id),
            _ => None,
        });
        for yes in [true, false] {
            let dest = b.n.addr;
            begin_file(&mut a, dest, 600);
            let (_, eb) = run(&mut a, &mut b, 20, 0, &mut |_, eb| asked(eb).is_some());
            let id = asked(&eb).expect("not asked");
            let (_, eb) = run(&mut a, &mut b, 5, 0, &mut |_, _| false);
            assert!(!eb.iter().any(|e| matches!(e, Event::FileProgress { done: 1.., outgoing: false, .. })), "sent before the answer");
            b.n.command(1, if yes { Command::AcceptFile { file_id: id } } else { Command::CancelFile { file_id: id } });
            let (ea, _) = run(&mut a, &mut b, 30, 0, &mut |ea, _| told(ea).is_some());
            assert_eq!(told(&ea), Some(yes), "yes {yes}: {ea:?}");
        }
    }

    fn begin_file(a: &mut Side, dest: Address, size: usize) {
        let data: Vec<u8> = (0..size as u32).map(|i| (i % 251) as u8).collect();
        a.n.command(1, Command::FileBegin { req: 5, dest, size: size as u32, mime: text(b"image/webp"), name: text(b"v.webp") });
        for (i, c) in data.chunks(MAX_TEXT).enumerate() {
            a.n.command(1, Command::FileData { req: 5, offset: (i * MAX_TEXT) as u32, data: text(c) });
        }
        a.n.command(1, Command::FileEnd { req: 5 });
    }

    /// What the sender has been told about its file: Some(true) delivered,
    /// Some(false) failed.
    fn told(events: &[Event]) -> Option<bool> {
        events.iter().find_map(|e| match e {
            Event::FileDone { outgoing: true, ok, .. } => Some(*ok),
            _ => None,
        })
    }

    /// Sends a file whose recipient loses what it has after the first chunk
    /// (as a restart does), until every chunk is acknowledged.
    fn send_to_forgetful(a: &mut Side, b: &mut Side) -> Vec<Event> {
        let dest = b.n.addr;
        begin_file(a, dest, 3000);
        let (mut lost, mut seen) = (false, Vec::new());
        let end = Instant::now() + Duration::from_secs(30);
        while Instant::now() < end {
            for p in a.out.try_iter().collect::<Vec<_>>() {
                b.n.handle(In::Packet { data: p, snr: 8, link: 1, open_channel: None });
                if !lost && b.n.in_files.values().any(|f| f.got > 0) {
                    b.n.in_files.clear();
                    lost = true;
                }
            }
            for p in b.out.try_iter().collect::<Vec<_>>() {
                a.n.handle(In::Packet { data: p, snr: 8, link: 1, open_channel: None });
            }
            a.n.fire_timers();
            b.n.fire_timers();
            seen.extend(a.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()));
            if lost && (told(&seen).is_some() || a.n.out_files.values().all(|f| f.done == f.chunks)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(lost, "nothing arrived");
        seen
    }

    #[test]
    fn a_pushed_file_the_recipient_lost_is_not_reported_delivered() {
        let (mut a, mut b) = push_pair("lost");
        let seen = send_to_forgetful(&mut a, &mut b);
        assert_eq!(told(&seen), None, "told before the recipient said it has the file");
        // No word from the recipient in the time it has.
        for f in a.n.out_files.values_mut() {
            f.confirm_by = Some(Instant::now());
        }
        let (ea, _) = run(&mut a, &mut b, 20, 0, &mut |ea, _| told(ea).is_some());
        assert_eq!(told(&ea), Some(false), "{ea:?}");
    }

    #[test]
    fn a_pushed_file_that_arrives_is_reported_delivered() {
        let (mut a, mut b) = push_pair("whole");
        let dest = b.n.addr;
        begin_file(&mut a, dest, 3000);
        let (ea, eb) = run(&mut a, &mut b, 30, 0, &mut |ea, _| told(ea).is_some());
        assert_eq!(told(&ea), Some(true), "{ea:?}");
        assert!(eb.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, ok: true, .. })));
        assert!(a.n.out_files.is_empty());
    }

    /// A recipient that does not say it has the file (older software): the
    /// acknowledged chunks are all there is to go by, as before.
    #[test]
    fn a_pushed_file_to_an_older_recipient_counts_its_acknowledged_chunks() {
        let (mut a, mut b) = push_pair("older");
        a.n.file_confirmers.clear();
        let seen = send_to_forgetful(&mut a, &mut b);
        assert_eq!(told(&seen), Some(true), "{seen:?}");
    }

    #[test]
    fn a_refused_file_is_reported_failed() {
        let (mut a, mut b) = push_pair("refused");
        b.n.max_file = 100;
        let dest = b.n.addr;
        begin_file(&mut a, dest, 3000);
        let (ea, _) = run(&mut a, &mut b, 20, 0, &mut |ea, _| told(ea).is_some());
        assert_eq!(told(&ea), Some(false), "{ea:?}");
    }

    /// A post office that cannot keep a message does not say it has it.
    #[test]
    fn a_refused_deposit_is_not_acknowledged() {
        let (mut a, mut b) = (side("full-a"), side("full-b"));
        run(&mut a, &mut b, 3, 0, &mut |_, _| false);
        b.n.mail_quota = 1;
        let office = b.n.addr;
        let mut payload: maarse_core::router::Buf = maarse_core::router::Buf::new();
        assert!(maarse_core::mail::build(&mut payload, &Address([9; 16]), maarse_core::mail::OP_STORE, &[7; 40]));
        let now = a.n.now_ms();
        let (msg_id, actions) = a.n.router.send_typed(PacketType::Deposit, office, &payload, token(), now).unwrap();
        a.n.awaiting.insert(msg_id, Pending::Control);
        a.n.apply(actions.into_iter().collect());
        run(&mut a, &mut b, 5, 0, &mut |_, _| false);
        assert!(b.n.mailbox.is_empty());
        assert!(a.n.awaiting.contains_key(&msg_id), "acknowledged although it was not kept");

        // Room again: the next copy is stored and acknowledged.
        b.n.mail_quota = 0;
        let now = a.n.now_ms();
        let (again, actions) = a.n.router.send_typed(PacketType::Deposit, office, &payload, token(), now).unwrap();
        assert_eq!(again, msg_id, "the same packet");
        a.n.apply(actions.into_iter().collect());
        run(&mut a, &mut b, 5, 0, &mut |_, _| false);
        assert_eq!(b.n.mailbox.len(), 1);
        assert!(!a.n.awaiting.contains_key(&msg_id), "stored but not acknowledged");
    }

    /// A file the recipient cannot write is not delivered, whichever way it
    /// was sent.
    #[test]
    fn a_file_that_cannot_be_written_is_reported_failed() {
        for pull in [false, true] {
            let (mut a, mut b) = push_pair(&format!("unwritable{pull}"));
            a.n.file_pull = pull;
            b.n.file_pull = pull;
            // The folder for files cannot be made: a plain file has its name.
            let folder = b._dir.join("files");
            let _ = fs::remove_dir_all(&folder);
            fs::write(&folder, b"x").unwrap();
            let dest = b.n.addr;
            begin_file(&mut a, dest, 600);
            let (mut ea, mut eb) = (Vec::new(), Vec::new());
            for _ in 0..40 {
                let (x, y) = run(&mut a, &mut b, 1, 0, &mut |_, _| false);
                ea.extend(x);
                eb.extend(y);
                if told(&ea).is_some() {
                    break;
                }
            }
            assert_eq!(told(&ea), Some(false), "pull {pull}: {ea:?}");
            assert!(eb.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, ok: false, .. })), "pull {pull}: {eb:?}");
        }
    }

    fn file_arrives(lose: usize) {
        file_arrives_with(lose, true);
    }

    /// `announces`: let the link-up announces through (routes known); else A
    /// only knows B's key (as after a restart with stored contacts) and must
    /// find the route first.
    fn file_arrives_with(lose: usize, announces: bool) {
        let mut a = side(&format!("a{lose}{announces}"));
        let mut b = side(&format!("b{lose}{announces}"));
        if announces {
            run(&mut a, &mut b, 3, 0, &mut |_, _| false);
        } else {
            let _: Vec<_> = a.out.try_iter().collect();
            let _: Vec<_> = b.out.try_iter().collect();
            a.n.known.insert(b.n.addr, b.n.identity.public());
            b.n.known.insert(a.n.addr, a.n.identity.public());
        }
        befriend(&mut a, &mut b);
        assert!(a.n.known.contains_key(&b.n.addr), "A does not know B");
        let data: Vec<u8> = (0..7526u32).map(|i| (i * 31 % 251) as u8).collect();
        let req = 5;
        let dest = b.n.addr;
        a.n.command(1, Command::FileBegin { req, dest, size: data.len() as u32, mime: text(b"image/webp"), name: text(b"t.webp") });
        for (i, c) in data.chunks(MAX_TEXT).enumerate() {
            a.n.command(1, Command::FileData { req, offset: (i * MAX_TEXT) as u32, data: text(c) });
        }
        a.n.command(1, Command::FileEnd { req });
        // One chunk at a time over LoRa; a lost chunk or ack waits
        // CHUNK_TIMEOUT_LORA, so a lossy link needs time.
        let start = Instant::now();
        let (ea, eb) = run(&mut a, &mut b, 150, lose, &mut |ea, _| {
            ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: true, .. }))
        });
        let done_a: Vec<_> = ea.iter().filter(|e| matches!(e, Event::FileDone { .. } | Event::Error { .. })).collect();
        let got_b = eb.iter().any(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. }));
        println!("lose every {lose}: {:.1} s", start.elapsed().as_secs_f64());
        assert!(got_b, "B did not receive the file (lose every {lose}); A: {done_a:?}");
    }

    #[test]
    fn small_file_over_radio_link() {
        file_arrives(0);
    }

    #[test]
    fn small_file_over_lossy_radio_link() {
        file_arrives(10);
    }

    #[test]
    fn small_file_over_radio_link_without_route() {
        file_arrives_with(0, false);
    }

    /// One half-duplex LoRa radio (the modem): sends one packet at a time
    /// with its airtime, holds at most 16 waiting (as the firmware's queue),
    /// and hears nothing while it transmits.
    struct Radio {
        /// (packet, not before): USB/Bluetooth latency, then CAD backoffs.
        queue: std::collections::VecDeque<(Vec<u8>, Instant)>,
        cur: Option<(Vec<u8>, Instant, Instant)>,
        sent: Vec<(Instant, Instant)>,
        dropped: usize,
        rng: u64,
    }

    impl Radio {
        fn new(seed: u64) -> Self {
            Radio { queue: Default::default(), cur: None, sent: Vec::new(), dropped: 0, rng: seed | 1 }
        }
        fn rand_ms(&mut self, max: u64) -> Duration {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            Duration::from_millis(self.rng % max.max(1))
        }
    }

    /// Airtime scale in percent: 25 keeps the tests short; the benchmarks
    /// (`cargo test -- --ignored bench_`) use 100, the real airtime.
    static SCALE_PCT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(25);

    /// Airtime at SF9 / 125 kHz / CR 4/5 / preamble 16 (the radio settings
    /// in use), scaled by SCALE_PCT.
    fn airtime(len: usize) -> Duration {
        let scale = SCALE_PCT.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0;
        let ts = 512.0 / 125_000.0;
        // CR 4/5, explicit header, CRC; no low data rate optimisation at
        // SF9/125 kHz (symbol 4.1 ms < 16 ms): 4 x SF = 36 bits per block.
        let n = 8.0 + (((8 * len) as f64 - 36.0 + 28.0 + 16.0) / 36.0).ceil().max(0.0) * 5.0;
        Duration::from_secs_f64(((16.0 + 4.25) * ts + n * ts) * scale)
    }

    impl Radio {
        fn push(&mut self, p: Vec<u8>) {
            if self.queue.len() >= 16 {
                self.dropped += 1;
            } else {
                // Host -> radio and back over Bluetooth/USB and the host's own
                // handling: 80..200 ms (0.28 s per chunk round was measured on
                // the bench for both ends together).
                let at = Instant::now() + Duration::from_millis(80) + self.rand_ms(120);
                self.queue.push_back((p, at));
            }
        }
        /// A packet that has finished its airtime, if any; starts the next
        /// one when it is due and the channel is free (`busy`: the other
        /// radio is sending, which CAD hears: back off 100..600 ms).
        fn step(&mut self, now: Instant, busy: bool) -> Option<(Vec<u8>, Instant, Instant)> {
            let mut done = None;
            if self.cur.as_ref().is_some_and(|c| c.2 <= now) {
                done = self.cur.take();
            }
            if self.cur.is_none() && self.queue.front().is_some_and(|q| q.1 <= now) {
                if busy {
                    let back = Duration::from_millis(100) + self.rand_ms(500);
                    if let Some(q) = self.queue.front_mut() {
                        q.1 = now + back;
                    }
                } else if let Some((p, _)) = self.queue.pop_front() {
                    let end = now + airtime(p.len());
                    self.sent.push((now, end));
                    self.cur = Some((p, now, end));
                }
            }
            self.sent.retain(|s| now.duration_since(s.1) < Duration::from_secs(30));
            done
        }
        /// Did we transmit at any time during `from..to` (deaf then)?
        fn deaf(&self, from: Instant, to: Instant) -> bool {
            self.sent.iter().any(|s| s.0 < to && from < s.1)
        }
    }

    /// Like `run`, but packets go through two half-duplex radios.
    fn run_radio(a: &mut Side, b: &mut Side, secs: u64, done: &mut dyn FnMut(&[Event], &[Event]) -> bool) -> (Vec<Event>, Vec<Event>, usize, usize) {
        run_radio_lossy(a, b, secs, 0.0, done)
    }

    /// `loss`: chance that a packet is lost on air anyway (collisions with
    /// other traffic, fading), on top of half-duplex deafness.
    fn run_radio_lossy(a: &mut Side, b: &mut Side, secs: u64, loss: f64, done: &mut dyn FnMut(&[Event], &[Event]) -> bool) -> (Vec<Event>, Vec<Event>, usize, usize) {
        let (mut ea, mut eb) = (Vec::new(), Vec::new());
        let (mut ra, mut rb) = (Radio::new(0x1234_5678), Radio::new(0x8765_4321));
        // Friends, as in their apps: files are fetched without a question.
        let (at_a, at_b) = (a.n.addr, b.n.addr);
        a.n.friends.insert(at_b);
        b.n.friends.insert(at_a);
        let mut lost = 0;
        let t0 = Instant::now();
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut unlucky = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % 10_000) as f64 / 10_000.0 < loss
        };
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            for p in a.out.try_iter() {
                ra.push(p);
            }
            for p in b.out.try_iter() {
                rb.push(p);
            }
            let now = Instant::now();
            let show = std::env::var("RADIO_DEBUG").is_ok();
            let kind = |p: &[u8]| Header::decode(p).map(|(h, _)| format!("{:?}", h.ptype)).unwrap_or_default();
            let (a_busy, b_busy) = (rb.cur.is_some(), ra.cur.is_some());
            if let Some((p, s, e)) = ra.step(now, a_busy) {
                if rb.deaf(s, e) || unlucky() {
                    lost += 1;
                    if show { println!("RADIO lost A->B {} ({} B){}", kind(&p), p.len(), if rb.deaf(s, e) { " B was sending" } else { "" }); }
                } else {
                    if std::env::var("RADIO_TRACE").is_ok() { println!("TRACE {:7.2} A->B {:?} {} B air {:.2}", t0.elapsed().as_secs_f64(), Header::decode(&p).map(|(h, _)| h.ptype).ok(), p.len(), e.duration_since(s).as_secs_f64()); }
                    b.n.handle(In::Packet { data: p, snr: 8, link: 1, open_channel: None })
                }
            }
            if let Some((p, s, e)) = rb.step(now, b_busy) {
                if ra.deaf(s, e) || unlucky() {
                    lost += 1;
                    if show { println!("RADIO lost B->A {} ({} B){}", kind(&p), p.len(), if ra.deaf(s, e) { " A was sending" } else { "" }); }
                } else {
                    if std::env::var("RADIO_TRACE").is_ok() { println!("TRACE {:7.2} B->A {:?} {} B air {:.2}", t0.elapsed().as_secs_f64(), Header::decode(&p).map(|(h, _)| h.ptype).ok(), p.len(), e.duration_since(s).as_secs_f64()); }
                    a.n.handle(In::Packet { data: p, snr: 8, link: 1, open_channel: None })
                }
            }
            a.n.fire_timers();
            b.n.fire_timers();
            ea.extend(a.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()));
            eb.extend(b.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()));
            if done(&ea, &eb) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        (ea, eb, lost, ra.dropped + rb.dropped)
    }

    /// A, B on half-duplex radios, announced to each other in turn.
    fn radio_pair(name: &str) -> (Side, Side) {
        let mut a = side(&format!("{name}-a"));
        let mut b = side(&format!("{name}-b"));
        run_radio(&mut a, &mut b, 1, &mut |_, _| false);
        b.n.announce();
        run_radio(&mut a, &mut b, 2, &mut |_, _| false);
        a.n.announce();
        run_radio(&mut a, &mut b, 2, &mut |_, _| false);
        assert!(a.n.known.contains_key(&b.n.addr), "A does not know B");
        (a, b)
    }

    fn upload(n: &mut Node, req: u16, dest: Address, data: &[u8]) {
        n.command(1, Command::FileBegin { req, dest, size: data.len() as u32, mime: text(b"image/webp"), name: text(b"t.webp") });
        for (i, c) in data.chunks(MAX_TEXT).enumerate() {
            n.command(1, Command::FileData { req, offset: (i * MAX_TEXT) as u32, data: text(c) });
        }
        n.command(1, Command::FileEnd { req });
    }

    /// Two pictures to the same recipient at once (e.g. the file mailbox
    /// delivering while a new one is sent): one after the other over LoRa,
    /// both arrive.
    #[test]
    fn two_files_over_half_duplex_radio() {
        let (mut a, mut b) = radio_pair("hd2");
        let dest = b.n.addr;
        let one: Vec<u8> = (0..3000u32).map(|i| (i * 7 % 251) as u8).collect();
        let two: Vec<u8> = (0..3000u32).map(|i| (i * 11 % 251) as u8).collect();
        upload(&mut a.n, 1, dest, &one);
        upload(&mut a.n, 2, dest, &two);
        let start = Instant::now();
        let (ea, eb, lost, dropped) = run_radio(&mut a, &mut b, 90, &mut |_, eb| {
            eb.iter().filter(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. })).count() >= 2
        });
        let got = eb.iter().filter(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. })).count();
        println!("two files: {:.1} s, {lost} lost while deaf, {dropped} dropped", start.elapsed().as_secs_f64());
        let done_a: Vec<_> = ea.iter().filter(|e| matches!(e, Event::FileDone { .. })).collect();
        assert_eq!(got, 2, "B got {got} of 2 files; A: {done_a:?}; {lost} lost while deaf");
    }

    /// A file offered again (from the sender's file mailbox) keeps the
    /// chunks already received, and a half-received file is only dropped
    /// after FILE_TIMEOUT without activity, not FILE_TIMEOUT after the offer.
    #[test]
    fn receiver_keeps_chunks_when_offered_again() {
        let (mut a, mut b) = radio_pair("again");
        let data: Vec<u8> = (0..3000u32).map(|i| (i * 13 % 251) as u8).collect();
        upload(&mut a.n, 1, b.n.addr, &data);
        // Stop halfway (B has a few chunks), as when the link breaks.
        run_radio(&mut a, &mut b, 30, &mut |_, eb| {
            eb.iter().any(|e| matches!(e, Event::FileProgress { outgoing: false, done, .. } if *done >= 3))
        });
        let id = *b.n.in_files.keys().next().expect("B has a half-received file");
        let f = b.n.in_files.get_mut(&id).unwrap();
        assert!(f.got >= 3 && f.got < f.offer.chunks, "not half received: {} of {}", f.got, f.offer.chunks);
        let got_before = f.got;
        let offer = f.offer.clone();
        let from = f.from;
        b.n.on_file_offer(from, offer);
        assert_eq!(b.n.in_files[&id].got, got_before, "chunks were thrown away on the second offer");
        b.n.housekeeping();
        assert!(b.n.in_files.contains_key(&id), "an active half-received file was dropped");
        b.n.in_files.get_mut(&id).unwrap().active = Instant::now() - FILE_TIMEOUT - Duration::from_secs(1);
        b.n.housekeeping();
        assert!(!b.n.in_files.contains_key(&id), "an idle half-received file was kept");
    }

    /// 7.5 KB over one LoRa hop with real airtime, `loss` of the packets
    /// lost on air. Returns seconds until the receiver has the file.
    fn bench_file(name: &str, loss: f64) -> f64 {
        bench_file_mode(name, loss, true)
    }

    /// `pull`: the new way (recipient asks for batches) or the old push way.
    fn bench_file_mode(name: &str, loss: f64, pull: bool) -> f64 {
        SCALE_PCT.store(100, std::sync::atomic::Ordering::Relaxed);
        let (mut a, mut b) = radio_pair(name);
        a.n.file_pull = pull;
        b.n.file_pull = pull;
        let data: Vec<u8> = (0..7526u32).map(|i| (i * 17 % 251) as u8).collect();
        upload(&mut a.n, 1, b.n.addr, &data);
        let start = Instant::now();
        let (_, eb, lost, _) = run_radio_lossy(&mut a, &mut b, 900, loss, &mut |_, eb| {
            eb.iter().any(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. }))
        });
        let secs = start.elapsed().as_secs_f64();
        let ok = eb.iter().any(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. }));
        println!("BENCH {name} ({}): loss {:.0} %: {secs:.0} s (real airtime), {lost} packets lost, received {ok}", if pull { "pull" } else { "push" }, loss * 100.0);
        assert!(ok, "not received");
        secs
    }

    /// Benchmarks with real airtime (minutes each): run with
    /// `cargo test -p maarse-host --lib -- --ignored --nocapture bench_`.
    #[test]
    #[ignore]
    fn bench_file_no_loss() {
        bench_file("bench0", 0.0);
    }

    #[test]
    #[ignore]
    fn bench_file_12pct_loss() {
        bench_file("bench12", 0.12);
    }

    #[test]
    #[ignore]
    fn bench_file_push_no_loss() {
        bench_file_mode("bench0push", 0.0, false);
    }

    #[test]
    #[ignore]
    fn bench_file_push_12pct_loss() {
        bench_file_mode("bench12push", 0.12, false);
    }

    /// Starts a 3 KB file from A to B and runs until B has a few chunks.
    fn half_sent(name: &str) -> (Side, Side, u64) {
        let (mut a, mut b) = radio_pair(name);
        let data: Vec<u8> = (0..3000u32).map(|i| (i * 19 % 251) as u8).collect();
        upload(&mut a.n, 1, b.n.addr, &data);
        run_radio(&mut a, &mut b, 30, &mut |_, eb| {
            eb.iter().any(|e| matches!(e, Event::FileProgress { outgoing: false, done, .. } if *done >= 3))
        });
        let id = *a.n.out_files.keys().next().expect("A is sending");
        assert!(b.n.in_files.contains_key(&id), "B is not receiving");
        (a, b, id)
    }

    fn file_done_text(ev: &[Event], outgoing: bool) -> Option<String> {
        ev.iter().find_map(|e| match e {
            Event::FileDone { outgoing: o, ok: false, text, .. } if *o == outgoing => Some(String::from_utf8_lossy(text).to_string()),
            _ => None,
        })
    }

    /// The sender stops: the recipient is told and drops what it has.
    #[test]
    fn sender_stops_a_file() {
        let (mut a, mut b, id) = half_sent("stop-s");
        a.n.command(1, Command::CancelFile { file_id: id });
        let start = Instant::now();
        let (ea, eb, _, _) = run_radio(&mut a, &mut b, 60, &mut |_, eb| file_done_text(eb, false).is_some());
        println!("sender stop reached the recipient after {:.1} s", start.elapsed().as_secs_f64());
        assert_eq!(file_done_text(&ea, true).as_deref(), Some("cancelled"));
        assert_eq!(file_done_text(&eb, false).as_deref(), Some("cancelled by the sender"));
        assert!(a.n.out_files.is_empty() && b.n.in_files.is_empty());
    }

    /// The recipient stops: the sender is told, stops sending and drops the
    /// file from its file mailbox too.
    #[test]
    fn recipient_stops_a_file() {
        let (mut a, mut b, id) = half_sent("stop-r");
        b.n.command(1, Command::CancelFile { file_id: id });
        let (ea, eb, _, _) = run_radio(&mut a, &mut b, 15, &mut |ea, _| file_done_text(ea, true).is_some());
        assert_eq!(file_done_text(&eb, false).as_deref(), Some("cancelled"));
        assert_eq!(file_done_text(&ea, true).as_deref(), Some("cancelled by the recipient"));
        assert!(a.n.out_files.is_empty() && b.n.in_files.is_empty());
        assert!(a.n.filebox.recipient(id).is_none(), "still in the file mailbox");
    }

    /// An offer that arrives after the file was stopped (resent before the
    /// stop got through) does not start it again, from either end.
    #[test]
    fn late_offer_after_stop_is_refused() {
        for by_recipient in [true, false] {
            let (mut a, mut b, id) = half_sent(if by_recipient { "late-r" } else { "late-s" });
            let offer = b.n.in_files[&id].offer.clone();
            if by_recipient {
                b.n.command(1, Command::CancelFile { file_id: id });
            } else {
                a.n.command(1, Command::CancelFile { file_id: id });
                run_radio(&mut a, &mut b, 60, &mut |_, eb| file_done_text(eb, false).is_some());
            }
            let sender = a.n.addr;
            b.n.on_file_offer(sender, offer);
            assert!(b.n.in_files.is_empty(), "a late offer started the file again (by_recipient {by_recipient})");
        }
    }

    /// Over LoRa a node gets five pages in half a minute; the sixth request
    /// gets one "Slow down" page and the seventh nothing.
    #[test]
    fn page_requests_over_lora_are_limited_with_one_notice() {
        let (mut a, mut b) = radio_pair("pageburst");
        let pages = b.n.data_dir.join("pages");
        fs::create_dir_all(&pages).unwrap();
        for i in 0..7 {
            fs::write(pages.join(format!("p{i}.mu")), format!("# Page {i}
")).unwrap();
        }
        fs::write(pages.join("index.mu"), "# Front
").unwrap();
        for i in 0..7u16 {
            a.n.command(1, Command::RequestPage { req: 20 + i, dest: b.n.addr, path: text(format!("p{i}").as_bytes()) });
        }
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 240, &mut |_, _| false);
        let done = ea.iter().filter(|e| matches!(e, Event::FileDone { outgoing: false, ok: true, .. })).count();
        assert_eq!(done, 6, "five pages and one slow-down notice");
    }

    /// The markup of the last page A received in `ea`.
    fn received_markup(ea: &[Event]) -> String {
        let mut data = Vec::new();
        for e in ea {
            match e {
                Event::FileIncoming { .. } => data.clear(),
                Event::FileChunk { data: d, .. } => data.extend_from_slice(d),
                _ => {}
            }
        }
        String::from_utf8(miniz_oxide::inflate::decompress_to_vec(&data).unwrap_or_default()).unwrap_or_default()
    }

    /// A locked page over LoRa: a stranger gets "locked", a member gets the
    /// page without the lock lines; a member writes on its notice board.
    #[test]
    fn locked_page_and_notice_board() {
        let (mut a, mut b) = radio_pair("pagelock");
        let pages = b.n.data_dir.join("pages");
        fs::create_dir_all(&pages).unwrap();
        fs::write(pages.join("crew.mu"), "@allow 00000000000000000000000000000001\n@title Crew\n# Crew\n@board 5\n").unwrap();
        let get = |a: &mut Side, b: &mut Side, req: u16| {
            a.n.command(1, Command::RequestPage { req, dest: b.n.addr, path: text(b"crew") });
            let (ea, _, _, _) = run_radio(a, b, 120, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, .. })));
            received_markup(&ea)
        };
        let m = get(&mut a, &mut b, 1);
        assert!(m.contains("This page is locked"), "a stranger got: {m}");
        assert!(!m.contains("@allow"), "the list left the host");
        // A is put on the list.
        let me: String = a.n.addr.0.iter().map(|x| format!("{x:02x}")).collect();
        fs::write(pages.join("crew.mu"), format!("@allow {me} 00000000000000000000000000000001\n@title Crew\n# Crew\n@board 5\n")).unwrap();
        let m = get(&mut a, &mut b, 2);
        assert!(m.contains("# Crew") && m.contains("@lockinfo 3"), "a member got: {m}");
        assert!(!m.contains("@allow"), "the list left the host");
        // A writes a note; it is on the page next time.
        a.n.command(1, Command::PostBoard { req: 3, dest: b.n.addr, path: text(b"crew"), text: text(b"Sail at 9?") });
        run_radio(&mut a, &mut b, 60, &mut |_, _| pages.join("crew.board").is_file());
        let m = get(&mut a, &mut b, 4);
        assert!(m.contains("@boardpath crew") && m.contains("\tSail at 9?"), "no note on the page: {m}");
        // A second note within a minute is not kept.
        assert!(b.n.on_board_post(a.n.addr, "crew", b"again").is_err());
    }

    /// A page nobody asked for (an old answer) is refused: the reader never
    /// sees it as a file, and the sender drops it instead of keeping it in
    /// the file mailbox.
    #[test]
    fn page_not_asked_for_is_refused_and_dropped() {
        let (mut a, mut b) = radio_pair("pageunasked");
        let pages = b.n.data_dir.join("pages");
        fs::create_dir_all(&pages).unwrap();
        fs::write(pages.join("index.mu"), "# Front\n").unwrap();
        // Asked for: it arrives.
        a.n.command(1, Command::RequestPage { req: 1, dest: b.n.addr, path: text(b"index") });
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 120, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, .. })));
        assert!(ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, ok: true, .. })), "the asked page came");
        // Sent again without A asking (A no longer waits): refused.
        a.n.pages = Default::default();
        b.n.on_page_request(a.n.addr, &content::Small::from_slice(b"index").unwrap());
        assert!(b.n.out_files.values().any(|f| f.page), "page answer marked");
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 120, &mut |_, _| false);
        assert!(!ea.iter().any(|e| matches!(e, Event::FileIncoming { .. })), "an unasked page reached the client");
        assert!(b.n.out_files.is_empty(), "the sender still holds the page");
        assert_eq!(b.n.filebox.len(), 0, "a page went to the file mailbox");
    }

    /// A lost session shows one notice in the chat, however many messages
    /// arrive that cannot be read.
    #[test]
    fn lost_session_gives_one_notice_not_one_per_message() {
        let (mut a, mut b) = radio_pair("lostsess");
        let notices = |e: &[Event]| e.iter().filter(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.as_slice() == UNREADABLE_NOTICE.as_bytes())).count();
        // A first message sets up the session both ways.
        a.n.command(1, Command::SendDirect { req: 1, dest: b.n.addr, text: text(b"hello") });
        run_radio(&mut a, &mut b, 60, &mut |_, eb| eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        b.n.command(1, Command::SendDirect { req: 2, dest: a.n.addr, text: text(b"hi") });
        run_radio(&mut a, &mut b, 60, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        // B loses its sessions (a reinstall, say); A sends three more.
        b.n.sessions = crate::sessions::Sessions::load(b.n.data_dir.join("gone.bin"));
        for (i, m) in [b"one".as_slice(), b"two", b"three"].into_iter().enumerate() {
            a.n.command(1, Command::SendDirect { req: 10 + i as u16, dest: b.n.addr, text: text(m) });
        }
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 90, &mut |_, _| false);
        assert_eq!(notices(&eb), 1, "one notice for the lost session");
    }

    /// Before a node restarts into new firmware the host starts a new session,
    /// so the first command after the restart is read and answered, and counts
    /// past what the node reserved before it.
    #[test]
    fn a_restarted_node_reads_the_first_command() {
        let (mut a, mut b) = radio_pair("fwrestart");
        a.n.command(1, Command::SendDirect { req: 1, dest: b.n.addr, text: text(b"hello") });
        run_radio(&mut a, &mut b, 60, &mut |_, eb| eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        b.n.command(1, Command::SendDirect { req: 2, dest: a.n.addr, text: text(b"hi") });
        run_radio(&mut a, &mut b, 60, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        b.n.admins = vec![a.n.addr];
        b.n.sessions = crate::sessions::Sessions::load(b.n.data_dir.join("gone.bin"));
        // The route as it was when the node got ready, forgotten since.
        a.n.update_route = a.n.router.routes().get(&b.n.addr).map(|r| (b.n.addr, r.path.clone()));
        assert!(a.n.update_route.is_some());
        a.n.router.forget_route(&b.n.addr);
        a.n.node_restarting(b.n.addr);
        assert!(a.n.router.has_route(&b.n.addr), "the route was not put back");
        assert!(a.n.last_control >= unix_now() + 59, "the counter did not move");
        a.n.command(1, Command::Remote { req: 3, dest: b.n.addr, frame: text(&Command::OtaStatus.encode()[2..]) });
        let (ea, eb, _, _) = run_radio(&mut a, &mut b, 40, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::RemoteReply { .. })));
        assert!(ea.iter().any(|e| matches!(e, Event::RemoteReply { .. })), "no answer to the first command");
        assert!(!eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })), "something could not be read");
    }

    /// A packet anyone can make look like it comes from a contact (it cannot
    /// be opened, but it gets as far as "no matching session").
    fn forged_from(victim: &Node, claimed: &Address) -> Vec<u8> {
        let stranger = maarse_crypto::Identity::generate(&mut OsRng);
        let mut out = [0u8; 255];
        let (n, _) = ratchet::seal(&stranger, &victim.identity.public(), &mut ratchet::FixedStore::<2>::new(), true, &mut OsRng, &[content::TEXT, b'x'], &mut out).unwrap();
        let mut packet = out[..n].to_vec();
        ratchet::forge_sender_for_test(&victim.identity, &mut packet, claimed);
        packet
    }

    fn conversation(name: &str) -> (Side, Side) {
        let (mut a, mut b) = radio_pair(name);
        a.n.command(1, Command::SendDirect { req: 1, dest: b.n.addr, text: text(b"hello") });
        run_radio(&mut a, &mut b, 60, &mut |_, eb| eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        b.n.command(1, Command::SendDirect { req: 2, dest: a.n.addr, text: text(b"hi") });
        run_radio(&mut a, &mut b, 60, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        (a, b)
    }

    fn session_of(n: &mut Node, peer: &Address) -> Option<Vec<u8>> {
        ratchet::SessionStore::get_mut(&mut n.sessions, peer).map(|s| s.to_bytes().to_vec())
    }

    /// Someone who is not authenticated cannot make a node start a new session:
    /// the session is tested first, and it answers.
    #[test]
    fn a_forged_packet_does_not_throw_a_working_session_away() {
        let (mut a, mut b) = conversation("forged-probe");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        let a_addr = a.n.addr;
        let forged = forged_from(&b.n, &a_addr);
        b.n.open_direct(forged, 0, true);
        assert!(b.n.suspects.contains_key(&a_addr), "the session was not tested");
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 30, &mut |_, _| false);
        assert!(!b.n.suspects.contains_key(&a_addr), "the probe was not acknowledged");
        assert!(!eb.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.as_slice() == UNREADABLE_NOTICE.as_bytes())), "a notice was shown");
        // Much later another forged packet: tested again, still no new session.
        let forged = forged_from(&b.n, &a_addr);
        b.n.open_direct(forged, 0, true);
        assert!(b.n.suspects.contains_key(&a_addr), "not tested again");
        // And the conversation goes on, both ways.
        a.n.command(1, Command::SendDirect { req: 3, dest: b.n.addr, text: text(b"still here") });
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 30, &mut |_, eb| eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        assert!(eb.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(b"still here"))), "{eb:?}");
        b.n.command(1, Command::SendDirect { req: 4, dest: a.n.addr, text: text(b"me too") });
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 30, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::DirectReceived { .. })));
        assert!(ea.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(b"me too"))), "{ea:?}");
    }

    /// When the probe is never answered, the next unreadable packet starts a
    /// new session, so a really broken one still heals.
    #[test]
    fn an_unanswered_probe_and_another_unreadable_packet_start_a_new_session() {
        let (a, mut b) = conversation("forged-heal");
        let a_addr = a.n.addr;
        let before = session_of(&mut b.n, &a_addr);
        let Some(long_ago) = Instant::now().checked_sub(PROBE_WAIT) else { return };
        b.n.suspects.insert(a_addr, long_ago);
        let forged = forged_from(&b.n, &a_addr);
        b.n.open_direct(forged, 0, true);
        assert_ne!(session_of(&mut b.n, &a_addr), before, "the session was kept");
        assert!(!b.n.suspects.contains_key(&a_addr));
    }

    /// A session that really no longer fits (B has started another one and the
    /// start was lost) heals: the probe carries the new session across.
    #[test]
    fn a_really_broken_session_heals_through_the_probe() {
        let (mut a, mut b) = conversation("probe-heals");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        // The long form names the sender (hidden), so B can tell whose
        // session no longer fits. Compact messages heal by announcing.
        let b_addr = b.n.addr;
        let caps = a.n.caps[&b_addr] & !maarse_core::appdata::CAP_COMPACT;
        a.n.caps.insert(b_addr, caps);
        let a_public = a.n.identity.public();
        ratchet::reset(&b.n.identity, &a_public, &mut b.n.sessions, &mut OsRng).unwrap();
        a.n.command(1, Command::SendDirect { req: 5, dest: b.n.addr, text: text(b"lost one") });
        run_radio(&mut a, &mut b, 40, &mut |_, _| false);
        assert!(!b.n.suspects.contains_key(&a.n.addr), "the probe was not acknowledged");
        // Both sides now share a session: what one seals, the other opens.
        // (Handed over directly: routing after a lost message is not tested here.)
        seal_and_open(&mut a, &mut b, "after healing");
        seal_and_open(&mut b, &mut a, "and back");
    }

    /// `from` seals `words` with its session and `to` opens the bytes.
    fn seal_and_open(from: &mut Side, to: &mut Side, words: &str) {
        let to_public = to.n.identity.public();
        let mut plain = vec![content::TEXT];
        plain.extend_from_slice(words.as_bytes());
        let mut out = [0u8; 255];
        let (n, _) = ratchet::seal(&from.n.identity, &to_public, &mut from.n.sessions, true, &mut OsRng, &plain, &mut out).unwrap();
        to.ev.try_iter().count();
        to.n.open_direct(out[..n].to_vec(), 0, true);
        let got: Vec<Event> = to.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect();
        assert!(got.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(words.as_bytes()))), "{words}: {got:?}");
    }

    #[test]
    fn the_radios_power_source_is_not_hidden_by_the_hosts() {
        use maarse_core::companion::stat;
        let mut host = vec![(stat::UPTIME_S, 1), (stat::EXT_POWER, 1)];
        // No radio, or one without a battery: the host's word stays.
        Node::leave_power_to_radio(&mut host, &[(stat::UPTIME_S, 5)]);
        assert!(host.contains(&(stat::EXT_POWER, 1)));
        // A radio on battery: its own key must get through.
        Node::leave_power_to_radio(&mut host, &[(stat::BATTERY_MV, 3900), (stat::EXT_POWER, 0)]);
        assert!(!host.iter().any(|(k, _)| *k == stat::EXT_POWER));
    }

    /// `a` leaves `sealed` for `dest` at its own post office, which delivers
    /// it. Returns whether `b` showed it, whether `a` was told it arrived and
    /// whether the post office still holds it.
    fn from_the_post_office(a: &mut Side, b: &mut Side, dest: Address, sealed: Vec<u8>, mail_proof: Option<Proof>) -> (bool, bool, bool) {
        a.ev.try_iter().count();
        b.ev.try_iter().count();
        assert!(Node::fits_deposit(sealed.len()), "does not fit a deposit");
        a.n.outbox.insert(42, OutMsg { deposited: true, ..OutMsg::new(dest, mail_proof, sealed.clone()) });
        assert!(a.n.store_mail_local(dest, sealed, false, false));
        let is_shown = |eb: &[Event]| eb.iter().any(|e| matches!(e, Event::DirectReceived { .. }));
        let is_acked = |ea: &[Event]| ea.iter().any(|e| matches!(e, Event::Acked { msg_id: 42 }));
        // One run (a new one would drop the packets on the air): until the
        // message and its receipt are in, and a while more for the post
        // office's own acknowledgement.
        let mut met = None;
        let (ea, eb, _, _) = run_radio(a, b, 90, &mut |ea, eb| {
            if met.is_none() && is_shown(eb) && is_acked(ea) {
                met = Some(Instant::now());
            }
            met.is_some_and(|t: Instant| t.elapsed() > Duration::from_secs(8))
        });
        (is_shown(&eb), is_acked(&ea), a.n.mailbox.get(&dest).is_some_and(|m| !m.is_empty()))
    }

    /// Mail from a post office arrives and is confirmed to its sender, in both
    /// forms and also when it is too long for a bundle.
    #[test]
    fn mail_from_a_post_office_arrives_and_is_confirmed_at_every_length() {
        use maarse_core::mail::MAX_BUNDLED;
        use maarse_crypto::person::INBOX_OVERHEAD;
        use maarse_crypto::seal::DM_OVERHEAD;
        let deposit = MAX_DIRECT_PAYLOAD - 16;
        for (weekly, sealed_len) in [(false, 104), (false, MAX_BUNDLED), (false, MAX_BUNDLED + 1), (false, deposit), (true, 108), (true, MAX_BUNDLED), (true, MAX_BUNDLED + 1), (true, deposit)] {
            let (mut a, mut b) = conversation(&format!("po-{weekly}-{sealed_len}"));
            run_radio(&mut a, &mut b, 20, &mut |_, _| false);
            let dest = b.n.addr;
            let mut plain = vec![b'x'; sealed_len - if weekly { INBOX_OVERHEAD } else { DM_OVERHEAD }];
            plain[0] = content::TEXT;
            let sealed = if weekly {
                a.n.mail_seal_to_key(&dest, &plain).expect("B has told A its key")
            } else {
                let to = b.n.identity.public();
                let mut out = [0u8; 255];
                let (n, _) = ratchet::seal(&a.n.identity, &to, &mut a.n.sessions, false, &mut OsRng, &plain, &mut out).unwrap();
                out[..n].to_vec()
            };
            assert_eq!(sealed.len(), sealed_len);
            let proof = a.n.proof_from(&dest, &sealed);
            assert!(proof.is_some(), "B proves delivery");
            let got = from_the_post_office(&mut a, &mut b, dest, sealed, proof);
            assert_eq!(got, (true, true, false), "weekly {weekly}, {sealed_len} bytes: (shown, confirmed, still kept)");
        }
    }

    /// A message left at the post office while its recipient is away is shown
    /// once when it comes back, also to a node that does not read numbers.
    #[test]
    fn a_deposited_message_is_not_also_delivered_directly() {
        let (mut a, mut b) = conversation("po-once");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        let dest = b.n.addr;
        let caps = a.n.caps[&dest] & !maarse_core::appdata::CAP_SEQ;
        a.n.caps.insert(dest, caps);
        a.ev.try_iter().count();
        b.ev.try_iter().count();
        a.n.command(1, Command::SendDirect { req: 40, dest, text: text(b"only once") });
        // Lost: B is away.
        a.out.try_iter().count();
        let msg_id = *a.n.outbox.keys().next().expect("not in the outbox");
        // The copy leaves for the post office; its first delivery is lost too.
        a.n.try_deposit(msg_id);
        a.out.try_iter().count();
        // Long enough for every resend of the direct message and of the copy.
        let (ea, eb, _, _) = run_radio(&mut a, &mut b, 90, &mut |_, _| false);
        let shown = eb.iter().filter(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(b"only once"))).count();
        assert_eq!(shown, 1, "{eb:?}");
        assert!(ea.iter().any(|e| matches!(e, Event::Acked { msg_id: m } if *m == msg_id)), "not confirmed");
    }

    /// The same numbered message in two sealed forms is shown once; the same
    /// number with other words is another message.
    #[test]
    fn a_numbered_message_is_shown_once() {
        let (a, mut b) = conversation("seq-once");
        let from = a.n.addr;
        b.ev.try_iter().count();
        let numbered = |n: u32, words: &str| {
            let mut v = vec![content::SEQ];
            v.extend_from_slice(&n.to_le_bytes());
            v.push(content::TEXT);
            v.extend_from_slice(words.as_bytes());
            v
        };
        for plain in [numbered(900, "twice"), numbered(900, "twice"), numbered(900, "another")] {
            b.n.on_content(from, &plain, 0, Format::Static);
        }
        let got: Vec<Event> = b.ev.try_iter().filter_map(|f| Event::decode(&f[2..]).ok()).collect();
        let count = |w: &[u8]| got.iter().filter(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(w))).count();
        assert_eq!((count(b"twice"), count(b"another")), (1, 1), "{got:?}");
    }

    #[test]
    fn own_channel_messages_are_spaced_on_the_radio() {
        let mut free = None;
        let now = Instant::now();
        let waits: Vec<u64> = (0..8).map(|_| channel_wait(&mut free, now).as_secs()).collect();
        assert_eq!(waits, [0, 3, 6, 9, 12, 15, 15, 15]);
        assert_eq!(channel_wait(&mut free, now + Duration::from_secs(60)), Duration::ZERO);
    }

    /// Waiting mail goes out a little at a time, and what is on its way is not sent again.
    #[test]
    fn waiting_mail_is_sent_in_small_rounds() {
        let (mut a, b) = conversation("po-rounds");
        let dest = b.n.addr;
        for i in 0..20u8 {
            a.n.mailbox.entry(dest).or_default().insert(i as u64 + 1, Mail { sealed: vec![i; 40], stored: SystemTime::UNIX_EPOCH + Duration::from_secs(i as u64) });
        }
        let ids = |(all, single): (Vec<(u64, Vec<u8>)>, Vec<(u64, Vec<u8>)>)| all.iter().chain(&single).map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(ids(a.n.due_mail(dest, dest, true)), (1..=8).collect::<Vec<u64>>(), "oldest first, a few at a time");
        assert_eq!(ids(a.n.due_mail(dest, dest, true)), (9..=16).collect::<Vec<u64>>(), "what is on its way is left alone");
        a.n.mail_asked_for(dest);
        assert_eq!(ids(a.n.due_mail(dest, dest, false)), (17..=19).collect::<Vec<u64>>(), "what was never tried goes before what was");
        a.n.mail_asked_for(dest);
        assert_eq!(ids(a.n.due_mail(dest, dest, false)), vec![20, 1, 2], "then those tried once; long ones a few at a time");
        a.n.mailbox.remove(&dest);
    }

    /// Someone who only heard the bundle cannot make the post office delete
    /// the mail.
    #[test]
    fn a_forged_acknowledgement_does_not_delete_stored_mail() {
        let (mut a, mut b) = conversation("po-forged");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        let dest = b.n.addr;
        assert!(a.n.signs.contains(&dest), "B says it signs");
        let mut plain = vec![content::TEXT];
        plain.extend_from_slice(b"still here after a forgery");
        let sealed = a.n.mail_seal_to_key(&dest, &plain).expect("B has told A its key");
        assert!(a.n.store_mail_local(dest, sealed, false, false));
        let bundle = *a.n.awaiting.iter().find(|(_, p)| matches!(p, Pending::MailBundle(_))).expect("no bundle sent").0;
        // What a forger can send: no signature, or someone else's.
        let other = maarse_crypto::Identity::generate(&mut OsRng);
        a.n.on_signed_ack(bundle, &other.sign_delivery(bundle));
        a.n.on_signed_ack(bundle, &[0; 64]);
        assert!(a.n.mailbox.get(&dest).is_some_and(|m| !m.is_empty()), "deleted on a forgery");
        // Even if the router has forgotten that it wanted a signature.
        a.n.on_acked(bundle);
        assert!(a.n.mailbox.get(&dest).is_some_and(|m| !m.is_empty()), "deleted on a plain acknowledgement");
        // The recipient's own answer does it (the delivery is tried again).
        a.n.mail_asked_for(dest);
        a.n.flush_mailbox(dest);
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 40, &mut |_, _| false);
        assert!(eb.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(b"after a forgery"))), "{eb:?}");
        assert!(a.n.mailbox.get(&dest).is_none_or(|m| m.is_empty()), "kept after the signature");
    }

    /// Mail sealed to an account is confirmed by the device that reads it, and
    /// only with that device's proof.
    #[test]
    fn mail_to_an_account_is_confirmed_by_the_device_that_reads_it() {
        let (mut a, mut b) = conversation("po-account");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        b.n.command(1, Command::PersonSetup { req: 9, op: maarse_core::companion::person_op::CREATE, text: text(b"") });
        let person = b.n.account_for_test().expect("no account was made");
        b.n.announce();
        run_radio(&mut a, &mut b, 5, &mut |_, _| false);
        a.n.command(1, Command::SendDirect { req: 10, dest: person, text: text(b"to you") });
        run_radio(&mut a, &mut b, 40, &mut |_, _| false);
        let key = a.n.account_key_for_test(&person).expect("A has the account's key");
        let mut plain = vec![content::TEXT];
        plain.extend_from_slice(b"left for the account");
        let mut out = [0u8; 255];
        let n = maarse_crypto::person::seal_inbox(&a.n.identity, &person, &key, &mut OsRng, &plain, &mut out).unwrap();
        let sealed = out[..n].to_vec();
        let m = OutMsg { deposited: true, ..OutMsg::new(person, None, sealed.clone()) };
        assert!(!a.n.receipt_proves(&m, None), "a receipt anyone can make");
        assert!(!a.n.receipt_proves(&m, Some(7)));
        let got = from_the_post_office(&mut a, &mut b, person, sealed, None);
        assert_eq!(got, (true, true, false), "(shown, confirmed, still kept)");
    }

    /// A message too long for the longer weekly-key form still goes to the
    /// post office in the static form.
    #[test]
    fn a_long_message_is_not_sealed_to_the_key_when_it_would_not_fit() {
        let (mut a, mut b) = conversation("mailkey-long");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        let longest = MAX_DIRECT_PAYLOAD - 16 - maarse_crypto::person::INBOX_OVERHEAD;
        assert!(a.n.mail_seal_to_key(&b.n.addr, &vec![content::TEXT; longest]).is_some());
        assert!(a.n.mail_seal_to_key(&b.n.addr, &vec![content::TEXT; longest + 1]).is_none());
    }

    /// Mail left at a post office for a node without an account is sealed to
    /// its weekly key, and the node opens it with that key.
    #[test]
    fn mail_for_a_plain_node_is_sealed_to_its_weekly_key() {
        let (mut a, mut b) = conversation("mailkey");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        let mut plain = vec![content::TEXT];
        plain.extend_from_slice(b"left at the post office");
        let sealed = a.n.mail_seal_to_key(&b.n.addr, &plain).expect("B has told A its key");
        assert_eq!(sealed[0], maarse_crypto::person::INBOX, "not the inbox format");
        b.n.open_direct(sealed, 0, true);
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 2, &mut |_, _| false);
        assert!(
            eb.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(b"left at the post office"))),
            "not shown: {eb:?}"
        );
    }

    /// A node that has since joined an account still reads mail that was
    /// sealed to its own weekly key.
    #[test]
    fn mail_to_the_own_key_is_still_read_after_joining_an_account() {
        let (mut a, mut b) = conversation("mailkey-account");
        run_radio(&mut a, &mut b, 20, &mut |_, _| false);
        let mut plain = vec![content::TEXT];
        plain.extend_from_slice(b"sent before the account");
        let sealed = a.n.mail_seal_to_key(&b.n.addr, &plain).expect("B has told A its key");
        b.n.command(1, Command::PersonSetup { req: 9, op: maarse_core::companion::person_op::CREATE, text: text(b"") });
        assert!(b.n.persons.me.is_some(), "no account was made");
        b.n.open_direct(sealed, 0, true);
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 2, &mut |_, _| false);
        assert!(
            eb.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(b"sent before the account"))),
            "not shown: {eb:?}"
        );
    }

    /// A message whose encryption state cannot be saved does not leave: after
    /// a restart its key could otherwise be used again.
    #[test]
    fn nothing_is_sent_when_the_encryption_state_cannot_be_saved() {
        let (mut a, mut b) = radio_pair("nosave");
        a.n.fs_peers.insert(b.n.addr);
        a.n.sessions = crate::sessions::Sessions::load(a.n.data_dir.join("no-folder").join("sessions.bin"));
        a.n.command(1, Command::SendDirect { req: 7, dest: b.n.addr, text: text(b"secret") });
        let (ea, eb, _, _) = run_radio(&mut a, &mut b, 60, &mut |_, _| false);
        assert!(ea.iter().any(|e| matches!(e, Event::Error { req: 7, .. })), "no error to the app: {ea:?}");
        assert!(!eb.iter().any(|e| matches!(e, Event::DirectReceived { .. })), "the message left: {eb:?}");
    }

    /// A compact ratchet message starts with the same byte as inbox mail. If
    /// its session id happens to look like an inbox key we hold, it must still
    /// be read as a ratchet message.
    #[test]
    fn compact_message_that_looks_like_inbox_mail_is_read() {
        let (mut a, mut b) = radio_pair("f2overlap");
        let (a_pub, b_pub) = (a.n.identity.public(), b.n.identity.public());
        let plain = |n: usize| {
            let mut v = vec![content::TEXT];
            v.extend_from_slice(format!("message number {n:060}").as_bytes());
            v
        };
        let seal = |from: &mut Node, to: &maarse_crypto::PublicIdentity, text: &[u8]| {
            let mut out = [0u8; 255];
            let (n, _) = ratchet::seal_compact(&from.identity, to, &mut from.sessions, true, true, &mut OsRng, text, &mut out).unwrap();
            out[..n].to_vec()
        };
        let this_week = maarse_crypto::person::week_of(unix_now());
        let mut found = None;
        for attempt in 0..2_000 {
            ratchet::reset(&a.n.identity, &b_pub, &mut a.n.sessions, &mut OsRng).unwrap();
            for turn in 0..2 {
                let m = seal(&mut a.n, &b_pub, &plain(turn));
                b.n.open_direct(m, 0, true);
                let m = seal(&mut b.n, &a_pub, &plain(turn));
                a.n.open_direct(m, 0, true);
            }
            // The step and the other full message after it, then compact ones.
            for turn in 0..2 {
                let m = seal(&mut a.n, &b_pub, &plain(10 + turn));
                b.n.open_direct(m, 0, true);
                // Acknowledged: the short form is safe from here.
                let chain = a.n.sessions.send_chain(&b.n.addr).unwrap();
                a.n.sessions.confirm(&b.n.addr, chain);
            }
            let m = seal(&mut a.n, &b_pub, &plain(10_000 + attempt));
            assert_eq!(m[0], ratchet::COMPACT);
            if u16::from_le_bytes([m[2], m[3]]) <= this_week {
                found = Some((m, format!("{:060}", 10_000 + attempt)));
                break;
            }
            b.n.open_direct(m, 0, true);
        }
        let (m, number) = found.expect("no session id that looks like a week");
        assert!(m.len() >= maarse_crypto::person::INBOX_OVERHEAD);
        run_radio(&mut a, &mut b, 1, &mut |_, _| false);
        // Straight before the message: the host drops old inbox weeks by itself.
        b.n.link_for_test(maarse_crypto::person::InboxChain { chain: m[1], week: u16::from_le_bytes([m[2], m[3]]), k: [3; 32] });
        b.n.open_direct(m, 0, true);
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 1, &mut |_, _| false);
        assert!(
            eb.iter().any(|e| matches!(e, Event::DirectReceived { text: t, .. } if t.ends_with(number.as_bytes()))),
            "not shown: {eb:?}"
        );
    }

    /// A recording of a message, sent again later (the router's duplicate
    /// filter has forgotten it, or the host restarted), is not shown again and
    /// does not touch the encryption session.
    #[test]
    fn a_replayed_message_is_ignored_also_after_a_restart() {
        let (mut a, mut b) = radio_pair("replay");
        let (a_pub, b_pub) = (a.n.identity.public(), b.n.identity.public());
        let seal = |from: &mut Node, to: &maarse_crypto::PublicIdentity, fs_ok: bool, words: &str| {
            let mut plain = vec![content::TEXT];
            plain.extend_from_slice(words.as_bytes());
            let mut out = [0u8; 255];
            let (n, _) = ratchet::seal(&from.identity, to, &mut from.sessions, fs_ok, &mut OsRng, &plain, &mut out).unwrap();
            out[..n].to_vec()
        };
        let shown = |a: &mut Side, b: &mut Side| {
            // Long enough for a slow build machine to get a message across.
            let (_, eb, _, _) = run_radio(a, b, 4, &mut |_, _| false);
            eb.iter()
                .filter_map(|e| match e {
                    Event::DirectReceived { text: t, .. } => Some(String::from_utf8_lossy(t).into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        shown(&mut a, &mut b);
        // A static message (offline mail) and the first message of a session.
        let mail = seal(&mut a.n, &b_pub, false, "mail");
        let init = seal(&mut a.n, &b_pub, true, "hello");
        b.n.open_direct(mail.clone(), 0, true);
        b.n.open_direct(init.clone(), 0, true);
        assert_eq!(shown(&mut a, &mut b), ["mail", "hello"]);
        let reply = seal(&mut b.n, &a_pub, true, "hi");
        a.n.open_direct(reply, 0, true);
        // A newer session, as after a resync.
        ratchet::reset(&a.n.identity, &b_pub, &mut a.n.sessions, &mut OsRng).unwrap();
        let again = seal(&mut a.n, &b_pub, true, "new session");
        b.n.open_direct(again, 0, true);
        let reply = seal(&mut b.n, &a_pub, true, "ok");
        a.n.open_direct(reply, 0, true);
        shown(&mut a, &mut b);
        b.n.seen = crate::node::seen::Seen::load(&b.n.data_dir);
        b.n.open_direct(mail, 0, true);
        b.n.open_direct(init, 0, true);
        assert!(shown(&mut a, &mut b).is_empty(), "a replay was shown");
        let next = seal(&mut a.n, &b_pub, true, "still here");
        b.n.open_direct(next, 0, true);
        assert_eq!(shown(&mut a, &mut b), ["still here"], "the replay disturbed the session");
    }

    #[test]
    fn a_replayed_channel_message_is_shown_once() {
        let (mut a, mut b) = radio_pair("replaych");
        let key = public_channel_key();
        let channel = channel_address(&key);
        let mut out = [0u8; 255];
        let n = seal::seal_channel(&key, &a.n.addr, [4; 8], b"to everyone", &mut out).unwrap();
        run_radio(&mut a, &mut b, 1, &mut |_, _| false);
        b.n.on_deliver(PacketType::Channel, channel, &out[..n], 0);
        b.n.on_deliver(PacketType::Channel, channel, &out[..n], 0);
        let (_, eb, _, _) = run_radio(&mut a, &mut b, 1, &mut |_, _| false);
        let shown = eb.iter().filter(|e| matches!(e, Event::ChannelReceived { .. })).count();
        assert_eq!(shown, 1, "{eb:?}");
    }

    /// "Delivered" means opened: a message the recipient cannot read (it
    /// lost its session) is not acknowledged.
    #[test]
    fn a_message_the_recipient_cannot_read_is_not_acknowledged() {
        let (mut a, mut b) = radio_pair("noack");
        a.n.command(1, Command::SendDirect { req: 1, dest: b.n.addr, text: text(b"hello") });
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 60, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::Acked { .. })));
        assert!(ea.iter().any(|e| matches!(e, Event::Acked { .. })), "a readable message is acknowledged: {ea:?}");
        b.n.command(1, Command::SendDirect { req: 2, dest: a.n.addr, text: text(b"hi") });
        run_radio(&mut a, &mut b, 60, &mut |_, eb| eb.iter().any(|e| matches!(e, Event::Acked { .. })));
        b.n.sessions = crate::sessions::Sessions::load(b.n.data_dir.join("gone.bin"));
        a.n.command(1, Command::SendDirect { req: 3, dest: b.n.addr, text: text(b"lost") });
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 40, &mut |_, _| false);
        let sent = ea.iter().find_map(|e| match e {
            Event::Sent { req: 3, msg_id } => Some(*msg_id),
            _ => None,
        });
        let sent = sent.expect("sent");
        assert!(!ea.iter().any(|e| matches!(e, Event::Acked { msg_id } if *msg_id == sent)), "unreadable, yet acknowledged: {ea:?}");
    }

    /// A picture on a page over LoRa: B makes the small copy in the style
    /// A asks for (dots: a 1-bit PNG; grey: a small JPEG), and it arrives.
    #[test]
    fn page_picture_over_lora_is_made_small() {
        let (mut a, mut b) = radio_pair("pagepic");
        let pages = b.n.data_dir.join("pages");
        fs::create_dir_all(&pages).unwrap();
        let img = image::RgbImage::from_fn(800, 600, |x, y| image::Rgb([(x / 4) as u8, (y / 3) as u8, ((x + y) / 8) as u8]));
        image::DynamicImage::ImageRgb8(img).save(pages.join("map.jpg")).unwrap();
        // Over LoRa the smallest copy comes whatever the style asks.
        for (style, mime, max) in [("dots", "", 4000u32), ("colour", "", 4000)] {
            a.n.command(1, Command::RequestPage { req: 9, dest: b.n.addr, path: text(format!("_{style}/map.jpg").as_bytes()) });
            let (ea, _, _, _) = run_radio(&mut a, &mut b, 120, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, .. })));
            let got = ea.iter().find_map(|e| match e {
                Event::FileIncoming { mime: m, size, .. } => Some((String::from_utf8_lossy(m).to_string(), *size)),
                _ => None,
            });
            let (m, size) = got.unwrap_or_else(|| panic!("no picture for {style}"));
            assert!(m == "image/png" || m == "image/webp", "{style}: {m}{mime}");
            assert!(size <= max, "{style}: {size} bytes");
            assert!(ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, ok: true, .. })), "{style} not finished");
            println!("{style}: {size} bytes over LoRa");
        }
        // Asked for the better copy afterwards: colour, bigger, within 8 KB.
        a.n.command(1, Command::RequestPage { req: 10, dest: b.n.addr, path: text(b"_c8/map.jpg") });
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 240, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, .. })));
        let got = ea.iter().find_map(|e| match e {
            Event::FileIncoming { mime: m, size, .. } => Some((String::from_utf8_lossy(m).to_string(), *size)),
            _ => None,
        });
        let (m, size) = got.expect("no better picture");
        assert_eq!(m, "image/webp");
        assert!(size > 1000 && size <= 8192, "better picture {size} bytes");
        assert!(ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, ok: true, .. })), "better picture not finished");
        println!("better picture: {size} bytes over LoRa");
        // Forced by the page ("colour!"): colour straight away, within 8 KB.
        a.n.command(1, Command::RequestPage { req: 11, dest: b.n.addr, path: text(b"_fcolour/map.jpg") });
        let (ea, _, _, _) = run_radio(&mut a, &mut b, 240, &mut |ea, _| ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: false, .. })));
        let size = ea.iter().find_map(|e| match e { Event::FileIncoming { size, .. } => Some(*size), _ => None }).expect("no forced picture");
        assert!(size > 1000 && size <= 8192, "forced colour {size} bytes");
        println!("forced colour: {size} bytes over LoRa");
    }

    /// The phone node's case: a 7.5 KB picture over one LoRa hop through
    /// half-duplex modems. A burst of chunks makes the sender deaf to the
    /// acks, so chunks must go one at a time over LoRa.
    #[test]
    fn small_file_over_half_duplex_radio() {
        let mut a = side("hd-a");
        let mut b = side("hd-b");
        // The link-up announces collide (both send at once): announce in turn.
        run_radio(&mut a, &mut b, 1, &mut |_, _| false);
        b.n.announce();
        run_radio(&mut a, &mut b, 2, &mut |_, _| false);
        a.n.announce();
        run_radio(&mut a, &mut b, 2, &mut |_, _| false);
        assert!(a.n.known.contains_key(&b.n.addr), "A does not know B");
        let data: Vec<u8> = (0..7526u32).map(|i| (i * 31 % 251) as u8).collect();
        let (req, dest) = (5, b.n.addr);
        a.n.command(1, Command::FileBegin { req, dest, size: data.len() as u32, mime: text(b"image/webp"), name: text(b"t.webp") });
        for (i, c) in data.chunks(MAX_TEXT).enumerate() {
            a.n.command(1, Command::FileData { req, offset: (i * MAX_TEXT) as u32, data: text(c) });
        }
        a.n.command(1, Command::FileEnd { req });
        let start = Instant::now();
        let (ea, eb, lost, dropped) = run_radio(&mut a, &mut b, 90, &mut |ea, _| {
            ea.iter().any(|e| matches!(e, Event::FileDone { outgoing: true, .. }))
        });
        let got_b = eb.iter().any(|e| matches!(e, Event::FileDone { ok: true, outgoing: false, .. }));
        let done_a: Vec<_> = ea.iter().filter(|e| matches!(e, Event::FileDone { .. })).collect();
        println!("half duplex: {:.1} s (x4 for real airtime), {lost} lost while deaf, {dropped} dropped from full queues", start.elapsed().as_secs_f64());
        assert!(got_b, "B did not receive the file; A: {done_a:?}; {lost} lost while deaf, {dropped} dropped");
        assert!(done_a.iter().any(|e| matches!(e, Event::FileDone { ok: true, .. })), "A was not told it was delivered: {done_a:?}");
    }
}

/// GetBackbones is the bare command byte. Sensor commands share the byte 0x39 but carry content,
/// so matching on the first byte alone swallowed every sensor command from a client.
fn is_get_backbones(frame: &[u8]) -> bool {
    frame == [backbone::CMD_GET_BACKBONES]
}

#[cfg(test)]
mod get_backbones_tests {
    use super::*;

    #[test]
    fn only_the_bare_byte_is_get_backbones() {
        assert!(is_get_backbones(&[backbone::CMD_GET_BACKBONES]));
        assert!(!is_get_backbones(&[backbone::CMD_GET_BACKBONES, 1, 2, 3]));
        assert!(!is_get_backbones(&[]));
    }
}
