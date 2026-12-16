//! Sensor history on servers: a person can keep the readings of up to five
//! sensors on a server that offers it, for 30 days, so that all their devices
//! can draw the graphs.
//!
//! The server cannot read them. Every batch is encrypted with a key derived
//! from the account (see `Node::history_key`), and stored and fetched with a
//! signature from the same key: the server knows a stream by the public half
//! only. It sees when batches arrive and how large they are.

use super::{In, Node, unix_now};
use crate::dht::{self, Contact};
use crate::group_store::{self, GroupStore, Limits};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use maarse_core::Address;
use maarse_core::companion::{Command, Event, Text};
use maarse_core::sensor::op;
use maarse_crypto::sealed_box;
use maarse_crypto::{group_address, group_public, sign_group_request, verify_group_request};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Sensors a person can keep on a server.
pub const SLOTS: u8 = 5;
/// Streams a server takes (five per person).
const MAX_STREAMS: usize = 2000;
/// Per stream: a batch an hour for 30 days, with room for two.
/// A sensor that writes itself sends every ten minutes: 4320 in 30 days.
const MAX_ITEMS: usize = 6000;
const MAX_STREAM_BYTES: usize = 1024 * 1024;
/// New streams one node may start (since the server started).
const NEW_PER_NODE: usize = 10;
/// How often a device sends what is new and asks for what others sent.
const EVERY: Duration = Duration::from_secs(3600);
const SOON: Duration = Duration::from_secs(20);
/// The same when a sensor writes to the server itself: that is where the news is.
const LIVE: Duration = Duration::from_secs(300);
/// Answers per stream and server in one round.
const PAGES: usize = 64;
/// Streams that may take one sensor's reports.
const PER_SENSOR: usize = 4;
/// What a sensor wrote itself: `magic | sensor (16) | time (u32) | alarm | box`.
const FROM_SENSOR: &[u8; 4] = b"\0MS1";
/// How to read it: `magic | sealed(sensor | name length | name | program length (u16) | program | calibration)`.
const PROGRAM: &[u8; 4] = b"\0MP1";

#[derive(Default)]
pub(super) struct History {
    /// What this server keeps for others (`None`: it does not offer it).
    store: Option<GroupStore>,
    next: Option<Instant>,
    busy: bool,
    /// The last number read, per server and slot.
    after: HashMap<(Address, u8), u64>,
    /// The key the cursors belong to.
    key: [u8; 32],
    /// Server: which streams take a sensor's own reports.
    sensors: Vec<(Address, [u8; 32], u8)>,
    path: std::path::PathBuf,
}

impl History {
    pub(super) fn new(data_dir: &std::path::Path, quota_mb: u32) -> Self {
        let limits = Limits {
            streams: MAX_STREAMS,
            items: MAX_ITEMS,
            bytes: MAX_STREAM_BYTES,
            total: quota_mb as usize * 1024 * 1024,
            new_per_node: NEW_PER_NODE,
        };
        let store = (quota_mb > 0).then(|| GroupStore::load_in(&data_dir.join("sensor-history"), limits, unix_ms()));
        let path = data_dir.join("sensor-history-sensors.bin");
        let sensors = std::fs::read(&path)
            .unwrap_or_default()
            .chunks_exact(49)
            .filter_map(|c| Some((Address::from_slice(&c[..16])?, c[16..48].try_into().ok()?, c[48])))
            .collect();
        History { store, sensors, path, next: Some(Instant::now() + SOON), ..History::default() }
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The stream of one slot: how the server knows it.
fn stream(public: &[u8; 32], slot: u8) -> Address {
    let mut a = group_address(public);
    a.0[15] ^= slot;
    a
}

/// What is signed: the group request of the same kind, and the slot.
fn request(office: &Address, time: u64, slot: u8, store: Option<&[u8]>, after: u64) -> Vec<u8> {
    let mut d = b"maarse/history/v1".to_vec();
    d.push(slot);
    d.extend(group_store::request_data(office, time, store, after));
    d
}

/// The secret that opens one sensor's boxes: every device of the account
/// works it out, and it can be handed to somebody who may see that sensor.
fn reading_secret(key: &[u8; 32], sensor: &Address) -> [u8; 32] {
    Sha256::new().chain_update(b"maarse/sensor/read").chain_update(key).chain_update(sensor.0).finalize().into()
}

fn cipher(key: &[u8; 32]) -> ChaCha20Poly1305 {
    let k: [u8; 32] = Sha256::new().chain_update(b"maarse/history/encrypt").chain_update(key).finalize().into();
    ChaCha20Poly1305::new(&k.into())
}

/// The nonce follows from the content, so the same batch sent twice is the same
/// bytes and the server keeps it once.
fn seal(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let mac = Sha256::new().chain_update(b"maarse/history/nonce").chain_update(key).chain_update(plain).finalize();
    let nonce = Nonce::clone_from_slice(&mac[..12]);
    let mut out = nonce.to_vec();
    out.extend(cipher(key).encrypt(&nonce, plain).ok()?);
    Some(out)
}

fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, rest) = sealed.split_at_checked(12)?;
    cipher(key).decrypt(Nonce::from_slice(nonce), rest).ok()
}

