use agent_alert_core::integrations::{
    detect_project_overrides, install_integrations, rollback_integrations,
};
use agent_alert_core::notification::{MacNotifier, Notifier};
use agent_alert_core::paths::{db_path, ensure_runtime_dirs, run_dir, socket_path};
use agent_alert_core::provider::{
    event_name_from_claude_args, normalize_claude_payload, normalize_codex_payload,
};
use agent_alert_core::settings::{
    config_path, load_app_config, load_stripe_config, write_default_config_if_missing,
    write_default_stripe_config_if_missing, RetentionConfig, StripeConfigFile,
};
use agent_alert_core::socket::send_request;
use agent_alert_core::stripe::{
    create_checkout_session, derive_plan_update_from_event, verify_webhook_signature,
    webhook_secret,
};
use agent_alert_core::{
    BillingInterval, Confidence, DaemonRequest, DaemonResponse, DashboardSnapshot, Database,
    EventType, NormalizedEvent, PlanTier, Provider, RetentionCleanupSummary, RuntimeState,
    SessionState,
};
use anyhow::{Context, Result};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::Router;
use chrono::{DateTime, Utc};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal;
use tokio::sync::{broadcast, Mutex};
use tokio::time::{sleep, Duration};
use tracing::{error, info, warn};
use walkdir::WalkDir;

#[derive(Parser, Debug)]
#[command(name = "agent-alert")]
#[command(about = "Agent Alert daemon, bridge, and integration toolkit")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    Daemon(DaemonArgs),
    Cleanup(CleanupArgs),
    Bridge(BridgeArgs),
    CreateCheckout(CreateCheckoutArgs),
    InstallIntegrations(InstallIntegrationsArgs),
    RollbackIntegrations(RollbackIntegrationsArgs),
    DetectOverrides(DetectOverridesArgs),
    InstallLaunchAgent(InstallLaunchAgentArgs),
    RemoveLaunchAgent(RemoveLaunchAgentArgs),
    EmitTest(EmitTestArgs),
    Snapshot,
    SetPlan(SetPlanArgs),
    GetPlan,
    Purchase(PurchaseArgs),
    Equip(ItemArgs),
    Unequip(ItemArgs),
    Health,
    Diagnostics(DiagnosticsArgs),
    Ping,
}

#[derive(Args, Debug)]
struct DaemonArgs {
    #[arg(long, default_value_t = false)]
    no_notifications: bool,
}

#[derive(Args, Debug)]
struct CleanupArgs {
    #[arg(long, default_value_t = false)]
    dry_run: bool,
    #[arg(long)]
    events_days: Option<i64>,
    #[arg(long)]
    sessions_days: Option<i64>,
}

#[derive(Args, Debug)]
struct BridgeArgs {
    provider: BridgeProvider,
    #[arg(long)]
    event: Option<String>,
    #[arg(long)]
    payload: Option<String>,
    #[arg(trailing_var_arg = true)]
    args: Vec<String>,
}

#[derive(Args, Debug)]
struct CreateCheckoutArgs {
    #[arg(long, value_enum, default_value_t = CheckoutIntervalArg::Monthly)]
    interval: CheckoutIntervalArg,
    #[arg(long)]
    client_reference_id: Option<String>,
}

#[derive(ValueEnum, Clone, Debug)]
enum BridgeProvider {
    Codex,
    Claude,
}

#[derive(ValueEnum, Clone, Debug)]
enum CheckoutIntervalArg {
    Monthly,
    Annual,
}

#[derive(Args, Debug)]
struct InstallIntegrationsArgs {
    #[arg(long)]
    codex: bool,
    #[arg(long)]
    claude: bool,
    #[arg(long)]
    binary: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct RollbackIntegrationsArgs {
    #[arg(long)]
    codex: bool,
    #[arg(long)]
    claude: bool,
}

#[derive(Args, Debug)]
struct DetectOverridesArgs {
    #[arg(long)]
    dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
struct InstallLaunchAgentArgs {
    #[arg(long)]
    binary: Option<PathBuf>,
    #[arg(long, default_value_t = true)]
    load: bool,
}

#[derive(Args, Debug)]
struct RemoveLaunchAgentArgs {
    #[arg(long, default_value_t = true)]
    unload: bool,
}

#[derive(Args, Debug)]
struct EmitTestArgs {
    #[arg(long, value_enum)]
    provider: ProviderArg,
    #[arg(long)]
    session_id: Option<String>,
}

#[derive(ValueEnum, Clone, Debug)]
enum ProviderArg {
    Codex,
    Claude,
}

#[derive(Args, Debug)]
struct SetPlanArgs {
    #[arg(long, value_enum)]
    plan: PlanArg,
}

#[derive(ValueEnum, Clone, Debug)]
enum PlanArg {
    Free,
    Pro,
}

#[derive(Args, Debug)]
struct PurchaseArgs {
    item_id: String,
}

#[derive(Args, Debug)]
struct ItemArgs {
    item_id: String,
}

#[derive(Args, Debug)]
struct DiagnosticsArgs {
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SpoolEntry {
    event: NormalizedEvent,
}

#[derive(Debug, Clone)]
struct ProcessProbe {
    provider: Provider,
    pid: u32,
    cpu_percent: f32,
    command_line: String,
}

#[derive(Debug, Clone, Default)]
struct ProbeStabilityState {
    active: bool,
    active_streak: u8,
    idle_streak: u8,
}

#[derive(Debug, Clone, Copy)]
struct ProbeThresholds {
    activate_at: f32,
    deactivate_below: f32,
    activate_streak: u8,
    idle_streak: u8,
}

#[derive(Debug, Clone, Default)]
struct CodexTranscriptCursor {
    offset: u64,
    partial_line: String,
    session_id: Option<String>,
    cwd: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct CodexTranscriptSessionState {
    pending_approval_calls: HashSet<String>,
    last_activity_at: Option<DateTime<Utc>>,
    last_completion_at: Option<DateTime<Utc>>,
    pending_completion_at: Option<DateTime<Utc>>,
    pending_completion_message: Option<String>,
    last_emitted_state: Option<SessionState>,
    cwd: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct CodexTranscriptMonitor {
    initialized: bool,
    files: HashMap<PathBuf, CodexTranscriptCursor>,
    sessions: HashMap<String, CodexTranscriptSessionState>,
}

#[derive(Debug, Clone)]
struct NotificationPolicy {
    completion_enabled: bool,
    approval_enabled: bool,
}

#[derive(Clone)]
struct StripeWebhookServerState {
    db: Arc<Database>,
    runtime_state: Arc<Mutex<RuntimeState>>,
    stripe_config: StripeConfigFile,
    snapshot_tx: broadcast::Sender<DashboardSnapshot>,
    snapshot_fingerprint: Arc<Mutex<Option<String>>>,
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();
    let cli = Cli::parse();

    match cli.command {
        Commands::Daemon(args) => run_daemon(args).await,
        Commands::Cleanup(args) => run_cleanup(args),
        Commands::Bridge(args) => run_bridge(args).await,
        Commands::CreateCheckout(args) => run_create_checkout(args).await,
        Commands::InstallIntegrations(args) => run_install_integrations(args),
        Commands::RollbackIntegrations(args) => run_rollback_integrations(args),
        Commands::DetectOverrides(args) => run_detect_overrides(args),
        Commands::InstallLaunchAgent(args) => run_install_launch_agent(args),
        Commands::RemoveLaunchAgent(args) => run_remove_launch_agent(args),
        Commands::EmitTest(args) => run_emit_test(args).await,
        Commands::Snapshot => run_snapshot().await,
        Commands::SetPlan(args) => run_set_plan(args).await,
        Commands::GetPlan => run_get_plan().await,
        Commands::Purchase(args) => run_purchase(args).await,
        Commands::Equip(args) => run_equip(args, true).await,
        Commands::Unequip(args) => run_equip(args, false).await,
        Commands::Health => run_health().await,
        Commands::Diagnostics(args) => run_diagnostics(args),
        Commands::Ping => run_ping().await,
    }
}

fn init_logging() {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| "info".to_string());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

async fn run_daemon(args: DaemonArgs) -> Result<()> {
    ensure_runtime_dirs()?;
    let _ = write_default_config_if_missing();
    let _ = write_default_stripe_config_if_missing();
    let config = load_app_config().unwrap_or_default();
    let stripe_config = load_stripe_config().unwrap_or_default();
    let retention_policy = resolve_retention_policy(&config.retention, None, None, false);

    let db = Arc::new(Database::open(&db_path()?)?);
    if retention_policy.enabled {
        let summary = run_retention_cleanup(&db, &retention_policy, Utc::now(), false)?;
        info!(
            events_deleted = summary.events_deleted,
            sessions_deleted = summary.sessions_deleted,
            session_events_deleted = summary.session_events_deleted,
            "retention cleanup completed at daemon startup"
        );
    }
    let persisted = db.snapshot_data(Utc::now())?;

    let mut state = RuntimeState::new(persisted.plan);
    state.preload_sessions(persisted.sessions);
    state.apply_config(&config);

    let state = Arc::new(Mutex::new(state));
    let policy = if args.no_notifications {
        NotificationPolicy {
            completion_enabled: false,
            approval_enabled: false,
        }
    } else {
        NotificationPolicy {
            completion_enabled: config.notifications.completion_enabled,
            approval_enabled: config.notifications.approval_enabled,
        }
    };
    let process_probe_enabled = config.state.process_probe_enabled;
    let codex_transcript_enabled = config.state.codex_transcript_enabled;

    let policy = Arc::new(policy);
    let (snapshot_tx, _) = broadcast::channel::<DashboardSnapshot>(256);
    let snapshot_fingerprint = Arc::new(Mutex::new(None::<String>));
    let notifier: Option<Arc<dyn Notifier>> = if args.no_notifications {
        None
    } else {
        Some(Arc::new(MacNotifier::new(
            config.notifications.completion_sound.clone(),
            config.notifications.approval_sound.clone(),
        )))
    };

    let sock_path = socket_path()?;
    if sock_path.exists() {
        fs::remove_file(&sock_path)
            .with_context(|| format!("failed removing stale socket {}", sock_path.display()))?;
    }

    let listener = UnixListener::bind(&sock_path)
        .with_context(|| format!("failed binding socket {}", sock_path.display()))?;

    info!(path = %sock_path.display(), "agent-alert daemon started");

    if let Err(err) = start_stripe_webhook_server(
        &db,
        &state,
        stripe_config.clone(),
        snapshot_tx.clone(),
        snapshot_fingerprint.clone(),
    )
    .await
    {
        warn!(error = %err, "failed starting stripe webhook server");
    }

    replay_journal_events(&db, &state, notifier.clone(), policy.clone()).await?;
    replay_spool_events(&db, &state, notifier.clone(), policy.clone()).await?;
    let _ = broadcast_snapshot_if_changed(&db, &state, &snapshot_tx, &snapshot_fingerprint).await;

    let db_for_idle = db.clone();
    let state_for_idle = state.clone();
    let notifier_for_idle = notifier.clone();
    let policy_for_idle = policy.clone();
    let snapshot_tx_for_loop = snapshot_tx.clone();
    let snapshot_fingerprint_for_loop = snapshot_fingerprint.clone();
    let seen_codex_approvals = Arc::new(Mutex::new(HashSet::<String>::new()));
    let seen_codex_approvals_for_loop = seen_codex_approvals.clone();
    let retention_policy_for_loop = retention_policy.clone();
    let mut probe_state = HashMap::<Provider, ProbeStabilityState>::new();
    let mut codex_transcripts = CodexTranscriptMonitor::default();
    let mut next_retention_cleanup_at =
        Utc::now() + chrono::Duration::minutes(retention_policy_for_loop.cleanup_interval_mins);
    tokio::spawn(async move {
        loop {
            sleep(Duration::from_secs(2)).await;

            let mut locked = state_for_idle.lock().await;
            if let Err(err) = locked.reconcile_idle(Utc::now(), &db_for_idle) {
                warn!(error = %err, "idle reconciliation failed");
            }
            drop(locked);

            if let Err(err) = replay_spool_events(
                &db_for_idle,
                &state_for_idle,
                notifier_for_idle.clone(),
                policy_for_idle.clone(),
            )
            .await
            {
                warn!(error = %err, "spool replay failed");
            }

            if codex_transcript_enabled {
                if let Err(err) = reconcile_codex_transcript_events(
                    &db_for_idle,
                    &state_for_idle,
                    &mut codex_transcripts,
                    notifier_for_idle.clone(),
                    policy_for_idle.clone(),
                )
                .await
                {
                    warn!(error = %err, "codex transcript reconciliation failed");
                }
            }

            if process_probe_enabled {
                if let Err(err) =
                    reconcile_process_probes(&db_for_idle, &state_for_idle, &mut probe_state).await
                {
                    warn!(error = %err, "process probe reconciliation failed");
                }
            }

            if !codex_transcript_enabled {
                if let Err(err) = reconcile_codex_desktop_approvals(
                    &db_for_idle,
                    &state_for_idle,
                    &seen_codex_approvals_for_loop,
                )
                .await
                {
                    warn!(error = %err, "codex approval reconciliation failed");
                }
            }

            if retention_policy_for_loop.enabled && Utc::now() >= next_retention_cleanup_at {
                match run_retention_cleanup(
                    &db_for_idle,
                    &retention_policy_for_loop,
                    Utc::now(),
                    false,
                ) {
                    Ok(summary) => {
                        info!(
                            events_deleted = summary.events_deleted,
                            sessions_deleted = summary.sessions_deleted,
                            session_events_deleted = summary.session_events_deleted,
                            "scheduled retention cleanup completed"
                        );

                        if summary.sessions_deleted > 0 {
                            match db_for_idle.snapshot_data(Utc::now()) {
                                Ok(persisted) => {
                                    let mut lock = state_for_idle.lock().await;
                                    lock.preload_sessions(persisted.sessions);
                                }
                                Err(err) => {
                                    warn!(error = %err, "failed reloading sessions after cleanup");
                                }
                            }
                        }
                    }
                    Err(err) => warn!(error = %err, "scheduled retention cleanup failed"),
                }

                next_retention_cleanup_at = Utc::now()
                    + chrono::Duration::minutes(retention_policy_for_loop.cleanup_interval_mins);
            }

            let _ = broadcast_snapshot_if_changed(
                &db_for_idle,
                &state_for_idle,
                &snapshot_tx_for_loop,
                &snapshot_fingerprint_for_loop,
            )
            .await;
        }
    });

    loop {
        tokio::select! {
            accept = listener.accept() => {
                let (stream, _) = accept.context("failed accepting socket connection")?;
                let db = db.clone();
                let state = state.clone();
                let notifier = notifier.clone();
                let policy = policy.clone();
                let snapshot_tx = snapshot_tx.clone();
                let snapshot_fingerprint = snapshot_fingerprint.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_client(
                        stream,
                        db,
                        state,
                        notifier,
                        policy,
                        snapshot_tx,
                        snapshot_fingerprint,
                    )
                    .await
                    {
                        error!(error = %err, "client handling failed");
                    }
                });
            }
            _ = signal::ctrl_c() => {
                info!("received shutdown signal");
                break;
            }
        }
    }

    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }

