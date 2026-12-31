//! Fenêtre principale : nouvelle capture, annotations, vidéos et paramètres.
//! `Editor` contient la logique, sans dépendre d'une fenêtre ; la partie Win32 est en bas.

use crate::gfx::{Dib, Font, Gfx, Image, Pt, R, text_width};
use crate::ink::{Ink, draw_selection};
use crate::ocr::Text;
use crate::output::{self, Ask};
use crate::popup::{self, Mark, Palette, Place, item};
use crate::record::clock;
use crate::settings::{self, Settings};
use crate::{Mode, hook, keys};
use crate::shapes::{COLORS, Shape, Tool};
use crate::tools::*;
use crate::ui::{Bar, Icon, Look, TEXT, Theme, draw_icon, glyph, shade};
use crate::video::{self, Player, WM_VIDEO_PAINT};
use crate::{install, system, update};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const DELAYS: [u32; 4] = [0, 3, 5, 10];
const ZOOMS: [f32; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
/// Largeur sous laquelle les outils passent en bas de la fenêtre.
const WIDE: f32 = 1040.0;

pub struct Picture {
    ink: Ink,
    crop: Option<R>,
    text: Option<Text>,
    /// `None` : ajustée à la fenêtre.
    zoom: Option<f32>,
    pan: (f32, f32),
    /// Dernière version copiée automatiquement.
    copied: u32,
}

enum Content {
    Empty,
    Picture(Box<Picture>),
    Video(Box<Player>),
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Ink,
    Text,
    Crop(u8, Pt),
    Pan(Pt),
    Seek,
    CutStart,
    CutEnd,
}

/// Correspondance entre l'image et la fenêtre.
struct Map {
    view: R,
    x: f32,
    y: f32,
    z: f32,
}

impl Map {
    fn to_image(&self, p: Pt) -> Pt {
        let f = |v: i32, o: f32| ((v as f32 - o) / self.z).floor() as i32;
        (f(p.0, self.x) + self.view.x0, f(p.1, self.y) + self.view.y0)
    }
    fn to_client(&self, p: Pt) -> (f32, f32) {
        let f = |v: i32, o: f32| (v as f32 + 0.5) * self.z + o;
        (f(p.0 - self.view.x0, self.x), f(p.1 - self.view.y0, self.y))
    }
    fn rect(&self, r: R) -> R {
        let f = |v: i32, o: f32| (v as f32 * self.z + o).round() as i32;
        let v = &self.view;
        R::new(f(r.x0 - v.x0, self.x), f(r.y0 - v.y0, self.y), f(r.x1 - v.x0, self.x), f(r.y1 - v.y0, self.y))
    }
}

pub struct Editor {
    back: Dib,
    scale: f32,
    theme: Theme,
    video_mode: bool,
    snip: Snip,
    delay: u32,
    content: Content,
    kit: Kit,
    settings: bool,
    scroll: i32,
    drag: Drag,
    mouse: Pt,
    hover: Option<Cmd>,
    status: Option<String>,
}

// ---- Paramètres ----

#[derive(Clone, Copy, PartialEq)]
enum Opt {
    AutoCopy,
    AutoSave,
    AskSave,
    MultiWindow,
    Border,
    VideoCopy,
    VideoSave,
    VideoAsk,
    Mic,
    SystemAudio,
    Hotkeys,
    AutoUpdate,
    Autostart,
}

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Folder,
    OpenFolder,
    VideoFolder,
    OpenVideoFolder,
    BorderStyle,
    /// Changer le raccourci de ce numéro.
    Keys(usize),
    ResetKeys,
    Theme,
    CheckUpdate,
    Install,
    Site,
}

