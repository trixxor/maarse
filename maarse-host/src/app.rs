// The program itself, shared by maarse-host (main.rs) and maarse-server
// (server.rs), which include it; `server_mode()` tells them apart.

// Every printed line is also kept in memory for the web client's Service page.
// These shadow the std macros for the whole crate (textual macro scope).
macro_rules! println {
    () => {{ std::println!(); crate::service::push("", false); }};
    ($($t:tt)*) => {{ let s = format!($($t)*); std::println!("{s}"); crate::service::push(&s, false); }};
}
macro_rules! eprintln {
    () => {{ std::eprintln!(); crate::service::push("", true); }};
    ($($t:tt)*) => {{ let s = format!($($t)*); std::eprintln!("{s}"); crate::service::push(&s, true); }};
}

mod admin;
mod sensors;
mod meshcore_access;
mod meshcore_gateway;
mod meshcore_import;
mod debug;
mod telemetry;
mod dht;
mod guard;
mod extra_links;
mod filebox;
mod games;
mod group;
mod group_store;
pub use games::call as games_call;
pub use games::{set_word_list, set_word_list_gz};
mod aprs;
mod satellite;
mod clients;
mod framing;
mod lan_announce;
mod fwupdate;
mod history;
mod i18n;
#[cfg(test)]
mod fuzz_tests;
mod links;
mod map;
mod mqtt;
mod observe;
mod public_history;
mod node;
mod pagefiles;
mod private_file;
mod sessions;
mod service;
mod settings;
mod shareapp;
mod tunnel;
mod wardriving;
mod web;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, SyncSender};

pub type LinkId = u32;

/// Writes to a link without blocking the node's routing loop.
#[derive(Clone)]
pub enum LinkSender {
    Unbounded(Sender<Vec<u8>>),
    Bounded(SyncSender<Vec<u8>>),
    Backbone { packets: SyncSender<(Vec<u8>, Option<Vec<u8>>)>, reports: SyncSender<Vec<u8>> },
}

impl From<Sender<Vec<u8>>> for LinkSender {
    fn from(sender: Sender<Vec<u8>>) -> Self {
        Self::Unbounded(sender)
    }
}

impl LinkSender {
    pub fn send(&self, packet: Vec<u8>) -> Result<(), std::sync::mpsc::TrySendError<Vec<u8>>> {
        match self {
            Self::Unbounded(sender) => sender.send(packet).map_err(|err| std::sync::mpsc::TrySendError::Disconnected(err.0)),
            Self::Bounded(sender) => sender.try_send(packet),
            Self::Backbone { packets, .. } => packets.try_send((packet, None)).map_err(|err| match err {
                std::sync::mpsc::TrySendError::Full((packet, _)) => std::sync::mpsc::TrySendError::Full(packet),
                std::sync::mpsc::TrySendError::Disconnected((packet, _)) => std::sync::mpsc::TrySendError::Disconnected(packet),
            }),
        }
    }

    pub fn send_named_channel(&self, packet: Vec<u8>, descriptor: Vec<u8>) -> bool {
        match self {
            Self::Backbone { packets, .. } => packets.try_send((packet, Some(descriptor))).is_ok(),
            _ => self.send(packet).is_ok(),
        }
    }

    pub fn send_observations(&self, report: Vec<u8>) {
        if let Self::Backbone { reports, .. } = self {
            let _ = reports.try_send(report);
        }
    }
}
pub type ClientId = u32;

static NEXT_ID: AtomicU32 = AtomicU32::new(1);

pub fn next_id() -> u32 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Messages for the node's main loop.
pub enum In {
    /// Sensor readings sent to a server: (sensor, up to, not taken).
    HistorySent { sent: Vec<(maarse_core::Address, i64, bool)>, registered: Vec<(maarse_core::Address, maarse_core::Address)> },
    /// Sealed batches of sensor readings from a server.
    HistoryFetched { server: maarse_core::Address, slot: u8, after: u64, key: [u8; 32], items: Vec<Vec<u8>> },
    /// A packet link (TCP or serial) is up. `tx` takes raw Må:rse packets.
    LinkUp {
        id: LinkId,
        name: String,
        tx: LinkSender,
    },
    LinkDown {
        id: LinkId,
    },
    /// A backbone peer has told us which regions it serves.
    LinkRegions {
        id: LinkId,
        strict: bool,
        regions: Vec<u16>,
    },
    Packet {
        link: LinkId,
        data: Vec<u8>,
        snr: i8,
        open_channel: Option<observe::PublicChannel>,
    },
    /// A web client has connected. `tx` takes complete companion frames.
    ClientUp {
        id: ClientId,
        tx: Sender<Vec<u8>>,
    },
    ClientDown {
        id: ClientId,
    },
    /// A node we are updating over the mesh is about to restart.
    NodeRestarting {
        node: maarse_core::Address,
    },
    ClientFrame {
        id: ClientId,
        frame: Vec<u8>,
    },
    /// A backbone peer's capabilities (from its link hello).
    LinkCaps {
        id: LinkId,
        caps: crate::dht::Caps,
    },
    ObservationReport(Vec<u8>),
    /// A packet from APRS (APRS-IS or a KISS TNC), for the APRS gateway.
    Aprs(Box<maarse_hostrules::aprs::Packet>),
    /// The server dashboard's "Announce now": send a fresh announce on every link.
    AnnounceNow,
    /// Take a node out of the dashboard, the public map and the history
    /// (the dashboard's Nodes tab). It comes back if it is heard again.
    ForgetNode(String),
    /// A DHT node's capabilities (answer to `Req::Caps`).
    DhtCaps {
        id: maarse_core::Address,
        caps: Option<crate::dht::Caps>,
    },
    /// A status frame from a LoRa modem (the firmware's `Stats` or `Radio`
    /// event), polled by maarse-server for telemetry.
    ModemFrame {
        link: LinkId,
        frame: Vec<u8>,
    },
    /// Mail fetched from the replica hosts for `recipient` (post offices).
    MailReplicated { msg_id: u64 },
    /// Group messages that a post office has taken (their packet IDs).
    GroupStored { done: Vec<u64> },
    /// A group's history from one post office, oldest first.
    GroupFetched { id: [u8; 16], replica: maarse_core::Address, key: [u8; 32], items: Vec<(u64, Vec<u8>)> },
    MailFetched {
        recipient: maarse_core::Address,
        items: Vec<Vec<u8>>,
    },
    /// A DHT request from another backbone host; the answer is sent on `reply`.
    DhtRequest {
        data: Vec<u8>,
        challenge: Option<[u8; 32]>,
        reply: Sender<Vec<u8>>,
    },
    /// An IP packet from the TUN adapter (`--tun`).
    #[cfg_attr(not(feature = "tun"), allow(dead_code))]
    TunPacket(Vec<u8>),
    /// A DHT check (run in a thread, asked with companion command 0x45) has finished.
    DhtCheckDone { client: ClientId, req: u16, lines: Vec<(u8, String)> },
    /// A DHT lookup (run in a thread) has finished.
    DhtDone {
        target: maarse_core::Address,
        publish: bool,
        result: dht::Lookup,
    },
}

