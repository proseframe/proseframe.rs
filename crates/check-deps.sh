#!/usr/bin/env bash
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
crate="$here/proseframe"

fail() {
  echo "error: $*" >&2
  exit 1
}

family() {
  case "$1" in
    automerge) echo '^automerge$' ;;
    yrs) echo '^yrs$' ;;
    gpui) echo '^gpui([-_].*)?$' ;;
    egui) echo '^(egui|eframe|epaint|emath|ecolor)([-_].*)?$' ;;
    *) fail "no family $1" ;;
  esac
}
FAMILIES="automerge yrs gpui egui"

graph() {
  local manifest="$1" pkg="$2"
  shift 2
  local names
  if ! names="$(cargo tree --manifest-path "$manifest" -p "$pkg" --target all \
      --prefix none "$@" 2>/dev/null | awk '{print $1}' | sort -u)"; then
    fail "cargo tree -p $pkg $* failed; cannot check the resolved graph"
  fi
  [ -n "$names" ] || fail "cargo tree -p $pkg $* produced nothing; cannot check the resolved graph"
  printf '%s\n' "$names"
}

features="$(cargo metadata --manifest-path "$crate/Cargo.toml" --no-deps \
    --format-version 1 2>/dev/null | python3 -c '
import json, sys
meta = json.load(sys.stdin)
pkg = next(p for p in meta["packages"] if p["name"] == "proseframe")
feats = pkg["features"]
print(" ".join(sorted(feats)))
print(" ".join(sorted(feats.get("default", []))))
')" || fail "cargo metadata for proseframe failed; cannot check its features"
all_features="$(printf '%s\n' "$features" | sed -n 1p)"
default_features="$(printf '%s\n' "$features" | sed -n 2p)"
if [ "$all_features" != "automerge default egui gpui gpui-crates gpui-fork-runs hyphenation internals reflow skip-ink testing yrs" ]; then
  fail "proseframe's features are '$all_features', not 'automerge default egui gpui gpui-crates gpui-fork-runs hyphenation internals reflow skip-ink testing yrs'"
fi
if [ -n "$default_features" ]; then
  fail "proseframe's default features are '$default_features', not empty"
fi
echo "ok: proseframe's features are automerge, yrs, gpui, gpui-crates, gpui-fork-runs, egui, hyphenation, reflow, skip-ink, testing and internals, none on by default"

members="$(cd "$here/.." && cargo metadata --format-version 1 --no-deps 2>/dev/null | python3 -c '
import json, sys
meta = json.load(sys.stdin)
print(" ".join(sorted(p["name"] for p in meta["packages"] if p["id"] in meta["workspace_members"])))
')" || fail "cargo metadata failed; cannot list the workspace"

TESTING_ALLOWED="proseframe-cosmic proseframe-review proseframe-examples proseframe-docs-tests"
INTERNALS_ALLOWED="proseframe-cosmic proseframe-review proseframe-docs-tests"
INTERNALS_THROUGH="proseframe-examples"
testing_resolved=""
internals_any=""
for member in $members; do
  normal="$(cd "$here/.." && cargo tree -p "$member" -e normal,build,features -i proseframe --target all --prefix none 2>/dev/null || true)"
  with_dev="$(cd "$here/.." && cargo tree -p "$member" -e normal,build,dev,features -i proseframe --target all --prefix none 2>/dev/null || true)"
  if grep -qF 'proseframe feature "testing"' <<<"$normal"; then
    testing_resolved="$testing_resolved$member
"
  fi
  if grep -qF 'proseframe feature "internals"' <<<"$with_dev"; then
    internals_any="$internals_any$member
"
  fi
done
internals_outside="$(printf '%s\n' "$internals_any" |
  grep -v -x -e '' -e proseframe $(printf -- '-e %s ' $INTERNALS_ALLOWED $INTERNALS_THROUGH) || true)"
[ -z "$internals_outside" ] ||
  fail "internals: $(printf '%s' "$internals_outside" | tr '\n' ' ') turn on proseframe's internals (cargo tree -e normal,build,dev,features -i proseframe). It opens the model document, the editor and the test host to Proseframe's own suites only: a test drives a document through the handle, Host::read, press, compose and the view's doors, with testing."
