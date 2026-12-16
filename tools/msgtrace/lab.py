"""Test rig for message delivery: starts hosts, talks to them as a client and
records what every node was told. One JSON line per event in events.jsonl.

The hosts' own traffic journals (traffic.jsonl) end up in the same run folder,
so judge.py can follow a message through every node.
"""
import json
import os
import struct
import subprocess
import threading
import time

import websocket

SENT, TEXT, CHANNEL_TEXT, ACKED, HEARD, JOINED = 0x82, 0x83, 0x84, 0x85, 0x87, 0x88
ERROR, DEPOSITED, HELD, UNDELIVERED, CARRY_ACKED = 0x8F, 0x90, 0x97, 0x98, 0xA7
LOG = 0x8E
STATE = {ACKED: "acked", DEPOSITED: "deposited", HELD: "held", UNDELIVERED: "undelivered", CARRY_ACKED: "carry_acked"}


class Run:
    """One run folder: the event file shared by all nodes."""

    def __init__(self, folder):
        os.makedirs(folder, exist_ok=True)
        self.folder = folder
        self.lock = threading.Lock()
        self.out = open(os.path.join(folder, "events.jsonl"), "a", encoding="utf-8")

    def log(self, **event):
        event["wall"] = int(time.time() * 1000)
        with self.lock:
            self.out.write(json.dumps(event) + "\n")
            self.out.flush()


class Node:
    """A client connection to one node. Reads in a thread so that the time of
    every event is the time it arrived."""

    def __init__(self, run, name):
        self.run = run
        self.name = name
        self.frames = []
        self.cond = threading.Condition()
        self.addr = None
        self.req = 0
        self.closed = True
        self.buf = b""

    # Transport: subclasses give _read() and _write().
    def _start_reader(self):
        self.closed = False
        self.buf = b""
        with self.cond:
            self.frames = []
        threading.Thread(target=self._reader, daemon=True).start()

    def _reader(self):
        while not self.closed:
            try:
                data = self._read()
            except Exception:
                break
            if data:
                self._feed(data)
        self.closed = True

    def _feed(self, data):
        self.buf += data
        while len(self.buf) >= 2:
            n = struct.unpack("<H", self.buf[:2])[0]
            if len(self.buf) < 2 + n:
                return
            frame, self.buf = self.buf[2:2 + n], self.buf[2 + n:]
            if frame:
                self._record(frame)
                with self.cond:
                    self.frames.append(frame)
                    self.cond.notify_all()

    def _record(self, f):
        code = f[0]
        if code in STATE:
            self.run.log(node=self.name, ev=STATE[code], msg=f[1:9].hex())
        elif code == SENT:
            self.run.log(node=self.name, ev="sent", req=struct.unpack("<H", f[1:3])[0], msg=f[3:11].hex())
        elif code == TEXT:
            self.run.log(node=self.name, ev="received", sender=f[1:17].hex(), hops=f[17], text=f[18:].decode("utf-8", "replace"))
        elif code == CHANNEL_TEXT:
            self.run.log(node=self.name, ev="channel_received", sender=f[17:33].hex(), hops=f[33], text=f[36:].decode("utf-8", "replace"))
        elif code == LOG:
            self.run.log(node=self.name, ev="log", text=f[1:].decode("utf-8", "replace"))
        elif code == ERROR:
            self.run.log(node=self.name, ev="error", text=f[1:].decode("utf-8", "replace"))

    def command(self, code, body=b""):
        data = bytes([code]) + body
        self._write(struct.pack("<H", len(data)) + data)

    def wait(self, pred, secs, start=0):
        end = time.time() + secs
        with self.cond:
            i = start
            while True:
                while i < len(self.frames):
                    if pred(self.frames[i]):
                        return self.frames[i]
                    i += 1
                left = end - time.time()
                if left <= 0:
                    return None
                self.cond.wait(left)

    def info(self):
        self.command(0x01)
        f = self.wait(lambda f: f[0] == 0x81, 10)
        if f is None:
            raise RuntimeError(f"{self.name}: no answer to GetInfo")
        self.addr = f[1:17]
        self.run.log(node=self.name, ev="address", addr=self.addr.hex())
        return self.addr

    def heard(self, other, secs=30):
        return self.wait(lambda f: f[0] == HEARD and f[1:17] == other.addr, secs) is not None

    def announce(self):
        self.command(0x05)

    def send(self, to, marker, expect="deliver", limit=30.0):
        """Send `marker` as a direct message. `expect` is what a correct network
        does: "deliver" within `limit` seconds, or "wait" (cannot arrive yet)."""
        self.req += 1
        mark = len(self.frames)
        self.run.log(node=self.name, ev="send", to=to.name, req=self.req, marker=marker, expect=expect, limit=limit)
        self.command(0x02, struct.pack("<H", self.req) + to.addr + marker.encode())
        req = struct.pack("<H", self.req)
        f = self.wait(lambda f: f[0] == SENT and f[1:3] == req, 15, mark)
        return f[3:11] if f else None

    def join(self, channel):
        mark = len(self.frames)
        self.command(0x04, channel.encode())
        f = self.wait(lambda f: f[0] == JOINED, 10, mark)
        return f[1:17] if f else None

    def post(self, channel_addr, marker, receivers, limit=30.0):
        self.req += 1
        self.run.log(node=self.name, ev="post", to=[r.name for r in receivers], req=self.req, marker=marker, limit=limit)
        self.command(0x03, struct.pack("<H", self.req) + channel_addr + marker.encode())


