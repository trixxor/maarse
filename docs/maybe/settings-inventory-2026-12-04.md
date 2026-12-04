# Settings inventory and Simple / Advanced placement

> **Type:** working inventory · **Status:** proposal, nothing built · **Date:** 2026-12-04
> Mockup: [docs/mockups/setup-modes.html](../mockups/setup-modes.html)

Source: the menus and field lists in `maarse-client/index.html` (Settings sidebar, `HS_FIELDS`, `HS_PART`), the Android app (`Me.kt`, `Settings.kt`, `ManageSettings.kt`, `ManageNode.kt`, `SoundSettings.kt`, `Account.kt`), and the generated `docs/reference/settings.md`. Read from the code on 2026-12-04; not run on devices. Firmware-only values are listed from what the app can set, not from the firmware source.

## 1. Where settings live today

| Surface | Entry points |
| --- | --- |
| Android, Me tab | Profile card · Account and devices · **How this phone connects** (3 modes + server) · Name and position · Internet link and post office (host only) · Role and regions · Firmware · MeshCore setup / Sending settings / Repeater admin · Notifications and sounds · Language · Keep running in background · Traffic and debugging · Experimental |
| PC web client, Settings | Overview · Account · Contact card and QR · Name, position and sharing · Backup and recovery · **How this computer connects** · Connections · Radios, role and regions · Firmware · Range · Experimental · War driving · MeshCore setup · Notifications and sounds · This computer · Service · Traffic · Appearance and language · Keyboard shortcuts |
| maarse-server dashboard | `server.html` Settings tab (same host options plus admin, war-driving, public map) |
| `settings.txt` | one line per `--option`, shared by host, server and the Android phone node |
| Radio (firmware) | name, role, regions, site, sharing precision, admins (max 4), Bluetooth code/name, Wi-Fi, frequency/SF/bandwidth/power (remote trial-and-confirm) |

## 2. Findings that shape the redesign

1. **Three-to-four "modes" on Android** (`This phone is the node`, `Through my radio only`, `My home computer`, `Server on this phone`). Many settings exist only in one of them (`hostPage`, `host` flags in `MeScreen`). This is the confusion the user described. The mode is an implementation detail and goes away.
2. **Two role vocabularies.** The radio has Client / Repeater / Relay / Anchor / Auto; the host has `client | repeater | anchor`. The Android text even tells people to switch connection mode to set the radio role (`Settings.kt` lines 202-205). One role setting in people's words is needed.
3. **Name, position, sharing, site, admins, Bluetooth code and regions** are one Android screen (`NodeSection`) shown under two menu rows ("Name and position", "Role and regions"). The PC has them split across Profile, Radio and Backup pages.
4. **Same option, two homes.** Regions exist on the radio (`setRegions`) and in the host (`--region`). History, mailbox and post office exist in both Android HOST_FIELDS and PC `HS_FIELDS` with different wording.
5. **Host fields are a flat list of flags** (Android `HOST_FIELDS`/`SERVER_FIELDS`, PC `HS_FIELDS`), written to `settings.txt` with a restart. There is no shared description, so wording and grouping differ between Android and PC. A single settings description in the core would remove this (see the side question in the conversation).
6. **An observer flag already exists:** `--observe-to <peer@key>` (report packet observations over a TCP peer link) and `--observe-allow`. The "share anonymous statistics" opt-out is the Simple-mode face of this flag; it needs a default target (nj01) and a per-device switch, not a new mechanism.
7. **Setup guides exist in three places:** PC "Set up a radio" (Web Serial only), Android `SetupGuide.kt` (not installed or tested), and the first-start `Welcome` screens in `Me.kt`. They overlap with the mode chooser.


## 2b. Where a setting lives: radio or host (checked in the code)

The column **Lives in** in section 3 uses these values. They decide whether a setting can be changed from afar and where it is shown.

| Value | Meaning | Remote administration |
| --- | --- | --- |
| **Radio, remote** | Stored in the radio. An administrator can change it over the radio network. | Yes, `on_control` in `firmware/common/src/node.rs` accepts it |
| **Radio, local** | Stored in the radio, but only changed at the radio (USB, Bluetooth). | No: the remote handler answers "The command cannot be controlled remotely" |
| **Host** | Stored in `settings.txt` of a maarse-host on a phone, PC or server. | Only where that host runs |
| **App** | Stored in the app (notifications, language). | n/a |

