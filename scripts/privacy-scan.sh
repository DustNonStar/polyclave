#!/bin/sh
# scripts/privacy-scan.sh [base] (default origin/main). Requires Git and Python 3.
# 0: completed, clean. 1: privacy finding. 2: incomplete scan. Never echo matches.
set -eu
if ! command -v python3 >/dev/null; then
  echo 'privacy-scan: incomplete: python3 is required' >&2
  exit 2
fi
export GIT_NO_REPLACE_OBJECTS=1 GIT_NO_LAZY_FETCH=1
dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec python3 -I -S "$dir/privacy_scan.py" "$@"
