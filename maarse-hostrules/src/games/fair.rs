//! Fair randomness for games with dice or hidden letters. The games built so
//! far do not use it; docs/reference/games.md has the design and its limits.
//!
//! Each player makes a secret seed and from it a chain of values, where each
//! value is the hash of the next one. The first (the anchor) is sent when the
//! game starts; every later message of that player carries the next value,
//! which the other side checks against the previous one. So a player cannot
//! choose its values after the start, and nobody can know the other's next
//! value before it is sent.
//!
//! A random result mixes one value from each player, so neither can choose or
//! foresee it alone, and the values travel inside the moves.

use sha2::{Digest, Sha256};

/// Bytes in one chain value.
pub const LINK: usize = 16;
/// Values in a chain after the anchor: the most messages a player can send.
pub const TURNS: u16 = 512;

pub type Link = [u8; LINK];

fn hash(tag: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(tag);
    for p in parts {
        h.update((p.len() as u32).to_le_bytes());
        h.update(p);
    }
    h.finalize().into()
}

fn cut(h: [u8; 32]) -> Link {
    h[..LINK].try_into().unwrap()
}

/// Value `n` of the chain from `seed`: 0 is the anchor, [`TURNS`] the last.
pub fn link(seed: &[u8; 32], n: u16) -> Option<Link> {
    if n > TURNS {
        return None;
    }
    let mut v = cut(hash(b"maarse-games seed", &[seed]));
    for _ in n..TURNS {
        v = cut(hash(b"maarse-games link", &[&v]));
    }
    Some(v)
}

/// Is `next` the value that follows `previous` in the sender's chain?
pub fn follows(previous: &Link, next: &Link) -> bool {
    cut(hash(b"maarse-games link", &[next])) == *previous
}

/// A stream of numbers from everything that was mixed in.
pub struct Stream {
    key: [u8; 32],
    block: [u8; 32],
    used: usize,
    counter: u32,
}

impl Stream {
    /// `parts` must hold the game ID, the draw number and one value of each
    /// player (for hidden letters: the drawer's seed and the other's value).
    pub fn new(parts: &[&[u8]]) -> Self {
        Stream { key: hash(b"maarse-games draw", parts), block: [0; 32], used: 32, counter: 0 }
    }

    fn byte(&mut self) -> u8 {
        if self.used == 32 {
            self.block = hash(b"maarse-games block", &[&self.key, &self.counter.to_le_bytes()]);
            self.counter += 1;
            self.used = 0;
        }
        self.used += 1;
        self.block[self.used - 1]
    }

    /// A number from 0 to `n - 1`, all equally likely.
    pub fn below(&mut self, n: u16) -> u16 {
        assert!(n > 0);
        let n = n as u32;
        let limit = 0x1_0000 - 0x1_0000 % n;
        loop {
            let v = u16::from_le_bytes([self.byte(), self.byte()]) as u32;
            if v < limit {
                return (v % n) as u16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_checks_every_value_and_refuses_another() {
        let seed = [7; 32];
        let anchor = link(&seed, 0).unwrap();
        let one = link(&seed, 1).unwrap();
        let two = link(&seed, 2).unwrap();
        assert!(follows(&anchor, &one) && follows(&one, &two));
        assert!(!follows(&anchor, &two), "a skipped value");
        assert!(!follows(&anchor, &link(&[8; 32], 1).unwrap()), "a value chosen later");
        assert!(link(&seed, TURNS + 1).is_none());
    }

    #[test]
    fn both_values_decide_and_the_numbers_are_even() {
        let (a, b) = ([1u8; LINK], [2u8; LINK]);
        let roll = |a: &Link, b: &Link, turn: u16| {
            let mut s = Stream::new(&[b"game", &turn.to_le_bytes(), a, b]);
            (s.below(6) + 1, s.below(6) + 1)
        };
        assert_eq!(roll(&a, &b, 1), roll(&a, &b, 1), "both sides get the same dice");
        assert!((0..40).any(|t| roll(&[3; LINK], &b, t) != roll(&a, &b, t)), "the first value counts");
        assert!((0..40).any(|t| roll(&a, &[3; LINK], t) != roll(&a, &b, t)), "the second value counts");
        let mut counts = [0u32; 6];
        let mut s = Stream::new(&[b"many"]);
        for _ in 0..60_000 {
            counts[s.below(6) as usize] += 1;
        }
        assert!(counts.iter().all(|c| (9_500..10_500).contains(c)), "{counts:?}");
    }
}
