//! Flash storage shared by all boards (anything that implements `NorFlash`).
//!
//! The areas:
//!
//! * The settings page (one erase sector, 4 KB):
//!   ```text
//!   0x000: "MRS1" + secret key (64; replaced by `SetIdentity`)
//!   0x080: "RCF1" + radio settings (16)
//!   0x100: "ADM1" + count (1) + administrators (4 × 16)
//!   0x180: "ROL1" + role (1: 0 = client, 1 = repeater, 2 = relay, 3 = anchor, 4 = auto)
//!   0x190: "UPD1" + who started the update being installed (16) + route length (1,
//!          0xFF = none) + route (12 x 2), so that the node can report after the restart
//!   0x200: "REG1" + strict (1) + length (1) + region names (≤ 120, comma separated)
//!   0x300: "SHR1" + sharing settings (10, see `companion::Sharing`)
//!   0x320: "NAM1" + length (1) + display name (≤ 24)
//!   0x340: "WIF1" + flags (1: bit 0 enabled, bit 1 modem) + SSID (1 + 32) + password (1 + 64) + peer (1 + 64)
//!   0x420: "MKY1" + Wi-Fi modem key (32, see `maarse_core::modemauth`)
//!   0x500: "CTL1" + count (1) + per-administrator remote counter ceilings (up to 4)
//!   0x560: "BPN1" + own Bluetooth code (u32 LE), only when one has been chosen
//!   0x568: "BBD1" + paired phones (180, see `maarse_core::blepair`)
//!   0x620: "MBX1" + weekly mail keys (241, see `node/mailkey.rs`)
//!   ```
//!   Without "SHR1" neither position nor telemetry is shared (the default).
//!   Only written when the identity, the mail keys, the remote command counters or a
//!   setting change.
//!   Older flash without "ROL1" (erased = 0xFF) gives repeater; without "REG1"
//!   no regions (forward everything).
//!
//! * The spare sector (4 KB): makes a power cut during a write of the settings page
//!   harmless. It holds the same 0x000.. image, and right behind it a checksum
//!   (FNV-1a) and a state word. A write goes: erase the spare, write image, checksum
//!   and "PND1" (from now on the settings page may be lost) and check them, erase and
//!   write the settings page, check it, clear the state word. After a cut the settings
//!   page is restored from the spare if the checksum is right and either the state
//!   word still says "PND1" or the page has lost its identity. So the board has the
//!   old or the new settings, never a mix. At rest both sectors hold the same
//!   settings. The settings page keeps its old format: older firmware reads it
//!   (and ignores the spare), and flash written by older firmware is taken as it is.
//!   A page with settings but no identity, or one that cannot be read, is damaged:
//!   it is never overwritten with a new identity (only `SetIdentity` replaces it).
//!
//! * Sensor recipe and owners (one sector, 4 KB, optional:
//!   [`FlashSettings::with_sensor`]): `"SEN1"` + length + recipe at 0x000,
//!   `"OWN1"` + length + owners at 0x200, `"STA1"` + length + the state a
//!   deep sleep must keep at 0x560 (see `node/sensor.rs`).
//!   From 0x780: packets opened, for the replay guard (`node/guard.rs`): slots
//!   of 16 bytes (packet ID, proof), appended without erasing. When full, the
//!   sector is rewritten with the newest [`REPLAY_KEEP`].
//!
//! * Buzzer tones (one sector, 4 KB, boards with a buzzer:
//!   [`FlashSettings::keep_tones`]): the block of `maarse_core::tones`.
//!
//! * Known contacts (one sector, 4 KB, optional: [`FlashSettings::with_known`]):
//!   `"KNW1"` at 0x000, then 63 slots of 64 bytes from 0x040, each a public
//!   identity (signing key | DH key) or erased (0xFF). A new contact goes into
//!   the first erased slot without erasing the sector; only when it is full is
//!   the sector erased and rewritten with the contacts known now. So a reboot
//!   does not forget who the node can decrypt messages from.
//!
//! * The mailbox (two sectors, 8 KB): entries are written one after another — a
//!   header word `[0xA5, status, length lo, length hi]`, recipient (16) and the
//!   encrypted message, padded to whole words. A delivered entry is marked by
//!   writing status = 0 (the same word is written at most twice, which NOR flash
//!   allows). If the area is full, the active entries are compacted via RAM.
//!
//! All reads and writes are aligned to 4 bytes.

use embedded_storage::nor_flash::NorFlash;
use rand_core::{CryptoRng, RngCore};
use maarse_core::Address;
use maarse_core::packet::Path;
use maarse_core::blepair::{BONDS_LEN, Bonds, is_own_pin};
use maarse_core::router::Role;
use maarse_core::companion::RadioConfig;
use maarse_crypto::Identity;
use crate::node::MAIL_KEYS_LEN;

const PAGE: u32 = 4096;
const ID_MAGIC: &[u8; 4] = b"MRS1";
const RADIO_MAGIC: &[u8; 4] = b"RCF1";
const RADIO_OFF: usize = 0x80;
const ADMIN_MAGIC: &[u8; 4] = b"ADM1";
const ADMIN_OFF: usize = 0x100;
const ROLE_MAGIC: &[u8; 4] = b"ROL1";
const ROLE_OFF: usize = 0x180;
const UPDATE_MAGIC: &[u8; 4] = b"UPD1";
const UPDATE_OFF: usize = 0x190;
const UPDATE_LEN: usize = 4 + 16 + 1 + 2 * maarse_core::MAX_PATH;
const REGION_MAGIC: &[u8; 4] = b"REG1";
const REGION_OFF: usize = 0x200;
const REGION_MAX: usize = 120;
const SHARING_MAGIC: &[u8; 4] = b"SHR1";
const SHARING_OFF: usize = 0x300;
const NAME_MAGIC: &[u8; 4] = b"NAM1";
const NAME_OFF: usize = 0x320;
#[cfg(feature = "wifi")]
const WIFI_MAGIC: &[u8; 4] = b"WIF1";
const WIFI_OFF: usize = 0x340;
const WIFI_LEN: usize = 4 + 1 + 33 + 65 + 65;
const _: () = assert!(NAME_OFF + 5 + maarse_core::appdata::MAX_NAME <= WIFI_OFF);
#[cfg(feature = "wifi")]
const MODEM_KEY_MAGIC: &[u8; 4] = b"MKY1";
const MODEM_KEY_OFF: usize = 0x420;
const MODEM_KEY_LEN: usize = 4 + 32;
const SITE_MAGIC: &[u8; 4] = b"SIT1";
const SITE_OFF: usize = 0x450;
/// Magic, length, site bytes.
const SITE_LEN: usize = 4 + 1 + maarse_core::appdata::SITE_FIXED + maarse_core::appdata::MAX_OWNER;
const _: () = assert!(MODEM_KEY_OFF + MODEM_KEY_LEN <= SITE_OFF);
const _: () = assert!(WIFI_OFF + WIFI_LEN <= MODEM_KEY_OFF);
/// Used part of the page, rounded up to whole words.
const CONTROL_OFF: usize = 0x500;
const CONTROL_MAGIC: &[u8; 4] = b"CTL1";
const CONTROL_LEN: usize = 5 + 4 * 20;
const BLE_PIN_MAGIC: &[u8; 4] = b"BPN1";
const BLE_PIN_OFF: usize = 0x560;
const BLE_BONDS_MAGIC: &[u8; 4] = b"BBD1";
const BLE_BONDS_OFF: usize = 0x568;
/// The Bluetooth name: magic, length, name. In the free space between the site and the control counters.
const BLE_NAME_MAGIC: &[u8; 4] = b"BNM1";
const BLE_NAME_OFF: usize = 0x4C0;
const _: () = assert!(SITE_OFF + SITE_LEN <= BLE_NAME_OFF && BLE_NAME_OFF + 5 + maarse_core::blepair::MAX_NAME <= CONTROL_OFF);
const MAIL_KEYS_MAGIC: &[u8; 4] = b"MBX1";
const MAIL_KEYS_OFF: usize = 0x620;
const USED: usize = (MAIL_KEYS_OFF + 4 + MAIL_KEYS_LEN).div_ceil(4) * 4;
const _: () = assert!(BLE_BONDS_OFF + 4 + BONDS_LEN <= MAIL_KEYS_OFF);
const _: () = assert!(SITE_OFF + SITE_LEN <= CONTROL_OFF && USED <= PAGE as usize);
const _: () = assert!(CONTROL_OFF + CONTROL_LEN <= BLE_PIN_OFF && BLE_PIN_OFF + 8 <= BLE_BONDS_OFF);
const _: () = assert!(ROLE_OFF + 5 <= UPDATE_OFF && UPDATE_OFF + UPDATE_LEN.div_ceil(4) * 4 <= REGION_OFF);
const _: () = assert!(SHARING_OFF + 4 + maarse_core::companion::Sharing::LEN <= NAME_OFF);

/// In the spare sector, behind the image: its checksum and the state word.
const STATE_OFF: usize = USED + 4;
const SEALED: usize = STATE_OFF + 4;
const _: () = assert!(SEALED <= PAGE as usize && PAGE as usize + SEALED <= MAIL_AREA);
/// State word while the spare sector may be newer than the settings page.
const PENDING: [u8; 4] = *b"PND1";
/// Sections that show a page without an identity to be a damaged page of ours.
const OURS: [(usize, &[u8; 4]); 4] = [
    (RADIO_OFF, RADIO_MAGIC),
    (ADMIN_OFF, ADMIN_MAGIC),
    (CONTROL_OFF, CONTROL_MAGIC),
    (MAIL_KEYS_OFF, MAIL_KEYS_MAGIC),
];

/// FNV-1a, enough to tell a whole image from a half written or half erased one.
fn checksum(data: &[u8]) -> [u8; 4] {
    data.iter().fold(0x811C_9DC5u32, |h, &b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193)).to_le_bytes()
}

/// Erases the sector at `at`, writes `data` and reads it back into `back` (at least as long). True when it holds.
#[inline(never)]
fn put_sector<F: NorFlash>(flash: &mut F, at: u32, data: &[u8], back: &mut [u8]) -> bool {
    let back = &mut back[..data.len()];
    flash.erase(at, at + PAGE).is_ok() && flash.write(at, data).is_ok() && flash.read(at, back).is_ok() && back == data
}

