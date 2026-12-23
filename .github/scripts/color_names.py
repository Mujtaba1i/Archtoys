"""Brings the color names from a meodai/color-names release into data/.

Their src/colornames.csv is already our format (name,hex,good name), so this
checks every row is something src/name_index.rs build() reads right, writes
data/colornames.csv and records the release in data/colornames-LICENSE.txt.

  python3 color_names.py newer TAG          prints true when TAG is newer than the recorded release
  python3 color_names.py update TAG FILE    FILE is the release's src/colornames.csv

After update, regenerate the index on Ubuntu 26.04 x86_64 (see ci.yml's unit-tests):
  cargo test --locked write_name_index -- --ignored
Tests: python3 -m unittest discover -v -s .github/scripts -p 'test_*.py'
"""
import csv
import datetime
import io
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
CSV_PATH = os.path.join(ROOT, "data", "colornames.csv")
LICENSE_PATH = os.path.join(ROOT, "data", "colornames-LICENSE.txt")
HEADER = ["name", "hex", "good name"]
TAG_RE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
RECORDED_RE = re.compile(r"\((?:release v[\d.]+|commit \w+), downloaded \d{4}-\d{2}-\d{2}\)")
HEX_RE = re.compile(r"^#[0-9a-fA-F]{6}$")
# name_index.rs stores a name's index as u16, CSS names included
MAX_ROWS = 60_000


def version(tag):
    m = TAG_RE.fullmatch(tag)
    if not m:
        raise ValueError(f"not a release tag like v14.89.0: {tag!r}")
    return tuple(int(x) for x in m.groups())


def recorded(license_text):
    """The release the license file records, or None when it records a commit."""
    m = re.search(r"\(release (v[\d.]+), downloaded", license_text)
    return version(m.group(1)) if m else None


def newer(tag, license_text):
    new, old = version(tag), recorded(license_text)
    return old is None or new > old


def convert(text):
    """Upstream's CSV as our data/colornames.csv; raises ValueError on a row we can't read."""
    rows = list(csv.reader(io.StringIO(text, newline="")))
    if not rows or rows[0] != HEADER:
        raise ValueError(f"the header isn't {','.join(HEADER)}: {rows[0] if rows else 'empty file'}")
    out = [",".join(HEADER)]
    for n, row in enumerate(rows[1:], start=2):
        if not row:
            continue
        if len(row) != 3:
            raise ValueError(f"line {n}: {len(row)} columns, not 3: {row}")
        name, hex_, good = (c.strip() for c in row)
        # build() splits on commas and stores the length in a byte
        if not name or any(c in name for c in ',"\n\r') or len(name.encode()) > 255:
            raise ValueError(f"line {n}: a name build() can't read: {name!r}")
        if not HEX_RE.match(hex_):
            raise ValueError(f"line {n}: not a #rrggbb color: {hex_!r}")
        if good not in ("", "x"):
            raise ValueError(f"line {n}: the good name flag is {good!r}, not x or empty")
        out.append(f"{name},{hex_},{good}")
    if not 1000 < len(out) - 1 <= MAX_ROWS:
        raise ValueError(f"{len(out) - 1} names: expected between 1,000 and {MAX_ROWS:,}")
    return "\n".join(out) + "\n"


def diff(old_text, new_text):
    """(added, removed, changed) names between two of our CSVs."""
    def load(t):
        return {r[0]: tuple(r[1:]) for r in list(csv.reader(io.StringIO(t)))[1:] if r}
    old, new = load(old_text), load(new_text)
    changed = sum(1 for k in old.keys() & new.keys() if old[k] != new[k])
    return len(new.keys() - old.keys()), len(old.keys() - new.keys()), changed


def set_recorded(license_text, tag, day):
    version(tag)
    new, n = RECORDED_RE.subn(f"(release {tag}, downloaded {day})", license_text, count=1)
    if n != 1:
        raise ValueError("data/colornames-LICENSE.txt has no (release ..., downloaded ...) line")
    return new


def read(path):
    with open(path, encoding="utf-8", newline="") as f:
        return f.read()


def write(path, text):
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write(text)


def main(argv):
    if len(argv) == 2 and argv[0] == "newer":
        print("true" if newer(argv[1], read(LICENSE_PATH)) else "false")
        return 0
    if len(argv) == 3 and argv[0] == "update":
        tag, src = argv[1], argv[2]
        version(tag)
        new = convert(read(src))
        added, removed, changed = diff(read(CSV_PATH), new)
        write(CSV_PATH, new)
        write(LICENSE_PATH, set_recorded(read(LICENSE_PATH), tag, datetime.date.today().isoformat()))
        print(f"{tag}: {new.count(chr(10)) - 1} names, {added} added, {removed} removed, {changed} changed")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
