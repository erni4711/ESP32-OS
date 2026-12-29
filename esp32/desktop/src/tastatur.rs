//! Bildschirmtastatur (`@tastatur`) – Systemdienst (Auftrag 4).
//!
//! * Erscheint automatisch, sobald ein Textfeld (box_lib edit_box) den
//!   Fokus hat, und zusätzlich über den Tastaturknopf der Taskleiste.
//! * Deutsch-Schweizer Belegung (QWERTZ, ü ö ä, Umschalt è é à) oder
//!   US-Belegung (QWERTY), umschaltbar über die Taste „CH“/„US“ und
//!   gespeichert (Auftrag 12.1); Sonderzeichen-Ebene (@ # € [ ] { } \ | …).
//! * Fenster der obersten Ebene: nimmt dem Programm nie den Fokus; Tasten
//!   gehen an das aktive Fenster (Funktion 2). Zeichen ausserhalb cp866
//!   als Unicode-Taste (al = 3, ESP32-OS-Erweiterung, versteht box_lib).
//! * Liegt das Textfeld unten, sitzt die Tastatur oben.
//! * Z129: Sie nimmt die Finger selbst (`sys::finger_selbst`): Setzt der
//!   nächste auf, bevor der vorige weg ist, zählen beide. Halten wiederholt
//!   Löschen und Pfeile und zeigt bei Buchstaben Akzente zum Hinschieben;
//!   auf der Leertaste wischen bewegt die Schreibmarke, zweimal kurz
//!   Umschalt stellt fest, Umschalt halten gilt, solange er liegt.

use crate::shell::LEISTE_H;
use crate::ui::{self, Schrift, Zeichen};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use kern::sprache::t;
use kern::sys;

/// Tastaturlayout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Deutsch-Schweiz (QWERTZ).
    Ch,
    /// US (QWERTY).
    Us,
}

impl Layout {
    pub fn kuerzel(self) -> &'static str {
        match self {
            Layout::Ch => "ch",
            Layout::Us => "us",
        }
    }
    pub fn aus_kuerzel(k: &str) -> Option<Layout> {
        match k.trim().to_ascii_lowercase().as_str() {
            "ch" => Some(Layout::Ch),
            "us" => Some(Layout::Us),
            _ => None,
        }
    }
}

static LAYOUT: AtomicU8 = AtomicU8::new(0);

pub fn layout() -> Layout {
    if LAYOUT.load(Ordering::Relaxed) == 1 { Layout::Us } else { Layout::Ch }
}

/// Layout setzen (ohne Speichern; dafür [`crate::konfig::layout_setzen`]).
pub fn layout_setzen(l: Layout) {
    LAYOUT.store(u8::from(l == Layout::Us), Ordering::Relaxed);
}

const EINHEIT: i32 = 49;
/// Tastenhöhe: sichtbar 42 px ≈ 7,3 mm.
const TASTE_H: i32 = 46;
const ZEILEN: i32 = 5;
pub const HOEHE: i32 = ZEILEN * TASTE_H + 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Aktion {
    Zeichen(char),
    Rueck,
    Eingabe,
    Umschalt,
    Sonder,
    Links,
    Rechts,
    Leer,
    Weg,
    /// Layout CH ↔ US umschalten.
    Layout,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ebene {
    Normal,
    Gross,
    /// Satzanfang: grosse Buchstaben, Ziffern und Satzzeichen wie sonst
    Satz,
    Sonder,
}

/// Am Anfang eines Satzes von selbst gross (Einstellung).
pub static SATZ_GROSS: AtomicBool = AtomicBool::new(true);

/// Beginnt an der Schreibmarke ein Satz, dessen erster Buchstabe gross wird?
fn satz_beginnt() -> bool {
    SATZ_GROSS.load(Ordering::Relaxed) && !kern::thema::oldschool() && sys::textfeld_will_gross()
}

/// Beginnt nach `vor` ein Satz? (Nach „z. B. “ oder „24. “ nicht.)
pub fn satzanfang(vor: &[char]) -> bool {
    let Some(i) = vor.iter().rposition(|&c| c != ' ') else { return true };
    match vor[i] {
        '\n' => true,
        _ if i + 1 == vor.len() => false,
        '!' | '?' => true,
        '.' => i >= 2 && vor[i - 2..i].iter().all(|c| c.is_alphabetic()),
        _ => false,
    }
}

/// Zeile: (Beschriftungen ohne Sonderknöpfe) je Ebene.
const NORMAL: [&str; 4] = ["1234567890'^", "qwertzuiopü¨", "asdfghjklöä$", "<yxcvbnm,.-"];
/// (è, é und à der Schweizer Tastatur liegen unter langem Druck auf Ü, Ö, Ä)
const GROSS: [&str; 4] = ["+\"*ç%&/()=?`", "QWERTZUIOPÜ!", "ASDFGHJKLÖÄ£", ">YXCVBNM;:_"];
/// Im Stil „KolibriOS“ zeigt langer Druck nichts: Belegung wie früher.
const GROSS_ALT: [&str; 4] = ["+\"*ç%&/()=?`", "QWERTZUIOPè!", "ASDFGHJKLéà£", ">YXCVBNM;:_"];
const NORMAL_US: [&str; 4] = ["1234567890-=", "qwertyuiop[]", "asdfghjkl;'\\", "`zxcvbnm,./"];
const GROSS_US: [&str; 4] = ["!@#$%^&*()_+", "QWERTYUIOP{}", "ASDFGHJKL:\"|", "~ZXCVBNM<>?"];
const SONDER: [&str; 4] = ["¦@#°§¬|¢´~{}", "[]€\\<>=+*/«»", "&%!?;:\"'`^-_", "¾·µ²³½¼¿¡ß"];

/// Tasten einer Ebene: (Aktion, Beschriftung, Breite in Einheiten).
fn tasten(e: Ebene) -> Vec<Vec<(Aktion, String, i32)>> {
    let us = layout() == Layout::Us;
    let z = match e {
        Ebene::Normal | Ebene::Satz if us => NORMAL_US,
        Ebene::Gross if us => GROSS_US,
        Ebene::Normal | Ebene::Satz => NORMAL,
        Ebene::Gross if kern::thema::oldschool() => GROSS_ALT,
        Ebene::Gross => GROSS,
        Ebene::Sonder => SONDER,
    };
    let gross = |c: char| if e == Ebene::Satz { c.to_uppercase().next().unwrap_or(c) } else { c };
    let zeichen = |s: &str| s.chars().map(gross).map(|c| (Aktion::Zeichen(c), c.to_string(), 1)).collect::<Vec<_>>();
    let mut r0 = zeichen(z[0]);
    r0.push((Aktion::Rueck, t("Back", "Rück").into(), 1));
    let mut r1 = zeichen(z[1]);
    r1.push((Aktion::Eingabe, "Enter".into(), 1));
    let r2 = zeichen(z[2]);
    let mut r3 = vec![(Aktion::Umschalt, "Shift".into(), 1)];
    r3.extend(zeichen(z[3]));
    r3.push((Aktion::Umschalt, "Shift".into(), 1));
    let sonder = if e == Ebene::Sonder { "abc" } else { "123" };
    let r4 = vec![
        (Aktion::Sonder, sonder.into(), 2),
        (Aktion::Layout, if us { "US" } else { "CH" }.into(), 1),
        (Aktion::Links, "<-".into(), 1),
        (Aktion::Leer, String::new(), 5),
        (Aktion::Rechts, "->".into(), 1),
        (Aktion::Weg, t("Hide", "Weg").into(), 2),
    ];
    vec![r0, r1, r2, r3, r4]
}

/// Zeichen an das aktive Fenster schicken (Funktion-2-Format).
pub fn senden(c: char) {
    let k = kern::schrift::uni_zu_cp866(c);
    let code = if c.is_ascii() || (k != b'?' && c != '?') { u32::from(k) << 8 } else { (c as u32 & 0xFFFF) << 16 | 3 };
    sys::eingabe::taste(code);
}

/// Aussehen einer Taste: Buchstabe, Funktionstaste, eingeschaltet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Farbe {
    Hell,
    Dunkel,
    An,
}

