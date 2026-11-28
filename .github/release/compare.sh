#!/usr/bin/env bash
# compare.sh <first> <second>: the packages of two builders must be the same files with the same
# SHA-256 (the release workflow's reproducibility check, M5.30). Prints one line per file and
# fails when a file differs or is in one directory only.
set -euo pipefail

if [ "$#" -ne 2 ] || [ ! -d "$1" ] || [ ! -d "$2" ]; then
  echo "usage: compare.sh <first directory> <second directory>" >&2
  exit 2
fi

sums() {
  (cd "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum)
}

first=$(sums "$1")
second=$(sums "$2")
if [ -z "$first" ]; then
  echo "compare: $1 holds no file" >&2
  exit 1
fi

status=0
while read -r hash name; do
  other=$(awk -v n="$name" '$2 == n { print $1 }' <<<"$second")
  if [ -z "$other" ]; then
    echo "MISSING  $name: only in $1"
    status=1
  elif [ "$other" != "$hash" ]; then
    echo "DIFFERS  $name: $hash (first), $other (second)"
    status=1
  else
    echo "same     $name  $hash"
  fi
done <<<"$first"
while read -r _ name; do
  [ -n "$name" ] || continue
  if ! awk -v n="$name" '$2 == n { found = 1 } END { exit !found }' <<<"$first"; then
    echo "MISSING  $name: only in $2"
    status=1
  fi
done <<<"$second"

if [ "$status" -ne 0 ]; then
  echo "compare: the two builds differ; nothing is released" >&2
fi
exit "$status"
