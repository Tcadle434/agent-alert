#!/usr/bin/env bash
set -euo pipefail

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required"
  exit 1
fi

cargo build -p agent-alert-cli
BIN="$(pwd)/target/debug/agent-alert"

"$(pwd)/scripts/init_config.sh"
"$BIN" install-integrations --codex true --claude true --binary "$BIN"
"$BIN" install-launch-agent --binary "$BIN" --load true

echo "Agent Alert local install complete."
