#!/usr/bin/env python3
"""Archtoys end to end, the way a person uses it (a CI step).

Runs the app on a virtual X11 screen (Xvfb) with a fresh profile and uses it
with a real mouse and keyboard (xdotool): picks colors from colored squares,
clicks shades, history, copy buttons, searches, opens the editor, the formats
panel, Settings and the sidebar, moves between the pages, extracts text with
Text Extractor, and opens Report a problem. Each check is verified by what a
user would get (the color in config.json, the clipboard, the pixels on
screen, files written), never by the app reporting on itself.

Every check runs even when an earlier one failed; the summary (stdout and the
run's summary page) lists each one, and the step fails if any failed.

    dbus-run-session -- python3 .github/scripts/e2e_test.py target/release/archtoys
    dbus-run-session -- python3 .github/scripts/e2e_test.py target/release/archtoys --wayland

--wayland (v0.8.0) runs the same checks on KDE Plasma (Wayland): a headless
KWin instead of Xvfb, a mouse and keyboard through KWin's fake input
(.github/scripts/wayland-input.c, built in CI, on PATH as wayland-input),
windows found, moved and closed with KWin scripts, the clipboard through
wl-paste, and the screen handed to the app as a picture
(ARCHTOYS_TEST_SCREENSHOT: a headless KWin can't take screenshots). A check
that can't run there (reading pixels off the screen) is skipped, with why.

--gnome (v0.9.4) runs them on GNOME (Wayland): a headless GNOME Shell, a
mouse and keyboard through Mutter's RemoteDesktop service
(.github/scripts/gnome-input.py), windows found and moved with
org.gnome.Shell.Eval (a CI-only extension turns on GNOME's unsafe mode for
it). --gnome --helper does it with the Archtoys helper extension running, and
adds the checks of what the helper does. --gnome-only runs the GNOME checks
alone.

Needs: Xvfb, xdotool, xclip, python3-xlib, dbus (for a second launch), and for
the Text Extractor check tesseract, python3-pillow and openbox (the capture
goes full screen, which on X11 a window manager does; skipped without them).
It never touches your own session: its own X screen, profile and runtime
folder, so it also runs next to an Archtoys you're using. Positions are
for the default window (520 x 560) at 100%: after a layout change, run with
--shot to save a screenshot of each screen and update the positions below.
"""
import io
import json
import re
import os
import shutil
import subprocess
import sys
import tempfile
import time

try:  # X11 only (the Wayland run doesn't need it)
    from Xlib import X, display
    from Xlib.ext import xtest
except ImportError:
    X = display = xtest = None

BIN = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("-") else "target/release/archtoys")
SHOTS = "--shot" in sys.argv
# --only <Area>: only the checks of areas with that in their name (and the setup they need), to try one fast
ONLY = sys.argv[sys.argv.index("--only") + 1].lower() if "--only" in sys.argv[:-1] else None
GNOME = "--gnome" in sys.argv
HELPER = GNOME and "--helper" in sys.argv
# the GNOME checks alone (run every 3 months on the newest GNOME, where fonts and click spots differ)
GNOME_ONLY = GNOME and "--gnome-only" in sys.argv
# GNOME on X11 (Ubuntu 24.04 still has the session): GNOME Shell, not openbox, manages the X screen
GNOME_X11 = "--gnome-x11" in sys.argv
WAYLAND = "--wayland" in sys.argv or GNOME
DESKTOP = ("GNOME (Wayland, with the Archtoys helper)" if HELPER else "GNOME (Wayland)") if GNOME \
    else "KDE Plasma (Wayland)" if WAYLAND else "GNOME (X11)" if GNOME_X11 else "X11"
DISPLAY_NUM = ":95"
SCREEN = (1600, 1000)
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

results = []  # (area, check, ok, detail)


# ---------------------------------------------------------------- plumbing
def run(*cmd, timeout=10, env=None, check=False):
    return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env=env, check=check)


def xdo(*args):
    if WAYLAND:
        return wl.xdo(*[str(a) for a in args])
    out = run("xdotool", *[str(a) for a in args]).stdout.strip()
    if GNOME_X11 and args and args[0] == "search":
        # GNOME 46 draws X11 title bars in its own frame windows, titled like the app's: only Archtoys' own windows
        out = "\n".join(w for w in out.split() if own_window(w))
    return out


def own_window(wid):
    pid = run("xdotool", "getwindowpid", wid).stdout.strip()
    try:
        with open(f"/proc/{pid}/comm") as f:
            return f.read().strip() == os.path.basename(BIN)[:15]
    except OSError:
        return False


