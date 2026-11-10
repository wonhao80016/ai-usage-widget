import { invoke } from "@tauri-apps/api/core";
import type { DesktopMode, Layout, Settings } from "./types";

const form = document.getElementById("form") as HTMLFormElement;
const statusEl = document.getElementById("status") as HTMLElement;
const pathEl = document.getElementById("config-path") as HTMLElement;
const saveBtn = document.getElementById("btn-save") as HTMLButtonElement;
const closeBtn = document.getElementById("btn-close") as HTMLButtonElement;

function field<T extends HTMLElement>(name: string): T {
  return form.elements.namedItem(name) as unknown as T;
}

function fill(settings: Settings): void {
  field<HTMLInputElement>("pollIntervalSec").value = String(settings.pollIntervalSec);
  field<HTMLInputElement>("staleAfterSec").value = String(settings.staleAfterSec);
  field<HTMLInputElement>("warnThresholds").value = settings.warnThresholds.join(",");
  field<HTMLInputElement>("debugRaw").checked = settings.debugRaw;
  field<HTMLInputElement>("showAccountEmail").checked = settings.showAccountEmail;
  field<HTMLSelectElement>("layout").value = settings.layout;
  field<HTMLInputElement>("widgetWidth").value = String(settings.widgetWidth);
  field<HTMLSelectElement>("desktopMode").value = settings.desktopMode;
  field<HTMLInputElement>("clickThrough").checked = settings.clickThrough;
  field<HTMLInputElement>("toggleShortcut").value = settings.toggleShortcut;
  field<HTMLInputElement>("settingsShortcut").value = settings.settingsShortcut;
  field<HTMLInputElement>("launchAtLogin").checked = settings.launchAtLogin;
  field<HTMLInputElement>("showSystemStats").checked = settings.showSystemStats;
}

function collect(): Settings {
  const thresholds = field<HTMLInputElement>("warnThresholds")
    .value.split(",")
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
    .map((s) => Number(s));
  if (thresholds.some((n) => !Number.isInteger(n))) {
    throw new Error("thresholds must be whole numbers");
  }
  return {
    pollIntervalSec: Number(field<HTMLInputElement>("pollIntervalSec").value),
    staleAfterSec: Number(field<HTMLInputElement>("staleAfterSec").value),
    warnThresholds: thresholds,
    debugRaw: field<HTMLInputElement>("debugRaw").checked,
    showAccountEmail: field<HTMLInputElement>("showAccountEmail").checked,
    layout: field<HTMLSelectElement>("layout").value as Layout,
    widgetWidth: Number(field<HTMLInputElement>("widgetWidth").value),
    desktopMode: field<HTMLSelectElement>("desktopMode").value as DesktopMode,
    clickThrough: field<HTMLInputElement>("clickThrough").checked,
    toggleShortcut: field<HTMLInputElement>("toggleShortcut").value.trim(),
    settingsShortcut: field<HTMLInputElement>("settingsShortcut").value.trim(),
    launchAtLogin: field<HTMLInputElement>("launchAtLogin").checked,
    showSystemStats: field<HTMLInputElement>("showSystemStats").checked,
  };
}

function setStatus(text: string, isError = false): void {
  statusEl.textContent = text;
  statusEl.classList.toggle("error", isError);
}

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  saveBtn.disabled = true;
  try {
    const settings = collect();
    await invoke("update_settings", { settings });
    setStatus("Saved");
  } catch (e) {
    setStatus(String(e), true);
  } finally {
    saveBtn.disabled = false;
  }
});

closeBtn.addEventListener("click", () => {
  void invoke("close_settings");
});

async function load(): Promise<void> {
  try {
    fill(await invoke<Settings>("get_settings"));
    pathEl.textContent = await invoke<string>("get_config_path");
  } catch (e) {
    setStatus(String(e), true);
  }
}

window.addEventListener("focus", () => {
  void load();
});

void load();
