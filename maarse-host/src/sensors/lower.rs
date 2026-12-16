//! From the host's recipe (the designer's setup, checked) to the program a node
//! runs, and back from a node's bytes to values.
//!
//! The node sends bytes and compares numbers in them. Everything else is here:
//! the limits are turned into numbers in those bytes, and the program carries
//! notes so that any host can read the reports without knowing the sensor:
//!
//! ```text
//! notes   = n channels | channels | one note per trigger
//! channel = channel | kind | type (top bit: a map follows) | ...
//!           1 plain: offset | flags (1 two bytes, 2 signed) | mul | div
//!           2 I2C:   offset | length | flags (1 check bytes, 2 signed, 4 little)
//!                    | first bit | bits | mul (v) | div (v) | add (v)
//!           3 BME280: offset | what
//!           map:     in from, in to, out from, out to (v)
//! note    = rule | channel number in the list | flags (1 no alarm, 2 do not
//!           tell when it ends) | text length | text
//! ```
//! (v) is a signed number of one to five bytes.

use maarse_core::sensor::bme280::{Calib, ID_BME280};
use maarse_core::sensor::daily;
use maarse_core::sensor::catalog::{Field, I2cDesc};
use maarse_core::sensor::program::{self, Head, Program, Report, Step, Trigger};
use maarse_core::sensor::{self, Action, Cmp, Cond, Edge, Input, Map, Pull, Recipe, Rule, Sample, Source, Value};

const NO_ALARM: u8 = 1;
const SILENT_END: u8 = 2;
/// The bytes of a BME280's calibration message: id, then three register blocks.
const BME_CAL: usize = 33;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// One or two bytes, little endian, times `mul / div`.
    Plain { off: u8, two: bool, signed: bool, mul: u8, div: u8 },
    /// A field of an I2C answer of `len` bytes at `off`.
    I2c { off: u8, len: u8, crc: bool, field: Field },
    /// The 8 data bytes of a BME280 at `off`; what: 0 temperature, 1 humidity, 2 pressure.
    Bme { off: u8, what: u8 },
}

#[derive(Clone, Copy, Debug)]
struct Chan {
    chan: u8,
    kind: u8,
    from: Way,
    /// in from, in to, out from, out to.
    map: Option<[i32; 4]>,
}

struct Note {
    rule: u8,
    chan: usize,
    flags: u8,
    text: String,
}

pub struct Lowered {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
    /// Limits were left out because the sensor's calibration is not known yet.
    pub waits_for_calibration: bool,
}

fn put_v(out: &mut Vec<u8>, v: i32) {
    let mut z = ((v << 1) ^ (v >> 31)) as u32;
    while z >= 0x80 {
        out.push(z as u8 | 0x80);
        z >>= 7;
    }
    out.push(z as u8);
}

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn u8(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }
    fn v(&mut self) -> Option<i32> {
        let mut z = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            z |= ((b & 0x7f) as u32).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some((z >> 1) as i32 ^ -((z & 1) as i32));
            }
        }
        None
    }
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
}

fn put_chan(out: &mut Vec<u8>, c: &Chan) {
    let top = if c.map.is_some() { 0x80 } else { 0 };
    out.extend([c.chan, c.kind]);
    match c.from {
        Way::Plain { off, two, signed, mul, div } => out.extend([1 | top, off, two as u8 | (signed as u8) << 1, mul, div]),
        Way::I2c { off, len, crc, field: f } => {
            out.extend([2 | top, off, len, crc as u8 | (f.signed as u8) << 1 | (f.little as u8) << 2, f.bit_off, f.bits]);
            put_v(out, f.mul);
            put_v(out, f.div);
            put_v(out, f.add);
        }
        Way::Bme { off, what } => out.extend([3 | top, off, what]),
    }
    for v in c.map.into_iter().flatten() {
        put_v(out, v);
    }
}

fn read_chan(r: &mut Rd) -> Option<Chan> {
    let (chan, kind, t) = (r.u8()?, r.u8()?, r.u8()?);
    let from = match t & 0x7f {
        1 => {
            let (off, flags, mul, div) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
            Way::Plain { off, two: flags & 1 != 0, signed: flags & 2 != 0, mul, div: div.max(1) }
        }
        2 => {
            let (off, len, flags, bit_off, bits) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?, r.u8()?);
            let field = Field { bit_off, bits, signed: flags & 2 != 0, little: flags & 4 != 0, mul: r.v()?, div: r.v()?, add: r.v()? };
            Way::I2c { off, len, crc: flags & 1 != 0, field }
        }
        3 => Way::Bme { off: r.u8()?, what: r.u8()? },
        _ => return None,
    };
    let map = if t & 0x80 != 0 { Some([r.v()?, r.v()?, r.v()?, r.v()?]) } else { None };
    Some(Chan { chan, kind, from, map })
}

fn notes(p: &Program) -> Option<(Vec<Chan>, Vec<Note>)> {
    let mut r = Rd(p.notes);
    let chans = (0..r.u8()?.min(sensor::MAX_SOURCES as u8)).map(|_| read_chan(&mut r)).collect::<Option<Vec<_>>>()?;
    let mut list = Vec::new();
    for _ in 0..p.n_triggers() {
        let (rule, chan, flags, len) = (r.u8()?, r.u8()? as usize, r.u8()?, r.u8()?);
        let text = String::from_utf8_lossy(r.bytes(len as usize)?).into_owned();
        if chan >= chans.len() {
            return None;
        }
        list.push(Note { rule, chan, flags, text });
    }
    Some((chans, list))
}

fn calib(cal: &[u8]) -> Option<(Calib, bool)> {
    if cal.len() != BME_CAL {
        return None;
    }
    let a: &[u8; 24] = cal[1..25].try_into().ok()?;
    let h: &[u8; 7] = cal[26..33].try_into().ok()?;
    Some((Calib::from_regs(a, cal[25], h), cal[0] == ID_BME280))
}

