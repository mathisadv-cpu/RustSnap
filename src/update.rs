//! Mises à jour depuis les releases GitHub : vérification, téléchargement, remplacement.

use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/mathisadv-cpu/RustSnap/releases/latest";
const DOWNLOADS: &str = "https://github.com/mathisadv-cpu/RustSnap/releases/download/";
const ASSET: &str = "RustSnap.exe";
const MAX_SIZE: usize = 64 << 20;

type Res<T> = Result<T, String>;

pub enum Event {
    UpToDate,
    Failed(String),
    /// Nouvelle version téléchargée et vérifiée, prête à être mise en place.
    Ready { version: String, file: PathBuf },
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Lance la vérification en arrière-plan. `done` est appelé depuis un autre thread.
pub fn check(done: impl FnOnce(Event) + Send + 'static) {
    if RUNNING.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let event = match run() {
            Ok(Some((version, file))) => Event::Ready { version, file },
            Ok(None) => Event::UpToDate,
            Err(e) => Event::Failed(e),
        };
        RUNNING.store(false, SeqCst);
        done(event);
    });
}

struct Release {
    version: String,
    url: String,
    sha256: String,
}

fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let v = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(v)
}

/// Renvoie la release si elle est plus récente que `current`.
fn parse_release(json: &[u8], current: &str) -> Res<Option<Release>> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().ok_or("réponse GitHub inattendue")?;
    let latest = parse_version(tag).ok_or("numéro de version illisible")?;
    if Some(latest) <= parse_version(current) {
        return Ok(None);
    }
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"] == ASSET))
        .ok_or("la release ne contient pas RustSnap.exe")?;
    let url = asset["browser_download_url"].as_str().unwrap_or_default();
    if !url.starts_with(DOWNLOADS) {
        return Err("adresse de téléchargement inattendue".into());
    }
    let sha = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).ok_or("empreinte SHA-256 absente")?;
    Ok(Some(Release {
        version: tag.trim_start_matches('v').into(),
        url: url.into(),
        sha256: sha.to_ascii_lowercase(),
    }))
}

fn run() -> Res<Option<(String, PathBuf)>> {
    let Some(release) = parse_release(&http_get(LATEST)?, VERSION)? else { return Ok(None) };
    let data = http_get(&release.url)?;
    let hash: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    if hash != release.sha256 || !data.starts_with(b"MZ") {
        return Err("le fichier téléchargé est corrompu".into());
    }
    let file = exe()?.with_extension("new.exe");
    std::fs::write(&file, data).map_err(|e| format!("écriture impossible : {e}"))?;
    Ok(Some((release.version, file)))
}

fn exe() -> Res<PathBuf> {
    std::env::current_exe().map_err(|e| e.to_string())
}

/// Remplace l'exécutable. Windows interdit d'écraser un .exe en cours d'exécution, mais
/// autorise à le renommer. En cas d'échec, l'ancienne version est remise en place.
pub fn install(new: &Path, arg: &str) -> Res<()> {
    let exe = exe()?;
    swap(&exe, new)?;
    let started = std::process::Command::new(&exe).arg(arg).spawn();
    if let Err(e) = started {
        let _ = std::fs::rename(&exe, new);
        let _ = std::fs::rename(old_path(&exe), &exe);
        return Err(format!("la nouvelle version ne démarre pas : {e}"));
    }
    Ok(())
}

fn old_path(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

fn swap(exe: &Path, new: &Path) -> Res<()> {
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e.to_string());
    }
    Ok(())
}

/// Supprime les restes d'une mise à jour précédente.
pub fn clean() {
    if let Ok(exe) = exe() {
        let _ = std::fs::remove_file(old_path(&exe));
        let _ = std::fs::remove_file(exe.with_extension("new.exe"));
    }
}

// ---- HTTPS via WinHTTP (certificats et proxy de Windows) ----

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Res<Handle> {
        if h.is_null() { Err(net(windows::core::Error::from_thread())) } else { Ok(Handle(h)) }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn net(e: windows::core::Error) -> String {
    format!("connexion à GitHub impossible (0x{:08X})", e.code().0)
}

fn http_get(url: &str) -> Res<Vec<u8>> {
    let rest = url.strip_prefix("https://").ok_or("HTTPS obligatoire")?;
    let (host, path) = rest.split_once('/').ok_or("adresse invalide")?;
    let none = PCWSTR::null();
    unsafe {
        let session =
            Handle::new(WinHttpOpen(w!("RustSnap"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000).map_err(net)?;
        let conn = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let path = HSTRING::from(format!("/{path}"));
        let req = Handle::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            &path,
            none,
            none,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).map_err(net)?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(net)?;
        let (mut status, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            none,
            Some((&raw mut status).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(net)?;
        if status != 200 {
            return Err(format!("GitHub a répondu {status}"));
        }
        let (mut out, mut buf) = (vec![], vec![0u8; 64 << 10]);
        loop {
            let mut n = 0;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).map_err(net)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n as usize]);
            if out.len() > MAX_SIZE {
                return Err("fichier trop volumineux".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str, url: &str, digest: &str) -> Vec<u8> {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"RustSnap.exe","browser_download_url":"{url}","digest":{digest}}}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn comparaison_des_versions() {
        let url = format!("{DOWNLOADS}v1.10.0/RustSnap.exe");
        let new = |cur| parse_release(&json("v1.10.0", &url, r#""sha256:AB""#), cur).unwrap();
        assert_eq!(new("1.9.9").unwrap().version, "1.10.0");
        assert!(new("1.10.0").is_none());
        assert!(new("2.0.0").is_none());
    }

    #[test]
    fn release_douteuse_refusee() {
        let url = format!("{DOWNLOADS}v9.0.0/RustSnap.exe");
        assert!(parse_release(&json("v9.0.0", "https://exemple.fr/RustSnap.exe", r#""sha256:AB""#), "1.0.0").is_err());
        assert!(parse_release(&json("v9.0.0", &url, "null"), "1.0.0").is_err());
        assert!(parse_release(&json("nightly", &url, r#""sha256:AB""#), "1.0.0").is_err());
        assert!(parse_release(b"<html>", "1.0.0").is_err());
    }

    #[test]
    fn echange_et_retour_arriere() {
        let dir = std::env::temp_dir().join(format!("rustsnap-swap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, new) = (dir.join("a.exe"), dir.join("a.new.exe"));
        std::fs::write(&exe, "v1").unwrap();
        assert!(swap(&exe, &new).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"v1");
        std::fs::write(&new, "v2").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"v2");
        assert_eq!(std::fs::read(dir.join("a.old.exe")).unwrap(), b"v1");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
