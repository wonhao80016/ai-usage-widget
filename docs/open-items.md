# 未定案與未驗證項目（open-items.md）

日期：2026-09-15
用途：骨架（模板）已依 `proposal.md` 第 8 節 MVP 範圍建立，但以下項目在建立當下
無法決定或無法驗證。每一項標明：程式碼中的佔位位置、目前的暫行做法、以及
「拿到什麼證據就能定案」。定案後請更新本檔並移除程式碼中的佔位。

狀態標記：🔴 阻擋主線 / 🟡 不阻擋但影響正確性 / 🟢 可延後

---

## O1 ✅ 已解決（2026-09-15）：Rust 工具鏈

- 使用者安裝 rustup 後 `cargo 1.98.1`；`cargo check` 於 2026-09-15 通過，零 error 零 warning，
  `npm run tauri dev` 可啟動並顯示 Claude 額度。

## O2 ✅ 已解決（2026-09-15）：Claude usage 端點回應格式

- 實際回應與假設一致：`five_hour` / `seven_day` 各帶 `utilization`（浮點百分比）與
  `resets_at`（RFC3339，含微秒與 `+00:00`）。另有 `limits[]` 陣列，每項 `kind`
  （`session` / `weekly_all` / `weekly_scoped`）、`group`、`percent`、`resets_at`、
  `scope.model.display_name`（模型範圍限額，例如 Fable 43%）、`is_active`。
  其餘欄位（`extra_usage`、`spend`、多個代號鍵）目前不用。
- 解析器已加入 `limits[]` 中有 `scope` 的項目，以 `Other("7d Fable")` 顯示。
- 真實回應已固定為單元測試：`claude.rs` 的 `tests::parses_live_response_shape`。

## O3 ✅ 已定案（2026-09-15）：不自行刷新 Claude token

- **決定**：儀表板永遠不呼叫刷新端點。`ProviderAdapter` 已移除 `refresh_credentials`；
  `poller.rs` 在 `is_expired` 為真時直接回 `TokenExpired`，畫面顯示
  「run the CLI once so it refreshes its credentials」；每次輪詢重讀憑證檔，CLI 刷新後自然接上。
- **理由**（`research/oauth-refresh.md`）：refresh token 很可能輪替（第三方實作有「tokens were rotated」的
  處理）。儀表板若自行刷新，不寫回會讓 CLI 手上的 refresh token 失效，寫回則與 CLI 產生競態且可能寫壞格式。
  唯讀監控不值得冒登出風險。token-monitor 在 macOS 也是改叫 `claude /status` 讓 CLI 自己刷新。
- **附帶**：`.credentials.json` 的 `expiresAt` 是**毫秒**（token-monitor 的寫入實作
  `nowMs + lifetimeSec * 1000`，`research/oauth-refresh.md:123`）。`Credentials::is_expired`
  維持「大於 10^12 視為毫秒」的啟發式，對此格式判斷正確。
- **重新開啟條件**：Anthropic 公開 rotation policy，或使用者接受「儀表板寫回憑證檔」的風險。

## O4 ✅ 已解決（2026-09-15）：Codex usage 端點的 headers 與回應格式

- Headers：`Authorization: Bearer` ＋ `chatgpt-account-id` 實測可用（HTTP 200）。
- 回應形狀與原假設**不同**：方案層限額在 `rate_limit.primary_window` / `secondary_window`，
  各帶 `used_percent`（整數）、`limit_window_seconds`、`reset_after_seconds`、`reset_at`
  （epoch 秒）。Pro 方案實測只有 primary（604800 秒＝每週），secondary 為 null。
  另有 `additional_rate_limits[]`，每項 `limit_name`（模型名）＋同結構的 `rate_limit`。
  `plan_type`、`email`、`account_id` 在 top-level。
- 解析器已改為讀 `rate_limit` 與 `additional_rate_limits[]`，視窗種類由 `limit_window_seconds`
  判定（≤18000 為 5h，≥604800 為 7d）。模型限額以 `Other("5h GPT-5.3-Codex-Spark")` 顯示。
