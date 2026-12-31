#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/.." && pwd)"
target="${CARGO_TARGET_DIR:-$repo/target}"
case "$target" in /*) ;; *) target="$repo/$target" ;; esac
work="${MSRV_TARGET_DIR:-$target/msrv}"

FEATURE_RUST="1.95"
FEATURE_SET="yrs,egui"
GPUI_RUST="1.100"

meta="$(cargo metadata --manifest-path "$here/proseframe/Cargo.toml" --no-deps --format-version 1)"
read -r version msrv < <(printf '%s' "$meta" | python3 -c '
import json, sys
p = next(p for p in json.load(sys.stdin)["packages"] if p["name"] == "proseframe")
print(p["version"], p["rust_version"] or "")
')
[ -n "$msrv" ] || {
  echo "error: crates/proseframe/Cargo.toml declares no rust-version" >&2
  exit 1
}

repo_toolchain="${RUSTUP_TOOLCHAIN:-$(cd "$repo" && rustup show active-toolchain | cut -d' ' -f1)}"
deployment="$(sed -n 's/^MACOSX_DEPLOYMENT_TARGET = "\(.*\)"$/\1/p' "$repo/.cargo/config.toml")"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-$deployment}"

ensure_toolchain() {
  rustup run "$1" rustc --version >/dev/null 2>&1 ||
    rustup toolchain install "$1" --profile minimal --no-self-update
}

echo "==> cargo package -p proseframe --no-verify"
(cd / && RUSTUP_TOOLCHAIN="$repo_toolchain" cargo package --manifest-path "$repo/Cargo.toml" -p proseframe --no-verify --allow-dirty --quiet)
crate_file="$target/package/proseframe-$version.crate"
[ -f "$crate_file" ] || {
  echo "error: $crate_file was not written" >&2
  exit 1
}
mkdir -p "$work"
rm -rf "$work/pkg"
mkdir -p "$work/pkg"
tar -xzmf "$crate_file" -C "$work/pkg"
pkg="$work/pkg/proseframe-$version"
printf '\n[workspace]\n' >>"$pkg/Cargo.toml"

check() {
  local toolchain="$1"
  shift
  echo
  echo "==> cargo +$toolchain check --lib --locked $*"
  (
    cd /
    CARGO_TARGET_DIR="$work/target-$toolchain" cargo "+$toolchain" check --manifest-path "$pkg/Cargo.toml" --lib --locked "$@"
  )
}

ensure_toolchain "$msrv"
check "$msrv" --no-default-features
check "$msrv" --features automerge
ensure_toolchain "$FEATURE_RUST"
check "$FEATURE_RUST" --features "$FEATURE_SET"
ensure_toolchain "$GPUI_RUST"
check "$GPUI_RUST" --features gpui
echo
echo "ok: proseframe $version builds on Rust $msrv (none, automerge), $FEATURE_RUST ($FEATURE_SET) and $GPUI_RUST (gpui)"
