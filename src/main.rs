#![windows_subsystem = "windows"]

mod capture;
mod gfx;
mod hook;
mod install;
mod output;
mod overlay;
mod settings;
mod update;

use gfx::Image;
use overlay::{Outcome, Overlay};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("RustSnapMain");
const MUTEX: PCWSTR = w!("Local\\RustSnapInstance");

const WM_TRAY: u32 = WM_APP + 1;
const WM_CAPTURE: u32 = WM_APP + 2;
const WM_UPDATE: u32 = WM_APP + 3;

const TIMER_UPDATE: usize = 1;
const TIMER_INSTALL: usize = 2;
/// Les captures différées utilisent TIMER_CAPTURE + mode.
const TIMER_CAPTURE: usize = 10;

const FIRST_CHECK_MS: u32 = 10_000;
const CHECK_EVERY_MS: u32 = 6 * 3600 * 1000;
/// Laisse au menu le temps de disparaître de l'écran.
const MENU_FADE_MS: u32 = 250;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Region,
    Screen,
    Window,
}

impl Mode {
    fn from(n: usize) -> Mode {
        [Mode::Region, Mode::Screen, Mode::Window][n.min(2)]
    }
}

static MAIN: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Capture, dialogue ou menu en cours : pas de nouvelle capture ni de redémarrage.
static BUSY: AtomicBool = AtomicBool::new(false);
static LAST_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
static PENDING: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);

pub fn hinstance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
}
fn main_window() -> HWND {
    HWND(MAIN.load(SeqCst) as *mut _)
}
fn post(msg: u32, wp: usize, lp: isize) {
    let _ = unsafe { PostMessageW(Some(main_window()), msg, WPARAM(wp), LPARAM(lp)) };
}
pub fn request_capture(mode: Mode) {
    post(WM_CAPTURE, mode as usize, 0);
}

fn message(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("RustSnap"), style | MB_SETFOREGROUND) }
}

// ---- Captures ----

fn start_capture(mode: Mode) {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    let result = match mode {
        Mode::Region => open_overlay(),
        Mode::Screen | Mode::Window => {
            let area = if mode == Mode::Screen { capture::current_monitor() } else { capture::active_window() };
            capture::grab(area).map(|dib| {
                deliver(dib.to_image(), Outcome::Copy);
                BUSY.store(false, SeqCst);
            })
        }
    };
    if let Err(e) = result {
        BUSY.store(false, SeqCst);
        notify("Capture impossible", &e.message());
    }
}

fn open_overlay() -> windows::core::Result<()> {
    let screen = capture::virtual_screen();
    let base = capture::grab(screen)?;
    let (dx, dy) = (-screen.x0, -screen.y0);
    let windows = capture::windows().iter().map(|r| r.offset(dx, dy)).collect();
    let mut monitors = capture::monitors();
    for m in &mut monitors {
        m.rect = m.rect.offset(dx, dy);
    }
    let (mx, my) = capture::cursor();
    let s = settings::get();
    let overlay = Overlay::new(base, windows, monitors, (mx + dx, my + dy), s.quick_copy, s.color, s.width)?;
    overlay::show(overlay, (screen.x0, screen.y0), overlay_done)
}

fn overlay_done(outcome: Outcome, mut overlay: Box<Overlay>) {
    let (color, width) = (overlay.color, overlay.width);
    let s = settings::get();
    if (s.color, s.width) != (color, width) {
        settings::change(|s| (s.color, s.width) = (color, width));
    }
    if outcome != Outcome::Cancel {
        match overlay.render() {
            Ok(img) => {
                drop(overlay);
                deliver(img, outcome);
            }
            Err(e) => notify("Capture impossible", &e.message()),
        }
    }
    BUSY.store(false, SeqCst);
}

/// Envoie l'image vers le presse-papiers et/ou un fichier, puis prévient l'utilisateur.
fn deliver(img: Image, outcome: Outcome) {
    let png = match output::encode_png(&img) {
        Ok(p) => p,
        Err(e) => return notify("Capture impossible", &e.to_string()),
    };
    let asked = if outcome == Outcome::SaveAs { output::ask_path(main_window()) } else { None };
    let saved = if let Some(path) = asked {
        Some(std::fs::write(&path, &png).map(|_| path))
    } else if outcome == Outcome::Save || (outcome == Outcome::Copy && settings::get().auto_save) {
        Some(output::save(&png))
    } else {
        None
    };
    // Dialogue annulé : l'image reste au moins disponible dans le presse-papiers.
    let wants_copy = outcome == Outcome::Copy || (outcome == Outcome::SaveAs && saved.is_none());
    let copied = wants_copy.then(|| output::copy(main_window(), &img, &png));

    let title = match (&copied, &saved) {
        (Some(Err(_)), _) => "Copie impossible",
        (_, Some(Err(_))) => "Enregistrement impossible",
        (Some(Ok(_)), _) => "Capture copiée",
        _ => "Capture enregistrée",
    };
    let text = match (&copied, &saved) {
        (Some(Err(e)), _) => e.message(),
        (_, Some(Err(e))) => e.to_string(),
        (_, Some(Ok(p))) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        _ => format!("{} × {} pixels", img.w, img.h),
    };
    *LAST_FILE.lock().unwrap() = saved.and_then(|r| r.ok());
    notify(title, &text);
}

