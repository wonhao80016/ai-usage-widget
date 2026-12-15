use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager};

use crate::provider::ProviderKind;
use crate::shortcut;
use crate::window::DesktopMode;

pub const CONFIG_FILE_NAME: &str = "accounts.json";

// Settings are parsed field by field so one bad value cannot stop startup.
// Accounts stay strict: a fallback list would overwrite them on the next save.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default, deserialize_with = "deserialize_settings_leniently")]
    pub settings: Settings,
    pub accounts: Vec<AccountConfig>,
}

fn deserialize_settings_leniently<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Settings, D::Error> {
    let (settings, problems) = lenient_settings(Value::deserialize(deserializer)?);
    for problem in problems {
        log::warn!("settings {problem}; using the default for that field");
    }
    Ok(settings)
}

// Each field is tried against defaults for all others, so a field is kept only
// if it deserializes on its own. Keys that are not settings fields are ignored.
fn lenient_settings(value: Value) -> (Settings, Vec<String>) {
    let Value::Object(given) = &value else {
        return (Settings::default(), vec![format!("are not an object ({value})")]);
    };
    let mut merged = match serde_json::to_value(Settings::default()) {
        Ok(Value::Object(defaults)) => defaults,
        _ => Map::new(),
    };
    let mut problems = Vec::new();
    let names: Vec<String> = merged.keys().cloned().collect();
    for name in names {
        let Some(candidate) = given.get(&name) else {
            problems.push(format!("field {name} is missing"));
            continue;
        };
        let default = merged.insert(name.clone(), candidate.clone());
        if let Err(e) = serde_json::from_value::<Settings>(Value::Object(merged.clone())) {
            problems.push(format!("field {name} is invalid ({e})"));
            if let Some(default) = default {
                merged.insert(name, default);
            }
        }
    }
    let settings = serde_json::from_value(Value::Object(merged)).unwrap_or_else(|e| {
        problems.push(format!("could not be combined ({e})"));
        Settings::default()
    });
    (settings, problems)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountView {
    Meter,
    Plot,
    Gauge,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub poll_interval_sec: u64,
    pub stale_after_sec: u64,
    pub warn_thresholds: Vec<u8>,
    pub desktop_mode: DesktopMode,
    pub toggle_shortcut: String,
    pub settings_shortcut: String,
    pub debug_raw: bool,
    pub layout: Layout,
    pub account_view: AccountView,
    pub widget_width: u32,
    pub click_through: bool,
    pub show_account_email: bool,
    pub launch_at_login: bool,
    pub show_system_stats: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            poll_interval_sec: 300,
            stale_after_sec: 900,
            warn_thresholds: vec![75, 90, 100],
            desktop_mode: DesktopMode::Topmost,
            toggle_shortcut: "ctrl+alt+u".to_string(),
            settings_shortcut: "ctrl+alt+s".to_string(),
            debug_raw: false,
            layout: Layout::Vertical,
            account_view: AccountView::Meter,
            widget_width: 340,
            click_through: false,
            show_account_email: true,
            launch_at_login: false,
            show_system_stats: true,
        }
    }
}

