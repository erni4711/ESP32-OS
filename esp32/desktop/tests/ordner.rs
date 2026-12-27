//! Z125-Nachweis (PC): Ordner auf dem Desktop per Touch. Beim Anordnen ein
//! Symbol mitten auf ein anderes ziehen macht einen Ordner, ein drittes
//! kommt dazu; Tippen öffnet ihn, ein Programm darin startet; umbenennen,
//! ein Programm herausnehmen, auflösen. Aus dem Startmenü legt ein langer
//! Druck ein Programm auf den Desktop und nimmt es wieder weg.

use core::sync::atomic::Ordering::Relaxed;
use desktop::anordnung::{X0, Y0, ZH, ZW};
use desktop::gesten::Gesten;
use desktop::ordner;
use desktop::shell::{ORDNEN, ordner_mitte, symbol_mitte};
use desktop::tastatur::{sondertaste, tastenmitte};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Fenster {:?}, ini {}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>(), desktop::konfig::anordnung());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn halten(&mut self, (x, y): (i32, i32), ms: u64) {
        let mut d = 0;
        while d <= ms {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            warten(5);
        }
        self.t += ms + 50;
        self.g.schritt(self.t, [None, None]);
        warten(60);
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        warten(200);
    }
    fn tippen(&mut self, p: (i32, i32)) {
        self.halten(p, 80);
    }
    /// Finger aufsetzen, nach `b` ziehen; `foto` am Ziel vor dem Loslassen.
    fn ziehen(&mut self, a: (i32, i32), b: (i32, i32), bild: Option<&str>) {
        let n = 12;
        for i in 0..=n {
            let p = (a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 30;
            warten(40);
        }
        if let Some(n) = bild {
            foto(n);
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 100;
        warten(60);
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        warten(400);
    }
}

fn foto(name: &str) {
    warten(400);
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn offen(titel: &str) -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == titel)
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn zu(name: &str) {
    for p in kern::liste().iter().filter(|p| p.name == name) {
        kern::zwangsbeenden(p.pid, 2000);
    }
    bis(|| !laeuft(name), name);
    warten(300);
}

/// Mitte der Zelle (Spalte, Zeile).
fn zelle(c: i32, r: i32) -> (i32, i32) {
    (X0 + c * ZW + ZW / 2, Y0 + r * ZH + ZH / 2)
}

fn knopf(programm: &str, id: u32) -> (i32, i32) {
    desktop::ui::knopf_holen(programm, id).unwrap_or_else(|| panic!("{programm}: Knopf {id} fehlt"))
}

/// Alle Ordner, wie gespeichert.
fn gespeichert() -> Vec<ordner::Ordner> {
    ordner::lesen(&desktop::konfig::ordner())
}

/// Knopf `id` des offenen Kontextmenüs, gleich welchem Programm es gehört.
fn im_menue(id: u32) -> Option<(i32, i32)> {
    kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().filter(|f| f.klappe).filter_map(|f| f.fenster.as_ref()).find(|f| f.ebene > 0)?;
        let k = f.knoepfe.iter().find(|k| k.id == id)?;
        Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
    })
}

fn anordnen(f: &mut Finger, wo: (i32, i32)) {
    f.halten(wo, 700);
    warten(300);
    f.tippen(knopf("@icon", 11));
    bis(|| ORDNEN.load(Relaxed), "Modus Anordnen");
    warten(400);
}

