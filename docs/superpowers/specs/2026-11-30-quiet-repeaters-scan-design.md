# Quiet repeaters and active scan: design

> Status: approved by the user 2026-11-30, with the war driving scan interval changed to 15 s. Built the same day
> (working copy; not flashed or deployed). Where the text below differs, **Changes made while building** applies.

## Intent

Repeaters and similar nodes spend airtime announcing themselves when nobody is listening. A node that wants to know
who is in reach should ask and get an answer. War driving needs this most: a car has often driven past before a
repeater next says anything.

## Decided by the user (2026-11-30)

- Repeaters and anchors stop sending every few minutes.
- Nodes in reach are found with an active scan that they answer.
- A repeater or similar sends by itself every **6 hours** by default; the interval is a setting.
- War driving uses the scan.
- Approach **B** (below). How late mail gets is watched and measured.

## Goals, non-goals, anti-goals

- Goals: far less airtime from nodes that have nothing new to say; a scan that tells within seconds which nodes can be
  reached; war driving that records both what was reached and where nothing answered.
- Non-goals: the repeater memory under *Later*; changes to path requests, region rules or MeshCore.
- Anti-goals: mail or delivery clearly worse than today; old radios breaking or misreading new packets.

## How it works today

| Who | Hello (22 bytes, direct only) | Announce (about 200 bytes, flooded 3 hops) |
| --- | --- | --- |
| Radio firmware | 10 s after a change, then doubling up to 4 min (repeater, anchor), 10 min (relay), 30 min (client) | 15 min until a repeater is heard, then every 12 h; an edge bridge every 10 min |
| `maarse-host` | the same | every 10 min on every link, radio included |

Routing assumes this: a repeater counts as heard for 5 minutes (`EDGE_WINDOW_MS`), hello information for 35 minutes
(`INFO_WINDOW_MS`). Time, "mail waiting", edge bridges and mobile mode all travel in or depend on these hellos.

## Approaches

| | Sends by itself | Trade-off |
| --- | --- | --- |
| A. Silent | the timed signal and scan answers only | least airtime; word of waiting mail can be hours late |
| **B. Silent with exceptions (chosen)** | A, plus one hello after an important change | nearly the same airtime; mail news stays quick |
| C. Longer ceiling | today's doubling series, up to 6 h | least work; about 11 hellos after every change |

## Design

### What a node sends by itself

- The timed signal is the **announce**, which already carries the role. There is no separate timed hello. A post office
  with mail waiting sends one hello right after its announce.
- Default interval: **6 h** for repeaters, anchors and relays; **12 h** for clients, so no client sends more often
  than today (my call). The existing radio setting "Announce every" becomes **"Send by itself every"** (15-minute
  steps, 0 = the default for the role). Hosts get the same setting in the web interface and `settings.txt`.
- **One** hello, without a repeating series and at most one a minute, when: the role changes, the node starts or stops
  being an edge bridge, its chosen bridge changes, or a post office gets mail for a recipient not yet named.
- An edge bridge no longer announces every 10 minutes: it follows the setting and sends one announce when it becomes a
  bridge (my call; checked in the simulator).
- A host keeps announcing every 10 minutes on internet links. On its radio it sends its own announce at the interval,
  and passes another node's announce from the internet on to the radio at most once per interval unless its contents
  changed.
- A node that has heard no forwarder at all keeps today's 15-minute announce after a start.

### Scan

- A **scan** is a hello that asks for answers. It is never forwarded. It carries the asker's usual hello fields, so it
  also tells neighbours who is here.
- **Who answers:** repeaters, anchors, and relays that forward (my call). Clients do not.
- **When:** after a random 0.5 to 3 s. One answer serves every asker heard in that time (up to 4). A node answers at
  most once every 5 s; a node asks at most once every 10 s. The duty cycle limit applies as for any packet.
- **The answer** holds the usual hello fields and, per asker, the **SNR the responder heard the asker with**. So the
  asker knows it can be reached, not only that it can hear.
- **Wire format:** still packet type 12. The role byte has bit 7 set, followed by the usual flags, bridge and time,
  then a kind byte: 1 = ask; 2 = answer, followed by a count and that many `asker path ID (u16) | SNR (i8)`, then the
  mail-waiting IDs. Older nodes see an unknown role, note only that the sender was heard and ignore the rest.
- An unknown responder's name is fetched with the existing key request.

### When a node scans on its own

- At start, after a random 5 to 35 s. The answers also give it the time.
- Before a path request, when it knows no forwarder in reach, or its next hop has just stopped answering.
- When it knows it has moved at least 500 m (GPS of the radio or phone), at most once a minute (my call).
- Mobile mode takes its best repeater from scan answers and heard traffic instead of the repeaters' own hellos.

### What a node remembers

- A neighbour that is not moving is believed for **13 h** (two intervals and an hour) wherever 5 or 35 minutes are used
  today. A moving neighbour keeps the short times. A next hop that stops answering is dropped at once, as today.
