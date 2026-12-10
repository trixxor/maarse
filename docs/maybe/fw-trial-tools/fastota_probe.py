"""Talks to one radio over USB: firmware state, and the start of a fast update without a sender.

Usage:
  python fastota_probe.py COM6 status
  python fastota_probe.py COM6 start <name> [seconds]   # FastOtaStart with <name>.manifest, then print events
  python fastota_probe.py COM6 stats                    # radio counters (rx/tx/airtime/duty)
A full transfer is run by the host: fastota_run.py.
"""
import struct, sys, time, serial

STATES = ["IDLE", "RECEIVING", "VERIFIED", "INSTALLING", "ERROR", "UNSUPPORTED", "TRIAL", "ROLLED_BACK",
          "FAST_ERASING", "FAST_READY", "FAST_SENDING", "FAST_DONE"]
port, cmd = sys.argv[1], sys.argv[2]
s = serial.Serial()
s.port, s.baudrate, s.timeout = port, 115200, 0.02
s.dtr, s.rts = True, False
s.open()
buf = b""
t0 = time.time()


def send(kind, body=b""):
    s.write(struct.pack("<HB", len(body) + 1, kind) + body)


def frames():
    global buf
    buf += s.read(4096)
    while len(buf) >= 2:
        n = struct.unpack_from("<H", buf)[0]
        if n == 0 or n > 302:
            buf = buf[1:]
            continue
        if len(buf) < 2 + n:
            return
        f, buf = buf[2:2 + n], buf[2 + n:]
        yield f


def show(f):
    at = f"{time.time() - t0:6.1f}s"
    if f[0] == 0x9a:
        req, state, nxt, size, ver, cur = struct.unpack_from("<HBIIII", f, 1)
        print(at, "OtaState", STATES[state], f"next={nxt} size={size} current={cur >> 16}.{cur >> 8 & 255}.{cur & 255}",
              f[20:].decode(errors="replace"))
    elif f[0] == 0x8e:
        print(at, "Log", f[1:].decode(errors="replace"))
    elif f[0] == 0x8f:
        print(at, "Error", f[4:].decode(errors="replace"))


def listen(secs, kinds=None):
    end = time.time() + secs
    out = []
    while time.time() < end:
        for f in frames():
            if kinds and f[0] in kinds:
                out.append(f)
            show(f)
    return out


if cmd == "status":
    send(0x1b)
    listen(1.5)
elif cmd == "start":
    man = open(sys.argv[3] + ".manifest", "rb").read()
    send(0x4b, struct.pack("<HHBbB", 7, 7, 0, 2, 0) + man)
    listen(float(sys.argv[4]) if len(sys.argv) > 4 else 40)
    send(0x1b)
    listen(1.5)
elif cmd == "stats":
    send(0x09)
    for f in listen(2, kinds={0x91}):
        items = {f[i]: struct.unpack_from("<i", f, i + 1)[0] for i in range(1, len(f) - 4, 5)}
        print({k: v for k, v in items.items()})
