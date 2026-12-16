"""Judges a run: were all messages delivered truthfully?

    python tools/msgtrace/judge.py <run folder> [--trace <marker>]

Rules, per message:
  1. "acknowledged" is never told for a message that did not arrive.
  2. A message that arrived is shown exactly once.
  3. A message that cannot arrive yet is not reported as failed to exist: the
     sender was told something (held, deposited) or it is still pending.
  4. A message expected to arrive arrives within its limit, and the sender is
     told.

--trace prints what every node's traffic journal says about one message.
"""
import glob
import json
import os
import sys


def read_lines(path):
    out = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            try:
                out.append(json.loads(line))
            except ValueError:
                pass
    return out


def judge(events):
    """Returns (rows, problems). A row per message and recipient."""
    msg_of = {}  # (node, req) -> message ID
    for e in events:
        if e["ev"] == "sent":
            msg_of[(e["node"], e["req"])] = e["msg"]
    rows, problems = [], []
    for e in events:
        if e["ev"] not in ("send", "post"):
            continue
        channel = e["ev"] == "post"
        sender, marker = e["node"], e["marker"]
        msg = msg_of.get((sender, e["req"]))
        states = [x for x in events if x["node"] == sender and msg and x.get("msg") == msg and x["ev"] != "sent"]
        acked = next((x for x in states if x["ev"] in ("acked", "carry_acked")), None)
        for to in (e["to"] if channel else [e["to"]]):
            kind = "channel_received" if channel else "received"
            got = [x for x in events if x["ev"] == kind and x["node"] == to and x["text"] == marker]
            after = got[0]["wall"] - e["wall"] if got else None
            row = {"marker": marker, "from": sender, "to": to, "msg": msg, "copies": len(got),
                   "after_ms": after, "states": [x["ev"] for x in states]}
            rows.append(row)

            def bad(rule, text):
                problems.append({"rule": rule, "marker": marker, "from": sender, "to": to, "text": text})

            if msg is None and not channel:
                bad(3, "the sender got no answer to the send command")
            if acked and not got:
                bad(1, "the sender was told it arrived, but it did not")
            if len(got) > 1:
                bad(2, f"shown {len(got)} times")
            expect = "deliver" if channel else e.get("expect", "deliver")
            if expect == "deliver":
                if not got:
                    bad(4, "did not arrive")
                elif after > e["limit"] * 1000:
                    bad(4, f"arrived after {after / 1000:.1f} s, limit {e['limit']} s")
                if got and not channel and not acked:
                    bad(4, "arrived, but the sender was never told")
            elif expect == "undelivered" and "undelivered" not in row["states"]:
                bad(3, "given up without telling the sender")
            elif got:
                bad(4, "arrived although the scenario says it cannot yet: check the setup")
    return rows, problems


def journals(folder):
    """Journal events of all hosts in the run, in time order."""
    out = []
    for d in sorted(glob.glob(os.path.join(folder, "*", ""))):
        node = os.path.basename(os.path.dirname(d))
        for name in ("traffic.1.jsonl", "traffic.jsonl"):
            path = os.path.join(d, name)
            if os.path.exists(path):
                out += [dict(x, node=node) for x in read_lines(path)]
    return sorted(out, key=lambda x: x.get("wall", 0))


def trace(folder, events, marker):
    send = next((e for e in events if e["ev"] in ("send", "post") and e["marker"] == marker), None)
    if send is None:
        sys.exit(f"no message {marker}")
    pids = {e["msg"] for e in events if e["ev"] == "sent" and e["node"] == send["node"] and e["req"] == send["req"]}
    log = journals(folder)
    # Channel messages and mail have their own packet IDs: follow `msg` too.
    pids |= {x["pid"] for x in log if x.get("msg") in pids and x.get("pid")}
    for x in log:
        if x.get("pid") in pids or x.get("msg") in pids:
            what = x.get("outcome") or x.get("why") or x.get("action") or ""
            where = ",".join(x.get("links") or []) or x.get("link") or ""
            skipped = "; ".join(f"{s['link']}: {s['why']}" for s in x.get("skipped") or [])
            print(f"{x['wall'] - send['wall']:>7} ms  {x['node']:<8} {x['kind']:<8} {x.get('ptype', ''):<12} {where}  {what}"
                  + (f"  [left out: {skipped}]" if skipped else ""))


def main():
    folder = sys.argv[1]
    events = read_lines(os.path.join(folder, "events.jsonl"))
    if len(sys.argv) > 3 and sys.argv[2] == "--trace":
        return trace(folder, events, sys.argv[3])
    rows, problems = judge(events)
    for p in problems:
        print(f"RULE {p['rule']}  {p['marker']}  {p['from']} -> {p['to']}: {p['text']}")
    times = sorted(r["after_ms"] for r in rows if r["after_ms"] is not None)
    median = times[len(times) // 2] if times else None
    print(f"{len(rows)} deliveries judged, {len(times)} arrived, median {median} ms, {len(problems)} problems")
    with open(os.path.join(folder, "verdict.json"), "w", encoding="utf-8") as f:
        json.dump({"rows": rows, "problems": problems}, f, indent=1)
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
