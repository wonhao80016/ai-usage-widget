use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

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
        let email = tokens
            .get("id_token")
            .and_then(Value::as_str)
            .and_then(jwt_payload)
            .and_then(|claims| {
                claims
                    .get("email")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        Ok(Credentials {
            access_token,
            expires_at: None,
            account_id: tokens
                .get("account_id")
                .and_then(Value::as_str)
                .map(str::to_string),
            plan: None,
            email,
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
            read_state_db(&db_path, &config_dir, day_start_ms)
        })
        .await?
    }

    async fn identify(
        &self,
        _config_dir: &Path,
        creds: &Credentials,
    ) -> Result<Identity, ProviderError> {
        Ok(Identity {
            account_id: creds.account_id.clone(),
            email: creds.email.clone(),
            plan: creds.plan.clone(),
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

const FIVE_HOUR_SECS: i64 = 5 * 3600;
const WEEK_SECS: i64 = 7 * 86_400;

// Within 5% of the nominal length; anything else keeps its own label so it
// never shares burn-rate samples or notification state with the 5h/7d windows.
fn is_near(seconds: i64, nominal: i64) -> bool {
    seconds.abs_diff(nominal).saturating_mul(20) <= nominal.unsigned_abs()
}

fn window_length_label(seconds: Option<i64>) -> String {
    match seconds {
        Some(s) if is_near(s, FIVE_HOUR_SECS) => "5h".to_string(),
        Some(s) if is_near(s, WEEK_SECS) => "7d".to_string(),
        Some(s) if s > 0 && s % 86_400 == 0 => format!("{}d", s / 86_400),
        Some(s) if s > 0 && s % 3600 == 0 => format!("{}h", s / 3600),
        Some(s) if s > 0 => format!("{}m", s / 60 + i64::from(s % 60 != 0)),
        _ => "?".to_string(),
    }
}

fn kind_from_window(seconds: Option<i64>, scope: Option<&str>) -> WindowKind {
    let base = window_length_label(seconds);
    match (base.as_str(), scope) {
        ("5h", None) => WindowKind::FiveHour,
        ("7d", None) => WindowKind::Weekly,
        (_, None) => WindowKind::Other(base),
        (_, Some(name)) => WindowKind::Other(format!("{base} {name}")),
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

// `threads.tokens_used` is a single cumulative total per thread; input/output/cache
// breakdown is not available from this table.
fn read_state_db(
    path: &Path,
    config_dir: &Path,
    day_start_ms: i64,
) -> Result<LocalUsage, ProviderError> {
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
    Ok(LocalUsage {
        total_tokens: total.max(0) as u64,
        today_tokens: today_tokens(&conn, config_dir, day_start_ms)?,
        computed_at: Some(now_epoch()),
        ..LocalUsage::default()
    })
}

// A thread updated today may have started earlier, so its cumulative
// `tokens_used` overstates today. The rollout's timestamped token_count events
// give the part used since `day_start_ms`; whole-thread totals are the fallback.
fn today_tokens(
    conn: &rusqlite::Connection,
    config_dir: &Path,
    day_start_ms: i64,
) -> Result<u64, ProviderError> {
    let mut stmt = match conn.prepare(
        "SELECT rollout_path, tokens_used FROM threads
         WHERE CAST(updated_at_ms AS INTEGER) >= ?1",
    ) {
        Ok(stmt) => stmt,
        Err(e) => {
            log::debug!("threads.rollout_path unavailable ({e}); counting whole threads");
            let today: i64 = conn.query_row(
                "SELECT COALESCE(SUM(tokens_used), 0) FROM threads
                 WHERE CAST(updated_at_ms AS INTEGER) >= ?1",
                [day_start_ms],
                |row| row.get(0),
            )?;
            return Ok(today.max(0) as u64);
        }
    };
    let threads = stmt
        .query_map([day_start_ms], |row| {
            Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<i64>>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    rollout_cache().retain(|_, entry| entry.day_start_ms == day_start_ms);
    let root = match std::fs::canonicalize(config_dir) {
        Ok(root) => Some(root),
        Err(e) => {
            log::debug!("cannot resolve {} ({e}); counting whole threads", config_dir.display());
            None
        }
    };
    let mut today = 0u64;
    for (rollout_path, tokens_used) in threads {
        let since_day_start = rollout_path
            .as_deref()
            .zip(root.as_deref())
            .and_then(|(raw, root)| account_rollout(Path::new(raw), root))
            .and_then(|path| rollout_tokens(&path, day_start_ms));
        let tokens = since_day_start.unwrap_or_else(|| tokens_used.unwrap_or(0).max(0) as u64);
        today = today.saturating_add(tokens);
    }
    Ok(today)
}

// Rollout paths come from the CLI's database. Only regular files under the
// account directory are read, and paths off the account's local drive (UNC,
// device, other drives) are rejected before any file-system call can block.
fn account_rollout(raw: &Path, root: &Path) -> Option<PathBuf> {
    if !on_same_local_drive(raw, root) {
        log::debug!("rollout path {} rejected; counting whole thread", raw.display());
        return None;
    }
    let path = match std::fs::canonicalize(raw) {
        Ok(path) => path,
        Err(e) => {
            log::debug!("rollout {} unreadable ({e}); counting whole thread", raw.display());
            return None;
        }
    };
    let is_file = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file());
    if !(is_file && path.starts_with(root)) {
        log::debug!("rollout {} outside the account directory; counting whole thread", path.display());
        return None;
    }
    Some(path)
}

#[cfg(windows)]
fn on_same_local_drive(path: &Path, root: &Path) -> bool {
    use std::path::{Component, Prefix};

    fn drive(path: &Path) -> Option<u8> {
        match path.components().next()? {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    Some(letter.to_ascii_uppercase())
                }
                _ => None,
            },
            _ => None,
        }
    }
    path.has_root()
        && drive(path).is_some_and(|letter| drive(root) == Some(letter))
        && !path.components().any(|c| c == Component::ParentDir)
}

#[cfg(not(windows))]
fn on_same_local_drive(path: &Path, _root: &Path) -> bool {
    path.is_absolute() && !path.components().any(|c| c == std::path::Component::ParentDir)
}

struct RolloutEntry {
    len: u64,
    modified: Option<SystemTime>,
    day_start_ms: i64,
    tokens: Option<u64>,
    scan: RolloutScan,
}

type RolloutCache = HashMap<PathBuf, RolloutEntry>;

// Rollouts of long threads reach tens of MB; an unchanged file is not read again,
// and a file that only grew is read from where the previous scan stopped.
static ROLLOUT_CACHE: LazyLock<Mutex<RolloutCache>> = LazyLock::new(Default::default);

// Never hold the guard across file I/O: a slow read would stall every account.
fn rollout_cache() -> MutexGuard<'static, RolloutCache> {
    ROLLOUT_CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn rollout_tokens(path: &Path, day_start_ms: i64) -> Option<u64> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) => {
            log::debug!("rollout {} unreadable ({e}); counting whole thread", path.display());
            return None;
        }
    };
    let (len, modified) = (meta.len(), meta.modified().ok());
    let resume_from = match rollout_cache().get(path) {
        Some(entry) if entry.day_start_ms != day_start_ms => None,
        Some(entry) if entry.len == len && entry.modified == modified => return entry.tokens,
        Some(entry) if len > entry.len => Some(entry.scan.clone()),
        _ => None,
    };
    match scan_rollout(path, resume_from, day_start_ms) {
        Ok((entry, _resumed)) => {
            let tokens = entry.tokens;
            rollout_cache().insert(path.to_path_buf(), entry);
            tokens
        }
        Err(e) => {
            log::debug!("rollout {} unreadable ({e}); counting whole thread", path.display());
            None
        }
    }
}

// Resumes `previous` only if the file still starts with the bytes it scanned;
// otherwise the whole file is read. The flag reports whether it resumed.
fn scan_rollout(
    path: &Path,
    previous: Option<RolloutScan>,
    day_start_ms: i64,
) -> std::io::Result<(RolloutEntry, bool)> {
    let mut file = File::open(path)?;
    let resumed = previous.filter(|scan| scan.is_prefix_of(&mut file));
    let was_resumed = resumed.is_some();
    let mut scan = resumed.unwrap_or_default();
    file.seek(SeekFrom::Start(scan.consumed))?;
    let mut reader = BufReader::new(file);
    let (tokens, len) = scan.feed(&mut reader, day_start_ms);
    let modified = reader.get_ref().metadata().ok().and_then(|m| m.modified().ok());
    let entry = RolloutEntry {
        len,
        modified,
        day_start_ms,
        tokens,
        scan,
    };
    Ok((entry, was_resumed))
}

const TOKEN_COUNT_MARKER: &[u8] = b"\"token_count\"";
const FINGERPRINT_LEN: usize = 64;

// State after the last complete line. `head` and `tail` keep the first bytes of
// the file and the bytes just before `consumed`, to detect a rewritten file.
#[derive(Clone, Default)]
struct RolloutScan {
    consumed: u64,
    head: Vec<u8>,
    tail: Vec<u8>,
    before_day: u64,
    latest_today: Option<u64>,
    seen: bool,
}

impl RolloutScan {
    // `info.total_token_usage.total_tokens` is cumulative per thread, so today's
    // usage is the last value since day start minus the last one before it. None
    // when no parsable token_count event has been seen.
    fn tokens(&self) -> Option<u64> {
        self.seen
            .then(|| self.latest_today.map_or(0, |t| t.saturating_sub(self.before_day)))
    }

    fn apply(&mut self, line: &[u8], day_start_ms: i64) {
        if !line.windows(TOKEN_COUNT_MARKER.len()).any(|w| w == TOKEN_COUNT_MARKER) {
            return;
        }
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if event.get("type").and_then(Value::as_str) != Some("event_msg")
            || event.pointer("/payload/type").and_then(Value::as_str) != Some("token_count")
        {
            return;
        }
        let Some(total) = event
            .pointer("/payload/info/total_token_usage/total_tokens")
            .and_then(Value::as_u64)
        else {
            return;
        };
        let Some(at_ms) = event
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.timestamp_millis())
        else {
            return;
        };
        self.seen = true;
        if at_ms < day_start_ms {
            self.before_day = total;
        } else {
            self.latest_today = Some(total);
        }
    }

    fn commit(&mut self, line: &[u8], day_start_ms: i64) {
        let head_room = FINGERPRINT_LEN.saturating_sub(self.head.len()).min(line.len());
        self.head.extend_from_slice(&line[..head_room]);
        self.tail
            .extend_from_slice(&line[line.len().saturating_sub(FINGERPRINT_LEN)..]);
        let excess = self.tail.len().saturating_sub(FINGERPRINT_LEN);
        self.tail.drain(..excess);
        self.consumed += line.len() as u64;
        self.apply(line, day_start_ms);
    }

    // An unterminated last line may still be mid-write, so it counts toward the
    // returned tokens but is not committed. Returns the tokens and the end offset.
    fn feed(&mut self, reader: &mut impl BufRead, day_start_ms: i64) -> (Option<u64>, u64) {
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return (self.tokens(), self.consumed),
                Ok(_) if line.ends_with(b"\n") => self.commit(&line, day_start_ms),
                Ok(partial) => {
                    let mut with_partial = self.clone();
                    with_partial.apply(&line, day_start_ms);
                    return (with_partial.tokens(), self.consumed + partial as u64);
                }
            }
        }
    }

    fn is_prefix_of(&self, file: &mut File) -> bool {
        let mut matches_at = |offset: u64, expected: &[u8]| {
            let mut actual = vec![0; expected.len()];
            file.seek(SeekFrom::Start(offset)).is_ok()
                && file.read_exact(&mut actual).is_ok()
                && actual == expected
        };
        matches_at(0, &self.head)
            && matches_at(self.consumed - self.tail.len() as u64, &self.tail)
    }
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
        let usage = read_state_db(&db, &dir, 5000).unwrap();
        assert_eq!(usage.total_tokens, 157);
        assert_eq!(usage.today_tokens, 57);
        assert!(usage.cache_hit_rate().is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    const DAY_START_MS: i64 = 1_794_326_400_000;

    fn token_count_line(timestamp: &str, total: u64) -> String {
        format!(
            r#"{{"timestamp":"{timestamp}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":1,"total_tokens":{total}}}}},"rate_limits":null}}}}"#
        )
    }

    #[test]
    fn rollout_counts_only_usage_since_day_start() {
        let lines = [
            r#"{"timestamp":"2026-11-10T08:00:00.000Z","type":"session_meta","payload":{"id":"x"}}"#.to_string(),
            token_count_line("2026-11-10T09:00:00.000Z", 100),
            token_count_line("2026-11-10T15:59:59.999Z", 400),
            r#"{"timestamp":"2026-11-10T16:00:01.000Z","type":"event_msg","payload":{"type":"token_count","info":null}}"#.to_string(),
            token_count_line("2026-11-10T16:30:00.000Z", 650),
            token_count_line("2026-11-10T17:00:00.000Z", 900),
            r#"{"timestamp":"2026-11-10T17:01:00.000Z","type":"event_msg","payload":{"type":"token_co"#.to_string(),
        ];
        let text = lines.join("\n");
        assert_eq!(tokens_in(&text), Some(500));

        let only_yesterday = token_count_line("2026-11-10T09:00:00.000Z", 100);
        assert_eq!(tokens_in(&only_yesterday), Some(0));

        let started_today = token_count_line("2026-11-10T16:00:00.000Z", 70);
        assert_eq!(tokens_in(&started_today), Some(70));

        let no_events = r#"{"type":"session_meta","payload":{}}"#;
        assert_eq!(tokens_in(no_events), None);
    }

    fn tokens_in(text: &str) -> Option<u64> {
        RolloutScan::default().feed(&mut text.as_bytes(), DAY_START_MS).0
    }

    fn append(path: &Path, text: &str) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    #[test]
    fn grown_rollout_resumes_and_rewritten_rollout_rescans() {
        let dir = std::env::temp_dir().join(format!("ais-codex-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout.jsonl");
        let first = format!(
            "{}\n{}\n",
            token_count_line("2026-11-10T10:00:00.000Z", 1_000),
            token_count_line("2026-11-10T16:10:00.000Z", 1_100)
        );
        std::fs::write(&path, &first).unwrap();
        let (scanned, resumed) = scan_rollout(&path, None, DAY_START_MS).unwrap();
        assert!(!resumed);
        assert_eq!(scanned.tokens, Some(100));
        assert_eq!(scanned.len, first.len() as u64);

        append(&path, &token_count_line("2026-11-10T17:00:00.000Z", 1_400));
        let (partial, resumed) = scan_rollout(&path, Some(scanned.scan), DAY_START_MS).unwrap();
        assert!(resumed);
        assert_eq!(partial.tokens, Some(400));
        assert_eq!(partial.scan.consumed, first.len() as u64);

        append(&path, &format!("\n{}\n", token_count_line("2026-11-10T18:00:00.000Z", 1_500)));
        let (grown, resumed) = scan_rollout(&path, Some(partial.scan), DAY_START_MS).unwrap();
        assert!(resumed);
        assert_eq!(grown.tokens, Some(500));
        assert_eq!(grown.len, std::fs::metadata(&path).unwrap().len());

        let rewritten = [
            token_count_line("2026-11-10T10:00:00.000Z", 2_000),
            token_count_line("2026-11-10T16:10:00.000Z", 2_050),
            token_count_line("2026-11-10T16:20:00.000Z", 2_070),
            token_count_line("2026-11-10T16:30:00.000Z", 2_075),
            token_count_line("2026-11-10T16:40:00.000Z", 2_080),
        ]
        .join("\n");
        assert!(rewritten.len() as u64 > grown.len);
        std::fs::write(&path, &rewritten).unwrap();
        let (rescanned, resumed) = scan_rollout(&path, Some(grown.scan), DAY_START_MS).unwrap();
        assert!(!resumed);
        assert_eq!(rescanned.tokens, Some(80));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rollout_paths_are_limited_to_the_account_directory() {
        let base = std::env::temp_dir().join(format!("ais-codex-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let account = base.join("account");
        let sessions = account.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let inside = sessions.join("rollout.jsonl");
        std::fs::write(&inside, b"").unwrap();
        let outside = base.join("outside.jsonl");
        std::fs::write(&outside, b"").unwrap();
        let root = std::fs::canonicalize(&account).unwrap();

        assert_eq!(
            account_rollout(&inside, &root),
            Some(std::fs::canonicalize(&inside).unwrap())
        );
        assert!(account_rollout(&outside, &root).is_none());
        assert!(account_rollout(&sessions, &root).is_none());
        assert!(account_rollout(&account.join("missing.jsonl"), &root).is_none());
        assert!(account_rollout(&sessions.join("..").join("..").join("outside.jsonl"), &root).is_none());
        assert!(account_rollout(Path::new("sessions/rollout.jsonl"), &root).is_none());
        #[cfg(windows)]
        {
            let verbatim = PathBuf::from(format!(r"\\?\{}", inside.display()));
            assert!(account_rollout(&verbatim, &root).is_some());
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_rollout_paths_off_the_account_drive_without_touching_them() {
        let root = Path::new(r"C:\Users\someone\.codex");
        assert!(on_same_local_drive(Path::new(r"C:\Users\someone\.codex\a.jsonl"), root));
        assert!(on_same_local_drive(Path::new(r"\\?\c:\Users\someone\.codex\a.jsonl"), root));
        for raw in [
            r"\\server\share\a.jsonl",
            r"\\?\UNC\server\share\a.jsonl",
            r"\\.\pipe\a",
            r"\\.\C:\a.jsonl",
            r"\\?\GLOBALROOT\Device\a",
            r"\a.jsonl",
            r"C:a.jsonl",
            r"D:\Users\someone\.codex\a.jsonl",
            r"C:\Users\someone\.codex\..\a.jsonl",
        ] {
            assert!(!on_same_local_drive(Path::new(raw), root), "{raw}");
        }
    }

    #[test]
    fn today_uses_rollouts_and_falls_back_to_thread_totals() {
        let dir = std::env::temp_dir().join(format!("ais-codex-rollout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let spanning = dir.join("rollout-spanning.jsonl");
        std::fs::write(
            &spanning,
            [
                token_count_line("2026-11-10T10:00:00.000Z", 1_000),
                token_count_line("2026-11-10T16:10:00.000Z", 1_250),
            ]
            .join("\n"),
        )
        .unwrap();
        let missing = dir.join("rollout-missing.jsonl");
        let db = dir.join("state_5.sqlite");
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE threads (id TEXT, rollout_path TEXT, tokens_used INTEGER, updated_at_ms INTEGER);",
            )
            .unwrap();
            let mut insert = conn
                .prepare("INSERT INTO threads VALUES (?1, ?2, ?3, ?4)")
                .unwrap();
            insert
                .execute(rusqlite::params!["a", spanning.to_str().unwrap(), 1_250, DAY_START_MS + 600_000])
                .unwrap();
            insert
                .execute(rusqlite::params!["b", missing.to_str().unwrap(), 40, DAY_START_MS + 1])
                .unwrap();
            insert
                .execute(rusqlite::params!["c", spanning.to_str().unwrap(), 9_999, DAY_START_MS - 1])
                .unwrap();
        }

        let usage = read_state_db(&db, &dir, DAY_START_MS).unwrap();
        assert_eq!(usage.total_tokens, 1_250 + 40 + 9_999);
        assert_eq!(usage.today_tokens, 250 + 40);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classifies_windows_by_length() {
        assert_eq!(kind_from_window(Some(18_000), None), WindowKind::FiveHour);
        assert_eq!(kind_from_window(Some(17_400), None), WindowKind::FiveHour);
        assert_eq!(kind_from_window(Some(604_800), None), WindowKind::Weekly);
        assert_eq!(kind_from_window(Some(3_600), None), WindowKind::Other("1h".into()));
        assert_eq!(kind_from_window(Some(1_800), None), WindowKind::Other("30m".into()));
        assert_eq!(kind_from_window(Some(86_400), None), WindowKind::Other("1d".into()));
        assert_eq!(
            kind_from_window(Some(30 * 86_400), None),
            WindowKind::Other("30d".into())
        );
        assert_eq!(kind_from_window(None, None), WindowKind::Other("?".into()));
        assert_eq!(
            kind_from_window(Some(3_600), Some("Model-A")),
            WindowKind::Other("1h Model-A".into())
        );
        assert_ne!(
            kind_from_window(Some(3_600), Some("Model-A")),
            kind_from_window(Some(3_600), Some("Model-B"))
        );
        assert_eq!(
            kind_from_window(None, Some("Model-A")),
            WindowKind::Other("? Model-A".into())
        );
        assert_eq!(
            kind_from_window(Some(18_000), Some("Model-A")),
            WindowKind::Other("5h Model-A".into())
        );
    }

    #[test]
    fn classifies_extreme_window_lengths_without_overflow() {
        assert_eq!(window_length_label(Some(i64::MAX)), format!("{}m", i64::MAX / 60 + 1));
        assert_eq!(window_length_label(Some(i64::MIN)), "?");
        assert_eq!(window_length_label(Some(-FIVE_HOUR_SECS)), "?");
        assert_eq!(window_length_label(Some(0)), "?");
        assert_eq!(window_length_label(Some(61)), "2m");
        assert!(!is_near(i64::MIN, WEEK_SECS));
        assert!(!is_near(i64::MAX, FIVE_HOUR_SECS));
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
