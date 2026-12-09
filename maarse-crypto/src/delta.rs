//! Packed firmware blocks: a new image described as pieces of the firmware
//! the node already runs, plus the bytes that are really new. Meant for the
//! fast radio update, where airtime is what costs.
//!
//! The image is cut into [`BLOCK`]-byte blocks that are packed independently,
//! so they can arrive in any order and be sent again one by one. Decoding
//! needs no working memory: the old image is read straight from flash.
//!
//! Nothing here is trusted. The finished image is still checked against the
//! signed manifest (SHA-256) before it is installed; a wrong or hostile block
//! can only make that check fail.
//!
//! Format of a packed block, a list of operations:
//!
//! | tag | meaning | followed by |
//! |---|---|---|
//! | `0x00..=0x7F` | `tag + 1` literal bytes | the bytes |
//! | `0x80..=0xBF` | copy from the old image at the same shift as the last copy | length extension |
//! | `0xC0..=0xFF` | copy from the old image | length extension, 3-byte old offset (LE) |
//!
//! Copy length is `(tag & 0x3F) + 3`; when `tag & 0x3F` is 63 a `u16` (LE)
//! follows and is added. The shift (old offset minus new offset) starts at 0
//! in every block. A block that does not get shorter is sent as it is: a
//! packed length equal to the block length means "stored".

/// Size of one block of the new image.
pub const BLOCK: usize = 4096;

const MIN_COPY: usize = 3;
const LONG: usize = 63;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum DeltaError {
    /// The packed data ends in the middle of an operation or leaves the block short.
    Truncated,
    /// An operation would write past the block or read outside the old image.
    OutOfRange,
}

/// Unpacks one block into `out`, which must have exactly the block's length.
/// `offset` is where the block starts in the new image; `old` is the running
/// firmware (empty if there is nothing to copy from).
pub fn unpack(packed: &[u8], old: &[u8], offset: usize, out: &mut [u8]) -> Result<(), DeltaError> {
    if packed.len() == out.len() {
        out.copy_from_slice(packed);
        return Ok(());
    }
    let mut p = 0;
    let mut n = 0;
    let mut shift: isize = 0;
    let take = |p: &mut usize, len: usize| -> Result<&[u8], DeltaError> {
        let s = packed.get(*p..*p + len).ok_or(DeltaError::Truncated)?;
        *p += len;
        Ok(s)
    };
    while n < out.len() {
        let tag = take(&mut p, 1)?[0];
        if tag < 0x80 {
            let len = tag as usize + 1;
            let src = take(&mut p, len)?;
            out.get_mut(n..n + len).ok_or(DeltaError::OutOfRange)?.copy_from_slice(src);
            n += len;
            continue;
        }
        let mut len = (tag & 0x3F) as usize + MIN_COPY;
        if (tag & 0x3F) as usize == LONG {
            let e = take(&mut p, 2)?;
            len += u16::from_le_bytes([e[0], e[1]]) as usize;
        }
        if tag >= 0xC0 {
            let o = take(&mut p, 3)?;
            let at = u32::from_le_bytes([o[0], o[1], o[2], 0]) as isize;
            shift = at - (offset + n) as isize;
        }
        let from = usize::try_from((offset + n) as isize + shift).map_err(|_| DeltaError::OutOfRange)?;
        let src = old.get(from..from + len).ok_or(DeltaError::OutOfRange)?;
        out.get_mut(n..n + len).ok_or(DeltaError::OutOfRange)?.copy_from_slice(src);
        n += len;
    }
    if p != packed.len() {
        return Err(DeltaError::Truncated);
    }
    Ok(())
}

#[cfg(any(test, feature = "delta-encode"))]
pub use encode::Packer;

#[cfg(any(test, feature = "delta-encode"))]
mod encode {
    extern crate std;
    use super::{BLOCK, LONG, MIN_COPY};
    use std::collections::HashMap;
    use std::vec::Vec;

    /// Bytes looked up in the old image; shorter matches only count at the same shift.
    const KEY: usize = 8;
    /// Places remembered per key.
    const CANDIDATES: usize = 16;

