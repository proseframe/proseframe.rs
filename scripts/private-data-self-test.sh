#!/usr/bin/env bash

set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

no_build=0
case "${1-}" in
  "") ;;
  --no-build) no_build=1 ;;
  *) echo "--self-test: unknown argument: $1 (only --no-build)" >&2; exit 2 ;;
esac

CANARY="zarquon bellwether flimsy canary sequence"

PRIV="fixtures/transcripts"

CASES="crates/import-parser/cases"
CASE_TXT="$CASES/harbor notes.txt"
CASE_DOCX="$CASES/harbor interview.docx"
have_zip=0
command -v zip >/dev/null 2>&1 && have_zip=1

work="$(mktemp -d "${TMPDIR:-/tmp}/cnpd-selftest.XXXXXX")"
trap 'chmod -R u+rwX "$work" 2>/dev/null; rm -rf "$work"' EXIT
sandbox="$work/repo"

passes=0
failures=0

make_docx() {
  local out="$1" body="$2" d
  shift 2
  d="$(mktemp -d "$work/docx.XXXXXX")"
  mkdir -p "$d/word" "$d/_rels"
  printf '<?xml version="1.0"?><Types/>\n' > "$d/[Content_Types].xml"
  printf '<?xml version="1.0"?><Relationships/>\n' > "$d/_rels/.rels"
  printf '<?xml version="1.0"?><w:document><w:body>%s</w:body></w:document>\n' "$body" \
    > "$d/word/document.xml"
  while [ $# -ge 2 ]; do
    mkdir -p "$d/$(dirname "$1")"
    printf '%s' "$2" > "$d/$1"
    shift 2
  done
  rm -f "$out"
  mkdir -p "$(dirname "$out")"
  ( cd "$d" && zip -q -r -9 "$out" . )
}
para() { printf '<w:p><w:r><w:t>%s</w:t></w:r></w:p>' "$1"; }

build_sandbox() {
  chmod -R u+rwX "$sandbox" 2>/dev/null
  rm -rf "$sandbox"
  mkdir -p "$sandbox/scripts" "$sandbox/$PRIV" "$sandbox/docs" "$sandbox/assets"
  cp "$repo_root/scripts/check-no-private-data.sh" "$sandbox/scripts/"
  mkdir -p "$sandbox/ci"
  printf 'import-parser\n' > "$sandbox/ci/app-crates.txt"
  printf '%s\n' "$CASES" > "$sandbox/scripts/private-data-case-folders.txt"
  : > "$sandbox/$PRIV/.gitignore"
  printf 'A drystone wall is built without mortar.\n' > "$sandbox/docs/notes.md"
  printf '{"x":1}\n{"x":2}\n' > "$sandbox/docs/trace.jsonl"
  perl -e 'print pack("C*", 0x89, 0x50, 0x4e, 0x47, 0, 1, 2, 3) x 32' > "$sandbox/assets/blob.png"
  mkdir -p "$sandbox/$CASES"
  printf 'Ana: How long have you fished here?\nRowan: Since the new pier.\n' > "$sandbox/$CASE_TXT"
  if [ "$have_zip" -eq 1 ]; then
    make_docx "$sandbox/$CASE_DOCX" "$(para 'Ana: How long have you fished here?')$(para 'Rowan: Since the new pier.')"
  fi
  {
    echo "# hashed; see the guard's header"
    printf '%s\n' "$CANARY" | "$repo_root/scripts/check-no-private-data.sh" --hash
  } > "$sandbox/scripts/private-data-denylist.txt"
  git -C "$sandbox" init -q
  git -C "$sandbox" add -A
  ( cd "$sandbox" && bash scripts/check-no-private-data.sh --bless-binaries >/dev/null ) || return 1
  git -C "$sandbox" add -A
}

run_case() {
  local name="$1" expect="$2" needle="${3-}"
  local mode=""
  if [ "${CASE_STAGED-}" = "1" ]; then
    mode="--staged"
  else
    git -C "$sandbox" add -A >/dev/null 2>&1
  fi
  local out status
  out="$( cd "$sandbox" && PATH="${CASE_PATH:-$PATH}" CNPD_AUTOMERGE_DUMPER="${DUMPER:-}" bash scripts/check-no-private-data.sh $mode 2>&1 )"
  status=$?
  local ok=1 why=""
  if [ "$expect" = "fail" ]; then
    [ "$status" -ne 0 ] || { ok=0; why="exited 0"; }
    case "$out" in *clean*) ok=0; why="$why; printed \"clean\"" ;; esac
  else
    [ "$status" -eq 0 ] || { ok=0; why="exited $status"; }
  fi
  if [ -n "$needle" ] && [ "${out#*"$needle"}" = "$out" ]; then
    ok=0; why="$why; expected the message to mention \"$needle\""
  fi
  if [ "$ok" -eq 1 ]; then
    printf '  \033[32mok\033[0m     %s (expected %s, got exit %d)\n' "$name" "$expect" "$status"
    passes=$((passes + 1))
  else
    printf '  \033[31mFAILED\033[0m %s: %s\n' "$name" "${why# ; }"
    printf '%s\n' "$out" | sed 's/^/         | /'
    failures=$((failures + 1))
  fi
}

