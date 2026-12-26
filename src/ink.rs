//! Image annotée : calque de tracés, sélection, gomme, annulation. Coordonnées de l'image.

use crate::gfx::{Dib, Gfx, Image, Pt, R};
use crate::shapes::{Shape, Style, Tool, constrain};
use windows::core::Result;

#[derive(Clone)]
struct State {
    shapes: Vec<Shape>,
    /// Partie de l'image conservée après rognage.
    view: R,
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    None,
    Draw,
    Erase { last: Pt, started: bool },
    Move { last: Pt, started: bool },
    Handle { i: usize, started: bool },
}

pub struct Ink {
    pub base: Dib,
    /// Image et annotations, à l'échelle 1.
    pub comp: Dib,
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
    live: Option<Shape>,
    pub selected: Option<usize>,
    grab: Grab,
    pub unsaved: bool,
    /// Change à chaque modification du résultat.
    pub revision: u32,
}

impl Ink {
    pub fn new(base: Dib) -> Result<Ink> {
        let comp = Dib::new(base.w, base.h)?;
        let view = base.bounds();
        comp.blit(&base, view, (0, 0));
        Ok(Ink {
            base,
            comp,
            state: State { shapes: vec![], view },
            undo: vec![],
            redo: vec![],
            live: None,
            selected: None,
            grab: Grab::None,
            unsaved: false,
            revision: 0,
        })
    }
    pub fn from_image(img: &Image) -> Result<Ink> {
        let mut base = Dib::new(img.w, img.h)?;
        base.pixels_mut().copy_from_slice(&img.px);
        Ink::new(base)
    }
    pub fn view(&self) -> R {
        self.state.view
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn has(&self, tool: Tool) -> bool {
        self.state.shapes.iter().any(|s| s.tool == tool)
    }
    pub fn selected_shape(&self) -> Option<&Shape> {
        self.state.shapes.get(self.selected?)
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
            if !s.bounds().intersect(&r).is_empty() {
                s.draw(&g);
            }
        }
        g.flush();
    }

