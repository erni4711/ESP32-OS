//! Eingebettete Schriften im PDF (Y4): Umrisse aus TrueType (`FontFile2`),
//! CFF (`FontFile3` Type1C/CIDFontType0C/OpenType) und Type 1 (`FontFile`).
//!
//! Ein `Programm` liefert je Glyphe den Umriss im Textraum (1 = Schrift-
//! grösse, y nach oben); `pdf.rs` bildet ihn mit der Textmatrix ab und füllt
//! ihn geglättet (Regel „nonzero“). Hinting wird nicht ausgewertet.
//! Glyphen findet `pdf.rs` über Namen (Differences), Unicode, die
//! eingebaute Kodierung der Schrift oder die CID.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Umriss: geschlossene Linienzüge im Textraum.
pub type Umriss = Vec<Vec<(f32, f32)>>;

/// Art des eingebetteten Programms (Schlüssel im FontDescriptor).
pub enum Format {
    TrueType,
    Cff,
    /// Type 1 mit Länge des Klartexts (`/Length1`) und des verschlüsselten
    /// Teils (`/Length2`)
    Type1(usize, usize),
}

/// Punkte im Cache je Schrift, darüber wird er geleert
const CACHE_PUNKTE: usize = 120_000;
/// Verschachtelung (zusammengesetzte Glyphen, Unterprogramme)
const MAX_TIEFE: u32 = 12;
/// Rechenschritte je Glyphe (beschädigte Programme)
const MAX_SCHRITTE: u32 = 20_000;
/// Teil-Glyphen je zusammengesetzter TrueType-Glyphe (zusammen über alle
/// Ebenen; sonst 64 Komponenten hoch 12 Ebenen bei einer, die sich selbst
/// mehrfach enthält)
const MAX_KOMPONENTEN: u32 = 256;

pub struct Programm {
    art: Art,
    /// Glyphenraum → Textraum (a b c d e f)
    matrix: [f32; 6],
    cache: RefCell<BTreeMap<u32, Rc<Umriss>>>,
    punkte: Cell<usize>,
    /// Unicode → Glyphe über die Glyphnamen (CFF, Type 1), bei Bedarf
    nach_zeichen: RefCell<Option<BTreeMap<char, u32>>>,
}

enum Art {
    TrueType(TrueType),
    Cff(Cff),
    Type1(Type1),
}

fn u16_an(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]))
}

fn i16_an(d: &[u8], i: usize) -> Option<i16> {
    u16_an(d, i).map(|v| v as i16)
}

fn u32_an(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*d.get(i)?, *d.get(i + 1)?, *d.get(i + 2)?, *d.get(i + 3)?]))
}

impl Programm {
    pub fn laden(format: Format, d: Vec<u8>) -> Option<Programm> {
        let (art, matrix) = match format {
            Format::TrueType => {
                // OpenType mit CFF-Umrissen steckt auch in FontFile2/3
                if d.starts_with(b"OTTO") {
                    let (o, l) = sfnt_tabelle(&d, b"CFF ")?;
                    let c = Cff::laden(d.get(o..o + l)?.to_vec())?;
                    let m = c.matrix;
                    (Art::Cff(c), m)
                } else {
                    let t = TrueType::laden(d)?;
                    let e = 1.0 / f32::from(t.einheiten.max(16));
                    (Art::TrueType(t), [e, 0.0, 0.0, e, 0.0, 0.0])
                }
            }
            Format::Cff => {
                if d.starts_with(b"OTTO") || d.starts_with(&[0, 1, 0, 0]) || d.starts_with(b"true") {
                    return Programm::laden(Format::TrueType, d);
                }
                let c = Cff::laden(d)?;
                let m = c.matrix;
                (Art::Cff(c), m)
            }
            Format::Type1(l1, l2) => {
                let t = Type1::laden(&d, l1, l2)?;
                let m = t.matrix;
                (Art::Type1(t), m)
            }
        };
        Some(Programm { art, matrix, cache: RefCell::new(BTreeMap::new()), punkte: Cell::new(0), nach_zeichen: RefCell::new(None) })
    }

    pub fn ist_truetype(&self) -> bool {
        matches!(self.art, Art::TrueType(_))
    }

    /// CID-Schrift im CFF (Glyphe über die CID)
    pub fn ist_cid(&self) -> bool {
        matches!(&self.art, Art::Cff(c) if c.cid)
    }

    pub fn anzahl(&self) -> u32 {
        match &self.art {
            Art::TrueType(t) => t.anzahl,
            Art::Cff(c) => c.charstrings.anzahl as u32,
            Art::Type1(t) => t.glyphen.len() as u32,
        }
    }

    /// Glyphe zu einem Namen (CFF, Type 1)
    pub fn nach_name(&self, name: &[u8]) -> Option<u32> {
        match &self.art {
            Art::TrueType(_) => None,
            Art::Cff(c) => c.nach_name(name),
            Art::Type1(t) => t.namen.get(name).copied(),
        }
    }

    /// Glyphe zu einem Zeichen: TrueType über die Unicode-Tabelle, sonst
    /// über die Glyphnamen
    pub fn nach_zeichen(&self, ch: char) -> Option<u32> {
        if let Art::TrueType(t) = &self.art {
            return t.cmap31.and_then(|o| t.cmap(o, ch as u32)).filter(|&g| g != 0);
        }
        let mut z = self.nach_zeichen.borrow_mut();
        let m = z.get_or_insert_with(|| {
            let mut m = BTreeMap::new();
            let mut eintragen = |n: &[u8], g: u32| {
                if let Some(c) = name_zeichen(n) {
                    m.entry(c).or_insert(g);
                }
            };
            match &self.art {
                Art::Cff(c) if !c.cid => {
                    for g in 1..c.charset.len() {
                        if let Some(n) = c.sid_name(c.charset[g]) {
                            eintragen(n, g as u32);
                        }
                    }
                }
                Art::Type1(t) => {
                    for (n, &g) in &t.namen {
                        eintragen(n, g);
                    }
                }
                _ => {}
            }
            m
        });
        m.get(&ch).copied()
    }

    /// Glyphe über die eingebaute Kodierung (CFF/Type 1) bzw. die
    /// Symbol-/Mac-Tabelle (TrueType)
    pub fn nach_code(&self, code: u32) -> Option<u32> {
        match &self.art {
            Art::TrueType(t) => {
                if let Some(o) = t.cmap30 {
                    for c in [code, 0xF000 | code, 0xF100 | code, 0xF200 | code] {
                        if let Some(g) = t.cmap(o, c).filter(|&g| g != 0) {
                            return Some(g);
                        }
                    }
                }
                t.cmap10.and_then(|o| t.cmap(o, code)).filter(|&g| g != 0)
            }
            Art::Cff(c) => {
                let g = *c.kodierung.get(code as usize)?;
                if g != 0 {
                    return Some(u32::from(g));
                }
                if c.standard_kodierung {
                    return standard_name(code).and_then(|n| c.nach_name(n.as_bytes()));
                }
                None
            }
            Art::Type1(t) => t.kodierung.get(code as usize).and_then(|n| n.as_ref()).and_then(|n| t.namen.get(n.as_slice()).copied()),
        }
    }

    /// Glyphe zur CID (CFF mit CID-Zeichensatz); sonst None
    pub fn nach_cid(&self, cid: u32) -> Option<u32> {
        match &self.art {
            Art::Cff(c) if c.cid => {
                if cid == 0 {
                    return Some(0);
                }
                let mut k = c.cids.borrow_mut();
                // (einzeln: `collect` sortiert vorher, das sind 4 KB Code)
                let m = k.get_or_insert_with(|| {
                    let mut m = BTreeMap::new();
                    for (g, &s) in c.charset.iter().enumerate().rev() {
                        m.insert(s, g as u32);
                    }
                    m
                });
                m.get(&u16::try_from(cid).ok()?).copied()
            }
            _ => None,
        }
    }

