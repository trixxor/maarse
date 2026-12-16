//! The measuring program a sensor node runs.
//!
//! The node knows nothing about sensors. It runs a short list of steps (read
//! a pin, read a voltage, write and read on I2C, wait), sends the bytes it got
//! as they are, and compares numbers in those bytes with limits. Turning bytes
//! into degrees, per cent and words is the receiver's job, from the notes the
//! program carries (which the node never reads).
//!
//! All numbers are little endian.
//!
//! ```text
//! program = version 2 | flags | interval s (u16) | report_to | alarm_to
//!           | report every n cycles (0: only when a trigger changes)
//!           | steps length | n triggers | steps | triggers | notes (rest)
//! step    = 1 battery (2 bytes out: mV)
//!         | 2 chip temperature (2 bytes: i16, 0.1 °C)
//!         | 3 pin | mode: bits 0-1 pull, 2 invert, 3 wake (1 byte: 0 or 1)
//!         | 4 pin, analogue (2 bytes: mV)
//!         | 5 address | n | n bytes, written on I2C
//!         | 6 ms (u16), wait
//!         | 7 address | n | n bytes written first | length (length bytes out)
//!         | 8 pin | flags (bit 0: "on" is low) | default on s (u16) | longest on s (u16)
//!             an output (a relay): drives nothing itself, it is switched by a command;
//!             1 byte out: the state it is in (0 or 1). At most 2.
//! ```
//!
//! A step with the top bit set ([`ONCE`]) reads something that does not change
//! (calibration): its bytes go in the calibration message, sent when the
//! program is new and after a start, not in every report.
//!
//! ```text
//! trigger = first bit (u16) | bits | format (1 signed, 2 little endian)
//!           | comparison | limit (i32) | clear at (i32) | count
//!           | quiet time (units of 5 min)
//! report  = 3 | seq | program crc (u16) | age s (u16) | raised | changed
//!           | failed steps (u16) | the bytes of the steps, in order
//! calib   = 4 | program crc (u16) | the bytes of the ONCE steps
//! ```

use super::{Cmp, FLAG_SLEEP, MAX_RECIPE, MIN_INTERVAL_S, RecipeError};
use heapless::Vec;

pub const VERSION: u8 = 2;
/// Bytes one report carries from the steps, and the calibration.
pub const MAX_RAW: usize = 48;
pub const MAX_CAL: usize = 48;
/// Steps that give bytes (one bit each in a report's `failed`).
pub const MAX_OUTPUTS: usize = 16;
pub const MAX_TRIGGERS: usize = 8;
/// Longest wait in one cycle, all steps together.
pub const MAX_WAIT_MS: u32 = 10_000;
/// Most bytes one I2C step writes or reads.
pub const MAX_WRITE: usize = 8;
pub const MAX_READ: usize = 32;
/// Top bit of a step: read once, for the calibration message.
pub const ONCE: u8 = 0x80;
/// Outputs (relays) one program may have.
pub const MAX_OUT_STEPS: usize = 2;
/// Flag of an output step: "on" is the low level of the pin.
pub const OUT_ACTIVE_LOW: u8 = 1;
pub const HEADER: usize = 9;
pub const TRIGGER_LEN: usize = 15;

pub const OP_REPORT: u8 = 3;
pub const OP_CALIB: u8 = 4;
/// Longest report (without the content type byte).
pub const MAX_REPORT: usize = 10 + MAX_RAW;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step<'a> {
    Battery,
    ChipTemp,
    Pin { pin: u8, mode: u8 },
    Analog { pin: u8 },
    Write { addr: u8, data: &'a [u8] },
    Wait { ms: u16 },
    Read { addr: u8, first: &'a [u8], len: u8 },
    /// An output: `default_s` is how long it stays on when switched on without a time (0 = until switched off),
    /// `max_s` the longest it may stay on whatever is asked (0 = no limit).
    Output { pin: u8, flags: u8, default_s: u16, max_s: u16 },
}

/// An output of a program, as the node and the host see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputSpec {
    /// Its number: the order of the output steps.
    pub index: u8,
    pub pin: u8,
    pub active_low: bool,
    pub default_s: u16,
    pub max_s: u16,
}

