//! Z103-Nachweis (PC): Notiz- und Foto-Widget per Touch – in den
//! Einstellungen einschalten, die Notiz folgt dem Programm „Notizen“, ein
//! Tipp öffnet genau die gezeigte Notiz bzw. das gezeigte Foto, kaputte
//! Bilder werden übersprungen, ohne Bilder steht ein Hinweis da.

use core::sync::atomic::Ordering::Relaxed;
use desktop::einstellungen::WIDGET;
use desktop::fotorahmen;
use desktop::gesten::Gesten;
use desktop::shell::widget_mitte;
use desktop::widgets::{self, Kachel};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}, Stand {:?}", titel(), widgets::stand());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn titel() -> Vec<String> {
    sys::fenster_liste().iter().map(|w| w.titel.clone()).filter(|t| !t.is_empty()).collect()
}

fn offen(teil: &str) -> bool {
    titel().iter().any(|t| t.contains(teil))
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, p: (i32, i32)) {
        for d in [0, 50] {
            self.g.schritt(self.t + d, [Some(p), None]);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.g.schritt(self.t + 130, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.g.schritt(self.t + 230, [None, None]);
        self.t += 900;
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Alle Fenster des Programms zu.
fn zu(programm: &str) {
    for p in kern::liste().iter().filter(|p| p.name == programm && !p.endet) {
        kern::zwangsbeenden(p.pid, 2000);
    }
    bis(|| !kern::liste().iter().any(|p| p.name == programm && !p.endet), "beendet");
    std::thread::sleep(Duration::from_millis(200));
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

/// Himmel über einem Land in der Farbe `c`.
fn bild(c: u32) -> Vec<u8> {
    let (w, h) = (320u32, 240u32);
    let px: Vec<u32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let berg = 150.0 + 25.0 * (x as f32 * 0.03).sin() + 10.0 * (x as f32 * 0.09).sin();
            if (y as f32) < berg { 0xFF00_0000 | (90 + y / 2) << 16 | (150 + y / 3) << 8 | 235 } else { 0xFF00_0000 | c }
        })
        .collect();
    spatz::image::encode_png(w as usize, h as usize, &px)
}

/// Mittlere Farbe unten in der Foto-Kachel.
fn unten() -> (u32, u32, u32) {
    let (x, y) = widget_mitte(Kachel::Foto).unwrap();
    let (w, _, px) = sys::foto();
    let c = px[(y as u32 + 50) as usize * w as usize + x as usize];
    (c >> 16 & 255, c >> 8 & 255, c & 255)
}

#[test]
fn notiz_und_foto_per_touch() {
    let basis = std::env::temp_dir().join(format!("esp32os_z103_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&basis);
    let (intern, karte) = (basis.join("intern"), basis.join("karte"));
    std::fs::create_dir_all(intern.join("settings")).unwrap();
    std::fs::write(intern.join("settings/esp32os.ini"), "[system]\nsetup=1\nstyle=1\nwidgets=33\n").unwrap();
    let notizen = karte.join("ESP32-OS/Notizen");
    std::fs::create_dir_all(&notizen).unwrap();
    std::fs::write(notizen.join("Einkauf.txt"), "Einkauf\r\nMilch\r\nBrot\r\nKaffee, ganze Bohnen\r\n").unwrap();
    std::fs::write(notizen.join("Werkstatt.txt"), "Velo zum Service bringen, der Schlauch hinten verliert Luft und das Licht flackert\n\nBatterien AA\nKabelbinder\nSchrauben M3 x 12\nKleber\nSchleifpapier\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    kern::datei::einhaengen("/sd0/1", &karte);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 14 * 3600 + 35 * 60 + 5));
    desktop::konfig::AKKU.store(76, Relaxed);
    // auf 64 und 32 Bit dieselben Symbole, also gleich viel Platz für Kacheln
    desktop::shell::anwendungen_setzen(&desktop::anwendungen().into_iter().filter(|a| a.programm != "browser").collect::<Vec<_>>());
    kern::starte_name("@start").unwrap();
    bis(|| widget_mitte(Kachel::Uhr).is_some(), "Desktop");
    std::thread::sleep(Duration::from_millis(1500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    assert!(widget_mitte(Kachel::Notiz).is_none() && widget_mitte(Kachel::Foto).is_none(), "aus, bis man sie einschaltet");

    // beide per Touch einschalten (die Seite rollt zu den Schaltern)
    assert!(kern::datei::starten("/sys/einstellungen", "style") > 0);
    bis(|| offen("Settings"), "Einstellungen");
    std::thread::sleep(Duration::from_millis(400));
    for (i, k) in [(6, Kachel::Notiz), (7, Kachel::Foto)] {
        f.tippen(desktop::ui::knopf_holen("einstellungen", WIDGET + i).unwrap());
        bis(|| widgets::AN.load(Relaxed) & k.bit() != 0, "eingeschaltet");
    }
    // 1 (Uhr) + 32 (Merker) + 128 + 256
    let ini = || desktop::konfig::nachsehen(&intern.join("settings/esp32os.ini")).unwrap_or_default();
    bis(|| ini().contains("widgets=417"), "widgets=417 in der Datei");
    zu("einstellungen");
    bis(|| widget_mitte(Kachel::Notiz).is_some() && widget_mitte(Kachel::Foto).is_some(), "beide Kacheln");

    // erste Notiz des Ordners; noch keine Fotos
    let n = widgets::stand().notiz.unwrap();
    assert_eq!((n.titel.as_str(), n.text.as_str()), ("Einkauf", "Milch\nBrot\nKaffee, ganze Bohnen"));
    bis(|| widgets::stand().foto.leer, "Hinweis ohne Fotos");
    std::thread::sleep(Duration::from_millis(1200));
    foto("z103_ohne_fotos");
    f.tippen(widget_mitte(Kachel::Notiz).unwrap());
    bis(|| offen("Einkauf"), "die gezeigte Notiz ist offen");
    zu("notizen");

    // eine andere Notiz öffnen: die Kachel zeigt sie, auch nach dem Neustart
    assert!(kern::datei::starten("/sys/notizen", "/sd0/1/ESP32-OS/Notizen/Werkstatt.txt") > 0);
    bis(|| widgets::stand().notiz.is_some_and(|n| n.titel == "Werkstatt"), "folgt dem Programm");
    bis(|| ini().contains("widget_note=/sd0/1/ESP32-OS/Notizen/Werkstatt.txt"), "gemerkt");
    // verkleinert: Der Tipp auf die Kachel holt dieses Fenster zurück, statt
    // dieselbe Notiz ein zweites Mal zu öffnen (eines überschriebe das andere)
    let slot = sys::fenster_liste().iter().find(|f| f.titel.contains("Werkstatt")).unwrap().slot;
    sys::minimieren(0, slot as u32);
    std::thread::sleep(Duration::from_millis(700));
    f.tippen(widget_mitte(Kachel::Notiz).unwrap());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(kern::liste().iter().filter(|p| p.name == "notizen" && !p.endet).count(), 1, "nur ein Fenster");
    assert!(sys::fenster_liste().iter().any(|f| f.slot == slot && !f.minimiert), "wieder da");
    zu("notizen");

    // Fotos: das kaputte wird übersprungen, das andere kommt danach
    let fotos = karte.join("ESP32-OS/Fotos");
    std::fs::create_dir_all(&fotos).unwrap();
    std::fs::write(fotos.join("a_gruen.png"), bild(0x2E8B40)).unwrap();
    std::fs::write(fotos.join("b_kaputt.png"), b"kein Bild").unwrap();
    std::fs::write(fotos.join("c_rot.png"), bild(0xC03A2B)).unwrap();
    let mut gesehen = Vec::new();
    for _ in 0..2 {
        let vorher = fotorahmen::KACHEL_NUMMER.load(Relaxed);
        fotorahmen::kachel_weiter();
        bis(|| fotorahmen::KACHEL_NUMMER.load(Relaxed) != vorher, "nächstes Foto");
        std::thread::sleep(Duration::from_millis(1600));
        let pfad = fotorahmen::kachel_pfad().unwrap();
        let (r, g, _) = unten();
        assert_eq!(r > g, pfad.ends_with("c_rot.png"), "{pfad}: Bild auf dem Schirm");
        gesehen.push(pfad);
    }
    gesehen.sort();
    assert_eq!(gesehen, ["/sd0/1/ESP32-OS/Fotos/a_gruen.png", "/sd0/1/ESP32-OS/Fotos/c_rot.png"]);
    // fürs Vergleichsbild immer dasselbe
    while !fotorahmen::kachel_pfad().unwrap().ends_with("a_gruen.png") {
        let vorher = fotorahmen::KACHEL_NUMMER.load(Relaxed);
        fotorahmen::kachel_weiter();
        bis(|| fotorahmen::KACHEL_NUMMER.load(Relaxed) != vorher, "nächstes Foto");
    }
    std::thread::sleep(Duration::from_millis(1600));
    foto("z103_notiz_foto");
    f.tippen(widget_mitte(Kachel::Foto).unwrap());
    bis(|| offen("a_gruen.png"), "das gezeigte Foto ist offen");
    zu("bildbetrachter");

    // in „Dateien“ gelöscht: nach spätestens einer Minute die nächste Notiz
    std::fs::remove_file(notizen.join("Werkstatt.txt")).unwrap();
    kern::zeit::unix_setzen(kern::zeit::unix() + 60);
    bis(|| widgets::stand().notiz.is_some_and(|n| n.titel == "Einkauf"), "andere Notiz");

    // aus: das Bild ist wieder frei
    assert!(desktop::konfig::widgets_setzen(Kachel::Uhr.bit()));
    bis(|| fotorahmen::KACHEL_NUMMER.load(Relaxed) == 0 && fotorahmen::kachel_pfad().is_none(), "Foto freigegeben");
    assert!(widget_mitte(Kachel::Notiz).is_none());
    // im Stil „KolibriOS“ gibt es beide nicht
    assert!(desktop::konfig::widgets_setzen(0x1C1));
    desktop::konfig::laden();
    assert_eq!(widgets::AN.load(Relaxed) & 0x1C0, 0x1C0, "nach dem Neustart noch an");
    desktop::konfig::stil_setzen(kern::thema::OLDSCHOOL);
    bis(|| widget_mitte(Kachel::Notiz).is_none() && widget_mitte(Kachel::Foto).is_none(), "nicht im alten Stil");
    assert!(kern::neue_abstuerze().is_empty());
    let _ = std::fs::remove_dir_all(&basis);
}
