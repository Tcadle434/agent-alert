use crate::models::{DashboardSnapshot, NormalizedEvent, PlanTier};
use crate::stripe::BillingInterval;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonRequest {
    Ping,
    GetHealth,
    IngestEvent {
        event: NormalizedEvent,
    },
    GetSnapshot,
    SubscribeSnapshots,
    SetPlan {
        plan: PlanTier,
    },
    GetPlan,
    CreateCheckoutSession {
        interval: BillingInterval,
        client_reference_id: Option<String>,
    },
    PurchaseItem {
        item_id: String,
    },
    EquipItem {
        item_id: String,
    },
    UnequipItem {
        item_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonResponse {
    Pong,
    Health {
        status: String,
        sessions_tracked: usize,
        spool_depth: usize,
        server_time: String,
    },
    Ok,
    Snapshot {
        snapshot: DashboardSnapshot,
    },
    Plan {
        plan: PlanTier,
    },
    CheckoutSession {
        url: String,
    },
    Error {
        message: String,
    },
}
