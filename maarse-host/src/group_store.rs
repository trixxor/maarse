//! A post office's history of private groups: sealed channel payloads, kept
//! under the group's channel address. The post office cannot read them.
//!
//! Storing and fetching take a request signed with the group's signing key
//! (`maarse_crypto::sign_group_request`); the address is a hash of its public
//! half, so there is nothing to register, nothing secret is sent and nobody
//! can claim another group's place.

use maarse_core::Address;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

pub const MAX_GROUPS: usize = 200;
pub const MAX_ITEMS: usize = 500;
pub const MAX_BYTES: usize = 128 * 1024;
/// A sealed channel payload is never longer than a packet.
pub const MAX_PAYLOAD: usize = 255;
/// Messages older than this are dropped, and groups not used for this long.
pub const KEEP_MS: u64 = 30 * 24 * 3600 * 1000;
/// When all places are taken, only a group unused this long gives way.
pub const EVICT_IDLE_MS: u64 = 7 * 24 * 3600 * 1000;
/// New groups one node may start.
pub const MAX_NEW_PER_NODE: usize = 25;
/// Bytes of one answer (the request transport takes 4096).
const PAGE_BYTES: usize = 3500;

/// A request may be this old or new (clocks differ).
pub const REQUEST_SLACK_MS: u64 = 10 * 60_000;

/// What the group signs: what is asked, of which post office, and when.
pub fn request_data(office: &Address, time: u64, store: Option<&[u8]>, after: u64) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut d = b"maarse/group-request/v1".to_vec();
    d.extend_from_slice(&office.0);
    d.extend_from_slice(&time.to_le_bytes());
    match store {
        Some(sealed) => {
            d.push(1);
            d.extend_from_slice(&Sha256::digest(sealed));
        }
        None => {
            d.push(2);
            d.extend_from_slice(&after.to_le_bytes());
        }
    }
    d
}

/// Sequence number and payload. The number is the post office's time in
/// milliseconds, made to increase.
pub type Item = (u64, Vec<u8>);

#[derive(Default)]
struct Kept {
    items: VecDeque<Item>,
    bytes: usize,
    used: u64,
}

impl Kept {
    fn drop_oldest(&mut self) {
        if let Some((_, p)) = self.items.pop_front() {
            self.bytes -= p.len();
        }
    }

    fn expire(&mut self, now: u64) {
        while self.items.front().is_some_and(|(seq, _)| now.saturating_sub(*seq) > KEEP_MS) {
            self.drop_oldest();
        }
    }
}

/// How much one store takes.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Streams (groups, or one sensor's history).
    pub streams: usize,
    pub items: usize,
    pub bytes: usize,
    /// All streams together (0 = no limit).
    pub total: usize,
    pub new_per_node: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { streams: MAX_GROUPS, items: MAX_ITEMS, bytes: MAX_BYTES, total: 0, new_per_node: MAX_NEW_PER_NODE }
    }
}

#[derive(Default)]
pub struct GroupStore {
    dir: PathBuf,
    limits: Limits,
    /// Payload bytes kept now.
    total: usize,
    groups: HashMap<Address, Kept>,
    /// Groups started, per asking node (since the start).
    started: HashMap<Address, usize>,
}

fn file_name(address: &Address) -> String {
    address.0.iter().map(|b| format!("{b:02x}")).collect::<String>() + ".bin"
}

fn parse_name(name: &str) -> Option<Address> {
    let hex = name.strip_suffix(".bin").filter(|h| h.len() == 32 && h.is_ascii())?;
    let mut a = [0u8; 16];
    for (i, b) in a.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(Address(a))
}

/// Records of `seq (u64 LE) | length (u16 LE) | payload`; a cut-off end is
/// ignored.
fn parse_file(mut b: &[u8]) -> Kept {
    let mut kept = Kept::default();
    while b.len() >= 10 {
        let seq = u64::from_le_bytes(b[..8].try_into().expect("8 bytes"));
        let n = u16::from_le_bytes([b[8], b[9]]) as usize;
        if n > MAX_PAYLOAD || b.len() < 10 + n {
            break;
        }
        kept.bytes += n;
        kept.used = seq;
        kept.items.push_back((seq, b[10..10 + n].to_vec()));
        b = &b[10 + n..];
    }
    kept
}

impl GroupStore {
    pub fn load(dir: &Path, now: u64) -> Self {
        Self::load_in(&dir.join("group-history"), Limits::default(), now)
    }

