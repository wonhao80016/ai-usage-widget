# AI Coding Agent 用量監控生態調查

調查日期：2026-09-15
調查方法：WebSearch + WebFetch（唯讀網路研究，未讀取任何本機程式碼）
目的：為「Windows 桌面透明 always-on-desktop AI 用量儀表板（同時監控 Claude Code 與 OpenAI Codex，多帳戶）」蒐集創意菜單

---

## 0. 結論先行

**最值得抄的 3 個創意（依「別人做了、token-monitor 尚未做」排序）：**

1. **燒錢曲線＋P90 動態限額預測＋到達上限時間預測**（Claude-Code-Usage-Monitor）——不是單純顯示剩餘百分比，而是用歷史 5 小時區塊算「消耗速度」與「90 百分位」動態推算真實限額與耗盡時間，比固定門檻警示更聰明。
2. **遊戲化養成（XP／進化階段／成就／排行榜）＋透明桌面寵物**（AgentPet、ai-usage-bar、renatoaug/claude-usage-monitor 的像素風寵物）——把「用量」轉成情緒回饋，是所有調查對象中最有記憶點的差異化方向，且 AgentPet 已證明 Tauri 可以做出跨平台透明桌寵。
3. **WorkerW 釘桌面技術路線本身**——多個獨立專案（electron-wallpaper、DeskX-Wallpaper-Engine、3939LiveWallpaper、Wallpainter）都收斂到同一組 Win32 API（`Progman` + `0x052C` + `EnumWindows` 找 `WorkerW` + `SetParent`），證明這條路可行且有多語言（C++/C#/Python/Node）參考實作可抄，不必從零摸索。

**桌面技術路線推薦**：優先 **Tauri v2**（資源佔用遠低於 Electron，`transparent`/`decorations`/`alwaysOnTop` 設定直接對應需求，Rust 側可用 `windows` crate 做 WorkerW P/Invoke）；若要做大量像素動畫／寵物擬人化這類高創意視覺，**Electron** 開發速度最快但常駐記憶體代價最高；**WPF/C#** 是「最道地 Windows 原生、WorkerW P/Invoke 最順手」的選項，但 WinUI 3 因為 Composition 架構，「真正逐像素點擊穿透」support 較弱，不建議選 WinUI 3 做這類 HUD；**Rainmeter** 資源最省但不是獨立應用、且官方明確拒絕做「畫在桌面圖示後面」；**Windows 11 Widgets Board** 官方平台只能做成 Win+W 面板卡片，不能做成常駐透明浮動視窗，不適用此需求。

詳細內容見下方各節；全文所有專案與創意條目均附來源 URL，查不到 / 推測的部分已明確標註。

---

## 1. 專案清單（21 個，含用量監控與桌面透明技術參考）

