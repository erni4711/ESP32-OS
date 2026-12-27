//! H6: Die Webseite auf einer Rollfläche des Kerns ([`kern::rollflaeche`]);
//! die andere Hälfte steht in c/rolle.h.

use kern::rollflaeche::{self, Auftrag, Deckend, Grenzen, Sicht};

/// Ein Fenster zeigt nur eine Seite.
const NR: u32 = 0;

/// Breite der Griffe, ihr Abstand vom Rand der Seite und so viel, dass sie
/// nicht in deren runde Ecken laufen.
const GRIFF: i32 = 4;
const ABSTAND: i32 = 3;
const ECKE: i32 = 14;

/// Seite im Fensterbild anmelden: `w` = Nummer der Seite (0: Etwas liegt
/// darüber), Lage der Sicht (x, y, w, h), Höhe des Inhalts, was oben davon
/// fehlt, Farbe der Seite, oberste Zeile, Breite des Inhalts, linke Spalte.
///
/// # Safety
/// `w` zeigt auf 11 Zahlen.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_rolle_melden(w: *const [i32; 11]) {
    // SAFETY: siehe oben.
    let [seite, x, y, b, h, inhalt, rand, farbe, oben, breite, links] = unsafe { *w };
    // Der Kern zeichnet die Griffe über die Seite ([`Deckend`]); der waagrechte
    // ist da, wenn sie breiter ist als das Fenster
    let quer = rollflaeche::griff((0, ECKE, GRIFF, b - 2 * ECKE), breite, b, links);
    let quer = quer.map(|(_, o, _, l)| (x + o, y + h - ABSTAND - GRIFF, l, GRIFF));
    let sicht = Sicht {
        nr: NR,
        seite: seite as u32,
        l: (x, y, b, h),
        inhalt,
        zeilen: (0, 0),
        grenzen: Grenzen::KEINE,
        leiste: (x + b - ABSTAND - GRIFF, y + ABSTAND, GRIFF, h - ABSTAND - ECKE),
        leiste_rand: rand,
        leiste_alt: None,
        eigener_grund: false,
        kanten: false,
        deckend: (seite != 0).then_some(Deckend { farbe: farbe as u32, quer }),
    };
    rollflaeche::anmelden(sicht, oben);
}

/// Wo die Seite `seite` steht; `oben` = wo der Browser sie zuletzt sah oder
/// selbst hinsetzt ([`rollflaeche::lage`]).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_lage(seite: u32, oben: i32) -> i32 {
    rollflaeche::lage(NR, seite, oben)
}

/// Oberste Zeile, solange der Kern die Seite rollt; sonst −1.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_versatz() -> i32 {
    rollflaeche::versatz(NR).unwrap_or(-1)
}

/// Nächster Auftrag: 0 = nichts, 1 = Streifen (`aus`: oben, von, bis),
/// 2 = die Seite steht bei `aus[0]`, 3 = dort neu zeichnen.
///
/// # Safety
/// `aus` fasst 3 Zahlen.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_rolle_auftrag(aus: *mut [i32; 3]) -> i32 {
    let (art, a) = match rollflaeche::auftrag(NR) {
        // (den Grund einer Seite kennt der Kern: ihre Farbe)
        Auftrag::Nichts | Auftrag::Grund => (0, [0; 3]),
        Auftrag::Streifen(s) => (1, [s.oben, s.von, s.bis]),
        Auftrag::Stand(o) => (2, [o, 0, 0]),
        Auftrag::Neu(o) => (3, [o, 0, 0]),
    };
    // SAFETY: siehe oben.
    unsafe { *aus = a };
    art
}

/// Streifen abgeben; true: Erst wartet etwas anderes.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_abgeben() -> bool {
    rollflaeche::abgeben()
}

/// Zeilen `von..bis` neu holen; false: Dafür ist es zu spät.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_erneuern(von: i32, bis: i32) -> bool {
    rollflaeche::erneuern(NR, von, bis)
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_inhalt(hoehe: i32) {
    rollflaeche::inhalt_setzen(NR, hoehe);
}

/// Setzte eben ein Finger auf die Seite? Dann der wievielte und wo.
///
/// # Safety
/// Die Zeiger zeigen auf je eine Zahl.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_rolle_gefasst(finger: *mut u32, x: *mut i32, y: *mut i32) -> bool {
    let Some((n, p)) = rollflaeche::gefasst(NR) else { return false };
    // SAFETY: siehe oben.
    unsafe { (*finger, *x, *y) = (n, p.0, p.1) };
    true
}

/// Diesen Wisch rollt der Browser selbst.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_selbst() {
    rollflaeche::selbst(NR);
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_rolle_hoechstens(inhalt: i32, sicht: i32) -> i32 {
    rollflaeche::hoechstens(inhalt, sicht)
}

/// Gewischt oder am Rad gedreht seit dem letzten Mal, in Punkten.
///
/// # Safety
/// Die Zeiger zeigen auf je eine Zahl.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_rollen_holen(dx: *mut i32, dy: *mut i32) {
    // SAFETY: siehe oben.
    unsafe { (*dx, *dy) = kern::sys::rollen() };
}
