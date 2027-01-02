#!/usr/bin/env python3
"""Archtoys only goes online when it should (issue #98).

Each scenario runs Archtoys under strace (-f: curl and every other child too) in its own network
namespace: only loopback, and a made-up DNS server that answers every name with its own address
in 198.18.0.0/15. A connection to one of those addresses is a connection to that name, whatever a
CDN would have answered. Anything else that leaves loopback (an address no lookup gave, IPv6, a
UDP packet, a socket we can't place) fails the run.

Fails closed: a scenario passes only when strace ran to the end, every traced line was read, the
feature under test really tried to go online (so the test proves something), and nothing else did.
The controls run first: made-up programs that do go where they shouldn't, which the checker must
catch, with the address and the program. If it misses one, the whole run fails.

    sudo python3 .github/scripts/net_watch.py path/to/archtoys     (Linux, root: it makes namespaces)
    python3 .github/scripts/net_watch.py --inside ...              (what it runs inside the namespace)
"""
import ipaddress
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

FAKE_NET = ipaddress.ip_network("198.18.0.0/15")
TRACED = "connect,sendto,sendmsg,sendmmsg,execve,clone,clone3,fork,vfork"
GITHUB = {"api.github.com", "github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com",
          "codeload.github.com"}
RAW = {"raw.githubusercontent.com"}


# ---------------------------------------------------------------- the made-up DNS server
class FakeDNS:
    """Answers every A question with its own address in 198.18.0.0/15 and every other type with
    nothing (so programs fall back to IPv4), and remembers each name asked."""

    def __init__(self, host="127.0.0.1", port=53):
        self.names = {}      # name -> address
        self.asked = []      # (time, name, type)
        self.lock = threading.Lock()
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.bind((host, port))
        self.port = self.sock.getsockname()[1]
        threading.Thread(target=self.serve, daemon=True).start()

    def address(self, name):
        with self.lock:
            if name not in self.names:
                self.names[name] = str(FAKE_NET[len(self.names) + 1])
            return self.names[name]

    def serve(self):
        while True:
            try:
                data, peer = self.sock.recvfrom(4096)
                reply = self.answer(data)
                if reply:
                    self.sock.sendto(reply, peer)
            except OSError:
                return

    def answer(self, data):
        if len(data) < 12:
            return None
        qid, _flags, qd = struct.unpack(">HHH", data[:6])
        if qd < 1:
            return None
        labels, i = [], 12
        while i < len(data) and data[i]:
            n = data[i]
            labels.append(data[i + 1:i + 1 + n].decode("ascii", "replace"))
            i += 1 + n
        question_end = i + 5
        if question_end > len(data):
            return None
        qtype = struct.unpack(">H", data[i + 1:i + 3])[0]
        name = ".".join(labels).lower().rstrip(".")
        with self.lock:
            self.asked.append((time.time(), name, {1: "A", 28: "AAAA"}.get(qtype, str(qtype))))
        question = data[12:question_end]
        if qtype == 1:
            rdata = socket.inet_aton(self.address(name))
            answer = b"\xc0\x0c" + struct.pack(">HHIH", 1, 1, 5, 4) + rdata
            return struct.pack(">HHHHHH", qid, 0x8180, 1, 1, 0, 0) + question + answer
        return struct.pack(">HHHHHH", qid, 0x8180, 1, 0, 0, 0) + question


# ---------------------------------------------------------------- reading strace
# strace -f -Y -yy -s 128 -X raw? no: defaults, so addresses read as inet_addr("...")
LINE = re.compile(r"^(?P<pid>\d+)(?:<(?P<comm>[^>]*)>)?\s+(?P<rest>.*)$")
CALL = re.compile(r"^(?P<name>[a-z0-9_]+)\((?P<args>.*)$")
RESUMED = re.compile(r"^<\.\.\. (?P<name>[a-z0-9_]+) resumed>")
V4 = re.compile(r"sa_family=AF_INET, sin_port=htons\((?P<port>\d+)\), sin_addr=inet_addr\(\"(?P<ip>[0-9.]+)\"\)")
V6 = re.compile(r"sa_family=AF_INET6, sin6_port=htons\((?P<port>\d+)\),.*?inet_pton\(AF_INET6, \"(?P<ip>[0-9a-fA-F:.]+)\"")
FAMILY = re.compile(r"sa_family=(?P<fam>AF_[A-Z0-9]+)")
# the socket strace -yy shows: 5<TCP:[127.0.0.1:41000->198.18.0.1:443]>, 7<UDPv6:[...]>, 3<UNIX-STREAM:[...]>
FD = re.compile(r"^\d+<(?P<kind>[A-Za-z0-9-]+):\[(?P<what>[^\]]*)\]>")
PEER = re.compile(r"->\[?(?P<ip>[0-9a-fA-F:.]+?)\]?:(?P<port>\d+)$")
NET_KINDS = {"TCP", "UDP", "TCPv6", "UDPv6", "UDPLITE", "UDPLITEv6", "SCTP", "SCTPv6", "RAW", "RAWv6"}
EXECVE = re.compile(r"^execve\(\"(?P<exe>[^\"]*)\", \[(?P<argv>.*?)\](?:\.\.\.)?, ")
CHILD = re.compile(r"\)\s+=\s+(?P<child>\d+)(?:<[^>]*>)?\s*$")  # -Y adds the name: = 10<curl>


