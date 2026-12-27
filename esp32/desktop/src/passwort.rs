//! Passwörter (Programm „passwordgen“): Beim Öffnen steht schon eines da,
//! gross und zum Abtippen eingefärbt (Ziffern und Sonderzeichen in eigener
//! Farbe). Darunter die Länge als Regler, vier Schalter für die Zeichenarten,
//! unten „Neu erzeugen“ und „Kopieren“.
//!
//! Im Stil „KolibriOS“ läuft stattdessen das KolibriOS-Programm PasswordGen
//! (`kolibri/c/passwordgen.c`), wie es immer war.

use crate::ui::{self, Art, Lage, Schrift, Zeichen, Zug, Zugbild};
use kern::sprache::t;
use kern::{glatt, sys};

const FY: i32 = 4;
const FH: i32 = 306;
/// Ränder des Inhalts
const X: i32 = 10;
const W: i32 = 590;

pub const K_NEU: u32 = 10;
pub const K_KOPIEREN: u32 = 20;
/// Zeichenarten (vier)
pub const K_ART: u32 = 30;

pub const MIN: usize = 6;
pub const MAX: usize = 40;
const VORGABE: usize = 16;
/// So lange (Hundertstel) steht „Kopiert“ im Knopf.
const KOPIERT: u32 = 200;

/// Zeichenarten: Name und Zeichen. Ohne l, I, O, 0 und 1: Vom Bildschirm
/// abgetippt sind sie nicht zu unterscheiden.
pub const ARTEN: [(&str, &str); 4] = [
    ("a–z", "abcdefghijkmnopqrstuvwxyz"),
    ("A–Z", "ABCDEFGHJKLMNPQRSTUVWXYZ"),
    ("0–9", "23456789"),
    ("!@#", "!@#$%^&*_-+=?"),
];

/// Passwort und Ergebnis oben
fn ergebnis_lage() -> Lage {
    (X, 8, W, 80 + crate::hoeher(12))
}

/// Zeile mit der Länge
fn laenge_lage() -> Lage {
    let (_, y, _, h) = ergebnis_lage();
    (X, y + h + 6, W, 44)
}

/// Regler darin (zugleich seine Zeichenfläche)
pub fn regler_lage() -> Lage {
    let (x, y, w, h) = laenge_lage();
    (x + 92, y, w - 92 - 48, h)
}

/// Schalter der Zeichenart `i`
fn art_lage(i: usize) -> Lage {
    let b = (W - 3 * 10) / 4;
    (X + i as i32 * (b + 10), 144 + crate::hoeher(16), b, 44)
}

fn knopf_lage(i: i32) -> Lage {
    let b = (W - 10) / 2;
    (X + i * (b + 10), 196 + crate::hoeher(20), b, 44)
}

fn zufall(n: usize) -> usize {
    kern::zufall::unter(n as u32) as usize
}

/// Passwort mit `laenge` Zeichen; jede gewählte Art kommt vor.
pub fn erzeugen(laenge: usize, arten: [bool; 4]) -> String {
    let gewaehlt: Vec<&str> = ARTEN.iter().zip(arten).filter(|a| a.1).map(|a| a.0.1).collect();
    let alle: Vec<char> = gewaehlt.iter().flat_map(|a| a.chars()).collect();
    if alle.is_empty() {
        return String::new();
    }
    // neu würfeln statt einsetzen: So bleibt jedes erlaubte Passwort gleich
    // wahrscheinlich
    loop {
        let p: String = (0..laenge).map(|_| alle[zufall(alle.len())]).collect();
        if laenge < gewaehlt.len() || gewaehlt.iter().all(|a| p.contains(|c| a.contains(c))) {
            return p;
        }
    }
}

/// Wie stark: Bit an Zufall, in Worten.
fn staerke(laenge: usize, arten: [bool; 4]) -> &'static str {
    let n: usize = ARTEN.iter().zip(arten).filter(|a| a.1).map(|a| a.0.1.len()).sum();
    match (laenge as f32 * (n.max(1) as f32).log2()) as u32 {
        0..45 => t("weak", "schwach"),
        45..65 => t("good", "gut"),
        65..90 => t("strong", "stark"),
        _ => t("very strong", "sehr stark"),
    }
}

struct Zustand {
    laenge: usize,
    arten: [bool; 4],
    passwort: String,
    zug: Zug,
    /// Stellung des Reglers unter dem Finger (0–1000); sonst die der Länge
    stelle: Option<i32>,
    /// wann kopiert, solange es im Knopf steht
    kopiert: Option<u32>,
}

impl Zustand {
    fn neu(&mut self) {
        self.passwort = erzeugen(self.laenge, self.arten);
        self.kopiert = None;
    }
}

