use crate::constants::default_idle_timeout;
use crate::db::Database;
use crate::models::{
    Confidence, DashboardSnapshot, EventType, NormalizedEvent, PlanTier, Provider, SessionSnapshot,
    SessionState,
};
use crate::reward::{decide_reward, RewardDecisionContext, RewardPolicy};
use crate::settings::AppConfig;
use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use std::collections::HashMap;

const INFERRED_IDLE_TIMEOUT_SECS: i64 = 20;
const TURN_COMPLETE_IDLE_TIMEOUT_SECS: i64 = 8;
const TERMINAL_LOCK_SECS: i64 = 15;
const IDLE_HINT_MIN_SILENCE_SECS: i64 = 20;
const CLAUDE_APPROVAL_RELEASE_GRACE_SECS: i64 = 6;

#[derive(Debug, Clone)]
pub struct IngestResult {
    pub session_key: String,
    pub event_type: EventType,
    pub state: SessionState,
    pub reward_sparks: i64,
    pub reward_reason: Option<String>,
    pub should_notify_completion: bool,
}

#[derive(Debug)]
pub struct RuntimeState {
    sessions: HashMap<String, SessionSnapshot>,
    completion_history: HashMap<String, Vec<DateTime<Utc>>>,
    terminal_locks: HashMap<String, DateTime<Utc>>,
    plan: PlanTier,
    idle_timeout: Duration,
    reward_policy: RewardPolicy,
}

impl RuntimeState {
    pub fn new(plan: PlanTier) -> Self {
        Self {
            sessions: HashMap::new(),
            completion_history: HashMap::new(),
            terminal_locks: HashMap::new(),
            plan,
            idle_timeout: default_idle_timeout(),
            reward_policy: RewardPolicy::default(),
        }
    }

    pub fn set_plan(&mut self, plan: PlanTier) {
        self.plan = plan;
    }

    pub fn plan(&self) -> PlanTier {
        self.plan
    }

    pub fn preload_sessions(&mut self, sessions: Vec<SessionSnapshot>) {
        self.sessions = sessions
            .into_iter()
            .map(|session| (session.session_key.clone(), session))
            .collect();
    }

    pub fn apply_config(&mut self, config: &AppConfig) {
        self.idle_timeout = Duration::seconds(config.state.idle_timeout_secs.max(30));
        self.reward_policy.base_sparks = config.rewards.base_sparks.max(1);
        self.reward_policy.free_daily_cap = config.rewards.free_daily_cap.max(1);
        self.reward_policy.pro_daily_cap = config.rewards.pro_daily_cap.max(1);
        self.reward_policy.min_full_reward_elapsed_secs =
            config.rewards.min_full_reward_elapsed_secs.max(1);
    }

    pub fn has_non_pid_session_for_provider_pid(&self, provider: Provider, pid: u32) -> bool {
        let pid_key = format!("pid-{pid}");
        self.sessions.values().any(|session| {
            session.provider == provider
                && session.pid == Some(pid)
                && !matches!(
                    session.session_id.as_deref(),
                    Some(value)
                        if value == pid_key.as_str() || looks_like_synthetic_identity(Some(value))
                )
                && !matches!(
                    session.thread_id.as_deref(),
                    Some(value)
                        if value == pid_key.as_str() || looks_like_synthetic_identity(Some(value))
                )
        })
    }

    pub fn latest_non_probe_session_for_provider(
        &self,
        provider: Provider,
    ) -> Option<SessionSnapshot> {
        self.sessions
            .values()
            .filter(|session| session.provider == provider && !session_is_probe_identity(session))
            .max_by_key(|session| session.last_event_at)
            .cloned()
    }

