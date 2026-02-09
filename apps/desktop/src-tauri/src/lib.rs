use agent_alert_core::integrations::{
    detect_project_overrides, install_integrations, rollback_integrations, IntegrationSummary,
    ProjectOverride,
};
use agent_alert_core::paths::socket_path;
use agent_alert_core::{
    BillingInterval, DaemonRequest, DaemonResponse, EventType, NormalizedEvent, PlanTier, Provider,
};
use chrono::Utc;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tauri::{Emitter, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::{sleep, Duration};

#[tauri::command]
async fn ensure_daemon_running() -> Result<bool, String> {
    let socket = socket_path().map_err(to_err)?;

    if let Ok(response) =
        agent_alert_core::socket::send_request(&socket, &DaemonRequest::Ping).await
    {
        if matches!(response, DaemonResponse::Pong) {
            return Ok(false);
        }
    }

    let bin = resolve_agent_alert_binary().ok_or_else(|| {
        "could not find agent-alert CLI binary; install or put `agent-alert` on PATH".to_string()
    })?;

    let mut command = Command::new(bin);
    command
        .arg("daemon")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null());

    command.spawn().map_err(to_err)?;
    Ok(true)
}

#[tauri::command]
fn install_launch_agent() -> Result<serde_json::Value, String> {
    let bin = resolve_agent_alert_binary().ok_or_else(|| {
        "could not find agent-alert CLI binary; install or put `agent-alert` on PATH".to_string()
    })?;

    let output = Command::new(bin)
        .args(["install-launch-agent", "--load", "true"])
        .output()
        .map_err(to_err)?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }

    let value = serde_json::from_slice::<serde_json::Value>(&output.stdout).map_err(to_err)?;
    Ok(value)
}

#[tauri::command]
fn remove_launch_agent() -> Result<serde_json::Value, String> {
    let bin = resolve_agent_alert_binary().ok_or_else(|| {
        "could not find agent-alert CLI binary; install or put `agent-alert` on PATH".to_string()
    })?;

    let output = Command::new(bin)
        .args(["remove-launch-agent", "--unload", "true"])
        .output()
        .map_err(to_err)?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }

    let value = serde_json::from_slice::<serde_json::Value>(&output.stdout).map_err(to_err)?;
    Ok(value)
}

