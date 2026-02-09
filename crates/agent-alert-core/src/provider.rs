use crate::models::{Confidence, EventType, NormalizedEvent, Provider};
use anyhow::{anyhow, Context, Result};
use serde_json::Value;

pub fn normalize_codex_payload(payload: &str) -> Result<NormalizedEvent> {
    let raw: Value = serde_json::from_str(payload).context("invalid codex notify payload JSON")?;

    let event_name_raw = raw
        .get("event")
        .or_else(|| raw.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("agent-turn-complete");

    let event_name = event_name_raw.to_ascii_lowercase();

    let mut event_type = match event_name.as_str() {
        "agent-turn-complete"
        | "agent_turn_complete"
        | "turn.completed"
        | "turn_complete"
        | "turn-complete" => EventType::TurnComplete,
        "approval-requested"
        | "approval_requested"
        | "approvalrequested"
        | "needs-approval"
        | "needs_approval"
        | "awaiting-approval"
        | "awaiting_approval"
        | "turn.awaiting_approval"
        | "permission-requested"
        | "permission_requested"
        | "permissionrequest" => EventType::ApprovalWait,
        "turn.started" | "turn_start" | "turn-start" => EventType::TurnStart,
        "error" | "turn.failed" | "turn_failed" | "turn-failed" => EventType::Error,
        _ => EventType::Heartbeat,
    };

    if matches!(event_type, EventType::Heartbeat) && payload_has_approval_hint(&raw) {
        event_type = EventType::ApprovalWait;
    };

    let mut event = NormalizedEvent::new(Provider::Codex, event_type);
    event.raw = raw.clone();
    event.confidence = Confidence::Verified;
    event.cwd = get_str(&raw, &["cwd", "workspace"]);
    event.thread_id = get_str(&raw, &["thread-id", "thread_id", "threadId"]);
    event.turn_id = get_str(&raw, &["turn-id", "turn_id", "turnId"]);
    event.session_id = event.thread_id.clone();
    event.message = get_str(&raw, &["message", "summary"]);
    event.pid = get_u64(&raw, &["pid", "process_id"]).map(|v| v as u32);

    Ok(event)
}

pub fn normalize_claude_payload(event_name: &str, payload: &str) -> Result<NormalizedEvent> {
    let raw: Value = if payload.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(payload).context("invalid claude hook payload JSON")?
    };

    let event_key = event_name.to_ascii_lowercase().replace(['_', '-'], "");

    let mut event_type = match event_key.as_str() {
        "sessionstart" => EventType::SessionStart,
        "pretooluse" => EventType::ToolStart,
        "posttooluse" => EventType::ToolEnd,
        "permissionrequest" => EventType::ApprovalWait,
        "notification" => {
            if payload_has_approval_hint(&raw) {
                EventType::ApprovalWait
            } else {
                EventType::Heartbeat
            }
        }
        "stop" => EventType::TurnComplete,
        "sessionend" => EventType::SessionEnd,
        _ => EventType::Heartbeat,
    };

    if matches!(event_type, EventType::Heartbeat) && payload_has_approval_hint(&raw) {
        event_type = EventType::ApprovalWait;
    };

    let mut event = NormalizedEvent::new(Provider::Claude, event_type);
    event.raw = raw.clone();
    event.confidence = Confidence::Verified;

    event.session_id = get_str_nested(&raw, &[&["session_id"], &["session", "id"], &["id"]]);
    event.thread_id = event.session_id.clone();
    event.turn_id = get_str_nested(&raw, &[&["turn_id"], &["turn", "id"], &["message", "id"]]);
    event.cwd = get_str_nested(&raw, &[&["cwd"], &["workspace", "cwd"]]);
    event.message = get_str_nested(
        &raw,
        &[&["message"], &["notification", "message"], &["tool_name"]],
    );

    event.pid = std::env::var("PPID")
        .ok()
        .and_then(|raw| raw.parse::<u32>().ok());

    Ok(event)
}

