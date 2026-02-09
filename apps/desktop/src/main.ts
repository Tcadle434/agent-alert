import "./style.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type PlanTier = "free" | "pro";
type SessionState =
  | "working"
  | "waiting_approval"
  | "turn_complete"
  | "idle"
  | "error"
  | "exited"
  | "locked_by_plan";

type SessionSnapshot = {
  session_key: string;
  provider: "codex" | "claude";
  session_id?: string | null;
  thread_id?: string | null;
  pid?: number | null;
  cwd?: string | null;
  state: SessionState;
  confidence: "verified" | "inferred";
  last_event_at: string;
  state_updated_at: string;
  last_message?: string | null;
  turn_id?: string | null;
};

type WalletSnapshot = {
  sparks_balance: number;
  sparks_earned_today: number;
};

type CosmeticItem = {
  item_id: string;
  name: string;
  rarity: string;
  category: string;
  price_sparks: number;
  tier_required: PlanTier;
};

type InventoryItem = {
  item_id: string;
  owned: boolean;
  equipped: boolean;
  acquired_at?: string | null;
};

type DashboardSnapshot = {
  plan_tier: PlanTier;
  sessions: SessionSnapshot[];
  wallet: WalletSnapshot;
  catalog: CosmeticItem[];
  inventory: InventoryItem[];
  server_time: string;
};

type SnapshotResponse =
  | { type: "snapshot"; snapshot: DashboardSnapshot }
  | { type: "error"; message: string };

type CheckoutInterval = "monthly" | "annual";

const appRoot = document.querySelector<HTMLDivElement>("#app");
if (!appRoot) {
  throw new Error("missing app root");
}
const app = appRoot;

const state = {
  snapshot: null as DashboardSnapshot | null,
  status: "Booting Agent Alert...",
  health: "",
  integrationMessage: "",
  overrideMessage: "",
  filter: "active" as "all" | "active" | "locked",
  lastSnapshotMs: 0
};

void bootstrap();

async function bootstrap() {
  render();
  await setupSnapshotPush();

  try {
    const started = await invoke<boolean>("ensure_daemon_running");
    state.status = started
      ? "Daemon launched. Monitoring sessions now."
      : "Daemon already running.";
  } catch (error) {
    state.status = `Daemon unavailable: ${toMessage(error)}`;
  }

  await refreshSnapshot();
  await refreshHealth();
  render();

  setInterval(async () => {
    await refreshHealth();
    // Fallback poll if push stream stalls.
    if (Date.now() - state.lastSnapshotMs > 12000) {
      await refreshSnapshot();
    }
    render();
  }, 4000);
}

async function refreshSnapshot() {
  try {
    const response = await invoke<unknown>("get_snapshot");
    if (!isSnapshotResponse(response)) {
      state.status = "Snapshot response shape was invalid";
      return;
    }
    applySnapshotResponse(response);
  } catch (error) {
    state.status = `Snapshot unavailable: ${toMessage(error)}`;
  }
}

async function refreshHealth() {
  try {
    const value = (await invoke("get_health")) as {
      type: string;
      spool_depth?: number;
      sessions_tracked?: number;
    };
    if (value.type === "health") {
      state.health = `Health OK • ${value.sessions_tracked ?? 0} sessions • ${value.spool_depth ?? 0} queued`;
    }
  } catch {
    state.health = "Health unavailable";
  }
}

async function setupSnapshotPush() {
  try {
    await listen<unknown>("agent-alert://snapshot", (event) => {
      const payload = event.payload;
      if (!isSnapshotResponse(payload)) return;
      applySnapshotResponse(payload);
      render();
    });
    state.status = "Connected. Listening for live updates.";
  } catch (error) {
    state.status = `Live updates unavailable: ${toMessage(error)}`;
  }
}

function applySnapshotResponse(response: SnapshotResponse) {
  if (response.type === "snapshot") {
    state.snapshot = response.snapshot;
    state.lastSnapshotMs = Date.now();
    state.status = `Connected. Last update ${relativeTime(response.snapshot.server_time)}.`;
    return;
  }

  if (response.type === "error") {
    state.status = `Snapshot error: ${response.message}`;
  }
}

