//! Paare (Gedächtnisspiel): 24 verdeckte Karten, je zwei mit demselben
//! Bild (Symbole des Systems, jedes Spiel eine andere Auswahl). Zwei Karten
//! antippen: gleiche Bilder bleiben offen, sonst drehen sie sich nach
//! kurzer Zeit wieder um (oder sofort beim nächsten Tipp). Ziel: alle Paare
//! mit möglichst wenigen Zügen; der beste Wert steht in den Einstellungen
//! (`best_pairs`).

use crate::konfig;
use crate::schlange::{spielkarte, z_wert};
use crate::shell::symbol_eigen;
use crate::spielstand::{Stand, Uhr};
use crate::ui::{self, Art, Lage, Schrift};
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::sys;
use kern::thema::{Farben, Grundart, misch, oldschool};

// Fenster über die ganze Breite – Arbeitsbereich 630 × 259
pub const FX: i32 = 0;
pub const FY: i32 = 0;
pub const FW: i32 = 640;
pub const FH: i32 = 312;

pub const SPALTEN: usize = 6;
pub const ZEILEN: usize = 4;
pub const KARTEN: usize = SPALTEN * ZEILEN;
/// Karten (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 10;
pub const BY: i32 = 8;
pub const KW: i32 = 66;
pub fn kh() -> i32 {
    54 + crate::hoeher(24) / ZEILEN as i32
}
pub const LUECKE: i32 = 8;
/// Alle Karten zusammen
fn spielfeld() -> Lage {
    (BX, BY, SPALTEN as i32 * (KW + LUECKE) - LUECKE, ZEILEN as i32 * (kh() + LUECKE) - LUECKE)
}
/// Spalte rechts: Werte in zwei Spalten, unten „Neues Spiel“
const SX: i32 = BX + SPALTEN as i32 * (KW + LUECKE) - LUECKE + 14;
const SW: i32 = 160;
/// „12/12“ und „12:34“ sind in der grossen Pixelschrift genau so breit
const WERT_W: i32 = SW / 2;
fn neu_lage() -> Lage {
    (SX, BY + spielfeld().3 - 44, SW, 44)
}
pub const K_NEU: u32 = 10;
/// Symbolgrösse auf der Karte
const BILD: u32 = 44;
/// Zwei falsche Karten bleiben so lange offen (Hundertstel)
const ZEIGEN: u32 = 90;

/// Symbole, aus denen jedes Spiel zwölf zieht (gut unterscheidbar).
const MOTIVE: [usize; 20] = [0, 4, 5, 9, 27, 31, 46, 52, 59, 65, 81, 82, 97, 101, 110, 119, 120, 125, 128, 130];
/// Z167: dafür die farbigen Formen, wenn neue Symbole gewählt sind.
const FORMEN: [usize; 20] = [0, 5, 9, 35, 43, 50, 51, 52, 53, 56, 58, 59, 65, 70, 71, 76, 82, 98, 125, 130];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Gewonnen,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    /// Motiv-Nummer (0..12) je Karte
    pub karte: [u8; KARTEN],
    pub gefunden: [bool; KARTEN],
    /// offen, aber noch nicht gefunden (höchstens zwei)
    pub offen: Vec<usize>,
    /// Symbolnummer je Motiv
    pub motive: [usize; KARTEN / 2],
    pub zuege: u32,
    pub zustand: Zustand,
    zufall: u32,
}

impl Spiel {
    pub fn neu(saat: u32) -> Spiel {
        let mut s = Spiel {
            karte: core::array::from_fn(|i| (i / 2) as u8),
            gefunden: [false; KARTEN],
            offen: Vec::new(),
            motive: [0; KARTEN / 2],
            zuege: 0,
            zustand: Zustand::Bereit,
            zufall: saat.max(1),
        };
        let mut m = MOTIVE;
        s.mischen(&mut m);
        s.motive.copy_from_slice(&m[..KARTEN / 2]);
        let mut k = s.karte;
        s.mischen(&mut k);
        s.karte = k;
        s
    }

