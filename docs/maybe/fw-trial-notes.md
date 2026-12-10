# fw-trial stage 1 (firmware + protocol) - notes

Changed: maarse-core/src/companion.rs (Command::OtaConfirm 0x1c, ota_state TRIAL=6, ROLLED_BACK=7, roundtrip tests),
firmware/common/src/ota.rs (OtaPort defaults on_trial/rolled_back/confirm, TRIAL_SECS=900, OtaManager start/on_trial/deadline/handle/on_timer),
firmware/common/src/storage.rs (OtaConfig trial/rolled_back/finish + OtaPort impl), firmware/common/src/node.rs (ota.start at boot, OtaConfirm local/Remote allow-list/updates_node),
firmware/common/src/node/sensor.rs (no deep sleep on trial), firmware/esp/src/ota.rs (boot_check, finish; mark_booted removed), firmware/esp/src/wifi.rs,
firmware/nrf/src/ota.rs (no trial), maarse-host/src/node.rs (match arms only), docs/protocol-spec.md, docs/GUIDE.md.

Builds: cargo test -p maarse-core companion 7 passed; esp heltec-v4 + xiao-esp32s3 OK; nrf xiao-nrf52840 + wismesh-tag OK; cargo build -p maarse-host OK.

Hardware (Heltec V4 COM6), test key in scratchpad/ft/test.key (own throwaway key; dev key is rejected by valid_release_key):
- flashed 1.0.0, pushed 1.0.1 over USB (python scratchpad/ft/otapush.py COM6 push <name>), ~25-30 min at ~1 KB/s.
- 1.0.1 reported TRIAL (next = secs left ~882); espflash reset without confirm -> came back as 1.0.0, state ROLLED_BACK; stays so after further resets. PROVEN.
- pushed 1.0.2: TRIAL, OtaConfirm keep -> IDLE "Firmware confirmed"; reset -> still 1.0.2 IDLE. PROVEN.
- NOT tested on hardware: OtaConfirm keep=false, 15 min timeout, OtaBegin refusal during trial, Remote/Wi-Fi path, XIAO ESP32-S3, nRF unchanged behaviour, sensor sleep gate.
Heltec now runs 1.0.2 (this branch, confirmed) built with the TEST release key: it will only accept images signed with scratchpad/ft/test.key. Reflash a release-key build before normal use.
Open: no stat key for trial seconds; rollback boot erases OTA meta page every boot while rolled back (harmless); USB OTA speed ~1 KB/s.

## Stage 1b (host job + clients)
Changed: maarse-host/src/fwupdate.rs (await_restart after INSTALLING: finds radio again by name, 2 TRIAL answers -> OtaConfirm keep, ROLLED_BACK -> job error in plain words, 16 min wait; confirm() + POST /api/firmware/confirm {id,keep}; devices get trial/trial_left/rolled_back, job trial_left; NodeSim Boot::{Plain,Trial,Kept,Back}; 4 new tests, 8 fwupdate tests pass), maarse-client/index.html + server.html (Keep this version / Go back, rolled-back text), android Firmware.kt + ui/FirmwareScreen.kt (same; :app:compileDebugKotlin OK), i18n/da.json (7 strings), docs/GUIDE.md (trial bullet).
Heltec COM6: flashed with REAL release pubkey (b48635bf...3203, from `gh variable list`), MAARSE_FW_VERSION=0.9.18, via scripts/build-firmware.ps1 -Flash -Port COM6; OtaStatus answers IDLE, current 0.9.18.
Untested: real phone, real browser click-through, host against real radio trial end-to-end, 16 min timeout path, Go back during a running job.

## 15 minute trial timeout on ESP32 hardware (Heltec V4, USB) - 2026-12-10

Image: the released 0.9.21 Heltec OTA asset (release key) pushed over USB onto released 0.9.21 with the
"allow older" flag, using `fw-trial-tools/otapush_fast.py` (it never confirms). No cable flash, no test key.
Only `OtaStatus` and the uptime statistic were read during the trial.

- Timeout: PASS. TRIAL with 899 s left at uptime 0; uptime rose without a restart; 1 s left at uptime 899;
  the radio then restarted by itself, the bootloader loaded the previous slot (0x10000) and `OtaStatus`
  answered ROLLED_BACK. Identity, name, role, radio settings, regions, administrators (none), Bluetooth
  code state and name, sharing, site and Wi-Fi settings read the same as before.
- Reset during the trial: PASS. A chip reset through the USB serial lines (EN, not a real power cut) about
  80 s into a second trial: the new slot (0x220000) started once, restarted itself and the old slot loaded;
  ROLLED_BACK.
- Afterwards the same image was installed again and confirmed (`OtaConfirm` keep): IDLE, still IDLE after a reset.

Still not tested: a real power cut during the trial, XIAO ESP32-S3, rollback over Wi-Fi.