- 真實回應已固定為單元測試：`codex.rs` 的 `tests::parses_live_response_shape`。
- top-level `email` 已接上（`AccountLimits.account_email`），`poller.rs` 在 JWT 解不出 email 時以它補上；
  卡片顯示 email，可用設定 `showAccountEmail` 關閉（2026-09-15 使用者要求）。
- Claude 的 `.claude.json` 位置：預設安裝在 `%USERPROFILE%\.claude.json`（與 `.claude\` 目錄同層），
  不在目錄內；`claude.rs::identify` 先找 `configDir\.claude.json`，再找上一層。實機確認
  `oauthAccount.emailAddress` 欄位存在。

## O5 ✅ 已定案（2026-09-15）：不自行刷新 Codex token

- **決定**：同 O3，不刷新。`auth.json` 沒有 `expires_at`，過期只會以 401 浮現，畫面顯示同樣的提示。
- **理由**（`research/oauth-refresh.md`，信心高，直接來自 openai/codex 原始碼
  `codex-rs/login/src/auth/manager.rs`）：端點是 `https://auth.openai.com/oauth/token`，
  **確認輪替且有 reuse-detection**（錯誤分類含 `refresh_token_reused`）。儀表板刷新後若不寫回，
  CLI 下次刷新會被判定重用、整組撤銷。Codex CLI 自己在到期前 5 分鐘就會主動刷新，
  只要你有在用 CLI，磁碟上的 token 就是新的。token-monitor 對 Codex 也完全不自行刷新。
- **重新開啟條件**：同 O3。

## O6 ⏸ 擱置（2026-09-15）：`CLAUDE_CONFIG_DIR` / `CODEX_HOME` 能否開出乾淨的第二帳號目錄

- **使用者裁決**：目前只有一個 Claude 帳號，無法實測。架構照原設計保留
  （`AccountConfig.config_dir` 每帳號一目錄），`accounts.example.json` 的第二帳號條目維持示範用途。
- **重新開啟條件**：取得第二個帳號時，手動 `CLAUDE_CONFIG_DIR=... claude` 登入一次，
  確認產生獨立的 `.credentials.json` 後把目錄加進 `accounts.json`。

## O7 ✅ 已解決（2026-09-15）：本地用量檔讀取

- **顯示**：每個帳號卡片下方一行 `today N tok · cache hit P%`（`src/main.ts::renderLocal`）。
- **Claude**：`stats-cache.json` 的 `modelUsage` 加總（input／output／cache read／cache creation）
  ＋ `dailyModelTokens[]` 當日項目所有數值葉節點加總（該陣列的內部結構未文件化，所以用遞迴加總）。
- **Codex**：`rusqlite` 唯讀開 `state_<N>.sqlite`（取編號最大者），`SUM(tokens_used)` 全部與當日
  （`updated_at_ms` ≥ 本地當日零時）。只有總數，沒有 cache 拆分，所以 Codex 不顯示 cache hit。
- **失敗處理**：本地讀取失敗只記 debug log，不影響 API 額度顯示。
- **未驗證**：`dailyModelTokens[]` 實際內容是否只含 token 數（若含其他計數會被一起加進去）；
  Codex `threads` 表是否每個 thread 都更新 `updated_at_ms`。看到數字不合理時回頭查這兩點。

## O8 ✅ 已實作、待實機驗證（2026-09-15）：WorkerW 釘桌面模式

- `src-tauri/src/window/workerw.rs` 已依 `tauri-plugin-wallpaper` 範本實作 attach／detach，
  含 24H2 分支（WorkerW 是 Progman 子視窗）、三次重試、失敗一律回 `Err` 不 panic。
  `Cargo.toml` 加了 `windows = "0.61"`（與 tauri 相依的版本一致，HWND 型別不衝突）。
- **未實測**（agent 無法操控桌面）。你切到 Wallpaper 模式時檢查三件事：
  (1) widget 沉到桌面圖示之下，Win+D 不會讓它消失；(2) 四角變直角；
  (3) 切回 Topmost 後回到最上層且可拖曳。第 3 點失敗代表還原路徑有問題。