    /// Umriss der Glyphe im Textraum (aus dem Cache)
    pub fn umriss(&self, gid: u32) -> Option<Rc<Umriss>> {
        if let Some(u) = self.cache.borrow().get(&gid) {
            return Some(u.clone());
        }
        let roh = match &self.art {
            Art::TrueType(t) => t.glyphe(gid, 0, &mut MAX_KOMPONENTEN.clone()),
            Art::Cff(c) => c.glyphe(gid),
            Art::Type1(t) => t.glyphe(gid),
        }?;
        let [a, b, c, d, e, f] = self.matrix;
        let u: Umriss = roh
            .into_iter()
            .filter(|z| z.len() > 1)
            .map(|z| z.into_iter().map(|(x, y)| (a * x + c * y + e, b * x + d * y + f)).collect())
            .collect();
        let n: usize = u.iter().map(Vec::len).sum();
        if self.punkte.get() + n > CACHE_PUNKTE {
            self.cache.borrow_mut().clear();
            self.punkte.set(0);
        }
        self.punkte.set(self.punkte.get() + n);
        let u = Rc::new(u);
        self.cache.borrow_mut().insert(gid, u.clone());
        Some(u)
    }
}

// ------------------------------------------------------------ Kurven

/// Linienzüge aufbauen (Glyphenraum)
#[derive(Default)]
struct Zug {
    z: Vec<Vec<(f32, f32)>>,
    x: f32,
    y: f32,
    offen: bool,
    /// Z20: Punkte bisher (Obergrenze MAX_ZUG_PUNKTE)
    n: usize,
}

/// Z20: höchstens so viele Punkte je Glyphe. Eine präparierte Schrift
/// (20 000 Kurven zu je 24 Punkten, mal Teilglyphen) belegte sonst
/// Megabytes und Sekunden je Zeichen; darüber bleibt die Glyphe gekürzt.
const MAX_ZUG_PUNKTE: usize = 50_000;

impl Zug {
    fn bewegen(&mut self, x: f32, y: f32) {
        self.schliessen();
        self.x = x;
        self.y = y;
    }
    fn anfangen(&mut self) {
        if !self.offen {
            self.z.push(vec![(self.x, self.y)]);
            self.offen = true;
        }
    }
    fn linie(&mut self, x: f32, y: f32) {
        self.anfangen();
        if self.n < MAX_ZUG_PUNKTE
            && let Some(t) = self.z.last_mut()
        {
            t.push((x, y));
            self.n += 1;
        }
        self.x = x;
        self.y = y;
    }
    fn kubisch(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) {
        self.anfangen();
        let (x0, y0) = (self.x, self.y);
        let laenge = ((x1 - x0).hypot(y1 - y0) + (x2 - x1).hypot(y2 - y1) + (x3 - x2).hypot(y3 - y2)) / 40.0;
        let n = (laenge.ceil() as usize).clamp(2, 24);
        if self.n < MAX_ZUG_PUNKTE
            && let Some(t) = self.z.last_mut()
        {
            self.n += n;
            for i in 1..=n {
                let s = i as f32 / n as f32;
                let r = 1.0 - s;
                let (a, b, c, d) = (r * r * r, 3.0 * r * r * s, 3.0 * r * s * s, s * s * s);
                t.push((a * x0 + b * x1 + c * x2 + d * x3, a * y0 + b * y1 + c * y2 + d * y3));
            }
        }
        self.x = x3;
        self.y = y3;
    }
    fn quadratisch(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        let (x0, y0) = (self.x, self.y);
        self.kubisch(x0 + 2.0 / 3.0 * (x1 - x0), y0 + 2.0 / 3.0 * (y1 - y0), x2 + 2.0 / 3.0 * (x1 - x2), y2 + 2.0 / 3.0 * (y1 - y2), x2, y2);
    }
    fn schliessen(&mut self) {
        if self.offen
            && let Some(t) = self.z.last_mut()
            && let (Some(&a), Some(&b)) = (t.first(), t.last())
            && a != b
        {
            t.push(a);
        }
        self.offen = false;
    }
    fn fertig(mut self) -> Vec<Vec<(f32, f32)>> {
        self.schliessen();
        self.z
    }
}

// ------------------------------------------------------------ TrueType

/// (Anfang, Länge) einer Tabelle, nie über das Ende der Datei hinaus.
fn sfnt_tabelle(d: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let n = usize::from(u16_an(d, 4)?);
    (0..n.min(64)).find_map(|i| {
        let r = 12 + i * 16;
        (d.get(r..r + 4)? == tag).then(|| Some((u32_an(d, r + 8)? as usize, u32_an(d, r + 12)? as usize)))?
    })
    .and_then(|(o, l)| Some((o, l.min(d.len().checked_sub(o)?))))
}

struct TrueType {
    d: Vec<u8>,
    einheiten: u16,
    lang: bool,
    loca: usize,
    glyf: (usize, usize),
    anzahl: u32,
    cmap31: Option<usize>,
    cmap30: Option<usize>,
    cmap10: Option<usize>,
}

impl TrueType {
    fn laden(d: Vec<u8>) -> Option<TrueType> {
        let (head, _) = sfnt_tabelle(&d, b"head")?;
        let (loca, _) = sfnt_tabelle(&d, b"loca")?;
        let glyf = sfnt_tabelle(&d, b"glyf")?;
        let anzahl = sfnt_tabelle(&d, b"maxp").and_then(|(m, _)| u16_an(&d, m + 4)).map_or(0, u32::from);
        let mut t = TrueType {
            einheiten: u16_an(&d, head + 18)?,
            lang: i16_an(&d, head + 50)? != 0,
            loca,
            glyf,
            anzahl,
            cmap31: None,
            cmap30: None,
            cmap10: None,
            d: Vec::new(),
        };
        if let Some((c, _)) = sfnt_tabelle(&d, b"cmap") {
            let n = usize::from(u16_an(&d, c + 2).unwrap_or(0));
            for i in 0..n.min(32) {
                let r = c + 4 + i * 8;
                let (Some(p), Some(e), Some(o)) = (u16_an(&d, r), u16_an(&d, r + 2), u32_an(&d, r + 4)) else { break };
                let o = c + (o as usize).min(d.len());
                match (p, e) {
                    (3, 1) | (3, 10) | (0, _) if t.cmap31.is_none() => t.cmap31 = Some(o),
                    (3, 0) => t.cmap30 = Some(o),
                    (1, 0) => t.cmap10 = Some(o),
                    _ => {}
                }
            }
        }
        t.d = d;
        Some(t)
    }

    /// Glyphe zu einem Code aus der cmap-Untertabelle bei `o`
    fn cmap(&self, o: usize, c: u32) -> Option<u32> {
        let d = &self.d;
        match u16_an(d, o)? {
            0 => (c < 256).then(|| d.get(o + 6 + c as usize).map(|&g| u32::from(g)))?,
            4 => {
                let n = usize::from(u16_an(d, o + 6)? / 2);
                if c > 0xFFFF {
                    return None;
                }
                let ende = o + 14;
                let anfang = ende + n * 2 + 2;
                let delta = anfang + n * 2;
                let bereich = delta + n * 2;
                // Segment mit endCode ≥ c (aufsteigend sortiert)
                let (mut lo, mut hi) = (0usize, n);
                while lo < hi {
                    let m = (lo + hi) / 2;
                    if u32::from(u16_an(d, ende + m * 2)?) < c {
                        lo = m + 1;
                    } else {
                        hi = m;
                    }
                }
                let i = lo;
                if i >= n || u32::from(u16_an(d, anfang + i * 2)?) > c {
                    return None;
                }
                let r = usize::from(u16_an(d, bereich + i * 2)?);
                let dl = u16_an(d, delta + i * 2)?;
                if r == 0 {
                    return Some(u32::from((c as u16).wrapping_add(dl)));
                }
                let p = bereich + i * 2 + r + (c - u32::from(u16_an(d, anfang + i * 2)?)) as usize * 2;
                let g = u16_an(d, p)?;
                Some(if g == 0 { 0 } else { u32::from(g.wrapping_add(dl)) })
            }
            6 => {
                let erste = u32::from(u16_an(d, o + 6)?);
                let n = u32::from(u16_an(d, o + 8)?);
                (c >= erste && c < erste + n).then(|| u16_an(d, o + 10 + (c - erste) as usize * 2).map(u32::from))?
            }
            12 => {
                let n = u32_an(d, o + 12)? as usize;
                (0..n.min(100_000)).find_map(|i| {
                    let r = o + 16 + i * 12;
                    let (a, b, g) = (u32_an(d, r)?, u32_an(d, r + 4)?, u32_an(d, r + 8)?);
                    (c >= a && c <= b).then(|| g.wrapping_add(c - a))
                })
            }
            _ => None,
        }
    }

