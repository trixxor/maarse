//! Transfer protocol of the fast firmware update (the GFSK window).
//!
//! The image is sent whole, in blocks, block after block. A block's bytes (the
//! compressed block on ESP32, the plain block on nRF52) are cut into
//! fragments that are sent back to back without acknowledgements; then the
//! sender polls, and the receiver says which block it wants and which of its
//! fragments are missing. Only those are sent again. The receiver writes a
//! finished block to flash before it answers, so no packet arrives while the
//! CPU is stopped by a flash write.
//!
//! This module only moves bytes. Authorisation, the radio switch and the
//! check of the finished image against the signed manifest are the caller's.

/// Largest GFSK payload of the radio.
pub const MAX_FRAME: usize = 255;
const DATA_HEADER: usize = 8;
/// Data bytes in a full fragment (a multiple of 4).
pub const FRAGMENT: usize = (MAX_FRAME - DATA_HEADER) & !3;
/// Largest block (bytes on the air) the fragment mask can describe.
pub const MAX_BLOCK: usize = 128 * FRAGMENT;

const DATA: u8 = 1;
const POLL: u8 = 2;
const STATUS: u8 = 3;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Frame<'a> {
    /// One fragment: `len` is the length of the whole block on the air.
    Data { session: u16, block: u16, fragment: u8, len: u16, data: &'a [u8] },
    /// "Where are you?"
    Poll { session: u16 },
    /// The block the receiver wants next (the block count when it has them
    /// all) and the fragments of it that are missing, one bit each.
    Status { session: u16, block: u16, missing: u128 },
}

/// Number of fragments of a block of `len` bytes.
pub fn fragments(len: usize) -> usize {
    len.div_ceil(FRAGMENT)
}

/// Fragment `i` of a block.
pub fn fragment(block: &[u8], i: usize) -> &[u8] {
    &block[i * FRAGMENT..block.len().min((i + 1) * FRAGMENT)]
}

fn all(n: usize) -> u128 {
    if n >= 128 { u128::MAX } else { (1 << n) - 1 }
}

impl<'a> Frame<'a> {
    /// Writes the frame into `out` and returns its length.
    pub fn encode(&self, out: &mut [u8; MAX_FRAME]) -> usize {
        match *self {
            Frame::Data { session, block, fragment, len, data } => {
                out[0] = DATA;
                out[1..3].copy_from_slice(&session.to_le_bytes());
                out[3..5].copy_from_slice(&block.to_le_bytes());
                out[5] = fragment;
                out[6..8].copy_from_slice(&len.to_le_bytes());
                let n = data.len().min(FRAGMENT);
                out[DATA_HEADER..DATA_HEADER + n].copy_from_slice(&data[..n]);
                DATA_HEADER + n
            }
            Frame::Poll { session } => {
                out[0] = POLL;
                out[1..3].copy_from_slice(&session.to_le_bytes());
                3
            }
            Frame::Status { session, block, missing } => {
                out[0] = STATUS;
                out[1..3].copy_from_slice(&session.to_le_bytes());
                out[3..5].copy_from_slice(&block.to_le_bytes());
                out[5..21].copy_from_slice(&missing.to_le_bytes());
                21
            }
        }
    }

    pub fn decode(b: &'a [u8]) -> Option<Self> {
        let u16_at = |i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]));
        let session = u16_at(1)?;
        match *b.first()? {
            DATA if b.len() > DATA_HEADER && b.len() <= DATA_HEADER + FRAGMENT => Some(Frame::Data {
                session,
                block: u16_at(3)?,
                fragment: b[5],
                len: u16_at(6)?,
                data: &b[DATA_HEADER..],
            }),
            POLL if b.len() == 3 => Some(Frame::Poll { session }),
            STATUS if b.len() == 21 => Some(Frame::Status {
                session,
                block: u16_at(3)?,
                missing: u128::from_le_bytes(b[5..21].try_into().ok()?),
            }),
            _ => None,
        }
    }
}

/// The receiving node. It assembles one block at a time in a buffer the
/// caller owns.
pub struct Receiver {
    session: u16,
    blocks: u16,
    next: u16,
    len: usize,
    have: u128,
}

impl Receiver {
    /// `first`: the block to start at (after an interrupted attempt).
    pub fn new(session: u16, blocks: u16, first: u16) -> Self {
        Self { session, blocks, next: first.min(blocks), len: 0, have: 0 }
    }

    /// The block being received; equals the block count when all are written.
    pub fn next(&self) -> u16 {
        self.next
    }

    pub fn done(&self) -> bool {
        self.next == self.blocks
    }

