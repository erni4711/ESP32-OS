//! A2: Rechner (Auftrag Abschnitt 5) – Grundrechenarten wie ein
//! Taschenrechner: Eingabe von links nach rechts („12 × 3,5 =“ → 42),
//! Komma als Dezimalzeichen, C löscht alles, ← die letzte Ziffer. Grosse
//! Tasten für den Finger; Tasten der Tastatur (Ziffern, + - * /, Komma oder
//! Punkt, Eingabe, Rücktaste) gehen auch. Über der Zahl steht klein die
//! laufende Rechnung („12 ×“, nach „=“ „12 × 3,5 =“).
//! Z44: Ein Tipp auf die Anzeige kopiert die Zahl in die Zwischenablage
//! (oben steht kurz „Kopiert“).

use crate::ui::{self, Lage, Schrift, Zeichen};
use kern::sys;

// Fenster (Arbeitsbereich-Koordinaten)
pub const FX: i32 = 168;
pub const FY: i32 = 2;
pub const FW: i32 = 304;
pub const FH: i32 = 308;
/// Anzeige: Rechnung klein, darunter die Zahl
pub const ANZEIGE: Lage = (8, 0, 278, 52);
/// Tastenfeld: erste Taste, Tastengrösse, Abstand – mit dem Abstand treffen
/// die Finger 70 × 40 px, fünf Reihen passen über die Taskleiste
pub const TASTEN_X: i32 = 8;
pub const TASTEN_Y: i32 = 53;
pub const TASTE_W: i32 = 66;
pub const TASTE_H: i32 = 36;
pub const ABSTAND: i32 = 4;

/// Tasten in Reihen (Beschriftung, Zeichen)
pub const TASTEN: [[(&str, char); 4]; 5] = [
    [("C", 'C'), ("<-", '<'), ("%", '%'), ("÷", '/')],
    [("7", '7'), ("8", '8'), ("9", '9'), ("×", '*')],
    [("4", '4'), ("5", '5'), ("6", '6'), ("−", '-')],
    [("1", '1'), ("2", '2'), ("3", '3'), ("+", '+')],
    [("0", '0'), (",", ','), ("±", 'n'), ("=", '=')],
];

const K_TASTE: u32 = 10;
/// Z44: unsichtbarer Knopf über der Anzeige
const K_ANZEIGE: u32 = 2;

/// Zuletzt angezeigter Text (für Tests und das Board-Log).
static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Text, den der Rechner zuletzt angezeigt hat.
pub fn anzeige_zuletzt() -> String {
    ZULETZT.holen()
}

/// Rechenwerk (ohne Oberfläche – auch für Tests).
#[derive(Default)]
pub struct Rechner {
    /// gespeicherter Wert und ausstehende Rechenart
    wert: f64,
    op: Option<char>,
    /// Eingabe als Text (Ziffern, Komma, Minus) – leer = Ergebnis zeigen
    eingabe: String,
    /// angezeigter Wert, wenn keine Eingabe läuft
    anzeige: f64,
    fehler: bool,
    /// Eingabe stammt aus „%“: die nächste Ziffer beginnt eine neue Zahl
    ersetzen: bool,
    /// zuletzt mit „=“ gerechnet („12 × 3,5 =“), bis zur nächsten Taste
    gerechnet: String,
}

/// Rechenzeichen wie auf den Tasten.
fn zeichen(op: char) -> &'static str {
    match op {
        '*' => "×",
        '/' => "÷",
        '-' => "-",
        _ => "+",
    }
}

fn als_zahl(s: &str) -> f64 {
    s.replace(',', ".").parse().unwrap_or(0.0)
}