    Ok(())
}

async fn broadcast_snapshot_if_changed(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    snapshot_tx: &broadcast::Sender<DashboardSnapshot>,
    snapshot_fingerprint: &Arc<Mutex<Option<String>>>,
) -> Result<()> {
    let snapshot = {
        let state_lock = state.lock().await;
        state_lock.build_snapshot(db, Utc::now())?
    };

    let fingerprint = serde_json::to_string(&snapshot).context("failed serializing snapshot")?;
    let mut guard = snapshot_fingerprint.lock().await;
    if guard.as_deref() == Some(fingerprint.as_str()) {
        return Ok(());
    }
    *guard = Some(fingerprint);
    drop(guard);

    let _ = snapshot_tx.send(snapshot);
    Ok(())
}

async fn handle_client(
    stream: UnixStream,
    db: Arc<Database>,
    state: Arc<Mutex<RuntimeState>>,
    notifier: Option<Arc<dyn Notifier>>,
    policy: Arc<NotificationPolicy>,
    snapshot_tx: broadcast::Sender<DashboardSnapshot>,
    snapshot_fingerprint: Arc<Mutex<Option<String>>>,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();
    let read = reader.read_line(&mut line).await?;

    if read == 0 {
        return Ok(());
    }

    let request = match serde_json::from_str::<DaemonRequest>(line.trim()) {
        Ok(request) => request,
        Err(err) => {
            let payload = serde_json::to_string(&DaemonResponse::Error {
                message: format!("invalid request: {err}"),
            })?;
            writer.write_all(payload.as_bytes()).await?;
            writer.write_all(b"\n").await?;
            writer.flush().await?;
            return Ok(());
        }
    };

    if matches!(request, DaemonRequest::SubscribeSnapshots) {
        let mut rx = snapshot_tx.subscribe();
        let _ =
            broadcast_snapshot_if_changed(&db, &state, &snapshot_tx, &snapshot_fingerprint).await;
        loop {
            let snapshot = match rx.recv().await {
                Ok(snapshot) => snapshot,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            };
            let payload = serde_json::to_string(&DaemonResponse::Snapshot { snapshot })?;
            if writer.write_all(payload.as_bytes()).await.is_err() {
                break;
            }
            if writer.write_all(b"\n").await.is_err() {
                break;
            }
            if writer.flush().await.is_err() {
                break;
            }
        }
        return Ok(());
    }

    let response = handle_request(
        request,
        db,
        state,
        notifier,
        policy,
        snapshot_tx,
        snapshot_fingerprint,
    )
    .await;

    let payload = serde_json::to_string(&response)?;
    writer.write_all(payload.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await?;

    Ok(())
}

async fn handle_request(
    request: DaemonRequest,
    db: Arc<Database>,
    state: Arc<Mutex<RuntimeState>>,
    notifier: Option<Arc<dyn Notifier>>,
    policy: Arc<NotificationPolicy>,
    snapshot_tx: broadcast::Sender<DashboardSnapshot>,
    snapshot_fingerprint: Arc<Mutex<Option<String>>>,
) -> DaemonResponse {
    match request {
        DaemonRequest::SubscribeSnapshots => DaemonResponse::Error {
            message: "SubscribeSnapshots is only supported as a streaming request".to_string(),
        },
        DaemonRequest::Ping => DaemonResponse::Pong,
        DaemonRequest::GetHealth => {
            let state_lock = state.lock().await;
            let now = Utc::now();
            let sessions_tracked = match state_lock.build_snapshot(&db, now) {
                Ok(snapshot) => snapshot.sessions.len(),
                Err(_) => 0,
            };
            let spool_depth = spool_depth().unwrap_or(0);
            DaemonResponse::Health {
                status: "ok".to_string(),
                sessions_tracked,
                spool_depth,
                server_time: now.to_rfc3339(),
            }
        }
        DaemonRequest::IngestEvent { event } => {
            if let Err(err) = append_journal_event(&event) {
                warn!(error = %err, "failed appending event journal");
            }
            let mut state_lock = state.lock().await;
            match state_lock.ingest_event(event.clone(), &db) {
                Ok(ingested) => {
                    if let Some(notifier) = notifier {
                        if ingested.should_notify_completion
                            && policy.completion_enabled
                            && !matches!(ingested.state, SessionState::LockedByPlan)
                        {
                            let message = format!(
                                "{} completed {}{}",
                                ingested.session_key,
                                if ingested.reward_sparks > 0 {
                                    format!("+{} Sparks", ingested.reward_sparks)
                                } else {
                                    "turn".to_string()
                                },
                                ingested
                                    .reward_reason
                                    .as_ref()
                                    .map(|reason| format!(" ({reason})"))
                                    .unwrap_or_default()
                            );
                            let _ = notifier.notify_turn_complete("Agent Alert", &message);
                        } else if matches!(ingested.event_type, EventType::ApprovalWait)
                            && policy.approval_enabled
                            && !matches!(ingested.state, SessionState::LockedByPlan)
                        {
                            let message =
                                format!("{} is waiting for approval", ingested.session_key);
                            let _ = notifier.notify_approval_needed("Agent Alert", &message);
                        }
                    }

                    drop(state_lock);
                    let _ = broadcast_snapshot_if_changed(
                        &db,
                        &state,
                        &snapshot_tx,
                        &snapshot_fingerprint,
                    )
                    .await;
                    DaemonResponse::Ok
                }
                Err(err) => DaemonResponse::Error {
                    message: format!("failed ingesting event: {err}"),
                },
            }
        }
        DaemonRequest::GetSnapshot => {
            let mut state_lock = state.lock().await;
            let now = Utc::now();
            if let Err(err) = state_lock.reconcile_idle(now, &db) {
                warn!(error = %err, "idle reconciliation failed during snapshot");
            }

            match state_lock.build_snapshot(&db, now) {
                Ok(snapshot) => DaemonResponse::Snapshot { snapshot },
                Err(err) => DaemonResponse::Error {
                    message: format!("failed building snapshot: {err}"),
                },
            }
        }
        DaemonRequest::SetPlan { plan } => {
            if let Err(err) = db.set_plan(plan, "local") {
                return DaemonResponse::Error {
                    message: format!("failed setting plan: {err}"),
                };
            }

            let mut state_lock = state.lock().await;
            state_lock.set_plan(plan);
            drop(state_lock);
            let _ = broadcast_snapshot_if_changed(&db, &state, &snapshot_tx, &snapshot_fingerprint)
                .await;
            DaemonResponse::Ok
        }
        DaemonRequest::GetPlan => {
            let state_lock = state.lock().await;
            DaemonResponse::Plan {
                plan: state_lock.plan(),
            }
        }
        DaemonRequest::CreateCheckoutSession {
            interval,
            client_reference_id,
        } => {
            let stripe_config = match load_stripe_config() {
                Ok(value) => value,
                Err(err) => {
                    return DaemonResponse::Error {
                        message: format!("failed loading stripe config: {err}"),
                    };
                }
            };

            match create_checkout_session(&stripe_config, interval, client_reference_id.as_deref())
                .await
            {
                Ok(url) => DaemonResponse::CheckoutSession { url },
                Err(err) => DaemonResponse::Error {
                    message: format!("failed creating checkout session: {err}"),
                },
            }
        }
        DaemonRequest::PurchaseItem { item_id } => {
            let state_lock = state.lock().await;
            let result = db.purchase_item(&item_id, state_lock.plan(), Utc::now());
            drop(state_lock);
            match result {
                Ok(()) => {
                    let _ = broadcast_snapshot_if_changed(
                        &db,
                        &state,
                        &snapshot_tx,
                        &snapshot_fingerprint,
                    )
                    .await;
                    DaemonResponse::Ok
                }
                Err(err) => DaemonResponse::Error {
                    message: format!("purchase failed: {err}"),
                },
            }
        }
        DaemonRequest::EquipItem { item_id } => match db.set_equipped(&item_id, true) {
            Ok(()) => {
                let _ =
                    broadcast_snapshot_if_changed(&db, &state, &snapshot_tx, &snapshot_fingerprint)
                        .await;
                DaemonResponse::Ok
            }
            Err(err) => DaemonResponse::Error {
                message: format!("equip failed: {err}"),
            },
        },
        DaemonRequest::UnequipItem { item_id } => match db.set_equipped(&item_id, false) {
            Ok(()) => {
                let _ =
                    broadcast_snapshot_if_changed(&db, &state, &snapshot_tx, &snapshot_fingerprint)
                        .await;
                DaemonResponse::Ok
            }
            Err(err) => DaemonResponse::Error {
                message: format!("unequip failed: {err}"),
            },
        },
    }
}

async fn run_bridge(args: BridgeArgs) -> Result<()> {
    ensure_runtime_dirs()?;

    let event = match args.provider {
        BridgeProvider::Codex => bridge_codex_event(args.payload, args.args)?,
        BridgeProvider::Claude => {
            let event_name = event_name_from_claude_args(args.event)?;
            bridge_claude_event(event_name, args.payload, args.args)?
        }
    };

    let request = DaemonRequest::IngestEvent {
        event: event.clone(),
    };

    match send_request(&socket_path()?, &request).await {
        Ok(DaemonResponse::Ok) => Ok(()),
        Ok(DaemonResponse::Error { message }) => {
            append_spool_event(&event)?;
            warn!(error = %message, "daemon rejected event, event spooled");
            Ok(())
        }
        Ok(_) => Ok(()),
        Err(err) => {
            append_spool_event(&event)?;
            warn!(error = %err, "daemon unreachable, event spooled");
            Ok(())
        }
    }
}

#[derive(Debug, Clone)]
struct ResolvedRetentionPolicy {
    enabled: bool,
    events_retention_days: i64,
    sessions_retention_days: i64,
    cleanup_interval_mins: i64,
}

#[derive(Debug, Serialize)]
struct CleanupCommandOutput {
    dry_run: bool,
    enabled: bool,
    events_retention_days: i64,
    sessions_retention_days: i64,
    cleanup_interval_mins: i64,
    summary: RetentionCleanupSummary,
}

fn resolve_retention_policy(
    config: &RetentionConfig,
    events_override: Option<i64>,
    sessions_override: Option<i64>,
    force_enable: bool,
) -> ResolvedRetentionPolicy {
    let events_retention_days = events_override
        .unwrap_or(config.events_retention_days)
        .max(1);
    let sessions_retention_days = sessions_override
        .unwrap_or(config.sessions_retention_days)
        .max(1);
    let cleanup_interval_mins = config.cleanup_interval_mins.max(5);

    ResolvedRetentionPolicy {
        enabled: force_enable || config.enabled,
        events_retention_days,
        sessions_retention_days,
        cleanup_interval_mins,
    }
}

fn run_retention_cleanup(
    db: &Database,
    policy: &ResolvedRetentionPolicy,
    now: DateTime<Utc>,
    dry_run: bool,
) -> Result<RetentionCleanupSummary> {
    let events_cutoff = now - chrono::Duration::days(policy.events_retention_days);
    let sessions_cutoff = now - chrono::Duration::days(policy.sessions_retention_days);
    db.cleanup_retention(events_cutoff, sessions_cutoff, dry_run)
}

fn run_cleanup(args: CleanupArgs) -> Result<()> {
    ensure_runtime_dirs()?;
    let config = load_app_config().unwrap_or_default();
    let policy = resolve_retention_policy(
        &config.retention,
        args.events_days,
        args.sessions_days,
        true,
    );
    let db = Database::open(&db_path()?)?;
    let summary = run_retention_cleanup(&db, &policy, Utc::now(), args.dry_run)?;

    let output = CleanupCommandOutput {
        dry_run: args.dry_run,
        enabled: policy.enabled,
        events_retention_days: policy.events_retention_days,
        sessions_retention_days: policy.sessions_retention_days,
        cleanup_interval_mins: policy.cleanup_interval_mins,
        summary,
    };

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn run_install_integrations(args: InstallIntegrationsArgs) -> Result<()> {
    ensure_runtime_dirs()?;

    let binary = if let Some(path) = args.binary {
        path
    } else {
        std::env::current_exe().context("failed resolving current binary")?
    };

    let (install_codex, install_claude) = if !args.codex && !args.claude {
        (true, true)
    } else {
        (args.codex, args.claude)
    };

    let summary = install_integrations(&binary, install_codex, install_claude)?;
    println!("{}", serde_json::to_string_pretty(&summary)?);
    Ok(())
}

fn run_rollback_integrations(args: RollbackIntegrationsArgs) -> Result<()> {
    ensure_runtime_dirs()?;
    let (rollback_codex, rollback_claude) = if !args.codex && !args.claude {
        (true, true)
    } else {
        (args.codex, args.claude)
    };

    let summary = rollback_integrations(rollback_codex, rollback_claude)?;
    println!("{}", serde_json::to_string_pretty(&summary)?);
    Ok(())
}

fn run_detect_overrides(args: DetectOverridesArgs) -> Result<()> {
    let dir = args
        .dir
        .unwrap_or_else(|| std::env::current_dir().expect("current dir"));
    let overrides = detect_project_overrides(&dir);
    println!("{}", serde_json::to_string_pretty(&overrides)?);
    Ok(())
}

fn run_diagnostics(args: DiagnosticsArgs) -> Result<()> {
    ensure_runtime_dirs()?;
    let now = Utc::now();
    let cwd = std::env::current_dir().context("failed reading cwd")?;
    let overrides = detect_project_overrides(&cwd);
    let socket = socket_path()?;
    let db = db_path()?;
    let cfg_path = config_path()?;
    let app_cfg = load_app_config().unwrap_or_default();
    let spool = spool_depth().unwrap_or(0);

    let payload = serde_json::json!({
        "generated_at": now.to_rfc3339(),
        "cwd": cwd,
        "socket_path": socket,
        "socket_exists": socket.exists(),
        "db_path": db,
        "db_exists": db.exists(),
        "config_path": cfg_path,
        "config_exists": cfg_path.exists(),
        "spool_depth": spool,
        "notifications": app_cfg.notifications,
        "retention": app_cfg.retention,
        "billing": {
            "provider": "stripe",
            "checkout_url": app_cfg.billing.stripe_checkout_url
        },
        "overrides": overrides
    });

    if let Some(out) = args.out {
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&out, serde_json::to_string_pretty(&payload)?)?;
        println!("{}", out.display());
    } else {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    }

    Ok(())
}

fn run_install_launch_agent(args: InstallLaunchAgentArgs) -> Result<()> {
    ensure_runtime_dirs()?;

    let binary = if let Some(path) = args.binary {
        path
    } else {
        std::env::current_exe().context("failed resolving current binary")?
    };

    let home = std::env::var("HOME").context("HOME is not set")?;
    let launch_agents = PathBuf::from(&home).join("Library/LaunchAgents");
    let logs_dir = PathBuf::from(&home).join(".agent-alert/log");
    fs::create_dir_all(&launch_agents)?;
    fs::create_dir_all(&logs_dir)?;

    let plist_path = launch_agents.join("com.agentalert.daemon.plist");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
  <dict>
    <key>Label</key>
    <string>com.agentalert.daemon</string>
    <key>ProgramArguments</key>
    <array>
      <string>{}</string>
      <string>daemon</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>{}</string>
    <key>StandardErrorPath</key>
    <string>{}</string>
  </dict>
</plist>
"#,
        xml_escape(binary.display().to_string().as_str()),
        xml_escape(
            logs_dir
                .join("daemon.out.log")
                .display()
                .to_string()
                .as_str()
        ),
        xml_escape(
            logs_dir
                .join("daemon.err.log")
                .display()
                .to_string()
                .as_str()
        )
    );

    fs::write(&plist_path, plist)?;

    if args.load {
        let uid = current_uid().unwrap_or_else(|| "501".to_string());
        let _ = std::process::Command::new("launchctl")
            .args([
                "bootout",
                &format!("gui/{uid}"),
                plist_path.to_string_lossy().as_ref(),
            ])
            .status();
        let bootstrap = std::process::Command::new("launchctl")
            .args([
                "bootstrap",
                &format!("gui/{uid}"),
                plist_path.to_string_lossy().as_ref(),
            ])
            .status();

        if let Ok(status) = bootstrap {
            if !status.success() {
                warn!("launchctl bootstrap returned non-zero; plist written but not loaded");
            }
        }
    }

    println!(
        "{}",
        serde_json::json!({
            "plist_path": plist_path,
            "loaded": args.load
        })
    );
    Ok(())
}

fn run_remove_launch_agent(args: RemoveLaunchAgentArgs) -> Result<()> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    let plist_path = PathBuf::from(home).join("Library/LaunchAgents/com.agentalert.daemon.plist");

