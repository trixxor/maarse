//! Packet observations over an existing backbone link and the public site feed.

use maarse_core::packet::PacketType;
use maarse_core::{Address, MAX_PACKET, MAX_PATH, Packet};
use maarse_crypto::{
    Identity, PublicIdentity, channel_address, hashtag_key, public_channel_key, seal,
};
use rand_core::{OsRng, RngCore};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const PREFIX: &[u8] = b"\xffOB";
pub const CHANNEL_PREFIX: &[u8] = b"\xffOC";
pub const FLUSH: Duration = Duration::from_millis(250);
const CONTEXT: &[u8] = b"OBS2";
/// context 4, session 8, sequence 4, time 8, flags 1 (bit 0: the reporter is a fixed node, a repeater).
const HEADER: usize = CONTEXT.len() + 8 + 4 + 8 + 1;
/// Fixed part of a row: packet id 8, age 2, type 1, hops 1, flags 1, SNR 1.
/// The path (repeater ids, 2 bytes each) follows; its length is in the high
/// four bits of the flags byte.
const ROW: usize = 14;
/// Room for rows in one report.
const ROOM: usize = MAX_PACKET - PREFIX.len() - seal::DM_OVERHEAD - HEADER;
/// Most rows that fit (rows without a path), also the queue limit.
const BATCH: usize = ROOM / ROW;
const MAX_AGE_MS: u64 = 30_000;
const PUBLIC_PACKET_AGE_MS: u64 = 120_000;
const PUBLIC_CHANNEL_AGE_MS: u64 = 24 * 60 * 60 * 1000;
const KEEP_OBSERVATIONS: usize = 4096;
const KEEP_MESSAGES: usize = 200;
const MAX_DAY_PACKETS: usize = 500_000;
const DAY_MS: u64 = 86_400_000;
/// Rows accepted per minute from one reporter that is not on the allowed list.
const UNLISTED_ROWS_PER_MINUTE: u32 = 2400;

/// The collector that hosts share anonymous statistics with unless the person turns it off (nj01).
pub const DEFAULT_COLLECTOR: &str = "nj01.dk.eu.maarse.dk:4242@2261e9e8cb9b2ba4165b08d4f878b3aa4d05c275493119b1e75f9d9b7c6ae4fa06d2375e7eb1c1a5c5bb64b5bbc4def1ac34cd079af96e1f20dd49d6d45d3909";

/// How far the address of the observer is trusted and shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trust {
    /// This host's own observations, or a reporter on the allowed list: shown as is.
    Verified,
    /// A reporter that is not on the list but says it is a fixed node (a repeater): shown as is, marked unverified.
    Fixed,
    /// Any other reporter, usually a phone or a laptop that moves: its address is replaced by a hash that changes
    /// every day, so it cannot be followed from one day to the next.
    Unlisted,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static GROUP_SALT: LazyLock<[u8; 32]> = LazyLock::new(|| {
    let mut salt = [0; 32];
    OsRng.fill_bytes(&mut salt);
    salt
});
static FEED: Mutex<Feed> = Mutex::new(Feed {
    sequence: 0,
    observations: VecDeque::new(),
    messages: VecDeque::new(),
    channels: Vec::new(),
    radio_day: None,
});

