//! Radio tones: the short tunes a radio with a buzzer (RAK WisMesh Tag) plays.
//!
//! A tune is a list of notes, 2 bytes each (little endian): bits 0-6 the MIDI note
//! (0 = pause), bits 7-15 the length in 10 ms steps (at least 1). At most
//! [`MAX_NOTES`] notes and [`MAX_MS`] in all. One [`kind`] of notification has one
//! tone: a built-in one, one of the person's [`SLOTS`] own ones, or silence.
//!
//! The radio keeps the own tones and the choice per kind in one block of [`LEN`]
//! bytes: `"TON1"` + 4 spare, one tone id per kind, the slots (note count, name
//! length, name, 2 spare, notes) and an FNV-1a checksum. A block that does not
//! check out counts as empty: the built-in choice applies.

/// The kinds of notification.
pub mod kind {
    pub const DIRECT: u8 = 0;
    pub const MENTION: u8 = 1;
    pub const GROUP: u8 = 2;
    pub const CHANNEL: u8 = 3;
    pub const SENSOR: u8 = 4;
    pub const WARNING: u8 = 5;
    pub const CHECK_IN: u8 = 6;
    pub const MESHCORE: u8 = 7;
}
pub const KINDS: usize = 8;
/// `PlayTone` with this kind plays the notes in the command (none: stop).
pub const PLAY_NOTES: u8 = 0xFF;

/// Tone id 0 is silence, 1.. are the built-in tones, [`OWN`].. the own slots.
pub const SILENT: u8 = 0;
pub const OWN: u8 = 16;
pub const SLOTS: usize = 8;
pub const MAX_NOTES: usize = 64;
pub const MAX_BYTES: usize = 2 * MAX_NOTES;
pub const MAX_MS: u32 = 5000;
pub const MAX_NAME: usize = 16;

/// True for the kinds that may break into a tone that is playing.
pub const fn urgent(k: u8) -> bool {
    matches!(k, kind::SENSOR | kind::WARNING | kind::CHECK_IN)
}

/// Encodes a note; `ms` is rounded down to 10 ms.
pub const fn note(midi: u8, ms: u16) -> [u8; 2] {
    ((midi as u16 & 0x7F) | (ms / 10) << 7).to_le_bytes()
}

/// The notes of a tune as (MIDI note, milliseconds).
pub fn notes(data: &[u8]) -> impl Iterator<Item = (u8, u32)> + '_ {
    data.chunks_exact(2).map(|c| {
        let n = u16::from_le_bytes([c[0], c[1]]);
        ((n & 0x7F) as u8, u32::from(n >> 7) * 10)
    })
}

/// A tune the radio accepts: whole notes, none of no length, not too long. Notes
/// below MIDI 48 (131 Hz) are refused: the buzzer cannot be heard there.
pub fn valid(data: &[u8]) -> bool {
    data.len() % 2 == 0
        && data.len() <= MAX_BYTES
        && notes(data).all(|(p, ms)| ms > 0 && (p == 0 || p >= 48))
        && notes(data).map(|(_, ms)| ms).sum::<u32>() <= MAX_MS
}

/// The frequency of a MIDI note in Hz (48 and up).
pub const fn frequency(midi: u8) -> u32 {
    // C8 .. B8 (MIDI 108..119); lower octaves halve it.
    const TOP: [u32; 12] = [4186, 4435, 4699, 4978, 5274, 5588, 5920, 6272, 6645, 7040, 7459, 7902];
    let f = TOP[(midi % 12) as usize];
    let octave = midi / 12;
    if octave <= 9 { f >> (9 - octave) } else { f << (octave - 9) }
}

macro_rules! tune {
    ($(($p:expr, $ms:expr)),*) => {{
        const N: &[[u8; 2]] = &[$(note($p, $ms)),*];
        N.as_flattened()
    }};
}

