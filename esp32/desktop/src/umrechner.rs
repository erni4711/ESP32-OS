//! Umrechner: Einheiten umrechnen (Länge, Masse, Temperatur, Volumen,
//! Fläche, Geschwindigkeit, Daten, Zeit). Oben die Bereiche, links der
//! eingegebene Wert und darunter das Ergebnis, je mit ihrer Einheit;
//! Antippen einer Einheit zeigt rechts alle zur Wahl, der runde Knopf dazwischen
//! tauscht. Rechts sonst Tasten für den Finger wie im Rechner; Tasten der Tastatur
//! (Ziffern, Komma oder Punkt, Rücktaste, Esc) gehen auch.

use kern::glatt;
use kern::sprache::t;
use kern::sys;

use crate::rechner::{als_eingabe, formatieren, schreibweise, tastentext, zahl_lesen};
use crate::ui::{self, Lage, Schrift, Zeichen};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Schiene mit den Bereichen
const REITER: Lage = (8, 0, 594, 42);
/// Links: Karten für Eingabe und Ergebnis, runder Knopf „Tauschen“ und zwei
/// Zeilen Hinweis (Umrechnung einer Einheit, Bedienung)
fn karten() -> [Lage; 4] {
    if kern::thema::oldschool() {
        // wie früher: der Tauschknopf auf der Kante, der Hinweis darunter
        return [(8, 52, 302, 74), (8, 134, 302, 74), (137, 108, 44, 44), (8, 210, 302, 40)];
    }
    // Der Tauschknopf zwischen den beiden Einheiten, die er tauscht, und mit
    // Abstand zu den Zahlen; links davon der Hinweis
    let (k, m) = (crate::hoeher(6), crate::hoeher(8));
    [(8, 52, 302, 70 + k), (8, 174 + crate::hoeher(10), 302, 70 + k), (234, 126 + m, 44, 44), (8, 127 + m, 226, 42)]
}
/// Einheit rechts in der Karte: x (relativ zu ihr), Breite, Höhe
const EINHEIT: (i32, i32, i32) = (206, 84, 48);
/// Tastenfeld: Zeilen 0–3, Spalten 0–3
const TASTEN_X: i32 = 326;
const TASTEN_Y: i32 = 52;
const TASTE_W: i32 = 66;
const ABSTAND: i32 = 4;
fn taste_h() -> i32 {
    45 + crate::hoeher(4)
}
/// Tasten: Beschriftung, Zeichen, Spalte, Zeile, Höhe in Zeilen
pub const TASTEN: [(&str, char, i32, i32, i32); 14] = [
    ("7", '7', 0, 0, 1), ("8", '8', 1, 0, 1), ("9", '9', 2, 0, 1),
    ("4", '4', 0, 1, 1), ("5", '5', 1, 1, 1), ("6", '6', 2, 1, 1),
    ("1", '1', 0, 2, 1), ("2", '2', 1, 2, 1), ("3", '3', 2, 2, 1),
    ("0", '0', 0, 3, 1), (",", ',', 1, 3, 1), ("±", 'n', 2, 3, 1),
    ("<-", '<', 3, 0, 2), ("C", 'C', 3, 2, 2),
];

pub const K_BEREICH: u32 = 10;
pub const K_VON: u32 = 20;
pub const K_NACH: u32 = 21;
pub const K_TAUSCHEN: u32 = 22;
/// Der Wert und das Ergebnis (langer Druck: kopieren, einfügen)
pub const K_WERT: u32 = 23;
pub const K_ERGEBNIS: u32 = 24;
pub const K_TASTE: u32 = 30;
/// Einheiten zur Wahl, an der Stelle der Tasten
pub const K_EINHEIT: u32 = 50;

/// Umrechnung einer Einheit: Faktor zur Grundeinheit des Bereichs (Wert ×
/// Faktor = Grundeinheit); Temperaturen rechnen eigens (`temperatur`).
#[derive(Clone, Copy)]
pub struct Einheit {
    pub name: &'static str,
    pub faktor: f64,
}

const fn e(name: &'static str, faktor: f64) -> Einheit {
    Einheit { name, faktor }
}

/// Ein Bereich: Name (en, de), Einheiten, Vorgabe (von, nach).
pub struct Bereich {
    pub name: (&'static str, &'static str),
    pub einheiten: &'static [Einheit],
    pub vorgabe: (usize, usize),
}

pub const TEMPERATUR: usize = 2;

