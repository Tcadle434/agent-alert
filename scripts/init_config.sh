#!/usr/bin/env bash
set -euo pipefail

mkdir -p "$HOME/.agent-alert/config"

if [[ ! -f "$HOME/.agent-alert/config/config.toml" ]]; then
  cat > "$HOME/.agent-alert/config/config.toml" <<'CFG'
[state]
idle_timeout_secs = 120
process_probe_enabled = true

[rewards]
base_sparks = 10
free_daily_cap = 300
pro_daily_cap = 1200
min_full_reward_elapsed_secs = 5

[notifications]
completion_enabled = true
approval_enabled = true
completion_sound = "Glass"
approval_sound = "Ping"

[billing]
stripe_checkout_url = "https://example.com/agent-alert-pro"
CFG
  echo "Created ~/.agent-alert/config/config.toml"
fi

if [[ ! -f "$HOME/.agent-alert/config/stripe.toml" ]]; then
  cp config/stripe.example.toml "$HOME/.agent-alert/config/stripe.toml"
  echo "Created ~/.agent-alert/config/stripe.toml from template"
fi
