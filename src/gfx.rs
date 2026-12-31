//! Surfaces mémoire (DIB 32 bits) et petite surcouche GDI+ pour le dessin anticrénelé.

use crate::crisp;
use crate::icons::Art;
use std::cell::Cell;
use std::sync::Once;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use std::result::Result::Ok; // GdiPlus exporte aussi un `Ok`.
use windows::Win32::Graphics::GdiPlus::*;
use windows::core::{HSTRING, Result, w};

pub type Pt = (i32, i32);

/// Rectangle demi-ouvert : `x1` et `y1` sont exclus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct R {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl R {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> R {
        R { x0, y0, x1, y1 }
    }
    pub fn xywh(x: i32, y: i32, w: i32, h: i32) -> R {
        R::new(x, y, x + w, y + h)
    }
    /// Rectangle couvrant les deux pixels donnés, inclus.
    pub fn spanning(a: Pt, b: Pt) -> R {
        R::new(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0) + 1, a.1.max(b.1) + 1)
    }
    pub fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> i32 {
        self.y1 - self.y0
    }
    pub fn is_empty(&self) -> bool {
        self.w() <= 0 || self.h() <= 0
    }
    pub fn contains(&self, p: Pt) -> bool {
        p.0 >= self.x0 && p.0 < self.x1 && p.1 >= self.y0 && p.1 < self.y1
    }
    pub fn intersect(&self, o: &R) -> R {
        R::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }
    pub fn union(&self, o: &R) -> R {
        R::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn inflate(&self, d: i32) -> R {
        R::new(self.x0 - d, self.y0 - d, self.x1 + d, self.y1 + d)
    }
    pub fn offset(&self, dx: i32, dy: i32) -> R {
        R::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }
    /// Décale le rectangle pour qu'il tienne dans `o` (sans le redimensionner).
    pub fn shifted_into(&self, o: &R) -> R {
        let dx = (o.x0 - self.x0).max(0) + (o.x1 - self.x1).min(0);
        let dy = (o.y0 - self.y0).max(0) + (o.y1 - self.y1).min(0);
        self.offset(dx, dy)
    }
}

impl From<RECT> for R {
    fn from(r: RECT) -> R {
        R::new(r.left, r.top, r.right, r.bottom)
    }
}
impl From<R> for RECT {
    fn from(r: R) -> RECT {
        RECT { left: r.x0, top: r.y0, right: r.x1, bottom: r.y1 }
    }
}

/// Image finale, pixels 0x00RRGGBB.
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// Bitmap mémoire 32 bits, lignes de haut en bas, avec son contexte GDI.
pub struct Dib {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Dib {
    pub fn new(w: i32, h: i32) -> Result<Dib> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bmp.into());
            Ok(Dib { dc, bmp, old, bits: bits.cast(), w, h })
        }
    }
    pub fn bounds(&self) -> R {
        R::new(0, 0, self.w, self.h)
    }
    pub fn pixels(&self) -> &[u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.w * self.h) as usize)
        }
    }
    pub fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }
    /// Copie `r` depuis `src` (mêmes coordonnées) vers la position `to`.
    pub fn blit(&self, src: &Dib, r: R, to: Pt) {
        if !r.is_empty() {
            unsafe {
                let _ = BitBlt(self.dc, to.0, to.1, r.w(), r.h(), Some(src.dc), r.x0, r.y0, SRCCOPY);
            }
        }
    }
    pub fn to_image(&self) -> Image {
        Image { w: self.w, h: self.h, px: self.pixels().iter().map(|p| p & 0xFF_FFFF).collect() }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub fn init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        let mut token = 0;
        GdiplusStartup(&mut token, &input, std::ptr::null_mut());
    });
}

#[derive(Clone, Copy)]
pub enum Font {
    Ui,
    Semi,
}

/// Contexte GDI+. Les coordonnées entières tombent sur les bords des pixels.
pub struct Gfx {
    g: *mut GpGraphics,
    fmt: *mut GpStringFormat,
    dc: HDC,
    clip: Cell<Option<R>>,
}