skip_case() {
  printf '  \033[33mskip\033[0m   %s: %s\n' "$1" "$2"
}

note_compression() {
  if grep -qa "zarquon" "$1"; then
    printf '         (note: %s stored the phrase in the clear; the case still\n' "$(basename "$1")"
    printf '          only passes through the extractor, since a container is never text-scanned)\n'
  else
    printf '         (%s is compressed: the phrase is nowhere in its bytes)\n' "$(basename "$1")"
  fi
}

echo "check-no-private-data --self-test: every way the guard can be stopped from looking"
echo

build_sandbox || { echo "could not build the sandbox" >&2; exit 1; }
run_case "a clean tree passes" pass "clean"

build_sandbox
printf '# nothing here\n' > "$sandbox/scripts/private-data-denylist.txt"
run_case "an empty denylist fails" fail "has no entries"

build_sandbox
printf '# hashed\n3 not-a-hash also-not\n' > "$sandbox/scripts/private-data-denylist.txt"
run_case "a malformed denylist line fails" fail "line 2"

build_sandbox
rm -f "$sandbox/scripts/private-data-denylist.txt"
run_case "a missing denylist fails" fail "missing"

build_sandbox
printf 'Some prose. %s. More prose.\n' "$CANARY" >> "$sandbox/docs/notes.md"
run_case "a denylisted phrase in a text file fails" fail "denylisted sequence"

build_sandbox
if command -v zip >/dev/null 2>&1; then
  mkdir -p "$work/docx/word" "$work/docx/_rels"
  printf '<?xml version="1.0"?><w:document><w:body><w:p><w:r><w:t>%s</w:t></w:r></w:p></w:body></w:document>\n' \
    "$CANARY" > "$work/docx/word/document.xml"
  printf '<?xml version="1.0"?><Types/>\n' > "$work/docx/[Content_Types].xml"
  ( cd "$work/docx" && zip -q -r -9 "$sandbox/docs/report.docx" . )
  note_compression "$sandbox/docs/report.docx"
  run_case "a denylisted phrase inside a .docx fails" fail "extracted from these containers"
else
  skip_case "a denylisted phrase inside a .docx fails" "zip is not on PATH"
fi

DUMPER=""
build_sandbox
if [ "$no_build" -eq 1 ]; then
  skip_case "a denylisted phrase inside an .automerge fails" "--no-build"
elif ! command -v cargo >/dev/null 2>&1; then
  skip_case "a denylisted phrase inside an .automerge fails" "cargo is not on PATH"
else
  echo "  ...     building the document_text tool (cargo build -p proseframe-examples --no-default-features --bin document_text)"
  if cargo build -q -p proseframe-examples --no-default-features --bin document_text 2>"$work/build.log"; then
    DUMPER="${CARGO_TARGET_DIR:-$repo_root/target}/debug/document_text"
    perl -e 'print "Stone upon stone the wall goes up along the hillside.\n" for 1..400' \
      > "$work/canary.txt"
    printf '%s\n' "$CANARY" >> "$work/canary.txt"
    if [ -x "$DUMPER" ] && "$DUMPER" --lines "$work/canary.txt" "$sandbox/docs/saved.automerge" >/dev/null; then
      note_compression "$sandbox/docs/saved.automerge"
      run_case "a denylisted phrase inside an .automerge fails" fail "extracted from these containers"
    else
      skip_case "a denylisted phrase inside an .automerge fails" "document_text could not write one"
    fi
  else
    skip_case "a denylisted phrase inside an .automerge fails" "the document_text tool did not build"
  fi
fi

