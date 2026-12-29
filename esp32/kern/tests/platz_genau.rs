//! Ein Bild passt genau in die Lücke, die eines gleicher Grösse liess.
//! (Waveshare 28.12., Kalender neben drei Programmen: 5,8 MB frei, das grösste
//! Stück genau ein Fensterbild gross; es galt als zu klein, und die Seite hing
//! nicht am Finger.)
use kern::{Plattform, bereichspool as pool};

const KB: usize = 1024;
/// Bild eines Fensters über die ganze Breite am Waveshare.
const BILD: usize = 1560 * KB;

// Der Heap des Systems ist voll: Es zählt, was im Pool frei ist
static BOARD: Plattform = Plattform { system_frei: || 256 * KB, system_frei_gesamt: || 390 * KB, ..kern::PC };

#[test]
fn ein_bild_passt_genau_in_die_luecke_des_alten() {
    kern::init(&BOARD, &[]);
    let speicher = Vec::leak(vec![0u8; 4 * BILD + 128]);
    let anfang = (speicher.as_ptr() as usize).next_multiple_of(128);
    pool::anlegen(anfang, 4 * BILD);
    let bilder = [(); 4].map(|_| pool::bereich_holen(BILD).expect("vier Bilder haben Platz"));
    let passt = kern::abgang::platz_fuer_bild_test;
    assert!(!passt(BILD), "alles voll");
    // zwei Lücken, die sich nicht berühren
    let mut sortiert = bilder;
    sortiert.sort_unstable();
    assert!(pool::bereich_frei(sortiert[0], BILD) && pool::bereich_frei(sortiert[2], BILD));
    assert_eq!(pool::stand().map(|s| (s.0, s.1)), Some((2 * BILD, BILD)), "zwei Lücken, jede so gross wie ein Bild");
    assert!(passt(BILD), "das zweite Bild passt genau hinein");
    assert!(!passt(BILD + 128), "ein grösseres nicht");
}
