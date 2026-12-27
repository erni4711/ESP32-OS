//! Z95: Zwischen 12.1 und 12.2 zeichnet ein Programm mit einem gemerkten
//! „Pinsel“ (`kern::pinsel`), ohne jedes Mal zur Fensterwelt zu gehen. Das
//! Bild muss dasselbe sein wie ohne ihn – auch wenn mitten darin ein anderes
//! Fenster sich ändert und der Pinsel dadurch ungültig wird. (Dabei ging
//! zuerst der eben gesetzte Malbereich verloren: angeschnittene Zeilen
//! standen unter dem Textfeld der Notizen.)
//!
//! Dazu die Knöpfe: gesammelt gemeldet, aber alle da, jeder einmal.

use kern::{KernAlloc, ProgrammEintrag, fenster::mit_welt, sys};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// 0 = nicht zwischen 12.1 und 12.2 (kein Pinsel), 1 = mit Pinsel, 2 = mit
/// Pinsel, den ein anderes Fenster ständig ungültig macht, 3 = zu langsam
static ART: AtomicU32 = AtomicU32::new(0);
static FERTIG: AtomicU32 = AtomicU32::new(u32::MAX);
static STOEREN: AtomicBool = AtomicBool::new(false);

fn fenster_def() {
    sys::fenster(20 << 16 | 399, 20 << 16 | 299, 0x33 << 24 | 0xFFFFFF, 0, Some("Bild"));
}

/// Ein anderes Fenster ändert sich (Lage, Stil).
fn stoerung(art: u32) {
    if art == 2 {
        STOEREN.store(true, SeqCst);
        while STOEREN.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    if art == 3 {
        std::thread::sleep(Duration::from_millis(70));
    }
}

fn bild() {
    loop {
        if sys::warte_ereignis_max(1) != 1 && FERTIG.load(SeqCst) == ART.load(SeqCst) {
            continue;
        }
        let art = ART.load(SeqCst);
        fenster_def();
        if art > 0 {
            sys::neuzeichnen(1);
        }
        sys::malen(|z| z.rechteck(0, 0, 390, 240, 0xE0E0E0));
        for i in 0..12i32 {
            stoerung(art);
            // eine rollende Liste: Zeilen ragen oben und unten hinaus
            sys::malbereich(Some((10, 30, 200, 100)));
            stoerung(art);
            sys::malen(|z| z.rechteck(12, 10 + i * 11, 100 + i * 9, 9, 0x203040 + i as u32 * 0x0A0503));
            sys::knopf(12 << 16 | 99, ((10 + i * 11) as u32) << 16 | 8, 0x4000_0000 | (100 + i as u32), 0);
            // noch einmal derselbe: zählt nicht doppelt
            sys::knopf(12 << 16 | 99, ((10 + i * 11) as u32) << 16 | 8, 0x4000_0000 | (100 + i as u32), 0);
            stoerung(art);
            sys::malbereich(None);
            sys::rechteck((220 + i as u32 * 8) << 16 | 5, 40 << 16 | (20 + i as u32), 0x8000_0000 >> 31 | 0x405060);
            sys::text(230 << 16 | (80 + i as u32 * 10), 0x3000_0000, b"Text", 4, 0);
        }
        stoerung(art);
        sys::knopf(300 << 16 | 40, 200 << 16 | 20, 7, 0x3070C0);
        if art > 0 {
            sys::neuzeichnen(2);
        }
        FERTIG.store(art, SeqCst);
    }
}

fn stoerer() {
    let mut n = 0;
    sys::fenster(450 << 16 | 150, 20 << 16 | 100, 0x33 << 24 | 0xFFFFFF, 0, Some("Unruhe"));
    loop {
        if STOEREN.load(SeqCst) {
            n = (n + 1) % 20;
            sys::fenster_bewegen(440 + n, 30, 150, 100);
            STOEREN.store(false, SeqCst);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

static PROGRAMME: [ProgrammEintrag; 2] =
    [ProgrammEintrag { name: "bild", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: bild }, ProgrammEintrag { name: "stoerer", heap_kb: 256, bild_kb: 0, stapel_kb: 64, start: stoerer }];

#[test]
fn mit_pinsel_dasselbe_bild() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::starte_name("stoerer").unwrap();
    let pid = kern::starte_name("bild").unwrap();
    let stand = |art: u32| {
        ART.store(art, SeqCst);
        let t = Instant::now();
        while FERTIG.load(SeqCst) != art {
            assert!(t.elapsed() < Duration::from_secs(20), "Art {art}");
            std::thread::sleep(Duration::from_millis(5));
        }
        mit_welt(|w| {
            let f = w.slots.iter().flatten().find(|f| f.pid == pid).and_then(|f| f.fenster.as_ref()).expect("Fenster");
            let mut k: Vec<_> = f.knoepfe.iter().filter(|k| !k.system).map(|k| (k.id, k.x, k.y, k.w, k.h)).collect();
            k.sort();
            // (der Schatten um die Titelleiste hängt nicht vom Programm ab)
            (f.bild().px.clone(), k)
        })
    };
    let (ohne, knoepfe) = stand(0);
    // die Zeilen ragen wirklich hinaus, sonst prüfte das nichts
    assert_eq!(knoepfe.len(), 13);
    for art in [1, 2, 3, 0, 2, 1] {
        let (px, k) = stand(art);
        assert_eq!(k, knoepfe, "Knöpfe, Art {art}");
        let anders = px.iter().zip(&ohne).filter(|(a, b)| a != b).count();
        assert_eq!(anders, 0, "Art {art}: {anders} Punkte anders");
    }
}