build_sandbox
perl -e 'print pack("C*", 0, 1, 2, 3, 255) x 16' > "$sandbox/assets/unreviewed.bin"
run_case "an unlisted binary fails" fail "not in"

build_sandbox
perl -e 'print pack("C*", 0, 9, 9, 9) x 16' > "$sandbox/assets/blob.png"
run_case "a changed binary fails" fail "changed since they were reviewed"

build_sandbox
rm -f "$sandbox/scripts/tracked-binaries.sha256"
run_case "a missing binary allowlist fails" fail "unreviewed"

build_sandbox
if command -v zip >/dev/null 2>&1 && command -v unzip >/dev/null 2>&1; then
  mkdir -p "$work/docx2/word"
  printf '<?xml version="1.0"?><w:document><w:t>harmless</w:t></w:document>\n' \
    > "$work/docx2/word/document.xml"
  ( cd "$work/docx2" && zip -q -r -9 "$sandbox/docs/plain.docx" . )
  git -C "$sandbox" add -A
  ( cd "$sandbox" && bash scripts/check-no-private-data.sh --bless-binaries >/dev/null )
  git -C "$sandbox" add -A
  mkdir -p "$work/bin"
  for t in bash sh env git perl sed awk grep sort join mktemp rm cat head tail chmod ls dirname basename comm tr; do
    p="$(command -v "$t" 2>/dev/null)" && ln -sf "$p" "$work/bin/$t"
  done
  out="$( cd "$sandbox" && PATH="$work/bin" CNPD_AUTOMERGE_DUMPER="" bash scripts/check-no-private-data.sh 2>&1 )"
  status=$?
  if [ "$status" -ne 0 ] && [ "${out#*not on PATH}" != "$out" ]; then
    printf '  \033[32mok\033[0m     a missing tool (unzip) fails (expected fail, got exit %d)\n' "$status"
    passes=$((passes + 1))
  else
    printf '  \033[31mFAILED\033[0m a missing tool (unzip) fails\n'
    printf '%s\n' "$out" | sed 's/^/         | /'
    failures=$((failures + 1))
  fi
else
  skip_case "a missing tool (unzip) fails" "zip/unzip are not both on PATH"
fi

build_sandbox
if [ "$(id -u)" = "0" ]; then
  skip_case "an unreadable tracked file fails" "running as root, which can read it anyway"
else
  chmod 000 "$sandbox/docs/notes.md"
  run_case "an unreadable tracked file fails" fail "cannot read"
  chmod 644 "$sandbox/docs/notes.md"
fi

build_sandbox
printf 'anything at all\n' > "$sandbox/$PRIV/leaked.txt"
run_case "a tracked file under the private directory fails" fail "only .gitignore may be"

build_sandbox
printf 'The notes are in %s/leaked.txt.\n' "$PRIV" >> "$sandbox/docs/notes.md"
run_case "a tracked file naming a file under the private directory fails" fail "name a file under"

build_sandbox
mkdir -p "$work/gitshim"
real_git="$(command -v git)"
cat > "$work/gitshim/git" <<SHIM
#!/bin/sh
if [ "\$1" = grep ]; then echo "fatal: simulated git grep failure" >&2; exit 2; fi
exec "$real_git" "\$@"
SHIM
chmod +x "$work/gitshim/git"
CASE_PATH="$work/gitshim:$PATH"
run_case "a git grep that fails (exit 2) fails" fail "git grep failed"
CASE_PATH=""

build_sandbox
ln -s "../$PRIV" "$sandbox/docs/data"
run_case "a tracked symbolic link fails" fail "symbolic links"

commit_sandbox() {
  build_sandbox || return 1
  git -C "$sandbox" -c user.name=selftest -c user.email=selftest@invalid \
    commit -q -m base >/dev/null
}
CASE_STAGED=1

commit_sandbox
printf 'Another line about walls.\n' >> "$sandbox/docs/notes.md"
git -C "$sandbox" add docs/notes.md
run_case "--staged: a clean staged change passes" pass "staged changes clean"

commit_sandbox
cp "$sandbox/docs/notes.md" "$work/notes.clean"
printf 'Some prose. %s.\n' "$CANARY" >> "$sandbox/docs/notes.md"
git -C "$sandbox" add docs/notes.md
cp "$work/notes.clean" "$sandbox/docs/notes.md"
run_case "--staged: a phrase in the index but not on disk fails" fail "denylisted sequence"

