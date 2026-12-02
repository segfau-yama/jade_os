#!/usr/bin/env python3
"""Send test input to QEMU over QMP (input-send-event) for INIT=input (image/input-probe).

Usage: input-send.py <qmp-socket>
Sends: key 'a' press and release, relative mouse motion (+5,+3) with a left click.
Exit 0 when QEMU accepted every command.
"""
import json
import socket
import sys


def key(qcode, down):
    return {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": qcode}}}


def rel(axis, value):
    return {"type": "rel", "data": {"axis": axis, "value": value}}


def btn(button, down):
    return {"type": "btn", "data": {"down": down, "button": button}}


EVENT_BATCHES = [
    [key("a", True)],
    [key("a", False)],
    [rel("x", 5), rel("y", 3)],
    [btn("left", True)],
    [btn("left", False)],
]


def main():
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(10)
    s.connect(sys.argv[1])
    f = s.makefile("rw")
    f.readline()  # greeting
    cmds = [{"execute": "qmp_capabilities"}]
    cmds += [{"execute": "input-send-event", "arguments": {"events": b}} for b in EVENT_BATCHES]
    for cmd in cmds:
        f.write(json.dumps(cmd) + "\n")
        f.flush()
        reply = json.loads(f.readline())
        if "error" in reply:
            print(f"input-send: {cmd['execute']}: {reply['error']['desc']}", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