    fn zufall(&mut self) -> u32 {
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    fn mischen<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.zufall() as usize % (i + 1);
            v.swap(i, j);
        }
    }

    /// Für die Datei: Zeit, Züge, die zwölf Symbole, je Karte Motiv und ob
    /// gefunden; leer, wenn nichts angefangen ist.
    pub fn packen(&self, uhr: &Uhr) -> Vec<u8> {
        if self.zustand != Zustand::Laeuft {
            return Vec::new();
        }
        let mut v = uhr.bytes().to_vec();
        v.extend(self.zuege.to_le_bytes());
        v.extend(self.motive.iter().map(|&m| m as u8));
        v.extend(self.karte.iter().zip(&self.gefunden).map(|(&k, &g)| k | u8::from(g) << 7));
        v
    }

    pub fn auspacken(d: &[u8]) -> Option<(Spiel, Uhr)> {
        let d: &[u8; 8 + KARTEN / 2 + KARTEN] = d.try_into().ok()?;
        let mut s = Spiel::neu(sys::zeitzaehler());
        s.zuege = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
        s.motive = core::array::from_fn(|i| d[8 + i].into());
        let karten = &d[8 + KARTEN / 2..];
        s.karte = core::array::from_fn(|i| (karten[i] & 127) % (KARTEN / 2) as u8);
        s.gefunden = core::array::from_fn(|i| karten[i] >> 7 != 0);
        s.zustand = Zustand::Laeuft;
        Some((s, Uhr::aus([d[0], d[1], d[2], d[3]])))
    }

    pub fn paare(&self) -> usize {
        self.gefunden.iter().filter(|&&g| g).count() / 2
    }

    pub fn sichtbar(&self, i: usize) -> bool {
        self.gefunden[i] || self.offen.contains(&i)
    }

    /// Zwei offene, verschiedene Karten wieder umdrehen; liefert sie.
    pub fn zudecken(&mut self) -> Vec<usize> {
        if self.offen.len() == 2 {
            core::mem::take(&mut self.offen)
        } else {
            Vec::new()
        }
    }

    /// Karte `i` antippen; liefert die Karten, die neu zu zeichnen sind.
    pub fn tippen(&mut self, i: usize) -> Vec<usize> {
        if i >= KARTEN || self.zustand == Zustand::Gewonnen || self.sichtbar(i) {
            return Vec::new();
        }
        // zwei falsche sind noch offen: erst umdrehen
        let mut neu = self.zudecken();
        self.zustand = Zustand::Laeuft;
        self.offen.push(i);
        neu.push(i);
        if let [a, b] = self.offen[..] {
            self.zuege += 1;
            if self.karte[a] == self.karte[b] {
                self.gefunden[a] = true;
                self.gefunden[b] = true;
                self.offen.clear();
                neu.extend([a, b]);
                if self.paare() == KARTEN / 2 {
                    self.zustand = Zustand::Gewonnen;
                }
            }
        }
        neu
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das erste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Letzter Stand als Text („Zuege 3, Paare 1, offen 0, Zeit 12, Laeuft“).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte von Karte `i` – für Tests.
pub fn karte_mitte(i: usize) -> (i32, i32) {
    let (x, y) = karte_lage(i);
    (x + KW / 2, y + kh() / 2)
}

fn karte_lage(i: usize) -> (i32, i32) {
    (BX + (i % SPALTEN) as i32 * (KW + LUECKE), BY + (i / SPALTEN) as i32 * (kh() + LUECKE))
}

fn karte_bei(x: i32, y: i32) -> Option<usize> {
    (0..KARTEN).find(|&i| {
        let (kx, ky) = karte_lage(i);
        x >= kx && y >= ky && x < kx + KW && y < ky + kh()
    })
}

/// Bild je Motiv (einmal je Spiel entpackt und vergrössert), sobald es
/// gebraucht wird: Zu Beginn liegen alle Karten verdeckt, und zwölf Symbole
/// auspacken dauert am Board eine Viertelsekunde.
type Bilder = [Option<kolibri::dekoder::Rgba>; KARTEN / 2];

/// Karte `i` samt ihrem Schatten neu: verdeckt in der Akzentfarbe getönt,
/// offen eine helle Karte mit Ring, gefunden flach und grünlich. (Ihre Ränder
/// stossen aneinander: Im frischen Fenster ist kein Grund zu füllen.)
fn karte_malen(z: &mut Zeichner<'_>, f: &Farben, s: &Spiel, bilder: &Bilder, i: usize, frisch: bool) {
    let (x, y) = karte_lage(i);
    let l = (x, y, KW, kh());
    if !frisch {
        kern::fenster::grund_malen(z, mit_rand(i), Grundart::Grund);
    }
    let akzent = kern::thema::akzent();
    if !s.sichtbar(i) {
        if oldschool() {
            ui::z_perle(z, l, 0, (misch(f.grund, akzent, 110), 256));
        } else {
            ui::z_schleier(z, l, 12, (akzent, if f.dunkel { 104 } else { 72 }));
        }
        let stern = if f.dunkel { misch(akzent, 0xFFFFFF, 70) } else { misch(akzent, f.grund, 100) };
        ui::z_zeichen(z, x + KW / 2, y + kh() / 2, 24, ui::Zeichen::SternVoll, stern);
        return;
    }
    // auch im dunklen Design eine helle Karte: viele Symbole sind dunkel
    let papier = if f.dunkel { 0xE6EAF2 } else { 0xFFFFFF };
    if s.gefunden[i] {
        ui::z_schleier(z, l, 12, (misch(papier, f.gruen, 56), 256));
    } else {
        ui::z_perle(z, l, 12, (akzent, 256));
        ui::z_schleier(z, (x + 2, y + 2, KW - 4, kh() - 4), 10, (papier, 256));
    }
    if let Some(b) = &bilder[s.karte[i] as usize] {
        z.bild_mitte(&b.px, b.w as i32, b.h as i32, x + KW / 2, y + kh() / 2);
    }
}

/// Karte `i` samt Schatten.
fn mit_rand(i: usize) -> ui::Lage {
    let ((x, y), rand) = (karte_lage(i), LUECKE / 2);
    (x - rand, y - rand, KW + LUECKE, kh() + LUECKE)
}

/// Z134: So lange dreht sich eine Karte um (ms).
const DREHEN: f32 = 220.0;

/// Eine Karte, die sich umdreht: Beide Seiten stehen fertig da, für jedes
/// Bild werden sie nur noch schmaler.
struct Gedreht {
    i: usize,
    /// Punkte des Grunds, der alten und der neuen Seite
    px: Vec<u16>,
}

impl Gedreht {
    /// Belegt Platz (vor [`sys::malen`]); `None`: keiner da.
    fn neu(i: usize) -> Option<Gedreht> {
        let (mass, (_, _, b, h)) = (kern::mass::display(), mit_rand(i));
        let n = 3 * ((mass.laenge(b) + 1) * (mass.laenge(h) + 1)) as usize;
        Some(Gedreht { i, px: ui::punkte(n)? })
    }

    /// Die alte Seite steht noch da; `neue` malt die andere darüber.
    fn merken(&mut self, z: &mut Zeichner<'_>, neue: impl FnOnce(&mut Zeichner<'_>)) {
        let l = mit_rand(self.i);
        let mut lesen = |z: &mut Zeichner<'_>, teil: usize| {
            z.geraet(|g, m| {
                let (x, y, b, h) = m.kasten(l.0, l.1, l.2, l.3);
                for (j, zeile) in (y..y + h).zip(self.px[teil * (b * h) as usize..].chunks_exact_mut(b as usize)) {
                    g.zeile_lesen(x, j, zeile);
                }
            });
        };
        lesen(z, 1);
        neue(z);
        lesen(z, 2);
        kern::fenster::grund_malen(z, l, Grundart::Grund);
        lesen(z, 0);
    }

    /// Alte oder neue Seite auf `anteil` (0–1) ihrer Breite gestaucht.
    fn malen(&self, z: &mut Zeichner<'_>, neue: bool, anteil: f32) {
        let l = mit_rand(self.i);
        z.geraet(|g, m| {
            let (x, y, b, h) = m.kasten(l.0, l.1, l.2, l.3);
            let (breit, n) = (b as usize, (b * h) as usize);
            // je Spalte: aus welchen zwei Punkten der Seite (Anteil des
            // zweiten in 32steln); ausserhalb der Grund
            let mitte = b as f32 / 2.0;
            let spalten: Vec<Option<(usize, u32)>> = (0..b)
                .map(|i| {
                    let q = (i as f32 + 0.5 - mitte) / anteil + mitte - 0.5;
                    (q >= 0.0 && q < (b - 1) as f32).then(|| (q as usize, (q.fract() * 32.0) as u32))
                })
                .collect();
            let mut zeile = vec![0u16; breit];
            let seite = &self.px[if neue { 2 * n } else { n }..];
            for (j, (grund, seite)) in (y..y + h).zip(self.px[..n].chunks_exact(breit).zip(seite.chunks_exact(breit))) {
                for ((q, g), s) in zeile.iter_mut().zip(grund).zip(&spalten) {
                    *q = s.map_or(*g, |(i, a)| kern::grafik::mischen565(seite[i], seite[i + 1], a));
                }
                g.zeile565(x, j, &zeile);
            }
        });
    }
}