    if args.unload && plist_path.exists() {
        let uid = current_uid().unwrap_or_else(|| "501".to_string());
        let _ = std::process::Command::new("launchctl")
            .args([
                "bootout",
                &format!("gui/{uid}"),
                plist_path.to_string_lossy().as_ref(),
            ])
            .status();
    }

    if plist_path.exists() {
        fs::remove_file(&plist_path)?;
    }

    println!(
        "{}",
        serde_json::json!({
            "removed": true,
            "plist_path": plist_path
        })
    );
    Ok(())
}

async fn run_emit_test(args: EmitTestArgs) -> Result<()> {
    ensure_runtime_dirs()?;

    let provider = match args.provider {
        ProviderArg::Codex => Provider::Codex,
        ProviderArg::Claude => Provider::Claude,
    };

    let mut event = NormalizedEvent::new(provider, EventType::TurnComplete);
    event.session_id = args
        .session_id
        .or_else(|| Some(format!("test-{}", Utc::now().timestamp())));
    event.thread_id = event.session_id.clone();
    event.turn_id = Some(format!("turn-{}", Utc::now().timestamp_millis()));
    event.cwd = Some(std::env::current_dir()?.display().to_string());
    event.message = Some("Agent Alert test completion".to_string());

    let response = send_request(&socket_path()?, &DaemonRequest::IngestEvent { event }).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_snapshot() -> Result<()> {
    let response = send_request(&socket_path()?, &DaemonRequest::GetSnapshot).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_set_plan(args: SetPlanArgs) -> Result<()> {
    let plan = match args.plan {
        PlanArg::Free => PlanTier::Free,
        PlanArg::Pro => PlanTier::Pro,
    };

    let response = send_request(&socket_path()?, &DaemonRequest::SetPlan { plan }).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_get_plan() -> Result<()> {
    let response = send_request(&socket_path()?, &DaemonRequest::GetPlan).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_purchase(args: PurchaseArgs) -> Result<()> {
    let response = send_request(
        &socket_path()?,
        &DaemonRequest::PurchaseItem {
            item_id: args.item_id,
        },
    )
    .await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_equip(args: ItemArgs, equip: bool) -> Result<()> {
    let request = if equip {
        DaemonRequest::EquipItem {
            item_id: args.item_id,
        }
    } else {
        DaemonRequest::UnequipItem {
            item_id: args.item_id,
        }
    };
    let response = send_request(&socket_path()?, &request).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_ping() -> Result<()> {
    let response = send_request(&socket_path()?, &DaemonRequest::Ping).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_health() -> Result<()> {
    let response = send_request(&socket_path()?, &DaemonRequest::GetHealth).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

async fn run_create_checkout(args: CreateCheckoutArgs) -> Result<()> {
    let interval = match args.interval {
        CheckoutIntervalArg::Monthly => BillingInterval::Monthly,
        CheckoutIntervalArg::Annual => BillingInterval::Annual,
    };

    let response = send_request(
        &socket_path()?,
        &DaemonRequest::CreateCheckoutSession {
            interval,
            client_reference_id: args.client_reference_id,
        },
    )
    .await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

fn bridge_codex_event(payload: Option<String>, args: Vec<String>) -> Result<NormalizedEvent> {
    let payload = payload
        .or_else(read_stdin_if_available)
        .or_else(|| infer_payload_from_args(&args))
        .unwrap_or_else(|| "{}".to_string());

    normalize_codex_payload(&payload)
}

fn bridge_claude_event(
    event_name: String,
    payload: Option<String>,
    args: Vec<String>,
) -> Result<NormalizedEvent> {
    let payload = payload
        .or_else(read_stdin_if_available)
        .or_else(|| infer_payload_from_args(&args))
        .unwrap_or_else(|| "{}".to_string());

    normalize_claude_payload(&event_name, &payload)
}

fn read_stdin_if_available() -> Option<String> {
    if std::io::stdin().is_terminal() {
        return None;
    }

    let mut buf = String::new();
    let mut stdin = std::io::stdin();
    match stdin.read_to_string(&mut buf) {
        Ok(_) if !buf.trim().is_empty() => Some(buf),
        _ => None,
    }
}

fn infer_payload_from_args(args: &[String]) -> Option<String> {
    if args.is_empty() {
        return None;
    }

    if args.len() == 1 {
        let first = &args[0];
        if first.trim_start().starts_with('{') {
            return Some(first.clone());
        }

        return Some(
            serde_json::json!({
                "event": first,
                "raw_args": args,
            })
            .to_string(),
        );
    }

    if args[0].trim_start().starts_with('{') {
        return Some(args.join(" "));
    }

    Some(
        serde_json::json!({
            "event": args[0],
            "message": args[1],
            "raw_args": args,
        })
        .to_string(),
    )
}

fn spool_path() -> Result<PathBuf> {
    Ok(run_dir()?.join("pending-events.jsonl"))
}

fn journal_path() -> Result<PathBuf> {
    Ok(run_dir()?.join("journal-events.jsonl"))
}

fn spool_depth() -> Result<usize> {
    let path = spool_path()?;
    if !path.exists() {
        return Ok(0);
    }
    let text = fs::read_to_string(path)?;
    Ok(text.lines().filter(|line| !line.trim().is_empty()).count())
}

fn append_journal_event(event: &NormalizedEvent) -> Result<()> {
    let path = journal_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let entry = SpoolEntry {
        event: event.clone(),
    };
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(serde_json::to_string(&entry)?.as_bytes())?;
    file.write_all(b"\n")?;
    file.flush()?;
    Ok(())
}

fn append_spool_event(event: &NormalizedEvent) -> Result<()> {
    let path = spool_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let entry = SpoolEntry {
        event: event.clone(),
    };

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(serde_json::to_string(&entry)?.as_bytes())?;
    file.write_all(b"\n")?;
    file.flush()?;
    Ok(())
}

async fn replay_journal_events(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    notifier: Option<Arc<dyn Notifier>>,
    policy: Arc<NotificationPolicy>,
) -> Result<()> {
    let path = journal_path()?;
    if !path.exists() {
        return Ok(());
    }

    let text = fs::read_to_string(&path)?;
    if text.trim().is_empty() {
        return Ok(());
    }

    let lines = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>();
    let mut keep = Vec::new();
    let keep_from = lines.len().saturating_sub(2000);

    for (index, line) in lines.iter().enumerate() {
        let parsed = serde_json::from_str::<SpoolEntry>(line);
        let Ok(entry) = parsed else {
            continue;
        };

        let mut state_lock = state.lock().await;
        let result = state_lock.ingest_event(entry.event, db);
        drop(state_lock);

        if let Ok(ingested) = result {
            if let Some(notifier) = notifier.as_ref() {
                if ingested.should_notify_completion && policy.completion_enabled {
                    let _ = notifier.notify_turn_complete(
                        "Agent Alert",
                        &format!("{} completion recovered from journal", ingested.session_key),
                    );
                }
            }
        }

        if index >= keep_from {
            keep.push((*line).to_string());
        }
    }

    if keep.is_empty() {
        fs::write(&path, "")?;
    } else {
        fs::write(&path, keep.join("\n") + "\n")?;
    }

    Ok(())
}

async fn replay_spool_events(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    notifier: Option<Arc<dyn Notifier>>,
    policy: Arc<NotificationPolicy>,
) -> Result<()> {
    let path = spool_path()?;
    if !path.exists() {
        return Ok(());
    }

    let text = fs::read_to_string(&path)?;
    if text.trim().is_empty() {
        return Ok(());
    }

    let mut remaining = Vec::new();

    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }

        let parsed = serde_json::from_str::<SpoolEntry>(line);
        let Ok(entry) = parsed else {
            continue;
        };

        let mut state_lock = state.lock().await;
        let _ = append_journal_event(&entry.event);
        let result = state_lock.ingest_event(entry.event.clone(), db);
        drop(state_lock);

        match result {
            Ok(ingested) => {
                if let Some(notifier) = notifier.as_ref() {
                    if ingested.should_notify_completion && policy.completion_enabled {
                        let _ = notifier.notify_turn_complete(
                            "Agent Alert",
                            &format!("{} completion recovered from queue", ingested.session_key),
                        );
                    }
                }
            }
            Err(_) => remaining.push(line.to_string()),
        }
    }

    if remaining.is_empty() {
        fs::write(&path, "")?;
    } else {
        fs::write(&path, remaining.join("\n") + "\n")?;
    }

    Ok(())
}

fn codex_session_id_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})\.jsonl$",
        )
        .expect("valid codex session filename regex")
    })
}

fn codex_sessions_root() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".codex/sessions"))
}

