//! Transfer protocol of the fast firmware update (the GFSK window).
//!
//! The image is sent whole and as it is, block after block. A block is cut into
//! fragments that are sent back to back without acknowledgements; then the
//! sender polls, and the receiver says which block it wants and which of its
//! fragments are missing. Only those are sent again. The receiver writes a
//! finished block to flash before it answers, so no packet arrives while the
//! CPU is stopped by a flash write.
//!
//! This module only moves bytes: the frames, the radio profiles and the two
//! session loops ([`receive`] on the node being updated, [`send`] on the radio
//! next to the host). Authorisation, the radio itself ([`Link`]), flash and
//! the check of the finished image against the signed manifest are the
//! caller's.

/// Largest GFSK payload of the radio.
pub const MAX_FRAME: usize = 255;
const DATA_HEADER: usize = 8;
/// Data bytes in a full fragment (a multiple of 4).
pub const FRAGMENT: usize = (MAX_FRAME - DATA_HEADER) & !3;
/// Largest block (bytes on the air) the fragment mask can describe.
pub const MAX_BLOCK: usize = 128 * FRAGMENT;

// ---------- radio ----------

/// Centre of the 869.4-869.65 MHz band (10 % duty cycle, 500 mW e.r.p.).
pub const FREQ_HZ: u32 = 869_525_000;
/// `dbm` in `FastOtaStart` and `FastOtaSend`: send at the radio's own
/// configured LoRa power. On a board with an amplifier that setting is the
/// level into the amplifier, so a fixed number would not be right for it.
pub const DBM_OWN: i8 = i8::MIN;

/// The output power of a session, given what the command asked for.
pub fn session_dbm(asked: i8, own: i8) -> i8 {
    if asked == DBM_OWN { own } else { asked }
}
/// The duty cycle limit of that band.
pub const BAND_PERMILLE: u32 = 100;

/// A GFSK link setting (Gaussian BT 0.5). Chosen from the measurements in
/// `docs/maybe/gfsk-stage0-notes.md`.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub bitrate: u32,
    pub fdev_hz: u32,
    /// SX126x receiver bandwidth code (0x0A = 234.3 kHz, 0x12 = 187.2 kHz).
    pub rx_bw: u8,
    pub preamble_bits: u16,
    /// SX126x PA ramp code (0x02 = 40 us; 200 us lost up to 99 % at 20 m).
    pub ramp: u8,
}

/// Profile 0 is the normal one: about 3 dB more link margin than profile 1,
/// which is twice as fast and for a link known to be good.
pub const PROFILES: [Profile; 2] = [
    Profile { bitrate: 100_000, fdev_hz: 25_000, rx_bw: 0x12, preamble_bits: 64, ramp: 0x02 },
    Profile { bitrate: 200_000, fdev_hz: 20_000, rx_bw: 0x0A, preamble_bits: 64, ramp: 0x02 },
];

/// Sync word of the update frames.
pub const SYNC_WORD: [u8; 4] = [0x6A, 0xD3, 0x1C, 0xE5];

impl Profile {
    pub fn get(id: u8) -> Option<Profile> {
        PROFILES.get(id as usize).copied()
    }

    /// Time on the air of a frame with `len` payload bytes: preamble, sync
    /// word, length byte, payload and CRC.
    pub fn airtime_us(&self, len: usize) -> u32 {
        let bits = self.preamble_bits as u64 + 32 + 8 + 8 * len as u64 + 16;
        (bits * 1_000_000).div_ceil(self.bitrate as u64) as u32
    }

    /// What a sender needs of the duty cycle budget to send `wire_bytes` in
    /// `blocks` blocks, with a quarter added for what has to be sent again.
    pub fn estimate_us(&self, wire_bytes: u32, blocks: u16) -> u64 {
        let frames = (wire_bytes as u64).div_ceil(FRAGMENT as u64) + blocks as u64;
        let data = frames * self.airtime_us(DATA_HEADER) as u64 + wire_bytes as u64 * 8_000_000 / self.bitrate as u64;
        let polls = (blocks as u64 + 1) * self.airtime_us(3) as u64;
        (data + polls) * 5 / 4
    }
}

