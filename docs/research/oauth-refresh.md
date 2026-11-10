# Claude Code 與 Codex CLI 的 OAuth Token 刷新協議

> 調查日期：2026-09-15。調查方式：直接讀取 `openai/codex` GitHub 原始碼（`codex-rs/login/src/auth/*.rs`，信心最高，官方原始碼）；
> Claude Code 為閉源，改讀三個獨立維護的第三方開源實作交叉比對：
> `Javis603/token-monitor`（桌面用量儀表板，2026-09 仍活躍維護，`src/shared/providers/claude/limits.js`）、
> `ex-machina-co/opencode-anthropic-auth`（OpenCode 的 Anthropic OAuth 外掛，`src/index.ts`／`src/auth.ts`／`src/constants.ts`）、
> 以及兩份社群 gist（`cedws`、`changjonathanc`）。所有原始碼皆已下載到本機比對，非僅憑 WebFetch 摘要。

## 結論先行

**Claude Code**：刷新端點 `POST https://console.anthropic.com/v1/oauth/token`（較新來源改用
`https://platform.claude.com/v1/oauth/token`，兩者疑似同一服務的新舊網域）；body 為
`{grant_type: "refresh_token", refresh_token, client_id: "9d1c250a-e61b-44d9-88ed-5944d1962f5e"}`。
refresh_token**很可能會輪替**（第三方維護者的程式碼註解明確提到「tokens were rotated since the fetch() call」），
但沒有 Anthropic 官方文件白紙黑字確認。三個獨立來源中兩個（opencode-anthropic-auth、多份 gist）無條件覆蓋新
refresh_token，一個（token-monitor）防禦性 fallback 舊值。

**Codex CLI**：刷新端點 `POST https://auth.openai.com/oauth/token`（官方原始碼常數，信心最高），body 為
`{client_id: "app_EMoamEEZ73f0CkXaXp7hrann", grant_type: "refresh_token", refresh_token}`。
**確認會輪替，且伺服器有 reuse-detection**：官方原始碼中 `refresh_token_reused` 是獨立的錯誤分類，
這是「舊 refresh_token 被偵測到重複使用→整組撤銷」的標準 OAuth 安全模式，直接證明了輪替行為。
Codex CLI 自己在 access_token（JWT）到期前 5 分鐘就會主動刷新，實務上很少讓它真正過期。

---

## 問題 1–3：端點、Header、Request/Response 欄位

### Claude Code

| 項目 | 內容 | 出處 |
|---|---|---|
| 端點（較舊，token-monitor 目前仍在用） | `https://console.anthropic.com/v1/oauth/token` | `Javis603/token-monitor` `src/shared/providers/claude/limits.js:35` |
| 端點（較新，opencode-anthropic-auth 目前在用） | `https://platform.claude.com/v1/oauth/token` | `ex-machina-co/opencode-anthropic-auth` `src/constants.ts:11` |
| Method | POST（兩來源一致） | 同上 |
| Content-Type | **分歧**：token-monitor 用 `application/x-www-form-urlencoded`（`URLSearchParams` body）；opencode-anthropic-auth 與兩份 gist 都用 `application/json`（`JSON.stringify` body） | `claude_limits.js:544-559`；`opencode-anthropic-auth/src/index.ts:107-118` |
| 其他 headers | `Accept: application/json`；`User-Agent` 各家自訂字串（token-monitor 用自家 UA，opencode 偽裝 `axios/1.13.6`） | 同上兩檔 |
| client_id | `9d1c250a-e61b-44d9-88ed-5944d1962f5e`（**五個獨立來源一致**：token-monitor、opencode-anthropic-auth、兩份 gist、WebSearch 摘要） | `claude_limits.js:34`；`constants.ts:1` |
| Request body 欄位 | `grant_type=refresh_token`、`refresh_token`、`client_id`。**無 scope 欄位**（scope 只出現在 authorize 階段，不在 refresh 階段） | `claude_limits.js:544-548`；`index.ts:116-120` |
| Response 欄位 | `access_token`、`refresh_token`、`expires_in`（秒）。**無 `id_token`**——與已知 `.credentials.json` 的 `claudeAiOauth` 沒有 idToken 欄位吻合 | `claude_limits.js:566-571`；`index.ts:130-134` |

### Codex CLI（官方原始碼，`openai/codex` `main` 分支）

