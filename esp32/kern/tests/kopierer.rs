//! Der Grund eines Fensters kommt am Gerät aus dem fertigen Glas des Schirms,
//! kopiert von einem eigenen Baustein ([`kern::kopierer`]): Punkt für Punkt
//! dasselbe wie gerechnet, auch wenn er mittendrin aufhört, und nichts ausser
//! dem Rechteck ist danach anders.
use kern::fenster;
use kern::grafik::{Puffer, Zeichner};
use kern::kopierer::{Block, HARDWARE};
use kern::mass::Mass;
use kern::thema::{self, Grundart};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

/// So viele Reihen schafft er höchstens (usize::MAX: alle).
static HOECHSTENS: AtomicUsize = AtomicUsize::new(0);
/// Reihen, die er kopiert hat.
static KOPIERT: AtomicUsize = AtomicUsize::new(0);
/// Anfang und Ende des Bilds, in das gezeichnet wird (Adressen).
static ZIEL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

fn baustein(b: &Block) -> usize {
    let ab = |y: usize| b.z as usize + 2 * ((b.nach.1 + y) * b.zb + b.nach.0);
    // Er schreibt den Cache zurück und wirft ihn weg: nur Zeilen, die ganz zum
    // Ziel gehören
    assert!(ab(0) & !127 >= ZIEL[0].load(SeqCst));
    assert!((ab(b.masse.1 - 1) + 2 * b.masse.0).next_multiple_of(128) <= ZIEL[1].load(SeqCst));
    let n = b.masse.1.min(HOECHSTENS.load(SeqCst));
    for y in 0..n {
        // SAFETY: Beide Rechtecke liegen in ihren Bildern (Vertrag).
        unsafe { b.z.add((b.nach.1 + y) * b.zb + b.nach.0).copy_from(b.q.add((b.von.1 + y) * b.qb + b.von.0), b.masse.0) };
    }
    KOPIERT.fetch_add(n, SeqCst);
    n
}

#[test]
fn geholtes_glas_wie_gerechnet() {
    kern::init(&kern::PC, &[]);
    thema::STIL.store(thema::GLAS, SeqCst);
    HARDWARE.set(baustein).ok().unwrap();
    for m in [Mass::FUENF_VIERTEL, Mass::ZWEI] {
        kern::mass::display_setzen(m);
        fenster::bildschirm(640, 360);
        let mut grund = Puffer::fuer_display(640, 360, 0);
        let w = grund.gw();
        for (i, p) in grund.px.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            *p = (((x * 5 + y * 3) / 40 & 31) << 11 | (x * y / 900 & 63) << 5 | (y / 9 & 31)) as u16;
        }
        kern::glas::desktop_setzen(kern::glas::Kulisse::neu(grund, 0, 0, 12));
        while kern::glasbild::weiter() {}
        assert!(kern::glasbild::bereit());
        // (x, y, w, h) im Fenster, das bei (sx, sy) liegt
        for (r, (sx, sy)) in [((4, 40, 632, 276), (0, 0)), ((0, 0, 640, 312), (0, 0)), ((3, 31, 401, 211), (17, 23)), ((-9, -5, 300, 260), (40, 12)), ((1, 300, 638, 12), (0, 0))] {
            let (bw, bh) = (640 - sx, 312 - sy.max(0));
            let malen = |schafft: usize| {
                HOECHSTENS.store(schafft, SeqCst);
                KOPIERT.store(0, SeqCst);
                let mut p = Puffer::fuer_display(bw as usize, bh as usize, 0xFF00FF);
                let b = p.px.as_ptr_range();
                ZIEL[0].store(b.start as usize, SeqCst);
                ZIEL[1].store(b.end as usize, SeqCst);
                let mut z = Zeichner::neu(&mut p);
                z.schirm = (sx, sy);
                fenster::grund_malen(&mut z, r, Grundart::Grund);
                (p.px, KOPIERT.load(SeqCst))
            };
            let (soll, 0) = malen(0) else { panic!("hat doch kopiert") };
            for schafft in [usize::MAX, 1, 7, 100] {
                let (ist, n) = malen(schafft);
                assert_eq!(n > 0, r.3 > 12 || m == Mass::ZWEI, "{m:?}, {r:?}: {n} Reihen kopiert");
                let anders = ist.iter().zip(&soll).position(|(a, b)| a != b).map(|i| (i % m.kante(bw) as usize, i / m.kante(bw) as usize));
                assert_eq!(anders, None, "{m:?}, {r:?}, höchstens {schafft} Reihen");
            }
        }
    }
}