- **審查後補強（2026-09-15）**：attach／detach 前後以 `GetWindowRect`＋`SetWindowPos` 保持螢幕座標
  （多螢幕時 WorkerW 的原點可能為負）；24H2 分支會跳過含 `SHELLDLL_DefView` 的 WorkerW；
  attach 成功但取消置頂失敗時會回滾 detach。
- **已知缺口（實機驗證後再決定）**：
  (a) explorer.exe 重啟時 WorkerW 被銷毀，過繼進去的 widget 可能一併消失，需重開 app；
  範本的 `TaskbarCreated` 監聽與自動重新 attach 沒有抄。
  (b) MS 文件建議 `SetParent` 前後調整 `WS_CHILD`／`WS_POPUP` 樣式，目前沒做（多數 WorkerW
  實作也沒做）；若切回 Topmost 後出現不重繪或拿不到焦點，就補這段。
  (c) 跨行程 `SetParent` 在 DPI awareness 不一致時會重設本行程 DPI 模式；Tauri 與 explorer
  通常同為 PerMonitorV2，觸發條件窄。

## O9 ✅ 已解決（2026-09-15）：點擊穿透

- 做成設定頁的開關 `clickThrough`（`window/mod.rs::apply_appearance` 呼叫
  `set_ignore_cursor_events`）。開啟後整個 widget 不接收滑鼠，要操作它走系統匣或快捷鍵。
- **脫困路徑**（2026-09-15 使用者兩度卡住後補齊）：釘桌面模式與點擊穿透都會讓 widget 收不到滑鼠。
  三條路：(1) 左鍵點系統匣圖示直接開設定頁；(2) 全域快捷鍵 `settingsShortcut`（預設 Ctrl+Alt+S）
  開設定頁；(3) 系統匣選單的「Always on top」／「Click-through」勾選項（`tray.rs::TrayToggles`）。
  設定頁的桌面模式選項旁也有提示文字。使用者第一次卡住時日誌顯示完全沒走到系統匣，
  所以入口要多且顯眼。
- 沒有做「滑鼠座標輪詢＋動態切換」：矩形面板不需要；那是給不規則形狀（桌寵）用的，
  Tauri 的整窗限制（feature request #6164）屆時仍在。

## O10 ✅ 已解決（2026-09-15）：透明視窗在 Windows 的已知 issue

- 第一次啟動的截圖顯示透明背景與圓角正常，未遇到純白或 ghost titlebar。
  `research/tauri-workerw-feasibility.md:174-182` 列的 issue 暫不需要 workaround；若日後出現再回頭看。

## O11 🟢 前端框架

- **現況**：骨架用 vanilla TypeScript ＋ Vite，沒有框架。`proposal.md` 只定了 Tauri v2，
  沒定前端。這是我自己的選擇：最小、最容易換。
- **影響**：若之後要做熱力圖、桌寵動畫，可能會想換成 Svelte／Solid；現在的 `src/main.ts`
  只有一個 render 函式，換掉成本低。
- **定案條件**：使用者拍板。

## O12 ✅ 已解決（2026-09-15）：數值預設改為設定頁可調

- 使用者裁決：做設定頁。入口：widget 齒輪按鈕、系統匣「Settings...」。
- 實作：獨立視窗 `settings`（`settings.html` ＋ `src/settings.ts`），關閉時隱藏不銷毀；
  後端 `commands.rs::update_settings` 驗證（`Settings::validate`）、套用（快捷鍵重註冊、
  桌面模式、尺寸、點擊穿透）、原子寫回 `accounts.json`、廣播 `settings-updated` 事件。
- 預設值仍是 `Settings::default()` 的那組（60 秒輪詢、300 秒陳舊、75／90／100 門檻、
  Ctrl+Alt+U），但已不需要改程式碼。
- 帳號清單仍要手改 `accounts.json`（設定頁顯示路徑）；改帳號後需重啟。