// ---------- blocks ----------

/// Block of the image: one flash sector.
pub const BLOCK: usize = 4096;
/// A block as it travels, with its CRC-32 behind it, and the size of a session
/// buffer. Still 17 fragments, so the check costs no extra frame.
pub const WIRE: usize = BLOCK + 4;

/// CRC-32 (IEEE). The radio's own 16 bit CRC does not cover a buffer that the
/// next packet overwrote before it was read; without this check one such
/// fragment would only show in the hash of the whole image.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, &b| (0..8).fold(crc ^ b as u32, |c, _| (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1))))
}

/// The CRC to put behind an image block (little-endian).
pub fn check_bytes(block: &[u8]) -> [u8; 4] {
    crc32(block).to_le_bytes()
}

/// The image block in `wire`, if its CRC is right.
pub fn open(wire: &[u8]) -> Option<&[u8]> {
    let (data, check) = wire.split_last_chunk::<4>()?;
    (check_bytes(data) == *check).then_some(data)
}

// ---------- session ----------

/// Without a valid frame for this long a session ends.
pub const IDLE_MS: u64 = 10_000;
/// No session lasts longer than this.
pub const TOTAL_MS: u64 = 300_000;
/// How long the receiver keeps answering after the last block.
const LINGER_MS: u64 = 1_000;
/// Pause between the last fragment and the poll. A poll is on the air for under
/// a millisecond, so one sent at once can be over before the receiver has read
/// the fragment before it; then one of the two is lost.
const GAP_MS: u32 = 2;
/// How long the sender waits for the answer to a poll.
const ANSWER_MS: u32 = 150;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum End {
    /// Every block has arrived and is stored.
    Done,
    /// Nothing from the other side for [`IDLE_MS`].
    Silent,
    /// [`TOTAL_MS`] passed.
    TooLong,
    /// The duty cycle budget does not allow another frame.
    Budget,
    /// The radio failed.
    Radio,
    /// Flash, the finished image or the host failed.
    Failed,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum LinkError {
    Budget,
    Radio,
}

/// The radio of a session, already switched to the update link.
#[allow(async_fn_in_trait)]
pub trait Link {
    fn now_ms(&self) -> u64;
    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError>;
    /// The next frame received within `timeout_ms`.
    async fn recv(&mut self, buf: &mut [u8; MAX_FRAME], timeout_ms: u32) -> Option<usize>;
}

/// What became of a received block.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Stored {
    Done,
    /// It is not what was expected: ask for it again.
    Again,
    Failed,
}

/// Where the receiver puts the blocks.
#[allow(async_fn_in_trait)]
pub trait Store {
    /// The buffer a block is assembled in.
    fn buffer(&mut self) -> &mut [u8];
    /// Stores block `block`; its bytes are the first `len` of the buffer.
    async fn store(&mut self, block: u16, len: usize) -> Stored;
}

/// Where the sender gets the blocks.
#[allow(async_fn_in_trait)]
pub trait Source {
    /// The bytes of block `block` as they go on the air (waits for the host).
    async fn block(&mut self, block: u16) -> Option<&[u8]>;
    /// The receiver has everything before `block`; `sent` frames so far, of
    /// which `again` were repeats.
    fn progress(&mut self, block: u16, sent: u32, again: u32);
}

