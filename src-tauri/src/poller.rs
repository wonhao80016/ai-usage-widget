use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
const MAX_RETRY_AFTER_SECS: u64 = 3600;
// Reset timestamps jitter by a second or two between responses; only a larger
// move counts as a new window.
const RESET_TOLERANCE_SECS: i64 = 120;
const MIN_MANUAL_REFRESH: Duration = Duration::from_secs(30);
const NOTIFIED_FILE_NAME: &str = "notified.json";

struct Backoff {
    until: i64,
    secs: u64,
}

#[derive(Default)]
struct WindowHistory {
    samples: Vec<(i64, f64)>,
    resets_at: Option<i64>,
}

#[derive(Default)]
struct PollerMemory {
    windows: HashMap<(String, WindowKind), WindowHistory>,
    notified: NotifiedStore,
    backoff: HashMap<String, Backoff>,
}

struct PollOutcome {
    snapshot: AccountSnapshot,
    rate_limited: Option<Option<u64>>,
}

pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let notified_path = match app.path().app_data_dir() {
            Ok(dir) => Some(dir.join(NOTIFIED_FILE_NAME)),
            Err(e) => {
                log::warn!("cannot resolve app data dir; notification state not persisted: {e}");
                None
            }
        };
        let mut memory = PollerMemory {
            notified: NotifiedStore::load(notified_path, now_epoch()),
            ..PollerMemory::default()
        };
        loop {
            run_once(&app, &mut memory).await;
            discard_pending_refresh(&app.state::<AppState>().refresh_requested).await;
            let polled_at = tokio::time::Instant::now();
            let interval = {
                let state = app.state::<AppState>();
                let secs = state.config.read().expect("config lock").settings.poll_interval_sec;
                Duration::from_secs(secs.max(10))
            };
            let state = app.state::<AppState>();
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = state.refresh_requested.notified() => {
                    let wait = refresh_delay(polled_at.elapsed(), interval);
                    if !wait.is_zero() {
                        log::debug!("refresh requested; deferring {}s to limit API calls", wait.as_secs());
                        tokio::time::sleep(wait).await;
                    }
                }
            }
        }
    });
}

// `Notify` keeps one permit for a request made while nobody waits; a request
// made during the deferral or the poll is answered by that poll, not the next.
async fn discard_pending_refresh(requests: &tokio::sync::Notify) {
    let _ = tokio::time::timeout(Duration::ZERO, requests.notified()).await;
}

// Refresh requests are coalesced so the usage APIs are hit at most once per
// MIN_MANUAL_REFRESH (or per poll interval, if shorter).
fn refresh_delay(since_last_poll: Duration, interval: Duration) -> Duration {
    MIN_MANUAL_REFRESH.min(interval).saturating_sub(since_last_poll)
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
                        until: now.saturating_add(i64::try_from(secs).unwrap_or(i64::MAX)),
                        secs,
                    },
                );
            }
            None if snapshot.status == SnapshotStatus::Ok => {
                memory.backoff.remove(&account.id);
                if let Some(limits) = snapshot.limits.as_mut() {
                    for kind in annotate_burn_rate(memory, &account.id, limits) {
                        memory.notified.forget(&account.id, kind.label());
                    }
                    notify_thresholds(app, &mut memory.notified, account, &settings, limits);
                }
            }
            None => {}
        }
        next.push(snapshot);
    }
    memory.notified.save_if_dirty();

    *state.snapshots.write().expect("snapshots lock") = next.clone();
    if let Err(e) = app.emit(SNAPSHOTS_EVENT, &next) {
        log::warn!("emit {SNAPSHOTS_EVENT} failed: {e}");
    }
}

// Doubles per consecutive 429, never below twice the poll interval or the
// server's Retry-After (itself capped at MAX_RETRY_AFTER_SECS), and the doubled
// value is capped at MAX_BACKOFF_SECS.
fn next_backoff_secs(previous: Option<&Backoff>, settings: &Settings, retry_after: Option<u64>) -> u64 {
    let base = settings.poll_interval_sec.max(60).saturating_mul(2);
    let grown = previous.map_or(base, |b| b.secs.saturating_mul(2));
    let retry_after = retry_after.unwrap_or(0).min(MAX_RETRY_AFTER_SECS);
    grown.min(MAX_BACKOFF_SECS).max(retry_after)
}

fn status_after_failure(last_success_at: Option<i64>, now: i64, stale_after_sec: u64) -> SnapshotStatus {
    let stale_after = i64::try_from(stale_after_sec).unwrap_or(i64::MAX);
    match last_success_at {
        Some(t) if now.saturating_sub(t) > stale_after => SnapshotStatus::Stale,
        _ => SnapshotStatus::Error,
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
            until.saturating_sub(now).max(0)
        ));
        snapshot.status = status_after_failure(snapshot.last_success_at, now, settings.stale_after_sec);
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
            snapshot.status = status_after_failure(snapshot.last_success_at, now, settings.stale_after_sec);
        }
    }
    PollOutcome {
        snapshot,
        rate_limited,
    }
}

