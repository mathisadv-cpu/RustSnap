//! Raccourcis clavier modifiables : combinaisons, noms affichés et règles de choix.

use crate::{Mode, settings};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Combinaison : touche virtuelle dans l'octet bas, modificateurs au-dessus. 0 : aucun raccourci.
pub type Combo = u32;
pub const CTRL: u32 = 1 << 8;
pub const ALT: u32 = 1 << 9;
pub const SHIFT: u32 = 1 << 10;
pub const WIN: u32 = 1 << 11;

const PRINT: u32 = VK_SNAPSHOT.0 as u32;
const fn letter(c: u8) -> Combo {
    WIN | SHIFT | c as u32
}

pub const COUNT: usize = 8;
/// Ordre conservé dans le fichier de réglages : n'ajouter qu'à la fin.
pub const ACTIONS: [(Mode, &str, Combo); COUNT] = [
    (Mode::Region, "Nouvelle capture", PRINT),
    (Mode::Region, "Nouvelle capture (second raccourci)", letter(b'S')),
    (Mode::Screen, "Capturer tout l'écran", CTRL | PRINT),
    (Mode::Window, "Capturer la fenêtre active", ALT | PRINT),
    (Mode::Record, "Enregistrer l'écran", letter(b'R')),
    (Mode::Text, "Extracteur de texte", letter(b'T')),
    (Mode::Image, "Détecteur d'image", letter(b'I')),
    (Mode::Color, "Sélecteur de couleur", 0),
];

/// Raccourcis en vigueur ; une entrée absente du fichier prend sa valeur d'origine.
pub fn all(saved: &[Combo]) -> [Combo; COUNT] {
    std::array::from_fn(|i| saved.get(i).copied().unwrap_or(ACTIONS[i].2))
}

pub fn set(slot: usize, c: Combo) {
    settings::change(|s| {
        let mut keys = all(&s.keys);
        keys[slot] = c;
        s.keys = keys.to_vec();
    });
}

/// Raccourci à afficher pour une action, vide s'il n'y en a pas.
pub fn hint(mode: Mode) -> String {
    let set = settings::get();
    let keys = all(&set.keys);
    let found = (0..COUNT).find(|&i| ACTIONS[i].0 == mode && keys[i] != 0);
    found.filter(|_| set.hotkeys).map_or_else(String::new, |i| name(keys[i]))
}

/// Bulle d'aide suivie du raccourci entre parenthèses.
pub fn tip(text: &str, mode: Mode) -> String {
    let keys = hint(mode);
    if keys.is_empty() { text.into() } else { format!("{text} ({keys})") }
}

pub fn is_modifier(vk: u32) -> bool {
    // Avec les touches de verrouillage et celles que des programmes simulent.
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 | 0x14 | 0x90 | 0xE7 | 0xE8 | 0xFF)
}

/// Explique pourquoi une combinaison ne convient pas.
pub fn refusal(c: Combo, slot: usize, keys: &[Combo; COUNT]) -> Option<String> {
    let (vk, mods) = (c & 0xFF, c & !0xFF);
    let alone = matches!(vk, PRINT | 0x13 | 0x91 | 0x70..=0x87 | 0xA6..=0xB7);
    if mods & (CTRL | ALT | WIN) == 0 && !alone {
        return Some("Ajoutez Ctrl, Alt ou Win : cette touche sert à écrire".into());
    }
    let ctrl_letter = mods == CTRL && b"ACVXZSPNOFWT".contains(&(vk as u8));
    let system = matches!((mods, vk), (ALT, 0x73 | 0x09 | 0x1B | 0x20) | (WIN, 0x4C) | (CTRL, 0x1B | 0x0D | 0x08));
    if ctrl_letter || system {
        return Some(format!("{} sert déjà dans Windows et les autres applications", name(c)));
    }
    let taken = (0..COUNT).find(|&i| i != slot && keys[i] == c)?;
    Some(format!("Déjà utilisé par « {} »", ACTIONS[taken].1))
}

pub fn name(c: Combo) -> String {
    if c == 0 {
        return "Aucun".into();
    }
    let mods = [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Maj")];
    let mut parts: Vec<String> = mods.iter().filter(|m| c & m.0 != 0).map(|m| m.1.into()).collect();
    parts.push(key_name(c & 0xFF));
    parts.join(" + ")
}

fn key_name(vk: u32) -> String {
    let fixed = match vk {
        PRINT => "Impr écran",
        0x08 => "Retour",
        0x09 => "Tab",
        0x0D => "Entrée",
        0x13 => "Pause",
        0x1B => "Échap",
        0x20 => "Espace",
        0x21 => "Page préc.",
        0x22 => "Page suiv.",
        0x23 => "Fin",
        0x24 => "Début",
        0x25 => "Gauche",
        0x26 => "Haut",
        0x27 => "Droite",
        0x28 => "Bas",
        0x2D => "Inser",
        0x2E => "Suppr",
        0x5D => "Menu",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x91 => "Arrêt défil",
        _ => "",
    };
    match vk {
        _ if !fixed.is_empty() => fixed.into(),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).into(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => {
            // Ponctuation, selon la disposition du clavier ; le bit haut signale une touche morte.
            let c = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
            match char::from_u32(c).filter(|c| !c.is_control()) {
                Some(c) => c.to_uppercase().collect(),
                None => format!("Touche {vk}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms() {
        let d = all(&[]);
        assert_eq!(d.map(name)[..4], ["Impr écran", "Win + Maj + S", "Ctrl + Impr écran", "Alt + Impr écran"]);
        assert_eq!(name(0), "Aucun");
        assert_eq!(name(CTRL | ALT | 0x7B), "Ctrl + Alt + F12");
    }

    #[test]
    fn anciens_reglages_completes() {
        let k = all(&[CTRL | SHIFT | 0x31]);
        assert_eq!((k[0], k[1]), (CTRL | SHIFT | 0x31, letter(b'S')));
        let s: settings::Settings = serde_json::from_str(r#"{"hotkeys":false}"#).unwrap();
        assert!(!s.hotkeys && all(&s.keys) == all(&[]));
    }

    #[test]
    fn combinaisons_refusees() {
        let d = all(&[]);
        let bad = |c| refusal(c, 0, &d).is_some();
        assert!(bad(b'A' as u32) && bad(SHIFT | b'A' as u32) && bad(0x20));
        assert!(bad(CTRL | b'C' as u32) && bad(ALT | 0x73) && bad(WIN | b'L' as u32));
        assert_eq!(refusal(letter(b'T'), 0, &d).unwrap(), "Déjà utilisé par « Extracteur de texte »");
        assert!(!bad(0x78) && !bad(SHIFT | PRINT) && !bad(CTRL | SHIFT | b'A' as u32) && !bad(d[0]));
    }
}