/// Stücke gleicher Art: Buchstaben, Ziffern (1), Sonderzeichen (2).
fn stuecke(p: &str) -> Vec<(u8, &str)> {
    let art = |c: char| if c.is_ascii_digit() { 1 } else { 2 * u8::from(!c.is_ascii_alphabetic()) };
    let mut v: Vec<(u8, &str)> = Vec::new();
    let mut ab = 0;
    for (i, c) in p.char_indices() {
        let ende = i + c.len_utf8();
        match v.last_mut() {
            Some(l) if l.0 == art(c) => l.1 = &p[ab..ende],
            _ => {
                ab = i;
                v.push((art(c), &p[ab..ende]));
            }
        }
    }
    v
}

fn ergebnis_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let l @ (x, y, w, h) = ergebnis_lage();
    ui::karte(l);
    let teile = stuecke(&z.passwort);
    // so gross, wie es in eine Zeile passt
    let breite = |s: Schrift| teile.iter().map(|t| glatt::breite(s, t.1)).sum::<i32>();
    let stil = [Schrift::Riesig, Schrift::Gross, Schrift::Titel].into_iter().find(|&s| breite(s) <= w - 32).unwrap_or(Schrift::Text);
    let unten = format!("{} {} · {}", z.laenge, t("characters", "Zeichen"), staerke(z.laenge, z.arten));
    sys::malen(|m| {
        let mut px = x + (w - breite(stil)) / 2;
        for (art, s) in &teile {
            let farbe = [f.text, kern::thema::akzent_text(), f.orange][usize::from(*art)];
            px += ui::z_text(m, px, y + h / 2 - 10, w, stil, s, farbe);
        }
        ui::z_mitte(m, x, y + h - 17, w, Schrift::Klein, &unten, f.text2);
    });
}

/// Stellung des Reglers bei `laenge` Zeichen (0–1000).
fn stellung(laenge: usize) -> i32 {
    ((laenge - MIN) * 1000 / (MAX - MIN)) as i32
}

fn laenge_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let (x, y, w, h) = laenge_lage();
    let (rx, _, rw, _) = regler_lage();
    let cy = y + h / 2;
    sys::malen(|m| {
        ui::z_text(m, x + 4, cy, 84, Schrift::Text, t("Length", "Länge"), f.text);
        ui::z_regler(m, f, rx, cy, rw, z.stelle.unwrap_or_else(|| stellung(z.laenge)));
        ui::z_rechts(m, x + w - 4, cy, 40, Schrift::Titel, &z.laenge.to_string(), f.text);
    });
}

/// Schalter der Art `i`; `an` von 0 (aus) bis 1000 (an).
fn art_zeichnen(i: usize, an: i32) {
    let l @ (x, y, w, h) = art_lage(i);
    ui::karte(l);
    ui::schalter_zeile_in(K_ART + i as u32, (x + 14, y, w - 24, h), ARTEN[i].0, an, false, ui::UEBERALL);
    // (unter dem Finger leuchtet die ganze Karte)
    ui::ziel(K_ART + i as u32, l);
}

fn arten_zeichnen(z: &Zustand) {
    for (i, an) in z.arten.into_iter().enumerate() {
        art_zeichnen(i, i32::from(an) * 1000);
    }
}

fn knoepfe_zeichnen(z: &Zustand) {
    ui::knopf_mit(K_NEU, knopf_lage(0), Art::Normal, Some(Zeichen::Aktualisieren), t("New password", "Neu erzeugen"));
    let (was, text) = if z.kopiert.is_some() { (Zeichen::Haken, t("Copied", "Kopiert")) } else { (Zeichen::Kopieren, t("Copy", "Kopieren")) };
    ui::knopf_mit(K_KOPIEREN, knopf_lage(1), Art::Haupt, Some(was), text);
}

fn zeichnen(z: &mut Zustand) {
    sys::neuzeichnen(1);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), 0xF0F0F0, t("Passwords", "Passwörter"));
    ui::seite();
    ergebnis_zeichnen(z);
    laenge_zeichnen(z);
    arten_zeichnen(z);
    knoepfe_zeichnen(z);
    z.zug.flaeche = regler_lage();
    sys::zeichenflaeche_setzen(Some(regler_lage()));
    sys::neuzeichnen(2);
}