/// The sensor sector: "SEN1" + length (u16) + recipe (at most 256) at 0x000,
/// "OWN1" + length (u16) + owners (at most 816) at 0x200.
const SENSOR_AREA: usize = 0x780;
#[cfg(feature = "sensor")]
const SEN_MAGIC: &[u8; 4] = b"SEN1";
#[cfg(feature = "sensor")]
const SEN_MAX: usize = 256;
/// Where the sensor's reports go, between the setup and the owners.
#[cfg(feature = "sensor")]
const SRV_OFF: usize = 0x180;
#[cfg(feature = "sensor")]
const SRV_MAGIC: &[u8; 4] = b"SRV1";
#[cfg(feature = "sensor")]
const SRV_MAX: usize = 72;
#[cfg(feature = "sensor")]
const _: () = assert!(6 + SEN_MAX <= SRV_OFF && SRV_OFF + 6 + SRV_MAX <= OWN_OFF);
#[cfg(feature = "sensor")]
const OWN_OFF: usize = 0x200;
#[cfg(feature = "sensor")]
const OWN_MAGIC: &[u8; 4] = b"OWN1";
#[cfg(feature = "sensor")]
const OWN_MAX: usize = 816;
#[cfg(feature = "sensor")]
const STA_OFF: usize = 0x560;
#[cfg(feature = "sensor")]
const STA_MAGIC: &[u8; 4] = b"STA1";
#[cfg(feature = "sensor")]
const STA_MAX: usize = 512;
#[cfg(feature = "sensor")]
const _: () = assert!(OWN_OFF + 6 + OWN_MAX <= STA_OFF && 6 + SEN_MAX <= OWN_OFF && STA_OFF + 6 + STA_MAX <= SENSOR_AREA);

const REPLAY_SLOT: usize = 16;
const REPLAY_SLOTS: usize = (PAGE as usize - SENSOR_AREA) / REPLAY_SLOT;
/// Newest packets kept when the replay slots are full.
const REPLAY_KEEP: usize = 24;

const KNOWN_MAGIC: &[u8; 4] = b"KNW1";
const KNOWN_FIRST: u32 = 0x40;
const KNOWN_SLOT: u32 = 64;
/// Contacts kept in flash.
pub const KNOWN_SLOTS: u32 = (PAGE - KNOWN_FIRST) / KNOWN_SLOT;

const MAIL_MAGIC: u8 = 0xA5;
/// Largest message in the mailbox.
pub const MAIL_MAX: usize = 256;
/// The compaction buffer must be at least as large as the mailbox area.
pub const MAIL_AREA: usize = 8192;

fn rec_len(msg: usize) -> u32 {
    (4 + 16 + msg).div_ceil(4) as u32 * 4
}

/// Settings and mailbox in flash.
///
/// * `cfg`: the address of the settings page (4 KB, aligned).
/// * `spare`: the address of its spare sector (4 KB, aligned).
/// * `mail`: the start of the mailbox area (8 KB, aligned).
pub struct FlashSettings<F: NorFlash + 'static> {
    pub flash: F,
    cfg: u32,
    spare: u32,
    mail: u32,
    buf: &'static mut [u8; MAIL_AREA],
    ota: Option<OtaConfig<F>>,
    /// The known contacts sector (4 KB, aligned), if the board has one.
    known: Option<u32>,
    /// The sensor sector (4 KB, aligned), if the board has one.
    sensor: Option<u32>,
    /// The buzzer tones sector (4 KB, aligned), if the board has a buzzer.
    #[cfg(feature = "tones")]
    tones: Option<u32>,
}

/// Firmware update: where the staging area and the meta page are (absolute
/// flash addresses, 4 KB aligned) and how the board installs.
pub struct OtaConfig<F> {
    pub board: u16,
    pub staging: u32,
    pub capacity: u32,
    pub meta: u32,
    /// Installs the verified image and restarts; only returns
    /// on error.
    pub install: fn(&mut F, &maarse_crypto::ota::Manifest, &OtaConfig<F>) -> &'static str,
    /// This run is a trial of a new firmware (see [`crate::ota::OtaPort::on_trial`]).
    pub trial: bool,
    /// The last update was rolled back to this firmware.
    pub rolled_back: bool,
    /// Ends the trial: `true` keeps the new firmware, `false` rolls back
    /// (restarts, does not return). `None` on boards without rollback (all
    /// shipped boards have it).
    pub finish: Option<fn(&mut F, bool) -> bool>,
    /// Memory for a fast update, called at most until it succeeds once.
    pub buffers: fn() -> Option<[crate::fastradio::Buf; 2]>,
}

impl<F: NorFlash> FlashSettings<F> {
    pub fn new(flash: F, cfg: u32, spare: u32, mail: u32, buf: &'static mut [u8; MAIL_AREA]) -> Self {
        Self {
            flash,
            cfg,
            spare,
            mail,
            buf,
            ota: None,
            known: None,
            sensor: None,
            #[cfg(feature = "tones")]
            tones: None,
        }
    }

    /// Keeps the buzzer tones in the 4 KB sector at `addr` (the block of
    /// `maarse_core::tones`; a power cut while writing gives the built-in tones).
    #[cfg(feature = "tones")]
    pub fn keep_tones(&mut self, addr: u32) {
        self.tones = Some(addr);
    }

    /// Keeps the sensor recipe and the owners in the 4 KB sector at `addr`
    /// (see the module docs).
    pub fn with_sensor(mut self, addr: u32) -> Self {
        self.sensor = Some(addr);
        self
    }

    #[cfg(feature = "sensor")]
    /// Reads the used part of the sensor sector into `self.buf`.
    fn sensor_read(&mut self) -> Option<u32> {
        let a = self.sensor?;
        self.flash.read(a, &mut self.buf[..SENSOR_AREA]).ok()?;
        Some(a)
    }

    #[cfg(feature = "sensor")]
    /// The bytes stored at `off` behind `magic` and a length, if any.
    fn sensor_get<const N: usize>(&mut self, off: usize, magic: &[u8; 4]) -> heapless::Vec<u8, N> {
        let mut v = heapless::Vec::new();
        if self.sensor_read().is_none() {
            return v;
        }
        let b = &self.buf[off..];
        if &b[..4] == magic {
            let n = u16::from_le_bytes([b[4], b[5]]) as usize;
            if n <= N && 6 + n <= SENSOR_AREA - off {
                let _ = v.extend_from_slice(&b[6..6 + n]);
            }
        }
        v
    }

    #[cfg(feature = "sensor")]
    /// Stores `data` at `off` behind `magic` and a length; rewrites the sector.
    fn sensor_put(&mut self, off: usize, magic: &[u8; 4], max: usize, data: &[u8]) -> bool {
        if data.len() > max {
            return false;
        }
        let Some(a) = self.sensor else { return false };
        if self.flash.read(a, &mut self.buf[..PAGE as usize]).is_err() {
            return false;
        }
        let b = &mut self.buf[..SENSOR_AREA];
        b[off..off + 4].copy_from_slice(magic);
        b[off + 4..off + 6].copy_from_slice(&(data.len() as u16).to_le_bytes());
        b[off + 6..off + 6 + data.len()].copy_from_slice(data);
        self.sector_rewrite(a)
    }

    /// Erases the sector at `a` and writes the first page of `self.buf` to it,
    /// without the erased end (those words stay free for appending).
    fn sector_rewrite(&mut self, a: u32) -> bool {
        let used = self.buf[..PAGE as usize].iter().rposition(|&b| b != 0xFF).map_or(0, |i| i + 1).div_ceil(4) * 4;
        if self.flash.erase(a, a + PAGE).is_err() {
            return false;
        }
        used == 0 || self.flash.write(a, &self.buf[..used]).is_ok()
    }

    /// Keeps known contacts in the 4 KB sector at `addr` (see the module docs).
    pub fn with_known(mut self, addr: u32) -> Self {
        self.known = Some(addr);
        self
    }

    fn known_start(&mut self) -> Option<u32> {
        let a = self.known?;
        let mut m = [0u8; 4];
        if self.flash.read(a, &mut m).is_err() {
            return None;
        }
        if &m != KNOWN_MAGIC {
            let _ = self.flash.erase(a, a + PAGE);
            self.flash.write(a, KNOWN_MAGIC).ok()?;
        }
        Some(a)
    }

    /// Enables firmware updates (see [`OtaConfig`]).
    pub fn with_ota(mut self, ota: OtaConfig<F>) -> Self {
        self.ota = Some(ota);
        self
    }

    fn mail_end(&self) -> u32 {
        self.mail + MAIL_AREA as u32
    }

    /// Brings the settings page up to date from the spare sector after an interrupted write (see the module
    /// docs). False: the spare sector holds the newest settings and they could not be copied.
    fn settle(&mut self) -> bool {
        let (cfg, spare) = (self.cfg, self.spare);
        let (mut magic, mut state) = ([0u8; 4], [0u8; 4]);
        let _ = self.flash.read(cfg, &mut magic);
        let _ = self.flash.read(spare + STATE_OFF as u32, &mut state);
        if state != PENDING && magic == *ID_MAGIC {
            return true;
        }
        let Self { flash, buf, .. } = self;
        let (copy, back) = buf.split_at_mut(PAGE as usize);
        if flash.read(spare, &mut copy[..STATE_OFF]).is_err() {
            return false;
        }
        let image = &copy[..USED];
        if image[..4] != *ID_MAGIC || copy[USED..STATE_OFF] != checksum(image) {
            return true; // nothing to restore from
        }
        // The magic goes last: a cut during the restore must not leave a half written page that looks whole.
        let back = &mut back[..USED];
        let done = flash.erase(cfg, cfg + PAGE).is_ok()
            && flash.write(cfg + 4, &image[4..]).is_ok()
            && flash.write(cfg, &image[..4]).is_ok()
            && flash.read(cfg, back).is_ok()
            && back == image;
        if done && state == PENDING {
            let _ = flash.write(spare + STATE_OFF as u32, &[0; 4]);
        }
        done
    }

    /// Where the newest settings are: the settings page, unless it could not be restored.
    fn page_addr(&mut self) -> u32 {
        if self.settle() { self.cfg } else { self.spare }
    }