/// Bytes a batch may have before it is encrypted.
pub const MAX_PLAIN: usize = group_store::MAX_PAYLOAD - 12 - 16;

impl Node {
    pub(super) fn history_serve_store(&mut self, by: Address, public: &[u8; 32], slot: u8, time: u64, signature: &[u8; 64], sealed: &[u8]) -> bool {
        let data = request(&self.addr, time, slot, Some(sealed), 0);
        slot < SLOTS
            && unix_ms().abs_diff(time) <= group_store::REQUEST_SLACK_MS
            && verify_group_request(public, &data, signature)
            && self.history.store.as_mut().is_some_and(|s| s.store(stream(public, slot), by, sealed, unix_ms()))
    }

    pub(super) fn history_serve_fetch(&mut self, public: &[u8; 32], slot: u8, time: u64, signature: &[u8; 64], after: u64) -> Vec<(u64, Vec<u8>)> {
        let data = request(&self.addr, time, slot, None, after);
        if slot >= SLOTS || unix_ms().abs_diff(time) > group_store::REQUEST_SLACK_MS || !verify_group_request(public, &data, signature) {
            return Vec::new();
        }
        self.history.store.as_mut().map_or_else(Vec::new, |s| s.fetch(stream(public, slot), after, unix_ms()))
    }

    pub(super) fn history_serve_register(&mut self, public: &[u8; 32], slot: u8, time: u64, signature: &[u8; 64], sensor: Address) -> bool {
        let data = request(&self.addr, time, slot, Some(&sensor.0), 0);
        if self.history.store.is_none() || slot >= SLOTS || unix_ms().abs_diff(time) > group_store::REQUEST_SLACK_MS || !verify_group_request(public, &data, signature) {
            return false;
        }
        let list = &mut self.history.sensors;
        let before = list.clone();
        list.retain(|s| !(s.1 == *public && s.2 == slot));
        let none = sensor.0 == [0u8; 16];
        // Somebody else naming the same sensor takes nothing from us and can open nothing.
        if !none {
            if list.len() >= MAX_STREAMS || list.iter().filter(|s| s.0 == sensor).count() >= PER_SENSOR {
                *list = before;
                return false;
            }
            list.push((sensor, *public, slot));
        }
        if *list != before {
            let bytes: Vec<u8> = list.iter().flat_map(|s| s.0.0.iter().copied().chain(s.1).chain([s.2])).collect();
            if std::fs::write(&self.history.path, bytes).is_err() {
                self.log("sensor history: the list of sensors could not be saved".to_string());
            }
        }
        true
    }

    /// A report a sensor locked for its owner: kept for the streams that asked for it.
    pub(super) fn history_sensor_report(&mut self, from: Address, msg: &[u8]) {
        let Some((&alarm, sealed)) = msg.get(1..).and_then(|m| m.split_first()) else { return };
        if alarm != 0 {
            crate::fwupdate::ring_radios(maarse_core::tones::kind::SENSOR);
        }
        let now = unix_ms();
        let mut item = FROM_SENSOR.to_vec();
        item.extend_from_slice(&from.0);
        item.extend_from_slice(&((now / 1000) as u32).to_le_bytes());
        item.push(alarm);
        item.extend_from_slice(sealed);
        let mut kept = 0;
        if let Some(store) = self.history.store.as_mut() {
            for (_, public, slot) in self.history.sensors.iter().filter(|s| s.0 == from) {
                kept += store.store(stream(public, *slot), from, &item, now) as usize;
            }
        }
        if kept == 0 {
            self.log(format!("sensor {}: its report was not kept (not registered here, or no room)", super::short(&from)));
        }
    }

