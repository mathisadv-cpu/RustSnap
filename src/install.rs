//! Installation pour l'utilisateur courant (sans droits administrateur) et désinstallation.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const UNINSTALL: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustSnap");
const NAME: PCWSTR = w!("RustSnap");

fn env_dir(var: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default())
}
fn target_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join(r"Programs\RustSnap")
}
fn shortcut() -> PathBuf {
    env_dir("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\RustSnap.lnk")
}

pub fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|e| {
        e.parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(target_dir().as_os_str()))
    })
}

pub fn set_string(key: PCWSTR, name: PCWSTR, value: &str) {
    let v = HSTRING::from(value);
    // HSTRING est terminée par un zéro, à compter dans la taille.
    let size = (v.len() as u32 + 1) * 2;
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(v.as_ptr().cast()), size);
    }
}

pub fn read_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut len) = (0u32, 4u32);
    let data = Some((&raw mut v).cast());
    let res = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, data, Some(&mut len)) };
    (res == ERROR_SUCCESS).then_some(v)
}

pub fn read_binary(key: PCWSTR, name: PCWSTR) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 256];
    let mut len = buf.len() as u32;
    let data = Some(buf.as_mut_ptr().cast());
    let res = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_BINARY, None, data, Some(&mut len)) };
    buf.truncate(len as usize);
    (res == ERROR_SUCCESS).then_some(buf)
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn set_autostart(on: bool) {
    if !on {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
    } else if let Ok(exe) = std::env::current_exe() {
        set_string(RUN, NAME, &format!("\"{}\" --background", exe.display()));
    }
}

fn make_shortcut(exe: &HSTRING) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(exe)?;
        link.SetDescription(w!("Capture d'écran"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut().as_os_str()), true)
    }
}

/// Copie l'exécutable et crée raccourci, démarrage automatique et entrée de désinstallation.
pub fn install() -> io::Result<PathBuf> {
    let dir = target_dir();
    std::fs::create_dir_all(&dir)?;
    let exe = dir.join("RustSnap.exe");
    std::fs::write(&exe, std::fs::read(std::env::current_exe()?)?)?;
    let path = exe.display().to_string();
    make_shortcut(&HSTRING::from(&path)).map_err(|e| io::Error::other(e.message()))?;
    set_string(RUN, NAME, &format!("\"{path}\" --background"));
    set_string(UNINSTALL, w!("DisplayName"), "RustSnap");
    set_string(UNINSTALL, w!("DisplayIcon"), &path);
    set_string(UNINSTALL, w!("Publisher"), "mathisadv-cpu");
    set_string(UNINSTALL, w!("InstallLocation"), &dir.display().to_string());
    set_string(UNINSTALL, w!("UninstallString"), &format!("\"{path}\" --uninstall"));
    Ok(exe)
}

/// La version change à chaque mise à jour : on la réécrit au démarrage.
pub fn refresh_version() {
    set_string(UNINSTALL, w!("DisplayVersion"), crate::update::VERSION);
}

/// Retire tout sauf les captures. L'exécutable s'efface juste après la fermeture.
pub fn uninstall() {
    set_autostart(false);
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL) };
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, crate::system::TOAST_KEY) };
    let _ = std::fs::remove_file(shortcut());
    // Raccourci facultatif créé par l'installateur.
    if let Some(desktop) = crate::output::known_folder(&FOLDERID_Desktop) {
        let _ = std::fs::remove_file(desktop.join("RustSnap.lnk"));
    }
    let _ = std::fs::remove_dir_all(crate::output::temp_dir());
    for f in ["settings.json", "rustsnap.png"] {
        let _ = std::fs::remove_file(crate::settings::dir().join(f));
    }
    let _ = std::fs::remove_dir(crate::settings::dir());
    if is_installed() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let dir = target_dir();
        let dir = dir.display();
        let _ = Command::new("cmd")
            .raw_arg(format!(
                "/d /c \"ping -n 3 127.0.0.1 >nul & del /q \"{dir}\\RustSnap*.exe\" & rmdir \"{dir}\"\""
            ))
            .current_dir(std::env::temp_dir())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}
