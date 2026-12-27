//! Z59-Nachweis (PC, 640×360): Nachrichten (RSS) per Touch. Startmenü →
//! Nachrichten; die Vorgabe-Feeds laden (feste Antworten statt
//! Netz), Liste wischen, Meldung öffnen und im Text wischen, Fehler beim
//! zweiten Feed und „Neu laden“, Feed über das Menü entfernen, neuen
//! Atom-Feed über die Bildschirmtastatur anlegen, zuletzt gar kein Feed.

use desktop::gesten::Gesten;
use desktop::rss;
use desktop::tastatur::tastenmitte;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Abrufe des Feeds, der nicht antwortet (404).
static VERSUCHE_SRF: AtomicU32 = AtomicU32::new(0);
/// kein Netz: jeder Abruf scheitert
static OHNE_NETZ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn rss_feed() -> String {
    let mut s = String::from(r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>Tagesschau</title>"#);
    for i in 1..=12 {
        let text = if i == 5 {
            (1..=40).map(|k| format!("Satz {k} der langen Meldung mit etwas mehr Text.")).collect::<Vec<_>>().join(" ")
        } else {
            format!("Kurzer Text zur Meldung {i}.")
        };
        s.push_str(&format!(
            "<item><title>Meldung {i}: Wichtiges &amp; Neues aus aller Welt</title><link>https://example.org/{i}</link><description><![CDATA[<p>{text}</p>]]></description><pubDate>Mon, 21 Dec 2026 {:02}:30:00 +0100</pubDate></item>",
            8 + i % 10
        ));
    }
    s + "</channel></rss>"
}

struct Fest;
impl kern::abruf::Abrufer for Fest {
    fn text(&self, url: &str) -> Result<(i32, String), String> {
        if OHNE_NETZ.load(Relaxed) {
            return Err("ESP_ERR_HTTP_CONNECT".into());
        }
        if url.contains("tagesschau.de") {
            return Ok((200, rss_feed()));
        }
        if url.contains("srf.ch") {
            VERSUCHE_SRF.fetch_add(1, Relaxed);
            return Ok((404, String::new()));
        }
        if url == "https://example.org/feed" {
            return Ok((200, r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Beispiel</title><entry><title>Atom eins</title><link href="https://example.org/a1"/><summary>Erster Eintrag</summary><updated>2026-12-21T07:00:00Z</updated></entry><entry><title>Atom zwei</title><link href="https://example.org/a2"/><summary>Zweiter</summary></entry></feed>"#.into()));
        }
        Err(format!("unbekannt: {url}"))
    }
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; Zustand {}; Fenster {:?}", rss::zuletzt(), sys::fenster_liste().iter().map(|w| w.titel.clone()).collect::<Vec<_>>());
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

    fn wischen(&mut self, von: (i32, i32), nach: (i32, i32)) {
        for i in 0..=12 {
            let p = (von.0 + (nach.0 - von.0) * i / 12, von.1 + (nach.1 - von.1) * i / 12);
            self.g.schritt(self.t + 20 * i as u64, [Some(p), None]);
            std::thread::sleep(Duration::from_millis(8));
        }
        self.t += 260;
        self.g.schritt(self.t, [None, None]);
        self.t += 700;
        std::thread::sleep(Duration::from_millis(250));
        // Blättern malt nur die Liste neu: Schliessen und Minimieren bleiben
        let n = kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|z| z.name == "rss").filter_map(|z| z.fenster.as_ref()).map(|f| f.knoepfe.iter().filter(|k| k.system).count()).max());
        assert_eq!(n, Some(2), "Knöpfe der Titelleiste");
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

/// Oberkante der Bildschirmtastatur (sie weicht dem Eingabefeld aus).
fn tastatur_oben() -> i32 {
    desktop::tastatur::oben()
}

fn tippe(f: &mut Finger, text: &str) {
    bis(|| sys::tastatur_soll().0, "Tastatur erscheint");
    std::thread::sleep(Duration::from_millis(300));
    let oben = tastatur_oben();
    let sonder = |n: &str| {
        let (x, y) = desktop::tastatur::sondertaste(n, 640);
        (x, oben + y)
    };
    for c in text.chars() {
        let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("keine Taste für {c}"));
        match ebene {
            // Umschalt gilt für eine Taste
            "gross" => {
                f.tippen(sonder("shift"));
                f.tippen((x, oben + y));
            }
            "sonder" => {
                f.tippen(sonder("123"));
                f.tippen((x, oben + y));
                f.tippen(sonder("123"));
            }
            _ => f.tippen((x, oben + y)),
        }
    }
}

const DIALOG_OK: (i32, i32) = (20 + 5 + 380 + 45, 48 + 3 + 21);

/// Bildschirm-Mitte eines Knopfs; rollt ihn ins Bild.
fn knopf(id: u32) -> (i32, i32) {
    desktop::ui::knopf_holen("rss", id).unwrap_or_else(|| panic!("Knopf {id} fehlt; {}", rss::zuletzt()))
}

/// Eintrag `i` des offenen Kontextmenüs (zweites Fenster des Programms, ohne
/// Titel).
fn kontext_eintrag(i: u32) -> (i32, i32) {
    kontextmenue()[i as usize]
}

fn kontextmenue() -> Vec<(i32, i32)> {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == "rss" && !p.endet).map(|p| p.pid).collect();
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            w.fenster_liste()
                .into_iter()
                .filter_map(|f| w.slots[f.slot].as_ref())
                .filter(|z| pids.contains(&z.pid))
                .filter_map(|z| z.fenster.as_ref())
                .filter(|fe| fe.titel.is_empty())
                .map(|fe| (10..).map_while(|id| fe.knoepfe.iter().find(|k| k.id == id && !k.system)).map(|k| (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)).collect::<Vec<_>>())
                .find(|k| !k.is_empty())
                .expect("Kontextmenü")
        })
    })
}

