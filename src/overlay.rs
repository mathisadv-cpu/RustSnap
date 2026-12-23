//! Écran de sélection et éditeur d'annotations.
//! `Overlay` contient toute la logique, sans dépendre d'une fenêtre ; la partie
//! Win32 est en bas de fichier.

use crate::gfx::{Dib, Font, Gfx, Image, Pt, R};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub const ACCENT: u32 = 0xFFE0622E;
const PANEL: u32 = 0xFF242426;
const INK: u32 = 0xFFF2F2F2;
pub const COLORS: [u32; 7] =
    [0xFFE5322D, 0xFFFF8A00, 0xFFFFD60A, 0xFF2FB344, 0xFF1E7BE0, 0xFF111111, 0xFFFFFFFF];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Pen,
    Marker,
    Line,
    Arrow,
    Rect,
    Ellipse,
    Text,
    Step,
    Pixelate,
}

const TOOLS: [(Tool, u16, &str); 9] = [
    (Tool::Pen, b'P' as u16, "Stylo (P)"),
    (Tool::Marker, b'M' as u16, "Surligneur (M)"),
    (Tool::Line, b'L' as u16, "Ligne (L)"),
    (Tool::Arrow, b'F' as u16, "Flèche (F)"),
    (Tool::Rect, b'R' as u16, "Rectangle (R)"),
    (Tool::Ellipse, b'E' as u16, "Ellipse (E)"),
    (Tool::Text, b'T' as u16, "Texte (T)"),
    (Tool::Step, b'N' as u16, "Numéro (N)"),
    (Tool::Pixelate, b'B' as u16, "Masquer (B)"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Cancel,
    Copy,
    Save,
    SaveAs,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Btn {
    Tool(Tool),
    Color(usize),
    Size,
    Undo,
    Redo,
    SaveAs,
    Save,
    Close,
    Copy,
}

#[derive(Clone, Debug)]
struct Shape {
    tool: Tool,
    pts: Vec<Pt>,
    color: u32,
    width: f32,
    text: String,
}

impl Shape {
    fn end(&self) -> Pt {
        *self.pts.last().unwrap()
    }
    fn font_size(&self) -> f32 {
        14.0 + self.width * 3.0
    }
    fn step_radius(&self) -> f32 {
        11.0 + self.width * 1.5
    }
    /// Zone touchée par le tracé, marges comprises.
    fn bounds(&self) -> R {
        let first = self.pts[0];
        let r = self.pts.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)));
        r.inflate((self.width * 5.0) as i32 + 24)
    }
}

enum Drag {
    None,
    Pick { start: Pt, moved: bool },
    Move { start: Pt, orig: R },
    /// Bords déplacés : 1 gauche, 2 haut, 4 droite, 8 bas.
    Resize { edges: u8 },
    Draw(Shape),
}

pub struct Monitor {
    pub rect: R,
    pub scale: f32,
}

pub struct Overlay {
    base: Dib,
    dim: Dib,
    back: Dib,
    windows: Vec<R>,
    monitors: Vec<Monitor>,
    /// Copie dès la fin de la sélection, sans passer par l'éditeur.
    quick: bool,
    sel: Option<R>,
    editing: bool,
    drag: Drag,
    mouse: Pt,
    hover: Option<Btn>,
    tool: Option<Tool>,
    pub color: usize,
    pub width: f32,
    shapes: Vec<Shape>,
    redo: Vec<Shape>,
    typing: Option<Shape>,
    high_surrogate: u16,
}

impl Overlay {
    pub fn new(
        base: Dib,
        windows: Vec<R>,
        monitors: Vec<Monitor>,
        mouse: Pt,
        quick: bool,
        color: usize,
        width: f32,
    ) -> Result<Overlay> {
        let mut dim = Dib::new(base.w, base.h)?;
        let back = Dib::new(base.w, base.h)?;
        for (d, s) in dim.pixels_mut().iter_mut().zip(base.pixels()) {
            // Luminosité ramenée à 7/16.
            let rb = (((s & 0xFF00FF) * 7) >> 4) & 0xFF00FF;
            let g = (((s & 0x00FF00) * 7) >> 4) & 0x00FF00;
            *d = rb | g;
        }
        let mut o = Overlay {
            base,
            dim,
            back,
            windows,
            monitors,
            quick,
            sel: None,
            editing: false,
            drag: Drag::None,
            mouse,
            hover: None,
            tool: None,
            color: color.min(COLORS.len() - 1),
            width: width.clamp(1.0, 30.0),
            shapes: vec![],
            redo: vec![],
            typing: None,
            high_surrogate: 0,
        };
        o.sel = o.candidate();
        Ok(o)
    }

    fn monitor_at(&self, p: Pt) -> &Monitor {
        self.monitors.iter().find(|m| m.rect.contains(p)).unwrap_or(&self.monitors[0])
    }
    fn sel_monitor(&self) -> &Monitor {
        let s = self.sel.unwrap_or_default();
        self.monitor_at(((s.x0 + s.x1) / 2, (s.y0 + s.y1) / 2))
    }
    /// Fenêtre (ou écran) sous le curseur.
    fn candidate(&self) -> Option<R> {
        let r = self
            .windows
            .iter()
            .find(|r| r.contains(self.mouse))
            .copied()
            .unwrap_or(self.monitor_at(self.mouse).rect)
            .intersect(&self.base.bounds());
        (!r.is_empty()).then_some(r)
    }

