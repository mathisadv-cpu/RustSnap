#![windows_subsystem = "windows"]

mod capture;
mod crisp;
mod detect;
mod editor;
mod emoji;
mod gfx;
mod hook;
mod icons;
mod ink;
mod install;
mod keys;
mod ocr;
mod output;
mod overlay;
mod popup;
mod record;
mod settings;
mod shapes;
mod system;
mod tools;
mod ui;
mod update;
mod video;

use gfx::Image;
use overlay::{Kind, Outcome, Overlay};
use popup::{Place, item};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering::SeqCst};
use tools::Snip;
use ui::{Icon, glyph};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::OleInitialize;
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
const WM_OPEN_LAST: u32 = WM_APP + 5;
const WM_INSTALL: u32 = WM_APP + 6;

const TIMER_UPDATE: usize = 1;
const TIMER_INSTALL: usize = 2;
const TIMER_SNIP: usize = 3;
const TIMER_CLOSE: usize = 4;
/// Les captures différées utilisent TIMER_CAPTURE + mode.
const TIMER_CAPTURE: usize = 10;

const FIRST_CHECK_MS: u32 = 10_000;
const CHECK_EVERY_MS: u32 = 3600 * 1000;
/// Laisse au menu le temps de disparaître de l'écran.
const MENU_FADE_MS: u32 = 250;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Region,
    Screen,
    Window,
    Record,
    Text,
    Color,
    Image,
}

impl Mode {
    fn from(n: usize) -> Mode {
        use Mode::*;
        [Region, Screen, Window, Record, Text, Color, Image][n.min(6)]
    }
}

static MAIN: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Capture, dialogue ou menu en cours : pas de nouvelle capture ni de redémarrage.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Fenêtre ayant demandé la capture en cours : elle est masquée puis reçoit l'image.
static SOURCE: AtomicIsize = AtomicIsize::new(0);
static SNIP: AtomicUsize = AtomicUsize::new(0);
static KIND: AtomicUsize = AtomicUsize::new(0);
/// Dernière capture (PNG), rouverte par un clic sur la notification.
static CLICK_OPENS_LAST: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Vec<u8>>> = Mutex::new(None);
static RECORDING: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
/// Mise à jour demandée par l'utilisateur, qui attend donc une réponse.
static ASKED: AtomicBool = AtomicBool::new(false);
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
    // Le raccourci d'enregistrement arrête aussi celui en cours.
    if mode == Mode::Record && RECORDING.load(SeqCst) {
        record::stop_current();
        return;
    }
    if BUSY.swap(true, SeqCst) {
        return;
    }
    SOURCE.store(0, SeqCst);
    let snip = Snip::from_index(settings::get().mode);
    finish_capture(match mode {
        Mode::Region => open_overlay(snip, Kind::Photo),
        Mode::Record => open_overlay(snip, Kind::Video),
        Mode::Text => open_overlay(snip, Kind::Text),
        Mode::Color => open_overlay(snip, Kind::Color),
        Mode::Image => open_overlay(snip, Kind::Image),
        Mode::Screen => grab_now(capture::current_monitor().rect),
        Mode::Window => grab_now(capture::active_window()),
    });
}

fn hide_and_snip(editor: HWND, snip: Snip, kind: Kind, delay: u32) {
    if kind == Kind::Video && RECORDING.load(SeqCst) || BUSY.swap(true, SeqCst) {
        return;
    }
    SOURCE.store(editor.0 as isize, SeqCst);
    SNIP.store(snip.index(), SeqCst);
    KIND.store(kind as usize, SeqCst);
    unsafe {
        let _ = ShowWindow(editor, SW_HIDE);
        SetTimer(Some(main_window()), TIMER_SNIP, (delay * 1000).max(MENU_FADE_MS), None);
    }
}

/// Bouton « Nouveau » : la fenêtre se cache, puis la capture démarre après le délai.
pub fn snip_from(editor: HWND, snip: Snip, delay: u32, video: bool) {
    hide_and_snip(editor, snip, if video { Kind::Video } else { Kind::Photo }, delay);
}
pub fn text_from(editor: HWND) {
    hide_and_snip(editor, Snip::Rect, Kind::Text, 0);
}