/// Die Karten drehen sich um; `s` ist der Stand danach.
fn umdrehen_zeigen(s: &Spiel, bilder: &Bilder, karten: &[usize]) {
    let f = ui::farben();
    let Some(mut gedreht) = karten.iter().map(|&i| Gedreht::neu(i)).collect::<Option<Vec<_>>>() else { return };
    sys::neuzeichnen(3);
    sys::malen(|z| {
        for g in &mut gedreht {
            let i = g.i;
            g.merken(z, |z| karte_malen(z, f, s, bilder, i, false));
            g.malen(z, false, 1.0);
        }
    });
    sys::neuzeichnen(2);
    let t0 = sys::zeit_ns();
    loop {
        let t = sys::bild_zeit().saturating_sub(t0) as f32 / (DREHEN * 1e6);
        if t >= 1.0 {
            return;
        }
        // (ganz von der Seite wäre sie einen Augenblick weg)
        let anteil = (t * core::f32::consts::PI).cos().abs().max(0.08);
        sys::malen(|z| {
            for g in &gedreht {
                g.malen(z, t >= 0.5, anteil);
            }
        });
        sys::warten_bild();
    }
}

fn zeit_text(sekunden: u32) -> String {
    format!("{}:{:02}", sekunden / 60, sekunden % 60)
}