    pub fn load_in(dir: &Path, limits: Limits, now: u64) -> Self {
        let dir = dir.to_path_buf();
        let mut groups = HashMap::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Some(address) = entry.file_name().to_str().and_then(parse_name) else { continue };
            let Ok(data) = std::fs::read(entry.path()) else { continue };
            let mut kept = parse_file(&data);
            kept.expire(now);
            if kept.items.is_empty() {
                let _ = std::fs::remove_file(entry.path());
            } else {
                groups.insert(address, kept);
            }
        }
        let total = groups.values().map(|k: &Kept| k.bytes).sum();
        GroupStore { dir, limits, total, groups, started: HashMap::new() }
    }

    fn save(&self, address: &Address) {
        let path = self.dir.join(file_name(address));
        let Some(kept) = self.groups.get(address) else {
            let _ = std::fs::remove_file(path);
            return;
        };
        let mut data = Vec::with_capacity(kept.bytes + 10 * kept.items.len());
        for (seq, p) in &kept.items {
            data.extend_from_slice(&seq.to_le_bytes());
            data.extend_from_slice(&(p.len() as u16).to_le_bytes());
            data.extend_from_slice(p);
        }
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = crate::private_file::write(&path, &data, true);
    }

    /// Keeps one payload for `by`. `false`: not taken.
    pub fn store(&mut self, address: Address, by: Address, payload: &[u8], now: u64) -> bool {
        if payload.is_empty() || payload.len() > MAX_PAYLOAD {
            return false;
        }
        let limits = self.limits;
        if limits.total > 0 && self.total + payload.len() > limits.total {
            // Full: make room from what is too old, then give up.
            self.total = 0;
            for k in self.groups.values_mut() {
                k.expire(now);
                self.total += k.bytes;
            }
            if self.total + payload.len() > limits.total {
                return false;
            }
        }
        if !self.groups.contains_key(&address) {
            if self.started.len() > 10 * limits.streams {
                self.started.clear();
            }
            if self.started.get(&by).is_some_and(|n| *n >= limits.new_per_node) {
                return false;
            }
            if self.groups.len() >= limits.streams {
                let oldest = self.groups.iter().min_by_key(|(_, k)| k.used).map(|(a, k)| (*a, k.used));
                match oldest {
                    Some((a, used)) if now.saturating_sub(used) > EVICT_IDLE_MS => {
                        self.total -= self.groups.remove(&a).map_or(0, |k| k.bytes).min(self.total);
                        self.save(&a);
                    }
                    _ => return false,
                }
            }
            *self.started.entry(by).or_insert(0) += 1;
        }
        let kept = self.groups.entry(address).or_default();
        kept.used = now;
        if kept.items.iter().any(|(_, p)| p == payload) {
            return true;
        }
        let before = kept.bytes;
        kept.expire(now);
        let seq = kept.items.back().map_or(now, |(last, _)| now.max(last + 1));
        kept.items.push_back((seq, payload.to_vec()));
        kept.bytes += payload.len();
        while kept.items.len() > limits.items || kept.bytes > limits.bytes {
            kept.drop_oldest();
        }
        self.total = (self.total + kept.bytes).saturating_sub(before);
        self.save(&address);
        true
    }

    /// What has a higher number than `after`, oldest first, as much as fits
    /// in one answer.
    pub fn fetch(&mut self, address: Address, after: u64, now: u64) -> Vec<Item> {
        let Some(kept) = self.groups.get_mut(&address) else { return Vec::new() };
        kept.used = now;
        kept.expire(now);
        let mut size = 0;
        kept.items
            .iter()
            .filter(|(seq, _)| *seq > after)
            .take_while(|(_, p)| {
                size += 10 + p.len();
                size <= PAGE_BYTES
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_total_quota_is_kept() {
        let d = dir("quota");
        let limits = Limits { total: 30, ..Limits::default() };
        let mut s = GroupStore::load_in(&d, limits, 1000);
        assert!(s.store(at(1), at(9), &[1; 20], 1000));
        assert!(!s.store(at(2), at(9), &[2; 20], 1001), "no room");
        assert!(s.store(at(2), at(9), &[2; 20], 2000 + KEEP_MS), "the old one has run out");
        let _ = std::fs::remove_dir_all(d);
    }

    fn at(n: u8) -> Address {
        Address([n; 16])
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("maarse-group-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn keeps_in_order_once_and_over_a_restart() {
        let d = dir("order");
        let mut s = GroupStore::load(&d, 1000);
        assert!(s.store(at(1), at(9), b"a", 1000));
        assert!(s.store(at(1), at(9), b"b", 1000));
        assert!(s.store(at(1), at(9), b"a", 1001), "again is fine");
        assert!(!s.store(at(1), at(9), &[0; 256], 1002));
        let all = s.fetch(at(1), 0, 1003);
        assert_eq!(all, vec![(1000, b"a".to_vec()), (1001, b"b".to_vec())]);
        assert_eq!(s.fetch(at(1), 1000, 1003), vec![(1001, b"b".to_vec())]);
        assert!(s.fetch(at(2), 0, 1003).is_empty());
        let mut again = GroupStore::load(&d, 2000);
        assert_eq!(again.fetch(at(1), 0, 2000), all);
        assert!(GroupStore::load(&d, 2000 + KEEP_MS).groups.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn limits_messages_pages_and_groups() {
        let d = dir("limits");
        let mut s = GroupStore::load(&d, 0);
        for i in 0..(MAX_ITEMS as u64 + 10) {
            assert!(s.store(at(1), at(9), &i.to_le_bytes(), 5000 + i));
        }
        assert_eq!(s.groups[&at(1)].items.len(), MAX_ITEMS);
        let page = s.fetch(at(1), 0, 9000);
        assert!(page.len() > 100 && page.len() < MAX_ITEMS);
        assert_eq!(page[0].0, 5010);
        for i in 2..=MAX_GROUPS as u8 {
            // Each from its own node.
            assert!(s.store(at(i), at(i), b"x", 10_000 + u64::from(i)));
        }
        assert!(!s.store(at(250), at(250), b"x", 20_000), "no group in use gives way");
        assert!(s.store(at(250), at(250), b"x", 20_000 + EVICT_IDLE_MS));
        for i in 0..MAX_NEW_PER_NODE as u8 {
            s.store(at(201 + i), at(9), b"x", 20_000 + 2 * EVICT_IDLE_MS);
        }
        assert!(!s.store(at(240), at(9), b"x", 20_000 + 3 * EVICT_IDLE_MS), "one node starts only so many");
        assert_eq!(s.groups.len(), MAX_GROUPS);
        assert!(!s.groups.contains_key(&at(1)), "the one unused longest went");
        let _ = std::fs::remove_dir_all(d);
    }
}
