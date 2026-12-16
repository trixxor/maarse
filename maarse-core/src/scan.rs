//! Active scan: a `Hello` that asks who is in reach, and the answer, which also says how well the asker was heard.
//!
//! Scan frames are `Hello` payloads with bit 7 of the role byte set. A node from before scans sees an unknown role,
//! notes only that the sender was heard and ignores the rest.
//!
//! ```text
//! role|0x80 | flags | bridge (u16) | [time (u32), stratum] | kind | ...
//! kind 1 (ask):    nothing more
//! kind 2 (answer): count | count x (asker path ID u16, SNR i8) | path IDs with mail waiting (u16 each)
//! kind 3 (ask under a passing name): nothing more; the sender address is not the node's own
//! ```
//!
//! Scans are for what is in direct radio reach: they never travel over an internet link (see [`is_scan`]).

use crate::addr::PathId;
use crate::appdata::HELLO_TIME;

/// Bit of the role byte that marks a scan frame.
pub const SCAN_FLAG: u8 = 0x80;
/// Most askers one answer serves.
pub const MAX_ASKERS: usize = 4;
/// Largest scan payload.
pub const MAX_PAYLOAD: usize = 32;
const KIND_ASK: u8 = 1;
const KIND_ANSWER: u8 = 2;
const KIND_ASK_UNNAMED: u8 = 3;

/// A node asks at most this often (ms).
pub const SCAN_EVERY_MS: u64 = 10_000;
/// A node answers at most this often (ms).
pub const ANSWER_EVERY_MS: u64 = 5_000;
/// A node saves up this many answers and earns one every [`ANSWER_REFILL_MS`] (as often as a war driver scans), so
/// that somebody who keeps asking cannot spend its airtime: at about 0.28 s an answer, some 19 % of a 10 % duty
/// budget.
pub const ANSWER_BURST: u8 = 30;
pub const ANSWER_REFILL_MS: u64 = 15_000;
/// How long a node keeps a passing name after the last scan asked under it: its own scans use it meanwhile, and
/// answers to it count as ours.
pub const ALIAS_MS: u64 = 120_000;
/// The random wait before an answer (ms), so that responders do not talk at once.
pub const ANSWER_MIN_MS: u64 = 500;
pub const ANSWER_MAX_MS: u64 = 3_000;
/// The random wait before the scan after a start (ms).
pub const BOOT_SCAN_MIN_MS: u64 = 5_000;
pub const BOOT_SCAN_MAX_MS: u64 = 35_000;
/// A node that knows it moves scans after this distance (m), and at most this often (ms).
pub const MOVE_SCAN_M: u32 = 500;
pub const MOVE_SCAN_EVERY_MS: u64 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Ask,
    /// A question under a passing name: answer it, but remember nothing about the sender.
    AskUnnamed,
    /// Who is answered, and the SNR (dB) each was heard with.
    Answer(heapless::Vec<(PathId, i8), MAX_ASKERS>),
}

/// A scan frame: the usual hello fields and the scan part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    /// The sender's role, without [`SCAN_FLAG`].
    pub role: u8,
    /// Hello flags; [`HELLO_TIME`] is set and cleared by [`encode`] from `time`.
    pub flags: u8,
    /// Chosen edge bridge (0xFFFF = none).
    pub bridge: u16,
    /// Unix time (s) and stratum.
    pub time: Option<(u32, u8)>,
    pub kind: Kind,
    /// Path IDs with mail waiting, two bytes each (answers only).
    pub mail: &'a [u8],
}

