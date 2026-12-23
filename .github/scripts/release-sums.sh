#!/usr/bin/env bash
# SHA256SUMS of every release file, made in one place so publish.yml and the COPR watcher never race.
# The in-app updater reads its "<sum>  <name>" lines.
#   release-sums.sh TAG      (needs GH_TOKEN and GITHUB_REPOSITORY)
set -euo pipefail
tag="${1:?tag}"
repo="${GITHUB_REPOSITORY:?}"
dir="$(mktemp -d)"
gh release download "$tag" --repo "$repo" -D "$dir"
rm -f "$dir/SHA256SUMS"
(cd "$dir" && sha256sum -- * > "$dir.sums" && mv "$dir.sums" SHA256SUMS)
cat "$dir/SHA256SUMS"
gh release upload "$tag" "$dir/SHA256SUMS" --repo "$repo" --clobber
rm -rf "$dir"
