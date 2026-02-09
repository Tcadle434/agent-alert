# Agent Alert Ops Runbook

## Daemon Health Check
```bash
cargo run -p agent-alert-cli -- ping
cargo run -p agent-alert-cli -- health
cargo run -p agent-alert-cli -- snapshot
```

Diagnostics JSON dump:
```bash
cargo run -p agent-alert-cli -- diagnostics --out /tmp/agent-alert-diagnostics.json
```

Diagnostics bundle (json + logs + queues):
```bash
scripts/export_diagnostics_bundle.sh /tmp/agent-alert-diagnostics
```

## Runtime Config
Default runtime config path:
- `~/.agent-alert/config/config.toml`

Bootstrap config template:
```bash
scripts/init_config.sh
```

## Replay Queue
If bridge events are emitted while daemon is offline, they are spooled at:
- `~/.agent-alert/run/pending-events.jsonl`

Daemon replays this file periodically.

Event journal path:
- `~/.agent-alert/run/journal-events.jsonl`

Daemon replays journal events at startup and keeps a compact tail for recovery.

## LaunchAgent Management
Install and load at login:
```bash
cargo run -p agent-alert-cli -- install-launch-agent --load true
```

Remove and unload:
```bash
cargo run -p agent-alert-cli -- remove-launch-agent --unload true
```

## Provider Integrations
Install global hooks/notify:
```bash
cargo run -p agent-alert-cli -- install-integrations --codex true --claude true
```

Rollback to latest backups:
```bash
cargo run -p agent-alert-cli -- rollback-integrations --codex true --claude true
```

Detect project overrides from current directory:
```bash
cargo run -p agent-alert-cli -- detect-overrides
```

## Logs
LaunchAgent logs (when enabled):
- `~/.agent-alert/log/daemon.out.log`
- `~/.agent-alert/log/daemon.err.log`