    fn ort(&self, gid: u32) -> Option<(usize, usize)> {
        let d = &self.d;
        let gid = gid.min(0xFFFF);
        let (a, b) = if self.lang {
            (u32_an(d, self.loca + gid as usize * 4)? as usize, u32_an(d, self.loca + gid as usize * 4 + 4)? as usize)
        } else {
            (usize::from(u16_an(d, self.loca + gid as usize * 2)?) * 2, usize::from(u16_an(d, self.loca + gid as usize * 2 + 2)?) * 2)
        };
        (b >= a && b <= self.glyf.1).then(|| (self.glyf.0 + a, b - a))
    }

    fn glyphe(&self, gid: u32, tiefe: u32, budget: &mut u32) -> Option<Vec<Vec<(f32, f32)>>> {
        if tiefe > MAX_TIEFE || *budget == 0 || (self.anzahl > 0 && gid >= self.anzahl) {
            return None;
        }
        *budget -= 1;
        let (o, l) = self.ort(gid)?;
        if l == 0 {
            return Some(Vec::new());
        }
        let d = self.d.get(o..o + l)?;
        let konturen = i16_an(d, 0)?;
        if konturen < 0 {
            return self.zusammengesetzt(d, tiefe, budget);
        }
        let n = konturen as usize;
        let mut enden = Vec::with_capacity(n);
        for i in 0..n {
            enden.push(usize::from(u16_an(d, 10 + i * 2)?));
        }
        let punkte = enden.last().map_or(0, |&e| e + 1);
        if punkte > 20_000 {
            return None;
        }
        let mut p = 10 + n * 2;
        p += 2 + usize::from(u16_an(d, p)?);
        let mut flags = Vec::with_capacity(punkte);
        while flags.len() < punkte {
            let f = *d.get(p)?;
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let r = *d.get(p)?;
                p += 1;
                for _ in 0..r {
                    flags.push(f);
                }
            }
        }
        flags.truncate(punkte);
        let mut lesen = |kurz: u8, gleich: u8| -> Option<Vec<i32>> {
            let mut v = Vec::with_capacity(punkte);
            let mut w = 0i32;
            for &f in &flags {
                if f & kurz != 0 {
                    let b = i32::from(*d.get(p)?);
                    p += 1;
                    w += if f & gleich != 0 { b } else { -b };
                } else if f & gleich == 0 {
                    w += i32::from(i16_an(d, p)?);
                    p += 2;
                }
                v.push(w);
            }
            Some(v)
        };
        let xs = lesen(2, 16)?;
        let ys = lesen(4, 32)?;
        let mut zug = Zug::default();
        let mut a = 0;
        for &e in &enden {
            if e < a || e >= punkte {
                return None;
            }
            let k: Vec<(f32, f32, bool)> = (a..=e).map(|i| (xs[i] as f32, ys[i] as f32, flags[i] & 1 != 0)).collect();
            a = e + 1;
            if k.len() < 2 {
                continue;
            }
            // Anfang: ein Punkt auf der Kurve (sonst Mitte zweier Kontrollpunkte)
            let s = k.iter().position(|q| q.2);
            let start = match s {
                Some(i) => (k[i].0, k[i].1),
                None => ((k[0].0 + k[k.len() - 1].0) / 2.0, (k[0].1 + k[k.len() - 1].1) / 2.0),
            };
            let erst = s.map_or(0, |i| i + 1);
            zug.bewegen(start.0, start.1);
            let mut kontroll: Option<(f32, f32)> = None;
            for j in 0..k.len() {
                let q = k[(erst + j) % k.len()];
                if q.2 {
                    match kontroll.take() {
                        Some(c) => zug.quadratisch(c.0, c.1, q.0, q.1),
                        None => zug.linie(q.0, q.1),
                    }
                } else if let Some(c) = kontroll {
                    let m = ((c.0 + q.0) / 2.0, (c.1 + q.1) / 2.0);
                    zug.quadratisch(c.0, c.1, m.0, m.1);
                    kontroll = Some((q.0, q.1));
                } else {
                    kontroll = Some((q.0, q.1));
                }
            }
            match kontroll {
                Some(c) => zug.quadratisch(c.0, c.1, start.0, start.1),
                None => zug.linie(start.0, start.1),
            }
            zug.schliessen();
        }
        Some(zug.fertig())
    }

    fn zusammengesetzt(&self, d: &[u8], tiefe: u32, budget: &mut u32) -> Option<Vec<Vec<(f32, f32)>>> {
        let f2 = |i: usize| i16_an(d, i).map(|v| f32::from(v) / 16384.0);
        let mut p = 10;
        let mut aus = Vec::new();
        // Z20: Punkte aller Teile zusammen (Obergrenze MAX_ZUG_PUNKTE)
        let mut punkte = 0usize;
        for _ in 0..64 {
            let flags = u16_an(d, p)?;
            let gid = u32::from(u16_an(d, p + 2)?);
            p += 4;
            let (e, f) = if flags & 1 != 0 {
                let v = (f32::from(i16_an(d, p)?), f32::from(i16_an(d, p + 2)?));
                p += 4;
                v
            } else {
                let v = (f32::from(*d.get(p)? as i8), f32::from(*d.get(p + 1)? as i8));
                p += 2;
                v
            };
            // Punkte statt Versatz (ARGS_ARE_XY_VALUES fehlt): ohne Versatz
            let (e, f) = if flags & 2 != 0 { (e, f) } else { (0.0, 0.0) };
            let (mut a, mut b, mut c, mut dd) = (1.0, 0.0, 0.0, 1.0);
            if flags & 8 != 0 {
                a = f2(p)?;
                dd = a;
                p += 2;
            } else if flags & 0x40 != 0 {
                a = f2(p)?;
                dd = f2(p + 2)?;
                p += 4;
            } else if flags & 0x80 != 0 {
                a = f2(p)?;
                b = f2(p + 2)?;
                c = f2(p + 4)?;
                dd = f2(p + 6)?;
                p += 8;
            }
            if let Some(teil) = self.glyphe(gid, tiefe + 1, budget) {
                for z in teil {
                    punkte += z.len();
                    aus.push(z.into_iter().map(|(x, y)| (a * x + c * y + e, b * x + dd * y + f)).collect());
                }
            }
            if flags & 0x20 == 0 || punkte > MAX_ZUG_PUNKTE {
                break;
            }
        }
        Some(aus)
    }
}

// ------------------------------------------------------------ CFF

#[derive(Clone, Copy, Default)]
struct Index {
    anzahl: usize,
    groesse: usize,
    versatz: usize,
    daten: usize,
}

impl Index {
    /// INDEX bei `o`; Ende (nächstes Byte) dazu
    fn lesen(d: &[u8], o: usize) -> Option<(Index, usize)> {
        let anzahl = usize::from(u16_an(d, o)?);
        if anzahl == 0 {
            return Some((Index::default(), o + 2));
        }
        let groesse = usize::from(*d.get(o + 2)?);
        if !(1..=4).contains(&groesse) {
            return None;
        }
        let versatz = o + 3;
        let daten = versatz + (anzahl + 1) * groesse - 1;
        let i = Index { anzahl, groesse, versatz, daten };
        let ende = daten + i.wert(d, anzahl)?;
        Some((i, ende))
    }
    fn wert(&self, d: &[u8], k: usize) -> Option<usize> {
        let p = self.versatz + k * self.groesse;
        let mut v = 0usize;
        for j in 0..self.groesse {
            v = v << 8 | usize::from(*d.get(p + j)?);
        }
        Some(v)
    }
    fn teil<'a>(&self, d: &'a [u8], k: usize) -> Option<&'a [u8]> {
        if k >= self.anzahl {
            return None;
        }
        let (a, b) = (self.wert(d, k)?, self.wert(d, k + 1)?);
        d.get(self.daten + a..self.daten + b)
    }
}

