//! Thème, icônes et barres d'outils communes à tous les écrans.

use std::borrow::Cow;
use crate::gfx::{Font, Gfx, Pt, R, text_width};
use crate::icons::{self as art, Art};
use crate::shapes::NONE;
use std::sync::LazyLock;
use windows::core::w;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: u32,
    pub bar: u32,
    pub card: u32,
    pub sub: u32,
    pub popup: u32,
    pub hover: u32,
    pub button: u32,
    pub line: u32,
    pub ink: u32,
    pub soft: u32,
    pub faint: u32,
    pub accent: u32,
}

impl Theme {
    pub fn new(dark: bool) -> Theme {
        // Couleur d'accentuation de Windows : claire sur fond sombre, foncée sur fond clair.
        static PALETTE: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| {
            crate::install::read_binary(
                w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
                w!("AccentPalette"),
            )
        });
        let accent = |i: usize, default: u32| match PALETTE.as_deref().and_then(|p| p.get(i * 4..i * 4 + 3)) {
            Some(c) => 0xFF000000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32,
            None => default,
        };
        if dark {
            Theme {
                dark,
                bg: 0xFF2B2B2B,
                bar: 0xFF202020,
                card: 0xFF2B2B2B,
                sub: 0xFF262626,
                popup: 0xFF2C2C2C,
                hover: 0xFF3A3A3A,
                button: 0xFF2D2D2D,
                line: 0xFF3C3C3C,
                ink: 0xFFFFFFFF,
                soft: 0xFFC5C5C5,
                faint: 0xFF7A7A7A,
                accent: accent(1, 0xFF4CC2FF),
            }
        } else {
            Theme {
                dark,
                bg: 0xFFE9E9E9,
                bar: 0xFFF3F3F3,
                card: 0xFFFBFBFB,
                sub: 0xFFF6F6F6,
                popup: 0xFFF9F9F9,
                hover: 0xFFE4E4E4,
                button: 0xFFFBFBFB,
                line: 0xFFD8D8D8,
                ink: 0xFF1B1B1B,
                soft: 0xFF5D5D5D,
                faint: 0xFFA0A0A0,
                accent: accent(4, 0xFF005FB8),
            }
        }
    }
    pub fn current() -> Theme {
        let dark = match crate::settings::get().theme {
            1 => false,
            2 => true,
            _ => {
                crate::install::read_dword(
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                    w!("AppsUseLightTheme"),
                ) == Some(0)
            }
        };
        Theme::new(dark)
    }
    /// Texte lisible sur la couleur d'accentuation.
    pub fn on_accent(&self) -> u32 {
        let c = self.accent;
        let lum = (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255);
        if lum > 1280 { 0xFF000000 } else { 0xFFFFFFFF }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Art(&'static Art),
    Timer(u32),
    Pen(u32),
    Marker(u32),
    Shapes,
    /// Rectangle de capture : un cadre et un petit plus.
    SnipRect,
    Rect,
    Ellipse,
    Line,
    Arrow,
    Fill(u32),
    Outline(u32),
    TextScan,
    ImageScan,
    Search,
    QuickMarkup,
    SystemAudio(bool),
    Record,
    Chevron,
}

pub mod glyph {
    use super::Icon;
    use crate::icons as art;
    pub const ADD: Icon = Icon::Art(&art::ADD);
    pub const CAMERA: Icon = Icon::Art(&art::CAMERA);
    pub const VIDEO: Icon = Icon::Art(&art::VIDEO);
    pub const MORE: Icon = Icon::Art(&art::MORE);
    pub const DROPPER: Icon = Icon::Art(&art::DROPPER);
    pub const CROP: Icon = Icon::Art(&art::CROP);
    pub const UNDO: Icon = Icon::Art(&art::UNDO);
    pub const REDO: Icon = Icon::Art(&art::REDO);
    pub const SAVE: Icon = Icon::Art(&art::SAVE);
    pub const COPY: Icon = Icon::Art(&art::COPY);
    pub const SHARE: Icon = Icon::Art(&art::SHARE);
    pub const SETTINGS: Icon = Icon::Art(&art::SETTINGS);
    pub const FOLDER: Icon = Icon::Art(&art::FOLDER);
    pub const PRINT: Icon = Icon::Art(&art::PRINT);
    pub const MIC: Icon = Icon::Art(&art::MIC);
    pub const MIC_OFF: Icon = Icon::Art(&art::MIC_OFF);
    pub const TRASH: Icon = Icon::Art(&art::TRASH);
    pub const EMOJI: Icon = Icon::Art(&art::EMOJI);
    pub const TABLE: Icon = Icon::Art(&art::TABLE);
    pub const REDACT: Icon = Icon::Art(&art::REDACT);
    pub const CHECK: Icon = Icon::Art(&art::CHECK);
    pub const CLOSE: Icon = Icon::Art(&art::CLOSE);
    pub const BACK: Icon = Icon::Art(&art::BACK);
    pub const ZOOM: Icon = Icon::Art(&art::ZOOM);
    pub const PLAY: Icon = Icon::Art(&art::PLAY);
    pub const PAUSE: Icon = Icon::Art(&art::PAUSE);
    pub const STOP: Icon = Icon::Art(&art::STOP);
    pub const ERASER: Icon = Icon::Art(&art::ERASER);
    pub const TOUCH: Icon = Icon::Art(&art::TOUCH);
    pub const PAINT: Icon = Icon::Art(&art::PAINT);
    pub const TRIM: Icon = Icon::Art(&art::TRIM);
    pub const CHEVRON: Icon = Icon::Chevron;
    pub const FIT: Icon = Icon::Art(&art::FIT);
    pub const SPEAKER: Icon = Icon::Art(&art::SPEAKER);
    pub const IMAGE: Icon = Icon::Art(&art::IMAGE);
    pub const SNIP_RECT: Icon = Icon::SnipRect;
    pub const SNIP_WINDOW: Icon = Icon::Art(&art::SNIP_WINDOW);
    pub const SNIP_SCREEN: Icon = Icon::Art(&art::SNIP_SCREEN);
    pub const SNIP_FREE: Icon = Icon::Art(&art::SNIP_FREE);
    pub const ASK: Icon = Icon::Art(&art::ASK);
    pub const WINDOWS: Icon = Icon::Art(&art::WINDOWS);
    pub const KEYBOARD: Icon = Icon::Art(&art::KEYBOARD);
    pub const SYNC: Icon = Icon::Art(&art::SYNC);
    pub const INFO: Icon = Icon::Art(&art::INFO);
    pub const POWER: Icon = Icon::Art(&art::POWER);
    pub const DOWNLOAD: Icon = Icon::Art(&art::DOWNLOAD);
    pub const GLOBE: Icon = Icon::Art(&art::GLOBE);
}

pub fn draw_icon(g: &Gfx, icon: Icon, cx: f32, cy: f32, s: f32, ink: u32) {
    let art = |a: &'static Art| g.art(a, cx, cy, 20.0 * s, ink);
    // Les traits droits passent au milieu d'un pixel, sinon ils s'étalent sur deux.
    let (ox, oy, width) = (cx.floor(), cy.floor(), s.round().max(1.0));
    let snap = |v: f32| if width % 2.0 == 1.0 { (v * s).floor() + 0.5 } else { (v * s).round() };
    let at = |p: &(f32, f32)| (ox + snap(p.0), oy + snap(p.1));
    let line = |pts: &[(f32, f32)]| g.lines(&pts.iter().map(at).collect::<Vec<_>>(), ink, width);
    let poly = |pts: &[(f32, f32)], c: u32| g.fill_poly(&pts.iter().map(at).collect::<Vec<_>>(), c);
    match icon {
        Icon::Art(a) => art(a),
        Icon::Timer(0) => art(&art::TIMER_OFF),
        Icon::Timer(3) => art(&art::TIMER_3),
        Icon::Timer(10) => art(&art::TIMER_10),
        Icon::Timer(n) => {
            art(&art::TIMER_BODY);
            g.text_centered(&n.to_string(), cx + 6.0 * s, cy + 4.0 * s, Font::Ui, 11.0 * s, ink);
        }
        Icon::Pen(c) => {
            poly(&[(-3.0, 1.0), (3.0, 1.0), (0.0, 7.0)], c);
            line(&[(-6.0, -7.0), (-6.0, -4.0), (0.0, 7.0), (6.0, -4.0), (6.0, -7.0)]);
            line(&[(-6.0, -4.0), (6.0, -4.0)]);
        }
        Icon::Marker(c) => {
            let edge = [(-7.0, -7.0), (-7.0, -2.0), (-4.0, 1.0), (-4.0, 7.0), (4.0, 4.0), (4.0, 1.0), (7.0, -2.0), (7.0, -7.0), (-7.0, -7.0)];
            poly(&edge, c);
            line(&edge);
            line(&[(-7.0, -2.0), (7.0, -2.0)]);
        }
        Icon::SnipRect => {
            line(&[(3.0, 6.0), (-7.0, 6.0), (-8.0, 5.0), (-8.0, -6.0), (-7.0, -7.0), (7.0, -7.0), (8.0, -6.0), (8.0, 1.0)]);
            line(&[(4.0, 5.0), (8.0, 5.0)]);
            line(&[(6.0, 3.0), (6.0, 7.0)]);
        }
        Icon::Shapes => art(&art::SHAPES),
        Icon::Rect => art(&art::SQUARE),
        Icon::Ellipse => art(&art::CIRCLE),
        Icon::Line => line(&[(-7.0, -7.0), (7.0, 7.0)]),
        Icon::Arrow => art(&art::ARROW),
        Icon::Fill(NONE) | Icon::Outline(NONE) => art(&art::NONE),
        Icon::Fill(c) => {
            g.disc(cx, cy, 8.0 * s, ink);
            g.disc(cx, cy, 7.0 * s, c | 0xFF000000);
        }
        Icon::Outline(c) => {
            g.disc(cx, cy, 8.0 * s, ink);
            g.disc(cx, cy, 7.0 * s, c | 0xFF000000);
            g.disc(cx, cy, 3.0 * s, 0xFF202020);
        }
        Icon::TextScan => art(&art::TEXT_SCAN),
        Icon::ImageScan => art(&art::IMAGE_SCAN),
        Icon::Search => art(&art::SEARCH),
        Icon::QuickMarkup => art(&art::QUICK_MARKUP),
        Icon::SystemAudio(on) => art(if on { &art::SOUND } else { &art::SOUND_OFF }),
        Icon::Record => art(&art::RECORD),
        Icon::Chevron => {
            // Sept pixels de large et trois et demi de haut, quelle que soit la place.
            let d = (3.5 * s.max(1.0)).round();
            let (x, y) = (ox + 0.5, oy - (d / 2.0).floor() + 0.5);
            g.lines(&[(x - d, y), (x, y + d), (x + d, y)], ink, 1.1 * s.max(1.0));
        }
    }
}

// ---- Barres de boutons ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    Plain,
    /// Bouton rempli, sans mise en avant.
    Filled,
    Accent,
    /// Moitié d'un sélecteur photo / vidéo.
    Segment,
}