/// Eine gezeichnete Taste (Fensterkoordinaten).
struct Taste {
    x: i32,
    y: i32,
    /// Breite der Zelle (Knopf 2 px schmaler)
    b: i32,
    id: u32,
    a: Aktion,
    text: String,
    farbe: Farbe,
    /// Umschalt ist festgestellt
    fest: bool,
}

impl Taste {
    /// Knopffläche (Funktion 8 zeichnet Breite/Höhe + 1).
    fn flaeche(&self) -> (i32, i32) {
        (self.b - 2, TASTE_H - 3)
    }

    fn enthaelt(&self, x: i32, y: i32) -> bool {
        let (w, h) = self.flaeche();
        (self.x..self.x + w).contains(&x) && (self.y..self.y + h).contains(&y)
    }
}

/// Zeichen statt Wort auf den Funktionstasten.
fn zeichen_von(a: Aktion) -> Option<Zeichen> {
    Some(match a {
        Aktion::Rueck => Zeichen::Loeschen,
        Aktion::Eingabe => Zeichen::Eingabe,
        Aktion::Umschalt => Zeichen::Umschalt,
        Aktion::Links => Zeichen::Zurueck,
        Aktion::Rechts => Zeichen::Vor,
        Aktion::Weg => Zeichen::Runter,
        _ => return None,
    })
}

/// Grund der Tastatur.
fn grund(l: ui::Lage) {
    if kern::thema::oldschool() { crate::alt::rechteck(l, crate::alt::TASTATUR_GRUND) } else { ui::grund(l) }
}

/// Eine Taste zeichnen, gedrückt in der Akzentfarbe. Markiert nur die Fläche
/// dieser Taste. `frisch`: Der Grund darunter ist schon gemalt.
fn taste_zeichnen(t: &Taste, gedrueckt: bool, frisch: bool) {
    let (w, h) = t.flaeche();
    if kern::thema::oldschool() {
        // früher hob sich nur „Shift“ ab
        let farbe = if t.a == Aktion::Sonder { Farbe::Dunkel } else { t.farbe };
        return crate::alt::taste_zeichnen(t.id, (t.x, t.y, w, h), &t.text, farbe as usize, gedrueckt);
    }
    let f = ui::farben();
    // Der Schatten bleibt im Feld der Taste: daneben wischt ihn niemand weg,
    // und mit jedem Umschalten würde er dort dunkler.
    sys::malbereich(Some((t.x, t.y, t.b, TASTE_H)));
    if !frisch {
        ui::grund((t.x, t.y, t.b, TASTE_H));
    }
    let l = (t.x + 1, t.y + 1, w - 1, h - 1);
    sys::malen(|z| {
        let an = gedrueckt || t.farbe == Farbe::An;
        if an {
            ui::z_schleier(z, l, 10, (kern::thema::akzent(), 256));
        } else if t.farbe == Farbe::Hell {
            ui::z_perle(z, l, 10, if f.dunkel { f.perle } else { (0xFFFFFF, 200) });
        } else {
            ui::z_schleier(z, l, 10, (f.fuellung.0, f.fuellung.1 * 3 / 2));
        }
        let farbe = if an { 0xFFFFFF } else { f.text };
        let (cx, cy) = (l.0 + l.2 / 2, l.1 + l.3 / 2);
        match zeichen_von(t.a) {
            Some(s) => {
                ui::z_zeichen(z, cx, cy, 20, s, farbe);
                if t.fest {
                    ui::z_schleier(z, (cx - 7, l.1 + l.3 - 8, 14, 2), 1, (farbe, 256));
                }
            }
            // Buchstaben gross genug, um sie im Augenwinkel zu treffen
            None => {
                let stil = if t.farbe == Farbe::Hell { Schrift::Titel } else { Schrift::TextFett };
                ui::z_mitte(z, l.0, cy, l.2, stil, &t.text, farbe);
            }
        }
    });
    sys::malbereich(None);
    // gleicher Knopf neu (der Kern ersetzt ihn in einem Schritt)
    ui::ziel(t.id, (t.x, t.y, w, h));
}