/// Züge, Paare, Zeit und Bestwert; `nur_zeit` für die laufende Sekunde.
fn werte_zeichnen(s: &Spiel, sekunden: u32, bester: u32, nur_zeit: bool) {
    let f = ui::farben();
    let (x2, y2) = (SX + WERT_W, BY + 48);
    let zeit = zeit_text(sekunden);
    if nur_zeit {
        ui::grund((SX, y2, WERT_W, 36));
        sys::malen(|z| z_wert(z, f, (SX, y2, WERT_W), t("Time", "Zeit"), &zeit));
    } else {
        let (zuege, paare) = (s.zuege.to_string(), format!("{}/{}", s.paare(), KARTEN / 2));
        let best = if bester > 0 { bester.to_string() } else { if kern::thema::oldschool() { "-" } else { "–" }.into() };
        ui::grund((SX, BY, SW, 84));
        sys::malen(|z| {
            z_wert(z, f, (SX, BY, WERT_W), t("Moves", "Züge"), &zuege);
            z_wert(z, f, (x2, BY, WERT_W), t("Pairs", "Paare"), &paare);
            z_wert(z, f, (SX, y2, WERT_W), t("Time", "Zeit"), &zeit);
            z_wert(z, f, (x2, y2, WERT_W), t("Best", "Rekord"), &best);
        });
    }
    ZULETZT.setzen(&format!("Zuege {}, Paare {}, offen {}, Zeit {sekunden}, {:?}", s.zuege, s.paare(), s.offen.len(), s.zustand));
}

