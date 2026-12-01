#!/bin/sh
# Pack the given static binary as /init (plus any extra files, at /<basename>)
# into a gzip-compressed newc cpio archive. If the first argument is a directory,
# its contents are packed instead (it must contain an executable /init).
# Usage: mkinitramfs.sh <init-binary|rootfs-dir> <output.cpio.gz> [extra-file...]
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [ -d "$1" ]; then
	cp -a "$1/." "$tmp/"
else
	install -m 755 "$1" "$tmp/init"
fi
out=$2
shift 2
for f in "$@"; do
	[ "$(basename "$f")" != init ] || { echo "error: extra file must not be named 'init'" >&2; exit 1; }
	install -m 644 "$f" "$tmp/"
done
(cd "$tmp" && find . -mindepth 1 | cpio -o -H newc --quiet) | gzip -9 > "$out"
