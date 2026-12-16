//! Firmware slots A and B on the nRF52840 boards (XIAO nRF52840, WisMesh Tag):
//! the flash map, and the swap/trial logic shared by the boot guard
//! (`firmware/nrf-boot`), the firmware (`firmware/nrf`) and the PC tools.
//!
//! The app always runs from slot A. An update is received into slot B and
//! marked with [`mark_updated`]. At the next start the boot guard swaps the two
//! slots page by page ([`prepare_boot`], `embassy-boot`'s algorithm, resumable
//! after a power loss) and the new app runs on trial. [`confirm`] keeps it. A
//! start without that swaps the old app back.
//!
//! The state page is erased by every cable flash (it is part of the UF2 file),
//! so the guard can never restore an old image over a freshly flashed one.
//!
//! "Erase everything" in the USB flashers uses the same page: the flasher puts
//! [`map::WIPE_MAGIC`] at [`map::WIPE_MARK`] in the file, and the guard erases
//! the user's data at the next start ([`wipe_if_asked`]). The UF2 bootloader
//! cannot do it: it refuses blocks from 0xEA000 up (0xAD000 before 0.5).
#![no_std]
#![forbid(unsafe_code)]

use core::cell::RefCell;

use embassy_boot::{BlockingFirmwareState, BootLoader, BootLoaderConfig};
use embedded_storage::nor_flash::{ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash};

/// The flash map. The same on both boards; no SoftDevice.
pub mod map {
    pub const PAGE: u32 = 4096;
    /// The boot guard. Without a SoftDevice the UF2 bootloader starts here.
    pub const GUARD: u32 = 0x01000;
    pub const GUARD_SIZE: u32 = PAGE;
    /// Swap state and progress.
    pub const STATE: u32 = 0x02000;
    pub const STATE_SIZE: u32 = PAGE;
    /// Slot A: the app runs here. Also the largest image an update accepts and
    /// the most the linker allows.
    pub const APP: u32 = 0x03000;
    pub const APP_SIZE: u32 = 115 * PAGE;
    /// Slot B: one page more than slot A (the swap needs it).
    pub const STAGING: u32 = APP + APP_SIZE;
    pub const STAGING_SIZE: u32 = APP_SIZE + PAGE;
    /// Mailbox and settings (identity, contacts, administrators, sensor,
    /// spare): where they were before slots A and B, so they survive the switch.
    pub const MAIL: u32 = 0xEA000;
    pub const SETTINGS: u32 = 0xEC000;
    /// The staging area's bookkeeping (manifest and finished blocks).
    pub const OTA_META: u32 = 0xF0000;
    /// The boot guard's log of app starts (see `note_start`).
    pub const BOOT_LOG: u32 = 0xF1000;
    /// The UF2 bootloader; never written.
    pub const BOOTLOADER: u32 = 0xF4000;
    /// Everything a node stores about itself and its user lies from here up to
    /// the bootloader: mailbox, identity and settings, contacts, sensor setup,
    /// spare settings, update bookkeeping, boot log and tones.
    pub const DATA: u32 = MAIL;
    /// Where a cable file asks for all of that to be erased: the last 16 bytes
    /// of the state page, which the swap never reaches. The flashers have the
    /// same numbers (`flash.html`, `FlashProtocol.kt`).
    pub const WIPE_MARK: u32 = STATE + STATE_SIZE - 16;
    /// What stands there. The guard holds these bytes too, which is how a
    /// flasher sees that a firmware file can erase.
    pub const WIPE_MAGIC: [u8; 16] = *b"MaarseWipeAll-01";

    const _: () = assert!(GUARD + GUARD_SIZE == STATE && STATE + STATE_SIZE == APP);
    const _: () = assert!(STAGING + STAGING_SIZE <= MAIL);
    const _: () = assert!(DATA >= STAGING + STAGING_SIZE && DATA % PAGE == 0 && BOOTLOADER % PAGE == 0);
    const _: () = assert!(OTA_META >= SETTINGS && OTA_META + PAGE <= BOOTLOADER);
}

/// True if the first two words of a vector table belong to an app linked for
/// slot A: the stack in RAM, and the (thumb) reset handler in the first page of
/// the image, where `cortex-m-rt` puts it. An image linked for another address
/// (for example from before slots A and B) is refused.
pub fn vectors_ok(sp: u32, reset: u32) -> bool {
    (0x2000_0000..=0x2004_0000).contains(&sp) && reset & 1 == 1 && (map::APP..map::APP + map::PAGE).contains(&(reset & !1))
}

/// The hardware watchdog's timeout in seconds. The guard starts it for a trial;
/// the firmware uses the same value.
pub const WATCHDOG_S: u32 = 60;

