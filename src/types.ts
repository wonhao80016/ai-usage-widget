// Mirrors the serde-serialized structs in src-tauri/src/provider/mod.rs,
// src-tauri/src/poller.rs, src-tauri/src/config.rs and src-tauri/src/sysmon.rs.
// Keep both sides in sync.

export type ProviderKind = "claude" | "codex";

export type DesktopMode = "topmost" | "wallpaper";

export type Layout = "vertical" | "horizontal";

export type AccountView = "meter" | "plot" | "gauge";

export type WindowKind = "five_hour" | "weekly" | { other: string };

export interface LimitWindow {
  kind: WindowKind;
  usedPercent: number;
  resetsAt: number | null;
  burnRatePctPerHour: number | null;
  exhaustEta: number | null;
}

export interface AccountLimits {
  plan: string | null;
  windows: LimitWindow[];
  fetchedAt: number;
  accountEmail: string | null;
  raw: unknown | null;
}

export interface Identity {
  accountId: string | null;
  email: string | null;
  plan: string | null;
}

export interface LocalUsage {
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheCreationTokens: number;
  todayTokens: number;
  totalTokens: number;
  computedAt: number | null;
}

export type SnapshotStatus = "ok" | "stale" | "error" | "pending";

export interface AccountSnapshot {
  id: string;
  provider: ProviderKind;
  label: string;
  color: string | null;
  status: SnapshotStatus;
  limits: AccountLimits | null;
  identity: Identity | null;
  local: LocalUsage | null;
  error: string | null;
  lastSuccessAt: number | null;
}

export interface Settings {
  pollIntervalSec: number;
  staleAfterSec: number;
  warnThresholds: number[];
  desktopMode: DesktopMode;
  toggleShortcut: string;
  settingsShortcut: string;
  debugRaw: boolean;
  layout: Layout;
  accountView: AccountView;
  widgetWidth: number;
  clickThrough: boolean;
  showAccountEmail: boolean;
  launchAtLogin: boolean;
  showSystemStats: boolean;
}

export interface MemoryUsage {
  usedBytes: number;
  totalBytes: number;
}

export interface DiskUsage {
  mount: string;
  freeBytes: number;
  totalBytes: number;
}

export interface ProcessUsage {
  name: string;
  instances: number;
  cpuPercent: number;
  memBytes: number;
}

export interface SystemStats {
  cpuPercent: number | null;
  memory: MemoryUsage | null;
  netRxBytesPerSec: number | null;
  netTxBytesPerSec: number | null;
  disk: DiskUsage | null;
  topProcesses: ProcessUsage[];
}