commit_sandbox
printf 'Some prose. %s.\n' "$CANARY" >> "$sandbox/docs/notes.md"
run_case "--staged: a phrase on disk but not staged passes" pass "staged changes clean"

commit_sandbox
perl -e 'print pack("C*", 0, 1, 2, 3, 255) x 16' > "$sandbox/assets/unreviewed.bin"
git -C "$sandbox" add assets/unreviewed.bin
run_case "--staged: an unlisted binary fails" fail "--bless-binaries"
if grep -q unreviewed.bin "$sandbox/scripts/tracked-binaries.sha256"; then
  printf '  \033[31mFAILED\033[0m --staged blessed the binary it rejected\n'
  failures=$((failures + 1))
fi

( cd "$sandbox" && bash scripts/check-no-private-data.sh --bless-binaries >/dev/null )
git -C "$sandbox" add scripts/tracked-binaries.sha256
run_case "--staged: a binary blessed and staged with its list passes" pass "staged changes clean"

commit_sandbox
perl -e 'print pack("C*", 0, 9, 9, 9) x 16' > "$sandbox/assets/blob.png"
git -C "$sandbox" add assets/blob.png
run_case "--staged: a changed binary fails" fail "changed since they were reviewed"

commit_sandbox
git -C "$sandbox" rm -q assets/blob.png
run_case "--staged: a deleted binary still listed fails" fail "no longer tracked binaries"

commit_sandbox
printf 'anything at all\n' > "$sandbox/$PRIV/leaked.txt"
git -C "$sandbox" add -f "$PRIV/leaked.txt"
run_case "--staged: a staged file under the private directory fails" fail "only .gitignore may be"

commit_sandbox
ln -s "../$PRIV" "$sandbox/docs/data"
git -C "$sandbox" add docs/data
run_case "--staged: a staged symbolic link fails" fail "symbolic links"

commit_sandbox
if command -v zip >/dev/null 2>&1; then
  rm -rf "$work/docx3"
  mkdir -p "$work/docx3/word"
  printf '<?xml version="1.0"?><w:document><w:t>%s</w:t></w:document>\n' "$CANARY" \
    > "$work/docx3/word/document.xml"
  ( cd "$work/docx3" && zip -q -r -9 "$sandbox/docs/staged.docx" . )
  ( cd "$sandbox" && bash scripts/check-no-private-data.sh --bless-binaries >/dev/null )
  git -C "$sandbox" add docs/staged.docx scripts/tracked-binaries.sha256
  rm -f "$sandbox/docs/staged.docx"
  run_case "--staged: a phrase inside a staged .docx fails" fail "extracted from these containers"
else
  skip_case "--staged: a phrase inside a staged .docx fails" "zip is not on PATH"
fi

CASE_STAGED=""

build_sandbox
run_case "clean cases (a .txt and a .docx) pass" pass "clean"
if grep -q "harbor interview" "$sandbox/scripts/tracked-binaries.sha256"; then
  printf '  \033[31mFAILED\033[0m --bless-binaries pinned a .docx case whose parts are all read\n'
  failures=$((failures + 1))
fi

build_sandbox
printf 'Rowan: %s, I said.\n' "$CANARY" >> "$sandbox/$CASE_TXT"
run_case "a denylisted phrase in a .txt case fails" fail "$CASE_TXT"

build_sandbox
mkdir -p "$sandbox/crates/import-parser/src"
printf '// %s\n' "$CANARY" > "$sandbox/crates/import-parser/src/lib.rs"
run_case "the phrase elsewhere in an app crate is still not read" pass "clean"

build_sandbox
printf 'Copied from %s/leaked.txt\n' "$PRIV" >> "$sandbox/$CASE_TXT"
run_case "a case naming a file under the private directory fails" fail "case files name a file under"

build_sandbox
rm -rf "$sandbox/$CASES"
mkdir -p "$sandbox/crates/import-parser/tests"
printf 'kept so the crate is not empty\n' > "$sandbox/crates/import-parser/tests/note.txt"
run_case "a case folder with no tracked files fails" fail "has no tracked files"