/// The eight data bytes a BME280 would answer for these raw numbers.
fn bme_data(adc_t: u32, adc_h: u16) -> [u8; 8] {
    let t = adc_t << 4;
    let h = adc_h.to_be_bytes();
    [0x80, 0, 0, (t >> 16) as u8, (t >> 8) as u8, t as u8, h[0], h[1]]
}

/// The first number in `0..end` for which `f` holds, when it holds from some point on.
fn first(end: u32, f: impl Fn(u32) -> bool) -> u32 {
    let (mut lo, mut hi) = (0, end);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if f(mid) { hi = mid } else { lo = mid + 1 }
    }
    lo
}

impl Chan {
    /// Where its bytes are in a report.
    fn range(&self) -> std::ops::Range<usize> {
        let (off, len) = match self.from {
            Way::Plain { off, two, .. } => (off, if two { 2 } else { 1 }),
            Way::I2c { off, len, .. } => (off, len),
            Way::Bme { off, .. } => (off, 8),
        };
        off as usize..off as usize + len as usize
    }

    /// The number before the map.
    fn unmapped(&self, bytes: &[u8], cal: &[u8]) -> Option<i32> {
        match self.from {
            Way::Plain { two, signed, mul, div, .. } => {
                let x = program::extract(bytes, 0, if two { 16 } else { 8 }, signed, true)?;
                i32::try_from(x * mul as i64 / div as i64).ok()
            }
            Way::I2c { len, crc, field, .. } => {
                let mut d = I2cDesc::new(1);
                (d.read_len, d.crc, d.field) = (len, crc, field);
                (field.div != 0).then(|| d.extract(bytes))?
            }
            Way::Bme { what, .. } => {
                let (c, humidity) = calib(cal)?;
                let (t, p, h) = c.compensate(bytes.try_into().ok()?, humidity);
                match what {
                    0 => Some(t),
                    1 => h.map(|h| h as i32),
                    _ => Some(p as i32),
                }
            }
        }
    }

    /// The value the node saw when its check bytes are wrong: an alarm is
    /// still told, with the number that set it off.
    fn unchecked(&self, raw: &[u8], cal: &[u8]) -> Option<i32> {
        let Way::I2c { off, len, crc: true, field } = self.from else { return None };
        let data: Vec<u8> = raw.get(self.range())?.chunks(3).flat_map(|g| g.iter().take(2).copied()).collect();
        let plain = Chan { from: Way::I2c { off, len: len / 3 * 2, crc: false, field }, ..*self };
        let mut all = raw[..off as usize].to_vec();
        all.extend(data);
        plain.value(&all, cal)
    }

    fn value(&self, raw: &[u8], cal: &[u8]) -> Option<i32> {
        let v = self.unmapped(raw.get(self.range())?, cal)?;
        Some(match self.map {
            Some([a, b, c, d]) if a != b => {
                let v = v.clamp(a.min(b), a.max(b)) as i64;
                (c as i64 + (v - a as i64) * (d as i64 - c as i64) / (b as i64 - a as i64)) as i32
            }
            _ => v,
        })
    }

    /// The limit `v` (in the unit of the values) as a trigger on the report's
    /// bytes: the comparison, the limit and the point where it ends. `None`:
    /// not before the calibration is known.
    fn trigger(&self, op: Cmp, v: i32, clear: i32, cal: Option<&[u8]>) -> Result<Option<Trigger>, String> {
        let mut op = op;
        let flip = |op: Cmp| match op {
            Cmp::Lt => Cmp::Gt,
            Cmp::Gt => Cmp::Lt,
            Cmp::Le => Cmp::Ge,
            Cmp::Ge => Cmp::Le,
            o => o,
        };
        let (mut limit, mut clear) = (v as f64, clear as f64);
        if let Some([a, b, c, d]) = self.map {
            if a == b || c == d {
                return Err("A map needs two different numbers on each side".into());
            }
            let back = |u: f64| a as f64 + (u - c as f64) * (b - a) as f64 / (d - c) as f64;
            (limit, clear) = (back(limit), back(clear));
            if ((b - a) < 0) != ((d - c) < 0) {
                op = flip(op);
            }
        }
        let (bit_off, bits, signed, little) = match self.from {
            Way::Plain { off, two, signed, mul, div } => {
                let back = |u: f64| u * div as f64 / mul.max(1) as f64;
                (limit, clear) = (back(limit), back(clear));
                (off as u16 * 8, if two { 16 } else { 8 }, signed, true)
            }
            Way::I2c { off, crc, field: f, .. } => {
                if f.mul == 0 {
                    return Err("A limit needs a sensor whose number changes with what it measures".into());
                }
                let back = |u: f64| (u - f.add as f64) * f.div as f64 / f.mul as f64;
                (limit, clear) = (back(limit), back(clear));
                if (f.mul < 0) != (f.div < 0) {
                    op = flip(op);
                }
                // Check bytes sit after every two bytes of the answer.
                let mut bit = f.bit_off as u16;
                if crc {
                    if (bit % 16) + f.bits as u16 > 16 {
                        return Err("A limit is not possible on this value of the sensor".into());
                    }
                    bit += bit / 16 * 8;
                }
                (off as u16 * 8 + bit, f.bits, f.signed, f.little)
            }
            Way::Bme { off, what } => {
                if what > 1 {
                    return Err("A limit on air pressure is not possible with a BME280: its number also follows the temperature".into());
                }
                let Some((c, humidity)) = cal.and_then(calib) else { return Ok(None) };
                // Temperature, or humidity as it reads at 20 °C.
                let temp = |x: u32| c.compensate(&bme_data(x, 0), false).0;
                let at_20 = first(1 << 20, |x| temp(x) >= 2000);
                let (end, bit, bits): (u32, u16, u8) = if what == 0 { (1 << 20, 24, 20) } else { (1 << 16, 48, 16) };
                if what == 1 && !humidity {
                    return Err("This is a BMP280: it does not measure humidity".into());
                }
                let value = |x: u32| if what == 0 { temp(x) as i64 } else { c.compensate(&bme_data(at_20, x as u16), true).2.unwrap_or(0) as i64 };
                let raw = |u: f64, op: Cmp| match op {
                    Cmp::Gt | Cmp::Le => first(end, |x| value(x) as f64 > u) as f64 - 1.0,
                    _ => first(end, |x| value(x) as f64 >= u) as f64,
                };
                (limit, clear) = (raw(limit, op), raw(clear, op));
                (off as u16 * 8 + bit, bits, false, false)
            }
        };
        let round = |x: f64| {
            let x = (x * 1e6).round() / 1e6;
            let x = match op {
                Cmp::Lt | Cmp::Ge => x.ceil(),
                Cmp::Gt | Cmp::Le => x.floor(),
                _ => x.round(),
            };
            x.clamp(i32::MIN as f64, i32::MAX as f64) as i32
        };
        Ok(Some(Trigger { bit_off, bits, signed, little, op, limit: round(limit), clear: round(clear), count: 1, quiet_5min: 0 }))
    }