#[derive(Clone, Debug)]
pub struct Btn<C> {
    pub id: C,
    pub r: R,
    pub icon: Option<Icon>,
    pub text: String,
    pub chevron: bool,
    pub look: Look,
    pub on: bool,
    /// Petit chevron sous l'icône : un second clic ouvre les réglages.
    pub more: bool,
    pub enabled: bool,
    pub tip: Cow<'static, str>,
}

/// Rangée de boutons posés de gauche à droite.
pub struct Bar<C> {
    pub btns: Vec<Btn<C>>,
    seps: Vec<R>,
    segment: Option<R>,
    pub panel: Option<R>,
    pub x: f32,
    y: f32,
    s: f32,
}

pub const TEXT: f32 = 14.0;

impl<C: Copy + PartialEq> Bar<C> {
    /// `x`, `y` : position du premier bouton, en pixels réels.
    pub fn new(x: f32, y: f32, s: f32) -> Bar<C> {
        Bar { btns: vec![], seps: vec![], segment: None, panel: None, x, y, s }
    }
    fn push(&mut self, id: C, w: f32, icon: Option<Icon>, tip: impl Into<Cow<'static, str>>) -> &mut Btn<C> {
        let (x, y) = (self.x.round() as i32, self.y.round() as i32);
        let r = R::xywh(x, y, (w * self.s).round() as i32, (32.0 * self.s).round() as i32);
        self.x += (w + 8.0) * self.s;
        let btn = Btn { id, r, icon, text: String::new(), chevron: false, look: Look::Plain, on: false, more: false, enabled: true, tip: tip.into() };
        self.btns.push(btn);
        self.btns.last_mut().unwrap()
    }
    pub fn icon(&mut self, id: C, icon: Icon, tip: impl Into<Cow<'static, str>>) -> &mut Btn<C> {
        self.push(id, 32.0, Some(icon), tip)
    }
    pub fn dropdown(&mut self, id: C, icon: Icon, tip: impl Into<Cow<'static, str>>) -> &mut Btn<C> {
        let b = self.push(id, 52.0, Some(icon), tip);
        b.chevron = true;
        b
    }
    pub fn label(&mut self, id: C, icon: Option<Icon>, text: &str, chevron: bool, tip: impl Into<Cow<'static, str>>) -> &mut Btn<C> {
        let text_w = text_width(text, Font::Ui, TEXT);
        let w = 24.0 + text_w + if icon.is_some() { 24.0 } else { 0.0 } + if chevron { 18.0 } else { 0.0 };
        let b = self.push(id, w, icon, tip);
        b.text = text.into();
        b.chevron = chevron;
        b
    }
    pub fn segments(&mut self, a: (C, Icon, &'static str), b: (C, Icon, &'static str), second: bool) {
        let start = self.x.round() as i32;
        for (i, (id, icon, tip)) in [a, b].into_iter().enumerate() {
            let btn = self.push(id, 38.0, Some(icon), tip);
            btn.look = Look::Segment;
            btn.on = (i == 1) == second;
            self.x -= 8.0 * self.s;
        }
        let last = self.btns.last().unwrap().r;
        self.segment = Some(R::new(start, last.y0, last.x1, last.y1));
        self.x += 8.0 * self.s;
    }
    pub fn gap(&mut self, w: f32) {
        self.x += w * self.s;
    }
    pub fn sep(&mut self) {
        let (x, y) = (self.x.round() as i32, self.y);
        self.seps.push(R::new(x, (y + 4.0 * self.s) as i32, x + 1, (y + 28.0 * self.s) as i32));
        self.x += 9.0 * self.s;
    }
    /// Fin du dernier élément, sans l'espace qui suit.
    pub fn end(&self) -> f32 {
        self.x - 8.0 * self.s
    }
    /// Entoure les boutons d'un panneau, puis centre l'ensemble sur `cx`.
    pub fn float(&mut self, cx: f32, within: &R) {
        let first = self.btns.first().map_or(self.x, |b| b.r.x0 as f32);
        let p = 8.0 * self.s;
        let panel = R::new((first - p) as i32, (self.y - p) as i32, self.x as i32, (self.y + 32.0 * self.s + p) as i32);
        let dx = (cx - (panel.x0 + panel.x1) as f32 / 2.0).round() as i32;
        let to = panel.offset(dx, 0).shifted_into(within);
        self.shift(to.x0 - panel.x0, to.y0 - panel.y0);
        self.panel = Some(to);
    }
    pub fn shift(&mut self, dx: i32, dy: i32) {
        self.btns.iter_mut().for_each(|b| b.r = b.r.offset(dx, dy));
        self.seps.iter_mut().for_each(|r| *r = r.offset(dx, dy));
        self.segment = self.segment.map(|r| r.offset(dx, dy));
        self.x += dx as f32;
    }
    /// Ajoute une barre voisine : le tout se dessine et se clique ensemble.
    pub fn merge(&mut self, o: Bar<C>) {
        self.btns.extend(o.btns);
        self.seps.extend(o.seps);
        self.segment = self.segment.or(o.segment);
    }
    pub fn hit(&self, p: Pt) -> Option<C> {
        self.btns.iter().find(|b| b.enabled && b.r.contains(p)).map(|b| b.id)
    }
    pub fn find(&self, id: C) -> Option<&Btn<C>> {
        self.btns.iter().find(|b| b.id == id)
    }

