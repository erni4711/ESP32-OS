//! Z95: Die Netzsuche läuft im Hintergrund. Während sie dauert, nehmen die
//! Einstellungen Tipps sofort an (vorher standen sie so lange still); das
//! Ergebnis erscheint von selbst, auch nach einem Seitenwechsel, und das
//! Fenster lässt sich mitten in der Suche schliessen.

use desktop::einstellungen::{self, Seite, seiten_knopf};
use desktop::gesten::Gesten;
use kern::wlan::{self, Netz, Sicherheit, Simulation};
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const SUCHE: Duration = Duration::from_millis(2500);

fn bis(sek: f32, mut f: impl FnMut() -> bool, was: &str) -> Duration {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed().as_secs_f32() < sek, "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
    }
    t.elapsed()
}

fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 40, 80] {
        g.schritt(*t + d, [Some((x, y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 130;
    g.schritt(*t, [None, None]);
    *t += 700;
    g.schritt(*t, [None, None]);
}

/// Steht der Knopf gerade da? (`knopf_holen` rollte und wartete selbst.)
fn knopf(id: u32) -> Option<(i32, i32)> {
    desktop::ui::knopf_mitte("einstellungen", id)
}

/// Mitte des Knopfs; wartet, falls die Seite gerade neu gezeichnet wird.
fn mitte(id: u32) -> (i32, i32) {
    bis(1.0, || knopf(id).is_some(), "Knopf");
    knopf(id)
        .or_else(|| {
            std::thread::sleep(Duration::from_millis(40));
            knopf(id)
        })
        .unwrap_or_else(|| panic!("Knopf {id}"))
}

fn da() -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == "Settings")
}

#[test]
fn einstellungen_bleiben_bedienbar() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z95_suche_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    let netz = |n: &str, rssi| Netz { ssid: n.into(), rssi, kanal: 6, sicherheit: Sicherheit::Wpa2, ax: false };
    let sim = Simulation::neu(vec![(netz("Heimnetz", -45), "x".into()), (netz("Nachbar", -70), "y".into())]).mit_suchdauer(SUCHE);
    assert!(wlan::treiber_setzen(Box::new(sim)));
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("einstellungen").unwrap();
    bis(8.0, da, "Einstellungen offen");
    let (mut g, mut t) = (Gesten::default(), 1000u64);
    let erste_zeile = einstellungen::WLAN + desktop::wlan::ZEILE;

    // WLAN-Seite: die Suche beginnt
    bis(5.0, || knopf(seiten_knopf(Seite::Wlan)).is_some(), "Seitenleiste");
    tippen(&mut g, &mut t, mitte(seiten_knopf(Seite::Wlan)));
    let beginn = Instant::now();
    bis(1.5, || knopf(einstellungen::WLAN + desktop::wlan::SUCHEN).is_some(), "WLAN-Seite steht");
    assert!(knopf(erste_zeile).is_none(), "noch nichts gefunden");
    // mitten in der Suche: andere Seite, sofort
    tippen(&mut g, &mut t, mitte(seiten_knopf(Seite::Anzeige)));
    let weg = bis(1.0, || knopf(einstellungen::WLAN + desktop::wlan::SUCHEN).is_none(), "andere Seite während der Suche");
    assert!(beginn.elapsed() < SUCHE, "erst nach der Suche ({weg:?})");
    // zurück: das Ergebnis kommt von selbst, ohne zweite Suche
    tippen(&mut g, &mut t, mitte(seiten_knopf(Seite::Wlan)));
    bis(5.0, || knopf(erste_zeile + 1).is_some(), "Netze erscheinen");
    assert!(beginn.elapsed() < SUCHE * 2, "nur einmal gesucht");
    // noch einmal suchen: die Liste bleibt solange stehen
    tippen(&mut g, &mut t, mitte(einstellungen::WLAN + desktop::wlan::SUCHEN));
    std::thread::sleep(Duration::from_millis(300));
    assert!(knopf(erste_zeile).is_some(), "Liste bleibt während der Suche");
    // Schliessen mitten in der Suche: Fenster weg, Programm endet sauber
    let pid = kern::prozess::liste().iter().find(|p| p.name == "einstellungen").map(|p| p.pid).unwrap();
    tippen(&mut g, &mut t, (612, 24));
    // sofort, nicht erst nach der Suche: sie gehört dem System, sonst bliebe der
    // Speicher des Programms (6 MB) so lange belegt
    bis(1.2, || !da() && kern::prozess::liste().iter().all(|p| p.pid != pid), "geschlossen und beendet");
    // und wieder öffnen geht
    kern::starte_name("einstellungen").unwrap();
    bis(8.0, da, "wieder offen");
}
