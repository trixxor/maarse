# APK size (branch apk-size, 2026-12-11)

Goal: a smaller Må:rse APK so that sharing it phone to phone offline is quick.

## Numbers (arm64 phone, Samsung, Android; unsigned release / debug-signed debug APK)

| Step | Release APK | Debug APK | Native libs in the APK | Debug, installed (du) |
| --- | --- | --- | --- | --- |
| 0. Before (arm64 + x86_64, opt-level 3, stored libs) | 58.3 MB | 77.0 MB | 53.1 MB | 75.2 MB |
| 1. arm64-v8a only | 31.0 MB | 49.6 MB | 25.8 MB | not measured |
| 2. + Cargo profile `android` (opt-level s, fat LTO) | 28.8 MB | 49.6 MB | 23.7 MB | not measured |
| 3. + compressed libs (`useLegacyPackaging = true`) | 15.0 MB | 34.4 MB | 9.9 MB in the file (23.7 MB when installed) | 56.9 MB |

The release APK is what is shared; the debug APK has an unshrunk 67 MB classes.dex (compressed to about 20 MB).
Whole-file gzip of the release APK: 28.5 MB before, 14.7 MB after (about the limit for anything that compresses in transit).

libmaarse_android.so (arm64), Cargo profile experiment (same code, fat LTO, codegen-units 1):

| Setting | Size |
| --- | --- |
| release as before (opt 3, no LTO) | 12.30 MB |
| opt-level 3 + fat LTO | 11.44 MB |
| opt-level s + fat LTO (chosen) | 10.18 MB |
| opt-level z + fat LTO | 9.69 MB |

Chosen "s": z saves only 0.5 MB more (about 0.25 MB after compression) and is the slowest. libmaplibre.so (13.2 MB, from the map AAR) cannot be built smaller here.
panic stays "unwind" (host threads rely on a panic ending only that thread; maarse-android has no catch_unwind, but the host does not use panic=abort either).

Cold start (`am start -W`, debug build, 3 runs): before 1648/1639/1633 ms, after 1704/1667/1669 ms (about +2 %, within what the extraction at install and noise explain). Messaging list, map (maplibre) and a game (Rock, paper, scissors) opened normally on the phone. Screenshots: scratchpad apk-*.png.

## What changed

- `android/app/build.gradle.kts`: ABIs come from `abis` (arm64-v8a; `-Pmaarse.x86=true` or `MAARSE_X86=1` adds x86_64 for emulators), used for `abiFilters` and for `cargo ndk -t ...`; stale libs of a dropped ABI are deleted before the Rust build; `cargo ndk ... --profile android`; `useLegacyPackaging = true` (Android extracts the libraries at install: the installed app is about 24 MB bigger than the file, the shared file is much smaller).
- `Cargo.toml`: `[profile.android]` (inherits release; used only by the Android build; desktop and server builds are unchanged). maarse-voice is a dependency of maarse-android and is built with the same profile (its libmaarse_voice.so is the 0.3 MB file).
- Share page: the Android page already reads the real file size at run time; the PC page too (`size` from `/api/share/app`). The user doc said "about 90 MB" and now says about 15 MB.
- `maarse-host/src/shareapp.rs`: the link list keeps only adapters with a default gateway plus the Windows hotspot (192.168.137.x); virtual adapters are skipped. Tests: `windows_lists_only_reachable_addresses`, `linux_lists_only_reachable_addresses`.

## How a release job should build the APK

`python tools/build_apk.py` (runs `gradlew assembleRelease`): no extra flags. Default is arm64-v8a only, profile `android`, compressed libs. Do not set `MAARSE_X86`. The rust target needed is only `aarch64-linux-android`.
Emulator build: `cd android; ./gradlew -Pmaarse.x86=true :app:assembleDebug` (needs `rustup target add x86_64-linux-android`).

## How to rerun the measurement

1. `cd android; ./gradlew --offline :app:assembleDebug :app:assembleRelease`
2. File sizes: `ls -l app/build/outputs/apk/*/*.apk`; libs: `unzip -lv app/build/outputs/apk/release/app-release-unsigned.apk | grep "\.so"` (the "Size" column is raw, "Cmpr" is in the file).
3. Phone: `adb install -r app/build/outputs/apk/debug/app-debug.apk`; installed size `adb shell du -sk $(dirname $(adb shell pm path dk.maarse.app | sed s/package://))`; start time `adb shell am force-stop dk.maarse.app; adb shell am start -W -n dk.maarse.app/.MainActivity` (TotalTime), three times.
4. Cargo profile experiment: `CARGO_PROFILE_ANDROID_OPT_LEVEL=z cargo ndk -t arm64-v8a -P 26 -o <dir> build -p maarse-android --profile android`.

## Not done / ideas

- libmaplibre.so (13.2 MB raw, 4.4 MB in the file) and the dex (5.3 MB) are the rest; a map-free build or R8 tuning would be the next step.
- Installed size is larger than before relative to the file; fine for a phone, noted for the record.