    /// The settings; erased if they cannot be read.
    // Inlined on the ESP32: as a call of its own the page lies on the stack twice during start-up, the deepest
    // point of the stack there. Not on the nRF52840, where flash is what runs short.
    #[cfg_attr(target_arch = "xtensa", inline(always))]
    fn read_page(&mut self) -> [u8; USED] {
        let mut buf = [0xFFu8; USED];
        let at = self.page_addr();
        if self.flash.read(at, &mut buf).is_err() {
            buf.fill(0xFF);
        }
        buf
    }

    /// Replaces the settings: first in the spare sector, then in the settings page. True when both succeeded.
    fn write_page(&mut self, buf: &[u8; USED]) -> bool {
        // A page without an identity is never written: it would replace a damaged or unreadable page.
        if buf[..4] != *ID_MAGIC || !self.settle() {
            return false;
        }
        let spare = self.spare;
        let Self { flash, buf: scratch, .. } = self;
        let (copy, back) = scratch.split_at_mut(PAGE as usize);
        copy[..USED].copy_from_slice(buf);
        copy[USED..STATE_OFF].copy_from_slice(&checksum(buf));
        copy[STATE_OFF..SEALED].copy_from_slice(&PENDING);
        put_sector(flash, spare, &copy[..SEALED], back) && self.settle()
    }

    pub fn load_or_create_identity(&mut self, rng: &mut (impl RngCore + CryptoRng)) -> Identity {
        let mut buf = [0xFFu8; USED];
        let at = self.page_addr();
        let readable = self.flash.read(at, &mut buf).is_ok();
        if readable && &buf[..4] == ID_MAGIC {
            let mut key = [0u8; 64];
            key.copy_from_slice(&buf[4..68]);
            return Identity::from_secret_bytes(&key);
        }
        let id = Identity::generate(rng);
        // A damaged or unreadable page of ours is left as it is: this identity lasts until the next restart.
        if !readable || OURS.iter().any(|&(o, magic)| &buf[o..o + 4] == magic) {
            return id;
        }
        // Without an identity nothing in the page is ours. What another firmware left there is not kept: in the
        // place of the remote command counters it would block every remote change.
        buf.fill(0xFF);
        buf[..4].copy_from_slice(ID_MAGIC);
        buf[4..68].copy_from_slice(&id.to_secret_bytes());
        self.write_page(&buf);
        id
    }

    /// Stored radio settings, otherwise `default`.
    pub fn load_radio(&mut self, default: RadioConfig) -> RadioConfig {
        let buf = self.read_page();
        if &buf[RADIO_OFF..RADIO_OFF + 4] == RADIO_MAGIC
            && let Some(c) = RadioConfig::from_bytes(&buf[RADIO_OFF + 4..])
            && c.validate().is_ok()
        {
            return c;
        }
        default
    }

    fn scan(&mut self, f: impl FnMut(&mut F, u32, bool, Address, usize)) -> u32 {
        let end = self.mail_end();
        scan(&mut self.flash, self.mail, end, f)
    }

    /// Moves the active entries together at the start of the area.
    fn compact(&mut self) {
        let (start, end) = (self.mail, self.mail_end());
        let Self { flash, buf, .. } = self;
        buf.fill(0xFF);
        let mut used = 0usize;
        scan(flash, start, end, |fl, a, active, _, len| {
            let n = rec_len(len) as usize;
            if active && used + n <= buf.len() {
                let _ = fl.read(a, &mut buf[used..used + n]);
                used += n;
            }
        });
        let _ = flash.erase(start, end);
        if used > 0 {
            let _ = flash.write(start, &buf[..used]);
        }
    }
}

/// Walks through the entries: (flash, address, active, recipient, message length).
/// Returns the address right after the last entry.
fn scan<F: NorFlash>(
    flash: &mut F,
    start: u32,
    end: u32,
    mut f: impl FnMut(&mut F, u32, bool, Address, usize),
) -> u32 {
    let mut a = start;
    while a + 20 <= end {
        let mut h = [0u8; 20];
        if flash.read(a, &mut h).is_err() || h[0] != MAIL_MAGIC {
            break;
        }
        let len = u16::from_le_bytes([h[2], h[3]]) as usize;
        if len > MAIL_MAX || a + rec_len(len) > end {
            break; // corrupt entry: the rest is ignored (compacted away later)
        }
        let r = Address::from_slice(&h[4..20]).unwrap_or_default();
        f(flash, a, h[1] == 0xFF, r, len);
        a += rec_len(len);
    }
    a
}

impl<F: NorFlash> maarse_crypto::ota::Staging for FlashSettings<F> {
    fn erase_block(&mut self, offset: u32) -> Result<(), ()> {
        let o = self.ota.as_ref().ok_or(())?;
        if offset + PAGE > o.capacity {
            return Err(());
        }
        let a = o.staging + offset;
        self.flash.erase(a, a + PAGE).map_err(|_| ())
    }
    /// ESP32 only (feature `block-erase`): its flash erases 64 KB in a
    /// fraction of the time of sixteen sectors. The nRF52 has pages only.
    #[cfg(feature = "block-erase")]
    fn erase_blocks(&mut self, offset: u32, blocks: u32) -> Result<u32, ()> {
        const LARGE: u32 = 0x10000;
        let o = self.ota.as_ref().ok_or(())?;
        let a = o.staging + offset;
        if a % LARGE != 0 || blocks < LARGE / PAGE || offset + LARGE > o.capacity {
            return self.erase_block(offset).map(|_| 1);
        }
        self.flash.erase(a, a + LARGE).map_err(|_| ())?;
        Ok(LARGE / PAGE)
    }
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), ()> {
        let o = self.ota.as_ref().ok_or(())?;
        if offset + data.len() as u32 > o.capacity {
            return Err(());
        }
        let a = o.staging + offset;
        self.flash.write(a, data).map_err(|_| ())
    }
    fn read(&mut self, offset: u32, buf: &mut [u8]) -> Result<(), ()> {
        let o = self.ota.as_ref().ok_or(())?;
        if offset + buf.len() as u32 > o.capacity {
            return Err(());
        }
        let a = o.staging + offset;
        self.flash.read(a, buf).map_err(|_| ())
    }
    fn erase_meta(&mut self) -> Result<(), ()> {
        let a = self.ota.as_ref().ok_or(())?.meta;
        self.flash.erase(a, a + PAGE).map_err(|_| ())
    }
    fn write_meta(&mut self, offset: u32, data: &[u8]) -> Result<(), ()> {
        let a = self.ota.as_ref().ok_or(())?.meta;
        if offset + data.len() as u32 > PAGE {
            return Err(());
        }
        self.flash.write(a + offset, data).map_err(|_| ())
    }
    fn read_meta(&mut self, offset: u32, buf: &mut [u8]) -> Result<(), ()> {
        let a = self.ota.as_ref().ok_or(())?.meta;
        if offset + buf.len() as u32 > PAGE {
            return Err(());
        }
        self.flash.read(a + offset, buf).map_err(|_| ())
    }
}

impl<F: NorFlash> crate::ota::OtaPort for FlashSettings<F> {
    fn board(&self) -> u16 {
        self.ota.as_ref().map_or(0, |o| o.board)
    }
    fn capacity(&self) -> u32 {
        self.ota.as_ref().map_or(0, |o| o.capacity)
    }
    fn install(&mut self, m: &maarse_crypto::ota::Manifest) -> &'static str {
        let Some(o) = self.ota.take() else {
            return "Updates are not enabled";
        };
        let err = (o.install)(&mut self.flash, m, &o);
        self.ota = Some(o);
        err
    }
    fn has_rollback(&self) -> bool {
        self.ota.as_ref().is_some_and(|o| o.finish.is_some())
    }
    fn on_trial(&self) -> bool {
        self.ota.as_ref().is_some_and(|o| o.trial)
    }
    fn rolled_back(&self) -> bool {
        self.ota.as_ref().is_some_and(|o| o.rolled_back)
    }
    fn fast_buffers(&mut self) -> Option<[crate::fastradio::Buf; 2]> {
        (self.ota.as_ref()?.buffers)()
    }
    fn confirm(&mut self, keep: bool) -> bool {
        if let Some(o) = self.ota.as_mut()
            && let Some(f) = o.finish
        {
            let ok = f(&mut self.flash, keep);
            if keep && ok {
                o.trial = false;
            }
            return ok;
        }
        false
    }
}

impl<F: NorFlash> crate::node::Settings for FlashSettings<F> {
    fn ota(&mut self) -> Option<&mut dyn crate::ota::OtaPort> {
        if self.ota.is_some() { Some(self) } else { None }
    }

    fn save_identity(&mut self, secret: &[u8; 64]) -> bool {
        let mut buf = self.read_page();
        buf[..4].copy_from_slice(ID_MAGIC);
        buf[4..68].copy_from_slice(secret);
        self.write_page(&buf)
    }

    fn save_radio(&mut self, cfg: &RadioConfig) {
        let mut buf = self.read_page();
        buf[RADIO_OFF..RADIO_OFF + 4].copy_from_slice(RADIO_MAGIC);
        buf[RADIO_OFF + 4..RADIO_OFF + 4 + RadioConfig::LEN].copy_from_slice(&cfg.to_bytes());
        self.write_page(&buf);
    }

    fn save_role(&mut self, role: u8) {
        let mut buf = self.read_page();
        buf[ROLE_OFF..ROLE_OFF + 4].copy_from_slice(ROLE_MAGIC);
        buf[ROLE_OFF + 4] = role;
        self.write_page(&buf);
    }

    fn load_role(&mut self) -> u8 {
        let buf = self.read_page();
        if &buf[ROLE_OFF..ROLE_OFF + 4] == ROLE_MAGIC && buf[ROLE_OFF + 4] <= crate::node::ROLE_AUTO {
            return buf[ROLE_OFF + 4];
        }
        // A radio nobody has chosen a role for decides by itself.
        crate::node::ROLE_AUTO
    }

    fn save_regions(&mut self, strict: bool, names: &[u8]) {
        let mut buf = self.read_page();
        let n = names.len().min(REGION_MAX);
        buf[REGION_OFF..REGION_OFF + 4].copy_from_slice(REGION_MAGIC);
        buf[REGION_OFF + 4] = strict as u8;
        buf[REGION_OFF + 5] = n as u8;
        buf[REGION_OFF + 6..REGION_OFF + 6 + n].copy_from_slice(&names[..n]);
        self.write_page(&buf);
    }

