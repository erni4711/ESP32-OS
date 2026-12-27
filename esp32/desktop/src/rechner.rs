//! A2: Rechner (Auftrag Abschnitt 5) – Grundrechenarten wie ein
//! Taschenrechner: Eingabe von links nach rechts („12 × 3,5 =“ → 42),
//! Dezimalzeichen nach der Sprache, C löscht alles, ← die letzte Ziffer. Grosse
//! Tasten für den Finger; Tasten der Tastatur (Ziffern, + - * /, Komma oder
//! Punkt, Eingabe, Rücktaste) gehen auch. Neben der Zahl steht klein die
//! laufende Rechnung („12 ×“, nach „=“ „12 × 3,5 =“).
//! Z44: Ein Tipp auf die Anzeige kopiert die Zahl in die Zwischenablage
//! (daneben steht kurz „Kopiert“), ein langer Druck bietet auch „Einfügen“ an.

use crate::shell::LEISTE_H;
use crate::ui::{self, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::sys;

/// Fenster: so hoch, wie über der Taskleiste Platz ist, mit demselben Rand
/// wie die anderen Fenster (im Stil „KolibriOS“ wie früher).
pub fn fensterlage() -> Lage {
    if kern::thema::oldschool() { (168, 2, 304, 308) } else { (168, 4, 304, kern::fenster::hoehe() - LEISTE_H - 6) }
}

/// Tastenfeld: Breite mit Abstand, Abstand
const TASTE_B: i32 = 70;
const ABSTAND: i32 = 3;

/// Oberkante des Tastenfelds und Höhe einer Reihe samt Abstand: Die Tasten sind
/// so hoch, wie es geht, mit ihrem Abstand mindestens 42 Punkte.
fn reihen() -> (i32, i32) {
    if kern::thema::oldschool() {
        return (40, 43);
    }
    let oben = 42;
    (oben, (fensterlage().3 - KOPF_UND_RAND - oben) / 5)
}
/// Titelleiste und unterer Rand des Fensters
const KOPF_UND_RAND: i32 = 48 + 5;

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
    /// Eingabe als Text (Ziffern, Punkt, Minus) – leer = Ergebnis zeigen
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
    kern::zahl::lesen(s).unwrap_or(0.0)
}

/// Dezimalzeichen der Sprache.
pub fn dezimalzeichen() -> &'static str {
    t(".", ",")
}

/// Zahl (mit Punkt, wie gerechnet wird) in der Schreibweise der Sprache.
pub fn schreibweise(s: &str) -> String {
    s.replace('.', dezimalzeichen())
}

/// Zahl am Anfang eines Texts aus der Zwischenablage, wie immer sie dort
/// steht: „3.5“ und „3,5“, „1,234.56“ und „1.234,56“, „1 234,5“, „−4“,
/// „5,787e-8“, auch mit einer Einheit dahinter.
pub fn zahl_lesen(text: &str) -> Option<f64> {
    let z: Vec<char> = text.trim_start().chars().take(64).collect();
    let ziffer = |i: usize| z.get(i).is_some_and(char::is_ascii_digit);
    let mut s = String::new();
    let mut i = 0;
    if let Some('-' | '−' | '–' | '+') = z.first() {
        if z[0] != '+' {
            s.push('-');
        }
        i = 1;
    }
    while let Some(&c) = z.get(i) {
        match c {
            '0'..='9' | '.' | ',' => s.push(c),
            // Tausenderzeichen: nur vor drei Ziffern
            ' ' | '\u{A0}' | '\u{202F}' | '\'' | '’' if ziffer(i + 1) && ziffer(i + 2) && ziffer(i + 3) && !ziffer(i + 4) => {}
            _ => break,
        }
        i += 1;
    }
    // Stehen beide da, trennt das hintere die Stellen nach dem Komma; das
    // andere und jedes, das mehrmals vorkommt, trennt Tausender
    let zahl = |c: char| s.matches(c).count();
    let hinten = s.rfind(['.', ',']).map(|i| s.as_bytes()[i] as char);
    let trenner = hinten.filter(|&c| zahl(c) == 1);
    if hinten.is_some() && trenner.is_none() && zahl('.') > 0 && zahl(',') > 0 {
        return None;
    }
    let mut roh: String = s.chars().filter(|&c| c.is_ascii_digit() || c == '-' || Some(c) == trenner).map(|c| if c == ',' { '.' } else { c }).collect();
    if !roh.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if let Some('e' | 'E') = z.get(i) {
        let minus = z.get(i + 1) == Some(&'-');
        let ab = i + 1 + usize::from(minus || z.get(i + 1) == Some(&'+'));
        let hoch: String = z[ab.min(z.len())..].iter().take_while(|c| c.is_ascii_digit()).collect();
        if !hoch.is_empty() {
            roh.push_str(if minus { "e-" } else { "e" });
            roh.push_str(&hoch);
        }
    }
    kern::zahl::lesen(&roh).filter(|x| x.is_finite())
}

