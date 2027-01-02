#!/usr/bin/env python3
"""A mouse and keyboard for a headless GNOME Shell (CI), through Mutter's
RemoteDesktop service: what wayland-input.c is for KWin, with the same lines
on stdin, each answered "ok" once GNOME has it:

    move X Y          the pointer to (X, Y) on the screen
    button CODE 1|0   a button (Linux codes: 272 left, 273 right, 274 middle)
    key CODE 1|0      a key (Linux key codes)
    axis 0 VALUE      the wheel (negative: up)

GNOME takes only relative moves without a screen cast, so a move goes there
in steps, reading where the pointer is (org.gnome.Shell.Eval, unsafe mode
from the CI extension) until it is exactly there."""
import subprocess
import sys
import time

from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def call(dest, path, iface, method, args=None, reply=None):
    return bus.call_sync(dest, path, iface, method, args, GLib.VariantType(reply) if reply else None,
                         Gio.DBusCallFlags.NONE, 5000, None)


RD = "org.gnome.Mutter.RemoteDesktop"
session = call(RD, "/org/gnome/Mutter/RemoteDesktop", RD, "CreateSession", None, "(o)").unpack()[0]
SESSION = RD + ".Session"
call(RD, session, SESSION, "Start")
# no pointer acceleration: a relative step of N pixels moves N pixels, not more or fewer by its speed
for key, value in (("accel-profile", "flat"), ("speed", "0.0")):
    subprocess.run(["gsettings", "set", "org.gnome.desktop.peripherals.mouse", key, value], check=False)


def notify(method, fmt, *args):
    call(RD, session, SESSION, method, GLib.Variant(fmt, args))


def pointer():
    ok, out = call("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval",
                   GLib.Variant("(s)", ("global.get_pointer().slice(0, 2).join(',')",)), "(bs)").unpack()
    if not ok:
        raise SystemExit(f"gnome-input: Eval failed ({out}): is the CI extension on?")
    x, y = out.strip('"').split(",")
    return int(x), int(y)


def move(x, y):
    # one step at a time: the next is worked out only once GNOME has moved the pointer for this one.
    # Read too early, the same step went twice and overshot (v1.3.6)
    for _ in range(8):
        px, py = pointer()
        if (px, py) == (x, y):
            return
        notify("NotifyPointerMotionRelative", "(dd)", float(x - px), float(y - py))
        for _ in range(200):  # up to 2 s
            if pointer() != (px, py):
                break
            time.sleep(0.01)


for line in sys.stdin:
    words = line.split()
    if not words:
        continue
    if words[0] == "move":
        move(int(words[1]), int(words[2]))
    elif words[0] == "button":
        notify("NotifyPointerButton", "(ib)", int(words[1]), words[2] == "1")
    elif words[0] == "key":
        notify("NotifyKeyboardKeycode", "(ub)", int(words[1]), words[2] == "1")
    elif words[0] == "axis":
        steps = int(words[2]) // 120 or (1 if int(words[2]) > 0 else -1)
        notify("NotifyPointerAxisDiscrete", "(ui)", 0, steps)
    print("ok", flush=True)
