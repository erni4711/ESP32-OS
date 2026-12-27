//! Schlange per Touch (PC): Tipp vor den Kopf startet, Wisch nach oben
//! lenkt, Tipp links neben den Kopf biegt ab, Pause hält an, Weiter, gegen
//! den linken Rand → vorbei, Bildschirmfoto, „Nochmal“ auf der Karte. Dann
//! das Steuerkreuz: lenkt beim Aufsetzen und beim Hinüberrutschen, ohne den
//! Finger zu heben; „Neu“ mitten im Lauf.

use desktop::gesten::Gesten;
use desktop::schlange::{FX, FY, K_NEU, K_PAUSE, Richtung, feld_mitte, kreuz_mitte, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(5));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(30));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
}

/// Alle Knöpfe mit der Kennung `id` (Bildschirm-Mitte), zuletzt der auf der
/// Karte über dem Spielfeld.
fn knoepfe(programm: &str, id: u32) -> Vec<(i32, i32)> {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == programm && !p.endet).map(|p| p.pid).collect();
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().filter(|s| pids.contains(&s.pid)).find_map(|s| s.fenster.as_ref());
            f.map_or(Vec::new(), |f| f.knoepfe.iter().filter(|k| !k.system && k.id == id).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)).collect())
        })
    })
}

/// Tipp auf den letzten Knopf mit der Kennung `id`.
fn knopf(g: &mut Gesten, t: &mut u64, id: u32) {
    let (x, y) = *knoepfe("schlange", id).last().unwrap_or_else(|| panic!("kein Knopf {id}"));
    tippen(g, t, (x - AX, y - AY));
}

/// Schneller Wisch über 90 px nach (dx, dy) ab (x, y).
fn wischen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32), dx: i32, dy: i32) {
    for i in 0..=6 {
        g.schritt(*t, [Some((AX + x + dx * i * 15, AY + y + dy * i * 15)), None]);
        *t += 16;
        std::thread::sleep(Duration::from_millis(16));
    }
    g.schritt(*t, [None, None]);
    *t += 600;
}

/// Kopf (x, y) aus „…, Kopf 9/6, …“.
fn kopf() -> (i32, i32) {
    let z = zuletzt();
    let k = z.split(", ").find_map(|t| t.strip_prefix("Kopf ")).unwrap_or_else(|| panic!("kein Kopf: {z}"));
    let (x, y) = k.split_once('/').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn schlange_tippen_wischen_pause() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_schlange_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("schlange").unwrap();
    bis(|| zuletzt().contains("Bereit"), "Spiel offen");
    std::thread::sleep(Duration::from_millis(300));
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let (kx, ky) = kopf();
    // Tipp rechts vor den Kopf: es geht geradeaus los
    tippen(&mut g, &mut t, feld_mitte(kx + 5, ky));
    // (der erste Schritt wartet nicht: So sieht man den Tipp sofort)
    let ab = std::time::Instant::now();
    bis(|| zuletzt().contains("Laeuft") && kopf().0 > kx, "läuft nach rechts");
    assert!(ab.elapsed() < Duration::from_millis(120), "Der erste Schritt kam erst nach {:?}", ab.elapsed());
    // Wisch nach oben (unten auf dem Feld, weg vom Kopf): biegt nach oben ab
    wischen(&mut g, &mut t, feld_mitte(18, 10), 0, -1);
    bis(|| kopf().1 < ky, "nach oben");
    // Tipp links neben den Kopf: biegt nach links ab
    let (x_oben, _) = kopf();
    tippen(&mut g, &mut t, feld_mitte((x_oben - 4).max(0), kopf().1));
    bis(|| kopf().0 < x_oben, "nach links");
    let y_links = kopf().1;
    // Vom Satz „Wischen oder tippen zum Start“ (Reihe 2 oder 10) bleibt nichts
    // stehen: dasselbe Bild wie nach dem Zeichnen des ganzen Fensters unten
    let reihen = || {
        let (w, _, px) = sys::foto();
        [1, 2, 9, 10].map(|r| {
            let ((x0, y), (x1, _)) = (feld_mitte(3, r), feld_mitte(20, r));
            (-9..9).flat_map(|d| px[((AY + y + d) as usize * w + (AX + x0) as usize)..][..(x1 - x0) as usize].to_vec()).collect::<Vec<u32>>()
        })
    };
    let ohne_satz = reihen();
    // Pause: der Kopf bleibt stehen
    knopf(&mut g, &mut t, K_PAUSE);
    bis(|| zuletzt().contains("Pause"), "Pause");
    let stand = kopf();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(kopf(), stand, "steht in der Pause");
    bis(|| knoepfe("schlange", K_PAUSE).len() == 2, "„Weiter“ auf der Karte");
    knopf(&mut g, &mut t, K_PAUSE);
    bis(|| zuletzt().contains("Laeuft"), "weiter");
    std::thread::sleep(Duration::from_millis(150));
    assert!(ohne_satz == reihen(), "Rest des Satzes auf dem Feld");
    // weiter nach links bis an den Rand → vorbei
    bis(|| zuletzt().contains("Vorbei"), "Rand links");
    assert_eq!(kopf(), (0, y_links), "am linken Rand: {}", zuletzt());
    std::thread::sleep(Duration::from_millis(200));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("schlange.png"), &spatz::image::encode_png(w, h, &px));
    bis(|| knoepfe("schlange", K_NEU).len() == 2, "„Nochmal“ auf der Karte");
    knopf(&mut g, &mut t, K_NEU);
    bis(|| zuletzt().contains("Bereit") && zuletzt().starts_with("Laenge 3"), "neues Spiel");
    bis(|| knoepfe("schlange", K_NEU).len() == 1, "Karte weg");

    // Steuerkreuz: Aufsetzen auf „hoch“ startet und lenkt sofort
    let (kx, ky) = kopf();
    let mut finger = |r: Richtung| {
        let (x, y) = kreuz_mitte(r);
        g.schritt(t, [Some((AX + x, AY + y)), None]);
        t += 50;
    };
    finger(Richtung::Hoch);
    bis(|| kopf().1 < ky, "Kreuz: nach oben, Finger liegt noch");
    // auf „links“ rutschen, ohne loszulassen
    finger(Richtung::Links);
    bis(|| kopf().0 < kx, "Kreuz: nach links");
    g.schritt(t, [None, None]);
    t += 600;
    assert!(zuletzt().contains("Laeuft"), "{}", zuletzt());
    // „Neu“ mitten im Lauf
    knopf(&mut g, &mut t, K_NEU);
    bis(|| zuletzt().contains("Bereit"), "Neu im Lauf");
    eprintln!("Schlange: {}", zuletzt());
}
