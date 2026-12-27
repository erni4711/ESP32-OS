//! Ein Programm ohne Texteingabe liest keine Tasten. Tippt jemand trotzdem
//! (Bildschirmtastatur aus der Taskleiste, USB-Tastatur, Fernbedienung), kam
//! das Ereignis „Taste“ endlos wieder: Es reagierte auf nichts mehr, nicht
//! einmal auf „Schliessen“.

use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static GEDRUECKT: AtomicU32 = AtomicU32::new(0);
static GELESEN: AtomicU32 = AtomicU32::new(0);

fn malen() {
    sys::neuzeichnen(1);
    sys::fenster(20 << 16 | 249, 20 << 16 | 199, 0x33_C0C0C0, 0, Some("Probe"));
    sys::knopf(20 << 16 | 80, 40 << 16 | 40, 7, 0xFFFFFF);
    sys::neuzeichnen(2);
}

fn taub() {
    loop {
        match sys::warte_ereignis() {
            1 => malen(),
            3 => {
                let _ = sys::knopf_id();
                GEDRUECKT.fetch_add(1, SeqCst);
            }
            _ => {}
        }
    }
}

/// Sieht mehrmals nach, bevor es liest: Das muss weiter gehen.
fn liest() {
    loop {
        match sys::warte_ereignis() {
            1 => malen(),
            2 => {
                for _ in 0..5 {
                    assert_eq!(sys::warte_ereignis(), 2);
                }
                GELESEN.store(GELESEN.load(SeqCst) * 10 + (sys::taste() >> 8 & 0xFF) - u32::from(b'0'), SeqCst);
            }
            _ => {}
        }
    }
}

static PROGRAMME: [ProgrammEintrag; 2] = [
    ProgrammEintrag { name: "taub", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: taub },
    ProgrammEintrag { name: "liest", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: liest },
];

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn tasten() {
    for c in b"1234" {
        sys::eingabe::taste(u32::from(*c) << 8);
    }
}

#[test]
fn tasten_halten_nichts_auf() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let steht = || kern::fenster::knopf_mitte("taub", 7).or_else(|| kern::fenster::knopf_mitte("liest", 7));
    let pid = kern::starte_name("taub").unwrap();
    bis(|| steht().is_some(), "Fenster");
    let (x, y) = steht().unwrap();
    assert!(kern::fenster::auf_knopf("taub", x, y) && !kern::fenster::auf_knopf("taub", x + 100, y), "Knopf an seiner Stelle");
    for runde in 1..=3 {
        tasten();
        sys::eingabe::maus(x, y, 1);
        std::thread::sleep(Duration::from_millis(40));
        sys::eingabe::maus(x, y, 0);
        bis(|| GEDRUECKT.load(SeqCst) == runde, "Knopf nach den Tasten");
    }
    kern::beende(pid);
    bis(|| steht().is_none(), "zu");
    kern::starte_name("liest").unwrap();
    bis(|| steht().is_some(), "zweites Fenster");
    std::thread::sleep(Duration::from_millis(100));
    tasten();
    bis(|| GELESEN.load(SeqCst) == 1234, "alle Tasten, in dieser Folge");
}
