#!/usr/bin/env bash
# Prints the previous release's commit (the highest vX.Y.Z tag below TAG), or nothing.
# Usage: changes-base.sh TAG [COMMIT]  (COMMIT: TAG's commit)
# If main was rewritten after that release its tag is off main, so the main commit with the
# same tree (or "Release vX" subject) is used. Else the notes list the whole history.
set -eu
TAG="$1"
HEAD="${2:-$TAG}"

PREV="$({ git tag -l 'v[0-9]*'; echo "$TAG"; } \
  | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V -u \
  | awk -v t="$TAG" '$0 == t { exit } { p = $0 } END { print p }')"
[ -n "$PREV" ] || exit 0

if git merge-base --is-ancestor "$PREV" "$HEAD"; then
  git rev-parse "$PREV^{commit}"
  exit 0
fi
TREE="$(git rev-parse "$PREV^{tree}")"
SAME="$(git log --format='%H %T' "$HEAD" | awk -v t="$TREE" '$2 == t { print $1; exit }')"
[ -n "$SAME" ] || SAME="$(git log --format='%H %s' "$HEAD" | awk -v s="Release $PREV" 'substr($0, 42) == s { print $1; exit }')"
echo "$SAME"
