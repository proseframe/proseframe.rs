#!/usr/bin/env bash
# Everything CI runs, in the same order, so a failure can be reproduced locally
# with one command. The GitHub workflow (.github/workflows/ci.yml) calls this
# script; it does not keep a second copy of the commands.
#
# Usage:
#   ci/checks.sh worker               # before finishing a change
#   ci/checks.sh clippy fmt           # only these steps
#   ci/checks.sh proseframe           # a group: the steps it names
#   ci/checks.sh --list               # the step names and the groups
#   ci/checks.sh                      # every step (before a release)
#
# Groups (steps and groups mix; a step named twice runs once):
#
#   static      the steps that compile next to nothing: deps, private-data,
#               vocabulary, comments, guide-features, fmt. Each runs its
#               checker's self-test only when the checker changed since the
#               merge base with main, or on CI
#   worker      static, proseframe-tests, doc and clippy
#   proseframe  the same as worker
#   release     the published package: packaged-gpui, msrv, package
#   linux-lint, linux-docs, linux-stores
#               CI's three Linux jobs; together they are every step but
#               the release group
#
# GPUI here is the release on crates.io, unpatched. FEATURES_ALL below is
# every feature, and stands in for --all-features.
#
# Every test binary cargo runs goes through ci/test-limit.py (cargo's runner
# setting): a test running over 10 minutes (CHECKS_TEST_LIMIT seconds) fails
# the step, named, and its process group is killed. The whole binary has 45
# minutes (CHECKS_BINARY_LIMIT). ci/fuzz.sh is exempt. CHECKS_NO_TEST_LIMIT=1
# turns it off.
#
# The steps that test Proseframe build Automerge with its debug assertions on
# (AUTOMERGE_CHECKED, a per-package profile setting): only Automerge and the
# crates above it build a second time, beside the dev build in target/debug.
#
# With CI=true (as on GitHub's runners), packaged-gpui and msrv delete the
# target folders of their own (target/packaged-gpui, target/msrv) when they
# finish, since a runner's disk cannot hold them and the rest of the run.
#
# Steps keep going after a failure and the summary at the end lists every
# one that failed; the exit status is non-zero if any did.
#
# On macOS, a step that compiles GPUI's Metal shaders first checks that the
# Metal Toolchain is installed, and fails at once with the command that
# installs it rather than deep inside a build.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

export CARGO_INCREMENTAL=0

