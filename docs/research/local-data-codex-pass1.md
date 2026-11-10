# Codex CLI 本機用量資料勘查（第一輪，2026-09-15）

> 來源：背景勘查 agent 實地讀取 `C:\Users\wonha\.codex`（唯讀）。
> **狀態：已被取代。正本為同目錄的 local-data-codex.md（第二輪，327 行，經獨立複核）。**
> 本檔僅保留為第一輪原始記錄。第二輪已修正本檔兩處：
> (1) `threads.cwd` 欄位確認存在；
> (2) `rate_limits.secondary` 在較舊 session 中確有非 null 實例，對應 5 小時＋每週雙層視窗，
> 本檔「取樣時為 null」的描述會誤導。

## 結論

1. 歷史用量正本：`state_5.sqlite` 的 `threads` 表，一個 session 一列，含 `tokens_used` 累計值。實測 459 筆。
2. 即時 rate limit 唯一來源：`sessions\**\rollout-*.jsonl` 內的 `token_count` 事件，其 `payload.rate_limits` 物件。**沒有**任何獨立快照檔或 sqlite 欄位持久化這份資料。
3. 多帳戶：Codex CLI 目前無原生支援。`auth.json` 是單一帳號的 OAuth token 組，`config.toml` 沒有 `[profiles.*]` 之類的帳號切換區段。要多帳戶必須靠切換 `CODEX_HOME` 目錄。

## 1. Session 檔結構

- `sessions\`：按 `YYYY\MM\DD\` 三層分層，檔名 `rollout-<timestamp>-<uuid>.jsonl`。446 個檔，跨 2026-03-14 至 2026-09-11。
- `archived_sessions\`：扁平結構，僅 1 檔。
- `session_index.jsonl`：51 行，欄位 `id` / `thread_name` / `updated_at`。**不含 token 欄位**。
- `history.jsonl`：386 行，欄位 `session_id` / `ts`(unix 秒) / `text`(使用者輸入原文，敏感)。**不含 token 欄位**。

### rollout jsonl 的事件型別

取樣檔出現過的 payload `type`：`input_text`、`response_item`、`event_msg`、`token_usage_record`、`token_count`、`message`、`custom_tool_call`(+`_output`)、`item_completed`、`world_state`、`turn_context`、`task_started`、`task_complete`、`session_meta`、`reasoning`、`function_call`(+`_output`)。

### `token_count` 事件結構（關鍵）

```
payload.type = "token_count"
payload.info.total_token_usage:
  input_tokens, cached_input_tokens, cache_write_input_tokens,
  output_tokens, reasoning_output_tokens, total_tokens        # 皆 int
payload.info.last_token_usage:  # 同上六欄，僅本輪
payload.info.model_context_window: int
payload.rate_limits:
  limit_id: string              # 例 "codex"
  limit_name: string|null
  primary:   { used_percent: float, window_minutes: int, resets_at: unix_ts }
  secondary: object|null        # 取樣時為 null
  credits:   { has_credits: bool, unlimited: bool, balance: string }
  individual_limit: object|null
  spend_control_reached: object|null
  plan_type: string             # 例 "pro"
  rate_limit_reached_type: string|null