pub fn encode(frame: &Frame, out: &mut heapless::Vec<u8, MAX_PAYLOAD>) {
    out.clear();
    let flags = if frame.time.is_some() { frame.flags | HELLO_TIME } else { frame.flags & !HELLO_TIME };
    let [hi, lo] = frame.bridge.to_be_bytes();
    let _ = out.extend_from_slice(&[frame.role | SCAN_FLAG, flags, hi, lo]);
    if let Some((unix, stratum)) = frame.time {
        let _ = out.extend_from_slice(&unix.to_be_bytes());
        let _ = out.push(stratum);
    }
    match &frame.kind {
        Kind::Ask => {
            let _ = out.push(KIND_ASK);
        }
        Kind::AskUnnamed => {
            let _ = out.push(KIND_ASK_UNNAMED);
        }
        Kind::Answer(askers) => {
            let _ = out.extend_from_slice(&[KIND_ANSWER, askers.len() as u8]);
            for (id, snr) in askers {
                let _ = out.extend_from_slice(&id.to_be_bytes());
                let _ = out.push(*snr as u8);
            }
            for pair in frame.mail.chunks_exact(2) {
                if out.len() + 2 > MAX_PAYLOAD {
                    break;
                }
                let _ = out.extend_from_slice(pair);
            }
        }
    }
}

/// `None` for an ordinary hello and for anything that cannot be read.
pub fn decode(p: &[u8]) -> Option<Frame<'_>> {
    let [role, flags, hi, lo, rest @ ..] = p else { return None };
    if role & SCAN_FLAG == 0 {
        return None;
    }
    let (time, rest) = if flags & HELLO_TIME != 0 {
        let [a, b, c, d, stratum, rest @ ..] = rest else { return None };
        (Some((u32::from_be_bytes([*a, *b, *c, *d]), *stratum)), rest)
    } else {
        (None, rest)
    };
    let (kind, mail) = match rest {
        [KIND_ASK, ..] => (Kind::Ask, &rest[..0]),
        [KIND_ASK_UNNAMED, ..] => (Kind::AskUnnamed, &rest[..0]),
        [KIND_ANSWER, count, rest @ ..] => {
            let count = *count as usize;
            if count > MAX_ASKERS || rest.len() < count * 3 {
                return None;
            }
            let mut askers = heapless::Vec::new();
            for a in rest[..count * 3].chunks_exact(3) {
                let _ = askers.push((u16::from_be_bytes([a[0], a[1]]), a[2] as i8));
            }
            (Kind::Answer(askers), &rest[count * 3..])
        }
        _ => return None,
    };
    Some(Frame { role: role & !SCAN_FLAG, flags: *flags, bridge: u16::from_be_bytes([*hi, *lo]), time, kind, mail })
}

/// Is this packet a scan or a scan answer? Such a packet belongs on the radio only: sent over the internet it would
/// be answered by radios far from the one asking.
pub fn is_scan(packet: &[u8]) -> bool {
    crate::packet::Packet::decode(packet)
        .is_ok_and(|p| p.header.ptype == crate::packet::PacketType::Hello && p.payload.first().is_some_and(|b| b & SCAN_FLAG != 0))
}

/// Tells a moving node when it is time to scan again.
#[derive(Clone, Copy, Debug, Default)]
pub struct MoveTrigger {
    /// Where and when the last movement scan was (or where we started).
    last: Option<(i32, i32, u64)>,
}

impl MoveTrigger {
    pub const fn new() -> Self {
        MoveTrigger { last: None }
    }

    /// True once the node is [`MOVE_SCAN_M`] from the last place and [`MOVE_SCAN_EVERY_MS`] have passed. The first
    /// position only sets the start.
    pub fn due(&mut self, lat_e7: i32, lon_e7: i32, now_ms: u64) -> bool {
        let Some((lat, lon, at)) = self.last else {
            self.last = Some((lat_e7, lon_e7, now_ms));
            return false;
        };
        if now_ms.saturating_sub(at) < MOVE_SCAN_EVERY_MS || !farther_than(lat, lon, lat_e7, lon_e7, MOVE_SCAN_M) {
            return false;
        }
        self.last = Some((lat_e7, lon_e7, now_ms));
        true
    }
}

