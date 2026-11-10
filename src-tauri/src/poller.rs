use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::config::{AccountConfig, Settings};
use crate::provider::{
    adapter_for, now_epoch, AccountLimits, Identity, LimitWindow, LocalUsage, ProviderError,
    ProviderKind, WindowKind,
};
use crate::state::AppState;

pub const SNAPSHOTS_EVENT: &str = "snapshots-updated";

const HISTORY_LEN: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotStatus {
    Ok,
    Stale,
    Error,
    Pending,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSnapshot {
    pub id: String,
    pub provider: ProviderKind,
    pub label: String,
    pub color: Option<String>,
    pub status: SnapshotStatus,
    pub limits: Option<AccountLimits>,
    pub identity: Option<Identity>,
    pub local: Option<LocalUsage>,
    pub error: Option<String>,
    pub last_success_at: Option<i64>,
}

impl AccountSnapshot {
    pub fn pending(account: &AccountConfig) -> Self {
        Self {
            id: account.id.clone(),
            provider: account.provider,
            label: account.label.clone(),
            color: account.color.clone(),
            status: SnapshotStatus::Pending,
            limits: None,
            identity: None,
            local: None,
            error: None,
            last_success_at: None,
        }
    }
}

const MAX_BACKOFF_SECS: u64 = 900;

struct Backoff {
    until: i64,
    secs: u64,
}

#[derive(Default)]
struct PollerMemory {
    samples: HashMap<(String, WindowKind), Vec<(i64, f64)>>,
    notified: HashMap<(String, WindowKind), u8>,
    backoff: HashMap<String, Backoff>,
}

struct PollOutcome {
    snapshot: AccountSnapshot,
    rate_limited: Option<Option<u64>>,
}

pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut memory = PollerMemory::default();
        loop {
            run_once(&app, &mut memory).await;
            let interval = {
                let state = app.state::<AppState>();
                let secs = state.config.read().expect("config lock").settings.poll_interval_sec;
                Duration::from_secs(secs.max(10))
            };
            let state = app.state::<AppState>();
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = state.refresh_requested.notified() => {}
            }
        }
    });
}

async fn run_once(app: &AppHandle, memory: &mut PollerMemory) {
    let state = app.state::<AppState>();
    let (accounts, settings) = {
        let config = state.config.read().expect("config lock");
        (config.accounts.clone(), config.settings.clone())
    };
    let previous: HashMap<String, AccountSnapshot> = state
        .snapshots
        .read()
        .expect("snapshots lock")
        .iter()
        .map(|s| (s.id.clone(), s.clone()))
        .collect();

    let mut next = Vec::with_capacity(accounts.len());
    for account in &accounts {
        let prev = previous
            .get(&account.id)
            .cloned()
            .unwrap_or_else(|| AccountSnapshot::pending(account));
        let now = now_epoch();
        let held_until = memory
            .backoff
            .get(&account.id)
            .filter(|b| b.until > now)
            .map(|b| b.until);
        let PollOutcome {
            mut snapshot,
            rate_limited,
        } = poll_account(&state.http, account, &settings, prev, held_until).await;

        match rate_limited {
            Some(retry_after) => {
                let secs = next_backoff_secs(memory.backoff.get(&account.id), &settings, retry_after);
                log::warn!("[{}] rate limited; backing off {secs}s", account.id);
                snapshot.error = Some(format!(
                    "rate limited by the usage API; retrying in {secs}s"
                ));
                memory.backoff.insert(
                    account.id.clone(),
                    Backoff {
                        until: now + secs as i64,
                        secs,
                    },
                );
            }
            None if snapshot.status == SnapshotStatus::Ok => {
                memory.backoff.remove(&account.id);
                if let Some(limits) = snapshot.limits.as_mut() {
                    annotate_burn_rate(memory, &account.id, limits);
                    notify_thresholds(app, memory, account, &settings, limits);
                }
            }
            None => {}
        }
        next.push(snapshot);
    }

    *state.snapshots.write().expect("snapshots lock") = next.clone();
    if let Err(e) = app.emit(SNAPSHOTS_EVENT, &next) {
        log::warn!("emit {SNAPSHOTS_EVENT} failed: {e}");
    }
}