pub fn image_from(editor: HWND) {
    hide_and_snip(editor, Snip::Rect, Kind::Image, 0);
}

fn delayed_snip() {
    let snip = Snip::from_index(SNIP.load(SeqCst));
    let kind = [Kind::Photo, Kind::Video, Kind::Color, Kind::Text, Kind::Image][KIND.load(SeqCst)];
    finish_capture(if snip == Snip::Screen && kind == Kind::Photo {
        grab_now(capture::current_monitor().rect)
    } else {
        open_overlay(snip, kind)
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
    deliver(img, &Outcome::Take);
    BUSY.store(false, SeqCst);
    Ok(())
}

fn open_overlay(snip: Snip, kind: Kind) -> windows::core::Result<()> {
    let screen = capture::virtual_screen();
    let base = capture::grab(screen)?;
    let (dx, dy) = (-screen.x0, -screen.y0);
    let windows = capture::windows().iter().map(|r| r.offset(dx, dy)).collect();
    let mut monitors = capture::monitors();
    for m in &mut monitors {
        m.rect = m.rect.offset(dx, dy);
    }
    let (mx, my) = capture::cursor();
    let overlay = Overlay::new(base, windows, monitors, (mx + dx, my + dy), snip, kind)?;
    overlay::show(overlay, (screen.x0, screen.y0), overlay_done)
}

fn overlay_done(outcome: Outcome, mut overlay: Box<Overlay>) {
    match outcome {
        Outcome::Cancel => _ = restore_source(),
        Outcome::Copy(text, title) => {
            restore_source();
            match output::copy_text(main_window(), &text) {
                Ok(()) => notify(title, &text.chars().take(120).collect::<String>()),
                Err(e) => notify("Copie impossible", &e.message()),
            }
        }
        Outcome::Record { area, mic, system } => {
            drop(overlay);
            start_recording(area, mic, system);
        }
        _ => {
            let img = overlay.render();
            drop(overlay);
            match img {
                Ok(img) => deliver(img, &outcome),
                Err(e) => return finish_capture(Err(e)),
            }
        }
    }
    BUSY.store(false, SeqCst);
}

/// Entoure l'image d'une bordure de `n` pixels.
fn with_border(img: Image, color: u32, n: i32) -> Image {
    let (w, h) = (img.w + 2 * n, img.h + 2 * n);
    let mut px = vec![color & 0xFFFFFF; (w * h) as usize];
    for (y, row) in img.px.chunks_exact(img.w as usize).enumerate() {
        let at = ((y as i32 + n) * w + n) as usize;
        px[at..at + row.len()].copy_from_slice(row);
    }
    Image { w, h, px }
}

/// Copie l'image, l'enregistre, puis l'affiche dans une fenêtre ou prévient l'utilisateur.
fn deliver(img: Image, how: &Outcome) {
    let set = settings::get();
    let img = if set.border { with_border(img, set.border_color, set.border_width.max(1.0) as i32) } else { img };
    let png = match output::encode_png(&img) {
        Ok(p) => p,
        Err(e) => {
            restore_source();
            return notify("Capture impossible", &e.to_string());
        }
    };
    *LAST.lock().unwrap() = Some(png.clone());
    match how {
        Outcome::Search => {
            restore_source();
            if let Err(e) = system::visual_search(&png) {
                notify("Recherche impossible", &e.to_string());
            }
            return;
        }
        Outcome::Share => {
            restore_source();
            return report(editor::share_image(&img));
        }
        Outcome::SaveAs => {
            restore_source();
            if let Some(path) = output::ask_path(main_window(), output::Ask::Image) {
                match output::write_image(&path, &img) {
                    Ok(()) => announce("Capture d'écran enregistrée", &path.display().to_string(), Some(&path)),
                    Err(e) => notify("Enregistrement impossible", &e),
                }
            }
            return;
        }
        _ => {}
    }
    let copied = output::copy(main_window(), &img, &png).map_err(|e| e.message());
    let save = set.auto_save && *how != Outcome::CopyOnly;
    let saved = if save { output::save(&png).map(Some).map_err(|e| e.to_string()) } else { Ok(None) };
    let shown = restore_source().is_some_and(|h| editor::show_image(h, &img).is_ok());
    match (copied, saved) {
        (Err(e), _) => notify("Copie impossible", &e),
        (_, Err(e)) => notify("Enregistrement impossible", &e),
        (_, Ok(path)) if !shown => {
            let text = if path.is_some() { "Enregistrée automatiquement dans le dossier Captures d'écran." } else { "" };
            // Sans fichier, l'aperçu vient d'une copie temporaire.
            let preview = path.or_else(|| output::temp_png(&png).ok());
            announce("Capture d'écran copiée dans le Presse-papiers", text, preview.as_deref());
        }
        _ => {}
    }
}

/// Notification de capture : un clic ouvre la fenêtre d'annotation.
fn announce(title: &str, text: &str, image: Option<&Path>) {
    if system::toast(title, text, image, Some("Annoter et partager"), || post(WM_OPEN_LAST, 0, 0)).is_err() {
        notify(title, "Cliquez ici pour l'annoter.");
        CLICK_OPENS_LAST.store(true, SeqCst);
    }
}

fn open_last() {
    let img = LAST.lock().unwrap().as_deref().and_then(output::decode_png);
    if let Some(img) = img {
        report(editor::open_image(&img));
    }
}

fn start_recording(area: gfx::R, mic: bool, system: bool) {
    let set = settings::get();
    let dir = if set.video_auto_save { output::video_folder() } else { output::temp_dir() };
    let started = output::create_in(&dir, &output::video_name(), "mp4").map_err(|e| e.to_string()).and_then(|(_, path)| {
        let mid = ((area.x0 + area.x1) / 2, (area.y0 + area.y1) / 2);
        let all = capture::monitors();
        let m = all.iter().find(|m| m.rect.contains(mid)).unwrap_or(&all[0]);
        record::start(area, m, path, record::Sound { mic, system, device: set.mic_device }, recorded).map_err(|e| e.message())
    });
    match started {
        Ok(()) => RECORDING.store(true, SeqCst),
        Err(e) => {
            restore_source();
            notify("Enregistrement impossible", &e);
        }
    }
}

fn recorded(res: Result<Option<PathBuf>, String>) {
    RECORDING.store(false, SeqCst);
    if QUIT.load(SeqCst) {
        return;
    }
    restore_source();
    match res {
        Ok(None) => {}
        Err(e) => notify("Enregistrement impossible", &e),
        Ok(Some(path)) => {
            let set = settings::get();
            if set.video_auto_copy {
                let _ = output::copy_file(main_window(), &path);
            }
            if let Err(e) = editor::open_video(&path, set.video_auto_save) {
                notify("Lecture impossible", &e);
            }
        }
    }
}

fn report<T>(r: windows::core::Result<T>) {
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

/// Menu de l'icône, dessiné comme les autres menus.
fn tray_menu(main: HWND, at: gfx::Pt) {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    // Sans premier plan, le menu ne se ferme pas quand on clique ailleurs.
    to_front(main);
    let recording = RECORDING.load(SeqCst);
    let record = if recording { "Arrêter l'enregistrement" } else { "Nouvel enregistrement" };
    let update = pending_version().map_or("Rechercher une mise à jour".into(), |v| format!("Installer la version {v}"));
    let list = [
        (item(Some(glyph::CAMERA), "Nouvelle capture", keys::hint(Mode::Region)), 1),
        (item(Some(glyph::VIDEO), record, keys::hint(Mode::Record)), 2),
        (item(Some(Icon::TextScan), "Extracteur de texte", keys::hint(Mode::Text)), 3),
        (item(Some(Icon::ImageScan), "Détecteur d'image", keys::hint(Mode::Image)), 10),
        (item(Some(glyph::DROPPER), "Sélecteur de couleur", keys::hint(Mode::Color)), 4),
        (item(Some(glyph::FIT), "Capturer tout l'écran", keys::hint(Mode::Screen)), 5),
        (item(Some(glyph::IMAGE), "Ouvrir RustSnap", "").split(), 6),
        (item(Some(glyph::FOLDER), "Ouvrir le dossier des captures", ""), 7),
        (item(Some(glyph::SETTINGS), "Paramètres", ""), 8),
        (item(Some(glyph::SYNC), &update, ""), 11),
        (item(Some(glyph::CLOSE), "Quitter", "").split(), 9),
    ];
    let (items, ids): (Vec<_>, Vec<_>) = list.into_iter().unzip();
    let menu = popup::Menu::new(items, capture::current_monitor().scale);
    // Le menu s'ouvre au-dessus du curseur, comme ceux de la barre des tâches.
    let h = popup::Popup::size(&menu).1;
    let mut menu = menu;
    popup::run(main, Place::At((at.0, at.1 - h)), &mut menu);
    BUSY.store(false, SeqCst);
    let later = |mode: Mode| unsafe {
        SetTimer(Some(main), TIMER_CAPTURE + mode as usize, MENU_FADE_MS, None);
    };
    match menu.choice.map(|i| ids[i]) {
        Some(1) => later(Mode::Region),
        Some(2) => later(Mode::Record),
        Some(3) => later(Mode::Text),
        Some(4) => later(Mode::Color),
        Some(10) => later(Mode::Image),
        Some(5) => later(Mode::Screen),
        Some(6) => report(editor::open_or_focus()),
        Some(7) => output::reveal(&output::folder()),
        Some(8) => report(editor::open_settings()),
        Some(9) => post(WM_CLOSE, 0, 0),
        // La réponse s'affiche dans la fenêtre : les notifications peuvent être coupées.
        Some(11) => {
            report(editor::open_settings());
            editor::tell("Recherche en cours…");
            check_updates(true);
        }
        _ => {}
    }
}

/// Le crochet clavier fait l'essentiel ; ces raccourcis prennent le relais quand une fenêtre
/// administrateur est active, car Windows lui cache alors les touches.
pub fn apply_hotkeys() {
    let (set, hwnd) = (settings::get(), main_window());
    hook::ENABLED.store(set.hotkeys, SeqCst);
    for (id, c) in keys::all(&set.keys).into_iter().enumerate() {
        hook::KEYS[id].store(c, SeqCst);
        let mods = [(keys::CTRL, MOD_CONTROL), (keys::ALT, MOD_ALT), (keys::SHIFT, MOD_SHIFT), (keys::WIN, MOD_WIN)];
        let mods = mods.iter().filter(|m| c & m.0 != 0).fold(MOD_NOREPEAT, |a, m| a | m.1);
        // Ici, Ctrl + Alt se déclencherait aussi avec AltGr, en pleine frappe.
        let typing = c & (keys::CTRL | keys::ALT) == keys::CTRL | keys::ALT;
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), id as i32);
            if set.hotkeys && c != 0 && !typing {
                // Refusé quand Windows ou une autre application l'utilise : le crochet suffit.
                let _ = RegisterHotKey(Some(hwnd), id as i32, mods, c & 0xFF);
            }
        }
    }
}