/// Lage aller Tasten einer Ebene (Fensterkoordinaten), ohne zu zeichnen.
fn lage_berechnen(e: Ebene, fest: bool, w: i32) -> Vec<Taste> {
    let mut lage = Vec::new();
    for (zi, zeile) in tasten(e).iter().enumerate() {
        let breite: i32 = zeile.iter().map(|t| t.2).sum::<i32>() * EINHEIT;
        let mut x = (w - breite) / 2;
        let y = 2 + zi as i32 * TASTE_H;
        for (i, (a, text, b)) in zeile.iter().enumerate() {
            let bw = b * EINHEIT;
            let farbe = match a {
                Aktion::Zeichen(_) | Aktion::Leer => Farbe::Hell,
                Aktion::Umschalt if matches!(e, Ebene::Gross | Ebene::Satz) => Farbe::An,
                Aktion::Sonder if e == Ebene::Sonder => Farbe::An,
                _ => Farbe::Dunkel,
            };
            let fest = fest && *a == Aktion::Umschalt;
            let text = if fest { text.to_uppercase() } else { text.clone() };
            lage.push(Taste { x, y, b: bw, id: 10 + (zi * 20 + i) as u32, a: *a, text, farbe, fest });
            x += bw;
        }
    }
    lage
}

/// Ganze Tastatur neu (Fenster neu gezeichnet: Ereignis 1 oder erstes Mal).
fn zeichnen(e: Ebene, fest: bool, w: i32) -> Vec<Taste> {
    let lage = lage_berechnen(e, fest, w);
    sys::neuzeichnen(1);
    grund((0, 0, w, HOEHE));
    // Lichtkante oben: die Tastatur liegt über dem Fenster
    let f = ui::farben();
    if !kern::thema::oldschool() {
        sys::malen(|z| z.haarschleier(0, 0, w, 1, 0xFFFFFF, if f.dunkel { 6 } else { 20 }));
    }
    for t in &lage {
        taste_zeichnen(t, false, true);
    }
    sys::neuzeichnen(2);
    lage
}

/// Ebene wechseln (Shift, 123, nach einem Grossbuchstaben, Layout), ohne die
/// Knöpfe zu löschen (Q2.1): Jede Taste wird an ihrer Stelle übermalt – der
/// Kern ersetzt einen Knopf mit gleicher Kennung und gleichem Rechteck in
/// einem Schritt. So bleibt die Tastatur während des Wechsels bedienbar
/// (vorher löschte „Neuzeichnen beginnen“ alle Knöpfe, ein Tippen in dieser
/// Zeit ging verloren) und ist nie halb leer zu sehen. Nur Reihen, deren
/// Tasten anders liegen (die untere Zeichenreihe von 123 hat eine Taste
/// weniger), verlieren ihre alten Knöpfe und werden mit dem Grund gefüllt,
/// bevor die neuen kommen.
fn umschalten(alt: &[Taste], e: Ebene, fest: bool, w: i32) -> Vec<Taste> {
    let lage = lage_berechnen(e, fest, w);
    // 12.3: Knöpfe bleiben, der Bildschirm zeigt den Wechsel erst ganz
    // (Board-Foto 29.11.: halb umgeschaltete Tastatur, eine Reihe leer)
    sys::neuzeichnen(3);
    let reihe = |l: &[Taste], y: i32| l.iter().filter(|t| t.y == y).map(|t| (t.id, t.x, t.b)).collect::<Vec<_>>();
    for zi in 0..ZEILEN {
        let y = 2 + zi * TASTE_H;
        let vorher = reihe(alt, y);
        if vorher != reihe(&lage, y) {
            for (id, _, _) in &vorher {
                sys::knopf(0, 0, 0x8000_0000 | id, 0);
            }
            grund((0, y, w, TASTE_H));
        }
    }
    for t in &lage {
        taste_zeichnen(t, false, false);
    }
    sys::neuzeichnen(2);
    lage
}

/// Taste unter der gedrückten Maustaste (Maus, Touchpad-Modus,
/// Fernbedienung). Finger kommen einzeln an ([`Griff`]).
fn taste_unter_maus(lage: &[Taste]) -> Option<usize> {
    if sys::maus(2) & 1 == 0 {
        return None;
    }
    let m = sys::maus(1);
    let (x, y) = ((m >> 16) as i16 as i32, (m & 0xFFFF) as i16 as i32);
    lage.iter().position(|t| t.enthaelt(x, y))
}

/// Taste an der Stelle eines Fingers: die nächste seiner Reihe, auch in den
/// Fugen und neben den Reihen; None ausserhalb der Tastatur.
fn taste_unter_finger(lage: &[Taste], x: i32, y: i32) -> Option<usize> {
    if !(-12..HOEHE + 12).contains(&y) {
        return None;
    }
    let reihe = 2 + ((y - 2).div_euclid(TASTE_H)).clamp(0, ZEILEN - 1) * TASTE_H;
    let neben = |t: &Taste| (t.x - x).max(x - (t.x + t.b - 1)).max(0);
    (0..lage.len()).filter(|&i| lage[i].y == reihe).min_by_key(|&i| neben(&lage[i]))
}

