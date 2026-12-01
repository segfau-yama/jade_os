#!/bin/sh
# Pack the given static binary as /init (plus any extra files, at /<basename>)
# into a gzip-compressed newc cpio archive.
# Usage: mkinitramfs.sh <init-binary> <output.cpio.gz> [extra-file...]
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
install -m 755 "$1" "$tmp/init"
out=$2
shift 2
for f in "$@"; do
	[ "$(basename "$f")" != init ] || { echo "error: extra file must not be named 'init'" >&2; exit 1; }
	install -m 644 "$f" "$tmp/"
done
(cd "$tmp" && ls | cpio -o -H newc --quiet) | gzip -9 > "$out"
