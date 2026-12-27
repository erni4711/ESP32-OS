//! Karten der App-Übersicht stehen nur über ihrem eigenen Fenster. Endet ihr
//! Programm, bekommt das nächste vielleicht denselben Platz: Darüber darf
//! keine Karte stehen bleiben. Und endet eines der gezeigten Programme, ist
//! auch seine Karte weg. Dazu: Kachel für Kachel steht jede Karte an derselben
//! Stelle wie in einem Stück.

use kern::fenster::BEWEGUNG;
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::sys::{self, Schirm};
use kern::vorschau::{self, Bild};
use kern::{KernAlloc, ProgrammEintrag, thema};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const HINTEN: u32 = 0xF8_0000;
const VORN: u32 = 0x00_00F8;

/// Slot, dessen Fenster als Karte zu sehen ist.
static GEZEIGT: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Die Karten stehen.
static KARTE_DA: AtomicBool = AtomicBool::new(false);

fn fenster(farbe: u32) {
    sys::neuzeichnen(1);
    sys::fenster(100 << 16 | 399, 40 << 16 | 239, 0x33_000000 | farbe, 0, Some("Karten"));
    sys::rechteck(399, 239, farbe);
    // (etwas, woran zu sehen ist, welcher Teil des Bilds es ist)
    sys::malen(|z| z.rechteck(10, 10, 120, 40, 0x00_FC00));
    sys::neuzeichnen(2);
}

fn hinten() {
    fenster(HINTEN);
    loop {
        sys::warte_ereignis_max(5);
    }
}

/// Wie die Übersicht: ein eigenes Fenster, darüber die Karte des anderen.
fn mit_karte() {
    fenster(VORN);
    let slot = GEZEIGT.load(SeqCst);
    vorschau::stellen(&[Bild { slot, ziel: (100, 60, 200, 120), r: 0, deckung: 32, glatt: false }, Bild { slot, ziel: (10, 150, 80, 70), r: 12, deckung: 21, glatt: true }]);
    KARTE_DA.store(true, SeqCst);
    loop {
        sys::warte_ereignis_max(5);
    }
}

fn ohne_karte() {
    fenster(VORN);
    loop {
        sys::warte_ereignis_max(5);
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "hinten", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: hinten },
    ProgrammEintrag { name: "karte", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: mit_karte },
    ProgrammEintrag { name: "ohne", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: ohne_karte },
];

/// Mitte der Karte, bis sie `farbe` zeigt.
fn bis_mitte(schirm: &mut Schirm, farbe: u32, was: &str) {
    let soll = kern::grafik::von565(kern::grafik::zu565(farbe));
    let bis = Instant::now() + Duration::from_secs(20);
    let mut ist = 0;
    while Instant::now() < bis {
        if let Some(i) = schirm.aktualisieren().unwrap() {
            ist = kern::grafik::von565(schirm.puffer[i].px[160 * 640 + 300]);
        }
        if ist == soll {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("{was}: {ist:06x} statt {soll:06x}");
}

/// Kachel für Kachel ausgegeben sieht der Schirm aus wie in einem Stück.
/// (Bis 25.12. zeigte dabei jede Kachel, was von den Karten in die erste
/// gehörte: Die Übersicht zerfiel, während die Fenster fuhren.)
fn kacheln_wie_ganz(m: Mass) {
    let (kw, kh) = kachel();
    let mut stueck = Puffer::fuer_display(kw as usize, kh as usize, 0);
    let mut fb = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
    Kachelschirm::<1>::default().aktualisieren(0, &mut |a| {
        for i in 0..a.anzahl() {
            let g = m.clip(a.stueck(i));
            a.zeichnen(i, &mut stueck);
            let (gw, kw, b) = (fb.gw(), stueck.gw(), (g.x1 - g.x0) as usize);
            for y in 0..(g.y1 - g.y0) as usize {
                fb.px[(g.y0 as usize + y) * gw + g.x0 as usize..][..b].copy_from_slice(&stueck.px[y * kw..][..b]);
            }
        }
    });
    let (b, _, ganz) = sys::foto();
    let voll = kern::grafik::von565(kern::grafik::zu565(HINTEN));
    assert!(ganz.iter().filter(|&&p| p == voll).count() > 200 * 120 / 2, "{m:?}: die Karte fehlt");
    if let Some(i) = (0..ganz.len()).find(|&i| ganz[i] != kern::grafik::von565(fb.px[i])) {
        panic!("{m:?}: bei {:?} steht {:06x} statt {:06x}", (i % b, i / b), kern::grafik::von565(fb.px[i]), ganz[i]);
    }
}

fn ganz_weg(pid: u32) {
    while kern::liste().iter().any(|p| p.pid == pid) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn karte_geht_mit_ihrem_fenster() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    kern::fenster::bildschirm(640, 360);
    BEWEGUNG.store(false, SeqCst);
    let mut schirm = Schirm::default();
    let slot = |pid: u32| sys::fenster_liste().iter().find(|f| f.pid == pid).map(|f| f.slot);

    let hinten = kern::starte_name("hinten").unwrap();
    bis_mitte(&mut schirm, HINTEN, "hinteres Fenster");
    GEZEIGT.store(slot(hinten).unwrap(), SeqCst);
    let mut platz = usize::MAX;
    for runde in 0..3 {
        let karte = kern::starte_name("karte").unwrap();
        bis_mitte(&mut schirm, HINTEN, "Karte über dem vorderen Fenster");
        while slot(karte).is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        bis_mitte(&mut schirm, HINTEN, "Karte");
        platz = slot(karte).unwrap();
        kern::beende(karte);
        ganz_weg(karte);
        let ohne = kern::starte_name("ohne").unwrap();
        bis_mitte(&mut schirm, VORN, "Fenster am selben Platz, ohne Karte");
        assert_eq!(slot(ohne), Some(platz), "Runde {runde}: Das neue Fenster soll denselben Platz bekommen");
        let voll = sys::foto().2;
        assert_eq!(voll[160 * 640 + 300], kern::grafik::von565(kern::grafik::zu565(VORN)));
        kern::beende(ohne);
        ganz_weg(ohne);
        bis_mitte(&mut schirm, HINTEN, "wieder das hintere");
    }
    assert_ne!(platz, usize::MAX);

    // Das gezeigte Programm endet: Seine Karte verschwindet vom Schirm
    let karte = kern::starte_name("karte").unwrap();
    while slot(karte).is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(50));
    bis_mitte(&mut schirm, HINTEN, "Karte");
    kern::beende(hinten);
    bis_mitte(&mut schirm, VORN, "ohne die Karte eines beendeten Programms");
    kern::beende(karte);
    ganz_weg(karte);

    for (m, h) in [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)] {
        mass::display_setzen(m);
        kern::fenster::bildschirm(640, h);
        let hinten = kern::starte_name("hinten").unwrap();
        while slot(hinten).is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        GEZEIGT.store(slot(hinten).unwrap(), SeqCst);
        KARTE_DA.store(false, SeqCst);
        let karte = kern::starte_name("karte").unwrap();
        while !KARTE_DA.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        kacheln_wie_ganz(m);
        for p in [karte, hinten] {
            kern::beende(p);
            ganz_weg(p);
        }
    }
}
