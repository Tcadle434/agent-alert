use crate::constants::{
    DEFAULT_IDLE_TIMEOUT_SECS, DEFAULT_REWARD_SPARKS, FREE_DAILY_CAP_SPARKS, PRO_DAILY_CAP_SPARKS,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub state: StateConfig,
    #[serde(default)]
    pub rewards: RewardsConfig,
    #[serde(default)]
    pub notifications: NotificationsConfig,
    #[serde(default)]
    pub billing: BillingConfig,
    #[serde(default)]
    pub retention: RetentionConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            state: StateConfig::default(),
            rewards: RewardsConfig::default(),
            notifications: NotificationsConfig::default(),
            billing: BillingConfig::default(),
            retention: RetentionConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateConfig {
    #[serde(default = "default_idle_timeout_secs")]
    pub idle_timeout_secs: i64,
    #[serde(default = "default_true")]
    pub process_probe_enabled: bool,
    #[serde(default = "default_true")]
    pub codex_transcript_enabled: bool,
}

impl Default for StateConfig {
    fn default() -> Self {
        Self {
            idle_timeout_secs: default_idle_timeout_secs(),
            process_probe_enabled: default_true(),
            codex_transcript_enabled: default_true(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewardsConfig {
    #[serde(default = "default_reward_base")]
    pub base_sparks: i64,
    #[serde(default = "default_free_daily_cap")]
    pub free_daily_cap: i64,
    #[serde(default = "default_pro_daily_cap")]
    pub pro_daily_cap: i64,
    #[serde(default = "default_min_reward_elapsed_secs")]
    pub min_full_reward_elapsed_secs: i64,
}

impl Default for RewardsConfig {
    fn default() -> Self {
        Self {
            base_sparks: default_reward_base(),
            free_daily_cap: default_free_daily_cap(),
            pro_daily_cap: default_pro_daily_cap(),
            min_full_reward_elapsed_secs: default_min_reward_elapsed_secs(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationsConfig {
    #[serde(default = "default_true")]
    pub completion_enabled: bool,
    #[serde(default = "default_true")]
    pub approval_enabled: bool,
    #[serde(default = "default_completion_sound")]
    pub completion_sound: String,
    #[serde(default = "default_approval_sound")]
    pub approval_sound: String,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            completion_enabled: true,
            approval_enabled: true,
            completion_sound: default_completion_sound(),
            approval_sound: default_approval_sound(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingConfig {
    #[serde(default = "default_checkout_url")]
    pub stripe_checkout_url: String,
}

impl Default for BillingConfig {
    fn default() -> Self {
        Self {
            stripe_checkout_url: default_checkout_url(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_events_retention_days")]
    pub events_retention_days: i64,
    #[serde(default = "default_sessions_retention_days")]
    pub sessions_retention_days: i64,
    #[serde(default = "default_cleanup_interval_mins")]
    pub cleanup_interval_mins: i64,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            enabled: default_true(),
            events_retention_days: default_events_retention_days(),
            sessions_retention_days: default_sessions_retention_days(),
            cleanup_interval_mins: default_cleanup_interval_mins(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripeConfigFile {
    #[serde(default)]
    pub stripe: StripeApiKeys,
    #[serde(default)]
    pub plans: StripePlanConfig,
    #[serde(default)]
    pub checkout: StripeCheckoutConfig,
    #[serde(default)]
    pub webhook: StripeWebhookConfig,
}

impl Default for StripeConfigFile {
    fn default() -> Self {
        Self {
            stripe: StripeApiKeys::default(),
            plans: StripePlanConfig::default(),
            checkout: StripeCheckoutConfig::default(),
            webhook: StripeWebhookConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripeApiKeys {
    #[serde(default)]
    pub publishable_key: String,
    #[serde(default)]
    pub secret_key: String,
    #[serde(default = "default_stripe_webhook_secret")]
    pub webhook_secret: String,
}

impl Default for StripeApiKeys {
    fn default() -> Self {
        Self {
            publishable_key: String::new(),
            secret_key: String::new(),
            webhook_secret: default_stripe_webhook_secret(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripePlanConfig {
    #[serde(default = "default_monthly_product_id")]
    pub pro_monthly_product_id: String,
    #[serde(default = "default_monthly_price_id")]
    pub pro_monthly_price_id: String,
    #[serde(default = "default_annual_product_id")]
    pub pro_annual_product_id: String,
    #[serde(default = "default_annual_price_id")]
    pub pro_annual_price_id: String,
}

impl Default for StripePlanConfig {
    fn default() -> Self {
        Self {
            pro_monthly_product_id: default_monthly_product_id(),
            pro_monthly_price_id: default_monthly_price_id(),
            pro_annual_product_id: default_annual_product_id(),
            pro_annual_price_id: default_annual_price_id(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripeCheckoutConfig {
    #[serde(default = "default_success_url")]
    pub success_url: String,
    #[serde(default = "default_cancel_url")]
    pub cancel_url: String,
}

impl Default for StripeCheckoutConfig {
    fn default() -> Self {
        Self {
            success_url: default_success_url(),
            cancel_url: default_cancel_url(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StripeWebhookConfig {
    #[serde(default = "default_webhook_host")]
    pub listen_host: String,
    #[serde(default = "default_webhook_port")]
    pub listen_port: u16,
    #[serde(default = "default_webhook_path")]
    pub endpoint_path: String,
}

impl Default for StripeWebhookConfig {
    fn default() -> Self {
        Self {
            listen_host: default_webhook_host(),
            listen_port: default_webhook_port(),
            endpoint_path: default_webhook_path(),
        }
    }
}

pub fn config_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".agent-alert/config"))
}

pub fn config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.toml"))
}

pub fn stripe_config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("stripe.toml"))
}

pub fn load_app_config() -> Result<AppConfig> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(AppConfig::default());
    }

    let raw = std::fs::read_to_string(&path)
        .with_context(|| format!("failed reading config {}", path.display()))?;
    let parsed = toml::from_str::<AppConfig>(&raw)
        .with_context(|| format!("failed parsing config {}", path.display()))?;
    Ok(parsed)
}

pub fn write_default_config_if_missing() -> Result<PathBuf> {
    let path = config_path()?;
    if path.exists() {
        return Ok(path);
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let template = default_config_template();
    std::fs::write(&path, template)
        .with_context(|| format!("failed writing default config {}", path.display()))?;

    Ok(path)
}

pub fn load_stripe_config() -> Result<StripeConfigFile> {
    let path = stripe_config_path()?;
    if !path.exists() {
        return Ok(StripeConfigFile::default());
    }

    let raw = std::fs::read_to_string(&path)
        .with_context(|| format!("failed reading stripe config {}", path.display()))?;
    let parsed = toml::from_str::<StripeConfigFile>(&raw)
        .with_context(|| format!("failed parsing stripe config {}", path.display()))?;
    Ok(parsed)
}

pub fn write_default_stripe_config_if_missing() -> Result<PathBuf> {
    let path = stripe_config_path()?;
    if path.exists() {
        return Ok(path);
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let template = default_stripe_config_template();
    std::fs::write(&path, template)
        .with_context(|| format!("failed writing default stripe config {}", path.display()))?;
    Ok(path)
}

pub fn default_config_template() -> String {
    format!(
        "# Agent Alert runtime config\n\n[state]\nidle_timeout_secs = {}\nprocess_probe_enabled = true\ncodex_transcript_enabled = true\n\n[rewards]\nbase_sparks = {}\nfree_daily_cap = {}\npro_daily_cap = {}\nmin_full_reward_elapsed_secs = {}\n\n[notifications]\ncompletion_enabled = true\napproval_enabled = true\ncompletion_sound = \"{}\"\napproval_sound = \"{}\"\n\n[billing]\nstripe_checkout_url = \"{}\"\n\n[retention]\nenabled = true\nevents_retention_days = {}\nsessions_retention_days = {}\ncleanup_interval_mins = {}\n",
        default_idle_timeout_secs(),
        default_reward_base(),
        default_free_daily_cap(),
        default_pro_daily_cap(),
        default_min_reward_elapsed_secs(),
        default_completion_sound(),
        default_approval_sound(),
        default_checkout_url(),
        default_events_retention_days(),
        default_sessions_retention_days(),
        default_cleanup_interval_mins()
    )
}

pub fn default_stripe_config_template() -> String {
    format!(
        "# Agent Alert Stripe config (test mode by default)\n\n[stripe]\npublishable_key = \"\"\nsecret_key = \"\"\nwebhook_secret = \"{}\"\n\n[plans]\npro_monthly_product_id = \"{}\"\npro_monthly_price_id = \"{}\"\npro_annual_product_id = \"{}\"\npro_annual_price_id = \"{}\"\n\n[checkout]\nsuccess_url = \"{}\"\ncancel_url = \"{}\"\n\n[webhook]\nlisten_host = \"{}\"\nlisten_port = {}\nendpoint_path = \"{}\"\n",
        default_stripe_webhook_secret(),
        default_monthly_product_id(),
        default_monthly_price_id(),
        default_annual_product_id(),
        default_annual_price_id(),
        default_success_url(),
        default_cancel_url(),
        default_webhook_host(),
        default_webhook_port(),
        default_webhook_path()
    )
}

fn default_idle_timeout_secs() -> i64 {
    DEFAULT_IDLE_TIMEOUT_SECS
}

fn default_reward_base() -> i64 {
    DEFAULT_REWARD_SPARKS
}

fn default_free_daily_cap() -> i64 {
    FREE_DAILY_CAP_SPARKS
}

fn default_pro_daily_cap() -> i64 {
    PRO_DAILY_CAP_SPARKS
}

fn default_min_reward_elapsed_secs() -> i64 {
    5
}

fn default_checkout_url() -> String {
    "https://example.com/agent-alert-pro".to_string()
}

fn default_true() -> bool {
    true
}

fn default_completion_sound() -> String {
    "Glass".to_string()
}

fn default_approval_sound() -> String {
    "Ping".to_string()
}

fn default_events_retention_days() -> i64 {
    14
}

fn default_sessions_retention_days() -> i64 {
    30
}

fn default_cleanup_interval_mins() -> i64 {
    240
}

fn default_stripe_webhook_secret() -> String {
    "whsec_99fab2a3306bcf3275c7602ec4d3226bfa0e42fbf1adf1dffb9f88cbdab1e605".to_string()
}

fn default_monthly_product_id() -> String {
    "prod_TwrwCj1ir4OTml".to_string()
}

fn default_monthly_price_id() -> String {
    "price_1SyyD2KAbtNc7RAruN0O02gh".to_string()
}

fn default_annual_product_id() -> String {
    "prod_TwrxtTejgzexjO".to_string()
}

fn default_annual_price_id() -> String {
    "price_1SyyDjKAbtNc7RAr39OhQr0l".to_string()
}

fn default_success_url() -> String {
    "https://agentalert.app/billing/success".to_string()
}

fn default_cancel_url() -> String {
    "https://agentalert.app/billing/cancel".to_string()
}

fn default_webhook_host() -> String {
    "127.0.0.1".to_string()
}

fn default_webhook_port() -> u16 {
    8787
}

fn default_webhook_path() -> String {
    "/stripe/webhook".to_string()
}