/// Zahl für die Anzeige: höchstens 12 Stellen, ohne Nullen am Ende.
pub fn formatieren(x: f64) -> String {
    schreibweise(&gekuerzt(x))
}

/// Eingefügte Zahl als Eingabe: ganz, solange sie in die Anzeige passt.
pub(crate) fn als_eingabe(x: f64) -> String {
    let s = x.to_string();
    if s.trim_start_matches('-').len() <= 15 { s } else { gekuerzt(x) }
}

/// „1e24“ statt „1.000000e24“.
pub(crate) fn mit_exponent(x: f64, stellen: usize) -> String {
    let s = format!("{x:.stellen$e}");
    s.split_once('e').map_or_else(|| s.clone(), |(m, e)| format!("{}e{e}", m.trim_end_matches('0').trim_end_matches('.')))
}

/// [`formatieren`] mit Punkt, wie gerechnet wird.
pub(crate) fn gekuerzt(x: f64) -> String {
    if !x.is_finite() {
        return t("Error", "Fehler").into();
    }
    if x != 0.0 && (x.abs() >= 1e12 || x.abs() < 1e-9) {
        return mit_exponent(x, 6);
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
    s
}

impl Rechner {
    /// Angezeigter Text.
    pub fn anzeige(&self) -> String {
        if self.fehler {
            return t("Error", "Fehler").into();
        }
        if self.eingabe.is_empty() { formatieren(self.anzeige) } else { schreibweise(&self.eingabe) }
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
        // eingefügt mit Exponent: Die nächste Ziffer beginnt eine neue Zahl
        if self.eingabe.contains('e') && matches!(c, '0'..='9' | ',' | '.' | '<') {
            self.eingabe.clear();
        }
        if self.fehler {
            // nach „Fehler“ fängt die nächste Zahl von vorn an
            if !matches!(c, '0'..='9' | ',' | '.' | 'C') {
                return;
            }
            *self = Rechner::default();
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
                if !self.eingabe.contains('.') {
                    self.eingabe.push('.');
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
                    let b = if self.eingabe.is_empty() { formatieren(self.anzeige) } else { schreibweise(&self.eingabe) };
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
                self.eingabe = gekuerzt(p);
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

    /// Zahl aus der Zwischenablage statt der Eingabe; ohne Zahl darin
    /// geschieht nichts.
    pub fn einfuegen(&mut self, text: &str) -> bool {
        let Some(x) = zahl_lesen(text) else { return false };
        if self.fehler {
            *self = Rechner::default();
        }
        self.gerechnet.clear();
        self.ersetzen = false;
        self.eingabe = als_eingabe(x);
        true
    }
}

/// Beschriftung einer Taste: Das Dezimalzeichen richtet sich nach der Sprache.
pub(crate) fn tastentext(name: &'static str) -> &'static str {
    if name == "," { dezimalzeichen() } else { name }
}

/// Lage der Taste `i` (Reihe × 4 + Spalte).
fn taste_lage(i: usize) -> Lage {
    let (si, zi) = ((i % 4) as i32, (i / 4) as i32);
    let (oben, reihe) = reihen();
    (8 + si * TASTE_B, oben + zi * reihe, TASTE_B - ABSTAND, reihe - ABSTAND)
}

/// Lage der Anzeige: Rechnung klein, darunter die Zahl.
pub fn anzeige_lage() -> Lage {
    if kern::thema::oldschool() { (8, 3, 278, 34) } else { (8, 0, 278, 40) }
}

/// Mitte der Taste mit Zeichen `c` (Arbeitsbereich) – für Tests/Autopilot.
pub fn tastenmitte(c: char) -> Option<(i32, i32)> {
    let (x, y, w, h) = taste_lage(TASTEN.iter().flatten().position(|t| t.1 == c)?);
    Some((x + w / 2, y + h / 2))
}

fn zeichnen(r: &Rechner) {
    let f = ui::farben();
    let (fx, fy, fw, fh) = fensterlage();
    sys::neuzeichnen(1);
    sys::fenster((fx as u32) << 16 | (fw - 1) as u32, (fy as u32) << 16 | (fh - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xE8EAEE), 0, Some(t("Calculator", "Rechner")));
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
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::Riesig, tastentext(beschriftung), if *c == '=' { 0xFFFFFF } else { kern::thema::alt(0x202020) });
        }
        for (zi, reihe) in TASTEN.iter().enumerate().filter(|_| !alt) {
            for (si, (beschriftung, c)) in reihe.iter().enumerate() {
                let l = taste_lage(zi * 4 + si);
                let (cx, cy) = (l.0 + l.2 / 2, l.1 + l.3 / 2);
                let farbe = match c {
                    '=' => {
                        ui::z_schleier(z, l, ui::KNOPF_R, (kern::thema::akzent(), 256));
                        0xFFFFFF
                    }
                    '+' | '-' | '*' | '/' => {
                        ui::z_schleier(z, l, ui::KNOPF_R, (kern::thema::akzent(), if f.dunkel { 84 } else { 36 }));
                        // (dunkler: die Taste trägt schon einen Hauch davon)
                        let a = kern::thema::akzent_text();
                        if f.dunkel || kern::thema::oldschool() { a } else { kern::thema::misch(a, f.text, 100) }
                    }
                    'C' | '<' | '%' | 'n' => {
                        ui::z_schleier(z, l, ui::KNOPF_R, f.fuellung);
                        f.text
                    }
                    _ => {
                        ui::z_perle(z, l, ui::KNOPF_R, f.perle);
                        f.text
                    }
                };
                if *c == '<' {
                    ui::z_zeichen(z, cx, cy, 24, Zeichen::Loeschen, farbe);
                } else {
                    ui::z_mitte(z, l.0, cy, l.2, Schrift::Gross, tastentext(beschriftung), farbe);
                }
            }
        }
    });
    for i in 0..20 {
        // mit dem Abstand dazwischen
        let (x, y, w, h) = taste_lage(i);
        let (r, a) = if alt { (0, 0) } else { (1, ABSTAND) };
        ui::ziel(K_TASTE + i as u32, (x - r, y - r, w + a, h + a));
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
    // (mit Dreiergruppen nur zum Lesen: „1 234 567“)
    let gruppen = |s: &str| if kern::thema::oldschool() { s.to_string() } else { crate::umrechner::gruppiert(s) };
    let s = crate::minus(&gruppen(&s));
    let v = crate::minus(&r.vorgang().split(' ').map(gruppen).collect::<Vec<_>>().join(" "));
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
    ui::grund(anzeige_lage());
    let (klein, stil, farbe) = match hinweis {
        Some(h) => (h, Schrift::TextFett, f.gruen),
        None => (v.as_str(), Schrift::Text, f.text2),
    };
    let breite = |stil, s: &str| kern::glatt::breite(stil, s);
    // Links die Rechnung, rechts gross die Zahl; haben sie nebeneinander keinen
    // Platz, steht die Rechnung darüber
    let daneben = klein.is_empty() || breite(stil, klein) + 12 + breite(Schrift::Riesig, &s) <= w - 16;
    let zahl = if daneben && breite(Schrift::Riesig, &s) <= w - 16 { Schrift::Riesig } else { Schrift::Gross };
    sys::malen(|z| {
        if daneben {
            ui::z_text(z, x + 8, y + 23, w - 16, stil, klein, farbe);
        } else {
            ui::z_rechts(z, x + w - 8, y + 7, w - 16, Schrift::Klein, klein, farbe);
        }
        ui::z_rechts(z, x + w - 8, if daneben { y + 20 } else { y + 27 }, w - 16, zahl, &s, if r.fehler { kern::thema::rot_text() } else { f.text });
    });
    sys::neuzeichnen(2);
}

/// Programm „rechner“.
pub fn programm() {
    let mut r = Rechner::default();
    let mut lage = fensterlage();
    loop {
        match sys::warte_ereignis() {
            1 => {
                // der Stil hat gewechselt, während das Fenster offen ist
                if lage != fensterlage() {
                    lage = fensterlage();
                    sys::fenster_bewegen(lage.0, lage.1, lage.2 - 1, lage.3 - 1);
                }
                zeichnen(&r);
            }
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
                let k = sys::knopf_id();
                let (id, lang) = (k >> 8, k & 2 != 0);
                if id == 1 {
                    return;
                }
                let tun = match id {
                    K_ANZEIGE if lang => {
                        let m = sys::maus(0);
                        kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &[t("Copy", "Kopieren"), t("Paste", "Einfügen")])
                    }
                    K_ANZEIGE => Some(0),
                    _ => None,
                };
                if tun == Some(0) && !r.fehler {
                    let s = r.anzeige();
                    sys::ablage_text_setzen(&s);
                    sys::debug_text(&format!("Rechner: kopiert {s}"));
                    anzeige_zeichnen(&r, Some(t("Copied", "Kopiert")));
                }
                if tun == Some(1) {
                    let da = sys::ablage_text().is_some_and(|s| r.einfuegen(&s));
                    anzeige_zeichnen(&r, (!da).then(|| t("No number copied", "Keine Zahl kopiert")));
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

/// Die Sprache gilt für den ganzen Prozess, Tests stellen sie nebeneinander
/// um: Verglichen wird darum immer mit Komma.
#[cfg(test)]
pub(crate) fn komma(s: &str) -> String {
    s.replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rechne(tasten: &str) -> String {
        let mut r = Rechner::default();
        for c in tasten.chars() {
            r.taste(c);
        }
        komma(&r.anzeige())
    }

    #[test]
    fn dezimalzeichen_beim_einfuegen() {
        let lies = |s: &str| zahl_lesen(s).map(als_eingabe).unwrap_or_default();
        for (text, soll) in [
            ("3.5", "3.5"), ("3,5", "3.5"), ("-12,25", "-12.25"), ("−4", "-4"), ("+7", "7"),
            ("1,234.56", "1234.56"), ("1.234,56", "1234.56"), ("1.234.567", "1234567"), ("1'234.5", "1234.5"),
            ("1\u{202F}234,5", "1234.5"), ("12 345,5 kg", "12345.5"), ("12.5 kg", "12.5"), ("  42\n", "42"), ("12 5", "12"),
            ("5,78704e-8", "0.0000000578704"), ("2e-12", "0.000000000002"), ("2e-20", "2e-20"), ("2e3", "2000"), ("3 em", "3"), (",5", "0.5"),
            ("", ""), ("kg", ""), ("-", ""), (".", ""), ("1.2,3,4", ""),
        ] {
            assert_eq!(lies(text), soll, "{text:?}");
        }
        let mut r = Rechner::default();
        "2*".chars().for_each(|c| r.taste(c));
        assert!(r.einfuegen("1.234,5") && !r.einfuegen("nichts"));
        r.taste('=');
        assert_eq!(komma(&r.anzeige()), "2469");
        assert!(r.einfuegen("0.5"));
        "5+1.5=".chars().for_each(|c| r.taste(c));
        assert_eq!(komma(&r.anzeige()), "2,05", "Punkt und Komma gelten beim Tippen");
        r.taste('C');
        assert!(r.einfuegen("2e-20"));
        assert_eq!((gekuerzt(1e24), gekuerzt(-2.39198e12), gekuerzt(2e-20)), ("1e24".into(), "-2.39198e12".into(), "2e-20".into()));
        r.taste('7');
        assert_eq!(r.anzeige(), "7", "an einen Exponenten hängt sich nichts an");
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
        assert_eq!((r.anzeige().as_str(), komma(&r.vorgang()).as_str()), ("42", "12 × 3,5 ="));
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
        assert!(["Error", "Fehler"].contains(&rechne("7/0=").as_str()));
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
