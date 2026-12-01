#!/bin/bash
# Phase 5 measurement: boot the existing build/kernel.elf in QEMU (TCG, forced) with a
# throw-away initramfs and a configurable kernel loglevel; the serial log goes to
# build/measure/<case>.log. Does not touch build/kernel.elf or build/initramfs.cpio.gz.
# Usage: boot.sh <case> [loglevel]   case: init-hello | hello | tcp-echo | web-api
# Needs: docker, and the artifacts of image/build.sh (runtime binary, build/<app>.wasm).
# Env: BOOT_TIMEOUT (default 600 s), QEMU_MEM (default 1G). Servers get one request, then QEMU is stopped.
set -euo pipefail

case_name=${1:?usage: boot.sh <init-hello|hello|tcp-echo|web-api> [loglevel]}
loglevel=${2:-info}
source "$(dirname "$0")/../lib.sh"
require_docker

out=$root/build/measure
mkdir -p "$out"
rm -rf "$out/files-$case_name"
mkdir -p "$out/files-$case_name"
case "$case_name" in
init-hello) init_bin=$root/image/hello/target/x86_64-unknown-linux-musl/release/hello ;;
hello | tcp-echo | web-api)
    init_bin=$root/runtime/target/x86_64-unknown-linux-musl/release/jade-runtime
    cp "$root/build/$case_name.wasm" "$out/files-$case_name/app.wasm"
    [ "$case_name" != tcp-echo ] || echo net >"$out/files-$case_name/app.caps"
    ;;
*) echo "error: unknown case $case_name" >&2; exit 2 ;;
esac
cp "$init_bin" "$out/files-$case_name/init-bin"

# Everything below runs in the dev container: pack initramfs, boot QEMU(TCG), poke the server.
docker run "${docker_opts[@]}" -e CASE="$case_name" -e LOGLEVEL="$loglevel" \
    -e BOOT_TIMEOUT="${BOOT_TIMEOUT:-600}" -e QEMU_MEM="${QEMU_MEM:-1G}" "$dev_image" bash -eu -c '
    cd /root/jade_os/build/measure
    d=files-$CASE
    extra=$(ls $d | grep -v "^init-bin$" | sed "s|^|$d/|" | tr "\n" " ")
    /root/jade_os/image/mkinitramfs.sh $d/init-bin $CASE.cpio.gz $extra
    log=$CASE.log; rm -f $log
    qemu-system-x86_64 -machine q35,kernel-irqchip=split -accel tcg -cpu Icelake-Server,+x2apic \
        -m $QEMU_MEM -smp 1 --no-reboot -display none -serial file:$log -monitor none \
        -kernel /root/jade_os/build/kernel.elf -initrd $CASE.cpio.gz \
        -append "earlycon console=ttyS0 loglevel=$LOGLEVEL" \
        -netdev "user,id=net0,hostfwd=tcp:127.0.0.1:7000-:7,hostfwd=tcp:127.0.0.1:8080-:80" \
        -device virtio-net-pci,netdev=net0,disable-legacy=on,disable-modern=off </dev/null &
    qpid=$!
    start=$SECONDS
    t0=$(date +%s.%N)
    # Waits for $1 in the serial log; prints the wall-clock seconds since QEMU start (TCG).
    wait_for() { while ! grep -qaF -- "$1" $log 2>/dev/null; do
        kill -0 $qpid 2>/dev/null || return 0; [ $((SECONDS-start)) -lt $BOOT_TIMEOUT ] || return 1; sleep 0.2; done
        echo "wall_s_until[$1]=$(awk -v a="$(date +%s.%N)" -v b="$t0" "BEGIN{printf \"%.1f\", a-b}")"; }
    wait_for "running /init"
    case $CASE in
    init-hello) wait_for "Hello from jade_os" || true; sleep 5 ;;
    hello) wait_for "Hello, WASI" || true; sleep 5 ;;
    tcp-echo)
        wait_for "SYS_LISTEN" || sleep 60
        sleep 20
        ( exec 3<>/dev/tcp/127.0.0.1/7000; echo jade >&3; read -r -t 20 r <&3; echo "reply=$r" ) || echo "client failed"
        sleep 5 ;;
    web-api)
        wait_for "SYS_LISTEN" || sleep 60
        sleep 20
        for p in /health /time; do
            curl -sf -m 20 http://127.0.0.1:8080$p || echo "curl $p failed"; echo
        done
        curl -sf -m 20 --data-binary jade http://127.0.0.1:8080/echo || echo "curl /echo failed"; echo
        sleep 5 ;;
    esac
    kill $qpid 2>/dev/null || true; wait $qpid 2>/dev/null || true
    echo "elapsed_wall_s=$((SECONDS-start))"
'
