pub mod claude;
pub mod codex;

use std::path::Path;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Claude,
    Codex,
}

// Only the fields the adapters read are kept; the refresh token is never
// loaded because the panel does not refresh (docs/open-items.md O3/O5).
#[derive(Clone)]
pub struct Credentials {
    pub access_token: String,
    pub expires_at: Option<i64>,
    pub account_id: Option<String>,
    pub plan: Option<String>,
    pub email: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("access_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("account_id", &self.account_id)
            .field("plan", &self.plan)
            .field("email", &self.email.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Credentials {
    // expiresAt units are unverified (docs/open-items.md O3); values above
    // 10^12 are treated as milliseconds, otherwise as seconds.
    pub fn is_expired(&self, now: i64) -> bool {
        match self.expires_at {
            Some(ts) if ts > 1_000_000_000_000 => ts / 1000 <= now,
            Some(ts) => ts <= now,
            None => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    FiveHour,
    Weekly,
    Other(String),
}

impl WindowKind {
    pub fn label(&self) -> &str {
        match self {
            WindowKind::FiveHour => "5h",
            WindowKind::Weekly => "7d",
            WindowKind::Other(label) => label,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    pub kind: WindowKind,
    pub used_percent: f64,
    pub resets_at: Option<i64>,
    #[serde(default)]
    pub burn_rate_pct_per_hour: Option<f64>,
    #[serde(default)]
    pub exhaust_eta: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountLimits {
    pub plan: Option<String>,
    pub windows: Vec<LimitWindow>,
    pub fetched_at: i64,
    #[serde(default)]
    pub account_email: Option<String>,
    #[serde(default)]
    pub raw: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub plan: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    pub today_tokens: u64,
    pub total_tokens: u64,
    pub computed_at: Option<i64>,
}

impl LocalUsage {
    pub fn cache_hit_rate(&self) -> Option<f64> {
        let denominator = self.input_tokens + self.cache_read_tokens + self.cache_creation_tokens;
        (denominator > 0).then(|| self.cache_read_tokens as f64 / denominator as f64)
    }
}

pub(crate) fn local_today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

pub(crate) fn local_day_start_ms(date: chrono::NaiveDate) -> i64 {
    use chrono::TimeZone;
    day_start_ms(date, |naive| {
        chrono::Local
            .from_local_datetime(naive)
            .map(|dt| dt.timestamp_millis())
    })
}

const DST_GAP_STEP_MINUTES: i64 = 15;
const DST_GAP_MAX_STEPS: i64 = 4 * 3;

// A DST transition can make local midnight ambiguous (take the earlier
// instant) or nonexistent (take the first valid local time after it).
fn day_start_ms(
    date: chrono::NaiveDate,
    resolve: impl Fn(&chrono::NaiveDateTime) -> chrono::LocalResult<i64>,
) -> i64 {
    let midnight = date.and_hms_opt(0, 0, 0).expect("midnight is valid");
    (0..=DST_GAP_MAX_STEPS)
        .map(|step| midnight + chrono::Duration::minutes(step * DST_GAP_STEP_MINUTES))
        .find_map(|candidate| resolve(&candidate).earliest())
        .unwrap_or_else(|| midnight.and_utc().timestamp_millis())
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("credential file missing: {0}")]
    CredentialsMissing(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("HTTP {0}: token rejected; run the CLI once so it refreshes its credentials")]
    Unauthorized(u16),
    #[error("access token expired; run the CLI once so it refreshes its credentials")]
    TokenExpired,
    #[error("unexpected HTTP {0}")]
    Status(u16),
    #[error("rate limited by the usage API (HTTP 429)")]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("unrecognized response shape: {0}")]
    Schema(String),
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
    #[error("local database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("background task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
}

// Adapters never refresh OAuth tokens: both vendors rotate refresh tokens and
// Codex enforces reuse detection, so refreshing here would invalidate the
// CLI's on-disk credentials (docs/research/oauth-refresh.md). Credentials are
// re-read every poll so a CLI-driven refresh is picked up automatically.
#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn kind(&self) -> ProviderKind;

    async fn read_credentials(&self, config_dir: &Path) -> Result<Credentials, ProviderError>;

    async fn fetch_limits(
        &self,
        http: &reqwest::Client,
        creds: &Credentials,
    ) -> Result<AccountLimits, ProviderError>;

    async fn read_local_usage(&self, config_dir: &Path) -> Result<LocalUsage, ProviderError>;

    async fn identify(
        &self,
        config_dir: &Path,
        creds: &Credentials,
    ) -> Result<Identity, ProviderError>;
}

pub fn adapter_for(kind: ProviderKind) -> &'static dyn ProviderAdapter {
    static CLAUDE: claude::ClaudeAdapter = claude::ClaudeAdapter;
    static CODEX: codex::CodexAdapter = codex::CodexAdapter;
    match kind {
        ProviderKind::Claude => &CLAUDE,
        ProviderKind::Codex => &CODEX,
    }
}

pub(crate) fn now_epoch() -> i64 {
    chrono::Utc::now().timestamp()
}

pub(crate) async fn read_json_file(path: &Path) -> Result<Value, ProviderError> {
    let text = tokio::fs::read_to_string(path).await?;
    Ok(serde_json::from_str(&text)?)
}

pub(crate) fn parse_epoch_or_iso(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).map(|ts| {
            if ts > 1_000_000_000_000 {
                ts / 1000
            } else {
                ts
            }
        }),
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|dt| dt.timestamp()),
        _ => None,
    }
}

// Non-2xx responses are logged with their diagnostic headers and a body
// excerpt because the usage endpoints sit behind Cloudflare, whose 429s carry
// no Retry-After and are otherwise indistinguishable from the vendor's own.
pub(crate) async fn check_status(
    resp: reqwest::Response,
) -> Result<reqwest::Response, ProviderError> {
    let status = resp.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(resp);
    }
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("-")
            .to_string()
    };
    let retry_after = header("retry-after");
    let diagnostics = format!(
        "retry-after={} cf-ray={} cf-mitigated={} request-id={}",
        retry_after,
        header("cf-ray"),
        header("cf-mitigated"),
        header("request-id")
    );
    let url = resp.url().to_string();
    let body = resp.text().await.unwrap_or_default();
    let excerpt: String = body.chars().take(300).collect();
    log::warn!("HTTP {status} from {url}: {diagnostics} body={excerpt:?}");
    match status {
        401 | 403 => Err(ProviderError::Unauthorized(status)),
        429 => Err(ProviderError::RateLimited {
            retry_after_secs: retry_after.trim().parse().ok(),
        }),
        other => Err(ProviderError::Status(other)),
    }
}