    /// The value a raw limit of a trigger stands for.
    fn of_raw(&self, raw: i32, cal: Option<&[u8]>) -> Option<i32> {
        let mut bytes = vec![0u8; self.range().len()];
        let base = Chan { from: match self.from {
            Way::Plain { two, signed, mul, div, .. } => Way::Plain { off: 0, two, signed, mul, div },
            Way::I2c { len, field, .. } => Way::I2c { off: 0, len, crc: false, field },
            Way::Bme { what, .. } => Way::Bme { off: 0, what },
        }, ..*self };
        match self.from {
            Way::Plain { .. } => {
                let le = raw.to_le_bytes();
                let n = bytes.len();
                bytes.copy_from_slice(&le[..n]);
            }
            Way::I2c { field: f, .. } => {
                for i in 0..f.bits as usize {
                    let bit = raw as u32 >> (f.bits as usize - 1 - i) & 1;
                    let at = if f.little { f.bit_off as usize + (f.bits as usize - 8 - i / 8 * 8) + i % 8 } else { f.bit_off as usize + i };
                    *bytes.get_mut(at / 8)? |= (bit as u8) << (7 - at % 8);
                }
            }
            Way::Bme { what, .. } => {
                let (c, _) = calib(cal?)?;
                let temp = |x: u32| c.compensate(&bme_data(x, 0), false).0;
                let (t, h) = if what == 0 { (raw as u32, 0) } else { (first(1 << 20, |x| temp(x) >= 2000), raw as u16) };
                bytes.copy_from_slice(&bme_data(t, h));
            }
        }
        base.value(&bytes, cal.unwrap_or(&[]))
    }
}

fn pull_bits(p: Pull) -> u8 {
    match p {
        Pull::None => 0,
        Pull::Up => 1,
        Pull::Down => 2,
    }
}

/// The steps that read the sources, and where each source ends up.
struct Plan<'a> {
    steps: Vec<(Step<'a>, bool)>,
    chans: Vec<Chan>,
}

fn plan<'a>(r: &Recipe, keep: &'a mut Vec<I2cDesc>) -> Result<Plan<'a>, String> {
    for s in &r.sources {
        if let Input::I2c(d) = s.input
            && !keep.iter().any(|k| k.same_read(&d))
        {
            keep.push(d);
        }
    }
    let keep: &'a [I2cDesc] = keep;
    let mut steps: Vec<(Step, bool)> = Vec::new();
    let mut chans = Vec::new();
    let mut at = 0u8;
    let (mut pins, mut outputs) = (Vec::<u8>::new(), 0);
    for s in &r.sources {
        if let Input::GpioIn { pin, .. } | Input::GpioOut { pin, .. } | Input::Counter { pin, .. } = s.input {
            if pins.contains(&pin) {
                return Err(format!("Pin {pin} is used twice: a pin is either an input or an output"));
            }
            pins.push(pin);
        }
        outputs += matches!(s.input, Input::GpioOut { .. }) as usize;
    }
    if outputs > sensor::MAX_OUTPUTS {
        return Err(format!("At most {} outputs", sensor::MAX_OUTPUTS));
    }
    let mut read: Vec<(usize, u8)> = Vec::new();
    let mut bme: Vec<(u8, u8)> = Vec::new();
    for (i, s) in r.sources.iter().enumerate() {
        let mut plain = |steps: &mut Vec<(Step<'a>, bool)>, step: Step<'a>, signed: bool, mul: u8, div: u8| {
            let n = step.out_len() as u8;
            steps.push((step, false));
            let from = Way::Plain { off: at, two: n == 2, signed, mul, div };
            at = at.saturating_add(n);
            from
        };
        let from = match s.input {
            Input::Battery => plain(&mut steps, Step::Battery, false, 1, 1),
            Input::ChipTemp => plain(&mut steps, Step::ChipTemp, true, 10, 1),
            Input::GpioIn { pin, pull, invert, wake } => {
                let mode = pull_bits(pull) | (invert as u8) << 2 | (wake as u8) << 3;
                plain(&mut steps, Step::Pin { pin, mode }, false, 1, 1)
            }
            Input::Adc { pin, mul16 } => plain(&mut steps, Step::Analog { pin }, false, mul16, 16),
            Input::I2c(d) => {
                let k = keep.iter().position(|k| k.same_read(&d)).ok_or("internal: no read")?;
                let off = match read.iter().find(|x| x.0 == k) {
                    Some(x) => x.1,
                    None => {
                        let d = &keep[k];
                        let mut any = false;
                        for cmd in d.init_commands() {
                            steps.push((Step::Write { addr: d.addr, data: cmd }, false));
                            any = true;
                        }
                        if any {
                            steps.push((Step::Wait { ms: 10 }, false));
                        }
                        if d.trigger_len > 0 {
                            steps.push((Step::Write { addr: d.addr, data: d.trigger_bytes() }, false));
                        }
                        if d.wait_ms > 0 {
                            steps.push((Step::Wait { ms: d.wait_ms }, false));
                        }
                        steps.push((Step::Read { addr: d.addr, first: d.ptr_bytes(), len: d.read_len }, false));
                        let off = at;
                        read.push((k, off));
                        at = at.saturating_add(d.read_len);
                        off
                    }
                };
                Way::I2c { off, len: d.read_len, crc: d.crc, field: d.field }
            }
            Input::Bme280 { addr, what } => {
                let off = match bme.iter().find(|x| x.0 == addr) {
                    Some(x) => x.1,
                    None => {
                        if !bme.is_empty() {
                            return Err("A sensor reads one BME280 only".into());
                        }
                        // Calibration, then one forced measurement of all three.
                        for (reg, len) in [(&[0xD0u8][..], 1), (&[0x88], 24), (&[0xA1], 1), (&[0xE1], 7)] {
                            steps.push((Step::Read { addr, first: reg, len }, true));
                        }
                        steps.push((Step::Write { addr, data: &[0xF2, 0x01] }, false));
                        steps.push((Step::Write { addr, data: &[0xF4, 0x25] }, false));
                        steps.push((Step::Wait { ms: 15 }, false));
                        steps.push((Step::Read { addr, first: &[0xF7], len: 8 }, false));
                        let off = at;
                        bme.push((addr, off));
                        at = at.saturating_add(8);
                        off
                    }
                };
                Way::Bme { off, what }
            }
            Input::GpioOut { pin, active_low } => {
                let t = r.out_time(i as u8);
                plain(&mut steps, Step::Output { pin, flags: active_low as u8, default_s: t.default_s, max_s: t.max_s }, false, 1, 1)
            }
            Input::Counter { .. } => return Err("Counting pulses is not part of this version".into()),
        };
        let map = r.maps.iter().find(|m| m.src as usize == i).map(|m| [m.in_lo as i32, m.in_hi as i32, m.out_lo as i32, m.out_hi as i32]);
        chans.push(Chan { chan: s.chan, kind: s.kind, from, map });
    }
    Ok(Plan { steps, chans })
}

