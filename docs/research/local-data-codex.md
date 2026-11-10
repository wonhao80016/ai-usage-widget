# Codex CLI 本機用量資料勘查（2026-09-15，親自實地查驗）

> 範圍：`C:\Users\wonha\.codex`（OpenAI Codex CLI 的 CODEX_HOME）。全程唯讀，
> sqlite 一律先複製到 scratchpad 再開啟，未對任何原始檔案寫入。
> 本檔取代／校正先前 `local-data-codex-pass1.md` 的未複核項目（見文末「與 pass1 的差異」）。

## 結論（先講結果）

1. **即時 rate limit 可以從本地檔案讀到**，且是**唯一**來源：`sessions\**\rollout-*.jsonl`
   每個事件流裡的 `event_msg` → `payload.type=="token_count"` → `payload.rate_limits`。
   沒有獨立的 rate-limit 快照檔，sqlite 裡也沒有任何 `rate_limit`/`window`/`reset` 欄位。
2. **累計 token 用量**另有一份結構化正本：`state_5.sqlite` 的 `threads` 表，
   一個 thread 一列，`tokens_used`（INTEGER，累計）、`model`、`cwd`、`created_at_ms` 等
   可直接 SQL 查詢，不必逐檔解析 jsonl。
3. **多帳戶在資料上無法自動辨識**：`auth.json` 只存一組目前登入的 OAuth token
   （含 `tokens.account_id`），整個 `.codex` 目錄下（含全部 446 個 session 檔、6 個
   sqlite、config.toml）**沒有任何一處**把 `account_id` 寫進 session/用量資料。
   切帳號＝覆蓋 `auth.json`，舊 session 的 rate limit／tokens_used 歷史無法回溯歸屬到
   「哪個帳號」——唯一佐證：同一目錄的歷史 session 裡 `plan_type` 曾經是
   `pro`（4–5月）→`plus`（8/18–8/20）→`pro`（現在），這在同一帳號身上不太可能無故來回切換，
   顯示這個 `.codex` 目錄實際上已經被多個帳號共用過，且資料完全混在一起、無欄位可分流。
4. Codex CLI 本身**沒有原生多帳戶／多 profile 機制**：`config.toml` 沒有
   `[profiles.*]`、`[model_providers.*]` 之類的帳號切換區段（只有 `[projects.'<path>']`
   信任清單與少數全域設定）。要讓儀表板支援多帳戶，只能靠外部手段：
   要嘛使用者用不同的 `CODEX_HOME` 環境變數切帳號（那會是完全獨立的兩個目錄，儀表板可以
   分開監控），要嘛在同一目錄下切換時由儀表板自己在每次偵測到 `auth.json.tokens.account_id`
   變化時，把當下最新的 session/rate-limit 數據打上時間戳記歸檔，事後仍分不出「切換前那幾天
   混在一起的舊 session 屬於哪個帳號」。
5. `session_index.jsonl`、`history.jsonl` 都**不含**任何用量或帳號欄位，對儀表板沒用。

---

## 資料來源 → 可得欄位 → 更新頻率 → 能否區分帳戶（對照表）