pub fn enable_public_feed(enabled: bool, auto_channels: bool, channels: &[PublicChannel]) {
    let mut feed = FEED.lock().unwrap_or_else(|err| err.into_inner());
    feed.channels = channels
        .iter()
        .map(|channel| channel.name.clone())
        .collect();
    if auto_channels && !feed.channels.iter().any(|name| name == "public") {
        feed.channels.insert(0, "public".into());
    }
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn public_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

#[derive(Clone, Debug)]
pub struct Target {
    pub link: String,
    identity: PublicIdentity,
}

impl Target {
    pub fn parse(value: &str) -> Result<Self, String> {
        let Some((peer, key)) = value.rsplit_once('@') else {
            return Err("--observe-to expects host:port@128-hex collector identity".into());
        };
        if !peer.rsplit_once(':').is_some_and(|(host, port)| {
            !host.is_empty()
                && !host.contains(char::is_whitespace)
                && port.parse::<u16>().is_ok_and(|port| port > 0)
        }) {
            return Err("--observe-to requires the host:port of an existing TCP peer".into());
        }
        let identity = crate::parse_identity(key)
            .map_err(|_| "--observe-to requires a 128-hex collector identity")?;
        Ok(Self {
            link: format!("tcp out {peer}"),
            identity,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicChannel {
    pub name: String,
    pub address: Address,
    region: u16,
    key: [u8; 32],
}

impl PublicChannel {
    pub fn parse(value: &str) -> Result<Self, String> {
        fn valid(name: &str) -> bool {
            !name.is_empty() && !name.contains('@') && !name.chars().any(char::is_control)
        }
        let invalid = || {
            "--public-channel expects public or #name, optionally followed by @region".to_string()
        };
        let value = value.trim().to_lowercase();
        let (name, region) = maarse_core::region::split_channel(&value);
        if value.len() > maarse_core::companion::MAX_TEXT || (value.contains('@') && !valid(region)) {
            return Err(invalid());
        }
        let (name, key) = match name {
            "public" | "#public" => ("public", public_channel_key()),
            name if name.starts_with('#') && name != "#bulletin" && valid(&name[1..]) => {
                (name, hashtag_key(name))
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            name: if region.is_empty() {
                name.to_string()
            } else {
                format!("{name}@{region}")
            },
            address: channel_address(&key),
            region: maarse_core::region::region_id(region),
            key,
        })
    }

    pub fn from_frame(frame: &[u8]) -> Option<Self> {
        let name = std::str::from_utf8(frame.strip_prefix(CHANNEL_PREFIX)?).ok()?;
        Self::parse(name).ok()
    }

    pub fn frame(&self) -> Vec<u8> {
        [CHANNEL_PREFIX, self.name.as_bytes()].concat()
    }

    pub fn route(&self) -> (Address, u16) {
        (self.address, self.region)
    }

    pub fn is_for(&self, header: &maarse_core::Header) -> bool {
        header.ptype == PacketType::Channel
            && header.path.is_none()
            && self.route() == (header.dest, header.region)
    }

    pub fn from_local(name: &str, key: &[u8; 32], header: &maarse_core::Header) -> Option<Self> {
        let channel = Self::parse(name).ok()?;
        (channel.key == *key && channel.is_for(header)).then_some(channel)
    }

    pub fn builtin(header: &maarse_core::Header) -> Option<Self> {
        let key = public_channel_key();
        let address = channel_address(&key);
        if header.ptype != PacketType::Channel || header.path.is_some() || header.dest != address {
            return None;
        }
        let region = header.region;
        let name = if region == 0 { "public".into() } else { format!("public@0x{region:04x}") };
        Some(Self { name, address, region, key })
    }

    /// Only a matching deterministic open key may decrypt a web message.
    pub fn record(&self, packet: &Packet<'_>) -> bool {
        if !self.is_for(&packet.header) {
            return false;
        }
        let mut text = [0; MAX_PACKET];
        let Ok((sender, len)) = seal::open_channel(&self.key, packet.payload, &mut text) else {
            return false;
        };
        let Ok(text) = std::str::from_utf8(&text[..len]) else {
            return false;
        };
        if text.trim().is_empty() {
            return false;
        }
        let pid = packet_id(packet);
        let time = now_ms();
        let mut feed = FEED.lock().unwrap_or_else(|err| err.into_inner());
        if feed
            .messages
            .iter()
            .any(|m| m.pid == pid && m.region == self.region)
        {
            return true;
        }
        if feed.messages.len() >= KEEP_MESSAGES {
            feed.messages.pop_front();
        }
        feed.messages.push_back(ChannelMessage {
            pid,
            region: self.region,
            time,
            channel: self.name.clone(),
            sender: crate::debug::hex(&sender.0[..4]),
            text: text.to_string(),
            packet: None,
        });
        crate::public_history::message(time, &self.name, &crate::debug::hex(&sender.0[..4]), text);
        true
    }
}

#[derive(Clone, Copy)]
pub struct Sample {
    pid: u64,
    time: u64,
    kind: PacketType,
    hops: u8,
    transport: u8,
    tx: bool,
    snr: Option<i8>,
    subject: Option<Address>,
    /// The path field of the packet: for routed packets the source route, for
    /// a route search the repeaters it has passed. Floods have none.
    path: [u16; MAX_PATH],
    path_len: u8,
}

fn packet_id(packet: &Packet<'_>) -> u64 {
    maarse_core::dedup::packet_id(packet.header.ptype, &packet.header.dest, packet.payload)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Sample {
    pub fn new(packet: &Packet<'_>, transport: &str, tx: bool, snr: Option<i8>) -> Self {
        let mut path = [0u16; MAX_PATH];
        let mut path_len = 0u8;
        for (slot, id) in path.iter_mut().zip(packet.header.path.iter().flatten()) {
            *slot = *id;
            path_len += 1;
        }
        let transport = match transport {
            "trunk" => 1,
            "backbone" => 2,
            _ => 0,
        };
        Self {
            pid: packet_id(packet),
            time: now_ms(),
            kind: packet.header.ptype,
            hops: packet.header.hops,
            transport,
            tx,
            snr: snr.filter(|_| transport != 2 && !tx),
            subject: None,
            path,
            path_len,
        }
    }

    fn path(&self) -> &[u16] {
        &self.path[..self.path_len as usize]
    }

    fn row_len(&self) -> usize {
        ROW + 2 * self.path_len as usize
    }
}

pub struct Observers {
    pub target: Option<Target>,
    allowed: HashMap<Address, PublicIdentity>,
    pending: VecDeque<Sample>,
    /// `--observe-open`: also take reports from nodes that are not on the allowed list (marked unverified).
    open: bool,
    /// This host is a fixed node (a repeater); said in every report so the collector may show its address.
    fixed: bool,
    /// Report only what the radio heard (no own sends, no internet traffic): what the default sharing sends.
    radio_only: bool,
    /// Rows taken from each unlisted reporter in the current minute: (minute, rows).
    budget: HashMap<Address, (u64, u32)>,
    session: u64,
    sequence: u32,
    seen: HashMap<(Address, u64), (u32, u64)>,
}

impl Observers {
    pub fn new(target: Option<Target>, allowed: &[PublicIdentity], open: bool, fixed: bool, radio_only: bool) -> Self {
        Self {
            target,
            open,
            fixed,
            radio_only,
            budget: HashMap::new(),
            allowed: allowed.iter().map(|key| (key.address(), *key)).collect(),
            pending: VecDeque::new(),
            session: OsRng.next_u64(),
            sequence: 0,
            seen: HashMap::new(),
        }
    }

    pub fn collecting(&self) -> bool {
        !self.allowed.is_empty() || self.open
    }
    pub fn enabled(&self) -> bool {
        self.target.is_some() || self.collecting()
    }

    pub fn record(&mut self, observer: Address, sample: Sample, publish_locally: bool) {
        if publish_locally {
            publish(observer, sample, Trust::Verified);
        }
        if self.target.is_some() && !(self.radio_only && (sample.tx || sample.transport == 2)) {
            if self.pending.len() >= BATCH * 2 {
                self.pending.pop_front();
            }
            self.pending.push_back(sample);
        }
    }

    pub fn publish_announce(&self, observer: Address, mut sample: Sample, subject: Option<Address>) {
        sample.subject = subject;
        if let Some(addr) = subject {
            crate::public_history::announce(&crate::debug::hex(&addr.0));
        }
        publish(observer, sample, Trust::Verified);
    }

    pub fn report(&mut self, me: &Identity) -> Option<Vec<u8>> {
        let target = self.target.as_ref()?;
        let time = now_ms();
        self.pending
            .retain(|sample| time.saturating_sub(sample.time) <= 2000 && sample.time <= time);
        if self.pending.is_empty() {
            return None;
        }
        self.sequence = self.sequence.wrapping_add(1);
        let mut body = Vec::with_capacity(HEADER + ROOM);
        body.extend_from_slice(CONTEXT);
        body.extend_from_slice(&self.session.to_le_bytes());
        body.extend_from_slice(&self.sequence.to_le_bytes());
        body.extend_from_slice(&time.to_le_bytes());
        body.push(self.fixed as u8);
        while let Some(sample) = self.pending.front() {
            if body.len() - HEADER + sample.row_len() > ROOM {
                break;
            }
            let Some(sample) = self.pending.pop_front() else { break };
            body.extend_from_slice(&sample.pid.to_le_bytes());
            body.extend_from_slice(&((time - sample.time) as u16).to_le_bytes());
            body.push(sample.kind as u8);
            body.push(sample.hops);
            body.push(
                sample.transport
                    | ((sample.tx as u8) << 2)
                    | ((sample.snr.is_some() as u8) << 3)
                    | (sample.path_len << 4),
            );
            body.push(sample.snr.unwrap_or_default() as u8);
            for id in sample.path() {
                body.extend_from_slice(&id.to_be_bytes());
            }
        }
        let mut report = vec![0; PREFIX.len() + body.len() + seal::DM_OVERHEAD];
        report[..PREFIX.len()].copy_from_slice(PREFIX);
        seal::seal_direct(
            me,
            &target.identity,
            &mut OsRng,
            &body,
            &mut report[PREFIX.len()..],
        )
        .ok()?;
        Some(report)
    }

    /// `known`: the identities this host has seen announced, for reporters that are not on the allowed list.
    pub fn receive(&mut self, me: &Identity, report: &[u8], known: &HashMap<Address, PublicIdentity>) {
        if !self.collecting() || report.len() > MAX_PACKET {
            return;
        }
        let Some(encrypted) = report.strip_prefix(PREFIX) else {
            return;
        };
        let mut plain = [0; MAX_PACKET];
        let Ok((observer, len)) = seal::open_direct(
            me,
            encrypted,
            |id| self.allowed.get(id).copied().or_else(|| if self.open { known.get(id).copied() } else { None }),
            &mut plain,
        ) else {
            return;
        };
        let Some((session, seq, time, fixed, samples)) = decode(&plain[..len]) else {
            return;
        };
        let now = now_ms();
        if time.abs_diff(now) > MAX_AGE_MS {
            return;
        }
        self.seen
            .retain(|_, (_, time)| now.saturating_sub(*time) <= MAX_AGE_MS * 2);
        let key = (observer, session);
        if self.seen.get(&key).is_some_and(|(last, _)| seq <= *last)
            || (!self.seen.contains_key(&key) && self.seen.len() >= 256)
        {
            return;
        }
        self.seen.insert(key, (seq, now));
        let listed = self.allowed.contains_key(&observer);
        let mut samples = samples;
        if !listed {
            // A reporter we do not vouch for gets a budget, so it cannot flood the feed.
            let minute = now / 60_000;
            let slot = self.budget.entry(observer).or_insert((minute, 0));
            if slot.0 != minute {
                *slot = (minute, 0);
            }
            let room = UNLISTED_ROWS_PER_MINUTE.saturating_sub(slot.1) as usize;
            samples.truncate(room);
            slot.1 += samples.len() as u32;
            if self.budget.len() > 1024 {
                self.budget.retain(|_, (m, _)| *m == minute);
            }
        }
        let trust = if listed { Trust::Verified } else if fixed { Trust::Fixed } else { Trust::Unlisted };
        for sample in samples {
            publish(observer, sample, trust);
        }
    }
}

fn decode(plain: &[u8]) -> Option<(u64, u32, u64, bool, Vec<Sample>)> {
    if !plain.starts_with(CONTEXT) || plain.len() < HEADER + ROW || plain.len() > HEADER + ROOM {
        return None;
    }
    let session = u64::from_le_bytes(plain[4..12].try_into().ok()?);
    let seq = u32::from_le_bytes(plain[12..16].try_into().ok()?);
    let time = u64::from_le_bytes(plain[16..24].try_into().ok()?);
    let fixed = plain[24] & 1 != 0;
    let mut rest = &plain[HEADER..];
    let mut samples = Vec::new();
    while !rest.is_empty() {
        let row = rest.get(..ROW)?;
        let flags = row[12];
        let transport = flags & 3;
        let tx = flags & 4 != 0;
        let snr = (flags & 8 != 0).then_some(row[13] as i8);
        let age = u16::from_le_bytes(row[8..10].try_into().ok()?) as u64;
        let path_len = (flags >> 4) as usize;
        if path_len > MAX_PATH
            || transport > 2
            || (snr.is_some() && (tx || transport == 2))
            || age > 2000
        {
            return None;
        }
        let path_bytes = rest.get(ROW..ROW + 2 * path_len)?;
        let mut path = [0u16; MAX_PATH];
        for (slot, id) in path.iter_mut().zip(path_bytes.chunks_exact(2)) {
            *slot = u16::from_be_bytes([id[0], id[1]]);
        }
        rest = &rest[ROW + 2 * path_len..];
        samples.push(Sample {
            pid: u64::from_le_bytes(row[..8].try_into().ok()?),
            time: time.checked_sub(age)?,
            kind: PacketType::try_from(row[10]).ok()?,
            hops: row[11],
            transport,
            tx,
            snr,
            subject: None,
            path,
            path_len: path_len as u8,
        });
    }
    Some((session, seq, time, fixed, samples))
}

struct Feed {
    sequence: u64,
    observations: VecDeque<Observation>,
    messages: VecDeque<ChannelMessage>,
    channels: Vec<String>,
    radio_day: Option<RadioDay>,
}

struct RadioDay {
    utc_day: u64,
    packets: HashSet<u64>,
    sites: HashSet<Address>,
    observations: u64,
    capped: bool,
}

impl RadioDay {
    fn new(utc_day: u64) -> Self {
        Self {
            utc_day,
            packets: HashSet::new(),
            sites: HashSet::new(),
            observations: 0,
            capped: false,
        }
    }

    fn add(&mut self, observer: Address, pid: u64) {
        self.observations += 1;
        self.sites.insert(observer);
        if self.packets.len() < MAX_DAY_PACKETS {
            self.packets.insert(pid);
        } else if !self.capped && !self.packets.contains(&pid) {
            self.capped = true;
        }
    }
}

#[derive(Clone, Serialize)]
struct Observation {
    #[serde(skip)]
    pid: u64,
    id: u64,
    observer: String,
    /// False when the reporter is not on this collector's allowed list: its numbers are its own word.
    verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    time: u64,
    kind: String,
    transport: &'static str,
    direction: &'static str,
    hops: u8,
    snr: Option<i8>,
    /// Repeater ids (first two bytes of their addresses, 4 hex digits each).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    path: Vec<String>,
}

#[derive(Clone, Serialize)]
struct ChannelMessage {
    #[serde(skip)]
    pid: u64,
    #[serde(skip)]
    region: u16,
    time: u64,
    channel: String,
    sender: String,
    text: String,
    /// The packet group the message came in (`packets[].id`), set when the
    /// feed is published.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    packet: Option<String>,
}

fn group_id(pid: u64) -> String {
    let digest = Sha256::new()
        .chain_update(*GROUP_SALT)
        .chain_update(pid.to_le_bytes())
        .finalize();
    crate::debug::hex(&digest[..12])
}

/// The address shown for an observer: as is when trusted, else a hash that changes every UTC day.
fn observer_label(observer: Address, trust: Trust, day: u64) -> String {
    if trust != Trust::Unlisted {
        return crate::debug::hex(&observer.0);
    }
    let digest = Sha256::new()
        .chain_update(b"maarse/observer-day/v1")
        .chain_update(day.to_le_bytes())
        .chain_update(observer.0)
        .finalize();
    crate::debug::hex(&digest[..16])
}

fn publish(observer: Address, sample: Sample, trust: Trust) {
    let mut feed = FEED.lock().unwrap_or_else(|err| err.into_inner());
    if sample.transport != 2 && !sample.tx {
        let day = now_ms() / DAY_MS;
        if feed
            .radio_day
            .as_ref()
            .is_none_or(|stats| stats.utc_day != day)
        {
            feed.radio_day = Some(RadioDay::new(day));
        }
        if sample.time / DAY_MS == day
            && let Some(stats) = feed.radio_day.as_mut()
        {
            stats.add(observer, sample.pid);
        }
    }
    if feed.observations.len() >= KEEP_OBSERVATIONS {
        feed.observations.pop_front();
    }
    feed.sequence += 1;
    let id = feed.sequence;
    feed.observations.push_back(Observation {
        pid: sample.pid,
        id,
        observer: observer_label(observer, trust, now_ms() / DAY_MS),
        verified: trust == Trust::Verified,
        subject: sample.subject.map(|address| crate::debug::hex(&address.0)),
        time: sample.time,
        kind: format!("{:?}", sample.kind),
        hops: sample.hops,
        snr: sample.snr,
        transport: ["radio", "trunk", "backbone"][sample.transport as usize],
        direction: if sample.tx { "tx" } else { "rx" },
        path: sample.path().iter().map(|id| format!("{id:04x}")).collect(),
    });
}

#[derive(Serialize)]
struct Group<'a> {
    id: String,
    kind: &'a str,
    observations: Vec<&'a Observation>,
    count: usize,
    observer_count: usize,
    #[serde(skip)]
    observers: HashSet<&'a str>,
}

pub fn public_feed() -> String {
    let now = now_ms();
    let (observations, messages, channels, radio_today) = {
        let feed = FEED.lock().unwrap_or_else(|err| err.into_inner());
        let observations = feed
            .observations
            .iter()
            .rev()
            .filter(|obs| now.saturating_sub(obs.time) <= PUBLIC_PACKET_AGE_MS)
            .cloned()
            .collect::<Vec<_>>();
        let messages = feed
            .messages
            .iter()
            .rev()
            .filter(|msg| now.saturating_sub(msg.time) <= PUBLIC_CHANNEL_AGE_MS)
            .cloned()
            .map(|mut msg| {
                msg.packet = Some(group_id(msg.pid));
                msg
            })
            .collect::<Vec<_>>();
        let stats = feed
            .radio_day
            .as_ref()
            .filter(|stats| stats.utc_day == now / DAY_MS);
        let radio_today = serde_json::json!({
            "unique_packets": stats.map_or(0, |s| s.packets.len()),
            "observations": stats.map_or(0, |s| s.observations),
            "sites": stats.map_or(0, |s| s.sites.len()),
            "capped": stats.is_some_and(|s| s.capped),
        });
        let mut channels = feed.channels.clone();
        for msg in &messages {
            if !channels.contains(&msg.channel) {
                channels.push(msg.channel.clone());
            }
        }
        (observations, messages, channels, radio_today)
    };
    let mut groups: Vec<Group<'_>> = Vec::new();
    let mut indices = HashMap::new();
    for obs in &observations {
        let i = if let Some(i) = indices.get(&obs.pid) {
            *i
        } else if groups.len() < 100 {
            let i = groups.len();
            groups.push(Group {
                id: group_id(obs.pid),
                kind: &obs.kind,
                observations: Vec::new(),
                count: 0,
                observer_count: 0,
                observers: HashSet::new(),
            });
            indices.insert(obs.pid, i);
            i
        } else {
            continue;
        };
        let group = &mut groups[i];
        group.count += 1;
        if group.observers.insert(&obs.observer) {
            group.observer_count += 1;
        }
        if group.observations.len() < 32 {
            group.observations.push(obs);
        }
    }
    serde_json::json!({
        "version": 1, "packets": groups, "channels": channels, "messages": messages, "radio_today": radio_today,
    }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The feed is one global: tests that publish into it run one after another, each starting empty.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    fn clear_feed() {
        let mut feed = FEED.lock().unwrap_or_else(|e| e.into_inner());
        feed.observations.clear();
    }

    fn radio_sample() -> Sample {
        Sample { pid: 77, time: now_ms(), kind: PacketType::Hello, hops: 0, transport: 0, tx: false, snr: Some(3), subject: None, path: [0; MAX_PATH], path_len: 0 }
    }

    #[test]
    fn open_collecting_takes_known_reporters_and_hides_portable_addresses() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        clear_feed();
        let collector = Identity::generate(&mut OsRng);
        let phone = Identity::generate(&mut OsRng);
        let stranger = Identity::generate(&mut OsRng);
        let target = Target { link: "tcp out localhost:4242".into(), identity: collector.public() };
        let mut portable = Observers::new(Some(target.clone()), &[], false, false, true);
        let mut sink = Observers::new(None, &[], true, false, false);
        assert!(sink.collecting(), "open collecting counts as collecting");
        // The collector has seen the phone announced, but not the stranger.
        let known: HashMap<Address, PublicIdentity> = [(phone.address(), phone.public())].into_iter().collect();
        // Radio only: an own send and internet traffic are not reported.
        let mut own_send = radio_sample();
        own_send.tx = true;
        own_send.snr = None;
        let mut internet = radio_sample();
        internet.transport = 2;
        internet.snr = None;
        portable.record(phone.address(), own_send, false);
        portable.record(phone.address(), internet, false);
        assert!(portable.report(&phone).is_none(), "nothing but radio reception is reported");
        portable.record(phone.address(), radio_sample(), false);
        let report = portable.report(&phone).unwrap();
        // A reporter nobody has seen announced is refused.
        sink.receive(&collector, &report, &HashMap::new());
        assert!(FEED.lock().unwrap().observations.is_empty(), "an unknown reporter is refused");
        let _ = stranger;
        sink.receive(&collector, &report, &known);
        {
            let feed = FEED.lock().unwrap();
            assert_eq!(feed.observations.len(), 1);
            let seen = &feed.observations[0];
            assert!(!seen.verified, "not on the list: marked unverified");
            assert_ne!(seen.observer, crate::debug::hex(&phone.address().0), "a portable address is not shown as it is");
            assert_eq!(seen.observer.len(), 32);
        }
        // The hash changes from day to day and is the same within a day.
        let day = now_ms() / DAY_MS;
        let a = observer_label(phone.address(), Trust::Unlisted, day);
        assert_eq!(a, observer_label(phone.address(), Trust::Unlisted, day));
        assert_ne!(a, observer_label(phone.address(), Trust::Unlisted, day + 1));
        // A fixed node keeps its address (the map needs it to place the ring), a listed reporter too.
        assert_eq!(observer_label(phone.address(), Trust::Fixed, day), crate::debug::hex(&phone.address().0));
        assert_eq!(observer_label(phone.address(), Trust::Verified, day), crate::debug::hex(&phone.address().0));
        // The fixed flag travels in the report.
        let mut repeater = Observers::new(Some(target), &[], false, true, true);
        repeater.record(phone.address(), radio_sample(), false);
        let report = repeater.report(&phone).unwrap();
        let mut plain = [0; MAX_PACKET];
        let (_, len) = seal::open_direct(&collector, report.strip_prefix(PREFIX).unwrap(), |id| (*id == phone.address()).then(|| phone.public()), &mut plain).unwrap();
        assert!(decode(&plain[..len]).unwrap().3, "the report says it comes from a fixed node");
        clear_feed();
    }

    #[test]
    fn accepts_only_authorized_fresh_reports_once() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        clear_feed();
        let collector = Identity::generate(&mut OsRng);
        let approved = Identity::generate(&mut OsRng);
        let other = Identity::generate(&mut OsRng);
        let target = Target {
            link: "tcp out localhost:4242".into(),
            identity: collector.public(),
        };
        let mut source = Observers::new(Some(target.clone()), &[], false, false, false);
        let mut unauthorised = Observers::new(Some(target), &[], false, false, false);
        let mut sink = Observers::new(None, &[approved.public()], false, false, false);
        let sample = Sample {
            pid: 12,
            time: now_ms(),
            kind: PacketType::Hello,
            hops: 0,
            transport: 0,
            tx: false,
            snr: Some(7),
            subject: None,
            path: {
                let mut path = [0u16; MAX_PATH];
                path[..3].copy_from_slice(&[0x1234, 0xabcd, 0x0001]);
                path
            },
            path_len: 3,
        };
        source.record(approved.address(), sample, false);
        unauthorised.record(other.address(), sample, false);
        sink.receive(&collector, &unauthorised.report(&other).unwrap(), &HashMap::new());
        let report = source.report(&approved).unwrap();
        let mut tampered = report.clone();
        *tampered.last_mut().unwrap() ^= 1;
        sink.receive(&collector, &tampered, &HashMap::new());
        assert!(sink.seen.is_empty());
        sink.receive(&collector, &report, &HashMap::new());
        sink.receive(&collector, &report, &HashMap::new());
        let feed = FEED.lock().unwrap();
        assert_eq!(feed.observations.len(), 1);
        assert_eq!(feed.observations[0].snr, Some(7));
        assert_eq!(feed.observations[0].path, ["1234", "abcd", "0001"]);
    }

    #[test]
    fn rows_with_paths_round_trip_and_fill_a_report() {
        let observer = Identity::generate(&mut OsRng);
        let collector = Identity::generate(&mut OsRng);
        let target = Target {
            link: "tcp out localhost:4242".into(),
            identity: collector.public(),
        };
        let mut source = Observers::new(Some(target), &[], false, false, false);
        let time = now_ms();
        let make = |pid: u64, len: usize| {
            let mut path = [0u16; MAX_PATH];
            for (i, slot) in path.iter_mut().enumerate().take(len) {
                *slot = 0x1000 + i as u16;
            }
            Sample {
                pid,
                time,
                kind: PacketType::Data,
                hops: 1,
                transport: 0,
                tx: false,
                snr: Some(-3),
                subject: None,
                path,
                path_len: len as u8,
            }
        };
        for pid in 0..20 {
            source.record(observer.address(), make(pid, (pid % 13) as usize), false);
        }
        let mut total = 0;
        while let Some(report) = source.report(&observer) {
            assert!(report.len() <= MAX_PACKET, "report too large: {}", report.len());
            let mut plain = [0; MAX_PACKET];
            let (_, len) = seal::open_direct(
                &collector,
                report.strip_prefix(PREFIX).unwrap(),
                |id| (*id == observer.address()).then(|| observer.public()),
                &mut plain,
            )
            .unwrap();
            let (_, _, _, _, samples) = decode(&plain[..len]).unwrap();
            for sample in &samples {
                assert_eq!(sample.path().len(), (sample.pid % 13) as usize);
                assert!(sample.path().iter().enumerate().all(|(i, id)| *id == 0x1000 + i as u16));
            }
            total += samples.len();
        }
        assert_eq!(total, 20);
    }

    #[test]
    fn rejects_rows_with_bad_path_length() {
        let mut plain = Vec::new();
        plain.extend_from_slice(CONTEXT);
        plain.extend_from_slice(&[0u8; 20]);
        let mut row = [0u8; ROW];
        row[12] = 13 << 4; // path length 13 is more than MAX_PATH
        plain.extend_from_slice(&row);
        plain.extend_from_slice(&[0u8; 26]);
        assert!(decode(&plain).is_none());
        // A path that runs past the end of the data is rejected too.
        let mut short = plain[..HEADER].to_vec();
        row[12] = 2 << 4;
        short.extend_from_slice(&row);
        short.extend_from_slice(&[0u8; 2]);
        assert!(decode(&short).is_none());
    }
}
