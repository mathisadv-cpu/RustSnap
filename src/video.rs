//! Vidéos : informations, lecture, découpage et export GIF.

use crate::gfx::R;
use std::path::{Path, PathBuf};
use windows::Media::Editing::{MediaClip, MediaComposition, MediaTrimmingPreference};
use windows::Media::Transcoding::TranscodeFailureReason;
use windows::Storage::{CreationCollisionOption, StorageFile, StorageFolder};
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HSTRING, PCWSTR, Result, w};

type Res<T> = std::result::Result<T, String>;

fn err(e: windows::core::Error) -> String {
    e.message()
}
fn hs(p: &Path) -> HSTRING {
    HSTRING::from(p.as_os_str())
}

#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub w: i32,
    pub h: i32,
    pub ms: i64,
}

fn reader(path: &Path, rgb: bool) -> Result<IMFSourceReader> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let r = MFCreateSourceReaderFromURL(&hs(path), &attrs)?;
        if rgb {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            r.SetCurrentMediaType(FIRST_VIDEO, None, &t)?;
        }
        Ok(r)
    }
}
const FIRST_VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn frame_size(r: &IMFSourceReader) -> Result<(i32, i32)> {
    let size = unsafe { r.GetCurrentMediaType(FIRST_VIDEO)?.GetUINT64(&MF_MT_FRAME_SIZE)? };
    Ok(((size >> 32) as i32, size as i32))
}

pub fn info(path: &Path) -> Res<Info> {
    let path = path.to_path_buf();
    let work = move || -> Result<Info> {
        let r = reader(&path, false)?;
        let (w, h) = frame_size(&r)?;
        let d = unsafe { r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)? };
        Ok(Info { w, h, ms: ticks(&d) / 10_000 })
    };
    std::thread::spawn(work).join().map_err(|_| "erreur interne")?.map_err(err)
}

/// Garde la partie entre `a` et `b` (millisecondes) dans un nouveau fichier temporaire.
pub fn trim(path: &Path, a: i64, b: i64) -> Res<PathBuf> {
    let info = info(path)?;
    let (path, dir) = (path.to_path_buf(), crate::output::temp_dir());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let work = move || -> Result<(PathBuf, TranscodeFailureReason)> {
        let span = |ms: i64| windows::Foundation::TimeSpan { duration: ms.max(0) * 10_000 };
        let src = StorageFile::GetFileFromPathAsync(&hs(&path))?.join()?;
        let clip = MediaClip::CreateFromFileAsync(&src)?.join()?;
        clip.SetTrimTimeFromStart(span(a))?;
        clip.SetTrimTimeFromEnd(span(info.ms - b))?;
        let comp = MediaComposition::new()?;
        comp.Clips()?.Append(&clip)?;
        let folder = StorageFolder::GetFolderFromPathAsync(&hs(&dir))?.join()?;
        let name = HSTRING::from(crate::output::video_name() + ".mp4");
        let out = folder.CreateFileAsync(&name, CreationCollisionOption::GenerateUniqueName)?.join()?;
        let why = comp.RenderToFileWithTrimmingPreferenceAsync(&out, MediaTrimmingPreference::Precise)?.join()?;
        Ok((PathBuf::from(out.Path()?.to_os_string()), why))
    };
    let (out, why) = std::thread::spawn(work).join().map_err(|_| "erreur interne")?.map_err(err)?;
    if why == TranscodeFailureReason::None { Ok(out) } else { Err(format!("conversion refusée (code {})", why.0)) }
}

pub const GIF_MAX_MS: i64 = 30_000;

/// GIF à 10 images par seconde, limité à 30 secondes et 960 pixels de large.
pub fn to_gif(path: &Path, out: &Path) -> Res<()> {
    let r = reader(path, true).map_err(err)?;
    let (w, h) = frame_size(&r).map_err(err)?;
    let stride = unsafe { r.GetCurrentMediaType(FIRST_VIDEO).and_then(|t| t.GetUINT32(&MF_MT_DEFAULT_STRIDE)) };
    let stride = stride.map_or(w * 4, |s| s as i32);
    let k = (w + 959) / 960;
    let (gw, gh) = (w / k, h / k);
    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut enc = gif::Encoder::new(std::io::BufWriter::new(file), gw as u16, gh as u16, &[]).map_err(|e| e.to_string())?;
    enc.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
    let mut next = 0i64;
    loop {
        let (mut flags, mut at, mut sample) = (0u32, 0i64, None);
        unsafe { r.ReadSample(FIRST_VIDEO, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample)) }.map_err(err)?;
        let ms = at / 10_000;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || ms > GIF_MAX_MS {
            return Ok(());
        }
        let Some(sample) = sample.filter(|_| ms >= next) else { continue };
        next += 100;
        let mut px = Vec::with_capacity((gw * gh * 4) as usize);
        unsafe {
            let buf = sample.ConvertToContiguousBuffer().map_err(err)?;
            let (mut p, mut len) = (std::ptr::null_mut(), 0);
            buf.Lock(&mut p, None, Some(&mut len)).map_err(err)?;
            let data = std::slice::from_raw_parts(p, len as usize);
            for y in 0..gh {
                let row = if stride < 0 { h - 1 - y * k } else { y * k } as usize * stride.unsigned_abs() as usize;
                for x in 0..gw {
                    let i = row + (x * k * 4) as usize;
                    px.extend(data.get(i..i + 3).map_or([0, 0, 0, 255], |c| [c[2], c[1], c[0], 255]));
                }
            }
            let _ = buf.Unlock();
        }
        let mut frame = gif::Frame::from_rgba_speed(gw as u16, gh as u16, &mut px, 20);
        frame.delay = 10;
        enc.write_frame(&frame).map_err(|e| e.to_string())?;
    }
}

