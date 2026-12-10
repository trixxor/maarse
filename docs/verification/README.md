# Verification: what is proven, and how

> **Type:** reference · **Status:** written 2026-11-27, last updated 2026-12-01, from the repository, the test tools and the project's own notes. Update it whenever a test is run or a claim changes. Honest labels are defined on the [index page](../index.md#status-labels).

## The short version

- **Nothing is `field-tested`.** No range, loss or power measurement has been made
  outdoors yet. The range test mode was removed in 0.9.21 and will be rebuilt later.
- Behavior is checked by **automated tests**, **fuzzing**, **simulators**, and
  **bench tests** on a few boards on a desk (Heltec V4, WisMesh Tag, XIAO nRF52840).
- Simulator results use a log-distance path-loss model (exponent 3); real radio is
  messier. Comparisons with Meshtastic, MeshCore and Reticulum come from their
  documentation and from the simulator, not from measurements.
- **The cryptography has not been reviewed externally.**

## Kinds of evidence

| Kind | What it is | Where |
| --- | --- | --- |
| **tested (automated)** | Unit, integration and end-to-end tests run on one computer, plus JavaScript-equals-Rust parity tests | `cargo test --workspace`, `tools/e2e_test.py`, `tools/dht_test.py`, `tools/*_test.*` ([How to build and test](../guides/build-and-test.md)) |
| **fuzzed** | Deterministic fuzzing of parsers and crypto, reproducible by seed | `maarse-fuzz`, `maarse-host/src/fuzz_tests.rs`; compact frame: 3 million iterations |
| **simulated** | The real `Router` in many virtual nodes | `maarse-sim`, the [Denmark simulator](../denmark/README.md), `tools/sim-experiments/` |
| **bench-tested** | Real boards, cable on a desk | notes in the project; flashed Heltec V4, WisMesh Tag and XIAO nRF52840 |
| **reviewed** | Written review | [security-audit-2026-11-20.txt](../security-audit-2026-11-20.txt) (internal), `docs/maybe/*review*.html` |
| **field-tested** | Outdoors over real distances | none yet |

## Status by feature

`released` (v0.9.15) unless stated. Entries marked *not on hardware* are only verified by tests and simulation.

