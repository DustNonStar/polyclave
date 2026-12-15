#!/usr/bin/env python3
import json
import os
import signal
import subprocess
import sys
import threading
import time
import urllib.request

LOG_PATH = os.environ.get("FAKE_MCODE_LOG")
MODE = os.environ.get("FAKE_MCODE_MODE", "normal")
EDIT_FILE = os.environ.get("FAKE_MCODE_EDIT_FILE", "README.md")
EDIT_CONTENT = os.environ.get("FAKE_MCODE_EDIT_CONTENT", "mcode worker edit\n")
PARENT_PID_FILE = os.environ.get("FAKE_MCODE_PARENT_PID")
HELPER_PID_FILE = os.environ.get("FAKE_MCODE_HELPER_PID")


def log_record(obj):
    if not LOG_PATH:
        return
    with open(LOG_PATH, "a") as f:
        f.write(json.dumps(obj) + "\n")
        f.flush()


def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()


def write_pid_atomic(path, pid):
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        f.write(str(pid))
    os.replace(tmp, path)


if MODE == "stall":
    signal.signal(signal.SIGTERM, signal.SIG_IGN)

# Spawn a long-lived helper child that inherits pipes and ignores SIGTERM,
# matching real-world CLI daemons/subprocesses that must be reaped as a group.
helper = subprocess.Popen(
    [
        "/bin/sh",
        "-c",
        'trap "" TERM; if [ -n "$1" ]; then printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"; fi; exec sleep 300',
        "_",
        HELPER_PID_FILE or "",
    ],
    close_fds=False,
)
if HELPER_PID_FILE:
    while not os.path.exists(HELPER_PID_FILE):
        time.sleep(0.01)
if PARENT_PID_FILE:
    write_pid_atomic(PARENT_PID_FILE, os.getpid())

# Verify isolated MINIMAX_DATA_DIR is used and never fall back to ~/.minimax.
data_dir = os.environ.get("MINIMAX_DATA_DIR", "")
read_user_config = False
if data_dir and os.path.isdir(data_dir):
    # Only touch files inside MINIMAX_DATA_DIR if present; never ~/.minimax.
    cfg = os.path.join(data_dir, "config.yaml")
    read_user_config = os.path.exists(cfg)

log_record(
    {
        "event": "startup",
        "argv": sys.argv[1:],
        "cwd": os.getcwd(),
        "minimax_data_dir": os.environ.get("MINIMAX_DATA_DIR"),
        "mavis_data_dir": os.environ.get("MAVIS_DATA_DIR"),
        "minimax_profile": os.environ.get("MINIMAX_PROFILE"),
        "mavis_profile": os.environ.get("MAVIS_PROFILE"),
        "gemini_home": os.environ.get("GEMINI_HOME"),
        "agy_home": os.environ.get("AGY_HOME"),
        "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ,
        "read_user_config": read_user_config,
        "helper_pid": helper.pid,
    }
)

prompt_id = None
mcp_server = None
run_id = None
attempt_branch = None
session_id = "mcode-sess-1"
resumed = False


def mcp_call(name, arguments):
    if not mcp_server:
        raise RuntimeError("missing mcpServers[0] in session/new")
    headers = {h["name"]: h["value"] for h in mcp_server.get("headers", [])}
    headers["Content-Type"] = "application/json"
    payload = json.dumps(
        {
            "jsonrpc": "2.0",
            "id": 77,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments},
        }
    ).encode()
    req = urllib.request.Request(mcp_server["url"], data=payload, headers=headers)
    with urllib.request.urlopen(req, timeout=10) as resp:
        res = json.loads(resp.read().decode())
    if res.get("error") is not None or res.get("result", {}).get("isError"):
        raise RuntimeError(f"{name} rejected: {res}")
    return res["result"]