/// The program for a recipe. `cal` is the sensor's calibration message, if it
/// has sent one.
pub fn lower(r: &Recipe, cal: Option<&[u8]>) -> Result<Lowered, String> {
    if r.channel.is_some() || (r.report_to | r.alarm_to) & sensor::TO_CHANNEL != 0 {
        return Err("Sending to a channel is not part of this version: choose owners".into());
    }
    let mut keep = Vec::new();
    let Plan { steps, chans } = plan(r, &mut keep)?;
    let (mut report_to, mut alarm_to) = (r.report_to, r.alarm_to);
    let mut interval = r.interval_s;
    let mut every: Option<u16> = None;
    let mut triggers: Vec<Trigger> = Vec::new();
    let mut trigger_notes: Vec<Note> = Vec::new();
    let mut warnings = Vec::new();
    let mut waits = false;
    // A rule that reports at a time of its own decides how often the sensor wakes.
    for rule in &r.rules {
        if let Cond::Every { secs } = rule.cond {
            every = Some(every.map_or(secs, |e| e.min(secs)));
            interval = interval.min(secs.max(sensor::MIN_INTERVAL_S));
        }
    }
    for rule in &r.rules {
        let mut text: Option<&str> = None;
        for a in &rule.actions {
            match *a {
                Action::Report { to, .. } => report_to |= to,
                Action::Alarm { off, len, to } => {
                    alarm_to |= to;
                    text = Some(r.alarm_text(off, len));
                }
                Action::SetOut { .. } => return Err("Outputs (relay, lamp, buzzer) are not part of this version".into()),
                Action::SetInterval { .. } => return Err("Changing the interval from a rule is not part of this version".into()),
            }
        }
        let flags = if text.is_some() { 0 } else { NO_ALARM };
        let (src, op, value, clear, count, flags) = match rule.cond {
            Cond::Every { .. } if text.is_some() => return Err("A timed rule cannot raise an alarm".into()),
            Cond::Every { .. } => continue,
            Cond::Change { .. } => return Err("\"Changed by\" rules are not part of this version".into()),
            Cond::Compare { src, op, value, clear, count } => (src, op, value, clear, count, flags),
            // A pin that opens or closes: a limit on its 0 or 1.
            Cond::Edge { src, to } => {
                let v = (to != Edge::Low) as i32;
                (src, Cmp::Eq, v, v, 1, if to == Edge::Any { flags } else { flags | SILENT_END })
            }
        };
        let chan = chans.get(src as usize).ok_or("A rule looks at a sensor that is not there")?;
        let Some(mut t) = chan.trigger(op, value, clear, cal)? else {
            waits = true;
            continue;
        };
        t.count = count.max(1);
        t.quiet_5min = rule.limit_5min;
        if matches!(chan.from, Way::Bme { what: 1, .. }) {
            warnings.push("A humidity limit with a BME280 is approximate (worked out for 20 °C)".to_string());
        }
        if triggers.len() == program::MAX_TRIGGERS {
            return Err(format!("At most {} limits", program::MAX_TRIGGERS));
        }
        triggers.push(t);
        trigger_notes.push(Note { rule: rule.id, chan: src as usize, flags, text: text.unwrap_or("").to_string() });
    }
    if waits {
        warnings.push("Limits on this sensor start after its first reading; the setup is then sent again by itself".to_string());
    }
    let mut notes = vec![chans.len() as u8];
    for c in &chans {
        put_chan(&mut notes, c);
    }
    for n in &trigger_notes {
        notes.extend([n.rule, n.chan as u8, n.flags, n.text.len() as u8]);
        notes.extend(n.text.bytes());
    }
    let head = Head {
        flags: r.flags & sensor::FLAG_SLEEP,
        interval_s: interval,
        report_to,
        alarm_to,
        every: every.map_or(0, |e| (e / interval.max(1)).clamp(1, 255) as u8),
    };
    let bytes = program::encode(&head, &steps, &triggers, &notes).map_err(|e| match e {
        sensor::RecipeError::TooLarge => "The setup is too big for the sensor: use fewer rules, sensors or shorter texts".to_string(),
        _ => "The setup is not valid: check intervals (at least 30 s), pins and I2C addresses".to_string(),
    })?;
    Ok(Lowered { bytes: bytes.to_vec(), warnings, waits_for_calibration: waits })
}

