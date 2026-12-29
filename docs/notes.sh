#!/bin/sh
# Prints the page of a version for GitHub: its picture and its part of the changelog. Fails when the changelog lacks it.
#
#   docs/notes.sh 0.4.0
set -eu
cd "$(dirname "$0")/.."
version=$1
text=$(awk -v title="## [$version]" '
    /^## / { on = index($0, title) == 1; next }
    /^\[.*\]: / { on = 0 }
    on' CHANGELOG.md)
[ -n "$text" ] || { echo "CHANGELOG.md has nothing about $version" >&2; exit 1; }
printf '![telltop %s](https://raw.githubusercontent.com/victornoleto/telltop/v%s/docs/list.png)\n%s\n' \
    "$version" "$version" "$text"
