//! Z154: Ein Tipp auf ein Programm, das schon offen ist, holt es nach vorn –
//! auch verkleinert und bei einem Doppeltipp. Ein zweites Fenster öffnet
//! „Neues Fenster“ im Menü des langen Drucks. Im Stil „KolibriOS“ öffnet wie
//! früher jeder Tipp ein weiteres.

use desktop::gesten::Gesten;
use desktop::shell;
use kern::{KernAlloc, ProgrammEintrag, sys};
use kolibri::dialog::kontextmenue_mitte;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn fenster(titel: &str) -> usize {
    sys::fenster_liste().iter().filter(|w| w.titel == titel).count()
}

fn vorn() -> String {
    sys::fenster_liste().into_iter().find(|w| w.aktiv).map_or(String::new(), |w| w.titel)
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}, vorn {}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>(), vorn());
        warten(10);
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn druecken(&mut self, p: (i32, i32), ms: u64) {
        for _ in 0..=ms / 50 {
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 50;
            warten(5);
        }
        for _ in 0..2 {
            self.g.schritt(self.t, [None, None]);
            self.t += 50;
            warten(20);
        }
    }
}

/// Braucht zum Schliessen eine Weile, wie ein Programm, das noch speichert.
fn langsam() {
    loop {
        match sys::warte_ereignis() {
            1 => {
                sys::neuzeichnen(1);
                sys::fenster(200 << 16 | 299, 60 << 16 | 199, 0x33 << 24 | 0xF0F0F0, 0, Some("Langsam"));
                sys::neuzeichnen(2);
            }
            3 if sys::knopf_id() >> 8 == 1 => {
                sys::warten(50);
                return;
            }
            _ => {}
        }
    }
}

fn foto(name: &str) {
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/erwartet/{name}.png")), &spatz::image::encode_png(w, h, &px));
}

#[test]
fn ein_tipp_holt_das_offene_nach_vorn() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z154_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nstyle=0\nwidgets=0\n").unwrap();
    let mut programme = desktop::PROGRAMME.to_vec();
    programme.push(ProgrammEintrag { name: "langsam", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: langsam });
    kern::init(&kern::PC, programme.leak());
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    let mut anwendungen = desktop::anwendungen();
    anwendungen.push(shell::Anwendung { programm: "langsam", titel: "Slow", titel_de: "Langsam", symbol: 0, auf_desktop: false });
    shell::anwendungen_setzen(&anwendungen);
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Desktop");
    warten(1500);
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let info = shell::symbol_mitte("info").unwrap();

    // Doppeltipp: ein Fenster
    f.druecken(info, 50);
    f.druecken(info, 50);
    bis(|| fenster("About ESP32-OS") == 1, "Info offen");
    warten(1500);
    assert_eq!(fenster("About ESP32-OS"), 1, "Doppeltipp öffnet eines");

    // hinter einem anderen: nach vorn statt noch eines
    shell::starten("rechner");
    bis(|| vorn() == "Calculator", "Rechner vorn");
    shell::starten("info");
    bis(|| vorn() == "About ESP32-OS", "Info wieder vorn");
    warten(800);
    assert_eq!(fenster("About ESP32-OS"), 1, "nach vorn statt noch einmal");

    // verkleinert: wieder gross
    for w in sys::fenster_liste().into_iter().filter(|w| !w.titel.starts_with('@')) {
        sys::minimieren(0, w.slot as u32);
    }
    bis(|| sys::fenster_liste().iter().filter(|w| !w.titel.starts_with('@')).all(|w| w.minimiert), "alles verkleinert");
    warten(400);
    f.druecken(info, 50);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "About ESP32-OS" && !w.minimiert), "Info wieder da");
    warten(800);
    assert_eq!(fenster("About ESP32-OS"), 1);

    // „Neues Fenster“ im Menü des langen Drucks
    for w in sys::fenster_liste().into_iter().filter(|w| !w.titel.starts_with('@')) {
        sys::minimieren(0, w.slot as u32);
    }
    warten(600);
    f.druecken(info, 900);
    warten(500);
    let menue = ["Open", "Arrange desktop", "Remove from desktop", "New window", "Cancel"];
    f.druecken(kontextmenue_mitte(info.0, info.1, &menue, 3), 50);
    bis(|| fenster("About ESP32-OS") == 2, "zweites Fenster");

    // schliessen und gleich wieder antippen: Es öffnet neu, statt das Fenster
    // zu holen, das gerade verschwindet
    shell::starten("langsam");
    bis(|| fenster("Langsam") == 1, "Langsam offen");
    for runde in 0..3 {
        // (einmal länger offen als die Frist für den Doppeltipp)
        warten(if runde == 0 { 3200 } else { 300 });
        let w = sys::fenster_liste().into_iter().find(|w| w.titel == "Langsam").unwrap();
        kern::fenster::knopf_druecken_in(w.slot, 1);
        warten(100);
        shell::starten("langsam");
        warten(900);
        assert_eq!(fenster("Langsam"), 1, "Runde {runde}");
    }

    // Z156: langer Druck auf den Eintrag in der Taskleiste
    for w in sys::fenster_liste().into_iter().filter(|w| !w.titel.starts_with('@')) {
        kern::fenster::knopf_druecken_in(w.slot, 1);
    }
    bis(|| sys::fenster_liste().iter().all(|w| w.titel.starts_with('@')), "alles zu");
    shell::starten("rechner");
    bis(|| fenster("Calculator") == 1, "Rechner offen");
    warten(1200);
    let eintrag = desktop::leiste::fenster_eintrag_mitte(0);
    let menue = ["Show Calculator", "New window", "Close"];
    let hoch = kolibri::dialog::kontextmenue_lage(0, 0, &menue).3;
    let ort = |i| kontextmenue_mitte(eintrag.0 - 40, 360 - desktop::shell::LEISTE_H - 4 - hoch, &menue, i);
    f.druecken(eintrag, 900);
    warten(700);
    foto("z156_leistenmenue");
    f.druecken(ort(1), 50);
    bis(|| fenster("Calculator") == 2, "zweiter Rechner");
    warten(800);
    f.druecken(eintrag, 900);
    warten(700);
    f.druecken(ort(2), 50);
    bis(|| fenster("Calculator") == 1, "einer zu");

    // Stil „KolibriOS“: wie früher
    desktop::konfig::stil_setzen(kern::thema::OLDSCHOOL);
    bis(kern::thema::oldschool, "Stil");
    warten(1200);
    shell::starten("rechner");
    bis(|| fenster("Calculator") == 2, "zweiter Rechner");

    // Auch was eine Liste speichert, darf hier zwei Fenster haben (gespeichert
    // wird nur die eigene Änderung)
    shell::starten("wol");
    bis(|| fenster("Wake-on-LAN") == 1, "Wake-on-LAN offen");
    shell::starten("wol");
    bis(|| fenster("Wake-on-LAN") == 2, "zweites Wake-on-LAN");
    let _ = std::fs::remove_dir_all(&wurzel);
}
