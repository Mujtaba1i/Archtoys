#!/usr/bin/env bash
# cache-tidy.sh: deletes the Actions caches nothing restores again (v1.3.3, #89), so the 10 GB
# keeps room for the ones CI and the release need:
#   on main, a Rust or apt cache that a newer one of the same kind replaced (saved under a new
#   key when Cargo.lock, Rust or ci.yml changed), and main's binaries but the newest 5;
#   every cache of a pull request that's closed.
# CodeQL's own caches are left to CodeQL. DRY=1 only lists. Needs GH_TOKEN (actions: write).
set -euo pipefail
repo=$GITHUB_REPOSITORY
dry=${DRY:-0}
freed=0

drop() {  # ID KEY REF BYTES WHY
  echo "$5: $2 ($3, $(($4 / 1048576)) MB)"
  freed=$((freed + $4))
  [ "$dry" = 1 ] || gh cache delete "$1" --repo "$repo" >/dev/null
}

# newest first. The kind is the key without the hashes at its end:
# v0-rust-unit-tests-Linux-x64-15d7adf4-9714b650 -> v0-rust-unit-tests-Linux-x64
declare -A seen=()
while IFS=$'\t' read -r id key ref bytes; do
  case $key in v0-rust-* | apt-* | archtoys-main-*) ;; *) continue ;; esac
  kind=$(sed -E 's/(-[0-9a-f]{7,})+$//' <<< "$key")
  keep=1; [ "$kind" = archtoys-main ] && keep=5
  seen[$kind]=$((${seen[$kind]:-0} + 1))
  [ "${seen[$kind]}" -le "$keep" ] || drop "$id" "$key" "$ref" "$bytes" "replaced"
done < <(gh cache list --repo "$repo" --ref refs/heads/main --limit 1000 --sort created_at --order desc \
  --json id,key,ref,sizeInBytes --jq '.[] | [.id, .key, .ref, .sizeInBytes] | @tsv')

declare -A open=()
while IFS=$'\t' read -r id key ref bytes; do
  pr=${ref#refs/pull/}; pr=${pr%%/*}
  if [ -z "${open[$pr]:-}" ]; then
    open[$pr]=$(gh pr view "$pr" --repo "$repo" --json state --jq .state 2>/dev/null || echo UNKNOWN)
  fi
  [ "${open[$pr]}" = OPEN ] || drop "$id" "$key" "$ref" "$bytes" "pull request #$pr ${open[$pr],,}"
done < <(gh cache list --repo "$repo" --limit 1000 --json id,key,ref,sizeInBytes \
  --jq '.[] | select(.ref | startswith("refs/pull/")) | [.id, .key, .ref, .sizeInBytes] | @tsv')

echo "Freed $((freed / 1048576)) MB."
