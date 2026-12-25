#!/bin/sh
# Prints the version the commits since the last release call for, or nothing if they need none.
# Only subject lines count: `!` is major, `feat` is minor, `fix`, `perf` and `revert` are patch.
set -eu
last=$(git tag --list --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | head -n 1)
git log --format=%s "$last..HEAD" | awk -v last="${last#v}" '
  /^[a-z]+(\([^)]*\))?!: / { major = 1 }
  /^feat(\([^)]*\))?: / { minor = 1 }
  /^(fix|perf|revert)(\([^)]*\))?: / { patch = 1 }
  END {
    split(last, v, ".")
    if (major) print v[1] + 1 ".0.0"
    else if (minor) print v[1] "." v[2] + 1 ".0"
    else if (patch) print v[1] "." v[2] "." v[3] + 1
  }'