    fn load_regions(&mut self) -> (bool, crate::node::RegionNames) {
        let buf = self.read_page();
        if &buf[REGION_OFF..REGION_OFF + 4] != REGION_MAGIC {
            return (false, crate::node::RegionNames::new());
        }
        let n = (buf[REGION_OFF + 5] as usize).min(REGION_MAX);
        let names = crate::node::RegionNames::from_slice(&buf[REGION_OFF + 6..REGION_OFF + 6 + n])
            .unwrap_or_default();
        (buf[REGION_OFF + 4] == 1, names)
    }

    fn save_sharing(&mut self, s: &maarse_core::companion::Sharing) {
        let mut buf = self.read_page();
        buf[SHARING_OFF..SHARING_OFF + 4].copy_from_slice(SHARING_MAGIC);
        buf[SHARING_OFF + 4..SHARING_OFF + 14].copy_from_slice(&s.to_bytes());
        self.write_page(&buf);
    }

    fn load_sharing(&mut self) -> maarse_core::companion::Sharing {
        let buf = self.read_page();
        if &buf[SHARING_OFF..SHARING_OFF + 4] == SHARING_MAGIC {
            maarse_core::companion::Sharing::from_bytes(&buf[SHARING_OFF + 4..]).unwrap_or_default()
        } else {
            Default::default()
        }
    }

    fn save_name(&mut self, name: &[u8]) {
        let mut buf = self.read_page();
        let n = name.len().min(maarse_core::appdata::MAX_NAME);
        buf[NAME_OFF..NAME_OFF + 4].copy_from_slice(NAME_MAGIC);
        buf[NAME_OFF + 4] = n as u8;
        buf[NAME_OFF + 5..NAME_OFF + 5 + n].copy_from_slice(&name[..n]);
        self.write_page(&buf);
    }

    #[cfg(feature = "wifi")]
    fn save_wifi(&mut self, w: &maarse_core::companion::WifiSettings) {
        let mut buf = self.read_page();
        let b = &mut buf[WIFI_OFF..WIFI_OFF + WIFI_LEN];
        b.fill(0);
        b[..4].copy_from_slice(WIFI_MAGIC);
        b[4] = w.enabled as u8 | (w.modem as u8) << 1;
        let mut put = |at: usize, s: &[u8]| {
            b[at] = s.len() as u8;
            b[at + 1..at + 1 + s.len()].copy_from_slice(s);
        };
        put(5, &w.ssid);
        put(5 + 33, &w.password);
        put(5 + 33 + 65, &w.peer);
        self.write_page(&buf);
    }
    #[cfg(feature = "wifi")]
    fn load_wifi(&mut self) -> maarse_core::companion::WifiSettings {
        let buf = self.read_page();
        let b = &buf[WIFI_OFF..WIFI_OFF + WIFI_LEN];
        if &b[..4] != WIFI_MAGIC {
            return Default::default();
        }
        fn get<const N: usize>(b: &[u8], at: usize) -> heapless::Vec<u8, N> {
            let n = (b[at] as usize).min(N);
            heapless::Vec::from_slice(&b[at + 1..at + 1 + n]).unwrap_or_default()
        }
        maarse_core::companion::WifiSettings {
            enabled: b[4] & 1 != 0,
            modem: b[4] & 2 != 0,
            ssid: get(b, 5),
            password: get(b, 5 + 33),
            peer: get(b, 5 + 33 + 65),
            modem_key: self.load_modem_key(),
        }
    }
    fn save_ble_pin(&mut self, pin: Option<u32>) {
        let mut buf = self.read_page();
        let b = &mut buf[BLE_PIN_OFF..BLE_PIN_OFF + 8];
        b.fill(0xFF);
        if let Some(p) = pin {
            b[..4].copy_from_slice(BLE_PIN_MAGIC);
            b[4..].copy_from_slice(&p.to_le_bytes());
        }
        self.write_page(&buf);
    }
    fn load_ble_pin(&mut self) -> Option<u32> {
        let buf = self.read_page();
        let b = &buf[BLE_PIN_OFF..BLE_PIN_OFF + 8];
        (&b[..4] == BLE_PIN_MAGIC).then(|| u32::from_le_bytes([b[4], b[5], b[6], b[7]])).filter(|p| is_own_pin(*p))
    }
    fn save_ble_name(&mut self, name: &[u8]) {
        let mut buf = self.read_page();
        let b = &mut buf[BLE_NAME_OFF..BLE_NAME_OFF + 5 + maarse_core::blepair::MAX_NAME];
        b.fill(0xFF);
        if !name.is_empty() {
            b[..4].copy_from_slice(BLE_NAME_MAGIC);
            b[4] = name.len() as u8;
            b[5..5 + name.len()].copy_from_slice(name);
        }
        self.write_page(&buf);
    }
    fn load_ble_name(&mut self) -> heapless::Vec<u8, { maarse_core::blepair::MAX_NAME }> {
        let buf = self.read_page();
        let b = &buf[BLE_NAME_OFF..BLE_NAME_OFF + 5 + maarse_core::blepair::MAX_NAME];
        if &b[..4] != BLE_NAME_MAGIC {
            return heapless::Vec::new();
        }
        let n = (b[4] as usize).min(maarse_core::blepair::MAX_NAME);
        maarse_core::blepair::clean_name(&b[5..5 + n]).unwrap_or_default()
    }
    fn save_ble_bonds(&mut self, bonds: &Bonds) {
        let mut buf = self.read_page();
        buf[BLE_BONDS_OFF..BLE_BONDS_OFF + 4].copy_from_slice(BLE_BONDS_MAGIC);
        buf[BLE_BONDS_OFF + 4..BLE_BONDS_OFF + 4 + BONDS_LEN].copy_from_slice(&bonds.to_bytes());
        self.write_page(&buf);
    }
    fn load_ble_bonds(&mut self) -> Bonds {
        let buf = self.read_page();
        if &buf[BLE_BONDS_OFF..BLE_BONDS_OFF + 4] != BLE_BONDS_MAGIC {
            return Bonds::new();
        }
        Bonds::from_bytes(&buf[BLE_BONDS_OFF + 4..BLE_BONDS_OFF + 4 + BONDS_LEN])
    }
    #[cfg(feature = "wifi")]
    fn save_modem_key(&mut self, key: Option<[u8; 32]>) {
        let mut buf = self.read_page();
        let b = &mut buf[MODEM_KEY_OFF..MODEM_KEY_OFF + MODEM_KEY_LEN];
        b.fill(0xFF);
        if let Some(k) = key {
            b[..4].copy_from_slice(MODEM_KEY_MAGIC);
            b[4..].copy_from_slice(&k);
        }
        self.write_page(&buf);
    }
    #[cfg(feature = "tones")]
    fn load_tones(&mut self, out: &mut [u8; maarse_core::tones::LEN]) {
        if let Some(at) = self.tones {
            let _ = self.flash.read(at, out);
        }
    }

    #[cfg(feature = "tones")]
    fn save_tones(&mut self, block: &[u8; maarse_core::tones::LEN]) -> bool {
        let Some(at) = self.tones else { return false };
        put_sector(&mut self.flash, at, block, &mut self.buf[..])
    }

    #[cfg(feature = "wifi")]
    fn load_modem_key(&mut self) -> Option<[u8; 32]> {
        let buf = self.read_page();
        let b = &buf[MODEM_KEY_OFF..MODEM_KEY_OFF + MODEM_KEY_LEN];
        (&b[..4] == MODEM_KEY_MAGIC).then(|| b[4..].try_into().unwrap())
    }
    fn save_site(&mut self, site: &maarse_core::appdata::Site) {
        let mut buf = self.read_page();
        let b = &mut buf[SITE_OFF..SITE_OFF + SITE_LEN];
        b.fill(0);
        b[..4].copy_from_slice(SITE_MAGIC);
        let w = site.to_bytes();
        b[4] = w.len() as u8;
        b[5..5 + w.len()].copy_from_slice(&w);
        self.write_page(&buf);
    }
    fn load_site(&mut self) -> maarse_core::appdata::Site {
        let buf = self.read_page();
        let b = &buf[SITE_OFF..SITE_OFF + SITE_LEN];
        if &b[..4] != SITE_MAGIC {
            return Default::default();
        }
        let n = (b[4] as usize).min(SITE_LEN - 5);
        maarse_core::appdata::Site::from_bytes(&b[5..5 + n]).unwrap_or_default()
    }
    fn load_name(&mut self) -> maarse_core::appdata::Name {
        let buf = self.read_page();
        if &buf[NAME_OFF..NAME_OFF + 4] != NAME_MAGIC {
            return Default::default();
        }
        let n = (buf[NAME_OFF + 4] as usize).min(maarse_core::appdata::MAX_NAME);
        maarse_core::appdata::clean_name(&buf[NAME_OFF + 5..NAME_OFF + 5 + n]).unwrap_or_default()
    }

    fn save_mail_keys(&mut self, keys: &[u8; MAIL_KEYS_LEN]) -> bool {
        let mut buf = self.read_page();
        buf[MAIL_KEYS_OFF..MAIL_KEYS_OFF + 4].copy_from_slice(MAIL_KEYS_MAGIC);
        buf[MAIL_KEYS_OFF + 4..MAIL_KEYS_OFF + 4 + MAIL_KEYS_LEN].copy_from_slice(keys);
        self.write_page(&buf)
    }

    fn load_mail_keys(&mut self) -> [u8; MAIL_KEYS_LEN] {
        let buf = self.read_page();
        let mut keys = [0u8; MAIL_KEYS_LEN];
        if &buf[MAIL_KEYS_OFF..MAIL_KEYS_OFF + 4] == MAIL_KEYS_MAGIC {
            keys.copy_from_slice(&buf[MAIL_KEYS_OFF + 4..MAIL_KEYS_OFF + 4 + MAIL_KEYS_LEN]);
        }
        keys
    }