fn zeichnen(s: &Spiel, stand: &Stand, bilder: &Bilder, sekunden: u32, bester: u32, neuer_bestwert: bool) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH + crate::hoeher(24) - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Pairs", "Paare")));
    let anzahl = if s.zustand == Zustand::Gewonnen { (0, 0) } else { (SPALTEN as i32, ZEILEN as i32) };
    sys::tippfelder(&[kern::fenster::Tippfeld { lage: (BX, BY, KW, kh()), schritt: (KW + LUECKE, kh() + LUECKE), anzahl, rund: 8 }]);
    ui::seite();
    let f = ui::farben();
    sys::malen(|z| {
        for i in 0..KARTEN {
            karte_malen(z, f, s, bilder, i, true);
        }
    });
    if s.zustand != Zustand::Gewonnen {
        let zeilen = kern::glatt::umbrechen(Schrift::Klein, t("Tap two cards. Equal pictures stay open.", "Zwei Karten antippen. Gleiche Bilder bleiben offen."), SW);
        sys::malen(|z| {
            for (i, zeile) in zeilen.iter().enumerate() {
                ui::z_text(z, SX, BY + 112 + i as i32 * 18, SW, Schrift::Klein, zeile, f.text2);
            }
        });
    }
    ui::knopf(K_NEU, neu_lage(), Art::Normal, stand.text(K_NEU, t("New game", "Neues Spiel")));
    if s.zustand == Zustand::Gewonnen {
        let zuege = format!("{} {}", s.zuege, t("moves", "Züge"));
        let zeile = if neuer_bestwert { format!("{zuege}, {}", t("new best", "neuer Rekord")) } else { format!("{zuege} in {}", zeit_text(sekunden)) };
        spielkarte(K_NEU, spielfeld(), 12, t("All pairs found", "Alle Paare gefunden"), &zeile, t("Play again", "Nochmal"));
    }
    werte_zeichnen(s, sekunden, bester, false);
    sys::neuzeichnen(2);
}

fn bild_laden(m: usize) -> kolibri::dekoder::Rgba {
    // eigene Kopien (nicht im gemeinsamen Zwischenspeicher des System-Heaps)
    let form = || {
        let i = MOTIVE.iter().position(|&x| x == m).filter(|_| neue_symbole())?;
        // (die Karte ist auch im dunklen Design hell)
        crate::glassymbole::holen(FORMEN[i], BILD as i32, crate::glassymbole::Farbe::Bunt, false)
    };
    form().unwrap_or_else(|| symbol_eigen(m, BILD))
}

/// Die Bilder aller offenen Karten bereitlegen (vor dem Zeichnen).
fn bilder_bereit(s: &Spiel, bilder: &mut Bilder) {
    for i in (0..KARTEN).filter(|&i| s.sichtbar(i)) {
        let m = s.karte[i] as usize;
        bilder[m].get_or_insert_with(|| bild_laden(s.motive[m]));
    }
}

fn neue_symbole() -> bool {
    use crate::symbole::{ART, GLAS, GLAS_BUNT, NEU};
    !oldschool() && matches!(ART.load(core::sync::atomic::Ordering::Relaxed), NEU | GLAS..=GLAS_BUNT)
}

