//! Umrechner: Einheiten umrechnen (Länge, Masse, Temperatur, Volumen,
//! Fläche, Geschwindigkeit, Daten, Zeit). Oben die Bereiche, links der
//! eingegebene Wert und darunter das Ergebnis, je mit ihrer Einheit;
//! Antippen einer Einheit schaltet zur nächsten, der runde Knopf dazwischen
//! tauscht. Rechts Tasten für den Finger wie im Rechner; Tasten der Tastatur
//! (Ziffern, Komma oder Punkt, Rücktaste, Esc) gehen auch.

use kern::glatt;
use kern::sprache::t;
use kern::sys;

use crate::rechner::formatieren;
use crate::ui::{self, Lage, Schrift, Zeichen};

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Schiene mit den Bereichen
const REITER: Lage = (8, 0, 594, 42);
/// Karten für Eingabe und Ergebnis
const EINGABE: Lage = (8, 52, 302, 74);
const ERGEBNIS: Lage = (8, 134, 302, 74);
/// Einheit rechts in der Karte (relativ zu ihr)
const EINHEIT: Lage = (206, 13, 84, 48);
/// Runder Knopf „Tauschen“ auf der Fuge zwischen den Karten
const TAUSCHEN: Lage = (137, 108, 44, 44);
/// Zeilen unter den Karten: Umrechnung einer Einheit, Bedienung
const HINWEIS: Lage = (8, 210, 302, 40);
/// Tastenfeld: Zeilen 0–3, Spalten 0–3
const TASTEN_X: i32 = 326;
const TASTEN_Y: i32 = 52;
const TASTE_W: i32 = 66;
const TASTE_H: i32 = 45;
const ABSTAND: i32 = 4;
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
pub const K_TASTE: u32 = 30;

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
        return format!("{x:.5e}").replace('.', ",");
    }
    formatieren(x)
}

/// Zustand (ohne Oberfläche – auch für Tests).
pub struct Umrechner {
    pub bereich: usize,
    /// gewählte Einheiten (von, nach) je Bereich
    pub wahl: [(usize, usize); 8],
    /// Eingabe als Text (Ziffern, Komma, Minus); leer = 0
    pub eingabe: String,
}

impl Default for Umrechner {
    fn default() -> Self {
        let mut wahl = [(0, 0); 8];
        for (w, b) in wahl.iter_mut().zip(BEREICHE.iter()) {
            *w = b.vorgabe;
        }
        Umrechner { bereich: 0, wahl, eingabe: "1".into() }
    }
}

impl Umrechner {
    pub fn wert(&self) -> f64 {
        self.eingabe.replace(',', ".").parse().unwrap_or(0.0)
    }

