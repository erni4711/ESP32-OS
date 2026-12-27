//! Eine Berührung, auf die ein Programm nichts zeigt, ist erledigt, sobald es
//! wieder wartet: Was es danach zeichnet (die Uhr), ist keine späte Antwort.
//! Solange es noch rechnet oder zeichnet, steht die Antwort aus.
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use kern::kacheln::Kachelschirm;
use kern::{KernAlloc, ProgrammEintrag, fenster, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Was das Programm auf eine Berührung tut: 0 nichts, 1 lange rechnen,
/// 2 danach zeichnen
static ART: AtomicU32 = AtomicU32::new(0);
static MALT: AtomicU32 = AtomicU32::new(0);

fn programm() {
    sys::maske(1 | 4 | 32);
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(40 << 16 | 399, 40 << 16 | 249, 0x33_DDEEFF, 0, Some("Probe"));
                sys::neuzeichnen(2);
            }
            6 => {
                sys::maus(2);
                let art = ART.load(SeqCst);
                if art > 0 {
                    std::thread::sleep(Duration::from_millis(120));
                }
                if art == 2 {
                    sys::rechteck(20 << 16 | 60, 50 << 16 | 50, MALT.fetch_add(1, SeqCst) * 0x20 + 0x40);
                }
            }
            _ => {}
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "probe", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: programm }];

#[test]
fn was_nichts_bewirkt_ist_erledigt() {
    kern::init(&kern::PC, P);
    fenster::bildschirm(640, 384);
    kern::starte_name("probe").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let mut schirm = Kachelschirm::<1>::default();
    schirm.aktualisieren(0, &mut |_| ());
    let ohne = || fenster::mit_welt(|w| w.ohne_antwort());
    let mut x = 200;
    let mut beruehren = |art: u32| {
        ART.store(art, SeqCst);
        x += 3;
        sys::eingabe::aufgesetzt(x, 200);
        sys::eingabe::maus(x, 200, 1);
        sys::eingabe::maus(x, 200, 0);
        ohne()
    };
    let bis = |soll: bool, ms: u64| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            if ohne() == soll {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    };
    // (ist das Programm schneller, ist die Berührung hier schon erledigt)
    beruehren(0);
    assert!(bis(true, 2000), "nichts zu tun, und doch steht eine Antwort aus");
    assert!(!beruehren(1));
    std::thread::sleep(Duration::from_millis(40));
    assert!(!ohne(), "rechnet noch");
    assert!(bis(true, 3000));
    assert!(!beruehren(2));
    let t = Instant::now();
    while MALT.load(SeqCst) == 0 && t.elapsed() < Duration::from_secs(3) {
        assert!(!ohne(), "zeichnet erst noch");
        std::thread::sleep(Duration::from_millis(2));
    }
    // gezeichnet, aber noch nicht gezeigt
    std::thread::sleep(Duration::from_millis(60));
    assert!(!ohne());
    schirm.aktualisieren(0, &mut |_| ());
    assert!(bis(true, 2000));
}