enum Row {
    Title(&'static str),
    Toggle(Icon, &'static str, &'static str, Opt),
    Button(Icon, String, String, &'static str, Do),
    /// Bouton rattaché à la ligne précédente.
    Extra(String, String, &'static str, Do),
    Note(String),
}

fn option(s: &Settings, o: Opt) -> bool {
    match o {
        Opt::AutoCopy => s.auto_copy,
        Opt::AutoSave => s.auto_save,
        Opt::AskSave => s.ask_save,
        Opt::MultiWindow => s.multi_window,
        Opt::Border => s.border,
        Opt::VideoCopy => s.video_auto_copy,
        Opt::VideoSave => s.video_auto_save,
        Opt::VideoAsk => s.video_ask_save,
        Opt::Mic => s.mic,
        Opt::SystemAudio => s.system_audio,
        Opt::Hotkeys => s.hotkeys,
        Opt::AutoUpdate => s.auto_update,
        Opt::Autostart => install::autostart(),
    }
}

fn toggle(o: Opt) {
    if o == Opt::Autostart {
        return install::set_autostart(!install::autostart());
    }
    settings::change(|s| {
        let v = match o {
            Opt::AutoCopy => &mut s.auto_copy,
            Opt::AutoSave => &mut s.auto_save,
            Opt::AskSave => &mut s.ask_save,
            Opt::MultiWindow => &mut s.multi_window,
            Opt::Border => &mut s.border,
            Opt::VideoCopy => &mut s.video_auto_copy,
            Opt::VideoSave => &mut s.video_auto_save,
            Opt::VideoAsk => &mut s.video_ask_save,
            Opt::Mic => &mut s.mic,
            Opt::SystemAudio => &mut s.system_audio,
            Opt::Hotkeys => &mut s.hotkeys,
            Opt::AutoUpdate | Opt::Autostart => &mut s.auto_update,
        };
        *v = !*v;
    });
}

fn rows() -> Vec<Row> {
    let set = settings::get();
    let path = |p: PathBuf| p.display().to_string();
    let theme = ["Utiliser le paramètre système", "Clair", "Sombre"][set.theme.min(2) as usize];
    let mut out = vec![
        Row::Title("Prise de capture"),
        Row::Toggle(glyph::COPY, "Modifications copiées automatiquement", "Les modifications sont copiées dans le Presse-papiers", Opt::AutoCopy),
        Row::Toggle(glyph::SAVE, "Enregistrer automatiquement les captures d'écran originales", "Chaque capture est enregistrée dans le dossier ci-dessous", Opt::AutoSave),
        Row::Extra("Dossier des captures d'écran".into(), path(output::folder()), "Modifier", Do::Folder),
        Row::Extra(String::new(), String::new(), "Ouvrir le dossier", Do::OpenFolder),
        Row::Toggle(glyph::ASK, "Demander d'enregistrer les captures d'écran modifiées", "Avant de fermer une capture modifiée", Opt::AskSave),
        Row::Toggle(glyph::WINDOWS, "Plusieurs fenêtres", "Ouvrir chaque capture d'écran dans une nouvelle fenêtre", Opt::MultiWindow),
        Row::Toggle(Icon::Rect, "Ajouter une bordure à chaque capture d'écran", "", Opt::Border),
    ];
    if set.border {
        out.push(Row::Extra("Couleur et épaisseur".into(), format!("{} px", set.border_width), "Modifier", Do::BorderStyle));
    }
    out.extend([
        Row::Title("Enregistrement d'écran"),
        Row::Toggle(glyph::COPY, "Enregistrements copiés automatiquement", "Le fichier vidéo est copié dans le Presse-papiers", Opt::VideoCopy),
        Row::Toggle(glyph::SAVE, "Enregistrer automatiquement les enregistrements d'écran originaux", "Chaque vidéo est enregistrée dans le dossier ci-dessous", Opt::VideoSave),
        Row::Extra("Dossier des enregistrements d'écran".into(), path(output::video_folder()), "Modifier", Do::VideoFolder),
        Row::Extra(String::new(), String::new(), "Ouvrir le dossier", Do::OpenVideoFolder),
        Row::Toggle(glyph::ASK, "Demander d'enregistrer les enregistrements d'écran modifiés", "Avant de fermer une vidéo modifiée", Opt::VideoAsk),
        Row::Toggle(glyph::MIC, "Inclure l'entrée du microphone par défaut", "", Opt::Mic),
        Row::Toggle(glyph::SPEAKER, "Inclure l'audio système par défaut", "", Opt::SystemAudio),
        Row::Title("Raccourcis"),
        Row::Toggle(glyph::KEYBOARD, "Utiliser les raccourcis clavier", "Ils passent avant ceux de Windows et des autres applications", Opt::Hotkeys),
    ]);
    if set.hotkeys {
        let current = keys::all(&set.keys);
        for (i, a) in keys::ACTIONS.iter().enumerate() {
            let (sub, label) = if hook::listening() == Some(i) {
                ("Appuyez sur les touches voulues (Suppr : aucun raccourci, Échap : annuler)".into(), "Annuler")
            } else {
                (keys::name(current[i]), "Modifier")
            };
            out.push(Row::Extra(a.1.into(), sub, label, Do::Keys(i)));
        }
        if current != keys::all(&[]) {
            out.push(Row::Extra(String::new(), String::new(), "Rétablir les raccourcis d'origine", Do::ResetKeys));
        }
    }
    out.extend([
        Row::Title("Apparence"),
        Row::Button(glyph::PAINT, "Thème d'application".into(), theme.into(), "Modifier", Do::Theme),
        Row::Title("À propos"),
        Row::Toggle(glyph::SYNC, "Mises à jour automatiques", "Installées en arrière-plan", Opt::AutoUpdate),
        match crate::pending_version() {
            Some(v) => {
                let sub = format!("La version {v} est prête");
                Row::Button(glyph::INFO, format!("RustSnap {}", update::VERSION), sub, "Installer et redémarrer", Do::CheckUpdate)
            }
            None => Row::Button(glyph::INFO, format!("RustSnap {}", update::VERSION), String::new(), "Rechercher une mise à jour", Do::CheckUpdate),
        },
    ]);
    if install::is_installed() {
        out.push(Row::Toggle(glyph::POWER, "Lancer au démarrage de Windows", "", Opt::Autostart));
    } else {
        out.push(Row::Button(glyph::DOWNLOAD, "Installer RustSnap sur ce PC".into(), String::new(), "Installer", Do::Install));
    }
    out.push(Row::Button(glyph::GLOBE, "Code source et versions".into(), "Licence MIT".into(), "Ouvrir la page", Do::Site));
    out.push(Row::Note("RustSnap est un projet indépendant, sans lien avec Microsoft.".into()));
    out
}

impl Editor {
    pub fn new(size: Pt, scale: f32) -> Result<Editor> {
        let set = settings::get();
        Ok(Editor {
            back: Dib::new(size.0.max(1), size.1.max(1))?,
            scale,
            theme: Theme::current(),
            video_mode: false,
            snip: Snip::from_index(set.mode),
            delay: set.delay,
            content: Content::Empty,
            kit: Kit::new(),
            settings: false,
            scroll: 0,
            drag: Drag::None,
            mouse: (-1, -1),
            hover: None,
            status: None,
        })
    }
    pub fn set_image(&mut self, img: &Image) -> Result<()> {
        let ink = Ink::from_image(img)?;
        self.content =
            Content::Picture(Box::new(Picture { ink, crop: None, text: None, zoom: None, pan: (0.0, 0.0), copied: 0 }));
        self.settings = false;
        self.video_mode = false;
        self.drag = Drag::None;
        Ok(())
    }
    fn pic(&mut self) -> Option<&mut Picture> {
        if let Content::Picture(p) = &mut self.content { Some(p) } else { None }
    }
    fn pic_ref(&self) -> Option<&Picture> {
        if let Content::Picture(p) = &self.content { Some(p) } else { None }
    }
    fn player(&self) -> Option<&Player> {
        if let Content::Video(p) = &self.content { Some(p) } else { None }
    }
    fn unsaved(&self) -> bool {
        match &self.content {
            Content::Empty => false,
            Content::Picture(p) => p.ink.unsaved,
            Content::Video(p) => p.unsaved,
        }
    }
    pub fn flatten(&mut self) -> Option<Image> {
        let p = self.pic()?;
        p.ink.extract(p.ink.view()).ok()
    }

    // ---- Disposition ----

    fn u(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }
    fn wide(&self) -> bool {
        self.back.w as f32 >= WIDE * self.scale
    }
    fn center_bar(&self, y: f32) -> Option<Bar<Cmd>> {
        let s = self.scale;
        let mut b = Bar::new(0.0, y, s);
        match &self.content {
            Content::Empty => return None,
            Content::Picture(p) => {
                self.kit.buttons(&mut b);
                b.sep();
                b.icon(Cmd::Crop, glyph::CROP, "Rogner l'image");
                b.icon(Cmd::Scan, Icon::TextScan, "Analyser le texte").on = p.text.is_some();
                b.sep();
                b.icon(Cmd::Undo, glyph::UNDO, "Annuler (Ctrl+Z)").enabled = p.ink.can_undo();
                b.icon(Cmd::Redo, glyph::REDO, "Rétablir (Ctrl+Y)").enabled = p.ink.can_redo();
            }
            Content::Video(_) => _ = b.label(Cmd::Trim, Some(glyph::TRIM), "Découper", false, "Découper la vidéo"),
        }
        b.shift((((self.back.w as f32 - b.end()) / 2.0) + 17.0 * s) as i32, 0);
        Some(b)
    }

    /// Barres de boutons, celles du dessus en dernier.
    fn bars(&self) -> Vec<Bar<Cmd>> {
        let (s, w) = (self.scale, self.back.w as f32);
        let bounds = self.back.bounds();
        if self.settings {
            let mut b = Bar::new(8.0 * s, 8.0 * s, s);
            b.icon(Cmd::Back, glyph::BACK, "Précédent");
            return vec![b];
        }
        let cropping = self.pic_ref().is_some_and(|p| p.crop.is_some());
        if cropping || self.player().is_some_and(|p| p.cut.is_some()) {
            let mut b = Bar::new(0.0, 8.0 * s, s);
            b.label(Cmd::Apply, Some(glyph::CHECK), "Appliquer", false, "Appliquer (Entrée)");
            b.label(Cmd::Dismiss, Some(glyph::CLOSE), "Annuler", false, "Annuler (Échap)");
            b.shift(((w - b.end()) / 2.0) as i32, 0);
            let mut out = vec![b];
            if cropping {
                let mut z = Bar::new(w - 60.0 * s, 8.0 * s, s);
                z.dropdown(Cmd::Zoom, glyph::ZOOM, "Zoom");
                out.push(z);
            }
            return out;
        }

        let mut left = Bar::new(16.0 * s, 8.0 * s, s);
        left.label(Cmd::New, Some(glyph::ADD), "Nouveau", false, "Nouvelle capture (Ctrl+N)").look = Look::Filled;
        // Même largeur que l'original, quelle que soit la police.
        left.btns[0].r.x1 = self.u(120.0);
        left.x = 136.0 * s;
        left.segments((Cmd::Photo, glyph::CAMERA, "Capture"), (Cmd::Video, glyph::VIDEO, "Enregistrer"), self.video_mode);
        left.dropdown(Cmd::Mode, SNIPS[self.snip.index()].1, "Zone de capture");
        let delay = left.dropdown(Cmd::Delay, Icon::Timer(self.delay), "Retarder la capture");
        delay.enabled = !self.video_mode;
        if matches!(self.content, Content::Empty) {
            left.sep();
            left.icon(Cmd::TextMode, Icon::TextScan, keys::tip("Extracteur de texte", Mode::Text));
            left.icon(Cmd::ImageMode, Icon::ImageScan, keys::tip("Détecteur d'image", Mode::Image));
        }

        let mut right = Bar::new(0.0, 8.0 * s, s);
        match &self.content {
            Content::Empty => {}
            Content::Picture(_) => {
                if self.wide() {
                    right.label(Cmd::Paint, Some(glyph::PAINT), "Éditer dans Paint", false, "Ouvrir l'image dans Paint");
                }
                right.icon(Cmd::Save, glyph::SAVE, "Enregistrer sous (Ctrl+S)");
                right.icon(Cmd::Copy, glyph::COPY, "Copier (Ctrl+C)");
                right.icon(Cmd::Share, glyph::SHARE, "Partager");
                right.sep();
            }
            Content::Video(_) => {
                right.icon(Cmd::Save, glyph::SAVE, "Enregistrer sous (Ctrl+S)");
                right.icon(Cmd::Copy, glyph::COPY, "Copier (Ctrl+C)");
                right.icon(Cmd::Share, glyph::SHARE, "Partager");
                right.sep();
            }
        }
        right.icon(Cmd::More, glyph::MORE, "Afficher plus");
        right.shift((w - 8.0 * s - right.end()) as i32, 0);
        left.merge(right);
        let mut out = vec![left];

        let tools_y = if self.wide() { 8.0 * s } else { self.back.h as f32 - 40.0 * s };
        out.extend(self.center_bar(tools_y));
        let canvas = self.canvas();
        let below = canvas.y0 as f32 + 16.0 * s;
        if let Some(p) = self.pic_ref() {
            let mid = w / 2.0;
            if p.text.is_some() {
                let mut b = Bar::new(0.0, below, s);
                let some = p.text.as_ref().is_some_and(|t| !t.words.is_empty());
                b.label(Cmd::CopyAll, Some(glyph::COPY), "Copier tout le texte", false, "").enabled = some;
                b.label(Cmd::CopyTable, Some(glyph::TABLE), "Copier en tant que table", false, "").enabled = some;
                b.sep();
                let redact = b.label(Cmd::Redact, Some(glyph::REDACT), "Suppression rapide", false, "Masquer les informations sensibles");
                redact.enabled = some;
                b.gap(-8.0);
                b.icon(Cmd::RedactMenu, glyph::CHEVRON, "Informations à masquer");
                b.float(mid, &bounds);
                out.push(b);
            } else if self.kit.shapes {
                let mut b = self.kit.shapes_bar(below, s);
                b.float(mid, &bounds);
                out.push(b);
            }
            let mut t = Bar::new(w - 50.0 * s, canvas.y1 as f32 - 50.0 * s, s);
            t.icon(Cmd::Touch, glyph::TOUCH, "Écriture tactile").on = settings::get().touch_ink;
            t.float(w - 34.0 * s, &canvas);
            out.push(t);
        }
        out
    }

    fn canvas(&self) -> R {
        let (w, h) = (self.back.w, self.back.h);
        let bottom = match &self.content {
            Content::Picture(p) if !self.wide() && p.crop.is_none() => 48.0,
            Content::Video(p) if !self.wide() && p.cut.is_none() => 104.0,
            Content::Video(_) => 56.0,
            _ => 0.0,
        };
        R::new(0, self.u(48.0), w, (h - self.u(bottom)).max(self.u(48.0) + 1))
    }
    /// Curseur de lecture : la piste, puis la ligne entière.
    fn timeline(&self) -> (R, R) {
        let c = self.canvas();
        let row = R::new(0, c.y1, c.x1, c.y1 + self.u(56.0));
        (R::new(row.x0 + self.u(130.0), row.y0 + self.u(12.0), row.x1 - self.u(90.0), row.y1 - self.u(12.0)), row)
    }
    fn play_button(&self) -> R {
        let (_, row) = self.timeline();
        R::xywh(self.u(16.0), row.y0 + self.u(12.0), self.u(32.0), self.u(32.0))
    }
    fn hit(&self, p: Pt) -> Option<Cmd> {
        if let Some(c) = self.bars().iter().rev().find_map(|b| b.hit(p)) {
            return Some(c);
        }
        if self.settings && p.1 >= self.u(48.0) {
            return self.row_layout().0.iter().find(|r| r.3.is_some_and(|b| b.contains(p))).map(|r| Cmd::Row(r.0));
        }
        if self.player().is_some() && self.play_button().contains(p) && !self.settings {
            return Some(Cmd::Play);
        }
        None
    }
    fn over_bar(&self, p: Pt) -> bool {
        p.1 < self.u(48.0) || self.bars().iter().any(|b| b.panel.is_some_and(|r| r.contains(p)))
    }
    fn button(&self, c: Cmd) -> Option<R> {
        if let Cmd::Row(i) = c {
            return self.row_layout().0.iter().find(|r| r.0 == i).and_then(|r| r.3);
        }
        self.bars().iter().rev().find_map(|b| b.find(c).map(|b| b.r))
    }

    fn map(&self) -> Option<Map> {
        let p = self.pic_ref()?;
        let (view, c) = (if p.crop.is_some() { p.ink.base.bounds() } else { p.ink.view() }, self.canvas());
        // Marge autour de l'image ajustée.
        let m = 2.0 * 16.0 * self.scale;
        let (cw, ch) = (c.w() as f32, c.h() as f32);
        let fit = ((cw - m) / view.w() as f32).min((ch - m) / view.h() as f32).clamp(0.02, 1.0);
        let z = p.zoom.unwrap_or(fit);
        let (w, h) = (view.w() as f32 * z, view.h() as f32 * z);
        let place = |size: f32, room: f32, pan: f32| {
            let over = ((size - room) / 2.0 + m / 2.0).max(0.0);
            (room - size) / 2.0 + if size > room { pan.clamp(-over, over) } else { 0.0 }
        };
        let (x, y) = (c.x0 as f32 + place(w, cw, p.pan.0), c.y0 as f32 + place(h, ch, p.pan.1));
        Some(Map { view, x: x.round(), y: y.round(), z })
    }
    /// Change le zoom en gardant le point `at` sous le curseur.
    fn zoom_to(&mut self, z: f32, at: Pt) {
        let (Some(old), c) = (self.map(), self.canvas()) else { return };
        let z = z.clamp(0.1, 8.0);
        let pan = |at: i32, o: f32, size: i32, c0: i32, c1: i32| {
            let point = (at as f32 - o) / old.z;
            at as f32 - point * z + size as f32 * z / 2.0 - (c0 + c1) as f32 / 2.0
        };
        let to = (pan(at.0, old.x, old.view.w(), c.x0, c.x1), pan(at.1, old.y, old.view.h(), c.y0, c.y1));
        if let Some(p) = self.pic() {
            (p.zoom, p.pan) = (Some(z), to);
        }
    }
    fn pan(&mut self, dx: f32, dy: f32) {
        // On repart de la position réelle, déjà bornée.
        let (Some(m), c) = (self.map(), self.canvas()) else { return };
        let real = |o: f32, size: i32, c0: i32, c1: i32| o + size as f32 * m.z / 2.0 - (c0 + c1) as f32 / 2.0;
        let at = (real(m.x, m.view.w(), c.x0, c.x1) + dx, real(m.y, m.view.h(), c.y0, c.y1) + dy);
        if let Some(p) = self.pic() {
            p.pan = at;
        }
    }

    // ---- Souris et clavier ----

    /// Renvoie une commande à exécuter hors de l'état.
    fn mouse_down(&mut self, p: Pt, touch: bool) -> Option<Cmd> {
        self.mouse = p;
        if let Some(c) = self.hit(p) {
            return self.run(c);
        }
        if self.settings || self.over_bar(p) {
            return None;
        }
        if let Content::Video(v) = &self.content {
            let (track, _) = self.timeline();
            if track.inflate(self.u(10.0)).contains(p) {
                self.drag = match v.cut {
                    None => Drag::Seek,
                    Some((a, b)) => {
                        let (xa, xb) = (self.time_x(a), self.time_x(b));
                        if (p.0 - xa).abs() <= (p.0 - xb).abs() { Drag::CutStart } else { Drag::CutEnd }
                    }
                };
                self.scrub(p.0);
            } else if self.canvas().contains(p) {
                v.toggle();
            }
            return None;
        }
        let m = self.map().filter(|_| self.canvas().contains(p))?;
        let (q, reach) = (m.to_image(p), 6.0 * self.scale / m.z);
        let (tol, style, tool) = ((10.0 * self.scale) as i32, self.kit.style, self.kit.tool);
        let touch_ink = settings::get().touch_ink;
        let pic = self.pic()?;
        self.drag = if let Some(crop) = pic.crop {
            edges_at(m.rect(crop), p, tol).map_or(Drag::Pan(p), |e| Drag::Crop(e, q))
        } else if let Some(t) = &mut pic.text {
            if t.press(q) { Drag::Text } else { Drag::None }
        } else if touch && !touch_ink {
            Drag::Pan(p)
        } else if m.view.contains(q) && pic.ink.press(q, tool, &style, reach) {
            Drag::Ink
        } else {
            Drag::Pan(p)
        };
        None
    }

    /// Renvoie `true` si l'affichage doit être rafraîchi.
    fn mouse_move(&mut self, p: Pt, shift: bool) -> bool {
        self.mouse = p;
        let m = self.map();
        match (self.drag, m) {
            (Drag::Ink, Some(m)) => {
                let reach = 6.0 * self.scale / m.z;
                self.pic().unwrap().ink.drag(m.to_image(p), shift, reach);
            }
            (Drag::Text, Some(m)) => {
                if let Some(t) = self.pic().and_then(|p| p.text.as_mut()) {
                    t.drag(m.to_image(p));
                }
            }
            (Drag::Crop(e, last), Some(m)) => {
                let (q, pic) = (m.to_image(p), self.pic().unwrap());
                let old = pic.crop.unwrap_or_default();
                let n = move_edges(old, e, (q.0 - last.0, q.1 - last.1), &m.view);
                pic.crop = Some(n);
                let went = |a0: i32, a1: i32, b0: i32, b1: i32| if a0 != b0 { b0 - a0 } else { b1 - a1 };
                let last = (last.0 + went(old.x0, old.x1, n.x0, n.x1), last.1 + went(old.y0, old.y1, n.y0, n.y1));
                self.drag = Drag::Crop(e, last);
            }
            (Drag::Pan(last), Some(_)) => {
                self.pan((p.0 - last.0) as f32, (p.1 - last.1) as f32);
                self.drag = Drag::Pan(p);
            }
            (Drag::Seek | Drag::CutStart | Drag::CutEnd, _) => self.scrub(p.0),
            _ => {
                let hover = self.hit(p);
                return std::mem::replace(&mut self.hover, hover) != hover;
            }
        }
        true
    }
    fn mouse_up(&mut self) {
        if std::mem::replace(&mut self.drag, Drag::None) == Drag::Ink
            && let Some(p) = self.pic()
        {
            p.ink.release();
        }
    }
    fn wheel(&mut self, delta: f32, ctrl: bool, shift: bool) {
        if self.settings {
            self.scroll = (self.scroll - (delta * self.scale * 0.6) as i32).clamp(0, self.max_scroll());
        } else if ctrl {
            if let Some(m) = self.map() {
                self.zoom_to(m.z * 1.2f32.powf(delta / 120.0), self.mouse);
            }
        } else {
            let d = delta * self.scale * 0.6;
            if shift { self.pan(d, 0.0) } else { self.pan(0.0, d) }
        }
    }

    fn time_x(&self, ms: i64) -> i32 {
        let (t, _) = self.timeline();
        let len = self.player().map_or(1, |p| p.info.ms.max(1));
        t.x0 + (t.w() as i64 * ms / len) as i32
    }
    fn scrub(&mut self, x: i32) {
        let (t, _) = self.timeline();
        let drag = self.drag;
        let Content::Video(v) = &mut self.content else { return };
        let ms = v.info.ms * (x - t.x0).clamp(0, t.w()) as i64 / t.w().max(1) as i64;
        if let Some((a, b)) = &mut v.cut {
            const MIN: i64 = 200;
            if drag == Drag::CutStart { *a = ms.min(*b - MIN).max(0) } else { *b = ms.max(*a + MIN) }
        }
        v.seek(ms);
    }

    /// Traite les commandes simples ; les autres sont renvoyées à la fenêtre.
    fn run(&mut self, c: Cmd) -> Option<Cmd> {
        match c {
            Cmd::Photo => self.video_mode = false,
            Cmd::Video => (self.video_mode, self.snip) = (true, self.snip.for_video()),
            Cmd::Back => {
                self.settings = false;
                self.scroll = 0;
            }
            Cmd::Settings => self.settings = true,
            Cmd::Undo => self.pic().into_iter().for_each(|p| p.ink.step(true)),
            Cmd::Redo => self.pic().into_iter().for_each(|p| p.ink.step(false)),
            Cmd::Crop => {
                self.kit.tool = None;
                if let Some(p) = self.pic() {
                    p.ink.selected = None;
                    p.text = None;
                    p.zoom = None;
                    p.crop = Some(p.ink.view());
                }
            }
            Cmd::Trim => {
                if let Content::Video(v) = &mut self.content {
                    v.pause();
                    v.cut = Some((0, v.info.ms));
                }
            }
            Cmd::Dismiss => {
                self.pic().into_iter().for_each(|p| p.crop = None);
                if let Content::Video(v) = &mut self.content {
                    v.cut = None;
                }
            }
            Cmd::Apply if self.pic_ref().is_some() => {
                let p = self.pic()?;
                if let Some(r) = p.crop.take() {
                    p.ink.crop(r);
                }
            }
            Cmd::Play => self.player().into_iter().for_each(Player::toggle),
            Cmd::Scan => {
                self.kit.tool = None;
                self.kit.shapes = false;
                let p = self.pic()?;
                p.ink.selected = None;
                if p.text.take().is_none() {
                    let read = Text::read(&p.ink.comp, p.ink.view());
                    p.text = Some(read.clone().unwrap_or_default());
                    match read {
                        Err(e) => self.status = Some(format!("Lecture impossible : {e}")),
                        Ok(t) if t.words.is_empty() => self.status = Some("Aucun texte trouvé".into()),
                        _ => {}
                    }
                    return Some(Cmd::Scan);
                }
            }
            Cmd::Redact => {
                let set = settings::get();
                let p = self.pic()?;
                let t = p.text.as_ref()?;
                let zones = match t.selected() {
                    Some(r) => t.words[r].iter().map(|w| w.r.inflate(2)).collect(),
                    None => t.sensitive(set.redact_mails, set.redact_phones),
                };
                if zones.is_empty() {
                    self.status = Some("Aucune information à masquer".into());
                    return Some(Cmd::Redact);
                }
                p.ink.add(zones.into_iter().map(|r| Shape::boxed(Tool::Redact, r, 0xFF000000, "")).collect(), false);
            }
            Cmd::Touch => settings::change(|s| s.touch_ink = !s.touch_ink),
            Cmd::Tool(_) | Cmd::Shapes => {
                if let Some(p) = self.pic() {
                    p.text = None;
                    p.ink.selected = None;
                }
                if self.kit.click(c) {
                    return Some(c);
                }
            }
            c => return Some(c),
        }
        None
    }

    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> Option<Cmd> {
        let editing = self.pic_ref().is_some_and(|p| p.crop.is_some()) || self.player().is_some_and(|p| p.cut.is_some());
        let picture = self.pic_ref().is_some() && !self.settings;
        let center = {
            let c = self.canvas();
            ((c.x0 + c.x1) / 2, (c.y0 + c.y1) / 2)
        };
        let c = match (k, ctrl) {
            (VK_ESCAPE, _) if self.settings => Cmd::Back,
            _ if self.settings => return None,
            (VK_N, true) => Cmd::New,
            (VK_O, true) => Cmd::Open,
            (VK_RETURN, _) if editing => Cmd::Apply,
            (VK_ESCAPE, _) if editing => Cmd::Dismiss,
            _ if editing => return None,
            (VK_S, true) if !matches!(self.content, Content::Empty) => Cmd::Save,
            (VK_C, true) if !matches!(self.content, Content::Empty) => Cmd::Copy,
            (VK_SPACE, _) if self.player().is_some() => Cmd::Play,
            _ if !picture => return None,
            (VK_Z, true) => Cmd::Undo,
            (VK_Y, true) => Cmd::Redo,
            (VK_P, true) => Cmd::Print,
            (VK_A, true) => {
                self.pic()?.text.iter_mut().for_each(Text::select_all);
                return None;
            }
            (VK_OEM_PLUS | VK_ADD, true) => {
                self.zoom_to(self.map()?.z * 1.25, center);
                return None;
            }
            (VK_OEM_MINUS | VK_SUBTRACT, true) => {
                self.zoom_to(self.map()?.z / 1.25, center);
                return None;
            }
            (VK_0 | VK_NUMPAD0, true) => {
                self.pic()?.zoom = None;
                return None;
            }
            (VK_DELETE | VK_BACK, _) => {
                self.pic()?.ink.delete_selected();
                return None;
            }
            (VK_ESCAPE, _) => {
                self.kit.tool = None;
                let p = self.pic()?;
                (p.text, p.ink.selected) = (None, None);
                return None;
            }
            _ => return None,
        };
        self.run(c)
    }

    fn cursor(&self) -> PCWSTR {
        if self.hover.is_some() || self.settings || self.drag == Drag::None && self.over_bar(self.mouse) {
            return IDC_ARROW;
        }
        let Some((m, p)) = self.map().zip(self.pic_ref()) else { return IDC_ARROW };
        if let Some(crop) = p.crop {
            let edges = match self.drag {
                Drag::Crop(e, _) => Some(e),
                _ => edges_at(m.rect(crop), self.mouse, (10.0 * self.scale) as i32),
            };
            return edges.map_or(IDC_ARROW, edge_cursor);
        }
        let q = m.to_image(self.mouse);
        if !self.canvas().contains(self.mouse) || !m.view.contains(q) {
            return IDC_ARROW;
        }
        if let Some(t) = &p.text {
            return if t.word_at(q).is_some() { IDC_IBEAM } else { IDC_ARROW };
        }
        let near = 8.0 * self.scale / m.z;
        if let Some(s) = p.ink.selected_shape() {
            if let Some(i) = s.handles().iter().position(|h| ((h.0 - q.0) as f32).hypot((h.1 - q.1) as f32) <= near) {
                return if s.handles().len() == 2 { IDC_CROSS } else { edge_cursor([3, 2, 6, 4, 12, 8, 9, 1][i]) };
            }
            if s.hit(q, near) {
                return IDC_SIZEALL;
            }
        }
        if self.kit.tool.is_some() { IDC_CROSS } else { IDC_ARROW }
    }

    // ---- Dessin ----

    pub fn paint(&self) -> &Dib {
        let (d, t, s) = (&self.back, &self.theme, self.scale);
        let g = Gfx::new(d.dc);
        let canvas = self.canvas();
        if self.settings {
            g.fill(d.bounds(), t.bar);
            self.draw_settings(&g);
            g.fill(R::new(0, 0, d.w, self.u(48.0)), t.bar);
            let h = g.measure("Paramètres", Font::Semi, 20.0 * s).1;
            g.text("Paramètres", 52.0 * s, 24.0 * s - h / 2.0, Font::Semi, 20.0 * s, t.ink);
        } else {
            let editing = self.pic_ref().is_some_and(|p| p.crop.is_some());
            let back = if editing && t.dark { 0xFF141414 } else { t.bg };
            g.fill(d.bounds(), t.bar);
            g.fill(canvas, back);
            match &self.content {
                Content::Empty => self.draw_hint(&g),
                Content::Picture(p) => {
                    g.flush();
                    self.draw_picture(&g, p, canvas);
                    // L'image zoomée peut déborder sur les barres.
                    g.fill(R::new(0, 0, d.w, canvas.y0), t.bar);
                    g.fill(R::new(0, canvas.y1, d.w, d.h), t.bar);
                }
                Content::Video(v) => self.draw_player(&g, v),
            }
        }
        let bars = self.bars();
        for b in &bars {
            b.draw(&g, t, self.hover);
        }
        if self.drag == Drag::None {
            for b in &bars {
                b.tip(&g, t, self.hover, &d.bounds());
            }
        }
        if let Some(text) = &self.status {
            let w = g.measure(text, Font::Ui, TEXT * s).0 as i32 + self.u(32.0);
            let r = R::xywh((d.w - w) / 2, d.h - self.u(110.0), w, self.u(38.0));
            g.round(r, 8.0 * s, t.popup);
            g.round_line(r, 8.0 * s, t.line);
            g.text_centered(text, d.w as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0, Font::Ui, TEXT * s, t.ink);
        }
        g.flush();
        d
    }

    fn draw_hint(&self, g: &Gfx) {
        let (s, t, c) = (self.scale, &self.theme, self.canvas());
        let (mode, what) = if self.video_mode { (Mode::Record, "un enregistrement") } else { (Mode::Region, "une capture") };
        let (combo, end) = (keys::hint(mode), format!(" pour démarrer {what}"));
        let mut parts = vec![(if combo.is_empty() { "Cliquez sur « Nouveau »" } else { "Appuyez sur " }, Font::Ui)];
        for (i, key) in combo.split(" + ").filter(|k| !k.is_empty()).enumerate() {
            if i > 0 {
                parts.push((" + ", Font::Ui));
            }
            parts.push((if key == "Win" { "⊞" } else { key }, Font::Semi));
        }
        parts.push((end.as_str(), Font::Ui));
        let logo = 14.0 * s;
        let width = |p: &(&str, Font)| if p.0 == "⊞" { logo } else { g.measure(p.0, p.1, TEXT * s).0 };
        let mut x = (c.w() as f32 - parts.iter().map(width).sum::<f32>()) / 2.0;
        let cy = (c.y0 + c.y1) as f32 / 2.0;
        let h = g.measure("A", Font::Ui, TEXT * s).1;
        for p in &parts {
            if p.0 == "⊞" {
                // Touche Windows : quatre carreaux.
                let d = 6.0 * s;
                for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let (a, b) = (x + i * (d + s), cy - d - s / 2.0 + j * (d + s));
                    g.fill_poly(&[(a, b), (a + d, b), (a + d, b + d), (a, b + d)], t.ink);
                }
            } else {
                g.text(p.0, x, cy - h / 2.0, p.1, TEXT * s, t.ink);
            }
            x += width(p);
        }
    }

    fn draw_picture(&self, g: &Gfx, p: &Picture, canvas: R) {
        let (Some(m), s) = (self.map(), self.scale) else { return };
        let to = m.rect(m.view);
        unsafe {
            let dc = self.back.dc;
            IntersectClipRect(dc, canvas.x0, canvas.y0, canvas.x1, canvas.y1);
            let v = m.view;
            if m.z == 1.0 {
                let _ = BitBlt(dc, to.x0, to.y0, v.w(), v.h(), Some(p.ink.comp.dc), v.x0, v.y0, SRCCOPY);
            } else {
                SetStretchBltMode(dc, if m.z < 1.0 { HALFTONE } else { COLORONCOLOR });
                let _ = StretchBlt(dc, to.x0, to.y0, to.w(), to.h(), Some(p.ink.comp.dc), v.x0, v.y0, v.w(), v.h(), SRCCOPY);
            }
            SelectClipRgn(dc, None);
        }
        g.clip(canvas);
        if let Some(crop) = p.crop {
            let r = m.rect(crop);
            g.fill_around(to, &[r], 0.1, 0xA0000000);
            draw_brackets(g, r, s, false);
        } else if let Some(t) = &p.text {
            t.draw(g, s, Some((to, 0x80000000)), |r| m.rect(r));
        } else if let Some(sel) = p.ink.selected_shape() {
            draw_selection(g, sel, s, |p| m.to_client(p));
        }
        g.clip(self.back.bounds());
    }

    fn draw_player(&self, g: &Gfx, v: &Player) {
        let (s, t, (track, row)) = (self.scale, &self.theme, self.timeline());
        let b = self.play_button();
        if self.hover == Some(Cmd::Play) {
            g.round(b, 4.0 * s, t.hover);
        }
        let cy = (row.y0 + row.y1) as f32 / 2.0;
        draw_icon(g, if v.playing() { glyph::PAUSE } else { glyph::PLAY }, (b.x0 + b.x1) as f32 / 2.0, cy, s, t.ink);
        let now = v.position();
        g.text_centered(&clock(now as u64), 88.0 * s, cy, Font::Ui, 13.0 * s, t.ink);
        g.text_centered(&clock(v.info.ms as u64), row.x1 as f32 - 46.0 * s, cy, Font::Ui, 13.0 * s, t.soft);
        let line = |a: i32, b: i32, c: u32| g.lines(&[(a as f32, cy), (b.max(a) as f32, cy)], c, 4.0 * s);
        line(track.x0, track.x1, t.faint);
        let x = self.time_x(now);
        if let Some((a, b)) = v.cut {
            let (xa, xb) = (self.time_x(a), self.time_x(b));
            g.fill(R::new(xa, track.y0, xb, track.y1), t.accent & 0xFFFFFF | 0x60000000);
            for x in [xa, xb] {
                let h = self.u(4.0);
                g.round(R::new(x - h, track.y0 - h, x + h, track.y1 + h), 3.0 * s, t.ink);
            }
            g.fill(R::new(x, track.y0, x + self.u(2.0), track.y1), t.ink);
        } else {
            line(track.x0, x, t.accent);
            g.disc(x as f32, cy, 9.0 * s, t.button);
            g.disc(x as f32, cy, 6.0 * s, t.accent);
        }
    }

    /// Lignes de la page : numéro, cadre, cadre du bouton. Et la hauteur totale.
    #[allow(clippy::type_complexity)]
    fn row_layout(&self) -> (Vec<(usize, Row, R, Option<R>)>, i32) {
        let w = self.back.w.min(self.u(1064.0));
        let (x0, x1) = ((self.back.w - w) / 2 + self.u(24.0), (self.back.w + w) / 2 - self.u(24.0));
        let mut y = self.u(56.0) - self.scroll;
        let mut out = vec![];
        for (i, row) in rows().into_iter().enumerate() {
            let h = self.u(match &row {
                Row::Title(_) => 52.0,
                Row::Extra(a, ..) if a.is_empty() => 48.0,
                Row::Extra(..) => 56.0,
                Row::Note(_) => 44.0,
                _ => 68.0,
            });
            // Les lignes rattachées touchent la carte du dessus.
            if !matches!(row, Row::Extra(..) | Row::Title(_)) {
                y += self.u(4.0);
            }
            let r = R::new(x0, y, x1, y + h);
            let cy = (r.y0 + r.y1) / 2;
            let button = match &row {
                Row::Toggle(..) => Some(R::xywh(r.x1 - self.u(56.0), cy - self.u(10.0), self.u(40.0), self.u(20.0))),
                Row::Button(.., label, _) | Row::Extra(.., label, _) => {
                    let bw = ((text_width(label, Font::Ui, TEXT) + 26.0) * self.scale) as i32;
                    Some(R::xywh(r.x1 - self.u(16.0) - bw, cy - self.u(16.0), bw, self.u(32.0)))
                }
                _ => None,
            };
            out.push((i, row, r, button));
            y += h;
        }
        (out, y + self.scroll + self.u(24.0))
    }
    fn max_scroll(&self) -> i32 {
        (self.row_layout().1 - self.back.h).max(0)
    }

    fn draw_settings(&self, g: &Gfx) {
        let (s, t, set) = (self.scale, &self.theme, settings::get());
        for (i, row, r, button) in self.row_layout().0 {
            if r.y1 < 0 || r.y0 > self.back.h {
                continue;
            }
            let cy = (r.y0 + r.y1) as f32 / 2.0;
            let hover = self.hover == Some(Cmd::Row(i));
            let limit = button.map_or(r.x1, |b| b.x0) as f32 - 70.0 * s;
            let texts = |x: f32, title: &str, sub: &str| {
                let h = g.measure("A", Font::Ui, TEXT * s).1;
                let top = if sub.is_empty() { cy - h / 2.0 } else { cy - h };
                g.clip(R::new(r.x0, r.y0, limit.max(r.x0 as f32) as i32, r.y1));
                g.text(title, x, top, Font::Ui, TEXT * s, t.ink);
                g.text(sub, x, cy + s, Font::Ui, 12.0 * s, t.soft);
                g.clip(self.back.bounds());
            };
            let icon = |icon: Icon| draw_icon(g, icon, r.x0 as f32 + 28.0 * s, cy, s, t.ink);
            match &row {
                Row::Title(text) => g.text(text, r.x0 as f32, r.y1 as f32 - 28.0 * s, Font::Semi, TEXT * s, t.ink),
                Row::Note(text) => g.text(text, r.x0 as f32, cy - 8.0 * s, Font::Ui, 12.0 * s, t.soft),
                Row::Extra(title, sub, ..) => {
                    g.fill(r, t.sub);
                    texts(r.x0 as f32 + 56.0 * s, title, sub);
                }
                Row::Toggle(i, title, sub, o) => {
                    g.round(r, 4.0 * s, t.card);
                    g.round_line(r, 4.0 * s, t.line);
                    icon(*i);
                    texts(r.x0 as f32 + 56.0 * s, title, sub);
                    let (on, b) = (option(&set, *o), button.unwrap());
                    let label = if on { "Activé" } else { "Désactivé" };
                    let (w, h) = g.measure(label, Font::Ui, TEXT * s);
                    g.text(label, b.x0 as f32 - 12.0 * s - w, cy - h / 2.0, Font::Ui, TEXT * s, t.ink);
                    let k = 10.0 * s;
                    if on {
                        g.round(b, k, if hover { shade(t.accent, t.dark) } else { t.accent });
                        g.disc(b.x1 as f32 - k, cy, 6.5 * s, t.on_accent());
                    } else {
                        g.round(b, k, if hover { t.hover } else { t.card });
                        g.round_line(b, k, t.soft);
                        g.disc(b.x0 as f32 + k, cy, 6.0 * s, t.soft);
                    }
                }
                Row::Button(i, title, sub, ..) => {
                    g.round(r, 4.0 * s, t.card);
                    g.round_line(r, 4.0 * s, t.line);
                    icon(*i);
                    texts(r.x0 as f32 + 56.0 * s, title, sub);
                }
            }
            if let (Row::Button(.., label, _) | Row::Extra(.., label, _), Some(b)) = (&row, button) {
                g.round(b, 4.0 * s, if hover { t.hover } else { t.button });
                g.round_line(b, 4.0 * s, t.line);
                g.text_centered(label, (b.x0 + b.x1) as f32 / 2.0, cy, Font::Ui, TEXT * s, t.ink);
            }
        }
    }
}

// ---- Fenêtre ----

const CLASS: PCWSTR = w!("RustSnapEditor");
const TIMER_STATUS: usize = 1;
const TIMER_COPY: usize = 2;
const TIMER_PLAY: usize = 3;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Fin d'un découpage (wParam 0) ou d'un export GIF (wParam 1).
const WM_JOB: u32 = WM_APP + 21;
static OPEN: Mutex<Vec<isize>> = Mutex::new(vec![]);

pub fn any_open() -> bool {
    !OPEN.lock().unwrap().is_empty()
}

pub fn round_corners(hwnd: HWND) {
    let corner = DWMWCP_ROUND;
    let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), 4) };
}