def loopback(ip):
    try:
        a = ipaddress.ip_address(ip)
    except ValueError:
        return False
    if isinstance(a, ipaddress.IPv6Address) and a.ipv4_mapped:
        a = a.ipv4_mapped
    return a.is_loopback


class Trace:
    """Everything the traced programs did that matters here, read from one strace -f log."""

    def __init__(self, text):
        self.events = []      # dicts: pid, comm, call, dests [(ip, port)], unplaced (why), line
        self.unread = []      # traced lines we couldn't read: the run can't pass
        self.errors = []      # strace's own complaints
        self.cmd = {}         # pid -> command line (its last execve)
        self.parent = {}      # pid -> parent pid
        self.comm = {}
        self.exited = set()
        self.pending = {}     # (pid, call) -> the first half of an <unfinished ...> line
        for raw in text.splitlines():
            self.read(raw)
        # a network call whose second half never came (the program was killed inside it): judged from
        # its first half, where the address is, not dropped (CodeRabbit, PR #100). A clone or execve
        # left so only names a process less exactly
        for (pid, name), (args, raw) in list(self.pending.items()):
            if name in ("connect", "sendto", "sendmsg", "sendmmsg"):
                del self.pending[(pid, name)]
                self.call(pid, name, args, raw + " (never finished)")

    def read(self, raw):
        if not raw.strip():
            return
        if raw.startswith("strace: "):
            if "Process" in raw and ("attached" in raw or "detached" in raw):
                return
            self.errors.append(raw)
            return
        m = LINE.match(raw)
        if not m:
            self.unread.append(raw)
            return
        pid, rest = int(m["pid"]), m["rest"]
        if m["comm"]:
            self.comm[pid] = m["comm"]
        if rest.startswith("+++ ") or rest.startswith("--- "):
            if rest.startswith("+++ exited") or rest.startswith("+++ killed"):
                self.exited.add(pid)
            return
        resumed = RESUMED.match(rest)
        if resumed:
            name = resumed["name"]
            first = self.pending.pop((pid, name), None)
            if first is None:
                self.unread.append(raw)
                return
            self.call(pid, name, first[0] + rest[resumed.end():], raw)
            return
        c = CALL.match(rest)
        if not c:
            self.unread.append(raw)
            return
        name, args = c["name"], c["args"]
        if args.endswith("<unfinished ...>"):
            self.pending[(pid, name)] = (args[: -len("<unfinished ...>")], raw)
            return
        self.call(pid, name, args, raw)

    def call(self, pid, name, args, raw):
        if name == "execve":
            e = EXECVE.match(f"execve({args}")
            if e and not re.search(r"=\s+-1 ", args):
                argv = re.findall(r"\"((?:[^\"\\]|\\.)*)\"", e["argv"])
                self.cmd[pid] = " ".join(argv) or e["exe"]
            return
        if name in ("clone", "clone3", "fork", "vfork"):
            child = CHILD.search(args)
            if child:
                self.parent[int(child["child"])] = pid
            return
        if name not in ("connect", "sendto", "sendmsg", "sendmmsg"):
            self.unread.append(raw)
            return
        dests, families = [], set(FAMILY.findall(args))
        for m in V4.finditer(args):
            dests.append((m["ip"], int(m["port"])))
        for m in V6.finditer(args):
            dests.append((m["ip"], int(m["port"])))
        unplaced = None
        if not dests:
            fd = FD.match(args)
            kind = fd["kind"] if fd else None
            if families - {"AF_UNIX", "AF_NETLINK", "AF_UNSPEC", "AF_INET", "AF_INET6"}:
                unplaced = f"a socket family this test doesn't know ({', '.join(sorted(families))})"
            elif families & {"AF_INET", "AF_INET6"}:
                unplaced = "an internet address strace printed in a form this test can't read"
            elif families & {"AF_UNIX", "AF_NETLINK", "AF_UNSPEC"}:
                return  # local: a Unix socket, the kernel, or a connect(AF_UNSPEC) that drops a peer
            elif kind in NET_KINDS:
                peer = PEER.search(fd["what"])
                if peer:
                    dests.append((peer["ip"], int(peer["port"])))
                else:
                    unplaced = f"a {kind} socket with no address this test can see"
            elif kind is None:
                unplaced = "a socket strace didn't name (no -yy details)"
            else:
                return  # UNIX-STREAM, NETLINK and the like
        self.events.append({"pid": pid, "call": name, "dests": dests, "unplaced": unplaced, "line": raw})

    def who(self, pid):
        """The program, its command line, and who started it: "curl (pid 12, curl -sS https://x), started by archtoys (pid 9)"."""
        def one(p):
            name = self.comm.get(p) or os.path.basename(self.cmd.get(p, "").split(" ")[0]) or "?"
            cmd = self.cmd.get(p)
            return f"{name} (pid {p}{', ' + cmd[:160] if cmd else ''})"
        chain, p, seen = [one(pid)], self.parent.get(pid), {pid}
        while p is not None and p not in seen and len(chain) < 4:
            chain.append(one(p))
            seen.add(p)
            p = self.parent.get(p)
        return ", started by ".join(chain)