fn discover_codex_session_files(root: &PathBuf) -> Vec<PathBuf> {
    if !root.exists() {
        return Vec::new();
    }

    WalkDir::new(root)
        .into_iter()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if !name.ends_with(".jsonl") || !name.starts_with("rollout-") {
                return None;
            }
            Some(path.to_path_buf())
        })
        .collect()
}

fn parse_codex_session_id_from_path(path: &PathBuf) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    codex_session_id_regex()
        .captures(name)
        .and_then(|cap| cap.get(1))
        .map(|value| value.as_str().to_string())
}

fn parse_codex_event_ts(value: Option<&str>) -> DateTime<Utc> {
    value
        .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
        .map(|ts| ts.with_timezone(&Utc))
        .unwrap_or_else(Utc::now)
}

fn codex_function_call_requires_approval(arguments_raw: Option<&str>) -> bool {
    let Some(arguments_raw) = arguments_raw else {
        return false;
    };

    if let Ok(parsed) = serde_json::from_str::<Value>(arguments_raw) {
        if parsed
            .get("sandbox_permissions")
            .and_then(Value::as_str)
            .is_some_and(|value| value.eq_ignore_ascii_case("require_escalated"))
        {
            return true;
        }
    }

    arguments_raw.contains("require_escalated")
}