- A repeater set to a longer interval than 6 h may be forgotten between two signals; the next scan finds it again.
- These times are starting values; the simulator decides the final ones.

### App, web client and car

- **Scan nearby**: a button on the neighbours page (Android and web client) and a tool in the car. It lists name,
  type, how well we hear them and how well they hear us. Older nodes appear only when something else is heard from them.
- Companion protocol: one new command to start a scan and the answers as events (next free numbers).

### War driving

- While a trip runs, the radio scans after **200 m**, at most every **15 s** (on by default, replacing the ping
  option). That is about every 210 m at 50 km/h and every 460 m at 110 km/h. At 110 km/h with three repeaters
  answering, one driver keeps the channel busy about 7 % of the time and uses about 17 % of the car radio's 10 %
  duty budget (calculated for 869.525 MHz, 125 kHz, SF9, not measured).
- Each answer is a `heard` point with a new optional field `snr_up` (how well the node heard us). The server stores it
  and adds it to the open data. An older server ignores it.
- No answer within 5 s gives a `silent` point, which the server already accepts. It means "no node that can answer a
  scan answered here"; until repeaters are updated, an old one may well be in reach. The app says so on the page.
- Packets heard from fixed nodes are still recorded as today.

## Cost estimate

Calculated from packet sizes, not measured; announces passed on by others come on top.

| Sent by itself per node and day | Today | B |
| --- | --- | --- |
| Radio repeater | about 2 minutes | a few seconds |
| Anchor | over 4 minutes | a few seconds |

A scan answer is about 0.25 s: a repeater would have to answer nearly 500 scans a day to use what it uses today.

## Proof before radios change

1. The simulator gets a "quiet" mode with the rules above, behind a switch.
2. Today's rules and B are compared in the national, car (E45), town, forest and forest-to-forest scenarios and the
   outage journey: delivered, acknowledged, latency, airtime, and **how long mail takes**.
3. The user sees the numbers before any radio is flashed or a server updated. If B does worse, the scan triggers and
   remembering times are adjusted first, not the timed sending.

## Stages

1. Core rules and scan in `maarse-core`, simulator comparison.
2. Host and firmware, settings, companion command; test on two radios.
3. Android, web client and car: Scan nearby, the setting.
4. War driving: scanning, `snr_up`, silent points, server column.

Documentation follows each stage: protocol specification, guide, war driving requests, settings reference.

## Risks

- Nodes without GPS that move learn about it only when something fails.
- Bridges and automatic forest mode depend on neighbour information that now changes rarely.
- Many nodes starting at once (after a power cut) scan at once; the random delays and answer limits must hold.
- Old and new nodes mixed: old ones stay as noisy as today until updated.

## Changes made while building

- Only repeaters and anchors are remembered for 13 h; relays and clients keep the short times (simulator).
- A next hop that stops forwarding is asked with a scan and forgotten only if nothing is heard from it in 5 s.
- Starting or stopping to move is also an event that sends one hello.
- A node saves up 30 scan answers and earns one every 20 s (found while writing the threat model).
- The radio replies `ScanStarted` to the command, so war driving saves silence only when a scan really went out.
- Names are asked for only after a scan a person requested.
- War driving thins per node (and for silence) instead of per field as a whole, so every repeater heard in a field is
  kept: at most 10 points per node per 1 km field and trip.
- The XIAO and WisMesh firmware leave the old hello code out (`quiet-only`). That left the XIAO about 0.5 KB, so
  the user had its sensor setups switched off (battery and chip temperature stay): about 29 KB free.

## Changes after review (user, 2026-11-30, second round)

- Scans and answers travel by radio only (the first version also sent them over internet links, where far-away radios
  would have answered).
- War driving also with the phone as node and the radio as its modem (web: maarse-host on the same computer): only
  answers to scans count, dBm may be missing.
- One answer is earned every 15 s, not 20: a single driver's scans must not outrun a repeater.
- Moving nodes and the driver's own repeaters are left out.
- Silence is saved only after two unanswered scans in a row.
- War driving scans under a passing name kept for one trip.

## Later: repeater memory (idea from the user, not yet designed)

The phone remembers, per place (the 1 km war driving field), which repeaters answered and how well both ways. Before
asking for a new path, a moving node tries the best remembered repeater, then scans, then floods.

- Remembering what actually answered beats "nearest by GPS": hills and antennas decide, and most nodes share no
  position.
- The first transmission costs the same either way. Airtime is saved only where it replaces a new path request, mainly
  for moving nodes; a stationary node already keeps its routes.
- A wrong guess costs a transmission and a few seconds.
- Routing runs on the radio (or host) while the phone has the GPS, so the phone needs a command naming the preferred
  first hop. The data stays on the phone.
- Decide after stage 4, with a simulator comparison.
