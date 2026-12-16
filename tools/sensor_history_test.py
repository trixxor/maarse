#!/usr/bin/env python3
"""End-to-end test of the encrypted sensor history on a server.

A server that offers it and one host. The host has a sensor with history
switched on and sends it; the server keeps bytes it cannot read; the host loses
its readings and fetches them back.

    cargo build -p maarse-host --bins
    python tools/sensor_history_test.py [folder with the binaries]
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

BIN = sys.argv[1] if len(sys.argv) > 1 else os.path.join("target", "debug")
EXE = ".exe" if os.name == "nt" else ""
HOST = os.path.abspath(os.path.join(BIN, "maarse-host" + EXE))
SERVER = os.path.abspath(os.path.join(BIN, "maarse-server" + EXE))
TMP = tempfile.mkdtemp(prefix="maarse-history-")
NODE = "ab" * 16
procs = {}


def start(name, args):
    d = os.path.join(TMP, name)
    os.makedirs(d, exist_ok=True)
    procs[name] = subprocess.Popen(args[:1] + ["--data", d] + args[1:], stdout=open(os.path.join(d, "log.txt"), "a"), stderr=subprocess.STDOUT)


def stop(name):
    p = procs.pop(name)
    p.terminate()
    p.wait()


def host():
    start("host", [HOST, "--http", "127.0.0.1:8291", "--listen", "off", "--peer", "127.0.0.1:4494", "--no-browser"])


def series():
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:8291/api/sensors/series?node={NODE}&chan=1&from=0", timeout=3) as r:
            return json.load(r)["points"]
    except Exception:
        return []


def wait(what, check, seconds=120):
    end = time.time() + seconds
    while time.time() < end:
        if check():
            print("  OK ", what)
            return
        time.sleep(1)
    raise AssertionError("timeout: " + what)


def server_files():
    d = os.path.join(TMP, "server", "sensor-history")
    return [os.path.join(d, f) for f in os.listdir(d)] if os.path.isdir(d) else []


ok = False
try:
    start("server", [SERVER, "--http", "127.0.0.1:8290", "--listen", "127.0.0.1:4494", "--public-addr", "127.0.0.1:4494", "--sensor-history-mb", "5"])
    now = int(time.time())
    # A day of readings, one every ten minutes.
    points = [[now - 86400 + i * 600, 2000 + i] for i in range(144)]
    d = os.path.join(TMP, "host")
    os.makedirs(d)
    with open(os.path.join(d, "sensors.json"), "w") as f:
        json.dump({NODE: {"name": "Cellar", "cloud": True, "first_seen": points[0][0], "last_seen": points[-1][0],
                          "channels": {"1": {"kind": 1, "points": points}}}}, f)
    host()
    wait("the server has the history", lambda: sum(os.path.getsize(f) for f in server_files()) > 500)
    time.sleep(5)
    kept = b"".join(open(f, "rb").read() for f in server_files())
    assert b"Cellar" not in kept and bytes.fromhex(NODE) not in kept, "the server can read it"
    print("  OK  the server holds nothing readable")
    stop("host")
    with open(os.path.join(d, "sensors.json")) as f:
        sent = json.load(f)[NODE]["sent"]
    assert sent == points[-1][0], f"watermark {sent} != {points[-1][0]}"
    print("  OK  the host remembers what it sent")

    # The readings are gone: only one old line is left, so the host asks.
    with open(os.path.join(d, "sensors.json"), "w") as f:
        json.dump({"cd" * 16: {"name": "Other", "first_seen": now}}, f)
    host()
    wait("the readings are back", lambda: len(series()) == len(points))
    got = series()
    assert [[t, round(v * 100)] for t, v in got] == points, f"not the same readings: {got[:2]} {points[:2]}"
    print("  OK  the same readings, with their times")
    ok = True
except AssertionError as e:
    print("  FAIL", e)
finally:
    for name in list(procs):
        stop(name)
    if ok:
        shutil.rmtree(TMP, ignore_errors=True)
        print("Sensor history test passed")
    else:
        print("Sensor history test FAILED; logs in", TMP)
    sys.exit(0 if ok else 1)
