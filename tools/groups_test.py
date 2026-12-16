# End-to-end test of private groups with members, with three maarse-host
# processes on this machine: A owns the group, B and C connect to A over TCP.
# With "radio" as the second argument they are joined by a fake radio channel
# (a KISS TNC they all listen to) instead, and only the sender proofs are
# checked: over radio not every message is signed.
# Checked: asking and being let in, messages both ways, that only the owner
# removes, removing (the removed member reads nothing more), a restart, a member that
# is away while the key changes, and leaving.
#   pip install websocket-client
#   python tools/groups_test.py [target/debug] [radio]
import os, socket, struct, subprocess, sys, tempfile, threading, time
import websocket

BIN = sys.argv[1] if len(sys.argv) > 1 else "target/debug"
HOST = os.path.abspath(os.path.join(BIN, "maarse-host" + (".exe" if os.name == "nt" else "")))
TMP = tempfile.mkdtemp(prefix="maarse-groups-test-")
RADIO = sys.argv[2:] == ["radio"]
HISTORY = sys.argv[2:] == ["history"]
SERVER = os.path.abspath(os.path.join(BIN, "maarse-server" + (".exe" if os.name == "nt" else "")))
PORT = {"A": 8291, "B": 8292, "C": 8293}
CREATE, ASK, LET_IN, REFUSE, REMOVE, LEAVE = 1, 2, 3, 4, 5, 8
NOBODY = bytes(16)
procs, clients = {}, {}


def frame(kind, *parts):
    body = bytes([kind]) + b"".join(parts)
    return struct.pack("<H", len(body)) + body


class Client:
    def __init__(self, port):
        for _ in range(100):
            try:
                self.ws = websocket.create_connection(f"ws://127.0.0.1:{port}/ws", origin=f"http://127.0.0.1:{port}", timeout=5)
                break
            except OSError:
                time.sleep(0.2)
        self.buf, self.events, self.req = b"", [], 100
        self.send(frame(0x01))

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
        print("seen:", [(hex(f[0]), f[1:40]) for f in self.events][-6:])
        raise AssertionError("waited in vain for " + what)

    def none(self, pred, what, secs=5):
        self.pump(secs)
        assert not any(pred(f) for f in self.events), "should not have arrived: " + what

    def group(self, op, gid=NOBODY, who=NOBODY, name=b""):
        self.req += 1
        self.send(frame(0x40, struct.pack("<H", self.req), bytes([op]), gid, who, name))

    def say(self, gid, text):
        self.req += 1
        self.send(frame(0x03, struct.pack("<H", self.req), gid, text.encode()))


