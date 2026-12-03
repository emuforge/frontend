#!/bin/bash
# Checks out forge and each core at the commit that `cores` pins, beside this repository, as
# `./harness sync` lays them out (the paths in Cargo.toml). A checkout that is there already is
# moved to its commit when it has no changes of its own, and is left alone when it has:
#
#   tools/checkout.sh            # fetches what is missing, and checks out every pin
#   tools/checkout.sh --status   # says where each one is, and changes nothing
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
parent=$(dirname "$here")
status=${1:-}
while read -r name commit; do
    case "$name" in '' | '#'*) continue ;; esac
    dir=$parent/$name
    if [ "$status" = --status ]; then
        at=$(git -C "$dir" rev-parse HEAD 2>/dev/null || echo missing)
        mark=$([ "$at" = "$commit" ] && echo "at its pin" || echo "NOT at its pin ($commit)")
        echo "$name: $at, $mark"
        continue
    fi
    if [ ! -d "$dir/.git" ]; then
        git clone --quiet "https://github.com/emuforge/$name.git" "$dir"
    elif [ -n "$(git -C "$dir" status --porcelain)" ]; then
        echo "$name has changes of its own: left as it is" >&2
        continue
    fi
    git -C "$dir" fetch --quiet origin "$commit" 2>/dev/null || git -C "$dir" fetch --quiet origin
    git -C "$dir" -c advice.detachedHead=false checkout --quiet "$commit"
    echo "$name: $commit"
done < "$here/cores"
