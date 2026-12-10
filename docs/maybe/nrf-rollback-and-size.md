# nRF52840 boards: rollback (A/B) and flash space

Investigation, 2026-12-10, on main 0375c87, rustc 1.99.1, built with the release public key and version 0.9.19.
Nothing was changed in the repository, no radio was touched. Labels: **measured** (built here), **computed**
(arithmetic from the layout), **estimate**, **source** (read in code or on the web, not tried on a board).

## 0. Short answer

- **Yes, the radios can have an A and a B slot without new space.** Swap the app and the staging area page by page
  with a small boot guard (`embassy-boot`). Measured guard size: 3,472 bytes. App capacity stays 397,312 bytes.
- **Better: stop reserving the SoftDevice.** The firmware does not use S140 (it links nrf-sdc/MPSL itself), but it
  takes 148 KB (Tag) / 152 KB (XIAO). Removing it gives A/B **and** 471,040 bytes per slot (+73,728, computed).
  The cost: one careful cable flash, and going back to MeshCore/Meshtastic first needs the SoftDevice put back.
- **Space:** compiler settings alone give 8.2 KB (measured).

## 1. Sizes today (measured)

| Board | Image | Over-the-air limit | Free |
|---|---|---|---|
| WisMesh Tag | 396,258 (396,288 as sent) | 397,312 | 1,024 |
| XIAO nRF52840 | 385,346 (385,536 as built here; dist file 385,792) | 397,312 | ~11.5 KB |

The linker allows the Tag app up to 0x88000 = 401,408 bytes, 4 KB more than the update accepts (397,312). A build
can therefore link and still be refused over the air. Worth a build-time check.

## 2. Hardware and bootloader

| | WisMesh Tag (RAK4630) | XIAO nRF52840 |
|---|---|---|
| External flash | **None.** The RAK4630 has an unpopulated footprint (RAK staff on their forum) | 2 MB QSPI (P25Q16H) |
| Pins | Footprint: P0.03 SCK, P0.26 CS, P0.30/29/28/02 IO0-3; unused by our firmware | P0.21 SCK, P0.25 CS, P0.20/24/22/23 IO0-3; unused by our firmware |
| SoftDevice region (unused by us) | S140 v6, 0x01000-0x25FFF | S140 v7, 0x01000-0x26FFF |
| Bootloader | UF2 Bootloader 0.4.3 (from radio lab logs) | Adafruit-type UF2; version not established |

