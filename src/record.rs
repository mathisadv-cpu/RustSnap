//! Enregistrement d'écran : images GDI et son WASAPI vers un MP4 (H.264 / AAC) par Media Foundation.

use crate::gfx::{Dib, Font, Gfx, R};
use crate::overlay::Monitor;
use crate::ui::{Bar, Icon, Theme, glyph};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HSTRING, PCWSTR, Result, w};

const RATE: u32 = 48_000;
const FPS: u32 = 30;
/// Retard laissé au son pour arriver avant d'être écrit.
const AUDIO_LAG: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Control {
    pub stop: AtomicBool,
    pub paused: AtomicBool,
    pub mic: AtomicBool,
    pub system: AtomicBool,
    pub elapsed_ms: AtomicU64,
    /// Le codeur est prêt, l'enregistrement tourne.
    pub ready: AtomicBool,
}

/// Micros disponibles : identifiant et nom.
pub fn microphones() -> Vec<(String, String)> {
    let list = || -> Result<Vec<(String, String)>> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let all = e.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            let mut out = vec![];
            for i in 0..all.GetCount()? {
                let d = all.Item(i)?;
                let id = d.GetId()?;
                let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                out.push((id.to_string().unwrap_or_default(), name));
                CoTaskMemFree(Some(id.0.cast()));
            }
            Ok(out)
        }
    };
    list().unwrap_or_default()
}

fn pcm() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

/// Son du système (rebouclage) ou micro, converti en 48 kHz stéréo par Windows.
struct Source {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    queue: VecDeque<[i16; 2]>,
}

impl Source {
    fn open(system: bool, device: &str) -> Result<Source> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let chosen = if system || device.is_empty() { None } else { e.GetDevice(&HSTRING::from(device)).ok() };
            let d = match chosen {
                Some(d) => d,
                None => e.GetDefaultAudioEndpoint(if system { eRender } else { eCapture }, eConsole)?,
            };
            let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
            let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if system {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 5_000_000, 0, &pcm(), None)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Source { client, capture, queue: VecDeque::new() })
        }
    }
    fn pump(&mut self) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut n, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    self.queue.extend((0..n).map(|_| [0, 0]));
                } else {
                    self.queue.extend(std::slice::from_raw_parts(data.cast::<[i16; 2]>(), n as usize));
                }
                self.capture.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// Ouvre, vide ou ferme une source selon l'état du bouton.
fn feed(slot: &mut Option<Source>, wanted: bool, system: bool, device: &str, retry: &mut Instant) {
    if !wanted {
        *slot = None;
        return;
    }
    if slot.is_none() && Instant::now() >= *retry {
        *slot = Source::open(system, device).ok();
        *retry = Instant::now() + Duration::from_secs(2);
    }
    // Périphérique débranché : on retentera avec le nouveau périphérique par défaut.
    if slot.as_mut().is_some_and(|s| s.pump().is_err()) {
        *slot = None;
    }
}

fn mix(sources: [&mut Option<Source>; 2], n: usize) -> Vec<u8> {
    let mut sum = vec![[0i32; 2]; n];
    for s in sources.into_iter().flatten() {
        for (d, v) in sum.iter_mut().zip(s.queue.drain(..n.min(s.queue.len())).collect::<Vec<_>>()) {
            d[0] += v[0] as i32;
            d[1] += v[1] as i32;
        }
        // Le son ne doit pas prendre de retard sur l'image.
        let max = RATE as usize / 5;
        if s.queue.len() > max {
            s.queue.drain(..s.queue.len() - max / 2);
        }
    }
    sum.iter().flatten().flat_map(|v| (*v).clamp(-32768, 32767).to_le_bytes()[..2].to_vec()).collect()
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

fn media_type(major: &GUID, sub: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        Ok(t)
    }
}

fn sample(data: &[u8], at: i64, len: i64) -> Result<IMFSample> {
    unsafe {
        let buf = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut p = std::ptr::null_mut();
        buf.Lock(&mut p, None, None)?;
        p.copy_from_nonoverlapping(data.as_ptr(), data.len());
        buf.Unlock()?;
        buf.SetCurrentLength(data.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&buf)?;
        s.SetSampleTime(at)?;
        s.SetSampleDuration(len)?;
        Ok(s)
    }
}

