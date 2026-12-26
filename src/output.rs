//! Images, presse-papiers et fichiers.

use crate::gfx::{Dib, Image, init};
use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0, GdipCreateFromHDC, GdipDeleteGraphics, GdipDisposeImage,
    GdipDrawImageRectI, GdipGetImageHeight, GdipGetImageWidth, GdipSaveImageToFile, GpBitmap,
};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, Result, w};

pub fn encode_png(img: &Image) -> std::result::Result<Vec<u8>, png::EncodingError> {
    let rgb: Vec<u8> = img.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    let mut out = vec![];
    let mut enc = png::Encoder::new(&mut out, img.w as u32, img.h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header()?;
    w.write_image_data(&rgb)?;
    w.finish()?;
    Ok(out)
}

pub fn decode_png(data: &[u8]) -> Option<Image> {
    let mut r = png::Decoder::new(std::io::Cursor::new(data)).read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let px = buf.as_chunks::<3>().0.iter().map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    Some(Image { w: info.width as i32, h: info.height as i32, px })
}

/// CF_DIB : en-tête puis lignes 32 bits de bas en haut.
fn dib_bytes(img: &Image) -> Vec<u8> {
    let head = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: img.w,
        biHeight: img.h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: (img.w * img.h * 4) as u32,
        ..Default::default()
    };
    let head = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) };
    let mut out = Vec::with_capacity(head.len() + img.px.len() * 4);
    out.extend_from_slice(head);
    for row in img.px.chunks_exact(img.w as usize).rev() {
        out.extend(row.iter().flat_map(|p| (p | 0xFF000000).to_le_bytes()));
    }
    out
}

unsafe fn put(format: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
        let dst = GlobalLock(mem).cast::<u8>();
        if dst.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        dst.copy_from_nonoverlapping(data.as_ptr(), data.len());
        let _ = GlobalUnlock(mem);
        // En cas de succès, la mémoire appartient au presse-papiers.
        SetClipboardData(format, Some(HANDLE(mem.0)))?;
    }
    Ok(())
}

/// Vide le presse-papiers puis y place ce que donne `f`.
fn clipboard(owner: HWND, f: impl FnOnce() -> Result<()>) -> Result<()> {
    unsafe {
        // Une autre application peut tenir le presse-papiers ouvert un court instant.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(owner)) {
            tries += 1;
            if tries == 20 {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let res = EmptyClipboard().and_then(|_| f());
        let _ = CloseClipboard();
        res
    }
}

pub fn copy(owner: HWND, img: &Image, png: &[u8]) -> Result<()> {
    clipboard(owner, || unsafe {
        put(RegisterClipboardFormatW(w!("PNG")), png)?;
        put(CF_DIB.0 as u32, &dib_bytes(img))
    })
}

fn wide_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

pub fn copy_text(owner: HWND, text: &str) -> Result<()> {
    clipboard(owner, || unsafe { put(CF_UNICODETEXT.0 as u32, &wide_bytes(text)) })
}

/// Tableau : colonnes séparées par des tabulations, et HTML pour les traitements de texte.
pub fn copy_table(owner: HWND, rows: &[Vec<String>]) -> Result<()> {
    let tsv: Vec<String> = rows.iter().map(|r| r.join("\t")).collect();
    let html = html_clip(&html_table(rows));
    clipboard(owner, || unsafe {
        put(CF_UNICODETEXT.0 as u32, &wide_bytes(&tsv.join("\r\n")))?;
        put(RegisterClipboardFormatW(w!("HTML Format")), html.as_bytes())
    })
}

fn html_table(rows: &[Vec<String>]) -> String {
    let cell = |c: &String| format!("<td>{}</td>", crate::system::escape(c));
    let row = |r: &Vec<String>| format!("<tr>{}</tr>", r.iter().map(cell).collect::<String>());
    format!("<table>{}</table>", rows.iter().map(row).collect::<String>())
}

/// En-tête imposé par le format « HTML Format » : positions en octets dans le texte.
fn html_clip(fragment: &str) -> String {
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n")
    };
    let (open, close) = ("<html><body><!--StartFragment-->", "<!--EndFragment--></body></html>");
    let start = head(0, 0, 0, 0).len();
    let (a, b) = (start + open.len(), start + open.len() + fragment.len());
    format!("{}{open}{fragment}{close}\0", head(start, b + close.len(), a, b))
}

