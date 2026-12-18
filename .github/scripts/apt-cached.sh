#!/usr/bin/env bash
# sudo apt-get install, keeping the downloaded packages between CI runs: the
# job's actions/cache step restores ~/apt-cache before this and saves it after
# the job, so Ubuntu's servers (sometimes very slow) only serve what changed.
#
#   bash .github/scripts/apt-cached.sh xvfb xdotool ...
set -euo pipefail
cache="$HOME/apt-cache"
mkdir -p "$cache"
shopt -s nullglob
kept=("$cache"/*.deb)
echo "${#kept[@]} packages from the cache"
[ "${#kept[@]}" = 0 ] || sudo cp -n "${kept[@]}" /var/cache/apt/archives/
# v1.1.0: Ubuntu's mirrors drop a download now and then (apt's error 100, run
# 49232796474): apt tries each file again itself, and a mirror that was in the
# middle of an update (its index names files it no longer has) gets a fresh
# index and one more install before the step fails, saying which it was.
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
# drop versions Ubuntu no longer has, then keep exactly what apt now holds
sudo apt-get autoclean -qq
rm -f "$cache"/*.deb
cp /var/cache/apt/archives/*.deb "$cache"/
