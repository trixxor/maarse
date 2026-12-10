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

## Bench plan (not run)

XIAO first, on the desk (hands on reset and power); the Tag only after the XIAO passes.
Bench builds are signed with a test key (build with its public key), two versions: 0.9.20 and 0.9.21.
Disconnect any battery for the power-cut tests.

0. Preparation, per board: note INFO_UF2.TXT (bootloader 0.4.1+), address, name, radio settings,
   administrators, contacts, Bluetooth code, waiting mail. Copy CURRENT.UF2 off the drive and keep
   it private (it may hold the identity key; its range is not verified). Download the Adafruit
   bootloader + S140 package for the board. On the Tag, prove a way into the drive that does not
   need a running app (double reset); if there is none, do not switch the Tag yet.
1. Old board: web flasher "Flash over USB" with the new file must refuse.
2. Switch: `python scripts/flash-nrf.py dist/maarse-<board>.uf2`. Check status key 126 = 2 and
   everything noted in step 0. Power cycle five times. Reconnect a paired phone.
3. USB update from the host to 0.9.21: trial, confirmed by itself, still 0.9.21 after a power cycle.
4. Rollback, each from 0.9.20 with state "rolled back" afterwards: Go back; reset during the trial;
   no answer for 15 minutes (direct update from the web client); a test build that hangs
   (watchdog, 60 s); a test build that panics at start.
5. Power cuts: unplug about 1, 3, 8, 15, 25 s after the install restart, then 15 random times, also
   during the swap back, during Keep and during the first start after a cable flash. Every time the
   board must come up as the new firmware on trial or the old one, with its data.
6. Serial DFU on a switched board ("Start bootloader", "Flash over USB"), then an update from the
   host and two power cycles. If the drive appears instead of the app, the bootloader stored a CRC:
   serial DFU must then be removed for nRF52840.
7. Bluetooth update from the host and from the phone as node; fast (GFSK) update to the nRF board.
8. `flash-nrf.py` with an old release file on the switched board must refuse.
9. Way back, once: S140 package by serial DFU
   (`adafruit-nrfutil dfu serial --package <zip> -p COMx -b 115200 --singlebank --touch 1200`),
   then the old UF2; check the data; switch again.

Recovery at any step: double press reset, copy a good UF2 to the drive.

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
