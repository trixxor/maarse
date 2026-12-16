//! The nRF52840's hardware watchdog (see `maarse_fw_common::health`).
//!
//! Once started it cannot be stopped, and it keeps running through a soft reset: into a
//! newly installed app, and into the UF2 bootloader, which feeds it itself while it waits
//! for a file. It runs while the CPU sleeps (a hung task leaves the CPU asleep) and stops
//! in System OFF (the tag powered off).

use maarse_fw_common::health;

// The boot guard starts the watchdog for a trial with the same timeout.
const _: () = assert!(health::TIMEOUT_S == maarse_nrfboot::WATCHDOG_S);

const WDT_TASKS_START: *mut u32 = 0x4001_0000 as *mut u32;
const WDT_CRV: *mut u32 = 0x4001_0504 as *mut u32;
const WDT_CONFIG: *mut u32 = 0x4001_050C as *mut u32;
pub const WDT_RR0: *mut u32 = 0x4001_0600 as *mut u32;
/// What must be written to a reload register to feed the watchdog.
pub const RELOAD: u32 = 0x6E52_4635;

pub fn feed() {
    // SAFETY: a write of the reload value to the watchdog's first reload register.
    unsafe { core::ptr::write_volatile(WDT_RR0, RELOAD) };
}

/// Starts the watchdog. If it already runs (after a soft reset) the hardware ignores the
/// settings, and this only feeds it.
pub fn start() {
    // SAFETY: plain register writes to the watchdog, which only this module uses (and the
    // update routine, which feeds it while interrupts are off).
    unsafe {
        // 32.768 kHz ticks. SLEEP = run while the CPU sleeps, HALT = pause under a debugger.
        core::ptr::write_volatile(WDT_CRV, health::TIMEOUT_S * 32_768 - 1);
        core::ptr::write_volatile(WDT_CONFIG, 1);
        core::ptr::write_volatile(WDT_TASKS_START, 1);
    }
    feed();
}

/// Tells the boot guard that this firmware came up (see `maarse_nrfboot::note_start`):
/// after a while of running, and before a deliberate restart or power off.
pub fn app_up() {
    const NVMC_READY: *const u32 = 0x4001_E400 as *const u32;
    const NVMC_CONFIG: *mut u32 = 0x4001_E504 as *mut u32;
    // SAFETY: the address is a word of the boot log in internal flash; writing a
    // zero there only clears bits. Nothing else writes that page while the app runs.
    unsafe {
        if let Some(at) = maarse_nrfboot::up_address(|a| core::ptr::read_volatile(a as *const u32)) {
            core::ptr::write_volatile(NVMC_CONFIG, 1);
            core::ptr::write_volatile(at as *mut u32, 0);
            while core::ptr::read_volatile(NVMC_READY) == 0 {}
            core::ptr::write_volatile(NVMC_CONFIG, 0);
        }
    }
}

#[embassy_executor::task]
pub async fn up_task() {
    embassy_time::Timer::after_secs(maarse_nrfboot::UP_AFTER_S as u64).await;
    app_up();
}

#[embassy_executor::task]
pub async fn task() {
    health::supervise(feed).await
}
