//! Umrechner: Einheiten umrechnen (Länge, Masse, Temperatur, Volumen,
//! Fläche, Geschwindigkeit, Daten, Zeit). Oben die Bereiche, darunter der
//! eingegebene Wert mit seiner Einheit und das Ergebnis; Antippen einer
//! Einheit schaltet zur nächsten, „Tauschen“ dreht die Richtung um. Grosse
//! Tasten für den Finger; Tasten der Tastatur (Ziffern, Komma oder Punkt,
//! Rücktaste, Esc) gehen auch.

use kern::sprache::t;
use kern::sys;

use crate::rechner::formatieren;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Bereichs-Knöpfe (Arbeitsbereich): erster bei (BX, BY), je BW × BH
pub const BX: i32 = 4;
pub const BY: i32 = 4;
pub const BW: i32 = 72;
pub const BH: i32 = 34;
pub const BS: i32 = 76;
/// Eingabe- und Ergebnisfeld (x, y, w, h), Einheiten-Knöpfe rechts daneben
pub const EINGABE: (i32, i32, i32, i32) = (4, 46, 260, 40);
pub const ERGEBNIS: (i32, i32, i32, i32) = (4, 92, 260, 40);
pub const EINHEIT_X: i32 = 268;
pub const EINHEIT_W: i32 = 112;
/// „Tauschen“ (x, y, w, h)
pub const TAUSCHEN: (i32, i32, i32, i32) = (386, 46, 220, 40);
/// Tastenfeld: zwei Reihen zu sieben Tasten
pub const TASTEN_X: i32 = 4;
pub const TASTEN_Y: i32 = 142;
pub const TASTE_W: i32 = 84;
pub const TASTE_H: i32 = 50;
pub const ABSTAND: i32 = 3;
pub const TASTEN: [[(&str, char); 7]; 2] = [
    [("1", '1'), ("2", '2'), ("3", '3'), ("4", '4'), ("5", '5'), ("6", '6'), ("7", '7')],
    [("8", '8'), ("9", '9'), ("0", '0'), (",", ','), ("±", 'n'), ("<-", '<'), ("C", 'C')],
];

const K_BEREICH: u32 = 10;
const K_VON: u32 = 20;
const K_NACH: u32 = 21;
const K_TAUSCHEN: u32 = 22;
const K_TASTE: u32 = 30;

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
    Bereich { name: ("Temp.", "Temp."), einheiten: &[e("°C", 1.0), e("°F", 1.0), e("K", 1.0)], vorgabe: (0, 1) },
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
    /// gültige Stellen, damit die Zeile neben „Tauschen“ passt).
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

/// Mitte des Bereichs-Knopfs `b` (Arbeitsbereich) – für Tests/Autopilot.
pub fn bereich_mitte(b: usize) -> (i32, i32) {
    (BX + b as i32 * BS + BW / 2, BY + BH / 2)
}

/// Mitte des Einheiten-Knopfs (Eingabe- oder Ergebnisseite).
pub fn einheit_mitte(nach: bool) -> (i32, i32) {
    let (_, y, _, h) = if nach { ERGEBNIS } else { EINGABE };
    (EINHEIT_X + EINHEIT_W / 2, y + h / 2)
}

pub fn tauschen_mitte() -> (i32, i32) {
    let (x, y, w, h) = TAUSCHEN;
    (x + w / 2, y + h / 2)
}

/// Mitte der Taste mit Zeichen `c`.
pub fn tastenmitte(c: char) -> Option<(i32, i32)> {
    TASTEN.iter().enumerate().find_map(|(zi, reihe)| {
        reihe.iter().position(|t| t.1 == c).map(|si| {
            (TASTEN_X + si as i32 * (TASTE_W + ABSTAND) + TASTE_W / 2, TASTEN_Y + zi as i32 * (TASTE_H + ABSTAND) + TASTE_H / 2)
        })
    })
}

