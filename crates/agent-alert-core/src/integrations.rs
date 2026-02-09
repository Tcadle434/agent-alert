use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use toml::Value as TomlValue;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrationChange {
    pub provider: String,
    pub file_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub applied: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrationSummary {
    pub changes: Vec<IntegrationChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectOverride {
    pub provider: String,
    pub path: PathBuf,
}

const CLAUDE_EVENTS: [&str; 7] = [
    "SessionStart",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
    "Notification",
    "Stop",
    "SessionEnd",
];

pub fn install_integrations(
    binary_path: &Path,
    install_codex: bool,
    install_claude: bool,
) -> Result<IntegrationSummary> {
    let mut changes = Vec::new();

    if install_codex {
        changes.push(install_codex_notify(binary_path)?);
    }

    if install_claude {
        changes.push(install_claude_hooks(binary_path)?);
    }

    Ok(IntegrationSummary { changes })
}

pub fn rollback_integrations(
    rollback_codex: bool,
    rollback_claude: bool,
) -> Result<IntegrationSummary> {
    let mut changes = Vec::new();

    if rollback_codex {
        changes.push(rollback_single("codex", &home_path(".codex/config.toml")?)?);
    }

    if rollback_claude {
        changes.push(rollback_single(
            "claude",
            &home_path(".claude/settings.json")?,
        )?);
    }

    Ok(IntegrationSummary { changes })
}

pub fn install_codex_notify(binary_path: &Path) -> Result<IntegrationChange> {
    let file_path = home_path(".codex/config.toml")?;
    ensure_parent(&file_path)?;

    let backup_path = if file_path.exists() {
        Some(make_backup(&file_path)?)
    } else {
        None
    };

    let text = if file_path.exists() {
        fs::read_to_string(&file_path)
            .with_context(|| format!("failed reading {}", file_path.display()))?
    } else {
        String::new()
    };

    let mut toml_val = if text.trim().is_empty() {
        TomlValue::Table(Default::default())
    } else {
        text.parse::<TomlValue>()
            .with_context(|| format!("failed parsing TOML {}", file_path.display()))?
    };

    if !matches!(toml_val, TomlValue::Table(_)) {
        return Err(anyhow!("codex config root is not a table"));
    }

    let desired_notify = TomlValue::Array(vec![
        TomlValue::String(binary_path.to_string_lossy().to_string()),
        TomlValue::String("bridge".to_string()),
        TomlValue::String("codex".to_string()),
    ]);

    let table = toml_val
        .as_table_mut()
        .ok_or_else(|| anyhow!("codex config is not a table"))?;

    let existing_notify = table.get("notify").cloned();
    let (applied, message) = if existing_notify.as_ref() == Some(&desired_notify) {
        (
            false,
            "Codex notify already configured for Agent Alert".to_string(),
        )
    } else {
        table.insert("notify".to_string(), desired_notify);
        let msg = if existing_notify.is_some() {
            "Codex notify updated to Agent Alert array command".to_string()
        } else {
            "Codex notify configured for Agent Alert".to_string()
        };
        (true, msg)
    };

    let rendered = toml::to_string_pretty(&toml_val).context("failed serializing codex TOML")?;
    fs::write(&file_path, rendered)
        .with_context(|| format!("failed writing {}", file_path.display()))?;

    Ok(IntegrationChange {
        provider: "codex".to_string(),
        file_path,
        backup_path,
        applied,
        message,
    })
}

pub fn install_claude_hooks(binary_path: &Path) -> Result<IntegrationChange> {
    let file_path = home_path(".claude/settings.json")?;
    ensure_parent(&file_path)?;

    let backup_path = if file_path.exists() {
        Some(make_backup(&file_path)?)
    } else {
        None
    };

    let existing = if file_path.exists() {
        fs::read_to_string(&file_path)
            .with_context(|| format!("failed reading {}", file_path.display()))?
    } else {
        "{}".to_string()
    };

    let mut root: JsonValue = serde_json::from_str(&existing)
        .with_context(|| format!("failed parsing JSON {}", file_path.display()))?;

    if !root.is_object() {
        root = json!({});
    }

    let obj = root
        .as_object_mut()
        .ok_or_else(|| anyhow!("claude settings root not object"))?;

    let hooks = obj
        .entry("hooks")
        .or_insert_with(|| JsonValue::Object(Map::new()));

    if !hooks.is_object() {
        *hooks = JsonValue::Object(Map::new());
    }

    let hook_obj = hooks
        .as_object_mut()
        .ok_or_else(|| anyhow!("hooks value was not object"))?;

    let mut any_change = false;

    for event in CLAUDE_EVENTS {
        let entry = hook_obj
            .entry(event.to_string())
            .or_insert_with(|| JsonValue::Array(Vec::new()));

        if !entry.is_array() {
            *entry = JsonValue::Array(Vec::new());
            any_change = true;
        }

        let arr = entry
            .as_array_mut()
            .ok_or_else(|| anyhow!("hook event entry is not array"))?;

        let command = format!(
            "{} bridge claude --event {}",
            shell_escape(binary_path),
            event
        );
        let (mut normalized_matchers, transformed) = normalize_claude_hook_matchers(arr);
        if transformed {
            any_change = true;
        }

        let already_present = normalized_matchers.iter().any(|matcher| {
            matcher
                .get("hooks")
                .and_then(|hooks| hooks.as_array())
                .is_some_and(|hooks| {
                    hooks.iter().any(|hook| {
                        hook.get("name")
                            .and_then(|v| v.as_str())
                            .is_some_and(|name| name == "agent-alert")
                            || hook
                                .get("command")
                                .and_then(|v| v.as_str())
                                .is_some_and(|cmd| cmd.contains("bridge claude --event"))
                    })
                })
        });

        if !already_present {
            let wildcard = ensure_wildcard_matcher(&mut normalized_matchers);
            let hooks = wildcard
                .get_mut("hooks")
                .and_then(|v| v.as_array_mut())
                .ok_or_else(|| anyhow!("wildcard matcher hooks is not array"))?;
            hooks.push(json!({
                "name": "agent-alert",
                "type": "command",
                "command": command,
                "async": true,
                "timeout": 3
            }));
            any_change = true;
        }

        *entry = JsonValue::Array(normalized_matchers);
    }

    let rendered =
        serde_json::to_string_pretty(&root).context("failed serializing claude settings")?;
    fs::write(&file_path, rendered)
        .with_context(|| format!("failed writing {}", file_path.display()))?;

    let message = if any_change {
        "Claude hooks configured for Agent Alert".to_string()
    } else {
        "Claude hooks already configured for Agent Alert".to_string()
    };

    Ok(IntegrationChange {
        provider: "claude".to_string(),
        file_path,
        backup_path,
        applied: any_change,
        message,
    })
}

fn normalize_claude_hook_matchers(existing: &[JsonValue]) -> (Vec<JsonValue>, bool) {
    let mut transformed = false;
    let mut normalized = Vec::new();

    for entry in existing {
        let Some(obj) = entry.as_object() else {
            transformed = true;
            continue;
        };

        let has_matcher = obj.get("matcher").and_then(|v| v.as_str()).is_some();
        let has_hooks = obj.get("hooks").and_then(|v| v.as_array()).is_some();

        if has_matcher && has_hooks {
            normalized.push(entry.clone());
            continue;
        }

        // Legacy format was a direct hook object in the event array.
        if obj.get("command").and_then(|v| v.as_str()).is_some()
            && obj.get("type").and_then(|v| v.as_str()).is_some()
        {
            normalized.push(json!({
                "matcher": "*",
                "hooks": [entry.clone()]
            }));
            transformed = true;
            continue;
        }

        transformed = true;
    }

    (normalized, transformed)
}

fn ensure_wildcard_matcher(matchers: &mut Vec<JsonValue>) -> &mut Map<String, JsonValue> {
    if let Some(index) = matchers
        .iter()
        .position(|value| value.get("matcher").and_then(|v| v.as_str()) == Some("*"))
    {
        return matchers[index].as_object_mut().expect("matcher object");
    }

    matchers.push(json!({
        "matcher": "*",
        "hooks": []
    }));
    matchers
        .last_mut()
        .expect("matcher inserted")
        .as_object_mut()
        .expect("matcher object")
}

pub fn detect_project_overrides(starting_dir: &Path) -> Vec<ProjectOverride> {
    let mut current = Some(starting_dir);
    let mut found = Vec::new();

    while let Some(dir) = current {
        let codex_override = dir.join(".codex/config.toml");
        if codex_override.exists() {
            found.push(ProjectOverride {
                provider: "codex".to_string(),
                path: codex_override,
            });
        }

        let claude_override = dir.join(".claude/settings.json");
        if claude_override.exists() {
            found.push(ProjectOverride {
                provider: "claude".to_string(),
                path: claude_override,
            });
        }

        let claude_local_override = dir.join(".claude/settings.local.json");
        if claude_local_override.exists() {
            found.push(ProjectOverride {
                provider: "claude".to_string(),
                path: claude_local_override,
            });
        }

        current = dir.parent();
    }

    found
}

fn home_path(suffix: &str) -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(suffix))
}

fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed creating parent dir {}", parent.display()))?;
    }
    Ok(())
}

fn make_backup(path: &Path) -> Result<PathBuf> {
    let stamp = Utc::now().format("%Y%m%d%H%M%S");
    let backup = path.with_extension(format!("bak.{stamp}"));
    fs::copy(path, &backup).with_context(|| {
        format!(
            "failed creating backup from {} to {}",
            path.display(),
            backup.display()
        )
    })?;
    Ok(backup)
}

fn shell_escape(path: &Path) -> String {
    let value = path.to_string_lossy();
    if value.contains(' ') {
        format!("\"{}\"", value)
    } else {
        value.into_owned()
    }
}

fn rollback_single(provider: &str, file_path: &Path) -> Result<IntegrationChange> {
    let backup = latest_backup(file_path)?;
    let Some(backup_path) = backup else {
        return Ok(IntegrationChange {
            provider: provider.to_string(),
            file_path: file_path.to_path_buf(),
            backup_path: None,
            applied: false,
            message: "No backup file found".to_string(),
        });
    };

    fs::copy(&backup_path, file_path).with_context(|| {
        format!(
            "failed restoring backup from {} to {}",
            backup_path.display(),
            file_path.display()
        )
    })?;

    Ok(IntegrationChange {
        provider: provider.to_string(),
        file_path: file_path.to_path_buf(),
        backup_path: Some(backup_path),
        applied: true,
        message: "Restored latest backup".to_string(),
    })
}

