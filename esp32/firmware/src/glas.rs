//! H6: Glas mit den Vektorbefehlen (`glas.c`), vor dem Einsetzen geprüft.

use kern::glas::{Acht, EINZELN, Feld, VEKTOR, Vektor, anteil_pruefen, pruefen};

unsafe extern "C" {
    fn esp32os_glas_mitte(z: *mut i16, a: *const i16, b: *const i16, n: i32, f: i32);
    fn esp32os_glas_punkte(z: *mut u16, k: *const i16, tafel: *const i16, gruppen: i32, acht: bool);
    fn esp32os_abdunkeln(p: *mut u16, bleibt: *const i16, gruppen: i32);
    fn esp32os_abdunkeln_feld(p: *mut u16, breit: i32, gruppen: i32, zeilen: i32, bleibt: *const i16, spalten: bool);
    fn esp32os_mischen(z: *mut u16, oben: *const u16, breit: i32, gruppen: i32, zeilen: i32, achtel: i32);
    fn esp32os_maskiert(z: *mut u16, oben: *const u16, bits: *const u8, gruppen: i32);
    fn esp32os_ueberlegen(z: *mut u16, oben: *const u16, breit: i32, gruppen: i32, zeilen: i32, frei: u16);
    fn esp32os_anteil(z: *mut u16, oben: *const u16, gruppen: i32, a: i32);
}

fn mitte(ziel: &mut [Acht], a: &[Acht], b: &[Acht], f: i16) {
    let n = ziel.len().min(a.len()).min(b.len());
    // SAFETY: n Achtergruppen haben alle drei; `Acht` ist auf 16 ausgerichtet.
    unsafe { esp32os_glas_mitte(ziel.as_mut_ptr().cast(), a.as_ptr().cast(), b.as_ptr().cast(), n as i32, i32::from(f)) }
}

fn punkte(ziel: &mut [Acht], knoten: &[Acht], tafel: &[Acht; 8], gruppen: usize, acht: bool) {
    assert!(knoten.len() * 8 >= gruppen * 6 && ziel.len() * 8 >= gruppen * if acht { 8 } else { 4 });
    // SAFETY: Gelesen werden 6 Zahlen, geschrieben 8 bzw. 4 Punkte je Gruppe.
    unsafe { esp32os_glas_punkte(ziel.as_mut_ptr().cast(), knoten.as_ptr().cast(), tafel.as_ptr().cast(), gruppen as i32, acht) }
}

fn abdunkeln(punkte: &mut [Acht], bleibt: &[Acht]) {
    // SAFETY: so viele Achtergruppen haben beide, ausgerichtet wie `Acht`.
    unsafe { esp32os_abdunkeln(punkte.as_mut_ptr().cast(), bleibt.as_ptr().cast(), punkte.len().min(bleibt.len()) as i32) }
}

fn abdunkeln_feld(punkte: &mut [Acht], breit: usize, gruppen: usize, bleibt: &[Acht], spalten: bool) {
    if gruppen == 0 || punkte.len() < gruppen {
        return;
    }
    assert!(gruppen <= breit && (!spalten || bleibt.len() >= 4 * gruppen));
    let zeilen = (punkte.len() - gruppen) / breit + 1;
    let zeilen = if spalten { zeilen } else { zeilen.min(bleibt.len()) };
    // SAFETY: So viele Zeilen zu `gruppen` Gruppen passen in `punkte`, und
    // `bleibt` nennt für jede genug (eben geprüft).
    unsafe { esp32os_abdunkeln_feld(punkte.as_mut_ptr().cast(), breit as i32, gruppen as i32, zeilen as i32, bleibt.as_ptr().cast(), spalten) }
}

/// Passt das Feld in beide Bilder?
fn passt(ziel: &[Acht], oben: &[Acht], (breit, gruppen, zeilen): Feld) -> bool {
    if gruppen == 0 || zeilen == 0 {
        return false;
    }
    assert!(gruppen <= breit && (zeilen - 1) * breit + gruppen <= ziel.len().min(oben.len()));
    true
}

fn mischen(ziel: &mut [Acht], oben: &[Acht], f: Feld, achtel: u32) {
    if passt(ziel, oben, f) {
        // SAFETY: Das Feld liegt in beiden, ausgerichtet wie `Acht`.
        unsafe { esp32os_mischen(ziel.as_mut_ptr().cast(), oben.as_ptr().cast(), f.0 as i32, f.1 as i32, f.2 as i32, achtel as i32) }
    }
}

fn ueberlegen(ziel: &mut [Acht], oben: &[Acht], f: Feld, frei: u16) {
    if passt(ziel, oben, f) {
        // SAFETY: Das Feld liegt in beiden, ausgerichtet wie `Acht`.
        unsafe { esp32os_ueberlegen(ziel.as_mut_ptr().cast(), oben.as_ptr().cast(), f.0 as i32, f.1 as i32, f.2 as i32, frei) }
    }
}

fn anteil(ziel: &mut [Acht], oben: &[Acht], a: u32) {
    let n = ziel.len().min(oben.len());
    // SAFETY: So viele Gruppen haben beide, ausgerichtet wie `Acht`.
    unsafe { esp32os_anteil(ziel.as_mut_ptr().cast(), oben.as_ptr().cast(), n as i32, a.min(32) as i32) }
}

fn maskiert(ziel: &mut [Acht], oben: &[Acht], bits: &[u32]) {
    let n = ziel.len().min(oben.len()).min(bits.len() * 4);
    // SAFETY: So viele Gruppen und Bytes haben alle drei, ausgerichtet wie
    // `Acht`; das unterste Byte eines Worts steht vorn (RISC-V).
    unsafe { esp32os_maskiert(ziel.as_mut_ptr().cast(), oben.as_ptr().cast(), bits.as_ptr().cast(), n as i32) }
}

/// Vektorfassung einsetzen, wenn sie dasselbe rechnet wie die gewöhnliche.
pub fn einsetzen() {
    let mut v = Vektor { mitte, punkte, abdunkeln, abdunkeln_feld, mischen, ueberlegen, maskiert, anteil };
    let (genau, dauer) = anteil_pruefen(&v, kern::zeit::nanos);
    if !genau {
        log::error!("Glas: Mischen nach Anteil rechnet anders, bleibt einzeln");
        v.anteil = EINZELN.anteil;
    }
    let (gleich, zeit) = pruefen(&v, kern::zeit::nanos);
    // (zehn Zeilen von 1280 Punkten)
    log::info!("Glas: Vektorbefehle {}, Zeile aus 1280 Punkten in {} statt {} µs, nach Anteil gemischt in {} statt {} µs", if gleich { "geprüft" } else { "RECHNEN ANDERS, bleiben aus" }, zeit[0] / 10_000, zeit[1] / 10_000, dauer[0] / 1000, dauer[1] / 1000);
    if gleich {
        _ = VEKTOR.set(v);
    }
    if !pudding_core::vektor::pruefen() {
        log::error!("Spiele: Füllen und Mischen mit Vektorbefehlen rechnet anders");
    }
}
