use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{
    GlobalShortcut, GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState,
};

use crate::config::Settings;
use crate::state::AppState;
use crate::window;

fn current_settings(app: &AppHandle) -> Settings {
    app.state::<AppState>()
        .config
        .read()
        .expect("config lock")
        .settings
        .clone()
}

fn bindings(settings: &Settings) -> [(&'static str, &str); 2] {
    [
        ("Show/hide widget", settings.toggle_shortcut.as_str()),
        ("Open settings", settings.settings_shortcut.as_str()),
    ]
}

fn wanted(settings: &Settings) -> Result<Vec<(&str, Shortcut)>, String> {
    bindings(settings)
        .into_iter()
        .map(|(_, spec)| parse(spec).map(|shortcut| (spec, shortcut)))
        .collect()
}

trait Registry {
    fn register(&self, shortcut: Shortcut) -> Result<(), String>;
    fn unregister(&self, shortcut: Shortcut) -> Result<(), String>;
    fn is_registered(&self, shortcut: Shortcut) -> bool;
}

impl<R: Runtime> Registry for GlobalShortcut<R> {
    fn register(&self, shortcut: Shortcut) -> Result<(), String> {
        GlobalShortcut::register(self, shortcut).map_err(|e| e.to_string())
    }

    fn unregister(&self, shortcut: Shortcut) -> Result<(), String> {
        GlobalShortcut::unregister(self, shortcut).map_err(|e| e.to_string())
    }

    fn is_registered(&self, shortcut: Shortcut) -> bool {
        GlobalShortcut::is_registered(self, shortcut)
    }
}

/// Registers each configured shortcut independently; returns a description of
/// every binding that could not be registered.
pub fn register(app: &AppHandle) -> Vec<String> {
    let settings = current_settings(app);
    register_each(app.global_shortcut(), &settings)
}

fn register_each(registry: &impl Registry, settings: &Settings) -> Vec<String> {
    let mut unavailable = Vec::new();
    for (label, spec) in bindings(settings) {
        if let Err(e) = parse(spec).and_then(|shortcut| registry.register(shortcut)) {
            log::warn!("register shortcut {spec:?} failed: {e}");
            unavailable.push(format!("{label} ({spec})"));
        }
    }
    unavailable
}

pub fn any_unregistered(app: &AppHandle, settings: &Settings) -> bool {
    any_unregistered_in(app.global_shortcut(), settings)
}

fn any_unregistered_in(registry: &impl Registry, settings: &Settings) -> bool {
    wanted(settings).is_ok_and(|next| next.iter().any(|(_, s)| !registry.is_registered(*s)))
}

// New shortcuts are registered before old ones are released so a failure
// never leaves the app without its escape hatches. On error, every shortcut
// registered by this call is released again, so registrations are unchanged.
// A kept shortcut that is still unregistered is retried without failing the sync.
pub fn sync(app: &AppHandle, from: &Settings, to: &Settings) -> Result<(), String> {
    sync_with(app.global_shortcut(), from, to)
}

fn sync_with(registry: &impl Registry, from: &Settings, to: &Settings) -> Result<(), String> {
    let next = wanted(to)?;
    let previous: Vec<Shortcut> = wanted(from)
        .unwrap_or_default()
        .into_iter()
        .map(|(_, shortcut)| shortcut)
        .collect();
    let mut added = Vec::new();
    for (spec, shortcut) in &next {
        if registry.is_registered(*shortcut) {
            continue;
        }
        if previous.contains(shortcut) {
            if let Err(e) = registry.register(*shortcut) {
                log::warn!("shortcut {spec:?} is still unavailable: {e}");
            }
            continue;
        }
        if let Err(e) = registry.register(*shortcut) {
            release(registry, &added);
            return Err(format!("cannot register shortcut {spec:?}: {e}"));
        }
        added.push(*shortcut);
    }
    let stale: Vec<Shortcut> = previous
        .into_iter()
        .filter(|s| !next.iter().any(|(_, n)| n == s) && registry.is_registered(*s))
        .collect();
    release(registry, &stale);
    Ok(())
}

fn release(registry: &impl Registry, shortcuts: &[Shortcut]) {
    for shortcut in shortcuts {
        if let Err(e) = registry.unregister(*shortcut) {
            log::warn!("unregister {shortcut:?} failed: {e}");
        }
    }
}

pub fn parse(spec: &str) -> Result<Shortcut, String> {
    spec.parse()
        .map_err(|e| format!("invalid shortcut {spec:?}: {e}"))
}

pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state() != ShortcutState::Pressed {
        return;
    }
    let settings = current_settings(app);
    if parse(&settings.settings_shortcut).ok().as_ref() == Some(shortcut) {
        if let Err(e) = window::show_settings(app) {
            log::warn!("open settings via shortcut failed: {e}");
        }
    } else if parse(&settings.toggle_shortcut).ok().as_ref() == Some(shortcut) {
        window::toggle_visible(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashSet;

    #[derive(Default)]
    struct FakeRegistry {
        registered: RefCell<HashSet<u32>>,
        taken: HashSet<u32>,
    }

    impl FakeRegistry {
        fn with(registered: &[&str], taken: &[&str]) -> Self {
            let ids = |specs: &[&str]| specs.iter().map(|s| parse(s).unwrap().id()).collect();
            Self {
                registered: RefCell::new(ids(registered)),
                taken: ids(taken),
            }
        }

        fn holds(&self, spec: &str) -> bool {
            self.registered.borrow().contains(&parse(spec).unwrap().id())
        }
    }

    impl Registry for FakeRegistry {
        fn register(&self, shortcut: Shortcut) -> Result<(), String> {
            let id = shortcut.id();
            if self.taken.contains(&id) || !self.registered.borrow_mut().insert(id) {
                return Err("already registered".into());
            }
            Ok(())
        }

        fn unregister(&self, shortcut: Shortcut) -> Result<(), String> {
            self.registered.borrow_mut().remove(&shortcut.id());
            Ok(())
        }

        fn is_registered(&self, shortcut: Shortcut) -> bool {
            self.registered.borrow().contains(&shortcut.id())
        }
    }

    fn settings(toggle: &str, open: &str) -> Settings {
        Settings {
            toggle_shortcut: toggle.into(),
            settings_shortcut: open.into(),
            ..Settings::default()
        }
    }

    #[test]
    fn register_each_continues_past_failures() {
        let registry = FakeRegistry::with(&[], &["ctrl+alt+u"]);
        let unavailable = register_each(&registry, &settings("ctrl+alt+u", "ctrl+alt+s"));
        assert_eq!(unavailable, vec!["Show/hide widget (ctrl+alt+u)".to_string()]);
        assert!(registry.holds("ctrl+alt+s"));
    }

    #[test]
    fn sync_swaps_both_shortcuts() {
        let registry = FakeRegistry::with(&["ctrl+alt+u", "ctrl+alt+s"], &[]);
        let from = settings("ctrl+alt+u", "ctrl+alt+s");
        let to = settings("ctrl+alt+j", "ctrl+alt+k");
        sync_with(&registry, &from, &to).unwrap();
        assert!(registry.holds("ctrl+alt+j") && registry.holds("ctrl+alt+k"));
        assert!(!registry.holds("ctrl+alt+u") && !registry.holds("ctrl+alt+s"));
    }

    #[test]
    fn sync_failure_releases_shortcuts_it_registered() {
        let registry = FakeRegistry::with(&["ctrl+alt+u", "ctrl+alt+s"], &["ctrl+alt+k"]);
        let from = settings("ctrl+alt+u", "ctrl+alt+s");
        let to = settings("ctrl+alt+j", "ctrl+alt+k");
        assert!(sync_with(&registry, &from, &to).is_err());
        assert!(!registry.holds("ctrl+alt+j"));
        assert!(registry.holds("ctrl+alt+u") && registry.holds("ctrl+alt+s"));
    }

    #[test]
    fn sync_retries_unchanged_shortcut_that_failed_earlier() {
        let registry = FakeRegistry::with(&["ctrl+alt+s"], &[]);
        let same = settings("ctrl+alt+u", "ctrl+alt+s");
        assert!(any_unregistered_in(&registry, &same));
        sync_with(&registry, &same, &same).unwrap();
        assert!(registry.holds("ctrl+alt+u") && registry.holds("ctrl+alt+s"));
        assert!(!any_unregistered_in(&registry, &same));
    }

    #[test]
    fn sync_tolerates_unchanged_shortcut_that_is_still_taken() {
        let registry = FakeRegistry::with(&["ctrl+alt+s"], &["ctrl+alt+u"]);
        let from = settings("ctrl+alt+u", "ctrl+alt+s");
        let to = settings("ctrl+alt+u", "ctrl+alt+k");
        sync_with(&registry, &from, &to).unwrap();
        assert!(registry.holds("ctrl+alt+k") && !registry.holds("ctrl+alt+s"));
        assert!(!registry.holds("ctrl+alt+u"));
    }

    #[test]
    fn sync_keeps_unchanged_shortcut_registered() {
        let registry = FakeRegistry::with(&["ctrl+alt+u", "ctrl+alt+s"], &[]);
        let from = settings("ctrl+alt+u", "ctrl+alt+s");
        let to = settings("alt+ctrl+u", "ctrl+alt+k");
        sync_with(&registry, &from, &to).unwrap();
        assert!(registry.holds("ctrl+alt+u") && registry.holds("ctrl+alt+k"));
        assert!(!registry.holds("ctrl+alt+s"));
    }
}
