//! Fenêtre principale : nouvelle capture, aperçu et annotations.
//! `Editor` contient la logique, sans dépendre d'une fenêtre ; la partie Win32 est en bas.

use crate::gfx::{Dib, Font, Gfx, Image, Pt, R};
use crate::overlay::{SNIPS, Snip, chip};
use crate::shapes::{ACCENT, COLORS, Shape, Tool, constrain};
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub const SHAPE_TOOLS: [(Tool, &str); 4] = [
    (Tool::Line, "Ligne\tL"),
    (Tool::Arrow, "Flèche\tF"),
    (Tool::Rect, "Rectangle\tR"),
    (Tool::Ellipse, "Ellipse\tE"),
];
pub const DELAYS: [u32; 4] = [0, 3, 5, 10];
const MAX_WIDTH: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    New,
    Mode,
    Delay,
    Tool(Tool),
    Shapes,
    Style,
    Crop,
    CropOk,
    CropCancel,
    Undo,
    Redo,
    Copy,
    Save,
    More,
}

/// Réglages de dessin conservés d'une session à l'autre.
#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub color: usize,
    pub marker: usize,
    pub width: f32,
}

#[derive(Clone)]
struct State {
    shapes: Vec<Shape>,
    /// Partie de l'image conservée après rognage.
    view: R,
}

struct Picture {
    base: Dib,
    /// Image et annotations, à l'échelle 1.
    comp: Dib,
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
    /// Tracé en cours ou texte en cours de frappe.
    live: Option<Shape>,
    typing: bool,
    crop: Option<R>,
    unsaved: bool,
}

impl Picture {
    fn new(img: &Image) -> Result<Picture> {
        let mut base = Dib::new(img.w, img.h)?;
        base.pixels_mut().copy_from_slice(&img.px);
        let view = base.bounds();
        let p = Picture {
            comp: Dib::new(img.w, img.h)?,
            base,
            state: State { shapes: vec![], view },
            undo: vec![],
            redo: vec![],
            live: None,
            typing: false,
            crop: None,
            unsaved: false,
        };
        p.compose(view);
        Ok(p)
    }
    fn compose(&self, r: R) {
        let r = r.intersect(&self.base.bounds());
        if r.is_empty() {
            return;
        }
        self.comp.blit(&self.base, r, (r.x0, r.y0));
        let g = Gfx::new(self.comp.dc);
        g.clip(r);
        for s in self.state.shapes.iter().chain(&self.live) {
            s.draw(&g, &self.base, r);
        }
        g.flush();
    }
    fn compose_all(&self) {
        self.compose(self.base.bounds());
    }
    /// À appeler avant toute modification annulable.
    fn checkpoint(&mut self) {
        self.undo.push(self.state.clone());
        self.redo.clear();
        self.unsaved = true;
    }
    fn commit(&mut self) {
        let typing = std::mem::take(&mut self.typing);
        if let Some(s) = self.live.take()
            && !(typing && s.text.trim().is_empty())
        {
            self.checkpoint();
            self.state.shapes.push(s);
        }
        self.compose_all();
    }
    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(s) = from.pop() {
            to.push(std::mem::replace(&mut self.state, s));
            self.unsaved = true;
        }
        self.compose_all();
    }
}

#[derive(Clone, Copy)]
enum Drag {
    None,
    Draw,
    Erase { started: bool },
    /// Bords déplacés : 1 gauche, 2 haut, 4 droite, 8 bas ; 0 déplace tout le cadre.
    Crop { edges: u8, last: Pt },
    Pan { last: Pt },
    Slider,
}

struct Theme {
    bg: u32,
    bar: u32,
    hover: u32,
    line: u32,
    ink: u32,
    faint: u32,
}
const DARK: Theme = Theme {
    bg: 0xFF202020,
    bar: 0xFF2B2B2B,
    hover: 0xFF3D3D3D,
    line: 0xFF454545,
    ink: 0xFFF3F3F3,
    faint: 0xFF7A7A7A,
};
const LIGHT: Theme = Theme {
    bg: 0xFFEFEFEF,
    bar: 0xFFFAFAFA,
    hover: 0xFFE6E6E6,
    line: 0xFFD6D6D6,
    ink: 0xFF1B1B1B,
    faint: 0xFFA0A0A0,
};

/// Rapport entre l'image et la fenêtre : `client = origine + (image - vue) * z`.
struct Map {
    z: f32,
    ox: f32,
    oy: f32,
    view: R,
}
impl Map {
    fn to_image(&self, p: Pt) -> Pt {
        (
            self.view.x0 + ((p.0 as f32 - self.ox) / self.z).floor() as i32,
            self.view.y0 + ((p.1 as f32 - self.oy) / self.z).floor() as i32,
        )
    }
    fn to_client(&self, p: Pt) -> (f32, f32) {
        ((p.0 - self.view.x0) as f32 * self.z + self.ox, (p.1 - self.view.y0) as f32 * self.z + self.oy)
    }
    fn rect(&self, r: R) -> R {
        let (a, b) = (self.to_client((r.x0, r.y0)), self.to_client((r.x1, r.y1)));
        R::new(a.0.round() as i32, a.1.round() as i32, b.0.round() as i32, b.1.round() as i32)
    }
}

pub struct Editor {
    back: Dib,
    scale: f32,
    dark: bool,
    pic: Option<Picture>,
    tool: Option<Tool>,
    shape: Tool,
    pub style: Style,
    pub snip: Snip,
    pub delay: u32,
    /// `None` : ajusté à la fenêtre.
    zoom: Option<f32>,
    /// Décalage de l'image par rapport au centre, en pixels de la fenêtre.
    pan: (f32, f32),
    drag: Drag,
    mouse: Pt,
    hover: Option<Cmd>,
    flyout: bool,
    status: Option<&'static str>,
    high_surrogate: u16,
}

impl Editor {
    pub fn new(size: Pt, scale: f32, dark: bool, style: Style, snip: Snip, delay: u32) -> Result<Editor> {
        Ok(Editor {
            back: Dib::new(size.0.max(1), size.1.max(1))?,
            scale,
            dark,
            pic: None,
            tool: None,
            shape: Tool::Arrow,
            style: Style {
                color: style.color.min(COLORS.len() - 1),
                marker: style.marker.min(COLORS.len() - 1),
                width: style.width.clamp(1.0, MAX_WIDTH),
            },
            snip,
            delay,
            zoom: None,
            pan: (0.0, 0.0),
            drag: Drag::None,
            mouse: (-1, -1),
            hover: None,
            flyout: false,
            status: None,
            high_surrogate: 0,
        })
    }

    pub fn set_image(&mut self, img: &Image) -> Result<()> {
        self.pic = Some(Picture::new(img)?);
        (self.zoom, self.pan, self.drag) = (None, (0.0, 0.0), Drag::None);
        Ok(())
    }

    fn unsaved(&self) -> bool {
        self.pic.as_ref().is_some_and(|p| p.unsaved || p.typing)
    }

    /// Image finale, telle qu'affichée.
    pub fn flatten(&mut self) -> Option<Image> {
        let p = self.pic.as_mut()?;
        if p.live.is_some() {
            p.commit();
        }
        let v = p.state.view;
        let out = Dib::new(v.w(), v.h()).ok()?;
        out.blit(&p.comp, v, (0, 0));
        Some(out.to_image())
    }

