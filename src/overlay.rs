//! Écran de sélection : barre de capture, annotation rapide, pipette, extraction de texte et préparation
//! d'un enregistrement. `Overlay` contient la logique, sans dépendre d'une fenêtre ; Win32 est en bas.

use crate::detect::{self, Found};
use crate::gfx::{Dib, Font, Gfx, Image, Pt, R};
use crate::ink::{Ink, draw_selection};
use crate::ocr::Text;
use crate::popup::{self, Mark, Place, item};
use crate::settings;
use crate::{Mode, keys};
use crate::shapes::{Shape, Tool};
use crate::tools::*;
use crate::ui::{Bar, Icon, Look, Theme, glyph};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Photo,
    Video,
    Color,
    Text,
    /// Détecteur d'image.
    Image,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Cancel,
    Take,
    SaveAs,
    CopyOnly,
    Share,
    Search,
    /// Texte à copier, puis message de confirmation.
    Copy(String, &'static str),
    Record { area: R, mic: bool, system: bool },
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Pick,
    Adjust,
    Count(u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    New(Pt),
    Edges(u8, Pt),
    Ink,
    Text,
}

pub struct Monitor {
    pub rect: R,
    pub scale: f32,
}

pub struct Overlay {
    ink: Ink,
    dim: Dib,
    back: Dib,
    windows: Vec<R>,
    /// Images repérées à l'écran, cherchées à la première utilisation du détecteur.
    found: Option<Vec<Found>>,
    /// Objet choisi à la molette plutôt que celui proposé.
    pick: Option<R>,
    monitors: Vec<Monitor>,
    /// Écran où s'affiche la barre.
    home: usize,
    kind: Kind,
    stage: Stage,
    pub snip: Snip,
    pub quick: bool,
    kit: Kit,
    text: Option<Text>,
    mic: bool,
    system: bool,
    sel: Option<R>,
    path: Vec<Pt>,
    drag: Drag,
    mouse: Pt,
    hover: Option<Cmd>,
    theme: Theme,
}

impl Overlay {
    pub fn new(base: Dib, windows: Vec<R>, monitors: Vec<Monitor>, mouse: Pt, snip: Snip, kind: Kind) -> Result<Overlay> {
        let mut dim = Dib::new(base.w, base.h)?;
        let back = Dib::new(base.w, base.h)?;
        for (d, s) in dim.pixels_mut().iter_mut().zip(base.pixels()) {
            // Luminosité ramenée à 6/16.
            let rb = (((s & 0xFF00FF) * 6) >> 4) & 0xFF00FF;
            let g = (((s & 0x00FF00) * 6) >> 4) & 0x00FF00;
            *d = rb | g;
        }
        let home = monitors.iter().position(|m| m.rect.contains(mouse)).unwrap_or(0);
        let set = settings::get();
        let mut o = Overlay {
            ink: Ink::new(base)?,
            dim,
            back,
            windows,
            found: None,
            pick: None,
            monitors,
            home,
            kind,
            stage: Stage::Pick,
            // Le plein écran se déclenche depuis la barre : ce n'est pas un mode d'attente.
            snip: if snip == Snip::Screen { Snip::Rect } else { snip },
            quick: set.quick_markup,
            kit: Kit::new(),
            text: None,
            mic: set.mic,
            system: set.system_audio,
            sel: None,
            path: vec![],
            drag: Drag::None,
            mouse,
            hover: None,
            theme: Theme::current(),
        };
        o.set_kind(kind);
        Ok(o)
    }

    fn set_kind(&mut self, kind: Kind) {
        self.kind = kind;
        self.stage = Stage::Pick;
        self.text = None;
        self.path.clear();
        if kind == Kind::Video {
            if !cfg!(test) {
                crate::record::warm_up();
            }
            self.snip = self.snip.for_video();
        }
        if kind == Kind::Image && self.found.is_none() {
            self.found = Some(self.find_images());
        }
        self.pick = None;
        self.sel = self.candidate();
    }
    /// Un écran par fil : chacun a son échelle.
    fn find_images(&self) -> Vec<Found> {
        let (px, w, all) = (self.ink.base.pixels(), self.ink.base.w as usize, self.bounds());
        std::thread::scope(|s| {
            let jobs: Vec<_> = self
                .monitors
                .iter()
                .map(|m| (m.rect.intersect(&all), m.scale))
                .filter(|(r, _)| !r.is_empty())
                .map(|(r, scale)| s.spawn(move || detect::scan(px, w, r, scale)))
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()).collect()
        })
    }
    fn bounds(&self) -> R {
        self.ink.base.bounds()
    }
    fn monitor_at(&self, p: Pt) -> &Monitor {
        self.monitors.iter().find(|m| m.rect.contains(p)).unwrap_or(&self.monitors[0])
    }
    fn scale(&self) -> f32 {
        self.monitors[self.home].scale
    }
    /// Mode de sélection réellement utilisé : la pipette et le texte ignorent celui de la barre.
    fn shape(&self) -> Snip {
        if matches!(self.kind, Kind::Text | Kind::Image) { Snip::Rect } else { self.snip }
    }

    /// Image sous le curseur avec le détecteur, ou fenêtre en mode fenêtre.
    fn candidate(&self) -> Option<R> {
        if self.kind == Kind::Image {
            if self.over_bar(self.mouse) {
                return None;
            }
            let (list, best) = detect::under(self.found.as_deref()?, self.mouse);
            return self.pick.filter(|r| list.contains(r)).or(best.map(|i| list[i]));
        }
        if self.shape() != Snip::Window || self.kind == Kind::Color || self.hover.is_some() {
            return None;
        }
        let under = self.windows.iter().find(|r| r.contains(self.mouse)).copied();
        let r = under.unwrap_or(self.monitor_at(self.mouse).rect).intersect(&self.bounds());
        (!r.is_empty()).then_some(r)
    }

    /// Molette : cadre plus large ou plus serré autour du curseur.
    fn wheel(&mut self, wider: bool) {
        if self.kind != Kind::Image || self.stage != Stage::Pick || self.drag != Drag::None {
            return;
        }
        let (list, _) = detect::under(self.found.as_deref().unwrap_or_default(), self.mouse);
        let at = self.sel.and_then(|s| list.iter().position(|r| *r == s));
        let next = match at {
            Some(i) if wider => i.saturating_sub(1),
            Some(i) => i + 1,
            None => list.len().saturating_sub(1),
        };
        if let Some(r) = list.get(next) {
            self.pick = Some(*r);
            self.sel = self.candidate();
        }
    }

    // ---- Barres ----

    fn top_bar(&self) -> Bar<Cmd> {
        let m = &self.monitors[self.home];
        let s = m.scale;
        let mut b = Bar::new(0.0, m.rect.y0 as f32 + 21.0 * s, s);
        let set = settings::get();
        let video = self.kind == Kind::Video;
        match (self.kind, self.stage) {
            (Kind::Color, _) => {
                b.icon(Cmd::Back, glyph::BACK, "Précédent");
                b.sep();
                b.label(Cmd::Format, None, FORMATS[set.color_format.min(2)].0, true, "Format de la couleur");
            }
            (Kind::Text, _) => {
                b.icon(Cmd::Back, glyph::BACK, "Précédent");
                b.sep();
                let btn = b.label(Cmd::CopyAll, Some(glyph::COPY), "Copier tout le texte", false, "");
                btn.enabled = self.text.as_ref().is_some_and(|t| !t.words.is_empty());
                b.icon(Cmd::TextOptions, glyph::MORE, "Options");
            }
            (Kind::Image, _) => {
                b.icon(Cmd::Back, glyph::BACK, "Précédent");
                b.sep();
                let none = self.found.as_ref().is_none_or(|f| f.is_empty());
                let text = if none { "Aucune image détectée : tracez un cadre" } else { "Cliquez sur une image" };
                b.label(Cmd::ImageMode, Some(Icon::ImageScan), text, false, "").enabled = false;
            }
            (_, Stage::Adjust | Stage::Count(_)) => {
                b.label(Cmd::Record, Some(Icon::Record), "Démarrer", false, "Démarrer l'enregistrement").look = Look::Accent;
                b.gap(74.0);
                let mic = if self.mic { (glyph::MIC, "Désactiver le micro") } else { (glyph::MIC_OFF, "Activer le micro") };
                b.icon(Cmd::Mic, mic.0, mic.1);
                b.gap(-8.0);
                b.icon(Cmd::MicMenu, glyph::CHEVRON, "Choisir le micro");
                let tip = if self.system { "Désactiver l'audio système" } else { "Activer l'audio système" };
                b.icon(Cmd::System, Icon::SystemAudio(self.system), tip);
            }
            _ => {
                let tip = if video { "Enregistrer" } else { "Capture" };
                b.segments((Cmd::Photo, glyph::CAMERA, tip), (Cmd::Video, glyph::VIDEO, "Enregistrer"), video);
                b.dropdown(Cmd::Mode, SNIPS[self.snip.index()].1, "Zone de capture");
                let q = b.icon(Cmd::Quick, Icon::QuickMarkup, "Annotation rapide (Ctrl + E)");
                (q.on, q.enabled) = (self.quick && !video, !video);
                b.sep();
                b.icon(Cmd::Color, glyph::DROPPER, "Sélecteur de couleur");
                b.icon(Cmd::TextMode, Icon::TextScan, keys::tip("Extracteur de texte", Mode::Text));
                b.icon(Cmd::ImageMode, Icon::ImageScan, keys::tip("Détecteur d'image", Mode::Image));
            }
        }
        b.sep();
        b.icon(Cmd::Close, glyph::CLOSE, "Fermer (Échap)");
        b.float((m.rect.x0 + m.rect.x1) as f32 / 2.0, &m.rect);
        b
    }

    /// Barre d'annotation sous la sélection, et barre des formes si elle est ouverte.
    fn markup_bars(&self, sel: R) -> Vec<Bar<Cmd>> {
        let m = self.monitor_at(((sel.x0 + sel.x1) / 2, (sel.y0 + sel.y1) / 2));
        let (s, area) = (m.scale, m.rect);
        let rows = if self.kit.shapes { 2.0 } else { 1.0 };
        let need = (rows * 56.0 + 14.0) * s;
        // Dessous, sinon dessus, sinon par-dessus le bas de la sélection.
        let y = if sel.y1 as f32 + need <= area.y1 as f32 {
            sel.y1 as f32 + 22.0 * s
        } else if sel.y0 as f32 - need >= area.y0 as f32 {
            sel.y0 as f32 - need
        } else {
            area.y1 as f32 - need - 10.0 * s
        } + 8.0 * s;
        let mut b = Bar::new(0.0, y, s);
        b.label(Cmd::Take, None, "Capturer", false, "Capturer (Ctrl+Entrée)").look = Look::Accent;
        b.gap(-8.0);
        b.icon(Cmd::TakeMenu, glyph::CHEVRON, "Autres options").look = Look::Accent;
        b.icon(Cmd::Share, glyph::SHARE, "Partager");
        b.icon(Cmd::Search, Icon::Search, "Recherche visuelle avec Bing");
        b.sep();
        self.kit.buttons(&mut b);
        b.sep();
        b.icon(Cmd::Undo, glyph::UNDO, "Annuler (Ctrl+Z)").enabled = self.ink.can_undo();
        b.icon(Cmd::Redo, glyph::REDO, "Rétablir (Ctrl+Y)").enabled = self.ink.can_redo();
        b.sep();
        b.icon(Cmd::Trash, glyph::TRASH, "Supprimer la capture d'écran (Échap)");
        let cx = (sel.x0 + sel.x1) as f32 / 2.0;
        b.float(cx, &area);
        let mut out = vec![b];
        if self.kit.shapes {
            let mut b = self.kit.shapes_bar(y + 56.0 * s, s);
            b.float(cx, &area);
            out.push(b);
        }
        out
    }

    fn bars(&self) -> Vec<Bar<Cmd>> {
        match (self.stage, self.kind, self.sel) {
            (Stage::Count(_), ..) => vec![],
            (Stage::Adjust, Kind::Photo, Some(sel)) => self.markup_bars(sel),
            _ => vec![self.top_bar()],
        }
    }
    fn hit(&self, p: Pt) -> Option<Cmd> {
        self.bars().iter().find_map(|b| b.hit(p))
    }
    fn over_bar(&self, p: Pt) -> bool {
        self.bars().iter().any(|b| b.panel.is_some_and(|r| r.contains(p)))
    }
    fn button(&self, c: Cmd) -> R {
        self.bars().iter().find_map(|b| b.find(c).map(|b| b.r)).unwrap_or_default()
    }

    // ---- Souris et clavier ----

    pub fn mouse_down(&mut self, p: Pt, shift: bool) -> Option<Cmd> {
        self.mouse = p;
        if let Some(c) = self.hit(p) {
            return Some(c);
        }
        if self.over_bar(p) || matches!(self.stage, Stage::Count(_)) {
            return None;
        }
        if self.kind == Kind::Color {
            // La couleur est prise au relâchement.
            self.drag = Drag::New(p);
            return None;
        }
        if let (Stage::Adjust, Some(sel)) = (self.stage, self.sel) {
            let tol = (9.0 * self.scale()) as i32;
            let edges = edges_at(sel, p, tol);
            self.drag = match edges {
                Some(0) if self.kind == Kind::Photo && self.press_ink(p) => Drag::Ink,
                Some(0) if self.text.as_mut().is_some_and(|t| t.press(p)) => Drag::Text,
                Some(0) if self.kind == Kind::Text => Drag::None,
                Some(e) => Drag::Edges(e, p),
                // Hors du cadre : nouvelle sélection, sauf si des annotations seraient perdues.
                None if self.ink.unsaved => Drag::None,
                None => {
                    self.stage = Stage::Pick;
                    self.text = None;
                    self.sel = None;
                    Drag::New(p)
                }
            };
            let _ = shift;
        } else {
            self.drag = Drag::New(p);
        }
        if let Drag::New(_) = self.drag {
            self.path = if self.shape() == Snip::Free { vec![p] } else { vec![] };
        }
        None
    }
    fn press_ink(&mut self, p: Pt) -> bool {
        let reach = 6.0 * self.scale();
        self.ink.press(p, self.kit.tool, &self.kit.style, reach)
    }

    pub fn mouse_move(&mut self, p: Pt, shift: bool) {
        let c = self.bounds();
        let p = (p.0.clamp(0, c.x1 - 1), p.1.clamp(0, c.y1 - 1));
        self.mouse = p;
        match (self.drag, self.shape()) {
            (Drag::New(_), _) if self.kind == Kind::Color => {}
            // Tant que la souris bouge à peine, c'est un clic sur l'image détectée.
            (Drag::New(a), _) if self.kind == Kind::Image => {
                let moved = (p.0 - a.0).abs() > 8 || (p.1 - a.1).abs() > 8;
                self.sel = if moved { Some(R::spanning(a, p)) } else { self.candidate() };
            }
            (Drag::New(a), Snip::Rect) => {
                let moved = (p.0 - a.0).abs() > 3 || (p.1 - a.1).abs() > 3;
                if moved || self.sel.is_some() {
                    self.sel = Some(R::spanning(a, p));
                }
            }
            (Drag::New(_), Snip::Free) => {
                if self.path.last() != Some(&p) {
                    self.path.push(p);
                }
            }
            (Drag::New(_), _) => {}
            (Drag::Edges(e, last), _) => {
                let r = self.sel.unwrap_or_default();
                let n = move_edges(r, e, (p.0 - last.0, p.1 - last.1), &c);
                self.sel = Some(n);
                // Un bord bloqué attend que la souris revienne à sa hauteur.
                let went = |a0: i32, a1: i32, b0: i32, b1: i32| if a0 != b0 { b0 - a0 } else { b1 - a1 };
                self.drag = Drag::Edges(e, (last.0 + went(r.x0, r.x1, n.x0, n.x1), last.1 + went(r.y0, r.y1, n.y0, n.y1)));
            }
            (Drag::Ink, _) => self.ink.drag(p, shift, 6.0 * self.scale()),
            (Drag::Text, _) => self.text.iter_mut().for_each(|t| t.drag(p)),
            (Drag::None, _) => {
                self.hover = self.hit(p);
                // Le cadre choisi à la molette est oublié dès qu'on en sort.
                self.pick = self.pick.filter(|r| r.contains(p));
                if self.stage == Stage::Pick {
                    self.sel = self.candidate();
                }
            }
        }
    }

    pub fn mouse_up(&mut self) -> Option<Outcome> {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match drag {
            Drag::Ink => self.ink.release(),
            Drag::Edges(..) if self.kind == Kind::Text => return self.read_text(),
            Drag::New(_) if self.kind == Kind::Color => {
                let code = color_code(self.color(), settings::get().color_format);
                return Some(Outcome::Copy(code, "Couleur copiée"));
            }
            Drag::New(_) => {
                if self.shape() == Snip::Free && !self.path.is_empty() {
                    let first = self.path[0];
                    let r = self.path.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)));
                    // Un simple clic ne dessine pas de forme.
                    if r.w() > 4 && r.h() > 4 {
                        self.sel = Some(r);
                    } else {
                        self.path.clear();
                    }
                }
                return self.selected();
            }
            _ => {}
        }
        None
    }

    /// Une zone vient d'être choisie.
    fn selected(&mut self) -> Option<Outcome> {
        self.sel?;
        if self.kind == Kind::Image {
            // La suite est celle d'une photo.
            self.kind = Kind::Photo;
            self.path.clear();
            if !self.quick {
                return Some(Outcome::Take);
            }
            self.stage = Stage::Adjust;
            return None;
        }
        match self.kind {
            Kind::Photo if !self.quick || self.shape() == Snip::Free => return Some(Outcome::Take),
            Kind::Text => return self.read_text(),
            _ => self.stage = Stage::Adjust,
        }
        None
    }
    fn read_text(&mut self) -> Option<Outcome> {
        self.stage = Stage::Adjust;
        self.text = Some(Text::read(&self.ink.base, self.sel?).unwrap_or_default());
        if settings::get().text_auto_copy { self.copy_text() } else { None }
    }
    fn copy_text(&self) -> Option<Outcome> {
        let t = self.text.as_ref().filter(|t| !t.words.is_empty())?;
        Some(Outcome::Copy(t.text(settings::get().text_join_lines), "Texte copié"))
    }
    fn color(&self) -> u32 {
        let b = &self.ink.base;
        b.pixels()[(self.mouse.1 * b.w + self.mouse.0) as usize] & 0xFFFFFF
    }

    /// Commandes sans menu. Renvoie `Err` quand il faut ouvrir un menu.
    fn run(&mut self, c: Cmd) -> std::result::Result<Option<Outcome>, Cmd> {
        match c {
            Cmd::Close | Cmd::Trash => return Ok(Some(Outcome::Cancel)),
            Cmd::Photo => self.set_kind(Kind::Photo),
            Cmd::Video => self.set_kind(Kind::Video),
            Cmd::Color => self.set_kind(Kind::Color),
            Cmd::TextMode => self.set_kind(Kind::Text),
            Cmd::ImageMode => self.set_kind(Kind::Image),
            Cmd::Back => self.set_kind(Kind::Photo),
            Cmd::Quick => {
                self.quick = !self.quick;
                let on = self.quick;
                settings::change(|s| s.quick_markup = on);
            }
            Cmd::Take => return Ok(Some(Outcome::Take)),
            Cmd::Share => return Ok(Some(Outcome::Share)),
            Cmd::Search => return Ok(Some(Outcome::Search)),
            Cmd::Undo => self.ink.step(true),
            Cmd::Redo => self.ink.step(false),
            Cmd::CopyAll => {
                self.text.iter_mut().for_each(|t| t.sel = None);
                return Ok(self.copy_text());
            }
            Cmd::Record => self.stage = Stage::Count(3),
            Cmd::Mic => self.mic = !self.mic,
            Cmd::System => self.system = !self.system,
            c if self.kit.click(c) => return Err(c),
            Cmd::Tool(_) | Cmd::Shapes => self.ink.selected = None,
            c => return Err(c),
        }
        Ok(None)
    }

    fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> Option<Outcome> {
        let markup = self.stage == Stage::Adjust && self.kind == Kind::Photo;
        match (k, ctrl) {
            (VK_ESCAPE, _) => return Some(Outcome::Cancel),
            (VK_E, true) if self.stage == Stage::Pick && self.kind == Kind::Photo => {
                let _ = self.run(Cmd::Quick);
            }
            (VK_RETURN, _) if markup => return Some(Outcome::Take),
            (VK_RETURN, _) if self.stage == Stage::Adjust && self.kind == Kind::Video => self.stage = Stage::Count(3),
            (VK_S, true) if markup => return Some(Outcome::SaveAs),
            (VK_C, true) if markup => return Some(Outcome::CopyOnly),
            (VK_C, true) => return self.copy_text(),
            (VK_A, true) => self.text.iter_mut().for_each(Text::select_all),
            (VK_Z, true) if markup => self.ink.step(true),
            (VK_Y, true) if markup => self.ink.step(false),
            (VK_DELETE, _) if markup => self.ink.delete_selected(),
            _ => {}
        }
        None
    }

    /// Une seconde du compte à rebours est passée.
    fn tick(&mut self, origin: Pt) -> Option<Outcome> {
        match self.stage {
            Stage::Count(1) => {
                let area = self.sel?.offset(origin.0, origin.1);
                Some(Outcome::Record { area, mic: self.mic, system: self.system })
            }
            Stage::Count(n) => {
                self.stage = Stage::Count(n - 1);
                None
            }
            _ => None,
        }
    }

    pub fn cursor(&self) -> PCWSTR {
        if self.hover.is_some() || self.drag == Drag::None && self.over_bar(self.mouse) {
            return IDC_ARROW;
        }
        if let Drag::Edges(e, _) = self.drag {
            return edge_cursor(e);
        }
        if let (Stage::Adjust, Some(sel)) = (self.stage, self.sel) {
            return match edges_at(sel, self.mouse, (9.0 * self.scale()) as i32) {
                Some(0) if self.kind == Kind::Text => IDC_IBEAM,
                Some(0) if self.kit.tool.is_some() => IDC_CROSS,
                Some(e) => edge_cursor(e),
                None => IDC_CROSS,
            };
        }
        IDC_CROSS
    }

    // ---- Dessin ----

    fn chip_area(&self) -> R {
        let s = self.monitor_at(self.mouse).scale;
        let u = |v: f32| (v * s) as i32;
        R::xywh(self.mouse.0 + u(18.0), self.mouse.1 + u(22.0), u(190.0), u(56.0)).shifted_into(&self.monitor_at(self.mouse).rect)
    }

    /// Zones de l'écran dont le contenu dépend de l'état actuel.
    pub fn dirty(&self) -> Vec<R> {
        let mut out = vec![];
        if let Some(s) = self.sel {
            out.push(s.inflate((8.0 * self.monitor_at((s.x0, s.y0)).scale) as i32 + 2));
        }
        if let Some(&first) = self.path.first() {
            let r = self.path.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)));
            out.push(r.inflate(8));
        }
        if self.kind == Kind::Color {
            out.push(self.chip_area());
        }
        for b in self.bars() {
            // La place de la bulle d'aide est comprise.
            out.push(b.panel.unwrap_or_default().inflate((56.0 * self.scale()) as i32));
        }
        out
    }

    pub fn paint(&self, target: HDC, clip: R) {
        let clip = clip.intersect(&self.back.bounds());
        if clip.is_empty() {
            return;
        }
        let at = (clip.x0, clip.y0);
        // La pipette montre l'écran tel quel.
        self.back.blit(if self.kind == Kind::Color { &self.ink.base } else { &self.dim }, clip, at);
        if let Some(sel) = self.sel {
            let inner = sel.intersect(&clip);
            self.back.blit(&self.ink.comp, inner, (inner.x0, inner.y0));
        }
        let g = Gfx::new(self.back.dc);
        g.clip(clip);
        if let Some(sel) = self.sel {
            let s = self.monitor_at((sel.x0, sel.y0)).scale;
            if let Some(t) = &self.text {
                let veil = (!t.words.is_empty()).then_some((sel, 0x80000000));
                t.draw(&g, s, veil, |r| r);
            }
            match self.stage {
                Stage::Adjust => {
                    if let Some(shape) = self.ink.selected_shape() {
                        g.clip(clip.intersect(&sel));
                        draw_selection(&g, shape, s, |p| (p.0 as f32, p.1 as f32));
                        g.clip(clip);
                    }
                    draw_brackets(&g, sel, s, true);
                }
                _ => g.frame(sel, 0xFFFFFFFF, s.round().max(1.0) as i32),
            }
            if let Stage::Count(n) = self.stage {
                let (cx, cy) = ((sel.x0 + sel.x1) as f32 / 2.0, (sel.y0 + sel.y1) as f32 / 2.0);
                g.fill(sel, 0x80000000);
                let size = (sel.w().min(sel.h()) as f32 * 0.6).min(120.0 * s);
                g.text_centered(&n.to_string(), cx, cy, Font::Semi, size, 0xFFFFFFFF);
            }
        }
        if self.path.len() > 1 {
            let pts: Vec<_> = self.path.iter().map(|p| (p.0 as f32 + 0.5, p.1 as f32 + 0.5)).collect();
            g.lines(&pts, 0xFFFFFFFF, 2.0);
        }
        // Les barres s'effacent pendant un tracé de sélection pour ne rien cacher.
        if !matches!(self.drag, Drag::New(_) | Drag::Edges(..)) {
            let bars = self.bars();
            for b in &bars {
                b.draw(&g, &self.theme, self.hover);
            }
            if self.kind == Kind::Video && self.stage == Stage::Adjust {
                let (r, s) = (bars[0].find(Cmd::Record).unwrap().r, self.scale());
                let cy = (r.y0 + r.y1) as f32 / 2.0;
                g.text_centered("00:00:00", r.x1 as f32 + 44.0 * s, cy, Font::Ui, 14.0 * s, self.theme.ink);
            }
            for b in &bars {
                b.tip(&g, &self.theme, self.hover, &self.monitor_at(self.mouse).rect);
            }
        }
        if self.kind == Kind::Color && !self.over_bar(self.mouse) {
            self.draw_chip(&g);
        }
        g.flush();
        drop(g);
        unsafe {
            let _ = BitBlt(target, at.0, at.1, clip.w(), clip.h(), Some(self.back.dc), at.0, at.1, SRCCOPY);
        }
    }

    fn draw_chip(&self, g: &Gfx) {
        let (r, s, t) = (self.chip_area(), self.monitor_at(self.mouse).scale, &self.theme);
        let c = self.color();
        g.round(r, 8.0 * s, t.popup);
        g.round_line(r, 8.0 * s, t.line);
        let d = (36.0 * s) as i32;
        let sw = R::xywh(r.x0 + (10.0 * s) as i32, (r.y0 + r.y1 - d) / 2, d, d);
        g.round(sw, 4.0 * s, 0xFF000000 | c);
        g.round_line(sw, 4.0 * s, t.faint);
        let x = sw.x1 as f32 + 10.0 * s;
        g.text(&color_code(c, settings::get().color_format), x, r.y0 as f32 + 9.0 * s, Font::Semi, 13.0 * s, t.ink);
        g.text(color_name(c), x, r.y0 as f32 + 29.0 * s, Font::Ui, 12.0 * s, t.soft);
    }

    /// Image sélectionnée, annotations comprises. En forme libre, l'extérieur du tracé est blanc.
    pub fn render(&mut self) -> Result<Image> {
        let sel = self.sel.unwrap_or(self.bounds());
        let mut img = self.ink.extract(sel)?;
        if self.path.len() > 2 {
            let mask = Dib::new(sel.w(), sel.h())?;
            let g = Gfx::new(mask.dc);
            let pts: Vec<_> =
                self.path.iter().map(|p| ((p.0 - sel.x0) as f32 + 0.5, (p.1 - sel.y0) as f32 + 0.5)).collect();
            g.fill_poly(&pts, 0xFFFFFFFF);
            g.flush();
            drop(g);
            for (p, m) in img.px.iter_mut().zip(mask.pixels()) {
                let a = m & 255;
                let mix = |shift: u32| ((((*p >> shift) & 255) * a + 255 * (255 - a)) / 255) << shift;
                *p = mix(16) | mix(8) | mix(0);
            }
        }
        Ok(img)
    }

    fn pick_mode(&mut self, i: usize) -> Option<Outcome> {
        self.hover = None;
        if SNIPS[i].0 == Snip::Screen {
            self.path.clear();
            self.sel = Some(self.monitors[self.home].rect.intersect(&self.bounds()));
            return self.selected();
        }
        self.snip = SNIPS[i].0;
        settings::change(|s| s.mode = i);
        self.sel = self.candidate();
        None
    }
    fn add_emoji(&mut self, e: &'static str) {
        let Some(sel) = self.sel else { return };
        let d = ((64.0 * self.scale()) as i32).min(sel.w()).min(sel.h()).max(16);
        let r = R::xywh((sel.x0 + sel.x1 - d) / 2, (sel.y0 + sel.y1 - d) / 2, d, d);
        self.kit.tool = None;
        self.ink.add(vec![Shape::boxed(Tool::Emoji, r, 0, e)], true);
    }
}

