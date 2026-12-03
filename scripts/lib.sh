#!/bin/bash
# Shared helpers; source this file from the other scripts.

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck source=../versions.env
source "$root/versions.env"
dev_image=asterinas/dev:$DEV_IMAGE_TAG
# Patched copy of kernel/asterinas that is built (see scripts/kernel-patches.sh).
kernel_src_rel=build/asterinas-src

# Boot method: "pvh" (default; -kernel build/kernel.elf) or "uefi" (OVMF + Linux EFI handover bzImage,
# GOP framebuffer; docs/UEFI_FB.md).
BOOT=${BOOT:-pvh}
case "$BOOT" in
pvh | uefi) ;;
*)
    echo "error: BOOT must be 'pvh' or 'uefi' (got '$BOOT')" >&2
    exit 2
    ;;
esac

# Which /init: "hello" (image/hello), "runtime" (runtime/jade-runtime), "drm" (image/drm-probe,
# DRM uAPI baseline; G2), "fb" (image/fb-demo, draws a test pattern via KMS), "input" (image/input-probe,
# prints /dev/input events) or "mesa"
# (busybox + Mesa lavapipe rootfs, image/mesa; GPU investigation G1).
default_timeout=300
INIT=${INIT:-hello}
case "$INIT" in
hello)
    init_manifest=$root/image/hello/Cargo.toml
    init_bin=$root/image/hello/target/x86_64-unknown-linux-musl/release/hello
    default_expect='Hello from jade_os init (pid 1)!'
    ;;
runtime)
    init_manifest=$root/runtime/Cargo.toml
    init_bin=$root/runtime/target/x86_64-unknown-linux-musl/release/jade-runtime
    default_expect='Hello, WASI 0.3!'
    ;;
drm)
    init_manifest=$root/image/drm-probe/Cargo.toml
    init_bin=$root/image/drm-probe/target/x86_64-unknown-linux-musl/release/drm-probe
    default_expect='drm-probe: done'
    ;;
fb)
    init_manifest=$root/image/fb-demo/Cargo.toml
    init_bin=$root/image/fb-demo/target/x86_64-unknown-linux-musl/release/fb-demo
    default_expect='fb-demo: drawn'
    ;;
input)
    init_manifest=$root/image/input-probe/Cargo.toml
    init_bin=$root/image/input-probe/target/x86_64-unknown-linux-musl/release/input-probe
    default_expect='input-probe: done'
    ;;
mesa)
    init_manifest=
    init_bin=$root/build/mesa/rootfs
    default_expect='llvmpipe'
    default_timeout=1800
    ;;
*)
    echo "error: INIT must be 'hello', 'runtime', 'drm', 'fb', 'input' or 'mesa' (got '$INIT')" >&2
    exit 2
    ;;
esac

# Which app jade-runtime runs when INIT=runtime (packed as /app.cwasm).
APP=${APP:-hello}
case "$APP" in
hello | tcp-echo | web-api | line-echo) ;;
*)
    echo "error: APP must be 'hello', 'tcp-echo', 'web-api' or 'line-echo' (got '$APP')" >&2
    exit 2
    ;;
esac

# Fail early with a clear message when docker is unusable.
require_docker() {
    if ! command -v docker >/dev/null; then
        echo "error: docker is not installed; it is required to run the Asterinas dev container" >&2
        exit 1
    fi
    if ! docker info >/dev/null 2>&1; then
        echo "error: cannot reach the docker daemon; start dockerd and check that you may use it" >&2
        exit 1
    fi
    if [ "$(cat "$root/kernel/asterinas/DOCKER_IMAGE_VERSION")" != "$DEV_IMAGE_TAG" ]; then
        echo "error: DEV_IMAGE_TAG in versions.env differs from kernel/asterinas/DOCKER_IMAGE_VERSION" >&2
        exit 1
    fi
}

# docker run options: repo mount, plus proxy settings and CA bundle (if any).
docker_opts=(--rm -v "$root:/root/jade_os")
if [ -n "${HTTPS_PROXY:-}" ]; then
    docker_opts+=(--network host -e HTTPS_PROXY -e NO_PROXY
        -e SSL_CERT_FILE=/ca.crt -e CARGO_HTTP_CAINFO=/ca.crt
        -v "${SSL_CERT_FILE:-/root/.ccr/ca-bundle.crt}:/ca.crt:ro")
fi

# Serial console (guest ttyS0): QEMU's stdout. scripts/test.sh replaces it by a unix socket when the
# test has to type into the console (APP=line-echo). Callers append it to qemu_cmd.
serial_opts=(-serial stdio)

# QEMU command line (to run inside the dev container), without serial_opts. Uses KVM when available.
# Host ports 7000 (tcp-echo) and 8080 (web-api) are forwarded to guest ports 7 and 80;
# the guest address 10.0.2.15 is fixed by Asterinas, so no DHCP is needed.
# Without host networking the container must publish the ports (reachable on host loopback).
qemu_docker_opts=()
fwd_addr=127.0.0.1
if [ -z "${HTTPS_PROXY:-}" ]; then
    fwd_addr=0.0.0.0
    qemu_docker_opts+=(-p 127.0.0.1:7000:7000 -p 127.0.0.1:8080:8080)
fi
qemu_cmd=(qemu-system-x86_64 -machine q35,kernel-irqchip=split)
if [ -w /dev/kvm ]; then
    qemu_docker_opts+=(--device /dev/kvm)
    qemu_cmd+=(-accel kvm -cpu host,+x2apic)
else
    qemu_cmd+=(-accel tcg -cpu Icelake-Server,+x2apic)
fi
qemu_cmd+=(-m "${QEMU_MEM:-1G}" -smp 1 --no-reboot -display none -monitor none)
if [ "$BOOT" = uefi ]; then
    # OVMF boots the EFI-handover bzImage; its GOP framebuffer comes from the std VGA (bochs) device.
    qemu_cmd+=(-bios /root/ovmf/release/OVMF.fd -vga std -kernel /root/jade_os/build/kernel.bzimage)
else
    qemu_cmd+=(-kernel /root/jade_os/build/kernel.elf)
fi
# QMP (screendump, input-send-event) is a unix socket in the mounted build/ directory.
# Input uses QEMU's default PS/2 keyboard and mouse (i8042); see docs/INPUT.md.
qemu_cmd+=(
    -qmp unix:/root/jade_os/build/qmp.sock,server=on,wait=off
    -initrd /root/jade_os/build/initramfs.cpio.gz
    -append "earlycon console=ttyS0 loglevel=${KERNEL_LOGLEVEL:-warn}"
    -netdev "user,id=net0,hostfwd=tcp:$fwd_addr:7000-:7,hostfwd=tcp:$fwd_addr:8080-:80"
    -device virtio-net-pci,netdev=net0,disable-legacy=on,disable-modern=off)
