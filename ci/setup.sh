#!/usr/bin/env bash
# Makes a checkout buildable: fetches the workspace's dependencies, GPUI from
# Zed at the revision the root Cargo.toml pins among them, and with
# --system-deps installs the system libraries GPUI needs (Zed's own
# script/linux on Linux; the Metal Toolchain on macOS).
#
# Usage:
#   ci/setup.sh                  # fetch, and check that cargo resolves
#   ci/setup.sh --system-deps    # ...and the platform packages
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

system_deps=0
for arg in "$@"; do
  case "$arg" in
    --system-deps) system_deps=1 ;;
    -h|--help) sed -n '2,9p' "$0"; exit 0 ;;
    *) echo "ci/setup.sh: unknown argument: $arg" >&2; exit 2 ;;
  esac
done

echo "==> cargo fetch"
cargo fetch

if [ "$system_deps" -eq 1 ]; then
  case "$(uname -s)" in
    Linux)
      gpui_manifest="$(cargo metadata --format-version 1 | python3 -I -c '
import json, sys
meta = json.load(sys.stdin)
print(next(p["manifest_path"] for p in meta["packages"] if p["name"] == "gpui"))
')"
      zed="$(cd "$(dirname "$gpui_manifest")/../.." && pwd)"
      echo "==> installing Linux system dependencies via $zed/script/linux"
      "$zed/script/linux"
      ;;
    Darwin)
      if xcrun -sdk macosx metal --version >/dev/null 2>&1; then
        echo "==> Metal toolchain present: $(xcrun -sdk macosx metal --version 2>&1 | head -1)"
      else
        echo "==> Metal toolchain missing; downloading it (this takes a few minutes)"
        xcodebuild -downloadComponent MetalToolchain
      fi
      ;;
    *)
      echo "==> no system dependencies known for $(uname -s); skipping"
      ;;
  esac
fi

if [ -z "${CI-}" ] && [ "$(git config core.hooksPath 2>/dev/null || true)" != ".githooks" ]; then
  echo "==> the pre-commit hook is not installed; run scripts/install-hooks.sh"
fi