def judge(trace, names, asked, allowed, required, root_exited=True, local=()):
    """What went wrong, one clear line each (empty: it passed). `names` maps fake address -> name."""
    bad = []
    for err in trace.errors:
        bad.append(f"strace itself complained, so the trace may be incomplete: {err}")
    for line in trace.unread[:20]:
        bad.append(f"couldn't read this strace line, so this run can't be trusted: {line[:300]}")
    if not root_exited:
        bad.append("the traced program's end isn't in the trace (strace was cut off), so the trace may be incomplete")
    reached = set()
    for e in trace.events:
        who = trace.who(e["pid"])
        if e["unplaced"]:
            bad.append(f"{who} used {e['call']}() on {e['unplaced']}. Line: {e['line'][:300]}")
            continue
        for ip, port in e["dests"]:
            if loopback(ip):
                continue
            name = names.get(ip)
            if name is None:
                bad.append(f"{who} sent to {ip} port {port} with {e['call']}(), an address no DNS lookup gave "
                           f"(written into the program, or cached). Line: {e['line'][:300]}")
            elif name not in allowed:
                bad.append(f"{who} connected to {name} ({ip}) port {port} with {e['call']}(), which this scenario "
                           f"doesn't allow (allowed: {', '.join(sorted(allowed)) or 'nothing'})")
            else:
                reached.add(name)
    for _, name, qtype in asked:
        if name not in allowed and name not in local and name != "localhost":
            bad.append(f"looked up {name} ({qtype} record) in DNS, which this scenario doesn't allow "
                       f"(a lookup only: it shows where the program meant to go)")
    for name in sorted(required - reached):
        bad.append(f"never tried to reach {name}, so this scenario proved nothing: the feature didn't go online "
                   f"(looked up: {', '.join(sorted({n for _, n, _ in asked})) or 'nothing'})")
    return bad


