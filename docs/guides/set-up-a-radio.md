# How to set up a radio with the guide

> **Type:** how-to guide · The guided setup in the PC web client and the Android app. Same steps and words on both. Design: [docs/mockups/setup-wizard-v2.html](../mockups/setup-wizard-v2.html).
> **Status:** working copy (not released). Tested in a browser against a mock radio (with a stand-in map style, no tile server) and built for Android; **not run on a real radio or phone yet, and the real OpenFreeMap tiles were not loaded in the test**.

## Start

- PC: connect a radio over USB (Chrome or Edge), then **Mesh › Set up this radio** or **Settings › Set up a radio**.
- Android: connect the radio over Bluetooth ("Through my radio only"), then **Mesh › Set up this radio**.
- First start of a new person: after the welcome, name, how to use Må:rse and the account, "Do you have a Må:rse radio?"
  answers **Yes** into this guide. The radio is asked only once: if the person already chose a radio in the "how to use
  Må:rse" step ("Through my radio" on Android, "Through a radio on USB" on the PC), the guide opens straight away and
  the "Do you have a Må:rse radio?" step is skipped. The first-start step no longer asks about a radio for the other ways.

## The steps

| Phase | Step | The radio gets |
| --- | --- | --- |
| Purpose | What should this radio do? (Repeater, My own radio, Relay under More roles) | role |
| Who it is | Name (checked against the radios this device has heard) | name |
| Who it is | Who looks after it, and who may manage it from a distance | site owner text (at most 40 bytes), administrator list (at most 4) |
| Where it stands | Place on a zoomable street map or typed, and who can see it | sharing precision and coordinates |
| Where it stands | Antenna height above the ground and gain (not for My own radio, can be skipped) | site |
| Where it stands | Regions (can be skipped) | region list |
| Connection | The choices depend on the role (below); then Wi-Fi name and password if Wi-Fi was chosen | Wi-Fi and server |
| Protect and finish | Own 6-digit Bluetooth code (123456 refused) | Bluetooth code |
| Protect and finish | Review with a Change link on every row, then the run | |

The run sends the settings (the Wi-Fi last, because the radio restarts), reconnects, and **reads every value back**
from the radio: name, owner, antenna, place, regions, administrators, Bluetooth code, role and Wi-Fi. A value the radio
did not keep is reported by name. A Wi-Fi radio is then followed until it has joined the network and linked to the
server.

## Things to know

- **The connection choices depend on the role.** A repeater or a relay stands alone, for example on a roof, so it is
  offered **Wi-Fi** (recommended) and **Radio only**, never "Antenna for this computer/phone". **My own radio** is
  offered **Antenna for this computer/phone** (recommended), **Wi-Fi** and **Radio only**. A radio without Wi-Fi hardware
  gets only what does not need it (a repeater: Radio only; my own radio: the antenna and Radio only), with a note.
  If the role is changed after a choice was made that the new role does not offer, the choice goes back to the
  recommended one, and the review and the commands follow it. A repeater that stays next to the computer and uses its
  internet is not part of the guide; set it under **Advanced** (Radios, role).
- **The map.** The place step uses the same map component as the Map tab (web: MapLibre GL from `/map/`; Android:
  `MapBackground`), zoomable to street level with + and - buttons (48 px), pinch or scroll. Tap or click puts the pin.
  **Tile source:** the map file on this computer or phone if one is installed (works offline, nothing leaves the
  device); otherwise **OpenFreeMap** (`tiles.openfreemap.org`) over the internet. In that case the tile server sees the
  address of the device and the area you look at; the screen says so under the map. The place itself (the pin) is
  never sent to the map server, and the region lookup still runs on the device. With no internet and no map file (or
  the online map turned off in the Map tab), the guide falls back to the outline of Denmark, with a hint.
- **Antenna height** is metres above the ground where the mast stands, not above sea level. A roof of a two-storey
  house with a short mast is about 10 m. The gain is printed on the antenna or its box; 2 to 5 dBi is common.
- **Language.** Every text of the guide and the first start has a Danish entry in `i18n/da.json`
  (until it is merged into `i18n/da.json`; texts that exist in `da.json` are not repeated). Texts without an entry stay
  English, so the guide looks mixed in Danish until the merge.

- **Region suggestion.** The regions `dk` and the region of the place (`hovedstaden`, `sjaelland`, `syddanmark`,
  `midtjylland`, `nordjylland`) are pre-selected. The lookup runs **on the device** from simplified borders
  (`maarse-client/regions-dk.json`, about 16 KB, shared by web and app; source Natural Earth admin-1 1:10m, public
  domain; tolerance 1.1 km, so a place within about a kilometre of an inland border can get the neighbour). A point in
  a harbour or fjord takes the nearest region within 3 km. Outside Denmark nothing is suggested. The place is never
  sent anywhere. Rebuild with `python tools/make_regions_dk.py`; checks: `node tools/regions_dk_test.mjs` and the
  Android unit test `RegionLookupTest`.
- **Owner is text.** Others see the owner only when the antenna height is set (the announce carries the site field
  only then). A signed link between radio and account is proposed in [ADR 0014](../decisions/0014-signed-owner-link.md).
- **Administrators** are the devices of your account, remembered the last time the account was seen on this device,
  plus the radio's current administrators. With no known device the list is left as it is.
- **Radio only / antenna for this device** send no Wi-Fi settings, but switch Wi-Fi off (and restart the radio) if it
  was on.
- **Not in the guide yet:** the host passing the settings on to a radio it holds (the guide says "connect the radio
  first"), a Wi-Fi network list on PC, the name check over the whole network, the final "heard by the network and on
  the map" check, and copying a setup to another radio.

## Check it

```text
node tools/regions_dk_test.mjs
node tools/setup_guide_browser_test.mjs [screenshot folder]     # headless Edge/Chrome, mock radio
cd android && gradlew testDebugUnitTest --tests dk.maarse.app.RegionLookupTest --tests dk.maarse.app.GuideLinksTest
```