if [ "$have_zip" -eq 1 ]; then
  build_sandbox
  make_docx "$sandbox/$CASE_DOCX" "$(para "Rowan: $CANARY.")"
  note_compression "$sandbox/$CASE_DOCX"
  run_case "a denylisted phrase inside a .docx case fails" fail "$CASE_DOCX (text)"

  build_sandbox
  make_docx "$sandbox/$CASE_DOCX" "$(para 'Ana: Hello.')" \
    docProps/core.xml "<?xml version=\"1.0\"?><cp:coreProperties><dc:title>$CANARY</dc:title></cp:coreProperties>"
  run_case "a denylisted phrase in a .docx case's title fails" fail "$CASE_DOCX (text)"

  build_sandbox
  make_docx "$sandbox/$CASE_DOCX" \
    '<w:p><w:r><w:t>zarquon bell</w:t></w:r><w:r><w:t>wether flimsy canary sequence</w:t></w:r></w:p>'
  run_case "a denylisted phrase split across Word runs in a .docx case fails" fail "$CASE_DOCX (text)"

  build_sandbox
  make_docx "$sandbox/$CASES/ferry interview 4.docx" "$(para 'Ana: When did the ferry stop?')"
  run_case "a new .docx case passes without --bless-binaries" pass "clean"

  build_sandbox
  make_docx "$sandbox/$CASE_DOCX" "$(para 'Ana: Hello.')" word/media/image1.png "$(printf 'PNG\001\002')"
  run_case "a .docx case with a picture, not pinned, fails" fail "not in"
  ( cd "$sandbox" && git add -A && bash scripts/check-no-private-data.sh --bless-binaries >/dev/null )
  run_case "the same .docx case, pinned after a look, passes" pass "clean"
  make_docx "$sandbox/$CASE_DOCX" "$(para "Rowan: $CANARY.")" word/media/image1.png "$(printf 'PNG\001\002')"
  ( cd "$sandbox" && git add -A && bash scripts/check-no-private-data.sh --bless-binaries >/dev/null )
  run_case "a pinned .docx case still has its text read" fail "$CASE_DOCX (text)"
  build_sandbox
  perl -e 'print pack("C*", 0, 1, 2, 3, 255) x 16' > "$sandbox/$CASE_DOCX"
  run_case "a .docx case that is not a .docx fails" fail "$CASE_DOCX"
else
  for name in "a denylisted phrase inside a .docx case fails" \
    "a denylisted phrase in a .docx case's title fails" \
    "a denylisted phrase split across Word runs in a .docx case fails" \
    "a new .docx case passes without --bless-binaries" \
    "a .docx case with a picture, not pinned, fails"; do
    skip_case "$name" "zip is not on PATH"
  done
fi

CASE_STAGED=1

commit_sandbox
printf 'Rowan: %s, I said.\n' "$CANARY" >> "$sandbox/$CASE_TXT"
git -C "$sandbox" add "$CASE_TXT"
run_case "--staged: a denylisted phrase in a .txt case fails" fail "$CASE_TXT"

commit_sandbox
printf 'Ana: Thank you.\n' >> "$sandbox/$CASE_TXT"
git -C "$sandbox" add "$CASE_TXT"
run_case "--staged: a clean change to a .txt case passes" pass "staged changes clean"

if [ "$have_zip" -eq 1 ]; then
  commit_sandbox
  make_docx "$sandbox/$CASES/ferry interview 4.docx" "$(para "Rowan: $CANARY.")"
  git -C "$sandbox" add "$CASES/ferry interview 4.docx"
  rm -f "$sandbox/$CASES/ferry interview 4.docx"
  run_case "--staged: a denylisted phrase inside a staged .docx case fails" fail "ferry interview 4.docx (text)"

  commit_sandbox
  make_docx "$sandbox/$CASES/ferry interview 4.docx" "$(para 'Ana: When did the ferry stop?')"
  git -C "$sandbox" add "$CASES/ferry interview 4.docx"
  run_case "--staged: a new clean .docx case passes without --bless-binaries" pass "staged changes clean"

  commit_sandbox
  make_docx "$sandbox/$CASE_DOCX" "$(para 'Ana: Hello.')" word/media/image1.png "$(printf 'PNG\001\002')"
  git -C "$sandbox" add "$CASE_DOCX"
  run_case "--staged: a .docx case with a picture, not pinned, fails" fail "not in"
else
  skip_case "--staged: the .docx case cases" "zip is not on PATH"
fi

CASE_STAGED=""

echo
if [ "$failures" -eq 0 ]; then
  printf '\033[32mself-test: %d checks passed\033[0m\n' "$passes"
  exit 0
fi
printf '\033[31mself-test: %d passed, %d FAILED\033[0m\n' "$passes" "$failures" >&2
exit 1
