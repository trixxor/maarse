# 0015: A server publishes the path of a packet

- **Status:** accepted; built (server and Denmark simulator), not yet on nj01
- **Date:** 2026-12-03

## Context

The public feed told who heard a packet, with hops and SNR, but not the way it came. A map could show rings, not
routes, and nobody could follow a packet from the sender through the repeaters.

## Options

1. Keep the feed as it was.
2. Publish the packet's path field with each observation.
3. Add a recorded route to floods as well.

## Decision

Option 2. The path field is already on the air for anyone with a receiver, so the feed shows nothing a radio in range
cannot see. A routed packet carries the route it follows, a route search the repeaters it has passed. Observer reports
(`OBS1`) carry the path (up to 12 ids), the server publishes it as `path` and the Live window in the Denmark
simulator draws it on the map with hop list, observers and replay.

Option 3 is not done: it would make every flood longer and cost airtime on a shared band.

## Consequences

- Floods (channel messages, announces) have no path. The Live window draws them as lines from the sender, when it is
  known, to each observer, with the hop counts. For an open channel the sender comes from the claimed sender prefix,
  which is not authenticated ([decision 0008](0008-channel-sender-signing-later.md)).
- The sender is never in the header, so a routed packet's route does not name its sender or recipient.
- A repeater is a two-byte id, so two nodes can share one; the map picks the one nearest the previous hop.
- An observer report is larger, so fewer rows fit in one packet. Old collectors reject the new rows (newest version only).

## Evidence

`maarse-host/src/observe.rs` (tests `rows_with_paths_round_trip_and_fill_a_report`,
`rejects_rows_with_bad_path_length`); `docs/denmark/overview.js` (Live window).
