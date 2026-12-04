# Plan: make the traffic visible

> **Type:** plan · **Date:** 2026-12-04 · **Status:** phases 1 and 3 built in the working copy (not released, not
> tried with real radios); phases 2, 4 and 5 not started.

## Why

It was not clear to anyone how traffic flows: whether a message from the phone goes over the WisMesh Tag (radio),
over nj01 (internet) or both, why, and what a status request to a repeater waits for. The Denmark simulator showed
channel messages but not a message to a person moving over repeaters.

## What the code did before this plan (checked 2026-12-04)

- A host sends a packet on **every link at once** (`send_links_only` in `maarse-host/src/node.rs`). Only a routed
  packet whose next hop is known goes to that one link; a resend goes everywhere again. No route: a path request on
  radio and internet at once, and a DHT lookup; the first reply sets the route. A server keeps backbone searches
  off its radio (bordercast).
- Only a server recorded its traffic (`debug.rs`), without reasons. Phone and PC recorded nothing.
- Radios report only totals (busy channel, waited for airtime budget, send queue, airtime), not per packet.
- The simulator's real network view shows only what nj01 sees. Repeaters report nothing, observer reports needed
  a command-line option no client sets, and published paths (decision 0015) are not on nj01 yet. So a message to a
  person that only crosses the radio is invisible there; that does not mean it did not travel.

## Phases

1. **Journal with reasons in the host** (built): every host records all the time; each `tx` says which links and
   why, which links were left out and why; `send`, `ack`, `remote`, `outcome`, route search and DHT events; the
   snapshot says what is waited for. [Decision 0016](../decisions/0016-every-host-records-traffic.md),
   [reference](../reference/traffic-log.md).
2. **Per-packet states from the radio** (not started): the radio tells the host for each packet: queued (position),
   channel busy (try n), waiting for airtime budget (ms), on air (airtime), done, failed or dropped, about 11 bytes
   per state. Needs firmware and a flash; check the XIAO's flash budget (about 4 KB left).
3. **Traffic and debugging page** on the PC web client and in the Android app (built), and the reasons on the
   server dashboard's Live page: Live list with filters, the journey of one message, links and how each contact is
   reached, what is waited for, Save log. [How-to](../guides/see-the-traffic.md).
4. **Denmark simulator** (not started): put decision 0015 on nj01 (needs the go); an own-packets overlay drawn from
   the client's own journal (nothing published); every device with internet **and a radio** reports what its
   radio hears (phone with a Tag, PC with a radio, repeaters on Wi-Fi), on by default as a setting that can be
   turned off. Moving devices report without an exact position. Messages to a person appear publicly only as type,
   hops and path; their full journey only on the person's own device.
5. **Tests** (not started): a setting "radio only / internet only / both" (instead of unplugging), and scripted runs
   whose journals are checked automatically: radio only, internet only, both (first answer wins, the message
   follows the learned route without wasted airtime), internet lost during a conversation, a repeater status
   request timed per step, a channel message heard by a second radio.

## Decided with the user (2026-12-04)

- Recording is always on; showing it is a switch.
- No MQTT export.
- Phase 4 as written above (all devices with internet and a radio report; moving ones without exact position;
  messages to a person not in the public view beyond type, hops and path).

## Compared with others

MeshView (Meshtastic, from an MQTT feed) and MeshCore's analysers (LetsMesh, CoreScope, fed by observer radios over
MQTT) show who heard a packet and where. They do not show why a node chose a way, because they have one network
only. Må:rse has radio and internet at once, so it needs both: phase 1 and 3 for "why", phase 4 for "who heard it".