| # | 名稱 | URL | Star 量級 | 語言/技術棧 | 一句話定位 | 獨門特色（1–3條） |
|---|---|---|---|---|---|---|
| 1 | ccusage | https://github.com/ryoppippi/ccusage | 推測萬級（搜尋結果在 13.6k–14.6k 間浮動，未直接讀取 repo 頁面核實，數字僅供量級參考） | TypeScript/Node CLI | 解析本機 JSONL 分析 Claude Code/Codex 等 20+ 種 coding agent 用量的 CLI | daily/monthly/session/blocks 多維度報表；支援 npx/bunx 免安裝；生態系最大，被多個下游專案（ccusage-menubar、@ccusage/codex）直接依賴 |
| 2 | Claude-Code-Usage-Monitor | https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor | 8.7k（頁面直接讀到） | Python + Rich TUI | 即時終端機用量監控，附預測與警示 | P90 動態限額偵測；burn-rate 速度＋耗盡時間預測；`--data-paths` 可指定多組資料夾而不合併帳戶；自動化用的 exit code（0/10/11/20/30） |
| 3 | ccflare | https://github.com/snipeship/ccflare | 推測百至千級（搜尋結果在 700–1000 間浮動，未核實） | TypeScript/Bun | 多帳戶 OAuth 負載平衡代理，讓 Claude Code 不撞 rate limit | 故意只保留 session-based 負載平衡策略，因為 round-robin/加權策略會觸發 Claude 反濫用機制導致封號；請求級延遲與 token 分析；\<10ms 額外延遲 |
| 4 | sniffly | https://github.com/chiphuyen/sniffly | 1.3k（頁面直接讀到，含 118 forks / 7 open issues） | Python | Claude Code 分析儀表板，重點在錯誤分析而非單純用量 | 錯誤類型分類（如「找不存在的檔案/函式」佔 20–30%）；可分享連結三種隱私層級（private/public/含指令文字）；預設純本機無遙測 |
| 5 | claude-powerline（及 ccstatusline 系列分支） | https://github.com/Owloops/claude-powerline | 未查 | Node.js | 終端機狀態列（statusline）即時顯示用量與成本 | vim-powerline 風格；互動式 wizard 選主題/字型/欄位/預算；可作 Claude Code plugin 直接安裝 |
| 6 | cc-statusline 系列（chongdashu / say8425 / sirmalloc/ccstatusline / Haleclipse/CCometixLine 等） | https://github.com/chongdashu/cc-statusline ; https://github.com/Haleclipse/CCometixLine | 未查 | Node.js / Rust | 同類 statusline 工具的多個獨立實作 | CCometixLine 用 Rust 寫、含互動式 TUI 設定；say8425 版本有「可點擊 diff 檢視器」 |
| 7 | ccseva | https://github.com/Iamshankhadeep/ccseva | 推測數百級（搜尋結果約 774，未核實） | Swift/SwiftUI | 原生 macOS 選單列 App，即時顯示 Claude Code 用量 | 監看 `~/.claude` 目錄變化即時刷新；可選擇性連 GitHub 帳號同步用量統計到雲端儀表板（僅上傳 token 總量/成本/日期等 metadata，不上傳對話內容） |
| 8 | ClaudeBar | https://github.com/tddworks/ClaudeBar | 未查 | Swift | macOS 選單列 App，一次看多種 AI coding 工具的配額 | 同時支援 Claude/Codex/Gemini/Copilot/Antigravity/Z.ai 等 12 種來源；MacBook Touch Bar 常駐量表與 Notch Live Activity；多帳號一鍵切換 |
| 9 | CodexBar | https://github.com/steipete/CodexBar | 未查 | Swift（macOS）＋Qt6（Linux） | macOS/Linux 選單列 App，免登入讀取既有 CLI/瀏覽器 session 顯示 69+ 供應商配額 | 「Merge Icons」模式把多供應商合併成一個選單列圖示＋切換器；配額重置時放彩帶動畫（confetti）；SQLite 本機歷史（上限 25000 筆/256MiB） |
| 10 | codex-usage-monitor | https://github.com/en4ble1337/codex-usage-monitor | 未查 | Bash + Python | 本機 24/7 監控 `codex /status`，附 webhook 告警 | 用純 curl 直接打 Discord/Telegram webhook，不需外部伺服器；可設多道門檻（75/50/25/10/5%）且每道門檻只警一次避免洗版 |
| 11 | Tokdash | https://github.com/JingbiaoMei/tokdash | 未查 | Python/FastAPI | 多供應商 token/成本分析儀表板，含日曆熱力圖 | 2D＋3D 等角視角的 contribution heatmap，可匯出成 PNG（含深色/淺色主題）；多台機器（WSL/mac/其他裝置）聚合與逐機比較視圖；17 種主題／6 種語言／PWA 可裝成手機 App |
| 12 | coding_agent_usage_tracker（caut） | https://github.com/Dicklesworthstone/coding_agent_usage_tracker | 未查 | Rust | 單一 CLI 涵蓋 16+ 供應商的配額/費率/成本查詢 | 「human/robot」雙模式輸出，robot 模式輸出結構化 JSON/Markdown 給其他 AI agent 消費；啟動時間約 10ms、記憶體約 10MB，刻意走效能路線而非花俏動畫 |
| 13 | token-monitor（Javis603，即本任務基準專案） | https://github.com/Javis603/token-monitor | 未查 | Electron | 本機優先桌面 widget，涵蓋 36+ 種 AI coding 工具，支援多裝置同步 | 已有「Floating Bubble」浮動迷你視窗模式與可拖曳模組儀表板；Discord Rich Presence 廣播每日用量；透過 Server-Sent Events 做多裝置即時同步；CSV/JSON 匯出直接對接 Obsidian 與 Grafana |
| 14 | AgentPet | https://github.com/ntd4996/agentpet | 未查 | Swift（macOS）／Tauri+Rust（Windows/Linux） | 跨平台透明桌面寵物，用你燒的 token 養它 | 完整 RPG 式養成：XP／五階進化（Hatchling→Legend）／14 個成就／全球排行榜；桌寵透明視窗浮於桌面且有反應式動畫；agent 需要輸入時選單列圖示變橘色提示 |
| 15 | claude-usage-monitor（renatoaug，像素風桌寵版） | https://github.com/renatoaug/claude-usage-monitor | 未查 | macOS | 純像素風（pixel-art）桌面寵物，鏡射官方 Settings→Usage 面板 | 專注視覺風格：像素動畫＋當前 session／週限額雙軌顯示，是唯一明確標榜「pixel art」美術方向的專案 |
| 16 | ai-usage-bar | https://github.com/HITLiuJiahao/ai-usage-bar | 未查 | Swift/SwiftUI/AppKit | macOS 選單列＋可選桌寵，10+ 供應商聚合 | 桌寵可拖曳、透明、跨 macOS Space 常駐；心情系統會依 Codex 任務生命週期（running/completed/blocked）即時反應；邊緣停靠（靠邊隱藏、滑鼠移入才展開）模式 |
| 17 | BurnRate | https://github.com/RichardODonoghue/burnrate | 未查 | Swift 6 | macOS 選單列 App，專注「用量驟降速度」告警 | 偵測「trailing window 內用量快速下降」觸發突波告警，而非單純門檻值；每日花費上限告警；Swift Charts 畫剩餘百分比趨勢 |
| 18 | claude-code-metrics-prometheus / claude-code-otel 系列（rockdarko、ColeMurray、chhoumann、acreeger 等） | https://github.com/rockdarko/claude-code-metrics-prometheus ; https://github.com/ColeMurray/claude-code-otel | 未查 | OpenTelemetry + Prometheus + Grafana | 把 Claude Code 官方 OTel 遙測接進正規可觀測性技術棧 | 直接消費 Claude Code 原生 OTLP 輸出（`CLAUDE_CODE_ENABLE_TELEMETRY=1`）；預建 Grafana dashboard 含 session/使用者/成本/commit/PR/改動行數等工程生產力指標，不只是 token 數字 |
| 19 | WinWidgetBoard | https://github.com/CookPiu/WinWidgetBoard | 未查 | C++（Win32）＋ C#/.NET 10（WinUI 3） | Windows 原生桌面 widget 板，內建 AI token 用量卡片 | 與本任務目標高度重疊的既有實作：原生工作列進入點＋WinUI 3 面板，Desktop Acrylic 背景；讀取 Claude Code／Codex 本機 session transcript 顯示「今日花費估計／每小時花費曲線／cache 命中率」；明確聲明不注入 Explorer、不 hook shell |
| 20 | Claude Usage Tracker 瀏覽器擴充系列（lugia19、therohanparmar 等） | https://github.com/lugia19/Claude-Usage-Extension ; https://github.com/therohanparmar/claude-usage-tracker | 未查 | 瀏覽器 Extension（JS） | 針對 claude.ai 網頁版用量的工具列徽章 | therohanparmar 版本強調「零 API key、零帳號、純本機」，逼近上限前主動彈出桌面提醒（desktop alert）而非只被動顯示 |
| 21 | WorkerW 桌面釘選技術參考（electron-wallpaper、DeskX-Wallpaper-Engine、Rainpaper、3939LiveWallpaper、Wallpainter） | https://github.com/robinwassen/electron-wallpaper ; https://github.com/Felix-au/DeskX-Wallpaper-Engine ; https://github.com/immortaldigital/Rainpaper ; https://github.com/HatsuneMiku3939/3939LiveWallpaer ; https://github.com/Foohy/Wallpainter | 未查 | C++/C#/Node/Python 多語言 | 非用量監控專案，而是「如何把視窗釘到桌面圖示層」的技術參考實作集合 | 多個獨立、不同語言的實作都收斂到同一組 API 呼叫序列，可視為該技術路線的事實標準做法（見第 3 節） |