impl Step<'_> {
    /// Bytes this step puts in a message.
    pub fn out_len(&self) -> usize {
        match self {
            Step::Battery | Step::ChipTemp | Step::Analog { .. } => 2,
            Step::Pin { .. } | Step::Output { .. } => 1,
            Step::Read { len, .. } => *len as usize,
            Step::Write { .. } | Step::Wait { .. } => 0,
        }
    }

    pub fn encode<const N: usize>(&self, once: bool, out: &mut Vec<u8, N>) -> Result<(), RecipeError> {
        let top = if once { ONCE } else { 0 };
        let mut put = |b: &[u8]| out.extend_from_slice(b).map_err(|_| RecipeError::TooLarge);
        match *self {
            Step::Battery => put(&[1 | top]),
            Step::ChipTemp => put(&[2 | top]),
            Step::Pin { pin, mode } => put(&[3 | top, pin, mode]),
            Step::Analog { pin } => put(&[4 | top, pin]),
            Step::Write { addr, data } => {
                put(&[5 | top, addr, data.len() as u8])?;
                put(data)
            }
            Step::Wait { ms } => {
                put(&[6 | top])?;
                put(&ms.to_le_bytes())
            }
            Step::Read { addr, first, len } => {
                put(&[7 | top, addr, first.len() as u8])?;
                put(first)?;
                put(&[len])
            }
            Step::Output { pin, flags, default_s, max_s } => {
                put(&[8 | top, pin, flags])?;
                put(&default_s.to_le_bytes())?;
                put(&max_s.to_le_bytes())
            }
        }
    }
}

fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8], RecipeError> {
    let (head, rest) = b.split_at_checked(n).ok_or(RecipeError::Malformed)?;
    *b = rest;
    Ok(head)
}

fn next_step<'a>(b: &mut &'a [u8]) -> Result<(Step<'a>, bool), RecipeError> {
    let op = take(b, 1)?[0];
    let step = match op & !ONCE {
        1 => Step::Battery,
        2 => Step::ChipTemp,
        3 => {
            let p = take(b, 2)?;
            Step::Pin { pin: p[0], mode: p[1] }
        }
        4 => Step::Analog { pin: take(b, 1)?[0] },
        5 => {
            let p = take(b, 2)?;
            Step::Write { addr: p[0], data: take(b, p[1] as usize)? }
        }
        6 => {
            let p = take(b, 2)?;
            Step::Wait { ms: u16::from_le_bytes([p[0], p[1]]) }
        }
        7 => {
            let p = take(b, 2)?;
            let first = take(b, p[1] as usize)?;
            Step::Read { addr: p[0], first, len: take(b, 1)?[0] }
        }
        8 => {
            let p = take(b, 6)?;
            Step::Output { pin: p[0], flags: p[1], default_s: u16::from_le_bytes([p[2], p[3]]), max_s: u16::from_le_bytes([p[4], p[5]]) }
        }
        _ => return Err(RecipeError::Invalid),
    };
    Ok((step, op & ONCE != 0))
}

/// A limit on a number in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trigger {
    /// Where the number starts, in bits from the first bit of the report's bytes.
    pub bit_off: u16,
    pub bits: u8,
    pub signed: bool,
    pub little: bool,
    pub op: Cmp,
    pub limit: i32,
    /// Where it stops (equal to `limit`: when the comparison stops holding).
    pub clear: i32,
    /// Readings in a row before it is raised.
    pub count: u8,
    /// Fewest minutes between two raises, in steps of 5 (0 = no limit).
    pub quiet_5min: u8,
}

impl Trigger {
    pub fn to_bytes(&self) -> [u8; TRIGGER_LEN] {
        let mut b = [0u8; TRIGGER_LEN];
        b[0..2].copy_from_slice(&self.bit_off.to_le_bytes());
        b[2] = self.bits;
        b[3] = self.signed as u8 | (self.little as u8) << 1;
        b[4] = self.op.code();
        b[5..9].copy_from_slice(&self.limit.to_le_bytes());
        b[9..13].copy_from_slice(&self.clear.to_le_bytes());
        b[13] = self.count;
        b[14] = self.quiet_5min;
        b
    }