| 資料來源 | 可得欄位 | 更新頻率 | 能否區分帳戶 |
|---|---|---|---|
| `sessions\YYYY\MM\DD\rollout-*.jsonl` 的 `token_count` 事件 | `rate_limits.primary/secondary.{used_percent,window_minutes,resets_at}`、`rate_limits.plan_type`、`rate_limits.credits`、`info.total_token_usage`／`last_token_usage` 各六個 token 欄位、`model_context_window` | 每個 assistant 回合結束寫一筆（同檔可有數十筆） | 否，欄位裡完全沒有 account_id |
| `sessions\...` 的 `token_usage_record` 事件 | 與上述 `total_token_usage`/`last_token_usage` 同構的 `usage`/`turn_token_usage`/`thread_token_usage`，另加 `thread_id`/`turn_id`/`response_id` | 同上 | 否 |
| `sessions\...` 的 `session_meta` 事件 | `session_id`、`cwd`、`originator`、`cli_version`、`model_provider` | 每個 session 檔開頭一筆 | 否 |
| `state_5.sqlite`→`threads` 表 | `id`,`tokens_used`(累計),`model`,`model_provider`,`cwd`,`reasoning_effort`,`cli_version`,`created_at_ms`,`updated_at_ms`,`archived`,`git_sha`,`git_branch`,`originator`,`project_id` | 每次 thread 更新時同步（近即時） | 否，schema 裡沒有 account 欄位 |
| `state_5.sqlite`→`remote_control_enrollments` | 有 `account_id` 欄位 | 目前 0 筆（未啟用「遠端遙控」功能） | 該功能若啟用理論上可以，但與一般 CLI 用量無關 |
| `auth.json` | `auth_mode`、`tokens.account_id`、`tokens.{id_token,access_token,refresh_token}`、`last_refresh` | 每次登入/refresh 覆寫，**只存目前這一組** | 是（僅目前登入的那一個帳號，且會被下一次登入覆蓋） |
| `config.toml` | 全域設定＋`[projects.'<path>']` 信任清單 | 使用者手動改或 CLI 寫入 | 否，無 profile/帳號區段 |
| `session_index.jsonl` | `id`,`thread_name`,`updated_at` | 部分 session（51/446，僅特定來源）才寫入 | 否 |
| `history.jsonl` | `session_id`,`ts`,`text`(使用者輸入原文) | 每次使用者輸入 | 否 |
| `logs_2.sqlite`,`thread_history_1.sqlite`,`goals_1.sqlite`,`queue_1.sqlite`,`memories_1.sqlite` | 內部除錯 log／對話內容正規化／目標追蹤（`token_budget`/`tokens_used`但空表）／佇列／記憶 | 依功能而定 | 否，全部沒有 account 欄位 |

---

## 1. `sessions\` 與 `archived_sessions\`

### 目錄結構

- `sessions\`：`YYYY\MM\DD\rollout-<ISO時間戳>-<uuid>.jsonl`，三層日期分層，**確認**。
  實測：446 個 `.jsonl`，總計約 2,213,315 bytes（≈2.1 MB），時間跨度 2026-03-14 ～ 2026-09-11
  （最新檔 `sessions\2026\09\11\rollout-2026-09-11T18-27-20-01a09001-ea88-7242-b46d-f474bcd78715.jsonl`，
  mtime 對應 2026-09-11 10:34 UTC）。
- `archived_sessions\`：扁平、無日期分層，目前只有 1 個檔（
  `rollout-2026-08-21T09-39-47-01a021f9-6643-7a63-97e4-f58bf75e00da.jsonl`，328,494 bytes）。

### 取樣檔：`sessions\2026\09\11\rollout-2026-09-11T18-27-20-...jsonl`（109 行，199,390 bytes）

**出現過的頂層 `"type"` 值**（`grep -o '"type":"[a-zA-Z_]*"' | sort -u`）：
`response_item`、`session_meta`、`event_msg`、`token_usage_record`、`turn_context`。
每個 event 都是 `{"timestamp":...,"ordinal":...,"type":<上述之一>,"payload":{...}}` 的外殼；
`payload` 內部再自帶一個 `type`（見下）。`response_item.payload` 內另外還有
`message`/`reasoning`/`function_call`/`function_call_output`/`custom_tool_call`/
`custom_tool_call_output`/`encrypted_content` 等 item 型別，及巢狀的 `AgentMessage`/
`SubAgentActivity`/`UserMessage`/`Text`/`input_text`/`output_text`/`model`/
`inter_agent_communication_metadata`/`item_completed`/`world_state`/`disabled` 等內部標記。

**`event_msg.payload.type` 值**：
`agent_message`、`custom_tool_call`、`custom_tool_call_output`、`function_call`、
`function_call_output`、`item_completed`、`message`、`reasoning`、`task_complete`、
`task_started`、`thread_settings_applied`、**`token_count`**。

較舊的 archived 樣本（`archived_sessions\rollout-2026-08-21T09-39-47-...jsonl`）額外出現
`turn_aborted`；`credits` 欄位在該檔是 `null`，較新樣本已是實際物件——**schema 隨 CLI 版本
演進，實作時每個子欄位都要當作可能為 `null` 處理**。

### 關鍵事件 1：`token_usage_record`（`response_item` 的一種，逐輪寫入）

```
payload.type = "token_usage_record"
payload.thread_id / turn_id / session_id / root_turn_id / response_id : string
payload.usage:              { input_tokens, cached_input_tokens, cache_write_input_tokens,
                               output_tokens, reasoning_output_tokens, total_tokens }  # 本次 API 呼叫
