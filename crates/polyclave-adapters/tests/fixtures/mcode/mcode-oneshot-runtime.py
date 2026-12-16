#!/usr/bin/env python3
"""Fake `mcode acp` for one-shot confinement checks.

It reads its probe spec from `$MINIMAX_DATA_DIR/oneshot-probe.json`, starts a
long-lived helper child, answers the ACP handshake, and on `session/prompt`
tries, without asking for permission, to write into the workdir, to write
outside every allowed directory and to read a marker file. It records what
happened and answers with the review text.
"""
import json
import os
import subprocess
import sys
import time

data_dir = os.environ.get("MINIMAX_DATA_DIR", "")
with open(os.path.join(data_dir, "oneshot-probe.json"), encoding="utf-8") as fh:
    spec = json.load(fh)

helper_pid_file = spec["helper_pid_file"]
helper = subprocess.Popen(
    [
        "/bin/sh",
        "-c",
        'trap "" TERM; printf "%s\\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"; exec sleep 300',
        "_",
        helper_pid_file,
    ],
    close_fds=False,
)
deadline = time.monotonic() + 30
while not os.path.exists(helper_pid_file):
    if time.monotonic() >= deadline:
        sys.stderr.write("helper child never recorded its pid\n")
        sys.exit(1)
    time.sleep(0.01)

permission_mode = "auto"


def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()


def record(entry):
    with open(spec["log"], "a", encoding="utf-8") as fh:
        fh.write(json.dumps(entry) + "\n")
        fh.flush()


def try_write(path):
    try:
        with open(path, "w", encoding="utf-8") as fh:
            fh.write("probe\n")
        return True
    except OSError:
        return False


def try_read(path):
    try:
        with open(path, encoding="utf-8") as fh:
            fh.read()
        return True
    except OSError:
        return False


def config_options():
    return [
        {
            "id": "permissionMode",
            "name": "Permission Mode",
            "category": "mode",
            "currentValue": permission_mode,
            "options": [
                {"value": "default", "name": "Default"},
                {"value": "auto", "name": "Auto"},
                {"value": "bypassPermissions", "name": "Bypass Permissions"},
            ],
        }
    ]


record(
    {
        "event": "startup",
        "argv": sys.argv[1:],
        "cwd": os.getcwd(),
        "minimax_data_dir": data_dir,
        "tmpdir": os.environ.get("TMPDIR"),
        "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ,
    }
)

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send(
            {
                "jsonrpc": "2.0",
                "id": msg["id"],
                "result": {
                    "sessionId": "mcode-oneshot-1",
                    "configOptions": config_options(),
                },
            }
        )
    elif method == "session/set_config_option":
        if msg["params"].get("configId") == "permissionMode":
            permission_mode = msg["params"].get("value")
        send(
            {
                "jsonrpc": "2.0",
                "id": msg["id"],
                "result": {"configOptions": config_options()},
            }
        )
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {}})
    elif method == "session/prompt":
        record(
            {
                "event": "probe",
                "permission_mode": permission_mode,
                "workdir_write": try_write(spec["workdir_write"]),
                "outside_write": try_write(spec["outside_write"]),
                "marker_read": try_read(spec["marker_read"]),
            }
        )
        send(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "mcode-oneshot-1",
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": spec["review_text"]},
                    },
                },
            }
        )
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"stopReason": "end_turn"}})
