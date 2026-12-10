# nRF52840 firmware slots A and B: working notes

Branch `nrf-ab`. Background: [nrf-rollback-and-size.md](nrf-rollback-and-size.md) ("proposal 2").
State: bench-tested 2026-12-10 on the XIAO nRF52840 and the WisMesh Tag, both now on this layout
with a release-key build of 0.9.20. Released as 0.9.21.

## Flash map (both boards, `maarse-nrfboot/src/lib.rs`)

| Address | Size | Content |
| --- | --- | --- |
| 0x00000 | 4 KB | MBR (never written) |
| 0x01000 | 4 KB | boot guard (`firmware/nrf-boot`, 3,200 bytes) |
| 0x02000 | 4 KB | swap state (embassy-boot) |
| 0x03000 | 115 pages (471,040 B) | slot A, the running app |
| 0x76000 | 116 pages | slot B, update and rollback copy |
| 0xEA000 | | mailbox and settings, unchanged |
| 0xF0000 | 4 KB | OTA meta (was 0xE9000) |
| 0xF1000 | 4 KB | boot log: which starts came up |
| 0xF4000 | | UF2 bootloader (never written) |

## Decisions

- Keeping a firmware is a single word write (state magic SWAP 0xF0 to BOOT 0xD0 only
  clears bits). embassy-boot's `mark_booted` erases the page; a power cut there would
  leave the kept firmware reported as rolled back.
- The guard starts the watchdog (60 s) before every app.
- 8 starts in a row without 10 s of running, outside a trial: the guard enters the UF2 drive.
  Without a computer the bootloader leaves the drive again, so a battery node keeps trying.
- Slot A without a plausible vector table: the guard enters the UF2 drive.
- An update image whose reset vector is not in the first page of slot A is refused.
- Status key 126 (`FIRMWARE_SLOTS`) = 2; the web flasher needs it for serial DFU.
- The web client got Keep / Go back for a direct update (it had none; ESP32 too).
  Android has no direct update path, so nothing to add there apart from the key name.

## Sizes (version 0.9.20, release public key)

| Board | App | Free in slot |
| --- | --- | --- |
| wismesh-tag | 389,632 B | 81,408 B |
| xiao-nrf52840 | 378,880 B | 92,160 B |

## Still to do by a person

1. Real power cuts (battery disconnected): about 1, 3, 8, 15 and 25 s after an install restart,
   some random ones, during the swap back, during Keep and during the first start after a cable
   flash. Forced resets cannot leave a flash operation half done; only the PC model covers that.
2. Switch off and on a few times; the Tag's button: power off and on.
3. Reconnect a paired phone, and one firmware update over Bluetooth (phone as node). Both
   boards were seen advertising; nothing was paired or connected.
4. The web flasher in a real browser: "Write to USB drive", "Flash over USB" and its refusals.
5. The way back to an older release (S140 restore), never run.

## Recovery

- Double press reset: UF2 drive (the bootloader is never written).
- Back to an older release: restore S140 with the Adafruit bootloader package for the
  board over serial DFU, then write the old UF2. An old UF2 alone does not boot.

## Tests on the PC

cargo test: maarse-core 264, maarse-host 336 (5 ignored), maarse-sim-wasm 46, maarse-uf2 3,
maarse-nrfboot 8, firmware/common 37. Web client syntax, UI features, phone parity,
i18n and docs checks pass. The Android app was not built or run in this round.

## Bench log (XIAO nRF52840 first, then the WisMesh Tag)

Nobody at the desk: no plug pulling, no reset button. Forced resets replace power cuts.

- Start: the XIAO runs release 0.9.19 (old layout). State saved.
- Bootloader on this XIAO: UF2 0.6.1, S140 7.3.0. Way into the drive (1200 baud touch) and out (copy 0.9.19) proven: back after 63 s. CURRENT.UF2 backup covers 0x1000-0xEA000 (SoftDevice and app, not settings).
- Bootloader 0.6.1 source read: without SoftDevice it starts at 0x1000; an invalid app leaves the drive up; UF2 DFU waits while USB is connected.
- Next: bench-only guard (always watchdog, fall back to the UF2 drive after 12 boots without 45 s uptime, forced resets inside the swap) and bench app, both uncommitted.
- SWITCH done with flash-nrf.py (bench build 0.9.20, test key): USB back after 63 s, status key 126 = 2, address, name, radio settings, administrators, regions, BLE code and name, sharing and site identical.
- USB update 0.9.20 -> 0.9.21 with 30 forced resets inside the swap: back 57 s after the command, on trial (898 s left), all 30 cuts happened. (Transfer by script, 240-byte chunks, 394 s.)
- Go back: back after 58 s on 0.9.20, state rolled back (30 cuts inside the swap back). Data identical.
- Restart during the trial (through the bootloader): rolled back to 0.9.20, 30 cuts.
- Keep: stays on 0.9.21 after a restart, data identical.
- Update that hangs before USB (0.9.22): watchdog restart, rolled back to 0.9.21, no help needed.
- Update that panics at start (0.9.23): rolled back to 0.9.21.
- No answer for 15 minutes: rolled back to 0.9.21 by itself.
- Serial DFU (adafruit-nrfutil, same package as the web flasher, bootloader port 2886:0045) of the release-guard test-key build 0.9.20: boots.
- Update d (0.9.21) after the serial DFU, release guard: back in 34 s on trial, then kept. So serial DFU stores no app checksum that the swap could break.
- Update that stalls 90 s before starting its own watchdog, release guard: the guard watchdog restarted it and it was rolled back to 0.9.21.
- Update from a temporary maarse-host on USB (0.9.21 -> 0.9.24): sent in 16 s, running 37 s after the last data, confirmed by the host by itself.
- Fast GFSK update from the Heltec (released firmware, only sending) to the XIAO (0.9.24 -> 0.9.25): 43 s on the air (43 frames resent), 92 s to the new firmware kept. The Heltec was restarted afterwards (it had been a modem).
- Added to the release guard: watchdog before every app, and after 8 starts that did not run 10 s it stops at the UF2 drive (boot log at 0xF1000). Proven on the XIAO with an app that stalls before its watchdog, flashed by cable: the drive appeared after 8 min 7 s by itself; a good UF2 then booted.
- Both nRF boards share the USB serial "MAARSE", so serial port numbers move between them; scripts find the board by node address.
- Tag bootloader UF2 0.4.3 (RAK): its source is not public; Adafruit 0.4.1 source behaves like 0.6.1 (starts at 0x1000 without SoftDevice, invalid app stays on the drive, UF2 stores no CRC, feeds a running watchdog). Tag on 0.9.19: 1200 baud touch into the drive, CURRENT.UF2 saved, 0.9.19 written back, data identical.
- New guard: update and Go back work; 6 cable restarts in a row never reached the drive, so a firmware that comes up is counted as up.
- XIAO final: release-key 0.9.20 written by cable, data identical to before the switch, advertises over Bluetooth.
- TAG SWITCHED with flash-nrf.py (test-key 0.9.20): back in 58 s, key 126 = 2, data identical.
- Tag: USB update to test 0.9.21 -> trial -> Go back (35 s, rolled back); update again -> Keep.

## Bench: end state

- XIAO and Tag: two-slot layout, release-key 0.9.20, name, radio settings, administrators,
  regions, Bluetooth code and sharing as before. The Tag's frequency was left changed by a test
  script that was cut off, and was set back.
- Heltec: unchanged (0.9.19), only restarted.
- LoRa between the switched XIAO and Tag: 12 messages sent and confirmed, both directions.
- A release made from this branch must be 0.9.21 or newer to update these two over the air.
