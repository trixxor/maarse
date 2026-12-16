"""A repeater goes away and comes back. Two hosts that ignore each other's direct
packets (debug host builds only) and one repeater radio on a PC reached over SSH,
all on a test frequency so that no other node can help.

    python tools/msgtrace/scenarios_relay.py <run folder> <port A> <port B>

Environment: MSGTRACE_RELAY_SSH="ssh ... user@host", MSGTRACE_RELAY_PORT=COM4.
radioctl.py must be in the home folder of that user. The repeater and both
radios must already be on the same test frequency.
"""
import os
import shlex
import subprocess
import sys
import time

from lab import Host, Run
from scenarios_lora import EXE, meet


def relay_role(run, role):
    cmd = shlex.split(os.environ["MSGTRACE_RELAY_SSH"]) + [f"python radioctl.py {os.environ['MSGTRACE_RELAY_PORT']} role {role}"]
    subprocess.run(cmd, check=True, capture_output=True, timeout=60)
    run.log(node="rig", ev="relay_role", role=role)


def main():
    folder, port_a, port_b = sys.argv[1:4]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    env = {"MAARSE_TEST_RELAYED_ONLY": "1"}
    a = Host(run, "a", exe, 8611, ["--listen", "off", "--serial", port_a], env)
    b = Host(run, "b", exe, 8612, ["--listen", "off", "--serial", port_b], env)
    tag = time.strftime("%H%M%S")
    try:
        relay_role(run, 1)
        a.start()
        b.start()
        if not meet(a, b):
            sys.exit("no way through the repeater")
        for n in range(3):  # M-1: the route is learned and used
            a.send(b, f"{tag}-before-{n}", limit=60)
            time.sleep(8)
        # M-2/M-4: the repeater stops forwarding (role client), then returns.
        relay_role(run, 0)
        time.sleep(5)
        for n in range(3):
            a.send(b, f"{tag}-gone-{n}", limit=300)
            time.sleep(3)
        time.sleep(90)
        early = [f for f in b.frames if f[0] == 0x83 and b"-gone-" in f]
        run.log(node="rig", ev="arrived_while_gone", count=len(early))
        print("arrived while the repeater was a client:", len(early), flush=True)
        relay_role(run, 1)
        time.sleep(200)
        for n in range(3):
            a.send(b, f"{tag}-after-{n}", limit=60)
            time.sleep(8)
        time.sleep(30)
    finally:
        relay_role(run, 1)
        a.stop()
        b.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