/// DICT: Operator → Operanden
fn dict_lesen(d: &[u8]) -> BTreeMap<u16, Vec<f64>> {
    let mut m = BTreeMap::new();
    let mut ops: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let b = d[i];
        match b {
            0..=21 => {
                let op = if b == 12 {
                    i += 1;
                    1200 + u16::from(*d.get(i).unwrap_or(&0))
                } else {
                    u16::from(b)
                };
                m.insert(op, std::mem::take(&mut ops));
                i += 1;
            }
            28 => {
                ops.push(f64::from(i16_an(d, i + 1).unwrap_or(0)));
                i += 3;
            }
            29 => {
                ops.push(f64::from(u32_an(d, i + 1).unwrap_or(0) as i32));
                i += 5;
            }
            30 => {
                let mut s = String::new();
                i += 1;
                'zahl: while i < d.len() {
                    for n in [d[i] >> 4, d[i] & 15] {
                        match n {
                            0..=9 => s.push((b'0' + n) as char),
                            0xA => s.push('.'),
                            0xB => s.push('E'),
                            0xC => s.push_str("E-"),
                            0xE => s.push('-'),
                            0xF => {
                                i += 1;
                                break 'zahl;
                            }
                            _ => {}
                        }
                    }
                    i += 1;
                }
                ops.push(kern::zahl::lesen(&s).unwrap_or(0.0));
            }
            32..=246 => {
                ops.push(f64::from(b) - 139.0);
                i += 1;
            }
            247..=250 => {
                ops.push((f64::from(b) - 247.0) * 256.0 + f64::from(*d.get(i + 1).unwrap_or(&0)) + 108.0);
                i += 2;
            }
            251..=254 => {
                ops.push(-(f64::from(b) - 251.0) * 256.0 - f64::from(*d.get(i + 1).unwrap_or(&0)) - 108.0);
                i += 2;
            }
            _ => i += 1,
        }
    }
    m
}

fn erster(m: &BTreeMap<u16, Vec<f64>>, op: u16) -> Option<usize> {
    m.get(&op).and_then(|v| v.first()).map(|&v| v.max(0.0) as usize)
}

struct Cff {
    d: Vec<u8>,
    charstrings: Index,
    gsubrs: Index,
    lsubrs: Index,
    strings: Index,
    cid: bool,
    /// je Glyphe: SID (bzw. CID bei CID-Schriften)
    charset: Vec<u16>,
    /// Code → Glyphe (eingebaute Kodierung, 0 = keine)
    kodierung: Vec<u16>,
    standard_kodierung: bool,
    /// CID: lokale Unterprogramme je Font-DICT und Auswahl je Glyphe
    fd_subrs: Vec<Index>,
    fd_wahl: Vec<u8>,
    matrix: [f32; 6],
    namen: RefCell<Option<BTreeMap<Vec<u8>, u32>>>,
    cids: RefCell<Option<BTreeMap<u16, u32>>>,
}