struct Writer {
    sink: IMFSinkWriter,
    video: u32,
    audio: u32,
}

impl Writer {
    fn new(path: &Path, w: u32, h: u32, hardware: bool) -> Result<Writer> {
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.unwrap();
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware as u32)?;
            let sink = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs)?;

            let out = media_type(&MFMediaType_Video, &MFVideoFormat_H264)?;
            // Texte net à l'écran : débit généreux, borné pour les très grands écrans.
            let rate = (w * h / 8 * FPS / 2).clamp(1_500_000, 20_000_000);
            out.SetUINT32(&MF_MT_AVG_BITRATE, rate)?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
            out.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            let video = sink.AddStream(&out)?;
            let inp = media_type(&MFMediaType_Video, &MFVideoFormat_RGB32)?;
            inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            inp.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)?;
            inp.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
            inp.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
            inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            sink.SetInputMediaType(video, &inp, None)?;

            let out = media_type(&MFMediaType_Audio, &MFAudioFormat_AAC)?;
            out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            let audio = sink.AddStream(&out)?;
            let inp = media_type(&MFMediaType_Audio, &MFAudioFormat_PCM)?;
            inp.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            inp.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            inp.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            inp.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            inp.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
            sink.SetInputMediaType(audio, &inp, None)?;
            sink.BeginWriting()?;
            Ok(Writer { sink, video, audio })
        }
    }
}

/// Charge le codeur à l'avance : son premier démarrage prend plus d'une demi-seconde.
pub fn warm_up() {
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let dir = crate::output::temp_dir();
        let path = dir.join("codeur.mp4");
        if MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() && std::fs::create_dir_all(dir).is_ok() {
            // MFShutdown n'est pas appelé : le codeur doit rester chargé.
            drop(Writer::new(&path, 640, 360, true));
            let _ = std::fs::remove_file(path);
        }
    });
}

/// Ajoute le curseur, que la copie de l'écran ne contient pas.
fn draw_cursor(dc: HDC, area: R) {
    unsafe {
        let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut c).is_err() || c.flags != CURSOR_SHOWING {
            return;
        }
        let mut i = ICONINFO::default();
        if GetIconInfo(c.hCursor.into(), &mut i).is_ok() {
            let (x, y) = (c.ptScreenPos.x - area.x0 - i.xHotspot as i32, c.ptScreenPos.y - area.y0 - i.yHotspot as i32);
            let _ = DrawIconEx(dc, x, y, c.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
            let _ = DeleteObject(i.hbmMask.into());
            let _ = DeleteObject(i.hbmColor.into());
        }
    }
}

