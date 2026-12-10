//! Firmware update on the nRF52840, with firmware slots A and B (no SoftDevice;
//! the flash map is `maarse_nrfboot::map`, the same on both boards):
//!
//! ```text
//! 0x00000-0x00FFF  MBR
//! 0x01000-0x01FFF  boot guard (firmware/nrf-boot)
//! 0x02000-0x02FFF  swap state and progress
//! 0x03000-0x75FFF  slot A: the app (460 KB)
//! 0x76000-0xE9FFF  slot B: a new firmware, and then the previous one (464 KB)
//! 0xEA000-0xEBFFF  mailbox
//! 0xEC000          identity, radio, administrators
//! 0xED000-0xEEFFF  known contacts, sensor sector
//! 0xEF000          spare sector of the settings page
//! 0xF0000          OTA meta page (manifest + bitmap of finished blocks)
//! 0xF4000-         the Adafruit UF2 bootloader (never touched)
//! ```
//!
//! An update is received into slot B and verified (signature + SHA-256).
//! Installing marks it and restarts; the boot guard swaps the slots (about half
//! a minute, and it carries on after a power loss) and the new firmware runs on
//! trial: until it gets `OtaConfirm` any restart swaps the previous one back, as
//! on the ESP32 boards.

use embassy_nrf::nvmc::Nvmc;
use maarse_core::fastota::WIRE;
use maarse_crypto::ota::{Manifest, board};
use maarse_fw_common::storage::OtaConfig;
use maarse_nrfboot::{State, map, vectors_ok};

#[cfg(feature = "board-wismesh-tag")]
const BOARD: u16 = board::WISMESH_TAG;
#[cfg(not(feature = "board-wismesh-tag"))]
const BOARD: u16 = board::XIAO_NRF52840;

/// Reads from the swap state whether this run is a trial or follows a rollback.
pub fn config(flash: &mut Nvmc<'static>) -> OtaConfig<Nvmc<'static>> {
    let state = maarse_nrfboot::state(flash).unwrap_or(State::Boot);
    OtaConfig {
        board: BOARD,
        staging: map::STAGING,
        capacity: map::APP_SIZE,
        meta: map::OTA_META,
        install,
        trial: state == State::Swap,
        rolled_back: state == State::Revert,
        finish: Some(finish),
        buffers,
    }
}

fn buffers() -> Option<[&'static mut [u8]; 2]> {
    static BUFFERS: static_cell::ConstStaticCell<[[u8; WIRE]; 2]> = static_cell::ConstStaticCell::new([[0; WIRE]; 2]);
    let [a, b] = BUFFERS.try_take()?;
    Some([a, b])
}

fn restart() -> ! {
    cortex_m::peripheral::SCB::sys_reset()
}

/// Ends the trial: `keep` marks the running firmware good; otherwise the node
/// restarts and the boot guard swaps the previous one back.
fn finish(flash: &mut Nvmc<'static>, keep: bool) -> bool {
    if keep { maarse_nrfboot::confirm(flash).is_ok() } else { restart() }
}

fn install(flash: &mut Nvmc<'static>, m: &Manifest, cfg: &OtaConfig<Nvmc<'static>>) -> &'static str {
    use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};
    if m.size == 0 || m.size > cfg.capacity {
        return "The image is too large";
    }
    // Stack pointer in RAM and reset handler at the start of slot A.
    let mut v = [0u8; 8];
    if flash.read(map::STAGING, &mut v).is_err()
        || !vectors_ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]), u32::from_le_bytes([v[4], v[5], v[6], v[7]]))
    {
        return "The image does not look like an app for this address (vector table)";
    }
    // The swap moves what is in slot B, so the finished blocks noted here no
    // longer hold after it.
    if flash.erase(map::OTA_META, map::OTA_META + map::PAGE).is_err() || maarse_nrfboot::mark_updated(flash).is_err() {
        return "Could not mark the update";
    }
    restart()
}
