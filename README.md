# AI Usage Widget

<div align="center">

[![version](https://img.shields.io/github/package-json/v/wonhao80016/ai-usage-widget?label=version&color=007ec6)](package.json) ![platform](https://img.shields.io/badge/platform-Windows-999999) ![Tauri](https://img.shields.io/badge/Tauri-2-23a8f2) ![agents](https://img.shields.io/badge/agents-Claude%20Code%20%7C%20Codex-d97757) [![license](https://img.shields.io/badge/license-MIT-4c1)](LICENSE)

**See how much of your Claude and Codex rate limits is left, from a widget on your desktop**

[繁體中文說明](README.zh-TW.md)

</div>

---

## Overview

Claude Code and Codex both cap usage in rolling windows: a 5-hour one and a weekly one. You usually find out where you stand when a limit stops you mid-task.

AI Usage Widget keeps the answer on your desktop:

- **Every limit at a glance** — used percentage and reset countdown for each window, for every account.
- **Pace, not just a number** — the 5-hour and weekly windows also show how much of their time has passed, so you can tell whether you are burning faster than they refill.
- **A warning before the wall** — when the burn rate is known, the card says when the window will be full at this pace.
- **Several accounts together** — Claude and Codex accounts side by side or stacked, each in its own color.
- **Stays out of the way** — transparent, always on top or pinned behind your windows, with optional click-through.

---

## Screenshot

<div align="center">

<img src="docs/images/views.png" alt="The widget in its three account views: Meter with segmented bars and the system monitor, Pace plot with usage against window time, and Gauge with a needle and tick scale" width="760">

<sub>The three account views, with fictional sample data. Meter is the default.</sub>

<br><br>

<img src="docs/images/horizontal.png" alt="The widget in the side-by-side layout, with Claude and Codex accounts next to each other above the system monitor" width="640">

<sub>Side-by-side layout.</sub>

</div>

---

## Features

### Limits
- **Limit windows:** the 5-hour and weekly windows of each account, plus model-scoped limits when the provider reports them. Each shows the used percentage and the time until it resets.
- **Projection:** when the burn rate is known, a line such as `7d full in 1d 9h at this pace` appears under the account.
- **Local usage:** tokens used today, read from the CLI's own files. Claude accounts also show a cache hit rate.
- **Notifications:** a desktop notification when a window crosses a threshold (75, 90, and 100 percent by default). A window notifies once each time it crosses a higher threshold than before. This starts over when the window resets or its usage drops below every threshold.
- **Account status:** a card is marked Stale when polling has failed for a while, and shows the error. After an HTTP 429 the widget backs off before trying again.

### Account views
Pick one in **Settings → Account view**.

- **Meter** — one segmented bar per window. The bar changes color at 75 and 90 percent, and on the 5-hour and weekly windows a white caret marks how much of the window's time has passed. A bar that runs past the caret is burning faster than time. Every window gets a bar.
- **Pace plot** — used quota against window time. The dashed diagonal is an even pace; a point above it is ahead of pace. When a projection exists, a dashed line shows where it leads.
- **Gauge** — a tick scale with a red zone. The needle shows the fuller of the first two windows and the inner arc shows the other.

Pace plot and Gauge draw the first two windows of an account; any further windows appear as text rows.

### Widget
- **Desktop modes:** always on top, or pinned to the desktop behind other windows.
- **Click-through:** let the mouse pass to whatever is underneath.
- **Layout:** accounts stacked or side by side. The width is a setting and the height follows the content.
- **System monitor:** CPU, memory, system disk, network rates, and the busiest processes. It can be turned off.
- **Tray menu:** Show, Hide, Refresh now, Always on top, Click-through, Settings, and Quit. Left-clicking the tray icon opens Settings.
- **Global shortcuts:** `Ctrl+Alt+U` shows or hides the widget and `Ctrl+Alt+S` opens Settings. Both can be changed.
- **Start with Windows:** an option in Settings.

Pinned mode and click-through both make the widget unclickable. To get back, use the tray menu or the Settings shortcut.

---

## Requirements

- Windows 11. WebView2 is built in.
- Claude Code or Codex signed in on the same machine. The widget reads the access token each CLI has already stored.
- To build from source:
  - Node.js 20, or 22 and later
  - Rust 1.82 or later with the MSVC toolchain
  - The [Tauri v2 prerequisites](https://v2.tauri.app/start/prerequisites/)

---

## Install

There are no prebuilt releases yet, so build the installer once:

```sh
npm install
npm run tauri build -- --bundles nsis
```

The installer is written to `src-tauri\target\release\bundle\nsis\`. It installs for the current user, without administrator rights, to `%LOCALAPPDATA%\AI Integrity Surface`. The app is named **AI Integrity Surface** in the Start menu and the tray.

---

## Accounts

On first start the widget writes `%APPDATA%\dev.wonha.ai-integrity-surface\accounts.json` with two accounts: Claude at `~/.claude` and Codex at `~/.codex`.

To add or change accounts, quit the widget, edit that file, and start it again. [`accounts.example.json`](accounts.example.json) shows a setup with three accounts.

| Key | Required | Description |
|---|---|---|
| `id` | Yes | Unique identifier for the account. |
| `provider` | Yes | `claude` or `codex`. |
| `label` | Yes | Name shown on the card. |
| `configDir` | Yes | The CLI's data directory for this account. |
| `color` | No | Hex color for the account's dot and bars. |

**When a token expires**, the card asks you to run the CLI once. The widget never refreshes OAuth tokens itself, because doing so could sign the CLI out. Run `claude` or `codex` and the CLI renews it.

---

## Settings

Open Settings from the settings button on the widget, the tray menu, or `Ctrl+Alt+S`.

<div align="center">

<img src="docs/images/settings.png" alt="The Settings window with Polling, Widget, Startup, and Accounts sections" width="360">

</div>

| Setting | Default | Description |
|---|---|---|
| `pollIntervalSec` | `300` | Seconds between usage requests, 10 to 86400. |
| `staleAfterSec` | `900` | Seconds without a successful poll before a card is marked Stale. Not less than the poll interval, up to 604800. |
| `warnThresholds` | `[75, 90, 100]` | Percentages that trigger a notification, each 1 to 100. |
| `debugRaw` | `false` | Keep the raw API responses in snapshots. |
| `showAccountEmail` | `true` | Show the account email on each card. |
| `layout` | `vertical` | `vertical` (stacked) or `horizontal` (side by side). |
| `accountView` | `meter` | `meter`, `plot`, or `gauge`. |
| `widgetWidth` | `340` | Width in pixels, 120 to 2000. |
| `desktopMode` | `topmost` | `topmost` (always on top) or `wallpaper` (pinned to the desktop). |
| `clickThrough` | `false` | Let the mouse pass through the widget. |
| `showSystemStats` | `true` | Show the system monitor. |
| `toggleShortcut` | `ctrl+alt+u` | Shortcut that shows or hides the widget. |
| `settingsShortcut` | `ctrl+alt+s` | Shortcut that opens Settings. |
| `launchAtLogin` | `false` | Start the widget when you sign in to Windows. |

A setting with an invalid value falls back to its default when the file is loaded.

---

## Privacy and data

- **Network:** the app's own code makes two kinds of request and no others. There is no telemetry and no update check.
  - `GET https://api.anthropic.com/api/oauth/usage` for Claude accounts
  - `GET https://chatgpt.com/backend-api/wham/usage` for Codex accounts

  Each sends the access token that the CLI stored on your machine. Codex requests also send the account ID from the same file.
- **Tokens:** read only. The widget does not refresh, copy, or write them.
- **Files it reads:**
  - Claude: `.credentials.json` and `stats-cache.json` in the account's directory, and `.claude.json` from that directory or its parent.
  - Codex: `auth.json`, the newest `state_<N>.sqlite`, and the session logs it points to. The database is opened read-only; SQLite may still update its `-shm` side file.
- **Files the widget's own code writes**, all outside the CLI directories:
  - `accounts.json` and `notified.json` under `%APPDATA%\dev.wonha.ai-integrity-surface\`.
  - Logs under `%LOCALAPPDATA%\dev.wonha.ai-integrity-surface\logs\`. When a request fails, the log records the URL, a few diagnostic headers, and the first 300 characters of the response.
  - Registry values for **Start with Windows**: one under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, removed when the option is turned off, and one under `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run`, which is left in place.
- **WebView2** keeps its own browser data under `%LOCALAPPDATA%\dev.wonha.ai-integrity-surface\EBWebView`.

---

## Limitations

- Both usage endpoints are internal to the providers, not documented APIs. They can change or be rate limited without notice. Polling faster than the default has triggered HTTP 429 responses.
- Windows only. Pinned mode, the system monitor, and Start with Windows rely on Win32 APIs; other platforms have not been built or tested.
- Pinned mode has not been fully verified on real hardware. The widget may disappear after Explorer restarts until it is reopened.
- The three account views have been checked against sample data in a headless browser, not yet across display scales in the installed app.
- The Claude cache hit rate covers all recorded usage, not just today. Codex accounts show no cache hit rate.
- Codex "tokens today" can read high when a session log cannot be read.
- Accounts can only be changed by editing `accounts.json`.
- A second Claude or Codex account through a separate data directory has not been tested.

---

## Development

| Command | Purpose |
|---|---|
| `npm run tauri dev` | Run the widget with hot reload |
| `npm run typecheck` | Type-check the frontend |
| `npx vite build` | Bundle the frontend into `dist/` |
| `cargo test` in `src-tauri` | Run the Rust unit tests |
| `npm run gen-icons` | Regenerate the icons from `src-tauri/icons/icon.svg` |

- The dev build and the installed app share one single-instance lock. Quit the installed app from the tray before running `npm run tauri dev`, or the dev build exits silently.
- To add a provider: implement `ProviderAdapter` in a new file under `src-tauri/src/provider/`, add a `ProviderKind` variant with its branch in `adapter_for()`, and add the same kind to `src/types.ts`.

### How Start with Windows works
- The option is one value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, holding the quoted absolute path of the running executable. Turning it on also writes a value under `Explorer\StartupApproved\Run`.
- Only a release build can change it. The dev build reads the state and refuses to change it, because both builds share the same value name.
- An unquoted value left by an earlier version is rewritten with quotes the next time a release build starts with the option on.
- If turning the option on fails after the value was written, the app tries to delete the value and the option stays off.
- If you disable the entry in Task Manager's Startup apps, the option shows as off the next time the widget starts.

The design proposal is in [`docs/proposal.md`](docs/proposal.md), and decisions and open questions are in [`docs/open-items.md`](docs/open-items.md), both written in Traditional Chinese.

---

## Author

Ryder - [@wonhao80016](https://github.com/wonhao80016)

---

## License

[MIT](LICENSE)