    // ---- Barre d'outils ----

    fn toolbar(&self) -> (R, f32, Vec<(Btn, R)>) {
        let sel = self.sel.unwrap_or_default();
        let mon = self.sel_monitor();
        // (bouton, largeur en unités logiques ; 0 = séparateur)
        let mut items: Vec<(Option<Btn>, f32)> =
            TOOLS.iter().map(|t| (Some(Btn::Tool(t.0)), 34.0)).collect();
        items.push((None, 13.0));
        items.extend((0..COLORS.len()).map(|i| (Some(Btn::Color(i)), 24.0)));
        items.push((Some(Btn::Size), 34.0));
        items.push((None, 13.0));
        items.extend([Btn::Undo, Btn::Redo].map(|b| (Some(b), 34.0)));
        items.push((None, 13.0));
        items.extend([Btn::SaveAs, Btn::Save, Btn::Close, Btn::Copy].map(|b| (Some(b), 34.0)));
        let total: f32 = items.iter().map(|i| i.1).sum::<f32>() + 12.0;
        let s = mon.scale.min((mon.rect.w() - 16) as f32 / total);
        let (w, h, gap) = ((total * s) as i32, (46.0 * s) as i32, (10.0 * s) as i32);
        let y = if sel.y1 + gap + h <= mon.rect.y1 {
            sel.y1 + gap
        } else if sel.y0 - gap - h >= mon.rect.y0 {
            sel.y0 - gap - h
        } else {
            sel.y1.min(mon.rect.y1) - gap - h
        };
        let panel = R::xywh(sel.x1 - w, y, w, h).shifted_into(&mon.rect.inflate(-8));
        let mut x = panel.x0 as f32 + 6.0 * s;
        let mut out = vec![];
        for (b, bw) in items {
            if let Some(b) = b {
                let (x0, x1) = (x as i32, (x + bw * s) as i32);
                out.push((b, R::new(x0, panel.y0 + (6.0 * s) as i32, x1, panel.y1 - (6.0 * s) as i32)));
            }
            x += bw * s;
        }
        (panel, s, out)
    }

    fn hit_button(&self, p: Pt) -> Option<Btn> {
        if !self.editing {
            return None;
        }
        self.toolbar().2.into_iter().find(|(_, r)| r.contains(p)).map(|b| b.0)
    }

    fn press(&mut self, b: Btn) -> Option<Outcome> {
        self.commit_text();
        match b {
            Btn::Tool(t) => self.tool = if self.tool == Some(t) { None } else { Some(t) },
            Btn::Color(i) => self.color = i,
            Btn::Size => {
                self.width = [2.0, 4.0, 8.0, 14.0].into_iter().find(|w| *w > self.width).unwrap_or(2.0)
            }
            Btn::Undo => self.undo(),
            Btn::Redo => {
                if let Some(s) = self.redo.pop() {
                    self.shapes.push(s)
                }
            }
            Btn::SaveAs => return Some(Outcome::SaveAs),
            Btn::Save => return Some(Outcome::Save),
            Btn::Close => return Some(Outcome::Cancel),
            Btn::Copy => return Some(Outcome::Copy),
        }
        None
    }

    fn undo(&mut self) {
        if let Some(s) = self.shapes.pop() {
            self.redo.push(s)
        }
    }
    fn add(&mut self, s: Shape) {
        self.shapes.push(s);
        self.redo.clear();
    }
    fn commit_text(&mut self) {
        if let Some(s) = self.typing.take()
            && !s.text.trim().is_empty()
        {
            self.add(s);
        }
    }

    // ---- Souris et clavier ----

    fn handle_points(&self) -> [(u8, Pt); 8] {
        let s = self.sel.unwrap_or_default();
        let (cx, cy) = ((s.x0 + s.x1) / 2, (s.y0 + s.y1) / 2);
        [
            (3, (s.x0, s.y0)),
            (6, (s.x1, s.y0)),
            (12, (s.x1, s.y1)),
            (9, (s.x0, s.y1)),
            (2, (cx, s.y0)),
            (4, (s.x1, cy)),
            (8, (cx, s.y1)),
            (1, (s.x0, cy)),
        ]
    }

    fn hit_handle(&self, p: Pt) -> Option<u8> {
        let t = (7.0 * self.sel_monitor().scale) as i32;
        let near = |q: Pt| (p.0 - q.0).abs() <= t && (p.1 - q.1).abs() <= t;
        if let Some(h) = self.handle_points().iter().find(|h| near(h.1)) {
            return Some(h.0);
        }
        let s = self.sel?;
        if self.tool.is_some() || !s.inflate(t).contains(p) {
            return None;
        }
        // Sans outil actif, tout le bord est saisissable.
        let edges = [(1, p.0 - s.x0), (4, p.0 - s.x1), (2, p.1 - s.y0), (8, p.1 - s.y1)];
        edges.iter().find(|e| e.1.abs() <= t / 2).map(|e| e.0)
    }

