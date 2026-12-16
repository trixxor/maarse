//! Sequence numbers per conversation (`content::SEQ`): the sender numbers
//! its messages to each contact, so a gap is shown ("2 messages missing")
//! instead of passing silently. Only between nodes that announce
//! `appdata::CAP_SEQ` (hosts). Kept in `seq.txt`: `out|in <address> <n>`.

use super::{Node, short};
use maarse_core::Address;
use maarse_core::companion::{Event, text};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) struct Seqs {
    file: PathBuf,
    out: HashMap<Address, u32>,
    inn: HashMap<Address, u32>,
    dirty: bool,
    /// The latest numbered messages shown (sender and a hash of the content,
    /// number included). Kept in `shown.bin`, so that a copy from a post office
    /// is not shown again after a restart.
    shown: VecDeque<(Address, u64)>,
    shown_file: PathBuf,
    /// Records in `shown.bin`: appended to, and rewritten before it holds twice
    /// [`SHOWN`].
    shown_records: usize,
}

/// Numbered messages remembered.
const SHOWN: usize = 512;
/// Sender (16) and hash (8, little endian).
const SHOWN_RECORD: usize = 24;

fn record((from, hash): &(Address, u64)) -> [u8; SHOWN_RECORD] {
    let mut r = [0u8; SHOWN_RECORD];
    r[..16].copy_from_slice(&from.0);
    r[16..].copy_from_slice(&hash.to_le_bytes());
    r
}

impl Seqs {
    pub(super) fn load(dir: &Path) -> Self {
        let mut s = Seqs {
            file: dir.join("seq.txt"),
            out: HashMap::new(),
            inn: HashMap::new(),
            dirty: false,
            shown: VecDeque::new(),
            shown_file: dir.join("shown.bin"),
            shown_records: 0,
        };
        s.load_shown();
        for line in fs::read_to_string(&s.file).unwrap_or_default().lines() {
            let v: Vec<&str> = line.split_whitespace().collect();
            if let [dir, a, n] = v[..]
                && let (Some(a), Ok(n)) = (super::parse_addr(a), n.parse::<u32>())
            {
                if dir == "out" { s.out.insert(a, n) } else { s.inn.insert(a, n) };
            }
        }
        s
    }

    fn load_shown(&mut self) {
        let bytes = fs::read(&self.shown_file).unwrap_or_default();
        let whole = bytes.chunks_exact(SHOWN_RECORD);
        let cut = !whole.remainder().is_empty();
        self.shown_records = whole.len();
        for r in whole.skip(self.shown_records.saturating_sub(SHOWN)) {
            if let Some(from) = Address::from_slice(&r[..16]) {
                self.shown.push_back((from, u64::from_le_bytes(r[16..].try_into().unwrap_or_default())));
            }
        }
        // A cut off record would put every later one out of step.
        if cut || self.shown_records > SHOWN {
            self.rewrite_shown();
        }
    }

    fn rewrite_shown(&mut self) {
        let bytes: Vec<u8> = self.shown.iter().flat_map(record).collect();
        match crate::private_file::write(&self.shown_file, &bytes, false) {
            Ok(()) => self.shown_records = self.shown.len(),
            Err(e) => eprintln!("[node] shown.bin could not be written: {e}"),
        }
    }

    /// Writes the latest record at once: the program may be stopped right after
    /// showing a message.
    fn append_shown(&mut self, key: &(Address, u64)) {
        if self.shown_records + 1 >= 2 * SHOWN {
            self.rewrite_shown();
            return;
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&self.shown_file).and_then(|mut f| std::io::Write::write_all(&mut f, &record(key))) {
            Ok(()) => self.shown_records += 1,
            Err(e) => eprintln!("[node] shown.bin could not be written: {e}"),
        }
    }

    pub(super) fn save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut t = String::new();
        for (d, m) in [("out", &self.out), ("in", &self.inn)] {
            for (a, n) in m {
                t.push_str(&format!("{d} {a} {n}\n"));
            }
        }
        let _ = fs::write(&self.file, t);
    }

    /// `false` for a numbered message from `from` that has been shown lately.
    /// The content counts too: a sender that lost its counter may use a number
    /// again, for another message.
    pub(super) fn first_time(&mut self, from: Address, numbered: &[u8]) -> bool {
        let key = (from, maarse_core::dedup::packet_id(maarse_core::PacketType::Data, &from, numbered));
        if self.shown.contains(&key) {
            return false;
        }
        if self.shown.len() >= SHOWN {
            self.shown.pop_front();
        }
        self.shown.push_back(key);
        self.append_shown(&key);
        true
    }

    /// The next number for a message to `dest`.
    pub(super) fn next(&mut self, dest: &Address) -> u32 {
        let n = self.out.entry(*dest).or_insert(0);
        *n += 1;
        self.dirty = true;
        *n
    }
}

pub(super) use maarse_hostrules::seq::gap_notice;
use maarse_hostrules::seq::{Seen, check};

impl Node {
    /// Message number `n` from `from` (a device). Shows a gap before it.
    pub(super) fn seq_received(&mut self, from: Address, n: u32, hops: u8) {
        let last = self.seqs.inn.get(&from).copied().unwrap_or(0);
        let seen = check(last, n);
        if seen == Seen::LateOrRepeat {
            // Late (it was counted as missing before) or a repeat.
            return;
        }
        self.seqs.inn.insert(from, n);
        self.seqs.dirty = true;
        if let Seen::Gap(missing) = seen {
            self.log(format!("{} message(s) from {} missing before number {n}", missing, short(&from)));
            let peer = self.person_peer(&from);
            self.broadcast(&Event::DirectReceived { from: peer, hops, text: text(gap_notice(missing).as_bytes()) });
        }
    }
}