pub(crate) fn top_level_keys(v: &Value) -> Vec<String> {
    v.as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{LocalResult, NaiveDate, NaiveDateTime};

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()
    }

    fn utc_ms(naive: &NaiveDateTime) -> i64 {
        naive.and_utc().timestamp_millis()
    }

    #[test]
    fn day_start_uses_unique_midnight() {
        let start = day_start_ms(date(), |n| LocalResult::Single(utc_ms(n)));
        assert_eq!(start, utc_ms(&date().and_hms_opt(0, 0, 0).unwrap()));
    }

    #[test]
    fn day_start_takes_earliest_of_ambiguous_midnight() {
        let start = day_start_ms(date(), |n| LocalResult::Ambiguous(utc_ms(n), utc_ms(n) + 3_600_000));
        assert_eq!(start, utc_ms(&date().and_hms_opt(0, 0, 0).unwrap()));
    }

    #[test]
    fn day_start_skips_nonexistent_midnight() {
        let one_am = date().and_hms_opt(1, 0, 0).unwrap();
        let start = day_start_ms(date(), |n| {
            if *n < one_am {
                LocalResult::None
            } else {
                LocalResult::Single(utc_ms(n))
            }
        });
        assert_eq!(start, utc_ms(&one_am));
    }

    #[test]
    fn day_start_never_falls_back_to_epoch() {
        let start = day_start_ms(date(), |_| LocalResult::None);
        assert_eq!(start, utc_ms(&date().and_hms_opt(0, 0, 0).unwrap()));
    }

    #[test]
    fn credentials_debug_redacts_tokens() {
        let creds = Credentials {
            access_token: "secret-access".into(),
            expires_at: Some(1),
            account_id: Some("acct".into()),
            plan: Some("pro".into()),
            email: Some("someone@example.com".into()),
        };
        let shown = format!("{creds:?}");
        assert!(!shown.contains("secret-access"), "{shown}");
        assert!(!shown.contains("someone@example.com"), "{shown}");
        assert!(shown.contains("acct"), "{shown}");
    }

    #[test]
    fn window_labels_match_frontend() {
        assert_eq!(WindowKind::FiveHour.label(), "5h");
        assert_eq!(WindowKind::Weekly.label(), "7d");
        assert_eq!(WindowKind::Other("7d Fable".into()).label(), "7d Fable");
    }
}
