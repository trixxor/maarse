//! A sensor that keeps its readings on a server: where to send them and the
//! key to lock them with.
//!
//! ```text
//! link   = server address (16) | reading key (32) | fields x (bit offset u16 | bits | format)
//! report = 6 | alarm | sealed box holding a report, a calibration or a day
//! ```

use super::daily::{Field, MAX_FIELDS};
use heapless::Vec;

pub const OP_SEALED: u8 = 6;
/// Least seconds between two plain readings to a server.
pub const MIN_GAP_S: u32 = 600;
pub const LINK_MAX: usize = 48 + MAX_FIELDS * 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub server: [u8; 16],
    pub key: [u8; 32],
    /// The numbers to summarize each day.
    pub fields: Vec<Field, MAX_FIELDS>,
}

impl Link {
    pub fn to_bytes(&self) -> Vec<u8, LINK_MAX> {
        let mut v = Vec::new();
        let _ = v.extend_from_slice(&self.server);
        let _ = v.extend_from_slice(&self.key);
        for f in &self.fields {
            let [a, b] = f.bit_off.to_le_bytes();
            let _ = v.extend_from_slice(&[a, b, f.bits, f.signed as u8 | (f.little as u8) << 1]);
        }
        v
    }

    pub fn from_bytes(b: &[u8]) -> Option<Link> {
        let server = b.get(..16)?.try_into().ok()?;
        let key = b.get(16..48)?.try_into().ok()?;
        let rest = &b[48..];
        if rest.len() % 4 != 0 || rest.len() / 4 > MAX_FIELDS {
            return None;
        }
        let fields = rest.chunks_exact(4).map(|c| Field { bit_off: u16::from_le_bytes([c[0], c[1]]), bits: c[2], signed: c[3] & 1 != 0, little: c[3] & 2 != 0 }).collect();
        Some(Link { server, key, fields })
    }

    /// How many cycles pass between two plain readings: what the program asks
    /// for, but not more often than [`MIN_GAP_S`].
    pub fn every(every: u8, interval_s: u16) -> u32 {
        match every {
            0 => 0,
            n => (n as u32).max(MIN_GAP_S.div_ceil(interval_s.max(1) as u32)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_survives_its_bytes_and_readings_are_spaced() {
        let mut fields = Vec::new();
        fields.push(Field { bit_off: 16, bits: 16, signed: true, little: true }).unwrap();
        let link = Link { server: [1; 16], key: [2; 32], fields };
        assert_eq!(Link::from_bytes(&link.to_bytes()), Some(link));
        assert_eq!(Link::from_bytes(&[0; 47]), None);
        assert_eq!(Link::every(1, 60), 10);
        assert_eq!(Link::every(1, 900), 1);
        assert_eq!(Link::every(0, 60), 0);
    }
}