    pub fn ingest_event(&mut self, event: NormalizedEvent, db: &Database) -> Result<IngestResult> {
        let key = event.session_key();
        let now = event.event_ts;

        let mut session = self
            .sessions
            .get(&key)
            .cloned()
            .unwrap_or_else(|| SessionSnapshot {
                session_key: key.clone(),
                provider: event.provider,
                session_id: event.session_id.clone(),
                thread_id: event.thread_id.clone(),
                pid: event.pid,
                cwd: event.cwd.clone(),
                state: SessionState::Idle,
                confidence: Confidence::Inferred,
                last_event_at: now,
                state_updated_at: now,
                last_message: None,
                turn_id: event.turn_id.clone(),
            });

        let prior_state_updated_at = session.state_updated_at;
        let prior_state = session.state;
        let prior_last_event_at = session.last_event_at;

        session.provider = event.provider;
        session.session_id = event.session_id.clone().or(session.session_id);
        session.thread_id = event.thread_id.clone().or(session.thread_id);
        session.pid = event.pid.or(session.pid);
        session.cwd = event.cwd.clone().or(session.cwd);
        session.turn_id = event.turn_id.clone().or(session.turn_id);
        session.last_event_at = now;
        session.last_message = event.message.clone().or(session.last_message);
        session.confidence = event.confidence;

        self.terminal_locks.retain(|_, until| *until > now);
        let lock_active = self
            .terminal_locks
            .get(&key)
            .is_some_and(|until| *until > now);

        let explicit_turn_start =
            is_explicit_turn_start_event(event.provider, event.event_type, event.confidence);

        if explicit_turn_start {
            self.terminal_locks.remove(&key);
        } else if is_terminal_state_event(event.event_type) {
            self.terminal_locks
                .insert(key.clone(), now + Duration::seconds(TERMINAL_LOCK_SECS));
        }

        let mut target_state = map_state(event.event_type);

        if lock_active
            && !explicit_turn_start
            && !is_terminal_state_event(event.event_type)
            && !matches!(event.event_type, EventType::ApprovalWait)
        {
            target_state = prior_state;
        }

        if matches!(prior_state, SessionState::WaitingApproval) {
            let elapsed_since_waiting = now
                .signed_duration_since(prior_state_updated_at)
                .num_seconds()
                .max(0);
            let claude_approval_activity = matches!(event.provider, Provider::Claude)
                && matches!(event.event_type, EventType::ToolStart | EventType::ToolEnd)
                && elapsed_since_waiting < CLAUDE_APPROVAL_RELEASE_GRACE_SECS;

            if matches!(event.event_type, EventType::IdleHint | EventType::Heartbeat)
                || claude_approval_activity
            {
                target_state = prior_state;
            }
        }

        if matches!(event.event_type, EventType::IdleHint) {
            let silence_secs = now
                .signed_duration_since(prior_last_event_at)
                .num_seconds()
                .max(0);
            if silence_secs < IDLE_HINT_MIN_SILENCE_SECS
                && matches!(
                    prior_state,
                    SessionState::Working
                        | SessionState::WaitingApproval
                        | SessionState::TurnComplete
                )
            {
                target_state = prior_state;
            }
        }

        if self.plan == PlanTier::Free && self.is_new_active_session_locked(&key) {
            target_state = SessionState::LockedByPlan;
        }

        if target_state != session.state {
            session.state = target_state;
            session.state_updated_at = now;
        }

        let payload = serde_json::to_string(&event.raw).unwrap_or_else(|_| "{}".to_string());
        db.insert_event(
            &event.event_id.to_string(),
            &key,
            event.provider,
            event.turn_id.as_deref(),
            &format!("{:?}", event.event_type),
            event.event_ts,
            &payload,
        )?;

        let mut reward_sparks = 0;
        let mut reward_reason = None;

        if matches!(event.event_type, EventType::TurnComplete)
            && matches!(event.confidence, Confidence::Verified)
        {
            let completion_turn_id = event
                .turn_id
                .clone()
                .or_else(|| Some(format!("event-{}", event.event_id)));
            let reward_session_id = session
                .session_id
                .clone()
                .or_else(|| event.session_id.clone())
                .unwrap_or_else(|| "unknown-session".to_string());
            let reward_thread_id = session
                .thread_id
                .clone()
                .or_else(|| event.thread_id.clone())
                .unwrap_or_else(|| "unknown-thread".to_string());
            let today = db.sparks_earned_today(now)?;
            let recent = self
                .completion_history
                .entry(key.clone())
                .or_default()
                .iter()
                .filter(|ts| now.signed_duration_since(**ts) <= Duration::minutes(15))
                .count();

            let elapsed = now
                .signed_duration_since(prior_state_updated_at)
                .num_seconds()
                .max(0);
            let decision = decide_reward(
                &self.reward_policy,
                &RewardDecisionContext {
                    plan: self.plan,
                    elapsed_since_state_change_secs: elapsed,
                    sparks_earned_today: today,
                    recent_completions_this_session: recent,
                },
            );

            if decision.granted {
                let inserted = db.grant_reward_once(
                    event.provider,
                    Some(reward_session_id.as_str()),
                    Some(reward_thread_id.as_str()),
                    completion_turn_id.as_deref(),
                    decision.sparks,
                    now,
                )?;

                if inserted {
                    reward_sparks = decision.sparks;
                    reward_reason = Some(decision.reason);
                    self.completion_history
                        .entry(key.clone())
                        .or_default()
                        .push(now);
                } else {
                    reward_reason = Some("duplicate turn completion".to_string());
                }
            } else {
                reward_reason = Some(decision.reason);
            }
        }

        db.upsert_session(&session)?;
        self.sessions.insert(key.clone(), session.clone());

        Ok(IngestResult {
            session_key: key,
            event_type: event.event_type,
            state: session.state,
            reward_sparks,
            reward_reason,
            should_notify_completion: matches!(event.event_type, EventType::TurnComplete),
        })
    }