    fn replay_add(&mut self, id: u64, proof: &[u8; 8]) {
        let Some(a) = self.sensor else { return };
        let mut entry = [0u8; REPLAY_SLOT];
        entry[..8].copy_from_slice(&id.to_le_bytes());
        entry[8..].copy_from_slice(proof);
        for k in 0..REPLAY_SLOTS {
            let at = a + (SENSOR_AREA + k * REPLAY_SLOT) as u32;
            let mut slot = [0u8; REPLAY_SLOT];
            if self.flash.read(at, &mut slot).is_err() {
                return;
            }
            if slot == [0xFF; REPLAY_SLOT] {
                let _ = self.flash.write(at, &entry);
                return;
            }
        }
        // Full: keep the newest and the new one, erase the rest.
        if self.flash.read(a, &mut self.buf[..PAGE as usize]).is_err() {
            return;
        }
        let end = SENSOR_AREA + REPLAY_SLOTS * REPLAY_SLOT;
        let keep = (REPLAY_KEEP - 1) * REPLAY_SLOT;
        self.buf.copy_within(end - keep..end, SENSOR_AREA);
        self.buf[SENSOR_AREA + keep..SENSOR_AREA + keep + REPLAY_SLOT].copy_from_slice(&entry);
        self.buf[SENSOR_AREA + keep + REPLAY_SLOT..PAGE as usize].fill(0xFF);
        self.sector_rewrite(a);
    }

    fn replay_load(&mut self, f: &mut dyn FnMut(u64, [u8; 8])) {
        let Some(a) = self.sensor else { return };
        for k in 0..REPLAY_SLOTS {
            let mut slot = [0u8; REPLAY_SLOT];
            if self.flash.read(a + (SENSOR_AREA + k * REPLAY_SLOT) as u32, &mut slot).is_err() || slot == [0xFF; REPLAY_SLOT] {
                return;
            }
            let mut id = [0u8; 8];
            id.copy_from_slice(&slot[..8]);
            let mut proof = [0u8; 8];
            proof.copy_from_slice(&slot[8..]);
            f(u64::from_le_bytes(id), proof);
        }
    }

    #[inline(never)]
    fn save_update_starter(&mut self, starter: Option<(Address, Option<&Path>)>) {
        // Not worth a flash write when there is nothing to forget.
        if starter.is_none() && self.load_update_starter().is_none() {
            return;
        }
        let mut buf = self.read_page();
        let b = &mut buf[UPDATE_OFF..UPDATE_OFF + UPDATE_LEN];
        b.fill(0xFF);
        if let Some((admin, path)) = starter {
            b[..4].copy_from_slice(UPDATE_MAGIC);
            b[4..20].copy_from_slice(&admin.0);
            if let Some(path) = path {
                b[20] = path.len() as u8;
                for (id, out) in path.iter().zip(b[21..].chunks_exact_mut(2)) {
                    out.copy_from_slice(&id.to_le_bytes());
                }
            }
        }
        self.write_page(&buf);
    }

    #[inline(never)]
    fn load_update_starter(&mut self) -> Option<(Address, Option<Path>)> {
        let mut b = [0xFFu8; UPDATE_LEN.div_ceil(4) * 4];
        let at = self.page_addr();
        self.flash.read(at + UPDATE_OFF as u32, &mut b).ok()?;
        if &b[..4] != UPDATE_MAGIC {
            return None;
        }
        let hops = usize::from(b[20]);
        let path = (hops <= maarse_core::MAX_PATH)
            .then(|| b[21..].chunks_exact(2).take(hops).map(|c| u16::from_le_bytes([c[0], c[1]])).collect());
        Some((Address::from_slice(&b[4..20])?, path))
    }

    fn save_admins(&mut self, admins: &[Address]) {

        let mut buf = self.read_page();
        buf[ADMIN_OFF..ADMIN_OFF + 4].copy_from_slice(ADMIN_MAGIC);
        let n = admins.len().min(4);
        buf[ADMIN_OFF + 4] = n as u8;
        for (i, a) in admins.iter().take(4).enumerate() {
            let o = ADMIN_OFF + 5 + 16 * i;
            buf[o..o + 16].copy_from_slice(&a.0);
        }
        self.write_page(&buf);
    }

    fn load_admins(&mut self) -> heapless::Vec<Address, 4> {
        let buf = self.read_page();
        let mut v = heapless::Vec::new();
        if &buf[ADMIN_OFF..ADMIN_OFF + 4] == ADMIN_MAGIC {
            for i in 0..(buf[ADMIN_OFF + 4] as usize).min(4) {
                let o = ADMIN_OFF + 5 + 16 * i;
                if let Some(a) = Address::from_slice(&buf[o..o + 16]) {
                    let _ = v.push(a);
                }
            }
        }
        v
    }

    #[cfg(feature = "sensor")]
    fn save_sensor_recipe(&mut self, recipe: &[u8]) -> bool {
        self.sensor_put(0, SEN_MAGIC, SEN_MAX, recipe)
    }

    #[cfg(feature = "sensor")]
    fn load_sensor_recipe(&mut self) -> heapless::Vec<u8, 256> {
        self.sensor_get(0, SEN_MAGIC)
    }

    #[cfg(feature = "sensor")]
    fn save_sensor_state(&mut self, state: &[u8]) -> bool {
        self.sensor_put(STA_OFF, STA_MAGIC, STA_MAX, state)
    }

    #[cfg(feature = "sensor")]
    fn load_sensor_state(&mut self) -> heapless::Vec<u8, 512> {
        self.sensor_get(STA_OFF, STA_MAGIC)
    }

    #[cfg(feature = "sensor")]
    fn save_owners(&mut self, owners: &[u8]) -> bool {
        self.sensor_put(OWN_OFF, OWN_MAGIC, OWN_MAX, owners)
    }

    #[cfg(feature = "sensor")]
    fn load_owners(&mut self) -> heapless::Vec<u8, 816> {
        self.sensor_get(OWN_OFF, OWN_MAGIC)
    }

    #[cfg(feature = "sensor")]
    fn save_sensor_server(&mut self, link: &[u8]) -> bool {
        self.sensor_put(SRV_OFF, SRV_MAGIC, SRV_MAX, link)
    }

    #[cfg(feature = "sensor")]
    fn load_sensor_server(&mut self) -> heapless::Vec<u8, 72> {
        self.sensor_get(SRV_OFF, SRV_MAGIC)
    }

    fn load_control_limits(&mut self) -> Option<heapless::Vec<(Address, u32), 4>> {
        let mut buf = [0xff; CONTROL_LEN.div_ceil(4) * 4];
        let at = self.page_addr();
        self.flash.read(at + CONTROL_OFF as u32, &mut buf).ok()?;
        let mut limits = heapless::Vec::new();
        if &buf[..4] == CONTROL_MAGIC {
            let count = usize::from(buf[4]);
            if count > 4 { return None; }
            for record in buf[5..5 + count * 20].chunks_exact(20) {
                let address = Address::from_slice(&record[..16]).unwrap();
                let counter = u32::from_le_bytes(record[16..20].try_into().unwrap());
                let _ = limits.push((address, counter));
            }
        } else if buf.iter().any(|byte| *byte != 0xff) {
            return None;
        }
        Some(limits)
    }

    fn save_control_limits(&mut self, limits: &[(Address, u32)]) -> bool {
        if limits.len() > 4 {
            return false;
        }
        let mut buf = self.read_page();
        let stored = &mut buf[CONTROL_OFF..CONTROL_OFF + CONTROL_LEN];
        stored.fill(0xff);
        stored[..4].copy_from_slice(CONTROL_MAGIC);
        stored[4] = limits.len() as u8;
        for ((address, counter), record) in limits.iter().zip(stored[5..].chunks_exact_mut(20)) {
            record[..16].copy_from_slice(&address.0);
            record[16..20].copy_from_slice(&counter.to_le_bytes());
        }
        self.write_page(&buf)
    }

    fn known_load(&mut self, f: &mut dyn FnMut(&[u8; 64])) {
        let Some(a) = self.known else { return };
        let mut m = [0u8; 4];
        if self.flash.read(a, &mut m).is_err() || &m != KNOWN_MAGIC {
            return;
        }
        let mut slot = [0u8; 64];
        for k in 0..KNOWN_SLOTS {
            if self.flash.read(a + KNOWN_FIRST + k * KNOWN_SLOT, &mut slot).is_ok() && slot.iter().any(|&b| b != 0xFF) {
                f(&slot);
            }
        }
    }

    fn known_add(&mut self, id: &[u8; 64]) -> bool {
        let Some(a) = self.known_start() else { return false };
        let mut slot = [0u8; 64];
        for k in 0..KNOWN_SLOTS {
            let at = a + KNOWN_FIRST + k * KNOWN_SLOT;
            if self.flash.read(at, &mut slot).is_err() {
                return false;
            }
            if slot == *id {
                return true;
            }
            if slot.iter().all(|&b| b == 0xFF) {
                return self.flash.write(at, id).is_ok();
            }
        }
        false
    }

    fn known_reset(&mut self, ids: &mut dyn Iterator<Item = [u8; 64]>) {
        let Some(a) = self.known else { return };
        if self.flash.erase(a, a + PAGE).is_err() || self.flash.write(a, KNOWN_MAGIC).is_err() {
            return;
        }
        for (k, id) in ids.take(KNOWN_SLOTS as usize).enumerate() {
            let _ = self.flash.write(a + KNOWN_FIRST + k as u32 * KNOWN_SLOT, &id);
        }
    }

    fn mail_add(&mut self, recipient: &Address, sealed: &[u8]) -> Option<u32> {
        if sealed.len() > MAIL_MAX {
            return None;
        }
        let n = rec_len(sealed.len());
        let mut end = self.scan(|_, _, _, _, _| {});
        if end + n > self.mail_end() {
            self.compact();
            end = self.scan(|_, _, _, _, _| {});
            if end + n > self.mail_end() {
                return None;
            }
        }
        let mut rec = [0xFFu8; 4 + 16 + MAIL_MAX];
        rec[0] = MAIL_MAGIC;
        rec[1] = 0xFF;
        rec[2..4].copy_from_slice(&(sealed.len() as u16).to_le_bytes());
        rec[4..20].copy_from_slice(&recipient.0);
        rec[20..20 + sealed.len()].copy_from_slice(sealed);
        self.flash.write(end, &rec[..n as usize]).ok()?;
        Some(end)
    }

