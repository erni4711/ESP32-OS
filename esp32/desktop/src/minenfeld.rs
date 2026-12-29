//! Minenfeld in zwei Stufen: „Leicht“ (10 × 6 grosse Felder, 10 Minen) und
//! „Schwer“ (14 × 8 Felder, 18 Minen). Antippen deckt ein Feld auf (eine
//! Zahl sagt, wie viele Minen ringsum liegen; leere Bereiche öffnen sich
//! von selbst), lange halten setzt oder entfernt eine Fahne. Für den Finger
//! gibt es zusätzlich die Umschaltung „Öffnen | Fahne“. Der erste Tipp ist
//! immer sicher (die Minen werden erst danach verteilt, nicht um diese
//! Stelle). Gewonnen ist, wenn alle Felder ohne Mine offen sind. Die
//! kürzeste Spielzeit je Stufe bleibt in den Einstellungen (`best_minefield`
//! für „Schwer“, `best_minefield_easy` für „Leicht“), die Stufe auch
//! (`minefield_level`).

use crate::konfig;
use crate::spielstand::{Stand, Uhr};
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::grafik::{Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kern::thema::{Grundart, akzent, misch};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Grösstes Spielfeld (Stufe „Schwer“)
pub const SPALTEN: usize = 14;
pub const ZEILEN: usize = 8;

/// Eine Stufe: Felder, Minen und Feldgrösse in Punkten.
pub struct Stufe {
    pub spalten: usize,
    pub zeilen: usize,
    pub minen: usize,
    pub zelle: (i32, i32),
}

impl Stufe {
    /// Feldgrösse auf diesem Schirm: Auf dem höheren werden die Felder höher.
    fn feld(&self) -> (i32, i32) {
        (self.zelle.0, self.zelle.1 + crate::hoeher(18) / self.zeilen as i32)
    }
}

pub const LEICHT: usize = 0;
pub const SCHWER: usize = 1;
/// Beide füllen dieselbe Fläche von 420 × 240. „Leicht“ hat Felder für den
/// Finger (42 × 40), bei „Schwer“ sind es 30 × 30 (5,2 mm).
pub const STUFEN: [Stufe; 2] =
    [Stufe { spalten: 10, zeilen: 6, minen: 10, zelle: (42, 40) }, Stufe { spalten: SPALTEN, zeilen: ZEILEN, minen: 18, zelle: (30, 30) }];

/// Spielfeld (Arbeitsbereich-Koordinaten)
pub const BX: i32 = 8;
pub const BY: i32 = 4;
const BRETT_W: i32 = 420;
/// Seitenspalte
const SX: i32 = BX + BRETT_W + 16;
const SW: i32 = FW - 10 - SX - 8;
/// Kacheln „Minen“ und „Zeit“, darunter zwei Zeilen Text und die Umschaltung;
/// am Spielende steht dort das Ergebnis
const KACHEL_W: i32 = (SW - 8) / 2;
const KACHEL_H: i32 = 48;
struct Seite {
    text: Lage,
    modus: Lage,
    ergebnis: Lage,
    stufe: Lage,
    neu: Lage,
}

/// Die Knöpfe stehen unten bündig mit dem Spielfeld.
fn seite(st: &Stufe) -> Seite {
    let unten = BY + st.zeilen as i32 * st.feld().1;
    let modus = unten - 150;
    let oben = BY + KACHEL_H;
    Seite {
        text: (SX, (oben + modus) / 2 - 17, SW, 34),
        modus: (SX, modus, SW, 46),
        ergebnis: (SX, oben + 8, SW, modus + 46 - oben - 8),
        stufe: (SX, unten - 96, SW, 44),
        neu: (SX, unten - 44, SW, 44),
    }
}
/// Umschaltung: Tippen öffnet (9) oder setzt Fahnen (10)
pub const K_OEFFNEN: u32 = 9;
pub const K_MODUS: u32 = 10;
pub const K_NEU: u32 = 11;
pub const K_STUFE: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zustand {
    Bereit,
    Laeuft,
    Gewonnen,
    Verloren,
}

/// Spielstand (ohne Oberfläche – auch für Tests).
pub struct Spiel {
    pub mine: [[bool; SPALTEN]; ZEILEN],
    pub offen: [[bool; SPALTEN]; ZEILEN],
    pub fahne: [[bool; SPALTEN]; ZEILEN],
    /// Index in [`STUFEN`]
    pub stufe: usize,
    pub zustand: Zustand,
    /// getroffene Mine (rot)
    pub treffer: Option<(usize, usize)>,
    zufall: u32,
}

fn nachbarn(st: &'static Stufe, x: usize, y: usize) -> impl Iterator<Item = (usize, usize)> {
    (-1i32..=1).flat_map(move |dy| (-1i32..=1).map(move |dx| (x as i32 + dx, y as i32 + dy))).filter(move |&(nx, ny)| {
        (nx, ny) != (x as i32, y as i32) && nx >= 0 && ny >= 0 && (nx as usize) < st.spalten && (ny as usize) < st.zeilen
    })
    .map(|(nx, ny)| (nx as usize, ny as usize))
}

impl Spiel {
    pub fn neu(saat: u32, stufe: usize) -> Spiel {
        Spiel {
            mine: [[false; SPALTEN]; ZEILEN],
            offen: [[false; SPALTEN]; ZEILEN],
            fahne: [[false; SPALTEN]; ZEILEN],
            stufe: stufe.min(SCHWER),
            zustand: Zustand::Bereit,
            treffer: None,
            zufall: saat.max(1),
        }
    }

    /// Masse des Spielfelds.
    pub fn masse(&self) -> &'static Stufe {
        &STUFEN[self.stufe]
    }

    fn vorbei(&self) -> bool {
        matches!(self.zustand, Zustand::Gewonnen | Zustand::Verloren)
    }

    fn angefangen(&self) -> bool {
        self.zustand == Zustand::Laeuft
    }

    /// Für die Datei: Zeit, Stufe, je Feld ein Byte; leer, wenn nichts
    /// angefangen ist.
    pub fn packen(&self, uhr: &Uhr) -> Vec<u8> {
        if !self.angefangen() {
            return Vec::new();
        }
        let mut v = uhr.bytes().to_vec();
        v.push(self.stufe as u8);
        for i in 0..SPALTEN * ZEILEN {
            let (x, y) = (i % SPALTEN, i / SPALTEN);
            v.push(u8::from(self.mine[y][x]) | u8::from(self.offen[y][x]) << 1 | u8::from(self.fahne[y][x]) << 2);
        }
        v
    }

    pub fn auspacken(d: &[u8]) -> Option<(Spiel, Uhr)> {
        let (zeit, rest) = d.split_first_chunk::<4>()?;
        let (&stufe, felder) = rest.split_first()?;
        let mut s = Spiel::neu(sys::zeitzaehler(), stufe.into());
        for (i, &f) in felder.iter().enumerate().take(SPALTEN * ZEILEN) {
            let (x, y) = (i % SPALTEN, i / SPALTEN);
            (s.mine[y][x], s.offen[y][x], s.fahne[y][x]) = (f & 1 != 0, f & 2 != 0, f & 4 != 0);
        }
        s.zustand = Zustand::Laeuft;
        Some((s, Uhr::aus(*zeit)))
    }

    fn zufall(&mut self) -> u32 {
        let mut x = self.zufall;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.zufall = x;
        x
    }

    /// Minen verteilen, nicht auf (x, y) und seine Nachbarn.
    fn verteilen(&mut self, x: usize, y: usize) {
        let st = self.masse();
        let mut frei: Vec<(usize, usize)> = (0..st.spalten * st.zeilen)
            .map(|i| (i % st.spalten, i / st.spalten))
            .filter(|&(fx, fy)| fx.abs_diff(x) > 1 || fy.abs_diff(y) > 1)
            .collect();
        for _ in 0..st.minen.min(frei.len()) {
            let i = self.zufall() as usize % frei.len();
            let (mx, my) = frei.swap_remove(i);
            self.mine[my][mx] = true;
        }
    }

    /// Minen rings um (x, y).
    pub fn zahl(&self, x: usize, y: usize) -> usize {
        nachbarn(self.masse(), x, y).filter(|&(nx, ny)| self.mine[ny][nx]).count()
    }

    pub fn fahnen(&self) -> usize {
        self.fahne.iter().flatten().filter(|&&f| f).count()
    }

    pub fn offene(&self) -> usize {
        self.offen.iter().flatten().filter(|&&o| o).count()
    }

    /// Feld aufdecken (Fahnen schützen); liefert, ob sich etwas geändert hat.
    pub fn aufdecken(&mut self, x: usize, y: usize) -> bool {
        if self.vorbei() || self.offen[y][x] || self.fahne[y][x] {
            return false;
        }
        if self.zustand == Zustand::Bereit {
            self.verteilen(x, y);
            self.zustand = Zustand::Laeuft;
        }
        if self.mine[y][x] {
            self.offen[y][x] = true;
            self.treffer = Some((x, y));
            self.zustand = Zustand::Verloren;
            return true;
        }
        let st = self.masse();
        // Leere Felder öffnen ihre Nachbarn (ohne Rekursion: Stapel)
        let mut stapel = vec![(x, y)];
        while let Some((cx, cy)) = stapel.pop() {
            if self.offen[cy][cx] || self.fahne[cy][cx] {
                continue;
            }
            self.offen[cy][cx] = true;
            if self.zahl(cx, cy) == 0 {
                stapel.extend(nachbarn(st, cx, cy).filter(|&(nx, ny)| !self.offen[ny][nx]));
            }
        }
        if self.offene() == st.spalten * st.zeilen - st.minen {
            self.zustand = Zustand::Gewonnen;
            // Z36: gewonnen – alle Minen bekommen eine Fahne
            for (f, m) in self.fahne.iter_mut().flatten().zip(self.mine.iter().flatten()) {
                *f = *m;
            }
        }
        true
    }

    /// Fahne setzen/entfernen (nur auf verdeckten Feldern im laufenden Spiel).
    pub fn fahne_umschalten(&mut self, x: usize, y: usize) -> bool {
        if self.vorbei() || self.offen[y][x] {
            return false;
        }
        self.fahne[y][x] = !self.fahne[y][x];
        true
    }
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Feste Saat für das nächste Spiel (nur Tests; 0 = nach der Uhr).
pub static SAAT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Letzter Stand als Text („offen 12, Fahnen 1, Laeuft“) – Tests/Board-Log.
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Mitte des Felds (Spalte, Zeile) im Arbeitsbereich – für Tests.
pub fn feld_mitte(stufe: usize, x: usize, y: usize) -> (i32, i32) {
    let (b, h) = STUFEN[stufe].feld();
    (BX + x as i32 * b + b / 2, BY + y as i32 * h + h / 2)
}

fn feld_bei(st: &Stufe, x: i32, y: i32) -> Option<(usize, usize)> {
    let (b, h) = st.feld();
    let (fx, fy) = ((x - BX).div_euclid(b), (y - BY).div_euclid(h));
    (x >= BX && y >= BY && (fx as usize) < st.spalten && (fy as usize) < st.zeilen).then_some((fx as usize, fy as usize))
}

/// Farben der Zahlen 1–8 auf offenem Feld, hell und dunkel.
const ZAHLEN_HELL: [u32; 8] = [0x1A5FD0, 0x1C7A42, 0xC62828, 0x5E35B1, 0x8D3B1F, 0x00707A, 0x202020, 0x5A6270];
const ZAHLEN_DUNKEL: [u32; 8] = [0x82B4FF, 0x6FDB9A, 0xFF8A80, 0xC9A6FF, 0xFFB27A, 0x6FE0E6, 0xF4F6FA, 0xB4BCCB];

/// Was auf einem Feld zu sehen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bild {
    Zu,
    Fahne,
    /// am Spielende: Fahne auf einem Feld ohne Mine
    Falsch,
    Mine,
    Treffer,
    Zahl(u8),
}

