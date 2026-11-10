# Claude Code 本機用量資料勘查（2026-09-15）

> 勘查範圍：`C:\Users\wonha\.claude\` 全目錄 ＋ `C:\Users\wonha\.claude.json`。
> 方法：全程唯讀（`ls`/`find`/`head`/`tail`/`grep`/`node -e` 讀取），未修改任何檔案。
> 所有 JSON 範例的 value 已遮蔽為 `<redacted>`／`<uuid>`／型別名稱，只保留欄位名與結構。
> 環境備註：Bash 工具的 heredoc／`-e` 內聯字串在本環境會吃掉反斜線跳脫（同
> `rules/lessons.md` L14 記載的坑），故涉及 Windows 路徑的 node 腳本一律先用 Write
> 落成 `.js` 檔案再 `node 執行`，避免路徑被吃字。

## 結論先行

1. **最可靠的即時用量／額度來源是 `C:\Users\wonha\.claude.json` 的 `cachedUsageUtilization`**——
   它是 CLI 自己快取的 `five_hour`／`seven_day` 使用率與 `resets_at`，欄位與 statusline
   實際渲染用的即時資料（見下）同構，且在本次勘查時的 `fetchedAtMs` 幾乎等於現在時間，
   代表更新頻率是「session 進行中持續刷新」而非一天一次。
2. **有 rate limit 本地快照**，位置有二：(a) `.claude.json → cachedUsageUtilization`
   （靜態檔案，可輪詢讀取）；(b) Claude Code CLI 透過 `statusLine` hook 即時把
   `rate_limits.five_hour.used_percentage` / `rate_limits.seven_day.used_percentage` /
   `context_window.remaining_percentage` 以 JSON 餵給 `~/.claude/statusline-command.sh`
   （見 `statusline-helper.py`）——這是**即時 stdin 資料，目前沒有落地存檔**，儀表板要用
   的話得自己在 statusline 腳本裡加一行把收到的 JSON tee 到檔案。
3. **累積用量統計**在 `stats-cache.json`（每日 messageCount/sessionCount/toolCallCount
   ＋ `dailyModelTokens`／`modelUsage` 依模型分列 input/output/cache tokens），
   以及逐次對話的 `usage` 物件在每個 `projects/*.jsonl` 的 assistant 訊息裡（最細顆粒，
   含 `service_tier`、`cache_creation`、`thinking_tokens`）。
4. **多帳戶可以「辨識」但不會「自動分流」**：`.claude.json` 的 `oauthAccount` 與
   `cachedUsageUtilization` 都帶 `accountUuid`／`organizationUuid`，但它們是**單一物件**
   （不是陣列、不是以帳號為 key 的 map），且 `.credentials.json` 也只存一組 token——
   代表這台機器在任一時刻只認得「目前登入的那個帳號」。切換帳號會直接覆寫這兩個檔案，
   歷史對話 transcript（`projects/*.jsonl`）與彙總統計（`stats-cache.json`）裡完全沒有
   `accountUuid`／`organizationUuid` 欄位，所以無法事後回溯「這筆用量是哪個帳號打的」。
   唯一在單筆事件層級帶 `account_uuid`／`organization_uuid` 的地方是
   `telemetry/1p_failed_events.*.json`，但那只是**遙測提交失敗時的除錯殘留檔**，非常態
   存在、非全量覆蓋，不能當作可靠的分帳依據。
5. 若要做「多帳戶儀表板」，可行路徑是：儀表板自己在每次偵測到 `.claude.json` 的
   `oauthAccount.accountUuid` 變動時，把當下的 `cachedUsageUtilization` 快照連同
   `accountUuid` 一起記錄下來，自建一份「時間點 → 帳號 → 用量」的外部索引——
   Claude Code 本身不提供這個索引。

## 資料來源 → 可得欄位 → 更新頻率 → 能否區分帳戶

| 資料來源 | 可得欄位（節錄） | 更新頻率 | 能否區分帳戶 |
|---|---|---|---|
| `C:\Users\wonha\.claude.json` → `cachedUsageUtilization` | `five_hour`/`seven_day`.`utilization`(%)、`resets_at`、`limit_dollars`/`used_dollars`（本帳號多為 null）、`extra_usage`、`spend` | 高頻（本次觀測 `fetchedAtMs` ≈ 當下時間） | 是，內嵌 `accountUuid`，但檔案只存目前帳號一份 |
| `C:\Users\wonha\.claude.json` → `oauthAccount` | `accountUuid`、`organizationUuid`、`organizationName`、`organizationRole`、`organizationType`、`organizationRateLimitTier`、`billingType`、`emailAddress`（存在）、`accountCreatedAt`、`subscriptionCreatedAt` | 登入/切換帳號時寫入 | 是（單帳號快照） |
| `C:\Users\wonha\.claude.json` → `projects.<path>` | `lastCost`(USD)、`lastDuration`、`lastTotalInputTokens`/`OutputTokens`/`CacheCreationInputTokens`/`CacheReadInputTokens`、`lastModelUsage`（依模型分列含 `costUSD`）、`lastSessionId` | 每個 session 結束時更新，**只保留最後一次**，非累積歷史 | 否（不含 accountUuid） |
| statusLine stdin JSON（`statusline-helper.py` 讀取） | `rate_limits.five_hour.used_percentage`、`rate_limits.seven_day.used_percentage`、`context_window.remaining_percentage`、`model.display_name`、`cwd` | CLI 主動推送，即時 | 否（且目前未落地存檔，需自行加 log） |
| `stats-cache.json` | `dailyActivity[].{date,messageCount,sessionCount,toolCallCount}`、`modelUsage.<model>.{inputTokens,outputTokens,cacheReadInputTokens,cacheCreationInputTokens,costUSD}`、`dailyModelTokens[]`、`hourCounts`、`longestSession` | 每次啟動/退出重算（本次觀測 lastComputedDate=2026-09-14） | 否，全域彙總，不分帳號 |
| `projects\<project>\<sessionId>.jsonl`（逐條 assistant 訊息） | `message.usage.{input_tokens,output_tokens,cache_creation_input_tokens,cache_read_input_tokens,service_tier,cache_creation.{ephemeral_1h_input_tokens,ephemeral_5m_input_tokens},output_tokens_details.thinking_tokens,server_tool_use}`、`message.model`、`requestId`、`timestamp`、`sessionId`、`cwd`、`version`、`gitBranch`、`effort` | 每則訊息即時寫入 | 否，逐條掃過 529 個 jsonl／全量 grep 都沒有 `account_uuid`/`organization_uuid`/`userID`/`email` 欄位 |
| `history.jsonl` | `display`（輸入過的指令/訊息文字）、`project`、`sessionId`、`timestamp` | 每次輸入即時寫入 | 否 |
| `.credentials.json` | `claudeAiOauth.{scopes,subscriptionType,rateLimitTier,expiresAt,refreshTokenExpiresAt}` ＋ token（不可輸出） | 登入/refresh 時更新 | 單帳號（無 accountUuid 欄位本身，但與 `.claude.json.oauthAccount` 是同一顆帳號） |
| `telemetry\1p_failed_events.*.json` | `event_data.auth.{account_uuid,organization_uuid}`、`event_data.env.*`、`event_data.model`、`event_data.session_id` | 僅在遙測上報失敗時才寫入，本次只查到 2 個殘留檔 | 是（單筆事件層級），但非常態、不可靠 |
| `daemon-auth-status.json` | `{"status":"auth_required","since":<epoch ms>}` | 背景 daemon 認證狀態變化時 | 否 |
| `sessions\*.json`、`session-env\` | `pid`、`sessionId`、`cwd`、`status`（busy/idle）、`messagingSocketPath`；`session-env` 下只有 `sessionstart-hook-0.sh` 之類的 hook 腳本 | 即時（process 存活期間） | 否，純 process 中繼資料，無用量欄位 |

## 逐項勘查記錄

### 1. `C:\Users\wonha\.claude\projects\`

- 子目錄（每個對應一個工作目錄）：22 個（`find -maxdepth 1 -type d` 回報 23，含 `projects` 自身）。
- `.jsonl` 檔案總數：529 個。
- 總大小：321,479,089 bytes（約 306 MB）。
- 最新 mtime：本次 session 自己的檔案最新（`d--codebase-side-proj-ai-integrity-surface\...\subagents\agent-a80fb53b89d6ab5c8.jsonl`），
  排除本 session 後，最新是
  `d--codebase-Focal-Fp-Driver-v3\08377b41-6a7a-4162-a1ea-e74d27644499\subagents\agent-a75976bb5a4345b43.jsonl`
  （epoch ≈ 1789467920，2026-09-15 當日）。

取樣檔案：
`C:\Users\wonha\.claude\projects\d--codebase-Focal-Fp-Driver-v3\fc0aae50-83ff-4c86-9374-f55b60ce4242.jsonl`
（1,502,725 bytes）。

**頂層 key 出現頻次統計**（`grep -oE '"[a-zA-Z_]+":' file | sort | uniq -c`，只列與用量/帳戶判斷相關的）：

```
1421 "type"            474 "sessionId"       434 "content"
 413 "timestamp"        367 "version"         367 "uuid"
 367 "userType"         367 "parentUuid"      367 "gitBranch"
 367 "entrypoint"       367 "cwd"             364 "output_tokens"
 364 "input_tokens"     364 "cache_read_input_tokens"
 364 "cache_creation_input_tokens"            364 "cache_creation"
 254 "message"          182 "usage"           182 "model"
 182 "service_tier"     182 "requestId"       182 "effort"
 182 "output_tokens_details"                  182 "inference_geo"
 182 "server_tool_use"  182 "stop_reason"     182 "speed"
```

**assistant 訊息的 `usage` 物件實際結構**（redacted 範例，取自檔尾一則訊息）：

```json
{
  "usage": {
    "input_tokens": 2,
    "cache_creation_input_tokens": 1215,
    "cache_read_input_tokens": 288445,
    "output_tokens": 3671,
    "output_tokens_details": {"thinking_tokens": 2378},
    "server_tool_use": {"web_search_requests": 0, "web_fetch_requests": 0},
    "service_tier": "standard",
    "cache_creation": {"ephemeral_1h_input_tokens": 1215, "ephemeral_5m_input_tokens": 0},
    "inference_geo": "not_available",
    "iterations": [ "<...>" ],
    "speed": "standard"
  },
  "model": "claude-opus-5",
  "stop_reason": "end_turn",
  "requestId": "req_011CehyZeMmYSYzY5FLZy6Ua"
}
```

同一則訊息外層還帶：`sessionId`、`cwd`、`version`（如 `"2.1.259"`）、`gitBranch`、`entrypoint`
（如 `"claude-vscode"`）、`userType`（`"external"`）、`timestamp`（ISO8601）、`effort`（`"max"`）。

**帳戶識別欄位搜尋結果**：對整個檔案 `grep -oiE '"(userId|user_id|organization|org_id|orgId|account|subscriptionType|email|accountUuid|organizationUuid)[a-zA-Z]*":'`
**無任何命中**——確認 transcript jsonl 逐條訊息裡完全不含帳戶識別資訊。

### 2. 其餘單檔／目錄

- `stats-cache.json`（17,153 bytes，mtime 2026-09-15 10:32）：`version:5`、
  `lastComputedDate`、`dailyActivity[]`（date/messageCount/sessionCount/toolCallCount）、
  `modelUsage.<modelId>`（`inputTokens`/`outputTokens`/`cacheReadInputTokens`/
  `cacheCreationInputTokens`/`webSearchRequests`/`costUSD`/`contextWindow`/`maxOutputTokens`，
  本機觀測到 `claude-opus-4-8`、`claude-fable-5`、`claude-haiku-4-5-20251001` 三個
  modelId 各有一份）、`dailyModelTokens[]`（逐日再依模型分列）、`hourCounts`、
  `longestSession`、`firstSessionDate`、`totalSessions`、`totalMessages`。搜尋帳戶欄位
  （同上 pattern）**無命中**。
- `history.jsonl`（40,848 bytes，mtime 2026-09-15 15:14）：純輸入指令歷史，
  key 為 `display`/`pastedContents`/`timestamp`/`project`/`sessionId`/`type`/`id`/
  `contentHash`。無用量、無帳戶欄位。
- `daemon-auth-status.json`（48 bytes）：內容僅 `{"status":"auth_required","since":1788399377788}`。
  是背景 daemon 的認證健康狀態旗標，不是用量資料。
- `settings.json`（4,243 bytes）：CLI 設定本身（`model`、`effortLevel`、`permissions`、
  `statusLine`、`theme`、`autoUpdatesChannel`…），無用量、無帳戶欄位。
- `telemetry\`（2 個殘留檔，均為 `1p_failed_events.*.json`，Aug 28 留下）：
  每筆事件帶 `event_data.auth.{organization_uuid,account_uuid}`（36 字元 UUID 格式，
  已確認），以及 `event_data.env.*`（`platform`/`node_version`/`is_claude_ai_auth`/
  `version`/`arch`…）、`event_data.model`、`event_data.session_id`、`device_id`。
  這是唯一在**單筆事件層級**同時帶 model 用量脈絡與帳戶 UUID 的地方，但只在遙測上報
  失敗時才落地，屬偶發除錯殘留，不能當常態資料源。
- `sessions\`（如 `51880.json`）：`pid`/`sessionId`/`cwd`/`startedAt`/`version`/
  `entrypoint`/`status`(busy/idle)/`messagingSocketPath`——純 process 中繼資料。
- `session-env\<sessionId>\`：只放 `sessionstart-hook-0.sh` 之類的 hook 腳本檔，
  非用量資料。

### 3. rate limit 相關搜尋

`grep -ril "rate_limit|rateLimit|resets_at|resetsAt|five_hour|weekly_limit|quota|utilization" "C:\Users\wonha\.claude" --exclude-dir=projects --exclude-dir=shell-snapshots` 命中：

- `.credentials.json`（`rateLimitTier` 欄位，見下）
- `backups\.claude.json.backup.*`（5 份，`.claude.json` 的自動備份，內容結構與正本相同）
- `cache\changelog.md`、`plugins\...`（文件/程式碼提及 rate limit 字樣，非資料）
- `statusline-command.sh`、`statusline-helper.py`（見結論第 2 點）

**`C:\Users\wonha\.claude.json` → `cachedUsageUtilization`**（redacted 結構，型別化超過三層的值）：

```json
{
  "fetchedAtMs": 1789467792665,
  "accountUuid": "<uuid>",
  "utilization": {
    "five_hour": {
      "utilization": 49,
      "resets_at": "2026-09-15T10:40:00.473813+00:00",
      "limit_dollars": null, "used_dollars": null, "remaining_dollars": null, "locked_reason": null
    },
    "seven_day": {
      "utilization": 49,
      "resets_at": "2026-09-15T15:00:00.473834+00:00",
      "limit_dollars": null, "used_dollars": null, "remaining_dollars": null, "locked_reason": null
    },
    "seven_day_opus": null, "seven_day_sonnet": null, "seven_day_cowork": null,
    "extra_usage": {"is_enabled": false, "monthly_limit": null, "used_credits": null, "spend_limit_reached": false},
    "limits": ["<...三項清單，欄位含 kind/group/percent/severity/resets_at/scope/is_active>"],
    "spend": {"used": {"amount_minor": "number", "currency": "string", "exponent": "number"}, "percent": 0, "enabled": false}
  }
}
```

`five_hour`/`seven_day` 的 `utilization` 是百分比整數（本次觀測皆為 49），`resets_at` 是
ISO8601 時間戳——這組欄位與 statusline 顯示的 `5h X% · 7d Y%` 在語意上一致（statusline
走即時 stdin，這裡是同一份資料在檔案裡的快取）。

### 4. 多帳戶識別（逐項證據）

- `C:\Users\wonha\.claude\.credentials.json`：存在。結構
  `{"claudeAiOauth": {"accessToken","refreshToken","expiresAt","refreshTokenExpiresAt","scopes","subscriptionType","rateLimitTier"}}`——
  **單一物件**，同一時間只能存一組 token。（此檔含真實 token，本報告不重印其值。）
- `C:\Users\wonha\.claude.json → oauthAccount`：`accountUuid`(uuid)、`emailAddress`(存在)、
  `organizationUuid`(uuid)、`organizationName`、`organizationRole`(`admin`)、
  `organizationType`(`claude_max`)、`organizationRateLimitTier`(`default_claude_max_20x`)、
  `billingType`(`stripe_subscription`)、`accountCreatedAt`、`subscriptionCreatedAt`。
  同樣是**單一物件**，不是陣列。
- 交叉比對 `C:\Users\wonha\.claude\backups\.claude.json.backup.*`（5 份，時間戳
  1789467439114～1789467958110，即本次 session 期間的自動備份）：全部 5 份的
  `accountUuid`／`organizationUuid` 完全相同——這只證明「本次 session 內帳號沒變」，
  **不構成**「切換帳號後兩邊資料如何呈現」的直接觀測（本機這段時間沒有發生過帳號切換，
  無法實測切換瞬間的檔案行為，此點為結構推論，非親眼觀測到切換過程）。
- `C:\Users\wonha\.claude\projects\*.jsonl`：全量 grep 確認**不含**帳戶識別欄位（見上）。
- `stats-cache.json`：**不含**帳戶識別欄位。
- `telemetry\1p_failed_events.*.json`：**含** `account_uuid`/`organization_uuid`（單筆事件
  層級），但只在遙測上報失敗時產生，本機目前僅 2 個殘留檔（2026-08-28），不是穩定資料源。

**回答「兩個 Claude 帳號輪流用同一台機器，用量資料會分開還是混在一起」**：

會混在一起，而且沒有可回溯的分流欄位。依據：(a) `.credentials.json` 與
`.claude.json.oauthAccount`／`cachedUsageUtilization` 都是單一物件，換帳號登入會直接
覆寫這些檔案，不會保留前一個帳號的並存副本；(b) 承載逐條用量細節的
`projects/*.jsonl` 與彙總的 `stats-cache.json` 完全不帶 `accountUuid`/`organizationUuid`，
所以即使知道「某個時間點是哪個帳號在登入」，也無法用這些檔案本身把某一筆 token 用量
歸屬到特定帳號——同一台機器、不同帳號跑出來的對話記錄，在檔案結構上是無差別的。
`telemetry` 殘留檔雖然帶帳戶 UUID，但只在極少數失敗上報時出現，覆蓋率不足以支撐分帳。
**結論**：多帳戶儀表板若要分帳，必須自己在偵測到 `oauthAccount.accountUuid` 變化的當下
做時間戳標記，把「這段時間屬於帳號 X」的對應關係記在儀表板自己的資料庫裡，再用這個
外部索引去切分同時期讀到的 `cachedUsageUtilization`／`projects.<path>.last*` 快照；
無法對歷史 jsonl 做事後歸戶。

### 5. `C:\Users\wonha\.claude.json`

存在，89,574 bytes，2394 行（pretty-printed JSON），共 75 個頂層 key。與本任務相關的
頂層 key：`userID`（64 字元字串，觀察上更像裝置/安裝層級的匿名 ID，非帳戶 UUID——
**此為推測**，未找到明確文件說明其語意）、`oauthAccount`、`cachedUsageUtilization`、
`machineID`、`projects`（23 個專案路徑各自的設定與 `last*` 用量快照，見上表）。
`emailAddress`：**存在**（位於 `oauthAccount.emailAddress`，不在此重印其值）。

## 查過但未發現用量/帳戶資訊的路徑（供覆核）

- `C:\Users\wonha\.claude\jobs\`、`ide\`、`paste-cache\`、`downloads\`、`file-history\`、
  `plugins\`、`rules\`、`scripts\`、`skills\`、`shell-snapshots\`：僅瀏覽目錄結構
  （`ls`），未見與用量/帳戶相關的檔名或第一層 grep 命中，未逐檔深入解析（超出本次
  必查清單，若需要可另派查核）。
- `.last-cleanup`、`.last-update-result.json`：內容與版本更新/清理時間戳有關，
  與用量/帳戶無關（僅 ls 確認存在與大小，未列入正式欄位對照表）。
