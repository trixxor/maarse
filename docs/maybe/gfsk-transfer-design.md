# Fast firmware update over GFSK: transfer design

Status: 2026-12-09. Goal set by the user: at most 1 minute on the air.
Built so far: the packed block format (`maarse-crypto/src/delta.rs`, tested).
Radio link measured in `gfsk-stage0-notes.md`. The protocol below is not built.

## What goes over the air

Only the difference from the firmware the node already runs, in independent
4 KB blocks. Measured, v0.9.15 -> main 7325136:

| Board | Image | Sent | Time at 100 kbps (~10 KB/s, calculated) |
|---|---|---|---|
| Heltec V4 | 1,323 KB | 209 KB (15 %) | ~21 s |
| XIAO nRF52840 | 366 KB | 94 KB (25 %) | ~9 s |

If the sender does not have the image the node runs (unknown own build), the
whole image goes: Heltec ~2 min at 100 kbps, over the goal; nRF ~35 s.

## Roles

Phone or PC -> (USB/Bluetooth) -> sender radio -> (GFSK) -> target.
The sender radio takes the blocks from the host as fast as the link allows and
must not make the air wait: an ESP32 sender can hold the whole packed update
first; an nRF sender streams with a buffer.

## Session

1. Over the normal mesh (admin-authenticated `Remote`, or locally): target gets
   the signed manifest, a random session id and the radio profile. It checks
   signature, board and version, and answers with the SHA-256 of its running
   image so the sender can pick the old image (or send the whole new one).
2. Target erases the staging area **before** the radio switches: a flash erase
   stops the CPU, and packets would be lost.
3. Both switch to GFSK. Without a valid frame for 10 s, or after 3 minutes,
   both go back to LoRa. Received blocks are kept for the next attempt.
4. Sender sends the fragments of a few blocks back to back, then polls. Target
   unpacks and writes finished blocks, then answers with what is missing; only
   that is sent again. No per-packet acknowledgements, no strict order.
5. Target verifies SHA-256 of the whole image, goes back to LoRa, installs, and
   runs on trial (ESP32; `OtaConfirm` as today).

Frame (GFSK payload, at most 255 bytes, radio CRC on): type, session id,
block number, fragment number, fragment count, data.

## Security

The image is trusted only through the signed manifest and its SHA-256, as for
every other update. Starting a session needs the same authorisation as an
update over the mesh. A foreign GFSK frame can at most spoil a block, which the
final check catches.

## Radio

100 kbps, Fdev 25 kHz, RX bandwidth 187.2 kHz, preamble >= 64 bit, 869.525 MHz,
low power. Open: the unexplained packet loss, a spectrum check, and whether
150 kbps still fits the band.

## Inspiration: GDFU (MeshCore Portugal)

Read 2026-12-09 (blog.meshcore.io/2026/12/09/gdfu-intro and the bootloader's
protocol document). Same shape: phone, proxy radio, GFSK at 80 kbps to the
repeater. We differ where it matters for time and safety: they send the whole
image with one acknowledgement per 192-byte frame, no rollback and no
signature check. No code is taken from their projects.
