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
//! The app ends at 0x88000 at the latest (see build.rs); after that the staging area and
//! meta page for firmware updates (see ota.rs). The bootloader starts at 0xF4000.

use embassy_nrf::nvmc::Nvmc;
use maarse_fw_common::storage::FlashSettings;

pub const MAIL_START: u32 = 0xEA000;
pub const CFG_ADDR: u32 = 0xEC000;
pub const KNOWN_ADDR: u32 = 0xED000;
/// Sensor recipe and owners (4 KB, free in the Adafruit bootloader's layout).
pub const SENSOR_ADDR: u32 = 0xEE000;
/// Spare sector of the settings page (4 KB): in the part the bootloader leaves to the application, which a
/// firmware update does not erase.
pub const SPARE_ADDR: u32 = 0xEF000;
const _: () = assert!(SPARE_ADDR >= SENSOR_ADDR + 0x1000 && SPARE_ADDR + 0x1000 <= 0xF4000);

pub type Flash = FlashSettings<Nvmc<'static>>;