# ---------------------------------------------------------------- KDE Plasma (Wayland)
class KDE:
    """What xdotool, xclip and Xvfb do, on a headless KWin."""

    # Linux key codes (US layout, KWin's default)
    KEYS = {"escape": 1, "return": 28, "enter": 28, "backspace": 14, "tab": 15, "space": 57, "delete": 111,
            "left": 105, "right": 106, "up": 103, "down": 108, "home": 102, "end": 107,
            "ctrl": 29, "control": 29, "shift": 42, "alt": 56, "super": 125, "meta": 125,
            "minus": 12, "-": 12, "equal": 13, "=": 13, "plus": 13, "comma": 51, ",": 51, "period": 52, ".": 52,
            "slash": 53, "/": 53, "semicolon": 39, ";": 39, "apostrophe": 40, "'": 40, "grave": 41, "`": 41,
            "bracketleft": 26, "[": 26, "bracketright": 27, "]": 27, "backslash": 43, "\\": 43, " ": 57}
    SHIFTED = {"!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0",
               "_": "minus", "+": "equal", "{": "[", "}": "]", "|": "\\", ":": ";", "\"": "'", "~": "`", "<": ",",
               ">": ".", "?": "/"}
    BUTTONS = {"1": 272, "2": 274, "3": 273}

    def __init__(self):
        for i, c in enumerate("1234567890"):
            self.KEYS[c] = 2 + i
        for row, start in (("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)):
            for i, c in enumerate(row):
                self.KEYS[c] = start + i
        for n in range(1, 11):
            self.KEYS[f"f{n}"] = 58 + n
        self.runtime = os.environ["XDG_RUNTIME_DIR"]
        self.log_path = os.path.join(self.runtime, "kwin.log")
        self.shot = os.path.join(self.runtime, "screen.png")
        env = dict(os.environ, KWIN_WAYLAND_NO_PERMISSION_CHECKS="1", QT_FORCE_STDERR_LOGGING="1",
                   QT_LOGGING_RULES="*.debug=true")
        env.pop("DISPLAY", None)
        # no XWayland: it crashes in a headless KWin without a GPU (the app copies through Wayland's clipboard)
        self.kwin = subprocess.Popen(["kwin_wayland", "--virtual", "--no-lockscreen", "--socket", "wayland-e2e",
                                      *self.outputs_args()],
                                     stdout=open(self.log_path, "w"), stderr=subprocess.STDOUT, env=env)
        wait_for(lambda: os.path.exists(os.path.join(self.runtime, "wayland-e2e")), 15)
        self.xdisplay = None
        out = run("kwin_wayland", "--version").stdout
        self.major = int(re.search(r"(\d+)\.", out).group(1)) if re.search(r"(\d+)\.", out) else 0
        # the whole path: each app run has its own runtime folder (the one-copy lock)
        os.environ.update(WAYLAND_DISPLAY=os.path.join(self.runtime, "wayland-e2e"), XDG_SESSION_TYPE="wayland",
                          XDG_CURRENT_DESKTOP="KDE")
        os.environ.pop("DISPLAY", None)
        if self.xdisplay:
            os.environ["DISPLAY"] = self.xdisplay
        # services D-Bus starts (the portal and its KDE half, for hotkeys) must know it's a KDE Wayland session
        run("dbus-update-activation-environment", f"WAYLAND_DISPLAY={os.environ['WAYLAND_DISPLAY']}",
            "XDG_CURRENT_DESKTOP=KDE", "XDG_SESSION_TYPE=wayland", f"XDG_RUNTIME_DIR={self.runtime}")
        # one helper for the whole run: each start adds devices and remakes the app's pointer (a click then is lost)
        self.input = subprocess.Popen(["wayland-input"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.pos = (0, 0)
        self.scripts = 0
        # window places asked of KWin at most every few seconds: asking on every click made the run 12 minutes
        self.places = {}
        self.overlays = []
        self.draw()
        self.send(f"move 5 5")
        time.sleep(1.0)

    def outputs_args(self):
        """The virtual screen (monitors_test.py asks for several)."""
        return ["--width", str(SCREEN[0]), "--height", str(SCREEN[1])]

    def close(self):
        self.input.terminate()
        self.kwin.terminate()

    def send(self, line):
        self.input.stdin.write(line + "\n")
        self.input.stdin.flush()
        said = self.input.stdout.readline().strip()  # "ok": the desktop has it
        if said != "ok":  # a helper that died or didn't get there: every input after it would be lost
            raise AssertionError(f"the input helper answered {said!r} to {line!r}")

    def script(self, js):
        """Runs a KWin script; returns what it printed (one line, tagged)."""
        self.scripts += 1
        tag = f"E2E{os.getpid()}x{self.scripts}"
        path = os.path.join(self.runtime, f"{tag}.js")
        with open(path, "w") as f:
            # "tag:" then the answer: an empty answer still leaves a line (a trailing space was lost in the log)
            f.write(f"function OUT(s) {{ print('{tag}:' + s); }}\n" + js)
        # dbus-send: qdbus starts Qt for each call
        bus = ["dbus-send", "--session", "--print-reply", "--dest=org.kde.KWin", "/Scripting"]
        run(*bus, "org.kde.kwin.Scripting.loadScript", f"string:{path}", f"string:{tag}")
        run(*bus, "org.kde.kwin.Scripting.start")

        def printed():
            with open(self.log_path, "rb") as f:
                for line in f.read().decode("utf-8", "replace").splitlines():
                    if f"{tag}:" in line:
                        return [line.split(f"{tag}:", 1)[1]]  # in a list: "" is an answer too
            return None
        got = wait_for(printed, 5, step=0.02)
        return got[0] if got else ""

    WINDOWS = "(workspace.windowList ? workspace.windowList() : workspace.clientList())"
    # the window with the keyboard: activeWindow since KWin 6, activeClient before
    ACTIVE = "(('activeWindow' in workspace) ? 'activeWindow' : 'activeClient')"

    def find(self, wid):
        return f"const w = {self.WINDOWS}.find(c => String(c.internalId) === '{wid}');"

    def place(self, wid):
        """The window's corner: known for a few seconds, else asked again."""
        known = self.places.get(wid)
        if known and time.time() - known[1] < 4:
            return known[0]
        g = self.geometry(wid)
        if g:
            self.places[wid] = ((g[0], g[1]), time.time())
            return g[0], g[1]
        return 0, 0

    def geometry(self, wid):
        # the app's own surface (the buffer), without KWin's title bar: what the X11 run measures
        got = self.script(self.find(wid) + " const g = w ? (w.clientGeometry || w.bufferGeometry || w.frameGeometry) : null;"
                          " OUT(g ? [g.x, g.y, g.width, g.height].join(' ') : 'none');")
        return tuple(int(float(v)) for v in got.split()) if got and got != "none" else None

    def key_codes(self, combo):
        codes = []
        for name in combo.split("+") if combo != "+" else ["+"]:
            low = name.lower()
            if low in self.KEYS:
                codes.append(self.KEYS[low])
            elif name in self.SHIFTED:
                codes += [self.KEYS["shift"], self.KEYS[self.SHIFTED[name]]]
            elif len(name) == 1 and name.isupper():
                codes += [self.KEYS["shift"], self.KEYS[low]]
            else:
                raise ValueError(f"no key code for {name!r}")
        return codes

    def press(self, codes):
        for c in codes:
            self.send(f"key {c} 1")
        for c in reversed(codes):
            self.send(f"key {c} 0")
        time.sleep(0.05)

    def xdo(self, cmd, *args):
        repeat, delay = 1, 0.0
        if "--repeat" in args:
            i = args.index("--repeat")
            repeat, args = int(args[i + 1]), args[:i] + args[i + 2:]
        if "--delay" in args:
            i = args.index("--delay")
            delay, args = int(args[i + 1]) / 1000, args[:i] + args[i + 2:]
        visible = "--onlyvisible" in args
        args = [a for a in args if a not in ("--clearmodifiers", "--sync", "--onlyvisible")]
        if repeat > 1:
            for n in range(repeat):
                self.xdo(cmd, *args)
                if n < repeat - 1:
                    time.sleep(delay)
            return ""
        if cmd == "mousemove":
            if args[0] == "--window":
                wx, wy = self.place(args[1])
                x, y = wx + int(args[2]), wy + int(args[3])
            else:
                x, y = int(args[0]), int(args[1])
            # a step on the way first, so the move is seen as one even when it stays put
            self.send(f"move {x + 1} {y}")
            self.send(f"move {x} {y}")
            self.pos = (x, y)
        elif cmd in ("click", "mousedown", "mouseup"):
            button = args[0]
            if button in ("4", "5"):  # the wheel, up or down: one event, as far as a notch scrolls on X11
                self.send(f"axis 0 {-120 if button == '4' else 120}")
            else:
                code = self.BUTTONS[button]
                if cmd in ("click", "mousedown"):
                    self.send(f"button {code} 1")
                if cmd in ("click", "mouseup"):
                    self.send(f"button {code} 0")
        elif cmd == "key":
            for combo in args:
                self.press(self.key_codes(combo))
        elif cmd in ("keydown", "keyup"):
            for c in self.key_codes(args[0]):
                self.send(f"key {c} {1 if cmd == 'keydown' else 0}")
        elif cmd == "type":
            text = args[-1]
            for ch in text:
                self.press(self.key_codes(ch))
        elif cmd == "search":
            self.places.clear()
            return "\n".join(self.search(args[args.index("--name") + 1], visible))
        elif cmd == "windowfocus":
            self.activate(args[0])
        elif cmd == "windowmove":
            # not needed (positions are asked of KWin), and on KWin 6 setting the geometry pins the size
            pass
        elif cmd == "getwindowgeometry":
            g = self.geometry(args[0]) or (0, 0, 0, 0)
            if g[2]:  # its corner as it is now, for the clicks after (a zone or a script may have moved it)
                self.places[args[0]] = ((g[0], g[1]), time.time())
            return f"Window {args[0]}\n  Position: {g[0]},{g[1]} (screen: 0)\n  Geometry: {g[2]}x{g[3]}"
        else:
            raise ValueError(f"no Wayland way to do xdotool {cmd}")
        return ""

    def search(self, pattern, visible):
        """The ids of the windows whose title matches."""
        # Archtoys' own windows without the desktop's frame: their contents start at the window's corner, as on Xvfb
        shown = " && !c.minimized" if visible else ""
        js = (f"const re = new RegExp({json.dumps(pattern)}); const ws = {self.WINDOWS}.filter(c => re.test(c.caption){shown});"
              " OUT(ws.map(c => String(c.internalId)).join(','));")
        return [i for i in self.script(js).split(",") if i]

    def activate(self, wid):
        self.script(self.find(wid) + f" if (w) workspace[{self.ACTIVE}] = w; OUT('ok');")

    def active(self):
        """The id of the window that has the keyboard, or ""."""
        return self.script(f"const a = workspace[{self.ACTIVE}]; OUT(a ? String(a.internalId) : '');")

    def minimized(self, wid):
        """True or False as KWin has it, None when there's no such window."""
        got = self.script(self.find(wid) + " OUT(w ? String(w.minimized) : 'none');")
        return {"true": True, "false": False}.get(got)

    def minimize(self, wid, on):
        """Minimized (on), or back and active."""
        if on:
            self.script(self.find(wid) + " if (w) w.minimized = true; OUT('ok');")
        else:
            self.script(self.find(wid) + f" if (w) {{ w.minimized = false; workspace[{self.ACTIVE}] = w; }} OUT('ok');")
        self.places.clear()

    def close_window(self, wid):
        self.places.clear()
        self.script(self.find(wid) + " if (w) w.closeWindow(); OUT('ok');")

    def draw(self):
        """The screen the app is handed when it takes a screenshot: the same squares, strip and text as on Xvfb."""
        from PIL import Image, ImageDraw
        img = Image.new("RGB", SCREEN, (0x40, 0x48, 0x50))
        d = ImageDraw.Draw(img)
        for name, rgb in SWATCHES.items():
            x, y = SWATCH_AT[name]
            d.rectangle([x, y, x + 119, y + 119], fill=rgb)
        for half, rgb in enumerate(STRIP):
            d.rectangle([STRIP_AT[0] + half * 100, STRIP_AT[1], STRIP_AT[0] + half * 100 + 99, STRIP_AT[1] + 59], fill=rgb)
        for overlay, at in self.overlays:
            img.paste(overlay, at)
        img.save(self.shot)


class GnomeShell(KDE):
    """The same, on a headless GNOME Shell: Mutter's RemoteDesktop for the
    mouse and keyboard (gnome-input.py), org.gnome.Shell.Eval for the
    windows (unsafe mode, from the CI-only extension)."""

    def no_overview(self):
        """The overview closed, if it's open: over everything, it takes the
        clicks meant for Archtoys and covers the wallpaper's squares."""
        wait_for(lambda: self.eval("Main.overview.visible && Main.overview.hide(); !Main.overview.visible") is True, 5, step=0.2)

    def __init__(self):
        for i, c in enumerate("1234567890"):
            self.KEYS[c] = 2 + i
        for row, start in (("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)):
            for i, c in enumerate(row):
                self.KEYS[c] = start + i
        for n in range(1, 11):
            self.KEYS[f"f{n}"] = 58 + n
        self.runtime = os.environ["XDG_RUNTIME_DIR"]
        self.log_path = os.path.join(self.runtime, "gnome-shell.log")
        self.shot = os.path.join(self.runtime, "screen.png")
        self.xdisplay = None
        self.places = {}
        self.overlays = []
        # a container has no logind: GNOME Shell needs one, a stand-in will do
        self.logind = None
        if run("gdbus", "introspect", "--system", "--dest", "org.freedesktop.login1",
               "--object-path", "/org/freedesktop/login1").returncode != 0:
            self.logind = subprocess.Popen([sys.executable, "-m", "dbusmock", "--system", "--template", "logind"],
                                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            wait_for(lambda: run("gdbus", "introspect", "--system", "--dest", "org.freedesktop.login1",
                                 "--object-path", "/org/freedesktop/login1").returncode == 0, 5, step=0.2)
        extensions = os.path.join(os.path.expanduser("~"), ".local", "share", "gnome-shell", "extensions")
        os.makedirs(extensions, exist_ok=True)
        here = os.path.dirname(os.path.abspath(__file__))
        shutil.rmtree(os.path.join(extensions, "archtoys-e2e@ci"), ignore_errors=True)
        shutil.copytree(os.path.join(here, "gnome-e2e-extension"), os.path.join(extensions, "archtoys-e2e@ci"))
        enabled = ["archtoys-e2e@ci"]
        if HELPER:
            # the helper as Archtoys installs it (Turn on is checked on its own)
            enabled.append(install_helper(extensions))
        run("gsettings", "set", "org.gnome.shell", "enabled-extensions", json.dumps(enabled).replace('"', "'"))
        run("gsettings", "set", "org.gnome.shell", "welcome-dialog-last-shown-version", "'999'")
        env = dict(os.environ)
        env.pop("DISPLAY", None)
        env.pop("WAYLAND_DISPLAY", None)
        # with XWayland, as a real session: Archtoys copies through the X11 clipboard
        self.shell = subprocess.Popen(["gnome-shell", "--headless", "--wayland", "--wayland-display", "wayland-e2e",
                                       *self.outputs_args()],
                                      stdout=open(self.log_path, "w"), stderr=subprocess.STDOUT, env=env)
        if not wait_for(lambda: self.eval("1") == 1, 30, step=0.5):
            raise SystemExit("GNOME Shell didn't start (or its Eval stayed off):\n" + open(self.log_path).read()[-3000:])
        version = run("gdbus", "call", "--session", "--dest", "org.gnome.Shell", "--object-path", "/org/gnome/Shell", "--method",
                      "org.freedesktop.DBus.Properties.Get", "org.gnome.Shell", "ShellVersion").stdout
        self.major = int(re.search(r"'(\d+)", version).group(1))
        # it opens the Overview once started, which would take the clicks: wait for that (slow machines)
        wait_for(lambda: self.eval("Main.layoutManager._startingUp") is False, 30, step=0.5)
        self.no_overview()
        self.xdisplay = self.eval("imports.gi.GLib.getenv('DISPLAY')")
        # XWayland lets in only who has GNOME's key to it
        if self.eval("imports.gi.GLib.getenv('XAUTHORITY')"):
            os.environ["XAUTHORITY"] = self.eval("imports.gi.GLib.getenv('XAUTHORITY')")
        os.environ.update(WAYLAND_DISPLAY=os.path.join(self.runtime, "wayland-e2e"), XDG_SESSION_TYPE="wayland",
                          XDG_CURRENT_DESKTOP="GNOME")
        os.environ.pop("DISPLAY", None)
        run("dbus-update-activation-environment", f"WAYLAND_DISPLAY={os.environ['WAYLAND_DISPLAY']}",
            "XDG_CURRENT_DESKTOP=GNOME", "XDG_SESSION_TYPE=wayland", f"XDG_RUNTIME_DIR={self.runtime}")
        # the portal started before the session said GNOME and fell back without screenshots: restart it GNOME's way
        stop_processes("xdg-desktop-portal")
        self.input = subprocess.Popen([sys.executable, os.path.join(here, "gnome-input.py")],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.pos = (0, 0)
        self.draw()
        self.send("move 5 5")
        # GNOME 51 makes the session's keyboard on its first key and drops that key (issue #80): Shift
        # tapped until GNOME says it's held, so the checks' first Esc isn't the one lost (v1.3.6: not a second)
        shift = lambda: (self.eval("global.get_pointer()[2]") or 0) & 1
        for _ in range(5):
            self.send("key 42 1")
            held = wait_for(shift, 2)
            self.send("key 42 0")
            if not wait_for(lambda: not shift(), 2):
                raise SystemExit("GNOME still has Shift held after it was let go")
            if held:
                break
        else:
            raise SystemExit("GNOME never saw the keyboard: 5 Shift taps and none held")

    def outputs_args(self):
        return ["--virtual-monitor", f"{SCREEN[0]}x{SCREEN[1]}"]

    def close(self):
        self.input.terminate()
        self.shell.terminate()
        try:
            self.shell.wait(10)
        except subprocess.TimeoutExpired:
            self.shell.kill()
        if self.logind:
            # gone for sure: the next session looks for a logind and must not find this one dying
            self.logind.terminate()
            self.logind.wait(10)

    def eval(self, js):
        """Runs JavaScript in GNOME Shell; what it gives back (from JSON), or None."""
        from gi.repository import Gio, GLib
        if not hasattr(self, "bus"):
            self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        try:
            ok, out = self.bus.call_sync("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval",
                                         GLib.Variant("(s)", (js,)), GLib.VariantType("(bs)"), Gio.DBusCallFlags.NONE,
                                         10000, None).unpack()
        except GLib.Error:
            return None
        if not ok or not out:
            return None
        try:
            return json.loads(out)
        except ValueError:
            return out

    WINDOWS = "global.get_window_actors().map(a => a.meta_window)"
    # GNOME draws no title bars for Wayland apps and Archtoys draws no frame: contents start at the window's corner
    TITLE_BAR = 0

    def find(self, wid):
        return f"const w = {self.WINDOWS}.find(c => String(c.get_stable_sequence()) === '{wid}');"

    def geometry(self, wid):
        got = self.eval(f"(() => {{ {self.find(wid)} if (!w) return null; const g = w.get_frame_rect();"
                        " return [g.x, g.y, g.width, g.height, w.get_title(), w.is_fullscreen()]; })()")
        if not got:
            return None
        x, y, w, h, title, full = got
        bar = self.TITLE_BAR if title == "Archtoys" and not full else 0
        return x, y + bar, w, h - bar

    def pixel(self, x, y):
        """A pixel of the screen (GNOME Shell takes screenshots, headless too)."""
        from PIL import Image
        path = os.path.join(self.runtime, "pixel.png")
        run("gdbus", "call", "--session", "--dest", "org.gnome.Shell.Screenshot", "--object-path", "/org/gnome/Shell/Screenshot",
            "--method", "org.gnome.Shell.Screenshot.Screenshot", "false", "false", path)
        with Image.open(path) as img:
            return img.convert("RGB").getpixel((x, y))

    def clipboard(self, mime=None):
        """What is on GNOME's clipboard (wl-paste needs a protocol GNOME doesn't have): text, or a picture's bytes."""
        import base64
        self.eval("global._e2eClip = undefined; true")
        if mime:
            self.eval("imports.gi.St.Clipboard.get_default().get_content(imports.gi.St.ClipboardType.CLIPBOARD, "
                      f"{json.dumps(mime)}, (c, bytes) => {{ global._e2eClip = bytes ? imports.gi.GLib.base64_encode(bytes.get_data()) : ''; }}); true")
        else:
            self.eval("imports.gi.St.Clipboard.get_default().get_text(imports.gi.St.ClipboardType.CLIPBOARD, "
                      "(c, text) => { global._e2eClip = text || ''; }); true")
        got = wait_for(lambda: self.eval("global._e2eClip === undefined ? null : [global._e2eClip]"), 3, step=0.05)
        if not got:
            return b"" if mime else ""
        return base64.b64decode(got[0]) if mime else got[0]

    def search(self, pattern, visible):
        shown = " && !c.minimized" if visible else ""
        got = self.eval(f"(() => {{ const re = new RegExp({json.dumps(pattern)});"
                        f" return {self.WINDOWS}.filter(c => re.test(c.get_title() || ''){shown}).map(c => String(c.get_stable_sequence())); }})()")
        return got or []

    def activate(self, wid):
        self.eval(f"(() => {{ {self.find(wid)} if (w) Main.activateWindow(w); return true; }})()")

    def active(self):
        return self.eval("(() => { const w = global.display.focus_window; return w ? String(w.get_stable_sequence()) : ''; })()") or ""

    def minimized(self, wid):
        return self.eval(f"(() => {{ {self.find(wid)} return w ? w.minimized : null; }})()")

    def minimize(self, wid, on):
        how = "w.minimize()" if on else "{ w.unminimize(); Main.activateWindow(w); }"
        self.eval(f"(() => {{ {self.find(wid)} if (w) {how}; return true; }})()")
        self.places.clear()

    def close_window(self, wid):
        self.places.clear()
        self.eval(f"(() => {{ {self.find(wid)} if (w) w.delete(global.get_current_time()); return true; }})()")


class GnomeX11(GnomeShell):
    """GNOME Shell as the window manager of the virtual X screen. It paints
    its own wallpaper over the X screen's background, so the squares and the
    text to pick and read are the wallpaper here."""

    def __init__(self):
        self.runtime = os.environ["XDG_RUNTIME_DIR"]
        self.log_path = os.path.join(self.runtime, "gnome-shell.log")
        self.shot = os.path.join(self.runtime, "screen.png")
        self.overlays = []
        self.drawn = 0
        self.logind = None
        if run("gdbus", "introspect", "--system", "--dest", "org.freedesktop.login1",
               "--object-path", "/org/freedesktop/login1").returncode != 0:
            self.logind = subprocess.Popen([sys.executable, "-m", "dbusmock", "--system", "--template", "logind"],
                                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            wait_for(lambda: run("gdbus", "introspect", "--system", "--dest", "org.freedesktop.login1",
                                 "--object-path", "/org/freedesktop/login1").returncode == 0, 5, step=0.2)
        extensions = os.path.join(os.path.expanduser("~"), ".local", "share", "gnome-shell", "extensions")
        os.makedirs(extensions, exist_ok=True)
        here = os.path.dirname(os.path.abspath(__file__))
        shutil.rmtree(os.path.join(extensions, "archtoys-e2e@ci"), ignore_errors=True)
        shutil.copytree(os.path.join(here, "gnome-e2e-extension"), os.path.join(extensions, "archtoys-e2e@ci"))
        run("gsettings", "set", "org.gnome.shell", "enabled-extensions", "['archtoys-e2e@ci']")
        run("gsettings", "set", "org.gnome.shell", "welcome-dialog-last-shown-version", "'999'")
        run("gsettings", "set", "org.gnome.desktop.background", "picture-options", "'wallpaper'")
        # no banners: "System was put in unsafe mode" (the Eval the checks use) would cover the Pick button
        run("gsettings", "set", "org.gnome.desktop.notifications", "show-banners", "false")
        self.shell = subprocess.Popen(["gnome-shell", "--x11", "--replace"], stdout=open(self.log_path, "w"),
                                      stderr=subprocess.STDOUT, env=dict(os.environ, XDG_SESSION_TYPE="x11"))
        if not wait_for(lambda: self.eval("1") == 1, 30, step=0.5):
            raise SystemExit("GNOME Shell (X11) didn't start:\n" + open(self.log_path).read()[-3000:])
        # GNOME opens the overview when its startup is done: wait for that (slow machines), then hide it
        wait_for(lambda: self.eval("Main.layoutManager._startingUp") is False, 30, step=0.5)
        self.no_overview()
        self.input = None

    def close(self):
        self.shell.terminate()
        try:
            self.shell.wait(10)
        except subprocess.TimeoutExpired:
            self.shell.kill()
        if self.logind:
            # gone for sure: the next session looks for a logind and must not find this one dying
            self.logind.terminate()
            self.logind.wait(10)

    def draw(self):
        """The squares (and any text) as the wallpaper, 1:1 from the top left corner."""
        super().draw()
        self.drawn += 1
        path = os.path.join(self.runtime, f"wallpaper-{self.drawn}.png")  # a new name: GNOME keeps a loaded picture
        shutil.copy(self.shot, path)
        run("gsettings", "set", "org.gnome.desktop.background", "picture-uri", f"'file://{path}'")
        # until GNOME shows it, not a guessed second: a pick reads the screen
        x, y = SWATCH_AT["blue"]
        wait_for(lambda: self.pixel(x + 60, y + 60) == SWATCHES["blue"], 5, step=0.25)
        return self


def stop_processes(name):
    """Ends every process whose program starts with `name` (no pkill in a bare container)."""
    import signal
    for pid in os.listdir("/proc"):
        try:
            with open(f"/proc/{pid}/comm") as f:
                if f.read().strip().startswith(name[:15]):
                    os.kill(int(pid), signal.SIGTERM)
        except (OSError, ValueError):
            continue


def install_helper(extensions):
    """The Archtoys helper (gnome-extension/), as Archtoys writes it. Its uuid."""
    with open(os.path.join(REPO, "gnome-extension", "metadata.json")) as f:
        meta = json.load(f)
    with open(os.path.join(REPO, "Cargo.toml")) as f:
        version = next(l.split('"')[1] for l in f if l.startswith("version"))
    folder = os.path.join(extensions, meta["uuid"])
    os.makedirs(folder, exist_ok=True)
    meta["version-name"] = version
    with open(os.path.join(folder, "metadata.json"), "w") as f:
        json.dump(meta, f)
    for name in ("extension.js", "awake-symbolic.svg"):
        shutil.copy(os.path.join(REPO, "gnome-extension", name), folder)
    return meta["uuid"]


wl = None  # the Wayland desktop: KDE() or GnomeShell()


def test(area, name):
    """Decorator: runs the check now, records ok / failed / skipped, never stops."""
    def wrap(fn):
        if not wanted(area):
            return fn
        try:
            outcome = fn()
            if outcome is None:
                outcome = (True, "")
            ok, detail = outcome if isinstance(outcome, tuple) else (bool(outcome), "")
            ok = bool(ok)  # a check may hand back what it waited for (a list of windows, a color)
        except Skip as skip:
            ok, detail = None, str(skip)
        except Exception as err:  # a failed check must not stop the others
            ok, detail = False, f"{type(err).__name__}: {err}"
        results.append((area, name, ok, detail))
        mark = {True: "PASS", False: "FAIL", None: "SKIP"}[ok]
        print(f"[{mark}] {area}: {name}" + (f" ({detail})" if detail else ""), flush=True)
        return fn
    return wrap


def wanted(*areas):
    return not ONLY or any(ONLY in a.lower() for a in areas)


class Skip(Exception):
    pass


def skipped(area, name, why):
    """A check that doesn't run on this desktop, listed as skipped with why."""
    if not wanted(area):
        return
    results.append((area, name, None, why))
    print(f"[SKIP] {area}: {name} ({why})", flush=True)


def not_on_kwin6(why):
    """A check a headless KWin 6 fails for a reason still to be found: skipped, with why.
    E2E_TRY_KWIN6=1 runs them anyway (v0.8.1: the sidebar's ruler passes again; the window
    keeping KWin's first size isn't Archtoys' window script, tried without it)."""
    if WAYLAND and not GNOME and wl.major >= 6 and not os.environ.get("E2E_TRY_KWIN6"):
        raise Skip(f"headless KWin 6: {why} (Plasma 5 and X11 pass it)")


# a busy CI machine is slow, not broken: every wait may take SLOW times its limit,
# but ends once met, so only a failing check takes longer
SLOW = float(os.environ.get("E2E_SLOW", "4"))

# the app's log (ARCHTOYS_DEBUG_POINTER): a pointer place the frozen screen got, and a Color Picker
# pick's outcome, so a check waits for what happened and not for a time (v1.3.6)
POINTER_LINE = re.compile(r"freeze picker: pointer event: window \d+ at \((-?[\d.]+), (-?[\d.]+)\).*laid out (true|false)")
PICK_LINE = re.compile(r"picker: (picked #([0-9A-F]{6})|cancelled)$")


def image_size(path):
    """A picture's size once it can be read whole, else None (still being written)."""
    try:
        from PIL import Image
        with Image.open(path) as img:
            img.load()
            return img.size
    except Exception:
        return None


def wait_for(predicate, timeout=5.0, step=0.1):
    """`predicate()` until it's true, up to timeout x SLOW seconds. Asked once
    more after the limit too: a slow question (a KWin script) once used the
    whole limit and never got a second look."""
    end = time.time() + timeout * SLOW
    while True:
        last = predicate()
        if last or time.time() >= end:
            return last
        time.sleep(step)


class App:
    """One Archtoys run with its own profile (HOME)."""

    def __init__(self, config=None, extra_env=None, args=(), real_screen=False, program=None):
        self.home = tempfile.mkdtemp(prefix="archtoys-e2e-")
        os.makedirs(self.config_dir, exist_ok=True)
        if (GNOME or GNOME_X11) and (config or {}).get("gnome_card_shown") is None:
            # GNOME's first-start card (its own check) would cover the window
            config = dict(config or {}, gnome_card_shown=True)
        if WAYLAND and not GNOME and (config or {}).get("reduce_motion") is None:
            # KDE: no pixels to see a fade or a slide end, so none (Reduce motion ends every animation at once, v1.3.6)
            config = dict(config or {}, reduce_motion=True)
        if config is not None:
            with open(self.config_path, "w") as f:
                json.dump(config, f)
        # Report a problem opens a browser: a fake xdg-open keeps the link
        self.bin_dir = os.path.join(self.home, "bin")
        os.makedirs(self.bin_dir)
        with open(os.path.join(self.bin_dir, "xdg-open"), "w") as f:
            f.write(f'#!/bin/sh\nprintf "%s\\n" "$1" >> "{self.home}/opened.txt"\n')
        os.chmod(os.path.join(self.bin_dir, "xdg-open"), 0o755)
        # its own runtime folder: else a running Archtoys holds the one-copy lock and this copy hands over and quits
        runtime = tempfile.mkdtemp(prefix="archtoys-e2e-run-")
        os.chmod(runtime, 0o700)
        self.env = dict(os.environ, HOME=self.home, DISPLAY=DISPLAY_NUM, XDG_SESSION_TYPE="x11",
                        XDG_RUNTIME_DIR=runtime, XDG_CURRENT_DESKTOP="GNOME" if GNOME_X11 else "",
                        PATH=self.bin_dir + ":" + os.environ["PATH"], ARCHTOYS_HOTKEY_BACKEND="x11",
                        # no real update check: a newer release's bubble would cover the bar
                        ARCHTOYS_UPDATE_API="file:///nonexistent/release.json",
                        # no keyring here: the text history is sealed with a test key (vault.rs)
                        ARCHTOYS_TEST_VAULT_KEY="archtoys-e2e-test-key",
                        # the lines the checks wait for: where the frozen screen saw the pointer, a pick's
                        # outcome, the X11 picker's grab and more (ci_note in main.rs, v1.3.6)
                        ARCHTOYS_DEBUG_POINTER="1")
        self.env.pop("WAYLAND_DISPLAY", None)
        if WAYLAND:
            # KDE Plasma or GNOME: the app's own Wayland window and the desktop's shortcuts, and the screen it sees is wl.shot
            self.env.update(XDG_SESSION_TYPE="wayland", XDG_CURRENT_DESKTOP="GNOME" if GNOME else "KDE",
                            WAYLAND_DISPLAY=os.environ["WAYLAND_DISPLAY"], ARCHTOYS_TEST_SCREENSHOT=wl.shot)
            self.env.pop("ARCHTOYS_HOTKEY_BACKEND", None)
            if wl.xdisplay:
                self.env["DISPLAY"] = wl.xdisplay
            else:
                self.env.pop("DISPLAY", None)
        # its own profile: GitHub's runners set these, and the app would save outside HOME
        for name in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"):
            self.env.pop(name, None)
        self.env.update(extra_env or {})
        if real_screen:  # the desktop takes the screenshot, not the test
            self.env.pop("ARCHTOYS_TEST_SCREENSHOT", None)
        if GNOME:
            # GNOME's settings as the session has them (dconf reads them from the home folder)
            os.symlink(os.path.join(os.path.expanduser("~"), ".config", "dconf"), os.path.join(self.home, ".config", "dconf"))
        # GNOME's log out (Turn on): a stand-in keeps the call
        with open(os.path.join(self.bin_dir, "gnome-session-quit"), "w") as f:
            f.write(f'#!/bin/sh\nprintf "%s\\n" "$*" >> "{self.home}/logged-out.txt"\n')
        os.chmod(os.path.join(self.bin_dir, "gnome-session-quit"), 0o755)
        self.log = open(os.path.join(self.home, "app.log"), "w")
        # `program`: the same binary from another place (a tarball's folder)
        self.proc = subprocess.Popen([program or BIN, *args], env=self.env, stdout=self.log, stderr=subprocess.STDOUT)
        # the frozen screen's pointer places are in logical pixels
        self.scale = float(self.env.get("SLINT_SCALE_FACTOR") or 1)
        self.pick_since = self.frozen_since = None
        self.why_not = ""
        self.win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys$").split("\n")[0], 10)
        if self.win:
            xdo("windowmove", self.win, 0, 0)
            self.focus()
            settled(self.win)  # drawn, and its pages done fading in

    def focus(self):
        """The keyboard to the window (a desktop does it on a click; Xvfb has no desktop)."""
        xdo("windowfocus", "--sync", self.win)

    config_dir = property(lambda self: os.path.join(self.home, ".config", "archtoys-color-picker"))
    config_path = property(lambda self: os.path.join(self.config_dir, "config.json"))

    def config(self):
        try:
            with open(self.config_path) as f:
                return json.load(f)
        except (OSError, ValueError):
            return {}

    def output(self):
        self.log.flush()
        with open(os.path.join(self.home, "app.log")) as f:
            return f.read()

    def geometry(self):
        self.refind()
        return window_box(self.win)

    def refind(self):
        """GNOME without the helper: a hidden window is gone, and Archtoys shows a new one."""
        if GNOME and not wl.geometry(self.win):
            self.win = (wl.search("^Archtoys$", True) or [self.win])[0]
            wl.places.clear()

    def settle(self, limit=5.0):
        """X11: wait until the window is shown and stays put. Shown again (after
        the frozen screen), it's mapped first and then moved and sized: a click
        in between lands somewhere else, more often the busier the machine is."""
        if WAYLAND:
            return
        last, end = None, time.time() + limit * SLOW
        while time.time() < end:
            shown = str(self.win) in xdo("search", "--onlyvisible", "--name", "^Archtoys$").split()
            now = self.geometry() if shown else None
            if now and now == last:
                return
            last = now
            time.sleep(0.2)

    def click(self, x, y, button=1, wait=0.6, settle=False):
        """A click in the window. settle: it changes the window's picture (a page or a panel opens),
        and returns once that is drawn and still: the next click can't land mid-slide."""
        self.come_back()
        self.refind()
        if GNOME or GNOME_X11:
            wl.no_overview()
        self.settle()
        # relative to the window itself: a window manager's title bar doesn't shift it
        xdo("mousemove", "--window", self.win, x, y)
        time.sleep(0.4)  # rest on it first, like a hand: some buttons react to the hover
        before = window_picture(self.win) if settle else None
        xdo("click", button)
        if settle:
            if settled(self.win, before) is None:
                raise AssertionError(f"the window didn't change and hold still after the click at ({x}, {y})")
            return
        time.sleep(wait)

    def key(self, *keys, wait=0.4):
        self.come_back()
        self.focus()
        for k in keys:
            xdo("key", "--clearmodifiers", k)
            time.sleep(0.08)
        time.sleep(wait)

    def type(self, text, wait=0.5):
        self.come_back()
        self.focus()
        xdo("type", "--delay", "40", text)
        time.sleep(wait)

    def pixel(self, x, y):
        self.come_back()
        if WAYLAND:
            wx, wy, _, _ = self.geometry()
        else:
            # where the window is on the screen (xdotool's place is off by the title bar a window manager adds)
            d = display.Display(DISPLAY_NUM)
            at = d.create_resource_object("window", int(self.win)).translate_coords(d.screen().root, 0, 0)
            d.close()
            wx, wy = -at.x, -at.y
        return screen_pixel(wx + x, wy + y)

    def shot(self, name):
        if SHOTS and (GNOME or not WAYLAND):
            path = os.path.join(REPO, f"e2e-{name}.png")
            if GNOME:
                run("gdbus", "call", "--session", "--dest", "org.gnome.Shell.Screenshot", "--object-path",
                    "/org/gnome/Shell/Screenshot", "--method", "org.gnome.Shell.Screenshot.Screenshot", "false", "false", path)
            else:
                run("import", "-display", DISPLAY_NUM, "-window", "root", path)
            print(f"  (saved {path})")

    def step_aside(self):
        """Wayland: the main window minimized before a frozen screen opens. On
        KDE Archtoys fades it instead of hiding it, and a headless KWin never
        gives back the drawing buffers of a window covered by another (it
        composites nothing), so the app would wait on its next redraw. The
        pick itself is what's checked; it starts the way a hotkey or a desktop
        shortcut starts it, with the window out of the way."""
        if WAYLAND:
            self.refind()  # GNOME: shown again after a frozen screen, it's a new window (v1.3.6)
            if wl.minimized(self.win) is None:
                print("  (Archtoys' main window isn't on screen: already out of the way)", flush=True)
                return True
            wl.minimize(self.win, True)
            self.aside = True
            if not wait_for(lambda: wl.minimized(self.win) is True, 5):
                self.why_not = f"the window wasn't minimized (minimized {wl.minimized(self.win)})"
                return False
        return True

    def come_back(self):
        """Wayland: the window stepped aside comes back (the user would click it in the task bar)."""
        if WAYLAND and getattr(self, "aside", False):
            self.aside = False
            before = window_picture(self.win)  # GNOME: the desktop where it is, while it's minimized
            self.refind()  # GNOME: shown again after a frozen screen, it's a new window (v1.3.6)
            wl.minimize(self.win, False)

            def back():
                self.refind()
                return wl.minimized(self.win) is False and wl.active() == str(self.win)
            if not wait_for(back, 5):
                raise AssertionError(f"the window didn't come back with the keyboard (minimized {wl.minimized(self.win)}, active {wl.active()!r})")
            # GNOME: the window takes clicks only once it's drawn again
            if GNOME and settled(self.win, before) is None:
                raise AssertionError("the window came back but was never drawn again")

    def desktop_keys(self):
        """Wayland: did the desktop give Archtoys its hotkeys? Plasma 5.27's
        portal can't tell which app asks unless it was started from the app
        menu, so it assigns no keys (it says "")."""
        if GNOME:
            return False  # GNOME 46 gives apps no global shortcuts (its portal has none before GNOME 48)
        out = self.output()
        return not WAYLAND or ('desktop shortcut for pick-color is ""' not in out and "so no hotkeys" not in out)

    def mark(self):
        """Where the log is now: a wait for a line after it can't be met by one from before."""
        return len(self.output())

    def said(self, since, test, limit=5):
        """The first line of the log after `since` that test() accepts, or None when none came in the wait."""
        return wait_for(lambda: next((l for l in self.output()[since:].splitlines() if test(l)), None), limit)

    def picker_up(self, since, limit=8):
        """Waits for the picker started after `since`: the frozen screen laid out over its screenshot
        (it says so) and its window shown, or on X11 the live picker holding the mouse and the keys (it
        says so, v1.3.6: its see-through shield shows first, and a click before the grab went past it).
        Returns its windows ([] when it didn't open, why in why_not)."""
        line = self.said(since, lambda l: l.startswith("freeze picker: ready after") or l == "x11 picker: grabbed", limit)
        if not line:
            self.why_not = f"no frozen screen ready and no X11 grab within {limit * SLOW:.0f} s"
            print(f"  (the picker didn't open: {self.why_not})", flush=True)
            return []
        self.pick_since = since
        title = "^Archtoys Picker Shield$" if line == "x11 picker: grabbed" else "^Archtoys Picker$"
        self.frozen_since = None if line == "x11 picker: grabbed" else since
        wins = wait_for(lambda: xdo("search", "--onlyvisible", "--name", title).split(), limit) or []
        if not wins:
            self.why_not = f"it said it's up ({line!r}) but no window titled {title} was shown"
        return wins

    def ready(self, wins, what):
        """The picker's windows (picker_up), or the check fails. A frozen screen gets the keyboard too:
        a key before went to another window (v1.3.6)."""
        if not wins:
            raise AssertionError(f"the {what} didn't open ({self.why_not}): " + self.output()[-300:])
        if self.frozen_since is None:
            return wins  # X11's live picker grabbed the keys
        win = wins[0]
        if not WAYLAND:
            xdo("windowfocus", "--sync", win)
        elif wl.active() != str(win):
            wl.activate(win)
            if not wait_for(lambda: wl.active() == str(win), 5):
                raise AssertionError(f"the {what}'s window never got the keyboard (the active window is {wl.active()!r})")
        return wins

    def aim(self, x, y, seen=True):
        """The pointer to (x, y) on the screen. With a frozen screen up, returns once Archtoys said it
        saw it there (laid out): a click or a key before used the place the desktop gave when the window
        opened, on GNOME about 19 px off (v1.3.6). X11's live picker asks the X server at the click.
        seen=False where the frozen screen doesn't say (its toolbars, a text or screenshot capture's drag,
        which Slint follows itself): there the moves go first and the click or key after them, in order."""
        waits = self.frozen_since is not None and seen

        def there(px, py):
            lx, ly = px / self.scale, py / self.scale

            def test(line):
                got = POINTER_LINE.search(line)
                return bool(got) and got.group(3) == "true" and abs(float(got.group(1)) - lx) < 0.5 and abs(float(got.group(2)) - ly) < 0.5
            return test
        # a step first, on every desktop (a move to where it already is sends nothing), seen before the
        # move on: Slint tells a move once a frame, and a step and back within one told nothing (v1.3.6)
        sx = x + 1 if x < 100 else x - 1
        since = self.mark()
        xdo("mousemove", sx, y)
        if waits:
            self.said(since, there(sx, y))
        since = self.mark()
        xdo("mousemove", x, y)
        if not waits:
            return
        lx, ly = x / self.scale, y / self.scale
        if not self.said(since, there(x, y)):
            tail = self.output()[-300:]
            # closed, so the next check doesn't start with it in the way
            xdo("key", "Escape")
            wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker"), 6)
            self.frozen_since = None
            raise AssertionError(f"Archtoys never said it saw the pointer at ({lx:.2f}, {ly:.2f}) on the frozen screen: " + tail)

    def outcome(self):
        """This pick's outcome line, once the picker is gone: "cancelled" or "picked #RRGGBB". None came:
        Esc closes what's left (so the next check starts clean) and the check fails."""
        line = self.said(self.pick_since or 0, PICK_LINE.match)
        gone = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker"), 6)
        self.frozen_since = None
        if not line:
            xdo("key", "Escape")
            raise AssertionError("the pick never ended (no 'picked' or 'cancelled' line): " + self.output()[-300:])
        if not gone:
            raise AssertionError(f"the pick ended ({line}) but its window stayed shown")
        return line

    def picked(self):
        """The color this pick picked, or the check fails."""
        line = self.outcome()
        got = PICK_LINE.match(line).group(2)
        if not got:
            raise AssertionError(f"nothing was picked ({line})")
        return tuple(int(got[k:k + 2], 16) for k in (0, 2, 4))

    def start_toy(self, keys, flag):
        """A toy by its hotkey, or (Wayland without hotkeys) the way a desktop
        shortcut starts it: `archtoys --measure` and so on. Returns once its
        frozen screen is up (its windows, [] when it didn't open)."""
        since = self.mark()
        if not self.step_aside():
            return []
        if self.desktop_keys():
            xdo("key", "--clearmodifiers", keys)
        else:
            subprocess.run([BIN, flag], env=self.env, timeout=10)
        return self.picker_up(since)

    def start_pick(self):
        """The Pick button (X11), or `archtoys --pick` with the window aside
        (Wayland, see step_aside). Returns once the picker is up."""
        since = self.mark()
        if WAYLAND:
            if not self.step_aside():
                return []
            subprocess.run([BIN, "--pick"], env=self.env, timeout=10)
        else:
            self.click(*AT["pick"], wait=0)
        return self.picker_up(since)

    def running(self):
        return self.proc.poll() is None

    def quit(self):
        self.proc.terminate()
        try:
            self.proc.wait(5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        self.log.close()


_x = None


def screen_pixel(x, y):
    if GNOME:
        return wl.pixel(x, y)
    if WAYLAND:
        raise Skip("a headless KWin or GNOME Shell can't read pixels off the screen (no screenshots without a GPU)")
    global _x
    if _x is None:
        _x = display.Display(DISPLAY_NUM)
    raw = _x.screen().root.get_image(x, y, 1, 1, X.ZPixmap, 0xFFFFFFFF).data
    return raw[2], raw[1], raw[0]  # BGRX


def picture(win, part=None):
    """X11: the window's picture as the screen shows it (raw bytes), or of `part` (x, y, w, h in the window)."""
    screen_pixel(0, 0)  # opens the display
    w = _x.create_resource_object("window", int(win))
    at = w.translate_coords(_x.screen().root, 0, 0)
    g = w.get_geometry()
    px, py, pw, ph = part or (0, 0, g.width, g.height)
    x, y = max(0, px - at.x), max(0, py - at.y)
    width, height = min(pw, g.width - px, SCREEN[0] - x), min(ph, g.height - py, SCREEN[1] - y)
    return _x.screen().root.get_image(x, y, width, height, X.ZPixmap, 0xFFFFFFFF).data


def gnome_picture(win, part=None):
    """GNOME (Wayland): the window's picture as GNOME Shell shows it (raw RGBX bytes), or of `part`."""
    from PIL import Image
    g = wl.geometry(win)
    if not g:
        return None
    px, py, pw, ph = part or (0, 0, g[2], g[3])
    path = os.path.join(wl.runtime, "area.png")
    out = run("gdbus", "call", "--session", "--dest", "org.gnome.Shell.Screenshot", "--object-path", "/org/gnome/Shell/Screenshot",
              "--method", "org.gnome.Shell.Screenshot.ScreenshotArea", str(g[0] + px), str(g[1] + py), str(pw), str(ph), "false", path)
    if out.returncode != 0:
        return None
    with Image.open(path) as img:
        return img.convert("RGBX").tobytes()


def window_picture(win, part=None):
    """The window's picture where there are pixels to read (X11, GNOME), else None (KDE)."""
    try:
        return gnome_picture(win, part) if GNOME else None if WAYLAND else picture(win, part)
    except Exception:  # not mapped yet, or gone
        return None


def settled(win, before=None, limit=5.0, part=None):
    """Waits until the window's picture has changed from `before` (when
    given) and then holds still, two looks 0.2 s apart the same, and isn't
    blank. A click on a page still fading in, or on a list still scrolling,
    lands somewhere else. X11 reads the screen, GNOME takes screenshots. KDE
    has no pixels to read: there Reduce motion is on (App), so nothing fades
    or slides and the next input comes after the one before (v1.3.6).
    Returns the picture, or None when it never settled."""
    if WAYLAND and not GNOME:
        return b"kde"
    last, end = None, time.time() + limit * SLOW
    while time.time() < end:
        now = window_picture(win, part)
        if now and now == last and now != before and len({now[i:i + 3] for i in range(0, len(now), 4 * 997)}) > 1:
            return now
        last = now
        time.sleep(0.2)
    print(f"  (the window's picture didn't settle within {limit * SLOW:.0f} s)", flush=True)
    return None


def clipboard():
    if GNOME:
        return wl.clipboard()
    if WAYLAND:
        try:
            return run("wl-paste", "--no-newline", timeout=3).stdout
        except subprocess.TimeoutExpired:
            return ""
    try:
        return run("xclip", "-display", DISPLAY_NUM, "-o", "-selection", "clipboard", timeout=3).stdout
    except subprocess.TimeoutExpired:
        return ""


NOTHING = "(nothing copied yet)"


def fresh_clipboard():
    """A text on the clipboard no check copies, so a wait for what a copy gives can't be met by an
    earlier copy of the same (v1.3.6). Fails the check when it can't be set."""
    if GNOME:
        wl.eval(f"imports.gi.St.Clipboard.get_default().set_text(imports.gi.St.ClipboardType.CLIPBOARD, {json.dumps(NOTHING)}); true")
    elif WAYLAND:
        subprocess.run(["wl-copy", NOTHING], timeout=5)
    else:
        subprocess.run(["xclip", "-display", DISPLAY_NUM, "-selection", "clipboard"], input=NOTHING, text=True, timeout=3)
    if not wait_for(lambda: clipboard() == NOTHING, 3):
        raise AssertionError(f"the clipboard couldn't be emptied (it has {clipboard()!r})")


def held_by_another(key, mods):
    """X11: whether another program (Archtoys) grabbed this key with these modifiers (X.ControlMask and
    so on): the server refuses a second grab. The key can't reach Archtoys when it's not held."""
    from Xlib import XK, error
    d = display.Display(DISPLAY_NUM)
    try:
        code = d.keysym_to_keycode(XK.string_to_keysym(key))
        refused = error.CatchError(error.BadAccess)
        d.screen().root.grab_key(code, mods, False, X.GrabModeAsync, X.GrabModeAsync, onerror=refused)
        d.sync()
        if refused.get_error():
            return True
        d.screen().root.ungrab_key(code, mods)
        d.sync()
        return False
    finally:
        d.close()


def pointer_to(x, y):
    """X11: the pointer moved the way a mouse moves it, with XInput 2's raw
    motion (xdotool's mousemove warps it, which sends none)."""
    screen_pixel(0, 0)  # opens the display
    xtest.fake_input(_x, X.MotionNotify, x=x, y=y)
    _x.sync()


def client_box(win):
    """X11: a window's own place and size on the screen (xdotool's
    getwindowgeometry counts the window manager's frame twice)."""
    screen_pixel(0, 0)
    w = _x.create_resource_object("window", int(win))
    g = w.get_geometry()
    at = w.translate_coords(_x.screen().root, 0, 0)
    return -at.x, -at.y, g.width, g.height


def window_box(win):
    """A window's place and size (x, y, w, h), as xdotool (or the Wayland desktop) gives them."""
    out = xdo("getwindowgeometry", win)
    pos = out.split("Position: ")[1].split(" ")[0].split(",")
    size = out.split("Geometry: ")[1].split("x")
    return int(pos[0]), int(pos[1]), int(size[0]), int(size[1])


def shown_windows(title):
    return xdo("search", "--onlyvisible", "--name", f"^{title}$").split()


def close_all(title):
    """Every shown window with that title closed (their close buttons). True once none is shown."""
    for w in shown_windows(title):
        close_window(w)
    return wait_for(lambda: not shown_windows(title), 4)


def active_window():
    """X11: the window the window manager says is active (_NET_ACTIVE_WINDOW), as a string like xdotool's."""
    screen_pixel(0, 0)  # opens the display
    p = _x.screen().root.get_full_property(_x.intern_atom("_NET_ACTIVE_WINDOW"), X.AnyPropertyType)
    return str(p.value[0]) if p is not None and len(p.value) else None


class OtherWindow:
    """X11: a plain window of another program, for windows sharing a zone."""

    def __init__(self, title):
        self.d = display.Display(DISPLAY_NUM)
        s = self.d.screen()
        self.w = s.root.create_window(200, 150, 600, 400, 0, s.root_depth, X.InputOutput, X.CopyFromParent,
                                      background_pixel=s.white_pixel)
        self.w.set_wm_name(title)
        self.w.map()
        self.d.sync()
        self.id = str(self.w.id)
        wait_for(lambda: self.id in shown_windows(title), 4)

    def close(self):
        self.w.destroy()
        self.d.sync()
        self.d.close()


def text_width(text, size, font="IBMPlexSans-Regular.ttf"):
    """How wide Slint lays out `text` in the app's own font (ui/fonts), in pixels."""
    try:
        from PIL import ImageFont
        return ImageFont.truetype(os.path.join(REPO, "ui", "fonts", font), size).getlength(text)
    except Exception:
        return 0.56 * size * len(text)  # IBM Plex Sans' usual width


def window_manager_up():
    """X11: a window manager runs (it sets _NET_SUPPORTING_WM_CHECK on the screen once it manages it)."""
    screen_pixel(0, 0)  # opens the display
    return _x.screen().root.get_full_property(_x.intern_atom("_NET_SUPPORTING_WM_CHECK"), X.AnyPropertyType) is not None


def close_window(win):
    """The window's close button, the way a desktop sends it (WM_DELETE_WINDOW)."""
    if WAYLAND:
        return wl.close_window(win)
    from Xlib import protocol
    d = display.Display(DISPLAY_NUM)
    w = d.create_resource_object("window", int(win))
    proto, delete = d.intern_atom("WM_PROTOCOLS"), d.intern_atom("WM_DELETE_WINDOW")
    w.send_event(protocol.event.ClientMessage(window=w, client_type=proto, data=(32, [delete, X.CurrentTime, 0, 0, 0])),
                 event_mask=X.NoEventMask)
    # sync, not flush: right after a flush a busy server can drop the connection
    # before the close reaches Archtoys (the v1.0.0 CI flake, 3 in 20 under load)
    d.sync()
    d.close()


# colored squares painted into the screen's background (the X server keeps it), not windows:
# a window manager keeps windows above a full-screen one and they'd take the mouse
SWATCHES = {"blue": (0x33, 0x66, 0xCC), "red": (0xE0, 0x40, 0x30), "green": (0x20, 0xA0, 0x60), "yellow": (0xF0, 0xC0, 0x20)}
SWATCH_AT = {name: (1000 + i * 140, 700) for i, name in enumerate(SWATCHES)}  # top left, 120 x 120
# ruler tolerance: a 200 x 60 strip of two grays 20 apart (each 100 wide), 64 and 84 from the #404850 background
# the ruler's toolbar with − and + buttons (frozen screen, centered at the top)
RULER_MINUS, RULER_PLUS = (960, 46), (1030, 46)
STRIP_AT, STRIP = (200, 880), ((0x80, 0x80, 0x80), (0x94, 0x94, 0x94))


def show_swatches():
    if WAYLAND or GNOME_X11:
        wl.draw()
        return wl
    d = display.Display(DISPLAY_NUM)
    screen = d.screen()
    background = screen.root.create_pixmap(SCREEN[0], SCREEN[1], screen.root_depth)
    gc = background.create_gc(foreground=0x404850)
    background.fill_rectangle(gc, 0, 0, SCREEN[0], SCREEN[1])
    for name, (r, g, b) in SWATCHES.items():
        gc.change(foreground=(r << 16) | (g << 8) | b)
        background.fill_rectangle(gc, *SWATCH_AT[name], 120, 120)
    for half, (r, g, b) in enumerate(STRIP):
        gc.change(foreground=(r << 16) | (g << 8) | b)
        background.fill_rectangle(gc, STRIP_AT[0] + half * 100, STRIP_AT[1], 100, 60)
    screen.root.change_attributes(background_pixmap=background)
    screen.root.clear_area(0, 0, 0, 0)
    d.flush()
    return d  # keep the connection: closing it would free the background


def swatch_center(name):
    x, y = SWATCH_AT[name]
    return x + 60, y + 60


def hexcolor(rgb):
    return "#%02X%02X%02X" % tuple(rgb)


def last_color(app):
    c = app.config().get("last_color")
    return tuple(c) if c else None



def ci_note(line):
    """A line Archtoys prints only for CI (ARCHTOYS_DEBUG_POINTER), not an error (v1.3.6)."""
    return line == "zones: GNOME helper has the keys" or line.startswith("zones: no zone ")

# ---------------------------------------------------------------- the checks
def main():
    global wl
    if not os.access(BIN, os.X_OK):
        print(f"no binary at {BIN}")
        return 2
    if WAYLAND:
        wl = GnomeShell() if GNOME else KDE()
        try:
            if not GNOME_ONLY:
                checks()
            if GNOME:
                gnome_checks()
        finally:
            wl.close()
        return report()
    xvfb = subprocess.Popen(["Xvfb", DISPLAY_NUM, "-screen", "0", f"{SCREEN[0]}x{SCREEN[1]}x24", "-nolisten", "tcp"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    os.environ["DISPLAY"] = DISPLAY_NUM
    wait_for(lambda: run("xdotool", "getdisplaygeometry").returncode == 0, 10)
    if GNOME_X11:
        os.environ["XDG_CURRENT_DESKTOP"] = "GNOME"
        wl = GnomeX11()
    keep = show_swatches()
    try:
        checks()
    finally:
        keep.close()
        xvfb.terminate()
    return report()


# where things are in the default 1000 x 700 window. Home shows the whole sidebar, other pages its icons (the rail)
AT = {
    "menu": (32, 34),  # the logo: opens or closes the sidebar
    "home_picker_card": (380, 155),  # the Color Picker row
    "home_micro_switch": (921, 544),  # Screenshot to clipboard's switch (descriptions hidden, v1.1.0; v1.3.0: under QRunner's row)
    "side_awake": (72, 254),  # Awake in the open sidebar (Home)
    "pick": (890, 52),
    "history": [(446, 616), (490, 616), (534, 616), (578, 616)],
    "card_copy": (372, 644),
    "card_value": (198, 645),
    "rgb_copy": (934, 151),
    "shade_spot": [(477, 350), (585, 350), (802, 350), (910, 350)],  # tiles 1, 2, 4, 5, above the pen's corner
    "pen": (725, 366),  # on the middle tile (the color itself)
    "editor_square_light": (520, 120),
    "editor_use": (903, 652),
    "compare_black": (515, 526),  # Compare: the second color it checks against
    "rail_home": (32, 90),
    "rail_picker": (32, 130),
    "rail_text": (32, 170),
    "rail_ruler": (32, 210),
    "rail_awake": (32, 250),
    "rail_settings": (32, 662),
    "drag_bar": (550, 20),  # the page's header, where a drag moves the window
    # Settings: at the top
    "s_gradient": (887, 151),
    "s_autocopy": (921, 271),
    "s_minimize": (921, 335),
    "s_show_name": (921, 399),
    "s_formats": (896, 463),  # Customize: the formats panel
    "formats_first_off": (933, 258),  # HSV's switch in the panel
    "formats_close": (950, 53),
    # Settings: scrolled to the end
    "s_light": (775, 134),
    "s_dark": (832, 134),
    "s_autostart": (921, 256),
    "s_tray": (921, 316),
    "s_coffee": (904, 572),
    "s_report": (908, 636),
    # Settings: scrolled down 1200 px (10 notches on X11), the Screen Ruler's section
    "s_ruler_buttons": (877, 483),
    "s_ruler_cm": (879, 611),
}
# Settings starts with its Home section (117 px with its gap). GNOME adds the helper's row or the Captures
# section, so everything below is lower by that, and the window is taller by as much
HOME_SECTION = 117
SETTINGS_SHIFT = HOME_SECTION + ((121 if HELPER else 100) if GNOME else 100 if GNOME_X11 else 0)
# v1.3.0: the search field at the top (40 px and its gap) moves what's under it, not the end
SEARCH_FIELD = 64
SETTINGS_TOP = {"s_gradient", "s_autocopy", "s_minimize", "s_show_name", "s_formats"}
# the Screen Ruler's section: a notch scrolls 120 px on X11, 60 on GNOME (Wayland). The notches closest
# to X11's 1200 px plus the rows above, RULER_DY for the rest
NOTCH = 60 if GNOME else 120
RULER_NOTCHES = round((1200 + SETTINGS_SHIFT + SEARCH_FIELD) / NOTCH)
RULER_DY = 1200 + SETTINGS_SHIFT + SEARCH_FIELD - RULER_NOTCHES * NOTCH


def R(name):
    """Where a control of the Screen Ruler's section is, scrolled RULER_NOTCHES down."""
    x, y = AT[name]
    return x, y + RULER_DY


def S(name):
    """Where a Settings control is (the GNOME rows above it counted)."""
    x, y = AT[name]
    # the ones at the top are under the search field, the ones scrolled to the end aren't
    return x, y + SETTINGS_SHIFT + (SEARCH_FIELD if name in SETTINGS_TOP else 0)


PICKER = {"last_page": 1, "last_color": [45, 92, 118],
          "history": [[45, 92, 118], [224, 64, 48], [32, 160, 96], [240, 192, 32]]}


def opened_urls(app):
    """What the stand-in browser was asked to open (it writes each to opened.txt)."""
    try:
        with open(os.path.join(app.home, "opened.txt")) as f:
            return f.read()
    except OSError:
        return ""


def changed(app, field, before, timeout=4):
    return wait_for(lambda: app.config().get(field) != before, timeout)


def pick_from(app, swatch, how="click"):
    """Pick (button or hotkey), then a click on a colored square. The color picked (from the log)."""
    if how == "hotkey":
        if not app.desktop_keys():
            raise Skip("the desktop assigned no keys: GNOME 46 has none for apps, and Plasma 5.27's portal can't tell which app asks when it isn't started from the app menu")
        since = app.mark()
        if not app.step_aside():
            raise AssertionError(app.why_not)
        xdo("key", "--clearmodifiers", "super+ctrl+c")
        app.ready(app.picker_up(since), "picker")
    else:
        app.ready(app.start_pick(), "picker")
    app.aim(*swatch_center(swatch))
    xdo("click", 1)
    return app.picked()


def checks():
    if wanted("Version", "Start", "Home", "Pick", "History", "Shades", "Copy", "Type", "Search", "Editor", "Compare", "Formats",
              "Sidebar", "Window", "Pages", "Settings", "Support", "Report", "Autostart"):
        first_checks()
    later_checks()


def first_checks():
    # ---- the build ------------------------------------------------------
    @test("Version", "--version and -v print Cargo.toml's version")
    def _():
        with open(os.path.join(REPO, "Cargo.toml")) as f:
            want = next(l.split('"')[1] for l in f if l.startswith("version"))
        got = [run(BIN, flag).stdout.strip() for flag in ("--version", "-v")]
        return got == [f"archtoys {want}"] * 2, f"{got}, Cargo.toml {want}"

    # ---- first start: Home ----------------------------------------------
    app = App()

    @test("Start", "the window opens (fresh profile, 1000 x 700)")
    def _():
        if not app.win:
            return False, "no window titled Archtoys:\n" + app.output()[-300:]
        _, _, w, h = app.geometry()
        return (w, h) == (1000, 700), f"{w}x{h}"

    @test("Home", "the Color Picker row opens the Color Picker")
    def _():
        app.shot("home")
        app.click(*AT["home_picker_card"])
        return wait_for(lambda: app.config().get("last_page") == 1, 4), f"last_page {app.config().get('last_page')}"
    app.quit()

    # ---- the Color Picker -------------------------------------------------
    app = App(PICKER)
    app.shot("picker")

    @test("Pick", "Pick, then a click on the screen picks that color")
    def _():
        picked = pick_from(app, "blue")
        # saved as picked (the log says what was picked, config.json keeps it)
        got = wait_for(lambda: last_color(app) == picked and tuple(app.config().get("history", [[]])[0]) == picked, 5)
        hist = app.config().get("history", [[]])[0]
        return picked == SWATCHES["blue"] and bool(got), f"picked {hexcolor(picked)}, color {last_color(app)}, history[0] {hist}"

    @test("Pick", "the arrow keys move the pick one pixel, Enter picks")
    def _():
        app.ready(app.start_pick(), "picker")
        x, y = SWATCH_AT["red"]
        app.aim(x + 119, y + 60)  # red's last column
        for _ in range(25):  # over the gap, into green (20 px apart)
            xdo("key", "Right")
        xdo("key", "Return")
        picked = app.picked()
        return picked == SWATCHES["green"], f"picked {hexcolor(picked)}"

    @test("Pick", "Esc cancels a pick (the color stays)")
    def _():
        before = last_color(app)
        app.ready(app.start_pick(), "picker")
        app.aim(*swatch_center("yellow"))
        xdo("key", "Escape")
        # the frozen screen, or the shield over the live one, closed with that outcome
        line = app.outcome()
        return line == "picker: cancelled" and last_color(app) == before, \
            f"{line}, color before {before}, after {last_color(app)}"

    @test("Pick", "the hotkey Ctrl+Super+C starts a pick")
    def _():
        picked = pick_from(app, "yellow", how="hotkey")
        return picked == SWATCHES["yellow"], f"picked {hexcolor(picked)}"

    @test("History", "a click on a history color selects it")
    def _():
        xdo("mousemove", 300, 540)
        settled(app.win)  # the pointer's hover gone from the bubbles
        want = app.pixel(*AT["history"][2])
        app.click(*AT["history"][2])
        got = wait_for(lambda: last_color(app) == want and last_color(app), 4)
        return got == want, f"bubble {hexcolor(want)}, color {last_color(app)}"

    @test("Shades", "a click on a shade selects it")
    def _():
        xdo("mousemove", 300, 540)
        settled(app.win)  # the pointer's hover gone from the shades
        want = app.pixel(*AT["shade_spot"][0])
        app.click(*AT["shade_spot"][0])
        got = wait_for(lambda: last_color(app) == want and last_color(app), 4)
        return got == want, f"shade {hexcolor(want)}, color {last_color(app)}"

    @test("Copy", "the color card's copy button copies the color (HEX)")
    def _():
        fresh_clipboard()
        app.click(*AT["card_copy"])
        want = hexcolor(last_color(app))
        got = wait_for(lambda: clipboard().strip() == want and want, 3)
        return got == want, f"clipboard {clipboard()!r}, color {want}"

    @test("Type", "typing a color on the card selects it")
    def _():
        app.click(*AT["card_value"])
        app.key("ctrl+a")
        app.type("#FF46A2")
        app.key("Return")
        got = wait_for(lambda: last_color(app) == (255, 70, 162) and last_color(app), 4)
        return got == (255, 70, 162), f"color {last_color(app)}"

    @test("Copy", "a format box's copy button copies its full form")
    def _():
        want = "rgb(%d,%d,%d)" % last_color(app)
        fresh_clipboard()
        app.click(*AT["rgb_copy"])
        got = wait_for(lambda: clipboard().strip() == want and True, 3)
        return bool(got), f"clipboard {clipboard()!r}, color {want}"

    @test("Search", "Ctrl+F, a color word and Enter select a color of that family")
    def _():
        before = last_color(app)
        app.key("ctrl+f")
        app.type("green", wait=1.0)
        app.key("Return", wait=1.0)
        # the green one itself, not the first change (one on the way would do for "not the same")
        green = lambda c: c if c and c[1] > c[0] + 30 and c[1] > c[2] else None
        got = wait_for(lambda: green(last_color(app)), 4)
        return bool(got), f"before {before}, after {last_color(app)}"

    @test("Editor", "the pen opens the editor; a click in its square and Use change the color")
    def _():
        before = last_color(app)
        app.click(*AT["pen"], settle=True)
        app.shot("editor")
        app.click(*AT["editor_square_light"])
        app.click(*AT["editor_use"], settle=True)
        got = wait_for(lambda: (lambda c: c if c and sum(c) > sum(before) else None)(last_color(app)), 4)
        return bool(got), f"before {before}, after {last_color(app)}"

    @test("Compare", "a click on black opens the editor on it; Use makes it the color Compare checks against")
    def _():
        before = last_color(app)
        app.click(*AT["compare_black"], settle=True)
        app.shot("compare")
        app.click(*AT["editor_square_light"])
        app.click(*AT["editor_use"], settle=True)
        got = wait_for(lambda: (app.config().get("compare_colors") or [[255, 255, 255], [0, 0, 0]])[1] != [0, 0, 0]
                       and app.config()["compare_colors"], 4)
        after = last_color(app)
        return bool(got) and got[0] == [255, 255, 255] and after == before, f"compare {got}, color {before} then {after}"

    @test("Formats", "a switch in the formats panel (Settings, Customize) turns a format on")
    def _():
        app.click(*AT["rail_settings"], settle=True)
        spot = AT["formats_first_off"]
        # a headless KWin has no pixels to read: nothing slides there (Reduce motion, v1.3.6)
        see = GNOME or not WAYLAND
        # on GNOME the Home section and helper rows push Customize below the 700 px window: scroll to it a notch at a time
        x, y = S("s_formats")
        wx, wy, _, h = app.geometry()
        notches = 0
        while y - notches * NOTCH > h - 15:  # GNOME on X11 (680) still reaches it
            notches += 1
        if notches:
            xdo("mousemove", wx + 500, wy + 400)
            for _ in range(notches):
                xdo("click", 5)
            y -= notches * NOTCH
            if see:
                def scrolled():
                    a = app.pixel(x, y)
                    time.sleep(0.3)
                    return a == app.pixel(x, y)
                if not wait_for(scrolled, 3):
                    return False, "Settings didn't stop scrolling"
        before = app.pixel(*spot) if see else None
        app.click(x, y, wait=0)
        # the panel slides in: click the switch once it's there and still (a click mid-slide missed on a slow runner)
        def still():
            a = app.pixel(*spot)
            time.sleep(0.3)
            return a != before and a == app.pixel(*spot)
        if see and not wait_for(still, 5):
            return False, f"the formats panel didn't open and hold still (switch pixel {app.pixel(*spot)}, before {before})"
        app.shot("formats")
        app.click(*spot, wait=0)
        hsv_of = lambda: next((f for f in app.config().get("formats", []) if f.get("key") == "HSV"), {})
        hsv = wait_for(lambda: hsv_of().get("enabled") is True and hsv_of(), 3) or hsv_of()
        app.click(*AT["formats_close"], settle=True)
        app.click(*AT["rail_picker"], settle=True)
        return hsv.get("enabled") is True, f"HSV {hsv}"

    # ---- the sidebar ------------------------------------------------------
    # the window keeps its size: the open sidebar takes room from the page
    def sidebar_open():
        # the rail's color where the page starts when it's closed
        return app.pixel(150, 600) == app.pixel(32, 600)

    @test("Sidebar", "a click on the logo opens all of the sidebar (the window keeps its size)")
    def _():
        before = sidebar_open()
        app.click(*AT["menu"], wait=0)
        opened = wait_for(sidebar_open, 3)
        _, _, w, _ = app.geometry()
        return not before and opened and w == 1000, f"open before {before}, after {sidebar_open()}, width {w}"

    @test("Sidebar", "another click shows only its icons again")
    def _():
        app.click(*AT["menu"], wait=0)
        closed = wait_for(lambda: not sidebar_open(), 3)
        _, _, w, _ = app.geometry()
        return closed and w == 1000, f"open {sidebar_open()}, width {w}"

    # ---- the window: closed to the tray and opened again --------------------
    @test("Window", "the close button keeps Archtoys running in the tray")
    def _():
        close_window(app.win)
        # a window manager may take a moment more to unmap it (GNOME on X11)
        wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys$"), 6)
        visible = xdo("search", "--onlyvisible", "--name", "^Archtoys$")
        return app.running() and not visible, f"running {app.running()}, window visible {bool(visible)}" + \
            (f" (closed {app.win}, visible {visible.split()}): " + app.output()[-300:] if visible else "")

    @test("Window", "a second launch shows it again (one copy runs)")
    def _():
        not_on_kwin6("the window isn't shown again")
        run(BIN, env=app.env, timeout=20)
        win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys$"), 5)
        copies = running_copies()
        return bool(win) and app.running() and copies == 1, f"window {bool(win)}, copies {copies}"

    # one close in a few was lost on busy CI runners (the close helper hung up first): five in a row catch it
    @test("Window", "closed and shown again five times, every close hides it")
    def _():
        not_on_kwin6("the window isn't shown again")
        missed = []
        for n in range(1, 6):
            win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys$"), 5)
            if not win:
                return False, f"not shown again before close {n}"
            close_window(win.split()[0])
            if wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys$"), 4) is not True:
                missed.append(n)
            run(BIN, env=app.env, timeout=20)
        return not missed and app.running(), f"closes that left the window open: {missed or 'none'}"

    @test("Window", "shown again after a close, it keeps its smallest size (760 x 560)")
    def _():
        # on Wayland a hidden window is made again, and it lost its limits
        not_on_kwin6("the window isn't shown again")
        if GNOME:
            raise Skip("GNOME Shell's scripts don't give a window's smallest size")
        win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys$"), 5)
        if not win:
            return False, "not shown"
        win = win.split()[0]
        if WAYLAND:
            out = wl.script(wl.find(win) + " OUT(w ? [w.minSize.width, w.minSize.height].join(' ') : 'none');")
            size = tuple(int(float(v)) for v in out.split()) if out and out != "none" else None
        else:
            d = display.Display(DISPLAY_NUM)
            hints = d.create_resource_object("window", int(win)).get_wm_normal_hints()
            d.close()
            size = (hints.min_width, hints.min_height) if hints else None
        return bool(size) and size[0] >= 759 and size[1] >= 559, f"smallest size {size}"
    app.quit()

    # ---- pages and Settings (the icons pinned) ------------------------------
    # Wayland: Archtoys owning the hotkeys, as on X11, so Settings is laid out
    # the same (with the desktop's, each hotkey card says so in two lines)
    APP_KEYS = {"ARCHTOYS_HOTKEY_BACKEND": "x11"} if WAYLAND else None
    taller = {"window_size": [1000, 700 + SETTINGS_SHIFT]} if SETTINGS_SHIFT else {}
    app = App(dict(PICKER, **taller), extra_env=APP_KEYS)

    @test("Pages", "the sidebar's icons open Text Extractor, Home and the Color Picker")
    def _():
        got = []
        for where, page in (("rail_text", 2), ("rail_home", 0), ("rail_picker", 1)):
            app.click(*AT[where])
            got.append(wait_for(lambda: app.config().get("last_page") == page, 3) and page)
        return got == [2, 0, 1], f"pages {got}"

    try:  # at the bottom of the (taller) window
        app.click(*S("rail_settings"), settle=True)
    except AssertionError as err:  # the Settings checks below then fail on their own, each with what it saw
        print(f"  ({err})", flush=True)
    app.shot("settings")
    for name, field, want in (("Auto copy", "setting_autocopy", True), ("Minimize on pick", "setting_minimize", True),
                              ("Show color name", "show_name", False)):
        @test("Settings", f"the {name} switch changes the setting")
        def _(name=name, field=field, want=want):
            app.click(*S("s_" + {"setting_autocopy": "autocopy", "setting_minimize": "minimize", "show_name": "show_name"}[field]))
            got = wait_for(lambda: app.config().get(field) == want, 3)
            return bool(got), f"{field} {app.config().get(field)}"

    @test("Settings", "Color card style: Gradient")
    def _():
        app.click(*S("s_gradient"))
        return bool(wait_for(lambda: app.config().get("card_gradient") is True, 3)), f"card_gradient {app.config().get('card_gradient')}"

    # to the end of Settings
    wx, wy, _, _ = app.geometry()
    xdo("mousemove", wx + 300, wy + 300)
    top = settled(app.win)
    # 80 notches: 4800 px on GNOME (60 a notch), past the end since v1.3.0's search and QRunner section
    for _ in range(80):
        xdo("click", 5)
    if settled(app.win, top) is None:  # scrolled all the way (a click on its way lands on another switch)
        print("  (Settings didn't scroll and stop: the checks at its end fail on their own)", flush=True)
    app.shot("settings-end")

    @test("Settings", "Theme: Dark, then Light (the window follows)")
    def _():
        def switch(control, theme):
            # the window's new colors drawn: changed from before the click, then still (a look with no
            # "before" could be the old colors, v1.3.6)
            app.click(*S(control), settle=True)
            wait_for(lambda: app.config().get("theme") == theme, 3)
            return app.config().get("theme"), app.pixel(300, 50)
        dark = switch("s_dark", "dark")
        light = switch("s_light", "light")
        ok = dark[0] == "dark" and light[0] == "light" and sum(dark[1]) < sum(light[1])
        return ok, f"dark {dark}, light {light}"

    @test("Settings", "Start on login writes the autostart entry, and off removes it")
    def _():
        entry = os.path.join(app.home, ".config", "autostart", "archtoys.desktop")
        app.click(*S("s_autostart"))
        on = wait_for(lambda: os.path.exists(entry) and "\nExec=" in open(entry).read(), 3)
        # the program by its full path (an AppImage or a tarball isn't on PATH)
        line = next((l for l in open(entry).read().splitlines() if l.startswith("Exec=")), "") if on else ""
        full = line.startswith('Exec="/') and line.endswith('" --minimized')
        app.click(*S("s_autostart"))
        off = wait_for(lambda: not os.path.exists(entry), 3)
        return bool(on and full and off), f"written {bool(on)} ({line}), removed {bool(off)}"

    @test("Settings", "Minimize to tray on close can be turned off")
    def _():
        app.click(*S("s_tray"))
        return bool(wait_for(lambda: app.config().get("setting_minimize_tray") is False, 3)), \
            f"setting_minimize_tray {app.config().get('setting_minimize_tray')}"

    @test("Support", "Buy me a coffee opens the support page")
    def _():
        want = "https://mujtaba1i.github.io/Archtoys/support/"
        app.click(*S("s_coffee"), wait=0)
        if not wait_for(lambda: want in opened_urls(app), 5):
            return False, f"no browser was opened on it (opened {opened_urls(app) or 'nothing'})"
        opened = opened_urls(app).split()
        return want in opened, f"opened {opened[-1] if opened else 'nothing'}"

    @test("Report", "Report a problem opens a filled-in GitHub issue")
    def _():
        seen = opened_urls(app)
        app.click(*S("s_report"), wait=0)
        if not wait_for(lambda: "/issues/new?body=" in opened_urls(app)[len(seen):], 5):
            return False, f"no browser was opened on a new issue (opened {opened_urls(app)[len(seen):] or 'nothing'})"
        url = opened_urls(app)[len(seen):]
        need = ["/issues/new?body=", "Archtoys%3A%20", "Screens%3A"]
        if app.output().strip():  # it printed something: the report carries it
            need.append("Recent%20messages")
        missing = [n for n in need if n not in url]
        return not missing, ("missing " + ", ".join(missing)) if missing else f"{len(url)} characters"
    app.quit()

    # ---- Start on login from an AppImage or a tarball ----------------------
    # Neither is on PATH: the entry starts the program by its own path, as the
    # right-click menus do (sandbox::launch_command: $APPIMAGE, else the binary's path)
    def autostart_exec(program=None, env=None):
        """The Exec line Archtoys writes when it starts with Start on login on."""
        app = App({"setting_autostart": True}, extra_env=env, program=program)
        try:
            entry = os.path.join(app.home, ".config", "autostart", "archtoys.desktop")
            wait_for(lambda: os.path.exists(entry) and "\nExec=" in open(entry).read(), 5)
            text = open(entry).read() if os.path.exists(entry) else ""
            return next((l for l in text.splitlines() if l.startswith("Exec=")), "")
        finally:
            app.quit()

    @test("Autostart", "run as an AppImage, the login entry starts that AppImage, not a bare archtoys")
    def _():
        image = "/opt/My Apps/Archtoys-x86_64.AppImage"  # a space: the path is quoted
        want = f'Exec="{image}" --minimized'
        got = autostart_exec(env={"APPIMAGE": image})
        return got == want, f"{got!r} (want {want!r})"

    @test("Autostart", "run from a tarball's folder, the login entry starts the binary in that folder")
    def _():
        folder = os.path.join(tempfile.mkdtemp(prefix="archtoys-tarball-"), "Archtoys 1.1")
        os.makedirs(folder)
        copy = os.path.join(folder, os.path.basename(BIN))
        shutil.copy2(BIN, copy)  # a copy, not a link: the running binary's own path is the real file's
        want = f'Exec="{copy}" --minimized'
        got = autostart_exec(program=copy)
        return got == want, f"{got!r} (want {want!r})"



def later_checks():
    # ---- Text Extractor -----------------------------------------------------
    have_tesseract = shutil.which("tesseract") is not None
    # the capture goes full screen, which on X11 needs a window manager: a small one (KWin on KDE Plasma)
    wm = wl if WAYLAND or GNOME_X11 else subprocess.Popen(["openbox"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) \
        if shutil.which("openbox") else None
    if wm and not (WAYLAND or GNOME_X11) and not wait_for(window_manager_up, 10):
        print("  (openbox didn't say it runs: no _NET_SUPPORTING_WM_CHECK on the screen)", flush=True)
    app = App({"last_page": 2, "text_enabled": True}) if have_tesseract and wanted("Text Extractor") else None
    words = "Archtoys reads this text"

    @test("Text Extractor", "drag over text on screen, Enter copies it (and it goes to the history)")
    def _():
        if not app:
            raise Skip("tesseract isn't installed")
        if not wm:
            raise Skip("openbox isn't installed (the capture needs a window manager to go full screen)")
        keep = show_text(words, 900, 120)
        app.shot("text")
        # the hotkey, not a click: the window manager's title bar moves the
        # window's contents by its own height (22 px with Ubuntu's openbox)
        app.ready(app.start_toy("ctrl+super+t", "--extract"), "capture")
        fresh_clipboard()
        # a real move to each end of the drag before the button (the clipboard's words say where it went)
        app.aim(890, 110, seen=False)
        xdo("mousedown", 1)
        xdo("mousemove", 1200, 150)
        app.aim(1520, 200, seen=False)
        xdo("mouseup", 1)
        app.shot("text-selection")
        # Enter while it's still reading copies as soon as the text is read
        xdo("key", "Return")
        got = wait_for(lambda: words.lower() in " ".join(clipboard().split()).lower(), 15)
        keep.close()
        # the history is saved encrypted: there, and the words not readable in it
        history = os.path.join(app.home, ".local", "share", "archtoys", "text-history.atv")
        sealed = wait_for(lambda: os.path.exists(history), 3) and words.lower().encode() not in open(history, "rb").read().lower()
        return bool(got) and bool(sealed), f"clipboard {clipboard()!r}, history saved encrypted {bool(sealed)}"
    if app:
        app.quit()

    if wanted("Screen Ruler"):
        ruler_checks(wm)
    if wanted("Micro-toys", "Image Resizer", "Awake"):
        micro_checks(wm)
    if wanted("Awake", "Image Resizer", "PowerRename", "File Locksmith"):
        desktop_checks()
    if wanted("PowerRename"):
        rename_checks()
    if wanted("Image Resizer"):
        resize_turn_checks()
    if WAYLAND and not GNOME and wanted("FancyZones"):
        kde_snap_checks()
    if wm and not WAYLAND and not GNOME_X11 and wanted("FancyZones"):
        x11_zones_checks()
    if wm and not WAYLAND and not GNOME_X11:
        wm.terminate()


def x11_zones_checks():
    """X11 with a window manager (openbox): FancyZones follows the drag (v1.0.2:
    by XInput 2's events, it asked for the pointer every 60 ms before)."""
    halves = {"name": "Halves", "root": {"Split": {"across": True, "parts": [[0.5, "Zone"], [0.5, "Zone"]]}}, "space": 0}
    # Win + arrow keys on, which brings Win + Ctrl + a number, and Win + Ctrl + Page Down off (the default)
    app = App(dict(PICKER, window_geometry=[300, 200, 1000, 700], zones={"on": True, "win_arrows": True, "layouts": [halves]}))
    zones = lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys Zones$")
    half = SCREEN[0] // 2

    def box(win=None):
        return client_box(win or app.win)

    def in_zone(n, win=None):
        """The window's box when it fills zone n (1 left, 2 right: openbox's title bar and border allowed), else None."""
        g = box(win)
        fits = abs(g[0] - (n - 1) * half) <= 20 and abs(g[2] - half) <= 20 and g[1] <= 40 and abs(g[1] + g[3] - SCREEN[1]) <= 20
        return g if fits else None

    @test("FancyZones", "X11: Shift while dragging a window shows the zones, the drop puts it in the one under the pointer")
    def _():
        x, y, w, _ = box()
        grab = (x + w // 2, y - 8)  # the title bar openbox draws above the window
        pointer_to(*grab)
        time.sleep(0.3)
        xdo("mousedown", 1)
        for i in range(1, 9):
            pointer_to(grab[0] - i * 40, grab[1] + i * 10)
            time.sleep(0.05)
        xdo("keydown", "shift")
        time.sleep(0.3)
        pointer_to(SCREEN[0] // 4, SCREEN[1] // 2)  # the left half
        shown = bool(wait_for(zones, 3))
        app.shot("zones-x11")
        xdo("mouseup", 1)
        xdo("keyup", "shift")
        gone = wait_for(lambda: not zones(), 3)
        half = SCREEN[0] // 2
        placed = wait_for(lambda: (lambda g: g if g[0] <= 5 and abs(g[2] - half) <= 20 else None)(box()), 4)
        return shown and bool(gone) and bool(placed), f"zones shown {shown}, gone after the drop {bool(gone)}, window {box()} (want the left half, {half} wide)"

    @test("FancyZones", "X11: dragged out of its zone (no Shift), the window gets its size from before the zone back")
    def _():
        x, y, w, _ = box()
        if abs(w - half) > 20:
            return False, f"not in a zone to start with: {box()}"
        grab = (x + w // 2, y - 8)  # openbox's title bar
        pointer_to(*grab)
        time.sleep(0.3)
        xdo("mousedown", 1)
        for i in range(1, 9):
            pointer_to(grab[0] + i * 30, grab[1] + i * 25)
            time.sleep(0.05)
        xdo("mouseup", 1)
        back = wait_for(lambda: (lambda g: g if abs(g[2] - 1000) <= 2 and abs(g[3] - 700) <= 2 else None)(box()), 4)
        return bool(back), f"window {box()} (want 1000 x 700, its size before the zone)"

    @test("FancyZones", "X11: Win + Ctrl + 2 puts the active window in the second zone, Win + Ctrl + 1 in the first")
    def _():
        xdo("windowactivate", "--sync", app.win)
        xdo("key", "super+ctrl+2")
        second = wait_for(lambda: in_zone(2), 4)
        xdo("key", "super+ctrl+1")
        first = wait_for(lambda: in_zone(1), 4)
        return bool(second and first), f"after 2 {second}, after 1 {first or box()} (zones {half} wide)"

    @test("FancyZones", "X11: Win + Ctrl + 3 does nothing with two zones")
    def _():
        before, since = box(), app.mark()
        xdo("key", "super+ctrl+3")
        # Archtoys says it has no third zone (v1.3.6: not a short look for nothing happening)
        if not app.said(since, lambda l: l == "zones: no zone 3"):
            return False, "Archtoys never said it has no zone 3: " + app.output()[-300:]
        return box() == before, f"window {before}, then {box()}"

    # another program's window in the same zone, for Win + Ctrl + Page Down
    other = OtherWindow("Archtoys E2E other window")

    @test("FancyZones", "X11: Win + Ctrl + Page Down does nothing while its switch is off (the default)")
    def _():
        xdo("windowactivate", "--sync", other.id)
        xdo("key", "super+ctrl+1")
        placed = wait_for(lambda: in_zone(1, other.id), 4)
        if not placed:
            return False, f"the other window didn't go in the first zone: {box(other.id)}"
        # switch off, Archtoys doesn't hold the key, so it can't get it (v1.3.6: not a short look for nothing
        # happening). Its Super + Ctrl + a number held shows its keys are set by now
        numbers = held_by_another("1", X.ControlMask | X.Mod4Mask)
        page_down = held_by_another("Next", X.ControlMask | X.Mod4Mask)
        return numbers and not page_down, f"Super + Ctrl + 1 held by Archtoys {numbers} (want True), Page Down {page_down} (want False)"
    app.quit()

    app = App(dict(PICKER, window_geometry=[300, 200, 1000, 700],
                   zones={"on": True, "win_arrows": True, "cycle": True, "layouts": [halves]}))

    @test("FancyZones", "X11: with its switch on, Win + Ctrl + Page Down brings up the other window in the active one's zone")
    def _():
        xdo("windowactivate", "--sync", app.win)
        xdo("key", "super+ctrl+1")
        if not wait_for(lambda: in_zone(1), 4):
            return False, f"Archtoys didn't go in the first zone: {box()}"
        xdo("windowactivate", "--sync", other.id)
        if active_window() != other.id:
            return False, f"the other window isn't active to start with ({active_window()})"
        xdo("key", "super+ctrl+Next")
        up = wait_for(lambda: active_window() == app.win, 4)
        return bool(up), f"active {active_window()} (want Archtoys {app.win}, both at {box()} and {box(other.id)})"
    app.quit()
    other.close()


def kde_snap_checks():
    """KDE Plasma (Wayland), v1.0.2: the Snap Assistant only while Shift is
    held (KWin's keystate tells it, Plasma 6). A plain drag shows nothing of
    Archtoys and KWin moves the window as without it (its own tiles and edge
    previews untouched)."""
    halves = {"name": "Halves", "root": {"Split": {"across": True, "parts": [[0.5, "Zone"], [0.5, "Zone"]]}}, "space": 0}
    app = App(dict(PICKER, window_geometry=[200, 200, 1000, 700], zones={"on": True, "layouts": [halves]}))
    windows = ("const list = workspace.windowList ? workspace.windowList() : workspace.clientList();"
               " const box = w => w ? [w.frameGeometry.x, w.frameGeometry.y, w.frameGeometry.width, w.frameGeometry.height].join(' ') : 'none';")

    def frame(caption):
        out = wl.script(windows + f" OUT(box(list.find(w => w.caption === '{caption}')));")
        return [int(float(v)) for v in out.split()] if out and out != "none" else None

    out = wl.script("const a = workspace.clientArea(KWin.MaximizeArea, workspace.activeScreen || 0, workspace.currentDesktop);"
                    " OUT([a.x, a.y, a.width, a.height].join(' '));")
    area = [int(float(v)) for v in out.split()] if out else [0, 0, SCREEN[0], SCREEN[1]]

    def grab_title():
        main = wait_for(lambda: frame("Archtoys"), 10)
        if not main:
            return None, None
        grab = (main[0] + main[2] // 2, main[1] + 12)  # KWin's title bar
        xdo("mousemove", *grab)
        time.sleep(0.3)
        xdo("mousedown", 1)
        return main, grab

    @test("FancyZones", "KDE: a window dragged to the top without Shift shows nothing of Archtoys, KWin moves it as usual")
    def _():
        main, grab = grab_title()
        if not main:
            return False, "no Archtoys window"
        shown = None
        for i in range(1, 21):
            xdo("mousemove", grab[0] - 200 * i // 20, grab[1] - grab[1] * i // 20)
            time.sleep(0.05)
            shown = shown or frame("Archtoys Zones")
        shown = shown or frame("Archtoys Zones")
        xdo("mouseup", 1)
        moved = wait_for(lambda: (lambda f: f if f and f[:2] != main[:2] else None)(frame("Archtoys")), 3)
        return shown is None and bool(moved), f"Archtoys window during the drag {shown}, the window before {main[:2]}, after {moved}"

    @test("FancyZones", "KDE: with Shift held, a thin bar shows at the top, dragging onto it opens the layouts, Shift can go, the drop puts the window in the zone")
    def _():
        if wl.major < 6:
            raise Skip("Plasma 5's KWin doesn't tell apps when Shift is held (keystate 5 is Plasma 6)")
        main, grab = grab_title()
        if not main:
            return False, "no Archtoys window"
        for i in range(1, 6):
            xdo("mousemove", grab[0] - i * 30, grab[1] + i * 30)
            time.sleep(0.05)
        xdo("keydown", "shift")
        xdo("mousemove", grab[0] - 160, grab[1] + 160)
        tab = wait_for(lambda: frame("Archtoys Zones"), 3)
        top = (area[0] + area[2] // 2, area[1])
        for i in range(1, 11):
            xdo("mousemove", grab[0] - 160 + (top[0] - grab[0] + 160) * i // 10, grab[1] + 160 - (grab[1] + 160 - top[1]) * i // 10)
            time.sleep(0.05)
        # the bar grows into the strip (698 x 125): kept as it once KWin says it grew, else the strip's own window (v1.3.0)
        strip = wait_for(lambda: (lambda z: z if z and z[3] >= 120 else None)(frame("Archtoys Zones")), 3)
        placed, kept = None, None
        if strip:
            time.sleep(0.4)
            strip = frame("Archtoys Zones") or strip
            # the first layout's (two columns) left zone, as zones/mod.rs lays the strip out:
            # cards from 25, 18, zones 10 inside a card, the left one 62 x 70
            xdo("mousemove", strip[0] + 25 + 10 + 31, strip[1] + 18 + 10 + 35)
            time.sleep(0.3)
            # Shift can go once the strip is open, it stays while the pointer is on it
            xdo("keyup", "shift")
            time.sleep(0.4)
            kept = frame("Archtoys Zones")
        xdo("mouseup", 1)
        xdo("keyup", "shift")
        if strip:
            # the window in the left half. A headless KWin 6 never ends the resize (no frame drawn there),
            # so there the drag script asking for exactly that zone counts
            zone = f"{area[0]},{area[1]},{area[2] // 2},{area[3]}"
            asked = lambda: f"Archtoys FancyZones: dropped in zone {zone}" in open(wl.log_path, errors="replace").read()
            placed = wait_for(lambda: (lambda f: f if f and abs(f[0] - area[0]) <= 2 and abs(f[2] - area[2] // 2) <= 40 else None)(frame("Archtoys"))
                              or (wl.major >= 6 and asked()), 3)
        gone = wait_for(lambda: frame("Archtoys Zones") is None, 3)
        small = lambda z: bool(z) and z[2] < area[2] // 2 and abs(z[1] - area[1]) <= 24
        ok = small(tab) and tab[3] < 50 and small(strip) and bool(kept) and bool(placed) and gone is True
        return ok, f"bar {tab}, strip {strip}, after Shift went {kept}, window {frame('Archtoys')} (want the left half of {area}), gone after {gone}"
    app.quit()
    skipped("FancyZones", "KDE: v1.2.0's Win + Ctrl + a number, Win + Ctrl + Page Down, and the size back after a drag out of a zone",
            "KWin script shortcuts aren't pressed in this headless KWin (Win + arrows isn't checked here either), and a headless KWin 6 "
            "never ends a script's resize (see above). X11 and GNOME check them")


def micro_checks(wm):
    """The Micro-toys (v0.8.0): Screenshot to clipboard's switch on Home and its hotkey."""
    app = App({"last_page": 0})

    @test("Micro-toys", "off at first: Ctrl+Super+S does nothing")
    def _():
        if not app.desktop_keys():
            raise Skip("the desktop assigned no keys, so no hotkey can show it does nothing")
        # off, Archtoys holds no key for it, so the key can't reach it (v1.3.6: not a short look for nothing
        # happening). The Color Picker's key held shows its keys are set by now
        if not WAYLAND:
            pick = held_by_another("c", X.ControlMask | X.Mod4Mask)
            shot = held_by_another("s", X.ControlMask | X.Mod4Mask)
            return pick and not shot, f"Ctrl+Super+C held by Archtoys {pick} (want True), Ctrl+Super+S {shot} (want False)"
        # KDE: the desktop binds a Micro-toy's key only once it's on (hotkey/portal.rs)
        toys = app.said(0, lambda l: l.startswith("hotkey: desktop shortcut for pick-color"), 10)
        shot = "hotkey: desktop shortcut for screenshot" in app.output()
        return bool(toys) and not shot, f"the toys' keys bound {bool(toys)} (want True), Screenshot's bound {shot} (want False)"

    @test("Micro-toys", "its switch on Home turns it on (saved), then Ctrl+Super+S and a drag copy exactly that area as a picture")
    def _():
        if not wm:
            raise Skip("openbox isn't installed (the capture needs a window manager to go full screen)")
        app.click(*AT["home_micro_switch"])
        if not wait_for(lambda: app.config().get("micro_screenshot") is True, 4):
            return False, f"the switch didn't turn it on (micro_screenshot {app.config().get('micro_screenshot')})"
        # its key held before it's pressed (X11: Archtoys grabs it, KDE: the desktop binds it), v1.3.6
        if app.desktop_keys():
            bound = "hotkey: Ctrl+Super+S is on" if not WAYLAND else "hotkey: desktop shortcut for screenshot"
            if not app.said(0, lambda l: l.startswith(bound)):
                return False, f"its key was never bound (no {bound!r} line): " + app.output()[-300:]
        app.ready(app.start_toy("ctrl+super+s", "--screenshot"), "capture")
        fresh_clipboard()
        # a real move to each end of the drag before the button: the picture's size says where it went
        app.aim(100, 100, seen=False)
        xdo("mousedown", 1)
        xdo("mousemove", 300, 200)
        app.aim(420, 260, seen=False)
        xdo("mouseup", 1)
        paste = ["wl-paste", "--type", "image/png"] if WAYLAND else ["xclip", "-display", DISPLAY_NUM, "-o", "-selection", "clipboard", "-t", "image/png"]

        def picture():
            try:
                return wl.clipboard("image/png") if GNOME else subprocess.run(paste, capture_output=True, timeout=5).stdout
            except subprocess.TimeoutExpired:
                return b""
        out = wait_for(lambda: (lambda o: o if o.startswith(b"\x89PNG") else None)(picture()), 3) or picture()
        if not out.startswith(b"\x89PNG"):
            return False, f"no picture on the clipboard ({len(out)} bytes): " + app.output()[-300:]
        from PIL import Image
        size = Image.open(io.BytesIO(out)).size
        return size == (320, 160), f"picture {size[0]}x{size[1]} (dragged 320x160)"

    @test("Image Resizer", "archtoys --resize r50 makes a half-size copy next to the picture, and skips what isn't one")
    def _():
        if not (shutil.which("convert") or shutil.which("magick")):
            raise Skip("ImageMagick isn't installed")
        from PIL import Image
        folder = tempfile.mkdtemp(prefix="archtoys-resize-")
        Image.new("RGB", (640, 480), (200, 40, 90)).save(os.path.join(folder, "pic.png"))
        with open(os.path.join(folder, "notes.txt"), "w") as f:
            f.write("not a picture")
        # as a file manager starts it: names relative to the folder, the running copy does the work
        subprocess.run([BIN, "--resize", "r50", "pic.png", "notes.txt"], cwd=folder, env=app.env, timeout=10)
        made = os.path.join(folder, "pic-resized.png")
        if not wait_for(lambda: os.path.exists(made), 15):
            return False, f"no pic-resized.png: {sorted(os.listdir(folder))} " + app.output()[-300:]
        size = wait_for(lambda: image_size(made), 3) or (0, 0)
        others = sorted(n for n in os.listdir(folder) if n not in ("pic.png", "notes.txt", "pic-resized.png"))
        return size == (320, 240) and not others, f"pic-resized.png {size[0]}x{size[1]} (want 320x240), other files {others}"

    @test("Awake", "the sidebar's cup opens its page")
    def _():
        app.click(*AT["side_awake"])  # Home: all of the sidebar
        return bool(wait_for(lambda: app.config().get("last_page") == 4, 3)), f"last_page {app.config().get('last_page')}"
    app.quit()


def desktop_checks():
    """Awake and Image Resizer (v0.9.4) against a stand-in desktop on D-Bus
    (fake_desktop.py): what they ask the desktop for, the way a desktop gets
    it. X11 only (on KDE and GNOME the real portal and notifications run).
    Awake is used through the tray menu's actions (the same D-Bus call the
    GNOME helper's tray icon makes)."""
    if WAYLAND:
        return
    log = os.path.join(tempfile.mkdtemp(prefix="archtoys-desktop-"), "calls.jsonl")
    fake = subprocess.Popen([sys.executable, os.path.join(os.path.dirname(os.path.abspath(__file__)), "fake_desktop.py"), log],
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    said = fake.stdout.readline().strip()
    if said != "ready":
        fake.kill()
        why = f"a real desktop has {said[6:]}" if said.startswith("busy: ") else f"the stand-in desktop couldn't start: {said or 'no python3-gi?'}"
        results.append(("Awake and Image Resizer", "all checks", None, why))
        print(f"[SKIP] Awake and Image Resizer: all checks ({why})", flush=True)
        return

    def calls(kind):
        try:
            with open(log) as f:
                return [c for c in map(json.loads, f) if c["call"] == kind]
        except OSError:
            return []

    folder = tempfile.mkdtemp(prefix="archtoys-resize-")
    from PIL import Image
    Image.new("RGB", (640, 480), (40, 90, 200)).save(os.path.join(folder, "pic.png"))
    app = App({"last_page": 0, "resize_on": True, "rename": {"on": True}, "locksmith": {"on": True}})

    def tray(action, value=0):
        run("gdbus", "call", "--session", "--dest", "io.github.Mujtaba1i.Archtoys", "--object-path", "/io/github/Mujtaba1i/Archtoys",
            "--method", "io.github.Mujtaba1i.Archtoys.TrayAction", action, str(value), env=app.env)

    @test("Awake", "Keep awake asks the desktop to stay awake (no sleep, the screen on), and Stop lets go")
    def _():
        tray("awake-start", 0)  # 15 minutes
        asked = wait_for(lambda: calls("Inhibit"), 4)
        if not asked:
            return False, "nothing asked: " + app.output()[-300:]
        tray("awake-stop")
        let_go = wait_for(lambda: any(c["handle"] == asked[0]["handle"] for c in calls("Close")), 4)
        return asked[0]["flags"] == 12 and bool(let_go), f"flags {asked[0]['flags']} (12: no sleep, no idle), let go {bool(let_go)}"

    @test("Awake", "with Keep the screen on off, it asks only for no sleep (saved)")
    def _():
        tray("awake-screen", 0)
        before = len(calls("Inhibit"))
        tray("awake-start", 1)  # 30 minutes
        asked = wait_for(lambda: calls("Inhibit")[before:], 4)
        tray("awake-stop")
        saved = wait_for(lambda: app.config().get("awake_screen_on") is False, 3)
        return bool(asked) and asked[0]["flags"] == 4 and bool(saved), \
            f"flags {asked[0]['flags'] if asked else None} (4: no sleep), saved {app.config().get('awake_screen_on')}"

    notes = {}
    menus = {
        "Dolphin": os.path.join(app.home, ".local", "share", "kio", "servicemenus", "archtoys-image-resizer.desktop"),
        "Thunar": os.path.join(app.home, ".config", "Thunar", "uca.xml"),
        "Nautilus": os.path.join(app.home, ".local", "share", "nautilus", "scripts", "Image Resizer..."),
        "Nemo": os.path.join(app.home, ".local", "share", "nemo", "actions", "archtoys-image-resizer.nemo_action"),
    }

    @test("Image Resizer", "its right-click menus are there for Dolphin, Thunar, Nautilus and Nemo, and Dolphin's Resize to 50% works")
    def _():
        if not (shutil.which("convert") or shutil.which("magick")):
            raise Skip("ImageMagick isn't installed")
        missing = [name for name, path in menus.items() if not wait_for(lambda path=path: os.path.exists(path), 4)]
        if missing:
            return False, f"no menu for {', '.join(missing)}"
        with open(menus["Dolphin"]) as f:
            line = next((l for l in f if l.startswith("Exec=") and '--resize "r50" %F' in l), "")
        if not line:
            return False, "Dolphin's menu has no Resize to 50%"
        # what Dolphin runs for a picture picked in that folder
        import shlex  # the Exec line's quoting (no backslashes in these paths)
        cmd = [os.path.join(folder, "pic.png") if w == "%F" else w for w in shlex.split(line[len("Exec="):].strip())]
        notes["before"] = len(calls("Notify"))  # this resize's note is one after these
        subprocess.run(cmd, cwd=folder, env=app.env, timeout=10)
        made = os.path.join(folder, "pic-resized.png")
        if not wait_for(lambda: os.path.exists(made), 15):
            return False, f"nothing made: {sorted(os.listdir(folder))} " + app.output()[-300:]
        size = wait_for(lambda: image_size(made), 3)
        return size == (320, 240), f"pic-resized.png {size}"

    @test("Image Resizer", "a notification says it's done and where the pictures went")
    def _():
        if not (shutil.which("convert") or shutil.which("magick")):
            raise Skip("ImageMagick isn't installed")
        if "before" not in notes:
            return False, "the resize before it didn't run"
        told = wait_for(lambda: calls("Notify")[notes["before"]:], 5)
        return bool(told), f"{told[-1]['summary']!r}: {told[-1]['body']!r}" if told else "no notification after the resize"

    @test("Image Resizer", "Custom... opens its window")
    def _():
        subprocess.run([BIN, "--resize", "custom", "pic.png"], cwd=folder, env=app.env, timeout=10)
        win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Image Resizer$").split(), 6)
        if win:
            close_window(win[0])
        return bool(win), "a window titled Image Resizer" if win else "no window: " + app.output()[-300:]

    @test("PowerRename", "its right-click entry is there for Dolphin, Thunar, Nautilus and Nemo")
    def _():
        found = {
            "Dolphin": os.path.join(app.home, ".local", "share", "kio", "servicemenus", "archtoys-powerrename.desktop"),
            "Nautilus": os.path.join(app.home, ".local", "share", "nautilus", "scripts", "PowerRename"),
            "Nemo": os.path.join(app.home, ".local", "share", "nemo", "actions", "archtoys-powerrename.nemo_action"),
        }
        missing = [name for name, path in found.items() if not wait_for(lambda path=path: os.path.exists(path), 4)]
        thunar = os.path.join(app.home, ".config", "Thunar", "uca.xml")
        if not wait_for(lambda: os.path.exists(thunar) and "--rename %F" in open(thunar).read(), 4):
            missing.append("Thunar")
        return not missing, f"no entry for {', '.join(missing)}" if missing else "all four"

    @test("PowerRename", "archtoys --rename opens its window, and a search with Shift+Enter renames, never over a file that's there")
    def _():
        folder = tempfile.mkdtemp(prefix="archtoys-rename-")
        for name in ["report draft.txt", "notes draft.txt", "notes .txt"]:
            with open(os.path.join(folder, name), "w") as f:
                f.write(name)
        subprocess.run([BIN, "--rename", "report draft.txt", "notes draft.txt"], cwd=folder, env=app.env, timeout=10)
        win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^PowerRename$").split(), 6)
        if not win:
            return False, "no window: " + app.output()[-300:]
        shown = settled(win[0])  # drawn: a click before lands on nothing
        if not shown:
            return False, "its window was never drawn"
        xdo("windowfocus", "--sync", win[0])
        # Search for (the left column's first field) is typed in right away, over what S.P.R may have filled in
        xdo("mousemove", "--window", win[0], 200, 152)
        xdo("click", 1)
        xdo("key", "ctrl+a")
        xdo("type", "--delay", "40", "draft")
        typed = settled(win[0], shown)  # with the preview of the names
        if not typed:
            return False, "the preview wasn't drawn after typing in Search for"
        # notes .txt is there, so that name has a problem: Shift+Enter renames the
        # report anyway (like holding Shift on Rename) and leaves the notes alone
        xdo("key", "shift+Return")
        renamed = wait_for(lambda: os.path.exists(os.path.join(folder, "report .txt")), 6)
        names = sorted(os.listdir(folder))
        done = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^PowerRename$").split(), 4)
        for w in done or []:
            close_window(w)
        kept = open(os.path.join(folder, "notes .txt")).read() == "notes .txt"
        return bool(renamed) and "notes draft.txt" in names and kept, f"files now {names}"

    @test("File Locksmith", "its right-click entry is there for Dolphin, Thunar, Nautilus and Nemo")
    def _():
        found = {
            "Dolphin": os.path.join(app.home, ".local", "share", "kio", "servicemenus", "archtoys-file-locksmith.desktop"),
            "Nautilus": os.path.join(app.home, ".local", "share", "nautilus", "scripts", "File Locksmith"),
            "Nemo": os.path.join(app.home, ".local", "share", "nemo", "actions", "archtoys-file-locksmith.nemo_action"),
        }
        missing = [name for name, path in found.items() if not wait_for(lambda path=path: os.path.exists(path), 4)]
        thunar = os.path.join(app.home, ".config", "Thunar", "uca.xml")
        if not wait_for(lambda: os.path.exists(thunar) and "--locksmith %F" in open(thunar).read(), 4):
            missing.append("Thunar")
        return not missing, f"no entry for {', '.join(missing)}" if missing else "all four"

    @test("File Locksmith", "archtoys --locksmith lists the program using a folder, End task, then Force end when it won't close, then it closes by itself")
    def _():
        folder = tempfile.mkdtemp(prefix="archtoys-locksmith-")
        held = os.path.join(folder, "held.txt")
        with open(held, "w") as f:
            f.write("x")
        # a program that ignores End task (SIGTERM) and keeps a file in the folder open
        holder = subprocess.Popen([sys.executable, "-c",
                                   "import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); "
                                   "f = open('held.txt'); print('ready', flush=True); time.sleep(600)"],
                                  cwd=folder, stdout=subprocess.PIPE, text=True)
        holder.stdout.readline()
        try:
            subprocess.run([BIN, "--locksmith", folder], cwd=folder, env=app.env, timeout=10)
            win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 6)
            if not win:
                return False, "no window: " + app.output()[-300:]
            shown = settled(win[0])  # drawn, with the list: a click before lands on nothing
            if not shown:
                return False, "its window was never drawn"
            xdo("windowfocus", "--sync", win[0])
            xdo("mousemove", "--window", win[0], *LS["end"])
            button = (LS["end"][0] - 70, LS["end"][1] - 22, 140, 44)
            idle = settled(win[0], part=button)  # with the pointer's hover
            xdo("click", 1)
            # SIGTERM is ignored: End task shows Ending, and after its 5 seconds the button becomes Force end,
            # at the same place (v1.3.6: the button seen changing, not 6.5 s waited)
            ending = settled(win[0], idle, part=button)
            if not ending:
                return False, "End task didn't show it's ending the program"
            if not settled(win[0], ending, limit=10, part=button):
                return False, "End task never turned into Force end"
            if holder.poll() is not None:
                return False, "it ended a program that ignores End task"
            xdo("click", 1)
            ended = wait_for(lambda: holder.poll() is not None, 4)
            if not ended:
                return False, "Force end didn't end it (or the click missed the button) " + app.output()[-300:]
            # nothing uses the folder now: Done fills for 5 seconds and the window closes
            closed = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 10)
            return bool(closed), "ended with Force end, and the window closed by itself" if closed else "the window stayed open"
        finally:
            if holder.poll() is None:
                holder.kill()
            for w in xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split():
                close_window(w)

    @test("File Locksmith", "a program that closes by itself leaves the list without Refresh, and the window then closes by itself")
    def _():
        folder = tempfile.mkdtemp(prefix="archtoys-locksmith-")
        # holds the folder until it's told to quit (v1.3.6: not 4 s, which a slow start used up)
        holder = subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.read()"], cwd=folder, stdin=subprocess.PIPE)
        try:
            subprocess.run([BIN, "--locksmith", folder], cwd=folder, env=app.env, timeout=10)
            win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 6)
            if not win:
                return False, "no window: " + app.output()[-300:]
            if not settled(win[0]):  # drawn, with it listed
                return False, "its window was never drawn"
            holder.stdin.close()  # it quits on its own now
            holder.wait(10)
            # the list notices within a second, then 5 seconds of Done
            closed = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 14)
            return bool(closed), "it left the list, and the window closed" if closed else "the window stayed open (the list kept it)"
        finally:
            holder.kill()
            for w in xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split():
                close_window(w)

    @test("File Locksmith", "a program run with sudo is never listed or ended: the window says none of yours and closes by itself")
    def _():
        if subprocess.run(["sudo", "-n", "true"], capture_output=True).returncode != 0:
            raise Skip("no sudo without a password here")
        folder = tempfile.mkdtemp(prefix="archtoys-locksmith-")
        held = os.path.join(folder, "held.txt")
        with open(held, "w") as f:
            f.write("x")
        root = subprocess.Popen(["sudo", "-n", sys.executable, "-c",
                                 "import time; f = open('held.txt'); print('ready', flush=True); time.sleep(600)"],
                                cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        root.stdout.readline()
        try:
            subprocess.run([BIN, "--locksmith", folder], cwd=folder, env=app.env, timeout=10)
            win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 6)
            if not win:
                return False, "no window: " + app.output()[-300:]
            if settled(win[0]):
                xdo("windowfocus", "--sync", win[0])
                # where End task would be on a first row
                xdo("mousemove", "--window", win[0], *LS["end"])
                xdo("click", 1)
            closed = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 10)
            alive = root.poll() is None
            return bool(closed) and alive, f"window closed by itself {bool(closed)}, the sudo program still running {alive}"
        finally:
            # sudo passes the signal on to the program it runs
            subprocess.run(["sudo", "-n", "kill", str(root.pid)], capture_output=True)
            root.wait(5)
            for w in xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split():
                close_window(w)

    @test("File Locksmith", "a program whose program file was deleted (an app updated while it runs) is listed, and End task ends it")
    def _():
        folder = tempfile.mkdtemp(prefix="archtoys-locksmith-")
        tool = os.path.join(tempfile.mkdtemp(prefix="archtoys-tool-"), "mytool")
        shutil.copy(shutil.which("sleep"), tool)
        holder = subprocess.Popen([tool, "600"], cwd=folder)
        os.remove(tool)  # Popen returns once it runs
        try:
            subprocess.run([BIN, "--locksmith", folder], cwd=folder, env=app.env, timeout=10)
            win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 6)
            if not win:
                return False, "no window: " + app.output()[-300:]
            if not settled(win[0]):
                return False, "its window was never drawn " + app.output()[-300:]
            xdo("windowfocus", "--sync", win[0])
            xdo("mousemove", "--window", win[0], *LS["end"])
            xdo("click", 1)
            ended = wait_for(lambda: holder.poll() is not None, 4)
            return bool(ended), "ended" if ended else "still running " + app.output()[-300:]
        finally:
            holder.kill()
            for w in xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split():
                close_window(w)

    @test("File Locksmith", "never ends the desktop's own programs: a gnome-shell using the folder has no End task")
    def _():
        folder = tempfile.mkdtemp(prefix="archtoys-locksmith-")
        # sleep under gnome-shell's name, working in the folder
        shell = os.path.join(tempfile.mkdtemp(prefix="archtoys-desktop-"), "gnome-shell")
        shutil.copy(shutil.which("sleep"), shell)
        desk = subprocess.Popen([shell, "600"], cwd=folder)
        try:
            since = app.mark()
            subprocess.run([BIN, "--locksmith", folder], cwd=folder, env=app.env, timeout=10)
            win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 6)
            if not win:
                return False, "no window: " + app.output()[-300:]
            if not settled(win[0]):
                return False, "its window was never drawn"
            # listed without End task, as Archtoys says (v1.3.6: not 2 s of nothing happening)
            if not app.said(since, lambda l: l == "file locksmith: gnome-shell listed, no End task"):
                return False, "it was never listed as the desktop's own: " + app.output()[-300:]
            xdo("windowfocus", "--sync", win[0])
            # where End task would be, twice, then the close button: Archtoys handles them in that order
            for _ in range(2):
                xdo("mousemove", "--window", win[0], *LS["end"])
                xdo("click", 1)
            close_window(win[0])
            if not wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split(), 6):
                return False, "its window didn't close"
            return desk.poll() is None, "it kept running" if desk.poll() is None else "it was ended"
        finally:
            desk.kill()
            for w in xdo("search", "--onlyvisible", "--name", "^File Locksmith$").split():
                close_window(w)
    app.quit()
    fake.terminate()


# File Locksmith's window (1020 x 700), from ui/locksmith.slint: 32 around, the heading 26 px
# and its line 15 px (58 high with IBM Plex's 1.3 a line), 22 under it, then the list: a row
# 18 in, its button 40 high at the right, 20 from the list's edge
LS = {
    "end": (1020 - 32 - 20 - 50, 32 + 58 + 22 + 18 + 20),  # End task, then Force end, on the first row
}


# PowerRename's window (1180 x 760), from ui/rename.slint's layout: the left
# column 430 wide with 28 around it, IBM Plex at 1.3 times its size a line
RN = {
    "search": (200, 150),  # Search for
    "arrow": (379, 150),  # the arrow at its end: the saved, recent and found list
    "replace": (200, 242),  # Replace with
    "tick": lambda row: (485, 127 + 46 * row + 23),  # the All list: its box on a row
    "found": lambda row: (200, 237 + 40 * row),  # the list under the arrow: "Found in your names", a row
    # the right column (Preview): settled() looks there, as the arrow of Search for pulses
    # for as long as S.P.R has more patterns in its list (never still)
    "preview": (430, 0, 750, 760),
}


def rename_info():
    """Where the i after "Replace with" is (the label's width in the app's own font)."""
    return round(28 + text_width("Replace with", 15) + 8 + 11), 200


def rename_checks():
    """PowerRename (v1.2.0) used in its own window: the All tab, S.P.R,
    typing in the fields, the i, and pictures converted when their extension
    says another format (with Undo). X11 (openbox) only: it's driven by clicks
    at places in its window. What's checked is the files on disk and what the
    fields hold (copied with Ctrl+C), never the window's picture."""
    area = "PowerRename"
    if WAYLAND or GNOME_X11:
        skipped(area, "v1.2.0: the All tab, S.P.R, the fields, the i, converting pictures and Undo",
                "driven by clicks at places in its window, checked on X11 (openbox). The renaming is the same on every desktop")
        return
    app = App({"last_page": 0, "rename": {"on": True, "start_last": False}})

    def folder_with(files):
        """A new folder with `files` ({name: bytes}, or names for empty files)."""
        folder = tempfile.mkdtemp(prefix="archtoys-rename-")
        for name in files:
            with open(os.path.join(folder, name), "wb") as f:
                f.write(files[name] if isinstance(files, dict) else b"")
        return folder

    def listed(folder, hidden=False):
        return sorted(n for n in os.listdir(folder) if hidden or not n.startswith("."))

    def open_window(folder, names):
        """`archtoys --rename` as a file manager starts it. Its window, once it's drawn and has the keyboard."""
        before, since = set(shown_windows("PowerRename")), app.mark()
        subprocess.run([BIN, "--rename", *names], cwd=folder, env=app.env, timeout=10)
        win = wait_for(lambda: [w for w in shown_windows("PowerRename") if w not in before], 6)
        if not win:
            raise AssertionError("no PowerRename window: " + app.output()[-300:])
        # S.P.R looks at the names away from the window and fills in Search for when it's done: after
        # that, not after a guess (v1.3.6)
        if not app.said(since, lambda l: l == "rename: S.P.R done", 10):
            raise AssertionError("S.P.R never said it was done: " + app.output()[-300:])
        if not settled(win[0], part=RN["preview"]):
            raise AssertionError("its window was never drawn")
        xdo("windowfocus", "--sync", win[0])
        return win[0]

    def tap(win, at):
        xdo("mousemove", "--window", win, *at)
        time.sleep(0.3)  # a hand rests on it first, like on the main window
        xdo("click", 1)
        time.sleep(0.3)

    def field_text(win, at):
        """What a field holds: selected all and copied, as a person would check it. Read once
        the copy is on the clipboard (the app copies on its own time, a read right after got the one before)."""
        before = "(nothing copied)"
        subprocess.run(["xclip", "-display", DISPLAY_NUM, "-selection", "clipboard"], input=before, text=True, timeout=3)
        wait_for(lambda: clipboard() == before, 3)
        tap(win, at)
        xdo("key", "ctrl+a")
        xdo("key", "ctrl+c")
        wait_for(lambda: clipboard() != before, 3)
        return clipboard()

    def search_text(win):
        return field_text(win, RN["search"])

    def done_window(win):
        """The Done window the renames end with (a new PowerRename window), or None."""
        got = wait_for(lambda: [w for w in shown_windows("PowerRename") if w != win], 15)
        return got[0] if got else None

    def finish(win):
        """Closes the Done window (its originals kept for Undo go then)."""
        done = done_window(win)
        if done:
            close_window(done)
        close_all("PowerRename")

    @test(area, "with nothing in Search for it opens on All, which lists every selected name (a tick off on the third keeps it), and S.P.R fills nothing for unrelated names")
    def _():
        names = ["alpha.txt", "beta.txt", "gamma.txt"]
        folder = folder_with(names)
        win = open_window(folder, names)
        tap(win, RN["tick"](2))  # gamma.txt's box, on the All list
        # typed after what's in Search for: anything S.P.R put there would spoil the search
        tap(win, RN["search"])
        xdo("key", "End")
        xdo("type", "--delay", "40", "a")
        settled(win, part=RN["preview"])
        xdo("key", "Return")
        want = ["bet.txt", "gamma.txt", "lpha.txt"]
        done = wait_for(lambda: listed(folder) == want, 6)
        finish(win)
        return bool(done), f"files now {listed(folder)} (want {want}: the first a gone, gamma kept by its box)"

    holiday = {"folder": folder_with(["Holiday_01.jpg", "Holiday_02.jpg", "Holiday_03.jpg"])}

    @test(area, "S.P.R fills in Search for with what the names share (Holiday), and renames nothing by itself")
    def _():
        folder = holiday["folder"]
        holiday["win"] = win = open_window(folder, listed(folder))
        got = search_text(win) == "Holiday"  # once: S.P.R is done (open_window)
        files = listed(folder)
        return bool(got) and files == ["Holiday_01.jpg", "Holiday_02.jpg", "Holiday_03.jpg"], \
            f"Search for {clipboard()!r}, files {files}"

    @test(area, "the i opens Patterns and variables (Esc there puts Search for back), and Enter renames with what S.P.R found")
    def _():
        folder, win = holiday["folder"], holiday.get("win")
        if not win:
            return False, "no window from the check before"
        tap(win, RN["search"])  # the i opens on the field last typed in
        tap(win, rename_info())
        # in Patterns and variables its own Search for has the keyboard, then Esc closes it. Without that these go
        # to the window's Search for, Esc only leaves it and Enter finds no zzz, so nothing is renamed
        xdo("key", "ctrl+a")
        xdo("type", "--delay", "40", "zzz")
        covered = picture(win, RN["preview"])  # Patterns and variables over the preview
        xdo("key", "Escape")
        # it fades out (260 ms): the preview seen again and still (v1.3.6: not half a second)
        if settled(win, covered, part=RN["preview"]) is None:
            finish(win)
            return False, "Patterns and variables didn't close on Esc"
        xdo("key", "Return")
        want = ["_01.jpg", "_02.jpg", "_03.jpg"]
        renamed = wait_for(lambda: listed(folder) == want, 6)
        recent = wait_for(lambda: (app.config().get("rename") or {}).get("recent_searches", [])[:1] == ["Holiday"], 3)
        finish(win)
        return bool(renamed and recent), f"files now {listed(folder)} (want {want}), recent searches " \
            f"{(app.config().get('rename') or {}).get('recent_searches')}"

    @test(area, "Tab in Search for moves to Replace with, Esc in a field only leaves it (the text stays), a second Esc closes the window")
    def _():
        names = ["one draft.txt", "two draft.txt"]
        folder = folder_with(names)
        win = open_window(folder, names)
        tap(win, RN["search"])
        xdo("key", "ctrl+a")
        xdo("type", "--delay", "40", "draft")
        xdo("key", "Tab")
        xdo("type", "--delay", "40", "final")
        xdo("key", "Escape")
        # the fields read after that Esc, in order: a window it closed gives nothing to copy (v1.3.6: not a look
        # after half a second)
        replace = field_text(win, RN["replace"])
        search = search_text(win)
        open_after_one = win in shown_windows("PowerRename")
        xdo("key", "Escape")  # leaves Search for
        xdo("key", "Escape")  # closes the window
        closed = wait_for(lambda: win not in shown_windows("PowerRename"), 4)
        if not closed:
            close_all("PowerRename")
        untouched = listed(folder) == sorted(names)
        return open_after_one and replace == "final" and search == "draft" and bool(closed) and untouched, \
            f"open after one Esc {open_after_one}, Replace with {replace!r} (want 'final'), Search for {search!r} " \
            f"(want 'draft'), closed by the second Esc {bool(closed)}, files {listed(folder)}"

    @test(area, "several patterns: S.P.R fills in the best (Screenshot), its list under the arrow offers the next (IMG), Enter renames only those")
    def _():
        shots = [f"Screenshot_2026-12-{d}_0915.png" for d in (18, 19, 20, 21)]
        imgs = [f"IMG_2026-12-{d}_0812.jpg" for d in (18, 19, 20)]
        folder = folder_with(shots + imgs)
        win = open_window(folder, shots + imgs)
        first = search_text(win) == "Screenshot"  # once: S.P.R is done (open_window)
        if not first:
            finish(win)
            return False, f"Search for {clipboard()!r} (want 'Screenshot')"
        tap(win, RN["arrow"])
        tap(win, RN["found"](1))  # found: Screenshot (4 names), IMG (3), 2026-12 (all 7)
        picked = search_text(win) == "IMG"  # once: the click on it came first
        untouched = listed(folder) == sorted(shots + imgs)
        xdo("key", "Return")
        want = sorted(shots + [n[3:] for n in imgs])
        renamed = wait_for(lambda: listed(folder) == want, 6)
        finish(win)
        return bool(picked and untouched and renamed), \
            f"picked IMG {bool(picked)} ({clipboard()!r}), nothing renamed before Enter {untouched}, files now {listed(folder)}"
    app.quit()

    # converting: the window opens on Extension only (the last rename's options, start_last)
    have_magick = shutil.which("convert") or shutil.which("magick")
    app = App({"last_page": 0, "rename": {"on": True, "start_last": True, "last": {"part": "Ext"}}})
    from PIL import Image
    see_through = Image.new("RGBA", (64, 48), (0, 0, 0, 0))
    see_through.paste((220, 30, 30, 255), (32, 0, 64, 48))  # the right half red, the left see-through
    png = io.BytesIO()
    see_through.save(png, "PNG")
    png = png.getvalue()
    broken = b"\x89PNG\r\n\x1a\n" + b"not a picture after all " * 20  # a PNG by its first bytes only
    conv = {}

    def rename_ext(folder, names, search, replace):
        win = open_window(folder, names)
        for field, text in ((RN["search"], search), (RN["replace"], replace)):
            tap(win, field)
            xdo("key", "ctrl+a")
            xdo("type", "--delay", "40", text)
        settled(win, part=RN["preview"])
        xdo("key", "Return")
        return win

    @test(area, "a PNG with see-through parts renamed to .jpg becomes a real JPG (white where it was see-through), one ImageMagick can't read stays as it was")
    def _():
        if not have_magick:
            raise Skip("ImageMagick isn't installed")
        conv["folder"] = folder = folder_with({"pic.png": png, "broken.png": broken})
        win = rename_ext(folder, ["pic.png", "broken.png"], "png", "jpg")
        jpg = os.path.join(folder, "pic.jpg")
        is_jpeg = lambda: os.path.exists(jpg) and open(jpg, "rb").read(3) == b"\xff\xd8\xff" and image_size(jpg)
        made = wait_for(lambda: is_jpeg() and not os.path.exists(os.path.join(folder, "pic.png")), 15)
        conv["done"] = done_window(win)
        if not made:
            return False, f"files now {listed(folder, True)}: " + app.output()[-300:]
        with Image.open(jpg) as img:
            size, clear, red = img.size, img.convert("RGB").getpixel((12, 24)), img.convert("RGB").getpixel((50, 24))
        white = min(clear) >= 235
        reddish = red[0] >= 180 and red[1] <= 80 and red[2] <= 80
        kept = open(os.path.join(folder, "broken.png"), "rb").read() == broken and not os.path.exists(os.path.join(folder, "broken.jpg"))
        return size == (64, 48) and white and reddish and kept, \
            f"pic.jpg {size}, see-through part {clear} (want white), red part {red}, broken.png kept as it was {kept}"

    @test(area, "Undo brings the PNG back byte for byte, the JPG goes, and nothing hidden is left once Done closes")
    def _():
        if not have_magick:
            raise Skip("ImageMagick isn't installed")
        folder, done = conv.get("folder"), conv.get("done")
        if not done:
            return False, "no Done window after the rename"
        settled(done)
        _, _, _, h = window_box(done)
        tap(done, (62, h - 32 - 22))  # Undo the new name, the first button of the bottom row
        pic = os.path.join(folder, "pic.png")
        back = wait_for(lambda: os.path.exists(pic) and open(pic, "rb").read() == png
                        and not os.path.exists(os.path.join(folder, "pic.jpg")), 6)
        close_window(done)
        clean = wait_for(lambda: not [n for n in listed(folder, True) if n.startswith(".")], 4)
        return bool(back and clean), f"files now {listed(folder, True)} (want broken.png and pic.png, its first bytes back)"

    @test(area, "a .jpg that's really a PNG, renamed to .png, is only renamed (the same bytes)")
    def _():
        folder = folder_with({"fake.jpg": png})
        win = rename_ext(folder, ["fake.jpg"], "jpg", "png")
        new = os.path.join(folder, "fake.png")
        same = wait_for(lambda: os.path.exists(new) and open(new, "rb").read() == png, 6)
        finish(win)
        clean = wait_for(lambda: listed(folder, True) == ["fake.png"], 4)
        return bool(same and clean), f"files now {listed(folder, True)} (want fake.png with fake.jpg's bytes)"
    app.quit()


def resize_turn_checks():
    """Image Resizer's Custom window (v1.2.0): Rotate or flip, each picture's
    own turn or the same for all, and none with it off. Checked by the
    pictures it makes: their size and their corners' colors against Pillow
    turning the same picture. X11 (openbox) only: driven by clicks at places
    in its window (ui/resize.slint's layout)."""
    area = "Image Resizer"
    if WAYLAND or GNOME_X11:
        skipped(area, "v1.2.0: Rotate or flip, Same turn for all, and off", "driven by clicks at places in its window, checked on X11 (openbox)")
        return
    if not (shutil.which("convert") or shutil.which("magick")):
        skipped(area, "v1.2.0: Rotate or flip, Same turn for all, and off", "ImageMagick isn't installed")
        return
    from PIL import Image
    # 120 x 80, a color in each quarter: any turn puts another one in each corner
    source = Image.new("RGB", (120, 80))
    for box, rgb in (((0, 0, 60, 40), (230, 30, 30)), ((60, 0, 120, 40), (30, 200, 60)),
                     ((0, 40, 60, 80), (40, 60, 230)), ((60, 40, 120, 80), (240, 220, 30))):
        source.paste(rgb, box)
    app = App({"last_page": 0, "resize_on": True})

    def size_of(win):
        return window_box(win)[2:]

    def tap(win, at):
        xdo("mousemove", "--window", win, round(at[0]), round(at[1]))
        time.sleep(0.3)  # a hand rests on it first
        xdo("click", 1)
        time.sleep(0.3)

    # the Turn row, from the window's width (the rows start 116 in, 24 from the right edge)
    def at(win, what):
        w = size_of(win)[0]
        col = (w - 140 - 8) / 2
        return {"switch": (w - 44, 208), "same": (w - 44, 642),
                "rotate right": (116 + col * 1.5 + 8, 545), "flip upside down": (116 + col * 1.5 + 8, 593),
                "second picture": (116 + 74 + 32, 491)}[what]

    def open_custom():
        """Custom for a.png and b.png in a new folder, Rotate or flip on once the pictures are known."""
        close_all("Image Resizer")
        folder = tempfile.mkdtemp(prefix="archtoys-turn-")
        for name in ("a.png", "b.png"):
            source.save(os.path.join(folder, name))
        subprocess.run([BIN, "--resize", "custom", "a.png", "b.png"], cwd=folder, env=app.env, timeout=10)
        win = wait_for(lambda: shown_windows("Image Resizer"), 6)
        if not win:
            raise AssertionError("no Custom window: " + app.output()[-300:])
        win = win[0]
        xdo("windowmove", win, 0, 0)  # room below it: it grows with the Turn row
        settled(win)
        base = size_of(win)[1]
        tap(win, at(win, "switch"))
        # the preview, the pictures, the buttons and Same turn for all (only
        # there for 2 pictures, so once they're known) make it 434 taller
        if not wait_for(lambda: size_of(win)[1] - base >= 430, 8):
            raise AssertionError(f"Rotate or flip didn't open its row with both pictures (height {base} then {size_of(win)[1]})")
        settled(win)
        return folder, win

    def resize(folder, win):
        """Resize, then the two new pictures (or None)."""
        outs = [os.path.join(folder, n) for n in ("a-resized.png", "b-resized.png")]
        if any(os.path.exists(p) for p in outs):
            raise AssertionError("a picture was made before Resize")
        w, h = size_of(win)
        tap(win, (w - 64, h - 44))  # Resize 2 pictures, at the bottom right
        made = wait_for(lambda: all(image_size(p) for p in outs), 15)
        close_all("Image Resizer")  # the summary
        return outs if made else None

    def turned_like(path, want):
        """The picture is `want`'s size, and its 4 corners have `want`'s colors."""
        with Image.open(path) as img:
            img = img.convert("RGB")
            if img.size != want.size:
                return False, f"{os.path.basename(path)} {img.size[0]}x{img.size[1]} (want {want.size[0]}x{want.size[1]})"
            w, h = img.size
            spots = [(2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3)]
            got, wanted = [img.getpixel(s) for s in spots], [want.getpixel(s) for s in spots]
        ok = all(max(abs(a - b) for a, b in zip(g, x)) <= 40 for g, x in zip(got, wanted))
        return ok, f"{os.path.basename(path)} corners {got} (want {wanted})"

    def both(outs, want_a, want_b):
        if not outs:
            return False, "the pictures weren't made: " + app.output()[-300:]
        (ok_a, a), (ok_b, b) = turned_like(outs[0], want_a), turned_like(outs[1], want_b)
        return ok_a and ok_b, f"{a}, {b}"

    how = getattr(Image, "Transpose", Image)  # Pillow before 9.1 (Ubuntu 22.04) has the plain names
    right = source.transpose(how.ROTATE_270)  # a quarter turn clockwise, as ImageMagick's -rotate 90
    upside = source.transpose(how.FLIP_TOP_BOTTOM)

    @test(area, "Rotate or flip: each picture gets its own turn (a rotated right, b flipped upside down), Same turn for all on then off gives each its own back")
    def _():
        folder, win = open_custom()
        tap(win, at(win, "rotate right"))  # the first picture is picked
        tap(win, at(win, "second picture"))
        tap(win, at(win, "flip upside down"))
        tap(win, at(win, "same"))  # on: both take b's turn
        tap(win, at(win, "same"))  # off: each its own again
        return both(resize(folder, win), right, upside)

    @test(area, "Same turn for all gives every picture the picked one's turn (both rotated right, the size swapped)")
    def _():
        folder, win = open_custom()
        tap(win, at(win, "rotate right"))
        tap(win, at(win, "same"))
        return both(resize(folder, win), right, right)

    @test(area, "with Rotate or flip switched off again, the pictures are made without the turn")
    def _():
        folder, win = open_custom()
        tap(win, at(win, "rotate right"))
        tall = size_of(win)[1]
        tap(win, at(win, "switch"))
        wait_for(lambda: size_of(win)[1] < tall - 400, 4)  # the Turn row closed, Resize moved up
        return both(resize(folder, win), source, source)
    app.quit()


def ruler_checks(wm):
    """The Screen Ruler on the frozen screen (full screen, so it needs the window manager too)."""
    if WAYLAND and not GNOME and wl.major >= 6:
        results.append(("Screen Ruler", "all checks", None, "skipped on Wayland (Plasma 6)"))
        return
    # (Wayland: Archtoys owning the hotkeys, so its Settings section is laid out as on X11)
    app = App({"last_page": 1}, extra_env={"ARCHTOYS_HOTKEY_BACKEND": "x11"} if WAYLAND else None)
    history = os.path.join(app.home, ".local", "share", "archtoys", "ruler-history.json")

    def entries():
        try:
            with open(history) as f:
                return json.load(f)
        except (OSError, ValueError):
            return []

    def open_ruler():
        """The ruler up with the keyboard, or the check fails."""
        # the last one closed first: a start while it's still closing is ignored
        if not wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4):
            raise AssertionError("the ruler before never closed")
        return app.ready(app.start_toy("ctrl+super+m", "--measure"), "ruler")

    def need_wm():
        if not wm:
            raise Skip("openbox isn't installed (the ruler needs a window manager to go full screen)")

    @test("Screen Ruler", "the sidebar's ruler opens its page")
    def _():
        app.click(*AT["rail_ruler"])
        app.shot("ruler-page")
        return bool(wait_for(lambda: app.config().get("last_page") == 3, 3)), f"last_page {app.config().get('last_page')}"

    @test("Screen Ruler", "Ctrl+Super+M, then a click inside a square copies its size (Spacing)")
    def _():
        need_wm()
        open_ruler()
        fresh_clipboard()
        app.aim(*swatch_center("blue"))
        app.shot("ruler-spacing")
        xdo("click", 1)
        got = wait_for(lambda: clipboard().strip() == "120 × 120 px", 4)
        saved = (wait_for(lambda: entries()[:1], 3) or [])  # written just after the copy
        ok = bool(got) and saved and saved[0].get("mode") == "Spacing" and saved[0].get("shapes") == [[120, 120]]
        return ok, f"clipboard {clipboard()!r}, history {saved}"

    @test("Screen Ruler", "Ctrl+3 measures across (Horizontal), Enter copies the width")
    def _():
        need_wm()
        open_ruler()
        fresh_clipboard()
        app.aim(*swatch_center("red"))
        xdo("key", "ctrl+3")
        xdo("key", "Return")
        got = wait_for(lambda: clipboard().strip() == "120 px", 4)
        saved = wait_for(lambda: entries()[:1] and entries()[0].get("mode") == "Horizontal", 3)  # written just after the copy
        return bool(got) and bool(saved), f"clipboard {clipboard()!r}, newest {entries()[:1]}"

    @test("Screen Ruler", "Ctrl+4 measures up and down (Vertical): on an empty screen, exactly its height")
    def _():
        need_wm()
        open_ruler()
        fresh_clipboard()
        app.aim(SCREEN[0] - 20, SCREEN[1] // 2)  # right of the squares: nothing above or below
        xdo("key", "ctrl+4")
        xdo("key", "Return")
        # GNOME on X11: its black top bar is in the frozen screen, an edge
        want = f"{SCREEN[1] - (wl.eval('Main.panel.height') or 0) if GNOME_X11 else SCREEN[1]} px"
        got = wait_for(lambda: clipboard().strip() == want, 4)
        saved = wait_for(lambda: entries()[:1] and entries()[0].get("mode") == "Vertical", 3)
        return bool(got) and bool(saved), f"clipboard {clipboard()!r}, want {want!r}, newest {entries()[:1]}"

    # (each scroll notch is 5, but winit 0.30 counts a fake X11 wheel click
    # like xdotool's twice: 3 notches down from 30 give 15 or 0, 11 up give
    # 70 or 110, and the measurements are the same either way)
    @test("Screen Ruler", "the scroll wheel changes the tolerance: lower splits the strip of two grays, higher reaches the whole screen")
    def _():
        need_wm()
        got = []
        for scroll, notches, want in ((None, 0, "200 px"), (5, 3, "100 px"), (4, 11, f"{SCREEN[0]} px")):
            open_ruler()
            fresh_clipboard()
            xdo("key", "ctrl+3")
            app.aim(STRIP_AT[0] + 50, STRIP_AT[1] + 30)  # the darker half
            for _ in range(notches):  # each notch 5 (down: less, up: more): in order with the Enter after them
                xdo("click", scroll)
            if scroll == 5:
                app.shot("ruler-tolerance")
            xdo("key", "Return")
            got.append((wait_for(lambda: clipboard().strip() == want and want, 4) or clipboard().strip(), want))
        saved = wait_for(lambda: app.config().get("ruler_tolerance") in (70, 110), 3)
        return all(g == w for g, w in got) and bool(saved), f"{got}, saved tolerance {app.config().get('ruler_tolerance')}"

    @test("Screen Ruler", "Esc closes it without copying")
    def _():
        need_wm()
        before = len(entries())
        open_ruler()
        fresh_clipboard()
        app.aim(*swatch_center("green"))
        xdo("key", "Escape")
        # closed: Esc was handled, and a copy would have come with it, before the close
        closed = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)
        return bool(closed) and len(entries()) == before and clipboard() == NOTHING, \
            f"closed {bool(closed)}, history {before} then {len(entries())}, clipboard {clipboard()!r}"

    @test("Screen Ruler", "Bounds: Shift-click keeps a box, 3 at most, Ctrl+C copies them all")
    def _():
        need_wm()
        open_ruler()
        fresh_clipboard()
        xdo("key", "ctrl+1")
        # each drag's ends once the ruler saw the pointer there: the sizes are exact
        for i, (w, h) in enumerate([(100, 50), (80, 40), (60, 30), (40, 20)]):
            x, y = 200 + i * 150, 400
            app.aim(x, y)
            xdo("mousedown", 1)
            xdo("mousemove", x + w // 2, y + h // 2)
            app.aim(x + w, y + h)
            xdo("mouseup", 1)
            if i < 3:  # keep it (the third doesn't fit: 2 kept + the one drawn)
                app.aim(1500, 950)
                xdo("keydown", "shift")
                xdo("click", 1)
                xdo("keyup", "shift")
        app.shot("ruler-bounds")
        xdo("key", "ctrl+c")
        want = "100 × 50, 80 × 40, 40 × 20 px"
        got = wait_for(lambda: clipboard().strip() == want, 4)
        return bool(got), f"clipboard {clipboard()!r}, want {want!r}"

    @test("Screen Ruler", "Settings: Units cm is saved")
    def _():
        not_on_kwin6("Fedora's fonts lay Settings out a little differently, so a click can miss the switch")
        app.click(*AT["rail_settings"], settle=True)
        wx, wy, _, _ = app.geometry()
        xdo("mousemove", wx + 500, wy + 400)
        top = settled(app.win)
        for _ in range(RULER_NOTCHES):
            xdo("click", 5)
        if settled(app.win, top) is None:  # scrolled all the way
            return False, "Settings didn't scroll and stop"
        app.shot("ruler-settings")
        app.click(*R("s_ruler_cm"))
        return bool(wait_for(lambda: app.config().get("ruler_units") == 1, 3)), f"ruler_units {app.config().get('ruler_units')}"

    @test("Screen Ruler", "the − and + buttons change the tolerance by 5 (Settings: Change the tolerance with)")
    def _():
        not_on_kwin6("Fedora's fonts lay Settings out a little differently, so a click can miss the switch")
        need_wm()
        app.click(*R("s_ruler_buttons"))
        if not wait_for(lambda: app.config().get("ruler_buttons") is True, 3):
            return False, f"ruler_buttons {app.config().get('ruler_buttons')}"
        before = app.config().get("ruler_tolerance")
        open_ruler()
        xdo("key", "ctrl+3")
        app.shot("ruler-buttons")
        for _ in range(2):  # the toolbar's buttons: Slint follows the pointer there itself
            app.aim(*RULER_PLUS, seen=False)
            xdo("click", 1)
        app.aim(*RULER_MINUS, seen=False)
        xdo("click", 1)
        xdo("key", "Escape")
        # saved once, as it closes: the value itself, not the first change
        after = wait_for(lambda: app.config().get("ruler_tolerance") == before + 5, 4)
        return bool(after), f"tolerance {before} then {app.config().get('ruler_tolerance')} (want {before + 5}: +5 +5 -5)"
    app.quit()

    # Scaled pixels (Settings, off by default) at 200%: sizes as apps see them
    name = "Scaled pixels on, at 200% (SLINT_SCALE_FACTOR=2): a 120 px square measures 60 × 60"
    if WAYLAND:
        skipped("Screen Ruler", name, "on Wayland the scale is the desktop's (one 100% screen here), SLINT_SCALE_FACTOR is checked on X11")
        return
    app = App({"last_page": 1, "ruler_logical": True}, extra_env={"SLINT_SCALE_FACTOR": "2"})

    @test("Screen Ruler", name)
    def _():
        need_wm()
        # twice as big, the window would cover the squares in the frozen screen: to the tray
        close_window(app.win)
        wait_for(lambda: not shown_windows("Archtoys"), 6)
        open_ruler()
        fresh_clipboard()
        app.aim(*swatch_center("blue"))
        xdo("click", 1)
        got = wait_for(lambda: clipboard().strip() == "60 × 60 px", 4)
        return bool(got), f"clipboard {clipboard()!r} (120 × 120 screen pixels)"
    app.quit()


CARD_NOT_NOW, CARD_TURN_ON = (533, 490), (668, 490)  # GNOME's first-start card, in the 1000 x 700 window
UUID = "archtoys@mujtaba1i.github.io"


def gsettings_list(key):
    return re.findall(r"'([^']*)'", run("gsettings", "get", "org.gnome.shell", key).stdout)


def gnome_checks():
    """GNOME only (v0.9.4): the first-start card and Turn on; with --helper,
    what the helper does (fade, the window's place, captures without the
    pointer, the tray icon, and that only Archtoys may use it)."""
    if not HELPER:
        app = App({"gnome_card_shown": False})

        @test("GNOME", "the first start shows the card about the helper, and Not now closes it for good")
        def _():
            app.shot("gnome-card")
            app.click(*CARD_NOT_NOW)
            return bool(wait_for(lambda: app.config().get("gnome_card_shown") is True, 3)), \
                f"gnome_card_shown {app.config().get('gnome_card_shown')}"
        app.quit()

        before = gsettings_list("enabled-extensions")
        app = App({"gnome_card_shown": False})

        @test("GNOME", "Turn on installs the helper for this version, turns it on in GNOME and asks to log out")
        def _():
            app.click(*CARD_TURN_ON, wait=0)
            folder = os.path.join(app.home, ".local", "share", "gnome-shell", "extensions", UUID)
            with open(os.path.join(REPO, "Cargo.toml")) as f:
                want = next(l.split('"')[1] for l in f if l.startswith("version"))
            state = {}

            def done():
                """All of it (v1.3.6: looked at until it's all there, not once after 2 s)."""
                try:
                    with open(os.path.join(folder, "metadata.json")) as f:
                        state["version"] = json.load(f).get("version-name")
                except (OSError, ValueError):
                    state["version"] = None
                enabled = gsettings_list("enabled-extensions")
                state["enabled"] = UUID in enabled
                state["others"] = all(u in enabled for u in before if u != UUID)
                out = os.path.join(app.home, "logged-out.txt")
                state["asked"] = os.path.exists(out) and "--logout" in open(out).read()
                return state["version"] == want and os.path.exists(os.path.join(folder, "extension.js")) and state["enabled"] \
                    and state["others"] and state["asked"]
            ok = wait_for(done, 5)
            return bool(ok), f"version {state['version']} (want {want}), turned on {state['enabled']}, the others kept {state['others']}, " \
                f"log out asked {state['asked']}"
        # the session's list as it was (the CI extension stays on)
        run("gsettings", "set", "org.gnome.shell", "enabled-extensions", json.dumps(before).replace('"', "'"))
        app.quit()
        return

    @test("GNOME helper", "it runs inside GNOME Shell")
    def _():
        state = wl.eval(f"Main.extensionManager.lookup('{UUID}')?.state")
        return state == 1, f"state {state} (1 is on)"

    app = App(dict(PICKER, setting_minimize=True), real_screen=True)

    @test("GNOME helper", "a pick fades the window out where it is, and back in afterwards")
    def _():
        before = app.geometry()
        since = app.mark()
        subprocess.run([BIN, "--pick"], env=app.env, timeout=10)
        opacity = lambda: wl.eval(f"(() => {{ {wl.find(app.win)} return w ? w.get_compositor_private().opacity : null; }})()")
        faded = wait_for(lambda: opacity() == 0, 5)
        during = app.geometry()
        minimized = wl.eval(f"(() => {{ {wl.find(app.win)} return w ? w.minimized : null; }})()")
        app.ready(app.picker_up(since), "picker")  # up and with the keyboard: Esc before goes to the desktop
        xdo("key", "Escape")
        if app.outcome() != "picker: cancelled":
            return False, "Esc didn't cancel the pick"
        back = wait_for(lambda: opacity() == 255, 5)
        return bool(faded and back) and during == before and minimized is False, \
            f"faded {bool(faded)}, back {bool(back)}, place {before} then {during}, minimized {minimized}"

    @test("GNOME helper", "a capture has no mouse pointer in it")
    def _():
        # the pointer over plain background: in the frozen screen that spot must stay plain
        spot = (1300, 500)
        xdo("mousemove", *spot)  # there once it's answered (gnome-input.py reads where GNOME put it)
        since = app.mark()
        subprocess.run([BIN, "--pick"], env=app.env, timeout=10)
        app.ready(app.picker_up(since), "frozen screen")
        # the real pointer away from the spot, once the frozen screen saw it move (it's laid out and gets the mouse)
        app.aim(200, 900)
        # GNOME shows the frozen window whole: without this a screenshot of the live screen passed too (v1.3.6)
        shown = ("(() => { const w = global.display.focus_window; const a = w && w.get_compositor_private();"
                 " return !!a && w.get_title() === 'Archtoys Picker' && a.visible && a.opacity === 255; })()")
        if not wait_for(lambda: wl.eval(shown) is True, 5):
            xdo("key", "Escape")
            return False, "the frozen screen's window was never shown whole"
        from PIL import Image
        path = os.path.join(wl.runtime, "frozen.png")
        run("gdbus", "call", "--session", "--dest", "org.gnome.Shell.Screenshot", "--object-path", "/org/gnome/Shell/Screenshot",
            "--method", "org.gnome.Shell.Screenshot.Screenshot", "false", "false", path)
        with Image.open(path) as img:
            area = img.convert("RGB").crop((spot[0] - 4, spot[1] - 4, spot[0] + 24, spot[1] + 30))
            colors = len(set(area.getdata()))
        xdo("key", "Escape")
        cancelled = app.outcome() == "picker: cancelled"
        fell_back = "without the mouse pointer didn't work" in app.output()
        return colors == 1 and not fell_back and cancelled, \
            f"{colors} colors where the pointer was (1 is plain), fell back to the portal {fell_back}, closed with Esc {cancelled}"

    @test("GNOME helper", "the window comes back where it was closed")
    def _():
        wl.eval(f"(() => {{ {wl.find(app.win)} w.move_frame(true, 300, 150); return true; }})()")
        wl.places.clear()
        if not wait_for(lambda: app.geometry()[:2] == (300, 150), 5):  # moved, not half a second later
            return False, f"GNOME didn't move it to 300, 150 (it's at {app.geometry()[:2]})"
        want = app.geometry()[:2]
        close_window(app.win)
        wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys$"), 6)  # hidden before it's asked back
        run(BIN, env=app.env, timeout=20)  # a second launch shows it again
        app.win = wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys$").split("\n")[0], 5) or app.win
        wl.places.clear()
        got = wait_for(lambda: (lambda g: g if g == want else None)(app.geometry()[:2]), 3) or app.geometry()[:2]
        return got == want, f"placed at {got}, was {want}"

    @test("GNOME helper", "the tray icon shows where no AppIndicator host runs, and its menu works")
    def _():
        shown = wl.eval(f"!!Main.panel.statusArea['{UUID}']")
        wl.eval(f"(() => {{ const m = Main.panel.statusArea['{UUID}'].menu; const it = m._getMenuItems()"
                ".find(i => i.label && i.label.text === 'Keep the screen on'); it.toggle(); return true; })()")
        off = wait_for(lambda: app.config().get("awake_screen_on") is False, 4)
        return bool(shown and off), f"icon {shown}, Keep the screen on turned off {bool(off)}"

    @test("GNOME helper", "with an AppIndicator host running, it leaves the icon to it (never two)")
    def _():
        from gi.repository import Gio, GLib
        bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        own = lambda method: bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", method,
                                           GLib.Variant("(su)" if method == "RequestName" else "(s)",
                                                        ("org.kde.StatusNotifierWatcher", 0) if method == "RequestName"
                                                        else ("org.kde.StatusNotifierWatcher",)), None, Gio.DBusCallFlags.NONE, 3000, None)
        own("RequestName")
        gone = wait_for(lambda: wl.eval(f"!Main.panel.statusArea['{UUID}']"), 4)
        own("ReleaseName")
        back = wait_for(lambda: wl.eval(f"!!Main.panel.statusArea['{UUID}']"), 4)
        return bool(gone and back), f"hidden while a host ran {bool(gone)}, back after {bool(back)}"

    @test("GNOME helper", "another program can't use it (no screenshots for others)")
    def _():
        out = run("gdbus", "call", "--session", "--dest", "org.gnome.Shell", "--object-path", "/io/github/Mujtaba1i/Archtoys/Shell",
                  "--method", "io.github.Mujtaba1i.Archtoys.Shell.Screenshot", "false")
        return "AccessDenied" in out.stderr and not out.stdout.strip(), (out.stderr.strip() or out.stdout.strip())[:160]

    errors = [l for l in app.output().splitlines() if "GNOME helper" in l and not ci_note(l)]
    # the tray menu's Quit (it saves config.json, a kill wouldn't)
    run("gdbus", "call", "--session", "--dest", "io.github.Mujtaba1i.Archtoys", "--object-path", "/io/github/Mujtaba1i/Archtoys",
        "--method", "io.github.Mujtaba1i.Archtoys.TrayAction", "quit", "0", env=app.env)
    quit_ok = wait_for(lambda: not app.running(), 5)
    app.quit()

    @test("GNOME helper", "Quit, and the window's place is saved for the next start")
    def _():
        saved = app.config().get("window_geometry")
        return bool(quit_ok) and bool(saved) and saved[:2] == [300, 150], f"quit {bool(quit_ok)}, window_geometry {saved} (moved to 300, 150)"

    app = App(dict(PICKER, window_geometry=[400, 120, 520, 595]))

    @test("GNOME helper", "started fresh, the window opens where config.json says")
    def _():
        got = app.geometry()[:2]
        return got == (400, 120 + GnomeShell.TITLE_BAR), f"at {got} (want 400, {120 + GnomeShell.TITLE_BAR})"
    app.quit()

    # FancyZones: two halves, as the Archtoys window is too wide for a third of the screen
    halves = {"name": "Halves", "root": {"Split": {"across": True, "parts": [[0.5, "Zone"], [0.5, "Zone"]]}}, "space": 0}
    # the window's middle (x 600) in the left half
    app = App(dict(PICKER, window_geometry=[100, 120, 1000, 700], zones={"on": True, "win_arrows": True, "layouts": [halves]}))
    work = wl.eval("(() => { const w = Main.layoutManager.getWorkAreaForMonitor(0); return [w.x, w.y, w.width, w.height]; })()")
    half = work[2] // 2 if work else SCREEN[0] // 2

    @test("GNOME helper", "FancyZones: Super + Right puts the window in a zone, again in the next one")
    def _():
        # the helper has the zones' keys (v1.3.6: not a second's guess)
        if not app.said(0, lambda l: l == "zones: GNOME helper has the keys"):
            return False, "Archtoys never said the helper has the zones' keys: " + app.output()[-300:]
        app.key("super+Right", wait=0)
        first = wait_for(lambda: (lambda g: g if abs(g[0] - work[0]) <= 2 and abs(g[2] - half) <= 2 else None)(app.geometry()), 3) \
            or app.geometry()
        app.key("super+Right", wait=0)
        second = wait_for(lambda: (lambda g: g if abs(g[0] - work[0] - half) <= 2 else None)(app.geometry()), 3) or app.geometry()
        ok = abs(first[0] - work[0]) <= 2 and abs(first[2] - half) <= 2 and abs(second[0] - work[0] - half) <= 2
        return ok, f"after one {first}, after two {second} (halves {half} wide from x {work[0]})"

    @test("GNOME helper", "FancyZones: Shift while dragging the window shows the zones, the drop puts it in one")
    def _():
        shown = "global.window_group.get_children().filter(a => a.name === 'archtoys-zones').length"
        x, y = app.geometry()[:2]
        xdo("mousemove", x + AT["drag_bar"][0], y + AT["drag_bar"][1])
        time.sleep(0.4)
        xdo("mousedown", 1)
        for step in range(1, 6):
            xdo("mousemove", x + AT["drag_bar"][0] - step * 60, y + AT["drag_bar"][1] + step * 20)
            time.sleep(0.1)
        xdo("keydown", "shift")
        xdo("mousemove", work[0] + half // 2, work[1] + work[3] // 2)
        drawn = wait_for(lambda: wl.eval(shown) == 1, 3)
        app.shot("zones-gnome")
        xdo("mouseup", 1)
        xdo("keyup", "shift")
        gone = wait_for(lambda: wl.eval(shown) == 0, 3)
        placed = wait_for(lambda: app.geometry()[:3] == (work[0], work[1], half) or None, 3)
        return bool(drawn and gone and placed), f"zones drawn {bool(drawn)}, gone after {bool(gone)}, window at {app.geometry()} (want {work[0]}, {work[1]}, {half} wide)"

    @test("GNOME helper", "FancyZones: dragged out of its zone (no Shift), the window gets its size from before the zones back")
    def _():
        x, y, w, _ = app.geometry()
        if abs(w - half) > 2:
            return False, f"not in a zone to start with: {app.geometry()}"
        start = (x + AT["drag_bar"][0], y + AT["drag_bar"][1])
        xdo("mousemove", *start)
        time.sleep(0.4)
        xdo("mousedown", 1)
        for step in range(1, 9):
            xdo("mousemove", start[0] + step * 30, start[1] + step * 25)
            time.sleep(0.1)
        xdo("mouseup", 1)
        back = wait_for(lambda: (lambda g: g if g[2:] == (1000, 700) else None)(app.geometry()), 3)
        return bool(back), f"window {app.geometry()} (want 1000 x 700, its size before the zones)"

    @test("GNOME helper", "FancyZones: Win + Ctrl + 2 puts the window in the second zone, Win + Ctrl + 3 does nothing with two")
    def _():
        app.key("super+ctrl+2", wait=0)
        second = wait_for(lambda: (lambda g: g if abs(g[0] - work[0] - half) <= 2 and abs(g[2] - half) <= 2 else None)(app.geometry()), 3)
        if not second:
            return False, f"window {app.geometry()} (want x {work[0] + half}, {half} wide)"
        since = app.mark()
        app.key("super+ctrl+3", wait=0)
        # Archtoys says it has no third zone (v1.3.6: not a short look for nothing happening)
        if not app.said(since, lambda l: l == "zones: no zone 3"):
            return False, "Archtoys never said it has no zone 3: " + app.output()[-300:]
        return app.geometry() == second, f"in the second zone {second}, after Win + Ctrl + 3 {app.geometry()}"
    skipped("GNOME helper", "FancyZones: Win + Ctrl + Page Down", "needs another app's window in the zone, and this session has only Archtoys. X11 checks it")
    errors += [l for l in app.output().splitlines() if ("GNOME helper" in l or "zones:" in l) and not ci_note(l)]
    app.quit()

    errors += awake_tile_checks()

    @test("GNOME helper", "Archtoys printed no helper errors")
    def _():
        return not errors, "; ".join(errors)[:300]


CAFFEINE = "caffeine@patapon.info"
# Awake's tile in Quick Settings (the helper adds it): [checked], or [] when there's none
AWAKE_TILE = ("(() => { const qs = Main.panel.statusArea.quickSettings;"
              " const items = [...(qs.menu && qs.menu._grid ? qs.menu._grid.get_children() : []),"
              " ...(qs._indicators ? qs._indicators.get_children().flatMap(i => i.quickSettingsItems || []) : [])];"
              " const t = items.find(c => c && c.title === 'Awake');")


def awake_tile_checks():
    """GNOME with the helper (v1.2.0): Awake's Quick Settings tile, and how it
    steps aside for the Caffeine extension (a stand-in, loaded into GNOME
    Shell, never turned on). The notes are counted as they're sent
    (dbus-monitor on org.freedesktop.Notifications.Notify). What Archtoys
    printed about the helper, for the no-errors check."""
    printed = []
    tile = lambda: (lambda got: got[0] if got else None)(wl.eval(AWAKE_TILE + " return t ? [!!t.checked] : []; })()"))
    click = lambda: wl.eval(AWAKE_TILE + " if (t) t.emit('clicked', 1); return !!t; })()")

    app = App(PICKER)

    @test("Awake", "GNOME: Quick Settings has Awake's tile while Archtoys runs, and it turns Awake on and off")
    def _():
        if wait_for(lambda: tile() is not None, 5) is not True:
            return False, "no Awake tile in Quick Settings: " + app.output()[-300:]
        click()
        on = wait_for(lambda: tile() is True, 4)
        click()
        off = wait_for(lambda: tile() is False, 4)
        return bool(on and off), f"on after a click {bool(on)}, off after another {bool(off)}"
    printed += [l for l in app.output().splitlines() if "GNOME helper" in l and not ci_note(l)]
    app.quit()

    @test("Awake", "GNOME: the tile goes when Archtoys quits")
    def _():
        gone = wait_for(lambda: tile() is None, 5)
        return bool(gone), f"tile {tile()}"

    if not shutil.which("dbus-monitor"):
        skipped("Awake", "GNOME: next to Caffeine, the tile hides, a note says so once, and the setting shows it", "dbus-monitor isn't installed (it counts the notes)")
        return printed
    # the stand-in, as GNOME loads an extension installed while it runs
    folder = os.path.join(os.path.expanduser("~"), ".local", "share", "gnome-shell", "extensions", CAFFEINE)
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "metadata.json"), "w") as f:
        json.dump({"uuid": CAFFEINE, "name": "Caffeine (end to end stand-in)", "description": "Does nothing",
                   "shell-version": [str(wl.major)]}, f)
    with open(os.path.join(folder, "extension.js"), "w") as f:
        f.write("export default class Stub { enable() {} disable() {} }\n")
    wl.eval(f"(() => {{ const m = Main.extensionManager; if (!m.lookup('{CAFFEINE}')) m.loadExtension("
            f"m.createExtensionObject('{CAFFEINE}', imports.gi.Gio.File.new_for_path({json.dumps(folder)}), 2)); return true; }})()")
    log = os.path.join(tempfile.mkdtemp(prefix="archtoys-notes-"), "notify.log")
    monitor = subprocess.Popen(["dbus-monitor", "--session", "type='method_call',interface='org.freedesktop.Notifications',member='Notify'"],
                               stdout=open(log, "w"), stderr=subprocess.STDOUT)
    wait_for(lambda: os.path.getsize(log) > 0, 5)  # it says it's listening first
    # the calls sent to the service: GNOME 51 has its own process own the name, which passes each note
    # on to GNOME Shell with a second Notify (issue #80)
    notes = lambda: sum("destination=org.freedesktop.Notifications " in call and "Awake's tile is hidden" in call
                        for call in open(log, errors="replace").read().split("method call ")[1:])
    try:
        app = App(PICKER)

        @test("Awake", "GNOME: with Caffeine installed the tile is hidden, and a notification says so once (remembered)")
        def _():
            told = wait_for(lambda: app.config().get("awake_caffeine_told") is True, 5)
            sent = wait_for(lambda: notes() == 1, 4)
            return bool(told and sent) and tile() is None, \
                f"remembered {bool(told)}, notes sent {notes()} (want 1), tile {tile()} (want none)"
        config = app.config()
        printed += [l for l in app.output().splitlines() if "GNOME helper" in l and not ci_note(l)]
        app.quit()
        app = App(config)  # started again with the same settings

        @test("Awake", "GNOME: started again next to Caffeine, no second notification and still no tile")
        def _():
            # it saw Caffeine and knew it had told (v1.3.6: not a short look for no note)
            if not app.said(0, lambda l: l == "awake: Caffeine note given before"):
                return False, "Archtoys never said it saw Caffeine: " + app.output()[-300:]
            return notes() == 1 and tile() is None, f"notes sent {notes()} (want 1), tile {tile()}"
        printed += [l for l in app.output().splitlines() if "GNOME helper" in l and not ci_note(l)]
        app.quit()
        app = App(dict(config, awake_tile_with_caffeine=True))

        @test("Awake", "GNOME: with the setting Awake in Quick Settings on, the tile shows next to Caffeine")
        def _():
            shown = wait_for(lambda: tile() is not None, 5)
            return bool(shown), f"tile {tile()}"
        printed += [l for l in app.output().splitlines() if "GNOME helper" in l and not ci_note(l)]
        app.quit()
    finally:
        monitor.terminate()
        wl.eval(f"(() => {{ const m = Main.extensionManager; const e = m.lookup('{CAFFEINE}'); if (e) m.unloadExtension(e); return true; }})()")
        shutil.rmtree(folder, ignore_errors=True)
    return printed


def running_copies():
    """Archtoys processes that are running (an ended one not yet reaped, a zombie, isn't)."""
    count = 0
    for pid in os.listdir("/proc"):
        try:
            with open(f"/proc/{pid}/stat") as f:
                stat = f.read()
        except OSError:
            continue
        name, state = stat[stat.index("(") + 1:stat.rindex(")")], stat[stat.rindex(")") + 2]
        if name == os.path.basename(BIN)[:15] and state != "Z":
            count += 1
    return count


class Overlay:
    """Text drawn into the picture the app is handed (Wayland); close() takes it away."""

    def __init__(self, img, at):
        self.item = (img, at)
        wl.overlays.append(self.item)
        wl.draw()

    def close(self):
        wl.overlays.remove(self.item)
        wl.draw()


def show_text(text, x, y):
    """Text on the screen to extract: drawn once with Pillow, kept by the X server."""
    from PIL import Image, ImageDraw, ImageFont
    font_file = run("fc-match", "-f", "%{file}", "DejaVu Sans").stdout.strip()
    font = ImageFont.truetype(font_file, 30)
    w, h = 620, 70
    img = Image.new("RGB", (w, h), "white")
    ImageDraw.Draw(img).text((14, 14), text, fill="black", font=font)
    if WAYLAND or GNOME_X11:
        return Overlay(img, (x, y))
    d = display.Display(DISPLAY_NUM)
    screen = d.screen()
    pixmap = screen.root.create_pixmap(w, h, screen.root_depth)
    gc = pixmap.create_gc()
    raw = img.convert("RGBX").tobytes("raw", "BGRX")
    for row in range(h):  # one row per request (requests have a size limit)
        pixmap.put_image(gc, 0, row, w, 1, X.ZPixmap, screen.root_depth, 0, raw[row * w * 4:(row + 1) * w * 4])
    win = screen.root.create_window(x, y, w, h, 0, screen.root_depth, X.InputOutput, X.CopyFromParent,
                                    background_pixmap=pixmap, override_redirect=True)
    win.map()
    d.flush()
    return d


def report():
    failed = [r for r in results if r[2] is False]
    passed = [r for r in results if r[2] is True]
    skipped = [r for r in results if r[2] is None]
    head = "✅ passed" if not failed else f"❌ {len(failed)} failed"
    mark = {True: "✅", False: "❌", None: "⏭️"}

    def row(r):
        area, name, ok, detail = r
        return f"| {area} | {name} | {mark[ok]} | {detail.replace('|', '/')} |"

    table = ["| Area | Check | | Details |", "|---|---|---|---|"]
    lines = [f"### Archtoys, used like a person would ({DESKTOP}): {head}", "",
             f"{len(passed)} passed, {len(failed)} failed, {len(skipped)} skipped. Every check runs even after a failure.", ""]
    # what failed, in the open, and what passed or was skipped, folded away
    if failed:
        lines += ["**Failed**", "", *table, *[row(r) for r in failed], ""]
    rest = [r for r in results if r[2] is not False]
    if rest:
        lines += [f"<details><summary>{len(passed)} passed, {len(skipped)} skipped (click to see them)</summary>", "",
                  *table, *[row(r) for r in rest], "", "</details>"]
    text = "\n".join(lines)
    print("\n" + text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(text + "\n\n")
    for area, name, ok, detail in failed:
        print(f"::error title=Archtoys end to end, {area}::{name}: {detail}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
