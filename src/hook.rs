//! Interception des raccourcis de RustSnap avant Windows.
//! Un RegisterHotKey ne suffit pas : ces raccourcis sont souvent pris par l'Outil Capture.

use crate::keys::{self, ALT, COUNT, CTRL, Combo, SHIFT, WIN};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static ENABLED: AtomicBool = AtomicBool::new(true);
/// Touches dont l'appui a été absorbé : leur relâchement doit l'être aussi.
static ATE: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// Copie des réglages, lisible sans verrou depuis le crochet.
pub static KEYS: [AtomicU32; COUNT] = [const { AtomicU32::new(0) }; COUNT];

/// Combinaison choisie pendant l'écoute (wParam), envoyée à la fenêtre des paramètres.
pub const WM_KEYS: u32 = WM_APP + 22;
/// Fenêtre qui attend un nouveau raccourci, et numéro de celui-ci.
static LISTENER: AtomicIsize = AtomicIsize::new(0);
static SLOT: AtomicUsize = AtomicUsize::new(0);

pub fn listen(hwnd: HWND, slot: usize) {
    SLOT.store(slot, Relaxed);
    LISTENER.store(hwnd.0 as isize, Relaxed);
}
pub fn listening() -> Option<usize> {
    (LISTENER.load(Relaxed) != 0).then(|| SLOT.load(Relaxed))
}
/// Arrête l'écoute et renvoie le raccourci qui était attendu.
pub fn stop_listening() -> Option<usize> {
    let was = listening();
    LISTENER.store(0, Relaxed);
    was
}

/// Le crochet vit dans son propre thread pour ne jamais ralentir le clavier.
pub fn start() {
    std::thread::spawn(|| unsafe {
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), Some(crate::hinstance()), 0).is_ok() {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        }
    });
}

fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}

/// Une touche neutre évite que Windows voie Win ou Alt pressé seul (menu Démarrer, barre de menus).
fn neutral_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
    };
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if handle(info, down) {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Combinaison formée par cette touche et les modificateurs tenus.
/// `None` avec AltGr, que Windows présente comme Ctrl + Alt et qui sert à écrire.
pub fn combo(vk: u32) -> Option<Combo> {
    let (ctrl, alt) = (held(VK_CONTROL), held(VK_MENU));
    if ctrl && alt && held(VK_RMENU) {
        return None;
    }
    let mods = [(ctrl, CTRL), (alt, ALT), (held(VK_SHIFT), SHIFT), (held(VK_LWIN) || held(VK_RWIN), WIN)];
    Some(mods.iter().filter(|m| m.0).fold(vk & 0xFF, |c, m| c | m.1))
}

/// Renvoie `true` si la touche doit être absorbée.
fn handle(info: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let vk = info.vkCode & 0xFF;
    if keys::is_modifier(vk) {
        return false;
    }
    let ate = &ATE[vk as usize];
    if !down {
        return ate.swap(false, Relaxed);
    }
    if ate.load(Relaxed) {
        return true; // Répétition automatique.
    }
    let listener = LISTENER.load(Relaxed);
    if listener != 0 && unsafe { GetForegroundWindow() }.0 as isize == listener {
        ate.store(true, Relaxed);
        neutral_key();
        // 0 : combinaison refusée d'emblée (AltGr).
        let c = combo(vk).unwrap_or(0) as usize;
        let _ = unsafe { PostMessageW(Some(HWND(listener as *mut _)), WM_KEYS, WPARAM(c), LPARAM(0)) };
        return true;
    }
    // La plupart des frappes s'arrêtent ici, sans interroger l'état du clavier.
    if !ENABLED.load(Relaxed) || !KEYS.iter().any(|k| k.load(Relaxed) & 0xFF == vk) {
        return false;
    }
    let Some(c) = combo(vk) else { return false };
    let Some(slot) = KEYS.iter().position(|k| k.load(Relaxed) == c) else { return false };
    ate.store(true, Relaxed);
    neutral_key();
    crate::request_capture(keys::ACTIONS[slot].0);
    true
}
