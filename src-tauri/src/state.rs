use std::sync::{Mutex, RwLock};

use tokio::sync::Notify;

use crate::config::AppConfig;
use crate::poller::AccountSnapshot;
use crate::tray::TrayToggles;
use crate::window::DesktopMode;

pub struct AppState {
    pub config: RwLock<AppConfig>,
    pub snapshots: RwLock<Vec<AccountSnapshot>>,
    pub refresh_requested: Notify,
    pub http: reqwest::Client,
    pub tray_toggles: Mutex<Option<TrayToggles>>,
    // Saved mode that startup could not apply; written to disk in place of the
    // in-memory fallback until the user picks a mode. Lock after `config`.
    pub configured_desktop_mode: Mutex<Option<DesktopMode>>,
}

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        let snapshots = config
            .accounts
            .iter()
            .map(AccountSnapshot::pending)
            .collect();
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .expect("reqwest client");
        Self {
            config: RwLock::new(config),
            snapshots: RwLock::new(snapshots),
            refresh_requested: Notify::new(),
            http,
            tray_toggles: Mutex::new(None),
            configured_desktop_mode: Mutex::new(None),
        }
    }
}
