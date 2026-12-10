# nRF52840 firmware slots A and B: working notes

Branch `nrf-ab`. Background: [nrf-rollback-and-size.md](nrf-rollback-and-size.md) ("proposal 2").
State: built and tested on a PC only. **Nothing has been run on hardware.**

## Flash map (both boards, `maarse-nrfboot/src/lib.rs`)

| Address | Size | Content |
| --- | --- | --- |
| 0x00000 | 4 KB | MBR (never written) |
| 0x01000 | 4 KB | boot guard (`firmware/nrf-boot`, 2,968 bytes) |
| 0x02000 | 4 KB | swap state (embassy-boot) |
| 0x03000 | 115 pages (471,040 B) | slot A, the running app |
| 0x76000 | 116 pages | slot B, update and rollback copy |
| 0xEA000 | | mailbox and settings, unchanged |
| 0xF0000 | 4 KB | OTA meta (was 0xE9000) |
| 0xF4000 | | UF2 bootloader (never written) |

## Decisions

- Keeping a firmware is a single word write (state magic SWAP 0xF0 to BOOT 0xD0 only
  clears bits). embassy-boot's `mark_booted` erases the page; a power cut there would
  leave the kept firmware reported as rolled back.
- The guard starts the watchdog (60 s) only for a trial.
- Slot A without a plausible vector table: the guard enters the UF2 drive.
- An update image whose reset vector is not in the first page of slot A is refused.
- Status key 126 (`FIRMWARE_SLOTS`) = 2; the web flasher needs it for serial DFU.
- The web client got Keep / Go back for a direct update (it had none; ESP32 too).
  Android has no direct update path, so nothing to add there apart from the key name.

## Sizes (version 0.9.20, release public key)

| Board | App | Free in slot |
| --- | --- | --- |
| wismesh-tag | 389,376 B | 81,664 B |
| xiao-nrf52840 | 378,624 B | 92,416 B |

## Not verified (bench)

1. RAK UF2 bootloader (source not read): starts the app at 0x1000 without SoftDevice and
   writes UF2 blocks from 0x1000.
2. Serial DFU must leave the bootloader's stored app CRC at 0. If it stores a CRC, the
   first swap makes the bootloader refuse the app (UF2 drive appears).
3. A way into the UF2 drive on the Tag without a running app.
4. Everything in the bench plan: switch, data kept, trial, keep, reject, deadline, hang,
   power cuts, USB / BLE / fast updates.

## Recovery

- Double press reset: UF2 drive (the bootloader is never written).
- Back to an older release: restore S140 with the Adafruit bootloader package for the
  board over serial DFU, then write the old UF2. An old UF2 alone does not boot.

## Tests on the PC

cargo test: maarse-core 264, maarse-host 336 (5 ignored), maarse-sim-wasm 46, maarse-uf2 3,
maarse-nrfboot 8, firmware/common 37. Web client syntax, UI features, phone parity,
i18n and docs checks pass. The Android app was not built or run in this round.
