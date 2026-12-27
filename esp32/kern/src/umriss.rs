//! Schriften aus Umrissen (H4): Jedes Zeichen wird am Gerät in genau der
//! Grösse gerastert, die das Display braucht, auf Viertelpunkte genau
//! gesetzt und in einem festen Speicher aufgehoben. So steht der Text auf
//! jedem Display scharf, und eine Datei reicht für alle Massstäbe
//! (`werkzeuge/umrisse_bauen.py`, dort steht der Aufbau).
//!
//! Beim Zeichnen wird nichts belegt (Kernsperre, siehe [`crate::sys::malen`]):
//! Speicher für fertige Zeichen und zum Rechnen stehen von Anfang an da.

use crate::grafik::Zeichner;
use crate::mass::Mass;
use std::sync::{Mutex, OnceLock};

/// Kommt Text aus Umrissen? (Bei Massstab 1 gelten die vorberechneten
/// Schriften, [`crate::glatt`].)
pub fn an() -> bool {
    !crate::mass::display().eins()
}

pub struct Stil {
    kennung: u8,
    schnitt: usize,
    pub zeile: i32,
    pub grund: i32,
    pub versal: i32,
    /// Breite der festen Zelle, 0 = jedes Zeichen so breit wie es ist.
    zelle: i32,
    groesse64: i32,
    ziffer64: i32,
}

impl Stil {
    /// Schreibpunkt (1/64 Gerätepunkte) in Viertelpunkten; feste Zellen
    /// stehen auf ganzen Punkten.
    fn viertel(&self, lage: i32) -> i32 {
        if self.zelle > 0 { (lage + 32) >> 6 << 2 } else { (lage + 8) >> 4 }
    }
}

struct Schnitt {
    n: usize,
    em: i32,
    tabelle: usize,
    daten: usize,
    ascii: [u16; 96],
}

pub struct Umrisse {
    d: Vec<u8>,
    stile: Vec<Stil>,
    schnitte: Vec<Schnitt>,
}

/// Schriften mit fester Zelle: 8 × 16 und 6 × 9.
pub const ZELLE: u8 = 1;
pub const ZELLE_KLEIN: u8 = 30;

static DATEN: OnceLock<Option<Umrisse>> = OnceLock::new();

/// Die eingebauten Umrisse (beim ersten Aufruf entpackt).
pub fn daten() -> Option<&'static Umrisse> {
    DATEN.get_or_init(|| crate::prozess::kern_abschnitt(|| lesen(crate::dicht::eingebaut(include_bytes!("../daten/schrift/umrisse.z"))?))).as_ref()
}

/// Beim Start: Umrisse entpacken und den Speicher der Zeichen anlegen.
pub fn vorbereiten() -> bool {
    drop(ablage());
    daten().is_some()
}

/// So viel Speicher belegt das (0, solange nichts vorbereitet ist).
pub fn belegt() -> usize {
    let ablage = ablage_da().then_some(ABLAGE + 4 * RECHNEN + SAETZE * core::mem::size_of::<[Fertig; WEGE]>());
    let daten = DATEN.get().and_then(|d| d.as_ref()).map(|u| u.d.len());
    ablage.unwrap_or(0) + daten.unwrap_or(0)
}

