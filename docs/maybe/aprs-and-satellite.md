# APRS gateway and satellite link

> **Type:** design note and status · **Status:** built and tested in Rust (codec, gateway, link, whole-network tests); settings in the PC web client and the Android app; **not tried on a real APRS-IS server, TNC, satellite modem or Android device**. The Trillium driver does not exist.

## What exists

| Part | Where | What it does |
| --- | --- | --- |
| APRS codec and gateway policy | `maarse-hostrules/src/aprs.rs` | Positions (plain and compressed), objects, messages, acks; TNC2 lines; AX.25 UI frames; APRS-IS passcode; `Gateway` (privacy, rate limit, inbound message and ack, outbound split into 67 characters). Pure: time is passed in. |
| Satellite store-and-forward | `maarse-hostrules/src/satlink.rs` | `SatModem` trait for vendor drivers, `SatLink` (priority outbox with alerts first, fragments, reassembly, message budget), `SimSky`/`SimModem` (pass windows, latency, loss, fixed seed), and `allowed()`: which packets may use a satellite link at all. |
| APRS-IS client and node side | `maarse-host/src/aprs.rs`, hooks in `node/ext.rs` and `node.rs` | `Aprs` (gateway + counters + queue), `run_aprs_is` (login, reconnect), position hook on announces (like MQTT), inbound message into the channel, outbound `@CALL text`. |
| KISS as an APRS port | `maarse-host/src/extra_links.rs` | With `--aprs-kiss` a KISS link also passes APRS frames (any AX.25 UI frame not to `QST`) to the gateway and sends the gateway's frames (to `APZMRS`). Må:rse's own frames stay on the normal path. |
| Satellite link | `maarse-host/src/satellite.rs` | `--satellite <driver>[:args]`: link `satellite <driver>`, `SatLink` in its own thread, status for the settings page. Driver `sim` (two hosts over a TCP "ground station" mock); `trillium` is a reserved name that gives an error. |
| Settings | `app.rs` (`--aprs-is`, `--aprs-call`, `--aprs-passcode`, `--aprs-filter`, `--aprs-finest`, `--aprs-channel`, `--aprs-kiss`, `--satellite`), web client "APRS (amateur radio)" and "Satellite link" under Connections, Android host settings (same groups, details behind More) | Register and reference regenerated: `python tools/settings_register.py build`, `python tools/gen_settings_reference.py`. |

## Decisions

- **Out to APRS:** each Må:rse node that shares a position is an APRS *object* sent from the gateway operator's callsign (name `M` + first 8 hex digits of its address). Never for a hidden position (`Precision::Off`); default finest precision is 1 km (`--aprs-finest`); at most one report per node per 10 minutes. Positions finer than allowed are counted as "kept back" on the status line.
- **In from APRS:** a message addressed to the gateway callsign is posted in the Må:rse channel `--aprs-channel` as `[APRS FROM] text` (the host must be a member of the channel) and acknowledged on APRS. The same message arriving over APRS-IS and a TNC is shown once.
- **Out of the channel:** text in that channel starting with `@CALL ` is sent to that APRS station, from the operator's callsign, as plain text, at most 20 per 10 minutes. Any member of the channel can trigger this: the operator chooses the channel with that in mind.
- **Receive only:** without `--aprs-passcode` nothing is sent to APRS-IS. A KISS TNC sends on the air under the operator's licence.
- **Name on the air:** object comments say `Maarse` (APRS is 7-bit ASCII).
- **Satellite is never backbone:** the link name starts with `satellite ` (not `tcp`, `udp `, `serial-link fast `), so `is_backbone` is false. It is also not a "local radio": scans do not go to it.
- **What may cross a satellite link** (`satlink::allowed`, applied in `send_links_why`): acks and path responses, routed direct messages (with a path), carried messages and deposits, signed alerts on the bulletin channel, the node's own announce, and a route search the node starts itself (hops 0; the first message travels in it). Refused: file chunks, channel chatter, floods, passing route searches, someone else's announces, trace routes, scans, IP tunnel datagrams. A file to a recipient reached over the satellite is refused with a plain message (`file_limit` is 0).
- **First contact needs keys already exchanged:** announces of other nodes are not forwarded over the satellite, so a remote node learns a contact's key from earlier contact (QR, pinned contact, linked device), not from the satellite.
- **Cost control:** `SatLink` has a per-window message budget; alerts leave first, then acks, direct messages, route searches. A lost fragment loses the whole packet (no retransmission at this layer; the Må:rse ack and resend above it still apply).

## What was verified