    /// À appeler avant toute modification annulable.
    fn checkpoint(&mut self) {
        self.undo.push(self.state.clone());
        self.redo.clear();
        self.unsaved = true;
        self.revision += 1;
    }
    pub fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(s) = from.pop() {
            to.push(std::mem::replace(&mut self.state, s));
            self.selected = None;
            self.unsaved = true;
            self.revision += 1;
            self.compose(self.base.bounds());
        }
    }
    pub fn add(&mut self, shapes: Vec<Shape>, select: bool) {
        if shapes.is_empty() {
            return;
        }
        self.checkpoint();
        self.state.shapes.extend(shapes);
        self.selected = select.then(|| self.state.shapes.len() - 1);
        self.compose(self.base.bounds());
    }
    /// Retire les tracés qui ne passent pas le filtre, en une seule étape annulable.
    pub fn retain(&mut self, keep: impl Fn(&Shape) -> bool) {
        if self.state.shapes.iter().all(&keep) {
            return;
        }
        self.checkpoint();
        self.state.shapes.retain(keep);
        self.selected = None;
        self.compose(self.base.bounds());
    }
    pub fn delete_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            self.checkpoint();
            let s = self.state.shapes.remove(i);
            self.compose(s.bounds());
        }
    }
    /// Applique les couleurs et l'épaisseur courantes à la forme sélectionnée.
    pub fn restyle(&mut self, style: &Style) {
        let Some(old) = self.selected_shape().filter(|s| s.tool.is_shape()).cloned() else { return };
        let new = Shape { color: style.outline, width: style.outline_width, fill: style.fill, ..old.clone() };
        if new != old {
            let area = old.bounds().union(&new.bounds());
            self.checkpoint();
            self.state.shapes[self.selected.unwrap()] = new;
            self.compose(area);
        }
    }
    pub fn crop(&mut self, r: R) {
        if r != self.state.view && !r.is_empty() {
            self.checkpoint();
            self.state.view = r;
        }
    }

    // ---- Souris ----

    /// `reach` : rayon de prise, en pixels de l'image. Renvoie `true` si le geste est pris en charge.
    pub fn press(&mut self, p: Pt, tool: Option<Tool>, style: &Style, reach: f32) -> bool {
        self.release();
        if let Some(s) = self.selected_shape() {
            let near = |h: &Pt| ((h.0 - p.0) as f32).hypot((h.1 - p.1) as f32) <= reach * 1.6;
            if let Some(i) = s.handles().iter().position(near) {
                self.grab = Grab::Handle { i, started: false };
                return true;
            }
            if s.hit(p, reach) || s.tool != Tool::Line && s.tool != Tool::Arrow && s.frame().contains(p) {
                self.grab = Grab::Move { last: p, started: false };
                return true;
            }
        }
        let had = self.selected.take().is_some();
        // Comme dans l'original, une forme existante se reprend avec l'outil Formes ou sans outil.
        if tool.is_none_or(|t| t.is_shape()) {
            self.selected = self.state.shapes.iter().rposition(|s| s.tool.movable() && s.hit(p, reach));
            if self.selected.is_some() {
                self.grab = Grab::Move { last: p, started: false };
                return true;
            }
        }
        match tool {
            None => return had,
            Some(Tool::Eraser) => {
                self.grab = Grab::Erase { last: p, started: false };
                self.erase(p, reach);
            }
            Some(t) => {
                let s = Shape::new(t, p, style);
                let r = s.bounds();
                self.grab = Grab::Draw;
                self.live = Some(s);
                self.compose(r);
            }
        }
        true
    }

    fn erase(&mut self, p: Pt, reach: f32) {
        // Le tracé du dessus part en premier.
        let hit = self.state.shapes.iter().rposition(|s| s.hit(p, reach));
        if let (Some(i), Grab::Erase { last, started }) = (hit, self.grab) {
            // Un seul geste de gomme s'annule en une fois.
            if !started {
                self.checkpoint();
                self.grab = Grab::Erase { last, started: true };
            }
            let s = self.state.shapes.remove(i);
            self.compose(s.bounds());
        }
    }

    fn reshape(&mut self, started: bool, f: impl FnOnce(&mut Shape)) {
        let Some(i) = self.selected else { return };
        if !started {
            self.checkpoint();
        }
        let s = &mut self.state.shapes[i];
        let before = s.bounds();
        f(s);
        let r = before.union(&s.bounds());
        self.compose(r);
    }

    pub fn drag(&mut self, p: Pt, shift: bool, reach: f32) {
        match self.grab {
            Grab::None => {}
            Grab::Erase { last, .. } => {
                // Les mouvements rapides sautent des pixels : on gomme aussi entre deux positions.
                let n = ((p.0 - last.0).abs().max((p.1 - last.1).abs()) / 4).clamp(1, 200);
                for i in 1..=n {
                    self.erase((last.0 + (p.0 - last.0) * i / n, last.1 + (p.1 - last.1) * i / n), reach);
                }
                if let Grab::Erase { last, .. } = &mut self.grab {
                    *last = p;
                }
            }
            Grab::Move { last, started } if last != p => {
                self.reshape(started, |s| s.shift(p.0 - last.0, p.1 - last.1));
                self.grab = Grab::Move { last: p, started: true };
            }
            Grab::Move { .. } => {}
            Grab::Handle { i, started } => {
                self.reshape(started, |s| s.move_handle(i, p, shift));
                self.grab = Grab::Handle { i, started: true };
            }
            Grab::Draw => {
                let Some(s) = &mut self.live else { return };
                let before = s.bounds();
                if matches!(s.tool, Tool::Pen | Tool::Marker) && !shift {
                    if s.end() == p {
                        return;
                    }
                    s.pts.push(p);
                } else {
                    s.pts.truncate(1);
                    s.pts.push(if shift { constrain(s.tool, s.pts[0], p) } else { p });
                }
                let r = before.union(&s.bounds());
                self.compose(r);
            }
        }
    }

    /// Fin du geste. Une forme tout juste tracée reste sélectionnée.
    pub fn release(&mut self) {
        self.grab = Grab::None;
        let Some(s) = self.live.take() else { return };
        let r = s.bounds();
        let tiny = s.frame().w().max(s.frame().h()) < 4;
        if s.tool.is_shape() && tiny {
            self.compose(r);
            return;
        }
        let select = s.tool.movable();
        self.checkpoint();
        self.state.shapes.push(s);
        self.selected = select.then(|| self.state.shapes.len() - 1);
        self.compose(r);
    }
    pub fn dragging(&self) -> bool {
        self.grab != Grab::None
    }

    /// Partie `r` de l'image annotée.
    pub fn extract(&mut self, r: R) -> Result<Image> {
        self.release();
        let out = Dib::new(r.w(), r.h())?;
        out.blit(&self.comp, r, (0, 0));
        Ok(out.to_image())
    }
}

/// Poignées blanches de la sélection ; `at` convertit un point de l'image vers l'écran.
pub fn draw_selection(g: &Gfx, s: &Shape, scale: f32, at: impl Fn(Pt) -> (f32, f32)) {
    let pts: Vec<_> = s.handles().into_iter().map(at).collect();
    if pts.len() == 8 {
        let r = R::new(pts[0].0 as i32, pts[0].1 as i32, pts[4].0 as i32, pts[4].1 as i32);
        g.dashed(r, 0xFF000000);
        g.dashed(r.inflate(1), 0xFFFFFFFF);
    }
    for p in pts {
        g.disc(p.0, p.1, 6.0 * scale, 0xFF5A5A5A);
        g.disc(p.0, p.1, 5.0 * scale, 0xFFFFFFFF);
    }
}
