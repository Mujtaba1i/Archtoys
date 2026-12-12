#!/usr/bin/env bash
# Called by the "prepare" job of release.yml when a tag like v1.2.3 is pushed.
#
#  1. checks the tag is on the latest commit of main
#  2. sets the version in Cargo.toml, Cargo.lock and archtoys.spec
#  3. writes a %changelog entry from the commit messages since the last tag
#  4. commits "Release vX.Y.Z" to main and moves the tag onto that commit
#
# Outputs (to $GITHUB_OUTPUT): version, sha, notes
set -euo pipefail

TAG="${GITHUB_REF_NAME:?}"
PACKAGER="${PACKAGER:?}"
fail() { echo "::error title=Release stopped::$*"; exit 1; }

VERSION="${TAG#v}"
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] \
  || fail "Tag '$TAG' must look like v1.2.3. Delete it with: git push origin :refs/tags/$TAG"

git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git fetch --quiet origin main

TAG_SHA="$(git rev-parse "$TAG^{commit}")"
MAIN_SHA="$(git rev-parse origin/main)"
# Tag must be on main's newest commit (or ahead of it, if main wasn't pushed yet).
git merge-base --is-ancestor "$MAIN_SHA" "$TAG_SHA" \
  || fail "Tag $TAG is not on the latest commit of main. Tag your newest commit: git tag -f $TAG && git push -f origin $TAG"

git checkout --quiet "$TAG_SHA"

CURRENT="$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)"
NEWEST="$(printf '%s\n%s\n' "$CURRENT" "$VERSION" | sort -V | tail -n 1)"
[ "$NEWEST" = "$VERSION" ] \
  || fail "Tag $TAG is older than the version already in Cargo.toml ($CURRENT). Use a higher version."

BASE="$(bash "$(dirname "$0")/changes-base.sh" "$TAG" "$TAG_SHA")"
RANGE="${BASE:+$BASE..}$TAG_SHA"
# The previous release's tag, for the notes' heading and compare link; empty
# when its tag isn't on main (history rewritten, see changes-base.sh).
PREV="$(git describe --tags --exact-match --match 'v[0-9]*' "$BASE" 2>/dev/null || true)"
echo "Version: $CURRENT -> $VERSION   (changes since: ${BASE:-the beginning})"

# Commit subjects since the previous tag, in the order they were made, each
# once: no merges, no "Release vX", no "Add supporter" commits; Dependabot's
# updates go to a folded panel at the end (release_notes.py, tested).
LOG="$(git log --reverse --no-merges --format='%an%x09%s' "$RANGE")"
CHANGES="$(printf '%s\n' "$LOG" | python3 "$(dirname "$0")/release_notes.py" changes)"
TECHNICAL="$(printf '%s\n' "$LOG" | python3 "$(dirname "$0")/release_notes.py" technical)"
# v1.0.2: the release's own notes in sections (Features, Fixes, Pull requests
# from people...), from how each commit subject starts; empty ones aren't shown
PRS="$(git log --reverse --merges --format='%s%x1f%b%x1e' "$RANGE" | python3 "$(dirname "$0")/release_notes.py" prs)"
BODY="$(printf '%s\n' "$LOG" | PRS="$PRS" python3 "$(dirname "$0")/release_notes.py" body)"
[ -n "$CHANGES" ] || CHANGES="Maintenance release"
echo "Changelog:"; printf '%s\n' "$CHANGES" | sed 's/^/  - /'

# --- Cargo.toml + Cargo.lock: the archtoys package's own version only -------
python3 - "$VERSION" <<'PY'
import re, sys
v = sys.argv[1]
s = open("Cargo.toml").read()
s, n = re.subn(r'(?m)^(\[package\][^\[]*?^version\s*=\s*)"[^"]*"', r'\g<1>"%s"' % v, s, count=1)
if n != 1: sys.exit("Could not find version in [package] of Cargo.toml")
open("Cargo.toml", "w").write(s)

s = open("Cargo.lock").read()
s, n = re.subn(r'(\[\[package\]\]\nname = "archtoys"\nversion = )"[^"]*"', r'\g<1>"%s"' % v, s, count=1)
if n != 1: sys.exit('Could not find the "archtoys" package in Cargo.lock')
open("Cargo.lock", "w").write(s)
PY

