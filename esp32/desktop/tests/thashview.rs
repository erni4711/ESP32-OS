//! Z3-Nachweis (PC, 32 Bit wie das Board): TinyHashView (KolibriOS
//! `programs/other/TinyHashView`, Anordnung für 640 Punkte Breite) mit
//! libcryptal – MD5, SHA-1 und SHA-256 einer Datei per Touch, Kopieren,
//! Einfügen und Vergleichen; Meldungen über `@notify`. Sollwerte aus Python
//! hashlib. Beim zweiten Start mit einer anderen Datei steht nichts mehr von
//! der ersten da.
#![cfg(target_pointer_width = "32")]

use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const MD5: &str = "1025fb3873cfc6c1845c92ed8993d9b5";
const SHA1: &str = "8cc40a0094991c197101264a32e6775b11c6dce5";
const SHA256: &str = "64b7e2e3bef0e587fac4705f5b78ad0aeabea7822852f6f13ef9efac2243aa55";

fn titel_da(anfang: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel.starts_with(anfang))
}

fn bis(mut f: impl FnMut() -> bool, sekunden: u64, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(sekunden), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(250));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn tippen(x: i32, y: i32) {
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(60));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(150));
}

/// Tipp auf den Knopf `id` (Kennungen wie im C-Programm).
fn knopf(id: u32) {
    let (x, y) = desktop::ui::knopf_mitte("thashview", id).unwrap_or_else(|| panic!("kein Knopf {id}"));
    tippen(x, y);
}

/// Meldung mit `text` abwarten und per Antippen schliessen.
fn meldung(text: &str) {
    bis(|| titel_da(&format!("@notify: {text}")), 5, text);
    tippen(640 - 8 - 150, 30);
    bis(|| !titel_da("@notify"), 3, "Meldung zu");
}

#[test]
fn pruefsummen_per_touch() {
    let ordner = std::env::temp_dir().join(format!("esp32os_z3_hash_{}", std::process::id()));
    std::fs::create_dir_all(&ordner).unwrap();
    let daten: Vec<u8> = (0..5000u32).map(|i| ((i * 7 + i / 13) % 256) as u8).collect();
    std::fs::write(ordner.join("probe.bin"), &daten).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::datei::einhaengen("/rd/1", &ordner);
    // Datei als Parameter (wie aus dem Dateimanager)
    assert!(kern::datei::starten("/sys/thashview", "/rd/1/probe.bin") > 0);
    bis(|| titel_da("Checksums - probe.bin"), 5, "Fenster");
    std::thread::sleep(Duration::from_millis(300));
    // passt auf den Schirm: keine Warnung mehr vor zu kleiner Auflösung,
    // alle Knöpfe ganz im Fenster
    assert!(!titel_da("@notify"), "Meldung beim Start");
    let (rechts, breite) = kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref()).find(|f| f.titel.starts_with("Checksums")).unwrap();
        (f.knoepfe.iter().map(|k| k.x + k.w).max().unwrap_or(0), f.w)
    });
    assert!(breite < 640 && rechts < breite, "Knöpfe bis {rechts} in einem Fenster von {breite}");
    assert!([11, 21, 31].iter().all(|&k| desktop::ui::knopf_mitte("thashview", k).is_none()), "„Copy“ erst mit Ergebnis");
    foto("z3_thashview_start");

    // Knöpfe MD5/SHA-1/SHA-256 (10/20/30), „Copy“ daneben (11/21/31)
    for ((id, soll), name) in [(10, MD5), (20, SHA1), (30, SHA256)].into_iter().zip(["MD5", "SHA1", "SHA256"]) {
        knopf(id);
        bis(|| desktop::ui::knopf_mitte("thashview", id + 1).is_some(), 5, "„Copy“");
        knopf(id + 1);
        bis(|| sys::ablage_text().as_deref() == Some(soll), 5, name);
        meldung("Copied to clipboard!");
    }
    foto("z3_thashview_summen");

    // „Paste“ (50) holt SHA-256 aus der Zwischenablage, „Compare“ (40)
    // vergleicht → Meldung „stimmt“
    knopf(50);
    meldung("Pasted from clipboard!");
    knopf(40);
    bis(|| titel_da("@notify: The checksum matches"), 5, "Vergleich stimmt");
    foto("z3_thashview_vergleich");

    // Zweiter Start mit einer anderen Datei: nichts von der ersten übrig,
    // die alte Prüfsumme passt nicht mehr
    meldung("The checksum matches");
    let (x, y) = kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref()).find(|f| f.titel.starts_with("Checksums")).unwrap();
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1).unwrap();
        (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
    });
    tippen(x, y);
    bis(|| !titel_da("Checksums - probe.bin"), 5, "Fenster zu");
    std::fs::write(ordner.join("andere.bin"), b"ESP32-OS").unwrap();
    assert!(kern::datei::starten("/sys/thashview", "/rd/1/andere.bin") > 0);
    bis(|| titel_da("Checksums - andere.bin"), 5, "Fenster");
    std::thread::sleep(Duration::from_millis(300));
    assert!([11, 21, 31].iter().all(|&k| desktop::ui::knopf_mitte("thashview", k).is_none()), "Ergebnisse der ersten Datei");
    knopf(50);
    meldung("Pasted from clipboard!");
    knopf(40);
    meldung("The checksum does not match");

    // Z166: auf Deutsch, auch im offenen Fenster
    desktop::konfig::sprache_setzen(kern::sprache::Sprache::Deutsch);
    bis(|| titel_da("Prüfsummen - andere.bin"), 5, "Titel auf Deutsch");
    knopf(40);
    bis(|| titel_da("@notify: Die Prüfsumme stimmt nicht"), 5, "Meldung auf Deutsch");
    foto("z166_pruefsummen");
    std::fs::remove_dir_all(&ordner).ok();
}