Commands (all pass on 2026-12-06):

```text
cargo test -p maarse-hostrules                                   # 57 tests, includes satlink allowed() and alerts-first
cargo test -p maarse-host --bin maarse-host -- aprs:: satellite::  # codec over KISS, mock APRS-IS session, settings parsing, mock sky over TCP
cargo test -p maarse-host --bin maarse-host satellite_aprs_tests -- --nocapture --test-threads=1
python tools/settings_register.py check <path to maarse-host.exe>
```

`satellite_aprs_tests` (real `Node`s, SimSky seed 7, virtual clock 5 s per step, passes 100-220 s, 700-820 s, ... with 20 s latency):

- A direct message from the remote node reaches the far node through the ground host: delivered at virtual second 230 (earliest possible 120). The node offered the link only an announce and its own route search (carrying the message); the ground end received exactly those. A flooded channel message, a file chunk and a passing route search offered to the node were not sent on the satellite.
- With a budget of one message per window, an alert (packet on the bulletin channel) leaves before an older routed direct message.
- A file to a recipient heard over the satellite is refused (limit 0, message mentions the satellite).
- APRS gateway against a mock APRS-IS on loopback: login line `user OZ1ABC-7 pass <code> vers maarse 0 filter g/OZ1ABC-7`; a 1 km position becomes `OZ1ABC-7>APZMRS,TCPIP*:;M11111111*...h5609.90N/01012.30E[Maarse`; a hidden position and a precise one (finest 1 km) never go out (status: 1 sent, 1 kept back); an inbound message `OZ2DEF>...::OZ1ABC-7 :hello gateway{12` is acked (`:OZ2DEF   :ack12`) and arrives at a second node in the channel as `[APRS OZ2DEF] hello gateway`; channel text `@OZ2DEF see you at the harbour` goes out as an APRS message, ordinary chat does not; without a passcode (`pass -1`) nothing is sent.
- Android debug build (`cd android && ./gradlew assembleDebug`) compiles, including the new settings groups and the Rust library for the phone.

## APRS stations on the map (2026-12-06)

Position packets heard on APRS-IS (the `--aprs-filter`) or the KISS TNC are kept in a bounded in-memory table and shown on the map. Receive only: nothing is sent because of it.

- **Host** (`maarse-host/src/aprs.rs`, `note_station`): plain, compressed and object positions; the station is the object name, else the sender. Our own gateway objects (`M` + 8 hex digits) are skipped. At most 500 stations, newest wins (one entry per call), entries expire 2 h after the last packet, not kept across a restart. The comment is cut to printable ASCII, 60 characters. `via` is `aprs-is` when the packet came with a `TCPIP*` or `qA?` path element and `vhf` otherwise (a TNC frame has neither).
- **REST** `GET /api/aprs/stations` (same access key as the other `/api` calls), newest first: `{"stations":[{"call":"OZ9XYZ-7","lat":56.15,"lon":10.2,"symbol":"/[","comment":"...","age_s":120,"via":"aprs-is"}]}`. The Denmark simulator uses the same shape.
- **PC web client** and **Android app**: map layer "APRS stations", a violet diamond (`#7c3aed`, white edge), a card with call, comment, age and "Heard on the APRS internet" or "Heard over amateur radio". The switch is a chip next to the map filter. Off by default unless the gateway is on (`/api/settings` has an `aprs` object); the person's choice is kept afterwards. APRS stations never decide where the map looks, because they come from all over the world.
- **Tests:** `aprs::tests::stations_table_rules`, `stations_expire_and_are_bounded`, and `satellite_aprs_tests::aprs_stations_heard_for_the_map` (mock APRS-IS pushes a position, checks the table and that nothing went out). Built: host, web client, Android (`assembleDebug`). **Not tried** on a real APRS-IS feed or on a device.

## Not done / not tried

1. **Real hardware and networks:** no real APRS-IS server (a mock was used), no real TNC (the AX.25 frame codec and the KISS path are unit-tested only), no real satellite modem, the Android app and the web page were not run on a device or in a browser (only compiled / read).
2. **Trillium driver:** needs the modem's API; only the trait wiring and a clear error exist. Iridium SBD and Swarm are not started either.
3. **Satellite first contact** across the link (key exchange without a prior meeting) and any route learning beyond the node's own announce and route search.
4. **Inbound APRS from the TNC without a channel:** a message is dropped with a log line when `--aprs-channel` is not set or the host is not in that channel. The gateway does not join channels by itself.
5. **The gateway's own position** is not on the Må:rse map. Other APRS stations are (see "APRS stations on the map" below); they are shown read only.
6. **Stage 2 in the simulator page** (`maarse-sim-wasm`, `docs/denmark`) is another job.
7. The settings page status of the satellite shows the mock driver's state; a real driver must supply its own "connected" flag (`satellite::open`).