fn lesen(d: Vec<u8>) -> Option<Umrisse> {
    let u16_ = |o: usize| Some(usize::from(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?])));
    let u32_ = |o: usize| Some(u16_(o)? | u16_(o + 2)? << 16);
    if d.get(..4)? != b"UMRI" {
        return None;
    }
    let (n_schnitte, n_stile) = (usize::from(d[4]), usize::from(d[5]));
    let (mut stile, mut schnitte) = (Vec::new(), Vec::new());
    for i in 0..n_stile {
        let k = d.get(8 + 12 * i..20 + 12 * i)?;
        if usize::from(k[1]) >= n_schnitte {
            return None;
        }
        // Grosse Uhren enger gesetzt: Ziffern gleicher Breite stehen in der
        // Grösse sonst auseinander, vor allem um die 1. Die kräftigen des
        // Sperrbildschirms haben mehr Luft als die dünnen.
        let enger = match k[0] {
            19 => 14,
            17 | 18 | 20 => 28,
            _ => i32::MAX,
        };
        stile.push(Stil {
            kennung: k[0],
            schnitt: usize::from(k[1]),
            zeile: i32::from(k[2]),
            grund: i32::from(k[3]),
            versal: i32::from(k[4]),
            zelle: i32::from(k[5]),
            groesse64: i32::from(u16::from_le_bytes([k[6], k[7]])),
            ziffer64: i32::from(u16::from_le_bytes([k[8], k[9]])) - i32::from(u16::from_le_bytes([k[6], k[7]])) / enger,
        });
    }
    // die kleine Systemschrift 6 × 9 (Konsole, C-Programme): dieselben
    // Umrisse wie die Zelle 8 × 16
    if let Some(m) = stile.iter().find(|s| s.kennung == ZELLE) {
        stile.push(Stil { kennung: ZELLE_KLEIN, schnitt: m.schnitt, zeile: 9, grund: 7, versal: 7, zelle: 6, groesse64: 37 * 16, ziffer64: 0 });
    }
    for i in 0..n_schnitte {
        let o = 8 + 12 * n_stile + 12 * i;
        let (n, em, tabelle, daten) = (u16_(o)?, u16_(o + 2)?, u32_(o + 4)?, u32_(o + 8)?);
        d.get(tabelle..tabelle.checked_add(8 * n)?)?;
        d.get(daten..)?;
        let mut ascii = [u16::MAX; 96];
        for j in 0..n {
            let c = u16_(tabelle + 8 * j)?;
            if (0x20..0x80).contains(&c) {
                ascii[c - 0x20] = j as u16;
            }
        }
        schnitte.push(Schnitt { n, em: em.max(1) as i32, tabelle, daten, ascii });
    }
    Some(Umrisse { d, stile, schnitte })
}

/// Zeichen, wie es gesetzt wird: Schnitt und Stelle darin.
#[derive(Clone, Copy)]
struct Fund {
    schnitt: usize,
    stelle: usize,
}

impl Umrisse {
    pub fn stil(&self, kennung: u8) -> Option<&Stil> {
        self.stile.iter().find(|s| s.kennung == kennung)
    }

    fn suchen(&self, schnitt: usize, c: u32) -> Option<Fund> {
        let s = &self.schnitte[schnitt];
        let bei = |j: usize| u32::from(u16::from_le_bytes([self.d[s.tabelle + 8 * j], self.d[s.tabelle + 8 * j + 1]]));
        let stelle = if (0x20..0x80).contains(&c) {
            Some(usize::from(s.ascii[c as usize - 0x20])).filter(|&j| j < s.n)?
        } else {
            let (mut a, mut b) = (0, s.n);
            while a < b {
                let m = (a + b) / 2;
                if bei(m) < c { a = m + 1 } else { b = m }
            }
            (a < s.n && bei(a) == c).then_some(a)?
        };
        Some(Fund { schnitt, stelle })
    }

    /// Hat der Stil ein eigenes Zeichen für `c`?
    pub fn kennt(&self, s: &Stil, c: char) -> bool {
        self.suchen(s.schnitt, c as u32).is_some()
    }

    /// Zeichen oder Ersatz (dieselben Regeln wie [`crate::glatt`]).
    fn finden(&self, s: &Stil, c: char) -> Option<Fund> {
        // Griechisch und Kyrillisch hat nur die Schrift mit fester Breite
        let fest = || self.stil(1).filter(|_| (0x370..0x530).contains(&(c as u32))).and_then(|m| self.suchen(m.schnitt, c as u32));
        self.suchen(s.schnitt, c as u32).or_else(fest).or_else(|| self.suchen(s.schnitt, crate::glatt::ersatzzeichen(c) as u32))
    }

    /// Vorschub in 1/64 logischen Punkten.
    fn vorschub(&self, s: &Stil, f: Fund, c: char) -> i32 {
        if s.zelle > 0 {
            return s.zelle * 64;
        }
        if s.ziffer64 > 0 && c.is_ascii_digit() {
            return s.ziffer64;
        }
        self.eigener_vorschub(s, f)
    }

    fn eigener_vorschub(&self, s: &Stil, f: Fund) -> i32 {
        let t = &self.schnitte[f.schnitt];
        let o = t.tabelle + 8 * f.stelle + 2;
        let v = i32::from(u16::from_le_bytes([self.d[o], self.d[o + 1]]));
        (v * s.groesse64 + t.em / 2) / t.em
    }

