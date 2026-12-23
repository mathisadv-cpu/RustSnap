//! Écran de sélection : bureau assombri et barre de modes, comme l'Outil Capture.
//! `Overlay` contient la logique, sans dépendre d'une fenêtre ; la partie Win32 est en bas.

use crate::gfx::{Dib, Font, Gfx, Image, Pt, R};
use crate::shapes::ACCENT;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const PANEL: u32 = 0xFF2B2B2B;
const INK: u32 = 0xFFF2F2F2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Snip {
    Rect,
    Window,
    Screen,
    Free,
}

pub const SNIPS: [(Snip, &str, &str); 4] = [
    (Snip::Rect, "\u{F407}", "Rectangle"),
    (Snip::Window, "\u{F7ED}", "Fenêtre"),
    (Snip::Screen, "\u{E7F4}", "Plein écran"),
    (Snip::Free, "\u{F408}", "Forme libre"),
];

impl Snip {
    pub fn index(self) -> usize {
        SNIPS.iter().position(|s| s.0 == self).unwrap()
    }
    pub fn from_index(i: usize) -> Snip {
        SNIPS[i.min(3)].0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Cancel,
    Take,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Btn {
    Mode(Snip),
    Close,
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
    /// Écran où s'affiche la barre.
    home: usize,
    pub snip: Snip,
    sel: Option<R>,
    path: Vec<Pt>,
    start: Option<Pt>,
    mouse: Pt,
    hover: Option<Btn>,
}

impl Overlay {
    pub fn new(base: Dib, windows: Vec<R>, monitors: Vec<Monitor>, mouse: Pt, snip: Snip) -> Result<Overlay> {
        let mut dim = Dib::new(base.w, base.h)?;
        let back = Dib::new(base.w, base.h)?;
        for (d, s) in dim.pixels_mut().iter_mut().zip(base.pixels()) {
            // Luminosité ramenée à 9/16.
            let rb = (((s & 0xFF00FF) * 9) >> 4) & 0xFF00FF;
            let g = (((s & 0x00FF00) * 9) >> 4) & 0x00FF00;
            *d = rb | g;
        }
        let home = monitors.iter().position(|m| m.rect.contains(mouse)).unwrap_or(0);
        // Le plein écran se déclenche depuis la barre : ce n'est pas un mode d'attente.
        let snip = if snip == Snip::Screen { Snip::Rect } else { snip };
        let mut o = Overlay {
            base,
            dim,
            back,
            windows,
            monitors,
            home,
            snip,
            sel: None,
            path: vec![],
            start: None,
            mouse,
            hover: None,
        };
        o.sel = o.candidate();
        Ok(o)
    }

    fn monitor_at(&self, p: Pt) -> &Monitor {
        self.monitors.iter().find(|m| m.rect.contains(p)).unwrap_or(&self.monitors[0])
    }

    /// Fenêtre sous le curseur, en mode fenêtre uniquement.
    fn candidate(&self) -> Option<R> {
        if self.snip != Snip::Window || self.hover.is_some() {
            return None;
        }
        let under = self.windows.iter().find(|r| r.contains(self.mouse)).copied();
        let r = under.unwrap_or(self.monitor_at(self.mouse).rect).intersect(&self.base.bounds());
        (!r.is_empty()).then_some(r)
    }

    fn bar(&self) -> (R, f32, Vec<(Btn, R)>) {
        let m = &self.monitors[self.home];
        let s = m.scale;
        let u = |v: f32| (v * s) as i32;
        let (w, h) = (u(4.0 * 44.0 + 13.0 + 44.0 + 12.0), u(52.0));
        let panel = R::xywh((m.rect.x0 + m.rect.x1 - w) / 2, m.rect.y0 + u(12.0), w, h);
        let cell = |x: f32| R::new(panel.x0 + u(x), panel.y0 + u(6.0), panel.x0 + u(x + 44.0), panel.y1 - u(6.0));
        let mut out: Vec<_> =
            SNIPS.iter().enumerate().map(|(i, m)| (Btn::Mode(m.0), cell(6.0 + i as f32 * 44.0))).collect();
        out.push((Btn::Close, cell(6.0 + 4.0 * 44.0 + 13.0)));
        (panel, s, out)
    }

    fn hit(&self, p: Pt) -> Option<Btn> {
        self.bar().2.into_iter().find(|(_, r)| r.contains(p)).map(|b| b.0)
    }

    pub fn mouse_down(&mut self, p: Pt) -> Option<Outcome> {
        self.mouse = p;
        match self.hit(p) {
            Some(Btn::Close) => return Some(Outcome::Cancel),
            Some(Btn::Mode(Snip::Screen)) => {
                self.sel = Some(self.monitors[self.home].rect.intersect(&self.base.bounds()));
                self.path.clear();
                return Some(Outcome::Take);
            }
            Some(Btn::Mode(m)) => {
                self.snip = m;
                self.sel = None;
            }
            None if self.bar().0.contains(p) => {}
            None => {
                self.start = Some(p);
                self.path = if self.snip == Snip::Free { vec![p] } else { vec![] };
            }
        }
        None
    }

    pub fn mouse_move(&mut self, p: Pt) {
        let c = self.base.bounds();
        let p = (p.0.clamp(0, c.x1 - 1), p.1.clamp(0, c.y1 - 1));
        self.mouse = p;
        match (self.start, self.snip) {
            (Some(a), Snip::Rect) => {
                let moved = (p.0 - a.0).abs() > 3 || (p.1 - a.1).abs() > 3;
                if moved || self.sel.is_some() {
                    self.sel = Some(R::spanning(a, p));
                }
            }
            (Some(_), Snip::Free) => {
                if self.path.last() != Some(&p) {
                    self.path.push(p);
                }
            }
            (Some(_), _) => {}
            (None, _) => {
                self.hover = self.hit(p);
                self.sel = self.candidate();
            }
        }
    }

    pub fn mouse_up(&mut self) -> Option<Outcome> {
        self.start.take()?;
        if self.snip == Snip::Free {
            let first = self.path[0];
            let r = self.path.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)));
            // Un simple clic ne dessine pas de forme.
            if r.w() > 4 && r.h() > 4 {
                self.sel = Some(r);
            } else {
                self.path.clear();
            }
        }
        self.sel.map(|_| Outcome::Take)
    }

    pub fn cursor(&self) -> PCWSTR {
        if self.hover.is_some() {
            IDC_HAND
        } else if self.start.is_none() && self.bar().0.contains(self.mouse) {
            IDC_ARROW
        } else {
            IDC_CROSS
        }
    }

    /// Zones de l'écran dont le contenu dépend de l'état actuel.
    pub fn dirty(&self) -> Vec<R> {
        let mut out = vec![];
        if let Some(s) = self.sel {
            out.push(s.inflate((32.0 * self.monitor_at((s.x0, s.y0)).scale) as i32));
        }
        if let Some(&first) = self.path.first() {
            let r = self.path.iter().fold(R::spanning(first, first), |r, p| r.union(&R::spanning(*p, *p)));
            out.push(r.inflate(8));
        }
        let (panel, s, _) = self.bar();
        out.push(panel.inflate((40.0 * s) as i32));
        out
    }

    pub fn paint(&self, target: HDC, clip: R) {
        let clip = clip.intersect(&self.back.bounds());
        if clip.is_empty() {
            return;
        }
        let at = (clip.x0, clip.y0);
        self.back.blit(&self.dim, clip, at);
        if let Some(sel) = self.sel {
            let inner = sel.intersect(&clip);
            self.back.blit(&self.base, inner, (inner.x0, inner.y0));
        }
        let g = Gfx::new(self.back.dc);
        g.clip(clip);
        if let Some(sel) = self.sel {
            let mon = self.monitor_at((sel.x0, sel.y0));
            g.frame(sel, ACCENT, (1.5 * mon.scale).round().max(1.0) as i32);
            if self.start.is_some() {
                let label = format!("{} × {}", sel.w(), sel.h());
                chip(&g, &label, (sel.x0, sel.y0 - (30.0 * mon.scale) as i32), mon.scale, &mon.rect);
            }
        }
        if self.path.len() > 1 {
            let pts: Vec<_> = self.path.iter().map(|p| (p.0 as f32 + 0.5, p.1 as f32 + 0.5)).collect();
            g.lines(&pts, 0xFFFFFFFF, 4.0);
            g.lines(&pts, ACCENT, 2.0);
        }
        // La barre s'efface pendant le tracé pour ne rien cacher.
        if self.start.is_none() {
            self.draw_bar(&g);
        }
        g.flush();
        drop(g);
        unsafe {
            let _ = BitBlt(target, at.0, at.1, clip.w(), clip.h(), Some(self.back.dc), at.0, at.1, SRCCOPY);
        }
    }

    fn draw_bar(&self, g: &Gfx) {
        let (panel, s, buttons) = self.bar();
        g.round(panel.inflate(1), 9.0 * s, 0xFF4A4A4D);
        g.round(panel, 8.0 * s, PANEL);
        let sep = panel.x0 + (188.0 * s) as i32;
        g.fill(R::new(sep, panel.y0 + (14.0 * s) as i32, sep + 1, panel.y1 - (14.0 * s) as i32), 0xFF55555A);
        for (b, r) in &buttons {
            if self.hover == Some(*b) {
                g.round(r.inflate(-1), 5.0 * s, 0xFF404044);
            }
            let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
            let (glyph, tip) = match b {
                Btn::Mode(m) => (SNIPS[m.index()].1, SNIPS[m.index()].2),
                Btn::Close => ("\u{E711}", "Fermer (Échap)"),
            };
            g.text_centered(glyph, cx, cy, Font::Icons, 18.0 * s, INK);
            if *b == Btn::Mode(self.snip) {
                let half = (9.0 * s) as i32;
                g.round(R::new(cx as i32 - half, r.y1 - (4.0 * s) as i32, cx as i32 + half, r.y1 - s as i32), 1.4 * s, ACCENT);
            }
            if self.hover == Some(*b) {
                chip(g, tip, (r.x0, panel.y1 + (6.0 * s) as i32), s, &self.monitors[self.home].rect);
            }
        }
    }

    /// Image sélectionnée. En forme libre, l'extérieur du tracé est blanc.
    pub fn render(&self) -> Result<Image> {
        let sel = self.sel.unwrap_or(self.base.bounds());
        let out = Dib::new(sel.w(), sel.h())?;
        out.blit(&self.base, sel, (0, 0));
        let mut img = out.to_image();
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
}