## O14 ✅ 已解決（2026-09-15）：多帳戶「並排」的版面方向

- 使用者裁決：做成設定頁選項 `layout`（vertical／horizontal），連同 `widgetWidth` 一起調。
  前端 `#accounts[data-layout]` 切 flex 方向；後端 `apply_appearance` 套寬度。
- **高度自動跟隨內容**（2026-09-15 使用者回報下緣圓角被裁掉後改）：`widgetHeight` 設定已移除。
  前端 `ResizeObserver` 量 `#app` 高度，變動時呼叫 `resize_widget` 命令；後端 `window::resize_height`
  只改高度、保留寬度，範圍 40–2000。舊設定檔裡殘留的 `widgetHeight` 會被 serde 忽略。
- 預設 vertical；橫向時記得把寬度調大。
- **widget 上的桌面模式按鈕已移除**（2026-09-15）：按下去就進入點不到的釘桌面模式，是陷阱。
  模式只從設定頁或系統匣切換。

## O15 🟡 usage 端點的限流（2026-09-15 實機發現）

- **觀察**：日誌 `%LOCALAPPDATA%\dev.wonha.ai-integrity-surface\logs\` 顯示 Claude usage 端點
  從 22:25 起連續 30 分鐘每分鐘回 HTTP 429（60 秒輪詢）。Codex 端未見。是否因為同時有其他工具
  （token-monitor 等）也在打同一端點，未查證。
- **已做**：429 退避（`poller.rs::next_backoff_secs`）。第一次 429 等 2 倍輪詢間隔，之後每次翻倍，
  上限 900 秒；有 `Retry-After` header 就至少等那麼久。退避期間卡片顯示「retrying in Ns」，
  本地用量照常更新。成功一次即重置。
- **定性（23:11 日誌）**：429 回應內容是 Anthropic 自己的 `{"error":{"type":"rate_limit_error"}}`，
  `retry-after=0`、無 `cf-mitigated`，所以是 Anthropic 對該端點的配額限制，不是 Cloudflare 指紋。
  時序：14:02 起每 60 秒一次，第 24 次（14:25）開始連續 429 半小時；之後 99 秒內一次 curl 成功、
  再 136 秒 app 又 429。推估是每小時約 20–30 次的桶，且 tauri dev 每次重啟都會立刻打一次。
- **已調**：預設與使用者設定檔的輪詢間隔改為 300 秒（每小時 12 次）、陳舊門檻 900 秒。
  `check_status` 現在會把非 2xx 的 retry-after／cf-ray／cf-mitigated／request-id／body 前 300 字寫進日誌。
- **未做**：官方文件沒有公布此端點的配額；若 300 秒仍觸發，再拉長或加啟動延遲。

## O13 🟢 Claude 沒有帳號切換功能的原因

`proposal.md` 第 9 節第 4 項。D5 已定案不做切換，此項只是知識缺口，不影響骨架。

---

## 已定案（供對照）

| 項目 | 決定 | 落在哪 |
|---|---|---|
| 設定檔位置 | `%APPDATA%\dev.wonha.ai-integrity-surface\accounts.json`，不存在時自動寫預設 | `config.rs::load_or_init` |
| 帳號抽象 | `AccountConfig { id, provider, label, configDir, color }` | `config.rs` |
| Adapter 介面 | `ProviderAdapter` trait 五個方法，`adapter_for()` 靜態分派 | `provider/mod.rs` |
| 正規化額度物件 | `AccountLimits { plan, windows[{kind, usedPercent, resetsAt}], fetchedAt }` | `provider/mod.rs` |
| 陳舊度 | 失敗但最近成功過 → `error`（保留舊數字＋錯誤字串）；超過 `staleAfterSec` → `stale` | `poller.rs::poll_account` |
| 燒錢速度 | 同一視窗最近 12 個樣本的線性斜率；用量下降視為重置，清空樣本 | `poller.rs::apply_burn_rate` |
| 前後端型別同步 | 手動維護 `src/types.ts` 對應 Rust struct | 兩邊檔頭都有註記 |
