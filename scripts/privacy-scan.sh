#!/bin/sh
# scripts/privacy-scan.sh [base] (default origin/main). Requires Git and Python 3.
# 0: completed, clean. 1: privacy finding. 2: incomplete scan. Never echo matches.
set -eu
if ! command -v python3 >/dev/null; then
  echo 'privacy-scan: incomplete: python3 is required' >&2
  exit 2
fi
export GIT_NO_REPLACE_OBJECTS=1 GIT_NO_LAZY_FETCH=1
exec python3 -I -S - "$@" <<'PY'
import re
import subprocess
import sys

PRIVATE = re.compile(
    rb"/Users/[A-Za-z]|/home/[a-z]|C:\\Users\\|BEGIN [A-Z ]*PRIVATE KEY|"
    rb"sk-[A-Za-z0-9_-]{20,}|ghp_[A-Za-z0-9]{20,}|github[_]pat[_]|"
    rb"AKIA[0-9A-Z]{16}|xox[abp]-"
)
EMAIL = re.compile(rb"(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
PLACEHOLDER = (b"@example.com", b"@example.invalid", b"@example.org")


def git(*args):
    # Only report the failed operation: raw diagnostics can include sensitive data.
    return subprocess.check_output(["git", *args], stderr=subprocess.DEVNULL)


def resolve(ref):
    oid = git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").strip()
    if not re.fullmatch(rb"[0-9a-f]{40}|[0-9a-f]{64}", oid):
        raise ValueError
    return oid.decode("ascii")


def noreply(address):
    return address.endswith(b"@users.noreply.github.com") or address == b"noreply@github.com"


def inspect(data, location):
    if PRIVATE.search(data):
        findings.add((location, "private path or secret"))
    if b"@" in data:
        for address in EMAIL.findall(data):
            if not noreply(address) and not address.endswith(PLACEHOLDER):
                findings.add((location, "email address"))


def scan_commit(commit, parents):
    header = git("cat-file", "commit", commit).partition(b"\n\n")[0]
    for role in (b"author", b"committer"):
        match = re.search(rb"^" + role + rb" .*? <([^>]*)> ", header, re.M)
        if not match:
            raise ValueError
        if not noreply(match[1]):
            findings.add((commit[:12], "non-noreply author or committer"))

    # Compare each commit to its first parent, including merge resolutions. Other
    # parents in the range are visited separately. Treat renames as new paths.
    changes = git("diff-tree", "--root", "-r", "--no-commit-id", "--raw",
                  "--no-abbrev", "--no-renames", "--diff-filter=AMT", "-z",
                  *parents[:1], commit, "--")
    records = changes.split(b"\0")
    if records.pop() or len(records) % 2:
        raise ValueError
    for raw, path in zip(records[::2], records[1::2]):
        old_mode, mode, old, new, status = raw.decode("ascii").split()
        location = commit[:12] + ":" + new[:12]
        if path.startswith((b".handcheck/", b".impeccable/critique/", b".state-",
                            b"node_modules/", b".env")) or b".sqlite" in path:
            findings.add((location, "prohibited path"))
        if mode == "160000":  # A gitlink records an object ID, not a file.
            continue
        size = int(git("cat-file", "-s", new))
        if path != b"Cargo.lock" and size > 400000:
            findings.add((location, "file over 400 KB"))
            continue
        if path == b"scripts/privacy-scan.sh":
            continue
        if status == "A" or old_mode == ":160000":
            inspect(git("cat-file", "blob", new), location)
        elif old != new:
            patch = git("diff", "--no-ext-diff", "--no-textconv", "--no-color",
                        "--text", "-U0", old, new, "--")
            for line in patch.split(b"\n"):
                if line.startswith(b"+"):
                    inspect(line[1:], location)


def scan():
    if len(sys.argv) > 2:
        raise ValueError
    base = resolve(sys.argv[1] if len(sys.argv) == 2 else "origin/main")
    head = resolve("HEAD")
    if git("rev-parse", "--is-shallow-repository").strip() != b"false":
        raise ValueError
    # Pin both endpoints once; neither a changing ref nor the worktree is input.
    for line in git("rev-list", "--parents", base + ".." + head, "--").splitlines():
        commit, *parents = line.decode("ascii").split()
        scan_commit(commit, parents)
    for location, rule in sorted(findings):
        print("privacy-scan: {}: {}".format(location, rule), file=sys.stderr)
    if findings:
        return 1
    print("privacy-scan: clean ({}..{})".format(base[:12], head[:12]))
    return 0


findings = set()
try:
    sys.exit(scan())
except subprocess.CalledProcessError as err:
    print("privacy-scan: incomplete: git {} failed".format(err.cmd[1]), file=sys.stderr)
except Exception as err:
    # Keep the incomplete status distinct even for an unexpected scanner error.
    print("privacy-scan: incomplete: {}".format(type(err).__name__), file=sys.stderr)
sys.exit(2)
PY
