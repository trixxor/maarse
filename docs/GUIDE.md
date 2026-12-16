# Må:rse – technical guide (v0.9)

> **Documentation map.** This long page mixes tutorial, how-to, reference and explanation. The documentation is being split by type: start at the [documentation index](index.md). New material goes to [tutorials](tutorials/first-node.md), [how-to guides](guides/README.md), [reference](reference/README.md) and [concepts](concepts/README.md); this page keeps the older, longer text until it has been moved.


Må:rse is an encrypted mesh network for LoRa that can reach out into the world via TCP and the internet.

## Getting started (Windows and Linux)

1. Install Rust from <https://rustup.rs>.
2. Start a node with the web client:
   - Windows: double-click `scripts\start-host.bat`
   - Linux: `./scripts/start-host.sh`
3. The browser opens `http://127.0.0.1:8080` and connects automatically.

The first start takes a few minutes, because the program is built. After that it starts right away.

**Two computers:** start one as above. Start the other with `--peer <first computer's IP>:4242`.

**Backbone with DHT:** a host with a public address is started with `--public-addr <host:port>` (and `--dht <another backbone host>`). It publishes the addresses it can reach in the DHT. Other hosts look up unknown addresses and connect directly to the right gateway. The DHT only exists over TCP, never over LoRa.

