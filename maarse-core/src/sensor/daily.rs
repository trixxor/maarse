//! Daily summary of a sensor's numbers: lowest, average and highest.
//!
//! The node keeps it in the raw units of its report, the same numbers its
//! limits are compared with. The receiver turns them into degrees and volts.
//!
//! ```text
//! day = 5 | program crc (u16) | fields | fields x (min | average | max, i32)
//! ```

use super::program::extract;
use heapless::Vec;

pub const OP_DAY: u8 = 5;
pub const DAY_S: u32 = 86_400;
pub const MAX_FIELDS: usize = 6;
/// Longest summary message.
pub const MAX_DAY: usize = 4 + MAX_FIELDS * 12;
/// Bytes of [`Day::to_bytes`].
pub const DAY_LEN: usize = 4 + MAX_FIELDS * 18;

/// Where a number is in a report's bytes (as in a trigger).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub bit_off: u16,
    pub bits: u8,
    pub signed: bool,
    pub little: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sum {
    min: i32,
    max: i32,
    total: i64,
    count: u16,
}

/// The day that is running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Day {
    /// When it started, plus one (0: not started).
    start: u32,
    sums: [Sum; MAX_FIELDS],
}

impl Day {
    /// Adds one cycle's bytes. A number that could not be read is left out.
    pub fn add(&mut self, fields: &[Field], now_s: u32, raw: &[u8]) {
        if self.start == 0 {
            self.start = now_s.saturating_add(1);
        }
        for (f, s) in fields.iter().zip(&mut self.sums) {
            let Some(v) = extract(raw, f.bit_off, f.bits, f.signed, f.little) else { continue };
            let v = v.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            if s.count == 0 {
                (s.min, s.max) = (v, v);
            }
            if s.count < u16::MAX {
                (s.min, s.max) = (s.min.min(v), s.max.max(v));
                s.total += v as i64;
                s.count += 1;
            }
        }
    }

    /// When a day has passed: its message, and a new day starts.
    pub fn close(&mut self, fields: usize, now_s: u32, crc: u16) -> Option<Vec<u8, MAX_DAY>> {
        if self.start == 0 || now_s.wrapping_sub(self.start - 1) < DAY_S {
            return None;
        }
        let n = fields.min(MAX_FIELDS);
        let mut m = Vec::new();
        m.extend_from_slice(&[OP_DAY, crc as u8, (crc >> 8) as u8, n as u8]).ok()?;
        for s in &self.sums[..n] {
            // A number never read is told as "lowest above highest".
            let (min, avg, max) = if s.count == 0 { (1, 0, 0) } else { (s.min, (s.total / s.count as i64) as i32, s.max) };
            for v in [min, avg, max] {
                m.extend_from_slice(&v.to_le_bytes()).ok()?;
            }
        }
        *self = Day::default();
        Some(m)
    }

    /// What a deep sleep keeps.
    pub fn to_bytes(&self) -> [u8; DAY_LEN] {
        let mut b = [0u8; DAY_LEN];
        b[..4].copy_from_slice(&self.start.to_le_bytes());
        for (s, c) in self.sums.iter().zip(b[4..].chunks_exact_mut(18)) {
            c[0..4].copy_from_slice(&s.min.to_le_bytes());
            c[4..8].copy_from_slice(&s.max.to_le_bytes());
            c[8..16].copy_from_slice(&s.total.to_le_bytes());
            c[16..18].copy_from_slice(&s.count.to_le_bytes());
        }
        b
    }

    pub fn from_bytes(b: &[u8]) -> Option<Day> {
        let b: &[u8; DAY_LEN] = b.try_into().ok()?;
        let mut d = Day { start: u32::from_le_bytes(b[..4].try_into().ok()?), ..Day::default() };
        for (s, c) in d.sums.iter_mut().zip(b[4..].chunks_exact(18)) {
            s.min = i32::from_le_bytes(c[0..4].try_into().ok()?);
            s.max = i32::from_le_bytes(c[4..8].try_into().ok()?);
            s.total = i64::from_le_bytes(c[8..16].try_into().ok()?);
            s.count = u16::from_le_bytes(c[16..18].try_into().ok()?);
        }
        Some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMP: Field = Field { bit_off: 0, bits: 16, signed: true, little: true };

    #[test]
    fn a_day_gives_lowest_average_and_highest() {
        let mut day = Day::default();
        for (i, v) in [-20i16, 10, 40].into_iter().enumerate() {
            day.add(&[TEMP], 100 + i as u32 * 600, &v.to_le_bytes());
        }
        assert_eq!(day.close(1, 100 + DAY_S - 1, 7), None);
        assert_eq!(Day::from_bytes(&day.to_bytes()), Some(day));
        let m = day.close(1, 100 + DAY_S, 7).unwrap();
        assert_eq!(&m[..4], &[OP_DAY, 7, 0, 1]);
        let n = |i: usize| i32::from_le_bytes(m[4 + i * 4..8 + i * 4].try_into().unwrap());
        assert_eq!((n(0), n(1), n(2)), (-20, 10, 40));
        assert_eq!(day, Day::default());
    }

    #[test]
    fn a_number_never_read_is_marked() {
        let mut day = Day::default();
        day.add(&[TEMP], 1, &[]);
        let m = day.close(1, 1 + DAY_S, 0).unwrap();
        assert_eq!(&m[4..8], &1i32.to_le_bytes());
        assert_eq!(&m[12..16], &0i32.to_le_bytes());
    }
}
