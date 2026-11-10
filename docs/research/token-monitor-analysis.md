# token-monitor 專案盤點（Javis603/token-monitor）

> 調查日期：2026-09-15。調查方式：GitHub API（`git/trees` 遞迴列出全部檔案）＋
> `raw.githubusercontent.com` 讀取原始碼＋ WebFetch 讀取 issues 頁面。
> 倉庫預設分支：`main`。

## 結論先行

- 這是一個**成熟的 Electron 桌面 app**（非 CLI、非純網頁），MIT 授權，支援 Windows 10+／macOS 12+／Linux x64，主要語言 JavaScript（CommonJS，Node ≥22.15），核心賣點是「一個儀表板監控 36+ 種 AI coding tool（含 Claude Code、Codex）的 token 用量與帳號限額，並支援多機即時同步」。
- **關鍵事實**：token-monitor 自己不解析 session 檔案算 token 數——它把這件事整個外包給獨立套件 `tokscale`（以子行程呼叫其 CLI／原生二進位並解析 JSON 輸出，見 `src/shared/collector.js`）；token-monitor 自己寫的程式碼只負責「AI Tool Limits」（5h/週窗口等官方限額），直接呼叫 Claude／Codex 的官方（非公開）OAuth API。
- **對我們的參考價值**：多帳號機制（尤其 Codex 的「免重新登入切換帳號」）與 Limits 抓取的官方端點是這個專案最值得抄的部分（見下方程式碼證據）；UI／打包／36 種供應商的廣度則超出使用者「Claude + Codex 透明桌面儀表板」的需求範圍，抄的必要性低。

---

## 技術棧

| 項目 | 內容 | 出處 |
|---|---|---|
| 語言 | JavaScript（CommonJS），部分原生模組用 Swift（macOS Widget） | `package.json`；`native/macos/TokenMonitorWidget/*.swift` |
| 桌面框架 | Electron 43.4.0（`electron-builder` 26.15.3 打包） | `package.json` devDependencies |
| Node 版本要求 | `>=22.15.0` | `package.json` engines |
| 打包目標 | macOS `.dmg`/`.zip`（含 arm64／x64，簽章與公證）、Windows `.exe`（nsis 安裝檔 + portable，SignPath 簽章）、Linux `.AppImage` | `package.json` `build.mac/win/linux`；`docs/code-signing.md` |
| 屬性 | 桌面 app（系統匣／選單列常駐 widget），另有獨立的 headless agent（`src/agent/agent.js`）、Node hub（`src/hub/server.js`）、Cloudflare Worker hub（`worker/`），以及一個靜態行銷網站（`site/`，與 app 本體無關） | `package.json` scripts（`hub`/`agent`/`widget`）；README「Multi-device sync」節 |
| 關鍵依賴 | `tokscale`（log 解析與 token 計算核心）、`electron-updater`（自動更新）、`chokidar`（檔案監看）、`undici`（HTTP）、`koffi`（原生 FFI）、`@xhayper/discord-rpc`（Discord RPC） | `package.json` dependencies |
| Windows 支援 | 支援，README 明列 徽章 `Windows 10+`，NSIS 安裝檔＋portable exe，走 SignPath 簽章 | README 第 16、177 行；`docs/code-signing.md` |
| License | MIT | `LICENSE`；`package.json.license` |

---

## 架構／檔案結構

頂層目錄（GitHub tree，`main` 分支）：

