//! Détecteur d'image : retrouve, au pixel près, les images affichées à l'écran.
//!
//! L'écran est découpé en aplats de couleur (fond de page, carte, marge…). Tout ce qu'un fond entoure
//! forme un objet ; ceux dont le contour est droit et le bord varié sont des images.

use crate::gfx::{Pt, R};
use std::collections::HashSet;

/// Écart toléré entre deux pixels voisins d'un même aplat.
const SAME: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub r: R,
    /// Une vraie image, et non un simple cadre ou une carte qui en contient une.
    pub image: bool,
    /// Un pan entier de l'écran : jamais proposé d'office.
    pub pane: bool,
}

struct Node {
    r: R,
    area: u32,
    /// Couleur de l'aplat ; `None` pour une zone détaillée.
    flat: Option<u32>,
}

/// Une zone d'écran découpée : à chaque pixel, le numéro de sa région.
struct Map<'a> {
    px: &'a [u32],
    stride: usize,
    area: R,
    ids: Vec<u32>,
    nodes: Vec<Node>,
    links: Vec<Vec<u32>>,
}

fn near(a: u32, b: u32) -> bool {
    let d = |s: u32| (a >> s & 255).abs_diff(b >> s & 255) <= SAME;
    d(0) && d(8) && d(16)
}

fn root(up: &mut [u32], mut i: u32) -> u32 {
    while up[i as usize] != i {
        up[i as usize] = up[up[i as usize] as usize];
        i = up[i as usize];
    }
    i
}

fn join(up: &mut [u32], a: u32, b: u32) {
    let (a, b) = (root(up, a), root(up, b));
    // Le plus petit numéro gagne : il est toujours le premier pixel rencontré.
    if a != b {
        up[a.max(b) as usize] = a.min(b);
    }
}

