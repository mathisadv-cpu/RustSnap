//! Thème, icônes et barres d'outils communes à tous les écrans.

use crate::gfx::{Font, Gfx, Pt, R, text_width};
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
    Glyph(&'static str),
    Timer(u32),
    Pen(u32),
    Marker(u32),
    Shapes,
    Rect,
    Ellipse,
    Line,
    Arrow,
    Fill(u32),
    Outline(u32),
    TextScan,
    Search,
    QuickMarkup,
    SystemAudio(bool),
    Record,
}

pub mod glyph {
    use super::Icon;
    const fn g(s: &'static str) -> Icon {
        Icon::Glyph(s)
    }
    pub const ADD: Icon = g("\u{E710}");
    pub const CAMERA: Icon = g("\u{E722}");
    pub const VIDEO: Icon = g("\u{E714}");
    pub const MORE: Icon = g("\u{E712}");
    pub const DROPPER: Icon = g("\u{EF3C}");
    pub const CROP: Icon = g("\u{E7A8}");
    pub const UNDO: Icon = g("\u{E7A7}");
    pub const REDO: Icon = g("\u{E7A6}");
    pub const SAVE: Icon = g("\u{E74E}");
    pub const COPY: Icon = g("\u{E8C8}");
    pub const SHARE: Icon = g("\u{E72D}");
    pub const SETTINGS: Icon = g("\u{E713}");
    pub const FOLDER: Icon = g("\u{E838}");
    pub const PRINT: Icon = g("\u{E749}");
    pub const MIC: Icon = g("\u{E720}");
    pub const MIC_OFF: Icon = g("\u{F781}");
    pub const TRASH: Icon = g("\u{E74D}");
    pub const EMOJI: Icon = g("\u{E76E}");
    pub const TABLE: Icon = g("\u{E80A}");
    pub const REDACT: Icon = g("\u{E932}");
    pub const CHECK: Icon = g("\u{E73E}");
    pub const CLOSE: Icon = g("\u{E711}");
    pub const BACK: Icon = g("\u{E72B}");
    pub const ZOOM: Icon = g("\u{E8A3}");
    pub const PLAY: Icon = g("\u{E768}");
    pub const PAUSE: Icon = g("\u{E769}");
    pub const STOP: Icon = g("\u{E71A}");
    pub const ERASER: Icon = g("\u{E75C}");
    pub const TOUCH: Icon = g("\u{ED5F}");
    pub const PAINT: Icon = g("\u{E790}");
    pub const TRIM: Icon = g("\u{E8C6}");
    pub const CHEVRON: Icon = g("\u{E70D}");
    pub const FIT: Icon = g("\u{E9A6}");
    pub const SPEAKER: Icon = g("\u{E767}");
    pub const IMAGE: Icon = g("\u{E91B}");
}

