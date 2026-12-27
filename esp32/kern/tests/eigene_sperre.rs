//! Z95: Ein Programm zeichnet, ohne die Fensterwelt zu sperren. Vorher
//! standen so lange die Anzeige, der Finger und alle anderen Programme still
//! (am Board bis 99 ms) – die Oberfläche ruckelte.
//!
//! Geprüft: Während „Langsam“ 700 ms lang malt, kommen Finger, Anzeige und
//! ein zweites Programm sofort durch; ein Wechsel des aktiven Fensters in
//! dieser Zeit wartet nicht, der Rahmen stimmt danach trotzdem. Danach
//! zeichnen, verschieben, verkleinern und schliessen viele zugleich – nichts
//! verklemmt sich.

use kern::fenster::{self, mit_welt};
use kern::{KernAlloc, ProgrammEintrag, sys, vorschau};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const ROT: u32 = 0xF80000;
static MALT: AtomicBool = AtomicBool::new(false);
static FLINK: AtomicU32 = AtomicU32::new(0);
static LAUT: AtomicU32 = AtomicU32::new(0);
static ANZEIGE: AtomicU32 = AtomicU32::new(0);
static BILDER: AtomicU32 = AtomicU32::new(0);

fn fenster_def(x: u32, titel: &str) {
    sys::fenster(x << 16 | 249, 20 << 16 | 199, 0x33 << 24 | 0xFFFFFF, 0, Some(titel));
}

/// Malt nach dem Anlegen einmal sehr langsam.
fn langsam() {
    let mut erst = true;
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                fenster_def(10, "Langsam");
                sys::malen(|z| {
                    if std::mem::take(&mut erst) {
                        MALT.store(true, SeqCst);
                        std::thread::sleep(Duration::from_millis(700));
                    }
                    z.rechteck(0, 0, 100, 60, ROT);
                });
                MALT.store(false, SeqCst);
                sys::neuzeichnen(2);
            }
            3 if sys::knopf_id() >> 8 == 1 => return,
            _ => {}
        }
    }
}

/// Malt alle 5 ms etwas Kleines.
fn flink() {
    fenster_def(330, "Flink");
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            fenster_def(330, "Flink");
        }
        sys::malen(|z| z.rechteck(4, 4, 20, 20, FLINK.load(SeqCst)));
        FLINK.fetch_add(1, SeqCst);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Zeichnet ununterbrochen, mal das ganze Fenster, mal wenig, verschiebt es,
/// und endet nach einer Weile von selbst.
fn unruhig() {
    let mut r = kern::eigene_pid().unwrap_or(1) * 7919;
    for n in 0..400u32 {
        r = r.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let v = (r >> 16) as i32;
        if n % 9 == 0 {
            sys::neuzeichnen(1);
            fenster_def((v % 300) as u32, "Unruhig");
            sys::malen(|z| z.rechteck(0, 0, 200, 100, r));
            sys::neuzeichnen(2);
        } else if n % 13 == 0 {
            sys::fenster_bewegen(v % 300, v / 300 % 100, 200 + v % 50, 150 + v % 40);
        } else {
            sys::malen(|z| z.rechteck(v % 100, v % 60, 40, 30, r));
            sys::rechteck(5 << 16 | 30, 5 << 16 | 30, r);
            sys::titel(if n % 2 == 0 { "Unruhig" } else { "Unruhig 2" });
        }
        LAUT.fetch_add(1, SeqCst);
    }
}

/// Zeigt wie die App-Übersicht alle anderen Fenster verkleinert.
fn uebersicht() {
    sys::fenster(639, 359, 0x01_000000, 0, None);
    loop {
        let slots: Vec<usize> = sys::fenster_liste().iter().map(|f| f.slot).collect();
        vorschau::malen(|z, m| {
            for (i, &slot) in slots.iter().enumerate() {
                m.bild(z, vorschau::Bild { slot, ziel: (i as i32 % 5 * 120, i as i32 / 5 * 90, 110, 80), r: 8, deckung: 32, glatt: true });
            }
        });
        BILDER.fetch_add(1, SeqCst);
        sys::warten(1);
    }
}

static PROGRAMME: [ProgrammEintrag; 4] = [
    ProgrammEintrag { name: "langsam", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: langsam },
    ProgrammEintrag { name: "flink", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: flink },
    ProgrammEintrag { name: "unruhig", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: unruhig },
    ProgrammEintrag { name: "uebersicht", heap_kb: 512, bild_kb: 0, stapel_kb: 64, start: uebersicht },
];

