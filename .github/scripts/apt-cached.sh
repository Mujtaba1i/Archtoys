#!/usr/bin/env bash
# apt-get install with ~/apt-cache kept by actions/cache, so slow Ubuntu mirrors only serve what changed.
#   bash .github/scripts/apt-cached.sh xvfb xdotool ...
set -euo pipefail
cache="$HOME/apt-cache"
mkdir -p "$cache"
shopt -s nullglob
kept=("$cache"/*.deb)
echo "${#kept[@]} packages from the cache"
[ "${#kept[@]}" = 0 ] || sudo cp -n "${kept[@]}" /var/cache/apt/archives/
# Mirrors drop downloads or are mid-update (index names files they lack): retry files, then refetch the index once.
retries=(-o Acquire::Retries=5 -o Acquire::http::Timeout=30)
sudo apt-get "${retries[@]}" update
if ! sudo apt-get install -y "${retries[@]}" -o APT::Keep-Downloaded-Packages=true "$@"; then
  echo "::warning::apt couldn't download every package (a mirror hiccup or a mirror being updated). Fetching the index again and retrying once."
  sudo apt-get "${retries[@]}" update
  if ! sudo apt-get install -y "${retries[@]}" -o APT::Keep-Downloaded-Packages=true "$@"; then
    echo "::error::apt failed twice to install the packages. The lines above name the package and the mirror: a 404 or 'Hash Sum mismatch' is Ubuntu's mirror (re-run the job later), 'Unable to locate package' is a wrong name in this step."
    exit 100
  fi
fi
sudo apt-get autoclean -qq
rm -f "$cache"/*.deb
cp /var/cache/apt/archives/*.deb "$cache"/