fn resets_moved_later(previous: Option<i64>, current: Option<i64>) -> bool {
    matches!((previous, current), (Some(p), Some(c)) if c > p.saturating_add(RESET_TOLERANCE_SECS))
}

// Returns the windows whose reset time moved later, i.e. that started a new
// period since the previous sample. A usage drop alone only restarts the
// burn-rate samples.
fn annotate_burn_rate(
    memory: &mut PollerMemory,
    account_id: &str,
    limits: &mut AccountLimits,
) -> Vec<WindowKind> {
    let mut reset = Vec::new();
    for window in &mut limits.windows {
        let key = (account_id.to_string(), window.kind.clone());
        let history = memory.windows.entry(key).or_default();
        let new_period = resets_moved_later(history.resets_at, window.resets_at);
        let usage_dropped = history
            .samples
            .last()
            .is_some_and(|(_, last_pct)| window.used_percent < *last_pct);
        if new_period || usage_dropped {
            history.samples.clear();
        }
        if new_period {
            reset.push(window.kind.clone());
        }
        if window.resets_at.is_some() {
            history.resets_at = window.resets_at;
        }
        history.samples.push((limits.fetched_at, window.used_percent));
        if history.samples.len() > HISTORY_LEN {
            history.samples.remove(0);
        }
        apply_burn_rate(window, &history.samples, limits.fetched_at);
    }
    reset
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
    notified: &mut NotifiedStore,
    account: &AccountConfig,
    settings: &Settings,
    limits: &AccountLimits,
) {
    for window in &limits.windows {
        let label = window.kind.label();
        let highest = settings
            .warn_thresholds
            .iter()
            .copied()
            .filter(|t| window.used_percent >= *t as f64)
            .max();
        if highest.is_none() {
            notified.forget(&account.id, label);
            continue;
        }
        let previous = notified.get(&account.id, label);
        let Some(threshold) = threshold_to_notify(previous, window.resets_at, highest) else {
            continue;
        };
        let body = format!(
            "{} {} window at {:.0}%",
            account.label, label, window.used_percent
        );
        // The desktop plugin sends the toast from a background task and drops its
        // result, so Ok does not mean it was displayed; delivery failures go unseen.
        match app
            .notification()
            .builder()
            .title("AI usage threshold")
            .body(body)
            .show()
        {
            Ok(()) => notified.record(&account.id, label, window.resets_at, threshold),
            Err(e) => log::warn!("notification failed: {e}"),
        }
    }
}

// An entry recorded for an earlier period of the window no longer suppresses
// notifications.
fn threshold_to_notify(
    previous: Option<&NotifiedEntry>,
    resets_at: Option<i64>,
    highest: Option<u8>,
) -> Option<u8> {
    let already = previous
        .filter(|e| !resets_moved_later(e.resets_at, resets_at))
        .map(|e| e.threshold);
    highest.filter(|t| already.map_or(true, |a| *t > a))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotifiedEntry {
    account_id: String,
    window: String,
    resets_at: Option<i64>,
    threshold: u8,
}

// Highest threshold already notified per (account, window label), tagged with
// the window's reset time so a restart does not repeat notifications within the
// same period. Persistence failures are logged and never block polling.
#[derive(Default)]
struct NotifiedStore {
    path: Option<PathBuf>,
    entries: HashMap<(String, String), NotifiedEntry>,
    dirty: bool,
}

impl NotifiedStore {
    fn load(path: Option<PathBuf>, now: i64) -> Self {
        let entries = path.as_deref().map(read_notified).unwrap_or_default();
        Self::from_entries(path, entries, now)
    }

    fn from_entries(path: Option<PathBuf>, entries: Vec<NotifiedEntry>, now: i64) -> Self {
        let loaded = entries.len();
        let entries: HashMap<_, _> = entries
            .into_iter()
            .filter(|e| e.resets_at.map_or(true, |r| r > now))
            .map(|e| ((e.account_id.clone(), e.window.clone()), e))
            .collect();
        let dirty = entries.len() != loaded;
        Self {
            path,
            entries,
            dirty,
        }
    }

    fn get(&self, account_id: &str, window: &str) -> Option<&NotifiedEntry> {
        self.entries.get(&(account_id.to_string(), window.to_string()))
    }

    fn record(&mut self, account_id: &str, window: &str, resets_at: Option<i64>, threshold: u8) {
        let entry = NotifiedEntry {
            account_id: account_id.to_string(),
            window: window.to_string(),
            resets_at,
            threshold,
        };
        self.entries
            .insert((entry.account_id.clone(), entry.window.clone()), entry);
        self.dirty = true;
    }

    fn forget(&mut self, account_id: &str, window: &str) {
        if self
            .entries
            .remove(&(account_id.to_string(), window.to_string()))
            .is_some()
        {
            self.dirty = true;
        }
    }

    fn sorted_entries(&self) -> Vec<&NotifiedEntry> {
        let mut entries: Vec<_> = self.entries.values().collect();
        entries.sort_by(|a, b| (&a.account_id, &a.window).cmp(&(&b.account_id, &b.window)));
        entries
    }

    fn save_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let text = serde_json::to_string_pretty(&self.sorted_entries()).expect("entries serialize");
        if let Err(e) = write_atomic(path, text.as_bytes()) {
            log::warn!("cannot save {}: {e}", path.display());
        }
    }
}