fn bis(sek: f32, was: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed().as_secs_f32() < sek, "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// `f` muss fertig sein, solange „Langsam“ noch malt.
fn sofort(was: &str, f: impl FnOnce()) {
    assert!(MALT.load(SeqCst), "{was}: malt nicht mehr");
    let t = Instant::now();
    f();
    let ms = t.elapsed().as_millis();
    assert!(MALT.load(SeqCst), "{was}: hat {ms} ms gewartet");
}

fn slot(titel: &str) -> usize {
    sys::fenster_liste().iter().find(|f| f.titel == titel).unwrap_or_else(|| panic!("{titel} fehlt")).slot
}

/// Ist der Rahmen so, wie ihn der Kern jetzt zeichnen würde?
fn rahmen_stimmt(slot: usize) -> bool {
    mit_welt(|w| {
        let (skin, farbe, aktiv) = (w.skin.clone(), w.farben[4], w.aktiv() == Some(slot));
        let f = w.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap();
        let ist = f.bild().clone();
        let mut soll = ist.clone();
        fenster::rahmen_zeichnen(f, &mut soll, &skin, aktiv);
        fenster::kopf_zeichnen(f, &mut soll, &skin, aktiv, farbe);
        ist.px == soll.px
    })
}

#[test]
fn zeichnen_haelt_niemanden_auf() {
    kern::init(&kern::PC, &PROGRAMME);
    fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let mut schirm = sys::Schirm::default();
    kern::starte_name("flink").unwrap();
    bis(5.0, "Flink malt", || FLINK.load(SeqCst) > 3);
    kern::starte_name("langsam").unwrap();
    bis(5.0, "Langsam malt", || MALT.load(SeqCst));

    sofort("Finger", || sys::eingabe::maus(500, 300, 0));
    sofort("Anzeige", || {
        schirm.aktualisieren().unwrap();
    });
    let vorher = FLINK.load(SeqCst);
    sofort("anderes Programm", || bis(1.0, "Flink malt weiter", || FLINK.load(SeqCst) > vorher + 3));
    // das andere Fenster wird aktiv: Langsam muss seinen Rahmen ändern
    let (l, f) = (slot("Langsam"), slot("Flink"));
    assert!(mit_welt(|w| w.aktiv() == Some(l)), "Langsam ist aktiv");
    sofort("Fensterwechsel", || mit_welt(|w| w.aktivieren(f)));
    assert!(mit_welt(|w| w.aktiv() == Some(f)), "Flink ist aktiv");
    bis(3.0, "Langsam fertig", || !MALT.load(SeqCst));
    bis(2.0, "Rahmen nachgeholt", || rahmen_stimmt(l) && rahmen_stimmt(f));
    // und zu sehen ist es auch
    bis(2.0, "rote Fläche", || {
        let (w, _, px) = sys::foto();
        px[(20 + 60) * w as usize + 10 + 30] & 0xFF_FFFF == ROT || px.iter().filter(|&&p| p & 0xF8_FCF8 == ROT).count() > 3000
    });

    // alle durcheinander: Anzeige und Finger laufen in eigenen Fäden
    std::thread::spawn(move || {
        loop {
            if schirm.aktualisieren().unwrap().is_some() {
                ANZEIGE.fetch_add(1, SeqCst);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    std::thread::spawn(|| {
        for i in 0u32.. {
            let (x, y) = ((i * 37 % 640) as i32, (i * 23 % 250) as i32);
            sys::eingabe::maus(x, y, u32::from(i % 4 == 0));
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    kern::starte_name("uebersicht").unwrap();
    for runde in 0..3 {
        let vor = (LAUT.load(SeqCst), ANZEIGE.load(SeqCst), BILDER.load(SeqCst));
        for _ in 0..4 {
            kern::starte_name("unruhig").unwrap();
        }
        bis(60.0, &format!("Runde {runde}: alle vier fertig"), || LAUT.load(SeqCst) >= vor.0 + 1600 && kern::liste().iter().all(|p| p.name != "unruhig"));
        assert!(ANZEIGE.load(SeqCst) > vor.1 && BILDER.load(SeqCst) > vor.2, "Anzeige und Übersicht liefen mit");
    }
}
