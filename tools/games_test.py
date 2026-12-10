# Games between two real maarse-host processes, the way the web client plays them:
# POST /api/games decides, the game's text goes as an ordinary direct message.
#   pip install websocket-client
#   python tools/games_test.py <path to maarse-host>
# Starts the hosts itself on 127.0.0.1 (ports 856x/456x) in a temporary folder:
# a server as post office, the players A and B, and a third node C that tries to
# interfere. Plays both games to the end, then one with the other player offline
# and both hosts restarted.
import json, os, shutil, struct, subprocess, sys, tempfile, time, traceback, urllib.request
import websocket

HOST = sys.argv[1] if len(sys.argv) > 1 else "target/release/maarse-host"
SENT, TEXT, HEARD, DEPOSITED = 0x82, 0x83, 0x87, 0x90
TMP = tempfile.mkdtemp(prefix="maarse-games-")
procs = {}


class Node:
    def __init__(self, name, http, extra):
        self.name, self.http, self.extra, self.req = name, http, extra, 100
        self.start()

    def start(self):
        d = os.path.join(TMP, self.name)
        os.makedirs(d, exist_ok=True)
        env = dict(os.environ, MAARSE_DEPOSIT_AFTER_S="3")
        args = [os.path.abspath(HOST), "--no-browser", "--no-observe", "--data", d, "--http", f"127.0.0.1:{self.http}"]
        procs[self.name] = subprocess.Popen(args + self.extra, stdout=open(os.path.join(d, "log.txt"), "a"), stderr=subprocess.STDOUT, env=env)
        time.sleep(0.8)
        assert procs[self.name].poll() is None, f"{self.name} stopped at start, see its log"
        self.ws = websocket.create_connection(f"ws://127.0.0.1:{self.http}/ws", origin=f"http://127.0.0.1:{self.http}", timeout=5)
        self.buf, self.events = b"", []
        self.command(bytes([0x01]))
        self.addr = self.wait(lambda f: f[0] == 0x81, 10, "info")[1:17]
        self.me = self.addr.hex()

    def stop(self):
        self.ws.close()
        p = procs.pop(self.name)
        p.terminate()
        p.wait()

    def command(self, body):
        self.ws.send_binary(struct.pack("<H", len(body)) + body)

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

    def wait(self, pred, secs, what):
        end = time.time() + secs
        while True:
            for i, f in enumerate(self.events):
                if pred(f):
                    return self.events.pop(i)
            assert time.time() < end, f"{self.name} waited in vain: {what}"
            self.pump(0.2)

    def send(self, dest, text):
        self.req += 1
        req = struct.pack("<H", self.req)
        self.command(bytes([0x02]) + req + dest.addr + text.encode())
        return self.wait(lambda f: f[0] == SENT and f[1:3] == req, 10, "sent")[3:11]

    # ---------- the games, as the web client asks for them ----------
    def ask(self, op, peer=None, **more):
        body = {"me": self.me, "op": op, "now": int(time.time()), **more}
        if peer:
            body["peer"] = peer.me
        r = urllib.request.Request(f"http://127.0.0.1:{self.http}/api/games", json.dumps(body).encode(), {"Content-Type": "application/json"})
        with urllib.request.urlopen(r, timeout=5) as f:
            return json.load(f)

    def game(self, peer, name):
        return next(g for g in self.ask("list")["games"] if g["peer"] == peer.me and g["game"] == name)

    def receive(self, sender, secs=30):
        """The next text from `sender` goes to the games; what they want sent."""
        # Only game messages: the host may add notices of its own to a chat.
        f = self.wait(lambda f: f[0] == TEXT and f[1:17] == sender.addr and b"[mg1:" in f, secs, f"a game message from {sender.name}")
        text = f[18:].decode()
        return text, self.ask("receive", sender, text=text)


def ok(msg):
    print("  OK  " + msg, flush=True)


def do(a, b, op, **more):
    """A asks the games, sends what they say, and B receives it (and answers
    whatever its games say, which A receives)."""
    r = a.ask(op, b, **more)
    assert r["ok"], r.get("error")
    assert len(r["send"]) == 1, r
    text = r["send"][0]["text"]
    assert len(text.encode()) <= 143, text
    a.send(b, text)
    got, back = b.receive(a)
    assert got == text, (got, text)
    for m in back["send"]:
        b.send(a, m["text"])
        a.receive(b)
    return text


def move(a, b, game, choice):
    return do(a, b, "move", id=a.game(b, game)["id"], choice=choice)


def statuses(a, b, game):
    return a.game(b, game)["status"], b.game(a, game)["status"]