/// Copie un fichier, comme le ferait l'explorateur.
pub fn copy_file(owner: HWND, path: &Path) -> Result<()> {
    let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let mut data = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) }.to_vec();
    data.extend(wide_bytes(&path.display().to_string()));
    data.extend([0, 0]);
    clipboard(owner, || unsafe { put(CF_HDROP.0 as u32, &data) })
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(PathBuf::from)
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
}

/// Dossier « Captures d'écran » de Windows, ou celui choisi dans les paramètres.
pub fn folder() -> PathBuf {
    let chosen = crate::settings::get().folder;
    if !chosen.as_os_str().is_empty() {
        return chosen;
    }
    known_folder(&FOLDERID_Screenshots)
        .or_else(|| known_folder(&FOLDERID_Pictures).map(|p| p.join("Screenshots")))
        .unwrap_or_else(|| home().join(r"Pictures\Screenshots"))
}

pub fn video_folder() -> PathBuf {
    let chosen = crate::settings::get().video_folder;
    if !chosen.as_os_str().is_empty() {
        return chosen;
    }
    known_folder(&FOLDERID_Videos).unwrap_or_else(|| home().join("Videos")).join("Enregistrements d’écran")
}

fn stamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}
pub fn image_name() -> String {
    format!("Capture d'écran {}", stamp())
}
pub fn video_name() -> String {
    format!("Enregistrement de l'écran {}", stamp())
}

pub fn save(png: &[u8]) -> std::io::Result<PathBuf> {
    save_in(&folder(), &image_name(), png)
}

/// Crée un nouveau fichier sans jamais écraser un fichier existant.
pub fn create_in(dir: &Path, stem: &str, ext: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    for n in 1.. {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        let path = dir.join(name);
        match std::fs::File::create_new(&path) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn save_in(dir: &Path, stem: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    let (mut f, path) = create_in(dir, stem, "png")?;
    f.write_all(png)?;
    Ok(path)
}

/// Fichiers de passage (partage, impression, Paint), vidés au démarrage suivant.
pub fn temp_dir() -> PathBuf {
    std::env::temp_dir().join("RustSnap")
}
pub fn temp_png(png: &[u8]) -> std::io::Result<PathBuf> {
    save_in(&temp_dir(), &image_name(), png)
}

const JPEG: GUID = GUID::from_u128(0x557cf401_1a04_11d3_9a73_0000f81ef32e);
const BMP: GUID = GUID::from_u128(0x557cf400_1a04_11d3_9a73_0000f81ef32e);
const GIF: GUID = GUID::from_u128(0x557cf402_1a04_11d3_9a73_0000f81ef32e);

/// Le format suit l'extension du fichier.
pub fn write_image(path: &Path, img: &Image) -> std::result::Result<(), String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let encoder = match ext.as_str() {
        "jpg" | "jpeg" => JPEG,
        "bmp" => BMP,
        "gif" => GIF,
        _ => {
            let png = encode_png(img).map_err(|e| e.to_string())?;
            return std::fs::write(path, png).map_err(|e| e.to_string());
        }
    };
    init();
    // 32 bits par pixel, sans transparence.
    const RGB32: i32 = 0x22009;
    unsafe {
        let mut bmp = std::ptr::null_mut();
        GdipCreateBitmapFromScan0(img.w, img.h, img.w * 4, RGB32, Some(img.px.as_ptr().cast()), &mut bmp);
        let res = GdipSaveImageToFile(bmp.cast(), &HSTRING::from(path.as_os_str()), &encoder, std::ptr::null());
        GdipDisposeImage(bmp.cast());
        if res.0 == 0 { Ok(()) } else { Err(format!("écriture refusée (code {})", res.0)) }
    }
}

/// Lit une image (PNG, JPEG, BMP, GIF, TIFF). Les zones transparentes deviennent blanches.
pub fn read_image(path: &Path) -> Option<Image> {
    init();
    unsafe {
        let mut bmp: *mut GpBitmap = std::ptr::null_mut();
        if GdipCreateBitmapFromFile(&HSTRING::from(path.as_os_str()), &mut bmp).0 != 0 {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        GdipGetImageWidth(bmp.cast(), &mut w);
        GdipGetImageHeight(bmp.cast(), &mut h);
        let img = Dib::new(w as i32, h as i32).ok().map(|mut d| {
            d.pixels_mut().fill(0xFFFFFF);
            let mut g = std::ptr::null_mut();
            GdipCreateFromHDC(d.dc, &mut g);
            GdipDrawImageRectI(g, bmp.cast(), 0, 0, w as i32, h as i32);
            GdipDeleteGraphics(g);
            d.to_image()
        });
        GdipDisposeImage(bmp.cast());
        img
    }
}

const IMAGES: PCWSTR = w!("PNG (*.png)\0*.png\0JPG (*.jpg)\0*.jpg;*.jpeg\0BMP (*.bmp)\0*.bmp\0GIF (*.gif)\0*.gif\0");
const VIDEO: PCWSTR = w!("MP4 (*.mp4)\0*.mp4\0");
const GIFS: PCWSTR = w!("GIF (*.gif)\0*.gif\0");
const OPENABLE: PCWSTR =
    w!("Images et vidéos\0*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.mp4\0Tous les fichiers\0*.*\0");

#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Image,
    Video,
    Gif,
    Open,
}

/// Boîte « Enregistrer sous » ou « Ouvrir ». `None` si l'utilisateur annule.
pub fn ask_path(owner: HWND, what: Ask) -> Option<PathBuf> {
    let (filter, ext, name, dir) = match what {
        Ask::Image => (IMAGES, w!("png"), image_name() + ".png", folder()),
        Ask::Video => (VIDEO, w!("mp4"), video_name() + ".mp4", video_folder()),
        Ask::Gif => (GIFS, w!("gif"), video_name() + ".gif", video_folder()),
        Ask::Open => (OPENABLE, PCWSTR::null(), String::new(), folder()),
    };
    let mut buf = [0u16; 2048];
    for (d, s) in buf.iter_mut().zip(name.encode_utf16()) {
        *d = s;
    }
    let _ = std::fs::create_dir_all(&dir);
    let dir = HSTRING::from(dir.as_os_str());
    let flags = OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
    let open = what == Ask::Open;
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter,
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: PCWSTR(dir.as_ptr()),
        lpstrDefExt: ext,
        Flags: flags | if open { OFN_FILEMUSTEXIST } else { OFN_OVERWRITEPROMPT },
        ..Default::default()
    };
    let ok = unsafe { if open { GetOpenFileNameW(&mut ofn) } else { GetSaveFileNameW(&mut ofn) } };
    if !ok.as_bool() {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

pub fn ask_folder(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast::<c_void>()));
        s.map(PathBuf::from)
    }
}