fn style_frame(hwnd: HWND, dark: bool) {
    let on = dark as u32;
    let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4) };
}

/// Applique un changement de thème à toutes les fenêtres.
pub fn refresh_theme() {
    let theme = Theme::current();
    for h in OPEN.lock().unwrap().clone() {
        let hwnd = HWND(h as *mut _);
        if with(hwnd, |e| std::mem::replace(&mut e.theme, theme) != theme) == Some(true) {
            style_frame(hwnd, theme.dark);
            redraw(hwnd);
        }
    }
}

/// Accès à l'état. Ne jamais appeler de fonction Win32 envoyant des messages dans `f`.
fn with<T>(hwnd: HWND, f: impl FnOnce(&mut Editor) -> T) -> Option<T> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Editor).as_mut().map(f) }
}

fn redraw(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn monitor_info(hwnd: HWND) -> R {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) };
    info.rcWork.into()
}

/// Ouvre une fenêtre vide, encore invisible.
fn create() -> Result<HWND> {
    unsafe {
        let icon = |size: i32| {
            LoadImageW(Some(crate::hinstance()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        };
        let small = |s: f32| icon((16.0 * s) as i32);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: crate::hinstance(),
            hIcon: icon((32.0 * crate::capture::current_monitor().scale) as i32),
            hIconSm: small(crate::capture::current_monitor().scale),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let mon = crate::capture::current_monitor();
        let (s, area) = (mon.scale, mon.rect);
        let (w, h) = ((516.0 * s) as i32, (240.0 * s) as i32);
        let (x, y) = (area.x0 + (area.w() - w) / 2, area.y0 + (area.h() - h) / 3);
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let inst = Some(crate::hinstance());
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("RustSnap"), style, x, y, w, h, None, None, inst, None)?;
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        match Editor::new((client.right, client.bottom), GetDpiForWindow(hwnd) as f32 / 96.0) {
            Ok(e) => {
                style_frame(hwnd, e.theme.dark);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(e)) as isize)
            }
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };
        OPEN.lock().unwrap().push(hwnd.0 as isize);
        Ok(hwnd)
    }
}

