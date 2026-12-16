//! The swap and the trial on a model of the nRF52840's flash, with the power cut
//! at every flash operation. A cut operation is left half done.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::*;

const PAGE: usize = map::PAGE as usize;

/// What is left of the operation the power cut hits.
#[derive(Clone, Copy, Debug)]
enum Torn {
    /// Nothing happened.
    Not,
    /// Half of it happened (the first half of the page, or of the word's bytes).
    Half,
    /// Some bits changed, spread over the whole page or word.
    Bits,
    /// All of it happened.
    All,
}

const TORN: [Torn; 4] = [Torn::Not, Torn::Half, Torn::Bits, Torn::All];

/// NOR flash: erase sets bits, a write only clears them, whole words, at most
/// two writes of a word between erases (nRF52840 datasheet).
struct Flash {
    data: Vec<u8>,
    writes: Vec<u8>,
    /// Erases and word writes so far.
    ops: u64,
    /// The operation the power is cut in.
    cut_at: Option<(u64, Torn)>,
    dead: bool,
    /// Notes which operations are erases or writes to the state page.
    interesting: Option<(u32, Vec<u64>)>,
}

impl Flash {
    fn new() -> Self {
        let size = map::BOOTLOADER as usize;
        Flash { data: vec![0xFF; size], writes: vec![0; size / 4], ops: 0, cut_at: None, dead: false, interesting: None }
    }

    /// `Some(torn)` if the power goes in this operation.
    fn step(&mut self) -> Result<Option<Torn>, Error> {
        if self.dead {
            return Err(Error);
        }
        let n = self.ops;
        self.ops += 1;
        match self.cut_at {
            Some((at, torn)) if at == n => {
                self.dead = true;
                Ok(Some(torn))
            }
            _ => Ok(None),
        }
    }

    fn power_on(&mut self) {
        self.dead = false;
        self.cut_at = None;
    }
}

fn noise(i: usize) -> u8 {
    (i as u32).wrapping_mul(2_654_435_761).rotate_left(13) as u8
}

impl ErrorType for Flash {
    type Error = Error;
}

impl ReadNorFlash for Flash {
    const READ_SIZE: usize = 1;
    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
        if self.dead {
            return Err(Error);
        }
        let o = offset as usize;
        bytes.copy_from_slice(&self.data[o..o + bytes.len()]);
        Ok(())
    }
    fn capacity(&self) -> usize {
        self.data.len()
    }
}

