//! Menus, palettes et émojis : petites fenêtres modales dessinées par l'application.

use crate::gfx::{Dib, Font, Gfx, Pt, R, text_width};
use crate::shapes::{MARKERS, NONE};
use crate::ui::{Icon, TEXT, Theme, draw_icon};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

pub trait Popup {
    fn size(&self) -> Pt;
    fn paint(&self, g: &Gfx, t: &Theme);
    /// Renvoie `true` si la fenêtre doit se fermer.
    fn mouse(&mut self, p: Pt, press: bool, held: bool) -> bool;
    fn key(&mut self, _: VIRTUAL_KEY) -> bool {
        false
    }
}

pub enum Place {
    /// Coin supérieur gauche.
    At(Pt),
    /// Sous l'élément, ou au-dessus s'il n'y a pas la place.
    Below(R),
}

// ---- Menu ----

#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    None,
    /// Choix courant d'une liste.
    Current,
    Check(bool),
}

#[derive(Clone)]
pub struct Item {
    pub icon: Option<Icon>,
    pub text: String,
    pub hint: String,
    pub mark: Mark,
    pub enabled: bool,
    /// Trait de séparation au-dessus.
    pub split: bool,
}

pub fn item(icon: Option<Icon>, text: &str, hint: impl Into<String>) -> Item {
    Item { icon, text: text.into(), hint: hint.into(), mark: Mark::None, enabled: true, split: false }
}
impl Item {
    pub fn mark(mut self, m: Mark) -> Item {
        self.mark = m;
        self
    }
    pub fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }
    pub fn split(mut self) -> Item {
        self.split = true;
        self
    }
}

pub struct Menu {
    items: Vec<Item>,
    s: f32,
    row: f32,
    w: f32,
    hot: Option<usize>,
    pub choice: Option<usize>,
}

impl Menu {
    pub fn new(items: Vec<Item>, s: f32) -> Menu {
        let list = items.iter().any(|i| i.mark == Mark::Current);
        let w = items.iter().map(|i| {
            let hint = if i.hint.is_empty() { 0.0 } else { 30.0 + text_width(&i.hint, Font::Ui, 12.0) };
            text_width(&i.text, Font::Ui, TEXT) + hint
        });
        let lead = if items.iter().any(|i| i.icon.is_some() || matches!(i.mark, Mark::Check(_))) { 38.0 } else { 16.0 };
        let w = w.fold(60.0, f32::max) + lead + 22.0;
        Menu { items, s, row: if list { 37.0 } else { 32.0 }, w, hot: None, choice: None }
    }
    fn rects(&self) -> Vec<R> {
        let mut y = 4.0;
        self.items
            .iter()
            .map(|i| {
                y += if i.split { 5.0 } else { 0.0 };
                let r = [4.0, y, self.w - 4.0, y + self.row - 2.0].map(|v| (v * self.s) as i32);
                y += self.row;
                R::new(r[0], r[1], r[2], r[3])
            })
            .collect()
    }
    fn pick(&mut self, i: usize) -> bool {
        self.choice = Some(i).filter(|i| self.items[*i].enabled);
        self.choice.is_some()
    }
}

