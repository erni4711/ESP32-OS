//! Z81: Übergänge. Nach einem Tipp blendet das alte Bild ins neue über, und
//! ein geschlossenes Fenster verschwindet nach und nach. Danach steht in
//! beiden Puffern genau das Bild ohne Animation, und der Speicher ist frei.

use kern::fenster::{self, BEWEGUNG};
use kern::grafik::Puffer;
use kern::sys::{self, Schirm};
use kern::{KernAlloc, ProgrammEintrag, thema};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const BLAU: u32 = 0x00_00F8;
const ROT: u32 = 0xF8_0000;

/// So lange malt das Programm nach Funktion 0 (ms).
static PAUSE: AtomicU64 = AtomicU64::new(40);
/// Es ist gerade dabei.
static MALT: AtomicBool = AtomicBool::new(false);

fn prog() {
    let mut farbe = BLAU;
    let mut art = 1;
    loop {
        match std::mem::replace(&mut art, 0) {
            0 => art = sys::warte_ereignis(),
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(50 << 16 | 299, 40 << 16 | 199, 0x33_000000 | farbe, 0, Some("Wechsel"));
                // halb fertig: darf nie zu sehen sein
                sys::rechteck(299, 199, 0x00_F800);
                MALT.store(true, SeqCst);
                std::thread::sleep(Duration::from_millis(PAUSE.load(SeqCst)));
                sys::rechteck(299, 199, farbe);
                sys::knopf(100 << 16 | 80, 100 << 16 | 40, 7 | 0x4000_0000, 0);
                sys::neuzeichnen(2);
            }
            3 => {
                if sys::knopf_id() >> 8 == 1 {
                    return;
                }
                farbe = if farbe == BLAU { ROT } else { BLAU };
                art = 1;
            }
            _ => {}
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "wechsel", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

/// Farbe an einer Stelle im Fenster über die Zeit (ohne Wiederholungen).
fn verlauf(schirm: &mut Schirm, ms: u64) -> Vec<u32> {
    let (t, mut v) = (Instant::now(), Vec::new());
    while t.elapsed() < Duration::from_millis(ms) {
        if let Some(i) = schirm.aktualisieren().unwrap() {
            // Z123: in Streifen genau dasselbe wie am Stück
            let (mut ganz, mut streifen) = (Puffer::neu(640, 360, 1), Puffer::neu(640, 360, 2));
            fenster::mit_welt(|w| {
                w.komponieren(&mut ganz);
                w.komponieren_streifen(&mut streifen, 0);
            });
            assert!(ganz.px == streifen.px, "Streifen passen nicht zusammen");
            let c = kern::grafik::von565(schirm.puffer[i].px[100 * 640 + 250]);
            if v.last() != Some(&c) {
                v.push(c);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    v
}

fn puffer_wie_ohne(schirm: &Schirm) {
    BEWEGUNG.store(false, SeqCst);
    let voll = sys::foto().2;
    BEWEGUNG.store(true, SeqCst);
    for p in &schirm.puffer {
        let anders = p.px.iter().zip(&voll).filter(|&(&a, &b)| kern::grafik::von565(a) != b).count();
        assert_eq!(anders, 0, "Reste des Übergangs");
    }
}

fn tippen(knopf: u32) {
    let (x, y) = fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().find_map(|f| f.fenster.as_ref()).unwrap();
        let k = f.knoepfe.iter().find(|k| k.id == knopf).unwrap();
        (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
    });
    for tasten in [0, 1, 0] {
        sys::eingabe::maus(x, y, tasten);
    }
}

#[test]
fn uebergaenge() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    fenster::bildschirm(640, 360);
    BEWEGUNG.store(true, SeqCst);
    let mut schirm = Schirm::default();
    schirm.aktualisieren().unwrap();
    let vorher = kern::sys::foto().2;
    kern::starte_name("wechsel").unwrap();
    verlauf(&mut schirm, 900);

    // Seite wechseln: von Blau nach Rot, ohne das halb fertige Grün
    tippen(7);
    let v = verlauf(&mut schirm, 700);
    println!("Wechsel {v:06X?}");
    let rot: Vec<u32> = v.iter().map(|c| c >> 16).collect();
    assert!(v.len() >= 3, "mehrere Stufen: {v:06X?}");
    assert!(rot.windows(2).all(|p| p[0] <= p[1]), "nur in eine Richtung: {v:06X?}");
    assert!(v.iter().all(|c| c >> 8 & 0xFF < 0x40), "halb fertiges Bild zu sehen: {v:06X?}");
    assert!(*rot.last().unwrap() >= 0xF0);
    puffer_wie_ohne(&schirm);

    // Schliessen: das Rot verschwindet nach und nach
    tippen(1);
    let v = verlauf(&mut schirm, 700);
    println!("Schliessen {v:06X?}");
    assert!(v.len() >= 3, "mehrere Stufen: {v:06X?}");
    puffer_wie_ohne(&schirm);
    let weg = kern::sys::foto().2.iter().zip(&vorher).filter(|(a, b)| a != b).count();
    assert_eq!(weg, 0, "Schirm wie vor dem Programm");

    // ohne Animationen: sofort
    BEWEGUNG.store(false, SeqCst);
    kern::starte_name("wechsel").unwrap();
    verlauf(&mut schirm, 300);
    tippen(7);
    let v = verlauf(&mut schirm, 400);
    println!("ohne {v:06X?}");
    assert!(v.len() <= 2, "kein Übergang: {v:06X?}");

    // Gleich nach dem Tipp zieht jemand das Fenster weg, und das Programm malt
    // noch: Das alte Bild geht mit, statt an der alten Stelle zu verblassen
    BEWEGUNG.store(true, SeqCst);
    verlauf(&mut schirm, 100);
    let punkt = |schirm: &Schirm, i: usize, x: usize, y: usize| kern::grafik::von565(schirm.puffer[i].px[y * 640 + x]);
    let alt = kern::sys::foto().2[225 * 640 + 335];
    PAUSE.store(250, SeqCst);
    MALT.store(false, SeqCst);
    tippen(7);
    let t = Instant::now();
    while !MALT.load(SeqCst) {
        assert!(t.elapsed() < Duration::from_secs(5), "malt nicht");
        std::thread::sleep(Duration::from_millis(1));
    }
    let s = fenster::mit_welt(|w| w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.fenster.is_some()))).unwrap();
    sys::eingabe::greifen(s);
    sys::eingabe::verschieben(s, 40, 30);
    let (t, mut fehler) = (Instant::now(), Vec::new());
    let mut bilder = 0;
    while t.elapsed() < Duration::from_millis(700) {
        if let Some(i) = schirm.aktualisieren().unwrap() {
            bilder += 1;
            if bilder == 1 {
                // neben der rechten unteren Ecke, und nichts blieb liegen
                let mut ganz = Puffer::neu(640, 360, 1);
                fenster::mit_welt(|w| w.komponieren(&mut ganz));
                let reste = schirm.puffer[i].px.iter().zip(&ganz.px).filter(|(a, b)| a != b).count();
                println!("gezogen nach {:?}: {:06X} statt {alt:06X}, {reste} Reste", t.elapsed(), punkt(&schirm, i, 375, 255));
                if punkt(&schirm, i, 375, 255) != alt || reste > 0 {
                    fehler.push(format!("altes Bild am neuen Ort: {:06X} statt {alt:06X}, {reste} Reste", punkt(&schirm, i, 375, 255)));
                }
                sys::eingabe::verschieben_ende();
            }
            // nur in der alten Lage
            let c = punkt(&schirm, i, 60, 120);
            if c != vorher[120 * 640 + 60] {
                fehler.push(format!("nach {:?} an der alten Stelle {c:06X}", t.elapsed()));
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(bilder > 0 && fehler.is_empty(), "{bilder} Bilder: {fehler:#?}");
    puffer_wie_ohne(&schirm);
}
