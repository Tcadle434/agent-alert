# Agent Alert Technical Document

## 1) Scope
This document defines the full technical architecture for Agent Alert v1 on macOS, including integrations for Codex and Claude Code, local event ingestion, status inference, notifications, gamification ledger, free/pro entitlement gating, and release operations.

## 2) System Objectives
- Preserve existing CLI workflows (no launcher required).
- Provide high-confidence real-time status updates.
- Generate low-latency completion notifications.
- Support one-time global setup with rollback.
- Remain local-first and resilient offline.

## 3) High-Level Architecture
1. **Desktop App (UI):** SwiftUI or Tauri frontend for command center and settings.
2. **Background Daemon (`agent-alertd`):** LaunchAgent-managed local service; source of truth for sessions and rewards.
3. **Provider Bridges:** Small executables/scripts called by Codex notify and Claude hooks.
4. **Event Bus:** Local Unix domain socket + JSON payload protocol.
5. **State Engine:** Deterministic finite-state machine per session.
6. **Persistence:** SQLite DB for sessions, events, reward ledger, cosmetics, entitlements.
7. **Notification Engine:** macOS user notifications + configurable sounds.
8. **Entitlement Service:** Local license cache + optional remote validation.
9. **Process Probe Fallback:** periodic `ps` scan to infer active/idle sessions when provider event fidelity is limited.

## 4) Provider Integrations

### 4.1 Codex
- Primary integration via global config at `~/.codex/config.toml` (expand from user home at runtime) using `notify` command.
- Completion signal expected from `agent-turn-complete` event payload.
- Optional richer signals via Codex telemetry export and/or additional event streams where available.
- Support repo override detection at `<repo>/.codex/config.toml`.

### 4.2 Claude Code
- Primary integration via global config at `~/.claude/settings.json` (expand from user home at runtime).
- Install hooks for: `SessionStart`, `PreToolUse`, `PostToolUse`, `Notification`, `Stop`, `SessionEnd`.
- Configure hooks as async, short timeout, non-blocking.
- Support repo override detection at `<repo>/.claude/settings.json` and `<repo>/.claude/settings.local.json`.

## 5) One-Time Config Integration

### 5.1 Installer Contract
- Create timestamped backup before any write.
- Parse, merge, and write idempotently.
- Preserve existing user customizations.
- Verify by running provider-specific test event.
- Offer one-click rollback.

### 5.2 Conflict Handling
- If user already has notify/hook command:
  - Replace with chain wrapper that executes both original and Agent Alert bridge.
- If file parse fails:
  - Show actionable error with recovery instructions.

### 5.3 Override Detection
- On each session event, compare effective config source.
- If project-level config supersedes integration, surface warning in UI and provide per-project patch button.

## 6) Event Schema
All provider events are normalized into one envelope.

```json
{
  "event_id": "uuid-v7",
  "provider": "codex|claude",
  "session_key": "provider:session_id_or_thread_id",
  "session_id": "string",
  "thread_id": "string|null",
  "turn_id": "string|null",
  "pid": 12345,
  "cwd": "/abs/path",
  "event_type": "session_start|turn_start|tool_start|tool_end|approval_wait|turn_complete|idle_hint|error|session_end",
  "event_ts": "2026-02-09T08:00:00Z",
  "raw": {"provider_payload": "..."},
  "confidence": "verified|inferred"
}
```

## 7) Session State Machine

### 7.1 States
- `WORKING`
- `WAITING_APPROVAL`
- `TURN_COMPLETE`
- `IDLE`
- `ERROR`
- `EXITED`

### 7.2 Transition Rules (simplified)
- `SessionStart` or `turn_start` -> `WORKING`
- `PreToolUse`/`tool_start` -> `WORKING`
- `Notification(permission)`/approval signal -> `WAITING_APPROVAL`
- `Stop` (Claude) or `agent-turn-complete` (Codex) -> `TURN_COMPLETE` (emit alert + reward)
- Inactivity timeout (no events for N sec, process alive) -> `IDLE`
- Error event -> `ERROR`
- `SessionEnd` or process exit -> `EXITED`

### 7.3 Confidence Model
- **Verified:** direct provider hook/notify event.
- **Inferred:** timeout/process-based transitions.
- Rewards only granted on verified completion.
- Process probes can mark inferred `WORKING`/`IDLE` for unmanaged sessions.

## 8) Data Model (SQLite)

### 8.1 Tables
- `sessions`
  - `session_key` PK
  - `provider`, `session_id`, `thread_id`, `pid`, `cwd`
  - `state`, `state_updated_at`, `last_event_at`, `confidence`
- `events`
  - `event_id` PK
  - `session_key`, `event_type`, `event_ts`, `payload_json`
  - unique constraint on provider turn identity for dedupe
- `rewards_ledger`
  - `id` PK
  - `session_key`, `provider`, `turn_id`, `granted_sparks`, `granted_at`
  - unique (`provider`, `session_id`, `turn_id`)
- `wallet`
  - `user_id` (single local profile), `balance`, `updated_at`