impl Popup for Menu {
    fn size(&self) -> Pt {
        let h = self.rects().last().map_or(0, |r| r.y1);
        ((self.w * self.s) as i32, h + (5.0 * self.s) as i32)
    }
    fn paint(&self, g: &Gfx, t: &Theme) {
        let s = self.s;
        let icons = self.items.iter().any(|i| i.icon.is_some() || matches!(i.mark, Mark::Check(_)));
        for (i, (it, r)) in self.items.iter().zip(self.rects()).enumerate() {
            let cy = (r.y0 + r.y1) as f32 / 2.0;
            if it.split {
                let y = r.y0 - (4.0 * s) as i32;
                g.fill(R::new(0, y, (self.w * s) as i32, y + 1), t.line);
            }
            if it.mark == Mark::Current || self.hot == Some(i) && it.enabled {
                g.round(r, 4.0 * s, t.hover);
            }
            if it.mark == Mark::Current {
                let h = (8.0 * s) as i32;
                g.round(R::new(r.x0, cy as i32 - h, r.x0 + (3.0 * s) as i32, cy as i32 + h), 1.5 * s, t.accent);
            }
            let ink = if it.enabled { t.ink } else { t.faint };
            if let Some(icon) = it.icon {
                draw_icon(g, icon, 24.0 * s, cy, s, ink);
            } else if it.mark == Mark::Check(true) {
                draw_icon(g, crate::ui::glyph::CHECK, 22.0 * s, cy, s * 0.75, ink);
            }
            let h = g.measure(&it.text, Font::Ui, TEXT * s).1;
            g.text(&it.text, if icons { 40.0 } else { 16.0 } * s, cy - h / 2.0, Font::Ui, TEXT * s, ink);
            if !it.hint.is_empty() {
                let (w, h) = g.measure(&it.hint, Font::Ui, 12.0 * s);
                g.text(&it.hint, (self.w - 14.0) * s - w, cy - h / 2.0, Font::Ui, 12.0 * s, t.soft);
            }
        }
    }
    fn mouse(&mut self, p: Pt, press: bool, _: bool) -> bool {
        self.hot = self.rects().iter().position(|r| r.contains(p));
        press && self.hot.is_some_and(|i| self.pick(i))
    }
    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        let n = self.items.len();
        let now = self.hot.or(self.items.iter().position(|i| i.mark == Mark::Current));
        match k {
            VK_DOWN => self.hot = Some(now.map_or(0, |i| (i + 1) % n)),
            VK_UP => self.hot = Some(now.map_or(n - 1, |i| (i + n - 1) % n)),
            VK_RETURN | VK_SPACE => return self.hot.is_some_and(|i| self.pick(i)),
            _ => {}
        }
        false
    }
}

// ---- Couleurs, opacité et taille ----

pub struct Palette {
    colors: Vec<u32>,
    pub color: u32,
    /// Couleur avec réglage d'opacité (octet alpha).
    opacity: bool,
    pub size: Option<(f32, f32, f32)>,
    s: f32,
    drag: Option<Slider>,
}

#[derive(Clone, Copy, PartialEq)]
enum Slider {
    Opacity,
    Size,
}

impl Palette {
    pub fn new(colors: Vec<u32>, color: u32, opacity: bool, size: Option<(f32, f32, f32)>, s: f32) -> Palette {
        Palette { colors, color, opacity, size, s, drag: None }
    }
    fn dot(&self, i: usize) -> (f32, f32) {
        ((30.0 + (i % 6) as f32 * 52.0) * self.s, (65.0 + (i / 6) as f32 * 52.0) * self.s)
    }
    fn after_dots(&self) -> f32 {
        39.0 + self.colors.len().div_ceil(6) as f32 * 52.0
    }
    fn track(&self, which: Slider) -> R {
        let y = match which {
            Slider::Opacity => self.after_dots() + 36.0,
            Slider::Size => self.after_dots() + if self.opacity { 60.0 } else { 0.0 } + 112.0,
        };
        let r = [12.0, y - 12.0, 308.0, y + 12.0].map(|v| (v * self.s) as i32);
        R::new(r[0], r[1], r[2], r[3])
    }
    fn slide(&mut self, which: Slider, x: i32) {
        let t = self.track(which);
        let knob = 10.0 * self.s;
        let v = ((x - t.x0) as f32 - knob) / (t.w() as f32 - 2.0 * knob);
        let v = v.clamp(0.0, 1.0);
        match (which, &mut self.size) {
            (Slider::Opacity, _) => self.color = self.color & 0xFFFFFF | ((v * 255.0).round().max(1.0) as u32) << 24,
            (_, Some(sz)) => sz.0 = (sz.1 + v * (sz.2 - sz.1)).round(),
            _ => {}
        }
    }
    fn knob(&self, which: Slider) -> f32 {
        let t = self.track(which);
        let v = match (which, self.size) {
            (Slider::Size, Some((v, a, b))) => (v - a) / (b - a),
            _ => (self.color >> 24) as f32 / 255.0,
        };
        let k = 10.0 * self.s;
        t.x0 as f32 + k + v.clamp(0.0, 1.0) * (t.w() as f32 - 2.0 * k)
    }
}