type Brett = [[Option<Bild>; SPALTEN]; ZEILEN];

fn bild(s: &Spiel, x: usize, y: usize) -> Bild {
    let verloren = s.zustand == Zustand::Verloren;
    match (s.fahne[y][x], s.mine[y][x]) {
        _ if s.treffer == Some((x, y)) => Bild::Treffer,
        (true, false) if verloren => Bild::Falsch,
        (true, _) => Bild::Fahne,
        (_, true) if verloren => Bild::Mine,
        _ if s.offen[y][x] => Bild::Zahl(s.zahl(x, y) as u8),
        _ => Bild::Zu,
    }
}

/// Fahne mittig um (`cx`, `cy`): Stange mit Fuss, spitzes Tuch (Kanten
/// geglättet); `g` = Höhe.
fn z_fahne(z: &mut Zeichner<'_>, cx: i32, cy: i32, g: i32, stange: u32, tuch: u32) {
    let (x, y, h) = (cx - g / 5 - 1, cy - g / 2, g * 6 / 10 / 2 * 2);
    z.schleier(x, y, 2, g, stange, 32);
    z.schleier(x - g / 6, y + g - 2, g / 6 * 2 + 2, 2, stange, 32);
    let b = g * 6 / 10;
    let c = zu565(tuch);
    z.geraet(|z, l| {
        let (x, y, b, h) = (l.x(x + 2), l.y(y), l.l(b), l.l(h));
        for v in 0..h {
            // Breite dieser Zeile in 32steln
            let w = b * 32 * (h - (2 * v + 1 - h).abs()) / h;
            z.schleier(x, y + v, w / 32, 1, tuch, 32);
            z.mischen565_bei(x + w / 32, y + v, c, (w % 32) as u32);
        }
    });
}

