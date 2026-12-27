//! Z54-Nachweis (PC, 640×360 wie am Board): Suche im Startmenü. Startmenü →
//! „Suchen...“ (Touch); ohne Eingabe stehen die zuletzt benutzten Programme
//! da; Eingabe über die Bildschirmtastatur filtert; Tipp auf den Treffer
//! startet das Programm und merkt es als zuletzt benutzt.

use desktop::gesten::Gesten;
use desktop::suche;
use desktop::tastatur::tastenmitte;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, (x, y): (i32, i32)) {
        let mut d = 0;
        while d <= 80 {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == titel)
}

fn knopf(titel: &str, id: u32) -> (i32, i32) {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let s = w.fenster_liste().into_iter().find(|f| f.titel == titel).unwrap_or_else(|| panic!("Fenster {titel}")).slot;
            let fe = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
            let k = fe.knoepfe.iter().find(|k| k.id == id).unwrap_or_else(|| panic!("Knopf {id} in {titel}"));
            (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
        })
    })
}

fn tippen_text(f: &mut Finger, text: &str) {
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in text.chars() {
        let (_, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        f.tippen((x, oben + y));
    }
}

fn treffer_mitte(i: usize) -> (i32, i32) {
    let (x, y, w, h) = suche::treffer_lage(i, 640);
    (x + w / 2, y + h / 2)
}

fn suche_oeffnen(f: &mut Finger) {
    desktop::shell::starten("@menu");
    bis(|| offen("ESP32-OS"), "Startmenü");
    std::thread::sleep(Duration::from_millis(500));
    f.tippen(desktop::shell::menue_eintrag_mitte("@suche").expect("Eintrag Suchen"));
    bis(|| offen("Search"), "Suche");
    std::thread::sleep(Duration::from_millis(500));
}

#[test]
fn suche_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z54_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\nrecent=uhr,rechner\n").unwrap();
    // Z143: was die Suche auf der Karte findet
    let sd = wurzel.join("sd");
    let lang = format!("Gartenbuch\n{}Zuletzt: Rhabarber teilen", "Beete lockern, Wasser nachfüllen.\n".repeat(400));
    for (n, t) in [
        ("ESP32-OS/Notizen/Gartenbuch.txt", lang.as_str()),
        ("ESP32-OS/Notizen/Velo.txt", "Velo\nSchlauch 28 Zoll"),
        ("ESP32-OS/Notizen/Werkstatt.txt", "Werkstatt\nLampe links, VELO zum Service bringen"),
        ("ESP32-OS/Notizen/Einkauf.txt", "Einkauf\nMilch"),
        ("ESP32-OS/Musik/Wintermorgen.mp3", "x"),
        ("ESP32-OS/Papierkorb/Velo alt.txt", "x"),
        ("Bilder/Velotour.jpg", "x"),
        ("Bilder/Velo.xyz", "x"),
    ] {
        std::fs::create_dir_all(sd.join(n).parent().unwrap()).unwrap();
        std::fs::write(sd.join(n), t).unwrap();
    }
    // was der Browser geladen hat, liegt immer im internen Speicher
    std::fs::create_dir_all(wurzel.join("Downloads")).unwrap();
    std::fs::write(wurzel.join("Downloads/Fahrplan.pdf"), "x").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::zeit::zone_setzen(3600, true);
    kern::zeit::unix_setzen(kern::zeit::utc_aus_lokal(kern::zeit::tage_aus_datum(2026, 12, 21) * 86_400 + 7 * 3600 + 12 * 60 + 5));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Startmenü: „Suchen...“ steht zuerst
    desktop::shell::starten("@menu");
    bis(|| offen("ESP32-OS"), "Startmenü");
    foto("z54_menue");
    desktop::shell::starten("@menu");
    bis(|| !offen("ESP32-OS"), "Startmenü zu");

    suche_oeffnen(&mut f);
    // ohne Eingabe: zuletzt benutzt zuerst
    bis(|| suche::angezeigt().starts_with("uhr,rechner,"), "zuletzt benutzt");
    foto("z54_suche_leer");
    tippen_text(&mut f, "kal");
    bis(|| suche::angezeigt() == "kalender", "Treffer kal");
    foto("z54_suche_kal");
    f.tippen(treffer_mitte(0));
    bis(|| offen("Calendar"), "Kalender gestartet");
    bis(|| !offen("Search"), "Suche zu");
    let ini = desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap();
    assert!(ini.contains("recent=kalender,uhr,rechner"), "{ini}");
    f.tippen(knopf("Calendar", 1));
    bis(|| !offen("Calendar"), "Kalender zu");

    // wieder öffnen: Kalender jetzt vorne; deutscher Name findet auch
    suche_oeffnen(&mut f);
    bis(|| suche::angezeigt().starts_with("kalender,uhr,rechner"), "zuletzt neu");
    tippen_text(&mut f, "rechn");
    bis(|| suche::angezeigt().starts_with("rechner"), "Treffer rechn");
    // nichts gefunden, dann Schliessen
    tippen_text(&mut f, "q");
    bis(|| suche::angezeigt().is_empty(), "nichts gefunden");
    foto("z54_suche_nichts");
    f.tippen(knopf("Search", 2));
    bis(|| !offen("Search"), "Suche geschlossen");

    // Der Tastaturknopf der Taskleiste auf dem leeren Desktop: auch die Suche,
    // sonst käme das Getippte nirgends an
    f.tippen(desktop::ui::knopf_mitte("@taskbar", 3).expect("Tastaturknopf"));
    bis(|| offen("Search") && sys::tastatur_soll().0, "Suche vom Tastaturknopf");
    tippen_text(&mut f, "kal");
    bis(|| suche::angezeigt() == "kalender", "Treffer kal");
    f.tippen(knopf("Search", 2));
    bis(|| !offen("Search"), "Suche geschlossen");

    // Ohne Tastatur liegt darunter der Desktop: Ein Tipp dorthin schliesst die
    // Suche wie das Startmenü, sonst bliebe sie hinter dem Programm liegen
    suche_oeffnen(&mut f);
    let (x, y) = desktop::tastatur::sondertaste("weg", 640);
    f.tippen((x, desktop::tastatur::oben() + y));
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    std::thread::sleep(Duration::from_millis(500));
    assert!(offen("Search"), "die Suche bleibt mit ihren Treffern");
    // (und wie dieses hat sie in der Taskleiste keinen Eintrag)
    let eintraege = kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|z| z.name == "@taskbar").filter_map(|z| z.fenster.as_ref()).flat_map(|f| &f.knoepfe).filter(|k| k.id >= 100).count()));
    assert_eq!(eintraege, 0, "Einträge in der Taskleiste");
    f.tippen((372, 262));
    bis(|| !offen("Search"), "Tipp auf den Desktop schliesst die Suche");

    // Z143: Notizen (Name und Text), Termine und Dateien; nicht, was im
    // Papierkorb liegt oder sich nicht öffnen lässt
    let heute = kern::zeit::tage_aus_datum(2026, 12, 21);
    let termin = |tage: i64, titel: &str| desktop::termine::Termin { tag: heute + tage, minute: 600, vorher: None, titel: titel.into() };
    assert!(desktop::termine::speichern(&[termin(-3, "Velo geholt"), termin(3, "Velo abholen")]));
    suche_oeffnen(&mut f);
    tippen_text(&mut f, "velo");
    bis(|| suche::angezeigt() == "#Velo,#Velo abholen,#Velotour.jpg,#Werkstatt", "Treffer velo");
    foto("z143_suche");
    f.tippen(treffer_mitte(3));
    bis(|| offen("Werkstatt"), "Notiz geöffnet");
    f.tippen(knopf("Werkstatt", 1));
    bis(|| !offen("Werkstatt"), "Notiz zu");
    suche_oeffnen(&mut f);
    tippen_text(&mut f, "abh");
    bis(|| suche::angezeigt() == "#Velo abholen", "Treffer abh");
    f.tippen(treffer_mitte(0));
    bis(|| desktop::kalender::tag_zuletzt() == 24, "der Tag im Kalender");
    foto("z143_termin");
    // (auch das letzte Wort einer langen Notiz)
    suche_oeffnen(&mut f);
    tippen_text(&mut f, "rhab");
    bis(|| suche::angezeigt() == "#Gartenbuch", "Ende einer langen Notiz");
    f.tippen(knopf("Search", 2));
    bis(|| !offen("Search"), "Suche geschlossen");
    suche_oeffnen(&mut f);
    tippen_text(&mut f, "fahrp");
    bis(|| suche::angezeigt() == "#Fahrplan.pdf", "aus dem Browser geladen");
    f.tippen(knopf("Search", 2));
    bis(|| !offen("Search"), "Suche geschlossen");
    suche_oeffnen(&mut f);
    tippen_text(&mut f, "wint");
    bis(|| suche::angezeigt() == "#Wintermorgen.mp3", "Musik");
    f.tippen(knopf("Search", 2));
    bis(|| !offen("Search"), "Suche geschlossen");

    // „Timer“ und „Wecker“ öffnen die Uhr gleich dort, auch wenn sie offen ist
    use desktop::uhr::K_T_START;
    let start = || kern::fenster::knopf_mitte("uhr", K_T_START).is_some();
    for (wort, timer) in [("timer", true), ("wecker", false)] {
        suche_oeffnen(&mut f);
        tippen_text(&mut f, wort);
        bis(|| suche::angezeigt() == "uhr", "Treffer Uhr");
        f.tippen(treffer_mitte(0));
        bis(|| !offen("Search") && offen("Clock") && start() == timer, wort);
    }
    assert!(kern::neue_abstuerze().is_empty());
}
