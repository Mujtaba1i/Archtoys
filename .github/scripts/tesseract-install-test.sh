#!/usr/bin/env bash
# Text Extractor's "Turn on" as root in a clean container: the app's own install script
# (tesseract-install/<distro>.sh, kept equal by a unit test), then Tesseract 4.1+ with eng and osd.
#   bash .github/scripts/tesseract-install-test.sh archlinux:latest arch
#   bash .github/scripts/tesseract-install-test.sh fedora:latest fedora
#   bash .github/scripts/tesseract-install-test.sh ubuntu:22.04 debian
#   bash .github/scripts/tesseract-install-test.sh opensuse/tumbleweed suse
# "preinstalled" as a third argument installs the distro's Tesseract first (Tumbleweed: only the newest).
set -euo pipefail
image=$1
distro=$2
mode=${3:-fresh}
here=$(cd "$(dirname "$0")" && pwd)

# a real system has its package lists; a fresh container doesn't
prepare='true'
case "$distro" in
  arch) prepare='pacman -Sy --noconfirm >/dev/null' ;;
  debian) prepare='apt-get update -qq >/dev/null' ;;
  suse) prepare='zypper --non-interactive --quiet refresh >/dev/null' ;;
esac
preinstall='true'
if [ "$mode" = preinstalled ]; then
  case "$distro" in
    arch) preinstall='pacman -S --noconfirm tesseract tesseract-data-eng >/dev/null' ;;
    fedora) preinstall='dnf install -y tesseract >/dev/null' ;;
    debian) preinstall='DEBIAN_FRONTEND=noninteractive apt-get install -y -qq tesseract-ocr >/dev/null' ;;
    suse) preinstall='zypper --non-interactive --quiet install tesseract-ocr >/dev/null' ;;
  esac
fi

# downloads get 3 tries: openSUSE's CDN once timed out on `zypper refresh` (curl error 28), and
# once refused a new snapshot's file (403) for longer than a minute, so the waits are 1 and 2 minutes
docker run --rm -v "$here/tesseract-install:/scripts:ro" -v "$here/mirror-try.sh:/mirror-try.sh:ro" "$image" sh -c "
  set -e
  . /mirror-try.sh
  try=1
  until mirror_try sh -c '{ $prepare && $preinstall && sh /scripts/$distro.sh; } > /tmp/install.log 2>&1'; do
    if [ \$try -ge 3 ]; then
      echo 'The install failed 3 times. Its log, last try:'
      tail -n 30 /tmp/install.log 2>/dev/null
      exit 1
    fi
    echo \"::warning::Try \$try of 3 to install Tesseract on $image failed (the download, most likely). Trying again in \$((try * 60)) s\"
    sleep \$((try * 60))
    try=\$((try + 1))
  done
  version=\$(tesseract --version 2>&1 | head -n 1)
  echo \"installed: \$version\"
  v=\$(echo \"\$version\" | grep -oE '[0-9]+\.[0-9]+' | head -n 1)
  major=\${v%%.*}; minor=\${v#*.}
  if [ \"\$major\" -lt 4 ] || { [ \"\$major\" -eq 4 ] && [ \"\$minor\" -lt 1 ]; }; then
    echo \"too old: \$v (Archtoys needs 4.1)\"; exit 1
  fi
  langs=\$(tesseract --list-langs 2>&1)
  echo \"\$langs\" | grep -x eng > /dev/null || { echo 'English is missing'; echo \"\$langs\"; exit 1; }
  echo \"\$langs\" | grep -x osd > /dev/null || { echo 'the script detector (osd) is missing'; echo \"\$langs\"; exit 1; }
  echo 'ok: version, English and osd'
"
