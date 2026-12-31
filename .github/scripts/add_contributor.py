"""Thanks the people whose pull requests were merged, in SUPPORTERS.md (v1.3.5),
as supporters are thanked. prepare-release.sh runs it, so the thanks goes out in
the "Release vX" commit, beside the release notes' own thank-you.

Reads the merge commits since the last release on stdin, as release_notes.py
prs does ("subject<US>body<RS>"). Bots and the repository's owner
($GITHUB_REPOSITORY_OWNER) are left out. One line per person: a second pull
request is added to their line. The title is cleaned as a supporter's message
is, so it shows as typed.
"""
import os
import re
import sys

from add_supporter import clean, markdown_safe

MERGE = re.compile(r"^Merge pull request #(\d+) from ([^/\s]+)/(\S+)")
FILE = "SUPPORTERS.md"
MARK = "<!-- New contributors are added below this line"
LOGIN_OK = re.compile(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$")
MAX_TITLE = 100
# "FIX (Area): text" -> "text", as the release notes show it
PREFIX = re.compile(r"^[A-Za-z]+\s*(?:\([^)]*\))?\s*:\s*")


def add(content, number, login, title, repo, owner):
    """Returns (new content or None, what happened in plain words)."""
    if login.endswith("[bot]"):
        return None, f"#{number} is by a bot ({login}): nobody to thank."
    if not str(number).isdigit() or not LOGIN_OK.match(login or ""):
        return None, f"Pull request {number!r} by {login!r} doesn't look right, so nobody was added."
    if login.lower() == (owner or "").lower():
        return None, f"#{number} is yours: nobody to thank."
    if MARK not in content:
        return None, f"{FILE} has lost its marker line ({MARK} …), so {login} wasn't added. Put the line back."
    title = markdown_safe(clean(PREFIX.sub("", title or ""), MAX_TITLE))
    pr = f"[#{number}](https://github.com/{repo}/pull/{number}) {title}".rstrip()
    tag = f"<!-- gh:{login.lower()} -->"
    lines = content.split("\n")
    for i, line in enumerate(lines):
        if line.endswith(tag):
            if f"/pull/{number})" in line:
                return None, f"#{number} by {login} is already listed. Nothing changed."
            lines[i] = line[: -len(tag)].rstrip() + f" · {pr} {tag}"
            return "\n".join(lines), f"Added #{number} to {login}'s line in {FILE}. Thank you again, {login}!"
    # a new person: last in the contributors' list, before the next section
    at = next(i for i, line in enumerate(lines) if line.startswith(MARK)) + 1
    while at < len(lines) and not lines[at].startswith("## "):
        at += 1
    while at > 0 and lines[at - 1] == "":
        at -= 1
    new = f"- **[@{login}](https://github.com/{login})**: {pr} {tag}"
    lines[at:at] = ([""] if lines[at - 1].startswith(MARK) else []) + [new]
    return "\n".join(lines), f"Added {login} to {FILE}. Thank you, {login}!"


def main():
    env = os.environ
    if not os.path.exists(FILE):
        print(f"No {FILE} here: nobody to thank.")
        return 0
    with open(FILE, encoding="utf-8") as f:
        content = f.read()
    notes, failed = [], False
    for record in sys.stdin.read().split("\x1e"):
        subject, _, body = record.strip("\n").partition("\x1f")
        m = MERGE.match(subject.strip())
        if not m:
            continue
        title = next((line.strip() for line in body.splitlines() if line.strip()), m[3])
        new, note = add(content, m[1], m[2], title, env.get("GITHUB_REPOSITORY", ""), env.get("GITHUB_REPOSITORY_OWNER", ""))
        notes.append(note)
        failed |= "lost its marker" in note
        content = new if new is not None else content
    for note in notes:
        print(note)
    with open(FILE, "w", encoding="utf-8") as f:
        f.write(content)
    # a missing marker is a real failure: the release stops so it gets noticed
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