/// The built-in tones (id 1 and up): name and notes.
pub const BUILT_IN: [(&str, &[u8]); 6] = [
    ("Two beeps", tune!((93, 70), (0, 40), (98, 110))),
    ("Chime", tune!((88, 160), (84, 160), (91, 320))),
    ("Knock", tune!((91, 100), (0, 100), (91, 100))),
    ("Doorbell", tune!((88, 500), (84, 750))),
    ("Alarm", tune!((96, 200), (89, 200), (96, 200), (89, 200), (96, 200), (89, 200), (96, 200), (89, 200), (0, 200), (96, 200), (89, 200), (96, 200), (89, 200))),
    ("SOS", tune!((93, 100), (0, 100), (93, 100), (0, 100), (93, 100), (0, 200), (93, 300), (0, 100), (93, 300), (0, 100), (93, 300), (0, 200), (93, 100), (0, 100), (93, 100), (0, 100), (93, 100))),
];

/// The tone of each kind until the person chooses, in the order of [`kind`].
pub const DEFAULT_KINDS: [u8; KINDS] = [1, 2, 1, 1, 5, 5, 6, 3];

const MAGIC: &[u8; 4] = b"TON1";
const KINDS_OFF: usize = 8;
const SLOTS_OFF: usize = KINDS_OFF + KINDS;
const NAME_OFF: usize = 2;
const NOTES_OFF: usize = 20;
const SLOT_LEN: usize = NOTES_OFF + MAX_BYTES;
const SUM_OFF: usize = SLOTS_OFF + SLOTS * SLOT_LEN;
/// Size of the stored block (a multiple of 4).
pub const LEN: usize = SUM_OFF + 4;
const _: () = assert!(LEN % 4 == 0);

fn checksum(b: &[u8; LEN]) -> [u8; 4] {
    b[..SUM_OFF].iter().fold(0x811C_9DC5u32, |h, &x| (h ^ u32::from(x)).wrapping_mul(0x0100_0193)).to_le_bytes()
}

/// A stored block that can be trusted; anything else is replaced by an empty one.
pub fn check(b: &mut [u8; LEN]) {
    if &b[..4] != MAGIC || b[SUM_OFF..] != checksum(b) {
        b.fill(0);
        b[..4].copy_from_slice(MAGIC);
        b[KINDS_OFF..SLOTS_OFF].copy_from_slice(&DEFAULT_KINDS);
        seal(b);
    }
}

fn seal(b: &mut [u8; LEN]) {
    let sum = checksum(b);
    b[SUM_OFF..].copy_from_slice(&sum);
}

/// The tone id of each kind (of a checked block).
pub fn kinds(b: &[u8; LEN]) -> [u8; KINDS] {
    let mut k = [0; KINDS];
    k.copy_from_slice(&b[KINDS_OFF..SLOTS_OFF]);
    k
}

/// Name and notes of an own slot; `None` when it is empty.
pub fn slot(b: &[u8; LEN], i: usize) -> Option<(&[u8], &[u8])> {
    if i >= SLOTS {
        return None;
    }
    let s = &b[SLOTS_OFF + i * SLOT_LEN..][..SLOT_LEN];
    let (count, name) = (usize::from(s[0]), usize::from(s[1]));
    (1..=MAX_NOTES).contains(&count).then(|| (&s[NAME_OFF..NAME_OFF + name.min(MAX_NAME)], &s[NOTES_OFF..NOTES_OFF + 2 * count]))
}

/// Name and notes of a tone id; `None` for silence and for ids that hold nothing.
pub fn tone(b: &[u8; LEN], id: u8) -> Option<(&[u8], &[u8])> {
    if id >= OWN {
        return slot(b, usize::from(id - OWN));
    }
    let (name, data) = BUILT_IN.get(usize::from(id).checked_sub(1)?)?;
    Some((name.as_bytes(), data))
}

/// Stores an own tone; no notes empties the slot, and the kinds that used it get
/// their built-in tone again. False when the slot or the tune is not acceptable.
pub fn set_slot(b: &mut [u8; LEN], i: usize, name: &[u8], data: &[u8]) -> bool {
    if i >= SLOTS || name.len() > MAX_NAME || !valid(data) {
        return false;
    }
    let s = &mut b[SLOTS_OFF + i * SLOT_LEN..][..SLOT_LEN];
    s.fill(0);
    if data.is_empty() {
        for (k, id) in b[KINDS_OFF..SLOTS_OFF].iter_mut().enumerate() {
            if *id == OWN + i as u8 {
                *id = DEFAULT_KINDS[k];
            }
        }
    } else {
        s[0] = (data.len() / 2) as u8;
        s[1] = name.len() as u8;
        s[NAME_OFF..NAME_OFF + name.len()].copy_from_slice(name);
        s[NOTES_OFF..NOTES_OFF + data.len()].copy_from_slice(data);
    }
    seal(b);
    true
}