// ---- Zone de notification ----

fn tray_data() -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: main_window(),
        uID: 1,
        ..Default::default()
    }
}

fn put_text(dst: &mut [u16], s: &str) {
    let max = dst.len() - 1;
    for (d, c) in dst[..max].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}

fn add_tray_icon() {
    let mut d = tray_data();
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    put_text(&mut d.szTip, &format!("RustSnap {}", update::VERSION));
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        // La ressource 1 est l'icône de l'application.
        if let Ok(icon) = LoadImageW(Some(hinstance()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED) {
            d.hIcon = HICON(icon.0);
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
    }
}

fn notify(title: &str, text: &str) {
    let mut d = tray_data();
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
    put_text(&mut d.szInfoTitle, title);
    put_text(&mut d.szInfo, text);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

fn show_menu(hwnd: HWND) {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    let s = settings::get();
    let autostart = install::autostart();
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            BUSY.store(false, SeqCst);
            return;
        };
        let item = |id: usize, text: &str, checked: bool| {
            let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(menu, flags, id, &HSTRING::from(text));
        };
        let line = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        };
        item(1, "Capturer une zone\tImpr écran", false);
        item(2, "Capturer l'écran\tCtrl+Impr écran", false);
        item(3, "Capturer une zone dans 3 s", false);
        item(4, "Ouvrir le dossier des captures", false);
        line();
        item(5, "Remplacer Impr écran et Win+Maj+S", s.hotkeys);
        item(6, "Enregistrer aussi les captures copiées", s.auto_save);
        item(7, "Copier dès la sélection, sans éditeur", s.quick_copy);
        item(8, "Lancer au démarrage de Windows", autostart);
        item(9, "Mises à jour automatiques", s.auto_update);
        line();
        if !install::is_installed() {
            item(10, "Installer sur ce PC", false);
        }
        item(11, "Rechercher une mise à jour", false);
        item(12, &format!("Quitter RustSnap {}", update::VERSION), false);
        let (x, y) = capture::cursor();
        // Sans premier plan, le menu ne se ferme pas quand on clique ailleurs.
        let _ = SetForegroundWindow(hwnd);
        let n = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, hwnd, None).0;
        let _ = DestroyMenu(menu);
        n
    };
    BUSY.store(false, SeqCst);
    let later = |mode: Mode, ms| unsafe {
        SetTimer(Some(hwnd), TIMER_CAPTURE + mode as usize, ms, None);
    };
    match choice {
        1 => later(Mode::Region, MENU_FADE_MS),
        2 => later(Mode::Screen, MENU_FADE_MS),
        3 => later(Mode::Region, 3000),
        4 => output::reveal(None),
        5 => {
            settings::change(|s| s.hotkeys = !s.hotkeys);
            apply_hotkeys(hwnd);
        }
        6 => settings::change(|s| s.auto_save = !s.auto_save),
        7 => settings::change(|s| s.quick_copy = !s.quick_copy),
        8 => install::set_autostart(!autostart),
        9 => settings::change(|s| s.auto_update = !s.auto_update),
        10 => install_and_restart(),
        11 => check_updates(true),
        12 => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        _ => {}
    }
}

/// Le crochet clavier fait l'essentiel ; ces raccourcis prennent le relais quand une fenêtre
/// administrateur est active, car Windows lui cache alors les touches.
fn apply_hotkeys(hwnd: HWND) {
    let on = settings::get().hotkeys;
    hook::ENABLED.store(on, SeqCst);
    let keys = [HOT_KEY_MODIFIERS(0), MOD_CONTROL, MOD_ALT];
    for (id, mods) in keys.into_iter().enumerate() {
        unsafe {
            if on {
                let _ = RegisterHotKey(Some(hwnd), id as i32, mods | MOD_NOREPEAT, VK_SNAPSHOT.0 as u32);
            } else {
                let _ = UnregisterHotKey(Some(hwnd), id as i32);
            }
        }
    }
}

// ---- Mises à jour ----

fn check_updates(manual: bool) {
    update::check(move |event| post(WM_UPDATE, manual as usize, Box::into_raw(Box::new(event)) as isize));
}

fn on_update(hwnd: HWND, event: update::Event, manual: bool) {
    match event {
        update::Event::UpToDate if manual => {
            notify("RustSnap est à jour", &format!("Version {}", update::VERSION))
        }
        update::Event::Failed(e) if manual => notify("Mise à jour impossible", &e),
        update::Event::Ready { version, file } => {
            *PENDING.lock().unwrap() = Some((version, file));
            install_pending(hwnd);
        }
        _ => {}
    }
}