    /// Takes a frame. For a `Poll` the answer to send is returned.
    pub fn handle(&mut self, frame: &Frame, buf: &mut [u8]) -> Option<Frame<'static>> {
        match *frame {
            Frame::Poll { session } if session == self.session => Some(self.status()),
            Frame::Data { session, block, fragment, len, data } if session == self.session && block == self.next => {
                let (len, i) = (len as usize, fragment as usize);
                if self.done() || len == 0 || len > buf.len() || len > MAX_BLOCK || i >= fragments(len) {
                    return None;
                }
                if data.len() != FRAGMENT.min(len - i * FRAGMENT) {
                    return None;
                }
                // A different length means the sender packed the block anew: start over.
                if len != self.len {
                    self.len = len;
                    self.have = 0;
                }
                buf[i * FRAGMENT..i * FRAGMENT + data.len()].copy_from_slice(data);
                self.have |= 1 << i;
                None
            }
            _ => None,
        }
    }

    /// The length of the block in the buffer, once it is complete. The caller
    /// writes it and then calls [`Self::written`], or [`Self::reject`].
    pub fn ready(&self) -> Option<usize> {
        (self.len > 0 && self.have == all(fragments(self.len))).then_some(self.len)
    }

    pub fn written(&mut self) {
        self.next += 1;
        self.len = 0;
        self.have = 0;
    }

    /// The block could not be unpacked: ask for all of it again.
    pub fn reject(&mut self) {
        self.len = 0;
        self.have = 0;
    }

    pub fn status(&self) -> Frame<'static> {
        // Nothing received yet: the length is unknown, so everything is missing.
        let missing = match self.len {
            0 => u128::MAX,
            len => all(fragments(len)) & !self.have,
        };
        Frame::Status { session: self.session, block: self.next, missing: if self.done() { 0 } else { missing } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a whole transfer, losing every frame that `lose` picks.
    fn transfer(blocks: &[&[u8]], mut lose: impl FnMut(u32) -> bool) -> u32 {
        let mut rx = Receiver::new(7, blocks.len() as u16, 0);
        let mut buf = [0u8; 4096];
        let mut sent = 0u32;
        let mut wire = [0u8; MAX_FRAME];
        let mut want = (0u16, u128::MAX);
        while (want.0 as usize) < blocks.len() {
            let (block, missing) = want;
            let data = blocks[block as usize];
            for i in 0..fragments(data.len()) {
                if missing & (1 << i) == 0 {
                    continue;
                }
                let f = Frame::Data { session: 7, block, fragment: i as u8, len: data.len() as u16, data: fragment(data, i) };
                let n = f.encode(&mut wire);
                sent += 1;
                if !lose(sent) {
                    rx.handle(&Frame::decode(&wire[..n]).unwrap(), &mut buf);
                    if let Some(len) = rx.ready() {
                        assert_eq!(&buf[..len], data);
                        rx.written();
                    }
                }
            }
            // Poll until an answer gets through.
            loop {
                sent += 1;
                if lose(sent) {
                    continue;
                }
                let answer = rx.handle(&Frame::Poll { session: 7 }, &mut buf).unwrap();
                sent += 1;
                if lose(sent) {
                    continue;
                }
                let n = answer.encode(&mut wire);
                let Some(Frame::Status { block, missing, .. }) = Frame::decode(&wire[..n]) else { panic!() };
                want = (block, missing);
                break;
            }
        }
        assert!(rx.done());
        sent
    }

    /// Loses `percent` of the frames, repeatably but without a pattern.
    fn loss(percent: u32) -> impl FnMut(u32) -> bool {
        let mut x = 0x1234_5678u32;
        move |_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x % 100 < percent
        }
    }

    fn blocks() -> [[u8; 4096]; 20] {
        core::array::from_fn(|b| core::array::from_fn(|i| (i * 31 + b * 7) as u8))
    }

    #[test]
    fn whole_image_arrives_despite_loss() {
        let data = blocks();
        let list: [&[u8]; 20] = core::array::from_fn(|i| &data[i][..4096 - i * 3]);
        let clean = transfer(&list, |_| false);
        // About one frame in ten lost: little more than a tenth extra on the air.
        let lossy = transfer(&list, loss(10));
        assert!(lossy > clean && lossy < clean * 13 / 10, "{clean} {lossy}");
        // Heavy loss still finishes.
        transfer(&list, loss(50));
    }

    #[test]
    fn foreign_and_malformed_frames_change_nothing() {
        let mut rx = Receiver::new(7, 2, 0);
        let mut buf = [0u8; 512];
        let data = [1u8; FRAGMENT];
        for f in [
            Frame::Data { session: 8, block: 0, fragment: 0, len: FRAGMENT as u16, data: &data }, // other session
            Frame::Data { session: 7, block: 1, fragment: 0, len: FRAGMENT as u16, data: &data }, // not the wanted block
            Frame::Data { session: 7, block: 0, fragment: 9, len: FRAGMENT as u16, data: &data }, // no such fragment
            Frame::Data { session: 7, block: 0, fragment: 0, len: 600, data: &data },             // longer than the buffer
            Frame::Data { session: 7, block: 0, fragment: 0, len: 100, data: &data },             // data does not fit the length
        ] {
            assert_eq!(rx.handle(&f, &mut buf), None);
        }
        assert_eq!(rx.ready(), None);
        assert_eq!(rx.status(), Frame::Status { session: 7, block: 0, missing: u128::MAX });
        for junk in [&[][..], &[1, 0, 0][..], &[3, 7, 0, 0][..], &[9, 7, 0][..]] {
            assert_eq!(Frame::decode(junk), None);
        }
    }
}
