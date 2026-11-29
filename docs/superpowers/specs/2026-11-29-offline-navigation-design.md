# Offline navigation: investigation and plan

Date: 2026-11-29. Status: proposal, nothing built. Asked for by the owner: navigation to an address that works
without internet, with the sizes it takes.

## Intent

Drive to an address (or to a repeater or a contact's shared position) on Må:rse's own map, with spoken
turn-by-turn directions, on the car screen and the phone, with no internet connection once the data is
downloaded. Nothing about the trip leaves the phone. Downloading the data is the person's choice, as with the
offline map.

Not goals for the first version: traffic, speed cameras, lane guidance, public transport, other countries.

## Today

The app draws maps (online, or a downloaded Denmark file). Map tiles are pictures of roads: they cannot be used
to compute a route. There is no address search, no routing and no guidance in the code.

## Three parts

### 1. Routing engine

| Engine | License | Phone use | Car routing | Notes |
|---|---|---|---|---|
| Valhalla (`io.github.rallista:valhalla-mobile`) | open source | Android library exists (0.6.x) | designed for cars | gives manoeuvres with instruction texts; we build the routing tiles ourselves; Danish texts must be checked |
| BRouter (`brouter-core` 1.7.9, 2026-04-20) | MIT | pure Java, works offline on Android | bicycle is its main subject; car quality must be tried | ready-made data files to download; turn codes, we write the texts; published on GitHub Packages (needs a token) or build from source |
| GraphHopper | Apache 2 | offline on Android "no longer officially supported" | good | not recommended for that reason |

Proposal: try Valhalla first, keep BRouter as the fallback. Decide after a spike on the phone.

### 2. Address search

An address file on the phone with full-text search (SQLite). Sources, to be checked in the spike:

- the official Danish address register (DAR). DAWA closed on 2026-10-01; the data is now fetched from
  Datafordeleren (a third party says this needs OAuth2 and an agreement: not confirmed);
- the addresses in OpenStreetMap, from the same extract as the roads (coverage not checked).

### 3. Guidance (ours to build)

Route line and summary, next manoeuvre, distance and arrival time, spoken directions (Android text-to-speech
with an offline Danish voice), a new route when the car leaves it, destination search in the car (search screen,
keyboard only when parked, voice through the car), destinations from the map, repeaters and contacts.

Google's requirements for a navigation app (needed for publication): navigation notifications, next turn on the
instrument cluster, voice commands, "navigate to" requests from other apps, a test-drive mode, audio focus, and
staying silent while another navigation app guides.

## Sizes

| What | Size | How known |
|---|---|---|
| Drawing map, overview / detailed | 22 MB / 185 MB | measured (published files) |
| OpenStreetMap extract of Denmark (build input, never on the phone) | 476 MB | measured 2026-11-29 |
| Routing data, Valhalla, Denmark | about 300 MB | estimate: tiles are about 0.6 of the extract for Bremen (13/20 MB) and Luxembourg (27/46 MB) |
| Routing data, BRouter ready-made files covering Denmark | 389 MB (+27 MB Christiansø) | measured; the southern files also cover large parts of Germany and the Netherlands |
| Routing data, BRouter cut to Denmark by us | about 100-150 MB | estimate |
| Address file | about 60-150 MB | estimate |
| Engine inside the app | BRouter: a few MB; Valhalla: native library, tens of MB | estimate; measure in the spike |

Total download for the person: about 0.5-0.7 GB with the detailed map, about 0.35-0.5 GB with the overview.

## Stages

Each stage ends with something to look at and a decision.

1. **Spike (small).** Both engines on the phone with Denmark data: route quality on ten known drives, time to
   compute, size, memory. Address source chosen. Throwaway code.
2. **Data (medium).** A GitHub workflow builds routing and address files and publishes them next to the map; the
   app downloads them on request, with sizes shown, resume, checksum and delete (as the offline map).
3. **Find and route (medium).** Address search on phone and car, route drawn on the map, distance and time.
4. **Guidance (large).** Next turn, voice, rerouting, arrival, background operation.
5. **Google's requirements (medium).** The list above; the build becomes a real navigation app and could ask for
   publication as one. The car message list still waits for Google to allow templated messaging.

Arrival-time sharing from the car mock-up becomes possible after stage 3.

## Open questions for the owner

- Phone as well as car, or car first? (Proposal: search and route on both, guidance car first.)
- The project rule keeps the web client level with the app. Should the web client get route planning? (Proposal:
  no; navigation is for the road.)
- Denmark only? (Proposal: yes, with the data built per region so more can be added.)

## Risks

- Car routing quality of either engine on Danish roads is not tried.
- Address data access terms are not confirmed.
- Guidance quality is safety-relevant: wrong or late directions distract the driver.
- Data must be rebuilt a few times a year, or routes go stale.

## Sources

- https://github.com/Rallista/valhalla-mobile
- https://github.com/abrensch/brouter and https://zod.github.io/brouter/revisions.html
- https://github.com/graphhopper/graphhopper
- https://dataforsyningen.dk/data/4924 and https://dataforsyningen.dk/news/5117
- https://developer.android.com/docs/quality-guidelines/car-app-quality
- https://download.geofabrik.de/europe/denmark.html, https://brouter.de/brouter/segments4/