What the firmware accepts remotely (from `on_control`): radio values (`SetRadio`, `SetRadioTrial`, `ConfirmRadio`: tried first, saved on confirm, else the node goes back), role (`SetRole`), name, regions, position sharing, site (antenna and owner), Bluetooth name and code, firmware update (OTA), spectrum recording, sensor recipes and owners, and the reads (stats, neighbours, radio, names). **Not remote:** the administrator list, Wi-Fi, announce now. The Android `RemoteAdmin.kt` exposes name, regions, sharing, site, Bluetooth name and code and the radio trial; I did not check whether the app or web client expose the remote role or firmware update. Remote commands need an administrator (or a device of an owner) and a counter that increases, so replays are ignored.

Consequence for the build: a change to a remote radio is a request that takes effect when the radio answers; radio values get "try, then confirm". Only host settings need a PC or server that is on.

## 3. Inventory and placement

Legend: **S-guide** = a step in the first-start guide · **S-home** = visible on the Simple home page · **Adv** = Advanced only (group in brackets) · **Drop** = remove or merge.

### Me

| Setting | Today | Placement | Note |
| --- | --- | --- | --- |
| Name | Android Node page; PC Profile | S-guide (step 3) + S-home; Adv [Me] | check free name against nearby radios |
| Picture / initial | Android avatar | Adv [Me] | |
| Account and linked devices | Android Account; PC Account | S-home hint after setup; Adv [Me] | shown only when a host can hold it |
| Administrators (max 4) | Android `AdminSection`; PC Radio | Adv [Me] | one address per line today; needs picker from linked devices |
| Backup and recovery phrase | PC Backup | S-home prompt; Adv [Me] | |
| Contact card and QR | PC | S-home action; Adv [Me] | |
| Position sharing precision, battery/uptime sharing | Android Node; PC Profile | S-guide (with place); Adv [Me] | |
| Use phone's GPS | Android Node | Adv [Me] | |

### My radio

| Setting | Today | Placement | Note |
| --- | --- | --- | --- |
| Which radio (USB / Bluetooth / Wi-Fi modem) | Android mode chooser + BlePicker; PC How this computer connects | S-guide (step 2, automatic) ; Adv [My radio] | no "mode"; guide only finds and checks |
| Role (client / repeater / relay / anchor / auto) | Android Node (radio) + host `--role`; PC Routing role | S-guide: Portable or Repeater; Adv: full list in plain words | unify the two vocabularies |
| Region preset (Denmark) | not present; frequency set by firmware | S-guide automatic; Adv [My radio] | the preset sets all radio values |
| Frequency, SF, bandwidth, TX power | remote trial-and-confirm (`ManageNode`); not editable locally | Adv [My radio], with warning outside the preset | same-radio-settings rule: all nodes one setting |
| Regions for channel forwarding (`--region`, radio regions, strict) | Android Role and regions; PC Regions | Adv [My radio] (guide suggests from place) | one list, written to radio and host |
| Bluetooth name, own 6-digit code | Android BleSection; PC Radio | S-guide for repeater (forced own code); Adv [My radio] | factory code 123456 must be replaced |
| Wi-Fi (SSID, password) | PC guide, Android guide | S-guide (repeater only); Adv [My radio] | |
| Site: antenna height, gain, owner, lat/lon | Android SiteCard; PC Profile | Adv [My radio]; S-guide for fixed repeater | public information |
| Radio beeper (`--radio-quiet`) | Android HOST, PC LoRa radio | Adv [Messages and sound] | |
| Serial port, baud | PC LoRa radio (serial) | Adv [More], only when a USB modem is used | auto-detected in Simple |
| Firmware update and source | Android Firmware; PC Firmware | S-home notice "update ready"; Adv [More] | |
| Announce now / announce interval (`--send-every`) | Android Node, HOST | Adv [My radio] | |
| Antenna and spectrum tools, range, GPS, ping, crawl, DHT, recordings | Experimental pages | Adv [More] > Tools | unchanged |

### Network