/// Zahl für die Anzeige: höchstens 12 Stellen, Komma, ohne Nullen am Ende.
pub fn formatieren(x: f64) -> String {
    if !x.is_finite() {
        return "Fehler".into();
    }
    if x != 0.0 && (x.abs() >= 1e12 || x.abs() < 1e-9) {
        return format!("{x:.6e}").replace('.', ",");
    }
    let mut s = format!("{x:.10}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" {
        s = "0".into();
    }
    // höchstens 12 Ziffern
    let ziffern = s.chars().filter(|c| c.is_ascii_digit()).count();
    if ziffern > 12 {
        let ganz = s.split('.').next().unwrap_or("").trim_start_matches('-').len();
        let nach = 12usize.saturating_sub(ganz);
        s = format!("{x:.nach$}");
        if s.contains('.') {
            s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        }
    }
    s.replace('.', ",")
}

impl Rechner {
    /// Angezeigter Text.
    pub fn anzeige(&self) -> String {
        if self.fehler {
            return "Fehler".into();
        }
        if self.eingabe.is_empty() { formatieren(self.anzeige) } else { self.eingabe.clone() }
    }

    /// Laufende Rechnung für die kleine Zeile links: ausstehende Rechenart
    /// („12 ×“), nach „=“ die ganze Rechnung, sonst leer.
    pub fn vorgang(&self) -> String {
        if self.fehler {
            return String::new();
        }
        match self.op {
            Some(o) => format!("{} {}", formatieren(self.wert), zeichen(o)),
            None => self.gerechnet.clone(),
        }
    }

    fn rechnen(&mut self) {
        let b = if self.eingabe.is_empty() { self.anzeige } else { als_zahl(&self.eingabe) };
        let r = match self.op {
            Some('+') => self.wert + b,
            Some('-') => self.wert - b,
            Some('*') => self.wert * b,
            Some('/') => {
                if b == 0.0 {
                    self.fehler = true;
                    0.0
                } else {
                    self.wert / b
                }
            }
            _ => b,
        };
        // Rundungsrest bei + und − (0,3 − 0,1 − 0,2 ergibt sonst
        // −2,8e-17 statt 0): weit unter der Genauigkeit der Summanden = 0
        let r = if matches!(self.op, Some('+') | Some('-')) && r.abs() < 1e-12 * self.wert.abs().max(b.abs()) { 0.0 } else { r };
        self.ersetzen = false;
        self.wert = r;
        self.anzeige = r;
        self.eingabe.clear();
        if !r.is_finite() {
            self.fehler = true;
        }
    }

    /// Eine Taste (Zeichen aus `TASTEN` oder der Tastatur).
    pub fn taste(&mut self, c: char) {
        if self.fehler && c != 'C' {
            return;
        }
        self.gerechnet.clear();
        match c {
            '0'..='9' => {
                if std::mem::take(&mut self.ersetzen) {
                    self.eingabe.clear();
                }
                if self.eingabe.chars().filter(|c| c.is_ascii_digit()).count() < 12 {
                    // führende Null ersetzen (auch nach ± : „-0“ → „-5“)
                    if self.eingabe == "0" || self.eingabe == "-0" {
                        self.eingabe.pop();
                    }
                    self.eingabe.push(c);
                }
            }
            ',' | '.' => {
                if std::mem::take(&mut self.ersetzen) {
                    self.eingabe.clear();
                }
                if self.eingabe.is_empty() || self.eingabe == "-" {
                    self.eingabe.push('0');
                }
                if !self.eingabe.contains(',') {
                    self.eingabe.push(',');
                }
            }
            '+' | '-' | '*' | '/' => {
                // zweimal Rechenart hintereinander: nur die Art wechseln
                if self.eingabe.is_empty() && self.op.is_some() {
                    self.op = Some(c);
                    return;
                }
                self.rechnen();
                self.op = Some(c);
            }
            '=' => {
                let vorher = self.op.map(|o| {
                    let b = if self.eingabe.is_empty() { formatieren(self.anzeige) } else { self.eingabe.clone() };
                    format!("{} {} {b} =", formatieren(self.wert), zeichen(o))
                });
                self.rechnen();
                self.op = None;
                if !self.fehler {
                    self.gerechnet = vorher.unwrap_or_default();
                }
            }
            '%' => {
                // ohne eigene Zahl nach einer Rechenart oder zum zweiten Mal:
                // nichts (sonst „200 + %“ = 400, „10 % %“ = 0,1)
                if self.ersetzen || (self.eingabe.is_empty() && self.op.is_some()) {
                    return;
                }
                // Prozent vom gespeicherten Wert (200 + 10 % = 220)
                let b = if self.eingabe.is_empty() { self.anzeige } else { als_zahl(&self.eingabe) };
                let p = if matches!(self.op, Some('+') | Some('-')) { self.wert * b / 100.0 } else { b / 100.0 };
                self.eingabe = formatieren(p);
                self.ersetzen = true;
            }
            'n' => {
                if self.eingabe.is_empty() && self.op.is_some() {
                    // nach einer Rechenart: neue negative Zahl („5 + ± 3“ = 2)
                    self.eingabe.push('-');
                } else if self.eingabe.is_empty() {
                    self.anzeige = -self.anzeige;
                    self.wert = self.anzeige;
                } else if let Some(rest) = self.eingabe.strip_prefix('-') {
                    self.eingabe = rest.to_string();
                } else {
                    self.eingabe.insert(0, '-');
                }
            }
            '<' => {
                self.ersetzen = false;
                self.eingabe.pop();
                if self.eingabe == "-" {
                    self.eingabe.clear();
                }
            }
            'C' => *self = Rechner::default(),
            _ => {}
        }
    }
}

/// Lage der Taste `i` (Reihe × 4 + Spalte); im Stil „KolibriOS“ grösser und
/// enger, wie früher.
fn taste_lage(i: usize) -> Lage {
    let (si, zi) = ((i % 4) as i32, (i / 4) as i32);
    if kern::thema::oldschool() {
        return (TASTEN_X + si * 70, 40 + zi * 43, 67, 40);
    }
    (TASTEN_X + si * (TASTE_W + ABSTAND), TASTEN_Y + zi * (TASTE_H + ABSTAND), TASTE_W, TASTE_H)
}

/// Lage der Anzeige.
fn anzeige_lage() -> Lage {
    if kern::thema::oldschool() { (8, 3, 278, 34) } else { ANZEIGE }
}

/// Mitte der Taste mit Zeichen `c` (Arbeitsbereich) – für Tests/Autopilot.
pub fn tastenmitte(c: char) -> Option<(i32, i32)> {
    let (x, y, w, h) = taste_lage(TASTEN.iter().flatten().position(|t| t.1 == c)?);
    Some((x + w / 2, y + h / 2))
}

fn zeichnen(r: &Rechner) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xE8EAEE), 0, Some(kern::sprache::t("Calculator", "Rechner")));
    ui::seite();
    ui::ziel(K_ANZEIGE, anzeige_lage());
    anzeige_zeichnen(r, None);
    let alt = kern::thema::oldschool();
    sys::malen(|z| {
        // früher: weisse, graue und blaue Tasten mit Kante, grosse Schrift
        for (i, (beschriftung, c)) in TASTEN.iter().flatten().enumerate().filter(|_| alt) {
            let l = taste_lage(i);
            let farbe = match c {
                '=' => kern::thema::akzent(),
                '+' | '-' | '*' | '/' => 0xC9D6EA,
                'C' | '<' | '%' | 'n' => 0xD8D8D8,
                _ => 0xFFFFFF,
            };
            ui::alt_knopf(z, l, farbe);
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::Riesig, beschriftung, if *c == '=' { 0xFFFFFF } else { kern::thema::alt(0x202020) });
        }
        for (zi, reihe) in TASTEN.iter().enumerate().filter(|_| !alt) {
            for (si, (beschriftung, c)) in reihe.iter().enumerate() {
                let l = (TASTEN_X + si as i32 * (TASTE_W + ABSTAND), TASTEN_Y + zi as i32 * (TASTE_H + ABSTAND), TASTE_W, TASTE_H);
                let (cx, cy) = (l.0 + l.2 / 2, l.1 + l.3 / 2);
                let farbe = match c {
                    '=' => {
                        ui::z_schleier(z, l, 14, (kern::thema::akzent(), 256));
                        0xFFFFFF
                    }
                    '+' | '-' | '*' | '/' => {
                        ui::z_schleier(z, l, 14, (kern::thema::akzent(), if f.dunkel { 84 } else { 36 }));
                        // (dunkler: die Taste trägt schon einen Hauch davon)
                        let a = kern::thema::akzent_text();
                        if f.dunkel || kern::thema::oldschool() { a } else { kern::thema::misch(a, f.text, 100) }
                    }
                    'C' | '<' | '%' | 'n' => {
                        ui::z_schleier(z, l, 14, f.fuellung);
                        f.text
                    }
                    _ => {
                        ui::z_perle(z, l, 14, f.perle);
                        f.text
                    }
                };
                if *c == '<' {
                    ui::z_zeichen(z, cx, cy, 24, Zeichen::Loeschen, farbe);
                } else {
                    ui::z_mitte(z, l.0, cy, l.2, Schrift::Gross, beschriftung, farbe);
                }
            }
        }
    });
    for i in 0..20 {
        // mit dem Abstand dazwischen
        let (x, y, w, h) = taste_lage(i);
        let r = if alt { 0 } else { 2 };
        ui::ziel(K_TASTE + i as u32, (x - r, y - r, w + 2 * r, h + 2 * r));
    }
    sys::neuzeichnen(2);
}