pub struct Config {
    pub data_dir: PathBuf,
    pub http: Option<SocketAddr>,
    pub listen: Option<SocketAddr>,
    pub peers: Vec<String>,
    pub serial: Option<String>,
    pub baud: u32,
    /// Host-to-host serial lines (`--serial-link <port>[:baud]`).
    pub serial_links: Vec<(String, u32)>,
    /// KISS TNCs on serial ports (`--kiss <port>[:baud]`) and over TCP (`--kiss-tcp`).
    pub kiss: Vec<(String, u32)>,
    pub kiss_tcp: Vec<String>,
    pub kiss_opts: extra_links::KissOptions,
    /// UDP: our socket (`--udp-listen`), peers (`--udp-peer`) and LAN broadcast port.
    pub udp_listen: Option<SocketAddr>,
    pub udp_peers: Vec<String>,
    pub udp_broadcast: Option<u16>,
    pub open_browser: bool,
    /// `--public-map`: serve this host's map data (its site, the nodes it
    /// knows with a shared position, and the radio links it hears) at
    /// `/api/public/map` to everyone.
    pub public_map: bool,
    /// `--map-url`: the manifest of the offline map of Denmark (default: the project's release).
    pub map_url: Option<String>,
    /// Publish short-lived aggregate counts and verified announce observations.
    pub public_traffic: bool,
    /// Hours of public traffic history kept for the website (0 = none).
    pub public_history_hours: u64,
    /// maarse-server: accept war driving uploads and publish them (`--wardriving-uploads`).
    pub wardriving_uploads: bool,
    /// Most room for war driving data, MB (`--wardriving-limit-mb`).
    pub wardriving_limit_mb: u64,
    /// The reverse proxy whose `X-Forwarded-For` is believed (`--wardriving-proxy`).
    pub wardriving_proxy: Option<std::net::IpAddr>,
    /// Minutes before others see an uploaded war driving point (`--wardriving-delay-min`).
    pub wardriving_delay_min: u64,
    pub share_open_channels: bool,
    pub observe_to: Option<observe::Target>,
    pub observe_allow: Vec<maarse_crypto::PublicIdentity>,
    /// `--observe-open`: a collector that also takes reports from nodes it has seen announced (marked unverified).
    pub observe_open: bool,
    /// Sharing anonymous statistics with the default collector (on unless `--no-observe`): radio reception only.
    pub observe_default: bool,
    /// `--no-observe`: do not share anonymous statistics.
    pub no_observe: bool,
    pub public_channels: Vec<observe::PublicChannel>,
    /// `--require-key`: the access key also from 127.0.0.1.
    pub require_key: bool,
    /// `--no-lan-announce`: do not tell the local network that this computer runs Må:rse (mDNS).
    pub no_lan_announce: bool,
    pub allow_legacy_web_token: bool,
    /// `--trust-ingress`: the Home Assistant Supervisor needs no access key.
    pub trust_ingress: bool,
    pub max_file: u32,
    /// The file mailbox quota per recipient and in total (bytes; 0 disables it).
    pub filebox_per_recipient: u64,
    pub filebox_total: u64,
    pub postbox: Option<maarse_core::Address>,
    /// Our public backbone endpoint ("host:port"). Makes the host a
    /// full DHT participant that publishes the addresses it can reach.
    pub public_addr: Option<String>,
    /// DHT seeds (lookups only, no packet connection).
    pub dht_seeds: Vec<String>,
    pub dht_private_endpoints: Vec<String>,
    /// DNS names that resolve to several backbone nodes (`--seed-dns`),
    /// resolved at start-up into peers.
    pub seed_dns: Vec<String>,
    /// Keep at least this many backbone links open, connecting to nodes
    /// from the DHT when there are fewer (`--min-peers`; backbone 6).
    pub min_peers: usize,
    /// Running as maarse-server (no radio, no web client by default,
    /// periodic status lines).
    pub backbone: bool,
    /// Do not keep mail for others (`--no-post-office`).
    pub no_post_office: bool,
    /// Passphrase Wi-Fi modems must prove (`--modem-key`).
    pub modem_key: Option<String>,
    /// Wi-Fi LoRa modems at fixed addresses to connect to (`--modem-ip`).
    pub modem_ips: Vec<String>,
    /// LoRa modems as a plain byte stream over TCP (`--modem-tcp`).
    pub modem_tcp: Vec<String>,
    /// Block list entries from the command line (`--block`): IP addresses,
    /// networks and node addresses.
    pub block: Vec<String>,
    /// Do not relay for hosts behind NAT (`--no-relay`).
    pub no_relay: bool,
    /// Most mail kept for others, MB (`--mail-quota-mb`; 0 = no limit).
    pub mail_quota_mb: u32,
    /// Keep people's encrypted sensor history, at most this many MB
    /// (`--sensor-history-mb`; 0 = not offered).
    pub sensor_history_mb: u32,
    pub mail_replica_ids: Vec<maarse_core::Address>,
    /// The page server: do not share pages (`--no-pages`), pages per 30 s
    /// per reader over LoRa and over the internet (`--pages-burst-lora`,
    /// `--pages-burst-net`), notes kept per board (`--board-keep`), seconds
    /// between two notes from one reader (`--board-every`), and no picture
    /// previews in pages (`--no-previews`).
    pub no_pages: bool,
    pub pages_burst_lora: usize,
    pub pages_burst_net: usize,
    pub board_keep: usize,
    pub board_every: u64,
    pub no_previews: bool,
    /// Regions from the command line (`--region`); empty = use the saved ones.
    pub regions: Vec<String>,
    pub strict_region: bool,
    /// The routing role chosen under Settings (`--role`). `None` = the default for this kind of host:
    /// a phone node is a client, everything else an anchor (see [`Config::host_role`]).
    pub role: Option<HostRole>,
    /// Older form of `--role repeater` (`--repeater-role`).
    pub repeater_role: bool,
    /// Long-distance LoRa trunks: LoRa modems with directional antennas
    /// (`--trunk <port>[:baud]`). Used only as a backup when TCP cannot reach
    /// the other end (see node.rs "Trunks").
    pub trunks: Vec<(String, u32)>,
    /// Re-flood every path request from TCP on the radio, as before
    /// (`--no-bordercast`).
    pub no_bordercast: bool,
    /// How often the node sends by itself on the radio, in seconds
    /// (`--send-every`; `None`: 6 h for a node that forwards, 12 h otherwise).
    pub send_every_s: Option<u32>,
    pub meshcore_gateway: Option<SocketAddr>,
    pub meshcore_worker: SocketAddr,
    /// MQTT bridge (`--mqtt`).
    pub mqtt: Option<mqtt::MqttConfig>,
    /// APRS gateway (`--aprs-is`, `--aprs-kiss`).
    pub aprs: Option<aprs::AprsConfig>,
    /// Satellite link (`--satellite <driver>[:args]`).
    pub satellite: Option<String>,
    /// Message history: number of days to keep (`None` = `--no-history`).
    pub history_days: Option<u32>,
    /// IP tunnel: create a TUN adapter (`--tun`), optionally with a path to wintun.dll.
    pub tun: bool,
    pub wintun: Option<String>,
    /// Allow the IP tunnel over LoRa (`--tun-lora`); otherwise only over TCP.
    pub tun_lora: bool,
    /// Run under a service manager (`--service`): no browser, and a settings
    /// restart exits with RESTART_EXIT_CODE so the supervisor starts us again.
    pub service: bool,
    /// Identities whose signed bulletins we show (`--bulletin-key`).
    pub bulletin_keys: Vec<maarse_crypto::PublicIdentity>,
    /// Root keys whose alert issuer certificates we accept (`--alert-root`).
    pub alert_roots: Vec<maarse_crypto::PublicIdentity>,
    /// Our alert issuer key file (`--issuer-key`).
    pub issuer_key: Option<PathBuf>,
    /// Our issuer certificate file (`--issuer-cert`).
    pub issuer_cert: Option<PathBuf>,
}

