//! Q2.3: Ein Klick geht nicht verloren, wenn das Programm zwischen Drücken
//! und Loslassen neu zeichnet (12.1 löscht seine Knöpfe, sie kommen erst
//! danach wieder). Am Board verlor die Taskleiste so beim schnellen Auf und
//! Zu des Startmenüs 2 von 20 Tipps. Der Kern prüft beim Loslassen das
//! Rechteck des gedrückten Knopfs, nicht die Knopfliste von jetzt.
use core::sync::atomic::{AtomicU32, Ordering};
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// 1 = jetzt neu zeichnen und die Knöpfe 200 ms weglassen, 2 = ebenso 1 s
static NEU: AtomicU32 = AtomicU32::new(0);
/// Anzahl angekommener Klicks auf Knopf 7
static KLICKS: AtomicU32 = AtomicU32::new(0);

fn programm() {
    let zeichnen = || {
        sys::neuzeichnen(1);
        sys::fenster(100 << 16 | 199, 100 << 16 | 99, 0x01_FFFFFF, 0, None);
        sys::knopf(20 << 16 | 99, 20 << 16 | 39, 7, 0x3A7AC0);
        sys::neuzeichnen(2);
    };
    zeichnen();
    sys::maske(0x07);
    loop {
        let neu = NEU.swap(0, Ordering::SeqCst);
        if neu != 0 {
            // Neuzeichnen beginnt: Knöpfe weg, erst nach 200 ms (1 s) wieder da
            sys::neuzeichnen(1);
            std::thread::sleep(Duration::from_millis(if neu == 1 { 200 } else { 1000 }));
            sys::knopf(20 << 16 | 99, 20 << 16 | 39, 7, 0x3A7AC0);
            sys::neuzeichnen(2);
        }
        if sys::warte_ereignis_max(1) == 3 && sys::knopf_id() >> 8 == 7 {
            KLICKS.fetch_add(1, Ordering::SeqCst);
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "knopf", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: programm }];

#[test]
fn klick_waehrend_neuzeichnen_kommt_an() {
    kern::init(&kern::PC, P);
    kern::fenster::bildschirm(640, 360);
    let pid = kern::starte_name("knopf").unwrap();
    let t = Instant::now();
    while !sys::fenster_liste().iter().any(|f| f.pid == pid) {
        assert!(t.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(200));
    // Knopf in Fenster 100,100 bei 20..120 / 20..60 → Mitte 170, 140
    let (x, y) = (170, 140);
    // 1) normaler Klick
    sys::eingabe::maus(x, y, 1);
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(KLICKS.load(Ordering::SeqCst), 1, "normaler Klick");
    // 2) drücken, Programm zeichnet neu (Knöpfe weg), loslassen währenddessen
    sys::eingabe::maus(x, y, 1);
    NEU.store(1, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(KLICKS.load(Ordering::SeqCst), 2, "Klick während des Neuzeichnens kommt an");
    // 2b) drücken, während das Programm neu zeichnet (Knöpfe gerade weg),
    // loslassen danach
    NEU.store(1, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(300));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(KLICKS.load(Ordering::SeqCst), 3, "Druck während des Neuzeichnens kommt an");
    // 3) losgelassen ausserhalb des Knopfs: kein Klick
    sys::eingabe::maus(x, y, 1);
    sys::eingabe::maus(x + 150, y, 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(KLICKS.load(Ordering::SeqCst), 3, "ausserhalb losgelassen: kein Klick");
    // 4) Review Q2: die alten Knöpfe gelten nur während der Haltezeit
    // (400 ms) – ein Druck 600 ms nach Beginn trifft keinen alten Knopf mehr
    NEU.store(2, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(600));
    sys::eingabe::maus(x, y, 1);
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(KLICKS.load(Ordering::SeqCst), 3, "nach der Haltezeit kein alter Knopf");
    // danach ist der neue Knopf da: Klick kommt an
    sys::eingabe::maus(x, y, 1);
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(KLICKS.load(Ordering::SeqCst), 4, "neuer Knopf nach dem Neuzeichnen");
}
