#!/usr/bin/env python3
"""The people whose pull requests were merged, counted from git itself (v1.3.6).

Nothing is stored: every release counts again from the merge commits
("Merge pull request #12 from user/branch", so merge with "Create a merge commit").
A pull request counts once, however many commits it has ("a fix for the fix"
inside one pull request is still one). Its kind comes from its title, like the
changelog: FIX/BUG is a fix, FEATURE/FEAT/NEW a feature, anything else "other".
Lines are what the merge brought into main, without lock files and generated
data (they'd count work nobody did by hand). Bots, Dependabot and the owner aren't counted.

  contributors.py supporters   rewrites SUPPORTERS.md's contributors table and docs/contributors.svg
  contributors.py release RANGE TAG
                               the release notes' "Contributors to this release" section
                               (nothing when no person's pull request is in RANGE)
"""
import html
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from release_notes import section  # noqa: E402

FILE = "SUPPORTERS.md"
SVG = "docs/contributors.svg"
START, END = "<!-- contributors:start -->", "<!-- contributors:end -->"
OLD_MARKER = "<!-- New contributors are added below this line by each release (prepare-release.sh). -->"
MERGE = re.compile(r"^Merge pull request #(\d+) from ([^/\s]+)/(\S+)")
NAME = re.compile(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$")
# not counted as lines: lock files, generated data and pictures
NOT_LINES = ("**/*.lock", "packaging/flatpak/cargo-sources.json", "data/**", "**/*.png", "**/*.svg",
             "docs/screenshots/**")


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout


def owner():
    return (os.environ.get("GITHUB_REPOSITORY_OWNER") or "Mujtaba1i").lower()


def repo():
    return os.environ.get("GITHUB_REPOSITORY") or "Mujtaba1i/Archtoys"


def kind(title):
    name = section(title)[0]
    return {"Fixes": "fix", "Features": "feature"}.get(name, "other")


def pull_requests(rev=None):
    """Each person's merged pull request in `rev` (a range, default all history), oldest first:
    dicts with number, login, title, kind, added, removed, sha."""
    # every merge, not only main's own: a pull request merged into another branch that was then
    # merged into main counts too, as in the release notes (CodeRabbit, PR #100)
    args = ["log", "--reverse", "--merges", "--format=%H%x1f%s%x1f%b%x1e"]
    out = git(*args, *([rev] if rev else []))
    prs = []
    for record in out.split("\x1e"):
        sha, _, rest = record.strip("\n").partition("\x1f")
        subject, _, body = rest.partition("\x1f")
        m = MERGE.match(subject.strip())
        if not m:
            continue
        number, login, branch = int(m[1]), m[2], m[3]
        if login.endswith("[bot]") or branch.startswith("dependabot/") or login.lower() == owner():
            continue
        if not NAME.match(login):
            continue  # not a GitHub name: never put into links
        title = next((line.strip() for line in body.splitlines() if line.strip()), branch)
        added, removed = lines(sha)
        prs.append({"number": number, "login": login, "title": section(title)[1], "kind": kind(title),
                    "added": added, "removed": removed, "sha": sha})
    # a pull request whose branch holds another person's merged pull request: that one's lines are
    # counted once, for that person. The outer one counts its own commits only, so lines it rewrote
    # from the inner one still count for it (CodeRabbit, PR #100)
    counted = {p["sha"] for p in prs}
    for p in prs:
        inside = [sha for sha in git("log", "--merges", "--format=%H", f"{p['sha']}^1..{p['sha']}^2").split()
                  if sha in counted and sha != p["sha"]]
        if inside:
            p["added"], p["removed"] = own_lines(p["sha"], inside)
    return prs


def own_lines(sha, inside):
    """Lines added and removed by the commits of merge `sha`'s branch that aren't in the pull requests
    merged into it (`inside`), without NOT_LINES."""
    excludes = [f":(exclude,glob){p}" for p in NOT_LINES]
    out = git("log", "--no-merges", "--numstat", "--format=", f"{sha}^1..{sha}^2",
              *[f"^{n}^2" for n in inside], "--", ".", *excludes)
    return count(out)


def lines(sha):
    """Lines added and removed by the merge (what the pull request brought), without NOT_LINES."""
    excludes = [f":(exclude,glob){p}" for p in NOT_LINES]
    return count(git("diff", "--numstat", f"{sha}^1", sha, "--", ".", *excludes))


def count(out):
    """(added, removed) of git's --numstat rows."""
    added = removed = 0
    for row in out.splitlines():
        a, r, _ = (row.split("\t", 2) + ["", ""])[:3]
        if a.isdigit() and r.isdigit():  # "-" is a binary file
            added, removed = added + int(a), removed + int(r)
    return added, removed


def first_release(sha):
    """The first release that had this merge ("v1.3.5"), or "" when none has it yet."""
    tags = git("tag", "--contains", sha, "--sort=v:refname", "--list", "v[0-9]*").split()
    return tags[0] if tags else ""


def earliest(tags):
    """The earliest of these release tags ("v1.0.0" before "v1.1.0"), "" when none is released."""
    def key(tag):
        return tuple(int(n) for n in re.findall(r"\d+", tag))
    released = [t for t in tags if t]
    return min(released, key=key) if released else ""


def people(prs):
    """Per person, in order of merged pull requests (most first), then who came first."""
    by = {}
    for i, pr in enumerate(prs):
        p = by.setdefault(pr["login"].lower(), {"login": pr["login"], "prs": [], "fix": 0, "feature": 0,
                                                "other": 0, "added": 0, "removed": 0, "first": i})
        p["prs"].append(pr)
        p[pr["kind"]] += 1
        p["added"] += pr["added"]
        p["removed"] += pr["removed"]
    return sorted(by.values(), key=lambda p: (-len(p["prs"]), p["first"]))


def num(n):
    return f"{n:,}"


def who(login):
    return f"[@{login}](https://github.com/{login})"


def pr_link(n):
    return f"[#{n}](https://github.com/{repo()}/pull/{n})"


def supporters_table(everyone, since):
    if not everyone:
        return "No pull requests from others yet. Yours could be the first!\n"
    rows = ["| Contributor | Merged pull requests | Fixes | Features | Other | Lines added | Lines removed | Since |",
            "|---|---|---|---|---|---|---|---|"]
    for p in everyone:
        prs = " ".join(pr_link(pr["number"]) for pr in p["prs"])
        rows.append(f"| {who(p['login'])} | {len(p['prs'])} ({prs}) | {p['fix']} | {p['feature']} | {p['other']} "
                    f"| +{num(p['added'])} | −{num(p['removed'])} | {since.get(p['login'].lower()) or 'next release'} |")
    return "\n".join(rows) + f"\n\n![Lines each contributor added (green) and removed (red)]({SVG})\n"


def svg(everyone):
    """A bar for each person: lines added in green, lines removed in red. Reads in light and dark mode."""
    row, left, width = 46, 170, 760
    bar_w = width - left - 110
    top = max([max(p["added"], p["removed"]) for p in everyone] + [1])
    height = 56 + row * max(len(everyone), 1)
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" '
           f'font-family="-apple-system, Segoe UI, Helvetica, Arial, sans-serif" font-size="14">',
           "<style>text{fill:#1f2328}.dim{fill:#59636e}"
           "@media (prefers-color-scheme: dark){text{fill:#e6edf3}.dim{fill:#9198a1}}</style>",
           '<text x="0" y="20" font-size="16" font-weight="600">Lines added and removed by each contributor</text>']
    for i, p in enumerate(everyone):
        y = 44 + i * row
        name = html.escape("@" + p["login"])
        ga = round(bar_w * p["added"] / top)
        rr = round(bar_w * p["removed"] / top)
        out += [f'<text x="0" y="{y + 17}">{name}</text>',
                f'<rect x="{left}" y="{y}" width="{max(ga, 1)}" height="16" rx="3" fill="#2da44e"/>',
                f'<text class="dim" x="{left + max(ga, 1) + 8}" y="{y + 13}">+{num(p["added"])}</text>',
                f'<rect x="{left}" y="{y + 20}" width="{max(rr, 1)}" height="16" rx="3" fill="#cf222e"/>',
                f'<text class="dim" x="{left + max(rr, 1) + 8}" y="{y + 33}">−{num(p["removed"])}</text>']
    if not everyone:
        out.append('<text class="dim" x="0" y="66">No pull requests from others yet.</text>')
    out.append("</svg>")
    return "\n".join(out) + "\n"


