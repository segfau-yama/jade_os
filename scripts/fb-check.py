#!/usr/bin/env python3
"""Take a QEMU screenshot over QMP and check the INIT=fb test pattern (image/fb-demo).

Usage: fb-check.py <qmp-socket> <container-path-of-ppm> <host-path-of-ppm>
The PPM is written by QEMU (inside the container), so the two paths name the same file.
Exit 0 and print PASS when left half is red, right half is blue and the center is white.
Also writes <host-path>.png when PIL is installed.
"""
import json
import socket
import sys

RED, BLUE, WHITE = (255, 0, 0), (0, 0, 255), (255, 255, 255)


def screendump(sock_path, container_path):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(10)
    s.connect(sock_path)
    f = s.makefile("rw")
    f.readline()  # greeting
    for cmd in ({"execute": "qmp_capabilities"},
                {"execute": "screendump", "arguments": {"filename": container_path}}):
        f.write(json.dumps(cmd) + "\n")
        f.flush()
        reply = json.loads(f.readline())
        if "error" in reply:
            raise RuntimeError(reply["error"]["desc"])


def read_ppm(path):
    with open(path, "rb") as f:
        data = f.read()
    magic, w, h, maxval, rest = data.split(maxsplit=4)
    if magic != b"P6" or maxval != b"255":
        raise ValueError("not a P6 PPM")
    return int(w), int(h), rest


def main():
    sock_path, container_path, host_path = sys.argv[1:4]
    screendump(sock_path, container_path)
    w, h, px = read_ppm(host_path)

    def at(x, y):
        i = (y * w + x) * 3
        return tuple(px[i:i + 3])

    checks = [("left-top", w // 8, h // 8, RED), ("left-bottom", w // 8, h - h // 8, RED),
              ("right-top", w - w // 8, h // 8, BLUE), ("right-bottom", w - w // 8, h - h // 8, BLUE),
              ("center", w // 2, h // 2, WHITE)]
    bad = [f"{n}({x},{y}) {at(x, y)} != {c}" for n, x, y, c in checks if at(x, y) != c]
    try:
        from PIL import Image
        Image.frombytes("RGB", (w, h), px).save(host_path.removesuffix(".ppm") + ".png", optimize=True)
    except ImportError:
        pass
    if bad:
        print(f"FAIL {w}x{h}: " + "; ".join(bad))
        return 1
    print(f"PASS {w}x{h}: left red, right blue, center white")
    return 0


if __name__ == "__main__":
    sys.exit(main())