# --- archtoys.spec: Version, Release, and a new %changelog entry ------------
# -i.bak works with GNU and BSD sed, so test_prepare_release.py runs anywhere
sed -i.bak -E "s/^(Version:[[:space:]]+).*/\1${VERSION}/; s/^(Release:[[:space:]]+)[0-9]+/\11/" archtoys.spec
rm -f archtoys.spec.bak
# A retry of the same tag (after a failed attempt) replaces that version's
# entry, so fixes made in between are listed too.
if grep -qE "^\* .* - ${VERSION//./\\.}-1$" archtoys.spec; then
  echo "archtoys.spec already has an entry for $VERSION (earlier attempt); rewriting it."
  awk -v ver="- ${VERSION}-1" '
    skip && /^[[:space:]]*$/ { skip = 0; next }
    skip { next }
    index($0, "* ") == 1 && substr($0, length($0) - length(ver) + 1) == ver { skip = 1; next }
    { print }' archtoys.spec > spec.new
  mv spec.new archtoys.spec
fi
{
  DATE="$(LC_ALL=C date -u '+%a %b %d %Y')"
  {
    echo "* $DATE $PACKAGER - ${VERSION}-1"
    printf '%s\n' "$CHANGES" | sed -e 's/%/%%/g' -e 's/^/- /'   # % is special in specs
    echo
  } > entry.txt
  awk 'FNR==NR { e = e $0 "\n"; next }
       { print }
       /^%changelog[[:space:]]*$/ && !done { printf "%s", e; done = 1 }' entry.txt archtoys.spec > spec.new
  mv spec.new archtoys.spec
  rm entry.txt
}

# --- the AppStream metainfo: this version in <releases> -----------------------
# Flathub's linter refuses a metainfo without releases, and software centers
# (KDE Discover, GNOME Software) show them with their changes. A retry of the
# same tag replaces its entry.
META=packaging/io.github.Mujtaba1i.Archtoys.metainfo.xml
if [ -f "$META" ]; then
  CHANGES="$CHANGES" python3 - "$VERSION" "$META" <<'PY'
import datetime, os, re, sys
from xml.sax.saxutils import escape
v, path = sys.argv[1], sys.argv[2]
s = open(path).read()
today = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
items = [l.strip() for l in os.environ.get("CHANGES", "").splitlines() if l.strip()]
if items:
    lis = "".join(f"          <li>{escape(i)}</li>\n" for i in items)
    entry = (f'    <release version="{v}" date="{today}">\n      <description>\n        <ul>\n'
             f'{lis}        </ul>\n      </description>\n    </release>\n')
else:
    entry = f'    <release version="{v}" date="{today}"/>\n'
ver = re.escape(v)
s = re.sub(r'[ \t]*<release version="%s"[^>]*/>\n' % ver, "", s)
s = re.sub(r'[ \t]*<release version="%s"[^>]*[^/]>.*?</release>\n' % ver, "", s, flags=re.S)
if "<releases>" not in s:
    s = s.replace("</component>", "  <releases>\n  </releases>\n</component>", 1)
s = s.replace("<releases>\n", "<releases>\n" + entry, 1)
open(path, "w").write(s)
PY
fi

git --no-pager diff --stat
if git diff --quiet; then
  echo "Files already say $VERSION; nothing to commit."
else
  # [skip ci] (in the body, so the title stays "Release vX" for the changelog):
  # CI already passed on the tagged commit, and this one only changes the
  # version and the changelog. The deploy key's push would start CI again.
  git commit --quiet -am "Release $TAG" -m "[skip ci]"
  # push-main.sh: the "Require CI" rule on main lets this commit in only through the deploy key
  bash "$(dirname "$0")/push-main.sh" "HEAD:refs/heads/main" \
    || fail "Could not push the release commit to main. Did main change during the release? Re-run this workflow. If it says GH013 (repository rule violations), the MAIN_PUSH_KEY secret or its deploy key in the Require CI bypass list is missing."
fi

SHA="$(git rev-parse HEAD)"
if [ "$SHA" != "$TAG_SHA" ]; then
  git tag -f "$TAG" "$SHA" >/dev/null
  git push --quiet -f origin "refs/tags/$TAG"
  echo "Moved tag $TAG to the release commit $SHA"
fi

{
  echo "version=$VERSION"
  echo "sha=$SHA"
  echo "notes<<NOTES_EOF"
  echo "## Changes${PREV:+ since $PREV}"
  echo
  if [ -n "$BODY" ]; then printf '%s\n' "$BODY"; else echo "- Maintenance release"; fi
  if [ -n "$TECHNICAL" ]; then
    echo
    echo "<details><summary>Technical updates (by Dependabot)</summary>"
    echo
    printf '%s\n' "$TECHNICAL" | sed 's/^/- /'
    echo
    echo "</details>"
  fi
  if [ -n "$PREV" ]; then
    echo
    echo "**Full list of changes:** https://github.com/${GITHUB_REPOSITORY}/compare/${PREV}...${TAG}"
  fi
  echo "NOTES_EOF"
} >> "$GITHUB_OUTPUT"
