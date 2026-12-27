//! Z143: Was auf dem Gerät liegt, für die Suche im Startmenü: Notizen samt
//! Text, Termine ab heute und Dateien, die sich öffnen lassen (microSD-Karte,
//! eigene Ordner). Ein eigener Faden liest das einmal, während die Suche schon
//! offen ist; danach sucht jeder Buchstabe nur noch im Speicher.

use kern::ordnen::Ordnen;
use crate::dateimanager::programm_fuer;
use kern::{datei, sys};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use kern::schloss::Mutex;
use std::sync::Arc;

/// Grenzen: Der Heap der Suche ist klein, und eine Karte kann Tausende
/// Fotos haben.
const NOTIZEN: usize = 80;
const TEXT: usize = 1500;
/// So viel Text geht darüber hinaus: Auch was hinten in einer langen Notiz
/// steht, soll zu finden sein.
const MEHR_TEXT: usize = 160 * 1024;
const DATEIEN: usize = 600;
const JE_ORDNER: usize = 200;
const ORDNER: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sorte {
    Notiz,
    Termin,
    Datei,
}

#[derive(Clone, Debug)]
pub struct Ding {
    pub sorte: Sorte,
    /// wie es dasteht
    pub name: String,
    /// Datei, bei einem Termin der Tag (seit 1970)
    pub pfad: String,
    /// Inhalt einer Notiz, klein geschrieben
    text: String,
}

impl Ding {
    /// Programm, das es öffnet.
    pub fn programm(&self) -> &'static str {
        match self.sorte {
            Sorte::Notiz => "notizen",
            Sorte::Termin => "kalender",
            Sorte::Datei => programm_fuer(&self.pfad).unwrap_or("dateimanager"),
        }
    }

    pub fn oeffnen(&self) {
        crate::shell::starten_mit(self.programm(), &self.pfad);
    }
}

/// Passende Dinge, die besten zuerst: Name beginnt so, ein Wort darin
/// beginnt so, ab drei Zeichen auch irgendwo im Namen oder im Text.
pub fn suchen<'a>(q: &str, alle: &'a [Ding], hoechstens: usize) -> Vec<&'a Ding> {
    let lang = q.chars().count() >= 3;
    let mut v: Vec<(u8, &Ding)> = alle
        .iter()
        .filter_map(|d| match crate::suche::rang(&d.name, q) {
            Some(r) if r < 2 || lang => Some((r, d)),
            _ if lang && d.text.contains(q) => Some((3, d)),
            _ => None,
        })
        .collect();
    v.ordnen_nach(|a, b| (a.0, a.1.sorte).cmp(&(b.0, b.1.sorte)));
    v.into_iter().take(hoechstens).map(|(_, d)| d).collect()
}

/// Namen in einem Ordner (und ob es selbst einer ist), höchstens `max`.
fn namen(pfad: &str, max: usize) -> Vec<(String, bool)> {
    // (versteckte Dateien und „System Volume Information“ von Windows)
    let mut v = datei::namen(pfad, max);
    v.retain(|(n, _)| !n.starts_with('.') && !n.starts_with("System Vol"));
    v
}

