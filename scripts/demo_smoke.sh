#!/usr/bin/env bash
set -euo pipefail

cargo run -p agent-alert-cli -- daemon --no-notifications &
DAEMON_PID=$!

cleanup() {
  kill "$DAEMON_PID" >/dev/null 2>&1 || true
}
trap cleanup EXIT

sleep 1

cargo run -p agent-alert-cli -- emit-test --provider claude --session-id demo-claude
cargo run -p agent-alert-cli -- bridge claude --event SessionStart --payload '{"session_id":"demo-claude","cwd":"/tmp/demo"}'
cargo run -p agent-alert-cli -- bridge claude --event PreToolUse --payload '{"session_id":"demo-claude","cwd":"/tmp/demo"}'
cargo run -p agent-alert-cli -- bridge claude --event Notification --payload '{"session_id":"demo-claude","message":"approval needed"}'
cargo run -p agent-alert-cli -- bridge claude --event Stop --payload '{"session_id":"demo-claude","turn_id":"turn-1"}'

cargo run -p agent-alert-cli -- snapshot
cargo run -p agent-alert-cli -- health