pub static BEREICHE: [Bereich; 8] = [
    Bereich {
        name: ("Length", "Länge"),
        einheiten: &[e("mm", 0.001), e("cm", 0.01), e("m", 1.0), e("km", 1000.0), e("in", 0.0254), e("ft", 0.3048), e("yd", 0.9144), e("mi", 1609.344)],
        vorgabe: (2, 5),
    },
    Bereich {
        name: ("Mass", "Masse"),
        einheiten: &[e("mg", 1e-6), e("g", 0.001), e("kg", 1.0), e("t", 1000.0), e("oz", 0.028_349_523_125), e("lb", 0.453_592_37)],
        vorgabe: (2, 5),
    },
    Bereich { name: ("Temperature", "Temperatur"), einheiten: &[e("°C", 1.0), e("°F", 1.0), e("K", 1.0)], vorgabe: (0, 1) },
    Bereich {
        name: ("Volume", "Volumen"),
        // US-Masse (fl oz, cup, gal)
        einheiten: &[e("ml", 0.001), e("l", 1.0), e("m³", 1000.0), e("fl oz", 0.029_573_529_562_5), e("cup", 0.236_588_236_5), e("gal", 3.785_411_784)],
        vorgabe: (1, 5),
    },
    Bereich {
        name: ("Area", "Fläche"),
        einheiten: &[e("cm²", 1e-4), e("m²", 1.0), e("ha", 1e4), e("km²", 1e6), e("ft²", 0.092_903_04), e("acre", 4046.856_422_4)],
        vorgabe: (1, 4),
    },
    Bereich {
        name: ("Speed", "Tempo"),
        einheiten: &[e("m/s", 1.0), e("km/h", 1.0 / 3.6), e("mph", 0.447_04), e("kn", 1852.0 / 3600.0)],
        vorgabe: (1, 2),
    },
    Bereich {
        name: ("Data", "Daten"),
        einheiten: &[e("B", 1.0), e("kB", 1e3), e("MB", 1e6), e("GB", 1e9), e("KiB", 1024.0), e("MiB", 1_048_576.0), e("GiB", 1_073_741_824.0)],
        vorgabe: (2, 5),
    },
    Bereich {
        name: ("Time", "Zeit"),
        einheiten: &[e("ms", 0.001), e("s", 1.0), e("min", 60.0), e("h", 3600.0), e("d", 86400.0)],
        vorgabe: (3, 2),
    },
];

/// Temperatur `x` von Einheit `von` nach `nach` (0 °C, 1 °F, 2 K).
fn temperatur(x: f64, von: usize, nach: usize) -> f64 {
    let c = match von {
        1 => (x - 32.0) * 5.0 / 9.0,
        2 => x - 273.15,
        _ => x,
    };
    match nach {
        1 => c * 9.0 / 5.0 + 32.0,
        2 => c + 273.15,
        _ => c,
    }
}

/// `x` im Bereich `b` von Einheit `von` nach `nach` umrechnen.
pub fn umrechnen(b: usize, x: f64, von: usize, nach: usize) -> f64 {
    if b == TEMPERATUR {
        return temperatur(x, von, nach);
    }
    let e = BEREICHE[b].einheiten;
    x * e[von].faktor / e[nach].faktor
}

/// `x` auf sechs gültige Stellen gerundet (sehr kleine und grosse Werte
/// zeigt `formatieren` ohnehin mit Exponent).
fn gerundet(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let stellen = 5 - x.abs().log10().floor() as i32;
    if !(0..=10).contains(&stellen) {
        return x;
    }
    let f = 10f64.powi(stellen);
    (x * f).round() / f
}

/// Zahl für die Anzeige: sehr kleine Werte (unter 0,0001) mit Exponent und
/// sechs gültigen Stellen („5,78704e-8“), sonst wie im Rechner.
pub fn anzeigen(x: f64) -> String {
    if x != 0.0 && x.is_finite() && x.abs() < 1e-4 {
        return schreibweise(&crate::rechner::mit_exponent(x, 5));
    }
    formatieren(x)
}

/// Zustand (ohne Oberfläche – auch für Tests).
pub struct Umrechner {
    pub bereich: usize,
    /// gewählte Einheiten (von, nach) je Bereich
    pub wahl: [(usize, usize); 8],
    /// Eingabe als Text (Ziffern, Punkt, Minus); leer = 0
    pub eingabe: String,
    /// Steht noch die Vorgabe da? Die erste Ziffer ersetzt sie.
    frisch: bool,
}

impl Default for Umrechner {
    fn default() -> Self {
        let mut wahl = [(0, 0); 8];
        for (w, b) in wahl.iter_mut().zip(BEREICHE.iter()) {
            *w = b.vorgabe;
        }
        Umrechner { bereich: 0, wahl, eingabe: "1".into(), frisch: true }
    }
}

impl Umrechner {
    pub fn wert(&self) -> f64 {
        kern::zahl::lesen(&self.eingabe).unwrap_or(0.0)
    }

    pub fn eingabe_text(&self) -> String {
        if self.eingabe.is_empty() || self.eingabe == "-" { "0".into() } else { schreibweise(&self.eingabe) }
    }

    pub fn ergebnis(&self) -> String {
        let (von, nach) = self.wahl[self.bereich];
        anzeigen(umrechnen(self.bereich, self.wert(), von, nach))
    }