// ---- Mises à jour ----

/// Version téléchargée, qui attend le bon moment pour s'installer.
pub fn pending_version() -> Option<String> {
    PENDING.lock().unwrap().as_ref().map(|p| p.0.clone())
}

pub fn check_updates(manual: bool) {
    if manual {
        ASKED.store(true, SeqCst);
    }
    if pending_version().is_some() {
        return post(WM_INSTALL, 0, 0);
    }
    update::check(|event| post(WM_UPDATE, 0, Box::into_raw(Box::new(event)) as isize));
}

fn on_update(hwnd: HWND, event: update::Event) {
    // Une demande faite pendant une vérification automatique reçoit aussi sa réponse.
    let tell = |title: &str, text: &str| {
        if ASKED.swap(false, SeqCst) && !editor::tell(&format!("{title} : {text}")) {
            notify(title, text);
        }
    };
    match event {
        update::Event::UpToDate => tell("RustSnap est à jour", &format!("version {}", update::VERSION)),
        update::Event::Failed(e) => tell("Mise à jour impossible", &e),
        update::Event::Ready { version, file } => {
            *PENDING.lock().unwrap() = Some((version, file));
            install_pending(hwnd);
        }
    }
}

fn install_pending(hwnd: HWND) {
    let Some(version) = pending_version() else { return };
    let asked = ASKED.swap(false, SeqCst);
    let busy = BUSY.load(SeqCst) || RECORDING.load(SeqCst);
    // Sans demande, on n'interrompt ni une capture, ni une retouche, ni la fenêtre utilisée.
    let mut go = !busy && (asked || !editor::in_use());
    if asked && busy {
        editor::tell(&format!("La version {version} s'installera après la capture en cours"));
    } else if go && asked && editor::any_content() {
        let q = format!("Installer la version {version} maintenant ?\n\nRustSnap redémarre et ferme ce qui est ouvert.");
        go = message(None, &q, MB_YESNO | MB_ICONQUESTION) == IDYES;
    }
    if !go || !editor::close_all() {
        // Nouvel essai un peu plus tard.
        unsafe { SetTimer(Some(hwnd), TIMER_INSTALL, 15_000, None) };
        return;
    }
    let Some((_, file)) = PENDING.lock().unwrap().take() else { return };
    match update::install(&file, if asked { "--updated-open" } else { "--updated" }) {
        Ok(()) => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        Err(e) if asked => {
            message(None, &format!("Mise à jour {version} impossible : {e}"), MB_ICONERROR);
        }
        Err(e) => notify(&format!("Mise à jour {version} impossible"), &e),
    }
}

