//! Annotations : tracés, dessin, sélection et gomme.

use crate::gfx::{Gfx, Pt, R};
use serde::{Deserialize, Serialize};

pub const NONE: u32 = 0;
/// Couleurs du stylo, par lignes de six, comme dans l'Outil Capture.
pub const COLORS: [u32; 30] = [
    0xFF000000, 0xFFFFFFFF, 0xFFD1D3D4, 0xFFA7A9AC, 0xFF808285, 0xFF58595B, //
    0xFFB31564, 0xFFE61B1B, 0xFFFF5500, 0xFFFFAA00, 0xFFFFCE00, 0xFFFFE600, //
    0xFFA2E61B, 0xFF26E600, 0xFF008055, 0xFF00AACC, 0xFF004DE6, 0xFF3D00B8, //
    0xFF6600CC, 0xFF600080, 0xFFF7D7C4, 0xFFBB9167, 0xFF8E562E, 0xFF613D30, //
    0xFFFF80FF, 0xFFFFC680, 0xFFFFFF80, 0xFF80FF9E, 0xFF80D6FF, 0xFFBCB3FF,
];
pub const MARKERS: [u32; 6] = [0xFFFFE600, 0xFF26E600, 0xFF44C8F5, 0xFFEC008C, 0xFFFF5500, 0xFF6600CC];
/// Couleurs de forme : « aucune » remplace le gris foncé.
pub fn shape_colors() -> Vec<u32> {
    std::iter::once(NONE).chain(COLORS.into_iter().filter(|c| *c != 0xFF58595B)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Pen,
    Marker,
    Eraser,
    Rect,
    Ellipse,
    Line,
    Arrow,
    Emoji,
    /// Rectangle opaque posé par « Suppression rapide ».
    Redact,
}

impl Tool {
    /// Formes que l'on peut resélectionner, déplacer et redimensionner.
    pub fn movable(self) -> bool {
        !matches!(self, Tool::Pen | Tool::Marker | Tool::Eraser)
    }
    pub fn is_shape(self) -> bool {
        matches!(self, Tool::Rect | Tool::Ellipse | Tool::Line | Tool::Arrow)
    }
    fn is_line(self) -> bool {
        matches!(self, Tool::Line | Tool::Arrow)
    }
}

/// Réglages des outils, conservés d'une session à l'autre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub pen: u32,
    pub pen_width: f32,
    pub marker: u32,
    pub marker_width: f32,
    pub outline: u32,
    pub outline_width: f32,
    pub fill: u32,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            pen: 0xFFE61B1B,
            pen_width: 4.0,
            marker: MARKERS[0],
            marker_width: 12.0,
            outline: 0xFFE61B1B,
            outline_width: 4.0,
            fill: NONE,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub tool: Tool,
    pub pts: Vec<Pt>,
    pub color: u32,
    pub fill: u32,
    pub width: f32,
    pub text: &'static str,
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

impl Shape {
    pub fn new(tool: Tool, at: Pt, s: &Style) -> Shape {
        let (color, width) = match tool {
            Tool::Pen => (s.pen, s.pen_width),
            Tool::Marker => (s.marker, s.marker_width),
            _ => (s.outline, s.outline_width),
        };
        Shape { tool, pts: vec![at], color, fill: s.fill, width, text: "" }
    }
    pub fn boxed(tool: Tool, r: R, color: u32, text: &'static str) -> Shape {
        Shape { tool, pts: vec![(r.x0, r.y0), (r.x1 - 1, r.y1 - 1)], color, fill: color, width: 0.0, text }
    }
    pub fn end(&self) -> Pt {
        *self.pts.last().unwrap()
    }
    /// Cadre formé par les points, sans l'épaisseur.
    pub fn frame(&self) -> R {
        let first = self.pts[0];
        self.pts.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)))
    }
    /// Zone touchée par le dessin, poignées comprises.
    pub fn bounds(&self) -> R {
        self.frame().inflate((self.width * 4.0) as i32 + 24)
    }

    /// Points de prise : les extrémités d'une ligne, ou huit points autour du cadre.
    pub fn handles(&self) -> Vec<Pt> {
        if self.tool.is_line() {
            return vec![self.pts[0], self.end()];
        }
        let r = self.frame();
        let (x1, y1) = (r.x1 - 1, r.y1 - 1);
        let (cx, cy) = ((r.x0 + x1) / 2, (r.y0 + y1) / 2);
        vec![(r.x0, r.y0), (cx, r.y0), (x1, r.y0), (x1, cy), (x1, y1), (cx, y1), (r.x0, y1), (r.x0, cy)]
    }
    pub fn move_handle(&mut self, i: usize, p: Pt, shift: bool) {
        if self.tool.is_line() {
            let other = if i == 0 { self.end() } else { self.pts[0] };
            let p = if shift { constrain(self.tool, other, p) } else { p };
            self.pts = if i == 0 { vec![p, other] } else { vec![other, p] };
            return;
        }
        let r = self.frame();
        let (mut a, mut b) = ((r.x0, r.y0), (r.x1 - 1, r.y1 - 1));
        // Le côté opposé reste en place.
        if matches!(i, 0 | 6 | 7) {
            a.0 = p.0.min(b.0 - 4);
        }
        if matches!(i, 2..=4) {
            b.0 = p.0.max(a.0 + 4);
        }
        if matches!(i, 0..=2) {
            a.1 = p.1.min(b.1 - 4);
        }
        if matches!(i, 4..=6) {
            b.1 = p.1.max(a.1 + 4);
        }
        // Les émojis gardent leurs proportions quand on tire un coin.
        if (shift || self.tool == Tool::Emoji) && i.is_multiple_of(2) {
            let d = (b.0 - a.0).max(b.1 - a.1);
            if matches!(i, 0 | 6) { a.0 = b.0 - d } else { b.0 = a.0 + d }
            if matches!(i, 0 | 2) { a.1 = b.1 - d } else { b.1 = a.1 + d }
        }
        self.pts = vec![a, b];
    }
    pub fn shift(&mut self, dx: i32, dy: i32) {
        for p in &mut self.pts {
            *p = (p.0 + dx, p.1 + dy);
        }
    }

    /// Le point `p`, de rayon `tol`, touche-t-il ce tracé ?
    pub fn hit(&self, p: Pt, tol: f32) -> bool {
        let f = |p: Pt| (p.0 as f32, p.1 as f32);
        let (q, a, b) = (f(p), f(self.pts[0]), f(self.end()));
        let near = |pts: &[(f32, f32)]| {
            let reach = tol + self.width / 2.0;
            pts.windows(2).any(|w| segment_distance(q, w[0], w[1]) <= reach)
                || segment_distance(q, pts[0], pts[0]) <= reach
        };
        let r = self.frame();
        match self.tool {
            Tool::Pen | Tool::Marker => near(&self.pts.iter().map(|p| f(*p)).collect::<Vec<_>>()),
            Tool::Line | Tool::Arrow => near(&[a, b]),
            Tool::Rect => self.fill != NONE && r.contains(p) || near(&[a, (b.0, a.1), b, (a.0, b.1), a]),
            Tool::Ellipse => {
                let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let (rx, ry) = (((a.0 - b.0) / 2.0).abs().max(0.5), ((a.1 - b.1) / 2.0).abs().max(0.5));
                let inside = ((q.0 - cx) / rx).powi(2) + ((q.1 - cy) / ry).powi(2) <= 1.0;
                let pts: Vec<_> = (0..=48)
                    .map(|i| (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos())
                    .map(|(s, c)| (cx + rx * c, cy + ry * s))
                    .collect();
                self.fill != NONE && inside || near(&pts)
            }
            Tool::Emoji | Tool::Redact => r.contains(p),
            Tool::Eraser => false,
        }
    }

    pub fn draw(&self, g: &Gfx) {
        let f = |p: Pt| (p.0 as f32 + 0.5, p.1 as f32 + 0.5);
        let (a, b) = (f(self.pts[0]), f(self.end()));
        let (x, y, w, h) = (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
        let (color, width) = (self.color, self.width);
        let stroke = color != NONE;
        match self.tool {
            Tool::Pen | Tool::Marker => {
                let color = if self.tool == Tool::Pen { color } else { color & 0xFFFFFF | 0x80000000 };
                if self.pts.len() == 1 {
                    g.disc(a.0, a.1, width / 2.0, color);
                } else {
                    g.lines(&self.pts.iter().map(|p| f(*p)).collect::<Vec<_>>(), color, width);
                }
            }
            Tool::Rect => {
                if self.fill != NONE {
                    g.fill_poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], self.fill);
                }
                if stroke {
                    g.rect(x, y, w, h, color, width);
                }
            }
            Tool::Ellipse => {
                if self.fill != NONE {
                    g.fill_ellipse(x, y, w, h, self.fill);
                }
                if stroke {
                    g.ellipse(x, y, w, h, color, width);
                }
            }
            Tool::Line if stroke => g.lines(&[a, b], color, width),
            Tool::Arrow if stroke => {
                let len = w.hypot(h).max(0.1);
                let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                let head = (8.0 + width * 2.5).min(len);
                let side = |k: f32| (b.0 - (ux + uy * k) * head * 0.8, b.1 - (uy - ux * k) * head * 0.8);
                // Un seul tracé : les couleurs translucides ne se superposent pas.
                g.lines(&[a, b, side(1.0), b, side(-1.0)], color, width);
            }
            Tool::Emoji => crate::emoji::draw(g, self.text, (x, y, w, h)),
            Tool::Redact => g.fill(self.frame(), color),
            _ => {}
        }
    }
}

/// Avec Maj : carrés et cercles parfaits, lignes par pas de 45°.
pub fn constrain(tool: Tool, a: Pt, p: Pt) -> Pt {
    let (dx, dy) = (p.0 - a.0, p.1 - a.1);
    if matches!(tool, Tool::Rect | Tool::Ellipse) {
        let d = dx.abs().max(dy.abs());
        return (a.0 + if dx < 0 { -d } else { d }, a.1 + if dy < 0 { -d } else { d });
    }
    let step = std::f32::consts::FRAC_PI_4;
    let angle = ((dy as f32).atan2(dx as f32) / step).round() * step;
    let len = (dx as f32).hypot(dy as f32);
    (a.0 + (angle.cos() * len).round() as i32, a.1 + (angle.sin() * len).round() as i32)
}
