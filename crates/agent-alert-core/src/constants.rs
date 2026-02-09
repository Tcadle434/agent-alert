use chrono::Duration;

pub const APP_NAME: &str = "agent-alert";
pub const SOCKET_FILE: &str = "agent-alert.sock";
pub const DB_FILE: &str = "agent-alert.db";
pub const DEFAULT_IDLE_TIMEOUT_SECS: i64 = 120;
pub const DEFAULT_WORKING_GRACE_SECS: i64 = 15;
pub const DEFAULT_REWARD_SPARKS: i64 = 10;
pub const FREE_DAILY_CAP_SPARKS: i64 = 300;
pub const PRO_DAILY_CAP_SPARKS: i64 = 1200;
pub const MIN_REWARD_ELAPSED_SECS: i64 = 5;
pub const NOTIFICATION_COOLDOWN_SECS: i64 = 2;

pub fn default_idle_timeout() -> Duration {
    Duration::seconds(DEFAULT_IDLE_TIMEOUT_SECS)
}
