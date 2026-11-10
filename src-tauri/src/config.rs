use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::provider::ProviderKind;
use crate::window::DesktopMode;

pub const CONFIG_FILE_NAME: &str = "accounts.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default)]
    pub settings: Settings,
    pub accounts: Vec<AccountConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Vertical,
    Horizontal,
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
            widget_width: 340,
            click_through: false,
            show_account_email: true,
            launch_at_login: false,
            show_system_stats: true,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.poll_interval_sec < 10 {
            return Err("pollIntervalSec must be at least 10".into());
        }
        if self.stale_after_sec < self.poll_interval_sec {
            return Err("staleAfterSec must be at least pollIntervalSec".into());
        }
        if self.warn_thresholds.iter().any(|t| *t == 0 || *t > 100) {
            return Err("warnThresholds must be within 1..=100".into());
        }
        if self.toggle_shortcut.trim().is_empty() {
            return Err("toggleShortcut must not be empty".into());
        }
        if self.settings_shortcut.trim().is_empty() {
            return Err("settingsShortcut must not be empty".into());
        }
        if self.toggle_shortcut.trim().eq_ignore_ascii_case(self.settings_shortcut.trim()) {
            return Err("toggleShortcut and settingsShortcut must differ".into());
        }
        if !(120..=2000).contains(&self.widget_width) {
            return Err("widgetWidth must be within 120..=2000".into());
        }
        Ok(())
    }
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
    if let Err(reason) = config.settings.validate() {
        log::warn!("settings in {} rejected ({reason}); using defaults", path.display());
        config.settings = Settings::default();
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
