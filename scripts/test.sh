#!/bin/bash
# Boot the image in QEMU and wait until the expected behaviour is observed.
# Exit 0 on success, 1 on timeout or early QEMU exit. What is checked:
#   INIT=hello, or INIT=runtime APP=hello: the serial output contains the expected string
#   INIT=runtime APP=tcp-echo: 127.0.0.1:7000 echoes what it receives
#   INIT=fb: serial "fb-demo: drawn", then a QEMU screenshot (build/screenshot.ppm/.png) with the test pattern
#            (use BOOT=uefi: the PVH boot has no framebuffer)
#   INIT=input: after "input-probe: ready", sends key 'a' and a relative mouse move + left click over QMP
#               (scripts/input-send.py) and checks the evdev events on the serial console (docs/INPUT.md)
#   INIT=runtime APP=line-echo: the serial console is a unix socket (build/serial.sock); scripts/serial-chat.py types
#            "hello jade" and "quit" and checks the replies (docs/CONSOLE.md). Serial log: build/logs/*-serial.log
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
failure_log=$log # what to show when the test fails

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

# Sends the test input once the guest has opened the input devices, then succeeds when the expected
# evdev events (codes from linux/input-event-codes.h: KEY_A=30, REL_X=0, REL_Y=1, BTN_LEFT=272) appear.
input_sent=
check_input() {
    if [ -z "$input_sent" ]; then
        grep -qF -- 'input-probe: ready' "$log" || return 1
        "$root/scripts/input-send.py" "$root/build/qmp.sock" || return 1
        input_sent=1
    fi
    local want
    for want in 'dev=i8042_keyboard type=1 code=30 value=1' 'dev=i8042_keyboard type=1 code=30 value=0' \
        'dev=i8042_mouse type=2 code=0 value=5' 'dev=i8042_mouse type=2 code=1 value=3' \
        'dev=i8042_mouse type=1 code=272 value=1' 'dev=i8042_mouse type=1 code=272 value=0'; do
        grep -qF -- "input-probe: event $want" "$log" || return 1
    done
}

# Types into the serial console (once: the guest consumed the input, a retry would wait for output
# that never comes) and succeeds when the app answered. On failure the QEMU is killed, which ends the wait.
line_echo_chat_failed=
check_line_echo() {
    [ -z "$line_echo_chat_failed" ] || return 1
    "$root/scripts/serial-chat.py" "$root/build/serial.sock" "$timeout" \
        'expect:line-echo: stdin is a terminal' 'send:hello jade' 'expect:echo: hello jade' \
        'send:quit' 'expect:line-echo: bye' && return 0
    line_echo_chat_failed=1
    docker kill "$name" >/dev/null 2>&1 || true
    return 1
}

check_serial() { grep -qF -- "$expect" "$log"; }

case "$INIT:$APP" in
runtime:tcp-echo) check=check_tcp_echo what="TCP echo on 127.0.0.1:7000" ;;
runtime:web-api) check=check_web_api what="web-api on 127.0.0.1:8080" ;;
runtime:line-echo)
    check=check_line_echo what="typing into the serial console"
    # The serial console is a socket, so QEMU logs what the guest prints (its own stdout stays empty).
    failure_log=${log%.log}-serial.log
    serial_opts=(-chardev
        "socket,id=ser0,path=/root/jade_os/build/serial.sock,server=on,wait=off,logfile=/root/jade_os/build/logs/${failure_log##*/}"
        -serial chardev:ser0)
    ;;
fb:*) check=check_fb what="screenshot of the fb-demo pattern" ;;
input:*) check=check_input what="input events sent over QMP" ;;
*) check=check_serial what="serial output: $expect" ;;
esac

rm -f "$root/build/serial.sock" "$root/build/qmp.sock" "$root/build/screenshot.ppm" "$root/build/screenshot.png"
docker run --name "$name" "${docker_opts[@]}" "${qemu_docker_opts[@]}" "$dev_image" \
    "${qemu_cmd[@]}" "${serial_opts[@]}" >"$log" 2>&1 </dev/null &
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
        tail -n 20 "$failure_log" >&2
        exit 1
    fi
    sleep 1
done
echo "FAIL: timeout after ${timeout}s" >&2
tail -n 20 "$failure_log" >&2
exit 1
