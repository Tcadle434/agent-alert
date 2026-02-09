#!/usr/bin/env node
/*
  Lightweight Stripe Checkout session creator.
  Usage:
    STRIPE_SECRET_KEY=... node scripts/stripe/create_checkout_session.js --price price_xxx --success https://... --cancel https://...
*/

const args = process.argv.slice(2);
const options = {};
for (let i = 0; i < args.length; i += 2) {
  const key = args[i]?.replace(/^--/, "");
  const value = args[i + 1];
  if (!key || !value) continue;
  options[key] = value;
}

const secret = process.env.STRIPE_SECRET_KEY;
if (!secret) {
  console.error("Missing STRIPE_SECRET_KEY.");
  process.exit(1);
}

if (!options.price || !options.success || !options.cancel) {
  console.error("Required flags: --price --success --cancel");
  process.exit(1);
}

const body = new URLSearchParams({
  mode: "subscription",
  success_url: options.success,
  cancel_url: options.cancel,
  "line_items[0][price]": options.price,
  "line_items[0][quantity]": "1",
  client_reference_id: options.client_reference_id || "agent-alert-user"
});

fetch("https://api.stripe.com/v1/checkout/sessions", {
  method: "POST",
  headers: {
    Authorization: `Bearer ${secret}`,
    "Content-Type": "application/x-www-form-urlencoded"
  },
  body
})
  .then(async (response) => {
    const payload = await response.json();
    if (!response.ok) {
      console.error(JSON.stringify(payload, null, 2));
      process.exit(1);
    }
    console.log(JSON.stringify({ id: payload.id, url: payload.url }, null, 2));
  })
  .catch((error) => {
    console.error(error);
    process.exit(1);
  });