fn present(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
    }
    crate::to_front(hwnd);
}

/// Fenêtre à réutiliser, sauf si l'utilisateur préfère une fenêtre par capture.
fn target() -> Result<HWND> {
    let first = OPEN.lock().unwrap().last().copied();
    match first {
        Some(h) if !settings::get().multi_window => {
            let hwnd = HWND(h as *mut _);
            // L'utilisateur garde sa capture modifiée : la nouvelle va dans une autre fenêtre.
            if may_discard(hwnd) { Ok(hwnd) } else { create() }
        }
        _ => create(),
    }
}

pub fn open_image(img: &Image) -> Result<HWND> {
    let hwnd = target()?;
    show_image(hwnd, img)?;
    present(hwnd);
    Ok(hwnd)
}

pub fn open_video(path: &Path, saved: bool) -> std::result::Result<(), String> {
    let hwnd = target().map_err(|e| e.message())?;
    let res = show_video(hwnd, path, !saved);
    present(hwnd);
    res
}

/// Ramène une fenêtre existante, ou en ouvre une vide.
pub fn open_or_focus() -> Result<HWND> {
    let first = OPEN.lock().unwrap().last().copied();
    let hwnd = first.map_or_else(create, |h| Ok(HWND(h as *mut _)))?;
    present(hwnd);
    Ok(hwnd)
}

