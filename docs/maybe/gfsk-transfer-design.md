# Fast firmware update over GFSK: transfer design

Status: 2026-12-09. Goal set by the user: at most 1 minute on the air.
Radio link measured in `gfsk-stage0-notes.md`. The protocol below is not built.

## What goes over the air

The **whole image**, always (the user's decision: we cannot count on having
the image the node runs, so no delta updates). It is compressed with deflate in
independent 16 KB blocks on ESP32, so blocks can arrive in any order and are
unpacked straight into the inactive slot. nRF52840 images go uncompressed
(little flash to spare for a decoder).

Heltec V4 image 1,325 KB, measured compression: deflate 16 KB blocks 877 KB
(66 %), 4 KB blocks 69 %; LZMA 32 KB blocks 805 KB (60 %), not worth a second
decoder.

| Radio rate | Heltec V4 (877 KB) | XIAO nRF52840 (366 KB) |
|---|---|---|
| 100 kbps (~10.8 KB/s) | ~81 s | ~34 s |
| 150 kbps (~15.5 KB/s) | **~57 s** | ~24 s |
| 200 kbps (~20 KB/s) | ~44 s | ~18 s |

Times are calculated from the stage 0 transmit rates, without retransmissions.
So 150 kbps is the least that meets the goal, with little margin: packet loss
must be near zero. 200 kbps (Fdev 25 kHz, ~250 kHz wide) fills the whole
869.4-869.65 MHz band and needs a spectrum check before it is used.

## Roles

Phone or PC -> (USB/Bluetooth) -> sender radio -> (GFSK) -> target.
The sender radio takes the blocks from the host as fast as the link allows and
must not make the air wait: an ESP32 sender can hold the whole packed update
first; an nRF sender streams with a buffer.

## Session

1. Over the normal mesh (admin-authenticated `Remote`, or locally): target gets
   the signed manifest, a random session id and the radio profile. It checks
   signature, board and version.
2. Target erases the staging area **before** the radio switches: a flash erase
   stops the CPU, and packets would be lost.
3. Both switch to GFSK. Without a valid frame for 10 s, or after 3 minutes,
   both go back to LoRa. Received blocks are kept for the next attempt.
4. Block by block (`maarse-core/src/fastota.rs`, built and tested): the sender
   sends a block's fragments back to back, then polls. The target answers with
   the block it wants and the missing fragments; only those are sent again. It
   writes a finished block before it answers, so no packet arrives while the
   CPU is stopped by the flash write.
5. Target verifies SHA-256 of the whole image, goes back to LoRa, installs, and
   runs on trial (ESP32; `OtaConfirm` as today).

Frame (GFSK payload, at most 255 bytes, radio CRC on): data = type, session id,
block number, fragment number, block length, up to 244 bytes.

## Security

The image is trusted only through the signed manifest and its SHA-256, as for
every other update. Starting a session needs the same authorisation as an
update over the mesh. A foreign GFSK frame can at most spoil a block, which the
final check catches.

## Radio

200 kbps, Fdev 25 kHz, preamble >= 64 bit, 869.525 MHz, low power. Loss under
10 % is good enough (the user, 2026-12-09). Open: loss and RX bandwidth at
200 kbps (being measured).

**Rules.** ERC Recommendation 70-03 lists 869.4-869.65 MHz with 500 mW e.r.p.,
duty cycle at most 10 % (360 s of sending per hour), and allows the whole band
as one channel for high-speed data; no bit rate limit. The editions found were
older ones; check the current edition and EN 300 220 before a release.

**Bandwidth (simulated, not measured on a spectrum analyser):** GFSK BT 0.5.

| Setting | 99 % bandwidth | Power outside the 250 kHz band |
|---|---|---|
| 150 kbps, Fdev 37.5 kHz | 155 kHz | -32 dB |
| 200 kbps, Fdev 50 kHz | 206 kHz | -29 dB |
| 200 kbps, Fdev 25 kHz | 151 kHz | -34 dB |
| 200 kbps, Fdev 20 kHz | 133 kHz | -36 dB |

Crystal error (a few kHz) is not included; there is about 45 kHz to spare on
each side.

## Inspiration: GDFU (MeshCore Portugal)

Read 2026-12-09 (blog.meshcore.io/2026/12/09/gdfu-intro and the bootloader's
protocol document). Same shape: phone, proxy radio, GFSK at 80 kbps to the
repeater. We differ where it matters for time and safety: they send the image
uncompressed at 80 kbps with one acknowledgement per 192-byte frame, with no
rollback and no signature check. No code is taken from their projects.