    /// Breite eines Textes in 1/64 logischen Punkten.
    pub fn breite64(&self, s: &Stil, text: impl Iterator<Item = char>) -> i32 {
        text.filter_map(|c| Some(self.vorschub(s, self.finden(s, c)?, c))).sum()
    }

    /// Kurven des Zeichens als Strecken, `x · k + dx` nach rechts, `-y · k`
    /// nach unten.
    fn strecken(&self, f: Fund, k: f32, dx: f32, mut linie: impl FnMut((f32, f32), (f32, f32))) {
        let t = &self.schnitte[f.schnitt];
        let o = t.tabelle + 8 * f.stelle + 4;
        let ab = u32::from_le_bytes([self.d[o], self.d[o + 1], self.d[o + 2], self.d[o + 3]]) as usize;
        let mut q = self.d.get(t.daten + ab..).unwrap_or(&[]).iter();
        let mut byte = || q.next().copied().unwrap_or(0);
        fn zahl(byte: &mut impl FnMut() -> u8) -> i32 {
            let (mut v, mut s) = (0u32, 0);
            loop {
                let b = byte();
                v |= u32::from(b & 127) << s;
                s += 7;
                if b < 128 || s > 21 {
                    return v as i32;
                }
            }
        }
        let zz = |v: i32| (v >> 1) ^ -(v & 1);
        let (mut x, mut y) = (0i32, 0i32);
        for _ in 0..byte() {
            let n = byte();
            let mut punkt = || {
                let v = zahl(&mut byte);
                x += zz(v >> 1);
                y += zz(zahl(&mut byte));
                ((x as f32 * k + dx, -(y as f32) * k), v & 1 != 0)
            };
            let mitte = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let mut kurve = |a: (f32, f32), m: (f32, f32), b: (f32, f32)| {
                let (ex, ey) = (a.0 - 2.0 * m.0 + b.0, a.1 - 2.0 * m.1 + b.1);
                // Abweichung von der Sehne unter 1/16 Punkt
                let teile = (1.0 + (ex * ex + ey * ey).sqrt() * 2.0).sqrt().ceil().min(24.0);
                let mut vor = a;
                for i in 1..=teile as i32 {
                    let t = i as f32 / teile;
                    let u = 1.0 - t;
                    let p = (u * u * a.0 + 2.0 * u * t * m.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * m.1 + t * t * b.1);
                    linie(vor, p);
                    vor = p;
                }
            };
            if n < 2 {
                (0..n).for_each(|_| _ = punkt());
                continue;
            }
            // Beginn auf der Kurve; liegt der erste Punkt daneben, wird er am
            // Ende noch gebraucht
            let (erster, an) = punkt();
            let (zweiter, an2) = punkt();
            let start = if an { erster } else if an2 { zweiter } else { mitte(erster, zweiter) };
            let (mut hier, mut neben) = (start, None);
            let mut weiter = |p: (f32, f32), an: bool, neben: &mut Option<(f32, f32)>, hier: &mut (f32, f32)| match (neben.take(), an) {
                (None, true) => {
                    kurve(*hier, mitte(*hier, p), p);
                    *hier = p;
                }
                (None, false) => *neben = Some(p),
                (Some(m), true) => {
                    kurve(*hier, m, p);
                    *hier = p;
                }
                (Some(m), false) => {
                    let e = mitte(m, p);
                    kurve(*hier, m, e);
                    (*hier, *neben) = (e, Some(p));
                }
            };
            if an || !an2 {
                weiter(zweiter, an2, &mut neben, &mut hier);
            }
            for _ in 2..n {
                let (p, an) = punkt();
                weiter(p, an, &mut neben, &mut hier);
            }
            if !an {
                weiter(erster, false, &mut neben, &mut hier);
            }
            weiter(start, true, &mut neben, &mut hier);
        }
    }
}

/// Fertiges Zeichen in der Ablage: Lage ab Schreibpunkt und Grundlinie.
#[derive(Clone, Copy, Default)]
struct Fertig {
    /// 0 = frei
    schluessel: u32,
    /// Fortlaufende Stelle; älter als eine Ablage = überschrieben.
    ab: u32,
    dx: i16,
    dy: i16,
    b: u16,
    h: u16,
}

