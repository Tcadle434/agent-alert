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

const CLAUDE_EVENTS: [&str; 6] = [
    "SessionStart",
    "PreToolUse",
    "PostToolUse",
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

    let cmd = format!("{} bridge codex", shell_escape(binary_path));

    let table = toml_val
        .as_table_mut()
        .ok_or_else(|| anyhow!("codex config is not a table"))?;

    let mut applied = true;
    let message;

    if let Some(existing_notify) = table.get("notify").and_then(|v| v.as_str()) {
        if existing_notify.contains("agent-alert") || existing_notify.contains("bridge codex") {
            applied = false;
            message = "Codex notify already configured for Agent Alert".to_string();
        } else {
            let chain_script = ensure_codex_notify_chain(binary_path, existing_notify)?;
            table.insert(
                "notify".to_string(),
                TomlValue::String(shell_escape(&chain_script)),
            );
            message = format!(
                "Codex notify chained existing command with Agent Alert via {}",
                chain_script.display()
            );
        }
    } else {
        table.insert("notify".to_string(), TomlValue::String(cmd));
        message = "Codex notify configured for Agent Alert".to_string();
    }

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
        }

        let arr = entry
            .as_array_mut()
            .ok_or_else(|| anyhow!("hook event entry is not array"))?;

        let command = format!(
            "{} bridge claude --event {}",
            shell_escape(binary_path),
            event
        );

        let already_present = arr.iter().any(|value| {
            value
                .get("name")
                .and_then(|v| v.as_str())
                .map(|name| name == "agent-alert")
                .unwrap_or(false)
        });

        if !already_present {
            arr.push(json!({
                "name": "agent-alert",
                "type": "command",
                "command": command,
                "async": true,
                "timeout": 3
            }));
            any_change = true;
        }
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

fn ensure_codex_notify_chain(binary_path: &Path, existing_notify: &str) -> Result<PathBuf> {
    let chain_path = home_path(".agent-alert/bin/codex_notify_chain.sh")?;
    ensure_parent(&chain_path)?;

    let script = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\n{} \"$@\" || true\n{} bridge codex \"$@\"\n",
        existing_notify,
        shell_escape(binary_path)
    );

    fs::write(&chain_path, script)
        .with_context(|| format!("failed writing chain script {}", chain_path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&chain_path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&chain_path, perms)?;
    }

    Ok(chain_path)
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