**分類補充**：# 3、13、19 三者與使用者的需求形狀最接近（多帳戶聚合代理、電子式浮動 widget、Windows 原生 widget 板），特別值得精讀原始碼而非只看 README。

---

## 2. 創意菜單（逐條附出處，無出處標「推測」）

### 2.1 視覺呈現的花招

- **像素風桌寵（pixel art）鏡射官方用量面板** — renatoaug/claude-usage-monitor（https://github.com/renatoaug/claude-usage-monitor）
- **RPG 養成式桌寵：XP／五階進化／14 個成就／全球排行榜** — AgentPet（https://github.com/ntd4996/agentpet）
- **桌寵心情系統，依任務生命週期（running/completed/blocked）即時變化表情** — ai-usage-bar（https://github.com/HITLiuJiahao/ai-usage-bar）
- **agent 呼叫 API 期間，用量條做「心跳」脈動動畫** — ai-usage-meter（https://github.com/zoo3323/ai-usage-meter）
- **CPU 使用率驅動的逐格動畫寵物（可類比套用在 token 燒錢速度上）** — MenuPet（https://github.com/d8vela/MenuPet；原生設計是給 CPU 用量，套用到 token burn rate 是本報告的推論延伸，非原專案聲稱功能，故標「推測：可行但未見他人實作」）
- **配額重置時放彩帶（confetti）動畫慶祝** — CodexBar（https://github.com/steipete/CodexBar）
- **多供應商合併成單一選單列圖示＋切換器（Merge Icons）** — CodexBar（https://github.com/steipete/CodexBar）
- **K 線圖（蠟燭圖）風格呈現逐日用量走勢** — token-monitor（https://github.com/Javis603/token-monitor）
- **年度連續使用天數熱力圖（活動 streak heatmap）** — token-monitor（https://github.com/Javis603/token-monitor）
- **2D＋3D 等角視角的 contribution 熱力圖，並可匯出成分享用 PNG（深/淺主題）** — Tokdash（https://github.com/JingbiaoMei/tokdash）
- **配額視窗倒數計時進度條（subscription window bars with countdown timers）** — Tokdash（https://github.com/JingbiaoMei/tokdash）
- **靠邊自動隱藏、滑鼠移入才展開的「邊緣停靠」模式** — ai-usage-bar（https://github.com/HITLiuJiahao/ai-usage-bar）
- **macOS Touch Bar 常駐量表＋Notch 區 Live Activity**（Windows 無直接對應硬體，但概念可轉譯為「工作列縮圖預覽區小卡」）— ClaudeBar（https://github.com/tddworks/ClaudeBar）
- **Windows 原生工作列進入點＋Desktop Acrylic 面板，不用選單列圖示而用工作列文字/圖示直接讀出資訊** — WinWidgetBoard（https://github.com/CookPiu/WinWidgetBoard）
- **「火焰／燃燒」視覺隱喻的實際圖形化呈現**——所有調查到的專案都在文字/術語層面使用「burn rate」，但沒有一個專案把它畫成真正的火焰動畫或燃燒進度條圖形。標「推測：這是一個尚無人做的視覺空缺，可作為差異化賣點」。