    pub fn von(&self) -> &'static str {
        BEREICHE[self.bereich].einheiten[self.wahl[self.bereich].0].name
    }

    pub fn nach(&self) -> &'static str {
        BEREICHE[self.bereich].einheiten[self.wahl[self.bereich].1].name
    }

    /// „1 m = 3,28084 ft“: eine Einheit in der Zieleinheit (sechs
    /// gültige Stellen, damit die Zeile unter die Karten passt).
    pub fn hinweis(&self) -> String {
        let (von, nach) = self.wahl[self.bereich];
        format!("1 {} = {} {}", self.von(), anzeigen(gerundet(umrechnen(self.bereich, 1.0, von, nach))), self.nach())
    }

    pub fn bereich_waehlen(&mut self, b: usize) {
        if b < BEREICHE.len() {
            self.frisch |= b != self.bereich;
            self.bereich = b;
        }
    }

    /// Einheit `neu` für die Eingabe- oder Ergebnisseite. Ist es die der
    /// anderen Seite, tauschen beide: „1 °F = 1 °F“ nützt niemandem.
    pub fn einheit_waehlen(&mut self, nach: bool, neu: usize) {
        if neu >= BEREICHE[self.bereich].einheiten.len() {
            return;
        }
        let w = &mut self.wahl[self.bereich];
        *w = match nach {
            true if neu == w.0 => (w.1, neu),
            true => (w.0, neu),
            false if neu == w.1 => (neu, w.0),
            false => (neu, w.1),
        };
    }

    pub fn tauschen(&mut self) {
        let w = &mut self.wahl[self.bereich];
        *w = (w.1, w.0);
    }

    /// Eine Taste (Zeichen aus `TASTEN` oder der Tastatur).
    pub fn taste(&mut self, c: char) {
        // (± vor der ersten Ziffer bleibt)
        if c != 'n' && c != '-' && core::mem::take(&mut self.frisch) && matches!(c, '0'..='9' | ',' | '.') {
            self.eingabe.truncate(usize::from(self.eingabe.starts_with('-')));
        }
        // eingefügt mit Exponent: Die nächste Ziffer beginnt eine neue Zahl
        if self.eingabe.contains('e') && !matches!(c, 'n' | '-') {
            self.eingabe.clear();
        }
        match c {
            '0'..='9' => {
                if self.eingabe.chars().filter(|c| c.is_ascii_digit()).count() < 12 {
                    if self.eingabe == "0" {
                        self.eingabe.clear();
                    } else if self.eingabe == "-0" {
                        self.eingabe.pop();
                    }
                    self.eingabe.push(c);
                }
            }
            ',' | '.' => {
                if !self.eingabe.contains('.') {
                    if self.eingabe.is_empty() || self.eingabe == "-" {
                        self.eingabe.push('0');
                    }
                    self.eingabe.push('.');
                }
            }
            'n' | '-' => {
                if let Some(rest) = self.eingabe.strip_prefix('-') {
                    self.eingabe = rest.to_string();
                } else {
                    self.eingabe.insert(0, '-');
                }
            }
            '<' => {
                self.eingabe.pop();
            }
            'C' => self.eingabe.clear(),
            _ => {}
        }
    }

    /// Zahl aus der Zwischenablage statt der Eingabe; ohne Zahl darin
    /// geschieht nichts.
    pub fn einfuegen(&mut self, text: &str) -> bool {
        let zahl = zahl_lesen(text);
        if let Some(x) = zahl {
            self.eingabe = als_eingabe(x);
            self.frisch = false;
        }
        zahl.is_some()
    }

    /// Bereich und Einheiten zum Speichern („2 2-5 2-5 1-0 …“).
    pub fn als_text(&self) -> String {
        let mut t = self.bereich.to_string();
        for (von, nach) in self.wahl {
            t.push_str(&format!(" {von}-{nach}"));
        }
        t
    }

    /// Gegenstück zu `als_text`; Ungültiges bleibt bei der Vorgabe.
    pub fn aus_text(text: &str) -> Umrechner {
        let mut u = Umrechner::default();
        let mut teile = text.split_whitespace();
        if let Some(b) = teile.next().and_then(|b| b.parse().ok()) {
            u.bereich_waehlen(b);
        }
        for (i, teil) in teile.take(BEREICHE.len()).enumerate() {
            let n = BEREICHE[i].einheiten.len();
            if let Some((von, nach)) = teil.split_once('-').and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))) {
                if von < n && nach < n {
                    u.wahl[i] = (von, nach);
                }
            }
        }
        u
    }

    /// Kurzer Stand für Tests und das Board-Log (höchstens 64 Byte).
    pub fn text(&self) -> String {
        format!("{} {} {} = {} {}", self.bereich, self.eingabe_text(), self.von(), self.ergebnis(), self.nach())
    }
}

/// Zuletzt gezeigter Stand (für Tests und das Board-Log).
static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

