//! Grosse Stücke eines Bilds in ein anderes kopieren, ohne dass die CPU jeden
//! Punkt durch den Cache trägt: am Waveshare braucht sie für ein Bild in
//! Fenstergrösse 25 ms, der Baustein des Geräts 14 ms, und in denen rechnet
//! schon wieder jemand anderes. Er arbeitet nur, solange gerade kein Bild für
//! den Schirm entsteht ([`HARDWARE`]); was er nicht schafft, macht die CPU.

use std::sync::OnceLock;

/// Rechteck `masse` von `von` im Bild `q` (`qb` Punkte je Reihe) nach `nach`
/// im Bild `z` (`zb` je Reihe). In Gerätepunkten.
#[derive(Clone, Copy)]
pub struct Block {
    pub q: *const u16,
    pub qb: usize,
    pub von: (usize, usize),
    pub z: *mut u16,
    pub zb: usize,
    pub nach: (usize, usize),
    pub masse: (usize, usize),
}

/// Kopiert die obersten Reihen eines [`Block`]s und liefert, wie viele es
/// wurden (0: im Augenblick geht es nicht).
///
/// Was im Speicher zwischen dem ersten und dem letzten Punkt des Ziels liegt,
/// gehört so lange nur ihm, samt den angefangenen Cache-Zeilen darum
/// ([`kopieren`] sorgt dafür).
pub static HARDWARE: OnceLock<fn(&Block) -> usize> = OnceLock::new();

/// Darunter ist die CPU so schnell fertig wie der Auftrag gestellt.
pub(crate) const LOHNT_AB: usize = 16 * 1024;
/// Bytes einer Zeile im Cache.
const ZEILE: usize = 128;

/// Gibt es den Baustein, und lohnt er sich für `n` Punkte?
pub(crate) fn lohnt(n: usize) -> bool {
    n >= LOHNT_AB && HARDWARE.get().is_some()
}

/// So viele Reihen von `b` kopieren, wie es ohne die CPU geht: ab der
/// obersten, das Ergebnis sagt, wie viele. Den Rest zeichnet der Rufer.
///
/// `platz`: So viele Punkte ab `b.z` gehören zum Ziel; alles ausserhalb bleibt
/// unberührt, auch wenn es in derselben Cache-Zeile liegt.
///
/// # Safety
/// Beide Rechtecke liegen in ihren Bildern, das der Quelle ist geschrieben, und
/// so lange schreibt niemand sonst in das eine oder benutzt das andere.
pub(crate) unsafe fn kopieren(b: &Block, platz: usize) -> usize {
    let (w, h) = b.masse;
    let Some(f) = HARDWARE.get().filter(|_| lohnt(w * h)) else { return 0 };
    // Reihen, deren Cache-Zeilen ganz im Ziel liegen: Die erste und die
    // letzte teilen sich ihre sonst mit fremdem Speicher
    let (z0, z1) = (b.z as usize, b.z as usize + 2 * platz);
    let erste = |y: usize| z0 + 2 * ((b.nach.1 + y) * b.zb + b.nach.0);
    let frei = |y: usize| erste(y) & !(ZEILE - 1) >= z0 && (erste(y) + 2 * w).next_multiple_of(ZEILE) <= z1;
    let Some(ab) = (0..h.min(4)).find(|&y| frei(y)) else { return 0 };
    let Some(bis) = (h.saturating_sub(4).max(ab)..h).rev().find(|&y| frei(y)) else { return 0 };
    let teil = Block { von: (b.von.0, b.von.1 + ab), nach: (b.nach.0, b.nach.1 + ab), masse: (w, bis + 1 - ab), ..*b };
    let fertig = f(&teil);
    if fertig == 0 {
        return 0;
    }
    // (danach: Sie berühren die Zeilen der ersten schnellen Reihe)
    // SAFETY: Vertrag des Aufrufers.
    let von_hand = |y: usize| unsafe {
        b.z.add((b.nach.1 + y) * b.zb + b.nach.0).copy_from_nonoverlapping(b.q.add((b.von.1 + y) * b.qb + b.von.0), w);
    };
    (0..ab).for_each(von_hand);
    if fertig < bis + 1 - ab {
        return ab + fertig;
    }
    (bis + 1..h).for_each(von_hand);
    h
}

