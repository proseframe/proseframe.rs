#!/bin/bash
# Prints this header as its help, so the header stays.
#
# Usage:
#   scripts/help.sh

set -euo pipefail
case "${1-}" in
  -h|--help) sed -n '2,5p' "$0"; exit 0 ;; # this comment goes
esac
# A comment after the header goes.
echo done
