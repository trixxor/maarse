#!/usr/bin/env python3
"""End-to-end test: a second device of the same account reads the sensor history.

A server that keeps history, a PC (A) and a phone (B) on one test account, all
on this computer. A has a sensor with history switched on. B never heard the
sensor and must get the readings from the server.

    cargo build -p maarse-host --bins
    pip install websocket-client
    python tools/sensor_history_linked_test.py [folder with the binaries]
"""
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import urllib.request

import websocket

BIN = sys.argv[1] if len(sys.argv) > 1 else os.path.join("target", "debug")
EXE = ".exe" if os.name == "nt" else ""
HOST = os.path.abspath(os.path.join(BIN, "maarse-host" + EXE))
SERVER = os.path.abspath(os.path.join(BIN, "maarse-server" + EXE))
TMP = tempfile.mkdtemp(prefix="maarse-history-linked-")
NODE = "ab" * 16
PEER = "127.0.0.1:4495"
procs = {}


def start(name, args):
    d = os.path.join(TMP, name)
    os.makedirs(d, exist_ok=True)
    procs[name] = subprocess.Popen(args[:1] + ["--data", d] + args[1:], stdout=open(os.path.join(d, "log.txt"), "a"), stderr=subprocess.STDOUT)


def stop(name):
    p = procs.pop(name)
    p.terminate()
    p.wait()


def device(name, http):
    start(name, [HOST, "--http", f"127.0.0.1:{http}", "--listen", "off", "--peer", PEER, "--no-browser"])


def frame(kind, *parts):
    body = bytes([kind]) + b"".join(parts)
    return struct.pack("<H", len(body)) + body


class Client:
    def __init__(self, port):
        for _ in range(50):
            try:
                self.ws = websocket.create_connection(f"ws://127.0.0.1:{port}/ws", origin=f"http://127.0.0.1:{port}", timeout=5)
                break
            except OSError:
                time.sleep(0.2)
        self.buf, self.events = b"", []
        self.ws.send_binary(frame(0x01))

    def send(self, b):
        self.ws.send_binary(b)

    def pump(self, secs):
        end = time.time() + secs
        self.ws.settimeout(0.1)
        while time.time() < end:
            try:
                self.buf += self.ws.recv()
            except websocket.WebSocketTimeoutException:
                continue
            while len(self.buf) >= 2:
                n = struct.unpack("<H", self.buf[:2])[0]
                if len(self.buf) < 2 + n:
                    break
                self.events.append(self.buf[2:2 + n])
                self.buf = self.buf[2 + n:]

    def wait(self, pred, what, secs=60):
        end = time.time() + secs
        while time.time() < end:
            for f in self.events:
                if pred(f):
                    self.events.remove(f)
                    return f
            self.pump(0.3)
        raise AssertionError("waited in vain for " + what)

    def close(self):
        self.ws.close()


def get(port, path):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=3) as r:
            return json.load(r)
    except Exception:
        return None


def wait(what, check, seconds=180):
    end = time.time() + seconds
    while time.time() < end:
        if check():
            print("  OK ", what)
            return
        time.sleep(1)
    raise AssertionError("timeout: " + what)


def server_bytes():
    d = os.path.join(TMP, "server", "sensor-history")
    if not os.path.isdir(d):
        return 0
    return sum(os.path.getsize(os.path.join(d, f)) for f in os.listdir(d))


ok = False
try:
    start("server", [SERVER, "--http", "127.0.0.1:8294", "--listen", PEER, "--public-addr", PEER, "--sensor-history-mb", "5"])
    time.sleep(0.5)
    device("pc", 8295)
    device("phone", 8296)
    pc, phone = Client(8295), Client(8296)
    info = phone.wait(lambda f: f[0] == 0x81, "the phone's address")
    address = info[1:17]

    # The PC makes a test account, the phone asks to join, the PC accepts.
    pc.send(frame(0x37, struct.pack("<H", 1), bytes([1])))
    pc.wait(lambda f: f[0] == 0xb6 and f[1] == 2, "the account")
    phone.send(frame(0x37, struct.pack("<H", 2), bytes([3])))
    phone.wait(lambda f: f[0] == 0xb6 and f[1] == 1, "the phone waiting")
    pc.pump(3)
    pc.send(frame(0x35, struct.pack("<H", 3), address))
    phone.wait(lambda f: f[0] == 0xb6 and f[1] == 2, "the phone joining")
    print("  OK  two devices on one test account")
    time.sleep(3)
    pc.close()
    phone.close()
    stop("phone")
    stop("pc")

    # The PC has a day of readings, one every ten minutes; the phone has none.
    now = int(time.time())
    points = [[now - 86400 + i * 600, 2000 + i] for i in range(144)]
    with open(os.path.join(TMP, "pc", "sensors.json"), "w") as f:
        json.dump({NODE: {"name": "Cellar", "cloud": True, "first_seen": points[0][0], "last_seen": points[-1][0],
                          "channels": {"1": {"kind": 1, "points": points}}}}, f)
    device("pc", 8295)
    wait("the server has the history", lambda: server_bytes() > 500)
    time.sleep(3)
    stop("pc")
    print("  OK  the PC is switched off")

    device("phone", 8296)
    series = lambda: (get(8296, f"/api/sensors/series?node={NODE}&chan=1&from=0") or {}).get("points", [])
    wait("the phone has the readings", lambda: len(series()) == len(points))
    assert [[t, round(v * 100)] for t, v in series()] == points, "not the same readings"
    names = [s["name"] for s in get(8296, "/api/sensors") or []]
    assert names == ["Cellar"], f"sensor list on the phone: {names}"
    print("  OK  the same readings and the sensor's name")
    ok = True
except AssertionError as e:
    print("  FAIL", e)
finally:
    for name in list(procs):
        stop(name)
    if ok:
        shutil.rmtree(TMP, ignore_errors=True)
        print("Linked sensor history test passed")
    else:
        print("Linked sensor history test FAILED; logs in", TMP)
    sys.exit(0 if ok else 1)
