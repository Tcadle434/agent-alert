# Stripe Billing Integration

Agent Alert uses Stripe for Pro subscriptions.

## Current Implementation State
- UI includes upgrade CTA and reads `AGENT_ALERT_STRIPE_CHECKOUT_URL`.
- Entitlement state is stored locally (`free` or `pro`) in SQLite.
- CLI supports local plan switching via `set-plan` for development.

## Licensing Model Decision
- **Best UX:** Stripe checkout + account-linked entitlement cache on device.
- **Alternative:** key-based local license.
  - User pastes a signed license key in app settings.
  - App verifies signature locally and unlocks Pro.
  - Easier offline, but worse user experience and weaker lifecycle control (refunds, cancellations, seat management).
- Recommended for Agent Alert: account-linked Stripe entitlement with local cache.

## Production Wiring Plan
1. Host a billing backend service with Stripe secret key.
2. Create checkout sessions using `scripts/stripe/create_checkout_session.js` logic (or Stripe SDK).
3. On successful subscription webhook (`checkout.session.completed`, `customer.subscription.updated`), compute entitlement state.
4. Issue signed entitlement token or push entitlement update to client.
5. Desktop app validates entitlement signature and updates local plan state.

## Minimal Variables
- `STRIPE_SECRET_KEY`
- `AGENT_ALERT_STRIPE_CHECKOUT_URL`
- `WEBHOOK_SECRET`

## Security Requirements
- Never ship Stripe secret key in desktop binary.
- Verify webhook signatures before trusting billing events.
- Add grace period for temporary billing API failures.