pub fn open_settings() -> Result<()> {
    let hwnd = open_or_focus()?;
    execute(hwnd, Cmd::Settings);
    Ok(())
}

/// Partage une capture depuis une fenêtre qui l'affiche.
pub fn share_image(img: &Image) -> Result<()> {
    let hwnd = open_image(img)?;
    execute(hwnd, Cmd::Share);
    Ok(())
}

/// Agrandit la fenêtre pour qu'une image de cette taille y tienne.
fn grow(hwnd: HWND, w: i32, h: i32, s: f32) {
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            return;
        }
        let work = monitor_info(hwnd);
        let (mut win, mut client) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(hwnd, &mut win);
        let _ = GetClientRect(hwnd, &mut client);
        let win: R = win.into();
        let (fw, fh) = (win.w() - client.right, win.h() - client.bottom);
        let w = (w + (40.0 * s) as i32).max((1168.0 * s) as i32) + fw;
        let h = (h + (88.0 * s) as i32).max((751.0 * s) as i32) + fh;
        let w = w.max(win.w()).min(work.w() * 9 / 10);
        let h = h.max(win.h()).min(work.h() * 9 / 10);
        let r = R::xywh((win.x0 + win.x1 - w) / 2, (win.y0 + win.y1 - h) / 2, w, h).shifted_into(&work);
        let _ = SetWindowPos(hwnd, None, r.x0, r.y0, r.w(), r.h(), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Remplace le contenu ; l'ancien lecteur vidéo se ferme hors de l'emprunt.
fn replace(hwnd: HWND, new: Content) {
    let old = with(hwnd, |e| {
        e.settings = false;
        e.drag = Drag::None;
        e.kit.tool = None;
        std::mem::replace(&mut e.content, new)
    });
    drop(old);
}

/// Place une capture dans la fenêtre et agrandit celle-ci si besoin.
pub fn show_image(hwnd: HWND, img: &Image) -> Result<()> {
    replace(hwnd, Content::Empty);
    let Some(res) = with(hwnd, |e| e.set_image(img).map(|_| e.scale)) else { return Ok(()) };
    grow(hwnd, img.w, img.h, res?);
    redraw(hwnd);
    Ok(())
}

fn show_video(hwnd: HWND, path: &Path, unsaved: bool) -> std::result::Result<(), String> {
    replace(hwnd, Content::Empty);
    let mut player = Player::open(hwnd, path)?;
    player.unsaved = unsaved;
    let (w, h) = (player.info.w, player.info.h);
    replace(hwnd, Content::Video(Box::new(player)));
    let s = with(hwnd, |e| {
        e.video_mode = true;
        e.snip = e.snip.for_video();
        e.scale
    });
    grow(hwnd, w, h + 56, s.unwrap_or(1.0));
    unsafe { SetTimer(Some(hwnd), TIMER_PLAY, 100, None) };
    place_video(hwnd);
    redraw(hwnd);
    Ok(())
}

/// Aligne la vidéo sur la zone centrale, ou la masque derrière les paramètres.
fn place_video(hwnd: HWND) {
    let at = with(hwnd, |e| {
        let (c, v) = (e.canvas(), e.player()?);
        let m = 16 * 2;
        let z = ((c.w() - m) as f32 / v.info.w as f32).min((c.h() - m) as f32 / v.info.h as f32).clamp(0.02, 1.0);
        let (w, h) = ((v.info.w as f32 * z) as i32, (v.info.h as f32 * z) as i32);
        let r = R::xywh((c.x0 + c.x1 - w) / 2, (c.y0 + c.y1 - h) / 2, w, h);
        Some((r, !e.settings, v as *const Player))
    });
    if let Some(Some((r, visible, player))) = at {
        // Même thread : le lecteur reste en place pendant ces appels, qui n'envoient rien à cette fenêtre.
        let player = unsafe { &*player };
        player.show(visible);
        player.place(r);
    }
}

/// Une fenêtre montre une capture ou une vidéo.
pub fn any_content() -> bool {
    let all = OPEN.lock().unwrap().clone();
    all.iter().any(|h| with(HWND(*h as *mut _), |e| !matches!(e.content, Content::Empty)) == Some(true))
}
/// Une fenêtre a un contenu ou se trouve au premier plan.
pub fn in_use() -> bool {
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    any_content() || OPEN.lock().unwrap().contains(&front)
}
/// Affiche un message dans la dernière fenêtre ; `false` s'il n'y en a pas.
pub fn tell(text: &str) -> bool {
    let last = OPEN.lock().unwrap().last().copied();
    last.map(|h| status(HWND(h as *mut _), text)).is_some()
}

/// Ferme toutes les fenêtres. `false` si l'utilisateur a préféré garder ses modifications.
pub fn close_all() -> bool {
    let all = OPEN.lock().unwrap().clone();
    for h in all {
        unsafe { SendMessageW(HWND(h as *mut _), WM_CLOSE, None, None) };
    }
    !any_open()
}

fn status(hwnd: HWND, text: &str) {
    with(hwnd, |e| e.status = Some(text.into()));
    unsafe { SetTimer(Some(hwnd), TIMER_STATUS, 3500, None) };
    redraw(hwnd);
}

fn check<T>(hwnd: HWND, what: &str, r: std::result::Result<T, String>) -> Option<T> {
    r.inspect_err(|e| _ = crate::message(Some(hwnd), &format!("{what} : {e}"), MB_ICONERROR)).ok()
}

fn mark_saved(hwnd: HWND) {
    with(hwnd, |e| match &mut e.content {
        Content::Picture(p) => p.ink.unsaved = false,
        Content::Video(v) => v.unsaved = false,
        Content::Empty => {}
    });
}

fn video_path(hwnd: HWND) -> Option<PathBuf> {
    with(hwnd, |e| e.player().map(|v| v.path.clone())).flatten()
}

fn save(hwnd: HWND) -> bool {
    let res = if let Some(src) = video_path(hwnd) {
        let Some(path) = output::ask_path(hwnd, Ask::Video) else { return false };
        // Enregistrer par-dessus le fichier affiché ne change rien.
        if path == src { Ok(()) } else { std::fs::copy(&src, &path).map(|_| ()).map_err(|e| e.to_string()) }
    } else {
        let Some(img) = with(hwnd, |e| e.flatten()).flatten() else { return false };
        let Some(path) = output::ask_path(hwnd, Ask::Image) else { return false };
        output::write_image(&path, &img)
    };
    let ok = check(hwnd, "Enregistrement impossible", res).is_some();
    if ok {
        mark_saved(hwnd);
        status(hwnd, "Fichier enregistré");
    }
    ok
}

fn copy_picture(hwnd: HWND) -> std::result::Result<(), String> {
    let Some(img) = with(hwnd, |e| {
        let img = e.flatten();
        if let Some(p) = e.pic() {
            p.copied = p.ink.revision;
        }
        img
    })
    .flatten() else {
        return Ok(());
    };
    let png = output::encode_png(&img).map_err(|e| e.to_string())?;
    output::copy(hwnd, &img, &png).map_err(|e| e.message())
}

fn copy(hwnd: HWND) {
    let words = with(hwnd, |e| {
        let t = e.pic()?.text.as_ref()?;
        t.selected().map(|_| t.text(settings::get().text_join_lines))
    });
    if let Some(Some(text)) = words {
        return copied(hwnd, output::copy_text(hwnd, &text).map_err(|e| e.message()), "Texte copié");
    }
    if let Some(path) = video_path(hwnd) {
        return copied(hwnd, output::copy_file(hwnd, &path).map_err(|e| e.message()), "Vidéo copiée");
    }
    copied(hwnd, copy_picture(hwnd), "Image copiée");
}
fn copied(hwnd: HWND, r: std::result::Result<(), String>, text: &str) {
    if check(hwnd, "Copie impossible", r).is_some() {
        status(hwnd, text);
    }
}

/// Fichier à transmettre à une autre application.
fn as_file(hwnd: HWND) -> std::result::Result<PathBuf, String> {
    if let Some(p) = video_path(hwnd) {
        return Ok(p);
    }
    let img = with(hwnd, |e| e.flatten()).flatten().ok_or("aucune image")?;
    let png = output::encode_png(&img).map_err(|e| e.to_string())?;
    output::temp_png(&png).map_err(|e| e.to_string())
}

/// `true` si le contenu actuel peut être abandonné.
fn may_discard(hwnd: HWND) -> bool {
    let set = settings::get();
    let ask = with(hwnd, |e| {
        let video = e.player().is_some();
        // Une vidéo qui n'existe que dans un fichier temporaire serait perdue.
        e.unsaved() && if video { set.video_ask_save || !set.video_auto_save } else { set.ask_save }
    });
    if ask != Some(true) {
        return true;
    }
    present(hwnd);
    match crate::message(Some(hwnd), "Voulez-vous enregistrer les modifications ?", MB_YESNOCANCEL | MB_ICONQUESTION) {
        IDYES => save(hwnd),
        IDNO => true,
        _ => false,
    }
}

fn open_file(hwnd: HWND) {
    let Some(path) = output::ask_path(hwnd, Ask::Open) else { return };
    if !may_discard(hwnd) {
        return;
    }
    let video = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    let res = if video {
        show_video(hwnd, &path, false)
    } else {
        let img = output::read_image(&path).ok_or("format non reconnu".to_string());
        img.and_then(|i| show_image(hwnd, &i).map_err(|e| e.message()))
    };
    check(hwnd, "Ouverture impossible", res);
}

/// Travail long sur une vidéo, hors du thread de l'interface.
fn job(hwnd: HWND, gif: bool, f: impl FnOnce() -> std::result::Result<PathBuf, String> + Send + 'static) {
    with(hwnd, |e| e.status = Some(if gif { "Création du GIF…" } else { "Découpage…" }.into()));
    redraw(hwnd);
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        let res = Box::into_raw(Box::new(f()));
        let to = Some(HWND(h as *mut _));
        if unsafe { PostMessageW(to, WM_JOB, WPARAM(gif as usize), LPARAM(res as isize)) }.is_err() {
            drop(unsafe { Box::from_raw(res) });
        }
    });
}

