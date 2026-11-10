use std::path::Path;

use async_trait::async_trait;
use base64::Engine;
use serde_json::Value;

use super::{
    check_status, local_day_start_ms, local_today, now_epoch, parse_epoch_or_iso,
    read_json_file, top_level_keys, AccountLimits, Credentials, Identity, LimitWindow, LocalUsage,
    ProviderAdapter, ProviderError, ProviderKind, WindowKind,
};

pub const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
pub const USER_AGENT: &str = "ai-integrity-surface/0.1";
pub const ACCOUNT_ID_HEADER: &str = "chatgpt-account-id";

const AUTH_FILE: &str = "auth.json";

pub struct CodexAdapter;

#[async_trait]
impl ProviderAdapter for CodexAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Codex
    }

    async fn read_credentials(&self, config_dir: &Path) -> Result<Credentials, ProviderError> {
        let path = config_dir.join(AUTH_FILE);
        if !path.exists() {
            return Err(ProviderError::CredentialsMissing(path.display().to_string()));
        }
        let root = read_json_file(&path).await?;
        let tokens = root
            .get("tokens")
            .ok_or_else(|| ProviderError::Schema("tokens missing".into()))?;
        let access_token = tokens
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::Schema("tokens.access_token missing".into()))?
            .to_string();
        Ok(Credentials {
            access_token,
            refresh_token: tokens
                .get("refresh_token")
                .and_then(Value::as_str)
                .map(str::to_string),
            expires_at: None,
            account_id: tokens
                .get("account_id")
                .and_then(Value::as_str)
                .map(str::to_string),
            extra: tokens.clone(),
        })
    }

    async fn fetch_limits(
        &self,
        http: &reqwest::Client,
        creds: &Credentials,
    ) -> Result<AccountLimits, ProviderError> {
        let mut req = http
            .get(USAGE_URL)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", creds.access_token))
            .header("user-agent", USER_AGENT);
        if let Some(id) = &creds.account_id {
            req = req.header(ACCOUNT_ID_HEADER, id);
        }
        let resp = req.send().await?;
        let resp = check_status(resp).await?;
        let body: Value = resp.json().await?;
        parse_usage_response(&body)
    }

    async fn read_local_usage(&self, config_dir: &Path) -> Result<LocalUsage, ProviderError> {
        let config_dir = config_dir.to_path_buf();
        let day_start_ms = local_day_start_ms(local_today());
        tokio::task::spawn_blocking(move || {
            let db_path = find_state_db(&config_dir)?;
            read_state_db(&db_path, day_start_ms)
        })
        .await?
    }

    async fn identify(
        &self,
        _config_dir: &Path,
        creds: &Credentials,
    ) -> Result<Identity, ProviderError> {
        let email = creds
            .extra
            .get("id_token")
            .and_then(Value::as_str)
            .and_then(jwt_payload)
            .and_then(|claims| {
                claims
                    .get("email")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        Ok(Identity {
            account_id: creds.account_id.clone(),
            email,
            plan: None,
        })
    }
}

// Shape confirmed against a live response on 2026-09-15: the plan-level limit
// sits under `rate_limit`, per-model limits under `additional_rate_limits[]`.
fn parse_usage_response(body: &Value) -> Result<AccountLimits, ProviderError> {
    let mut windows = Vec::new();
    if let Some(rate) = body.get("rate_limit").filter(|v| v.is_object()) {
        push_windows(&mut windows, rate, None);
    }
    if let Some(extra) = body.get("additional_rate_limits").and_then(Value::as_array) {
        for entry in extra {
            let name = entry.get("limit_name").and_then(Value::as_str);
            if let (Some(name), Some(rate)) = (name, entry.get("rate_limit")) {
                push_windows(&mut windows, rate, Some(name));
            }
        }
    }
    if windows.is_empty() {
        return Err(ProviderError::Schema(format!(
            "no rate_limit windows; top-level keys: {:?}",
            top_level_keys(body)
        )));
    }
    Ok(AccountLimits {
        plan: body
            .get("plan_type")
            .and_then(Value::as_str)
            .map(str::to_string),
        windows,
        fetched_at: now_epoch(),
        account_email: body.get("email").and_then(Value::as_str).map(str::to_string),
        raw: Some(body.clone()),
    })
}

fn push_windows(out: &mut Vec<LimitWindow>, rate: &Value, scope: Option<&str>) {
    for key in ["primary_window", "secondary_window"] {
        let Some(w) = rate.get(key).filter(|v| v.is_object()) else {
            continue;
        };
        let Some(pct) = w.get("used_percent").and_then(Value::as_f64) else {
            continue;
        };
        let seconds = w.get("limit_window_seconds").and_then(Value::as_i64);
        out.push(LimitWindow {
            kind: kind_from_window(seconds, scope),
            used_percent: pct,
            resets_at: w.get("reset_at").and_then(parse_epoch_or_iso),
            burn_rate_pct_per_hour: None,
            exhaust_eta: None,
        });
    }
}

fn kind_from_window(seconds: Option<i64>, scope: Option<&str>) -> WindowKind {
    let base = match seconds {
        Some(s) if s <= 18_000 => "5h",
        Some(s) if s >= 604_800 => "7d",
        Some(s) => return WindowKind::Other(format!("{}h", s / 3600)),
        None => return WindowKind::Other("?".to_string()),
    };
    match (base, scope) {
        ("5h", None) => WindowKind::FiveHour,
        ("7d", None) => WindowKind::Weekly,
        (base, Some(name)) => WindowKind::Other(format!("{base} {name}")),
        _ => unreachable!(),
    }
}

// The CLI bumps the schema number in the file name on migrations; the highest
// present one is the live database.
fn find_state_db(config_dir: &Path) -> Result<std::path::PathBuf, ProviderError> {
    let mut best: Option<(u32, std::path::PathBuf)> = None;
    for entry in std::fs::read_dir(config_dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(version) = name
            .strip_prefix("state_")
            .and_then(|rest| rest.strip_suffix(".sqlite"))
            .and_then(|v| v.parse::<u32>().ok())
        else {
            continue;
        };
        if best.as_ref().map_or(true, |(v, _)| version > *v) {
            best = Some((version, path));
        }
    }
    best.map(|(_, p)| p).ok_or_else(|| {
        ProviderError::CredentialsMissing(config_dir.join("state_*.sqlite").display().to_string())
    })
}

// `threads.tokens_used` is a single total per thread; input/output/cache
// breakdown is not available from this table.
fn read_state_db(path: &Path, day_start_ms: i64) -> Result<LocalUsage, ProviderError> {
    use rusqlite::{Connection, OpenFlags};
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(500))?;
    let total: i64 = conn.query_row(
        "SELECT COALESCE(SUM(tokens_used), 0) FROM threads",
        [],
        |row| row.get(0),
    )?;
    let today: i64 = conn.query_row(
        "SELECT COALESCE(SUM(tokens_used), 0) FROM threads
         WHERE CAST(updated_at_ms AS INTEGER) >= ?1",
        [day_start_ms],
        |row| row.get(0),
    )?;
    Ok(LocalUsage {
        total_tokens: total.max(0) as u64,
        today_tokens: today.max(0) as u64,
        computed_at: Some(now_epoch()),
        ..LocalUsage::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_state_db_totals() {
        let dir = std::env::temp_dir().join(format!("ais-codex-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("state_5.sqlite");
        let _ = std::fs::remove_file(&db);
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE threads (id TEXT, tokens_used INTEGER, updated_at_ms INTEGER);
                 INSERT INTO threads VALUES ('a', 100, 1000), ('b', 50, 5000), ('c', 7, 9000);",
            )
            .unwrap();
        }
        std::fs::write(dir.join("state_4.sqlite"), b"stale").unwrap();

        assert_eq!(find_state_db(&dir).unwrap(), db);
        let usage = read_state_db(&db, 5000).unwrap();
        assert_eq!(usage.total_tokens, 157);
        assert_eq!(usage.today_tokens, 57);
        assert!(usage.cache_hit_rate().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    const LIVE_RESPONSE: &str = r#"{
        "user_id": "user-REDACTED",
        "account_id": "00000000-0000-0000-0000-000000000000",
        "email": "redacted@example.com",
        "plan_type": "pro",
        "rate_limit": {
            "allowed": true,
            "limit_reached": false,
            "primary_window": {
                "used_percent": 79,
                "limit_window_seconds": 604800,
                "reset_after_seconds": 327052,
                "reset_at": 1789808136
            },
            "secondary_window": null
        },
        "code_review_rate_limit": null,
        "additional_rate_limits": [
            {
                "limit_name": "GPT-5.3-Codex-Spark",
                "metered_feature": "codex_bengalfox",
                "rate_limit": {
                    "allowed": true,
                    "limit_reached": false,
                    "primary_window": {
                        "used_percent": 0,
                        "limit_window_seconds": 18000,
                        "reset_after_seconds": 18000,
                        "reset_at": 1789499084
                    },
                    "secondary_window": {
                        "used_percent": 0,
                        "limit_window_seconds": 604800,
                        "reset_after_seconds": 604800,
                        "reset_at": 1790085884
                    }
                },
                "normal_model_slug": null
            }
        ],
        "credits": { "has_credits": false },
        "rate_limit_reached_type": null
    }"#;

    #[test]
    fn parses_live_response_shape() {
        let body: Value = serde_json::from_str(LIVE_RESPONSE).unwrap();
        let limits = parse_usage_response(&body).unwrap();
        assert_eq!(limits.plan.as_deref(), Some("pro"));
        assert_eq!(limits.account_email.as_deref(), Some("redacted@example.com"));
        assert_eq!(limits.windows.len(), 3);

        let plan = &limits.windows[0];
        assert_eq!(plan.kind, WindowKind::Weekly);
        assert_eq!(plan.used_percent, 79.0);
        assert_eq!(plan.resets_at, Some(1789808136));

        assert_eq!(
            limits.windows[1].kind,
            WindowKind::Other("5h GPT-5.3-Codex-Spark".to_string())
        );
        assert_eq!(
            limits.windows[2].kind,
            WindowKind::Other("7d GPT-5.3-Codex-Spark".to_string())
        );
    }

    #[test]
    fn rejects_unknown_shape() {
        let body: Value = serde_json::json!({ "foo": 1 });
        assert!(matches!(
            parse_usage_response(&body),
            Err(ProviderError::Schema(_))
        ));
    }
}

// Decodes the payload segment without signature verification; used only for a
// display hint, never for authorization decisions.
fn jwt_payload(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}
