# Traffic log (debug events)

> **Type:** reference · **Status:** working copy (not released). Source: `maarse-host/src/debug.rs`,
> `maarse-host/src/node/traffic.rs`, `maarse-host/src/node/debugview.rs`. How to use it:
> [How to see the traffic](../guides/see-the-traffic.md).

## Where it is

| What | Where | Who can read it |
| --- | --- | --- |
| Ring of the latest 5000 events | memory of every host | client API (see below); server dashboard after login |
| Journal | `traffic.jsonl` and `traffic.1.jsonl` in the data folder, at most 8 MB each | whoever can read the data folder |
| Snapshot of the tables | memory, rebuilt every 2 s | as the ring |

Every host records from the start (before, only a server did). Nothing is sent anywhere.

## HTTP API

On the ordinary host (PC program, phone) the same rule as the rest of the client API: a browser on the same
computer, talking to the host's own address, is let in; everything else needs the access key
(`Authorization: Bearer <key>`); with `--require-key` (the phone) the key is always needed. On a server
(`--backbone`) the same paths need the dashboard login.

| Request | Answer |
| --- | --- |
| `GET /api/debug/events?since=N` | `{"next": M, "events": [...]}`: at most 1500 events after number N, oldest first. `next` is the number of the last event handed out, or of the newest event when there is nothing new; it is lower than N when the host has restarted. |
| `GET /api/debug/snapshot` | the tables (see below) |
| `GET /api/debug/log` | the whole journal, older file first (`application/x-ndjson`) |

## Fields every event has

`kind`, `seq` (number), `t` (ms since the host started), `wall` (Unix time in ms).

## Event kinds

| `kind` | Fields |
| --- | --- |
| `rx` | `link`, `snr`, `ptype`, `hops`, `dest`, `path` (repeater IDs), `region`, `size`, `pid`, `flood` |
| `outcome` | `pid`, `ptype`, `outcome` (what the router did with the packet just received) |
| `tx` | `ptype`, `hops`, `dest`, `path`, `size`, `pid`, `flood`, `links` (sent on), `link_kinds` (`radio`, `backbone`, `trunk`), `skipped` (`[{link, why}]`), `own` (true: ours, false: passed on), `from_link`, `why` |
| `send` | `msg`, `pid`, `what` (message, file chunk, remote command, ...), `dest`, `name`, `size`, `reach`, `why`. A channel message: `what` = channel message, `channel`, `dest`, `pid`, `req` (the client's request number) |
| `ack` | `msg`, `pid`, `what`, `dest`, `after_ms`, `link`, `link_kind`, `snr` |
| `remote` | `op` (GetStats, GetNeighbors, ...), `state` (`sent` or `reply`), `dest` or `from`, `msg`, `after_ms`, `link` |
| `router` | `action`: `planned` (`pid`, `delay_ms`, `why`), `route search` (`dest`, `pid`, `why`, `reach`), `route learned` (`dest`, `hops`, `link`, `reach`), `deliver` (`ptype`, `dest`, `hops`, `size`, `link`), `not sent` (`pid`, `why`), `flood cancelled ...` (`pid`), others |
| `dht` | `op` (`lookup started`, `lookup found`, `lookup found nothing`, `lookup not repeated`, `lookup answered from our own store`, `lookup not possible`, `publish done`, `request served`), `target`, `found`, `gateway`, `after_ms`, `why` |
| `log` | `text` (the host's log line) |
| `modem`, `mail`, `admin`, `meshcore` | as before: radio counters arrived, post office, dashboard, MeshCore gateway |

IDs are 16 hex digits. A direct message's `msg` is the packet ID of its data packet, so `send`, `tx` and `ack`
of one message share it. `reach` is `{route, heard, dht, path_kind, summary}`; `summary` says in words how the
recipient is reached.

## Snapshot

The tables of before (`me`, `counters`, `router`, `links`, `routes`, `neighbors`, `contacts`, `dht`, `mailbox`,
`trunks`, `clients`) and:

- `contacts[].reach`: how each contact is reached (as above).
- `waiting.router`: `[{what, msg, ptype, kind, dest, name, for_s, tries}]` for messages waiting for an
  acknowledgement or a route, and `[{what, dest, name, tries, retry_in_s, msg}]` for route searches.
- `waiting.dht`: lookups on their way. `waiting.remote`: commands to remote radios waiting for a reply.
- `waiting.radios`: per LoRa modem link the latest counters (`tx_queue`, `duty_used_permille`, `duty_deferred`,
  `cad_busy`, `airtime_ms`, `tx_ok`, `tx_err`, `dropped`, `last_snr`, `last_rssi`, `age_s`), asked every 10 s.
- `links_up`: `[{name, kind}]`.

## Privacy

The events hold no message text and no keys. They do hold addresses, display names, channel names, link names
(with IP addresses of backbone peers), packet sizes and times. See the
[threat model](../security/threat-model.md#metadata-what-is-visible) and
[decision 0016](../decisions/0016-every-host-records-traffic.md).
