use std::path::Path;

use async_trait::async_trait;
use serde_json::Value;

use super::{
    check_status, local_today, now_epoch, parse_epoch_or_iso, read_json_file, top_level_keys,
    AccountLimits,
    Credentials, Identity, LimitWindow, LocalUsage, ProviderAdapter, ProviderError, ProviderKind,
    WindowKind,
};

pub const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
// Header value copied from the official CLI's OAuth calls; the endpoint is undocumented.
pub const OAUTH_BETA_HEADER: &str = "oauth-2025-04-20";
pub const USER_AGENT: &str = "ai-integrity-surface/0.1";

const CREDENTIALS_FILE: &str = ".credentials.json";
const IDENTITY_FILE: &str = ".claude.json";
const STATS_CACHE_FILE: &str = "stats-cache.json";

pub struct ClaudeAdapter;

#[async_trait]
impl ProviderAdapter for ClaudeAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Claude
    }

    async fn read_credentials(&self, config_dir: &Path) -> Result<Credentials, ProviderError> {
        let path = config_dir.join(CREDENTIALS_FILE);
        if !path.exists() {
            return Err(ProviderError::CredentialsMissing(path.display().to_string()));
        }
        let root = read_json_file(&path).await?;
        let oauth = root
            .get("claudeAiOauth")
            .ok_or_else(|| ProviderError::Schema("claudeAiOauth missing".into()))?;
        let access_token = oauth
            .get("accessToken")
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::Schema("claudeAiOauth.accessToken missing".into()))?
            .to_string();
        Ok(Credentials {
            access_token,
            refresh_token: oauth
                .get("refreshToken")
                .and_then(Value::as_str)
                .map(str::to_string),
            expires_at: oauth.get("expiresAt").and_then(Value::as_i64),
            account_id: None,
            extra: oauth.clone(),
        })
    }

    async fn fetch_limits(
        &self,
        http: &reqwest::Client,
        creds: &Credentials,
    ) -> Result<AccountLimits, ProviderError> {
        let resp = http
            .get(USAGE_URL)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", creds.access_token))
            .header("anthropic-beta", OAUTH_BETA_HEADER)
            .header("user-agent", USER_AGENT)
            .send()
            .await?;
        let resp = check_status(resp).await?;
        let body: Value = resp.json().await?;
        parse_usage_response(&body)
    }

    async fn read_local_usage(&self, config_dir: &Path) -> Result<LocalUsage, ProviderError> {
        let root = read_json_file(&config_dir.join(STATS_CACHE_FILE)).await?;
        parse_stats_cache(&root, &local_today().to_string())
    }

    async fn identify(
        &self,
        config_dir: &Path,
        creds: &Credentials,
    ) -> Result<Identity, ProviderError> {
        let plan = creds
            .extra
            .get("subscriptionType")
            .and_then(Value::as_str)
            .map(str::to_string);
        // The default install keeps `.claude.json` next to the `.claude`
        // directory (in $HOME), while CLAUDE_CONFIG_DIR installs keep it inside.
        let candidates = [
            Some(config_dir.join(IDENTITY_FILE)),
            config_dir.parent().map(|p| p.join(IDENTITY_FILE)),
        ];
        let Some(path) = candidates.into_iter().flatten().find(|p| p.exists()) else {
            return Ok(Identity {
                account_id: None,
                email: None,
                plan,
            });
        };
        let root = read_json_file(&path).await?;
        let account = root.get("oauthAccount");
        Ok(Identity {
            account_id: account
                .and_then(|a| a.get("accountUuid"))
                .and_then(Value::as_str)
                .map(str::to_string),
            email: account
                .and_then(|a| a.get("emailAddress"))
                .and_then(Value::as_str)
                .map(str::to_string),
            plan,
        })
    }
}

// Shape confirmed against a live response on 2026-09-15. `five_hour` and
// `seven_day` are the plan-level windows; `limits[]` repeats them and adds
// model-scoped weekly entries, of which only the scoped ones are taken here.
fn parse_usage_response(body: &Value) -> Result<AccountLimits, ProviderError> {
    let mut windows = Vec::new();
    for (key, kind) in [("five_hour", WindowKind::FiveHour), ("seven_day", WindowKind::Weekly)] {
        if let Some(w) = body.get(key) {
            if let Some(pct) = w.get("utilization").and_then(Value::as_f64) {
                windows.push(LimitWindow {
                    kind,
                    used_percent: pct,
                    resets_at: w.get("resets_at").and_then(parse_epoch_or_iso),
                    burn_rate_pct_per_hour: None,
                    exhaust_eta: None,
                });
            }
        }
    }
    if let Some(limits) = body.get("limits").and_then(Value::as_array) {
        for entry in limits {
            let scope_name = entry
                .pointer("/scope/model/display_name")
                .and_then(Value::as_str);
            let (Some(name), Some(pct)) = (scope_name, entry.get("percent").and_then(Value::as_f64))
            else {
                continue;
            };
            let group = entry.get("group").and_then(Value::as_str).unwrap_or("?");
            let label = match group {
                "weekly" => "7d",
                "session" => "5h",
                other => other,
            };
            windows.push(LimitWindow {
                kind: WindowKind::Other(format!("{label} {name}")),
                used_percent: pct,
                resets_at: entry.get("resets_at").and_then(parse_epoch_or_iso),
                burn_rate_pct_per_hour: None,
                exhaust_eta: None,
            });
        }
    }
    if windows.is_empty() {
        return Err(ProviderError::Schema(format!(
            "no five_hour/seven_day windows; top-level keys: {:?}",
            top_level_keys(body)
        )));
    }
    Ok(AccountLimits {
        plan: None,
        windows,
        fetched_at: now_epoch(),
        account_email: None,
        raw: Some(body.clone()),
    })
}

