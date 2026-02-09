use crate::models::PlanTier;
use crate::settings::StripeConfigFile;
use anyhow::{anyhow, Context, Result};
use hmac::{Hmac, Mac};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingInterval {
    Monthly,
    Annual,
}

impl BillingInterval {
    pub fn as_str(&self) -> &'static str {
        match self {
            BillingInterval::Monthly => "monthly",
            BillingInterval::Annual => "annual",
        }
    }
}

pub async fn create_checkout_session(
    config: &StripeConfigFile,
    interval: BillingInterval,
    client_reference_id: Option<&str>,
) -> Result<String> {
    let secret = if !config.stripe.secret_key.trim().is_empty() {
        config.stripe.secret_key.trim().to_string()
    } else {
        std::env::var("STRIPE_SECRET_KEY").context(
            "Stripe secret key missing; set stripe.secret_key in ~/.agent-alert/config/stripe.toml or STRIPE_SECRET_KEY env var",
        )?
    };

    let price_id = match interval {
        BillingInterval::Monthly => config.plans.pro_monthly_price_id.trim(),
        BillingInterval::Annual => config.plans.pro_annual_price_id.trim(),
    };

    if price_id.is_empty() {
        return Err(anyhow!("stripe price id for interval is missing"));
    }

    let success_url = config.checkout.success_url.trim();
    let cancel_url = config.checkout.cancel_url.trim();

    if success_url.is_empty() || cancel_url.is_empty() {
        return Err(anyhow!(
            "checkout success/cancel URLs are missing in stripe config"
        ));
    }

    let client_reference_id = client_reference_id.unwrap_or("agent-alert-local-user");

    let form = vec![
        ("mode", "subscription".to_string()),
        ("success_url", success_url.to_string()),
        ("cancel_url", cancel_url.to_string()),
        ("line_items[0][price]", price_id.to_string()),
        ("line_items[0][quantity]", "1".to_string()),
        ("allow_promotion_codes", "true".to_string()),
        ("client_reference_id", client_reference_id.to_string()),
        ("metadata[agent_alert_tier]", "pro".to_string()),
        (
            "metadata[agent_alert_interval]",
            interval.as_str().to_string(),
        ),
        (
            "subscription_data[metadata][agent_alert_tier]",
            "pro".to_string(),
        ),
        (
            "subscription_data[metadata][agent_alert_interval]",
            interval.as_str().to_string(),
        ),
    ];

    let client = Client::new();
    let response = client
        .post("https://api.stripe.com/v1/checkout/sessions")
        .bearer_auth(secret)
        .form(&form)
        .send()
        .await
        .context("failed creating stripe checkout session")?;

    let status = response.status();
    let body = response
        .text()
        .await
        .context("failed reading stripe checkout response")?;

    if !status.is_success() {
        return Err(anyhow!("stripe checkout error {}: {}", status, body));
    }

    let payload: Value = serde_json::from_str(&body).context("invalid stripe checkout response")?;
    let url = payload
        .get("url")
        .and_then(|value| value.as_str())
        .ok_or_else(|| anyhow!("stripe checkout response missing url"))?;

    Ok(url.to_string())
}

pub fn webhook_secret(config: &StripeConfigFile) -> Option<String> {
    if !config.stripe.webhook_secret.trim().is_empty() {
        return Some(config.stripe.webhook_secret.trim().to_string());
    }

    std::env::var("STRIPE_WEBHOOK_SECRET")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

pub fn verify_webhook_signature(secret: &str, signature_header: &str, payload: &str) -> bool {
    let timestamp = signature_header
        .split(',')
        .find_map(|part| part.strip_prefix("t="));

    let signatures: Vec<&str> = signature_header
        .split(',')
        .filter_map(|part| part.strip_prefix("v1="))
        .collect();

    let Some(timestamp) = timestamp else {
        return false;
    };

    if signatures.is_empty() {
        return false;
    }

    let signed_payload = format!("{timestamp}.{payload}");

    let mut mac = match Hmac::<Sha256>::new_from_slice(secret.as_bytes()) {
        Ok(value) => value,
        Err(_) => return false,
    };
    mac.update(signed_payload.as_bytes());
    let expected = mac.finalize().into_bytes();

    for signature in signatures {
        let decoded = match hex::decode(signature) {
            Ok(value) => value,
            Err(_) => continue,
        };

        if expected.as_slice() == decoded.as_slice() {
            return true;
        }
    }

    false
}

pub fn derive_plan_update_from_event(
    event: &Value,
    stripe_config: &StripeConfigFile,
) -> Option<(PlanTier, String)> {
    let event_type = event.get("type").and_then(Value::as_str)?;
    let event_text = event.to_string();
    let monthly_price = stripe_config.plans.pro_monthly_price_id.trim();
    let annual_price = stripe_config.plans.pro_annual_price_id.trim();

    let relevant_price = (!monthly_price.is_empty() && event_text.contains(monthly_price))
        || (!annual_price.is_empty() && event_text.contains(annual_price));

    match event_type {
        "checkout.session.completed" | "checkout.session.async_payment_succeeded" => {
            Some((PlanTier::Pro, event_type.to_string()))
        }
        "checkout.session.async_payment_failed" => Some((PlanTier::Free, event_type.to_string())),
        "invoice.paid" if relevant_price => Some((PlanTier::Pro, event_type.to_string())),
        "invoice.payment_failed" if relevant_price => {
            Some((PlanTier::Free, event_type.to_string()))
        }
        "customer.subscription.updated" if relevant_price => {
            let status = event
                .pointer("/data/object/status")
                .and_then(Value::as_str)
                .unwrap_or_default();

            let plan = match status {
                "active" | "trialing" | "past_due" => PlanTier::Pro,
                _ => PlanTier::Free,
            };
            Some((plan, format!("{}:{status}", event_type)))
        }
        "customer.subscription.deleted" if relevant_price => {
            Some((PlanTier::Free, event_type.to_string()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_verification_works() {
        let secret = "whsec_test";
        let payload = r#"{"type":"checkout.session.completed"}"#;
        let timestamp = "1700000000";
        let signed_payload = format!("{timestamp}.{payload}");

        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("hmac");
        mac.update(signed_payload.as_bytes());
        let digest = hex::encode(mac.finalize().into_bytes());

        let header = format!("t={timestamp},v1={digest}");
        assert!(verify_webhook_signature(secret, &header, payload));
    }
}
