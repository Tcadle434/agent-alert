# Agent Alert Quickstart

## 1. Build CLI
```bash
cargo build -p agent-alert-cli
```

## 2. Initialize Local Config
```bash
scripts/init_config.sh
```

## 3. Run Daemon
```bash
cargo run -p agent-alert-cli -- daemon
```

## 4. Connect Providers (one-time)
```bash
cargo run -p agent-alert-cli -- install-integrations --codex true --claude true
```

## 5. Emit Test Event
```bash
cargo run -p agent-alert-cli -- emit-test --provider claude
```

## 6. View Snapshot
```bash
cargo run -p agent-alert-cli -- health
cargo run -p agent-alert-cli -- snapshot
```

## 7. Run Desktop App
```bash
cd apps/desktop
npm install
npm run tauri dev
```

## Optional: Install LaunchAgent
```bash
cargo run -p agent-alert-cli -- install-launch-agent --load true
```

Rollback integrations if needed:
```bash
cargo run -p agent-alert-cli -- rollback-integrations --codex true --claude true
```

Run local smoke demo:
```bash
scripts/demo_smoke.sh
```