    // ---- Disposition ----

    fn u(&self, v: f32) -> i32 {
        (v * self.scale) as i32
    }
    fn theme(&self) -> &'static Theme {
        if self.dark { &DARK } else { &LIGHT }
    }

    /// Boutons visibles et hauteur totale des barres.
    fn layout(&self) -> (Vec<(Cmd, R)>, i32) {
        let width = self.back.w as f32 / self.scale;
        let mut out = vec![];
        let mut row = |mut x: f32, y: f32, items: &[(Cmd, f32)]| {
            for (c, w) in items {
                out.push((*c, R::new(self.u(x), self.u(y + 5.0), self.u(x + w), self.u(y + 43.0))));
                x += w + 2.0;
            }
            x
        };
        let left = row(8.0, 0.0, &[(Cmd::New, 108.0), (Cmd::Mode, 56.0), (Cmd::Delay, 62.0)]);
        let Some(pic) = &self.pic else {
            row(width - 48.0, 0.0, &[(Cmd::More, 40.0)]);
            return (out, self.u(48.0));
        };
        let right = width - 8.0 - 3.0 * 42.0;
        row(right, 0.0, &[(Cmd::Copy, 40.0), (Cmd::Save, 40.0), (Cmd::More, 40.0)]);
        let tools: Vec<(Cmd, f32)> = if pic.crop.is_some() {
            vec![(Cmd::CropOk, 112.0), (Cmd::CropCancel, 112.0)]
        } else {
            [
                Cmd::Tool(Tool::Pen),
                Cmd::Tool(Tool::Marker),
                Cmd::Tool(Tool::Eraser),
                Cmd::Shapes,
                Cmd::Tool(Tool::Text),
                Cmd::Tool(Tool::Step),
                Cmd::Tool(Tool::Pixelate),
                Cmd::Style,
                Cmd::Crop,
                Cmd::Undo,
                Cmd::Redo,
            ]
            .map(|c| (c, if c == Cmd::Shapes { 54.0 } else { 38.0 }))
            .to_vec()
        };
        let total: f32 = tools.iter().map(|t| t.1 + 2.0).sum();
        let center = (width - total) / 2.0;
        // Fenêtre étroite : les outils passent sur une seconde ligne.
        if left + 8.0 + total <= right {
            row(center.clamp(left + 8.0, right - total), 0.0, &tools);
            (out, self.u(48.0))
        } else {
            row(center.max(4.0), 44.0, &tools);
            (out, self.u(92.0))
        }
    }

    fn button(&self, c: Cmd) -> Option<R> {
        self.layout().0.into_iter().find(|b| b.0 == c).map(|b| b.1)
    }
    fn hit(&self, p: Pt) -> Option<Cmd> {
        self.layout().0.into_iter().find(|b| b.1.contains(p)).map(|b| b.0)
    }

    /// Panneau, pastilles de couleur, piste du curseur d'épaisseur.
    fn flyout_rects(&self) -> Option<(R, Vec<R>, R)> {
        let b = self.button(Cmd::Style).filter(|_| self.flyout)?;
        let (w, h) = (self.u(250.0), self.u(104.0));
        let panel = R::xywh((b.x0 + b.x1 - w) / 2, b.y1 + self.u(8.0), w, h).shifted_into(&self.back.bounds());
        let dots = (0..COLORS.len() as i32)
            .map(|i| R::xywh(panel.x0 + self.u(13.0) + i * self.u(32.0), panel.y0 + self.u(12.0), self.u(32.0), self.u(32.0)))
            .collect();
        let track = R::new(panel.x0 + self.u(20.0), panel.y0 + self.u(60.0), panel.x1 - self.u(56.0), panel.y0 + self.u(88.0));
        Some((panel, dots, track))
    }

    fn canvas(&self) -> R {
        R::new(0, self.layout().1, self.back.w, self.back.h)
    }

    fn map(&self) -> Option<Map> {
        let pic = self.pic.as_ref()?;
        // Pendant le rognage, on revoit toute l'image.
        let view = if pic.crop.is_some() { pic.base.bounds() } else { pic.state.view };
        let c = self.canvas();
        let m = self.u(16.0) * 2;
        let (cw, ch) = ((c.w() - m).max(1) as f32, (c.h() - m).max(1) as f32);
        let fit = (cw / view.w() as f32).min(ch / view.h() as f32).min(1.0);
        let z = self.zoom.unwrap_or(fit);
        let (w, h) = (view.w() as f32 * z, view.h() as f32 * z);
        let (px, py) = (((w - cw) / 2.0).max(0.0), ((h - ch) / 2.0).max(0.0));
        let ox = c.x0 as f32 + (c.w() as f32 - w) / 2.0 + self.pan.0.clamp(-px, px);
        let oy = c.y0 as f32 + (c.h() as f32 - h) / 2.0 + self.pan.1.clamp(-py, py);
        Some(Map { z, ox: ox.round(), oy: oy.round(), view })
    }

    fn zoom_at(&mut self, up: bool) {
        let Some(m) = self.map() else { return };
        let z = (m.z * if up { 1.25 } else { 0.8 }).clamp(0.05, 16.0);
        // Le point sous le curseur reste sous le curseur.
        let (mx, my) = (self.mouse.0 as f32, self.mouse.1 as f32);
        let k = z / m.z;
        let c = self.canvas();
        let ox = mx - (mx - m.ox) * k;
        let oy = my - (my - m.oy) * k;
        self.zoom = Some(z);
        self.pan = (
            ox - (c.x0 as f32 + (c.w() as f32 - m.view.w() as f32 * z) / 2.0),
            oy - (c.y0 as f32 + (c.h() as f32 - m.view.h() as f32 * z) / 2.0),
        );
        self.clamp_pan();
    }
    /// Mémorise le décalage réellement affiché, pour que le défilement reste réactif aux bords.
    fn clamp_pan(&mut self) {
        let Some(m) = self.map() else { return };
        let c = self.canvas();
        self.pan = (
            m.ox - (c.x0 as f32 + (c.w() as f32 - m.view.w() as f32 * m.z) / 2.0),
            m.oy - (c.y0 as f32 + (c.h() as f32 - m.view.h() as f32 * m.z) / 2.0),
        );
    }

    // ---- Commandes ----

    pub fn set_tool(&mut self, t: Tool) {
        self.commit();
        if SHAPE_TOOLS.iter().any(|s| s.0 == t) {
            self.shape = t;
        }
        self.tool = Some(t);
    }
    fn commit(&mut self) {
        if let Some(p) = &mut self.pic
            && p.live.is_some()
        {
            p.commit();
        }
    }
    fn color_index(&mut self) -> &mut usize {
        if self.tool == Some(Tool::Marker) { &mut self.style.marker } else { &mut self.style.color }
    }
    fn color(&self) -> u32 {
        COLORS[if self.tool == Some(Tool::Marker) { self.style.marker } else { self.style.color }]
    }

    /// Exécute une commande interne, ou la renvoie si elle concerne la fenêtre.
    fn run(&mut self, c: Cmd) -> Option<Cmd> {
        self.commit();
        let flyout = std::mem::take(&mut self.flyout);
        let enabled = self.pic.is_some();
        match c {
            Cmd::New | Cmd::Mode | Cmd::Delay | Cmd::More => return Some(c),
            _ if !enabled => {}
            Cmd::Copy | Cmd::Save | Cmd::Shapes => return Some(c),
            // Un second clic sur l'outil ouvre ses réglages, comme dans l'Outil Capture.
            Cmd::Tool(t) if self.tool == Some(t) => self.flyout = !flyout && t != Tool::Eraser,
            Cmd::Tool(t) => self.set_tool(t),
            Cmd::Style => self.flyout = !flyout,
            Cmd::Undo | Cmd::Redo => self.pic.as_mut().unwrap().step(c == Cmd::Undo),
            Cmd::Crop => {
                let p = self.pic.as_mut().unwrap();
                p.crop = Some(p.state.view);
                (self.zoom, self.pan) = (None, (0.0, 0.0));
            }
            Cmd::CropOk | Cmd::CropCancel => {
                let p = self.pic.as_mut().unwrap();
                if let Some(r) = p.crop.take()
                    && c == Cmd::CropOk
                    && r != p.state.view
                {
                    p.checkpoint();
                    p.state.view = r;
                }
                (self.zoom, self.pan) = (None, (0.0, 0.0));
            }
        }
        self.hover = self.hit(self.mouse);
        None
    }

    // ---- Souris et clavier ----

    fn crop_edges(&self, p: Pt) -> Option<u8> {
        let r = self.map()?.rect(self.pic.as_ref()?.crop?);
        let t = self.u(10.0);
        if !r.inflate(t).contains(p) {
            return None;
        }
        let x = if (p.0 - r.x0).abs() <= t { 1 } else if (p.0 - r.x1).abs() <= t { 4 } else { 0 };
        let y = if (p.1 - r.y0).abs() <= t { 2 } else if (p.1 - r.y1).abs() <= t { 8 } else { 0 };
        Some(x | y)
    }

    fn slide(&mut self, x: i32) {
        if let Some((_, _, t)) = self.flyout_rects() {
            let v = (x - t.x0) as f32 / t.w() as f32 * (MAX_WIDTH - 1.0) + 1.0;
            self.style.width = v.round().clamp(1.0, MAX_WIDTH);
        }
    }

    fn mouse_down(&mut self, p: Pt) -> Option<Cmd> {
        self.mouse = p;
        self.status = None;
        if let Some((panel, dots, track)) = self.flyout_rects() {
            if panel.contains(p) {
                if let Some(i) = dots.iter().position(|d| d.contains(p)) {
                    *self.color_index() = i;
                } else if track.inflate(self.u(6.0)).contains(p) {
                    self.drag = Drag::Slider;
                    self.slide(p.0);
                }
                return None;
            }
            // Un clic ailleurs ferme seulement le panneau.
            if self.hit(p).is_none() {
                self.flyout = false;
                return None;
            }
        }
        if let Some(c) = self.hit(p) {
            return self.run(c);
        }
        if !self.canvas().contains(p) {
            return None;
        }
        self.commit();
        let m = self.map()?;
        let ip = m.to_image(p);
        if self.pic.as_ref()?.crop.is_some() {
            if let Some(edges) = self.crop_edges(p) {
                self.drag = Drag::Crop { edges, last: ip };
            }
            return None;
        }
        let Some(tool) = self.tool else {
            self.drag = Drag::Pan { last: p };
            return None;
        };
        if !m.view.contains(ip) {
            return None;
        }
        if tool == Tool::Eraser {
            self.drag = Drag::Erase { started: false };
            self.erase(ip, m.z);
            return None;
        }
        let mut s = Shape { tool, pts: vec![ip], color: self.color(), width: self.style.width, text: String::new() };
        let pic = self.pic.as_mut()?;
        match tool {
            Tool::Text => {
                s.pts[0].1 -= (s.font_size() * 0.7) as i32;
                pic.typing = true;
            }
            Tool::Step => {
                let n = pic.state.shapes.iter().filter(|s| s.tool == Tool::Step).count() + 1;
                s.text = n.to_string();
                pic.live = Some(s);
                pic.commit();
                return None;
            }
            _ => self.drag = Drag::Draw,
        }
        let r = s.bounds();
        pic.live = Some(s);
        pic.compose(r);
        None
    }

    fn erase(&mut self, p: Pt, z: f32) {
        let Some(pic) = &mut self.pic else { return };
        let g = Gfx::new(pic.comp.dc);
        // Le tracé du dessus part en premier.
        let hit = pic.state.shapes.iter().rposition(|s| s.hit(&g, p, 6.0 * self.scale / z));
        drop(g);
        if let (Some(i), Drag::Erase { started }) = (hit, &mut self.drag) {
            // Un seul geste de gomme s'annule en une fois.
            if !std::mem::replace(started, true) {
                pic.checkpoint();
            }
            pic.state.shapes.remove(i);
            pic.compose_all();
        }
    }

    fn mouse_move(&mut self, p: Pt, shift: bool) -> bool {
        let old = std::mem::replace(&mut self.mouse, p);
        let Some(m) = self.map() else {
            let before = self.hover;
            self.hover = self.hit(p);
            return before != self.hover;
        };
        let ip = m.to_image(p);
        match self.drag {
            Drag::None => {
                let before = self.hover;
                self.hover = self.hit(p);
                return before != self.hover;
            }
            Drag::Slider => self.slide(p.0),
            Drag::Pan { last } => {
                self.pan = (self.pan.0 + (p.0 - last.0) as f32, self.pan.1 + (p.1 - last.1) as f32);
                self.clamp_pan();
                self.drag = Drag::Pan { last: p };
            }
            Drag::Erase { .. } => {
                // Les mouvements rapides sautent des pixels : on gomme aussi entre deux positions.
                let from = m.to_image(old);
                let n = ((ip.0 - from.0).abs().max((ip.1 - from.1).abs()) / 4).clamp(1, 200);
                for i in 1..=n {
                    self.erase((from.0 + (ip.0 - from.0) * i / n, from.1 + (ip.1 - from.1) * i / n), m.z);
                }
            }
            Drag::Crop { edges, last } => {
                let min = 8;
                let b = m.view;
                let q = (ip.0.clamp(b.x0, b.x1), ip.1.clamp(b.y0, b.y1));
                let Some(r) = self.pic.as_mut().and_then(|p| p.crop.as_mut()) else { return false };
                if edges == 0 {
                    *r = r.offset(q.0 - last.0, q.1 - last.1).shifted_into(&b);
                }
                if edges & 1 != 0 {
                    r.x0 = q.0.min(r.x1 - min).max(b.x0);
                }
                if edges & 2 != 0 {
                    r.y0 = q.1.min(r.y1 - min).max(b.y0);
                }
                if edges & 4 != 0 {
                    r.x1 = q.0.max(r.x0 + min).min(b.x1);
                }
                if edges & 8 != 0 {
                    r.y1 = q.1.max(r.y0 + min).min(b.y1);
                }
                self.drag = Drag::Crop { edges, last: q };
            }
            Drag::Draw => {
                let Some(pic) = &mut self.pic else { return false };
                let Some(s) = &mut pic.live else { return false };
                let before = s.bounds();
                let a = s.pts[0];
                match s.tool {
                    Tool::Pen | Tool::Marker if !shift => {
                        if s.end() == ip {
                            return false;
                        }
                        s.pts.push(ip);
                    }
                    t => {
                        s.pts.truncate(1);
                        s.pts.push(if shift { constrain(t, a, ip) } else { ip });
                    }
                }
                let r = before.union(&s.bounds());
                pic.compose(r);
            }
        }
        true
    }

    fn mouse_up(&mut self) {
        if let Drag::Draw = std::mem::replace(&mut self.drag, Drag::None)
            && let Some(p) = &mut self.pic
        {
            // Un simple clic ne laisse une trace qu'avec le stylo ou le surligneur.
            if p.live.as_ref().is_some_and(|s| s.pts.len() < 2 && !matches!(s.tool, Tool::Pen | Tool::Marker)) {
                p.live = None;
                p.compose_all();
            } else {
                p.commit();
            }
        }
    }

    fn wheel(&mut self, delta: f32, ctrl: bool, shift: bool) {
        if ctrl {
            self.zoom_at(delta > 0.0);
        } else {
            let d = delta / 120.0 * 60.0 * self.scale;
            if shift { self.pan.0 += d } else { self.pan.1 += d }
            self.clamp_pan();
        }
    }

    fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> Option<Cmd> {
        let k = VIRTUAL_KEY(vk);
        self.status = None;
        if ctrl {
            let c = match vk as u8 {
                b'N' => Cmd::New,
                b'C' => Cmd::Copy,
                b'S' => Cmd::Save,
                b'Z' if shift => Cmd::Redo,
                b'Z' => Cmd::Undo,
                b'Y' => Cmd::Redo,
                b'0' => {
                    (self.zoom, self.pan) = (None, (0.0, 0.0));
                    return None;
                }
                _ => return None,
            };
            return self.run(c);
        }
        let pic = self.pic.as_mut()?;
        if pic.typing {
            match (k, &mut pic.live) {
                (VK_ESCAPE, live) => {
                    *live = None;
                    pic.typing = false;
                }
                (VK_RETURN, Some(t)) if shift => t.text.push('\n'),
                (VK_RETURN, _) => pic.commit(),
                (VK_BACK, Some(t)) => {
                    t.text.pop();
                }
                _ => return None,
            }
            pic.compose_all();
            return None;
        }
        if pic.crop.is_some() {
            return match k {
                VK_RETURN => self.run(Cmd::CropOk),
                VK_ESCAPE => self.run(Cmd::CropCancel),
                _ => None,
            };
        }
        let tool = match vk as u8 {
            b'P' => Tool::Pen,
            b'M' => Tool::Marker,
            b'G' => Tool::Eraser,
            b'L' => Tool::Line,
            b'F' => Tool::Arrow,
            b'R' => Tool::Rect,
            b'E' => Tool::Ellipse,
            b'T' => Tool::Text,
            b'N' => Tool::Step,
            b'B' => Tool::Pixelate,
            _ => {
                if k == VK_ESCAPE {
                    (self.tool, self.flyout) = (None, false);
                }
                return None;
            }
        };
        self.set_tool(tool);
        None
    }

    /// Unité UTF-16 reçue de WM_CHAR.
    fn char(&mut self, unit: u16) {
        let Some(pic) = self.pic.as_mut().filter(|p| p.typing) else { return };
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = unit;
            return;
        }
        let pair = [self.high_surrogate, unit];
        let units = if (0xDC00..0xE000).contains(&unit) { &pair[..] } else { &pair[1..] };
        let Some(t) = &mut pic.live else { return };
        t.text.extend(char::decode_utf16(units.iter().copied()).flatten().filter(|c| !c.is_control()));
        pic.compose_all();
    }

    fn cursor(&self) -> PCWSTR {
        if self.hover.is_some() || self.flyout_rects().is_some_and(|f| f.0.contains(self.mouse)) {
            return IDC_ARROW;
        }
        let Some(m) = self.map() else { return IDC_ARROW };
        if self.pic.as_ref().is_some_and(|p| p.crop.is_some()) {
            let edges = match self.drag {
                Drag::Crop { edges, .. } => Some(edges),
                _ => self.crop_edges(self.mouse),
            };
            return match edges {
                Some(3 | 12) => IDC_SIZENWSE,
                Some(6 | 9) => IDC_SIZENESW,
                Some(1 | 4) => IDC_SIZEWE,
                Some(2 | 8) => IDC_SIZENS,
                Some(_) => IDC_SIZEALL,
                None => IDC_ARROW,
            };
        }
        let inside = self.canvas().contains(self.mouse) && m.view.contains(m.to_image(self.mouse));
        match self.tool {
            Some(Tool::Text) if inside => IDC_IBEAM,
            Some(Tool::Eraser) if inside => IDC_HAND,
            Some(_) if inside => IDC_CROSS,
            _ => IDC_ARROW,
        }
    }

    // ---- Dessin ----

    pub fn paint(&self) -> &Dib {
        let t = self.theme();
        let all = self.back.bounds();
        let (buttons, bar_h) = self.layout();
        let g = Gfx::new(self.back.dc);
        g.fill(all, t.bg);
        g.flush();
        match (&self.pic, self.map()) {
            (Some(pic), Some(m)) => self.draw_picture(&g, pic, &m),
            _ => {
                let cx = all.w() as f32 / 2.0;
                let cy = (bar_h + all.h()) as f32 / 2.0;
                let s = self.scale;
                g.text_centered("Appuyez sur Impr écran ou cliquez sur Nouveau", cx, cy - 11.0 * s, Font::Ui, 14.0 * s, t.ink);
                g.text_centered("pour capturer l'écran.", cx, cy + 11.0 * s, Font::Ui, 14.0 * s, t.ink);
            }
        }
        g.clip(all);
        g.fill(R::new(0, 0, all.x1, bar_h), t.bar);
        g.fill(R::new(0, bar_h - 1, all.x1, bar_h), t.line);
        for (c, r) in &buttons {
            self.draw_button(&g, *c, *r);
        }
        self.draw_flyout(&g);
        let s = self.scale;
        if let Some((c, r)) = buttons.iter().find(|b| self.hover == Some(b.0) && !self.flyout) {
            chip(&g, self.tooltip(*c), (r.x0, r.y1 + self.u(8.0)), s, &all);
        }
        if let Some(text) = self.status {
            let w = g.measure(text, Font::Ui, 12.5 * s).0 as i32 + self.u(14.0);
            chip(&g, text, ((all.w() - w) / 2, all.y1 - self.u(40.0)), s, &all);
        }
        g.flush();
        drop(g);
        &self.back
    }

    fn draw_picture(&self, g: &Gfx, pic: &Picture, m: &Map) {
        let canvas = self.canvas();
        g.clip(canvas);
        g.frame(m.rect(m.view), self.theme().line, 1);
        g.flush();
        // Seule la partie visible de l'image est mise à l'échelle.
        let shown = m.rect(m.view).intersect(&canvas);
        if !shown.is_empty() {
            let (a, b) = (m.to_image((shown.x0, shown.y0)), m.to_image((shown.x1, shown.y1)));
            let src = R::new(a.0, a.1, b.0 + 1, b.1 + 1).intersect(&m.view);
            let dst = m.rect(src);
            unsafe {
                IntersectClipRect(self.back.dc, canvas.x0, canvas.y0, canvas.x1, canvas.y1);
                SetStretchBltMode(self.back.dc, if m.z < 1.0 { HALFTONE } else { COLORONCOLOR });
                let _ = StretchBlt(
                    self.back.dc,
                    dst.x0,
                    dst.y0,
                    dst.w(),
                    dst.h(),
                    Some(pic.comp.dc),
                    src.x0,
                    src.y0,
                    src.w(),
                    src.h(),
                    SRCCOPY,
                );
                SelectClipRgn(self.back.dc, None);
            }
        }
        if pic.typing
            && let Some(t) = &pic.live
        {
            let size = t.font_size();
            let line = g.measure("|", Font::Bold, size).1;
            let last = t.text.rsplit('\n').next().unwrap_or("");
            let w = if last.is_empty() { 0.0 } else { g.measure(last, Font::Bold, size).0 };
            let p = m.to_client(t.pts[0]);
            let x = p.0 + (w + 1.0) * m.z;
            let y = p.1 + t.text.matches('\n').count() as f32 * line * m.z;
            for (color, width) in [(0xFFFFFFFF, 4.0), (t.color, 2.0)] {
                g.lines(&[(x, y + 2.0), (x, y + line * m.z - 2.0)], color, width);
            }
        }
        if let Some(c) = pic.crop {
            let (r, all) = (m.rect(c), m.rect(m.view));
            for part in [
                R::new(all.x0, all.y0, all.x1, r.y0),
                R::new(all.x0, r.y1, all.x1, all.y1),
                R::new(all.x0, r.y0, r.x0, r.y1),
                R::new(r.x1, r.y0, all.x1, r.y1),
            ] {
                if !part.is_empty() {
                    g.fill(part, 0x99000000);
                }
            }
            g.frame(r, 0xFFFFFFFF, 1);
            let (cx, cy) = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);
            for p in [(r.x0, r.y0), (cx, r.y0), (r.x1, r.y0), (r.x1, cy), (r.x1, r.y1), (cx, r.y1), (r.x0, r.y1), (r.x0, cy)] {
                g.disc(p.0 as f32, p.1 as f32, 6.0 * self.scale, 0xFFFFFFFF);
                g.disc(p.0 as f32, p.1 as f32, 4.0 * self.scale, ACCENT);
            }
        }
    }

    fn draw_button(&self, g: &Gfx, c: Cmd, r: R) {
        let (t, s) = (self.theme(), self.scale);
        let hover = self.hover == Some(c);
        let active = match c {
            Cmd::Tool(x) => self.tool == Some(x),
            Cmd::Shapes => self.tool == Some(self.shape),
            Cmd::Style => self.flyout,
            _ => false,
        };
        let primary = matches!(c, Cmd::New | Cmd::CropOk);
        if primary {
            g.round(r.inflate(-self.u(1.0)), 5.0 * s, if hover { 0xFFEC7543 } else { ACCENT });
        } else if hover || active || c == Cmd::CropCancel {
            g.round(r.inflate(-self.u(1.0)), 5.0 * s, t.hover);
        }
        let enabled = match (c, &self.pic) {
            (Cmd::Undo, Some(p)) => !p.undo.is_empty(),
            (Cmd::Redo, Some(p)) => !p.redo.is_empty(),
            _ => true,
        };
        let ink = if primary { 0xFFFFFFFF } else if enabled { t.ink } else { t.faint };
        let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
        let icon = |glyph: &str, x: f32| g.text_centered(glyph, x, cy, Font::Icons, 17.0 * s, ink);
        let labelled = |glyph: &str, text: &str| {
            g.text_centered(glyph, r.x0 as f32 + 18.0 * s, cy, Font::Icons, 14.0 * s, ink);
            let h = g.measure(text, Font::Ui, 13.5 * s).1;
            g.text(text, r.x0 as f32 + 32.0 * s, cy - h / 2.0, Font::Ui, 13.5 * s, ink);
        };
        let chevron = || g.text_centered("\u{E70D}", r.x1 as f32 - 12.0 * s, cy, Font::Icons, 9.0 * s, ink);
        match c {
            Cmd::New => labelled("\u{E710}", "Nouveau"),
            Cmd::CropOk => labelled("\u{E73E}", "Appliquer"),
            Cmd::CropCancel => labelled("\u{E711}", "Annuler"),
            Cmd::Mode => {
                icon(SNIPS[self.snip.index()].1, r.x0 as f32 + 20.0 * s);
                chevron();
            }
            Cmd::Delay => {
                if self.delay == 0 {
                    icon("\u{E916}", r.x0 as f32 + 22.0 * s);
                } else {
                    g.text_centered(&format!("{} s", self.delay), r.x0 as f32 + 24.0 * s, cy, Font::Bold, 13.5 * s, ink);
                }
                chevron();
            }
            Cmd::Tool(Tool::Pen) => icon("\u{E70F}", cx),
            Cmd::Tool(Tool::Marker) => icon("\u{E7E6}", cx),
            Cmd::Tool(Tool::Eraser) => icon("\u{E75C}", cx),
            Cmd::Tool(Tool::Text) => g.text_centered("T", cx, cy, Font::Bold, 18.0 * s, ink),
            Cmd::Tool(Tool::Step) => {
                g.ellipse(cx - 8.0 * s, cy - 8.0 * s, 16.0 * s, 16.0 * s, ink, 1.5 * s);
                g.text_centered("1", cx, cy, Font::Bold, 11.0 * s, ink);
            }
            Cmd::Tool(_) => {
                let c = self.u(4.5);
                for i in 0..9 {
                    let cell = R::xywh(cx as i32 - c * 3 / 2 + i % 3 * c, cy as i32 - c * 3 / 2 + i / 3 * c, c, c);
                    g.fill(cell, if i % 2 == 0 { ink } else { t.faint });
                }
            }
            Cmd::Shapes => {
                let (x, d, w) = (r.x0 as f32 + 20.0 * s, 7.0 * s, 1.6 * s);
                match self.shape {
                    Tool::Line => g.lines(&[(x - d, cy + d), (x + d, cy - d)], ink, w),
                    Tool::Rect => g.rect(x - d, cy - d * 0.8, d * 2.0, d * 1.6, ink, w),
                    Tool::Ellipse => g.ellipse(x - d, cy - d * 0.8, d * 2.0, d * 1.6, ink, w),
                    _ => {
                        g.lines(&[(x - d, cy + d), (x + d, cy - d)], ink, w);
                        g.lines(&[(x - d * 0.1, cy - d), (x + d, cy - d), (x + d, cy + d * 0.1)], ink, w);
                    }
                }
                chevron();
            }
            Cmd::Style => {
                g.disc(cx, cy, 10.0 * s, t.faint);
                g.disc(cx, cy, 9.0 * s, self.color());
            }
            Cmd::Crop => icon("\u{E7A8}", cx),
            Cmd::Undo => icon("\u{E7A7}", cx),
            Cmd::Redo => icon("\u{E7A6}", cx),
            Cmd::Copy => icon("\u{E8C8}", cx),
            Cmd::Save => icon("\u{E74E}", cx),
            Cmd::More => icon("\u{E712}", cx),
        }
        if active && c != Cmd::Style {
            let half = self.u(8.0);
            g.round(R::new(cx as i32 - half, r.y1 - self.u(4.0), cx as i32 + half, r.y1 - self.u(1.0)), 1.4 * s, ACCENT);
        }
    }

    fn draw_flyout(&self, g: &Gfx) {
        let Some((panel, dots, track)) = self.flyout_rects() else { return };
        let (t, s) = (self.theme(), self.scale);
        g.round(panel.inflate(1), 9.0 * s, t.line);
        g.round(panel, 8.0 * s, t.bar);
        let current = self.color();
        for (r, color) in dots.iter().zip(COLORS) {
            let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
            if color == current {
                g.disc(cx, cy, 14.0 * s, ACCENT);
                g.disc(cx, cy, 12.0 * s, t.bar);
            }
            g.disc(cx, cy, 10.5 * s, t.faint);
            g.disc(cx, cy, 9.5 * s, color);
        }
        let cy = (track.y0 + track.y1) as f32 / 2.0;
        let x = track.x0 as f32 + (self.style.width - 1.0) / (MAX_WIDTH - 1.0) * track.w() as f32;
        g.lines(&[(track.x0 as f32, cy), (track.x1 as f32, cy)], t.faint, 3.0 * s);
        g.lines(&[(track.x0 as f32, cy), (x, cy)], ACCENT, 3.0 * s);
        g.disc(x, cy, 9.0 * s, 0xFFFFFFFF);
        g.disc(x, cy, 6.0 * s, ACCENT);
        g.text_centered(&format!("{}", self.style.width), panel.x1 as f32 - 28.0 * s, cy, Font::Ui, 13.5 * s, t.ink);
    }

    fn tooltip(&self, c: Cmd) -> &'static str {
        match c {
            Cmd::New => "Nouvelle capture (Ctrl+N)",
            Cmd::Mode => "Mode de capture",
            Cmd::Delay => "Délai avant la capture",
            Cmd::Tool(Tool::Pen) => "Stylo (P)",
            Cmd::Tool(Tool::Marker) => "Surligneur (M)",
            Cmd::Tool(Tool::Eraser) => "Gomme (G)",
            Cmd::Tool(Tool::Text) => "Texte (T)",
            Cmd::Tool(Tool::Step) => "Numéro (N)",
            Cmd::Tool(_) => "Masquer (B)",
            Cmd::Shapes => "Formes (L, F, R, E)",
            Cmd::Style => "Couleur et épaisseur",
            Cmd::Crop => "Rogner",
            Cmd::CropOk => "Appliquer (Entrée)",
            Cmd::CropCancel => "Annuler (Échap)",
            Cmd::Undo => "Annuler (Ctrl+Z)",
            Cmd::Redo => "Rétablir (Ctrl+Y)",
            Cmd::Copy => "Copier (Ctrl+C)",
            Cmd::Save => "Enregistrer sous (Ctrl+S)",
            Cmd::More => "Options",
        }
    }
}