    fn from_bytes(b: &[u8]) -> Result<Trigger, RecipeError> {
        let le = |i: usize| i32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        Ok(Trigger {
            bit_off: u16::from_le_bytes([b[0], b[1]]),
            bits: b[2],
            signed: b[3] & 1 != 0,
            little: b[3] & 2 != 0,
            op: Cmp::from_u8(b[4]).ok_or(RecipeError::Invalid)?,
            limit: le(5),
            clear: le(9),
            count: b[13].max(1),
            quiet_5min: b[14],
        })
    }
}

/// The number of `bits` bits at `bit_off`. Big endian from any bit, or little
/// endian from a whole byte.
pub fn extract(bytes: &[u8], bit_off: u16, bits: u8, signed: bool, little: bool) -> Option<i64> {
    let (off, n) = (bit_off as usize, bits as usize);
    if !(1..=32).contains(&n) || off + n > bytes.len() * 8 {
        return None;
    }
    let mut v = 0u64;
    if little {
        if off % 8 != 0 || n % 8 != 0 {
            return None;
        }
        for &b in bytes[off / 8..(off + n) / 8].iter().rev() {
            v = v << 8 | b as u64;
        }
    } else {
        for i in off..off + n {
            v = v << 1 | (bytes[i / 8] >> (7 - i % 8) & 1) as u64;
        }
    }
    let negative = signed && v >> (n - 1) & 1 != 0;
    Some(if negative { v as i64 - (1i64 << n) } else { v as i64 })
}

/// A checked program.
#[derive(Clone, Copy, Debug)]
pub struct Program<'a> {
    pub flags: u8,
    pub interval_s: u16,
    /// Who gets reports: bits 0-3 are the node's owners.
    pub report_to: u8,
    /// Who also gets a report in which a trigger changed.
    pub alarm_to: u8,
    /// A report goes out every this many cycles (0: only on a change).
    pub every: u8,
    steps: &'a [u8],
    triggers: &'a [u8],
    /// For the receiver; the node never reads them.
    pub notes: &'a [u8],
}