// ------------------------------------------------------ Halten und Wischen

/// So lange liegt der Finger, bis eine Taste sich wiederholt oder Akzente
/// zeigt (1/100 s).
const HALTEN: u32 = 42;
/// Zweimal Umschalt so kurz nacheinander stellt fest (1/100 s).
const DOPPELT: u32 = 40;
/// Weg auf der Leertaste, ab dem sie die Schreibmarke bewegt, und je Zeichen.
const LAEUFER_AB: i32 = 14;
const LAEUFER_JE: i32 = 9;
/// Breite eines Feldes in der Blase mit den Akzenten.
const FELD_B: i32 = 44;

/// Was langes Drücken auf `c` anbietet; das erste gilt ohne Schieben. (Nur
/// Zeichen, die auch die grossen Schriften haben.)
fn varianten(c: char) -> Vec<char> {
    let klein = match c.to_lowercase().next().unwrap_or(c) {
        'a' => "äàâáæãå",
        'e' => "éèêë€",
        'i' => "îïíì",
        'o' => "öôòóœõø",
        'u' => "üùûú",
        'ü' => "è",
        'ö' => "é",
        'ä' => "à",
        'c' => "ç",
        'n' => "ñ",
        's' => "ßš",
        'y' => "ÿý",
        'z' => "ž",
        '.' => "?!:…",
        ',' => ";'\"",
        '-' => "–—_",
        '$' => "€£¥",
        _ => "",
    };
    // „ß“ hat keinen einzelnen Grossbuchstaben
    let gross = |v: char| v.to_uppercase().next().filter(|_| v.to_uppercase().count() == 1);
    klein.chars().filter_map(|v| if c.is_uppercase() { gross(v) } else { Some(v) }).collect()
}

/// Offene Blase mit Akzenten über einer Taste.
#[derive(Clone, PartialEq, Debug)]
struct Blase {
    zeichen: Vec<char>,
    /// Mitte des ersten Feldes und Oberkante; die anderen folgen nach rechts
    /// (1) oder links (−1)
    x: i32,
    y: i32,
    nach: i32,
    wahl: Option<usize>,
}

impl Blase {
    fn neu(t: &Taste, w: i32) -> Option<Blase> {
        let Aktion::Zeichen(c) = t.a else { return None };
        let zeichen = varianten(c);
        // über der obersten Reihe ist kein Platz
        if zeichen.is_empty() || t.y < TASTE_H {
            return None;
        }
        let x = (t.x + t.b / 2).clamp(FELD_B / 2 + 4, w - FELD_B / 2 - 4);
        let nach = if x + zeichen.len() as i32 * FELD_B - FELD_B / 2 + 4 <= w { 1 } else { -1 };
        Some(Blase { zeichen, x, y: t.y - TASTE_H, nach, wahl: Some(0) })
    }
    fn mitte(&self, i: usize) -> i32 {
        self.x + self.nach * i as i32 * FELD_B
    }
    /// Feld für einen Finger bei (x, y); weit darunter keines (Abbrechen).
    fn feld(&self, x: i32, y: i32) -> Option<usize> {
        let i = ((x - self.x) * self.nach + FELD_B / 2).div_euclid(FELD_B);
        (y < self.y + 3 * TASTE_H + 10).then_some(i.clamp(0, self.zeichen.len() as i32 - 1) as usize)
    }
    fn malen(&self) {
        let f = ui::farben();
        let n = self.zeichen.len() as i32;
        let links = self.mitte(0).min(self.mitte(n as usize - 1)) - FELD_B / 2;
        sys::malen(|z| {
            let rand = kern::thema::misch(f.flaeche, f.text, 40);
            z.rund_rand(links - 3, self.y, n * FELD_B + 6, TASTE_H, kern::grafik::Ecken::rund(13), f.flaeche, rand);
            for (i, c) in self.zeichen.iter().enumerate() {
                let (x, an) = (self.mitte(i) - FELD_B / 2, self.wahl == Some(i));
                if an {
                    ui::z_schleier(z, (x + 1, self.y + 4, FELD_B - 2, TASTE_H - 8), 10, (kern::thema::akzent(), 256));
                }
                ui::z_mitte(z, x, self.y + TASTE_H / 2, FELD_B, Schrift::Titel, &c.to_string(), if an { 0xFFFFFF } else { f.text });
            }
        });
    }
}

/// Mitte des Felds mit `v` nach langem Druck auf die Taste `c` (Tests),
/// relativ zur Tastatur.
pub fn variante_mitte(c: char, v: char, w: i32) -> Option<(i32, i32)> {
    let e = if c.is_uppercase() { Ebene::Gross } else { Ebene::Normal };
    let lage = lage_berechnen(e, false, w);
    let b = Blase::neu(lage.iter().find(|t| t.a == Aktion::Zeichen(c))?, w)?;
    Some((b.mitte(b.zeichen.iter().position(|&z| z == v)?), b.y + TASTE_H / 2))
}

/// Was ein aufliegender Finger gerade tut.
#[derive(Clone, PartialEq, Debug)]
enum Tut {
    /// Die Taste zählt beim Loslassen
    Druecken,
    /// Löschen und Pfeile von selbst weiter: wie oft schon, nächstes Mal
    Wiederholen(u32, u32),
    /// Schreibmarke schieben: Weg, der noch kein Zeichen ergab
    Laeufer(i32),
    Waehlen(Blase),
    /// Umschalt liegt, während andere Finger tippen (haben sie schon?)
    Umschalt(bool),
    /// Hat schon gezählt
    Fertig,
}

/// Ein aufliegender Finger.
#[derive(Clone, Debug)]
struct Griff {
    taste: Option<usize>,
    ab: u32,
    x: i32,
    y: i32,
    /// wo er aufgesetzt hat
    x0: i32,
    tut: Tut,
}