fn z_feld(z: &mut Zeichner<'_>, st: &Stufe, x: usize, y: usize, was: Bild) {
    let f = ui::farben();
    let (zb, zh) = st.feld();
    let (x0, y0) = (BX + x as i32 * zb, BY + y as i32 * zh);
    let l = (x0 + 1, y0 + 1, zb - 2, zh - 2);
    let (cx, cy) = (x0 + zb / 2, y0 + zh / 2);
    let gross = zh >= 36;
    let r = if gross { 9 } else { 7 };
    match was {
        Bild::Zu | Bild::Fahne | Bild::Falsch => {
            if kern::thema::oldschool() {
                ui::z_perle(z, l, r, f.perle);
            } else {
                ui::z_schleier(z, l, r, (akzent(), if f.dunkel { 118 } else { 78 }));
            }
        }
        Bild::Treffer => ui::z_schleier(z, l, r, (f.rot, 256)),
        Bild::Mine | Bild::Zahl(_) => ui::z_schleier(z, l, r, (f.fuellung.0, f.fuellung.1 / 2)),
    }
    let g = if gross { 24 } else { 20 };
    let tuch = if f.dunkel { 0xFF7168 } else { 0xD9302A };
    match was {
        Bild::Fahne => z_fahne(z, cx, cy, g - 3, f.text, tuch),
        Bild::Falsch => {
            // schräg durchgestrichen
            z_fahne(z, cx, cy, g - 3, f.text, tuch);
            let d = g * 4;
            let (von, nach) = ((cx * 10 - d, cy * 10 - d), (cx * 10 + d, cy * 10 + d));
            z.strich(von, nach, 48, if f.dunkel { f.grund } else { 0xFFFFFF });
            z.strich(von, nach, 24, f.text);
        }
        Bild::Mine => ui::z_zeichen(z, cx, cy, g, Zeichen::Mine, f.text),
        Bild::Treffer => ui::z_zeichen(z, cx, cy, g, Zeichen::Mine, 0xFFFFFF),
        Bild::Zahl(n @ 1..=8) => {
            let c = if f.dunkel { &ZAHLEN_DUNKEL } else { &ZAHLEN_HELL }[usize::from(n) - 1];
            let ziffer = (b'0' + n) as char;
            // „KolibriOS“: Pixelschrift doppelt so gross
            let stil = if kern::thema::oldschool() { Schrift::Riesig } else if gross { Schrift::Gross } else { Schrift::Titel };
            ui::z_mitte(z, x0, cy, zb, stil, ziffer.encode_utf8(&mut [0; 4]), c);
        }
        _ => {}
    }
}