// ---- Fenêtre ----

const CLASS: PCWSTR = w!("RustSnapEditor");
const TIMER_STATUS: usize = 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
static OPEN: Mutex<Vec<isize>> = Mutex::new(vec![]);

pub fn any_open() -> bool {
    !OPEN.lock().unwrap().is_empty()
}

fn dark_mode() -> bool {
    crate::install::read_dword(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        w!("AppsUseLightTheme"),
    ) == Some(0)
}

fn style_frame(hwnd: HWND, dark: bool) {
    let on = dark as u32;
    // COLORREF 0x00BBGGRR ; ignoré avant Windows 11.
    let caption = if dark { 0x2B2B2Bu32 } else { 0xFAFAFA };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, (&raw const caption).cast(), 4);
    }
}

/// Accès à l'état. Ne jamais appeler de fonction Win32 envoyant des messages dans `f`.
fn with<T>(hwnd: HWND, f: impl FnOnce(&mut Editor) -> T) -> Option<T> {
    unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Editor).as_mut().map(f) }
}

fn redraw(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

/// Ouvre une fenêtre, avec ou sans image.
pub fn open(img: Option<&Image>) -> Result<HWND> {
    unsafe {
        let icon = LoadIconW(Some(crate::hinstance()), PCWSTR(1 as _)).unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: crate::hinstance(),
            hIcon: icon,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let mon = crate::capture::current_monitor();
        let (s, area) = (mon.scale, mon.rect);
        let (w, h) = ((620.0 * s) as i32, (260.0 * s) as i32);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("RustSnap"),
            WS_OVERLAPPEDWINDOW,
            area.x0 + (area.w() - w) / 2,
            area.y0 + (area.h() - h) / 3,
            w,
            h,
            None,
            None,
            Some(crate::hinstance()),
            None,
        )?;
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let set = crate::settings::get();
        let style = Style { color: set.color, marker: set.marker, width: set.width };
        let dark = dark_mode();
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        match Editor::new((client.right, client.bottom), scale, dark, style, Snip::from_index(set.mode), set.delay) {
            Ok(e) => SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(e)) as isize),
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                return Err(e);
            }
        };
        OPEN.lock().unwrap().push(hwnd.0 as isize);
        style_frame(hwnd, dark);
        if let Some(img) = img {
            show_image(hwnd, img)?;
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        crate::to_front(hwnd);
        Ok(hwnd)
    }
}

