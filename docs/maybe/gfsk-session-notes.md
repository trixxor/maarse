# Fast update over GFSK: build notes (batch 1: firmware, protocol, host)

## Board over the mesh

Decided (firmware): `Remote` + `OtaStatus` to a node now gets TWO `RemoteReply` frames: `OtaState` (0x9a; `current` =
running version) and `OtaInfo` (0x9b; board u16 LE), any order. No host or API change: the host already passes both on
as `RemoteReply` (web client decodes 0x9b as `{type:"board"}`). Older firmware sends only `OtaState`. Spec updated.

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

# Speed and hardening round (2026-12-10, second session)

Note: another agent edits maarse-host/src/fwupdate*.rs at the same time (job fields, reason codes);
only small targeted edits were made there.

## Step 1: where the time went (XIAO -> Heltec, 916 KB, baseline 8ed9701 plus timers)
- Before the switch: check and erase 9.2 s.
- Air window 67.9 s: GFSK air 41.8 s; nRF SPI/TX overhead 12.5 s (3 ms per frame at 1 MHz);
  waiting for poll answers 13.2 s (receiver busy: unpack + flash write 53 ms per block, 21 poll
  timeouts, the last block 2.2 s for the SHA-256 over the image). Waiting for the host: 0.2 s.
- After: receiver lingered 3 s, install delay 2 s, then SHA-256 again before install.
- Test setup: scratchpad f2/ (b.sh builds with the test key, start.sh bridges both radios).
- nRF radio SPI raised to 8 MHz always (firmware/nrf/src/main.rs).

## Step 1b / 2: first changes
- With only SPI at 8 MHz: air window 61.1 s (SPI/TX overhead 4.3 s). Receiver: unpack 6.2 s,
  flash write 2.5 s, final SHA-256 2.2 s.
- Host bug found and fixed (fwupdate.rs, await_restart): when a modem link (TCP/Bluetooth) was set up
  anew under the same number, the waiting channel was gone and the job looped on OtaStatus for the
  whole 16 minutes, shown as "Testing the new firmware".
- Changes: faster Huffman decode in inflate.rs, opt-level 3 for maarse-core and sha2 on ESP, 64 KB
  erase on ESP (Staging::erase_blocks), receiver linger 3 s -> 1 s, poll wait 150 -> 60 ms.
- inflate.rs review: no panic, out-of-bounds or endless loop found (every loop step consumes input
  or output space; all indexes checked). Lenient only: incomplete Huffman codes and trailing bytes
  are accepted (the length check and the signed SHA-256 catch wrong data). New tests: 1500 random
  round trips with truncation, 300 mixed stored/coded streams, 3000 damaged and 20000 noise inputs,
  compared with miniz_oxide.
- Runs with the first changes: erase 9.2 -> 3.5 s. A poll wait of 60-100 ms gave more repeats
  (315-337 frames against 133-177) and many poll timeouts, so it is back at 150 ms.
- opt-level 3 for maarse-core made the image 31 KB larger; only sha2 keeps it (the faster decode
  loop in inflate.rs stays). The 2.2 s SHA-256 at the end did not get much faster.
- Test scripts: stop.sh must never `kill 0`.
- Found: the poll followed the last fragment after ~0.3 ms (8 MHz SPI) and was over before the ESP
  had read that fragment: 24 % of polls unanswered. Added a 2 ms pause before the poll (fastota.rs).
- Second host bug (also hits the normal update): every GET /api/firmware asks the radios, those
  answers queued in await_restart's channel, which reads one per 2 s, so "Testing the new firmware"
  lasted minutes behind stale answers. The channel is now emptied before each question.
- Without maarse-core opt-level 3: unpack 3.3 s (was 6.2 s), so the decode loop did the work.

## Result with the pause (XIAO -> Heltec, 919 KB wire, 2026-12-10 07:09)
Air window 56.5 s (was 67.9), 138 repeats of 3986 frames, ready (check + erase) 3.5 s (was 9.2),
new firmware running 4.5 s after the last data (was ~13): about 65 s from the button (was ~90),
69 s until trial kept. Remaining in the window: 42 s air, 4.3 s sender SPI/TX, 8 s receiver
unpack 3.3 / write 2.5 / final SHA-256 2.1, ~2.7 s lost polls. Temporary timers now removed.
Not done (would give a few seconds): write flash while the next block arrives; hardware SHA.

