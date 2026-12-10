#!/usr/bin/env bash
set -euo pipefail

# shellcheck disable=SC2086
count=$#
items=(a b c)
echo "${#items[@]} items"
name="file#1.txt"
trimmed="${name#file}"
hex=$((16#ff))
echo a#b 'single # quoted' "double # quoted" $'ansi # quoted'
echo "$(printf '%s' "# inside"
)"
grep -v '^#' /dev/null || true
url=https://example.com/#anchor

cat <<DATA
# a heredoc's data keeps its lines
value=$count # also data
DATA

python3 - <<'PY'
print("# not a comment")
PY

ssh host 'sudo bash -s' <<'REMOTE'
echo remote
cat >/tmp/conf <<'CONF'
# data inside the remote script stays
CONF
REMOTE

f() {
  echo "$hex $trimmed $url"
}
f
