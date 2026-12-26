//! Commandes, outils d'annotation et cadres ajustables partagés par la barre de capture et la fenêtre.

use crate::gfx::{Gfx, Pt, R};
use crate::popup::{self, Emojis, Palette, Place, item};
use crate::shapes::{COLORS, Style, Tool, shape_colors};
use crate::ui::{Bar, Icon, glyph};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snip {
    Rect,
    Window,
    Screen,
    Free,
}

pub const SNIPS: [(Snip, Icon, &str); 4] = [
    (Snip::Rect, Icon::Glyph("\u{F407}"), "Rectangle"),
    (Snip::Window, Icon::Glyph("\u{F7ED}"), "Fenêtre"),
    (Snip::Screen, Icon::Glyph("\u{E9A6}"), "Plein écran"),
    (Snip::Free, Icon::Glyph("\u{F408}"), "Forme libre"),
];

impl Snip {
    pub fn index(self) -> usize {
        SNIPS.iter().position(|s| s.0 == self).unwrap()
    }
    pub fn from_index(i: usize) -> Snip {
        SNIPS[i.min(3)].0
    }
    /// On ne filme que des rectangles et des fenêtres.
    pub fn for_video(self) -> Snip {
        if self == Snip::Window { self } else { Snip::Rect }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    // Capture
    New,
    Photo,
    Video,
    Mode,
    Delay,
    Quick,
    Color,
    TextMode,
    Close,
    Back,
    Format,
    TextOptions,
    Take,
    TakeMenu,
    Trash,
    Record,
    Mic,
    MicMenu,
    System,
    // Annotations
    Tool(Tool),
    Shapes,
    Emoji,
    Fill,
    Outline,
    Undo,
    Redo,
    // Image
    Crop,
    Apply,
    Dismiss,
    Zoom,
    Scan,
    CopyAll,
    CopyTable,
    Redact,
    RedactMenu,
    Paint,
    Save,
    Copy,
    Share,
    Search,
    Print,
    Open,
    Touch,
    More,
    Settings,
    // Vidéo
    Play,
    Trim,
    Gif,
    Folder,
    /// Ligne de la page des paramètres.
    Row(usize),
}

pub struct Kit {
    pub tool: Option<Tool>,
    /// Barre des formes visible.
    pub shapes: bool,
    pub style: Style,
}

/// Ce que l'utilisateur a choisi dans un menu d'outil.
pub enum Picked {
    Nothing,
    Emoji(&'static str),
    Restyle,
    ClearInk,
}

impl Kit {
    pub fn new() -> Kit {
        Kit { tool: None, shapes: false, style: crate::settings::get().ink }
    }

    pub fn buttons(&self, b: &mut Bar<Cmd>) {
        let tools = [
            (Tool::Pen, Icon::Pen(self.style.pen), "Stylo"),
            (Tool::Marker, Icon::Marker(self.style.marker), "Surligneur"),
            (Tool::Eraser, glyph::ERASER, "Gomme"),
        ];
        for (t, icon, tip) in tools {
            let btn = b.icon(Cmd::Tool(t), icon, tip);
            btn.on = self.tool == Some(t);
            btn.more = true;
        }
        b.icon(Cmd::Shapes, Icon::Shapes, "Formes").on = self.shapes;
    }

    pub fn shapes_bar(&self, y: f32, s: f32) -> Bar<Cmd> {
        let mut b = Bar::new(0.0, y, s);
        b.icon(Cmd::Emoji, glyph::EMOJI, "Émojis");
        b.sep();
        let shapes = [
            (Tool::Rect, Icon::Rect, "Rectangle"),
            (Tool::Ellipse, Icon::Ellipse, "Cercle"),
            (Tool::Line, Icon::Line, "Ligne"),
            (Tool::Arrow, Icon::Arrow, "Flèche"),
        ];
        for (t, icon, tip) in shapes {
            b.icon(Cmd::Tool(t), icon, tip).on = self.tool == Some(t);
        }
        b.sep();
        b.label(Cmd::Fill, Some(Icon::Fill(self.style.fill)), "Remplir", true, "Remplissage de la forme");
        b.label(Cmd::Outline, Some(Icon::Outline(self.style.outline)), "Contour", true, "Contour de la forme");
        b
    }