for through in $INTERNALS_THROUGH; do
  ! grep -qF '"internals"' "$here/$through/Cargo.toml" ||
    fail "internals: $through names proseframe's internals in its manifest; it may reach it only through proseframe-cosmic and proseframe-review"
done
echo "ok: internals: only proseframe's own tests and $INTERNALS_ALLOWED turn on proseframe's internals ($INTERNALS_THROUGH through proseframe-cosmic and proseframe-review)"
testing_outside="$(printf '%s\n' "$testing_resolved" |
  grep -v -x -e '' -e proseframe $(printf -- '-e %s ' $TESTING_ALLOWED) || true)"
[ -z "$testing_outside" ] ||
  fail "testing: $(printf '%s' "$testing_outside" | tr '\n' ' ') turn on proseframe's testing outside their tests (cargo tree -e normal,build,features -i proseframe). It lends the front-end reach-ins to tests only: put it in [dev-dependencies]."
echo "ok: testing: only $TESTING_ALLOWED turn on proseframe's testing in their normal and build graph"

bare="$(graph "$crate/Cargo.toml" proseframe --no-default-features -e normal,build)"
for fam in $FAMILIES; do
  found="$(printf '%s\n' "$bare" | grep -E "$(family "$fam")" || true)"
  if [ -n "$found" ]; then
    fail "proseframe without default features depends on $(printf '%s' "$found" | tr '\n' ' ')"
  fi
done
echo "ok: proseframe without default features has no store and no UI framework in its graph"

for feature in automerge yrs gpui gpui-crates egui hyphenation reflow skip-ink testing internals; do
  with="$(graph "$crate/Cargo.toml" proseframe --no-default-features --features "$feature" -e normal,build)"
  added="$(comm -13 <(printf '%s\n' "$bare") <(printf '%s\n' "$with"))"
  for fam in $FAMILIES; do
    found="$(printf '%s\n' "$added" | grep -E "$(family "$fam")" || true)"
    if [ "$fam" = "${feature%-crates}" ]; then
      [ -n "$found" ] || fail "the $feature feature does not add $fam to the graph"
    elif [ -n "$found" ]; then
      fail "the $feature feature adds $(printf '%s' "$found" | tr '\n' ' ')"
    fi
  done
  if { [ "$feature" = testing ] || [ "$feature" = internals ] || [ "$feature" = reflow ]; } && [ -n "$added" ]; then
    fail "the $feature feature adds $(printf '%s' "$added" | tr '\n' ' ')"
  fi
  echo "ok: the $feature feature adds only what its name says"
done

code_grep() {
  local rx="$1"
  shift
  grep -rnE "$rx" "$@" 2>/dev/null | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' | cut -d: -f1 | sort -u || true
}

model_adapter="$(code_grep 'store::automerge|AutomergeStore|feature[[:space:]]*=[[:space:]]*"automerge"' \
    "$crate/src/model" | grep -vE '/src/model/mod\.rs$' || true)"
if [ -n "$model_adapter" ]; then
  fail "src/model names the Automerge adapter or feature outside mod.rs: $(printf '%s' "$model_adapter" | tr '\n' ' ')"
fi
model_yrs="$(code_grep 'store::yrs|YrsStore|feature[[:space:]]*=[[:space:]]*"yrs"' \
    "$crate/src/model" | grep -vE '/src/model/testing\.rs$' || true)"
if [ -n "$model_yrs" ]; then
  fail "src/model names the Yrs adapter or feature outside testing.rs: $(printf '%s' "$model_yrs" | tr '\n' ' ')"
fi
echo "ok: only src/model/mod.rs names the Automerge adapter, only src/model/testing.rs the Yrs adapter"

above="$(code_grep 'store::(automerge|yrs)|AutomergeStore|YrsStore' \
    "$crate/src/engine" "$crate/src/view" "$crate/src/gpui" "$crate/src/egui")"
if [ -n "$above" ]; then
  fail "a module above the model names a store adapter: $(printf '%s' "$above" | tr '\n' ' ')"
fi
yrs_named="$(code_grep 'feature[[:space:]]*=[[:space:]]*"yrs"' "$crate/src" \
    | grep -vE '/src/store/|/src/model/testing\.rs$' || true)"
