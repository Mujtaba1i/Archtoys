#!/usr/bin/env bash
# Picks colors on a virtual X11 screen split into two monitors, at their edge and the far corner.
#   bash .github/scripts/x11-pick-test.sh [path/to/archtoys]
# Needs Xvfb, xrandr, xdotool, feh, picom (the see-through shield is black without a compositor).
set -euo pipefail

BIN=$(realpath "${1:-target/debug/archtoys}")
if [ -z "${ARCHTOYS_PICK_TEST_INNER:-}" ]; then
  # one session bus for the whole test, so `archtoys --pick` reaches the running copy
  ARCHTOYS_PICK_TEST_INNER=1 exec dbus-run-session -- bash "$0" "$BIN"
fi

WORK=$(mktemp -d)
# ARCHTOYS_DEBUG_POINTER: the app says when its picker holds the mouse and keys, and each pick's outcome (v1.3.6)
export DISPLAY=:97 XDG_CONFIG_HOME="$WORK/config" XDG_RUNTIME_DIR="$WORK/run" XDG_SESSION_TYPE=x11 ARCHTOYS_DEBUG_POINTER=1
mkdir -p "$XDG_CONFIG_HOME/archtoys-color-picker" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
CONFIG="$XDG_CONFIG_HOME/archtoys-color-picker/config.json"
pids=()
cleanup() { kill "${pids[@]}" 2>/dev/null || true; rm -rf "$WORK"; }
trap cleanup EXIT

# red left, blue right, green|yellow at the edge, cyan in the bottom-right corner
python3 - "$WORK/bg.png" <<'PY'
import struct, sys, zlib
W, H = 2560, 1080
marks = {(1279, 900): (0, 255, 0), (1280, 900): (255, 255, 0), (2559, 1079): (0, 255, 255)}
rows = []
for y in range(H):
    row = bytearray(b"\0")
    for x in range(W):
        row += bytes(marks.get((x, y), (200, 50, 50) if x < 1280 else (50, 50, 200)))
    rows.append(bytes(row))
chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(b"".join(rows), 1)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
PY

Xvfb :97 -noreset -screen 0 2560x1080x24 >"$WORK/xvfb.log" 2>&1 & pids+=($!)
for _ in $(seq 50); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.1; done
# -noreset matters: Xvfb forgets the monitors when its last client leaves
xrandr --setmonitor LEFT 1280/340x1080/190+0+0 none
xrandr --setmonitor RIGHT 1280/340x1080/190+1280+0 none
xrandr --listmonitors
[ "$(xrandr --listmonitors | grep -c -E ' (LEFT|RIGHT) ')" -eq 2 ] || { echo "FAIL: no two monitors"; exit 1; }
picom --backend xrender >"$WORK/picom.log" 2>&1 & pids+=($!)
feh --no-fehbg --bg-center "$WORK/bg.png"

# "Minimize on Pick" keeps the app's own window out of the way
echo '{"setting_minimize":true,"last_color":[1,2,3]}' >"$CONFIG"
"$BIN" >"$WORK/app.log" 2>&1 & pids+=($!)
# a --pick before the app owns its bus name starts a second copy
for _ in $(seq 100); do
  dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
    org.freedesktop.DBus.NameHasOwner string:io.github.Mujtaba1i.Archtoys 2>/dev/null | grep -q "boolean true" && break
  sleep 0.2
done

last_color() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("last_color"))' "$CONFIG"; }
# the first line of the app's log after line $1 that matches $2, waiting up to 10 s (empty when none came)
said() {
  local line=""
  for _ in $(seq 100); do
    line=$(tail -n +"$(($1 + 1))" "$WORK/app.log" | grep -a -m1 -E "$2" || true)
    [ -n "$line" ] && break
    sleep 0.1
  done
  echo "$line"
}
failed=0
# pick NAME EXPECTED X Y KEYS... (EXPECTED "cancelled": the pick is cancelled and the color stays)
pick() {
  local name=$1 want=$2 x=$3 y=$4; shift 4
  local since before
  since=$(wc -l < "$WORK/app.log")
  before=$(last_color)
  "$BIN" --pick
  # its shield shows before it grabs the mouse and keys: a click or key between went to the desktop (v1.3.6)
  if [ -z "$(said "$since" '^x11 picker: grabbed$')" ]; then
    echo "FAIL $name: the picker never said it holds the mouse and keys (in 10 s)"
    failed=1
    return
  fi
  xdotool mousemove "$x" "$y"
  for key in "$@"; do
    case $key in
      click) xdotool click 1 ;;
      *) xdotool key "$key" ;;
    esac
  done
  # this pick's outcome, then the color it saved (v1.3.6: Esc keeps the color, so the color alone can't tell)
  local outcome got=""
  outcome=$(said "$since" '^picker: (picked #[0-9A-F]{6}|cancelled)$')
  if [ "$want" = cancelled ]; then
    [ "$outcome" = "picker: cancelled" ] && got=$(last_color) && [ "$got" = "$before" ] && got=cancelled
  elif [ -n "$outcome" ]; then
    for _ in $(seq 100); do
      got=$(last_color)
      [ "$got" = "$want" ] && break
      sleep 0.1
    done
  fi
  # the pick must be over (Esc keeps the color, so the color alone can't tell)
  local open=""
  for _ in $(seq 100); do
    open=$(xdotool search --onlyvisible --name '^Archtoys Picker Shield$' 2>/dev/null || true)
    [ -z "$open" ] && break
    sleep 0.1
  done
  if [ -n "$open" ]; then
    echo "FAIL $name: the picker is still open"
    failed=1
  elif [ "$got" = "$want" ]; then
    echo "ok   $name: $got ($outcome)"
  else
    echo "FAIL $name: expected $want, got ${got:-nothing} (${outcome:-no outcome line})"
    failed=1
  fi
}

pick "arrows to the left monitor's last column, Enter" "[0, 255, 0]" 1270 900 \
  Right Right Right Right Right Right Right Right Right Return
pick "arrows across onto the right monitor, keypad Enter" "[255, 255, 0]" 1278 903 \
  Right Right Up Up Up KP_Enter
pick "arrows stop at the outer corner, click" "[0, 255, 255]" 2555 1075 \
  Right Right Right Right Right Down Down Down Down Down Down click
pick "Esc cancels" cancelled 600 400 Left Escape
pick "a click on the left monitor" "[200, 50, 50]" 300 300 click

if [ "$failed" -ne 0 ]; then
  echo "--- app output ---"
  tail -n 40 "$WORK/app.log"
  exit 1
fi
echo "all picks right"