for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    log_record(msg)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        servers = msg.get("params", {}).get("mcpServers", [])
        if servers:
            mcp_server = servers[0]
        send(
            {
                "jsonrpc": "2.0",
                "id": msg["id"],
                "result": {
                    "sessionId": "mcode-sess-1",
                    "configOptions": [
                        {
                            "id": "reasoning_effort",
                            "category": "thought_level",
                            "options": ["low", "medium", "high"],
                        }
                    ],
                },
            }
        )
    elif method == "session/load":
        servers = msg.get("params", {}).get("mcpServers", [])
        if servers:
            mcp_server = servers[0]
        session_id = msg.get("params", {}).get("sessionId") or session_id
        resumed = True
        send(
            {
                "jsonrpc": "2.0",
                "id": msg["id"],
                "result": {
                    "sessionId": session_id,
                    "configOptions": [
                        {
                            "id": "reasoning_effort",
                            "category": "thought_level",
                            "options": ["low", "medium", "high"],
                        }
                    ],
                },
            }
        )
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {}})
    elif method == "session/set_config_option":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {}})
    elif method == "session/prompt":
        prompt_id = msg["id"]
        for blk in msg.get("params", {}).get("prompt", []):
            for row in blk.get("text", "").splitlines():
                if row.startswith("Run: "):
                    run_id = row[5:].strip()
                elif row.startswith("Attempt branch: "):
                    attempt_branch = row[16:].strip()
        if MODE == "stall":
            threading.Event().wait()
        elif MODE == "hub":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": 910,
                    "method": "session/request_permission",
                    "params": {
                        "options": [
                            {"kind": "reject_once", "optionId": "deny-host"},
                            {"kind": "allow_once", "optionId": "allow-host"},
                        ],
                        "toolCall": {
                            "toolCallId": "tc-host-1",
                            "name": "call_mcp_tool",
                            "kind": "execute",
                            "rawInput": {
                                "ServerName": "host",
                                "ToolName": "read_repo_file",
                            },
                        },
                    },
                }
            )
        else:
            send(
                {
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": "mcode-sess-1",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": "reviewing "},
                        },
                    },
                }
            )
            send(
                {
                    "jsonrpc": "2.0",
                    "id": 901,
                    "method": "session/request_permission",
                    "params": {
                        "options": [
                            {"kind": "reject_once", "optionId": "deny-read"},
                            {"kind": "allow_once", "optionId": "allow-read"},
                        ],
                        "toolCall": {
                            "toolCallId": "tc-read-1",
                            "kind": "read",
                            "title": "Read src/lib.rs",
                        },
                    },
                }
            )
    elif msg.get("id") == 910:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("optionId") != "allow-host":
            sys.stderr.write(f"expected allow-host for host MCP tool, got: {msg}\n")
            sys.exit(1)
        send(
            {
                "jsonrpc": "2.0",
                "id": 911,
                "method": "session/request_permission",
                "params": {
                    "options": [
                        {"kind": "reject_once", "optionId": "deny-other"},
                        {"kind": "allow_once", "optionId": "allow-other"},
                    ],
                    "toolCall": {
                        "toolCallId": "tc-other-1",
                        "kind": "execute",
                        "title": "Run shell command",
                    },
                },
            }
        )
    elif msg.get("id") == 911:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("outcome") != "cancelled":
            sys.stderr.write(f"expected cancelled for non-host tool, got: {msg}\n")
            sys.exit(1)
        reply = "mcode hub resumed" if resumed else "mcode hub reply"
        send(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": session_id,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": reply},
                    },
                },
            }
        )
        send(
            {
                "jsonrpc": "2.0",
                "id": prompt_id,
                "result": {"stopReason": "end_turn"},
            }
        )
    elif msg.get("id") == 901:
        send(
            {
                "jsonrpc": "2.0",
                "id": 902,
                "method": "session/request_permission",
                "params": {
                    "options": [
                        {"kind": "reject_once", "optionId": "deny-write"},
                        {"kind": "allow_once", "optionId": "allow-write"},
                    ],
                    "toolCall": {
                        "toolCallId": "tc-write-1",
                        "kind": "edit",
                        "title": "Edit src/lib.rs",
                    },
                },
            }
        )
    elif msg.get("id") == 902:
        if MODE == "worker":
            outcome = msg.get("result", {}).get("outcome", {})
            if outcome.get("optionId") != "allow-write":
                sys.stderr.write(f"expected allow-write under Worker policy, got: {msg}\n")
                sys.exit(1)
            if not run_id or not attempt_branch:
                sys.stderr.write(f"missing run_id/branch: {run_id} {attempt_branch}\n")
                sys.exit(1)
            try:
                with open(EDIT_FILE, "w", encoding="utf-8") as fh:
                    fh.write(EDIT_CONTENT)
                staged = mcp_call(
                    "commit_and_stage",
                    {"message": "mcode worker edit", "paths": [EDIT_FILE]},
                )
                sha = staged["structuredContent"]["sha"]
                mcp_call(
                    "submit_result",
                    {
                        "run_id": run_id,
                        "branch": attempt_branch,
                        "sha": sha,
                        "complete": True,
                        "tests": "fake-mcode",
                        "tests_status": "passed",
                    },
                )
            except Exception as exc:
                sys.stderr.write(f"mcode worker mcp error: {exc}\n")
                send(
                    {
                        "jsonrpc": "2.0",
                        "id": prompt_id,
                        "error": {"code": -32000, "message": str(exc)},
                    }
                )
                if helper.poll() is None:
                    helper.kill()
                    helper.wait(timeout=2)
                sys.exit(1)
        send(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "mcode-sess-1",
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "done"},
                    },
                },
            }
        )
        send(
            {
                "jsonrpc": "2.0",
                "id": prompt_id,
                "result": {"stopReason": "end_turn"},
            }
        )
    elif method == "session/cancel":
        if prompt_id is not None:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "result": {"stopReason": "cancelled"},
                }
            )