impl Popup for Palette {
    fn size(&self) -> Pt {
        let h = self.after_dots() + if self.opacity { 60.0 } else { 0.0 } + if self.size.is_some() { 145.0 } else { 0.0 };
        ((322.0 * self.s) as i32, ((h + 8.0) * self.s) as i32)
    }
    fn paint(&self, g: &Gfx, t: &Theme) {
        let s = self.s;
        let title = |text: &str, y: f32, ink: u32| g.text(text, 12.0 * s, y * s, Font::Semi, TEXT * s, ink);
        title("Couleurs", 10.0, t.ink);
        for (i, c) in self.colors.iter().enumerate() {
            let (x, y) = self.dot(i);
            if *c == NONE {
                g.ellipse(x - 17.0 * s, y - 17.0 * s, 34.0 * s, 34.0 * s, t.soft, 1.5 * s);
                g.lines(&[(x - 12.0 * s, y + 12.0 * s), (x + 12.0 * s, y - 12.0 * s)], t.soft, 1.5 * s);
            } else {
                g.disc(x, y, 18.0 * s, *c);
                g.ellipse(x - 17.5 * s, y - 17.5 * s, 35.0 * s, 35.0 * s, 0x30808080, s);
            }
            if *c == NONE && self.color == NONE || *c != NONE && self.color != NONE && c & 0xFFFFFF == self.color & 0xFFFFFF {
                g.ellipse(x - 19.0 * s, y - 19.0 * s, 38.0 * s, 38.0 * s, t.ink, 2.0 * s);
            }
        }
        let slider = |which: Slider| {
            let (r, x) = (self.track(which), self.knob(which));
            let cy = (r.y0 + r.y1) as f32 / 2.0;
            g.lines(&[(r.x0 as f32 + 2.0, cy), (r.x1 as f32 - 2.0, cy)], t.faint, 4.0 * s);
            g.lines(&[(r.x0 as f32 + 2.0, cy), (x, cy)], if self.color == NONE { t.faint } else { t.accent }, 4.0 * s);
            g.disc(x, cy, 10.0 * s, t.button);
            g.ellipse(x - 10.0 * s, cy - 10.0 * s, 20.0 * s, 20.0 * s, t.line, s);
            g.disc(x, cy, 6.0 * s, t.accent);
        };
        let mut y = self.after_dots();
        if self.opacity {
            title("Opacité", y + 2.0, if self.color == NONE { t.faint } else { t.ink });
            slider(Slider::Opacity);
            y += 60.0;
        }
        if let Some((width, ..)) = self.size {
            title("Taille", y + 2.0, t.ink);
            let wave: Vec<_> = (0..=60)
                .map(|i| i as f32 / 60.0)
                .map(|v| ((38.0 + v * 246.0) * s, (y + 62.0 - (v * std::f32::consts::TAU).sin() * 12.0) * s))
                .collect();
            let color = if self.color == NONE { t.faint } else { self.color };
            g.lines(&wave, color, width.min(44.0) * s);
            slider(Slider::Size);
        }
    }
    fn mouse(&mut self, p: Pt, press: bool, held: bool) -> bool {
        if press {
            let near = |i: &usize| {
                let (x, y) = self.dot(*i);
                (p.0 as f32 - x).hypot(p.1 as f32 - y) <= 22.0 * self.s
            };
            if let Some(i) = (0..self.colors.len()).find(near) {
                let c = self.colors[i];
                // L'opacité choisie survit au changement de couleur.
                let alpha = if self.opacity && self.color != NONE { self.color & 0xFF000000 } else { 0xFF000000 };
                self.color = if c == NONE { NONE } else { c & 0xFFFFFF | alpha };
            } else if self.opacity && self.color != NONE && self.track(Slider::Opacity).contains(p) {
                self.drag = Some(Slider::Opacity);
            } else if self.size.is_some() && self.track(Slider::Size).contains(p) {
                self.drag = Some(Slider::Size);
            }
        }
        match self.drag {
            Some(d) if held => self.slide(d, p.0),
            _ => self.drag = None,
        }
        false
    }
}

