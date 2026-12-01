#!/bin/bash
# Shared helpers; source this file from the other scripts.

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck source=../versions.env
source "$root/versions.env"
dev_image=asterinas/dev:$DEV_IMAGE_TAG

# Which binary becomes /init: "hello" (image/hello) or "runtime" (runtime/jade-runtime).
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
    default_expect='jade-runtime started (pid 1)'
    ;;
*)
    echo "error: INIT must be 'hello' or 'runtime' (got '$INIT')" >&2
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

# QEMU command line (to run inside the dev container). Uses KVM when available.
qemu_docker_opts=()
qemu_cmd=(qemu-system-x86_64 -machine q35,kernel-irqchip=split)
if [ -w /dev/kvm ]; then
    qemu_docker_opts+=(--device /dev/kvm)
    qemu_cmd+=(-accel kvm -cpu host,+x2apic)
else
    qemu_cmd+=(-accel tcg -cpu Icelake-Server,+x2apic)
fi
qemu_cmd+=(-m 1G -smp 1 --no-reboot -display none -serial stdio -monitor none
    -kernel /root/jade_os/build/kernel.elf
    -initrd /root/jade_os/build/initramfs.cpio.gz
    -append "earlycon console=ttyS0 loglevel=warn"
    -netdev user,id=net0
    -device virtio-net-pci,netdev=net0,disable-legacy=on,disable-modern=off)
