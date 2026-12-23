"""The release benchmark on a Wayland desktop (v1.0.2): starts a headless
KDE Plasma (KWin) or GNOME Shell the way the end-to-end checks do, then runs
bench.sh in it, measuring only what Wayland changes (idle CPU and wakeups,
memory, threads). The X11 machines measure the rest, and the table puts them
all together.

    DESKTOP=kde python3 bench_desktop.py NEW OLD [OLDER [OLDEST]]
    DESKTOP=gnome E2E_SCRIPT=bench_desktop.py bash gnome-e2e.sh NEW OLD [OLDER [OLDEST]]

SAVE (where the runs go) and the labels come from the environment, as for bench.sh.
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DESKTOP = os.environ.get("DESKTOP", "kde")
BINS = sys.argv[1:]
# the harness reads its own arguments: the new build, and which desktop
sys.argv = ["e2e_test.py", BINS[0]] + (["--gnome"] if DESKTOP == "gnome" else ["--wayland"])
sys.path.insert(0, HERE)
import e2e_test as e  # noqa: E402

e.wl = e.GnomeShell() if DESKTOP == "gnome" else e.KDE()
try:
    env = dict(os.environ, ONLY_WAYLAND="1", DESKTOP=DESKTOP)
    code = subprocess.run(["bash", os.path.join(HERE, "bench.sh"), *BINS], env=env).returncode
finally:
    e.wl.close()
sys.exit(code)