    pub fn mouse_down(&mut self, p: Pt) -> Option<Outcome> {
        self.mouse = p;
        if !self.editing {
            self.drag = Drag::Pick { start: p, moved: false };
            return None;
        }
        if let Some(b) = self.hit_button(p) {
            return self.press(b);
        }
        if self.toolbar().0.contains(p) {
            return None;
        }
        self.commit_text();
        if let Some(edges) = self.hit_handle(p) {
            self.drag = Drag::Resize { edges };
            return None;
        }
        let sel = self.sel.unwrap_or_default();
        if !sel.contains(p) {
            // Nouvelle sélection, sauf si des annotations seraient perdues.
            if self.shapes.is_empty() {
                self.editing = false;
                self.sel = None;
                self.drag = Drag::Pick { start: p, moved: false };
            }
            return None;
        }
        let Some(tool) = self.tool else {
            self.drag = Drag::Move { start: p, orig: sel };
            return None;
        };
        let mut shape =
            Shape { tool, pts: vec![p], color: COLORS[self.color], width: self.width, text: String::new() };
        match tool {
            Tool::Text => {
                shape.pts[0].1 -= (shape.font_size() * 0.7) as i32;
                self.typing = Some(shape);
            }
            Tool::Step => {
                let n = self.shapes.iter().filter(|s| s.tool == Tool::Step).count() + 1;
                shape.text = n.to_string();
                self.add(shape);
            }
            _ => self.drag = Drag::Draw(shape),
        }
        None
    }

    pub fn double_click(&mut self, p: Pt) -> Option<Outcome> {
        let inside = self.editing && self.tool.is_none() && self.sel.is_some_and(|s| s.contains(p));
        if inside && self.hit_button(p).is_none() && !self.toolbar().0.contains(p) {
            return Some(Outcome::Copy);
        }
        self.mouse_down(p)
    }

    pub fn mouse_move(&mut self, p: Pt, shift: bool) {
        let canvas = self.base.bounds();
        self.mouse = (p.0.clamp(0, canvas.x1 - 1), p.1.clamp(0, canvas.y1 - 1));
        let p = self.mouse;
        match &mut self.drag {
            Drag::Pick { start, moved } => {
                *moved |= (p.0 - start.0).abs() > 3 || (p.1 - start.1).abs() > 3;
                if *moved {
                    self.sel = Some(R::spanning(*start, p));
                }
            }
            Drag::Move { start, orig } => {
                self.sel = Some(orig.offset(p.0 - start.0, p.1 - start.1).shifted_into(&canvas));
            }
            Drag::Resize { edges } => {
                let mut s = self.sel.unwrap_or_default();
                if *edges & 1 != 0 {
                    s.x0 = p.0
                }
                if *edges & 2 != 0 {
                    s.y0 = p.1
                }
                if *edges & 4 != 0 {
                    s.x1 = p.0 + 1
                }
                if *edges & 8 != 0 {
                    s.y1 = p.1 + 1
                }
                // Le bord tiré a traversé le bord opposé : on échange les rôles.
                if s.x0 >= s.x1 {
                    (s.x0, s.x1) = (s.x1 - 1, s.x0 + 1);
                    *edges ^= 5;
                }
                if s.y0 >= s.y1 {
                    (s.y0, s.y1) = (s.y1 - 1, s.y0 + 1);
                    *edges ^= 10;
                }
                self.sel = Some(s.intersect(&canvas));
            }
            Drag::Draw(shape) => {
                let a = shape.pts[0];
                match shape.tool {
                    Tool::Pen | Tool::Marker if !shift => {
                        if shape.end() != p {
                            shape.pts.push(p)
                        }
                    }
                    t => {
                        shape.pts.truncate(1);
                        shape.pts.push(if shift { constrain(t, a, p) } else { p });
                    }
                }
            }
            Drag::None if self.editing => self.hover = self.hit_button(p),
            Drag::None => self.sel = self.candidate(),
        }
    }

