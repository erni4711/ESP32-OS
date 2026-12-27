//! Z3-Nachweis (PC, 32 Bit wie das Board): TinyHashView (KolibriOS
//! `programs/other/TinyHashView`, Anordnung für 640 Punkte Breite) mit
//! libcryptal – MD5, SHA-1 und SHA-256 einer Datei per Touch, Kopieren,
//! Einfügen und Vergleichen; Meldungen über `@notify`. Sollwerte aus Python
//! hashlib. Beim zweiten Start mit einer anderen Datei steht nichts mehr von
//! der ersten da.
//!
//! Die Zeit stellt der Test weiter ([`handuhr`]): Nach jedem Schritt hat das
//! Programm fertig gezeichnet, und jeder Knopf steht an seiner Stelle.
#![cfg(target_pointer_width = "32")]

use kern::{KernAlloc, handuhr, sys};
use std::path::Path;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

const MD5: &str = "1025fb3873cfc6c1845c92ed8993d9b5";
const SHA1: &str = "8cc40a0094991c197101264a32e6775b11c6dce5";
const SHA256: &str = "64b7e2e3bef0e587fac4705f5b78ad0aeabea7822852f6f13ef9efac2243aa55";

fn titel_da(anfang: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel.starts_with(anfang))
}

fn weiter(ms: u64) {
    handuhr::weiter(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, sekunden: u64, was: &str) {
    for _ in 0..sekunden * 100 {
        if f() {
            return;
        }
        weiter(10);
    }
    panic!("Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
}

fn foto(name: &str) {
    weiter(250);
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn tippen(x: i32, y: i32) {
    sys::eingabe::maus(x, y, 0);
    weiter(60);
    sys::eingabe::maus(x, y, 1);
    weiter(60);
    sys::eingabe::maus(x, y, 0);
    weiter(150);
}

/// Tipp auf den Knopf `id` (Kennungen wie im C-Programm).
fn knopf(id: u32) {
    let (x, y) = desktop::ui::knopf_mitte("thashview", id).unwrap_or_else(|| panic!("kein Knopf {id}"));
    tippen(x, y);
}

/// Das Fenster mit diesem Titel schliessen.
fn tippen_kreuz(titel: &str) {
    let (x, y) = kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref()).find(|f| f.titel.starts_with(titel)).unwrap();
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1).unwrap();
        (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
    });
    tippen(x, y);
    bis(|| !titel_da(titel), 5, "Fenster zu");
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
    handuhr::anhalten();
    kern::datei::einhaengen("/rd/1", &ordner);
    // Datei als Parameter (wie aus dem Dateimanager)
    assert!(kern::datei::starten("/sys/thashview", "/rd/1/probe.bin") > 0);
    bis(|| titel_da("Checksums – probe.bin"), 5, "Fenster");
    weiter(300);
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
    tippen_kreuz("Checksums – probe.bin");
    std::fs::write(ordner.join("andere.bin"), b"ESP32-OS").unwrap();
    assert!(kern::datei::starten("/sys/thashview", "/rd/1/andere.bin") > 0);
    bis(|| titel_da("Checksums – andere.bin"), 5, "Fenster");
    weiter(300);
    assert!([11, 21, 31].iter().all(|&k| desktop::ui::knopf_mitte("thashview", k).is_none()), "Ergebnisse der ersten Datei");
    knopf(40);
    meldung("Not a checksum");
    knopf(50);
    meldung("Pasted from clipboard!");
    knopf(40);
    meldung("The checksum does not match");

    // Aus dem Browser: UTF-8, gross geschrieben, mit Text darum
    sys::ablage_text_setzen("keine Prüfsumme dabei");
    knopf(50);
    meldung("No checksum in the clipboard");
    sys::ablage_text_setzen("Grösse 8 Byte, MD5: 3D004F0A8D584236E16D3CCE74CCABE9 (andere.bin)");
    knopf(50);
    meldung("Pasted from clipboard!");
    knopf(40);
    meldung("The checksum matches");
    sys::ablage_text_setzen(MD5);
    knopf(50);
    meldung("Pasted from clipboard!");

    // Z166: auf Deutsch, auch im offenen Fenster
    desktop::konfig::sprache_setzen(kern::sprache::Sprache::Deutsch);
    bis(|| titel_da("Prüfsummen – andere.bin"), 5, "Titel auf Deutsch");
    knopf(40);
    bis(|| titel_da("@notify: Die Prüfsumme stimmt nicht"), 5, "Meldung auf Deutsch");
    foto("z166_pruefsummen");

    // Im Dialog gewählt, mit Umlaut und Leerzeichen im Namen („Datei nicht
    // gefunden“)
    tippen_kreuz("Prüfsummen – andere.bin");
    std::fs::create_dir(ordner.join("Fotos")).unwrap();
    kern::datei::einhaengen("/sys", &ordner);
    std::fs::write(ordner.join("Fotos/Berg grün.bin"), b"ESP32-OS").unwrap();
    kern::starte_name("thashview").unwrap();
    bis(|| titel_da("Datei öffnen"), 5, "Dialog");
    for was in ["Ordner", "Datei"] {
        bis(|| desktop::ui::knopf_mitte("thashview", 100).is_some(), 5, was);
        weiter(300);
        knopf(100);
        weiter(300);
    }
    bis(|| titel_da("Prüfsummen – Berg grün.bin"), 5, "Datei mit Umlaut");
    knopf(10);
    bis(|| desktop::ui::knopf_mitte("thashview", 11).is_some(), 5, "„Kopieren“");
    knopf(11);
    bis(|| sys::ablage_text().is_some_and(|s| s.eq_ignore_ascii_case("3D004F0A8D584236E16D3CCE74CCABE9")), 5, "MD5 der Datei mit Umlaut");

    // dunkles Design: die Schrift der Knöpfe wird hell (blieb sonst schwarz).
    // (Zeichnet es sich gerade neu, gibt es noch keinen Knopf: Daran fiel der
    // Test ab und zu durch)
    let hellste = || {
        let (x, y) = desktop::ui::knopf_mitte("thashview", 10)?;
        let (b, _, px) = sys::foto();
        (0..16 * 40).map(|i| kern::dunkel::helligkeit(px[(y - 8 + i / 40) as usize * b as usize + (x - 20 + i % 40) as usize])).max()
    };
    kern::dunkel::setzen(true);
    bis(|| hellste() > Some(200), 5, "Schrift im dunklen Design hell");
    std::fs::remove_dir_all(&ordner).ok();
}