| 目錄 | 職責 |
|---|---|
| `src/electron/` | Electron 主行程（`main.js`）與 renderer（`dashboard.js`／`app.js`／各種 UI 模組，如 tray、視窗行為、Windows 專屬的 glass/backdrop 效果）；`providers/` 子目錄放需要 Electron 環境（IPC、原生 fetch）的供應商邏輯（`antigravity/oauthLogin.js`、`claude/webFetch.js`、`codex/resetForecast.js`、`workbuddy/localAuth.js`） |
| `src/shared/` | 平台無關的核心邏輯：`collector.js`（呼叫 tokscale 並彙整用量）、`usage.js`（用量資料模型）、`credentialStore.js`（本地加密憑證儲存）、`limits/`（`core.js`／`collector.js`／`burnRate.js`／`retryPolicy.js`／`resetBoundary.js`，即「AI Tool Limits」子系統）、`providers/<name>/`（每個供應商一個目錄，各自的 `limits.js`／`auth.js`／`paths.js` 等） |
| `src/shared/providers/` | 30+ 個供應商子目錄，每個對應 README 支援表的一列（`claude/`、`codex/`、`antigravity/`、`cursor/`、`copilot/`、`deepseek/`、`droid/`、`dsh/`、`grok/`、`kimi/`、`kiro/`、`mimo/`、`minimax/`、`ollama/`、`opencode/`、`openrouter/`、`qoder/`、`qodercn/`、`reasonix/`、`thirdparty/`、`trae/`、`volcengine/`、`workbuddy/`、`zai/`、`zaiteam/`、`zed/`、`alibaba/`、`commandcode/`、`factory/`、`hermes/`） |
| `src/hub/server.js` | 獨立 Node 版同步 hub（Server-Sent Events 推播） |
| `src/agent/` | headless 收集 agent（`agent.js`／`runtime.js`），給沒有 widget UI 的機器用 |
| `worker/` | Cloudflare Worker 版 hub（跨網路同步，含 iOS widget 端點），有自己的 `package.json`／`wrangler.toml` |
| `native/macos/` | macOS 14+ 原生 Widget（Swift／WidgetKit），獨立 Xcode 專案，README 標為「實驗性、原始碼限定預覽」 |
| `site/` | 專案行銷網站（靜態頁面＋建置腳本），與桌面 app 執行邏輯無關 |
| `scripts/` | 打包／簽章／版本管理／vendor tokscale 等建置腳本 |
| `docs/` | `API.md`（hub HTTP API）、`configuration.md`（設定參考）、`export.md`、`privacy.md`、`code-signing.md`、`providers/*.md`（個別供應商的資料來源說明） |
| `tests/` | Node 內建 `node:test`，依 `electron/`／`shared/`／`hub/`／`worker/`／`scripts/` 分類，檔案數量龐大（多帳號、UI 呈現、供應商邏輯都有對應測試） |

（完整檔案清單共 956 個節點，來自 `GET https://api.github.com/repos/Javis603/token-monitor/git/trees/main?recursive=1`；上表為依職責歸納後的摘要，未逐檔列出。）

---

## 資料來源（最重要的一節）

token-monitor「怎麼知道使用者用了多少 token」分成**兩條完全不同的路徑**，程式碼證據如下：

### 路徑 1：Token 用量本身 —— 外包給 `tokscale`

token-monitor **不自己解析** `~/.claude/projects/*.jsonl` 等 session 檔案。它把 `tokscale`（`junhoyeo/tokscale`，README 特別在 Acknowledgments 致謝：「for log parsing and token accounting」）當子行程執行，解析其 JSON 輸出：

```js
// src/shared/collector.js:97
const TOKSCALE_BIN_JS = toUnpackedPath(require.resolve('tokscale/bin.js'));
```

```js
// src/shared/collector.js:173-175
const command = useDirect
    ? { bin: resolved.path, prefixArgs: [], env }
    : { bin: process.execPath, prefixArgs: [TOKSCALE_BIN_JS], env: { ...env, ELECTRON_RUN_AS_NODE: '1' } };
```

`spawnTokscaleJson()`（`src/shared/collector.js:194` 起）用 `child_process.spawn` 執行這個二進位／腳本，收集 stdout 後 `JSON.parse`。README 的供應商支援表（第 35–72 行）逐一列出 tokscale 實際讀取的本地路徑，例如：

- Claude Code：`~/.claude/projects/`、`~/.claude/transcripts/`
- Codex：`~/.codex/`（`sessions/`、`archived_sessions/`）