    /// Packs blocks of a new image against an old one (host side).
    pub struct Packer<'a> {
        old: &'a [u8],
        index: HashMap<&'a [u8], Vec<u32>>,
    }

    impl<'a> Packer<'a> {
        /// `old` may be empty: every block is then stored or only literals.
        pub fn new(old: &'a [u8]) -> Self {
            let mut index: HashMap<&[u8], Vec<u32>> = HashMap::new();
            // Offsets are 3 bytes: anything past 16 MiB cannot be referred to.
            for (i, key) in old.windows(KEY).enumerate().take(1 << 24) {
                let v = index.entry(key).or_default();
                if v.len() < CANDIDATES {
                    v.push(i as u32);
                }
            }
            Self { old, index }
        }

        /// Packs the block of `new` that starts at `offset`. Never longer than the block.
        pub fn pack(&self, new: &[u8], offset: usize) -> Vec<u8> {
            let end = (offset + BLOCK).min(new.len());
            let block = &new[offset..end];
            let mut out = Vec::new();
            let mut literals = offset;
            let mut i = offset;
            let mut shift: isize = 0;
            let matching = |i: usize, from: usize| {
                new[i..end].iter().zip(self.old.get(from..).unwrap_or(&[])).take_while(|(a, b)| a == b).count()
            };
            while i < end {
                let same_from = usize::try_from(i as isize + shift).ok();
                let same = same_from.map_or(0, |f| matching(i, f));
                let (mut best, mut at) = (0, 0);
                if i + KEY <= end {
                    for &c in self.index.get(&new[i..i + KEY]).map_or(&[][..], Vec::as_slice) {
                        let n = matching(i, c as usize);
                        if n > best {
                            (best, at) = (n, c as usize);
                        }
                    }
                }
                let (len, jump) = if same >= MIN_COPY && same + 3 >= best {
                    (same, None)
                } else if best >= KEY {
                    (best, Some(at))
                } else {
                    i += 1;
                    continue;
                };
                flush(&mut out, &new[literals..i]);
                let base: u8 = if jump.is_some() { 0xC0 } else { 0x80 };
                let short = len - MIN_COPY;
                if short < LONG {
                    out.push(base | short as u8);
                } else {
                    out.push(base | LONG as u8);
                    out.extend_from_slice(&((short - LONG) as u16).to_le_bytes());
                }
                if let Some(at) = jump {
                    out.extend_from_slice(&(at as u32).to_le_bytes()[..3]);
                    shift = at as isize - i as isize;
                }
                i += len;
                literals = i;
            }
            flush(&mut out, &new[literals..end]);
            if out.len() >= block.len() { block.to_vec() } else { out }
        }
    }

    fn flush(out: &mut Vec<u8>, literals: &[u8]) {
        for run in literals.chunks(128) {
            out.push(run.len() as u8 - 1);
            out.extend_from_slice(run);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// Repeatable pseudo-random bytes.
    fn noise(len: usize, mut x: u32) -> Vec<u8> {
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect()
    }

    fn roundtrip(old: &[u8], new: &[u8]) -> usize {
        let packer = Packer::new(old);
        let mut total = 0;
        // Backwards on purpose: blocks must not depend on each other.
        for offset in (0..new.len()).step_by(BLOCK).rev() {
            let packed = packer.pack(new, offset);
            let mut out = vec![0; BLOCK.min(new.len() - offset)];
            assert!(packed.len() <= out.len());
            unpack(&packed, old, offset, &mut out).unwrap();
            assert_eq!(out, new[offset..offset + out.len()]);
            total += packed.len();
        }
        total
    }

    /// Real firmware images: MAARSE_DELTA_OLD=a.bin MAARSE_DELTA_NEW=b.bin
    /// cargo test --release -p maarse-crypto delta -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_images() {
        let read = |k| std::fs::read(std::env::var(k).unwrap()).unwrap();
        let (old, new) = (read("MAARSE_DELTA_OLD"), read("MAARSE_DELTA_NEW"));
        let total = roundtrip(&old, &new);
        std::println!("{} bytes -> {} ({} %)", new.len(), total, total * 100 / new.len());
    }

    #[test]
    fn moved_and_patched_code_packs_small() {
        let old = noise(40_000, 1);
        let mut new = old.clone();
        new.splice(5_000..5_000, noise(300, 2)); // inserted code moves everything after it
        for i in (6_000..new.len()).step_by(500) {
            new[i] ^= 0x55; // patched addresses
        }
        assert!(roundtrip(&old, &new) < new.len() / 20);
    }

    #[test]
    fn unrelated_or_missing_old_image_is_stored() {
        let new = noise(10_000, 3);
        assert_eq!(roundtrip(&noise(10_000, 4), &new), new.len());
        assert_eq!(roundtrip(&[], &new), new.len());
    }

    #[test]
    fn long_runs_and_short_last_block() {
        let old = vec![0xFF; 20_000];
        let new = vec![0xFF; BLOCK + 17];
        assert!(roundtrip(&old, &new) < 40);
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        let old = noise(8_000, 5);
        let mut out = vec![0; BLOCK];
        for bad in [
            &[][..],
            &[0x7F, 1, 2][..],                 // literals cut off
            &[0xC0, 0xFF, 0xFF, 0xFF][..],     // old offset outside
            &[0xBF, 0xFF][..],                 // length extension cut off
            &[0xBF, 0xFF, 0xFF][..],           // copy past the block
        ] {
            assert!(unpack(bad, &old, 0, &mut out).is_err());
        }
        for seed in 1..500 {
            let junk = noise(seed as usize % 300, seed);
            let _ = unpack(&junk, &old, seed as usize * 7, &mut out);
        }
    }
}