def play():
    s = "127.0.0.1:4560"
    Node("s", 8560, ["--listen", s, "--public-addr", s, "--dht-allow-private", s])
    via = ["--listen", "off", "--peer", s]
    a, b, c = Node("a", 8561, via), Node("b", 8562, via), Node("c", 8563, via)
    time.sleep(1)
    for x in (a, b, c):
        x.command(bytes([0x05]))
    for x in (a, b, c):
        for y in (a, b, c):
            if x is not y:
                x.wait(lambda f: f[0] == HEARD and f[1:17] == y.addr, 30, f"hears {y.name}")

    # Four in a row to a win.
    do(a, b, "challenge", game="four")
    assert statuses(a, b, "four") == ("offered", "invited")
    first = move(b, a, "four", "3")
    for _ in range(2):
        move(a, b, "four", "4")
        move(b, a, "four", "3")
    # C sends B's move to A: a game belongs to its two players.
    before = a.ask("list")
    c.send(a, first)
    a.receive(c)
    assert a.ask("list")["games"] == before["games"]
    ok("a copy of a move from a third node changes nothing")
    # A repeat of an old move changes nothing either.
    b.send(a, first)
    assert a.receive(b)[1]["send"] == []
    move(a, b, "four", "4")
    move(b, a, "four", "3")
    assert statuses(b, a, "four") == ("won", "lost")
    ok("Four in a row played to the end: one side won, the other lost")

    # Rock, paper, scissors: B wins three rounds in a row, then a long match.
    do(a, b, "challenge", game="rps", choice="r")
    assert b.game(a, "rps")["board"]["chosen"] is None
    for hidden in ("r", "r"):
        move(b, a, "rps", "p")
        move(a, b, "rps", hidden)
    # The deciding round: A's reveal goes by itself.
    move(b, a, "rps", "p")
    assert statuses(a, b, "rps") == ("lost", "won")
    board = a.game(b, "rps")["board"]
    assert (board["mine"], board["theirs"], len(board["rounds"])) == (0, 3, 3)
    ok("Rock, paper, scissors played to the end, with the last reveal sent by itself")

    # The other player is away: the move waits in a post office, both restart.
    do(b, a, "challenge", game="four")
    move(a, b, "four", "0")
    move(b, a, "four", "1")
    b.stop()
    r = a.ask("move", b, id=a.game(b, "four")["id"], choice="2")
    msg = a.send(b, r["send"][0]["text"])
    a.wait(lambda f: f[0] == DEPOSITED and f[1:9] == msg, 40, "the post office has the move")
    a.stop()
    b.start()
    got, back = b.receive(a, 60)
    assert got == r["send"][0]["text"], (got, r["send"][0]["text"])
    assert b.game(a, "four")["status"] == "your_turn"
    ok("move made while the other was offline: delivered by the post office, game kept over the restart")
    a.start()
    assert a.game(b, "four")["status"] == "waiting"
    b.wait(lambda f: f[0] == HEARD and f[1:17] == a.addr, 30, "hears a again")
    move(b, a, "four", "3")
    assert statuses(a, b, "four") == ("your_turn", "waiting")
    ok("and the game goes on")

    # A lost message: A's move is never sent, B asks, A's games send it again.
    lost = a.ask("move", b, id=a.game(b, "four")["id"], choice="5")["send"][0]["text"]
    assert b.game(a, "four")["status"] == "waiting"
    nudge = b.ask("again", a, id=b.game(a, "four")["id"])["send"][0]["text"]
    b.send(a, nudge)
    _, back = a.receive(b)
    assert [m["text"] for m in back["send"]] == [lost]
    a.send(b, lost)
    b.receive(a)
    assert b.game(a, "four")["status"] == "your_turn"
    board = b.game(a, "four")["board"]
    # The lost one turns up after all.
    a.send(b, lost)
    b.receive(a)
    assert b.game(a, "four")["board"] == board and b.game(a, "four")["warning"] is None
    ok("a lost move is sent again and counted once")
    do(b, a, "resign", id=b.game(a, "four")["id"])
    assert statuses(a, b, "four") == ("won", "lost")
    ok("giving up ends the game on both sides")


try:
    play()
    failed = False
except AssertionError as e:
    traceback.print_exc()
    print(f"  FAIL  {e}  (logs in {TMP})", flush=True)
    failed = True
finally:
    for p in list(procs.values()):
        p.terminate()
        p.wait()
if not failed:
    shutil.rmtree(TMP, ignore_errors=True)
print("FAILED" if failed else "all passed")
sys.exit(1 if failed else 0)