/// Ramène une fenêtre existante, ou en ouvre une vide.
pub fn open_or_focus() -> Result<()> {
    let first = OPEN.lock().unwrap().first().copied();
    match first {
        Some(h) => {
            let hwnd = HWND(h as *mut _);
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
            }
            crate::to_front(hwnd);
            Ok(())
        }
        None => open(None).map(|_| ()),
    }
}

/// Place une capture dans la fenêtre et agrandit celle-ci si besoin.
pub fn show_image(hwnd: HWND, img: &Image) -> Result<()> {
    let Some(res) = with(hwnd, |e| e.set_image(img).map(|_| e.scale)) else { return Ok(()) };
    let s = res?;
    unsafe {
        if !IsZoomed(hwnd).as_bool() {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
            let work: R = info.rcWork.into();
            let (mut win, mut client) = (RECT::default(), RECT::default());
            let _ = GetWindowRect(hwnd, &mut win);
            let _ = GetClientRect(hwnd, &mut client);
            let win: R = win.into();
            let (fw, fh) = (win.w() - client.right, win.h() - client.bottom);
            let w = (img.w + (40.0 * s) as i32).max((900.0 * s) as i32) + fw;
            let h = (img.h + (88.0 * s) as i32).max((420.0 * s) as i32) + fh;
            let w = w.max(win.w()).min(work.w() * 9 / 10);
            let h = h.max(win.h()).min(work.h() * 9 / 10);
            let r = R::xywh((win.x0 + win.x1 - w) / 2, (win.y0 + win.y1 - h) / 2, w, h).shifted_into(&work);
            let _ = SetWindowPos(hwnd, None, r.x0, r.y0, r.w(), r.h(), SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    redraw(hwnd);
    Ok(())
}

/// Ferme toutes les fenêtres. `false` si l'utilisateur a préféré garder ses modifications.
pub fn close_all() -> bool {
    let all = OPEN.lock().unwrap().clone();
    for h in all {
        unsafe { SendMessageW(HWND(h as *mut _), WM_CLOSE, None, None) };
    }
    !any_open()
}

fn status(hwnd: HWND, text: &'static str) {
    with(hwnd, |e| e.status = Some(text));
    unsafe { SetTimer(Some(hwnd), TIMER_STATUS, 1800, None) };
    redraw(hwnd);
}

fn save(hwnd: HWND) -> bool {
    let Some(img) = with(hwnd, |e| e.flatten()).flatten() else { return false };
    let Some(path) = crate::output::ask_path(hwnd) else { return false };
    let res = crate::output::encode_png(&img).map_err(|e| e.to_string());
    match res.and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string())) {
        Ok(()) => {
            with(hwnd, |e| e.pic.as_mut().map(|p| p.unsaved = false));
            status(hwnd, "Image enregistrée");
            true
        }
        Err(e) => {
            crate::message(Some(hwnd), &format!("Enregistrement impossible : {e}"), MB_ICONERROR);
            false
        }
    }
}

fn copy(hwnd: HWND) {
    let Some(img) = with(hwnd, |e| e.flatten()).flatten() else { return };
    let res = crate::output::encode_png(&img)
        .map_err(|e| e.to_string())
        .and_then(|png| crate::output::copy(hwnd, &img, &png).map_err(|e| e.message()));
    match res {
        Ok(()) => {
            with(hwnd, |e| e.pic.as_mut().map(|p| p.unsaved = false));
            status(hwnd, "Image copiée");
        }
        Err(e) => {
            crate::message(Some(hwnd), &format!("Copie impossible : {e}"), MB_ICONERROR);
        }
    }
}

/// `true` si l'image actuelle peut être abandonnée.
fn may_discard(hwnd: HWND) -> bool {
    if !with(hwnd, |e| e.unsaved()).unwrap_or(false) {
        return true;
    }
    crate::to_front(hwnd);
    match crate::message(Some(hwnd), "Enregistrer les modifications de cette capture ?", MB_YESNOCANCEL | MB_ICONQUESTION) {
        IDYES => save(hwnd),
        IDNO => true,
        _ => false,
    }
}

/// Commandes qui ouvrent un menu, un dialogue ou une capture : hors de tout emprunt de l'état.
fn execute(hwnd: HWND, c: Cmd) {
    let anchor = with(hwnd, |e| e.button(c)).flatten().unwrap_or_default();
    let mut at = POINT { x: anchor.x0, y: anchor.y1 };
    let _ = unsafe { ClientToScreen(hwnd, &mut at) };
    let menu = |items: &[(String, bool)]| crate::popup(hwnd, (at.x, at.y), items);
    match c {
        Cmd::New => {
            if may_discard(hwnd)
                && let Some((snip, delay)) = with(hwnd, |e| (e.snip, e.delay))
            {
                crate::snip_from(hwnd, snip, delay);
            }
        }
        Cmd::Mode => {
            let now = with(hwnd, |e| e.snip);
            let items: Vec<_> = SNIPS.iter().map(|s| (s.2.to_string(), Some(s.0) == now)).collect();
            if let Some(i) = menu(&items) {
                with(hwnd, |e| e.snip = Snip::from_index(i));
                crate::settings::change(|s| s.mode = i);
            }
        }
        Cmd::Delay => {
            let now = with(hwnd, |e| e.delay);
            let label = |d: u32| if d == 0 { "Sans délai".into() } else { format!("{d} secondes") };
            let items: Vec<_> = DELAYS.iter().map(|d| (label(*d), Some(*d) == now)).collect();
            if let Some(i) = menu(&items) {
                with(hwnd, |e| e.delay = DELAYS[i]);
                crate::settings::change(|s| s.delay = DELAYS[i]);
            }
        }
        Cmd::Shapes => {
            let now = with(hwnd, |e| e.tool).flatten();
            let items: Vec<_> = SHAPE_TOOLS.iter().map(|t| (t.1.to_string(), Some(t.0) == now)).collect();
            if let Some(i) = menu(&items) {
                with(hwnd, |e| e.set_tool(SHAPE_TOOLS[i].0));
            }
        }
        Cmd::Copy => copy(hwnd),
        Cmd::Save => {
            save(hwnd);
        }
        Cmd::More => crate::show_menu(hwnd, (at.x, at.y)),
        _ => {}
    }
    redraw(hwnd);
}

fn act(hwnd: HWND, f: impl FnOnce(&mut Editor) -> Option<Cmd>) {
    let cmd = with(hwnd, f).flatten();
    redraw(hwnd);
    if let Some(c) = cmd {
        execute(hwnd, c);
    }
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
                        e.clamp_pan();
                    }
                });
                redraw(hwnd);
            }
        }
        WM_GETMINMAXINFO => unsafe {
            let s = GetDpiForWindow(hwnd) as f32 / 96.0;
            let info = &mut *(lp.0 as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: (520.0 * s) as i32, y: (240.0 * s) as i32 };
        },
        WM_DPICHANGED => unsafe {
            with(hwnd, |e| e.scale = (wp.0 & 0xFFFF) as f32 / 96.0);
            let r: R = (*(lp.0 as *const RECT)).into();
            let _ = SetWindowPos(hwnd, None, r.x0, r.y0, r.w(), r.h(), SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(hwnd);
        },
        WM_SETTINGCHANGE => {
            let dark = dark_mode();
            if with(hwnd, |e| std::mem::replace(&mut e.dark, dark) != dark) == Some(true) {
                style_frame(hwnd, dark);
                redraw(hwnd);
            }
        }
        WM_SETCURSOR if lp.0 as u16 as u32 == HTCLIENT => {
            if let Some(Ok(c)) = with(hwnd, |e| e.cursor()).map(|c| unsafe { LoadCursorW(None, c) }) {
                unsafe { SetCursor(Some(c)) };
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            let cmd = with(hwnd, |e| e.mouse_down(p)).flatten();
            redraw(hwnd);
            if let Some(c) = cmd {
                let _ = unsafe { ReleaseCapture() };
                execute(hwnd, c);
            }
        }
        WM_MBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            with(hwnd, |e| {
                if let Drag::None = e.drag {
                    e.drag = Drag::Pan { last: p }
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
                if !matches!(e.drag, Drag::None) {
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
        WM_MOUSEWHEEL => act(hwnd, |e| {
            e.wheel((wp.0 >> 16) as i16 as f32, down(VK_CONTROL), down(VK_SHIFT));
            None
        }),
        WM_KEYDOWN => act(hwnd, |e| e.key(wp.0 as u16, down(VK_CONTROL) && !down(VK_MENU), down(VK_SHIFT))),
        WM_CHAR => act(hwnd, |e| {
            e.char(wp.0 as u16);
            None
        }),
        WM_TIMER if wp.0 == TIMER_STATUS => {
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_STATUS) };
            with(hwnd, |e| e.status = None);
            redraw(hwnd);
        }
        WM_CLOSE => {
            if may_discard(hwnd) {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
        }
        WM_NCDESTROY => unsafe {
            OPEN.lock().unwrap().retain(|h| *h != hwnd.0 as isize);
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut Editor;
            if !ptr.is_null() {
                let e = Box::from_raw(ptr);
                let s = crate::settings::get();
                let st = e.style;
                if (s.color, s.marker, s.width) != (st.color, st.marker, st.width) {
                    crate::settings::change(|s| (s.color, s.marker, s.width) = (st.color, st.marker, st.width));
                }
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
            g.text("Texte d'exemple 1234 5678, ligne confidentielle", 230.0, 140.0 + i as f32 * 38.0, Font::Ui, 22.0, 0xFF222222);
        }
        drop(g);
        base
    }

    pub fn dump(name: &str, img: &Image) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ui");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), crate::output::encode_png(img).unwrap()).unwrap();
    }

    fn editor(size: Pt, dark: bool, img: bool) -> Editor {
        let style = Style { color: 0, marker: 2, width: 4.0 };
        let mut e = Editor::new(size, 1.25, dark, style, Snip::Rect, 0).unwrap();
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
            ((q.0 + m.z / 2.0) as i32, (q.1 + m.z / 2.0) as i32)
        };
        let (a, b) = (c(a), c(b));
        e.mouse_down(a);
        e.mouse_move(((a.0 + b.0) / 2, (a.1 + b.1) / 2 + 5), false);
        e.mouse_move(b, false);
        e.mouse_up();
    }
    fn click(e: &mut Editor, c: Cmd) -> Option<Cmd> {
        let r = e.button(c).unwrap_or_else(|| panic!("{c:?} absent"));
        let p = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);
        e.mouse_move(p, false);
        let out = e.mouse_down(p);
        e.mouse_up();
        out
    }

    #[test]
    fn fenetre_vide() {
        for (dark, name) in [(true, "2-vide-sombre.png"), (false, "2-vide-clair.png")] {
            let mut e = editor((760, 280), dark, false);
            assert_eq!(click(&mut e, Cmd::New), Some(Cmd::New));
            assert_eq!(e.key(b'S' as u16, true, false), None);
            assert!(e.flatten().is_none());
            dump(name, &e.paint().to_image());
        }
    }

    #[test]
    fn annotations_annuler_et_rendu() {
        let mut e = editor((1500, 950), true, true);
        let clean = e.flatten().unwrap().px;
        for (tool, a, b) in [
            (Tool::Pen, (900, 150), (1200, 200)),
            (Tool::Marker, (230, 200), (700, 192)),
            (Tool::Pixelate, (225, 440), (750, 560)),
        ] {
            click(&mut e, Cmd::Tool(tool));
            drag(&mut e, a, b);
        }
        for (tool, a, b) in [
            (Tool::Line, (800, 250), (1200, 260)),
            (Tool::Arrow, (1200, 450), (800, 330)),
            (Tool::Rect, (220, 290), (740, 330)),
            (Tool::Ellipse, (850, 480), (1250, 640)),
        ] {
            e.set_tool(tool);
            drag(&mut e, a, b);
        }
        click(&mut e, Cmd::Tool(Tool::Text));
        drag(&mut e, (960, 555), (960, 555));
        "Été 2026".encode_utf16().for_each(|u| e.char(u));
        assert_eq!(e.key(b'P' as u16, false, false), None);
        assert!(e.pic.as_ref().unwrap().typing);
        click(&mut e, Cmd::Tool(Tool::Step));
        drag(&mut e, (180, 310), (180, 310));
        drag(&mut e, (180, 500), (180, 500));
        assert!(e.unsaved());
        assert_eq!(e.pic.as_ref().unwrap().state.shapes.len(), 10);
        dump("3-editeur-sombre.png", &e.paint().to_image());
        e.dark = false;
        click(&mut e, Cmd::Style);
        dump("4-editeur-clair.png", &e.paint().to_image());
        dump("5-rendu.png", &e.flatten().unwrap());
        // Les redessins partiels du tracé donnent la même image qu'un dessin complet.
        let before = e.flatten().unwrap().px;
        e.pic.as_ref().unwrap().compose_all();
        assert!(before == e.flatten().unwrap().px);
        for _ in 0..10 {
            e.key(b'Z' as u16, true, false);
        }
        assert!(e.flatten().unwrap().px == clean);
        e.key(b'Y' as u16, true, false);
        assert_eq!(e.pic.as_ref().unwrap().state.shapes.len(), 1);
    }

    #[test]
    fn gomme() {
        let mut e = editor((1500, 950), true, true);
        for (t, y) in [(Tool::Line, 200), (Tool::Line, 300), (Tool::Line, 600)] {
            e.set_tool(t);
            drag(&mut e, (300, y), (900, y));
        }
        e.set_tool(Tool::Eraser);
        drag(&mut e, (600, 100), (600, 400));
        let n = |e: &Editor| e.pic.as_ref().unwrap().state.shapes.len();
        assert_eq!(n(&e), 1);
        // Un geste de gomme s'annule d'un coup.
        e.key(b'Z' as u16, true, false);
        assert_eq!(n(&e), 3);
    }

    #[test]
    fn rogner_et_annuler() {
        let mut e = editor((1500, 950), true, true);
        click(&mut e, Cmd::Crop);
        drag(&mut e, (0, 0), (200, 100));
        drag(&mut e, (1599, 899), (1300, 700));
        dump("6-rogner.png", &e.paint().to_image());
        click(&mut e, Cmd::CropOk);
        let img = e.flatten().unwrap();
        assert!((img.w - 1100).abs() <= 4 && (img.h - 600).abs() <= 4, "{}x{}", img.w, img.h);
        e.key(b'Z' as u16, true, false);
        assert_eq!(e.flatten().unwrap().w, 1600);
        click(&mut e, Cmd::Crop);
        drag(&mut e, (0, 0), (200, 100));
        e.key(VK_ESCAPE.0, false, false);
        assert_eq!(e.flatten().unwrap().w, 1600);
    }

    #[test]
    fn zoom_garde_le_point_sous_le_curseur() {
        let mut e = editor((1500, 950), true, true);
        e.mouse_move((700, 500), false);
        for _ in 0..8 {
            e.zoom_at(true);
        }
        let a = e.map().unwrap().to_image((700, 500));
        e.zoom_at(true);
        let m = e.map().unwrap();
        let b = m.to_image((700, 500));
        assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1);
        e.paint();
        e.wheel(120.0 * 1000.0, false, false);
        assert!(e.map().unwrap().oy <= e.canvas().y0 as f32 + 60.0);
        e.key(b'0' as u16, true, false);
        assert!(e.map().unwrap().z < 1.0);
    }

    #[test]
    fn epaisseur_et_couleur() {
        let mut e = editor((1500, 950), true, true);
        click(&mut e, Cmd::Tool(Tool::Marker));
        click(&mut e, Cmd::Tool(Tool::Marker));
        let (_, dots, track) = e.flyout_rects().unwrap();
        e.mouse_down((dots[4].x0 + 5, dots[4].y0 + 5));
        assert_eq!((e.style.marker, e.style.color), (4, 0));
        e.mouse_down((track.x0, track.y0 + 5));
        e.mouse_move((track.x1 + 50, track.y0), false);
        e.mouse_up();
        assert_eq!(e.style.width, MAX_WIDTH);
    }

    #[test]
    fn fenetre_etroite_sur_deux_lignes() {
        let e = editor((650, 500), true, true);
        let (buttons, _) = e.layout();
        for (i, a) in buttons.iter().enumerate() {
            assert!(a.1.x0 >= 0 && a.1.x1 <= 650, "{:?}", a);
            assert!(buttons[i + 1..].iter().all(|b| a.1.intersect(&b.1).is_empty()), "{:?}", a);
        }
        dump("7-etroit.png", &e.paint().to_image());
    }
}
