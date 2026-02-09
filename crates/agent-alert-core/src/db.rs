use crate::models::{
    CosmeticItem, InventoryItem, PlanTier, Provider, SessionSnapshot, SessionState, WalletSnapshot,
};
use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;

pub struct PersistedSnapshotData {
    pub plan: PlanTier,
    pub sessions: Vec<SessionSnapshot>,
    pub wallet: WalletSnapshot,
    pub catalog: Vec<CosmeticItem>,
    pub inventory: Vec<InventoryItem>,
}

pub struct Database {
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RetentionCleanupSummary {
    pub events_cutoff: String,
    pub sessions_cutoff: String,
    pub events_matched: i64,
    pub events_deleted: i64,
    pub sessions_matched: i64,
    pub sessions_deleted: i64,
    pub session_events_deleted: i64,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed creating db dir {}", parent.display()))?;
        }

        let conn = Connection::open(path)
            .with_context(|| format!("failed opening db at {}", path.display()))?;

        let db = Self {
            conn: Mutex::new(conn),
        };

        db.run_migrations()?;
        db.seed_catalog()?;
        Ok(db)
    }

    fn run_migrations(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;

            CREATE TABLE IF NOT EXISTS sessions (
              session_key TEXT PRIMARY KEY,
              provider TEXT NOT NULL,
              session_id TEXT,
              thread_id TEXT,
              pid INTEGER,
              cwd TEXT,
              state TEXT NOT NULL,
              confidence TEXT NOT NULL,
              last_message TEXT,
              turn_id TEXT,
              last_event_at TEXT NOT NULL,
              state_updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS events (
              event_id TEXT PRIMARY KEY,
              session_key TEXT NOT NULL,
              provider TEXT NOT NULL,
              turn_id TEXT,
              event_type TEXT NOT NULL,
              event_ts TEXT NOT NULL,
              payload_json TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_events_session_ts ON events(session_key, event_ts);

            CREATE TABLE IF NOT EXISTS rewards_ledger (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              provider TEXT NOT NULL,
              session_id TEXT,
              thread_id TEXT,
              turn_id TEXT,
              granted_sparks INTEGER NOT NULL,
              granted_at TEXT NOT NULL,
              reward_date TEXT NOT NULL,
              UNIQUE(provider, session_id, thread_id, turn_id)
            );

            CREATE TABLE IF NOT EXISTS wallet (
              id INTEGER PRIMARY KEY CHECK(id = 1),
              balance INTEGER NOT NULL,
              updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS catalog (
              item_id TEXT PRIMARY KEY,
              name TEXT NOT NULL,
              rarity TEXT NOT NULL,
              category TEXT NOT NULL,
              price_sparks INTEGER NOT NULL,
              tier_required TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS inventory (
              item_id TEXT PRIMARY KEY,
              owned INTEGER NOT NULL,
              equipped INTEGER NOT NULL,
              acquired_at TEXT
            );

            CREATE TABLE IF NOT EXISTS entitlements (
              id INTEGER PRIMARY KEY CHECK(id = 1),
              plan TEXT NOT NULL,
              status TEXT NOT NULL,
              source TEXT NOT NULL,
              expires_at TEXT
            );
            "#,
        )
        .context("migration failed")?;

        conn.execute(
            "INSERT OR IGNORE INTO wallet (id, balance, updated_at) VALUES (1, 0, ?1)",
            params![Utc::now().to_rfc3339()],
        )
        .context("failed to bootstrap wallet row")?;

        conn.execute(
            "INSERT OR IGNORE INTO entitlements (id, plan, status, source, expires_at) VALUES (1, 'free', 'active', 'local', NULL)",
            params![],
        )
        .context("failed to bootstrap entitlement row")?;

        Ok(())
    }

    fn seed_catalog(&self) -> Result<()> {
        let default_items = vec![
            ("skin_default", "Default Bot", "common", "skin", 0, "free"),
            (
                "skin_coral_runner",
                "Coral Runner",
                "rare",
                "skin",
                120,
                "free",
            ),
            (
                "desk_bubble_plant",
                "Bubble Plant",
                "common",
                "room",
                80,
                "free",
            ),
            (
                "theme_sunrise_arcade",
                "Sunrise Arcade",
                "epic",
                "theme",
                350,
                "pro",
            ),
            (
                "skin_spark_captain",
                "Spark Captain",
                "epic",
                "skin",
                500,
                "pro",
            ),
            (
                "sound_chime_party",
                "Chime Party",
                "rare",
                "sound",
                220,
                "pro",
            ),
        ];

        let conn = self.conn.lock();
        for (id, name, rarity, category, price, tier) in default_items {
            conn.execute(
                "INSERT OR IGNORE INTO catalog (item_id, name, rarity, category, price_sparks, tier_required) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, name, rarity, category, price, tier],
            )
            .with_context(|| format!("failed seeding catalog item {id}"))?;
        }

        conn.execute(
            "INSERT OR IGNORE INTO inventory (item_id, owned, equipped, acquired_at) VALUES ('skin_default', 1, 1, ?1)",
            params![Utc::now().to_rfc3339()],
        )
        .context("failed seeding starter inventory")?;

        Ok(())
    }

    pub fn load_plan(&self) -> Result<PlanTier> {
        let conn = self.conn.lock();
        let raw: String = conn
            .query_row(
                "SELECT plan FROM entitlements WHERE id = 1",
                params![],
                |row| row.get(0),
            )
            .context("failed to load plan")?;

        parse_plan(&raw)
    }

    pub fn set_plan(&self, plan: PlanTier, source: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE entitlements SET plan = ?1, status='active', source=?2 WHERE id = 1",
            params![plan.to_string(), source],
        )
        .context("failed updating plan")?;
        Ok(())
    }

    pub fn upsert_session(&self, session: &SessionSnapshot) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            r#"
            INSERT INTO sessions (
              session_key, provider, session_id, thread_id, pid, cwd, state, confidence,
              last_message, turn_id, last_event_at, state_updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(session_key) DO UPDATE SET
              provider = excluded.provider,
              session_id = excluded.session_id,
              thread_id = excluded.thread_id,
              pid = excluded.pid,
              cwd = excluded.cwd,
              state = excluded.state,
              confidence = excluded.confidence,
              last_message = excluded.last_message,
              turn_id = excluded.turn_id,
              last_event_at = excluded.last_event_at,
              state_updated_at = excluded.state_updated_at
            "#,
            params![
                session.session_key,
                session.provider.to_string(),
                session.session_id,
                session.thread_id,
                session.pid,
                session.cwd,
                state_to_str(session.state),
                confidence_to_str(session.confidence),
                session.last_message,
                session.turn_id,
                session.last_event_at.to_rfc3339(),
                session.state_updated_at.to_rfc3339()
            ],
        )
        .context("failed upserting session")?;

        Ok(())
    }

    pub fn insert_event(
        &self,
        event_id: &str,
        session_key: &str,
        provider: Provider,
        turn_id: Option<&str>,
        event_type: &str,
        event_ts: DateTime<Utc>,
        payload_json: &str,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO events (event_id, session_key, provider, turn_id, event_type, event_ts, payload_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![event_id, session_key, provider.to_string(), turn_id, event_type, event_ts.to_rfc3339(), payload_json],
        )
        .context("failed inserting event")?;
        Ok(())
    }

    pub fn grant_reward_once(
        &self,
        provider: Provider,
        session_id: Option<&str>,
        thread_id: Option<&str>,
        turn_id: Option<&str>,
        sparks: i64,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        let Some(turn_id) = turn_id else {
            return Ok(false);
        };

        let conn = self.conn.lock();
        let date = now.format("%Y-%m-%d").to_string();
        let inserted = conn
            .execute(
                "INSERT OR IGNORE INTO rewards_ledger (provider, session_id, thread_id, turn_id, granted_sparks, granted_at, reward_date) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![provider.to_string(), session_id, thread_id, turn_id, sparks, now.to_rfc3339(), date],
            )
            .context("failed inserting rewards ledger")?;

        if inserted > 0 {
            conn.execute(
                "UPDATE wallet SET balance = balance + ?1, updated_at = ?2 WHERE id = 1",
                params![sparks, now.to_rfc3339()],
            )
            .context("failed updating wallet after reward")?;
            return Ok(true);
        }

        Ok(false)
    }

    pub fn sparks_earned_today(&self, now: DateTime<Utc>) -> Result<i64> {
        let conn = self.conn.lock();
        let date = now.format("%Y-%m-%d").to_string();
        let value: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(granted_sparks), 0) FROM rewards_ledger WHERE reward_date = ?1",
                params![date],
                |row| row.get(0),
            )
            .context("failed reading sparks earned today")?;
        Ok(value)
    }

    pub fn wallet(&self, now: DateTime<Utc>) -> Result<WalletSnapshot> {
        let conn = self.conn.lock();
        let balance: i64 = conn
            .query_row(
                "SELECT balance FROM wallet WHERE id = 1",
                params![],
                |row| row.get(0),
            )
            .context("failed loading wallet")?;

        drop(conn);
        let today = self.sparks_earned_today(now)?;

        Ok(WalletSnapshot {
            sparks_balance: balance,
            sparks_earned_today: today,
        })
    }

    pub fn purchase_item(&self, item_id: &str, plan: PlanTier, now: DateTime<Utc>) -> Result<()> {
        let conn = self.conn.lock();

        let item: Option<(i64, String)> = conn
            .query_row(
                "SELECT price_sparks, tier_required FROM catalog WHERE item_id = ?1",
                params![item_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .context("failed fetching catalog item")?;

        let Some((price, tier_required)) = item else {
            return Err(anyhow!("item not found"));
        };

        let required_plan = parse_plan(&tier_required)?;
        if matches!(required_plan, PlanTier::Pro) && matches!(plan, PlanTier::Free) {
            return Err(anyhow!("item requires pro tier"));
        }

        let already_owned: i64 = conn
            .query_row(
                "SELECT COALESCE(owned, 0) FROM inventory WHERE item_id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);

        if already_owned > 0 {
            return Ok(());
        }

        let balance: i64 = conn
            .query_row(
                "SELECT balance FROM wallet WHERE id = 1",
                params![],
                |row| row.get(0),
            )
            .context("failed fetching wallet balance")?;

        if balance < price {
            return Err(anyhow!("not enough sparks"));
        }

        conn.execute(
            "UPDATE wallet SET balance = balance - ?1, updated_at = ?2 WHERE id = 1",
            params![price, now.to_rfc3339()],
        )
        .context("failed debiting wallet")?;

        conn.execute(
            "INSERT INTO inventory (item_id, owned, equipped, acquired_at) VALUES (?1, 1, 0, ?2)
             ON CONFLICT(item_id) DO UPDATE SET owned = 1, acquired_at = excluded.acquired_at",
            params![item_id, now.to_rfc3339()],
        )
        .context("failed granting purchased inventory item")?;

        Ok(())
    }

    pub fn set_equipped(&self, item_id: &str, equipped: bool) -> Result<()> {
        let conn = self.conn.lock();

        let owned: i64 = conn
            .query_row(
                "SELECT COALESCE(owned, 0) FROM inventory WHERE item_id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);

        if owned == 0 {
            return Err(anyhow!("item not owned"));
        }

        if equipped {
            let category: String = conn
                .query_row(
                    "SELECT category FROM catalog WHERE item_id = ?1",
                    params![item_id],
                    |row| row.get(0),
                )
                .context("failed loading item category")?;

            conn.execute(
                "UPDATE inventory SET equipped = 0 WHERE item_id IN (SELECT item_id FROM catalog WHERE category = ?1)",
                params![category],
            )
            .context("failed clearing equipped state for category")?;
        }

        conn.execute(
            "UPDATE inventory SET equipped = ?1 WHERE item_id = ?2",
            params![i64::from(equipped), item_id],
        )
        .context("failed updating equipped state")?;
        Ok(())
    }

    pub fn cleanup_retention(
        &self,
        events_cutoff: DateTime<Utc>,
        sessions_cutoff: DateTime<Utc>,
        dry_run: bool,
    ) -> Result<RetentionCleanupSummary> {
        let events_cutoff_str = events_cutoff.to_rfc3339();
        let sessions_cutoff_str = sessions_cutoff.to_rfc3339();
        let conn = self.conn.lock();

        let events_matched: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE event_ts < ?1",
                params![events_cutoff_str],
                |row| row.get(0),
            )
            .context("failed counting stale events")?;

        let sessions_matched: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE last_event_at < ?1 AND state IN ('idle', 'exited', 'error')",
                params![sessions_cutoff_str],
                |row| row.get(0),
            )
            .context("failed counting stale sessions")?;

        let session_events_matched: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE session_key IN (SELECT session_key FROM sessions WHERE last_event_at < ?1 AND state IN ('idle', 'exited', 'error'))",
                params![sessions_cutoff_str],
                |row| row.get(0),
            )
            .context("failed counting events for stale sessions")?;

        if dry_run {
            return Ok(RetentionCleanupSummary {
                events_cutoff: events_cutoff_str,
                sessions_cutoff: sessions_cutoff_str,
                events_matched,
                events_deleted: 0,
                sessions_matched,
                sessions_deleted: 0,
                session_events_deleted: 0,
            });
        }

        let tx = conn
            .unchecked_transaction()
            .context("failed opening retention cleanup transaction")?;

        let events_deleted = tx
            .execute(
                "DELETE FROM events WHERE event_ts < ?1",
                params![events_cutoff.to_rfc3339()],
            )
            .context("failed deleting stale events")? as i64;

        let session_events_deleted = tx
            .execute(
                "DELETE FROM events WHERE session_key IN (SELECT session_key FROM sessions WHERE last_event_at < ?1 AND state IN ('idle', 'exited', 'error'))",
                params![sessions_cutoff.to_rfc3339()],
            )
            .context("failed deleting events for stale sessions")? as i64;

        let sessions_deleted = tx
            .execute(
                "DELETE FROM sessions WHERE last_event_at < ?1 AND state IN ('idle', 'exited', 'error')",
                params![sessions_cutoff.to_rfc3339()],
            )
            .context("failed deleting stale sessions")? as i64;

        tx.commit()
            .context("failed committing retention cleanup transaction")?;

        Ok(RetentionCleanupSummary {
            events_cutoff: events_cutoff_str,
            sessions_cutoff: sessions_cutoff_str,
            events_matched,
            events_deleted,
            sessions_matched,
            sessions_deleted,
            session_events_deleted: session_events_deleted.min(session_events_matched),
        })
    }

    pub fn snapshot_data(&self, now: DateTime<Utc>) -> Result<PersistedSnapshotData> {
        let plan = self.load_plan()?;
        let wallet = self.wallet(now)?;

        let conn = self.conn.lock();

        let mut sessions_stmt = conn
            .prepare(
                "SELECT session_key, provider, session_id, thread_id, pid, cwd, state, confidence, last_event_at, state_updated_at, last_message, turn_id FROM sessions",
            )
            .context("failed preparing sessions query")?;

        let sessions_iter = sessions_stmt
            .query_map(params![], |row| {
                Ok(SessionSnapshot {
                    session_key: row.get(0)?,
                    provider: parse_provider(row.get::<_, String>(1)?.as_str())
                        .unwrap_or(Provider::Claude),
                    session_id: row.get(2)?,
                    thread_id: row.get(3)?,
                    pid: row.get(4)?,
                    cwd: row.get(5)?,
                    state: parse_state(row.get::<_, String>(6)?.as_str())
                        .unwrap_or(SessionState::Idle),
                    confidence: parse_confidence(row.get::<_, String>(7)?.as_str())
                        .unwrap_or(crate::models::Confidence::Inferred),
                    last_event_at: parse_time(row.get::<_, String>(8)?.as_str()).unwrap_or(now),
                    state_updated_at: parse_time(row.get::<_, String>(9)?.as_str()).unwrap_or(now),
                    last_message: row.get(10)?,
                    turn_id: row.get(11)?,
                })
            })
            .context("failed reading sessions")?;

        let sessions = sessions_iter.collect::<std::result::Result<Vec<_>, _>>()?;

        let mut catalog_stmt = conn
            .prepare(
                "SELECT item_id, name, rarity, category, price_sparks, tier_required FROM catalog ORDER BY price_sparks",
            )
            .context("failed preparing catalog query")?;

        let catalog_iter = catalog_stmt
            .query_map(params![], |row| {
                let tier_required_str: String = row.get(5)?;
                let tier_required = parse_plan(&tier_required_str).unwrap_or(PlanTier::Free);
                Ok(CosmeticItem {
                    item_id: row.get(0)?,
                    name: row.get(1)?,
                    rarity: row.get(2)?,
                    category: row.get(3)?,
                    price_sparks: row.get(4)?,
                    tier_required,
                })
            })
            .context("failed reading catalog")?;

        let catalog = catalog_iter.collect::<std::result::Result<Vec<_>, _>>()?;

        let mut inv_stmt = conn
            .prepare("SELECT item_id, owned, equipped, acquired_at FROM inventory")
            .context("failed preparing inventory query")?;

        let inv_iter = inv_stmt
            .query_map(params![], |row| {
                let acquired_at: Option<String> = row.get(3)?;
                Ok(InventoryItem {
                    item_id: row.get(0)?,
                    owned: row.get::<_, i64>(1)? > 0,
                    equipped: row.get::<_, i64>(2)? > 0,
                    acquired_at: acquired_at
                        .as_deref()
                        .and_then(|value| parse_time(value).ok()),
                })
            })
            .context("failed reading inventory")?;

        let inventory = inv_iter.collect::<std::result::Result<Vec<_>, _>>()?;

        Ok(PersistedSnapshotData {
            plan,
            sessions,
            wallet,
            catalog,
            inventory,
        })
    }
}

