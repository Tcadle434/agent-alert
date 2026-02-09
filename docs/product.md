# Agent Alert Product Document

## 1) Product Summary
- **Product name:** Agent Alert
- **Category:** Local-first developer productivity companion for AI coding agents
- **Platform:** macOS (initial)
- **Core promise:** Developers keep their existing terminal workflow for Codex and Claude Code while Agent Alert monitors all active agent sessions, visualizes status in one command center, and immediately notifies on completion.

## 2) Problem Statement
Developers commonly run multiple AI agent sessions, then context-switch to another task. They miss completion moments, delay follow-up prompts, and lose throughput because they do not have a unified status view or reliable completion alerts.

## 3) Vision
Build a trustworthy command center for local AI agent operations that feels alive and rewarding. Agent Alert should become the default sidecar app for engineers who run multiple agents.

## 4) Target Users
- **Primary:** Individual software engineers using Codex and/or Claude Code heavily.
- **Secondary:** AI-assisted development teams running parallel agent sessions.

## 5) Jobs To Be Done
- "Tell me when an agent finishes so I can respond immediately."
- "Show me what each running agent is doing right now."
- "Let me run multiple sessions without losing track of state."
- "Make the workflow engaging enough that I keep using it daily."

## 6) Goals and Non-Goals
### Goals
- High-confidence session status for Codex and Claude Code.
- Reliable completion alerts (sound + system notification).
- Single command-center UI for all sessions.
- Gamified progression tied to verified task completion.
- Simple one-time setup; no per-repo reinstall requirement.

### Non-Goals (v1)
- Launching/replacing Codex or Claude Code terminals.
- Cloud-first dependency for core monitoring.
- Generic support for every AI tool on day one.

## 7) Product Principles
- **Do not disrupt existing flow:** users keep current CLI habits.
- **Verified over guessed:** reward and key alerts only on trustworthy events.
- **Local-first and private:** event processing on-device by default.
- **Fun but not manipulative:** cosmetics enhance engagement without harming core utility.

## 8) Core Experience
### 8.1 One-time Setup
- Install Agent Alert app.
- Grant notification permission.
- Click `Connect Codex` and `Connect Claude Code`.
- App patches global config files with safe backups and rollback support.
- Run a built-in test event to confirm alerts work.

### 8.2 Daily Use
- User runs Codex/Claude as usual in terminal.
- Agent Alert auto-detects sessions and shows status.
- On turn completion, user gets audible + macOS notification.
- Completion grants in-app currency.
- User spends currency on command center cosmetics.

## 9) Feature Set
### 9.1 Must-Have (MVP)
- Global integration for Codex and Claude Code.
- Session list with status, provider, cwd, last event time.
- Statuses: `WORKING`, `WAITING_APPROVAL`, `TURN_COMPLETE`, `IDLE`, `ERROR`, `EXITED`.
- Notification rules for completion and approval-needed events.
- Currency rewards for verified completion events.
- Inventory/store for basic cosmetic unlocks.
- Free vs Pro gating.

### 9.2 Should-Have (post-MVP)
- Historical timeline of sessions.
- Session-level analytics (completion count, avg turn time).
- More cosmetic classes (room themes, bot skins, alert packs).

### 9.3 Could-Have (later)
- Integrations for additional local agent tools.
- Team/shared mode.
- Cross-device sync.

## 10) Gamification Design
### 10.1 Currency
- Working name: **Sparks**.
- Earned only for **deduplicated, verified** turn completion events.

### 10.2 Reward Rules (initial)
- Base reward: `+10 Sparks` per verified completion.
- Streak bonus: `+2 Sparks` per consecutive completion window (capped).
- Daily cap (free): `300 Sparks`.
- Daily cap (pro): `1200 Sparks`.

### 10.3 Anti-abuse Rules
- Deduplicate by `(provider, session_id/thread_id, turn_id)`.
- Minimum elapsed time threshold for full reward.
- Repetitive micro-turn reduction factor after threshold count.
- Tamper checks on local ledger integrity.

### 10.4 Cosmetic Economy
- Unlock categories: bot skins, desk objects, room themes, notification sound packs.
- Zero gameplay advantage; cosmetic-only economy.
- Rotation shop model for long-term engagement.

## 11) Monetization
### 11.1 Free Tier
- Track up to **1 active session**.
- Limited cosmetic catalog.
- Core completion notifications included.

### 11.2 Pro Tier
- Track **unlimited active sessions**.
- Full cosmetic catalog access.
- Expanded analytics/history.
- Priority support and future premium integrations.

### 11.3 Pricing Hypothesis
- Monthly: $8–$12
- Annual: $79–$99
- Validate via launch cohort and willingness-to-pay surveys.

## 12) User Stories and Acceptance Criteria
### Story A: Monitor current session
- As a developer, I can see my currently running agent and status in under 2 seconds.
- Acceptance: session appears with correct provider, cwd, and status transition within target latency.

### Story B: Get notified when done
- As a developer, I get a system notification + sound when an agent turn completes.
- Acceptance: notification delivered within 1 second of completion event ingestion.

### Story C: Track many sessions (Pro)
- As a Pro user, I can monitor multiple concurrent sessions without missing events.
- Acceptance: all sessions remain visible and independently updated.

### Story D: Earn and spend rewards
- As a user, I earn Sparks on completion and can unlock cosmetics.
- Acceptance: rewards are granted once per unique turn; inventory updates persist across restarts.

## 13) Metrics
### 13.1 Product KPIs
- Daily Active Users (DAU)
- Sessions monitored per DAU
- Completion alerts delivered per DAU
- Notification click-through rate
- Time-to-follow-up after completion alert
- Free-to-Pro conversion
- 30-day retention

### 13.2 Quality Metrics
- Event ingestion success rate
- False completion rate
- Duplicate reward rate
- App crash-free sessions

## 14) UX Requirements
- Command center must show all active sessions at a glance.
- Status colors/icons must be distinct and consistent.
- Completion events should animate lightly and be dismissible.
- Sound/notification controls must be simple and obvious.
- Free-tier gating must be explicit but non-blocking.

## 15) Privacy and Trust
- Process event payloads locally by default.
- Do not collect prompt content unless opt-in.
- Clear data retention controls and delete-all option.
- Transparent diagnostics export for support.

## 16) Risks and Mitigations
- **Risk:** Repo-level config overrides hide monitoring.
- **Mitigation:** Detect override and present one-click fix.

- **Risk:** Event model differences across tool versions.
- **Mitigation:** Provider adapters with version compatibility tests.

- **Risk:** Users perceive monetization as paywall on core utility.
- **Mitigation:** Keep core notifications in free tier.

## 17) Launch Strategy
- Phase 1: private alpha (10–30 power users).
- Phase 2: invite beta with pricing tests.
- Phase 3: public launch with onboarding wizard and referral loop.

## 18) v1 Exit Criteria
- >99% completion notification delivery in supported setups.
- <1% duplicate reward incidents.
- Positive retention signal (D30 >= 25% in early cohort).
- At least 3 clear value moments per active user per week.

