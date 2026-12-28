//! Z82: Systemoberfläche in allen Zuständen als Bilder (Werkzeug, kein
//! Vergleich): Schreibtisch, Leiste, Menüs, Insel, Mitteilungen, Sperre,
//! Übersicht, Tastatur, Rückfragen, Ersteinrichtung und jede Seite der
//! Einstellungen mit WLAN-Liste, Fehlern, leeren und langen Texten.
//!
//! `Z82_BILDER`: Ordner für die Bilder (sonst nur ein kurzer Lauf)
//! `Z82_MASS`: 4, 5 oder 8 (Viertel) wie in `z81_ansicht.rs`
//! `Z82_STILE`: Buchstaben der Stile wie in `z81_ansicht.rs` (a–i), Vorgabe `a`
//! `Z82_NUR`: Namen der Szenen, mit Komma getrennt (Anfang genügt)
//! `Z82_SPRACHE`: `en` oder `de`

use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use desktop::gesten::Gesten;
use desktop::{einstellungen, konfig, sperre};
use kern::wlan::{Netz, Sicherheit, Treiber, Zustand};
use kern::{KernAlloc, sys};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Knöpfe sichtbarer Fenster, die schmaler oder niedriger als 40 Punkte sind.
fn kleine_ziele() -> Vec<(String, u32, i32, i32)> {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let offen = w.slots.iter().flatten().filter_map(|s| s.fenster.as_ref()).filter(|f| !f.minimiert);
            offen.flat_map(|f| f.knoepfe.iter().filter(|k| k.w < 40 || k.h < 40).map(|k| (f.titel.clone(), k.id, k.w, k.h))).collect()
        })
    })
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        warten(10);
    }
}

fn laeuft(name: &str) -> bool {
    kern::liste().iter().any(|p| p.name == name && !p.endet)
}

fn da(name: &str) -> bool {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    sys::fenster_liste().iter().any(|f| pids.contains(&f.pid) && !f.minimiert)
}

fn zu(name: &str) {
    for p in kern::liste().iter().filter(|p| p.name == name).map(|p| p.pid).collect::<Vec<_>>() {
        kern::zwangsbeenden(p, 2000);
    }
    bis(|| !laeuft(name), name);
    warten(150);
}

fn start(name: &str, arg: &str) {
    let r = kern::datei::starten(&format!("/sys/{name}"), arg);
    assert!(r > 0, "{name}: {r}");
    bis(|| da(name), name);
    warten(450);
}

// ------------------------------------------------------------------- WLAN

/// Was der gestellte Funk meldet: 0 getrennt, 1 verbunden, 2 verbindet,
/// 3 startet, 4 Suche scheitert, 5 nichts gefunden, 6 Passwort falsch.
static FUNK: AtomicU8 = AtomicU8::new(1);
/// Suche dauert so viele Zehntelsekunden.
static SUCHE: AtomicU8 = AtomicU8::new(0);

struct Funk;

fn netze() -> Vec<Netz> {
    let n = |s: &str, rssi, sicherheit, ax| Netz { ssid: s.into(), rssi, kanal: 6, sicherheit, ax };
    vec![
        n("Heimnetz", -45, Sicherheit::Wpa2Wpa3, true),
        n("Gast", -60, Sicherheit::Offen, false),
        n("Nachbarschaftshaus Obergeschoss links", -71, Sicherheit::Wpa2, false),
        n("Altes Gerät", -80, Sicherheit::Wep, false),
        n("Firma", -83, Sicherheit::Firma, false),
        n("Büro", -88, Sicherheit::Wpa3, true),
    ]
}

impl Treiber for Funk {
    fn zustand(&self) -> Zustand {
        let f = FUNK.load(Relaxed);
        let mut z = Zustand { bereit: f != 3, verbindet: f == 2, verbunden: f == 1, grund: if f == 6 { 15 } else { 0 }, ..Default::default() };
        if f == 1 {
            (z.ip, z.dns, z.rssi, z.he) = ([192, 168, 178, 120], [192, 168, 178, 1], -45, true);
        }
        z
    }
    fn suchen(&self) -> Result<Vec<Netz>, i32> {
        warten(u64::from(SUCHE.load(Relaxed)) * 100);
        match FUNK.load(Relaxed) {
            4 => Err(-3),
            5 => Ok(Vec::new()),
            _ => Ok(netze()),
        }
    }
    fn verbinden(&self, _: &str, _: &str) -> Result<(), i32> {
        Ok(())
    }
    fn trennen(&self) {}
    fn laden(&self) -> Vec<(String, String)> {
        vec![("Heimnetz".into(), "geheim-1".into()), ("Gast".into(), String::new())]
    }
    fn sichern(&self, _: &[(String, String)]) -> bool {
        true
    }
}

