//! PNG, presse-papiers et fichiers.

use crate::gfx::Image;
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_DIB;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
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

pub fn copy(owner: HWND, img: &Image, png: &[u8]) -> Result<()> {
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
        let res = EmptyClipboard()
            .and_then(|_| put(RegisterClipboardFormatW(w!("PNG")), png))
            .and_then(|_| put(CF_DIB.0 as u32, &dib_bytes(img)));
        let _ = CloseClipboard();
        res
    }
}

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(PathBuf::from)
    }
}

pub fn folder() -> PathBuf {
    let base = known_folder(&FOLDERID_Pictures).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Pictures")
    });
    base.join("RustSnap")
}

fn stem() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "Capture {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// Enregistre dans Images\RustSnap sans jamais écraser un fichier existant.
pub fn save(png: &[u8]) -> std::io::Result<PathBuf> {
    save_in(&folder(), &stem(), png)
}

fn save_in(dir: &Path, stem: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 1.. {
        let name = if n == 1 { format!("{stem}.png") } else { format!("{stem} ({n}).png") };
        let path = dir.join(name);
        match std::fs::File::create_new(&path) {
            Ok(mut f) => {
                f.write_all(png)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Boîte « Enregistrer sous ». `None` si l'utilisateur annule.
pub fn ask_path(owner: HWND) -> Option<PathBuf> {
    let mut buf = [0u16; 2048];
    for (d, s) in buf.iter_mut().zip(format!("{}.png", stem()).encode_utf16()) {
        *d = s;
    }
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    let dir = HSTRING::from(dir.as_os_str());
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("Image PNG\0*.png\0"),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: PCWSTR(dir.as_ptr()),
        lpstrDefExt: w!("png"),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Ouvre l'explorateur avec le fichier sélectionné, ou le dossier des captures.
pub fn reveal(file: Option<&Path>) {
    unsafe {
        if let Some(f) = file.filter(|f| f.exists()) {
            let pidl = ILCreateFromPathW(&HSTRING::from(f.as_os_str()));
            if !pidl.is_null() {
                let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
                ILFree(Some(pidl));
                return;
            }
        }
        let dir = folder();
        let _ = std::fs::create_dir_all(&dir);
        ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_aller_retour() {
        let img = Image { w: 2, h: 2, px: vec![0xFF0000, 0x00FF00, 0x0000FF, 0x123456] };
        let data = encode_png(&img).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(data)).read_info().unwrap();
        let mut buf = vec![0; 12];
        r.next_frame(&mut buf).unwrap();
        assert_eq!(buf, [255, 0, 0, 0, 255, 0, 0, 0, 255, 0x12, 0x34, 0x56]);
    }

    #[test]
    fn dib_de_bas_en_haut() {
        let d = dib_bytes(&Image { w: 1, h: 2, px: vec![0x010203, 0x040506] });
        assert_eq!(d.len(), 48);
        assert_eq!(d[40..], [6, 5, 4, 255, 3, 2, 1, 255]);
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
