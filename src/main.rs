#![windows_subsystem = "windows"]

mod capture;
mod editor;
mod gfx;
mod hook;
mod install;
mod output;
mod overlay;
mod settings;
mod shapes;
mod update;

use gfx::Image;
use overlay::{Outcome, Overlay, Snip};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering::SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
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
const WM_OPEN: u32 = WM_APP + 4;

const TIMER_UPDATE: usize = 1;
const TIMER_INSTALL: usize = 2;
const TIMER_SNIP: usize = 3;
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
/// Fenêtre ayant demandé la capture en cours : elle est masquée puis reçoit l'image.
static SOURCE: AtomicIsize = AtomicIsize::new(0);
static SNIP: AtomicUsize = AtomicUsize::new(0);
/// Dernière capture (PNG), rouverte par un clic sur la notification.
static CLICK_OPENS_LAST: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Vec<u8>>> = Mutex::new(None);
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

pub fn message(owner: Option<HWND>, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(owner, &HSTRING::from(text), w!("RustSnap"), style | MB_SETFOREGROUND) }
}

/// Windows n'accorde le premier plan qu'au processus ayant reçu la dernière entrée :
/// un déplacement de souris nul nous donne ce droit.
pub fn to_front(hwnd: HWND) {
    unsafe {
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
}

// ---- Captures ----

/// Raccourcis clavier et menu : la capture part tout de suite.
fn start_capture(mode: Mode) {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    SOURCE.store(0, SeqCst);
    let area = match mode {
        Mode::Region => return finish_capture(open_overlay(Snip::from_index(settings::get().mode))),
        Mode::Screen => capture::current_monitor().rect,
        Mode::Window => capture::active_window(),
    };
    finish_capture(grab_now(area));
}

/// Bouton « Nouveau » : la fenêtre se cache, puis la capture démarre après le délai.
pub fn snip_from(editor: HWND, snip: Snip, delay: u32) {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    SOURCE.store(editor.0 as isize, SeqCst);
    SNIP.store(snip.index(), SeqCst);
    unsafe {
        let _ = ShowWindow(editor, SW_HIDE);
        SetTimer(Some(main_window()), TIMER_SNIP, (delay * 1000).max(MENU_FADE_MS), None);
    }
}

fn delayed_snip() {
    let snip = Snip::from_index(SNIP.load(SeqCst));
    finish_capture(if snip == Snip::Screen {
        grab_now(capture::current_monitor().rect)
    } else {
        open_overlay(snip)
    });
}

/// En cas d'erreur, libère le verrou et rend sa fenêtre à l'utilisateur.
fn finish_capture(result: windows::core::Result<()>) {
    if let Err(e) = result {
        restore_source();
        BUSY.store(false, SeqCst);
        notify("Capture impossible", &e.message());
    }
}

fn restore_source() -> Option<HWND> {
    let h = SOURCE.swap(0, SeqCst);
    let hwnd = HWND(h as *mut _);
    if h == 0 || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    to_front(hwnd);
    Some(hwnd)
}

fn grab_now(area: gfx::R) -> windows::core::Result<()> {
    let img = capture::grab(area)?.to_image();
    deliver(img);
    BUSY.store(false, SeqCst);
    Ok(())
}

fn open_overlay(snip: Snip) -> windows::core::Result<()> {
    let screen = capture::virtual_screen();
    let base = capture::grab(screen)?;
    let (dx, dy) = (-screen.x0, -screen.y0);
    let windows = capture::windows().iter().map(|r| r.offset(dx, dy)).collect();
    let mut monitors = capture::monitors();
    for m in &mut monitors {
        m.rect = m.rect.offset(dx, dy);
    }
    let (mx, my) = capture::cursor();
    let overlay = Overlay::new(base, windows, monitors, (mx + dx, my + dy), snip)?;
    overlay::show(overlay, (screen.x0, screen.y0), overlay_done)
}

fn overlay_done(outcome: Outcome, overlay: Box<Overlay>) {
    let mode = overlay.snip.index();
    if outcome == Outcome::Take && settings::get().mode != mode {
        settings::change(|s| s.mode = mode);
    }
    if outcome == Outcome::Cancel {
        restore_source();
    } else {
        let img = overlay.render();
        drop(overlay);
        match img {
            Ok(img) => deliver(img),
            Err(e) => return finish_capture(Err(e)),
        }
    }
    BUSY.store(false, SeqCst);
}

/// Copie l'image, l'enregistre, puis l'affiche dans une fenêtre ou prévient l'utilisateur.
fn deliver(img: Image) {
    let png = match output::encode_png(&img) {
        Ok(p) => p,
        Err(e) => {
            restore_source();
            return notify("Capture impossible", &e.to_string());
        }
    };
    let set = settings::get();
    let copied = output::copy(main_window(), &img, &png).map_err(|e| e.message());
    let saved = if set.auto_save { output::save(&png).map(|_| ()).map_err(|e| e.to_string()) } else { Ok(()) };
    *LAST.lock().unwrap() = Some(png);
    let shown = match restore_source() {
        Some(hwnd) => editor::show_image(hwnd, &img).is_ok(),
        None => set.open_editor && editor::open(Some(&img)).is_ok(),
    };
    match (copied, saved) {
        (Err(e), _) => notify("Copie impossible", &e),
        (_, Err(e)) => notify("Enregistrement impossible", &e),
        _ if !shown => {
            notify("Capture copiée", "Cliquez ici pour l'annoter.");
            CLICK_OPENS_LAST.store(true, SeqCst);
        }
        _ => {}
    }
}

fn open_last() {
    let img = LAST.lock().unwrap().as_deref().and_then(output::decode_png);
    if let Some(img) = img {
        report(editor::open(Some(&img)).map(|_| ()));
    }
}

fn report(r: windows::core::Result<()>) {
    if let Err(e) = r {
        notify("Ouverture impossible", &e.message());
    }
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
    CLICK_OPENS_LAST.store(false, SeqCst);
    let mut d = tray_data();
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
    put_text(&mut d.szInfoTitle, title);
    put_text(&mut d.szInfo, text);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

/// Active les menus sombres. Fonctions non documentées mais stables depuis Windows 10 1903 ;
/// si elles manquent, les menus restent clairs.
fn follow_dark_mode() {
    unsafe {
        let Ok(lib) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        if let Some(f) = GetProcAddress(lib, windows::core::PCSTR(135 as _)) {
            let set_preferred_app_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set_preferred_app_mode(1);
        }
    }
}

/// Entrée de menu : identifiant (0 = séparateur), texte, coche.
type Item = (usize, String, bool);

fn track(owner: HWND, at: gfx::Pt, items: &[Item]) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        for (id, text, checked) in items {
            let _ = if *id == 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, None)
            } else {
                AppendMenuW(menu, if *checked { MF_CHECKED } else { MF_STRING }, *id, &HSTRING::from(text))
            };
        }
        // Sans premier plan, le menu ne se ferme pas quand on clique ailleurs.
        let _ = SetForegroundWindow(owner);
        let n = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.0, at.1, None, owner, None).0;
        let _ = DestroyMenu(menu);
        n as usize
    }
}