pub fn draw_icon(g: &Gfx, icon: Icon, cx: f32, cy: f32, s: f32, ink: u32) {
    let line = |pts: &[(f32, f32)]| {
        let pts: Vec<_> = pts.iter().map(|p| (cx + p.0 * s, cy + p.1 * s)).collect();
        g.lines(&pts, ink, 1.2 * s);
    };
    let glyph = |c: &str| g.text_centered(c, cx, cy, Font::Icons, 16.0 * s, ink);
    let poly = |pts: &[(f32, f32)], c: u32| {
        let pts: Vec<_> = pts.iter().map(|p| (cx + p.0 * s, cy + p.1 * s)).collect();
        g.fill_poly(&pts, c);
    };
    // Quatre coins, pour les icônes d'analyse.
    let corners = || {
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            line(&[(7.0 * x, 3.5 * y), (7.0 * x, 6.0 * y), (6.0 * x, 7.0 * y), (3.5 * x, 7.0 * y)]);
        }
    };
    match icon {
        Icon::Glyph(c) => glyph(c),
        Icon::Timer(0) => {
            glyph("\u{E916}");
            line(&[(-7.5, -7.5), (7.5, 7.5)]);
        }
        Icon::Timer(n) => {
            glyph("\u{E916}");
            let label = n.to_string();
            let (w, r) = (text_width(&label, Font::Semi, 9.0 * s), 5.0 * s);
            let at = R::new((cx + r - w / 2.0) as i32 - 1, (cy + 1.0 * s) as i32, (cx + r + w / 2.0) as i32 + 2, (cy + 9.0 * s) as i32);
            // Le chiffre remplace le bas du cadran.
            g.erase(at);
            g.text_centered(&label, cx + r, cy + r, Font::Semi, 9.0 * s, ink);
        }
        Icon::Pen(c) => {
            poly(&[(-3.2, 1.5), (3.2, 1.5), (0.0, 7.5)], c);
            line(&[(-6.0, -6.5), (-6.0, -4.0), (0.0, 7.5), (6.0, -4.0), (6.0, -6.5)]);
            line(&[(-6.0, -4.0), (6.0, -4.0)]);
        }
        Icon::Marker(c) => {
            poly(&[(-6.5, -7.0), (6.5, -7.0), (6.5, -1.5), (3.5, 1.5), (3.5, 5.0), (-3.5, 7.5), (-3.5, 1.5), (-6.5, -1.5)], c);
            line(&[(-6.5, -7.0), (-6.5, -1.5), (-3.5, 1.5), (-3.5, 7.5), (3.5, 5.0), (3.5, 1.5), (6.5, -1.5), (6.5, -7.0)]);
            line(&[(-6.5, -2.0), (6.5, -2.0)]);
        }
        Icon::Shapes => {
            let (r, b) = (4.8 * s, 1.2 * s);
            g.ellipse(cx - 7.5 * s, cy - 7.5 * s, 2.0 * r, 2.0 * r, ink, b);
            let at = R::new((cx - 2.5 * s) as i32, (cy - 1.5 * s) as i32, (cx + 7.5 * s) as i32, (cy + 7.5 * s) as i32);
            g.erase(at);
            g.round_line(at, 2.0 * s, ink);
        }
        Icon::Rect => {
            let d = 6.5 * s;
            g.round_line(R::new((cx - d) as i32, (cy - d) as i32, (cx + d) as i32, (cy + d) as i32), 1.5 * s, ink);
        }
        Icon::Ellipse => g.ellipse(cx - 7.0 * s, cy - 7.0 * s, 14.0 * s, 14.0 * s, ink, 1.2 * s),
        Icon::Line => line(&[(-7.0, -7.0), (7.0, 7.0)]),
        Icon::Arrow => {
            line(&[(7.0, 7.0), (-6.5, -6.5)]);
            line(&[(-6.5, 2.0), (-6.5, -6.5), (2.0, -6.5)]);
        }
        Icon::Fill(NONE) | Icon::Outline(NONE) => {
            g.ellipse(cx - 7.0 * s, cy - 7.0 * s, 14.0 * s, 14.0 * s, ink, 1.2 * s);
            line(&[(-4.9, 4.9), (4.9, -4.9)]);
        }
        Icon::Fill(c) => {
            g.disc(cx, cy, 8.0 * s, ink);
            g.disc(cx, cy, 7.0 * s, c | 0xFF000000);
        }
        Icon::Outline(c) => {
            g.ellipse(cx - 7.0 * s, cy - 7.0 * s, 14.0 * s, 14.0 * s, ink, 1.0 * s);
            g.ellipse(cx - 4.5 * s, cy - 4.5 * s, 9.0 * s, 9.0 * s, c | 0xFF000000, 4.0 * s);
        }
        Icon::TextScan => {
            corners();
            line(&[(-4.0, -3.0), (2.0, -3.0)]);
            line(&[(-4.0, 0.0), (4.0, 0.0)]);
            line(&[(-4.0, 3.0), (2.0, 3.0)]);
        }
        Icon::Search => {
            corners();
            g.ellipse(cx - 2.6 * s, cy - 2.6 * s, 5.2 * s, 5.2 * s, ink, 1.2 * s);
        }
        Icon::QuickMarkup => {
            line(&[(6.0, -1.5), (6.0, -4.5), (4.5, -6.5), (-5.5, -6.5), (-7.0, -4.5), (-7.0, 4.5), (-5.5, 6.5), (-2.0, 6.5)]);
            line(&[(-6.5, 5.0), (-1.5, 0.0), (0.5, 1.5)]);
            line(&[(1.0, 7.5), (1.5, 5.0), (6.0, 0.5), (8.0, 2.5), (3.5, 7.0), (1.0, 7.5)]);
            g.disc(cx + 2.5 * s, cy - 3.2 * s, 1.2 * s, ink);
        }
        Icon::SystemAudio(on) => {
            line(&[(1.0, 4.5), (-7.5, 4.5), (-7.5, -6.5), (7.5, -6.5), (7.5, -1.0)]);
            line(&[(-4.0, 7.5), (1.0, 7.5)]);
            line(&[(3.0, 3.0), (4.5, 3.0), (6.5, 1.0), (6.5, 8.0), (4.5, 6.0), (3.0, 6.0), (3.0, 3.0)]);
            if on {
                line(&[(8.5, 2.5), (9.3, 4.5), (8.5, 6.5)]);
            } else {
                line(&[(-8.5, -8.5), (8.5, 8.5)]);
            }
        }
        Icon::Record => {
            g.ellipse(cx - 7.0 * s, cy - 7.0 * s, 14.0 * s, 14.0 * s, ink, 1.2 * s);
            g.disc(cx, cy, 5.0 * s, ink);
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
    pub tip: &'static str,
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
    fn push(&mut self, id: C, w: f32, icon: Option<Icon>, tip: &'static str) -> &mut Btn<C> {
        let (x, y) = (self.x.round() as i32, self.y.round() as i32);
        let r = R::xywh(x, y, (w * self.s).round() as i32, (32.0 * self.s).round() as i32);
        self.x += (w + 8.0) * self.s;
        let btn = Btn { id, r, icon, text: String::new(), chevron: false, look: Look::Plain, on: false, more: false, enabled: true, tip };
        self.btns.push(btn);
        self.btns.last_mut().unwrap()
    }
    pub fn icon(&mut self, id: C, icon: Icon, tip: &'static str) -> &mut Btn<C> {
        self.push(id, 32.0, Some(icon), tip)
    }
    pub fn dropdown(&mut self, id: C, icon: Icon, tip: &'static str) -> &mut Btn<C> {
        let b = self.push(id, 52.0, Some(icon), tip);
        b.chevron = true;
        b
    }
    pub fn label(&mut self, id: C, icon: Option<Icon>, text: &str, chevron: bool, tip: &'static str) -> &mut Btn<C> {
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
            g.text_centered("\u{E70D}", r.x1 as f32 - 14.0 * s, cy, Font::Icons, 9.0 * s, ink);
        }
        if b.more && b.on {
            g.text_centered("\u{E70D}", mid, r.y1 as f32 - 5.0 * s, Font::Icons, 8.0 * s, ink);
        }
        if b.look == Look::Segment && b.on {
            let (w, h) = ((8.0 * s) as i32, (3.0 * s) as i32);
            g.round(R::new(mid as i32 - w, r.y1 - h, mid as i32 + w, r.y1), 1.5 * s, t.accent);
        }
    }

    pub fn tip(&self, g: &Gfx, t: &Theme, hover: Option<C>, within: &R) {
        if let Some(b) = hover.and_then(|h| self.find(h)).filter(|b| !b.tip.is_empty()) {
            let s = self.s;
            let w = (g.measure(b.tip, Font::Ui, 12.0 * s).0 + 18.0 * s) as i32;
            tooltip(g, t, b.tip, ((b.r.x0 + b.r.x1 - w) / 2, b.r.y1 + (12.0 * s) as i32), s, within);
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