/// Update-Quelle: 0 neue Fassung, 1 aktuell, 2 Fehler.
static UPDATE: AtomicU8 = AtomicU8::new(0);

struct Quelle;

impl kern::aktualisierung::Quelle for Quelle {
    fn neueste(&self) -> Result<kern::aktualisierung::Freigabe, String> {
        let version = match UPDATE.load(Relaxed) {
            0 => "v99.0",
            1 => "v1.0.0",
            _ => return Err(kern::sprache::t("The server cannot be reached. Does this Wi-Fi have internet access?", "Der Server ist nicht erreichbar. Hat dieses WLAN Internet?").into()),
        };
        Ok(kern::aktualisierung::Freigabe { version: version.into(), bild_url: String::new(), pruef_url: String::new() })
    }
    fn installieren(&self, _: &kern::aktualisierung::Freigabe, f: kern::aktualisierung::Fortschritt) -> Result<(), String> {
        f(40);
        warten(3000);
        Err(kern::sprache::t("Download damaged, not installed. Try again.", "Download beschädigt, nicht installiert. Versuche es nochmals.").into())
    }
}

/// Feste Wetterdaten.
struct Fest;
impl kern::abruf::Abrufer for Fest {
    fn text(&self, url: &str) -> Result<(i32, String), String> {
        if url.contains("api.open-meteo.com/v1/forecast") {
            return Ok((200, r#"{"current":{"time":"2026-12-22T14:30","temperature_2m":4.6,"relative_humidity_2m":81,"weather_code":61,"wind_speed_10m":12.3},"daily":{"time":["2026-12-22","2026-12-23","2026-12-24","2026-12-25","2026-12-26"],"weather_code":[61,3,0,71,95],"temperature_2m_max":[6.1,5.0,7.9,1.0,9.4],"temperature_2m_min":[1.2,-0.4,-2.0,-3.5,4.0]}}"#.into()));
        }
        Ok((404, String::new()))
    }
}

// ------------------------------------------------------------------ Finger

struct S {
    g: Gesten,
    t: u64,
    stil: char,
    ordner: Option<PathBuf>,
    nur: Vec<String>,
    sd: PathBuf,
}

impl S {
    fn halten(&mut self, p: (i32, i32), ms: u64) {
        let mut d = 0;
        while d <= ms {
            self.g.schritt(self.t + d, [Some(p), None]);
            d += 50;
            warten(5);
        }
        self.t += ms + 50;
        self.los();
    }
    fn los(&mut self) {
        self.g.schritt(self.t, [None, None]);
        warten(60);
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        warten(250);
    }
    fn tipp(&mut self, p: (i32, i32)) {
        self.halten(p, 80);
    }
    fn lang(&mut self, p: (i32, i32)) {
        self.halten(p, 1000);
    }
    /// Finger bewegen, ohne loszulassen.
    fn ziehen(&mut self, a: (i32, i32), b: (i32, i32)) {
        for i in 0..=12 {
            let p = (a.0 + (b.0 - a.0) * i / 12, a.1 + (b.1 - a.1) * i / 12);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 30;
            warten(15);
        }
        for _ in 0..8 {
            self.g.schritt(self.t, [Some(b), None]);
            self.t += 30;
            warten(8);
        }
    }
    fn wisch(&mut self, a: (i32, i32), b: (i32, i32)) {
        self.ziehen(a, b);
        self.los();
    }
    fn knopf(&mut self, programm: &str, id: u32) {
        let p = desktop::ui::knopf_holen(programm, id).unwrap_or_else(|| panic!("{programm}: Knopf {id}"));
        self.tipp(p);
    }
    fn foto(&self, name: &str) {
        warten(400);
        let s = kern::grafik::unscharf_seither();
        if !s.is_empty() {
            println!("vergrössert: {name}: {}", s.join(", "));
        }
        // Z82_ZIELE=1: Trefferflächen unter 40 Punkten (rund 7 mm am Waveshare)
        if std::env::var_os("Z82_ZIELE").is_some() {
            for (titel, id, b, h) in kleine_ziele() {
                println!("kleines Ziel: {name}: {titel} {id}: {b} × {h}");
            }
        }
        let Some(o) = &self.ordner else { return };
        let (w, h, px) = sys::foto();
        desktop::bild_schreiben(&o.join(format!("{name}_{}.png", self.stil)), &spatz::image::encode_png(w, h, &px));
    }
    fn dran(&self, name: &str) -> bool {
        let ja = self.nur.is_empty() || self.nur.iter().any(|n| name.starts_with(n.as_str()));
        if ja {
            println!("Szene {name} ({})", self.stil);
        }
        ja
    }
    fn einst(&self, seite: &str) {
        assert!(einstellungen::oeffnen(seite) > 0);
        bis(|| da("einstellungen"), "Einstellungen");
        warten(700);
    }
    /// Kontextmenü schliessen: Tippen neben das Menü.
    fn daneben(&mut self) {
        self.tipp((400, 6));
        warten(300);
    }
    fn alle_zu(&self) {
        // (auch Dialoge, die das Programm nicht selbst schliesst)
        for p in kern::liste() {
            if !p.endet && !matches!(p.name, "@icon" | "@taskbar" | "@tastatur" | "@start") {
                kern::zwangsbeenden(p.pid, 2000);
            }
        }
        sperre::GESPERRT.store(false, Relaxed);
        warten(300);
    }
}

fn minimieren(name: &str) {
    let pid = kern::liste().iter().find(|p| p.name == name && !p.endet).unwrap().pid;
    sys::minimieren(1, pid);
    warten(200);
}

// ------------------------------------------------------------------ Szenen

fn schreibtisch(s: &mut S) {
    if s.dran("desktop") {
        s.foto("desktop_1");
        let _ = konfig::widgets_setzen(1 | 2 | 1 << 6 | 1 << 8);
        warten(1200);
        s.foto("desktop_2_notiz_musik");
        let _ = konfig::widgets_setzen(1 << 5 | 1 << 7 | 4 | 8);
        warten(1800);
        s.foto("desktop_3_monat_foto");
        let _ = konfig::widgets_setzen(0x1FF);
        warten(1800);
        s.foto("desktop_4_stapel");
        let _ = konfig::widgets_setzen(0);
        warten(900);
        s.foto("desktop_5_ohne");
        let _ = konfig::widgets_setzen(15);
        warten(900);
    }
    if s.dran("bild") {
        for m in 1..5 {
            let _ = konfig::hintergrund_setzen(konfig::Hintergrund::Motiv(m));
            warten(1800);
            s.foto(&format!("bild_{m}"));
        }
        let _ = konfig::hintergrund_setzen(konfig::Hintergrund::Verlauf(0));
        warten(1200);
        s.foto("bild_5_verlauf");
        let _ = konfig::hintergrund_setzen(konfig::Hintergrund::Motiv(0));
        warten(1800);
    }
    if s.dran("frei") {
        s.lang((385, 265));
        s.foto("frei_menue");
        s.daneben();
    }
    if s.dran("ordnen") {
        let _ = konfig::ordner_setzen("1=:zahlenschieber,minenfeld;2=Unterwegs und zuhause:uhr,rechner,umrechner,kalender,notizen");
        desktop::shell::ORDNEN.store(false, Relaxed);
        desktop::shell::aussehen_anwenden();
        warten(1500);
        s.foto("ordner_auf_desktop");
        if let Some(p) = desktop::shell::ordner_mitte(2) {
            s.tipp(p);
            bis(|| da("@ordner"), "Ordner");
            warten(400);
            s.foto("ordner_offen");
            if let Some(q) = desktop::ui::knopf_mitte("@ordner", desktop::ordner::K_APP + 1) {
                s.lang(q);
                s.foto("ordner_menue");
                s.daneben();
            }
            s.alle_zu();
            s.lang(p);
            s.foto("ordner_langdruck");
            s.daneben();
        }
        s.lang((560, 250));
        s.tipp(kolibri::dialog::kontextmenue_mitte(560, 250, &desktop::shell::frei_menue(), 2));
        warten(900);
        s.foto("ordnen_1");
        let (a, b) = (desktop::shell::symbol_mitte("musik"), desktop::shell::symbol_mitte("dateimanager"));
        if let (Some(a), Some(b)) = (a, b) {
            s.ziehen(a, ((a.0 + b.0) / 2 + 30, a.1 + 40));
            s.foto("ordnen_2_gezogen");
            s.ziehen(((a.0 + b.0) / 2 + 30, a.1 + 40), b);
            s.foto("ordnen_3_hinein");
            s.ziehen(b, a);
            s.los();
        }
        // Tippen auf eine freie Stelle beendet es
        if desktop::shell::ORDNEN.load(Relaxed) {
            s.tipp((560, 250));
        }
        let _ = konfig::ordner_setzen("");
        let _ = konfig::anordnung_setzen("");
        desktop::shell::aussehen_anwenden();
        warten(1500);
    }
}

fn menues(s: &mut S) {
    if s.dran("menue") {
        for (i, o) in ["", "mehr", "spiele", "netz", "system"].iter().enumerate() {
            start("@menu", o);
            s.foto(&format!("menue_{i}{o}"));
            if i == 0 {
                if let Some(p) = desktop::startmenue::menue_eintrag_mitte("umrechner") {
                    s.lang(p);
                    s.foto("menue_langdruck");
                    s.daneben();
                }
            }
            s.alle_zu();
        }
    }
    if s.dran("suche") {
        start("@suche", "");
        warten(800);
        s.foto("suche_1_leer");
        for (n, text) in [("2_mu", "mu"), ("3_einst", "einst"), ("4_nichts", "qqqq"), ("5_rechnung", "12*3,5"), ("6_notiz", "ein")] {
            for _ in 0..12 {
                sys::eingabe::taste(8 << 8);
                warten(15);
            }
            text.chars().for_each(desktop::tastatur::senden);
            warten(700);
            s.foto(&format!("suche_{n}"));
        }
        s.alle_zu();
    }
}

fn leiste(s: &mut S) {
    if s.dran("leiste") {
        for n in ["rechner", "uhr", "notizen", "kalender", "musik", "wetter"] {
            start(n, "");
        }
        minimieren("wetter");
        s.foto("leiste_1");
        s.lang(desktop::leiste::fenster_eintrag_mitte(2));
        s.foto("leiste_2_menue");
        s.daneben();
        let mitte = desktop::leiste::fenster_eintrag_mitte(0);
        s.wisch((mitte.0 + 300, 340), (mitte.0 + 300, 150));
        warten(700);
        if da("@uebersicht") {
            s.foto("uebersicht_6");
            if let Some(p) = desktop::uebersicht::karte_mitte(1) {
                s.ziehen(p, (p.0, p.1 - 60));
                s.foto("uebersicht_zug");
                s.ziehen((p.0, p.1 - 60), p);
                s.los();
            }
        } else if !kern::thema::oldschool() {
            println!("Übersicht öffnet nicht");
        }
        s.alle_zu();
        for n in ["rechner", "uhr", "notizen", "kalender", "musik", "wetter", "malen", "radio", "umrechner", "pdfbetrachter"] {
            start(n, "");
        }
        s.foto("leiste_3_viele");
        // (der Stil KolibriOS hat keine Übersicht)
        if !kern::thema::oldschool() {
            start("@uebersicht", "");
            warten(500);
            s.foto("uebersicht_10");
            s.alle_zu();
            start("rechner", "");
            start("@uebersicht", "");
            warten(500);
            s.foto("uebersicht_1");
        }
        s.alle_zu();
    }
    if s.dran("zustand") {
        for (i, (akku, funk)) in [(76, 1u8), (9, 0), (100, 2), (255, 3)].into_iter().enumerate() {
            konfig::AKKU.store(akku, Relaxed);
            FUNK.store(funk, Relaxed);
            desktop::leiste::SPEICHER.store(i == 0, Relaxed);
            warten(900);
            s.foto(&format!("zustand_{i}"));
        }
        konfig::AKKU.store(76, Relaxed);
        FUNK.store(1, Relaxed);
        desktop::leiste::SPEICHER.store(false, Relaxed);
        warten(700);
    }
}

fn mitteilungen(s: &mut S) {
    let hinweis = |t: &str| {
        kern::datei::starten("/sys/@notify", t);
        warten(700);
    };
    if s.dran("schnell") {
        desktop::notify::verlauf_leeren();
        start("@schnell", "");
        s.foto("schnell_1");
        if let Some(p) = desktop::schnell::mitte("hell") {
            s.ziehen(p, (p.0, p.1 + 40));
            s.foto("schnell_2_regler");
            s.los();
            let _ = konfig::helligkeit_setzen(8);
        }
        s.alle_zu();
        konfig::LAUTSTAERKE.store(0, Relaxed);
        FUNK.store(0, Relaxed);
        warten(600);
        start("@schnell", "");
        s.foto("schnell_3_aus_stumm");
        s.alle_zu();
        konfig::LAUTSTAERKE.store(6, Relaxed);
        FUNK.store(1, Relaxed);
    }
    if s.dran("hinweis") {
        hinweis("\"Zeichnung gespeichert\\nIntern, Bilder\" -tqO >/rd/1/a.png");
        s.foto("hinweis_1_gespeichert");
        s.alle_zu();
        hinweis("'Kopiert' -qO");
        s.foto("hinweis_2_kurz");
        s.alle_zu();
        hinweis("\"Speicher fast voll\\nEinstellungen und Notizen gehen vielleicht verloren.\" -tdW >einstellungen storage");
        hinweis("\"Datei empfangen\\nFamilienfoto_Weihnachten_2026_mit_allen.jpg\" -tdD");
        hinweis("'Vom linken Rand nach innen wischen geht zurück.' -dI");
        s.foto("hinweis_3_drei");
        for p in kern::liste().iter().filter(|p| p.name == "@notify").map(|p| p.pid).collect::<Vec<_>>() {
            kern::zwangsbeenden(p, 2000);
        }
        warten(300);
        s.foto("hinweis_4_punkt");
        hinweis("\"Termin in 15 Minuten\\nZahnarzt, 14:30\" -tN");
        start("@schnell", "");
        s.foto("schnell_4_liste");
        s.alle_zu();
        desktop::notify::verlauf_leeren();
        hinweis("\"Termin in 15 Minuten\\nZahnarzt, 14:30\" -tN");
        start("@schnell", "");
        warten(200);
        s.foto("schnell_5_eine");
        if let Some(p) = desktop::ui::knopf_mitte("@schnell", desktop::schnell::K_LEEREN) {
            s.tipp(p);
            s.foto("schnell_6_leer");
        }
        s.alle_zu();
        desktop::notify::verlauf_leeren();
    }
    if s.dran("meldung") {
        desktop::shell::melden("Hinweis", "Kurz.");
        bis(|| da("@meldung"), "Meldung");
        s.foto("meldung_1_kurz");
        s.alle_zu();
        desktop::shell::absturz_melden("wetter", "index out of bounds: the len is 5 but the index is 7");
        bis(|| da("@meldung"), "Meldung");
        s.foto("meldung_2_absturz");
        s.alle_zu();
        let (titel, text) = desktop::shell::spieldaten_hinweis(konsole::SpielId::Doom, false);
        desktop::shell::melden(titel, &text);
        bis(|| da("@meldung"), "Meldung");
        s.foto("meldung_3_spiel");
        s.alle_zu();
        start("info", "");
        s.foto("info");
        s.alle_zu();
    }
}

fn insel(s: &mut S) {
    // (der Stil KolibriOS hat keine Pille)
    if !s.dran("insel") || kern::thema::oldschool() {
        return;
    }
    kern::starte_name("uhr").unwrap();
    bis(|| desktop::ui::knopf_holen("uhr", desktop::uhr::K_REITER + 2).is_some(), "Uhr offen");
    s.knopf("uhr", desktop::uhr::K_REITER + 2);
    s.knopf("uhr", desktop::uhr::K_T_START);
    warten(500);
    minimieren("uhr");
    bis(|| da("@insel"), "Pille");
    warten(600);
    s.foto("insel_1_timer");
    s.knopf("@insel", desktop::insel::K_OEFFNEN);
    bis(|| da("@inselkarte"), "Karte");
    s.foto("insel_2_karte");
    zu("@inselkarte");
    konfig::LAUTSTAERKE.store(0, Relaxed);
    kern::datei::starten("/sys/musik", "/sd0/1/ESP32-OS/Musik/Testton 1.mp3");
    bis(|| desktop::musik::zustand().1, "Musik spielt");
    warten(500);
    minimieren("musik");
    warten(1500);
    s.foto("insel_3_musik");
    s.knopf("@insel", desktop::insel::K_OEFFNEN);
    bis(|| da("@inselkarte"), "Karte");
    warten(400);
    s.foto("insel_4_karte_zwei");
    zu("@inselkarte");
    warten(400);
    start("@schnell", "");
    s.foto("insel_5_schnell");
    zu("@schnell");
    sperre::sperren();
    bis(|| da("@sperre"), "Sperre");
    warten(700);
    s.foto("sperre_musik");
    konfig::LAUTSTAERKE.store(6, Relaxed);
    s.alle_zu();
}

fn sperrbild(s: &mut S) {
    if !s.dran("sperre") {
        return;
    }
    for u in 0..desktop::uhrstile::NAMEN.len() as u8 {
        desktop::uhrstile::UHR.store(u, Relaxed);
        sperre::sperren();
        bis(|| da("@sperre"), "Sperre");
        warten(700);
        s.foto(&format!("sperre_{u}"));
        if u == 0 {
            desktop::uhr::KLINGELN.store(1, Relaxed);
            warten(900);
            s.foto("sperre_wecker");
            desktop::uhr::KLINGELN.store(2, Relaxed);
            warten(900);
            s.foto("sperre_timer");
            desktop::uhr::KLINGELN.store(0, Relaxed);
        }
        sperre::MODUS.store(sperre::SPERRE_AN | sperre::ALWAYS_ON, Relaxed);
        sperre::schoner_meldung(true);
        warten(1300);
        s.foto(&format!("ruhe_{u}"));
        sperre::schoner_meldung(false);
        sperre::MODUS.store(0, Relaxed);
        s.alle_zu();
    }
    desktop::uhrstile::UHR.store(0, Relaxed);
    sperre::PIN.store(sperre::pin_pruefsumme("1234"), Relaxed);
    sperre::sperren();
    bis(|| da("@sperre"), "Sperre");
    warten(700);
    s.tipp(sperre::knopf_mitte(sperre::ENTSPERREN));
    warten(400);
    s.foto("sperre_pin");
    for z in [1, 2, 3] {
        s.tipp(sperre::knopf_mitte(sperre::ZIFFER + z));
    }
    s.foto("sperre_pin_drei");
    s.tipp(sperre::knopf_mitte(sperre::ZIFFER + 9));
    s.tipp(sperre::knopf_mitte(sperre::OK));
    warten(300);
    s.foto("sperre_pin_falsch");
    s.alle_zu();
    sperre::PIN.store(0, Relaxed);
}

fn tastatur(s: &mut S) {
    if !s.dran("tastatur") {
        return;
    }
    start("notizen", "/rd/1/Notizen/Einkauf.txt");
    if !sys::tastatur_soll().0 {
        s.tipp((300, 200));
        warten(500);
    }
    s.foto("tastatur_1");
    let oben = desktop::tastatur::oben();
    for (n, was) in [("2_gross", "shift"), ("3_sonder", "123")] {
        let (x, y) = desktop::tastatur::sondertaste(was, 640);
        s.tipp((x, oben + y));
        s.foto(&format!("tastatur_{n}"));
        s.tipp((x, oben + y));
    }
    if let Some((_, x, y)) = desktop::tastatur::tastenmitte('e', 640) {
        s.ziehen((x, oben + y), (x, oben + y));
        warten(700);
        s.foto("tastatur_4_akzente");
        s.los();
    }
    s.alle_zu();
}

fn dialoge(s: &mut S) {
    if s.dran("dialog") {
        s.einst("wallpaper");
        s.knopf("einstellungen", einstellungen::BILD);
        warten(900);
        s.foto("dialog_1_bild");
        s.alle_zu();
        s.einst("power");
        s.knopf("einstellungen", einstellungen::PIN);
        warten(900);
        s.foto("dialog_2_pin");
        s.alle_zu();
        s.einst("wifi");
        warten(900);
        s.knopf("einstellungen", einstellungen::WLAN + desktop::wlan::ZEILE + 2);
        warten(900);
        s.foto("dialog_3_passwort");
        s.alle_zu();
    }
}

/// Seite in ihrer ganzen Länge: Bild für Bild nach unten.
fn seite_ganz(s: &mut S, name: &str) {
    for i in 0..9 {
        s.foto(&format!("{name}_{i}"));
        let vorher = sys::foto().2;
        s.wisch((420, 270), (420, 100));
        warten(500);
        if sys::foto().2 == vorher {
            break;
        }
    }
}

fn einstellungsseiten(s: &mut S) {
    for (i, (_, seite, ..)) in einstellungen::SEITEN.iter().enumerate() {
        let name = format!("einst_{i:02}{seite}");
        if !s.dran(&name) {
            continue;
        }
        s.einst(seite);
        warten(700);
        if matches!(*seite, "style" | "power") {
            seite_ganz(s, &name);
        } else {
            s.foto(&name);
            s.wisch((420, 260), (420, 90));
            s.foto(&format!("{name}_unten"));
        }
        zu("einstellungen");
    }
    if s.dran("einst_x_wlan") {
        for (n, funk, suche) in [("getrennt", 0u8, 0u8), ("verbindet", 2, 0), ("startet", 3, 0), ("suche", 0, 30), ("fehler", 4, 0), ("leer", 5, 0)] {
            FUNK.store(funk, Relaxed);
            SUCHE.store(suche, Relaxed);
            warten(600);
            s.einst("wifi");
            warten(400);
            s.foto(&format!("einst_x_wlan_{n}"));
            zu("einstellungen");
        }
        SUCHE.store(0, Relaxed);
        FUNK.store(6, Relaxed);
        warten(600);
        s.einst("wifi");
        s.knopf("einstellungen", einstellungen::WLAN + desktop::wlan::ZEILE + 1);
        warten(900);
        s.foto("einst_x_wlan_passwort_falsch");
        if kern::thema::oldschool() {
            // dort blättern Pfeilknöpfe, vier Netze sind zu sehen
            s.knopf("einstellungen", einstellungen::WLAN + desktop::wlan::RUNTER);
            warten(300);
        }
        s.knopf("einstellungen", einstellungen::WLAN + desktop::wlan::ZEILE + 4);
        warten(500);
        s.foto("einst_x_wlan_firma");
        zu("einstellungen");
        FUNK.store(1, Relaxed);
        warten(600);
    }
    if s.dran("einst_x_update") {
        for (n, u) in [("neu", 0u8), ("aktuell", 1), ("fehler", 2)] {
            UPDATE.store(u, Relaxed);
            s.einst("system");
            s.knopf("einstellungen", einstellungen::UPDATE_SUCHEN);
            warten(400);
            s.foto(&format!("einst_x_update_{n}"));
            if u == 0 {
                s.knopf("einstellungen", einstellungen::UPDATE_INSTALLIEREN);
                warten(300);
                s.foto("einst_x_update_laedt");
                warten(3500);
                s.foto("einst_x_update_gescheitert");
            }
            zu("einstellungen");
        }
    }
    if s.dran("einst_x_speicher") {
        s.einst("storage");
        s.knopf("einstellungen", einstellungen::SICHERN);
        warten(900);
        s.foto("einst_x_speicher_gesichert");
        s.knopf("einstellungen", einstellungen::ZURUECKHOLEN);
        warten(400);
        s.foto("einst_x_speicher_frage");
        zu("einstellungen");
        let _ = std::fs::remove_dir_all(s.sd.join("ESP32-OS/Sicherung"));
    }
    if s.dran("einst_x_akku") {
        for (n, p) in [("wenig", 9u8), ("voll", 100), ("unbekannt", 255)] {
            konfig::AKKU.store(p, Relaxed);
            s.einst("battery");
            s.foto(&format!("einst_x_akku_{n}"));
            zu("einstellungen");
        }
        konfig::AKKU.store(76, Relaxed);
    }
    // KolibriOS hat dafür nur einen Umschalter
    if s.dran("einst_x_fotos") && !kern::thema::oldschool() {
        s.einst("power");
        s.knopf("einstellungen", einstellungen::ALWAYS_ON + 2);
        warten(400);
        s.foto("einst_x_fotos_leer");
        s.knopf("einstellungen", einstellungen::ALWAYS_ON);
        let _ = konfig::sperre_setzen(0);
        zu("einstellungen");
    }
}

fn einrichtung(s: &mut S) {
    if !s.dran("einrichtung") {
        return;
    }
    start("ersteinrichtung", "");
    for i in 0..7 {
        if i == 3 {
            warten(700);
        }
        s.foto(&format!("einrichtung_{i}"));
        if i < 6 {
            s.knopf("ersteinrichtung", desktop::ersteinrichtung::WEITER);
        }
    }
    s.alle_zu();
}

#[test]
fn systemoberflaeche_ansehen() {
    let ordner = std::env::var("Z82_BILDER").ok().map(PathBuf::from);
    let nur: Vec<String> = match std::env::var("Z82_NUR") {
        Ok(n) => n.split(',').map(str::to_string).collect(),
        // ohne Auftrag nur ein kurzer Lauf
        Err(_) if ordner.is_none() => vec!["zustand".into()],
        Err(_) => Vec::new(),
    };
    let wurzel = std::env::temp_dir().join(format!("esp32os_z82_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let (sys_dir, sd) = (wurzel.join("sys"), wurzel.join("sd"));
    for d in [sys_dir.join("settings"), sys_dir.join("Notizen"), sd.join("ESP32-OS/Musik"), sd.join("Bilder")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let en = std::env::var("Z82_SPRACHE").is_ok_and(|s| s == "en");
    std::fs::write(sys_dir.join("settings/esp32os.ini"), format!("[system]\nsetup=1\nlanguage={}\nwidgets=15\nwetter_ort=Zürich, Schweiz\nwetter_lat=47.37\nwetter_lon=8.54\n", if en { "en" } else { "de" })).unwrap();
    std::fs::write(sys_dir.join("settings/termine.txt"), "2026-12-22;18:00;60;Weihnachtsessen im Dorf\n").unwrap();
    std::fs::write(sys_dir.join("Notizen/Einkauf.txt"), "Milch\nBrot\nÄpfel\nZwei Kilogramm Kartoffeln vom Markt, dazu Rosmarin\n").unwrap();
    std::fs::write(sys_dir.join("Notizen/Ideen.txt"), "Glas").unwrap();
    let hier = Path::new(env!("CARGO_MANIFEST_DIR"));
    for n in ["Testton 1.mp3", "Testton 2.mp3"] {
        std::fs::copy(hier.join("tests/daten").join(n), sd.join("ESP32-OS/Musik").join(n)).unwrap();
    }
    for e in std::fs::read_dir(hier.join("tests/bilder")).unwrap().flatten().filter(|e| e.path().is_file()) {
        std::fs::copy(e.path(), sd.join("Bilder").join(e.file_name())).unwrap();
    }
    kern::init(&kern::PC, desktop::PROGRAMME);
    let mass = match std::env::var("Z82_MASS").as_deref() {
        Ok("5") => kern::mass::Mass::FUENF_VIERTEL,
        Ok("8") => kern::mass::Mass::ZWEI,
        _ => kern::mass::Mass::EINS,
    };
    kern::mass::display_setzen(mass);
    kern::fenster::bildschirm(640, if mass == kern::mass::Mass::FUENF_VIERTEL { 384 } else { 360 });
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &sys_dir);
    kern::datei::einhaengen("/rd/1", &sys_dir);
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::datei::speicher_info_setzen(|_| Some((30_000 << 20, 14_800 << 20)));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    konfig::AKKU.store(76, Relaxed);
    assert!(kern::wlan::treiber_setzen(Box::new(Funk)));
    assert!(kern::aktualisierung::quelle_setzen(Box::new(Quelle)));
    let _ = kern::abruf::abrufer_setzen(Box::new(Fest));
    // die Rolle der Firmware: WLAN-Wache und Ton
    std::thread::spawn(|| {
        let t0 = Instant::now();
        loop {
            kern::wlan::wache(t0.elapsed().as_millis() as u64);
            warten(100);
        }
    });
    std::thread::spawn(|| {
        loop {
            kern::ton::dazumischen(&mut [0i16; 512]);
            std::thread::sleep(Duration::from_micros(11_600));
        }
    });
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600 + 35 * 60);
    desktop::widgets::wetter_setzen_test(5.0, 61);
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(1500);
    let _ = konfig::wecker_setzen(6 * 60 + 45, true);
    warten(900);
    let stile = std::env::var("Z82_STILE").unwrap_or_else(|_| "a".into());
    let mut s = S { g: Gesten::default(), t: 1000, stil: 'a', ordner, nur, sd };
    for (buchstabe, stil, dunkel, art) in [('a', 0u8, false, 0u8), ('b', 0, true, 0), ('c', 0, false, 1), ('d', 1, false, 2), ('e', 2, false, 0), ('f', 2, true, 3), ('g', 0, false, 4), ('h', 0, true, 4), ('j', 1, true, 0)] {
        if !stile.contains(buchstabe) {
            continue;
        }
        s.stil = buchstabe;
        let _ = konfig::stil_setzen(stil);
        let _ = konfig::design_setzen(if dunkel { konfig::Design::Dunkel } else { konfig::Design::Hell });
        let _ = konfig::symbole_setzen(art);
        bis(|| kern::dunkel::AN.load(Relaxed) == dunkel, "Design");
        warten(1500);
        schreibtisch(&mut s);
        menues(&mut s);
        leiste(&mut s);
        mitteilungen(&mut s);
        insel(&mut s);
        sperrbild(&mut s);
        tastatur(&mut s);
        dialoge(&mut s);
        einstellungsseiten(&mut s);
        einrichtung(&mut s);
    }
    let ab = kern::neue_abstuerze();
    let _ = std::fs::remove_dir_all(&wurzel);
    assert!(ab.is_empty(), "Abstürze: {ab:?}");
}