    fn mail_for(&mut self, recipient: &Address, f: &mut dyn FnMut(u32, &[u8])) {
        let mut buf = [0u8; MAIL_MAX];
        let want = *recipient;
        self.scan(|fl, a, active, r, len| {
            if active && r == want {
                let _ = fl.read(a + 20, &mut buf[..len.div_ceil(4) * 4]);
                f(a, &buf[..len]);
            }
        });
    }

    fn mail_remove(&mut self, id: u32) {
        if id < self.mail || id >= self.mail_end() {
            return;
        }
        let mut h = [0u8; 4];
        if self.flash.read(id, &mut h).is_ok() && h[0] == MAIL_MAGIC && h[1] == 0xFF {
            h[1] = 0;
            let _ = self.flash.write(id, &h);
        }
    }

    fn mail_count(&mut self) -> (u32, u32) {
        let mut seen: heapless::Vec<Address, 32> = heapless::Vec::new();
        let mut msgs = 0;
        self.scan(|_, _, active, r, _| {
            if active {
                msgs += 1;
                if !seen.contains(&r) {
                    let _ = seen.push(r);
                }
            }
        });
        (seen.len() as u32, msgs)
    }
}

// Run on a PC (the radio driver patch is the one the firmware builds use):
//   cargo test --lib --config 'patch.crates-io.lora-phy.path="../vendor/lora-phy"'
#[cfg(test)]
mod tests {
    extern crate std;

    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::node::Settings as _;
    use embedded_storage::nor_flash::{ErrorType, NorFlashError, NorFlashErrorKind, ReadNorFlash};

    // Settings, mailbox, spare and (for one test) the tones.
    const SIZE: usize = PAGE as usize + MAIL_AREA + 2 * PAGE as usize;
    /// The spare sector of the settings page, behind the mailbox.
    const SPARE: u32 = PAGE + MAIL_AREA as u32;

    struct Ram(std::boxed::Box<[u8; SIZE]>);

    #[derive(Debug)]
    struct Refused;
    impl NorFlashError for Refused {
        fn kind(&self) -> NorFlashErrorKind {
            NorFlashErrorKind::Other
        }
    }
    impl ErrorType for Ram {
        type Error = Refused;
    }
    impl ReadNorFlash for Ram {
        const READ_SIZE: usize = 1;
        fn read(&mut self, at: u32, out: &mut [u8]) -> Result<(), Refused> {
            out.copy_from_slice(&self.0[at as usize..at as usize + out.len()]);
            Ok(())
        }
        fn capacity(&self) -> usize {
            SIZE
        }
    }
    impl NorFlash for Ram {
        const WRITE_SIZE: usize = 4;
        const ERASE_SIZE: usize = PAGE as usize;
        fn erase(&mut self, from: u32, to: u32) -> Result<(), Refused> {
            self.0[from as usize..to as usize].fill(0xFF);
            Ok(())
        }
        fn write(&mut self, at: u32, data: &[u8]) -> Result<(), Refused> {
            for (cell, byte) in self.0[at as usize..].iter_mut().zip(data) {
                *cell &= byte;
            }
            Ok(())
        }
    }

    struct Counting(u8);
    impl RngCore for Counting {
        fn next_u32(&mut self) -> u32 {
            rand_core::impls::next_u32_via_fill(self)
        }
        fn next_u64(&mut self) -> u64 {
            rand_core::impls::next_u64_via_fill(self)
        }
        fn fill_bytes(&mut self, out: &mut [u8]) {
            for b in out {
                self.0 = self.0.wrapping_add(1);
                *b = self.0;
            }
        }
        fn try_fill_bytes(&mut self, out: &mut [u8]) -> Result<(), rand_core::Error> {
            self.fill_bytes(out);
            Ok(())
        }
    }
    impl CryptoRng for Counting {}

    /// A board whose settings page holds `leftover` everywhere, as after another firmware.
    fn board_after_other_firmware(leftover: u8) -> FlashSettings<Ram> {
        let mut ram = Ram(std::boxed::Box::new([0xFF; SIZE]));
        ram.0[..PAGE as usize].fill(leftover);
        FlashSettings::new(ram, 0, SPARE, PAGE, std::boxed::Box::leak(std::boxed::Box::new([0xFF; MAIL_AREA])))
    }

    #[test]
    fn a_new_identity_does_not_keep_what_another_firmware_left_in_the_page() {
        let mut flash = board_after_other_firmware(0x5A);
        let id = flash.load_or_create_identity(&mut Counting(0));
        assert_eq!(flash.load_control_limits().map(|l| l.len()), Some(0), "remote commands can be used");
        assert!(flash.flash.0[68..PAGE as usize].iter().all(|&b| b == 0xFF));
        assert_eq!(flash.load_or_create_identity(&mut Counting(9)).address(), id.address(), "kept after a restart");
    }

    fn board_with_sensor_sector() -> FlashSettings<Ram> {
        // The settings page at 0 and the sensor sector right after it (the
        // mailbox area is not used here).
        board_after_other_firmware(0xFF).with_sensor(PAGE)
    }

    fn replays(flash: &mut FlashSettings<Ram>) -> std::vec::Vec<u64> {
        let mut v = std::vec::Vec::new();
        flash.replay_load(&mut |id, _| v.push(id));
        v
    }

    #[test]
    fn mail_keys_are_stored_next_to_the_other_settings() {
        let mut flash = board_with_sensor_sector();
        let id = flash.load_or_create_identity(&mut Counting(0));
        assert_eq!(flash.load_mail_keys(), [0; MAIL_KEYS_LEN]);
        let keys = [7u8; MAIL_KEYS_LEN];
        assert!(flash.save_mail_keys(&keys));
        assert!(flash.save_control_limits(&[]));
        flash.save_role(2);
        assert_eq!(flash.load_mail_keys(), keys);
        assert_eq!(flash.load_or_create_identity(&mut Counting(9)).address(), id.address());
    }

    #[test]
    fn replays_are_appended_kept_and_survive_sensor_writes() {
        let mut flash = board_with_sensor_sector();
        assert!(replays(&mut flash).is_empty());
        for i in 1..=3u64 {
            flash.replay_add(i, &[i as u8; 8]);
        }
        #[cfg(feature = "sensor")]
        assert!(flash.save_sensor_recipe(b"recipe"));
        assert_eq!(replays(&mut flash), [1, 2, 3]);
        flash.replay_add(4, &[4; 8]);
        assert_eq!(replays(&mut flash), [1, 2, 3, 4]);
        // Full: the newest are kept, and the sensor settings too.
        let total = REPLAY_SLOTS as u64 + 5;
        for i in 5..=total {
            flash.replay_add(i, &[1; 8]);
        }
        let v = replays(&mut flash);
        assert!(v.len() >= REPLAY_KEEP && v.len() < REPLAY_SLOTS, "{}", v.len());
        assert_eq!(v.last(), Some(&total));
        assert!(v.windows(2).all(|w| w[1] == w[0] + 1), "{v:?}");
        #[cfg(feature = "sensor")]
        assert_eq!(&flash.load_sensor_recipe()[..], b"recipe");
    }

    #[test]
    fn leftover_remote_counters_can_be_replaced_and_nothing_else_is_lost() {
        // A board that already has its identity, with leftovers where the counters belong.
        let mut flash = board_after_other_firmware(0xFF);
        let id = flash.load_or_create_identity(&mut Counting(0));
        flash.flash.0[CONTROL_OFF..CONTROL_OFF + CONTROL_LEN].fill(0x5A);
        assert!(flash.load_control_limits().is_none(), "unreadable counters are not trusted");
        assert!(flash.save_control_limits(&[]));
        assert_eq!(flash.load_control_limits().map(|l| l.len()), Some(0));
        assert_eq!(flash.load_or_create_identity(&mut Counting(9)).address(), id.address());
    }

    /// Flash that loses power at operation `cut`: an erase or one written word. `torn` says how far that last
    /// operation got. Everything after it fails. Like the real drivers it wants whole words.
    #[derive(Clone)]
    struct Cut {
        pages: BTreeMap<u32, [u8; PAGE as usize]>,
        /// Sectors erased or written since the flash was made.
        touched: BTreeSet<u32>,
        ops: usize,
        cut: usize,
        torn: u8,
        /// Which operations were erases.
        erases: std::vec::Vec<usize>,
    }

    /// Ways to leave the last erase or word write half done (0: not started).
    const TORN_ERASE: u8 = 8;
    const TORN_WRITE: u8 = 3;

