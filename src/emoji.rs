//! Émojis en couleurs. GDI+ ne sait pas les dessiner : Direct2D s'en charge, une fois par émoji.

use crate::gfx::{Dib, Gfx};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{HSTRING, Result, w};

pub const ALL: [&str; 18] = [
    "❤️", "⭐", "❓", "✔️", "❌", "🔥", //
    "👍", "👎", "👏", "🙌", "👀", "💋", //
    "😢", "😄", "😜", "😍", "😂", "😲",
];
const SIZE: i32 = 192;

fn render(s: &str) -> Result<Vec<u32>> {
    let dib = Dib::new(SIZE, SIZE)?;
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let target = factory.CreateDCRenderTarget(&props)?;
        target.BindDC(dib.dc, &RECT { left: 0, top: 0, right: SIZE, bottom: SIZE })?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = write.CreateTextFormat(
            w!("Segoe UI Emoji"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            SIZE as f32 * 0.72,
            w!("fr-fr"),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let black = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
        let brush = target.CreateSolidColorBrush(&black, None)?;
        let area = D2D_RECT_F { left: 0.0, top: 0.0, right: SIZE as f32, bottom: SIZE as f32 };
        target.BeginDraw();
        target.Clear(None);
        target.DrawText(
            &HSTRING::from(s),
            &format,
            &area,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        target.EndDraw(None, None)?;
    }
    Ok(dib.pixels().to_vec())
}

pub fn draw(g: &Gfx, s: &'static str, to: (f32, f32, f32, f32)) {
    thread_local!(static CACHE: RefCell<HashMap<&'static str, Rc<Vec<u32>>>> = RefCell::default());
    let px = CACHE.with(|c| {
        c.borrow_mut().entry(s).or_insert_with(|| Rc::new(render(s).unwrap_or_default())).clone()
    });
    if !px.is_empty() {
        g.picture(&px, SIZE, SIZE, to);
    }
}
