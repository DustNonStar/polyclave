#!/bin/bash
# Manual host wait: scripts/lead/wait.sh <run_id>... (default: 3 hours).
# Use POLYCLAVED_BIN for a local build; POLYCLAVE_WAIT_TIMEOUT_SECS for a shorter wait.
# Exit: 0 all done, 1 other terminal Run(s), 2 usage, 3 incomplete/unknown,
#       4 service/CLI unavailable, 124 deadline. Never start a daemon or log its reply.
exec python3 - "$@" <<'PY'
import json
import os
import re
import signal
import subprocess
import sys
import time


def fail(code, reason):
    print("wait.sh:", reason, file=sys.stderr)
    sys.exit(code)


ids = list(dict.fromkeys(sys.argv[1:]))
budget = os.environ.get("POLYCLAVE_WAIT_TIMEOUT_SECS", "10800")
if not ids or not all(re.fullmatch("[a-zA-Z0-9_-]+", i) for i in ids):
    fail(2, "usage: wait.sh <run_id>...")
if not re.fullmatch("[0-9]{1,5}", budget) or not 1 <= int(budget) <= 10800:
    fail(2, "POLYCLAVE_WAIT_TIMEOUT_SECS must be 1..10800")
cli = os.environ.get("POLYCLAVED_BIN", "polyclaved")
env = dict(os.environ, POLYCLAVE_NO_AUTOSTART="1", POLYCLAVE_CLI_NOTIFY="0")
pending = dict.fromkeys(ids, "unknown")
terminal = {"done", "failed", "interrupted", "needs_review"}


def discover():
    # Explicit loopback settings are parsed by mcp-lead. Otherwise use status,
    # which verifies both daemon.json and the live PID in the selected state dir.
    if env.get("POLYCLAVE_DAEMON_URL") or env.get("POLYCLAVE_PORT") not in (None, "", "0"):
        return
    status = subprocess.run([cli, "status", "--json"], env=env, check=True,
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    meta = json.loads(status.stdout)
    if meta["status"] != "running" or not 1 <= meta["port"] <= 65535:
        raise OSError()
    env.update(POLYCLAVE_PORT=str(meta["port"]), POLYCLAVE_STATE_DIR=meta["state_dir"])


def rpc(proc, method, params, request_id=None):
    msg = {"jsonrpc":"2.0", "method":method, "params":params}
    if request_id is not None:
        msg["id"] = request_id
    proc.stdin.write(json.dumps(msg) + "\n")
    proc.stdin.flush()
    if request_id is None:
        return
    line = proc.stdout.readline()
    if not line:
        raise OSError()
    reply = json.loads(line)
    if reply["id"] != request_id or "error" in reply:
        raise OSError()
    return reply["result"]


def wait(proc):
    rpc(proc, "initialize", {"protocolVersion":"2025-06-18", "capabilities":{},
                             "clientInfo":{"name":"wait.sh", "version":"1"}}, 1)
    rpc(proc, "notifications/initialized", {})
    request_id = 1
    failed = False
    while pending:
        # Rotate at the daemon's 64-ID limit; a slow first batch must not own the budget.
        remaining = list(pending)
        for start in range(0, len(remaining), 64):
            batch = remaining[start:start + 64]
            batches = (len(remaining) - start + 63) // 64
            seconds = max(1, min(30, int((deadline - time.monotonic()) / batches)))
            request_id += 1
            reply = rpc(proc, "tools/call", {"name":"wait_runs", "arguments":{
                "run_ids":batch, "timeout_secs":seconds, "notify":False}}, request_id)
            text = reply["content"][0]["text"]
            if reply.get("isError"):
                if text.startswith(("Runs not found:", "HTTP 404:")):
                    fail(3, "requested Run not found")
                raise OSError()
            data = json.loads(text)
            rows = data["runs"]
            if sorted(row["id"] for row in rows) != sorted(batch):
                fail(3, "incomplete Run list")
            for row in rows:
                run_id, status = row["id"], row["status"]
                if status in terminal:
                    print(f"{run_id}={status}", flush=True)
                    del pending[run_id]
                    failed |= status != "done"
                elif status in ("pending", "running", "unknown"):
                    pending[run_id] = status
                else:
                    fail(3, "unrecognized Run state")
            if data["completed"] is not all(i not in pending for i in batch):
                fail(3, "inconsistent completion state")
    return int(failed)


def expired(*_):
    raise TimeoutError()


# Bound discovery and the whole stream, including a stalled CLI or an older server's fallback.
signal.signal(signal.SIGALRM, expired)
deadline = time.monotonic() + int(budget)
signal.alarm(int(budget))
proc = None
try:
    discover()
    proc = subprocess.Popen([cli, "mcp-lead", "--no-autostart"], env=env, text=True,
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    sys.exit(wait(proc))
except TimeoutError:
    fail(124, "deadline expired; unfinished Runs listed below")
except (OSError, subprocess.CalledProcessError):
    fail(4, "daemon or MCP CLI unavailable; check polyclaved status --json")
except (KeyError, IndexError, ValueError, TypeError, AttributeError):
    fail(3, "invalid response; completion unverified")
finally:
    signal.alarm(0)
    for run_id, status in pending.items():
        print(f"{run_id}={status}")
    if proc is not None:
        # EOF cancels outstanding waits. Only this private stdio child is ours.
        try:
            proc.stdin.close()
        except BrokenPipeError:
            pass
        try:
            proc.wait(timeout=1)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
PY
