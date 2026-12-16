"""Two computers, with outages and restarts: a chat both ways, a burst, a
recipient that is away, and a sender that restarts while messages wait.

    python tools/msgtrace/scenarios_night.py <run folder> <tcp|lora> <local port> <remote port>

Environment as for scenarios_two_pc.py.
"""
import os
import sys
import time

from lab import Host, Run
from scenarios_lora import EXE
from scenarios_two_pc import HUB, RemoteHost


def meet(a, b, secs=150):
    end = time.time() + secs
    while time.time() < end:
        a.announce()
        b.announce()
        if a.heard(b, 5) and b.heard(a, 5):
            return True
    return False


def main():
    folder, mode, local_port, remote_port = sys.argv[1:5]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    net = mode == "tcp"
    hub = Host(run, "hub", exe, 8600, ["--listen", HUB, "--public-addr", HUB, "--dht-allow-private", HUB]) if net else None
    args = lambda port: ["--listen", "off"] + (["--peer", HUB] if net else ["--serial", port])
    a = Host(run, "a", exe, 8611, args(local_port))
    b = RemoteHost(run, "b", 8622, args(remote_port))
    tag = time.strftime("%H%M%S")
    try:
        if hub:
            hub.start()
        a.start()
        b.start()
        print("met:", meet(a, b), flush=True)
        run.log(node="rig", ev="scenario", name="chat")
        for n in range(5):
            a.send(b, f"{tag}-chat-ab-{n}", limit=90)
            time.sleep(7)
            b.send(a, f"{tag}-chat-ba-{n}", limit=90)
            time.sleep(7)
        run.log(node="rig", ev="scenario", name="burst")
        for n in range(8):
            a.send(b, f"{tag}-burst-{n}", limit=240)
        time.sleep(120)
        run.log(node="rig", ev="scenario", name="recipient_away")
        b.stop()
        time.sleep(5)
        for n in range(3):
            a.send(b, f"{tag}-away-{n}", limit=1000)
            time.sleep(4)
        time.sleep(100)
        b.start()
        meet(a, b)
        time.sleep(90)
        run.log(node="rig", ev="scenario", name="sender_restart")
        b.stop()
        time.sleep(5)
        for n in range(2):
            a.send(b, f"{tag}-restart-{n}", limit=1200)
            time.sleep(4)
        time.sleep(60)
        a.stop()
        time.sleep(10)
        a.start()
        time.sleep(20)
        b.start()
        meet(a, b)
        time.sleep(420)  # also past the first scheduled retry
    finally:
        a.stop()
        b.stop()
        b.fetch()
        if hub:
            hub.stop()


if __name__ == "__main__":
    main()