pub fn marker_colors() -> Vec<u32> {
    MARKERS.to_vec()
}

// ---- Émojis ----

pub struct Emojis {
    s: f32,
    hot: Option<usize>,
    pub choice: Option<&'static str>,
}

impl Emojis {
    pub fn new(s: f32) -> Emojis {
        Emojis { s, hot: None, choice: None }
    }
    fn cell(&self, i: usize) -> R {
        let c = (40.0 * self.s) as i32;
        let m = (4.0 * self.s) as i32;
        R::xywh(m + (i as i32 % 6) * c, m + (i as i32 / 6) * c, c, c)
    }
}

impl Popup for Emojis {
    fn size(&self) -> Pt {
        let r = self.cell(crate::emoji::ALL.len() - 1);
        (r.x1 + (4.0 * self.s) as i32, r.y1 + (4.0 * self.s) as i32)
    }
    fn paint(&self, g: &Gfx, t: &Theme) {
        for (i, e) in crate::emoji::ALL.iter().enumerate() {
            let r = self.cell(i);
            if self.hot == Some(i) {
                g.round(r.inflate(-1), 4.0 * self.s, t.hover);
            }
            let d = 6.0 * self.s;
            crate::emoji::draw(g, e, (r.x0 as f32 + d, r.y0 as f32 + d, r.w() as f32 - 2.0 * d, r.h() as f32 - 2.0 * d));
        }
    }
    fn mouse(&mut self, p: Pt, press: bool, _: bool) -> bool {
        self.hot = (0..crate::emoji::ALL.len()).find(|i| self.cell(*i).contains(p));
        if press {
            self.choice = self.hot.map(|i| crate::emoji::ALL[i]);
        }
        self.choice.is_some()
    }
}

// ---- Fenêtre modale ----

const CLASS: PCWSTR = w!("RustSnapPopup");

/// La boucle de `run` traite tout ; le reste suit le comportement par défaut.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Affiche `p` jusqu'à ce qu'il se ferme. Ne jamais appeler en tenant un état emprunté :
/// la boucle distribue les messages des autres fenêtres.
pub fn run(owner: HWND, place: Place, p: &mut dyn Popup) {
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(wndproc),
            hInstance: crate::hinstance(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let (w, h) = p.size();
        let at = match place {
            Place::At(at) => at,
            Place::Below(r) => ((r.x0 + r.x1 - w) / 2, r.y1 + 6),
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST), &mut info);
        let screen: R = info.rcMonitor.into();
        let mut r = R::xywh(at.0, at.1, w, h);
        if let Place::Below(a) = place
            && r.y1 > screen.y1
        {
            r = R::xywh(at.0, a.y0 - 6 - h, w, h);
        }
        let r = r.shifted_into(&screen);
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let made = CreateWindowExW(ex, CLASS, w!("RustSnap"), WS_POPUP, r.x0, r.y0, w, h, Some(owner), None, Some(crate::hinstance()), None);
        let (Ok(hwnd), Ok(back)) = (made, Dib::new(w, h)) else { return };
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const corner).cast(), 4);
        let theme = Theme::current();
        let draw = |p: &dyn Popup| {
            let g = Gfx::new(back.dc);
            g.fill(back.bounds(), theme.popup);
            p.paint(&g, &theme);
            g.flush();
            drop(g);
            let dc = GetDC(Some(hwnd));
            let _ = BitBlt(dc, 0, 0, w, h, Some(back.dc), 0, 0, SRCCOPY);
            ReleaseDC(Some(hwnd), dc);
        };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        draw(p);
        SetCapture(hwnd);
        // Le clic dans une autre application ne nous parvient pas : on surveille le premier plan.
        SetTimer(Some(hwnd), 1, 100, None);
        let front = GetForegroundWindow();
        let mut msg = MSG::default();
        loop {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            let local = (msg.lParam.0 as i16 as i32, (msg.lParam.0 >> 16) as i16 as i32);
            match msg.message {
                WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_LBUTTONDBLCLK if msg.hwnd == hwnd => {
                    let press = matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
                    if press && !back.bounds().contains(local) {
                        break;
                    }
                    let held = msg.message != WM_LBUTTONUP && msg.wParam.0 & 1 != 0;
                    if p.mouse(local, press, held) {
                        break;
                    }
                    draw(p);
                }
                WM_RBUTTONDOWN if msg.hwnd == hwnd => break,
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    let k = VIRTUAL_KEY(msg.wParam.0 as u16);
                    if k == VK_ESCAPE || msg.message == WM_SYSKEYDOWN || p.key(k) {
                        break;
                    }
                    draw(p);
                }
                WM_KEYUP | WM_CHAR | WM_SYSCHAR => {}
                WM_PAINT if msg.hwnd == hwnd => {
                    let _ = ValidateRect(Some(hwnd), None);
                    draw(p);
                }
                WM_TIMER if msg.hwnd == hwnd => {
                    if GetForegroundWindow() != front || !IsWindow(Some(owner)).as_bool() {
                        break;
                    }
                }
                _ => {
                    DispatchMessageW(&msg);
                    if GetCapture() != hwnd {
                        break;
                    }
                }
            }
        }
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
}

