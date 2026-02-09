# Agent Alert

Agent Alert is a local-first macOS companion for Codex and Claude Code that monitors agent sessions, shows real-time status, and notifies developers when turns complete.

## Workspace Layout

- `crates/agent-alert-core`: shared protocol, state engine, persistence, integrations.
- `crates/agent-alert-cli`: daemon/bridge/installer CLI.
- `apps/desktop`: Tauri + TypeScript command center app.
- `assets`: prompts and generated art sources for playful-cartoon robot/cosmetics.
- `docs`: product, technical, and execution docs.

## Product Defaults

- Free tier: 1 active tracked session, limited cosmetics.
- Pro tier: unlimited tracked sessions, full cosmetics.
- Currency: `Sparks`.
- Reward baseline: `+10 Sparks` per verified turn completion.

## Quick Start (development)

1. Install Rust stable + Node 20+.
2. Build CLI daemon:
   - `cargo build -p agent-alert-cli`
3. Initialize local config:
   - `scripts/init_config.sh`
4. Run daemon:
   - `cargo run -p agent-alert-cli -- daemon`
5. In another shell, emit test event:
   - `cargo run -p agent-alert-cli -- emit-test --provider claude`
6. Install one-time provider integrations:
   - `cargo run -p agent-alert-cli -- install-integrations --codex true --claude true`
7. Start desktop app:
   - `cd apps/desktop`
   - `npm install`
   - `npm run tauri dev`

## One-Time Machine Setup (recommended)

- `scripts/install_local.sh`
  - builds CLI
  - installs Codex + Claude global integration
  - installs LaunchAgent for daemon at login

## Stripe Plan

Stripe is configured as the billing provider in architecture. The user-friendly model is:
- user upgrades through Stripe checkout URL
- backend verifies subscription via webhook
- app stores a local cached entitlement (`free`/`pro`) for offline usage

## Art Pipeline

Prompt references and generation scripts are in `assets/prompts` and `tools/image`.

## Additional Docs

- `docs/quickstart.md`
- `docs/ops-runbook.md`
- `docs/billing-stripe.md`