const MIN_POLL_INTERVAL_SEC: u64 = 10;
const MAX_POLL_INTERVAL_SEC: u64 = 24 * 60 * 60;
const MAX_STALE_AFTER_SEC: u64 = 7 * 24 * 60 * 60;

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        check_poll_interval(self.poll_interval_sec)?;
        check_stale_after(self.stale_after_sec, self.poll_interval_sec)?;
        check_warn_thresholds(&self.warn_thresholds)?;
        check_shortcut("toggleShortcut", &self.toggle_shortcut)?;
        check_shortcut("settingsShortcut", &self.settings_shortcut)?;
        check_shortcuts_differ(&self.toggle_shortcut, &self.settings_shortcut)?;
        check_widget_width(self.widget_width)?;
        Ok(())
    }

    /// Replaces each invalid field with its default, keeping the valid ones, and
    /// returns why each replaced field was rejected. The result always validates.
    pub fn repair_invalid_fields(&mut self) -> Vec<String> {
        let defaults = Settings::default();
        let mut problems = Vec::new();
        if let Err(e) = check_poll_interval(self.poll_interval_sec) {
            problems.push(e);
            self.poll_interval_sec = defaults.poll_interval_sec;
        }
        if let Err(e) = check_stale_after(self.stale_after_sec, self.poll_interval_sec) {
            problems.push(e);
            self.stale_after_sec = defaults.stale_after_sec.max(self.poll_interval_sec);
        }
        if let Err(e) = check_warn_thresholds(&self.warn_thresholds) {
            problems.push(e);
            self.warn_thresholds = defaults.warn_thresholds;
        }
        if let Err(e) = check_shortcut("toggleShortcut", &self.toggle_shortcut) {
            problems.push(e);
            self.toggle_shortcut = defaults.toggle_shortcut.clone();
        }
        if let Err(e) = check_shortcut("settingsShortcut", &self.settings_shortcut) {
            problems.push(e);
            self.settings_shortcut = defaults.settings_shortcut.clone();
        }
        if let Err(e) = check_shortcuts_differ(&self.toggle_shortcut, &self.settings_shortcut) {
            problems.push(e);
            self.settings_shortcut = defaults.settings_shortcut;
            if check_shortcuts_differ(&self.toggle_shortcut, &self.settings_shortcut).is_err() {
                self.toggle_shortcut = defaults.toggle_shortcut;
            }
        }
        if let Err(e) = check_widget_width(self.widget_width) {
            problems.push(e);
            self.widget_width = defaults.widget_width;
        }
        problems
    }
}

fn check_poll_interval(secs: u64) -> Result<(), String> {
    if !(MIN_POLL_INTERVAL_SEC..=MAX_POLL_INTERVAL_SEC).contains(&secs) {
        return Err(format!(
            "pollIntervalSec must be within {MIN_POLL_INTERVAL_SEC}..={MAX_POLL_INTERVAL_SEC}"
        ));
    }
    Ok(())
}

fn check_stale_after(secs: u64, poll_interval_sec: u64) -> Result<(), String> {
    if secs < poll_interval_sec {
        return Err("staleAfterSec must be at least pollIntervalSec".into());
    }
    if secs > MAX_STALE_AFTER_SEC {
        return Err(format!("staleAfterSec must be at most {MAX_STALE_AFTER_SEC}"));
    }
    Ok(())
}

fn check_warn_thresholds(thresholds: &[u8]) -> Result<(), String> {
    if thresholds.iter().any(|t| *t == 0 || *t > 100) {
        return Err("warnThresholds must be within 1..=100".into());
    }
    Ok(())
}

fn check_shortcut(name: &str, spec: &str) -> Result<(), String> {
    if spec.trim().is_empty() {
        return Err(format!("{name} must not be empty"));
    }
    shortcut::parse(spec).map(|_| ()).map_err(|e| format!("{name}: {e}"))
}

// Unparsable shortcuts are reported by `check_shortcut`, not here.
fn check_shortcuts_differ(toggle: &str, open: &str) -> Result<(), String> {
    match (shortcut::parse(toggle), shortcut::parse(open)) {
        (Ok(toggle), Ok(open)) if toggle == open => {
            Err("toggleShortcut and settingsShortcut must differ".into())
        }
        _ => Ok(()),
    }
}