/// Zustand der sichtbaren Tastatur.
struct Stand {
    w: i32,
    ebene: Ebene,
    /// Umschalt festgestellt
    fest: bool,
    lage: Vec<Taste>,
    /// gedrückt gezeichnete Tasten (Index in `lage`)
    gezeigt: Vec<usize>,
    griffe: [Option<Griff>; 2],
    /// Letzter Tipp auf Umschalt, solange keine andere Taste folgte
    umschalt_um: Option<u32>,
}

impl Stand {
    /// Alles neu zeichnen (Fenster neu, verschoben).
    fn neu(&mut self) {
        self.lage = zeichnen(self.ebene, self.fest, self.w);
        self.gezeigt.clear();
        for g in self.griffe.iter().flatten() {
            if let Tut::Waehlen(b) = &g.tut {
                b.malen();
            }
        }
    }

    fn ebene_setzen(&mut self, e: Ebene, fest: bool) {
        (self.ebene, self.fest) = (e, fest);
        self.lage = umschalten(&self.lage, e, fest, self.w);
        self.gezeigt.clear();
        for g in self.griffe.iter_mut().flatten() {
            g.taste = taste_unter_finger(&self.lage, g.x, g.y);
        }
    }

    /// Zeichen tippen; ein einzelner Grossbuchstabe schaltet zurück.
    fn zeichen(&mut self, c: char) {
        senden(c);
        let mut liegt = false;
        for g in self.griffe.iter_mut().flatten() {
            if let Tut::Umschalt(benutzt) = &mut g.tut {
                (liegt, *benutzt) = (true, true);
            }
        }
        if self.ebene == Ebene::Satz || self.ebene == Ebene::Gross && !self.fest && !liegt {
            self.ebene_setzen(Ebene::Normal, false);
        }
    }

    /// Eine Taste zählt.
    fn tippen(&mut self, a: Aktion) {
        let vorher = self.umschalt_um.take();
        match a {
            Aktion::Zeichen(c) => self.zeichen(c),
            Aktion::Leer => senden(' '),
            Aktion::Rueck | Aktion::Links | Aktion::Rechts => pfeil(a),
            Aktion::Eingabe => sys::eingabe::taste(13 << 8),
            Aktion::Umschalt => {
                let jetzt = sys::zeitzaehler();
                let doppelt = self.ebene == Ebene::Gross && !self.fest && vorher.is_some_and(|t| jetzt.wrapping_sub(t) < DOPPELT);
                self.umschalt_um = Some(jetzt);
                self.ebene_setzen(if matches!(self.ebene, Ebene::Gross | Ebene::Satz) && !doppelt { Ebene::Normal } else { Ebene::Gross }, doppelt);
            }
            Aktion::Sonder => {
                let buchstaben = if satz_beginnt() { Ebene::Satz } else { Ebene::Normal };
                self.ebene_setzen(if self.ebene == Ebene::Sonder { buchstaben } else { Ebene::Sonder }, false);
            }
            Aktion::Weg => sys::tastatur_umschalten(),
            Aktion::Layout => {
                let neu = if layout() == Layout::Ch { Layout::Us } else { Layout::Ch };
                if !crate::konfig::layout_setzen(neu) {
                    sys::debug_text("Tastatur: Layout nicht gespeichert\n");
                }
                self.ebene_setzen(self.ebene, self.fest);
            }
        }
    }

    /// Der Finger `nr` hat ausgewählt: seine Taste zählt.
    fn abschliessen(&mut self, nr: usize) {
        let Some(g) = &mut self.griffe[nr] else { return };
        let tut = core::mem::replace(&mut g.tut, Tut::Fertig);
        let a = g.taste.and_then(|i| self.lage.get(i)).map(|t| t.a);
        match (tut, a) {
            // (Wiederholen 0: gerade lang genug, aber noch nichts gelöscht)
            (Tut::Druecken | Tut::Wiederholen(0, _), Some(a)) => self.tippen(a),
            (Tut::Waehlen(b), _) => {
                self.blase_weg(&b);
                if let Some(c) = b.wahl.and_then(|i| b.zeichen.get(i)) {
                    self.zeichen(*c);
                }
            }
            (Tut::Umschalt(true), _) if !self.fest => self.ebene_setzen(Ebene::Normal, false),
            _ => {}
        }
    }

    /// Reihe unter der Blase wieder zeichnen.
    fn blase_weg(&mut self, b: &Blase) {
        sys::neuzeichnen(3);
        grund((0, b.y, self.w, TASTE_H));
        for t in self.lage.iter().filter(|t| t.y == b.y) {
            taste_zeichnen(t, false, false);
        }
        let lage = &self.lage;
        self.gezeigt.retain(|&i| lage.get(i).is_some_and(|t| t.y != b.y));
        sys::neuzeichnen(2);
    }

    fn finger(&mut self, e: kern::fenster::Finger) {
        use kern::fenster::FingerArt::*;
        let nr = e.nr.min(1);
        match e.was {
            Auf => {
                // der andere Finger liegt noch: seine Taste zählt jetzt, damit
                // die Reihenfolge stimmt; Umschalt gilt, solange er liegt
                let liegt = self.griffe[1 - nr].as_ref().filter(|g| g.tut == Tut::Druecken).and_then(|g| g.taste).map(|i| self.lage[i].a);
                if liegt == Some(Aktion::Umschalt) {
                    if self.ebene != Ebene::Gross {
                        self.ebene_setzen(Ebene::Gross, false);
                    }
                    if let Some(g) = &mut self.griffe[1 - nr] {
                        g.tut = Tut::Umschalt(false);
                    }
                } else if !matches!(self.griffe[1 - nr], Some(Griff { tut: Tut::Umschalt(_), .. })) {
                    self.abschliessen(1 - nr);
                }
                let taste = taste_unter_finger(&self.lage, e.x, e.y);
                if taste.is_some() {
                    crate::toene::taste();
                }
                self.griffe[nr] = Some(Griff { taste, ab: sys::zeitzaehler(), x: e.x, y: e.y, x0: e.x, tut: Tut::Druecken });
            }
            Bewegt => self.bewegt(nr, e.x, e.y),
            Zu => {
                self.abschliessen(nr);
                self.griffe[nr] = None;
            }
        }
    }