# ---------------------------------------------------------------- inside the namespace
def inside(args):
    """Runs one command under strace as `user`, with the made-up DNS. Prints a JSON report."""
    user, log, env_json, cmd = args[0], args[1], args[2], args[3:]
    subprocess.run(["ip", "link", "set", "lo", "up"], check=True)
    dns = FakeDNS()
    env = json.loads(env_json)
    timeout = float(env.pop("NET_WATCH_SECONDS", "60"))
    strace = ["strace", "-f", "-Y", "-yy", "-s", "200", "-q", "-e", f"trace={TRACED}", "-e", "signal=none",
              "-o", log, "-u", user, "--"] + cmd
    started = time.time()
    killed = []
    tracer_killed = False
    p = subprocess.Popen(strace, env=env)
    try:
        rc = p.wait(timeout=timeout)
        stopped = False
    except subprocess.TimeoutExpired:
        # a program that runs until stopped (the app at idle): stop everything it started. This is
        # its own PID namespace, so that's every process but this one and strace (which then ends)
        def others():
            return [int(e) for e in os.listdir("/proc") if e.isdigit() and int(e) not in (os.getpid(), p.pid)]
        for pid in others():
            try:
                os.kill(pid, 15)
            except OSError:
                pass
        try:
            rc = p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            # what didn't stop on SIGTERM gets SIGKILL: strace still writes how each one ended
            for pid in others():
                try:
                    killed.append(open(f"/proc/{pid}/comm").read().strip())
                    os.kill(pid, 9)
                except OSError:
                    pass
            try:
                rc = p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                p.kill()  # strace itself stuck: the trace is cut, and the run says so
                rc = p.wait()
                tracer_killed = True
        stopped = True
    print(json.dumps({"rc": rc, "stopped": stopped, "killed": killed, "tracer_killed": tracer_killed, "seconds": round(time.time() - started, 1),
                      "names": {v: k for k, v in dns.names.items()}, "asked": dns.asked}))


# ---------------------------------------------------------------- the scenarios
def scenarios(bin_path, work):
    img = os.path.join(work, "text.png")
    noisy = os.path.join(work, "cyrillic.png")
    conf_off = {"update_check": False}
    py = sys.executable
    return [
        # the controls: each must be caught, with its address and its program
        {"name": "control: a TCP connection to a name nobody allowed", "control": True,
         "cmd": [py, "-c", "import socket; s=socket.socket(); s.settimeout(2)\ntry: s.connect(('unexpected.example', 443))\nexcept OSError: pass"],
         "allowed": set(), "must_catch": ["unexpected.example"]},
        {"name": "control: curl (a child process) to a name nobody allowed", "control": True,
         "cmd": ["sh", "-c", "curl -sS --max-time 3 https://curl-child.example/ >/dev/null 2>&1; true"],
         "allowed": set(), "must_catch": ["curl-child.example", "curl (pid"]},
        {"name": "control: an address written into the program, no lookup", "control": True,
         "cmd": [py, "-c", "import socket; s=socket.socket(); s.settimeout(2)\ntry: s.connect(('203.0.113.7', 443))\nexcept OSError: pass"],
         "allowed": set(), "must_catch": ["203.0.113.7"]},
        {"name": "control: a UDP packet with sendto()", "control": True,
         "cmd": [py, "-c", "import socket; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\ntry: s.sendto(b'x', ('203.0.113.8', 9))\nexcept OSError: pass"],
         "allowed": set(), "must_catch": ["203.0.113.8", "sendto"]},
        {"name": "control: a UDP packet with sendmsg()", "control": True,
         "cmd": [py, "-c", "import socket; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\ntry: s.sendmsg([b'x'], [], 0, ('203.0.113.9', 9))\nexcept OSError: pass"],
         "allowed": set(), "must_catch": ["203.0.113.9", "sendmsg"]},
        {"name": "control: IPv6", "control": True,
         "cmd": [py, "-c", "import socket; s=socket.socket(socket.AF_INET6); s.settimeout(2)\ntry: s.connect(('2001:db8::1', 443))\nexcept OSError: pass"],
         "allowed": set(), "must_catch": ["2001:db8::1"]},
        {"name": "control: an allowed name passes (the checker doesn't fail everything)", "control": True,
         "cmd": [py, "-c", "import socket; s=socket.socket(); s.settimeout(2)\ntry: s.connect(('api.github.com', 443))\nexcept OSError: pass"],
         "allowed": {"api.github.com"}, "required": {"api.github.com"}, "must_catch": []},
        # Archtoys
        {"name": "startup and idle, update checks off: no connections at all",
         "cmd": [bin_path, "--start-hidden"], "config": conf_off, "display": True, "seconds": 25,
         "allowed": set(), "required": set(), "alive": True},
        {"name": "startup and idle, update checks on: only GitHub's release list",
         "cmd": [bin_path, "--start-hidden"], "display": True, "seconds": 25,
         "allowed": {"api.github.com"}, "required": {"api.github.com"}, "alive": True},
        {"name": "archtoys --update --dry-run: only GitHub",
         "cmd": [bin_path, "--update", "--dry-run"], "seconds": 60,
         "allowed": GITHUB, "required": {"api.github.com"}},
        {"name": "Font Finder (archtoys --find-font): only raw.githubusercontent.com",
         "cmd": [bin_path, "--find-font", img], "seconds": 120, "make": ("text", img),
         "allowed": RAW, "required": RAW},
        # a Cyrillic page read with English only: before any language download it asks GitHub's API for
        # the checksums. Offline that answer can't come, so no file is downloaded here: this checks
        # where the download starts, not the file download itself (that needs a fake GitHub with
        # a certificate Archtoys trusts, CodeRabbit, PR #100)
        {"name": "Text Extractor's language download, its first step (archtoys --extract-file, Cyrillic text): "
                 "only GitHub's API, and GitHub's files if it gets that far",
         "cmd": [bin_path, "--extract-file", noisy], "seconds": 150, "make": ("cyrillic", noisy),
         "allowed": RAW | {"api.github.com"}, "required": {"api.github.com"}},
        {"name": "QRunner's ha.mr check (archtoys --check-hamr): only ha.mr",
         "cmd": [bin_path, "--check-hamr"], "seconds": 30,
         "allowed": {"ha.mr"}, "required": {"ha.mr"}},
    ]


