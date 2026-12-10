# Fast update over GFSK: build notes (batch 1: firmware, protocol, host)

Design: gfsk-transfer-design.md. Radio settings: end of gfsk-stage0-notes.md (200 kbps, Fdev 20 kHz,
RXBW 234.3 kHz, ramp 40 us, 869.525 MHz). Branch fw-trial, uncommitted.

## Done

- maarse-core: fastota.rs (profiles, airtime estimate, session loops `receive`/`send`), inflate.rs
  (own small deflate decoder, no heap), companion commands 0x4b/0x4c/0x4d and event 0xc5.
- maarse-crypto: `Receiver::erase_ahead`.
- firmware/common: fastradio.rs (GFSK, raw SX126x), ota/fast.rs (node side), radio.rs/node.rs wiring;
  esp and nrf ota.rs give the buffers (ESP: heap, kept; nRF: static).
- maarse-host: fwupdate/fast.rs + POST /api/firmware/fast, tests in fwupdate/fast/tests.rs.
- Deviation from the design: ESP blocks are 8 KB, not 16 KB (RAM).
- Unit tests pass (core, firmware/common 37, host fwupdate 14). All four boards build.

## Sizes (release key, 0.9.18)

| board | image before -> after | spare | static RAM |
|---|---|---|---|
| heltec-v4 | 1,327,952 -> 1,362,560 | 2 MB slot | main stack 61,488 -> 59,912 |
| xiao-nrf52840 | 368,168 -> 385,472 | 11.8 KB of 397,312 | +17.8 KB (buffers 16.5 KB) |
| wismesh-tag | 378,536 -> 396,088 | **1.2 KB** of 397,312 | +17.8 KB |

## How to rerun

    cargo test -p maarse-core --lib; cargo test -p maarse-host --lib fwupdate
    (cd firmware/common && cargo test)
    scripts/build-firmware.ps1 <board>   (MAARSE_RELEASE_PUBKEY, MAARSE_FW_VERSION=0.9.18)

## Hardware results (2026-12-10, bench, 2 dBm, profile 0)

| run | sender -> target | sent | session | repeats |
|---|---|---|---|---|
| full | XIAO -> Heltec (0.9.18 -> 0.9.19) | 916 KB | 69 s | 94 of 3927 frames |
| full | XIAO -> Heltec (-> 0.9.20, sender poll wait 150 ms) | 916 KB | 68 s | 166 of 3999 |
| stopped, resumed | XIAO -> Heltec (-> 0.9.21) | 569 KB left | 44 s | 146 of 2525 |
| full | Heltec -> XIAO (0.9.18 -> 0.9.19) | 386 KB | 28 s | 29 of 1630 |

- Trial confirmed by the host on the Heltec; the XIAO installed and came back.
- Refusals seen on hardware: bad signature, wrong board, duty cycle (8 MB asked).
- Timeout back to LoRa after 10 s seen on both; channel messages pass both ways afterwards
  (one message in 8 runs was also lost with no session: lab noise).
- Heltec as target: erase 9 s before the switch; free stack never below 8,232 B (stat 87),
  free heap 19 KB after the buffers were taken (36 KB before).
- Goal "at most 1 minute": about 43 s of the Heltec session is GFSK air time, the session is 68 s.
  The rest is the nRF sender's 1 MHz SPI (about 9 s) and per-block turnaround (flash write,
  unpacking, poll). Options, not done: 8 MHz SPI on the nRF during a session, ESP32 as sender,
  16 KB blocks (needs more RAM).

## How to rerun on hardware

Tools in fw-trial-tools/: fastota_run.py (TCP bridge for the second radio, upload, update),
fastota_probe.py (one radio: state, start without sender, stats), fastota_loracheck.py.
Target built with the test key (fw-trial-e2e-notes.md); images signed with MAARSE_SIGN_KEY.
host.log line "[fw] fast: ..." gives bytes, frames and seconds.

## Left

- UI (web, server, Android): batch 2. The API is POST /api/firmware/fast; docs/GUIDE.md not written.
- Remote path (FastOtaStart over `Remote`, delayed FAST_READY reply, await over the mesh):
  built, never run on hardware or in a test.
- Not tested on hardware: XIAO ESP32-S3, WisMesh Tag, profile 1, the 20 m link, Bluetooth host
  link, refusal during a trial, higher TX power.
- Wi-Fi modem links do not carry the new commands.
- WisMesh Tag has only 1.2 KB of app flash left.

## End state (2026-12-10 01:05)

COM6 (Heltec) and COM7 (XIAO) run this tree with the release key (b48635bf...), 0.9.18, IDLE.
COM12 and the remote XIAO were not flashed here. Dev host and bridge stopped; service "Maarse" untouched.
All tests pass: core 270, crypto 94, host 333, firmware/common 37. Nothing committed.
