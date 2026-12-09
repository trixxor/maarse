# fw-trial end to end with the real Rust host (Heltec V4, COM6) - 2026-12-09

## Setup (how to rerun)
- Test key (throwaway): scratchpad/ft/test.key, public key dfddcbf65d3703dc6d8856ccb1175fe2b4f6d90e8767a870f0ec3b5cf352d062.
- Radio build with the test key (version 0.9.18), flashed to COM6 (Git Bash, one command so the env stays):
  `MAARSE_RELEASE_PUBKEY=<pub> MAARSE_FW_VERSION=0.9.18 MAARSE_SIGN_KEY=<test.key path> powershell -NoProfile -File scripts/build-firmware.ps1 heltec-v4 -Flash -Port COM6`
  (run powershell through Git Bash with the output redirected to a file: PowerShell 5.1 turns cargo's stderr into errors).
- Signed OTA images 0.9.19 and 0.9.20: same command without -Flash and with MAARSE_FW_VERSION set; copy dist/maarse-heltec-v4-ota.{bin,manifest}.
- Host firmware folder: `<data>/firmware/local/` holds `<name>.manifest` and `<sha256 hex>.bin`.
  The host picks the newest manifest for the board, so for run 1 the 0.9.20 manifest was moved away.
- Dev host (own data dir and ports; the service "Maarse" keeps running untouched; host built WITHOUT a release key, so the node decides on the signature):
  `maarse-host --data <dir> --http 127.0.0.1:18080 --listen 127.0.0.1:18081 --serial COM6 --no-browser --no-lan-announce --no-observe`
- API: GET /api/firmware, POST /api/firmware/update {"id":1,"source":"local"}, POST /api/firmware/confirm {"id":1,"keep":false}.

## Step 1 build checks
(see below, filled in as I go)

## Step 3 first run (0.9.18 -> 0.9.19)
BUG FOUND AND FIXED: the first attempts failed at once with "The connection to the device was lost." Host log:
`[modem] usb-modem: write error: ... (os error 121)`. The serial port was opened with a 10 ms timeout that also
applies to writes on Windows. When the first window of 8 chunks was written the radio was erasing a flash sector
and did not drain USB for a moment, so the write timed out and the link was dropped (the radio stayed in RECEIVING).
Fix: maarse-host/src/links.rs, `SerialPortIo` wrapper: 10 ms read timeout, 2 s write timeout.

Run after the fix (host started fresh, radio reset once with espflash reset first because it had been left half-way):
- push 1326128 bytes in about 27 s = ~48 KB/s (progress: 6 s 404 KB, 12 s 732 KB, 19 s 1060 KB, 25 s 1326 KB).
- radio restarted, host saw TRIAL (trial_left 899) about 5 s after the last chunk, auto keep, IDLE on 0.9.19 about 13 s after the last chunk.
- Job text: "The new firmware works and is kept." Radio reports 0.9.19, IDLE, not trial.
- The serial link never went down (no "link down" in the host log): the ESP32-S3 USB serial keeps the COM port across the radio's restart, so the host does not reopen the port.
- Serial-reset question: opening and closing the port by the host does NOT reset the radio. Uptime (stats key 1) via tools/stack_probe.py went 132 s -> 158 s over 27 s while the host was started (20 s) and stopped in between.

## Step 4 second run (0.9.19 -> 0.9.20, Go back during the trial)
Script: scratchpad/goback.py (starts the update, polls /api/firmware every 0.15 s, posts /api/firmware/confirm {id, keep:false} as soon as the device reports trial).
- push 28.3 s (1326128 bytes, ~47 KB/s); radio restart; TRIAL seen 7 s after the last chunk; Go back posted the same moment (trial_left 896).
- Radio went back: 0.9.19 with state ROLLED_BACK (7); the auto keep did NOT win (GO_BACK stops it).
- Job ended "Went back to the previous firmware, as you asked." 21 s after Go back was posted (the radio resets, the USB serial re-enumerates, the host reconnects by itself: host log shows one "write error ... os error 121 / link down / link up" at the radio's own reset, that is the port vanishing, expected).
- In this run the link did go down around the install restart (device list empty for ~3 s), in run 1 it did not; the host copes with both.

## Other checks
- Build checks all OK: heltec-v4, xiao-esp32s3, xiao-nrf52840, wismesh-tag (scripts/build-firmware.ps1). `cargo test -p maarse-host fwupdate` 9 pass, `--lib links` 12 pass.
- tools/stack_probe.py on the Heltec build: key 87 (free stack) 9904 B, key 88/89 (free heap) ~36 KB while idle with a host (73 KB right after boot).
- After the Go back run an `espflash reset` left the radio on 0.9.19, state ROLLED_BACK (as in fw-trial-notes).

## End state
Heltec COM6 reflashed with the real release key (b48635bf...3203), MAARSE_FW_VERSION=0.9.18, no signing; the dev host reports 0.9.18, IDLE. Dev host stopped.
Not tested: Wi-Fi/Bluetooth links, OtaConfirm "could not save" error path, the 900 s timeout, XIAO ESP32-S3, nRF, browser/phone click-through.
Note: firmware/nrf/*, firmware/vendor/lora-phy changed in the working tree during this session; not by this work (GFSK lab).
