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
except ImportError:
    X = display = None

BIN = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("-") else "target/release/archtoys")
SHOTS = "--shot" in sys.argv
GNOME = "--gnome" in sys.argv
HELPER = GNOME and "--helper" in sys.argv
# the GNOME checks alone (the GNOME check every 3 months, on the newest GNOME,
# where fonts and so the click positions differ)
GNOME_ONLY = GNOME and "--gnome-only" in sys.argv
# GNOME on X11 (Ubuntu 24.04 still has the session, v1.0.0): GNOME Shell is
# the window manager on the virtual X screen, instead of openbox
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
        # GNOME 46 draws X11 title bars in frame windows of its own, titled like
        # the app's (and owned by its frames process): only Archtoys' own windows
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
        # no XWayland: it crashes in a headless KWin without a GPU (Archtoys
        # copies through Wayland's own clipboard, so it isn't needed)
        self.kwin = subprocess.Popen(["kwin_wayland", "--virtual", "--no-lockscreen", "--socket", "wayland-e2e",
                                      "--width", str(SCREEN[0]), "--height", str(SCREEN[1])],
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
        # the services D-Bus starts (the desktop portal and its KDE half, for
        # the hotkeys) must know they're in a KDE Wayland session
        run("dbus-update-activation-environment", f"WAYLAND_DISPLAY={os.environ['WAYLAND_DISPLAY']}",
            "XDG_CURRENT_DESKTOP=KDE", "XDG_SESSION_TYPE=wayland", f"XDG_RUNTIME_DIR={self.runtime}")
        # one helper for the whole run: each start adds a pointer and keyboard,
        # and the app's own pointer is made again (a click right then is lost)
        self.input = subprocess.Popen(["wayland-input"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.pos = (0, 0)
        self.scripts = 0
        # where each window is, asked of KWin at most every few seconds: a
        # click would otherwise ask every time (the run took 12 minutes)
        self.places = {}
        self.overlays = []
        self.draw()
        self.send(f"move 5 5")
        time.sleep(1.0)

    def close(self):
        self.input.terminate()
        self.kwin.terminate()

    def send(self, line):
        self.input.stdin.write(line + "\n")
        self.input.stdin.flush()
        self.input.stdout.readline()  # "ok": KWin has it

    def script(self, js):
        """Runs a KWin script; returns what it printed (one line, tagged)."""
        self.scripts += 1
        tag = f"E2E{os.getpid()}x{self.scripts}"
        path = os.path.join(self.runtime, f"{tag}.js")
        with open(path, "w") as f:
            # "tag:" then the answer: an empty answer still leaves a line to find
            # (a trailing space didn't survive into the log, so an empty answer
            # was never seen and cost the whole 5 s wait, v1.0.1)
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
            # not needed here (every position is asked of KWin), and on KWin 6
            # setting the geometry also holds the window at that size
            pass
        elif cmd == "getwindowgeometry":
            g = self.geometry(args[0]) or (0, 0, 0, 0)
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
        self.script(self.find(wid) + " if (w) workspace.activeClient = w; OUT('ok');")

    def minimize(self, wid, on):
        """Minimized (on), or back and active."""
        if on:
            self.script(self.find(wid) + " if (w) w.minimized = true; OUT('ok');")
        else:
            self.script(self.find(wid) + " if (w) { w.minimized = false; workspace.activeClient = w; } OUT('ok');")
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
                                       "--virtual-monitor", f"{SCREEN[0]}x{SCREEN[1]}"],
                                      stdout=open(self.log_path, "w"), stderr=subprocess.STDOUT, env=env)
        if not wait_for(lambda: self.eval("1") == 1, 30, step=0.5):
            raise SystemExit("GNOME Shell didn't start (or its Eval stayed off):\n" + open(self.log_path).read()[-3000:])
        version = run("gdbus", "call", "--session", "--dest", "org.gnome.Shell", "--object-path", "/org/gnome/Shell", "--method",
                      "org.freedesktop.DBus.Properties.Get", "org.gnome.Shell", "ShellVersion").stdout
        self.major = int(re.search(r"'(\d+)", version).group(1))
        # it opens the Overview when its startup is done, and that would take the
        # clicks: wait for that (a slow machine was still starting up, v1.0.2)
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
        # the portal started with GNOME Shell, before the session said it's GNOME, and
        # took a fallback without screenshots: the next call starts it again, GNOME's way
        stop_processes("xdg-desktop-portal")
        self.input = subprocess.Popen([sys.executable, os.path.join(here, "gnome-input.py")],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.pos = (0, 0)
        self.draw()
        self.send("move 5 5")
        time.sleep(1.0)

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
    # GNOME draws no title bars for Wayland apps; since v1.0.0 Archtoys draws
    # no frame there either (its own bar has the window buttons), so the app's
    # contents start at the window's corner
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
        # GNOME opens the overview when its startup is done: wait for that
        # first (a slow machine was still starting up, v1.0.2), then hide it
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
    shutil.copy(os.path.join(REPO, "gnome-extension", "extension.js"), folder)
    return meta["uuid"]


wl = None  # the Wayland desktop: KDE() or GnomeShell()


def test(area, name):
    """Decorator: runs the check now, records ok / failed / skipped, never stops."""
    def wrap(fn):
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


class Skip(Exception):
    pass


def not_on_kwin6(why):
    """A check a headless KWin 6 fails for a reason still to be found: skipped, with why.
    E2E_TRY_KWIN6=1 runs them anyway (v0.8.1: the sidebar's ruler passes again; the window
    keeping KWin's first size isn't Archtoys' window script, tried without it)."""
    if WAYLAND and not GNOME and wl.major >= 6 and not os.environ.get("E2E_TRY_KWIN6"):
        raise Skip(f"headless KWin 6: {why} (Plasma 5 and X11 pass it)")


# A busy CI machine is slow, not broken (v1.0.2): every wait may take SLOW
# times its limit. It ends the moment what it waits for is there, so a
# passing check is no slower; only a failing one takes longer to say so.
SLOW = float(os.environ.get("E2E_SLOW", "4"))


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

    def __init__(self, config=None, extra_env=None, args=(), real_screen=False):
        self.home = tempfile.mkdtemp(prefix="archtoys-e2e-")
        os.makedirs(self.config_dir, exist_ok=True)
        if (GNOME or GNOME_X11) and (config or {}).get("gnome_card_shown") is None:
            # GNOME's first-start card (its own check) would cover the window
            config = dict(config or {}, gnome_card_shown=True)
        if config is not None:
            with open(self.config_path, "w") as f:
                json.dump(config, f)
        # Report a problem opens a browser: a fake xdg-open keeps the link
        self.bin_dir = os.path.join(self.home, "bin")
        os.makedirs(self.bin_dir)
        with open(os.path.join(self.bin_dir, "xdg-open"), "w") as f:
            f.write(f'#!/bin/sh\nprintf "%s\\n" "$1" >> "{self.home}/opened.txt"\n')
        os.chmod(os.path.join(self.bin_dir, "xdg-open"), 0o755)
        # its own runtime folder: on your own computer, the Archtoys you're running holds the
        # one-copy lock in the real one, and this copy would just hand over to it and quit
        runtime = tempfile.mkdtemp(prefix="archtoys-e2e-run-")
        os.chmod(runtime, 0o700)
        self.env = dict(os.environ, HOME=self.home, DISPLAY=DISPLAY_NUM, XDG_SESSION_TYPE="x11",
                        XDG_RUNTIME_DIR=runtime, XDG_CURRENT_DESKTOP="GNOME" if GNOME_X11 else "",
                        PATH=self.bin_dir + ":" + os.environ["PATH"], ARCHTOYS_HOTKEY_BACKEND="x11",
                        # no real update check: a newer release's bubble would cover the bar
                        ARCHTOYS_UPDATE_API="file:///nonexistent/release.json",
                        # no keyring here: the text history is sealed with a test key (vault.rs)
                        ARCHTOYS_TEST_VAULT_KEY="archtoys-e2e-test-key")
        self.env.pop("WAYLAND_DISPLAY", None)
        if WAYLAND:
            # KDE Plasma or GNOME: the app's own Wayland window and the desktop's shortcuts; the screen it sees is wl.shot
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
        self.proc = subprocess.Popen([BIN, *args], env=self.env, stdout=self.log, stderr=subprocess.STDOUT)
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
        out = xdo("getwindowgeometry", self.win)
        pos = out.split("Position: ")[1].split(" ")[0].split(",")
        size = out.split("Geometry: ")[1].split("x")
        return int(pos[0]), int(pos[1]), int(size[0]), int(size[1])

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

    def click(self, x, y, button=1, wait=0.6):
        self.come_back()
        self.refind()
        if GNOME or GNOME_X11:
            wl.no_overview()
        self.settle()
        # relative to the window itself: a window manager's title bar doesn't shift it
        xdo("mousemove", "--window", self.win, x, y)
        time.sleep(0.4)  # rest on it first, like a hand: some buttons react to the hover
        xdo("click", button)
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
            wl.minimize(self.win, True)
            self.aside = True
            time.sleep(0.5)

    def come_back(self):
        """Wayland: the window stepped aside comes back (the user would click it in the task bar)."""
        if WAYLAND and getattr(self, "aside", False):
            self.aside = False
            wl.minimize(self.win, False)
            # GNOME: the window takes clicks only once it's drawn again
            time.sleep(1.5 if GNOME else 0.5)

    def desktop_keys(self):
        """Wayland: did the desktop give Archtoys its hotkeys? Plasma 5.27's
        portal can't tell which app asks unless it was started from the app
        menu, so it assigns no keys (it says "")."""
        if GNOME:
            return False  # GNOME 46 gives apps no global shortcuts (its portal has none before GNOME 48)
        out = self.output()
        return not WAYLAND or ('desktop shortcut for pick-color is ""' not in out and "so no hotkeys" not in out)

    def frozen(self):
        """How many times the frozen screen (pick, ruler, capture) said it's ready."""
        return self.output().count("freeze picker: ready")

    def picker_up(self, before, limit=8):
        """Waits for the picker: the frozen screen laid out over its screenshot
        (it says so) and its window shown, or on X11 without a frozen screen
        the see-through shield over the live screen. A click or a key sent
        before lands on the desktop under it. Returns its windows ([] when it
        didn't open)."""
        shield = lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys Picker Shield$").split()
        if not wait_for(lambda: self.frozen() > before or (not WAYLAND and shield()), limit):
            print(f"  (the picker didn't open within {limit * SLOW:.0f} s: no frozen screen ready, no shield shown)", flush=True)
            return []
        if self.frozen() <= before:
            return shield()
        return wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$").split(), limit) or []

    def start_toy(self, keys, flag):
        """A toy by its hotkey, or (Wayland without hotkeys) the way a desktop
        shortcut starts it: `archtoys --measure` and so on. Returns once its
        frozen screen is up (its windows, [] when it didn't open)."""
        self.step_aside()
        before = self.frozen()
        if self.desktop_keys():
            xdo("key", "--clearmodifiers", keys)
        else:
            subprocess.run([BIN, flag], env=self.env, timeout=10)
        return self.picker_up(before)

    def start_pick(self):
        """The Pick button (X11), or `archtoys --pick` with the window aside
        (Wayland, see step_aside). Returns once the frozen screen is up."""
        before = self.frozen()
        if WAYLAND:
            self.step_aside()
            subprocess.run([BIN, "--pick"], env=self.env, timeout=10)
        else:
            self.click(*AT["pick"], wait=0)
        return self.picker_up(before)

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


def picture(win):
    """X11: the window's picture as the screen shows it (raw bytes)."""
    screen_pixel(0, 0)  # opens the display
    w = _x.create_resource_object("window", int(win))
    at = w.translate_coords(_x.screen().root, 0, 0)
    g = w.get_geometry()
    x, y = max(0, -at.x), max(0, -at.y)
    width, height = min(g.width, SCREEN[0] - x), min(g.height, SCREEN[1] - y)
    return _x.screen().root.get_image(x, y, width, height, X.ZPixmap, 0xFFFFFFFF).data


def settled(win, before=None, limit=5.0):
    """X11: waits until the window's picture has changed from `before` (when
    given) and then holds still, two looks 0.2 s apart the same, and isn't
    blank. A click on a page still fading in, or on a list still scrolling,
    lands somewhere else. Wayland has no pixels to read: a fixed wait there.
    Returns the picture, or None when it never settled."""
    if WAYLAND:
        time.sleep(1.0)  # shortcut: no pixels on a headless KWin or GNOME Shell, wait for a real signal if one appears
        return b"wayland"
    last, end = None, time.time() + limit * SLOW
    while time.time() < end:
        try:
            now = picture(win)
        except Exception:  # not mapped yet, or gone
            now = None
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
    # sync, not flush: wait until the X server has handled the request. Closing
    # right after a flush, a busy server can drop the connection first and the
    # close never reaches Archtoys (the CI flake of v1.0.0, 3 in 20 under load)
    d.sync()
    d.close()


# Colored squares on the screen to pick from, painted into the screen's
# background (the X server keeps it painted). Not windows of their own: a
# window manager keeps those above a full-screen window, and the mouse over
# a square would go to the square, not to the frozen screen. Away from the
# Archtoys window.
SWATCHES = {"blue": (0x33, 0x66, 0xCC), "red": (0xE0, 0x40, 0x30), "green": (0x20, 0xA0, 0x60), "yellow": (0xF0, 0xC0, 0x20)}
SWATCH_AT = {name: (1000 + i * 140, 700) for i, name in enumerate(SWATCHES)}  # top left, 120 x 120
# For the ruler's tolerance: a 200 x 60 strip of two grays 20 apart (each half
# 100 wide), on the background (#404850, 64 and 84 away from them).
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


# Where things are, in the default window (v1.0.0: 1000 x 700). Home shows
# all of the sidebar, the other pages only its icons (the rail).
AT = {
    "menu": (32, 34),  # the logo: opens or closes the sidebar
    "home_picker_card": (380, 155),  # the Color Picker row
    "home_micro_switch": (921, 488),  # Screenshot to clipboard's switch (descriptions hidden, v1.1.0)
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
    "compare_black": (515, 526),  # Compare: the second color it checks against (v1.0.1)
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
# Settings starts with its Home section (v1.1.0, "Show what each toy does",
# 117 px with the gap after it). GNOME: then the helper's row (off) or the
# Captures section (with the helper), so everything in it is lower by that
# much. The window is made taller by as much, so the end of Settings moves
# down by the same.
HOME_SECTION = 117
SETTINGS_SHIFT = HOME_SECTION + ((121 if HELPER else 100) if GNOME else 100 if GNOME_X11 else 0)
# The Screen Ruler's section: a wheel notch scrolls 120 px on X11, 60 on GNOME
# (Wayland). As many notches as come closest to X11's 1200 px plus the rows
# above, and RULER_DY for what's left.
NOTCH = 60 if GNOME else 120
RULER_NOTCHES = round((1200 + SETTINGS_SHIFT) / NOTCH)
RULER_DY = 1200 + SETTINGS_SHIFT - RULER_NOTCHES * NOTCH


def R(name):
    """Where a control of the Screen Ruler's section is, scrolled RULER_NOTCHES down."""
    x, y = AT[name]
    return x, y + RULER_DY


def S(name):
    """Where a Settings control is (the GNOME rows above it counted)."""
    x, y = AT[name]
    return x, y + SETTINGS_SHIFT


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
    """Pick (button or hotkey), then a click on a colored square."""
    if how == "hotkey":
        if not app.desktop_keys():
            raise Skip("the desktop assigned no keys: GNOME 46 has none for apps, and Plasma 5.27's portal can't tell which app asks when it isn't started from the app menu")
        app.step_aside()
        before = app.frozen()
        xdo("key", "--clearmodifiers", "super+ctrl+c")
        app.picker_up(before)
    else:
        app.start_pick()
    xdo("mousemove", *swatch_center(swatch))
    time.sleep(0.5)  # a hand rests on it before the click
    xdo("click", 1)


def checks():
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
        pick_from(app, "blue")
        got = wait_for(lambda: last_color(app) == SWATCHES["blue"] and last_color(app), 5)
        hist = app.config().get("history", [[]])[0]
        return got == SWATCHES["blue"] and tuple(hist) == SWATCHES["blue"], f"color {last_color(app)}, history[0] {hist}"

    @test("Pick", "the arrow keys move the pick one pixel, Enter picks")
    def _():
        app.start_pick()
        x, y = SWATCH_AT["red"]
        xdo("mousemove", x + 119, y + 60)  # red's last column
        time.sleep(0.6)
        for _ in range(25):  # over the gap, into green (20 px apart)
            xdo("key", "Right")
            time.sleep(0.03)
        xdo("key", "Return")
        got = wait_for(lambda: last_color(app) == SWATCHES["green"] and last_color(app), 5)
        return got == SWATCHES["green"], f"color {last_color(app)}"

    @test("Pick", "Esc cancels a pick (the color stays)")
    def _():
        before = last_color(app)
        app.start_pick()
        xdo("mousemove", *swatch_center("yellow"))
        time.sleep(0.6)  # a hand rests on it
        xdo("key", "Escape")
        # the frozen screen, or the shield over the live one
        closed = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker"), 4)
        return bool(closed) and last_color(app) == before, \
            f"picker closed {bool(closed)}, color before {before}, after {last_color(app)}"

    @test("Pick", "the hotkey Ctrl+Super+C starts a pick")
    def _():
        pick_from(app, "yellow", how="hotkey")
        got = wait_for(lambda: last_color(app) == SWATCHES["yellow"] and last_color(app), 5)
        return got == SWATCHES["yellow"], f"color {last_color(app)}"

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
        app.click(*AT["rgb_copy"])
        got = wait_for(lambda: clipboard().strip() == want and True, 3)
        return bool(got), f"clipboard {clipboard()!r}, color {want}"

    @test("Search", "Ctrl+F, a color word and Enter select a color of that family")
    def _():
        before = last_color(app)
        app.key("ctrl+f")
        app.type("green", wait=1.0)
        app.key("Return", wait=1.0)
        got = wait_for(lambda: last_color(app) != before and last_color(app), 4)
        ok = bool(got) and got[1] > got[0] + 30 and got[1] > got[2]
        return ok, f"before {before}, after {got}"

    @test("Editor", "the pen opens the editor; a click in its square and Use change the color")
    def _():
        before = last_color(app)
        app.click(*AT["pen"], wait=1.2)
        app.shot("editor")
        app.click(*AT["editor_square_light"])
        app.click(*AT["editor_use"], wait=1.0)
        got = wait_for(lambda: last_color(app) != before and last_color(app), 4)
        return bool(got) and sum(got) > sum(before), f"before {before}, after {got}"

    @test("Compare", "a click on black opens the editor on it; Use makes it the color Compare checks against")
    def _():
        before = last_color(app)
        app.click(*AT["compare_black"], wait=1.2)
        app.shot("compare")
        app.click(*AT["editor_square_light"])
        app.click(*AT["editor_use"], wait=1.0)
        got = wait_for(lambda: (app.config().get("compare_colors") or [[255, 255, 255], [0, 0, 0]])[1] != [0, 0, 0]
                       and app.config()["compare_colors"], 4)
        after = last_color(app)
        return bool(got) and got[0] == [255, 255, 255] and after == before, f"compare {got}, color {before} then {after}"

    @test("Formats", "a switch in the formats panel (Settings, Customize) turns a format on")
    def _():
        app.click(*AT["rail_settings"], wait=1.2)
        spot = AT["formats_first_off"]
        # a headless KWin has no pixels to read: there a fixed wait, as before
        see = GNOME or not WAYLAND
        # v1.1.0: on GNOME the Home section and the helper's rows push Customize
        # below the 700 px window: scrolled up into it first, a wheel notch at a time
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
                wait_for(scrolled, 3)
            else:
                time.sleep(1.0)
        before = app.pixel(*spot) if see else None
        app.click(x, y, wait=0 if see else 1.0)
        # the panel slides in: the switch is clicked once it's there and still
        # (a click while it moved landed beside it on a slow GNOME runner)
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
        app.click(*AT["formats_close"], wait=1.0)
        app.click(*AT["rail_picker"], wait=1.0)
        return hsv.get("enabled") is True, f"HSV {hsv}"

    # ---- the sidebar ------------------------------------------------------
    # (v1.0.0) the window keeps its size: the open sidebar takes room from the page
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

    # v1.0.1: one close in a few was lost on busy CI runners (the test's close
    # helper hung up before the X server took the request). One close can't
    # catch that, five in a row mostly do.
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
        # v1.0.1: on Wayland a hidden window is made again, and it lost its limits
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

    app.click(*S("rail_settings"), wait=1.2)  # at the bottom of the (taller) window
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
    top = None if WAYLAND else settled(app.win)
    for _ in range(40):
        xdo("click", 5)
    settled(app.win, top)  # scrolled all the way (a click on its way lands on another switch)
    app.shot("settings-end")

    @test("Settings", "Theme: Dark, then Light (the window follows)")
    def _():
        def switch(control, theme):
            app.click(*S(control), wait=0)
            wait_for(lambda: app.config().get("theme") == theme, 3)
            settled(app.win)  # the window's new colors drawn
            return app.config().get("theme"), app.pixel(300, 50)
        dark = switch("s_dark", "dark")
        light = switch("s_light", "light")
        ok = dark[0] == "dark" and light[0] == "light" and sum(dark[1]) < sum(light[1])
        return ok, f"dark {dark}, light {light}"

    @test("Settings", "Start on login writes the autostart entry, and off removes it")
    def _():
        entry = os.path.join(app.home, ".config", "autostart", "archtoys.desktop")
        app.click(*S("s_autostart"))
        on = wait_for(lambda: os.path.exists(entry), 3)
        app.click(*S("s_autostart"))
        off = wait_for(lambda: not os.path.exists(entry), 3)
        return bool(on and off), f"written {bool(on)}, removed {bool(off)}"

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

    # ---- Text Extractor -----------------------------------------------------
    have_tesseract = shutil.which("tesseract") is not None
    # the capture goes full screen, which on X11 a window manager does: a small one
    # (on KDE Plasma, KWin is the window manager)
    wm = wl if WAYLAND or GNOME_X11 else subprocess.Popen(["openbox"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) \
        if shutil.which("openbox") else None
    if wm and not (WAYLAND or GNOME_X11) and not wait_for(window_manager_up, 10):
        print("  (openbox didn't say it runs: no _NET_SUPPORTING_WM_CHECK on the screen)", flush=True)
    app = App({"last_page": 2, "text_enabled": True}) if have_tesseract else None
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
        capture = app.start_toy("ctrl+super+t", "--extract")
        if not capture:
            return False, "the capture didn't open: " + app.output()[-300:]
        xdo("mousemove", 890, 110)
        xdo("mousedown", 1)
        xdo("mousemove", 1200, 150)
        xdo("mousemove", 1520, 200)
        xdo("mouseup", 1)
        app.shot("text-selection")
        xdo("windowfocus", "--sync", capture[0])
        # Enter while it's still reading copies as soon as the text is read
        xdo("key", "Return")
        got = wait_for(lambda: words.lower() in " ".join(clipboard().split()).lower(), 15)
        keep.close()
        # the history is saved encrypted (v1.0.0): there, and the words not readable in it
        history = os.path.join(app.home, ".local", "share", "archtoys", "text-history.atv")
        sealed = wait_for(lambda: os.path.exists(history), 3) and words.lower().encode() not in open(history, "rb").read().lower()
        return bool(got) and bool(sealed), f"clipboard {clipboard()!r}, history saved encrypted {bool(sealed)}"
    if app:
        app.quit()

    ruler_checks(wm)
    micro_checks(wm)
    desktop_checks()
    if WAYLAND and not GNOME:
        kde_snap_checks()
    if wm and not WAYLAND and not GNOME_X11:
        x11_zones_checks()
    if wm and not WAYLAND and not GNOME_X11:
        wm.terminate()


def x11_zones_checks():
    """X11 with a window manager (openbox): FancyZones follows the drag (v1.0.2:
    by XInput 2's events, it asked for the pointer every 60 ms before)."""
    halves = {"name": "Halves", "root": {"Split": {"across": True, "parts": [[0.5, "Zone"], [0.5, "Zone"]]}}, "space": 0}
    app = App(dict(PICKER, window_geometry=[300, 200, 1000, 700], zones={"on": True, "layouts": [halves]}))
    zones = lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys Zones$")

    @test("FancyZones", "X11: Shift while dragging a window shows the zones, the drop puts it in the one under the pointer")
    def _():
        x, y, w, _ = app.geometry()
        grab = (x + w // 2, y - 8)  # the title bar openbox draws above the window
        xdo("mousemove", *grab)
        time.sleep(0.3)
        xdo("mousedown", 1)
        for i in range(1, 9):
            xdo("mousemove", grab[0] - i * 40, grab[1] + i * 10)
            time.sleep(0.05)
        xdo("keydown", "shift")
        time.sleep(0.3)
        xdo("mousemove", SCREEN[0] // 4, SCREEN[1] // 2)  # the left half
        shown = bool(wait_for(zones, 3))
        app.shot("zones-x11")
        xdo("mouseup", 1)
        xdo("keyup", "shift")
        gone = wait_for(lambda: not zones(), 3)
        half = SCREEN[0] // 2
        placed = wait_for(lambda: (lambda g: g if g[0] <= 5 and abs(g[2] - half) <= 20 else None)(app.geometry()), 4)
        return shown and bool(gone) and bool(placed), f"zones shown {shown}, gone after the drop {bool(gone)}, window {app.geometry()} (want the left half, {half} wide)"
    app.quit()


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

    @test("FancyZones", "KDE: with Shift held, a small tab shows at the top, dragging onto it opens the layouts, the drop puts the window in the zone")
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
        strip = wait_for(lambda: (lambda z: z if z and z[3] > 50 else None)(frame("Archtoys Zones")), 3)
        placed = None
        if strip:
            # the first layout's (two columns) left zone, as zones/mod.rs lays the strip out
            xdo("mousemove", strip[0] + 12 + 25, strip[1] + 12 + 38)
            time.sleep(0.3)
        xdo("mouseup", 1)
        xdo("keyup", "shift")
        if strip:
            # the window in the left half; a headless KWin 6 never ends the resize
            # (it waits for a frame the app can't draw there), so there the drag
            # script saying it asked for exactly that zone counts
            zone = f"{area[0]},{area[1]},{area[2] // 2},{area[3]}"
            asked = lambda: f"Archtoys FancyZones: dropped in zone {zone}" in open(wl.log_path, errors="replace").read()
            placed = wait_for(lambda: (lambda f: f if f and abs(f[0] - area[0]) <= 2 and abs(f[2] - area[2] // 2) <= 40 else None)(frame("Archtoys"))
                              or (wl.major >= 6 and asked()), 3)
        gone = wait_for(lambda: frame("Archtoys Zones") is None, 3)
        small = lambda z: bool(z) and z[2] < area[2] // 2 and abs(z[1] - area[1]) <= 24
        ok = small(tab) and tab[3] < 50 and small(strip) and bool(placed) and gone is True
        return ok, f"tab {tab}, strip {strip}, window {frame('Archtoys')} (want the left half of {area}), gone after {gone}"
    app.quit()


def micro_checks(wm):
    """The Micro-toys (v0.8.0): Screenshot to clipboard's switch on Home and its hotkey."""
    app = App({"last_page": 0})

    def captures():
        return app.output().count("freeze picker: ready")

    @test("Micro-toys", "off at first: Ctrl+Super+S does nothing")
    def _():
        if not app.desktop_keys():
            raise Skip("the desktop assigned no keys, so no hotkey can show it does nothing")
        before = captures()
        xdo("key", "ctrl+super+s")
        opened = (wait_for(lambda: xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 3) or "").split()
        if opened:
            xdo("windowfocus", "--sync", opened[0])
            xdo("key", "Escape")
        return not opened and captures() == before, f"a capture opened: {bool(opened)}"

    @test("Micro-toys", "its switch on Home turns it on (saved), then Ctrl+Super+S and a drag copy exactly that area as a picture")
    def _():
        if not wm:
            raise Skip("openbox isn't installed (the capture needs a window manager to go full screen)")
        app.click(*AT["home_micro_switch"], wait=1.0)
        if not wait_for(lambda: app.config().get("micro_screenshot") is True, 4):
            return False, f"the switch didn't turn it on (micro_screenshot {app.config().get('micro_screenshot')})"
        if not app.start_toy("ctrl+super+s", "--screenshot"):
            return False, "the capture didn't open: " + app.output()[-300:]
        xdo("mousemove", 100, 100)
        xdo("mousedown", 1)
        xdo("mousemove", 300, 200)
        xdo("mousemove", 420, 260)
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
    app = App({"last_page": 0, "resize_on": True, "rename": {"on": True}})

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
        told = wait_for(lambda: calls("Notify"), 5)
        return bool(told), f"{told[-1]['summary']!r}: {told[-1]['body']!r}" if told else "no notification"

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
        # Search for (the left column's first field) opens Patterns and variables with the keyboard in it
        xdo("mousemove", "--window", win[0], 200, 152)
        xdo("click", 1)
        if not settled(win[0], shown):  # Patterns and variables faded in: typing before goes nowhere
            return False, "a click on Search for didn't open Patterns and variables"
        xdo("type", "--delay", "40", "draft")
        xdo("key", "Return")  # closes Patterns and variables, keeping it
        typed = settled(win[0], shown)  # closed, with the preview of the names
        if not typed:
            return False, "Patterns and variables didn't close with the preview drawn"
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
    app.quit()
    fake.terminate()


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
        # the last one closed first: a start while it's still closing is ignored
        wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)
        win = app.start_toy("ctrl+super+m", "--measure")
        if win:
            xdo("windowfocus", "--sync", win[0])
        return win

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
        if not open_ruler():
            return False, "the ruler didn't open: " + app.output()[-300:]
        xdo("mousemove", *swatch_center("blue"))
        time.sleep(0.8)
        app.shot("ruler-spacing")
        xdo("click", 1)
        got = wait_for(lambda: clipboard().strip() == "120 × 120 px", 4)
        saved = (wait_for(lambda: entries()[:1], 3) or [])  # written just after the copy
        ok = bool(got) and saved and saved[0].get("mode") == "Spacing" and saved[0].get("shapes") == [[120, 120]]
        return ok, f"clipboard {clipboard()!r}, history {saved}"

    @test("Screen Ruler", "Ctrl+3 measures across (Horizontal), Enter copies the width")
    def _():
        need_wm()
        if not open_ruler():
            return False, "the ruler didn't open"
        xdo("mousemove", *swatch_center("red"))
        time.sleep(0.5)
        xdo("key", "ctrl+3")
        time.sleep(0.5)
        xdo("key", "Return")
        got = wait_for(lambda: clipboard().strip() == "120 px", 4)
        saved = wait_for(lambda: entries()[:1] and entries()[0].get("mode") == "Horizontal", 3)  # written just after the copy
        return bool(got) and bool(saved), f"clipboard {clipboard()!r}, newest {entries()[:1]}"

    @test("Screen Ruler", "Ctrl+4 measures up and down (Vertical): on an empty screen, exactly its height")
    def _():
        need_wm()
        if not open_ruler():
            return False, "the ruler didn't open"
        xdo("mousemove", SCREEN[0] - 20, SCREEN[1] // 2)  # right of the squares: nothing above or below
        time.sleep(0.5)
        xdo("key", "ctrl+4")
        time.sleep(0.5)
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
            if not open_ruler():
                return False, "the ruler didn't open"
            xdo("key", "ctrl+3")
            xdo("mousemove", STRIP_AT[0] + 50, STRIP_AT[1] + 30)  # the darker half
            time.sleep(0.5)
            for _ in range(notches):  # each notch 5 (down: less, up: more)
                xdo("click", scroll)
                time.sleep(0.15)
            time.sleep(0.4)
            if scroll == 5:
                app.shot("ruler-tolerance")
            xdo("key", "Return")
            got.append((wait_for(lambda: clipboard().strip() == want and want, 4) or clipboard().strip(), want))
            wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)
        saved = wait_for(lambda: app.config().get("ruler_tolerance") in (70, 110), 3)
        return all(g == w for g, w in got) and bool(saved), f"{got}, saved tolerance {app.config().get('ruler_tolerance')}"

    @test("Screen Ruler", "Esc closes it without copying")
    def _():
        need_wm()
        before = len(entries())
        if not open_ruler():
            return False, "the ruler didn't open"
        xdo("mousemove", *swatch_center("green"))
        time.sleep(0.5)
        xdo("key", "Escape")
        closed = wait_for(lambda: not xdo("search", "--onlyvisible", "--name", "^Archtoys Picker$"), 4)
        return bool(closed) and len(entries()) == before, f"closed {bool(closed)}, history {before} then {len(entries())}"

    @test("Screen Ruler", "Bounds: Shift-click keeps a box, 3 at most, Ctrl+C copies them all")
    def _():
        need_wm()
        if not open_ruler():
            return False, "the ruler didn't open"
        xdo("key", "ctrl+1")
        time.sleep(0.5)
        for i, (w, h) in enumerate([(100, 50), (80, 40), (60, 30), (40, 20)]):
            x, y = 200 + i * 150, 400
            xdo("mousemove", x, y)
            xdo("mousedown", 1)
            xdo("mousemove", x + w // 2, y + h // 2)
            xdo("mousemove", x + w, y + h)
            xdo("mouseup", 1)
            time.sleep(0.3)
            if i < 3:  # keep it (the third doesn't fit: 2 kept + the one drawn)
                xdo("mousemove", 1500, 950)
                xdo("keydown", "shift")
                xdo("click", 1)
                xdo("keyup", "shift")
                time.sleep(0.3)
        app.shot("ruler-bounds")
        xdo("key", "ctrl+c")
        want = "100 × 50, 80 × 40, 40 × 20 px"
        got = wait_for(lambda: clipboard().strip() == want, 4)
        return bool(got), f"clipboard {clipboard()!r}, want {want!r}"

    @test("Screen Ruler", "Settings: Units cm is saved")
    def _():
        not_on_kwin6("Fedora's fonts lay Settings out a little differently, so a click can miss the switch")
        app.click(*AT["rail_settings"], wait=1.2)
        wx, wy, _, _ = app.geometry()
        xdo("mousemove", wx + 500, wy + 400)
        top = None if WAYLAND else settled(app.win)
        for _ in range(RULER_NOTCHES):
            xdo("click", 5)
        settled(app.win, top)  # scrolled all the way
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
        if not open_ruler():
            return False, "the ruler didn't open"
        xdo("key", "ctrl+3")
        app.shot("ruler-buttons")
        for _ in range(2):
            xdo("mousemove", *RULER_PLUS)
            time.sleep(0.3)
            xdo("click", 1)
            time.sleep(0.3)
        xdo("mousemove", *RULER_MINUS)
        time.sleep(0.3)
        xdo("click", 1)
        time.sleep(0.3)
        xdo("key", "Escape")
        after = wait_for(lambda: app.config().get("ruler_tolerance") != before and app.config().get("ruler_tolerance"), 4)
        return after == before + 5, f"tolerance {before} then {after} (want {before + 5}: +5 +5 -5)"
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
            app.click(*CARD_NOT_NOW, wait=1.0)
            return bool(wait_for(lambda: app.config().get("gnome_card_shown") is True, 3)), \
                f"gnome_card_shown {app.config().get('gnome_card_shown')}"
        app.quit()

        before = gsettings_list("enabled-extensions")
        app = App({"gnome_card_shown": False})

        @test("GNOME", "Turn on installs the helper for this version, turns it on in GNOME and asks to log out")
        def _():
            app.click(*CARD_TURN_ON, wait=2.0)
            folder = os.path.join(app.home, ".local", "share", "gnome-shell", "extensions", UUID)
            try:
                with open(os.path.join(folder, "metadata.json")) as f:
                    version = json.load(f).get("version-name")
            except (OSError, ValueError):
                version = None
            with open(os.path.join(REPO, "Cargo.toml")) as f:
                want = next(l.split('"')[1] for l in f if l.startswith("version"))
            enabled = UUID in gsettings_list("enabled-extensions")
            others = all(u in gsettings_list("enabled-extensions") for u in before if u != UUID)
            asked = os.path.exists(os.path.join(app.home, "logged-out.txt")) and \
                "--logout" in open(os.path.join(app.home, "logged-out.txt")).read()
            ok = version == want and os.path.exists(os.path.join(folder, "extension.js")) and enabled and others and asked
            return ok, f"version {version} (want {want}), turned on {enabled}, the others kept {others}, log out asked {asked}"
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
        ready = app.output().count("freeze picker: ready")
        subprocess.run([BIN, "--pick"], env=app.env, timeout=10)
        opacity = lambda: wl.eval(f"(() => {{ {wl.find(app.win)} return w ? w.get_compositor_private().opacity : null; }})()")
        faded = wait_for(lambda: opacity() == 0, 5)
        during = app.geometry()
        minimized = wl.eval(f"(() => {{ {wl.find(app.win)} return w ? w.minimized : null; }})()")
        app.picker_up(ready)  # Esc before it's up goes to the desktop
        xdo("key", "Escape")
        back = wait_for(lambda: opacity() == 255, 5)
        return bool(faded and back) and during == before and minimized is False, \
            f"faded {bool(faded)}, back {bool(back)}, place {before} then {during}, minimized {minimized}"

    @test("GNOME helper", "a capture has no mouse pointer in it")
    def _():
        # the pointer over plain background: in the frozen screen that spot must stay plain
        spot = (1300, 500)
        xdo("mousemove", *spot)
        time.sleep(0.5)
        before = app.output().count("freeze picker: ready")
        subprocess.run([BIN, "--pick"], env=app.env, timeout=10)
        if not wait_for(lambda: app.output().count("freeze picker: ready") > before, 8):
            return False, "the frozen screen didn't open: " + app.output()[-400:]
        time.sleep(0.8)
        xdo("mousemove", 200, 900)  # the real pointer away from the spot
        time.sleep(0.5)
        from PIL import Image
        path = os.path.join(wl.runtime, "frozen.png")
        run("gdbus", "call", "--session", "--dest", "org.gnome.Shell.Screenshot", "--object-path", "/org/gnome/Shell/Screenshot",
            "--method", "org.gnome.Shell.Screenshot.Screenshot", "false", "false", path)
        with Image.open(path) as img:
            area = img.convert("RGB").crop((spot[0] - 4, spot[1] - 4, spot[0] + 24, spot[1] + 30))
            colors = len(set(area.getdata()))
        xdo("key", "Escape")
        fell_back = "without the mouse pointer didn't work" in app.output()
        return colors == 1 and not fell_back, f"{colors} colors where the pointer was (1 is plain), fell back to the portal {fell_back}"

    @test("GNOME helper", "the window comes back where it was closed")
    def _():
        wl.eval(f"(() => {{ {wl.find(app.win)} w.move_frame(true, 300, 150); return true; }})()")
        time.sleep(0.5)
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

    errors = [l for l in app.output().splitlines() if "GNOME helper" in l]
    # the tray menu's Quit (it saves config.json; a kill wouldn't)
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

    # FancyZones (v1.0.0): two halves, as the Archtoys window is too wide for a third of the screen
    halves = {"name": "Halves", "root": {"Split": {"across": True, "parts": [[0.5, "Zone"], [0.5, "Zone"]]}}, "space": 0}
    # the window's middle (x 600) in the left half
    app = App(dict(PICKER, window_geometry=[100, 120, 1000, 700], zones={"on": True, "win_arrows": True, "layouts": [halves]}))
    work = wl.eval("(() => { const w = Main.layoutManager.getWorkAreaForMonitor(0); return [w.x, w.y, w.width, w.height]; })()")
    half = work[2] // 2 if work else SCREEN[0] // 2

    @test("GNOME helper", "FancyZones: Super + Right puts the window in a zone, again in the next one")
    def _():
        time.sleep(1.0)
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
    errors += [l for l in app.output().splitlines() if "GNOME helper" in l or "zones:" in l]
    app.quit()

    @test("GNOME helper", "Archtoys printed no helper errors")
    def _():
        return not errors, "; ".join(errors)[:300]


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
    # what failed, in the open; what passed or was skipped, folded away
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