    impl Cut {
        fn new() -> Self {
            Cut { pages: BTreeMap::new(), touched: BTreeSet::new(), ops: 0, cut: usize::MAX, torn: 0, erases: Default::default() }
        }
        fn at(&self, a: u32) -> u8 {
            self.pages.get(&(a / PAGE)).map_or(0xFF, |p| p[(a % PAGE) as usize])
        }
        fn page(&mut self, a: u32) -> &mut [u8; PAGE as usize] {
            self.pages.entry(a / PAGE).or_insert([0xFF; PAGE as usize])
        }
        fn bytes(&self, a: u32, n: usize) -> std::vec::Vec<u8> {
            (a..a + n as u32).map(|a| self.at(a)).collect()
        }
        fn put(&mut self, a: u32, data: &[u8]) {
            for (a, &b) in (a..).zip(data) {
                self.page(a)[(a % PAGE) as usize] = b;
            }
        }
        /// The power returns.
        fn restart(mut self) -> Self {
            (self.ops, self.cut, self.torn) = (0, usize::MAX, 0);
            self.erases.clear();
            self
        }
    }
    impl ErrorType for Cut {
        type Error = Refused;
    }
    impl ReadNorFlash for Cut {
        const READ_SIZE: usize = 4;
        fn read(&mut self, at: u32, out: &mut [u8]) -> Result<(), Refused> {
            assert!(at % 4 == 0 && out.len() % 4 == 0, "unaligned read");
            let (mut a, mut out) = (at, out);
            while !out.is_empty() {
                let o = (a % PAGE) as usize;
                let (now, rest) = out.split_at_mut(out.len().min(PAGE as usize - o));
                match self.pages.get(&(a / PAGE)) {
                    Some(page) => now.copy_from_slice(&page[o..o + now.len()]),
                    None => now.fill(0xFF),
                }
                a += now.len() as u32;
                out = rest;
            }
            Ok(())
        }
        fn capacity(&self) -> usize {
            0x80_0000
        }
    }
    impl NorFlash for Cut {
        const WRITE_SIZE: usize = 4;
        const ERASE_SIZE: usize = PAGE as usize;
        fn erase(&mut self, from: u32, to: u32) -> Result<(), Refused> {
            assert!(from % PAGE == 0 && to % PAGE == 0, "unaligned erase");
            for a in (from..to).step_by(PAGE as usize) {
                if self.ops > self.cut {
                    return Err(Refused);
                }
                let cut = self.ops == self.cut;
                self.erases.push(self.ops);
                self.ops += 1;
                let torn = self.torn;
                if cut && torn == 0 {
                    return Err(Refused);
                }
                self.touched.insert(a);
                for (i, b) in self.page(a).iter_mut().enumerate() {
                    // The first word and the words right behind the settings are the delicate places.
                    let head = i < 4;
                    let seal = (USED..USED + 8).contains(&i);
                    *b |= match (cut, torn) {
                        (false, _) => 0xFF,
                        (_, 1) if i < USED / 2 => 0xFF,
                        (_, 2) if i >= USED / 2 => 0xFF,
                        (_, 3) => 0x0F,
                        (_, 4) if i % 2 == 0 => 0xFF,
                        (_, 5) if head => 0xFF,
                        (_, 6) if !head => 0xFF,
                        (_, 7) if seal => 0xFF,
                        (_, 8) if !seal => 0xFF,
                        _ => 0,
                    };
                }
                if cut {
                    return Err(Refused);
                }
            }
            Ok(())
        }
        fn write(&mut self, at: u32, data: &[u8]) -> Result<(), Refused> {
            assert!(at % 4 == 0 && data.len() % 4 == 0, "unaligned write");
            for (a, word) in (at..).step_by(4).zip(data.chunks(4)) {
                if self.ops > self.cut {
                    return Err(Refused);
                }
                let cut = self.ops == self.cut;
                self.ops += 1;
                // The bits of this word that were reached.
                let reached: [u8; 4] = match (cut, self.torn) {
                    (false, _) => [0xFF; 4],
                    (_, 1) => [0xFF, 0xFF, 0, 0],
                    (_, 2) => [0, 0, 0xFF, 0xFF],
                    (_, 3) => [0x55; 4],
                    _ => return Err(Refused),
                };
                self.touched.insert(a / PAGE * PAGE);
                let o = (a % PAGE) as usize;
                for (i, b) in self.page(a)[o..o + 4].iter_mut().enumerate() {
                    *b &= word[i] | !reached[i];
                }
                if cut {
                    return Err(Refused);
                }
            }
            Ok(())
        }
    }

    /// Where a board keeps things.
    #[derive(Clone, Copy)]
    struct Layout {
        cfg: u32,
        spare: u32,
        mail: u32,
    }
    const BENCH: Layout = Layout { cfg: 0, spare: SPARE, mail: PAGE };

    /// One power-up of a board: `f` runs on the flash, which is handed back.
    fn boot<R>(l: Layout, flash: Cut, f: impl FnOnce(&mut FlashSettings<Cut>) -> R) -> (Cut, R) {
        let buf = std::boxed::Box::into_raw(std::boxed::Box::new([0xFF; MAIL_AREA]));
        // SAFETY: the settings that borrow the buffer are gone before it is freed.
        let mut settings = FlashSettings::new(flash, l.cfg, l.spare, l.mail, unsafe { &mut *buf });
        let r = f(&mut settings);
        let FlashSettings { flash, .. } = settings;
        drop(unsafe { std::boxed::Box::from_raw(buf) });
        (flash, r)
    }

    /// A node that has been in use: identity and settings stored.
    fn used_board(l: Layout) -> (Cut, [u8; USED]) {
        let (flash, page) = boot(l, Cut::new(), |s| {
            s.load_or_create_identity(&mut Counting(0));
            s.save_radio(&RadioConfig { tx_power_dbm: 7, ..RadioConfig::EU_DEFAULT });
            s.save_admins(&[Address([3; 16])]);
            s.save_role(2);
            s.save_regions(true, b"north,south");
            s.save_name(b"Mast");
            s.save_ble_pin(Some(481516));
            s.save_ble_name(b"Demo-Tag");
            assert!(s.save_control_limits(&[(Address([3; 16]), 41)]));
            assert!(s.save_mail_keys(&[7; MAIL_KEYS_LEN]));
            s.read_page()
        });
        (flash.restart(), page)
    }

    #[test]
    fn the_bluetooth_name_survives_a_restart_and_can_be_removed() {
        let (flash, _) = boot(BENCH, Cut::new(), |s| {
            s.load_or_create_identity(&mut Counting(0));
            s.save_role(2);
            s.save_ble_name(b"Demo-Tag");
        });
        let (flash, (name, role)) = boot(BENCH, flash.restart(), |s| (s.load_ble_name(), s.load_role()));
        assert_eq!(name.as_slice(), b"Demo-Tag");
        assert_eq!(role, 2, "the name does not disturb its neighbours");
        let (flash, _) = boot(BENCH, flash, |s| s.save_ble_name(b""));
        let (_, name) = boot(BENCH, flash.restart(), |s| s.load_ble_name());
        assert!(name.is_empty(), "an empty name gives back the factory name");
    }

    #[test]
    fn who_started_an_update_survives_a_restart_and_can_be_forgotten() {
        let admin = Address([7; 16]);
        let route: Path = (1..=maarse_core::MAX_PATH as u16).collect();
        let (flash, _) = boot(BENCH, Cut::new(), |s| {
            s.load_or_create_identity(&mut Counting(0));
            s.save_role(2);
            assert!(s.load_update_starter().is_none());
            s.save_update_starter(Some((admin, Some(&route))));
        });
        let (flash, (stored, role)) = boot(BENCH, flash.restart(), |s| (s.load_update_starter(), s.load_role()));
        assert_eq!(stored, Some((admin, Some(route))));
        assert_eq!(role, 2, "the record does not disturb its neighbours");
        // Without a route, and with a direct one (no repeaters).
        let mut flash = flash;
        for path in [None, Some(Path::new())] {
            let (next, stored) = boot(BENCH, flash.restart(), |s| {
                s.save_update_starter(Some((admin, path.as_ref())));
                s.load_update_starter()
            });
            assert_eq!(stored, Some((admin, path)));
            flash = next;
        }
        let (flash, _) = boot(BENCH, flash, |s| s.save_update_starter(None));
        let (_, stored) = boot(BENCH, flash.restart(), |s| s.load_update_starter());
        assert!(stored.is_none());
    }

    type Write = fn(&mut FlashSettings<Cut>);
    const WRITES: [(&str, Write); 4] = [
        ("role", |s| s.save_role(1)),
        ("remote counters", |s| {
            s.save_control_limits(&[(Address([3; 16]), 42)]);
        }),
        ("mail keys", |s| {
            s.save_mail_keys(&[9; MAIL_KEYS_LEN]);
        }),
        ("identity", |s| {
            s.save_identity(&[0x21; 64]);
        }),
    ];

    /// Calls `f` with the flash as it is after a power cut at every point of `work`.
    fn every_cut(l: Layout, start: &Cut, work: impl Fn(&mut FlashSettings<Cut>), mut f: impl FnMut(Cut, &str)) {
        let whole = boot(l, start.clone(), &work).0;
        let ops = whole.ops;
        assert!(ops > 0);
        for cut in 0..ops {
            // Half done operations: every erase, the words around the erases and at the ends, and a sample of
            // the rest.
            let near = cut < 8 || cut + 8 > ops || cut % 32 == 0 || whole.erases.iter().any(|&e| cut.abs_diff(e) < 8);
            let ways = if whole.erases.contains(&cut) {
                TORN_ERASE
            } else if near {
                TORN_WRITE
            } else {
                0
            };
            for torn in 0..=ways {
                let mut flash = start.clone();
                (flash.cut, flash.torn) = (cut, torn);
                let after = boot(l, flash, &work).0;
                f(after.restart(), &std::format!("cut at operation {cut} of {ops}, torn {torn}"));
            }
        }
    }

    /// After a restart the board has its old settings or the new ones, whole.
    fn survives(l: Layout, flash: Cut, old: &[u8; USED], new: &[u8; USED], what: &str) -> Cut {
        let (flash, (id, page)) = boot(l, flash, |s| (s.load_or_create_identity(&mut Counting(100)), s.read_page()));
        let expected = if page == *new { new } else { old };
        assert_eq!(id.to_secret_bytes()[..], expected[4..68], "{what}: another identity");
        assert!(page == *expected, "{what}: neither the old nor the new settings");
        assert!(flash.bytes(l.cfg, USED) == page, "{what}: the settings page is behind");
        flash
    }

    /// The settings before and after `write` on `start`.
    fn pages(l: Layout, start: &Cut, write: Write) -> ([u8; USED], [u8; USED]) {
        let old = boot(l, start.clone(), |s| s.read_page()).1;
        let new = boot(l, start.clone(), |s| {
            write(s);
            s.read_page()
        })
        .1;
        assert!(old != new);
        (old, new)
    }

    #[test]
    fn a_power_cut_at_any_point_of_a_settings_write_keeps_identity_and_settings() {
        let (start, _) = used_board(BENCH);
        for (name, write) in WRITES {
            let (old, new) = pages(BENCH, &start, write);
            every_cut(BENCH, &start, write, |flash, what| {
                let what = std::format!("{name}, {what}");
                let flash = survives(BENCH, flash, &old, &new, &what);
                // And the next write works.
                boot(BENCH, flash, |s| {
                    s.save_role(4);
                    assert_eq!(s.load_role(), 4, "{what}");
                });
            });
        }
    }

