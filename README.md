# AI Integrity Surface

透明背景、常駐桌面的 AI 用量儀表板。同時監控 Claude 與 Codex，支援多帳戶並排。
設計依據見 [docs/proposal.md](docs/proposal.md)；各項目的決策與未決事項見 [docs/open-items.md](docs/open-items.md)。

## 狀態（2026-09-15）

MVP 功能齊備：即時額度（5h／7d／模型範圍限額）、燒錢速度與耗盡預測、本地用量（當日 token、cache 命中率）、
門檻通知、系統匣、全域快捷鍵、設定頁、置頂／釘桌面兩種模式、點擊穿透。
釘桌面模式已實作但未實機驗證（open-items O8）。
2026-11-10 新增系統資源面板（CPU／RAM 環形儀表、網路速率、系統碟空間、前 5 名程式）；畫面未實機目視驗證。
2026-11-11 穩健性與安全修正：快捷鍵註冊失敗不再中止啟動（改發通知）、主 widget 關閉改為隱藏、
設定驗證收緊、門檻通知去重狀態跨重啟保存、Codex「today」改為只計當日用量、429 退避與手動刷新加上限、
webview 改用嚴格 CSP 並縮減權限（細節見 open-items O4、O7、O12、O15–O17）；僅有單元測試，未實機目視驗證。

## 需求

- Node ≥ 20
- Rust stable（MSVC toolchain）＋ [Tauri v2 前置需求](https://v2.tauri.app/start/prerequisites/)
- WebView2（Windows 11 內建）

## 啟動

```powershell
npm install
npm run gen-icons        # 產生佔位圖示；正式圖示用 npm run tauri icon <png>
npm run tauri dev
```

第一次啟動會在 `%APPDATA%\dev.wonha.ai-integrity-surface\accounts.json` 寫入預設設定
（`~/.claude` 與 `~/.codex` 各一個帳號）。多帳戶範例見 `accounts.example.json`；
帳號清單目前只能改檔案，改完重啟。其餘設定（輪詢間隔、門檻、版面、尺寸、桌面模式、
點擊穿透、快捷鍵、開機自啟）在設定頁調整：widget 右上角齒輪，或系統匣「Settings...」。

**釘桌面模式與點擊穿透開啟後，widget 本身收不到滑鼠**（釘桌面時它在桌面圖示之下）。
要切回來用系統匣選單的「Always on top」／「Click-through」勾選項，或快捷鍵先隱藏再從系統匣開設定頁。

Token 過期時卡片會顯示 `run the CLI once`：儀表板刻意不自行刷新 OAuth token
（理由見 open-items O3／O5），跑一次 `claude` 或 `codex` 讓 CLI 刷新即可。

## 安裝與開機自啟

日常使用不需要 dev 模式。建一次安裝檔，之後桌面捷徑點一下就開，不必開終端機：

```powershell
npm run tauri build -- --bundles nsis
```

安裝檔在 `src-tauri\target\release\bundle\nsis\`。它是 currentUser 模式（免系統管理員），
裝到 `%LOCALAPPDATA%\AI Integrity Surface`。開始選單捷徑一定會建；桌面捷徑在安裝完成頁勾選，
靜默安裝（`/S`）則兩者都自動建立。

開機自啟是設定頁「Startup」的勾選項，實作為 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
的一筆值。從設定頁開啟時，值資料寫成**加上引號的當下執行檔絕對路徑**（安裝目錄含空白）；
先前版本留下的無引號值，會在安裝版下次啟動、且自啟仍為啟用時自動改寫為加引號的路徑。
開啟過程若在寫入 Run 值之後失敗，程式會嘗試刪除該值（刪除失敗只記 log），勾選項維持未勾選。
dev build 與安裝版共用同一個值名稱，因此開啟、關閉與上述改寫都只在安裝版進行——從 dev build 勾選或取消勾選，
程式都會擋下並回報錯誤；dev build 啟動時只讀取 Run 值以反映自啟狀態，不寫入也不刪除。使用者若改從工作管理員的「啟動應用程式」停用，
設定頁的勾選項會在下次啟動時跟著反映為未勾選。

防雙開由 single-instance plugin 負責，它的 mutex 名稱只取決於 identifier，
**dev build 與安裝版共用同一個 singleton**：安裝版在跑的時候 `npm run tauri dev` 會靜默結束，
開發前先從系統匣 Quit。

## 驗證

```powershell
npm run typecheck
npx vite build
cd src-tauri; cargo check --all-targets; cargo test --lib
```

## 目錄

```
index.html / settings.html    兩個視窗的入口
src/
  main.ts                     widget 畫面：render 迴圈與 invoke/listen
  settings.ts                 設定頁表單
  types.ts                    對應 Rust struct 的 TS 型別
  styles.css / settings.css
src-tauri/src/
  lib.rs                      Tauri builder、plugin 註冊、setup
  config.rs                   accounts.json 讀寫、Settings 驗證與預設值
  state.rs                    AppState（config、snapshots、refresh notify、http client）
  commands.rs                 前端可呼叫的 command（含 update_settings）
  poller.rs                   輪詢迴圈、陳舊度、燒錢速度、門檻通知、本地用量
  sysmon.rs                   系統資源取樣（CPU、RAM、網路、系統碟、前幾名程式）
  tray.rs                     系統匣選單
  shortcut.rs                 全域快捷鍵註冊與更換
  window/mod.rs               DesktopMode 切換、尺寸、點擊穿透、設定視窗
  window/workerw.rs           釘桌面（WorkerW）attach／detach
  provider/mod.rs             ProviderAdapter trait 與正規化型別
  provider/claude.rs          Claude adapter（usage API、stats-cache.json）
  provider/codex.rs           Codex adapter（usage API、state_*.sqlite）
scripts/gen-placeholder-icons.mjs
docs/                         設計建議書、研究報告、open-items
```

## 新增供應商

1. 在 `provider/` 下新增 `<name>.rs`，實作 `ProviderAdapter`。
2. `ProviderKind` 加一個變體，`adapter_for()` 加一個分支。
3. `src/types.ts` 的 `ProviderKind` 同步。