A host stops publishing an address that has gone quiet: after 30 hours without a new announce (45 minutes for a host connected directly to it). A record already in the DHT lasts up to 2 hours more. When a node turns up behind another gateway with an announce more than an hour newer, the old host stops treating it as being on its own radio. A radio node set to announce less often than about every 27 hours is missing from the DHT between its announces (above about 13 hours, one lost announce is enough); nodes without a clock are not detected as moved. Details in [protocol-spec 8.3](protocol-spec.md#83-dht-purpose-and-records).

**Firmware for a radio:**

```text
Windows:  .\scripts\build-firmware.ps1 <board>  [-Flash]
Linux:    ./scripts/build-firmware.sh <board>  [flash]

board:    wismesh-tag | xiao-nrf52840 | heltec-v4 | xiao-esp32s3
```

- **nRF52840** (WisMesh Tag, XIAO nRF52840): the script makes `dist/maarse-<board>.uf2`. Double-click the board's reset button and drag the file onto the USB drive that shows up.
- **ESP32-S3** (Heltec V4, XIAO ESP32-S3): the first time, the script installs Espressif's toolchain (`espup`) and `espflash`, which takes a few minutes. The script makes `dist/maarse-<board>.bin` and flashes the board directly if you add `flash`.

Then connect with the web client via **USB / serial** (needs Chrome or Edge) or **Bluetooth** (nRF and ESP32-S3).

## Finding your way

The phone app and the web client have the same four places, under the same names:

| Place | What is there |
|---|---|
| **Chats** | All conversations, search, new chat or group, mark all as read |
| **Map** | Where people, repeaters and sensors are; search; layers (on a PC also the list beside the map) |
| **Contacts** | People, Repeaters, Sensors and Pages; add a contact |
| **You** | Your name and QR code, search in the settings, Network (status, role and regions, troubleshooting), Radio, Account and devices, Notifications, Appearance and language, and under More: Tools, MeshCore, Internet and sharing |

In the car (Android Auto) the map is the first screen, with buttons for **Chats**, **Contacts**, **You** and war
driving. The car has no keyboard while driving, so names, searching, joining channels, pairing, backup words, camera
and compass tools, firmware updates, the sensor designer and reading pages are done on the phone or computer. The
connection and the node's role are shown in the car but changed on the phone.

## What it can do

| Feature | maarse-host (PC) | nRF52840 | ESP32-S3 |
| --- | --- | --- | --- |
| Encrypted direct messages with "delivered" | yes | yes | yes |
| Forward secrecy for conversations (ratchet, draft) | yes, sessions stored on disk | yes, 8 sessions in RAM | yes, 8 sessions in RAM |
| Channels (public, #hashtag) | yes | yes (at most 8) | yes (at most 8) |
| Pictures and files (encrypted, with an acknowledgement per chunk) | yes, up to 1 MB over the internet, 8 KB over LoRa | yes, up to 8 KB | yes, up to 8 KB |
| Post office for recipients who are offline | yes (disk, 7 days, 3 copies on other hosts; also files up to 1 MB) | uses one (drops unanswered messages there, asks for its mail); keeps mail only if sent to it (8 KB flash) | the same |
| Remote administration (status and radio on another node) | yes | yes | yes |
| Status page (radio, routing, mailbox, traffic, DHT) | yes | yes, with RSSI/SNR, duty cycle, CAD and errors | yes, the same |
| Radio settings (MHz, bandwidth, SF, CR, dBm, duty %) | – | yes, stored in flash | yes, stored in flash |
| Battery measurement and energy-driven routing | – (always full) | yes, both boards, + USB power | Heltec V4 yes; XIAO ESP32-S3: unknown (no divider) |
| Diagnostics: trace route, neighbour list, noise floor | trace and neighbours | yes | yes |
| Ping test (repeated trace routes with loss, round trip, hops, SNR, optional positions, CSV) | yes (Diagnostics) | yes | yes (Experimental > Ping test) |
| Network crawl (who hears whom: remote neighbour lists of the repeaters you administer, one by one, with uneven and one-way links flagged, CSV) | yes (Diagnostics) | yes | yes (Experimental > Network crawl) |
| DHT check (do the DHT contacts answer, can other hosts find this host's records, do they agree, does a lookup work) | yes (Diagnostics) | yes | yes (Experimental > DHT check) |
| Antenna aiming, range walk, fox hunt (from 0.9.23; [user page](user/signal-tools.md)) | yes (Experimental) | yes | yes |
| Sight: where radios are (from 0.9.33; [user page](user/sight.md)) | list with distance and direction, typed-in bearings; no camera, compass or bearing sweep | yes (camera view, compass, bearing sweep) | – |
| "Are you OK?" check-in and "A message's journey" (from 0.9.23; [user page](user/trip-tools.md)) | yes (Experimental) | yes | yes |
| Position (opt-in, rounded) and telemetry in announces | yes | yes, stored in flash | yes, stored in flash |
| MQTT bridge with Home Assistant discovery | yes (`--mqtt`) | – | – |
| APRS gateway (APRS-IS and a KISS TNC; for licensed amateurs) | yes (`--aprs-*`; settings under Connections; Android host settings) | – | – |
| Satellite link (slow, never backbone, priority traffic only; test driver `sim` only) | yes (`--satellite`) | – | – |
| Display name in announces | yes (`name.txt`) | yes, stored in flash | yes, stored in flash |
| Voice messages (Codec2, 1200 bit/s) | yes, in the web client | yes, as a file (encoded in the web client) | yes, as a file (encoded in the web client) |
| `maarse://` pages | serves `<data>/pages/` and fetches pages | fetches pages (does not serve) | fetches pages (does not serve) |
| Connection | TCP backbone + DHT, UDP, serial link, KISS TNC (serial or TCP), WebSocket, serial LoRa modem | USB and Bluetooth | USB and Bluetooth |
| Display | – | – | Heltec V4: 3 pages, switch with the PRG button |

The web client (`maarse-client/index.html`) works over WebSocket (maarse-host), USB/serial and Bluetooth (Nordic UART). It scales pictures down automatically so they fit under the limit: 8 KB over LoRa and 1 MB over the internet.

**File limit by route.** Before a file is sent, the client asks maarse-host for the limit for the chosen contact (command `0x14 GetFileLimit {dest}`, reply `0x96 FileLimit {dest, max_bytes (u32), flags (u8: bit 0 = LoRa/unknown, bit 1 = mailbox), est_airtime_s (u32)}`) and shows e.g. *"The picture is sent over LoRa and scaled down to 8 KB (about 2 min. airtime)"* or *"Sent over the internet (up to 1 MB)"*. Pictures are scaled down to the limit; other files over the limit are rejected with an explanation. Firmware nodes do not know the command, and then `Info.max_file` is used. The host also enforces the limit on `FileBegin`. The rules (`maarse-host/src/filebox.rs`):

- **TCP all the way** (the recipient is heard over a TCP link, and it and every hop on the route are known backbone hosts: direct TCP neighbours or DHT contacts; a web client at a host has the host's address): up to `--max-file` (1 MB).
- **LoRa** (heard over a serial modem, or through a hop the host does not know is a host, e.g. a radio node behind another host's modem): 8 KB, the same as the firmware. The airtime is estimated from the EU default settings (SF9, 125 kHz, 10 % duty cycle), since the host does not know the modem's radio.
- **Unknown** (never heard, or the link has gone down): the recipient counts as offline, and the file may be up to 1 MB, because it goes into the file mailbox. Without a file mailbox 8 KB applies.
- If the host is in doubt, the answer is never TCP. Files over 8 KB are never sent along a route that is not TCP: the chunks are held back, and the file ends up in the file mailbox. Chunks for a recipient over TCP are not sent out on a LoRa modem.

**File mailbox (maarse-host only).** If the recipient does not answer (as for messages after 45 s, or when the transfer stalls), the sender's host stores the file on disk in `file-mailbox/`: the sealed offer and the sealed chunks, so the host cannot read it. The sender gets `FileDone` with the text *"put in mailbox"*. When the recipient shows up again (announce or new route, the same mechanism as the mailbox for messages), the file is delivered, and the sender gets *"delivered from mailbox"*. At most 1 MB per file, 20 MB per recipient and 200 MB in total (`--file-mailbox-recipient-mb`, `--file-mailbox-mb`; 0 turns it off). Files expire after 7 days. Files are never put in radio nodes' flash mailbox, and a file over 8 KB is only delivered when the recipient is reached over TCP; if it is only reached over LoRa, the file waits (or expires). The file mailbox lives at the sender's host, so that host must be online when the recipient comes back.

Files on firmware nodes (`firmware/common/src/node/files.rs`, the logic in `maarse-crypto/src/files.rs`) use the same format as maarse-host, so the two can send files to each other. The node sends and receives one file at a time in each direction (two static buffers of 8 KB). A received file is sent to the client when it is complete and checked; if no client is connected, it stays in RAM until a client connects (it is overwritten by the next file and disappears on restart). Files are not put in the mailbox: one file would fill the 8 KB of flash completely.

**One chunk at a time** (since 0.9.15). A firmware node sends the next chunk when the one before is acknowledged. Earlier firmware sent four in a row: a LoRa radio is half duplex and the recipient acknowledges a chunk at the moment the next one starts, so in recorded desk tests on a direct link the chunk that followed a received one was lost in 112 of 114 cases, and the sender then waited about 24 s. A chunk without acknowledgement is now sent again after about 6 s at SF9 on a direct link (half as much again for every repeater), four times in a row, then every 30 s; the router looks for a new route about 24 s after the last early attempt, so a broken route is repaired later than before (about 48 s instead of 24 s). Where the quarter of the ack timeout reaches 30 s (slow settings such as SF12, or long routes) only the 30 s resend applies. Only the sender needs the new firmware. In a software model of two radios (radio timing calibrated to the recordings, not a radio measurement) the median for 8000 B went from about 280 s to about 80 s.

## Web flasher

`flash.html` (served by maarse-host and maarse-server at `/flash.html`, linked from the client's Firmware page) installs firmware over USB from Chrome or Edge, also on blank boards and boards with other firmware:

- **ESP32-S3** (Heltec V4, XIAO ESP32-S3): esptool-js 0.4.5 (loaded from jsDelivr) writes the merged image `dist/maarse-<board>.bin` from 0x0. Trailing 0xFF is cut off, so only bootloader, partition table, otadata (emptied, so ota_0 starts) and the app are written; the Må:rse partition at 0x210000 (identity, contacts, mailbox) is kept unless "Erase everything on the radio" is ticked. If it will not connect: hold BOOT, press RST.
- **nRF52840** (XIAO nRF52840, WisMesh Tag): "Start bootloader" first asks the running firmware how many firmware slots it has, then sends the 1200 baud touch over Web Serial. "Write to USB drive" copies the UF2 onto the bootloader drive (File System Access API), or save it and drag it over. "Flash over USB" sends it over the Adafruit bootloader's serial DFU with [nrfutil-web](https://github.com/takkaO/nrfutil-web) 1.0.0 (BSD-3-Clause, from jsDelivr); the page builds the DFU package itself from the UF2 (flat image from 0x1000, init packet for DFU 0.5: device type 0x0052, any softdevice 0xFFFE, firmware CRC16, packed as `adafruit-nrfutil dfu genpkg` does), so the one file serves both ways.
  - **The first switch to two firmware slots goes by the USB drive.** A board that still has the SoftDevice would write a serial DFU to 0x26000/0x27000, where this firmware cannot run, so "Flash over USB" refuses unless the page has seen that the board already has two slots. The drive is safe: a UF2 file carries its own addresses.
  - The drive path and `scripts/flash-nrf.py` refuse this firmware on a UF2 bootloader older than 0.4.1, and an older Må:rse image on a board without SoftDevice.

**Erase everything (factory reset)** (from 0.9.43). For a radio with a bad setup, or one that changes hands. The box "Erase everything on the radio" is off by default, asks a second time before anything is written, and unticks itself afterwards. The radio gets a new identity; name, radio settings, role, administrators, contacts, stored messages, mail keys, sensor setup, buzzer tones, Wi-Fi settings and Bluetooth pairings are gone, and the Bluetooth code is 123456 again. There is no way back. It is a flash with firmware in one step, not an erase alone. Remove old pairings on the phone or computer too; whoever had the radio as contact or administrator has to add the new one.

- **ESP32-S3:** the whole flash chip is erased (every partition, both firmware slots, NVS and so a gateway's Wi-Fi and backbone settings), then the merged image is written. The web flasher uses the chip erase of esptool-js; the Android app, which has no helper program on the chip, writes all of the flash (16 MB, XIAO ESP32-S3 8 MB) empty a megabyte at a time and checks each part, which takes a few minutes. Not erased: the chip's eFuses (factory MAC address), where Må:rse stores nothing.
- **nRF52840:** the flasher cannot do it over the cable itself: the Adafruit UF2 bootloader and its serial DFU accept nothing from 0xEA000 up (0xAD000 on 0.4.x), which is where everything a node stores lies. Instead the flasher writes 16 bytes into the swap state page (0x2FF0) of the file it sends. The boot guard in that same file sees them at the first start, erases 0xEA000-0xF3FFF (mailbox, settings and their spare copy, contacts, sensor setup, update bookkeeping, boot log, tones) and only then clears the request, so a power cut just starts it over. MBR, boot guard, both firmware slots and bootloader are not erased; slot B may still hold an earlier firmware, which holds nothing of the node's and is never started after a cable flash. A firmware file whose guard cannot do this (every release up to 0.9.42) is refused while the box is ticked. A saved file with the request is named `...-ERASE.uf2`: it erases every board it is put on, so delete it after use.

**Releases:** pushing a tag `v<version>` runs `.github/workflows/release.yml`: it builds all four boards, the two MeshCore gateway images and the Windows and Linux programs, but not the Android APK (version from the tag; OTA packages signed when the secret `MAARSE_SIGN_KEY_B64` and the variable `MAARSE_RELEASE_PUBKEY` are set), attaches the files and `SHA256SUMS` to a GitHub Release, and publishes the flasher on GitHub Pages with the files in `firmware/` (merged ESP images trimmed of trailing 0xFF). There the flasher loads the latest release for the chosen board by itself. A custom domain (e.g. `flash.maarse.dk`) is set with the repository variable `PAGES_CNAME` plus a CNAME record pointing at `trixxor.github.io`. GitHub Release downloads cannot be fetched by a web page (no CORS), which is why the files go to Pages too.

Signed updates of a node that already runs Må:rse still go through the Firmware page (USB, Bluetooth or the network).

## Remote access (e.g. the phone over VPN)

maarse-host can be reached from other machines, e.g. the phone over a VPN home, when it listens on an address other than `127.0.0.1`:

```text
maarse-host --http 0.0.0.0:8080 --serial COM6
```

The **access key** is stored in `<data>/access-key.txt`. If needed, open the web client with `#token=…` once to give it the key. A damaged key file (zero bytes or fewer than 16 characters, as a crash can leave it) is set aside as `access-key.damaged` and a new key is made (since 0.9.15). The other data files are checked at start as well (since 0.9.15): a damaged channel, administrator, region, name, sharing, site, contact or mailbox file is copied to `<name>.damaged`, the log says so, and what can still be read is used. An `identity.key` that holds zero bytes stops the host with a message: restore it from a backup, or move it away to start with a new identity. A later damage of the same file replaces the earlier copy. After 0.9.15 the file of linked-device certificates (`person-certs.bin`, now `device-certs.bin`) is checked the same way, mail that a host has kept is announced as waiting and tried again after a restart, and the host remembers the latest 512 numbered messages it has shown (sender and a hash of the content, in `shown.bin`), so that a post office copy is not shown a second time after a restart. Messages from radio nodes are not numbered and are not covered by that memory. Also after 0.9.15: the file mailbox writes each file in one step (a power cut leaves the earlier file or none), and an outgoing file is given up for lack of progress rather than 10 minutes after it was queued. History sync between linked devices no longer skips messages at the edge of a batch (several in the same second, or stored out of order); a message that arrives late with a time older than the last sync is still not fetched by that sync. Remote requests require the key. Backbone mode and `--require-key` also require it from loopback. Tokenless local access is limited to `localhost` on loopback or the numeric IP address of the listener, with the same HTTP origin for browser requests. A non-local DNS name needs the access key. Keep `--require-key` enabled behind a reverse proxy, including configurations that rewrite the Host header to a local address. In the Android app: tap **maarse-host**, enter the address (e.g. the PC's VPN address `10.8.0.2:8080`) and the key; the app remembers them and reconnects by itself. The phone then uses the PC's node: LoRa via the modem, TCP backbone and history.

Only let the host listen on a network you trust (VPN or home network). The key protects access, but the connection itself is not encrypted without a VPN.

## Running the host as a service

`maarse-host --service` is meant for running under a service manager: it never opens a browser, and when settings are saved in the web client it exits with code 75 instead of starting a copy of itself, so the service manager starts it again. The host copes with being restarted at any time: a missing serial device (LoRa modem) is retried every few seconds instead of stopping the host, an unplugged device is reopened when it comes back, and backbone peers (`--peer`) are reconnected every 5 seconds.

**Linux (systemd).** The unit in `packaging/systemd/maarse-host.service` runs the host as a dynamic user with its data in `/var/lib/maarse-host`, restarts it on failure, and is hardened (read-only system, no home access, no capabilities, only serial devices visible).

```sh
cargo build --release -p maarse-host
sudo install -m 0755 target/release/maarse-host /usr/local/bin/maarse-host
sudo install -m 0644 packaging/systemd/maarse-host.service /etc/systemd/system/
echo 'MAARSE_ARGS="--serial /dev/ttyACM0"' | sudo tee /etc/default/maarse-host
sudo systemctl daemon-reload
sudo systemctl enable --now maarse-host
journalctl -u maarse-host -f      # log
```

Extra options go in `MAARSE_ARGS` in `/etc/default/maarse-host` (restart the service after changing it). `--tun` needs `CAP_NET_ADMIN` and `/dev/net/tun`; add them with `sudo systemctl edit maarse-host` (see the comment in the unit). The web client listens on `127.0.0.1:8080` by default; add `--http 0.0.0.0:8080` for remote access (the access key is in `/var/lib/maarse-host`).

**Windows.** `packaging/windows/install-service.ps1` registers a Scheduled Task that starts at boot as SYSTEM (no login needed). It runs a small supervisor script that starts `maarse-host --service` and starts it again 3 seconds after any non-zero exit. No extra software is needed. From an elevated PowerShell in the repository:

```powershell
cargo build --release -p maarse-host
.\packaging\windows\install-service.ps1 -HostArgs '--serial COM6'
# remove again (data is kept):
.\packaging\windows\install-service.ps1 -Uninstall
```

The exe goes to `C:\Program Files\maarse-host`, data to `C:\ProgramData\maarse-host` (change with `-InstallDir` and `-DataDir`). Output of the running host is in `C:\ProgramData\maarse-host\logs\host.log.out` / `host.log.err`; `host.log` keeps start/exit times and the output of earlier runs. Run the script again to change options or update the exe. If you already have an identity in `maarse-data`, copy that folder's contents to the data folder before installing to keep your address.

**Windows app (service + tray app).** The easy way to run the PC client. Install `maarse-setup-x64.exe` from the latest GitHub release. It asks for administrator approval once, installs to `C:\Program Files\Maarse`, registers the **Må:rse service** (service name `Maarse`) and offers a desktop shortcut (on by default) and the tray icon at sign-in. It appears in Windows Settings > Apps, from where it is uninstalled; the uninstaller removes the service and asks whether to delete your data too (default no).

- **The service** (`maarse-service.exe`, runs as SYSTEM from boot, no login needed) runs `maarse-host.exe`, starts it again if it stops, and installs updates, so no user needs rights for that. Data is in `C:\ProgramData\Maarse\data` (only SYSTEM and administrators can read it), logs in `C:\ProgramData\Maarse\logs`. Identity and messages are therefore shared by all accounts on the PC.
- **The tray app** (`maarse.exe`, runs as you) shows a splash screen and asks the service to check GitHub for a newer release. If there is one it asks *Update now?* (No just starts the PC client). It keeps an icon in the notification area (green running, yellow starting or updating, red when the host is stopped or the service is not running; a blue dot means an update is ready) and opens the PC client in the browser. It talks to the service over a named pipe that only the signed-in local user and administrators can open.
- **First start:** the routing role is **client**, so the PC forwards nothing for others. Another role (repeater, anchor) is an active choice under Settings in the web client; the service never changes it afterwards.
- **Updates:** the tray menu (and a balloon once per version) and a bar at the top of the web client tell that an update is ready. *See what changed* shows the release notes written on GitHub for that version; *Update and restart* makes the service download the package, replace the program files and start again, and the tray app then restarts itself.
- **Signed updates:** a release carries `maarse-windows-x64.zip`, `SHA256SUMS-windows` and `SHA256SUMS-windows.sig`, signed by the release workflow with the same release key as the firmware (`MAARSE_SIGN_KEY_B64` secret, `MAARSE_RELEASE_PUBKEY` variable; the workflow fails without them). The service has the public key built in and installs a package only if the signature matches and the package matches its signed checksum. A wrong signature, a changed package or a missing signature file installs nothing. Losing the private key means existing installations can no longer accept updates; keep a backup of it outside GitHub.
- **Icon:** all Windows files (installer, exe files, shortcuts, the tray icon with its status dot) use the Må:rse app icon, the same artwork as the Android launcher icon. `python tools/make_windows_icon.py` makes `packaging/windows/maarse.ico` and the tray bitmap from `maarse-client/icon-512.png`; the exe files get it through `build.rs` in `maarse-desktop`, `maarse-service` and `maarse-host`.
- **Technical:** checks run at start and every 6 hours and use `curl.exe` and `tar.exe` from Windows. A development build (no `MAARSE_VERSION`) never checks for updates. By hand: `maarse-service install`, `maarse-service uninstall` (administrator prompt) and `maarse-service run` (console test). The service runs the host as SYSTEM; the web client listens on `127.0.0.1` only, on port 8080. If 8080 is in use when the service starts and `settings.txt` has no `--http` line, the service saves `--http 127.0.0.1:<first free port from 8765>` there; the tray app and "Open Må:rse" use that address, and a port chosen by hand is never changed. The Windows app is the PC side only: the Android app is updated through its own APK.

**Tray app (Windows).** `maarse-tray` puts an icon in the notification area: green when the host runs and the web client answers, yellow while it starts, red when stopped, grey when the task is not installed. Its menu shows the status (checked every 3 seconds), starts, stops and restarts the task (only these ask for administrator rights, via a UAC prompt; Stop ends the supervisor first so it cannot restart the host), and opens the web client (address from `--http` in `settings.txt`, with the access key), the Service page and the log folder. Install it together with the task so it starts at login:

```powershell
cargo build --release -p maarse-host -p maarse-tray
.\packaging\windows\install-service.ps1 -HostArgs '--serial COM6' -Tray
```

It takes `--task`, `--data` and `--install-dir` if the defaults were changed (the Startup shortcut passes them). `-Uninstall` also removes the shortcut.

**Service page and control API.** The web client's *Service* page (in the tools menu when connected to a host over WebSocket) shows the host's version, uptime, PID, data folder, whether it runs with `--service`, and its links, plus a live log with filter, pause and download, and buttons to restart or stop the host. The same HTTP endpoints can be used by other tools (for example a tray app). Like the other `/api/` endpoints send the access key from `access-key.txt` in the `Authorization: Bearer <key>` header. Ordinary local hosts may allow same-origin loopback requests without a key.

- `GET /api/service/status` returns JSON:
  - `version` (string), `pid` (number), `uptime_s` (seconds since start), `started` (Unix time in seconds)
  - `data_dir` (absolute path of the data folder), `service` (true when started with `--service`), `restart_exit_code` (75)
  - `links`: the current links, each `{ "name", "kind" ("backbone", "usb-modem" or "wifi-modem"), "up_s", "rx", "tx", "last_rx_s" (null if nothing heard yet), "snr" (null or dB) }`
  - `log_last`: sequence number of the newest log line
- `GET /api/service/log?since=N` returns `{ "first", "last", "capacity", "lines": [{ "seq", "t", "err", "text" }] }` with every line whose `seq` is greater than `N` (`since=0` or no `since` gives the whole buffer). The host keeps the last 2000 lines of everything it prints in memory; `seq` starts at 1 and grows by one per line, `t` is Unix time in milliseconds and `err` is true for lines written to stderr. Poll with `since` set to the previous `last`. If `last` is smaller than the value you sent, the host has restarted and you should start again from `since=0`.
- `POST /api/service/restart` (same as the older `POST /api/restart`) answers `ok` and restarts the host: with `--service` it exits with code 75 so the service manager starts it again, otherwise it starts a new copy of itself.
- `POST /api/service/stop` answers `ok` and exits the host cleanly with code 0. Under the systemd unit (`Restart=on-failure`) and the Windows supervisor (restarts only after a non-zero exit) the host then stays stopped until it is started again by the service manager.

## Dedicated server (maarse-server)

`maarse-server` is the dedicated host for a server on the internet (a VPS, a machine in a rack, a Raspberry Pi with a forwarded port). `maarse-host` stays the program for an ordinary PC with a radio and the chat client. Both are built from the same code by `cargo build --release -p maarse-host`.

**What it does on the network**

- **Hosts find each other through it.** It is a DHT node; hosts that point at it (`--peer server.example.org:4242`) find each other wherever they are.
- **Relay for hosts behind NAT.** A host that cannot open a port connects out to the server; the server publishes the addresses it reaches through it, and other hosts send to them through the server. Messages stay end-to-end encrypted.
- **Mail copies.** As a public DHT node it is one of the replica hosts that keep mail for offline nodes.
- **Stays connected.** It keeps at least 6 backbone links (`--min-peers`), spread over the DHT, and saves the backbone nodes it has seen (`dht-contacts.txt`), so after a restart it finds the network again even if every seed is gone. First contact: `--peer <host:port>`, `--seed-dns <name>` (a DNS name with several servers behind it) or `--public`.
- **Protection:** at most 4 DHT contacts from one network (IPv4 /24, IPv6 /48). Incoming backbone connections (`maarse-host/src/guard.rs`, also on the ordinary host): at most 8 per IP address and 256 in all; at most 120 DHT requests per minute per address; each link rate limited to 100 packets/s (bursts of 300) and 64 KB/s. A link that keeps going over the limit is closed and its address banned for 10 minutes; one sending more than 20 packets that do not decode, for 15 minutes. The block list (IP addresses, networks such as `203.0.113.0/24`, node addresses) comes from `--block` and `<data>/blocked.txt`, and the dashboard's *Connections* tab changes it at once. Loopback is never limited, banned or blocked.
- **Connections tab:** every link with its far end, uptime and traffic, with *Close* and *Block* buttons; the block list with add and remove; temporary bans and why.
- **Routed packets to one link:** a packet with a fixed route goes only to the link of its next hop (learned from the traffic: a node's own hello or announce, or the previous hop of a routed packet); before, it went out on every backbone link. A retry of the same packet within 10 s goes to every link, so a wrong guess never costs a message.
- A LoRa modem can be attached as on the host (`--serial COM6`); a VPS has none.
- **Says what it offers.** Every host and server tells the backbone what it offers: post office (and room left), relay for hosts behind NAT, radio, regions and version. Directly connected peers hear it in the link hello; others ask over the DHT every 30 minutes. Replica post offices are only picked among hosts that keep mail; an older host that does not say is treated as before (post office and relay).
- **Choices:** `--no-post-office` (keeps no mail for others; mail from its own side still goes to the recipient's replica post offices), `--mail-quota-mb <N>` (at most N MB of mail for others; full = refused and told), `--sensor-history-mb <N>` (keep people's encrypted sensor readings for 30 days, at most N MB in all; default 0 = not offered; see [sensors](sensors.md#history-on-a-server)), `--no-relay` (publishes only the addresses it reaches over its own radio). The same options exist on `maarse-host`.

**Removing a node that is gone.** The dashboard and the public map keep a node for 7 days after its last announce. For a node that will not come back (a test radio, say), open it on the dashboard's *Nodes* tab and press **Remove node** (`POST /api/forget-node`, admin login, same origin). It is taken out of the node list, the public map and the 24-hour public history, and returns if it is heard again.

**Telemetry dashboard (admin login)**

`http://<server>:8080/` asks for the admin password. At the first start a random password is written to `admin-password.txt` in the data folder (delete the file once you have it). The log shows the file path only. `maarse-server --set-admin-password-stdin` sets another from one line on standard input, keeping the password out of the process arguments. Changing the password invalidates all dashboard sessions, including saved ones. After 5 wrong passwords from one address it is locked for 15 minutes. The dashboard is plain HTTP: over the internet put it behind HTTPS (Caddy or nginx as a reverse proxy) or use an SSH tunnel (`ssh -L 8080:127.0.0.1:8080 server`, and start with `--http 127.0.0.1:8080`).

What it collects (from everything passing through; message contents stay encrypted):

- **Overview:** packets in and out per minute, unique packets, packet types, nodes heard, delivery (messages seen and receipts), routes found, radio vs backbone with average SNR, work done (forwarded, delivered, DHT, mail), for the last hour, 6 hours or 24 hours.
- **Live traffic:** every packet in and out (link, type, plain-language meaning, destination with name, hops, size, route, SNR), every router decision, DHT request and lookup, post office action, modem poll, admin login and log line.
- **Nodes & map:** a census of every node ever heard from announces: name, role, last and first heard, announces, minimum and last hops, the link it came in on, SNR, distance in km from the server, battery, external power, energy, temperature, uptime, whether it hears a repeater, mobile flag, post office class, capabilities; on a map (Leaflet with OpenStreetMap) when nodes share a position.
- **Node card:** select a node's name in **Nodes & map** to open its card above the table: role, last and first heard, announces, hops, the link it came in on, SNR, distance, position, battery and uptime, a count of the packets about it per type since the page was opened, and its latest events. **Show in live traffic** filters the live view to that node.
- **Sound:** the **Sound** button in the top bar plays a short tone for a public channel message, another channel, a direct message passing, a new node, every announce, a page request, a MeshCore direct or channel message, and a link going up or down. Switch each type on or off and set the volume; the choices are saved in this browser only, and the page title counts missed alerts while the tab is in the background. Sounds are rate limited, so a flood of announces does not become a buzz. The browser plays sound after the first click on the page.
- **Destinations:** where traffic goes: per address the messages, file pieces and post office packets towards it, route searches and key requests for it, receipts, last route.
- **Routes & repeaters:** route-length and hop histograms; every repeater path ID seen on routes with how often, how often as the first repeater after the sender, average position, and the node behind it.
- **Delivery & latency:** for direct messages passing through, the time until their receipt passes back (median, 90 %, slowest, against hops), the share with a receipt, and route search times against route length.
- **Journeys & carry:** carried messages (handoffs seen, messages carried, delivered notices, time from the first handoff seen to the notice), the time mail waited at this server's post office, and a journey per direct message: every time it, a carried copy, its mail entry or its receipt passed here, with link, hops, route or handoff (giver → taker, tokens, lifetime left) and the time between steps. The sender is never known (it is inside the encrypted message), and only what passes this server is seen.
- **Radio & modem:** the attached modem's own counters every 30 s (radio rx/tx and errors, channel busy, duty cycle, airtime, RSSI, SNR, noise floor, battery, memory, queue, crashes), the radio settings, SNR and packet-size histograms, radio neighbours.
- **Links, Backbone (DHT), Post office, Counters, Log:** per-link packet mix, DHT operations, nodes and records, mail waiting and post office operations, packets by type, router decisions and counters, regions, and the server log.

Totals, histograms, the 24-hour series and the census are saved to `telemetry.json` every 5 minutes and kept across restarts.

**Settings in the dashboard.** The *Settings* tab sets the public address, backbone port, peers, DNS seeds, minimum links, regions, strict regions, post office and quota, relay, LoRa modem and trunks, and the dashboard address, and changes the admin password. "Save and restart" writes `settings.txt` in the data folder (validated first) and restarts the server; the login survives the restart (sessions are kept as hashes in `sessions.txt`). Options given on the command line or in the start script win and are shown in the fields. The command line is only needed for the very first start.

**Installing on Debian, Ubuntu or Arch Linux**

```text
curl -fsSL https://raw.githubusercontent.com/trixxor/maarse/main/scripts/install-server.sh -o install-server.sh
sudo bash install-server.sh
```

The script detects `apt` or `pacman` and installs the packages and Rust (on Arch it first runs a full `pacman -Syu`; the system user joins `uucp` instead of `dialout`), builds `maarse-server` from source (5-15 minutes the first time; on a small VPS without swap it offers a 2 GB swap file), and asks for the public address, port, peers, DNS seed, regions, post office and quota, relay, a USB LoRa modem if one is plugged in, and how to reach the dashboard (HTTPS through Caddy with Let's Encrypt, an SSH tunnel, or plain HTTP). It saves the answers in `/var/lib/maarse-server/settings.txt` (one option per line, as on the command line) and the service itself runs without options. An older install that kept `MAARSE_ARGS` in `/etc/default/maarse-server` is moved into `settings.txt` automatically on the next update (the old file is renamed `.migrated`). Every setting can be changed in the dashboard (Settings tab; **Other options** takes any option that has no field of its own) or by editing `settings.txt`, then restarting the service. It sets the admin password (yours or a random one, shown once), creates the system user `maarse`, installs a hardened systemd service that starts at boot, and opens the ports in ufw if it is active. Files: `/usr/local/bin/maarse-server`, options in `/etc/default/maarse-server`, data in `/var/lib/maarse-server`, a restore counter in `/var/lib/maarse-server-state` (see *Backup and recovery phrase*), source in `/opt/maarse/src`. Run it again to update; the settings are kept unless you choose to change them.

**Running it**

```text
maarse-server --public-addr server.example.org:4242 [--peer other-server:4242] [--seed-dns seed.example.org]
```

Or fill in the settings at the top of `scripts/start-server.bat` (Windows) or `scripts/start-server.sh` (Linux) and run it: public address, port, peers, DNS seed, regions, dashboard address, admin password, optional modem and data folder. It uses `maarse-server.exe` next to the script, or the one built in the repository (building it the first time).

`--public-addr` is required. Bind the backbone to the chosen interface with `--listen` and allow that port only where needed. Keep the dashboard on loopback behind an HTTPS proxy or tunnel. As a service: Linux `packaging/systemd/maarse-server.service` (instructions at the top; settings in `settings.txt` in the data folder, which the dashboard edits); Windows from an elevated PowerShell: `.\packaging\windows\install-service.ps1 -Server -HostArgs '--listen 0.0.0.0:4242 --public-addr server.example.org:4242'`. Test: `python tools/server_test.py` (two hosts behind "NAT" write to each other through a server, the dashboard needs the login, a second server finds the first again after a restart).

## Wi-Fi backbone on ESP32-S3 nodes

A Heltec V4 or XIAO ESP32-S3 can join a Wi-Fi network (for example a phone hotspot on a hilltop) and keep a TCP backbone link to a maarse-host. Everyone who can reach the node over LoRa then reaches the rest of the network: the home host, the DHT and anyone behind it.

- **Setup:** connect to the node over USB or Bluetooth, open *Radio* in the web client and fill in *Wi-Fi backbone*: network name, password and host (`host:port`, port 4242 by default). Saving stores the settings in flash and restarts the node. Leaving the password empty for the same network keeps the saved one.
- **The host side:** a maarse-host listening on an address reachable by the modem, set with `--listen <bind address>:4242`. The node connects *out*, so it works behind a hotspot's NAT, but the host must be reachable from that network: a public address, a forwarded port or a VPN.
- **How it works** (`firmware/esp/src/wifi.rs`): esp-radio's Wi-Fi driver with embassy-net (DHCP, DNS, TCP). Frames are the backbone's `length (u16 LE) | packet`; a host's region greeting is skipped. The node sends every packet over both LoRa and the link and treats packets from the link as a perfect radio link (SNR 10), like maarse-host does with TCP. The router's duplicate filter stops loops. The link reconnects every 5 s after a failure; joining is retried the same way.
- **Edge bridge:** the host's announce carries the role *repeater*, so the node hears a repeater over the link. A node with the role *relay* then becomes an edge bridge for its LoRa group automatically (see "Edge bridge").
- **Protocol:** command `0x28 SetWifi` (`flags | ssid_len ssid | pass_len pass | peer`; flags bit 0 = enabled, bit 1 = LoRa modem mode; local only: it is refused through `Remote`, as it carries the password), `0x29 GetWifi`, and event `0xa6 Wifi` (`flags | state | ip (4) | ssid_len ssid | peer`; state 0 off, 1 joining, 2 online, 3 linked). The password is never sent back. Flash: `WIF1` at offset `0x340` of the settings page. nRF52840 boards and maarse-host answer `SetWifi` with an error.
- **Two modes** (*Mode* in the Wi-Fi form; bit 1 of the flags byte in `SetWifi`): *mesh node* (default) is a node of its own that peers with the host over the backbone and keeps working if the host goes away. *LoRa modem for the host* makes the node the host's antenna over Wi-Fi, like `--serial` over USB: it sends `MM`, then forwards raw LoRa packets with their SNR to the host and sends what the host asks for; it does not route or announce. The host names the link `wifi-modem <address>` and treats it as LoRa (8 KB file limit, no calls). The display shows `<ip> modem`. In both modes the node greets the host at once, so it shows up before it has anything to send.
- **When the link is lost:** as the host's modem the node does not route, announce or send hellos (the host does). If its Wi-Fi or internet link has been down for 60 s, it works as an **ordinary node** with its own identity and saved role: it routes, forwards, announces and sends hellos, so the LoRa group around it keeps working and messages are carried and kept until the link is back. The display shows `no host: node`, and stat 102 is 1. When the link is up again, it is the host's modem again within 5 s. Meanwhile the server keeps mail for the nodes behind the modem in its post office (no receipt within 45 s) and delivers it when they are heard again.
- **Modem at a fixed address:** set the node's Wi-Fi host to `listen:<port>` (e.g. `listen:4243`): the modem then waits for the host instead of connecting out, and the host connects with `--modem-ip <address>:<port>` (again every 10 s if the link drops). Handy for a radio in a mast on the LAN. The modem key applies the same way.
- **Telemetry over Wi-Fi:** a Wi-Fi modem sends its own counters (both `Stats` frames and its radio settings) to the host every 30 s (marker `0x7E` in the snr byte), so the server's *Radio & modem* tab shows the same as for a USB modem.
- **Modem key:** anyone who reaches the backbone port could otherwise send `MM` and be taken for the host's own radio. With `--modem-key <passphrase>` on the host (or *Wi-Fi modem key* in the server's Settings tab) a Wi-Fi modem must prove the same passphrase, set in the node's Wi-Fi form under *Modem key* (the form can **make a random key**; use that, since a recording of the handshake lets a made-up passphrase be guessed offline): the host sends a random challenge and the modem answers with a hash of key and challenge, so the passphrase never crosses the network (`maarse_core::modemauth`). A modem with the wrong key, no key or older firmware is refused and logged. **maarse-server accepts no Wi-Fi modem without a key**; an ordinary maarse-host without `--modem-key` accepts them as before (a LAN). The node keeps the derived key in flash (`MKY1` at offset `0x420`); it is set with the local-only command `0x2d SetModemKey` and never sent back.
- **Devices in the host:** `GET /api/devices` (and *Devices* under host settings in the web client) lists every link: backbone peers, USB modems and Wi-Fi modems, with uptime, packets in and out, last heard and the last SNR from a modem.
- **One radio at a time:** the firmware contains both Bluetooth and Wi-Fi, but runs only one. With Wi-Fi enabled, Bluetooth is not started (the phone app then reaches the node through the host instead). **Hold the PRG button for 3 s** to switch between them (the node saves the choice and restarts), or use `SetWifi` over USB. The heap then only holds one driver (Bluetooth about 34 KB, Wi-Fi about 37 KB), so `coex` is not needed. `--no-default-features --features board-heltec-v4,ble` (or `,wifi`) builds a firmware with just one of them.
- **Display (Heltec V4):** a line with the links in use (`USB`, `BT` connected or `(BT)` advertising, `WiFi`), the IP address in Wi-Fi mode (or `WiFi joining...`, `no host`), and a short note after a long press.
- **RAM (no PSRAM on the Heltec V4):** the node runs in its own task and the router (about 53 KB) has its own static. Before, the main task's future held the whole node (67 KB), and the stack frame that builds it stayed reserved for the whole run; with both radio drivers built in, the stack overflowed 0.2 s after boot. Boot now uses about 45 KB of stack and leaves about 52 KB unused.
- **Safety:** Wi-Fi starts 10 s after boot, so USB is always reachable first. If starting it crashes the board twice in a row, it is skipped (state 10) until the board has run stably for 60 s. Panics are printed over USB (`PANIC: …`). The status page shows free stack and heap and the crash count (keys 87–92).
- **Tested on hardware** (Heltec V4.3, 14 Nov 2026): joins a WPA2 network, gets an address by DHCP, answers ping (6–20 ms), keeps the link to a maarse-host (`LINKED`) and joins again after the access point restarts; switching between Bluetooth and Wi-Fi with the button works both ways. 
- **Host:** backbone links use TCP keepalive (30 s idle, then every 10 s), so a node that drops off its hotspot without closing the link is noticed and the link is closed.

## Other links: serial, KISS and UDP

Besides TCP peers, the serial LoRa modem and Wi-Fi modems, maarse-host can carry Må:rse packets over a few more link types, in the spirit of Reticulum's interfaces. Every flag can be repeated, every link shows up in `GET /api/devices` (kinds `serial-link`, `kiss`, `kiss-tcp`, `udp`) with packets in and out, and the code is in `maarse-host/src/extra_links.rs` with the pure framing in `maarse-host/src/framing.rs`.

**Serial backbone link** (`--serial-link <port>[:baud]`, default 115200 baud). A direct host-to-host link over a serial line: a null-modem cable, two USB-serial adapters, or radio modems that act as a transparent serial pipe. Both ends run `--serial-link`. Framing: `FEND | stuffed(packet | CRC-16/CCITT-FALSE, big endian) | FEND`, with KISS byte stuffing (`0xC0` as `0xDB 0xDC`, `0xDB` as `0xDB 0xDD`). Since `0xC0` never appears inside a frame, the reader resynchronises at the next frame after line noise; frames with a bad CRC, a bad escape or more than the largest packet are dropped. The port is reopened every 3 s after it disappears, like `--serial`.

*Fast or slow:* at **230400 baud or more** the link is named `serial-link fast <port>` and counts as backbone, like TCP (file limit `--max-file`, region hello, calls). Below that it is named `serial-link <port>` and counts as a slow radio link (8 KB file limit; file chunks for a TCP recipient are not sent on it). For a cable between two PCs, give a high baud rate (e.g. `--serial-link COM5:921600`); for a radio modem whose air rate is low, keep the port speed below 230400 even if the USB side could go faster.

**KISS TNC** (`--kiss <port>[:baud]`, default 9600 baud). Talks to a standard KISS TNC: a hardware packet-radio TNC, Direwolf's serial KISS, or an RNode-like KISS device. Every Må:rse packet goes unchanged into a KISS data frame on port 0 (`FEND 0x00 data FEND`, with FEND/FESC/TFEND/TFESC escaping); frames for other ports and command frames are ignored. The TNC does its own checksum on the air, so no CRC is added. Optional parameters are sent to the TNC when the link opens: `--kiss-txdelay <N>` (10 ms units), `--kiss-persist <0-255>`, `--kiss-slottime <N>` (10 ms units). A KISS link counts as a slow radio link.

**KISS over TCP** (`--kiss-tcp <host:port>`), e.g. Direwolf's KISS port: `--kiss-tcp 127.0.0.1:8001`. Same framing and parameters as `--kiss`; reconnects every 5 s.

**Callsign (amateur radio).** On amateur bands the station must identify itself. `--kiss-callsign <CALL[-SSID]>` wraps every packet in an AX.25 UI frame from that callsign to `QST` (control `0x03`, PID `0xF0`), which other packet stations and monitors can show. Received frames then must be AX.25 UI frames (digipeater fields are skipped); the info field is the Må:rse packet. Note that Må:rse payloads are encrypted, which amateur rules in many countries do not allow: check your licence before using KISS on amateur bands.

**APRS gateway** (`--aprs-is <host:port>`, `--aprs-call <CALL[-SSID]>`, optional `--aprs-passcode`, `--aprs-filter`, `--aprs-finest precise|1km|10km`, `--aprs-channel <name>`, `--aprs-kiss`). For a licensed radio amateur. Out: a position that a node shares in its announce goes out as an APRS *object* (`;M<8 hex digits>`, to `APZMRS`) from the gateway operator's callsign, at most once per node per 10 minutes, never a hidden position and never finer than `--aprs-finest` (default 1 km). In: an APRS message addressed to the callsign is posted in the Må:rse channel `--aprs-channel` as `[APRS FROM] text` (the host has to be a member of that channel) and acknowledged on APRS; the same message heard over APRS-IS and the TNC is shown once. Text written in that channel that starts with `@CALL ` goes to that APRS station as plain text (67 ASCII characters per message, at most 20 per 10 minutes); any member of the channel can do this, so choose the channel with that in mind. Without a passcode the gateway only receives. With `--aprs-kiss` an attached KISS TNC (`--kiss`/`--kiss-tcp`) is an APRS port too: APRS frames are AX.25 UI frames to `APZMRS`, and Må:rse's own frames (to `QST`) are kept apart; the Må:rse packets on the same TNC are still encrypted (see the note above). Status (connected, positions sent and kept back, messages) is on the settings page. Stations whose position packets the gateway hears (APRS-IS filter or TNC) are kept in memory (500 at most, 2 hours) and shown read only as the map layer "APRS stations" (violet diamond) in the PC web client and the Android app, through `GET /api/aprs/stations`; nothing is sent because of it. 

**Satellite link** (`--satellite <driver>[:args]`). A link for a message-sized satellite modem: slow, delayed (messages go out only during a pass and arrive minutes later) and paid per message. It is registered as the link `satellite <driver>`, is never backbone, and the node keeps everything but priority traffic off it (`maarse_hostrules::satlink::allowed`): acknowledgements and path responses, routed direct messages, carried messages and mailbox deposits, signed alerts on the bulletin channel, the node's own announce, and a route search it starts itself. Files, channel chatter, floods, scans and tunnel traffic never use it, and a file to a recipient reached over it is refused with an explanation. Packets wait in an outbox ordered by priority (alerts first), are split into modem-sized pieces and are sent within a per-window message budget; a lost piece loses the packet. Only the `sim` driver exists (`sim:role=ground,listen=127.0.0.1:7000` on one host, `sim:role=device,connect=127.0.0.1:7000` on the other, plus `period`, `length`, `offset`, `latency`, `loss`, `seed`, `budget=<messages>/<seconds>`, `up`, `down`); `trillium` gives an error because the modem's interface is not known.

**UDP** (`--udp-listen <addr:port>`, `--udp-peer <host:port>`, `--udp-broadcast <port>`). One Må:rse packet per datagram, prefixed with 7 bytes: magic `4D A5`, version `01` and a random instance id (u32 BE) of the sending socket. Datagrams without the prefix are dropped at once. Every remote address is its own link, `udp <addr>`: configured peers stay, peers learned from received datagrams are forgotten after 3 minutes of silence. UDP links count as backbone (like TCP) and get the same region hello.

- `--udp-listen 0.0.0.0:4243` binds the socket others send to; `--udp-peer host:4243` sends to a peer (without `--udp-listen` an ephemeral port is used, and the peer answers to it).
- `--udp-broadcast 4243` is simple LAN discovery: the host binds port 4243, sends every packet to `255.255.255.255:4243` (link `udp broadcast 4243`) and accepts datagrams from any sender on the LAN, which then become `udp <addr>` peers. A host drops its own broadcasts by the instance id. Peers on the LAN get each packet both by broadcast and unicast; the router's duplicate filter drops the second copy.
- *Loss:* UDP gives no delivery guarantee. Routed packets already have per-hop retransmission and end-to-end acknowledgements, and file chunks are resent until they are acknowledged (see "File limit by route"), so a lost datagram costs a retry, not the message. Floods (announces, channel messages) are not retransmitted on any backbone link, but are heard again from other neighbours or at the next announce.

**Tested** without hardware: the codec (stuffing, CRC, resync after garbage, split reads, AX.25), two links over an in-memory serial pipe with line noise, KISS over TCP against a fake TNC on loopback, two hosts over UDP on 127.0.0.1, and a fuzz target (`cargo test -p maarse-host --release fuzz_link_framing`). 

## Android app (APK)

The app (`android/`) is a native Kotlin/Jetpack Compose app. It has four connection modes:

- **Radio over Bluetooth:** the app is a companion to a Må:rse radio (Nordic UART service), as before.
- **Phone as node:** the whole maarse-host runs inside the app, so the phone is a Må:rse node with its own identity on the backbone. It joins the open backbone by default (`--public`, `--listen off`).
- **Host elsewhere:** follow a maarse-host on another machine (home PC, over VPN) with its access key.
- **Server on this phone:** maarse-server for an old phone on Wi-Fi and a charger (backbone node and post office, dashboard on port 8080). It stops by itself when the phone leaves Wi-Fi or the charger, because mobile networks cannot be reached from outside (CGNAT).

maarse-host is built as a library (`maarse-host/src/lib.rs`, the same `app.rs` as the programs) and embedded through a small JNI crate, `maarse-android`. The app runs it in a foreground service in a process of its own (`:host`), so a fatal error or a settings restart ends only that process. The UI talks to it like the web client does: the companion protocol over WebSocket on `127.0.0.1:47080`, with the access key (`--require-key`, because every app on a phone can reach 127.0.0.1). Its settings are `settings.txt` in the app's data folder, edited on the Settings page. A second foreground service keeps the connection while the screen is off, and messages and alerts arrive as Android notifications (severe, actual alerts on their own loud channel).

`python tools/build_apk.py` builds `dist/maarse.apk` with Gradle (`android/gradlew assembleRelease`); Gradle builds the native library with cargo-ndk first. Needs the Android SDK (platform 35, NDK 27.2.12479018 in `<sdk>/ndk/`), a JDK 17+, Rust with the `aarch64-linux-android` target (and `x86_64-linux-android` only for emulator builds, see below), and `cargo install cargo-ndk`. The app is built for phones only (arm64-v8a) with the size-tuned Cargo profile `android` (opt-level s, fat LTO) and compressed native libraries, so the release APK is about 16 MB; for an emulator on a PC build with `-Pmaarse.x86=true` (or `MAARSE_X86=1`), which adds x86_64 and about doubles the size. The APK is signed with the debug key, or with the release key from `tools/release.py`. The app and the host show the number in `version.txt`, or `MAARSE_VERSION` when it is set (see Releases). Install with `adb install dist/maarse.apk` or by opening the file on the phone (allow unknown sources).

Files and pictures (pictures are made small enough for LoRa), voice messages (Codec2 through `maarse-voice` over JNI, the same `audio/x-codec2` format as the web client) and calls (Opus with Android's MediaCodec, the web client's call frames, only over the internet) work in the app. **Map (2026-11-29):** the app's Map tab draws roads from OpenFreeMap online, or from a map of Denmark that the person chooses to download (**Use without internet**: Overview about 22 MB or Detailed about 185 MB, checked against the checksum, deletable); with neither it shows the plain grid. **USB radio (2026-12-05):** a Må:rse radio on the phone's USB port (OTG cable) can be chosen like a Bluetooth radio, as the node (**Through my radio only**) or as the LoRa modem of the phone node or server (**Use my radio as LoRa modem**); the picker lists cable radios first. **From 0.9.22:** in **How this phone connects**, choosing a radio for the way that is in use connects it at once (a phone node or server also switches **Use my radio as LoRa modem** on); for a way not yet in use it waits for **Connect**, so choosing a radio never changes how the phone connects. It speaks the same framed protocol as over Bluetooth through a CDC-ACM serial port (`UsbRadio.kt`). Android asks once for access to the radio. The modem option now also works in **Server on this phone**. **Your pages (2026-12-05):** You > Your pages (before: Share pages) on the phone and in the PC client. **Import files** and **Import a folder** copy page files (.mu, pictures) into the host's `pages/` folder with the same rules as the host's file manager (names of letters, digits, `-`, `_`, `.`; at most 2 MB). On the phone a computer can also put files in `Android/data/com.nullkit.dk.maarse/files/pages` over a USB cable; they are copied in when the app starts and when the page opens. This works in both phone node and server mode. **Server on this phone:** unless settings.txt says otherwise it uses the phone's own Wi-Fi address as `--public-addr` (port 4242) and listens on `0.0.0.0` for the dashboard (8080, admin login) and the backbone (4242); from outside the home network the router must forward 4242. Switching between phone node and server restarts the host process. **Announce now on the server (2026-12-05):** the maarse-server dashboard has an "Announce now" button on the Backbone tab (`POST /api/announce`, admin login and same-origin only). It sends a fresh announce on every link, to test whether a server reaches the radio network through a repeater. It is logged as an admin action.

**Radio on this computer (2026-12-05):** the PC client page "How this computer connects" has a card "Radio on this computer": choose the radio in the list and the host uses it as its antenna at once (no separate button, from 0.9.22) (`--serial <port>` in settings.txt, the host restarts); no role is asked, the computer stays the node. The list comes from `GET /api/radios` (maarse-host): USB serial ports only, each with the name its owner gave the radio. A port the host uses shows the name read over the live link (the modem answers `GetName`); a free port is opened for about a second (DTR on, RTS off) and asked the same, cached for 15 s. A port that does not answer is shown by its port name.

**Not in the app yet** (use the web client): the alert issuing form. Remote administration of another Må:rse node (status, neighbours, radio settings) is on the contact page under **Manage this node**. Firmware updates for the radios attached to the phone's node or a home computer are in **You > Radio > Firmware**; updating a radio that is only connected over Bluetooth (no host) is still done in the web client or over USB.

### ATAK on Android (2026-12-05, from 0.9.23)

You > ATAK (under "Other apps") switches on a bridge between the app and ATAK on the same phone (loopback UDP in, TCP out, Cursor on Target). Contacts with a position, favourites and nicknamed contacts appear on ATAK's map; direct messages go both ways; ATAK's position can be the shared position. Group channels are not bridged, and CoT is never sent over LoRa. Steps and limits: [How to use Må:rse with ATAK](guides/atak.md). Android only; tried against ATAK-CIV 5.6.0.12 on one phone.

### Android Auto (2026-11-29, from 0.9.23)

- **Car screen: a map.** Må:rse is registered as a point-of-interest app (and as a messaging app for its message list). The app draws the map itself (roads, the car, repeaters that share a position, coverage cells) and one bar along the bottom: scale, legend, connection, radio battery, airtime, strongest radio signal, next repeater ahead, and the map's credit. Android Auto draws a one-line panel (a map app must have a panel), the buttons for messages, war driving and the menu, and zoom and recentre buttons. A light or dark map follows the car.
- **Messages.** A list of conversations, unread first, with Android Auto's buttons for reading aloud and answering by voice, and a button for three quick answers. Notifications of direct messages and channels are conversation notifications (read aloud, reply, mark as read) and follow the app's notification settings. A dictated reply longer than one message is cut between words. MeshCore messages are not included.
- **War driving** (coverage mapping). A person starts and stops every trip; it never starts by itself. It is started with the record button in the car, with **Start war driving** on the phone's Map tab (when the War driving layer is on) or on You > Tools > War driving. Every start shows a warning first: what is measured from there on, including the starting point, is meant to be published for everyone to use (CC0). While a trip runs, the radio's neighbours are asked every five seconds (nothing is sent on the air); the position keeps coming while another app is on the screen. "Scan while war driving" (**on** by default) also scans after 200 m, at most every 10 seconds (about every 210 m at 50 km/h and every 310 m at 110 km/h), under a passing name for the trip, and uses airtime: calculated at 110 km/h with three repeaters answering, about 7 % of the channel and 17 % of the car radio's 10 % duty budget. Each answering repeater or anchor is saved with both signals (how we hear it, how it hears us). Where nothing answers **twice in a row**, within 9 seconds each, both places are saved and published as **silent**, which means no node that can answer scans replied (older ones cannot). Silent points need a radio that confirms the scan, so older radio firmware never makes them. **Left out:** nodes that say they move, and repeaters you mark as yours (Scan nearby > "Mine: leave out of war driving"), such as one in your own car.
- **Which node can war drive.** The radio as the node (app: Radio over Bluetooth; web client: USB or Bluetooth), or a node that runs the program with the radio as its modem and travels with it (app: Phone as node with the radio bridge connected; web client: opened on the same computer as maarse-host, at localhost). In the second case **only answers to scans count**, because scans travel by radio only while the neighbour list mixes in what is heard over the internet; messages keep arriving as usual, the radio's signal strength in dBm is unknown, and scanning cannot be switched off. Not for a host somewhere else. Uploading such points needs a server from 2026-11-30 or later: an older one refuses them. A repeater heard for the first time on a trip is announced.
- **The screen** (phone and PC client; from 0.9.23). War driving is a map that fills the page, with the distance, time, covered cells and repeaters heard, and Start/Stop, in a panel beside it (below it on a narrow or upright screen). The nodes that share a position are on the map and can be filtered (All, People, Repeaters, Sensors). Equipment, scanning, sharing and deleting are behind the settings button.
- **Equipment first.** Before the first trip the person enters the antenna, its gain (if known), where it sits and a short note on You > Tools > War driving; the radio reports its board and radio settings. In the car, a trip without this setup offers **Open on the phone**, which posts a notification that opens the page.
- **Coverage maps** (war driving map and main map, phone and PC). Fields are hexagons about 700 m across, larger when zoomed out, never smaller. A field where a scan went out and nothing answered is grey (**No coverage**); a field nobody has measured stays empty. A menu picks the layer: **Best signal**, **Which repeater** (the strongest one, one colour each), **How they hear us** (the best SNR the repeater reported for our scan; fields without a report stay empty), **Dead zones** and **Age**. Those layers show measured data only. Your own map shows a field grey after a single unanswered scan; it is published as silent only after two in a row. One's own layers use what this phone or browser measured itself (the browser keeps its newest 4000 points, the phone keeps what it heard outside a trip for 7 days); the **Shared map** below adds everybody else's. The PC's main map shows the layers on map tiles only, not on the plain offline grid. In the car the map glides between positions while the car moves.
- **Shared map** (optional, off until switched on; phone, car and PC). Everybody's published measurements, fetched from the war driving server as fields and drawn more faintly under one's own: radius 250 m when zoomed in, 5 km when zoomed out. It follows the layer menu; **How they hear us** has no shared data, and the car shows the best signal. It needs internet and shows points one hour after the server received them. On the PC's main map it works also when the own coverage layer is off.
- **What is saved.** Each point is kept on the phone with time, position and where it came from, the repeater or anchor heard, SNR, RSSI, the radio settings and the equipment. Points whose radio settings are not yet known are shown on the map but not saved. A trip keeps at most 10 points in the same field (about 700 m across), each at least 100 m from the others; the first ones are kept. **Save war driving report** writes the latest trip as a CSV file to `Download/Maarse`.
- **Found on this trip.** While a trip runs (and after it, until the next one starts) the War driving page lists every repeater the radio heard: points saved, best signal, the farthest distance it was heard from (when its position is known) and when it was first heard, with statistics on top (repeaters found, new, points, best signal, farthest heard, distance driven) and sorting by newest, strongest or farthest. **NEW** marks a repeater this phone (or browser) had not heard on an earlier trip. A repeater heard only in passing is listed with no point of its own. The phone has a short list on the page and a full page (You > Tools > War driving > Found on this trip); the PC client has the same card with a table. Not in the car, and not yet in the CSV report.
- **Known repeaters on the map.** Fixed repeaters, relays and anchors that the shared server (the war driving server, default nj01) knows a position for, from its public map, are drawn on the phone map, the PC client map and the car map also when no radio is connected. They are fetched at most every ten minutes and kept on the phone; a repeater the radio has heard itself uses its own position.
- **Upload and sharing.** Saved points go to the war driving server (default `https://nj01.dk.eu.maarse.dk`, changeable on You > Tools > War driving) once a minute during a trip, after stopping, and later until the server has taken or refused them. **Others see a point one hour after the server received it** (a server setting); the sender sees their own at once. The page holds the nickname for the top list (empty: anonymous), the top list, **Copy my war driving key** (for the Denmark simulator; whoever has the key can see and delete your points) and **Delete my data** (the latest trip or everything, on the phone and on the server). Requests and limits: [reference/war-driving-api.md](reference/war-driving-api.md).
- **Only repeaters and anchors count.** A person's own radio, a relay and a node whose role is not yet known are never recorded.
- **Only fresh radio measurements.** A point is saved only for a packet the radio received in the last 15 seconds, once per packet, with a position that is current then (the radio's GPS, or a phone fix at most 10 seconds old).
- **Only with the radio as the node.** With the phone as the node the app cannot tell an internet link from a radio one, so it neither saves nor shows war driving points in the car, and saves none on the phone.
- **Emergency message.** In the menu: after a question, the position is sent to the channel `#nød` (joined if needed) and to the favourite people. Only people on that channel or among the favourites get it. It is not an alert to emergency services.
- **Experimental tools** (menu > Experimental), drawn on the car's surface with the same data as the phone's pages: spectrum scanner with waterfall (stops after two minutes; the radio hears nothing meanwhile), two-minute spectrum recording (played back on the phone), signal per neighbour, GPS with sky view, battery and temperature, ping test (ten pings), network crawl and DHT check. Most need a radio; ping test and crawl use airtime.
- **Whose GPS.** The radio's own position is used when it has one. Otherwise the phone's, if **Use the phone's GPS** is on (the default; in the app under sharing your position, and in the car menu). That covers the car map, sharing, war driving, the war driving history, the ping test, the emergency message, the phone map's "You" point and the GPS pages. With it off, only a radio with GPS gives a position; a position already shared stays until sharing is changed. The web client has the same choice (**Use this device's position when the radio has none**, off by default) for its map and for sharing.
- **Menu:** emergency message, save report, show the next repeater, scan while war driving.
- **Limits set by Google:** no tabs over the map, the panel and buttons look as Android Auto draws them, and the app cannot ask for the whole screen (a wide car screen shows a second card beside it unless the person expands the app). A full screen map without a panel is reserved for navigation apps, which must give turn-by-turn directions; Må:rse does not.
- **Private navigation test build.** Built with the environment variable `MAARSE_CAR_NAVIGATION=1`, Må:rse registers as a navigation app: the map has no panel (the unread count and mapping progress move to the bottom bar) and it takes the place of the car's navigation app. Google requires turn-by-turn directions from navigation apps, which Må:rse does not give, so this build is for testing only and must not be released.
- **Google Play bundle.** The APK and the Play bundle have the same package name, `com.nullkit.dk.maarse`. A phone with an older build under `dk.maarse.app` sees the new one as a second app with its own data: move the account with the recovery phrase, then remove the old app. Build the bundle in `android/` with `./gradlew bundleRelease`, then sign it with the release keystore using `jarsigner`. The app targets API 36.
- **Where it can run.** In a real car, an app screen built with the Car App Library appears only when the app was installed from Google Play (internal test track or internal app sharing). Google's templated messaging (the in-car message list) is a beta that Google Play accepts only on internal and closed test tracks. The list stays in every build (project rule), so a release for everyone on Google Play has to wait until Google allows it. Whether Google accepts a mesh coverage map as a point-of-interest app is not known. Google's "unknown sources" developer setting covers message notifications of a directly installed APK, not the car screen.
- **Also changed:** a chat that was left open on a phone that is then put away now gives a notification for new messages.
- **No web client counterpart** for the car screen or the emergency message. War driving itself is also in the web client (see [War driving: web client and map](#war-driving-web-client-and-map-since-0915)).
- **Trying it without a car** (Desktop Head Unit): install "Android Auto Desktop Head Unit Emulator" with the SDK Manager and the app on the phone; in the phone's Android Auto settings tap the version ten times, then choose **Start head unit server** in the menu; connect the phone with USB debugging; run `adb forward tcp:5277 tcp:5277` and then `<sdk>/extras/google/auto/desktop-head-unit.exe`. After installing a new version of the app, close and reopen the head unit.
- **Verified** (unit tests, then a Galaxy S25 with Android 17 and Android Auto 18.1 in the Desktop Head Unit at 800x480 and 1280x720): front page, message list, quick-answer list, menu, switches, emergency question (cancelled, never sent), report with nothing to save, zoom, online map and downloaded map. Starting and stopping mapping was checked with a throwaway build that treated a phone node as trusted. 

## The web client as an app (PWA)

The web client can be installed as an app, so you can use a radio via Bluetooth or USB directly from the phone or computer, without a PC running maarse-host. It also works offline once it has been opened.

- **Android (Chrome):** open the client over https (e.g. from GitHub Pages or another static host) or from maarse-host. Tap the menu ⋮ → **Install app** (or "Add to home screen"), or tap **Install app** in the client. Then connect with **Bluetooth** (nRF nodes) or **USB** (needs a USB OTG cable).
- **Windows, Linux and macOS (Chrome or Edge):** click the install icon in the address bar or **Install app** in the client.
- **iPhone/iPad:** Safari has neither Web Bluetooth nor Web Serial. Only the connection via WebSocket to a maarse-host works (e.g. on a PC or Raspberry Pi on the same network).
- **Notification sounds:** under **Notification sounds** in the side panel, choose a sound for direct messages, channels and mentions: Default, Silent, one of six built-in tones (Ding, Chime, Pop, Drops, Bell, Low) or your own audio file (up to 400 KB, kept in this browser). The sound plays when a message arrives in a chat you are not looking at. Direct messages and mentions have a sound by default; channels are silent until you pick one. The Android app has the same three choices in Settings → App; there you can also pick a sound from the phone. The tones are made by `tools/make_tones.py` (Android) and the `TONES` table in the web client; keep the two equal.
- **Notifications:** tap **Turn on notifications** in the side panel. The client then shows a notification when a direct message or a channel message arrives while it is in the background. The number of unread messages is in the tab title.
- **Updates:** when a new version exists, the client shows "New version – reload".

Offline cache, installation and notifications need the page to be loaded over http(s) (localhost counts as secure). Opened directly as a file (`file://`) the client works as before, just without those things.

**Hosting the client yourself:** put the files in `maarse-client/` (`index.html`, `manifest.webmanifest`, `sw.js`, `icon.svg`, `icon-192.png`, `icon-512.png`) on any static https host, e.g. GitHub Pages. Bump `VERSION` in `sw.js` when the files change, so users are told about the new version (maarse-host does it by itself from the content). The icons are made with `python tools/make_icons.py`.

## Languages

The Android app, the PC web client, the server pages (login and dashboard), the web flasher, the Windows tray app and the Windows installer can be shown in English or Dansk. The language follows the device (Android language, browser language, Windows display language). Under **You > Appearance and language** (web client) or **Settings > App > Language** (Android app) you can choose Automatic, English or Dansk by hand; that choice wins over the device. A text without a translation is shown in English. Host logs, command-line help and the Heltec display stay English; text that people write is never translated.

A language is one file, `i18n/<code>.json`. To add one without rebuilding, put the file in `<data>/i18n/` (the host and the web client); no restart is needed, reload the page. How the files work, how to add a language and how to check them: [i18n.md](i18n.md). Verification: the web client, server pages, host routes and tray build were tried on Windows.

## One inbox on several screens (history on maarse-host)

A maarse-host at home can work as one shared inbox that the phone, the laptop and the desktop follow at the same time. The host stores the message history, and every screen that connects fetches it:

- Stored: received direct messages and channel messages, your own sent messages (from all screens), delivery state (sent, acknowledged, in mailbox) and file metadata (name, type, size). **The content of files is not stored** – a file is only shown on the screens that were connected when it arrived.
- If you send from one screen, the message shows up right away on the others. If you read a conversation on one screen, the unread counter disappears on the others too.
- The client fetches the latest 200 messages on connect, and older ones when you scroll up in a conversation.
- `--history-days N` (default 90) decides how long messages are kept; older ones are deleted at start-up and every hour. `--no-history` turns the history off completely.
- Firmware nodes (Bluetooth/USB) have no history; the client works there as before.

**Privacy:** the messages are end-to-end encrypted on radio and backbone, but the host decrypts them, and the history is stored **unencrypted** in `<data>/history/log.txt`. Anyone with access to the host's disk can read it. Use `--no-history` on a shared machine, and delete the folder to remove the history. The format and the protocol (commands 0x30–0x32, events 0xB0–0xB3) are described in `maarse-host/src/history.rs`.

## Contents

| Part | What |
| --- | --- |
| `docs/protocol-spec.md` | the protocol specification (packet format, routing, cryptography, backbone, companion protocol), extracted from the code. CC-BY 4.0. See [protocol-spec.md](protocol-spec.md). |
| `maarse-core` | packet format, routing engine, route table, duty cycle, companion protocol and content types. `no_std`, without heap. |
| `maarse-crypto` | identities, announces, encryption of direct messages (with forward secrecy sessions, see `ratchet.rs`), channels and file chunks. `no_std`. |
| `maarse-host` | gateway and test node: one file, no installation. |
| `maarse-client` | web client in one HTML file. |
| `maarse-sim` | simulator with a radio model, collisions, duty cycle, a motorway scenario and flood mode for comparison. |
| `maarse-uf2` | makes UF2 files from the firmware (no external tools). |
| `maarse-fuzz` | portable fuzzing of all decoders that read bytes from outside. |
| `firmware/common` | shared firmware logic: node, radio loop, statistics and flash storage (settings and mailbox). |
| `firmware/nrf` | nRF52840 firmware: WisMesh Tag and XIAO nRF52840 + Wio-SX1262, with Bluetooth. |
| `firmware/esp` | ESP32-S3 firmware: Heltec V4 (with OLED) and XIAO ESP32-S3 + Wio-SX1262. |
| `scripts/` | starting the host and building firmware (Windows and Linux). |
| `tools/e2e_test.py` | end-to-end test of three maarse-host nodes. |
| `tools/dht_test.py` | test of the backbone DHT with five hosts. |

## Routing

- Routes are found with a flood through repeaters. The first message travels along in the request and is acknowledged with the reply.
- Repeaters with worse SNR send first, and repeaters with low battery wait longer.
- Flood suppression (a repeater stays quiet when a nearby neighbour with good SNR has sent the same thing), per-hop acknowledgement with retransmission, and end-to-end acknowledgement.
- **Resends and "delivered"** (since 0.9.15): anchors pass resends on instead of dropping them as copies; a reply to an earlier path search confirms only the message that search carried; a repeated acknowledgement counts for a message that is awaited again; a confirmed message is no longer sent again; the expected delivery proof is kept as long as the message is outstanding; and a queued message no longer loses its path search. No packet format changed (protocol-spec 5.2, 5.5, 5.8, 5.10).
- **Route repair:** without an acknowledgement within 20 s the route is forgotten, and the message is sent again with a new path request (up to 2 times). Unanswered path requests are repeated after 20 s (45 s until 2026-11-26; in maarse-sim 20 s with the compact frame gave 2-6 % less airtime and up to 3.5 points more delivered), only 80 % of the path requests a repeater hears are forwarded, and a late reply to an older request still counts.
- **Many messages at once** (radios; since 0.9.15; tried only on radios on a desk, over a good link): messages to one recipient go one after the other. The next is sent when the one before is acknowledged, or after 5 s without an acknowledgement; at most 4 are unacknowledged at a time and at most 6 are sent after the oldest of those. A radio holds at most 24 (8 for a recipient it has no route to) and refuses more with "The queue is full". It also waits with the next command until the reply to it can be queued, and counts a packet it cannot hand to the radio task under "radio dropped". A message that is given up is still not reported (protocol-spec 5.6.1).
- **Mobile nodes** (`mobile = true`) do not trust routes older than 30 s.
- **Local repair:** a repeater whose next hop on a path stops answering (no forward after 4 tries) sends the packet straight to a node further along the path that it has heard in the last 2 minutes, or to the recipient itself, with the dead hop cut out. The dead hop is remembered for 5 minutes (or until heard again), so later packets skip it at once. The packet format is unchanged. `maarse-sim --kill N [--kill-at s]` switches N repeaters off mid-run, and `--repair off` compares with the old behaviour (120 nodes, 3 repeaters killed, 8 seeds: 99.2 % → 99.8 % acked, same airtime).
- **Send priorities** (firmware radio queue, `maarse-core/src/qos.rs`): of the packets that are due, acks, path responses and carry notices go first, then direct messages and bulletins, then channel messages, then fragments (files, voice), and path requests and announces last. A full queue drops the least urgent packet. The flood slot follows the SF (`qos::slot_ms`, about 200 ms at SF9 and 1.3 s at SF12), and the ack timeout (20 s), path request retry interval (20 s) and hop timeout (3 s) grow with it (`qos::scale_timeout`: `base * slot / 200`, never below the base; `Router::set_slot`). The firmware applies this at startup and on every `SetRadio`. In `maarse-sim` (5 seeds each, delivered / acknowledged) the SF slot alone was worse, and only together with scaled timeouts did it help: 120 nodes on 30 km, SF11 79/48 % fixed, 77/43 % SF slot, 90/73 % SF slot + scaled timeouts; SF12 65/26, 59/18, 70/37 %. 200 nodes on 12 km, SF11 94/80, 97/93, 99/96 %; SF12 79/29, 74/47, 86/74 %. SF9 is unchanged (99.7-100 %). Try it with `--slot sf [--timeouts scaled]`.
- **Load control** (experimental, off): `qos::ChannelLoad` measures airtime heard and sent over 60 s, and with `Router::load_control` a node at more than 25 % load originates or forwards at most 6 path requests per minute (`qos::PathQuota`; its own requests wait for the next minute), doubles its flood delay and path retry interval; `qos::announce_interval_ms` gives a longer announce interval. In `maarse-sim --load-control on` (200 nodes on 12 km, scaled timeouts) it helped under stress at SF11 (200 messages: 64 -> 75 % delivered, 36 -> 56 % acknowledged; 400 messages: 39 -> 51 %, 8 -> 22 %) but not at SF12 (43 -> 39 % and 25 -> 25 % delivered), and at normal load it cost deliveries (SF11 120 nodes 90 -> 85 %, SF12 70 -> 59 %; 200 nodes SF12 86 -> 74 %) for 10-20 % less airtime. A 40 % threshold with 10 requests per minute was no better. So the firmware does not use it.
- Roles: `Client`, `Repeater`, `Relay` (forest mode, at most 4 hops) and `Anchor`. Relays carry messages they cannot deliver (4 copies, see *Carry*); repeaters and clients do not.

**Linking a device and the Settings menu (Android and web client).** Account and devices is one place in Settings on both sides, with the same words. On the **new** device choose *Link this device to my account*; it waits ten minutes and shows its address, a QR code and check words (*Copy address* and *Copy link* in the web client). On the **master** choose *Link a device*: the Android app links as soon as it scans the code, and the web client links the pasted address or link with Enter. Both devices then show the same check words. In the Android Settings the connection choice has one home, *How this phone connects* (this phone is the node, through my radio only, my home computer, and server on this phone), and the role has one home, *Role and regions* under *This node*, which shows the current role in the list. Changing the role of a phone node asks first, because the node restarts. *Site* (antenna height, gain and position of a fixed node) only appears for a repeater or an anchor; a phone's own position is shared under *Name and position*.

**Files between linked devices (from 0.9.23).** A picture or file that a contact sends to a person arrives on one of the person's devices; that device then passes a copy on to the person's other devices that it reaches over the internet, and each shows it in the conversation with the contact. Files the person sends from one device are not yet copied to the other devices. A file received from a contact can be opened again from the chat history after a reload: the host keeps it in its `files` folder and serves it to the clients at `GET /api/files/received` (conversation, file name and type; only pictures and sound are shown, everything else is a download). Both devices must run a version with this change. The message is `SIBLING_FILE` (op 13).

**Roles of a host.** A host (the program on a computer, a server, or the node inside the phone app) has the same five roles as a radio: client, repeater, relay, anchor and auto. The rules are the same code (`maarse-core/src/autorole.rs`) in the radio's firmware and in the host, so a role means the same everywhere.

| Role | Forwards for others | What it is for |
|---|---|---|
| Client | no | Sends and receives its own messages. Nobody can depend on it, so it suits a phone. |
| Repeater | yes | Passes messages on, but does not split long paths. A node that is on most of the time. |
| Relay | yes, up to 4 hops | Forest mode: passes messages on a few hops where no repeater is around and carries what it cannot deliver. |
| Anchor | yes | Passes messages on and splits long paths at the host, so a route may be 12 hops on each side of the backbone. A node that is always on the internet. |
| Auto | when needed | A client while a repeater or anchor is in range; a relay when none has been heard for 2 minutes (and an edge bridge for a neighbour without coverage). For a node that is carried around. |

Defaults: the phone app's own node is a **client**, because a phone comes and goes; being a repeater or an anchor is an active choice. A server and a host on a computer are **anchors**, as before. The choice is made in the Android app (Settings, Routing), in the web client (Connections, Routing role) and in the server dashboard (Settings, Routing role). An existing setting is kept; a phone node that has never chosen a role becomes a client when the app is updated. Changing the role restarts the node.
- **Role "auto"** (stored role value 4, for handhelds): automatic forest mode. The node is a client while a repeater or anchor is in range and becomes a relay when none has been in range for 2 minutes (a repeater counts as in range for 5 minutes after it was last heard); after 2 minutes of hearing one again it is a client again. The node logs each switch, and its status reports role 4. In the Denmark simulator (forest and a town with patchy coverage) this beat both "all clients" and "all relays": all relays swamp a town, while auto only turns the handhelds without coverage into relays (see `docs/denmark/README.md`, "Automatic forest mode").
- **Edge bridges in role "auto":** a node that hears a repeater while a neighbor without coverage has no bridge yet becomes a relay for it (after 2 minutes of steady coverage, with chance max(1 / (1 + neighbors that hear a repeater too), 1/4) per 15 s check, so a person on a hill takes the job at once and nodes along a town's coverage edge do not all do it). Nodes without coverage choose one bridge, the nearest one heard announcing (lowest ID among equally near ones), and name it in their announce; a bridge stays while a neighbor names it and steps back 2 minutes after none does. Bridges announce when they take the job and then at the usual interval (earlier software: every 10 minutes); a node with a bridge announces at the long interval and soon after its choice changes. In auto mode the router uses boundary forwarding: a bridge forwards a path request from a covered neighbor not at all, and one from a repeater only when the destination is known to have no coverage. Simulated: forest 97 % delivered (77 % without bridges), town 94 % of messages into and out of the uncovered part (78 %) at 32 % more airtime (`docs/denmark/README.md`, "Edge bridges").

### Edge bridge (relays at the edge of repeater coverage)

A relay that can reach a repeater (say, someone who climbs a hill) is often the group's only way into the repeater network. Normal flood suppression silenced it: it heard the group's own copies of a flood with good SNR, concluded that "the area is covered" and stayed quiet, so about half of all routes were lost.

- **Role field in announces:** app-data field `0x06 | 2 | role | flags` (`maarse-core/src/appdata.rs`). Flag bit 0 (`ROLE_HEARS_REPEATER`) means "I hear a repeater or anchor directly". Older nodes skip the field.
- **Neighbor table:** each neighbor stores its role and its own report, when it last forwarded a flood, and when a repeater was heard echoing it ("covered"). Repeaters and anchors are kept when the table is full.
- **Rule** (`Router::is_edge_bridge`): a relay that hears a repeater and has a recent neighbor that does not (by its own report, or, for older firmware, a forwarding neighbor no repeater has echoed) ignores duplicate floods from non-repeaters. A copy from a repeater still silences it, so it does not add traffic where the repeater already covers the group. Observations expire after 5 minutes (`EDGE_WINDOW_MS`).
- **Simulation** (`maarse-sim --hill`, 10 seeds each): with 10–40 people on 3–8 km and one person on a hill that reaches a repeater 12 km away, delivery to the base rises from 55–82 % to 96–100 %, with less airtime. Where repeaters stand inside the forest, the rule costs 0–3 points of acks and up to about 30 % more airtime with partial coverage; with dense coverage it is close to unchanged. `--suppress legacy` runs the old behaviour for comparison. The simulator does not send announces; it hands each node what a neighbor's announce would say.

### Store-carry-forward ("carry") and the delivered notice

With `carry_copies > 0` (on in firmware for the relay role with 4 copies; off for repeaters and clients, and switched on in a host's settings; `maarse-sim --carry N` to try it), a direct message the router gives up on is carried instead of dropped: the node keeps it with N tokens and hands half of them to new encounters ("binary spray and wait"), and to the destination when it is heard. Copies live 2 hours (in RAM only), after which the message is given up and not carried again (releases up to 0.9.14 could renew the time). If the application sends the same bytes again while they are carried, that is a new send and the 2 hours start from it. Details are in `maarse-core/src/router.rs` ("Carry").

- **Carry packet** (type 11): a one-element path naming the receiving neighbour, payload `tokens (1) | ttl left in s (u16 BE) | from (PathId, u16 BE) | message`. The message stays end-to-end encrypted.
- **Delivery proof** (2026-11-27): "delivered" now means the recipient opened the message. Its acknowledgement carries 8 bytes that only sender and recipient can compute, so a stranger cannot fake it (protocol-spec 5.5). A host sends nothing whose encryption state it cannot save to disk, and ignores a message it has already received.
- **Delivered notice:** when the destination gets a carried message (also a repeated copy), it sends a type 11 packet *without* a path, addressed to `ack_token(message id)` (the same 16-byte token as an ordinary acknowledgement), with the proof as payload and once more without (18 bytes on the air; older nodes send only the empty one). Nodes without the notice drop Carry packets without a path, so it is backward tolerant.
- A carrier that hears the notice deletes its copy, stops handing out copies, passes the notice on once and remembers it for the rest of the copy's lifetime. It repeats it when it meets a neighbour it gave a copy to (or got its copy from), and answers a handoff of a delivered message with the notice instead of storing it. The notice thus walks back along the spray tree to the sender.
- **Sender:** the router reports `Action::CarryAcked { msg_id }`; the host and firmware send companion event `0xa7 CarryAcked` (`msg_id` u64 LE), and the web client shows "delivered (carried)" (history state 4). A sender that gets an ordinary acknowledgement for a message it still carries (the outbox retried it near a repeater) also stops and tells its carriers.
- **Simulation** (10 seeds, 18 people in relay mode, 60 direct messages in 30 min): forest 8 km, delivered 60 → 76 % (4 copies) / 78 % (8 copies) at +9 % / +13 % airtime (+24 % / +29 % without the notice), and acks now follow delivery (74 / 77 % instead of 58 %). Forest 10 km: 30 → 44 / 45 % at +11 % / +15 %. E45, low repeaters every 15 km: 85 → 94 % at +27 % airtime (+150 % without the notice). E45 with a 100 km gap: no gain, +19–36 % airtime.

## Post offices and LoRa trunks (2026-11-16)

For a managed backbone, repeat `--mail-replica-id <32-hex node address>`
to restrict the remote replica pool to operator-approved host identities. Mail
replication and fetches in this mode require mutual DHT authentication with the
selected identity. Use the same replica policy on hosts that post and retrieve
mail. A local post office can still hold its local copy. Without this option
the open-backbone placement policy remains active.

From 0.9.23 a phone or computer reports a message as
waiting in a post office only when another host has confirmed a copy, and shows
*Not delivered yet* until then. It keeps trying (every unacknowledged message is kept
in `outbox.bin` in the data folder from the moment it is sent) and asks for its own mail as radios do. Details: protocol-spec section 8.1.

- **Post offices** (`maarse-core/src/mail.rs`, protocol-spec section 8.1): hosts keep mail for nodes that are offline; radio nodes only carry it. Every node picks the best post office it hears (hellos carry the class) as its home and names it in its announce. A message that has not been acknowledged within 45 s goes to the **sender's** home post office, which keeps it and sends copies to the recipient's three replica hosts (rendezvous hashing over the hosts in the DHT, over TCP). The recipient asks for its mail (`MailSync`, 2 hops) when it starts, regains a post office, sees its ID in a post office's hello ("mail waiting") or every 6 hours; its home post office fetches the copies and delivers. A node that has moved also asks its previous home office, which delivers over LoRa if TCP is down. An office without the backbone retries a delivery after 5, 15 and 35 minutes. In maarse-sim, a traveller who switches off in Aalborg and on again in Roenne gets all of the messages written meanwhile, 14 s after switching on (4 % before post offices); with the internet down and LoRa trunks to Zealand and Bornholm, 98 % arrive before the internet returns (`docs/denmark/README.md`, "Post offices and the journey to Bornholm").
- **LoRa trunks:** `maarse-host --trunk <port>[:baud]` adds a LoRa modem with a directional antenna as a long-distance link (e.g. Aarhus - Zealand, Zealand - Bornholm). It is a backup: routed packets cross only when the trunk is their next hop, alerts always, the host's own hellos and announces, and path or key requests only when TCP cannot reach the other end and the destination is not known on this side (else on a second request). The modem enforces the duty cycle. It uses the same frequency, spreading factor and settings as every other node, so every node can always hear every other; trunks are improved with antennas and smarter software, not other channels. Every 10 minutes each end sends a summary of who is behind it (packet type 15, a Bloom filter), so requests cross only for nodes on the far side.

## Neighbors, contacts and keys (2026-11-16)

- **Quiet repeaters and scan** (since 0.9.15; airtime effect measured in the simulator): nodes no longer say hello every few minutes. A node **scans** instead: a short question that repeaters, anchors and relays in direct range answer within a few seconds, also saying how well they heard it. Scans and answers travel by radio only, never over the internet or a LoRa trunk. It scans after a start, after moving 500 m (GPS), when it needs a path and knows no forwarder, and when its next hop stops forwarding. One ordinary hello still goes out when something important changes (role, edge bridge, mail waiting). **Scan nearby** (Android: You > Network > Neighbours and routes, and Experimental in the car; web client: the Mesh page) shows who answers. **Radios and hosts must be updated to answer**; older ones keep saying hello as before and are understood. In maarse-sim (`tools/sim-experiments/quiet.mjs`) airtime fell by about 30 % nationally and by about 85 % in a network without traffic, with delivery as good or better, except in a patchy town (3.5 points more delivered at 17 % more airtime) and a forest (0.7 points less at 3 % more airtime). The simulator is still more optimistic than real radios (`docs/denmark/README.md`, "Quiet repeaters"). Details: protocol-spec, Hello and Scan.
- **Pinned contacts:** the firmware keeps 128 contacts in RAM. Everyone you write to or receive a message from is pinned (up to 32): never evicted, and the only contacts written to flash, so the flash hardly wears. When the table is full, the oldest contact that is not pinned goes. When all 32 places are taken, the pinned contact unused longest makes room (after 0.9.15; before, the oldest pin however recently used). The order of recent use is kept in RAM and reaches flash when the list is next rewritten. Contacts stored by older firmware are loaded as pinned.
- **Key requests:** a message to a recipient whose key the node does not have waits up to 60 s while the node asks the network (packet type 13); it is sent as soon as the announce comes, or reported as failed. A message from an unknown sender is kept and the sender's key is asked for. A node asked for answers with its announce; a host answers from the announces it keeps.
- **Mobile mode:** a node whose best repeater changes 3 times within 10 minutes (a car passing repeaters) says so in its hellos and announces (role flag bit 3). Routes to and from it are looked up afresh after 5 minutes, and it never acts as an edge bridge; it is off again after 15 minutes without a change.
- **Host:** an anchor by default, so a route may be 12 hops on each side of the backbone; the phone app's own node is a client by default (see *Roles of a host* below). The role is set under **Settings** (**Routing role**), stored in settings.txt as `--role client|repeater|relay|anchor|auto`; the older form `--repeater-role` still means repeater. Every client (the Windows service as well as the Android app) joins the open backbone (nj01) by default: first start writes `--public` to settings.txt, also once for installs that already ran; take it out under **Settings** to stay off it. The service also starts the tray app in the signed-in user's session when none is running (after a self-update, or when the sign-in shortcut did not run), so the icon is there whenever the service is; closing the tray app yourself keeps it closed until the next sign-in. **Bordercast** (after ZRP): a path or key request that arrives over TCP goes out on the host's radio only when the destination was heard over that radio, or on a second request within 2 minutes (`--no-bordercast` puts every request on the air as before). The host keeps every announce it hears and answers key requests heard over its radio. The mailbox was already kept on disk.
- Measured in maarse-sim before and after (all of it together): national 3 % of messages shown today, 96 % after; forest group 67 → 99.5 % delivered; town with patchy coverage 33 → 81 %; car on the E45 65 → 94 %. See `docs/denmark/README.md`, "The whole chain, before and after".

## Smaller and fewer packets (2026-11-16)

- **Announces go 3 hops** (`ANNOUNCE_SCOPE`), not 8; a moving node's announces still go 8. Further away, a node gets a key with a key request when it needs it (answered by the node or a host's cache). In maarse-sim this cut airtime by 16-32 % with the same or better delivery.
- **Expanding ring search** (after AODV): the first path request goes at most 4 hops when the target was heard that close in the last 10 minutes, and everywhere 10 s later if nothing came back.
- **Compressed text:** short chat messages are compressed with a codebook of common Danish and English words (about 56 % of the size), only to nodes whose announce says they can read it (capability field `0x07`).
- **Mail bundles:** a post office with several messages for a node that can read bundles sends them in one packet with one acknowledgement.
- **Proof of work** on key requests, mail syncs and deposits too, so post offices cannot be filled and requests not flooded for free.
- **Radio queue fix:** the firmware no longer queues a second copy of a packet already waiting (behind the duty cycle such copies piled up, and each made the previous hop retransmit again; in maarse-sim the car on the E45 went from 70 % to 96 % delivered).
- Measured all together, against the chain fixes before this round: national 91 → 96 % shown and 34 % less airtime; car 70 → 97 % and 57 % less; the outage journey to Bornholm 83 → 98 % of the mail and 32 % less; forest 99.7 → 99.1 % (unchanged within noise) and 17 % less; town 59 → 61 %. See `docs/denmark/README.md`, "Smaller and fewer packets".

## Announces

The host rejects dated announcements older than seven days
or more than ten minutes ahead of its clock. It preserves the latest accepted
dated timestamp per destination in its data directory and rejects older
statements after restart. A clockless announcement is accepted while the host
has no recent dated statement for that identity. Identical timestamps can
still be observed again. This host policy also applies to announcements
learned from the DHT.

A node tells the network it exists with a signed announce (flooded up to 8
hops). How often:

- **After a start** the first announce goes out 5-35 s later (at random, so
  many nodes that start together after a power cut do not collide), then
  every 15 minutes, so a new or moved node is found quickly.
- **Once it hears a repeater or an anchor** it switches to the interval in
  the radio settings ("Send by itself every", in steps of 15 minutes up to
  about 64 hours; byte 15 of the radio settings, 0 = the default). The default
  is **6 hours for a repeater, relay or anchor and 12 hours for a client**
  (2026-11-30; earlier software: 12 hours for all, and every 10 minutes for an
  edge bridge). The first announce after a start is always sent, and a node
  that becomes an edge bridge announces soon.
- **A host** (`maarse-host`, `maarse-server`, the phone node) announces on
  internet links every 10 minutes, and on its radio at its own interval
  (`--send-every <hours>`, 0.25 to 64, **Send by itself every** under Settings;
  default as above). It passes another node's announce from the internet on to
  the radio at most once per interval unless what it says changed. Something
  that changes (name, shared position) is still announced at once, and so is a
  radio that comes back after 10 minutes or more away. A link that drops and
  returns sooner says nothing (from 0.9.23), and a Bluetooth radio behind the
  phone's bridge counts as there only once it has answered: before this, a link
  that reconnected every 8 s announced every time. Checked with unit tests and a fake bridge. Earlier hosts announced on the radio every
  10 minutes.
- Every interval varies by ±10 % at random, so nodes do not fall into step.
- Contacts heard in announces are kept in flash (up to 63), so a reboot does
  not forget them; a message from a sender not known yet is kept until its
  announce arrives.

Why so rarely: in the Denmark simulator (about 800 nodes, 20 minutes) an
announce every 15 minutes took more airtime than all path requests and
delivery fell from 99 % to 79 %; every 12 hours it was 98 %. See
`docs/denmark/README.md` ("Reboots and known contacts").

## Spam protection (proof of work)

Announces and path requests carry a small proof of work (a "stamp", inspired by Reticulum 1.6), so nobody can flood the net cheaply. The stamp is a nonce such that `SHA-256("maarse/stamp" | version | type | destination | binding | nonce)` has enough leading zero bits. Checking costs one hash.

| Packet | Binding | Difficulty (v1) | nRF52840 (estimate) | PC (measured) |
| --- | --- | --- | --- | --- |
| Announce | identity (destination) + timestamp | 12 bits, 4,096 attempts on average | about 0.3 s | about 0.2 ms |
| Path request | target + reply token | 8 bits, 256 attempts on average | about 20 ms | about 0.01 ms |

- Repeaters and clients drop packets without a valid stamp: they are not handled and not forwarded. They are counted in the statistics as "Without proof of work" (key 77).
- The firmware computes the announce stamp in slices of 256 attempts (about 20 ms) and yields to the executor in between. The path request's stamp is so cheap that the router computes it right away.
- The difficulty is fixed per packet type and stamp version, so it can be raised with a new version. Details in `maarse-core/src/stamp.rs`.

**Change to the packet format (v0.4):** announces and path requests now have 5 extra bytes at the end of the payload: stamp version (1) and nonce (4, big-endian). The largest app data in an announce is therefore 5 bytes smaller (99 bytes). Older nodes without a stamp are not heard by new nodes, and new announces are rejected by old nodes (the length does not fit). The companion frames are unchanged; the app sees announces without the stamp.

## Regions

Channel messages can be kept within an area. A region is a lowercase name, e.g. `dk` or `nordjylland`.

- **Channel with a region:** join `name@region`, e.g. `public@dk` or `#trip@nordjylland`. What you send to the channel is tagged with the region. `#trip` without `@` is global as before. The channel's key depends only on the name, so `#trip` and `#trip@nordjylland` are the same conversation.
- **In the apps ("Area"):** open a channel and tap the area chip next to its name (Android and the PC web client alike). *Who gets your messages?* offers Everywhere, your own region (from your position), Denmark and the other Danish regions, or a name you type. It joins the channel again as `name@area`, so the choice is saved with the channel. The same chip on MeshCore Public and channels sets that channel's MeshCore area (see "Areas of MeshCore channels").
- **Received messages show their area.** The companion event `ChannelReceived` and history items carry the 16-bit region of the packet; the apps turn it into a name by matching the known names (dk, nordjylland, midtjylland, syddanmark, sjaelland, hovedstaden, your channels' areas and your node's regions) and otherwise show *Other area*. When a chat holds messages from at least two areas, chips above the messages filter the open chat (All, each area, No area, Other area); the filter never hides anything in the chat list, notifications or the car. Messages you send show no area label.
- **Nodes with regions:** every node has a list of up to 8 regions it forwards for. Hierarchy is handled by configuration: a repeater in Aalborg has `dk, nordjylland`, one in Aarhus has `dk, østjylland`. A message in `#trip@nordjylland` then reaches all of North Jutland, but stops at the Aarhus repeater; a message in `public@dk` goes through both.
- **Without regions** a node forwards everything, so the net works before anyone has set up regions. With **strict** (`strict`) a node without regions only forwards messages without a region.
- Only **forwarding** is filtered. Messages to your own node are always delivered, and direct messages (which follow routes) are not affected.
- **Setup:** in the web client under *Radio* (comma separated list + "Strict"), or for maarse-host with `--region dk --region nordjylland` and `--strict-region`. Firmware stores the list in flash, maarse-host in `regions.txt`.
- **Backbone:** gateways exchange their regions when a TCP connection comes up, and only send messages with a region to peers that serve the region. A North Jutland gateway and another North Jutland gateway therefore share `#trip@nordjylland` over the internet, while a gateway in Copenhagen only gets `dk` messages.
- **On the air:** bit 0 in the flags byte means "region follows", and the region is 2 bytes (a 16-bit hash of the name) after the path. Packets without a region are unchanged; older firmware does not forward packets with a region.

## Backbone DHT

The backbone TCP listener defaults to loopback. To accept remote backbone,
DHT or incoming modem connections, configure `--listen <bind address>:4242`
explicitly. For a private backbone, bind to the address of an authenticated
VPN interface and use explicit peer or seed endpoints there. Public
deployments still require an operator-selected access and transport policy.

- Kademlia-like, with XOR distance on 16-byte addresses, K = 8 and 3 queries per round.
- An entry says: "address X can be reached via gateway G at host:port". X's signed announce proves its identity. The gateway and endpoint are separate routing data.
- Automatically discovered endpoints must resolve to an eligible public IP. On a private LAN or VPN, configure peers explicitly with `--peer host:port` or add lookup seeds with `--dht host:port`. Use `--dht-allow-private host:port` to permit a discovered gateway without adding it as a seed. A route learned from the DHT cannot replace the endpoint of an existing contact. A stable hostname allows that endpoint's public IP to change without changing the contact record.
- Gateways publish every 30 minutes, and entries expire after 2 hours. If the DHT knows several gateways for the same address, the one with the fewest hops wins.
- When a host sees a path request to an unknown address, it looks the address up. That also happens when a client writes to an unknown address; the message then waits for the answer.
- When the address is found, the host connects directly to the gateway, and ordinary routing takes care of the rest.
- DHT traffic uses the backbone TCP port. The `D7 D9` exchange authenticates both DHT addresses using fresh challenges. Configured endpoints can fall back to the signed-response `D7 D8` or legacy `D7 D7` exchange. This protects identity on the modern DHT exchange. It does not encrypt DHT traffic or authenticate ordinary backbone packet links.
- **Full replication in small nets:** with at most 64 known DHT hosts (`dht::FULL_REPLICA_MAX`), a gateway stores its entries on *every* known host, not only the 8 closest. Every host then holds the whole table: lookups are answered locally, and if the backbone splits, each side keeps its copy until the entries expire (2 hours). When a backbone link comes up, the host republishes all its entries at once, so a healed split learns the other side's addresses again within a maintenance round.
- Mailboxes need no sync after a split: a message waits at the sender's host and its post offices and is delivered when the recipient's announce reaches it again; the duplicate filter stops double delivery.

## Battery and energy-driven routing

The firmware measures the battery every 60 seconds (average of 8 measurements) and sets the router's energy status from the voltage (`maarse-core/src/battery.rs`):

| Voltage | Status | Forwards |
| --- | --- | --- |
| ≥ 3.90 V or USB power | full | everything |
| 3.60–3.90 V | ok | everything, a little later in floods |
| 3.40–3.60 V | low | only direct messages and path requests |
| < 3.40 V | critical | nothing |

The thresholds follow the Li-ion curve (RAK's OCV table in Meshtastic): 3.9 V ≈ 75 %, 3.6 V is the "knee" (≈ 10–15 %), below 3.4 V the cell is almost empty. To go one step up the voltage must be 50 mV above the threshold (hysteresis). Voltage, percent, USB power and energy status are on the status page (keys 49, 85, 82, 81).

| Board | Measurement | Source |
| --- | --- | --- |
| XIAO nRF52840 | P0.31 (AIN7), divider 1 MΩ/510 kΩ (× 2.961), switched on with P0.14 low; 3.0 V reference, 12 bits | Meshtastic `seeed_xiao_nrf52840_kit`, MeshCore `XiaoNrf52Board` |
| WisMesh Tag (RAK4630) | P0.05 (AIN3), divider 1 MΩ/1.5 MΩ (× 1.73); 3.0 V reference, 12 bits | Meshtastic `rak_wismeshtag` |
| Heltec V4 | GPIO1 (ADC1), divider switched on with GPIO37 high, × 5.12 (4.9 × 1.045), 2.5 dB attenuation | Meshtastic `heltec_v4` |
| XIAO ESP32-S3 + Wio | no battery divider: "unknown" | – |

USB power is seen on the nRF52840 in the POWER register (VBUSDETECT); the ESP32 boards report "unknown".

## Diagnostics

The web client has a **Diagnostics** page (the button next to Status/Radio):

- **Ping test** (web client: Diagnostics > Ping test; Android: Experimental > Ping test): sends the trace route below again and again (1-100 pings, 5-600 s apart, default 10 pings every 10 s) and counts the answers: loss, round trip (fastest, average, slowest), hops and the worst SNR out and back for every ping, and a ping with no answer after 30 s counts as lost. With **Record my position with each ping** it adds the position of the phone or browser, shows where pings were answered (green) and lost (red) and the farthest answered ping, measured from the node when it shares its position, otherwise from the first position. **Export CSV** gives one row per ping (`tools/ping_test.mjs` tests the web client's logic). It sends nothing new over the air: each ping is an ordinary trace route, so a ping costs airtime and the first one may include a route search. The **Links** choice (Automatic, LoRa only, TCP only, or LoRa and TCP in turn) uses the optional last byte of the trace command (`via`): a host forgets its route to the target and looks for a new one with the path request and the probe on that kind of link only (for a minute), so the same target can be measured over LoRa and over TCP and compared; in turn mode every second ping uses the other kind and the result shows both side by side. Only a host with both a radio and internet links can do it (otherwise it answers with an error); radio-only nodes ignore the choice.
- **Trace route** (command `0x20`, reply `0xA0`): a `Probe` packet follows the known route (or finds one first), and every repeater appends the SNR it heard the packet with. The target answers along the reverse way, and the repeaters again append their SNR. The result is the SNR for every hop both ways. The packet ID is computed over the fixed part only, so implicit per-hop acknowledgements work as for other packets. Older nodes forward the packet unchanged. Format in `maarse-core/src/diag.rs`.
- **Neighbour list** (`0x21`, reply `0xA1`): nodes heard directly (announces without hops and the previous hop in source paths and path requests) with SNR, RSSI, time and packet count.
- **Noise floor** (status key 80): lora-phy does not give the instantaneous RSSI, so the noise floor is estimated from received packets: N = RSSI − 10·log10(1 + 10^(SNR/10)), moving average.
- **Network crawl** (web client: Diagnostics > Network crawl; Android: Experimental > Network crawl): maps who hears whom. It asks a repeater you administer for its neighbour list over remote control (one small reply), then each neighbour you also administer, and so on, one question at a time with a pause (default 15 s) between them, at most 8 nodes and 3 hops by default. The result lists every link with the SNR as each side hears it and flags links that are uneven (6 dB or more apart) or heard one way only, which usually points at an antenna or a settings problem at one end. Nodes that do not answer (you are not their administrator, or they are out of reach) are listed as such. CSV export.
- **DHT check** (web client: Diagnostics > DHT check; Android: Experimental > DHT check): asks the host (the PC program, a server, or the host built into the app) to check the backbone DHT from its own point of view and answers with one line per finding, each marked info, OK, check or problem: do the DHT contacts answer (and under the identity they should), do the other hosts hold the records this host publishes and agree on where an address is, and does a real lookup from here succeed. It costs a few internet requests and no radio airtime. A radio node connected directly has no DHT and does not answer.

## Managing a repeater in the field (2026-11-26)

An administrator of a node can manage it over LoRa or the internet without a login: every command travels end-to-end encrypted, and the encryption proves which address sent it (the commands carry no separate signature).
Web client: Contacts > the node > Manage. Android: contact page > **Manage this node**.

**Setting the administrators** (at most 4) is done while connected to the node itself (USB or Bluetooth), never over the mesh:
web client: Settings > **Radios, role and regions**; Android: Settings > **Role and regions** (2026-11-27) >
**Administrators of this node**. Enter one address per line and press **Save administrators**; the list replaces the old one,
and nothing is saved if a line is not a 32-character address. Use the address of the device you will manage the node *from*
(its address in Settings, or **Copy address** on its node page), not the node's own, and for linked devices each device's
address, not the account's. A phone that uses the node as its Bluetooth radio *is* that node, so it cannot administer it
from a distance in that mode. Over Bluetooth this needs the node's **Bluetooth code** (next section). 

- **Short status** (the default) asks for about 20 stat keys in one small reply: uptime, role, traffic, errors, queue, signal, noise
  floor, battery, temperature, crashes. **Full status** asks for everything (several replies). **Neighbours** asks for the 8 heard most recently
  neighbours with signal strength. Over LoRa each byte costs airtime and the radio cannot hear while it transmits, so the heavy items are
  asked for only when you press their buttons. An older node answers a short-status request with the full status.
- **Radio change on trial.** A radio change sent to another node is only tried: the node uses the new settings for 5 minutes but does not
  save them. Press **Confirm and save** (the client keeps trying every 15 seconds) and it saves them; if nothing arrives in time, the node goes back to
  its old settings, also after a reboot. Your own radio must hear the node on the new settings: **Switch my radio to these settings too**
  saves them on your radio. An older node saves a remote change at once. Specification: `docs/remote-repeater-info.md` and protocol spec 9.7.
- Not built: a repeater that pushes its status to a TCP host by itself (to be looked at later).

## Updating firmware, guided (from 0.9.19)

The **Firmware** page (web client and Android app, same steps and wording) shows two choices: **Update my radio** (when a radio is connected) and **Update a repeater**. Each screen asks for one thing.

**A repeater** (for example up a mast). Have your own radio connected by USB or Bluetooth to your computer or phone (the phone as node, or your home computer). You must be one of the repeater's administrators.

1. Choose the repeater. The list holds the repeaters heard directly, with how well each one is heard; others that are known are behind **Show repeaters further away** (all are listed at once if none is heard directly).
2. The app checks your radio, asks the repeater for its version and kind, and fetches the latest release. It then says "Already up to date", "New version available", or what is wrong and the one thing to do.
3. Stand within about 20 metres and press **Start update**. It takes a few minutes and the repeater is offline meanwhile. Under **Send speed**, **Fast** (200 kbps) is recommended and preselected; **Slower** (100 kbps) copes better with a weak signal. If the fast one fails, the app says to choose the slower one; what was already sent is kept.
4. A progress bar shows the time left. **Stop** is there while the firmware is being sent.
5. The result: the repeater is updated, or nothing was changed (with the reason). If everything was sent but the repeater did not report back, the app says it could not confirm the update.

**My radio** follows the same pattern. If a new version is still on trial, the screen offers **Keep this version** or **Go back to the old version**.

Just after a radio is connected the page says **Connecting to your radio…** until the radio has answered (from 0.9.23; tried in a headless browser and unit tests).

**Other nodes keep sending during an update.** Nodes nearby, among them computers and repeaters that pass traffic on, do not know that an update is running and use the same frequency and, for the sending radio's own relaying, the same hourly airtime. The update sends lost parts again, but a busy channel or a sending radio that has relayed a lot can make it slower or have it refused for lack of airtime. For the least disturbance, update from a radio that is not also relaying much.

**Advanced**, collapsed at the bottom, holds your own build files, the latest release found, the versions of your radios and the host's last message. In the web client it also holds the direct update with files.

Measured through these screens (web client, 10 Dec 2026, the repeater reached only over radio, 100 kbps, the default, each radio at its own configured power): a Heltec V4 on the same desk took 143 s of sending and 5 minutes from **Start update** to "The repeater is updated"; a XIAO nRF52840 20 metres away in another room took about 55 s of sending and under 3 minutes. Most of the rest is the restart and reaching the repeater again. The 10 % duty-cycle limit is shared with ordinary traffic and allows about 2 Heltec updates an hour from one radio, fewer if the radio relays a lot. A repeater set to a very low transmit power is reached over LoRa but not by the fast update.  A radio reached through a Wi-Fi modem link cannot be the sender. From 0.9.22 the repeater reports to the administrator who started the update as soon as it runs again, and the host confirms at once. On the desk this took 13 s (Heltec V4) and 41 s (XIAO nRF52840) from the last data to the confirmed firmware, one run each. From the Android app (phone as node, a Heltec V4 over Bluetooth as sender, a XIAO nRF52840 on the same desk as target), "The repeater is updated" came 97 s after **Start update** with **Fast**, and 105 s with the latest release fetched from GitHub; **Slower** and **Stop** followed by **Try again** also worked. With a WisMesh Tag as sender or target the same was done once or twice per case, all successful. These runs used builds made before the 0.9.22 release; the released files were not used for them. **Known fault in 0.9.22:** a WisMesh Tag on a USB cable could not send a whole repeater update (2 of 2 tries failed): it loses USB data now and then, and the sending radio then repeated the damaged block. Fixed in 0.9.23 in the host and the firmware; two full updates from a Tag over USB with the fixed host succeeded. A second round on 10 Dec 2026 also covered a lost report and lost confirmations (injected in the repeater, not on the air), a rollback that the repeater reported itself, a restart just before **Start update** and a repeater 20 metres away. 

## Bluetooth code (2026-11-27)

Tried on a Heltec V4 with an Android 16 phone: pairing with the factory code, choosing a code, reconnecting after a
restart of the radio, using the radio as the phone's modem, and a code changed over USB. Between a Heltec and a WisMesh
Tag over LoRa: reading the state and refusing the factory code. 

Every radio node requires a 6-digit code over Bluetooth. A new node, and a node that has just been updated to this
version, has the factory code **123456**, the same on every board. While it has the factory code, a Bluetooth client can
only choose a new one: no messages, settings or administrators. USB works as before.

- **First use:** the web client (USB or Bluetooth) and the Android app ask for your own code as soon as they connect to
  a node with the factory code. 123456 cannot be chosen again. The device that sets the code over Bluetooth stays paired.
- **Choose it right after flashing, preferably over USB:** until then anyone within Bluetooth range can use 123456 to
  choose the code first. If that happens, set a new one over USB.
- **Change it** while connected to the node: web client Settings > **Radios, role and regions** > **Bluetooth code**;
  Android: Settings > **Role and regions** > **Bluetooth code**. The node never shows or sends the code.
- **Change it from afar** as administrator: Contacts > the node > **Manage** (web), **Manage this node** (Android). The
  command travels end-to-end encrypted.
- **Pairing:** the phone or computer asks for the code when it connects. Before the Android app pairs with a radio it does not know, and on the web client's connection page, the factory code 123456 is named (from 0.9.22), because the system's own pairing window may suggest 0000 or 1234. Up to 4 devices are remembered. If a computer
  does not ask by itself, pair the node in its Bluetooth settings first.
- **Pairing that fails** (from 0.9.23): after a wrong code, a code typed too late or a dismissed request, the Android
  app and the web client let go of the radio, so it can be found again, and say "The radio did not pair" with **Try
  again** and **Not now**. The app tries that radio again only when asked (or after a new start). The web client can
  take up to a minute to notice, and cannot see which of the three it was. 
- **After a change** the other paired devices are forgotten. On such a device you have to remove ("forget") the old
  pairing in its Bluetooth settings before it connects again; the Android app says so.
- **Forgotten code:** set a new one over USB, or remotely as administrator.
- **Older apps** can pair with the code but cannot choose one: update the web client and the app together with the
  firmware.
- **Guessing:** after 3 failed pairings new pairings are refused for 10 s, then twice as long each time, up to 1 hour.
  Paired devices still connect. A 6-digit code is not a strong secret against someone who records or interferes with the
  pairing itself; set the code where no stranger is nearby.
- **Cost:** about 50 KB of firmware. On the nRF52840 boards only a few KB of the app area are left.

## Firmware: restart by itself and faster Bluetooth (2026-11-27, firmware 0.9.12)

- **Watchdog (all boards).** A hardware watchdog restarts the radio if the node loop or the radio loop stops coming round, for
  example when the LoRa chip stops answering. Each loop announces how long it may wait and has 30 s on top; the watchdog's own
  timeout is 60 s, so a hang ends in a restart after about 1.5 to 2 minutes (longer if the loop was waiting, e.g. for the duty cycle).
  Sensor nodes asleep and boards without a working radio are not restarted for being quiet (`firmware/common/src/health.rs`).
- **Panics (nRF52840).** A panic or hardware fault now restarts the board, as it already did on the ESP32-S3. Before, the node
  stood still until someone pressed reset.
- **nRF52840 and older firmware.** The nRF watchdog cannot be stopped once started and survives a software restart. The UF2
  bootloader feeds it while it waits for a file. Installing a firmware **older** than this one over the air therefore gives one
  extra restart within a minute, after which it runs as before.
- **After a USB flash (nRF52840).** The first start after copying a `.uf2` file hangs, with old and new firmware alike (cause
  not found). The watchdog now restarts the board, so USB comes back by itself after about a minute instead of after a press on
  reset.
- **ESP32-S3.** A radio that does not answer at start-up is given 3 s, as on nRF52840, so USB and Bluetooth still come up.
- **Bluetooth.** Radios send notifications as large as the connection allows (up to 244 bytes) instead of 20. Clients need no
  change.
- **Heltec V4 display.** The display bus runs at 400 kHz and the picture is sent only when it changes, so the rest of the node
  waits much less for it.
- **Size.** On the nRF52840 the Bluetooth packet pool no longer takes 4 KB of the app area (`firmware/vendor/trouble-host`);
  the ESP32-S3 build uses compact SHA-2 code and is about 40 KB smaller in all.
- **Verified** on a Heltec V4, a WisMesh Tag and a XIAO nRF52840 (27 November 2026): start-up, messages with delivery proof over
  LoRa, no unwanted restarts in 6 to 25 minutes of running, and on the Heltec a restart by the watchdog from a test build whose
  radio loop hangs on purpose. 

## Firmware: smaller nRF52840 image (since 0.9.15)

Applies to firmware 0.9.15 and later, WisMesh Tag and XIAO nRF52840 only; the ESP32-S3 builds do not use the
changed settings or code. Built and measured on a PC; the images run on a WisMesh Tag and a XIAO nRF52840.

- **Why:** the XIAO image had under 1 KB left of the 397,312 byte app area (396,544 to 396,800 bytes, depending on the
  build folder), so further fixes did not fit.
- **No change** to features, protocol, stored settings, Bluetooth pairings or over-the-air updates.
- **Compiler:** inline threshold 10 instead of 5 (`firmware/nrf/.cargo/config.toml`). A build that sets the `RUSTFLAGS`
  environment variable replaces these flags and gets a larger image.
- **Bluetooth library** (`firmware/vendor/trouble-host`): the pairing code for the central role is no longer built in.
  A radio only accepts connections, so it never takes that role. The pairing code's random generator is ChaCha20
  instead of ChaCha12, still seeded from the Bluetooth controller at every start.

## Firmware: settings survive a power cut (since 0.9.15)

Applies to firmware 0.9.15 and later, all boards.

- **Before:** every save erased the only settings page and wrote it again. A power cut in between could leave the node
  without its identity, and it then made a new one: a new address, no administrators, no mail keys.
- **Now:** the settings are written first to a spare sector (nRF52840 `0xEF000`, ESP32-S3 `0x216000`) with a checksum and a
  "pending" mark, then to the settings page, which is read back before the mark is cleared. After a power cut the node has the
  old settings or the new ones, never a mix (`firmware/common/src/storage.rs`). The same covers identity, radio settings,
  administrators, role, regions, name, Wi-Fi, Bluetooth pairing, mail keys and remote command counters. A save now erases two
  sectors instead of one.
- **Damaged settings page.** A page that holds radio settings, administrators, remote command counters or mail keys but no
  identity (and no usable spare sector), or that cannot be read, is not overwritten: the node runs with a temporary identity
  that changes at every restart and cannot save settings until the identity is set again from the web client (which replaces
  the page; the Android app cannot do this, and the node logs nothing about it). A damaged page that holds only other
  settings (such as name or Wi-Fi) is given a new identity.
- **Update from older firmware.** Nothing is converted: the settings page keeps its format, and the spare sector is filled by
  the first save. Identity and settings are kept.
- **Downgrade.** Older firmware reads the same settings page and ignores the spare sector, so identity and settings are kept
  (and the old risk returns). After upgrading again, what the older firmware saved applies. One exception: if power was cut in
  the middle of a save, start the new firmware once before downgrading. The spare sector keeps a second copy of the identity
  key and mail keys; older firmware does not update that copy, so it can hold older mail keys until the next save by the new
  firmware. "Erase everything on the radio" in the USB flashers removes both.
- **Not covered:** the sensor sector (recipe, owners, state, replay guard), the known contacts sector and the compaction of
  the radio's mailbox are still erased and rewritten in place; a power cut during those writes can lose their contents.

## Plain status, node types and MeshCore in the node list (2026-11-27)

- **Status in everyday words.** The web client's Status page and the Android Mesh page lead with the radio's battery and a card **In short**
  (what the node works as, how long it has run, the last signal, airtime, radios heard, packets passed on, temperature). The remote
  Manage page does the same on both. Technical numbers are under **Details** (web client; Android Manage) or **All numbers** (Android Mesh).
- **Battery.** A radio that reports its power source but no voltage is shown as having no battery reading; if that part of a remote
  status has not arrived, the page says so. On a XIAO nRF52840 only a battery on the board's own BAT pads is measured; power fed in
  through the 5 V or 3V3 pins (for example from a solar charger) is not. New radio firmware puts the battery in the first reply of a
  remote status and in the short status.
- **Node types.** Hosts and radios now pass a node's role and person claim on to the clients, so nodes show as **Repeater** or
  **Person** instead of **Node**. This needs the new PC program or app; a radio you connect to directly needs the new firmware. A node's
  type appears at its next announce.
- **Show MeshCore.** A switch above the node list (web client and Android) leaves MeshCore nodes out of every filter except MeshCore.
  It is remembered on the device.

## Status page: radio connection, data and GPS

The **Status** page (You › Network › Status in the web client, You › Network › All numbers in the Android app) starts with three plain cards before the table of numbers:

- **LoRa radio**: connected or not. On a host the card says how the radio is connected (USB, Bluetooth, Wi-Fi), for how long, and when it last sent anything. When a radio is set up but cannot be opened, it says NOT connected and gives the reason from the operating system (for example the port is held by another program); the host retries every 3 seconds. The list comes from `/api/devices`, which now also has a `down` array.
- **Data sent through the radio**: LoRa packets, bytes and airtime, and, from the radio itself, Bluetooth state and bytes and USB bytes. Counters are since the radio started. The host asks each USB or Bluetooth modem for its numbers every 10 seconds.
- **This radio moves (car, bike, backpack)** (from 0.9.23; next to position sharing and in the setup guide, off by default): the node always counts as on the way, with or without GPS. It says so in its hellos and announces, others renew routes to it more often, and in role auto it does not act as an edge bridge. Without the setting a node counts as moving when its position (its own GPS or the phone's) has moved 300 m within the last 15 minutes, or when its best repeater keeps changing; the position part needs position sharing to be on.
- **Carry messages for others** (from 0.9.23; a phone or computer that is the node, off by default): the host keeps messages for people who cannot be reached, for up to 2 hours and at most 128 at a time, and hands copies to the destination or to neighbours that move, as a relay radio does. It cannot read them. A radio carries by its role instead.
- **A new radio starts in role auto** (from 0.9.23; before: repeater). A radio whose role was ever chosen keeps it.
- **GPS** (boards with a GPS module, the RAK WisMesh Tag): state (off, silent, searching, has a position), satellites in use and in view, time since the last position, bytes received from the module and the position. The GPS is switched on only while position sharing is on; with sharing off the card says so. The position also appears on the Map as "You (GPS)", exact and not rounded, and is sent only to a directly attached companion, never to a remote administrator.

**Radio tones and battery**. A radio with a buzzer (RAK WisMesh Tag) plays a tone of up to 5 seconds for a notification. Each kind has its own choice: direct message, mention, private group, channel, sensor alarm, official warning, "Are you OK?" and MeshCore message; a choice is a built-in tone, one of 8 own tones, or silence. **Radio tones** (web and Android, under **My radio**; shown only when the connected radio answers that it has a buzzer) sets the choice and lists built-in and own tones together and opens a tone in a simple grid; bringing in ringtone text (RTTTL) or a MIDI file works too (the highest note at each moment, cut at 5 s). One switch, **Play on**, decides where every play button and square sounds: this computer (this phone) or the radio; the choice is kept on the device. The tones are stored on the radio. When the radio is the node it picks the tone itself for direct messages, mentions and channel messages, also with a phone or PC attached; a sensor alarm or warning that reaches it as a message sounds as that message. When a phone or PC is the node, the host asks for the tone (messages, groups, mentions, sensor alarms, official warnings), and the app asks for the "Are you OK?" warning and MeshCore messages, so those two need the app running. At most one tone every 2 seconds, alarms and warnings excepted; those also break into a tone that is playing. A button press stops a tone, a double click mutes all tones until the radio restarts. Turn off the host's and apps' requests with **Silence the radio's beeper** (`--radio-quiet`). The top card of the status page shows the radio's battery as a percentage, voltage and bar, red below 20 %.

Status keys 103-117 in `docs/protocol-spec.md`. Verified: unit tests for the NMEA parser (including satellites in view), builds of the nRF firmware for the tag, the host and the Android app. 

## Experimental (Android, 2026-11-25)

Settings › **Experimental** (beta) holds the tools below. Apart from the three signal tools and Sight's bearing sweep (both below), they only read from the radio:

- **Spectrum and waterfall**: the radio measures the signal strength on 64 frequencies (EU 863-870 MHz in steps of 110 kHz; the tag's radio part is built for 863-928 MHz, so there is no 433 MHz band: a test on the tag showed a higher, flat noise floor there) and the app draws the latest sweep as a line and the last minutes as a waterfall that slides down smoothly. **Live** repeats sweeps (about 5-8 a second on the SX1262, an estimate) and stops by itself after 2 minutes and when you leave the page; **Sweep once** does one. While it sweeps, the radio does not receive messages. Needs the new firmware. Commands `0x3d`/`0xBF`, see the protocol specification.
- **GPS**: sky view with every satellite (in use filled), signal per satellite, height, speed, accuracy (HDOP), position and time from the satellites. Needs the new firmware on a board with a GPS module (RAK WisMesh Tag); the GPS is only on while position sharing is on. Satellites that are used are matched by number only, so with several systems a number can be marked used for the wrong one.
- **Signal per neighbour**: a line per neighbour over 1 hour, 24 hours or 7 days, with a word for the trend.
- **Battery and temperature**: the radio's battery with time left, what uses power, 24 hour and 7 day history with charging marked, and chip temperature. A WisMesh Tag with the new firmware works out the time left itself: an estimate from its 1000 mAh battery and typical currents at first, measured from the fall of the voltage once it has been off power for an hour. What uses power (basic running, listening, sending, GPS) is always an estimate: no board can measure current. With other radios the app estimates the time left from its last 6 hours of history. The PC web client shows the same under Settings, Experimental, Battery.
- **War driving on the map**: a choice on the Map tab (the War driving chip, or Experimental): a dot where the radio heard someone and the position was known then (green strong, amber weak, red barely) and the outline of the reach. Outside a war driving trip the app looks once a minute, with the same rules for freshness, and saves at most one dot per 25 m.

History (battery, temperature, neighbour signals, war driving points) is kept for 7 days in the app's own files on the phone, one value a minute while the app runs and a radio answers; it can be switched off under Experimental. The PC web client has the Spectrum and Recordings pages (below) and a Battery tab without history; GPS, signal per neighbour, battery history and the war driving dots on the map are not in the web client yet (war driving trips and upload are, see below). 

**Spectrum recordings** (web client and Android app, You › Tools › Spectrum › Record; in the app the saved scans are under Experimental › Recordings): choose 1, 2, 5 or 10 minutes and press Record. The radio sweeps the whole time, so it hears no messages meanwhile. The result is a small file (a few hundred bytes for 5 minutes) saved in the browser under Recordings, with the player: a picture of the band over time, the spectrum at the chosen moment, what stands out (constant carriers, regular bursts, rising noise, pulses) in plain words, and statistics. **Save file** and **Open a file…** move a recording between devices. The file format is in the protocol specification (`MSR2`; files of the first format are still read). The frequencies shown come from the file, so a recording stays readable on any device. **Record on a radio** (web client: You › Tools › Record on a radio; app: Experimental › Recordings): choose the radio connected to this computer or phone, or a repeater you are an administrator of, and a duration (1, 2, 5 or 10 minutes). The radio records on its own, 10 sweeps a second, and hears and sends nothing until it is done (a repeater is out of the network for that time), then sends the finished file (a few hundred bytes) back: over USB or Bluetooth at once, from a repeater over LoRa in a minute or two. The file lands under Recordings. The file has 1 s cells (4 bit each, range coded), so 5 minutes of real, busy band is about 600 bytes. Status 2026-11-26: the format and all three writers and readers are tested against each other (Rust, JavaScript and Kotlin give the same bytes); a recording on a Heltec V4 was made over USB and, through maarse-host and a XIAO as modem, over LoRa (60 s, the file came back and played). The ESP32 takes the memory for a recording from its file buffers, because its stack is what is left of its RAM.

## "Are you OK?" and "A message's journey" (from 0.9.23)

Web client and Android app, You › Tools (Advanced settings view). No firmware or protocol change. For users: [trip tools](user/trip-tools.md). The rules are in `maarse-client/index.html` (between `<trip-tools>` markers), `CheckInRules.kt` and `JourneyRules` in `Journey.kt`; keep the two sides the same.

**Are you OK?** uses only direct messages. Warning at the deadline, alarm 5 minutes later, resent every 5 minutes (3 sends in all) until delivered or kept by a post office; a message still waiting to be sent is not doubled. The messages are written in the sender's language and fit one radio message (148 bytes).

| | Where the clock runs | Stops when |
|---|---|---|
| Android | `AlarmManager.setAlarmClock` (inexact `setAndAllowWhileIdle` without the exact-alarm permission), foreground `NodeService`, boot receiver enabled only during a trip | phone off or empty, app force stopped or closed by a vendor battery saver, no connection |
| Web client | timers in the open page; trip kept in the browser | page closed, computer or tab asleep, no connection. Hidden tabs may be checked only once a minute |

**A message's journey** sends one trace route (`0x20`) per tap, at most every 10 s (60 s after no answer), plus an optional visible test message. A trace result carries no mark for internet legs: a leg is shown as internet when both directions read exactly the host's fixed internet value (+10 dB), except our own first leg when our node is a radio. A radio link that reads +10 dB both ways is therefore shown as internet.

Tests: `tools/trip_tools_test.mjs`, `tools/trip_tools_browser_test.mjs`, `TripToolsTest.kt`. 

## Antenna aiming, range walk, fox hunt (from 0.9.23)

Web client and Android app, You › Tools (Advanced settings view). No firmware change: they use what radios already do. For users: [signal tools](user/signal-tools.md). The rules are in `maarse-client/index.html` (between `<signal-tools>` markers) and `SignalRules.kt`.

| Tool | Method | How often | Stops |
|---|---|---|---|
| Antenna aiming | Scan (`0x48`); the answer gives SNR both ways and RSSI. Repeaters, relays and anchors only. | every 10.5 s | after 10 min, on leaving the page |
| Range walk | Scan under a passing name, so the walk does not announce who is walking. | at most every 15 s and after 30 m | after 2 h, on leaving the page |
| Fox hunt, repeater | Scan, as antenna aiming. | every 10.5 s | after 10 min, on leaving the page |
| Fox hunt, other radio | Trace route (`0x20`). The first one forgets a known way where the node supports it (`via`, hosts only) and may search the network once; an unanswered search is not repeated by itself. | every 10.5 s | after 10 min, on leaving the page, or when the answer comes through another radio |

The meter is the weaker of the two directions, from the SF9 decoding limit upwards. A walk dot is green when both directions are at least 5 dB above that limit, yellow when weaker or when the repeater was only heard answering someone else, red when the scan was sent and not answered within 9 s. A scan the node refuses (it asked less than 10 s ago) makes no dot.

Known limits: the radio firmware ignores `via`, so with a radio as the node fox hunt cannot force a direct search while a way through another radio is known (a probe with a hop limit of zero would need new firmware); a trace answer carries no RSSI.

Verified 2026-12-10: `tools/signal_tools_test.mjs`, `SignalRulesTest`, and `tools/signal_tools_browser_test.mjs` (web client against a pretend radio). 

## Sight: where radios are (from 0.9.33)

You › Tools. No firmware or protocol change. For users: [Sight](user/sight.md). The rules are in `SightRules.kt` and, for the web client, in `maarse-client/index.html` between `<sight>` markers; keep the shared ones the same.

| | Android (**Sight**) | Web client (**Find radios**) |
|---|---|---|
| Radios with a known position | camera view with markers, compass strip, turn left or right | list with distance and direction |
| Bearing to a radio without one | sweep in 12 sectors of 30 degrees | typed in by hand |
| Where two or more bearings cross | map with lines and an uncertainty circle | the same |
| Saved bearings | in the app's own files | in the browser |

Positions come from the node list and the server's public map; our own from the radio's GPS, otherwise the phone or computer. The sweep asks like antenna aiming: a scan (a direct trace route for radios that are not repeaters) at most every 10.5 s, at most 30 times, at most 10 minutes, and only while the page is open. It needs the radio with the person (Bluetooth or USB). Android asks for the camera when Sight is opened; only a preview is shown, nothing is captured, stored or sent. Camera and compass are not required to install.

Verification: `SightRulesTest` and `tools/sight_test.mjs` (rules), a debug compile of the app, and a headless browser run of the web list and crossing against a pretend radio. 

## War driving: web client and map (since 0.9.15)

Recording where a radio hears the network, and sharing it as open data (CC0). The requests, limits and checks are in [reference/war-driving-api.md](reference/war-driving-api.md).

**Web client: You › Tools › War driving.**

- **Only with the radio itself as the node**: the radio connected to the browser over USB or Bluetooth. Connected to a maarse-host, the page says that war driving is not available. A trip ends when the connection to the radio ends or the page is reloaded.
- **Set up first**: the antenna (built-in, stick, magnetic mount, outdoor, other), its gain from -10 to 30 dBi (or empty), where it sits (inside the car, on the roof, outside elsewhere, on foot or bicycle) and a note of at most 60 characters, which is published. The radio reports its board and radio settings.
- **Every start shows the warning** (everything from the starting point on is public and free to use; others see it one hour after upload), with Cancel as the default. War driving never starts by itself. While a trip runs the top bar says so.
- **What is measured**: every 5 s the radio's status and neighbours are asked (nothing is sent on the air). Only a repeater or anchor that is not a person, heard at most 15 s ago, once per packet, with a signal strength; the strongest of them. A neighbour whose short address could be more than one known node is left out. The position is the radio's GPS, otherwise the browser's if **Use this device's position when the radio has none** is on, at most 10 s old. Without a position, the radio's settings or the equipment nothing is saved.
- **Thinning**: in each trip at most 10 points in the same field (hexagon with a corner radius of 400 m, about half a minute of driving at 80 km/h), each at least 100 m from the others. The first ones are kept.
- **Ping** (off by default): a trace route to the nearest known repeater or anchor, at most every 30 s and only after moving 200 m. It uses airtime.
- **Keep the page open and in front.** Browsers slow down or pause pages in the background; the page asks to keep the screen on where the browser can.
- **Upload**: points wait in the browser's database and survive a reload. They are sent once a minute while a trip runs, after stopping, and later until the server has taken or refused them; refused points are counted with the reason. The server address (default `https://nj01.dk.eu.maarse.dk`; plain `http` only to this computer or a private network) and an optional nickname for the top list are set on the page. A taken nickname stops uploads until it is changed or emptied. Clearing the browser's data removes waiting points and the key.
- **Key**: made by the server at the first upload and kept in this browser, one for each server address. **Copy my war driving key** gives it to the Denmark simulator. Whoever has it can see the points before others do and delete them. A lost key cannot be recovered.
- **Delete my data**: the latest trip or everything (also the nickname), waiting here and on the server, after a question. If the server cannot be reached, the waiting points are deleted and the rest can be tried again.
- **Show the top list** shows the all-time list of the server.
- **Differences from the Android app**: the web client has no war driving dots on its map, no CSV report and no car screen.

**Denmark simulator: Real network › War driving** (also opened with `denmark/#wardriving`).

- A layer that can be switched on and off, read from the servers in the **Servers** list. Cells are coloured by the best signal: strong (SNR 0 dB or more), medium (-10 dB or more), weak, grey where there are only silent points. The cells have a corner radius of 5 km or 500 m depending on the zoom, never smaller than a measurement field. Filters for placement and antenna. A click on a cell or on one of your own dots shows a box in the corner of the map and draws a line to each repeater heard there, coloured by signal, with its name, SNR, signal strength, distance and direction on the line and in the box (for a cell: the best signal of each, measured from the middle of the cell; for your own dot: everything heard within 25 m on that trip, and how well each heard you). **Show the whole lines** zooms out to their ends. A line needs the repeater's position from a server's public map; one that shares none is listed without a line. A server built before this sends no signal per repeater, and its lines carry only distance. The box also shows the points, equipment and last date of a cell. Escape or its cross closes it. The Android app and the web client have no such lines. The top list shows this month and all time. A server without war driving is named as such. The history bar does not change the layer.
- **My war driving key** shows one's own points at once as dots (white ring: not visible to others yet), read every 15 s and in full every 5 minutes. The key is kept in the browser's storage, is bound to the chosen server and is sent only to it, in the `Authorization` header. Browser storage on the published page is shared by everything served from the same GitHub Pages address, and the page loads its map library from a public CDN: forget the key on a shared computer.
- The page is static (GitHub Pages): it can only read `https` servers, and a server must answer with the war driving requests' CORS headers.

**Status (2026-11-30).** Checked with `node tools/war_driving_test.mjs` and `node tools/war_driving_map_test.mjs`, and in headless Edge with a simulated radio (real companion frames) and a fake server; the layer and its lines also in headless Edge against a local war driving server with made-up points. 

## Position and telemetry

Position is **not** shared by default, and neither is it by the setup guide (Android and web client), where the place step starts on **Hidden**: sharing is always the person's own choice. Sharing is not limited to friends: the position goes in the announce, so every node that hears it, and the shared server's public map, can see it at the chosen precision. Under You > Name and position (web client; Android: You > Name and position) you can choose the precision (off / about 10 km / about 1 km / precise) and telemetry (battery, uptime, energy status); command `0x22`/`0x23`, reply `0xA2`. The node stores the position, but sends it rounded to the centre of a grid cell (0.1° or 0.01°); only "precise" sends the exact position (the client asks first). The fields are in the announce's app data after the FS field (`0x03` position, `0x04` telemetry, type | length | data, at most 67 of 99 bytes in total, counting the name and role fields), so older nodes ignore them. Received positions and telemetry are shown as a list (event `0xA3`), without maps from outside. Temperature is part of the format, but the nRF52840's TEMP peripheral is owned by Bluetooth (MPSL), so it is not sent yet.

## Alerts (signed public warnings)

Public warnings from trusted issuers, like cell broadcast (EU-Alert) but over the mesh, that anyone can check offline. Format and threat model: protocol-spec section 6.6.1.

- **Unforgeable:** an alert is signed with an **issuer key**, a separate key used only for alerts (never the node identity). A receiving host shows it only if the issuer key is trusted (`--bulletin-key <hex>`) or has a certificate signed by a trusted root key (`--alert-root <hex>`). A certificate names the issuer (e.g. "Beredskab Nord") and limits which events it may send, its highest severity and how long it is valid.
- **Not replayable:** every alert has a serial, an issue time and an expiry. Each alert is shown once; an old alert sent again after its expiry is dropped, and so is one issued far in the future. A node without a clock uses the newest verified alert's time as a lower bound.
- **Cannot be faked as text:** the host hands the client a separate alert event; the web client draws it as a banner and in Network → Alerts, apart from all chat. Nothing typed in a chat can look like an alert, and typing on `#bulletin` is refused.
- **Status:** Actual, Exercise or Test. Only an actual, severe or extreme alert that is still valid becomes a banner; exercises and tests are striped and quiet. An update or a cancel refers to the alert's number and can only come from the same issuer.
- **Issuing:** `maarse-host --new-alert-key issuer.key` creates an issuer key (and the same for a root key; keep the root offline). `maarse-host --sign-issuer-cert root.key <issuer hex> "Beredskab Nord" 90 issuer.cert [events mask] [max severity]` makes a certificate. Start the issuing host with `--issuer-key issuer.key --issuer-cert issuer.cert` and use the form in Network → Alerts; an actual alert needs a tick that a second person has checked it (the Hawaii lesson). The certificate is sent before the first alert and then at most hourly; receivers cache it.
- **On the air:** `#bulletin` packets go before other channel traffic, at most 8 per minute per node (the channel key is public, so junk must not crowd out other traffic). Old v1 bulletins (`0xB1`) are still accepted from `--bulletin-key` senders, valid for 24 hours and shown once.
- **Not yet:** repeaters verifying alerts before boosting them (they have no trust anchors), checking in the firmware and Android app without a host, areas drawn on a map in the form, revocation lists, and cryptographic two-person signatures.

## Backup and recovery phrase

Under **Backup** in the web client you can make a new identity from a **24-word recovery phrase** or restore an identity from a phrase. The phrase is made and shown only in the browser (never in localStorage), and the user must confirm three random words before it is installed on the node.

**Restoring or moving a host's data folder** (since 0.9.13): a host uses `sessions.bin` only if it fits a counter that lies outside the data folder (`%LOCALAPPDATA%\Maarse\state`, `~/.local/state/maarse`, `/var/lib/<service>-state` for the Linux services, or `MAARSE_STATE_DIR`). After a restore, a move to another folder or computer, or running the same data as another user, all encryption sessions are started again, so that no message key is used twice; contacts may see one notice that a message could not be decrypted. Do not restore the counter along with the data. If the counter cannot be written, the host sends no encrypted messages and its log names the file; if there is no folder for it at all, sessions are not kept across restarts. A whole-disk or virtual-machine snapshot restores both and is not noticed: delete `sessions.bin` after such a restore. Mail waiting at a post office and sealed to the node's weekly mail key can only be opened with the `mailkey.bin` of the time.

**There is no back door: whoever has the phrase IS you.** If you lose it, nobody can restore the identity.

Derivation (`maarse-crypto/src/recovery.rs`, the same in the web client):

```text
32 bytes of random entropy -> 24 words (BIP39's English word list, 8-bit checksum)
seed   = PBKDF2-HMAC-SHA512(phrase, "mnemonic" + passphrase, 2048)   # exactly BIP39; passphrase optional
master = HKDF-SHA256(salt "maarse/master/v1", seed, info "") -> 64 bytes
identity = Identity::from_secret_bytes(master)   # Ed25519 seed | X25519 key
```

Test vector: "abandon × 23 art" without a passphrase gives the address `6ef182b74279e05122977ced600ae3e6`.

The client installs the identity with `SetIdentity` (`0x34`: flags (1 = confirmed) | secret (64)), reply `IdentityChanged` (`0xB4`: address | public identity). The command only works locally (USB, Bluetooth, maarse-host's WebSocket on 127.0.0.1) and is rejected via `Remote`. The node stores the key (firmware: the identity field in flash; maarse-host: `identity.key` is written atomically, the old one is kept as `identity.old`), forgets routes and forward secrecy sessions and sends a new announce. `0x35`–`0x37` and `0xB5`–`0xB7` are kept free for linked devices.

The node can **not** hand out its secret key (no `GetIdentitySecret`): an identity that was created at random (before the phrase existed) therefore cannot be backed up. The way forward is to create a new identity with a phrase. The address changes, and contacts must add you and confirm the safety number again.

**Transition rule:** today the node's identity IS the phrase's identity, so the same phrase gives the same address and safety number. Later, with *linked devices*, the phrase becomes your master identity, and every device gets its own key, which the master signs (the same derivation, so today's phrases remain valid). Until then: **only use the identity on one device at a time.** Two nodes with the same identity disturb routes and forward secrecy sessions, so messages can be lost.

**Private groups** (both clients; from 0.9.23). Only members can read and write. There are two kinds.

* **With an owner**, when the node is maarse-host (on the computer, or on the phone). *New private group* makes you the owner. The invitation (QR code, `maarse:group?id=…&by=…&name=…` or a direct message with an **Ask to join** button) holds no key: only the owner taps **Let in**, and only the owner removes people under **Members** (the others get a new key). Nobody else can change the group or take it over; if the owner is gone, nobody can be let in or removed. Limits: 20 groups per node, 50 members. A removed member keeps what was already received, and a member who has been away writes on the old key until the new one arrives.
* **Simple**, when a radio is the node: a channel with a random key that is in the invitation (`maarse:channel?name=…&key=…`, **Join**). Everyone with the link is in; nobody can be removed; *Forget* removes the key from that device. A radio node holds 8 channels, `#public` included, and does not remember private groups after a restart: the app or browser joins them again when it connects. A radio node cannot be in a group with an owner.

Membership belongs to the device that joined, not to all of a person's linked devices. In a group with an owner, **what you missed while you were away** is fetched from the post offices over the internet: messages from the time you joined, at most 30 days and 500 per group. They show the time you received them. The post offices cannot read them. A message written by someone with only a radio is kept there only if another member with internet heard it, and after a member is removed, what was written before the change and not yet fetched is not fetched later. In a group with an owner a received message is marked **not confirmed** until the writer's signature has arrived: at once over the internet, over radio with their 5th message or after 10 minutes of silence (never, if that packet is lost and they write no more). In a simple group who wrote is not proven at all: a member can write in another's name. Messages sent while a member was away are not fetched later.

**Encrypted export (`.maarse-backup`)** contains the client's state: nicknames, the contacts' keys and confirmations, private channels (with keys), regions, role and sharing. The identity is not included (it is restored with the phrase). The file is JSON: `{format: "maarse-backup", v: 1, kdf: "PBKDF2-SHA256", iter: 600000, salt, cipher: "AES-256-GCM", iv, ct}` (base64). The header is AAD, so the parameters cannot be changed unnoticed. The password must have at least 12 characters. We use PBKDF2 (600,000 rounds, OWASP's recommendation for PBKDF2-HMAC-SHA256) in WebCrypto instead of Argon2id, because Argon2id needs WASM or a slow JS implementation of several hundred lines. If the file is small enough, it is also shown as a QR code. On import the state is merged in, and private channels, regions, sharing and role are sent to the node again.

## MQTT and Home Assistant

```
maarse-host --mqtt 127.0.0.1:1883 [--mqtt-prefix maarse] [--mqtt-user name --mqtt-pass password]
```

The host publishes received telemetry, positions and channel messages as JSON (QoS 0, with a small built-in MQTT 3.1.1 client without extra dependencies):

| Topic | Content |
| --- | --- |
| `maarse/status` | `online`/`offline` (will, retained) |
| `maarse/node/<address>/telemetry` | `{"battery_mv":3870,"battery_v":3.870,"battery_percent":70,"ext_power":false,"energy":2,"uptime_s":61,...}` |
| `maarse/node/<address>/position` | `{"lat":56.155,"lon":10.215,"precision":"1km",...}` |
| `maarse/channel/<channel>` | `{"channel":"#aarhus","from":"…","hops":1,"text":"…"}` |

The first time a node sends telemetry, Home Assistant discovery is published (`homeassistant/sensor/maarse_<short address>/<sensor>/config`) for battery voltage, battery %, energy status, uptime, temperature and hops, grouped as one device per node.

**Sensor nodes** are published too (readings from the radio and from a server fetch):

| Topic | Content |
| --- | --- |
| `maarse/sensor/<address>/state` | `{"channels":{"1":{"name":"Temperature","unit":"°C","value":21.4,"t":…}},"alarm":false,"alarm_text":"","last_seen":…,"name":"Garage"}` (retained) |
| `maarse/sensor/<address>/alarm` | `{"raised":true,"text":"…","rule":1,"value":3.1,"unit":"°C","t":…}` (an event, not retained) |

Discovery (`homeassistant/sensor/maarse_s<short>/ch<N>/config`, `homeassistant/binary_sensor/maarse_s<short>/alarm/config`, `…/last_seen/config`) makes one device per sensor, with the right device class for temperature, humidity, pressure, voltage, light, CO2 and distance. Retained messages are sent again after a reconnect. The settings are in the web client and the Android app (**MQTT / Home Assistant**). For Home Assistant OS there is an add-on: [How to get my sensors into Home Assistant](guides/home-assistant.md).

## Display name

Under **You > Name and position > Your name** in the web client (Android: You > Name and position) you can choose a name of at most 24 bytes (command `0x24 SetName`, `0x25 GetName`, reply `0xa4 Name`). The name is sent in the announce's app data as field `0x05 | length | UTF-8` (`maarse-core/src/appdata.rs`), so older nodes skip it. maarse-host stores it in `<data>/name.txt`, the firmware in flash.

Other people's names come with `NodeInfo` (`0xa3`) and are shown in the web client with `~` in front, e.g. `~Kasper`. A nickname you have given the contact yourself wins. Control characters are removed, and the name is truncated without cutting a character in half.

**A name proves nothing.** Anyone can call themselves anything. Use the safety number when it matters who you are writing with.

## Voice messages

Tap 🎤 in a direct conversation to record and again to send (at most 20 seconds). The web client downsamples to 8 kHz and encodes with **Codec2 at 1200 bit/s**: 10 seconds take about 1.5 KB and can be sent over LoRa as an ordinary file (MIME `audio/x-codec2`). The recipient decodes and shows a player.

Codec2 comes from `maarse-voice`, a pure Rust implementation (the `codec2` crate) compiled to WebAssembly and embedded in `index.html` (about 96 KB base64). Build it again with `python tools/build_voice.py` if `maarse-voice` changes. Format: `"C2" | mode (5 = 1200 bit/s) | frame count (u16) | frames` (6 bytes per 40 ms at 1200 bit/s).

Host and firmware do not know the format; they just send the file.

## Calls (Opus over TCP)

In a direct conversation via maarse-host the web client shows **Call**. The audio is encoded with WebCodecs (Opus, 16 kbit/s, 20 ms frames, three per message) and sent encrypted as content type `0x06` (command `0x27 SendCall`, event `0xa5 Call`). The host only sends calls when the recipient is reached over TCP all the way; otherwise it answers `NOT_OVER_TCP` (error code 9), so calls over LoRa are not possible. Firmware nodes reject the command. The content: type (1 call, 2 answer, 3 hang up, 4 audio) | call ID (u32) | data; audio is a sequence number (u16) and frames with a length in front. Needs Chrome or Edge (WebCodecs).

**Android (2026-12-16).** A call is registered with Android (Jetpack Core-Telecom) as the app's own call: the phone shows a call notification with answer and decline, and the microphone stays open with the app in the background or the screen off. A contact in the Android Auto menus has a **Call this person** row, which becomes **Hang up** during the call. Android Auto shows its own call screen and the wheel buttons only when the car is also connected as a phone over Bluetooth. Incoming and outgoing calls, also one started from the car menu in the Desktop Head Unit, were tried on a Galaxy A71.

## IP tunnel

**Switched off for now (from 0.9.23):** releases and normal builds leave the tunnel adapter out, and the web client no longer shows its settings. To build it anyway: `cargo build -p maarse-host --features tun`.

Every node has an IPv6 address derived from its Må:rse address (`fd` + the first 15 bytes); maarse-host prints it at start-up (`IP: fd…`). Details in `maarse-host/src/tunnel.rs`.

```text
cargo build --release -p maarse-host --features tun
maarse-host --tun                         # Linux (root); /dev/net/tun
maarse-host --wintun C:\path\wintun.dll    # Windows (administrator); wintun.dll from wintun.net
maarse-host ... --tun-lora                # also allow the tunnel over LoRa (otherwise TCP only)
```

Optimised for LoRa:

- **Session:** a random key is sent once encrypted (content type `0x07`); after that the IP traffic goes as `Datagram` packets (packet type 10) with 28 bytes of overhead and without end-to-end acknowledgement. The key changes every 5 minutes, and repeated packets are rejected.
- **Header compression:** the IPv6 header (40 bytes) becomes 2-7 bytes, the UDP header 6.
- **MSS clamping:** TCP SYN gets MSS 142, so a segment fits in one LoRa packet.
- **Fragmentation and NACK:** larger packets are split into pieces; if pieces are missing after 2 s, the receiver asks for exactly those.

A host without an adapter answers ping to its own address itself. Only packets from the sender's own address to ours are let through.

Measured 14 November 2026 (Windows, Wintun; Heltec V4 ↔ XIAO nRF52840 on the same table, SF9/125 kHz): `ping -6` over LoRa about **1.45 s** round trip (the first 4.2 s incl. route and key), 300 bytes (2 pieces each way) about 5.5 s. Over TCP: 3 ms. At SF7/250 kHz the Heltec did not hear the XIAO (only the other way). Use mosh rather than SSH over LoRa; web and file transfer are not realistic.

## `maarse://` pages

A maarse-host can share small pages, like NomadNet. Put files in `<data>/pages/`:

```text
pages/index.mu          maarse://<address>/
pages/about.mu          maarse://<address>/about
pages/weather/index.mu  maarse://<address>/weather
```

The web client has a **Pages** button with an address bar, links, a back button and a cache (the latest 30 pages are kept in the browser and can be read without a connection).

How it works (`maarse-core/src/content.rs`, `maarse-host/src/node/pages.rs`):

- The client sends `0x26 RequestPage {req, dest, path}`. The node sends an encrypted direct message with content type `0x05` and the path. Paths may only contain `a-z 0-9 - _ . /`, at most 60 bytes, without `..` and empty segments, so they cannot point outside the folder.
- The host answers with an ordinary file: MIME `text/x-maarse-page;deflate`, the path as name and the markup compressed with raw deflate. The page therefore uses the same per-chunk acknowledgement and the same limit as files (8 KB compressed over LoRa, 1 MB over TCP). A page over the limit is replaced by a short error page.
- If the page does not exist, the answer is a "Not found" page. The same node gets at most 5 pages per 30 seconds.
- The client only shows files as pages when it has itself asked for exactly that page from exactly that node. Other files with the same MIME are shown as ordinary files.
- Firmware nodes can fetch pages (the client is connected over USB or Bluetooth), but do not serve any themselves.

**Designing pages.** A page's whole look is written in its own `.mu` file: page settings (`@bg`, `@fg`, `@font`, `@grid`, `@ticker` …), columns and cards, colours and effects, widgets, notice boards (`@board`) and locked pages (`@allow`). The full reference with examples is [docs/site/pages.html](site/pages.html) (also on GitHub Pages), and five demo designs are in [sample-pages/backbone](sample-pages/backbone/) (live on the backbone node nj01 under `/demo`).

Markup (`.mu`, UTF-8) is deliberately not HTML, so a page from a stranger cannot run code in the client:

```text
# Heading (also ## and ###)
Ordinary text. **bold**, *italic*, ~~struck~~ and `code`.
- item
> quote (lines in a row make one quote)
---
[Link to another page here](/about)
[Link to another node](maarse://0123456789abcdef0123456789abcdef/)
[Link out of the net](https://example.org)   shown as text, not opened
```

Code blocks are written between lines with three backticks.

**Tables, colours and callouts.** A little more like HTML, but still plain text that compresses well (the page goes over LoRa, where every byte costs air time):

```text
| Day | High  | Height |       a pipe table; the second row makes the first a header
|-----|:-----:|-------:|       :--: centres a column, --: aligns it right
| Mon | 06:10 | 0.4 m  |
{red:text}                     text in a colour
{!yellow:text}                 text on a coloured background (highlight)
>!red Gale warning tonight     a coloured box (callout); more > lines continue it
-> Centred line <-             centred; also on headings: # -> Title <-
```

- Colours: `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `grey` (`gray` works too). Each has its own shade in the light and the dark theme, so a page reads well in both. An unknown colour shows the text without colour.
- Colours, bold, italic and struck text may hold other markup (`{blue:**bold blue**}`); colours cannot be nested in colours.
- Tables: every row starts with `|`; the trailing `|` is optional and `\|` is a bar inside a cell. Without the `|---|` row there is no header. Cells may hold inline markup and links. At most 20 columns. A wide table scrolls sideways inside its own box, never the page.
- Byte cost: a colour costs its name plus 3 bytes (`{red:…}` = 6, `{!red:…}` = 7), a callout its name plus 3 (`>!red `), a centred line 6 bytes, and a table 3 bytes per cell plus the `|---|` row. Repeated markup like `| ` and `{green:` compresses to almost nothing: `docs/sample-pages/formatting.mu`, which uses all of it, is 919 bytes and 579 bytes deflated (copy it into `<data>/pages/` to try it) (about 6 s of air, where a 1.3 KB grey picture takes 10–15 s). Keep the separator row short (`|---|---|`); the dashes are only there to be read.
- Older clients show the new markup as its plain text (`{red:18 m/s}`, `| a | b |`), which stays readable.
- Web client and Android app render the same markup the same way (`renderMarkup`/`pageInline` in `maarse-client/index.html`, `parseMarkup`/`Inline` in `android/.../ui/PagesScreen.kt`).

**Pictures.** A line of its own shows a picture from the pages folder (path from `pages/`, lower case):

```text
![Harbour at dawn](harbour.jpg)            grey (the default)
![Map of the trail](trail/map.png "dots")  1-bit ordered dots, best for drawings and maps
![Logo](logo.png "colour")                 colour, up to 8 KB over LoRa
```

The client asks for the picture like a page, with the step as the first path segment. A picture shows "Click here to see the picture"; the click brings the smallest size, and a button under the picture then asks for the next size, one at a time: **Greyscale** (`_grey/harbour.jpg`, about 1.3 KB), **Colour 4 KB** (`_c4/…`), **Colour 8 KB** (`_c8/…`) and, over the internet only, **Full size** (`_full/…`, the original). Over LoRa Colour 8 KB is the largest; nothing over 8 KB is ever fetched. The host makes the smaller sizes itself as lossy WebP (the format with the most picture per byte in our format test). Tapping a picture opens it full screen: pinch or scroll to zoom, drag to move, double-tap to zoom in and out. Pictures are fetched one at a time per node (`maarse-host/src/node/pages.rs`).

**The browser.** Pages open in a small browser: back, forward, reload (stop while loading), an address bar that shows the page title, the node and whether it comes over LoRa or the internet (tap it to type an address), a bookmark star and a home button. Home is the start page with your bookmarks, nodes sharing pages and recently visited pages. A status bar at the bottom shows the route, size and when the page was fetched.

**Forcing a quality.** An `!` after the style makes the page decide: `![map](kort.png "dots!")` always comes as dots, `"grey!"` as Greyscale, `"colour!"` as Colour 8 KB. This holds over LoRa and over the internet, there are no further steps, and over LoRa nothing is ever over 8 KB (`_fdots/…`, `_fgrey/…`, `_fcolour/…`).

**Title.** A line `@title Hals Havn BBS` (anywhere, usually first) is the page's title, like `<title>` on a web page: shown above the page and in the lists of pages, not on the page itself. Without it the first heading is used.

**Favourites and search.** Contacts › Announces has a Users and a Pages tab, each with a search field; a star makes a user or a node's pages a favourite (shown first). The star is also on a node's page and above an open page.

**Pictures in chats.** When a picture goes over LoRa, the web client and the Android app ask how to send it: colour (up to 8 KB), grey (about 1.3 KB) or dots, each shown with its real size and air time.

## MeshCore access on the backbone

The project has removed the previous MeshCore USB bridge and its `/mc` socket.
Remove `--meshcore`, `--meshcore-baud` and `--meshcore-bridge` from service
arguments and saved settings before upgrading a host that used the bridge.

On `maarse-server`, sign in to the dashboard and open **Connections**. The
**MeshCore gateway** section shows whether the radio gateway is connected, whether
the radio worker is connected, and since when. It also grants or revokes access
by Må:rse person address. The grants are persisted in `meshcore-access.txt` in
the server data directory. The old `/meshcore-access` address redirects to the
dashboard. When using the dashboard
remotely, use the same HTTPS reverse proxy or SSH tunnel as for other admin actions.
On Android or web, open **Account → MeshCore**, enter the HTTPS address of the
backbone and choose **Check access**. Once granted, choose **Create MeshCore
identity**. A master device and its linked devices use the same public key.
Android and the web client use the open backbone (`https://nj01.dk.eu.maarse.dk`)
when no address has been entered, so a linked PC finds the account's MeshCore
without typing the address again. On the web client the MeshCore switch then
appears only once the account has access; a different backbone is set under
**MeshCore setup**. The address is still stored per device (browser or phone), not
synced between linked devices.
Names: a scan finds nodes before they advertise a name. Both clients remember the
name last seen for each MeshCore public key (500 keys; Android in the app's
settings, web client in `localStorage` as `maarse:mc-names`) and show it for
unnamed nodes in later scans and lists. A node that has never advertised stays
unnamed (its key prefix is shown); there is no name request in the MeshCore protocol.
Serve the dashboard and `/meshcore/session` behind an HTTPS reverse proxy that
forwards WebSocket upgrades. The development worker described below must be
running to create a new identity. Both clients show MeshCore beside Må:rse in the same places.

**Import an existing identity.** An account with access can take over the
identity of a MeshCore radio, so that its public key stays the same. Export the
private key in the MeshCore app, or the whole configuration with the private key
included ("Export Config"). Then use **Import from MeshCore** under **MeshCore
setup** (Android and web): choose the file, or paste the 128 hex digits. The
server administrator can do the same for a granted person under **Connections →
Import a MeshCore identity**. Contacts (up to 200, favourites first) and channels
come along with the file; channels fill the free slots up to seven, and their
names are rewritten to lower case letters, digits and dashes. Message history
does not come along. The replaced key is kept as `identity.previous` in the
person's folder. Switch the old radio off or give it a new key afterwards: two
nodes with one key disturb each other's messages. The imported private key is
stored on the backbone, like any identity created there. One key can belong to
only one person on a server. The export format is not documented by MeshCore.

**Chats.** A **MeshCore** switch sits next to the conversation list (Android: the
chip row at the top of Chats; web: the switch at the top of the Chats pane) and
shows an unread count. The list holds Public, the joined channels and the direct
messages, newest first. A conversation shows the messages with their times and
what happened to your own: a channel message says "Heard by N repeaters" with the
best SNR (the worker counts the different repeaters that pass the packet on), a
direct message says "Delivered" once it is acknowledged. The new-chat button joins
a channel or writes to a node's public key. Public and channel messages are limited
to 90 UTF-8 bytes, direct messages to 60. Under `Channels`, a name such as `#local`
uses the MeshCore hashtag key; a private channel takes its 16-byte key as 32 hex
digits. The worker supports seven named channels in addition to Public.

**Nodes.** A **Må:rse | MeshCore** switch sits at the top. In MeshCore mode:
- **Scan now** asks the radio for nodes in direct range and shows the progress
  (waiting, scanning with a count and the names found, complete). Nodes found by a
  scan or by adverts are listed with type, hops, SNR and when they were heard.
- **Advert** sends either a flood advert (repeaters pass it on) or a zero-hop
  advert (only nodes in direct range hear it).
- Filters: All, Favourites, Repeaters, Chat, Rooms, Sensors. The star marks a
  favourite; favourites are stored per person on the backbone, so they follow the
  account to every device.
- A node's page shows last heard, hops, SNR/RSSI. **Send message** opens a direct
  chat in Chats; **Log in** is for repeaters, rooms and sensors.

**When MeshCore is not reachable** the switch is grey and says why: the node is not
connected, the backbone cannot be reached, the account has no access, or the
backbone is reached but the radio gateway is not connected to it. The client tries
as soon as the node is online and again every 10 seconds after a failure.

**Areas of MeshCore channels.** Besides the default region in *Sending settings*, Public and every channel can have its own area (the backbone file `scopes.txt` in the person folder, lines `<conversation> <region>`, written by the operation `set-scope:<conversation>:<hex of the region, empty to clear>`). A channel with an area goes out as one copy with that region's transport code, so only repeaters that know the area pass it on; without an area the default region list applies. Received channel messages carry the area they were sent to (`scope` in the history: empty for none, `?` for a code that matches no known name; known names are dk, nordjylland, midtjylland, syddanmark, sjaelland, hovedstaden and the person's own areas). An area is for sorting and saving airtime, not access control. Adverts, direct messages and repeater requests keep the default region list.

**Name.** Your Må:rse name (You → Name and position) is also the MeshCore node's name;
it goes out with the next advert.

**Repeaters, rooms and sensors.** Log in with the node's own password. It is not
stored and is sent over the radio; MeshCore allows 15 characters, and a repeater
stays silent when the password is wrong. A node heard only in a scan is added as a
contact for the login. The administrator password opens the admin screen with the
three tabs of the MeshCore app: **Status** (battery, clock, uptime, airtime,
RSSI/SNR, noise floor, packet counters), **Command Line**, and **Settings** (name,
public key, radio settings, and the tools Owner Info, Advert, Advert Intervals,
Position, Sync Clock, Access Control, Admin and Guest Password, Manage Regions,
Neighbours, Network Settings, Repeat Settings, Telemetry, Reboot and Version). The
guest password gives Status and Telemetry. Sensors report their readings as
telemetry (voltage, temperature, humidity, pressure, position and other Cayenne
LPP values). Change Identity Key is only possible over the repeater's USB serial
port. The worker expires an administrator session after ten minutes. Passwords
pass through the HTTPS backbone and the worker queue, where the request is removed
when picked up. Keep that data directory private.

Checked on a physical repeater: login, `ver`, status, telemetry, `get name`,
`get radio`, `get tx`, `get flood.max`, `neighbors`, `region`. Changing settings with the `set` commands, reboot, `setperm` and region changes uses the same path.

Two people on the same gateway hear each other: the worker lets every person's node
hear the others' transmissions. A direct message needs the other's advert first.

MeshCore needs an internet connection to the backbone (the HTTPS session). It is not
carried over a LoRa-only link to the backbone.

The backbone owns one MeshCore identity per person address and uses the Må:rse
linked-device relationship to authorize access. Both clients read the same history
and use the same public key. Permission changes are enforced by the service,
including on existing sessions. The radio connection uses a separate gateway
credential and carries KISS frames.

Operations on `/meshcore/session` (the node signs the operation; payloads travel
with operation number 9): `access`, `ensure`, `overview` (conversation list),
`nodes` (heard nodes, scan state, favourites), `favorite:KEY:1|0`, `scan`,
`announce` (zero hop), `announce-flood`, `set-name:HEX`, `public-*`, `direct-*`,
`channel-*`, and `repeater-login`, `repeater-command`, `repeater-status`,
`repeater-request:KEY:status|telemetry|acl`, `repeater-data:KEY:KIND` and
`import:HASH` (see the protocol specification). Every reply says whether the
gateway is connected.

The HTTP listener permits up to 64 simultaneous connections, including
WebSockets, with a 16 KiB request header limit. Uploads carry an explicit
`Content-Length` and must complete before their route's deadline. The normal
host WebSocket is `/ws` and accepts messages and frames up to 64 KiB.

### Connect a Heltec V4 radio

The Heltec V4 gateway firmware is built from [the MeshCore gateway project](../firmware/meshcore-gateway/README.md).
From v0.7.6 it can be installed from the web flasher: choose **Heltec V4 MeshCore gateway (OLED)** or **(TFT)**. An update keeps the gateway's Wi-Fi and backbone settings when the board already runs the gateway.
On first boot, join `maarse-gate` and open `http://192.168.4.1/` to configure Wi-Fi and the backbone.

On the dashboard, open **Connections → Gateway setup**. Enter the gateway port
(the listen address, saved as `--meshcore-gateway` in `settings.txt`) and the
server DNS name, which must point at the server. Choose **Save and restart**.
The server runs its own small certificate authority for the gateway. It creates
the authority once, and a server certificate for the DNS name that it renews
automatically 30 days before it expires. Files in the data folder:
`meshcore-gateway-ca.pem` (the authority, public), `meshcore-gateway-ca-key.pem`
(its private key), `meshcore-gateway-cert.pem` and `meshcore-gateway-key.pem`
(the server certificate), `meshcore-gateway-host.txt`, and
`meshcore-gateway-token.txt` (a random token of 32 to 128 URL-safe characters,
created the first time or on request). Private files are readable by the owner
only on Unix. The gateway trusts only this authority, so no public certificate
or file copying is needed.

To connect a gateway, choose **Pair a gateway → Create pairing code**. It is a
single short line (at most 120 characters, usually about 90), valid for ten
minutes and usable once. Paste it into the gateway's setup page (**Backbone
connection → Pairing code**) with its Wi-Fi. The code holds the server's name and
port, a one-time secret and a pin of the server's certificate. The gateway
restarts, contacts the server and checks that the certificate matches the pin
before it sends the secret. It then receives its own token and the authority
certificate over that checked connection, restarts again, and connects normally
with the authority from then on. The pairing replaces the previous gateway's
token, so the server accepts one gateway at a time, and the dashboard reports
when the gateway has paired. The server cancels a code after five wrong
attempts. The server's private keys never leave the server. A gateway name so long
that the code would pass 120 characters is refused with a message.

**Manual setup** shows the name, port, token and authority certificate to enter
by hand in the Heltec's setup page. The authority only has to be entered once,
because it stays the same when the server certificate is renewed. Keep the token
private. The Heltec connects over TLS to that address and authenticates with its
token. Forward the gateway port in the router to the server. The gateway itself
needs no port forwarding.

The listener pairs one authenticated gateway with one local KISS radio worker
at a time. The worker connects to `127.0.0.1:5057` by default and can be moved
to another loopback address with `--meshcore-worker <address:port>`. This local
socket carries raw KISS without TLS, so it belongs on the same trusted machine.

**The radio worker.** The gateway is only a radio. `meshcore-host` (in
`tools/meshcore-host`) runs the MeshCore identities of your users and talks to
the radio through the server. `install-server.sh` builds and installs it as
`/usr/local/bin/meshcore-host` every time you install or update the server (it
takes a minute or two and installs git, cmake and a C++ compiler for it; the
official MeshCore code at the revision in
`firmware/meshcore-gateway/MESHCORE_REVISION` is compiled unmodified).
`maarse-server` itself starts the worker when the MeshCore gateway is on, as the
same user, and starts it again if it stops, so there is no separate service and
nothing else to run. The worker connects to `127.0.0.1:5057` and shares the
folder `meshcore-nodes` in the server's data folder. The server looks for the
worker in `$MAARSE_MESHCORE_WORKER`, next to its own program, and in
`/usr/local/bin`. Without the worker a gateway can pair and connect, but the
server turns it away: the dashboard shows "radio worker connected: not
installed" (or "no"), the server log says so, and the gateway display says **No
radio worker**. `scripts/install-meshcore-worker.sh` builds only the worker, for
the rare case that the build in `install-server.sh` failed and only warned. On
Windows, run `meshcore-host --service --tcp 127.0.0.1:5057 --data
<backbone-data>/meshcore-nodes` with a private, local node directory. The worker
should be running when the gateway connects. After the TLS handshake and gateway
token, the listener waits up to one second for the worker. The gateway firmware
waits three seconds for its answer, which is `OK`, or `ERR token` or `ERR
worker` with the reason; a gateway that is refused tries again every five
seconds. The worker creates or reloads MeshCore identities and the backbone
returns only the public key to clients. The listener
and reconnection have been exercised with a simulated gateway and worker. A Heltec V4 on Wi-Fi also
answered GetVersion and completed a LoRa scan through a local backbone and the
PC radio worker. One repeater replied. The physical test used temporary TLS
credentials on a LAN.

## Tests

```sh
cargo test --workspace
cargo build --release -p maarse-host
python tools/e2e_test.py target/release/maarse-host
python tools/dht_test.py target/release/maarse-host
node tools/safety_number_test.mjs        # safety number in JS = Rust
node tools/recovery_phrase_test.mjs      # recovery phrase and backup in JS = Rust
node tools/client_syntax_test.mjs        # the web client's JavaScript parses
node tools/client_browser_test.mjs target/release/maarse-host   # the web client in Edge/Chrome: loading, connection, pages, voice
cargo run --release -p maarse-sim -- --help
```

The end-to-end test starts three nodes (A, B and a mailbox P) and tests:
- messages both ways,
- a channel message,
- a message in a private channel (random key) that B still knows after a restart,
- a 20 KB file that is verified,
- a too large file that is rejected,
- that B goes offline, the message goes into the mailbox, and B fetches it when it comes online again,
- that a 20 KB file for B while B is offline goes into A's file mailbox and is delivered and verified when B comes back (and that the limit is then 1 MB over TCP),
- that a 20 KB file is rejected when the route must be counted as LoRa (8 KB),
- remote administration: an administrator gets access, and another node is rejected,
- that a foreign web site cannot connect.
- history with several screens on the same host: a message sent from screen 1 shows up live on screen 2, a new screen 3 fetches the history (in pages, with acknowledgement), and "read" is sent to all screens.

The DHT test starts three backbone hosts (B1, B2 and B3) without packet connection to each other, only with B1 as DHT bootstrap, plus A on B2 and C on B3. A writes to C, which A has never heard, and the message arrives with an acknowledgement. The reply comes back too.

The web client has also been tested in a headless Chrome: text, picture and channel between two nodes, the status and radio pages, and the mobile layout. Safety numbers (the same on both sides, mark as confirmed) and private channels (create, share invitation, join, send) have been tested in a headless Edge.

### Fuzzing

All decoders that read bytes from outside are fuzzed with a small, portable engine in `maarse-fuzz` (deterministic PRNG and mutator, no external tools; also works on Windows/MSVC, where cargo-fuzz/libFuzzer is not reliable). Every target runs half completely random inputs and half mutations of valid frames, and where it makes sense it is also checked that decoded input can be encoded and decoded again unchanged.

Targets: `Packet::decode`, companion `Command::decode`/`Event::decode`, `FrameDecoder` (stream cut into random pieces), `content::parse`, `verify_announce`, `open_direct`, `open_channel`, `open_chunk`, and the DHT's `decode_req`/`decode_resp` (incl. validation and storing of STORE).

```sh
cargo test -p maarse-fuzz --release                     # 100 000 inputs per target
cargo test -p maarse-host --release fuzz_
MAARSE_FUZZ_ITERS=20000000 cargo test -p maarse-fuzz --release -- --nocapture   # longer run
MAARSE_FUZZ_SEED=42 cargo test -p maarse-fuzz --release                         # another seed
```

On a failure the seed, iteration and input are written in hex, so it can be reproduced and added as a regression test.

## Simulator

| Scenario | Mode | Delivered | Acknowledged | Median | Airtime |
| --- | --- | --- | --- | --- | --- |
| 120 nodes, 30×30 km (3 seeds) | Må:rse | 100 % | 98–100 % | 2.3–2.6 s | 341–363 s |
| | flood, 7 hops | 92–100 % | 73–83 % | 5.0–6.5 s | 1,703–1,789 s |
| 200 nodes (40 repeaters), 60×60 km (3 seeds) | Må:rse | 92–95 % | 73–93 % | 5.2–9.2 s | 889–995 s |
| | flood, 7 hops | 65–83 % | 57–70 % | 5.2–7.0 s | 2,887–3,170 s |
| Motorway 100 km, car at 110 km/h (3 seeds) | Må:rse | 100 % | 100 % | 3.8–3.9 s | 313–318 s |
| | flood, 7 hops | 88–95 % | 52–63 % | 4.7–5.4 s | 1,573–1,643 s |

```sh
cargo run --release -p maarse-sim -- --seed 1                                    # 120 nodes
cargo run --release -p maarse-sim -- --nodes 200 --repeaters 40 --area-km 60 --seed 1
cargo run --release -p maarse-sim -- --highway --seed 1
# add --mode flood for the comparison; DEBUG_ACK=1 shows where replies are lost
```

Må:rse delivers more messages than flood with a third to a fifth of the airtime, and handles the car on the motorway.

**Large, sparse nets (v0.5).** Before, the 200-node net delivered 78–92 % and acknowledged only 35–53 % (average over 24 seeds: 83 % / 50 %, 1,453 s airtime). The diagnosis (`DEBUG_ACK=1`): almost all messages travel with the path request, so the acknowledgement is the path request's reply. The reply was lost already on the first hop back, in 60 % of the attempts in a collision with *other path requests*. The sender repeated its request after 15 s while the reply was still on its way over many hops with retransmissions; every new flood drowned the reply and caused yet another repeat. Two changes, both without changing the packet format or the router's RAM use:

1. **Path requests are repeated after 45 s instead of 15 s.** Average over 24 seeds: 92 % delivered, 82 % acknowledged.
2. **Flood suppression only counts strong copies.** A repeater now stays quiet as soon as it has heard one copy with good SNR (above `weak_snr_db`) from a neighbour; weak copies come from far away and do not count. Before, it stayed quiet after two copies regardless of SNR. That halves floods in dense nets and dampens them in sparse ones, and channel messages reach further (average over 6 seeds: 65 → 74 % of the nodes in the sparse net, 84 → 98 % in the dense one). Staying quiet after any single copy, on the other hand, made the flood die out on the motorway.

Together, average over 24 seeds for the sparse net: 94 % delivered, 89 % acknowledged, 901 s airtime. The rest of the loss is hops over weak links (below a 5 dB margin, 40–70 % of them are lost to collisions). Delaying requests over weak links, so strong links are chosen, gave no more acknowledgements, gave longer routes and broke the motorway, so it is not included. The same goes for a longer wait before the reply, a growing pause between hop retransmissions and more hop retransmissions (6 instead of 4): no measurable difference.

The radio model is rough (log-distance, no terrain). The numbers are for comparing variants.

## Test lab (maarse-lab)

All tests, fuzzing, simulator scenarios and benchmarks can be run and watched live in the browser:

```sh
cargo run --release -p maarse-lab                 # opens http://127.0.0.1:8090
cargo run --release -p maarse-lab -- --no-browser --addr 127.0.0.1:8095
cargo run --release -p maarse-lab -- --port COM6 --port COM7   # real boards too
```

The test lab runs processes on the workstation. It listens on loopback only
and accepts control WebSockets from its own local browser origin.

- **Test overview:** every suite with a short description of what it tests: `cargo test` per crate (with all test names), `maarse-fuzz`, `e2e_test.py`, `dht_test.py`, `radio_test.py` (needs boards and `--port`), the simulator scenarios (Må:rse and flood) and the stamp benchmark. "Run" per suite or "Run all". Output is streamed live, and every test turns green or red with its time.
- **Simulator live:** runs `maarse-sim --trace-json -` and animates the net on a map: nodes (coloured by role or by airtime used), radio links (stronger for better SNR), transmissions as rings in the packet type's colour, collisions, deliveries and the car on the motorway. Speed 0.25×–50×, pause and step, and Må:rse and flood side by side with the same seed.
- **Hardware:** with `--port` the boards' RSSI/SNR, tx/rx, radio step, role and radio settings are shown live via the companion protocol. Without `--port` no ports are opened. Polling pauses while `radio_test.py` runs.
- **History:** the latest runs are stored in `maarse-lab-data/history.json` and shown as a trend over time (e.g. delivered % per scenario and attempts/s for the proof of work).

The simulator's event trace (`--trace-json <file|->`) is one JSON line per event: `setup` (positions and roles), `links` (audible pairs with SNR), `tx`, `rx` (receivers and collisions), `defer` (duty cycle or busy channel), `send`, `deliver`, `ack`, `move` and `end`. The format is described in `maarse-sim/src/trace.rs`.

In the **Denmark browser simulator**, **Traffic** pairs
WebAssembly `tx` and `rx` events by transmission ID, groups copies by packet
ID when pinned, and draws TCP/Wi-Fi and dedicated LoRa arrivals from `bb` and
`trunk` events. Live hop motion follows those trace records. Its on-screen
pacing uses wall-clock time to keep the trails readable. The simulated-time cursor reads the recent feed buffer while
the engine keeps its current state. See
[Traffic on the map](denmark/README.md#traffic-on-the-map) for retention,
display limits and the Great Belt simulation.

For actual host activity, the dedicated server dashboard has
**Share the public map** and **Share live traffic** under **Settings**. Enable
both and choose **Save and restart**. Both settings are required.
The HTTP(S) endpoint
`GET /api/public/traffic` is intentionally public, allows cross-origin reads,
and exposes local counts by direction and transport in completed one-second
buckets. Keep it disabled if the site's activity timing is sensitive.
On upgrade, installations with **Share live traffic** already on also publish verified
announce observations in `/api/public/network`. The aggregate endpoint keeps
its existing response format.
See the [browser setup and trust boundary](denmark/README.md#real-network-setup-and-privacy).

The version 1 response contains `session` (an opaque process marker),
`second` (the current process-relative second), and `buckets` (nonempty
completed seconds in `[second - 10, second)`). A bucket has its own
`second` plus `rx` and `tx` objects with integer counts for `radio`,
`trunk` and `backbone`. A changed session marker resets the client's cursor.
The disabled endpoint returns 404. The admin event feed still requires login.

For grouped observations, a reporting host can reuse an existing outgoing
TCP peer: set **Observation collector** under **Settings** to
`host:port@collector-public-identity`. A collector accepts reports from the
public identities listed under **Allowed observers**. **Share the public map**
and **Share live traffic** enable local verified announce observations
without observer registration. A dedicated server also publishes markers
at the precision reported by position-sharing nodes, including TCP hosts.
When it receives an accepted announce without a position, the server
clears its previous marker for that node. Nodes flagged mobile by firmware
are excluded from the public map.

The dashboard's **Share open channels** setting 
requires **Share the public map** and publishes new text and traffic from open channels
the collector can identify. The built-in `public` key is known to the
collector. Compatible TCP hosts forward open names with their packets,
including for open channels created on the Android Phone node. The channel
feed verifies deterministic open keys and ignores invitation-key and direct
text. The operator can still use `--public-channel` to supply a name on a
legacy or radio path. Feed history is in memory. See
[Packet observers and public channels](denmark/README.md#packet-observers-and-public-channels)
for setup, availability and the publication boundary.

**Public history.** With **Share the public map** and **Share live traffic** on,
**Public history (hours)** under **Settings** (default 24, 0 keeps nothing)
makes the server keep that many hours of what the two feeds show live: per
minute the packets received and sent per transport and per packet type, the
announces (which node was heard when) and the open-channel messages. It is
written to `public-history.json` in the data folder about once a minute, so a
restart loses at most that. `GET /api/public/history?since=<unix ms>` returns
`buckets` (one per minute: `t`, `rx` and `tx` with `radio`, `trunk`, `backbone`,
and `types`), `announces` (`t`, `addr`) and `messages` (`time`, `channel`,
`sender`, `text`). Like the other public feeds it allows cross-origin reads and
returns 404 when the server does not share it. The Denmark simulator's real
network view uses it to step back 24 hours.

`GET /api/public/network` returns version 1 JSON with `packets`, `channels`,
`messages` and `radio_today`. Packet groups have an opaque ID, a type, total
observation and observer counts, and recent observations with an observer
address, Unix milliseconds, transport, direction, hop count, optional
measured SNR, an optional `path` and an optional `subject`. A local verified
announce can include `subject`, the address of the eligible position-sharing
node it announces. `path` lists the repeaters named in the packet's path field,
as four hex digits each (the first two bytes of the repeater's address): the
route a routed packet follows, or the repeaters a route search has passed.
Floods (channel messages, announces) have no path field and so no `path`.
Messages have a channel, claimed sender prefix, Unix
milliseconds, UTF-8 text and `packet`, the ID of the packet group they came in. `radio_today` reports UTC-day counts since the
current process started. The endpoint returns 404 when the public network
feed is disabled.

## Firmware: status and what is missing

- **Hardware status:** per-feature status is in [Verification](verification/README.md).
- **nRF52840:** compiled for both boards. Bluetooth (Nordic UART) is included.
  - Both boards have the same flash map and no SoftDevice: boot guard 0x1000, swap state 0x2000, firmware slot A 0x3000–0x75FFF (460 KB, the running app), slot B 0x76000–0xE9FFF, mailbox 0xEA000–0xEBFFF, settings at 0xEC000 with their spare sector at 0xEF000, OTA meta page 0xF0000 (see "Firmware updates"). From 0.9.21; a board on an older release needs one flash by cable. Bench-tested on a XIAO nRF52840 and a WisMesh Tag (2026-12-10).
- **ESP32-S3:** built for both boards with Espressif's Xtensa toolchain (about 550 KB app on the Heltec V4, of which about 220 KB for Bluetooth; the app partition is 2 MB). `--features check-esp32c6` still type-checks the code against the ESP32-C6.
  - Settings (with their spare sector at 0x216000) and mailbox are in the partition `maarse` at 0x210000 (see `firmware/esp/partitions.csv`). The app is in `ota_0`/`ota_1` (see "Firmware updates").
  - Heltec V4: the default transmit power is 10 dBm, because the PA adds about 7–10 dB on top. The PA control (GPIO7/2/46) follows Meshtastic for the GC1109 version. If your board has the KCT8103L (newer V4), the control may need adjusting.
  - Bluetooth (Nordic UART) is included: esp-radio's BLE controller with TrouBLE as host, the same GATT service, frames and name (`Maarse-xxxx`) as on nRF. The controller uses a 72 KB heap (esp-alloc). 
- The pin assignments are taken from Meshtastic's board files.

## Offline map of Denmark (host side)

The host can download a free vector map of Denmark (Protomaps, OpenStreetMap data) into `<data>/map/` and serve it with HTTP Range at `/map/denmark.pmtiles`, together with the MapLibre files, style, fonts and sprites at `/map/*` (public read-only data, no access key). Two levels: overview (zoom 0-10, 22 MB) and detailed (zoom 0-13, about 185 MB). Calls: `GET /api/map/status`, `POST /api/map/check|download|cancel|delete|manifest`. The manifest address is the `--map-url` setting (default: the `map-dk` release of this repository, published by the manual workflow `map.yml`). Server mode does not serve the map. Full description, measured sizes, licences and publishing steps: [map.md](map.md). The web client and the Android app can draw it.

## New radio by cable, from the Android phone (from 0.9.27)

**You > Radio > New radio by cable** puts firmware on a board plugged into the phone's
USB port: Heltec V4 and XIAO ESP32-S3 through the chip's ROM loader, XIAO
nRF52840 and WisMesh Tag through their UF2 bootloader (the app writes the drive
itself; no folder has to be picked). It downloads the newest release from GitHub
and checks it against `SHA256SUMS`, or takes a file chosen on the phone. The
identity and settings area of an ESP32-S3 board is not written, unless **Erase
everything on the radio** is on: the same factory reset as in the
[web flasher](#web-flasher), off by default and asked about once more before it
starts. The app's own
connection is stopped while it writes and started again afterwards. The two
MeshCore gateway builds for the Heltec V4 (OLED and TFT) are listed too; their
Wi-Fi and backbone settings are kept when the board already has that layout
and nothing is erased.

Status: the ESP32-S3 steps were tried from a PC on a Heltec V4 (66 s, checksum
matched). 

**Without internet:** the phone can keep the newest released firmware for all
these boards (about 7 MB). The app asks once (in the welcome steps, or at the
first start after this version) and the switch is on the same page. It looks for
a new release once a day on an unmetered connection; **Look for a new version
now** does it at once. Without internet the kept file is used. The PC host
already keeps the newest over-the-air firmware by itself; the web flasher needs
internet.

The notification settings have **Hide the ongoing notice**, which opens Android's
setting for the "Connection" notification (Android only).

## Firmware updates (signed, over USB, Bluetooth and the net)

State-changing radio administrator commands reserve a monotonically increasing
counter range in flash. After a reboot the radio rejects commands inside the
previously reserved range. If this happens immediately after maintenance, retry
after the remaining counter interval has passed (up to 60 counter values after
the last reservation). A flash write error prevents the change. If a radio
answers "Could not reserve a persistent remote command counter", connect to it
over USB or Bluetooth and save its administrator list again; this clears data
that another firmware left on the board. Local USB and Bluetooth administration
use the existing companion session.

A repeater in the field can be updated without being brought in, with the fast GFSK update (see [Updating firmware, guided](#updating-firmware-guided-from-0919)). 

**From the host: USB, Bluetooth and Wi-Fi radios.** A radio that is attached to a `maarse-host` (a USB modem, a Bluetooth modem from the phone, or an ESP32 that joined the host over Wi-Fi) is listed in the web client under **You > Radio > Firmware > Your radios** and in the Android app under **You > Radio > Firmware**, with the version it runs and an **Update** button when something newer is available. The host fetches and pushes, the radio only receives: it needs no internet and no open port.

- *Sources.* The newest GitHub release (the signed `maarse-<board>-ota.manifest` and `.bin`; the host uses `curl`, the Android app downloads the files itself and hands them to the host), or the person's own build (pick the `.manifest` and the `.bin`; kept under `<data>/firmware/local/`). Downloads are kept under `<data>/firmware/github/`. The host refuses a manifest that is not signed with the release key built into it (when the build has one); the radio checks the same and also the board, the version and the SHA-256.
- *Safety.* Nothing on the way is trusted. A radio keeps its old firmware in the other A/B slot and goes back to it if the new one does not start. An update never goes to an older version, and the "allow older" flag is ignored over a modem link. Only one update runs at a time, and the list asks before it starts because the radio is away for about a minute.
- *Transport.* USB and Bluetooth modems use the same stream as before; a Wi-Fi modem carries the commands on its existing link (protocol-spec section 8.2, "Firmware updates through a modem link"). 200-byte chunks, stop-and-wait with resume: an interrupted update continues from the first unfinished 4 KB block, also after a restart of the radio.
- *API.* `GET /api/firmware`, `POST /api/firmware/check`, `POST /api/firmware/upload?name=<file>[&source=github]`, `POST /api/firmware/update` (`{"id": link, "source": "github" | "local"}`) and `POST /api/firmware/stop`, in `maarse-host/src/fwupdate.rs`, behind the same access key as the other `/api/` calls.
- *Trial and confirmation.* After the install the host waits for the radio to come back (found again by name, 16 minutes at most). A new image runs on trial for 15 minutes (`OtaState` 6, `next` = seconds left); when the radio answers twice on the new version, the host sends `OtaConfirm` (keep) by itself and the job ends as done. A radio that went back reports state 7, and the job fails with "The new firmware did not start properly, so the radio went back to the previous version." `POST /api/firmware/confirm` (`{"id": link, "keep": true | false}`) is the manual **Keep this version** / **Go back**; `/api/firmware` lists `trial`, `trial_left` and `rolled_back` per radio and `trial_left` in the job. The PC web client, the Android app and the server page show the same states. nRF52840 radios have the same trial since the two firmware slots (from 0.9.21). After a direct update from the web client (no host), press **Fetch status** and then **Keep this version**; otherwise the node goes back after 15 minutes.
- *One-time USB step.* Firmware from before this change cannot answer on a Wi-Fi link, and an older radio on USB does not tell its board. The list says so; update it once with the web flasher, and from then on it updates from the list. The node firmware of this change (the `OtaInfo` event 0x9b that tells the board, and the Wi-Fi channel) has been released since.
- *Not done.* A radio that is only connected over Bluetooth to the Android app (no host) still has no update screen in the app; the web client's **Update the connected radio directly** and the web flasher do that. Radios that are not attached to a host (a repeater on a mast that is only on LoRa) cannot be updated this way; use **Update a repeater** instead (see "Updating firmware, guided").

**Signing.** A release is an image and a 112-byte manifest: board ID, version, size, SHA-256 and an Ed25519 signature (the format is in `maarse-crypto/src/ota.rs`). The node only installs when the signature matches the release key in the firmware, the board ID matches, and the version is newer than the running one (anti-rollback). Only locally (USB/Bluetooth) can an older version be allowed with a flag; via the net the flag is ignored.

```sh
cargo run -p maarse-uf2 --bin maarse-sign -- keygen release.key       # once; prints the public key
export MAARSE_RELEASE_PUBKEY=<hex>  MAARSE_FW_VERSION=0.2.0           # built into the firmware
MAARSE_SIGN_KEY=release.key ./scripts/build-firmware.sh xiao-nrf52840  # -> dist/maarse-xiao-nrf52840-ota.bin + .manifest
```

- OTA is disabled without a valid `MAARSE_RELEASE_PUBKEY`. The firmware rejects the public development key. For OTA testing, generate a separate test signing key and configure its public key in the test firmware.
- CI checks the configured Ed25519 public key before building and checks that an online signing key, if provided, matches it. A release with no configured public key has OTA disabled.
- maarse-sign sign takes an ELF, `.uf2` or `.bin`. On the nRF52840 the image is the app alone, from slot A (0x3000) and at most 471,040 bytes (the boot guard in the cable UF2 is left out); on the ESP32-S3 an ESP-IDF app image from `espflash save-image` (the build script makes `dist/maarse-<board>-app.bin`).
- The version is `major.minor.patch` (u32: major << 16 | minor << 8 | patch). Without `MAARSE_FW_VERSION` the crate version is used.

**Companion commands** (0x14–0x17 kept free for parallel work):

| Code | Name | Content |
|---|---|---|
| 0x18 | `OtaBegin` | req (u16), flags (bit 0: allow older, local only), manifest (112) |
| 0x19 | `OtaChunk` | req, offset (u32), data (≤ 240 locally, 128 over radio; offset and length multiples of 4 except the last chunk) |
| 0x1a | `OtaEnd` | req, apply (u8): install and restart |
| 0x1b | `OtaStatus` | – |
| 0x1c | `OtaConfirm` | req, keep (u8): keep the firmware on trial (1) or roll back now (0) |
| 0x9a | `OtaState` | req, state (0 ready, 1 receiving, 2 verified, 3 installing, 4 error, 5 unsupported, 6 trial (next = seconds left), 7 rolled back), next offset, size, version, running version, text |

All four can be sent via `Remote` (0x0c) to a node you are an administrator of; the reply comes as `RemoteReply`. The transfer is stop-and-wait: the client sends the next chunk when the reply with the next offset has arrived, so duty cycle and loss are handled by themselves. Progress is stored per 4 KB block on a meta page in flash, so an interrupted transfer resumes from the first unfinished block – even after a restart. SHA-256 is checked when the last chunk has been written, and again right before installation. The control counter in `Remote` now always increases (also several times per second).

**The web client:** the *Firmware* button – choose `.bin`/`.uf2` + `.manifest`, this node or a remote node, progress with estimated time, *Stop*, *Resume* and *Get status*. The client checks size and SHA-256 against the manifest before it sends. A `.uf2` is turned into the same image as `maarse-sign` makes (all 256-byte pages from the lowest to the highest, gaps = 0xFF). Without a reply within 5 s (local) / 60 s (radio) the client asks for the status, and the transfer continues from there. maarse-host is not updated itself, but forwards to radio nodes.

**nRF52840: two firmware slots (from 0.9.21; bench-tested 2026-12-10).** The SoftDevice region, which Må:rse never used, is gone, and both boards have this map:

```text
0x00000  MBR (Nordic)                     0xEA000  mailbox
0x01000  boot guard (4 KB)                0xEC000  settings
0x02000  swap state                       0xEF000  settings, spare sector
0x03000  slot A: the app (115 pages)      0xF0000  OTA meta page
0x76000  slot B: update and old app       0xF4000  UF2 bootloader (never written)
```

An update is written to slot B while the node runs. On installation the node checks the vector table, marks "swap" on the state page and restarts. The boot guard (`firmware/nrf-boot`, a small program the UF2 bootloader starts first) exchanges the two slots page by page with the swap of `embassy-boot`, which records its progress, so a power cut at any point is picked up at the next start. The node answers again about 35 to 40 seconds after the install (measured). The new firmware then runs on trial: `OtaConfirm` with keep writes one word and keeps it; any restart before that (reject, 15 minute deadline, crash, the 60 s watchdog the guard starts, power cut) makes the guard swap back, and the old firmware reports "rolled back". The guard also covers a firmware that cannot be swapped back: it starts the watchdog before every app, and after 8 starts in a row in which the app did not run for 10 seconds it stops at the USB drive. Without a computer the bootloader leaves the drive after a few seconds and the app gets 8 new tries. The swap and trial logic is in `maarse-nrfboot`, with tests that cut the power at every flash operation of a model. On the XIAO the swap survived 30 forced resets in each direction.  Identity, settings, administrators, contacts and mail stay where they were.

**Switching a board from the older layout** needs the cable once: write the new `.uf2` to the bootloader drive (UF2 bootloader 0.4.1 or newer). An older Må:rse firmware that is offered an update built for the new map receives it and refuses to install it. **Going back** to an older release, or to MeshCore or Meshtastic, needs the SoftDevice restored first (the Adafruit bootloader package with S140, by serial DFU); an older `.uf2` alone does not start.  The bootloader is never written, so a double press on reset always gives the USB drive.

**ESP32-S3** (`esp-bootloader-esp-idf` 0.6 has `OtaUpdater`): a new partition table with `otadata` (0xD000, 8 KB; `nvs` shrunk to 16 KB), `ota_0` at 0x10000 (where `factory` was), `maarse` unchanged at 0x210000 (OTA meta page at 0x213000) and `ota_1` at 0x220000 – 4.1 MB in total, so the board must have at least 8 MB flash. The new app is written to the partition that is not running; `otadata` points to it, and the node restarts. If the new app is invalid, the bootloader starts the old one. At start-up the running app is marked as valid. **Transition:** nodes with the old table (`factory`) must be flashed once over USB with the new table (`build-firmware.sh <board> flash`, which also erases `otadata`); identity and settings are kept, because `maarse` does not move. With the old table the node answers "unsupported".

**Airtime over LoRa** for a 300 KB image (2,378 chunks of 128 bytes; per chunk a packet of about 230 bytes, a reply of about 113 bytes and two acknowledgements; one hop):

| Radio | Chunk | Reply | Total airtime | Sender's share | At least at 10 % duty | at 1 % |
|---|---|---|---|---|---|---|
| SF9, 125 kHz (default) | 1.18 s | 0.65 s | 1.6 h | 0.95 h | about 10 h | about 95 h |
| SF7, 125 kHz | 0.37 s | 0.20 s | 0.5 h | 0.3 h | about 3 h | about 30 h |
| SF7, 250 kHz | 0.19 s | 0.10 s | 0.24 h | 0.15 h | about 1.5 h | about 15 h |
| SF11, 125 kHz | 4.7 s | 2.6 s | 6.2 h | 3.8 h | about 38 h | – |

**Shelved (November 2026):** updating over LoRa itself (not the fast GFSK update above) takes too long (about 1.6 h for the nRF52840 and 3 h for the Heltec V4 at SF7/250 kHz, many hours at SF9) and is not used. Update over USB or Bluetooth, or with the fast GFSK update. The code is kept.

Every extra hop repeats all of it. **Original recommendation:** update neighbours directly (one hop) on 869.4–869.65 MHz (10 %), temporarily switch both the repeater and the sender to "Fast (SF7, 250 kHz)" during the update, and switch back afterwards. The transfer can be stopped and resumed, e.g. over several nights.

**Rescue if something goes wrong:** nRF52840: double press on reset → the USB drive appears → drag `dist/maarse-<board>.uf2` over (the bootloader is never touched). ESP32-S3: hold BOOT down, press RESET, and flash with `espflash flash --erase-parts otadata --partition-table firmware/esp/partitions.csv <elf>` (or `esptool.py write_flash 0x0 dist/maarse-<board>.bin`).

## Releases (signed)

```text
python tools/release.py 0.5.0                    # builds and signs dist/release-0.5.0/
python tools/release.py --verify dist/release-0.5.0
maarse-sign verify-release --pubkey <hex> <dir>    # check a release without the script
```

**Version number (from 0.9.23).** `version.txt` at the repository root is the one source: raise it before tagging a release. The host, the server, the Windows files and the Android app show it; the release workflow and `tools/release.py` override it with the release's number through `MAARSE_VERSION`, and the workflow warns when the file lags behind. Android's `versionCode` is made from it (0.9.22 is 9022; earlier app builds had at most 5), so each release must have a higher number for the app to install over the one before. Firmware has its own number (`MAARSE_FW_VERSION`).

The first time, the keys are made in `~/.maarse/release/` (never in git): `release.key` (Ed25519) and `release.pub`, plus `android.keystore` with its password in `android.pass`. **Back up the folder.** Without `release.key` nodes in the field cannot be updated over the air with new releases, and without the Android key the app cannot be updated over an installed version.

A release contains firmware for all four boards built with the release key (`MAARSE_RELEASE_PUBKEY`), so they only accept updates signed with it, plus the signed OTA packages (`-ota.bin` + `.manifest`), `maarse-host-<v>.exe`, `maarse-<v>.apk` signed with the Android key and `SHA256SUMS` with `SHA256SUMS.sig`. The signature is Ed25519 over `"maarse-release-v1
"` and SHA-256 of `SHA256SUMS` (`maarse-crypto/src/ota.rs`).

## License

The code is released under either MIT or Apache-2.0, at your option. The specification is released under CC-BY 4.0.


### Public web access with Caddy and Let's Encrypt

Run the MAARSE web listener on loopback and require the access key even on
that interface. Add these options to the host's existing command or service.

```sh
--http 127.0.0.1:8080 --require-key
```

Point your public DNS name at the Caddy host and allow inbound TCP 80 and 443
for the standard ACME challenges and HTTPS. Replace the example hostname
with your own in the Caddyfile.

```caddyfile
mesh.example.org {
    tls {
        issuer acme https://acme-v02.api.letsencrypt.org/directory
    }
    reverse_proxy 127.0.0.1:8080 {
        header_down Set-Cookie "(.*)" "$1; Secure"
    }
}
```

Caddy terminates HTTPS and upgrades WebSocket requests automatically. Enter
`https://mesh.example.org` in the browser or Android host settings. Update the
host before distributing clients that send access credentials in headers.
Query-string keys are disabled by default. For a temporary migration on a
trusted network, `--allow-legacy-web-token` enables old clients that send
`?token=`. Avoid exposing those credentials to access logs and remove the
option after the clients are updated. Treat `Sec-WebSocket-Protocol` as a credential
header for the browser client.

Keep the backbone TCP port behind a VPN or restrict it to known peers when
running a private backbone. The Caddy route above covers the web listener.
See the [Caddy HTTPS documentation](https://caddyserver.com/docs/automatic-https)
and [reverse proxy documentation](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy).
