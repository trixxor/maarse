"""A radio whose post office is gone (MT-06), and a radio with no post office at
all (MT-07). Radios and one post office host, all on a test frequency.

    python tools/msgtrace/scenarios_post2.py <run folder> <sender> <office port> <recipient>
"""
import os
import sys
import time

from lab import Host, Radio, Run
from scenarios_post import AWAY, EXE, wait_for


def main():
    folder, sender, office_port, recipient = sys.argv[1:5]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    office = lambda name, http: Host(run, name, exe, http, ["--listen", "off", "--serial", office_port])
    old, new = office("new", 8613), office("old", 8614)  # "new" is the one that stays alive
    s, r = Radio(run, "s", sender), Radio(run, "r", recipient)
    tag = time.strftime("%H%M%S")

    def known(o):
        for _ in range(12):
            o.announce()
            s.announce()
            r.announce()
            time.sleep(10)
            if s.heard(o, 2):
                break
        time.sleep(40)  # its hello

    try:
        s.start()
        r.start()
        # The sender learns the living office first, then one that goes away for good.
        for o in (old, new):
            o.start()
            known(o)
            o.stop()
        old.start()
        time.sleep(5)
        old.announce()
        time.sleep(30)
        run.log(node="rig", ev="scenario", name="dead_office")
        r.tune(AWAY)
        s.send(r, f"{tag}-dead-0", limit=600)
        time.sleep(200)
        r.tune(None)
        time.sleep(5)
        r.announce()
        wait_for(r, f"{tag}-dead-0", 240)
        time.sleep(60)
        run.log(node="rig", ev="scenario", name="no_office")
        old.stop()
        r.tune(AWAY)
        s.send(r, f"{tag}-none-0", expect="undelivered", limit=900)
        s.wait(lambda f: f[0] == 0x98, 700)
        time.sleep(10)
    finally:
        for n in (s, r):
            if n.original and not n.closed:
                n.tune(None)
            n.stop()
        old.stop()
        new.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
