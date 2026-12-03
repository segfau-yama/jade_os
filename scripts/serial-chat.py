#!/usr/bin/env python3
"""Talk to the guest serial console over a QEMU unix socket chardev (INIT=runtime APP=line-echo|shell).

Usage: serial-chat.py <socket> <timeout-seconds> <step>...
A step is one of
  expect:TEXT  wait until the guest has printed TEXT
  send:TEXT    type TEXT and Enter (a terminal sends CR, which the guest tty turns into LF)
  ctrl:X       type Ctrl-X (one letter, e.g. ctrl:c sends 0x03), without Enter
  absent:TEXT  fail if the guest prints TEXT within QUIET_SECONDS (checks that nothing answers)
All steps are validated before connecting. Exit 0 when every step succeeded, 1 when a step failed,
2 for a bad step, 3 when the socket cannot be reached within CONNECT_SECONDS (the caller may retry:
QEMU may not have created it yet, or may be gone).
"""
import socket
import sys
import time

CONNECT_SECONDS = 2.0
QUIET_SECONDS = 3.0
ACTIONS = ("send", "ctrl", "expect", "absent")


def parse_steps(raw):
    """Returns [(action, text)], or None (after reporting) when a step is malformed."""
    steps = [tuple(step.partition(":")[::2]) for step in raw]
    for step, (action, text) in zip(raw, steps):
        if action not in ACTIONS:
            print(f"serial-chat: unknown step {step!r}", file=sys.stderr)
            return None
        if action == "ctrl" and not (len(text) == 1 and text.isascii() and text.isalpha()):
            print(f"serial-chat: ctrl needs one letter: {step!r}", file=sys.stderr)
            return None
    return steps


def connect(path):
    """Connects to the socket, retrying for a short while; None if that fails."""
    until = time.monotonic() + CONNECT_SECONDS
    while True:
        s = socket.socket(socket.AF_UNIX)
        try:
            s.connect(path)
            return s
        except OSError:
            s.close()
            if time.monotonic() >= until:
                return None
            time.sleep(0.2)


def read_until(s, received, needle, until):
    """Reads while `needle` is missing from `received`. Returns the data read, `needle` in it or not."""
    while needle not in received:
        remaining = until - time.monotonic()
        if remaining <= 0:
            return received
        s.settimeout(remaining)
        try:
            chunk = s.recv(4096)
        except socket.timeout:
            return received
        if not chunk:
            return received
        received = received + chunk
    return received


def expect(s, received, text, deadline):
    """Returns the data after the first `text`, or None if it did not show up."""
    needle = text.encode()
    received = read_until(s, received, needle, deadline)
    return received.split(needle, 1)[1] if needle in received else None


def absent(s, received, text, deadline):
    """Returns the data read, or None if `text` showed up."""
    needle = text.encode()
    received = read_until(s, received, needle, min(deadline, time.monotonic() + QUIET_SECONDS))
    return None if needle in received else received


def run(s, steps, deadline):
    received = b""
    for number, (action, text) in enumerate(steps, 1):
        where = f"step {number}/{len(steps)} {action}:{text!r}"
        if action == "send":
            s.sendall(text.encode() + b"\r")
        elif action == "ctrl":
            s.sendall(bytes([ord(text.lower()) & 0x1F]))
        elif action == "expect":
            received = expect(s, received, text, deadline)
            if received is None:
                print(f"serial-chat: {where}: not seen", file=sys.stderr)
                return 1
        else:
            received = absent(s, received, text, deadline)
            if received is None:
                print(f"serial-chat: {where}: unexpectedly seen", file=sys.stderr)
                return 1
    return 0


def main():
    path, timeout, raw = sys.argv[1], float(sys.argv[2]), sys.argv[3:]
    steps = parse_steps(raw)
    if steps is None:
        return 2
    deadline = time.monotonic() + timeout
    s = connect(path)
    if s is None:
        print(f"serial-chat: cannot connect to {path}", file=sys.stderr)
        return 3
    with s:
        return run(s, steps, deadline)


if __name__ == "__main__":
    sys.exit(main())