    pub fn reconcile_idle(&mut self, now: DateTime<Utc>, db: &Database) -> Result<()> {
        let mut changed = Vec::new();
        self.terminal_locks.retain(|_, until| *until > now);

        for session in self.sessions.values_mut() {
            let timeout = if matches!(session.state, SessionState::TurnComplete) {
                Duration::seconds(TURN_COMPLETE_IDLE_TIMEOUT_SECS)
            } else if matches!(session.confidence, Confidence::Inferred) {
                Duration::seconds(INFERRED_IDLE_TIMEOUT_SECS)
            } else {
                self.idle_timeout
            };
            let stale = now.signed_duration_since(session.last_event_at) >= timeout;
            if stale {
                let can_timeout_to_idle = match session.state {
                    SessionState::Working => !matches!(session.confidence, Confidence::Verified),
                    SessionState::WaitingApproval | SessionState::TurnComplete => true,
                    _ => false,
                };

                if can_timeout_to_idle {
                    session.state = SessionState::Idle;
                    session.state_updated_at = now;
                    session.confidence = Confidence::Inferred;
                    changed.push(session.clone());
                }
            }
        }

        for session in changed {
            db.upsert_session(&session)?;
        }

        Ok(())
    }

    pub fn build_snapshot(&self, db: &Database, now: DateTime<Utc>) -> Result<DashboardSnapshot> {
        let mut data = db.snapshot_data(now)?;

        // Hide synthetic inferred sessions (probe/test/pid identities) from primary UX.
        data.sessions.retain(|session| {
            let synthetic_probe = session_is_probe_identity(session);
            !synthetic_probe || !matches!(session.confidence, Confidence::Inferred)
        });

        data.sessions
            .sort_by(|a, b| b.last_event_at.cmp(&a.last_event_at));

        Ok(DashboardSnapshot {
            plan_tier: data.plan,
            sessions: data.sessions,
            wallet: data.wallet,
            catalog: data.catalog,
            inventory: data.inventory,
            server_time: now,
        })
    }

    fn is_new_active_session_locked(&self, incoming_session_key: &str) -> bool {
        if self.sessions.contains_key(incoming_session_key) {
            return false;
        }

        let active_count = self
            .sessions
            .values()
            .filter(|session| {
                matches!(
                    session.state,
                    SessionState::Working
                        | SessionState::WaitingApproval
                        | SessionState::TurnComplete
                        | SessionState::Idle
                )
            })
            .count();

        active_count >= 1
    }
}

fn is_explicit_turn_start_event(
    provider: Provider,
    event_type: EventType,
    confidence: Confidence,
) -> bool {
    matches!(event_type, EventType::SessionStart | EventType::TurnStart)
        || (matches!(event_type, EventType::ToolStart)
            && matches!(provider, Provider::Claude)
            && matches!(confidence, Confidence::Verified))
}

fn is_terminal_state_event(event_type: EventType) -> bool {
    matches!(
        event_type,
        EventType::TurnComplete | EventType::Error | EventType::SessionEnd
    )
}

fn map_state(event_type: EventType) -> SessionState {
    match event_type {
        EventType::SessionStart
        | EventType::TurnStart
        | EventType::ToolStart
        | EventType::ToolEnd => SessionState::Working,
        EventType::ApprovalWait => SessionState::WaitingApproval,
        EventType::TurnComplete => SessionState::TurnComplete,
        EventType::IdleHint | EventType::Heartbeat => SessionState::Idle,
        EventType::Error => SessionState::Error,
        EventType::SessionEnd => SessionState::Exited,
    }
}

fn session_is_probe_identity(session: &SessionSnapshot) -> bool {
    looks_like_synthetic_identity(session.session_id.as_deref())
        || looks_like_synthetic_identity(session.thread_id.as_deref())
}

