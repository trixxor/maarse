# Plan: a read-only MCP for the backbone (nj01)

> **Type:** plan · **Date:** 2026-12-12 · **Status:** built (stages 1-3) and registered in Claude Code; running on nj01. How to use it: [guide](../guides/mcp-server.md). Left: stage 4 (use it on the open questions) and a decision record.

## Goal

Let Claude (Claude Code, Claude Desktop) ask the live backbone questions instead of the user pasting logs: why did a
message take 9 s, who floods most, which paths exist, what does nj01 see right now. Read-only, metadata only,
nothing new on the radio.

## What nj01 already offers (checked 2026-12-12)

`maarse-server` on nj01 listens on 8080 (dashboard and API), 4242, 4343 and 127.0.0.1:5057. Behind the dashboard
login (session cookie, 12 hours, 1 s wait per wrong password, lockout) these read endpoints exist
(`maarse-host/src/web.rs`):

| Endpoint | Content |
| --- | --- |
| `GET /api/telemetry` | totals, histograms, 24 h series per minute, census of nodes, message journeys, carry, post office, modem counters (`telemetry.rs`) |
| `GET /api/debug/snapshot` | tables: links, routes, neighbours, contacts, DHT, mailboxes, trunks, what the router waits for |
| `GET /api/debug/events?since=N` | latest 5000 events: rx, tx (with links and reasons), outcome, route search, DHT, mail, link |
| `GET /api/debug/log` | the journal (`traffic.jsonl`, 2 x 8 MB) |
| `GET /api/service/status`, `/api/service/log` | version, uptime, log tail |
| `GET /api/public/{network,history,traffic,map}` | public, no login |

None of these hold message text or keys (headers, addresses, names, links, reasons only; see
`docs/reference/traffic-log.md`). So the MCP needs no new data collection and no firmware change.

## Design

A small separate program (`maarse-mcp`, Python or Node, stdio transport) that talks HTTP to the host API and turns
the JSON into answers. It is a client of the API, like the web page. It never touches the radio, the node or the
data folder.

### Tools (all read-only)

| Tool | Source | Answers |
| --- | --- | --- |
| `network_overview` | telemetry + snapshot | nodes heard, links, traffic per type, busiest minute, modem airtime and duty cycle |
| `list_nodes` / `get_node(id)` | telemetry census, snapshot | role, name, battery, last heard, coverage |
| `get_paths(dest)` | snapshot routes + events | known route, hops, repeater IDs, age, how it was learned |
| `recent_events(kind, since, limit)` | debug events | filtered rx/tx/outcome/dht/mail |
| `flood_report(window)` | events + telemetry | flood packets per type and origin, duplicates, who repeats |
| `explain_delivery(pid)` | message journeys + events | one message: every pass, link, hops, route, time to receipt |
| `search_activity(dest)` | events | route searches and DHT lookups for a destination, and how they ended |
| `server_health` | service status + log | version, uptime, link count, recent warnings |
| `time_series(metric, minutes)` | telemetry series | per-minute traffic, for trends |

Not included, on purpose: sending, settings, restart, update, firmware, pages editor, account backup, anything
that writes. The program only issues `GET` requests and refuses any other method in code.

### Privacy rules

1. Metadata only. Because the source endpoints hold no text, this is true by construction; the MCP also has a
   field filter that drops any `text`, `body` or `key` field if one is ever added to an event later.
2. Output limits: at most 500 rows and 200 KB per call, so one question cannot flood the context.
3. nj01 is shared public infrastructure, not anyone's personal server: the MCP never stores anything from it, and the
   tool results are not written to the repo.

### Access (the one real decision)

The dashboard login gives full admin power (settings, restart, update). Putting that password in an MCP config is
more than a read-only tool should hold.

| Option | Server change | Risk |
| --- | --- | --- |
| A. Log in with the admin password, over an SSH tunnel to port 8080 | none | password with write power on the Claude machine |
| B. A separate read-only token, accepted only on the GET endpoints above | small (`web.rs`, `admin.rs`, a setting) | a leaked token shows metadata only |

**Recommendation:** start with A for the prototype (no deploy to nj01, nothing touched), then build B before the
MCP is used regularly. B follows the project rules: the token is created and revoked in the dashboard's Settings
tab (not a command-line flag), stored hashed like the session tokens, and every use is counted in the admin log.

Transport: the MCP reaches nj01 only through an SSH tunnel (`ssh -L 18080:127.0.0.1:8080 root@<server>`, key
`~/.ssh/<key>`). No new open port on nj01. Do not publish 8080 more widely for this.

### Load on nj01

All tools read in-memory snapshots and the ring buffer, which the server keeps anyway. No tool starts a path
request, probe or any traffic. `debug/log` (up to 16 MB) is fetched only on an explicit tool call, never polled.
The MCP polls nothing in the background; it only answers when asked. Calls are rate-limited to a few per second
inside the MCP.

## Stages

1. **Prototype against the local host** (own PC service): the tools above on `/api/debug/*` and the local
   telemetry-equivalent, with the host's own access key. Proves tool shapes and answers. No nj01 contact.
2. **Point it at nj01** through the SSH tunnel with option A. Read only; check the answers against what the
   dashboard's Live page shows for the same minute (valid-data rule: the numbers must match the dashboard).
3. **Read-only token (option B)** in maarse-server, with a test that the token is refused on every non-GET path
   and on every endpoint outside the list. Deploy to nj01 only on the user's go, with a named backup first.
4. **Use it for the open questions**: sim fidelity (real nj01 numbers against the simulator), path-search cost,
   flood duplicates, first-message delay.
5. **Docs**: a how-to (`docs/guides/`), a reference page for the tools, and a decision record for the access model.
   Update `docs/reference/settings.md` when the token setting exists.

## Tests

- Unit tests for each tool against saved JSON fixtures (a real telemetry and events capture from nj01, kept out of
  the repo if it contains addresses of private nodes).
- A test that proves the HTTP layer refuses everything except `GET` on the allowed paths.
- A test that the field filter removes a planted `text` field.
- Stage 2 cross-check: five tool answers compared by hand with the dashboard.

## Open questions

- Language: Python is quickest (the repo already has `tools/*.py`), Node would match the sim scripts. Suggest Python.
- Should `get_node` show positions of mobile nodes? The public map already hides exact positions for moving
  devices; the MCP should apply the same rule. Suggest yes, same rule.
- Should the MCP also read the local PC host and the phone, not just nj01? Same API shape, so cheap to add later.
- Where it lives: `tools/maarse-mcp/` in this repo (suggested) or a separate repo.