/// Petit menu de choix ; renvoie l'index choisi.
pub fn popup(owner: HWND, at: gfx::Pt, items: &[(String, bool)]) -> Option<usize> {
    let items: Vec<Item> = items.iter().enumerate().map(|(i, t)| (i + 1, t.0.clone(), t.1)).collect();
    track(owner, at, &items).checked_sub(1)
}

/// Menu des options, depuis l'icône ou depuis une fenêtre.
pub fn show_menu(owner: HWND, at: gfx::Pt) {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    let s = settings::get();
    let autostart = install::autostart();
    let main = main_window();
    let mut items: Vec<Item> = vec![];
    let mut item = |id: usize, text: &str, checked: bool| items.push((id, text.to_string(), checked));
    if owner == main {
        item(1, "Ouvrir RustSnap", false);
        item(2, "Capturer une zone\tImpr écran", false);
        item(3, "Capturer l'écran\tCtrl+Impr écran", false);
    }
    item(4, "Ouvrir le dossier des captures", false);
    item(0, "", false);
    item(5, "Remplacer Impr écran et Win+Maj+S", s.hotkeys);
    item(6, "Enregistrer automatiquement les captures", s.auto_save);
    item(7, "Ouvrir la fenêtre après chaque capture", s.open_editor);
    item(8, "Lancer au démarrage de Windows", autostart);
    item(9, "Mises à jour automatiques", s.auto_update);
    item(0, "", false);
    if !install::is_installed() {
        item(10, "Installer sur ce PC", false);
    }
    item(11, "Rechercher une mise à jour", false);
    item(12, &format!("Quitter RustSnap {}", update::VERSION), false);
    let choice = track(owner, at, &items);
    BUSY.store(false, SeqCst);
    let later = |mode: Mode| unsafe {
        SetTimer(Some(main), TIMER_CAPTURE + mode as usize, MENU_FADE_MS, None);
    };
    match choice {
        1 => report(editor::open_or_focus()),
        2 => later(Mode::Region),
        3 => later(Mode::Screen),
        4 => output::reveal(),
        5 => {
            settings::change(|s| s.hotkeys = !s.hotkeys);
            apply_hotkeys(main);
        }
        6 => settings::change(|s| s.auto_save = !s.auto_save),
        7 => settings::change(|s| s.open_editor = !s.open_editor),
        8 => install::set_autostart(!autostart),
        9 => settings::change(|s| s.auto_update = !s.auto_update),
        10 => install_and_restart(),
        11 => check_updates(true),
        12 => post(WM_CLOSE, 0, 0),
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
            if manual && editor::any_open() {
                notify("Mise à jour prête", &format!("La version {version} s'installera à la fermeture de RustSnap."));
            }
            *PENDING.lock().unwrap() = Some((version, file));
            install_pending(hwnd);
        }
        _ => {}
    }
}

