//! A small raw-deflate (RFC 1951) decoder for the compressed blocks of the fast
//! firmware update on ESP32. It needs no heap and about 2 KB of stack: the
//! whole output buffer is its window, which suits blocks that were compressed
//! one by one. (miniz_oxide's decoder state alone is about 11 KB, more than
//! the Heltec's spare stack.) The algorithm is the one of zlib's `puff`.

const MAX_BITS: usize = 15;

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    have: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<u32> {
        while self.have < n {
            self.buf |= (*self.data.get(self.pos)? as u32) << self.have;
            self.pos += 1;
            self.have += 8;
        }
        let v = self.buf & ((1u32 << n) - 1);
        self.buf >>= n;
        self.have -= n;
        Some(v)
    }
}

/// A canonical Huffman code: how many codes of each length, and the symbols in
/// code order. `N` is the number of symbols of the alphabet.
struct Huffman<const N: usize> {
    count: [u16; MAX_BITS + 1],
    symbol: [u16; N],
}

impl<const N: usize> Huffman<N> {
    /// Builds the code from the code length of every symbol (0 = unused).
    /// `None` for an over-subscribed set of lengths.
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut h = Huffman { count: [0; MAX_BITS + 1], symbol: [0; N] };
        for &l in lengths {
            *h.count.get_mut(l as usize)? += 1;
        }
        let mut left = 1i32;
        for len in 1..=MAX_BITS {
            left = left * 2 - h.count[len] as i32;
            if left < 0 {
                return None;
            }
        }
        let mut offs = [0u16; MAX_BITS + 1];
        for len in 1..MAX_BITS {
            offs[len + 1] = offs[len] + h.count[len];
        }
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                *h.symbol.get_mut(offs[l as usize] as usize)? = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Some(h)
    }

    fn decode(&self, bits: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0u32, 0u32, 0u32);
        for len in 1..=MAX_BITS {
            code |= bits.take(1)?;
            let count = self.count[len] as u32;
            if code < first + count {
                return self.symbol.get((index + code - first) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
/// Order in which the code lengths of the code length code are stored.
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// The compressed data of one deflate block with the given codes.
fn block(bits: &mut Bits, out: &mut [u8], mut n: usize, lit: &Huffman<288>, dist: &Huffman<30>) -> Option<usize> {
    loop {
        let sym = lit.decode(bits)? as usize;
        if sym < 256 {
            *out.get_mut(n)? = sym as u8;
            n += 1;
        } else if sym == 256 {
            return Some(n);
        } else {
            let i = sym - 257;
            let len = *LEN_BASE.get(i)? as usize + bits.take(LEN_EXTRA[i] as u32)? as usize;
            let d = dist.decode(bits)? as usize;
            let back = *DIST_BASE.get(d)? as usize + bits.take(DIST_EXTRA[d] as u32)? as usize;
            if back > n || n + len > out.len() {
                return None;
            }
            for _ in 0..len {
                out[n] = out[n - back];
                n += 1;
            }
        }
    }
}

#[inline(never)]
fn fixed(bits: &mut Bits, out: &mut [u8], n: usize) -> Option<usize> {
    let mut lengths = [8u8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    let lit = Huffman::<288>::new(&lengths)?;
    let dist = Huffman::<30>::new(&[5; 30])?;
    block(bits, out, n, &lit, &dist)
}

#[inline(never)]
fn dynamic(bits: &mut Bits, out: &mut [u8], n: usize) -> Option<usize> {
    let nlit = bits.take(5)? as usize + 257;
    let ndist = bits.take(5)? as usize + 1;
    let ncode = bits.take(4)? as usize + 4;
    if nlit > 286 || ndist > 30 {
        return None;
    }
    let mut lengths = [0u8; 286 + 30];
    for &i in ORDER.iter().take(ncode) {
        lengths[i] = bits.take(3)? as u8;
    }
    let codes = Huffman::<19>::new(&lengths[..19])?;
    lengths = [0; 316];
    let mut i = 0;
    while i < nlit + ndist {
        let sym = codes.decode(bits)? as u8;
        let (value, times) = match sym {
            0..=15 => (sym, 1),
            16 => (*lengths.get(i.checked_sub(1)?)?, 3 + bits.take(2)? as usize),
            17 => (0, 3 + bits.take(3)? as usize),
            _ => (0, 11 + bits.take(7)? as usize),
        };
        if i + times > nlit + ndist {
            return None;
        }
        lengths[i..i + times].fill(value);
        i += times;
    }
    let lit = Huffman::<288>::new(&lengths[..nlit])?;
    let dist = Huffman::<30>::new(&lengths[nlit..nlit + ndist])?;
    block(bits, out, n, &lit, &dist)
}

/// Decompresses a raw deflate stream into `out` and returns its length.
/// `None` for damaged or truncated data and for output that does not fit.
pub fn inflate(data: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut bits = Bits { data, pos: 0, buf: 0, have: 0 };
    let mut n = 0;
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                // Stored: the rest of the current byte is padding.
                bits.buf = 0;
                bits.have = 0;
                let len = bits.take(16)? as usize;
                if bits.take(16)? as usize != len ^ 0xFFFF {
                    return None;
                }
                let src = data.get(bits.pos..bits.pos + len)?;
                out.get_mut(n..n + len)?.copy_from_slice(src);
                bits.pos += len;
                n += len;
            }
            1 => n = fixed(&mut bits, out, n)?,
            2 => n = dynamic(&mut bits, out, n)?,
            _ => return None,
        }
        if last == 1 {
            return Some(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec;
    use std::vec::Vec;

    fn noise(n: usize, mut x: u32) -> Vec<u8> {
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    #[test]
    fn matches_a_real_compressor() {
        let mut mixed = noise(3000, 5);
        for i in 0..8192 - 3000 {
            let b = mixed[i % 700] ^ (i % 13 == 0) as u8;
            mixed.push(b);
        }
        let text: Vec<u8> = b"the quick brown fox jumps over the lazy dog. ".iter().cycle().take(8192).copied().collect();
        for data in [Vec::new(), vec![7], vec![0; 8192], noise(8192, 1), text, mixed] {
            for level in [0, 1, 6, 10] {
                let packed = miniz_oxide::deflate::compress_to_vec(&data, level);
                let mut out = vec![0u8; data.len()];
                assert_eq!(inflate(&packed, &mut out), Some(data.len()), "level {level}, {} bytes", data.len());
                assert_eq!(out, data);
            }
        }
    }

    #[test]
    fn damaged_data_is_refused_without_panic() {
        let data: Vec<u8> = (0..4000u32).map(|i| (i * i / 7) as u8).collect();
        let packed = miniz_oxide::deflate::compress_to_vec(&data, 9);
        let mut out = vec![0u8; data.len()];
        assert_eq!(inflate(&packed[..packed.len() / 2], &mut out), None);
        assert_eq!(inflate(&packed, &mut out[..100]), None);
        for i in 0..packed.len().min(600) {
            for bit in [1u8, 0x10, 0x80] {
                let mut bad = packed.clone();
                bad[i] ^= bit;
                let _ = inflate(&bad, &mut out);
            }
        }
        for seed in 1..400 {
            let _ = inflate(&noise(300, seed), &mut out);
        }
    }
}