fn looks_like_synthetic_identity(value: Option<&str>) -> bool {
    let Some(identity) = value else {
        return false;
    };

    identity.starts_with("pid-")
        || identity.starts_with("probe-")
        || identity.starts_with("test-")
        || identity.starts_with("desktop-test-")
        || identity.starts_with("desktop-approval-test-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::models::{EventType, NormalizedEvent, Provider};
    use tempfile::TempDir;

    #[test]
    fn free_plan_locks_second_session() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Free);

        let mut first = NormalizedEvent::new(Provider::Claude, EventType::SessionStart);
        first.session_id = Some("s1".to_string());
        state.ingest_event(first, &db).expect("first event");

        let mut second = NormalizedEvent::new(Provider::Claude, EventType::SessionStart);
        second.session_id = Some("s2".to_string());
        let result = state.ingest_event(second, &db).expect("second event");

        assert_eq!(result.state, SessionState::LockedByPlan);
    }

    #[test]
    fn rewards_turn_complete_without_turn_id() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);

        let mut session_start = NormalizedEvent::new(Provider::Claude, EventType::SessionStart);
        session_start.session_id = Some("s1".to_string());
        state
            .ingest_event(session_start, &db)
            .expect("session_start ingest");

        let mut completion = NormalizedEvent::new(Provider::Claude, EventType::TurnComplete);
        completion.session_id = Some("s1".to_string());
        completion.turn_id = None;
        let result = state
            .ingest_event(completion, &db)
            .expect("completion ingest");

        assert!(result.reward_sparks > 0);
    }

    #[test]
    fn latest_non_probe_session_prefers_real_session() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);

        let mut probe = NormalizedEvent::new(Provider::Codex, EventType::IdleHint);
        probe.session_id = Some("probe-codex".to_string());
        probe.thread_id = Some("probe-codex".to_string());
        probe.confidence = Confidence::Inferred;
        state.ingest_event(probe, &db).expect("probe ingest");

        let mut real = NormalizedEvent::new(Provider::Codex, EventType::SessionStart);
        real.session_id = Some("real-session".to_string());
        real.thread_id = Some("real-session".to_string());
        state.ingest_event(real, &db).expect("real ingest");

        let latest = state
            .latest_non_probe_session_for_provider(Provider::Codex)
            .expect("expected non-probe session");
        assert_eq!(latest.session_id.as_deref(), Some("real-session"));
    }

    #[test]
    fn latest_non_probe_session_skips_desktop_test_sessions() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);

        let mut synthetic = NormalizedEvent::new(Provider::Claude, EventType::IdleHint);
        synthetic.session_id = Some("desktop-test-123".to_string());
        synthetic.thread_id = Some("desktop-test-123".to_string());
        synthetic.confidence = Confidence::Inferred;
        state
            .ingest_event(synthetic, &db)
            .expect("synthetic ingest");

        let mut real = NormalizedEvent::new(Provider::Claude, EventType::SessionStart);
        real.session_id = Some("claude-real".to_string());
        real.thread_id = Some("claude-real".to_string());
        state.ingest_event(real, &db).expect("real ingest");

        let latest = state
            .latest_non_probe_session_for_provider(Provider::Claude)
            .expect("expected non-synthetic session");
        assert_eq!(latest.session_id.as_deref(), Some("claude-real"));
    }

    #[test]
    fn terminal_lock_ignores_noise_after_completion() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);
        let base = Utc::now();

        let mut start = NormalizedEvent::new(Provider::Codex, EventType::TurnStart);
        start.session_id = Some("s1".to_string());
        start.thread_id = Some("s1".to_string());
        start.event_ts = base;
        state.ingest_event(start, &db).expect("start");

        let mut done = NormalizedEvent::new(Provider::Codex, EventType::TurnComplete);
        done.session_id = Some("s1".to_string());
        done.thread_id = Some("s1".to_string());
        done.event_ts = base + Duration::seconds(1);
        state.ingest_event(done, &db).expect("done");

        let mut noisy = NormalizedEvent::new(Provider::Codex, EventType::ToolStart);
        noisy.session_id = Some("s1".to_string());
        noisy.thread_id = Some("s1".to_string());
        noisy.event_ts = base + Duration::seconds(2);
        let result = state.ingest_event(noisy, &db).expect("noise");

        assert_eq!(result.state, SessionState::TurnComplete);
    }

    #[test]
    fn idle_hint_is_ignored_during_short_silence() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);
        let base = Utc::now();

        let mut start = NormalizedEvent::new(Provider::Codex, EventType::TurnStart);
        start.session_id = Some("s1".to_string());
        start.thread_id = Some("s1".to_string());
        start.event_ts = base;
        state.ingest_event(start, &db).expect("start");

        let mut hint = NormalizedEvent::new(Provider::Codex, EventType::IdleHint);
        hint.confidence = Confidence::Inferred;
        hint.session_id = Some("s1".to_string());
        hint.thread_id = Some("s1".to_string());
        hint.event_ts = base + Duration::seconds(5);
        let result = state.ingest_event(hint, &db).expect("hint");

        assert_eq!(result.state, SessionState::Working);
    }

    #[test]
    fn turn_complete_transitions_to_idle_quickly_without_new_turn() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);
        let base = Utc::now();

        let mut start = NormalizedEvent::new(Provider::Codex, EventType::TurnStart);
        start.session_id = Some("s1".to_string());
        start.thread_id = Some("s1".to_string());
        start.event_ts = base;
        state.ingest_event(start, &db).expect("start");

        let mut done = NormalizedEvent::new(Provider::Codex, EventType::TurnComplete);
        done.session_id = Some("s1".to_string());
        done.thread_id = Some("s1".to_string());
        done.event_ts = base + Duration::seconds(1);
        state.ingest_event(done, &db).expect("done");

        state
            .reconcile_idle(
                base + Duration::seconds(TURN_COMPLETE_IDLE_TIMEOUT_SECS + 2),
                &db,
            )
            .expect("reconcile");

        let latest = state
            .latest_non_probe_session_for_provider(Provider::Codex)
            .expect("session");
        assert_eq!(latest.state, SessionState::Idle);
    }

    #[test]
    fn verified_working_does_not_timeout_to_idle() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);
        let base = Utc::now();

        let mut start = NormalizedEvent::new(Provider::Codex, EventType::TurnStart);
        start.session_id = Some("s1".to_string());
        start.thread_id = Some("s1".to_string());
        start.confidence = Confidence::Verified;
        start.event_ts = base;
        state.ingest_event(start, &db).expect("start");

        state
            .reconcile_idle(base + Duration::minutes(30), &db)
            .expect("reconcile");

        let latest = state
            .latest_non_probe_session_for_provider(Provider::Codex)
            .expect("session");
        assert_eq!(latest.state, SessionState::Working);
        assert_eq!(latest.confidence, Confidence::Verified);
    }

    #[test]
    fn inferred_working_times_out_to_idle() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);
        let base = Utc::now();

        let mut start = NormalizedEvent::new(Provider::Codex, EventType::TurnStart);
        start.session_id = Some("s1".to_string());
        start.thread_id = Some("s1".to_string());
        start.confidence = Confidence::Inferred;
        start.event_ts = base;
        state.ingest_event(start, &db).expect("start");

        state
            .reconcile_idle(
                base + Duration::seconds(INFERRED_IDLE_TIMEOUT_SECS + 2),
                &db,
            )
            .expect("reconcile");

        let latest = state
            .latest_non_probe_session_for_provider(Provider::Codex)
            .expect("session");
        assert_eq!(latest.state, SessionState::Idle);
        assert_eq!(latest.confidence, Confidence::Inferred);
    }

    #[test]
    fn claude_waiting_approval_ignores_immediate_tool_activity() {
        let dir = TempDir::new().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let mut state = RuntimeState::new(PlanTier::Pro);
        let base = Utc::now();

        let mut start = NormalizedEvent::new(Provider::Claude, EventType::SessionStart);
        start.session_id = Some("s1".to_string());
        start.thread_id = Some("s1".to_string());
        start.event_ts = base;
        state.ingest_event(start, &db).expect("start");

        let mut wait = NormalizedEvent::new(Provider::Claude, EventType::ApprovalWait);
        wait.session_id = Some("s1".to_string());
        wait.thread_id = Some("s1".to_string());
        wait.event_ts = base + Duration::seconds(1);
        state.ingest_event(wait, &db).expect("wait");

        let mut immediate_tool = NormalizedEvent::new(Provider::Claude, EventType::ToolStart);
        immediate_tool.session_id = Some("s1".to_string());
        immediate_tool.thread_id = Some("s1".to_string());
        immediate_tool.event_ts = base + Duration::seconds(2);
        let immediate = state.ingest_event(immediate_tool, &db).expect("immediate");
        assert_eq!(immediate.state, SessionState::WaitingApproval);

        let mut delayed_tool = NormalizedEvent::new(Provider::Claude, EventType::ToolStart);
        delayed_tool.session_id = Some("s1".to_string());
        delayed_tool.thread_id = Some("s1".to_string());
        delayed_tool.event_ts = base + Duration::seconds(1 + CLAUDE_APPROVAL_RELEASE_GRACE_SECS + 1);
        let delayed = state.ingest_event(delayed_tool, &db).expect("delayed");
        assert_eq!(delayed.state, SessionState::Working);
    }
}
