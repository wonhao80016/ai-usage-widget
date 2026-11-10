# AI 用量儀表板 — 設計建議書

日期：2026-09-15
需求來源：使用者要做一個類似 [token-monitor](https://github.com/Javis603/token-monitor) 的儀表板，
透明背景常駐桌面，同時監控 Claude 與 Codex，每種 AI 可能有多個帳戶，未來要能擴增。

本文所有結論的證據都在 `docs/research/` 下四份研究報告，各節末尾標註出處。

---

## 0. 先講三件會改變你設計的事

**第一，你不需要自己算 token。** token-monitor 自己也不算——它把用量解析外包給 `tokscale`
套件，自己只做「限額」那一塊，而限額是**直接打官方的非公開 OAuth API** 拿的：

| 供應商 | 端點 | 憑證來源 |
|---|---|---|
| Claude | `https://api.anthropic.com/api/oauth/usage` | `~/.claude/.credentials.json` |
| Codex | `https://chatgpt.com/backend-api/wham/usage` | `~/.codex/auth.json` |

這比解析本地檔案準確得多，而且是**即時**的。本機勘查顯示，本地檔案的路線有明顯缺陷：
Claude 的 `~/.claude.json` 快照不會自動輪詢（CLI 閒置時數字停滯），Codex 的額度更是只能
從最新 session 檔尾端回找 `token_count` 事件——CLI 沒跑就沒有新資料。

> 出處：`research/token-monitor-analysis.md` 資料來源節；`research/local-data-claude.md`；`research/local-data-codex.md`

**第二，你的多帳戶需求兩邊對稱，有一條看起來乾淨的路。** 兩個 CLI 都是
「一個設定目錄 = 一個帳號」，而且都吃環境變數換目錄：Claude 讀 `CLAUDE_CONFIG_DIR`，
Codex 讀 `CODEX_HOME`（token-monitor 的程式碼確實讀這兩個變數，所以變數本身是官方支援的）。
這給了你一個乾淨的抽象（見第 2 節），未來加第三種 AI 只是多一個 adapter。

⚠️ **但「用這兩個變數開一個乾淨的第二帳號目錄」我沒有實測**——那會動到你的登入狀態，
超出唯讀勘查的範圍。這是整個多帳戶架構的地基，**動工前請先手動驗證一次**（見第 9 節第 1 項）。

**第三，「透明背景在桌面顯示」有兩種互斥實作，你必須先選。** 詳見第 5 節，這題會影響技術選型。

---

## 1. 決策（2026-09-15 已定案）

| # | 問題 | 決定 | 影響 |
|---|---|---|---|
| D1 | 視窗定位 | **(c) 兩模式可切換** | WorkerW hack 從「可選」變成「必做」，見第 5、6 節。*作者建議預設用常駐最上層，理由見第 5 節* |
| D2 | 資料來源 | **(c) 兩者並用** ⚠️ | 需實作 token 刷新；有非公開 API 風險，見下。*作者建議 API 為主、本地檔為輔，理由見第 0 節* |
| D3 | 技術棧 | **Tauri v2** | 已查證可行，風險中等，見第 6 節定案 |
| D4 | 範圍 | **只做 Claude＋Codex，但保留擴充** | adapter 介面必須先於第三方需求存在，見第 2 節 |
| D5 | 多帳戶操作 | **只做並排顯示** | 不覆寫憑證檔，風險大幅降低 |

⚠️ **關於 D2 的風險**：那兩個 usage 端點是**非公開 API**（官方 CLI 自己在用，但未文件化）。
token-monitor 這樣做且有相當用戶數，但這不等於官方背書；端點也可能隨時改動或消失。
唯讀查詢自己的用量風險低，但這是推測，不是保證。若你介意，D2 就選 (b) 純本地檔——
代價是額度數字會有延遲與停滯（見第 0 節第一點）。

---

## 2. 多帳戶架構（核心設計）

### 資料層的實況

本機實地勘查的結論很明確——**帳號身分與用量資料是分離的**：

| | 帶帳號身分的位置 | 用量資料的位置 | 能否事後歸戶 |
|---|---|---|---|
| Claude | `~/.claude.json` 的 `oauthAccount`（accountUuid / email / organizationUuid）、`.credentials.json` | `stats-cache.json`、`projects/**/*.jsonl` | **否**——用量檔完全沒有帳號欄位（全量 grep 零命中） |
| Codex | `auth.json` 的 `tokens.account_id` | `state_5.sqlite` 的 `threads.tokens_used`、rollout jsonl | **否**——446 個 session 檔全文 grep `account_id` 零命中 |

Codex 端有一個佐證很值得注意：同一個目錄的歷史 `plan_type` 曾在 pro → plus → pro 之間切換，
代表**這個目錄已經被多個帳號共用過，而那段歷史用量現在已經無法回溯分流**。

換句話說：**如果你現在用兩個帳號輪流登入同一個目錄，歷史資料就永久混在一起了。**
這是設計上最緊急的一件事——要分帳戶，就得從現在開始分目錄。

> 出處：`research/local-data-claude.md` 第 4 節；`research/local-data-codex.md` 多帳戶節

### 建議的抽象

把「帳號」定義成一個設定檔條目，而不是去猜測資料：

```jsonc
// accounts.json
{
  "accounts": [
    {
      "id": "claude-main",
      "provider": "claude",          // adapter 選擇器
      "label": "工作帳號",            // UI 顯示用，你自己取
      "configDir": "C:\\Users\\wonha\\.claude",
      "color": "#d97757"
    },
    {
      "id": "claude-personal",
      "provider": "claude",
      "label": "個人帳號",
      "configDir": "C:\\Users\\wonha\\.claude-personal"
    },
    {
      "id": "codex-main",
      "provider": "codex",
      "label": "Codex Pro",
      "configDir": "C:\\Users\\wonha\\.codex"
    }
  ]
}
```

每個 provider 實作同一組介面：

```
interface ProviderAdapter {
  readCredentials(configDir)        // 讀 .credentials.json / auth.json
  fetchLimits(credentials)          // 打官方 OAuth API，回正規化的額度物件
  readLocalUsage(configDir)         // 解析本地檔，回歷史用量（API 拿不到的部分）
  identify(credentials)             // 回 accountId / email / plan，用於偵測「這目錄換人了」
}
```

正規化後的額度物件建議長這樣（兩邊都能塞得進去）：

```jsonc
{
  "accountId": "...",
  "plan": "pro",
  "windows": [
    { "kind": "five_hour", "usedPercent": 42.5, "resetsAt": 1757900000 },
    { "kind": "weekly",    "usedPercent": 18.0, "resetsAt": 1758300000 }
  ],
  "fetchedAt": 1757899000,
  "stale": false
}
```

Claude 的 `five_hour`/`seven_day` 與 Codex 的 `primary`/`secondary` 剛好都對得上這個形狀
（Codex 的 secondary 在較舊 session 中確有非 null 實例，對應 5 小時＋每週雙層視窗）。

### 怎麼建立第二個帳號的目錄

**這一步未實測，需要你驗證**：理論上 `CLAUDE_CONFIG_DIR=C:\...\.claude-personal claude`
會讓 CLI 在新目錄重新走一次登入流程，產生獨立的憑證與用量記錄；Codex 同理用 `CODEX_HOME`。
token-monitor 的程式碼確實讀這兩個環境變數（`limits.js:99-100`、`systemSwitch.js:10-13`），
所以變數本身是官方支援的；但「用它開一個乾淨的第二帳號目錄」我沒有在你機器上實驗
（那會動到你的登入狀態，超出唯讀勘查範圍）。**建議你先手動試一次再決定架構。**

### 「一鍵切換生效帳號」——D5 已定案不做

**這個功能不在計畫內**（D5 = 只做並排顯示）。以下僅記錄它的做法與風險，供未來若改變主意時參考。

token-monitor 的做法是把選定帳號的 `auth.json` 內容**原子寫回** `~/.codex/auth.json`，
讓 CLI 直接讀到新帳號、免重新 OAuth（`providers/codex/systemSwitch.js:42-52`）。
注意它**只對 Codex 實作了這個**，Claude 沒有對應程式碼——可能是 Claude 憑證有額外保護
或作者還沒做，原因未查證。

⚠️ **這一步會覆寫你的登入憑證檔**，這正是不做它的理由。將來若要做，務必先備份、
並確保寫入是原子的（先寫暫存檔再 rename），否則中途失敗會讓你兩個帳號都登不進去。

---

## 3. token-monitor 功能取捨清單

它是成熟的 Electron app、MIT 授權（可自由參考改寫）、支援 36+ 種工具。
以下逐條標記：✅ 建議做 / 🔶 看情況 / ❌ 不需要。

### 用量追蹤

| 功能 | 取捨 | 理由 |
|---|---|---|
| 36+ 種工具支援 | ❌ | 你只要 Claude＋Codex。廣度是它的賣點，是你的負擔 |
| 即時 token 追蹤 | ✅ | 核心 |
| 即時速率讀數（tok/s） | 🔶 | 好看但不影響決策，第二階段 |
| 單一 session 明細（逐則回覆拆分） | 🔶 | 除錯用，你不一定需要 |
| Cache hit 命中率統計 | ✅ | 對 Claude 特別有意義（cache 便宜 10 倍，看得到才會去優化） |
| 成本與幣別換算（USD/TWD…） | 🔶 | 訂閱制看百分比就夠，成本估算對 API 計費才關鍵 |
| 自訂掃描路徑 | ✅ | **這正是你多帳戶的基礎**，等同 `configDir` |
| WSL 用量偵測合併 | ❌ | 除非你在 WSL 裡也跑 CLI |

### 限額與趨勢

| 功能 | 取捨 | 理由 |
|---|---|---|
| 限額視窗偵測（5h/週） | ✅ | **這就是你要的主畫面** |
| 多帳號並排顯示 | ✅ | 你的核心需求 |
| 一鍵切換生效 Codex 帳號 | ❌ | **D5 已定案不做**——會覆寫登入憑證檔，風險不划算。見第 2 節 |
| Codex reset forecast（推估重置時間） | 🔶 | 官方已給 `resets_at`，推估的附加價值有限 |
| 保留已刪除 session 的用量歸檔 | ✅ | 否則清了 session 檔歷史就消失。**但注意它的效能坑，見第 7 節** |
| 年度熱力圖 / 連續天數 | 🔶 | 純觀賞，但很有成就感 |
| K 線圖風格用量走勢 | ❌ | 炫技，資訊密度其實不如長條圖 |
| 固定區間切換（本週/近 7 天/30 天） | ✅ | 便宜好做 |
| 官方狀態頁監控 | ✅ | **被低估的功能**——把「服務掛了」和「我額度用完了」分開，省下誤判時間 |
| CSV/JSON 匯出 | 🔶 | 想做長期分析才需要 |
| 訂閱紀錄（手動輸入付費金額） | 🔶 | 能算出「這個月用量相當於方案幾倍」，對多帳戶決策有用 |

### 多裝置與部署

| 功能 | 取捨 | 理由 |
|---|---|---|
| SSE 多裝置即時同步 | ❌ | 單機需求不需要 |
| 自架同步後端（hub / Cloudflare Worker） | ❌ | 同上 |
| iOS widget | ❌ | 同上 |
| Local-first（不需伺服器） | ✅ | 你本來就該這樣做 |
| Privacy-first（prompt 不離機） | ✅ | 硬性要求 |

### 介面

| 功能 | 取捨 | 理由 |
|---|---|---|
| 透明玻璃視窗 | ✅ | **你的核心需求**，`windowsGlass.js` / `windowsBackdrop.js` 是直接參考點 |
| Floating Bubble 迷你視窗 | ✅ | 很適合常駐桌面的形態 |
| 系統匣 popover | ✅ | 收起來時的進入點 |
| 分組 Breakdown 視圖（依 model/project/帳號） | ✅ | 依帳號分組是你的需求 |
| 選單列版面自訂（拖曳排序元件） | ❌ | 過度設計，自己用的東西寫死就好 |
| 主題與配色設定 | 🔶 | 透明度調整要做，完整主題系統不必 |
| 全域快捷鍵顯示/隱藏 | ✅ | 便宜好做，體驗提升明顯 |
| Discord Rich Presence | ❌ | 除非你想炫耀 |
| macOS 原生 Widget | ❌ | 你在 Windows |

> 出處：`research/token-monitor-analysis.md` 功能清單節（逐條附 README 行號與程式碼路徑）

---

## 4. 創意菜單（別人做過的）

調查了 21 個相關專案。以下按「值不值得抄」分三級。

### 第一級：真正提升實用性

- **P90 動態限額偵測** — 不信官方公告的數字，從你自己的歷史用量反推真實配額。
  官方限額會浮動，這個做法更誠實。（Claude-Code-Usage-Monitor，8.7k★）
- **燒錢速度 + 耗盡時間預測** — 不是顯示「用了 42%」，而是「照這個速度，2 小時後撞牆」。
  這才是你真正想知道的事。（同上）
- **重置感知的步調建議** — 快到上限但重置就在 20 分鐘後 → 告訴你「等一下就好」，
  而不是無差別警告。（同上）
- **突波偵測** — 偵測用量異常快速下降，而非固定門檻。（BurnRate）
- **語意化 exit code**（0=正常 / 10=接近上限 / 11=已達上限 / 20=無法判定 / 30=無資料）
  — 讓你的 CLI 版本能被其他腳本判斷分支。（Claude-Code-Usage-Monitor）
- **狀態頁監控** — 見上一節，把服務故障與額度耗盡分開。（token-monitor）

### 第二級：視覺與體驗

- **配額視窗倒數計時進度條**（Tokdash）
- **靠邊自動隱藏、滑鼠移入才展開**的邊緣停靠模式 — 很適合透明桌面 widget（ai-usage-bar）
- **2D/3D 等角視角熱力圖，可匯出分享 PNG**（Tokdash）
- **配額重置時放彩帶動畫**（CodexBar）— 小細節，但重置是值得慶祝的時刻
- **多供應商合併成單一圖示＋切換器**（CodexBar）
- **agent 需要你輸入時圖示變色** — 這其實比用量監控更實用（AgentPet）

### 第三級：差異化的玩法

- **RPG 養成桌寵**：XP / 五階進化 / 成就 / 排行榜（AgentPet，已證明 Tauri 可做跨平台透明桌寵）
- **桌寵心情系統**：依任務狀態（running / completed / blocked）即時變表情（ai-usage-bar）
- **API 呼叫期間的心跳脈動動畫**（ai-usage-meter）
- **像素風桌寵鏡射官方面板**（renatoaug/claude-usage-monitor）
- **火焰／燃燒視覺化** — 所有專案都在講 "burn rate"，**但沒有一個真的把它畫成火焰**。
  調查員標為「尚無人做的視覺空缺」。火焰大小＝燒錢速度，這是現成的差異化點。
  （推測：未見他人實作，可行性未驗證）

### 一個重要的負面教訓

**ccflare** 做多帳戶負載平衡代理時，刻意只用 session-based 策略，
因為 round-robin / 加權輪替會**觸發 Claude 的反濫用系統導致封號**。

你的情境是唯讀監控，風險低得多，但這提醒了一件事：多帳戶功能如果之後演化成
「自動切換帳號繼續跑」，就踩到那條線了。監控可以，自動輪替要三思。

> 出處：`research/ecosystem-survey.md` 第 2 節（每條附 GitHub URL）

---

## 5. 「透明背景在桌面顯示」的兩種互斥實作

這是 D1，必須先選，因為它決定技術選型。

### 選項 A：釘在桌面層（WorkerW）

把視窗過繼給桌面，變成跟桌布同一層。

- ✅ 按 Win+D「顯示桌面」不會消失，像桌布的一部分
- ❌ **任何一般視窗都會蓋住它**——你在 VSCode 寫程式時根本看不到
- ⚠️ 靠未公開文件化的 Windows 訊息 `0x052C`，無官方保證

做法（六個獨立專案、四種語言都收斂到同一套步驟，可視為事實標準）：

1. `FindWindow(L"Progman", NULL)` 找 Program Manager
2. `SendMessageTimeout(progman, 0x052C, 0, 0, SMTO_NORMAL, 1000, &result)` 觸發生出 `WorkerW`
3. `EnumWindows` 找出含 `SHELLDLL_DefView` 的那個 `WorkerW` 的**下一個兄弟視窗**（空殼那個）
4. `SetParent(hYourWindow, workerw)` 把自己過繼進去
5. 逐像素透明＋點擊穿透：`WS_EX_LAYERED` + `WS_EX_TRANSPARENT`
6. 若仍要局部接收滑鼠：用 `WH_MOUSE_LL` 全域鉤子自行判斷座標

參考實作：electron-wallpaper (Node)、3939LiveWallpaper (C#)、Wallpainter (C#)、
DeskX-Wallpaper-Engine (Node)、Rainpaper (Python)

### 選項 B：常駐最上層（always-on-top）

- ✅ 隨時看得到，寫程式時也在
- ✅ 純框架 API，無 hack，穩定
- ❌ 全螢幕應用會蓋住；按「顯示桌面」會一起隱藏

### 決定：兩者可切換，預設 B（D1=c）

理由：你買這個東西是為了「隨時知道還剩多少額度」，而不是為了好看的桌布。
選項 A 在你最需要看它的時候（正在寫程式）剛好看不到，所以預設 B。
但兩種模式在實作上是正交的（見第 6 節定案），同時支援的成本可接受。

**實作順序建議**：先把 B 模式整套跑通（純框架 API，無風險），確認資料流與 UI 都對了，
再加 A 模式。A 模式是全案唯一帶「未公開介面」風險的部分，不要讓它擋住主線進度。

> 出處：`research/ecosystem-survey.md` 第 3 節；`research/tauri-workerw-feasibility.md`

---

## 6. 技術路線

| 路線 | 真透明 | 點擊穿透 | 釘桌面 | 記憶體 | 難度 |
|---|---|---|---|---|---|
| **Tauri v2** | ✅ `transparent:true` + `decorations:false` | ⚠️ `set_ignore_cursor_events()` 僅整窗 | Rust FFI，有 `tauri-plugin-wallpaper` 可抄 | **30–50MB** | 中 |
| **Electron** | ✅ `transparent:true` + `frame:false` | ✅ `setIgnoreMouseEvents(true,{forward:true})` 可局部 | 需原生模組（`electron-wallpaper` 已 6 年未更新） | 100–200MB+ | **低** |
| **WPF** | ✅ `AllowsTransparency="True"` | ✅ P/Invoke `WS_EX_TRANSPARENT` | **P/Invoke 最順手**，現成 C# 範例可抄 | 數十 MB | 中 |
| WinUI 3 | 受限 | ❌ **架構性短板** | 可但不適合 | 低 | 高 |
| Rainmeter | ✅ 原生 | ✅ `ClickThrough=1` | ❌ 官方明確拒做 | 最低 | 低–中 |

**其他路線為何被排除**：

- **不建議 WinUI 3**：逐像素點擊穿透缺乏官方支援途徑，這是這次調查唯一找到的明確技術短板。
- **不建議 Rainmeter**：使用者得先裝 Rainmeter，且官方拒絕支援「畫在圖示後面」。
- **WPF** 是可行的備案（P/Invoke 最順手、現成 C# 範例最多），但生態視覺彈性不如 WebView。

### D3 定案：Tauri v2（已查證，風險中等）

決定 D1=(c) 之後，WorkerW 從可選變必做，因此針對 Tauri 走這條路做了專項查證，結論：

**可行，且有現成先例。** `meslzy/tauri-plugin-wallpaper`（Tauri v2 插件，2026-08-28 仍在維護）
已完整實作 `attach()` / `detach()` / `pin()` / `unpin()`——**釘桌面與常駐最上層是兩組正交的操作，
可以互相切換**，這正是 D1=(c) 需要的能力。

**接縫比預期乾淨**：`tauri::Window::hwnd()` 的簽名是 `fn hwnd(&self) -> crate::Result<HWND>`，
其中的 `HWND` 就是 `windows::Win32::Foundation::HWND` 本身——解開 `Result` 之後免型別轉換，
可直接餵給 `windows` crate 的 Win32 呼叫。還原用 `SetParent(hwnd, None)`；
置頂走獨立的 `SetWindowPos(HWND_TOPMOST)` + WNDPROC subclass，兩者不互相干擾。

**Electron 的「現成輪子」優勢已不成立**：主流的 `electron-wallpaper`（150★）
**已 6 年未更新**，且從未支援模式切換。同作者的 `electron-as-wallpaper` 維護水位
與 Tauri 插件相當——也就是說兩邊起跑線一樣，那 Tauri 的記憶體優勢就是淨賺。

⚠️ **三個必須知道的風險**：

1. **插件作者自己說別依賴它**（README 明言非玩具專案建議自行實作平台邏輯）。
   `attach → detach` 往返轉換**沒有任何自動化測試覆蓋**，`WorkerWindowNotFound`
   panic 在該專案 issue #2 真實發生過。
   → **對策**：把它當**範本抄進自己的 Rust 程式碼**，而不是當相依套件。模式切換
   要自己寫容錯（找不到 WorkerW 就退回常駐最上層模式，不要 panic）。
2. **Windows 11 24H2 曾改變 WorkerW 行為**，插件已加相容分支，但未來仍可能再變。
   這是 `0x052C` 這類未公開介面的固有風險，無法消除，只能容錯。
3. **點擊穿透只有整窗開關，沒有局部穿透**。Tauri 維護者已確認，
   feature request #6164 開了三年多未實作。
   → 對你的 MVP（矩形進度條面板）**沒有影響**，用「滑鼠座標輪詢 + 動態切換」即可。
   但**如果你之後想做桌寵**（不規則形狀、只有身體可點），這裡會很痛——
   那時 Electron 的 `setIgnoreMouseEvents(forward:true)` 才顯出優勢。

另外，Tauri v2 透明視窗在 Windows 有至少 7 個橫跨 2022–2026 的已知 issue
（陰影殘留、白閃、ghost titlebar），細節見研究報告。

> 出處：`research/tauri-workerw-feasibility.md`（232 行，37 條來源連結）

---

## 7. 已知的坑（從 token-monitor 的 issue 學來的）

1. **本地歸檔檔案膨脹拖垮主行程**（issue #691）：
   `session-usage-archive.json` 變大後，collector 每 40 秒全量讀寫 36MB JSON，
   導致 Windows 上 CPU 持續高檔、UI 卡頓。
   → **對策**：歷史歸檔用 SQLite 或按月分檔，不要單一 JSON 全量重寫。
2. **依賴本地 log 格式，格式一改統計就歸零**（#678、#669、#660、#597 等，最常見的一類）：
   CLI 改個檔名或目錄結構，用量就變 0 或偏低。
   → **對策**：這正是**優先走官方 API、本地檔只當補充**的理由（D2 選 c）。
   同時做「資料異常偵測」：突然歸零時顯示警告，而不是安靜地顯示 0。
3. **Windows 路徑問題**（#594、#660）：`%APPDATA%` 與 `~/.config/...` 不一致、多層目錄掃描失敗。
   → 你只做 Windows，反而單純，但注意路徑要統一用 `path.join` 處理。
4. **開機後 GUI 空白直到手動重新整理**（#601）：首次自動全量掃描永遠跑不完。
   → 首次載入要有進度提示與逾時保護。
5. **憑證過期無自動刷新**（#697，Kimi 案例）：
   → Claude 端 token 過期要用 `https://console.anthropic.com/v1/oauth/token` 換發，記得實作。

---

## 8. 建議的 MVP 範圍

一個能用的第一版，建議只做這些：

**第 0 步（動工前，半天）**
0. 兩個前提驗證，任一失敗都會改變架構：
   - 用 `CLAUDE_CONFIG_DIR` 開一個乾淨目錄，確認能獨立登入第二個帳號（第 9 節第 1 項）
   - 用你的憑證實際打一次兩個 usage 端點，確認回應欄位（第 9 節第 2 項）

**必須**
1. `accounts.json` 設定檔 + provider adapter 介面（第 2 節）——
   D4 要「預留擴充」，所以這層介面必須一開始就在，不能等第三個供應商出現才補
2. Claude 與 Codex 兩個 adapter，走官方 OAuth API 取即時額度（含 token 過期刷新）
3. 透明、可拖曳、always-on-top 的小視窗，每個帳號一條額度進度條
   （帳號名 / 百分比 / 重置倒數），多帳號並排（D5）
4. 陳舊度標示——資料超過 N 分鐘沒更新就標灰，**不要顯示會騙人的舊數字**
5. 系統匣圖示（收起 / 顯示 / 離開）

**第一版就該有的體面**
6. 燒錢速度 + 耗盡時間預測（第 4 節第一級）
7. 逼近上限時的 Windows toast 通知（多道門檻各警一次）
8. 全域快捷鍵顯示/隱藏

**第二階段（D1=c 的另一半）**
9. WorkerW 釘桌面模式 + 模式切換（抄 `tauri-plugin-wallpaper` 的做法，自己寫容錯）
10. 點擊穿透：滑鼠座標輪詢 + 動態切換 `set_ignore_cursor_events`

**之後再說（已排入未來規劃）**
- 歷史趨勢圖、熱力圖
- 桌寵 / 火焰視覺化（注意：不規則形狀的局部點擊穿透是 Tauri 的短板，見第 6 節）

**明確不做**
- 一鍵切換生效帳號——D5 已定案不做（會覆寫登入憑證檔，見第 2 節）

---

## 9. 還沒查證、需要你或後續驗證的事

誠實列出本次調查的缺口：

1. **`CLAUDE_CONFIG_DIR` / `CODEX_HOME` 開新帳號目錄是否真的可行** — 未實測（會動到你的登入狀態）。
   這是整個多帳戶架構的地基，**動工前請先手動驗證**。
2. **官方 OAuth usage 端點的實際回應格式** — 只從 token-monitor 程式碼看到端點與 header，
   沒有實際打過（需要你的憑證）。回應欄位需實測確認。
3. **呼叫非公開 API 的 ToS 風險** — token-monitor 這樣做且有相當用戶數，但這不等於官方背書。
   唯讀查自己的用量風險低，但這是推測，不是保證。
4. **Claude 為何沒有實作帳號切換** — token-monitor 只對 Codex 做了，原因未查證。
   可能 Claude 憑證有額外保護，也可能只是還沒做。
5. ~~**Tauri 的 Rust FFI 接 WorkerW 實際順暢度**~~ — **已於 2026-09-15 查證**，
   見第 6 節定案與 `research/tauri-workerw-feasibility.md`。結論：可行，有現成範本，
   風險中等（無測試覆蓋、未公開介面可能隨 Windows 版本改變）。
6. **生態調查的 star 數多為量級估計** — 搜尋引擎快取數字互相矛盾，已在原報告標註。
7. **`tauri-plugin-wallpaper` 的程式碼品質未逐行審閱** — 只確認了 API 形狀與維護狀態。
   既然建議把它當範本抄而非當相依套件，抄之前請自己讀過那段 Rust。

---

## 研究檔案索引

| 檔案 | 內容 |
|---|---|
| [research/token-monitor-analysis.md](research/token-monitor-analysis.md) | token-monitor 完整盤點（259 行，功能逐條附出處） |
| [research/ecosystem-survey.md](research/ecosystem-survey.md) | 21 個專案的創意菜單 + 桌面透明技術比較（163 行） |
| [research/local-data-claude.md](research/local-data-claude.md) | Claude 本機資料勘查（231 行，含完整對照表） |
| [research/local-data-codex.md](research/local-data-codex.md) | Codex 本機資料勘查（327 行） |
| [research/tauri-workerw-feasibility.md](research/tauri-workerw-feasibility.md) | Tauri v2 + WorkerW 可行性查證（232 行，37 條來源） |
| research/local-data-*-pass1.md | 第一輪草稿，已被上兩份取代，僅存查 |
