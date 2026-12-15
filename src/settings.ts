import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AccountView, DesktopMode, Layout, Settings } from "./types";

const form = document.getElementById("form") as HTMLFormElement;
const statusEl = document.getElementById("status") as HTMLElement;
const pathEl = document.getElementById("config-path") as HTMLElement;
const saveBtn = document.getElementById("btn-save") as HTMLButtonElement;
const closeBtn = document.getElementById("btn-close") as HTMLButtonElement;

type Key = keyof Settings;

interface Codec<V> {
  read(): V;
  write(value: V): void;
}

function field<T extends HTMLElement>(name: Key): T {
  return form.elements.namedItem(name) as unknown as T;
}

function wholeNumber(name: Key, label: string): number {
  const raw = field<HTMLInputElement>(name).value.trim();
  const value = Number(raw);
  if (raw === "" || !Number.isSafeInteger(value) || value < 0) {
    throw new Error(`${label} must be a whole number`);
  }
  return value;
}

function parseThresholds(): number[] {
  const parts = field<HTMLInputElement>("warnThresholds")
    .value.split(",")
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
  return parts.map((part) => {
    const value = Number(part);
    if (!Number.isInteger(value) || value < 1 || value > 100) {
      throw new Error(`Warn threshold "${part}" must be a whole number from 1 to 100`);
    }
    return value;
  });
}

function numberField(name: Key, label: string): Codec<number> {
  return {
    read: () => wholeNumber(name, label),
    write: (value) => {
      field<HTMLInputElement>(name).value = String(value);
    },
  };
}

function checkbox(name: Key): Codec<boolean> {
  return {
    read: () => field<HTMLInputElement>(name).checked,
    write: (value) => {
      field<HTMLInputElement>(name).checked = value;
    },
  };
}

function text(name: Key): Codec<string> {
  return {
    read: () => field<HTMLInputElement>(name).value.trim(),
    write: (value) => {
      field<HTMLInputElement>(name).value = value;
    },
  };
}

function choice<T extends string>(name: Key): Codec<T> {
  return {
    read: () => field<HTMLSelectElement>(name).value as T,
    write: (value) => {
      field<HTMLSelectElement>(name).value = value;
    },
  };
}

const codecs: { [K in Key]: Codec<Settings[K]> } = {
  pollIntervalSec: numberField("pollIntervalSec", "Poll interval"),
  staleAfterSec: numberField("staleAfterSec", "Stale after"),
  warnThresholds: {
    read: parseThresholds,
    write: (value) => {
      field<HTMLInputElement>("warnThresholds").value = value.join(",");
    },
  },
  debugRaw: checkbox("debugRaw"),
  showAccountEmail: checkbox("showAccountEmail"),
  layout: choice<Layout>("layout"),
  accountView: choice<AccountView>("accountView"),
  widgetWidth: numberField("widgetWidth", "Width"),
  desktopMode: choice<DesktopMode>("desktopMode"),
  clickThrough: checkbox("clickThrough"),
  toggleShortcut: text("toggleShortcut"),
  settingsShortcut: text("settingsShortcut"),
  launchAtLogin: checkbox("launchAtLogin"),
  showSystemStats: checkbox("showSystemStats"),
};

const KEYS = Object.keys(codecs) as Key[];

// Edit counter per field the user changed since it was last saved or reset.
// Untouched fields always mirror the backend, so a save never reverts changes
// made elsewhere (for example the tray's mode and click-through toggles).
const edits = new Map<Key, number>();

function isKey(name: string): name is Key {
  return Object.prototype.hasOwnProperty.call(codecs, name);
}

function writeField<K extends Key>(key: K, settings: Settings): void {
  codecs[key].write(settings[key]);
}

function readField<K extends Key>(key: K, into: Settings): void {
  into[key] = codecs[key].read();
}

function showLatest(settings: Settings): void {
  for (const key of KEYS) {
    if (!edits.has(key)) writeField(key, settings);
  }
}

function markEdited(event: Event): void {
  const name = (event.target as HTMLInputElement | HTMLSelectElement | null)?.name;
  if (name && isKey(name)) edits.set(name, (edits.get(name) ?? 0) + 1);
}

function setStatus(text: string, isError = false): void {
  statusEl.textContent = text;
  statusEl.classList.toggle("error", isError);
}

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  saveBtn.disabled = true;
  try {
    const saving = new Map(edits);
    const settings = { ...(await invoke<Settings>("get_settings")) };
    for (const key of saving.keys()) readField(key, settings);
    await invoke("update_settings", { settings });
    for (const [key, version] of saving) {
      if (edits.get(key) === version) edits.delete(key);
    }
    showLatest(settings);
    setStatus("Saved");
  } catch (e) {
    setStatus(String(e), true);
  } finally {
    saveBtn.disabled = false;
  }
});

form.addEventListener("input", markEdited);
form.addEventListener("change", markEdited);

closeBtn.addEventListener("click", () => {
  void invoke("close_settings");
});

async function load(): Promise<void> {
  try {
    showLatest(await invoke<Settings>("get_settings"));
    pathEl.textContent = await invoke<string>("get_config_path");
  } catch (e) {
    setStatus(String(e), true);
  }
}

void listen<Settings>("settings-updated", (event) => {
  showLatest(event.payload);
});

// Sent by the backend each time the hidden window is shown again.
void listen("settings-opened", () => {
  edits.clear();
  setStatus("");
  void load();
});

window.addEventListener("focus", () => {
  void load();
});

void load();
