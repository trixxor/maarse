"""A radio with more waiting messages than it can keep copies of, to a
recipient that is back within the resends: all arrive, and none is reported as
not delivered.

    python tools/msgtrace/scenarios_full.py <run folder> <sender port> <recipient port>

Both radios on the same test frequency.
"""
import sys
import time

from lab import Radio, Run
from scenarios_post import AWAY

folder, sender, recipient = sys.argv[1:4]
run = Run(folder)
s, r = Radio(run, "s", sender), Radio(run, "r", recipient)
tag = time.strftime("%H%M%S")
try:
    s.start()
    r.start()
    for _ in range(12):
        s.announce()
        r.announce()
        if s.heard(r, 8):
            break
    r.tune(AWAY)
    sent = []
    for n in range(5):
        sent.append(s.send(r, f"{tag}-full-{n}", expect="deliver", limit=60))
        time.sleep(3)
    gone = s.wait(lambda f: f[0] == 0x98 and f[1:9] == sent[0], 20)
    print("oldest wrongly reported as not delivered:", gone is not None)
    r.tune(None)
    time.sleep(30)
finally:
    r.tune(None)
    for x in (s, r):
        x.stop()