fn install_pending(hwnd: HWND) {
    // On n'interrompt ni une capture ni une retouche : nouvel essai un peu plus tard.
    if BUSY.load(SeqCst) || editor::any_open() {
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
            WM_RBUTTONUP => show_menu(hwnd, capture::cursor()),
            NIN_BALLOONUSERCLICK if CLICK_OPENS_LAST.load(SeqCst) => open_last(),
            _ => {}
        },
        WM_CAPTURE | WM_HOTKEY => start_capture(Mode::from(wp.0)),
        WM_OPEN => report(editor::open_or_focus()),
        // Les fenêtres ouvertes peuvent proposer d'enregistrer, et donc retenir la fermeture.
        WM_CLOSE => {
            if editor::close_all() {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
        }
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
                match id {
                    TIMER_INSTALL => install_pending(hwnd),
                    TIMER_SNIP => delayed_snip(),
                    _ => start_capture(Mode::from(id - TIMER_CAPTURE)),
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
            message(None, &format!("Installation impossible : {e}"), MB_ICONERROR);
        }
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--uninstall" => {
            let q = "Désinstaller RustSnap ?\n\nVos captures sont conservées.";
            if message(None, q, MB_YESNO | MB_ICONQUESTION) == IDYES {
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
                // Déjà lancé : l'instance en cours affiche sa fenêtre.
                if arg != "--background"
                    && let Ok(h) = unsafe { FindWindowW(CLASS, None) }
                {
                    let _ = unsafe { PostMessageW(Some(h), WM_OPEN, WPARAM(0), LPARAM(0)) };
                }
                return;
            }
            let ask = !cfg!(debug_assertions) && arg.is_empty() && settings::get().ask_install;
            if ask && !install::is_installed() {
                let q = "Installer RustSnap sur ce PC ?\n\n\
                         Oui : l'installer et le lancer à chaque démarrage de Windows.\n\
                         Non : l'utiliser sans installation.";
                match message(None, q, MB_YESNOCANCEL | MB_ICONQUESTION) {
                    IDYES => return install_and_restart(),
                    IDNO => settings::change(|s| s.ask_install = false),
                    _ => return,
                }
            }
        }
    }
    if let Err(e) = run(&arg) {
        message(None, &format!("Démarrage impossible : {}", e.message()), MB_ICONERROR);
    }
}

fn run(arg: &str) -> windows::core::Result<()> {
    gfx::init();
    follow_dark_mode();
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
            "--background" => {}
            _ => report(editor::open_or_focus()),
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
