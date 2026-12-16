"""Messages between the phone (its radio over Bluetooth) and a test host on this
computer with a USB radio and no internet link. The phone's Wi-Fi is off while the
messages are sent, so they can only travel over LoRa.

    python tools/msgtrace/scenarios_phone_radio.py <run folder> <radio port> <phone address>

The phone must be unlocked. A script on the phone turns Wi-Fi off, types and sends
a message, and turns Wi-Fi on again.
"""
import os
import sys
import time

import phone
from lab import Host, Run
from scenarios_lora import EXE
from scenarios_phone import Target, open_chat, open_chats, seen_on_phone, unlocked


def main():
    folder, port, addr = sys.argv[1:4]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    host = Host(run, "t", exe, 8632, ["--listen", "off", "--serial", port])
    ph = Target(addr)
    tag = time.strftime("%H%M%S")
    if not unlocked():
        raise RuntimeError("the phone is locked: unlock it and run again")
    host.start()
    try:
        heard = False
        open_chats()
        phone.tap(951, 2170)  # the Mesh tab, which has "Announce now"
        for _ in range(6):
            host.announce()
            button = phone.find("Announce now")
            if button:
                phone.tap(button[1], button[2])
            if host.heard(ph, 12):
                heard = True
                break
        phone.tap(126, 2135)  # back to the chats
        print("computer hears the phone over its radio:", heard)
        time.sleep(5)
        open_chats()
        host.send(ph, f"{tag}-first", limit=60)
        print("first message on phone:", seen_on_phone(run, f"{tag}-first", 60))
        if not open_chat(tag):
            raise RuntimeError("no chat to answer in")
        box = phone.find("Message") or ("", 296, 2157)
        phone.tap(box[1], box[2])
        phone.type_text("x")
        send = next(i for i in phone.screen() if i[0] == "Send")
        phone.key("KEYCODE_DEL")
        away = f"{tag}-from-phone-offline"
        script = (f"svc wifi disable; sleep 10; input tap 540 40; sleep 15; input text {away}; sleep 2; "
                  f"input tap {send[1]} {send[2]}; sleep 20; input tap 540 40; sleep 25; input tap 540 40; "
                  "sleep 20; svc wifi enable")
        phone.adb("shell", f"nohup sh -c '{script}' >/dev/null 2>&1 &")
        run.log(node="rig", ev="wifi", state="off")
        got = host.wait(lambda f: f[0] == 0x83 and f[18:] == away.encode(), 70) is not None
        print("phone -> computer with Wi-Fi off:", got)
        run.log(node="rig", ev="from_phone", got=got)
        # The script can only look when the phone is back on adb, about 80 s later.
        host.send(ph, f"{tag}-to-phone-offline", limit=100)
        time.sleep(45)
        phone.adb("connect", phone.SERIAL)
        time.sleep(12)
        phone.adb("connect", phone.SERIAL)
        print("computer -> phone with Wi-Fi off, on phone:", seen_on_phone(run, f"{tag}-to-phone-offline", 30))
        for t, _, _ in phone.screen():
            print("  screen:", t[:90])
    finally:
        host.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