所以 Claude／Codex 的**逐 token 計數**（含 cache hit/miss、per-session、per-model breakdown）實際上是 tokscale 的職責；token-monitor 自己的程式碼只是呼叫者＋UI 呈現層。

### 路徑 2：「AI Tool Limits」（5h/週窗口） —— token-monitor 自己直接呼叫官方 OAuth API

這部分是 token-monitor 自己寫的，且會員/使用官方 CLI 用的同一個非公開 OAuth 端點：

**Claude**（`src/shared/providers/claude/limits.js`）：

```js
// src/shared/providers/claude/limits.js:32-35
const CLAUDE_USAGE_URL = 'https://api.anthropic.com/api/oauth/usage';
const CLAUDE_PROFILE_URL = 'https://api.anthropic.com/api/oauth/profile';
const CLAUDE_WEB_BASE_URL = 'https://claude.ai';
const CLAUDE_OAUTH_TOKEN_URL = 'https://console.anthropic.com/v1/oauth/token';
```

```js
// src/shared/providers/claude/limits.js:611-617
function callClaudeUsage(accessToken, deps = {}) {
  return fetchJson(CLAUDE_USAGE_URL, {
    accept: 'application/json',
    authorization: `Bearer ${accessToken}`,
    'anthropic-beta': 'oauth-2025-04-20',
    'user-agent': TOKEN_MONITOR_USER_AGENT
  }, deps);
```

存取憑證讀自 Claude Code CLI 自己寫入的本地檔（不是另外登入）：

```js
// src/shared/providers/claude/limits.js:99-100 (claudeCredentialPath)
const base = env.CLAUDE_CONFIG_DIR || path.join(os.homedir(), '.claude');
return path.join(base, '.credentials.json');
```

（也支援 macOS Keychain 服務名 `Claude Code-credentials`、`CLAUDE_CODE_OAUTH_TOKEN` 環境變數、WSL 路徑；token 過期時用 `CLAUDE_OAUTH_TOKEN_URL` 換發新的 access token。）

**Codex**（`src/shared/providers/codex/limits.js`、`workspaces.js`）：

```js
// src/shared/providers/codex/limits.js:36-40
const CODEX_CHATGPT_BASE_URL = 'https://chatgpt.com/backend-api';
const CODEX_BACKEND_PATHS = Object.freeze({
  chatgpt: Object.freeze({
    usage: '/wham/usage',
    resetCredits: '/wham/rate-limit-reset-credits'
  }),
```

```js
// src/shared/providers/codex/workspaces.js:6
const CODEX_WORKSPACES_URL = 'https://chatgpt.com/backend-api/accounts';
```

憑證讀自 Codex CLI 自己的 `~/.codex/auth.json`：

```js
// src/shared/providers/codex/systemSwitch.js:10-13
function liveCodexAuthPath(env = process.env, homeDir = os.homedir()) {
  const codexHome = String(env?.CODEX_HOME || '').trim();
  return path.join(codexHome || path.join(homeDir, '.codex'), 'auth.json');
}
```

**結論**：token-monitor 沒有自建帳號系統，完全寄生在 Claude Code／Codex CLI 官方寫在磁碟上的 OAuth 憑證檔上，直接打官方（非公開）API 取得限額資料；「用了多少 token」則交給外部套件 tokscale 解析本地 session 檔案，不經任何官方 usage API。

---

## 多帳號支援（程式碼證據）

**結論：支援多帳號，且 Codex 額外支援「一鍵切換本機生效帳號、免重新登入」。**

- README 明文：「**Multiple accounts & Codex switching** — track several accounts per provider, each with its own limits; a tracked Codex account can be switched as the active local account in one click, without re-authenticating」（README 第 136 行）。
- `docs/configuration.md` 設定表也寫「multiple accounts per provider (including switching the active local Codex account)」（`docs/configuration.md` 第 23 行）。
- `limits-view.png` 的圖說（README 第 100 行）：「Multiple accounts side by side, one-click switch of the active Codex account」——這張截圖展示的正是**同畫面並排多個帳號的限額條，以及切換目前生效 Codex 帳號的按鈕**。

