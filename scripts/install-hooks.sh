#!/usr/bin/env bash
# Turns on the repository's git hooks (.githooks/pre-commit) by setting
# core.hooksPath to .githooks in this repository's config. Safe to run again.
#
# Usage:
#   scripts/install-hooks.sh           # install
#   scripts/install-hooks.sh --force   # replace a different core.hooksPath
#
# The setting lives in the repository's shared config, so it covers every
# worktree at once, and each worktree runs the hook from its own checkout
# (a relative hooksPath is read from the worktree's root). A worktree on a
# branch that predates .githooks has no hook to run and commits as before.
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

force=0
case "${1-}" in
  "") ;;
  --force) force=1 ;;
  -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
  *) echo "install-hooks.sh: unknown argument: $1" >&2; exit 2 ;;
esac

want=".githooks"
have="$(git config --local --get core.hooksPath || true)"
if [ "$have" = "$want" ]; then
  echo "git hooks already installed (core.hooksPath = $want)"
  exit 0
fi
if [ -n "$have" ] && [ "$force" -ne 1 ]; then
  echo "install-hooks.sh: core.hooksPath is already $have; leaving it." >&2
  echo "  Re-run with --force to point it at $want instead." >&2
  exit 1
fi
git config --local core.hooksPath "$want"
echo "git hooks installed (core.hooksPath = $want)"
