# Agent Alert Desktop App

Tauri + TypeScript command center for session visibility, alerts, and cosmetic progression.

## Dev

```bash
npm install
npm run tauri dev
```

The app expects the `agent-alert` CLI daemon socket at `~/.agent-alert/run/agent-alert.sock`.

## Main Invokes
- `ensure_daemon_running`
- `install_launch_agent`
- `remove_launch_agent`
- `get_snapshot`
- `set_plan`
- `purchase_item`
- `equip_item`
- `unequip_item`
- `install_provider_integrations`
- `detect_overrides_from`
- `get_upgrade_info`