struct Ablage {
    px: Vec<u8>,
    naechstes: u32,
    tafel: Vec<[Fertig; WEGE]>,
    rechnen: Vec<f32>,
}

const WEGE: usize = 4;
const SAETZE: usize = 256;
/// Fertige Zeichen: genug für alle Schriften, die auf einmal zu sehen sind.
const ABLAGE: usize = 256 * 1024;
const RECHNEN: usize = 4096;

static FERTIGE: Mutex<Option<Ablage>> = Mutex::new(None);

fn ablage() -> std::sync::MutexGuard<'static, Option<Ablage>> {
    let mut a = FERTIGE.lock().unwrap_or_else(|e| e.into_inner());
    if a.is_none() {
        *a = crate::prozess::kern_abschnitt(|| {
            let (mut px, mut rechnen) = (Vec::new(), Vec::new());
            px.try_reserve_exact(ABLAGE).ok()?;
            rechnen.try_reserve_exact(RECHNEN).ok()?;
            px.resize(ABLAGE, 0);
            rechnen.resize(RECHNEN, 0.0);
            Some(Ablage { px, naechstes: 0, tafel: vec![[Fertig::default(); WEGE]; SAETZE], rechnen })
        });
    }
    a
}

fn ablage_da() -> bool {
    crate::prozess::kern_abschnitt(|| FERTIGE.lock().unwrap_or_else(|e| e.into_inner()).is_some())
}

/// Bytes fertiger Zeichen seit dem Start: Bleibt die Zahl gleich, waren alle
/// schon da.
pub fn gerastert() -> u32 {
    crate::prozess::kern_abschnitt(|| FERTIGE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |a| a.naechstes))
}

impl Ablage {
    fn gueltig(&self, f: &Fertig) -> bool {
        f.schluessel != 0 && self.naechstes.wrapping_sub(f.ab) <= ABLAGE as u32
    }

    fn deckung(&self, f: &Fertig) -> &[u8] {
        &self.px[f.ab as usize % ABLAGE..][..usize::from(f.b).div_ceil(2) * usize::from(f.h)]
    }

