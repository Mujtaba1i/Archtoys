#!/usr/bin/env bash
# fuzz-corpus.sh DIR: the inputs the last fuzzing run on main kept (its fuzz-corpus artifact),
# into DIR/<target>. None yet, or expired: the fuzz tests start from nothing. Needs GH_TOKEN.
set -u
dir=$1
mkdir -p "$dir"
run=$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=fuzz-corpus&per_page=20" \
  --jq '[.artifacts[] | select(.expired | not) | select(.workflow_run.head_branch == "main")][0].workflow_run.id // empty')
if [ -z "$run" ]; then
  echo "No kept inputs yet: the fuzz tests start from nothing."
  exit 0
fi
gh run download "$run" --repo "$GITHUB_REPOSITORY" --name fuzz-corpus --dir "$dir" \
  || { echo "Couldn't get the kept inputs of run $run: starting from nothing."; exit 0; }
for t in "$dir"/*/; do echo "$(basename "$t"): $(find "$t" -type f | wc -l | tr -d ' ') inputs"; done