    pub fn draw(&self, g: &Gfx, t: &Theme, hover: Option<C>) {
        let s = self.s;
        if let Some(p) = self.panel {
            g.round(p, 8.0 * s, if t.dark { 0xFF202020 } else { t.popup });
            g.round_line(p, 8.0 * s, t.line);
        }
        for r in &self.seps {
            g.fill(*r, t.line);
        }
        if let Some(r) = self.segment {
            g.round_line(r, 5.0 * s, t.line);
        }
        for b in &self.btns {
            self.draw_btn(g, t, b, hover == Some(b.id));
        }
    }

    fn draw_btn(&self, g: &Gfx, t: &Theme, b: &Btn<C>, hover: bool) {
        let (r, s) = (b.r, self.s);
        let mix = |c: u32| if hover { shade(c, t.dark) } else { c };
        let back = match b.look {
            Look::Accent => Some(mix(t.accent)),
            Look::Filled => Some(mix(t.button)),
            _ if b.on || hover && b.enabled => Some(t.hover),
            _ => None,
        };
        if let Some(c) = back {
            g.round(r, 4.0 * s, if b.enabled { c } else { t.button });
            if b.look != Look::Accent && (b.on || b.look == Look::Filled) {
                g.round_line(r, 4.0 * s, if b.on { t.faint } else { t.line });
            }
        }
        let ink = match b.look {
            _ if !b.enabled => t.faint,
            Look::Accent => t.on_accent(),
            _ => t.ink,
        };
        let cy = (r.y0 + r.y1) as f32 / 2.0;
        let mid = (r.x0 + r.x1) as f32 / 2.0;
        let simple = b.text.is_empty() && !b.chevron;
        let mut x = r.x0 as f32 + 12.0 * s;
        if let Some(i) = b.icon {
            let at = if simple { mid } else { x + 8.0 * s };
            let lift = if b.more && b.on { 3.0 * s } else { 0.0 };
            draw_icon(g, i, at, cy - lift, s, ink);
            x += 24.0 * s;
        }
        if !b.text.is_empty() {
            let h = g.measure(&b.text, Font::Ui, TEXT * s).1;
            g.text(&b.text, x, cy - h / 2.0, Font::Ui, TEXT * s, ink);
        }
        if b.chevron {
            draw_icon(g, glyph::CHEVRON, r.x1 as f32 - 14.0 * s, cy, s, ink);
        }
        if b.more && b.on {
            draw_icon(g, glyph::CHEVRON, mid, r.y1 as f32 - 5.0 * s, s, ink);
        }
        if b.look == Look::Segment && b.on {
            let (w, h) = ((8.0 * s) as i32, (3.0 * s) as i32);
            g.round(R::new(mid as i32 - w, r.y1 - h, mid as i32 + w, r.y1), 1.5 * s, t.accent);
        }
    }