fn context_menu(hwnd: HWND, p: Pt) {
    let state = with(hwnd, |e| {
        let editing = e.pic_ref().is_none_or(|p| p.crop.is_some());
        let some = e.pic_ref().and_then(|p| p.text.as_ref()).map(|t| t.selected().is_some());
        (!editing && !e.settings && e.canvas().contains(p), some, e.scale)
    });
    let Some((true, text, s)) = state else { return };
    let mut at = POINT { x: p.0, y: p.1 };
    let _ = unsafe { ClientToScreen(hwnd, &mut at) };
    let place = Place::At((at.x, at.y));
    let (items, cmds) = if let Some(selected) = text {
        let items = vec![
            item(Some(glyph::COPY), "Copier le texte", "Ctrl+C").enabled(selected),
            item(None, "Sélectionner tout", "Ctrl+A"),
            item(Some(glyph::REDACT), "Masquer le texte", "").enabled(selected),
        ];
        (items, vec![Cmd::Copy, Cmd::CopyAll, Cmd::Redact])
    } else {
        let items = vec![
            item(Some(glyph::SAVE), "Enregistrer sous", "Ctrl+S"),
            item(Some(glyph::COPY), "Copier", "Ctrl+C"),
            item(Some(glyph::SHARE), "Partager", ""),
            item(Some(Icon::Search), "Recherche visuelle avec Bing", "").split(),
        ];
        (items, vec![Cmd::Save, Cmd::Copy, Cmd::Share, Cmd::Search])
    };
    match popup::menu(hwnd, place, items, s).map(|i| cmds[i]) {
        Some(Cmd::CopyAll) => {
            with(hwnd, |e| e.pic().and_then(|p| p.text.as_mut()).map(Text::select_all));
        }
        Some(c) => act(hwnd, |e| e.run(c)),
        None => {}
    }
}

/// Reçoit la combinaison tapée pendant l'écoute d'un raccourci.
fn keys_typed(hwnd: HWND, c: keys::Combo) {
    let Some(slot) = hook::listening() else { return };
    let current = keys::all(&settings::get().keys);
    let new = match c {
        0 => return status(hwnd, "AltGr sert à écrire : utilisez Ctrl, Alt ou Win"),
        0x1B => current[slot],
        0x08 | 0x2E => 0,
        _ => match keys::refusal(c, slot, &current) {
            // L'écoute continue pour un autre essai.
            Some(why) => return status(hwnd, &why),
            None => c,
        },
    };
    hook::stop_listening();
    if new != current[slot] {
        keys::set(slot, new);
        crate::apply_hotkeys();
        status(hwnd, "Raccourci modifié");
    }
    redraw(hwnd);
}

fn set_row(hwnd: HWND, i: usize, at: R, s: f32) {
    let before = hook::stop_listening();
    let Some(row) = rows().into_iter().nth(i) else { return };
    let what = match row {
        Row::Toggle(.., o) => {
            toggle(o);
            if o == Opt::Hotkeys {
                crate::apply_hotkeys();
            }
            return;
        }
        Row::Button(.., d) | Row::Extra(.., d) => d,
        _ => return,
    };
    match what {
        Do::Folder => {
            if let Some(p) = output::ask_folder(hwnd) {
                settings::change(|s| s.folder = p);
            }
        }
        Do::VideoFolder => {
            if let Some(p) = output::ask_folder(hwnd) {
                settings::change(|s| s.video_folder = p);
            }
        }
        Do::OpenFolder => output::reveal(&output::folder()),
        Do::OpenVideoFolder => output::reveal(&output::video_folder()),
        Do::BorderStyle => {
            let set = settings::get();
            let mut p = Palette::new(COLORS.to_vec(), set.border_color, false, Some((set.border_width, 1.0, 20.0)), s);
            popup::run(hwnd, Place::Below(at), &mut p);
            settings::change(|s| (s.border_color, s.border_width) = (p.color, p.size.unwrap().0));
        }
        // Un second clic sur la même ligne annule.
        Do::Keys(slot) if before == Some(slot) => {}
        Do::Keys(slot) => hook::listen(hwnd, slot),
        Do::ResetKeys => {
            settings::change(|s| s.keys.clear());
            crate::apply_hotkeys();
            status(hwnd, "Raccourcis d'origine rétablis");
        }
        Do::Theme => {
            let now = settings::get().theme;
            let mark = |i: u32| if i == now { Mark::Current } else { Mark::None };
            let items = vec![
                item(None, "Clair", "").mark(mark(1)),
                item(None, "Sombre", "").mark(mark(2)),
                item(None, "Utiliser le paramètre système", "").mark(mark(0)),
            ];
            if let Some(i) = popup::menu(hwnd, Place::Below(at), items, s) {
                settings::change(|s| s.theme = [1, 2, 0][i]);
                refresh_theme();
            }
        }
        Do::CheckUpdate => {
            status(hwnd, "Recherche en cours…");
            crate::check_updates(true);
        }
        Do::Install => crate::install_and_restart(),
        Do::Site => _ = system::shell(w!("open"), env!("CARGO_PKG_REPOSITORY"), ""),
    }
}

