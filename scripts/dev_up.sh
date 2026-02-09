#!/usr/bin/env bash
set -euo pipefail

cargo run -p agent-alert-cli -- daemon &
DAEMON_PID=$!

cleanup() {
  kill "$DAEMON_PID" >/dev/null 2>&1 || true
}
trap cleanup EXIT

cd apps/desktop
npm install
npm run tauri dev