/// Felder zeichnen, die seit `alt` anders aussehen.
fn brett_zeichnen(s: &Spiel, alt: &mut Brett) {
    let st = s.masse();
    sys::malen(|z| {
        for (y, zeile) in alt.iter_mut().enumerate().take(st.zeilen) {
            for (x, a) in zeile.iter_mut().enumerate().take(st.spalten) {
                let neu = bild(s, x, y);
                if *a != Some(neu) {
                    if a.is_some() {
                        let (b, h) = st.feld();
                        kern::fenster::grund_malen(z, (BX + x as i32 * b, BY + y as i32 * h, b, h), Grundart::Grund);
                    }
                    *a = Some(neu);
                    z_feld(z, st, x, y, neu);
                }
            }
        }
    });
}

fn zeit_text(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// Kachel mit Beschriftung und Wert.
fn kachel(x: i32, name: &str, wert: &str) {
    let f = ui::farben();
    let l = (x, BY, KACHEL_W, KACHEL_H);
    let stil = if kern::glatt::breite(Schrift::Gross, wert) <= KACHEL_W - 12 { Schrift::Gross } else { Schrift::Text };
    sys::malen(|z| {
        ui::z_grund(z, l);
        ui::z_schleier(z, l, 12, f.fuellung);
        ui::z_mitte(z, x + 4, BY + 13, KACHEL_W - 8, Schrift::Klein, name, f.text2);
        ui::z_mitte(z, x + 4, BY + 33, KACHEL_W - 8, stil, wert, f.text);
    });
}

fn minen_zeichnen(s: &Spiel) {
    kachel(SX, t("Mines", "Minen"), &(s.masse().minen as i32 - s.fahnen() as i32).to_string());
}

fn zeit_zeichnen(sekunden: u32) {
    kachel(SX + SW - KACHEL_W, t("Time", "Zeit"), &zeit_text(sekunden));
}

/// Hinweis und Bestzeit unter den Kacheln (nur im laufenden Spiel).
fn text_zeichnen(s: &Spiel, p: &Partie) {
    let f = ui::farben();
    let hinweis = match s.zustand {
        _ if p.fahnenmodus => t("Tap = flag", "Tippen = Fahne"),
        Zustand::Bereit => t("Tap a field", "Feld antippen"),
        _ => t("Hold = flag", "Halten = Fahne"),
    };
    let beste = bestzeit_text(p);
    let l = seite(s.masse()).text;
    let cy = l.1 + l.3 / 2;
    sys::malen(|z| {
        ui::z_grund(z, l);
        if beste.is_empty() {
            ui::z_mitte(z, SX, cy, SW, Schrift::Klein, hinweis, f.text2);
        } else {
            ui::z_mitte(z, SX, cy - 8, SW, Schrift::Klein, hinweis, f.text2);
            ui::z_mitte(z, SX, cy + 9, SW, Schrift::Klein, &beste, f.text2);
        }
    });
}

fn bestzeit_text(p: &Partie) -> String {
    if p.beste > 0 { format!("{} {}", t("Best time", "Bestzeit"), zeit_text(p.beste)) } else { String::new() }
}

/// Spielende: Zeichen, Ergebnis und Bestzeit.
fn ergebnis_zeichnen(s: &Spiel, p: &Partie) {
    let f = ui::farben();
    let (was, farbe, titel) = if s.zustand == Zustand::Gewonnen {
        (Zeichen::SternVoll, f.gruen, t("You won!", "Gewonnen!"))
    } else {
        (Zeichen::Mine, if f.dunkel { misch(f.rot, 0xFFFFFF, 90) } else { f.rot }, t("Boom!", "Bumm!"))
    };
    let unten = if p.rekord { t("New best time!", "Neue Bestzeit!").to_string() } else { bestzeit_text(p) };
    let (x, y, w, h) = seite(s.masse()).ergebnis;
    // die drei Zeilen in der Mitte, ohne Bestzeit nur Zeichen und Titel
    let y0 = y + (h - 80) / 2 + if unten.is_empty() { 8 } else { 0 };
    sys::malen(|z| {
        ui::z_schleier(z, (x, y, w, h), 14, (farbe, if f.dunkel { 56 } else { 34 }));
        ui::z_zeichen(z, x + w / 2, y0 + 19, 24, was, farbe);
        ui::z_mitte(z, x + 6, y0 + 45, w - 12, Schrift::Titel, titel, f.text);
        ui::z_mitte(z, x + 6, y0 + 66, w - 12, Schrift::Klein, &unten, f.text);
    });
}

fn merken(s: &Spiel, p: &Partie) {
    ZULETZT.setzen(&format!(
        "offen {}, Fahnen {}, Zeit {}, Beste {}, {:?}{}",
        s.offene(),
        s.fahnen(),
        p.uhr.sekunden(),
        p.beste,
        s.zustand,
        if p.rekord { ", Rekord" } else { "" }
    ));
}

fn modi() -> [&'static str; 2] {
    [t("Open", "Öffnen"), t("Flag", "Fahne")]
}

fn stufe_name(stufe: usize) -> &'static str {
    if stufe == LEICHT { t("Easy", "Leicht") } else { t("Hard", "Schwer") }
}

