"""Runs a fast update through a maarse-host and follows the job.

A host opens one USB radio itself (--serial). For a second USB radio on the same PC, `bridge`
serves it on TCP and the host takes it with --modem-tcp:

  python fastota_run.py bridge COM7 7777
  maarse-host --data <dir> --http 127.0.0.1:18080 --listen 127.0.0.1:18081 --serial COM6 \
      --modem-tcp 127.0.0.1:7777 --no-browser --no-lan-announce --no-observe

  python fastota_run.py list
  python fastota_run.py upload <file.manifest> <file.bin>
  python fastota_run.py update <sender id> <target id> [profile] [dbm]
"""
import json, socket, sys, threading, time, urllib.request

API = "http://127.0.0.1:18080/api/firmware"


def bridge(port, tcp):
    import serial
    s = serial.Serial()
    s.port, s.baudrate, s.timeout = port, 115200, 0.005
    s.dtr, s.rts = True, False
    server = socket.create_server(("127.0.0.1", tcp))
    while True:
        c, _ = server.accept()
        if not s.is_open:
            try:
                s.open()
            except serial.SerialException:
                # Not back yet: the host connects again in a few seconds.
                c.close()
                continue
        alive = [True]

        def down():
            try:
                while data := c.recv(4096):
                    s.write(data)
            except Exception as e:
                print("bridge write:", e)
            alive[0] = False

        threading.Thread(target=down, daemon=True).start()
        try:
            while alive[0]:
                data = s.read(max(1, s.in_waiting))
                if data:
                    c.sendall(data)
        except Exception as e:
            # The radio restarted: open the port again at the next connection.
            print("bridge read:", e)
            s.close()
        c.close()


def call(path="", body=None):
    req = urllib.request.Request(API + path, data=body, method="GET" if body is None else "POST")
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        return json.load(e)


cmd = sys.argv[1]
if cmd == "bridge":
    bridge(sys.argv[2], int(sys.argv[3]))
elif cmd == "list":
    for d in call()["devices"]:
        print(d)
elif cmd == "upload":
    for path in sys.argv[2:4]:
        name = "a.manifest" if path.endswith(".manifest") else "a.bin"
        print(call("/upload?name=" + name, open(path, "rb").read()).get("message"))
elif cmd == "update":
    body = {"sender": int(sys.argv[2]), "id": int(sys.argv[3]), "source": "local",
            "profile": int(sys.argv[4]) if len(sys.argv) > 4 else 0,
            "dbm": int(sys.argv[5]) if len(sys.argv) > 5 else 2}
    print(call("/fast", json.dumps(body).encode()).get("message"))
    t0, last = time.time(), None
    while True:
        job = call()["job"] or {}
        seen = (job.get("state"), job.get("text"), job.get("sent"))
        if seen != last:
            print(f"{time.time() - t0:6.1f}s {seen[0]} {seen[2]}/{job.get('total')} {seen[1]}", flush=True)
            last = seen
        if job.get("state") != "running":
            break
        time.sleep(0.3)