/// Filme `area` jusqu'à l'arrêt. Bloquant : à lancer dans son propre thread.
pub fn record(area: R, path: &Path, mic_device: &str, ctl: &Control) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    }
    // H.264 demande des dimensions paires.
    let area = R::xywh(area.x0, area.y0, (area.w() & !1).max(64), (area.h() & !1).max(64));
    let (w, h) = (area.w() as u32, area.h() as u32);
    // Certaines cartes refusent les petites tailles : le codeur logiciel les accepte.
    let out = Writer::new(path, w, h, true).or_else(|_| Writer::new(path, w, h, false))?;
    let frame = Dib::new(area.w(), area.h())?;
    ctl.ready.store(true, SeqCst);
    let step = Duration::from_secs(1) / FPS;
    let tick = |d: Duration| (d.as_nanos() / 100) as i64;
    let (mut system, mut mic) = (None, None);
    let (mut retry_system, mut retry_mic) = (Instant::now(), Instant::now());
    let mut start = Instant::now();
    let mut next = Duration::ZERO;
    let mut heard = 0u64;
    loop {
        let stop = ctl.stop.load(SeqCst);
        feed(&mut system, ctl.system.load(SeqCst), true, "", &mut retry_system);
        feed(&mut mic, ctl.mic.load(SeqCst), false, mic_device, &mut retry_mic);
        if ctl.paused.load(SeqCst) && !stop {
            // Le temps en pause ne compte pas, le son capté non plus.
            let t = Instant::now();
            std::thread::sleep(Duration::from_millis(15));
            for s in [&mut system, &mut mic].into_iter().flatten() {
                s.queue.clear();
            }
            start += t.elapsed();
            continue;
        }
        let now = start.elapsed();
        ctl.elapsed_ms.store(now.as_millis() as u64, SeqCst);
        if now >= next || stop {
            unsafe {
                let screen = GetDC(None);
                let _ = BitBlt(frame.dc, 0, 0, frame.w, frame.h, Some(screen), area.x0, area.y0, SRCCOPY | CAPTUREBLT);
                ReleaseDC(None, screen);
                draw_cursor(frame.dc, area);
                let px = frame.pixels();
                let bytes = std::slice::from_raw_parts(px.as_ptr().cast::<u8>(), px.len() * 4);
                out.sink.WriteSample(out.video, &sample(bytes, tick(now), tick(step))?)?;
            }
            next = (next + step).max(now.saturating_sub(step));
        }
        let until = if stop { now } else { now.saturating_sub(AUDIO_LAG) };
        let due = (until.as_micros() as u64 * RATE as u64 / 1_000_000).saturating_sub(heard);
        if due >= RATE as u64 / 50 || stop && due > 0 {
            let data = mix([&mut system, &mut mic], due as usize);
            let at = |n: u64| (n * 10_000_000 / RATE as u64) as i64;
            unsafe { out.sink.WriteSample(out.audio, &sample(&data, at(heard), at(due))?)? };
            heard += due;
        }
        if stop {
            break;
        }
        std::thread::sleep(next.saturating_sub(start.elapsed()).min(Duration::from_millis(10)));
    }
    unsafe {
        out.sink.Finalize()?;
        drop(out);
        let _ = MFShutdown();
    }
    Ok(())
}

// ---- Barre d'enregistrement ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cmd {
    Pause,
    Stop,
    Mic,
    System,
    Cancel,
}

pub struct Sound {
    pub mic: bool,
    pub system: bool,
    /// Vide : micro par défaut.
    pub device: String,
}

/// `None` : enregistrement abandonné.
pub type Done = fn(std::result::Result<Option<PathBuf>, String>);

struct Host {
    ctl: Arc<Control>,
    path: PathBuf,
    cancel: bool,
    done: Done,
    frame: HWND,
    back: Dib,
    s: f32,
    hover: Option<Cmd>,
}

const BAR: PCWSTR = w!("RustSnapRecorder");
const FRAME: PCWSTR = w!("RustSnapRecordFrame");
const WM_DONE: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn layout(ctl: &Control, s: f32) -> Bar<Cmd> {
    let mut b = Bar::new(8.0 * s, 8.0 * s, s);
    let paused = ctl.paused.load(SeqCst);
    if paused {
        b.icon(Cmd::Pause, Icon::Record, "Reprendre l'enregistrement");
    } else {
        b.icon(Cmd::Pause, glyph::PAUSE, "Suspendre l'enregistrement");
    }
    b.icon(Cmd::Stop, glyph::STOP, "Arrêter l'enregistrement");
    b.gap(64.0);
    let mic = ctl.mic.load(SeqCst);
    b.icon(Cmd::Mic, if mic { glyph::MIC } else { glyph::MIC_OFF }, if mic { "Désactiver le micro" } else { "Activer le micro" });
    let sys = ctl.system.load(SeqCst);
    let tip = if sys { "Désactiver l'audio système" } else { "Activer l'audio système" };
    b.icon(Cmd::System, Icon::SystemAudio(sys), tip);
    b.sep();
    b.icon(Cmd::Cancel, glyph::TRASH, "Annuler l'enregistrement");
    b
}

