//! Reconnaissance de texte de Windows, sélection des mots et masquage d'informations.

use crate::gfx::{Dib, Gfx, Image, Pt, R};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub r: R,
    pub line: usize,
}

/// Texte reconnu et mots sélectionnés. Coordonnées de l'image.
#[derive(Clone, Default)]
pub struct Text {
    pub words: Vec<Word>,
    /// Ancre et fin de la sélection, incluses.
    pub sel: Option<(usize, usize)>,
}

fn recognize(img: Image, zoom: i32, origin: Pt) -> windows::core::Result<Vec<Word>> {
    let bytes: Vec<u8> = img.px.iter().flat_map(|p| (p | 0xFF000000).to_le_bytes()).collect();
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bytes)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, img.w, img.h)?;
    let result = OcrEngine::TryCreateFromUserProfileLanguages()?.RecognizeAsync(&bitmap)?.join()?;
    let mut out = vec![];
    for (line, l) in result.Lines()?.into_iter().enumerate() {
        for w in l.Words()? {
            let b = w.BoundingRect()?;
            let z = zoom as f32;
            let r = R::new(
                (b.X / z).floor() as i32,
                (b.Y / z).floor() as i32,
                ((b.X + b.Width) / z).ceil() as i32,
                ((b.Y + b.Height) / z).ceil() as i32,
            );
            out.push(Word { text: w.Text()?.to_string_lossy(), r: r.offset(origin.0, origin.1), line });
        }
    }
    Ok(out)
}

impl Text {
    /// Lit la partie `area` de l'image.
    pub fn read(src: &Dib, area: R) -> Result<Text, String> {
        let area = area.intersect(&src.bounds());
        let max = OcrEngine::MaxImageDimension().unwrap_or(2600) as i32;
        let big = area.w().max(area.h());
        // Le texte d'écran est petit : agrandi, il est bien mieux reconnu.
        let zoom = if big * 2 <= max.min(5200) { 2 } else { 1 };
        if big > max || area.is_empty() {
            return Err("image trop grande".into());
        }
        let err = |e: windows::core::Error| e.message();
        // Le moteur refuse les images trop fines : on les complète par du vide.
        let (w, h) = ((area.w() * zoom).max(64), (area.h() * zoom).max(64));
        let big = Dib::new(w, h).map_err(err)?;
        unsafe {
            SetStretchBltMode(big.dc, HALFTONE);
            let _ = StretchBlt(
                big.dc, 0, 0, area.w() * zoom, area.h() * zoom,
                Some(src.dc), area.x0, area.y0, area.w(), area.h(), SRCCOPY,
            );
        }
        let (img, at) = (big.to_image(), (area.x0, area.y0));
        // Hors du thread de l'interface, qui ne peut pas attendre une opération WinRT.
        let words = std::thread::spawn(move || recognize(img, zoom, at)).join();
        let words = words.map_err(|_| "erreur interne".to_string())?.map_err(err)?;
        Ok(Text { words, sel: None })
    }

    pub fn word_at(&self, p: Pt) -> Option<usize> {
        self.words.iter().position(|w| w.r.inflate(3).contains(p))
    }
    /// Mot le plus proche, la ligne d'abord, pour étendre une sélection.
    fn nearest(&self, p: Pt) -> Option<usize> {
        let gap = |a: i32, lo: i32, hi: i32| (lo - a).max(a - hi).max(0);
        (0..self.words.len()).min_by_key(|i| {
            let r = self.words[*i].r;
            (gap(p.1, r.y0, r.y1), gap(p.0, r.x0, r.x1))
        })
    }
    pub fn press(&mut self, p: Pt) -> bool {
        self.sel = self.word_at(p).map(|i| (i, i));
        self.sel.is_some()
    }
    pub fn drag(&mut self, p: Pt) {
        if let (Some((a, _)), Some(b)) = (self.sel, self.nearest(p)) {
            self.sel = Some((a, b));
        }
    }
    pub fn select_all(&mut self) {
        self.sel = self.words.len().checked_sub(1).map(|n| (0, n));
    }
    pub fn selected(&self) -> Option<std::ops::RangeInclusive<usize>> {
        self.sel.map(|(a, b)| a.min(b)..=a.max(b))
    }

