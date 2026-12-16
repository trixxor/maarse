//! The boot guard of the nRF52840 boards. The UF2 bootloader starts it; it
//! swaps firmware slots A and B when asked to (see `maarse_nrfboot`) and then
//! starts the app in slot A. It is only ever written by a cable flash. When that
//! flash asks for it ("erase everything"), it first erases the node's data.
//!
//! Every app starts with the watchdog running, so one that hangs before it starts
//! the watchdog itself is restarted too (and, on trial, swapped back).
//!
//! If slot A holds no app for this address, or an app that cannot be swapped back
//! keeps failing to come up, the guard goes to the bootloader's USB drive, so a
//! cable is enough to repair the board. Without a computer the bootloader leaves
//! the drive again after a few seconds and the app gets new tries.
#![no_std]
#![no_main]

use cortex_m_rt::{entry, exception};
use embedded_storage::nor_flash::{ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash};
use maarse_nrfboot::{State, WATCHDOG_S, map, note_start, prepare_boot, vectors_ok, wipe_if_asked};

// The numbers build.rs links with.
const _: () = assert!(map::GUARD == 0x1000 && map::GUARD_SIZE == 0x1000);

const NVMC_READY: *const u32 = 0x4001_E400 as *const u32;
const NVMC_CONFIG: *mut u32 = 0x4001_E504 as *mut u32;
const NVMC_ERASEPAGE: *mut u32 = 0x4001_E508 as *mut u32;
const WDT_TASKS_START: *mut u32 = 0x4001_0000 as *mut u32;
const WDT_CRV: *mut u32 = 0x4001_0504 as *mut u32;
const WDT_CONFIG: *mut u32 = 0x4001_050C as *mut u32;
const WDT_RR0: *mut u32 = 0x4001_0600 as *mut u32;
const WDT_RELOAD: u32 = 0x6E52_4635;
const POWER_GPREGRET: *mut u32 = 0x4000_051C as *mut u32;
/// What the Adafruit bootloader reads from GPREGRET to stay as a USB drive.
const DFU_MAGIC_UF2: u32 = 0x57;
/// Kept as bytes in the guard: the flashers look for them in a firmware file
/// before they offer to erase with it.
static WIPE_MAGIC: [u8; 16] = map::WIPE_MAGIC;

#[derive(Debug)]
struct Refused;

impl NorFlashError for Refused {
    fn kind(&self) -> NorFlashErrorKind {
        NorFlashErrorKind::Other
    }
}

/// The internal flash, feeding the watchdog (a swap takes about half a minute,
/// and a watchdog started before the restart keeps running).
struct Flash;

fn feed() {
    // SAFETY: writing the reload value to the watchdog does nothing else.
    unsafe { core::ptr::write_volatile(WDT_RR0, WDT_RELOAD) }
}

fn wait() {
    // SAFETY: a read of the NVMC's ready register.
    while unsafe { core::ptr::read_volatile(NVMC_READY) } == 0 {}
}

fn mode(m: u32) {
    // SAFETY: selects read, write or erase in the NVMC.
    unsafe { core::ptr::write_volatile(NVMC_CONFIG, m) }
    wait();
}

/// Never the MBR, the guard itself or the bootloader.
fn writable(from: u32, to: u32) -> Result<(), Refused> {
    (from >= map::STATE && from <= to && to <= map::BOOTLOADER).then_some(()).ok_or(Refused)
}

impl ErrorType for Flash {
    type Error = Refused;
}

impl ReadNorFlash for Flash {
    const READ_SIZE: usize = 1;

    fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Refused> {
        for (i, b) in bytes.iter_mut().enumerate() {
            // SAFETY: internal flash can always be read; callers stay above the guard.
            *b = unsafe { core::ptr::read_volatile((offset as usize + i) as *const u8) };
        }
        Ok(())
    }

    fn capacity(&self) -> usize {
        map::BOOTLOADER as usize
    }
}

impl NorFlash for Flash {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = map::PAGE as usize;

    fn erase(&mut self, from: u32, to: u32) -> Result<(), Refused> {
        writable(from, to)?;
        let mut page = from;
        while page < to {
            feed();
            mode(2);
            // SAFETY: a page between the guard and the bootloader (checked above).
            unsafe { core::ptr::write_volatile(NVMC_ERASEPAGE, page) }
            wait();
            mode(0);
            page += map::PAGE;
        }
        Ok(())
    }

    fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Refused> {
        writable(offset, offset + bytes.len() as u32)?;
        feed();
        mode(1);
        for (i, w) in bytes.chunks_exact(4).enumerate() {
            let w = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            // SAFETY: a word between the guard and the bootloader (checked above).
            unsafe { core::ptr::write_volatile((offset as usize + 4 * i) as *mut u32, w) }
            wait();
        }
        mode(0);
        Ok(())
    }
}

fn usb_drive() -> ! {
    // SAFETY: GPREGRET only tells the bootloader what to do after the restart.
    unsafe { core::ptr::write_volatile(POWER_GPREGRET, DFU_MAGIC_UF2) }
    cortex_m::peripheral::SCB::sys_reset();
}

#[entry]
fn main() -> ! {
    // Before the app can read any of it. A request that could not be carried
    // out stays, so the restart tries again.
    if wipe_if_asked(&mut Flash, core::hint::black_box(&WIPE_MAGIC)).is_err() {
        cortex_m::peripheral::SCB::sys_reset();
    }
    // A flash error is not expected; starting again picks up where it stopped.
    let Ok(state) = prepare_boot(&mut Flash) else { cortex_m::peripheral::SCB::sys_reset() };

    let mut vectors = [0u8; 8];
    let _ = Flash.read(map::APP, &mut vectors);
    let sp = u32::from_le_bytes([vectors[0], vectors[1], vectors[2], vectors[3]]);
    let reset = u32::from_le_bytes([vectors[4], vectors[5], vectors[6], vectors[7]]);
    if !vectors_ok(sp, reset) {
        usb_drive();
    }
    // On trial the next restart swaps back anyway.
    if state != State::Swap && matches!(note_start(&mut Flash), Ok(true)) {
        usb_drive();
    }

    // The same settings as the app uses (ignored if the watchdog already runs).
    // SAFETY: plain watchdog register writes.
    unsafe {
        core::ptr::write_volatile(WDT_CRV, WATCHDOG_S * 32_768 - 1);
        core::ptr::write_volatile(WDT_CONFIG, 1);
        core::ptr::write_volatile(WDT_TASKS_START, 1);
    }
    feed();

    // SAFETY: slot A holds an app for this address (checked above). Interrupts
    // left over from the bootloader are turned off, and the app's vector table
    // is used from here on.
    unsafe {
        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        for i in 0..2 {
            nvic.icer[i].write(u32::MAX);
            nvic.icpr[i].write(u32::MAX);
        }
        (*cortex_m::peripheral::SCB::PTR).vtor.write(map::APP);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        cortex_m::asm::bootload(map::APP as *const u32)
    }
}

#[exception]
unsafe fn HardFault(_: &cortex_m_rt::ExceptionFrame) -> ! {
    cortex_m::peripheral::SCB::sys_reset()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    cortex_m::peripheral::SCB::sys_reset()
}
