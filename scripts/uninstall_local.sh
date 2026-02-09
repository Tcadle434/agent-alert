#!/usr/bin/env bash
set -euo pipefail

if [[ ! -f target/debug/agent-alert ]]; then
  cargo build -p agent-alert-cli
fi

BIN="$(pwd)/target/debug/agent-alert"
"$BIN" remove-launch-agent --unload true

echo "If needed, restore config backups in ~/.codex and ~/.claude manually (files ending in .bak.<timestamp>)."