    /// Texte sélectionné, ou tout le texte.
    pub fn text(&self, join_lines: bool) -> String {
        let range = self.selected().unwrap_or(0..=self.words.len().saturating_sub(1));
        let mut out = String::new();
        let mut last = None;
        for w in self.words.iter().enumerate().filter(|w| range.contains(&w.0)).map(|w| w.1) {
            match last {
                None => {}
                Some(l) if l == w.line || join_lines => out.push(' '),
                _ => out.push_str("\r\n"),
            }
            last = Some(w.line);
            out.push_str(&w.text);
        }
        out
    }

    /// Lignes et colonnes déduites de la position des mots.
    pub fn table(&self) -> Vec<Vec<String>> {
        // Groupes de mots proches sur une même ligne : ce sont les cellules.
        let mut cells: Vec<(R, String)> = vec![];
        let mut last: Option<&Word> = None;
        for w in &self.words {
            match (last, cells.last_mut()) {
                (Some(l), Some(c)) if l.line == w.line && w.r.x0 - l.r.x1 < w.r.h().max(l.r.h()) => {
                    c.0 = c.0.union(&w.r);
                    c.1.push(' ');
                    c.1.push_str(&w.text);
                }
                _ => cells.push((w.r, w.text.clone())),
            }
            last = Some(w);
        }
        cells.sort_by_key(|c| c.0.y0 + c.0.y1);
        let mut rows: Vec<Vec<(R, String)>> = vec![];
        for c in cells {
            let mid = (c.0.y0 + c.0.y1) / 2;
            match rows.last_mut() {
                Some(row) if mid < row[0].0.y1 => row.push(c),
                _ => rows.push(vec![c]),
            }
        }
        // Colonnes : intervalles horizontaux qui se recouvrent d'une ligne à l'autre.
        let mut cols: Vec<(i32, i32)> = vec![];
        let mut spans: Vec<_> = rows.iter().flatten().map(|c| (c.0.x0, c.0.x1)).collect();
        spans.sort();
        for (a, b) in spans {
            match cols.last_mut() {
                Some(c) if a < c.1 => c.1 = c.1.max(b),
                _ => cols.push((a, b)),
            }
        }
        rows.into_iter()
            .map(|mut row| {
                row.sort_by_key(|c| c.0.x0);
                let mut line = vec![String::new(); cols.len()];
                for (r, text) in row {
                    let i = cols.iter().position(|c| r.x0 >= c.0 && r.x0 < c.1).unwrap_or(0);
                    if !line[i].is_empty() {
                        line[i].push(' ');
                    }
                    line[i].push_str(&text);
                }
                line
            })
            .collect()
    }

    /// Zones contenant des adresses e-mail ou des numéros de téléphone.
    pub fn sensitive(&self, mails: bool, phones: bool) -> Vec<R> {
        let mut out = vec![];
        if mails {
            out.extend(self.words.iter().filter(|w| is_mail(&w.text)).map(|w| w.r));
        }
        if phones {
            let part = |w: &Word| w.text.chars().all(|c| c.is_ascii_digit() || "+()-./".contains(c));
            let mut i = 0;
            while i < self.words.len() {
                let line = self.words[i].line;
                let run = self.words[i..].iter().take_while(|w| w.line == line && part(w)).count();
                let words = &self.words[i..i + run];
                let text: String = words.iter().map(|w| w.text.as_str()).collect();
                let digits = text.chars().filter(char::is_ascii_digit).count();
                if (8..=15).contains(&digits) && text.starts_with(['+', '0', '(']) {
                    out.extend(words.iter().map(|w| w.r).reduce(|a, b| a.union(&b)));
                }
                i += run.max(1);
            }
        }
        out.into_iter().map(|r| r.inflate(2)).collect()
    }

