"""Flashes a Må:rse UF2 onto an nRF52840 board without pressing reset.

Usage: python scripts/flash-nrf.py <COM port> <file.uf2>

Opens the port at 1200 baud and closes it again ("1200 baud touch"), so
the firmware restarts into the UF2 bootloader. Then the USB drive (the one
with INFO_UF2.TXT) is found, and the file is copied over.

Firmware with slots A and B starts at 0x1000 (boot guard in front) and replaces
the SoftDevice; it needs UF2 bootloader 0.4.1 or newer. This is also how a board
switches to it the first time. An older Må:rse image (0x26000/0x27000) cannot run
on a board that has switched, and is refused there. Only works if the board
already runs Må:rse firmware with 1200 baud touch; otherwise press reset twice
and run the script again (it waits for the drive).
"""
import os, re, shutil, string, sys, time

import serial


def uf2_drives():
    if os.name == "nt":
        roots = [f"{d}:\\" for d in string.ascii_uppercase]
    else:
        roots = [os.path.join(b, n) for b in ("/media/" + os.environ.get("USER", ""), "/run/media/" + os.environ.get("USER", ""), "/Volumes")
                 if os.path.isdir(b) for n in os.listdir(b)]
    return [r for r in roots if os.path.isfile(os.path.join(r, "INFO_UF2.TXT"))]


def refusal(uf2_bytes, info):
    """Why this file must not go onto the board that says `info`, or None."""
    start = min(int.from_bytes(uf2_bytes[o + 12:o + 16], "little") for o in range(0, len(uf2_bytes), 512))
    boot = re.search(r"UF2 Bootloader\s+v?(\d+)\.(\d+)\.(\d+)", info)
    if start == 0x1000:
        if boot and tuple(map(int, boot.groups())) < (0, 4, 1):
            return "this firmware needs UF2 bootloader 0.4.1 or newer; the board has " + ".".join(boot.groups())
    elif start in (0x26000, 0x27000) and re.search(r"SoftDevice:\s*not found", info, re.I):
        return "this is a firmware from before slots A and B; the board has no SoftDevice any more, so it would not start"
    return None


def main():
    if len(sys.argv) != 3:
        print(__doc__)
        return 1
    port, uf2 = sys.argv[1], sys.argv[2]
    before = set(uf2_drives())
    if not before:
        try:
            s = serial.Serial(port, 1200)
            time.sleep(0.1)
            s.dtr = False
            s.close()
            print(f"1200 baud touch sent to {port}; waiting for the bootloader drive ...")
        except serial.SerialException as e:
            print(f"Could not open {port} ({e}). Press reset twice; waiting for the drive ...")
    for _ in range(300):
        drives = uf2_drives()
        if drives:
            break
        time.sleep(0.1)
    else:
        print("Found no UF2 drive after 30 s.")
        return 1
    drive = drives[0]
    text = open(os.path.join(drive, "INFO_UF2.TXT"), errors="replace").read()
    info = text.strip().splitlines()
    print(f"Drive {drive}: " + " | ".join(info))
    with open(uf2, "rb") as f:
        why = refusal(f.read(), text)
    if why:
        print(f"Not copied: {why}. The board stays in the bootloader; press reset once to leave it.")
        return 1
    print(f"Copying {uf2} ...")
    try:
        shutil.copyfile(uf2, os.path.join(drive, os.path.basename(uf2)))
    except OSError:
        pass  # The board restarts as soon as the file is written; that can give an error at the end.
    print("Done. USB comes back after about a minute (the first start hangs and the watchdog restarts the board).\n"
          "If it has not after two minutes, or the firmware is older than the watchdog, press reset once.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
