//! Werkszustand: „Alles löschen“ in den Einstellungen hinterlegt nur einen
//! Merker und startet neu. Gelöscht wird hier, ganz am Anfang des nächsten
//! Starts: Da hat noch kein Programm eine Datei offen, und nichts schreibt
//! alte Werte zurück. Fällt der Strom aus, geht es beim nächsten Start weiter,
//! denn der Merker verschwindet zuletzt.

use core::sync::atomic::Ordering::Relaxed;

use crate::store::Nvs;
use konsole::start::Speicher;

const MERKER: &str = "werkszustand";

/// Löschen beim nächsten Start (danach neu starten).
pub fn vormerken() -> bool {
    Nvs::open().is_ok_and(|n| {
        n.schreiben(MERKER, &[1]);
        n.lesen(MERKER).is_some()
    })
}

/// Spieldaten, die nur von aussen kommen, bleiben: Ohne sie startet das Spiel
/// nicht mehr.
fn bleibt(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".wad") || n.ends_with(".pak")
}

/// Leert einen Ordner; true = er ist jetzt leer.
fn leeren(ordner: &str) -> bool {
    let Ok(d) = std::fs::read_dir(ordner) else { return false };
    // (erst lesen, dann löschen: FatFs mag keine Änderung mitten im Lesen)
    let v: Vec<_> = d.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir())).collect();
    let mut leer = true;
    for (n, ist_ordner) in v {
        let p = format!("{ordner}/{n}");
        let weg = if ist_ordner { leeren(&p) && std::fs::remove_dir(&p).is_ok() } else { !bleibt(&n) && std::fs::remove_file(&p).is_ok() };
        if !weg {
            log::info!("Werkszustand: {p} bleibt");
        }
        leer &= weg;
    }
    leer
}

/// Beim Start, vor allem anderen, was Dateien oder NVS liest.
pub fn beim_start(nvs: &Nvs) {
    if nvs.lesen(MERKER).is_none() {
        return;
    }
    log::warn!("Werkszustand: interner Speicher und NVS werden geleert");
    let da = crate::daten::einbinden();
    if da {
        // (fällt gleich der Strom aus, ist das kein beschädigter Speicher)
        nvs.loeschen("daten_da");
        let _ = crate::daten::VERLOREN.compare_exchange(1, 0, Relaxed, Relaxed);
        leeren("/daten");
    }
    // (der Merker eines Entwicklungs-Builds gegen einen zweiten Versuch)
    let c6 = nvs.lesen("c6_ota");
    nvs.alles_loeschen();
    if !da {
        // Der Speicher antwortet gerade nicht, die Dateien sind noch da: beim
        // nächsten Start noch einmal
        log::error!("Werkszustand: interner Speicher antwortet nicht, nächster Start versucht es wieder");
        nvs.schreiben(MERKER, &[1]);
    }
    if let Some(c6) = c6 {
        nvs.schreiben("c6_ota", &c6);
    }
}
