#!/usr/bin/env bash
# The coverage-guided fuzz targets (fuzz/, libFuzzer): bytes loaded as saved
# documents, bytes merged as a teammate's changes, and HTML pasted.
#
# Usage:
#   ci/fuzz-targets.sh                    # every target, 60 seconds each
#   ci/fuzz-targets.sh 1800               # every target, half an hour each
#   ci/fuzz-targets.sh 600 paste_html     # only these targets
#
# Needs a nightly toolchain and cargo-fuzz (`cargo install cargo-fuzz`).
# What a run learns stays in fuzz/corpus, and the next one starts from it.
#
# An input that fails is written to fuzz/artifacts/<target>/. Run it again
# with `cargo +nightly fuzz run -s none <target> <file>`, make it smaller with
# `cargo +nightly fuzz tmin -s none <target> <file>`, and turn it into a test
# before fixing what it found. Known faults inside Automerge are passed over:
# crates/proseframe/tests/store/untrusted.rs lists them, and load_automerge
# goes on after a file that takes Automerge more than ten seconds or four
# gigabytes to open, which a few bytes that stand for a very long column do.
set -uo pipefail

case "${1-}" in
  -h | --help) sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
esac

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root/fuzz"

seconds="${1-60}"
[ $# -gt 0 ] && shift
targets=("$@")
[ ${#targets[@]} -gt 0 ] || targets=(load_automerge load_yrs merge_saved paste_html)

cargo +nightly run --release --example seeds && cargo +nightly fuzz build -s none || exit 1

failed=()
for target in "${targets[@]}"; do
  options=(-max_total_time="$seconds" -timeout=10 -rss_limit_mb=4096 -max_len=8192)
  [ "$target" = paste_html ] && options+=(-dict=html.dict)
  [ "$target" = load_automerge ] && options+=(-fork=1 -ignore_timeouts=1 -ignore_ooms=1)
  started="$(mktemp)"
  RUST_BACKTRACE=1 cargo +nightly fuzz run -s none "$target" -- "${options[@]}"
  status=$?
  crashes="$(find "artifacts/$target" -name 'crash-*' -newer "$started" 2>/dev/null)"
  [ "$status" -eq 0 ] && [ -z "$crashes" ] || failed+=("$target")
  rm -f "$started"
done

[ ${#failed[@]} -eq 0 ] || {
  printf '\033[31mci/fuzz-targets.sh failed: %s\033[0m\n' "${failed[*]}" >&2
  exit 1
}
