"""Fast firmware push over USB serial: a window of chunks in flight (see docs/maybe/usb-ota-speed-notes.md).

Usage: python otapush_fast.py COM6 <name> [window] [apply]
Needs <name>.manifest and <name>.bin in the current folder. Prints KB/s.
"""
import struct, sys, time, serial

CHUNK = 240  # MAX_TEXT in maarse-core
port, name = sys.argv[1], sys.argv[2]
win = int(sys.argv[3]) if len(sys.argv) > 3 else 8
apply = len(sys.argv) > 4 and sys.argv[4] == "apply"
s = serial.Serial()
s.port, s.baudrate, s.timeout = port, 115200, 0.001
s.dtr, s.rts = True, False
s.open()
buf = b""


def send(kind, body=b""):
    s.write(struct.pack("<HB", len(body) + 1, kind) + body)


def frames():
    global buf
    buf += s.read(4096)
    out = []
    while len(buf) >= 2:
        n = struct.unpack_from("<H", buf)[0]
        if n == 0 or n > 302:
            buf = buf[1:]
            continue
        if len(buf) < 2 + n:
            break
        out.append(buf[2:2 + n])
        buf = buf[2 + n:]
    return [f for f in out if f[0] == 0x9a]


def parse(f):
    req, st, nxt, size, ver, cur = struct.unpack_from("<HBIIII", f, 1)
    return st, nxt, f[20:].decode(errors="replace")


def wait_state(want, secs=10):
    end = time.time() + secs
    while time.time() < end:
        for f in frames():
            r = parse(f)
            if want(r):
                return r
    return None


man = open(name + ".manifest", "rb").read()
img = open(name + ".bin", "rb").read()
send(0x18, struct.pack("<HB", 1, 1) + man)
r = wait_state(lambda r: True)
print("begin", r)
start = sent = acked = r[1]
verified = False
t0 = time.time()
lastack = time.time()
while acked < len(img):
    while sent < len(img) and sent - acked < win * CHUNK:
        e = min(sent + CHUNK, len(img))
        send(0x19, struct.pack("<HI", 2, sent) + img[sent:e])
        sent = e
    for f in frames():
        st, nxt, text = parse(f)
        if st == 4:
            sys.exit("error: " + text)
        if st == 2:  # verified
            acked, verified = len(img), True
        elif nxt > acked:
            acked, lastack = nxt, time.time()
            sent = max(sent, acked)
    if time.time() - lastack > 3:
        print("stall; resend from", acked)
        sent, lastack = acked, time.time()
dt = time.time() - t0
print("%d bytes in %.1f s = %.1f KB/s (window %d)" % (len(img) - start, dt, (len(img) - start) / dt / 1024, win))
r = (2, len(img), "") if verified else wait_state(lambda r: r[0] == 2, 15)
print("verified:", r)
if apply:
    send(0x1a, struct.pack("<HB", 3, 1))
    print("end", wait_state(lambda r: True))
