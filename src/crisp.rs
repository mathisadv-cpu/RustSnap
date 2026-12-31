//! Texte et icônes nets : DirectWrite et Direct2D, alignés sur la grille de pixels.

use crate::gfx::{Font, R};
use crate::icons::Art;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

struct Crisp {
    d2d: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    write: IDWriteFactory,
    names: [(&'static HSTRING, DWRITE_FONT_WEIGHT); 2],
    formats: HashMap<(bool, u32), IDWriteTextFormat>,
    shapes: HashMap<usize, ID2D1PathGeometry>,
}

// Jamais libéré à la fin du programme : Direct2D serait déjà déchargé, et l'appel planterait.
thread_local!(static CRISP: ManuallyDrop<RefCell<Option<Crisp>>> = const { ManuallyDrop::new(RefCell::new(None)) });

/// `None` si Direct2D est indisponible : l'appelant garde alors l'ancien dessin.
fn with<T>(f: impl FnOnce(&mut Crisp) -> Result<T>) -> Option<T> {
    CRISP.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Crisp::new().ok();
        }
        let out = f(c.as_mut()?);
        if out.is_err() {
            // Pilote réinitialisé, par exemple : tout est recréé au prochain dessin.
            *c = None;
        }
        out.ok()
    })
}

fn color(argb: u32) -> D2D1_COLOR_F {
    let f = |shift: u32| (argb >> shift & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: f(24) }
}

impl Crisp {
    fn new() -> Result<Crisp> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                // De petites zones d'une image en mémoire : le processeur va plus vite que la carte graphique.
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let target = d2d.CreateDCRenderTarget(&props)?;
            // Même lissage que le reste de Windows : ClearType s'il est actif.
            let mut kind = FE_FONTSMOOTHINGSTANDARD;
            let _ = SystemParametersInfoW(SPI_GETFONTSMOOTHINGTYPE, 0, Some((&raw mut kind).cast()), Default::default());
            target.SetTextAntialiasMode(if kind == FE_FONTSMOOTHINGCLEARTYPE {
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            });
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            // Police de Windows 11, sinon celle de Windows 10.
            let mut fonts = None;
            write.GetSystemFontCollection(&mut fonts, false)?;
            let has = |name: PCWSTR| {
                let (mut i, mut found) = (0, BOOL(0));
                fonts.as_ref().is_some_and(|f| f.FindFamilyName(name, &mut i, &mut found).is_ok()) && found.as_bool()
            };
            let (new, old) = (windows::core::h!("Segoe UI Variable Text"), windows::core::h!("Segoe UI"));
            let name = if has(w!("Segoe UI Variable Text")) { new } else { old };
            let names = [(name, DWRITE_FONT_WEIGHT_NORMAL), (name, DWRITE_FONT_WEIGHT_SEMI_BOLD)];
            Ok(Crisp { d2d, target, write, names, formats: HashMap::new(), shapes: HashMap::new() })
        }
    }

    fn layout(&mut self, s: &str, font: Font, size: f32) -> Result<IDWriteTextLayout> {
        let semi = matches!(font, Font::Semi);
        let key = (semi, size.to_bits());
        if !self.formats.contains_key(&key) {
            let (name, weight) = self.names[semi as usize];
            let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
            let f = unsafe { self.write.CreateTextFormat(name, None, weight, style, stretch, size, w!("fr-fr"))? };
            unsafe { f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
            self.formats.insert(key, f);
        }
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.write.CreateTextLayout(&text, &self.formats[&key], 0.0, 0.0) }
    }

    /// Dessine dans `r`, en coordonnées de la surface entière.
    fn paint(&self, dc: HDC, r: R, argb: u32, f: impl FnOnce(&ID2D1DCRenderTarget, &ID2D1SolidColorBrush)) -> Result<()> {
        if r.is_empty() {
            return Ok(());
        }
        unsafe {
            self.target.BindDC(dc, &RECT { left: r.x0, top: r.y0, right: r.x1, bottom: r.y1 })?;
            let brush = self.target.CreateSolidColorBrush(&color(argb), None)?;
            self.target.BeginDraw();
            f(&self.target, &brush);
            self.target.EndDraw(None, None)
        }
    }

    fn geometry(&mut self, path: &'static str) -> Result<ID2D1PathGeometry> {
        if let Some(g) = self.shapes.get(&(path.as_ptr() as usize)) {
            return Ok(g.clone());
        }
        let geo = unsafe { self.d2d.CreatePathGeometry()? };
        unsafe {
            let sink = geo.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            let mut open = false;
            for (c, v) in commands(path) {
                let p = |i: usize| Vector2 { x: v[i], y: v[i + 1] };
                match c {
                    'M' => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        sink.BeginFigure(p(0), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    'L' => sink.AddLine(p(0)),
                    'C' => sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(0), point2: p(2), point3: p(4) }),
                    _ => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            sink.Close()?;
        }
        self.shapes.insert(path.as_ptr() as usize, geo.clone());
        Ok(geo)
    }
}