    /// Fertiges Zeichen, falls nötig gerastert. `fein`: Viertelpunkte nach
    /// rechts. None nur, wenn es grösser ist als die Ablage.
    fn holen(&mut self, u: &Umrisse, s: &Stil, f: Fund, c: char, mass: Mass, fein: i32) -> Option<Fertig> {
        let schluessel = 1 << 31 | (mass.viertel() as u32 & 63) << 25 | u32::from(s.kennung & 31) << 20 | (fein as u32 & 3) << 18 | (f.schnitt as u32 & 7) << 15 | f.stelle as u32 & 0x7FFF;
        let satz = (schluessel.wrapping_mul(0x9E37_79B1) >> 24) as usize % SAETZE;
        if let Some(e) = self.tafel[satz].iter().find(|e| e.schluessel == schluessel && self.gueltig(e)) {
            return Some(*e);
        }
        let k = s.groesse64 as f32 / 64.0 * mass.faktor() / u.schnitte[f.schnitt].em as f32;
        // schmalere Zeichen stehen mittig in ihrer Zelle
        let rest = (u.vorschub(s, f, c) - u.eigener_vorschub(s, f)) as f32 / 128.0 * mass.faktor();
        let dx = fein as f32 / 4.0 + rest;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        u.strecken(f, k, dx, |a, b| {
            (x0, x1) = (x0.min(a.0).min(b.0), x1.max(a.0).max(b.0));
            (y0, y1) = (y0.min(a.1).min(b.1), y1.max(a.1).max(b.1));
        });
        let mut e = Fertig { schluessel, ..Fertig::default() };
        if x1 > x0 && y1 > y0 {
            let (mut l, mut o, mut r, mut un) = (x0.floor() as i32, y0.floor() as i32, x1.ceil() as i32, y1.ceil() as i32);
            if s.zelle > 0 {
                // über die Zelle hinaus abschneiden (Akzente hoher Zeichen)
                let grund = mass.kante(s.grund);
                (l, r) = (l.max(0), r.min(mass.kante(s.zelle)));
                (o, un) = (o.max(-grund), un.min(mass.kante(s.zeile) - grund));
            }
            let (b, h) = ((r - l).max(0) as usize, (un - o).max(0) as usize);
            let je_zeile = b.div_ceil(2);
            let n = je_zeile * h;
            if n > ABLAGE / 2 || b + 2 > RECHNEN {
                return None;
            }
            // am Stück: passt es nicht mehr ans Ende, vorne weiter
            let stelle = self.naechstes as usize % ABLAGE;
            if stelle + n > ABLAGE {
                self.naechstes = self.naechstes.wrapping_add((ABLAGE - stelle) as u32);
            }
            let ab = self.naechstes as usize % ABLAGE;
            (e.ab, e.dx, e.dy, e.b, e.h) = (self.naechstes, l as i16, o as i16, b as u16, h as u16);
            // der Doppelpunkt der grossen Uhren steht auf der Mitte der
            // Ziffern, nicht der Kleinbuchstaben
            if c == ':' && (17..=20).contains(&s.kennung) {
                e.dy = -((mass.kante(s.versal) + h as i32) / 2) as i16;
            }
            self.naechstes = self.naechstes.wrapping_add(n as u32);
            // in Bändern, damit der Rechenspeicher klein bleibt
            let breit = b + 2;
            let band = RECHNEN / breit;
            for v0 in (0..h).step_by(band) {
                let v1 = (v0 + band).min(h);
                let r = &mut self.rechnen[..breit * (v1 - v0)];
                r.fill(0.0);
                let (lf, of) = (l as f32, (o + v0 as i32) as f32);
                u.strecken(f, k, dx, |a, z| strecke(r, breit, v1 - v0, (a.0 - lf, a.1 - of), (z.0 - lf, z.1 - of)));
                for (v, zeile) in r.chunks_exact(breit).enumerate() {
                    let ziel = &mut self.px[ab + (v0 + v) * je_zeile..][..je_zeile];
                    ziel.fill(0);
                    let mut summe = 0.0;
                    for (i, &w) in zeile[..b].iter().enumerate() {
                        summe += w;
                        ziel[i / 2] |= ((summe.abs().min(1.0) * 15.0 + 0.5) as u8) << (4 * (i & 1));
                    }
                }
            }
        } else {
            e.ab = self.naechstes;
        }
        // Platz in der Tafel: ein freier, sonst der älteste
        let n = self.naechstes;
        let i = (0..WEGE).max_by_key(|&i| if self.gueltig(&self.tafel[satz][i]) { n.wrapping_sub(self.tafel[satz][i].ab) } else { u32::MAX }).unwrap_or(0);
        self.tafel[satz][i] = e;
        Some(e)
    }
}

/// Fläche links der Strecke je Punkt aufsummieren (vorzeichenbehaftet); eine
/// laufende Summe je Zeile ergibt danach die Deckung.
pub fn strecke(r: &mut [f32], breit: usize, h: usize, a: (f32, f32), z: (f32, f32)) {
    if a.1 == z.1 {
        return;
    }
    let (richtung, a, z) = if a.1 < z.1 { (1.0, a, z) } else { (-1.0, z, a) };
    if z.1 <= 0.0 || a.1 >= h as f32 {
        return;
    }
    let steigung = (z.0 - a.0) / (z.1 - a.1);
    let rechts = (breit - 2) as f32;
    let (ya, ye) = (a.1.max(0.0), z.1.min(h as f32));
    let mut x = a.0 + steigung * (ya - a.1);
    for v in ya as usize..(ye.ceil() as usize).min(h) {
        let dy = (v as f32 + 1.0).min(ye) - (v as f32).max(ya);
        let x_neu = x + steigung * dy;
        let d = dy * richtung;
        let (x0, x1) = if x < x_neu { (x, x_neu) } else { (x_neu, x) };
        // ausserhalb der Breite zählt die Fläche am Rand
        let (x0, x1) = (x0.clamp(0.0, rechts), x1.clamp(0.0, rechts));
        let zeile = &mut r[v * breit..][..breit];
        let (i0, x1i) = (x0 as usize, x1.ceil());
        if x1i as usize <= i0 + 1 {
            let m = (x0 + x1) * 0.5 - i0 as f32;
            zeile[i0] += d - d * m;
            zeile[i0 + 1] += d * m;
        } else {
            let s = 1.0 / (x1 - x0);
            let x0f = x0 - i0 as f32;
            let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
            let x1f = x1 - x1i + 1.0;
            let am = 0.5 * s * x1f * x1f;
            let i1 = x1i as usize;
            zeile[i0] += d * a0;
            if i1 == i0 + 2 {
                zeile[i0 + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - x0f);
                zeile[i0 + 1] += d * (a1 - a0);
                for p in &mut zeile[i0 + 2..i1 - 1] {
                    *p += d * s;
                }
                let a2 = a1 + (i1 - i0 - 3) as f32 * s;
                zeile[i1 - 1] += d * (1.0 - a2 - am);
            }
            zeile[i1] += d * am;
        }
        x = x_neu;
    }
}