def radio_channel(port):
    """A KISS TNC on TCP: what one host sends, all the others hear."""
    server = socket.create_server(("127.0.0.1", port))
    heard = []

    def serve(conn):
        buf = b""
        while True:
            try:
                got = conn.recv(4096)
            except OSError:
                got = b""
            if not got:
                heard.remove(conn)
                return
            *frames, buf = (buf + got).split(b"\xc0")
            for f in frames:
                # Data frames only, not the settings a host sends its TNC.
                if f[:1] == b"\x00":
                    for other in list(heard):
                        if other is not conn:
                            try:
                                other.sendall(b"\xc0" + f + b"\xc0")
                            except OSError:
                                pass

    def accept():
        while True:
            conn, _ = server.accept()
            heard.append(conn)
            threading.Thread(target=serve, args=(conn,), daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()


def history(a, b, c, gid):
    """C is off while the others write, and reads it from the post office."""
    a.say(gid, "while all are on")
    c.wait(said(gid, "while all are on"), "C hears A")
    stop("C")
    time.sleep(1)
    a.say(gid, "written by A while C was off")
    b.wait(said(gid, "written by A while C was off"), "B hears A")
    b.say(gid, "written by B while C was off")
    a.wait(said(gid, "written by B while C was off"), "A hears B")
    time.sleep(3)
    c = start("C")
    first = c.wait(said(gid, "written by A while C was off"), "C gets A's from the post office", 90)
    c.wait(said(gid, "written by B while C was off"), "C gets B's from the post office", 30)
    step("a member who was off gets what was missed")
    c.none(said(gid, "while all are on"), "what C had already")
    c.none(said(gid, "written by A while C was off"), "the same message twice")
    stop("C")
    c = start("C")
    c.none(said(gid, "written by A while C was off"), "it again after a restart", 30)
    step("nothing comes twice")


def start(name):
    d = os.path.join(TMP, name)
    os.makedirs(d, exist_ok=True)
    if HISTORY:
        extra = ["--listen", "off", "--peer", "127.0.0.1:4493"]
    elif RADIO:
        extra = ["--listen", "off", "--kiss-tcp", "127.0.0.1:4492"]
    else:
        extra = ["--listen", "127.0.0.1:4491"] if name == "A" else ["--listen", "off", "--peer", "127.0.0.1:4491"]
    args = [HOST, "--data", d, "--http", f"127.0.0.1:{PORT[name]}", "--no-browser"] + extra
    procs[name] = subprocess.Popen(args, stdout=open(os.path.join(d, "log.txt"), "a"), stderr=subprocess.STDOUT)
    clients[name] = Client(PORT[name])
    return clients[name]


def stop(name):
    clients.pop(name).ws.close()
    procs[name].terminate()
    procs.pop(name).wait()


# 0x99: id (16) | state | role | by (16) | name
def is_group(gid, state, role=None):
    return lambda f: f[0] == 0x99 and f[1:17] == gid and f[17] == state and (role is None or f[18] == role)


# 0x9c: id (16) | address (16) | role
def is_member(gid, who, role):
    return lambda f: f[0] == 0x9c and f[1:17] == gid and f[17:33] == who and f[33] == role


# 0x84: channel (16) | from (16) | hops | region (2) | text
def said(gid, text):
    return lambda f: f[0] == 0x84 and f[1:17] == gid and f.endswith(text.encode())


# 0x9d: id (16) | message id (8) | state
def mark(gid, state, msg=None):
    return lambda f: f[0] == 0x9d and f[1:17] == gid and f[25] == state and (msg is None or f[17:25] == msg)


def hears_unproven(x, gid, text):
    """The message arrives, marked as not proven. Returns its id."""
    x.wait(said(gid, text), "the message " + text[:20], 90)
    return x.wait(mark(gid, 0), "its mark", 10)[17:25]


def step(text):
    print("  " + text, flush=True)


def radio_proofs(a, b, c, gid):
    a.say(gid, "first")
    b.wait(mark(gid, 1, hears_unproven(b, gid, "first")), "a confirmation of the first", 90)
    step("a message after a pause is signed at once")
    ids = []
    for i in range(4):
        a.say(gid, f"short {i}")
        ids.append(hears_unproven(b, gid, f"short {i}"))
    b.none(mark(gid, 1), "a proof before the fifth message", 8)
    step("the next four arrive over radio without a proof")
    a.say(gid, "the fifth")
    ids.append(hears_unproven(b, gid, "the fifth"))
    for m in ids:
        b.wait(mark(gid, 1, m), "a confirmation", 90)
    step("the fifth brings the proof for all five")
    for i in range(4):
        a.say(gid, f"again {i}")
        hears_unproven(b, gid, f"again {i}")
    long = "long " + "x" * 180
    a.say(gid, long)
    m = hears_unproven(b, gid, long)
    b.wait(mark(gid, 1, m), "the proof of a long message", 90)
    step("a message too long to carry its proof is proven by the next packet")


ok = False
try:
    if RADIO:
        radio_channel(4492)
    if HISTORY:
        d = os.path.join(TMP, "server")
        os.makedirs(d)
        procs["server"] = subprocess.Popen([SERVER, "--data", d, "--http", "127.0.0.1:8290", "--listen", "127.0.0.1:4493",
                                            "--public-addr", "127.0.0.1:4493"], stdout=open(os.path.join(d, "log.txt"), "a"), stderr=subprocess.STDOUT)
        time.sleep(1)
    a, b, c = start("A"), start("B"), start("C")
    A, B, C = (x.wait(lambda f: f[0] == 0x81, "Info")[1:17] for x in (a, b, c))
    time.sleep(3)
    if RADIO:
        # What was announced before the others listened is lost on a radio.
        for x in (a, b, c):
            x.send(frame(0x05))
            time.sleep(2)

    a.group(CREATE, name=b"Boat club")
    gid = a.wait(lambda f: f[0] == 0x99 and f[17] == 1 and f[18] == 2, "the new group")[1:17]
    step("A made the group")

    for x, addr in ((b, B), (c, C)):
        x.group(ASK, gid, A, b"Boat club")
        x.wait(is_group(gid, 0), "waiting")
        a.wait(is_member(gid, addr, 3), "the request")
        a.group(LET_IN, gid, addr)
        x.wait(is_group(gid, 1, 0), "let in")
    step("B and C asked and were let in")

    if HISTORY:
        history(a, b, c, gid)
        raise SystemExit

    if RADIO:
        radio_proofs(a, b, c, gid)
        raise SystemExit

    a.say(gid, "hello all")
    m = hears_unproven(b, gid, "hello all")
    b.wait(mark(gid, 1, m), "B has it proven", 20)
    c.wait(said(gid, "hello all"), "C hears A")
    b.say(gid, "hi from B")
    a.wait(said(gid, "hi from B"), "A hears B")
    c.wait(said(gid, "hi from B"), "C hears B")
    long = "long " + "y" * 180
    b.say(gid, long)
    m = hears_unproven(a, gid, long)
    a.wait(mark(gid, 1, m), "A has the long one proven", 20)
    step("messages go both ways and are proven")

    # A member has no say: B asks to remove C and to let itself manage.
    b.group(REMOVE, gid, C)
    b.wait(lambda f: f[0] == 0x86, "B is refused")
    step("only the owner removes")

    stop("C")
    time.sleep(1)
    a.events.clear()
    a.group(REMOVE, gid, C)
    a.wait(is_group(gid, 1, 2), "A's new list")
    time.sleep(3)
    a.say(gid, "after removal")
    b.wait(said(gid, "after removal"), "B hears A on the new key")
    c = start("C")
    c.pump(5)
    step("A removed C while C was away")

    a.say(gid, "not for C")
    b.wait(said(gid, "not for C"), "B hears A still")
    # The NO message is tried again when C is heard (at most a minute later).
    c.wait(is_group(gid, 2), "C learns that it is out", 150)
    c.none(said(gid, "not for C"), "a message after the removal")
    step("C is out and reads nothing more")

    stop("B")
    b = start("B")
    b.wait(is_group(gid, 1, 0), "B still in after a restart")
    time.sleep(3)
    a.say(gid, "after restart")
    b.wait(said(gid, "after restart"), "B hears after a restart")
    step("the group survives a restart")

    b.group(LEAVE, gid)
    b.wait(is_group(gid, 3), "B left")
    a.events.clear()
    a.wait(lambda f: f[0] == 0x99 and f[1:17] == gid, "A hears that B left")
    b.events.clear()
    a.say(gid, "B is gone")
    b.none(said(gid, "B is gone"), "a message after leaving")
    step("B left and hears nothing more")
    ok = True
except SystemExit:
    ok = True
finally:
    if "server" in procs:
        procs.pop("server").terminate()
    for n in list(procs):
        stop(n)
    print("OK" if ok else f"FAILED, logs in {TMP}")