### 2.2 預測與分析

- **P90（90 百分位）動態限額偵測，從歷史用量反推真實配額而非依賴官方公告數字** — Claude-Code-Usage-Monitor（https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor）
- **燒錢速度（burn rate）＋耗盡時間預測，多 session 消耗模式分析** — Claude-Code-Usage-Monitor（https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor）
- **配額重置感知的步調建議（reset-aware pacing）與到達上限時凍結顯示行為** — Claude-Code-Usage-Monitor（https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor）
- **用量「快速下降」突波偵測（而非單純固定門檻）** — BurnRate（https://github.com/RichardODonoghue/burnrate）
- **cache 命中率統計與逐 session 的 prompt 細節分析** — token-monitor（https://github.com/Javis603/token-monitor）
- **每小時花費曲線（hourly spend curve）** — WinWidgetBoard（https://github.com/CookPiu/WinWidgetBoard）
- **按專案/任務/模型分別歸因成本** — Tokdash 的 session explorer（https://github.com/JingbiaoMei/tokdash）；codeburn 按 task/model/tool/project 拆分（https://github.com/getagentseal/codeburn）
- **多台機器（WSL／macOS／其他裝置）用量聚合＋逐機比較視圖** — Tokdash（https://github.com/JingbiaoMei/tokdash）
- **官方 OpenTelemetry 遙測直接接 Prometheus/Grafana，取得 commit 數、PR 數、程式碼增減行數等「工程產出」指標而不只是 token 數字** — claude-code-metrics-prometheus（https://github.com/rockdarko/claude-code-metrics-prometheus）、claude-code-otel（https://github.com/ColeMurray/claude-code-otel）
- **Robot 模式輸出結構化 JSON/Markdown，讓其他 AI agent 可以「讀懂自己還剩多少額度」再決定要不要繼續跑** — caut（https://github.com/Dicklesworthstone/coding_agent_usage_tracker）

### 2.3 互動與通知

