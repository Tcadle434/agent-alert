use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::{Display, Formatter};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Codex,
    Claude,
}

impl Display for Provider {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Provider::Codex => write!(f, "codex"),
            Provider::Claude => write!(f, "claude"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanTier {
    Free,
    Pro,
}

impl Display for PlanTier {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanTier::Free => write!(f, "free"),
            PlanTier::Pro => write!(f, "pro"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Working,
    WaitingApproval,
    TurnComplete,
    Idle,
    Error,
    Exited,
    LockedByPlan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Verified,
    Inferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    SessionStart,
    TurnStart,
    ToolStart,
    ToolEnd,
    ApprovalWait,
    TurnComplete,
    IdleHint,
    Error,
    SessionEnd,
    Heartbeat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedEvent {
    pub event_id: Uuid,
    pub provider: Provider,
    pub session_id: Option<String>,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
    pub pid: Option<u32>,
    pub cwd: Option<String>,
    pub event_type: EventType,
    pub event_ts: DateTime<Utc>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub raw: Value,
    pub confidence: Confidence,
}

impl NormalizedEvent {
    pub fn new(provider: Provider, event_type: EventType) -> Self {
        Self {
            event_id: Uuid::now_v7(),
            provider,
            session_id: None,
            thread_id: None,
            turn_id: None,
            pid: None,
            cwd: None,
            event_type,
            event_ts: Utc::now(),
            message: None,
            raw: Value::Null,
            confidence: Confidence::Verified,
        }
    }

    pub fn session_key(&self) -> String {
        let session_fragment = self
            .session_id
            .as_ref()
            .or(self.thread_id.as_ref())
            .map(ToString::to_string)
            .unwrap_or_else(|| "unknown".to_string());

        format!("{}:{}", self.provider, session_fragment)
    }

    pub fn turn_identity(&self) -> Option<String> {
        self.turn_id
            .as_ref()
            .map(ToString::to_string)
            .or_else(|| self.thread_id.as_ref().map(ToString::to_string))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub session_key: String,
    pub provider: Provider,
    pub session_id: Option<String>,
    pub thread_id: Option<String>,
    pub pid: Option<u32>,
    pub cwd: Option<String>,
    pub state: SessionState,
    pub confidence: Confidence,
    pub last_event_at: DateTime<Utc>,
    pub state_updated_at: DateTime<Utc>,
    pub last_message: Option<String>,
    pub turn_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalletSnapshot {
    pub sparks_balance: i64,
    pub sparks_earned_today: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CosmeticItem {
    pub item_id: String,
    pub name: String,
    pub rarity: String,
    pub price_sparks: i64,
    pub tier_required: PlanTier,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryItem {
    pub item_id: String,
    pub owned: bool,
    pub equipped: bool,
    pub acquired_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub plan_tier: PlanTier,
    pub sessions: Vec<SessionSnapshot>,
    pub wallet: WalletSnapshot,
    pub catalog: Vec<CosmeticItem>,
    pub inventory: Vec<InventoryItem>,
    pub server_time: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewardGrant {
    pub granted: bool,
    pub sparks: i64,
    pub reason: String,
}
