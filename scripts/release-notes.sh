#!/usr/bin/env bash
# Extract release notes for tag vX.Y.Z[-prerelease] from CHANGELOG.md.
set -euo pipefail

tag="${1:?Usage: scripts/release-notes.sh vX.Y.Z[-prerelease]}"
version="${tag#v}"
if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "Invalid release tag: $tag" >&2
  exit 2
fi

notes="$(
  awk -v ver="## [${version}]" '
    index($0, ver) == 1 { found = 1; next }
    found && /^## \[/ { exit }
    found { print }
  ' CHANGELOG.md | sed -e '/./,$!d'
)"

if [[ -z "${notes// }" ]]; then
  echo "No release notes found in CHANGELOG.md for section ## [${version}]" >&2
  exit 1
fi

printf '%s\n' "$notes"