- **多道門檻（75/50/25/10/5%）各只警一次的 Discord/Telegram webhook 告警** — codex-usage-monitor（https://github.com/en4ble1337/codex-usage-monitor）
- **監控腳本回傳語意化 exit code（0=ok／10=近上限／11=已到上限／20=無法判定／30=無資料或設定錯誤）供其他自動化腳本判斷分支** — Claude-Code-Usage-Monitor（https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor）
- **Discord Rich Presence 廣播每日用量（把用量狀態變成社交展示）** — token-monitor（https://github.com/Javis603/token-monitor）
- **agent 需要人工輸入時，選單列圖示變色（橘色）提示，並可搭配系統通知與可切換的音效提醒** — AgentPet（https://github.com/ntd4996/agentpet）
- **長時間連續編碼後的休息提醒（break reminder）** — AgentPet（https://github.com/ntd4996/agentpet）、ai-usage-bar（https://github.com/HITLiuJiahao/ai-usage-bar）
- **內建供應商狀態頁監控（Claude/OpenAI/Cursor/DeepSeek 官方 status page），把「服務本身掛了」跟「我的額度用完了」分開顯示，避免使用者誤判** — token-monitor（https://github.com/Javis603/token-monitor）
- **配額歸零前逼近上限時，瀏覽器擴充直接跳桌面通知（desktop alert），不必開著網頁分頁盯著看** — therohanparmar/claude-usage-tracker（https://github.com/therohanparmar/claude-usage-tracker）

### 2.4 多帳戶／多供應商聚合

- **代理層做多 OAuth 帳戶負載平衡，且刻意只用 session-based 策略——因為 round-robin/加權策略會觸發 Claude 反濫用系統導致封號**（這是一個「別人踩過坑」的重要負面教訓，值得在設計多帳戶輪替邏輯時參考）— ccflare（https://github.com/snipeship/ccflare）
- **`--data-paths` 可指定多組獨立資料夾分開統計，避免不同帳戶的用量被誤合併** — Claude-Code-Usage-Monitor（https://github.com/Maciek-roboblog/Claude-Code-Usage-Monitor）
- **單一選單列圖示合併顯示多供應商/多帳戶，內建切換器（不用開多個視窗）** — CodexBar（https://github.com/steipete/CodexBar）
- **多帳戶一鍵切換，且憑證重用既有 CLI/瀏覽器 session（不必另外登入、不必自行保存新密碼）** — ClaudeBar（https://github.com/tddworks/ClaudeBar）、CodexBar（https://github.com/steipete/CodexBar）
- **Server-Sent Events 做多裝置即時同步，讓同一組帳戶在不同電腦上的 widget 保持一致** — token-monitor（https://github.com/Javis603/token-monitor）

### 2.5 匯出與整合

- **CSV/JSON 匯出明確針對 Obsidian（筆記）與 Grafana（監控）兩種下游工具設計欄位** — token-monitor（https://github.com/Javis603/token-monitor）
- **可分享連結三段式隱私分級：純連結私享／公開展示牆／可選是否包含實際指令文字** — sniffly（https://github.com/chiphuyen/sniffly）
- **熱力圖一鍵輸出成分享用 PNG（深色/淺色雙版本）** — Tokdash（https://github.com/JingbiaoMei/tokdash）
- **PWA 打包，可「安裝」到手機當作行動儀表板** — Tokdash（https://github.com/JingbiaoMei/tokdash）
- **用 Cloudflare Worker 架設無伺服器的個人同步 hub，不必自架後端** — token-monitor（https://github.com/Javis603/token-monitor）
- **用 Tailscale Serve 做私人遠端存取儀表板，不對外開放公網埠** — Tokdash（https://github.com/JingbiaoMei/tokdash）
- **官方 OTel 遙測直通 Prometheus + Grafana，等於免費得到整套告警規則、多維度查詢、歷史保存的可觀測性基礎設施，而不必自己刻資料庫** — claude-code-metrics-prometheus（https://github.com/rockdarko/claude-code-metrics-prometheus）

---

## 3. Windows 桌面透明 Widget 技術路線比較

> 核心技術命題拆成兩層：(a) **視覺透明**（背景不擋住桌面）與 **點擊穿透**（滑鼠事件穿過去點到底下的圖示/視窗）；(b) **釘在桌面底層**——這需要額外的 Win32 hack，與「一般的 always-on-top 懸浮視窗」是兩回事，因為 always-on-top 只能疊在其他視窗「之上」，被全螢幕應用或按 Win+D「顯示桌面」時仍會被蓋住或隱藏；真正「釘在桌面」是把視窗塞進 `WorkerW`，變成跟桌布同一層，Show Desktop 也不會蓋住它，但代價是它會被任何一般視窗（包含最大化視窗）蓋住，因為它現在比所有應用程式視窗都低。兩種定位互斥，需依需求選一種或做成可切換模式。

