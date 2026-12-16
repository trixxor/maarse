"""Files between a host here and one on the other computer (see
scenarios_two_pc.py): every file arrives byte for byte, or the sender is told.

    python tools/msgtrace/scenarios_files.py <run folder> <tcp|lora> <local port> <remote port>
"""
import hashlib
import os
import struct
import sys
import time

from lab import Host
from scenarios_lora import EXE
from scenarios_two_pc import HUB, RemoteHost
from lab import Run

SIZES = {"tcp": [1_000, 200_000, 900_000], "lora": [1_000, 4_000, 8_000, 20_000]}


def send_file(run, src, dst, data, req, limit):
    start = time.time()
    mark = len(dst.frames)
    src.command(0x06, struct.pack("<H", req) + dst.addr + struct.pack("<I", len(data)) + bytes([10]) + b"image/webp" + b"test.webp")
    for off in range(0, len(data), 240):
        src.command(0x07, struct.pack("<H", req) + struct.pack("<I", off) + data[off:off + 240])
    src.command(0x08, struct.pack("<H", req))
    head = struct.pack("<H", req)
    f = src.wait(lambda f: f[0] in (0x8D, 0x8F) and f[1:3] == head, 60)
    if f is None:
        return "no answer to the send"
    if f[0] == 0x8F:
        return "refused: " + f[4:].decode("utf-8", "replace")
    fid = f[3:11]
    done = dst.wait(lambda f: f[0] == 0x8C and f[1:9] == fid, limit, mark)
    told = src.wait(lambda f: f[0] == 0x8C and f[1:9] == fid, 30)
    said = "sender told nothing" if told is None else f"sender status {told[9]} {told[11:].decode('utf-8', 'replace')}"
    if done is None or done[9] != 1:
        return f"NOT RECEIVED after {limit} s; {said}"
    parts = sorted((f for f in dst.frames if f[0] == 0x8A and f[1:9] == fid), key=lambda f: struct.unpack("<I", f[9:13])[0])
    got = b"".join(f[13:] for f in parts)
    ok = hashlib.sha256(got).digest() == hashlib.sha256(data).digest()
    return f"{'intact' if ok else 'DAMAGED'} in {time.time() - start:.1f} s; {said}"


def main():
    folder, mode, local_port, remote_port = sys.argv[1:5]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    net = mode == "tcp"
    hub = Host(run, "hub", exe, 8600, ["--listen", HUB, "--public-addr", HUB, "--dht-allow-private", HUB]) if net else None
    args = lambda port: ["--listen", "off"] + (["--peer", HUB] if net else ["--serial", port])
    a = Host(run, "a", exe, 8611, args(local_port))
    b = RemoteHost(run, "b", 8622, args(remote_port))
    try:
        if hub:
            hub.start()
        a.start()
        b.start()
        end = time.time() + 120
        while time.time() < end and not (a.heard(b, 5) and b.heard(a, 5)):
            a.announce()
            b.announce()
            time.sleep(5)
        time.sleep(10)
        req = 100
        for size in SIZES[mode]:
            for src, dst in ((a, b), (b, a)):
                req += 1
                result = send_file(run, src, dst, os.urandom(size), req, 400)
                print(f"{size:>7} B {src.name}->{dst.name}: {result}", flush=True)
                run.log(node="rig", ev="file", size=size, src=src.name, result=result)
                time.sleep(10)
    finally:
        a.stop()
        b.stop()
        if hub:
            hub.stop()


if __name__ == "__main__":
    main()