    #[test]
    fn a_second_power_cut_during_the_recovery_is_survived_too() {
        let (start, _) = used_board(BENCH);
        let write: Write = |s| s.save_role(1);
        let (old, new) = pages(BENCH, &start, write);
        let whole = boot(BENCH, start.clone(), write).0;
        // The erase of the settings page (the second erase), in every way, one word of its rewrite and the
        // last operation.
        let erase = whole.erases[1];
        let mut first: std::vec::Vec<(usize, u8)> = (0..=TORN_ERASE).map(|torn| (erase, torn)).collect();
        first.extend([(erase + 200, 3), (whole.ops - 1, 0)]);
        for (cut, torn) in first {
            let mut flash = start.clone();
            (flash.cut, flash.torn) = (cut, torn);
            let broken = boot(BENCH, flash, write).0.restart();
            every_cut(BENCH, &broken, |s| drop(s.load_or_create_identity(&mut Counting(50))), |flash, what| {
                survives(BENCH, flash, &old, &new, &std::format!("cut {cut}/{torn}, then {what}"));
            });
        }
    }

    /// The addresses of `nrf/src/storage.rs` and `esp/src/main.rs`, with everything else those boards keep in
    /// flash as (start, length).
    const NRF: Layout = Layout { cfg: 0xEC000, spare: 0xEF000, mail: 0xEA000 };
    const ESP: Layout = Layout { cfg: 0x210000, spare: 0x216000, mail: 0x211000 };
    /// MBR, boot guard, swap state, slot A, slot B, mailbox, settings, known
    /// contacts, sensor sector, OTA meta page, bootloader (both nRF52840 boards).
    const NRF_AREAS: [(u32, u32); 11] = [
        (0, 0x1000),
        (0x1000, 0x1000),
        (0x2000, 0x1000),
        (0x3000, 0x73000),
        (0x76000, 0x74000),
        (0xEA000, 0x2000),
        (0xEC000, 0x1000),
        (0xED000, 0x1000),
        (0xEE000, 0x1000),
        (0xF0000, 0x1000),
        (0xF4000, 0xC000),
    ];
    /// Bootloader and tables, ota_0, settings, mailbox, OTA meta page, known contacts, sensor sector, ota_1.
    const ESP_AREAS: [(u32, u32); 8] = [
        (0, 0x10000),
        (0x10000, 0x200000),
        (0x210000, 0x1000),
        (0x211000, 0x2000),
        (0x213000, 0x1000),
        (0x214000, 0x1000),
        (0x215000, 0x1000),
        (0x220000, 0x200000),
    ];

    #[test]
    fn flash_of_older_firmware_is_taken_over_on_every_board() {
        let boards: [(&str, Layout, &[(u32, u32)]); 4] = [
            ("WisMesh Tag", NRF, &NRF_AREAS),
            ("XIAO nRF52840", NRF, &NRF_AREAS),
            ("Heltec V4", ESP, &ESP_AREAS),
            ("XIAO ESP32-S3", ESP, &ESP_AREAS),
        ];
        for (board, l, areas) in boards {
            assert!(areas.iter().all(|&(a, n)| l.spare + PAGE <= a || l.spare >= a + n), "{board}: spare in use");
            let (_, legacy) = used_board(l);
            // Blank, and whatever another firmware left where the spare sector now is.
            for leftover in [0xFF, 0x00, 0x5A] {
                // The old layout: the settings page alone, other data around it.
                let mut flash = Cut::new();
                flash.put(l.cfg, &legacy);
                flash.put(l.spare, &[leftover; PAGE as usize]);
                for &(a, n) in areas.iter().filter(|&&(a, _)| a != l.cfg) {
                    flash.put(a, &[0xC3; 64]);
                    flash.put(a + n - 64, &[0x3C; 64]);
                }
                let (flash, (id, page, admins, role)) = boot(l, flash, |s| {
                    (s.load_or_create_identity(&mut Counting(100)), s.read_page(), s.load_admins(), s.load_role())
                });
                assert!(page == legacy && id.to_secret_bytes()[..] == legacy[4..68], "{board}: not taken over");
                assert_eq!((admins.len(), role), (1, 2), "{board}");
                assert!(flash.touched.is_empty(), "{board}: a start alone writes nothing");
                // The first writes, which make the spare sector.
                let (old, new) = pages(l, &flash, WRITES[1].1);
                every_cut(l, &flash, WRITES[1].1, |after, what| {
                    let what = std::format!("{board}, leftover {leftover:#x}, {what}");
                    assert!(after.touched.iter().all(|&a| a == l.cfg || a == l.spare), "{what}: other flash used");
                    survives(l, after, &old, &new, &what);
                });
            }
        }
    }

    #[test]
    fn a_power_cut_during_the_first_start_leaves_a_lasting_identity() {
        for leftover in [0xFF, 0x00, 0x5A] {
            let mut start = Cut::new();
            start.put(BENCH.cfg, &[leftover; PAGE as usize]);
            start.put(BENCH.spare, &[leftover; PAGE as usize]);
            let first: Write = |s| drop(s.load_or_create_identity(&mut Counting(0)));
            every_cut(BENCH, &start, first, |flash, what| {
                let (flash, second) = boot(BENCH, flash, |s| s.load_or_create_identity(&mut Counting(50)).address());
                let (flash, third) = boot(BENCH, flash, |s| s.load_or_create_identity(&mut Counting(100)).address());
                assert_eq!(second, third, "leftover {leftover:#x}, {what}");
                assert_eq!(flash.bytes(BENCH.cfg, 4), ID_MAGIC);
            });
        }
    }

    #[test]
    fn a_damaged_settings_page_is_restored_or_left_alone() {
        let (start, page) = used_board(BENCH);
        let identity = |flash: Cut| boot(BENCH, flash, |s| (s.load_or_create_identity(&mut Counting(100)), s.read_page()));

        // Erased or overwritten, with the spare sector intact: restored.
        for damage in [0xFF, 0x00, 0x5A] {
            let mut flash = start.clone();
            flash.put(BENCH.cfg, &[damage; PAGE as usize]);
            let (_, (id, now)) = identity(flash);
            assert!(now == page && id.to_secret_bytes()[..] == page[4..68], "{damage:#x}");
        }

        // Identity lost and no usable spare sector: nothing is written, neither at the start nor later.
        for spare in [0xFF, 0x5A] {
            let mut flash = start.clone().restart();
            flash.put(BENCH.cfg, &[0; 4]);
            flash.put(BENCH.spare, &[spare; PAGE as usize]);
            flash.touched.clear();
            let (flash, id) = boot(BENCH, flash, |s| {
                let id = s.load_or_create_identity(&mut Counting(100));
                s.save_role(1);
                assert!(!s.save_control_limits(&[]));
                assert!(!s.save_mail_keys(&[1; MAIL_KEYS_LEN]));
                assert_eq!(s.load_role(), 2, "the other settings are still used");
                id
            });
            assert!(id.to_secret_bytes()[..] != page[4..68]);
            assert!(flash.touched.is_empty(), "the damaged page was written");
            // Only the owner replaces it.
            let (flash, saved) = boot(BENCH, flash, |s| s.save_identity(&[0x21; 64]));
            assert!(saved);
            let (_, (id, now)) = identity(flash);
            assert_eq!(id.to_secret_bytes(), [0x21; 64]);
            assert!(now[68..] == page[68..]);
        }
    }

    #[test]
    fn what_older_firmware_wrote_after_a_downgrade_wins_over_the_spare_sector() {
        let (mut flash, mut page) = used_board(BENCH);
        // Older firmware rewrites the settings page and knows nothing about the spare sector.
        page[ROLE_OFF + 4] = 3;
        page[4..68].fill(0x44);
        flash.erase(BENCH.cfg, BENCH.cfg + PAGE).unwrap();
        flash.write(BENCH.cfg, &page).unwrap();
        let (flash, now) = boot(BENCH, flash.restart(), |s| s.read_page());
        assert!(now == page);
        // The next write brings the spare sector up to date.
        let (flash, new) = boot(BENCH, flash, |s| {
            s.save_role(1);
            s.read_page()
        });
        assert!(flash.bytes(BENCH.spare, USED) == new && new[4..68] == page[4..68]);
    }

    #[test]
    fn both_sectors_hold_the_new_mail_keys_after_a_write() {
        // The old values must be gone from flash: forward secrecy of the post office mail.
        let (flash, _) = used_board(BENCH);
        let (flash, saved) = boot(BENCH, flash, |s| s.save_mail_keys(&[9; MAIL_KEYS_LEN]));
        assert!(saved);
        for a in [BENCH.cfg, BENCH.spare] {
            assert_eq!(flash.bytes(a + MAIL_KEYS_OFF as u32 + 4, MAIL_KEYS_LEN), [9; MAIL_KEYS_LEN]);
        }
    }

    #[test]
    fn a_cut_during_a_restore_of_a_blank_page() {
        // The settings page is blank (older firmware lost power while saving, or the sector was erased) and the
        // spare sector is at rest. Power is then cut during the restore.
        let (mut start, page) = used_board(BENCH);
        start.put(BENCH.cfg, &[0xFF; PAGE as usize]);
        every_cut(BENCH, &start, |s| drop(s.load_or_create_identity(&mut Counting(50))), |flash, what| {
            survives(BENCH, flash, &page, &page, what);
        });
    }

    #[cfg(feature = "tones")]
    #[test]
    fn tones_are_kept_and_a_torn_write_gives_the_built_in_ones() {
        use maarse_core::tones;
        const AT: u32 = SPARE + PAGE;
        let buf = std::boxed::Box::leak(std::boxed::Box::new([0; MAIL_AREA]));
        let mut s = FlashSettings::new(Ram(std::boxed::Box::new([0xFF; SIZE])), 0, SPARE, PAGE, buf);
        let mut block = [0; tones::LEN];
        assert!(!s.save_tones(&block), "no sector given");
        s.keep_tones(AT);
        s.load_tones(&mut block);
        tones::check(&mut block);
        assert_eq!(tones::kinds(&block), tones::DEFAULT_KINDS);
        assert!(tones::set_slot(&mut block, 2, b"Horn", &tones::note(72, 600)));
        assert!(s.save_tones(&block));
        let mut read = [0; tones::LEN];
        s.load_tones(&mut read);
        assert_eq!(read, block);
        s.flash.0[AT as usize + 100..AT as usize + PAGE as usize].fill(0xFF);
        s.load_tones(&mut read);
        tones::check(&mut read);
        assert_eq!(tones::slot(&read, 2), None);
    }
}
