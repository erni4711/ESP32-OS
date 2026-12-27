//! Z81: Neue Fenster blenden ein: erst unsichtbar (bis das Programm fertig
//! gezeichnet hat), dann immer deckender, am Ende genau wie ohne Animation.

use kern::fenster::BEWEGUNG;
use kern::sys::{self, Schirm};
use kern::{KernAlloc, ProgrammEintrag, thema};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const FARBE: u32 = 0xF8_0000;

fn prog() {
    sys::pruefe_ereignis();
    sys::neuzeichnen(1);
    sys::fenster(50 << 16 | 299, 40 << 16 | 199, 0x33_000000 | FARBE, 0, Some("Neu"));
    // Zeichnen dauert: solange ist nichts zu sehen
    std::thread::sleep(Duration::from_millis(60));
    sys::rechteck(299, 199, FARBE);
    sys::neuzeichnen(2);
    loop {
        sys::warte_ereignis_max(5);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "neu", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

#[test]
fn fenster_blendet_ein() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    kern::fenster::bildschirm(640, 360);
    BEWEGUNG.store(true, SeqCst);
    let mut schirm = Schirm::default();
    schirm.aktualisieren().unwrap();
    let grund = sys::foto().2[200 * 640 + 200] >> 16;
    kern::starte_name("neu").unwrap();
    let (t, mut rot, mut bilder) = (Instant::now(), vec![grund], 0);
    while t.elapsed() < Duration::from_millis(900) {
        if let Some(i) = schirm.aktualisieren().unwrap() {
            bilder += 1;
            let r = kern::grafik::von565(schirm.puffer[i].px[200 * 640 + 200]) >> 16;
            if *rot.last().unwrap() != r {
                rot.push(r);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("{bilder} Bilder, Rot {rot:?}");
    assert!(rot.len() >= 4, "mehrere Stufen: {rot:?}");
    assert!(rot.windows(2).all(|p| p[0] < p[1]), "wird nur deckender: {rot:?}");
    assert!(*rot.last().unwrap() >= 0xF0, "am Ende ganz da: {rot:?}");
    // beide Puffer enden bei demselben Bild wie ohne Animation
    BEWEGUNG.store(false, SeqCst);
    let voll = sys::foto().2;
    for p in &schirm.puffer {
        let teil: Vec<u32> = p.px.iter().map(|&c| kern::grafik::von565(c)).collect();
        let anders = teil.iter().zip(&voll).filter(|(a, b)| a != b).count();
        assert_eq!(anders, 0, "Reste der Animation");
    }
}