pub fn zuletzt() -> String {
    ZULETZT.holen()
}

/// Kennung der Taste mit Zeichen `c` – für Tests.
pub fn taste_id(c: char) -> Option<u32> {
    TASTEN.iter().position(|t| t.1 == c).map(|i| K_TASTE + i as u32)
}

fn taste_lage(i: usize) -> Lage {
    let (_, _, sp, ze, n) = TASTEN[i];
    (TASTEN_X + sp * (TASTE_W + ABSTAND), TASTEN_Y + ze * (taste_h() + ABSTAND), TASTE_W, n * (taste_h() + ABSTAND) - ABSTAND)
}

/// Einheit `i` in der Wahl: zwei Spalten auf dem Platz der Tasten.
fn wahl_lage(i: usize) -> Lage {
    let w = 2 * TASTE_W + ABSTAND;
    (TASTEN_X + i as i32 % 2 * (w + ABSTAND), TASTEN_Y + i as i32 / 2 * (taste_h() + ABSTAND), w, taste_h())
}

fn einheit_lage(karte: Lage) -> Lage {
    (karte.0 + EINHEIT.0, karte.1 + (karte.3 - EINHEIT.2) / 2, EINHEIT.1, EINHEIT.2)
}

/// Felder der Bereiche: so breit wie ihr Name, mit gleich viel Luft (alle
/// Namen ausgeschrieben, in einer Schriftgrösse).
fn reiter_lagen() -> [Lage; 8] {
    let (x, y, w, h) = ui::reiter_lage(REITER);
    let b = BEREICHE.each_ref().map(|b| glatt::breite(Schrift::TextFett, t(b.name.0, b.name.1)));
    let luft = w - 6 - b.iter().sum::<i32>();
    let mut vor = 0;
    core::array::from_fn(|i| {
        let x0 = x + 3 + vor + luft * i as i32 / 8;
        vor += b[i];
        (x0, y + 3, x + 3 + vor + luft * (i as i32 + 1) / 8 - x0, h - 6)
    })
}

/// Lange Zahlen in Dreiergruppen („118 800 000“), nur für die Anzeige.
pub(crate) fn gruppiert(s: &str) -> String {
    let anfang = s.len() - s.trim_start_matches('-').len();
    let ende = s[anfang..].find(|c: char| !c.is_ascii_digit()).map_or(s.len(), |i| anfang + i);
    let n = ende - anfang;
    if n < 5 || s.contains('e') {
        return s.to_string();
    }
    let mut aus = String::with_capacity(s.len() + 12);
    for (i, c) in s.char_indices() {
        if i > anfang && i < ende && (ende - i) % 3 == 0 {
            aus.push('\u{202F}');
        }
        aus.push(c);
    }
    aus
}

/// Grösste Schrift, in der `s` in `max` Bildpunkte passt.
fn passend(s: &str, max: i32) -> Schrift {
    [Schrift::Riesig, Schrift::Gross, Schrift::Titel].into_iter().find(|&g| glatt::breite(g, s) <= max).unwrap_or(Schrift::Text)
}

fn reiter_zeichnen(u: &Umrechner) {
    let f = ui::farben();
    let felder = reiter_lagen();
    let schiene = ui::reiter_lage(REITER);
    ui::grund(schiene);
    sys::malen(|z| {
        ui::z_schleier(z, schiene, schiene.3 / 2, f.fuellung);
        for (i, (b, l)) in BEREICHE.iter().zip(felder).enumerate() {
            let an = i == u.bereich;
            if an {
                // wie der gewählte Reiter in `ui::reiter`
                let farbe = if kern::thema::oldschool() { f.perle } else { (0xFFFFFF, if f.dunkel { 52 } else { 225 }) };
                ui::z_perle(z, l, l.3 / 2, farbe);
            }
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, if an { Schrift::TextFett } else { Schrift::Text }, t(b.name.0, b.name.1), if an { f.text } else { kern::thema::text_schiene(f) });
        }
    });
}