/// Was neben dem Spielstand zu einem Spiel gehört.
struct Partie {
    fahnenmodus: bool,
    /// Bestzeit der Stufe (0 = noch keine)
    beste: u32,
    /// dieses Spiel hat sie eben aufgestellt
    rekord: bool,
    /// läuft ab dem ersten Aufdecken, steht am Spielende
    uhr: Uhr,
}

fn zeichnen(s: &Spiel, p: &Partie, stand: &Stand, alt: &mut Brett) {
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, t("Mine Field", "Minenfeld"));
    let (b, h) = s.masse().feld();
    let anzahl = if s.vorbei() { (0, 0) } else { (s.masse().spalten as i32, s.masse().zeilen as i32) };
    sys::tippfelder(&[kern::fenster::Tippfeld { lage: (BX, BY, b, h), schritt: (b, h), anzahl, rund: 3 }]);
    ui::seite();
    *alt = Default::default();
    brett_zeichnen(s, alt);
    minen_zeichnen(s);
    zeit_zeichnen(p.uhr.sekunden());
    let l = seite(s.masse());
    if s.vorbei() {
        ergebnis_zeichnen(s, p);
    } else {
        text_zeichnen(s, p);
        ui::reiter(K_OEFFNEN, l.modus, &modi(), usize::from(p.fahnenmodus));
    }
    ui::knopf(K_STUFE, l.stufe, Art::Normal, stand.text(K_STUFE, &format!("{}: {}", t("Level", "Stufe"), stufe_name(s.stufe))));
    ui::knopf_mit(K_NEU, l.neu, if s.vorbei() { Art::Haupt } else { Art::Normal }, Some(Zeichen::Neustart), stand.text(K_NEU, t("New game", "Neues Spiel")));
    merken(s, p);
    sys::neuzeichnen(2);
}

