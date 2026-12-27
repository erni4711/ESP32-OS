//! H6-Nachweis (PC): In Spielen leuchtet das Feld unter dem Finger, sobald er
//! aufsetzt, und nur dieses. Wischt er weg, ist es wieder aus und nichts ist
//! gezogen.

use desktop::gesten::Gesten;
use desktop::{minenfeld, paare, schach, solitaer, sudoku, vier};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Was sich zwischen zwei Bildern geändert hat (x, y, w, h).
fn anders(a: &(usize, usize, Vec<u32>), b: &(usize, usize, Vec<u32>)) -> Option<(i32, i32, i32, i32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, -1, -1);
    for (i, _) in a.2.iter().zip(&b.2).enumerate().filter(|(_, (p, q))| p != q) {
        let (x, y) = ((i % a.0) as i32, (i / a.0) as i32);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    (x1 >= 0).then_some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

#[test]
fn feld_leuchtet_beim_aufsetzen() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_spielfelder_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nstyle=glass\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    desktop::konfig::stil_setzen(kern::thema::GLAS);
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // Programm, Fenster, Punkt im Arbeitsbereich, Grösse des Felds
    let z = vier::zelle();
    let sk = kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.skin.hoehe));
    let felder = [
        ("schach", (schach::FX, schach::FY), (22 + 4 * schach::zelle() + 9, 1 + 6 * schach::zelle() + 9), (schach::zelle(), schach::zelle())),
        ("sudoku", (sudoku::FX, sudoku::FY), (8 + 27 * 4 + 9, 2 + 27 * 3 + 9), (27, 27)),
        ("minenfeld", (minenfeld::FX, minenfeld::FY), (8 + 60, 4 + 60), (42, 43)),
        ("vier", (vier::FX, vier::FY), (12 + 2 * z + 9, 6 + 3 * z), (z, 6 * z)),
        ("paare", (paare::FX, paare::FY), (paare::BX + 20, paare::BY + 20), (paare::KW, paare::kh())),
        ("solitaer", (solitaer::FX, solitaer::FY), (426 + 10, 4 + 20), (solitaer::KW, 90)),
    ];
    for (name, o, p, (w, h)) in felder {
        let pid = kern::starte_name(name).unwrap();
        bis(|| sys::fenster_liste().iter().any(|f| f.pid == pid), name);
        std::thread::sleep(Duration::from_millis(900));
        let p = (o.0 + 5 + p.0, o.1 + sk + p.1);
        let ruhig = sys::foto();
        g.schritt(t, [Some(p), None]);
        let (x, y, fw, fh) = anders(&ruhig, &sys::foto()).unwrap_or_else(|| panic!("{name}: leuchtet beim Aufsetzen"));
        assert!(fw <= w && fh <= h && fw * 3 >= w && fh * 3 >= h, "{name}: nur dieses Feld ({x}, {y}, {fw}, {fh}) statt {w}x{h}");
        assert!(x <= p.0 && p.0 < x + fw && y <= p.1 && p.1 < y + fh, "{name}: unter dem Finger");
        for i in 1..=3 {
            g.schritt(t + 16 * i, [Some((p.0, p.1 + 12 * i as i32)), None]);
        }
        g.schritt(t + 64, [None, None]);
        t += 1000;
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(anders(&ruhig, &sys::foto()).filter(|a| a.2 * a.3 > 900), None, "{name}: nach dem Wischen wie vorher");
        kern::beende(pid);
        bis(|| !kern::liste().iter().any(|q| q.pid == pid && !q.endet), "Ende");
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(kern::neue_abstuerze().is_empty());
}
