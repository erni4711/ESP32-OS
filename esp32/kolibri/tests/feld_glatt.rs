//! Z97: Eingabefelder der eigenen Oberfläche in der glatten Schrift: Der
//! Cursor steht genau hinter dem getippten Text, ein Tipp setzt ihn vor das
//! getroffene Zeichen, langer Text rollt mit, und ein Passwort verrät weder
//! Zeichen noch Breiten. Kennt die glatte Schrift ein Zeichen nicht, bleibt es
//! bei der Pixelschrift.

use kern::glatt::{Stil, breite};
use kern::{KernAlloc, ProgrammEintrag, fenster::mit_welt, sys};
use kolibri::boxlib::{ED_HOCH, EditBox, edit_box_draw, edit_box_key, edit_box_mouse, edit_box_set_text, unicode_taste};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Auftrag: Text, Bits dazu, Tipp bei x (−1 = keiner)
static AUFTRAG: Mutex<Option<(String, u32, i32)>> = Mutex::new(None);
/// Ergebnis: Cursor x, Stelle, Versatz
static ERGEBNIS: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);
static TASTEN: AtomicU32 = AtomicU32::new(0);

const LINKS: i32 = 10;
const BREIT: i32 = 200;

fn programm() {
    loop {
        sys::warte_ereignis_max(1);
        let Some((text, bits, tipp)) = AUFTRAG.lock().unwrap().take() else { continue };
        let mut puffer = vec![0u8; 256];
        // SAFETY: Null ist für jedes Feld ein gültiger Wert.
        let mut feld: EditBox = unsafe { std::mem::zeroed() };
        (feld.width, feld.left, feld.top, feld.color, feld.text_color, feld.max) = (BREIT as u32, LINKS as u32, 10, 0xFFFFFF, 0x3000_0000, 255);
        feld.text = puffer.as_mut_ptr();
        feld.flags = ED_HOCH | 2 | bits;
        sys::fenster(20 << 16 | 299, 20 << 16 | 159, 0x33 << 24 | 0xFFFFFF, 0, Some("Feld"));
        // getippt, nicht gesetzt: so kommt es von der Bildschirmtastatur
        edit_box_set_text(&mut feld, b"");
        for c in text.chars() {
            edit_box_key(&mut feld, unicode_taste(c));
            TASTEN.fetch_add(1, SeqCst);
        }
        if tipp >= 0 {
            // Lage des Arbeitsbereichs: 5 Punkte Rahmen
            sys::eingabe::maus(20 + 5 + tipp, 20 + 48 + 25, 1);
            edit_box_mouse(&mut feld);
            sys::eingabe::maus(20 + 5 + tipp, 20 + 48 + 25, 0);
            edit_box_mouse(&mut feld);
        }
        edit_box_draw(&mut feld);
        *ERGEBNIS.lock().unwrap() = Some((feld.cl_curs_x, feld.pos, feld.offset));
    }
}

static PROGRAMME: [ProgrammEintrag; 1] = [ProgrammEintrag { name: "feld", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: programm }];

/// Feld füllen, danach (x, Stelle, Versatz) und sein Bild.
fn feld(text: &str, bits: u32, tipp: i32) -> ((i32, u32, u32), Vec<u16>) {
    *ERGEBNIS.lock().unwrap() = None;
    *AUFTRAG.lock().unwrap() = Some((text.into(), bits, tipp));
    let t = Instant::now();
    let e = loop {
        if let Some(e) = ERGEBNIS.lock().unwrap().take() {
            break e;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "{text}");
        std::thread::sleep(Duration::from_millis(2));
    };
    let px = mit_welt(|w| w.slots.iter().flatten().find_map(|f| f.fenster.as_ref()).map(|f| f.bild().px.clone())).unwrap();
    ((e.0 as i32 - LINKS - 12, e.1, e.2), px)
}

#[test]
fn eingabefeld_in_glatter_schrift() {
    kern::init(&kern::PC, &PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::starte_name("feld").unwrap();
    let b = |t: &str| breite(Stil::Text, t);
    // schmale und breite Buchstaben: der Cursor steht dahinter
    for t in ["", "illi", "WWW", "Grüsse aus Zürich"] {
        let ((x, stelle, _), _) = feld(t, 0, -1);
        assert_eq!((x, stelle as usize), (b(t), t.len()), "{t}");
    }
    // Tipp knapp links und rechts der Mitte des „W“ in „illiWilli“
    let vor = b("illi");
    let mitte = vor + b("W") / 2;
    for (x, stelle) in [(mitte - 2, 4), (mitte + 2, 5), (0, 0), (180, 9)] {
        let ((_, ist, _), _) = feld("illiWilli", 0, LINKS + 12 + x);
        assert_eq!(ist, stelle, "Tipp bei {x}");
    }
    // länger als das Feld: es rollt, der Cursor bleibt darin
    let lang = "Ein ziemlich langer Name für eine Datei";
    let ((x, stelle, versatz), _) = feld(lang, 0, -1);
    assert!(b(lang) > BREIT && versatz > 0 && stelle as usize == lang.len(), "{x} {versatz}");
    assert!((0..=BREIT - 24).contains(&x), "Cursor im Feld: {x}");
    // Passwort: gleich lang = gleiches Bild
    assert!(feld("iiiii", 1, -1).1 == feld("WWWWW", 1, -1).1, "Passwort verrät Breiten");
    assert!(feld("iiiii", 0, -1).1 != feld("WWWWW", 0, -1).1, "Gegenprobe");
    // Kyrillisch kennt nur die Pixelschrift: 8 Punkte je Zeichen
    assert_eq!(feld("Привет", 0, -1).0.0, 6 * 8);
}