### 3.0 共同技術基礎：WorkerW 釘桌面 hack（確認的事實）

多個獨立、不同語言的開源實作（C++/CodeProject 文章、C#/3939LiveWallpaper、C#/Wallpainter、Python/Rainpaper、Node 原生模組/electron-wallpaper、Node 原生模組/DeskX-Wallpaper-Engine）都收斂到同一套步驟，可視為事實標準做法：

1. `FindWindow(L"Progman", NULL)` 找到 Program Manager 視窗。
2. 對它送出未公開文件化的訊息 `SendMessageTimeout(progman, 0x052C, 0, 0, SMTO_NORMAL, 1000, &result)`，觸發 Progman 生出一個新的 `WorkerW` 視窗。
3. 用 `EnumWindows` 遍歷頂層視窗，找出類別名稱為 `WorkerW` 且底下含有 `SHELLDLL_DefView` 子視窗的「那一個」（會出現兩個 `WorkerW`，一個裝桌面圖示，另一個是空殼——要抓的是空殼那個，通常是含 `SHELLDLL_DefView` 者的下一個兄弟視窗）。
4. 用 `SetParent(hYourWindow, workerw)` 把自己的視窗過繼給這個 `WorkerW`，視窗即落在桌布層、圖示層之下（或依實作落在圖示層與桌布層之間）。
5. 若要逐像素透明＋點擊穿透，疊加 `WS_EX_LAYERED`（配合 `UpdateLayeredWindow` 做per-pixel alpha）與 `WS_EX_TRANSPARENT`（點擊穿透）擴充樣式；若仍要在特定區域接收滑鼠事件，改用全域鉤子 `WH_MOUSE_LL`/`WH_KEYBOARD_LL` 自行判斷座標再決定要不要處理，而不是依賴視窗本身的命中測試。

參考來源：https://www.codeproject.com/Articles/856020/Draw-Behind-Desktop-Icons-in-Windows-plus （文章正文本次 WebFetch 抓取為空白，以下方兩個獨立原始碼倉庫交叉驗證同一組 API 序列）；https://github.com/HatsuneMiku3939/3939LiveWallpaer/blob/master/3939LiveWallpaper/Program.cs ；https://github.com/Foohy/Wallpainter/blob/master/Wallpainter/WinAPI.cs ；https://github.com/robinwassen/electron-wallpaper ；https://github.com/Felix-au/DeskX-Wallpaper-Engine ；https://github.com/immortaldigital/Rainpaper

已知風險（推測，依 Microsoft Q&A 討論串佐證，非官方保證）：`0x052C` 是未公開文件化訊息，理論上可能隨 Windows 版本更動行為；多個獨立 repo 仍在 Windows 11 上回報可用，但沒有官方保證長期穩定。

### 3.1 技術路線比較表

