#!/usr/bin/env bash
# The guard that keeps private research data out of anything bound for
# proseframe. Run by ci/checks.sh (step `private-data`) and before any
# export of the public-bound paths.
#
# Usage:
#   scripts/check-no-private-data.sh              # the five checks below
#   scripts/check-no-private-data.sh --export     # + the redistribution check
#   scripts/check-no-private-data.sh --staged     # what `git commit` would record
#   scripts/check-no-private-data.sh --hash       # the denylist generator (stdin)
#   scripts/check-no-private-data.sh --bless-binaries
#   scripts/check-no-private-data.sh --self-test  # prove the guard fails closed
#   scripts/check-no-private-data.sh --help
#
# What it checks, over **tracked** files only (an untracked private file in
# the working tree is fine; a committed one is not):
#
#   1. Nothing is tracked under fixtures/transcripts/ except its .gitignore.
#   2. No tracked file outside the app crates names a path under
#      fixtures/transcripts/ (the directory itself may be named; a file in
#      it may not).
#   3. No tracked file outside the app crates contains a word sequence
#      from the denylist.
#   4. Every tracked file outside the app crates that is not plain text
#      appears, with its current SHA-256, in scripts/tracked-binaries.sha256.
#   5. The text inside tracked containers (.docx, .automerge) is extracted
#      and run through the same check as 3.
#   6. (--export only) No file on the non-redistributable list is present.
#   7. No tracked file is a symbolic link. Git stores only where a link
#      points, so no check above reads what it points at, while a tool that
#      follows links does: `cargo package` packages the files behind one,
#      and a link into fixtures/transcripts/ on the owner's machine would
#      publish them.
#
# The app crates are the folders under crates/ named in ci/app-crates.txt,
# when that file exists (this repository has none). Checks 2 to 5 also
# read the case folders named in scripts/private-data-case-folders.txt,
# when it exists: invented test files that a person types while looking at
# private ones. See "Case folders".
#
# ## Case folders
#
# Everything in the app crates is skipped by checks 2 to 5, except the
# case folders, which are read like any other tracked file. They
# hold invented look-alikes of private documents, so a phrase pasted from a
# private file by mistake is likeliest to land there. To read another
# folder, add one line to scripts/private-data-case-folders.txt. A listed folder with no tracked
# file in it fails the check (outside --export), so a renamed folder cannot
# drop out of the scan unnoticed.
#
# A .docx in a case folder is **not** pinned in the binary allowlist when
# every part inside it is XML (a .docx written by Word or a script is): the
# guard reads the text of every part, not only the body (headers,
# footnotes, comments, the title and author in docProps, attribute values),
# so nothing in it goes unread and there is no step to remember after
# adding one. A case .docx holding anything else (a picture, an embedded
# file, a thumbnail of the first page) has a part no scan can read, so it
# needs --bless-binaries like any other binary; its XML parts are still
# read. Any other binary in a case folder is pinned as usual.
#
# ## --staged
#
# The pre-commit hook's mode (.githooks/pre-commit). The same checks, over
# what is staged, read from the index rather than the working tree, so a
# file fixed on disk but not re-staged still fails. Checks 1, 2 and 7 look
# at the whole index (they are fast); checks 3 to 5 read only the files the
# commit adds or changes, and the binary allowlist is the one staged with
# them. A staged binary that is not in it, or whose hash differs, fails:
# nothing here blesses a file. Removing a listed binary without re-running
# --bless-binaries fails as well.
#
# **Every sub-step fails closed.** A scanner that dies, a tool that is
# missing, a file that cannot be read, a denylist line that does not parse
# and an empty denylist are all failures of the check, not silent passes.
# `--self-test` demonstrates this; see below.
#
# ## The denylist, and why it is hashed
#
# scripts/private-data-denylist.txt holds SHA-256 hashes, never the strings
# themselves: a denylist of private phrases written in the clear would be
# the leak it exists to prevent, and it would be committed to a repository
# that is going to be published. Each line is
#
#     <words> <hash of the first word> <hash of the whole sequence>
#
# where a "word" comes from one normalization, used on both sides: the
# text lowercased, every character outside [a-z0-9] turned into a space,
# and the result split on whitespace. A dotted file name and the same
# digits spaced out therefore hash alike, and a phrase matches however it
# was punctuated or line-wrapped.
# A fixed salt is mixed in so that a generic rainbow table of single
# English words does not read the list.
#
# The first-word hash is what makes this fast: the scan hashes each word of
# each file once and only builds the longer sequence when that word begins
# some denylisted entry.
#
# ## Adding an entry (Dawson, locally)
#
# The strings never leave the machine and never reach a file in the clear:
#
#     printf '%s\n' 'a phrase from a private document' 'another one' \
#       | scripts/check-no-private-data.sh --hash \
#       >> scripts/private-data-denylist.txt
#
# One line of stdin becomes one entry. A file name works as well as a
# phrase; give the base name, not the path. Nothing is echoed. To seed the
# list from the names of every file ever committed under
# fixtures/transcripts/ without printing them:
#
#     git log --all --diff-filter=A --name-only --format= \
#         -- fixtures/transcripts \
#       | sed 's#.*/##' | sort -u | grep -v '^\.gitignore$' \
#       | scripts/check-no-private-data.sh --hash \
#       >> scripts/private-data-denylist.txt
#
# Filter out of that stream any name that was deliberately public (the old
# `synthetic.*` fixtures were), or the guard will flag the documents that
# discuss them.
#
# A failure reports the **file** and how long the matched sequence was. It
# never prints the sequence; go and look at the file.
#
# ## The binary allowlist (check 4), and --bless-binaries
#
# The n-gram scan reads raw bytes, so text inside a compressed container is
# invisible to it. That is how private text was once committed: as a
# rendered page and as document files. Check 5 opens the two container
# formats this repository actually tracks; nothing can open a PNG's pixels
# or a font's glyph outlines. So every tracked non-text file is pinned by
# SHA-256 in
#
#     scripts/tracked-binaries.sha256      # "<sha256>  <path>", sorted
#
# and an unlisted, changed or vanished binary fails the check. Adding a
# binary to this repository is therefore a deliberate, reviewed act: look
# at the file with your own eyes first, then
#
#     scripts/check-no-private-data.sh --bless-binaries
#
# regenerates the list from the tree. **Only run it after you have looked
# at every new or changed file in the diff it produces.** "Plain text" is
# decided by content, not extension: a tracked file is text when it holds
# no NUL byte and decodes as UTF-8 (so the .jsonl traces are scanned as
# text, and a .txt full of zeroes would not be).
#
# ## Container text extraction (check 5)
#
#   .docx       `unzip -p <f> word/document.xml`, tags stripped.
#   .docx in a case folder
#               every part (`unzip -Z1` lists them, `unzip -p` reads each
#               .xml and .rels), read three ways: tags as spaces, tags as
#               nothing within a paragraph (Word splits a word across runs),
#               and attribute values.
#   .automerge  `document_text --text <f>`, the repository's own model
#               loading the document and printing its rendering. The tool
#               is a binary of crates/proseframe-examples, built once
#               (`cargo build -p proseframe-examples --no-default-features
#               --bin document_text`, which builds proseframe with the
#               Automerge store and no GUI) and then run directly, so a warm
#               tree pays about two seconds.
#
# The extracted text goes through the same hashed n-gram check as check 3.
#
# ## Honest limits
#
# A PNG's pixels, a PDF's page streams and a font's outlines are not
# scanned: no automated check here can read text that has been turned into
# shapes. That is exactly what check 4 is for — somebody has to look at the
# file, and the allowlist records that somebody did.
#
# ## --export
#
# `--export` is meant to be run **inside an exported tree**: the fresh
# repository built from the public-bound paths (docs/proseframe-fixture-
# cleanup.md, F3), after `git init` and the first commit, so that
# `git ls-files` there lists exactly what is about to be published. Run in
# this repository it will fail, and should: the non-redistributable fonts
# are tracked here on purpose. `--export` runs checks 1-5 as well, and the
# object scan (scripts/scan-objects-for-private-text.py, which needs the
# private files and so is the owner's alone) is run on the export beside
# it.
#
# ## --self-test
#
# Builds a throwaway repository under a temp directory — never this tree,
# and never anything under fixtures/transcripts/ — plants a canary phrase
# that exists only for the duration of the test, and asserts that the
# script fails on: an empty denylist, a malformed denylist line, a missing
# tool, an unreadable file, the canary in a text file, the canary inside a
# .docx, the canary inside an .automerge, an unlisted binary, a changed
# binary, a tracked file under fixtures/transcripts/, a tracked file naming
# a file under it, a `git grep` that fails, and a tracked symbolic link
# into it; and, in a case folder, the canary in a .txt, in a .docx's body,
# in another part of a .docx and split across Word runs, a path under
# fixtures/transcripts/, a .docx with a picture that is not pinned, a
# .docx that is not one, and the folder gone, with the .txt and .docx
# cases again under --staged. It also asserts that a clean tree, clean
# cases and an unpinned clean .docx case pass. The .automerge case
# builds the `document_text` tool; pass `--self-test --no-build` to skip
# that one case.
#
# Requires bash 3.2, git, perl (Digest::SHA is core, and /usr/bin/shasum is
# itself a perl script using it, so `shasum -a 256` and this agree), unzip
# (only when a .docx is tracked) and cargo (only when an .automerge is).