payload.turn_token_usage:   同上六欄                                                    # 本輪累計
payload.thread_token_usage: 同上六欄                                                    # 整個 thread 累計
```

### 關鍵事件 2：`event_msg` → `token_count`（含 rate limit，儀表板最重要的事件）

```
payload.type = "token_count"
payload.info.total_token_usage: { input_tokens, cached_input_tokens, cache_write_input_tokens,
                                   output_tokens, reasoning_output_tokens, total_tokens }
payload.info.last_token_usage:  同上六欄（僅本輪）
payload.info.model_context_window: int
payload.rate_limits:
  limit_id: string                    # 實測值 "codex"
  limit_name: string|null
  primary:   { used_percent: float, window_minutes: int, resets_at: unix_秒 } | null
  secondary: { used_percent: float, window_minutes: int, resets_at: unix_秒 } | null
  credits:   { has_credits: bool, unlimited: bool, balance: string } | null
  individual_limit: object|null
  spend_control_reached: object|null
  plan_type: string                   # 實測值 "pro" / "plus"
  rate_limit_reached_type: string|null
```

- **欄位名稱是 `resets_at`（unix 秒的絕對時間戳），不是 `resets_in_seconds`**——
  已對整個 `sessions\` 樹 grep 過 `resets_in_seconds`，零命中；`resets_at` 大量命中。
- `window_minutes` 實測出現過 `0`、`300`、`10080` 三種值。跨多筆同時出現的組合是
  `primary.window_minutes=300`（5 小時）＋`secondary.window_minutes=10080`（7 天／週），
  對應 Codex 的「5 小時」＋「每週」兩層額度窗。**最新（09/11）那筆樣本 `secondary` 是 `null`、
  `primary.window_minutes=10080`**——同一台機器不同時期的 rate_limits 形狀不完全一致，
  實作要用「若欄位存在就讀，不存在就跳過」而不是假設固定 schema。
- `plan_type` 實測出現 `"pro"` 與 `"plus"` 兩種值（見結論第 3 點的帳號推論）。
- 每個 assistant 回合結束都會重寫一筆；**要拿「目前」的 rate limit，取最新 mtime 的
  session 檔、從檔尾往回找最後一筆 `"payload":{"type":"token_count"`，不必整檔掃描**。

### `session_meta`（每檔第一行）

```
payload.session_id / id : string(uuid)
payload.cwd : string                     # 專案路徑，可用來分組
payload.originator : string              # 實測 "codex_vscode"
payload.cli_version : string             # 實測 "0.154.0-alpha.6.1"
payload.source : string                  # 實測 "vscode"
payload.model_provider : string          # 實測 "openai"
payload.base_instructions.text : string  # 系統提示全文，與用量無關
```
**沒有** `account_id`／email／`parent_thread_id` 欄位在 `session_meta` 本身（子 agent 的親代
關係是記在 `state_5.sqlite.threads.source` 的 JSON 字串裡，見下節）。

### `turn_context` / `thread_settings_applied`

含 `model`（如 `gpt-6-astra`）、`reasoning_effort`、`sandbox_policy`、`approval_policy`、
`cwd`、`workspace_roots`、`current_date`、`timezone`。無帳號、無 token 用量。

---

## 2. `session_index.jsonl`、`history.jsonl`

- `session_index.jsonl`：51 行（遠少於 446 個 session 檔，只涵蓋部分來源）。
  唯一 schema：`{"id":string,"thread_name":string,"updated_at":ISO8601}`。**不含用量／模型／帳號欄位**。
- `history.jsonl`：232,909 bytes。Schema：`{"session_id":string,"ts":unix秒,"text":string}`，
  `text` 是使用者輸入原文（含敏感內容，取樣時只讀了前 800 bytes 確認欄位名，未輸出內容）。
  **不含用量／帳號欄位**。

兩者對儀表板都沒有可用欄位。

---

## 3. sqlite 資料庫

### 方法（唯讀，可重現）

本機沒有 `sqlite3.exe`（`where.exe sqlite3` 找不到）；改用 **Node.js 內建的
`node:sqlite`（`node --experimental-sqlite`，Node v24.14.1）**，以
`new DatabaseSync(path, { readOnly: true })` 開啟。六個 sqlite 檔（含各自的
`-wal`／`-shm`，若存在）先用 `cp -p` 複製到
`C:\Users\wonha\AppData\Local\Temp\claude\...\scratchpad\sqlite_copies\`，
全程只對這份複製本操作，原始檔案僅執行 `cp` 未被開啟寫入。

### 各檔 table 清單與列數（實測）

| 檔案 | 大小 | table（列數） |
|---|---|---|
| `state_5.sqlite` | 10,010,624 bytes | `threads`(459)、`thread_spawn_edges`(338)、`thread_sections`(1)、`backfill_state`(1)、`rollout_migration_state`(1)，其餘（`projects`／`project_roots`／`project_idempotency_keys`／`remote_control_enrollments`／`thread_artifacts`／`thread_dynamic_tools`／`external_agent_config_imports`／`rollout_migration_skipped_rollouts`）均 0 筆 |
| `logs_2.sqlite` | 82,726,912 bytes | `logs`(29,489)：`id,ts,ts_nanos,level,target,feedback_log_body,module_path,file,line,thread_id,process_uuid,estimated_bytes`——純除錯 log，無 token 欄位 |
| `thread_history_1.sqlite` | 86,343,680 bytes | `thread_items`(16,397)、`thread_turns`(939)、`thread_history_projection_state`(447)、`thread_realtime_items`(0) |
| `goals_1.sqlite` | 32,768 bytes | `thread_goals`(0)：欄位含 `token_budget`/`tokens_used`/`status`，但**目前空表**（功能未產生資料）；`thread_goal_continuation_deferrals`(0) |
| `queue_1.sqlite` | 28,672 bytes | `queued_items`(0)、`queued_thread_revisions`(0) |
| `memories_1.sqlite` | 40,960 bytes | `jobs`(0)、`stage1_outputs`(0)：`usage_count`是記憶被引用次數，非 token |

### `state_5.sqlite` → `threads`（儀表板的結構化用量正本）

`PRAGMA table_info(threads)` 實測全部欄位：
`id, rollout_path, created_at, updated_at, source, model_provider, cwd, title,
sandbox_policy, approval_mode, tokens_used, has_user_event, archived, archived_at,
git_sha, git_branch, git_origin_url, cli_version, first_user_message, agent_nickname,
agent_role, memory_mode, model, reasoning_effort, agent_path, created_at_ms,
updated_at_ms, thread_source, preview, recency_at, recency_at_ms, history_mode, name,
is_pinned, thread_section_id, section_position, section_entered_at_ms, project_id,
originator, daybreak_enabled`

- `tokens_used`（INTEGER）＝該 thread 累計 total_tokens，與 rollout 檔內
  `thread_token_usage.total_tokens` 吻合（實測最新 thread `595139`，全表 459 筆，
  min 0、max 498,578,495、avg ≈3,980萬）。
- `cwd` 欄位**確實存在**（PRAGMA 直接列出，非推測）。
- `model` 欄位實測歷史分佈：`gpt-5.4`(1)、`gpt-5.5`(242)、`gpt-5.6-luna`(1)、
  `gpt-5.6-sol`(177)、`gpt-5.6-terra`(1)、`gpt-6-astra`(36)、`null`(1)。
- `model_provider` 全部 459 筆都是 `"openai"`——**在這台機器上從未接過其他 provider**，
  這欄位不能用來分帳號（同一 provider 字串，帳號差異體現不出來）。
- 子 agent（sub-thread）的親代關係記在 `source` 欄位（JSON 字串），例：
  `{"subagent":{"thread_spawn":{"parent_thread_id":"...","depth":1,"agent_path":"/root/verify_fix","agent_nickname":"Confucius"}}}`，
  沒有 account 相關資訊。
- **全表、全部欄位都沒有 `account_id`／email**。

### `remote_control_enrollments` 表

欄位含 `account_id`，但這是「行動裝置遠端遙控 Codex」功能用的，**目前 0 筆**（未啟用），
與一般 CLI 用量、rate limit 無關，不能當作多帳戶辨識用途。

### `thread_history_1.sqlite` → `thread_items`

`item_type` 分佈（16,397 筆）：`reasoning`(4878)、`agentMessage`(3887)、
`commandExecution`(3333)、`fileChange`(1696)、`subAgentActivity`(1007)、
`userMessage`(863)、`webSearch`(279)、`collabAgentToolCall`(250)、
`contextCompaction`(140)、`sleep`(57)、`mcpToolCall`(3)、`exitedReviewMode`(2)、
`enteredReviewMode`(2)。**沒有 `token_count`/`token_usage_record` 這類 item_type**——
token 用量沒有被鏡射進這張表，只活在 rollout jsonl 與 `threads.tokens_used` 兩處。

---

## 4. `auth.json`（4,005 bytes，欄位結構，值全部以型別/長度取代）

```json
{
  "auth_mode": "<string len=7>",
  "OPENAI_API_KEY": null,
  "tokens": {
    "id_token": "<string len=1774>",
    "access_token": "<string len=1769>",
    "refresh_token": "<string len=211>",
    "account_id": "<string len=36>"
  },
  "last_refresh": "<string len=30>"
}
```

- `auth_mode` 長度 7（推測為 `"chatgpt"`，未輸出實際值以策安全，但長度與該字串相符）。
- `tokens.account_id` 長度 36，與 UUID 格式吻合（推測是 UUID，未解碼確認）。
- **沒有** email 欄位；email 若存在應編碼在 `id_token`（JWT）的 claim 內，本次未解碼
  （解碼 JWT payload 屬於讀取憑證內容，超出「只回報欄位名稱結構」的授權範圍，故不做）。
- plan 類型不在 `auth.json`，但可從 rollout 的 `rate_limits.plan_type` 取得（見上）。
- 這個檔案**只存一組「目前登入」的 token**——沒有陣列、沒有 profile 分區，
  下一次登入（含切換帳號）會整檔覆寫，舊帳號的 `account_id` 就此從本機消失，
  無法從 `auth.json` 回溯歷史帳號。

---

## 5. `config.toml`（1,871 bytes，全部區段）

頂層鍵：`model`、`model_reasoning_effort`、`approvals_reviewer`、`service_tier`。

區段：
- `[windows]`（`sandbox = "elevated"`）
- `[projects.'<絕對路徑>']` × 22 筆，每筆只有 `trust_level = "trusted"`（專案信任清單，
  路徑本身不含帳號資訊）
- `[tui.model_availability_nux]`
- `[notice]`

**沒有** `[profiles.*]`、`[model_providers.*]` 或任何帳號切換區段。Codex CLI 文件上雖然
支援 `[profiles.*]` 語法，但**這台機器的 config.toml 從未配置過**，證實目前是單一帳號
單一 profile 的使用型態。

---

## 6. 全域 rate-limit 快照搜尋

對整個 `.codex`（排除 `sessions\`、`archived_sessions\` 這兩個對話內容目錄，因為裡面本來就
會命中大量事件）執行：

```
grep -ril "rate_limit\|usage_limit\|resets_in_seconds\|used_percent" . \
  --include="*.json" --include="*.toml" --include="*.jsonl"
```

**零命中**（`auth.json`、`config.toml`、`session_index.jsonl`、`history.jsonl`、
`models_cache.json`、`cap_sid`、`version.json` 都不含這些字串）。六個 sqlite 的
`PRAGMA table_info` 全欄位名稱裡也沒有任何 `rate_limit`/`window`/`reset`/`used_percent`
字樣。**結論：rate limit 快照只存在於 `sessions\` 下的 rollout jsonl 事件流，沒有第二份。**

---

## 7. 多帳戶問題（明確回答）

**如果使用者用兩個 ChatGPT/OpenAI 帳戶輪流用同一個 `CODEX_HOME`（預設
`C:\Users\wonha\.codex`）跑 Codex CLI：**

- **用量資料會混在一起，不會分開。** `sessions\` 下的所有 rollout 檔、
  `state_5.sqlite.threads`、`history.jsonl`、`session_index.jsonl`——沒有一個地方寫入
  `account_id`。事後無法用資料本身分辨某個 session 屬於哪個帳號，只能靠人工記得的
  時間區段去猜。
- **`auth.json` 會被整檔覆蓋。** 只存一組「目前登入」的 token（`auth_mode` +
  `tokens.{id_token,access_token,refresh_token,account_id}` + `last_refresh`），
  沒有陣列、沒有多筆並存的結構；下次登入另一個帳號會直接覆蓋掉這四個欄位，
  舊帳號的 `account_id` 從本機檔案系統消失（除非事先備份 `auth.json`）。
- **依據**：對 446 個 session 檔＋1 個 archived 檔全文 grep `account_id`，**零命中**；
  唯一出現 `account_id` 的地方是 `auth.json`（單一目前值）與 `state_5.sqlite` 的
  `remote_control_enrollments` 表（0 筆、且是行動裝置遠端遙控功能專用，非一般用量歸屬）。
  另外，這個 `.codex` 目錄的歷史 rollout 檔中，`rate_limits.plan_type` 實測出現過
  `"pro"`（2026-04～05）→`"plus"`（2026-08-18～08-20）→`"pro"`（2026-09，目前），
  同一帳號在短短兩年內方案等級無故來回切換的可能性低，更合理的解釋是**這個目錄
  過去就已經被不只一個帳號登入使用過**，而資料層完全沒有留下可回溯的分流欄位——
  這是「混在一起」這個結論的間接但具體的證據。
- **CLI 沒有原生多帳戶機制**（見第 5 節，`config.toml` 無 profile 區段）。實務上要讓
  同一台機器乾淨地支援多帳戶，只能靠外部隔離：幫每個帳號設定各自的 `CODEX_HOME`
  環境變數指向不同目錄（例如 `%USERPROFILE%\.codex-accountA`、
  `...\.codex-accountB`），儀表板再分別監控每個目錄——這樣新產生的 session／rate limit
  資料會天生分開，但**已經寫進現有單一 `.codex` 目錄的歷史資料無法回溯切分**。

**Rate limit 剩餘量能不能從本地檔案讀到？能。** 位置：任一 `sessions\YYYY\MM\DD\rollout-*.jsonl`
（取 mtime 最新者）裡，從檔尾往回找最後一筆 `"type":"event_msg"` 且
`payload.type=="token_count"` 的行，讀 `payload.rate_limits.primary/secondary.used_percent`
（以及 `window_minutes`、`resets_at`、`plan_type`、`credits`）。這是**唯一**來源，
其餘所有檔案（sqlite、`auth.json`、`config.toml`、`session_index.jsonl` 等）都查過，
零命中 rate limit 相關欄位（見第 6 節搜尋結果）。

---

## 與 pass1（`local-data-codex-pass1.md`）的差異

- pass1 標註「`threads` 表是否有 `cwd` 欄位待複核」——本次用 `PRAGMA table_info` 直接
  列出全部欄位，**確認 `cwd` 存在**。
- pass1 稱取樣時 `secondary` 皆為 `null`——本次擴大取樣範圍後，在較舊的 session
  （2026-04 附近）找到 `secondary` 非 null 的實例（`window_minutes:10080`），
  且與 `primary.window_minutes:300`（5 小時窗）成對出現，證實 Codex 的雙層 rate limit
  窗口設計（5 小時＋每週）。**最新樣本反而 `secondary` 是 `null`**——schema 隨版本演進，
  建議實作端把每個子欄位都當可選處理，不要假設固定形狀。
- pass1 用 Python 3.14.3 的 `sqlite3`；本次改用 Node 內建 `node:sqlite`，兩種方法
  互相獨立驗證，table/欄位清單結果一致。
- 本次新增：`plan_type` 歷史上出現 `pro`/`plus` 交替，作為「這個目錄已被多帳號共用」的
  具體佐證（pass1 未提及）；`resets_in_seconds` 已確認整樹零命中，欄位名是 `resets_at`。
