# War driving online: design

2026-11-29. Status: **approved by the user**. Built so far: only what "Today" lists.

## Intent

Anyone with a Må:rse radio can drive around, record where the radio hears the network, and share it. The results of
everybody together form a public coverage map of Denmark, with a top list that makes it worth driving a bit further.

## Goals

- Measurements are uploaded to nj01 (a Må:rse server) and everyone can see and download them.
- War driving can be started in the Android app, on the Android Auto screen and in the web client.
- Every measurement says which radio and antenna made it.
- Before a trip starts, the person is warned that everything from the starting point onwards becomes public.
- A contributor may choose a nickname and then appears on a top list; without one they stay anonymous.

## Non-goals and anti-goals

- No live tracking: nobody can follow where a contributor is now.
- No account, e-mail address or password.
- War driving never starts by itself. Every trip is started by a person, who sees the warning first.
- No data from a person's own radio ends up on the map (see "What is measured").
- Bad data must not slip in quietly: a stale measurement or a wrong position is worse than no measurement.

## Today (2026-11-29, not committed)

- War driving starts only from the car screen (`Mapping.kt`, `CarScreen.kt`). The app's Map tab only shows the points.
  The web client has no war driving.
- A point holds time, position and the best SNR (`History.Spot`). It does not say who was heard, with which radio
  settings, or where nothing was heard. The current trip lives in memory and is lost if the app restarts.
- Only fresh radio measurements count: heard at most 15 s ago, once per packet, phone position at most 10 s old,
  and only with the radio as the node.
- The Denmark simulator's "Real network" view already reads public data from Må:rse servers
  (`docs/denmark/realworld.js`) and compares its radio model with measured links. It is a static page on GitHub Pages,
  so it can show data but not receive it.
- nj01 is reached through a proxy. `maarse-host` does not read forwarded client addresses.

## Approaches

How the measurements get to the server:

| Way | For | Against |
|---|---|---|
| **A. The app sends them to the server over HTTPS** (chosen) | simple, free of airtime, works for phone and web | needs internet, now or later |
| B. Through the mesh to a server node | works without internet | uses airtime on a shared band for data that can wait |
| C. The person uploads the CSV file on a web page | least to build | few people will do it; no top list worth the name |

How a contributor proves that data is theirs:

| Way | For | Against |
|---|---|---|
| **A. A random secret made on the device** (chosen) | small; enough to delete or rename one's own data | losing the device loses the ownership |
| B. Signatures with a key pair | the server never holds the secret | more code on three platforms; does not stop fake data either, since anyone can make keys |

I said "signed uploads" earlier in the discussion. A secret does the same job here, so signing is dropped.

## What is measured

A **point** has:

- a random point ID (so a repeated upload does not count twice) and a random trip ID (to delete a trip)
- time (UTC), latitude, longitude, where the position came from (radio GPS or the device) and its accuracy
- kind: **heard** or **silent**
- for heard: the address of the node, SNR and RSSI
- the radio settings (frequency, bandwidth, spreading factor, coding rate, transmit power)
- the equipment (below) and the app version

Rules:

1. Freshness as today. The two time limits stay in one place per platform and are tested.
2. **Only repeaters and anchors count**, on the local map as well as online. Hearing a friend's radio in the next
   car would publish where that person is, and it is not coverage. A node whose role is not yet known does not
   count.
3. A **silent** point is made only when ping is on: a ping was sent and the radio received nothing at all in the
   following 15 s. Without ping, silence proves nothing and nothing is stored.
4. Ping stays off by default and, when on, is sent only after moving at least 200 m since the last one, because
   many drivers share the same airtime.
5. Points need the radio as the node. The once-a-minute history points outside a trip are never uploaded.

To be settled while planning: today's ping is a trace route to the nearest known repeater, which follows a known
path. A silent point needs a question that every repeater in range would answer. If the protocol has none, silent
points wait until it does.

## Equipment

Asked the first time war driving is opened, changeable later, and attached to every point:

| Field | Source |
|---|---|
| Radio board | read from the radio |
| Radio settings, transmit power | read from the radio |
| Antenna type (built-in, stick, magnetic mount, outdoor, other) | chosen |
| Antenna gain in dBi (may be "don't know") | typed |
| Placement (inside the car, on the roof, outside elsewhere, on foot or bicycle) | chosen |
| Free text, at most 60 characters | typed, optional |

A nickname is optional: 3 to 20 characters, unique regardless of case.

## Screens

**Android app.** The Map tab's War driving layer gets a Start/Stop button, the trip's number of points and how many
wait to be uploaded. A War driving page holds equipment, nickname, ping, the top list, and
**Delete my data** (one trip, or everything).

**Warning before every start**, with Start and Cancel:

> Everything measured from here on, including this starting point, is published for everyone to see, together with
> your radio and antenna. Anyone may use it for anything (CC0). Move away first if you do not want to start here.

**Android Auto.** The record button shows the warning as a question, shortened to what the car's two lines hold:
"From here on all is public and free to use (CC0): where you start and drive, radio and antenna." Today's "Start war driving automatically"
switch is removed, together with its stored choice. Without a finished setup it says "Set up
War driving on the phone first" and tries to open the setup on the phone. Whether Android allows that while the car
is connected must be tried first (a small throwaway test); if not, the phone gets a notification that opens it.

