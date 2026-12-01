#!/bin/bash
# Boot build/kernel.elf with build/initramfs.cpio.gz in QEMU (x86_64, TCG).
# The guest serial console is attached to stdout.
# Set RUN_TIMEOUT=<seconds> to stop QEMU after that time.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dev_image=asterinas/dev:$(cat "$root/kernel/asterinas/DOCKER_IMAGE_VERSION")

exec docker run --rm -v "$root:/root/jade_os" "$dev_image" \
    timeout "${RUN_TIMEOUT:-0}" qemu-system-x86_64 \
    -accel tcg -machine q35,kernel-irqchip=split -cpu Icelake-Server,+x2apic \
    -m 1G -smp 1 --no-reboot -display none -serial stdio -monitor none \
    -kernel /root/jade_os/build/kernel.elf \
    -initrd /root/jade_os/build/initramfs.cpio.gz \
    -append "earlycon console=ttyS0 loglevel=warn" \
    -netdev user,id=net0 \
    -device virtio-net-pci,netdev=net0,disable-legacy=on,disable-modern=off