pub fn event_name_from_claude_args(flag_value: Option<String>) -> Result<String> {
    if let Some(value) = flag_value {
        return Ok(value);
    }

    if let Ok(value) = std::env::var("CLAUDE_HOOK_EVENT") {
        return Ok(value);
    }

    if let Ok(value) = std::env::var("HOOK_EVENT_NAME") {
        return Ok(value);
    }

    Err(anyhow!(
        "missing Claude hook event name (use --event or CLAUDE_HOOK_EVENT)"
    ))
}

fn get_str(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(found) = value.get(*key).and_then(|v| v.as_str()) {
            return Some(found.to_string());
        }
    }
    None
}

fn get_u64(value: &Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(found) = value.get(*key).and_then(|v| v.as_u64()) {
            return Some(found);
        }
    }
    None
}

fn get_str_nested(value: &Value, paths: &[&[&str]]) -> Option<String> {
    for path in paths {
        let mut cursor = value;
        let mut missing = false;

        for segment in *path {
            match cursor.get(*segment) {
                Some(next) => cursor = next,
                None => {
                    missing = true;
                    break;
                }
            }
        }

        if missing {
            continue;
        }

        if let Some(text) = cursor.as_str() {
            return Some(text.to_string());
        }
    }

    None
}

fn payload_has_approval_hint(value: &Value) -> bool {
    if value.is_null() {
        return false;
    }

    let text = value.to_string().to_ascii_lowercase();
    let hints = [
        "approval",
        "permission_request",
        "permissionrequest",
        "permission_prompt",
        "permission prompt",
        "needs your permission",
        "permission to use",
        "requires approval",
        "needs approval",
        "awaiting approval",
        "authorize",
    ];

    hints.iter().any(|hint| text.contains(hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_codex_turn_complete() {
        let event = normalize_codex_payload(
            r#"{"event":"agent-turn-complete","thread-id":"t1","turn-id":"u1","cwd":"/tmp"}"#,
        )
        .expect("codex normalize");

        assert_eq!(event.event_type, EventType::TurnComplete);
        assert_eq!(event.session_id.as_deref(), Some("t1"));
    }

    #[test]
    fn maps_claude_stop() {
        let event = normalize_claude_payload("Stop", r#"{"session_id":"s1","cwd":"/tmp"}"#)
            .expect("claude normalize");

        assert_eq!(event.event_type, EventType::TurnComplete);
        assert_eq!(event.session_id.as_deref(), Some("s1"));
    }

    #[test]
    fn maps_codex_approval_alias() {
        let event = normalize_codex_payload(
            r#"{"event":"approval_requested","thread-id":"t1","cwd":"/tmp"}"#,
        )
        .expect("codex approval normalize");

        assert_eq!(event.event_type, EventType::ApprovalWait);
    }

    #[test]
    fn maps_codex_payload_approval_hint() {
        let event = normalize_codex_payload(
            r#"{"event":"unknown","message":"needs approval to run command","thread-id":"t1"}"#,
        )
        .expect("codex approval hint normalize");

        assert_eq!(event.event_type, EventType::ApprovalWait);
    }

    #[test]
    fn maps_claude_permission_request_case_insensitive() {
        let event = normalize_claude_payload(
            "permission_request",
            r#"{"session_id":"s1","notification":{"message":"approval required"}}"#,
        )
        .expect("claude permission normalize");

        assert_eq!(event.event_type, EventType::ApprovalWait);
        assert_eq!(event.session_id.as_deref(), Some("s1"));
    }

    #[test]
    fn maps_claude_notification_without_approval_to_heartbeat() {
        let event = normalize_claude_payload(
            "notification",
            r#"{"session_id":"s1","notification":{"message":"background ping"}}"#,
        )
        .expect("claude notification normalize");

        assert_eq!(event.event_type, EventType::Heartbeat);
        assert_eq!(event.session_id.as_deref(), Some("s1"));
    }

    #[test]
    fn maps_claude_permission_prompt_notification_to_approval_wait() {
        let event = normalize_claude_payload(
            "notification",
            r#"{"session_id":"s1","notification_type":"permission_prompt","message":"Claude needs your permission to use Fetch"}"#,
        )
        .expect("claude permission prompt normalize");

        assert_eq!(event.event_type, EventType::ApprovalWait);
        assert_eq!(event.session_id.as_deref(), Some("s1"));
    }
}