/// What the state page says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing is going on: run slot A.
    Boot,
    /// An update is marked (before the guard has run), or the new app in slot A
    /// is on trial (after it).
    Swap,
    /// The last update was swapped back out.
    Revert,
}

#[derive(Debug)]
pub struct Error;

impl NorFlashError for Error {
    fn kind(&self) -> NorFlashErrorKind {
        NorFlashErrorKind::Other
    }
}

/// One area of the flash, as a flash of its own.
struct Area<'a, F> {
    flash: &'a RefCell<F>,
    start: u32,
    size: u32,
}

impl<F: NorFlash> ErrorType for Area<'_, F> {
    type Error = Error;
}

impl<F: NorFlash> Area<'_, F> {
    fn check(&self, offset: u32, len: usize) -> Result<(), Error> {
        (offset as usize + len <= self.size as usize).then_some(()).ok_or(Error)
    }
}

impl<F: NorFlash> ReadNorFlash for Area<'_, F> {
    const READ_SIZE: usize = F::READ_SIZE;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Error> {
        self.check(offset, bytes.len())?;
        self.flash.borrow_mut().read(self.start + offset, bytes).map_err(|_| Error)
    }

    fn capacity(&self) -> usize {
        self.size as usize
    }
}

impl<F: NorFlash> NorFlash for Area<'_, F> {
    const WRITE_SIZE: usize = F::WRITE_SIZE;
    const ERASE_SIZE: usize = F::ERASE_SIZE;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Error> {
        self.check(from, to.saturating_sub(from) as usize)?;
        self.flash.borrow_mut().erase(self.start + from, self.start + to).map_err(|_| Error)
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Error> {
        self.check(offset, bytes.len())?;
        self.flash.borrow_mut().write(self.start + offset, bytes).map_err(|_| Error)
    }
}

fn area<F>(flash: &RefCell<F>, start: u32, size: u32) -> Area<'_, F> {
    Area { flash, start, size }
}

/// The word size of the state page (the nRF52840 writes whole words).
const WORD: usize = 4;
/// `embassy-boot`'s magic bytes.
const SWAP_MAGIC: u8 = 0xF0;
const REVERT_MAGIC: u8 = 0xC0;
const BOOT_MAGIC: u8 = 0xD0;

#[repr(align(4))]
struct Aligned<const N: usize>([u8; N]);

/// Where the three areas are. Only the tests use other sizes than [`map`].
#[derive(Clone, Copy)]
struct Layout {
    state: u32,
    app: u32,
    app_size: u32,
    staging: u32,
}

const LAYOUT: Layout = Layout { state: map::STATE, app: map::APP, app_size: map::APP_SIZE, staging: map::STAGING };

fn state_at<F: NorFlash>(flash: &mut F, l: Layout) -> Result<State, Error> {
    let mut w = Aligned([0u8; WORD]);
    flash.read(l.state, &mut w.0).map_err(|_| Error)?;
    Ok(match w.0 {
        [SWAP_MAGIC, SWAP_MAGIC, SWAP_MAGIC, SWAP_MAGIC] => State::Swap,
        [REVERT_MAGIC, REVERT_MAGIC, REVERT_MAGIC, REVERT_MAGIC] => State::Revert,
        _ => State::Boot,
    })
}

fn mark_updated_at<F: NorFlash>(flash: &mut F, l: Layout) -> Result<(), Error> {
    let cell = RefCell::new(&mut *flash);
    let mut aligned = Aligned([0u8; WORD]);
    BlockingFirmwareState::new(area(&cell, l.state, map::STATE_SIZE), &mut aligned.0)
        .mark_updated()
        .map_err(|_| Error)?;
    drop(cell);
    (state_at(flash, l)? == State::Swap).then_some(()).ok_or(Error)
}

fn confirm_at<F: NorFlash>(flash: &mut F, l: Layout) -> Result<(), Error> {
    if state_at(flash, l)? != State::Swap {
        return Ok(());
    }
    flash.write(l.state, &Aligned([BOOT_MAGIC; WORD]).0).map_err(|_| Error)?;
    (state_at(flash, l)? == State::Boot).then_some(()).ok_or(Error)
}

fn prepare_boot_at<F: NorFlash>(flash: &mut F, l: Layout) -> Result<State, Error> {
    let cell = RefCell::new(&mut *flash);
    let mut buf = Aligned([0u8; 256]);
    BootLoader::new(BootLoaderConfig {
        active: area(&cell, l.app, l.app_size),
        dfu: area(&cell, l.staging, l.app_size + map::PAGE),
        state: area(&cell, l.state, map::STATE_SIZE),
    })
    .prepare_boot(&mut buf.0)
    .map_err(|_| Error)?;
    drop(cell);
    state_at(flash, l)
}

