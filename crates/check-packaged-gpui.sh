#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/.." && pwd)"
target="${CARGO_TARGET_DIR:-$repo/target}"
case "$target" in /*) ;; *) target="$repo/$target" ;; esac
work="$target/packaged-gpui"

repo_toolchain="${RUSTUP_TOOLCHAIN:-$(cd "$repo" && rustup show active-toolchain | cut -d' ' -f1)}"
deployment="$(sed -n 's/^MACOSX_DEPLOYMENT_TARGET = "\(.*\)"$/\1/p' "$repo/.cargo/config.toml")"
export RUSTUP_TOOLCHAIN="$repo_toolchain" MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-$deployment}"
outside() { (cd / && "$@"); }

version="$(cargo metadata --manifest-path "$here/proseframe/Cargo.toml" --no-deps --format-version 1 \
  | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "proseframe"))')"

mkdir -p "$work/fixtures"
for public in documents fonts; do
  ln -sfn "$repo/fixtures/$public" "$work/fixtures/$public"
done

echo "==> cargo package -p proseframe --no-verify"
outside cargo package --manifest-path "$repo/Cargo.toml" -p proseframe --no-verify --allow-dirty --quiet
crate_file="$target/package/proseframe-$version.crate"
[ -f "$crate_file" ] || {
  echo "error: $crate_file was not written" >&2
  exit 1
}

features="gpui,reflow,testing"
rm -rf "$work/package"
mkdir -p "$work/package"
tar -xzmf "$crate_file" -C "$work/package"
pkg="$work/package/proseframe-$version"
cp -R "$here/proseframe/tests" "$pkg/tests"
sed -i.bak 's/^autotests = false$/autotests = true/' "$pkg/Cargo.toml"
rm -f "$pkg/Cargo.toml.bak"
grep -q '^autotests = true$' "$pkg/Cargo.toml" || {
  echo "error: no 'autotests = false' line to turn on in the package's Cargo.toml" >&2
  exit 1
}
rm -f "$pkg/Cargo.lock"
printf '\n[workspace]\n\n[profile.dev]\ndebug = 0\nincremental = false\n' >>"$pkg/Cargo.toml"

echo
echo "==> proseframe $version on a fresh lock, with --features $features"
export CARGO_TARGET_DIR="$work/target"
manifest="$pkg/Cargo.toml"
outside cargo clippy --manifest-path "$manifest" --no-default-features --features "$features,automerge" --lib -- -D warnings
outside cargo test --manifest-path "$manifest" --no-default-features --features "$features,automerge,internals" --lib -- gpui::
outside cargo test --manifest-path "$manifest" --no-default-features --features "$features,automerge,internals" --test 'gpui_*'
gpui="$(outside cargo tree --manifest-path "$manifest" --no-default-features --features "$features" -e normal -i gpui --depth 0 --prefix none 2>/dev/null | head -1)"
echo "ok: the package builds and passes on $gpui"
