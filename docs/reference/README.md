# Reference

> **Type:** index of reference pages · Exact, complete, consistent. For the why, see [Concepts](../concepts/README.md).

| Subject | Page | Source of truth |
| --- | --- | --- |
| Packet format, announces, routing rules, cryptography, mailboxes, DHT, companion protocol, versioning | [protocol-spec.md](../protocol-spec.md) | the code (each constant names its file) |
| Every host and server option (`settings.txt`) | [settings.md](settings.md) (generated) | `maarse-host --help` |
| War driving: a server's upload, map, open data and admin requests, checks and limits | [war-driving-api.md](war-driving-api.md) | `maarse-host/src/wardriving/` |
| Traffic log: debug events, snapshot and journal of every host | [traffic-log.md](traffic-log.md) | `maarse-host/src/debug.rs`, `maarse-host/src/node/traffic.rs` |
| Companion commands, events, error codes and stats keys | [spec section 9](../protocol-spec.md#9-companion-protocol) | `maarse-core/src/companion.rs` |
| Sensor catalog and kinds | [sensors.md](../sensors.md) and `sensors/catalog.json` | `sensors/` |
| Games between contacts: message format, what cheating is stopped, dice and hidden letters (not released) | [games.md](games.md) | `maarse-hostrules/src/games/` |
| Passing the Android app to another phone without internet (phone share sheet, PC host link, rules) | [share-app.md](share-app.md) | `maarse-host/src/shareapp.rs`, `android/.../ShareApp.kt` |
| Translations | [i18n.md](../i18n.md) | `i18n/` |
| Component list and dependencies | [component-map.md](../architecture/component-map.md) | the `Cargo.toml` files |
| Test and simulator scenarios | [GUIDE.md, Simulator](../GUIDE.md#simulator) | `maarse-sim`, `tools/sim-experiments` |
| Settings register (every host flag and where a person can change it) | [settings-register.json](settings-register.json) | `tools/settings_register.py build` (generated) |

Rules for reference pages: only describe, mirror the structure of the code, state
defaults, ranges, versions and platforms, and name the file the facts come from.
Generated pages are never edited by hand.