/// For the boot guard, before anything else: erases the user's data (from
/// [`map::DATA`] to the bootloader) if the cable file asked for it, and takes
/// the request away when that is done. A power cut starts it over. `magic` is
/// [`map::WIPE_MAGIC`]. Never touches the MBR, the guard, the app or the
/// bootloader.
pub fn wipe_if_asked<F: NorFlash>(flash: &mut F, magic: &[u8; 16]) -> Result<bool, F::Error> {
    let mut mark = Aligned([0u8; 16]);
    flash.read(map::WIPE_MARK, &mut mark.0)?;
    if mark.0 != *magic {
        return Ok(false);
    }
    flash.erase(map::DATA, map::BOOTLOADER)?;
    // Zeros only clear bits: no erase of the state page needed.
    flash.write(map::WIPE_MARK, &Aligned([0u8; 16]).0)?;
    Ok(true)
}

/// Reads the state. `flash` is the whole internal flash (address 0 up).
pub fn state<F: NorFlash>(flash: &mut F) -> Result<State, Error> {
    state_at(flash, LAYOUT)
}

/// Marks the verified image in slot B: the guard swaps it in at the next start.
pub fn mark_updated<F: NorFlash>(flash: &mut F) -> Result<(), Error> {
    mark_updated_at(flash, LAYOUT)
}

/// Keeps the app that runs on trial.
///
/// One word write without an erase (it only clears bits of the "swap" magic),
/// so a power loss leaves the app either on trial or confirmed. `embassy-boot`'s
/// own `mark_booted` erases the page first, and a power loss there leaves the
/// new app running while the state says it was rolled back.
pub fn confirm<F: NorFlash>(flash: &mut F) -> Result<(), Error> {
    confirm_at(flash, LAYOUT)
}

/// The boot guard's work: swaps a marked update in, swaps an unconfirmed one
/// back, or does nothing. Returns the state the app in slot A starts with:
/// [`State::Swap`] means it is on trial. `flash` is the whole internal flash.
pub fn prepare_boot<F: NorFlash>(flash: &mut F) -> Result<State, Error> {
    prepare_boot_at(flash, LAYOUT)
}

/// This many starts in a row without the app coming up, and the guard stops at
/// the bootloader's USB drive.
pub const BOOT_TRIES: u32 = 8;
/// How long an app has to run before it counts as having come up.
pub const UP_AFTER_S: u32 = 10;
/// A log entry of a start whose app has not (yet) come up.
const STARTED: u32 = 0xFFFF_0000;
const LOG_WORDS: u32 = map::PAGE / 4;

/// Entries used in the boot log, read with `word`.
fn log_len(word: &mut impl FnMut(u32) -> u32) -> u32 {
    (0..LOG_WORDS).find(|i| word(map::BOOT_LOG + 4 * i) == u32::MAX).unwrap_or(LOG_WORDS)
}

/// For the app: where to write a zero to say that it came up, if there is a
/// start waiting for that.
pub fn up_address(mut word: impl FnMut(u32) -> u32) -> Option<u32> {
    let at = map::BOOT_LOG + 4 * log_len(&mut word).checked_sub(1)?;
    (word(at) == STARTED).then_some(at)
}

/// For the boot guard, once for each start of an app that cannot be swapped back
/// (no trial is running): notes the start in the log. True when the last
/// `BOOT_TRIES` starts all failed to come up; the guard then stays at the USB
/// drive. That run of failures is closed first, so the start after it (a power
/// cycle, or the bootloader giving up without a computer) tries the app again.
pub fn note_start<F: NorFlash>(flash: &mut F) -> Result<bool, F::Error> {
    let mut failed_read = None;
    let mut word = |at: u32| {
        let mut w = [0u8; 4];
        if let Err(e) = flash.read(at, &mut w) {
            failed_read = Some(e);
        }
        u32::from_le_bytes(w)
    };
    let mut n = log_len(&mut word);
    let waiting = (0..n).rev().take(BOOT_TRIES as usize).take_while(|i| word(map::BOOT_LOG + 4 * i) == STARTED).count();
    if let Some(e) = failed_read {
        return Err(e);
    }
    if waiting == BOOT_TRIES as usize {
        flash.write(map::BOOT_LOG + 4 * (n - 1), &0u32.to_le_bytes())?;
        return Ok(true);
    }
    if n == LOG_WORDS {
        flash.erase(map::BOOT_LOG, map::BOOT_LOG + map::PAGE)?;
        n = 0;
    }
    flash.write(map::BOOT_LOG + 4 * n, &STARTED.to_le_bytes())?;
    Ok(false)
}

#[cfg(test)]
mod tests;