    /// Traite un clic sur un outil. `true` : il faut ouvrir le menu de l'outil.
    pub fn click(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Tool(t) if self.tool == Some(t) => {
                if t.is_shape() {
                    self.tool = None;
                }
                !t.is_shape()
            }
            Cmd::Tool(t) => {
                self.tool = Some(t);
                self.shapes &= t.is_shape();
                false
            }
            Cmd::Shapes => {
                self.shapes = !self.shapes;
                self.tool = None;
                false
            }
            _ => matches!(c, Cmd::Emoji | Cmd::Fill | Cmd::Outline),
        }
    }
}

/// Ouvre le menu d'un outil. À appeler hors de tout emprunt d'état.
pub fn tool_popup(hwnd: HWND, c: Cmd, anchor: R, style: &mut Style, s: f32) -> Picked {
    let place = Place::Below(anchor);
    let old = *style;
    match c {
        Cmd::Tool(Tool::Pen) => {
            let mut p = Palette::new(COLORS.to_vec(), style.pen, false, Some((style.pen_width, 1.0, 60.0)), s);
            popup::run(hwnd, place, &mut p);
            (style.pen, style.pen_width) = (p.color, p.size.unwrap().0);
        }
        Cmd::Tool(Tool::Marker) => {
            let size = Some((style.marker_width, 12.0, 60.0));
            let mut p = Palette::new(popup::marker_colors(), style.marker, false, size, s);
            popup::run(hwnd, place, &mut p);
            (style.marker, style.marker_width) = (p.color, p.size.unwrap().0);
        }
        Cmd::Tool(Tool::Eraser) => {
            let items = vec![item(Some(glyph::TRASH), "Effacer toutes les entrées manuscrites", "")];
            return popup::menu(hwnd, place, items, s).map_or(Picked::Nothing, |_| Picked::ClearInk);
        }
        Cmd::Fill => {
            let mut p = Palette::new(shape_colors(), style.fill, true, None, s);
            popup::run(hwnd, place, &mut p);
            style.fill = p.color;
        }
        Cmd::Outline => {
            let size = Some((style.outline_width, 1.0, 60.0));
            let mut p = Palette::new(shape_colors(), style.outline, true, size, s);
            popup::run(hwnd, place, &mut p);
            (style.outline, style.outline_width) = (p.color, p.size.unwrap().0);
        }
        Cmd::Emoji => {
            let mut p = Emojis::new(s);
            popup::run(hwnd, place, &mut p);
            return p.choice.map_or(Picked::Nothing, Picked::Emoji);
        }
        _ => {}
    }
    if old == *style {
        return Picked::Nothing;
    }
    let new = *style;
    crate::settings::change(|s| s.ink = new);
    Picked::Restyle
}

pub fn redact_items() -> Vec<popup::Item> {
    let set = crate::settings::get();
    vec![
        item(None, "Adresses e-mail", "").mark(popup::Mark::Check(set.redact_mails)),
        item(None, "Numéros de téléphone", "").mark(popup::Mark::Check(set.redact_phones)),
    ]
}

// ---- Cadre ajustable ----

pub const LEFT: u8 = 1;
pub const TOP: u8 = 2;
pub const RIGHT: u8 = 4;
pub const BOTTOM: u8 = 8;

/// Bords saisis au point `p` ; 0 pour l'intérieur.
pub fn edges_at(r: R, p: Pt, tol: i32) -> Option<u8> {
    if !r.inflate(tol).contains(p) {
        return None;
    }
    // Sur un tout petit cadre, l'intérieur reste saisissable.
    let inner = tol.min(r.w().min(r.h()) / 4);
    let mut e = 0;
    if p.0 < r.x0 + inner { e |= LEFT } else if p.0 >= r.x1 - inner { e |= RIGHT }
    if p.1 < r.y0 + inner { e |= TOP } else if p.1 >= r.y1 - inner { e |= BOTTOM }
    Some(e)
}

pub fn move_edges(r: R, edges: u8, d: Pt, within: &R) -> R {
    const MIN: i32 = 8;
    if edges == 0 {
        return r.offset(d.0, d.1).shifted_into(within);
    }
    let mut n = r;
    if edges & LEFT != 0 {
        n.x0 = (r.x0 + d.0).min(r.x1 - MIN).max(within.x0);
    }
    if edges & TOP != 0 {
        n.y0 = (r.y0 + d.1).min(r.y1 - MIN).max(within.y0);
    }
    if edges & RIGHT != 0 {
        n.x1 = (r.x1 + d.0).max(r.x0 + MIN).min(within.x1);
    }
    if edges & BOTTOM != 0 {
        n.y1 = (r.y1 + d.1).max(r.y0 + MIN).min(within.y1);
    }
    n
}

pub fn edge_cursor(edges: u8) -> PCWSTR {
    match edges {
        3 | 12 => IDC_SIZENWSE,
        6 | 9 => IDC_SIZENESW,
        LEFT | RIGHT => IDC_SIZEWE,
        TOP | BOTTOM => IDC_SIZENS,
        _ => IDC_SIZEALL,
    }
}

/// Coins et milieux épais, autour d'un trait fin.
pub fn draw_brackets(g: &Gfx, r: R, s: f32, dashed: bool) {
    const WHITE: u32 = 0xFFFFFFFF;
    if dashed {
        g.dashed(r, 0xFF000000);
        g.dashed(r, 0xCCFFFFFF);
    } else {
        g.frame(r, WHITE, 1);
    }
    let t = (5.0 * s) as i32;
    let l = ((32.0 * s) as i32).min(r.w() / 3).min(r.h() / 3).max(t);
    let o = r.inflate(t);
    let (cx, cy) = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);
    for y in [(o.y0, r.y0), (r.y1, o.y1)] {
        for x in [(o.x0, o.x0 + l), (cx - l / 2, cx + l / 2), (o.x1 - l, o.x1)] {
            g.fill(R::new(x.0, y.0, x.1, y.1), WHITE);
        }
    }
    for x in [(o.x0, r.x0), (r.x1, o.x1)] {
        for y in [(o.y0, o.y0 + l), (cy - l / 2, cy + l / 2), (o.y1 - l, o.y1)] {
            g.fill(R::new(x.0, y.0, x.1, y.1), WHITE);
        }
    }
}

