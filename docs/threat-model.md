# Agent Alert Threat Model (v1)

## Scope
- Local desktop app (Tauri frontend + Rust backend)
- Local daemon (`agent-alert`) via Unix socket
- Codex/Claude hook integration in user config files
- Local SQLite + queue/journal files

## Assets
- Session metadata (provider, cwd, status, timestamps)
- Reward ledger and wallet balance
- Entitlement state (free/pro)
- Integration config files and backups

## Trust Boundaries
1. Provider hook payloads entering bridge commands.
2. Local socket boundary between app/bridge and daemon.
3. Local file writes to `~/.agent-alert`, `~/.codex`, `~/.claude`.
4. Optional remote billing service (Stripe-backed) outside local trust.

## Primary Threats
- Malicious local process sending forged events to daemon.
- Malformed hook payload causing parser crash.
- Reward farming via repeated duplicate completion events.
- Config corruption during integration patching.
- Leakage of sensitive prompt data to logs or DB.
- Billing spoofing if local entitlement can be arbitrarily changed.

## Mitigations Implemented
- Input normalization with fallbacks for malformed payloads.
- Event dedupe and reward ledger uniqueness constraints.
- Reward grants only on verified completion events.
- Backup-before-write for config patching, plus rollback command.
- Local-only metadata storage by default (no prompt body required).
- Runtime diagnostics + queue/journal recovery files.

## Remaining Risks
- Local same-user process can still emit synthetic events.
- Local DB tampering is possible without signed entitlement checks.
- Stripe production backend and signed entitlements are not fully wired in-app yet.

## Hardening Roadmap
1. Authenticate socket clients with nonce/HMAC handshake.
2. Add signed entitlement token validation (public-key verify).
3. Add optional DB integrity checksum/signature.
4. Add log redaction policy enforcement and retention caps.
5. Add fuzz tests for provider payload parsers.