fn draw(host: &Host) -> &Dib {
    let (d, s, t) = (&host.back, host.s, Theme::current());
    let g = Gfx::new(d.dc);
    g.fill(d.bounds(), if t.dark { t.bar } else { t.popup });
    layout(&host.ctl, s).draw(&g, &t, host.hover);
    let time = clock(host.ctl.elapsed_ms.load(SeqCst));
    g.text_centered(&time, 117.0 * s, 24.0 * s, Font::Ui, 14.0 * s, t.ink);
    g.flush();
    drop(g);
    d
}

/// Arrête l'enregistrement en cours, s'il y en a un.
pub fn stop_current() -> bool {
    match unsafe { FindWindowW(BAR, None) } {
        Ok(h) => unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok(),
        Err(_) => false,
    }
}

/// Lance l'enregistrement et affiche sa barre en haut de l'écran `monitor`.
pub fn start(area: R, screen: &Monitor, path: PathBuf, sound: Sound, done: Done) -> Result<()> {
    let (monitor, s) = (screen.rect, screen.scale);
    let Sound { mic, system, device } = sound;
    unsafe {
        for (name, proc) in [(BAR, bar_proc as _), (FRAME, frame_proc as _)] {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: crate::hinstance(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassExW(&class);
        }
        let top = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let inst = Some(crate::hinstance());
        // Cadre autour de la zone filmée : une fenêtre trouée, traversée par la souris.
        let r = area.inflate(3);
        let ghost = top | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let frame = CreateWindowExW(ghost, FRAME, w!("RustSnap"), WS_POPUP, r.x0, r.y0, r.w(), r.h(), None, None, inst, None)?;
        let ring = CreateRectRgn(0, 0, r.w(), r.h());
        let hole = CreateRectRgn(3, 3, r.w() - 3, r.h() - 3);
        CombineRgn(Some(ring), Some(ring), Some(hole), RGN_DIFF);
        let _ = DeleteObject(hole.into());
        SetWindowRgn(frame, Some(ring), false);
        let _ = SetLayeredWindowAttributes(frame, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetWindowDisplayAffinity(frame, WDA_EXCLUDEFROMCAPTURE);
        let _ = ShowWindow(frame, SW_SHOWNOACTIVATE);

        let ctl = Arc::new(Control { mic: mic.into(), system: system.into(), ..Default::default() });
        let bar = layout(&ctl, s);
        let (w, h) = (bar.x as i32, (48.0 * s) as i32);
        let (x, y) = ((monitor.x0 + monitor.x1 - w) / 2, monitor.y0 + (12.0 * s) as i32);
        let hwnd = CreateWindowExW(top, BAR, w!("RustSnap"), WS_POPUP, x, y, w, h, None, None, inst, None)?;
        crate::editor::round_corners(hwnd);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let host = Host { ctl: ctl.clone(), path: path.clone(), cancel: false, done, frame, back: Dib::new(w, h)?, s, hover: None };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(host)) as isize);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 200, None);
        let to = hwnd.0 as isize;
        std::thread::spawn(move || {
            let res = record(area, &path, &device, &ctl).map_err(|e| e.message());
            let res = Box::into_raw(Box::new(res)) as isize;
            let _ = PostMessageW(Some(HWND(to as *mut _)), WM_DONE, WPARAM(0), LPARAM(res));
        });
    }
    Ok(())
}

extern "system" fn frame_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        unsafe {
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            FillRect(HDC(wp.0 as *mut _), &r, HBRUSH(GetStockObject(WHITE_BRUSH).0));
        }
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