// ---- Fenêtre ----

pub type Done = fn(Outcome, Box<Overlay>);

struct Host {
    overlay: Box<Overlay>,
    origin: Pt,
    done: Done,
}

const CLASS: PCWSTR = w!("RustSnapOverlay");
const TIMER_COUNT: usize = 1;

/// Affiche la sélection par-dessus tous les écrans. `done` est appelé une fois la fenêtre détruite.
pub fn show(overlay: Overlay, origin: Pt, done: Done) -> Result<()> {
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: crate::hinstance(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class); // Échoue sans conséquence si la classe existe déjà.
        let (w, h) = (overlay.back.w, overlay.back.h);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS,
            w!("RustSnap"),
            WS_POPUP,
            origin.0,
            origin.1,
            w,
            h,
            None,
            None,
            Some(crate::hinstance()),
            None,
        )?;
        let host = Box::new(Host { overlay: Box::new(overlay), origin, done });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(host) as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
        crate::to_front(hwnd);
        let _ = UpdateWindow(hwnd);
    }
    Ok(())
}

fn with<T>(hwnd: HWND, f: impl FnOnce(&mut Host) -> T) -> Option<T> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Host).as_mut().map(f) }
}

/// Met à jour l'état et ne redessine que ce qui a changé.
fn update(hwnd: HWND, f: impl FnOnce(&mut Overlay) -> Option<Outcome>) {
    let res = with(hwnd, |host| {
        let o = &mut host.overlay;
        let (before, look) = (o.dirty(), o.kind == Kind::Color);
        let outcome = f(o);
        // La pipette retire le voile : tout l'écran change.
        let all = look != (o.kind == Kind::Color);
        let rects = if all { vec![o.bounds()] } else { before.into_iter().chain(o.dirty()).collect() };
        (rects, o.cursor(), outcome)
    });
    let Some((rects, cursor, outcome)) = res else { return };
    unsafe {
        for r in rects {
            let _ = InvalidateRect(Some(hwnd), Some(&r.into()), false);
        }
        if let Ok(c) = LoadCursorW(None, cursor) {
            SetCursor(Some(c));
        }
    }
    if let Some(outcome) = outcome {
        finish(hwnd, outcome);
    }
}

