#!/bin/bash
# Rust line counts (wc -l over *.rs, excluding target/) per Asterinas component.
# Usage: loc.sh   (prints "lines files path", sorted by lines desc, then a total)
set -euo pipefail
ast=$(cd "$(dirname "$0")/../../kernel/asterinas" && pwd)
count() { # <dir>
    find "$1" -name '*.rs' -not -path '*/target/*' -print0 | xargs -0 cat 2>/dev/null | wc -l
}
files() { find "$1" -name '*.rs' -not -path '*/target/*' | wc -l; }
{
    for d in "$ast"/kernel/core/src/* "$ast"/kernel/core/comps/* "$ast"/kernel/comps/* \
        "$ast"/kernel/libs/* "$ast"/ostd/src/* "$ast"/ostd/libs/* "$ast"/kernel/src; do
        [ -d "$d" ] || continue
        echo "$(count "$d") $(files "$d") ${d#"$ast"/}"
    done
} | sort -rn
echo "--- totals"
for d in kernel/core/src kernel/core/comps kernel/comps kernel/libs kernel/src ostd/src ostd/libs osdk; do
    echo "$(count "$ast/$d") $(files "$ast/$d") $d"
done
echo "$(count "$ast/kernel") $(files "$ast/kernel") kernel (all)"
echo "$(count "$ast/ostd") $(files "$ast/ostd") ostd (all)"
