#!/bin/sh
# Pack the given static binary as /init into a gzip-compressed newc cpio archive.
# Usage: mkinitramfs.sh <init-binary> <output.cpio.gz>
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
install -m 755 "$1" "$tmp/init"
(cd "$tmp" && echo init | cpio -o -H newc --quiet) | gzip -9 > "$2"