impl Gfx {
    pub fn new(dc: HDC) -> Gfx {
        init();
        unsafe {
            let mut g = std::ptr::null_mut();
            GdipCreateFromHDC(dc, &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAlias);
            let mut fmt = std::ptr::null_mut();
            GdipStringFormatGetGenericTypographic(&mut fmt);
            // MeasureTrailingSpaces | NoWrap | NoClip
            GdipSetStringFormatFlags(fmt, 0x800 | 0x1000 | 0x4000);
            Gfx { g, fmt, dc, clip: Cell::new(None) }
        }
    }
    /// Zone visible, pour les dessins qui ne passent pas par GDI+.
    fn visible(&self) -> R {
        self.flush();
        let mut b = RECT::default();
        unsafe { GetClipBox(self.dc, &mut b) };
        let b = R::from(b);
        self.clip.get().map_or(b, |c| c.intersect(&b))
    }
    pub fn clip(&self, r: R) {
        self.clip.set(Some(r));
        unsafe {
            GdipSetClipRectI(self.g, r.x0, r.y0, r.w().max(0), r.h().max(0), CombineModeReplace);
        }
    }
    pub fn flush(&self) {
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
        }
    }
    fn brush(&self, argb: u32, f: impl FnOnce(*mut GpBrush)) {
        unsafe {
            let mut b: *mut GpSolidFill = std::ptr::null_mut();
            GdipCreateSolidFill(argb, &mut b);
            f(b.cast());
            GdipDeleteBrush(b.cast());
        }
    }
    fn pen(&self, argb: u32, width: f32, round: bool, f: impl FnOnce(*mut GpPen)) {
        unsafe {
            let mut p = std::ptr::null_mut();
            GdipCreatePen1(argb, width, UnitPixel, &mut p);
            if round {
                GdipSetPenLineCap197819(p, LineCapRound, LineCapRound, DashCapRound);
                GdipSetPenLineJoin(p, LineJoinRound);
            }
            f(p);
            GdipDeletePen(p);
        }
    }
    pub fn lines(&self, pts: &[(f32, f32)], argb: u32, width: f32) {
        let pts: Vec<PointF> = pts.iter().map(|p| PointF { X: p.0, Y: p.1 }).collect();
        self.pen(argb, width, true, |p| unsafe {
            GdipDrawLines(self.g, p, pts.as_ptr(), pts.len() as i32);
        });
    }
    pub fn fill_poly(&self, pts: &[(f32, f32)], argb: u32) {
        let pts: Vec<PointF> = pts.iter().map(|p| PointF { X: p.0, Y: p.1 }).collect();
        self.brush(argb, |b| unsafe {
            GdipFillPolygon(self.g, b, pts.as_ptr(), pts.len() as i32, FillModeWinding);
        });
    }
    pub fn fill(&self, r: R, argb: u32) {
        self.brush(argb, |b| unsafe {
            GdipFillRectangle(self.g, b, r.x0 as f32, r.y0 as f32, r.w() as f32, r.h() as f32);
        });
    }
    /// Remplit `area` sauf les rectangles arrondis donnés.
    pub fn fill_around(&self, area: R, holes: &[R], radius: f32, argb: u32) {
        unsafe {
            let mut region = std::ptr::null_mut();
            let rect = Rect { X: area.x0, Y: area.y0, Width: area.w(), Height: area.h() };
            GdipCreateRegionRectI(&rect, &mut region);
            for h in holes.iter().filter(|h| !h.is_empty()) {
                self.round_path(*h, 0.0, radius, |p| {
                    GdipCombineRegionPath(region, p, CombineModeExclude);
                });
            }
            self.brush(argb, |b| {
                GdipFillRegion(self.g, b, region);
            });
            GdipDeleteRegion(region);
        }
    }
    /// Contour dessiné à l'extérieur de `r`.
    pub fn frame(&self, r: R, argb: u32, t: i32) {
        self.fill(R::new(r.x0 - t, r.y0 - t, r.x1 + t, r.y0), argb);
        self.fill(R::new(r.x0 - t, r.y1, r.x1 + t, r.y1 + t), argb);
        self.fill(R::new(r.x0 - t, r.y0, r.x0, r.y1), argb);
        self.fill(R::new(r.x1, r.y0, r.x1 + t, r.y1), argb);
    }
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, argb: u32, width: f32) {
        self.pen(argb, width, true, |p| unsafe {
            GdipDrawRectangle(self.g, p, x, y, w, h);
        });
    }
    pub fn ellipse(&self, x: f32, y: f32, w: f32, h: f32, argb: u32, width: f32) {
        self.pen(argb, width, false, |p| unsafe {
            GdipDrawEllipse(self.g, p, x, y, w, h);
        });
    }
    pub fn disc(&self, cx: f32, cy: f32, r: f32, argb: u32) {
        self.brush(argb, |b| unsafe {
            GdipFillEllipse(self.g, b, cx - r, cy - r, 2.0 * r, 2.0 * r);
        });
    }
    fn round_path(&self, r: R, inset: f32, radius: f32, f: impl FnOnce(*mut GpPath)) {
        let (x, y) = (r.x0 as f32 + inset, r.y0 as f32 + inset);
        let (w, h) = (r.w() as f32 - 2.0 * inset, r.h() as f32 - 2.0 * inset);
        let d = (radius * 2.0).min(w).min(h).max(0.1);
        unsafe {
            let mut path = std::ptr::null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            f(path);
            GdipDeletePath(path);
        }
    }
    pub fn round(&self, r: R, radius: f32, argb: u32) {
        self.round_path(r, 0.0, radius, |path| {
            self.brush(argb, |b| unsafe {
                GdipFillPath(self.g, b, path);
            })
        });
    }
    /// Contour arrondi d'un pixel, dessiné à l'intérieur de `r`.
    pub fn round_line(&self, r: R, radius: f32, argb: u32) {
        self.round_path(r, 0.5, radius, |path| {
            self.pen(argb, 1.0, false, |p| unsafe {
                GdipDrawPath(self.g, p, path);
            })
        });
    }
    /// Cadre en pointillés, juste à l'extérieur de `r`.
    pub fn dashed(&self, r: R, argb: u32) {
        self.pen(argb, 1.0, false, |p| unsafe {
            GdipSetPenDashStyle(p, DashStyleCustom);
            GdipSetPenDashArray(p, [4.0f32, 3.0].as_ptr(), 2);
            GdipDrawRectangle(self.g, p, r.x0 as f32 - 0.5, r.y0 as f32 - 0.5, r.w() as f32 + 1.0, r.h() as f32 + 1.0);
        });
    }
    pub fn fill_ellipse(&self, x: f32, y: f32, w: f32, h: f32, argb: u32) {
        self.brush(argb, |b| unsafe {
            GdipFillEllipse(self.g, b, x, y, w, h);
        });
    }
    /// Pixels ARGB prémultipliés, mis à l'échelle de la zone donnée.
    pub fn picture(&self, px: &[u32], w: i32, h: i32, to: (f32, f32, f32, f32)) {
        const PARGB: i32 = 0xE200B;
        unsafe {
            let mut bmp = std::ptr::null_mut();
            GdipCreateBitmapFromScan0(w, h, w * 4, PARGB, Some(px.as_ptr().cast()), &mut bmp);
            GdipSetInterpolationMode(self.g, InterpolationModeHighQualityBicubic);
            GdipDrawImageRect(self.g, bmp.cast(), to.0, to.1, to.2, to.3);
            GdipDisposeImage(bmp.cast());
        }
    }
    fn font(&self, font: Font, size: f32, f: impl FnOnce(*mut GpFont)) {
        unsafe {
            let (name, style) = match font {
                Font::Ui => (w!("Segoe UI"), 0),
                Font::Semi => (w!("Segoe UI Semibold"), 0),
            };
            let (mut family, mut handle) = (std::ptr::null_mut(), std::ptr::null_mut());
            if GdipCreateFontFamilyFromName(name, std::ptr::null_mut(), &mut family).0 != 0 {
                GdipGetGenericFontFamilySansSerif(&mut family);
            }
            GdipCreateFont(family, size, style, UnitPixel, &mut handle);
            f(handle);
            GdipDeleteFont(handle);
            GdipDeleteFontFamily(family);
        }
    }
    pub fn text(&self, s: &str, x: f32, y: f32, font: Font, size: f32, argb: u32) {
        if s.is_empty() || crisp::text(self.dc, self.visible(), s, (x, y), font, size, argb).is_some() {
            return;
        }
        let hs = HSTRING::from(s);
        let layout = RectF { X: x, Y: y, Width: 0.0, Height: 0.0 };
        self.font(font, size, |f| {
            self.brush(argb, |b| unsafe {
                GdipDrawString(self.g, &hs, hs.len() as i32, f, &layout, self.fmt, b);
            })
        });
    }
    pub fn measure(&self, s: &str, font: Font, size: f32) -> (f32, f32) {
        if let Some(m) = crisp::measure(s, font, size) {
            return m;
        }
        let hs = HSTRING::from(s);
        let (layout, mut out) = (RectF::default(), RectF::default());
        let (mut a, mut b) = (0, 0);
        self.font(font, size, |f| unsafe {
            GdipMeasureString(self.g, &hs, hs.len() as i32, f, &layout, self.fmt, &mut out, &mut a, &mut b);
        });
        (out.Width, out.Height)
    }
    pub fn text_centered(&self, s: &str, cx: f32, cy: f32, font: Font, size: f32, argb: u32) {
        let (w, h) = self.measure(s, font, size);
        self.text(s, cx - w / 2.0, cy - h / 2.0, font, size, argb);
    }
}

impl Gfx {
    /// Icône d'environ `size` pixels, centrée sur `cx`, `cy`.
    pub fn art(&self, art: &'static Art, cx: f32, cy: f32, size: f32, argb: u32) {
        crisp::icon(self.dc, self.visible(), art, cx, cy, size, argb);
    }
}

/// Largeur d'un texte, sans surface de dessin sous la main.
pub fn text_width(s: &str, font: Font, size: f32) -> f32 {
    thread_local!(static SCRATCH: Option<Dib> = Dib::new(1, 1).ok());
    SCRATCH.with(|d| d.as_ref().map_or(0.0, |d| Gfx::new(d.dc).measure(s, font, size).0))
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteStringFormat(self.fmt);
            GdipDeleteGraphics(self.g);
        }
    }
}