fn laden(halt: &AtomicBool) -> Vec<Ding> {
    const EIGEN: &str = "/sd0/1/ESP32-OS";
    let (mut v, mut frei) = (Vec::new(), MEHR_TEXT);
    for o in ["/sd0/1/ESP32-OS/Notizen", "/rd/1/Notizen"] {
        for (n, _) in namen(o, NOTIZEN).into_iter().filter(|(n, ordner)| !ordner && n.to_lowercase().ends_with(".txt")) {
            if halt.load(Relaxed) {
                return v;
            }
            let pfad = format!("{o}/{n}");
            let text = crate::notizen::anfang(&pfad, TEXT + frei.min(64 * 1024)).unwrap_or_default();
            frei = frei.saturating_sub(text.len().saturating_sub(TEXT));
            v.push(Ding { sorte: Sorte::Notiz, name: crate::notizkachel::aufteilen(&n, &text).titel, pfad, text: text.to_lowercase() });
        }
    }
    let jetzt = kern::zeit::unix();
    let heute = if jetzt >= crate::konfig::UHR_GUELTIG_AB { kern::zeit::lokal(jetzt).div_euclid(86_400) } else { 0 };
    for t in crate::termine::alle().into_iter().filter(|t| t.tag >= heute) {
        v.push(Ding { sorte: Sorte::Termin, name: t.titel, pfad: t.tag.to_string(), text: String::new() });
    }
    // Karte: oberste Ebene, ihre Ordner und die von ESP32-OS; intern, was der
    // Browser, „WLAN-Dateien“ und „Malen“ dort ablegen
    let mut ordner: Vec<String> = ["/sd0/1", EIGEN, "/rd/1/Downloads", "/rd/1/Dokumente", "/rd/1/Zeichnungen", "/rd/1/Fotos", "/rd/1/Musik"].map(Into::into).into();
    let mut i = 0;
    let mut dateien = 0;
    while let Some(o) = ordner.get(i).cloned() {
        i += 1;
        for (n, ist_ordner) in namen(&o, JE_ORDNER) {
            if halt.load(Relaxed) || dateien >= DATEIEN {
                return v;
            }
            if ist_ordner {
                let tiefer = (o == "/sd0/1" && n != "ESP32-OS") || (o == EIGEN && !matches!(n.as_str(), "Notizen" | "Papierkorb" | "Sicherung" | "Spieldaten" | "Programme"));
                if tiefer && ordner.len() < ORDNER {
                    ordner.push(format!("{o}/{n}"));
                }
            } else if programm_fuer(&n).is_some() {
                dateien += 1;
                v.push(Ding { sorte: Sorte::Datei, pfad: format!("{o}/{n}"), name: n, text: String::new() });
            }
        }
    }
    v
}

#[derive(Default)]
struct Stand {
    halt: AtomicBool,
    fertig: Mutex<Option<Vec<Ding>>>,
}

/// Lädt im Hintergrund.
pub struct Fundus {
    stand: Arc<Stand>,
    laedt: bool,
    pub dinge: Vec<Ding>,
}

impl Fundus {
    pub fn laden() -> Fundus {
        let stand = Arc::new(Stand::default());
        let s = stand.clone();
        let faden = move || {
            let v = laden(&s.halt);
            *s.fertig.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
        };
        let laedt = sys::faden(64, Box::new(faden)) >= 0;
        Fundus { stand, laedt, dinge: Vec::new() }
    }

    /// true: eben fertig geworden.
    pub fn abholen(&mut self) -> bool {
        if !self.laedt {
            return false;
        }
        let Some(v) = self.stand.fertig.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        sys::debug_text(&format!("Suche: {} Notizen, Termine und Dateien", v.len()));
        (self.dinge, self.laedt) = (v, false);
        true
    }
}

impl Drop for Fundus {
    fn drop(&mut self) {
        self.stand.halt.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suche_in_namen_und_text() {
        let d = |sorte, name: &str, text: &str| Ding { sorte, name: name.into(), pfad: name.into(), text: text.into() };
        let alle = [d(Sorte::Datei, "Velotour.jpg", ""), d(Sorte::Notiz, "Werkstatt", "velo zum service"), d(Sorte::Termin, "Neues Velo 24.12.", ""), d(Sorte::Notiz, "Velo", "velo"), d(Sorte::Datei, "Altvelos.pdf", "")];
        let s = |q: &str| suchen(q, &alle, 9).iter().map(|d| d.name.as_str()).collect::<Vec<_>>();
        // Anfang (Notiz vor Datei), Wortanfang, irgendwo im Namen, im Text
        assert_eq!(s("vel"), ["Velo", "Velotour.jpg", "Neues Velo 24.12.", "Altvelos.pdf", "Werkstatt"]);
        // zwei Buchstaben: nur Anfänge
        assert_eq!(s("ve"), ["Velo", "Velotour.jpg", "Neues Velo 24.12."]);
        assert_eq!(s("service"), ["Werkstatt"]);
        assert!(s("xyz").is_empty());
        assert_eq!(suchen("vel", &alle, 2).len(), 2);
    }
}
