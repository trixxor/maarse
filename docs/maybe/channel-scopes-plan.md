# Channel scopes (areas): build plan

Status: approved by the user 2026-12-07 ("make it for both"). Branch `channel-scopes`
(off `airtime-compact-frame` at 6b55f1c). Work is done by Sonnet agents in small
batches, at most two at a time, each with a NOTES.md (done / left / how to rerun).

## Goal

A scope (shown to people as an **area**) does two things, on Må:rse channels and on
MeshCore channels alike:

1. **Reach (sending).** Each channel has its own area. Repeaters only pass a
   message on inside that area. One area per channel, so one copy per message.
2. **Sorting (receiving).** Each received channel message carries the area it was
   sent to. The chat shows it and can be filtered by it.

Scope is sorting and saving airtime, not access control: anyone can tag any area.
Closed nets belong to the network-key idea.

## What exists today

| | Må:rse | MeshCore (backbone worker) |
| --- | --- | --- |
| Tag on the packet | 16-bit region ID in clear (`FLAG_REGION`, spec 5.12) | transport code: HMAC with key SHA-256(`#name`)[0..16] |
| Per channel | yes: `#name@region` at join; same channel address with or without the region | no: one list in `radio.txt` for all floods, one copy per region |
| Repeaters filter | yes (`Router::regions`, `strict`) | yes (MeshCore `region put`) |
| Receiver sees the area | no: `ChannelReceived` (0x84) has no region; history has none | no: `onChannelMessageRecv` ignores transport codes; history line `in ts hex` |
| UI | join box hint `#channel@region` (web only); MeshCore "Sending settings" field | — |

## Area names

One set of names for both systems, ASCII lower case, letters/digits/dash:
`dk`, `nordjylland`, `midtjylland`, `syddanmark`, `sjaelland`, `hovedstaden`
(the names in `maarse-client/regions-dk.json`, already used by nj01 and
`RegionLookup`). Shown to people as "Denmark", "North Jutland", ... (translated).
Any other name can be typed under "More". The IDs differ per system (FNV for
Må:rse, HMAC key for MeshCore); only the names are shared.

Built-in known list for resolving received tags: the six names above, plus the
person's own channel areas and the node's served regions. A tag that matches none
is shown as "Other area"; no tag is "No area".

## UI (same on Android and the PC web client)

Words: "Area" in the UI; "region scope" only under Details. No new tab.

- **Channel header:** an area chip next to the channel name: "Everywhere" or the
  area name. Tapping it opens the sheet **"Who gets your messages?"**:
  - Everywhere (no area)
  - Your area: the region of your position (`RegionLookup` / `regionOfPlace`),
    only shown when known
  - Denmark
  - More: the other Danish regions and a free text field (validated: up to 24
    chars, `[a-z0-9-]`)
  - One sentence: "Only repeaters in this area pass your messages on. You still
    receive messages from everywhere your radio hears."
- **Message labels:** a received message with an area shows it in muted small text
  next to time/hops ("Nordjylland", "Other area"). No label for "No area".
- **Filter:** above the messages, only when the loaded messages carry at least two
  different areas: chips `All · <area> … · No area · Other area`. Default All.
  Kept per channel on the device (Android DataStore/Store, web localStorage). Never
  hides anything in the Chats list or notifications; it only filters the open chat.
- **Chats list:** a channel row with an area shows it after the name (" · Nordjylland").
- **MeshCore Sending settings:** the global region field stays as
  "Default area for new channels and adverts"; per-channel areas override it for
  channel messages.
- **Android Auto:** unchanged. Messages, reading aloud and replies stay as they are;
  the car shows all messages regardless of filter.
- Setup flows and connection modes are not touched (who-is-the-node rule).

### Exact UI texts (identical on Android and web, so `i18n/da.json` keys match)

| English (key) | Danish |
| --- | --- |
| Everywhere | Overalt |
| Who gets your messages? | Hvem får dine beskeder? |
| Your area: {0} | Dit område: {0} |
| More areas | Flere områder |
| Other area name | Andet områdenavn |
| Only repeaters in this area pass your messages on. You still receive messages from everywhere your radio hears. | Kun repeatere i dette område sender dine beskeder videre. Du modtager stadig beskeder fra alle steder, din radio kan høre. |
| Use up to 24 letters, digits or -. | Brug op til 24 bogstaver, tal eller -. |
| All | Alle |
| No area | Uden område |
| Other area | Andet område |
| Area | Område |
| Default area for new channels and adverts | Standardområde for nye kanaler og adverts |
| Denmark | Danmark |
| North Jutland | Nordjylland |
| Central Jutland | Midtjylland |
| Southern Denmark | Syddanmark |
| Zealand | Sjælland |
| Capital Region | Hovedstaden |

Area names map: `dk` Denmark, `nordjylland` North Jutland, `midtjylland` Central Jutland,
`syddanmark` Southern Denmark, `sjaelland` Zealand, `hovedstaden` Capital Region; any
other name is shown as typed. Each UI agent writes its new Danish strings to
`i18n/pending-<android|web>.json`; the lead merges them into `i18n/da.json`.

### Data the UI uses (built in batches A and B)