- `inventory`
  - `item_id`, `owned`, `equipped`, `acquired_at`
- `catalog`
  - `item_id`, `name`, `rarity`, `price`, `tier_required`
- `entitlements`
  - `plan` (`free|pro`), `status`, `expires_at`, `source`
- `settings`
  - key/value store for alerts, sound packs, thresholds, privacy prefs

## 9) Rewards and Anti-Abuse Engine
- Grant on verified `TURN_COMPLETE` only.
- Deduplicate by unique provider turn key.
- Enforce minimum turn duration threshold for full payout.
- Apply diminishing returns for suspicious repetitive micro-turns.
- Maintain immutable ledger entries; wallet computed from ledger + purchases.

## 10) Notification Pipeline
1. State engine emits `turn_complete` domain event.
2. Policy layer checks plan limits, DND settings, and cooldown.
3. Trigger macOS `UNUserNotificationCenter` notification.
4. Play selected alert sound (local asset).
5. Record notification delivery outcome.

## 11) Free/Pro Enforcement
- Free plan limited to one concurrent tracked session.
- Additional sessions marked `LOCKED_BY_PLAN` in UI (visible upsell state).
- Pro unlocks unlimited sessions and premium cosmetics.
- Entitlement checks cached locally with grace period for offline use.

## 12) UI Architecture

### 12.1 Screens
- Onboarding and integration setup
- Command center dashboard
- Session detail panel
- Rewards + cosmetics shop
- Settings (alerts, privacy, integrations)
- Billing/plan management

### 12.2 Live Update Flow
- Daemon pushes state diffs via local IPC.
- UI subscribes to stream and updates list incrementally.
- Animations triggered by state transitions, not polling intervals.

## 13) Character and Asset Pipeline

### 13.1 Asset Types
- Base robot character
- Animation states: idle, working, complete, alert, error
- Cosmetics: skins, accessories, room objects, background themes

### 13.2 Generation Workflow
- Vendor the Nano Banana script into this repo (recommended path: `tools/image/nano_banana_image.py`) and call that pinned version for reproducible builds.
- Generate concept images with Nano Banana Pro using the vendored script.
- Produce turnarounds/pose variants with prompt-constrained edits.
- Curate final frames into vector/rig-ready references.
- Rig/animate in Rive (preferred) or sprite sheets for fallback.

### 13.3 Runtime Animation
- State machine drives animation clips:
  - `IDLE` -> breathing/ambient loop
  - `WORKING` -> typing/scanning loop
  - `TURN_COMPLETE` -> celebration + glow pulse
  - `WAITING_APPROVAL` -> attention pose
  - `ERROR` -> warning animation

## 14) Security and Privacy
- Local processing by default.
- Store only metadata needed for status and rewards.
- Redact prompt content unless explicit opt-in diagnostics mode.
- Signed binaries and secure update channel.
- Database encryption at rest optional (enabled for Pro if desired).

## 21) Runtime Config
- Runtime config path: `~/.agent-alert/config/config.toml`.
- Tunables:
  - idle timeout
  - reward baseline and caps
  - notification enablement
  - Stripe checkout URL

## 15) Reliability Engineering
- Daemon auto-restart via LaunchAgent.
- Journaling for event ingestion and at-least-once internal processing.
- Idempotent handlers to prevent duplicate rewards/alerts.
- Health checks: bridge heartbeat, queue depth, DB integrity.
- Recovery artifacts:
  - `~/.agent-alert/run/pending-events.jsonl`
  - `~/.agent-alert/run/journal-events.jsonl`

## 16) Observability
- Structured logs with rotation.
- Local diagnostics bundle export:
  - app version
  - integration status
  - recent errors
  - anonymized event counters
- Metrics counters in SQLite for local analytics and support.

## 17) Testing Strategy

### 17.1 Unit Tests
- Event normalization per provider
- State machine transitions
- Reward dedupe and anti-abuse rules
- Config merge/rollback logic

### 17.2 Integration Tests
- Synthetic Codex/Claude event replay
- Notification emission validation
- Plan gating enforcement
- Recovery from corrupted config/DB edge cases

### 17.3 End-to-End Tests
- Fresh install -> connect providers -> run sample sessions -> observe UI + rewards
- Upgrade/downgrade entitlement transitions
- Uninstall and full rollback validation

## 18) Build and Packaging
- Code-sign all binaries.
- Notarize macOS app bundle.
- Bundle daemon + bridge executables.
- Install LaunchAgent plist for daemon at user login.
- Auto-update mechanism with rollback support.

## 19) Release Process
1. Internal nightly builds.
2. Closed alpha channel.
3. Staged rollouts (10%, 25%, 100%).
4. Crash/error monitoring and hotfix process.

## 20) Open Technical Decisions
- Final app stack: native SwiftUI vs Tauri UI shell.
- License provider (Stripe/Paddle/Lemon Squeezy custom flow).
- Optional Codex enhanced telemetry integration method for richer non-completion states.