    /// Assombrit tout sauf les mots, puis montre la sélection.
    pub fn draw(&self, g: &Gfx, scale: f32, veil: Option<(R, u32)>, at: impl Fn(R) -> R) {
        let pad = (3.0 * scale) as i32;
        if let Some((area, color)) = veil {
            // Les mots d'une ligne forment une seule zone claire.
            let mut lines: Vec<R> = vec![];
            for (i, w) in self.words.iter().enumerate() {
                match lines.last_mut() {
                    Some(r) if i > 0 && self.words[i - 1].line == w.line => *r = r.union(&w.r),
                    _ => lines.push(w.r),
                }
            }
            let holes: Vec<R> = lines.into_iter().map(|r| at(r).inflate(pad).intersect(&area)).collect();
            g.fill_around(area, &holes, 5.0 * scale, color);
        }
        if let Some(range) = self.selected() {
            for i in range {
                g.fill(at(self.words[i].r).inflate(1), 0x660078D4);
            }
        }
    }
}

fn is_mail(s: &str) -> bool {
    let s = s.trim_matches(|c: char| !c.is_alphanumeric());
    s.split_once('@').is_some_and(|(user, host)| {
        !user.is_empty() && host.split('.').count() >= 2 && host.split('.').all(|p| !p.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Font;

    fn text(words: &[(&str, i32, usize)]) -> Text {
        let words = words
            .iter()
            .map(|(t, x, line)| Word {
                text: t.to_string(),
                r: R::xywh(*x, *line as i32 * 30, t.len() as i32 * 8, 16),
                line: *line,
            })
            .collect();
        Text { words, sel: None }
    }

    #[test]
    fn selection_et_sauts_de_ligne() {
        let mut t = text(&[("un", 0, 0), ("deux", 30, 0), ("trois", 0, 1)]);
        assert_eq!(t.text(false), "un deux\r\ntrois");
        assert_eq!(t.text(true), "un deux trois");
        assert!(t.press((35, 5)));
        t.drag((500, 40));
        assert_eq!(t.text(false), "deux\r\ntrois");
        assert!(!t.press((400, 400)));
    }

    #[test]
    fn informations_sensibles() {
        let t = text(&[
            ("Contact:", 0, 0), ("jean@exemple.fr,", 100, 0),
            ("06", 0, 1), ("12", 30, 1), ("34", 60, 1), ("56", 90, 1), ("78", 120, 1),
            ("2026-12-26", 0, 2), ("a@b", 0, 3), ("+33612345678", 0, 4),
        ]);
        assert_eq!(t.sensitive(true, false).len(), 1);
        assert_eq!(t.sensitive(false, true), [R::new(-2, 28, 138, 48), R::new(-2, 118, 98, 138)]);
    }

    #[test]
    fn tableau() {
        let t = text(&[("Nom", 0, 0), ("Prix", 200, 0), ("Pain", 0, 1), ("bis", 36, 1), ("2", 210, 1)]);
        assert_eq!(t.table(), [["Nom", "Prix"], ["Pain bis", "2"]]);
    }

    /// Demande une langue OCR installée : ignoré sur les machines qui n'en ont pas.
    #[test]
    fn lecture_reelle() {
        if OcrEngine::TryCreateFromUserProfileLanguages().is_err() {
            return;
        }
        let d = Dib::new(500, 120).unwrap();
        let g = Gfx::new(d.dc);
        g.fill(d.bounds(), 0xFFFFFFFF);
        g.text("Bonjour RustSnap 2026", 40.0, 40.0, Font::Ui, 20.0, 0xFF111111);
        drop(g);
        let t = Text::read(&d, d.bounds()).unwrap();
        assert!(t.text(false).contains("Bonjour"), "{:?}", t.words);
        assert!(R::new(30, 30, 300, 80).contains((t.words[0].r.x0, t.words[0].r.y0)));
    }
}