程式碼層級的切換機制（`src/shared/providers/codex/systemSwitch.js`）：把選定帳號的 `auth.json` 內容原子寫回 `~/.codex/auth.json`，讓本機 Codex CLI 直接讀到「新」帳號，不必重新走 OAuth：

```js
// src/shared/providers/codex/systemSwitch.js:42-52
function codexAuthMaterialForWorkspace(material, workspaceId) {
  const selectedWorkspaceId = normalizeWorkspaceId(workspaceId);
  if (!selectedWorkspaceId) return material;
  const auth = authWithSelectedCodexWorkspace(material?.auth, selectedWorkspaceId);
  return {
    ...material,
    auth,
    data: `${JSON.stringify(auth, null, 2)}\n`,
    identity: codexAuthIdentity(auth)
  };
}
```

帳號辨識與去重邏輯集中在 `src/electron/renderer/accountIdentity.js`：以 email／`accountKey`／`workspaceAccountId` 當穩定 key，兩個帳號 email 相同時用 workspace 名稱或雜湊後的短指紋（`accountStableFingerprint`）消歧，UI 顯示時可選擇遮蔽 email（`maskEmailAddress`，`j***s@example.com` 形式）。多帳號在多台裝置同步時彙整的邏輯在 `localDeviceLimitsProviders`/`localLiveCodexProvider`（同檔 172-185 行）。

對應的測試檔也佐證此為既有功能（未逐一讀取內容，僅列路徑作旁證）：`tests/electron/limitAccountSwitchStyle.test.js`、`tests/electron/limitAccountTitles.test.js`、`tests/electron/codexLoginFlow.test.js`、`tests/electron/codexResetForecast.test.js`。

**注意**：「切換本機生效帳號」的一鍵免登入功能**目前只證實 Codex 有**（`systemSwitch.js`／`workspaces.js` 只在 `providers/codex/` 目錄下）。Claude 等其他供應商雖能「track several accounts」（並排顯示限額），但沒有找到同等的「改寫本機憑證檔切換生效帳號」程式碼——`src/shared/providers/claude/` 目錄下沒有對應的 systemSwitch 檔案；查過 `src/shared/providers/claude/*.js`（`limits.js`、`paths.js`、`sessionMetadata.js`）與 `src/shared/credentialStore.js`，均未找到 Claude 版本的帳號切換函式。

---

## 完整功能清單（逐條附出處）

### 用量追蹤
- 即時 token 追蹤，涵蓋 Claude Code、Codex、Cursor、GitHub Copilot、Antigravity、OpenCode 等 36+ 工具，數秒內更新 UI —— README「Tracking usage」第 125 行；供應商總表 README 第 35–72 行
- 即時 token 速率讀數（`tok/s` 或 `tok/min`） —— README 第 126 行；`src/shared/tokenRatePresentation` 對應渲染模組 `src/electron/renderer/tokenRatePresentation.js`
- 單一 session 明細（展開到每則回覆的 token 拆分與使用的工具） —— README 第 127 行；`src/shared/sessionDetail.js`、`src/electron/renderer/sessionDetail.js`
- Cache hit 統計（input token 的 cache hit/miss、output token、命中率） —— README 第 128 行
- 成本與幣別（USD/TWD/HKD/CNY，每日自動匯率，可手動覆寫） —— README 第 129 行；`src/shared/exchangeRates.js`、`src/shared/currency.js`
- 自訂掃描路徑（session 資料夾在預設位置以外時可指定） —— README 第 130 行；`src/shared/customScanPaths.js`
- WSL 用量偵測與合併（約每 5 分鐘） —— README 第 131 行；`src/shared/wslUsage.js`

