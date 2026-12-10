# Fast confirm after a firmware update over the mesh

Status: built on top of v0.9.21 and merged into the local `main`. Not pushed, not
released. Measured on the desk on 10 Dec 2026, one run per case.

## Where the time went on 0.9.21

Run H4 in [gfsk-e2e-notes.md](gfsk-e2e-notes.md) took about 155 s from the last
data to the confirmed firmware. From the code:

- The restarted node has no encryption session. It cannot read the host's first
  question, the second makes it ask for a new session, and the third is
  answered. Questions went out every 18 s.
- The node has no route to the administrator, so each reply needed a path search.
- The host read one reply per round after sleeping, so late replies waited, and a
  lost confirmation was only sent again after another status round.
- The node silently ignores command counters up to what it reserved before the
  restart (60 s ahead). This hits updates that finish quickly.

## What changed

- The node stores who started the update, and the route to them, in the settings
  page. After the restart it reports to that administrator only: `OtaState` with
  counter 0, after 4, 15, 30 and 60 s, until it hears from them. A rollback is
  reported the same way. Nothing is flooded because of the report itself; if the
  stored route is dead, the router's ordinary path search follows.
- The route is stored when the radio switches to the fast link, because traffic
  that goes unacknowledged during the transfer makes the router forget it.
- The host keeps the route it had when the node said it was ready, starts a new
  session and moves its command counter forward before it waits.
- The host confirms as soon as it sees the new version on trial and sends the
  confirmation again (after 7, 14, then every 21 s) until the node says the
  firmware is kept. It still asks, from 25 s and every 15 s, if the report is
  lost.
- The trial is unchanged: 15 minutes, then rollback if no confirmation arrives.
- Web client and Android: no change. The job states and texts are the same.

## Measured

Both radios on one desk, 100 kbps, a dev host as administrator, test builds
signed with a throwaway key. Times are from the last data.

| Target | Sender | Report | Kept | Confirmations | Start to kept |
|---|---|---|---|---|---|
| Heltec V4, before the route fix | XIAO nRF52840 | 11.4 s | 36.5 s | 3 | 185 s |
| Heltec V4 | XIAO nRF52840 | 10.3 s | 13.4 s | 1 | 160 s |
| XIAO nRF52840 | Heltec V4 | 38.6 s | 41.0 s | 1 | 104 s |

The nRF52840 takes longer to come up with the new image than the Heltec.

## A start that got no answer

One attempt on the desk failed before any data was sent ("The radio to be updated
does not answer", 120 s). The Heltec had been restarted by cable, and the host
sent the start command in its saved session. The node could not read it, and the
router's retries carried the same bytes.

The host now sends the start command again after 25 s without an answer, by then
in the new session. A node that did receive the first one answers a repeat with
"An update is already running"; the host then waits for the first answer. Only
the host changed, so it also helps with a node on 0.9.21. Tested on the PC only.

## Resources compared with 0.9.21

Measured before the route fix, which adds little code.

| Board | Change |
|---|---|
| Heltec V4 | stack room -64 B (60,560 B left in `.stack`), code +2.6 KB |
| XIAO ESP32-S3 | stack room -64 B |
| XIAO nRF52840 | code +1.5 KB, RAM +40 B |
| WisMesh Tag | code +1.5 KB, RAM +40 B |

## Not tested

- A lost report or a lost confirmation on the air (PC tests only).
- The repeated start command on hardware.
- A rollback on hardware with the new report.
- XIAO ESP32-S3 as target. (The WisMesh Tag has since been done, see
  [android-update-notes.md](android-update-notes.md).)
- A target at a distance or more than one hop away.
- (Since done: an update started from the Android app, see
  [android-update-notes.md](android-update-notes.md).)
