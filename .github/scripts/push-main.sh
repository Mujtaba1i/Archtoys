#!/usr/bin/env bash
# Pushes a workflow's commit to main:  MAIN_PUSH_KEY=... bash .github/scripts/push-main.sh HEAD:refs/heads/main
# "Require CI" blocks a new commit, and a personal repo's rule can't bypass the Actions bot but can
# bypass a deploy key: MAIN_PUSH_KEY is that key. Without it, a plain push with the workflow token.
set -euo pipefail
if [ -z "${MAIN_PUSH_KEY:-}" ]; then
  exec git push --quiet origin "$@"
fi
dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
printf '%s\n' "$MAIN_PUSH_KEY" > "$dir/key"
chmod 600 "$dir/key"
# GitHub's published host key, so the push can't go to anyone else
echo "github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl" > "$dir/known_hosts"
GIT_SSH_COMMAND="ssh -i $dir/key -o IdentitiesOnly=yes -o UserKnownHostsFile=$dir/known_hosts -o StrictHostKeyChecking=yes" \
  git push --quiet "git@github.com:${GITHUB_REPOSITORY:?}.git" "$@"