if [ -n "$yrs_named" ]; then
  fail "the yrs feature is named outside src/store and src/model/testing.rs: $(printf '%s' "$yrs_named" | tr '\n' ' ')"
fi
for fe in gpui-crates egui; do
  named="$(code_grep "feature[[:space:]]*=[[:space:]]*\"$fe\"" "$crate/src" \
      | grep -vE '/src/lib\.rs$' || true)"
  if [ -n "$named" ]; then
    fail "the $fe feature is named outside src/lib.rs: $(printf '%s' "$named" | tr '\n' ' ')"
  fi
done
named="$(code_grep 'feature[[:space:]]*=[[:space:]]*"gpui"' "$crate/src" \
    | grep -vE '/src/gpui/' || true)"
if [ -n "$named" ]; then
  fail "the gpui feature is named outside src/gpui: $(printf '%s' "$named" | tr '\n' ' ')"
fi
if [ -n "$(code_grep '(crate|super)::(super::)*egui\b|\begui::' "$crate/src/gpui")" ]; then
  fail "src/gpui names egui"
fi
if [ -n "$(code_grep '(crate|super)::(super::)*gpui\b|\bgpui::' "$crate/src/egui")" ]; then
  fail "src/egui names gpui"
fi
echo "ok: no module above the model names an adapter; the front ends are named only by src/lib.rs (gpui only by src/gpui) and never by each other"

for repo_only in proseframe-cosmic proseframe-review proseframe-examples; do
  manifest="$here/$repo_only/Cargo.toml"
  [ -f "$manifest" ] || fail "$repo_only has no manifest"
  publish="$(cargo metadata --manifest-path "$manifest" --no-deps --format-version 1 2>/dev/null \
      | python3 -c '
import json, sys
name = sys.argv[1]
meta = json.load(sys.stdin)
pkg = next(p for p in meta["packages"] if p["name"] == name)
print(pkg["publish"])
' "$repo_only")" || fail "cargo metadata for $repo_only failed"
  [ "$publish" = "[]" ] || fail "$repo_only must have publish = false"
done
lib_graph="$(graph "$crate/Cargo.toml" proseframe --all-features -e normal,build)"
for repo_only in proseframe-cosmic proseframe-review proseframe-examples; do
  if grep -qxF "$repo_only" <<<"$lib_graph"; then
    fail "proseframe depends on $repo_only, which is repository-only (a dev-dependency at most)"
  fi
done
ext_graph="$(graph "$here/proseframe-review/Cargo.toml" proseframe-review -e all)"
for fam in gpui egui; do
  found="$(printf '%s\n' "$ext_graph" | grep -E "$(family "$fam")" || true)"
  [ -z "$found" ] || fail "proseframe-review depends on $(printf '%s' "$found" | tr '\n' ' ')"
done
for dep in proseframe-cosmic cosmic-text tiny-skia; do
  if grep -qxF "$dep" <<<"$ext_graph"; then
    fail "proseframe-review depends on $dep"
  fi
done
cosmic_graph="$(graph "$here/proseframe-cosmic/Cargo.toml" proseframe-cosmic -e all)"
for fam in gpui egui; do
  found="$(printf '%s\n' "$cosmic_graph" | grep -E "$(family "$fam")" || true)"
  [ -z "$found" ] || fail "proseframe-cosmic depends on $(printf '%s' "$found" | tr '\n' ' ')"
done
echo "ok: proseframe-cosmic, proseframe-review and proseframe-examples are unpublished and not in the crate's graph; the first two name no front end"

for c in proseframe proseframe-cosmic proseframe-review proseframe-examples proseframe-docs-tests; do
  manifest="$here/$c/Cargo.toml"
  if grep -qiE "^\s*\"?meaning[-_a-z0-9]*\"?\s*=|^\s*\[(dev-)?dependencies\.meaning" "$manifest"; then
    fail "$manifest must not depend on a Meaning crate"
  fi
  if grep -rqE "^\s*(pub\s+)?(use|extern crate)\s+meaning_" \
      "$here/$c/src" "$here/$c/tests" "$here/$c/examples" 2>/dev/null; then
    fail "$c must not reference a Meaning crate"
  fi
done
echo "ok: no crate here depends on a Meaning crate"

"$here/check-layering.sh"