/// Commandes qui ouvrent un menu, un dialogue ou une capture : hors de tout emprunt de l'état.
fn execute(hwnd: HWND, c: Cmd) {
    let Some((anchor, s)) = with(hwnd, |e| (e.button(c).unwrap_or_default(), e.scale)) else { return };
    let mut at = POINT { x: anchor.x0, y: anchor.y0 };
    let _ = unsafe { ClientToScreen(hwnd, &mut at) };
    let at = R::xywh(at.x, at.y, anchor.w(), anchor.h());
    let menu = |items| popup::menu(hwnd, Place::Below(at), items, s);
    let mark = |on: bool| if on { Mark::Current } else { Mark::None };
    match c {
        Cmd::New => {
            if may_discard(hwnd)
                && let Some((snip, delay, video)) = with(hwnd, |e| (e.snip, e.delay, e.video_mode))
            {
                crate::snip_from(hwnd, snip, if video { 0 } else { delay }, video);
            }
        }
        Cmd::TextMode => crate::text_from(hwnd),
        Cmd::ImageMode => crate::image_from(hwnd),
        Cmd::Mode => {
            let Some((now, video)) = with(hwnd, |e| (e.snip, e.video_mode)) else { return };
            let list = if video { &SNIPS[..2] } else { &SNIPS[..] };
            if let Some(i) = menu(list.iter().map(|m| item(Some(m.1), m.2, "").mark(mark(m.0 == now))).collect()) {
                with(hwnd, |e| e.snip = Snip::from_index(i));
                settings::change(|s| s.mode = i);
            }
        }
        Cmd::Delay => {
            let now = with(hwnd, |e| e.delay);
            let label = |d: u32| if d == 0 { "Aucun délai".into() } else { format!("Délai de {d} secondes") };
            let entry = |d: &u32| item(Some(Icon::Timer(*d)), &label(*d), "").mark(mark(Some(*d) == now));
            if let Some(i) = menu(DELAYS.iter().map(entry).collect()) {
                with(hwnd, |e| e.delay = DELAYS[i]);
                settings::change(|s| s.delay = DELAYS[i]);
            }
        }
        Cmd::Zoom => {
            let z = with(hwnd, |e| e.pic_ref().and_then(|p| p.zoom)).flatten();
            let mut items = vec![item(None, "Ajuster à la fenêtre", "").mark(mark(z.is_none()))];
            items.extend(ZOOMS.iter().map(|v| item(None, &format!("{} %", v * 100.0), "").mark(mark(z == Some(*v)))));
            if let Some(i) = menu(items) {
                with(hwnd, |e| {
                    let c = e.canvas();
                    match i.checked_sub(1) {
                        Some(i) => e.zoom_to(ZOOMS[i], ((c.x0 + c.x1) / 2, (c.y0 + c.y1) / 2)),
                        None => e.pic().into_iter().for_each(|p| p.zoom = None),
                    }
                });
            }
        }
        Cmd::More => {
            let kind = with(hwnd, |e| (e.pic_ref().is_some(), e.player().is_some()));
            let mut list = vec![(item(Some(glyph::FOLDER), "Ouvrir un fichier", "Ctrl+O"), Cmd::Open)];
            if kind == Some((true, false)) {
                list.push((item(Some(glyph::PRINT), "Imprimer", "Ctrl+P"), Cmd::Print));
                list.push((item(Some(Icon::Search), "Recherche visuelle avec Bing", ""), Cmd::Search));
                list.push((item(Some(glyph::PAINT), "Éditer dans Paint", ""), Cmd::Paint));
            }
            if kind == Some((false, true)) {
                list.push((item(Some(glyph::IMAGE), "Exporter en GIF", ""), Cmd::Gif));
                list.push((item(Some(glyph::FOLDER), "Ouvrir l'emplacement", ""), Cmd::Folder));
            }
            list.push((item(Some(glyph::SETTINGS), "Paramètres", ""), Cmd::Settings));
            let (items, cmds): (Vec<_>, Vec<_>) = list.into_iter().unzip();
            if let Some(i) = menu(items) {
                execute(hwnd, cmds[i]);
            }
        }
        Cmd::Settings => {
            with(hwnd, |e| {
                e.player().into_iter().for_each(Player::pause);
                e.run(Cmd::Settings)
            });
            // La page demande plus de place que la petite fenêtre vide.
            grow(hwnd, 0, 0, s);
        }
        Cmd::RedactMenu => {
            let some = with(hwnd, |e| e.pic_ref().is_some_and(|p| p.ink.has(Tool::Redact))) == Some(true);
            let mut items = redact_items();
            items.push(item(None, "Supprimer toutes les informations masquées", "").enabled(some).split());
            match menu(items) {
                Some(0) => settings::change(|s| s.redact_mails = !s.redact_mails),
                Some(1) => settings::change(|s| s.redact_phones = !s.redact_phones),
                Some(_) => _ = with(hwnd, |e| e.pic().map(|p| p.ink.retain(|s| s.tool != Tool::Redact))),
                None => {}
            }
        }
        Cmd::CopyAll => {
            let join = settings::get().text_join_lines;
            let text = with(hwnd, |e| {
                let t = e.pic()?.text.as_mut()?;
                t.sel = None;
                Some(t.text(join))
            });
            if let Some(Some(t)) = text {
                copied(hwnd, output::copy_text(hwnd, &t).map_err(|e| e.message()), "Texte copié");
            }
        }
        Cmd::CopyTable => {
            if let Some(Some(t)) = with(hwnd, |e| e.pic_ref()?.text.as_ref().map(Text::table)) {
                copied(hwnd, output::copy_table(hwnd, &t).map_err(|e| e.message()), "Tableau copié");
            }
        }
        // Le résultat est déjà dans la bulle d'état.
        Cmd::Scan | Cmd::Redact => _ = unsafe { SetTimer(Some(hwnd), TIMER_STATUS, 3500, None) },
        Cmd::Copy => copy(hwnd),
        Cmd::Save => _ = save(hwnd),
        Cmd::Share => {
            let res = as_file(hwnd).and_then(|p| system::share(hwnd, &p).map_err(|e| e.message()));
            check(hwnd, "Partage impossible", res);
        }
        Cmd::Paint | Cmd::Print => {
            let run = if c == Cmd::Paint { system::paint } else { system::print };
            let res = as_file(hwnd).and_then(|p| if run(&p) { Ok(()) } else { Err("application introuvable".into()) });
            check(hwnd, "Ouverture impossible", res);
        }
        Cmd::Search => {
            if let Some(img) = with(hwnd, |e| e.flatten()).flatten() {
                let png = output::encode_png(&img).map_err(|e| e.to_string());
                check(hwnd, "Recherche impossible", png.and_then(|p| system::visual_search(&p).map_err(|e| e.to_string())));
            }
        }
        Cmd::Open => open_file(hwnd),
        Cmd::Folder => {
            if let Some(dir) = video_path(hwnd).as_deref().and_then(Path::parent) {
                output::reveal(dir);
            }
        }
        Cmd::Gif => {
            if let (Some(src), Some(out)) = (video_path(hwnd), output::ask_path(hwnd, Ask::Gif)) {
                job(hwnd, true, move || video::to_gif(&src, &out).map(|_| out));
            }
        }
        Cmd::Apply => {
            let cut = with(hwnd, |e| match &mut e.content {
                Content::Video(v) => v.cut.take().map(|c| (v.path.clone(), c, v.info.ms)),
                _ => None,
            });
            if let Some(Some((path, (a, b), ms))) = cut
                && (a, b) != (0, ms)
            {
                job(hwnd, false, move || video::trim(&path, a, b));
            }
        }
        Cmd::Row(i) => {
            set_row(hwnd, i, at, s);
            with(hwnd, |e| e.scroll = e.scroll.min(e.max_scroll()));
        }
        Cmd::Tool(_) | Cmd::Emoji | Cmd::Fill | Cmd::Outline => {
            let Some(mut style) = with(hwnd, |e| e.kit.style) else { return };
            let picked = tool_popup(hwnd, c, at, &mut style, s);
            with(hwnd, |e| {
                e.kit.style = style;
                let Some(m) = e.map() else { return };
                let c = e.canvas();
                match picked {
                    Picked::Emoji(text) => {
                        let mid = m.to_image(((c.x0 + c.x1) / 2, (c.y0 + c.y1) / 2));
                        let d = ((64.0 * s / m.z) as i32).min(m.view.w()).min(m.view.h()).max(8);
                        let r = R::xywh(mid.0 - d / 2, mid.1 - d / 2, d, d).shifted_into(&m.view);
                        e.kit.tool = None;
                        e.pic().unwrap().ink.add(vec![Shape::boxed(Tool::Emoji, r, 0, text)], true);
                    }
                    Picked::Restyle => e.pic().unwrap().ink.restyle(&style),
                    Picked::ClearInk => e.pic().unwrap().ink.retain(|s| s.tool.movable()),
                    Picked::Nothing => {}
                }
            });
        }
        _ => {}
    }
    refresh(hwnd);
}

/// Redessine et programme la copie automatique si l'image a changé.
fn refresh(hwnd: HWND) {
    let changed = with(hwnd, |e| {
        // Le survol a pu changer pendant un menu.
        e.pic().is_some_and(|p| p.copied != p.ink.revision && !p.ink.dragging())
    });
    if changed == Some(true) && settings::get().auto_copy {
        unsafe { SetTimer(Some(hwnd), TIMER_COPY, 500, None) };
    }
    place_video(hwnd);
    redraw(hwnd);
}

fn act(hwnd: HWND, f: impl FnOnce(&mut Editor) -> Option<Cmd>) {
    let cmd = with(hwnd, f).flatten();
    match cmd {
        Some(c) => execute(hwnd, c),
        None => refresh(hwnd),
    }
}

fn job_done(hwnd: HWND, gif: bool, res: std::result::Result<PathBuf, String>) {
    with(hwnd, |e| e.status = None);
    redraw(hwnd);
    if gif {
        if check(hwnd, "Export impossible", res).is_some() {
            status(hwnd, "GIF enregistré");
        }
    } else if let Some(path) = check(hwnd, "Découpage impossible", res) {
        let shown = show_video(hwnd, &path, true);
        if check(hwnd, "Lecture impossible", shown).is_some() && settings::get().video_auto_copy {
            let _ = output::copy_file(hwnd, &path);
        }
    }
}

