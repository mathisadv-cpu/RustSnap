//! Annotations : tracés, dessin, gomme.

use crate::gfx::{Dib, Font, Gfx, Pt, R};

pub const ACCENT: u32 = 0xFFE0622E;
pub const COLORS: [u32; 7] =
    [0xFFE5322D, 0xFFFF8A00, 0xFFFFD60A, 0xFF2FB344, 0xFF1E7BE0, 0xFF111111, 0xFFFFFFFF];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Pen,
    Marker,
    Eraser,
    Line,
    Arrow,
    Rect,
    Ellipse,
    Text,
    Step,
    Pixelate,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub tool: Tool,
    pub pts: Vec<Pt>,
    pub color: u32,
    pub width: f32,
    pub text: String,
}

fn segment_distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

impl Shape {
    pub fn end(&self) -> Pt {
        *self.pts.last().unwrap()
    }
    pub fn font_size(&self) -> f32 {
        14.0 + self.width * 3.0
    }
    fn step_radius(&self) -> f32 {
        11.0 + self.width * 1.5
    }
    /// Zone touchée par le tracé, marges comprises.
    pub fn bounds(&self) -> R {
        let first = self.pts[0];
        let r = self.pts.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)));
        r.inflate((self.width * 5.0) as i32 + 24)
    }

    /// La gomme placée en `p`, de rayon `tol`, touche-t-elle ce tracé ?
    pub fn hit(&self, g: &Gfx, p: Pt, tol: f32) -> bool {
        let f = |p: Pt| (p.0 as f32, p.1 as f32);
        let (q, a, b) = (f(p), f(self.pts[0]), f(self.end()));
        let near = |pts: &[(f32, f32)], width: f32| {
            let reach = tol + width / 2.0;
            pts.windows(2).any(|w| segment_distance(q, w[0], w[1]) <= reach)
                || segment_distance(q, pts[0], pts[0]) <= reach
        };
        match self.tool {
            Tool::Pen => near(&self.pts.iter().map(|p| f(*p)).collect::<Vec<_>>(), self.width),
            Tool::Marker => near(&self.pts.iter().map(|p| f(*p)).collect::<Vec<_>>(), 10.0 + self.width * 3.0),
            Tool::Line | Tool::Arrow => near(&[a, b], self.width),
            Tool::Rect => near(&[a, (b.0, a.1), b, (a.0, b.1), a], self.width),
            Tool::Ellipse => {
                let (cx, cy, rx, ry) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, (a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0);
                let pts: Vec<_> = (0..=48)
                    .map(|i| (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos())
                    .map(|(s, c)| (cx + rx * c, cy + ry * s))
                    .collect();
                near(&pts, self.width)
            }
            Tool::Text => {
                let (w, h) = g.measure(&self.text, Font::Bold, self.font_size());
                q.0 >= a.0 - tol && q.0 <= a.0 + w + tol && q.1 >= a.1 - tol && q.1 <= a.1 + h + tol
            }
            Tool::Step => (q.0 - a.0).hypot(q.1 - a.1) <= self.step_radius() + tol,
            Tool::Pixelate => R::spanning(self.pts[0], self.end()).contains(p),
            Tool::Eraser => false,
        }
    }

    /// `base` est l'image d'origine, `visible` la partie réellement affichée.
    pub fn draw(&self, g: &Gfx, base: &Dib, visible: R) {
        let s = self;
        let f = |p: Pt| (p.0 as f32 + 0.5, p.1 as f32 + 0.5);
        let (a, b) = (f(s.pts[0]), f(s.end()));
        let (x, y, w, h) = (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
        match s.tool {
            Tool::Pen | Tool::Marker => {
                let (color, width) = match s.tool {
                    Tool::Pen => (s.color, s.width),
                    _ => (s.color & 0xFFFFFF | 0x66000000, 10.0 + s.width * 3.0),
                };
                if s.pts.len() == 1 {
                    g.disc(a.0, a.1, width / 2.0, color);
                } else {
                    g.lines(&s.pts.iter().map(|p| f(*p)).collect::<Vec<_>>(), color, width);
                }
            }
            Tool::Line => g.lines(&[a, b], s.color, s.width),
            Tool::Arrow => {
                let len = w.hypot(h).max(0.1);
                let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                let head = (8.0 + s.width * 3.0).min(len);
                let half = head * 0.55;
                let neck = (b.0 - ux * head, b.1 - uy * head);
                // Le trait pénètre un peu dans la pointe pour éviter une couture.
                g.lines(&[a, (neck.0 + ux * head * 0.2, neck.1 + uy * head * 0.2)], s.color, s.width);
                let side = |k: f32| (neck.0 - uy * half * k, neck.1 + ux * half * k);
                g.fill_poly(&[b, side(1.0), side(-1.0)], s.color);
            }
            Tool::Rect => g.rect(x, y, w, h, s.color, s.width),
            Tool::Ellipse => g.ellipse(x, y, w, h, s.color, s.width),
            Tool::Text => {
                g.text(&s.text, a.0, a.1, Font::Bold, s.font_size(), s.color);
            }
            Tool::Step => {
                let r = s.step_radius();
                g.disc(a.0, a.1, r + 1.5, 0xFFFFFFFF);
                g.disc(a.0, a.1, r, s.color);
                g.text_centered(&s.text, a.0, a.1, Font::Bold, r * 1.15, contrast(s.color));
            }
            Tool::Eraser => {}
            Tool::Pixelate => pixelate(g, base, R::spanning(s.pts[0], s.end()), s.width, visible),
        }
    }
}

/// Mosaïque calculée sur l'image d'origine et alignée sur une grille fixe : l'aperçu
/// partiel et le rendu final donnent exactement le même résultat.
fn pixelate(g: &Gfx, base: &Dib, area: R, width: f32, visible: R) {
    let block = 14 + width as i32;
    let area = area.intersect(&base.bounds());
    let seen = area.intersect(&visible);
    if seen.is_empty() {
        return;
    }
    let px = base.pixels();
    for by in seen.y0.div_euclid(block)..=(seen.y1 - 1).div_euclid(block) {
        for bx in seen.x0.div_euclid(block)..=(seen.x1 - 1).div_euclid(block) {
            let cell = R::xywh(bx * block, by * block, block, block).intersect(&area);
            let (mut r, mut gr, mut b) = (0, 0, 0);
            for y in cell.y0..cell.y1 {
                let row = (y * base.w) as usize;
                for p in &px[row + cell.x0 as usize..row + cell.x1 as usize] {
                    r += p >> 16 & 255;
                    gr += p >> 8 & 255;
                    b += p & 255;
                }
            }
            let n = (cell.w() * cell.h()) as u32;
            g.fill(cell, 0xFF000000 | (r / n) << 16 | (gr / n) << 8 | (b / n));
        }
    }
}

/// Avec Maj : carrés et cercles parfaits, lignes par pas de 45°.
pub fn constrain(tool: Tool, a: Pt, p: Pt) -> Pt {
    let (dx, dy) = (p.0 - a.0, p.1 - a.1);
    if matches!(tool, Tool::Rect | Tool::Ellipse | Tool::Pixelate) {
        let d = dx.abs().max(dy.abs());
        return (a.0 + if dx < 0 { -d } else { d }, a.1 + if dy < 0 { -d } else { d });
    }
    let step = std::f32::consts::FRAC_PI_4;
    let angle = ((dy as f32).atan2(dx as f32) / step).round() * step;
    let len = (dx as f32).hypot(dy as f32);
    (a.0 + (angle.cos() * len).round() as i32, a.1 + (angle.sin() * len).round() as i32)
}

fn contrast(c: u32) -> u32 {
    let lum = (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255);
    if lum > 1650 { 0xFF111111 } else { 0xFFFFFFFF }
}
