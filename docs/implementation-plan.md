# Agent Alert Full Implementation Plan

This plan is intentionally exhaustive and sequenced so the product can be built from an empty repository to a production launch with minimal ambiguity.

## 0) Baseline Assumptions
- Target OS: macOS.
- Integrations: Codex + Claude Code.
- Distribution: direct download (outside Mac App Store) for v1.
- Pricing model:
  - Free: 1 active tracked session + limited cosmetics.
  - Pro: unlimited sessions + full cosmetics.
- Product mode: sidecar monitor, no launcher requirement.

## 1) Project Initialization
1. Create repository structure:
   - `/app` (desktop UI)
   - `/daemon` (`agent-alertd`)
   - `/bridges` (provider bridge binaries/scripts)
   - `/shared` (event schema, types, constants)
   - `/assets` (character and cosmetic assets)
   - `/docs` (product/technical/runbooks)
2. Configure language/tooling:
   - Choose primary stack (recommended: Tauri + Rust + TypeScript).
   - Pin runtime/tool versions.
3. Set up formatting/linting:
   - Rust fmt/clippy.
   - TS eslint/prettier.
4. Set up test framework:
   - Unit + integration harnesses.
5. Add CI pipeline skeleton:
   - lint -> unit tests -> integration tests -> package dry run.
6. Add versioning strategy:
   - semantic versioning and changelog automation.

## 2) Shared Contract First (Critical)
1. Define canonical normalized event schema.
2. Define session state enum and transition reasons.
3. Define provider mapping enums (Codex/Claude event types).
4. Define reward event schema.
5. Define local IPC message protocol (socket message framing, retry semantics).
6. Add schema validation tests with fixtures.

## 3) Daemon Core (`agent-alertd`)
1. Implement daemon bootstrap.
2. Implement local Unix socket server.
3. Implement authenticated local client handshake (same-user scope).
4. Implement event ingestion queue.
5. Implement persistent write-ahead journal for crash recovery.
6. Implement state machine engine:
   - deterministic transitions
   - inactivity timer handling
7. Implement notification dispatcher abstraction.
8. Implement policy layer for alerts and throttling.
9. Implement plan gating service (free vs pro).
10. Add health endpoints (local only).
11. Add structured logging with rotation.

## 4) Persistence Layer (SQLite)
1. Add migration framework.
2. Create tables:
   - sessions
   - events
   - rewards_ledger
   - wallet
   - inventory
   - catalog
   - entitlements
   - settings
3. Implement repository/data-access layer.
4. Implement idempotency and dedupe constraints.
5. Add migration tests and rollback tests.
6. Add corruption recovery flow (backup + rebuild path).

## 5) Provider Bridge: Claude Code
1. Implement `claude-bridge` executable/script:
   - read hook payload from stdin/env
   - normalize event
   - send to daemon with retries
2. Map hook types:
   - SessionStart -> session_start
   - PreToolUse -> tool_start
   - PostToolUse -> tool_end
   - Notification/PermissionRequest -> approval_wait
   - Stop -> turn_complete
   - SessionEnd -> session_end
3. Include provider metadata:
   - session_id
   - cwd
   - transcript path if present
4. Add fixture-based tests for payload parsing.
5. Add high-throughput tests (many sessions).

## 6) Provider Bridge: Codex
1. Implement `codex-bridge` executable/script:
   - parse notify payload
   - normalize `agent-turn-complete` and related events
2. Capture fields:
   - thread_id
   - turn_id
   - cwd
3. Forward to daemon with retry and local fallback queue.
4. Add test fixtures from sample payloads.
5. Add compatibility layer for future payload versions.

## 7) Global Config Installer/Integrator
1. Build integration service in app or standalone helper.
2. Codex integration flow:
   - locate `~/.codex/config.toml` (resolved from active user home)
   - backup file
   - merge/add `notify` command
   - preserve existing notify behavior using chain wrapper when needed
3. Claude integration flow:
   - locate `~/.claude/settings.json` (resolved from active user home)
   - backup file
   - merge/add hooks block
   - ensure async and short timeout settings
4. Idempotency checks: rerun setup safely.
5. Rollback command: restore previous backup.
6. Verification command: inject test event and confirm daemon receipt.
7. Override detector:
   - scan active cwd for repo-level `.codex` / `.claude` overrides
   - surface warnings and one-click patch action

## 8) Notification Engine
1. Implement macOS notification adapter.
2. Implement sound playback adapter with user-selectable pack.
3. Add notification policies:
   - completion alerts always on by default
   - approval alerts optional
   - cooldown support
4. Add Do Not Disturb and quiet-hours controls.
5. Add alert test button in settings.

## 9) Rewards, Economy, and Cosmetics
1. Implement reward grant engine:
   - grant on verified completion only
2. Add anti-abuse rules:
   - unique turn dedupe
   - minimum turn duration threshold
   - repetitive micro-turn damping
   - daily caps by plan
3. Implement wallet balance updates from ledger entries.
4. Implement catalog bootstrap data.
5. Implement purchase flow and equip/unequip logic.
6. Implement free/pro catalog filtering.
7. Add economy tests (dedupe, cap, rollback, purchase).

