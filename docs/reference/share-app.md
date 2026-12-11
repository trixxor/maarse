# Share the Android app (offline)

> **Type:** reference · How a phone or the PC host passes the Android app to another phone without internet. User guide: [share-the-app.md](../user/share-the-app.md).

## Android app

| | |
| --- | --- |
| Where | Me > This phone > Share Må:rse with another phone (Simple settings: My devices). Source: `android/app/src/main/java/dk/maarse/app/ShareApp.kt`, `ui/ShareAppPage.kt` |
| File | a copy of `applicationInfo.sourceDir` in `cacheDir/share/Maarse-<versionName>.apk` (older copies are deleted first) |
| Not offered | when `splitSourceDirs` is not empty (split install) or the file cannot be read |
| Hand-over | `FileProvider` authority `dk.maarse.app.files`, cache path `share/`, `ACTION_SEND`, type `application/vnd.android.package-archive`, read permission granted |
| Fingerprint | SHA-256 of the first signing certificate (`PackageManager.GET_SIGNING_CERTIFICATES`), shown as 16 groups of 4 hex digits; equals `apksigner verify --print-certs` "certificate SHA-256 digest" |

## PC host (web client)

Source: `maarse-host/src/shareapp.rs`, routed from `web.rs`. Web client page: Settings > Share Må:rse with a phone (`view=shareapp`).

| Request | Access key | Meaning |
| --- | --- | --- |
| `GET /api/share/app` | yes | `found`, `folder`, `file`, `size`, `fingerprint`, `fingerprint_kind` (`certificate` or `file`), `on`, `seconds_left`, `links` |
| `POST /api/share/app` `{"on":true\|false}` | yes | switches sharing on (new random token, 30 minutes) or off; 409 when there is no app file |
| `GET /share/app/<token>.apk` | no, the token is the key | the app file, only while sharing is on |

Rules:

- Off by default and after a restart. Switches off after 30 minutes, when the page is left, and when switched off by hand. A new switch-on makes a new token (128 bits, from the system random source); the old link then answers 404.
- The path must be exactly `/share/app/<current token>.apk` and the method `GET`. The file served is chosen by the host, never from the request, so no path in the request is ever opened. Everything else answers 404.
- While sharing is on, a listener of its own (port 8088, or a free port) accepts connections on all addresses and serves only this path, so the link works although the web client listens on the loopback address. The same path is also answered on the web client's own port.
- At most 6 downloads at once; the answer has `Content-Type: application/vnd.android.package-archive` and `Content-Disposition: attachment; filename="<name>"`.
- One log line per download: file name, size and the address it was sent to; one line when sharing is switched on and off.
- App file lookup, in order: `maarse.apk` next to the host program; the newest `*.apk` in `<data>/android/`.
- Fingerprint: the SHA-256 of the first certificate in the APK Signing Block (scheme v2 or v3), read from the file without unpacking it. If the file has no readable signing block the SHA-256 of the whole file is shown and labelled as such.
- Addresses in the link: only addresses a phone can reach. Read from `ipconfig` (Windows) or `ip -o -4 addr` plus `ip -4 route show default` (Linux). An adapter counts when it has a default gateway, or when it is the Windows mobile hotspot (192.168.137.x, which has no gateway). Virtual adapters (VirtualBox host-only, Hyper-V vEthernet, WSL, Docker, VMware, libvirt, VPN, TAP/TUN, WireGuard, ZeroTier, Tailscale, loopback) and link-local addresses are left out. If nothing is found the address the system routes outward from is used. Test: `windows_lists_only_reachable_addresses`, `linux_lists_only_reachable_addresses`.

Tests: `cargo test -p maarse-host shareapp`, `android/app/src/test/java/dk/maarse/app/ShareAppTest.kt`.
