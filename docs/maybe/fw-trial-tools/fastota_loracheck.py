"""LoRa check after a fast update session: a channel message each way between two radios on USB.

Usage: python fastota_loracheck.py COM6 COM7
"""
import struct, sys, time, serial


class Radio:
    def __init__(self, port):
        self.s = serial.Serial()
        self.s.port, self.s.baudrate, self.s.timeout = port, 115200, 0.02
        self.s.dtr, self.s.rts = True, False
        self.s.open()
        self.buf = b""

    def send(self, kind, body=b""):
        self.s.write(struct.pack("<HB", len(body) + 1, kind) + body)

    def wait(self, kind, secs, match=lambda f: True):
        end = time.time() + secs
        while time.time() < end:
            self.buf += self.s.read(4096)
            while len(self.buf) >= 2:
                n = struct.unpack_from("<H", self.buf)[0]
                if n == 0 or n > 302:
                    self.buf = self.buf[1:]
                    continue
                if len(self.buf) < 2 + n:
                    break
                f, self.buf = self.buf[2:2 + n], self.buf[2 + n:]
                if f[0] == kind and match(f):
                    return f
        return None


radios = [Radio(p) for p in sys.argv[1:3]]
channel = None
for r in radios:
    r.send(0x04, b"fasttest")
    f = r.wait(0x88, 3, lambda f: f.endswith(b"fasttest"))
    if f is None:
        sys.exit(f"no answer from {r.s.port}")
    channel = f[1:17]
ok = True
for a, b in ((0, 1), (1, 0)):
    text = f"lora check {time.time():.0f} {a}".encode()
    radios[a].send(0x03, struct.pack("<H", 5) + channel + text)
    got = radios[b].wait(0x84, 15, lambda f: text in f)
    print(sys.argv[1 + a], "->", sys.argv[1 + b], "received" if got else "NOT received")
    ok &= got is not None
sys.exit(0 if ok else 1)