function render() {
  const snapshot = state.snapshot;
  const sessions = filteredSessions(snapshot?.sessions ?? []);
  const robotMood = deriveRobotMood(sessions);

  app.innerHTML = `
    <main class="shell">
      <section class="hero panel">
        <div class="hero-head">
          <div>
            <p class="eyebrow">Agent Alert Command Center</p>
            <h1>Stay in flow while agents run.</h1>
            <p class="subtext">Track Codex and Claude Code sessions in real time, hear when turns complete, and spend Sparks on your bot room.</p>
          </div>
          <div class="plan-pill plan-${snapshot?.plan_tier ?? "free"}">${(snapshot?.plan_tier ?? "free").toUpperCase()}</div>
        </div>

        <div class="hero-grid">
          <div class="robot-stage">
            <div class="robot robot-${robotMood}">
              <div class="robot-ant"></div>
              <div class="robot-head">
                <div class="robot-eyes">
                  <span></span><span></span>
                </div>
                <div class="robot-mouth"></div>
              </div>
              <div class="robot-body">
                <div class="robot-screen">${robotMoodLabel(robotMood)}</div>
              </div>
              <div class="robot-shadow"></div>
            </div>
            <div class="stage-decor decor-a"></div>
            <div class="stage-decor decor-b"></div>
          </div>

          <div class="stats">
            <article class="stat-card">
              <h3>Sparks</h3>
              <p>${snapshot?.wallet.sparks_balance ?? 0}</p>
              <small>+${snapshot?.wallet.sparks_earned_today ?? 0} today</small>
            </article>
            <article class="stat-card">
              <h3>Tracked Sessions</h3>
              <p>${snapshot?.sessions.length ?? 0}</p>
              <small>${sessions.filter((s) => s.state !== "locked_by_plan").length} active</small>
            </article>
            <article class="stat-card">
              <h3>Status</h3>
              <p>${escapeHtml(state.status)}</p>
              <small>${escapeHtml(state.health || "Latency target: realtime")}</small>
            </article>
          </div>
        </div>

        <div class="actions">
          <button id="connect-codex" class="btn btn-main">Connect Codex</button>
          <button id="connect-claude" class="btn btn-main">Connect Claude</button>
          <button id="rollback-integrations" class="btn">Rollback Hooks</button>
          <button id="install-launch-agent" class="btn">Start At Login</button>
          <button id="remove-launch-agent" class="btn">Stop At Login</button>
          <button id="scan-overrides" class="btn">Scan Repo Overrides</button>
          <button id="plan-free" class="btn ${snapshot?.plan_tier === "free" ? "is-active" : ""}">Use Free</button>
          <button id="plan-pro" class="btn ${snapshot?.plan_tier === "pro" ? "is-active" : ""}">Use Pro</button>
          <button id="emit-test-approval" class="btn">Trigger Test Approval</button>
          <button id="emit-test-completion" class="btn">Trigger Test Completion (+Sparks)</button>
          <button id="upgrade-monthly" class="btn btn-upgrade">Upgrade Monthly (Stripe)</button>
          <button id="upgrade-annual" class="btn btn-upgrade">Upgrade Annual (Stripe)</button>
        </div>
        <p class="inline-note">${escapeHtml(state.integrationMessage || state.overrideMessage)}</p>
      </section>

      <section class="sessions panel">
        <div class="section-head">
          <h2>Agent Sessions</h2>
          <div class="filters">
            <button id="filter-all" class="chip ${state.filter === "all" ? "is-active" : ""}">All</button>
            <button id="filter-active" class="chip ${state.filter === "active" ? "is-active" : ""}">Active</button>
            <button id="filter-locked" class="chip ${state.filter === "locked" ? "is-active" : ""}">Locked</button>
          </div>
        </div>
        <div class="session-grid">
          ${sessions.length === 0 ? "<div class='empty'>No sessions yet. Run codex or claude in your terminal.</div>" : sessions.map(renderSession).join("")}
        </div>
      </section>

      <section class="shop panel">
        <div class="section-head">
          <h2>Cosmetics Shop</h2>
          <p class="subtext">Playful-cartoon command center unlocks powered by Sparks.</p>
        </div>
        <div class="shop-grid">
          ${(snapshot?.catalog ?? []).map((item) => renderItem(item, snapshot)).join("")}
        </div>
      </section>
    </main>
  `;

  wireEvents();
}

function filteredSessions(sessions: SessionSnapshot[]): SessionSnapshot[] {
  if (state.filter === "active") {
    return sessions.filter(
      (s) =>
        s.state === "working" ||
        s.state === "waiting_approval" ||
        s.state === "turn_complete"
    );
  }
  if (state.filter === "locked") {
    return sessions.filter((s) => s.state === "locked_by_plan");
  }
  return sessions;
}

