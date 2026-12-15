import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AccountSnapshot,
  AccountView,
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
const procsEl = document.getElementById("procs") as HTMLElement;

let settings: Settings | null = null;
let snapshots: AccountSnapshot[] = [];

function windowLabel(kind: WindowKind): string {
  if (kind === "five_hour") return "5h";
  if (kind === "weekly") return "7d";
  return kind.other;
}

function windowSeconds(kind: WindowKind): number | null {
  if (kind === "five_hour") return 5 * 3600;
  if (kind === "weekly") return 7 * 86_400;
  return null;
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

function formatReset(resetsAt: number | null): string {
  if (resetsAt === null) return "";
  const secs = secondsUntil(resetsAt);
  return secs <= 0 ? "resetting" : `resets in ${formatDuration(secs)}`;
}

function severity(pct: number): string {
  if (pct >= 90) return "crit";
  if (pct >= 75) return "warn";
  return "ok";
}

function clampPct(pct: number): number {
  return Math.max(0, Math.min(100, pct));
}

const DIAL_CENTER = 60;
const DIAL_START_DEG = 135;
const DIAL_SWEEP_DEG = 270;

function dialOffset(along: number, across: number, deg: number): string {
  const rad = (deg * Math.PI) / 180;
  const x = DIAL_CENTER + along * Math.cos(rad) - across * Math.sin(rad);
  const y = DIAL_CENTER + along * Math.sin(rad) + across * Math.cos(rad);
  return `${x.toFixed(2)} ${y.toFixed(2)}`;
}

function dialPoint(radius: number, deg: number): string {
  return dialOffset(radius, 0, deg);
}

function dialArc(radius: number): string {
  const end = DIAL_START_DEG + DIAL_SWEEP_DEG;
  return `M ${dialPoint(radius, DIAL_START_DEG)} A ${radius} ${radius} 0 1 1 ${dialPoint(radius, end)}`;
}

function elapsedFraction(w: LimitWindow): number | null {
  const length = windowSeconds(w.kind);
  if (length === null || w.resetsAt === null) return null;
  return Math.max(0, Math.min(1, 1 - secondsUntil(w.resetsAt) / length));
}

function renderFigure(pct: number): string {
  return `<span class="figure">${pct.toFixed(0)}<small>%</small></span>`;
}

function renderMeterWindow(w: LimitWindow): string {
  const pct = clampPct(w.usedPercent);
  const elapsed = elapsedFraction(w);
  let caret = "";
  let title = `${pct.toFixed(0)}% used`;
  if (elapsed !== null) {
    const elapsedPct = elapsed * 100;
    caret = `<span class="caret" style="left:${elapsedPct.toFixed(1)}%"></span>`;
    title += `, ${elapsedPct.toFixed(0)}% of the window elapsed`;
  }
  return `
    <div class="window ${severity(pct)}">
      <div class="window-read">
        ${renderFigure(pct)}
        <span class="window-kind">${esc(windowLabel(w.kind))}</span>
        <span class="window-reset">${formatReset(w.resetsAt)}</span>
      </div>
      <div class="meter" style="--pct:${pct.toFixed(1)}" title="${title}">
        <div class="meter-bar"><i></i></div>${caret}
      </div>
    </div>`;
}

// The plot and the gauge can tell two windows apart; later windows only get a text row.
const MARKS = ["mark-a", "mark-b"];

const PLOT_SIZE = 104;
const PLOT_MIN = 4;
const PLOT_MAX = PLOT_SIZE - PLOT_MIN;

function plotX(fraction: number): number {
  return PLOT_MIN + (PLOT_MAX - PLOT_MIN) * fraction;
}

function plotY(pct: number): number {
  return PLOT_MAX - ((PLOT_MAX - PLOT_MIN) * pct) / 100;
}

function renderProjection(w: LimitWindow, elapsed: number, pct: number): string {
  const length = windowSeconds(w.kind);
  if (w.exhaustEta === null || length === null || pct >= 100) return "";
  const secs = secondsUntil(w.exhaustEta);
  if (secs <= 0) return "";
  const etaElapsed = elapsed + secs / length;
  // An ETA past the reset leaves through the right edge below 100%, not through the top.
  const reach = Math.min(1, (1 - elapsed) / (etaElapsed - elapsed));
  const endX = plotX(elapsed + (etaElapsed - elapsed) * reach);
  const endY = plotY(pct + (100 - pct) * reach);
  return `<path class="projection" d="M ${plotX(elapsed).toFixed(2)} ${plotY(pct).toFixed(2)} L ${endX.toFixed(2)} ${endY.toFixed(2)}" />`;
}

function renderPlotMark(w: LimitWindow | undefined, mark: string): string {
  if (!w) return "";
  const elapsed = elapsedFraction(w);
  if (elapsed === null) return "";
  const pct = clampPct(w.usedPercent);
  const x = plotX(elapsed).toFixed(2);
  const y = plotY(pct).toFixed(2);
  return `
    <g class="${mark} ${severity(pct)}">
      <path class="stem" d="M ${x} ${plotY(elapsed * 100).toFixed(2)} V ${y}" />
      ${renderProjection(w, elapsed, pct)}
      <circle class="point" cx="${x}" cy="${y}" r="3.5" />
    </g>`;
}

function renderPlot(windows: LimitWindow[]): string {
  const mid = (PLOT_MIN + PLOT_MAX) / 2;
  const span = PLOT_MAX - PLOT_MIN;
  const marks = MARKS.map((mark, i) => renderPlotMark(windows[i], mark)).join("");
  return `
    <div class="visual plot" title="Used quota against window time. Above the dashed line is ahead of an even pace">
      <svg viewBox="0 0 ${PLOT_SIZE} ${PLOT_SIZE}" aria-hidden="true">
        <path class="grid" d="M ${PLOT_MIN} ${mid} H ${PLOT_MAX} M ${mid} ${PLOT_MIN} V ${PLOT_MAX}" />
        <rect class="frame" x="${PLOT_MIN}" y="${PLOT_MIN}" width="${span}" height="${span}" />
        <path class="pace" d="M ${PLOT_MIN} ${PLOT_MAX} L ${PLOT_MAX} ${PLOT_MIN}" />
        <text class="axis" x="${PLOT_MIN + 4}" y="${PLOT_MIN + 12}">used</text>
        <text class="axis" x="${PLOT_MAX - 4}" y="${PLOT_MAX - 4}" text-anchor="end">time</text>
        ${marks}
      </svg>
    </div>`;
}

function dialDeg(fraction: number): number {
  return DIAL_START_DEG + DIAL_SWEEP_DEG * fraction;
}

function dialLine(from: number, to: number, deg: number): string {
  return `M ${dialPoint(from, deg)} L ${dialPoint(to, deg)}`;
}

const GAUGE_TICK_STEP_PCT = 2;
const GAUGE_MAJOR_EVERY_PCT = 10;

function buildGaugeScale(): string {
  const zones: Record<string, string[]> = { ok: [], warn: [], crit: [] };
  for (let pct = 0; pct <= 100; pct += GAUGE_TICK_STEP_PCT) {
    const inner = pct % GAUGE_MAJOR_EVERY_PCT === 0 ? 44 : 47;
    zones[severity(pct)].push(dialLine(inner, 51, dialDeg(pct / 100)));
  }
  return Object.entries(zones)
    .map(([zone, lines]) => `<path class="scale ${zone}" d="${lines.join(" ")}" />`)
    .join("");
}

const GAUGE_SCALE = buildGaugeScale();

const NEEDLE_REACH = 42;
const NEEDLE_TAIL = -8;
const NEEDLE_HALF_WIDTH = 2;
const GAUGE_ARC_RADIUS = 36;

function renderGaugeNeedle(w: LimitWindow | undefined): string {
  if (!w) return "";
  const pct = clampPct(w.usedPercent);
  const deg = dialDeg(pct / 100);
  const elapsed = elapsedFraction(w);
  const bug = elapsed === null ? "" : `<path class="bug" d="${dialLine(54, 60, dialDeg(elapsed))}" />`;
  const needle = `M ${dialOffset(NEEDLE_TAIL, -NEEDLE_HALF_WIDTH, deg)} L ${dialPoint(NEEDLE_REACH, deg)} ` +
    `L ${dialOffset(NEEDLE_TAIL, NEEDLE_HALF_WIDTH, deg)} Z`;
  return `<g class="mark-a ${severity(pct)}">${bug}<path class="needle" d="${needle}" /></g>`;
}

function renderGaugeArc(w: LimitWindow | undefined): string {
  if (!w) return "";
  const pct = clampPct(w.usedPercent);
  const arc = dialArc(GAUGE_ARC_RADIUS);
  const fill = pct > 0
    ? `<path class="arc-fill" d="${arc}" pathLength="100" stroke-dasharray="${pct} 100" />`
    : "";
  const elapsed = elapsedFraction(w);
  const bug = elapsed === null
    ? ""
    : `<path class="bug" d="${dialLine(GAUGE_ARC_RADIUS - 4, GAUGE_ARC_RADIUS + 4, dialDeg(elapsed))}" />`;
  return `<g class="mark-b ${severity(pct)}"><path class="arc-track" d="${arc}" />${fill}${bug}</g>`;
}

function renderGauge(windows: LimitWindow[], lead: number): string {
  const needleWindow = lead < 0 ? undefined : windows[lead];
  const arcWindow = lead < 0 ? undefined : windows[MARKS.length - 1 - lead];
  let read = `<div class="gauge-read"><span class="figure">--</span></div>`;
  if (needleWindow) {
    const pct = clampPct(needleWindow.usedPercent);
    read = `
      <div class="gauge-read ${severity(pct)}">
        ${renderFigure(pct)}
        <span class="gauge-caption">${esc(windowLabel(needleWindow.kind))}</span>
      </div>`;
  }
  return `
    <div class="visual gauge" title="The needle shows the fuller of the first two limits, the inner arc the other. Marks show how much of each window has elapsed">
      <svg viewBox="0 0 120 120" aria-hidden="true">
        ${GAUGE_SCALE}${renderGaugeArc(arcWindow)}${renderGaugeNeedle(needleWindow)}
        <circle class="hub" cx="${DIAL_CENTER}" cy="${DIAL_CENTER}" r="3" />
      </svg>
      ${read}
    </div>`;
}

function leadIndex(windows: LimitWindow[]): number {
  let lead = -1;
  windows.slice(0, MARKS.length).forEach((w, i) => {
    if (lead < 0 || w.usedPercent > windows[lead].usedPercent) lead = i;
  });
  return lead;
}

// The gauge gives its needle to the fullest window, so its marks follow usage instead of order.
function windowMark(w: LimitWindow, index: number, view: AccountView, lead: number): string {
  if (index >= MARKS.length) return "mark-none";
  if (view === "gauge") return index === lead ? MARKS[0] : MARKS[1];
  return elapsedFraction(w) === null ? "mark-none" : MARKS[index];
}

function renderRow(w: LimitWindow, mark: string): string {
  const pct = clampPct(w.usedPercent);
  const kind = esc(windowLabel(w.kind));
  return `
    <div class="row ${mark} ${severity(pct)}">
      <span class="row-kind" title="${kind}">${kind}</span>
      <span class="row-pct">${pct.toFixed(0)}%</span>
      <span class="row-reset">${formatReset(w.resetsAt)}</span>
    </div>`;
}

function renderEta(w: LimitWindow): string {
  if (w.exhaustEta === null) return "";
  const secs = secondsUntil(w.exhaustEta);
  const label = esc(windowLabel(w.kind));
  const text = secs <= 0 ? `${label} limit reached` : `${label} full in ${formatDuration(secs)} at this pace`;
  const tone = severity(clampPct(w.usedPercent)) === "crit" || secs <= 0 ? "crit" : "";
  return `<div class="note eta ${tone}">${text}</div>`;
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
  const parts = [`${formatTokens(local.todayTokens)} tokens today`];
  const denominator = local.inputTokens + local.cacheReadTokens + local.cacheCreationTokens;
  if (denominator > 0) {
    parts.push(`${((local.cacheReadTokens / denominator) * 100).toFixed(0)}% cache hits`);
  }
  return `<div class="note">${parts.join(" · ")}</div>`;
}

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function capitalize(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const HEX_COLOR = /^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

function renderAccount(a: AccountSnapshot, view: AccountView): string {
  const color = a.color !== null && HEX_COLOR.test(a.color) ? a.color : "#85858b";
  const status = esc(a.status);
  const state = a.status === "ok" ? "" : `<span class="state ${status}">${esc(capitalize(a.status))}</span>`;
  const email = settings?.showAccountEmail !== false ? (a.identity?.email ?? "") : "";
  const emailEl = email ? `<span class="email" title="${esc(email)}">${esc(email)}</span>` : "";
  const windows = a.limits?.windows ?? [];
  const failed = a.status === "error" || a.status === "stale";
  let notes = "";
  if (windows.length > 0) {
    notes = windows.map(renderEta).join("") + renderLocal(a.local);
    if (failed && a.error) notes += `<div class="note err">${esc(a.error)}</div>`;
  } else {
    const errClass = a.status === "error" ? " err" : "";
    notes = `<div class="note${errClass}">${esc(a.error ?? "No data yet")}</div>` + renderLocal(a.local);
  }
  let visual = "";
  let readings = "";
  if (view === "meter") {
    if (windows.length > 0) readings = `<div class="windows">${windows.map(renderMeterWindow).join("")}</div>`;
  } else {
    const lead = leadIndex(windows);
    visual = view === "plot" ? renderPlot(windows) : renderGauge(windows, lead);
    const rows = windows.map((w, i) => renderRow(w, windowMark(w, i, view, lead))).join("");
    if (windows.length > 0) readings = `<div class="rows">${rows}</div>`;
  }
  return `
    <section class="account ${status}" style="--accent:${color}">
      ${visual}
      <div class="info">
        <div class="ident">
          <div class="account-head">
            <span class="dot"></span>
            <span class="label">${esc(a.label)}</span>
            <span class="plan">${esc(a.limits?.plan ?? a.identity?.plan ?? "")}</span>
            ${state}
          </div>
          ${emailEl}
        </div>
        ${readings}
        ${notes}
      </div>
    </section>`;
}

interface Stat {
  root: HTMLElement;
  label: HTMLElement;
  value: HTMLElement;
  meter: HTMLElement;
  sub: HTMLElement;
}

function stat(id: string): Stat {
  const root = document.getElementById(id) as HTMLElement;
  return {
    root,
    label: root.querySelector(".stat-label") as HTMLElement,
    value: root.querySelector(".stat-value") as HTMLElement,
    meter: root.querySelector(".meter") as HTMLElement,
    sub: root.querySelector(".stat-sub") as HTMLElement,
  };
}

const cpuStat = stat("stat-cpu");
const ramStat = stat("stat-ram");
const diskStat = stat("stat-disk");
const netDownEl = document.getElementById("net-down") as HTMLElement;
const netUpEl = document.getElementById("net-up") as HTMLElement;
let lastProcsHtml = "";

function formatBytes(n: number): string {
  return formatScaled(n, 1024, BYTE_UNITS);
}

function formatRate(n: number | null): string {
  return n === null ? "--" : formatScaled(n, 1024, RATE_UNITS);
}

function setStatValue(s: Stat, figure: string, unit: string): void {
  s.value.textContent = figure;
  if (unit) {
    const small = document.createElement("small");
    small.textContent = unit;
    s.value.append(small);
  }
}

function updateStat(s: Stat, pct: number | null, sub: string): void {
  const clamped = pct === null ? 0 : clampPct(pct);
  s.root.className = `stat ${pct === null ? "" : severity(clamped)}`;
  s.meter.style.setProperty("--pct", clamped.toFixed(1));
  if (pct === null) setStatValue(s, "--", "");
  else setStatValue(s, clamped.toFixed(0), "%");
  s.sub.textContent = sub;
}

function renderProcess(p: ProcessUsage): string {
  const name = p.name.replace(/\.exe$/i, "");
  const count = p.instances > 1 ? `<span class="proc-count">×${p.instances}</span>` : "";
  return `<li><span class="proc-name" title="${esc(p.name)}">${esc(name)}${count}</span>` +
    `<span class="proc-cpu">${p.cpuPercent.toFixed(1)}%</span>` +
    `<span class="proc-mem">${formatBytes(p.memBytes)}</span></li>`;
}

function renderSystemStats(stats: SystemStats): void {
  updateStat(cpuStat, stats.cpuPercent, "");
  const mem = stats.memory;
  if (mem && mem.totalBytes > 0) {
    const gb = (n: number) => (n / 1024 ** 3).toFixed(1);
    updateStat(ramStat, (mem.usedBytes / mem.totalBytes) * 100, `${gb(mem.usedBytes)}/${gb(mem.totalBytes)} GB`);
  } else {
    updateStat(ramStat, null, "");
  }
  netDownEl.textContent = formatRate(stats.netRxBytesPerSec);
  netUpEl.textContent = formatRate(stats.netTxBytesPerSec);
  const disk = stats.disk;
  if (disk && disk.totalBytes > 0) {
    const usedPct = ((disk.totalBytes - disk.freeBytes) / disk.totalBytes) * 100;
    diskStat.label.textContent = `Disk ${disk.mount.replace(/\\$/, "")}`;
    updateStat(diskStat, usedPct, `${formatBytes(disk.freeBytes)} free`);
  } else {
    diskStat.label.textContent = "Disk";
    updateStat(diskStat, null, "");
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
  const view = settings?.accountView ?? "meter";
  accountsEl.dataset.layout = settings?.layout ?? "vertical";
  accountsEl.dataset.view = view;
  accountsEl.innerHTML = snapshots.map((a) => renderAccount(a, view)).join("");
  const okCount = snapshots.filter((s) => s.status === "ok").length;
  statusEl.textContent = snapshots.length > 0 ? `${okCount} of ${snapshots.length} live` : "";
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
