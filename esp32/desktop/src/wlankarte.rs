//! WLAN-Karte (Z88), Reiter „Karte“ der WLAN-Analyse: Mit dem Finger Wände
//! zeichnen, durch die Wohnung gehen und antippen, wo man steht – an der
//! Stelle wird das Signal des verbundenen Netzes gemessen. Dazwischen wird
//! gerechnet und eingefärbt: grün gut, gelb mittel, rot schlecht. Die Karte
//! bleibt gespeichert (`/sys/settings/wlankarte.txt`).

use crate::ui::{self, Lage, Schrift, Zeichen};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::{datei, sys, wlan};

const DATEI: &str = "/sys/settings/wlankarte.txt";
/// Fläche der Karte im Fenster der WLAN-Analyse.
pub const FLAECHE: Lage = (10, 58, 570, 164);
/// Knöpfe rechts oben.
const ZURUECK: Lage = (432, 6, 68, 44);
const NEU: Lage = (508, 6, 68, 44);
const FUSS: Lage = (10, 226, 570, 24);
pub const K_ZURUECK: u32 = 40;
pub const K_NEU: u32 = 41;
/// Höchstens so viele Messpunkte und Punkte je Wand.
const MESSUNGEN: usize = 60;
const WAENDE: usize = 60;
/// So viele Werte ergeben eine Messung, alle … Hundertstel einer (der
/// Kern fragt den Funkteil derweil alle 0,5 s).
const WERTE: i32 = 4;
const TAKT: u32 = 50;

/// Zuletzt gezeichnet: Messpunkte << 16 | Wände (für Tests).
static GEZEICHNET: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn gezeichnet() -> (u32, u32) {
    let v = GEZEICHNET.load(Relaxed);
    (v >> 16, v & 0xFFFF)
}

#[derive(Clone, Debug, PartialEq)]
enum Eintrag {
    /// Messpunkt: x, y in der Karte, dBm
    Punkt(i32, i32, i32),
    Wand(Vec<(i32, i32)>),
}

/// Laufende Messung: Stelle, Summe, Zahl der Werte, wann der nächste kommt.
struct Messung {
    x: i32,
    y: i32,
    summe: i32,
    n: i32,
    naechster: u32,
}

#[derive(Default)]
pub struct Karte {
    eintraege: Vec<Eintrag>,
    /// mit „Neu“ geleert: „Zurück“ holt sie wieder
    vorher: Vec<Eintrag>,
    messung: Option<Messung>,
    /// Wand, die der Finger gerade zieht
    zieht: Option<(Vec<(i32, i32)>, bool)>,
    /// Hinweis unter der Karte statt des Signals
    hinweis: Option<&'static str>,
    geladen: bool,
}

fn text(e: &[Eintrag]) -> String {
    let mut s = String::from("# x y dBm / Wand: x y x y ...\n");
    for e in e {
        match e {
            Eintrag::Punkt(x, y, r) => s.push_str(&format!("p {x} {y} {r}\n")),
            Eintrag::Wand(w) => {
                s.push('w');
                w.iter().for_each(|(x, y)| s.push_str(&format!(" {x} {y}")));
                s.push('\n');
            }
        }
    }
    s
}

fn lesen(s: &str) -> Vec<Eintrag> {
    let in_karte = |x: i32, y: i32| (0..FLAECHE.2).contains(&x) && (0..FLAECHE.3).contains(&y);
    s.lines()
        .filter_map(|z| {
            let mut w = z.split_ascii_whitespace();
            let art = w.next()?;
            let v: Vec<i32> = w.map(str::parse).collect::<Result<_, _>>().ok()?;
            match (art, v.as_slice()) {
                ("p", &[x, y, r]) if in_karte(x, y) && (-120..=0).contains(&r) => Some(Eintrag::Punkt(x, y, r)),
                ("w", v) if v.len() >= 4 && v.len() % 2 == 0 => {
                    let p: Vec<(i32, i32)> = v.chunks_exact(2).map(|p| (p[0], p[1])).collect();
                    p.iter().all(|&(x, y)| in_karte(x, y)).then_some(Eintrag::Wand(p))
                }
                _ => None,
            }
        })
        .take(MESSUNGEN + WAENDE)
        .collect()
}