/// Anzeige neu; `hinweis` ersetzt die kleine Zeile („Kopiert“).
fn anzeige_zeichnen(r: &Rechner, hinweis: Option<&str>) {
    let f = ui::farben();
    let (x, y, w, _) = anzeige_lage();
    let s = r.anzeige();
    ZULETZT.setzen(&s);
    // (kopiert wird mit dem Bindestrich: so lesen ihn andere Programme)
    let s = crate::minus(&s);
    let v = crate::minus(&r.vorgang());
    sys::neuzeichnen(3);
    if kern::thema::oldschool() {
        // weisses Feld: links klein die Rechnung (wenn sie Platz hat), rechts
        // gross die Zahl
        let l = anzeige_lage();
        let zb = kern::glatt::breite(Schrift::Riesig, &s);
        let (klein, farbe) = match hinweis {
            Some(h) => (h, 0x2E9E6F),
            None => (v.as_str(), 0x6A7484),
        };
        sys::malen(|z| {
            ui::alt_rechteck(z, l, 0xFFFFFF);
            ui::z_rechts(z, x + w - 8, y + 17, w - 16, Schrift::Riesig, &s, if r.fehler { f.rot } else { kern::thema::alt(0x101010) });
            if 6 + kern::glatt::breite(Schrift::Text, klein) + 12 + zb + 8 <= w {
                ui::z_text(z, x + 6, y + 17, w, Schrift::Text, klein, kern::dunkel::textfarbe(farbe, kern::thema::alt(0xFFFFFF)));
            }
        });
        sys::neuzeichnen(2);
        return;
    }
    ui::grund(ANZEIGE);
    sys::malen(|z| {
        match hinweis {
            Some(h) => ui::z_rechts(z, x + w - 8, y + 9, w - 16, Schrift::KleinFett, h, f.gruen),
            None => ui::z_rechts(z, x + w - 8, y + 9, w - 16, Schrift::Klein, &v, f.text2),
        }
        let stil = if kern::glatt::breite(Schrift::Riesig, &s) <= w - 16 { Schrift::Riesig } else { Schrift::Gross };
        ui::z_rechts(z, x + w - 8, y + 34, w - 16, stil, &s, if r.fehler { kern::thema::rot_text() } else { f.text });
    });
    sys::neuzeichnen(2);
}

