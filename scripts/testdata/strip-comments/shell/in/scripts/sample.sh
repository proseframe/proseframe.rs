#!/usr/bin/env bash
# A header comment that goes: this script never prints its own lines.
set -euo pipefail

# shellcheck disable=SC2086
count=$# # the argument count
items=(a b c)
echo "${#items[@]} items" # a length, then a comment
name="file#1.txt"
trimmed="${name#file}"
hex=$((16#ff))
echo a#b 'single # quoted' "double # quoted" $'ansi # quoted'
echo "$(printf '%s' "# inside" # a comment inside a substitution
)"
grep -v '^#' /dev/null || true
url=https://example.com/#anchor

cat <<DATA
# a heredoc's data keeps its lines
value=$count # also data
DATA

python3 - <<'PY'
# Python fed to python3 is code: its comments go.
print("# not a comment")  # this one goes
PY

ssh host 'sudo bash -s' <<'REMOTE'
# Shell fed to bash -s is code too.
echo remote # trailing
cat >/tmp/conf <<'CONF'
# data inside the remote script stays
CONF
REMOTE

f() {
  # a comment at the start of a function
  echo "$hex $trimmed $url"
}
f