## 10) Entitlements and Billing
1. Choose billing backend (Stripe/Paddle/etc.).
2. Implement account/linking strategy (email or key-based).
3. Implement entitlement fetch and local cache.
4. Add offline grace period behavior.
5. Add upgrade/downgrade flows.
6. Add receipt/license validation logic.
7. Implement free-tier one-session enforcement.
8. Add billing state UI and support links.

## 11) Desktop UI Development
1. Build onboarding wizard:
   - permissions
   - provider connection toggles
   - verification tests
2. Build command center dashboard:
   - session cards/table
   - status indicators
   - last event timestamps
   - plan gating labels
3. Build live updates channel from daemon.
4. Build session detail view with event timeline.
5. Build rewards and cosmetics screens.
6. Build settings screens:
   - integrations
   - alerts/sound
   - privacy/data
   - billing
7. Build fallback empty/error states.
8. Add keyboard shortcuts and accessibility labels.

## 12) Character and Animation Production

### 12.1 Art Direction
1. Define visual identity board for robot + command center.
2. Define animation states and required poses.
3. Lock palette, silhouette, and style guide.

### 12.2 Asset Generation (Nano Banana Pro workflow)
1. Set `GEMINI_API_KEY` or `GOOGLE_API_KEY` in secure local env.
2. Vendor the skill script into the repo at `tools/image/nano_banana_image.py` and pin its version.
3. Generate base robot concepts using:
   - `python3 tools/image/nano_banana_image.py --model gemini-3-pro-image-preview --prompt \"...\" --aspect-ratio 1:1 --image-size 2K --output ...`
4. Generate variants for states (idle, working, celebrate, alert, error).
5. Generate accessory and room cosmetic concepts.
6. Save API responses for reproducibility (`--save-response`).

### 12.3 Animation Integration
1. Convert approved concepts into riggable layers.
2. Rig in Rive (preferred) with state machine triggers.
3. Export and integrate runtime assets.
4. Map app states to animation triggers.
5. Validate animation performance on low/high-end Macs.

## 13) Security, Privacy, and Compliance Work
1. Threat model local IPC and config patching.
2. Implement least-privilege file access model.
3. Add explicit user consent for integrations.
4. Add local data retention settings and delete-all function.
5. Redact sensitive payload fields before persistence.
6. Add code signing and notarization pipelines.
7. Draft privacy policy and terms.

## 14) Reliability and Recovery
1. Implement daemon auto-start LaunchAgent plist.
2. Add startup checks for DB, socket, and integration health.
3. Add bridge retry/backoff with dead-letter queue.
4. Add duplicate suppression safeguards.
5. Implement crash recovery replay from journal.
6. Add self-diagnostics report generation.

## 15) Test Program (End-to-End)
1. Unit coverage goals by module.
2. Integration suite with synthetic event replays.
3. End-to-end scenarios:
   - single-session free flow
   - multi-session pro flow
   - config override detection
   - reward abuse attempts
   - offline entitlement handling
4. Regression suite for provider schema changes.
5. Soak test (long-running daemon with many sessions).

## 16) QA and Beta Readiness
1. Build internal dogfood release.
2. Create QA checklist and bug triage process.
3. Run closed alpha (10–30 users) with instrumentation.
4. Collect false-state and missed-notification reports.
5. Tune thresholds and policy defaults.
6. Freeze release branch.

## 17) Packaging and Distribution
1. Build signed app bundle and helpers.
2. Notarize release artifact.
3. Add auto-updater channel (stable/beta).
4. Publish installer + release notes + checksums.
5. Create onboarding docs and troubleshooting guide.

## 18) Launch and Post-Launch
1. Public release with pricing page.
2. Support workflow for integration failures.
3. Monitor crash/error rates and missed alerts.
4. Ship rapid patch cycle for first 2 weeks.
5. Review KPI performance and adjust paywall/cosmetic economy.

## 19) Suggested Delivery Timeline
- Weeks 1-2: shared contracts, daemon skeleton, DB migrations.
- Weeks 3-4: Claude/Codex bridges + config installer.
- Weeks 5-6: UI dashboard + notifications + plan gating.
- Weeks 7-8: economy + cosmetics + entitlement integration.
- Weeks 9-10: asset production + animation runtime integration.
- Weeks 11-12: QA hardening, alpha, beta, launch prep.

## 20) Definition of Done (v1)
- One-time setup works on clean macOS profile.
- Completion alerts reliable for integrated Codex + Claude sessions.
- Free-tier 1-session enforcement and Pro unlimited enforcement are correct.
- Reward ledger is deduplicated and auditable.
- Cosmetic unlock/equip loop works.
- App is signed, notarized, and auto-updatable.
- User can uninstall and rollback integrations cleanly.

## 21) Immediate Next Build Step (after your approval)
1. Scaffold repository and choose concrete stack (SwiftUI-native vs Tauri).
2. Implement daemon + normalized event schema first.
3. Implement Claude/Codex bridge MVP and test notifications end-to-end.