| 路線 | 逐像素真透明 | 點擊穿透 | 釘桌面底層（存活過 Show Desktop） | 資源佔用 | 開發難度 | 備註 |
|---|---|---|---|---|---|---|
| **Electron** | 可以：`transparent: true` + `frame: false`（DWM 合成，Windows 上表現穩定） | 可以：`win.setIgnoreMouseEvents(true, { forward: true })`，可動態切換、可用 `forward` 選項做局部穿透 | 不是內建功能，需另掛原生模組（如 `electron-wallpaper`／自行寫 WorkerW addon）做 3.0 節的 hack；純 Electron API 本身無此能力 | 高：idle 約 100–200MB+ RAM，安裝包 120–200MB（因為整包 Chromium+Node） | 低：純 Web 技術，動畫/像素風/拖曳互動生態最成熟，最適合做 2.1 節那些花俏視覺 | 來源：https://www.electronjs.org （API 名稱經多篇技術文章與 Electron issue 交叉確認，如 https://github.com/electron/electron/issues/11830 ）；資源數字來源：https://rustify.rs/articles/rust-tauri-vs-electron-2026 、https://www.pkgpulse.com/guides/electron-vs-tauri-2026 |
| **Tauri v2** | 可以：`tauri.conf.json` 的 `"transparent": true` + `"decorations": false` | 可以：`setIgnoreCursorEvents()`（Rust 端 `set_ignore_cursor_events` / JS 端對應 API），但因架構限制通常要自行依滑鼠座標輪詢切換，而非天生逐像素 alpha 命中測試 | 同 Electron，非內建，需自寫 Rust FFI 呼叫 `windows` crate 做 3.0 節 hack；Rust 天生適合直接呼叫 Win32 API，摩擦力比 Electron 原生模組低 | 低：idle 約 30–50MB RAM，安裝包 3–10MB | 中：需要 Rust 後端＋WebView 前端雙棲，無框架（`data-tauri-drag-region` 屬性）情況下要自己做拖曳區；wallpaper-hack 現成套件比 Electron 生態少 | 來源：https://v2.tauri.app/reference/javascript/api/namespacewindow/ ；技術文章：https://dev.to/devrayat000/building-a-transparent-drag-and-drop-shelf-for-windows-with-tauri-the-engineering-war-stories-3c8c ；資源數字同上 Tauri vs Electron 比較文章 |
| **WPF（.NET）** | 可以：`AllowsTransparency="True"` + `WindowStyle="None"`，逐像素透明穩定 | 可以但要 P/Invoke：`SetWindowLong(hwnd, GWL_EXSTYLE, WS_EX_TRANSPARENT \| WS_EX_LAYERED)`；純 XAML 層面也可用 `IsHitTestVisible="False"` 做局部元素穿透 | 同 3.0 節 hack，C# 對 Win32 P/Invoke 最直覺，多個現成 C# 參考實作（3939LiveWallpaper、Wallpainter）可直接抄 | 低：.NET 原生，通常數十 MB 級 | 中：需要熟悉 WPF/XAML，但這是「Windows 原生度」與「WorkerW 摩擦力最低」的組合，且社群已有多份現成 C# 範例 | 來源：https://tvc-16.science/mica-wpf.html ；https://github.com/dotnet/wpf/issues/8545 ；WorkerW C# 範例同 3.0 節 |
| **WinUI 3** | 可以但較受限：靠 `SystemBackdrop`／`DwmEnableBlurBehindWindow` 搭配全透明 `ICompositionSupportsSystemBackdrop` 色刷 | **明確較弱**：因為 WinUI 3 用 Composition／Direct3D swapchain 渲染，視窗本身「看不到」自己畫的內容，`WS_EX_TRANSPARENT` 在 DWM 合成下不生效，逐像素點擊穿透缺乏官方直接支援途徑 | 技術上仍可用同一套 WorkerW hack（WinWidgetBoard 即為 C++/C# 混合實作），但更適合做「面板」而非「逐像素穿透 HUD」 | 低：.NET/WinRT 原生 | 高：學習曲線最陡，且點擊穿透這個關鍵需求上有已知架構限制 | 來源：https://github.com/microsoft/microsoft-ui-xaml/discussions/10746 ；https://learn.microsoft.com/en-us/answers/questions/1418063/winui3-semi-transparent-window-click-through-windo ；實際案例：WinWidgetBoard（https://github.com/CookPiu/WinWidgetBoard）選擇自建 Win32 工作列進入點＋WinUI3 面板混合架構，而非純 WinUI3 覆蓋層，可視為對此限制的間接佐證（推測：此為 WinWidgetBoard 作者未明講但可能的設計動機） |
| **Rainmeter skin** | 原生支援，skin 本身就是透明合成的 | 原生支援：skin 設定 `ClickThrough=1` | **做不到「畫在圖示後面」**：Rainmeter 官方論壇明確表示，Windows 沒有穩定支援的 API 讓第三方畫在桌面圖示層之下，官方不會做這個 hack；Rainmeter 只能疊在桌布之上、一般視窗之下的中間層，Show Desktop 時的行為依版本設定而異 | 最低：C++ 原生常駐程式，一個 Rainmeter 進程服務所有 skin | 低（若只要簡單版面）到中（若要複雜互動邏輯，需學 Rainmeter 自己的 INI 語法/Lua 外掛，還要自己寫資料來源腳本餵 WebParser 讀本機 JSON） | 來源：https://forum.rainmeter.net/viewtopic.php?t=12760 （官方立場：「不會 hack 進畫在圖示後面」）；https://docs.rainmeter.net/manual/getting-started/using-rainmeter/ 。**限制**：非獨立應用，使用者必須先裝 Rainmeter，較不適合「打包成單一產品發布」的目標 |
| **Windows 11 Widgets Board（官方平台）** | 平台限定：內容用 Adaptive Cards 卡片渲染，不是自由繪製的透明視窗 | 不適用：它活在 Win+W 滑出面板或工作列「更多小工具」列裡，不是常駐透明覆蓋層 | **不適用**：官方平台的呈現位置就是 Widgets Board 面板本身，不是「釘在桌面」，使用者要主動開啟面板才看得到，不符合「always-on-desktop」需求 | 低（面板未開啟時幾乎無佔用），但因為不是常駐視覺元件，跟需求形狀不合 | 低（如果只要卡片式資訊），但功能被 Adaptive Cards 綁死，且僅限「已封裝的 Win32 app」才能註冊 | 來源：https://www.xda-developers.com/windows-11-25217-dev-channel-third-party-widgets/ ；https://xakpc.dev/widgets-service/ 。**結論**：不建議作為主要呈現層，最多做成「附加集成點」（例如同時也提供一張 Widgets Board 卡片，但常駐透明 widget 走別的技術路線） |