// `dailyModelTokens[]` entry layout beyond `date` is not documented; only
// numeric leaves reached through a key containing "token" are counted so
// message/session counters in the same entry are excluded.
fn parse_stats_cache(root: &Value, today: &str) -> Result<LocalUsage, ProviderError> {
    let models = root
        .get("modelUsage")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            ProviderError::Schema(format!(
                "stats-cache without modelUsage; top-level keys: {:?}",
                top_level_keys(root)
            ))
        })?;
    let mut usage = LocalUsage::default();
    for model in models.values() {
        usage.input_tokens += u64_field(model, "inputTokens");
        usage.output_tokens += u64_field(model, "outputTokens");
        usage.cache_read_tokens += u64_field(model, "cacheReadInputTokens");
        usage.cache_creation_tokens += u64_field(model, "cacheCreationInputTokens");
    }
    usage.total_tokens = usage.input_tokens
        + usage.output_tokens
        + usage.cache_read_tokens
        + usage.cache_creation_tokens;
    if let Some(days) = root.get("dailyModelTokens").and_then(Value::as_array) {
        usage.today_tokens = days
            .iter()
            .filter(|d| d.get("date").and_then(Value::as_str) == Some(today))
            .map(|d| sum_token_leaves(d, false))
            .sum();
    }
    usage.computed_at = Some(now_epoch());
    Ok(usage)
}

fn sum_token_leaves(v: &Value, in_token_scope: bool) -> u64 {
    match v {
        Value::Number(n) if in_token_scope => n.as_u64().unwrap_or(0),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| {
                let scoped = in_token_scope || k.to_ascii_lowercase().contains("token");
                sum_token_leaves(v, scoped)
            })
            .sum(),
        Value::Array(items) => items
            .iter()
            .map(|v| sum_token_leaves(v, in_token_scope))
            .sum(),
        _ => 0,
    }
}

fn u64_field(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE_RESPONSE: &str = r#"{
        "five_hour": {
            "utilization": 36.0,
            "resets_at": "2026-09-15T15:40:00.394890+00:00",
            "limit_dollars": null,
            "locked_reason": null
        },
        "seven_day": {
            "utilization": 59.0,
            "resets_at": "2026-09-15T15:00:00.394915+00:00"
        },
        "seven_day_opus": null,
        "nimbus_quill": { "utilization": 0.0, "resets_at": null },
        "extra_usage": { "is_enabled": false },
        "limits": [
            {
                "kind": "session",
                "group": "session",
                "percent": 36,
                "severity": "normal",
                "resets_at": "2026-09-15T15:40:00.394890+00:00",
                "scope": null,
                "is_active": false
            },
            {
                "kind": "weekly_all",
                "group": "weekly",
                "percent": 59,
                "resets_at": "2026-09-15T15:00:00.394915+00:00",
                "scope": null,
                "is_active": true
            },
            {
                "kind": "weekly_scoped",
                "group": "weekly",
                "percent": 43,
                "resets_at": "2026-09-15T15:00:00.395113+00:00",
                "scope": { "model": { "id": null, "display_name": "Fable" }, "surface": null },
                "is_active": false
            }
        ],
        "spend": { "percent": 0 },
        "member_dashboard_available": false
    }"#;

    #[test]
    fn parses_live_response_shape() {
        let body: Value = serde_json::from_str(LIVE_RESPONSE).unwrap();
        let limits = parse_usage_response(&body).unwrap();
        assert_eq!(limits.windows.len(), 3);

        assert_eq!(limits.windows[0].kind, WindowKind::FiveHour);
        assert_eq!(limits.windows[0].used_percent, 36.0);
        assert_eq!(limits.windows[0].resets_at, Some(1789486800));

        assert_eq!(limits.windows[1].kind, WindowKind::Weekly);
        assert_eq!(limits.windows[1].used_percent, 59.0);

        assert_eq!(
            limits.windows[2].kind,
            WindowKind::Other("7d Fable".to_string())
        );
        assert_eq!(limits.windows[2].used_percent, 43.0);
    }

    #[test]
    fn rejects_unknown_shape() {
        let body: Value = serde_json::json!({ "foo": 1 });
        assert!(matches!(
            parse_usage_response(&body),
            Err(ProviderError::Schema(_))
        ));
    }

    #[test]
    fn sums_stats_cache() {
        let root = serde_json::json!({
            "modelUsage": {
                "claude-a": { "inputTokens": 100, "outputTokens": 50, "cacheReadInputTokens": 300, "cacheCreationInputTokens": 20 },
                "claude-b": { "inputTokens": 10, "outputTokens": 5 }
            },
            "dailyModelTokens": [
                { "date": "2026-09-14", "tokensByModel": { "claude-a": 999 } },
                { "date": "2026-09-15", "messageCount": 7, "tokensByModel": { "claude-a": 40, "claude-b": 2 } }
            ]
        });
        let usage = parse_stats_cache(&root, "2026-09-15").unwrap();
        assert_eq!(usage.input_tokens, 110);
        assert_eq!(usage.output_tokens, 55);
        assert_eq!(usage.cache_read_tokens, 300);
        assert_eq!(usage.today_tokens, 42);
        assert_eq!(usage.total_tokens, 485);
        let rate = usage.cache_hit_rate().unwrap();
        assert!((rate - 300.0 / 430.0).abs() < 1e-9);

        let bad = serde_json::json!({ "version": 1 });
        assert!(matches!(
            parse_stats_cache(&bad, "2026-09-15"),
            Err(ProviderError::Schema(_))
        ));
    }
}
