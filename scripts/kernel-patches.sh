#!/bin/bash
# Kernel patch stack: kernel/patches/NNNN-*.patch (git format-patch) applied on top of the
# pinned kernel/asterinas submodule. The submodule itself stays clean; the patched sources live
# in a git worktree at build/asterinas-src, which image/build.sh builds.
#   prepare  (re)create the worktree and apply the patches; no-op when it is up to date
#   export   write the commits made in the worktree back to kernel/patches/
# Env: KERNEL_SRC_KEEP=1  prepare leaves an existing worktree (with local edits) untouched.
# See docs/KERNEL_PATCHES.md.
set -euo pipefail

source "$(dirname "$0")/lib.sh"

sub=$root/kernel/asterinas
src=$root/$kernel_src_rel
patch_dir=$root/kernel/patches
stamp=$root/build/asterinas-src.stamp
base=$(git -C "$sub" rev-parse HEAD)
git_src=(git -C "$src" -c user.name=jade-os -c user.email=jade-os@localhost -c core.autocrlf=false)

patch_files() {
    compgen -G "$patch_dir/[0-9][0-9][0-9][0-9]-*.patch" || true
}

# Hash of what the worktree must contain: the base commit and all patches.
wanted_state() {
    { echo "$base"; patch_files | xargs -r cat; } | sha256sum | cut -d' ' -f1
}

write_stamp() {
    echo "$(wanted_state) $("${git_src[@]}" rev-parse HEAD)" >"$stamp"
}

is_worktree() { [ -e "$src/.git" ] && "${git_src[@]}" rev-parse --git-dir >/dev/null 2>&1; }

prepare() {
    mkdir -p "$root/build"
    if is_worktree; then
        [ -z "$("${git_src[@]}" status --porcelain)" ] && [ "$(cut -d' ' -f2 "$stamp" 2>/dev/null)" = "$("${git_src[@]}" rev-parse HEAD)" ] || {
            [ "${KERNEL_SRC_KEEP:-}" = 1 ] && return 0
            echo "error: $kernel_src_rel has uncommitted or unexported changes; run 'make patches' to export them," >&2
            echo "       or set KERNEL_SRC_KEEP=1 to build it as is" >&2
            exit 1
        }
        [ "$(cut -d' ' -f1 "$stamp")" != "$(wanted_state)" ] || return 0
    else
        rm -rf "$src"
        git -C "$sub" worktree prune
        git -C "$sub" worktree add -q --detach "$src" "$base"
    fi
    # Reset in place (not recreate) so that unchanged files keep their mtime and cargo's cache (target/) stays valid.
    "${git_src[@]}" reset -q --hard "$base"
    "${git_src[@]}" clean -fdxq -e target
    if [ -n "$(patch_files)" ]; then
        patch_files | xargs "${git_src[@]}" am -q --no-gpg-sign ||
            { "${git_src[@]}" am --abort || true; echo "error: kernel/patches do not apply on $base" >&2; exit 1; }
    fi
    write_stamp
}

export_patches() {
    is_worktree || { echo "error: no worktree at $kernel_src_rel; run 'make kernel-src' first" >&2; exit 1; }
    if [ -n "$("${git_src[@]}" status --porcelain)" ]; then
        echo "error: commit your changes in $kernel_src_rel first (git add -A && git commit)" >&2
        exit 1
    fi
    rm -f "$patch_dir"/[0-9][0-9][0-9][0-9]-*.patch
    "${git_src[@]}" format-patch -q --no-signature --zero-commit "$base..HEAD" -o "$patch_dir"
    write_stamp
    echo "kernel/patches now holds $(patch_files | wc -l) patch(es)"
}

case "${1:-}" in
prepare) prepare ;;
export) export_patches ;;
*)
    echo "usage: $0 prepare|export" >&2
    exit 2
    ;;
esac
