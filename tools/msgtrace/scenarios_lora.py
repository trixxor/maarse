"""Message delivery over LoRa only, one hop: two hosts with a USB radio each as
modem, no internet link between them.

    python tools/msgtrace/scenarios_lora.py <run folder> <port A> <port B> [scenario ...]

Scenarios: chat, sizes, burst, both, channel. Judge with judge.py.

With MSGTRACE_RELAYED=1 the two hosts ignore packets heard straight from the
sender (debug host builds only), so everything must pass a repeater.
"""
import os
import sys
import time

from lab import Host, Run

EXE = ".exe" if os.name == "nt" else ""


def meet(a, b, secs=120):
    end = time.time() + secs
    while time.time() < end:
        a.announce()
        time.sleep(3)
        b.announce()
        if a.heard(b, 10) and b.heard(a, 10):
            return True
    return False


def chat(tag, a, b):
    """L-1: first contact, then ten messages each way, one at a time."""
    for n in range(10):
        for s, r in ((a, b), (b, a)):
            s.send(r, f"{tag}-chat-{s.name}-{n}", limit=30)
            time.sleep(6)
    time.sleep(30)


def sizes(tag, a, b):
    """L-2: size ladder both ways."""
    for size in (20, 60, 100, 140):
        for n in range(3):
            for s, r in ((a, b), (b, a)):
                text = f"{tag}-size{size}-{s.name}-{n}-"
                s.send(r, text + "x" * max(0, size - len(text)), limit=30)
                time.sleep(8)
    time.sleep(30)


def burst(tag, a, b):
    """L-3: ten messages at once."""
    for n in range(10):
        a.send(b, f"{tag}-burst-{n}", limit=120)
    time.sleep(150)


def both(tag, a, b):
    """L-3: both write at the same moment, ten times."""
    for n in range(10):
        a.send(b, f"{tag}-both-a-{n}", limit=60)
        b.send(a, f"{tag}-both-b-{n}", limit=60)
        time.sleep(12)
    time.sleep(60)


def channel(tag, a, b):
    """L-4: channel messages, five each way."""
    name = f"#msgtrace-{tag}"
    addr = [h.join(name) for h in (a, b)][0]
    time.sleep(3)
    for n in range(5):
        for s, r in ((a, b), (b, a)):
            s.post(addr, f"{tag}-ch-{s.name}-{n}", [r], limit=30)
            time.sleep(8)
    time.sleep(30)


ALL = {f.__name__: f for f in (chat, sizes, burst, both, channel)}


def main():
    folder, port_a, port_b = sys.argv[1:4]
    pick = sys.argv[4:] or list(ALL)
    run = Run(folder)
    env = {"MAARSE_TEST_RELAYED_ONLY": "1"} if os.environ.get("MSGTRACE_RELAYED") else {}
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    a = Host(run, "a", exe, 8611, ["--listen", "off", "--serial", port_a], env)
    b = Host(run, "b", exe, 8612, ["--listen", "off", "--serial", port_b], env)
    tag = time.strftime("%H%M%S")
    try:
        a.start()
        b.start()
        if not meet(a, b):
            sys.exit("the two radios do not hear each other")
        for name in pick:
            print(name, flush=True)
            run.log(node="rig", ev="scenario", name=name)
            ALL[name](tag, a, b)
    finally:
        a.stop()
        b.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