fn check_widget_width(width: u32) -> Result<(), String> {
    if !(120..=2000).contains(&width) {
        return Err("widgetWidth must be within 120..=2000".into());
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountConfig {
    pub id: String,
    pub provider: ProviderKind,
    pub label: String,
    pub config_dir: PathBuf,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot resolve config directory: {0}")]
    Path(#[from] tauri::Error),
    #[error("io error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid config {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("duplicate account id: {0}")]
    DuplicateId(String),
}

pub fn config_path(app: &AppHandle) -> Result<PathBuf, ConfigError> {
    Ok(app.path().app_config_dir()?.join(CONFIG_FILE_NAME))
}

pub fn load_or_init(app: &AppHandle) -> Result<AppConfig, ConfigError> {
    let path = config_path(app)?;
    if !path.exists() {
        let config = default_config(app)?;
        write_config(&path, &config)?;
        log::info!("wrote default config to {}", path.display());
        return Ok(config);
    }
    let text = std::fs::read_to_string(&path).map_err(|source| ConfigError::Io {
        path: path.clone(),
        source,
    })?;
    let mut config: AppConfig =
        serde_json::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.clone(),
            source,
        })?;
    validate(&config)?;
    for problem in config.settings.repair_invalid_fields() {
        log::warn!("settings in {}: {problem}; using the default for that field", path.display());
    }
    Ok(config)
}

pub fn save(app: &AppHandle, config: &AppConfig) -> Result<(), ConfigError> {
    write_config(&config_path(app)?, config)
}

fn validate(config: &AppConfig) -> Result<(), ConfigError> {
    let mut seen = std::collections::HashSet::new();
    for account in &config.accounts {
        if !seen.insert(account.id.as_str()) {
            return Err(ConfigError::DuplicateId(account.id.clone()));
        }
    }
    Ok(())
}

// Temp file, fsync, then rename: a process crash or power loss mid-write leaves
// the previous config intact.
fn write_config(path: &Path, config: &AppConfig) -> Result<(), ConfigError> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let text = serde_json::to_string_pretty(config).expect("config serializes");
    let tmp = path.with_extension("json.tmp");
    let io_err = |p: &Path| {
        let p = p.to_path_buf();
        move |source| ConfigError::Io { path: p, source }
    };
    let mut file = std::fs::File::create(&tmp).map_err(io_err(&tmp))?;
    file.write_all(text.as_bytes()).map_err(io_err(&tmp))?;
    file.sync_all().map_err(io_err(&tmp))?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(io_err(path))
}

