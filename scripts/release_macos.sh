#!/usr/bin/env bash
set -euo pipefail

# Expected env variables:
# APPLE_ID, APPLE_TEAM_ID, APPLE_APP_SPECIFIC_PASSWORD
# SIGNING_IDENTITY (Developer ID Application: ...)

cd apps/desktop
npm install
npm run tauri build

echo "Build complete."
echo "Configure tauri signer/notarization in apps/desktop/src-tauri/tauri.conf.json as needed for production certs."
