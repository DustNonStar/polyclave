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
    rb"/(?:Users|home)/[A-Za-z]|C:\\Users\\|(?i:[a-z]:[\\/]+users[\\/]+[a-z0-9_.-])|"
    rb"BEGIN [A-Z ]*PRIVATE KEY|sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|"
    rb"github[_]pat[_]|AIza[0-9A-Za-z_-]{35}|"
    rb"AKIA[0-9A-Z]{16}|xox[abp]-"
)
EMAIL = re.compile(rb"(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
PLACEHOLDER = (b"@example.com", b"@example.invalid", b"@example.org")
# Narrow exception for known AI attribution lines, not for ordinary content.
AI_TRAILER = re.compile(
    rb"(?im)^Co-authored-by:[ \t]+(?:"
    rb"(?:OpenAI )?(?:Codex|ChatGPT)\b[A-Za-z0-9 .()_-]*<noreply@openai\.com>|"
    rb"Claude\b[A-Za-z0-9 .()_-]*<noreply@anthropic\.com>)[ \t]*\r?$"
)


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


def prohibited(path):
    parts = path.split(b"/")
    return (b".sqlite" in path or b"/.impeccable/critique/" in b"/" + path
            or any(part.startswith((b".env", b".state-"))
                   or part in (b".handcheck", b"node_modules", b"local-auth.token",
                               b"mesh-root.key", b"daemon.log") for part in parts))


def binary(data):
    if b"\0" in data:
        return True
    try:
        data.decode("utf-8")
        return False
    except UnicodeDecodeError:
        return True


def scan_commit(commit, parents):
    header, message = git("cat-file", "commit", commit).split(b"\n\n", 1)
    inspect(header, commit[:12])
    # Only exempt the address; an attribution name still has to be safe.
    inspect(AI_TRAILER.sub(lambda m: m[0].split(b"<", 1)[0], message), commit[:12])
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
        inspect(path, location)
        if prohibited(path):
            findings.add((location, "prohibited path"))
        if mode == "160000":  # A gitlink records an object ID, not a file.
            continue
        size = int(git("cat-file", "-s", new))
        if path != b"Cargo.lock" and size > 400000:
            findings.add((location, "file over 400 KB"))
            continue
        # New blobs and changed non-text blobs are scanned as raw bytes in full
        # (including embedded text, not decoded images or archive contents).
        # For existing UTF-8 text only additions are in scope, including this file.
        blob = git("cat-file", "blob", new)
        if len(blob) != size:
            raise ValueError
        if status == "A" or old_mode == ":160000" or binary(blob):
            inspect(blob, location)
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
        print("privacy-scan: incomplete: full Git history required", file=sys.stderr)
        return 2
    # Pin both endpoints once; neither a changing ref nor the worktree is input.
    commits = git("rev-list", "--parents", base + ".." + head, "--")
    for line in commits.splitlines():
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
