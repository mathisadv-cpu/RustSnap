//! Interception d'Impr écran et de Win+Maj+S, R, T et I avant Windows.
//! Un RegisterHotKey ne suffit pas : ces raccourcis sont déjà pris par l'Outil Capture.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static ENABLED: AtomicBool = AtomicBool::new(true);
/// Touches dont l'appui a été absorbé : leur relâchement doit l'être aussi.
static ATE: [AtomicBool; 5] = [const { AtomicBool::new(false) }; 5];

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

/// Renvoie `true` si la touche doit être absorbée.
fn handle(info: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let keys = [VK_SNAPSHOT, VK_S, VK_R, VK_T, VK_I];
    let Some(key) = keys.iter().position(|k| k.0 as u32 == info.vkCode) else { return false };
    let ate = &ATE[key];
    if !down {
        return ate.swap(false, Relaxed);
    }
    if ate.load(Relaxed) {
        return true; // Répétition automatique.
    }
    let win = held(VK_LWIN) || held(VK_RWIN);
    let alt = info.flags.0 & LLKHF_ALTDOWN.0 != 0;
    let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
    let mode = match (key, win, ctrl, alt, shift) {
        (0, false, false, false, false) => crate::Mode::Region,
        (0, false, true, false, false) => crate::Mode::Screen,
        (0, false, false, true, false) => crate::Mode::Window,
        (1, true, false, false, true) => crate::Mode::Region,
        (2, true, false, false, true) => crate::Mode::Record,
        (3, true, false, false, true) => crate::Mode::Text,
        (4, true, false, false, true) => crate::Mode::Image,
        _ => return false,
    };
    if !ENABLED.load(Relaxed) {
        return false;
    }
    ate.store(true, Relaxed);
    neutral_key();
    crate::request_capture(mode);
    true
}
