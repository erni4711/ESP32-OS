//! Eine Mitteilung ist Glas: Geht unter ihr ein Fenster auf, scheint es durch,
//! und beim Verschwinden kommt es zum Vorschein – nicht der Schreibtisch von
//! vorher.
use kern::{KernAlloc, sys};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}");
        warten(5);
    }
}

/// Warten, bis sich nichts mehr bewegt (Übergänge gehen nur mit den Bildern
/// weiter).
fn ruhe() {
    let (mut vorher, mut gleich) = (Vec::new(), 0);
    let t = Instant::now();
    while gleich < 6 && t.elapsed() < Duration::from_secs(6) {
        warten(50);
        let jetzt = teil((0, 0, 640, 318));
        gleich = if jetzt == vorher { gleich + 1 } else { 0 };
        vorher = jetzt;
    }
}

/// Lage der Mitteilung.
fn lage() -> Option<(i32, i32, i32, i32)> {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.name == "@notify").find_map(|f| f.fenster.as_ref().map(|f| (f.x, f.y, f.w, f.h)))))
}

/// „Minimieren“ und „Schliessen“ im Fenster von `name`.
fn system_knoepfe(name: &str) -> Vec<u32> {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.name == name).filter_map(|f| f.fenster.as_ref()).flat_map(|f| f.knoepfe.iter().filter(|k| k.system).map(|k| k.id)).collect()))
}

/// Ausschnitt des Schirms.
fn teil((x, y, b, h): (i32, i32, i32, i32)) -> Vec<u32> {
    let (w, _, px) = sys::foto();
    (y..y + h).flat_map(|y| px[y as usize * w + x as usize..][..b as usize].to_vec()).collect()
}

fn anders(a: &[u32], b: &[u32]) -> usize {
    a.iter().zip(b).filter(|(a, b)| (0..3).any(|k| (*a >> (8 * k) & 255).abs_diff(*b >> (8 * k) & 255) > 17)).count()
}

fn melden(bleibt: &str) {
    assert!(kern::datei::starten("/sys/@notify", &format!("'Eine Mitteilung\\nmit einer zweiten Zeile' -tI{bleibt}")) > 0);
    bis(|| lage().is_some(), "Mitteilung");
    ruhe();
}

fn menue(auf: bool) {
    sys::eingabe::maus(24, 341, 1);
    warten(60);
    sys::eingabe::maus(24, 341, 0);
    bis(|| kern::liste().iter().any(|p| p.name == "@menu") == auf, "Menü");
    ruhe();
}

#[test]
fn was_darunter_aufgeht_scheint_durch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_ngrund_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    for (name, farbe) in [("a", 0xE02020), ("b", 0x20A040)] {
        std::fs::create_dir_all(wurzel.join("fotos")).unwrap();
        std::fs::write(wurzel.join(format!("fotos/{name}.png")), spatz::image::encode_png(300, 160, &vec![farbe; 300 * 160])).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    kern::fenster::BEWEGUNG.store(true, Relaxed);
    warten(2500);

    // so sieht sie über dem offenen Menü aus
    menue(true);
    let ohne = sys::foto();
    melden(" -d");
    let l = lage().unwrap();
    let soll = teil(l);
    for p in kern::liste().iter().filter(|p| p.name == "@notify") {
        kern::zwangsbeenden(p.pid, 2000);
    }
    menue(false);

    // zuerst sie, dann das Menü: dasselbe
    melden("");
    menue(true);
    assert_eq!(lage(), Some(l));
    let n = anders(&teil(l), &soll);
    assert!(n < 100, "{n} Punkte zeigen noch, was vorher darunter lag");

    // Sie zieht sich nach rechts zusammen: Wo ihr Zeichen war, steht dann das
    // Menü
    let zeichen = (l.0 + 14, l.1 + 20, 8, l.3 - 40);
    let danach = |(x, y, b, h): (i32, i32, i32, i32)| (y..y + h).flat_map(|y| ohne.2[y as usize * 640 + x as usize..][..b as usize].to_vec()).collect::<Vec<u32>>();
    let menue_da = danach(zeichen);
    let mut letztes = teil(zeichen);
    assert!(anders(&letztes, &menue_da) > 100, "das Zeichen");
    bis(
        || {
            let jetzt = teil(zeichen);
            let da = lage().is_some();
            if da {
                letztes = jetzt;
            }
            !da
        },
        "weg",
    );
    let n = anders(&letztes, &menue_da);
    assert!(n < 20, "beim Verschwinden: {n} von {} Punkten falsch", letztes.len());
    // und auch im Glas des Menüs bleibt nichts von ihr
    ruhe();
    let n = anders(&teil(l), &danach(l));
    assert!(n == 0, "{n} Punkte im Menü zeigen noch die Mitteilung");

    // Zeigt das Fenster darunter etwas anderes (nach dem Löschen eines Fotos
    // das nächste), scheint auch das durch. (Ohne Bewegung: Am PC käme das
    // Blättern nie an.)
    menue(false);
    kern::fenster::BEWEGUNG.store(false, Relaxed);
    let mitteilung_auf = |name: &str, danach: &dyn Fn()| {
        let e = desktop::PROGRAMME.iter().find(|e| e.name == "bildbetrachter").unwrap();
        let pid = kern::starte_mit(e, &format!("/rd/1/fotos/{name}.png")).unwrap();
        bis(|| desktop::ui::knopf_mitte("bildbetrachter", desktop::bildbetrachter::K_WEITER).is_some(), "Bilder");
        ruhe();
        melden(" -d");
        danach();
        let bild = teil(lage().unwrap());
        for p in kern::liste().iter().filter(|p| p.name == "@notify" || p.pid == pid) {
            kern::zwangsbeenden(p.pid, 2000);
        }
        ruhe();
        bild
    };
    let soll = mitteilung_auf("b", &|| ());
    mitteilung_auf("a", &|| {
        assert!(anders(&teil(lage().unwrap()), &soll) > 100, "das erste Bild");
        let (x, y) = desktop::ui::knopf_mitte("bildbetrachter", desktop::bildbetrachter::K_WEITER).unwrap();
        sys::eingabe::maus(x, y, 1);
        warten(60);
        sys::eingabe::maus(x, y, 0);
        bis(|| anders(&teil(lage().unwrap()), &soll) < 100, "das nächste Bild scheint durch");
    });

    // Kam sie unter der Sperre, liegt sie nach dem Entsperren neben „Minimieren“
    // und „Schliessen“, wie über jedem Fenster
    kern::starte_name("einstellungen").unwrap();
    bis(|| system_knoepfe("einstellungen").len() == 2, "Einstellungen");
    melden(" -d");
    let soll = lage();
    kern::liste().iter().filter(|p| p.name == "@notify").for_each(|p| _ = kern::zwangsbeenden(p.pid, 2000));
    ruhe();
    desktop::sperre::sperren();
    bis(|| system_knoepfe("@sperre").is_empty() && lage().is_none() && kern::liste().iter().any(|p| p.name == "@sperre"), "gesperrt");
    ruhe();
    melden(" -d");
    let (x, y) = desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN);
    sys::eingabe::maus(x, y, 1);
    warten(60);
    sys::eingabe::maus(x, y, 0);
    bis(|| !kern::liste().iter().any(|p| p.name == "@sperre"), "entsperrt");
    ruhe();
    assert_eq!(lage(), soll, "nach dem Entsperren");
    let _ = std::fs::remove_dir_all(&wurzel);
}