class Host(Node):
    """A maarse-host process started by the rig, with its own data folder."""

    def __init__(self, run, name, exe, http, args, env=None):
        super().__init__(run, name)
        self.exe, self.http, self.args = os.path.abspath(exe), http, args
        self.data = os.path.join(run.folder, name)
        self.env = env or {}
        self.proc = None

    def start(self):
        os.makedirs(self.data, exist_ok=True)
        cmd = [self.exe, "--no-browser", "--no-observe", "--no-lan-announce", "--data", self.data,
               "--http", f"127.0.0.1:{self.http}"] + self.args
        log = open(os.path.join(self.data, "host.log"), "a", encoding="utf-8")
        self.proc = subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT, env=dict(os.environ, **self.env))
        self.run.log(node=self.name, ev="start")
        origin = f"http://127.0.0.1:{self.http}"
        for _ in range(60):
            if self.proc.poll() is not None:
                raise RuntimeError(f"{self.name} stopped at start, see {self.data}/host.log")
            try:
                self.ws = websocket.create_connection(f"ws://127.0.0.1:{self.http}/ws", origin=origin, timeout=1)
                break
            except OSError:
                time.sleep(0.2)
        else:
            raise RuntimeError(f"{self.name}: no web socket")
        self._start_reader()
        self.info()
        return self

    def stop(self):
        if self.proc is None:
            return
        self.run.log(node=self.name, ev="stop")
        self.closed = True
        self.proc.terminate()
        self.proc.wait()
        self.proc = None

    def _read(self):
        try:
            data = self.ws.recv()
        except websocket.WebSocketTimeoutException:
            return b""
        return data if isinstance(data, bytes) else b""

    def _write(self, data):
        self.ws.send_binary(data)


class Radio(Node):
    """A radio that is a node of its own, driven over USB or a socket
    (`socket://host:port` for a radio bridged from another computer)."""

    def __init__(self, run, name, url):
        super().__init__(run, name)
        self.url = url
        self.original = None
        self.lock = threading.Lock()

    def start(self):
        import serial
        self.s = serial.serial_for_url(self.url, do_not_open=True)
        self.s.baudrate, self.s.timeout = 115200, 0.05
        self.s.dtr, self.s.rts = True, False  # both together reset an ESP32-S3
        self.s.open()
        self._start_reader()
        self.run.log(node=self.name, ev="start")
        self.info()
        self.command(0x0B)
        f = self.wait(lambda f: f[0] == 0x92, 10)
        if f is None:
            raise RuntimeError(f"{self.name}: no radio settings")
        self.original = f[1:]
        # A handheld that hears nothing from its client counts it as gone.
        threading.Thread(target=self._keepalive, daemon=True).start()
        return self

    def _keepalive(self):
        while not self.closed:
            time.sleep(15)
            try:
                self.command(0x01)
            except Exception:
                return

    def tune(self, khz):
        """Change the frequency (None: back to what it was)."""
        body = self.original if khz is None else struct.pack("<I", khz * 1000) + self.original[4:]
        self.run.log(node=self.name, ev="tune", khz=khz)
        self.command(0x0A, body)
        time.sleep(3)

    def stop(self):
        if self.closed:
            return
        self.run.log(node=self.name, ev="stop")
        self.closed = True
        time.sleep(0.2)
        self.s.close()

    def _read(self):
        return self.s.read(512)

    def _write(self, data):
        with self.lock:
            self.s.write(data)
