#!/bin/bash
# Boot the image in QEMU and wait until the serial output contains an expected
# string. Exit 0 on match, 1 on timeout or early QEMU exit.
# Usage: test.sh [expected-string [timeout-seconds]]
# Env:   EXPECT, TIMEOUT (defaults: per-INIT string, 300 s). Log: build/logs/.
set -euo pipefail

source "$(dirname "$0")/lib.sh"
require_docker

expect=${1:-${EXPECT:-$default_expect}}
timeout=${2:-${TIMEOUT:-300}}
mkdir -p "$root/build/logs"
log=$root/build/logs/test-$(date +%Y%m%d-%H%M%S).log
name=jade-os-test-$$

docker run --name "$name" "${docker_opts[@]}" "${qemu_docker_opts[@]}" "$dev_image" \
    "${qemu_cmd[@]}" >"$log" 2>&1 </dev/null &
trap 'docker kill "$name" >/dev/null 2>&1 || true; wait 2>/dev/null || true' EXIT

echo "waiting up to ${timeout}s for: $expect (log: $log)"
deadline=$((SECONDS + timeout))
while [ "$SECONDS" -lt "$deadline" ]; do
    if grep -qF -- "$expect" "$log"; then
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