fn ticks(v: &PROPVARIANT) -> i64 {
    // La position est un VT_I8, la durée un VT_UI8.
    i64::try_from(v).or_else(|_| u64::try_from(v).map(|v| v as i64)).unwrap_or(0)
}

// ---- Lecture ----

const CLASS: PCWSTR = w!("RustSnapVideo");
const TICKS: GUID = GUID::zeroed(); // MFP_POSITIONTYPE_100NS

pub struct Player {
    pub path: PathBuf,
    pub info: Info,
    host: HWND,
    player: IMFPMediaPlayer,
    /// Bornes choisies pendant le découpage, en millisecondes.
    pub cut: Option<(i64, i64)>,
    pub unsaved: bool,
}

extern "system" fn video_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // La vidéo laisse passer la souris vers la fenêtre principale.
            WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
            WM_PAINT => {
                if let Ok(parent) = GetParent(hwnd) {
                    let _ = PostMessageW(Some(parent), WM_VIDEO_PAINT, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
pub const WM_VIDEO_PAINT: u32 = WM_APP + 20;

impl Player {
    pub fn open(parent: HWND, path: &Path) -> Res<Player> {
        let info = info(path)?;
        unsafe {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(video_proc),
                hInstance: crate::hinstance(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                    windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::BLACK_BRUSH).0,
                ),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let inst = Some(crate::hinstance());
            let style = WS_CHILD | WS_VISIBLE;
            let host = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!(""), style, 0, 0, 1, 1, Some(parent), None, inst, None)
                .map_err(err)?;
            let mut player = None;
            let made = MFPCreateMediaPlayer(&hs(path), false, MFP_OPTION_NONE, None, Some(host), Some(&mut player));
            match (made, player) {
                (Ok(()), Some(player)) => {
                    // Sans cela, la vidéo reste noire jusqu'à la première lecture.
                    let _ = player.Play().and_then(|_| player.Pause());
                    Ok(Player { path: path.to_path_buf(), info, host, player, cut: None, unsaved: false })
                }
                (r, _) => {
                    let _ = DestroyWindow(host);
                    Err(r.err().map_or("lecture impossible".into(), err))
                }
            }
        }
    }
    pub fn place(&self, r: R) {
        unsafe {
            let _ = SetWindowPos(self.host, None, r.x0, r.y0, r.w(), r.h(), SWP_NOZORDER | SWP_NOACTIVATE);
        }
        self.repaint();
    }
    pub fn show(&self, on: bool) {
        let _ = unsafe { ShowWindow(self.host, if on { SW_SHOWNA } else { SW_HIDE }) };
    }
    pub fn repaint(&self) {
        let _ = unsafe { self.player.UpdateVideo() };
    }
    pub fn playing(&self) -> bool {
        unsafe { self.player.GetState() }.is_ok_and(|s| s == MFP_MEDIAPLAYER_STATE_PLAYING)
    }
    pub fn toggle(&self) {
        unsafe {
            let _ = if self.playing() { self.player.Pause() } else { self.player.Play() };
        }
    }
    pub fn pause(&self) {
        if self.playing() {
            self.toggle();
        }
    }
    pub fn position(&self) -> i64 {
        unsafe { self.player.GetPosition(&TICKS) }.map_or(0, |v| ticks(&v) / 10_000).clamp(0, self.info.ms)
    }
    pub fn seek(&self, ms: i64) {
        let v = PROPVARIANT::from(ms.clamp(0, self.info.ms) * 10_000);
        let _ = unsafe { self.player.SetPosition(&TICKS, &v) };
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = self.player.Shutdown();
            let _ = DestroyWindow(self.host);
        }
    }
}