/// Sets the tone of each kind; false when an id holds nothing.
pub fn set_kinds(b: &mut [u8; LEN], k: &[u8; KINDS]) -> bool {
    if k.iter().any(|&id| id != SILENT && tone(b, id).is_none()) {
        return false;
    }
    b[KINDS_OFF..SLOTS_OFF].copy_from_slice(k);
    seal(b);
    true
}

/// True if the text addresses `name` as `@name` or `@[name]`.
pub fn mentions(text: &[u8], name: &str) -> bool {
    let name = name.trim();
    let Ok(text) = core::str::from_utf8(text) else { return false };
    if name.is_empty() {
        return false;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let same = |a: char, b: char| a.to_lowercase().eq(b.to_lowercase());
    text.char_indices().filter(|&(_, c)| c == '@').any(|(at, _)| {
        if text[..at].chars().next_back().is_some_and(word) {
            return false;
        }
        let rest = &text[at + 1..];
        let rest = rest.strip_prefix('[').unwrap_or(rest);
        let mut have = rest.chars();
        name.chars().all(|n| have.next().is_some_and(|h| same(h, n))) && !have.next().is_some_and(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> [u8; LEN] {
        let mut b = [0xFF; LEN];
        check(&mut b);
        b
    }

    #[test]
    fn built_in_tones_are_valid() {
        for (_, data) in BUILT_IN {
            assert!(!data.is_empty() && valid(data));
        }
        let b = empty();
        assert!(DEFAULT_KINDS.iter().all(|&id| tone(&b, id).is_some()));
    }

    #[test]
    fn notes_and_frequencies() {
        let data = [note(93, 70), note(0, 5000 - 70)];
        assert_eq!(notes(data.as_flattened()).collect::<std::vec::Vec<_>>(), [(93, 70), (0, 4930)]);
        assert!(valid(data.as_flattened()));
        assert!(!valid([note(93, 70), note(0, 4940)].as_flattened()), "over 5 s");
        assert!(!valid(&note(93, 5)), "no length");
        assert!(!valid(&note(20, 100)), "too low");
        assert!(!valid(&[1]));
        assert_eq!(frequency(69), 440);
        assert_eq!(frequency(93), 1760);
        assert_eq!(frequency(108), 4186);
        assert_eq!(frequency(120), 8372);
    }

    #[test]
    fn own_tones_and_choices() {
        let mut b = empty();
        assert_eq!(kinds(&b), DEFAULT_KINDS);
        assert!(!set_kinds(&mut b, &[OWN, 0, 0, 0, 0, 0, 0, 0]), "empty slot");
        assert!(set_slot(&mut b, 7, b"Horn", &note(72, 600)));
        assert!(set_kinds(&mut b, &[OWN + 7, 0, 1, 2, 3, 4, 5, 6]));
        let mut again = b;
        check(&mut again);
        assert_eq!(again, b);
        assert_eq!(tone(&again, OWN + 7), Some((&b"Horn"[..], &note(72, 600)[..])));
        assert!(!set_slot(&mut b, 8, b"x", &note(72, 600)));
        assert!(!set_slot(&mut b, 0, &[b'x'; 17], &note(72, 600)));
        assert!(set_slot(&mut b, 7, b"", &[]));
        assert_eq!(slot(&b, 7), None);
        assert_eq!(kinds(&b)[0], DEFAULT_KINDS[0], "back to the built-in choice");
        b[20] ^= 1;
        check(&mut b);
        assert_eq!(b, empty());
    }

    #[test]
    fn mention() {
        assert!(mentions(b"hi @Anna!", "anna"));
        assert!(mentions("@[Bo Ø] kom".as_bytes(), "bo ø"));
        assert!(!mentions(b"mail@anna", "anna"));
        assert!(!mentions(b"@annabel", "anna"));
        assert!(!mentions(b"anna", "anna"));
        assert!(!mentions(b"@anna", ""));
    }
}