/// Farbe zu dBm (mal 16): grün ab −50, gelb −67, orange −75, rot ab −85.
fn farbe(wert: i32) -> u32 {
    const STUFEN: [(i32, u32); 4] = [(-85 * 16, 0xE0383A), (-75 * 16, 0xF08A24), (-67 * 16, 0xF2CB2E), (-50 * 16, 0x22B455)];
    if wert <= STUFEN[0].0 {
        return STUFEN[0].1;
    }
    for p in STUFEN.windows(2) {
        if wert < p[1].0 {
            return kern::thema::misch(p[0].1, p[1].1, (wert - p[0].0) * 256 / (p[1].0 - p[0].0));
        }
    }
    STUFEN[3].1
}

/// Signal an der Stelle (x, y) aus den Messpunkten (nach Abstand gewichtet):
/// dBm mal 16 und Deckung 0–32 (weit weg von jeder Messung durchsichtig).
fn feld(punkte: &[(i32, i32, i32)], x: i32, y: i32) -> (i32, i32) {
    let (mut summe, mut gewicht, mut nah) = (0f32, 0f32, f32::MAX);
    for &(px, py, r) in punkte {
        let d2 = ((x - px) * (x - px) + (y - py) * (y - py)) as f32 + 40.0;
        let g = 1.0 / (d2 * d2);
        summe += g * r as f32;
        gewicht += g;
        nah = nah.min(d2);
    }
    if gewicht <= 0.0 {
        return (0, 0);
    }
    // bis 60 Punkte Abstand voll, ab 190 nichts mehr
    let a = ((190.0 - nah.sqrt()) / 130.0).clamp(0.0, 1.0);
    ((summe / gewicht * 16.0) as i32, (a * 22.0) as i32)
}

/// Kurzes Wort zum Signal.
fn wort(dbm: i32) -> &'static str {
    match dbm {
        -55.. => t("excellent", "sehr gut"),
        -67..=-56 => t("good", "gut"),
        -76..=-68 => t("fair", "mässig"),
        _ => t("weak", "schwach"),
    }
}

impl Karte {
    fn punkte(&self) -> Vec<(i32, i32, i32)> {
        self.eintraege.iter().filter_map(|e| if let Eintrag::Punkt(x, y, r) = e { Some((*x, *y, *r)) } else { None }).collect()
    }

    /// Zahl der Messpunkte und Wände.
    pub fn zahl(&self) -> (usize, usize) {
        let p = self.punkte().len();
        (p, self.eintraege.len() - p)
    }

    pub fn oeffnen(&mut self) {
        if !self.geladen {
            self.geladen = true;
            let mut d = vec![0u8; 32 * 1024];
            let (c, n) = datei::lesen(DATEI, 0, &mut d);
            if c == datei::OK || c == datei::EOF {
                d.truncate(n as usize);
                self.eintraege = lesen(&String::from_utf8_lossy(&d));
            }
        }
    }

    fn speichern(&mut self) {
        let (c, _) = datei::erstellen(DATEI, text(&self.eintraege).as_bytes());
        self.hinweis = (c != datei::OK).then_some(t("Could not save the map", "Karte nicht gespeichert"));
    }

    pub fn knopf(&mut self, id: u32) {
        match id {
            K_ZURUECK => {
                if self.eintraege.is_empty() {
                    self.eintraege = std::mem::take(&mut self.vorher);
                } else {
                    self.eintraege.pop();
                }
            }
            K_NEU if !self.eintraege.is_empty() => self.vorher = std::mem::take(&mut self.eintraege),
            _ => return,
        }
        self.messung = None;
        self.speichern();
    }

