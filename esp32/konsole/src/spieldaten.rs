//! Prüfungen für Spieldaten, die das OS vor dem Start eines Spiels lädt.

/// Z21: Ist `d` eine vollständige IWAD? Kopf, Verzeichnis und jeder Lump
/// müssen in den Daten liegen – eine abgeschnitten kopierte Datei liess
/// Doom sonst hinter dem Pufferende lesen (Absturz oder Müll statt des
/// Hinweises „Spieldaten unbrauchbar“).
pub fn wad_gueltig(d: &[u8]) -> bool {
    let zahl = |o: usize| d.get(o..o + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if d.get(..4) != Some(b"IWAD".as_slice()) {
        return false;
    }
    let (Some(n), Some(ofs)) = (zahl(4), zahl(8)) else { return false };
    let (Ok(n), Ok(ofs)) = (usize::try_from(n), usize::try_from(ofs)) else { return false };
    let Some(ende) = n.checked_mul(16).and_then(|g| g.checked_add(ofs)) else { return false };
    if n == 0 || ende > d.len() {
        return false;
    }
    (0..n).all(|i| {
        let e = ofs + i * 16;
        match (zahl(e), zahl(e + 4)) {
            (Some(pos), Some(groesse)) => {
                pos >= 0 && groesse >= 0 && (pos as usize).checked_add(groesse as usize).is_some_and(|x| x <= d.len())
            }
            _ => false,
        }
    })
}
