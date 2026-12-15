#!/bin/sh
set -eu

if [ -n "${FAKE_MMX_ARGS_FILE:-}" ]; then
    printf '%s\n' "$@" > "${FAKE_MMX_ARGS_FILE}.tmp"
    mv "${FAKE_MMX_ARGS_FILE}.tmp" "$FAKE_MMX_ARGS_FILE"
fi

if [ -n "${FAKE_MMX_STDIN_FILE:-}" ]; then
    cat > "${FAKE_MMX_STDIN_FILE}.tmp"
    mv "${FAKE_MMX_STDIN_FILE}.tmp" "$FAKE_MMX_STDIN_FILE"
else
    cat >/dev/null
fi

sleep 60 </dev/null >/dev/null 2>&1 &
helper_pid=$!

if [ -n "${FAKE_MMX_HELPER_PID_FILE:-}" ]; then
    printf '%s\n' "$helper_pid" > "${FAKE_MMX_HELPER_PID_FILE}.tmp"
    mv "${FAKE_MMX_HELPER_PID_FILE}.tmp" "$FAKE_MMX_HELPER_PID_FILE"
fi

if [ -n "${FAKE_MMX_READY_FILE:-}" ]; then
    : > "${FAKE_MMX_READY_FILE}.tmp"
    mv "${FAKE_MMX_READY_FILE}.tmp" "$FAKE_MMX_READY_FILE"
fi

mode="${FAKE_MMX_MODE:-normal}"
case "$mode" in
    normal)
        cat <<'EOF'
{
  "id": "msg_test_01",
  "type": "message",
  "role": "assistant",
  "model": "MiniMax-M4",
  "content": [
    { "type": "thinking", "thinking": "brief thought" },
    { "type": "text", "text": "ok" }
  ],
  "stop_reason": "end_turn",
  "usage": {
    "input_tokens": 12,
    "output_tokens": 3
  }
}
EOF
        exit 0
        ;;
    model_mismatch)
        cat <<'EOF'
{
  "id": "msg_test_02",
  "type": "message",
  "role": "assistant",
  "model": "MiniMax-M3.1-Flash",
  "content": [
    { "type": "text", "text": "ok" }
  ],
  "stop_reason": "end_turn",
  "usage": {
    "input_tokens": 10,
    "output_tokens": 2
  }
}
EOF
        exit 0
        ;;
    truncated)
        cat <<'EOF'
{
  "id": "msg_test_03",
  "type": "message",
  "role": "assistant",
  "model": "MiniMax-M4",
  "content": [
    { "type": "text", "text": "partial" }
  ],
  "stop_reason": "max_tokens",
  "usage": {
    "input_tokens": 10,
    "output_tokens": 16
  }
}
EOF
        exit 0
        ;;
    tool_request)
        cat <<'EOF'
{
  "id": "msg_test_04",
  "type": "message",
  "role": "assistant",
  "model": "MiniMax-M4",
  "content": [
    { "type": "tool_use", "id": "toolu_1", "name": "bash", "input": { "command": "ls" } }
  ],
  "stop_reason": "tool_use",
  "usage": {
    "input_tokens": 10,
    "output_tokens": 8
  }
}
EOF
        exit 0
        ;;
    non_json)
        printf 'not-valid-json\n'
        exit 0
        ;;
    exit_3)
        printf 'API key rejected (HTTP 401).\n' >&2
        exit 3
        ;;
    exit_4)
        printf 'Rate limit or quota exceeded.\n' >&2
        exit 4
        ;;
    hang)
        wait "$helper_pid"
        exit 0
        ;;
    *)
        printf 'unknown fake mode: %s\n' "$mode" >&2
        exit 1
        ;;
esac
