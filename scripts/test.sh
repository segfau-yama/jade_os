#!/bin/bash
# Boot the image in QEMU and wait until the expected behaviour is observed.
# Exit 0 on success, 1 on timeout or early QEMU exit. What is checked:
#   INIT=hello, or INIT=runtime APP=hello: the serial output contains the expected string
#   INIT=runtime APP=tcp-echo: 127.0.0.1:7000 echoes what it receives
#   INIT=fb: serial "fb-demo: drawn", then a QEMU screenshot (build/screenshot.ppm/.png) with the test pattern
#            (use BOOT=uefi: the PVH boot has no framebuffer)
#   INIT=runtime APP=web-api:  GET /health, GET /time, POST /echo on 127.0.0.1:8080
# Usage: test.sh [expected-string [timeout-seconds]]
# Env:   EXPECT, TIMEOUT (defaults: per-INIT string and timeout). Log: build/logs/.
set -euo pipefail

source "$(dirname "$0")/lib.sh"
require_docker

expect=${1:-${EXPECT:-$default_expect}}
timeout=${2:-${TIMEOUT:-$default_timeout}}
mkdir -p "$root/build/logs"
log=$root/build/logs/test-$(date +%Y%m%d-%H%M%S).log
name=jade-os-test-$$

# Succeeds when the guest answers on 127.0.0.1:7000 with exactly what was sent.
check_tcp_echo() (
    msg=jade-echo-$RANDOM
    exec 3<>/dev/tcp/127.0.0.1/7000 || exit 1
    printf '%s\n' "$msg" >&3
    read -r -t 10 reply <&3 || reply=
    [ "$reply" = "$msg" ]
)

# Succeeds when all three web-api endpoints answer as specified.
check_web_api() {
    local url=http://127.0.0.1:8080 msg=jade-body-$RANDOM
    [ "$(curl -sf -m 10 "$url/health")" = ok ] &&
        curl -sf -m 10 "$url/time" | grep -Eq '^\{.*"seconds":[0-9]+.*\}$' &&
        [ "$(curl -sf -m 10 --data-binary "$msg" "$url/echo")" = "$msg" ]
}

# Succeeds when fb-demo reported drawing and the QEMU screenshot shows the pattern.
check_fb() {
    check_serial &&
        "$root/scripts/fb-check.py" "$root/build/qmp.sock" /root/jade_os/build/screenshot.ppm \
            "$root/build/screenshot.ppm"
}

check_serial() { grep -qF -- "$expect" "$log"; }

case "$INIT:$APP" in
runtime:tcp-echo) check=check_tcp_echo what="TCP echo on 127.0.0.1:7000" ;;
runtime:web-api) check=check_web_api what="web-api on 127.0.0.1:8080" ;;
fb:*) check=check_fb what="screenshot of the fb-demo pattern" ;;
*) check=check_serial what="serial output: $expect" ;;
esac

rm -f "$root/build/qmp.sock" "$root/build/screenshot.ppm" "$root/build/screenshot.png"
docker run --name "$name" "${docker_opts[@]}" "${qemu_docker_opts[@]}" "$dev_image" \
    "${qemu_cmd[@]}" >"$log" 2>&1 </dev/null &
trap 'docker kill "$name" >/dev/null 2>&1 || true; wait 2>/dev/null || true' EXIT

echo "waiting up to ${timeout}s for: $what (log: $log)"
deadline=$((SECONDS + timeout))
while [ "$SECONDS" -lt "$deadline" ]; do
    if "$check" 2>/dev/null; then
        echo "PASS"
        exit 0
    fi
    if ! kill -0 $! 2>/dev/null; then
        echo "FAIL: QEMU exited before the expected output appeared" >&2
        tail -n 20 "$log" >&2
        exit 1
    fi
    sleep 1
done
echo "FAIL: timeout after ${timeout}s" >&2
tail -n 20 "$log" >&2
exit 1
