#!/bin/bash
# Boot build/kernel.elf with build/initramfs.cpio.gz in QEMU (x86_64; KVM if
# available, else TCG). The guest serial console is attached to stdout.
# Set RUN_TIMEOUT=<seconds> to stop QEMU after that time.
set -euo pipefail

source "$(dirname "$0")/lib.sh"
require_docker

exec docker run "${docker_opts[@]}" "${qemu_docker_opts[@]}" "$dev_image" \
    timeout "${RUN_TIMEOUT:-0}" "${qemu_cmd[@]}" "${serial_opts[@]}"