### 3.2 技術路線建議（品味判斷，已標註信心）

- 若優先項是「資源佔用低＋可長期背景常駐＋仍有一定開發效率」：**Tauri v2** 是本次調查中最平衡的選擇；WorkerW hack 需要自己動手接 Rust `windows` crate，但已有 C#/C++ 版本可以逐行對照移植邏輯。信心：中高，理由可檢查（資源數字、API 名稱均有來源），但「Rust FFI 接 WorkerW 的實際順暢度」未實測，屬推論。
- 若優先項是「開發速度快、想做大量像素動畫/桌寵擬人化這類高創意內容」：**Electron** 生態最成熟（`setIgnoreMouseEvents` 的 `forward` 選項對做「只有寵物身體區域可點、其餘穿透」這種效果特別方便），代價是常駐背景記憶體最高，需要使用者接受這個取捨。
- 若優先項是「最道地 Windows 原生體感、要用 Mica/Acrylic 這類系統級視覺語言、且未來想深度整合工作列/通知中心」：**WPF（而非 WinUI 3）** ——WinUI 3 的點擊穿透架構限制是本次調查唯一一個「明確技術短板」，不建議選它做這種 HUD 型 widget。
- **Rainmeter 不建議**作為主線技術，因為（a）官方明確不支援真正的「畫在圖示層後面」，（b）需要使用者另外安裝 Rainmeter 才能用你的作品，不利於做成獨立可分發的產品。
- **Windows 11 Widgets Board 不建議**作為主要呈現層，理由見上表，僅可考慮作為附加集成點。

以上路線選擇屬品味/架構取捨判斷，非唯一正解；建議實際動手前先用 Tauri v2 或 WPF 各花 1–2 小時做一個「WorkerW + 透明 + 點擊穿透」的最小原型驗證可行性，再決定主線。

---

## 4. 誠實條款：本報告的限制

- 多數專案的 star 數字**查不到精確值**——WebSearch 回傳的是搜尋引擎快取的頁面片段，同一個 repo 在不同來源顯示的數字彼此矛盾（例如 ccusage 在 13.6k–14.6k 之間浮動、ccflare 在 700–1000 之間浮動），本報告一律標「推測」並註明浮動區間，未逐一開啟 repo 頁面核實精確數字；核實過的只有 Claude-Code-Usage-Monitor（8.7k）與 sniffly（1.3k），因為 WebFetch 直接讀到了頁面上的數字。
- `codeproject.com` 的 WorkerW 技術文章本次 WebFetch 抓取結果為空白（可能是該站對自動化抓取的反爬蟲機制），因此該技術點改用另外 4 個獨立原始碼倉庫（3939LiveWallpaper、Wallpainter、electron-wallpaper、DeskX-Wallpaper-Engine）交叉驗證，未直接引用 CodeProject 原文文字。
- 「火焰/燃燒視覺化」「CPU 動畫寵物套用到 token burn rate」兩條創意是本報告基於調查素材做的**推論延伸**，並非直接來自某個專案的既有功能，已在條目中明確標註「推測」。
- Rust FFI 呼叫 WorkerW hack 的實際順暢度、以及 0x052C 訊息在最新 Windows 11 build 上的長期穩定性，均**未實測**，僅依現有多篇獨立來源交叉佐證其「目前可行」，不代表「保證長期可行」。
- 未涵蓋的範圍：本次未深入比較 Flutter Desktop、Qt/QML、或 AutoHotkey 等其他桌面技術路線（使用者原始要求的四條路線已完整比較，額外路線僅在 Electron/Tauri 比較文章中被提及一筆帶過，未單獨查證）。