#[tauri::command]
async fn get_snapshot() -> Result<serde_json::Value, String> {
    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::GetSnapshot,
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
async fn get_health() -> Result<serde_json::Value, String> {
    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::GetHealth,
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
async fn set_plan(plan: String) -> Result<serde_json::Value, String> {
    let plan = match plan.as_str() {
        "free" => PlanTier::Free,
        "pro" => PlanTier::Pro,
        _ => return Err("plan must be `free` or `pro`".to_string()),
    };

    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::SetPlan { plan },
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
async fn purchase_item(item_id: String) -> Result<serde_json::Value, String> {
    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::PurchaseItem { item_id },
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
async fn equip_item(item_id: String) -> Result<serde_json::Value, String> {
    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::EquipItem { item_id },
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
async fn unequip_item(item_id: String) -> Result<serde_json::Value, String> {
    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::UnequipItem { item_id },
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
fn install_provider_integrations(codex: bool, claude: bool) -> Result<IntegrationSummary, String> {
    let binary = resolve_agent_alert_binary().ok_or_else(|| {
        "could not find agent-alert CLI binary; install or put `agent-alert` on PATH".to_string()
    })?;
    install_integrations(&binary, codex, claude).map_err(to_err)
}

#[tauri::command]
fn rollback_provider_integrations(codex: bool, claude: bool) -> Result<IntegrationSummary, String> {
    rollback_integrations(codex, claude).map_err(to_err)
}

#[tauri::command]
fn detect_overrides_from(dir: Option<String>) -> Result<Vec<ProjectOverride>, String> {
    let cwd = if let Some(dir) = dir {
        PathBuf::from(dir)
    } else {
        std::env::current_dir().map_err(to_err)?
    };
    Ok(detect_project_overrides(&cwd))
}

#[tauri::command]
async fn create_checkout_session(
    interval: String,
    client_reference_id: Option<String>,
) -> Result<String, String> {
    let interval = match interval.as_str() {
        "monthly" => BillingInterval::Monthly,
        "annual" => BillingInterval::Annual,
        _ => return Err("interval must be `monthly` or `annual`".to_string()),
    };

    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::CreateCheckoutSession {
            interval,
            client_reference_id,
        },
    )
    .await
    .map_err(to_err)?;

    match response {
        DaemonResponse::CheckoutSession { url } => Ok(url),
        DaemonResponse::Error { message } => Err(message),
        other => Err(format!(
            "unexpected daemon response for checkout session: {}",
            serde_json::to_string(&other).unwrap_or_else(|_| "unknown".to_string())
        )),
    }
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only http/https URLs are allowed".to_string());
    }

    let status = Command::new("open").arg(&url).status().map_err(to_err)?;
    if !status.success() {
        return Err("failed opening URL in default browser".to_string());
    }

    Ok(())
}

#[tauri::command]
async fn emit_test_completion(provider: String) -> Result<serde_json::Value, String> {
    let provider = match provider.as_str() {
        "codex" => Provider::Codex,
        "claude" => Provider::Claude,
        _ => return Err("provider must be `codex` or `claude`".to_string()),
    };

    let now = Utc::now();
    let mut event = NormalizedEvent::new(provider, EventType::TurnComplete);
    event.session_id = Some(format!("desktop-test-{}", now.timestamp()));
    event.thread_id = event.session_id.clone();
    event.turn_id = Some(format!("turn-{}", now.timestamp_millis()));
    event.cwd = std::env::current_dir()
        .ok()
        .map(|path| path.display().to_string());
    event.message = Some("Desktop test completion".to_string());

    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::IngestEvent { event },
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
async fn emit_test_approval(provider: String) -> Result<serde_json::Value, String> {
    let provider = match provider.as_str() {
        "codex" => Provider::Codex,
        "claude" => Provider::Claude,
        _ => return Err("provider must be `codex` or `claude`".to_string()),
    };

    let now = Utc::now();
    let mut event = NormalizedEvent::new(provider, EventType::ApprovalWait);
    event.session_id = Some(format!("desktop-approval-test-{}", now.timestamp()));
    event.thread_id = event.session_id.clone();
    event.cwd = std::env::current_dir()
        .ok()
        .map(|path| path.display().to_string());
    event.message = Some("Desktop test approval required".to_string());

    let response = agent_alert_core::socket::send_request(
        &socket_path().map_err(to_err)?,
        &DaemonRequest::IngestEvent { event },
    )
    .await
    .map_err(to_err)?;

    serde_json::to_value(response).map_err(to_err)
}

#[tauri::command]
fn get_build_info() -> serde_json::Value {
    serde_json::json!({
        "app": "Agent Alert",
        "version": env!("CARGO_PKG_VERSION"),
        "billing_provider": "stripe",
        "currency": "Sparks"
    })
}

fn resolve_agent_alert_binary() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("AGENT_ALERT_CLI") {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("agent-alert");
            if sibling.exists() {
                return Some(sibling);
            }

            let parent_sibling = dir.join("../MacOS/agent-alert");
            if parent_sibling.exists() {
                return Some(parent_sibling);
            }
        }
    }

    Some(PathBuf::from("agent-alert"))
}

fn to_err<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

async fn push_snapshot_updates(app: tauri::AppHandle) {
    let mut last_error = String::new();
    loop {
        let path = match socket_path() {
            Ok(path) => path,
            Err(err) => {
                let message = to_err(err);
                if message != last_error {
                    let _ = app.emit(
                        "agent-alert://snapshot",
                        serde_json::json!({
                            "type": "error",
                            "message": message
                        }),
                    );
                    last_error = message;
                }
                sleep(Duration::from_millis(1200)).await;
                continue;
            }
        };

        let stream = match UnixStream::connect(&path).await {
            Ok(stream) => stream,
            Err(err) => {
                let message = to_err(err);
                if message != last_error {
                    let _ = app.emit(
                        "agent-alert://snapshot",
                        serde_json::json!({
                            "type": "error",
                            "message": message
                        }),
                    );
                    last_error = message;
                }
                sleep(Duration::from_millis(1200)).await;
                continue;
            }
        };

        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let payload = match serde_json::to_string(&DaemonRequest::SubscribeSnapshots) {
            Ok(payload) => payload,
            Err(err) => {
                let message = to_err(err);
                if message != last_error {
                    let _ = app.emit(
                        "agent-alert://snapshot",
                        serde_json::json!({
                            "type": "error",
                            "message": message
                        }),
                    );
                    last_error = message;
                }
                sleep(Duration::from_millis(1200)).await;
                continue;
            }
        };

        if writer.write_all(payload.as_bytes()).await.is_err()
            || writer.write_all(b"\n").await.is_err()
            || writer.flush().await.is_err()
        {
            sleep(Duration::from_millis(1200)).await;
            continue;
        }

        loop {
            let mut line = String::new();
            let read = match reader.read_line(&mut line).await {
                Ok(read) => read,
                Err(_) => 0,
            };
            if read == 0 {
                break;
            }

            match serde_json::from_str::<DaemonResponse>(line.trim()) {
                Ok(DaemonResponse::Snapshot { snapshot }) => {
                    let _ = app.emit(
                        "agent-alert://snapshot",
                        serde_json::json!({
                            "type": "snapshot",
                            "snapshot": snapshot
                        }),
                    );
                    last_error.clear();
                }
                Ok(DaemonResponse::Error { message }) => {
                    if message != last_error {
                        let _ = app.emit(
                            "agent-alert://snapshot",
                            serde_json::json!({
                                "type": "error",
                                "message": message
                            }),
                        );
                        last_error = message;
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    let message = to_err(err);
                    if message != last_error {
                        let _ = app.emit(
                            "agent-alert://snapshot",
                            serde_json::json!({
                                "type": "error",
                                "message": message
                            }),
                        );
                        last_error = message;
                    }
                }
            }
        }

        sleep(Duration::from_millis(900)).await;
    }
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                push_snapshot_updates(app_handle).await;
            });
            let _ = app.path().app_data_dir();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ensure_daemon_running,
            install_launch_agent,
            remove_launch_agent,
            get_health,
            get_snapshot,
            set_plan,
            purchase_item,
            equip_item,
            unequip_item,
            install_provider_integrations,
            rollback_provider_integrations,
            detect_overrides_from,
            create_checkout_session,
            open_external_url,
            emit_test_completion,
            emit_test_approval,
            get_build_info
        ])
        .run(tauri::generate_context!())
        .expect("error while running Agent Alert app");
}