pub fn reveal(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    crate::system::shell(w!("open"), &dir.display().to_string(), "");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_aller_retour() {
        let img = Image { w: 2, h: 2, px: vec![0xFF0000, 0x00FF00, 0x0000FF, 0x123456] };
        let back = decode_png(&encode_png(&img).unwrap()).unwrap();
        assert_eq!((back.w, back.h, back.px), (2, 2, img.px));
    }

    #[test]
    fn dib_de_bas_en_haut() {
        let d = dib_bytes(&Image { w: 1, h: 2, px: vec![0x010203, 0x040506] });
        assert_eq!(d.len(), 48);
        assert_eq!(d[40..], [6, 5, 4, 255, 3, 2, 1, 255]);
    }

    #[test]
    fn formats_d_image() {
        let dir = std::env::temp_dir().join(format!("rustsnap-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = Image { w: 16, h: 9, px: vec![0x3366CC; 144] };
        for ext in ["png", "jpg", "bmp", "gif"] {
            let path = dir.join(format!("é.{ext}"));
            write_image(&path, &img).unwrap();
            let back = read_image(&path).unwrap();
            assert_eq!((back.w, back.h), (16, 9));
            let near = |s: u32| ((back.px[40] >> s & 255) as i32 - (0x3366CC >> s & 255)).abs() < 40;
            assert!(near(16) && near(8) && near(0), "{ext} {:06X}", back.px[40]);
        }
        assert!(read_image(&dir.join("absent.png")).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn html_du_presse_papiers() {
        let s = html_clip(&html_table(&[vec!["é<".into(), "2".into()]]));
        let at = |k: &str| s.split(k).nth(1).unwrap()[..10].parse::<usize>().unwrap();
        assert_eq!(&s[at("StartFragment:")..at("EndFragment:")], "<table><tr><td>é&lt;</td><td>2</td></tr></table>");
        assert!(s[..at("EndHTML:")].ends_with("</html>"));
    }

    #[test]
    fn pas_d_ecrasement() {
        let dir = std::env::temp_dir().join(format!("rustsnap-test-{}", std::process::id()));
        let a = save_in(&dir, "x", b"1").unwrap();
        let b = save_in(&dir, "x", b"2").unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(a).unwrap(), b"1");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
