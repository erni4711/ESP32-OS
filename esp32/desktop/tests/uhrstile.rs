//! Z91-Nachweis (PC): Uhren für den Sperrbildschirm. In den Einstellungen per
//! Touch gewählt, in der ini gemerkt; das Sperrbild zeigt sie wach und
//! Always-on. Steht die Uhr gross links, liegen Entsperren und die Tasten der
//! Musik rechts daneben – und wirken dort.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::UHRSTIL;
use desktop::gesten::Gesten;
use desktop::{sperre, uhrstile};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn da(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for (d, p) in [(0, Some((x, y))), (50, Some((x, y))), (130, None), (230, None)] {
        g.schritt(*t + d, [p, None]);
        std::thread::sleep(Duration::from_millis(20));
    }
    *t += 900;
    std::thread::sleep(Duration::from_millis(150));
}

/// Helle Punkte im Rechteck (die Uhr ist fast weiss auf dem abgedunkelten Bild).
fn hell(x0: usize, x1: usize, y0: usize, y1: usize) -> usize {
    let (w, _, px) = sys::foto();
    (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * w + x)).filter(|&i| (px[i] >> 16 & 255) > 205 && (px[i] >> 8 & 255) > 210).count()
}

#[test]
fn uhren_waehlen_und_entsperren() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z91_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // feste Zeit (Dienstag, 22.12.2026 14:35)
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 14 * 3600 + 35 * 60 + 5));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let (mut g, mut t) = (Gesten::default(), 1000u64);

    // (während des Schreibens gibt es die Datei einen Augenblick nicht)
    let ini = || desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default();
    kern::datei::starten("/sys/einstellungen", "power");
    bis(|| da("einstellungen"), "Einstellungen");
    std::thread::sleep(Duration::from_millis(500));
    for i in [uhrstile::ZEIGER, uhrstile::WORTE, uhrstile::SCHLANK] {
        let p = desktop::ui::knopf_holen("einstellungen", UHRSTIL + u32::from(i)).unwrap_or_else(|| panic!("Kachel {i}"));
        tippen(&mut g, &mut t, p);
        bis(|| uhrstile::gewaehlt() == i && ini().contains(&format!("lock_clock={i}")), "gewählt und gemerkt");
    }
    let foto = |name: &str| {
        std::thread::sleep(Duration::from_millis(400));
        let (w, h, px) = sys::foto();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    };
    foto("z91_wahl");

    let mut mitten = Vec::new();
    for i in 0..uhrstile::NAMEN.len() as u8 {
        uhrstile::UHR.store(i, Relaxed);
        sperre::sperren();
        bis(|| da("@sperre"), "gesperrt");
        std::thread::sleep(Duration::from_millis(600));
        // die Uhr steht links oder oben in der Mitte
        let (links, mitte) = (hell(20, 250, 60, 290), hell(250, 390, 60, 180));
        if uhrstile::links(i) {
            assert!(links > 700, "Uhr {i} steht links: {links}");
        } else {
            assert!(mitte > 300, "Uhr {i} steht in der Mitte: {mitte}");
        }
        foto(&format!("z91_uhr{i}"));
        let p = sperre::knopf_mitte(sperre::ENTSPERREN);
        mitten.push(p.0);
        tippen(&mut g, &mut t, p);
        bis(|| !da("@sperre"), "entsperrt");
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(mitten, [320, 320, 440, 440, 440, 440], "Knopf neben der grossen Uhr");

    // beim nächsten Start gilt die gemerkte
    uhrstile::UHR.store(0, Relaxed);
    desktop::konfig::laden();
    assert_eq!(uhrstile::gewaehlt(), uhrstile::SCHLANK);
    // Unsinn in der Datei ändert nichts
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlock_clock=99\n").unwrap();
    desktop::konfig::laden();
    assert_eq!(uhrstile::gewaehlt(), uhrstile::SCHLANK);
    assert!(kern::neue_abstuerze().is_empty());
}