fn default_config(app: &AppHandle) -> Result<AppConfig, ConfigError> {
    let home = app.path().home_dir()?;
    Ok(AppConfig {
        settings: Settings::default(),
        accounts: vec![
            AccountConfig {
                id: "claude-main".into(),
                provider: ProviderKind::Claude,
                label: "Claude".into(),
                config_dir: home.join(".claude"),
                color: Some("#d97757".into()),
            },
            AccountConfig {
                id: "codex-main".into(),
                provider: ProviderKind::Codex,
                label: "Codex".into(),
                config_dir: home.join(".codex"),
                color: Some("#10a37f".into()),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = Settings::default();
        change(&mut settings);
        settings.validate()
    }

    #[test]
    fn defaults_are_valid() {
        assert_eq!(Settings::default().validate(), Ok(()));
    }

    #[test]
    fn rejects_semantically_equal_shortcuts() {
        let err = with(|s| {
            s.toggle_shortcut = "alt+ctrl+u".into();
            s.settings_shortcut = "Ctrl+Alt+U".into();
        });
        assert_eq!(err, Err("toggleShortcut and settingsShortcut must differ".into()));
    }

    #[test]
    fn rejects_unparsable_shortcuts() {
        let err = with(|s| s.toggle_shortcut = "ctrl+alt+nope".into()).unwrap_err();
        assert!(err.starts_with("toggleShortcut: invalid shortcut"), "{err}");
        let err = with(|s| s.settings_shortcut = "ctrl++".into()).unwrap_err();
        assert!(err.starts_with("settingsShortcut: invalid shortcut"), "{err}");
    }

    #[test]
    fn rejects_empty_shortcuts() {
        assert_eq!(
            with(|s| s.toggle_shortcut = " ".into()),
            Err("toggleShortcut must not be empty".into())
        );
    }

    #[test]
    fn bounds_poll_interval() {
        assert!(with(|s| s.poll_interval_sec = 9).is_err());
        assert_eq!(
            with(|s| {
                s.poll_interval_sec = MAX_POLL_INTERVAL_SEC;
                s.stale_after_sec = MAX_POLL_INTERVAL_SEC;
            }),
            Ok(())
        );
        assert_eq!(
            with(|s| {
                s.poll_interval_sec = MAX_POLL_INTERVAL_SEC + 1;
                s.stale_after_sec = MAX_STALE_AFTER_SEC;
            }),
            Err("pollIntervalSec must be within 10..=86400".into())
        );
        assert!(with(|s| s.poll_interval_sec = u64::MAX).is_err());
    }

    fn parse_config(settings: &str) -> AppConfig {
        let text = format!(
            r#"{{"settings": {settings}, "accounts": [
                {{"id": "a", "provider": "codex", "label": "A", "configDir": "C:\\a"}}
            ]}}"#
        );
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn mistyped_settings_fields_fall_back_individually() {
        let config = parse_config(
            r#"{"layout": "diagonal", "pollIntervalSec": "abc", "desktopMode": 123,
                "staleAfterSec": 1200, "widgetWidth": 500, "clickThrough": true}"#,
        );
        let defaults = Settings::default();
        assert_eq!(config.settings.layout, defaults.layout);
        assert_eq!(config.settings.poll_interval_sec, defaults.poll_interval_sec);
        assert_eq!(config.settings.desktop_mode, defaults.desktop_mode);
        assert_eq!(config.settings.stale_after_sec, 1200);
        assert_eq!(config.settings.widget_width, 500);
        assert!(config.settings.click_through);
        assert_eq!(config.accounts.len(), 1);
        assert_eq!(config.accounts[0].id, "a");
    }

    #[test]
    fn non_object_settings_use_defaults_and_keep_accounts() {
        for settings in [r#""nope""#, "null", "[1, 2]", "42"] {
            let config = parse_config(settings);
            assert_eq!(config.settings, Settings::default(), "{settings}");
            assert_eq!(config.accounts.len(), 1, "{settings}");
        }
    }

    #[test]
    fn lenient_settings_report_problems_and_ignore_unknown_keys() {
        let (settings, problems) = lenient_settings(serde_json::json!({
            "layout": "diagonal",
            "widgetHeight": 500,
            "widgetWidth": 640,
        }));
        assert_eq!(settings.widget_width, 640);
        assert!(problems.iter().any(|p| p.starts_with("field layout is invalid")), "{problems:?}");
        assert!(problems.iter().any(|p| p == "field pollIntervalSec is missing"), "{problems:?}");
        assert!(!problems.iter().any(|p| p.contains("widgetHeight")), "{problems:?}");
        assert!(!problems.iter().any(|p| p.contains("widgetWidth")), "{problems:?}");

        let complete = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(lenient_settings(complete), (Settings::default(), Vec::new()));
    }

    #[test]
    fn account_view_defaults_when_missing_and_falls_back_when_invalid() {
        let missing = parse_config(r#"{"layout": "horizontal", "widgetWidth": 500}"#);
        assert_eq!(missing.settings.account_view, AccountView::Meter);
        assert_eq!(missing.settings.layout, Layout::Horizontal);
        assert_eq!(missing.settings.widget_width, 500);

        let (settings, problems) = lenient_settings(serde_json::json!({
            "accountView": "spiral",
            "layout": "horizontal",
        }));
        assert_eq!(settings.account_view, Settings::default().account_view);
        assert_eq!(settings.layout, Layout::Horizontal);
        assert!(
            problems.iter().any(|p| p.starts_with("field accountView is invalid")),
            "{problems:?}"
        );
    }

    #[test]
    fn account_view_round_trips_as_lowercase() {
        for (text, view) in [
            ("meter", AccountView::Meter),
            ("plot", AccountView::Plot),
            ("gauge", AccountView::Gauge),
        ] {
            let config = parse_config(&format!(r#"{{"accountView": "{text}"}}"#));
            assert_eq!(config.settings.account_view, view);
            assert_eq!(serde_json::to_value(&config.settings).unwrap()["accountView"], text);
        }
    }

    #[test]
    fn missing_settings_use_defaults_and_saved_format_is_unchanged() {
        let config: AppConfig = serde_json::from_str(r#"{"accounts": []}"#).unwrap();
        assert_eq!(config.settings, Settings::default());
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(saved["settings"], serde_json::to_value(Settings::default()).unwrap());
        let reloaded: AppConfig = serde_json::from_value(saved).unwrap();
        assert_eq!(reloaded.settings, config.settings);
    }

    #[test]
    fn invalid_accounts_still_fail() {
        assert!(serde_json::from_str::<AppConfig>(r#"{"settings": {}, "accounts": "x"}"#).is_err());
        assert!(serde_json::from_str::<AppConfig>(r#"{"settings": {}}"#).is_err());
        let duplicate: AppConfig = serde_json::from_str(
            r#"{"accounts": [
                {"id": "a", "provider": "codex", "label": "A", "configDir": "C:\\a"},
                {"id": "a", "provider": "claude", "label": "B", "configDir": "C:\\b"}
            ]}"#,
        )
        .unwrap();
        assert!(matches!(validate(&duplicate), Err(ConfigError::DuplicateId(id)) if id == "a"));
    }

    #[test]
    fn repair_replaces_only_invalid_fields() {
        let mut settings = Settings {
            poll_interval_sec: 3_600,
            stale_after_sec: MAX_STALE_AFTER_SEC + 1,
            warn_thresholds: vec![50, 0],
            settings_shortcut: "ctrl+alt+nope".into(),
            widget_width: 500,
            layout: Layout::Horizontal,
            account_view: AccountView::Gauge,
            click_through: true,
            ..Settings::default()
        };
        let problems = settings.repair_invalid_fields();
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert_eq!(settings.poll_interval_sec, 3_600);
        assert_eq!(settings.stale_after_sec, 3_600);
        assert_eq!(settings.warn_thresholds, Settings::default().warn_thresholds);
        assert_eq!(settings.settings_shortcut, Settings::default().settings_shortcut);
        assert_eq!(settings.widget_width, 500);
        assert_eq!(settings.layout, Layout::Horizontal);
        assert_eq!(settings.account_view, AccountView::Gauge);
        assert!(settings.click_through);
        assert_eq!(settings.validate(), Ok(()));
    }

    #[test]
    fn repair_keeps_valid_settings_untouched() {
        let mut settings = Settings {
            poll_interval_sec: 600,
            widget_width: 800,
            ..Settings::default()
        };
        let before = settings.clone();
        assert!(settings.repair_invalid_fields().is_empty());
        assert_eq!(settings, before);
    }

    #[test]
    fn repaired_settings_always_validate() {
        let broken = [
            Settings { poll_interval_sec: 0, stale_after_sec: 0, ..Settings::default() },
            Settings { poll_interval_sec: u64::MAX, ..Settings::default() },
            Settings { widget_width: 0, toggle_shortcut: String::new(), ..Settings::default() },
            Settings {
                toggle_shortcut: "ctrl+alt+s".into(),
                settings_shortcut: "alt+ctrl+s".into(),
                ..Settings::default()
            },
            Settings {
                toggle_shortcut: "ctrl+alt+j".into(),
                settings_shortcut: "ctrl+alt+j".into(),
                ..Settings::default()
            },
        ];
        for mut settings in broken {
            assert!(!settings.repair_invalid_fields().is_empty());
            assert_eq!(settings.validate(), Ok(()), "{settings:?}");
        }
    }

    #[test]
    fn bounds_stale_after() {
        assert_eq!(with(|s| s.stale_after_sec = MAX_STALE_AFTER_SEC), Ok(()));
        assert_eq!(
            with(|s| s.stale_after_sec = MAX_STALE_AFTER_SEC + 1),
            Err("staleAfterSec must be at most 604800".into())
        );
        assert!(with(|s| s.stale_after_sec = 299).is_err());
    }
}