fn ini(wurzel: &Path) -> String {
    desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default()
}

#[test]
fn nachrichten_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z59_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nwidgets=0\n").unwrap();
    assert!(kern::abruf::abrufer_setzen(Box::new(Fest)));
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Gleich nach dem Einschalten startet das WLAN noch: auch da „WLAN
    // einrichten“; ist es verbunden, laden die Meldungen von selbst
    OHNE_NETZ.store(true, Relaxed);
    kern::starte_name("rss").unwrap();
    bis(|| offen("News") && !rss::meldung().is_empty() && desktop::ui::knopf_mitte("rss", rss::K_WLAN).is_some(), "WLAN startet noch");
    assert!(desktop::ui::knopf_mitte("rss", rss::K_LADEN).is_none(), "nichts, was ohne WLAN nicht hilft");
    let netz = kern::wlan::Netz { ssid: "Zuhause".into(), rssi: -48, kanal: 6, sicherheit: kern::wlan::Sicherheit::Wpa2, ax: false };
    assert!(kern::wlan::treiber_setzen(Box::new(kern::wlan::Simulation::neu(vec![(netz, "geheim123".into())]))));
    let verbinden = |was: &str| {
        OHNE_NETZ.store(false, Relaxed);
        kern::wlan::verbinden("Zuhause", "geheim123", false).unwrap();
        let t0 = Instant::now();
        bis(
            || {
                let _ = kern::wlan::wache(t0.elapsed().as_millis() as u64);
                rss::zuletzt().starts_with("Feed 0, Meldungen 12,")
            },
            was,
        );
    };
    verbinden("beim ersten Verbinden geladen");
    kern::zwangsbeenden(kern::liste().iter().find(|p| p.name == "rss").unwrap().pid, 2000);
    bis(|| !offen("News"), "Fenster zu");

    // Startmenü → Nachrichten (RSS)
    f.tippen((40, 340));
    std::thread::sleep(Duration::from_millis(600));
    f.tippen(desktop::shell::menue_eintrag_mitte("rss").expect("rss im Startmenü"));
    bis(|| offen("News"), "Fenster");
    bis(|| rss::zuletzt().starts_with("Feed 0, Meldungen 12,"), "Tagesschau geladen");
    foto("z59_liste");

    // blättern: nach oben wischen schiebt die Liste, nach unten zurück
    f.wischen((320, 270), (320, 130));
    bis(|| !rss::zuletzt().contains("oben 0,"), "geblättert");
    f.wischen((320, 130), (320, 290));
    f.wischen((320, 130), (320, 290));
    bis(|| rss::zuletzt().contains("oben 0,"), "zurückgeblättert");
    // Meldung 5 (langer Text) liegt unten ausserhalb: hinrollen, antippen
    let p = knopf(rss::K_MELDUNG + 4);
    f.tippen(p);
    bis(|| rss::zuletzt().contains("offen Some(4)"), "Meldung offen");
    bis(|| rss::zuletzt().ends_with("Text 0"), "von vorn");
    foto("z59_meldung");
    f.wischen((320, 270), (320, 130));
    bis(|| !rss::zuletzt().ends_with("Text 0"), "im Text geblättert");
    foto("z59_meldung_weiter");
    // 64 Bit: kein Browser → Meldung statt Absturz (32 Bit hat einen, er
    // käme als Fenster davor)
    if cfg!(target_pointer_width = "64") {
        f.tippen(knopf(rss::K_BROWSER));
        bis(|| rss::meldung() == "No browser on this device", "ohne Browser eine Meldung");
        foto("z59_ohne_browser");
    }
    f.tippen(knopf(rss::K_ZURUECK));
    bis(|| rss::zuletzt().contains("offen None"), "zurück zur Liste");
    assert!(rss::meldung().is_empty(), "die Meldung ist weg");

    // zweiter Feed: HTTP 404 → Meldung, keine Liste; „Neu laden“ versucht es
    // noch einmal
    f.tippen(knopf(rss::K_REITER + 1));
    bis(|| rss::zuletzt().starts_with("Feed 1, Meldungen 0,"), "SRF gewählt");
    bis(|| rss::meldung().contains("no longer at this address"), "Fehler angezeigt");
    foto("z59_fehler");
    // die Meldung folgt der Sprache, ohne dass neu geladen wird
    desktop::konfig::sprache_setzen(kern::sprache::Sprache::Deutsch);
    bis(|| rss::meldung() == "Den Feed gibt es unter dieser Adresse nicht mehr.", "Meldung auf Deutsch");
    desktop::konfig::sprache_setzen(kern::sprache::Sprache::Englisch);
    bis(|| rss::meldung() == "The feed is no longer at this address.", "Meldung wieder auf Englisch");
    let vorher = VERSUCHE_SRF.load(Relaxed);
    f.tippen(knopf(rss::K_LADEN));
    bis(|| VERSUCHE_SRF.load(Relaxed) == vorher + 1 && rss::meldung().contains("no longer at this address"), "noch einmal versucht");

    // offenen Reiter antippen → Menü ohne „Abbrechen“; daneben tippen
    // schliesst es und ändert nichts
    f.tippen(knopf(rss::K_REITER + 1));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(kontextmenue().len(), 2, "Neu laden, Feed entfernen");
    f.tippen((60, 300));
    std::thread::sleep(Duration::from_millis(300));
    assert!(rss::zuletzt().starts_with("Feed 1,") && rss::meldung().contains("no longer at this address"), "{}", rss::zuletzt());
    // dasselbe Menü über „…“ → „Feed entfernen“
    f.tippen(knopf(rss::K_MEHR));
    std::thread::sleep(Duration::from_millis(500));
    foto("z59_reitermenue");
    f.tippen(kontext_eintrag(1));
    bis(|| ini(&wurzel).contains("rss=Tagesschau=https://www.tagesschau.de/infoservices/alle-meldungen-100~rss2.xml;heise=https://www.heise.de/rss/heise-atom.xml"), "SRF entfernt");

    // „+“: Adresse und Name über die Bildschirmtastatur
    f.tippen(knopf(rss::K_NEU));
    bis(|| offen("Feed address (e.g. example.org/feed)"), "Dialog Adresse");
    // ohne „https://“: die App ergänzt es
    tippe(&mut f, "example.org/feed");
    foto("z59_neu");
    f.tippen(DIALOG_OK);
    bis(|| offen("Name of the feed"), "Dialog Name");
    f.tippen(DIALOG_OK);
    bis(|| rss::zuletzt().starts_with("Feed 2, Meldungen 2,"), "Atom-Feed geladen");
    bis(|| ini(&wurzel).contains(";example.org=https://example.org/feed"), "neuer Feed gespeichert");
    foto("z59_atom");
    // alle Feeds entfernen: Hinweis und „Feed hinzufügen“ bleiben
    for _ in 0..3 {
        f.tippen(knopf(rss::K_MEHR));
        std::thread::sleep(Duration::from_millis(500));
        f.tippen(kontext_eintrag(1));
        std::thread::sleep(Duration::from_millis(300));
    }
    bis(|| ini(&wurzel).lines().any(|z| z == "rss="), "kein Feed mehr");
    foto("z59_ohne_feeds");
    f.tippen(knopf(rss::K_NEU));
    bis(|| offen("Feed address (e.g. example.org/feed)"), "Dialog Adresse");
    kern::zwangsbeenden(kern::liste().iter().find(|p| p.name == "rss").unwrap().pid, 2000);
    bis(|| !offen("News"), "Fenster zu");

    // Z124: ohne WLAN führt ein Knopf zu den Einstellungen; ist es da, laden
    // die Meldungen von selbst
    OHNE_NETZ.store(true, Relaxed);
    kern::wlan::trennen();
    desktop::konfig::rss_setzen("Tagesschau=https://www.tagesschau.de/xml/rss2/");
    kern::starte_name("rss").unwrap();
    bis(|| offen("News") && rss::zuletzt().starts_with("Feed 0, Meldungen 0,") && !rss::meldung().is_empty(), "ohne WLAN");
    std::thread::sleep(Duration::from_millis(300));
    foto("z124_nachrichten_ohne_wlan");
    f.tippen(knopf(rss::K_WLAN));
    bis(|| kern::liste().iter().any(|p| p.name == "einstellungen"), "Einstellungen offen");
    std::thread::sleep(Duration::from_millis(500));
    kern::zwangsbeenden(kern::liste().iter().find(|p| p.name == "einstellungen").unwrap().pid, 2000);
    verbinden("nach dem Verbinden geladen");
    // Netz da, der Feed antwortet nicht: ein Satz statt des Kürzels vom Netzteil
    OHNE_NETZ.store(true, Relaxed);
    kern::zwangsbeenden(kern::liste().iter().find(|p| p.name == "rss").unwrap().pid, 2000);
    bis(|| !offen("News"), "Fenster zu");
    kern::starte_name("rss").unwrap();
    bis(|| rss::meldung() == "The feed doesn't answer. Try again later.", "verständliche Meldung");
    foto("z_nachrichten_antwortet_nicht");
    assert!(kern::neue_abstuerze().is_empty());
}

