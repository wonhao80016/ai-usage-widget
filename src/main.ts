import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AccountSnapshot,
  LimitWindow,
  LocalUsage,
  ProcessUsage,
  Settings,
  SystemStats,
  WindowKind,
} from "./types";

const appEl = document.getElementById("app") as HTMLElement;
const accountsEl = document.getElementById("accounts") as HTMLElement;
const statusEl = document.getElementById("status") as HTMLElement;
const refreshBtn = document.getElementById("btn-refresh") as HTMLButtonElement;
const settingsBtn = document.getElementById("btn-settings") as HTMLButtonElement;
const sysmonEl = document.getElementById("sysmon") as HTMLElement;
const netUpEl = document.getElementById("net-up") as HTMLElement;
const netDownEl = document.getElementById("net-down") as HTMLElement;
const diskEl = document.getElementById("sys-disk") as HTMLElement;
const diskLabelEl = document.getElementById("disk-label") as HTMLElement;
const diskFreeEl = document.getElementById("disk-free") as HTMLElement;
const diskFillEl = document.getElementById("disk-fill") as HTMLElement;
const procsEl = document.getElementById("procs") as HTMLElement;

let settings: Settings | null = null;
let snapshots: AccountSnapshot[] = [];

function windowLabel(kind: WindowKind): string {
  if (kind === "five_hour") return "5h";
  if (kind === "weekly") return "7d";
  return kind.other;
}

const MAX_DURATION_DAYS = 30;

