use agent_alert_core::provider::{normalize_claude_payload, normalize_codex_payload};
use agent_alert_core::EventType;

#[test]
fn codex_fixture_maps_to_turn_complete() {
    let fixture = include_str!("fixtures/codex_turn_complete.json");
    let event = normalize_codex_payload(fixture).expect("codex fixture parse");
    assert_eq!(event.event_type, EventType::TurnComplete);
    assert_eq!(event.session_id.as_deref(), Some("thread_123"));
    assert_eq!(event.turn_id.as_deref(), Some("turn_456"));
}

#[test]
fn claude_fixture_maps_stop_to_turn_complete() {
    let fixture = include_str!("fixtures/claude_stop.json");
    let event = normalize_claude_payload("Stop", fixture).expect("claude fixture parse");
    assert_eq!(event.event_type, EventType::TurnComplete);
    assert_eq!(event.session_id.as_deref(), Some("session_abc"));
}
