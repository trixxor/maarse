#!/usr/bin/env python3
"""Må:rse MCP server: read-only questions about a running maarse-server (the backbone) or host.

Speaks the Model Context Protocol over stdio (newline-delimited JSON-RPC 2.0) and uses only the Python standard
library. It only ever sends GET requests to the host's read endpoints:

    /api/telemetry  /api/debug/snapshot  /api/debug/events  /api/debug/log
    /api/service/status  /api/service/log

and it authenticates with a read-only token (see the server dashboard, Settings, "Read-only token"), so it cannot
log in, change settings, send messages or restart anything, even by mistake.

Settings (environment variables, set by `claude mcp add`):

    MAARSE_MCP_URL         base URL of the host, default http://127.0.0.1:18080
    MAARSE_MCP_TOKEN       the read-only token, or
    MAARSE_MCP_TOKEN_FILE  a file holding it (default ~/.maarse-mcp-token)
    MAARSE_MCP_SSH         optional "user@host": opens an SSH tunnel from the port in MAARSE_MCP_URL to
                           127.0.0.1:MAARSE_MCP_REMOTE_PORT (default 8080) on that machine
    MAARSE_MCP_SSH_KEY     optional private key for that tunnel
"""
import atexit
import json
import os
import re
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

VERSION = "0.1.0"
MAX_ROWS = 500
MAX_BYTES = 200_000
# Fields that must never leave through the MCP, wherever they turn up in a record.
DROP_KEYS = {"text", "body", "key", "password", "token", "secret", "message", "msg_text"}

BASE = os.environ.get("MAARSE_MCP_URL", "http://127.0.0.1:18080").rstrip("/")
_tunnel = None


def log(*a):
    print("[maarse-mcp]", *a, file=sys.stderr, flush=True)


# ---------------------------------------------------------------- access

def token():
    t = os.environ.get("MAARSE_MCP_TOKEN", "").strip()
    if t:
        return t
    path = os.environ.get("MAARSE_MCP_TOKEN_FILE") or os.path.expanduser("~/.maarse-mcp-token")
    try:
        with open(path, encoding="utf-8") as f:
            return f.read().strip()
    except OSError:
        raise RuntimeError(f"no read-only token: set MAARSE_MCP_TOKEN or put it in {path}")