impl<'a> Map<'a> {
    fn new(px: &'a [u32], stride: usize, area: R, scale: f32) -> Map<'a> {
        let (w, h) = (area.w() as usize, area.h() as usize);
        let at = |x: usize, y: usize| px[(y + area.y0 as usize) * stride + x + area.x0 as usize];
        let mut up: Vec<u32> = (0..(w * h) as u32).collect();
        for y in 0..h {
            for x in 0..w {
                let (i, c) = (y * w + x, at(x, y));
                if x > 0 && near(c, at(x - 1, y)) {
                    join(&mut up, i as u32, i as u32 - 1);
                }
                if y > 0 && near(c, at(x, y - 1)) {
                    join(&mut up, i as u32, (i - w) as u32);
                }
            }
        }
        let mut size = vec![0u32; w * h];
        for i in 0..up.len() {
            let r = root(&mut up, i as u32);
            up[i] = r;
            size[r as usize] += 1;
        }
        let big = (300.0 * scale * scale) as u32;
        let flat: Vec<bool> = up.iter().map(|r| size[*r as usize] >= big).collect();
        // Les pixels détaillés qui se touchent, même en diagonale, forment une seule zone.
        for i in 0..up.len() {
            if !flat[i] {
                up[i] = i as u32;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if flat[i] {
                    continue;
                }
                let around = [(x > 0).then(|| i - 1), (y > 0).then(|| i - w), (x > 0 && y > 0).then(|| i - w - 1), (y > 0 && x + 1 < w).then(|| i - w + 1)];
                for j in around.into_iter().flatten().filter(|j| !flat[*j]) {
                    join(&mut up, i as u32, j as u32);
                }
            }
        }
        let mut ids = vec![0u32; w * h];
        let mut nodes: Vec<Node> = vec![];
        for i in 0..up.len() {
            let r = root(&mut up, i as u32) as usize;
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            if r == i {
                ids[i] = nodes.len() as u32;
                nodes.push(Node { r: R::xywh(x, y, 1, 1), area: 0, flat: flat[i].then(|| at(x as usize, y as usize) & 0xFFFFFF) });
            } else {
                ids[i] = ids[r];
            }
            let n = &mut nodes[ids[i] as usize];
            n.area += 1;
            n.r = n.r.union(&R::xywh(x, y, 1, 1));
        }
        let mut seen = HashSet::new();
        let mut links = vec![vec![]; nodes.len()];
        for i in 0..ids.len() {
            for j in [(i % w > 0).then(|| i - 1), (i >= w).then(|| i - w)].into_iter().flatten() {
                let (a, b) = (ids[i].min(ids[j]), ids[i].max(ids[j]));
                if a != b && seen.insert((a as u64) << 32 | b as u64) {
                    links[a as usize].push(b);
                    links[b as usize].push(a);
                }
            }
        }
        Map { px, stride, area, ids, nodes, links }
    }
    fn id(&self, x: i32, y: i32) -> u32 {
        self.ids[(y * self.area.w() + x) as usize]
    }
    fn color(&self, x: i32, y: i32) -> u32 {
        self.px[(y + self.area.y0) as usize * self.stride + (x + self.area.x0) as usize]
    }

    /// Positions du tour de `r`, un côté après l'autre, à `d` pixels du bord.
    fn sides(r: R, d: i32) -> [Vec<Pt>; 4] {
        let r = r.inflate(-d);
        [
            (r.x0..r.x1).map(|x| (x, r.y0)).collect(),
            (r.x0..r.x1).map(|x| (x, r.y1 - 1)).collect(),
            (r.y0..r.y1).map(|y| (r.x0, y)).collect(),
            (r.y0..r.y1).map(|y| (r.x1 - 1, y)).collect(),
        ]
    }

    /// Part du tour qui change souvent de couleur : presque nulle pour un cadre, forte pour une image.
    fn busy(&self, r: R, d: i32, scale: f32) -> f32 {
        let long = (24.0 * scale) as usize;
        let (mut busy, mut all) = (0, 0);
        for side in Map::sides(r, d) {
            all += side.len();
            let mut run = 0;
            for (i, p) in side.iter().enumerate() {
                run += 1;
                let ends = side.get(i + 1).is_none_or(|q| !near(self.color(p.0, p.1), self.color(q.0, q.1)));
                if ends {
                    busy += if run < long { run } else { 0 };
                    run = 0;
                }
            }
        }
        busy as f32 / all.max(1) as f32
    }

    /// Le haut ou le bas est uni : marge ou légende d'une carte plutôt que bord d'une image.
    fn plain_edge(&self, r: R, scale: f32) -> bool {
        let d = (3.0 * scale) as i32;
        Map::sides(r, d)[..2].iter().any(|side| {
            let same = side.windows(2).filter(|p| near(self.color(p[0].0, p[0].1), self.color(p[1].0, p[1].1))).count();
            same as f32 > side.len() as f32 * 0.98
        })
    }

    /// Objets entourés par les aplats des couleurs données.
    fn holes(&self, colors: &[u32], scale: f32, out: &mut Vec<Object>) {
        let gone: Vec<bool> = self.nodes.iter().map(|n| n.flat.is_some_and(|c| colors.iter().any(|k| near(c, *k)))).collect();
        let min = (48.0 * scale) as i32;
        let mut mark = vec![0u32; self.nodes.len()];
        let mut stack = vec![];
        for start in 0..self.nodes.len() {
            if mark[start] != 0 || gone[start] {
                continue;
            }
            let tag = start as u32 + 1;
            let mut r = self.nodes[start].r;
            mark[start] = tag;
            stack.push(start as u32);
            while let Some(n) = stack.pop() {
                r = r.union(&self.nodes[n as usize].r);
                for m in &self.links[n as usize] {
                    if mark[*m as usize] == 0 && !gone[*m as usize] {
                        mark[*m as usize] = tag;
                        stack.push(*m);
                    }
                }
            }
            if r.w() < min || r.h() < min {
                continue;
            }
            let inside = |p: &Pt| mark[self.id(p.0, p.1) as usize] == tag;
            for r in [Some(r), self.trim(r, &inside)].into_iter().flatten() {
                if r.w() >= min && r.h() >= min && !out.iter().any(|o| o.r == r) && self.outlined(r, &inside) {
                    out.push(self.object(r, scale));
                }
            }
        }
    }

    /// Retire ce qui dépasse d'un côté : étiquette, bouton ou bulle accrochés à l'image.
    fn trim(&self, r: R, inside: &impl Fn(&Pt) -> bool) -> Option<R> {
        let share = |r: R, side: usize| {
            let line = &Map::sides(r, 0)[side];
            line.iter().filter(|p| inside(p)).count() as f32 / line.len().max(1) as f32
        };
        let mut t = r;
        for _ in 0..2 {
            for side in 0..4 {
                let mut last = share(t, side);
                while last < 0.6 {
                    match side {
                        0 => t.y0 += 1,
                        1 => t.y1 -= 1,
                        2 => t.x0 += 1,
                        _ => t.x1 -= 1,
                    }
                    if t.w() < 8 || t.h() < 8 {
                        return None;
                    }
                    let next = share(t, side);
                    // Un vrai bord est franc ; un ciel clair, lui, se perd peu à peu dans la page.
                    if next >= 0.6 && next - last < 0.3 {
                        return None;
                    }
                    last = next;
                }
            }
        }
        (t != r).then_some(t)
    }

    /// Le contour est droit, et le fond commence juste derrière.
    fn outlined(&self, r: R, inside: &impl Fn(&Pt) -> bool) -> bool {
        let (w, h) = (self.area.w(), self.area.h());
        let edges = [r.y0 == 0, r.y1 == h, r.x0 == 0, r.x1 == w];
        if edges.iter().filter(|e| **e).count() == 4 {
            return false;
        }
        let part = |side: &[Pt]| side.iter().filter(|p| inside(p)).count() as f32 / side.len().max(1) as f32;
        let own: Vec<f32> = Map::sides(r, 0).iter().map(|s| part(s)).collect();
        let screen = R::new(0, 0, w, h);
        let clear = Map::sides(r, -1).iter().zip(edges).all(|(side, edge)| {
            let side: Vec<Pt> = side.iter().filter(|p| screen.contains(**p)).copied().collect();
            edge || part(&side) < 0.5
        });
        clear && own.iter().filter(|o| **o >= 0.6).count() >= 3 && own.iter().all(|o| *o > 0.02)
    }

    fn object(&self, r: R, scale: f32) -> Object {
        let (rim, deep) = (self.busy(r, 1, scale), self.busy(r, 5, scale));
        // Part occupée par le fond de la page : une couleur vue aussi dehors, ou qui touche le bord de l'écran.
        let (w, h) = (self.area.w(), self.area.h());
        let mut page = 0;
        for n in self.nodes.iter().filter(|n| n.flat.is_some() && r.intersect(&n.r) == n.r) {
            let edge = n.r.x0 == 0 || n.r.y0 == 0 || n.r.x1 == w || n.r.y1 == h;
            let wide = |m: &Node| m.area > (w * h) as u32 / 100 && m.flat.is_some_and(|c| near(c, n.flat.unwrap()));
            if edge || self.nodes.iter().any(|m| wide(m) && r.intersect(&m.r) != m.r) {
                page += n.area;
            }
        }
        let own = page as f32 / (r.w() as f32 * r.h() as f32) < 0.3;
        Object { r, rim, image: own && rim.max(deep) > 0.25, own }
    }
}

struct Object {
    r: R,
    rim: f32,
    image: bool,
    /// N'est pas fait pour l'essentiel du fond de la page.
    own: bool,
}

/// Cherche les images dans `area`, un écran, de l'image `px` large de `stride` pixels.
pub fn scan(px: &[u32], stride: usize, area: R, scale: f32) -> Vec<Found> {
    let map = Map::new(px, stride, area, scale);
    let mut colors: Vec<(u32, u32)> = vec![];
    for n in &map.nodes {
        let Some(c) = n.flat else { continue };
        match colors.iter_mut().find(|k| near(k.0, c)) {
            Some(k) => k.1 += n.area,
            None => colors.push((c, n.area)),
        }
    }
    colors.sort_by_key(|c| std::cmp::Reverse(c.1));
    let mut out = vec![];
    for (i, (c, _)) in colors.iter().take(150).enumerate() {
        map.holes(&[*c], scale, &mut out);
        // Une image posée à cheval sur deux fonds : bandeau sous un menu, par exemple.
        for (d, _) in colors.iter().take(i.min(10)).filter(|_| i < 10) {
            map.holes(&[*c, *d], scale, &mut out);
        }
    }
    // Bandeau pris entre trois fonds : deux objets de même largeur (ou hauteur) qui se chevauchent le cernent.
    let known: Vec<R> = out.iter().map(|o| o.r).take(80).collect();
    for (i, a) in known.iter().enumerate() {
        for b in &known[..i] {
            let c = a.intersect(b);
            let aligned = (a.x0, a.x1) == (b.x0, b.x1) || (a.y0, a.y1) == (b.y0, b.y1);
            let min = (48.0 * scale) as i32;
            if aligned && c.w() >= min && c.h() >= min && !out.iter().any(|o| o.r == c) {
                out.push(map.object(c, scale));
            }
        }
    }
    let size = |r: &R| r.w() as i64 * r.h() as i64;
    out.sort_by_key(|o| std::cmp::Reverse(size(&o.r)));
    let within = |a: &R, b: &R| a != b && a.intersect(b) == *b;
    let mut found: Vec<Found> = out.iter().map(|o| Found { r: o.r, image: o.image, pane: false }).collect();
    for (i, a) in out.iter().enumerate() {
        let inner: Vec<&Object> = out.iter().filter(|b| b.image && within(&a.r, &b.r)).collect();
        let edges = [a.r.x0 == 0, a.r.y0 == 0, a.r.x1 == area.w(), a.r.y1 == area.h()];
        found[i].pane = edges.iter().filter(|e| **e).count() >= 2;
        let large = |b: &&&Object| size(&b.r) * 25 > size(&a.r);
        if a.image && found[i].pane && inner.iter().any(|b| large(&b)) {
            // Un pan entier de la page, avec de vraies images dedans.
            found[i].image = false;
        } else if a.image && (a.rim < 0.1 || map.plain_edge(a.r, scale)) {
            // Cadre avec légende : c'est l'image du dedans qui compte. Une simple bordure reste avec l'image.
            found[i].image = !inner.iter().any(|b| {
                let m = [b.r.x0 - a.r.x0, b.r.y0 - a.r.y0, a.r.x1 - b.r.x1, a.r.y1 - b.r.y1];
                m.iter().max().unwrap() - m.iter().min().unwrap() > (8.0 * scale) as i32 && size(&b.r) * 3 > size(&a.r)
            });
        } else if !a.image && a.own && a.r.y0 > 0 && a.r.y1 < area.h() {
            // Planche de manga ou de BD : des cases serrées sur une page à part.
            let top: Vec<_> = inner.iter().filter(|b| !inner.iter().any(|c| within(&c.r, &b.r))).collect();
            found[i].image = top.len() >= 2 && top.iter().map(|b| size(&b.r)).sum::<i64>() * 100 > size(&a.r) * 55;
        }
    }
    found.iter_mut().for_each(|f| f.r = f.r.offset(area.x0, area.y0));
    found
}

/// Objets sous `p`, du plus grand au plus petit, et le rang de celui à proposer.
pub fn under(found: &[Found], p: Pt) -> (Vec<R>, Option<usize>) {
    let list: Vec<&Found> = found.iter().filter(|f| f.r.contains(p)).collect();
    let best = list.iter().position(|f| f.image).or_else(|| {
        // Rien de sûr : le plus petit objet, avec sa bordure s'il en a une.
        let mut i = list.iter().rposition(|f| !f.pane)?;
        while i > 0 && list[i - 1].r.inflate(-6).intersect(&list[i].r) == list[i - 1].r.inflate(-6) {
            i -= 1;
        }
        Some(i)
    });
    (list.iter().map(|f| f.r).collect(), best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(w: i32, h: i32, bg: u32) -> Vec<u32> {
        vec![bg; (w * h) as usize]
    }
    /// Remplit `r`, d'un dégradé agité comme une photo ou d'une couleur unie.
    fn fill(px: &mut [u32], w: i32, r: R, color: Option<u32>) {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let noise = ((x * 7919 + y * 104729) as u32).wrapping_mul(2654435761) >> 27;
                let photo = (60 + (x - r.x0) as u32 % 90 + noise) << 16 | (90 + noise) << 8 | (40 + (y - r.y0) as u32 % 120 + noise);
                px[(y * w + x) as usize] = color.unwrap_or(photo);
            }
        }
    }
    fn best(px: &[u32], w: i32, area: R, p: Pt) -> Option<R> {
        let (list, best) = under(&scan(px, w as usize, area, 1.0), p);
        best.map(|i| list[i])
    }