// Doubles per consecutive 429, never below twice the poll interval or the
// server's Retry-After, capped at MAX_BACKOFF_SECS.
fn next_backoff_secs(previous: Option<&Backoff>, settings: &Settings, retry_after: Option<u64>) -> u64 {
    let base = settings.poll_interval_sec.max(60) * 2;
    let grown = previous.map_or(base, |b| b.secs * 2);
    grown.min(MAX_BACKOFF_SECS).max(retry_after.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_caps() {
        let settings = Settings {
            poll_interval_sec: 60,
            ..Settings::default()
        };
        let first = next_backoff_secs(None, &settings, None);
        assert_eq!(first, 120);
        let second = next_backoff_secs(Some(&Backoff { until: 0, secs: first }), &settings, None);
        assert_eq!(second, 240);
        let capped = next_backoff_secs(Some(&Backoff { until: 0, secs: 800 }), &settings, None);
        assert_eq!(capped, MAX_BACKOFF_SECS);
        let honored = next_backoff_secs(None, &settings, Some(1800));
        assert_eq!(honored, 1800);
    }
}

async fn poll_account(
    http: &reqwest::Client,
    account: &AccountConfig,
    settings: &Settings,
    prev: AccountSnapshot,
    held_until: Option<i64>,
) -> PollOutcome {
    let adapter = adapter_for(account.provider);
    let now = now_epoch();
    let mut snapshot = prev;

    match adapter.read_local_usage(&account.config_dir).await {
        Ok(local) => snapshot.local = Some(local),
        Err(e) => log::debug!("[{}] local usage unavailable: {e}", account.id),
    }

    if let Some(until) = held_until {
        snapshot.error = Some(format!(
            "rate limited by the usage API; retrying in {}s",
            (until - now).max(0)
        ));
        return PollOutcome {
            snapshot,
            rate_limited: None,
        };
    }

    let result = async {
        let creds = adapter.read_credentials(&account.config_dir).await?;
        if creds.is_expired(now) {
            return Err(ProviderError::TokenExpired);
        }
        let limits = adapter.fetch_limits(http, &creds).await?;
        let identity = adapter
            .identify(&account.config_dir, &creds)
            .await
            .ok()
            .map(|mut id| {
                if id.email.is_none() {
                    id.email = limits.account_email.clone();
                }
                id
            });
        Ok::<_, ProviderError>((limits, identity))
    }
    .await;

    let mut rate_limited = None;
    match result {
        Ok((mut limits, identity)) => {
            if !settings.debug_raw {
                limits.raw = None;
            }
            snapshot.limits = Some(limits);
            if identity.is_some() {
                snapshot.identity = identity;
            }
            snapshot.error = None;
            snapshot.last_success_at = Some(now);
            snapshot.status = SnapshotStatus::Ok;
        }
        Err(e) => {
            log::warn!("[{}] poll failed: {e}", account.id);
            if let ProviderError::RateLimited { retry_after_secs } = &e {
                rate_limited = Some(*retry_after_secs);
            }
            snapshot.error = Some(e.to_string());
            snapshot.status = match snapshot.last_success_at {
                Some(t) if now - t <= settings.stale_after_sec as i64 => SnapshotStatus::Error,
                Some(_) => SnapshotStatus::Stale,
                None => SnapshotStatus::Error,
            };
        }
    }
    PollOutcome {
        snapshot,
        rate_limited,
    }
}

fn annotate_burn_rate(memory: &mut PollerMemory, account_id: &str, limits: &mut AccountLimits) {
    for window in &mut limits.windows {
        let key = (account_id.to_string(), window.kind.clone());
        let samples = memory.samples.entry(key).or_default();
        if let Some((_, last_pct)) = samples.last() {
            if window.used_percent < *last_pct {
                samples.clear();
            }
        }
        samples.push((limits.fetched_at, window.used_percent));
        if samples.len() > HISTORY_LEN {
            samples.remove(0);
        }
        apply_burn_rate(window, samples, limits.fetched_at);
    }
}

fn apply_burn_rate(window: &mut LimitWindow, samples: &[(i64, f64)], now: i64) {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return;
    };
    let elapsed = last.0 - first.0;
    if elapsed < 60 {
        return;
    }
    let delta = last.1 - first.1;
    let rate_per_hour = delta / (elapsed as f64 / 3600.0);
    window.burn_rate_pct_per_hour = Some(rate_per_hour);
    if rate_per_hour > 0.0 {
        let hours_left = (100.0 - window.used_percent) / rate_per_hour;
        let eta = now + (hours_left * 3600.0) as i64;
        window.exhaust_eta = match window.resets_at {
            Some(reset) if reset < eta => None,
            _ => Some(eta),
        };
    }
}

fn notify_thresholds(
    app: &AppHandle,
    memory: &mut PollerMemory,
    account: &AccountConfig,
    settings: &Settings,
    limits: &AccountLimits,
) {
    for window in &limits.windows {
        let key = (account.id.clone(), window.kind.clone());
        let highest = settings
            .warn_thresholds
            .iter()
            .copied()
            .filter(|t| window.used_percent >= *t as f64)
            .max();
        let already = memory.notified.get(&key).copied();
        match highest {
            Some(t) if already.map_or(true, |a| t > a) => {
                let body = format!(
                    "{} {:?} window at {:.0}%",
                    account.label, window.kind, window.used_percent
                );
                if let Err(e) = app
                    .notification()
                    .builder()
                    .title("AI usage threshold")
                    .body(body)
                    .show()
                {
                    log::warn!("notification failed: {e}");
                }
                memory.notified.insert(key, t);
            }
            Some(_) => {}
            None => {
                memory.notified.remove(&key);
            }
        }
    }
}