function formatDuration(secs: number): string {
  if (secs < 60) return "<1m";
  const days = Math.floor(secs / 86_400);
  if (days > MAX_DURATION_DAYS) return `>${MAX_DURATION_DAYS}d`;
  const h = Math.floor((secs % 86_400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (days > 0) return `${days}d ${h}h`;
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

function secondsUntil(epochSecs: number): number {
  return epochSecs - Math.floor(Date.now() / 1000);
}

function formatCountdown(resetsAt: number | null): string {
  if (resetsAt === null) return "--";
  const secs = secondsUntil(resetsAt);
  return secs <= 0 ? "resetting" : formatDuration(secs);
}

function formatEta(eta: number | null): string {
  if (eta === null) return "";
  const secs = secondsUntil(eta);
  return secs <= 0 ? "exhausted" : `hits 100% in ${formatDuration(secs)}`;
}

function severity(pct: number): string {
  if (pct >= 90) return "crit";
  if (pct >= 75) return "warn";
  return "ok";
}

function renderWindow(w: LimitWindow): string {
  const pct = Math.max(0, Math.min(100, w.usedPercent));
  const eta = formatEta(w.exhaustEta);
  return `
    <div class="win ${severity(pct)}">
      <div class="win-head">
        <span class="win-kind">${esc(windowLabel(w.kind))}</span>
        <span class="win-pct">${pct.toFixed(0)}%</span>
        <span class="win-reset">resets in ${formatCountdown(w.resetsAt)}</span>
      </div>
      <div class="bar-track"><div class="bar-fill" style="width:${pct}%"></div></div>
      ${eta ? `<div class="win-eta">${eta}</div>` : ""}
    </div>`;
}

interface Unit {
  size: number;
  suffix: string;
  digits: number;
}

// Units must be sorted ascending, starting with size 1, each `base` times the previous.
function formatScaled(n: number, base: number, units: Unit[]): string {
  let i = units.length - 1;
  while (i > 0 && n < units[i].size) i--;
  if (i < units.length - 1 && Number((n / units[i].size).toFixed(units[i].digits)) >= base) i++;
  const unit = units[i];
  return `${(n / unit.size).toFixed(unit.digits)}${unit.suffix}`;
}

const TOKEN_UNITS: Unit[] = [
  { size: 1, suffix: "", digits: 0 },
  { size: 1e3, suffix: "k", digits: 0 },
  { size: 1e6, suffix: "M", digits: 1 },
  { size: 1e9, suffix: "B", digits: 1 },
];

const BYTE_UNITS: Unit[] = [
  { size: 1, suffix: " B", digits: 0 },
  { size: 1024, suffix: " KB", digits: 0 },
  { size: 1024 ** 2, suffix: " MB", digits: 0 },
  { size: 1024 ** 3, suffix: " GB", digits: 1 },
];

const RATE_UNITS: Unit[] = [
  { size: 1, suffix: " B/s", digits: 0 },
  { size: 1024, suffix: " KB/s", digits: 0 },
  { size: 1024 ** 2, suffix: " MB/s", digits: 1 },
];

function formatTokens(n: number): string {
  return formatScaled(n, 1000, TOKEN_UNITS);
}

function renderLocal(local: LocalUsage | null): string {
  if (!local) return "";
  const parts = [`today ${formatTokens(local.todayTokens)} tok`];
  const denominator = local.inputTokens + local.cacheReadTokens + local.cacheCreationTokens;
  if (denominator > 0) {
    parts.push(`cache hit ${((local.cacheReadTokens / denominator) * 100).toFixed(0)}%`);
  }
  return `<div class="local">${parts.join(" · ")}</div>`;
}

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

const HEX_COLOR = /^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

function renderAccount(a: AccountSnapshot): string {
  const color = a.color !== null && HEX_COLOR.test(a.color) ? a.color : "#888";
  const status = esc(a.status);
  const badge = a.status === "ok" ? "" : `<span class="badge ${status}">${status}</span>`;
  const email = settings?.showAccountEmail !== false ? (a.identity?.email ?? "") : "";
  const emailEl = email ? `<span class="email" title="${esc(email)}">${esc(email)}</span>` : "";
  const body =
    a.limits && a.limits.windows.length > 0
      ? a.limits.windows.map(renderWindow).join("")
      : `<div class="empty">${esc(a.error ?? "no data yet")}</div>`;
  const failed = a.status === "error" || a.status === "stale";
  const err = failed && a.limits && a.error ? `<div class="err">${esc(a.error)}</div>` : "";
  return `
    <section class="account ${status}" style="--accent:${color}">
      <div class="account-head">
        <span class="dot"></span>
        <span class="label">${esc(a.label)}</span>
        <span class="plan">${esc(a.limits?.plan ?? a.identity?.plan ?? "")}</span>
        ${emailEl}
        ${badge}
      </div>
      ${body}
      ${renderLocal(a.local)}
      ${err}
    </section>`;
}

interface Gauge {
  root: HTMLElement;
  fill: SVGCircleElement;
  value: HTMLElement;
  sub: HTMLElement;
}

function gauge(id: string): Gauge {
  const root = document.getElementById(id) as HTMLElement;
  return {
    root,
    fill: root.querySelector(".ring-fill") as SVGCircleElement,
    value: root.querySelector(".ring-value") as HTMLElement,
    sub: root.querySelector(".gauge-sub") as HTMLElement,
  };
}

const cpuGauge = gauge("gauge-cpu");
const ramGauge = gauge("gauge-ram");
let lastProcsHtml = "";

function formatBytes(n: number): string {
  return formatScaled(n, 1024, BYTE_UNITS);
}

function formatRate(n: number | null): string {
  return n === null ? "--" : formatScaled(n, 1024, RATE_UNITS);
}

function updateGauge(g: Gauge, pct: number | null, sub: string): void {
  const clamped = pct === null ? 0 : Math.max(0, Math.min(100, pct));
  g.root.className = `gauge ${severity(clamped)}`;
  g.fill.style.strokeDashoffset = String(100 - clamped);
  g.value.textContent = pct === null ? "--" : `${clamped.toFixed(0)}%`;
  g.sub.textContent = sub;
}

function renderProcess(p: ProcessUsage): string {
  const name = p.name.replace(/\.exe$/i, "");
  const count = p.instances > 1 ? `<span class="proc-count">×${p.instances}</span>` : "";
  return `<li><span class="proc-name" title="${esc(p.name)}">${esc(name)}${count}</span>` +
    `<span class="proc-cpu">${p.cpuPercent.toFixed(1)}%</span>` +
    `<span class="proc-mem">${formatBytes(p.memBytes)}</span></li>`;
}

function renderSystemStats(stats: SystemStats): void {
  updateGauge(cpuGauge, stats.cpuPercent, "");
  const mem = stats.memory;
  if (mem && mem.totalBytes > 0) {
    const gb = (n: number) => (n / 1024 ** 3).toFixed(1);
    updateGauge(ramGauge, (mem.usedBytes / mem.totalBytes) * 100, `${gb(mem.usedBytes)}/${gb(mem.totalBytes)} GB`);
  } else {
    updateGauge(ramGauge, null, "");
  }
  netUpEl.textContent = formatRate(stats.netTxBytesPerSec);
  netDownEl.textContent = formatRate(stats.netRxBytesPerSec);
  const disk = stats.disk;
  if (disk && disk.totalBytes > 0) {
    const usedPct = ((disk.totalBytes - disk.freeBytes) / disk.totalBytes) * 100;
    diskEl.className = `sys-disk ${severity(usedPct)}`;
    diskLabelEl.textContent = disk.mount;
    diskFreeEl.textContent = `${formatBytes(disk.freeBytes)} free`;
    diskFillEl.style.width = `${usedPct}%`;
  } else {
    diskEl.className = "sys-disk";
    diskFreeEl.textContent = "--";
    diskFillEl.style.width = "0%";
  }
  const procsHtml = stats.topProcesses.map(renderProcess).join("");
  if (procsHtml !== lastProcsHtml) {
    procsEl.innerHTML = procsHtml;
    lastProcsHtml = procsHtml;
  }
}

function render(): void {
  document.documentElement.dataset.desktopMode = settings?.desktopMode ?? "topmost";
  sysmonEl.hidden = !settings?.showSystemStats;
  accountsEl.dataset.layout = settings?.layout ?? "vertical";
  accountsEl.innerHTML = snapshots.map(renderAccount).join("");
  const okCount = snapshots.filter((s) => s.status === "ok").length;
  statusEl.textContent = `${okCount}/${snapshots.length} live · ${settings?.desktopMode ?? "?"}`;
  scheduleWindowFit();
}

async function loadInitial(): Promise<void> {
  settings = await invoke<Settings>("get_settings");
  snapshots = await invoke<AccountSnapshot[]>("get_snapshots");
  render();
}

refreshBtn.addEventListener("click", () => {
  void invoke("refresh_now");
});

settingsBtn.addEventListener("click", () => {
  void invoke("open_settings");
});

void listen<AccountSnapshot[]>("snapshots-updated", (event) => {
  snapshots = event.payload;
  render();
});

void listen<SystemStats>("system-stats", (event) => {
  renderSystemStats(event.payload);
});

void listen<Settings>("settings-updated", (event) => {
  settings = event.payload;
  render();
  scheduleWindowFit(true);
});

let fitFrame: number | null = null;
let fitInFlight = false;
let forceWindowFit = false;
let retryTimer: ReturnType<typeof setTimeout> | null = null;
let fitAttempts = 0;
let fitGeneration = 0;
let lastFitTarget = "";
let lastFitViewport = "";

function windowFitTarget(): { width: number; height: number } | null {
  if (!settings) return null;
  const contentHeight = Math.ceil(appEl.getBoundingClientRect().height);
  if (contentHeight === 0) return null;
  return { width: settings.widgetWidth, height: Math.max(40, Math.min(2000, contentHeight)) };
}

function viewportFits(target: { width: number; height: number }): boolean {
  return Math.abs(window.innerWidth - target.width) <= 1 &&
    Math.abs(window.innerHeight - target.height) <= 1;
}

function scheduleWindowFit(force = false): void {
  const target = windowFitTarget();
  if (!target) return;
  const targetKey = `${target.width}:${target.height}:${window.devicePixelRatio}`;
  const viewportKey = `${window.innerWidth}:${window.innerHeight}`;
  const changed = force || targetKey !== lastFitTarget ||
    (!fitInFlight && retryTimer === null && viewportKey !== lastFitViewport);
  lastFitTarget = targetKey;
  lastFitViewport = viewportKey;
  forceWindowFit ||= force;
  if (changed) {
    fitGeneration++;
    fitAttempts = 0;
    if (retryTimer !== null) {
      clearTimeout(retryTimer);
      retryTimer = null;
    }
  }
  if (fitFrame !== null || fitInFlight || retryTimer !== null) return;
  fitFrame = requestAnimationFrame(() => {
    fitFrame = null;
    void fitWindowToContent();
  });
}

async function fitWindowToContent(): Promise<void> {
  const target = windowFitTarget();
  if (!target || fitAttempts >= 4 || (!forceWindowFit && viewportFits(target))) return;

  const generation = fitGeneration;
  forceWindowFit = false;
  fitInFlight = true;
  fitAttempts++;
  let failed = false;
  try {
    await invoke("resize_widget", { height: target.height });
  } catch (error) {
    console.error("Failed to resize widget", error);
    failed = true;
    forceWindowFit = true;
  } finally {
    fitInFlight = false;
    if (generation !== fitGeneration) {
      scheduleWindowFit();
    } else if ((failed || !viewportFits(target)) && fitAttempts < 4) {
      retryTimer = setTimeout(() => {
        retryTimer = null;
        scheduleWindowFit();
      }, 250 * 2 ** (fitAttempts - 1));
    }
  }
}

new ResizeObserver(() => scheduleWindowFit()).observe(appEl);
window.addEventListener("resize", () => scheduleWindowFit());
const widgetWindow = getCurrentWindow();
void widgetWindow.onScaleChanged(() => scheduleWindowFit(true));
void widgetWindow.onResized(() => scheduleWindowFit());

setInterval(render, 30_000);

void loadInitial();
