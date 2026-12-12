"""Splits the commits since the last release for the release notes.

Reads "author<TAB>subject" lines (oldest first) on stdin:
  release_notes.py changes     what users read, one line each (the RPM spec, AppStream)
  release_notes.py body        the same in sections, for the GitHub release (v1.0.2)
  release_notes.py technical   Dependabot's updates, for the folded panel
  release_notes.py prs         reads merge commits instead ("subject<US>body<RS>"):
                               the pull requests people (not bots) made
Left out: "Release vX" commits, "Add supporter: ..." commits (the
SUPPORTERS.md Action) and empty subjects. Each subject once, in order.

A subject's section comes from how it starts (v1.0.2): "FEATURE (Area): ...",
"FIX: ...", "BUG: ...", "CI: ...", "DOCS: ...", "DEPS: ...". The word goes, an
area stays ("Area: ..."). Anything else is "Other changes". An empty section
isn't shown, and the app's update dialog shows the same sections.
"""
import os
import re
import sys

UPDATE_BOTS = {"dependabot[bot]"}
SKIP = re.compile(r"^(Release v[0-9]|Add supporter\b)")
# the section of each starting word, and the order they're shown in
KINDS = {
    "FEATURE": "Features", "FEAT": "Features", "NEW": "Features",
    "FIX": "Fixes", "BUG": "Fixes",
    "DEPS": "Dependencies", "DEP": "Dependencies",
    "CI": "CI and tests", "TEST": "CI and tests", "TESTS": "CI and tests",
    "DOCS": "Docs", "DOC": "Docs", "README": "Docs", "WIKI": "Docs",
}
ORDER = ["Features", "Fixes", "Pull requests", "Dependencies", "CI and tests", "Docs", "Other changes"]
PREFIX = re.compile(r"^(?P<kind>[A-Za-z]+)\s*(?:\((?P<area>[^)]*)\))?\s*:\s*(?P<text>.+)$")


def split(lines):
    changes, technical = [], []
    for line in lines:
        author, _, subject = line.rstrip("\n").partition("\t")
        subject = subject.strip()
        if not subject or SKIP.match(subject):
            continue
        target = technical if author.strip() in UPDATE_BOTS else changes
        if subject not in target:
            target.append(subject)
    return changes, technical


def section(subject):
    """(section, the line users read) for a commit subject."""
    m = PREFIX.match(subject)
    if not m or m["kind"].upper() not in KINDS:
        return "Other changes", subject
    kind, area, text = KINDS[m["kind"].upper()], (m["area"] or "").strip(), m["text"].strip()
    if kind in ("CI and tests", "Docs") and not area and m["kind"].upper() in ("CI", "README", "WIKI"):
        return kind, subject  # "CI: ..." and "README: ..." read fine as they are
    return kind, f"{area}: {text}" if area else text


def sections(changes, prs=()):
    """{section: [lines]} in ORDER, the empty ones left out."""
    found = {}
    for subject in changes:
        kind, line = section(subject)
        found.setdefault(kind, []).append(line)
    if prs:
        found["Pull requests"] = list(prs)
    return {k: found[k] for k in ORDER if found.get(k)}


def body(changes, prs=()):
    """The sectioned list, in Markdown ("### Fixes" and "- line"s)."""
    out = []
    for title, lines in sections(changes, prs).items():
        out += ["", f"### {title}", ""] + [f"- {line}" for line in lines]
    return "\n".join(out[1:])


def pull_requests(text):
    """'#12 Title (by user)' for each merged pull request a person made, from
    "subject<US>body<RS>" records of merge commits."""
    out = []
    for record in text.split("\x1e"):
        subject, _, rest = record.strip("\n").partition("\x1f")
        m = re.match(r"^Merge pull request #(\d+) from ([^/\s]+)/(\S+)", subject.strip())
        if not m or m[3].startswith("dependabot/") or m[2].endswith("[bot]"):
            continue
        title = next((l.strip() for l in rest.splitlines() if l.strip()), m[3])
        out.append(f"#{m[1]} {section(title)[1]} (by {m[2]})")
    return out


def main(which):
    if which == "prs":
        print("\n".join(pull_requests(sys.stdin.read())))
        return
    changes, technical = split(sys.stdin)
    if which == "technical":
        print("\n".join(technical))
    elif which == "body":
        # the pull requests (from "prs") come in PRS, one per line
        print(body(changes, [l for l in os.environ.get("PRS", "").splitlines() if l.strip()]))
    else:
        print("\n".join(section(c)[1] for c in changes))


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "changes")