/// `quelle` an `ziel` anhängen, das so viel Platz schon hat.
pub(crate) fn anhaengen(ziel: &mut Vec<u16>, quelle: &[u16]) {
    /// Breite des Rechtecks, als das ein Stück Speicher gilt.
    const BREIT: usize = 1024;
    let (ab, n) = (ziel.len(), quelle.len());
    let mut fertig = 0;
    if lohnt(n) && ziel.capacity() - ab >= n {
        let z = ziel.spare_capacity_mut().as_mut_ptr().cast();
        let b = Block { q: quelle.as_ptr(), qb: BREIT, von: (0, 0), z, zb: BREIT, nach: (0, 0), masse: (BREIT, n / BREIT) };
        // SAFETY: So viel Platz ist noch reserviert und gehört nur `ziel`.
        fertig = unsafe { kopieren(&b, n) } * BREIT;
        // SAFETY: Diese Punkte stehen jetzt da.
        unsafe { ziel.set_len(ab + fertig) };
    }
    ziel.extend_from_slice(&quelle[fertig..]);
}

/// `quelle` über das gleich lange `ziel` legen.
pub(crate) fn ueberschreiben(ziel: &mut [u16], quelle: &[u16]) {
    const BREIT: usize = 1024;
    let n = quelle.len();
    assert_eq!(n, ziel.len());
    let b = Block { q: quelle.as_ptr(), qb: BREIT, von: (0, 0), z: ziel.as_mut_ptr(), zb: BREIT, nach: (0, 0), masse: (BREIT, n / BREIT) };
    // SAFETY: Beide sind so lang, und das Ziel gehört nur dem Aufrufer.
    let fertig = unsafe { kopieren(&b, n) } * BREIT;
    ziel[fertig..].copy_from_slice(&quelle[fertig..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schafft höchstens 20 Reihen auf einmal.
    fn baustein(b: &Block) -> usize {
        let n = b.masse.1.min(20);
        for y in 0..n {
            // SAFETY: Vertrag von [`HARDWARE`].
            unsafe { b.z.add((b.nach.1 + y) * b.zb + b.nach.0).copy_from(b.q.add((b.von.1 + y) * b.qb + b.von.0), b.masse.0) };
        }
        n
    }

    #[test]
    fn anhaengen_wie_von_hand() {
        let _ = HARDWARE.set(baustein);
        let quelle: Vec<u16> = (0..70_000u32).map(|i| (i.wrapping_mul(40_503) >> 7) as u16).collect();
        for (ab, n, platz) in [(0, 70_000, 0), (3, 66_001, 5), (1, 17_000, 900), (2, 900, 0), (40, 65_536, 0)] {
            let mut ziel = Vec::with_capacity(ab + n + platz);
            ziel.resize(ab, 7);
            anhaengen(&mut ziel, &quelle[..n]);
            assert!(ziel[..ab].iter().all(|&p| p == 7));
            assert!(ziel[ab..] == quelle[..n], "{ab}, {n}, {platz}");
        }
        for (ab, n) in [(0, 70_000), (3, 66_001), (1, 17_000), (2, 900)] {
            let mut ziel = vec![7; n + 2 * ab];
            ueberschreiben(&mut ziel[ab..ab + n], &quelle[..n]);
            assert!(ziel[..ab].iter().chain(&ziel[ab + n..]).all(|&p| p == 7));
            assert!(ziel[ab..ab + n] == quelle[..n], "{ab}, {n}");
        }
    }
}
