#!/usr/bin/env node
/*
  Verifies Stripe webhook signature for raw payloads.
  Input:
    WEBHOOK_SECRET=... node verify_webhook_signature.js <raw_body_file> <stripe_signature_header>
*/

const crypto = require("node:crypto");
const fs = require("node:fs");

const [bodyPath, signatureHeader] = process.argv.slice(2);
const webhookSecret = process.env.WEBHOOK_SECRET;

if (!bodyPath || !signatureHeader || !webhookSecret) {
  console.error(
    "Usage: WEBHOOK_SECRET=... node verify_webhook_signature.js <raw_body_file> <stripe_signature_header>"
  );
  process.exit(1);
}

const rawBody = fs.readFileSync(bodyPath, "utf8");
const timestampPart = signatureHeader
  .split(",")
  .find((part) => part.startsWith("t="))
  ?.slice(2);
const sigPart = signatureHeader
  .split(",")
  .find((part) => part.startsWith("v1="))
  ?.slice(3);

if (!timestampPart || !sigPart) {
  console.error("Invalid Stripe-Signature header.");
  process.exit(1);
}

const signedPayload = `${timestampPart}.${rawBody}`;
const expected = crypto
  .createHmac("sha256", webhookSecret)
  .update(signedPayload, "utf8")
  .digest("hex");

const valid = crypto.timingSafeEqual(Buffer.from(expected), Buffer.from(sigPart));
console.log(JSON.stringify({ valid }, null, 2));
process.exit(valid ? 0 : 1);