/// Lit un tracé `M x y L x y C … Z` à coordonnées absolues.
fn commands(path: &str) -> impl Iterator<Item = (char, Vec<f32>)> {
    let starts = path.char_indices().filter(|c| c.1.is_ascii_alphabetic()).map(|c| c.0);
    let ends = starts.clone().skip(1).chain([path.len()]);
    starts.zip(ends).map(|(a, b)| {
        let numbers = path[a + 1..b].split_whitespace().map(|n| n.parse().unwrap_or_default());
        (path.as_bytes()[a] as char, numbers.collect())
    })
}

pub fn measure(s: &str, font: Font, size: f32) -> Option<(f32, f32)> {
    with(|c| {
        let l = c.layout(s, font, size)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.GetMetrics(&mut m)? };
        Ok((m.widthIncludingTrailingWhitespace, m.height))
    })
}

pub fn text(dc: HDC, clip: R, s: &str, at: (f32, f32), font: Font, size: f32, argb: u32) -> Option<()> {
    with(|c| {
        let l = c.layout(s, font, size)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.GetMetrics(&mut m)? };
        let (x, y) = (at.0.round() as i32, at.1.round() as i32);
        let r = R::xywh(x - 2, y - 2, m.widthIncludingTrailingWhitespace as i32 + 6, m.height as i32 + 6).intersect(&clip);
        c.paint(dc, r, argb, |t, b| unsafe {
            t.DrawTextLayout(Vector2 { x: (x - r.x0) as f32, y: (y - r.y0) as f32 }, &l, b, D2D1_DRAW_TEXT_OPTIONS_NONE);
        })
    })
}

/// Choisit le dessin prévu pour la taille voulue : c'est lui qui tombe juste sur les pixels.
fn pick(art: &'static Art, want: f32) -> (&'static str, f32, f32) {
    let near = art.0.iter().min_by(|a, b| (a.0 as f32 - want).abs().total_cmp(&(b.0 as f32 - want).abs())).unwrap();
    if (near.0 as f32 - want).abs() <= want * 0.1 {
        return (near.1, near.0 as f32, 1.0);
    }
    let base = art.0.iter().rev().find(|a| (want / a.0 as f32).fract() == 0.0).unwrap_or(near);
    let size = want.round();
    (base.1, size, size / base.0 as f32)
}

/// Icône centrée sur `cx`, `cy`, d'environ `size` pixels de côté.
pub fn icon(dc: HDC, clip: R, art: &'static Art, cx: f32, cy: f32, size: f32, argb: u32) -> Option<()> {
    let (path, size, zoom) = pick(art, size);
    let (x, y) = ((cx - size / 2.0).round() as i32, (cy - size / 2.0).round() as i32);
    let nudge = |n: u8| match size as i32 {
        ..=20 if zoom == 1.0 => n as f32 * 0.5,
        24 => n as f32 * 0.25,
        _ => 0.0,
    };
    let (dx, dy) = (nudge(art.1.0), nudge(art.1.1));
    with(|c| {
        let geo = c.geometry(path)?;
        let r = R::xywh(x, y, size as i32, size as i32).intersect(&clip);
        c.paint(dc, r, argb, |t, b| unsafe {
            let at = Matrix3x2 { m11: zoom, m12: 0.0, m21: 0.0, m22: zoom, m31: (x - r.x0) as f32 + dx, m32: (y - r.y0) as f32 + dy };
            t.SetTransform(&at);
            t.FillGeometry(&geo.cast::<ID2D1Geometry>().unwrap(), b, None);
            t.SetTransform(&Matrix3x2::identity());
        })
    })
}
