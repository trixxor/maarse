# Share Må:rse with another phone (branch share-app, worktree C:\Projects\maarse-share-app)

## Done
- Android: Me > This phone (and Simple settings: My devices) > "Share Må:rse with another phone".
  `ShareApp.kt` (logic), `ui/ShareAppPage.kt` (page), `MePage.SHARE_APP`, FileProvider cache path `share/`.
  Send the app = copy base.apk to cache/share/Maarse-<version>.apk, share sheet. Fingerprint = SHA-256 of the signing cert in groups of 4. Split installs: plain refusal text.
- PC host: `maarse-host/src/shareapp.rs`; `GET/POST /api/share/app` (access key), `GET /share/app/<token>.apk` (no key, only while on).
  Own listener on 0.0.0.0:8088 (or a free port) only while sharing is on; also answered on the web client's port.
  APK lookup: `maarse.apk` next to the exe, else newest `<data>/android/*.apk`. Fingerprint read from the APK signing block (v2/v3).
- Web client: Settings > This computer > "Share Må:rse with a phone" (QR code, links, size, fingerprint, guide); switches off on leaving the page.
- Docs: docs/user/share-the-app.md, docs/reference/share-app.md (+ index), threat-model row. Danish: 39 strings in i18n/da.json.

## Tests (all green when last run)
- `cd android && ./gradlew --offline :app:testDebugUnitTest :app:assembleDebug` (171 tests, 4 new in ShareAppTest)
- `cargo test -p maarse-host` (368 passed, 7 new `shareapp::`)
- `node tools/client_syntax_test.mjs`, `node tools/phone_parity_test.mjs`, `python tools/i18n_check.py`
- Device: install the debug APK, open the page, press Send the app; `adb shell run-as dk.maarse.app sha256sum cache/share/Maarse-*.apk` must equal the installed base.apk. Fingerprint vs `apksigner verify --print-certs`.
- PC: `target/debug/maarse-host.exe --data <dir> --http 127.0.0.1:18081 --listen off --no-lan-announce`, put an APK in `<dir>/android/`, `curl -X POST -d '{"on":true}' http://127.0.0.1:18081/api/share/app`, download the link, compare sha256.

## Left / for the lead
- The release workflow and the Windows installer do not bring an APK yet. To make the PC page work out of the box: build the APK in the release job (assembleRelease + tools/build_apk.py signing), upload it as `maarse.apk` to the release, and have the installer put it next to `maarse.exe` (the host already looks there). Size: release APK 58.3 MB unsigned (installer grows by that much).
- No "open the folder" button: the desktop app has no such helper; the page shows the folder with a Copy button instead.
- Not tested: a second phone actually installing the file (the lead asked not to install); Windows firewall prompt on first use of port 8088; hotspot address (only listed if ipconfig shows it).
- Sizes: see the final report (debug 90.4 MB, release 58.3 MB, x86_64 is 27.3 MB of it).
