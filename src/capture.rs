//! Lecture de l'écran et liste des fenêtres visibles.

use crate::gfx::{Dib, Pt, R};
use crate::overlay::Monitor;
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result};

/// Bureau complet (tous les écrans), en pixels physiques.
pub fn virtual_screen() -> R {
    unsafe {
        R::xywh(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub fn grab(area: R) -> Result<Dib> {
    let dib = Dib::new(area.w(), area.h())?;
    unsafe {
        let screen = GetDC(None);
        let res = BitBlt(dib.dc, 0, 0, dib.w, dib.h, Some(screen), area.x0, area.y0, SRCCOPY | CAPTUREBLT);
        ReleaseDC(None, screen);
        res?;
    }
    Ok(dib)
}

pub fn cursor() -> Pt {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

unsafe extern "system" fn add_monitor(mon: HMONITOR, _: HDC, rect: *mut RECT, lp: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lp.0 as *mut Vec<Monitor>);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        out.push(Monitor { rect: (*rect).into(), scale: x as f32 / 96.0 });
    }
    TRUE
}

pub fn monitors() -> Vec<Monitor> {
    let mut out: Vec<Monitor> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add_monitor), LPARAM(&raw mut out as isize));
    }
    if out.is_empty() {
        out.push(Monitor { rect: virtual_screen(), scale: 1.0 });
    }
    out
}

/// Cadre visible d'une fenêtre, sans l'ombre invisible ajoutée par Windows.
pub fn window_rect(hwnd: HWND) -> Option<R> {
    unsafe {
        let mut r = RECT::default();
        let ptr = (&raw mut r).cast::<c_void>();
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, ptr, size_of::<RECT>() as u32).is_err() {
            GetWindowRect(hwnd, &mut r).ok()?;
        }
        Some(r.into())
    }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe extern "system" fn add_window(hwnd: HWND, lp: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lp.0 as *mut Vec<R>);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return TRUE;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        // Les calques que la souris traverse ne sont pas de vraies fenêtres pour l'utilisateur.
        if cloaked != 0 || ex & WS_EX_TRANSPARENT.0 != 0 || is_desktop(hwnd) {
            return TRUE;
        }
        if let Some(r) = window_rect(hwnd).filter(|r| r.w() > 8 && r.h() > 8) {
            out.push(r);
        }
    }
    TRUE
}

/// Fenêtres visibles, de la plus proche à la plus lointaine.
pub fn windows() -> Vec<R> {
    let mut out: Vec<R> = vec![];
    unsafe {
        let _ = EnumWindows(Some(add_window), LPARAM(&raw mut out as isize));
    }
    out
}

fn is_desktop(hwnd: HWND) -> bool {
    matches!(class_name(hwnd).as_str(), "Progman" | "WorkerW")
}

/// Zone de la fenêtre active, ou de l'écran sous le curseur si c'est le bureau.
pub fn active_window() -> R {
    let hwnd = unsafe { GetForegroundWindow() };
    if !hwnd.is_invalid()
        && !is_desktop(hwnd)
        && let Some(r) = window_rect(hwnd).map(|r| r.intersect(&virtual_screen())).filter(|r| !r.is_empty())
    {
        return r;
    }
    current_monitor().rect
}

/// Écran sous le curseur.
pub fn current_monitor() -> Monitor {
    let p = cursor();
    let mut all = monitors();
    let i = all.iter().position(|m| m.rect.contains(p)).unwrap_or(0);
    all.swap_remove(i)
}