fn text(x: i32, y: i32, s: &str, farbe: u32, gross: bool) {
    let f = if gross { 0x3100_0000 } else { 0x3000_0000 };
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, f | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn knopf(id: u32, (x, y, w, h): (i32, i32, i32, i32), farbe: u32, beschriftung: &str, schrift: u32, gross: bool) {
    sys::knopf((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, id, farbe);
    let z = if gross { 16 } else { 8 };
    let breite = beschriftung.chars().count() as i32 * z;
    text(x + (w - breite) / 2, y + (h - 2 * z) / 2, beschriftung, schrift, gross);
}

fn feld(r: (i32, i32, i32, i32), s: &str, farbe: u32) {
    let (x, y, w, h) = r;
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, 0xFFFFFF);
    // rechtsbündig, grosse Schrift; zu lang: kleine Schrift
    let gross = s.chars().count() as i32 * 16 <= w - 16;
    let z = if gross { 16 } else { 8 };
    let breite = s.chars().count() as i32 * z;
    text(x + w - 8 - breite, y + (h - 2 * z) / 2, s, farbe, gross);
}

/// Bereiche, Felder, Einheiten und Hinweis (alles ausser dem Tastenfeld).
fn oben_zeichnen(u: &Umrechner) {
    for (i, b) in BEREICHE.iter().enumerate() {
        let an = i == u.bereich;
        knopf(K_BEREICH + i as u32, (BX + i as i32 * BS, BY, BW, BH), if an { 0x3A7BD5 } else { 0xD8D8D8 }, t(b.name.0, b.name.1), if an { 0xFFFFFF } else { 0x202020 }, false);
    }
    feld(EINGABE, &u.eingabe_text(), 0x101010);
    feld(ERGEBNIS, &u.ergebnis(), 0x1A5FB4);
    knopf(K_VON, (EINHEIT_X, EINGABE.1, EINHEIT_W, EINGABE.3), 0xFFFFFF, u.von(), 0x202020, true);
    knopf(K_NACH, (EINHEIT_X, ERGEBNIS.1, EINHEIT_W, ERGEBNIS.3), 0xFFFFFF, u.nach(), 0x1A5FB4, true);
    sys::rechteck((TAUSCHEN.0 as u32) << 16 | TAUSCHEN.2 as u32, ((ERGEBNIS.1) as u32) << 16 | 40, 0xE8EAEE);
    let h = u.hinweis();
    text(TAUSCHEN.0 + 2, ERGEBNIS.1 + 4, &h, 0x505050, false);
    text(TAUSCHEN.0 + 2, ERGEBNIS.1 + 22, t("Tap a unit to change", "Einheit antippen"), 0x808080, false);
    let s = u.text();
    ZULETZT.setzen(&s);
}

fn zeichnen(u: &Umrechner) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Unit converter", "Umrechner")));
    knopf(K_TAUSCHEN, TAUSCHEN, 0xC9D6EA, t("Swap", "Tauschen"), 0x202020, true);
    for (zi, reihe) in TASTEN.iter().enumerate() {
        for (si, (beschriftung, c)) in reihe.iter().enumerate() {
            let x = TASTEN_X + si as i32 * (TASTE_W + ABSTAND);
            let y = TASTEN_Y + zi as i32 * (TASTE_H + ABSTAND);
            let farbe = if matches!(c, 'C' | '<' | 'n') { 0xD8D8D8 } else { 0xFFFFFF };
            knopf(K_TASTE + (zi * 7 + si) as u32, (x, y, TASTE_W, TASTE_H), farbe, beschriftung, 0x202020, true);
        }
    }
    oben_zeichnen(u);
    sys::neuzeichnen(2);
}

/// Programm „umrechner“.
pub fn programm() {
    let gespeichert = crate::konfig::umrechner();
    let mut u = gespeichert.as_deref().map_or_else(Umrechner::default, Umrechner::aus_text);
    loop {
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
                    let i = (id - K_TASTE) as usize;
                    u.taste(TASTEN[i / 7][i % 7].1);
                    true
                }
                _ => false,
            },
            _ => false,
        };
        if geaendert {
            oben_zeichnen(&u);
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
                    assert!(u.hinweis().chars().count() as i32 * 8 <= TAUSCHEN.2 - 4, "{}", u.hinweis());
                }
            }
        }
    }

    #[test]
    fn tasten_liegen_im_fenster() {
        for reihe in TASTEN {
            for (_, c) in reihe {
                let (x, y) = tastenmitte(c).expect("Taste");
                assert!(x + TASTE_W / 2 <= FW - 10 && y + TASTE_H / 2 <= FH - 53, "{c}: {x},{y}");
            }
        }
        let (x, _) = bereich_mitte(7);
        assert!(x + BW / 2 <= FW - 10);
    }
}