    pub fn eingabe_text(&self) -> String {
        if self.eingabe.is_empty() || self.eingabe == "-" { "0".into() } else { self.eingabe.clone() }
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
            self.bereich = b;
        }
    }

    /// Nächste Einheit (Eingabe- oder Ergebnisseite), am Ende wieder vorn.
    pub fn einheit_weiter(&mut self, nach: bool) {
        let n = BEREICHE[self.bereich].einheiten.len();
        let w = &mut self.wahl[self.bereich];
        if nach {
            w.1 = (w.1 + 1) % n;
        } else {
            w.0 = (w.0 + 1) % n;
        }
    }

    pub fn tauschen(&mut self) {
        let w = &mut self.wahl[self.bereich];
        *w = (w.1, w.0);
    }

    /// Eine Taste (Zeichen aus `TASTEN` oder der Tastatur).
    pub fn taste(&mut self, c: char) {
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
                if !self.eingabe.contains(',') {
                    if self.eingabe.is_empty() || self.eingabe == "-" {
                        self.eingabe.push('0');
                    }
                    self.eingabe.push(',');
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
    (TASTEN_X + sp * (TASTE_W + ABSTAND), TASTEN_Y + ze * (TASTE_H + ABSTAND), TASTE_W, n * (TASTE_H + ABSTAND) - ABSTAND)
}

fn einheit_lage(karte: Lage) -> Lage {
    (karte.0 + EINHEIT.0, karte.1 + EINHEIT.1, EINHEIT.2, EINHEIT.3)
}

/// Felder der Bereiche: so breit wie ihr Name, mit gleich viel Luft (alle
/// Namen ausgeschrieben, in einer Schriftgrösse).
fn reiter_lagen() -> [Lage; 8] {
    let (x, y, w, h) = REITER;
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
fn gruppiert(s: &str) -> String {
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
    ui::grund(REITER);
    sys::malen(|z| {
        ui::z_schleier(z, REITER, REITER.3 / 2, f.fuellung);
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
fn werte_zeichnen(u: &Umrechner) {
    let f = ui::farben();
    let (ein, aus, hinweis) = (gruppiert(&u.eingabe_text()), gruppiert(&u.ergebnis()), u.hinweis());
    ui::grund((EINGABE.0, EINGABE.1, EINGABE.2, HINWEIS.1 + HINWEIS.3 - EINGABE.1));
    sys::malen(|z| {
        for (l, wert, einheit, farbe) in [(EINGABE, &ein, u.von(), f.text), (ERGEBNIS, &aus, u.nach(), kern::thema::akzent_text())] {
            ui::z_karte(z, f, l);
            let platz = EINHEIT.0 - 22;
            ui::z_rechts(z, l.0 + EINHEIT.0 - 12, l.1 + l.3 / 2, platz, passend(wert, platz), wert, farbe);
            let e = einheit_lage(l);
            ui::z_flaeche(z, f, e, ui::Art::Normal);
            let cy = e.1 + e.3 / 2;
            let (platz, stil) = (e.2 - 36, if glatt::breite(Schrift::Titel, einheit) <= e.2 - 36 { Schrift::Titel } else { Schrift::TextFett });
            ui::z_text(z, e.0 + 12, cy, platz, stil, einheit, f.text);
            ui::z_zeichen(z, e.0 + e.2 - 14, cy, 16, Zeichen::Vor, f.text2);
        }
        let (x, y, w, h) = TAUSCHEN;
        tauschen_malen(z, x + w / 2, y + h / 2);
        ui::z_text(z, HINWEIS.0 + 12, HINWEIS.1 + 12, HINWEIS.2 - 24, Schrift::Klein, &hinweis, f.text2);
        ui::z_text(z, HINWEIS.0 + 12, HINWEIS.1 + 30, HINWEIS.2 - 24, Schrift::Klein, t("Tap a unit for the next one", "Einheit antippen: nächste Einheit"), f.text2);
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

fn zeichnen(u: &Umrechner) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, t("Unit converter", "Umrechner"));
    ui::seite();
    reiter_zeichnen(u);
    for (i, l) in reiter_lagen().into_iter().enumerate() {
        ui::ziel(K_BEREICH + i as u32, (l.0, REITER.1, l.2, REITER.3));
    }
    werte_zeichnen(u);
    ui::ziel(K_VON, einheit_lage(EINGABE));
    ui::ziel(K_NACH, einheit_lage(ERGEBNIS));
    ui::ziel(K_TAUSCHEN, TAUSCHEN);
    sys::malen(|z| {
        for (i, (beschriftung, c, ..)) in TASTEN.iter().enumerate() {
            let l = taste_lage(i);
            let (cx, cy) = (l.0 + l.2 / 2, l.1 + l.3 / 2);
            if matches!(c, 'C' | '<' | 'n') {
                ui::z_schleier(z, l, 14, f.fuellung);
            } else {
                ui::z_perle(z, l, 14, f.perle);
            }
            if *c == '<' {
                ui::z_zeichen(z, cx, cy, 24, Zeichen::Loeschen, f.text);
            } else {
                ui::z_mitte(z, l.0, cy, l.2, Schrift::Gross, beschriftung, f.text);
            }
        }
    });
    for i in 0..TASTEN.len() {
        let (x, y, w, h) = taste_lage(i);
        ui::ziel(K_TASTE + i as u32, (x - 2, y - 2, w + ABSTAND, h + ABSTAND));
    }
    sys::neuzeichnen(2);
}

/// Nur, was sich ändert (die Knöpfe bleiben); `reiter` = anderer Bereich.
fn teil_zeichnen(u: &Umrechner, reiter: bool) {
    sys::neuzeichnen(3);
    if reiter {
        reiter_zeichnen(u);
    }
    werte_zeichnen(u);
    sys::neuzeichnen(2);
}

/// Programm „umrechner“.
pub fn programm() {
    let gespeichert = crate::konfig::umrechner();
    let mut u = gespeichert.as_deref().map_or_else(Umrechner::default, Umrechner::aus_text);
    loop {
        let bereich = u.bereich;
        let geaendert = match sys::warte_ereignis() {
            1 => {
                zeichnen(&u);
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
            3 => match sys::knopf_id() >> 8 {
                1 => {
                    // Bereich und Einheiten fürs nächste Mal (nur bei Änderung)
                    let t = u.als_text();
                    if gespeichert.as_deref() != Some(t.as_str()) && !crate::konfig::umrechner_setzen(&t) {
                        sys::debug_text("Umrechner: Auswahl nicht gespeichert");
                    }
                    return;
                }
                K_VON => {
                    u.einheit_weiter(false);
                    true
                }
                K_NACH => {
                    u.einheit_weiter(true);
                    true
                }
                K_TAUSCHEN => {
                    u.tauschen();
                    true
                }
                id if (K_BEREICH..K_BEREICH + 8).contains(&id) => {
                    u.bereich_waehlen((id - K_BEREICH) as usize);
                    true
                }
                id if (K_TASTE..K_TASTE + 14).contains(&id) => {
                    u.taste(TASTEN[(id - K_TASTE) as usize].1);
                    true
                }
                _ => false,
            },
            _ => false,
        };
        if geaendert {
            teil_zeichnen(&u, u.bereich != bereich);
            sys::debug_text(&format!("Umrechner: {}", zuletzt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn kleine_werte_mit_exponent() {
        assert_eq!(anzeigen(5.0 / 86_400_000.0), "5,78704e-8", "5 ms in d");
        assert_eq!(anzeigen(-0.000_012_345_67), "-1,23457e-5");
        assert_eq!(anzeigen(0.0001), "0,0001");
        assert_eq!(anzeigen(0.0), "0");
        let mut u = Umrechner::default();
        u.bereich_waehlen(7);
        u.wahl[7] = (0, 4);
        assert_eq!(u.hinweis(), "1 ms = 1,15741e-8 d");
        u.taste('C');
        u.taste('5');
        assert_eq!(u.ergebnis(), "5,78704e-8");
    }

    #[test]
    fn eingabe_und_anzeige() {
        let mut u = Umrechner::default();
        assert_eq!(u.text(), "0 1 m = 3,280839895 ft");
        for c in "C25,4".chars() {
            u.taste(c);
        }
        u.bereich_waehlen(0);
        u.wahl[0] = (0, 4);
        assert_eq!(u.ergebnis(), "1", "25,4 mm = 1 in");
        u.taste(',');
        assert_eq!(u.eingabe, "25,4", "zweites Komma bleibt weg");
        u.taste('n');
        assert_eq!(u.eingabe_text(), "-25,4");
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
        assert_eq!(u.eingabe_text(), "0,");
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
        assert_eq!(u.hinweis(), "1 °C = 33,8 °F");
        u.tauschen();
        assert_eq!(u.hinweis(), "1 °F = -17,2222 °C");
        assert_eq!((u.von(), u.nach()), ("°F", "°C"));
        u.einheit_weiter(true);
        assert_eq!(u.nach(), "°F");
        u.einheit_weiter(true);
        u.einheit_weiter(true);
        assert_eq!(u.nach(), "°C", "nach der letzten wieder die erste");
        // Wahl je Bereich bleibt beim Wechsel erhalten
        u.bereich_waehlen(0);
        assert_eq!((u.von(), u.nach()), ("m", "ft"));
        u.bereich_waehlen(TEMPERATUR);
        assert_eq!((u.von(), u.nach()), ("°F", "°C"));
        u.bereich_waehlen(99);
        assert_eq!(u.bereich, TEMPERATUR);
    }

    #[test]
    fn auswahl_speichern_und_laden() {
        let mut u = Umrechner::default();
        u.bereich_waehlen(TEMPERATUR);
        u.tauschen();
        u.bereich_waehlen(6);
        u.einheit_weiter(true);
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
            for _ in 0..BEREICHE[b].einheiten.len() {
                u.einheit_weiter(false);
                for _ in 0..BEREICHE[b].einheiten.len() {
                    u.einheit_weiter(true);
                    assert!(u.text().len() <= 64, "{}", u.text());
                    assert!(u.hinweis().chars().count() as i32 * 8 <= HINWEIS.2 - 24, "{}", u.hinweis());
                }
            }
        }
    }

    /// Tasten und Bereiche liegen im Arbeitsbereich, mindestens 40 Punkte
    /// gross und ohne sich zu überdecken.
    #[test]
    fn tasten_liegen_im_fenster() {
        let mut alle: Vec<Lage> = (0..TASTEN.len()).map(taste_lage).collect();
        alle.extend(reiter_lagen().map(|l| (l.0, REITER.1, l.2, REITER.3)));
        alle.extend([einheit_lage(EINGABE), einheit_lage(ERGEBNIS), TAUSCHEN]);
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