/// Le message souris vient-il d'un écran tactile ? (signature documentée par Microsoft)
fn from_touch() -> bool {
    unsafe { GetMessageExtraInfo().0 as u32 & 0xFFFFFF80 == 0xFF515780 }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    match msg {
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            with(hwnd, |e| {
                let d = e.paint();
                let _ = BitBlt(dc, 0, 0, d.w, d.h, Some(d.dc), 0, 0, SRCCOPY);
            });
            let _ = EndPaint(hwnd, &ps);
        },
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            let (w, h) = (lp.0 as u16 as i32, (lp.0 >> 16) as u16 as i32);
            if w > 0 && h > 0 {
                with(hwnd, |e| {
                    if let Ok(d) = Dib::new(w, h) {
                        e.back = d;
                        e.scroll = e.scroll.min(e.max_scroll());
                    }
                });
                place_video(hwnd);
                redraw(hwnd);
            }
        }
        WM_VIDEO_PAINT => _ = with(hwnd, |e| e.player().map(Player::repaint)),
        WM_GETMINMAXINFO => unsafe {
            let s = GetDpiForWindow(hwnd) as f32 / 96.0;
            let info = &mut *(lp.0 as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: (516.0 * s) as i32, y: (240.0 * s) as i32 };
        },
        WM_DPICHANGED => unsafe {
            with(hwnd, |e| e.scale = (wp.0 & 0xFFFF) as f32 / 96.0);
            let r: R = (*(lp.0 as *const RECT)).into();
            let _ = SetWindowPos(hwnd, None, r.x0, r.y0, r.w(), r.h(), SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(hwnd);
        },
        WM_SETTINGCHANGE => refresh_theme(),
        WM_SETCURSOR if lp.0 as u16 as u32 == HTCLIENT => {
            if let Some(Ok(c)) = with(hwnd, |e| e.cursor()).map(|c| unsafe { LoadCursorW(None, c) }) {
                unsafe { SetCursor(Some(c)) };
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let touch = from_touch();
            unsafe { SetCapture(hwnd) };
            let cmd = with(hwnd, |e| e.mouse_down(p, touch)).flatten();
            if !matches!(cmd, Some(Cmd::Row(_))) {
                hook::stop_listening();
            }
            redraw(hwnd);
            if let Some(c) = cmd {
                let _ = unsafe { ReleaseCapture() };
                execute(hwnd, c);
            } else {
                refresh(hwnd);
            }
        }
        WM_MBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            with(hwnd, |e| {
                if e.drag == Drag::None {
                    e.drag = Drag::Pan(p);
                }
            });
        }
        WM_MOUSEMOVE => {
            if with(hwnd, |e| e.mouse_move(p, down(VK_SHIFT))) == Some(true) {
                redraw(hwnd);
            }
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
        }
        WM_MOUSELEAVE => {
            with(hwnd, |e| e.hover = None);
            redraw(hwnd);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            act(hwnd, |e| {
                if e.drag != Drag::None {
                    e.mouse_move(p, down(VK_SHIFT));
                }
                e.mouse_up();
                None
            });
            let _ = unsafe { ReleaseCapture() };
        }
        // Capture souris perdue (Alt+Tab…) : le tracé en cours est conservé tel quel.
        WM_CAPTURECHANGED => act(hwnd, |e| {
            e.mouse_up();
            None
        }),
        WM_RBUTTONUP => context_menu(hwnd, p),
        WM_MOUSEWHEEL => act(hwnd, |e| {
            e.wheel((wp.0 >> 16) as i16 as f32, down(VK_CONTROL), down(VK_SHIFT));
            None
        }),
        hook::WM_KEYS => keys_typed(hwnd, wp.0 as u32),
        WM_KILLFOCUS => {
            hook::stop_listening();
            redraw(hwnd);
        }
        // Secours si Windows a retiré le crochet clavier.
        WM_KEYDOWN | WM_SYSKEYDOWN if hook::listening().is_some() => {
            if !keys::is_modifier(wp.0 as u32) {
                keys_typed(hwnd, hook::combo(wp.0 as u32).unwrap_or(0));
            }
        }
        WM_KEYDOWN => act(hwnd, |e| e.key(VIRTUAL_KEY(wp.0 as u16), down(VK_CONTROL) && !down(VK_MENU))),
        WM_TIMER => match wp.0 {
            TIMER_STATUS => {
                let _ = unsafe { KillTimer(Some(hwnd), TIMER_STATUS) };
                with(hwnd, |e| e.status = None);
                redraw(hwnd);
            }
            TIMER_COPY => {
                let _ = unsafe { KillTimer(Some(hwnd), TIMER_COPY) };
                // En cas d'échec, une copie manuelle affichera l'erreur.
                let _ = copy_picture(hwnd);
            }
            _ => match with(hwnd, |e| e.player().map(Player::playing)).flatten() {
                Some(_) => redraw(hwnd),
                None => _ = unsafe { KillTimer(Some(hwnd), TIMER_PLAY) },
            },
        },
        WM_JOB => {
            let res = unsafe { Box::from_raw(lp.0 as *mut std::result::Result<PathBuf, String>) };
            job_done(hwnd, wp.0 != 0, *res);
        }
        WM_CLOSE => {
            if may_discard(hwnd) {
                // Une retouche toute fraîche doit finir dans le presse-papiers.
                let late = with(hwnd, |e| e.pic().is_some_and(|p| p.copied != p.ink.revision));
                if late == Some(true) && settings::get().auto_copy {
                    let _ = copy_picture(hwnd);
                }
                replace(hwnd, Content::Empty);
                let _ = unsafe { DestroyWindow(hwnd) };
            }
        }
        WM_NCDESTROY => unsafe {
            OPEN.lock().unwrap().retain(|h| *h != hwnd.0 as isize);
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut Editor;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample() -> Dib {
        let mut base = Dib::new(1600, 900).unwrap();
        for (i, p) in base.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (i as u32 % 1600, i as u32 / 1600);
            *p = (90 + x / 16) << 16 | (110 + y / 9) << 8 | 200;
        }
        let g = Gfx::new(base.dc);
        g.fill(R::new(200, 120, 1300, 700), 0xFFFFFFFF);
        for i in 0..14 {
            g.text("Contact : jean@exemple.fr ou 06 12 34 56 78", 230.0, 140.0 + i as f32 * 38.0, Font::Ui, 22.0, 0xFF222222);
        }
        drop(g);
        base
    }

    pub fn dump(name: &str, img: &Image) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), crate::output::encode_png(img).unwrap()).unwrap();
    }

    fn editor(size: Pt, img: bool) -> Editor {
        let mut e = Editor::new(size, 1.0).unwrap();
        e.theme = Theme::new(true);
        if img {
            e.set_image(&sample().to_image()).unwrap();
        }
        e
    }
    /// Glisser exprimé en pixels de l'image.
    fn drag(e: &mut Editor, a: Pt, b: Pt) {
        let m = e.map().unwrap();
        let c = |p: Pt| {
            let q = m.to_client(p);
            (q.0 as i32, q.1 as i32)
        };
        e.mouse_move(c(a), false);
        assert_eq!(e.mouse_down(c(a), false), None);
        e.mouse_move(c(b), false);
        e.mouse_up();
    }
    fn click(e: &mut Editor, c: Cmd) -> Option<Cmd> {
        let r = e.button(c).unwrap_or_else(|| panic!("{c:?} absent"));
        let p = (r.x0 + 5, r.y0 + 5);
        e.mouse_move(p, false);
        let res = e.mouse_down(p, false);
        e.mouse_up();
        res
    }

    #[test]
    fn fenetre_vide_aux_memes_positions() {
        let mut e = editor((500, 201), false);
        let mid = |c: Cmd| e.button(c).map(|r| (r.x0 + r.x1) / 2).unwrap();
        assert_eq!(e.button(Cmd::New).unwrap(), R::new(16, 8, 120, 40));
        assert_eq!([Cmd::Photo, Cmd::Mode, Cmd::Delay].map(mid), [155, 246, 306]);
        assert_eq!(mid(Cmd::More), 476);
        dump("2-vide.png", &e.paint().to_image());
        assert_eq!(click(&mut e, Cmd::Video), None);
        assert!(e.video_mode);
        dump("2-vide-video.png", &e.paint().to_image());
        assert_eq!(click(&mut e, Cmd::New), Some(Cmd::New));
    }

    #[test]
    fn annotations_annuler_et_rendu() {
        let mut e = editor((1184, 760), true);
        click(&mut e, Cmd::Tool(Tool::Pen));
        drag(&mut e, (300, 800), (600, 800));
        click(&mut e, Cmd::Tool(Tool::Marker));
        drag(&mut e, (230, 190), (700, 190));
        click(&mut e, Cmd::Shapes);
        click(&mut e, Cmd::Tool(Tool::Arrow));
        drag(&mut e, (900, 600), (1200, 300));
        dump("3-editeur.png", &e.paint().to_image());
        let base = sample().to_image();
        let at = |img: &Image, x: i32, y: i32| img.px[(y * img.w + x) as usize];
        let img = e.flatten().unwrap();
        assert_eq!(at(&img, 450, 800), e.kit.style.pen & 0xFFFFFF);
        assert_ne!(at(&img, 1050, 450), at(&base, 1050, 450));
        for _ in 0..3 {
            click(&mut e, Cmd::Undo);
        }
        assert!(e.flatten().unwrap().px == base.px);
        click(&mut e, Cmd::Redo);
        assert_ne!(at(&e.flatten().unwrap(), 450, 800), at(&base, 450, 800));
    }

    #[test]
    fn forme_deplacee_redimensionnee_supprimee() {
        let mut e = editor((1184, 760), true);
        click(&mut e, Cmd::Shapes);
        click(&mut e, Cmd::Tool(Tool::Rect));
        drag(&mut e, (300, 760), (500, 860));
        let frame = |e: &Editor| e.pic_ref().unwrap().ink.selected_shape().map(|s| s.frame());
        let a = frame(&e).unwrap();
        drag(&mut e, (a.x0, 800), (a.x0 + 100, 780));
        let b = frame(&e).unwrap();
        // La poignée du milieu gauche redimensionne sans déplacer le bord droit.
        assert_eq!(b.x1, a.x1);
        assert!((95..=105).contains(&(b.x0 - a.x0)), "{a:?} {b:?}");
        drag(&mut e, ((b.x0 + b.x1) / 2 + 30, 800), ((b.x0 + b.x1) / 2 + 130, 700));
        let c = frame(&e).unwrap();
        assert_eq!((c.w(), c.h()), (b.w(), b.h()));
        assert!(c.x0 > b.x0 + 90 && c.y0 < b.y0 - 90);
        e.key(VK_DELETE, false);
        assert!(e.flatten().unwrap().px == sample().to_image().px);
    }

    #[test]
    fn gomme() {
        let mut e = editor((1184, 760), true);
        click(&mut e, Cmd::Tool(Tool::Pen));
        drag(&mut e, (300, 800), (600, 800));
        drag(&mut e, (300, 850), (600, 850));
        click(&mut e, Cmd::Tool(Tool::Eraser));
        drag(&mut e, (450, 740), (450, 890));
        let base = sample().to_image();
        assert!(e.flatten().unwrap().px == base.px);
        click(&mut e, Cmd::Undo);
        assert!(e.flatten().unwrap().px != base.px);
    }

    #[test]
    fn rogner_et_annuler() {
        let mut e = editor((1184, 760), true);
        click(&mut e, Cmd::Crop);
        drag(&mut e, (2, 2), (400, 300));
        dump("3-rogner.png", &e.paint().to_image());
        assert_eq!(click(&mut e, Cmd::Apply), None);
        let img = e.flatten().unwrap();
        assert!((1195..=1205).contains(&img.w) && (595..=605).contains(&img.h), "{}x{}", img.w, img.h);
        click(&mut e, Cmd::Undo);
        assert_eq!(e.flatten().unwrap().w, 1600);
        click(&mut e, Cmd::Crop);
        click(&mut e, Cmd::Dismiss);
        assert_eq!(e.flatten().unwrap().w, 1600);
    }

    #[test]
    fn zoom_garde_le_point_sous_le_curseur() {
        let mut e = editor((1184, 760), true);
        let at = (700, 400);
        e.mouse_move(at, false);
        e.wheel(120.0, true, false);
        e.wheel(120.0, true, false);
        e.wheel(120.0, true, false);
        e.wheel(120.0, true, false);
        let before = e.map().unwrap().to_image(at);
        e.wheel(240.0, true, false);
        let after = e.map().unwrap().to_image(at);
        assert!((before.0 - after.0).abs() <= 1 && (before.1 - after.1).abs() <= 1, "{before:?} {after:?}");
        dump("3-zoom.png", &e.paint().to_image());
    }

    #[test]
    fn texte_et_masquage() {
        let mut e = editor((1184, 760), true);
        if windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages().is_err() {
            return;
        }
        assert_eq!(click(&mut e, Cmd::Scan), Some(Cmd::Scan));
        assert!(!e.pic_ref().unwrap().text.as_ref().unwrap().words.is_empty());
        dump("3-texte.png", &e.paint().to_image());
        assert_eq!(click(&mut e, Cmd::Redact), None);
        assert!(e.pic_ref().unwrap().ink.has(Tool::Redact));
        dump("3-masque.png", &e.paint().to_image());
    }

    #[test]
    fn page_des_parametres() {
        let mut e = editor((1168, 751), false);
        e.run(Cmd::Settings);
        dump("4-parametres.png", &e.paint().to_image());
        e.wheel(-9000.0, false, false);
        assert!(e.scroll > 0 && e.scroll == e.max_scroll());
        dump("4-parametres-bas.png", &e.paint().to_image());
        let i = rows().iter().position(|r| matches!(r, Row::Button(.., Do::Theme))).unwrap();
        assert_eq!(click(&mut e, Cmd::Row(i)), Some(Cmd::Row(i)));
        assert_eq!(e.key(VK_ESCAPE, false), None);
        assert!(!e.settings);
    }

    #[test]
    fn page_des_raccourcis() {
        let mut e = editor((1168, 751), false);
        e.run(Cmd::Settings);
        let i = rows().iter().position(|r| matches!(r, Row::Extra(.., Do::Keys(0)))).unwrap();
        e.scroll = e.button(Cmd::Row(i)).unwrap().y0 - 200;
        hook::listen(HWND(1 as _), 1);
        dump("4-raccourcis.png", &e.paint().to_image());
        assert_eq!(click(&mut e, Cmd::Row(i)), Some(Cmd::Row(i)));
        assert_eq!(hook::stop_listening(), Some(1));
        assert_eq!(hook::listening(), None);
    }

    #[test]
    fn fenetre_etroite() {
        let mut e = editor((620, 500), true);
        let c = e.canvas();
        assert!(e.button(Cmd::Tool(Tool::Pen)).unwrap().y0 >= c.y1);
        dump("3-etroit.png", &e.paint().to_image());
        e.theme = Theme::new(false);
        dump("3-etroit-clair.png", &e.paint().to_image());
    }
}
