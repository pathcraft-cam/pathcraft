#!/usr/bin/env bash
# upgrade-deb.sh <new.deb> <version> [<previous.deb>]: installs the previous release's .deb (when
# given), installs the new one over it, checks that the installed package and both executables
# are at <version>, and removes it again (the release workflow's upgrade test, M5.30). Without a
# previous .deb the new one is installed twice: a fresh installation, then over itself.
# Needs root: run it on a throwaway machine (the workflow's runner).
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "usage: upgrade-deb.sh <new.deb> <version> [<previous.deb>]" >&2
  exit 2
fi
new=$1
version=$2
previous=${3:-}

sudo_() {
  if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo "$@"; fi
}

installed() {
  dpkg-query -W -f '${Version}' pathcraft
}

if [ -n "$previous" ]; then
  sudo_ dpkg -i "$previous"
  echo "upgrade: installed the previous release, $(installed)"
  if [ "$(installed)" = "$version" ]; then
    echo "upgrade: the previous release is already at $version: not an upgrade" >&2
    exit 1
  fi
  pathcraft-cli --version
else
  sudo_ dpkg -i "$new"
  echo "upgrade: no previous release: installed $(installed) fresh, now over itself"
fi

sudo_ dpkg -i "$new"

if [ "$(installed)" != "$version" ]; then
  echo "upgrade: dpkg knows pathcraft $(installed), expected $version" >&2
  exit 1
fi
cli=$(pathcraft-cli --version)
app=$(pathcraft --version)
if [ "$cli" != "pathcraft-cli $version" ] || [ "$app" != "pathcraft $version" ]; then
  echo "upgrade: the installed executables print \"$cli\" and \"$app\", expected $version" >&2
  exit 1
fi
# The installed CLI works from an empty directory: it lists the built-in machines.
(cd "$(mktemp -d)" && pathcraft-cli call machine.list >/dev/null)
# No file of the package is missing or changed.
dpkg --verify pathcraft

sudo_ dpkg -r pathcraft
if [ -e /usr/bin/pathcraft ] || [ -e /usr/bin/pathcraft-cli ] || [ -e /usr/lib/pathcraft ]; then
  echo "upgrade: removing the package left files behind" >&2
  exit 1
fi
echo "upgrade: pathcraft $version installed over ${previous:-itself}, checked and removed"