extern "system" fn bar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Host };
    let Some(host) = (unsafe { ptr.as_mut() }) else { return unsafe { DefWindowProcW(hwnd, msg, wp, lp) } };
    let redraw = || {
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    };
    match msg {
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let d = draw(host);
            let _ = BitBlt(dc, 0, 0, d.w, d.h, Some(d.dc), 0, 0, SRCCOPY);
            let _ = EndPaint(hwnd, &ps);
        },
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => redraw(),
        WM_MOUSEMOVE => {
            host.hover = layout(&host.ctl, host.s).hit(p);
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            redraw();
        }
        WM_MOUSELEAVE => {
            host.hover = None;
            redraw();
        }
        WM_LBUTTONUP => {
            match layout(&host.ctl, host.s).hit(p) {
                Some(Cmd::Pause) => _ = host.ctl.paused.fetch_xor(true, SeqCst),
                Some(Cmd::Mic) => _ = host.ctl.mic.fetch_xor(true, SeqCst),
                Some(Cmd::System) => _ = host.ctl.system.fetch_xor(true, SeqCst),
                Some(Cmd::Stop) => host.ctl.stop.store(true, SeqCst),
                Some(Cmd::Cancel) => {
                    host.cancel = true;
                    host.ctl.stop.store(true, SeqCst);
                }
                None => {}
            }
            redraw();
        }
        WM_CLOSE => host.ctl.stop.store(true, SeqCst),
        WM_DONE => unsafe {
            let res = *Box::from_raw(lp.0 as *mut std::result::Result<(), String>);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let host = Box::from_raw(ptr);
            let _ = DestroyWindow(host.frame);
            let _ = DestroyWindow(hwnd);
            if host.cancel || res.is_err() {
                let _ = std::fs::remove_file(&host.path);
            }
            (host.done)(if host.cancel { Ok(None) } else { res.map(|_| Some(host.path.clone())) });
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::dump;

    #[test]
    fn horloge_et_barre() {
        assert_eq!(clock(3_725_900), "01:02:05");
        let ctl = Control::default();
        let b = layout(&ctl, 1.0);
        // Mêmes positions que dans l'original : 8, 48, puis 152, 184… et une largeur de 266.
        assert_eq!(b.btns[1].r.x0, 48);
        assert_eq!(b.find(Cmd::Mic).unwrap().r.x0, 152);
        let host = Host {
            ctl: Arc::new(ctl),
            path: PathBuf::new(),
            cancel: false,
            done: |_| {},
            frame: HWND::default(),
            back: Dib::new(b.x as i32, 48).unwrap(),
            s: 1.0,
            hover: None,
        };
        dump("r-barre.png", &draw(&host).to_image());
    }

    /// Filme réellement le coin de l'écran, puis relit, découpe et convertit la vidéo.
    /// À lancer à la main : `cargo test video_reelle -- --ignored`.
    #[test]
    #[ignore]
    fn video_reelle() {
        let dir = std::env::temp_dir().join(format!("rustsnap-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("essai.mp4");
        let ctl = Arc::new(Control { system: true.into(), ..Default::default() });
        let (c, p) = (ctl.clone(), path.clone());
        let t = std::thread::spawn(move || record(R::new(0, 0, 641, 361), &p, "", &c));
        let t0 = Instant::now();
        while !ctl.ready.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("préparation : {:?}", t0.elapsed());
        std::thread::sleep(Duration::from_millis(2000));
        ctl.paused.store(true, SeqCst);
        std::thread::sleep(Duration::from_millis(1000));
        ctl.paused.store(false, SeqCst);
        std::thread::sleep(Duration::from_millis(1000));
        ctl.stop.store(true, SeqCst);
        t.join().unwrap().unwrap();
        let info = crate::video::info(&path).unwrap();
        println!("{info:?} {} octets", std::fs::metadata(&path).unwrap().len());
        assert_eq!((info.w, info.h), (640, 360));
        assert!((2_700..3_600).contains(&info.ms), "{}", info.ms);
        let cut = crate::video::trim(&path, 500, 1500).unwrap();
        let after = crate::video::info(&cut).unwrap();
        println!("{after:?}");
        assert_eq!((after.w, after.h), (640, 360));
        assert!((900..1_200).contains(&after.ms), "{}", after.ms);
        let gif = dir.join("essai.gif");
        crate::video::to_gif(&path, &gif).unwrap();
        let img = crate::output::read_image(&gif).unwrap();
        assert_eq!((img.w, img.h), (640, 360));
        dump("v-gif.png", &img);
        dump("v-ecran.png", &crate::capture::grab(R::new(0, 0, 640, 360)).unwrap().to_image());
        std::fs::remove_dir_all(dir).unwrap();
        let _ = std::fs::remove_file(cut);
    }
}
