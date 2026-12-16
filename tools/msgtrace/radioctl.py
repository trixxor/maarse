"""Change a test radio's frequency or role over USB (keeps the other settings).

    python radioctl.py <port> get
    python radioctl.py <port> freq <kHz>
    python radioctl.py <port> role <0 client | 1 repeater>

A radio that is not in use by a host. Also runs on a remote PC (needs pyserial).
"""
import struct
import sys
import time

import serial


def main():
    port, what = sys.argv[1], sys.argv[2]
    s = serial.Serial()
    s.port, s.baudrate, s.timeout = port, 115200, 0.1
    s.dtr, s.rts = True, False  # both together reset an ESP32-S3
    s.open()
    buf = b""

    def send(kind, body=b""):
        s.write(struct.pack("<HB", len(body) + 1, kind) + body)

    def ask(kind, want):
        nonlocal buf
        send(kind)
        end = time.time() + 4
        while time.time() < end:
            buf += s.read(512)
            while len(buf) >= 2:
                n = struct.unpack_from("<H", buf)[0]
                if n == 0 or n > 302:
                    buf = buf[1:]
                    continue
                if len(buf) < 2 + n:
                    break
                frame, buf = buf[2:2 + n], buf[2 + n:]
                if frame[0] == want:
                    return frame[1:]
        sys.exit(f"{port}: no answer")

    radio = ask(0x0B, 0x92)
    if what == "freq":
        send(0x0A, struct.pack("<I", int(sys.argv[3]) * 1000) + radio[4:])
        time.sleep(2)
        radio = ask(0x0B, 0x92)
    elif what == "role":
        send(0x10, bytes([int(sys.argv[3])]))
        time.sleep(2)
    # A radio a host used over USB stays its modem (and forwards nothing) until a command like this one;
    # setting the role or the radio does not end modem mode.
    send(0x21)
    time.sleep(1)
    print(port, "frequency", struct.unpack_from("<I", radio)[0] // 1000, "kHz")
    s.close()


if __name__ == "__main__":
    main()
