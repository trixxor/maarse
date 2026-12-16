"""Carry (K-1, K-3): no route, the message is taken along. Radios only, no host
and no internet, all on a test frequency ("away" is another one). Only radios in
the relay role carry, so the sender is made a relay for the test.

    python tools/msgtrace/scenarios_carry.py <run folder> <sender> <recipient>

The third radio must be a relay too: it is the one that can take a copy.
"""
import sys
import time

from lab import Radio, Run

AWAY = 868300


def main():
    folder, sender, recipient = sys.argv[1:4]
    run = Run(folder)
    s, r = Radio(run, "s", sender), Radio(run, "r", recipient)
    tag = time.strftime("%H%M%S")
    try:
        s.start()
        r.start()
        s.command(0x10, b"\x02")  # role relay
        time.sleep(2)
        for _ in range(3):  # everyone learns everyone's key
            s.announce()
            time.sleep(5)
            r.announce()
            time.sleep(5)
        run.log(node="rig", ev="scenario", name="carry")
        r.tune(AWAY)
        s.send(r, f"{tag}-carry-0", limit=900)
        time.sleep(480)  # long enough for the sender to give up and carry it
        r.tune(None)
        for _ in range(12):  # back and making itself heard
            time.sleep(5)
            r.announce()
            if r.wait(lambda f: f[0] == 0x83 and f[18:] == f"{tag}-carry-0".encode(), 40):
                break
        time.sleep(60)
    finally:
        for n in (s, r):
            if n is s and not n.closed:
                n.command(0x10, b"\x00")  # back to client
                time.sleep(2)
            if n.original and not n.closed:
                n.tune(None)
            n.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
