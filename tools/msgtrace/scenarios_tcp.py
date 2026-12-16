"""Message delivery over the internet only: three hosts and our own backbone
on this computer. Nothing connects to the public network.

    python tools/msgtrace/scenarios_tcp.py <run folder> [target/debug] [scenario ...]

Scenarios: matrix, channel, backbone_down, recipient_off, sender_restart.
Judge the result with judge.py on the run folder.
"""
import os
import sys
import time

from lab import Host, Run

HUB = "127.0.0.1:4600"
EXE = ".exe" if os.name == "nt" else ""


def rig(folder, bin_dir):
    run = Run(folder)
    exe = os.path.join(bin_dir, "maarse-host" + EXE)
    hub = Host(run, "hub", exe, 8600, ["--listen", HUB, "--public-addr", HUB, "--dht-allow-private", HUB])
    via = ["--listen", "off", "--peer", HUB]
    hosts = [Host(run, n, exe, 8601 + i, via) for i, n in enumerate("abc")]
    return run, hub.start(), [h.start() for h in hosts]


def meet(hosts):
    for h in hosts:
        h.announce()
    for h in hosts:
        for other in hosts:
            if other is not h and not h.heard(other, 30):
                print(f"  note: {h.name} has not heard {other.name}")


def matrix(tag, hub, a, b, c):
    """N-1: every host to every other, 10 each."""
    for n in range(10):
        for s in (a, b, c):
            for r in (a, b, c):
                if r is not s:
                    s.send(r, f"{tag}-mx-{s.name}{r.name}-{n}", limit=10)
        time.sleep(1)
    time.sleep(20)


def channel(tag, hub, a, b, c):
    """N-2: channel messages reach everybody once."""
    name = f"#msgtrace-{tag}"
    addr = [h.join(name) for h in (a, b, c)][0]
    time.sleep(2)
    for n in range(5):
        for s in (a, b, c):
            s.post(addr, f"{tag}-ch-{s.name}-{n}", [r for r in (a, b, c) if r is not s], limit=10)
            time.sleep(0.5)
    time.sleep(15)


def backbone_down(tag, hub, a, b, c):
    """N-5: the backbone is gone while A writes, and comes back a minute later."""
    hub.stop()
    time.sleep(3)
    for n in range(3):
        a.send(b, f"{tag}-down-{n}", limit=240)
    time.sleep(60)
    hub.start()
    time.sleep(200)


def recipient_off(tag, hub, a, b, c):
    """P-1 over the internet: B is off, comes back after a minute."""
    b.stop()
    time.sleep(3)
    for n in range(3):
        a.send(b, f"{tag}-off-{n}", limit=180)
    time.sleep(75)
    b.start()
    time.sleep(90)


def sender_restart(tag, hub, a, b, c):
    """N-7: A is restarted before the recipient could answer."""
    b.stop()
    time.sleep(3)
    a.send(b, f"{tag}-restart", limit=240)
    time.sleep(5)
    a.stop()
    time.sleep(3)
    a.start()
    time.sleep(5)
    b.start()
    time.sleep(180)


ALL = {f.__name__: f for f in (matrix, channel, backbone_down, recipient_off, sender_restart)}


def main():
    folder = sys.argv[1]
    bin_dir = sys.argv[2] if len(sys.argv) > 2 else "target/debug"
    pick = sys.argv[3:] or list(ALL)
    run, hub, hosts = rig(folder, bin_dir)
    tag = time.strftime("%H%M%S")
    try:
        meet([hub] + hosts)
        for name in pick:
            print(name, flush=True)
            run.log(node="rig", ev="scenario", name=name)
            ALL[name](tag, hub, *hosts)
    finally:
        for h in hosts + [hub]:
            h.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
