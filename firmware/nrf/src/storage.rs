//! Flash placement on the nRF52840. The format itself is in
//! `maarse_fw_common::storage`.
//!
//! * 0xEA000–0xEBFFF: mailbox (8 KB)
//! * 0xEC000: identity, radio and administrators (4 KB)
//! * 0xED000: known contacts (4 KB; the Adafruit bootloader leaves
//!   0xED000-0xF3FFF to the application)
//! * 0xEE000: sensor recipe and owners (4 KB)
//! * 0xEF000: spare sector of the settings page (4 KB)
//!
//! The firmware slots end below the mailbox and the OTA meta page is at 0xF0000
//! (see ota.rs). The bootloader starts at 0xF4000.
//!
//! "Erase everything" in the USB flashers erases all of 0xEA000–0xF3FFF (done by
//! the boot guard, `maarse_nrfboot::wipe_if_asked`): whatever is added there is
//! part of it, and nothing of a node's may be kept anywhere else.

use embassy_nrf::nvmc::Nvmc;
use maarse_fw_common::storage::FlashSettings;

pub const MAIL_START: u32 = maarse_nrfboot::map::MAIL;
pub const CFG_ADDR: u32 = maarse_nrfboot::map::SETTINGS;
pub const KNOWN_ADDR: u32 = 0xED000;
/// Sensor recipe and owners (4 KB, free in the Adafruit bootloader's layout).
pub const SENSOR_ADDR: u32 = 0xEE000;
/// Spare sector of the settings page (4 KB): in the part the bootloader leaves to the application, which a
/// firmware update does not erase.
pub const SPARE_ADDR: u32 = 0xEF000;
/// The buzzer tones (WisMesh Tag; 4 KB, in the part the bootloader leaves to the application).
pub const TONES_ADDR: u32 = 0xF2000;
const _: () = assert!(TONES_ADDR >= maarse_nrfboot::map::BOOT_LOG + 0x1000 && TONES_ADDR + 0x1000 <= maarse_nrfboot::map::BOOTLOADER);
const _: () = assert!(SPARE_ADDR >= SENSOR_ADDR + 0x1000 && SPARE_ADDR + 0x1000 <= maarse_nrfboot::map::OTA_META);

pub type Flash = FlashSettings<Nvmc<'static>>;