/// A node's report as the messages the host keeps and shows (readings and
/// alarms, without the content type byte). `None`: the report does not fit the
/// program.
/// The numbers of a program that a node can summarize over a day: the ones a
/// limit could be set on, the air pressure chips left out.
pub fn daily_fields(program_bytes: &[u8]) -> heapless::Vec<daily::Field, { daily::MAX_FIELDS }> {
    let mut out = heapless::Vec::new();
    let Some((chans, _)) = Program::parse(program_bytes).ok().as_ref().and_then(notes) else { return out };
    for c in chans {
        let field = match c.from {
            Way::Plain { off, two, signed, .. } => daily::Field { bit_off: off as u16 * 8, bits: if two { 16 } else { 8 }, signed, little: true },
            Way::I2c { off, crc, field: f, .. } => {
                let mut bit = f.bit_off as u16;
                if crc {
                    if (bit % 16) + f.bits as u16 > 16 {
                        continue;
                    }
                    bit += bit / 16 * 8;
                }
                daily::Field { bit_off: off as u16 * 8 + bit, bits: f.bits, signed: f.signed, little: f.little }
            }
            Way::Bme { .. } => continue,
        };
        if out.push(field).is_err() {
            break;
        }
    }
    out
}

pub fn readable(program_bytes: &[u8], cal: &[u8], report: &Report) -> Option<Vec<Vec<u8>>> {
    let p = Program::parse(program_bytes).ok()?;
    let (chans, list) = notes(&p)?;
    if report.raw.len() != p.lengths().0 {
        return None;
    }
    // The bytes of steps that failed.
    let mut bad: Vec<std::ops::Range<usize>> = Vec::new();
    let (mut at, mut n) = (0, 0);
    for (s, once) in p.steps() {
        let len = s.out_len();
        if !once && len > 0 {
            if report.failed >> n & 1 != 0 {
                bad.push(at..at + len);
            }
            (at, n) = (at + len, n + 1);
        }
    }
    let value = |c: &Chan| {
        let r = c.range();
        if bad.iter().any(|b| b.start < r.end && r.start < b.end) { None } else { c.value(report.raw, cal) }
    };
    let mut out = Vec::new();
    let values: heapless::Vec<Value, { sensor::MAX_SOURCES }> =
        chans.iter().filter_map(|c| value(c).map(|v| Value { chan: c.chan, kind: c.kind, value: v })).collect();
    if !values.is_empty() {
        let sample = Sample { age_s: report.age_s, values };
        out.push(sensor::encode_readings(report.seq, &[sample]).0.to_vec());
    }
    for (i, note) in list.iter().enumerate() {
        let raised = report.raised >> i & 1 != 0;
        if report.changed >> i & 1 == 0 || note.flags & NO_ALARM != 0 || (!raised && note.flags & SILENT_END != 0) {
            continue;
        }
        let c = &chans[note.chan];
        let seen = value(c).or_else(|| c.unchecked(report.raw, cal));
        let v = Value { chan: c.chan, kind: c.kind, value: seen.unwrap_or(0) };
        out.push(sensor::encode_alarm(note.rule, raised, report.age_s, v, &note.text).to_vec());
    }
    Some(out)
}