**Web client.** The same page, setup, warning and queue. It works when the radio is connected to the browser over
USB or Bluetooth. Connected to a host, war driving is not available (the same rule as for a phone node). The page
asks to keep the screen on, since browsers pause pages in the background.

All texts in English and Danish. The name is "War driving" in both.

## Upload

- Points are written to a queue on the device as they are made, and survive a restart.
- While a trip runs, a batch is sent every minute when there is internet; the rest after stopping, or later.
- A point leaves the queue only when the server has confirmed it.
- Delete my data removes the queued points and asks the server to remove the uploaded ones.

## Server (maarse-host, server mode)

Settings, in the web interface and `settings.txt`: **Accept war driving uploads** (off by default) and a storage
limit (default 500 MB). When the limit is reached, uploads are refused with a clear reason; nothing is thrown away
quietly.

| Request | Does |
|---|---|
| `POST /api/public/wardriving/contributor` | makes a contributor, with or without nickname; returns the secret once |
| `PATCH /api/public/wardriving/contributor` | changes the nickname (secret) |
| `POST /api/public/wardriving/points` | a batch: at most 500 points and 128 KB, which holds about 300 points, so clients send at most 200 (secret) |
| `DELETE /api/public/wardriving/mine` | all own data, or one trip (secret) |
| `GET /api/public/wardriving/cells` | hexagon cells for an area, with a corner radius of 250 m, 1 km or 5 km |
| `GET /api/public/wardriving/top` | the top list, this month and all time |
| `GET /api/public/wardriving/points.csv` | the open data, a month at a time |

Cross-origin requests must allow these methods and the `Authorization` header; today only public GETs are allowed.

**Checks** on every batch: inside Denmark (54.4–58.0 N, 7.5–15.5 E); SNR −32 to 32 dB; RSSI −150 to −1 dBm; time
not more than 5 minutes ahead and not more than 30 days old; no jump faster than 250 km/h between points of a trip;
the heard node's address is well formed. A refused point comes back with its reason. There is a limit per client address, which behind nj01's proxy needs the forwarded address from that proxy only.

**Storage:** append-only files per day in the data folder; cell totals are rebuilt from them at start. No new
database.

**Published:** the date but never the time of day; positions rounded to four decimals (about 10 m); no contributor
or trip on a point. Nicknames appear only on the top list.

**Admin** (dashboard): contributors and their number of points; rename, delete, block.

**Honest limit:** with open upload, invented data cannot be prevented. It can be bounded (the checks and limits) and
removed (per contributor).

## Map and top list

In the simulator's Real network view: a **War driving** layer reading from the listed servers. Cells are coloured by
the best signal (strong, medium, weak); cells with only silent points are grey. Filters for placement and antenna
type. A cell shows its number of points, the repeaters heard and the equipment used. A panel shows the top list,
ranked by the number of different 250 m cells with at least one heard point, so standing still earns nothing.

Calibrating the simulator's radio model with these points is a later, separate piece of work.

## Stages

Each stage ends with its tests passing and something that can be tried.

1. **Measuring on the phone:** the new point fields, saved trips, repeaters only, equipment setup, start/stop and
   warning in the app and in the car; the try-out of opening the phone from the car.
2. **Server:** storage, requests, checks, limits, settings and admin; tested against a local server.
3. **Upload:** queue, nickname, delete my data; end to end against the local server.
4. **Map and top list** in the simulator.
5. **Web client** war driving. The feature is not reported as done before this stage.
6. **Release:** update nj01 (only on the user's word), a drive with a real radio, then publish the simulator.

Documentation follows each stage: the guide, a protocol/reference page for the requests, the threat model (public
location data, open upload) and a decision record.

## Decided by the user (2026-11-29)

1. No automatic start: war driving is something a person actively chooses.
2. The published data is free for anyone to use (CC0), and the warning says so.
3. nj01 may be used for testing.

## Decided by the user (2026-11-30)

1. **Others see a point one hour after the server received it.** The person who uploaded it sees it at once, so they
   can follow where they have been. The delay is a server setting (default 60 minutes).
2. **Upload freely:** no daily limit per contributor, and storage is not a concern for now. The server keeps its
   storage setting so a full disk cannot stop the whole server.
3. **Thinning, on the device:** a point is kept only if its trip has fewer than 10 points in the same 1 km field
   (hexagon with a corner radius of 577.35 m, same arithmetic as the map cells) and is at least 100 m from each of
   them. The first measurements are kept, not the best.
4. nj01 runs development code and may be updated and tested live. The MeshCore gateway there is to be left alone.
5. The war driving layer is to be switched on in the Denmark simulator.

New requests for this: `GET /api/public/wardriving/mine?since=<ms>` with the key returns the caller's own points,
published or not: `{"points":[<point, plus "got":<ms> and "published":<bool>>],"next":<ms>,"more":<bool>}`, at most
5,000 at a time, those received at or after `since`, oldest first; `next` is the `since` to ask with next time.
`cells`, `top` and `points.csv` contain published points only.

## Left to the builder

File layout on the server, the exact JSON, the hexagon arithmetic (it must be the same on all platforms), and the
look of the pages within the existing design.