/// Schlüssel der Bestzeit von „Leicht“ und der gewählten Stufe.
const S_LEICHT: &str = "best_minefield_easy";
const S_STUFE: &str = "minefield_level";

fn bestzeit(stufe: usize) -> u32 {
    if stufe == SCHWER { konfig::bestzeit_minenfeld() } else { konfig::widget_lesen(S_LEICHT).and_then(|w| w.trim().parse().ok()).unwrap_or(0) }
}

fn bestzeit_setzen(stufe: usize, sekunden: u32) -> bool {
    if stufe == SCHWER { konfig::bestzeit_minenfeld_setzen(sekunden) } else { konfig::widget_speichern(S_LEICHT, &sekunden.to_string()) }
}

/// Programm „minenfeld“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    // ohne Wahl: wer schon eine Bestzeit hat, behält das grosse Feld
    let vorgabe = if konfig::bestzeit_minenfeld() > 0 { SCHWER } else { LEICHT };
    let stufe = konfig::widget_lesen(S_STUFE).map_or(vorgabe, |w| if w.trim() == "1" { SCHWER } else { LEICHT });
    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
    let (mut stand, da) = Stand::laden("minenfeld");
    let mut s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ 0x5851_F42D }, stufe);
    let mut uhr = Uhr::default();
    if saat == 0
        && let Some(da) = Spiel::auspacken(&da)
    {
        (s, uhr) = da;
        uhr.los();
    }
    let mut p = Partie { fahnenmodus: false, beste: bestzeit(s.stufe), rekord: false, uhr };
    let mut alt = Brett::default();
    let mut gezeigt = 0;
    sys::maske(0xC000_0027);
    loop {
        let ereignis = sys::warte_ereignis_max(50);
        if stand.takt(&mut p.uhr) {
            stand.sichern(s.packen(&p.uhr));
        }
        match ereignis {
            0 if stand.frage_vorbei() => zeichnen(&s, &p, &stand, &mut alt),
            0 => {
                if p.uhr.laeuft() && p.uhr.sekunden() != gezeigt {
                    gezeigt = p.uhr.sekunden();
                    zeit_zeichnen(gezeigt);
                    merken(&s, &p);
                }
            }
            1 => zeichnen(&s, &p, &stand, &mut alt),
            2 => while sys::taste() & 0xFF != 1 {},
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    stand.sichern(s.packen(&p.uhr));
                    return;
                }
                id @ (K_OEFFNEN | K_MODUS) if p.fahnenmodus != (id == K_MODUS) => {
                    ui::reiter_gleiten(K_OEFFNEN, seite(s.masse()).modus, &modi(), usize::from(p.fahnenmodus), usize::from(!p.fahnenmodus));
                    p.fahnenmodus = !p.fahnenmodus;
                    zeichnen(&s, &p, &stand, &mut alt);
                }
                id @ (K_NEU | K_STUFE) if !stand.darf(id, s.angefangen()) => zeichnen(&s, &p, &stand, &mut alt),
                id @ (K_NEU | K_STUFE) => {
                    let saat = SAAT.swap(0, core::sync::atomic::Ordering::Relaxed);
                    let stufe = if id == K_STUFE { (s.stufe + 1) % STUFEN.len() } else { s.stufe };
                    s = Spiel::neu(if saat != 0 { saat } else { sys::zeitzaehler() ^ s.zufall }, stufe);
                    p = Partie { fahnenmodus: false, beste: bestzeit(stufe), rekord: false, uhr: Uhr::default() };
                    gezeigt = 0;
                    zeichnen(&s, &p, &stand, &mut alt);
                    if id == K_STUFE && !konfig::widget_speichern(S_STUFE, &stufe.to_string()) {
                        sys::debug_text("Minenfeld: Stufe nicht gespeichert");
                    }
                }
                _ => {}
            },
            6 => {
                // Bit 8: linke Taste gedrückt (Tippen), Bit 9: rechte (Halten)
                let m = sys::maus(3);
                let Some((x, y)) = sys::druck_lage_holen().and_then(|(px, py)| feld_bei(s.masse(), px, py)) else { continue };
                let rechts = m & 1 << 9 != 0;
                if m & 3 << 8 == 0 {
                    continue;
                }
                let vorher = s.zustand;
                let fahne = rechts || p.fahnenmodus;
                let geaendert = if fahne { s.fahne_umschalten(x, y) } else { s.aufdecken(x, y) };
                if !geaendert {
                    continue;
                }
                if vorher == Zustand::Bereit && s.zustand != Zustand::Bereit {
                    p.uhr.los();
                }
                if s.vorbei() && p.uhr.laeuft() {
                    p.uhr.halt();
                    // Bestzeit (mindestens 1 s – 0 heisst „noch keine“)
                    let zeit = p.uhr.sekunden().max(1);
                    if s.zustand == Zustand::Gewonnen && (p.beste == 0 || zeit < p.beste) {
                        p.beste = zeit;
                        p.rekord = true;
                        if !bestzeit_setzen(s.stufe, zeit) {
                            sys::debug_text("Minenfeld: Bestzeit nicht gespeichert");
                        }
                    }
                }
                if s.vorbei() {
                    zeichnen(&s, &p, &stand, &mut alt);
                } else {
                    brett_zeichnen(&s, &mut alt);
                    if fahne {
                        minen_zeichnen(&s);
                    } else if vorher != s.zustand {
                        text_zeichnen(&s, &p);
                    }
                    merken(&s, &p);
                }
                sys::debug_text(&format!("Minenfeld: ({x}, {y}) {} → {}", if fahne { "Fahne" } else { "auf" }, zuletzt()));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRETT_H: i32 = 240;

    #[test]
    fn datei_hin_und_zurueck() {
        for stufe in [LEICHT, SCHWER] {
            let mut s = Spiel::neu(7, stufe);
            assert!(s.fahne_umschalten(0, 0) && s.packen(&Uhr::default()).is_empty(), "noch nichts aufgedeckt");
            assert!(s.aufdecken(7, 4));
            let (n, uhr) = Spiel::auspacken(&s.packen(&Uhr::aus([44, 1, 0, 0]))).unwrap();
            assert_eq!((n.mine, n.offen, n.fahne, n.stufe, n.zustand, uhr.sekunden()), (s.mine, s.offen, s.fahne, stufe, Zustand::Laeuft, 3));
        }
        assert!(Spiel::auspacken(&[]).is_none());
    }

    /// Alle Felder des Spielfelds.
    fn felder(s: &Spiel) -> impl Iterator<Item = (usize, usize)> + use<> {
        let st = s.masse();
        (0..st.spalten * st.zeilen).map(|i| (i % st.spalten, i / st.spalten))
    }

    /// Z36: gewonnen → alle Minen mit Fahne (Anzeige „Minen 0“).
    #[test]
    fn gewonnen_setzt_fahnen() {
        for stufe in [LEICHT, SCHWER] {
            let mut s = Spiel::neu(7, stufe);
            assert!(s.aufdecken(7, 4));
            for (x, y) in felder(&s) {
                if !s.mine[y][x] && !s.offen[y][x] {
                    s.aufdecken(x, y);
                }
            }
            assert_eq!(s.zustand, Zustand::Gewonnen);
            assert_eq!(s.fahnen(), STUFEN[stufe].minen);
            assert!((0..ZEILEN).all(|y| (0..SPALTEN).all(|x| s.fahne[y][x] == s.mine[y][x])));
        }
    }

    #[test]
    fn erster_tipp_sicher_und_flaeche_oeffnet() {
        for (saat, stufe) in (1..50).flat_map(|n| [(n, LEICHT), (n, SCHWER)]) {
            let mut s = Spiel::neu(saat, stufe);
            let st = s.masse();
            assert!(s.aufdecken(7, 4));
            assert_eq!(s.mine.iter().flatten().filter(|&&m| m).count(), st.minen);
            assert_eq!(felder(&s).filter(|&(x, y)| s.mine[y][x]).count(), st.minen, "alle Minen im Spielfeld");
            assert_ne!(s.zustand, Zustand::Verloren, "Saat {saat}: erster Tipp sicher");
            // Tipp-Stelle hat keine Mine ringsum → Zahl 0 → Nachbarn offen
            assert_eq!(s.zahl(7, 4), 0);
            assert!(nachbarn(st, 7, 4).all(|(x, y)| s.offen[y][x]), "Saat {saat}");
            // jede offene Null hat nur offene Nachbarn
            for (x, y) in felder(&s) {
                if s.offen[y][x] && s.zahl(x, y) == 0 {
                    assert!(nachbarn(st, x, y).all(|(nx, ny)| s.offen[ny][nx]));
                }
            }
        }
    }

    #[test]
    fn fahne_schuetzt_mine_verliert_alles_offen_gewinnt() {
        let mut s = Spiel::neu(99, SCHWER);
        s.aufdecken(0, 0);
        let (mx, my) = felder(&s).find(|&(x, y)| s.mine[y][x]).unwrap();
        assert!(s.fahne_umschalten(mx, my));
        assert!(!s.aufdecken(mx, my), "Fahne schützt");
        assert_eq!(s.fahnen(), 1);
        // alle Felder ohne Mine öffnen → gewonnen
        let mut g = Spiel::neu(99, SCHWER);
        g.aufdecken(0, 0);
        for (x, y) in felder(&g) {
            if !g.mine[y][x] {
                g.aufdecken(x, y);
            }
        }
        assert_eq!(g.zustand, Zustand::Gewonnen);
        assert!(!g.fahne_umschalten(mx, my), "nach dem Ende keine Änderung");
        // Mine aufdecken → verloren
        assert!(s.fahne_umschalten(mx, my));
        let falsch = felder(&s).find(|&(x, y)| !s.mine[y][x] && !s.offen[y][x]).unwrap();
        assert!(s.fahne_umschalten(falsch.0, falsch.1));
        assert!(s.aufdecken(mx, my));
        assert_eq!((s.zustand, s.treffer), (Zustand::Verloren, Some((mx, my))));
        assert!(!s.aufdecken(0, 1));
        assert_eq!((bild(&s, mx, my), bild(&s, falsch.0, falsch.1)), (Bild::Treffer, Bild::Falsch));
        assert_eq!(felder(&s).filter(|&(x, y)| bild(&s, x, y) == Bild::Mine).count(), s.masse().minen - 1);
    }

    #[test]
    fn feld_lage() {
        for (i, st) in STUFEN.iter().enumerate() {
            assert_eq!((st.spalten as i32 * st.zelle.0, st.zeilen as i32 * st.zelle.1), (BRETT_W, BRETT_H));
            let (x, y) = feld_mitte(i, 3, 5);
            assert_eq!(feld_bei(st, x, y), Some((3, 5)));
            assert_eq!(feld_bei(st, BX - 1, BY), None);
            assert_eq!(feld_bei(st, BX + BRETT_W, BY), None);
            assert_eq!(feld_bei(st, BX, BY + BRETT_H), None);
        }
    }
}