/// Karten mit Wert, Ergebnis und Einheiten, darunter der Hinweis.
fn werte_zeichnen(u: &Umrechner, getan: Option<&str>) {
    let f = ui::farben();
    let [ein, aus, hinweis] = [gruppiert(&u.eingabe_text()), gruppiert(&u.ergebnis()), u.hinweis()].map(|s| crate::minus(&s));
    let [eingabe, ergebnis, tauschen, zeilen] = karten();
    let unten = (ergebnis.1 + ergebnis.3).max(zeilen.1 + zeilen.3);
    ui::grund((eingabe.0, eingabe.1, eingabe.2, unten - eingabe.1));
    sys::malen(|z| {
        for (l, wert, einheit, farbe) in [(eingabe, &ein, u.von(), f.text), (ergebnis, &aus, u.nach(), kern::thema::akzent_text())] {
            ui::z_karte(z, f, l);
            let platz = EINHEIT.0 - 22;
            ui::z_rechts(z, l.0 + EINHEIT.0 - 12, l.1 + l.3 / 2, platz, passend(wert, platz), wert, farbe);
            let e = einheit_lage(l);
            ui::z_flaeche(z, f, e, ui::Art::Normal);
            let cy = e.1 + e.3 / 2;
            // (im runden Ende rückt der Text ein)
            let rand = if kern::thema::oldschool() { 12 } else { 15 };
            let platz = e.2 - 24 - rand;
            let stil = if glatt::breite(Schrift::Titel, einheit) <= platz { Schrift::Titel } else { Schrift::TextFett };
            ui::z_text(z, e.0 + rand, cy, platz, stil, einheit, f.text);
            ui::z_zeichen(z, e.0 + e.2 - 14, cy, 16, Zeichen::Vor, f.text2);
        }
        let (x, y, w, h) = tauschen;
        tauschen_malen(z, x + w / 2, y + h / 2);
        let (x, y, w, _) = zeilen;
        ui::z_text(z, x + 12, y + 12, w - 16, Schrift::Klein, &hinweis, f.text2);
        let (stil, text, farbe) = match getan {
            Some(g) => (Schrift::KleinFett, g, f.gruen),
            None => (Schrift::Klein, t("Tap a unit to change it", "Einheit antippen zum Wechseln"), f.text2),
        };
        ui::z_text(z, x + 12, y + 30, w - 16, stil, text, farbe);
    });
    ZULETZT.setzen(&u.text());
}

/// Runder Knopf mit zwei Pfeilen (hinauf und hinunter).
fn tauschen_malen(z: &mut kern::grafik::Zeichner<'_>, cx: i32, cy: i32) {
    let f = ui::farben();
    // deckend: er liegt über den Kanten der Karten
    let farbe = if f.dunkel { kern::thema::misch(f.grund, 0xFFFFFF, 40) } else { 0xFFFFFF };
    ui::z_perle(z, (cx - 20, cy - 20, 40, 40), 20, (farbe, 256));
    let (x, y) = (cx * 10, cy * 10);
    for (sx, r) in [(-40, -1), (40, 1)] {
        // Schaft und Spitze
        z.strich((x + sx, y - 70), (x + sx, y + 70), 18, f.text);
        for d in [-35, 35] {
            z.strich((x + sx, y + 70 * r), (x + sx + d, y + 35 * r), 18, f.text);
        }
    }
}

fn zeichnen(u: &Umrechner, wahl: Option<bool>) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, t("Unit converter", "Umrechner"));
    ui::seite();
    reiter_zeichnen(u);
    let (_, y, _, h) = ui::reiter_lage(REITER);
    for (i, l) in reiter_lagen().into_iter().enumerate() {
        ui::ziel(K_BEREICH + i as u32, (l.0, y, l.2, h));
    }
    werte_zeichnen(u, None);
    let [eingabe, ergebnis, tauschen, _] = karten();
    ui::ziel(K_WERT, (eingabe.0, eingabe.1, EINHEIT.0 - 6, eingabe.3));
    ui::ziel(K_ERGEBNIS, (ergebnis.0, ergebnis.1, EINHEIT.0 - 6, ergebnis.3));
    ui::ziel(K_VON, einheit_lage(eingabe));
    ui::ziel(K_NACH, einheit_lage(ergebnis));
    ui::ziel(K_TAUSCHEN, tauschen);
    if let Some(nach) = wahl {
        let (von, zu) = u.wahl[u.bereich];
        for (i, e) in BEREICHE[u.bereich].einheiten.iter().enumerate() {
            let da = i == if nach { zu } else { von };
            ui::knopf(K_EINHEIT + i as u32, wahl_lage(i), if da { ui::Art::Haupt } else { ui::Art::Normal }, e.name);
        }
        sys::neuzeichnen(2);
        return;
    }
    sys::malen(|z| {
        for (i, (name, c, ..)) in TASTEN.iter().enumerate() {
            let l = taste_lage(i);
            let (cx, cy) = (l.0 + l.2 / 2, l.1 + l.3 / 2);
            if matches!(c, 'C' | '<' | 'n') {
                ui::z_schleier(z, l, ui::KNOPF_R, f.fuellung);
            } else {
                ui::z_perle(z, l, ui::KNOPF_R, f.perle);
            }
            if *c == '<' {
                ui::z_zeichen(z, cx, cy, 24, Zeichen::Loeschen, f.text);
            } else {
                ui::z_mitte(z, l.0, cy, l.2, Schrift::Gross, tastentext(name), f.text);
            }
        }
    });
    for i in 0..TASTEN.len() {
        let (x, y, w, h) = taste_lage(i);
        ui::ziel(K_TASTE + i as u32, (x - 2, y - 2, w + ABSTAND, h + ABSTAND));
    }
    sys::neuzeichnen(2);
}