/// The recipe a program stands for, as near as it says (to show a setup read
/// back from a node in the designer).
pub fn lift(program_bytes: &[u8], cal: Option<&[u8]>) -> Option<Recipe> {
    let p = Program::parse(program_bytes).ok()?;
    let (chans, list) = notes(&p)?;
    let steps: Vec<(Step, bool)> = p.steps().collect();
    let mut r = Recipe {
        flags: p.flags & sensor::FLAG_SLEEP,
        interval_s: p.interval_s,
        report_to: p.report_to,
        alarm_to: p.alarm_to,
        ..Recipe::default()
    };
    // The step whose bytes start at `off`, and its place in the list.
    let step_at = |off: usize| {
        let mut at = 0;
        steps.iter().enumerate().find_map(|(i, (s, once))| {
            if *once || s.out_len() == 0 {
                return None;
            }
            let here = at;
            at += s.out_len();
            (here == off).then_some((i, *s))
        })
    };
    for c in &chans {
        let (i, step) = step_at(c.range().start)?;
        let input = match (c.from, step) {
            (Way::Plain { .. }, Step::Battery) => Input::Battery,
            (Way::Plain { .. }, Step::ChipTemp) => Input::ChipTemp,
            (Way::Plain { .. }, Step::Pin { pin, mode }) => Input::GpioIn {
                pin,
                pull: match mode & 3 {
                    1 => Pull::Up,
                    2 => Pull::Down,
                    _ => Pull::None,
                },
                invert: mode & 4 != 0,
                wake: mode & 8 != 0,
            },
            (Way::Plain { mul, .. }, Step::Analog { pin }) => Input::Adc { pin, mul16: mul },
            (Way::Plain { .. }, Step::Output { pin, flags, default_s, max_s }) => {
                let t = sensor::OutTime { src: r.sources.len() as u8, default_s, max_s };
                if t != r.out_time(t.src) {
                    r.out_times.push(t).ok()?;
                }
                Input::GpioOut { pin, active_low: flags & program::OUT_ACTIVE_LOW != 0 }
            }
            (Way::Bme { what, .. }, Step::Read { addr, .. }) => Input::Bme280 { addr, what },
            (Way::I2c { len, crc, field, .. }, Step::Read { addr, first, .. }) => {
                let mut d = I2cDesc::new(addr);
                (d.read_len, d.crc, d.field) = (len, crc, field);
                d.ptr.get_mut(..first.len())?.copy_from_slice(first);
                d.ptr_len = first.len() as u8;
                // Before the read: set-up writes, a 10 ms pause, a trigger, a wait.
                let mut from = i;
                while from > 0 && matches!(steps[from - 1], (Step::Write { addr: a, .. } , false) if a == addr) || from > 0 && matches!(steps[from - 1].0, Step::Wait { .. }) {
                    from -= 1;
                }
                let mut before: &[(Step, bool)] = &steps[from..i];
                if let Some(pause) = before.iter().position(|s| matches!(s.0, Step::Wait { ms: 10 }))
                    && pause > 0
                {
                    let mut left = 0;
                    for (s, _) in &before[..pause] {
                        if let Step::Write { data, .. } = s {
                            d.init.get_mut(left..left + 1 + data.len())?[1..].copy_from_slice(data);
                            d.init[left] = data.len() as u8;
                            left += 1 + data.len();
                        }
                    }
                    d.init_len = left as u8;
                    before = &before[pause + 1..];
                }
                for (s, _) in before {
                    match s {
                        Step::Write { data, .. } => {
                            d.trigger.get_mut(..data.len())?.copy_from_slice(data);
                            d.trigger_len = data.len() as u8;
                        }
                        Step::Wait { ms } => d.wait_ms = *ms,
                        _ => {}
                    }
                }
                Input::I2c(d)
            }
            _ => return None,
        };
        r.sources.push(Source { chan: c.chan, kind: c.kind, input }).ok()?;
        if let Some([a, b, x, y]) = c.map {
            let n = |v: i32| i16::try_from(v).ok();
            r.maps.push(Map { src: r.sources.len() as u8 - 1, in_lo: n(a)?, in_hi: n(b)?, out_lo: n(x)?, out_hi: n(y)? }).ok()?;
        }
    }
    if p.every > 0 {
        let secs = (p.interval_s as u32 * p.every as u32).min(u16::MAX as u32) as u16;
        let actions = heapless::Vec::from_slice(&[Action::Report { mask: ((1u16 << r.sources.len()) - 1) as u8, to: 0 }]).ok()?;
        r.rules.push(Rule { id: 0, cond: Cond::Every { secs }, limit_5min: 0, actions }).ok()?;
    }
    for (i, note) in list.iter().enumerate() {
        let t = p.trigger(i)?;
        let c = &chans[note.chan];
        let src = note.chan as u8;
        let pin = matches!(r.sources.get(note.chan)?.input, Input::GpioIn { .. });
        let cond = if pin && t.op == Cmp::Eq && c.map.is_none() {
            let to = if note.flags & SILENT_END == 0 { Edge::Any } else if t.limit == 0 { Edge::Low } else { Edge::High };
            Cond::Edge { src, to }
        } else {
            // A map that runs downwards turned the comparison round.
            let down = c.map.is_some_and(|[a, b, x, y]| (b < a) != (y < x))
                ^ matches!(c.from, Way::I2c { field: f, .. } if (f.mul < 0) != (f.div < 0));
            let op = match (t.op, down) {
                (Cmp::Lt, true) => Cmp::Gt,
                (Cmp::Gt, true) => Cmp::Lt,
                (Cmp::Le, true) => Cmp::Ge,
                (Cmp::Ge, true) => Cmp::Le,
                (o, _) => o,
            };
            Cond::Compare { src, op, value: c.of_raw(t.limit, cal)?, clear: c.of_raw(t.clear, cal)?, count: t.count }
        };
        let mut actions = heapless::Vec::new();
        if note.flags & NO_ALARM != 0 {
            actions.push(Action::Report { mask: ((1u16 << r.sources.len()) - 1) as u8, to: 0 }).ok()?;
        } else {
            let off = r.text.len() as u8;
            r.text.extend_from_slice(note.text.as_bytes()).ok()?;
            actions.push(Action::Alarm { off, len: note.text.len() as u8, to: 0 }).ok()?;
        }
        r.rules.push(Rule { id: note.rule, cond, limit_5min: t.quiet_5min, actions }).ok()?;
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::compile;
    use maarse_core::sensor::program::Watch;
    use maarse_core::sensor::{Message, decode};
    use serde_json::{Value as J, json};

    fn setup(sources: J, rules: J) -> Recipe {
        compile(&json!({"v": 1, "board": "heltec_v4", "interval_s": 60, "sleep": true,
            "report_to": {"owners": [0]}, "alarm_to": {"owners": [0]}, "sources": sources, "rules": rules}))
        .unwrap()
    }

    /// What the host shows for the bytes a node sends, after the node's own look at the limits.
    fn cycle(program: &[u8], watch: &mut Watch, t: u32, raw: &[u8], cal: &[u8]) -> Vec<Message> {
        let p = Program::parse(program).unwrap();
        assert_eq!(raw.len(), p.lengths().0, "the program's bytes");
        let changed = watch.step(&p, t, raw, 0);
        let report = Report { seq: 1, crc: sensor::crc16(program), age_s: 0, raised: watch.raised, changed, failed: 0, raw };
        readable(program, cal, &report).unwrap().iter().map(|m| decode(m).unwrap()).collect()
    }

    fn values(m: &Message) -> Vec<i32> {
        match m {
            Message::Readings { samples, .. } => samples[0].values.iter().map(|v| v.value).collect(),
            _ => Vec::new(),
        }
    }

    fn sht_word(w: u16) -> [u8; 3] {
        let b = w.to_be_bytes();
        let mut crc = 0xFFu8;
        for x in b {
            crc ^= x;
            for _ in 0..8 {
                crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x31 } else { crc << 1 };
            }
        }
        [b[0], b[1], crc]
    }

    #[test]
    fn a_cellar_sensor_from_setup_to_alarm_and_back() {
        let r = setup(
            json!([{"chan": 1, "kind": "temperature", "input": {"type": "i2c", "device": "sht3x", "what": 0}},
                   {"chan": 2, "kind": "humidity", "input": {"type": "i2c", "device": "sht3x", "what": 1}}]),
            json!([{"id": 1, "when": {"type": "every", "secs": 600}, "then": [{"type": "report"}]},
                   {"id": 2, "when": {"type": "compare", "chan": 1, "op": "<", "value": 10.0, "clear": 12.0, "count": 1},
                    "then": [{"type": "alarm", "text": "Cold cellar"}]}]),
        );
        let l = lower(&r, None).unwrap();
        let p = Program::parse(&l.bytes).unwrap();
        // One chip, read once; a report every tenth minute.
        assert_eq!((p.lengths(), p.every, p.n_triggers()), ((6, 0), 10, 1));
        let raw = |celsius: f64| {
            let t = sht_word(((celsius + 45.0) * 65535.0 / 175.0).round() as u16);
            let h = sht_word(32768);
            [t[0], t[1], t[2], h[0], h[1], h[2]]
        };
        let mut w = Watch::default();
        let m = cycle(&l.bytes, &mut w, 0, &raw(15.0), &[]);
        assert_eq!(m.len(), 1);
        let v = values(&m[0]);
        assert!((v[0] - 1500).abs() <= 1 && (v[1] - 5000).abs() <= 1, "{v:?}");
        assert_eq!(cycle(&l.bytes, &mut w, 60, &raw(10.1), &[]).len(), 1, "not below yet");
        let m = cycle(&l.bytes, &mut w, 120, &raw(9.9), &[]);
        assert!(matches!(&m[1], Message::Alarm { raised: true, rule: 2, text, .. } if text.as_slice() == b"Cold cellar"), "{m:?}");
        assert_eq!(cycle(&l.bytes, &mut w, 180, &raw(11.9), &[]).len(), 1, "not warm enough yet");
        assert!(matches!(&cycle(&l.bytes, &mut w, 240, &raw(12.1), &[])[1], Message::Alarm { raised: false, .. }));
        // A broken answer (check byte wrong) gives no value and no alarm.
        let mut bad = raw(9.0);
        bad[2] ^= 1;
        let m = cycle(&l.bytes, &mut w, 300, &bad, &[]);
        // The node cannot check it, so it still warns, with the number it saw.
        assert!(matches!(m.as_slice(), [Message::Alarm { raised: true, value, .. }] if (value.value - 900).abs() <= 1), "{m:?}");
        // The setup read back gives the same program.
        let back = lift(&l.bytes, None).unwrap();
        assert_eq!(lower(&back, None).unwrap().bytes, l.bytes);
    }

    #[test]
    fn a_door_and_a_soil_probe() {
        let r = setup(
            json!([{"chan": 1, "kind": "digital", "input": {"type": "gpio_in", "pin": 6, "pull": "up", "invert": true, "wake": true}},
                   {"chan": 2, "kind": "percent", "input": {"type": "adc", "pin": 4}, "map": {"in": [2600, 1200], "out": [0, 100]}},
                   {"chan": 3, "kind": "voltage", "input": {"type": "battery"}}]),
            json!([{"id": 1, "when": {"type": "edge", "chan": 1, "to": "high"}, "then": [{"type": "alarm", "text": "Door"}]},
                   {"id": 2, "when": {"type": "compare", "chan": 2, "op": "<", "value": 30.0, "clear": 40.0},
                    "then": [{"type": "alarm", "text": "Water the plant"}]}]),
        );
        let l = lower(&r, None).unwrap();
        let raw = |door: u8, mv: u16| {
            let m = mv.to_le_bytes();
            [door, m[0], m[1], 0x68, 0x10]
        };
        let mut w = Watch::default();
        let m = cycle(&l.bytes, &mut w, 0, &raw(0, 1900), &[]);
        assert_eq!(values(&m[0]), vec![0, 5000, 4200]);
        // Dry (a high voltage) and the door opens; the door says nothing when it closes.
        let m = cycle(&l.bytes, &mut w, 60, &raw(1, 2300), &[]);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!(cycle(&l.bytes, &mut w, 120, &raw(0, 2300), &[]).len(), 1);
        let p = Program::parse(&l.bytes).unwrap();
        assert_eq!((p.every, p.wake_pins().len()), (0, 1), "no timed reports, one wake pin");
        let back = lift(&l.bytes, None).unwrap();
        assert_eq!(lower(&back, None).unwrap().bytes, l.bytes);
    }

    #[test]
    fn a_bme280_waits_for_its_calibration() {
        let r = setup(
            json!([{"chan": 1, "kind": "temperature", "input": {"type": "bme280", "what": "temperature"}},
                   {"chan": 2, "kind": "humidity", "input": {"type": "bme280", "what": "humidity"}}]),
            json!([{"id": 1, "when": {"type": "compare", "chan": 1, "op": ">", "value": 30.0}, "then": [{"type": "alarm", "text": "Hot"}]}]),
        );
        let without = lower(&r, None).unwrap();
        assert!(without.waits_for_calibration);
        assert_eq!(Program::parse(&without.bytes).unwrap().n_triggers(), 0);
        // The data sheet's example numbers (humidity ones from a real chip).
        let mut cal = vec![ID_BME280];
        for v in [27504i32, 26435, -1000, 36477, -10685, 3024, 2855, 140, -7, 15500, -14600, 6000] {
            cal.extend((v as u16).to_le_bytes());
        }
        cal.extend([75, 0x72, 0x01, 0x00, 0x13, 0x2D, 0x03, 0x1E]);
        assert_eq!(cal.len(), BME_CAL);
        let with = lower(&r, Some(&cal)).unwrap();
        assert!(!with.waits_for_calibration);
        let t = Program::parse(&with.bytes).unwrap().trigger(0).unwrap();
        let (c, _) = calib(&cal).unwrap();
        let temp = |x: i32| c.compensate(&bme_data(x as u32, 0), false).0;
        assert!(temp(t.limit) <= 3000 && temp(t.limit + 1) > 3000, "{} {}", temp(t.limit), temp(t.limit + 1));
        // 519888 is the data sheet's raw temperature: 25.08 °C.
        let mut w = Watch::default();
        let raw = [0x65, 0x5A, 0xC0, 0x7E, 0xED, 0x00, 0x75, 0x30];
        let m = cycle(&with.bytes, &mut w, 0, &raw, &cal);
        assert_eq!((m.len(), values(&m[0])[0]), (1, 2508));
        let back = lift(&with.bytes, Some(&cal)).unwrap();
        assert_eq!(lower(&back, Some(&cal)).unwrap().bytes, with.bytes);
    }

    #[test]
    fn every_starting_point_gives_a_program_on_both_boards() {
        let all: J = serde_json::from_str(include_str!("../../../sensors/catalog.json")).unwrap();
        for t in all["templates"].as_array().unwrap() {
            for board in ["heltec_v4", "xiao_nrf52840"] {
                let mut s = t["setup"].clone();
                let o = s.as_object_mut().unwrap();
                o.insert("board".into(), json!(board));
                o.insert("report_to".into(), json!({"owners": [0]}));
                o.insert("alarm_to".into(), json!({"owners": [0]}));
                // A board without an analogue pin refuses those with its own words.
                let Ok(r) = compile(&s) else { continue };
                let l = lower(&r, None).unwrap_or_else(|e| panic!("{} on {board}: {e}", t["id"]));
                assert!(Program::parse(&l.bytes).is_ok(), "{}", t["id"]);
            }
        }
    }

    fn relay_setup(extra: J) -> J {
        let mut s = json!({"v": 1, "interval_s": 60, "sleep": false, "report_to": {"owners": [0]},
            "sources": [{"chan": 1, "kind": "temperature", "input": {"type": "chip_temp"}},
                        {"chan": 2, "kind": "digital", "input": {"type": "gpio_out", "pin": 0, "active_low": true, "default_s": 90, "max_s": 600}}],
            "rules": []});
        s.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s
    }

    #[test]
    fn a_relay_lowers_to_an_output_step_with_its_times() {
        let l = lower(&compile(&relay_setup(json!({}))).unwrap(), None).unwrap();
        let p = Program::parse(&l.bytes).unwrap();
        let outs = p.outputs();
        assert_eq!(outs.as_slice(), &[program::OutputSpec { index: 0, pin: 0, active_low: true, default_s: 90, max_s: 600 }]);
        assert!(!p.sleeps(), "the setup said always awake");
        // A setup without times gets 60 seconds and no limit, and sends nothing extra.
        let plain = relay_setup(json!({"sources": [{"chan": 2, "kind": "digital", "input": {"type": "gpio_out", "pin": 0}}]}));
        let r = compile(&plain).unwrap();
        assert!(r.out_times.is_empty());
        let l = lower(&r, None).unwrap();
        assert_eq!(Program::parse(&l.bytes).unwrap().outputs()[0].default_s, 60);
        // And it reads back the same.
        let back = lift(&l.bytes, None).unwrap();
        assert_eq!(lower(&back, None).unwrap().bytes, l.bytes);
        let l2 = lower(&compile(&relay_setup(json!({}))).unwrap(), None).unwrap();
        assert_eq!(lower(&lift(&l2.bytes, None).unwrap(), None).unwrap().bytes, l2.bytes);
    }

    #[test]
    fn the_report_byte_of_a_relay_is_its_state_channel() {
        let l = lower(&compile(&relay_setup(json!({}))).unwrap(), None).unwrap();
        // Chip temperature 21.5 degrees (215 tenths, 2 bytes) and the relay is on.
        let mut w = Watch::default();
        let on = values(&cycle(&l.bytes, &mut w, 0, &[215, 0, 1], &[])[0]);
        assert_eq!(on[1], 1, "channel 2 is 1 when the relay is on: {on:?}");
        let off = values(&cycle(&l.bytes, &mut w, 60, &[215, 0, 0], &[])[0]);
        assert_eq!(off[1], 0);
    }

    #[test]
    fn a_pin_cannot_be_both_an_input_and_an_output_and_three_outputs_are_too_many() {
        let both = relay_setup(json!({"sources": [
            {"chan": 1, "kind": "digital", "input": {"type": "gpio_in", "pin": 0, "pull": "up"}},
            {"chan": 2, "kind": "digital", "input": {"type": "gpio_out", "pin": 0}}]}));
        assert!(lower(&compile(&both).unwrap(), None).err().unwrap().contains("used twice"));
        let three = relay_setup(json!({"sources": [
            {"chan": 1, "kind": "digital", "input": {"type": "gpio_out", "pin": 0}},
            {"chan": 2, "kind": "digital", "input": {"type": "gpio_out", "pin": 6}},
            {"chan": 3, "kind": "digital", "input": {"type": "gpio_out", "pin": 7}}]}));
        assert!(lower(&compile(&three).unwrap(), None).err().unwrap().contains("At most 2 outputs"));
        let bad_time = relay_setup(json!({"sources": [{"chan": 2, "kind": "digital", "input": {"type": "gpio_out", "pin": 0, "default_s": 900, "max_s": 60}}]}));
        assert!(compile(&bad_time).unwrap_err().contains("longer than the longest"));
    }

    #[test]
    fn what_this_version_cannot_do_is_said_plainly() {
        let sources = json!([{"chan": 1, "kind": "temperature", "input": {"type": "chip_temp"}}]);
        let base = |extra: J| {
            let mut s = json!({"v": 1, "interval_s": 60, "report_to": {"owners": [0]}, "sources": sources, "rules": []});
            s.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            lower(&compile(&s).unwrap(), None).map(|l| l.warnings)
        };
        let change = json!({"rules": [{"id": 1, "when": {"type": "change", "chan": 1, "delta": 1.0}, "then": [{"type": "report"}]}]});
        assert!(base(change).unwrap_err().contains("Changed by"));
        // Rules that switch a relay by themselves stay out of this version: the relay is switched by hand.
        let rule_out = json!({"sources": [{"chan": 1, "kind": "temperature", "input": {"type": "chip_temp"}},
                                          {"chan": 2, "kind": "digital", "input": {"type": "gpio_out", "pin": 0}}],
                              "rules": [{"id": 1, "when": {"type": "compare", "chan": 1, "op": ">", "value": 30.0, "clear": 28.0, "count": 1},
                                         "then": [{"type": "set_out", "chan": 2, "on": true}]}]});
        assert!(base(rule_out).unwrap_err().contains("Outputs"));
        assert!(base(json!({"channel": "00112233445566778899aabbccddeeff"})).unwrap_err().contains("channel"));
        assert!(base(json!({})).is_ok());
    }
}
