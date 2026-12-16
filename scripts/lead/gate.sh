#!/bin/zsh
# Manual host checks only, in a detached worktree with its own target dir.
# usage: scripts/lead/gate.sh <branch> <name>
set -u -o pipefail
if (( $# != 2 )) || [[ -z "$2" || "$2" == */* ]]; then
  echo "usage: scripts/lead/gate.sh <branch> <name>" >&2
  exit 2
fi

# Do not run any check in a fallback checkout when setup fails.
ROOT=$(git -C "$(dirname "$0")" rev-parse --show-toplevel) || exit 1
HC=${POLYCLAVE_HC:-/tmp/polyclave-hc}
mkdir -p "$HC" || exit 1
HC=${HC:A}
W=$HC/gate-$2
ui=apps/polyclave-app/ui
cd "$ROOT" || exit 1
candidate=$(git rev-parse --verify --end-of-options "$1^{commit}") || exit 1
if [[ -d "$W" ]]; then
  common=$(git rev-parse --path-format=absolute --git-common-dir) || exit 1
  other=$(git -C "$W" rev-parse --path-format=absolute --git-common-dir) || exit 1
  if [[ ! -f "$W/.git" || -L "$W" || "$common" != "$other" ]] ||
     ! git -C "$W" diff --quiet HEAD --; then
    echo "Unusable or dirty gate worktree: $W" >&2
    exit 1
  fi
  git -C "$W" checkout -q --detach "$candidate" || exit 1
else
  git worktree add -q --detach "$W" "$candidate" || exit 1
fi
cd "$W" || exit 1
export CARGO_TARGET_DIR="$HC/gate-target-$2" POLYCLAVE_NO_KEYCHAIN=1
headline=$(git log --oneline -1) || exit 1
echo "== $2 $headline"

# Keep running independent checks, and never let a summary reset the verdict.
failed=0
fail() { echo "$1"; failed=1; }
cargo fmt --all -- --check >/dev/null 2>&1 && echo FMT_OK || fail FMT_FAIL
if cargo clippy --locked --workspace --all-targets -q -- -D warnings >/dev/null 2>"$W.clippy"; then
  echo CLIPPY_OK
else
  fail CLIPPY_FAIL
  tail -20 "$W.clippy"
fi

cargo test --locked --workspace >"$W.test" 2>&1 || fail WORKSPACE_FAIL
awk '/^test .* FAILED/ {print}
     /^test result:/ {p+=$4; f+=$6}
     END {print "passed",p+0,"failed",f+0; if (!p || f) exit 1}' "$W.test" || fail TEST_SUMMARY_FAIL

proto_ok=1
if ! cargo test --locked -q -p polyclave-proto generated_types_match_source_control >"$W.proto" 2>&1 ||
   ! grep -qE '^test result: ok\. [1-9][0-9]* passed;' "$W.proto"; then
  proto_ok=0
  fail PROTO_FAIL
fi
if ! git diff --quiet HEAD -- "$ui/src/generated/proto.ts"; then
  fail PROTO_DIRTY
elif (( proto_ok )); then
  echo PROTO_CONSISTENT
fi

if [[ ! -e "$ui/node_modules" ]]; then
  ln -s "$ROOT/$ui/node_modules" "$ui/node_modules" || fail UI_SETUP_FAIL
fi
if cd "$ui"; then
  npx --no-install tsc --noEmit >/dev/null 2>&1 && echo TSC_OK || fail TSC_FAIL
  npm run build >/dev/null 2>&1 && echo BUILD_OK || fail BUILD_FAIL
  POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser >"$W.browser" 2>&1
  browser_exit=$?
  (( browser_exit == 0 )) || failed=1
  ok=$(awk '/ ok$/ {n++} END {print n+0}' "$W.browser") || fail BROWSER_SUMMARY_FAIL
  echo "browser exit=$browser_exit ok=$ok"
else
  fail UI_SETUP_FAIL
fi
git -C "$W" diff --stat main...HEAD | tail -1 || fail DIFF_FAIL
exit "$failed"
# Each target dir is several GB: remove $HC/gate-* after the branch is merged.