fn state_to_str(state: SessionState) -> &'static str {
    match state {
        SessionState::Working => "working",
        SessionState::WaitingApproval => "waiting_approval",
        SessionState::TurnComplete => "turn_complete",
        SessionState::Idle => "idle",
        SessionState::Error => "error",
        SessionState::Exited => "exited",
        SessionState::LockedByPlan => "locked_by_plan",
    }
}

fn confidence_to_str(confidence: crate::models::Confidence) -> &'static str {
    match confidence {
        crate::models::Confidence::Verified => "verified",
        crate::models::Confidence::Inferred => "inferred",
    }
}

fn parse_plan(value: &str) -> Result<PlanTier> {
    match value {
        "free" => Ok(PlanTier::Free),
        "pro" => Ok(PlanTier::Pro),
        _ => Err(anyhow!("invalid plan: {value}")),
    }
}

fn parse_provider(value: &str) -> Result<Provider> {
    match value {
        "codex" => Ok(Provider::Codex),
        "claude" => Ok(Provider::Claude),
        _ => Err(anyhow!("invalid provider: {value}")),
    }
}

fn parse_state(value: &str) -> Result<SessionState> {
    match value {
        "working" => Ok(SessionState::Working),
        "waiting_approval" => Ok(SessionState::WaitingApproval),
        "turn_complete" => Ok(SessionState::TurnComplete),
        "idle" => Ok(SessionState::Idle),
        "error" => Ok(SessionState::Error),
        "exited" => Ok(SessionState::Exited),
        "locked_by_plan" => Ok(SessionState::LockedByPlan),
        _ => Err(anyhow!("invalid session state: {value}")),
    }
}

