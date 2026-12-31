//! Réglages, enregistrés dans %APPDATA%\RustSnap\settings.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Prise de capture
    pub auto_copy: bool,
    pub auto_save: bool,
    /// Vide : dossier « Captures d'écran » de Windows.
    pub folder: PathBuf,
    pub ask_save: bool,
    pub multi_window: bool,
    pub border: bool,
    pub border_color: u32,
    pub border_width: f32,
    // Enregistrement d'écran
    pub video_auto_copy: bool,
    pub video_auto_save: bool,
    pub video_folder: PathBuf,
    pub video_ask_save: bool,
    pub mic: bool,
    /// Vide : micro par défaut de Windows.
    pub mic_device: String,
    pub system_audio: bool,
    // Application
    pub hotkeys: bool,
    /// Voir `keys::ACTIONS` ; vide : raccourcis d'origine.
    pub keys: Vec<u32>,
    /// 0 : système, 1 : clair, 2 : sombre.
    pub theme: u32,
    pub auto_update: bool,
    pub ask_install: bool,
    // Dernier état de l'interface
    pub mode: usize,
    pub delay: u32,
    pub quick_markup: bool,
    pub color_format: usize,
    pub text_auto_copy: bool,
    pub text_join_lines: bool,
    pub redact_mails: bool,
    pub redact_phones: bool,
    pub touch_ink: bool,
    pub ink: crate::shapes::Style,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_copy: true,
            auto_save: true,
            folder: PathBuf::new(),
            ask_save: false,
            multi_window: false,
            border: false,
            border_color: 0xFF000000,
            border_width: 2.0,
            video_auto_copy: true,
            video_auto_save: true,
            video_folder: PathBuf::new(),
            video_ask_save: true,
            mic: false,
            mic_device: String::new(),
            system_audio: true,
            hotkeys: true,
            keys: vec![],
            theme: 0,
            auto_update: true,
            ask_install: true,
            mode: 0,
            delay: 0,
            quick_markup: false,
            color_format: 0,
            text_auto_copy: false,
            text_join_lines: false,
            redact_mails: true,
            redact_phones: true,
            touch_ink: false,
            ink: Default::default(),
        }
    }
}

static CURRENT: LazyLock<Mutex<Settings>> = LazyLock::new(|| {
    if cfg!(test) {
        return Mutex::default();
    }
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
    if cfg!(test) {
        return;
    }
    let _ = std::fs::create_dir_all(dir());
    if let Ok(json) = serde_json::to_vec_pretty(&*s) {
        let _ = std::fs::write(path(), json);
    }
}