    #[test]
    fn image_au_pixel_pres() {
        let (w, h) = (900, 600);
        for bg in [0xFFFFFF, 0x181818] {
            let mut px = page(w, h, bg);
            let (a, b) = (R::new(101, 53, 422, 287), R::new(430, 53, 760, 287));
            fill(&mut px, w, a, None);
            fill(&mut px, w, b, None);
            // Texte sous l'image, sans la toucher.
            for x in (110..400).step_by(9) {
                fill(&mut px, w, R::xywh(x, 300, 5, 9), Some(0x808080));
            }
            let all = R::new(0, 0, w, h);
            assert_eq!(best(&px, w, all, (200, 100)), Some(a));
            assert_eq!(best(&px, w, all, (600, 200)), Some(b));
            assert_eq!(best(&px, w, all, (300, 500)), None);
        }
    }

    #[test]
    fn carte_etiquette_et_second_ecran() {
        let (w, h) = (1400, 600);
        let mut px = page(w, h, 0x202020);
        let (card, img) = (R::new(700, 100, 1000, 450), R::new(712, 112, 988, 300));
        fill(&mut px, w, card, Some(0x3A3A3A));
        fill(&mut px, w, img, None);
        // Étiquette accrochée sous l'image.
        fill(&mut px, w, R::new(920, 300, 988, 325), Some(0x99DD22));
        let area = R::new(500, 0, w, h);
        assert_eq!(best(&px, w, area, (800, 200)), Some(img));
        assert!(scan(&px, w as usize, area, 1.0).iter().any(|f| f.r == card));
    }