impl<'a> Program<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Program<'a>, RecipeError> {
        if bytes.len() > MAX_RECIPE {
            return Err(RecipeError::TooLarge);
        }
        let mut b = bytes;
        let h = take(&mut b, HEADER)?;
        if h[0] != VERSION {
            return Err(RecipeError::Version);
        }
        let n_triggers = h[8] as usize;
        let p = Program {
            flags: h[1],
            interval_s: u16::from_le_bytes([h[2], h[3]]),
            report_to: h[4],
            alarm_to: h[5],
            every: h[6],
            steps: take(&mut b, h[7] as usize)?,
            triggers: take(&mut b, n_triggers * TRIGGER_LEN)?,
            notes: b,
        };
        p.check(n_triggers)?;
        Ok(p)
    }

    fn check(&self, n_triggers: usize) -> Result<(), RecipeError> {
        if self.interval_s < MIN_INTERVAL_S || n_triggers > MAX_TRIGGERS {
            return Err(RecipeError::Invalid);
        }
        let (mut rest, mut raw, mut cal, mut outputs, mut wait, mut relays) = (self.steps, 0, 0, 0, 0u32, 0);
        while !rest.is_empty() {
            let (step, once) = next_step(&mut rest)?;
            match step {
                Step::Write { addr, data } if !(1..=0x77).contains(&addr) || data.len() > MAX_WRITE => return Err(RecipeError::Invalid),
                Step::Read { addr, first, len } if !(1..=0x77).contains(&addr) || first.len() > MAX_WRITE || !(1..=MAX_READ as u8).contains(&len) => {
                    return Err(RecipeError::Invalid);
                }
                Step::Wait { ms } => wait += ms as u32,
                Step::Output { flags, default_s, max_s, .. } => {
                    // Read once makes no sense for something that changes; the flags are known; the default fits the limit.
                    relays += 1;
                    if once || flags & !OUT_ACTIVE_LOW != 0 || (max_s > 0 && default_s > max_s) || relays > MAX_OUT_STEPS {
                        return Err(RecipeError::Invalid);
                    }
                }
                _ => {}
            }
            if once {
                cal += step.out_len();
            } else if step.out_len() > 0 {
                raw += step.out_len();
                outputs += 1;
            }
        }
        if raw > MAX_RAW || cal > MAX_CAL || outputs > MAX_OUTPUTS || wait > MAX_WAIT_MS {
            return Err(RecipeError::TooLarge);
        }
        for i in 0..n_triggers {
            let t = self.trigger(i).ok_or(RecipeError::Invalid)?;
            if extract(&[0; MAX_RAW][..raw], t.bit_off, t.bits, t.signed, t.little).is_none() {
                return Err(RecipeError::Invalid);
            }
        }
        Ok(())
    }

    /// The steps, each with its ONCE mark.
    pub fn steps(&self) -> impl Iterator<Item = (Step<'a>, bool)> + use<'a> {
        let mut rest = self.steps;
        core::iter::from_fn(move || if rest.is_empty() { None } else { next_step(&mut rest).ok() })
    }

    pub fn n_triggers(&self) -> usize {
        self.triggers.len() / TRIGGER_LEN
    }

    pub fn trigger(&self, i: usize) -> Option<Trigger> {
        let at = i.checked_mul(TRIGGER_LEN)?;
        Trigger::from_bytes(self.triggers.get(at..at + TRIGGER_LEN)?).ok()
    }

    /// Lengths of a report's and the calibration's bytes.
    pub fn lengths(&self) -> (usize, usize) {
        self.steps().fold((0, 0), |(raw, cal), (s, once)| if once { (raw, cal + s.out_len()) } else { (raw + s.out_len(), cal) })
    }

    pub fn sleeps(&self) -> bool {
        self.flags & FLAG_SLEEP != 0
    }

    /// What a board sets up at start: bit 0 the I2C bus, bit 1 the analogue
    /// input, bits 2-7 which pins wake it.
    pub fn pin_plan(&self) -> u8 {
        let (mut plan, mut wake) = (0u8, 0u8);
        for (s, _) in self.steps() {
            match s {
                Step::Write { .. } | Step::Read { .. } => plan |= 1,
                Step::Analog { .. } => plan |= 2,
                Step::Pin { pin, mode } if mode & 8 != 0 => wake ^= pin.wrapping_mul(7).wrapping_add(1),
                _ => {}
            }
        }
        plan | (wake & 0x3f) << 2
    }

    /// The pins that wake the node: (pin, the level that wakes it).
    pub fn wake_pins(&self) -> Vec<(u8, bool), 2> {
        let mut v = Vec::new();
        for (s, _) in self.steps() {
            if let Step::Pin { pin, mode } = s
                && mode & 8 != 0
            {
                let _ = v.push((pin, mode & 4 == 0));
            }
        }
        v
    }

    /// The outputs, numbered in the order of their steps.
    pub fn outputs(&self) -> Vec<OutputSpec, MAX_OUT_STEPS> {
        let mut v = Vec::new();
        for (s, _) in self.steps() {
            if let Step::Output { pin, flags, default_s, max_s } = s {
                let _ = v.push(OutputSpec { index: v.len() as u8, pin, active_low: flags & OUT_ACTIVE_LOW != 0, default_s, max_s });
            }
        }
        v
    }

    /// Where in a report's bytes the state of output `index` is.
    pub fn output_byte(&self, index: u8) -> Option<usize> {
        let (mut at, mut n) = (0, 0);
        for (s, once) in self.steps() {
            if once {
                continue;
            }
            if matches!(s, Step::Output { .. }) {
                if n == index {
                    return Some(at);
                }
                n += 1;
            }
            at += s.out_len();
        }
        None
    }

    /// Where in a report's bytes the value of the wake pin `pin` is.
    pub fn pin_byte(&self, pin: u8) -> Option<usize> {
        let mut at = 0;
        for (s, once) in self.steps() {
            if once {
                continue;
            }
            if matches!(s, Step::Pin { pin: p, .. } if p == pin) {
                return Some(at);
            }
            at += s.out_len();
        }
        None
    }

    /// Does the trigger look at bytes of a step that failed?
    fn hit_by_failure(&self, t: &Trigger, failed: u16) -> bool {
        let (first, end) = (t.bit_off as usize, t.bit_off as usize + t.bits as usize);
        let (mut at, mut n) = (0, 0);
        for (s, once) in self.steps() {
            let len = s.out_len();
            if once || len == 0 {
                continue;
            }
            if failed >> n & 1 != 0 && first < (at + len) * 8 && end > at * 8 {
                return true;
            }
            at += len;
            n += 1;
        }
        false
    }
}