fn parse_confidence(value: &str) -> Result<crate::models::Confidence> {
    match value {
        "verified" => Ok(crate::models::Confidence::Verified),
        "inferred" => Ok(crate::models::Confidence::Inferred),
        _ => Err(anyhow!("invalid confidence: {value}")),
    }
}

fn parse_time(value: &str) -> Result<DateTime<Utc>> {
    let parsed = DateTime::parse_from_rfc3339(value)
        .with_context(|| format!("invalid timestamp: {value}"))?
        .with_timezone(&Utc);
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Confidence;
    use tempfile::TempDir;

    #[test]
    fn db_bootstraps_catalog() {
        let dir = TempDir::new().expect("tempdir");
        let db_path = dir.path().join("agent-alert.db");
        let db = Database::open(&db_path).expect("db open");

        let snapshot = db.snapshot_data(Utc::now()).expect("snapshot");
        assert!(!snapshot.catalog.is_empty());
        assert!(snapshot
            .inventory
            .iter()
            .any(|it| it.item_id == "skin_default"));
    }

    #[test]
    fn cleanup_retention_prunes_stale_idle_but_keeps_working() {
        let dir = TempDir::new().expect("tempdir");
        let db_path = dir.path().join("agent-alert.db");
        let db = Database::open(&db_path).expect("db open");
        let now = Utc::now();
        let old = now - chrono::Duration::days(40);
        let recent = now - chrono::Duration::days(2);

        let idle_old = SessionSnapshot {
            session_key: "claude:old-idle".to_string(),
            provider: Provider::Claude,
            session_id: Some("old-idle".to_string()),
            thread_id: Some("old-idle".to_string()),
            pid: None,
            cwd: None,
            state: SessionState::Idle,
            confidence: Confidence::Inferred,
            last_event_at: old,
            state_updated_at: old,
            last_message: Some("old".to_string()),
            turn_id: None,
        };
        db.upsert_session(&idle_old).expect("insert old idle");
        db.insert_event(
            "evt-old-idle",
            &idle_old.session_key,
            Provider::Claude,
            None,
            "IdleHint",
            old,
            "{}",
        )
        .expect("insert old idle event");

        let working_old = SessionSnapshot {
            session_key: "claude:old-working".to_string(),
            provider: Provider::Claude,
            session_id: Some("old-working".to_string()),
            thread_id: Some("old-working".to_string()),
            pid: None,
            cwd: None,
            state: SessionState::Working,
            confidence: Confidence::Inferred,
            last_event_at: old,
            state_updated_at: old,
            last_message: Some("working".to_string()),
            turn_id: None,
        };
        db.upsert_session(&working_old).expect("insert old working");
        db.insert_event(
            "evt-old-working",
            &working_old.session_key,
            Provider::Claude,
            None,
            "TurnStart",
            old,
            "{}",
        )
        .expect("insert old working event");

        let idle_recent = SessionSnapshot {
            session_key: "claude:recent-idle".to_string(),
            provider: Provider::Claude,
            session_id: Some("recent-idle".to_string()),
            thread_id: Some("recent-idle".to_string()),
            pid: None,
            cwd: None,
            state: SessionState::Idle,
            confidence: Confidence::Inferred,
            last_event_at: recent,
            state_updated_at: recent,
            last_message: Some("recent".to_string()),
            turn_id: None,
        };
        db.upsert_session(&idle_recent).expect("insert recent idle");
        db.insert_event(
            "evt-recent-idle",
            &idle_recent.session_key,
            Provider::Claude,
            None,
            "IdleHint",
            recent,
            "{}",
        )
        .expect("insert recent idle event");

        let summary = db
            .cleanup_retention(
                now - chrono::Duration::days(14),
                now - chrono::Duration::days(30),
                false,
            )
            .expect("cleanup");

        assert!(summary.events_deleted >= 2);
        assert!(summary.sessions_deleted >= 1);

        let snapshot = db.snapshot_data(now).expect("snapshot");
        assert!(snapshot
            .sessions
            .iter()
            .all(|session| session.session_key != "claude:old-idle"));
        assert!(snapshot
            .sessions
            .iter()
            .any(|session| session.session_key == "claude:old-working"));
        assert!(snapshot
            .sessions
            .iter()
            .any(|session| session.session_key == "claude:recent-idle"));
    }
}