| Setting | Today | Placement | Note |
| --- | --- | --- | --- |
| Join public backbone / link to nj01 (`--public`) | Android HOST; PC Backbone | S-guide (default on for clients, on by default per the clients-join-nj01 rule); Adv [Network] | |
| **Share anonymous statistics (new, observer)** | `--observe-to` exists, no switch | S-guide (opt-out, default on, only when a radio and a link exist); S-home; Adv [Network] | decide: hashed sender, history on nj01 |
| Extra peers (`--peer`), DHT seeds, `--seed-dns`, `--listen`, public address | Android HOST; PC Backbone | Adv [Network] | `--listen` only on Wi-Fi |
| Post office on/off, quota, replica ids | Android HOST; PC Storage | S-home status ("needs a PC that is on"); Adv [Network] | not a guide step |
| My mailbox (`--mailbox`) | both | Adv [Network] | |
| No relay for NAT hosts, no bordercast, min peers | both | Adv [Network] | |
| UDP, KISS, serial-link, trunk, TUN/VPN, MQTT | PC Connections | Adv [Network] > Links | PC / server only |
| MeshCore: setup, sending settings (path hash, scope), repeater admin | Android MeshCore rows; PC MeshCore | Adv, **own violet group MeshCore** (not inside Network), per `docs/redesign-c-spec.md` | separate identity, never mixed in |
| Blocks, modem key | server | Adv [More] (server) | |

### Messages and sound

| Setting | Today | Placement | Note |
| --- | --- | --- | --- |
| Notify: direct, channel | Android App; PC Notifications | S-guide (step 5); Adv | |
| Sounds per kind | Android SoundSettings; PC `renderSoundSettings` | Adv [Messages and sound] | |
| Quick replies | Android Auto / Chats | Adv [Messages and sound] | messaging stays in the car (CLAUDE.md) |
| Android Auto read aloud and reply | car module | S-guide (phone only); Adv | |
| Keep running in background | Android BackgroundRow | S-guide (phone only, the Android prompt); S-home when off | |
| History days, no history (stored unencrypted) | both | Adv [Messages and sound] with the privacy note | |
| Largest file, file mailbox sizes | both | Adv [More] | |
| Alerts: bulletin keys, alert roots, issuer key/cert | both | Adv [More] > Alerts | |

### More

| Setting | Today | Placement | Note |
| --- | --- | --- | --- |
| Always-on host (service on PC, Pi, VPS; `--service`, `--http`, `--no-browser`, `--require-key`) | PC This computer + Service; Android server mode | Adv [More] > Home server | never in the guide |
| Language | both | Adv (and device language by default) | i18n plan |
| Appearance (theme), keyboard shortcuts | PC | Adv [More] | |
| Traffic and debugging | both | Adv [More] | |
| War driving, public map, public traffic/history, share open channels, `--public-channel` | PC War driving; server Settings | Adv [More] > Sharing | server options stay on the dashboard |
| Reset all to default | missing | Adv [More] | new |

### Lives in, per setting

| Setting | Lives in |
| --- | --- |
| Name, position sharing, battery/uptime sharing, site (antenna, owner), regions | Radio, remote |
| Role | Radio, remote (firmware accepts `SetRole`) |
| Frequency, SF, bandwidth, power | Radio, remote (trial and confirm) |
| Bluetooth name, Bluetooth code | Radio, remote |
| Firmware update | Radio, remote (OTA) and from a host |
| Wi-Fi (SSID, password), administrator list, announce now, announce interval | Radio, local |
| Radio beeper | Host (`--radio-quiet`, sent to the radio) |
| Link to nj01 (`--public`), peers, DHT seeds, listen, public address, `--observe-to` | Host (a radio with Wi-Fi holds its own link to nj01: Radio, local) |
| Observer switch ("share anonymous statistics") | Per device. A radio with Wi-Fi sends itself; a phone or PC with a radio sends what that radio heard (Host) |
| Post office, mailbox, quotas, MQTT, VPN, UDP, KISS, trunk, history, file sizes, alerts keys | Host |
| Account, linked devices, recovery phrase | App and host identity |
| Notifications, sounds, language, keep running in background, theme | App |

## 4. What this means for the build

- Simple needs: the guide (6 steps), the home status page, the observer switch, and automatic radio checks. All other items already exist and only move.
- Advanced needs: five groups on both surfaces, driven by one description of each setting (group, label, help, default, simple/advanced flag, where it is stored). Today Android and PC keep separate field lists; that is the main source of drift.
- To decide before building: whether the observer setting is per device or per account; whether sender hashes are sent raw or re-hashed daily; how unreachable settings are queued when no host is connected.

## 5. Design rules the mockup follows

From `docs/redesign-c-spec.md`, `ui/Design.kt`, `ui/MeParts.kt` and the client CSS: four places (Chats, Map, Nodes, Mesh) on both surfaces; settings open from the avatar; phone sub-pages have a back arrow and no tab bar; grouped lists (green group title, rounded group, 56 dp rows, chevrons, `SwitchRow`, `ValueRow`); PC settings sidebar with small uppercase group headings and a label/control form grid; MeshCore is a separate violet group; amber means waiting, red means act; 48 dp touch targets; no Claude attribution; English text.