/// The settings in front of a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub flags: u8,
    pub interval_s: u16,
    pub report_to: u8,
    pub alarm_to: u8,
    pub every: u8,
}

/// Puts a program together (the host's compiler).
pub fn encode(head: &Head, steps: &[(Step, bool)], triggers: &[Trigger], notes: &[u8]) -> Result<Vec<u8, MAX_RECIPE>, RecipeError> {
    let mut code: Vec<u8, 255> = Vec::new();
    for (s, once) in steps {
        s.encode(*once, &mut code)?;
    }
    let mut out: Vec<u8, MAX_RECIPE> = Vec::new();
    let i = head.interval_s.to_le_bytes();
    let head = [VERSION, head.flags, i[0], i[1], head.report_to, head.alarm_to, head.every, code.len() as u8, triggers.len() as u8];
    let mut put = |b: &[u8]| out.extend_from_slice(b).map_err(|_| RecipeError::TooLarge);
    put(&head)?;
    put(&code)?;
    for t in triggers {
        put(&t.to_bytes())?;
    }
    put(notes)?;
    Program::parse(&out)?;
    Ok(out)
}

/// What the triggers remember from cycle to cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    /// Bit per trigger: raised now.
    pub raised: u8,
    run: [u8; MAX_TRIGGERS],
    /// When each was last raised and told, plus one (0 = never).
    told: [u32; MAX_TRIGGERS],
    /// Raises that were kept quiet: their end is not told either.
    muted: u8,
}

/// Bytes of [`Watch::to_bytes`].
pub const WATCH_LEN: usize = 2 + MAX_TRIGGERS * 5;

impl Watch {
    /// Looks at one cycle's bytes. Returns the triggers that changed and
    /// should be told; `raised` holds how each one is now.
    pub fn step(&mut self, p: &Program, now_s: u32, raw: &[u8], failed: u16) -> u8 {
        let mut changed = 0u8;
        for i in 0..p.n_triggers() {
            let Some(t) = p.trigger(i) else { continue };
            let bit = 1u8 << i;
            let value = extract(raw, t.bit_off, t.bits, t.signed, t.little).filter(|_| !p.hit_by_failure(&t, failed));
            let Some(v) = value else { continue };
            let holds = |limit: i32| t.op.compare(v, limit as i64);
            if self.raised & bit == 0 {
                if !holds(t.limit) {
                    self.run[i] = 0;
                    continue;
                }
                self.run[i] = self.run[i].saturating_add(1);
                if self.run[i] < t.count {
                    continue;
                }
                self.run[i] = 0;
                self.raised |= bit;
                let quiet = t.quiet_5min > 0 && self.told[i] > 0 && now_s.wrapping_sub(self.told[i] - 1) < t.quiet_5min as u32 * 300;
                if quiet {
                    self.muted |= bit;
                } else {
                    self.muted &= !bit;
                    self.told[i] = now_s.saturating_add(1);
                    changed |= bit;
                }
            } else {
                let over = if t.clear == t.limit {
                    !holds(t.limit)
                } else {
                    match t.op {
                        Cmp::Lt | Cmp::Le => v >= t.clear as i64,
                        Cmp::Gt | Cmp::Ge => v <= t.clear as i64,
                        Cmp::Eq | Cmp::Ne => !holds(t.limit),
                    }
                };
                if over {
                    self.raised &= !bit;
                    if self.muted & bit == 0 {
                        changed |= bit;
                    }
                }
            }
        }
        changed
    }