pub fn menu(owner: HWND, place: Place, items: Vec<Item>, s: f32) -> Option<usize> {
    let mut m = Menu::new(items, s);
    run(owner, place, &mut m);
    m.choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::dump;
    use crate::shapes::{COLORS, shape_colors};

    fn shot(p: &dyn Popup, name: &str) {
        let (w, h) = p.size();
        let d = Dib::new(w, h).unwrap();
        let (g, t) = (Gfx::new(d.dc), Theme::new(true));
        g.fill(d.bounds(), t.popup);
        p.paint(&g, &t);
        drop(g);
        dump(name, &d.to_image());
    }

    #[test]
    fn menu_choix_et_entrees_grisees() {
        let mut m = Menu::new(
            vec![
                item(Some(Icon::Timer(0)), "Aucun délai", "").mark(Mark::Current),
                item(Some(Icon::Timer(3)), "Délai de 3 secondes", ""),
                item(Some(Icon::Timer(5)), "Délai de 5 secondes", "").enabled(false),
                item(Some(Icon::Timer(10)), "Délai de 10 secondes", "Ctrl+O").split(),
            ],
            1.0,
        );
        let r = m.rects();
        assert!(!m.mouse((20, r[2].y0 + 5), true, true));
        assert!(m.mouse((20, r[1].y0 + 5), true, true));
        assert_eq!(m.choice, Some(1));
        shot(&m, "p-menu.png");
    }

    #[test]
    fn palette_couleur_opacite_taille() {
        let mut p = Palette::new(shape_colors(), 0xFFE61B1B, true, Some((4.0, 1.0, 60.0)), 1.0);
        let t = p.track(Slider::Opacity);
        p.mouse(((t.x0 + t.x1) / 2, t.y0 + 5), true, true);
        assert!((0x7A..=0x86).contains(&(p.color >> 24)));
        let (x, y) = p.dot(2);
        p.mouse((x as i32, y as i32), true, true);
        assert_eq!(p.color & 0xFFFFFF, 0xFFFFFF);
        assert!(p.color >> 24 < 0x90);
        let t = p.track(Slider::Size);
        p.mouse((t.x1 - 1, t.y0 + 5), true, true);
        assert_eq!(p.size.unwrap().0, 60.0);
        p.size = Some((4.0, 1.0, 60.0));
        shot(&p, "p-contour.png");
        shot(&Palette::new(COLORS.to_vec(), COLORS[0], false, Some((4.0, 1.0, 60.0)), 1.0), "p-stylo.png");
        shot(&Palette::new(marker_colors(), MARKERS[0], false, Some((12.0, 12.0, 60.0)), 1.0), "p-surligneur.png");
        shot(&Emojis::new(1.0), "p-emojis.png");
    }
}
