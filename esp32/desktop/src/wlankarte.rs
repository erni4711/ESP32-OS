//! WLAN-Karte (Z88), Reiter „Karte“ der WLAN-Analyse: Mit dem Finger Wände
//! zeichnen, durch die Wohnung gehen und antippen, wo man steht – an der
//! Stelle wird das Signal des verbundenen Netzes gemessen. Dazwischen wird
//! gerechnet und eingefärbt: grün gut, gelb mittel, rot schlecht. Die Karte
//! bleibt gespeichert (`/sys/settings/wlankarte.txt`).

use crate::ui::{self, Lage, Schrift, Zeichen};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::grafik::{Zeichner, eckendeckung, eckensaum};
use kern::sprache::t;
use kern::{datei, sys, wlan};

const DATEI: &str = "/sys/settings/wlankarte.txt";
/// Fläche der Karte im Fenster der WLAN-Analyse (schmal: Stil „KolibriOS“).
const FLAECHE: Lage = (10, 58, 570, 164);
pub fn flaeche() -> Lage {
    let (x, y, b, h) = crate::kopf_breit(FLAECHE);
    (x, y, b, h + crate::wlananalyse::mehr())
}
/// So breit und hoch ist sie höchstens: Punkte am Rand gehen in einem
/// kleineren Fenster (Stil „KolibriOS“) nicht verloren.
const MAX: (i32, i32) = (594, 184);
/// Knöpfe rechts oben.
const ZURUECK: Lage = (432, 6, 68, 44);
const NEU: Lage = (508, 6, 68, 44);
pub const K_ZURUECK: u32 = 40;
pub const K_NEU: u32 = 41;
/// Höchstens so viele Messpunkte und Punkte je Wand.
const MESSUNGEN: usize = 60;
const WAENDE: usize = 60;
/// So viel von der Datei wird gelesen. Länger darf sie nicht werden: Der Rest
/// wäre beim nächsten Speichern weg.
const LESEN: usize = 32 * 1024;
/// So viele Werte ergeben eine Messung, alle … Hundertstel einer (der
/// Kern fragt den Funkteil derweil alle 0,5 s).
const WERTE: i32 = 4;
const TAKT: u32 = 50;
/// Kasten um das Stück vom letzten Punkt einer Wand bis zum Finger (unter 5
/// Punkten lang, mit der Dicke der Wand).
const SPITZE: i32 = 13;
/// So weit reicht der Kreis einer laufenden Messung.
const MESSKREIS: i32 = 8 + 3 * WERTE + 2;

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

/// Wand, die der Finger gerade zieht.
struct Strich {
    punkte: Vec<(i32, i32)>,
    /// weit genug vom Beginn: eine Wand und kein Tipp
    bewegt: bool,
    finger: (i32, i32),
    /// so viele Punkte davon stehen schon da
    fest: usize,
    /// was unter dem Stück vom letzten Punkt bis zum Finger liegt
    unter: ui::Darunter,
}

/// Was nach einem Schritt zu zeichnen ist.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Neu {
    Nichts,
    /// nur die Wand am Finger ([`Karte::strich_weiter`])
    Strich,
    /// ein Stück der Karte und die Zeile darunter ([`Karte::teil_zeichnen`])
    Teil(Lage),
    Alles,
}