    pub fn to_bytes(&self) -> [u8; WATCH_LEN] {
        let mut b = [0u8; WATCH_LEN];
        b[0] = self.raised;
        b[1] = self.muted;
        for i in 0..MAX_TRIGGERS {
            let o = 2 + i * 5;
            b[o] = self.run[i];
            b[o + 1..o + 5].copy_from_slice(&self.told[i].to_le_bytes());
        }
        b
    }

    pub fn from_bytes(b: &[u8]) -> Option<Watch> {
        let b: &[u8; WATCH_LEN] = b.try_into().ok()?;
        let mut w = Watch { raised: b[0], muted: b[1], ..Watch::default() };
        for i in 0..MAX_TRIGGERS {
            let o = 2 + i * 5;
            w.run[i] = b[o];
            w.told[i] = u32::from_le_bytes([b[o + 1], b[o + 2], b[o + 3], b[o + 4]]);
        }
        Some(w)
    }
}

/// A report as sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report<'a> {
    pub seq: u8,
    pub crc: u16,
    pub age_s: u16,
    pub raised: u8,
    pub changed: u8,
    pub failed: u16,
    pub raw: &'a [u8],
}

impl<'a> Report<'a> {
    pub fn encode(&self) -> Vec<u8, MAX_REPORT> {
        let mut v = Vec::new();
        let _ = v.extend_from_slice(&[OP_REPORT, self.seq]);
        let _ = v.extend_from_slice(&self.crc.to_le_bytes());
        let _ = v.extend_from_slice(&self.age_s.to_le_bytes());
        let _ = v.extend_from_slice(&[self.raised, self.changed]);
        let _ = v.extend_from_slice(&self.failed.to_le_bytes());
        let _ = v.extend_from_slice(&self.raw[..self.raw.len().min(MAX_RAW)]);
        v
    }

