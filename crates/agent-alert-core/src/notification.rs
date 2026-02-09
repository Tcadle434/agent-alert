use anyhow::Result;
use std::process::Command;

pub trait Notifier: Send + Sync {
    fn notify_turn_complete(&self, title: &str, message: &str) -> Result<()>;
    fn notify_approval_needed(&self, title: &str, message: &str) -> Result<()>;
}

pub struct MacNotifier {
    completion_sound: String,
    approval_sound: String,
}

impl MacNotifier {
    pub fn new(completion_sound: impl Into<String>, approval_sound: impl Into<String>) -> Self {
        Self {
            completion_sound: completion_sound.into(),
            approval_sound: approval_sound.into(),
        }
    }
}

impl Default for MacNotifier {
    fn default() -> Self {
        Self::new("Glass", "Ping")
    }
}

impl MacNotifier {
    fn osascript_notify(title: &str, message: &str, sound: &str) -> Result<()> {
        let script = format!(
            "display notification \"{}\" with title \"{}\" sound name \"{}\"",
            escape_osascript(message),
            escape_osascript(title),
            escape_osascript(sound)
        );

        let _ = Command::new("osascript").arg("-e").arg(script).status();
        Ok(())
    }
}

impl Notifier for MacNotifier {
    fn notify_turn_complete(&self, title: &str, message: &str) -> Result<()> {
        Self::osascript_notify(title, message, &self.completion_sound)
    }

    fn notify_approval_needed(&self, title: &str, message: &str) -> Result<()> {
        Self::osascript_notify(title, message, &self.approval_sound)
    }
}

fn escape_osascript(value: &str) -> String {
    value.replace('"', "\\\"")
}