fn finish(hwnd: HWND, outcome: Outcome) {
    unsafe {
        // On reprend possession de l'état avant de détruire la fenêtre.
        let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut Host;
        if !ptr.is_null() {
            let host = Box::from_raw(ptr);
            let _ = DestroyWindow(hwnd);
            (host.done)(outcome, host.overlay);
        }
    }
}

/// Exécute une commande ; ses menus s'ouvrent hors de tout emprunt de l'état.
fn execute(hwnd: HWND, c: Cmd) {
    let mut menu = None;
    update(hwnd, |o| match o.run(c) {
        Ok(outcome) => outcome,
        Err(c) => {
            menu = Some(c);
            None
        }
    });
    if with(hwnd, |h| matches!(h.overlay.stage, Stage::Count(_))) == Some(true) {
        unsafe { SetTimer(Some(hwnd), TIMER_COUNT, 1000, None) };
    }
    let Some(c) = menu else { return };
    let Some((r, s, kind, snip, mut style)) = with(hwnd, |h| {
        let (o, at) = (&h.overlay, h.origin);
        (o.button(c).offset(at.0, at.1), o.scale(), o.kind, o.snip, o.kit.style)
    }) else {
        return;
    };
    let set = settings::get();
    let show = |items| popup::menu(hwnd, Place::Below(r), items, s);
    let check = |text: &str, on: bool| item(None, text, "").mark(Mark::Check(on));
    match c {
        Cmd::Mode => {
            let list = if kind == Kind::Video { &SNIPS[..2] } else { &SNIPS[..] };
            let mark = |on: bool| if on { Mark::Current } else { Mark::None };
            let items = list.iter().map(|m| item(Some(m.1), m.2, "").mark(mark(m.0 == snip))).collect();
            if let Some(i) = show(items) {
                update(hwnd, |o| o.pick_mode(i));
            }
        }
        Cmd::Format => {
            let mark = |i: usize| if i == set.color_format { Mark::Current } else { Mark::None };
            let items = FORMATS.iter().enumerate().map(|(i, f)| item(None, f.0, f.1).mark(mark(i))).collect();
            if let Some(i) = show(items) {
                settings::change(|s| s.color_format = i);
            }
        }
        Cmd::TextOptions => {
            let items = vec![
                check("Copier automatiquement le texte", set.text_auto_copy),
                check("Supprimer les sauts de ligne", set.text_join_lines),
            ];
            match show(items) {
                Some(0) => settings::change(|s| s.text_auto_copy = !s.text_auto_copy),
                Some(1) => settings::change(|s| s.text_join_lines = !s.text_join_lines),
                _ => {}
            }
        }
        Cmd::TakeMenu => {
            let items = vec![
                item(None, "Capturer", "Ctrl+Entrée"),
                item(None, "Sauvegarder dans", "Ctrl+S"),
                item(None, "Copier uniquement", "Ctrl+C"),
            ];
            let outcome = [Outcome::Take, Outcome::SaveAs, Outcome::CopyOnly];
            if let Some(i) = show(items) {
                return finish(hwnd, outcome[i].clone());
            }
        }
        Cmd::MicMenu => {
            let mics = crate::record::microphones();
            if mics.is_empty() {
                show(vec![item(None, "Aucun micro détecté", "").enabled(false)]);
            } else {
                let default = !mics.iter().any(|m| m.0 == set.mic_device);
                let mut items = vec![check("Micro par défaut de Windows", default)];
                items.extend(mics.iter().map(|m| check(&m.1, m.0 == set.mic_device)));
                if let Some(i) = show(items) {
                    let id = i.checked_sub(1).map_or(String::new(), |i| mics[i].0.clone());
                    settings::change(|s| s.mic_device = id);
                    with(hwnd, |h| h.overlay.mic = true);
                }
            }
        }
        _ => {
            let picked = tool_popup(hwnd, c, r, &mut style, s);
            with(hwnd, |h| {
                let o = &mut h.overlay;
                o.kit.style = style;
                match picked {
                    Picked::Emoji(e) => o.add_emoji(e),
                    Picked::Restyle => o.ink.restyle(&style),
                    Picked::ClearInk => o.ink.retain(|s| s.tool.movable()),
                    Picked::Nothing => {}
                }
            });
        }
    }
    update(hwnd, |o| {
        o.hover = None;
        None
    });
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    match msg {
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            with(hwnd, |h| h.overlay.paint(dc, ps.rcPaint.into()));
            let _ = EndPaint(hwnd, &ps);
        },
        WM_ERASEBKGND | WM_SETCURSOR => return LRESULT(1),
        // La fenêtre couvre plusieurs écrans : elle garde sa taille en pixels physiques.
        WM_DPICHANGED => {}
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            let mut cmd = None;
            update(hwnd, |o| {
                cmd = o.mouse_down(p, down(VK_SHIFT));
                None
            });
            if let Some(c) = cmd {
                let _ = unsafe { ReleaseCapture() };
                execute(hwnd, c);
            }
        }
        WM_MOUSEMOVE => update(hwnd, |o| {
            o.mouse_move(p, down(VK_SHIFT));
            None
        }),
        WM_MOUSEWHEEL => update(hwnd, |o| {
            o.wheel((wp.0 >> 16) as i16 > 0);
            None
        }),
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            // La position du relâchement fait foi, même sans WM_MOUSEMOVE juste avant.
            update(hwnd, |o| {
                if o.drag == Drag::None {
                    return None;
                }
                o.mouse_move(p, down(VK_SHIFT));
                o.mouse_up()
            });
        }
        WM_KEYDOWN => {
            update(hwnd, |o| o.key(VIRTUAL_KEY(wp.0 as u16), down(VK_CONTROL)));
            if with(hwnd, |h| h.overlay.stage == Stage::Count(3)) == Some(true) {
                unsafe { SetTimer(Some(hwnd), TIMER_COUNT, 1000, None) };
            }
        }
        WM_TIMER if wp.0 == TIMER_COUNT => {
            let origin = with(hwnd, |h| h.origin).unwrap_or_default();
            update(hwnd, |o| o.tick(origin));
        }
        // Une autre fenêtre passe devant : on abandonne, comme l'original.
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        WM_RBUTTONUP | WM_CLOSE | WM_DISPLAYCHANGE => finish(hwnd, Outcome::Cancel),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{dump, sample};

    fn overlay(snip: Snip, kind: Kind) -> Overlay {
        let mon = vec![Monitor { rect: R::new(0, 0, 1600, 900), scale: 1.0 }];
        let mut o = Overlay::new(sample(), vec![R::new(200, 120, 1300, 700)], mon, (400, 300), snip, kind).unwrap();
        o.theme = Theme::new(true);
        o
    }
    fn screen(o: &Overlay) -> Image {
        let d = Dib::new(1600, 900).unwrap();
        o.paint(d.dc, d.bounds());
        d.to_image()
    }
    fn drag(o: &mut Overlay, a: Pt, b: Pt) -> Option<Outcome> {
        o.mouse_move(a, false);
        assert_eq!(o.mouse_down(a, false), None);
        o.mouse_move(b, false);
        o.mouse_up()
    }
    fn click(o: &mut Overlay, c: Cmd) -> Option<Outcome> {
        let r = o.button(c);
        assert!(!r.is_empty(), "{c:?} absent");
        let p = (r.x0 + 5, r.y0 + 5);
        o.mouse_move(p, false);
        assert_eq!(o.mouse_down(p, false), Some(c));
        let res = o.run(c);
        o.mouse_up();
        res.unwrap_or(None)
    }

    #[test]
    fn rectangle_exact_et_clic_ignore() {
        let mut o = overlay(Snip::Rect, Kind::Photo);
        assert_eq!(drag(&mut o, (500, 400), (500, 400)), None);
        assert_eq!(drag(&mut o, (500, 400), (101, 151)), Some(Outcome::Take));
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (400, 250));
        assert_eq!(img.px[0], o.ink.base.pixels()[151 * 1600 + 101] & 0xFFFFFF);
    }

    #[test]
    fn fenetre_et_plein_ecran() {
        let mut o = overlay(Snip::Window, Kind::Photo);
        assert_eq!(drag(&mut o, (400, 300), (400, 300)), Some(Outcome::Take));
        assert_eq!(o.sel, Some(R::new(200, 120, 1300, 700)));
        let mut o = overlay(Snip::Rect, Kind::Photo);
        assert_eq!(o.pick_mode(2), Some(Outcome::Take));
        assert_eq!(o.sel, Some(R::new(0, 0, 1600, 900)));
    }

    #[test]
    fn barre_aux_memes_positions() {
        let o = overlay(Snip::Rect, Kind::Photo);
        let b = o.top_bar();
        let (p, mid) = (b.panel.unwrap(), |c: Cmd| b.find(c).map(|b| (b.r.x0 + b.r.x1) / 2).unwrap());
        assert_eq!(p.w(), 370);
        assert_eq!([Cmd::Quick, Cmd::Color, Cmd::TextMode].map(|c| mid(c) - p.x0), [168, 217, 257]);
        dump("1-barre.png", &screen(&o));
    }

    #[test]
    fn forme_libre_masquee() {
        let mut o = overlay(Snip::Free, Kind::Photo);
        o.quick = true;
        o.mouse_down((20, 300), false);
        for p in [(120, 200), (180, 300), (120, 400)] {
            o.mouse_move(p, false);
        }
        assert_eq!(o.mouse_up(), Some(Outcome::Take));
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (161, 201));
        assert_eq!(img.px[0], 0xFFFFFF);
        assert_eq!(img.px[100 * 161 + 100], o.ink.base.pixels()[300 * 1600 + 120] & 0xFFFFFF);
    }

    #[test]
    fn annotation_rapide() {
        let mut o = overlay(Snip::Rect, Kind::Photo);
        o.quick = true;
        assert_eq!(drag(&mut o, (300, 150), (999, 499)), None);
        assert!(o.stage == Stage::Adjust);
        // Le bord droit se déplace, puis un trait et une forme se dessinent dans le cadre.
        drag(&mut o, (1000, 300), (1100, 300));
        assert_eq!(o.sel, Some(R::new(300, 150, 1100, 500)));
        click(&mut o, Cmd::Tool(Tool::Pen));
        drag(&mut o, (400, 200), (600, 200));
        click(&mut o, Cmd::Shapes);
        click(&mut o, Cmd::Tool(Tool::Rect));
        drag(&mut o, (650, 250), (850, 400));
        assert!(o.ink.selected.is_some());
        dump("1-annotation.png", &screen(&o));
        let pen = o.kit.style.pen & 0xFFFFFF;
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (800, 350));
        assert_eq!(img.px[50 * 800 + 200], pen);
        assert_eq!(o.key(VK_Z, true), None);
        assert_eq!(o.key(VK_Z, true), None);
        assert_ne!(o.render().unwrap().px[50 * 800 + 200], pen);
        assert_eq!(o.key(VK_C, true), Some(Outcome::CopyOnly));
    }

    #[test]
    fn pipette_texte_et_enregistrement() {
        let mut o = overlay(Snip::Rect, Kind::Photo);
        click(&mut o, Cmd::Color);
        o.mouse_move((500, 690), false);
        dump("1-couleur.png", &screen(&o));
        assert_eq!(drag(&mut o, (500, 690), (500, 690)), Some(Outcome::Copy("#FFFFFF".into(), "Couleur copiée")));

        click(&mut o, Cmd::Back);
        click(&mut o, Cmd::TextMode);
        assert_eq!(drag(&mut o, (210, 130), (900, 330)), None);
        dump("1-texte.png", &screen(&o));

        let mut o = overlay(Snip::Free, Kind::Video);
        assert_eq!(o.snip, Snip::Rect);
        assert_eq!(drag(&mut o, (210, 150), (900, 530)), None);
        dump("1-video.png", &screen(&o));
        click(&mut o, Cmd::Mic);
        click(&mut o, Cmd::Record);
        assert_eq!(o.tick((0, 0)), None);
        dump("1-rebours.png", &screen(&o));
        assert_eq!(o.tick((0, 0)), None);
        let area = R::new(110, 150, 801, 531);
        assert_eq!(o.tick((-100, 0)), Some(Outcome::Record { area, mic: true, system: true }));
    }

    #[test]
    fn detecteur_d_image() {
        let (card, img) = (R::new(280, 180, 720, 560), R::new(300, 200, 700, 450));
        let mut base = sample();
        for y in 0..900 {
            for x in 0..1600 {
                let v = (x * 31 + y * 17) as u32 % 97 + 80;
                let inside = img.contains((x, y));
                base.pixels_mut()[(y * 1600 + x) as usize] = if inside { v << 16 | (v / 2) << 8 | (200 - v) } else if card.contains((x, y)) { 0xC0C0C0 } else { 0xF0F0F0 };
            }
        }
        let mon = || vec![Monitor { rect: R::new(0, 0, 1600, 900), scale: 1.0 }];
        let mut o = Overlay::new(base, vec![], mon(), (50, 800), Snip::Free, Kind::Photo).unwrap();
        o.theme = Theme::new(true);
        o.quick = false;
        click(&mut o, Cmd::ImageMode);
        o.mouse_move((50, 800), false);
        assert_eq!(o.sel, None);
        o.mouse_move((400, 300), false);
        assert_eq!(o.sel, Some(img));
        o.wheel(true);
        assert_eq!(o.sel, Some(card));
        o.mouse_move((410, 310), false);
        assert_eq!(o.sel, Some(card));
        o.wheel(false);
        assert_eq!(o.sel, Some(img));
        o.wheel(true);
        o.mouse_move((50, 800), false);
        o.mouse_move((400, 300), false);
        assert_eq!(o.sel, Some(img));
        dump("1-image.png", &screen(&o));
        // Un clic qui tremble prend l'image ; hors de toute image, il ne prend rien.
        assert_eq!(drag(&mut o, (50, 800), (52, 801)), None);
        assert_eq!(drag(&mut o, (400, 300), (404, 303)), Some(Outcome::Take));
        let out = o.render().unwrap();
        assert_eq!((out.w, out.h), (400, 250));
        assert!(out.px.iter().all(|p| *p != 0xF0F0F0 && *p != 0xC0C0C0));
        // Un vrai tracé reste possible, et l'annotation rapide s'ouvre sur l'image.
        o.set_kind(Kind::Image);
        assert_eq!(drag(&mut o, (100, 100), (199, 149)), Some(Outcome::Take));
        assert_eq!(o.sel, Some(R::new(100, 100, 200, 150)));
        (o.quick, _) = (true, o.set_kind(Kind::Image));
        assert_eq!(drag(&mut o, (400, 300), (400, 300)), None);
        assert!(o.stage == Stage::Adjust && o.sel == Some(img));
    }

    /// Un redessin partiel doit donner la même image qu'un redessin complet.
    #[test]
    fn redessin_partiel_identique() {
        for (snip, kind, quick) in [
            (Snip::Rect, Kind::Photo, false),
            (Snip::Window, Kind::Photo, false),
            (Snip::Free, Kind::Photo, false),
            (Snip::Rect, Kind::Photo, true),
            (Snip::Rect, Kind::Color, false),
            (Snip::Rect, Kind::Video, false),
            (Snip::Window, Kind::Image, false),
        ] {
            let mut o = overlay(snip, kind);
            o.quick = quick;
            let d = Dib::new(1600, 900).unwrap();
            o.paint(d.dc, d.bounds());
            let bar = o.button(Cmd::Close);
            let pts = [(50, 60), (bar.x0 + 9, bar.y0 + 9), (300, 200), (300, 200), (900, 600), (700, 350), (0, 0), (500, 250)];
            for (i, p) in pts.iter().enumerate() {
                let before = o.dirty();
                match i {
                    3 => _ = o.mouse_down(*p, false),
                    6 if snip == Snip::Rect => _ = o.mouse_up(),
                    6 => {}
                    _ => o.mouse_move(*p, false),
                }
                for r in before.into_iter().chain(o.dirty()) {
                    o.paint(d.dc, r);
                }
                assert!(d.to_image().px == screen(&o).px, "{snip:?} {kind:?} étape {i}");
            }
        }
    }
}