// ---- Fenêtre principale (invisible) ----

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => start_capture(Mode::Region),
            WM_RBUTTONUP => tray_menu(hwnd, capture::cursor()),
            NIN_BALLOONUSERCLICK if CLICK_OPENS_LAST.load(SeqCst) => open_last(),
            _ => {}
        },
        WM_CAPTURE => start_capture(Mode::from(wp.0)),
        WM_HOTKEY => _ = keys::ACTIONS.get(wp.0).map(|a| start_capture(a.0)),
        WM_OPEN_LAST => open_last(),
        WM_OPEN => report(editor::open_or_focus()),
        // Les fenêtres ouvertes peuvent proposer d'enregistrer, et donc retenir la fermeture.
        WM_CLOSE => {
            // Une vidéo en cours est d'abord terminée proprement.
            if RECORDING.load(SeqCst) {
                QUIT.store(true, SeqCst);
                record::stop_current();
                unsafe { SetTimer(Some(hwnd), TIMER_CLOSE, 300, None) };
            } else if editor::close_all() {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
        }
        WM_UPDATE => {
            let event = unsafe { Box::from_raw(lp.0 as *mut update::Event) };
            on_update(hwnd, *event);
        }
        WM_INSTALL => install_pending(hwnd),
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
                    TIMER_CLOSE => post(WM_CLOSE, 0, 0),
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

pub fn install_and_restart() {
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
        "--updated" | "--updated-open" | "--installed" => {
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
    update::clean();
    // Les fichiers de passage de la session précédente ne servent plus.
    let _ = std::fs::remove_dir_all(output::temp_dir());
    system::register_toasts();
    if install::is_installed() {
        install::refresh_version();
    }
    unsafe {
        // Requis par le partage et le choix d'un dossier.
        let _ = OleInitialize(None);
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
        apply_hotkeys();
        hook::start();
        match arg {
            "--updated" => notify("RustSnap a été mis à jour", &format!("Version {}", update::VERSION)),
            // Mise à jour demandée depuis les paramètres : on y revient.
            "--updated-open" => {
                report(editor::open_settings());
                editor::tell(&format!("RustSnap a été mis à jour : version {}", update::VERSION));
            }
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