// ---- Couleurs ----

pub const FORMATS: [(&str, &str); 3] =
    [("HEXADÉCIMAL", "#RRGGBB"), ("RVB", "rgb(RRR, GGG, BBB)"), ("HSL", "hsl(HHH, SSS%, LLL%)")];

/// Teinte en degrés, saturation et luminosité en pour cent.
fn hsl(c: u32) -> (u32, u32, u32) {
    let [r, g, b] = [16, 8, 0].map(|s| (c >> s & 255) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.0);
    if d == 0.0 {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    ((h * 60.0).round() as u32 % 360, (s * 100.0).round() as u32, (l * 100.0).round() as u32)
}

pub fn color_code(c: u32, format: usize) -> String {
    match format {
        1 => format!("rgb({}, {}, {})", c >> 16 & 255, c >> 8 & 255, c & 255),
        2 => {
            let (h, s, l) = hsl(c);
            format!("hsl({h}, {s}%, {l}%)")
        }
        _ => format!("#{:06X}", c & 0xFFFFFF),
    }
}

pub fn color_name(c: u32) -> &'static str {
    let (h, s, l) = hsl(c);
    match (h, s, l) {
        (_, _, 0..=6) => "Noir",
        (_, _, 96..) => "Blanc",
        (_, 0..=10, 0..=30) => "Gris foncé",
        (_, 0..=10, 31..=70) => "Gris",
        (_, 0..=10, _) => "Gris clair",
        (15..=45, _, 0..=35) => "Marron",
        (0..=14 | 346.., _, 80..) => "Rose",
        (0..=14 | 346.., ..) => "Rouge",
        (15..=40, ..) => "Orange",
        (41..=68, _, 0..=30) => "Olive",
        (41..=68, ..) => "Jaune",
        (69..=160, _, 0..=25) => "Vert foncé",
        (69..=160, ..) => "Vert",
        (161..=195, ..) => "Turquoise",
        (196..=250, _, 0..=25) => "Bleu foncé",
        (196..=250, _, 75..) => "Bleu clair",
        (196..=250, ..) => "Bleu",
        (251..=290, ..) => "Violet",
        _ => "Rose",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couleurs() {
        assert_eq!(color_code(0xFF5500, 0), "#FF5500");
        assert_eq!(color_code(0xFF5500, 1), "rgb(255, 85, 0)");
        assert_eq!(color_code(0xFF5500, 2), "hsl(20, 100%, 50%)");
        assert_eq!(color_code(0x808080, 2), "hsl(0, 0%, 50%)");
        assert_eq!(color_name(0xFF5500), "Orange");
        assert_eq!(color_name(0x0055FF), "Bleu");
    }

    #[test]
    fn cadre_ajustable() {
        let (r, all) = (R::new(100, 100, 300, 200), R::new(0, 0, 400, 400));
        assert_eq!(edges_at(r, (98, 99), 10), Some(LEFT | TOP));
        assert_eq!(edges_at(r, (200, 150), 10), Some(0));
        assert_eq!(edges_at(r, (50, 150), 10), None);
        assert_eq!(move_edges(r, RIGHT, (500, 9), &all), R::new(100, 100, 400, 200));
        assert_eq!(move_edges(r, 0, (-500, 9), &all), R::new(0, 109, 200, 209));
        assert_eq!(move_edges(r, LEFT, (500, 0), &all).w(), 8);
    }
}