/// Programm „rechner“.
pub fn programm() {
    let mut r = Rechner::default();
    loop {
        match sys::warte_ereignis() {
            1 => zeichnen(&r),
            2 => {
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    let z = match (c >> 8) & 0xFF {
                        13 => '=',
                        8 => '<',
                        27 => 'C',
                        b => b as u8 as char,
                    };
                    r.taste(z);
                }
                anzeige_zeichnen(&r, None);
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if id == 1 {
                    return;
                }
                if id == K_ANZEIGE && !r.fehler {
                    let s = r.anzeige();
                    sys::ablage_text_setzen(&s);
                    sys::debug_text(&format!("Rechner: kopiert {s}"));
                    anzeige_zeichnen(&r, Some(kern::sprache::t("Copied", "Kopiert")));
                }
                if let Some(i) = id.checked_sub(K_TASTE).filter(|&i| i < 20) {
                    let c = TASTEN[i as usize / 4][i as usize % 4].1;
                    r.taste(c);
                    sys::debug_text(&format!("Rechner: {} → {}", TASTEN[i as usize / 4][i as usize % 4].0, r.anzeige()));
                    anzeige_zeichnen(&r, None);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rechne(tasten: &str) -> String {
        let mut r = Rechner::default();
        for c in tasten.chars() {
            r.taste(c);
        }
        r.anzeige()
    }

    /// Laufende Rechnung in der kleinen Zeile.
    #[test]
    fn vorgang_zeile() {
        let mut r = Rechner::default();
        for c in "12*".chars() {
            r.taste(c);
        }
        assert_eq!(r.vorgang(), "12 ×");
        for c in "3,5".chars() {
            r.taste(c);
        }
        assert_eq!(r.vorgang(), "12 ×", "während der zweiten Zahl");
        r.taste('=');
        assert_eq!((r.anzeige().as_str(), r.vorgang().as_str()), ("42", "12 × 3,5 ="));
        r.taste('5');
        assert_eq!(r.vorgang(), "", "neue Zahl: Rechnung weg");
        let mut r = Rechner::default();
        for c in "1/0=".chars() {
            r.taste(c);
        }
        assert_eq!(r.vorgang(), "", "bei Fehler nichts");
        let mut r = Rechner::default();
        for c in "5+-".chars() {
            r.taste(c);
        }
        assert_eq!(r.vorgang(), "5 -", "Rechenart gewechselt");
    }

    #[test]
    fn grundrechenarten() {
        assert_eq!(rechne("12*3,5="), "42");
        assert_eq!(rechne("1+2*3="), "9", "von links nach rechts wie ein Taschenrechner");
        assert_eq!(rechne("10/4="), "2,5");
        assert_eq!(rechne("0,1+0,2="), "0,3");
        assert_eq!(rechne("5-8="), "-3");
        assert_eq!(rechne("7/0="), "Fehler");
        assert_eq!(rechne("7/0=C"), "0");
        assert_eq!(rechne("200+10%="), "220");
        assert_eq!(rechne("123<"), "12");
        assert_eq!(rechne("5n*2="), "-10");
        assert_eq!(rechne("2+*3="), "6", "zweite Rechenart ersetzt die erste");
        assert_eq!(rechne("1/3="), "0,3333333333");
    }

    #[test]
    fn randfaelle_aus_dem_review() {
        // Rundungsrest bei + und − ist 0, echte kleine Werte bleiben
        assert_eq!(rechne("0,3-0,1-0,2="), "0");
        assert_eq!(rechne("0,1+0,2-0,3="), "0");
        assert_eq!(rechne("0,000001-0,0000009="), "0,0000001");
        // führende Null nach ±
        assert_eq!(rechne("0n5"), "-5");
        assert_eq!(rechne("0n,5"), "-0,5");
        // ± nach einer Rechenart beginnt eine negative Zahl
        assert_eq!(rechne("5+n3="), "2");
        assert_eq!(rechne("5+n"), "-");
        assert_eq!(rechne("5+n<3="), "8");
        // nach % beginnt die nächste Ziffer eine neue Zahl; % zweimal oder
        // ohne Zahl wirkt nicht
        assert_eq!(rechne("200+10%"), "20");
        assert_eq!(rechne("200+10%5="), "205");
        assert_eq!(rechne("200+10%%="), "220");
        assert_eq!(rechne("200+%="), "400", "ohne Zahl: = rechnet mit der Anzeige wie bisher");
        assert_eq!(rechne("200+%"), "200");
        assert_eq!(rechne("50%"), "0,5");
        assert_eq!(rechne("200+10%<="), "202", "Rücktaste ändert die Prozentzahl");
    }
}
