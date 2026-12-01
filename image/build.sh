#!/bin/bash
# Build build/kernel.elf (Asterinas, PVH direct boot) and build/initramfs.cpio.gz
# (static musl hello as /init). Requires docker and the rust target
# x86_64-unknown-linux-musl on the host.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dev_image=asterinas/dev:$(cat "$root/kernel/asterinas/DOCKER_IMAGE_VERSION")
hello_bin=$root/image/hello/target/x86_64-unknown-linux-musl/release/hello

mkdir -p "$root/build"
cargo build --release --manifest-path "$root/image/hello/Cargo.toml" \
    --target x86_64-unknown-linux-musl

# Forward the proxy settings (if any) so cargo/rustup work inside the container.
docker_env=()
if [ -n "${HTTPS_PROXY:-}" ]; then
    docker_env=(--network host -e HTTPS_PROXY -e NO_PROXY
        -e SSL_CERT_FILE=/ca.crt -e CARGO_HTTP_CAINFO=/ca.crt
        -v "${SSL_CERT_FILE:-/root/.ccr/ca-bundle.crt}:/ca.crt:ro")
fi

docker run --rm "${docker_env[@]}" -v "$root:/root/jade_os" "$dev_image" bash -euo pipefail -c '
    cd /root/jade_os
    image/mkinitramfs.sh image/hello/target/x86_64-unknown-linux-musl/release/hello \
        build/initramfs.cpio.gz
    cd kernel/asterinas
    make install_osdk
    cd kernel
    osdk_build() {
        cargo osdk build --boot-method=vmm-direct --features=pvh_boot \
            --initramfs=/root/jade_os/build/initramfs.cpio.gz
    }
    # The generated base crate resolves unwinding 0.2.11, which does not build
    # with the pinned nightly. Pin it back to the version in Cargo.lock and retry.
    osdk_build || {
        (cd ../target/osdk/asterinas-run-base &&
            cargo update -p unwinding --precise 0.2.10)
        osdk_build
    }
    cp ../target/osdk/asterinas/asterinas-osdk-bin.elf /root/jade_os/build/kernel.elf
'