    fn bewegt(&mut self, nr: usize, x: i32, y: i32) {
        let Some(g) = &mut self.griffe[nr] else { return };
        let dx = x - g.x;
        (g.x, g.y) = (x, y);
        match &mut g.tut {
            Tut::Druecken => {
                let t = g.taste.and_then(|i| self.lage.get(i));
                if t.is_some_and(|t| t.a == Aktion::Leer) && (x - g.x0).abs() >= LAEUFER_AB {
                    // das erste Zeichen gleich
                    pfeil(if x > g.x0 { Aktion::Rechts } else { Aktion::Links });
                    g.tut = Tut::Laeufer(0);
                } else if !t.is_some_and(|t| (t.x - 6..t.x + t.b + 6).contains(&x) && (t.y - 6..t.y + TASTE_H + 6).contains(&y)) {
                    // erst deutlich daneben gilt die Taste dort
                    g.taste = taste_unter_finger(&self.lage, x, y);
                    g.ab = sys::zeitzaehler();
                }
            }
            Tut::Laeufer(rest) => {
                *rest += dx;
                while rest.abs() >= LAEUFER_JE {
                    pfeil(if *rest > 0 { Aktion::Rechts } else { Aktion::Links });
                    *rest -= rest.signum() * LAEUFER_JE;
                }
            }
            Tut::Waehlen(b) => {
                let wahl = b.feld(x, y);
                if core::mem::replace(&mut b.wahl, wahl) != wahl {
                    b.malen();
                }
            }
            _ => {}
        }
    }

    /// Was ein liegender Finger mit der Zeit auslöst.
    fn halten(&mut self) {
        let jetzt = sys::zeitzaehler();
        for g in self.griffe.iter_mut().flatten() {
            let Some(t) = g.taste.and_then(|i| self.lage.get(i)) else { continue };
            match g.tut {
                Tut::Druecken if jetzt.wrapping_sub(g.ab) >= HALTEN => match t.a {
                    Aktion::Rueck | Aktion::Links | Aktion::Rechts => {
                        self.umschalt_um = None;
                        g.tut = Tut::Wiederholen(0, jetzt);
                    }
                    Aktion::Zeichen(_) if !kern::thema::oldschool() => {
                        if let Some(b) = Blase::neu(t, self.w) {
                            b.malen();
                            g.tut = Tut::Waehlen(b);
                        }
                    }
                    _ => {}
                },
                // nur so schnell, wie das Programm nachkommt: sonst löschte es
                // nach dem Loslassen weiter
                Tut::Wiederholen(n, naechste) if jetzt.wrapping_sub(naechste) < 1 << 31 && sys::eingabe::tasten_geholt() => {
                    pfeil(t.a);
                    g.tut = Tut::Wiederholen(n + 1, jetzt + if n < 6 { 8 } else if n < 20 { 4 } else { 2 });
                }
                _ => {}
            }
        }
    }

    /// Tasten unter den Fingern in der Akzentfarbe, die anderen wieder normal.
    fn zeigen(&mut self) {
        let mut soll: Vec<usize> = self.griffe.iter().flatten().filter(|g| !matches!(g.tut, Tut::Fertig | Tut::Umschalt(_))).filter_map(|g| g.taste).collect();
        soll.extend(taste_unter_maus(&self.lage));
        for (i, an) in self.gezeigt.iter().filter(|i| !soll.contains(i)).map(|i| (*i, false)).chain(soll.iter().filter(|i| !self.gezeigt.contains(i)).map(|i| (*i, true))) {
            if let Some(t) = self.lage.get(i) {
                taste_zeichnen(t, an, false);
            }
        }
        self.gezeigt = soll;
    }
}

/// Löschen oder Schreibmarke bewegen.
fn pfeil(a: Aktion) {
    sys::eingabe::taste(match a {
        Aktion::Rueck => 8,
        Aktion::Links => 0xB0,
        _ => 0xB3,
    } << 8);
}

/// Ist die Suche offen und braucht den Platz über der Tastatur? (Im Stil
/// „KolibriOS“ ist sie niedriger, die Taskleiste bleibt frei.)
fn suche_laeuft() -> bool {
    if kern::thema::oldschool() {
        return false;
    }
    // (mit Fenster: Ihr Lesefaden kann es kurz überleben)
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == "@suche" && !p.endet).map(|p| p.pid).collect();
    !pids.is_empty() && sys::fenster_liste().iter().any(|f| pids.contains(&f.pid))
}

/// Oberkante der Tastatur auf einem `h` Punkte hohen Schirm, und wie viel
/// höher das Fenster mit dem Textfeld solange steht: Das Feld bleibt immer
/// ganz zu sehen. Die Tastatur steht über der Taskleiste, wenn das reicht,
/// sonst ganz unten (und verdeckt sie dann ganz, nicht halb). `feld`: das
/// Textfeld und die Unterkante seines Fensters, wie sie ohne Tastatur stehen;
/// `tief`: die Suche braucht den Platz darüber.
fn stelle(feld: Option<(kern::grafik::Clip, i32)>, tief: bool, h: i32) -> (i32, i32) {
    /// So viel vom Fenster bleibt unter dem Feld zu sehen.
    const LUFT: i32 = 8;
    let (y_unten, y_ganz) = (h - LEISTE_H - HOEHE, h - HOEHE);
    let Some((f, fenster)) = feld.filter(|_| !tief) else { return (if tief { y_ganz } else { y_unten }, 0) };
    if f.y1 <= y_unten {
        return (y_unten, 0);
    }
    if f.y1 <= y_ganz {
        return (y_ganz, 0);
    }
    if kern::thema::oldschool() && f.y0 >= HOEHE {
        return (0, 0);
    }
    // Nicht weiter als bis zur Unterkante des Fensters (die Schreibmarke einer
    // gerollten Seite kann darunter liegen), und ein hohes Feld zeigt seinen
    // Anfang. In Schritten von 4 Punkten: So bleibt das Bild im Raster von
    // jedem Display.
    let um = ((f.y1 + LUFT).min(fenster) - y_ganz).max(0);
    (y_ganz, ((um + 3) & !3).min(f.y0.max(0) & !3))
}

