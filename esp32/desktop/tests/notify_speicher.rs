//! Eine Mitteilung bleibt stehen, wenn sich unter ihr das Aussehen ändert oder
//! jemand entsperrt. Auf dem Waveshare (doppelte Auflösung) hielt sie dabei die
//! alte und die neue Platte zugleich, ging über ihren Speicher und verschwand.
use kern::{KernAlloc, sys};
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

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name)
}

fn tipp((x, y): (i32, i32)) {
    sys::eingabe::maus(x, y, 1);
    warten(60);
    sys::eingabe::maus(x, y, 0);
}

#[test]
fn mitteilung_uebersteht_neues_aussehen_und_entsperren() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_nspeicher_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(2000);
    let _ = kern::neue_abstuerze();

    // die längste, die es gibt: über die ganze Breite, vier Zeilen
    let text = "'Verpasste Erinnerung\\nBesprechung mit allen Nachbarn im grossen Saal hinter dem Bahnhof, bitte Stühle und Kuchen mitbringen, danach gemeinsames Aufräumen' -tIdc";
    assert!(kern::datei::starten("/sys/@notify", text) > 0);
    bis(|| laeuft("@notify"), "Mitteilung");
    warten(1500);
    let da = |was: &str| assert!(laeuft("@notify"), "{was}: weg, {:?}", kern::neue_abstuerze());
    da("gezeigt");

    for i in 0..2 {
        desktop::shell::aussehen_anwenden();
        warten(1500);
        da(&format!("neues Aussehen {i}"));
    }

    desktop::sperre::sperren();
    bis(|| laeuft("@sperre"), "gesperrt");
    warten(1000);
    tipp(desktop::sperre::knopf_mitte(desktop::sperre::ENTSPERREN));
    bis(|| !laeuft("@sperre"), "entsperrt");
    warten(1500);
    da("entsperrt");
    let _ = std::fs::remove_dir_all(&wurzel);
}