Sources: [RAK4630 flash chip](https://forum.rakwireless.com/t/rak4630-flash-chip/10941),
[unpopulated U2](https://forum.rakwireless.com/t/spi-flash-chip-u2-rak4630/6044),
[Meshtastic Tag variant](https://raw.githubusercontent.com/meshtastic/firmware/master/variants/nrf52840/rak_wismeshtag/variant.h),
[XIAO QSPI](https://wiki.seeedstudio.com/xiao-ble-qspi-flash-usage/),
[Adafruit bootloader](https://github.com/adafruit/Adafruit_nRF52_Bootloader).

Facts read in the upstream bootloader source (RAK's 0.4.3 fork not read):

- Without a SoftDevice (no magic number at 0x3004) the app starts at **0x1000** and interrupts are forwarded there.
  The check exists since 0.4.1.
- UF2 may write from 0x1000. The upper limit is 0xAD000 in 0.4.x-0.6.0 and 0xEA000 in current versions.
- After a serial DFU the stored application CRC is 0, so an app that rewrites itself is not rejected at boot.
- 40 KB (current) or 28 KB (old) below the bootloader is kept across DFU.

## 3. Flash maps

Current (identical idea on both boards; no fallback):

```text
            WisMesh Tag                      XIAO
0x00000  MBR                    4 K     MBR                    4 K
0x01000  SoftDevice (unused)  148 K     SoftDevice (unused)  152 K
         app           0x26000 392 K    app           0x27000 388 K
0x88000  staging              388 K     (same from here on)
0xE9000  OTA meta               4 K
0xEA000  mailbox                8 K
0xEC000  settings, contacts, sensor, spare   16 K
0xF0000  FREE                  16 K
0xF4000  UF2 bootloader        48 K  (-0x100000)
```

Proposal 1: A/B, SoftDevice kept (can be installed over the air):

```text
            WisMesh Tag                      XIAO
0x00000  MBR + SoftDevice     152 K     MBR + SoftDevice     156 K
         boot guard  0x26000    4 K     boot guard  0x27000    4 K
         swap state  0x27000    4 K     swap state  0x28000    4 K
         slot A      0x28000  388 K     slot A      0x29000  388 K
         slot B      0x89000  392 K     slot B      0x8A000  392 K
         spare       0xEB000    4 K     (none)
0xEC000  settings ...          16 K     (same)
0xF0000  mailbox 8 K, OTA meta 4 K, free 4 K
0xF4000  UF2 bootloader        48 K
```

Slot A = 97 pages = 397,312 bytes, the same as today. Slot B has one page more (the swap needs it).

Proposal 2: A/B, SoftDevice removed (recommended; same map on both boards):

```text
0x00000  MBR                    4 K
0x01000  boot guard             4 K
0x02000  swap state             4 K
0x03000  slot A               460 K   (115 pages, 471,040 B)
0x76000  slot B               464 K   (116 pages)
0xEA000  mailbox                8 K
0xEC000  settings ...          16 K
0xF0000  OTA meta 4 K, free 12 K
0xF4000  UF2 bootloader        48 K
```

The swap state page sits inside the range a UF2 file writes, so a cable flash resets it and the guard can never
"restore" an old image over a freshly flashed one.

## 4. Rollback options

Common to all: the guard runs before the app (bootloader -> guard -> app). The watchdog survives a soft reset, so
the guard must feed it while copying, and should start it before a trial boot (a new image that hangs early is then
caught). Any reset before Confirm counts as failure, as on ESP32. The guard itself is never updated over the air.

| Option | Flash cost | RAM | Install | Effort (estimate) | Verdict |
|---|---|---|---|---|---|
| A. Swap slots (embassy-boot) | 8 KB (guard 3,472 B measured + state page) | none while the app runs | over the air or cable | 1-2 weeks with power-cut tests | **Yes** |
| B. Two slots run in place (no swap) | 4-8 KB; 98/97 pages per slot with SoftDevice, 115 without | none | cable or OTA | 1-1.5 weeks plus host/release work | Possible, not preferred |
| C. Backup in QSPI + restore guard | guard 4-5 KB, app QSPI code 2-3 KB (estimates) | a page buffer in guard | OTA | ~1 week | XIAO only |
| D. QSPI as slot B (swap or copy) | as C; frees the whole internal staging area (~780 KB app) | as C | OTA after layout change | ~1-1.5 weeks | XIAO only, largest headroom |
| E. Rescue image (receive updates only) | LoRa/USB rescue 80-120 KB, with BLE 120-140 KB (estimates) | own | needs SoftDevice space | 3+ weeks | No: node stays out of service |
| F. Compressed backup, internal | needs ~270-303 KB (measured: lzma 269,560, zlib 303,370) | decompressor | - | - | No: does not fit beside two images |

**B in detail.** Images are position dependent, so every release needs one build per slot and the host must send the
one for the empty slot. Switching and rollback are instant and nothing is ever moved, which is the simplest to make
safe. The price is the release, manifest, host, web and Android changes.

**Power loss, option A**

| When | Result |
|---|---|
| Receiving into slot B | old app runs; transfer resumes from the bitmap |
| Marking "update ready" | either old app, or the swap starts |
| During the swap (~25 s, calculated from datasheet worst case) | guard continues from its journal |
| First trial boot, before Confirm | next start swaps back |
| Writing Confirm | confirmed, or swaps back |
| During swap back | guard continues |
| During a cable flash | bootloader intact; flash again |

**Power loss, option C/D:** during backup the old app runs on; during install the guard is untouched and restores or
re-copies; there is no step without a complete image somewhere. **Option B:** the running slot is never written.

**Installing the guard over the air (proposal 1).** Possible: ship one "migration image" = guard + empty state page +
app, linked at today's start address. Today's updater accepts it. It must fit 397,312 bytes, so the app must be at
most 389,120: the XIAO fits today (~3 KB spare), the Tag needs the compiler lever first (388,096, ~1 KB spare).
That one install has the same ~10 s power-loss risk as every update today. The new app copies the mailbox to
0xF0000 (or starts it empty).

**Removing the SoftDevice (proposal 2).**

- Cable once: drag a UF2 linked at 0x1000. Recommended.
- Over the air is possible in theory (stage high, write guard at 0x1000, erase 0x3000, guard finishes the copy), but
  there is a window of a few page writes where power loss may leave a board that needs a cable, perhaps even a
  debugger. Not verified; do not do it on a mast without bench tests.
- Lost: the bootloader's own Bluetooth DFU (we never start it), and drag-and-drop back to MeshCore/Meshtastic until
  the SoftDevice is restored (a UF2 containing S140 at 0x1000 is inside the writable range; not tried).

**Cable flashing and web flasher**

- UF2 drive: keeps working; `maarse-uf2` must put guard, a 0xFF state page and the app in one file.
- Web flasher "Flash over USB" (serial DFU): sends a flat image to the bootloader's app start. It keeps working for
  proposal 1. For proposal 2 it works **after** the SoftDevice is gone, but the first switch must use the UF2 drive:
  with the SoftDevice still there, serial DFU would write a 0x1000-linked image at 0x26000. The flasher should
  detect or hide that path.
- The over-the-air package becomes app only (linked at slot A); the vector check in `ota.rs` changes.

## 5. Space: where the bytes are (Tag, measured)

| Part | Bytes |
|---|---|
| maarse_fw_common (node 74,040, radio 18,752) | 101,302 |
| Nordic C libraries (SoftDevice Controller 35,107 + MPSL 12,581, from the linker map) | 47,688 |
| maarse_core (router 24,424, companion 10,732) | 45,930 |
| trouble_host (Bluetooth host and pairing) | 44,248 |
| embassy_executor (mostly our task bodies) | 21,132 |
| maarse_fw_nrf (BLE task 17,364) | 18,326 |
| curve25519 + ed25519 + maarse_crypto | ~30,000 |
| P-256 + AES (Bluetooth pairing) | ~9,000 |
| lora_phy | 10,002 |
| .rodata in total | 15,912 (about 8 KB of it readable text) |

Biggest functions: `radio_loop` 17,644, `on_timer` 13,204, `on_frame` 12,332, `Router::on_receive` 10,104.
(`cargo-bloat` is not installed; the figures come from the ELF symbol table and the linker map.)

## 6. Space levers

All "measured" rows: Tag image before/after. Feature rows were measured by stubbing the entry points, so a clean
`cfg` removal may differ by a few hundred bytes. Savings do not add up exactly.

| Lever | Saves | How known | What a person loses | Risk |
|---|---|---|---|---|
| QSPI as slot B (XIAO only) | ~380 KB | computed | nothing | new driver in app and guard |
| Remove SoftDevice region | +148/152 KB raw; +73,728 per slot with A/B | computed | easy return to other firmware; bootloader BLE DFU | one cable flash; needs bench test |
| build-std (optimize_for_size) + panic=immediate-abort + location-detail=none + fmt-debug=none | **8,224** Tag, 7,808 XIAO | measured | nothing (a panic only restarts today) | unstable flags: pinned nightly or RUSTC_BOOTSTRAP, rust-src in CI; retest on boards |
| Move OTA meta and mailbox to 0xF0000 (today's copy layout) | 8,192 Tag, 4,096 XIAO | computed | mailbox content once, unless copied | low |
| Range test and power report out | 6,880 | measured | range test, power estimates | low |
| Spectrum sweep and recording out | 5,888 | measured | spectrum view and recording on that radio | low |
| Fast (GFSK) update out | 4,992 (sender side alone 800) | measured | fast update; the Tag could not be the pocket sender | low |
| Texts become codes translated by host/apps | 3,072-3,136 (144 strings) | measured | readable messages from the radio without a new client | PC web and Android must both change; more possible (estimate up to ~5 KB) |
| Use the already linked chacha20 as RNG instead of rand_chacha | ~2,000 (`generate_and_set` is 2,592) | estimate | nothing | security review needed |
| -Z inline-mir=yes **without** immediate-abort | 256 | measured | nothing | makes the immediate-abort build ~3 KB larger: do not combine |
| -Z trap-unreachable=no | 96 alone, 32 combined | measured | nothing | not worth it |

Combined (measured): compiler lever + trap-unreachable = 388,002; plus text codes = 384,866 (12,288 free over the
air instead of 1,024). Spectrum + range + fast update all out, normal compiler = 378,402.

Compiler parts: build-std alone 128, +optimize_for_size 640 in total, immediate-abort the rest.

**Tried, no gain or worse:** opt-level="s" (does not link, >35 KB over); target-cpu=cortex-m4 (>49 KB over); inline
threshold 5 (over), 12 (+2.4 KB), 25 (+4.3 KB), 6-10 identical; larger minimum jump table (+3.2 KB); machine
outliner, merge-functions, share-generics, unroll-threshold=0, linker -O2 (0). LTO and codegen-units=1 are already on.
`sha2` compact, compact AES, ICF and no precomputed Ed25519 tables are already in use.

Messaging, files and Bluetooth pairing were not considered for removal.

## 7. Recommendation

- **Both boards: option A (swap slots with embassy-boot), on the SoftDevice-free map (proposal 2).** One layout, one
  build per board, same update package and host flow, real rollback matching the ESP32 trial, and 74 KB of headroom.
  It costs one cable flash per radio, which is cheap now that only our own test radios exist.
- If a radio must be converted without touching it: proposal 1 over the air (compiler lever first on the Tag).
- WisMesh Tag: no external flash, so A (or B) is the only real choice.
- XIAO: QSPI (option D) is attractive for headroom later, but it makes the two boards differ. Not needed once the
  SoftDevice region is reclaimed.
- Do the compiler lever anyway.

## 8. Not established

- Nothing was run on hardware: no guard, no SoftDevice-free boot, no power-cut test.
- RAK's 0.4.3 bootloader source was not read; behaviour is inferred from upstream Adafruit tags around it.
- The XIAO's bootloader version (so also its UF2 upper limit).
- No Tag schematic: "no external flash" rests on RAK's statements about the RAK4630 module. A JEDEC ID read would
  settle it.
- Whether Bluetooth timing is unaffected with the guard moving the vector table (expected, not tried).
- Real swap time, and the size of the app-side changes for A/B.
- XIAO feature-removal savings (measured on the Tag only).