def rewrite(content, table):
    """Puts the table between the markers (the first time, in place of v1.3.5's list)."""
    block = f"{START}\n\n{table}\n{END}"
    if START in content and END in content:
        return content[:content.index(START)] + block + content[content.index(END) + len(END):]
    if OLD_MARKER in content:
        start = content.index(OLD_MARKER)
        nxt = content.find("\n## ", start)
        end = nxt + 1 if nxt != -1 else len(content)
        return content[:start] + block + "\n\n" + content[end:]
    return None


def supporters():
    if not os.path.exists(FILE):
        print(f"No {FILE} here: no contributors table to update.")
        return 0
    prs = pull_requests()
    everyone = people(prs)
    since = {}
    for p in everyone:
        # the earliest release across all their pull requests: with every merge read, an older one
        # merged through another branch can reach main after a newer one (CodeRabbit, PR #100)
        since[p["login"].lower()] = earliest(first_release(pr["sha"]) for pr in p["prs"])
    with open(FILE, encoding="utf-8") as f:
        content = f.read()
    new = rewrite(content, supporters_table(everyone, since))
    if new is None:
        print(f"{FILE} has lost its contributors markers ({START} ... {END}). Put them back.", file=sys.stderr)
        return 1
    with open(FILE, "w", encoding="utf-8") as f:
        f.write(new)
    os.makedirs(os.path.dirname(SVG), exist_ok=True)
    with open(SVG, "w", encoding="utf-8") as f:
        f.write(svg(everyone))
    for p in everyone:
        print(f"{p['login']}: {len(p['prs'])} pull request(s), +{p['added']} -{p['removed']}")
    return 0