/// Nur neu, was sich mit dem Passwort ändert.
fn passwort_zeigen(z: &Zustand) {
    sys::neuzeichnen(3);
    ui::grund(ergebnis_lage());
    ergebnis_zeichnen(z);
    ui::grund(laenge_lage());
    laenge_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Nur der Regler ist weiter, bisher bei `vorher`.
fn regler_zeigen(z: &Zustand, vorher: Option<i32>) {
    let (x, y, w, h) = regler_lage();
    let da = stellung(z.laenge);
    let (x, w) = ui::regler_teil(x, w, vorher.unwrap_or(da), z.stelle.unwrap_or(da));
    ui::Bild::default().erneuern(&[(x, y, w, h)], || laenge_zeichnen(z));
}

/// Programm „passwordgen“.
pub fn programm() {
    let mut z = Zustand { laenge: VORGABE, arten: [true; 4], passwort: String::new(), zug: Zug::neu((0, 0, 0, 0)), stelle: None, kopiert: None };
    z.neu();
    // Finger nur, solange das Fenster vorn ist: Der Regler hat keinen Knopf
    sys::maske(0x8000_0027);
    loop {
        #[cfg(target_pointer_width = "32")]
        if kern::thema::oldschool() {
            sys::zeichenflaeche_setzen(None);
            return kolibri::passwordgen();
        }
        let e = if z.zug.aktiv() {
            sys::warte_bild()
        } else if z.kopiert.is_some() {
            sys::warte_ereignis_max(20)
        } else {
            sys::warte_ereignis()
        };
        match e {
            1 => zeichnen(&mut z),
            // Eingabetaste: ein neues
            2 => {
                if sys::taste() >> 8 & 0xFF == 13 {
                    z.neu();
                    zeichnen(&mut z);
                }
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                K_NEU => {
                    z.neu();
                    zeichnen(&mut z);
                }
                K_KOPIEREN => {
                    sys::ablage_text_setzen(&z.passwort);
                    z.kopiert = Some(sys::zeitzaehler());
                    zeichnen(&mut z);
                }
                id if (K_ART..K_ART + 4).contains(&id) => {
                    let i = (id - K_ART) as usize;
                    z.arten[i] ^= true;
                    // aus nichts lässt sich keines erzeugen: Der letzte bleibt an
                    if !z.arten.contains(&true) {
                        z.arten[i] = true;
                    } else {
                        let an = i32::from(z.arten[i]) * 1000;
                        ui::einrasten(1000 - an, an, &mut |s| ui::Bild::default().erneuern(&[art_lage(i)], || art_zeichnen(i, s)));
                        z.neu();
                    }
                    zeichnen(&mut z);
                }
                _ => {}
            },
            _ => {}
        }
        match z.zug.schritt(sys::maus(3)) {
            Zugbild::Zieht(fx, _) => {
                // der Griff folgt dem Finger, die Länge geht Zeichen für Zeichen
                let (x, _, w, _) = regler_lage();
                let stelle = ui::regler_stelle(x, w, fx);
                let n = MIN + (stelle as usize * (MAX - MIN) + 500) / 1000;
                let vorher = z.stelle.replace(stelle);
                if n != z.laenge {
                    z.laenge = n;
                    let kopiert = z.kopiert.is_some();
                    z.neu();
                    if kopiert { zeichnen(&mut z) } else { passwort_zeigen(&z) }
                } else if vorher != Some(stelle) {
                    regler_zeigen(&z, vorher);
                }
            }
            Zugbild::Los => {
                if let Some(von) = z.stelle {
                    ui::einrasten(von, stellung(z.laenge), &mut |s| {
                        let vorher = z.stelle.replace(s);
                        regler_zeigen(&z, vorher);
                    });
                    z.stelle = None;
                }
            }
            _ => {}
        }
        if z.kopiert.is_some_and(|seit| sys::zeitzaehler().wrapping_sub(seit) >= KOPIERT) {
            z.kopiert = None;
            zeichnen(&mut z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erzeugt_was_gewaehlt_ist() {
        for arten in (1..16u8).map(|b| core::array::from_fn(|i| b >> i & 1 != 0)) {
            for laenge in [MIN, 16, MAX] {
                let p = erzeugen(laenge, arten);
                assert_eq!(p.chars().count(), laenge);
                for (a, an) in ARTEN.iter().zip(arten) {
                    assert_eq!(p.contains(|c| a.1.contains(c)), an, "{p}: {}", a.0);
                }
                assert_ne!(p, erzeugen(laenge, arten));
            }
        }
        assert_eq!(erzeugen(8, [false; 4]), "");
    }

    /// Jedes Zeichen kommt etwa gleich oft vor.
    #[test]
    fn gleich_verteilt() {
        let mut n = [0u32; 10];
        for _ in 0..20_000 {
            n[zufall(10)] += 1;
        }
        assert!(n.iter().all(|&n| (1800..2200).contains(&n)), "{n:?}");
    }

    #[test]
    fn stuecke_nach_art() {
        assert_eq!(stuecke("ab12C!?3"), [(0, "ab"), (1, "12"), (0, "C"), (2, "!?"), (1, "3")]);
        assert!(stuecke("").is_empty());
    }
}
