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
#            "hello jade" and "quit" and checks the replies (docs/CONSOLE.md). Serial log: build/logs/*-serial.log,
#            serial-chat's error output: build/logs/*-chat.log
#   INIT=runtime APP=shell: the same socket; types apps, hello, line-echo (with Ctrl-C), spin (Ctrl-C), Ctrl-C at the prompt and an unknown
#            name into the shell (docs/SHELL.md)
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
serial_sock=$root/build/serial.sock
serial_log=${log%.log}-serial.log # the guest output when the serial console is a socket
chat_log=${log%.log}-chat.log     # why serial-chat failed
chat_failed=70 # exit status of a check that must not be retried
readonly name serial_sock serial_log chat_log chat_failed

# The serial console is a socket for line-echo and shell: the test types into it. QEMU then logs what the guest
# prints (its own stdout stays empty) and holds the guest until the client connects (wait=on), so the
# banner is never missed.
case "$INIT:$APP" in
runtime:line-echo | runtime:shell)
    readonly failure_log=$serial_log # what to show when the test fails
    readonly serial=(-chardev
        "socket,id=ser0,path=$container_root/build/serial.sock,server=on,wait=on,logfile=$container_root/build/logs/${serial_log##*/}"
        -serial chardev:ser0)
    ;;
*)
    readonly failure_log=$log
    readonly serial=("${serial_opts[@]}")
    ;;
esac

# Prints why the test failed, stops QEMU (the EXIT trap) and exits 1.
fail() {
    echo "FAIL: $1" >&2
    [ ! -s "$chat_log" ] || cat "$chat_log" >&2
    tail -n 20 "$failure_log" >&2
    exit 1
}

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
        "$root/scripts/fb-check.py" "$root/build/qmp.sock" "$container_root/build/screenshot.ppm" \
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
# that never comes). Succeeds when the app answered and then stayed silent after "quit" (jade-runtime
# parks as PID 1 without a message, so "the app ended" cannot be seen directly). Returns 1 while the
# socket is not there yet, $chat_failed when the chat failed (a retry cannot work).
check_line_echo() {
    local status=0
    "$root/scripts/serial-chat.py" "$serial_sock" "$timeout" \
        'expect:line-echo: stdin is a terminal' 'send:hello jade' 'expect:echo: hello jade' \
        'send:quit' 'expect:line-echo: bye' 'send:again' 'absent:echo: again' 2>>"$chat_log" || status=$?
    case $status in
    0) return 0 ;;
    3) return 1 ;;
    *) return "$chat_failed" ;;
    esac
}

# Types into the shell (once, like check_line_echo): the apps list, an app that ends, an interactive app
# that ends on `quit`, Ctrl-C on an interactive app (its output must stop) and on one that computes forever,
# Ctrl-C at the prompt (the shell must go on), an unknown app. The expected text starts at a line start (the
# tty turns LF into CR LF) and ends with the next prompt, so that a substring elsewhere does not match.
check_shell() {
    local status=0
    local -r steps=(
        $'expect:jade shell (type help)\r\njade> '
        'send:apps' $'expect:apps\r\nhello\r\nline-echo\r\nspin\r\njade> '
        'send:hello' $'expect:\r\nHello, WASI 0.3!\r\njade> '
        'send:line-echo' $'expect:\r\nline-echo: stdin is a terminal\r\n'
        'send:hello jade' $'expect:> echo: hello jade\r\n'
        'send:quit' $'expect:> line-echo: bye\r\njade> '
        'send:line-echo' $'expect:\r\nline-echo: stdin is a terminal\r\n'
        'ctrl:c' $'expect:shell: line-echo: interrupted\r\njade> '
        'send:late' $'expect:shell: late: not found\r\njade> ' 'absent:echo: late'
        'send:spin' $'expect:\r\nspin: start\r\n' 'ctrl:c' $'expect:shell: spin: interrupted\r\njade> '
        'ctrl:c' 'send:apps' $'expect:apps\r\nhello\r\nline-echo\r\nspin\r\njade> '
        'send:nosuch' $'expect:\r\nshell: nosuch: not found\r\njade> '
    )
    "$root/scripts/serial-chat.py" "$serial_sock" "$timeout" "${steps[@]}" 2>>"$chat_log" || status=$?
    case $status in
    0) return 0 ;;
    3) return 1 ;;
    *) return "$chat_failed" ;;
    esac
}

check_serial() { grep -qF -- "$expect" "$log"; }

case "$INIT:$APP" in
runtime:tcp-echo) check=check_tcp_echo what="TCP echo on 127.0.0.1:7000" ;;
runtime:web-api) check=check_web_api what="web-api on 127.0.0.1:8080" ;;
runtime:line-echo) check=check_line_echo what="typing into the serial console" ;;
runtime:shell) check=check_shell what="typing into the shell on the serial console" ;;
fb:*) check=check_fb what="screenshot of the fb-demo pattern" ;;
input:*) check=check_input what="input events sent over QMP" ;;
*) check=check_serial what="serial output: $expect" ;;
esac

rm -f "$serial_sock" "$root/build/qmp.sock" "$root/build/screenshot.ppm" "$root/build/screenshot.png"
docker run --name "$name" "${docker_opts[@]}" "${qemu_docker_opts[@]}" "$dev_image" \
    "${qemu_cmd[@]}" "${serial[@]}" >"$log" 2>&1 </dev/null &
trap 'docker kill "$name" >/dev/null 2>&1 || true; wait 2>/dev/null || true' EXIT

echo "waiting up to ${timeout}s for: $what (log: $log)"
deadline=$((SECONDS + timeout))
while [ "$SECONDS" -lt "$deadline" ]; do
    status=0
    "$check" 2>/dev/null || status=$?
    case $status in
    0)
        echo "PASS"
        exit 0
        ;;
    "$chat_failed") fail "the check failed for good: $what" ;;
    esac
    if ! kill -0 $! 2>/dev/null; then
        fail "QEMU exited before the expected output appeared"
    fi
    sleep 1
done
fail "timeout after ${timeout}s"