impl NorFlash for Flash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = PAGE;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
        let (from, to) = (from as usize, to as usize);
        assert!(from % PAGE == 0 && to % PAGE == 0 && from >= map::STATE as usize, "erase {from:#x}..{to:#x}");
        for page in (from..to).step_by(PAGE) {
            if let Some((_, v)) = &mut self.interesting {
                v.push(self.ops);
            }
            match self.step()? {
                None => {
                    self.data[page..page + PAGE].fill(0xFF);
                    self.writes[page / 4..(page + PAGE) / 4].fill(0);
                }
                Some(torn) => {
                    match torn {
                        Torn::Not => {}
                        Torn::Half => self.data[page..page + PAGE / 2].fill(0xFF),
                        Torn::Bits => (0..PAGE).for_each(|i| self.data[page + i] |= noise(i)),
                        Torn::All => self.data[page..page + PAGE].fill(0xFF),
                    }
                    return Err(Error);
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
        let o = offset as usize;
        assert!(o % 4 == 0 && bytes.len() % 4 == 0 && o >= map::STATE as usize, "write {o:#x}");
        for (k, word) in bytes.chunks(4).enumerate() {
            let a = o + 4 * k;
            if let Some((state, v)) = &mut self.interesting {
                let in_state = (*state as usize..*state as usize + PAGE).contains(&a);
                // The first, a middle and the last word of every data page.
                if in_state || matches!(a % PAGE, 0 | 2048 | 4092) {
                    v.push(self.ops);
                }
            }
            let torn = self.step()?;
            self.writes[a / 4] += 1;
            assert!(self.writes[a / 4] <= 2, "word {a:#x} written three times");
            for (i, b) in word.iter().enumerate() {
                match torn {
                    None | Some(Torn::All) => self.data[a + i] &= b,
                    Some(Torn::Half) if i < 2 => self.data[a + i] &= b,
                    Some(Torn::Bits) => self.data[a + i] &= b | noise(a + i),
                    _ => {}
                }
            }
            if torn.is_some() {
                return Err(Error);
            }
        }
        Ok(())
    }
}

/// Four pages per slot: small enough to cut every single operation.
const SMALL: Layout = Layout { state: map::STATE, app: map::APP, app_size: 4 * map::PAGE, staging: map::APP + 4 * map::PAGE };

fn image(l: Layout, tag: u8) -> Vec<u8> {
    (0..l.app_size as usize).map(|i| tag ^ noise(i / 4).wrapping_add(i as u8)).collect()
}

/// A board that runs `old`, with `new` received into slot B.
fn board(l: Layout) -> (Flash, Vec<u8>, Vec<u8>) {
    let (old, new) = (image(l, 0x11), image(l, 0x77));
    let mut f = Flash::new();
    f.write(l.app, &old).unwrap();
    f.write(l.staging, &new).unwrap();
    f.ops = 0;
    (f, old, new)
}

fn slot_a(f: &Flash, l: Layout) -> &[u8] {
    &f.data[l.app as usize..(l.app + l.app_size) as usize]
}

/// Power on and let the guard finish.
fn boot(f: &mut Flash, l: Layout) -> State {
    f.power_on();
    prepare_boot_at(f, l).expect("the guard failed with the power on")
}

/// Runs the guard with the power cut at operation `at` (counted from now).
fn boot_cut(f: &mut Flash, l: Layout, at: u64, torn: Torn) {
    f.power_on();
    f.cut_at = Some((f.ops + at, torn));
    let _ = prepare_boot_at(f, l);
}

/// How many operations the next run of the guard takes, and which of them are
/// worth cutting on a large layout.
fn plan(f: &Flash, l: Layout) -> (u64, Vec<u64>) {
    let mut c = Flash { data: f.data.clone(), writes: f.writes.clone(), ops: 0, cut_at: None, dead: false, interesting: Some((l.state, Vec::new())) };
    prepare_boot_at(&mut c, l).unwrap();
    (c.ops, c.interesting.unwrap().1)
}

fn clone(f: &Flash) -> Flash {
    Flash { data: f.data.clone(), writes: f.writes.clone(), ops: f.ops, cut_at: None, dead: false, interesting: None }
}

/// After any cut during the swap in: the new app on trial, or the old one back.
/// Either way the next start without a confirm gives the old app.
fn check_after_swap(f: &mut Flash, l: Layout, old: &[u8], new: &[u8], what: &str) {
    let s = boot(f, l);
    if s == State::Swap {
        assert!(slot_a(f, l) == new, "{what}: on trial, but slot A is not the new app");
        let s = boot(f, l);
        assert!(s != State::Swap, "{what}: still on trial after the swap back");
    }
    assert!(slot_a(f, l) == old, "{what}: the old app is not back");
    assert_ne!(boot(f, l), State::Swap, "{what}");
    assert!(slot_a(f, l) == old, "{what}: a later start changed slot A");
}

fn cut_everywhere(l: Layout, every_op: bool) {
    let (mut f, old, new) = board(l);
    mark_updated_at(&mut f, l).unwrap();
    let points = |f: &Flash| {
        let (n, some) = plan(f, l);
        if every_op { (0..n).collect() } else { some }
    };
    // Cuts while swapping the new app in.
    let swap_points: Vec<u64> = points(&f);
    assert!(!swap_points.is_empty());
    for (k, &at) in swap_points.iter().enumerate() {
        // Every kind of torn operation on the small layout, in turn on the large one.
        let kinds: &[Torn] = if every_op { &TORN } else { core::slice::from_ref(&TORN[k % 4]) };
        for &torn in kinds {
            let mut g = clone(&f);
            boot_cut(&mut g, l, at, torn);
            check_after_swap(&mut g, l, &old, &new, &std::format!("swap, op {at} {torn:?}"));
        }
    }
    // Cuts while swapping back.
    assert_eq!(boot(&mut f, l), State::Swap);
    assert!(slot_a(&f, l) == new);
    for (k, &at) in points(&f).iter().enumerate() {
        let kinds: &[Torn] = if every_op { &TORN } else { core::slice::from_ref(&TORN[k % 4]) };
        for &torn in kinds {
            let mut g = clone(&f);
            boot_cut(&mut g, l, at, torn);
            let s = boot(&mut g, l);
            assert_ne!(s, State::Swap, "swap back, op {at} {torn:?}: on trial again");
            assert!(slot_a(&g, l) == old, "swap back, op {at} {torn:?}: the old app is not back");
        }
    }
}

#[test]
fn update_trial_confirm_and_the_next_update() {
    let (mut f, old, new) = board(SMALL);
    assert_eq!(boot(&mut f, SMALL), State::Boot);
    assert!(slot_a(&f, SMALL) == old);
    mark_updated_at(&mut f, SMALL).unwrap();
    assert_eq!(boot(&mut f, SMALL), State::Swap);
    assert!(slot_a(&f, SMALL) == new);
    confirm_at(&mut f, SMALL).unwrap();
    for _ in 0..3 {
        assert_eq!(boot(&mut f, SMALL), State::Boot);
        assert!(slot_a(&f, SMALL) == new);
    }
    // The next update is received into slot B and swaps and reverts the same way.
    let third = image(SMALL, 0x3c);
    f.erase(SMALL.staging, SMALL.staging + SMALL.app_size + map::PAGE).unwrap();
    f.write(SMALL.staging, &third).unwrap();
    mark_updated_at(&mut f, SMALL).unwrap();
    assert_eq!(boot(&mut f, SMALL), State::Swap);
    assert!(slot_a(&f, SMALL) == third);
    assert_eq!(boot(&mut f, SMALL), State::Revert);
    assert!(slot_a(&f, SMALL) == new);
    // Rolled back stays reported until the next update.
    assert_eq!(boot(&mut f, SMALL), State::Revert);
    // And after a rollback an update still works.
    f.erase(SMALL.staging, SMALL.staging + SMALL.app_size + map::PAGE).unwrap();
    f.write(SMALL.staging, &old).unwrap();
    mark_updated_at(&mut f, SMALL).unwrap();
    assert_eq!(boot(&mut f, SMALL), State::Swap);
    assert!(slot_a(&f, SMALL) == old);
}

#[test]
fn power_cut_at_every_operation() {
    cut_everywhere(SMALL, true);
}

/// The real sizes: cuts at every erase, every write to the state page and at
/// the first, middle and last word of every copied page.
#[test]
fn power_cut_on_the_real_map() {
    cut_everywhere(LAYOUT, false);
}

#[test]
fn power_cut_twice() {
    let (mut f, old, new) = board(SMALL);
    mark_updated_at(&mut f, SMALL).unwrap();
    let (n, _) = plan(&f, SMALL);
    // A second cut while the first one's work is picked up.
    for at in (0..n).step_by(97) {
        for second in (0..n).step_by(131) {
            let mut g = clone(&f);
            boot_cut(&mut g, SMALL, at, TORN[(at % 4) as usize]);
            boot_cut(&mut g, SMALL, second, TORN[(second % 4) as usize]);
            check_after_swap(&mut g, SMALL, &old, &new, &std::format!("op {at}, then {second}"));
        }
    }
}

#[test]
fn power_cut_while_marking_the_update() {
    // From a fresh cable flash, after a confirmed update and after a rollback.
    for history in 0..3 {
        let (mut f, old, new) = board(SMALL);
        if history > 0 {
            mark_updated_at(&mut f, SMALL).unwrap();
            assert_eq!(boot(&mut f, SMALL), State::Swap);
            if history == 1 {
                confirm_at(&mut f, SMALL).unwrap();
            } else {
                assert_eq!(boot(&mut f, SMALL), State::Revert);
            }
            // Receive the next one.
            let next = if history == 1 { &old } else { &new };
            f.erase(SMALL.staging, SMALL.staging + SMALL.app_size + map::PAGE).unwrap();
            f.write(SMALL.staging, next).unwrap();
        }
        let running = slot_a(&f, SMALL).to_vec();
        let staged = f.data[SMALL.staging as usize..(SMALL.staging + SMALL.app_size) as usize].to_vec();
        let before = f.ops;
        let mut c = clone(&f);
        mark_updated_at(&mut c, SMALL).unwrap();
        for at in 0..c.ops - before {
            for torn in TORN {
                let mut g = clone(&f);
                g.cut_at = Some((g.ops + at, torn));
                let _ = mark_updated_at(&mut g, SMALL);
                let what = std::format!("history {history}, op {at} {torn:?}");
                match boot(&mut g, SMALL) {
                    State::Swap => {
                        assert!(slot_a(&g, SMALL) == staged, "{what}");
                        boot(&mut g, SMALL);
                        assert!(slot_a(&g, SMALL) == running, "{what}: no way back");
                    }
                    _ => assert!(slot_a(&g, SMALL) == running, "{what}: slot A changed"),
                }
            }
        }
    }
}

#[test]
fn power_cut_while_confirming() {
    let (mut f, old, new) = board(SMALL);
    mark_updated_at(&mut f, SMALL).unwrap();
    assert_eq!(boot(&mut f, SMALL), State::Swap);
    for torn in TORN {
        let mut g = clone(&f);
        g.cut_at = Some((g.ops, torn));
        assert!(confirm_at(&mut g, SMALL).is_err());
        match boot(&mut g, SMALL) {
            // Confirmed: the new app stays.
            State::Boot => assert!(slot_a(&g, SMALL) == new, "{torn:?}"),
            // Not confirmed: the old one is back, and says so.
            State::Revert => assert!(slot_a(&g, SMALL) == old, "{torn:?}"),
            State::Swap => panic!("{torn:?}: still on trial"),
        }
    }
}

/// The app confirms nothing when no trial runs (and writes nothing).
#[test]
fn confirm_without_a_trial_writes_nothing() {
    let (mut f, _, _) = board(SMALL);
    confirm_at(&mut f, SMALL).unwrap();
    assert_eq!(f.ops, 0);
}

#[test]
fn only_images_for_slot_a_are_accepted() {
    assert!(vectors_ok(0x2004_0000, map::APP + 0x201));
    // Linked for the layout from before slots A and B, the guard itself, not thumb, no stack.
    assert!(!vectors_ok(0x2004_0000, 0x26201));
    assert!(!vectors_ok(0x2004_0000, 0x27201));
    assert!(!vectors_ok(0x2004_0000, map::GUARD + 0x201));
    assert!(!vectors_ok(0x2004_0000, map::APP + 0x200));
    assert!(!vectors_ok(0xFFFF_FFFF, 0xFFFF_FFFF));
}

#[test]
fn the_boot_log_gives_up_after_eight_failed_starts_and_then_tries_again() {
    fn word(f: &Flash, a: u32) -> u32 {
        u32::from_le_bytes(f.data[a as usize..a as usize + 4].try_into().unwrap())
    }
    fn up(f: &mut Flash) {
        if let Some(at) = up_address(|a| word(f, a)) {
            f.write(at, &0u32.to_le_bytes()).unwrap();
        }
    }
    let mut f = Flash::new();
    // An app that comes up never counts, over more starts than the page holds.
    for _ in 0..3000 {
        assert!(!note_start(&mut f).unwrap());
        up(&mut f);
    }
    // Eight failures in a row, then the drive, then new tries.
    for _ in 0..3 {
        for i in 0..BOOT_TRIES {
            assert!(!note_start(&mut f).unwrap(), "start {i}");
        }
        assert!(note_start(&mut f).unwrap());
    }
    // Seven failures and one good start: the count begins again.
    for _ in 0..BOOT_TRIES - 1 {
        assert!(!note_start(&mut f).unwrap());
    }
    up(&mut f);
    for _ in 0..BOOT_TRIES {
        assert!(!note_start(&mut f).unwrap());
    }
    // Whatever an older firmware left in the page does not count as failures.
    let mut f = Flash::new();
    for b in &mut f.data[map::BOOT_LOG as usize..(map::BOOT_LOG + map::PAGE) as usize] {
        *b = 0x5A;
    }
    assert!(!note_start(&mut f).unwrap());
    assert!(up_address(|a| word(&f, a)).is_some());
}

/// A used board: data everywhere it may be, firmware in both slots, and the
/// request a cable file leaves.
fn to_wipe(ask: bool) -> Flash {
    let mut f = Flash::new();
    for (i, b) in f.data.iter_mut().enumerate() {
        *b = noise(i);
    }
    let state = map::STATE as usize;
    f.data[state..state + PAGE].fill(0xFF);
    if ask {
        let at = map::WIPE_MARK as usize;
        f.data[at..at + 16].copy_from_slice(&map::WIPE_MAGIC);
    }
    f
}

fn wiped(f: &Flash, before: &Flash, what: &str) {
    let (data, state, app) = (map::DATA as usize, map::STATE as usize, map::APP as usize);
    assert!(f.data[data..].iter().all(|&b| b == 0xFF), "{what}: data left");
    // MBR, guard and both firmware slots are as they were.
    assert!(f.data[..state] == before.data[..state], "{what}: guard");
    assert!(f.data[app..data] == before.data[app..data], "{what}: firmware");
}

#[test]
fn a_cable_file_can_ask_for_everything_to_be_erased() {
    // The request lies in the state page, inside what the UF2 bootloader accepts.
    assert_eq!((map::WIPE_MARK, map::DATA, map::BOOTLOADER), (0x2FF0, 0xEA000, 0xF4000));
    let mut f = to_wipe(true);
    let before = clone(&f);
    assert!(wipe_if_asked(&mut f, &map::WIPE_MAGIC).unwrap());
    wiped(&f, &before, "asked");
    assert_eq!(state(&mut f).unwrap(), State::Boot);
    // Only once: what the node stores afterwards stays.
    f.write(map::SETTINGS, b"MRS1").unwrap();
    assert!(!wipe_if_asked(&mut f, &map::WIPE_MAGIC).unwrap());
    assert_eq!(&f.data[map::SETTINGS as usize..][..4], b"MRS1");
}

#[test]
fn without_the_request_nothing_is_erased() {
    let mut f = to_wipe(false);
    assert!(!wipe_if_asked(&mut f, &map::WIPE_MAGIC).unwrap());
    assert_eq!(f.ops, 0);
}

#[test]
fn power_cut_while_erasing_everything() {
    let mut full = to_wipe(true);
    let before = clone(&full);
    wipe_if_asked(&mut full, &map::WIPE_MAGIC).unwrap();
    // Ten pages and the four words of the request.
    assert_eq!(full.ops, 14);
    for at in 0..full.ops {
        for torn in TORN {
            let mut f = clone(&before);
            f.cut_at = Some((at, torn));
            assert!(wipe_if_asked(&mut f, &map::WIPE_MAGIC).is_err());
            f.power_on();
            // Either the request is still whole, or the erase had finished.
            wipe_if_asked(&mut f, &map::WIPE_MAGIC).unwrap();
            wiped(&f, &before, &std::format!("cut in {at} {torn:?}"));
        }
    }
}