    pub fn mouse_up(&mut self) -> Option<Outcome> {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Pick { moved, .. } => {
                if !moved {
                    self.sel = self.candidate();
                }
                if self.sel.is_some() {
                    self.editing = true;
                    if self.quick {
                        return Some(Outcome::Copy);
                    }
                }
            }
            Drag::Draw(s) => {
                // Un simple clic ne laisse une trace qu'avec le stylo ou le surligneur.
                if s.pts.len() > 1 || matches!(s.tool, Tool::Pen | Tool::Marker) {
                    self.add(s)
                }
            }
            _ => {}
        }
        None
    }

    pub fn right_click(&mut self) -> Option<Outcome> {
        if !self.editing {
            return Some(Outcome::Cancel);
        }
        if self.shapes.is_empty() && self.typing.is_none() {
            self.editing = false;
            self.drag = Drag::None;
            self.sel = self.candidate();
        }
        None
    }

    pub fn wheel(&mut self, up: bool) {
        if self.editing {
            self.width = (self.width + if up { 1.0 } else { -1.0 }).clamp(1.0, 30.0);
            if let Some(t) = &mut self.typing {
                t.width = self.width;
            }
        }
    }

    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Option<Outcome> {
        let k = VIRTUAL_KEY(vk);
        if let Some(t) = &mut self.typing
            && !ctrl
        {
            match k {
                VK_ESCAPE => self.typing = None,
                VK_RETURN if shift => t.text.push('\n'),
                VK_RETURN => self.commit_text(),
                VK_BACK => {
                    t.text.pop();
                }
                _ => {}
            }
            return None;
        }
        if k == VK_ESCAPE {
            return Some(Outcome::Cancel);
        }
        if ctrl && vk == b'A' as u16 && self.shapes.is_empty() && self.typing.is_none() {
            self.sel = Some(self.monitor_at(self.mouse).rect.intersect(&self.base.bounds()));
            self.drag = Drag::None;
            self.editing = true;
            return None;
        }
        if !self.editing {
            return None;
        }
        if ctrl {
            return match vk as u8 {
                b'C' => self.press(Btn::Copy),
                b'S' if shift => self.press(Btn::SaveAs),
                b'S' => self.press(Btn::Save),
                b'Z' if shift => self.press(Btn::Redo),
                b'Z' => self.press(Btn::Undo),
                b'Y' => self.press(Btn::Redo),
                _ => None,
            };
        }
        if k == VK_RETURN {
            return Some(Outcome::Copy);
        }
        let step = if shift { 10 } else { 1 };
        let nudge = match k {
            VK_LEFT => (-step, 0),
            VK_RIGHT => (step, 0),
            VK_UP => (0, -step),
            VK_DOWN => (0, step),
            _ => {
                if let Some(t) = TOOLS.iter().find(|t| t.1 == vk) {
                    self.press(Btn::Tool(t.0));
                }
                return None;
            }
        };
        self.sel = self.sel.map(|s| s.offset(nudge.0, nudge.1).shifted_into(&self.base.bounds()));
        None
    }

    /// Unité UTF-16 reçue de WM_CHAR.
    pub fn char(&mut self, unit: u16) {
        let Some(t) = &mut self.typing else { return };
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = unit;
            return;
        }
        let pair = [self.high_surrogate, unit];
        let units = if (0xDC00..0xE000).contains(&unit) { &pair[..] } else { &pair[1..] };
        for c in char::decode_utf16(units.iter().copied()).flatten().filter(|c| !c.is_control()) {
            t.text.push(c);
        }
    }

    pub fn cursor(&self) -> PCWSTR {
        if !self.editing {
            return IDC_CROSS;
        }
        if matches!(self.drag, Drag::Draw(_)) {
            return IDC_CROSS;
        }
        if self.hover.is_some() {
            return IDC_HAND;
        }
        if self.toolbar().0.contains(self.mouse) {
            return IDC_ARROW;
        }
        let edges = match self.drag {
            Drag::Resize { edges } => Some(edges),
            _ => self.hit_handle(self.mouse),
        };
        match edges {
            Some(3 | 12) => IDC_SIZENWSE,
            Some(6 | 9) => IDC_SIZENESW,
            Some(1 | 4) => IDC_SIZEWE,
            Some(_) => IDC_SIZENS,
            None if !self.sel.unwrap_or_default().contains(self.mouse) => {
                if self.shapes.is_empty() { IDC_CROSS } else { IDC_ARROW }
            }
            None => match self.tool {
                None => IDC_SIZEALL,
                Some(Tool::Text) => IDC_IBEAM,
                Some(_) => IDC_CROSS,
            },
        }
    }

    // ---- Dessin ----

    fn magnifier(&self) -> (R, i32) {
        let mon = self.monitor_at(self.mouse);
        let cell = (8.0 * mon.scale) as i32;
        let (w, h) = (cell * 15, cell * 15 + (24.0 * mon.scale) as i32);
        let gap = (20.0 * mon.scale) as i32;
        let (mx, my) = self.mouse;
        let x = if mx + gap + w <= mon.rect.x1 { mx + gap } else { mx - gap - w };
        let y = if my + gap + h <= mon.rect.y1 { my + gap } else { my - gap - h };
        (R::xywh(x, y, w, h), cell)
    }

    /// Zones de l'écran dont le contenu dépend de l'état actuel.
    pub fn dirty(&self) -> Vec<R> {
        if let Drag::Draw(s) = &self.drag {
            return vec![s.bounds()];
        }
        let mut out = vec![];
        if let Some(s) = self.sel {
            out.push(s.inflate((32.0 * self.monitor_at((s.x0, s.y0)).scale) as i32));
        }
        if self.editing {
            let (panel, s, _) = self.toolbar();
            out.push(panel.inflate((36.0 * s) as i32));
        } else {
            out.push(self.magnifier().0.inflate(4));
        }
        out
    }

    pub fn paint(&self, target: HDC, clip: R) {
        let clip = clip.intersect(&self.back.bounds());
        if clip.is_empty() {
            return;
        }
        let at = (clip.x0, clip.y0);
        self.back.blit(&self.dim, clip, at);
        let sel = self.sel.unwrap_or_default();
        let inner = sel.intersect(&clip);
        self.back.blit(&self.base, inner, (inner.x0, inner.y0));
        let g = Gfx::new(self.back.dc);
        if !inner.is_empty() {
            g.clip(inner);
            self.draw_shapes(&g, inner);
            if let Some(t) = &self.typing {
                self.draw_caret(&g, t);
            }
        }
        g.clip(clip);
        if self.sel.is_some() {
            self.draw_frame(&g, sel);
        }
        if self.editing {
            self.draw_toolbar(&g);
        } else {
            self.draw_magnifier(&g);
        }
        g.flush();
        drop(g);
        unsafe {
            let _ = BitBlt(target, at.0, at.1, clip.w(), clip.h(), Some(self.back.dc), at.0, at.1, SRCCOPY);
        }
    }

    /// Image finale : la sélection avec ses annotations, sans l'interface.
    pub fn render(&mut self) -> Result<Image> {
        self.commit_text();
        let sel = self.sel.unwrap_or(self.base.bounds());
        let out = Dib::new(sel.w(), sel.h())?;
        out.blit(&self.base, sel, (0, 0));
        let g = Gfx::new(out.dc);
        g.translate(-sel.x0, -sel.y0);
        self.draw_shapes(&g, sel);
        g.flush();
        drop(g);
        Ok(out.to_image())
    }

    fn draw_shapes(&self, g: &Gfx, visible: R) {
        let current = match &self.drag {
            Drag::Draw(s) => Some(s),
            _ => None,
        };
        for s in self.shapes.iter().chain(current).chain(&self.typing) {
            self.draw_shape(g, s, visible);
        }
    }

    fn draw_shape(&self, g: &Gfx, s: &Shape, visible: R) {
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
            Tool::Pixelate => self.pixelate(g, R::spanning(s.pts[0], s.end()), s.width, visible),
        }
    }

    /// Mosaïque calculée sur l'image d'origine et alignée sur une grille fixe : l'aperçu
    /// partiel et le rendu final donnent exactement le même résultat.
    fn pixelate(&self, g: &Gfx, area: R, width: f32, visible: R) {
        let block = 14 + width as i32;
        let area = area.intersect(&self.base.bounds());
        let seen = area.intersect(&visible);
        if seen.is_empty() {
            return;
        }
        let px = self.base.pixels();
        for by in seen.y0.div_euclid(block)..=(seen.y1 - 1).div_euclid(block) {
            for bx in seen.x0.div_euclid(block)..=(seen.x1 - 1).div_euclid(block) {
                let cell = R::xywh(bx * block, by * block, block, block).intersect(&area);
                let (mut r, mut gr, mut b) = (0, 0, 0);
                for y in cell.y0..cell.y1 {
                    let row = (y * self.base.w) as usize;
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

    fn draw_caret(&self, g: &Gfx, t: &Shape) {
        let size = t.font_size();
        let (x, y) = (t.pts[0].0 as f32 + 0.5, t.pts[0].1 as f32 + 0.5);
        let line = g.measure("|", Font::Bold, size).1;
        let row = t.text.matches('\n').count() as f32;
        let last = t.text.rsplit('\n').next().unwrap_or("");
        let cx = x + if last.is_empty() { 0.0 } else { g.measure(last, Font::Bold, size).0 };
        let top = y + row * line;
        g.lines(&[(cx + 1.0, top + 2.0), (cx + 1.0, top + line - 2.0)], 0xFFFFFFFF, 4.0);
        g.lines(&[(cx + 1.0, top + 2.0), (cx + 1.0, top + line - 2.0)], t.color, 2.0);
    }

    fn chip(&self, g: &Gfx, text: &str, x: i32, y: i32, s: f32, within: &R) {
        let (w, h) = g.measure(text, Font::Ui, 12.5 * s);
        let r = R::xywh(x, y, (w + 14.0 * s) as i32, (h + 6.0 * s) as i32).shifted_into(within);
        g.round(r, 5.0 * s, PANEL);
        g.text(text, r.x0 as f32 + 7.0 * s, r.y0 as f32 + 3.0 * s, Font::Ui, 12.5 * s, INK);
    }

    fn draw_frame(&self, g: &Gfx, sel: R) {
        let mon = self.monitor_at((sel.x0, sel.y0));
        let s = mon.scale;
        g.frame(sel, ACCENT, (1.5 * s).round().max(1.0) as i32);
        if self.editing {
            for (_, p) in self.handle_points() {
                g.disc(p.0 as f32, p.1 as f32, 5.0 * s, 0xFFFFFFFF);
                g.disc(p.0 as f32, p.1 as f32, 3.5 * s, ACCENT);
            }
        }
        let label = format!("{} × {}", sel.w(), sel.h());
        self.chip(g, &label, sel.x0, sel.y0 - (30.0 * s) as i32, s, &mon.rect);
    }

    fn draw_magnifier(&self, g: &Gfx) {
        let (r, cell) = self.magnifier();
        let s = self.monitor_at(self.mouse).scale;
        let side = cell * 15;
        g.fill(r.inflate(2), ACCENT);
        g.fill(r, PANEL);
        g.flush();
        let (mx, my) = self.mouse;
        // Seule la partie de la loupe située dans l'image est copiée.
        let src = R::xywh(mx - 7, my - 7, 15, 15).intersect(&self.base.bounds());
        unsafe {
            let _ = StretchBlt(
                self.back.dc,
                r.x0 + (src.x0 - mx + 7) * cell,
                r.y0 + (src.y0 - my + 7) * cell,
                src.w() * cell,
                src.h() * cell,
                Some(self.base.dc),
                src.x0,
                src.y0,
                src.w(),
                src.h(),
                SRCCOPY,
            );
        }
        let center = R::xywh(r.x0 + 7 * cell, r.y0 + 7 * cell, cell, cell);
        g.frame(center, 0xFF000000, 2);
        g.frame(center, 0xFFFFFFFF, 1);
        let c = self.base.pixels()[(my * self.base.w + mx) as usize] & 0xFFFFFF;
        let y = r.y0 as f32 + side as f32 + 12.0 * s;
        g.text_centered(&format!("{mx}, {my}  #{c:06X}"), r.x0 as f32 + side as f32 / 2.0, y, Font::Ui, 12.0 * s, INK);
    }

    fn draw_toolbar(&self, g: &Gfx) {
        let (panel, s, buttons) = self.toolbar();
        g.round(panel.inflate(1), 9.0 * s, 0xFF4A4A4D);
        g.round(panel, 8.0 * s, PANEL);
        for (b, r) in &buttons {
            let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
            let hover = self.hover == Some(*b);
            let active = *b == Btn::Copy || matches!(b, Btn::Tool(t) if self.tool == Some(*t));
            if active {
                g.round(r.inflate(-1), 6.0 * s, ACCENT);
            } else if hover && !matches!(b, Btn::Color(_)) {
                g.round(r.inflate(-1), 6.0 * s, 0xFF3E3E42);
            }
            let enabled = match b {
                Btn::Undo => !self.shapes.is_empty(),
                Btn::Redo => !self.redo.is_empty(),
                _ => true,
            };
            let ink = if enabled { INK } else { 0xFF6A6A6E };
            let icon = |glyph: &str| g.text_centered(glyph, cx, cy, Font::Icons, 16.0 * s, ink);
            let (d, t) = (7.0 * s, 1.8 * s);
            match b {
                Btn::Tool(Tool::Pen) => icon("\u{E70F}"),
                Btn::Tool(Tool::Marker) => icon("\u{E7E6}"),
                Btn::Tool(Tool::Line) => g.lines(&[(cx - d, cy + d), (cx + d, cy - d)], ink, t),
                Btn::Tool(Tool::Arrow) => {
                    g.lines(&[(cx - d, cy + d), (cx + d, cy - d)], ink, t);
                    g.lines(&[(cx - d * 0.1, cy - d), (cx + d, cy - d), (cx + d, cy + d * 0.1)], ink, t);
                }
                Btn::Tool(Tool::Rect) => g.rect(cx - d, cy - d * 0.8, d * 2.0, d * 1.6, ink, t),
                Btn::Tool(Tool::Ellipse) => g.ellipse(cx - d, cy - d * 0.8, d * 2.0, d * 1.6, ink, t),
                Btn::Tool(Tool::Text) => g.text_centered("T", cx, cy, Font::Bold, 18.0 * s, ink),
                Btn::Tool(Tool::Step) => {
                    g.ellipse(cx - d * 1.1, cy - d * 1.1, d * 2.2, d * 2.2, ink, t * 0.9);
                    g.text_centered("1", cx, cy, Font::Bold, 11.0 * s, ink);
                }
                Btn::Tool(Tool::Pixelate) => {
                    let c = (4.5 * s) as i32;
                    for i in 0..9 {
                        let cell = R::xywh(cx as i32 - c * 3 / 2 + i % 3 * c, cy as i32 - c * 3 / 2 + i / 3 * c, c, c);
                        g.fill(cell, if i % 2 == 0 { ink } else { 0xFF85858A });
                    }
                }
                Btn::Color(i) => {
                    let ring = if self.color == *i { INK } else if hover { 0xFF9A9A9E } else { 0xFF4A4A4D };
                    g.disc(cx, cy, 9.5 * s, ring);
                    g.disc(cx, cy, 7.5 * s, PANEL);
                    g.disc(cx, cy, 6.5 * s, COLORS[*i]);
                }
                Btn::Size => g.disc(cx, cy, (1.5 + self.width * 0.45).min(11.0) * s, ink),
                Btn::Undo => icon("\u{E7A7}"),
                Btn::Redo => icon("\u{E7A6}"),
                Btn::SaveAs => icon("\u{E792}"),
                Btn::Save => icon("\u{E74E}"),
                Btn::Close => icon("\u{E711}"),
                Btn::Copy => icon("\u{E8C8}"),
            }
        }
        if let Some((b, r)) = buttons.iter().find(|b| self.hover == Some(b.0)) {
            let mon = self.sel_monitor().rect;
            let h = (30.0 * s) as i32;
            let y = if panel.y1 + h <= mon.y1 { panel.y1 + (5.0 * s) as i32 } else { panel.y0 - h };
            self.chip(g, &self.tooltip(*b), r.x0, y, s, &mon);
        }
    }

    fn tooltip(&self, b: Btn) -> String {
        match b {
            Btn::Tool(t) => TOOLS.iter().find(|x| x.0 == t).unwrap().2.into(),
            Btn::Color(_) => "Couleur".into(),
            Btn::Size => format!("Épaisseur : {} (molette)", self.width),
            Btn::Undo => "Annuler (Ctrl+Z)".into(),
            Btn::Redo => "Rétablir (Ctrl+Y)".into(),
            Btn::SaveAs => "Enregistrer sous… (Ctrl+Maj+S)".into(),
            Btn::Save => "Enregistrer (Ctrl+S)".into(),
            Btn::Close => "Fermer (Échap)".into(),
            Btn::Copy => "Copier (Entrée)".into(),
        }
    }
}

/// Avec Maj : carrés et cercles parfaits, lignes par pas de 45°.
fn constrain(tool: Tool, a: Pt, p: Pt) -> Pt {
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

// ---- Fenêtre ----

pub type Done = fn(Outcome, Box<Overlay>);

struct Host {
    overlay: Box<Overlay>,
    done: Done,
}

const CLASS: PCWSTR = w!("RustSnapOverlay");

/// Affiche l'éditeur par-dessus tous les écrans. `done` est appelé une fois la fenêtre détruite.
pub fn show(overlay: Overlay, origin: Pt, done: Done) -> Result<()> {
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: crate::hinstance(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class); // Échoue sans conséquence si la classe existe déjà.
        let (w, h) = (overlay.base.w, overlay.base.h);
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
        let host = Box::new(Host { overlay: Box::new(overlay), done });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(host) as isize);
        // Windows n'accorde le premier plan qu'au processus ayant reçu la dernière entrée :
        // un déplacement de souris nul nous donne ce droit.
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = UpdateWindow(hwnd);
    }
    Ok(())
}

/// Met à jour l'état et ne redessine que ce qui a changé.
fn update(hwnd: HWND, f: impl FnOnce(&mut Overlay) -> Option<Outcome>) {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Host;
        let Some(host) = ptr.as_mut() else { return };
        let o = &mut host.overlay;
        let before = o.dirty();
        let outcome = f(o);
        for r in before.into_iter().chain(o.dirty()) {
            let _ = InvalidateRect(Some(hwnd), Some(&r.into()), false);
        }
        if let Ok(c) = LoadCursorW(None, o.cursor()) {
            SetCursor(Some(c));
        }
        if let Some(outcome) = outcome {
            finish(hwnd, outcome);
        }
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

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
    match msg {
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Host;
            if let Some(host) = ptr.as_ref() {
                host.overlay.paint(dc, ps.rcPaint.into());
            }
            let _ = EndPaint(hwnd, &ps);
        },
        WM_ERASEBKGND | WM_SETCURSOR => return LRESULT(1),
        // La fenêtre couvre plusieurs écrans : elle garde sa taille en pixels physiques.
        WM_DPICHANGED => {}
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe { SetCapture(hwnd) };
            update(hwnd, |o| if msg == WM_LBUTTONDOWN { o.mouse_down(p) } else { o.double_click(p) });
        }
        WM_MOUSEMOVE => update(hwnd, |o| {
            o.mouse_move(p, down(VK_SHIFT));
            None
        }),
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            // La position du relâchement fait foi, même sans WM_MOUSEMOVE juste avant.
            update(hwnd, |o| {
                o.mouse_move(p, down(VK_SHIFT));
                o.mouse_up()
            });
        }
        WM_RBUTTONUP => update(hwnd, |o| o.right_click()),
        WM_MOUSEWHEEL => update(hwnd, |o| {
            o.wheel((wp.0 >> 16) as i16 > 0);
            None
        }),
        WM_KEYDOWN => update(hwnd, |o| o.key(wp.0 as u16, down(VK_CONTROL) && !down(VK_MENU), down(VK_SHIFT))),
        WM_CHAR => update(hwnd, |o| {
            o.char(wp.0 as u16);
            None
        }),
        WM_CLOSE | WM_DISPLAYCHANGE => finish(hwnd, Outcome::Cancel),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Overlay {
        let mut base = Dib::new(1600, 900).unwrap();
        for (i, p) in base.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (i as u32 % 1600, i as u32 / 1600);
            *p = (90 + x / 16) << 16 | (110 + y / 9) << 8 | 200;
        }
        let g = Gfx::new(base.dc);
        g.fill(R::new(200, 120, 1300, 700), 0xFFFFFFFF);
        for i in 0..14 {
            g.text("Texte d'exemple 1234 5678, ligne confidentielle", 230.0, 140.0 + i as f32 * 38.0, Font::Ui, 22.0, 0xFF222222);
        }
        drop(g);
        let mon = vec![Monitor { rect: R::new(0, 0, 1600, 900), scale: 1.25 }];
        Overlay::new(base, vec![R::new(200, 120, 1300, 700)], mon, (400, 300), false, 0, 4.0).unwrap()
    }

    fn drag(o: &mut Overlay, a: Pt, b: Pt) {
        o.mouse_move(a, false);
        assert_eq!(o.mouse_down(a), None);
        o.mouse_move(((a.0 + b.0) / 2, (a.1 + b.1) / 2 + 8), false);
        o.mouse_move(b, false);
        assert_eq!(o.mouse_up(), None);
    }

    fn dump(name: &str, img: &Image) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), crate::output::encode_png(img).unwrap()).unwrap();
    }
    fn screen(o: &Overlay) -> Image {
        let d = Dib::new(o.base.w, o.base.h).unwrap();
        o.paint(d.dc, d.bounds());
        d.to_image()
    }

    #[test]
    fn clic_selectionne_la_fenetre() {
        let mut o = sample();
        assert_eq!(o.sel, Some(R::new(200, 120, 1300, 700)));
        dump("1-selection.png", &screen(&o));
        o.mouse_down((400, 300));
        o.mouse_up();
        assert!(o.editing);
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (1100, 580));
        assert_eq!(img.px[0], 0xFFFFFF);
    }

    #[test]
    fn glisser_selectionne_une_zone_exacte() {
        let mut o = sample();
        drag(&mut o, (500, 400), (101, 51));
        assert_eq!(o.sel, Some(R::new(101, 51, 501, 401)));
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (400, 350));
        assert_eq!(img.px[0], o.base.pixels()[51 * 1600 + 101] & 0xFFFFFF);
    }

    #[test]
    fn annotations_annuler_et_rendu() {
        let mut o = sample();
        drag(&mut o, (150, 90), (1350, 740));
        let clean = o.render().unwrap().px;
        for (tool, a, b) in [
            (Tool::Pen, (900, 150), (1200, 200)),
            (Tool::Marker, (230, 200), (700, 192)),
            (Tool::Line, (800, 250), (1200, 260)),
            (Tool::Arrow, (1200, 450), (800, 330)),
            (Tool::Rect, (220, 290), (740, 330)),
            (Tool::Ellipse, (850, 480), (1250, 640)),
            (Tool::Pixelate, (225, 440), (750, 560)),
        ] {
            o.press(Btn::Tool(tool));
            drag(&mut o, a, b);
        }
        o.press(Btn::Color(4));
        for p in [(180, 310), (180, 500)] {
            o.press(Btn::Tool(Tool::Step));
            o.tool = Some(Tool::Step);
            o.mouse_down(p);
            o.mouse_up();
        }
        o.press(Btn::Tool(Tool::Text));
        o.mouse_down((900, 560));
        o.mouse_up();
        "Été 🙂".encode_utf16().for_each(|u| o.char(u));
        assert_eq!(o.typing.as_ref().unwrap().text, "Été 🙂");
        o.mouse_move((o.toolbar().2[3].1.x0 + 5, o.toolbar().2[3].1.y0 + 5), false);
        dump("2-editeur.png", &screen(&o));

        // La sélection affichée est identique à l'image exportée, hors poignées et curseur.
        o.commit_text();
        let shown = screen(&o);
        let img = o.render().unwrap();
        dump("3-rendu.png", &img);
        for y in 20..img.h - 20 {
            let s = ((y + 90) * 1600 + 150 + 20) as usize;
            let d = (y * img.w + 20) as usize;
            let n = img.w as usize - 40;
            assert!(shown.px[s..s + n] == img.px[d..d + n], "ligne {y}");
        }

        assert_eq!(o.shapes.len(), 10);
        for _ in 0..10 {
            o.key(b'Z' as u16, true, false);
        }
        assert!(o.render().unwrap().px == clean);
        o.key(b'Y' as u16, true, false);
        assert_eq!(o.shapes.len(), 1);
    }

    /// Un redessin partiel doit donner la même image qu'un redessin complet.
    #[test]
    fn redessin_partiel_identique() {
        let mut o = sample();
        let d = Dib::new(1600, 900).unwrap();
        o.paint(d.dc, d.bounds());
        let step = |o: &mut Overlay, f: &dyn Fn(&mut Overlay)| {
            let before = o.dirty();
            f(o);
            for r in before.into_iter().chain(o.dirty()) {
                o.paint(d.dc, r);
            }
            assert!(d.to_image().px == screen(o).px);
        };
        step(&mut o, &|o| o.mouse_move((50, 60), false));
        step(&mut o, &|o| o.mouse_move((300, 200), false));
        step(&mut o, &|o| { let _ = o.mouse_down((300, 200)); });
        step(&mut o, &|o| o.mouse_move((900, 600), false));
        step(&mut o, &|o| { let _ = o.mouse_up(); });
        step(&mut o, &|o| { let _ = o.press(Btn::Tool(Tool::Pixelate)); });
        step(&mut o, &|o| { let _ = o.mouse_down((350, 250)); });
        step(&mut o, &|o| o.mouse_move((612, 433), false));
        step(&mut o, &|o| o.mouse_move((507, 391), false));
        step(&mut o, &|o| { let _ = o.mouse_up(); });
        step(&mut o, &|o| { let _ = o.key(VK_RIGHT.0, false, true); });
    }

    #[test]
    fn redimensionner_au_dela_du_bord_oppose() {
        let mut o = sample();
        drag(&mut o, (400, 300), (600, 500));
        drag(&mut o, (400, 400), (800, 400));
        assert_eq!(o.sel, Some(R::new(600, 300, 801, 501)));
    }

    #[test]
    fn echap_et_copie_rapide() {
        let mut o = sample();
        assert_eq!(o.key(VK_ESCAPE.0, false, false), Some(Outcome::Cancel));
        o.quick = true;
        o.mouse_down((10, 10));
        o.mouse_move((90, 90), false);
        assert_eq!(o.mouse_up(), Some(Outcome::Copy));
    }
}
