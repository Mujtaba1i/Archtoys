#!/usr/bin/env bash
# GNOME end to end in a container (CI, v0.9.4): a headless GNOME Shell and
# e2e_test.py, in a container so the session is the same everywhere (it has
# no real logind: e2e_test.py starts a stand-in).
#
#   bash .github/scripts/gnome-e2e.sh install          # GNOME Shell and what the checks need (Ubuntu or Fedora)
#   bash .github/scripts/gnome-e2e.sh BIN --gnome      # the end-to-end checks on GNOME
#   bash .github/scripts/gnome-e2e.sh BIN --gnome --helper
#   bash .github/scripts/gnome-e2e.sh BIN --gnome-x11       # GNOME Shell as the window manager on X11
#   E2E_SCRIPT=bench_gnome.py bash .github/scripts/gnome-e2e.sh NEW OLD [--helper]   # the pick, timed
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
      imagemagick libxkbcommon-x11-0 libxcursor1 libxi6 libfontconfig1 xvfb xdotool xclip python3-xlib >/dev/null
  else
    dnf install -y -q gnome-shell xorg-x11-server-Xwayland xdg-desktop-portal-gnome dbus-daemon dbus-tools glib2 \
      python3-gobject python3-dbusmock python3-pillow tesseract tesseract-langpack-eng dejavu-sans-fonts \
      google-noto-sans-fonts liberation-fonts ImageMagick libxkbcommon-x11 libXcursor libXi fontconfig \
      xorg-x11-server-Xvfb xdotool xclip python3-xlib >/dev/null
  fi
  gnome-shell --version
  exit 0
fi

bin=$1
shift
# XWayland's sockets: GNOME wants the folder open to all, as on a real system
mkdir -p /tmp/.X11-unix
chmod 1777 /tmp/.X11-unix
# the system bus (a container restarted keeps a dead socket: ask it, don't just look)
if ! dbus-send --system --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetId >/dev/null 2>&1; then
  mkdir -p /run/dbus
  rm -f /run/dbus/pid /run/dbus/system_bus_socket
  dbus-daemon --system --fork
fi
HOME=$(mktemp -d)
XDG_RUNTIME_DIR=$(mktemp -d)
chmod 700 "$XDG_RUNTIME_DIR"
export HOME XDG_RUNTIME_DIR
unset XDG_CONFIG_HOME XDG_DATA_HOME
# E2E_SCRIPT: another script of the same kind (bench_gnome.py, the release benchmark)
exec dbus-run-session -- python3 "$(dirname "$0")/${E2E_SCRIPT:-e2e_test.py}" "$bin" "$@"