impl Cff {
    fn laden(d: Vec<u8>) -> Option<Cff> {
        let kopf = usize::from(*d.get(2)?);
        let (_, nach_namen) = Index::lesen(&d, kopf)?;
        let (top, nach_top) = Index::lesen(&d, nach_namen)?;
        let (strings, nach_strings) = Index::lesen(&d, nach_top)?;
        let (gsubrs, _) = Index::lesen(&d, nach_strings)?;
        let t = dict_lesen(top.teil(&d, 0)?);
        let (charstrings, _) = Index::lesen(&d, erster(&t, 17)?)?;
        let n = charstrings.anzahl;
        if n == 0 {
            return None;
        }
        let cid = t.contains_key(&1230);
        let mut matrix = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
        if let Some(m) = t.get(&1207)
            && m.len() == 6
        {
            for (z, &v) in matrix.iter_mut().zip(m) {
                *z = v as f32;
            }
        }
        let private = |dm: &BTreeMap<u16, Vec<f64>>| -> Index {
            let p = dm.get(&18).filter(|v| v.len() == 2).map(|v| (v[0].max(0.0) as usize, v[1].max(0.0) as usize));
            let Some((l, o)) = p else { return Index::default() };
            let Some(pd) = d.get(o..o + l) else { return Index::default() };
            let pm = dict_lesen(pd);
            erster(&pm, 19).and_then(|s| Index::lesen(&d, o + s)).map_or(Index::default(), |(i, _)| i)
        };
        let lsubrs = private(&t);
        // Zeichensatz: Glyphe → SID/CID
        let mut charset = vec![0u16; n];
        match erster(&t, 15).unwrap_or(0) {
            0 => {
                for (g, s) in charset.iter_mut().enumerate() {
                    *s = g.min(228) as u16;
                }
            }
            1 | 2 => {}
            o => {
                let fmt = *d.get(o)?;
                let mut p = o + 1;
                let mut g = 1;
                while g < n {
                    match fmt {
                        0 => {
                            charset[g] = u16_an(&d, p)?;
                            p += 2;
                            g += 1;
                        }
                        1 | 2 => {
                            let erst = u16_an(&d, p)?;
                            let rest = if fmt == 1 { usize::from(*d.get(p + 2)?) } else { usize::from(u16_an(&d, p + 2)?) };
                            p += if fmt == 1 { 3 } else { 4 };
                            for k in 0..=rest {
                                if g >= n {
                                    break;
                                }
                                charset[g] = erst.wrapping_add(k as u16);
                                g += 1;
                            }
                        }
                        _ => return None,
                    }
                }
            }
        }
        // eingebaute Kodierung
        let mut kodierung = vec![0u16; 256];
        let mut standard_kodierung = false;
        if !cid {
            match erster(&t, 16).unwrap_or(0) {
                0 => standard_kodierung = true,
                1 => {}
                o => {
                    let fmt = *d.get(o)?;
                    let mut p = o + 1;
                    match fmt & 0x7F {
                        0 => {
                            let k = usize::from(*d.get(p)?);
                            p += 1;
                            for g in 1..=k {
                                let c = usize::from(*d.get(p)?);
                                p += 1;
                                if g < n {
                                    kodierung[c] = g as u16;
                                }
                            }
                        }
                        1 => {
                            let r = usize::from(*d.get(p)?);
                            p += 1;
                            let mut g = 1;
                            for _ in 0..r {
                                let erst = usize::from(*d.get(p)?);
                                let rest = usize::from(*d.get(p + 1)?);
                                p += 2;
                                for k in 0..=rest {
                                    if erst + k < 256 && g < n {
                                        kodierung[erst + k] = g as u16;
                                    }
                                    g += 1;
                                }
                            }
                        }
                        _ => {}
                    }
                    // Ergänzungen: Code → SID
                    if fmt & 0x80 != 0 {
                        let k = usize::from(*d.get(p)?);
                        p += 1;
                        for _ in 0..k {
                            let c = usize::from(*d.get(p)?);
                            let sid = u16_an(&d, p + 1)?;
                            p += 3;
                            if let Some(g) = charset.iter().position(|&s| s == sid) {
                                kodierung[c] = g as u16;
                            }
                        }
                    }
                }
            }
        }
        // CID: Font-DICTs mit eigenen Unterprogrammen
        let mut fd_subrs = Vec::new();
        let mut fd_wahl = Vec::new();
        if cid {
            if let Some((fda, _)) = erster(&t, 1236).and_then(|o| Index::lesen(&d, o)) {
                for k in 0..fda.anzahl.min(256) {
                    fd_subrs.push(fda.teil(&d, k).map_or(Index::default(), |fd| private(&dict_lesen(fd))));
                }
            }
            if let Some(o) = erster(&t, 1237) {
                fd_wahl = vec![0u8; n];
                match *d.get(o)? {
                    0 => {
                        for (g, w) in fd_wahl.iter_mut().enumerate() {
                            *w = *d.get(o + 1 + g)?;
                        }
                    }
                    3 => {
                        let r = usize::from(u16_an(&d, o + 1)?);
                        // Z20: die Bereiche müssen aufsteigen – sonst füllten
                        // 65 535 Bereiche je 65 535 Einträge (Milliarden Schritte)
                        let mut ende = 0usize;
                        for k in 0..r {
                            let p = o + 3 + k * 3;
                            let (a, fd) = (usize::from(u16_an(&d, p)?), *d.get(p + 2)?);
                            let b = usize::from(u16_an(&d, p + 3)?);
                            if a < ende || b <= a {
                                break;
                            }
                            ende = b;
                            for w in fd_wahl.iter_mut().take(b.min(n)).skip(a) {
                                *w = fd;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Some(Cff {
            d,
            charstrings,
            gsubrs,
            lsubrs,
            strings,
            cid,
            charset,
            kodierung,
            standard_kodierung,
            fd_subrs,
            fd_wahl,
            matrix,
            namen: RefCell::new(None),
            cids: RefCell::new(None),
        })
    }

    fn sid_name(&self, sid: u16) -> Option<&[u8]> {
        if sid < 391 {
            return standard_sid(sid).map(str::as_bytes);
        }
        self.strings.teil(&self.d, usize::from(sid) - 391)
    }

    fn nach_name(&self, name: &[u8]) -> Option<u32> {
        if self.cid {
            return None;
        }
        let mut n = self.namen.borrow_mut();
        let m = n.get_or_insert_with(|| {
            let mut m = BTreeMap::new();
            for (g, &s) in self.charset.iter().enumerate() {
                if let Some(n) = self.sid_name(s) {
                    m.insert(n.to_vec(), g as u32);
                }
            }
            m
        });
        m.get(name).copied()
    }

    fn glyphe(&self, gid: u32) -> Option<Vec<Vec<(f32, f32)>>> {
        self.glyphe_ebene(gid, false)
    }

    /// `teil`: Grundzeichen oder Akzent eines seac – darin kein weiteres
    /// seac (sonst endlose Rekursion bei einer Glyphe, die sich selbst nennt)
    fn glyphe_ebene(&self, gid: u32, teil: bool) -> Option<Vec<Vec<(f32, f32)>>> {
        let cs = self.charstrings.teil(&self.d, gid as usize)?;
        let lsubrs = if self.cid {
            let fd = usize::from(*self.fd_wahl.get(gid as usize).unwrap_or(&0));
            self.fd_subrs.get(fd).copied().unwrap_or_default()
        } else {
            self.lsubrs
        };
        let mut t = Type2 { cff: self, lsubrs, stapel: Vec::new(), zug: Zug::default(), staemme: 0, breite: false, schritte: 0, ende: false, teil };
        t.ausfuehren(cs, 0)?;
        Some(t.zug.fertig())
    }

    /// Glyphe über einen Code der Standardkodierung (seac/endchar)
    fn standard_glyphe(&self, code: u32) -> Option<u32> {
        let n = standard_name(code)?;
        if self.cid {
            return None;
        }
        self.nach_name(n.as_bytes())
    }
}

fn bias(i: &Index) -> i32 {
    if i.anzahl < 1240 {
        107
    } else if i.anzahl < 33900 {
        1131
    } else {
        32768
    }
}

struct Type2<'a> {
    cff: &'a Cff,
    lsubrs: Index,
    stapel: Vec<f32>,
    zug: Zug,
    staemme: usize,
    breite: bool,
    schritte: u32,
    ende: bool,
    /// Teil eines seac (darin kein weiteres seac)
    teil: bool,
}

impl Type2<'_> {
    /// Breite (erstes Argument des ersten Operators) entfernen
    fn breite_weg(&mut self, hat: bool) {
        if !self.breite {
            self.breite = true;
            if hat && !self.stapel.is_empty() {
                self.stapel.remove(0);
            }
        }
    }

    fn rel(&mut self, dx: f32, dy: f32) {
        let (x, y) = (self.zug.x + dx, self.zug.y + dy);
        self.zug.linie(x, y);
    }

    fn kurve(&mut self, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        let (x1, y1) = (self.zug.x + a, self.zug.y + b);
        let (x2, y2) = (x1 + c, y1 + d);
        let (x3, y3) = (x2 + e, y2 + f);
        self.zug.kubisch(x1, y1, x2, y2, x3, y3);
    }

    fn ausfuehren(&mut self, cs: &[u8], tiefe: u32) -> Option<()> {
        if tiefe > MAX_TIEFE {
            return None;
        }
        let mut i = 0;
        while i < cs.len() && !self.ende {
            self.schritte += 1;
            if self.schritte > MAX_SCHRITTE {
                return None;
            }
            let b = cs[i];
            i += 1;
            if b >= 32 || b == 28 {
                let v = match b {
                    28 => {
                        let v = f32::from(i16_an(cs, i)?);
                        i += 2;
                        v
                    }
                    32..=246 => f32::from(b) - 139.0,
                    247..=250 => {
                        let v = (f32::from(b) - 247.0) * 256.0 + f32::from(*cs.get(i)?) + 108.0;
                        i += 1;
                        v
                    }
                    251..=254 => {
                        let v = -(f32::from(b) - 251.0) * 256.0 - f32::from(*cs.get(i)?) - 108.0;
                        i += 1;
                        v
                    }
                    _ => {
                        let v = u32_an(cs, i)? as i32 as f32 / 65536.0;
                        i += 4;
                        v
                    }
                };
                if self.stapel.len() < 48 {
                    self.stapel.push(v);
                }
                continue;
            }
            match b {
                1 | 3 | 18 | 23 => {
                    self.breite_weg(self.stapel.len() % 2 == 1);
                    self.staemme += self.stapel.len() / 2;
                    self.stapel.clear();
                }
                19 | 20 => {
                    self.breite_weg(self.stapel.len() % 2 == 1);
                    self.staemme += self.stapel.len() / 2;
                    self.stapel.clear();
                    i += self.staemme.div_ceil(8);
                }
                21 => {
                    self.breite_weg(self.stapel.len() > 2);
                    let n = self.stapel.len();
                    if n >= 2 {
                        let (x, y) = (self.zug.x + self.stapel[n - 2], self.zug.y + self.stapel[n - 1]);
                        self.zug.bewegen(x, y);
                    }
                    self.stapel.clear();
                }
                22 | 4 => {
                    self.breite_weg(self.stapel.len() > 1);
                    if let Some(&v) = self.stapel.last() {
                        let (x, y) = if b == 22 { (self.zug.x + v, self.zug.y) } else { (self.zug.x, self.zug.y + v) };
                        self.zug.bewegen(x, y);
                    }
                    self.stapel.clear();
                }
                5 => {
                    let s = std::mem::take(&mut self.stapel);
                    for p in s.chunks_exact(2) {
                        self.rel(p[0], p[1]);
                    }
                }
                6 | 7 => {
                    let s = std::mem::take(&mut self.stapel);
                    let mut waagrecht = b == 6;
                    for &v in &s {
                        if waagrecht { self.rel(v, 0.0) } else { self.rel(0.0, v) }
                        waagrecht = !waagrecht;
                    }
                }
                8 => {
                    let s = std::mem::take(&mut self.stapel);
                    for p in s.chunks_exact(6) {
                        self.kurve(p[0], p[1], p[2], p[3], p[4], p[5]);
                    }
                }
                24 => {
                    let s = std::mem::take(&mut self.stapel);
                    if s.len() >= 8 {
                        let (k, l) = s.split_at(s.len() - 2);
                        for p in k.chunks_exact(6) {
                            self.kurve(p[0], p[1], p[2], p[3], p[4], p[5]);
                        }
                        self.rel(l[0], l[1]);
                    }
                }
                25 => {
                    let s = std::mem::take(&mut self.stapel);
                    if s.len() >= 8 {
                        let (l, k) = s.split_at(s.len() - 6);
                        for p in l.chunks_exact(2) {
                            self.rel(p[0], p[1]);
                        }
                        self.kurve(k[0], k[1], k[2], k[3], k[4], k[5]);
                    }
                }
                26 => {
                    let mut s = std::mem::take(&mut self.stapel);
                    let mut dx1 = 0.0;
                    if s.len() % 4 == 1 {
                        dx1 = s.remove(0);
                    }
                    for p in s.chunks_exact(4) {
                        self.kurve(dx1, p[0], p[1], p[2], 0.0, p[3]);
                        dx1 = 0.0;
                    }
                }
                27 => {
                    let mut s = std::mem::take(&mut self.stapel);
                    let mut dy1 = 0.0;
                    if s.len() % 4 == 1 {
                        dy1 = s.remove(0);
                    }
                    for p in s.chunks_exact(4) {
                        self.kurve(p[0], dy1, p[1], p[2], p[3], 0.0);
                        dy1 = 0.0;
                    }
                }
                30 | 31 => {
                    let s = std::mem::take(&mut self.stapel);
                    let mut senkrecht = b == 30;
                    let mut k = 0;
                    while k + 4 <= s.len() {
                        let letzte = if s.len() - k == 5 { s[k + 4] } else { 0.0 };
                        if senkrecht {
                            self.kurve(0.0, s[k], s[k + 1], s[k + 2], s[k + 3], letzte);
                        } else {
                            self.kurve(s[k], 0.0, s[k + 1], s[k + 2], letzte, s[k + 3]);
                        }
                        senkrecht = !senkrecht;
                        k += 4;
                    }
                }
                10 | 29 => {
                    let n = self.stapel.pop()? as i32;
                    let idx = if b == 10 { self.lsubrs } else { self.cff.gsubrs };
                    let sub = idx.teil(&self.cff.d, (n + bias(&idx)).max(0) as usize)?;
                    self.ausfuehren(sub, tiefe + 1)?;
                }
                11 => return Some(()),
                14 => {
                    let n = self.stapel.len();
                    self.breite_weg(n == 1 || n == 5);
                    if self.stapel.len() == 4 {
                        // seac: Grundzeichen und Akzent (Standardkodierung)
                        let s = std::mem::take(&mut self.stapel);
                        self.zug.schliessen();
                        for (code, dx, dy) in [(s[2] as u32, 0.0, 0.0), (s[3] as u32, s[0], s[1])] {
                            if let Some(g) = self.cff.standard_glyphe(code)
                                && !self.teil
                                && let Some(z) = self.cff.glyphe_ebene(g, true)
                            {
                                for t in z {
                                    self.zug.z.push(t.into_iter().map(|(x, y)| (x + dx, y + dy)).collect());
                                }
                            }
                        }
                    }
                    self.zug.schliessen();
                    self.ende = true;
                    return Some(());
                }
                12 => {
                    let e = *cs.get(i)?;
                    i += 1;
                    let s = std::mem::take(&mut self.stapel);
                    match e {
                        34 if s.len() >= 7 => {
                            let y0 = self.zug.y;
                            self.kurve(s[0], 0.0, s[1], s[2], s[3], 0.0);
                            let dy = y0 - self.zug.y;
                            self.kurve(s[4], 0.0, s[5], dy, s[6], 0.0);
                        }
                        35 if s.len() >= 12 => {
                            self.kurve(s[0], s[1], s[2], s[3], s[4], s[5]);
                            self.kurve(s[6], s[7], s[8], s[9], s[10], s[11]);
                        }
                        36 if s.len() >= 9 => {
                            let y0 = self.zug.y;
                            self.kurve(s[0], s[1], s[2], s[3], s[4], 0.0);
                            let dy = y0 - (self.zug.y + s[7]);
                            self.kurve(s[5], 0.0, s[6], s[7], s[8], dy);
                        }
                        37 if s.len() >= 11 => {
                            let (x0, y0) = (self.zug.x, self.zug.y);
                            let dx: f32 = s[0] + s[2] + s[4] + s[6] + s[8];
                            let dy: f32 = s[1] + s[3] + s[5] + s[7] + s[9];
                            self.kurve(s[0], s[1], s[2], s[3], s[4], s[5]);
                            let (x6, y6) = if dx.abs() > dy.abs() { (x0 + dx + s[10], y0) } else { (x0, y0 + dy + s[10]) };
                            let (x4, y4) = (self.zug.x + s[6], self.zug.y + s[7]);
                            let (x5, y5) = (x4 + s[8], y4 + s[9]);
                            self.zug.kubisch(x4, y4, x5, y5, x6, y6);
                        }
                        // Rechnen (selten in Schriften)
                        9 => self.stapel = s.iter().take(s.len().saturating_sub(1)).copied().chain(s.last().map(|v| v.abs())).collect(),
                        10 | 11 | 12 | 24 if s.len() >= 2 => {
                            let (a, bb) = (s[s.len() - 2], s[s.len() - 1]);
                            let r = match e {
                                10 => a + bb,
                                11 => a - bb,
                                12 => if bb != 0.0 { a / bb } else { 0.0 },
                                _ => a * bb,
                            };
                            self.stapel = s[..s.len() - 2].to_vec();
                            self.stapel.push(r);
                        }
                        14 if !s.is_empty() => {
                            self.stapel = s;
                            if let Some(v) = self.stapel.last_mut() {
                                *v = -*v;
                            }
                        }
                        18 if !s.is_empty() => self.stapel = s[..s.len() - 1].to_vec(),
                        27 if !s.is_empty() => {
                            self.stapel = s;
                            let v = *self.stapel.last()?;
                            self.stapel.push(v);
                        }
                        28 if s.len() >= 2 => {
                            self.stapel = s;
                            let n = self.stapel.len();
                            self.stapel.swap(n - 1, n - 2);
                        }
                        _ => {}
                    }
                }
                _ => self.stapel.clear(),
            }
        }
        Some(())
    }
}

// ------------------------------------------------------------ Type 1

struct Type1 {
    glyphen: Vec<Vec<u8>>,
    namen: BTreeMap<Vec<u8>, u32>,
    subrs: Vec<Vec<u8>>,
    kodierung: Vec<Option<Vec<u8>>>,
    matrix: [f32; 6],
}

fn entschluesseln(d: &[u8], mut r: u16, weg: usize) -> Vec<u8> {
    let mut aus = Vec::with_capacity(d.len());
    for &c in d {
        aus.push(c ^ (r >> 8) as u8);
        r = u16::from(c).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
    }
    aus.drain(..weg.min(aus.len()));
    aus
}

/// nächstes Wort ab `i` (Leerraum überspringen): (Anfang, Ende)
fn wort(d: &[u8], mut i: usize) -> Option<(usize, usize)> {
    while i < d.len() && (d[i].is_ascii_whitespace() || d[i] == 0) {
        i += 1;
    }
    if i >= d.len() {
        return None;
    }
    let a = i;
    if matches!(d[i], b'[' | b']' | b'{' | b'}') {
        return Some((a, a + 1));
    }
    i += 1;
    while i < d.len() && !d[i].is_ascii_whitespace() && !matches!(d[i], b'/' | b'[' | b']' | b'{' | b'}' | b'(' | b'<') {
        i += 1;
    }
    Some((a, i))
}

fn suchen(d: &[u8], muster: &[u8], ab: usize) -> Option<usize> {
    d.get(ab..)?.windows(muster.len()).position(|w| w == muster).map(|p| p + ab)
}

fn zahl_text(w: &[u8]) -> Option<f64> {
    kern::zahl::lesen(std::str::from_utf8(w).ok()?)
}

impl Type1 {
    fn laden(d: &[u8], l1: usize, l2: usize) -> Option<Type1> {
        let l1 = if l1 > 0 && l1 < d.len() { l1 } else { suchen(d, b"eexec", 0)? + 5 };
        let klar = &d[..l1];
        let mut geheim = &d[l1..(if l2 > 0 { l1.saturating_add(l2).min(d.len()) } else { d.len() })];
        while let Some((&c, rest)) = geheim.split_first()
            && c.is_ascii_whitespace()
        {
            geheim = rest;
        }
        // hexadezimal oder binär
        let roh: Vec<u8> = if geheim.len() >= 4 && geheim[..4].iter().all(u8::is_ascii_hexdigit) {
            let h: Vec<u8> = geheim.iter().filter(|c| c.is_ascii_hexdigit()).map(|&c| (c as char).to_digit(16).unwrap_or(0) as u8).collect();
            h.chunks_exact(2).map(|p| p[0] << 4 | p[1]).collect()
        } else {
            geheim.to_vec()
        };
        let p = entschluesseln(&roh, 55665, 4);
        let len_iv = suchen(&p, b"/lenIV", 0).and_then(|i| wort(&p, i + 6)).and_then(|(a, b)| zahl_text(&p[a..b])).map_or(4, |v| v.max(0.0) as usize);
        let mut t = Type1 { glyphen: Vec::new(), namen: BTreeMap::new(), subrs: Vec::new(), kodierung: vec![None; 256], matrix: [0.001, 0.0, 0.0, 0.001, 0.0, 0.0] };
        // FontMatrix und Kodierung im Klartext
        if let Some(i) = suchen(klar, b"/FontMatrix", 0) {
            let mut k = i + 11;
            let mut z = Vec::new();
            while let Some((a, b)) = wort(klar, k) {
                k = b;
                match &klar[a..b] {
                    b"[" | b"{" => {}
                    b"]" | b"}" => break,
                    w => z.push(zahl_text(w).unwrap_or(0.0) as f32),
                }
                if z.len() > 6 {
                    break;
                }
            }
            if z.len() == 6 {
                t.matrix.copy_from_slice(&z);
            }
        }
        if let Some(i) = suchen(klar, b"/Encoding", 0) {
            if wort(klar, i + 9).is_some_and(|(a, b)| &klar[a..b] == b"StandardEncoding") {
                for c in 0..256u32 {
                    t.kodierung[c as usize] = standard_name(c).map(|n| n.as_bytes().to_vec());
                }
            } else {
                let ende = suchen(klar, b"readonly def", i).or_else(|| suchen(klar, b" def", i)).unwrap_or(klar.len());
                let mut k = i;
                while let Some(j) = suchen(klar, b"dup ", k) {
                    if j >= ende {
                        break;
                    }
                    k = j + 4;
                    let Some((a, b)) = wort(klar, k) else { break };
                    let Some((na, nb)) = wort(klar, b) else { break };
                    if let Some(c) = zahl_text(&klar[a..b])
                        && klar[na] == b'/'
                        && (0.0..256.0).contains(&c)
                    {
                        t.kodierung[c as usize] = Some(klar[na + 1..nb].to_vec());
                    }
                    k = nb;
                }
            }
        }
        // Subrs: dup i n RD <n Byte> NP
        if let Some(i) = suchen(&p, b"/Subrs", 0) {
            let anzahl = wort(&p, i + 6).and_then(|(a, b)| zahl_text(&p[a..b])).unwrap_or(0.0).clamp(0.0, 65535.0) as usize;
            t.subrs = vec![Vec::new(); anzahl];
            let mut k = i + 6;
            let ende = suchen(&p, b"/CharStrings", i).unwrap_or(p.len());
            while let Some(j) = suchen(&p, b"dup", k) {
                if j >= ende {
                    break;
                }
                let Some((a, b)) = wort(&p, j + 3) else { break };
                let Some((c, dd)) = wort(&p, b) else { break };
                let Some((_, f)) = wort(&p, dd) else { break };
                let (Some(nr), Some(n)) = (zahl_text(&p[a..b]), zahl_text(&p[c..dd])) else {
                    k = j + 3;
                    continue;
                };
                let (nr, n) = (nr.max(0.0) as usize, n.max(0.0) as usize);
                let daten = p.get(f + 1..f + 1 + n)?;
                if nr < t.subrs.len() {
                    t.subrs[nr] = entschluesseln(daten, 4330, len_iv);
                }
                k = f + 1 + n;
            }
        }
        // CharStrings: /name n RD <n Byte> ND
        let i = suchen(&p, b"/CharStrings", 0)?;
        let mut k = suchen(&p, b"begin", i)? + 5;
        while let Some((a, b)) = wort(&p, k) {
            if &p[a..b] == b"end" || p[a] != b'/' {
                break;
            }
            let Some((c, dd)) = wort(&p, b) else { break };
            let Some((_, f)) = wort(&p, dd) else { break };
            let Some(n) = zahl_text(&p[c..dd]) else { break };
            let n = n.max(0.0) as usize;
            let Some(daten) = p.get(f + 1..f + 1 + n) else { break };
            t.namen.insert(p[a + 1..b].to_vec(), t.glyphen.len() as u32);
            t.glyphen.push(entschluesseln(daten, 4330, len_iv));
            // „ND“ bzw. „|-“
            k = wort(&p, f + 1 + n).map_or(p.len(), |(_, e)| e);
            if t.glyphen.len() > 65535 {
                break;
            }
        }
        (!t.glyphen.is_empty()).then_some(t)
    }

    fn glyphe(&self, gid: u32) -> Option<Vec<Vec<(f32, f32)>>> {
        self.glyphe_ebene(gid, false)
    }

    /// `teil`: Grundzeichen oder Akzent eines seac (darin kein weiteres seac)
    fn glyphe_ebene(&self, gid: u32, teil: bool) -> Option<Vec<Vec<(f32, f32)>>> {
        let cs = self.glyphen.get(gid as usize)?;
        let mut t = T1 { f: self, stapel: Vec::new(), ps: Vec::new(), zug: Zug::default(), flex: None, flex_start: (0.0, 0.0), schritte: 0, ende: false, sbx: 0.0, teil };
        t.ausfuehren(cs, 0)?;
        Some(t.zug.fertig())
    }
}

struct T1<'a> {
    f: &'a Type1,
    stapel: Vec<f32>,
    ps: Vec<f32>,
    zug: Zug,
    flex: Option<Vec<(f32, f32)>>,
    /// Punkt vor dem Flex (Anfang der beiden Kurven)
    flex_start: (f32, f32),
    schritte: u32,
    ende: bool,
    sbx: f32,
    /// Teil eines seac (darin kein weiteres seac)
    teil: bool,
}

impl T1<'_> {
    fn bewegen_rel(&mut self, dx: f32, dy: f32) {
        let (x, y) = (self.zug.x + dx, self.zug.y + dy);
        if self.flex.is_some() {
            // Flex: nur Punkte sammeln (othersubr 2)
            self.zug.x = x;
            self.zug.y = y;
        } else {
            self.zug.bewegen(x, y);
        }
    }

    fn kurve(&mut self, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        let (x1, y1) = (self.zug.x + a, self.zug.y + b);
        let (x2, y2) = (x1 + c, y1 + d);
        let (x3, y3) = (x2 + e, y2 + f);
        self.zug.kubisch(x1, y1, x2, y2, x3, y3);
    }

    fn ausfuehren(&mut self, cs: &[u8], tiefe: u32) -> Option<()> {
        if tiefe > MAX_TIEFE {
            return None;
        }
        let mut i = 0;
        while i < cs.len() && !self.ende {
            self.schritte += 1;
            if self.schritte > MAX_SCHRITTE {
                return None;
            }
            let b = cs[i];
            i += 1;
            if b >= 32 {
                let v = match b {
                    32..=246 => f32::from(b) - 139.0,
                    247..=250 => {
                        let v = (f32::from(b) - 247.0) * 256.0 + f32::from(*cs.get(i)?) + 108.0;
                        i += 1;
                        v
                    }
                    251..=254 => {
                        let v = -(f32::from(b) - 251.0) * 256.0 - f32::from(*cs.get(i)?) - 108.0;
                        i += 1;
                        v
                    }
                    _ => {
                        let v = u32_an(cs, i)? as i32 as f32;
                        i += 4;
                        v
                    }
                };
                if self.stapel.len() < 32 {
                    self.stapel.push(v);
                }
                continue;
            }
            let s = std::mem::take(&mut self.stapel);
            let a = |k: usize| s.get(k).copied().unwrap_or(0.0);
            match b {
                13 => {
                    // hsbw: Anfang am linken Rand
                    self.sbx = a(0);
                    self.zug.x = a(0);
                    self.zug.y = 0.0;
                }
                21 => self.bewegen_rel(a(0), a(1)),
                22 => self.bewegen_rel(a(0), 0.0),
                4 => self.bewegen_rel(0.0, a(0)),
                5 => {
                    let (x, y) = (self.zug.x + a(0), self.zug.y + a(1));
                    self.zug.linie(x, y);
                }
                6 => {
                    let x = self.zug.x + a(0);
                    let y = self.zug.y;
                    self.zug.linie(x, y);
                }
                7 => {
                    let x = self.zug.x;
                    let y = self.zug.y + a(0);
                    self.zug.linie(x, y);
                }
                8 => self.kurve(a(0), a(1), a(2), a(3), a(4), a(5)),
                30 => self.kurve(0.0, a(0), a(1), a(2), a(3), 0.0),
                31 => self.kurve(a(0), 0.0, a(1), a(2), 0.0, a(3)),
                9 => self.zug.schliessen(),
                10 => {
                    let mut s = s;
                    let n = s.pop()?.max(0.0) as usize;
                    self.stapel = s;
                    let sub = self.f.subrs.get(n)?;
                    self.ausfuehren(sub, tiefe + 1)?;
                }
                11 => {
                    self.stapel = s;
                    return Some(());
                }
                14 => {
                    self.zug.schliessen();
                    self.ende = true;
                    return Some(());
                }
                12 => {
                    let e = *cs.get(i)?;
                    i += 1;
                    match e {
                        6 => {
                            // seac: asb adx ady bchar achar
                            self.zug.schliessen();
                            for (code, dx, dy) in [(a(3) as u32, 0.0, 0.0), (a(4) as u32, a(1) - a(0), a(2))] {
                                let g = standard_name(code).and_then(|n| self.f.namen.get(n.as_bytes()).copied());
                                if let Some(g) = g
                                    && !self.teil
                                    && let Some(z) = self.f.glyphe_ebene(g, true)
                                {
                                    // Akzent: sein eigener linker Rand kommt aus hsbw
                                    for t in z {
                                        self.zug.z.push(t.into_iter().map(|(x, y)| (x + dx, y + dy)).collect());
                                    }
                                }
                            }
                            self.ende = true;
                            return Some(());
                        }
                        7 => {
                            self.sbx = a(0);
                            self.zug.x = a(0);
                            self.zug.y = a(1);
                        }
                        12 if s.len() >= 2 => {
                            let mut s = s;
                            let q = s.pop()?;
                            let p = s.pop()?;
                            s.push(if q != 0.0 { p / q } else { 0.0 });
                            self.stapel = s;
                        }
                        16 => {
                            let mut s = s;
                            let nr = s.pop()? as i32;
                            let n = (s.pop()?.max(0.0) as usize).min(s.len());
                            let args: Vec<f32> = s.split_off(s.len() - n);
                            self.stapel = s;
                            match nr {
                                1 => {
                                    self.flex = Some(Vec::new());
                                    self.flex_start = (self.zug.x, self.zug.y);
                                }
                                2 => {
                                    let p = (self.zug.x, self.zug.y);
                                    if let Some(f) = self.flex.as_mut() {
                                        f.push(p);
                                    }
                                }
                                0 => {
                                    if let Some(f) = self.flex.take()
                                        && f.len() >= 7
                                    {
                                        // Punkt 0 ist der Bezug; Anfang vor dem Flex
                                        (self.zug.x, self.zug.y) = self.flex_start;
                                        self.zug.kubisch(f[1].0, f[1].1, f[2].0, f[2].1, f[3].0, f[3].1);
                                        self.zug.kubisch(f[4].0, f[4].1, f[5].0, f[5].1, f[6].0, f[6].1);
                                        self.ps = vec![f[6].1, f[6].0];
                                    } else {
                                        self.ps = vec![self.zug.y, self.zug.x];
                                    }
                                }
                                _ => self.ps = args.into_iter().rev().collect(),
                            }
                        }
                        17 => {
                            let mut s = s;
                            s.push(self.ps.pop().unwrap_or(0.0));
                            self.stapel = s;
                        }
                        33 => {
                            self.zug.x = a(0);
                            self.zug.y = a(1);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Some(())
    }
}

// ------------------------------------------------------------ Namen

/// Standard-Strings von CFF (SID 1–228), zugleich die Namen der
/// Adobe-Standardkodierung, und ihre Zeichen
const STANDARD_NAMEN: &str = "space exclam quotedbl numbersign dollar percent ampersand quoteright parenleft parenright asterisk plus comma hyphen \
period slash zero one two three four five six seven eight nine colon semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R \
S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore quoteleft a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar \
braceright asciitilde exclamdown cent sterling fraction yen florin section currency quotesingle quotedblleft guillemotleft guilsinglleft guilsinglright \
fi fl endash dagger daggerdbl periodcentered paragraph bullet quotesinglbase quotedblbase quotedblright guillemotright ellipsis perthousand \
questiondown grave acute circumflex tilde macron breve dotaccent dieresis ring cedilla hungarumlaut ogonek caron emdash AE ordfeminine Lslash \
Oslash OE ordmasculine ae dotlessi lslash oslash oe germandbls onesuperior logicalnot mu trademark Eth onehalf plusminus Thorn onequarter divide \
brokenbar degree thorn threequarters twosuperior registered minus eth multiply threesuperior copyright Aacute Acircumflex Adieresis Agrave Aring \
Atilde Ccedilla Eacute Ecircumflex Edieresis Egrave Iacute Icircumflex Idieresis Igrave Ntilde Oacute Ocircumflex Odieresis Ograve Otilde Scaron \
Uacute Ucircumflex Udieresis Ugrave Yacute Ydieresis Zcaron aacute acircumflex adieresis agrave aring atilde ccedilla eacute ecircumflex edieresis \
egrave iacute icircumflex idieresis igrave ntilde oacute ocircumflex odieresis ograve otilde scaron uacute ucircumflex udieresis ugrave yacute \
ydieresis zcaron";

const STANDARD_ZEICHEN: &str = " !\"#$%&\u{2019}()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\u{2018}abcdefghijklmnopqrstuvwxyz{|}~\
¡¢£\u{2044}¥ƒ§¤'“«‹›ﬁﬂ–†‡·¶•‚„”»…‰¿`´\u{2C6}\u{2DC}¯˘˙¨˚¸˝˛ˇ—ÆªŁØŒºæıłøœß¹¬µ™Ð½±Þ¼÷¦°þ¾²®−ð×³©ÁÂÄÀÅÃÇÉÊËÈÍÎÏÌÑÓÔÖÒÕŠÚÛÜÙÝŸŽáâäàåãçéêëèíîïìñóôöòõšúûüùýÿž";

fn standard_sid(sid: u16) -> Option<&'static str> {
    if sid == 0 {
        return Some(".notdef");
    }
    STANDARD_NAMEN.split_whitespace().nth(usize::from(sid) - 1)
}

/// Name eines Codes der Adobe-Standardkodierung
fn standard_name(code: u32) -> Option<&'static str> {
    const HOCH: [(u8, u16); 54] = [
        (0xA1, 96), (0xA2, 97), (0xA3, 98), (0xA4, 99), (0xA5, 100), (0xA6, 101), (0xA7, 102), (0xA8, 103), (0xA9, 104), (0xAA, 105), (0xAB, 106),
        (0xAC, 107), (0xAD, 108), (0xAE, 109), (0xAF, 110), (0xB1, 111), (0xB2, 112), (0xB3, 113), (0xB4, 114), (0xB6, 115), (0xB7, 116), (0xB8, 117),
        (0xB9, 118), (0xBA, 119), (0xBB, 120), (0xBC, 121), (0xBD, 122), (0xBF, 123), (0xC1, 124), (0xC2, 125), (0xC3, 126), (0xC4, 127), (0xC5, 128),
        (0xC6, 129), (0xC7, 130), (0xC8, 131), (0xCA, 132), (0xCB, 133), (0xCD, 134), (0xCE, 135), (0xCF, 136), (0xD0, 137), (0xE1, 138), (0xE3, 139),
        (0xE8, 140), (0xE9, 141), (0xEA, 142), (0xEB, 143), (0xF1, 144), (0xF5, 145), (0xF8, 146), (0xF9, 147), (0xFA, 148), (0xFB, 149),
    ];
    let sid = match code {
        0x20..=0x7E => code as u16 - 31,
        _ => HOCH.iter().find(|(c, _)| u32::from(*c) == code)?.1,
    };
    standard_sid(sid)
}

/// Zeichen zu einem Glyphnamen: Standardnamen, „uniXXXX“, „uXXXX“
pub fn name_zeichen(n: &[u8]) -> Option<char> {
    let s = std::str::from_utf8(n).ok()?;
    let s = s.split('.').next().unwrap_or(s);
    if let Some(k) = STANDARD_NAMEN.split_whitespace().position(|w| w == s) {
        return STANDARD_ZEICHEN.chars().nth(k);
    }
    for (vor, l) in [("uni", 4usize), ("u", 4), ("u", 5), ("u", 6)] {
        if let Some(h) = s.strip_prefix(vor)
            && h.len() == l
            && h.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
        }
    }
    match s {
        "Euro" => Some('€'),
        "Ccaron" => Some('Č'),
        "ccaron" => Some('č'),
        "Zdotaccent" => Some('Ż'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_tabellen_passen() {
        assert_eq!(STANDARD_NAMEN.split_whitespace().count(), 228);
        assert_eq!(STANDARD_ZEICHEN.chars().count(), 228);
        assert_eq!(standard_sid(34), Some("A"));
        assert_eq!(standard_sid(228), Some("zcaron"));
        assert_eq!(standard_name(0x41), Some("A"));
        assert_eq!(standard_name(0x27), Some("quoteright"));
        assert_eq!(standard_name(0xC8), Some("dieresis"));
        assert_eq!(standard_name(0xFB), Some("germandbls"));
        assert_eq!(name_zeichen(b"adieresis"), Some('ä'));
        assert_eq!(name_zeichen(b"uni20AC"), Some('€'));
        assert_eq!(name_zeichen(b"a.sc"), Some('a'));
    }
}

#[cfg(test)]
mod z20_tests {
    use super::*;

    #[test]
    fn zug_begrenzt_die_punkte() {
        let mut z = Zug::default();
        z.bewegen(0.0, 0.0);
        for i in 0..200_000 {
            z.linie(i as f32, 1.0);
            z.kubisch(0.0, 0.0, 1000.0, 1000.0, i as f32, 0.0);
        }
        let n: usize = z.fertig().iter().map(Vec::len).sum();
        assert!(n >= MAX_ZUG_PUNKTE, "bis zur Grenze wird gezeichnet: {n}");
        assert!(n <= MAX_ZUG_PUNKTE + 30, "darüber nicht: {n}");
    }
}
