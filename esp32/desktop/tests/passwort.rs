//! Passwörter (PC, 640×360): Beim Öffnen steht schon eines da; Regler,
//! Schalter und Knöpfe per Finger, „Kopieren“ meldet sich im Knopf.

use desktop::gesten::Gesten;
use desktop::passwort::{ARTEN, K_ART, K_KOPIEREN, K_NEU, MAX, MIN, regler_lage};
use desktop::ui;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn ziehen(&mut self, von: (i32, i32), nach: (i32, i32)) {
        for i in 0..=8 {
            let p = (von.0 + (nach.0 - von.0) * i / 8, von.1 + (nach.1 - von.1) * i / 8);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 20;
            std::thread::sleep(Duration::from_millis(30));
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(200));
    }

    fn knopf(&mut self, id: u32) {
        let p = ui::knopf_holen("passwordgen", id).unwrap_or_else(|| panic!("kein Knopf {id}"));
        self.ziehen(p, p);
    }

    /// Kopieren und lesen, was in der Zwischenablage liegt.
    fn passwort(&mut self) -> String {
        sys::ablage_text_setzen("");
        self.knopf(K_KOPIEREN);
        bis(|| sys::ablage_text().is_some_and(|t| !t.is_empty()), "kopiert");
        sys::ablage_text().unwrap()
    }
}

#[test]
fn passwort_per_finger() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::starte_name("@taskbar").unwrap();
    // (ein Fenster, das die Arbeitsfläche füllt, muss sie schon kennen)
    bis(|| kern::fenster::mit_welt(|w| w.arbeitsflaeche.3 + 1 < kern::fenster::hoehe()), "Taskleiste hat ihren Platz");
    kern::starte_name("passwordgen").unwrap();
    bis(|| ui::knopf_mitte("passwordgen", K_KOPIEREN).is_some(), "Fenster");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let hat = |p: &str, i: usize| p.contains(|c| ARTEN[i].1.contains(c));

    // gleich eines da, mit jeder Art
    let p = f.passwort();
    assert_eq!((p.chars().count(), (0..4).all(|i| hat(&p, i))), (16, true), "{p}");
    foto("passwort_kopiert");
    std::thread::sleep(Duration::from_millis(2200));
    foto("passwort");
    assert_eq!(f.passwort(), p, "Kopieren ändert nichts");
    f.knopf(K_NEU);
    assert_ne!(f.passwort(), p);

    // Unter dem Finger leuchtet die ganze Karte des Schalters, kein Kasten
    // darin (sie ist 140 breit)
    let (x, y) = ui::knopf_mitte("passwordgen", K_ART).unwrap();
    let still = sys::foto();
    sys::eingabe::leuchten(Some((x, y)));
    let da = sys::foto().2;
    let anders: Vec<i32> = (0..still.0 as i32).filter(|&x| da[y as usize * still.0 + x as usize] != still.2[y as usize * still.0 + x as usize]).collect();
    assert_eq!(anders.last().unwrap() - anders[0], 139, "{anders:?}");
    sys::eingabe::leuchten(None);

    // ohne Sonderzeichen
    f.knopf(K_ART + 3);
    let p = f.passwort();
    assert!(!hat(&p, 3) && (0..3).all(|i| hat(&p, i)), "{p}");
    // der letzte Schalter bleibt an
    for i in [0, 1, 2] {
        f.knopf(K_ART + i);
    }
    let p = f.passwort();
    assert!(p.len() == 16 && p.chars().all(|c| ARTEN[2].1.contains(c)), "{p}");
    for i in [0, 1, 3] {
        f.knopf(K_ART + i);
    }

    // Länge: bis an beide Enden
    let (kx, ky) = ui::knopf_mitte("passwordgen", K_NEU).unwrap();
    let (rx, ry, rw, rh) = regler_lage();
    // (Knopf „Neu erzeugen“: Mitte bei 155, 218 im Fenster)
    let (ox, oy) = (kx - 155, ky - 218);
    let bei = |x: i32| (ox + rx + x, oy + ry + rh / 2);
    f.ziehen(bei(rw / 3), bei(rw - 2));
    let p = f.passwort();
    assert_eq!(p.chars().count(), MAX, "{p}");
    foto("passwort_lang");
    f.ziehen(bei(rw - 20), bei(2));
    let p = f.passwort();
    assert_eq!((p.chars().count(), (0..4).all(|i| hat(&p, i))), (MIN, true), "{p}");
}
