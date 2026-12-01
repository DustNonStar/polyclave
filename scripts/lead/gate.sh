#!/bin/zsh
# Host gates for one branch, in a detached worktree with its own target dir.
# usage: scripts/lead/gate.sh <branch> <name>
# Prints FMT/CLIPPY/test totals/PROTO/TSC/BUILD/browser ok count.
set -u
b=$1; n=$2
ROOT=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
HC=${POLYCLAVE_HC:-/tmp/polyclave-hc}
W=$HC/gate-$n
mkdir -p $HC
cd $ROOT
[ -d $W ] || git worktree add -q --detach $W $b
cd $W && git checkout -q --detach $b
[ -e apps/polyclave-app/ui/node_modules ] || ln -s $ROOT/apps/polyclave-app/ui/node_modules apps/polyclave-app/ui/node_modules
export CARGO_TARGET_DIR=$HC/gate-target-$n POLYCLAVE_NO_KEYCHAIN=1
echo "== $n $(git log --oneline -1)"
cargo fmt --all -- --check >/dev/null 2>&1 && echo FMT_OK || echo FMT_FAIL
cargo clippy --locked --workspace --all-targets -q -- -D warnings >/dev/null 2>$W.clippy && echo CLIPPY_OK || { echo CLIPPY_FAIL; tail -20 $W.clippy; }
cargo test --locked --workspace > $W.test 2>&1; grep -E "^test .* FAILED" $W.test; awk '/^test result:/{p+=$4; f+=$6} END{print "passed",p,"failed",f}' $W.test
cargo test --locked -q -p polyclave-proto generated_types_match_source_control >/dev/null 2>&1; git diff --quiet -- apps/polyclave-app/ui/src/generated/proto.ts && echo PROTO_CONSISTENT || echo PROTO_DIRTY
(cd apps/polyclave-app/ui && npx tsc --noEmit >/dev/null 2>&1 && echo TSC_OK || echo TSC_FAIL; npm run build >/dev/null 2>&1 && echo BUILD_OK || echo BUILD_FAIL; POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser > $W.browser 2>&1; echo "browser exit=$? ok=$(grep -c ' ok$' $W.browser)")
git diff --stat main...HEAD | tail -1
# Each target dir is several GB: remove $HC/gate-* after the branch is merged.