test_limit=()
host_triple="$(rustc -vV | sed -n 's/^host: //p')"
if [ -n "$host_triple" ] && [ -z "${CHECKS_NO_TEST_LIMIT-}" ]; then
  for py in $(type -ap python3); do
    case "$(uname -s):$py" in
      Darwin:/usr/bin/* | Darwin:/bin/* | *' '*) continue ;;
    esac
    test_limit=("$py" "$repo_root/ci/test-limit.py")
    break
  done
  if [ ${#test_limit[@]} -gt 0 ]; then
    runner_var="CARGO_TARGET_$(printf '%s' "$host_triple" | tr 'a-z-' 'A-Z_')_RUNNER"
    export "$runner_var=${test_limit[*]}"
  else
    echo "checks.sh: no python3 outside /usr/bin, so tests run without a time limit" >&2
  fi
fi

CRATES=(proseframe proseframe-cosmic proseframe-review)
WINDOW_CRATES=(proseframe-examples proseframe-docs-tests)
PROSEFRAME_FAMILY="proseframe proseframe-cosmic proseframe-review proseframe-docs-tests"

FEATURES=(automerge yrs gpui egui hyphenation reflow skip-ink)
FEATURES_ALL="automerge,yrs,gpui,egui,hyphenation,reflow,skip-ink,testing,internals"
FAMILY_FEATURES="proseframe/$(printf '%s' "$FEATURES_ALL" | sed 's#,#,proseframe/#g'),proseframe-cosmic/render-png,proseframe-cosmic/skip-ink"
WINDOW_FEATURES="$FAMILY_FEATURES,proseframe-examples/gpui,proseframe-examples/egui,proseframe-examples/reflow"

UNREAD_STORE=unread-by-the-store-suites

LINT_TOOLCHAIN="$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' rust-toolchain.toml)"
[ -n "$LINT_TOOLCHAIN" ] || {
  echo "ci/checks.sh: rust-toolchain.toml names no channel" >&2
  exit 1
}

AUTOMERGE_CHECKED=(--config 'profile.dev.package.automerge.debug-assertions=true')

STEPS=(deps private-data vocabulary comments guide-features features store-conformance test-headless test-gpui packaged-gpui doctests doc docs package msrv clippy fmt)

EXTRA_STEPS=(proseframe-tests it-debug-automerge)

GROUP_NAMES=(static worker proseframe release linux linux-lint linux-docs linux-stores)
GROUP_static="deps private-data vocabulary comments guide-features fmt"
GROUP_linux_lint="$GROUP_static clippy features doc package"
GROUP_linux_docs="docs doctests test-gpui"
GROUP_linux_stores="test-headless store-conformance"

group_members() {
  case "$1" in
    static) echo "$GROUP_static" ;;
    worker | proseframe) echo "$GROUP_static proseframe-tests doc clippy" ;;
    release) echo "packaged-gpui msrv package" ;;
    linux) echo "$GROUP_linux_lint $GROUP_linux_docs $GROUP_linux_stores" ;;
    linux-lint) echo "$GROUP_linux_lint" ;;
    linux-docs) echo "$GROUP_linux_docs" ;;
    linux-stores) echo "$GROUP_linux_stores" ;;
    *) return 1 ;;
  esac
}

ci_groups_cover_steps() {
  local s missing="" ci
  ci=" $(group_members linux) $(group_members release) "
  for s in "${STEPS[@]}"; do
    case "$ci" in *" $s "*) ;; *) missing="$missing $s" ;; esac
  done
  [ -z "$missing" ] && return 0
  echo "ci/checks.sh: CI runs the linux and release groups, and neither has:$missing" >&2
  echo "  add each step to the group of the runner that can run it" >&2
  return 1
}

METAL_STEPS=" features test-gpui packaged-gpui doctests doc msrv clippy docs proseframe-tests "

failed=()

pkg_args() {
  PKGS=()
  local c
  for c in "$@"; do PKGS[${#PKGS[@]}]="-p"; PKGS[${#PKGS[@]}]="$c"; done
}

metal_state=""
metal_ready() {
  [ "$(uname -s)" = "Darwin" ] || return 0
  if [ -z "$metal_state" ]; then
    if xcrun -sdk macosx metal --version >/dev/null 2>&1; then
      metal_state=ok
    else
      metal_state=missing
    fi
  fi
  [ "$metal_state" = ok ] && return 0
  echo "the Metal Toolchain is missing, so GPUI's shaders cannot compile. Install it with:" >&2
  echo "  xcodebuild -downloadComponent MetalToolchain" >&2
  if [ -n "${DEVELOPER_DIR-}" ]; then
    echo "  (or unset DEVELOPER_DIR=$DEVELOPER_DIR: xcrun looks for metal there, and the" >&2
    echo "  Command Line Tools have none)" >&2
  fi
  return 1
}

run_step() {
  local name="$1"
  shift
  printf '\n\033[1m==> %s\033[0m\n' "$name"
  if [ "${METAL_STEPS#* "$name" }" != "$METAL_STEPS" ] && ! metal_ready; then
    printf '\033[31mFAILED: %s\033[0m\n' "$name"
    failed+=("$name")
    return
  fi
  local start=$SECONDS
  if "$@"; then
    printf '\033[32mok: %s\033[0m (%ss)\n' "$name" "$((SECONDS - start))"
  else
    printf '\033[31mFAILED: %s\033[0m (%ss)\n' "$name" "$((SECONDS - start))"
    failed+=("$name")
  fi
}

with_skips() {
  local name="$1"
  shift
  local expected="ci/skips/$name.txt" log actual status
  log="$(mktemp -t skips.XXXXXX)"
  actual="$(mktemp -t skips.XXXXXX)"
  (
    export PROSEFRAME_SKIP_LOG="$log"
    "$@"
  )
  status=$?
  cut -f2,3 "$log" | sort -u >"$actual"
  echo "skips ($name): $(wc -l <"$actual" | tr -d ' ') tests passed without running, by reason:"
  cut -f2 "$actual" | sort | uniq -c | sort -rn
  if [ -n "${UPDATE_SKIPS-}" ]; then
    cp "$actual" "$expected"
    echo "wrote $expected"
  elif ! diff -u "$expected" "$actual"; then
    echo "the tests that skip ($name) are not the ones $expected lists" \
      "(- listed, + skipped now); if that is right, rerun with UPDATE_SKIPS=1" >&2
    status=1
  fi
  rm -f "$log" "$actual"
  return "$status"
}

checker_base() {
  local ref
  for ref in main origin/main; do
    if git rev-parse --verify -q "$ref^{commit}" >/dev/null; then
      git merge-base HEAD "$ref" 2>/dev/null
      return
    fi
  done
  return 1
}

self_test_due() {
  local step="$1" base
  shift
  [ "${CI-}" = true ] && return 0
  base="$(checker_base)" || return 0
  if [ -n "$(git diff --name-only "$base" -- "$@")" ] ||
    [ -n "$(git ls-files --others --exclude-standard -- "$@")" ]; then
    return 0
  fi
  echo "$step: self-test skipped, since $* did not change after ${base:0:10} (CI runs it)"
  return 1
}

ensure_lint_toolchain() {
  rustup run "$LINT_TOOLCHAIN" cargo clippy --version >/dev/null 2>&1 &&
    rustup run "$LINT_TOOLCHAIN" cargo fmt --version >/dev/null 2>&1 &&
    return 0
  rustup toolchain install "$LINT_TOOLCHAIN" --profile minimal \
    --component clippy --component rustfmt --no-self-update
}

step_deps() {
  if self_test_due deps crates/check-layering.sh; then
    crates/check-layering.sh --self-test || return 1
  fi
  crates/check-deps.sh
}

step_private_data() {
  if self_test_due private-data scripts/check-no-private-data.sh scripts/private-data-self-test.sh \
    crates/proseframe-examples/src/bin/document_text.rs; then
    scripts/check-no-private-data.sh --self-test || return 1
  fi
  scripts/check-no-private-data.sh
}

step_vocabulary() {
  if self_test_due vocabulary scripts/check-product-vocabulary.py; then
    scripts/check-product-vocabulary.py --self-test >/dev/null || return 1
  fi
  scripts/check-product-vocabulary.py
}

step_comments() {
  if self_test_due comments scripts/strip-comments.py scripts/testdata/strip-comments; then
    python3 -I scripts/strip-comments.py --self-test || return 1
  fi
  python3 -I scripts/strip-comments.py --check
}

step_guide_features() {
  if self_test_due guide-features scripts/check-guide-features.py; then
    python3 -I scripts/check-guide-features.py --self-test || return 1
  fi
  python3 -I scripts/check-guide-features.py
}

step_features() {
  local f
  echo "cargo check -p proseframe --no-default-features"
  cargo check -p proseframe --no-default-features || return 1
  for f in "${FEATURES[@]}"; do
    echo "cargo check -p proseframe --no-default-features --features $f"
    cargo check -p proseframe --no-default-features --features "$f" || return 1
  done
  echo "cargo check -p proseframe --features $FEATURES_ALL"
  cargo check -p proseframe --features "$FEATURES_ALL"
}

step_store_conformance() {
  echo "store suites, once, with PROSEFRAME_STORE=$UNREAD_STORE"
  env YRS_CHECK_CACHE=1 PROSEFRAME_STORE="$UNREAD_STORE" \
    cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --features automerge,yrs --lib -- store:: &&
    env YRS_CHECK_CACHE=1 PROSEFRAME_STORE="$UNREAD_STORE" \
      cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --features automerge,yrs --test 'store*'
}

step_test_headless() {
  with_skips test-headless headless_suites
}

HEADLESS_FEATURES=automerge,egui,hyphenation,reflow,skip-ink,proseframe-cosmic/default,proseframe-review/default

headless_suites() {
  local list t targets=()
  echo "cargo test ${AUTOMERGE_CHECKED[*]} -p proseframe-cosmic -p proseframe-review --features proseframe/default,proseframe/automerge,proseframe/egui,proseframe/reflow"
  cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe-cosmic -p proseframe-review \
    --features proseframe/default,proseframe/automerge,proseframe/egui,proseframe/reflow || return 1
  list="$(python3 -I scripts/test-targets.py proseframe "$HEADLESS_FEATURES" --except 'store*')" || return 1
  for t in $list; do targets[${#targets[@]}]="$t"; done
  local cargo=(cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --features "$HEADLESS_FEATURES")
  echo "${cargo[*]} --lib -- --skip store::"
  "${cargo[@]}" --lib -- --skip store:: || return 1
  echo "${cargo[*]} ${targets[*]}"
  "${cargo[@]}" "${targets[@]}" || return 1
  echo "${cargo[*]} --doc"
  "${cargo[@]}" --doc
}

step_it_debug_automerge() {
  echo "PROSEFRAME_STORE=automerge cargo test ${AUTOMERGE_CHECKED[*]} -p proseframe --features $HEADLESS_FEATURES --test it"
  env PROSEFRAME_STORE=automerge \
    cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --features "$HEADLESS_FEATURES" --test it
}

step_test_gpui() {
  local cargo=(cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --features automerge,gpui,reflow)
  "${cargo[@]}" --test 'gpui_*' &&
    "${cargo[@]}" --lib -- gpui::
}

drop_work_dir_on_ci() {
  [ "${CI-}" = true ] || return 0
  [ -d "$1" ] || return 0
  echo "CI: removing $1 ($(du -sh "$1" | cut -f1)), which no later step reads, to free the runner's disk"
  rm -rf "$1"
}

own_target_dir() {
  local target="${CARGO_TARGET_DIR:-$repo_root/target}"
  case "$target" in /*) ;; *) target="$repo_root/$target" ;; esac
  printf '%s/%s\n' "$target" "$1"
}

step_packaged_gpui() {
  ensure_lint_toolchain || return 1
  local status=0
  RUSTUP_TOOLCHAIN="$LINT_TOOLCHAIN" crates/check-packaged-gpui.sh || status=$?
  drop_work_dir_on_ci "$(own_target_dir packaged-gpui)"
  return "$status"
}

step_doctests() {
  cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --doc --features automerge &&
    cargo test "${AUTOMERGE_CHECKED[@]}" -p proseframe --doc --features "$FEATURES_ALL"
}

step_doc() {
  RUSTDOCFLAGS="-D warnings" cargo doc -p proseframe --features "$FEATURES_ALL" --no-deps &&
    RUSTDOCFLAGS="-D warnings" cargo doc -p proseframe --features automerge,gpui,egui,yrs,reflow --no-deps &&
    RUSTDOCFLAGS="-D warnings" cargo doc -p proseframe-cosmic -p proseframe-review --no-deps
}

step_package() {
  local staged links
  staged="$(git ls-files -s)" || {
    echo "git ls-files -s failed; tracked symbolic links were not checked" >&2
    return 1
  }
  links="$(printf '%s\n' "$staged" | awk -F'\t' '$1 ~ /^120000 / { print $2 }')"
  if [ -n "$links" ]; then
    echo "these tracked files are symbolic links, which cargo package follows:" >&2
    printf '  %s\n' $links >&2
    return 1
  fi
  local list
  list="$(cargo --color never package -p proseframe --list --allow-dirty 2>&1)" || {
    printf '%s\n' "$list" >&2
    return 1
  }
  local files bad
  files="$(printf '%s\n' "$list" | grep -vE '^(warning|help|note): |^ ' || true)"
  bad="$(
    printf '%s\n' "$files" | grep -E '^\.\./|^/|(^|/)fixtures/transcripts(/|$)'
    printf '%s\n' "$files" |
      grep -vE '^(src/|fonts/)|^(README\.md|LICENSE-MIT|LICENSE-APACHE|NOTICE|Cargo\.toml|Cargo\.toml\.orig|Cargo\.lock|\.cargo_vcs_info\.json)$'
    printf '%s\n' "$files" | grep -vE '^(Cargo\.toml\.orig|Cargo\.lock|\.cargo_vcs_info\.json)$' |
      perl -MCwd=realpath -ne 'BEGIN { $root = realpath("crates/proseframe") } chomp;
        my $real = realpath("crates/proseframe/$_");
        print "$_\n" unless defined $real && -f $real && index($real, "$root/") == 0'
  )"
  if [ -n "$bad" ]; then
    echo "cargo package -p proseframe would ship files it should not (outside the crate, from fixtures/transcripts, or not in the manifest's include):" >&2
    printf '%s\n' "$bad" >&2
    return 1
  fi
  echo "package: $(printf '%s\n' "$files" | wc -l | tr -d ' ') files, all included by the manifest and inside crates/proseframe"
}

step_msrv() {
  local status=0
  crates/check-msrv.sh || status=$?
  drop_work_dir_on_ci "${MSRV_TARGET_DIR:-$(own_target_dir msrv)}"
  return "$status"
}

step_clippy() {
  local log
  log="$(mktemp -t clippy.XXXXXX)"
  pkg_args "${CRATES[@]}" "${WINDOW_CRATES[@]}"
  ensure_lint_toolchain || return 1
  cargo "+$LINT_TOOLCHAIN" clippy "${PKGS[@]}" --color never --all-targets --features "$WINDOW_FEATURES" --message-format=short 2>&1 | tee "$log"
  local status=${PIPESTATUS[0]}
  if [ "$status" -ne 0 ]; then
    rm -f "$log"
    return "$status"
  fi

  local ours
  ours='^warning: `(proseframe|proseframe-cosmic|proseframe-review|proseframe-examples|proseframe-docs-tests)`'
  ours+='|^crates/(proseframe|proseframe-cosmic|proseframe-review|proseframe-examples|proseframe-docs-tests)/[^ ]*:[0-9]+:[0-9]+: (warning|error)'
  ours+='|^ *--> crates/(proseframe|proseframe-cosmic|proseframe-review|proseframe-examples|proseframe-docs-tests)/'
  if grep -nE "$ours" "$log"; then
    echo
    echo "clippy: the lines above are warnings in our crates; fix them." >&2
    rm -f "$log"
    return 1
  fi
  rm -f "$log"
  echo "clippy: clean for ${CRATES[*]} ${WINDOW_CRATES[*]}"
}

step_docs() {
  cargo test -p proseframe-docs-tests --doc &&
    cargo test -p proseframe-docs-tests --doc --no-default-features --features automerge,yrs,egui,gpui,reflow &&
    python3 scripts/check-proseframe-docs-links.py
}

step_proseframe_tests() {
  pkg_args $PROSEFRAME_FAMILY
  local cargo=(cargo test "${AUTOMERGE_CHECKED[@]}" "${PKGS[@]}" --features "$FAMILY_FEATURES")
  echo "${cargo[*]}"
  with_skips proseframe env YRS_CHECK_CACHE=1 "${cargo[@]}" &&
    python3 scripts/check-proseframe-docs-links.py
}

step_fmt() {
  pkg_args "${CRATES[@]}" "${WINDOW_CRATES[@]}"
  ensure_lint_toolchain || return 1
  cargo "+$LINT_TOOLCHAIN" fmt "${PKGS[@]}" --check
}

help_end="$(grep -n '^set -uo pipefail' "$0" | cut -d: -f1)"
case "${1-}" in
  --list)
    printf '%s\n' "${STEPS[@]}"
    echo
    echo "by name only (not in the default run):"
    printf '%s\n' "${EXTRA_STEPS[@]}"
    echo
    echo "groups:"
    for g in "${GROUP_NAMES[@]}"; do
      echo "$g: $(group_members "$g")"
    done
    exit 0
    ;;
  -h|--help) sed -n "2,$((help_end - 2))p" "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
esac

requested=()
for arg in "$@"; do
  if members="$(group_members "$arg")"; then
    case "$arg" in linux*) ci_groups_cover_steps || exit 2 ;; esac
    for m in $members; do requested[${#requested[@]}]="$m"; done
    continue
  fi
  requested[${#requested[@]}]="$arg"
done
if [ ${#requested[@]} -eq 0 ]; then
  requested=("${STEPS[@]}")
fi
selected=()
for m in "${requested[@]}"; do
  case " ${STEPS[*]} ${EXTRA_STEPS[*]} " in
    *" $m "*) ;;
    *) echo "ci/checks.sh: unknown step: $m (see --list)" >&2; exit 2 ;;
  esac
  case " ${selected[*]-} " in *" $m "*) continue ;; esac
  selected[${#selected[@]}]="$m"
done

for step in "${selected[@]}"; do
  case "$step" in
    deps) run_step "$step" step_deps ;;
    private-data) run_step "$step" step_private_data ;;
    vocabulary) run_step "$step" step_vocabulary ;;
    comments) run_step "$step" step_comments ;;
    guide-features) run_step "$step" step_guide_features ;;
    features) run_step "$step" step_features ;;
    store-conformance) run_step "$step" step_store_conformance ;;
    test-headless) run_step "$step" step_test_headless ;;
    test-gpui) run_step "$step" step_test_gpui ;;
    packaged-gpui) run_step "$step" step_packaged_gpui ;;
    doctests) run_step "$step" step_doctests ;;
    doc) run_step "$step" step_doc ;;
    package) run_step "$step" step_package ;;
    msrv) run_step "$step" step_msrv ;;
    clippy) run_step "$step" step_clippy ;;
    fmt) run_step "$step" step_fmt ;;
    docs) run_step "$step" step_docs ;;
    proseframe-tests) run_step "$step" step_proseframe_tests ;;
    it-debug-automerge) run_step "$step" step_it_debug_automerge ;;
    *) echo "ci/checks.sh: unknown step: $step (see --list)" >&2; exit 2 ;;
  esac
done

echo
if [ ${#failed[@]} -eq 0 ]; then
  printf '\033[32mall checks passed: %s\033[0m\n' "${selected[*]}"
  exit 0
fi
printf '\033[31mfailed: %s\033[0m\n' "${failed[*]}"
exit 1