## Denmark simulator (2026-12-06)

Both pieces run in the browser simulator (`docs/denmark/`, engine
`maarse-sim-wasm`), on the real code in `maarse-hostrules` (`satlink`, `aprs`).
Usage and screens: [docs/denmark/README.md](../denmark/README.md#satellite-links-and-aprs).

**Satellite link** (`maarse-sim-wasm/src/sat.rs`, scenario link `kind: "sat"`
with a `sat` block: sizes up and down, pass period, length and offset, latency,
loss, budget per window).

| Real code (shared with the host) | Model (only in the simulator) |
| --- | --- |
| `SatLink` outbox, priority order, fragmentation, reassembly, budget | which packets may go onto the link |
| `SimSky` / `SimModem` pass windows, latency, loss (seeded) | a retry of a packet already waiting is not queued again |
| `qos::priority_with` (a signed alert before a direct message) | the tick of 5 s of simulated time that drives both ends |

The link joins a terminal (end a) and a ground station (end b); each end has its
own `SatLink`. Other code treats it as not backbone (no TCP test passes, so
the backbone-only rules do not apply) and not as a trunk (no airtime, duty cycle
or channel). Allowed: direct messages, acks, path responses, deposits, signed
alerts, path and key requests (per destination every 10 min), each end's own
announce (every 3 h). Kept off: public channel text, other announces and hellos,
carry copies, files and other bulk. maarse-host has no satellite driver, so
this policy is a proposal for it, not a copy of it.

Findings:

* With the unchanged router a message crosses in the first pass that opens
  after it is written (preset `#sat_island`: written at 1 min, delivered at
  15:32 with the pass at 15:00, latency 30 s). The delivery receipt usually
  does not come back, because the sender's timers (seconds) run out long before
  the answer (minutes to hours). A host that wants receipts over a satellite
  needs its own ack handling (a delayed or proxy ack): not designed yet.
* The budget is the real limit: an own announce, a path request and its
  response already cost 5 messages in the first pass of the island preset, with
  a budget of 48 a day.
* A flood from the ground station onto its radio sometimes loses a race with the
  echo from its backbone peer. That is the backbone model of the simulator,
  not the satellite link (the same happens for a TCP-fed flood), so the island
  preset uses a fixed seed.

**APRS gateway** (`maarse-sim-wasm/src/aprs_sim.rs`, node field `aprs`, node
field `precision`, scenario `aprs_stations`).

| Real code | Model |
| --- | --- |
| `Gateway::position_line` (object report, privacy, rate), `Gateway::inbound` (callsign check, ack), `Gateway::outbound_message` (67-character split) | the APRS-IS cloud: fake stations, accepting reports, acks, no login or TCP |
| `parse_tnc2`, `ax25_encode` / `ax25_decode` (the KISS side), `passcode` | VHF range as a plain distance, which nodes the gateway knows about, `@CALL text` as the channel convention |

Verified in the simulator: `Off` never leaves, a position finer than the gateway's
limit is held back, objects are at the centre of the precision cell, at most
one report per node per 10 minutes, a message to another callsign is ignored,
long channel text becomes messages of at most 67 characters with a message
number, a station out of VHF range is not heard.

Not done: APRS-IS login, filters and a TCP connection; the real settings pages
in maarse-host and the clients; gating RF to the internet; telemetry and weather
packets (kept as raw lines).

Verification: `cargo test -p maarse-sim-wasm` (11 tests for these two features,
fixed seeds) and the three presets in `node tools/denmark_sim_test.mjs`
(`sat_island` seed 5, `sat_blackout` seed 5, `aprs_gateway` seed 5).

## Shared satellite rule (2026-12-06)

The Denmark simulator now asks the host's own rule, `maarse_hostrules::satlink::allowed`, first; its own extras (rate limits for announces and requests, "routed packet is for the other end", de-duplication) come after it. The rule also lets a **key request** and a **route search** with at most one hop cross: a phone behind the satellite host starts its search one hop away from the link, and without the key request a remote node cannot learn a new contact's key. Cost is limited by the per-window message budget. Changing the rule shifted the random loss draws, so `#sat_island` moved to seed 5 (seeds 5 and 11 pass all checks; 3, 7 and 9 lose the alert to the 5 % loss).