### 限額、趨勢與匯出
- AI Tool Limits 偵測：session／daily／weekly／billing／credits 窗口，涵蓋 Claude Code、Codex、Cursor、OpenRouter、第三方 API、GLM、Kimi 等 24+ 供應商 —— README 第 135 行；`src/shared/limits/core.js`、各 `src/shared/providers/*/limits.js`
- **多帳號＋Codex 切換**（見上節） —— README 第 136 行；`src/shared/providers/codex/systemSwitch.js`
- Codex reset forecast（第三方推估重置時間、Regular/Banked 類型、上次重置時間） —— README 第 137 行；`src/electron/providers/codex/resetForecast.js`
- 保留已刪除 session 的用量（本地歸檔 daily tool/model 用量，即使原始檔被清除） —— README 第 138 行；`src/shared/sessionUsageArchive.js`、`src/shared/dailyHistoryArchive.js`、`src/shared/clientUsageArchive.js`
- 用量趨勢與 Dashboard（年度熱力圖、連續天數、依 tool/model 堆疊的長條圖與 K 線圖） —— README 第 139 行；`src/electron/renderer/usageCharts.js`
- 固定用量區間切換（本週／近 7 天／近 30 天，及原生 day/month/total） —— README 第 140 行；`src/electron/renderer/fixedPeriodRanges.js`、`src/shared/fixedPeriodHistory`同義模組 `src/electron/fixedPeriodHistory.js`
- 選用 Status 頁（Claude、OpenAI、Cursor、DeepSeek 官方狀態頁，手動或定期重新檢查） —— README 第 141 行；`src/electron/renderer/wslStatusPresentation.js`（同類）＋ README「Optional Status view」
- 資料匯出（CSV + JSON，手動或自動寫入資料夾） —— README 第 142 行；`docs/export.md`、`src/shared/exporter.js`
- 訂閱紀錄（手動輸入每個帳號實際付費，tooltip 顯示價格、下次續約/到期日、已訂閱時長、當月用量相當於方案倍數） —— README 第 143 行；`src/shared/subscriptionDisplay.js`

### 多裝置與部署
- 即時多裝置同步（Server-Sent Events，數秒內推播） —— README 第 147 行；`src/electron/syncConnection.js`、`src/hub/server.js`
- Local-first（單機使用不需伺服器） —— README 第 148 行
- 自架同步後端三選一：widget 內建 hub／Node CLI hub／Cloudflare Worker —— README 第 149、190–219 行；`src/hub/server.js`、`worker/`
- iOS widget 支援（經 Worker hub，搭配 Widgy／Scriptable） —— README 第 150 行；`worker/README.md`
- Privacy-first（prompt／回覆／原始碼留在本機） —— README 第 151 行；`docs/privacy.md`

### 介面與呈現
- 依 tool/device/model/session/project/帳號限額分組的 Breakdown 視圖 —— README 第 155 行
- macOS 選單列／Windows 系統匣 popover（可顯示成本、token 或最接近用完的限額百分比） —— README 第 156 行；`src/electron/tray.js`、`src/electron/renderer/trayComposer.js`
- Floating Bubble 模式（可拖曳的迷你視窗，hover/click 預覽） —— README 第 157 行；`src/electron/floatingBubble.js`
- 選單列版面自訂（內建預設或自組，可拖曳排序各元件：工具圖示、配額條、百分比、重置時間、成本、即時速率、自訂文字） —— README 第 158 行；`src/electron/renderer/trayBars.js`
- 外觀設定（主題切換含淺色模式、各供應商配色、玻璃透明度/模糊、透明視窗模式、自訂字型） —— README 第 159 行；`src/electron/renderer/themePresets.js`、`src/electron/renderer/windowsGlass.js`、`src/electron/windowsBackdrop.js`（**這是使用者要做的「桌面透明背景」的直接參考點**）
- 實驗性 macOS 原生 Widget（macOS 14+，Small/Medium/Large 尺寸） —— README 第 160 行；`native/macos/TokenMonitorWidget/`
- 可自訂工具清單（隱藏/釘選/排序，不影響追蹤內容） —— README 第 161 行
- 可錄製的全域快捷鍵（顯示/隱藏視窗） —— README 第 162 行；`src/electron/windowShortcut.js`
- Discord Rich Presence（選用，廣播今日 token/成本/主要工具） —— README 第 163 行；`src/electron/discordRpc.js`