/// Petite étiquette sombre, maintenue dans `within`.
pub fn chip(g: &Gfx, text: &str, at: Pt, s: f32, within: &R) {
    let (w, h) = g.measure(text, Font::Ui, 12.5 * s);
    let r = R::xywh(at.0, at.1, (w + 14.0 * s) as i32, (h + 6.0 * s) as i32).shifted_into(within);
    g.round(r, 5.0 * s, PANEL);
    g.text(text, r.x0 as f32 + 7.0 * s, r.y0 as f32 + 3.0 * s, Font::Ui, 12.5 * s, INK);
}

// ---- Fenêtre ----

pub type Done = fn(Outcome, Box<Overlay>);

struct Host {
    overlay: Box<Overlay>,
    done: Done,
}

const CLASS: PCWSTR = w!("RustSnapOverlay");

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
        let _ = ShowWindow(hwnd, SW_SHOW);
        crate::to_front(hwnd);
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
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            update(hwnd, |o| o.mouse_down(p));
        }
        WM_MOUSEMOVE => update(hwnd, |o| {
            o.mouse_move(p);
            None
        }),
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            // La position du relâchement fait foi, même sans WM_MOUSEMOVE juste avant.
            update(hwnd, |o| {
                o.mouse_move(p);
                o.mouse_up()
            });
        }
        WM_KEYDOWN if wp.0 as u16 == VK_ESCAPE.0 => finish(hwnd, Outcome::Cancel),
        WM_RBUTTONUP | WM_CLOSE | WM_DISPLAYCHANGE => finish(hwnd, Outcome::Cancel),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{dump, sample};

    fn overlay(snip: Snip) -> Overlay {
        let mon = vec![Monitor { rect: R::new(0, 0, 1600, 900), scale: 1.25 }];
        Overlay::new(sample(), vec![R::new(200, 120, 1300, 700)], mon, (400, 300), snip).unwrap()
    }
    fn screen(o: &Overlay) -> Image {
        let d = Dib::new(1600, 900).unwrap();
        o.paint(d.dc, d.bounds());
        d.to_image()
    }

    #[test]
    fn rectangle_exact_et_clic_ignore() {
        let mut o = overlay(Snip::Rect);
        o.mouse_down((500, 400));
        assert_eq!(o.mouse_up(), None);
        o.mouse_down((500, 400));
        o.mouse_move((101, 151));
        assert_eq!(o.mouse_up(), Some(Outcome::Take));
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (400, 250));
        assert_eq!(img.px[0], o.base.pixels()[151 * 1600 + 101] & 0xFFFFFF);
    }

    #[test]
    fn fenetre_et_plein_ecran() {
        let mut o = overlay(Snip::Window);
        o.mouse_down((400, 300));
        assert_eq!(o.mouse_up(), Some(Outcome::Take));
        assert_eq!(o.sel, Some(R::new(200, 120, 1300, 700)));

        let mut o = overlay(Snip::Rect);
        let r = o.bar().2[2].1;
        assert_eq!(o.mouse_down((r.x0 + 5, r.y0 + 5)), Some(Outcome::Take));
        assert_eq!(o.sel, Some(R::new(0, 0, 1600, 900)));
    }

    #[test]
    fn forme_libre_masquee() {
        let mut o = overlay(Snip::Rect);
        let r = o.bar().2[3].1;
        o.mouse_move((r.x0 + 5, r.y0 + 5));
        o.mouse_down((r.x0 + 5, r.y0 + 5));
        o.mouse_up();
        assert_eq!(o.snip, Snip::Free);
        dump("1-barre.png", &screen(&o));
        o.mouse_down((20, 300));
        for p in [(120, 200), (180, 300), (120, 400)] {
            o.mouse_move(p);
        }
        assert_eq!(o.mouse_up(), Some(Outcome::Take));
        let img = o.render().unwrap();
        assert_eq!((img.w, img.h), (161, 201));
        assert_eq!(img.px[0], 0xFFFFFF);
        assert_eq!(img.px[100 * 161 + 100], o.base.pixels()[300 * 1600 + 120] & 0xFFFFFF);
    }

    /// Un redessin partiel doit donner la même image qu'un redessin complet.
    #[test]
    fn redessin_partiel_identique() {
        for snip in [Snip::Rect, Snip::Window, Snip::Free] {
            let mut o = overlay(snip);
            let d = Dib::new(1600, 900).unwrap();
            o.paint(d.dc, d.bounds());
            let bar = o.bar().2[1].1;
            for (i, p) in [(50, 60), (bar.x0 + 9, bar.y0 + 9), (300, 200), (300, 200), (900, 600), (700, 350)].iter().enumerate() {
                let before = o.dirty();
                if i == 3 { o.mouse_down(*p); } else { o.mouse_move(*p) }
                for r in before.into_iter().chain(o.dirty()) {
                    o.paint(d.dc, r);
                }
                assert!(d.to_image().px == screen(&o).px, "étape {i}");
            }
        }
    }
}