    /// Now and then: send what is new, ask for what our other devices sent.
    pub(super) fn history_maintain(&mut self) {
        if crate::sensors::HISTORY_CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.history.after.clear();
            self.history.next = Some(Instant::now() + Duration::from_secs(2));
        }
        if self.history.busy || self.history.next.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let live = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).writes_itself();
        self.history.next = Some(Instant::now() + if live { LIVE } else { EVERY });
        let Some(tx) = self.tx.clone() else { return };
        let key = self.history_key();
        if self.history.key != key {
            self.history.key = key;
            self.history.after.clear();
        }
        let tag = u32::from_le_bytes(Sha256::digest(key)[..4].try_into().unwrap_or_default());
        let (batches, wanted, uploads) = {
            let mut store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
            let wanted = !store.is_empty() || self.is_linked_device();
            (store.history_batches(tag, unix_now() as i64, MAX_PLAIN), wanted, store.server_uploads())
        };
        if !wanted {
            return;
        }
        let public = group_public(&key);
        let jobs: Vec<_> = batches
            .into_iter()
            .filter_map(|b| {
                let replicas: Vec<Contact> = self.mail_replicas(&stream(&public, b.slot));
                Some((seal(&key, &b.plain)?, replicas, b))
            })
            .filter(|j| !j.1.is_empty())
            .collect();
        // Sensors that shall write to a server themselves: tell the server, and
        // leave it what is needed to read them.
        let register: Vec<_> = uploads
            .into_iter()
            .map(|u| {
                let program = seal(&key, &u.plain).map(|s| [&PROGRAM[..], &s].concat());
                let replicas = self.mail_replicas(&stream(&public, u.slot));
                (u.node, u.slot, program, replicas)
            })
            .collect();
        let slots: Vec<_> = (0..SLOTS)
            .flat_map(|slot| self.mail_replicas(&stream(&public, slot)).into_iter().map(move |c| (slot, c)).collect::<Vec<_>>())
            .map(|(slot, c)| (slot, self.history.after.get(&(c.id, slot)).copied().unwrap_or(0), c))
            .collect();
        if slots.is_empty() {
            // No servers known yet: try again soon.
            self.history.next = Some(Instant::now() + SOON);
            return;
        }
        let identity = self.identity.clone();
        let my_ep = self.dht.public_ep.clone();
        let configured = self.dht.allowed_endpoints.clone();
        let allow_legacy = self.mail_replica_ids.is_empty();
        self.history.busy = self.start_mail_job(move || {
            let ask = |c: &Contact, request: &dht::Req| dht::rpc(c, &configured, &identity, my_ep.as_deref(), request, allow_legacy);
            let mut sent = Vec::new();
            for (sealed, replicas, batch) in jobs {
                // What one server did not take is sent again: the batches are in order.
                if sent.iter().any(|(n, _, failed): &(Address, i64, bool)| *n == batch.node && *failed) {
                    continue;
                }
                let mut taken = false;
                for c in &replicas {
                    let time = unix_ms();
                    let signature = sign_group_request(&key, &request(&c.id, time, batch.slot, Some(&sealed), 0));
                    let r = ask(c, &dht::Req::HistoryStore { public, slot: batch.slot, time, signature, sealed: sealed.clone() });
                    taken |= matches!(r, Some((_, dht::Resp::Stored(true))));
                }
                sent.push((batch.node, batch.upto, !taken));
            }
            let mut registered = Vec::new();
            for (node, slot, program, replicas) in register {
                for c in &replicas {
                    let time = unix_ms();
                    let signature = sign_group_request(&key, &request(&c.id, time, slot, Some(&node.0), 0));
                    let r = ask(c, &dht::Req::HistoryRegister { public, slot, time, signature, sensor: node });
                    if !matches!(r, Some((_, dht::Resp::Stored(true)))) {
                        continue;
                    }
                    if let Some(sealed) = &program {
                        let time = unix_ms();
                        let signature = sign_group_request(&key, &request(&c.id, time, slot, Some(sealed), 0));
                        let _ = ask(c, &dht::Req::HistoryStore { public, slot, time, signature, sealed: sealed.clone() });
                    }
                    registered.push((node, c.id));
                }
            }
            let mut fetched = Vec::new();
            for (slot, mut after, c) in slots {
                for _ in 0..PAGES {
                    let time = unix_ms();
                    let signature = sign_group_request(&key, &request(&c.id, time, slot, None, after));
                    let r = ask(&c, &dht::Req::HistoryFetch { public, slot, time, signature, after });
                    let Some((_, dht::Resp::GroupItems(items))) = r else { break };
                    let Some(last) = items.iter().map(|i| i.0).max().filter(|l| *l > after) else { break };
                    after = last;
                    fetched.extend(items.into_iter().map(|i| i.1));
                }
                fetched_cursor(&tx, c.id, slot, after, std::mem::take(&mut fetched), key);
            }
            let _ = tx.send(In::HistorySent { sent, registered });
        });
    }

    pub(super) fn history_sent(&mut self, sent: Vec<(Address, i64, bool)>, registered: Vec<(Address, Address)>) {
        self.history.busy = false;
        let key = self.history.key;
        // Where each sensor shall send, told again until something of its own has arrived.
        let links = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner()).server_links(&registered, |node| sealed_box::public_key(&reading_secret(&key, node)));
        // What it sends there is soon to be fetched, not in an hour.
        if !links.is_empty() {
            self.history.next = Some(Instant::now() + Duration::from_secs(60));
        }
        for (node, data) in links {
            if let Ok(data) = Text::from_slice(&data) {
                self.log(format!("sensor {}: telling it where to send its reports", super::short(&node)));
                self.command(0, Command::Sensor { req: 0, dest: node, op: op::SERVER, data });
            }
        }
        let mut store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
        for (node, upto, failed) in sent {
            if !failed {
                store.history_done(node, upto);
            }
        }
        store.save();
    }

    pub(super) fn history_fetched(&mut self, server: Address, slot: u8, after: u64, key: [u8; 32], items: Vec<Vec<u8>>) {
        if key != self.history.key {
            return;
        }
        self.history.after.insert((server, slot), after);
        let now = unix_now() as i64;
        let mut read: Vec<(Address, Vec<u8>)> = Vec::new();
        {
            let mut store = crate::sensors::STORE.lock().unwrap_or_else(|e| e.into_inner());
            for item in &items {
                if let Some(rest) = item.strip_prefix(FROM_SENSOR) {
                    let Some((sensor, rest)) = rest.split_at_checked(16) else { continue };
                    let Some(sensor) = Address::from_slice(sensor) else { continue };
                    let (Some(time), Some(sealed)) = (rest.get(..4), rest.get(5..)) else { continue };
                    let time = u32::from_le_bytes(time.try_into().unwrap_or_default()) as i64;
                    let mut plain = [0u8; 256];
                    let Ok(n) = sealed_box::open(&reading_secret(&key, &sensor), sealed, &mut plain) else { continue };
                    read.extend(store.from_server(sensor, &plain[..n], time).into_iter().map(|m| (sensor, m)));
                } else if let Some(rest) = item.strip_prefix(PROGRAM) {
                    if let Some(plain) = open(&key, rest) {
                        store.learn_from_server(&plain, now);
                    }
                } else if let Some(plain) = open(&key, item) {
                    store.history_merge(&plain, now);
                }
            }
        }
        // The screens hear of the newest only.
        let tail = read.len().saturating_sub(4);
        for (node, m) in read.split_off(tail) {
            self.mqtt_sensor(&node, Some(&m));
            if let Ok(data) = Text::from_slice(&m) {
                self.broadcast(&Event::Sensor { node, op: op::EV_MESSAGE, data });
            }
        }
    }
}