function renderSession(session: SessionSnapshot): string {
  const isLocked = session.state === "locked_by_plan";
  return `
    <article class="session-card ${isLocked ? "locked" : ""}">
      <header>
        <span class="badge provider-${session.provider}">${session.provider.toUpperCase()}</span>
        <span class="badge state-${session.state}">${labelState(session.state)}</span>
      </header>
      <h3>${escapeHtml(session.session_key)}</h3>
      <p class="path">${escapeHtml(session.cwd ?? "Unknown path")}</p>
      <p class="meta">Confidence: ${session.confidence}</p>
      <p class="meta">Updated ${relativeTime(session.last_event_at)}</p>
      ${isLocked ? "<p class='lock-copy'>Free tier tracks one live session. Upgrade to monitor this one too.</p>" : ""}
    </article>
  `;
}

function renderItem(item: CosmeticItem, snapshot: DashboardSnapshot | null): string {
  const owned = snapshot?.inventory.some((it) => it.item_id === item.item_id && it.owned);
  const equipped = snapshot?.inventory.some(
    (it) => it.item_id === item.item_id && it.owned && it.equipped
  );
  const gated = item.tier_required === "pro" && snapshot?.plan_tier !== "pro";

  return `
    <article class="item-card ${gated ? "gated" : ""}">
      <div class="item-top">
        <span class="badge rarity-${item.rarity}">${item.rarity}</span>
        <span class="badge">${item.category}</span>
      </div>
      <h3>${escapeHtml(item.name)}</h3>
      <p>${item.price_sparks} Sparks</p>
      <div class="item-actions">
        <button class="btn ${owned ? "" : "btn-main"}" data-action="buy" data-item="${item.item_id}" ${owned || gated ? "disabled" : ""}>${owned ? "Owned" : "Buy"}</button>
        <button class="btn" data-action="equip" data-item="${item.item_id}" ${!owned || equipped ? "disabled" : ""}>Equip</button>
        <button class="btn" data-action="unequip" data-item="${item.item_id}" ${!equipped ? "disabled" : ""}>Unequip</button>
      </div>
      ${gated ? "<p class='lock-copy'>Pro cosmetic</p>" : ""}
    </article>
  `;
}

function wireEvents() {
  bindClick("connect-codex", async () => {
    await connectProviders(true, false);
  });
  bindClick("connect-claude", async () => {
    await connectProviders(false, true);
  });
  bindClick("rollback-integrations", async () => {
    await rollbackProviders();
  });
  bindClick("scan-overrides", async () => {
    await scanOverrides();
  });
  bindClick("install-launch-agent", async () => {
    await configureLaunchAgent(true);
  });
  bindClick("remove-launch-agent", async () => {
    await configureLaunchAgent(false);
  });
  bindClick("plan-free", async () => {
    await switchPlan("free");
  });
  bindClick("plan-pro", async () => {
    await switchPlan("pro");
  });
  bindClick("emit-test-approval", async () => {
    await triggerTestApproval();
  });
  bindClick("emit-test-completion", async () => {
    await triggerTestCompletion();
  });
  bindClick("upgrade-monthly", async () => {
    await startCheckout("monthly");
  });
  bindClick("upgrade-annual", async () => {
    await startCheckout("annual");
  });
  bindClick("filter-all", async () => {
    state.filter = "all";
    render();
  });
  bindClick("filter-active", async () => {
    state.filter = "active";
    render();
  });
  bindClick("filter-locked", async () => {
    state.filter = "locked";
    render();
  });

  document.querySelectorAll<HTMLButtonElement>("button[data-action]").forEach((button) => {
    button.onclick = async () => {
      const action = button.dataset.action;
      const item = button.dataset.item;
      if (!action || !item) return;

      if (action === "buy") {
        await invoke("purchase_item", { item_id: item });
      } else if (action === "equip") {
        await invoke("equip_item", { item_id: item });
      } else if (action === "unequip") {
        await invoke("unequip_item", { item_id: item });
      }

      await refreshSnapshot();
      render();
    };
  });
}

async function connectProviders(codex: boolean, claude: boolean) {
  try {
    const summary = await invoke<{ changes: Array<{ message: string }> }>(
      "install_provider_integrations",
      {
        codex,
        claude
      }
    );
    state.integrationMessage = summary.changes.map((change) => change.message).join(" | ");
  } catch (error) {
    state.integrationMessage = `Integration setup failed: ${toMessage(error)}`;
  }
  render();
}