| 項目 | 內容 | 出處 |
|---|---|---|
| 端點 | `https://auth.openai.com/oauth/token`（可用環境變數 `CODEX_REFRESH_TOKEN_URL_OVERRIDE` 覆寫） | `codex-rs/login/src/auth/manager.rs:200,202` |
| Method | POST | `manager.rs:1608-1614` |
| Content-Type | `application/json`（`reqwest` `.json(&refresh_request)`） | `manager.rs:1609` |
| client_id | `app_EMoamEEZ73f0CkXaXp7hrann`（可用 `CLIENT_ID_OVERRIDE_ENV_VAR` 覆寫） | `manager.rs:1729-1735` |
| Request body（`RefreshRequest` struct） | `client_id: String`、`grant_type: "refresh_token"`（固定字串）、`refresh_token: String`。**無 scope 欄位** | `manager.rs:1711-1716` |
| Response body（`RefreshResponse` struct） | `id_token: Option<String>`、`access_token: Option<String>`、`refresh_token: Option<String>`。**沒有 `expires_in` 欄位**——Codex 完全不靠 response 帶的過期秒數 | `manager.rs:1718-1722` |
| 過期時間怎麼來 | 直接解析 `access_token`（本身是 JWT）payload 裡的 `exp` claim，不用 response 的任何欄位 | `codex-rs/login/src/token_data.rs` `parse_jwt_expiration()` |

---

## 問題 4：refresh_token 是否輪替

**Codex：確認會輪替（信心：高，直接來自官方原始碼的錯誤分類設計）。**

官方原始碼把 refresh 失敗分成三種終態，其中兩種直接證明了「輪替＋重複使用偵測」的存在：

```rust
// manager.rs:1652-1665
let reason = match normalized_code.as_deref() {
    Some("refresh_token_expired") => RefreshTokenFailedReason::Expired,
    Some("refresh_token_reused") => RefreshTokenFailedReason::Exhausted,
    Some("refresh_token_invalidated") => RefreshTokenFailedReason::Revoked,
    _ => RefreshTokenFailedReason::Other,
};
```

`refresh_token_reused` 是 OAuth 輪替＋重複使用偵測（rotation + reuse detection）的標準錯誤語意：伺服器發現有人用了
「已經被換掉的舊 refresh_token」，判定為可能外洩，通常會撤銷整組 token family。這代表：**一旦我們的儀表板刷新成功
卻沒有把新 refresh_token 寫回 `auth.json`，下次 Codex CLI 自己用磁碟上那個「舊」refresh_token 去刷新時，會被伺服器
判定為 reuse，使用者被強制登出**——這正是使用者在任務描述中擔心的風險，且有官方原始碼直接佐證會發生。

**Claude Code：很可能會輪替，但無官方文件確認（信心：中，第三方觀察佐證）。**

最直接的證據來自 opencode-anthropic-auth 的原始碼註解——這是一段為了處理併發刷新競態而寫的防禦邏輯，作者明確描述了
他們觀察到的伺服器行為：

```ts
// opencode-anthropic-auth/src/index.ts:104-108
// Re-read auth to get the latest refresh token.
// The outer `auth` snapshot may be stale if tokens
// were rotated since the fetch() call was made.
const freshAuth = await getAuth()
```

同一份原始碼把 response 的 `refresh_token` 定義為必要（非 optional）欄位，並無條件覆蓋舊值（`refresh: json.refresh_token`），
兩份社群 gist 也持相同結論（"replace the stored access token, refresh token, and expiry"）。唯一的反例是
token-monitor 的防禦性寫法 `json.refresh_token ? String(json.refresh_token) : refreshToken`——但這只能證明
「該專案寫了 fallback 以防萬一」，不能反證「Anthropic 不輪替」。**沒有找到 Anthropic 官方文件明說 rotation policy**，
此點標記為「有依據的推論」而非確認事實。

---

## 問題 5：是否寫回、怎麼寫

### token-monitor 對 Claude 的寫回實作（`claude_limits.js`，最具體的可抄範例）

**關鍵設計：只在非 macOS 平台自己呼叫 oauth/token；macOS 上刻意不這麼做**，改成 spawn `claude /status` 讓真正的
CLI 自己刷新，理由寫在註解裡：

```js
// claude_limits.js:1213-1216
// Spawn `claude /status` in a PTY and let Claude Code itself refresh the token.
// Matches CodexBar's strategy — Claude Code is a native Anthropic application,
// so OAuth credential use stays within sanctioned channels.
```

在會自己刷新的平台上，寫回邏輯是：

```js
// claude_limits.js:579-604（節錄）
const tmpPath = `${filePath}.tmp-${process.pid}-${Date.now()}`;
await writeFile(tmpPath, `${JSON.stringify(existing, null, 2)}\n`, { mode: 0o600 });
await rename(tmpPath, filePath);   // 原子寫入：temp file + rename
```

