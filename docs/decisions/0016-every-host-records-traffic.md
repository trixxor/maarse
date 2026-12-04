# 0016: Every host records its traffic, the clients choose to show it

- **Status:** accepted; built in the working copy (host, PC web client, Android app), not released
- **Date:** 2026-12-04

## Context

Nobody could see which way Må:rse sends a packet or why: whether a message to a person went over the WisMesh Tag,
over nj01 or both, why a route search went where it went, or what a status request to a repeater was waiting for.
Only the server recorded its traffic (the dashboard's Live page), without reasons.

## Options

1. Keep the server's recording only.
2. Record on every host only while a person has switched a debug mode on.
3. Record on every host all the time, with the reason for each decision, and let the clients choose whether to show
   it.

## Decision

Option 3. The person asked for exactly this: "if you want to see it, you switch it on; otherwise it is still
noted, just not visible". A problem that happened before the switch was turned on can then still be looked at,
and a saved log can be handed on.

Each `tx` event says which links a packet went out on, which were left out and why, and the reason for the choice
(routed to the next hop's link, a resend on every link, a flood, bordercast, kept off the radio, ...). Our own
messages get `send` and `ack` events with how the recipient was reached and how long the acknowledgement took. The
snapshot says what the router, the DHT, remote commands and the radios are waiting for.

The radio's own per-packet states (in the send queue, waiting for a busy channel or the airtime budget, on the air)
need a firmware change and are not part of this decision (phase 2 of
[the plan](../maybe/traffic-transparency-plan.md)).

## Consequences

- Every host keeps a journal on disk, `traffic.jsonl` (two files of at most 8 MB). It holds no message text and no
  keys, but addresses, names, channel names, link names (with peer IP addresses) and times: a metadata record of
  who this host talked to. It lives in the data folder, next to the keys, so whoever can read the keys can read it.
- The client API serves it under the same access rule as everything else (local browser or access key).
- Writing the journal costs some CPU and storage on every host (at most 16 MB); how much on a phone in normal use is
  not measured yet.
- The server's dashboard gets the same reasons on its Live page.

## Evidence

`maarse-host/src/node.rs` tests `traffic_tests::tx_events_say_which_links_and_why`,
`traffic_tests::reach_says_how_a_contact_is_reached`; `maarse-host/src/debug.rs`.
