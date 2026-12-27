//! Das Startmenü geht auf, während die Bildschirmtastatur offen ist: Sie geht
//! dabei zu und darf danach nicht mehr durch sein Glas scheinen.
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Will das Formular die Tastatur?
static FELD: AtomicBool = AtomicBool::new(true);

fn formular() {
    let mut war = false;
    loop {
        if sys::warte_ereignis_max(5) == 1 {
            sys::neuzeichnen(1);
            sys::fenster(20 << 16 | 599, 10 << 16 | 200, 0x33 << 24 | 0xF0F0F0, 0, Some("Formular"));
            sys::neuzeichnen(2);
            sys::textfeld_lage(10, 10, 300, 20);
        }
        let soll = FELD.load(Relaxed);
        if core::mem::replace(&mut war, soll) != soll {
            sys::textfeld_fokus(soll);
        }
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "formular", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: formular },
    ProgrammEintrag { name: "@tastatur", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::tastatur::dienst },
    ProgrammEintrag { name: "@taskbar", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: desktop::leiste::taskbar },
    ProgrammEintrag { name: "@menu", heap_kb: 2048, bild_kb: 0, stapel_kb: 256, start: desktop::startmenue::menu },
];

#[track_caller]
fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn zu_sehen(name: &str) -> bool {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == name && f.fenster.as_ref().is_some_and(|f| !f.minimiert))))
}

/// Das offene Menü samt Rand, wenn es ruhig steht.
fn menue() -> Vec<u32> {
    let pid = kern::starte_name("@menu").unwrap();
    bis(|| zu_sehen("@menu") && !zu_sehen("@tastatur"), "nur das Menü");
    std::thread::sleep(Duration::from_millis(2000));
    let (w, _, px) = sys::foto();
    kern::beende(pid);
    bis(|| !zu_sehen("@menu"), "Menü zu");
    px[..w * 312].to_vec()
}

#[test]
fn tastatur_scheint_nicht_durch() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    for n in ["@taskbar", "@tastatur", "formular"] {
        kern::starte_name(n).unwrap();
    }
    bis(|| zu_sehen("@tastatur"), "Tastatur");
    std::thread::sleep(Duration::from_millis(500));
    let ueber_tastatur = menue();
    FELD.store(false, Relaxed);
    std::thread::sleep(Duration::from_millis(500));
    bis(|| !zu_sehen("@tastatur"), "Tastatur zu");
    kern::glas::gemerktes_weg();
    let ohne = menue();
    // (kleine Unterschiede: Das Formular ist nicht mehr aktiv, sein Schatten
    // schwächer)
    let anders = ueber_tastatur.iter().zip(&ohne).filter(|(a, b)| (0..3).any(|k| (*a >> (8 * k) & 255).abs_diff(*b >> (8 * k) & 255) > 48)).count();
    assert_eq!(anders, 0, "Punkte anders als ohne Tastatur");
}
