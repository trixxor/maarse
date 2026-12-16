# Offline delivery between two or three real maarse-host processes: the sender
# goes offline after sending, the recipient comes back later.
#   pip install websocket-client
#   python tools/offline_delivery_test.py <path to maarse-host> [scenario ...]
# Starts the hosts itself on 127.0.0.1 (ports 85xx/45xx) in a temporary folder.
# Scenarios: hub, alone, late, unlinked (default: all).
import os, shutil, struct, subprocess, sys, tempfile, time
import websocket

HOST = sys.argv[1] if len(sys.argv) > 1 else "target/release/maarse-host"
PICK = sys.argv[2:] or ["hub", "alone", "late", "unlinked"]
SENT, TEXT, ACKED, HEARD, DEPOSITED, HELD = 0x82, 0x83, 0x85, 0x87, 0x90, 0x97
procs = {}
TMP = ""


def start(name, http, extra):
    d = os.path.join(TMP, name)
    os.makedirs(d, exist_ok=True)
    env = dict(os.environ, MAARSE_DEPOSIT_AFTER_S="3")
    args = [os.path.abspath(HOST), "--no-browser", "--no-observe", "--data", d, "--http", f"127.0.0.1:{http}"]
    procs[name] = subprocess.Popen(args + extra, stdout=open(os.path.join(d, "log.txt"), "a"), stderr=subprocess.STDOUT, env=env)
    time.sleep(0.8)
    assert procs[name].poll() is None, f"{name} stopped at start, see its log"
    return Client(http)


def stop(name):
    p = procs.pop(name)
    p.terminate()
    p.wait()


class Client:
    def __init__(self, port):
        self.ws = websocket.create_connection(f"ws://127.0.0.1:{port}/ws", origin=f"http://127.0.0.1:{port}", timeout=5)
        self.buf = b""
        self.events = []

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

    def find(self, pred, secs):
        end = time.time() + secs
        while True:
            for f in self.events:
                if pred(f):
                    return f
            if time.time() >= end:
                return None
            self.pump(0.3)

    def wait(self, pred, secs, what):
        f = self.find(pred, secs)
        assert f is not None, f"waited in vain: {what}"
        return f

    def info(self):
        return self.wait(lambda f: f[0] == 0x81, 10, "info")[1:17]

    def heard(self, addr, secs=30):
        self.wait(lambda f: f[0] == HEARD and f[1:17] == addr, secs, "heard the other host")

    def send(self, dest, words):
        body = bytes([0x02]) + struct.pack("<H", 7) + dest + words
        self.ws.send_binary(struct.pack("<H", len(body)) + body)
        return self.wait(lambda f: f[0] == SENT and f[1:3] == struct.pack("<H", 7), 10, "sent")[3:11]


def ok(msg):
    print("  OK  " + msg, flush=True)


def got(client, words, secs, what):
    client.wait(lambda f: f[0] == TEXT and f[18:] == words, secs, what)


def about(kind, msg_id):
    return lambda f: f[0] == kind and f[1:9] == msg_id


def meet(a, b):
    """A and B hear each other, so A has B's key."""
    addr_a, addr_b = a.info(), b.info()
    a.heard(addr_b)
    b.heard(addr_a)
    return addr_a, addr_b


# One public host everyone connects to (as a phone and a PC do with a public server).
HUB = ["--listen", "127.0.0.1:4500", "--public-addr", "127.0.0.1:4500", "--dht-allow-private", "127.0.0.1:4500"]
VIA_HUB = ["--listen", "off", "--peer", "127.0.0.1:4500"]


def hub():
    start("s", 8500, HUB)
    a, b = start("a", 8501, VIA_HUB), start("b", 8502, VIA_HUB)
    _, addr_b = meet(a, b)
    stop("b")
    msg = a.send(addr_b, b"hub")
    a.wait(about(DEPOSITED, msg), 40, "the other host confirms the copy")
    ok("waiting in a post office, after the server confirmed it")
    stop("a")
    b = start("b", 8502, VIA_HUB)
    got(b, b"hub", 40, "B gets it with the sender offline")
    ok("sender offline, recipient back: delivered by the server")


def alone():
    """No other host anywhere: the message is only on A."""
    a = start("a", 8501, ["--listen", "127.0.0.1:4501"])
    b = start("b", 8502, ["--listen", "off", "--peer", "127.0.0.1:4501"])
    _, addr_b = meet(a, b)
    stop("b")
    msg = a.send(addr_b, b"alone")
    a.wait(about(HELD, msg), 20, "told that it is still only here")
    assert a.find(about(DEPOSITED, msg), 8) is None, "said 'in a post office' with no other host"
    ok("no other host: never 'waiting in a post office'")
    b = start("b", 8502, ["--listen", "off", "--peer", "127.0.0.1:4501"])
    got(b, b"alone", 60, "B gets it from A's own copy")
    a.wait(about(ACKED, msg), 40, "A is told it arrived")
    ok("recipient back: delivered by the sender itself, and confirmed")


def late():
    """No post office when sending; A restarts; one appears later."""
    a = start("a", 8501, ["--listen", "127.0.0.1:4501"])
    b = start("b", 8502, ["--listen", "off", "--peer", "127.0.0.1:4501"])
    _, addr_b = meet(a, b)
    stop("b")
    msg = a.send(addr_b, b"late")
    a.wait(about(HELD, msg), 20, "told that it is still only here")
    stop("a")
    start("s", 8500, HUB)
    a = start("a", 8501, ["--listen", "127.0.0.1:4501", "--peer", "127.0.0.1:4500"])
    a.wait(about(DEPOSITED, msg), 90, "after a restart A still hands it to the post office that appeared")
    ok("kept trying across a restart until another host confirmed")
    stop("a")
    b = start("b", 8502, VIA_HUB)
    got(b, b"late", 40, "B gets it with the sender offline")
    ok("sender offline, recipient back: delivered")


def unlinked():
    """The post office has no packet link to where the recipient comes back: it never hears
    the recipient's announce, so the recipient has to ask for its mail."""
    r = "127.0.0.1:4503"
    s = "127.0.0.1:4500"
    office = ["--listen", r, "--public-addr", r, "--dht-allow-private", r, "--dht-allow-private", s]
    start("r", 8503, office)
    a = start("a", 8501, ["--listen", "off", "--peer", r])
    b = start("b", 8502, ["--listen", "off", "--peer", r])
    _, addr_b = meet(a, b)
    stop("b")
    msg = a.send(addr_b, b"unlinked")
    a.wait(about(DEPOSITED, msg), 40, "the post office confirms the copy")
    stop("a")
    # A second public host that only knows the post office through the DHT.
    start("s", 8500, HUB + ["--dht-allow-private", r])
    time.sleep(1)
    b = start("b", 8502, VIA_HUB + ["--dht", r])
    got(b, b"unlinked", 90, "B asks the post office for its mail")
    ok("recipient back somewhere else: it asked for its mail and got it")


failed = []
for name in PICK:
    TMP = tempfile.mkdtemp(prefix=f"maarse-offline-{name}-")
    print(name, flush=True)
    try:
        {"hub": hub, "alone": alone, "late": late, "unlinked": unlinked}[name]()
    except AssertionError as e:
        print(f"  FAIL  {e}  (logs in {TMP})", flush=True)
        failed.append(name)
    finally:
        for n in list(procs):
            stop(n)
    if name not in failed:
        shutil.rmtree(TMP, ignore_errors=True)
print("FAILED: " + ", ".join(failed) if failed else "all passed")
sys.exit(1 if failed else 0)