/// Kasten um diese Punkte der Karte, `rand` breiter (Punkte des Fensters).
fn kasten(punkte: impl Iterator<Item = (i32, i32)>, rand: i32) -> Lage {
    let (fx, fy, fb, fh) = flaeche();
    let (x0, y0, x1, y1) = punkte.fold((fb, fh, 0, 0), |(x0, y0, x1, y1), (x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
    let (x0, y0) = ((x0 - rand).max(0), (y0 - rand).max(0));
    (fx + x0, fy + y0, (x1 + rand).min(fb) - x0, (y1 + rand).min(fh) - y0)
}

#[derive(Default)]
pub struct Karte {
    eintraege: Vec<Eintrag>,
    /// mit „Neu“ geleert: „Zurück“ holt sie wieder
    vorher: Vec<Eintrag>,
    messung: Option<Messung>,
    zieht: Option<Strich>,
    /// Hinweis unter der Karte statt des Signals
    hinweis: Option<&'static str>,
    geladen: bool,
    /// Speichern gescheitert: Das Neueste steht nur hier.
    ungesichert: bool,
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
    let in_karte = |x: i32, y: i32| (0..MAX.0).contains(&x) && (0..MAX.1).contains(&y);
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

/// Die gespeicherte Karte; `None`, wenn es die Datei gibt, sie sich aber
/// nicht lesen lässt – wer dann speichert, verlöre alles.
fn gespeichert() -> Option<Vec<Eintrag>> {
    let mut d = vec![0u8; LESEN];
    let (mut c, mut n) = datei::lesen(DATEI, 0, &mut d);
    if c == datei::NICHT_GEFUNDEN && datei::umbenennen(&format!("{DATEI}~"), crate::dateimanager::name_von(DATEI)) == datei::OK {
        // Strom weg mitten im Speichern: zu Ende bringen
        (c, n) = datei::lesen(DATEI, 0, &mut d);
    }
    match c {
        datei::NICHT_GEFUNDEN => Some(Vec::new()),
        datei::OK | datei::EOF => {
            d.truncate(n as usize);
            Some(lesen(&String::from_utf8_lossy(&d)))
        }
        _ => None,
    }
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
/// dBm mal 16 und Deckung 0–32 mal 16 (weit weg von jeder Messung
/// durchsichtig).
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
    ((summe / gewicht * 16.0) as i32, (a * 22.0 * 16.0) as i32)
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

    /// Passt noch eine Wand dazu (und danach alle Messpunkte)?
    fn wand_passt(&self) -> bool {
        self.zahl().1 < WAENDE && text(&self.eintraege).len() < LESEN - 3000
    }

    pub fn oeffnen(&mut self) {
        if !self.geladen {
            self.geladen = true;
            self.eintraege = gespeichert().unwrap_or_default();
        }
    }

    /// Frisch lesen, ändern, speichern: Ein zweites Fenster kann inzwischen
    /// selbst etwas eingezeichnet haben.
    fn aendern(&mut self, f: impl FnOnce(&mut Self)) {
        let fehler = t("Could not save the map", "Karte nicht gespeichert");
        if !self.ungesichert {
            let Some(v) = gespeichert() else {
                self.hinweis = Some(fehler);
                return;
            };
            self.eintraege = v;
        }
        f(self);
        let c = crate::dateimanager::ersetzen(DATEI, text(&self.eintraege).as_bytes());
        self.ungesichert = c != datei::OK;
        self.hinweis = self.ungesichert.then_some(fehler);
    }

    pub fn knopf(&mut self, id: u32) {
        match id {
            K_ZURUECK => {
                // was hier zuletzt dastand, nicht was ein zweites Fenster
                // seither eingezeichnet hat
                let letzter = self.eintraege.last().cloned();
                self.aendern(|k| match letzter {
                    Some(e) => {
                        if let Some(i) = k.eintraege.iter().rposition(|a| *a == e) {
                            k.eintraege.remove(i);
                        }
                    }
                    None => {
                        let vorher = std::mem::take(&mut k.vorher);
                        k.eintraege.splice(0..0, vorher);
                    }
                });
            }
            K_NEU if !self.eintraege.is_empty() => self.aendern(|k| k.vorher = std::mem::take(&mut k.eintraege)),
            _ => return,
        }
        self.messung = None;
    }

    /// Finger in der Karte bei (x, y), None = losgelassen.
    pub fn finger(&mut self, ort: Option<(i32, i32)>) -> Neu {
        match (ort, &mut self.zieht) {
            (Some((x, y)), z) => {
                let (kx, ky, kb, kh) = flaeche();
                let p = ((x - kx).clamp(0, kb - 1), (y - ky).clamp(0, kh - 1));
                match z {
                    None => {
                        *z = Some(Strich { punkte: vec![p], bewegt: false, finger: p, fest: 1, unter: ui::Darunter::neu(1, (SPITZE, SPITZE), kern::mass::display()) });
                        Neu::Nichts
                    }
                    Some(s) => {
                        let l = *s.punkte.last().unwrap_or(&p);
                        let d = (p.0 - l.0).abs().max((p.1 - l.1).abs());
                        // erst ab 10 Punkten ist es eine Wand
                        if s.finger == p || d < 10 && !s.bewegt || s.punkte.len() >= 200 {
                            return Neu::Nichts;
                        }
                        s.finger = p;
                        if d >= 5 {
                            s.punkte.push(p);
                        }
                        // (die erste verdrängt den Hinweis)
                        if !core::mem::replace(&mut s.bewegt, true) && self.eintraege.is_empty() { Neu::Alles } else { Neu::Strich }
                    }
                }
            }
            (None, z) => {
                let Some(Strich { punkte: v, bewegt, .. }) = z.take() else { return Neu::Nichts };
                let punkte = self.zahl().0;
                if bewegt {
                    if self.wand_passt() {
                        let wand = gerade(&v);
                        let teil = kasten(v.iter().chain(&wand).copied(), 5);
                        let davor = self.eintraege.len();
                        self.aendern(|k| {
                            if k.wand_passt() {
                                k.eintraege.push(Eintrag::Wand(wand));
                            }
                        });
                        // Ab der ersten gehen die Knöpfe; kam aus einem
                        // zweiten Fenster noch etwas dazu, ist mehr neu.
                        return if davor == 0 || self.eintraege.len() != davor + 1 { Neu::Alles } else { Neu::Teil(teil) };
                    }
                    self.hinweis = Some(t("The map is full", "Die Karte ist voll"));
                } else if !wlan::zustand().verbunden {
                    self.hinweis = Some(t("Connect to a Wi-Fi network first", "Zuerst mit einem WLAN verbinden"));
                } else if punkte < MESSUNGEN {
                    self.hinweis = None;
                    self.messung = Some(Messung { x: v[0].0, y: v[0].1, summe: 0, n: 0, naechster: sys::zeitzaehler().wrapping_add(TAKT) });
                    if !self.eintraege.is_empty() {
                        return Neu::Teil(kasten([v[0]].into_iter(), MESSKREIS));
                    }
                }
                Neu::Alles
            }
        }
    }

    /// Die Wand bis zum Finger verlängern, ohne den Rest der Karte. false: Sie
    /// liefe über die Zahl eines Messpunkts, und die gehört darüber.
    pub fn strich_weiter(&mut self) -> bool {
        let punkte = self.punkte();
        let Some(s) = &mut self.zieht else { return true };
        let frei = |von: (i32, i32), nach: (i32, i32)| {
            punkte.iter().all(|&(x, y, _)| {
                let weg = |p: i32, a: i32, b: i32| (a.min(b) - p).max(p - a.max(b));
                weg(x, von.0, nach.0) > 34 || weg(y, von.1, nach.1) > 26
            })
        };
        if !s.punkte[s.fest - 1..].windows(2).all(|w| frei(w[0], w[1])) {
            return false;
        }
        let letzter = s.punkte[s.punkte.len() - 1];
        sys::malen(|z| {
            s.unter.zurueck(z);
            wand(z, &s.punkte[s.fest - 1..], kern::thema::akzent());
            s.fest = s.punkte.len();
            if s.finger != letzter && frei(letzter, s.finger) {
                let (kx, ky, ..) = flaeche();
                let ecke = (kx + letzter.0.min(s.finger.0) - 4, ky + letzter.1.min(s.finger.1) - 4);
                s.unter.malen(z, (ecke.0, ecke.1, SPITZE, SPITZE), (0, 0), |z| wand(z, &[letzter, s.finger], kern::thema::akzent()));
            }
        });
        true
    }

    /// Die ganze Karte steht neu da: samt den Punkten der Wand am Finger.
    pub fn strich_neu(&mut self) {
        if let Some(s) = &mut self.zieht {
            s.fest = s.punkte.len();
            s.unter = ui::Darunter::neu(1, (SPITZE, SPITZE), kern::mass::display());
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

    /// Messung weiterführen.
    pub fn takt(&mut self) -> Neu {
        wlan::signal_schnell();
        let Some(m) = self.messung.as_mut() else { return Neu::Nichts };
        let jetzt = sys::zeitzaehler();
        if jetzt.wrapping_sub(m.naechster) > u32::MAX / 2 {
            return Neu::Nichts;
        }
        let z = wlan::zustand();
        if !z.verbunden {
            self.messung = None;
            self.hinweis = Some(t("The connection was lost", "Die Verbindung ist weg"));
            return Neu::Alles;
        }
        m.summe += z.rssi;
        m.n += 1;
        m.naechster = jetzt.wrapping_add(TAKT);
        if m.n >= WERTE {
            let e = Eintrag::Punkt(m.x, m.y, m.summe / m.n);
            sys::debug_text(&format!("WLAN-Karte: {} dBm bei {},{}", m.summe / m.n, m.x, m.y));
            self.messung = None;
            self.aendern(|k| {
                // nahe an einem alten Punkt: der neue Wert ersetzt ihn
                if let Eintrag::Punkt(x, y, _) = e {
                    k.eintraege.retain(|a| !matches!(a, Eintrag::Punkt(ax, ay, _) if (ax - x).abs() < 14 && (ay - y).abs() < 14));
                }
                if k.zahl().0 < MESSUNGEN {
                    k.eintraege.push(e);
                }
            });
            return Neu::Alles;
        }
        if self.zieht.is_some() { Neu::Alles } else { Neu::Teil(kasten([(m.x, m.y)].into_iter(), MESSKREIS)) }
    }

    /// Knöpfe oben rechts (anstelle der Auto-Suche).
    pub fn knoepfe(&self) {
        let leer = self.eintraege.is_empty();
        let art = |aus: bool| if aus { ui::Art::Aus } else { ui::Art::Normal };
        // bündig mit der Karte darunter
        let oben = |l: Lage, links: i32| if kern::thema::oldschool() { l } else { crate::kopf_rechts((l.0 - links, l.1, l.2 + 4, l.3)) };
        ui::knopf_mit(K_ZURUECK, oben(ZURUECK, 4), art(leer && self.vorher.is_empty()), Some(Zeichen::Rueckgaengig), "");
        ui::knopf_mit(K_NEU, oben(NEU, 0), art(leer), Some(Zeichen::Papierkorb), "");
    }

    pub fn zeichnen(&self) {
        self.karte_zeichnen(flaeche());
        self.fuss();
    }

    /// Nur das Stück `teil` und die Zeile darunter.
    pub fn teil_zeichnen(&self, teil: Lage) {
        ui::grund(teil);
        self.karte_zeichnen(teil);
        ui::grund(crate::wlananalyse::fuss_lage());
        self.fuss();
    }

    fn karte_zeichnen(&self, teil: Lage) {
        let f = ui::farben();
        let punkte = self.punkte();
        let (kx, ky, kw, kh) = flaeche();
        // Feld auf einem Raster von 6 Punkten, dazwischen gerade
        const R: i32 = 6;
        const RASTER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
        let sp = (kw / R + 2) as usize;
        let raster: Vec<(i32, i32)> =
            if punkte.is_empty() { Vec::new() } else { (0..kh / R + 2).flat_map(|j| (0..sp as i32).map(move |i| (i, j))).map(|(i, j)| feld(&punkte, i * R, j * R)).collect() };
        // Werte einer Zeile an den Stützstellen (Signal, Deckung)
        let mut stuetzen = vec![(0i32, 0i32); sp];
        // Farben einmal rechnen: −90 … −45 dBm in Vierteln
        let palette: Vec<u16> = (0..=180).map(|i| kern::grafik::zu565(farbe(-90 * 16 + i * 4))).collect();
        sys::malen(|z| z.nur(teil, |z| {
            ui::z_karte(z, f, (kx, ky, kw, kh));
            z.geraet(|z, l| {
            // Gerätepunkte; `R` ist der Abstand der Stützstellen
            let (tx, ty, tw, th) = l.kasten(teil.0, teil.1, teil.2, teil.3);
            let (kx, ky, gw, gh) = l.kasten(kx, ky, kw, kh);
            let f = l.mass.viertel();
            let ecke = if kern::thema::oldschool() { 0 } else { l.l(16) };
            for y in ty - ky..(ty - ky + th).min(gh) {
                if raster.is_empty() {
                    break;
                }
                let y4 = (y * 4 / f).min(kh - 1);
                let (j, fy) = ((y4 / R) as usize, y * 4 - y4 / R * R * f);
                let zeile = &raster[j * sp..(j + 2) * sp];
                // runde Ecken wie die Karte darunter
                let dy = y.min(gh - 1 - y);
                let (rand, saum) = eckensaum(dy, ecke);
                // Abstand der Stützstellen in Vierteln eines Gerätepunkts
                // (höchstens 48: Alles unten bleibt weit unter 32 Bit)
                let r = R * f;
                for (i, s) in stuetzen.iter_mut().enumerate() {
                    let (o, u) = (zeile[i], zeile[sp + i]);
                    *s = (o.0 * (r - fy) + u.0 * fy, o.1 * (r - fy) + u.1 * fy);
                }
                for x in rand.max(tx - kx)..(gw - rand).min(tx - kx + tw) {
                    let i = (x * 4 / r) as usize;
                    let fx = x * 4 - i as i32 * r;
                    let (l, n) = (stuetzen[i], stuetzen[i + 1]);
                    if l.1 | n.1 == 0 {
                        continue;
                    }
                    let m = |l: i32, n: i32| (l * (r - fx) + n * fx) / (r * r);
                    // geordnet gerastert: 22 Stufen Deckung wären als Ringe zu sehen
                    let a = (m(l.1, n.1) + RASTER[(y & 3) as usize][(x & 3) as usize]) >> 4;
                    let dx = x.min(gw - 1 - x);
                    let a = if dx < saum { a * eckendeckung(dx, dy, ecke) as i32 >> 5 } else { a };
                    if a > 0 {
                        let i = ((m(l.0, n.0) + 90 * 16) / 4).clamp(0, 180) as usize;
                        z.mischen565_bei(kx + x, ky + y, palette[i], a as u32);
                    }
                }
            }
            });
        }));
        sys::malen(|z| z.nur(teil, |z| {
            for e in &self.eintraege {
                if let Eintrag::Wand(w) = e {
                    wand(z, w, f.text);
                }
            }
            if let Some(s) = self.zieht.as_ref().filter(|s| s.bewegt) {
                wand(z, &s.punkte, kern::thema::akzent());
            }
        }));
        let schilder: Vec<(i32, i32, i32, String)> = punkte.iter().map(|&(x, y, r)| (kx + x, ky + y, r, crate::minus(&r.to_string()))).collect();
        sys::malen(|z| z.nur(teil, |z| {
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
        }));
        let (p, w) = self.zahl();
        GEZEICHNET.store((p as u32) << 16 | w as u32, Relaxed);
    }

    /// Unter der Karte: Signal hier und jetzt, rechts die Farben.
    pub fn fuss(&self) {
        let f = ui::farben();
        let (x, y, b, h) = crate::wlananalyse::fuss_lage();
        let cy = y + h / 2;
        let s = wlan::zustand();
        let (links, gut) = match (self.hinweis, &self.messung) {
            (Some(h), _) => (h.to_string(), false),
            (None, Some(_)) => (t("Measuring, stay there...", "Misst, bleib kurz stehen...").to_string(), true),
            _ if s.verbunden => (format!("{} dBm, {}", crate::minus(&s.rssi.to_string()), wort(s.rssi)), true),
            _ => (t("Not connected", "Nicht verbunden").to_string(), false),
        };
        let name = wlan::verbunden_mit().filter(|_| self.hinweis.is_none() && self.messung.is_none()).unwrap_or_default();
        sys::malen(|z| {
            ui::z_zeichen(z, x + 12, cy, 16, if gut { Zeichen::Wlan3 } else { Zeichen::Warnung }, if gut { f.text } else { f.orange });
            let w = ui::z_text(z, x + 26, cy, 260, Schrift::KleinFett, &links, f.text);
            ui::z_text(z, x + 26 + w + 10, cy, (250 - w).max(0), Schrift::Klein, &name, f.text2);
            // Farbleiste mit Beschriftung
            let gut = t("excellent", "sehr gut");
            let bw = 120;
            let bx = if kern::thema::oldschool() { x + b - 220 } else { x + b - 14 - bw - kern::glatt::breite(Schrift::Klein, gut) };
            for i in 0..bw {
                z.rund(bx + i, cy - 4, 1, 8, kern::grafik::Ecken::rund(0), farbe(-88 * 16 + i * 40 * 16 / bw));
            }
            ui::z_rechts(z, bx - 8, cy, 70, Schrift::Klein, t("weak", "schwach"), f.text2);
            ui::z_text(z, bx + bw + 8, cy, 90, Schrift::Klein, gut, f.text2);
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
    let (kx, ky, ..) = flaeche();
    let p = |q: (i32, i32)| ((kx + q.0) * 10 + 5, (ky + q.1) * 10 + 5);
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
        assert!(feld(&p, 100, 80).1 >= 20 * 16 && feld(&[(0, 0, -50)], 500, 100).1 == 0);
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