/// Ein Zeichen der Schrift mit fester Breite ([`ZELLE`], [`ZELLE_KLEIN`]),
/// `mult`-fach, linke obere Ecke der Zelle bei (x, y) in Gerätepunkten; false =
/// sie kennt es nicht.
#[allow(clippy::too_many_arguments)]
pub fn zelle(z: &mut Zeichner<'_>, kennung: u8, mass: Mass, mult: i32, x: i32, y: i32, c: u32, farbe: u16) -> bool {
    let (Some(u), mass) = (daten(), mass.mal(mult)) else { return false };
    let Some((s, c)) = u.stil(kennung).zip(char::from_u32(c)) else { return false };
    u.kennt(s, c) && zeichnen(z, mass, kennung, x, y + mass.kante(s.grund), core::iter::once(c), farbe).is_some()
}

/// Text ab dem Gerätepunkt `x`, Grundlinie bei `grund` (beides relativ zum
/// Ursprung von `z`, das in Gerätepunkten zeichnet); `mass` = Massstab der
/// Schrift. Liefert, wie weit der Schreibpunkt gerückt ist (1/64 Punkt).
pub fn zeichnen(z: &mut Zeichner<'_>, mass: Mass, kennung: u8, x: i32, grund: i32, text: impl Iterator<Item = char>, farbe: u16) -> Option<i32> {
    setzen(mass, kennung, x, grund, text, |x, y, b, h, px| z.deckung(x, y, b, h, px, farbe))
}

/// Text als Maske `b` × `h` (Deckung 0–15 je Punkt).
pub fn maske(kennung: u8, mass: Mass, x: i32, grund: i32, text: impl Iterator<Item = char>, (b, h): (i32, i32), form: &mut [u8]) -> Option<i32> {
    setzen(mass, kennung, x, grund, text, |gx, gy, gb, gh, px| {
        for (v, q) in (gy..gy + gh).zip(px.chunks_exact((gb as usize).div_ceil(2))) {
            for u in (0..gb).filter(|u| (0..b).contains(&(gx + u)) && (0..h).contains(&v)) {
                let p = &mut form[(v * b + gx + u) as usize];
                *p = (*p).max(q[u as usize / 2] >> (4 * (u & 1)) & 15);
            }
        }
    })
}

/// Umriss von `c` in der Schrift `kennung` als Strecken, der Reihe nach an
/// `linie` (ab Schreibpunkt und Grundlinie, y nach unten), für die
/// Schriftgrösse `groesse` in Punkten. Liefert den Vorschub; None = die Schrift
/// hat kein eigenes Zeichen dafür.
pub fn form(kennung: u8, c: char, groesse: f32, linie: impl FnMut((f32, f32), (f32, f32))) -> Option<f32> {
    let u = daten()?;
    let f = u.suchen(u.stil(kennung)?.schnitt, c as u32)?;
    let t = &u.schnitte[f.schnitt];
    let k = groesse / t.em as f32;
    u.strecken(f, k, 0.0, linie);
    let o = t.tabelle + 8 * f.stelle + 2;
    Some(f32::from(u16::from_le_bytes([u.d[o], u.d[o + 1]])) * k)
}

/// Ein Zeichen an seiner Stelle, für Programme, die Text selbst setzen
/// (Browser): genau aus dieser Schrift, ohne Ersatz.
pub struct Einzeln {
    pub kennung: u8,
    pub zeichen: char,
    /// Schreibpunkt in 1/64 Gerätepunkten.
    pub lage: i32,
}

/// Vorschub von `c` in 1/64 logischen Punkten; None = nicht in der Schrift.
pub fn vorschub_von(kennung: u8, c: char) -> Option<i32> {
    let u = daten()?;
    let s = u.stil(kennung)?;
    Some(u.vorschub(s, u.suchen(s.schnitt, c as u32)?, c))
}