/// A position this far from the last place means the node has moved ...
pub const MOVING_M: u32 = 300;
/// ... and it counts as moving for this long afterwards (a phone tells its
/// radio where it is every 10 minutes).
pub const MOVING_MS: u64 = 15 * 60_000;

/// Is the node moving, going by its positions (its own GPS or the phone's)?
#[derive(Clone, Copy, Debug, Default)]
pub struct Movement {
    place: Option<(i32, i32)>,
    moved_ms: Option<u64>,
}

impl Movement {
    pub const fn new() -> Self {
        Movement { place: None, moved_ms: None }
    }

    /// Takes a position (0, 0 = none). Returns whether the node is moving.
    pub fn update(&mut self, lat_e7: i32, lon_e7: i32, now_ms: u64) -> bool {
        if (lat_e7, lon_e7) != (0, 0) {
            match self.place {
                None => self.place = Some((lat_e7, lon_e7)),
                Some((lat, lon)) if farther_than(lat, lon, lat_e7, lon_e7, MOVING_M) => {
                    self.place = Some((lat_e7, lon_e7));
                    self.moved_ms = Some(now_ms);
                }
                Some(_) => {}
            }
        }
        self.moved_ms.is_some_and(|t| now_ms.saturating_sub(t) < MOVING_MS)
    }
}

