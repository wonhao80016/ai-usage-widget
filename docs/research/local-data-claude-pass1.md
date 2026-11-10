# Claude Code 本機用量資料勘查（第一輪，2026-09-15）

> 來源：背景勘查 agent 實地讀取 `C:\Users\wonha\.claude` 與 `C:\Users\wonha\.claude.json`（唯讀）。
> **狀態：已被取代。正本為同目錄的 local-data-claude.md（第二輪，231 行，經獨立複核）。**
> 本檔僅保留為第一輪原始記錄，兩輪結論一致；第二輪另補充 statusline stdin JSON
> 與 `.credentials.json` 的 subscriptionType/rateLimitTier 等資料來源。

## 結論

用量資料分三層，沒有單一檔案包辦：

| 層級 | 位置 | 內容 |
|---|---|---|
| 即時額度 | `C:\Users\wonha\.claude.json` 的 `cachedUsageUtilization` | 5 小時視窗、週視窗的使用百分比與重置時間 |
| 歷史彙總 | `C:\Users\wonha\.claude\stats-cache.json` | `dailyActivity`、`dailyModelTokens`、`modelUsage.<modelId>` |
| 逐請求明細 | `C:\Users\wonha\.claude\projects\**\*.jsonl` | 每次請求的 token 明細、model、timestamp、cwd |

**注意**：rate limit 資料活在家目錄的 `.claude.json`，**不在** `.claude\` 資料夾內。

## 1. `projects\` 逐請求明細

- 22 個專案子目錄（13 個有內容、9 個空）。最大兩個各約 18–20 MB、13–14 個 `.jsonl`。
- JSONL 每行頂層固定欄位：
  `parentUuid`、`type`、`uuid`、`timestamp`、`sessionId`、`cwd`、`version`、`gitBranch`、`userType`、`entrypoint`。
- `type: "assistant"` 額外帶：
  - `requestId`、`effort`
  - `message.model`（短格式，如 `claude-opus-5`）
  - `message.usage`：`input_tokens`、`output_tokens`、`cache_creation_input_tokens`、
    `cache_read_input_tokens`、`output_tokens_details.thinking_tokens`、`service_tier`、`iterations[]`
- **無任何帳號識別欄位**：對抽樣檔案 grep `userID` / `organizationUuid` / `accountUuid` / `email`，0 命中。
- 跨檔案（9/3 vs 9/15）schema 一致。

## 2. `.claude\` 其他檔案

| 路徑 | 與用量的關係 |
|---|---|
| `stats-cache.json` | 彙總統計（`dailyActivity`/`dailyModelTokens`/`modelUsage`），**無帳號欄位** |
| `history.jsonl` | 輸入指令文字紀錄，無 token 數字 |
| `telemetry\`（2 檔） | 僅「投遞失敗」的遙測事件，含 `auth.account_uuid`/`organization_uuid`，但非穩定用量源 |
| `sessions\` | 存活 daemon process 登記，無 usage |
| `session-env\` | 各 session 暫存 hook 腳本，無關 |
| `daemon-auth-status.json` | 僅登入狀態旗標 |
| `settings.json` | `permissions`/`statusLine`/`enabledPlugins`/`model`/`effortLevel`/`theme`；未見 apiKey/token 欄位 |

## 3. Rate limit 結構

唯一結構化來源：`C:\Users\wonha\.claude.json` 的 `cachedUsageUtilization`
（結構經 `.claude\backups\.claude.json.backup.*` 的 5 份滾動快照佐證）。

```
cachedUsageUtilization:
  accountUuid: <uuid>
  fetchedAtMs: int          # 新鮮度判斷依據
  utilization:
    five_hour:  { utilization, resets_at, limit_dollars, ... }
    seven_day:  { utilization, resets_at, limit_dollars, ... }
    limits[]:                # session / weekly 各種額度項
```

此資料**非持續輪詢**，要靠 `fetchedAtMs` 判斷新鮮度——儀表板若只讀這個檔，
在 CLI 閒置時數字會停滯，需設計陳舊度標示。

`.claude` 其餘位置搜尋 `rate_limit|reset|quota|weekly|five_hour` 的命中，
全是行銷文案或對話／外掛原始碼裡的字面文字，非結構化額度數字。

## 4. 多帳戶

**可分辨帳號的位置**：
- `.claude.json` 的 `oauthAccount`（`accountUuid` / `emailAddress` / `organizationUuid`）
- `cachedUsageUtilization.accountUuid`
- `.credentials.json`
- `telemetry` 失敗事件

**無法分辨、會混在一起的位置**：
- `stats-cache.json`
- `projects\**\*.jsonl`
- `history.jsonl`

**推測（未實測）**：`.credentials.json` 與 `oauthAccount` 都是單一物件而非陣列，
暗示此版本一個設定目錄同時只認一個登入帳號，切換是覆寫而非新增。
若要多帳號分開監控，可能路線是為每個帳號指定獨立 `CLAUDE_CONFIG_DIR`——
**此路線未實測，需驗證此版本（2.1.270+）是否支援**。

## 核心檔案路徑彙整

- `C:\Users\wonha\.claude.json`（rate limit ＋ 帳號身分）
- `C:\Users\wonha\.claude\backups\.claude.json.backup.*`
- `C:\Users\wonha\.claude\stats-cache.json`
- `C:\Users\wonha\.claude\projects\**\*.jsonl`
- `C:\Users\wonha\.claude\.credentials.json`
- `C:\Users\wonha\.claude\sessions\*.json`
- `C:\Users\wonha\.claude\telemetry\1p_failed_events.*.json`
