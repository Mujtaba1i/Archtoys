#!/usr/bin/env python3
"""The pick on GNOME (Wayland), timed (the release benchmark, v1.0.0).

Most people pick on Wayland, where the slow part is the screenshot: the
desktop's portal, or the Archtoys helper on GNOME. The X11 benchmark
(bench.sh) can't see that. This starts a headless GNOME Shell the way the
end-to-end test does (e2e_test.py), runs each build with the real screen and
times `archtoys --pick` until the frozen screen shows, then Esc, PICKS times,
the builds taking turns. It also notes the peak memory.

    dbus-run-session -- python3 bench_gnome.py NEW [OLD] [--helper]

--helper: the Archtoys helper runs (its screenshot), else the portal's. A
table goes to stdout and to the run's summary. It never fails: it reports."""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
args = [a for a in sys.argv[1:] if not a.startswith("--")]
HELPER = "--helper" in sys.argv
NEW, OLD = args[0], (args[1] if len(args) > 1 else None)
PICKS = int(os.environ.get("PICKS", "5"))
NEW_LABEL = os.environ.get("NEW_LABEL", "this build")
OLD_LABEL = os.environ.get("OLD_LABEL", "the build before")

# e2e_test reads its mode from the command line when it's loaded
sys.argv = ["e2e_test.py", NEW, "--gnome"] + (["--helper"] if HELPER else [])
sys.path.insert(0, HERE)
import e2e_test as e  # noqa: E402


def peak_kb(pid):
    try:
        with open(f"/proc/{pid}/status") as f:
            return next(int(l.split()[1]) for l in f if l.startswith("VmHWM:"))
    except (OSError, StopIteration, ValueError):
        return -1


def picker_open():
    return e.wl.search("^Archtoys Picker", True)


def measure(binary):
    """PICKS picks of one build: (ms until the frozen screen showed, peak KB) each, -1 when it didn't."""
    e.BIN = os.path.abspath(binary)
    app = e.App(dict(e.PICKER), real_screen=True)
    out = []
    try:
        for _ in range(PICKS):
            start = time.monotonic()
            e.run(e.BIN, "--pick", env=app.env, timeout=15)
            shown = e.wait_for(picker_open, 10, step=0.02)
            ms = round((time.monotonic() - start) * 1000) if shown else -1
            time.sleep(0.5)
            out.append((ms, peak_kb(app.proc.pid)))
            e.xdo("key", "Escape")
            e.wait_for(lambda: not picker_open(), 5)
            time.sleep(1.0)
    finally:
        log = app.output()
        app.quit()
    if all(ms < 0 for ms, _ in out):
        print(f"{binary}: the frozen screen never showed:\n{log[-600:]}", flush=True)
    return out


def median(values):
    values = sorted(v for v in values if v >= 0)
    return values[(len(values) - 1) // 2] if values else -1


def grant_screenshot():
    """GNOME's portal asks once whether an app may take screenshots and remembers the answer. A headless
    test can't answer, so the portal declined and Archtoys fell back to the system picker: no frozen
    screen, the row read "—". The answer is stored first, as a user's yes would be (an app outside
    Flatpak has the app id "")."""
    import subprocess
    r = subprocess.run(["gdbus", "call", "--session", "--dest", "org.freedesktop.impl.portal.PermissionStore",
                        "--object-path", "/org/freedesktop/impl/portal/PermissionStore", "--method",
                        "org.freedesktop.impl.portal.PermissionStore.SetPermission",
                        "screenshot", "true", "screenshot", "", "['yes']"], capture_output=True, text=True)
    if r.returncode != 0:
        print(f"screenshot permission not stored: {r.stderr.strip()[:200]}", flush=True)


def main():
    e.wl = e.GnomeShell()
    if not HELPER:
        grant_screenshot()
    builds = [(NEW_LABEL, NEW)] + ([(OLD_LABEL, OLD)] if OLD and os.access(OLD, os.X_OK) else [])
    runs = {label: [] for label, _ in builds}
    try:
        # taking turns, so neither build always goes first
        for r in range(2):
            for label, binary in (builds if r % 2 == 0 else builds[::-1]):
                runs[label] += measure(binary)
    finally:
        e.wl.close()
    how = "the Archtoys helper" if HELPER else "the desktop's portal"
    head = "| GNOME (Wayland), the screenshot by " + how + " | " + " | ".join(label for label, _ in builds) + " |"
    lines = [head, "|---|" + "---|" * len(builds)]
    shown = [median([ms for ms, _ in runs[label]]) for label, _ in builds]
    peaks = [median([kb for _, kb in runs[label]]) for label, _ in builds]
    lines.append("| Pick: frozen screen shown after (archtoys --pick) | " + " | ".join("—" if v < 0 else f"{v} ms" for v in shown) + " |")
    lines.append("| Pick: peak memory | " + " | ".join("—" if v < 0 else f"{v / 1024:.1f} MB" for v in peaks) + " |")
    text = "\n".join(lines)
    print("\n" + text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(f"{text}\n\n_{2 * PICKS} picks of each build, medians. Headless GNOME 46 in a container: compare the builds, not the numbers with a real desktop._\n\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
