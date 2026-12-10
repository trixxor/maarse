//! Firmware update on the ESP32-S3 with ESP-IDF's two OTA partitions.
//!
//! Flash-layout (partitions.csv):
//!
//! ```text
//! 0x009000  nvs       16 KB
//! 0x00D000  otadata    8 KB   (which app partition the bootloader starts)
//! 0x00F000  phy_init   4 KB
//! 0x010000  ota_0      2 MB   (the same place as the old `factory`)
//! 0x210000  maarse    64 KB   (unchanged: settings, mailbox, OTA meta page)
//! 0x220000  ota_1      2 MB
//! ```
//!
//! The new firmware is written to the partition that is not running, and
//! verified (signature + SHA-256). Then `otadata` points to it (state `New`),
//! and the node restarts. The new firmware runs on trial: until it gets
//! `OtaConfirm` (keep) it is not marked `Valid`. Any restart before that, or
//! 15 minutes without a confirmation, marks it `Invalid` and restarts; the
//! bootloader then starts the old firmware. (The stock bootloader has no
//! rollback of its own; it only skips an `Invalid` otadata entry.)

use esp_bootloader_esp_idf::ota::OtaImageState;
use esp_bootloader_esp_idf::ota_updater::OtaUpdater;
use alloc::vec::Vec;
use embedded_storage::nor_flash::NorFlash;
use maarse_core::fastota::BUFFER;
use esp_bootloader_esp_idf::partitions::{self, AppPartitionSubType, PARTITION_TABLE_MAX_LEN};
use esp_storage::FlashStorage;
use maarse_crypto::ota::{Manifest, board};
use maarse_fw_common::storage::OtaConfig;

#[cfg(feature = "board-heltec-v4")]
const BOARD: u16 = board::HELTEC_V4;
#[cfg(not(feature = "board-heltec-v4"))]
const BOARD: u16 = board::XIAO_ESP32S3;

const OTA_0: u32 = 0x10000;
const OTA_1: u32 = 0x220000;
const SLOT: u32 = 0x200000;

/// The result of the early boot check.
enum Boot {
    Normal,
    /// First run of a new firmware: on trial until `OtaConfirm`.
    Trial,
    /// The last update was rolled back to this firmware.
    RolledBack,
}

/// Finds the staging area (the partition that is not running) and does the
/// rollback check (see the module text). `None` with the old partition
/// table (`factory`): then the node can only be updated over USB with espflash.
pub fn config(flash: &mut FlashStorage<'static>, meta: u32) -> Option<OtaConfig<FlashStorage<'static>>> {
    let mut buf = [0u8; PARTITION_TABLE_MAX_LEN];
    let booted = {
        let pt = partitions::read_partition_table(flash, &mut buf).ok()?;
        pt.booted_partition().ok()??.offset()
    };
    let staging = match booted {
        OTA_0 => OTA_1,
        OTA_1 => OTA_0,
        _ => return None,
    };
    let boot = boot_check(flash, booted);
    let rolled_back = matches!(boot, Boot::RolledBack);
    if rolled_back {
        // The rejected image must not be applied again from an old, verified staging area.
        let _ = NorFlash::erase(flash, meta, meta + 4096);
    }
    Some(OtaConfig {
        board: BOARD,
        staging,
        capacity: SLOT,
        meta,
        install,
        trial: matches!(boot, Boot::Trial),
        rolled_back,
        finish: Some(finish),
        buffers,
    })
}

/// The heap that must stay free after the fast update has taken its buffers.
const HEAP_KEEP: usize = 8 * 1024;

/// From the heap, and kept: static buffers would come out of the stack.
fn buffers() -> Option<[&'static mut [u8]; 2]> {
    if esp_alloc::HEAP.free() < 2 * BUFFER + HEAP_KEEP {
        return None;
    }
    let mut a = Vec::new();
    let mut b = Vec::new();
    a.try_reserve_exact(BUFFER).ok()?;
    b.try_reserve_exact(BUFFER).ok()?;
    a.resize(BUFFER, 0u8);
    b.resize(BUFFER, 0u8);
    Some([a.leak(), b.leak()])
}

/// Rule: any restart before `OtaConfirm` is a rollback. The new image's state
/// is `New` at its first start (set by `install`); it becomes `PendingVerify`
/// then. Seeing `PendingVerify` again means it restarted without being
/// confirmed: mark it `Invalid` and restart (the bootloader then starts the
/// other slot). An `Invalid`/`Aborted` selected slot that is not the running
/// one means the update was rolled back.
fn boot_check(flash: &mut FlashStorage<'static>, booted: u32) -> Boot {
    let mut buf = [0u8; PARTITION_TABLE_MAX_LEN];
    let Ok(mut ota) = OtaUpdater::new(flash, &mut buf) else { return Boot::Normal };
    let (Ok(state), Ok(sel)) = (ota.current_ota_state(), ota.selected_partition()) else {
        return Boot::Normal;
    };
    let selected = match sel {
        AppPartitionSubType::Ota0 => OTA_0,
        AppPartitionSubType::Ota1 => OTA_1,
        _ => return Boot::Normal,
    };
    match state {
        OtaImageState::New if selected == booted => {
            let _ = ota.set_current_ota_state(OtaImageState::PendingVerify);
            Boot::Trial
        }
        OtaImageState::PendingVerify if selected == booted => {
            let _ = ota.set_current_ota_state(OtaImageState::Invalid);
            esp_hal::system::software_reset()
        }
        OtaImageState::Invalid | OtaImageState::Aborted if selected != booted => Boot::RolledBack,
        _ => Boot::Normal,
    }
}

/// Ends the trial: `keep` marks the running app good; otherwise it is marked
/// bad and the node restarts into the previous firmware.
/// Returns false if the state could not be written.
fn finish(flash: &mut FlashStorage<'static>, keep: bool) -> bool {
    let mut buf = [0u8; PARTITION_TABLE_MAX_LEN];
    let Ok(mut ota) = OtaUpdater::new(flash, &mut buf) else { return false };
    if keep {
        ota.set_current_ota_state(OtaImageState::Valid).is_ok()
    } else {
        let _ = ota.set_current_ota_state(OtaImageState::Invalid);
        esp_hal::system::software_reset()
    }
}

fn install(flash: &mut FlashStorage<'static>, m: &Manifest, cfg: &OtaConfig<FlashStorage<'static>>) -> &'static str {
    let mut magic = [0u8; 4];
    if flash.read(cfg.staging, &mut magic).is_err() || magic[0] != 0xE9 || m.size > cfg.capacity {
        return "The image is not an ESP-IDF app image";
    }
    let mut buf = [0u8; PARTITION_TABLE_MAX_LEN];
    let Ok(mut ota) = OtaUpdater::new(flash, &mut buf) else {
        return "The partition table does not have two OTA partitions";
    };
    if ota.activate_next_partition().is_err() {
        return "Could not write otadata";
    }
    let _ = ota.set_current_ota_state(OtaImageState::New);
    esp_hal::system::software_reset()
}
