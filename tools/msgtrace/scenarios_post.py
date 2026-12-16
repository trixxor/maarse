"""Post office over the radio, with no internet anywhere: a radio writes to a
radio that is away, a host with a radio keeps the mail.

    python tools/msgtrace/scenarios_post.py <run folder> <sender> <office port> <recipient> [scenario ...]

<sender> and <recipient> are radios of their own (port or socket://...), the
office is a host that uses the radio on <office port> as its modem. All three
must already be on the test frequency. "Away" is another frequency.

Scenarios: away (P-1, P-2, P-3), office_down (P-5), office_restart (P-6).
"""
import os
import sys
import time

from lab import Host, Radio, Run

AWAY = 868300
EXE = ".exe" if os.name == "nt" else ""


def announce_until_heard(s, office, r, secs=120):
    end = time.time() + secs
    while time.time() < end:
        for n in (s, office, r):
            n.announce()
            time.sleep(4)
        if s.heard(office, 5) and s.heard(r, 5) and office.heard(r, 5):
            return True
    return False


def wait_for(node, marker, secs):
    return node.wait(lambda f: f[0] == 0x83 and f[18:] == marker.encode(), secs) is not None


def away(tag, s, office, r):
    """Recipient away, sender gone after the handover, recipient returns, receipt."""
    r.tune(AWAY)
    s.send(r, f"{tag}-away-0", limit=900)
    s.send(r, f"{tag}-away-1", limit=900)
    time.sleep(110)
    s.tune(AWAY)
    r.tune(None)
    time.sleep(5)
    r.announce()
    wait_for(r, f"{tag}-away-1", 240)
    s.tune(None)
    time.sleep(5)
    s.announce()
    time.sleep(120)


def office_down(tag, s, office, r):
    """The post office is off when the message is sent and comes back later."""
    office.stop()
    r.tune(AWAY)
    s.send(r, f"{tag}-down-0", limit=900)
    time.sleep(90)
    office.start()
    time.sleep(3)
    office.announce()
    time.sleep(120)
    r.tune(None)
    time.sleep(5)
    r.announce()
    wait_for(r, f"{tag}-down-0", 300)
    time.sleep(30)


def office_restart(tag, s, office, r):
    """The post office is restarted while it holds the mail."""
    r.tune(AWAY)
    s.send(r, f"{tag}-hold-0", limit=900)
    time.sleep(110)
    office.stop()
    time.sleep(5)
    office.start()
    time.sleep(10)
    r.tune(None)
    time.sleep(5)
    r.announce()
    wait_for(r, f"{tag}-hold-0", 300)
    time.sleep(30)


ALL = {f.__name__: f for f in (away, office_down, office_restart)}


def main():
    folder, sender, office_port, recipient = sys.argv[1:5]
    pick = sys.argv[5:] or list(ALL)
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    office = Host(run, "office", exe, 8613, ["--listen", "off", "--serial", office_port])
    s, r = Radio(run, "s", sender), Radio(run, "r", recipient)
    tag = time.strftime("%H%M%S")
    try:
        office.start()
        s.start()
        r.start()
        if not announce_until_heard(s, office, r):
            sys.exit("they do not all hear each other")
        time.sleep(20)  # the office's hello, so that the sender picks it
        for name in pick:
            print(name, flush=True)
            run.log(node="rig", ev="scenario", name=name)
            ALL[name](tag, s, office, r)
    finally:
        for n in (s, r):
            if n.original and not n.closed:
                n.tune(None)
            n.stop()
        office.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