    /// Finger in der Karte bei (x, y), `los` = losgelassen. Liefert, ob neu zu
    /// zeichnen ist.
    pub fn finger(&mut self, ort: Option<(i32, i32)>) -> bool {
        match (ort, &mut self.zieht) {
            (Some((x, y)), z) => {
                let p = ((x - FLAECHE.0).clamp(0, FLAECHE.2 - 1), (y - FLAECHE.1).clamp(0, FLAECHE.3 - 1));
                match z {
                    None => {
                        *z = Some((vec![p], false));
                        false
                    }
                    Some((v, bewegt)) => {
                        let l = *v.last().unwrap_or(&p);
                        let d = (p.0 - l.0).abs().max((p.1 - l.1).abs());
                        // erst ab 10 Punkten ist es eine Wand
                        if d < if *bewegt { 5 } else { 10 } || v.len() >= 200 {
                            return false;
                        }
                        *bewegt = true;
                        v.push(p);
                        true
                    }
                }
            }
            (None, z) => {
                let Some((v, bewegt)) = z.take() else { return false };
                let (punkte, waende) = self.zahl();
                if bewegt {
                    if waende < WAENDE {
                        self.eintraege.push(Eintrag::Wand(gerade(&v)));
                        self.speichern();
                    }
                } else if !wlan::zustand().verbunden {
                    self.hinweis = Some(t("Connect to a Wi-Fi network first", "Zuerst mit einem WLAN verbinden"));
                } else if punkte < MESSUNGEN {
                    self.hinweis = None;
                    self.messung = Some(Messung { x: v[0].0, y: v[0].1, summe: 0, n: 0, naechster: sys::zeitzaehler().wrapping_add(TAKT) });
                }
                true
            }
        }
    }

    /// Reiter verlassen: eine angefangene Messung gälte sonst der Stelle, an
    /// der man später steht.
    pub fn verlassen(&mut self) {
        (self.messung, self.zieht, self.hinweis) = (None, None, None);
    }

    /// Läuft eine Messung? Dann oft [`Karte::takt`] rufen.
    pub fn misst(&self) -> bool {
        self.messung.is_some()
    }

    /// Messung weiterführen; liefert, ob neu zu zeichnen ist.
    pub fn takt(&mut self) -> bool {
        wlan::signal_schnell();
        let Some(m) = self.messung.as_mut() else { return false };
        let jetzt = sys::zeitzaehler();
        if jetzt.wrapping_sub(m.naechster) > u32::MAX / 2 {
            return false;
        }
        let z = wlan::zustand();
        if !z.verbunden {
            self.messung = None;
            self.hinweis = Some(t("The connection was lost", "Die Verbindung ist weg"));
            return true;
        }
        m.summe += z.rssi;
        m.n += 1;
        m.naechster = jetzt.wrapping_add(TAKT);
        if m.n >= WERTE {
            let e = Eintrag::Punkt(m.x, m.y, m.summe / m.n);
            sys::debug_text(&format!("WLAN-Karte: {} dBm bei {},{}", m.summe / m.n, m.x, m.y));
            self.messung = None;
            // nahe an einem alten Punkt: der neue Wert ersetzt ihn
            if let Eintrag::Punkt(x, y, _) = e {
                self.eintraege.retain(|a| !matches!(a, Eintrag::Punkt(ax, ay, _) if (ax - x).abs() < 14 && (ay - y).abs() < 14));
            }
            self.eintraege.push(e);
            self.speichern();
        }
        true
    }

    /// Knöpfe oben rechts (anstelle der Auto-Suche).
    pub fn knoepfe(&self) {
        let leer = self.eintraege.is_empty();
        let art = |aus: bool| if aus { ui::Art::Aus } else { ui::Art::Normal };
        ui::knopf_mit(K_ZURUECK, ZURUECK, art(leer && self.vorher.is_empty()), Some(Zeichen::Rueckgaengig), "");
        ui::knopf_mit(K_NEU, NEU, art(leer), Some(Zeichen::Papierkorb), "");
    }