/// The node being updated: takes blocks until it has them all.
pub async fn receive(link: &mut impl Link, store: &mut impl Store, session: u16, blocks: u16, first: u16) -> End {
    let mut rx = Receiver::new(session, blocks, first);
    let mut frame = [0u8; MAX_FRAME];
    let mut out = [0u8; MAX_FRAME];
    let started = link.now_ms();
    let mut heard = started;
    loop {
        let now = link.now_ms();
        let quiet = if rx.done() { LINGER_MS } else { IDLE_MS };
        if now.saturating_sub(heard) >= quiet {
            return if rx.done() { End::Done } else { End::Silent };
        }
        if now.saturating_sub(started) >= TOTAL_MS {
            return if rx.done() { End::Done } else { End::TooLong };
        }
        let Some(n) = link.recv(&mut frame, 200).await else { continue };
        let Some(f) = Frame::decode(&frame[..n]) else { continue };
        if f.session() != session {
            continue;
        }
        heard = link.now_ms();
        if let Some(answer) = rx.handle(&f, store.buffer()) {
            let len = answer.encode(&mut out);
            match link.send(&out[..len]).await {
                Ok(()) => {}
                Err(LinkError::Budget) => return End::Budget,
                Err(LinkError::Radio) => return End::Radio,
            }
        }
        if let Some(len) = rx.ready() {
            match store.store(rx.next(), len).await {
                Stored::Done => rx.written(),
                Stored::Again => rx.reject(),
                Stored::Failed => return End::Failed,
            }
            heard = link.now_ms();
        }
    }
}