```

每個 assistant 回合都會重新寫一筆（取樣的 33 行檔案內出現 5 筆）。
取最新 session 檔尾端最後一筆即為當前 rate limit 狀態。

### `session_meta` 事件（每檔開頭）

欄位：`session_id`、`id`(thread id)、`parent_thread_id`、`cwd`(專案路徑，可用於分組)、
`originator`(如 `codex_vscode`)、`cli_version`、`model_provider`、`source.subagent.*`。
**不含 email / account_id。**

## 2. sqlite 資料庫

本機**沒有** `sqlite3.exe`。勘查方式：Python 3.14.3 內建 `sqlite3`，
以 `sqlite3.connect("file:<path>?mode=ro", uri=True)` 唯讀開啟，僅 SELECT。

| 檔案 | 大小 | 與用量的關係 |
|---|---|---|
| `state_5.sqlite` | 10 MB | **最關鍵**，見下 |
| `logs_2.sqlite` | 83 MB | 純除錯 log（`ts`/`level`/`target`…），無 token |
| `thread_history_1.sqlite` | 86 MB | 對話內容正規化儲存；token 埋在 `item_json` 內，無獨立欄位 |
| `goals_1.sqlite` | 32 KB | `thread_goals` 有 `token_budget`/`tokens_used`/`status`(含 `usage_limited`)，但**目前空表** |
| `queue_1.sqlite` | 29 KB | 任務佇列，無關 |
| `memories_1.sqlite` | 41 KB | `usage_count` 指記憶被引用次數，非 token |

### `state_5.sqlite` → `threads` 表（儀表板主要資料源）

欄位：`id`、`model`、`reasoning_effort`、`tokens_used`(INTEGER 累計)、`cli_version`、
`cwd`(**待複核**)、`git_sha`、`git_branch`、`git_origin_url`、`created_at`/`updated_at`(+`_ms`)、
`archived`、`archived_at`、`has_user_event`、`agent_nickname`、`agent_role`、
`model_provider`、`project_id`、`is_pinned`。

實測 459 筆，`tokens_used` 有實際非零值（觀察到 595139、8511334 等量級）。

其他表：`projects`(空)、`remote_control_enrollments`(含 `account_id` 欄位但 0 筆)、
以及 `backfill_state`、`external_agent_config_imports`、`project_idempotency_keys`、
`project_roots`、`thread_artifacts`、`thread_dynamic_tools`、`thread_sections`、
`thread_spawn_edges`、`rollout_migration_*`（均為內部用途）。

`thread_history_1.sqlite` 的 `thread_turns` 有 `duration_ms`/`started_at`/`completed_at`，
可做耗時分析。

## 3. `auth.json`（4005 bytes）

頂層結構（值全部省略）：

```
auth_mode: string          # "chatgpt"
OPENAI_API_KEY: null
tokens:
  id_token: string         # JWT，未解碼
  access_token: string     # JWT，未解碼
  refresh_token: string
  account_id: string       # 存在
last_refresh: string       # ISO8601
```

- `account_id`：**存在**，位於 `tokens.account_id`。
- email：頂層 JSON **無**獨立欄位；可能編碼在 JWT claim 內（未解碼，**推測**）。
- plan 類型：頂層 JSON 無；但 rollout 的 `rate_limits.plan_type` 已驗證可取得，比解 JWT 更適合。

## 4. `config.toml`（1871 bytes）

頂層 key：`model`(`"gpt-6-astra"`)、`model_reasoning_effort`、`approvals_reviewer`、`service_tier`。

區段：`[windows]`、`[projects.'<絕對路徑>']`(約 22 筆，僅 `trust_level`)、
`[tui.model_availability_nux]`、`[notice]`。

**沒有** `[profiles.*]` 或任何多帳號並存區段。

## 5. Rate limit 快照的搜尋結果

- 找到：僅 `sessions\**\rollout-*.jsonl` 的 `token_count` 事件內。
- 查過但零命中：對 `.codex` 下所有 `*.json` / `*.jsonl` / `*.toml`（排除 sessions）
  grep `rate_limit|usage_limit|reset_at|resets_at`，包含 `auth.json`、`config.toml`、
  `models_cache.json`、`session_index.jsonl`、`history.jsonl`、`cap_sid`、`version.json`。
- 六個 sqlite 的 schema 中無任何欄位名含 `rate_limit` / `reset` / `window`。

## 給實作的具體取數路徑

| 需求 | 取法 |
|---|---|
| 歷史/累計用量、依專案分組 | `state_5.sqlite` 唯讀 `SELECT id, model, tokens_used, cwd, created_at_ms, updated_at_ms, archived FROM threads` |
| 即時 rate limit、plan type | `sessions\` 下 mtime 最新的 `rollout-*.jsonl`，自尾端回找最後一筆 `"type":"token_count"` |
| 多帳戶 | 無原生支援，需規劃 `CODEX_HOME` 目錄輪替方案 |
