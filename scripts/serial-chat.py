#!/usr/bin/env python3
"""Talk to the guest serial console over a QEMU unix socket chardev (INIT=runtime APP=line-echo).

Usage: serial-chat.py <socket> <timeout-seconds> <step>...
A step is `expect:TEXT` (wait until the guest has printed TEXT) or `send:TEXT` (type TEXT and
Enter; a terminal sends CR, which the guest tty turns into LF). Exit 0 when every step succeeded.
"""
import socket
import sys
import time


def connect(path, deadline):
    """Connects as soon as QEMU has created the socket (output before that is lost)."""
    while time.monotonic() < deadline:
        s = socket.socket(socket.AF_UNIX)
        try:
            s.connect(path)
            return s
        except OSError:
            s.close()
            time.sleep(0.2)
    return None


def expect(s, received, text, deadline):
    """Reads until `text` appears in `received`; returns the data after the match, or None."""
    needle = text.encode()
    while needle not in received:
        s.settimeout(max(deadline - time.monotonic(), 0.1))
        try:
            chunk = s.recv(4096)
        except socket.timeout:
            return None
        if not chunk or time.monotonic() > deadline:
            return None
        received += chunk
    return received.split(needle, 1)[1]


def main():
    path, timeout, steps = sys.argv[1], float(sys.argv[2]), sys.argv[3:]
    deadline = time.monotonic() + timeout
    s = connect(path, deadline)
    if s is None:
        print(f"serial-chat: cannot connect to {path}", file=sys.stderr)
        return 1
    received = b""
    for step in steps:
        action, _, text = step.partition(":")
        if action == "send":
            s.sendall(text.encode() + b"\r")
        elif action == "expect":
            received = expect(s, received, text, deadline)
            if received is None:
                print(f"serial-chat: did not see {text!r}", file=sys.stderr)
                return 1
        else:
            print(f"serial-chat: unknown step {step!r}", file=sys.stderr)
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
