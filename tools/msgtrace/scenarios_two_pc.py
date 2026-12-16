"""Messages between a host on this computer and a host on another one, reached
over SSH: over a backbone here (tcp), over LoRa (lora), and with both at once
(both: every message must still be shown once).

    python tools/msgtrace/scenarios_two_pc.py <run folder> <tcp|lora|both> <local port> <remote port>

Environment: MSGTRACE_SSH="-i <key> -o BatchMode=yes user@host". The other
computer needs maarse-lab\\maarse-host.exe in the user's home folder.
"""
import base64
import os
import shlex
import shutil
import subprocess
import sys
import time

import websocket

from lab import Host, Run
from scenarios_lora import EXE

HUB = "127.0.0.1:4600"


class RemoteHost(Host):
    """The same host, started on the other computer. Its web port and our
    backbone port are carried over the SSH connection."""

    def __init__(self, run, name, http, args):
        super().__init__(run, name, "maarse-host", http, args)
        self.ssh = shlex.split(os.environ["MSGTRACE_SSH"])
        self.remote = "maarse-lab\\msgtrace-" + os.path.basename(run.folder)

    def start(self):
        os.makedirs(self.data, exist_ok=True)
        cmd = f"maarse-lab\\maarse-host.exe --no-browser --no-observe --no-lan-announce --data {self.remote} --http 127.0.0.1:{self.http} " + " ".join(self.args)
        log = open(os.path.join(self.data, "host.log"), "a", encoding="utf-8")
        tunnel = ["-L", f"{self.http}:127.0.0.1:{self.http}", "-R", "4600:127.0.0.1:4600"]
        self.proc = subprocess.Popen(["ssh", *tunnel, *self.ssh, cmd], stdout=log, stderr=subprocess.STDOUT)
        self.run.log(node=self.name, ev="start")
        origin = f"http://127.0.0.1:{self.http}"
        for _ in range(100):
            if self.proc.poll() is not None:
                raise RuntimeError(f"{self.name} stopped at start, see {self.data}/host.log")
            try:
                self.ws = websocket.create_connection(f"ws://127.0.0.1:{self.http}/ws", origin=origin, timeout=1)
                break
            except (OSError, websocket.WebSocketException):
                time.sleep(0.3)
        else:
            raise RuntimeError(f"{self.name}: no web socket")
        self._start_reader()
        self.info()
        return self

    def stop(self):
        if self.proc is None:
            return
        super().stop()
        self.kill_remote()

    def kill_remote(self):
        """Closing the SSH connection does not stop the program there."""
        script = ("Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'maarse-host.exe' -and "
                  f"$_.CommandLine -like '*{self.remote} *' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}")
        encoded = base64.b64encode(script.encode("utf-16-le")).decode()
        subprocess.run(["ssh", *self.ssh, f"powershell -NoProfile -EncodedCommand {encoded}"], capture_output=True, timeout=60)
        time.sleep(2)

    def fetch(self):
        """Its journal, next to ours, for the judge."""
        src = self.ssh[-1] + ":" + self.remote.replace("\\", "/") + "/traffic.jsonl"
        subprocess.run(["scp", *self.ssh[:-1], src, self.data], capture_output=True, timeout=120)


def main():
    folder, mode, local_port, remote_port = sys.argv[1:5]
    run = Run(folder)
    exe = os.path.join("target/debug", "maarse-host" + EXE)
    radio = mode in ("lora", "both")
    net = mode in ("tcp", "both")
    hub = Host(run, "hub", exe, 8600, ["--listen", HUB, "--public-addr", HUB, "--dht-allow-private", HUB]) if net else None
    local = ["--listen", "off"] + (["--peer", HUB] if net else []) + (["--serial", local_port] if radio else [])
    remote = ["--listen", "off"] + (["--peer", HUB] if net else []) + (["--serial", remote_port] if radio else [])
    a = Host(run, "a", exe, 8611, local)
    b = RemoteHost(run, "b", 8622, remote)
    tag = time.strftime("%H%M%S")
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
        for n in range(10):
            a.send(b, f"{tag}-{mode}-ab-{n}", limit=60)
            time.sleep(6)
            b.send(a, f"{tag}-{mode}-ba-{n}", limit=60)
            time.sleep(6)
        time.sleep(45)
    finally:
        a.stop()
        b.stop()
        b.fetch()
        if hub:
            hub.stop()
    print(f"done: python tools/msgtrace/judge.py {folder}")


if __name__ == "__main__":
    main()
