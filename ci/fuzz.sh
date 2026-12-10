#!/usr/bin/env bash
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

export PROPTEST_CASES="${1-${PROPTEST_CASES-1000}}"
export PROPTEST_RNG_SEED="${PROPTEST_RNG_SEED-$(od -An -N4 -tu4 /dev/urandom | tr -d ' ')}"
export PROPS_CASES="$PROPTEST_CASES"
export PROPS_SEED="$PROPTEST_RNG_SEED"
export PROSEFRAME_SWEEP="${PROSEFRAME_SWEEP-$((PROPTEST_CASES / 5 > 0 ? PROPTEST_CASES / 5 : 1))}"
export PROSEFRAME_SWEEP_FROM="${PROSEFRAME_SWEEP_FROM-$PROPTEST_RNG_SEED}"
stores="${STORES-automerge}"
sweep_stores="${SWEEP_STORES-automerge yrs}"
only="${ONLY-}"

crate=crates/proseframe
features=(--features automerge,yrs,egui)
proseframe=(cargo test -p proseframe "${features[@]}")

fail_early() {
  printf '\033[31mci/fuzz.sh: %s\033[0m\n' "$*" >&2
  exit 1
}

wanted() {
  [ -z "$only" ] && return 0
  case " $only " in *" $1 "*) return 0 ;; esac
  return 1
}

echo "checking that every test target the sweep names exists, and building them"
"${proseframe[@]}" --no-run --lib --test it --test store ||
  fail_early "a proseframe test target is missing or does not build"

list() {
  "$@" -- --list --format=terse 2>/dev/null | sed -n 's/: test$//p'
}

list_ignored() {
  "$@" -- --list --format=terse --ignored 2>/dev/null | sed -n 's/: test$//p'
}

it_tests="$(list "${proseframe[@]}" --test it)"
store_sweeps="$(list_ignored "${proseframe[@]}" --test store | grep '_sweep$' || true)"
lib_tests="$(list "${proseframe[@]}" --lib)"

modules=()
lib_modules=()
for f in $(git ls-files "$crate/tests" "$crate/src" | grep '\.rs$'); do
  grep -q 'proptest!' "$f" || continue
  case "$f" in
    "$crate"/src/*)
      m="${f#"$crate"/src/}"
      m="${m%.rs}"
      m="${m%/mod}"
      lib_modules+=("${m//\//::}")
      continue
      ;;
  esac
  m="${f#"$crate"/tests/}"
  m="${m%.rs}"
  m="${m%/mod}"
  case "$m" in
    store/* | gpui_front_end/*) fail_early "$f holds properties in a test binary this script does not run; add it" ;;
    */*) modules+=("${m//\//::}") ;;
    *) fail_early "$f holds properties in a test binary of its own; add it to this script" ;;
  esac
done
[ ${#modules[@]} -gt 0 ] || fail_early "no property modules found under $crate/tests"

names_in() {
  local tests="$1" prefix="$2"
  printf '%s\n' "$tests" | grep "^${prefix}::" || true
}

names_for() {
  local tests="$1" prefix="$2" found
  found="$(names_in "$tests" "$prefix")"
  [ -n "$found" ] || return 1
  printf '%s\n' "$found"
}

for m in "${modules[@]}"; do
  names_for "$it_tests" "$m" >/dev/null || fail_early "proseframe's it binary lists no tests under $m::"
done
for m in "${lib_modules[@]}"; do
  names_for "$lib_tests" "$m" >/dev/null || fail_early "proseframe's unit tests list none under $m::"
done
for s in $sweep_stores; do
  printf '%s\n' "$store_sweeps" | grep -q "^$s::" || fail_early "proseframe's store binary lists no ignored _sweep test for $s"
done

failed=()
timings=()

run() {
  local label="$1" started ended
  shift
  printf '\n\033[1m==> %s\033[0m\n' "$label"
  started=$(date +%s)
  if ! "$@"; then
    printf '\033[31mFAILED: %s\033[0m\n' "$label"
    failed+=("$label")
  fi
  ended=$(date +%s)
  timings+=("$((ended - started))s  $label")
}

exact_args() {
  EXACT=()
  local n
  while IFS= read -r n; do
    EXACT[${#EXACT[@]}]="$n"
  done
}

echo "PROPTEST_RNG_SEED=$PROPTEST_RNG_SEED PROPTEST_CASES=$PROPTEST_CASES (also PROPS_SEED, PROPS_CASES)"
echo "PROSEFRAME_SWEEP_FROM=$PROSEFRAME_SWEEP_FROM PROSEFRAME_SWEEP=$PROSEFRAME_SWEEP"
echo "stores: $stores; sweeps on: $sweep_stores"
echo "it modules: ${modules[*]}"
echo "unit-test modules: ${lib_modules[*]}"

if wanted it; then
  for store in $stores; do
    for m in "${modules[@]}"; do
      exact_args < <(names_in "$it_tests" "$m")
      run "it $m on $store" env PROSEFRAME_STORE="$store" \
        "${proseframe[@]}" --test it -- --exact "${EXACT[@]}"
    done
  done
fi

if wanted lib; then
  for m in "${lib_modules[@]}"; do
    exact_args < <(names_in "$lib_tests" "$m")
    run "unit tests $m" "${proseframe[@]}" --lib -- --exact "${EXACT[@]}"
  done
fi

if wanted sweeps; then
  for s in $sweep_stores; do
    exact_args < <(printf '%s\n' "$store_sweeps" | grep "^$s::")
    run "$s conformance sweeps" env YRS_CHECK_CACHE=1 \
      "${proseframe[@]}" --test store -- --ignored --exact "${EXACT[@]}"
  done
fi

echo
echo "time per suite:"
printf '  %s\n' "${timings[@]}"
saved="$(git status --porcelain --untracked-files=all -- "$crate/**/*.proptest-regressions")"
if [ -n "$saved" ]; then
  echo "saved failing cases (commit them, and fix what they find):"
  printf '%s\n' "$saved"
fi
if [ ${#failed[@]} -eq 0 ]; then
  printf '\033[32mfuzz: nothing found (PROPTEST_RNG_SEED=%s)\033[0m\n' "$PROPTEST_RNG_SEED"
  exit 0
fi
printf '\033[31mfuzz: failed: %s\033[0m\n' "${failed[*]}"
echo "the same cases again: PROPTEST_RNG_SEED=$PROPTEST_RNG_SEED PROSEFRAME_SWEEP_FROM=$PROSEFRAME_SWEEP_FROM PROSEFRAME_SWEEP=$PROSEFRAME_SWEEP ci/fuzz.sh $PROPTEST_CASES"
exit 1
