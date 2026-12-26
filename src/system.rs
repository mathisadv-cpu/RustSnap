//! Notifications, partage, impression, Paint et recherche visuelle.

use crate::install::set_string;
use std::path::Path;
use std::sync::Mutex;
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFolder};
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Shell::{IDataTransferManagerInterop, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_collections::{IIterable, IVectorView};
use windows::core::{HSTRING, Interface, PCWSTR, Result, factory, h, w};

/// Identité sous laquelle Windows affiche nos notifications.
const APP_ID: &HSTRING = h!("RustSnap.App");
pub const TOAST_KEY: PCWSTR = w!(r"Software\Classes\AppUserModelId\RustSnap.App");

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn shell(verb: PCWSTR, file: &str, args: &str) -> bool {
    let (file, args) = (HSTRING::from(file), HSTRING::from(args));
    // Un code supérieur à 32 signale la réussite.
    unsafe { ShellExecuteW(None, verb, &file, &args, None, SW_SHOWNORMAL).0 as usize > 32 }
}

pub fn register_toasts() {
    set_string(TOAST_KEY, w!("DisplayName"), "RustSnap");
    let icon = crate::settings::dir().join("rustsnap.png");
    if std::fs::create_dir_all(crate::settings::dir()).and_then(|_| std::fs::write(&icon, include_bytes!("../assets/rustsnap.png"))).is_ok() {
        set_string(TOAST_KEY, w!("IconUri"), &icon.display().to_string());
    }
}

/// Notification Windows avec aperçu. `clicked` est appelé depuis un autre thread.
pub fn toast(title: &str, text: &str, image: Option<&Path>, action: Option<&str>, clicked: fn()) -> Result<()> {
    // La notification doit rester en mémoire pour que le clic nous parvienne.
    static LAST: Mutex<Option<ToastNotification>> = Mutex::new(None);
    let image = image.map(|p| {
        let uri = p.display().to_string().replace('\\', "/").replace('%', "%25").replace('#', "%23");
        format!("<image src=\"file:///{}\"/>", escape(&uri))
    });
    let actions = action.map(|a| {
        format!("<actions><action content=\"{}\" arguments=\"open\"/></actions>", escape(a))
    });
    let xml = format!(
        "<toast launch=\"open\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>{}</binding></visual>{}<audio silent=\"true\"/></toast>",
        escape(title),
        escape(text),
        image.unwrap_or_default(),
        actions.unwrap_or_default()
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.Activated(&TypedEventHandler::new(move |_, _| {
        clicked();
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(APP_ID)?.Show(&toast)?;
    *LAST.lock().unwrap() = Some(toast);
    Ok(())
}

/// Liste créée par Windows, utilisable depuis n'importe quel thread.
struct Items(IVectorView<IStorageItem>);
unsafe impl Send for Items {}
unsafe impl Sync for Items {}
impl Items {
    fn get(&self) -> &IVectorView<IStorageItem> {
        &self.0
    }
}

/// Volet de partage de Windows.
pub fn share(hwnd: HWND, path: &Path) -> Result<()> {
    // Une liste d'éléments toute faite : le contenu d'un dossier créé pour l'occasion.
    let dir = crate::output::temp_dir().join(format!("partage-{}", unsafe { GetTickCount64() }));
    let name = path.file_name().unwrap_or_default();
    let ready = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::hard_link(path, dir.join(name)).or_else(|_| std::fs::copy(path, dir.join(name)).map(|_| ())));
    ready.map_err(|e| windows::core::Error::new(E_FAIL, e.to_string()))?;
    let dir = HSTRING::from(dir.as_os_str());
    // Hors du thread de l'interface, qui ne peut pas attendre une opération WinRT.
    let items = std::thread::spawn(move || {
        let folder = StorageFolder::GetFolderFromPathAsync(&dir)?.join()?;
        folder.GetItemsAsync(0, 10)?.join().map(Items)
    });
    let items = items.join().map_err(|_| windows::core::Error::from(E_FAIL))??;
    let title = HSTRING::from(name);
    unsafe {
        let interop: IDataTransferManagerInterop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let manager: DataTransferManager = interop.GetForWindow(hwnd)?;
        // Un nouvel abonnement à chaque partage : on retire le précédent.
        static TOKEN: Mutex<Option<(isize, i64)>> = Mutex::new(None);
        let mut token = TOKEN.lock().unwrap();
        if let Some((h, t)) = token.take()
            && h == hwnd.0 as isize
        {
            let _ = manager.RemoveDataRequested(t);
        }
        let id = manager.DataRequested(&TypedEventHandler::new(
            move |_, args: windows::core::Ref<DataRequestedEventArgs>| {
                let data = args.ok()?.Request()?.Data()?;
                data.Properties()?.SetTitle(&title)?;
                data.SetStorageItemsReadOnly(&items.get().cast::<IIterable<IStorageItem>>()?)
            },
        ))?;
        *token = Some((hwnd.0 as isize, id));
        interop.ShowShareUIForWindow(hwnd)
    }
}

pub fn print(path: &Path) -> bool {
    shell(w!("print"), &path.display().to_string(), "")
}

pub fn paint(path: &Path) -> bool {
    shell(PCWSTR::null(), "mspaint.exe", &format!("\"{}\"", path.display()))
}

/// Page locale qui transmet l'image à Bing dès son ouverture.
fn search_page(png: &[u8]) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Recherche visuelle</title>\
         <p style=\"font:16px Segoe UI\">Envoi de l'image à Bing…</p>\
         <form method=\"post\" enctype=\"multipart/form-data\" \
         action=\"https://www.bing.com/images/search?view=detailv2&amp;iss=sbiupload&amp;FORM=SBIHMP&amp;sbisrc=ImgPicker\">\
         <input type=\"hidden\" name=\"imageBin\" value=\"{}\"></form><script>document.forms[0].submit()</script>",
        base64(png)
    )
}

pub fn visual_search(png: &[u8]) -> std::io::Result<()> {
    let dir = crate::output::temp_dir();
    std::fs::create_dir_all(&dir)?;
    let page = dir.join("recherche.html");
    std::fs::write(&page, search_page(png))?;
    shell(w!("open"), &page.display().to_string(), "");
    Ok(())
}

fn base64(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { SET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_et_page_de_recherche() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
        assert!(search_page(b"Man").contains("value=\"TWFu\""));
    }
}