    pub fn decode(msg: &'a [u8]) -> Option<Report<'a>> {
        if msg.len() < 10 || msg[0] != OP_REPORT || msg.len() > MAX_REPORT {
            return None;
        }
        let u = |i: usize| u16::from_le_bytes([msg[i], msg[i + 1]]);
        Some(Report { seq: msg[1], crc: u(2), age_s: u(4), raised: msg[6], changed: msg[7], failed: u(8), raw: &msg[10..] })
    }
}

/// The calibration message: `(program crc, bytes)`.
pub fn decode_calib(msg: &[u8]) -> Option<(u16, &[u8])> {
    if msg.len() < 3 || msg[0] != OP_CALIB || msg.len() > 3 + MAX_CAL {
        return None;
    }
    Some((u16::from_le_bytes([msg[1], msg[2]]), &msg[3..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(pin: u8, flags: u8, default_s: u16, max_s: u16) -> (Step<'static>, bool) {
        (Step::Output { pin, flags, default_s, max_s }, false)
    }

    #[test]
    fn output_step_round_trips_and_gives_one_byte() {
        let steps = [(Step::Battery, false), relay(0, OUT_ACTIVE_LOW, 60, 600)];
        let bytes = encode(&head(1, 300, 1, 1), &steps, &[], &[]).unwrap();
        let p = Program::parse(&bytes).unwrap();
        assert_eq!(p.lengths(), (3, 0), "battery 2 bytes and the relay 1");
        assert_eq!(p.outputs().as_slice(), &[OutputSpec { index: 0, pin: 0, active_low: true, default_s: 60, max_s: 600 }]);
        assert_eq!(p.steps().nth(1).unwrap().0, Step::Output { pin: 0, flags: OUT_ACTIVE_LOW, default_s: 60, max_s: 600 });
    }

    #[test]
    fn a_program_with_three_outputs_is_refused() {
        let steps = [relay(0, 0, 60, 0), relay(6, 0, 60, 0), relay(7, 0, 60, 0)];
        assert_eq!(encode(&head(1, 300, 1, 1), &steps, &[], &[]), Err(RecipeError::Invalid));
        // The checks of one output: a default longer than the longest, an unknown flag, read once.
        assert_eq!(encode(&head(1, 300, 1, 1), &[relay(0, 0, 90, 60)], &[], &[]), Err(RecipeError::Invalid));
        assert_eq!(encode(&head(1, 300, 1, 1), &[relay(0, 2, 60, 0)], &[], &[]), Err(RecipeError::Invalid));
        assert_eq!(encode(&head(1, 300, 1, 1), &[(Step::Output { pin: 0, flags: 0, default_s: 60, max_s: 0 }, true)], &[], &[]), Err(RecipeError::Invalid));
        // A default of 0 (constant) with a longest time is allowed: the longest time then rules.
        assert!(encode(&head(1, 300, 1, 1), &[relay(0, 0, 0, 600)], &[], &[]).is_ok());
    }

    #[test]
    fn output_index_and_byte_place_follow_step_order() {
        let steps = [(Step::Battery, false), relay(6, 0, 60, 0), (Step::ChipTemp, false), relay(7, OUT_ACTIVE_LOW, 0, 0)];
        let bytes = encode(&head(1, 300, 1, 1), &steps, &[], &[]).unwrap();
        let p = Program::parse(&bytes).unwrap();
        let outs = p.outputs();
        assert_eq!((outs[0].index, outs[0].pin, outs[1].index, outs[1].pin), (0, 6, 1, 7));
        assert_eq!((p.output_byte(0), p.output_byte(1), p.output_byte(2)), (Some(2), Some(5), None));
    }

    fn sht_steps() -> [(Step<'static>, bool); 4] {
        [
            (Step::Write { addr: 0x44, data: &[0x24, 0x00] }, false),
            (Step::Wait { ms: 20 }, false),
            (Step::Read { addr: 0x44, first: &[], len: 6 }, false),
            (Step::Battery, false),
        ]
    }

    fn head(flags: u8, interval_s: u16, report_to: u8, alarm_to: u8) -> Head {
        Head { flags, interval_s, report_to, alarm_to, every: 1 }
    }

    fn cold(count: u8, quiet: u8) -> Trigger {
        Trigger { bit_off: 0, bits: 16, signed: false, little: false, op: Cmp::Lt, limit: 1000, clear: 1200, count, quiet_5min: quiet }
    }

    fn raw(temp: u16) -> [u8; 8] {
        let t = temp.to_be_bytes();
        [t[0], t[1], 0, 0, 0, 0, 0xE8, 0x0C]
    }

    #[test]
    fn a_program_reads_back_as_written() {
        let bytes = encode(&head(FLAG_SLEEP, 900, 1, 3), &sht_steps(), &[cold(2, 0)], b"notes").unwrap();
        let p = Program::parse(&bytes).unwrap();
        assert_eq!((p.interval_s, p.report_to, p.alarm_to, p.notes), (900, 1, 3, &b"notes"[..]));
        assert_eq!(p.steps().collect::<std::vec::Vec<_>>(), sht_steps());
        assert_eq!((p.lengths(), p.n_triggers(), p.pin_plan()), ((8, 0), 1, 1));
        assert_eq!(p.trigger(0), Some(cold(2, 0)));
    }

    #[test]
    fn a_broken_program_is_refused() {
        let good = encode(&head(0, 900, 1, 1), &sht_steps(), &[cold(1, 0)], b"").unwrap();
        for n in 0..good.len() {
            assert!(Program::parse(&good[..n]).is_err(), "cut at {n}");
        }
        // Too often, a trigger outside the bytes, and more bytes than a report holds.
        assert!(encode(&head(0, 5, 1, 1), &sht_steps(), &[], b"").is_err());
        let far = Trigger { bit_off: 64, ..cold(1, 0) };
        assert!(encode(&head(0, 900, 1, 1), &sht_steps(), &[far], b"").is_err());
        let long = [(Step::Read { addr: 0x44, first: &[], len: 32 }, false); 2];
        assert!(encode(&head(0, 900, 1, 1), &long, &[], b"").is_err());
        // Any bytes at all are refused or read, never a crash.
        let mut b = good.clone();
        for i in 0..b.len() {
            for v in [0, 1, 0x7f, 0xff] {
                let old = b[i];
                b[i] = v;
                if let Ok(p) = Program::parse(&b) {
                    let _ = (p.steps().count(), Watch::default().step(&p, 1, &[0; MAX_RAW], 0));
                }
                b[i] = old;
            }
        }
    }

    #[test]
    fn numbers_are_taken_from_the_bytes() {
        assert_eq!(extract(&[0x12, 0x34], 0, 16, false, false), Some(0x1234));
        assert_eq!(extract(&[0x12, 0x34], 0, 16, false, true), Some(0x3412));
        assert_eq!(extract(&[0xFF, 0x38], 0, 16, true, false), Some(-200));
        assert_eq!(extract(&[0x12, 0x34, 0x50], 0, 20, false, false), Some(0x12345));
        assert_eq!(extract(&[0x12], 4, 8, false, false), None);
    }

    #[test]
    fn a_trigger_waits_clears_and_keeps_quiet() {
        let bytes = encode(&head(0, 900, 1, 1), &sht_steps(), &[cold(2, 1)], b"").unwrap();
        let p = Program::parse(&bytes).unwrap();
        let mut w = Watch::default();
        assert_eq!(w.step(&p, 0, &raw(900), 0), 0, "once is not enough");
        assert_eq!((w.step(&p, 30, &raw(900), 0), w.raised), (1, 1));
        // Between the limit and the clear point nothing happens.
        assert_eq!((w.step(&p, 60, &raw(1100), 0), w.raised), (0, 1));
        assert_eq!((w.step(&p, 90, &raw(1300), 0), w.raised), (1, 0));
        // Raised again within five minutes: kept quiet, and so is its end.
        w.step(&p, 120, &raw(900), 0);
        assert_eq!((w.step(&p, 150, &raw(900), 0), w.raised), (0, 1));
        assert_eq!((w.step(&p, 180, &raw(1300), 0), w.raised), (0, 0));
        // Later it speaks again, also across a sleep.
        let mut w = Watch::from_bytes(&w.to_bytes()).unwrap();
        w.step(&p, 1000, &raw(900), 0);
        assert_eq!(w.step(&p, 1030, &raw(900), 0), 1);
    }

    #[test]
    fn a_failed_read_raises_nothing() {
        let bytes = encode(&head(0, 900, 1, 1), &sht_steps(), &[cold(1, 0)], b"").unwrap();
        let p = Program::parse(&bytes).unwrap();
        let mut w = Watch::default();
        // Step 0 of those that give bytes is the sensor; its zeros mean nothing.
        assert_eq!(w.step(&p, 0, &[0; 8], 1), 0);
        // A failed battery read does not stop the sensor's trigger.
        assert_eq!(w.step(&p, 30, &raw(900), 2), 1);
    }

    #[test]
    fn reports_read_back() {
        let r = Report { seq: 7, crc: 0xBEEF, age_s: 61, raised: 1, changed: 1, failed: 2, raw: &[1, 2, 3] };
        assert_eq!(Report::decode(&r.encode()), Some(r));
        assert_eq!(decode_calib(&[OP_CALIB, 0xEF, 0xBE, 9, 8]), Some((0xBEEF, &[9u8, 8][..])));
    }

    #[test]
    fn wake_pins_and_their_place_in_the_bytes() {
        let steps = [(Step::Battery, false), (Step::Pin { pin: 6, mode: 1 | 4 | 8 }, false)];
        let bytes = encode(&head(0, 900, 1, 1), &steps, &[], b"").unwrap();
        let p = Program::parse(&bytes).unwrap();
        assert_eq!(p.wake_pins().as_slice(), &[(6, false)]);
        assert_eq!((p.pin_byte(6), p.pin_byte(7)), (Some(2), None));
    }
}