/// Nur, was sich ändert (die Knöpfe bleiben); `reiter` = anderer Bereich,
/// `getan` steht statt des Hinweises („Kopiert“).
fn teil_zeichnen(u: &Umrechner, reiter: bool, getan: Option<&str>) {
    sys::neuzeichnen(3);
    if reiter {
        reiter_zeichnen(u);
    }
    werte_zeichnen(u, getan);
    sys::neuzeichnen(2);
}

/// Menü eines Werts; sagt, was geschah.
fn wert_menue(u: &mut Umrechner, id: u32) -> Option<&'static str> {
    let m = sys::maus(0);
    let alle = [t("Copy", "Kopieren"), t("Paste", "Einfügen")];
    let namen = if id == K_WERT { &alle[..] } else { &alle[..1] };
    match kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, namen)? {
        0 => {
            sys::ablage_text_setzen(&if id == K_WERT { u.eingabe_text() } else { u.ergebnis() });
            Some(t("Copied", "Kopiert"))
        }
        _ if sys::ablage_text().is_some_and(|s| u.einfuegen(&s)) => Some(t("Pasted", "Eingefügt")),
        _ => Some(t("No number copied", "Keine Zahl kopiert")),
    }
}

/// Programm „umrechner“.
pub fn programm() {
    let gespeichert = crate::konfig::umrechner();
    let mut u = gespeichert.as_deref().map_or_else(Umrechner::default, Umrechner::aus_text);
    // Seite, deren Einheit gerade gewählt wird (true = Ergebnis)
    let mut wahl = None;
    loop {
        let (bereich, vorher) = (u.bereich, wahl);
        let mut getan = None;
        let geaendert = match sys::warte_ereignis() {
            1 => {
                zeichnen(&u, wahl);
                false
            }
            2 => {
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    u.taste(match (c >> 8) & 0xFF {
                        8 => '<',
                        27 => 'C',
                        b => b as u8 as char,
                    });
                }
                true
            }
            3 => {
                let k = sys::knopf_id();
                match k >> 8 {
                    id @ (K_WERT | K_ERGEBNIS) => {
                        getan = (k & 2 != 0).then(|| wert_menue(&mut u, id)).flatten();
                        getan.is_some()
                    }
                    1 => {
                        // Bereich und Einheiten fürs nächste Mal (nur bei Änderung)
                        let t = u.als_text();
                        if gespeichert.as_deref() != Some(t.as_str()) && !crate::konfig::umrechner_setzen(&t) {
                            sys::debug_text("Umrechner: Auswahl nicht gespeichert");
                        }
                        return;
                    }
                    id @ (K_VON | K_NACH) => {
                        // (nochmals dieselbe: zurück zu den Tasten)
                        wahl = Some(id == K_NACH).filter(|w| wahl != Some(*w));
                        false
                    }
                    id if id >= K_EINHEIT => {
                        if let Some(nach) = wahl.take() {
                            u.einheit_waehlen(nach, (id - K_EINHEIT) as usize);
                        }
                        true
                    }
                    K_TAUSCHEN => {
                        u.tauschen();
                        wahl = None;
                        true
                    }
                    id if (K_BEREICH..K_BEREICH + 8).contains(&id) => {
                        u.bereich_waehlen((id - K_BEREICH) as usize);
                        wahl = None;
                        true
                    }
                    id if (K_TASTE..K_TASTE + 14).contains(&id) => {
                        u.taste(TASTEN[(id - K_TASTE) as usize].1);
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if wahl != vorher {
            zeichnen(&u, wahl);
        } else if geaendert {
            teil_zeichnen(&u, u.bereich != bereich, getan);
        }
        if geaendert {
            sys::debug_text(&format!("Umrechner: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rechner::komma;

    fn nah(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9 * b.abs().max(1.0)
    }

    #[test]
    fn umrechnungen() {
        assert!(nah(umrechnen(0, 1.0, 2, 5), 3.280_839_895_013_123), "1 m in ft");
        assert!(nah(umrechnen(0, 1.0, 7, 3), 1.609_344), "1 mi in km");
        assert!(nah(umrechnen(1, 1.0, 2, 5), 2.204_622_621_848_776), "1 kg in lb");
        assert!(nah(umrechnen(TEMPERATUR, 100.0, 0, 1), 212.0));
        assert!(nah(umrechnen(TEMPERATUR, -40.0, 1, 0), -40.0));
        assert!(nah(umrechnen(TEMPERATUR, 0.0, 2, 0), -273.15));
        assert!(nah(umrechnen(TEMPERATUR, 32.0, 1, 2), 273.15));
        assert!(nah(umrechnen(3, 1.0, 5, 1), 3.785_411_784), "1 gal in l");
        assert!(nah(umrechnen(4, 1.0, 2, 1), 10_000.0), "1 ha in m²");
        assert!(nah(umrechnen(5, 100.0, 1, 0), 27.777_777_777_777_78), "100 km/h in m/s");
        assert!(nah(umrechnen(6, 1.0, 6, 2), 1073.741_824), "1 GiB in MB");
        assert!(nah(umrechnen(7, 1.5, 3, 2), 90.0), "1,5 h in min");
        // hin und zurück in jedem Bereich gleich
        for (b, bereich) in BEREICHE.iter().enumerate() {
            let n = bereich.einheiten.len();
            for von in 0..n {
                for nach in 0..n {
                    assert!(nah(umrechnen(b, umrechnen(b, 12.5, von, nach), nach, von), 12.5), "Bereich {b}: {von} → {nach} → {von}");
                }
            }
        }
    }

    #[test]
    fn erste_ziffer_ersetzt_die_vorgabe() {
        let mut u = Umrechner::default();
        assert_eq!(u.eingabe, "1");
        u.taste('5');
        assert_eq!(u.eingabe, "5");
        u.taste('0');
        u.bereich_waehlen(1);
        assert_eq!(u.eingabe, "50", "der Wert bleibt beim Wechseln sichtbar");
        u.taste('n');
        u.taste('7');
        assert_eq!(u.eingabe, "-7");
        u.taste(',');
        u.taste('5');
        assert_eq!(u.eingabe, "-7.5");
    }

    #[test]
    fn kleine_werte_mit_exponent() {
        let anzeigen = |x| komma(&super::anzeigen(x));
        assert_eq!(anzeigen(5.0 / 86_400_000.0), "5,78704e-8", "5 ms in d");
        assert_eq!(anzeigen(-0.000_012_345_67), "-1,23457e-5");
        assert_eq!(anzeigen(0.0001), "0,0001");
        assert_eq!(anzeigen(0.0), "0");
        let mut u = Umrechner::default();
        u.bereich_waehlen(7);
        u.wahl[7] = (0, 4);
        assert_eq!(komma(&u.hinweis()), "1 ms = 1,15741e-8 d");
        u.taste('C');
        u.taste('5');
        assert_eq!(komma(&u.ergebnis()), "5,78704e-8");
        // aus der Zwischenablage, wie sie dort steht
        assert!(u.einfuegen("5,78704e-8 d") && (u.wert() - 5.78704e-8).abs() < 1e-14);
        assert!(u.einfuegen("2e-20"));
        u.taste('n');
        assert!(u.wert() < 0.0);
        u.taste('3');
        assert_eq!(u.eingabe, "3", "an einen Exponenten hängt sich nichts an");
        for text in ["1.234,5", "1,234.5", "1234.5 m", "1\u{202F}234,5"] {
            assert!(u.einfuegen(text));
            assert_eq!(u.eingabe, "1234.5", "{text}");
        }
        assert!(!u.einfuegen("Text") && u.eingabe == "1234.5");
    }

    #[test]
    fn eingabe_und_anzeige() {
        let mut u = Umrechner::default();
        assert_eq!(komma(&u.text()), "0 1 m = 3,280839895 ft");
        for c in "C25,4".chars() {
            u.taste(c);
        }
        u.bereich_waehlen(0);
        u.wahl[0] = (0, 4);
        assert_eq!(u.ergebnis(), "1", "25,4 mm = 1 in");
        u.taste(',');
        assert_eq!(u.eingabe, "25.4", "zweites Komma bleibt weg");
        u.taste('n');
        assert_eq!(komma(&u.eingabe_text()), "-25,4");
        u.taste('n');
        u.taste('<');
        u.taste('<');
        assert_eq!(u.eingabe_text(), "25");
        u.taste('C');
        assert_eq!(u.eingabe_text(), "0");
        u.taste('n');
        assert_eq!(u.eingabe_text(), "0", "nur Minus zeigt 0");
        u.taste('5');
        assert_eq!(u.eingabe_text(), "-5");
        u.taste('C');
        u.taste(',');
        assert_eq!(komma(&u.eingabe_text()), "0,");
        for _ in 0..20 {
            u.taste('9');
        }
        assert_eq!(u.eingabe.chars().filter(|c| c.is_ascii_digit()).count(), 12);
    }

    #[test]
    fn einheiten_tauschen_und_hinweis() {
        let mut u = Umrechner::default();
        u.bereich_waehlen(TEMPERATUR);
        assert_eq!((u.von(), u.nach()), ("°C", "°F"));
        assert_eq!(komma(&u.hinweis()), "1 °C = 33,8 °F");
        u.tauschen();
        assert_eq!(komma(&u.hinweis()), "1 °F = -17,2222 °C");
        assert_eq!((u.von(), u.nach()), ("°F", "°C"));
        u.einheit_waehlen(true, 2);
        assert_eq!((u.von(), u.nach()), ("°F", "K"));
        u.einheit_waehlen(true, 1);
        assert_eq!((u.von(), u.nach()), ("K", "°F"), "nie auf beiden Seiten dieselbe: getauscht");
        u.einheit_waehlen(false, 1);
        assert_eq!((u.von(), u.nach()), ("°F", "K"));
        u.einheit_waehlen(false, 9);
        assert_eq!((u.von(), u.nach()), ("°F", "K"), "gibt es nicht");
        u.tauschen();
        assert_eq!((u.von(), u.nach()), ("K", "°F"));
        // Wahl je Bereich bleibt beim Wechsel erhalten
        u.bereich_waehlen(0);
        assert_eq!((u.von(), u.nach()), ("m", "ft"));
        u.bereich_waehlen(TEMPERATUR);
        assert_eq!((u.von(), u.nach()), ("K", "°F"));
        u.bereich_waehlen(99);
        assert_eq!(u.bereich, TEMPERATUR);
    }

    #[test]
    fn auswahl_speichern_und_laden() {
        let mut u = Umrechner::default();
        u.bereich_waehlen(TEMPERATUR);
        u.tauschen();
        u.bereich_waehlen(6);
        u.einheit_waehlen(true, u.wahl[6].1 + 1);
        let t = u.als_text();
        assert_eq!(t, "6 2-5 2-5 1-0 1-5 1-4 1-2 2-6 3-2");
        let v = Umrechner::aus_text(&t);
        assert_eq!((v.bereich, v.wahl), (u.bereich, u.wahl));
        assert_eq!(v.eingabe, "1", "der Wert wird nicht gespeichert");
        // Ungültiges bleibt bei der Vorgabe
        let d = Umrechner::default();
        for kaputt in ["", "x", "99", "1 9-9 2-x -1 7", "3 0-0 0-0 0-0 0-0 0-0 0-0 0-0 0-0 0-0 0-0"] {
            let v = Umrechner::aus_text(kaputt);
            assert!(v.bereich < BEREICHE.len(), "{kaputt}");
            for (i, &(von, nach)) in v.wahl.iter().enumerate() {
                assert!(von < BEREICHE[i].einheiten.len() && nach < BEREICHE[i].einheiten.len(), "{kaputt}");
            }
        }
        let v = Umrechner::aus_text("1 9-9 2-x");
        assert_eq!((v.bereich, v.wahl), (1, d.wahl));
        assert_eq!(Umrechner::aus_text("7 0-1").wahl[0], (0, 1));
    }

    #[test]
    fn stand_passt_in_den_textmerker() {
        let mut u = Umrechner::default();
        for c in "999999999999".chars() {
            u.taste(c);
        }
        u.taste('n');
        for b in 0..BEREICHE.len() {
            u.bereich_waehlen(b);
            for von in 0..BEREICHE[b].einheiten.len() {
                u.einheit_waehlen(false, von);
                for nach in (0..BEREICHE[b].einheiten.len()).filter(|&n| n != von) {
                    u.einheit_waehlen(false, von);
                    u.einheit_waehlen(true, nach);
                    assert!(u.text().len() <= 64, "{}", u.text());
                    assert!(glatt::breite(Schrift::Klein, &u.hinweis()) <= karten()[3].2 - 16, "{}", u.hinweis());
                }
            }
        }
    }

    /// Tasten und Bereiche liegen im Arbeitsbereich, mindestens 40 Punkte
    /// gross und ohne sich zu überdecken.
    #[test]
    fn tasten_liegen_im_fenster() {
        let mut alle: Vec<Lage> = (0..TASTEN.len()).map(taste_lage).collect();
        alle.extend(reiter_lagen().map(|l| (l.0, REITER.1, l.2, ui::REITER_H)));
        let [eingabe, ergebnis, tauschen, _] = karten();
        alle.extend([einheit_lage(eingabe), einheit_lage(ergebnis), tauschen]);
        // der Tauschknopf berührt keine der Zahlen
        assert!(tauschen.1 >= eingabe.1 + eingabe.3 + 4 && ergebnis.1 >= tauschen.1 + tauschen.3 + 4);
        for (i, a) in alle.iter().enumerate() {
            assert!(a.0 >= 0 && a.1 >= 0 && a.0 + a.2 <= FW - 10 && a.1 + a.3 <= FH - 53, "{a:?}");
            assert!(a.2 >= 40 && a.3 >= 40, "{a:?}");
            for b in &alle[i + 1..] {
                assert!(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1, "{a:?} {b:?}");
            }
        }
        assert!("0123456789,n<C".chars().all(|c| taste_id(c).is_some()));
    }

    #[test]
    fn dreiergruppen() {
        let g = |s: &str| gruppiert(s).replace('\u{202F}', " ");
        assert_eq!((g("118800000").as_str(), g("-12345,6789").as_str()), ("118 800 000", "-12 345,6789"));
        assert_eq!((g("1234").as_str(), g("3,280839895").as_str(), g("5,78704e-8").as_str()), ("1234", "3,280839895", "5,78704e-8"));
    }
}