## New priorities (reliability, link margin, footprint) - steps done
- Compression removed: one path, 4 KB blocks as they are, for every board. inflate.rs deleted (it had
  been reviewed and fuzzed clean first). Session buffers 16.5 KB -> 8 KB (Heltec heap, nRF static RAM).
  Release 0.9.18 sizes: Tag 396,288 of 397,312 (1 KB spare), XIAO nRF 385,536, Heltec 1,362,752.
- Profile 1 is now 100 kbps / Fdev 25 kHz / RXBW 187.2 kHz (was 150 kbps). Session limit 5 min.
- `Remote` + `OtaStatus` -> OtaState + OtaInfo, tested XIAO -> Heltec over LoRa. Non-admin refused for
  OtaStatus and FastOtaStart. Fixed: a firmware node refused to forward `FastOtaStart` via `Remote`
  (missing from its list; host and spec had it).
- Fixed: a stale staging record (after a USB flash) made the first FastOtaStart fail with "SHA-256 does
  not match"; the node now begins again by itself.
- Bench Heltec -> XIAO, 385 KB uncompressed, 200 kbps: 24.7 s, 0 repeats in 1601 frames.
- 20 m runs: scratchpad f2/mesh/link.py + cmp.sh (sender COM7, target remote XIAO, no install).
- 20 m (XIAO -> remote XIAO, 385 KB, one run each unless said; this day the link was much worse than
  in stage 0): 200 kbps 14 dBm 34-54 s (23-43 % resent), 100 kbps 14 dBm 95 s (31 %); 8 dBm and 2 dBm:
  200 kbps got nowhere, 100 kbps crawled at 2 dBm; -4 dBm nothing. Every failed session ended with
  both radios back on LoRa, and the next start continued from the blocks already written.
- DECIDED: profile 0 (default) = 100 kbps, profile 1 = 200 kbps. No automatic fallback.

## Per-block CRC-32 (found on hardware)
Without compression nothing checked a single block: one 200 kbps run to the Heltec ended in a wrong
image hash after 332 of 333 blocks. Likely cause (not proven): a fragment overwritten in the radio's
256 byte buffer before the ESP read it. Every block now carries a CRC-32 (4100 bytes, still 17
fragments); the target asks again for a bad one.

## Final numbers (bench 2 dBm unless said)
| run | window | to new firmware running |
|---|---|---|
| before: XIAO -> Heltec, compressed, 200 kbps | 68 s | ~90 s |
| best compressed: same, 200 kbps | 56.5 s | ~65 s |
| FINAL XIAO -> Heltec 1.36 MB, 100 kbps (default) | 137 s, 124 of 5781 resent | ~150 s (estimate) |
| FINAL XIAO -> Heltec, 200 kbps (profile 1) | 79 s | ~90 s (estimate) |
| FINAL Heltec -> XIAO 386 KB, 100 kbps, real host | 43 s, 4 of 1606 | 74 s |

Duty cycle (360 s of sending per hour): at 100 kbps 2 Heltec or about 8 nRF updates an hour; at
200 kbps about 5 Heltec.
Compression decision: with it a Heltec update was 23 s shorter at 200 kbps (56.5 vs 79 s) and free heap
~19 KB; without it free heap 27.8 KB (min 24.4), free stack 8,232 B, nRF static buffers 16.5 -> 8.2 KB,
own inflate gone; flash about unchanged (Heltec 1,363,104; Tag 396,288 of 397,312 = 1 KB spare;
XIAO nRF 385,792).

## Tested on hardware this round
Trial refusal, Go back, resume (stopped at block 41 of 95, continued), timeout back to LoRa, Remote
OtaStatus / FastOtaStart as admin and as stranger, 20 m, host-driven Heltec -> XIAO.
Not tested: a whole mesh-administrator update from the host or a screen (only the start command over the
mesh; the staging record of a stale attempt answered "SHA-256 does not match" and that retry fix was not
re-run over the mesh), XIAO ESP32-S3, Tag as target, Bluetooth host link, the host-driven Heltec update
with the final CRC build.
Seen once: after a Heltec restarted into new firmware while a test script held its USB port open, USB
did not answer until `espflash reset` (the node ran fine over LoRa). The host reopens the port in that
case; with the port closed during the restart it did not happen.
docs/GUIDE.md (~line 608) still gives the old times and says the mesh start was never tried.

## End state (2026-12-10)
Heltec COM6, XIAO COM7, Tag COM12 and the remote XIAO: this tree, release key b48635bf, 0.9.18, IDLE,
no administrators. LoRa checked on COM6 and COM12 from COM7 (8 MHz SPI). Dev host and bridges stopped,
service "Maarse" untouched. Nothing committed.