/// Programm „paare“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let mut bester = konfig::bestwert_paare();
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let (mut stand, da) = Stand::laden("paare");
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x85EB_CA6B });
    let mut uhr = Uhr::default();
    if saat == 0
        && let Some(da) = Spiel::auspacken(&da)
    {
        (s, uhr) = da;
        uhr.los();
    }
    let mut bilder = Bilder::default();
    let mut neu = neue_symbole();
    let mut neuer_bestwert = false;
    // zuletzt gezeigte Sekunde
    let mut gezeigt = 0;
    // Zeitpunkt, zu dem zwei falsche Karten umgedreht werden
    let mut zudecken_um: Option<u32> = None;
    sys::maske(0xC000_0027);
    loop {
        // die übrigen Bilder nebenher, eines je Runde
        let fehlt = bilder.iter().position(Option::is_none);
        let warten = match zudecken_um {
            _ if fehlt.is_some() => 1,
            Some(z) => z.wrapping_sub(sys::zeitzaehler()).clamp(1, ZEIGEN),
            None => 50,
        };
        let vorher: [bool; KARTEN] = core::array::from_fn(|i| s.sichtbar(i));
        let ereignis = sys::warte_ereignis_max(warten);
        if stand.takt(&mut uhr) {
            stand.sichern(s.packen(&uhr));
        }
        let geaendert: Vec<usize> = match ereignis {
            0 if stand.frage_vorbei() => {
                zeichnen(&s, &stand, &bilder, uhr.sekunden(), bester, neuer_bestwert);
                Vec::new()
            }
            0 => {
                if let Some(m) = fehlt {
                    bilder[m] = Some(bild_laden(s.motive[m]));
                }
                Vec::new()
            }
            1 => {
                if core::mem::replace(&mut neu, neue_symbole()) != neue_symbole() {
                    bilder = Bilder::default();
                }
                bilder_bereit(&s, &mut bilder);
                zeichnen(&s, &stand, &bilder, uhr.sekunden(), bester, neuer_bestwert);
                Vec::new()
            }
            2 => {
                while sys::taste() & 0xFF != 1 {}
                Vec::new()
            }
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    stand.sichern(s.packen(&uhr));
                    return;
                }
                K_NEU => {
                    if stand.darf(K_NEU, s.zustand == Zustand::Laeuft) {
                        s = Spiel::neu(sys::zeitzaehler() ^ s.zufall);
                        bilder = Bilder::default();
                        (uhr, zudecken_um) = (Uhr::default(), None);
                    }
                    bilder_bereit(&s, &mut bilder);
                    zeichnen(&s, &stand, &bilder, uhr.sekunden(), bester, false);
                    Vec::new()
                }
                _ => Vec::new(),
            },
            6 => {
                let m = sys::maus(3);
                match sys::druck_lage_holen().and_then(|(px, py)| karte_bei(px, py)) {
                    Some(i) if m & 3 << 8 != 0 => {
                        let neu = s.tippen(i);
                        if !neu.is_empty() && !uhr.laeuft() {
                            uhr.los();
                        }
                        neu
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        };
        let mut neu = geaendert;
        bilder_bereit(&s, &mut bilder);
        // zwei falsche offen: nach der Zeigezeit umdrehen
        if s.offen.len() == 2 {
            match zudecken_um {
                None => zudecken_um = Some(sys::zeitzaehler().wrapping_add(ZEIGEN + if crate::bewegt() { DREHEN as u32 / 10 } else { 0 })),
                Some(z) if sys::zeitzaehler().wrapping_sub(z) < u32::MAX / 2 => {
                    neu.extend(s.zudecken());
                    zudecken_um = None;
                }
                Some(_) => {}
            }
        } else {
            zudecken_um = None;
        }
        if crate::bewegt() {
            let gedreht: Vec<usize> = (0..KARTEN).filter(|&i| neu.contains(&i) && vorher[i] != s.sichtbar(i)).collect();
            if !gedreht.is_empty() {
                umdrehen_zeigen(&s, &bilder, &gedreht);
            }
        }
        if s.zustand == Zustand::Gewonnen && uhr.laeuft() {
            uhr.halt();
            neuer_bestwert = bester == 0 || s.zuege < bester;
            if neuer_bestwert {
                bester = s.zuege;
                if !konfig::bestwert_paare_setzen(bester) {
                    sys::debug_text("Paare: Bestwert nicht gespeichert");
                }
            }
            zeichnen(&s, &stand, &bilder, uhr.sekunden(), bester, neuer_bestwert);
        } else if !neu.is_empty() {
            let f = ui::farben();
            sys::malen(|z| {
                for &i in &neu {
                    karte_malen(z, f, &s, &bilder, i, false);
                }
            });
            werte_zeichnen(&s, uhr.sekunden(), bester, false);
            gezeigt = uhr.sekunden();
        } else if uhr.laeuft() && gezeigt != uhr.sekunden() {
            gezeigt = uhr.sekunden();
            werte_zeichnen(&s, gezeigt, bester, true);
        }
        if !neu.is_empty() {
            sys::debug_text(&format!("Paare: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede neue Form gibt es, keine sieht aus wie eine andere.
    #[test]
    fn formen_verschieden() {
        let form = |i| crate::glassymbole::holen(i, BILD as i32, crate::glassymbole::Farbe::Bunt, false).map(|b| b.px.to_vec());
        for (n, &i) in FORMEN.iter().enumerate() {
            let b = form(i).unwrap_or_else(|| panic!("Form {i} fehlt"));
            assert!(FORMEN[..n].iter().all(|&j| form(j).as_ref() != Some(&b)), "Form {i} doppelt");
        }
    }

    #[test]
    fn je_motiv_zwei_karten() {
        for saat in [1, 2, 99] {
            let s = Spiel::neu(saat);
            for m in 0..KARTEN as u8 / 2 {
                assert_eq!(s.karte.iter().filter(|&&k| k == m).count(), 2);
            }
            let mut motive = s.motive.to_vec();
            motive.sort();
            motive.dedup();
            assert_eq!(motive.len(), KARTEN / 2, "verschiedene Symbole");
        }
    }

    #[test]
    fn paar_falsch_und_gewonnen() {
        let mut s = Spiel::neu(7);
        let a = 0;
        let b = (1..KARTEN).find(|&i| s.karte[i] == s.karte[a]).unwrap();
        let falsch = (1..KARTEN).find(|&i| s.karte[i] != s.karte[a]).unwrap();
        // falsches Paar bleibt offen, bis zugedeckt oder weitergetippt wird
        s.tippen(a);
        assert!(s.tippen(a).is_empty(), "offene Karte zählt nicht");
        s.tippen(falsch);
        assert_eq!((s.zuege, s.offen.len(), s.paare()), (1, 2, 0));
        // nächster Tipp deckt beide zu und öffnet die neue Karte
        let neu = s.tippen(b);
        assert!(neu.contains(&a) && neu.contains(&falsch) && neu.contains(&b));
        assert_eq!(s.offen, [b]);
        s.tippen(a);
        assert_eq!((s.zuege, s.paare(), s.offen.len()), (2, 1, 0));
        // Rest paarweise lösen
        for i in 0..KARTEN {
            if s.gefunden[i] {
                continue;
            }
            let j = (0..KARTEN).find(|&j| j != i && s.karte[j] == s.karte[i]).unwrap();
            s.tippen(i);
            s.tippen(j);
        }
        assert_eq!((s.zustand, s.paare(), s.zuege), (Zustand::Gewonnen, KARTEN / 2, 13));
        assert!(s.tippen(0).is_empty());
    }

    #[test]
    fn lage() {
        assert_eq!(karte_bei(karte_mitte(13).0, karte_mitte(13).1), Some(13));
        assert_eq!(karte_bei(BX + KW + 1, BY + 1), None, "Lücke");
        let (x, y) = karte_lage(KARTEN - 1);
        assert!(x + KW < SX && y + kh() <= 259);
    }
}