/// One-shot key tools for alerts; `Some(exit code)` if `argv` asked for one.
fn alert_tools(argv: &[String]) -> Option<i32> {
    use maarse_crypto::{Identity, alert};
    use rand_core::OsRng;
    let run = || -> Result<(), String> {
        match argv.first().map(String::as_str) {
            Some("--new-alert-key") => {
                let path = argv.get(1).ok_or("--new-alert-key <file>")?;
                if std::path::Path::new(path).exists() {
                    return Err(format!("{path} exists; not overwritten"));
                }
                let id = Identity::generate(&mut OsRng);
                std::fs::write(path, id.to_secret_bytes()).map_err(|e| e.to_string())?;
                let hex: String = id.public().to_bytes().iter().map(|b| format!("{b:02x}")).collect();
                println!("Wrote {path}. Keep it offline. Public key:
{hex}");
                Ok(())
            }
            Some("--sign-issuer-cert") => {
                let [root, issuer, name, days, out] = argv.get(1..6).and_then(|v| <&[String; 5]>::try_from(v).ok()).ok_or(
                    "--sign-issuer-cert <root key file> <issuer public key hex> <name> <days> <out file> [events mask] [max severity]",
                )?;
                let k: [u8; 64] = std::fs::read(root).map_err(|e| e.to_string())?.try_into().map_err(|_| "root key: expected 64 bytes")?;
                let root = Identity::from_secret_bytes(&k);
                let days: u32 = days.parse().map_err(|_| "days: invalid number")?;
                let events = match argv.get(6) {
                    Some(m) => u16::from_str_radix(m.trim_start_matches("0x"), 16).map_err(|_| "events mask: hex, e.g. 0x0013")?,
                    None => 0xffff,
                };
                let max_severity = argv.get(7).map_or(Ok(3), |s| s.parse::<u8>()).map_err(|_| "max severity: 0-3")?.min(3);
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
                let cert = alert::Cert {
                    issuer: parse_identity(issuer)?,
                    not_after: now + days * 86_400,
                    events,
                    max_severity,
                    name: heapless::String::try_from(name.as_str()).map_err(|_| "name: at most 24 bytes")?,
                };
                let mut b = [0u8; 200];
                let n = alert::sign_cert(&root, &cert, &mut b).ok_or("could not sign")?;
                std::fs::write(out, &b[..n]).map_err(|e| e.to_string())?;
                println!("Wrote {out}: \"{name}\", valid {days} days, events {events:#06x}, max severity {max_severity}");
                Ok(())
            }
            _ => Err(String::new()),
        }
    };
    match run() {
        Ok(()) => Some(0),
        Err(e) if e.is_empty() => None,
        Err(e) => {
            eprintln!("{e}");
            Some(2)
        }
    }
}

/// The release number the program calls itself (see build.rs).
pub const VERSION: &str = env!("MAARSE_RELEASE_VERSION");

/// Public backbone servers that `--public` connects to (maarse-server
/// instances run by the project). More are found through them (DHT).
pub const PUBLIC_PEERS: &[&str] = &["nj01.dk.eu.maarse.dk:4242"];

/// Parses a public identity given as 128 hex digits (signing key, then DH key).
pub(crate) fn parse_identity(s: &str) -> Result<maarse_crypto::PublicIdentity, String> {
    let s = s.trim();
    let bytes: Option<Vec<u8>> = (0..s.len())
        .step_by(2)
        .map(|i| s.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
        .collect();
    match bytes {
        Some(b) if b.len() == 64 => {
            maarse_crypto::PublicIdentity::from_bytes(&b).ok_or_else(|| "--bulletin-key: invalid key".to_string())
        }
        _ => Err(format!("--bulletin-key: expected 128 hex digits, got '{s}'")),
    }
}

const HELP: &str = "\
maarse-host – gateway and test node for Må:rse

Usage: maarse-host [options]

  --data <folder>       where identity and settings are stored (default: maarse-data)
  --http <addr:port>    web client and WebSocket (default: 127.0.0.1:8080, 'off' disables)
  --listen <addr:port>  accept backbone connections over TCP (default: 127.0.0.1:4242, 'off' disables)
  --peer <host:port>    connect to another maarse-host (can be repeated)
  --serial <port>       LoRa node in modem mode, e.g. COM3 or /dev/ttyACM0
  --baud <rate>         serial baud rate (default: 115200)
  --serial-link <port>[:baud]
                        direct link to another maarse-host over a serial line
                        (null-modem cable, USB-serial, transparent radio modem);
                        default 115200 baud. At 230400 baud or more it counts
                        as backbone (like TCP), below that as a slow radio link
                        (can be repeated)
  --kiss <port>[:baud]  KISS TNC on a serial port, e.g. a packet radio TNC or
                        an RNode-like KISS device (default 9600 baud; can be
                        repeated). Counts as a slow radio link
  --kiss-tcp <host:port>
                        KISS TNC over TCP, e.g. Direwolf on port 8001
                        (reconnects every 5 s; can be repeated)
  --kiss-txdelay <N>    KISS TXDELAY sent to the TNC, in 10 ms units
  --kiss-persist <N>    KISS persistence (0-255)
  --kiss-slottime <N>   KISS slot time, in 10 ms units
  --kiss-callsign <CALL[-SSID]>
                        wrap KISS packets in AX.25 UI frames from this
                        callsign (to QST), for amateur-radio identification
  --udp-listen <addr:port>
                        UDP socket for backbone peers, e.g. 0.0.0.0:4243;
                        senders become peers and are forgotten after 3 minutes
                        of silence
  --udp-peer <host:port>
                        send to this UDP peer (can be repeated)
  --udp-broadcast <port>
                        find peers on the LAN: broadcast to this port and accept
                        packets from any sender on it
  --public              also connect to the public backbone servers
                        (nj01.dk.eu.maarse.dk:4242; more are found from there)
  --max-file <KB>       largest file sent and received (default: 1024)
  --history-days <N>    keep message history for N days, so several screens see
                        the whole conversation (default: 90). NOTE: stored
                        unencrypted in <data>/history
  --no-history          keep no message history on disk
  --mailbox <address>   use this node as my mailbox while I am offline
  --file-mailbox-mb <MB>
                        space for files to recipients who are offline (default:
                        200, 0 disables the file mailbox). Files expire after 7 days
  --file-mailbox-recipient-mb <MB>
                        of which at most per recipient (default: 20)
  --public-addr <host:port>
                        my public backbone address: makes me a DHT node, so
                        others can look up the addresses I can reach
  --dht <host:port>     DHT seed (lookups only, can be repeated). --peer and
                        --public are also used as seeds
  --dht-allow-private <host:port>
                        allow a private DHT-discovered endpoint without using
                        it as a seed (can be repeated)
  --seed-dns <name[:port]>
                        a DNS name with several backbone nodes behind it;
                        all of them become peers (can be repeated)
  --set-admin-password <password>
                        maarse-server: set the dashboard's admin password and exit
  --set-admin-password-stdin
                        set the dashboard password from one line on stdin and exit
  --no-post-office      do not keep mail for others (told to the backbone,
                        so no one picks this host as a replica)
  --modem-key <passphrase>
                        Wi-Fi LoRa modems must prove this key (set the same
                        passphrase in the modem); maarse-server accepts no
                        Wi-Fi modem without it (at least 12 characters)
  --modem-tcp <host:port> a LoRa modem as a plain byte stream over TCP (the
                        serial modem protocol; the Android app bridges it to
                        a radio over Bluetooth). Key in modem-tcp-key.txt.
  --modem-ip <host:port> connect to a Wi-Fi LoRa modem that listens at this
                        address (its host set to listen:<port>); can be repeated
  --block <ip|net|node> never accept this IP address, network (a.b.c.d/24) or
                        node address (32 hex); can be repeated; the dashboard
                        keeps its own list in blocked.txt
  --no-relay            do not relay for hosts behind NAT (only addresses
                        heard over our own radio are published)
  --mail-replica-id <address>
                        allow this authenticated host in replica selection (repeatable)
  --mail-quota-mb <N>   keep at most N MB of mail for others (default: 200, 0 = no limit)
  --sensor-history-mb <N>  keep people's encrypted sensor history for 30 days,
                        at most N MB in all (default: 0 = not offered)
  --min-peers <N>       keep at least N backbone links, connecting to nodes
                        from the DHT when there are fewer (default 0;
                        maarse-server 6)
  --region <name>       region I forward channel messages for, e.g. dk or
                        nordjylland (can be repeated, at most 8). Without regions
                        everything is forwarded
  --strict-region       without regions: forward only messages without a region
  --trunk <port>[:baud] long-distance LoRa trunk: a LoRa node in modem mode with
                        a directional antenna; used only when TCP cannot reach
                        the other end, and only for what has to cross
  --role <client|repeater|relay|anchor|auto>
                        routing role of this host. A client forwards nothing, a
                        repeater forwards, a relay forwards a few hops and carries
                        messages where no repeater is around, auto is a client until
                        no repeater has been heard for 2 minutes and then a relay, an
                        anchor also splits long routes at the host (12 hops per side).
                        Default: anchor; a phone node: client
  --repeater-role       older form of --role repeater
  --send-every <hours>  how often the node announces itself on the radio, 0.25
                        to 64 (default: 6 for a repeater or anchor, 12 for a
                        client). It answers scans whatever this says
  --no-bordercast       put every path request from TCP on the radio (default:
                        only for nodes heard over our own radio, or on a retry)
  --meshcore-gateway <addr:port>  accept outbound MeshCore gateways over TLS
  --meshcore-worker <addr:port>  loopback KISS listener for the radio worker (default: 127.0.0.1:5057)
  --mqtt <host:port>    MQTT bridge: publish received telemetry, positions and
                        channel messages as JSON, with Home Assistant discovery
  --mqtt-prefix <topic> topic prefix (default: maarse)
  --mqtt-user <name>    user name for the broker
  --mqtt-pass <pass>    password for the broker
  --aprs-is <host:port>
                        APRS gateway: connect to an APRS-IS server (e.g.
                        rotate.aprs2.net:14580). Positions the person shares go
                        out as APRS objects, never a hidden one
  --aprs-call <CALL[-SSID]>
                        the amateur radio callsign the gateway uses
  --aprs-passcode <N>   APRS-IS passcode for that callsign; without it the
                        gateway only receives
  --aprs-filter <filter>
                        APRS-IS server filter for what is received (e.g. m/50)
  --aprs-finest <precise|1km|10km>
                        the finest position that may go out (default: 1km)
  --aprs-channel <name>
                        the Må:rse channel that APRS messages for the callsign
                        go into; text in it that starts with '@CALL ' goes to
                        that APRS station
  --aprs-kiss           also use the attached KISS TNC (--kiss, --kiss-tcp) as
                        an APRS port
  --satellite <driver>[:args]
                        satellite link: a slow, delayed link that is never
                        backbone and carries only priority traffic. Drivers:
                        sim:<key=value,...> (a test satellite), trillium (not
                        available yet)
  --bulletin-key <hex>  trust signed bulletins from this identity (128 hex
                        digits, printed by the sender's host at start-up; can
                        be repeated). Joins the #bulletin channel, where only
                        verified bulletins are shown
  --alert-root <hex>    accept alert issuer certificates signed by this root
                        key (128 hex digits; can be repeated)
  --issuer-key <file>   issue alerts with this key (kept apart from the node
                        identity; create one with --new-alert-key)
  --issuer-cert <file>  our issuer certificate, sent before our alerts
                        (from --sign-issuer-cert)
  --new-alert-key <file>
                        create an alert root or issuer key and exit
  --sign-issuer-cert <root key> <issuer hex> <name> <days> <out> [events] [max severity]
                        sign an issuer certificate with a root key and exit
  --radio-quiet         the radio (USB or Bluetooth) plays no tones for messages and alarms
  --no-browser          do not open the browser automatically
  --public-map          share this host's map data (its site, nodes with a
                        shared position, the radio links it hears) with
                        everyone at /api/public/map (for map pages)
  --map-url <url>       where the offline map of Denmark is downloaded from
                        (the address of its map-manifest.json; default: the
                        project's release on GitHub)
  --public-traffic      with --public-map, publish packet counts and recent
                        observations of verified announces
  --public-history-hours <n>
                        with --public-traffic, keep this many hours of public
                        traffic history so the website can step back (default 24, 0 = none)
  --wardriving-uploads  maarse-server: accept war driving uploads and publish
                        them as open data at /api/public/wardriving/ (default
                        off; deleting one's own data always works)
  --wardriving-limit-mb <n>
                        maarse-server: most room for war driving data in MB
                        (default 500); when it is full, uploads are refused
  --wardriving-delay-min <n>
                        maarse-server: minutes before others see an uploaded war
                        driving point (default 60); the sender sees it at once
  --wardriving-proxy <ip>
                        maarse-server: address of the reverse proxy in front of
                        the server; only from it is X-Forwarded-For believed,
                        for the war driving limits per client address
  --observe-to <peer@key>
                        report packet observations over an existing TCP peer
                        link (host:port@128-hex collector identity)
  --observe-allow <key> accept observations from this public identity
                        (128 hex digits, repeatable)
  --observe-open        also accept observations from nodes this collector has
                        seen announced; they are marked unverified and limited
  --no-observe          do not share anonymous statistics (by default what the
                        radio hears goes to the shared collector, nj01)
  --share-open-channels publish new text and activity from automatically
                        identified open channels (requires --public-map)
  --public-channel <name>
                        publish new text from this explicitly named channel (public or
                        #name, optionally @region; repeatable, needs --public-map)
  --allow-legacy-web-token
                        allow deprecated URL query keys during upgrades
  --trust-ingress       let the Home Assistant Supervisor (172.30.32.2) in without
                        the access key: for the Home Assistant add-on's side menu
  --require-key         ask for the access key from this machine too (for
                        phones and shared computers, where other programs
                        can reach 127.0.0.1)
  --no-lan-announce     do not tell the local network that this computer runs
                        Må:rse (a phone then cannot find it by itself)
  --service             run under a service manager (systemd, Task Scheduler):
                        implies --no-browser; a settings restart exits with
                        code 75 and leaves the restart to the supervisor
  --help                show this text

Example with two computers:
  computer A:  maarse-host
  computer B:  maarse-host --peer <A's IP>:4242
";

/// The routing role of a host: what it does with packets that are not its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostRole {
    /// Sends and receives its own messages and forwards nothing: nobody can depend on it.
    Client,
    /// Forwards for others.
    Repeater,
    /// Forwards for a few hops where no repeater is around, and carries what it cannot deliver (forest mode).
    Relay,
    /// A client while a repeater or anchor is in range; a relay when none has been heard for two minutes.
    Auto,
    /// Forwards, and splits long routes at the host, so a route may be 12 hops on each side of the backbone.
    Anchor,
}

impl HostRole {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "client" => Some(Self::Client),
            "repeater" => Some(Self::Repeater),
            "relay" => Some(Self::Relay),
            "auto" => Some(Self::Auto),
            "anchor" => Some(Self::Anchor),
            _ => None,
        }
    }

    pub fn router_role(self) -> maarse_core::Role {
        match self {
            Self::Client => maarse_core::Role::Client,
            Self::Repeater => maarse_core::Role::Repeater,
            Self::Relay => maarse_core::Role::Relay,
            // Auto starts as a client and switches by itself (see maarse_core::autorole).
            Self::Auto => maarse_core::Role::Client,
            Self::Anchor => maarse_core::Role::Anchor,
        }
    }
}

impl Config {
    /// The role this host routes with: the one chosen under Settings, else the default for its kind. A phone
    /// node is a client, because a phone comes and goes and nobody should depend on it; being a repeater or
    /// an anchor is an active choice. Every other host is an anchor, as before.
    pub fn host_role(&self) -> HostRole {
        self.role.unwrap_or(if self.repeater_role {
            HostRole::Repeater
        } else if phone_mode() {
            HostRole::Client
        } else {
            HostRole::Anchor
        })
    }
}

/// Are we maarse-server? Decided by the program's name, so one code base
/// gives two programs with their own defaults.
pub fn server_mode() -> bool {
    option_env!("CARGO_BIN_NAME") == Some("maarse-server") || SERVER_MODE.load(Ordering::Relaxed)
}

/// Server mode chosen at run time, for the library build (the Android app),
/// where there is no program name to go by.
static SERVER_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Is this the host inside the phone app? Set by the Android library; there is no program name to go by.
static PHONE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn phone_mode() -> bool {
    PHONE_MODE.load(Ordering::Relaxed)
}

/// Marks the host as the phone app's own node (library use).
pub fn set_phone_mode(on: bool) {
    PHONE_MODE.store(on, Ordering::Relaxed);
}

/// Runs the program as maarse-server instead of maarse-host (library use).
pub fn set_server_mode(on: bool) {
    SERVER_MODE.store(on, Ordering::Relaxed);
}

/// Default data folder for this program.
pub fn default_data_dir() -> PathBuf {
    PathBuf::from(if server_mode() { "maarse-server-data" } else { "maarse-data" })
}

/// `--send-every <hours>`: a quarter of an hour to 64 hours, in seconds.
fn parse_send_every(text: &str) -> Result<u32, String> {
    let hours: f64 = text.replace(',', ".").parse().map_err(|_| "--send-every: expected a number of hours")?;
    if !(0.25..=64.0).contains(&hours) {
        return Err("--send-every: from 0.25 to 64 hours".into());
    }
    Ok((hours * 3600.0).round() as u32)
}

pub fn parse_from(argv: Vec<String>) -> Result<Config, String> {
    let backbone = server_mode();
    let mut c = Config {
        data_dir: default_data_dir(),
        // The server's dashboard is reached from elsewhere, behind its login.
        http: Some("127.0.0.1:8080".parse().unwrap()),
        listen: Some("127.0.0.1:4242".parse().unwrap()),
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
        open_browser: true,
        require_key: backbone,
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
        max_file: maarse_hostrules::filebox::MAX_FILE_DEFAULT,
        filebox_per_recipient: 20 << 20,
        filebox_total: 200 << 20,
        postbox: None,
        public_addr: None,
        dht_seeds: Vec::new(),
        dht_private_endpoints: Vec::new(),
        seed_dns: Vec::new(),
        min_peers: if backbone { 6 } else { 0 },
        backbone,
        no_post_office: false,
        no_relay: false,
        mail_quota_mb: 200,
        sensor_history_mb: 0,
        mail_replica_ids: Vec::new(),
        no_pages: false,
        pages_burst_lora: maarse_hostrules::pages::BURST_LORA,
        pages_burst_net: maarse_hostrules::pages::BURST_NET,
        board_keep: maarse_hostrules::pagelock::BOARD_KEEP,
        board_every: maarse_hostrules::pagelock::BOARD_EVERY_S,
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
        meshcore_worker: SocketAddr::from(([127, 0, 0, 1], 5057)),
        mqtt: None,
        aprs: None,
        satellite: None,
        history_days: Some(90),
        tun: false,
        wintun: None,
        tun_lora: false,
        service: false,
        bulletin_keys: Vec::new(),
        alert_roots: Vec::new(),
        issuer_key: None,
        issuer_cert: None,
    };
    let mut mqtt_prefix = "maarse".to_string();
    let (mut mqtt_user, mut mqtt_pass) = (None, None);
    let (mut aprs_is, mut aprs_call, mut aprs_pass, mut aprs_filter, mut aprs_channel) = (None, None, None, String::new(), None);
    let (mut aprs_finest, mut aprs_kiss) = (maarse_core::appdata::Precision::Km1, false);
    let mut args = argv.into_iter();
    while let Some(a) = args.next() {
        // A value never starts with "--": "--peer --other" is a missing
        // value, not a peer called "--other".
        let mut val = |name: &str| match args.next() {
            Some(v) if !v.starts_with("--") => Ok(v),
            _ => Err(format!("{name} is missing a value")),
        };
        let addr = |v: String, name: &str| -> Result<Option<SocketAddr>, String> {
            if v == "off" {
                Ok(None)
            } else {
                v.parse()
                    .map(Some)
                    .map_err(|_| format!("{name}: invalid address '{v}'"))
            }
        };
        match a.as_str() {
            "--data" => c.data_dir = PathBuf::from(val("--data")?),
            "--http" => c.http = addr(val("--http")?, "--http")?,
            "--listen" => c.listen = addr(val("--listen")?, "--listen")?,
            "--peer" => c.peers.push(val("--peer")?),
            "--serial" => c.serial = Some(val("--serial")?),
            "--baud" => c.baud = val("--baud")?.parse().map_err(|_| "--baud: invalid number")?,
            "--serial-link" => c.serial_links.push(extra_links::parse_port_baud(&val("--serial-link")?, 115_200)?),
            "--kiss" => c.kiss.push(extra_links::parse_port_baud(&val("--kiss")?, 9600)?),
            "--kiss-tcp" => c.kiss_tcp.push(val("--kiss-tcp")?),
            "--kiss-txdelay" => c.kiss_opts.txdelay = Some(val("--kiss-txdelay")?.parse().map_err(|_| "--kiss-txdelay: expected 0-255")?),
            "--kiss-persist" => c.kiss_opts.persist = Some(val("--kiss-persist")?.parse().map_err(|_| "--kiss-persist: expected 0-255")?),
            "--kiss-slottime" => c.kiss_opts.slottime = Some(val("--kiss-slottime")?.parse().map_err(|_| "--kiss-slottime: expected 0-255")?),
            "--kiss-callsign" => {
                c.kiss_opts.callsign = Some(framing::Callsign::parse(&val("--kiss-callsign")?).map_err(|e| format!("--kiss-callsign: {e}"))?)
            }
            "--udp-listen" => c.udp_listen = addr(val("--udp-listen")?, "--udp-listen")?,
            "--udp-peer" => c.udp_peers.push(val("--udp-peer")?),
            "--udp-broadcast" => c.udp_broadcast = Some(val("--udp-broadcast")?.parse().map_err(|_| "--udp-broadcast: invalid port")?),
            "--no-browser" => c.open_browser = false,
            "--radio-quiet" => crate::links::RADIO_QUIET.store(true, std::sync::atomic::Ordering::Relaxed),
            "--require-key" => c.require_key = true,
            "--no-lan-announce" => c.no_lan_announce = true,
            "--allow-legacy-web-token" => c.allow_legacy_web_token = true,
            "--trust-ingress" => c.trust_ingress = true,
            "--public-map" => c.public_map = true,
            "--map-url" => {
                let u = val("--map-url")?;
                if !(u.starts_with("https://") || u.starts_with("http://")) {
                    return Err("--map-url: expected an http:// or https:// address of a map-manifest.json".to_string());
                }
                c.map_url = Some(u);
            }
            "--public-traffic" => c.public_traffic = true,
            "--public-history-hours" => {
                c.public_history_hours = val("--public-history-hours")?.parse().map_err(|_| "--public-history-hours: expected a number of hours (0 = none)")?;
            }
            "--wardriving-uploads" => c.wardriving_uploads = true,
            "--wardriving-limit-mb" => {
                c.wardriving_limit_mb = val("--wardriving-limit-mb")?.parse().map_err(|_| "--wardriving-limit-mb: expected a number of megabytes")?;
            }
            "--wardriving-delay-min" => {
                c.wardriving_delay_min = val("--wardriving-delay-min")?.parse().map_err(|_| "--wardriving-delay-min: expected a number of minutes (0 = at once)")?;
            }
            "--wardriving-proxy" => {
                c.wardriving_proxy = Some(val("--wardriving-proxy")?.parse().map_err(|_| "--wardriving-proxy: expected an IP address")?);
            }
            "--share-open-channels" => c.share_open_channels = true,
            "--observe-open" => c.observe_open = true,
            "--no-observe" => c.no_observe = true,
            "--observe-to" => c.observe_to = Some(observe::Target::parse(&val("--observe-to")?)?),
            "--observe-allow" => {
                let key = parse_identity(&val("--observe-allow")?)
                    .map_err(|_| "--observe-allow: expected a 128-hex public identity")?;
                if !c.observe_allow.contains(&key) {
                    c.observe_allow.push(key);
                }
            }
            "--public-channel" => {
                let channel = observe::PublicChannel::parse(&val("--public-channel")?)?;
                if !c.public_channels.contains(&channel) {
                    c.public_channels.push(channel);
                }
            }
            "--service" => {
                c.service = true;
                c.open_browser = false;
            }
            "--no-history" => c.history_days = None,
            "--history-days" => {
                let n: u32 = val("--history-days")?
                    .parse()
                    .map_err(|_| "--history-days: invalid number")?;
                c.history_days = Some(n.max(1));
            }
            "--public-addr" => c.public_addr = Some(val("--public-addr")?),
            "--bulletin-key" => c.bulletin_keys.push(parse_identity(&val("--bulletin-key")?)?),
            "--alert-root" => c.alert_roots.push(parse_identity(&val("--alert-root")?)?),
            "--issuer-key" => c.issuer_key = Some(PathBuf::from(val("--issuer-key")?)),
            "--issuer-cert" => c.issuer_cert = Some(PathBuf::from(val("--issuer-cert")?)),
            "--dht" => c.dht_seeds.push(val("--dht")?),
            "--dht-allow-private" => c.dht_private_endpoints.push(val("--dht-allow-private")?),
            "--seed-dns" => c.seed_dns.push(val("--seed-dns")?),
            "--no-post-office" => c.no_post_office = true,
            "--no-relay" => c.no_relay = true,
            "--modem-tcp" => c.modem_tcp.push(val("--modem-tcp")?),
            "--modem-ip" => {
                let v = val("--modem-ip")?;
                if !v.contains(':') {
                    return Err("--modem-ip: host:port, e.g. 192.168.1.50:4243".into());
                }
                c.modem_ips.push(v);
            }
            "--block" => {
                let v = val("--block")?;
                if guard::Net::parse(&v).is_none() && !(v.len() == 32 && v.chars().all(|c| c.is_ascii_hexdigit())) {
                    return Err(format!("--block: not an IP address, network (a.b.c.d/24) or node address: {v}"));
                }
                c.block.push(v);
            }
            "--modem-key" => {
                let k = val("--modem-key")?;
                if k.len() < 12 {
                    return Err("--modem-key: at least 12 characters".into());
                }
                c.modem_key = Some(k);
            }
            "--mail-replica-id" => {
                let value = val("--mail-replica-id")?;
                if value.len() != 32 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err("--mail-replica-id: the address must be 32 hex characters".into());
                }
                let bytes: Vec<_> = (0..32).step_by(2)
                    .map(|i| u8::from_str_radix(&value[i..i + 2], 16).unwrap())
                    .collect();
                let id = maarse_core::Address::from_slice(&bytes).unwrap();
                if id == maarse_core::Address::default() {
                    return Err("--mail-replica-id: the bootstrap placeholder cannot be a replica ID".into());
                }
                c.mail_replica_ids.push(id);
            }
            "--mail-quota-mb" => c.mail_quota_mb = val("--mail-quota-mb")?.parse().map_err(|_| "--mail-quota-mb: invalid number")?,
            "--sensor-history-mb" => {
                c.sensor_history_mb = val("--sensor-history-mb")?.parse().map_err(|_| "--sensor-history-mb: invalid number")?;
            }
            "--no-pages" => c.no_pages = true,
            "--no-previews" => c.no_previews = true,
            "--pages-burst-lora" => c.pages_burst_lora = val("--pages-burst-lora")?.parse().ok().filter(|n| (1..=100).contains(n)).ok_or("--pages-burst-lora: a number 1-100")?,
            "--pages-burst-net" => c.pages_burst_net = val("--pages-burst-net")?.parse().ok().filter(|n| (1..=1000).contains(n)).ok_or("--pages-burst-net: a number 1-1000")?,
            "--board-keep" => c.board_keep = val("--board-keep")?.parse().ok().filter(|n| (1..=1000).contains(n)).ok_or("--board-keep: a number 1-1000")?,
            "--board-every" => c.board_every = val("--board-every")?.parse().ok().filter(|n| *n <= 86400).ok_or("--board-every: seconds, 0-86400")?,
            "--min-peers" => c.min_peers = val("--min-peers")?.parse().map_err(|_| "--min-peers: invalid number")?,
            "--region" => c.regions.push(val("--region")?.trim().to_lowercase()),
            "--strict-region" => c.strict_region = true,
            "--repeater-role" => c.repeater_role = true,
            "--role" => c.role = Some(HostRole::parse(&val("--role")?).ok_or("--role: expected client, repeater, relay, anchor or auto")?),
            "--trunk" => {
                let v = val("--trunk")?;
                let (port, baud) = match v.rsplit_once(':') {
                    Some((p, b)) if b.chars().all(|c| c.is_ascii_digit()) && !b.is_empty() => (p.to_string(), b.parse().unwrap_or(115200)),
                    _ => (v, 115200),
                };
                c.trunks.push((port, baud));
            }
            "--no-bordercast" => c.no_bordercast = true,
            "--send-every" => c.send_every_s = Some(parse_send_every(&val("--send-every")?)?),
            "--meshcore-gateway" => {
                c.meshcore_gateway = Some(val("--meshcore-gateway")?.parse().map_err(|_| "invalid MeshCore gateway address")?);
            }
            "--meshcore-worker" => {
                c.meshcore_worker = val("--meshcore-worker")?.parse().map_err(|_| "invalid MeshCore worker address")?;
            }
            "--mqtt" => {
                c.mqtt = Some(mqtt::MqttConfig {
                    addr: val("--mqtt")?,
                    prefix: String::new(),
                    user: None,
                    pass: None,
                })
            }
            "--tun" => c.tun = true,
            "--tun-lora" => c.tun_lora = true,
            "--wintun" => {
                c.tun = true;
                c.wintun = Some(val("--wintun")?);
            }
            "--aprs-is" => aprs_is = Some(val("--aprs-is")?),
            "--aprs-call" => aprs_call = Some(framing::Callsign::parse(&val("--aprs-call")?).map_err(|e| format!("--aprs-call: {e}"))?),
            "--aprs-passcode" => {
                aprs_pass = Some(val("--aprs-passcode")?.trim().parse::<u16>().map_err(|_| "--aprs-passcode: expected a number (0-32767)")?)
            }
            "--aprs-filter" => aprs_filter = val("--aprs-filter")?,
            "--aprs-finest" => {
                aprs_finest = match val("--aprs-finest")?.as_str() {
                    "precise" => maarse_core::appdata::Precision::Precise,
                    "1km" => maarse_core::appdata::Precision::Km1,
                    "10km" => maarse_core::appdata::Precision::Km10,
                    _ => return Err("--aprs-finest: expected precise, 1km or 10km".into()),
                }
            }
            "--aprs-channel" => aprs_channel = Some(val("--aprs-channel")?),
            "--aprs-kiss" => aprs_kiss = true,
            "--satellite" => c.satellite = Some(val("--satellite")?),
            "--mqtt-prefix" => mqtt_prefix = val("--mqtt-prefix")?.trim_end_matches('/').to_string(),
            "--mqtt-user" => mqtt_user = Some(val("--mqtt-user")?),
            "--mqtt-pass" => mqtt_pass = Some(val("--mqtt-pass")?),
            "--public" => c.peers.extend(PUBLIC_PEERS.iter().map(|s| s.to_string())),
            "--max-file" => {
                let kb: u32 = val("--max-file")?
                    .parse()
                    .map_err(|_| "--max-file: invalid number")?;
                c.max_file = kb.saturating_mul(1024);
            }
            "--file-mailbox-mb" => {
                let mb: u64 = val("--file-mailbox-mb")?
                    .parse()
                    .map_err(|_| "--file-mailbox-mb: invalid number")?;
                c.filebox_total = mb << 20;
            }
            "--file-mailbox-recipient-mb" => {
                let mb: u64 = val("--file-mailbox-recipient-mb")?
                    .parse()
                    .map_err(|_| "--file-mailbox-recipient-mb: invalid number")?;
                c.filebox_per_recipient = mb << 20;
            }
            "--mailbox" => {
                let v = val("--mailbox")?;
                let b: Vec<u8> = (0..v.len())
                    .step_by(2)
                    .filter_map(|i| v.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
                    .collect();
                c.postbox = Some(
                    maarse_core::Address::from_slice(&b)
                        .filter(|_| v.len() == 32)
                        .ok_or("--mailbox: the address must be 32 hex characters")?,
                );
            }
            "--help" | "-h" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            other => return Err(format!("unknown option: {other} (try --help)")),
        }
    }
    if c.backbone {
        // A backbone has no browser to open and needs an address others can
        // reach, or it can neither be found nor relay.
        c.open_browser = false;
        if c.public_addr.is_none() {
            return Err("maarse-server needs --public-addr <host:port>: the address and port (default 4242) others reach it on".into());
        }
    }
    if let Some(m) = c.mqtt.as_mut() {
        m.prefix = mqtt_prefix;
        m.user = mqtt_user;
        m.pass = mqtt_pass;
    } else if mqtt_user.is_some() || mqtt_pass.is_some() {
        return Err("--mqtt-user/--mqtt-pass requires --mqtt".into());
    }
    if aprs_is.is_some() || aprs_kiss {
        let call = aprs_call.ok_or("--aprs-is and --aprs-kiss need --aprs-call <CALL[-SSID]>")?;
        if aprs_kiss && c.kiss.is_empty() && c.kiss_tcp.is_empty() {
            return Err("--aprs-kiss needs a KISS TNC (--kiss or --kiss-tcp)".into());
        }
        if aprs_kiss {
            c.kiss_opts.aprs = true;
            // The Må:rse packets on the same TNC identify with the same callsign.
            c.kiss_opts.callsign.get_or_insert_with(|| call.clone());
        }
        c.aprs = Some(aprs::AprsConfig {
            is_addr: aprs_is,
            call,
            passcode: aprs_pass,
            filter: aprs_filter,
            finest: aprs_finest,
            channel: aprs_channel.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()),
            kiss: aprs_kiss,
        });
    } else if aprs_call.is_some() || aprs_pass.is_some() || aprs_channel.is_some() {
        return Err("--aprs-call, --aprs-passcode and --aprs-channel need --aprs-is or --aprs-kiss".into());
    }
    if let Some(sp) = &c.satellite {
        satellite::parse(sp)?;
    }
    if c.public_traffic && !c.public_map {
        return Err("--public-traffic requires --public-map".to_string());
    }
    if !c.public_channels.is_empty() && !c.public_map {
        return Err("--public-channel requires --public-map".into());
    }
    if c.share_open_channels && !c.public_map {
        return Err("--share-open-channels requires --public-map".into());
    }
    if c.public_channels.len() > 8 || c.observe_allow.len() > 128 {
        return Err("At most 8 public channels and 128 observer identities can be configured".into());
    }
    // Sharing anonymous statistics is on unless the person turns it off: what this host's radio hears is reported to
    // the shared collector, nothing else (no own messages, no internet traffic, no text). A collector (maarse-server)
    // never reports to itself, and an explicit --observe-to wins.
    if !c.no_observe && !c.backbone && c.observe_to.is_none() {
        c.observe_to = Some(observe::Target::parse(observe::DEFAULT_COLLECTOR)?);
        c.observe_default = true;
    }
    Ok(c)
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    if r.is_err() {
        println!("Open {url} in your browser.");
    }
}

