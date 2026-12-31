#!/bin/sh
# Fails unless solidcraft-workshop.json has the version the commits call for, or the last release's
# if they need none. The Workshop only lists a release whose version is already on main.
set -eu
want=$("$(dirname "$0")/next-version.sh")
if [ -z "$want" ]; then
  want=$(git tag --list --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | head -n 1)
  want=${want#v}
fi
have=$(jq -r .version solidcraft-workshop.json)
[ "$have" = "$want" ] || {
  echo "::error file=solidcraft-workshop.json::Set \"version\" to $want, not $have"
  exit 1
}
