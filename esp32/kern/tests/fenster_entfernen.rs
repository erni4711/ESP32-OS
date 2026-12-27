//! Extremtest 7.12. (Guition): der Browser sicherte nach dem
//! Schliessen-Knopf noch bis zu 4,7 s Verlauf und Cookies; so lange stand
//! sein Fenster, und der nächste Tipp – gemeint für das Fenster dahinter –
//! traf wieder den Browser. `sys::fenster_entfernen` nimmt das eigene Fenster
//! sofort vom Schirm, der Faden läuft weiter.
//!
//! Geprüft: zwei gleich grosse Fenster übereinander. Kreuz des vorderen
//! antippen → es ist sofort weg (Fensterliste), sein Prozess sichert noch;
//! der zweite Tipp an derselben Stelle schliesst das hintere.

use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static HINTEN_ZU: AtomicBool = AtomicBool::new(false);
static VORNE_FERTIG: AtomicBool = AtomicBool::new(false);
static VORNE_WEITER: AtomicBool = AtomicBool::new(false);

fn fenster_def(titel: &str) {
    sys::fenster(20 << 16 | 299, 20 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some(titel));
}

/// Wartet auf den Schliessen-Knopf.
fn hinten() {
    fenster_def("Hinten");
    loop {
        match sys::warte_ereignis() {
            1 => fenster_def("Hinten"),
            3 if sys::knopf_id() >> 8 == 1 => {
                HINTEN_ZU.store(true, Ordering::SeqCst);
                return;
            }
            _ => {}
        }
    }
}

/// Schliessen-Knopf: Fenster weg, dann „sichern“ (bis der Test es freigibt).
fn vorne() {
    fenster_def("Vorne");
    loop {
        match sys::warte_ereignis() {
            1 => fenster_def("Vorne"),
            3 if sys::knopf_id() >> 8 == 1 => break,
            _ => {}
        }
    }
    sys::fenster_entfernen();
    while !VORNE_WEITER.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    VORNE_FERTIG.store(true, Ordering::SeqCst);
}

static PROGRAMME: [ProgrammEintrag; 2] = [
    ProgrammEintrag { name: "hinten", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: hinten },
    ProgrammEintrag { name: "vorne", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: vorne },
];

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn fenster(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == titel)
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name)
}

/// Bildschirmlage des Schliessen-Knopfs des Fensters `titel`.
fn kreuz(titel: &str) -> (i32, i32) {
    kern::fenster::mit_welt(|w| {
        w.slots
            .iter()
            .flatten()
            .filter_map(|z| z.fenster.as_ref())
            .find(|f| f.titel == titel)
            .and_then(|f| f.knoepfe.iter().find(|k| k.system && k.id == 1).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)))
    })
    .expect("Kreuz")
}

fn tippen((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(30));
    sys::eingabe::maus(x, y, 0);
}

#[test]
fn fenster_sofort_weg_faden_laeuft_weiter() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::starte_name("hinten").unwrap();
    bis(|| fenster("Hinten"), "Fenster Hinten");
    kern::starte_name("vorne").unwrap();
    bis(|| fenster("Vorne"), "Fenster Vorne");
    let k = kreuz("Vorne");
    assert_eq!(k, kreuz("Hinten"), "beide Kreuze an derselben Stelle");

    tippen(k);
    bis(|| !fenster("Vorne"), "Fenster Vorne sofort weg");
    assert!(laeuft("vorne"), "Vorne sichert noch (Faden läuft weiter)");
    assert!(!VORNE_FERTIG.load(Ordering::SeqCst));
    assert!(fenster("Hinten"), "Hinten bleibt");

    // der nächste Tipp gilt dem Fenster dahinter
    tippen(k);
    bis(|| HINTEN_ZU.load(Ordering::SeqCst), "Hinten geschlossen");
    assert!(laeuft("vorne"), "Vorne sichert immer noch");

    VORNE_WEITER.store(true, Ordering::SeqCst);
    bis(
        || {
            kern::aufraeumen();
            !laeuft("vorne") && !laeuft("hinten")
        },
        "beide Prozesse zu Ende",
    );
    assert!(VORNE_FERTIG.load(Ordering::SeqCst));
    assert!(kern::neue_abstuerze().is_empty());
}
