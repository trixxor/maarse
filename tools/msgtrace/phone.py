"""The test phone over adb: screen text, taps and typing.

MSGTRACE_PHONE is the adb serial (for Wi-Fi: host:port).
"""
import os
import re
import subprocess
import time

SERIAL = os.environ.get("MSGTRACE_PHONE", "")


def adb(*args, binary=False, timeout=60):
    cmd = ["adb"] + (["-s", SERIAL] if SERIAL else []) + list(args)
    r = subprocess.run(cmd, capture_output=True, timeout=timeout, env=dict(os.environ, MSYS_NO_PATHCONV="1"))
    return r.stdout if binary else r.stdout.decode("utf-8", "replace")


def screen():
    """[(text or description, x, y)] of what is on the screen, centres."""
    adb("shell", "uiautomator", "dump", "/sdcard/ui.xml")
    xml = adb("exec-out", "cat", "/sdcard/ui.xml")
    out = []
    for node in re.finditer(r"<node [^>]*>", xml):
        n = node.group(0)
        box = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', n)
        x1, y1, x2, y2 = map(int, box.groups())
        for key in ("text", "content-desc"):
            m = re.search(key + r'="([^"]+)"', n)
            if m:
                out.append((m.group(1), (x1 + x2) // 2, (y1 + y2) // 2))
    return out


def find(text, items=None):
    return next((i for i in (items or screen()) if text in i[0]), None)


def tap(x, y):
    adb("shell", "input", "tap", str(x), str(y))
    time.sleep(1.5)


def type_text(text):
    adb("shell", "input", "text", text.replace(" ", "%s"))
    time.sleep(1)


def key(name):
    adb("shell", "input", "keyevent", name)
    time.sleep(1)


def app():
    adb("shell", "monkey", "-p", "com.nullkit.dk.maarse", "-c", "android.intent.category.LAUNCHER", "1")
    time.sleep(2.5)


def shot(path):
    with open(path, "wb") as f:
        f.write(adb("exec-out", "screencap", "-p", binary=True))