/// Dasselbe für das jetzige Textfeld.
fn stelle_jetzt() -> (i32, i32) {
    stelle(sys::textfeld_ungehoben(), suche_laeuft(), (sys::bildschirmgroesse() & 0xFFFF) as i32 + 1)
}

/// Oberkante der Tastatur für das jetzige Textfeld (Tests, Autopilot).
pub fn oben() -> i32 {
    stelle_jetzt().0
}

/// Wartet auf einen ruhigen Augenblick, um die Tastatur vorzuzeichnen: Beim
/// ersten Tipp in ein Textfeld steht sie dann sofort da. (Sie ganz zu zeichnen
/// dauert am Guition 0,18 s, am Waveshare 0,37 s.)
#[derive(Default)]
struct Ruhe {
    /// Berührungen bisher, und seit wann keine dazukam (1/100 s)
    seit: Option<(u32, u32)>,
}

impl Ruhe {
    /// So lange (1/100 s) rührt niemand den Bildschirm an.
    const ZEIT: u32 = 250;

    fn genug(&mut self) -> bool {
        use crate::sperre::{GESPERRT, SCHLAEFT, SCHONER};
        use core::sync::atomic::Ordering::Relaxed;
        let (tipps, jetzt) = (kern::fenster::BERUEHRT.load(Relaxed), sys::zeitzaehler());
        let seit = match self.seit {
            Some((n, seit)) if n == tipps && !kern::blaettern::in_bewegung() => seit,
            _ => {
                self.seit = Some((tipps, jetzt));
                jetzt
            }
        };
        jetzt.wrapping_sub(seit) > Self::ZEIT
            && crate::startmenue::VORZEICHNEN.load(Relaxed)
            && ![&GESPERRT, &SCHLAEFT, &SCHONER].iter().any(|a| a.load(Relaxed))
            // (nur mit reichlich Platz: Ihr Bild braucht am Waveshare 1 MB.
            // Am Stück muss nur das passen; braucht jemand mehr, weicht sie)
            && kern::bereichspool::stand().is_none_or(|s| s.0 >= 4 * 1024 * 1024 + kern::blaettern::vorn_braucht() && s.1 >= 2 * 1024 * 1024)
    }
}

/// Der Dienst: läuft ständig, Fenster nur bei Bedarf sichtbar.
pub fn dienst() {
    let g = sys::bildschirmgroesse();
    let (w, h) = ((g >> 16) as i32 + 1, (g & 0xFFFF) as i32 + 1);
    let y_unten = h - LEISTE_H - HOEHE;
    sys::tastatur_hoehe_setzen(HOEHE as u32);
    let eigen = kern::eigene_tid().unwrap_or(0);
    let mut s = Stand { w, ebene: Ebene::Normal, fest: false, lage: Vec::new(), gezeigt: Vec::new(), griffe: [None, None], umschalt_um: None };
    let mut sichtbar = false;
    let mut erstellt = false;
    let mut oben = false;
    let mut lage_y = y_unten;
    let mut ruhe = Ruhe::default();
    let mut satz = false;
    // Redraw erst nach dem ersten Fenster (sonst bleibt Ereignis 1 stehen und
    // die Schleife dreht leer)
    sys::maske(0x04);
    sys::finger_selbst();
    sys::fenster_entbehrlich();
    loop {
        let liegt = s.griffe.iter().any(Option::is_some);
        let e = sys::warte_ereignis_max(if liegt { 2 } else { 5 });
        if erstellt && !sys::hat_fenster() {
            // Jemand brauchte seinen Platz
            (erstellt, sichtbar) = (false, false);
            s.griffe = [None, None];
            ruhe = Ruhe::default();
            sys::maske(0x04);
        }
        // (schliesst die Übersicht ein Fenster, ist das dahinter schon vorn; auf
        // die Karten gehört sie trotzdem nicht)
        let soll = sys::tastatur_soll().0 && !crate::leiste::offen("@uebersicht");
        let (y, um) = if soll { stelle_jetzt() } else { (lage_y, 0) };
        // vor der Tastatur: sonst läge sie einen Augenblick auf dem Feld
        sys::textfeld_heben(um);
        let neu_oben = y != y_unten;
        // Nur wenn sich etwas ändert: Wer Umschalt antippt, behält seine Wahl
        let gross = soll && satz_beginnt();
        if core::mem::replace(&mut satz, gross) != gross && s.ebene == if gross { Ebene::Normal } else { Ebene::Satz } {
            let neu = if gross { Ebene::Satz } else { Ebene::Normal };
            if erstellt {
                s.ebene_setzen(neu, false);
            } else {
                s.ebene = neu;
            }
        }
        // Zuerst an die neue Stelle, dann zeigen
        let versetzt = erstellt && (sichtbar || soll) && (neu_oben != oben || lage_y != y);
        if versetzt {
            sys::fenster_bewegen(0, y, -1, -1);
            oben = neu_oben;
            lage_y = y;
        }
        if !erstellt && (soll || ruhe.genug()) {
            sys::fensterebene(2, u32::MAX, 1);
            if !soll {
                sys::fenster_vorab();
            }
            sys::fenster((w - 1) as u32, (y as u32) << 16 | (HOEHE - 1) as u32, 0x01_000000, 0, None);
            s.neu();
            erstellt = true;
            sys::maske(0x25);
            sichtbar = soll;
            oben = neu_oben;
            lage_y = y;
        } else if erstellt && soll != sichtbar {
            let slot = sys::system(21, eigen);
            sys::minimieren(if soll { 2 } else { 0 }, slot);
            sichtbar = soll;
            crate::shell::dahinter_anders();
            // Zahlen und festgestellte Grossbuchstaben gelten nur für dieses Feld
            if !soll || s.griffe.iter().any(Option::is_some) {
                s.griffe = [None, None];
                s.ebene_setzen(if soll { s.ebene } else { Ebene::Normal }, false);
            }
        }
        if versetzt {
            // das Glas zeigt jetzt eine andere Stelle des Hintergrunds
            s.neu();
        }
        while let Some(f) = sys::finger_holen() {
            if erstellt && sichtbar {
                s.finger(f);
            }
        }
        if erstellt && sichtbar {
            s.halten();
            s.zeigen();
        }
        match e {
            1 if erstellt => {
                sys::fenster((w - 1) as u32, (y as u32) << 16 | (HOEHE - 1) as u32, 0x01_000000, 0, None);
                s.neu();
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if let Some(a) = s.lage.iter().find(|l| l.id == id).map(|l| l.a) {
                    s.tippen(a);
                }
            }
            _ => {}
        }
    }
}

