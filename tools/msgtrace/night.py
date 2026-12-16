"""The overnight run: phases in a loop until a given time, each in its own run
folder, judged, with one line per phase in <out>/summary.txt.

    python tools/msgtrace/night.py <out folder> <stop at HH:MM>

Test bench (this computer's ports and addresses come from the environment):
NIGHT_LOCAL (USB radio), NIGHT_PHONE_RADIO (the radio the phone uses over
Bluetooth, also on USB here), NIGHT_REMOTE_SSH, NIGHT_REMOTE_PORT, NIGHT_SSH_KEY,
NIGHT_PHONE (adb serial), NIGHT_PHONE_ADDR (Må:rse address), NIGHT_BACKBONE.
"""
import datetime
import os
import subprocess
import sys
import time

E = os.environ
LOCAL, BLE, RPORT = E["NIGHT_LOCAL"], E["NIGHT_PHONE_RADIO"], E["NIGHT_REMOTE_PORT"]
SSH = ["ssh", "-i", E["NIGHT_SSH_KEY"], "-o", "BatchMode=yes", E["NIGHT_REMOTE_SSH"]]
PHONE = E["NIGHT_PHONE"]
ADDR, BACKBONE = E["NIGHT_PHONE_ADDR"], E["NIGHT_BACKBONE"]
TEST, NORMAL = "868100", "869525"
PY = [sys.executable, "-u"]
OUT, STOP = sys.argv[1], sys.argv[2]


def note(text):
    line = f"{datetime.datetime.now():%H:%M:%S} {text}"
    print(line, flush=True)
    with open(os.path.join(OUT, "summary.txt"), "a", encoding="utf-8") as f:
        f.write(line + "\n")


def run(cmd, timeout, env=None):
    """Runs a command; on timeout ends it and what it started."""
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=dict(E, **(env or {})))
    try:
        out = p.communicate(timeout=timeout)[0]
        return p.returncode, out.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], capture_output=True)
        p.communicate()
        return -1, "timed out"


def adb(*args):
    return run(["adb", "-s", PHONE, *args], 60)[1]


def radios(local, ble, remote):
    for port, khz in ((LOCAL, local), (BLE, ble)):
        for _ in range(3):
            code, out = run(PY + ["tools/msgtrace/radioctl.py", port, "freq", khz], 40)
            if code == 0:
                break
            time.sleep(20)
        if code != 0:
            note(f"radio {port}: could not set {khz}: {out.strip()[-120:]}")
    code, out = run(SSH + [f"python radioctl.py {RPORT} freq {remote}"], 60)
    if code != 0:
        note(f"remote radio: could not set {remote}: {out.strip()[-120:]}")


def remote_cleanup():
    """Hosts of earlier phases that are still running on the other computer."""
    import base64
    script = ("Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'maarse-host.exe' -and $_.CommandLine -like "
              "'*msgtrace-*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }")
    run(SSH + ["powershell -NoProfile -EncodedCommand " + base64.b64encode(script.encode("utf-16-le")).decode()], 60)


def phase(name, cycle, args, timeout, env=None):
    folder = f"{OUT}/{cycle:02d}-{name}"
    args = [folder if a == "{}" else a for a in args]
    code, out = run(PY + args, timeout, env)
    with open(os.path.join(OUT, f"{cycle:02d}-{name}.log"), "w", encoding="utf-8") as f:
        f.write(out)
    jcode, verdict = run(PY + ["tools/msgtrace/judge.py", folder], 60)
    lines = verdict.strip().splitlines()
    total = lines[-1] if lines else "no verdict"
    note(f"{cycle:02d} {name}: exit {code}; {total}")
    for line in lines[:-1][:12]:
        note(f"      {line}")


def phone_ready():
    run(["adb", "connect", PHONE], 30)
    if "isKeyguardShowing=true" in adb("shell", "dumpsys", "window"):
        note("phone is locked or unreachable: phone phases skipped")
        return False
    return True


def main():
    os.makedirs(OUT, exist_ok=True)
    now = datetime.datetime.now()
    h, m = map(int, STOP.split(":"))
    stop = now.replace(hour=h, minute=m, second=0)
    if stop <= now:
        stop += datetime.timedelta(days=1)
    note(f"night run until {stop:%d.%m %H:%M}")
    two_pc = {"MSGTRACE_SSH": f"-i {E['NIGHT_SSH_KEY']} -o BatchMode=yes {E['NIGHT_REMOTE_SSH']}"}
    relay = {"MSGTRACE_RELAY_SSH": f"ssh -i {E['NIGHT_SSH_KEY']} -o BatchMode=yes {E['NIGHT_REMOTE_SSH']}", "MSGTRACE_RELAY_PORT": RPORT}
    phone = {"MSGTRACE_PHONE": PHONE, "PYTHONIOENCODING": "utf-8"}
    cycle = 0
    while datetime.datetime.now() < stop:
        cycle += 1
        try:
            # Radios and computers only: the phone's app lets go of its radio.
            adb("shell", "am", "force-stop", "com.nullkit.dk.maarse")
            remote_cleanup()
            radios(TEST, TEST, TEST)
            phase("lora", cycle, ["tools/msgtrace/scenarios_night.py", "{}", "lora", LOCAL, RPORT], 2400, two_pc)
            remote_cleanup()
            phase("tcp", cycle, ["tools/msgtrace/scenarios_night.py", "{}", "tcp", LOCAL, RPORT], 2400, two_pc)
            remote_cleanup()
            phase("repeater", cycle, ["tools/msgtrace/scenarios_relay.py", "{}", LOCAL, BLE], 700, relay)
            phase("full-outbox", cycle, ["tools/msgtrace/scenarios_full.py", "{}", LOCAL, BLE], 400)
            # The phone: over the internet, then over its radio.
            radios(NORMAL, NORMAL, NORMAL)
            adb("shell", "monkey", "-p", "com.nullkit.dk.maarse", "-c", "android.intent.category.LAUNCHER", "1")
            time.sleep(30)
            if phone_ready():
                phase("phone-net", cycle, ["tools/msgtrace/scenarios_phone.py", "{}", BACKBONE, ADDR,
                                           "hello", "foreground", "background", "from_phone", "host_off", "wifi_off"], 1500, phone)
                adb("shell", "svc", "wifi", "enable")
                run(["adb", "connect", PHONE], 30)
                if phone_ready():
                    phase("phone-radio", cycle, ["tools/msgtrace/scenarios_phone_radio.py", "{}", LOCAL, ADDR], 700, phone)
                    adb("shell", "svc", "wifi", "enable")
        except Exception as e:  # one broken phase must not end the night
            note(f"cycle {cycle}: {type(e).__name__}: {e}")
            time.sleep(60)
    radios(NORMAL, NORMAL, NORMAL)
    remote_cleanup()
    note("night run finished")


if __name__ == "__main__":
    main()