def make_image(kind, path):
    from PIL import Image, ImageDraw, ImageFont
    font = None
    for f in ("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf", "/usr/share/fonts/truetype/liberation2/LiberationSerif-Regular.ttf"):
        if os.path.exists(f):
            font = ImageFont.truetype(f, 48)
            break
    if font is None:
        raise SystemExit("no font to draw the test image with (install fonts-dejavu-core)")
    img = Image.new("RGB", (900, 160), "white")
    d = ImageDraw.Draw(img)
    d.text((20, 40), "Quiet harbour lights" if kind == "text" else "Тихие огни гавани", fill="black", font=font)
    img.save(path)


def run_one(sc, user, work):
    home = tempfile.mkdtemp(dir=work)
    runtime = tempfile.mkdtemp(dir=work)
    conf_dir = os.path.join(home, ".config", "archtoys-color-picker")
    os.makedirs(conf_dir)
    if sc.get("config"):
        with open(os.path.join(conf_dir, "config.json"), "w") as f:
            json.dump(sc["config"], f)
    if sc.get("make"):
        make_image(*sc["make"])
    uid = int(subprocess.run(["id", "-u", user], capture_output=True, text=True, check=True).stdout)
    gid = int(subprocess.run(["id", "-g", user], capture_output=True, text=True, check=True).stdout)
    for d in (home, runtime):
        os.chown(d, uid, gid)
        os.chmod(d, 0o700)
    for root, dirs, files in os.walk(home):
        for n in dirs + files:
            os.chown(os.path.join(root, n), uid, gid)
    seconds = sc.get("seconds", 30)
    cmd = sc["cmd"]
    if sc.get("alive"):
        # it runs until stopped: `timeout` stops it (SIGTERM) so everything ends by itself and strace
        # writes every end. Exit 124 says it was still running then.
        cmd = ["timeout", "-s", "TERM", str(seconds)] + cmd
    if sc.get("display"):
        # a screen and a session bus inside the namespace: an abstract X socket doesn't cross namespaces
        cmd = ["dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1280x800x24"] + cmd
    env = {"HOME": home, "XDG_RUNTIME_DIR": runtime, "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
           "LANG": "C.UTF-8", "NET_WATCH_SECONDS": str(seconds + 40 if sc.get("alive") else seconds)}
    log = os.path.join(work, re.sub(r"[^a-z0-9]+", "-", sc["name"].lower())[:60] + ".strace")
    resolv = os.path.join(work, "resolv.conf")
    nss = os.path.join(work, "nsswitch.conf")
    with open(resolv, "w") as f:
        f.write("nameserver 127.0.0.1\noptions attempts:1 timeout:2\n")
    with open(nss, "w") as f:
        f.write("passwd: files\ngroup: files\nshadow: files\nhosts: files dns\n")
    wrapper = ("mount --bind {r} /etc/resolv.conf && mount --bind {n} /etc/nsswitch.conf && exec \"$@\""
               .format(r=resolv, n=nss))
    full = ["unshare", "--net", "--mount", "--pid", "--fork", "--mount-proc", "--propagation", "private",
            "sh", "-c", wrapper, "sh",
            sys.executable, os.path.abspath(__file__), "--inside", user, log, json.dumps(env)] + cmd
    p = subprocess.run(full, capture_output=True, text=True, timeout=seconds + 120)
    report = None
    for line in reversed(p.stdout.splitlines()):
        if line.startswith("{"):
            report = json.loads(line)
            break
    if report is None:
        return [f"the namespace didn't start or didn't report (exit {p.returncode}): {(p.stderr or p.stdout)[-800:]}"], "", None
    text = open(log, errors="replace").read() if os.path.exists(log) else ""
    if not text.strip():
        return ["strace wrote nothing, so nothing was checked (is strace allowed to trace here?)"], text, report
    trace = Trace(text)
    root = next((int(LINE.match(l)["pid"]) for l in text.splitlines() if LINE.match(l)), None)
    root_done = root in trace.exited
    # the machine's own name (xauth looks it up for the test screen): a lookup only, it's this machine
    host = socket.gethostname().lower()
    bad = judge(trace, report["names"], [tuple(a) for a in report["asked"]], sc["allowed"], sc.get("required", set()),
                root_done, local=(host, host + ".localdomain"))
    if report.get("tracer_killed"):
        bad.append(f"strace itself had to be killed (exit {report['rc']}), so its trace may be cut and this run "
                   "can't be trusted (CodeRabbit, PR #100)")
    if sc.get("alive") and report["rc"] != 124:
        bad.append(f"Archtoys wasn't still running after {seconds} s (exit {report['rc']}, 124 means it was), so its "
                   f"idle wasn't tested. Its output: {p.stderr[-600:]}")
    return bad, text, report


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "--inside":
        return inside(sys.argv[2:])
    if os.geteuid() != 0:
        raise SystemExit("run it as root (sudo): it makes a network namespace for each scenario")
    bin_path = os.path.abspath(sys.argv[1])
    user = os.environ.get("SUDO_USER") or "nobody"
    missing = [t for t in ("strace", "unshare", "ip", "xvfb-run", "dbus-run-session", "curl") if not shutil.which(t)]
    if missing:
        raise SystemExit(f"FAILED: missing {', '.join(missing)}, so nothing could be checked")
    work = tempfile.mkdtemp(prefix="net-watch-")
    os.chmod(work, 0o755)
    rows, failed = [], 0
    only_controls = "--controls-only" in sys.argv
    for sc in scenarios(bin_path, work):
        if only_controls and not sc.get("control"):
            continue
        try:
            bad, text, report = run_one(sc, user, work)
        except Exception as err:  # noqa: BLE001  any surprise fails the scenario, with what it was
            bad, text, report = [f"the scenario broke: {type(err).__name__}: {err}"], "", None
        if sc.get("control"):
            # the controls must be caught (or, for the allowed one, not): the checker is tested here
            caught = "\n".join(bad)
            wrong = [w for w in sc["must_catch"] if w not in caught]
            if sc["must_catch"] and (not bad or wrong):
                ok, why = False, (f"the checker MISSED it (it should have named {', '.join(wrong or sc['must_catch'])}), "
                                  f"so it would let the same thing through in Archtoys. It said: {caught or 'nothing'}")
            elif not sc["must_catch"] and bad:
                ok, why = False, "the checker failed an allowed connection: " + caught
            else:
                hit = [b for b in bad if sc["must_catch"][0] in b] if sc["must_catch"] else []
                ok, why = True, ("caught: " + hit[0] if hit else "allowed, and passed")
        else:
            ok, why = not bad, ("; ".join(bad) if bad else "only where it should")
        rows.append((sc["name"], ok, why))
        failed += not ok
        mark = "OK  " if ok else "FAIL"
        print(f"[{mark}] {sc['name']}\n       {why}", flush=True)
        if not ok and not sc.get("control"):
            print(f"::error title=Network, {sc['name']}::" + " | ".join(bad)[:3000])
            if report:
                print(f"       looked up: {[a[1] for a in report['asked']]}  reached names: {report['names']}")
            print("       --- strace, the network lines ---")
            for line in text.splitlines():
                if re.search(r" (connect|sendto|sendmsg|sendmmsg)\(", line):
                    print("       " + line[:300])
        elif not ok:
            print(f"::error title=Network test, {sc['name']}::{why[:3000]}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(f"### Archtoys goes online only when it should: {'❌ ' + str(failed) + ' failed' if failed else '✅ passed'}\n\n")
            f.write("| Scenario | Result | Details |\n|---|---|---|\n")
            for name, ok, why in rows:
                f.write(f"| {name} | {'✅' if ok else '❌'} | {why.replace('|', '/')[:500]} |\n")
    print(f"\n{len(rows) - failed} passed, {failed} failed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
