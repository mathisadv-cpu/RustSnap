//! Réglages, enregistrés dans %APPDATA%\RustSnap\settings.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkeys: bool,
    pub auto_save: bool,
    /// Ouvre la fenêtre après chaque capture, au lieu d'une simple notification.
    pub open_editor: bool,
    pub auto_update: bool,
    pub ask_install: bool,
    pub color: usize,
    pub marker: usize,
    pub width: f32,
    /// Dernier mode de capture (index dans `SNIPS`).
    pub mode: usize,
    pub delay: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkeys: true,
            auto_save: true,
            open_editor: false,
            auto_update: true,
            ask_install: true,
            color: 0,
            marker: 2,
            width: 4.0,
            mode: 0,
            delay: 0,
        }
    }
}

static CURRENT: LazyLock<Mutex<Settings>> = LazyLock::new(|| {
    let loaded = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok());
    Mutex::new(loaded.unwrap_or_default())
});

pub fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("RustSnap")
}
fn path() -> PathBuf {
    dir().join("settings.json")
}

pub fn get() -> Settings {
    CURRENT.lock().unwrap().clone()
}

pub fn change(f: impl FnOnce(&mut Settings)) {
    let mut s = CURRENT.lock().unwrap();
    f(&mut s);
    let _ = std::fs::create_dir_all(dir());
    if let Ok(json) = serde_json::to_vec_pretty(&*s) {
        let _ = std::fs::write(path(), json);
    }
}