fn latest_backup(file_path: &Path) -> Result<Option<PathBuf>> {
    let Some(parent) = file_path.parent() else {
        return Ok(None);
    };
    let Some(stem) = file_path.file_stem().and_then(|name| name.to_str()) else {
        return Ok(None);
    };
    let expected_prefix = format!("{stem}.bak.");

    let mut candidates = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
            continue;
        };

        if !name.starts_with(&expected_prefix) {
            continue;
        }

        let metadata = fs::metadata(&path)?;
        let modified = metadata.modified().ok();
        candidates.push((path, modified));
    }

    candidates.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(candidates.last().map(|tuple| tuple.0.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_claude_hook_matchers_upgrades_legacy_entries() {
        let legacy = vec![json!({
            "name": "agent-alert",
            "type": "command",
            "command": "/tmp/agent-alert bridge claude --event PreToolUse",
            "async": true,
            "timeout": 3
        })];

        let (normalized, transformed) = normalize_claude_hook_matchers(&legacy);
        assert!(transformed);
        assert_eq!(normalized.len(), 1);
        let first = normalized[0].as_object().expect("matcher object");
        assert_eq!(first.get("matcher").and_then(|v| v.as_str()), Some("*"));
        assert!(first
            .get("hooks")
            .and_then(|v| v.as_array())
            .is_some_and(|hooks| hooks.len() == 1));
    }

    #[test]
    fn ensure_wildcard_matcher_reuses_existing() {
        let mut matchers = vec![json!({
            "matcher": "*",
            "hooks": []
        })];
        let _ = ensure_wildcard_matcher(&mut matchers);
        assert_eq!(matchers.len(), 1);
    }
}
