# How to ask the backbone questions with the MCP server

> **Type:** how-to · **Status:** built and tried against nj01 on 2026-12-12 (working copy, not released).
> Source: `tools/maarse-mcp/maarse_mcp.py`. Plan and reasons: [mcp-readonly-nj01-plan](../maybe/mcp-readonly-nj01-plan.md).

The MCP server lets Claude Code (or any MCP client) look at a running maarse-server: nodes, routes, floods, the
journey of a message, the traffic events. It is **read-only** and shows **metadata only** (no message text, no keys).

## 1. Make a read-only token

Dashboard, **Settings**, **Read-only token**, **Make a new token**. It is shown once; making a new one replaces the
old one. The token may `GET` only `/api/telemetry`, `/api/debug/snapshot`, `/api/debug/events`, `/api/debug/log`,
`/api/service/status` and `/api/service/log`. Everything else answers 403, a wrong token 401. Only its SHA-256 is
kept in `readonly-token.hash` in the data folder. The first use from an address (and then once an hour) is noted in
the admin events.

Save the token in `~/.maarse-mcp-token` (or set `MAARSE_MCP_TOKEN`).

## 2. Register it in Claude Code

```
claude mcp add maarse -e MAARSE_MCP_URL=http://127.0.0.1:18080 -e MAARSE_MCP_SSH=root@<server> \
  -e MAARSE_MCP_SSH_KEY=~/.ssh/<key> -- python tools/maarse-mcp/maarse_mcp.py
```

With `MAARSE_MCP_SSH` the program opens an SSH tunnel to port 8080 on the server by itself and closes it on exit, so
the token never crosses the network in clear text. Without it, point `MAARSE_MCP_URL` at the server directly.

## Tools

| Tool | Answers |
| --- | --- |
| `network_overview` | nodes by role, packets by type, delivery and latency, links, router counters, modems |
| `list_nodes`, `get_node` | the nodes heard and where one appears in the tables |
| `get_paths` | how a destination is reached, what the router waits for |
| `recent_events` | the latest traffic events, filtered by kind or text |
| `flood_report` | floods in a window: by type and link, duplicates, why links were skipped |
| `explain_delivery` | the journeys of a message or destination, the events of one packet |
| `search_activity` | route searches, DHT lookups, sends and acks for a destination |
| `server_health` | version, uptime, links, warnings, log tail |
| `time_series` | per-minute traffic |

At most 500 rows and 200 KB per answer, at most five requests a second. Positions of mobile nodes are removed.