    pub fn zeichnen(&self) {
        let f = ui::farben();
        let punkte = self.punkte();
        let (kx, ky, kw, kh) = FLAECHE;
        // Feld auf einem Raster von 6 Punkten, dazwischen gerade
        const R: i32 = 6;
        let sp = (kw / R + 2) as usize;
        let raster: Vec<(i32, i32)> =
            if punkte.is_empty() { Vec::new() } else { (0..kh / R + 2).flat_map(|j| (0..sp as i32).map(move |i| (i, j))).map(|(i, j)| feld(&punkte, i * R, j * R)).collect() };
        // Farben einmal rechnen: −90 … −45 dBm in Vierteln
        let palette: Vec<u16> = (0..=180).map(|i| kern::grafik::zu565(farbe(-90 * 16 + i * 4))).collect();
        sys::malen(|z| {
            ui::z_karte(z, f, FLAECHE);
            for y in 0..kh {
                if raster.is_empty() {
                    break;
                }
                let (j, fy) = ((y / R) as usize, y % R);
                let zeile = &raster[j * sp..(j + 2) * sp];
                // runde Ecken der Karte frei lassen
                let rand = [10, 7, 5, 4, 3, 2, 2, 1, 1, 1].get(y.min(kh - 1 - y) as usize).copied().unwrap_or(0);
                for x in rand..kw - rand {
                    let (i, fx) = ((x / R) as usize, x % R);
                    let m = |k: fn(&(i32, i32)) -> i32| {
                        let oben = k(&zeile[i]) * (R - fx) + k(&zeile[i + 1]) * fx;
                        let unten = k(&zeile[sp + i]) * (R - fx) + k(&zeile[sp + i + 1]) * fx;
                        (oben * (R - fy) + unten * fy) / (R * R)
                    };
                    let a = m(|p| p.1);
                    if a > 0 {
                        let i = ((m(|p| p.0) + 90 * 16) / 4).clamp(0, 180) as usize;
                        z.mischen565_bei(kx + x, ky + y, palette[i], a as u32);
                    }
                }
            }
        });
        sys::malen(|z| {
            for e in &self.eintraege {
                if let Eintrag::Wand(w) = e {
                    wand(z, w, f.text);
                }
            }
            if let Some((w, true)) = &self.zieht {
                wand(z, w, kern::thema::akzent());
            }
        });
        let schilder: Vec<(i32, i32, i32, String)> = punkte.iter().map(|&(x, y, r)| (kx + x, ky + y, r, r.to_string())).collect();
        sys::malen(|z| {
            for (x, y, r, s) in &schilder {
                z.scheibe(*x, *y, 14, 0xFFFFFF);
                z.scheibe(*x, *y, 10, farbe(r * 16));
                // Zahl darunter, am unteren Rand darüber
                let ty = if *y > ky + kh - 22 { y - 15 } else { y + 15 };
                let b = kern::glatt::breite(Schrift::Klein, s) + 8;
                let tx = (x - b / 2).clamp(kx + 2, kx + kw - b - 2);
                ui::z_schleier(z, (tx, ty - 7, b, 15), 7, (f.grund, 200));
                ui::z_mitte(z, tx, ty, b, Schrift::Klein, s, f.text);
            }
            if let Some(m) = &self.messung {
                let d = 16 + m.n * 6;
                ui::z_schleier(z, (kx + m.x - d / 2, ky + m.y - d / 2, d, d), d / 2, (kern::thema::akzent(), 110));
                z.scheibe(kx + m.x, ky + m.y, 12, kern::thema::akzent());
            }
            if self.eintraege.is_empty() && self.messung.is_none() && self.zieht.is_none() {
                let cx = kx + kw / 2;
                ui::z_mitte(z, kx + 20, ky + 60, kw - 40, Schrift::TextFett, t("Draw walls, then tap where you are", "Wände zeichnen, dann antippen, wo du stehst"), f.text);
                ui::z_mitte(z, kx + 20, ky + 84, kw - 40, Schrift::Klein, t("Each tap measures the signal at that place.", "Jeder Tipp misst dort das Signal."), f.text2);
                ui::z_zeichen(z, cx, ky + 30, 24, Zeichen::Ort, kern::thema::akzent_text());
            }
        });
        self.fuss();
        let (p, w) = self.zahl();
        GEZEICHNET.store((p as u32) << 16 | w as u32, Relaxed);
    }

    /// Unter der Karte: Signal hier und jetzt, rechts die Farben.
    pub fn fuss(&self) {
        let f = ui::farben();
        let (x, y, b, h) = FUSS;
        let cy = y + h / 2;
        let s = wlan::zustand();
        let (links, gut) = match (self.hinweis, &self.messung) {
            (Some(h), _) => (h.to_string(), false),
            (None, Some(_)) => (t("Measuring, stay there ...", "Misst, bleib kurz stehen ...").to_string(), true),
            _ if s.verbunden => (format!("{} dBm, {}", s.rssi, wort(s.rssi)), true),
            _ => (t("Not connected", "Nicht verbunden").to_string(), false),
        };
        let name = wlan::verbunden_mit().filter(|_| self.hinweis.is_none() && self.messung.is_none()).unwrap_or_default();
        sys::malen(|z| {
            ui::z_zeichen(z, x + 12, cy, 16, if gut { Zeichen::Wlan3 } else { Zeichen::Warnung }, if gut { f.text } else { f.orange });
            let w = ui::z_text(z, x + 26, cy, 260, Schrift::KleinFett, &links, f.text);
            ui::z_text(z, x + 26 + w + 10, cy, (250 - w).max(0), Schrift::Klein, &name, f.text2);
            // Farbleiste mit Beschriftung
            let (bx, bw) = (x + b - 220, 120);
            for i in 0..bw {
                z.rund(bx + i, cy - 4, 1, 8, kern::grafik::Ecken::rund(0), farbe(-88 * 16 + i * 40 * 16 / bw));
            }
            ui::z_rechts(z, bx - 8, cy, 70, Schrift::Klein, t("weak", "schwach"), f.text2);
            ui::z_text(z, bx + bw + 8, cy, 90, Schrift::Klein, t("excellent", "sehr gut"), f.text2);
        });
    }
}