/// The radio next to the host: sends the blocks the receiver asks for.
pub async fn send(link: &mut impl Link, source: &mut impl Source, session: u16, blocks: u16) -> End {
    let mut frame = [0u8; MAX_FRAME];
    let mut out = [0u8; MAX_FRAME];
    let started = link.now_ms();
    let mut heard = started;
    let (mut sent, mut again) = (0u32, 0u32);
    // The highest block whose fragments have been sent once.
    let mut first_pass: Option<u16> = None;
    loop {
        let now = link.now_ms();
        if now.saturating_sub(heard) >= IDLE_MS {
            return End::Silent;
        }
        if now.saturating_sub(started) >= TOTAL_MS {
            return End::TooLong;
        }
        let n = Frame::Poll { session }.encode(&mut out);
        match link.send(&out[..n]).await {
            Ok(()) => {}
            Err(LinkError::Budget) => return End::Budget,
            Err(LinkError::Radio) => return End::Radio,
        }
        let Some(n) = link.recv(&mut frame, ANSWER_MS).await else { continue };
        let Some(Frame::Status { session: s, block, missing }) = Frame::decode(&frame[..n]) else { continue };
        if s != session || block > blocks {
            continue;
        }
        source.progress(block, sent, again);
        if block == blocks {
            return End::Done;
        }
        let Some(data) = source.block(block).await else { return End::Failed };
        if data.is_empty() || data.len() > MAX_BLOCK {
            return End::Failed;
        }
        let repeat = first_pass.is_some_and(|b| b >= block);
        first_pass = Some(block);
        for i in 0..fragments(data.len()) {
            if missing & (1 << i) == 0 {
                continue;
            }
            let f = Frame::Data { session, block, fragment: i as u8, len: data.len() as u16, data: fragment(data, i) };
            let n = f.encode(&mut out);
            match link.send(&out[..n]).await {
                Ok(()) => {}
                Err(LinkError::Budget) => return End::Budget,
                Err(LinkError::Radio) => return End::Radio,
            }
            sent += 1;
            again += repeat as u32;
        }
        let _ = link.recv(&mut frame, GAP_MS).await;
        // Waiting for the host does not count as silence from the receiver.
        heard = link.now_ms();
    }
}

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
    pub fn session(&self) -> u16 {
        match *self {
            Frame::Data { session, .. } | Frame::Poll { session } | Frame::Status { session, .. } => session,
        }
    }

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

    /// The block cannot be used: ask for all of it again.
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

    #[test]
    fn session_power_is_the_radios_own_unless_asked() {
        assert_eq!(session_dbm(DBM_OWN, 10), 10);
        assert_eq!(session_dbm(DBM_OWN, 22), 22);
        assert_eq!(session_dbm(-9, 22), -9);
        assert_eq!(session_dbm(14, 10), 14);
    }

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

    use std::sync::mpsc::{Receiver as Rx, Sender as Tx, channel};
    use std::time::{Duration, Instant};
    extern crate std;

    struct Pipe<F: FnMut(u32) -> bool> {
        tx: Tx<std::vec::Vec<u8>>,
        rx: Rx<std::vec::Vec<u8>>,
        lose: F,
        count: u32,
        start: Instant,
    }

    impl<F: FnMut(u32) -> bool> Link for Pipe<F> {
        fn now_ms(&self) -> u64 {
            self.start.elapsed().as_millis() as u64
        }
        async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
            self.count += 1;
            if !(self.lose)(self.count) {
                let _ = self.tx.send(frame.to_vec());
            }
            Ok(())
        }
        async fn recv(&mut self, buf: &mut [u8; MAX_FRAME], timeout_ms: u32) -> Option<usize> {
            let f = self.rx.recv_timeout(Duration::from_millis(timeout_ms as u64)).ok()?;
            buf[..f.len()].copy_from_slice(&f);
            Some(f.len())
        }
    }

    struct Flash {
        buf: [u8; BLOCK],
        got: std::vec::Vec<u8>,
        refuse_once: bool,
    }

    impl Store for Flash {
        fn buffer(&mut self) -> &mut [u8] {
            &mut self.buf
        }
        async fn store(&mut self, _block: u16, len: usize) -> Stored {
            if core::mem::take(&mut self.refuse_once) {
                return Stored::Again;
            }
            self.got.extend_from_slice(&self.buf[..len]);
            Stored::Done
        }
    }

    struct Host(std::vec::Vec<std::vec::Vec<u8>>);

    impl Source for Host {
        async fn block(&mut self, block: u16) -> Option<&[u8]> {
            self.0.get(block as usize).map(|b| &b[..])
        }
        fn progress(&mut self, _block: u16, _sent: u32, _again: u32) {}
    }

    /// The futures never wait on anything but the (blocking) test link.
    fn run<T>(f: impl core::future::Future<Output = T>) -> T {
        let mut f = core::pin::pin!(f);
        let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
        loop {
            if let core::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    #[test]
    fn sessions_move_everything_over_a_lossy_link() {
        let (a, b) = channel();
        let (c, d) = channel();
        let blocks: std::vec::Vec<std::vec::Vec<u8>> = (0..12u32).map(|k| (0..4096 - k * 100).map(|i| (i * 7 + k) as u8).collect()).collect();
        let all: std::vec::Vec<u8> = blocks.iter().skip(2).flatten().copied().collect();
        let receiver = std::thread::spawn(move || {
            let mut link = Pipe { tx: c, rx: b, lose: loss(10), count: 0, start: Instant::now() };
            let mut flash = Flash { buf: [0; BLOCK], got: Default::default(), refuse_once: true };
            // The first two blocks are there from an earlier attempt.
            (run(receive(&mut link, &mut flash, 9, 12, 2)), flash.got)
        });
        let mut link = Pipe { tx: a, rx: d, lose: loss(10), count: 0, start: Instant::now() };
        let end = run(send(&mut link, &mut Host(blocks), 9, 12));
        let (rx_end, got) = receiver.join().unwrap();
        assert_eq!((end, rx_end), (End::Done, End::Done));
        assert_eq!(got, all);
    }

    #[test]
    fn a_damaged_block_is_not_opened() {
        // The standard check value of CRC-32.
        assert_eq!(check_bytes(b"123456789"), 0xCBF4_3926u32.to_le_bytes());
        let mut wire = *b"123456789\0\0\0\0";
        wire[9..].copy_from_slice(&check_bytes(b"123456789"));
        assert_eq!(open(&wire), Some(&b"123456789"[..]));
        wire[3] ^= 4;
        assert_eq!(open(&wire), None);
        assert_eq!(open(&[1, 2]), None);
        assert!(fragments(WIRE) == fragments(BLOCK));
    }

    #[test]
    fn airtime_of_a_whole_image_fits_the_hour() {
        let p = Profile::get(0).unwrap();
        // 252 bytes at 100 kbit/s with preamble, sync, length and CRC.
        assert_eq!(p.airtime_us(252), 21_360);
        // A 1.36 MB image: under 3 minutes with the margin, so two fit in the 360 s an hour allows.
        let us = p.estimate_us(1_363_000, 333);
        assert!((120_000_000..180_000_000).contains(&us), "{us}");
        assert!(Profile::get(2).is_none());
    }
}
