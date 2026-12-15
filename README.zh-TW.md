# AI Usage Widget

<div align="center">

[![version](https://img.shields.io/github/package-json/v/wonhao80016/ai-usage-widget?label=version&color=007ec6)](package.json) ![platform](https://img.shields.io/badge/platform-Windows-999999) ![Tauri](https://img.shields.io/badge/Tauri-2-23a8f2) ![agents](https://img.shields.io/badge/agents-Claude%20Code%20%7C%20Codex-d97757) [![license](https://img.shields.io/badge/license-MIT-4c1)](LICENSE)

**在桌面上隨時看到 Claude 與 Codex 的額度還剩多少**

[English](README.md)

</div>

---

## 簡介

Claude Code 和 Codex 都用滾動視窗限制用量：一個 5 小時視窗，一個每週視窗。通常要等到做到一半被擋下來，才知道自己用到哪裡了。

AI Usage Widget 把答案放在桌面上：

- **所有額度一眼看到**：每個帳號、每個視窗的已用百分比與重置倒數。
- **看得出步調**：5 小時與每週視窗同時標出時間已經過了多少，能判斷自己是不是燒得比它回補得快。
- **撞牆前先提醒**：知道燃燒速度時，卡片會顯示照這個步調何時用完。
- **多個帳號放一起**：Claude 與 Codex 帳號可並排或堆疊，各有自己的顏色。
- **不擋路**：透明背景，可置頂或釘在其他視窗後面，也可開啟點擊穿透。

---

## 截圖

<div align="center">

<img src="docs/images/views.png" alt="三種帳號視圖：Meter 的分段光柱與系統監控、Pace plot 的用量對時間圖、Gauge 的指針與刻度" width="760">

<sub>三種帳號視圖，資料為虛構範例。預設是 Meter。</sub>

<br><br>

<img src="docs/images/horizontal.png" alt="並排版面：Claude 與 Codex 帳號左右排列，下方是系統監控" width="640">

<sub>並排版面。</sub>

</div>

---

## 功能

### 額度
- **額度視窗：** 每個帳號的 5 小時與每週視窗；供應商有回報時，也包含依模型區分的限額。每個視窗顯示已用百分比與距離重置的時間。
- **預測：** 知道燃燒速度時，帳號下方會出現像 `7d full in 1d 9h at this pace` 的一行。
- **本機用量：** 今天用掉的 token，讀自 CLI 自己的檔案。Claude 帳號另外顯示 cache 命中率。
- **通知：** 視窗跨過門檻時發出桌面通知（預設 75、90、100%）。視窗每次跨過比先前更高的門檻時通知一次；視窗重置，或用量降到所有門檻以下後，重新計算。
- **帳號狀態：** 輪詢失敗一段時間後，卡片會標為 Stale 並顯示錯誤。收到 HTTP 429 後會先退避再重試。

### 帳號視圖
在 **Settings → Account view** 選擇。

- **Meter**：每個視窗一條分段光柱。光柱在 75% 與 90% 變色，5 小時與每週視窗上有白色游標，標出視窗時間已過多少。光柱超過游標，代表燒得比時間快。每個視窗都有光柱。
- **Pace plot**：已用額度對視窗時間。對角虛線是均速，點在線上方代表超前。有預測時，另一條虛線畫出它的走向。
- **Gauge**：帶紅線區的刻度盤。指針給前兩個視窗中用量較高的那個，內圈弧線給另一個。

Pace plot 與 Gauge 只畫帳號的前兩個視窗，其餘視窗以文字列顯示。

### Widget
- **桌面模式：** 置頂，或釘在桌面上、位於其他視窗後面。
- **點擊穿透：** 讓滑鼠直接點到下方的東西。
- **版面：** 帳號堆疊或並排。寬度可設定，高度跟著內容。
- **系統監控：** CPU、記憶體、系統碟、網路速率，以及最吃資源的程式。可以關閉。
- **系統匣選單：** Show、Hide、Refresh now、Always on top、Click-through、Settings、Quit。左鍵點系統匣圖示會開啟設定。
- **全域快捷鍵：** `Ctrl+Alt+U` 顯示或隱藏 widget，`Ctrl+Alt+S` 開啟設定。兩者都能更改。
- **開機自啟：** 設定頁中的選項。

釘桌面模式與點擊穿透都會讓 widget 點不到。要切回來，用系統匣選單或設定快捷鍵。

---

## 需求

- Windows 11。WebView2 已內建。
- 同一台機器上已登入 Claude Code 或 Codex。Widget 讀取 CLI 已經存好的 access token。
- 從原始碼建置需要：
  - Node.js 20，或 22 以上
  - Rust 1.82 以上，搭配 MSVC toolchain
  - [Tauri v2 前置需求](https://v2.tauri.app/start/prerequisites/)

---

## 安裝

目前沒有預先建好的發行版，請自行建一次安裝檔：

```sh
npm install
npm run tauri build -- --bundles nsis
```

安裝檔會寫到 `src-tauri\target\release\bundle\nsis\`。它安裝給目前使用者，不需要系統管理員權限，位置是 `%LOCALAPPDATA%\AI Integrity Surface`。程式在開始選單與系統匣中的名稱是 **AI Integrity Surface**。

---

## 帳號

第一次啟動時，widget 會寫入 `%APPDATA%\dev.wonha.ai-integrity-surface\accounts.json`，內含兩個帳號：位於 `~/.claude` 的 Claude 與位於 `~/.codex` 的 Codex。

要新增或修改帳號，先結束 widget，編輯該檔案，再重新啟動。[`accounts.example.json`](accounts.example.json) 是三個帳號的範例。

| 鍵 | 必填 | 說明 |
|---|---|---|
| `id` | 是 | 帳號的唯一識別字。 |
| `provider` | 是 | `claude` 或 `codex`。 |
| `label` | 是 | 顯示在卡片上的名稱。 |
| `configDir` | 是 | 該帳號的 CLI 資料目錄。 |
| `color` | 否 | 帳號圓點與光柱使用的十六進位顏色。 |

**Token 過期時**，卡片會請你跑一次 CLI。Widget 不會自行刷新 OAuth token，因為那可能讓 CLI 被登出。執行一次 `claude` 或 `codex`，CLI 就會更新它。

---

## 設定

從 widget 上的設定按鈕、系統匣選單或 `Ctrl+Alt+S` 開啟設定。

<div align="center">

<img src="docs/images/settings.png" alt="設定視窗，包含 Polling、Widget、Startup、Accounts 四個區塊" width="360">

</div>

| 設定 | 預設 | 說明 |
|---|---|---|
| `pollIntervalSec` | `300` | 兩次用量查詢之間的秒數，10 到 86400。 |
| `staleAfterSec` | `900` | 多久沒有成功輪詢就把卡片標為 Stale，單位秒，不得小於輪詢間隔，上限 604800。 |
| `warnThresholds` | `[75, 90, 100]` | 觸發通知的百分比，每項 1 到 100。 |
| `debugRaw` | `false` | 在 snapshot 中保留原始 API 回應。 |
| `showAccountEmail` | `true` | 在每張卡片顯示帳號 email。 |
| `layout` | `vertical` | `vertical`（堆疊）或 `horizontal`（並排）。 |
| `accountView` | `meter` | `meter`、`plot` 或 `gauge`。 |
| `widgetWidth` | `340` | 寬度，單位像素，120 到 2000。 |
| `desktopMode` | `topmost` | `topmost`（置頂）或 `wallpaper`（釘在桌面）。 |
| `clickThrough` | `false` | 讓滑鼠穿透 widget。 |
| `showSystemStats` | `true` | 顯示系統監控。 |
| `toggleShortcut` | `ctrl+alt+u` | 顯示或隱藏 widget 的快捷鍵。 |
| `settingsShortcut` | `ctrl+alt+s` | 開啟設定的快捷鍵。 |
| `launchAtLogin` | `false` | 登入 Windows 時啟動 widget。 |

載入檔案時，值不合法的設定會退回預設值。

---

## 隱私與資料

- **網路：** 程式本身只發出下列兩種請求，沒有其他連線；沒有遙測，也不檢查更新。
  - Claude 帳號：`GET https://api.anthropic.com/api/oauth/usage`
  - Codex 帳號：`GET https://chatgpt.com/backend-api/wham/usage`

  兩者都帶上 CLI 存在你機器上的 access token。Codex 的請求另外帶上同一個檔案裡的帳號 ID。
- **Token：** 只讀取。Widget 不刷新、不複製、不寫入。
- **讀取的檔案：**
  - Claude：帳號目錄下的 `.credentials.json` 與 `stats-cache.json`，以及位於該目錄或其上一層的 `.claude.json`。
  - Codex：`auth.json`、編號最新的 `state_<N>.sqlite`，以及它指向的 session 紀錄檔。資料庫以唯讀開啟；SQLite 仍可能更新它的 `-shm` 附屬檔。
- **Widget 自己的程式寫入的檔案**，全部在 CLI 目錄之外：
  - `%APPDATA%\dev.wonha.ai-integrity-surface\` 下的 `accounts.json` 與 `notified.json`。
  - `%LOCALAPPDATA%\dev.wonha.ai-integrity-surface\logs\` 下的 log。請求失敗時，log 會記下 URL、幾個診斷用 header，以及回應的前 300 個字元。
  - **開機自啟**用的登錄值：一個在 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，關閉選項時移除；另一個在 `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run`，會保留。
- **WebView2** 會把自己的瀏覽器資料放在 `%LOCALAPPDATA%\dev.wonha.ai-integrity-surface\EBWebView`。

---

## 限制

- 兩個用量端點都是供應商內部使用的，不是有文件的 API，可能在沒有通知的情況下變更或限流。輪詢比預設更頻繁時，曾經觸發 HTTP 429。
- 只支援 Windows。釘桌面模式、系統監控與開機自啟都依賴 Win32 API；其他平台沒有建置或測試過。
- 釘桌面模式尚未在實機上完整驗證。Explorer 重新啟動後，widget 可能消失，需要重新開啟。
- 三種帳號視圖只在無頭瀏覽器中以範例資料檢查過，尚未在安裝版中確認各種顯示縮放比例。
- Claude 的 cache 命中率涵蓋所有已記錄的用量，不是只有今天。Codex 帳號不顯示 cache 命中率。
- Codex 的「tokens today」在讀不到 session 紀錄檔時可能偏高。
- 帳號只能透過編輯 `accounts.json` 變更。
- 以另一個資料目錄設定第二個 Claude 或 Codex 帳號，尚未測試過。

---

## 開發

| 指令 | 用途 |
|---|---|
| `npm run tauri dev` | 以熱重載執行 widget |
| `npm run typecheck` | 前端型別檢查 |
| `npx vite build` | 把前端打包到 `dist/` |
| 在 `src-tauri` 執行 `cargo test` | 執行 Rust 單元測試 |
| `npm run gen-icons` | 由 `src-tauri/icons/icon.svg` 重新產生圖示 |

- Dev build 與安裝版共用同一個 single-instance 鎖。執行 `npm run tauri dev` 前，先從系統匣結束安裝版，否則 dev build 會靜默結束。
- 新增供應商：在 `src-tauri/src/provider/` 下新增檔案並實作 `ProviderAdapter`，為 `ProviderKind` 加一個變體並在 `adapter_for()` 加上對應分支，再把同一個種類加進 `src/types.ts`。

### 開機自啟的運作方式
- 這個選項是 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的一個值，內容是目前執行檔加上引號的絕對路徑。開啟時也會在 `Explorer\StartupApproved\Run` 寫入一個值。
- 只有 release build 能變更它。Dev build 只讀取狀態並拒絕變更，因為兩種 build 共用同一個值名稱。
- 先前版本留下的無引號值，會在 release build 下次啟動且選項為開啟時，改寫成加引號的路徑。
- 開啟選項時若在寫入該值之後失敗，程式會嘗試刪除該值，選項維持關閉。
- 如果你在工作管理員的「啟動應用程式」停用該項目，下次啟動 widget 時選項會顯示為關閉。

設計建議書在 [`docs/proposal.md`](docs/proposal.md)，決策與未決事項在 [`docs/open-items.md`](docs/open-items.md)，兩者皆以繁體中文撰寫。

---

## 作者

Ryder - [@wonhao80016](https://github.com/wonhao80016)

---

## 授權

[MIT](LICENSE)
