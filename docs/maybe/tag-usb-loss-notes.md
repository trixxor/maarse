# WisMesh Tag USB loss and direct fox hunt probe (working notes, 11 Dec 2026)

## Job 1: USB packets lost from computer to Tag

### Reproduction (released 0.9.22)

- Plain streaming (large writes, one write per frame, or mixed with status requests): 0 bytes lost in
  more than 4 MB on the Tag and 2 MB on the XIAO.
- Bursts of 17 ignored `FastOtaBlock` frames, then `GetName` (so the radio sends while it receives):
  the Tag lost exactly 64 bytes (one USB packet) now and then; 30 rounds of 226 KB, results below.

### Suspect

`embassy-nrf` 0.11.0, `usb/mod.rs`, `read_dma`: after the EasyDMA of an OUT packet it writes
`SIZE.EPOUT`. On a bulk endpoint the nRF52840 already accepts the next packet when the DMA ends
(TinyUSB: "nRF auto accept next Bulk/Interrupt OUT packet"; the write "releases the buffer for nRF to
ACK the next packet"). A second release after the next packet has arrived lets the packet after it
overwrite the unread one. The window opens when an interrupt (Bluetooth, GPS UART, USB, timer) lands
between the end of the DMA and the write.

### Tests of the mechanism

(No proof yet that the patch fixes the loss: see "Results 11 Dec" below.)

## Job 2: direct probe (TraceRoute via 3)

Done: core `send_trace_direct` + test, firmware, host (`probe_direct`, `Only::LocalRadio`) + test, web client,
Android, JS tests. Commit 9f6597a.

## Results 11 Dec (branch fw-usb-direct-probe)

Scripts were kept outside the repo; the logic is: write 17 `FastOtaBlock` frames (session 9, which does not
exist, 232 data bytes) followed by `GetName` (0x25, reply 0xa4); a missing reply means a lost USB packet.
- Variant A (wait for each reply): 30 rounds x 54 bursts, 6.7 MB. Variant B (bursts written back to back, replies
  counted per round): 30 x 54, 6.7 MB. Variant C: B while another radio sent a trace probe every 0.4 s over LoRa.
- Patched Tag build (dev key, COM7): 0 lost in A, B and C (1620/1620 replies each time).
- Baseline on the Tag firmware that was on the board before (A and B, and C with 40 s of load): also 0 lost.
  The loss from the released 0.9.22 was therefore NOT reproduced on this setup, so these runs show no
  regression but do not prove the fix. The earlier reproduction needs something extra (not found).
- USB firmware update of the Tag without the 2 ms pause (host built from this branch, test signing key,
  0.9.90 -> 0.9.91, 391,168 bytes): sent in full, restarted, trial confirmed, "kept". One run.
- Direct probe over LoRa (XIAO asks, via 3): Tag answered 6/6, Heltec 6/6, an unknown address 0/6. The Heltec
  (in reach of both) showed no forwarding counters rising. Not passed on is proven by the router test
  `a_direct_probe_ignores_the_known_route_and_is_never_passed_on`, not by a real relay layout.

## How to rerun
Build: `LIBCLANG_PATH="C:/Program Files/LLVM/bin" bash scripts/build-firmware.sh wismesh-tag`; flash
`python scripts/flash-nrf.py COM7 dist/maarse-wismesh-tag.uf2`. For update tests build with
`MAARSE_RELEASE_PUBKEY=<test key>` and `MAARSE_FW_VERSION`, sign with `MAARSE_SIGN_KEY`, run a host on a spare
port with `--serial COM7`, upload manifest + bin to `/api/firmware/upload`, POST `/api/firmware/update`.