/// Fast gerade Striche werden gerade: Beginn und Ende genügen.
fn gerade(v: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let (Some(&a), Some(&b)) = (v.first(), v.last()) else { return v.to_vec() };
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = ((dx * dx + dy * dy) as f32).sqrt().max(1.0);
    let ab = v.iter().map(|p| (((p.0 - a.0) * dy - (p.1 - a.1) * dx) as f32 / l).abs()).fold(0.0, f32::max);
    if ab > 7.0 || l < 12.0 {
        return v.to_vec();
    }
    // nahezu waagrecht oder senkrecht: genau
    if dy.abs() * 8 < dx.abs() {
        vec![(a.0, (a.1 + b.1) / 2), (b.0, (a.1 + b.1) / 2)]
    } else if dx.abs() * 8 < dy.abs() {
        vec![((a.0 + b.0) / 2, a.1), ((a.0 + b.0) / 2, b.1)]
    } else {
        vec![a, b]
    }
}

fn wand(z: &mut Zeichner<'_>, w: &[(i32, i32)], farbe: u32) {
    let p = |q: (i32, i32)| ((FLAECHE.0 + q.0) * 10 + 5, (FLAECHE.1 + q.1) * 10 + 5);
    for s in w.windows(2) {
        z.strich(p(s[0]), p(s[1]), 30, farbe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datei_hin_und_zurueck() {
        let e = vec![Eintrag::Punkt(10, 20, -55), Eintrag::Wand(vec![(0, 0), (100, 0), (100, 80)])];
        assert_eq!(lesen(&text(&e)), e);
        // Unsinn und Punkte ausserhalb zählen nicht
        assert!(lesen("p 10 20\np 9999 5 -50\nw 1 2 3\nx 1 2 3\np a b c\np 5 5 -500").is_empty());
    }

    #[test]
    fn feld_trifft_die_messungen() {
        let p = [(100, 80, -40), (400, 80, -80)];
        assert!((feld(&p, 100, 80).0 / 16 + 40).abs() <= 1 && (feld(&p, 400, 80).0 / 16 + 80).abs() <= 1);
        // in der Mitte dazwischen, nah deckend, weit weg durchsichtig
        let m = feld(&p, 250, 80);
        assert!((-62 * 16..-58 * 16).contains(&m.0), "{m:?}");
        assert!(feld(&p, 100, 80).1 >= 20 && feld(&[(0, 0, -50)], 500, 100).1 == 0);
        assert_eq!(feld(&[], 5, 5), (0, 0));
    }

    #[test]
    fn farben_von_rot_nach_gruen() {
        let r = |c: u32| ((c >> 16) as i32, (c >> 8 & 255) as i32);
        let (schlecht, gut) = (r(farbe(-95 * 16)), r(farbe(-40 * 16)));
        assert!(schlecht.0 > 200 && schlecht.1 < 80 && gut.0 < 80 && gut.1 > 150);
    }

    #[test]
    fn wackelige_striche_werden_gerade() {
        assert_eq!(gerade(&[(0, 10), (50, 13), (100, 12)]), vec![(0, 11), (100, 11)]);
        assert_eq!(gerade(&[(10, 0), (12, 40), (11, 90)]), vec![(10, 0), (10, 90)]);
        // ein Winkel bleibt einer
        assert_eq!(gerade(&[(0, 0), (80, 0), (80, 60)]).len(), 3);
    }
}