/// Flat-earth distance test in whole numbers (firmware has no maths library, and floating point costs flash): good
/// to a few per cent over the short distances used here.
fn farther_than(lat_a: i32, lon_a: i32, lat_b: i32, lon_b: i32, metres: u32) -> bool {
    // 1000 x cos at every tenth degree of latitude.
    const COS: [i64; 10] = [1000, 985, 940, 866, 766, 643, 500, 342, 174, 0];
    // 1e-7 degrees of latitude per 100 m.
    const PER_100_M: i64 = 8998;
    let degrees = (lat_a / 10_000_000).unsigned_abs().min(89) as usize;
    let (below, above) = (COS[degrees / 10], COS[degrees / 10 + 1]);
    let cos = below + (above - below) * (degrees % 10) as i64 / 10;
    let limit = metres as i64 * PER_100_M / 100;
    let dy = (lat_b as i64 - lat_a as i64).abs();
    let dx = (lon_b as i64 - lon_a as i64).abs() * cos / 1000;
    // Far outside, without squaring numbers that large.
    dy >= limit || dx >= limit || dx * dx + dy * dy >= limit * limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::Role;

    fn bytes(f: &Frame) -> heapless::Vec<u8, MAX_PAYLOAD> {
        let mut out = heapless::Vec::new();
        encode(f, &mut out);
        out
    }

    fn ask() -> Frame<'static> {
        Frame { role: 0, flags: 0x08, bridge: 0xFFFF, time: Some((1_795_000_000, 2)), kind: Kind::Ask, mail: &[] }
    }

    #[test]
    fn ask_round_trips() {
        let p = bytes(&ask());
        assert_eq!(p.len(), 10, "role, flags, bridge, time, kind");
        let back = decode(&p).unwrap();
        assert_eq!(back, Frame { flags: 0x08 | HELLO_TIME, ..ask() });
    }

    #[test]
    fn answer_round_trips_with_four_askers() {
        let askers = heapless::Vec::from_slice(&[(2, 5i8), (3, -12), (4, 0), (5, 127)]).unwrap();
        let f = Frame { role: 1, flags: 0, bridge: 7, time: None, kind: Kind::Answer(askers), mail: &[0, 9, 0, 11] };
        let p = bytes(&f);
        assert!(p.len() <= MAX_PAYLOAD);
        assert_eq!(decode(&p).unwrap(), f);
        // Mail that does not fit is left out, not cut in half.
        let long = [1u8; 40];
        let f = Frame { time: Some((1, 1)), mail: &long, ..f };
        let p = bytes(&f);
        assert!(p.len() <= MAX_PAYLOAD);
        assert_eq!(decode(&p).unwrap().mail.len() % 2, 0);
    }

    #[test]
    fn an_unnamed_ask_round_trips() {
        let f = Frame { role: 0, flags: 0, bridge: 0xFFFF, time: None, kind: Kind::AskUnnamed, mail: &[] };
        let p = bytes(&f);
        assert_eq!(decode(&p).unwrap(), f);
    }

    #[test]
    fn scan_packets_are_told_from_everything_else() {
        use crate::addr::Address;
        use crate::packet::{Header, PacketType, encode};
        let packet = |ptype, payload: &[u8]| {
            let mut out = [0u8; 64];
            let n = Header::new(ptype, Address([1; 16])).encode(&mut out).unwrap();
            out[n..n + payload.len()].copy_from_slice(payload);
            let _ = encode;
            heapless::Vec::<u8, 64>::from_slice(&out[..n + payload.len()]).unwrap()
        };
        assert!(is_scan(&packet(PacketType::Hello, &bytes(&ask()))));
        assert!(!is_scan(&packet(PacketType::Hello, &[1, 0, 0xFF, 0xFF])), "an ordinary hello");
        assert!(!is_scan(&packet(PacketType::Channel, &[0x81, 0, 0, 0, 1])), "another packet type");
        assert!(!is_scan(&[]));
    }

    #[test]
    fn plain_hello_is_not_a_scan_frame() {
        assert_eq!(decode(&[1, 0, 0xFF, 0xFF]), None);
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn truncated_frames_are_rejected() {
        let askers = heapless::Vec::from_slice(&[(2, 5i8)]).unwrap();
        let full = bytes(&Frame { role: 1, flags: 0, bridge: 7, time: Some((5, 1)), kind: Kind::Answer(askers), mail: &[] });
        for n in 0..full.len() {
            assert_eq!(decode(&full[..n]), None, "{n} bytes");
        }
        assert_eq!(decode(&[0x81, 0, 0, 0, 9]), None, "unknown kind");
        assert_eq!(decode(&[0x81, 0, 0, 0, 2, 5, 0, 0, 0]), None, "too many askers");
    }

    #[test]
    fn an_old_node_sees_an_unknown_role() {
        for role in 0..4 {
            let p = bytes(&Frame { role, ..ask() });
            assert_eq!(Role::from_u8(p[0]), None);
        }
    }

    #[test]
    fn movement_needs_a_real_distance_and_fades() {
        let (lat, lon) = (561_000_000, 102_000_000);
        let mut m = Movement::new();
        assert!(!m.update(lat, lon, 0), "the start");
        assert!(!m.update(lat + 20_000, lon, 60_000), "222 m is GPS noise");
        assert!(m.update(lat + 50_000, lon, 120_000));
        assert!(!m.update(0, 0, 120_000 + MOVING_MS), "no position, and long ago");
        assert!(!m.update(lat + 50_000, lon, 120_000 + 2 * MOVING_MS), "parked");
    }

    #[test]
    fn move_trigger_needs_distance_and_time() {
        let (lat, lon) = (561_000_000, 102_000_000);
        // 0.005 degrees of latitude is about 556 m.
        let north = lat + 50_000;
        let mut t = MoveTrigger::new();
        assert!(!t.due(lat, lon, 0), "the start");
        assert!(!t.due(north, lon, 30_000), "too soon");
        assert!(!t.due(lat + 20_000, lon, 61_000), "only 222 m");
        assert!(t.due(north, lon, 61_000));
        assert!(!t.due(north, lon, 200_000), "no further");
        // East-west distances are shorter in degrees: 0.007 degrees of longitude is about 434 m at 56 degrees north.
        assert!(!t.due(north, lon + 70_000, 200_000));
        assert!(t.due(north, lon + 90_000, 200_000), "about 558 m");
    }
}
