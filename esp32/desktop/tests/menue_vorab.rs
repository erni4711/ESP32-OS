//! Z122: Das Startmenü liegt fertig gezeichnet bereit, bevor jemand darauf
//! tippt – auch nach dem Wechsel der Minute (die Uhr des Schreibtischs scheint
//! durch das Glas), mit offenem Fenster und nach einem Wechsel des Aussehens.
//! Und es sieht genauso aus wie selbst gezeichnet.
use core::sync::atomic::Ordering::{Relaxed, SeqCst};
use desktop::startmenue::{SELBST, VORZEICHNEN};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const START: (i32, i32) = (24, 341);

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}");
        warten(10);
    }
}

fn tippen((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    warten(60);
    sys::eingabe::maus(x, y, 0);
    warten(60);
}

fn offen() -> bool {
    kern::liste().iter().any(|p| p.name == "@menu" && !p.endet) && sys::fenster_liste().iter().any(|f| f.titel == desktop::shell::NAME)
}

/// Bild des Menüs auf dem Schirm (ohne Taskleiste).
fn bild() -> Vec<u32> {
    let (w, _, px) = sys::foto();
    (0..312).flat_map(|y| px[y * w..y * w + 560].to_vec()).collect()
}

/// Antippen, bis es ruhig steht; liefert das Bild und wie oft es selbst
/// zeichnete.
fn oeffnen() -> (Vec<u32>, u32) {
    let vorher = SELBST.load(SeqCst);
    tippen(START);
    bis(offen, "Menü offen");
    warten(700);
    (bild(), SELBST.load(SeqCst) - vorher)
}

fn schliessen() {
    tippen(START);
    bis(|| !kern::liste().iter().any(|p| p.name == "@menu"), "Menü zu");
}

/// Uhr am 23.11.2026 stellen.
fn uhr(h: i64, m: i64, s: i64) {
    let tag = kern::zeit::tage_aus_datum(2026, 11, 23) * 86_400;
    let versatz = kern::zeit::lokal(tag) - tag;
    kern::zeit::unix_setzen(tag + h * 3600 + m * 60 + s - versatz);
}

/// Wartet auf ein anderes vorgezeichnetes Bild als `alt`.
fn neues_bild(alt: Option<u64>, was: &str) -> Option<u64> {
    bis(|| kern::glas::merkbild_kennung().is_some_and(|k| Some(k) != alt), was);
    // (und keines mehr in Arbeit)
    bis(|| !kern::liste().iter().any(|p| p.name == "@menubild"), "fertig");
    kern::glas::merkbild_kennung()
}

#[test]
fn menue_liegt_bereit() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_vorab_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::konfig::laden();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    desktop::widgets::wetter_setzen_test(5.0, 61);
    let _ = desktop::konfig::widgets_setzen(15);
    uhr(10, 7, 5);
    kern::starte_name("@icon").unwrap();
    kern::starte_name("@taskbar").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(1500);

    // ohne Vorzeichnen: das Menü zeichnet selbst, danach passt sein Bild
    let (selbst, n) = oeffnen();
    assert_eq!(n, 1, "zeichnet selbst");
    schliessen();
    let k0 = kern::glas::merkbild_kennung();
    assert!(k0.is_some());
    uhr(10, 8, 1);
    warten(1500);
    // Eine Minute später passt es nicht mehr ganz: Es steht trotzdem sofort
    // da, das Glas folgt
    let (_, n) = oeffnen();
    assert_eq!(n, 0, "sofort");
    warten(1000);
    let gefolgt = bild();
    schliessen();
    kern::glas::gemerktes_weg();
    let (frisch, n) = oeffnen();
    assert_eq!(n, 1, "nichts gemerkt");
    assert!(gefolgt == frisch, "das Glas ist gefolgt");
    schliessen();

    // Z150: Die Minute wechselt hinter dem offenen Menü. Rand und Glas gehen
    // mit – vorher blieb im Schatten neben der Platte die alte Ziffer stehen
    oeffnen();
    uhr(10, 11, 1);
    warten(2500);
    let danach = bild();
    schliessen();
    assert!(danach == oeffnen().0, "wie frisch geöffnet");
    schliessen();
    // Schnelleinstellungen ebenso
    let schnell = || {
        kern::starte_name("@schnell").unwrap();
        warten(1200);
    };
    let zu = || {
        kern::liste().iter().filter(|p| p.name == "@schnell").for_each(|p| {
            kern::beende(p.pid);
        });
        bis(|| !kern::liste().iter().any(|p| p.name == "@schnell"), "zu");
        warten(500);
    };
    let ganz = || sys::foto().2[..312 * 640].to_vec();
    // (dahinter erscheint ein Termin)
    let _ = desktop::konfig::widgets_setzen(15 | desktop::widgets::Kachel::Termin.bit());
    warten(1500);
    schnell();
    let tag = kern::zeit::tage_aus_datum(2026, 11, 23);
    let termin = desktop::termine::Termin { tag, minute: 1080, vorher: None, titel: "Kino".into() };
    assert!(desktop::termine::speichern(&[termin]));
    warten(2500);
    let danach = ganz();
    zu();
    schnell();
    assert!(danach == ganz(), "Schnelleinstellungen wie frisch geöffnet");
    zu();
    // zurück, und das gemerkte Bild gilt wieder für das, was da ist
    assert!(desktop::termine::speichern(&[]));
    let _ = desktop::konfig::widgets_setzen(15);
    warten(1500);
    oeffnen();
    schliessen();

    // mit Vorzeichnen: zurück zur ersten Uhrzeit, das Bild ist dasselbe
    VORZEICHNEN.store(true, SeqCst);
    let k1 = kern::glas::merkbild_kennung();
    uhr(10, 7, 5);
    assert_eq!(neues_bild(k1, "vorgezeichnet"), k0, "derselbe Untergrund");
    let (fertig, n) = oeffnen();
    assert_eq!(n, 0, "nur eingesetzt");
    assert!(fertig == selbst, "sieht aus wie selbst gezeichnet");
    schliessen();

    // die Minute wechselt von allein
    uhr(10, 7, 58);
    let k = neues_bild(k0, "neue Minute");
    assert_eq!(oeffnen().1, 0, "nach dem Wechsel der Minute");
    schliessen();

    // mit einem Fenster darunter
    let pid = kern::starte_name("rechner").unwrap();
    let k = neues_bild(k, "Fenster offen");
    assert_eq!(oeffnen().1, 0, "über einem Fenster");
    schliessen();
    kern::beende(pid);
    let k = neues_bild(k, "Fenster zu");

    // anderes Aussehen
    assert!(desktop::konfig::design_setzen(desktop::konfig::Design::Dunkel));
    bis(|| kern::dunkel::AN.load(Relaxed), "dunkel");
    neues_bild(k, "dunkel");
    warten(1500);
    bis(|| !kern::liste().iter().any(|p| p.name == "@menubild"), "fertig");
    assert_eq!(oeffnen().1, 0, "dunkel");

    // offen und gesperrt: kein Vorzeichnen
    uhr(10, 20, 1);
    let k = kern::glas::merkbild_kennung();
    warten(2500);
    assert_eq!(kern::glas::merkbild_kennung(), k, "Menü offen");
    // zwischen den Kapseln der Taskleiste liegt der Desktop: Menü zu
    tippen((330, 340));
    bis(|| !kern::liste().iter().any(|p| p.name == "@menu"), "zu nach dem Tipp neben die Kapseln");
    assert!(kern::neue_abstuerze().is_empty());
    let _ = std::fs::remove_dir_all(&wurzel);
}