/// Zeichen nacheinander ausgeben: `f(Stelle, x, y, Breite, Höhe, Deckung)`,
/// x ab dem Ursprung von `lage`, y ab der Grundlinie.
pub fn einzeln(mass: Mass, zeichen: impl Iterator<Item = Einzeln>, mut f: impl FnMut(usize, i32, i32, i32, i32, &[u8])) {
    let Some(u) = daten() else { return };
    // (geschützt wie in `setzen`: Wer hier beendet würde, nähme die Sperre mit)
    crate::prozess::kern_abschnitt(|| {
    let mut a = ablage();
    let Some(a) = a.as_mut() else { return };
    for (i, z) in zeichen.enumerate() {
        let Some((s, fund)) = u.stil(z.kennung).and_then(|s| Some((s, u.suchen(s.schnitt, z.zeichen as u32)?))) else { continue };
        let viertel = s.viertel(z.lage);
        if let Some(e) = a.holen(u, s, fund, z.zeichen, mass, viertel & 3).filter(|e| e.b > 0) {
            f(i, (viertel >> 2) + i32::from(e.dx), i32::from(e.dy), i32::from(e.b), i32::from(e.h), a.deckung(&e));
        }
    }
    });
}

/// Zeichen für Zeichen an seine Stelle: `f(x, y, Breite, Höhe, Deckung)`.
fn setzen(mass: Mass, kennung: u8, x: i32, grund: i32, text: impl Iterator<Item = char>, mut f: impl FnMut(i32, i32, i32, i32, &[u8])) -> Option<i32> {
    let u = daten()?;
    let s = u.stil(kennung)?;
    // Die Ablage gehört dem System: im Kern-Abschnitt wird kein Programm
    // angehalten, solange es sie gesperrt hat.
    crate::prozess::kern_abschnitt(|| {
    let mut a = ablage();
    let a = a.as_mut()?;
    let mut stift = 0i32;
    for c in text {
        let Some(fund) = u.finden(s, c) else { continue };
        let viertel = s.viertel((stift * mass.viertel() + 2) >> 2);
        if let Some(e) = a.holen(u, s, fund, c, mass, viertel & 3).filter(|e| e.b > 0) {
            f(x + (viertel >> 2) + i32::from(e.dx), grund + i32::from(e.dy), i32::from(e.b), i32::from(e.h), a.deckung(&e));
        }
        stift += u.vorschub(s, fund, c);
    }
    Some(stift)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grafik::{Puffer, von565};

    fn malen(kennung: u8, mass: Mass, text: &str, w: usize, h: usize) -> Puffer {
        let mut p = Puffer::neu(w, h, 0);
        zeichnen(&mut Zeichner::neu(&mut p), mass, kennung, 4, mass.kante(20), text.chars(), 0xFFFF).unwrap();
        p
    }

    fn summe(p: &Puffer) -> i64 {
        p.px.iter().map(|&c| i64::from(von565(c) >> 8 & 0xFF)).sum()
    }

    #[test]
    fn deckung_ist_die_flaeche_der_kurven() {
        // Summe der Deckung = Flächeninhalt des Umrisses (Gauss), je Zeichen.
        // (Die vorberechneten Masken taugen nicht als Mass: FreeType rückt
        // Striche senkrecht aufs Raster.)
        let u = daten().unwrap();
        for kennung in [1u8, 10, 13, 15, 18] {
            let s = u.stil(kennung).unwrap();
            for c in "0123456789:AaBgQ&%ßWm@§".chars() {
                let Some(f) = u.suchen(s.schnitt, c as u32) else { continue };
                for m in [Mass::EINS, Mass::FUENF_VIERTEL, Mass::ZWEI] {
                    let mut inhalt = 0.0f32;
                    let k = s.groesse64 as f32 / 64.0 * m.faktor() / u.schnitte[f.schnitt].em as f32;
                    u.strecken(f, k, 0.0, |a, z| inhalt += (a.0 * z.1 - z.0 * a.1) / 2.0);
                    let mut a = ablage();
                    let a = a.as_mut().unwrap();
                    let e = a.holen(u, s, f, c, m, 0).unwrap();
                    let (ab, je) = (e.ab as usize % ABLAGE, usize::from(e.b).div_ceil(2));
                    let gemalt: u32 = a.px[ab..ab + je * usize::from(e.h)].iter().map(|&p| u32::from(p & 15) + u32::from(p >> 4)).sum();
                    let gemalt = gemalt as f32 / 15.0;
                    // überlappende Züge zählt Gauss doppelt (Inter „1“)
                    let (oben, unten) = (inhalt.abs() * 1.03 + 1.0, inhalt.abs() * 0.88 - 1.0);
                    assert!(gemalt < oben && gemalt > unten, "{kennung} {c} {m:?}: {gemalt} statt {inhalt}");
                }
            }
        }
    }

    #[test]
    fn flaeche_waechst_mit_dem_massstab() {
        let f = |m| summe(&malen(12, m, "Handgloves 123", 300, 80)) as f32;
        let eins = f(Mass::EINS);
        assert!((f(Mass::ZWEI) / eins - 4.0).abs() < 0.15, "{}", f(Mass::ZWEI) / eins);
        assert!((f(Mass::FUENF_VIERTEL) / eins - 1.5625).abs() < 0.08, "{}", f(Mass::FUENF_VIERTEL) / eins);
    }

    #[test]
    fn alle_zeichen_sauber() {
        // jedes Zeichen jeder Schrift: kein Absturz, ausserhalb nichts voll
        // Gefülltes (offene Züge füllten die Zeile bis zum Rand)
        let u = daten().unwrap();
        let mut a = ablage();
        let a = a.as_mut().unwrap();
        for s in &u.stile {
            for m in [Mass::FUENF_VIERTEL, Mass::ZWEI] {
                for stelle in 0..u.schnitte[s.schnitt].n {
                    let f = Fund { schnitt: s.schnitt, stelle };
                    let Some(e) = a.holen(u, s, f, 'x', m, 1) else { panic!("{} {stelle}: zu gross", s.kennung) };
                    let (ab, je) = (e.ab as usize % ABLAGE, usize::from(e.b).div_ceil(2));
                    if e.b < 3 || s.zelle > 0 {
                        continue;
                    }
                    for v in 0..usize::from(e.h) {
                        let i = usize::from(e.b) - 1;
                        // Hülle der Punkte: der Rand ist höchstens angeschnitten
                        let rand = a.px[ab + v * je + i / 2] >> (4 * (i & 1)) & 15;
                        let innen = (0..i).any(|i| a.px[ab + v * je + i / 2] >> (4 * (i & 1)) & 15 > 0);
                        assert!(rand == 0 || innen || e.b < 6 || rand < 15, "{} {stelle} Zeile {v}", s.kennung);
                    }
                }
            }
        }
    }

    #[test]
    fn ablage_ueberschreibt_und_findet_wieder() {
        let vorher = malen(12, Mass::ZWEI, "Abc", 120, 60).px;
        // mehr als eine Ablage voll rastern
        for r in 0..3 {
            for k in [18u8, 19, 23, 22, 17] {
                for f in 0..4 {
                    let mut p = Puffer::neu(900, 400, 0);
                    zeichnen(&mut Zeichner::neu(&mut p), Mass::ZWEI, k, f + r, 300, "0123456789:-".chars(), 0xFFFF).unwrap();
                }
            }
        }
        assert_eq!(malen(12, Mass::ZWEI, "Abc", 120, 60).px, vorher);
    }

    #[test]
    fn breite_passt_zur_zeichnung() {
        let u = daten().unwrap();
        let s = u.stil(12).unwrap();
        let t = "Einstellungen, WLAN & Töne";
        let b = u.breite64(s, t.chars());
        let mut p = Puffer::neu(500, 60, 0);
        assert_eq!(zeichnen(&mut Zeichner::neu(&mut p), Mass::ZWEI, 12, 0, 40, t.chars(), 0xFFFF), Some(b));
        let rechts = p.px.iter().enumerate().filter(|(_, c)| **c != 0).map(|(i, _)| i % 500).max().unwrap() as i32;
        assert!(rechts <= b * 2 / 64 && rechts > b * 2 / 64 - 6, "{rechts} von {}", b * 2 / 64);
        // Ziffern der Uhr gleich breit
        let u17 = u.stil(17).unwrap();
        assert_eq!(u.breite64(u17, "11:11".chars()), u.breite64(u17, "00:00".chars()));
    }
}