/// The command line given to [`run`]. In the Android app the process's own
/// arguments are the Java runtime's, so they cannot be read back from std.
static CLI: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

pub fn cli_args() -> Vec<String> {
    CLI.get().cloned().unwrap_or_else(|| std::env::args().skip(1).collect())
}

#[allow(dead_code)] // not used by the library build
fn main() {
    run(std::env::args().skip(1).collect());
}

/// The whole program with these arguments (without the program name). Never
/// returns: it runs the node until the process ends. Used by `main` and by
/// the Android app, which runs it in a process of its own.
pub fn run(cli: Vec<String>) {
    let _ = CLI.set(cli.clone());
    service::mark_start();
    // Settings from the web client (<data>/settings.txt) first, then the
    // command line, which therefore wins.
    if let Some(code) = alert_tools(&cli) {
        std::process::exit(code);
    }
    let first = cli.first().map(String::as_str);
    if server_mode() && matches!(first, Some("--set-admin-password" | "--set-admin-password-stdin")) {
        use std::io::Read;
        let dir = cli.iter().position(|a| a == "--data").and_then(|i| cli.get(i + 1)).map(PathBuf::from).unwrap_or_else(default_data_dir);
        let from_stdin = first == Some("--set-admin-password-stdin");
        let mut input = String::new();
        let pw = if from_stdin {
            match std::io::stdin().lock().take(4097).read_to_string(&mut input) {
                Ok(size) if size <= 4096 => input.strip_suffix("\n").unwrap_or(&input).trim_end_matches('\r'),
                _ => { eprintln!("Could not read the admin password from stdin"); std::process::exit(2); }
            }
        } else {
            cli.get(1).filter(|p| !p.starts_with("--")).map(String::as_str).unwrap_or("")
        };
        if pw.len() < 8 || pw.contains(['\r', '\n', '\0']) {
            eprintln!("The admin password must be a single line of at least 8 characters");
            std::process::exit(2);
        }
        match admin::set_password(&dir, pw) {
            Ok(()) => {
                let _ = std::fs::remove_file(dir.join("admin-password.txt"));
                println!("Admin password set in {}", dir.join("admin.hash").display());
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("Could not save the password: {e}");
                std::process::exit(1);
            }
        }
    }
    let data_dir = cli
        .iter()
        .position(|a| a == "--data")
        .and_then(|i| cli.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);
    let saved = match settings::to_args(&settings::load(&data_dir)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Warning: {e} – ignoring {}", settings::file(&data_dir).display());
            Vec::new()
        }
    };
    let mut all = saved.clone();
    all.extend(cli.iter().cloned());
    let parsed = match parse_from(all) {
        Ok(c) => Ok(c),
        Err(e) if !saved.is_empty() => {
            eprintln!("Warning: the settings could not be used ({e}); starting without them");
            parse_from(cli)
        }
        Err(e) => Err(e),
    };
    let mut cfg = match parsed {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(2);
        }
    };
    // DNS seeds: one name, several backbone nodes (as Bitcoin's DNS seeds).
    for name in cfg.seed_dns.clone() {
        let found = links::resolve_seeds(&name);
        if found.is_empty() {
            eprintln!("Warning: --seed-dns {name}: no addresses found");
        }
        for ep in found {
            if !cfg.peers.contains(&ep) && cfg.public_addr.as_deref() != Some(ep.as_str()) {
                cfg.peers.push(ep);
            }
        }
    }
    settings::SERVICE.store(cfg.service, std::sync::atomic::Ordering::Relaxed);
    if cfg.backbone {
        debug::enable();
        admin::load_sessions(&cfg.data_dir);
        match admin::ensure_password(&cfg.data_dir) {
            Ok(Some(_)) => println!("  Initial admin password is in {}", cfg.data_dir.join("admin-password.txt").display()),
            Ok(None) => {}
            Err(error) => {
                eprintln!("Could not initialise dashboard authentication: {error}. Use --set-admin-password-stdin with the same data directory.");
                std::process::exit(1);
            }
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    #[allow(unused_mut)]
    let mut node = match node::Node::new(&cfg) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("Startup error: {e}");
            std::process::exit(1);
        }
    };
    println!("{} v{}", if cfg.backbone { "Må:rse-server" } else { "Må:rse-host" }, crate::VERSION);
    settings::report(format!("  Address:  {}", node.address()), false);
    // A LoRa modem shows the address of the host it works for.
    let _ = links::HOST_ADDR.set(node.address().0);
    settings::report(format!("  Data:     {}", cfg.data_dir.display()), false);
    // The traffic journal (debug.rs): every host records, the clients choose whether to show it.
    debug::set_journal(&cfg.data_dir);
    let key: String = node.public_identity().to_bytes().iter().map(|b| format!("{b:02x}")).collect();
    settings::report(format!("  Bulletin key (for --bulletin-key on receivers): {key}"), false);
    if !cfg.bulletin_keys.is_empty() {
        settings::report(format!("  Bulletins: trusting {} key(s) on #bulletin", cfg.bulletin_keys.len()), false);
    }
    if !cfg.alert_roots.is_empty() {
        settings::report(format!("  Alerts: accepting certificates from {} root key(s)", cfg.alert_roots.len()), false);
    }
    if let Some(p) = node.issuer_public() {
        let hex: String = p.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
        settings::report(format!("  Alert issuer key: {hex}"), false);
    }

    guard::init(&cfg.data_dir, &cfg.block);
    fwupdate::open(&cfg.data_dir);
    // A fast update of a node on the mesh is started with a remote command of this host's.
    {
        let tx = std::sync::Mutex::new(tx.clone());
        fwupdate::set_remote(std::sync::Arc::new(move |dest, what| {
            let sent = match what {
                fwupdate::Remote::Command(frame) => {
                    let command = maarse_core::companion::Command::Remote { req: 0, dest, frame: maarse_core::companion::text(&frame) };
                    // No client has this ID: the answers to the command itself go nowhere.
                    In::ClientFrame { id: ClientId::MAX, frame: command.encode()[2..].to_vec() }
                }
                fwupdate::Remote::Restarting => In::NodeRestarting { node: dest },
            };
            tx.lock().is_ok_and(|tx| tx.send(sent).is_ok())
        }));
    }
    map::configure(&cfg.data_dir, cfg.map_url.as_deref());
    // Wi-Fi modems must prove the key; a server takes none without one.
    links::set_modem_auth(cfg.backbone, cfg.modem_key.as_deref().map(|k| maarse_core::modemauth::key(k.as_bytes())));
    if let Some(addr) = cfg.listen {
        match links::spawn_tcp_listener(addr, tx.clone()) {
            Ok(()) => settings::report(format!("  Backbone: listening on {addr}"), false),
            Err(e) => settings::report(format!("  Backbone: could not listen on {addr}: {e}"), true),
        }
    }
    for p in &cfg.peers {
        settings::report(format!("  Backbone: connecting to {p}"), false);
        links::spawn_tcp_peer(p.clone(), tx.clone());
    }
    for m in &cfg.modem_tcp {
        settings::report(format!("  LoRa modem: {m} (byte stream, e.g. the app's Bluetooth bridge)"), false);
        let key = std::fs::read_to_string(cfg.data_dir.join("modem-tcp-key.txt")).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        links::spawn_modem_tcp(m.clone(), key, tx.clone());
    }
    for m in &cfg.modem_ips {
        settings::report(format!("  Wi-Fi modem: connecting to {m}"), false);
        links::spawn_modem_dial(m.clone(), tx.clone());
    }
    if let Some(port) = &cfg.serial {
        settings::report(format!("  Serial:   {port} @ {} baud (modem mode)", cfg.baud), false);
        links::spawn_serial(port.clone(), cfg.baud, tx.clone());
    }
    for (port, baud) in &cfg.trunks {
        settings::report(format!("  Trunk:    {port} @ {baud} baud (LoRa modem, backup only)"), false);
        links::spawn_serial_named(port.clone(), *baud, format!("trunk {port}"), tx.clone());
    }
    for (port, baud) in &cfg.serial_links {
        let class = if *baud >= extra_links::FAST_SERIAL_BAUD { "backbone" } else { "slow link" };
        settings::report(format!("  Serial link: {port} @ {baud} baud ({class})"), false);
        extra_links::spawn_serial_link(port.clone(), *baud, tx.clone());
    }
    for (port, baud) in &cfg.kiss {
        settings::report(format!("  KISS TNC: {port} @ {baud} baud"), false);
        extra_links::spawn_kiss(port.clone(), *baud, cfg.kiss_opts.clone(), tx.clone());
    }
    for addr in &cfg.kiss_tcp {
        settings::report(format!("  KISS TNC: tcp {addr}"), false);
        extra_links::spawn_kiss_tcp(addr.clone(), cfg.kiss_opts.clone(), tx.clone());
    }
    let udp_target = |a: &String| extra_links::UdpTarget { name: format!("udp {a}"), addr: a.clone() };
    if let Some(port) = cfg.udp_broadcast {
        let bind: SocketAddr = ([0, 0, 0, 0], port).into();
        let target = extra_links::UdpTarget { name: format!("udp broadcast {port}"), addr: format!("255.255.255.255:{port}") };
        // The peers ride on the broadcast socket unless --udp-listen gives them their own.
        let mut targets = vec![target];
        if cfg.udp_listen.is_none() {
            targets.extend(cfg.udp_peers.iter().map(udp_target));
        }
        match extra_links::spawn_udp(bind, true, targets, tx.clone()) {
            Ok(()) => settings::report(format!("  UDP:      LAN broadcast on port {port}"), false),
            Err(e) => settings::report(format!("  UDP:      could not use port {port}: {e}"), true),
        }
    }
    if cfg.udp_listen.is_some() || (cfg.udp_broadcast.is_none() && !cfg.udp_peers.is_empty()) {
        let bind = cfg.udp_listen.unwrap_or_else(|| ([0, 0, 0, 0], 0).into());
        match extra_links::spawn_udp(bind, false, cfg.udp_peers.iter().map(udp_target).collect(), tx.clone()) {
            Ok(()) => settings::report(format!("  UDP:      {bind}, {} peer(s)", cfg.udp_peers.len()), false),
            Err(e) => settings::report(format!("  UDP:      could not bind {bind}: {e}"), true),
        }
    }
    if let Some(sp) = &cfg.satellite {
        match satellite::spawn(sp, tx.clone()) {
            Ok(()) => settings::report(format!("  Satellite: {sp} (slow link, never backbone, priority traffic only)"), false),
            Err(e) => settings::report(format!("  Satellite: {e}"), true),
        }
    }
    if let Some(a) = &cfg.aprs {
        let ports = [a.is_addr.as_deref().map(|s| format!("APRS-IS {s}")), a.kiss.then(|| "KISS TNC".to_string())];
        let ports: Vec<String> = ports.into_iter().flatten().collect();
        let mode = if a.passcode.is_some() || a.kiss { "send and receive" } else { "receive only" };
        settings::report(format!("  APRS:     {} as {} ({mode}, positions no finer than {})", ports.join(" + "), maarse_hostrules::aprs::call_text(&a.call), match a.finest { maarse_core::appdata::Precision::Precise => "exact", maarse_core::appdata::Precision::Km10 => "10 km", _ => "1 km" }), false);
    }
    if let Some(m) = &cfg.mqtt {
        settings::report(format!("  MQTT:     {} (topics under {}/)", m.addr, m.prefix), false);
    }
    #[cfg(not(target_os = "android"))]
    if let Some(address) = cfg.meshcore_gateway {
        if let Err(err) = meshcore_gateway::spawn(address, cfg.meshcore_worker, &cfg.data_dir) {
            eprintln!("MeshCore gateway: {err}");
            std::process::exit(2);
        }
        settings::report(format!("  MeshCore gateway: {address}; radio worker: {}", cfg.meshcore_worker), false);
    }
    web::REQUIRE_KEY.store(cfg.require_key, std::sync::atomic::Ordering::Relaxed);
    web::TRUST_INGRESS.store(cfg.trust_ingress, std::sync::atomic::Ordering::Relaxed);
    web::ALLOW_LEGACY_WEB_TOKEN.store(cfg.allow_legacy_web_token, std::sync::atomic::Ordering::Relaxed);
    web::PUBLIC_MAP.store(cfg.public_map, std::sync::atomic::Ordering::Relaxed);
    web::PUBLIC_TRAFFIC.store(cfg.public_traffic, std::sync::atomic::Ordering::Relaxed);
    observe::enable_public_feed(
        cfg.public_map && (cfg.public_traffic || cfg.share_open_channels || !cfg.observe_allow.is_empty() || !cfg.public_channels.is_empty()),
        cfg.share_open_channels,
        &cfg.public_channels,
    );
    public_history::init(&cfg.data_dir, if cfg.public_map && cfg.public_traffic { cfg.public_history_hours } else { 0 });
    // Opened also when uploads are off: contributors can always delete their data.
    if server_mode() {
        match wardriving::api::init(&cfg.data_dir, cfg.wardriving_uploads, cfg.wardriving_limit_mb, cfg.wardriving_proxy, cfg.wardriving_delay_min) {
            Ok(()) if cfg.wardriving_uploads => {
                settings::report(format!("  War driving: accepting uploads, at most {} MB", cfg.wardriving_limit_mb), false);
            }
            Ok(()) => {}
            Err(e) => settings::report(format!("  War driving: could not read the data: {e}"), true),
        }
    }
    if let Some(addr) = cfg.http {
        let token = web::access_token(&cfg.data_dir);
        match web::spawn(addr, token.clone(), cfg.data_dir.clone(), tx.clone()) {
            Ok(()) => {
                let url = format!("http://{addr}/");
                if cfg.backbone {
                    settings::report(format!("  Dashboard: {url} (admin login)"), false);
                } else {
                    settings::report(format!("  Web client: {url}"), false);
                }
                if !addr.ip().is_loopback() && !cfg.backbone && !cfg.no_lan_announce {
                    match lan_announce::start(addr) {
                        Ok(()) => settings::report(format!("  Announcing {} on the local network (phones can find it)", lan_announce::computer_name()), false),
                        Err(e) => settings::report(format!("  Could not announce on the local network: {e}"), true),
                    }
                }
                if !addr.ip().is_loopback() || cfg.require_key {
                    println!("  Access key file: {}", cfg.data_dir.join("access-key.txt").display());
                }
                if cfg.open_browser && !settings::restarted() {
                    let launch_url = if cfg.require_key && !cfg.backbone {
                        format!("{url}#token={token}")
                    } else {
                        url
                    };
                    open_browser(&launch_url);
                }
            }
            Err(e) => settings::report(format!("  Web client: could not start on {addr}: {e}"), true),
        }
    }
    #[cfg(feature = "tun")]
    settings::report(format!(
        "  IP:       {} (IP-tunnel{})",
        tunnel::ip_text(&node.my_ip()),
        if cfg.tun_lora { ", also over LoRa" } else { ", only over TCP" }
    ), false);
    if cfg.tun {
        #[cfg(feature = "tun")]
        match tunnel::spawn(node.my_ip(), cfg.wintun.clone(), tx.clone()) {
            Ok(t) => {
                node.set_tun(t);
                settings::TUN_UP.store(true, std::sync::atomic::Ordering::Relaxed);
                settings::report("  TUN:      adapter 'maarse' created (fd00::/8)", false);
            }
            Err(e) => settings::report(format!("  TUN:      could not create the adapter ({e}); requires administrator/root and wintun.dll on Windows"), true),
        }
        #[cfg(not(feature = "tun"))]
        settings::report("  TUN:      built without the 'tun' feature (cargo build --features tun)", true);
    }
    println!("Press Ctrl+C to stop.\n");
    if let Some(ep) = &cfg.public_addr {
        settings::report(format!("  DHT:      public as {ep}"), false);
    }
    node.run(rx, tx);
}

#[cfg(test)]
mod service_tests {
    #[test]
    fn a_missing_value_is_not_the_next_flag() {
        assert!(crate::parse_from(vec!["--peer".into(), "--no-relay".into()]).is_err());
        assert!(crate::parse_from(vec!["--peer".into(), "a.example:4242".into(), "--no-relay".into()]).is_ok());
    }

    #[test]
    fn service_flag_implies_no_browser() {
        let c = crate::parse_from(vec!["--service".into()]).unwrap();
        assert!(c.service);
        assert!(!c.open_browser);
        let d = crate::parse_from(Vec::new()).unwrap();
        assert!(!d.service && d.open_browser);
    }
}

#[cfg(test)]
mod send_every_tests {
    use super::*;

    #[test]
    fn send_every_takes_hours() {
        assert_eq!(parse_send_every("6"), Ok(21_600));
        assert_eq!(parse_send_every("0,25"), Ok(900));
        assert!(parse_send_every("0").is_err());
        assert!(parse_send_every("100").is_err());
        assert!(parse_send_every("often").is_err());
    }
}
