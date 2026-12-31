#!/usr/bin/env bash
# Makes a checkout buildable: fetches the workspace's dependencies, and with
# --system-deps installs the system libraries GPUI needs (its packages on
# Debian and Ubuntu, from https://gpui.rs/docs/platforms/linux/; the Metal
# Toolchain on macOS).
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
      command -v apt-get >/dev/null || {
        echo "ci/setup.sh: installs packages with apt-get only; for this system's, see https://gpui.rs/docs/platforms/linux/" >&2
        exit 1
      }
      sudo=()
      [ "$(id -u)" -eq 0 ] || sudo=(sudo)
      echo "==> installing GPUI's Linux system dependencies"
      ${sudo[@]+"${sudo[@]}"} apt-get update
      ${sudo[@]+"${sudo[@]}"} apt-get install -y --no-install-recommends \
        build-essential pkg-config libfontconfig-dev libwayland-dev \
        libx11-xcb-dev libxcb1-dev libxcb-randr0-dev libxcb-xfixes0-dev \
        libxkbcommon-dev libxkbcommon-x11-dev libvulkan1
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