fn codex_function_call_justification(arguments_raw: Option<&str>) -> Option<String> {
    let raw = arguments_raw?;
    let parsed = serde_json::from_str::<Value>(raw).ok()?;
    parsed
        .get("justification")
        .and_then(Value::as_str)
        .map(|value| value.to_string())
}

fn codex_event_type_state(event_type: EventType) -> SessionState {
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

fn codex_activity_event(
    session_id: &str,
    session: &mut CodexTranscriptSessionState,
    ts: DateTime<Utc>,
    event_type: EventType,
    raw: Value,
    message: Option<String>,
) -> NormalizedEvent {
    let mut event = NormalizedEvent::new(Provider::Codex, event_type);
    event.session_id = Some(session_id.to_string());
    event.thread_id = Some(session_id.to_string());
    event.cwd = session.cwd.clone();
    event.event_ts = ts;
    event.raw = raw;
    event.confidence = Confidence::Verified;
    event.message = message;

    if matches!(event_type, EventType::TurnComplete) {
        session.last_completion_at = Some(ts);
        session.pending_completion_at = None;
        session.pending_completion_message = None;
    } else {
        session.last_activity_at = Some(ts);
        session.pending_completion_at = None;
        session.pending_completion_message = None;
    }
    session.last_emitted_state = Some(codex_event_type_state(event_type));
    event
}

fn codex_response_item_message_text(payload: &Value) -> Option<String> {
    payload
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find_map(|item| {
                if item
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("output_text"))
                {
                    return item
                        .get("text")
                        .and_then(Value::as_str)
                        .map(|s| s.to_string());
                }
                None
            })
        })
}

fn codex_touch_activity(
    session: &mut CodexTranscriptSessionState,
    ts: DateTime<Utc>,
    clear_pending_completion: bool,
) {
    session.last_activity_at = Some(ts);
    if clear_pending_completion {
        session.pending_completion_at = None;
        session.pending_completion_message = None;
    }
}