fn read_notified(path: &Path) -> Vec<NotifiedEntry> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!("cannot read {}: {e}", path.display());
            return Vec::new();
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        log::warn!("ignoring malformed {}: {e}", path.display());
        Vec::new()
    })
}

// Temp file, fsync, then rename, as in config.rs: a crash mid-write leaves the
// previous file intact.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with_interval(poll_interval_sec: u64) -> Settings {
        Settings {
            poll_interval_sec,
            ..Settings::default()
        }
    }

    #[test]
    fn backoff_doubles_and_caps() {
        let settings = settings_with_interval(60);
        let first = next_backoff_secs(None, &settings, None);
        assert_eq!(first, 120);
        let second = next_backoff_secs(Some(&Backoff { until: 0, secs: first }), &settings, None);
        assert_eq!(second, 240);
        let capped = next_backoff_secs(Some(&Backoff { until: 0, secs: 800 }), &settings, None);
        assert_eq!(capped, MAX_BACKOFF_SECS);
        let honored = next_backoff_secs(None, &settings, Some(1800));
        assert_eq!(honored, 1800);
    }

    #[test]
    fn backoff_caps_retry_after_and_saturates() {
        let settings = settings_with_interval(60);
        assert_eq!(
            next_backoff_secs(None, &settings, Some(u64::MAX)),
            MAX_RETRY_AFTER_SECS
        );
        let huge = settings_with_interval(u64::MAX);
        assert_eq!(next_backoff_secs(None, &huge, None), MAX_BACKOFF_SECS);
        let grown = next_backoff_secs(Some(&Backoff { until: 0, secs: u64::MAX }), &settings, None);
        assert_eq!(grown, MAX_BACKOFF_SECS);
    }

    #[test]
    fn failure_status_turns_stale_after_threshold() {
        assert_eq!(status_after_failure(None, 1_000, 300), SnapshotStatus::Error);
        assert_eq!(status_after_failure(Some(700), 1_000, 300), SnapshotStatus::Error);
        assert_eq!(status_after_failure(Some(699), 1_000, 300), SnapshotStatus::Stale);
        assert_eq!(
            status_after_failure(Some(i64::MIN), i64::MAX, u64::MAX),
            SnapshotStatus::Error
        );
        assert_eq!(
            status_after_failure(Some(i64::MIN), i64::MAX, 300),
            SnapshotStatus::Stale
        );
    }

    #[test]
    fn manual_refresh_is_throttled() {
        let interval = Duration::from_secs(300);
        assert_eq!(refresh_delay(Duration::from_secs(5), interval), Duration::from_secs(25));
        assert_eq!(refresh_delay(Duration::from_secs(30), interval), Duration::ZERO);
        assert_eq!(refresh_delay(Duration::from_secs(90), interval), Duration::ZERO);
        let short = Duration::from_secs(10);
        assert_eq!(refresh_delay(Duration::from_secs(4), short), Duration::from_secs(6));
    }

    #[tokio::test]
    async fn refresh_requests_during_a_poll_do_not_trigger_another() {
        async fn pending(requests: &tokio::sync::Notify) -> bool {
            tokio::time::timeout(Duration::from_millis(20), requests.notified())
                .await
                .is_ok()
        }
        let requests = tokio::sync::Notify::new();

        requests.notify_one();
        requests.notify_one();
        discard_pending_refresh(&requests).await;
        assert!(!pending(&requests).await);

        discard_pending_refresh(&requests).await;
        requests.notify_one();
        assert!(pending(&requests).await);
    }

    #[test]
    fn reset_detected_only_when_reset_time_moves_later() {
        assert!(!resets_moved_later(None, Some(1_000)));
        assert!(!resets_moved_later(Some(1_000), None));
        assert!(!resets_moved_later(Some(1_000), Some(1_000 + RESET_TOLERANCE_SECS)));
        assert!(!resets_moved_later(Some(1_000), Some(900)));
        assert!(resets_moved_later(Some(1_000), Some(1_000 + RESET_TOLERANCE_SECS + 1)));
        assert!(!resets_moved_later(Some(i64::MAX), Some(i64::MAX)));
    }

    fn limits_at(fetched_at: i64, used_percent: f64, resets_at: i64) -> AccountLimits {
        AccountLimits {
            plan: None,
            windows: vec![LimitWindow {
                kind: WindowKind::FiveHour,
                used_percent,
                resets_at: Some(resets_at),
                burn_rate_pct_per_hour: None,
                exhaust_eta: None,
            }],
            fetched_at,
            account_email: None,
            raw: None,
        }
    }

    #[test]
    fn burn_rate_restarts_on_new_period() {
        let mut memory = PollerMemory::default();
        let samples = |m: &PollerMemory| {
            m.windows[&("a".to_string(), WindowKind::FiveHour)].samples.len()
        };

        let reset = annotate_burn_rate(&mut memory, "a", &mut limits_at(0, 10.0, 18_000));
        assert!(reset.is_empty());
        let mut second = limits_at(3_600, 20.0, 18_001);
        assert!(annotate_burn_rate(&mut memory, "a", &mut second).is_empty());
        assert_eq!(samples(&memory), 2);
        assert_eq!(second.windows[0].burn_rate_pct_per_hour, Some(10.0));

        let mut next_period = limits_at(7_200, 30.0, 36_000);
        let reset = annotate_burn_rate(&mut memory, "a", &mut next_period);
        assert_eq!(reset, vec![WindowKind::FiveHour]);
        assert_eq!(samples(&memory), 1);
        assert_eq!(next_period.windows[0].burn_rate_pct_per_hour, None);

        let reset = annotate_burn_rate(&mut memory, "a", &mut limits_at(9_000, 5.0, 36_000));
        assert!(reset.is_empty());
        assert_eq!(samples(&memory), 1);
    }

    fn entry(resets_at: Option<i64>, threshold: u8) -> NotifiedEntry {
        NotifiedEntry {
            account_id: "a".into(),
            window: "5h".into(),
            resets_at,
            threshold,
        }
    }

    #[test]
    fn notifies_only_new_higher_thresholds_within_a_period() {
        assert_eq!(threshold_to_notify(None, Some(1_000), Some(75)), Some(75));
        assert_eq!(threshold_to_notify(None, Some(1_000), None), None);
        let seen = entry(Some(1_000), 75);
        assert_eq!(threshold_to_notify(Some(&seen), Some(1_000), Some(75)), None);
        assert_eq!(threshold_to_notify(Some(&seen), Some(1_030), Some(75)), None);
        assert_eq!(threshold_to_notify(Some(&seen), Some(1_000), Some(90)), Some(90));
        assert_eq!(threshold_to_notify(Some(&seen), Some(20_000), Some(75)), Some(75));
        let undated = entry(None, 90);
        assert_eq!(threshold_to_notify(Some(&undated), Some(1_000), Some(90)), None);
    }

    #[test]
    fn notified_store_drops_expired_entries_on_load() {
        let store = NotifiedStore::from_entries(
            None,
            vec![
                entry(Some(500), 90),
                NotifiedEntry {
                    window: "7d".into(),
                    ..entry(Some(2_000), 75)
                },
                NotifiedEntry {
                    window: "7d Fable".into(),
                    ..entry(None, 100)
                },
            ],
            1_000,
        );
        assert!(store.get("a", "5h").is_none());
        assert_eq!(store.get("a", "7d").map(|e| e.threshold), Some(75));
        assert_eq!(store.get("a", "7d Fable").map(|e| e.threshold), Some(100));
        assert!(store.dirty);
    }

    #[test]
    fn notified_store_round_trips_through_file() {
        let dir = std::env::temp_dir().join(format!("ais-notified-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(NOTIFIED_FILE_NAME);

        let mut store = NotifiedStore::load(Some(path.clone()), 1_000);
        assert!(store.entries.is_empty());
        store.record("a", "5h", Some(5_000), 90);
        store.record("b", "7d GPT-5.3-Codex-Spark", Some(9_000), 75);
        store.forget("b", "missing");
        store.save_if_dirty();
        assert!(!store.dirty);
        assert!(!path.with_extension("json.tmp").exists());

        let reloaded = NotifiedStore::load(Some(path.clone()), 6_000);
        assert!(reloaded.get("a", "5h").is_none());
        assert_eq!(
            reloaded.get("b", "7d GPT-5.3-Codex-Spark").map(|e| e.threshold),
            Some(75)
        );

        std::fs::write(&path, b"not json").unwrap();
        assert!(NotifiedStore::load(Some(path), 0).entries.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