fn fetched_cursor(tx: &std::sync::mpsc::Sender<In>, server: Address, slot: u8, after: u64, items: Vec<Vec<u8>>, key: [u8; 32]) {
    if !items.is_empty() {
        let _ = tx.send(In::HistoryFetched { server, slot, after, key, items });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_is_sealed_the_same_way_twice_and_only_opens_with_its_key() {
        let a = seal(&[1; 32], b"readings").unwrap();
        assert_eq!(a, seal(&[1; 32], b"readings").unwrap());
        assert_ne!(a, seal(&[1; 32], b"other").unwrap());
        assert_eq!(open(&[1; 32], &a).unwrap(), b"readings");
        assert!(open(&[2; 32], &a).is_none());
        assert!(a.len() <= b"readings".len() + 28);
    }

    #[test]
    fn every_slot_has_its_own_stream() {
        let p = [7u8; 32];
        let all: std::collections::HashSet<_> = (0..SLOTS).map(|s| stream(&p, s).0).collect();
        assert_eq!(all.len(), SLOTS as usize);
    }
}

#[cfg(test)]
mod round_trip {
    use super::*;
    use crate::node::file_interop_tests::cfg;
    use maarse_core::sensor::program::Report;
    use maarse_core::sensor::server::OP_SEALED;

    /// A sensor's locked report goes to a server and comes out as a reading on a
    /// device of its owner that has never heard of the sensor.
    #[test]
    fn a_report_locked_by_a_sensor_is_read_by_its_owner_from_the_server() {
        let dir = std::env::temp_dir().join(format!("maarse-sealed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = cfg(dir.join("server"));
        c.sensor_history_mb = 5;
        std::fs::create_dir_all(&c.data_dir).unwrap();
        let mut server = Node::new(&c).unwrap();
        let c = cfg(dir.join("owner"));
        std::fs::create_dir_all(&c.data_dir).unwrap();
        let mut owner = Node::new(&c).unwrap();

        let key = [7u8; 32];
        let public = group_public(&key);
        let sensor = Address([0xab; 16]);
        let sign = |server: &Address, time, data: Option<&[u8]>, after| sign_group_request(&key, &request(server, time, 0, data, after));
        let time = unix_ms();
        let signature = sign(&server.addr, time, Some(&sensor.0), 0);
        assert!(server.history_serve_register(&public, 0, time, &signature, sensor));
        assert!(!server.history_serve_register(&public, 1, time, &signature, sensor), "signed for another slot");

        // What the owner's PC leaves there: the name and the program.
        let setup = serde_json::json!({"name": "Cellar", "board": "xiao_nrf52840", "interval_s": 600,
            "sources": [{"chan": 2, "kind": "temperature", "input": {"type": "chip_temp"}}],
            "rules": [{"id": 1, "when": {"type": "every", "secs": 600}, "then": [{"type": "report"}]}]});
        let program = crate::sensors::program_of(&setup).unwrap();
        assert_eq!(crate::sensors::daily_fields(&program).len(), 1);
        let mut plain = sensor.0.to_vec();
        plain.push(6);
        plain.extend_from_slice(b"Cellar");
        plain.extend((program.len() as u16).to_le_bytes());
        plain.extend(&program);
        let item = [&PROGRAM[..], &seal(&key, &plain).unwrap()].concat();
        let signature = sign(&server.addr, time, Some(&item), 0);
        assert!(server.history_serve_store(owner.addr, &public, 0, time, &signature, &item));

        // What the sensor sends, as the firmware builds it.
        let report = Report { seq: 0, crc: maarse_core::sensor::crc16(&program), age_s: 0, raised: 0, changed: 0, failed: 0, raw: &[215, 0] }.encode();
        let mut boxed = [0u8; 128];
        let n = sealed_box::seal(&sealed_box::public_key(&reading_secret(&key, &sensor)), &mut rand_core::OsRng, &report, &mut boxed).unwrap();
        let msg = [&[OP_SEALED, 0], &boxed[..n]].concat();
        server.history_sensor_report(sensor, &msg);

        let signature = sign(&server.addr, time, None, 0);
        let got = server.history_serve_fetch(&public, 0, time, &signature, 0);
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|i| !i.1.windows(6).any(|w| w == b"Cellar")), "the server can read it");
        owner.history.key = key;
        let last = got.iter().map(|i| i.0).max().unwrap();
        owner.history_fetched(server.addr, 0, last, key, got.into_iter().map(|i| i.1).collect());
        let (status, list) = crate::sensors::api("GET", "/api/sensors", "", b"").unwrap();
        assert!(status.starts_with("200") && list.contains("Cellar") && list.contains("21.5"), "{status} {list}");
        assert!(crate::sensors::STORE.lock().unwrap().writes_itself());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
