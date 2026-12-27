//! Z103: Notiz-Widget – der Anfang der Notiz, die zuletzt offen war, wie ein
//! Klebezettel auf dem Desktop. „Notizen“ meldet hier, was es öffnet,
//! speichert und löscht; ein Tipp auf das Widget öffnet dieselbe Notiz.

use crate::widgets::{AN, Kachel, holen, setzen};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

const SCHLUESSEL: &str = "widget_note";
/// So viel wird höchstens gelesen (Byte) – mehr hat keinen Platz.
const ANFANG: usize = 700;

/// Was das Widget zeigt.
#[derive(Clone, Debug, PartialEq)]
pub struct NotizKurz {
    pub titel: String,
    pub text: String,
}

/// Pfad der Notiz (`None` = keine gemeldet: die erste im Ordner).
static PFAD: Mutex<Option<String>> = Mutex::new(None);
static PFAD_GELESEN: AtomicBool = AtomicBool::new(false);
static INHALT: Mutex<Option<(String, NotizKurz)>> = Mutex::new(None);
/// Zählt jede Änderung an den Notizen.
static GEAENDERT: AtomicU32 = AtomicU32::new(1);
/// Für welchen Stand und welche Minute [`INHALT`] gilt.
static FUER: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(0));

/// Notiz `pfad` ist offen oder eben gespeichert (Rufer: Notizen, nur für
/// Dateien im Notizordner).
pub fn benutzt(pfad: &str) {
    let neu = holen(&PFAD).as_deref() != Some(pfad);
    if neu {
        setzen(&PFAD, Some(pfad.to_string()));
        PFAD_GELESEN.store(true, Relaxed);
        if AN.load(Relaxed) & Kachel::Notiz.bit() != 0 {
            crate::konfig::widget_speichern(SCHLUESSEL, pfad);
        }
    }
    geaendert();
}

/// Etwas an den Notizen ist anders (gespeichert, gelöscht).
pub fn geaendert() {
    GEAENDERT.fetch_add(1, Relaxed);
}

/// Pfad der gezeigten Notiz.
pub fn pfad() -> Option<String> {
    holen(&INHALT).map(|i| i.0)
}

/// So viel der ersten Zeile wird Name und Titel einer Notiz: höchstens 24
/// Zeichen, lieber nur ganze Wörter.
pub(crate) fn namensteil(zeile: &str) -> String {
    let v: Vec<char> = zeile.trim().chars().take(25).collect();
    let mitten = v.get(24).is_some_and(|c| !c.is_whitespace());
    let wort = v.iter().rposition(|c| c.is_whitespace()).filter(|&i| mitten && i >= 8);
    v[..wort.unwrap_or(v.len().min(24))].iter().collect::<String>().trim_end().to_string()
}

/// Überschrift und Text: Heisst die Datei wie ihre erste Zeile, steht die nur
/// einmal da.
pub(crate) fn aufteilen(name: &str, inhalt: &str) -> NotizKurz {
    let inhalt = inhalt.trim_start_matches('\u{FEFF}').replace('\r', "");
    let inhalt = inhalt.trim_start_matches('\n').trim_end_matches(['\u{FFFD}', '\n', ' ']);
    let stamm = name.rsplit_once('.').map_or(name, |n| n.0);
    let (erste, rest) = inhalt.split_once('\n').unwrap_or((inhalt, ""));
    // der Name entsteht aus der ersten Zeile, Sonderzeichen werden „_“
    let gleich = |a: &str, b: &str| a.chars().zip(b.chars()).all(|(a, b)| a == b || b == '_') && a.chars().count() == b.chars().count();
    let titel = namensteil(erste);
    // (früher endete der Name nach 24 Zeichen, auch mitten im Wort)
    if gleich(&titel, stamm) || gleich(&erste.trim().chars().take(24).collect::<String>(), stamm) {
        // nur diese eine lange Zeile: ganz als Text zeigen
        if erste.trim().chars().count() > 24 {
            return NotizKurz { titel, text: inhalt.to_string() };
        }
        return NotizKurz { titel: erste.trim().to_string(), text: rest.trim_start_matches('\n').to_string() };
    }
    NotizKurz { titel: stamm.to_string(), text: inhalt.to_string() }
}

/// Stand für das Widget; liest die Datei nach einer Änderung, wenn eine Karte
/// dazukommt oder geht, und sonst einmal in der `minute` (die Datei kann auch
/// übers WLAN kommen oder in „Dateien“ gelöscht werden).
pub(crate) fn kurz(minute: u32) -> Option<NotizKurz> {
    let karten = kern::kern_abschnitt(|| kern::datei::einhaengungen().len()) as u32;
    let fuer = GEAENDERT.load(Relaxed) << 4 | karten & 15;
    if FUER.0.swap(fuer, Relaxed) != fuer || FUER.1.swap(minute, Relaxed) != minute {
        if !PFAD_GELESEN.swap(true, Relaxed) {
            setzen(&PFAD, crate::konfig::widget_lesen(SCHLUESSEL).filter(|p| !p.trim().is_empty()));
        }
        let gewollt = holen(&PFAD).filter(|p| crate::dateimanager::art(p) == Some(false));
        let neu = gewollt.or_else(crate::notizen::erste).and_then(|p| {
            let text = crate::notizen::anfang(&p, ANFANG)?;
            let k = aufteilen(p.rsplit('/').next().unwrap_or(""), &text);
            Some((p, k))
        });
        setzen(&INHALT, neu);
    }
    holen(&INHALT).map(|i| i.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titel_und_text() {
        let k = |n: &str, t: &str| {
            let k = aufteilen(n, t);
            (k.titel, k.text)
        };
        assert_eq!(k("Einkauf.txt", "Einkauf\r\nMilch\r\nBrot\r\n"), ("Einkauf".into(), "Milch\nBrot".into()));
        assert_eq!(k("Einkauf.txt", "Milch\nBrot"), ("Einkauf".into(), "Milch\nBrot".into()));
        // Doppelpunkt wurde im Namen zu „_“
        assert_eq!(k("Heute_.txt", "Heute:\n\nPaket holen"), ("Heute:".into(), "Paket holen".into()));
        // eine einzige lange Zeile bleibt als Text ganz
        let lang = "Den Schlüssel bitte beim Nachbarn abgeben";
        let name: String = lang.chars().take(24).collect::<String>().trim().to_string();
        assert_eq!(k(&format!("{name}.txt"), lang).1, lang);
        // Name und Titel enden nicht mitten im Wort, auch der alte Name nicht
        for n in ["Den Schlüssel bitte beim", "Zweite Notiz mit einem", "Zweite Notiz mit einem s"] {
            let zeile = if n.starts_with('D') { lang } else { "Zweite Notiz mit einem sehr langen Satz" };
            assert_eq!(k(&format!("{n}.txt"), zeile), (n.trim_end_matches(" s").into(), zeile.into()));
        }
        assert_eq!(namensteil("Rindfleischetikettierungsgesetz lesen"), "Rindfleischetikettierung");
        assert_eq!(namensteil(" An Rindfleischetikettierungsgesetz denken"), "An Rindfleischetikettier");
        assert_eq!(namensteil("Kurz und gut"), "Kurz und gut");
        assert_eq!(k("leer.txt", ""), ("leer".into(), String::new()));
        // mitten im Zeichen abgeschnitten
        assert_eq!(k("a.txt", "Grüss\u{FFFD}").1, "Grüss");
    }
}