fn parse_codex_transcript_line(
    line: &str,
    cursor: &mut CodexTranscriptCursor,
    sessions: &mut HashMap<String, CodexTranscriptSessionState>,
) -> Vec<NormalizedEvent> {
    let parsed = match serde_json::from_str::<Value>(line) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };

    let entry_type = parsed
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if entry_type.is_empty() {
        return Vec::new();
    }

    let payload = parsed.get("payload").cloned().unwrap_or(Value::Null);
    let event_ts = parse_codex_event_ts(parsed.get("timestamp").and_then(Value::as_str));

    if entry_type == "session_meta" {
        if let Some(id) = payload.get("id").and_then(Value::as_str) {
            cursor.session_id = Some(id.to_string());
        }
        if let Some(cwd) = payload.get("cwd").and_then(Value::as_str) {
            cursor.cwd = Some(cwd.to_string());
        }
    }

    let Some(session_id) = cursor.session_id.clone() else {
        return Vec::new();
    };

    let session = sessions.entry(session_id.clone()).or_default();
    if session.cwd.is_none() {
        session.cwd = cursor.cwd.clone();
    }
    if let Some(cwd) = payload.get("cwd").and_then(Value::as_str) {
        let cwd = cwd.to_string();
        cursor.cwd = Some(cwd.clone());
        session.cwd = Some(cwd);
    }

    let mut events = Vec::new();

    match entry_type.as_str() {
        "session_meta" => {
            if session.last_emitted_state.is_none() {
                events.push(codex_activity_event(
                    &session_id,
                    session,
                    event_ts,
                    EventType::SessionStart,
                    parsed,
                    Some("Codex session started".to_string()),
                ));
            }
        }
        "turn_context" => {
            if session.pending_approval_calls.is_empty()
                && !matches!(session.last_emitted_state, Some(SessionState::Working))
            {
                events.push(codex_activity_event(
                    &session_id,
                    session,
                    event_ts,
                    EventType::TurnStart,
                    parsed,
                    Some("Codex turn started".to_string()),
                ));
            } else {
                codex_touch_activity(session, event_ts, true);
            }
        }
        "event_msg" => {
            let payload_type = payload
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();

            match payload_type.as_str() {
                "agent_message" => {
                    // `agent_message` is emitted for commentary and progress updates;
                    // do not treat it as completion by itself.
                    codex_touch_activity(session, event_ts, true);
                }
                "turn_aborted" => {
                    events.push(codex_activity_event(
                        &session_id,
                        session,
                        event_ts,
                        EventType::Error,
                        parsed,
                        Some("Codex turn aborted".to_string()),
                    ));
                }
                "user_message" => {
                    if session.pending_approval_calls.is_empty()
                        && !matches!(session.last_emitted_state, Some(SessionState::Working))
                    {
                        events.push(codex_activity_event(
                            &session_id,
                            session,
                            event_ts,
                            EventType::TurnStart,
                            parsed,
                            Some("Codex activity".to_string()),
                        ));
                    } else {
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                "agent_reasoning" | "token_count" => {
                    if matches!(payload_type.as_str(), "token_count") {
                        // Token counters are useful to keep an already-working turn alive,
                        // but should never reopen from complete/idle.
                        if matches!(session.last_emitted_state, Some(SessionState::Working)) {
                            codex_touch_activity(session, event_ts, false);
                        }
                    } else {
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                _ => {}
            }
        }
        "response_item" => {
            let payload_type = payload
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();

            match payload_type.as_str() {
                "message" => {
                    let role = payload
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let phase = payload
                        .get("phase")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_ascii_lowercase();

                    if role == "assistant" && matches!(phase.as_str(), "final" | "final_answer") {
                        codex_touch_activity(session, event_ts, false);
                        session.pending_completion_at = Some(event_ts);
                        session.pending_completion_message =
                            codex_response_item_message_text(&payload)
                                .or_else(|| Some("Codex turn complete".to_string()));
                    } else {
                        // Commentary/other assistant messages should keep working state,
                        // not completion.
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                "reasoning" => {
                    codex_touch_activity(session, event_ts, true);
                }
                "custom_tool_call" | "web_search_call" => {
                    if session.pending_approval_calls.is_empty()
                        && !matches!(session.last_emitted_state, Some(SessionState::Working))
                    {
                        events.push(codex_activity_event(
                            &session_id,
                            session,
                            event_ts,
                            EventType::ToolStart,
                            parsed,
                            Some("Codex tool activity".to_string()),
                        ));
                    } else {
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                "custom_tool_call_output" => {
                    if session.pending_approval_calls.is_empty()
                        && !matches!(session.last_emitted_state, Some(SessionState::Working))
                    {
                        events.push(codex_activity_event(
                            &session_id,
                            session,
                            event_ts,
                            EventType::ToolEnd,
                            parsed,
                            Some("Codex tool completed".to_string()),
                        ));
                    } else {
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                "function_call" => {
                    let arguments = payload.get("arguments").and_then(Value::as_str);
                    let call_id = payload
                        .get("call_id")
                        .and_then(Value::as_str)
                        .map(|value| value.to_string());
                    let requires_approval = codex_function_call_requires_approval(arguments);

                    if requires_approval {
                        let inserted = call_id
                            .as_ref()
                            .map(|id| session.pending_approval_calls.insert(id.clone()))
                            .unwrap_or(true);

                        if inserted
                            || !matches!(
                                session.last_emitted_state,
                                Some(SessionState::WaitingApproval)
                            )
                        {
                            let justification = codex_function_call_justification(arguments)
                                .unwrap_or_else(|| "Codex command requires approval".to_string());
                            events.push(codex_activity_event(
                                &session_id,
                                session,
                                event_ts,
                                EventType::ApprovalWait,
                                parsed,
                                Some(justification),
                            ));
                        } else {
                            codex_touch_activity(session, event_ts, true);
                        }
                    } else if session.pending_approval_calls.is_empty()
                        && !matches!(session.last_emitted_state, Some(SessionState::Working))
                    {
                        events.push(codex_activity_event(
                            &session_id,
                            session,
                            event_ts,
                            EventType::ToolStart,
                            parsed,
                            Some("Codex tool call started".to_string()),
                        ));
                    } else {
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                "function_call_output" => {
                    if let Some(call_id) = payload.get("call_id").and_then(Value::as_str) {
                        session.pending_approval_calls.remove(call_id);
                    }

                    if session.pending_approval_calls.is_empty()
                        && !matches!(session.last_emitted_state, Some(SessionState::Working))
                    {
                        events.push(codex_activity_event(
                            &session_id,
                            session,
                            event_ts,
                            EventType::ToolEnd,
                            parsed,
                            Some("Codex tool output received".to_string()),
                        ));
                    } else {
                        codex_touch_activity(session, event_ts, true);
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }

    events
}

fn derive_codex_session_state(
    now: DateTime<Utc>,
    session: &CodexTranscriptSessionState,
) -> SessionState {
    const WORKING_GRACE_SECS: i64 = 30;
    const COMPLETION_SETTLE_SECS: i64 = 2;
    const COMPLETION_HOLD_SECS: i64 = 4;

    if !session.pending_approval_calls.is_empty() {
        return SessionState::WaitingApproval;
    }

    if let Some(pending_completion) = session.pending_completion_at {
        let settled =
            now.signed_duration_since(pending_completion).num_seconds() >= COMPLETION_SETTLE_SECS;
        let newer_activity = session
            .last_activity_at
            .is_some_and(|activity| activity > pending_completion);
        if settled && !newer_activity {
            return SessionState::TurnComplete;
        }
    }

    if let Some(last_completion) = session.last_completion_at {
        let completion_recent =
            now.signed_duration_since(last_completion).num_seconds() <= COMPLETION_HOLD_SECS;
        let newer_activity = session
            .last_activity_at
            .is_some_and(|activity| activity > last_completion);
        if completion_recent && !newer_activity {
            return SessionState::TurnComplete;
        }
    }

    if let Some(last_activity) = session.last_activity_at {
        let recent = now.signed_duration_since(last_activity).num_seconds() <= WORKING_GRACE_SECS;
        let newer_than_completion = session
            .last_completion_at
            .is_none_or(|last_completion| last_activity > last_completion);
        if recent && newer_than_completion {
            return SessionState::Working;
        }
    }

    SessionState::Idle
}

fn codex_state_transition_event(
    session_id: &str,
    session: &mut CodexTranscriptSessionState,
    desired: SessionState,
    now: DateTime<Utc>,
) -> Option<NormalizedEvent> {
    let event_type = match desired {
        SessionState::Working => EventType::TurnStart,
        SessionState::WaitingApproval => EventType::ApprovalWait,
        SessionState::TurnComplete => EventType::TurnComplete,
        SessionState::Idle
        | SessionState::Error
        | SessionState::Exited
        | SessionState::LockedByPlan => {
            return None;
        }
    };

    let mut event = NormalizedEvent::new(Provider::Codex, event_type);
    event.confidence = Confidence::Inferred;
    event.event_ts = now;
    event.session_id = Some(session_id.to_string());
    event.thread_id = Some(session_id.to_string());
    event.cwd = session.cwd.clone();
    event.message = Some(match desired {
        SessionState::Working => "Codex active".to_string(),
        SessionState::WaitingApproval => "Codex waiting for approval".to_string(),
        SessionState::TurnComplete => session
            .pending_completion_message
            .clone()
            .unwrap_or_else(|| "Codex turn complete".to_string()),
        SessionState::Idle
        | SessionState::Error
        | SessionState::Exited
        | SessionState::LockedByPlan => unreachable!(),
    });
    event.raw = serde_json::json!({
        "source": "codex-transcript-state-machine",
        "desired_state": format!("{:?}", desired),
    });

    if matches!(desired, SessionState::TurnComplete) {
        session.last_completion_at = Some(now);
        session.pending_completion_at = None;
        session.pending_completion_message = None;
    }
    session.last_emitted_state = Some(desired);
    Some(event)
}

async fn ingest_runtime_event(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    event: NormalizedEvent,
    notifier: Option<Arc<dyn Notifier>>,
    policy: Arc<NotificationPolicy>,
) -> Result<()> {
    if let Err(err) = append_journal_event(&event) {
        warn!(error = %err, "failed appending event journal");
    }

    let mut state_lock = state.lock().await;
    let ingested = state_lock.ingest_event(event, db)?;
    drop(state_lock);

    if let Some(notifier) = notifier {
        if ingested.should_notify_completion
            && policy.completion_enabled
            && !matches!(ingested.state, SessionState::LockedByPlan)
        {
            let message = format!(
                "{} completed {}{}",
                ingested.session_key,
                if ingested.reward_sparks > 0 {
                    format!("+{} Sparks", ingested.reward_sparks)
                } else {
                    "turn".to_string()
                },
                ingested
                    .reward_reason
                    .as_ref()
                    .map(|reason| format!(" ({reason})"))
                    .unwrap_or_default()
            );
            let _ = notifier.notify_turn_complete("Agent Alert", &message);
        } else if matches!(ingested.event_type, EventType::ApprovalWait)
            && policy.approval_enabled
            && !matches!(ingested.state, SessionState::LockedByPlan)
        {
            let message = format!("{} is waiting for approval", ingested.session_key);
            let _ = notifier.notify_approval_needed("Agent Alert", &message);
        }
    }

    Ok(())
}

async fn reconcile_codex_transcript_events(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    monitor: &mut CodexTranscriptMonitor,
    notifier: Option<Arc<dyn Notifier>>,
    policy: Arc<NotificationPolicy>,
) -> Result<()> {
    let root = codex_sessions_root()?;
    let files = discover_codex_session_files(&root);
    if files.is_empty() {
        return Ok(());
    }

    let mut discovered = HashSet::new();
    for path in files {
        discovered.insert(path.clone());
        if monitor.files.contains_key(&path) {
            continue;
        }

        let mut cursor = CodexTranscriptCursor::default();
        cursor.session_id = parse_codex_session_id_from_path(&path);

        if let Ok(metadata) = fs::metadata(&path) {
            let existing_file_offset = if !monitor.initialized {
                metadata.len()
            } else {
                0
            };
            cursor.offset = existing_file_offset;
        }

        monitor.files.insert(path, cursor);
    }

    monitor.files.retain(|path, _| discovered.contains(path));
    monitor.initialized = true;

    for (path, cursor) in monitor.files.iter_mut() {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };

        if metadata.len() < cursor.offset {
            cursor.offset = 0;
            cursor.partial_line.clear();
        }

        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(_) => continue,
        };

        if file.seek(SeekFrom::Start(cursor.offset)).is_err() {
            continue;
        }

        let mut chunk = String::new();
        if file.read_to_string(&mut chunk).is_err() {
            continue;
        }
        if chunk.is_empty() {
            continue;
        }

        cursor.offset = cursor.offset.saturating_add(chunk.as_bytes().len() as u64);

        let mut combined = String::new();
        if !cursor.partial_line.is_empty() {
            combined.push_str(&cursor.partial_line);
        }
        combined.push_str(&chunk);

        let mut lines: Vec<&str> = combined.split('\n').collect();
        if !combined.ends_with('\n') {
            cursor.partial_line = lines.pop().unwrap_or_default().to_string();
        } else {
            cursor.partial_line.clear();
        }

        for raw_line in lines {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }

            let events = parse_codex_transcript_line(line, cursor, &mut monitor.sessions);
            for event in events {
                let _ =
                    ingest_runtime_event(db, state, event, notifier.clone(), policy.clone()).await;
            }
        }
    }

    let now = Utc::now();
    let mut transitions = Vec::new();
    for (session_id, session) in monitor.sessions.iter_mut() {
        let Some(last_state) = session.last_emitted_state else {
            continue;
        };

        let desired = derive_codex_session_state(now, session);
        if desired == last_state {
            continue;
        }

        if let Some(event) = codex_state_transition_event(session_id, session, desired, now) {
            transitions.push(event);
        }
    }

    for event in transitions {
        let _ = ingest_runtime_event(db, state, event, notifier.clone(), policy.clone()).await;
    }

    let stale_cutoff = now - chrono::Duration::minutes(30);
    monitor.sessions.retain(|_, session| {
        if !session.pending_approval_calls.is_empty() {
            return true;
        }
        session
            .last_activity_at
            .is_some_and(|ts| ts >= stale_cutoff)
            || session
                .last_completion_at
                .is_some_and(|ts| ts >= stale_cutoff)
    });

    Ok(())
}

async fn reconcile_process_probes(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    stability: &mut std::collections::HashMap<Provider, ProbeStabilityState>,
) -> Result<()> {
    let probes = scan_agent_processes()?;
    if probes.is_empty() {
        return Ok(());
    }

    let mut best_by_provider = HashMap::<Provider, ProcessProbe>::new();
    for probe in probes {
        best_by_provider
            .entry(probe.provider)
            .and_modify(|current| {
                if probe.cpu_percent > current.cpu_percent {
                    *current = probe.clone();
                }
            })
            .or_insert(probe);
    }

    for (provider, probe) in best_by_provider {
        if matches!(provider, Provider::Codex) {
            // Codex now uses transcript events as the primary signal.
            continue;
        }

        let thresholds = probe_thresholds(provider);
        let entry = stability.entry(provider).or_default();

        if entry.active {
            if probe.cpu_percent <= thresholds.deactivate_below {
                if entry.idle_streak < u8::MAX {
                    entry.idle_streak += 1;
                }
                if entry.idle_streak >= thresholds.idle_streak {
                    entry.active = false;
                    entry.idle_streak = 0;
                    entry.active_streak = 0;
                }
            } else {
                entry.idle_streak = 0;
            }
        } else if probe.cpu_percent >= thresholds.activate_at {
            if entry.active_streak < u8::MAX {
                entry.active_streak += 1;
            }
            if entry.active_streak >= thresholds.activate_streak {
                entry.active = true;
                entry.active_streak = 0;
                entry.idle_streak = 0;
            }
        } else {
            entry.active_streak = 0;
        }

        let mut lock = state.lock().await;
        let event_type = if entry.active {
            EventType::ToolStart
        } else {
            EventType::IdleHint
        };

        let latest_real_session = lock.latest_non_probe_session_for_provider(provider);
        let route_to_real_session = latest_real_session
            .as_ref()
            .map(|session| matches!(session.confidence, Confidence::Inferred))
            .unwrap_or(false);

        let (session_id, thread_id, cwd) = if route_to_real_session {
            let session = latest_real_session
                .as_ref()
                .expect("latest_real_session exists when route_to_real_session is true");
            (
                session
                    .session_id
                    .clone()
                    .or_else(|| session.thread_id.clone()),
                session
                    .thread_id
                    .clone()
                    .or_else(|| session.session_id.clone()),
                session.cwd.clone(),
            )
        } else {
            let probe_id = format!("probe-{provider}");
            (Some(probe_id.clone()), Some(probe_id), None)
        };

        let mut event = NormalizedEvent::new(provider, event_type);
        event.pid = Some(probe.pid);
        event.session_id = session_id;
        event.thread_id = thread_id;
        event.cwd = cwd;
        event.confidence = Confidence::Inferred;
        event.message = Some(format!(
            "Process probe ({:.1}% cpu): {}",
            probe.cpu_percent, probe.command_line
        ));

        let _ = append_journal_event(&event);
        let _ = lock.ingest_event(event, db)?;
    }

    Ok(())
}

fn probe_thresholds(provider: Provider) -> ProbeThresholds {
    match provider {
        Provider::Codex => ProbeThresholds {
            // Codex desktop focus/paint can spike UI CPU; require sustained app-server load.
            activate_at: 3.0,
            deactivate_below: 0.6,
            activate_streak: 2,
            idle_streak: 4,
        },
        Provider::Claude => ProbeThresholds {
            activate_at: 2.0,
            deactivate_below: 0.5,
            activate_streak: 1,
            idle_streak: 4,
        },
    }
}

fn scan_agent_processes() -> Result<Vec<ProcessProbe>> {
    let output = std::process::Command::new("ps")
        .args(["-axo", "pid=,pcpu=,comm=,args="])
        .output()
        .context("failed running ps for process probe")?;

    if !output.status.success() {
        return Ok(Vec::new());
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut probes = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut parts = trimmed.split_whitespace();
        let Some(pid_raw) = parts.next() else {
            continue;
        };
        let Some(cpu_raw) = parts.next() else {
            continue;
        };
        let Some(comm) = parts.next() else {
            continue;
        };

        let pid = match pid_raw.parse::<u32>() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let cpu_percent = cpu_raw.parse::<f32>().unwrap_or(0.0);
        let args = parts.collect::<Vec<_>>().join(" ");

        let provider = classify_probe_provider(comm, &args);

        if let Some(provider) = provider {
            probes.push(ProcessProbe {
                provider,
                pid,
                cpu_percent,
                command_line: format!("{comm} {args}").trim().to_string(),
            });
        }
    }

    Ok(probes)
}

fn codex_sentry_scope_path() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join("Library/Application Support/Codex/sentry/scope_v3.json"))
}

fn parse_codex_approval_markers(raw: &str) -> Vec<(String, String)> {
    // Example marker:
    // "[desktop-notifications] show approval conv=019c... request=3 kind=commandExecution"
    let mut markers = Vec::new();
    let regex =
        regex::Regex::new(r"show approval conv=([0-9a-fA-F-]+)\s+request=([0-9]+)").expect("regex");

    for capture in regex.captures_iter(raw) {
        let Some(conv) = capture.get(1).map(|m| m.as_str().to_string()) else {
            continue;
        };
        let Some(request_id) = capture.get(2).map(|m| m.as_str().to_string()) else {
            continue;
        };
        markers.push((conv, request_id));
    }
    markers
}

async fn reconcile_codex_desktop_approvals(
    db: &Arc<Database>,
    state: &Arc<Mutex<RuntimeState>>,
    seen: &Arc<Mutex<HashSet<String>>>,
) -> Result<()> {
    let scope_path = codex_sentry_scope_path()?;
    if !scope_path.exists() {
        return Ok(());
    }

    let text = match fs::read_to_string(&scope_path) {
        Ok(value) => value,
        Err(_) => return Ok(()),
    };

    let parsed: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => return Ok(()),
    };

    let breadcrumbs = parsed
        .pointer("/scope/breadcrumbs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut fresh = Vec::new();
    let now_ts = Utc::now().timestamp() as f64;
    for entry in breadcrumbs {
        let ts = entry
            .get("timestamp")
            .and_then(Value::as_f64)
            .unwrap_or_default();
        if ts > 0.0 && (now_ts - ts) > 180.0 {
            continue;
        }

        let message = entry
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if message.is_empty() {
            continue;
        }

        for (conversation_id, request_id) in parse_codex_approval_markers(message) {
            let dedupe_key = format!("{conversation_id}:{request_id}");
            let mut seen_lock = seen.lock().await;
            if seen_lock.contains(&dedupe_key) {
                continue;
            }
            seen_lock.insert(dedupe_key);
            drop(seen_lock);

            fresh.push((conversation_id, request_id));
        }
    }

    if fresh.is_empty() {
        return Ok(());
    }

    for (conversation_id, request_id) in fresh {
        let mut event = NormalizedEvent::new(Provider::Codex, EventType::ApprovalWait);
        event.confidence = Confidence::Inferred;
        event.session_id = Some(conversation_id.clone());
        event.thread_id = Some(conversation_id.clone());
        event.turn_id = Some(format!("approval-{request_id}"));
        event.message = Some(format!(
            "Codex is waiting for approval (request {request_id})"
        ));
        event.raw = serde_json::json!({
            "source": "codex-desktop-sentry-scope",
            "conversation_id": conversation_id,
            "request_id": request_id,
        });

        let mut lock = state.lock().await;
        let _ = append_journal_event(&event);
        let _ = lock.ingest_event(event, db)?;
    }

    Ok(())
}

fn classify_probe_provider(comm: &str, args: &str) -> Option<Provider> {
    let command_blob = format!("{comm} {args}").to_lowercase();
    let comm_name = comm.rsplit('/').next().unwrap_or(comm).to_lowercase();

    let deny_substrings = [
        " helper",
        "renderer",
        "gpu-process",
        "network.mojom.networkservice",
        "shipit",
        "sparkle",
        "updater.app",
        "crashpad",
    ];

    if deny_substrings
        .iter()
        .any(|needle| command_blob.contains(needle))
    {
        return None;
    }

    let claude_cli = comm_name == "claude"
        || command_blob.contains("/@anthropic-ai/claude-code/cli.js")
        || command_blob.contains("/applications/claude.app/contents/macos/claude");
    if claude_cli {
        return Some(Provider::Claude);
    }

    let codex_cli = comm_name == "codex"
        || command_blob.contains("/applications/codex.app/contents/resources/codex")
        || command_blob.contains(" codex app-server ");
    if codex_cli {
        return Some(Provider::Codex);
    }

    None
}

async fn start_stripe_webhook_server(
    db: &Arc<Database>,
    runtime_state: &Arc<Mutex<RuntimeState>>,
    stripe_config: StripeConfigFile,
    snapshot_tx: broadcast::Sender<DashboardSnapshot>,
    snapshot_fingerprint: Arc<Mutex<Option<String>>>,
) -> Result<()> {
    let Some(secret) = webhook_secret(&stripe_config) else {
        warn!("stripe webhook secret missing; webhook server disabled");
        return Ok(());
    };

    let listen_addr = format!(
        "{}:{}",
        stripe_config.webhook.listen_host, stripe_config.webhook.listen_port
    );
    let endpoint = normalize_webhook_path(&stripe_config.webhook.endpoint_path);

    let state = StripeWebhookServerState {
        db: db.clone(),
        runtime_state: runtime_state.clone(),
        stripe_config: stripe_config.clone(),
        snapshot_tx,
        snapshot_fingerprint,
    };

    let app = Router::new()
        .route(endpoint.as_str(), post(stripe_webhook_handler))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&listen_addr)
        .await
        .with_context(|| format!("failed binding stripe webhook server at {listen_addr}"))?;

    info!(
        "stripe webhook server listening on http://{}{} (secret configured: {})",
        listen_addr,
        endpoint,
        !secret.is_empty()
    );

    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            error!(error = %err, "stripe webhook server crashed");
        }
    });

    Ok(())
}

async fn stripe_webhook_handler(
    State(server): State<StripeWebhookServerState>,
    headers: HeaderMap,
    body: String,
) -> impl IntoResponse {
    let Some(signature) = headers
        .get("stripe-signature")
        .and_then(|value| value.to_str().ok())
    else {
        return (
            StatusCode::BAD_REQUEST,
            "missing stripe-signature header".to_string(),
        );
    };

    let Some(secret) = webhook_secret(&server.stripe_config) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "webhook secret is not configured".to_string(),
        );
    };

    if !verify_webhook_signature(&secret, signature, &body) {
        return (
            StatusCode::BAD_REQUEST,
            "invalid webhook signature".to_string(),
        );
    }

    let event: serde_json::Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                format!("invalid stripe event payload: {err}"),
            );
        }
    };

    if let Some((plan, reason)) = derive_plan_update_from_event(&event, &server.stripe_config) {
        if let Err(err) = server.db.set_plan(plan, "stripe_webhook") {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed updating plan in database: {err}"),
            );
        }

        let mut runtime = server.runtime_state.lock().await;
        runtime.set_plan(plan);
        drop(runtime);
        let _ = broadcast_snapshot_if_changed(
            &server.db,
            &server.runtime_state,
            &server.snapshot_tx,
            &server.snapshot_fingerprint,
        )
        .await;

        info!(
            plan = %plan,
            reason = %reason,
            "stripe webhook updated entitlement plan"
        );
    }

    (StatusCode::OK, "ok".to_string())
}