async function rollbackProviders() {
  try {
    const summary = await invoke<{ changes: Array<{ message: string }> }>(
      "rollback_provider_integrations",
      {
        codex: true,
        claude: true
      }
    );
    state.integrationMessage = summary.changes.map((change) => change.message).join(" | ");
  } catch (error) {
    state.integrationMessage = `Rollback failed: ${toMessage(error)}`;
  }
  render();
}

async function scanOverrides() {
  try {
    const overrides = await invoke<Array<{ provider: string; path: string }>>(
      "detect_overrides_from"
    );
    if (overrides.length === 0) {
      state.overrideMessage = "No project-level overrides found in current path chain.";
    } else {
      state.overrideMessage = `Overrides found: ${overrides
        .map((override) => `${override.provider} at ${override.path}`)
        .join(" | ")}`;
    }
  } catch (error) {
    state.overrideMessage = `Override scan failed: ${toMessage(error)}`;
  }
  render();
}

async function switchPlan(plan: PlanTier) {
  try {
    await invoke("set_plan", { plan });
    await refreshSnapshot();
  } catch (error) {
    state.status = `Failed to switch plan: ${toMessage(error)}`;
  }
  render();
}

async function configureLaunchAgent(enable: boolean) {
  try {
    await invoke(enable ? "install_launch_agent" : "remove_launch_agent");
    state.integrationMessage = enable
      ? "LaunchAgent installed. Agent Alert will start at login."
      : "LaunchAgent removed.";
  } catch (error) {
    state.integrationMessage = `LaunchAgent update failed: ${toMessage(error)}`;
  }
  render();
}

async function startCheckout(interval: CheckoutInterval) {
  try {
    const url = await invoke<string>("create_checkout_session", { interval });
    await invoke("open_external_url", { url });
    state.integrationMessage = `Opened Stripe checkout (${interval}).`;
  } catch (error) {
    state.integrationMessage = `Checkout failed: ${toMessage(error)}`;
  }
  render();
}

async function triggerTestCompletion() {
  try {
    await invoke("emit_test_completion", { provider: "claude" });
    await refreshSnapshot();
    state.integrationMessage = "Injected verified test completion (+Sparks if under cap).";
  } catch (error) {
    state.integrationMessage = `Test completion failed: ${toMessage(error)}`;
  }
  render();
}

async function triggerTestApproval() {
  try {
    await invoke("emit_test_approval", { provider: "codex" });
    await refreshSnapshot();
    state.integrationMessage = "Injected test approval event (waiting_approval).";
  } catch (error) {
    state.integrationMessage = `Test approval failed: ${toMessage(error)}`;
  }
  render();
}

function bindClick(id: string, handler: () => void | Promise<void>) {
  const node = document.getElementById(id);
  if (!node) return;
  node.onclick = () => {
    void handler();
  };
}

function deriveRobotMood(sessions: SessionSnapshot[]): string {
  if (sessions.some((s) => s.state === "waiting_approval")) return "approval";
  if (sessions.some((s) => s.state === "working")) return "working";
  if (sessions.some((s) => s.state === "turn_complete")) return "celebrate";
  if (sessions.some((s) => s.state === "error")) return "error";
  return "idle";
}

function robotMoodLabel(mood: string): string {
  switch (mood) {
    case "approval":
      return "Need Approval";
    case "working":
      return "Working";
    case "celebrate":
      return "Turn Complete";
    case "error":
      return "Error";
    default:
      return "Idle";
  }
}

function labelState(stateValue: SessionState): string {
  switch (stateValue) {
    case "working":
      return "Working";
    case "waiting_approval":
      return "Waiting Approval";
    case "turn_complete":
      return "Complete";
    case "locked_by_plan":
      return "Locked";
    default:
      return stateValue.replace(/_/g, " ");
  }
}

function relativeTime(timestamp: string): string {
  const diff = Date.now() - new Date(timestamp).getTime();
  const seconds = Math.floor(diff / 1000);
  if (seconds < 60) return `${seconds}s ago`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.floor(minutes / 60);
  return `${hours}h ago`;
}

function toMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return String(err);
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

function isSnapshotResponse(value: unknown): value is SnapshotResponse {
  if (!value || typeof value !== "object") {
    return false;
  }

  const candidate = value as { type?: unknown; snapshot?: unknown; message?: unknown };
  if (candidate.type === "snapshot") {
    return !!candidate.snapshot && typeof candidate.snapshot === "object";
  }

  if (candidate.type === "error") {
    return typeof candidate.message === "string";
  }

  return false;
}
