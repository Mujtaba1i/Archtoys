"""Splits the commits since the last release for the release notes.

Reads "author<TAB>subject<US>body<RS>" records (oldest first) on stdin, or
plain "author<TAB>subject" lines:
  release_notes.py changes     what users read, one line each (the RPM spec, AppStream)
  release_notes.py body        the same in sections, for the GitHub release (v1.0.2)
  release_notes.py technical   Dependabot's updates, for the folded panel
  release_notes.py prs         reads merge commits instead ("subject<US>body<RS>"):
                               the pull requests people (not bots) made, with their
                               author unless it's the owner (the thanks: contributors.py)
Left out: "Release vX" commits, "Add supporter: ..." and "Add contributor: ..."
commits (the SUPPORTERS.md Actions) and empty subjects. Each subject once, in order.

A subject's section comes from how it starts (v1.0.2): "FEATURE (Area): ...",
"FIX: ...", "BUG: ...", "CI: ...", "DOCS: ...", "DEPS: ...". The word goes, an
area stays ("Area: ..."). Anything else is "Other changes". An empty section
isn't shown, and the app's update dialog shows the same sections.

A commit's body (each extra -m) becomes sub-points of its line in "body"
(v1.2.2): git commit -m "FIX: 20 bugs" -m "bug A" -m "bug B" gives
"- 20 bugs" with "  - bug A" and "  - bug B" under it. A leading "- " is
dropped and trailers like "Signed-off-by:" are left out. "changes" stays
one line per commit.
"""
import os
import re
import sys

UPDATE_BOTS = {"dependabot[bot]"}
SKIP = re.compile(r"^(Release v[0-9]|Add supporter\b|Add contributor\b)")
# the section of each starting word, and the order they're shown in
KINDS = {
    "FEATURE": "Features", "FEAT": "Features", "NEW": "Features",
    "FIX": "Fixes", "BUG": "Fixes",
    "DEPS": "Dependencies", "DEP": "Dependencies",
    "CI": "CI and tests", "TEST": "CI and tests", "TESTS": "CI and tests",
    "DOCS": "Docs", "DOC": "Docs", "README": "Docs", "WIKI": "Docs",
}
ORDER = ["Features", "Fixes", "Pull requests", "Dependencies", "CI and tests", "Docs", "Other changes"]
TRAILER = re.compile(r"^[A-Za-z-]+-by:", re.I)
PREFIX = re.compile(r"^(?P<kind>[A-Za-z]+)\s*(?:\((?P<area>[^)]*)\))?\s*:\s*(?P<text>.+)$")


def split(lines, details=None):
    """(changes, technical). `details`, a dict, gets each change's sub-points (its body's lines)."""
    changes, technical = [], []
    for line in lines:
        head, _, rest = line.strip("\n").partition("\x1f")
        author, _, subject = head.partition("\t")
        subject = subject.strip()
        if not subject or SKIP.match(subject):
            continue
        target = technical if author.strip() in UPDATE_BOTS else changes
        if subject not in target:
            target.append(subject)
        if details is not None and target is changes:
            points = details.setdefault(subject, [])
            for point in rest.splitlines():
                point = re.sub(r"^\s*[-*]\s+", "", point).strip()
                if point and not TRAILER.match(point) and point not in points:
                    points.append(point)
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


def sections(changes, prs=(), details=None):
    """{section: [(line, sub-points)]} in ORDER, the empty ones left out."""
    found = {}
    for subject in changes:
        kind, line = section(subject)
        found.setdefault(kind, []).append((line, (details or {}).get(subject, [])))
    if prs:
        found["Pull requests"] = [(pr, []) for pr in prs]
    return {k: found[k] for k in ORDER if found.get(k)}


def body(changes, prs=(), details=None):
    """The sectioned list, in Markdown ("### Fixes", "- line"s and their "  - sub-point"s)."""
    out = []
    for title, lines in sections(changes, prs, details).items():
        out += ["", f"### {title}", ""]
        for line, points in lines:
            out += [f"- {line}"] + [f"  - {p}" for p in points]
    return "\n".join(out[1:])


def pull_requests(text, owner=None):
    """'#12 Title, by @user' for each merged pull request a person made, from
    "subject<US>body<RS>" records of merge commits. The repository owner's own ones
    (`owner`, default $GITHUB_REPOSITORY_OWNER) aren't listed: their commits are already in the
    sections, the same as a push to main (v1.3.6). One thank-you for
    everyone comes after, in "Contributors to this release" (contributors.py, v1.3.6)."""
    owner = (os.environ.get("GITHUB_REPOSITORY_OWNER", "") if owner is None else owner).lower()
    out = []
    for record in text.split("\x1e"):
        subject, _, rest = record.strip("\n").partition("\x1f")
        m = re.match(r"^Merge pull request #(\d+) from ([^/\s]+)/(\S+)", subject.strip())
        if not m or m[3].startswith("dependabot/") or m[2].endswith("[bot]") or m[2].lower() == owner:
            continue
        title = next((l.strip() for l in rest.splitlines() if l.strip()), m[3])
        out.append(f"#{m[1]} {section(title)[1]}, by @{m[2]}")
    return out


def main(which):
    if which == "prs":
        print("\n".join(pull_requests(sys.stdin.read())))
        return
    text = sys.stdin.read()
    details = {}
    changes, technical = split(text.split("\x1e") if "\x1e" in text else text.splitlines(), details)
    if which == "technical":
        print("\n".join(technical))
    elif which == "body":
        # the pull requests (from "prs") come in PRS, one per line
        print(body(changes, [l for l in os.environ.get("PRS", "").splitlines() if l.strip()], details))
    else:
        print("\n".join(section(c)[1] for c in changes))


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "changes")
