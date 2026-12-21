#!/bin/bash
# Copies the release files to version-free names (Olifant-0.3.5-macos-arm64.dmg -> Olifant-macos-arm64.dmg),
# so the website can link to .../releases/latest/download/<name> and a click starts the download.
# Usage: release-aliases.sh <input dir> <output dir>
set -euo pipefail
in=$1; out=$2
mkdir -p "$out"
for f in "$in"/*; do
  n=$(basename "$f")
  case "$n" in *.sha256|SHA256SUMS*) continue ;; esac
  a=$(echo "$n" | sed -E 's/[-_][0-9]+\.[0-9]+\.[0-9]+([-_])/\1/')
  [ "$a" = "$n" ] && continue
  cp "$f" "$out/$a"
done
ls "$out"
