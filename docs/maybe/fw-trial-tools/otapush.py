import struct, sys, time
sys.path.insert(0, r"C:\Users\Dennis\.claude\projects\C--Projects-maarse\radio-tests")
from radios import Radio
DOWNGRADE = 0
NAMES = {0:"IDLE",1:"RECEIVING",2:"VERIFIED",3:"INSTALLING",4:"ERROR",5:"UNSUPPORTED",6:"TRIAL",7:"ROLLED_BACK"}
def parse(f):
    req, st, nxt, size, ver, cur = struct.unpack_from("<HBIIII", f, 1)
    return dict(state=NAMES.get(st, st), next=nxt, size=size, version=ver, current="%d.%d.%d" % (cur>>16, (cur>>8)&255, cur&255), text=f[20:].decode(errors="replace"))
def status(r):
    f = r.ask(0x1b, 0x9a, secs=4.0)
    return parse(f) if f else None
def confirm(r, keep, req=9):
    f = r.ask(0x1c, 0x9a, struct.pack("<HB", req, 1 if keep else 0), secs=4.0)
    return parse(f) if f else None
def push(r, name, apply=True):
    man = open(name + ".manifest", "rb").read(); img = open(name + ".bin", "rb").read()
    f = r.ask(0x18, 0x9a, struct.pack("<HB", 1, DOWNGRADE) + man, secs=6.0); print("begin", parse(f) if f else None, flush=True)
    off = parse(f)["next"]
    while off < len(img):
        d = img[off:off+200]
        f = r.ask(0x19, 0x9a, struct.pack("<HI", 2, off) + d, secs=6.0)
        if not f: print("no ack at", off); continue
        p = parse(f)
        if p["state"] == "ERROR": print(p); return
        off = p["next"]
        if (off // 200) % 200 == 0: print("progress", off, flush=True)
    f = r.ask(0x1a, 0x9a, struct.pack("<HB", 3, 1 if apply else 0), secs=6.0); print("end", parse(f) if f else None)
if __name__ == "__main__":
    port, cmd = sys.argv[1], sys.argv[2]
    r = Radio(port)
    if cmd == "status": print(status(r))
    elif cmd == "push": push(r, sys.argv[3])
    elif cmd == "confirm": print(confirm(r, True))
    elif cmd == "reject": print(confirm(r, False))
