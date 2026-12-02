#!/usr/bin/env bash
# GNOME end to end in a container (CI, v0.9.4): a headless GNOME Shell and
# e2e_test.py, in a container so the session is the same everywhere (it has
# no real logind: e2e_test.py starts a stand-in).
#
#   bash .github/scripts/gnome-e2e.sh install          # GNOME Shell and what the checks need (Ubuntu or Fedora)
#   bash .github/scripts/gnome-e2e.sh BIN --gnome      # the end-to-end checks on GNOME
#   bash .github/scripts/gnome-e2e.sh BIN --gnome --helper
#
# Each run gets its own home and runtime folder, made before the session bus
# starts: GNOME's settings (dconf) live in the home the bus was started with.
set -euo pipefail

if [ "${1:-}" = install ]; then
  if command -v apt-get >/dev/null; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q
    apt-get install -y -q gnome-shell xwayland xdg-desktop-portal-gnome dbus-x11 libglib2.0-bin python3-gi \
      gir1.2-glib-2.0 python3-dbusmock python3-pil tesseract-ocr fonts-dejavu-core fonts-noto-core fonts-liberation2 \
      imagemagick libxkbcommon-x11-0 libxcursor1 libxi6 libfontconfig1 >/dev/null
  else
    dnf install -y -q gnome-shell xorg-x11-server-Xwayland xdg-desktop-portal-gnome dbus-daemon dbus-tools glib2 \
      python3-gobject python3-dbusmock python3-pillow tesseract tesseract-langpack-eng dejavu-sans-fonts \
      google-noto-sans-fonts liberation-fonts ImageMagick libxkbcommon-x11 libXcursor libXi fontconfig >/dev/null
  fi
  gnome-shell --version
  exit 0
fi

bin=$1
shift
# XWayland's sockets: GNOME wants the folder open to all, as on a real system
mkdir -p /tmp/.X11-unix
chmod 1777 /tmp/.X11-unix
if [ ! -S /run/dbus/system_bus_socket ]; then
  mkdir -p /run/dbus
  rm -f /run/dbus/pid
  dbus-daemon --system --fork
fi
HOME=$(mktemp -d)
XDG_RUNTIME_DIR=$(mktemp -d)
chmod 700 "$XDG_RUNTIME_DIR"
export HOME XDG_RUNTIME_DIR
unset XDG_CONFIG_HOME XDG_DATA_HOME
exec dbus-run-session -- python3 "$(dirname "$0")/e2e_test.py" "$bin" "$@"
