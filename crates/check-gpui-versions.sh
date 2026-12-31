#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/.." && pwd)"
target="${CARGO_TARGET_DIR:-$repo/target}"
case "$target" in /*) ;; *) target="$repo/$target" ;; esac
work="$target/gpui-versions"

GPUI_REV="$(sed -n 's/^# Tested with GPUI \([0-9a-f]\{40\}\)\..*/\1/p' "$here/proseframe/Cargo.toml")"
[ -n "$GPUI_REV" ] || {
  echo "error: no '# Tested with GPUI <rev>.' line in crates/proseframe/Cargo.toml" >&2
  exit 1
}

repo_toolchain="${RUSTUP_TOOLCHAIN:-$(cd "$repo" && rustup show active-toolchain | cut -d' ' -f1)}"
deployment="$(sed -n 's/^MACOSX_DEPLOYMENT_TARGET = "\(.*\)"$/\1/p' "$repo/.cargo/config.toml")"
export RUSTUP_TOOLCHAIN="$repo_toolchain" MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-$deployment}"
outside() { (cd / && "$@"); }

modes=("$@")
[ ${#modes[@]} -gt 0 ] || modes=(crates-io git)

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

run_mode() {
  local mode="$1" features patch="" holds=""
  case "$mode" in
    crates-io)
      features="gpui-crates,reflow,testing"
      holds="mio@1.2.3 libc@0.2.189"
      ;;
    git)
      features="gpui,reflow,testing"
      patch=$'[patch.crates-io]\ngpui = { git = "https://github.com/zed-industries/gpui", rev = "'"$GPUI_REV"$'", version = "0.3" }\n'
      ;;
    *)
      echo "error: unknown mode $mode (crates-io or git)" >&2
      return 2
      ;;
  esac
  local dir="$work/$mode"
  rm -rf "$dir"
  mkdir -p "$dir"
  tar -xzmf "$crate_file" -C "$dir"
  local pkg="$dir/proseframe-$version"
  cp -R "$here/proseframe/tests" "$pkg/tests"
  sed -i.bak 's/^autotests = false$/autotests = true/' "$pkg/Cargo.toml"
  rm -f "$pkg/Cargo.toml.bak"
  grep -q '^autotests = true$' "$pkg/Cargo.toml" || {
    echo "error: no 'autotests = false' line to turn on in the package's Cargo.toml" >&2
    return 1
  }
  rm -f "$pkg/Cargo.lock"
  printf '\n[workspace]\n\n[profile.dev]\ndebug = 0\nincremental = false\n\n%s' "$patch" >>"$pkg/Cargo.toml"
  echo
  echo "==> $mode: proseframe $version with --features $features"
  if [ -n "$holds" ]; then
    echo "held in $mode mode, at the workspace's versions: $holds. crates.io GPUI 0.2"
    echo "pulls in xattr 0.2.3, which reads libc::ENOATTR; libc 0.2.190 dropped ENOATTR on"
    echo "Linux, and mio 1.2.5 needs that libc, so a fresh lock does not build there."
  fi
  (
    cd /
    export CARGO_TARGET_DIR="$work/target"
    manifest="$pkg/Cargo.toml"
    if [ -n "$holds" ]; then
      cargo generate-lockfile --manifest-path "$manifest" --quiet || exit 1
      for hold in $holds; do
        cargo update --manifest-path "$manifest" --quiet -p "${hold%@*}" --precise "${hold#*@}" || exit 1
      done
    fi
    cargo clippy --manifest-path "$manifest" --no-default-features --features "$features,automerge" --lib -- -D warnings &&
      cargo test --manifest-path "$manifest" --no-default-features --features "$features,automerge,internals" --lib -- gpui:: &&
      cargo test --manifest-path "$manifest" --no-default-features --features "$features,automerge,internals" --test 'gpui_*'
  )
  local gpui
  gpui="$(outside cargo tree --manifest-path "$pkg/Cargo.toml" --no-default-features --features "$features" -e normal -i gpui --depth 0 --prefix none 2>/dev/null | head -1)"
  echo "ok: $mode ($gpui)"
}

for mode in "${modes[@]}"; do
  run_mode "$mode"
done