/// Lage der Taste für Zeichen `c` (Bildschirm, Mitte) – für Tests und
/// Autopilot: (Ebene-Wechsel nötig?, x, y relativ zur Tastatur).
pub fn tastenmitte(c: char, w: i32) -> Option<(&'static str, i32, i32)> {
    for (name, e) in [("normal", Ebene::Normal), ("gross", Ebene::Gross), ("sonder", Ebene::Sonder)] {
        for (zi, zeile) in tasten(e).iter().enumerate() {
            let breite: i32 = zeile.iter().map(|t| t.2).sum::<i32>() * EINHEIT;
            let mut x = (w - breite) / 2;
            for (a, _, b) in zeile {
                if *a == Aktion::Zeichen(c) || (c == ' ' && *a == Aktion::Leer) {
                    return Some((name, x + b * EINHEIT / 2, 2 + zi as i32 * TASTE_H + TASTE_H / 2));
                }
                x += b * EINHEIT;
            }
        }
    }
    None
}

/// Mitte einer Sondertaste („shift“, „123“, „layout“, „enter“, „rueck“)
/// relativ zur Tastatur.
pub fn sondertaste(name: &str, w: i32) -> (i32, i32) {
    let e = Ebene::Normal;
    let (zi, i) = match name {
        "shift" => (3, 0),
        "layout" => (4, 1),
        "enter" => (1, usize::MAX),
        "rueck" => (0, usize::MAX),
        "weg" => (4, usize::MAX),
        _ => (4, 0),
    };
    let zeile = &tasten(e)[zi];
    // usize::MAX: letzte Taste der Reihe
    let i = i.min(zeile.len() - 1);
    let breite: i32 = zeile.iter().map(|t| t.2).sum::<i32>() * EINHEIT;
    let x = (w - breite) / 2 + zeile[..i].iter().map(|t| t.2).sum::<i32>() * EINHEIT + zeile[i].2 * EINHEIT / 2;
    (x, 2 + zi as i32 * TASTE_H + TASTE_H / 2)
}

#[cfg(test)]
mod tests {
    use super::{HOEHE, LEISTE_H, satzanfang, stelle};
    use kern::grafik::Clip;

    #[test]
    fn satz_beginnt() {
        let s = |t: &str| satzanfang(&t.chars().collect::<Vec<_>>());
        for t in ["", "  ", "Hallo. ", "Wirklich?  ", "Ja! ", "Liste\n", "Liste\n  "] {
            assert!(s(t), "{t:?}");
        }
        for t in ["H", "Hallo", "Hallo ", "Hallo.", "z. B. ", "am 24. ", "3.", "a, "] {
            assert!(!s(t), "{t:?}");
        }
    }

    /// Auf beiden Displayhöhen: Das Feld steht nach dem Heben ganz über der
    /// Tastatur und auf dem Schirm, und gehoben wird nur, wenn es sein muss.
    #[test]
    fn feld_nie_verdeckt() {
        for h in [360, 384] {
            for y0 in 0..h - LEISTE_H - 22 {
                let feld = Clip { x0: 0, y0, x1: 100, y1: y0 + 22 };
                let (oben, um) = stelle(Some((feld, h - LEISTE_H)), false, h);
                assert!(feld.y1 - um <= oben && y0 - um >= 0, "{h}: Feld bei {y0}, Tastatur {oben}, gehoben {um}");
                assert!(um % 4 == 0 && (um == 0) == (feld.y1 <= h - HOEHE), "{h}: Feld bei {y0}, gehoben {um}");
                // das gehobene Fenster reicht bis zur Tastatur
                assert!(h - LEISTE_H - um + 4 >= oben, "{h}: Lücke unter dem Fenster bei {y0}");
            }
            // ein Feld, höher als der Platz: sein Anfang bleibt zu sehen
            let hoch = Clip { x0: 0, y0: 60, x1: 100, y1: 300 };
            assert_eq!(stelle(Some((hoch, 312)), false, h).1, 60);
            assert_eq!(stelle(None, false, h), (h - LEISTE_H - HOEHE, 0));
            assert_eq!(stelle(None, true, h), (h - HOEHE, 0));
        }
    }
}