set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

DENYLIST="scripts/private-data-denylist.txt"
BINLIST="scripts/tracked-binaries.sha256"

SALT="proseframe/private-data/v1:"

NON_REDISTRIBUTABLE=(
  '*Gambetta-*'
  'assets/fonts/PPNeueMontrealMono-*'
  'assets/fonts/StornowayVariable-*'
  'compare/*'
  'src/*'
  'assets/*'
  'tools/*'
  'vendor/*'
)

APP_CRATES=()
APP_EXCLUDES=()
if [ -f ci/app-crates.txt ]; then
  while IFS= read -r app_crate; do
    [ -n "$app_crate" ] || continue
    APP_CRATES[${#APP_CRATES[@]}]="crates/$app_crate"
    APP_EXCLUDES[${#APP_EXCLUDES[@]}]=":(exclude)crates/$app_crate"
  done < ci/app-crates.txt
fi
for app_crate in ${APP_CRATES[@]+"${APP_CRATES[@]}"}; do
  NON_REDISTRIBUTABLE[${#NON_REDISTRIBUTABLE[@]}]="$app_crate"
done

CASE_FOLDERS=()
if [ -f scripts/private-data-case-folders.txt ]; then
  while IFS= read -r case_folder; do
    [ -n "$case_folder" ] || continue
    CASE_FOLDERS[${#CASE_FOLDERS[@]}]="$case_folder"
  done < scripts/private-data-case-folders.txt
fi

case "${1-}" in
  -h|--help) awk 'NR == 1 { next } /^#/ { print; next } { exit }' "$0"; exit 0 ;;
esac

if [ "${1-}" = "--hash" ]; then
  perl -MDigest::SHA=sha256_hex -e '
    my $salt = $ARGV[0];
    while (my $line = <STDIN>) {
      my @w = split " ", lc($line) =~ s/[^a-z0-9]+/ /gr;
      next unless @w;
      printf "%d %s %s\n", scalar(@w),
        sha256_hex($salt . $w[0]), sha256_hex($salt . join(" ", @w));
    }
  ' "$SALT"
  exit 0
fi

read_scanner='
  use strict; use warnings;
  use Digest::SHA qw(sha256_hex);
  our ($SALT, %FIRST, %NGRAM, %LEN, @LENS);
  my ($salt, $list) = @ARGV; @ARGV = ();
  $SALT = $salt;
  open(my $fh, "<", $list) or die "denylist $list: $!\n";
  my $all = do { local $/; <$fh> };
  close $fh;
  defined $all or die "denylist $list: could not be read\n";
  my $lineno = 0;
  for my $line (split /\n/, $all, -1) {
    $lineno++;
    next if $line =~ /^\s*(#|$)/;
    my ($n, $first, $whole) = split " ", $line;
    die "denylist $list line $lineno: not \"<words> <hash> <hash>\"\n"
      unless defined $whole && $n =~ /^[0-9]+$/ && $n > 0
        && $first =~ /^[0-9a-f]{64}$/ && $whole =~ /^[0-9a-f]{64}$/;
    $FIRST{$first} = 1;
    $NGRAM{$n}{$whole} = 1;
    $LEN{$n} = 1;
  }
  @LENS = sort { $a <=> $b } keys %LEN;
  die "denylist $list has no entries; the scan would pass everything\n" unless @LENS;

  sub scan_text {
    my ($label, $text) = @_;
    $text = lc $text;
    $text =~ s/[^a-z0-9]+/ /g;
    my @w = split " ", $text;
    for my $i (0 .. $#w) {
      next unless $FIRST{sha256_hex($SALT . $w[$i])};
      for my $n (@LENS) {
        last if $i + $n > @w;
        my $h = sha256_hex($SALT . join(" ", @w[$i .. $i + $n - 1]));
        if ($NGRAM{$n}{$h}) { print "HIT $label ($n words)\n"; return }
      }
    }
  }

  local $/ = "\0";
  while (defined(my $rec = <STDIN>)) {
    chomp $rec;
    next if $rec eq "";
    # "label\tpath"; for a tracked file the two are the same.
    my ($label, $path) = split /\t/, $rec, 2;
    $path = $label unless defined $path;
    next if -d $path;
    next if -l $path && ! -e $path;   # a symlink git tracks but nothing follows
    open(my $in, "<:raw", $path) or die "cannot read $path: $!\n";
    my $data = do { local $/; <$in> };
    close $in;
    $data = "" unless defined $data;
    my $is_text = ($data !~ /\0/);
    if ($is_text) { my $copy = $data; $is_text = utf8::decode($copy) ? 1 : 0 }
    if (!$is_text) {
      printf "BIN %s %s\n", sha256_hex($data), $label;
      next;
    }
    scan_text($label, $data);
  }
'

failed=0
fail() { printf '\033[31m%s\033[0m\n' "$1" >&2; failed=1; }

scan_records() {
  perl -e "$read_scanner" "$SALT" "$DENYLIST" 2>&1
}

TAB="$(printf '\t')"

need_tool() {
  command -v "$1" >/dev/null 2>&1 && return 0
  fail "$1 is not on PATH; $2 cannot run, so this check fails rather than passes"
  return 1
}

case_folder_lines="$(printf '%s\n' ${CASE_FOLDERS[@]+"${CASE_FOLDERS[@]}"})"

case_folder_paths() {
  awk -v list="$case_folder_lines" -v invert="${1-}" '
    BEGIN { n = split(list, dir, "\n") }
    { inside = 0
      for (i = 1; i <= n; i++) if (dir[i] != "" && index($0, dir[i] "/") == 1) { inside = 1; break }
      if ((invert == "-v") != inside) print }'
}

case_folder_ls() {
  [ ${#CASE_FOLDERS[@]} -gt 0 ] || return 0
  git ls-files -z -- "${CASE_FOLDERS[@]}"
}

case_folder_diff() {
  [ ${#CASE_FOLDERS[@]} -gt 0 ] || return 0
  git "$@" -- "${CASE_FOLDERS[@]}"
}

case_docx_readable() {
  local parts
  parts="$(unzip -Z1 "$1" 2>/dev/null)" || return 2
  [ -n "$parts" ] || return 2
  if printf '%s\n' "$parts" | grep -vE '(/|\.xml|\.rels|\.vml)$' | grep -q .; then
    return 1
  fi
  return 0
}

docx_reader='
  use strict; use warnings;
  local $/; my $x = <STDIN>; $x = "" unless defined $x;
  sub plain {
    my $t = shift;
    $t =~ s/&#x([0-9a-fA-F]+);/chr(hex $1) =~ m{^[A-Za-z0-9]$} ? chr(hex $1) : " "/ge;
    $t =~ s/&#([0-9]+);/chr($1) =~ m{^[A-Za-z0-9]$} ? chr($1) : " "/ge;
    $t =~ s/[^A-Za-z0-9]+/ /g;
    return $t;
  }
  (my $spaced = $x) =~ s/<[^>]*>/ /g;
  (my $joined = $x) =~ s{</?(?:[A-Za-z0-9]+:)?(?:p|br|tab|cr|tc|tr)\b[^>]*>}{ }g;
  $joined =~ s/<[^>]*>//g;
  my @attrs;
  while ($x =~ /=\s*"([^"]*)"/g) { push @attrs, $1 }
  while ($x =~ /=\s*\x27([^\x27]*)\x27/g) { push @attrs, $1 }
  print plain($spaced), "\n", plain($joined), "\n", plain(join(" ", @attrs)), "\n";
'

extract_case_docx() {
  local parts patterns
  parts="$(unzip -Z1 "$1" 2>/dev/null)" || return 1
  printf '%s\n' "$parts" | grep -qx 'word/document.xml' || return 1
  patterns=""
  for ext in xml rels vml; do
    printf '%s\n' "$parts" | grep -q "\.$ext\$" && patterns="$patterns *.$ext"
  done
  set -f
  # shellcheck disable=SC2086
  unzip -p "$1" $patterns 2>/dev/null | perl -e "$docx_reader" > "$2"
  local status=$?
  set +f
  return "$status"
}

pinless_case_docx() {
  local docx="$1" to_src="$2" f
  [ -n "$docx" ] || return 0
  need_tool unzip "reading the parts of the .docx cases" || return 0
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    case_docx_readable "$("$to_src" "$f")"
    case $? in
      0) printf '%s\n' "$f" ;;
      1) ;;
      *) fail "could not list the parts of $f; it is not the .docx it claims to be, or unzip failed" ;;
    esac
  done <<EOF
$docx
EOF
}

case_docx_of() {
  printf '%s\n' "$1" | sed -n 's/^BIN [0-9a-f]\{64\} //p' | case_folder_paths | grep -iE '\.docx$'
}

same_path() { printf '%s' "$1"; }

if [ "${1-}" = "--bless-binaries" ]; then
  need_tool perl "the binary allowlist generator" || exit 1
  tmp="$(mktemp "${TMPDIR:-/tmp}/cnpd.XXXXXX")"
  if ! { git ls-files -z -- ${APP_EXCLUDES[@]+"${APP_EXCLUDES[@]}"} ':(exclude)'"$DENYLIST" ':(exclude)'"$BINLIST" &&
      case_folder_ls; } > "$tmp.paths"; then
    echo "--bless-binaries: git ls-files failed, so nothing was blessed" >&2
    rm -f "$tmp" "$tmp.paths"
    exit 1
  fi
  scan_records < "$tmp.paths" > "$tmp"
  status=$?
  rm -f "$tmp.paths"
  if [ "$status" -ne 0 ]; then
    echo "--bless-binaries: the scanner failed, so nothing was blessed:" >&2
    sed 's/^/  /' "$tmp" >&2
    rm -f "$tmp"
    exit 1
  fi
  pinless_case_docx "$(case_docx_of "$(cat "$tmp")")" same_path > "$tmp.pinless"
  if [ "$failed" -ne 0 ]; then
    echo "--bless-binaries: a .docx case could not be read, so nothing was blessed" >&2
    rm -f "$tmp" "$tmp.pinless"
    exit 1
  fi
  {
    echo "# Every tracked file outside the app crates that is not plain text,"
    echo "# and every one in a case folder except a .docx whose parts are all"
    echo "# read, with its SHA-256. Checked by scripts/check-no-private-data.sh; see"
    echo "# that script's header. A binary cannot be scanned for private text:"
    echo "# no automated check can read words that have been turned into pixels"
    echo "# or into a compressed stream this repository has no reader for. The"
    echo "# list is therefore a record of a human decision, and the check turns"
    echo "# adding or changing a binary into a deliberate act rather than a"
    echo "# silent one."
    echo "#"
    echo "# Regenerate with --bless-binaries, ONLY after opening and looking at"
    echo "# every new or changed file in the diff it produces."
    sed -n 's/^BIN \([0-9a-f]\{64\}\) /\1  /p' "$tmp" \
      | awk -v skip="$tmp.pinless" '
          BEGIN { while ((getline line < skip) > 0) drop[line] = 1 }
          { path = substr($0, 67); if (!(path in drop)) print }' \
      | LC_ALL=C sort -k2
  } > "$BINLIST"
  rm -f "$tmp" "$tmp.pinless"
  echo "wrote $BINLIST ($(grep -cv '^#' "$BINLIST") entries); read the diff before committing it"
  exit 0
fi

if [ "${1-}" = "--self-test" ]; then
  exec bash "$repo_root/scripts/private-data-self-test.sh" "${@:2}"
fi

export_mode=0
staged_mode=0
case "${1-}" in
  "") ;;
  --export) export_mode=1 ;;
  --staged) staged_mode=1 ;;
  *) echo "check-no-private-data.sh: unknown argument: $1 (see --help)" >&2; exit 2 ;;
esac

need_tool git "no check" || { echo "check-no-private-data: FAILED (see above)" >&2; exit 1; }
need_tool perl "the denylist scan" || { echo "check-no-private-data: FAILED (see above)" >&2; exit 1; }

tracked_transcripts="$(git ls-files -- fixtures/transcripts | grep -v '^fixtures/transcripts/\.gitignore$')"
if [ -n "$tracked_transcripts" ]; then
  fail "tracked under fixtures/transcripts/ (only .gitignore may be):"
  printf '  %s\n' $tracked_transcripts >&2
fi

cached=""
[ "$staged_mode" -eq 1 ] && cached="--cached"
offenders="$(git grep $cached -lE 'fixtures/transcripts/[A-Za-z0-9_][A-Za-z0-9_.-]*' \
  -- ${APP_EXCLUDES[@]+"${APP_EXCLUDES[@]}"} ':(exclude)'"$DENYLIST")"
grep_status=$?
if [ "$grep_status" -gt 1 ]; then
  fail "git grep failed (exit $grep_status), so no tracked file was checked for a path under fixtures/transcripts/"
elif [ -n "$offenders" ]; then
  fail "these tracked files name a file under fixtures/transcripts/:"
  printf '  %s\n' $offenders >&2
fi

offenders=""
grep_status=1
if [ ${#CASE_FOLDERS[@]} -gt 0 ]; then
  offenders="$(git grep $cached -lE 'fixtures/transcripts/[A-Za-z0-9_][A-Za-z0-9_.-]*' \
    -- "${CASE_FOLDERS[@]}")"
  grep_status=$?
fi
if [ "$grep_status" -gt 1 ]; then
  fail "git grep failed (exit $grep_status), so the case folders were not checked for a path under fixtures/transcripts/"
elif [ -n "$offenders" ]; then
  fail "these case files name a file under fixtures/transcripts/:"
  printf '%s\n' "$offenders" | sed 's/^/  /' >&2
fi

if [ "$export_mode" -eq 0 ]; then
  for dir in ${CASE_FOLDERS[@]+"${CASE_FOLDERS[@]}"}; do
    if ! tracked="$(git ls-files -- "$dir")"; then
      fail "git ls-files failed, so the case folder $dir was not found"
    elif [ -z "$tracked" ]; then
      fail "the case folder $dir has no tracked files; if it moved, change CASE_FOLDERS in scripts/check-no-private-data.sh"
    fi
  done
fi

snap=""
scope=""
if [ "$staged_mode" -eq 1 ]; then
  snap="$(mktemp -d "${TMPDIR:-/tmp}/cnpd-staged.XXXXXX")"
  scope="$snap.scope"
fi
src_path() {
  if [ "$staged_mode" -eq 1 ]; then printf '%s/%s' "$snap" "$1"; else printf '%s' "$1"; fi
}

scan_ok=0
if [ ! -f "$DENYLIST" ]; then
  fail "$DENYLIST is missing; the denylist check cannot run"
else
  paths="$(mktemp "${TMPDIR:-/tmp}/cnpd.XXXXXX")"
  if [ "$staged_mode" -eq 1 ]; then
    list="$snap.list"
    if { git diff --cached --name-only -z --no-renames --diff-filter=AMT \
          -- ${APP_EXCLUDES[@]+"${APP_EXCLUDES[@]}"} ':(exclude)'"$DENYLIST" ':(exclude)'"$BINLIST" &&
        case_folder_diff diff --cached --name-only -z --no-renames --diff-filter=AMT; } > "$list" &&
      git checkout-index -z --stdin --prefix="$snap/" < "$list" &&
      SNAP="$snap" perl -0 -ne 'chomp; print "$_\t$ENV{SNAP}/$_\0" if length' "$list" > "$paths" &&
      { { git -c core.quotePath=false diff --cached --name-only --no-renames --diff-filter=AMTD \
            -- ${APP_EXCLUDES[@]+"${APP_EXCLUDES[@]}"} ':(exclude)'"$DENYLIST" ':(exclude)'"$BINLIST" &&
          case_folder_diff -c core.quotePath=false diff --cached --name-only --no-renames --diff-filter=AMTD; } > "$scope.raw" &&
        LC_ALL=C sort "$scope.raw" > "$scope"; }; then
      :
    else
      fail "could not copy the staged files out of the index, so nothing staged was checked"
      : > "$paths"
    fi
  else
    { git ls-files -z -- ${APP_EXCLUDES[@]+"${APP_EXCLUDES[@]}"} ':(exclude)'"$DENYLIST" ':(exclude)'"$BINLIST" &&
      case_folder_ls; } > "$paths" || fail "git ls-files failed"
  fi
  scan_out="$(scan_records < "$paths")"
  scan_status=$?
  rm -f "$paths"
  if [ "$scan_status" -ne 0 ]; then
    fail "the private-data scanner failed, so nothing was checked:"
    printf '%s\n' "$scan_out" | sed 's/^/  /' >&2
  else
    scan_ok=1
    matches="$(printf '%s\n' "$scan_out" | grep '^HIT ' | sed 's/^HIT //')"
    if [ -n "$matches" ]; then
      fail "these tracked files contain a denylisted sequence (the sequence is not printed; open the file):"
      printf '%s\n' "$matches" | sed 's/^/  /' >&2
    fi
  fi
fi

case_docx=""
pinless="$(mktemp "${TMPDIR:-/tmp}/cnpd.XXXXXX")"
if [ "$scan_ok" -eq 1 ]; then
  case_docx="$(case_docx_of "$scan_out")"
  pinless_case_docx "$case_docx" src_path > "$pinless"
fi

bless_hint="Open each one and look at it; a rendered page or a document can carry private text that no scan here can read. Then run scripts/check-no-private-data.sh --bless-binaries"
[ "$staged_mode" -eq 1 ] && bless_hint="$bless_hint and stage $BINLIST"

binlist_ok=0
if [ "$scan_ok" -eq 1 ]; then
  if [ "$staged_mode" -eq 1 ]; then
    binlist_text="$(git show ":$BINLIST" 2>/dev/null)" && binlist_ok=1
  elif [ -f "$BINLIST" ]; then
    binlist_text="$(cat "$BINLIST")" && binlist_ok=1
  fi
fi
if [ "$scan_ok" -eq 1 ]; then
  if [ "$binlist_ok" -eq 0 ]; then
    fail "$BINLIST is missing; every tracked binary is unreviewed. $bless_hint"
  else
    actual="$(mktemp "${TMPDIR:-/tmp}/cnpd.XXXXXX")"
    listed="$(mktemp "${TMPDIR:-/tmp}/cnpd.XXXXXX")"
    printf '%s\n' "$scan_out" \
      | sed -n 's/^BIN \([0-9a-f]\{64\}\) \(.*\)$/\2'"$TAB"'\1/p' \
      | awk -F"$TAB" -v skip="$pinless" '
          BEGIN { while ((getline line < skip) > 0) drop[line] = 1 }
          !($1 in drop)' \
      | LC_ALL=C sort > "$actual"
    listed_raw="$(printf '%s\n' "$binlist_text" | grep -v '^[[:space:]]*#' | grep -v '^[[:space:]]*$')"
    bad="$(printf '%s\n' "$listed_raw" | grep -vE '^[0-9a-f]{64}  .+$')"
    if [ -n "$bad" ]; then
      fail "$BINLIST has a line that is not \"<sha256>  <path>\":"
      printf '%s\n' "$bad" | sed 's/^/  /' >&2
    fi
    printf '%s\n' "$listed_raw" \
      | sed -n 's/^\([0-9a-f]\{64\}\)  \(.*\)$/\2'"$TAB"'\1/p' \
      | LC_ALL=C sort > "$listed"
    if [ "$staged_mode" -eq 1 ]; then
      LC_ALL=C join -t"$TAB" -o 1.1,1.2 "$listed" "$scope" > "$listed.scoped"
      mv "$listed.scoped" "$listed"
    fi
    unlisted="$(LC_ALL=C join -t"$TAB" -v1 -o 1.1 "$actual" "$listed")"
    if [ -n "$unlisted" ]; then
      fail "these tracked files are not plain text and are not in $BINLIST. $bless_hint:"
      printf '%s\n' "$unlisted" | sed 's/^/  /' >&2
    fi
    stale="$(LC_ALL=C join -t"$TAB" -v2 -o 2.1 "$actual" "$listed")"
    if [ -n "$stale" ]; then
      fail "$BINLIST lists files that are no longer tracked binaries; re-run scripts/check-no-private-data.sh --bless-binaries${scope:+ and stage $BINLIST}:"
      printf '%s\n' "$stale" | sed 's/^/  /' >&2
    fi
    changed="$(LC_ALL=C join -t"$TAB" -o 0,1.2,2.2 "$actual" "$listed" | awk -F"$TAB" '$2 != $3 { print $1 }')"
    if [ -n "$changed" ]; then
      fail "these tracked binaries changed since they were reviewed. $bless_hint:"
      printf '%s\n' "$changed" | sed 's/^/  /' >&2
    fi
    rm -f "$actual" "$listed"
  fi
fi

if [ "$scan_ok" -eq 1 ]; then
  containers="$(printf '%s\n' "$scan_out" | sed -n 's/^BIN [0-9a-f]\{64\} //p' \
    | grep -E '\.(docx|automerge)$')"
  if [ -n "$containers" ] || [ -n "$case_docx" ]; then
    work="$(mktemp -d "${TMPDIR:-/tmp}/cnpd.XXXXXX")"
    records="$work/records"
    : > "$records"
    extract_ok=1

    docx_list="$(printf '%s\n' "$containers" | grep '\.docx$' | case_folder_paths -v)"
    if [ -n "$docx_list" ]; then
      if need_tool unzip "the .docx text extraction"; then
        i=0
        while IFS= read -r f; do
          [ -n "$f" ] || continue
          i=$((i + 1))
          out="$work/docx-$i.txt"
          if ! unzip -p "$(src_path "$f")" word/document.xml 2>/dev/null \
            | perl -0777 -pe 's/<[^>]*>/ /g' > "$out"; then
            fail "could not read the text of $f; it is a container and must be scanned"
            extract_ok=0
            continue
          fi
          if [ ! -s "$out" ]; then
            fail "$f yielded no word/document.xml; it is not the .docx it claims to be, or unzip failed"
            extract_ok=0
            continue
          fi
          printf '%s%s%s\0' "$f (text)" "$TAB" "$out" >> "$records"
        done <<EOF
$docx_list
EOF
      else
        extract_ok=0
      fi
    fi

    if [ -n "$case_docx" ]; then
      if need_tool unzip "the .docx case text extraction"; then
        i=0
        while IFS= read -r f; do
          [ -n "$f" ] || continue
          i=$((i + 1))
          out="$work/case-$i.txt"
          if ! extract_case_docx "$(src_path "$f")" "$out"; then
            fail "could not read the text of $f; it is not the .docx it claims to be, or unzip failed"
            extract_ok=0
            continue
          fi
          printf '%s%s%s\0' "$f (text)" "$TAB" "$out" >> "$records"
        done <<EOF
$case_docx
EOF
      else
        extract_ok=0
      fi
    fi

    am_list="$(printf '%s\n' "$containers" | grep '\.automerge$')"
    if [ -n "$am_list" ]; then
      dumper="${CNPD_AUTOMERGE_DUMPER:-}"
      build_ok=1
      if [ -n "$dumper" ]; then
        [ -x "$dumper" ] || { fail "CNPD_AUTOMERGE_DUMPER=$dumper is not executable"; build_ok=0; }
      elif need_tool cargo "the .automerge text extraction"; then
        if cargo build -q -p proseframe-examples --no-default-features --bin document_text 2>"$work/build.log"; then
          dumper="${CARGO_TARGET_DIR:-$repo_root/target}/debug/document_text"
          if [ ! -x "$dumper" ]; then
            dumper="$(cargo metadata --no-deps --format-version 1 2>/dev/null \
              | perl -ne 'print "$1\n" if /"target_directory":"(.*?)"/' | head -1)/debug/document_text"
          fi
        else
          fail "cargo build -p proseframe-examples --bin document_text failed, so tracked .automerge documents were not scanned:"
          tail -20 "$work/build.log" | sed 's/^/  /' >&2
          build_ok=0
        fi
      else
        build_ok=0
      fi
      if [ "$build_ok" -eq 1 ]; then
          if [ ! -x "$dumper" ]; then
            fail "built document_text but cannot find its binary at $dumper"
            extract_ok=0
          else
            i=0
            for f in $am_list; do
              i=$((i + 1))
              out="$work/am-$i.txt"
              if ! "$dumper" --text "$(src_path "$f")" > "$out" 2>"$work/am-$i.err"; then
                fail "could not read the text of $f:"
                sed 's/^/  /' "$work/am-$i.err" >&2
                extract_ok=0
                continue
              fi
              printf '%s%s%s\0' "$f (text)" "$TAB" "$out" >> "$records"
            done
        fi
      else
        extract_ok=0
      fi
    fi

    if [ -s "$records" ]; then
      inner="$(scan_records < "$records")"
      inner_status=$?
      if [ "$inner_status" -ne 0 ]; then
        fail "the scan of extracted container text failed, so nothing inside them was checked:"
        printf '%s\n' "$inner" | sed 's/^/  /' >&2
      else
        inner_hits="$(printf '%s\n' "$inner" | grep '^HIT ' | sed 's/^HIT //')"
        if [ -n "$inner_hits" ]; then
          fail "text extracted from these containers contains a denylisted sequence (the sequence is not printed; open the file):"
          printf '%s\n' "$inner_hits" | sed 's/^/  /' >&2
        fi
        inner_bin="$(printf '%s\n' "$inner" | sed -n 's/^BIN [0-9a-f]\{64\} //p')"
        if [ -n "$inner_bin" ]; then
          fail "the text extracted from these containers is not plain text, so it was not scanned:"
          printf '%s\n' "$inner_bin" | sed 's/^/  /' >&2
        fi
      fi
    elif [ "$extract_ok" -eq 1 ]; then
      fail "tracked containers were found but none could be extracted; the check cannot pass"
    fi
    rm -rf "$work"
  fi
fi
if [ -n "$snap" ]; then
  chmod -R u+rwX "$snap" 2>/dev/null
  rm -rf "$snap" "$snap.list" "$snap.scope" "$snap.scope.raw"
fi
rm -f "$pinless"

if [ "$export_mode" -eq 1 ]; then
  for pattern in "${NON_REDISTRIBUTABLE[@]}"; do
    found="$(git ls-files -- "$pattern")"
    if [ -n "$found" ]; then
      fail "present in an export, but may not be redistributed ($pattern):"
      printf '  %s\n' $found >&2
    fi
  done
fi

if staged="$(git ls-files -s)"; then
  links="$(printf '%s\n' "$staged" | awk -F'\t' '$1 ~ /^120000 / { print $2 }')"
  if [ -n "$links" ]; then
    fail "these tracked files are symbolic links; track the files themselves:"
    printf '  %s\n' $links >&2
  fi
else
  fail "git ls-files -s failed, so tracked symbolic links were not checked"
fi

if [ "$failed" -eq 0 ]; then
  if [ "$export_mode" -eq 1 ]; then
    echo "check-no-private-data: clean, and nothing non-redistributable is present"
  elif [ "$staged_mode" -eq 1 ]; then
    echo "check-no-private-data: staged changes clean"
  else
    echo "check-no-private-data: clean"
  fi
  exit 0
fi
echo "check-no-private-data: FAILED (see above)" >&2
exit 1
