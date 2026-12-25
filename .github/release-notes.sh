#!/bin/sh
# Prints notes for the release named by the first argument, such as 1.2.0: the commits since the
# last release that call for one, grouped by type. Needs GITHUB_REPOSITORY for the comparison link.
set -eu
last=$(git tag --list --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | head -n 1)
git log --reverse --format='%h %s' "$last..HEAD" | awk '
  function section(title, items) { if (items) printf "## %s\n\n%s\n", title, items }
  {
    hash = $1
    subject = substr($0, length(hash) + 2)
    if (!match(subject, /^[a-z]+(\([^)]*\))?!?: /)) next
    head = substr(subject, 1, RLENGTH - 2)
    item = substr(subject, RLENGTH + 1) " (" hash ")\n"
    type = head
    sub(/[(!].*/, "", type)
    if (match(head, /\(.*\)/)) item = "**" substr(head, RSTART + 1, RLENGTH - 2) ":** " item
    if (head ~ /!$/) type = "breaking"
    items[type] = items[type] "- " item
  }
  END {
    section("Breaking changes", items["breaking"])
    section("Features", items["feat"])
    section("Bug fixes", items["fix"])
    section("Performance", items["perf"])
    section("Reverts", items["revert"])
  }'
echo "[All changes](https://github.com/$GITHUB_REPOSITORY/compare/$last...v$1)"