    pub fn tip(&self, g: &Gfx, t: &Theme, hover: Option<C>, within: &R) {
        if let Some(b) = hover.and_then(|h| self.find(h)).filter(|b| !b.tip.is_empty()) {
            let s = self.s;
            let w = (g.measure(&b.tip, Font::Ui, 12.0 * s).0 + 18.0 * s) as i32;
            tooltip(g, t, &b.tip, ((b.r.x0 + b.r.x1 - w) / 2, b.r.y1 + (12.0 * s) as i32), s, within);
        }
    }
}

/// Teinte de survol.
pub fn shade(c: u32, lighter: bool) -> u32 {
    let f = |shift: u32| {
        let v = c >> shift & 255;
        (if lighter { v + (255 - v) / 10 } else { v * 9 / 10 }) << shift
    };
    0xFF000000 | f(16) | f(8) | f(0)
}

pub fn tooltip(g: &Gfx, t: &Theme, text: &str, at: Pt, s: f32, within: &R) {
    let (w, h) = g.measure(text, Font::Ui, 12.0 * s);
    let r = R::xywh(at.0, at.1, (w + 18.0 * s) as i32, (h + 13.0 * s) as i32).shifted_into(within);
    g.round(r, 4.0 * s, t.popup);
    g.round_line(r, 4.0 * s, t.line);
    g.text(text, r.x0 as f32 + 9.0 * s, r.y0 as f32 + 6.0 * s, Font::Ui, 12.0 * s, t.ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Dib;

    /// Un trait droit doit remplir un pixel entier, pas deux à moitié.
    #[test]
    fn traits_nets() {
        for s in [1.0, 0.8] {
            let d = Dib::new(48, 48).unwrap();
            let g = Gfx::new(d.dc);
            g.fill(d.bounds(), 0xFF000000);
            draw_icon(&g, glyph::ADD, 24.0, 24.0, s, 0xFFFFFFFF);
            g.flush();
            let full = d.pixels().iter().filter(|p| **p & 0xFFFFFF == 0xFFFFFF).count();
            let half = d.pixels().iter().filter(|p| (0x404040..0xD0D0D0).contains(&(**p & 0xFFFFFF))).count();
            assert!(full >= 20 && half * 2 < full, "échelle {s} : {full} pleins, {half} gris");
        }
    }

    #[test]
    fn dessin_rapide() {
        let d = Dib::new(400, 60).unwrap();
        let g = Gfx::new(d.dc);
        for round in 0..2 {
            let t = std::time::Instant::now();
            (0..100).for_each(|i| draw_icon(&g, glyph::SAVE, 20.0 + (i % 9) as f32 * 40.0, 20.0, 1.0, 0xFFFFFFFF));
            let icons = t.elapsed() / 100;
            let t = std::time::Instant::now();
            (0..100).for_each(|_| g.text("Nouveau", 20.0, 20.0, Font::Ui, 14.0, 0xFFFFFFFF));
            let text = t.elapsed() / 100;
            let t = std::time::Instant::now();
            (0..100).for_each(|_| _ = g.measure("Nouveau", Font::Ui, 14.0));
            eprintln!("passe {round} : icône {icons:?}, texte {text:?}, mesure {:?}", t.elapsed() / 100);
        }
    }

    #[test]
    fn planche() {
        let icons = [
            glyph::ADD, glyph::CAMERA, glyph::VIDEO, glyph::MORE, glyph::DROPPER, glyph::CROP, glyph::UNDO, glyph::REDO,
            glyph::SAVE, glyph::COPY, glyph::SHARE, glyph::SETTINGS, glyph::FOLDER, glyph::PRINT, glyph::MIC, glyph::MIC_OFF,
            glyph::TRASH, glyph::EMOJI, glyph::TABLE, glyph::REDACT, glyph::CHECK, glyph::CLOSE, glyph::BACK, glyph::ZOOM,
            glyph::PLAY, glyph::PAUSE, glyph::STOP, glyph::ERASER, glyph::TOUCH, glyph::PAINT, glyph::TRIM, glyph::CHEVRON,
            glyph::FIT, glyph::SPEAKER, glyph::IMAGE, glyph::SNIP_RECT, glyph::SNIP_WINDOW, glyph::SNIP_SCREEN,
            glyph::SNIP_FREE, glyph::ASK, glyph::WINDOWS, glyph::KEYBOARD, glyph::SYNC, glyph::INFO, glyph::POWER,
            glyph::DOWNLOAD, glyph::GLOBE, Icon::Timer(0), Icon::Timer(3), Icon::Timer(5), Icon::Timer(10),
            Icon::Pen(0xFFE81224), Icon::Marker(0xFFFFE600), Icon::Shapes, Icon::Rect, Icon::Ellipse, Icon::Line, Icon::Arrow,
            Icon::Fill(NONE), Icon::Fill(0xFF00AAFF), Icon::Outline(0xFFE81224), Icon::TextScan, Icon::ImageScan, Icon::Search,
            Icon::QuickMarkup, Icon::SystemAudio(true), Icon::SystemAudio(false), Icon::Record,
        ];
        let d = Dib::new(560, 700).unwrap();
        let (g, t) = (Gfx::new(d.dc), Theme::new(true));
        g.fill(d.bounds(), t.bar);
        let start = std::time::Instant::now();
        let mut y = 0.0;
        for s in [1.0f32, 1.25, 1.5] {
            for (i, icon) in icons.iter().enumerate() {
                let (c, r) = ((i % 17) as f32, (i / 17) as f32);
                draw_icon(&g, *icon, c * 32.0 + 16.0, y + (r + 0.5) * 32.0 * s, s, t.ink);
            }
            y += 4.0 * 32.0 * s;
            for (size, font) in [(12.0, Font::Ui), (14.0, Font::Ui), (14.0, Font::Semi)] {
                g.text("Enregistrer automatiquement les captures d'écran", 10.0, y, font, size * s, t.ink);
                y += 20.0 * s;
            }
        }
        g.flush();
        eprintln!("planche : {:?}", start.elapsed());
        crate::editor::tests::dump("planche.png", &d.to_image());
    }
}