def release_section(rev, tag, earlier=None):
    """The release notes' section: this release's contributors, one thank-you for all, a welcome for
    first-timers and the chart as it was at this release. `earlier`: logins with a pull request before."""
    prs = pull_requests(rev)
    if not prs:
        return ""
    if earlier is None:
        base = rev.split("..")[0] if ".." in rev else None
        earlier = {p["login"].lower() for p in pull_requests(base)} if base else set()
    rows = ["### Contributors to this release", "",
            "| Contributor | Pull requests | Fixes | Features | Lines |", "|---|---|---|---|---|"]
    new = []
    for p in people(prs):
        links = " ".join(f"#{pr['number']}" for pr in p["prs"])
        rows.append(f"| @{p['login']} | {links} | {p['fix']} | {p['feature']} | +{num(p['added'])} / −{num(p['removed'])} |")
        if p["login"].lower() not in earlier:
            new.append(p["login"])
    rows.append("")
    rows.append("Thank you for making Archtoys better!")
    for login in new:
        rows += ["", f"🎉 Welcome @{login}, this is your first pull request in Archtoys."]
    rows += ["", f"![Lines each contributor added (green) and removed (red)]"
                 f"(https://raw.githubusercontent.com/{repo()}/{tag}/{SVG})"]
    return "\n".join(rows)


def main(argv):
    if argv[:1] == ["supporters"]:
        return supporters()
    if argv[:1] == ["release"] and len(argv) == 3:
        print(release_section(argv[1], argv[2]))
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