- **原子寫入**：先讀舊檔、寫進 `xxx.tmp-<pid>-<ts>` 暫存檔（mode `0o600`），再 `rename` 覆蓋正式檔；失敗時清掉暫存檔。
- **只 merge 更新欄位，不整檔覆蓋**：`existing.claudeAiOauth = { ...(existing.claudeAiOauth || {}), ...updated }`，
  `updated` 只含 `accessToken`／`refreshToken`／`expiresAt` 三個欄位，`scopes`／`subscriptionType` 等其他欄位原樣保留。
- **`expiresAt` 單位是毫秒**：寫入時 `nowMs + lifetimeSec * 1000`；讀取時另有 `normalizeExpiresAt()` 容錯——
  數值大於 `20_000_000_000` 視為已是毫秒，否則當秒數乘 1000（`claude_limits.js:103-110`）。這與使用者已知的
  `.credentials.json` 格式（`claudeAiOauth.expiresAt`）一致。
- **刷新時機**：非 macOS 平台用 5 分鐘 leeway（`CLAUDE_REFRESH_LEEWAY_MS = 5 * 60 * 1000`，`claude_limits.js:37`）
  ——這是 token-monitor 自己選的策略，不代表官方 Claude Code CLI 的真實行為（閉源查不到）。

### token-monitor 對 Codex 的做法（更保守：完全不自己刷新）

`src/shared/providers/codex/auth.js` 完全**沒有**出現 `auth.openai.com` 或任何刷新請求。實際查用量時是 spawn
使用者自己安裝的 `codex app-server` 子行程，走 JSON-RPC，且明確傳 `refreshToken: false`：

```js
// codex_limits.js:1071
const accountResult = await rpc.send('account/read', { refreshToken: false }).catch(...);
```

即使是「透過官方子行程間接觸發刷新」都被刻意關掉，只做純讀取。這是目前找到最具體的「不要自己碰 refresh_token」業界先例。

### 官方 Codex CLI 自己的寫回邏輯（`manager.rs`，供對照）

```rust
// manager.rs:1592-1593
auth_dot_json.last_refresh = Some(Utc::now());
storage.save(&auth_dot_json)?;
```

`FileAuthStorage::save`（`codex-rs/login/src/auth/storage.rs:206-222`）是 **truncate + write 整檔覆蓋**，
**不是** temp-file+rename 的原子寫入；在 Unix 上有設 `0o600`（`options.mode(0o600)` 只在 `#[cfg(unix)]` 生效，
Windows 上沒有對應的權限設定）。只更新 `tokens.id_token`（重新解析 JWT claims）／`access_token`／`refresh_token`
（僅在 response 有值時才覆蓋）與 `last_refresh`，其餘欄位（`account_id` 等）原樣保留。

---

## 問題 6：官方 CLI 自己何時刷新

### Codex（官方原始碼確認，信心：高）

```rust
// manager.rs:2960-2981，should_refresh_proactively()
if let Some(tokens) = auth_dot_json.tokens.as_ref()
    && let Ok(Some(expires_at)) = parse_jwt_expiration(&tokens.access_token)
{
    return expires_at <= Utc::now() + chrono::Duration::minutes(5);   // CHATGPT_ACCESS_TOKEN_REFRESH_WINDOW_MINUTES
}
// 解不出 JWT exp 時的退回機制：
last_refresh < Utc::now() - chrono::Duration::days(8)                  // TOKEN_REFRESH_INTERVAL
```

- 主路徑：解析 `access_token`（JWT）的 `exp` claim，**到期前 5 分鐘**就主動刷新。
- 退回路徑（JWT 解不出來時）：`last_refresh` 超過 **8 天**未更新就強制刷新。
- 另外任何請求收到 401 也會觸發「refresh-and-retry」（官方文件 `learn.chatgpt.com/docs/auth/ci-cd-auth` 提及，
  未逐行核對原始碼，標記為次要佐證）。
- **實務含意**：只要使用者最近幾分鐘內用過 Codex CLI，`auth.json` 裡的 access_token 幾乎必定是新的；儀表板多數時候
  根本不需要自己刷新，直接讀檔即可。

### Claude Code（閉源，查不到官方行為；僅第三方策略可參考）

- 查過：Anthropic 官方文件、`console.anthropic.com`／`platform.claude.com` 是否有公開的 OAuth 文件頁——
  WebSearch 未找到 Anthropic 官方公開文件描述 CLI 內部刷新時機。