fn install_pending(hwnd: HWND) {
    // On n'interrompt jamais une capture : nouvel essai un peu plus tard.
    if BUSY.load(SeqCst) {
        unsafe { SetTimer(Some(hwnd), TIMER_INSTALL, 15_000, None) };
        return;
    }
    let Some((version, file)) = PENDING.lock().unwrap().take() else { return };
    match update::install(&file) {
        Ok(()) => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        Err(e) => notify(&format!("Mise à jour {version} impossible"), &e),
    }
}

// ---- Fenêtre principale (invisible) ----

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => start_capture(Mode::Region),
            WM_RBUTTONUP => show_menu(hwnd),
            NIN_BALLOONUSERCLICK => {
                let file = LAST_FILE.lock().unwrap().clone();
                if file.is_some() {
                    output::reveal(file.as_deref());
                }
            }
            _ => {}
        },
        WM_CAPTURE | WM_HOTKEY => start_capture(Mode::from(wp.0)),
        WM_UPDATE => {
            let event = unsafe { Box::from_raw(lp.0 as *mut update::Event) };
            on_update(hwnd, *event, wp.0 != 0);
        }
        WM_TIMER => match wp.0 {
            TIMER_UPDATE => {
                unsafe { SetTimer(Some(hwnd), TIMER_UPDATE, CHECK_EVERY_MS, None) };
                if settings::get().auto_update {
                    check_updates(false);
                }
            }
            id => {
                let _ = unsafe { KillTimer(Some(hwnd), id) };
                if id == TIMER_INSTALL {
                    install_pending(hwnd);
                } else {
                    start_capture(Mode::from(id - TIMER_CAPTURE));
                }
            }
        },
        WM_DESTROY => unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data());
            PostQuitMessage(0);
        },
        _ if msg == TASKBAR_CREATED.load(SeqCst) => add_tray_icon(),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Prend le verrou d'instance unique, conservé jusqu'à la fin du processus.
fn acquire(wait_ms: u32) -> bool {
    unsafe {
        let Ok(h) = CreateMutexW(None, false, MUTEX) else { return false };
        let r = WaitForSingleObject(h, wait_ms);
        r == WAIT_OBJECT_0 || r == WAIT_ABANDONED
    }
}

/// Ferme l'instance déjà lancée, s'il y en a une, et attend sa fin.
fn replace_running() -> bool {
    unsafe {
        if let Ok(h) = FindWindowW(CLASS, None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    acquire(10_000)
}

fn install_and_restart() {
    match install::install().and_then(|exe| std::process::Command::new(exe).arg("--installed").spawn()) {
        Ok(_) => {
            let h = main_window();
            if !h.is_invalid() {
                let _ = unsafe { DestroyWindow(h) };
            }
        }
        Err(e) => {
            message(&format!("Installation impossible : {e}"), MB_ICONERROR);
        }
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--uninstall" => {
            let q = "Désinstaller RustSnap ?\n\nVos captures sont conservées.";
            if message(q, MB_YESNO | MB_ICONQUESTION) == IDYES {
                replace_running();
                install::uninstall();
            }
            return;
        }
        "--install" => {
            if replace_running() {
                install_and_restart();
            }
            return;
        }
        // L'ancienne version finit de se fermer.
        "--updated" | "--installed" => {
            if !acquire(15_000) {
                return;
            }
        }
        _ => {
            if !acquire(0) {
                // Déjà lancé : ouvrir l'application une seconde fois démarre une capture.
                if arg != "--background"
                    && let Ok(h) = unsafe { FindWindowW(CLASS, None) }
                {
                    let _ = unsafe { PostMessageW(Some(h), WM_CAPTURE, WPARAM(0), LPARAM(0)) };
                }
                return;
            }
            let ask = !cfg!(debug_assertions) && arg.is_empty() && settings::get().ask_install;
            if ask && !install::is_installed() {
                let q = "Installer RustSnap sur ce PC ?\n\n\
                         Oui : l'installer et le lancer à chaque démarrage de Windows.\n\
                         Non : l'utiliser sans installation.";
                match message(q, MB_YESNOCANCEL | MB_ICONQUESTION) {
                    IDYES => return install_and_restart(),
                    IDNO => settings::change(|s| s.ask_install = false),
                    _ => return,
                }
            }
        }
    }
    if let Err(e) = run(&arg) {
        message(&format!("Démarrage impossible : {}", e.message()), MB_ICONERROR);
    }
}

fn run(arg: &str) -> windows::core::Result<()> {
    gfx::init();
    update::clean();
    if install::is_installed() {
        install::refresh_version();
    }
    unsafe {
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), SeqCst);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("RustSnap"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance()),
            None,
        )?;
        MAIN.store(hwnd.0 as isize, SeqCst);
        add_tray_icon();
        apply_hotkeys(hwnd);
        hook::start();
        match arg {
            "--updated" => notify("RustSnap a été mis à jour", &format!("Version {}", update::VERSION)),
            "--installed" => notify("RustSnap est installé", "Appuyez sur Impr écran pour capturer."),
            _ => {}
        }
        // Une version de développement ne doit pas se remplacer par la version publiée.
        if !cfg!(debug_assertions) {
            SetTimer(Some(hwnd), TIMER_UPDATE, FIRST_CHECK_MS, None);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
