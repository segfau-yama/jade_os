#!/bin/bash
# Build build/mesa/rootfs: Alpine (musl) userland with Mesa lavapipe, the Vulkan loader,
# vulkan-tools and busybox, plus image/mesa/init as /init. Needs docker and network access
# (HTTPS_PROXY and a CA bundle are passed through like in scripts/lib.sh). An existing
# rootfs is kept (delete build/mesa to refetch); only /init is refreshed.
# Env: ALPINE_IMAGE (default alpine:latest), MESA_PKGS (extra apk packages).
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
out=$root/build/mesa
if [ -d "$out/rootfs/usr" ]; then
    install -m 755 "$root/image/mesa/init" "$out/rootfs/init"
    exit 0
fi

opts=(--rm -v "$out:/out" -v "$root/image/mesa/init:/init.src:ro")
if [ -n "${HTTPS_PROXY:-}" ]; then
    opts+=(--network host -e HTTPS_PROXY -e SSL_CERT_FILE=/ca.crt
        -v "${SSL_CERT_FILE:-/root/.ccr/ca-bundle.crt}:/ca.crt:ro")
fi
rm -rf "$out/rootfs"
mkdir -p "$out"
docker run "${opts[@]}" -e "MESA_PKGS=${MESA_PKGS:-}" "${ALPINE_IMAGE:-alpine:latest}" sh -eu -c '
    r=https://dl-cdn.alpinelinux.org/alpine/latest-stable
    mkdir -p /out/rootfs/etc/apk
    cp -r /etc/apk/keys /out/rootfs/etc/apk/
    apk --repository $r/main --repository $r/community --root /out/rootfs --initdb \
        --no-cache --no-scripts add alpine-baselayout busybox musl \
        mesa-vulkan-swrast vulkan-loader vulkan-tools $MESA_PKGS
    chroot /out/rootfs /bin/busybox --install -s /bin
    install -m 755 /init.src /out/rootfs/init
    apk --root /out/rootfs info -v > /out/packages.txt
'