- token-monitor 用 5 分鐘 leeway 模擬（見問題 5），opencode-anthropic-auth 則是被動式——只在
  `auth.expires < Date.now()`（已過期）時才刷新，不提前（`index.ts:88`）。這兩者都是第三方自訂策略，
  **不能代表 Claude Code CLI 本身的行為**，此題對 Claude 一側標記為「查不到」。

---

## 查不到／未查證的部分

- Claude Code CLI 真正送出的 Content-Type（JSON vs form-urlencoded）——三個獨立來源分歧，無法從外部確認何者才是
  官方 CLI 實際行為，兩者都應視為可能正確。
- Anthropic 官方是否有白紙黑字的 refresh_token rotation policy 文件——只查到第三方維護者的程式碼與註解佐證，
  未找到 `docs.anthropic.com` 或 `platform.claude.com` 上對應的公開說明頁。
- `console.anthropic.com/v1/oauth/token` 與 `platform.claude.com/v1/oauth/token` 兩個端點的確切關係（是否為
  同一服務的網域遷移、是否兩者皆長期有效）——未查證，兩者在 2026-09 的不同倉庫中都被視為「目前可用」。
- Codex CLI 的 401 refresh-and-retry 路徑，僅來自官方文件轉述，未在 `manager.rs` 中逐行核對對應程式碼位置。

---

## 建議

**兩家都建議：優先不自行寫回憑證檔；若一定要刷新，只在記憶體內快取，永不覆寫使用者的憑證檔。**

理由：

1. **Codex 有官方原始碼直接證實 rotation + reuse-detection**（`refresh_token_reused` 錯誤分類）。若儀表板刷新成功
   但沒寫回，磁碟上是舊 refresh_token；下次 Codex CLI 自己刷新時用這個「已被換掉」的舊值，會被伺服器判定為
   reuse 並撤銷整組 token，使用者被強制登出——這正是任務描述中最擔心的情境，且不是假設性風險，是原始碼證實的
   伺服器行為。Claude Code 雖無官方文件確認，但第三方維護者的程式碼註解明確觀察到「tokens were rotated」，
   應以同等風險等級看待。

2. **若儀表板自己寫回，會與 CLI 產生刷新競態**：opencode-anthropic-auth 為此特別在刷新前「重讀最新的
   refresh_token」以避免用到 stale 值（`index.ts:104-108` 的註解）。我們的儀表板是背景常駐程序，使用者隨時可能
   在另一個視窗執行 CLI，若沒有同等的「寫入前重讀＋版本比對」機制，覆寫競態的風險是真實的。

3. **業界最成熟的同類先例（token-monitor，36+ providers，2026-09 仍活躍維護）採取的策略是能不碰就不碰**：
   - Claude 側：只在 macOS 以外才自己打 oauth/token；macOS 上寧可 spawn 真正的 `claude` CLI 讓它自己刷新。
   - Codex 側：**完全不自己刷新**，spawn 官方 `codex app-server` 子行程查詢時還特意傳 `refreshToken: false`
     關掉間接刷新。
   這是一個規模與維護強度都遠超我們專案的儀表板，在權衡「使用者體驗」與「登出風險」後做出的實際選擇，值得直接跟隨。

**具體建議**：

- (a) 自行刷新並寫回——**不建議**。輪替＋覆寫路徑的複合風險（寫壞檔案格式／競態／reuse 撤銷）換來的好處只是
  「不用提示使用者」，性價比低。
- **(b) 自行刷新只存記憶體——建議採用，但有一個必要條件**：新換到的 access_token 只在儀表板行程存活期間快取
  使用，**同時也要在行程內快取新的 refresh_token 並持續使用它**（而不是每次都重新讀磁碟上的舊值去刷新）——
  否則連續兩次用同一個「已經被自己換過一次」的舊 refresh_token 去刷新，一樣會觸發 Codex 那種 reuse-detection。
  換句話說：行程內維持「目前最新」的 token 對，但這組最新值永遠不寫回磁碟；行程重啟後才重新從磁碟讀舊值刷新一次。
- (c) 不刷新只提示使用者——當 (b) 的記憶體內刷新也失敗（例如 refresh_token 已在別處被使用過而报 invalid_grant／
  refresh_token_reused）時的**必要 fallback**：提示使用者執行一次 `claude` 或 `codex` 指令讓官方 CLI 自己刷新，
  儀表板下次讀檔時自然拿到新值。這一步不能省略，因為 (b) 本身無法覆蓋「使用者同時在別處用 CLI 也觸發了輪替」
  這種多方併發的情境。

優先序：平時走 (b)，(b) 失敗時退回 (c)；任何情況都不做 (a)。
