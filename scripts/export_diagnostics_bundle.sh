#!/usr/bin/env bash
set -euo pipefail

OUT_DIR="${1:-/tmp/agent-alert-diagnostics}"
mkdir -p "$OUT_DIR"

cargo run -p agent-alert-cli -- diagnostics --out "$OUT_DIR/diagnostics.json" || true

if [[ -d "$HOME/.agent-alert/log" ]]; then
  cp -R "$HOME/.agent-alert/log" "$OUT_DIR/log" || true
fi

if [[ -f "$HOME/.agent-alert/run/pending-events.jsonl" ]]; then
  cp "$HOME/.agent-alert/run/pending-events.jsonl" "$OUT_DIR/" || true
fi

if [[ -f "$HOME/.agent-alert/run/journal-events.jsonl" ]]; then
  cp "$HOME/.agent-alert/run/journal-events.jsonl" "$OUT_DIR/" || true
fi

tar -czf "$OUT_DIR.tar.gz" -C "$(dirname "$OUT_DIR")" "$(basename "$OUT_DIR")"
echo "$OUT_DIR.tar.gz"