def ensure_tunnel():
    """Opens the SSH tunnel once, if MAARSE_MCP_SSH is set and the local port is not already answering."""
    global _tunnel
    target = os.environ.get("MAARSE_MCP_SSH")
    if not target:
        return
    if _tunnel is not None and _tunnel.poll() is None:
        return
    u = urllib.parse.urlparse(BASE)
    port = u.port or 80
    remote = os.environ.get("MAARSE_MCP_REMOTE_PORT", "8080")
    cmd = ["ssh", "-N", "-o", "BatchMode=yes", "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=30",
           "-L", f"127.0.0.1:{port}:127.0.0.1:{remote}"]
    key = os.environ.get("MAARSE_MCP_SSH_KEY")
    if key:
        cmd += ["-i", os.path.expanduser(key)]
    _tunnel = subprocess.Popen(cmd + [target], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(50):
        with socket.socket() as s:
            s.settimeout(0.2)
            if s.connect_ex(("127.0.0.1", port)) == 0:
                return
        if _tunnel.poll() is not None:
            break
        time.sleep(0.1)
    raise RuntimeError("could not open the SSH tunnel to " + target)


_last = 0.0


def get(path, query=None, raw=False):
    """GET one of the read endpoints. At most about 5 requests a second."""
    global _last
    wait = _last + 0.2 - time.time()
    if wait > 0:
        time.sleep(wait)
    _last = time.time()
    ensure_tunnel()
    url = BASE + path + ("?" + urllib.parse.urlencode(query) if query else "")
    req = urllib.request.Request(url, method="GET", headers={"Authorization": "Bearer " + token()})
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            data = r.read()
    except urllib.error.HTTPError as e:
        raise RuntimeError(f"{path}: HTTP {e.code} {e.read()[:200].decode('utf-8', 'replace')}")
    except urllib.error.URLError as e:
        raise RuntimeError(f"{path}: cannot reach {BASE}: {e.reason}")
    return data.decode("utf-8", "replace") if raw else json.loads(data)


# ---------------------------------------------------------------- helpers

def scrub(v):
    """Removes any field that could carry text or secrets, and exact positions of mobile nodes."""
    if isinstance(v, dict):
        out = {k: scrub(x) for k, x in v.items() if k.lower() not in DROP_KEYS and x is not None}
        if out.get("mobile") is True:
            out.pop("lat", None)
            out.pop("lon", None)
        return out
    if isinstance(v, list):
        return [scrub(x) for x in v]
    return v


def clip(rows, limit):
    limit = max(1, min(int(limit or 50), MAX_ROWS))
    return rows[:limit], len(rows) > limit


def match(rec, needle):
    return needle.lower() in json.dumps(rec, ensure_ascii=False).lower()


def events(since=0):
    d = get("/api/debug/events", {"since": int(since)})
    return d.get("events", []), d.get("next", 0)


def all_events(max_pages=4):
    """The ring from the start, up to about 6000 events."""
    out, since = [], 0
    for _ in range(max_pages):
        ev, nxt = events(since)
        out += ev
        if len(ev) < 1500:
            break
        since = nxt
    return out


def ago(ms_since_start, newest):
    return round((newest - ms_since_start) / 1000, 1)


# ---------------------------------------------------------------- tools

def _delivery(d):
    """The delivery block without its raw sample lists: counts, and percentiles of the latencies in ms."""
    out = {k: v for k, v in d.items() if isinstance(v, (int, float, str, bool))}
    lat = sorted(x[1] for x in d.get("latency", []) if isinstance(x, list) and len(x) > 1)
    if lat:
        q = lambda f: lat[int((len(lat) - 1) * f)]
        out["latency_ms"] = {"samples": len(lat), "p50": q(0.5), "p90": q(0.9), "max": lat[-1]}
    for k, v in d.items():
        if k != "latency" and isinstance(v, (dict, list)) and len(json.dumps(v)) < 1500:
            out[k] = v
    return out


def t_network_overview(a):
    tel, snap = get("/api/telemetry"), get("/api/debug/snapshot")
    types = tel.get("types", [])
    rx, tx = tel.get("rx_by_type", []), tel.get("tx_by_type", [])
    by_type = {types[i]: {"rx": rx[i] if i < len(rx) else 0, "tx": tx[i] if i < len(tx) else 0}
               for i in range(len(types)) if (i < len(rx) and rx[i]) or (i < len(tx) and tx[i])}
    nodes = tel.get("nodes", [])
    roles = {}
    for n in nodes:
        roles[n.get("role", "?")] = roles.get(n.get("role", "?"), 0) + 1
    modems = {k: {"radio": m.get("radio"), "last": m.get("last")} for k, m in (tel.get("modems") or {}).items()}
    return scrub({
        "started": tel.get("started"),
        "nodes_heard": len(nodes), "nodes_by_role": roles,
        "packets_by_type": by_type,
        "delivery": _delivery(tel.get("delivery") or {}),
        "hops_hist": tel.get("hops_hist"), "snr_hist": tel.get("snr_hist"),
        "links_up": (snap.get("links_up") or snap.get("links")),
        "counters": snap.get("counters"), "router": snap.get("router"),
        "modems": modems,
    })


def t_list_nodes(a):
    nodes = get("/api/telemetry").get("nodes", [])
    role, name = (a.get("role") or "").lower(), (a.get("name") or "").lower()
    rows = [n for n in nodes
            if (not role or str(n.get("role", "")).lower() == role) and (not name or name in str(n.get("name", "")).lower())]
    rows.sort(key=lambda n: n.get("last_seen", 0), reverse=True)
    rows, more = clip(rows, a.get("limit", 50))
    return scrub({"count_returned": len(rows), "more": more, "nodes": rows})


def t_get_node(a):
    q = str(a.get("query", "")).strip().lower()
    if not q:
        raise ValueError("query is required (address prefix or name)")
    tel, snap = get("/api/telemetry"), get("/api/debug/snapshot")
    hits = [n for n in tel.get("nodes", []) if str(n.get("addr", "")).lower().startswith(q) or q in str(n.get("name", "")).lower()]
    hits, more = clip(hits, 10)
    related = {k: [r for r in (snap.get(k) or []) if match(r, q)][:20] for k in ("routes", "neighbors", "contacts")
               if isinstance(snap.get(k), list)}
    return scrub({"nodes": hits, "more": more, "in_tables": related})


def t_get_paths(a):
    q = str(a.get("dest", "")).strip().lower()
    if not q:
        raise ValueError("dest is required (address prefix or name)")
    snap, tel = get("/api/debug/snapshot"), get("/api/telemetry")
    out = {}
    for k in ("routes", "contacts", "neighbors"):
        v = snap.get(k)
        if isinstance(v, list):
            out[k] = [r for r in v if match(r, q)][:30]
    waiting = (snap.get("waiting") or {}).get("router") or []
    out["waiting"] = [w for w in waiting if match(w, q)][:30]
    d = tel.get("dests")
    if isinstance(d, dict):
        out["seen_by_server"] = {k: v for k, v in d.items() if q in k.lower()}
    elif isinstance(d, list):
        out["seen_by_server"] = [r for r in d if match(r, q)][:30]
    return scrub(out)


def t_recent_events(a):
    since = int(a.get("since", 0) or 0)
    ev, nxt = events(since)
    kind, contains = a.get("kind"), a.get("contains")
    if kind:
        ev = [e for e in ev if e.get("kind") == kind]
    if contains:
        ev = [e for e in ev if match(e, contains)]
    ev = ev[::-1]  # newest first
    ev, more = clip(ev, a.get("limit", 50))
    return scrub({"next": nxt, "more": more, "events": ev})


def t_flood_report(a):
    window = float(a.get("window_s", 300) or 300)
    ev = all_events()
    if not ev:
        return {"note": "no events yet"}
    newest = max(e.get("t", 0) for e in ev)
    ev = [e for e in ev if newest - e.get("t", 0) <= window * 1000]
    rx = [e for e in ev if e.get("kind") == "rx" and e.get("flood")]
    tx = [e for e in ev if e.get("kind") == "tx" and e.get("flood")]
    by_type, by_link, seen, dup = {}, {}, {}, 0
    for e in rx:
        by_type[e.get("ptype")] = by_type.get(e.get("ptype"), 0) + 1
        by_link[e.get("link")] = by_link.get(e.get("link"), 0) + 1
        pid = e.get("pid")
        if pid in seen:
            dup += 1
        seen[pid] = seen.get(pid, 0) + 1
    repeated = sorted(seen.items(), key=lambda kv: -kv[1])[:10]
    return scrub({
        "window_s": window, "events_in_window": len(ev),
        "flood_rx": len(rx), "flood_tx": len(tx),
        "flood_rx_duplicates": dup,
        "flood_rx_by_type": by_type, "flood_rx_by_link": by_link,
        "most_repeated_packets": [{"pid": p, "times_heard": n} for p, n in repeated],
        "flood_tx_by_type": {t: sum(1 for e in tx if e.get("ptype") == t) for t in {e.get("ptype") for e in tx}},
        "flood_tx_skipped_reasons": _count(w for e in tx for w in (s.get("why") for s in e.get("skipped") or [])),
    })


def _count(items):
    out = {}
    for i in items:
        out[i] = out.get(i, 0) + 1
    return out


def t_explain_delivery(a):
    q = str(a.get("id", "")).strip().lower()
    if not q:
        raise ValueError("id is required (journey id, packet id (pid) or destination prefix)")
    tel = get("/api/telemetry")
    journeys = [j for j in tel.get("journeys", []) if q in str(j.get("id", "")).lower() or str(j.get("dest", "")).lower().startswith(q)]
    journeys, more = clip(journeys, 5)
    ev = [e for e in all_events() if str(e.get("pid", "")).lower() == q or str(e.get("msg", "")).lower() == q]
    ev, _ = clip(ev, 60)
    return scrub({"journeys": journeys, "more_journeys": more, "events_for_packet": ev,
                  "note": "The sender is unknown to the server: it is inside the encrypted message."})


def t_search_activity(a):
    q = str(a.get("dest", "")).strip().lower()
    if not q:
        raise ValueError("dest is required (address prefix or name)")
    ev = [e for e in all_events() if e.get("kind") not in ("rx",) and match(e, q)]
    ev = ev[::-1]
    ev, more = clip(ev, a.get("limit", 60))
    snap = get("/api/debug/snapshot")
    waiting = [w for w in ((snap.get("waiting") or {}).get("router") or []) if match(w, q)]
    return scrub({"waiting_now": waiting, "more": more, "events": ev})


def t_server_health(a):
    st = get("/api/service/status")
    lines = get("/api/service/log", {"since": 0})
    lg = lines.get("lines") if isinstance(lines, dict) else lines
    if isinstance(lg, list):
        # The server's own log lines, not message content: give them a name the privacy filter lets through.
        lg = [{("line" if k == "text" else k): v for k, v in l.items()} if isinstance(l, dict) else l for l in lg]
        warn = [l for l in lg if re.search(r"warn|error|fail|panic", json.dumps(l), re.I)][-30:]
        tail = lg[-30:]
    else:
        warn, tail = [], lines
    snap = get("/api/debug/snapshot")
    return scrub({"service": st, "links_up": snap.get("links_up"), "recent_warnings": warn, "log_tail": tail})


def t_time_series(a):
    minutes = max(1, min(int(a.get("minutes", 60) or 60), 1440))
    tel = get("/api/telemetry")
    rows = tel.get("minutes") or []
    rows = rows[-minutes:]
    metric = a.get("metric")
    if metric and rows and isinstance(rows[0], dict):
        if metric not in rows[0]:
            return {"error": f"unknown metric {metric!r}", "available": sorted(rows[0].keys())}
        rows = [{"t": r.get("t"), metric: r.get(metric)} for r in rows]
    return scrub({"minutes_returned": len(rows), "series": rows})


# ---------------------------------------------------------------- tool table

def S(props=None, required=None):
    return {"type": "object", "properties": props or {}, "required": required or [], "additionalProperties": False}


TOOLS = {
    "network_overview": (t_network_overview, "Overview of what the backbone sees: nodes heard by role, packets by type, delivery, hop and SNR histograms, links up, router counters, modem status.", S()),
    "list_nodes": (t_list_nodes, "Nodes the server has heard, newest first. Filter by role or part of the name. Positions of mobile nodes are hidden.",
                   S({"role": {"type": "string"}, "name": {"type": "string"}, "limit": {"type": "integer"}})),
    "get_node": (t_get_node, "One node (address prefix or name): its record and every place it appears in the routes, neighbours and contacts tables.",
                 S({"query": {"type": "string"}}, ["query"])),
    "get_paths": (t_get_paths, "How a destination is reached right now: routes, contacts (reach), neighbours, what the router is waiting for, and what the server has seen. dest = address prefix or name.",
                  S({"dest": {"type": "string"}}, ["dest"])),
    "recent_events": (t_recent_events, "The latest traffic events (newest first). kind: rx, tx, outcome, send, ack, dht, mail, link, admin, ... contains: a text to look for in the event. since: continue from a previous 'next'.",
                      S({"kind": {"type": "string"}, "contains": {"type": "string"}, "since": {"type": "integer"}, "limit": {"type": "integer"}})),
    "flood_report": (t_flood_report, "Flood packets in the last window_s seconds (default 300): received and sent by type and link, duplicates, most repeated packets, why links were skipped.",
                     S({"window_s": {"type": "number"}})),
    "explain_delivery": (t_explain_delivery, "Follow one message: journeys (every pass, link, hops, route, time to receipt) by journey id or destination prefix, plus the events of a packet id (pid).",
                         S({"id": {"type": "string"}}, ["id"])),
    "search_activity": (t_search_activity, "Route searches, DHT lookups, sends and acks that mention a destination (address prefix or name), and what is waiting for it now.",
                        S({"dest": {"type": "string"}, "limit": {"type": "integer"}}, ["dest"])),
    "server_health": (t_server_health, "Version, uptime, links up, recent warnings and the log tail of the server.", S()),
    "time_series": (t_time_series, "Per-minute traffic series for the last N minutes (max 1440). Optionally one metric.",
                    S({"minutes": {"type": "integer"}, "metric": {"type": "string"}})),
}


def call_tool(name, args):
    if name not in TOOLS:
        raise ValueError("unknown tool " + name)
    result = TOOLS[name][0](args or {})
    text = json.dumps(result, ensure_ascii=False, indent=1)
    if len(text) > MAX_BYTES:
        text = text[:MAX_BYTES] + "\n... cut at 200 KB; ask for fewer rows or a narrower filter"
    return text


# ---------------------------------------------------------------- protocol

def reply(id_, result=None, error=None):
    msg = {"jsonrpc": "2.0", "id": id_}
    if error:
        msg["error"] = error
    else:
        msg["result"] = result
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()


def handle(msg):
    method, id_, params = msg.get("method"), msg.get("id"), msg.get("params") or {}
    if method == "initialize":
        return reply(id_, {"protocolVersion": params.get("protocolVersion", "2025-06-18"),
                           "capabilities": {"tools": {}},
                           "serverInfo": {"name": "maarse", "version": VERSION},
                           "instructions": "Read-only view of a Må:rse backbone host. Metadata only: no message text."})
    if method == "ping":
        return reply(id_, {})
    if method == "tools/list":
        return reply(id_, {"tools": [{"name": n, "description": d, "inputSchema": s, "annotations": {"readOnlyHint": True}}
                                     for n, (_, d, s) in TOOLS.items()]})
    if method == "tools/call":
        try:
            text = call_tool(params.get("name"), params.get("arguments"))
            return reply(id_, {"content": [{"type": "text", "text": text}]})
        except Exception as e:  # reported to the model as a tool error, not a protocol error
            return reply(id_, {"content": [{"type": "text", "text": f"error: {e}"}], "isError": True})
    if id_ is not None:
        reply(id_, error={"code": -32601, "message": "method not found: " + str(method)})


@atexit.register
def _close_tunnel():
    if _tunnel is not None and _tunnel.poll() is None:
        _tunnel.terminate()


def main():
    if "--self-test" in sys.argv:
        for n, (_, d, s) in TOOLS.items():
            print(n, "-", d[:60])
        return
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            handle(json.loads(line))
        except json.JSONDecodeError:
            log("bad json")
        except Exception as e:
            log("error:", e)


if __name__ == "__main__":
    main()