fn normalize_webhook_path(path: &str) -> String {
    if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}

fn current_uid() -> Option<String> {
    std::env::var("UID")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::process::Command::new("id")
                .arg("-u")
                .output()
                .ok()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        })
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_approval_marker() {
        let markers = parse_codex_approval_markers(
            "[desktop-notifications] show approval conv=019c417a-f612-7521-8dd0-81515bc322a0 request=3 kind=commandExecution",
        );
        assert_eq!(markers.len(), 1);
        assert_eq!(
            markers[0].0,
            "019c417a-f612-7521-8dd0-81515bc322a0".to_string()
        );
        assert_eq!(markers[0].1, "3".to_string());
    }

    #[test]
    fn classify_probe_ignores_desktop_helper_processes() {
        let provider = classify_probe_provider(
            "/Applications/Claude.app/Contents/MacOS/Claude",
            "--type=renderer",
        );
        assert!(provider.is_none());
    }

    #[test]
    fn classify_probe_accepts_cli_processes() {
        let provider = classify_probe_provider("claude", "claude");
        assert!(matches!(provider, Some(Provider::Claude)));
    }

    #[test]
    fn classify_probe_accepts_codex_app_process() {
        let provider = classify_probe_provider(
            "/Applications/Codex.app/Contents/Resources/codex",
            "app-server --analytics-default-enabled",
        );
        assert!(matches!(provider, Some(Provider::Codex)));
    }

    #[test]
    fn classify_probe_accepts_codex_with_truncated_comm_column() {
        let provider = classify_probe_provider(
            "/Applications/Co",
            "/Applications/Codex.app/Contents/Resources/codex app-server --analytics-default-enabled",
        );
        assert!(matches!(provider, Some(Provider::Codex)));
    }

    #[test]
    fn classify_probe_ignores_codex_desktop_shell_process() {
        let provider = classify_probe_provider(
            "/Applications/Co",
            "/Applications/Codex.app/Contents/MacOS/Codex",
        );
        assert!(provider.is_none());
    }

    #[test]
    fn detects_codex_function_call_requiring_approval() {
        let arguments = r#"{"cmd":"echo hi","sandbox_permissions":"require_escalated"}"#;
        assert!(codex_function_call_requires_approval(Some(arguments)));
        assert!(!codex_function_call_requires_approval(Some(
            r#"{"cmd":"echo hi","sandbox_permissions":"use_default"}"#,
        )));
    }

    #[test]
    fn codex_transcript_parses_pending_approval_then_resolution() {
        let mut cursor = CodexTranscriptCursor {
            session_id: Some("019c417a-f612-7521-8dd0-81515bc322a0".to_string()),
            ..Default::default()
        };
        let mut sessions = HashMap::<String, CodexTranscriptSessionState>::new();

        let approval_events = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:00.000Z","type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"call_1","arguments":"{\"cmd\":\"ls\",\"sandbox_permissions\":\"require_escalated\"}"}}"#,
            &mut cursor,
            &mut sessions,
        );

        assert_eq!(approval_events.len(), 1);
        assert!(matches!(
            approval_events[0].event_type,
            EventType::ApprovalWait
        ));
        assert!(sessions
            .get("019c417a-f612-7521-8dd0-81515bc322a0")
            .expect("session state")
            .pending_approval_calls
            .contains("call_1"));

        let resolve_events = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:01.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"call_1","output":"ok"}}"#,
            &mut cursor,
            &mut sessions,
        );

        assert_eq!(resolve_events.len(), 1);
        assert!(matches!(resolve_events[0].event_type, EventType::ToolEnd));
        assert!(sessions
            .get("019c417a-f612-7521-8dd0-81515bc322a0")
            .expect("session state")
            .pending_approval_calls
            .is_empty());
    }

    #[test]
    fn codex_final_answer_message_settles_then_completes() {
        let mut cursor = CodexTranscriptCursor {
            session_id: Some("session-1".to_string()),
            ..Default::default()
        };
        let mut sessions = HashMap::<String, CodexTranscriptSessionState>::new();

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:00.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"progress"}]}}"#,
            &mut cursor,
            &mut sessions,
        );

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:01.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"done"}]}}"#,
            &mut cursor,
            &mut sessions,
        );

        let session = sessions.get("session-1").expect("session state");
        assert!(session.pending_completion_at.is_some());
        let t1 = DateTime::parse_from_rfc3339("2026-02-09T19:00:01.000Z")
            .expect("parse t1")
            .with_timezone(&Utc);
        let t4 = DateTime::parse_from_rfc3339("2026-02-09T19:00:04.000Z")
            .expect("parse t3")
            .with_timezone(&Utc);
        assert!(matches!(
            derive_codex_session_state(t1, session),
            SessionState::Working
        ));
        assert!(matches!(
            derive_codex_session_state(t4, session),
            SessionState::TurnComplete
        ));

        let session = sessions
            .get_mut("session-1")
            .expect("session state mutable");
        let completion =
            codex_state_transition_event("session-1", session, SessionState::TurnComplete, t4)
                .expect("completion transition");
        assert!(matches!(completion.event_type, EventType::TurnComplete));

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:05.000Z","type":"event_msg","payload":{"type":"token_count"}}"#,
            &mut cursor,
            &mut sessions,
        );
        let session = sessions.get("session-1").expect("session state");
        let t6 = DateTime::parse_from_rfc3339("2026-02-09T19:00:06.000Z")
            .expect("parse t6")
            .with_timezone(&Utc);
        assert!(matches!(
            derive_codex_session_state(t6, session),
            SessionState::TurnComplete
        ));

        let t9 = DateTime::parse_from_rfc3339("2026-02-09T19:00:09.000Z")
            .expect("parse t9")
            .with_timezone(&Utc);
        assert!(matches!(
            derive_codex_session_state(t9, session),
            SessionState::Idle
        ));
    }

    #[test]
    fn codex_commentary_messages_do_not_trigger_completion() {
        let mut cursor = CodexTranscriptCursor {
            session_id: Some("session-2".to_string()),
            ..Default::default()
        };
        let mut sessions = HashMap::<String, CodexTranscriptSessionState>::new();

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:00.000Z","type":"event_msg","payload":{"type":"agent_message","message":"partial"}}"#,
            &mut cursor,
            &mut sessions,
        );

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:01.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"still working"}]}}"#,
            &mut cursor,
            &mut sessions,
        );

        let session = sessions.get("session-2").expect("session state");
        assert!(session.pending_completion_at.is_none());
    }

    #[test]
    fn codex_new_activity_cancels_pending_completion() {
        let mut cursor = CodexTranscriptCursor {
            session_id: Some("session-3".to_string()),
            ..Default::default()
        };
        let mut sessions = HashMap::<String, CodexTranscriptSessionState>::new();

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:00.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"partial"}]}}"#,
            &mut cursor,
            &mut sessions,
        );

        let _ = parse_codex_transcript_line(
            r#"{"timestamp":"2026-02-09T19:00:01.000Z","type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"call_1","arguments":"{\"cmd\":\"echo hi\"}"}}"#,
            &mut cursor,
            &mut sessions,
        );

        let session = sessions.get("session-3").expect("session state");
        assert!(session.pending_completion_at.is_none());

        let t3 = DateTime::parse_from_rfc3339("2026-02-09T19:00:03.000Z")
            .expect("parse t3")
            .with_timezone(&Utc);
        assert!(matches!(
            derive_codex_session_state(t3, session),
            SessionState::Working
        ));
    }

    #[test]
    fn resolve_retention_policy_clamps_values() {
        let config = RetentionConfig {
            enabled: true,
            events_retention_days: 0,
            sessions_retention_days: -1,
            cleanup_interval_mins: 1,
        };

        let resolved = resolve_retention_policy(&config, None, None, false);
        assert_eq!(resolved.events_retention_days, 1);
        assert_eq!(resolved.sessions_retention_days, 1);
        assert_eq!(resolved.cleanup_interval_mins, 5);
        assert!(resolved.enabled);
    }

    #[test]
    fn resolve_retention_policy_force_enable_for_manual_run() {
        let config = RetentionConfig {
            enabled: false,
            events_retention_days: 14,
            sessions_retention_days: 30,
            cleanup_interval_mins: 240,
        };

        let resolved = resolve_retention_policy(&config, Some(7), Some(10), true);
        assert!(resolved.enabled);
        assert_eq!(resolved.events_retention_days, 7);
        assert_eq!(resolved.sessions_retention_days, 10);
    }
}