| Feature | Status | Notes |
| --- | --- | --- |
| Direct messages with delivery mark | tested (automated), bench-tested | e2e test; two boards |
| Forward-secrecy ratchet | tested (automated), fuzzed | **draft**, not externally reviewed |
| Compact FS frame (`0xF2`) | tested (automated), fuzzed, simulated | firmware change *not on hardware*; stack probe needed before flashing |
| Routing (path discovery, per-hop ack, repair) | simulated, bench-tested on two boards | not field-tested |
| Carry and delivered notice | tested (automated), simulated | *not on hardware* |
| Delivery changes of 0.9.14 (receipts, signed bundle acknowledgement, one delivery path, recovery after a restart) | tested (automated), bench-tested | 2026-11-28, Heltec V4 and WisMesh Tag on a desk; a replayed old session init was not tried on radios; XIAO boards not tried |
| Delivery changes of 0.9.15 (a message is kept until the post office has it, a bundle is signed for only when kept, a pushed file counts as delivered only when the recipient has it, damaged data and key files) | tested (automated); ordinary traffic bench-tested | 2026-11-30 to 12-01, Heltec V4 and WisMesh Tag on a desk: none of 200 messages sent both ways at once was lost (82 % and 86 % confirmed within 10 s), none of 160 long packets was lost, and files of 512 to 8000 B arrived identical. The faults the changes are about (power loss, a full or refusing post office, a refused or cancelled file, a damaged file) were not caused on radios |
| Many messages at once (radios) | tested (automated), bench-tested | bursts of 10 and 50 between two radios: everything accepted arrived once; of 50, 24 were accepted and the rest refused as "The queue is full" |
| Quiet repeaters and scan | tested (automated), simulated; scans tried on radios on a desk | the airtime effect is measured in the simulator only |
| War driving (app, car, web client, server, simulator layer) | tested (automated) | checked with made-up points against a local server; **no real drive**, no upload to a public server tried, no real radio in the web client |
| Android Auto | tried on a phone in the Desktop Head Unit | not in a real car; coverage with a real radio and voice replies not tried |
| Smaller nRF52840 image, settings that survive a power cut | tested on a PC; the image runs on a WisMesh Tag | a write without pairing and a wrong code were refused there; reconnecting a paired phone, an over-the-air update and a power cut during a save are *not on hardware* |
| nRF52840 firmware slots A and B (trial, rollback; from 0.9.21) | tested (automated), bench-tested | XIAO and Tag: switch by cable with data kept, USB update, keep, Go back, LoRa messages. XIAO only: 30 forced resets inside swaps, rollback after hang, panic, restart and 15 minutes, fast update, serial DFU, drive fallback. **Not** tried: real power cuts, Bluetooth update, the web flasher in a real browser, the way back to an older release |
| Fast confirmation after a mesh update, and the app's repeater update (from 0.9.22) | tested (automated), bench-tested before the release | on a desk: Heltec V4, XIAO nRF52840 and WisMesh Tag; confirmed 13 to 51 s after the last data. Second round: released 0.9.22 files once; lost report and confirmations injected in the node; rollback reported by the node; restart just before the update; repeater 20 m away; WisMesh Tag as USB sender (failed in 0.9.22, fixed after it, not released). **Not** tried: losses on the air, XIAO ESP32-S3, several hops, app in the background |
| Host post office | tested (automated) | `tools/post_office_test.py`, e2e |
| LoRa trunks between post offices | simulated | |
| Backbone DHT | tested (automated) | `tools/dht_test.py`; with a DHT check tool |
| Expiry of published addresses and moved nodes | released, unit tests | `maarse-host/src/node/reach.rs`, `dht.rs`; *not field-tested* |
| Files over LoRa (pull/batch transfer, progress) | bench-tested | 0.9.15 sends one chunk at a time: 8000 B between a Heltec V4 and a WisMesh Tag on a desk (SF9, 125 kHz) arrived identical in 70 to 78 s (2026-11-30 to 12-01); an earlier change went from 157 to 66.6 s in one case. Not tried over several hops on radios; not field-tested |
| Pages (`maarse://`), alerts | unit tests; page limits covered by regression tests ([audit](../security-audit-2026-11-20.txt)) | not on hardware |
| Linked devices | tested (automated) | `tools/linked_devices_test.py`; *not flashed, not hardware-tested* |
| Sensors catalog and designer | released | `tools/sensor_catalog.py` |
| Spectrum recordings | bench-tested (Heltec over USB) | remote recording over LoRa untested |
| Heltec display and button settings | released | preview tool `tools/display_preview.py`; confirm on the board |
| Firmware update from the host (USB, Bluetooth, Wi-Fi) | released | *not flashed* |
| Web flasher | live on the Pages site | not tested on every board |
| Android app (native) | emulator-verified | Bluetooth mode on a real phone not tested; some features missing (see [decision 0009](../decisions/0009-native-android-app.md)) |
| Windows service, tray, installer | released | signed updates; SmartScreen warning accepted |
| Network test tools (ping, crawl, DHT check) | released | `tools/ping_test.mjs`, `crawl_test.mjs`, `dht_check_test.mjs`; Android pages not run on devices |

## Simulator results worth knowing

- The simulator was optimistic about the old frame. With an honest overhead model
  the car scenario went from 954 s and 97 % to 2426 s and 81 %
  ([decision 0011](../decisions/0011-airtime-round.md)).
- Load control and quotas were measured and rejected
  ([decision 0004](../decisions/0004-load-control-rejected.md)).
- A drop in national and outage scenarios was bisected to a host mail change and is
  a likely model gap; it has not been fixed.

## Documentation checks

`tools/docs_check.py` runs in CI (`.github/workflows/docs.yml`) and locally:

```text
python tools/docs_check.py
```

It checks that

1. every relative Markdown link and anchor in `docs/` and the root pages resolves;
2. every page in the new structure starts with a title and a `Type` line;
3. the generated [settings reference](../reference/settings.md) is up to date when a
   `maarse-host` binary is available (`tools/gen_settings_reference.py --check`).

Still missing: a check that constants in the specification equal the constants in
`maarse-core`, and that code examples in the pages run.

## When you change something

Update this page when a test is added, run on hardware, or a claim changes label.
Do not write "works" about something that has only run in the simulator.