---

## 已知限制與坑（GitHub Issues，第 1–2 頁，`state=open` 與 `closed` 混合，依 WebFetch 讀取頁面實況）

反覆出現的問題類型：

1. **依賴 tokscale／各工具本地 log 格式，格式一改就統計歸零或偏低**（最常見的一類）：
   - #678「DeepSeek Harness 的用量一直是 0（內置 tokscale 只認舊的會話文件名）」
   - #669「DSH usage stops updating after DeepSeek Harness 0.1.5 — session logs are now session.v3.jsonl.zstd」
   - #671「DSH更新后本月总量偏少」
   - #660「[Bug] DSH CLI 三層目錄結構導致 token 用量掃描失敗（Windows）」
   - #597「[Bug] Codex Token 用量統計明顯偏低」
   - #599「從今天開始只記錄Codex用量，其他agent和模型無論用了多少都沒有統計」
2. **效能問題（本機歷史歸檔檔案變大後拖垮主行程）**：
   - #691「[性能][Windows] session-usage-archive.json 膨脹後，collector 每 40s 全量讀寫 36MB JSON 導致主行程持續高 CPU、UI 卡頓」
3. **多帳號／多裝置彙總的邊界情況**：
   - #698「希望 Cursor 用量也能按設備顯示（多設備 Hub 目前會把同一帳號加總）」
4. **Windows 特有問題**：
   - #601「[Windows] After boot GUI stays empty until manual refresh — first auto full scan never completes」
   - #594「fix(windows): Cursor health checks %APPDATA% while tokscale writes ~/.config/tokscale/cursor-cache」
   - #660（見上，Windows 路徑問題）
5. **各供應商 API/認證細節不穩定**：
   - #697「Kimi: web token (kimi-auth cookie) expires after ~15 min with no refresh」
   - #696「Kimi: API-key path only shows 5-hour window — monthly pool under `usages` 從未被解析」

連結格式：`https://github.com/Javis603/token-monitor/issues/<編號>`（如 `https://github.com/Javis603/token-monitor/issues/691`）。

---

## License

MIT（`LICENSE`，Copyright (c) 2026 Javis；`package.json.license` 亦標 `MIT`）。**可參考／改寫其程式碼**，但引用大段原始碼時應保留版權聲明（MIT 條款要求），且 token-monitor 本身也在 README Acknowledgments 中致謝其依賴的 `tokscale`（log 解析）與 `CodexBar`（AI Tool Limits 研究來源）——若抄用 Limits 端點邏輯，這兩個上游專案的授權條款也值得一併確認（本次未展開查證，超出本次任務範圍）。

---

## 查不到 / 未查證的項目

- 未讀取每個供應商 `limits.js` 的完整內容（Claude 1829 行、Codex 1443 行），僅針對「資料來源」「多帳號」用途做了 grep 定點查證；其餘 34 個供應商目錄的細節未逐一展開，只依 README 支援表帶過。
- 未驗證 `tokscale`（`junhoyeo/tokscale`）本身的原始碼——它是 npm 依賴而非本倉庫內容，超出本次任務範圍（任務只要求盤點 token-monitor 本身）。
- 倉庫 star 數／基本 metadata（`GET /repos/Javis603/token-monitor`）多次請求皆回傳 `504 Gateway Time-out`（環境網路問題，非倉庫不存在），未取得；不影響本報告任何結論。
- Issues 僅讀取了 WebFetch 摘要（第 1、2 頁，各 12 條，含開放與已關閉），未用 GitHub API 交叉核對總數或標籤統計，因為 `api.github.com/repos/.../issues` 端點同樣持續 504。
- `tokscale`／`CodexBar` 的授權條款細節未查證（見上「License」節）。