    #[test]
    fn page_vide_ou_unie() {
        assert_eq!(best(&page(300, 200, 0xFFFFFF), 300, R::new(0, 0, 300, 200), (50, 50)), None);
        assert!(scan(&[], 0, R::new(0, 0, 0, 0), 1.0).is_empty());
    }

    /// Mesure sur de vraies pages : `RS_PAGES` contient des paires page.png / page.txt.
    #[test]
    #[ignore]
    fn pages_reelles() {
        let dir = std::env::var("RS_PAGES").unwrap();
        let (mut all, mut good, mut reach) = (0, 0, 0);
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).collect();
        files.retain(|f| f.extension().is_some_and(|e| e == "txt"));
        files.sort();
        for f in files {
            let img = crate::output::decode_png(&std::fs::read(f.with_extension("png")).unwrap()).unwrap();
            let scale = img.w as f32 / 1500.0;
            let t = std::time::Instant::now();
            let found = scan(&img.px, img.w as usize, R::new(0, 0, img.w, img.h), scale);
            let ms = t.elapsed().as_millis();
            let (mut n, mut ok, mut can, mut bad) = (0, 0, 0, String::new());
            for line in std::fs::read_to_string(&f).unwrap().lines() {
                let v: Vec<f32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
                let fits = |r: &R| [r.x0, r.y0, r.x1, r.y1].iter().zip(&v).all(|(a, b)| (*a as f32 - b).abs() <= 1.6);
                let p = ((v[0] + v[2]) as i32 / 2, (v[1] + v[3]) as i32 / 2);
                let (list, best) = under(&found, p);
                n += 1;
                can += list.iter().any(fits) as i32;
                if best.is_some_and(|i| fits(&list[i])) {
                    ok += 1;
                } else {
                    bad += &format!("\n      vrai {:?} trouvé {:?} rang {best:?}", v.iter().map(|v| v.round() as i32).collect::<Vec<_>>(), list.iter().map(|r| (r.x0, r.y0, r.x1, r.y1)).collect::<Vec<_>>());
                }
            }
            let mut picks: Vec<R> = vec![];
            for p in (0..img.h).step_by(12).flat_map(|y| (0..img.w).step_by(12).map(move |x| (x, y))) {
                let (list, best) = under(&found, p);
                if let Some(r) = best.map(|i| &list[i]).filter(|r| !picks.contains(r)) {
                    picks.push(*r);
                }
            }
            let flag = |r: &R| found.iter().any(|f| f.r == *r && f.image) as i32;
            let text: Vec<_> = picks.iter().map(|r| format!("{} {} {} {} {}", r.x0, r.y0, r.x1, r.y1, flag(r))).collect();
            std::fs::write(f.with_extension("pick"), text.join("\n")).unwrap();
            println!("{:28} {ok}/{n} ({can} à la molette) {ms} ms, {} objets{bad}", f.file_stem().unwrap().to_string_lossy(), found.len());
            (all, good, reach) = (all + n, good + ok, reach + can);
        }
        println!("TOTAL {good}/{all}, {reach} à la molette");
    }
}
