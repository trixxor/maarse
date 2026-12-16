"""Messages between a test host on this computer and the real phone, through a
backbone both are connected to.

    python tools/msgtrace/scenarios_phone.py <run folder> <backbone host:port> <phone address> <scenario ...>

Scenarios: hello (one message to the phone), foreground, screen_off, background,
from_phone, host_off, wifi_off.
"""
import os
import sys
import time

import phone
from lab import Host, Run
from scenarios_lora import EXE


class Target:
    """The phone, as something a host can send to."""

    def __init__(self, addr):
        self.name, self.addr = "phone", bytes.fromhex(addr)


def seen_on_phone(run, marker, secs=30):
    """Opens the app on the chat list and waits for the message to be there."""
    end = time.time() + secs
    while time.time() < end:
        items = phone.screen()
        if phone.find(marker, items):
            run.log(node="phone", ev="received", text=marker)
            return True
        time.sleep(2)
    return False


def open_chats():
    phone.app()
    for _ in range(4):
        if phone.find("All") and phone.find("Unread"):
            return
        phone.key("KEYCODE_BACK")
        phone.app()


def open_chat(tag):
    """The chat whose newest message carries this run's tag."""
    open_chats()
    row = phone.find(tag)
    if row is None:
        return False
    phone.tap(row[1], row[2])
    return True


def type_on_phone(run, marker):
    box = phone.find("Message") or ("", 296, 2157)
    phone.tap(box[1], box[2])
    phone.type_text(marker)
    send = next((i for i in phone.screen() if i[0] == "Send"), None)
    if send is None:
        raise RuntimeError("no send button on the phone")
    phone.tap(send[1], send[2])
    run.log(node="phone", ev="typed", text=marker)


def status_on_phone():
    words = ("Delivered", "Waiting", "Not delivered", "Sent", "Sending", "Error", "error")
    return [t for t, _, _ in phone.screen() if t.startswith(words)]


def host_got(host, marker, secs):
    return host.wait(lambda f: f[0] == 0x83 and f[18:] == marker.encode(), secs) is not None


def stay_awake(seconds):
    """Waits, touching the top bar now and then so the phone does not lock."""
    end = time.time() + seconds
    while time.time() < end:
        time.sleep(min(15, max(0, end - time.time())))
        phone.adb("shell", "input", "tap", "540", "40")


def unlocked():
    return "isKeyguardShowing=true" not in phone.adb("shell", "dumpsys", "window")


def main():
    folder, backbone, addr = sys.argv[1:4]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    host = Host(run, "t", exe, 8631, ["--listen", "off", "--peer", backbone])
    ph = Target(addr)
    tag = time.strftime("%H%M%S")
    host.start()
    try:
        time.sleep(8)
        host.announce()
        time.sleep(15)
        for name in sys.argv[4:]:
            run.log(node="rig", ev="scenario", name=name)
            marker = f"{tag}-{name}"
            if name not in ("screen_off", "background", "wifi_off") and not unlocked():
                raise RuntimeError("the phone is locked: unlock it and run again")
            open_chats()
            if name == "from_phone":
                if not open_chat(tag):
                    print(name, "no chat to answer in")
                    continue
                type_on_phone(run, marker)
                got = host_got(host, marker, 30)
                time.sleep(5)
                state = status_on_phone()
                print(name, "host got it:", got, "phone shows:", state)
                run.log(node="rig", ev="from_phone", got=got, state=state)
            elif name == "host_off":
                if not open_chat(tag):
                    print(name, "no chat to answer in")
                    continue
                host.stop()
                time.sleep(5)
                type_on_phone(run, marker)
                stay_awake(90)
                away = status_on_phone()
                print(name, "while the computer is off the phone shows:", away)
                host.start()
                got = host_got(host, marker, 240)
                time.sleep(20)
                after = status_on_phone()
                print(name, "after it is back: host got it:", got, "phone shows:", after)
                run.log(node="rig", ev="host_off", got=got, away=away, after=after)
            elif name == "wifi_off":
                phone.key("KEYCODE_HOME")
                phone.adb("shell", "nohup sh -c 'svc wifi disable; sleep 100; svc wifi enable' >/dev/null 2>&1 &")
                time.sleep(20)
                host.send(ph, marker, limit=200)
                time.sleep(110)
                phone.adb("connect", phone.SERIAL)
                time.sleep(10)
                open_chats()
                print(name, "on phone:", seen_on_phone(run, marker, 120))
            elif name in ("hello", "foreground"):
                host.send(ph, marker, limit=20)
                print(name, "on phone:", seen_on_phone(run, marker))
            elif name == "screen_off":
                phone.key("KEYCODE_SLEEP")
                time.sleep(120)
                host.send(ph, marker, limit=20)
                time.sleep(30)
                phone.key("KEYCODE_WAKEUP")
                phone.adb("shell", "wm", "dismiss-keyguard")
                open_chats()
                print(name, "on phone:", seen_on_phone(run, marker))
            elif name == "background":
                phone.key("KEYCODE_HOME")
                time.sleep(120)
                # The script looks 20 s after sending: that wait is in the time.
                host.send(ph, marker, limit=40)
                time.sleep(20)
                open_chats()
                print(name, "on phone:", seen_on_phone(run, marker))
            time.sleep(10)
        time.sleep(20)
    finally:
        host.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