- **Må:rse:** `ChannelReceived` and `HistoryItem` carry `region` (u16, 0 = none);
  Android `Ev.Channel.region`, web decoder field `region`. The client turns the ID
  into a name with its own `regionId(name)` (FNV, test vectors in
  `maarse-core/tests/region_vectors.json`) over the known names: the six above, the
  areas of the person's joined channels, and the node's regions (`GetRegions`).
  No match: "Other area". A channel's area is the `@region` part of its name in
  `ChannelJoined`; set it with `JoinChannel` `name@area` (or plain `name` to clear).
  Messages we send store no area: show none on them.
- **MeshCore** (backbone JSON): each history message has `scope` (`""` none, `"?"`
  unknown, else the name); history replies have top-level `scope` (the
  conversation's area); `overview` conversations have `scope` and `overview` has a
  `scopes` map (`{"public": "dk", "channel-hike": "nordjylland"}`); set with
  operation `set-scope:<conversation>:<hex of name, empty = clear>`, conversation
  `public` or `channel-<name>`; its reply has `scopes`.

## Batches

### A: Må:rse core, firmware, host (agent 1)

Files: `maarse-core` (companion.rs, region.rs, router.rs if needed), `firmware/common`,
`maarse-host/src/node.rs`, `node/hist.rs`, plus the 0x84 parsers only (no UI):
`android/.../Proto.kt`, `maarse-client/index.html` (decoder line), `docs/denmark/phone-app/proto.js`,
any Python tool that parses 0x84.

1. `Event::ChannelReceived` gains `region: u16` (0 = none). Wire:
   `channel (16) | from (16) | hops (1) | region (2, BE) | text`. Newest-only rule:
   change in place, update every parser in the same commit.
2. Firmware and host fill it from the received packet's region.
3. Host history stores the region per channel message and returns it with history
   items (GetHistory) so a reload shows the same labels.
4. Changing a channel's area = `JoinChannel` with `name@newregion` (or plain `name`
   to clear) on a joined channel: check both firmware and host replace the name,
   save it, and answer `ChannelJoined`. Add tests.
5. Region-ID test vectors (names above + 2 odd ones) in
   `maarse-core/tests/region_vectors.json`, used by a Rust test; batches C/D use the
   same file to test their Kotlin/JS `regionId`.
6. Build all firmware targets and report flash/RAM against the budgets
   (WisMesh Tag, XIAO ~4 KB left, Heltec stack: `tools/stack_probe.py`).
7. Docs: protocol-spec 5.12 and 9.x (0x84, history), docs/GUIDE.md if wording changes.

### B: MeshCore worker and backbone (agent 2, in parallel with A)

Files: `tools/meshcore-host/app/*`, `tools/meshcore-host/README.md`,
`maarse-host/src/meshcore_access.rs`.

1. New file per person: `scopes.txt`, lines `<conversation> <region>` where
   conversation is `public` or `channel-<name>`. `channels.txt` stays unchanged.
2. Worker: the `sendFloodScoped(const mesh::GroupChannel&, ...)` path uses the
   channel's area (one copy) if set, else the current `radio.txt` behaviour.
   Adverts, direct messages and repeater requests unchanged.
3. Worker receive: when the packet has transport codes, try the keys of the known
   names (built-in six + `radio.txt` + `scopes.txt`) and log
   `in <ts> <hex> <area>`; `-` for none, `?` for unknown. Readers accept lines
   without the field.
4. `meshcore_access.rs`: history/overview JSON gets `scope` per message and per
   channel; new operation `set-scope:<conversation>:<hex region or empty>`,
   validated like `set-radio`, written atomically. Tests.
5. Build the worker (README: Linux build.sh, Windows clang-cl + Ninja); report if
   the toolchain is missing.
6. **MeshCore is read-only:** never send on the air, never on open MeshCore channels,
   never log in to repeaters. Offline/unit tests only.

### C: Android UI (agent 1, after A and B are merged)

Area chip + sheet, labels, filter, Chats list, MeshCore channels the same,
Sending settings wording; `regionId` in Kotlin tested against the vectors; new
Danish strings in `i18n/da.json`. Build, install the dev APK, check on the phone
(dark + light, font 1.3).

### D: PC web client (agent 2, in parallel with C)

The same in `maarse-client/index.html` (+ `i18n.js`), `regionId` in JS tested
against the vectors; join box hint replaced by the area sheet after joining.
Check at 1280 and phone width, dark + light, in Chrome.

### E: Integration (lead)

Merge, `cargo test`, `tools/i18n_check.py`, docs check, flash Heltec (COM6) and
XIAO (COM7), two-radio test: send on `#test@nordjylland`, see the label on the
other side in both clients; MeshCore receive check only by listening. Parity list
Android vs web. Docs: README, docs/GUIDE.md, docs/manual/index.html, docs/user.
nj01 deploy and release only when the user asks.

## Rules every agent follows

CLAUDE.md and AGENTS.md: English only in code, UI and docs (Danish only in
`i18n/da.json`); product name Må:rse; newest firmware only, no compatibility work;
settings in the UI and files, not CLI flags; Android and web level; messaging stays
in the car; docs in sync. Commits without any Claude attribution; nothing pushed.
Stop and save NOTES.md before ~300k tokens. Never stop processes by image name;
ask the lead if a COM port is busy.