#[test]
fn ordner_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z125_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=1\nstyle=glass\nlang=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 23) * 86_400 + 8 * 3600 + 30 * 60);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    warten(2500);
    let _ = desktop::konfig::stil_setzen(0);
    warten(1500);
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Rechner auf Uhr ziehen: ein Ordner an der Stelle der Uhr
    let (von, ziel) = (symbol_mitte("rechner").unwrap(), symbol_mitte("uhr").unwrap());
    anordnen(&mut f, von);
    f.ziehen(von, ziel, Some("z125_hinein"));
    assert!(ORDNEN.load(Relaxed));
    assert_eq!(gespeichert()[0].apps, ["uhr", "rechner"]);
    assert_eq!(ordner_mitte(1), Some(ziel));
    assert!(symbol_mitte("rechner").is_none() && symbol_mitte("uhr").is_none());
    // am Rand abgelegt tauschen zwei Symbole wie bisher
    let (info, dateien) = (symbol_mitte("info").unwrap(), symbol_mitte("dateimanager").unwrap());
    f.ziehen(info, (dateien.0 - 45, dateien.1), None);
    assert_eq!((symbol_mitte("info"), symbol_mitte("dateimanager")), (Some(dateien), Some(info)));
    assert_eq!(gespeichert().len(), 1);
    // ein drittes und ein viertes kommen dazu
    f.ziehen(symbol_mitte("kalender").unwrap(), ziel, None);
    f.ziehen(symbol_mitte("notizen").unwrap(), ziel, None);
    assert_eq!(gespeichert()[0].apps, ["uhr", "rechner", "kalender", "notizen"]);
    foto("z125_anordnen");
    // den Ordner selbst verschieben
    f.ziehen(ziel, zelle(3, 3), None);
    assert_eq!(ordner_mitte(1), Some(zelle(3, 3)));
    // fertig: Tipp auf eine leere Zelle
    let leer = (0..4).flat_map(|c| (0..4).map(move |r| zelle(c, r))).find(|&z| ordner_mitte(1) != Some(z) && desktop::anwendungen().iter().all(|a| symbol_mitte(a.programm) != Some(z))).unwrap();
    f.tippen(leer);
    bis(|| !ORDNEN.load(Relaxed), "Modus beendet");
    foto("z125_desktop");

    // öffnen, Programm darin starten: der Ordner schliesst
    f.tippen(ordner_mitte(1).unwrap());
    bis(|| offen("@ordner"), "Ordner offen");
    foto("z125_offen");
    f.tippen(knopf("@ordner", ordner::K_APP + 1));
    bis(|| laeuft("rechner") && !laeuft("@ordner"), "Rechner läuft, Ordner zu");
    zu("rechner");
    // Tipp daneben schliesst ihn
    f.tippen(ordner_mitte(1).unwrap());
    bis(|| offen("@ordner"), "Ordner offen (2)");
    warten(300);
    f.tippen((40, 200));
    bis(|| !laeuft("@ordner"), "Ordner zu (2)");
    assert!(sys::fenster_liste().iter().all(|w| w.ebene != 0), "der Tipp startete nichts: {:?}", sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());

    // „Abbrechen“ im Dialog über dem Ordner
    f.tippen(ordner_mitte(1).unwrap());
    bis(|| offen("@ordner"), "Ordner offen (2b)");
    warten(300);
    f.tippen(knopf("@ordner", ordner::K_NAME));
    bis(|| sys::tastatur_soll().0, "Name eingeben (2b)");
    warten(400);
    let dialog = kern::fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().find(|f| f.rueckfrage)?.fenster.as_ref()?;
        let k = f.knoepfe.iter().find(|k| k.id == 3)?;
        Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
    });
    let abbrechen = dialog.expect("Abbrechen");
    // langer Druck ins Textfeld: Das Menü (Kopieren, Einfügen, …) nimmt Tipps
    // an, und einer daneben schliesst nur dieses
    let feld = (abbrechen.0 - 200, abbrechen.1);
    f.halten(feld, 700);
    bis(|| im_menue(13).is_some(), "Menü im Textfeld");
    warten(300);
    f.tippen(im_menue(13).unwrap());
    bis(|| im_menue(13).is_none(), "„Alles wählen“ angetippt");
    f.halten(feld, 700);
    bis(|| im_menue(13).is_some(), "Menü im Textfeld (2)");
    warten(300);
    f.tippen((600, 40));
    bis(|| im_menue(13).is_none(), "Menü im Textfeld zu");
    warten(300);
    assert!(sys::tastatur_soll().0, "die Tastatur bleibt");
    assert!(laeuft("@ordner") && !laeuft("uhr"), "der Dialog bleibt");
    f.tippen(abbrechen);
    bis(|| !sys::tastatur_soll().0, "Dialog zu");
    warten(300);
    assert!(laeuft("@ordner") && gespeichert()[0].name.is_empty(), "der Ordner bleibt offen");
    f.tippen((40, 200));
    bis(|| !laeuft("@ordner"), "Ordner zu (2b)");

    // auch ein langer Druck daneben schliesst ihn, ohne Menü darunter
    f.tippen(ordner_mitte(1).unwrap());
    bis(|| offen("@ordner"), "Ordner offen (2c)");
    warten(300);
    f.halten((40, 200), 700);
    bis(|| !laeuft("@ordner"), "Ordner zu (2c)");
    assert!(im_menue(10).is_none(), "kein Menü vom Desktop");
    // und das Startmenü
    f.tippen(ordner_mitte(1).unwrap());
    bis(|| offen("@ordner"), "Ordner offen (2d)");
    warten(300);
    f.tippen((40, 340));
    bis(|| offen("ESP32-OS") && !laeuft("@ordner"), "Startmenü statt Ordner");
    warten(400);
    f.halten((600, 60), 700);
    bis(|| !laeuft("@menu"), "langer Druck neben das Startmenü");
    assert!(im_menue(10).is_none(), "kein Menü vom Desktop (2)");
    // Doppeltipp: ein Ordner, nicht zwei
    for _ in 0..2 {
        assert!(kern::datei::starten("/sys/@ordner", "1") > 0);
    }
    bis(|| offen("@ordner"), "Ordner offen (2e)");
    warten(500);
    assert_eq!(kern::liste().iter().filter(|p| p.name == "@ordner" && !p.endet).count(), 1);
    f.tippen((40, 200));
    bis(|| !laeuft("@ordner"), "Ordner zu (2e)");

    // umbenennen: Tipp auf den Namen
    f.tippen(ordner_mitte(1).unwrap());
    bis(|| offen("@ordner"), "Ordner offen (3)");
    warten(300);
    f.tippen(knopf("@ordner", ordner::K_NAME));
    bis(|| sys::tastatur_soll().0, "Name eingeben");
    warten(400);
    let oben = desktop::tastatur::oben();
    // der alte Name ist nicht gewählt: erst löschen
    let (x, y) = sondertaste("rueck", 640);
    for _ in 0..12 {
        f.tippen((x, oben + y));
    }
    for c in "alltag".chars() {
        let (_, x, y) = tastenmitte(c, 640).unwrap();
        f.tippen((x, oben + y));
    }
    let (x, y) = sondertaste("enter", 640);
    f.tippen((x, oben + y));
    bis(|| gespeichert()[0].name == "Alltag", "umbenannt, von selbst gross");
    bis(|| !sys::tastatur_soll().0, "Tastatur weg");
    foto("z125_umbenannt");

    // langer Druck auf ein Programm: aus dem Ordner nehmen
    f.halten(knopf("@ordner", ordner::K_APP), 700);
    warten(300);
    foto("z125_programm_menue");
    f.tippen(knopf("@ordner", 11));
    bis(|| symbol_mitte("uhr").is_some(), "Uhr wieder auf dem Desktop");
    assert_eq!(gespeichert()[0].apps, ["rechner", "kalender", "notizen"]);
    bis(|| !laeuft("@ordner"), "Ordner zu (4)");
    warten(500);

    // langer Druck auf den Ordner: auflösen, das erste erbt die Stelle
    let stelle = ordner_mitte(1).unwrap();
    f.halten(stelle, 700);
    warten(300);
    foto("z125_ordner_menue");
    f.tippen(knopf("@icon", 13));
    bis(|| gespeichert().is_empty(), "aufgelöst");
    assert_eq!(symbol_mitte("rechner"), Some(stelle));
    assert!(symbol_mitte("kalender").is_some() && symbol_mitte("notizen").is_some());
    warten(600);

    // Startmenü: langer Druck auf „App-Store“ → auf den Desktop
    assert!(symbol_mitte("appstore").is_none());
    f.tippen((40, 340));
    bis(|| offen("ESP32-OS"), "Startmenü");
    warten(400);
    let p = desktop::shell::menue_eintrag_mitte("appstore").expect("App-Store im Startmenü");
    f.halten(p, 700);
    warten(300);
    foto("z125_startmenue");
    f.tippen(knopf("@menu", 11));
    bis(|| symbol_mitte("appstore").is_some(), "App-Store auf dem Desktop");
    assert_eq!(desktop::konfig::desktop_apps(), "+appstore");
    assert!(laeuft("@menu"), "das Menü bleibt offen");
    bis(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == "@notify" && f.fenster.is_some())), "Hinweis");
    warten(500);
    foto("z125_dazu");
    // Kontextmenü über dem Startmenü: Ein Tipp daneben, auf ein anderes
    // Programm, schliesst nur das Kontextmenü
    f.halten(p, 700);
    warten(300);
    assert!(desktop::ui::knopf_mitte("@menu", 11).is_some_and(|m| m != p), "Kontextmenü offen");
    f.tippen(desktop::shell::menue_eintrag_mitte("notizen").unwrap());
    warten(400);
    assert!(laeuft("@menu") && !laeuft("notizen"), "nur das Kontextmenü ging zu");
    assert_eq!(kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.klappe && f.fenster.is_some()).count()), 1, "das Kontextmenü ist zu");
    // (der Hinweis liegt noch über der Uhr)
    bis(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().all(|f| f.name != "@notify" || f.fenster.is_none())), "Hinweis weg");
    // Tipp daneben schliesst das Menü und öffnet nichts vom Desktop
    // darunter (dort liegt das Widget mit der Uhr)
    f.tippen((600, 60));
    bis(|| !laeuft("@menu"), "Menü zu");
    warten(500);
    assert!(!laeuft("uhr") && sys::fenster_liste().iter().all(|w| w.ebene != 0), "nichts gestartet");
    warten(300);
    // und wieder weg, diesmal vom Desktop aus
    f.halten(symbol_mitte("appstore").unwrap(), 700);
    warten(300);
    f.tippen(knopf("@icon", 12));
    bis(|| symbol_mitte("appstore").is_none(), "App-Store weg");
    assert_eq!(desktop::konfig::desktop_apps(), "");

    // voller Desktop: Ein Ordner mit vier Programmen löst sich nicht auf,
    // solange die drei übrigen keinen Platz haben (sonst wichen Widgets)
    let _ = desktop::konfig::ordner_setzen("7=:uhr,rechner,kalender,notizen");
    let _ = desktop::konfig::desktop_apps_setzen("+umrechner;+radio;+rss;+appstore;+schach;+sudoku;+vier;+minenfeld;+solitaer;+paare");
    assert!(!ordner::platz_fuer(3) && !ordner::platz_fuer_neues(), "frei: {}", ordner::desktop_programme().len());
    ordner::aufloesen(7);
    assert_eq!(gespeichert().len(), 1, "der Ordner bleibt");
    // Ein Programm darin gibt es (gerade) nicht: Der Ordner behält seine Stelle
    let _ = desktop::konfig::ordner_setzen("7=:uhr,rechner");
    let _ = desktop::konfig::desktop_apps_setzen("-rechner");
    assert!(ordner_mitte(7).is_some() && symbol_mitte("uhr").is_none());
    let _ = desktop::konfig::ordner_setzen("");
    let _ = desktop::konfig::desktop_apps_setzen("");

    // Schnelleinstellungen: genauso
    assert!(kern::datei::starten("/sys/@schnell", "") > 0);
    bis(|| offen("@schnell"), "Schnelleinstellungen");
    warten(500);
    f.tippen(symbol_mitte("info").unwrap());
    bis(|| !laeuft("@schnell"), "Schnelleinstellungen zu");
    warten(500);
    assert!(!laeuft("info"), "Info startete nicht");
    f.tippen(symbol_mitte("info").unwrap());
    bis(|| laeuft("info"), "der nächste Tipp startet Info");
    zu("info");

    // Stil „KolibriOS“: keine Ordner, alle Programme einzeln
    assert!(ordner::hinein("uhr", desktop::anordnung::Teil::App("rechner")).is_some());
    assert!(symbol_mitte("uhr").is_none());
    let _ = desktop::konfig::stil_setzen(2);
    warten(1500);
    assert!(symbol_mitte("uhr").is_some() && symbol_mitte("rechner").is_some() && ordner_mitte(1).is_none());
    // mehr Programme, als spaltenweise Platz haben: Alle bleiben zu sehen
    let _ = desktop::konfig::widgets_setzen(0);
    let _ = desktop::konfig::anordnung_setzen("");
    let _ = desktop::konfig::desktop_apps_setzen("+umrechner;+radio;+rss;+appstore;+schach;+sudoku");
    let alle = ordner::desktop_programme();
    assert!(alle.len() > 18, "{}", alle.len());
    for a in &alle {
        let (x, y) = symbol_mitte(a.programm).unwrap();
        assert!(x < 600 && y < 310, "{} bei {x}, {y}", a.programm);
    }
    assert!(kern::neue_abstuerze().is_empty());
    let _ = std::fs::remove_dir_all(&wurzel);
}
