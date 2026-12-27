//! Q2: Wetter-App per Touch – Ortssuche über die Bildschirmtastatur (Taste
//! für Taste), Treffer antippen, Wetter und Vorschau erscheinen, Ort bleibt
//! gespeichert; ohne Netz eine verständliche Meldung. Der Abrufer liefert
//! feste Open-Meteo-Antworten (kein Netz im Test).
use desktop::gesten::Gesten;
use desktop::tastatur::{sondertaste, tastenmitte};
use desktop::wetter::{K_NAECHSTER, K_NEU, K_ORT, K_TAG, K_TREFFER, K_VORIGER, K_WLAN, K_ZURUECK};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

mod massstab;
use massstab::Foto;

#[global_allocator]
static A: KernAlloc = KernAlloc;

static NETZ: AtomicBool = AtomicBool::new(true);
/// Anfragen an die Ortssuche (leere Suche darf keine stellen)
static SUCHEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Z118: Stunden für vier Tage (der fünfte kommt ohne) wie von Open-Meteo:
/// nachmittags am wärmsten, gegen Abend Regen, nachts klar.
fn stunden() -> String {
    let (mut zeit, mut temp, mut code, mut regen, mut hell) = (vec![], vec![], vec![], vec![], vec![]);
    for (tag, (min, max)) in [(1.2, 6.1), (-0.4, 5.0), (-2.0, 7.9), (-3.5, 1.0)].into_iter().enumerate() {
        for h in 0..24 {
            zeit.push(format!("\"2026-11-{}T{h:02}:00\"", 25 + tag));
            let hoch: f64 = 0.5 - 0.5 * ((f64::from(h) - 3.0) / 24.0 * std::f64::consts::TAU).cos();
            temp.push(format!("{:.1}", min + (max - min) * hoch));
            let nass = if (13..21).contains(&h) { 90 - 15 * (17i32 - h).abs() } else { 0 };
            regen.push(nass.to_string());
            code.push(if nass > 40 { 61 } else if h > 9 { 2 } else { 0 }.to_string());
            hell.push(u8::from((8..17).contains(&h)).to_string());
        }
    }
    let l = |v: Vec<String>| v.join(",");
    format!(r#""hourly":{{"time":[{}],"temperature_2m":[{}],"weather_code":[{}],"precipitation_probability":[{}],"is_day":[{}]}}"#, l(zeit), l(temp), l(code), l(regen), l(hell))
}

/// Geladene Vorhersagen
static VORHERSAGEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct Fest;
impl kern::abruf::Abrufer for Fest {
    fn text(&self, url: &str) -> Result<(i32, String), String> {
        if !NETZ.load(Ordering::SeqCst) {
            return Err("ESP_ERR_HTTP_CONNECT".into());
        }
        if url.contains("geocoding-api.open-meteo.com") {
            SUCHEN.fetch_add(1, Ordering::SeqCst);
            // wie Open-Meteo: „zuerich“ ohne Treffer, „zürich“ mit
            // (der Name beginnt von selbst gross)
            let klein = url.to_lowercase();
            if klein.contains("name=zuerich") {
                return Ok((200, r#"{"generationtime_ms":0.4}"#.into()));
            }
            assert!(klein.contains("name=z%c3%bcrich"), "Suche: {url}");
            return Ok((200, r#"{"results":[{"name":"Zürich","latitude":47.36667,"longitude":8.55,"country":"Schweiz","admin1":"Zürich"},{"name":"Zurich","latitude":43.42,"longitude":-81.62,"country":"Kanada","admin1":"Ontario"}]}"#.into()));
        }
        if url.contains("api.open-meteo.com/v1/forecast") {
            assert!(url.contains("latitude=47.3667") && url.contains("longitude=8.5500"), "Vorhersage: {url}");
            assert!(url.contains("&hourly="), "mit Stunden: {url}");
            VORHERSAGEN.fetch_add(1, Ordering::SeqCst);
            return Ok((200, r#"{HOURLY,"current":{"time":"2026-11-25T14:30","temperature_2m":4.6,"relative_humidity_2m":81,"weather_code":61,"wind_speed_10m":12.3},"daily":{"time":["2026-11-25","2026-11-26","2026-11-27","2026-11-28","2026-11-29"],"weather_code":[61,3,0,71,95],"temperature_2m_max":[6.1,5.0,7.9,1.0,9.4],"temperature_2m_min":[1.2,-0.4,-2.0,-3.5,4.0]}}"#.replace("HOURLY", &stunden())));
        }
        Ok((404, String::new()))
    }
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Board-Zeitleiste (ms, x, y) für `Q2_AUTOPILOT_NEU=1`.
static BOARD: std::sync::Mutex<Vec<(u64, i32, i32)>> = std::sync::Mutex::new(Vec::new());
static BOARD_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(25_000);

fn board_tipp(x: i32, y: i32, warte: u64) {
    let t = BOARD_MS.fetch_add(warte, Ordering::SeqCst);
    BOARD.lock().unwrap().push((t, x, y));
}

fn tipp(g: &mut Gesten, t: &mut u64, x: i32, y: i32) {
    board_tipp(x, y, 400);
    g.schritt(*t, [Some((x, y)), None]);
    *t += 100;
    g.schritt(*t, [None, None]);
    for _ in 0..8 {
        *t += 20;
        g.schritt(*t, [None, None]);
        std::thread::sleep(Duration::from_millis(10));
    }
    *t += 400;
    std::thread::sleep(Duration::from_millis(120));
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(300));
    Foto::jetzt().ablegen(name);
}

fn titel_da(t: &str) -> bool {
    sys::fenster_liste().iter().any(|f| f.titel == t)
}

#[test]
fn wetter_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_q2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    for p in ["/sys", "/rd/1", "/sd0/1"] {
        kern::datei::einhaengen(p, &wurzel);
    }
    massstab::setzen();
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    assert!(kern::abruf::abrufer_setzen(Box::new(Fest)));
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    assert!(desktop::anwendungen().iter().any(|a| a.programm == "wetter" && a.auf_desktop), "Symbol auf dem Desktop");
    for p in ["@taskbar", "@tastatur"] {
        kern::starte_name(p).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    let mut g = Gesten::default();
    let mut t = 1000u64;

    // ohne gespeicherten Ort: gleich die Ortssuche (am Board über das
    // Startmenü: Startknopf, Eintrag „Wetter“)
    board_tipp(40, 340, 1500);
    let (mx, my) = desktop::shell::menue_eintrag_mitte("wetter").expect("Wetter im Menü");
    board_tipp(mx, my, 4000);
    let pid = kern::starte_name("wetter").unwrap();
    bis(|| sys::tastatur_soll().0, "Suchfeld mit Tastatur");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in "zuerich".chars() {
        let (_, x, y) = tastenmitte(c, 640).unwrap();
        tipp(&mut g, &mut t, x, oben + y);
    }
    let (x, y) = sondertaste("enter", 640);
    tipp(&mut g, &mut t, x, oben + y);
    BOARD_MS.fetch_add(10_000, Ordering::SeqCst); // Suche über WLAN (bis zwei Anfragen)
    bis(|| titel_da("Weather") && !sys::tastatur_soll().0, "Trefferliste");
    std::thread::sleep(Duration::from_millis(400));
    foto("q2_treffer");
    // erster Treffer
    let knopf = |id: u32| desktop::ui::knopf_holen("wetter", id).unwrap_or_else(|| panic!("Knopf {id}"));
    let (x, y) = knopf(K_TREFFER);
    tipp(&mut g, &mut t, x, y);
    std::thread::sleep(Duration::from_millis(600));
    foto("q2_wetter");
    // Z163: ein Fühler im Raum – seine Werte stehen rechts und gehen wieder
    let ohne = sys::foto().2;
    let raum = |z: i32, p: u32| desktop::fuehler::setzen(Some(desktop::fuehler::Messung { zehntelgrad: z, prozent: p }));
    raum(214, 48);
    bis(|| sys::foto().2 != ohne, "Werte im Raum");
    foto("z163_raum");
    desktop::fuehler::setzen(None);
    bis(|| sys::foto().2 == ohne, "Werte wieder weg");
    assert!(desktop::ui::knopf_mitte("wetter", K_ORT).is_some());
    if std::env::var_os("Q2_AUTOPILOT_NEU").is_some() {
        // Board: 8 s auf die Vorhersage warten, dann Foto
        let foto_s = (BOARD_MS.fetch_add(20_000, Ordering::SeqCst) + 8000) / 1000;
        let ap: Vec<String> = BOARD.lock().unwrap().iter().flat_map(|&(t, x, y)| [format!("{t}:{x}:{y}:1"), format!("{}:{x}:{y}:0", t + 120)]).collect();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../werkzeuge/board");
        std::fs::write(dir.join("q2_autopilot.txt"), ap.join(",")).unwrap();
        std::fs::write(dir.join("q2_fotos.txt"), format!("{foto_s}")).unwrap();
    }
    let ort = desktop::konfig::wetter_ort().expect("Ort gespeichert");
    assert_eq!(ort.name, "Zürich, Schweiz");

    // Z118: Tipp auf einen Tag zeigt seinen Verlauf, die Pfeile und Wischen
    // blättern, Zurück führt in die Übersicht
    let gibt = |id: u32| desktop::ui::knopf_mitte("wetter", id).is_some();
    let (x, y) = knopf(K_TAG);
    tipp(&mut g, &mut t, x, y);
    bis(|| gibt(K_NAECHSTER), "Verlauf von heute");
    assert!(!gibt(K_VORIGER) && !gibt(K_ORT), "heute ist der erste Tag");
    foto("z118_verlauf");
    let (x, y) = knopf(K_NAECHSTER);
    tipp(&mut g, &mut t, x, y);
    bis(|| gibt(K_VORIGER), "nächster Tag");
    foto("z118_morgen");
    // nach links wischen: noch einen weiter, dann ist beim vierten Schluss
    // (für den fünften fehlen die Stunden)
    for _ in 0..3 {
        for i in 0..=12 {
            g.schritt(t, [Some((500 - i * 25, 200)), None]);
            t += 16;
            std::thread::sleep(Duration::from_millis(8));
        }
        g.schritt(t, [None, None]);
        t += 600;
        std::thread::sleep(Duration::from_millis(700));
    }
    assert!(gibt(K_VORIGER) && !gibt(K_NAECHSTER), "beim letzten Tag mit Stunden");
    let (x, y) = knopf(K_ZURUECK);
    tipp(&mut g, &mut t, x, y);
    bis(|| gibt(K_ORT), "wieder die Übersicht");
    assert!(gibt(K_TAG + 3) && !gibt(K_TAG + 4), "nur Tage mit Stunden");

    // Trefferliste verlassen mit „Zurück“ (Review Q4): Knopf „Ort“, suchen,
    // Zurück → wieder die Wetteranzeige wie vorher, Ort unverändert
    let fenster = || Foto::jetzt().teil((20, 8, 600, 300));
    std::thread::sleep(Duration::from_millis(300));
    let vorher = fenster();
    let (x, y) = knopf(K_ORT);
    tipp(&mut g, &mut t, x, y);
    bis(|| sys::tastatur_soll().0, "Suchfeld mit Tastatur (2)");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    for c in "zuerich".chars() {
        let (_, x, y) = tastenmitte(c, 640).unwrap();
        tipp(&mut g, &mut t, x, oben + y);
    }
    let (x, y) = sondertaste("enter", 640);
    tipp(&mut g, &mut t, x, oben + y);
    bis(|| titel_da("Weather") && !sys::tastatur_soll().0, "Trefferliste (2)");
    std::thread::sleep(Duration::from_millis(400));
    let liste = fenster();
    assert_ne!(liste, vorher, "Trefferliste sichtbar");
    foto("q2_treffer_zurueck");
    let (x, y) = knopf(K_ZURUECK);
    tipp(&mut g, &mut t, x, y);
    std::thread::sleep(Duration::from_millis(400));
    assert!(fenster() == vorher, "nach Zurück wieder die Wetteranzeige");
    assert_eq!(desktop::konfig::wetter_ort().map(|o| o.name), Some("Zürich, Schweiz".to_string()));

    // Review 19.12. (Z16): leere Suche (nur Eingabe) fragt den Dienst nicht –
    // der Eingabedialog nimmt sie gar nicht an
    let anfragen = SUCHEN.load(Ordering::SeqCst);
    let (x, y) = knopf(K_ORT);
    tipp(&mut g, &mut t, x, y);
    bis(|| sys::tastatur_soll().0, "Suchfeld mit Tastatur (3)");
    std::thread::sleep(Duration::from_millis(300));
    let oben = desktop::tastatur::oben();
    let (x, y) = sondertaste("enter", 640);
    tipp(&mut g, &mut t, x, oben + y);
    std::thread::sleep(Duration::from_millis(400));
    assert!(titel_da("Search place"), "Eingabe bei leerem Feld: Dialog bleibt offen");
    assert_eq!(SUCHEN.load(Ordering::SeqCst), anfragen, "leere Suche ohne Anfrage");
    // „Abbrechen“
    let (x, y) = knopf(3);
    tipp(&mut g, &mut t, x, y);
    bis(|| !titel_da("Search place") && !sys::tastatur_soll().0, "Suche abgebrochen");
    assert_eq!(desktop::konfig::wetter_ort().map(|o| o.name), Some("Zürich, Schweiz".to_string()));
    kern::zwangsbeenden(pid, 2000);
    bis(|| !titel_da("Weather"), "Wetter zu");

    // Neustart: Ort aus den Einstellungen, ohne Netz → der letzte Stand
    // bleibt sichtbar, daneben steht, dass das WLAN fehlt (Z124)
    NETZ.store(false, Ordering::SeqCst);
    let pid = kern::starte_name("wetter").unwrap();
    bis(|| titel_da("Weather"), "Wetter offen");
    std::thread::sleep(Duration::from_millis(800));
    assert!(gibt(K_TAG) && !gibt(K_WLAN), "letzter Stand mit Verlauf");
    foto("z124_letzter_stand");
    // Andere Sprache: Auch der Hinweis neben dem Stand wechselt mit, wie in
    // einem frisch geöffneten Fenster
    desktop::konfig::sprache_setzen(kern::sprache::Sprache::Deutsch);
    std::thread::sleep(Duration::from_millis(800));
    let umgestellt = fenster();
    kern::zwangsbeenden(pid, 2000);
    bis(|| !titel_da("Weather") && !titel_da("Wetter"), "Wetter zu (deutsch)");
    let pid = kern::starte_name("wetter").unwrap();
    bis(|| titel_da("Wetter"), "Wetter offen (deutsch)");
    std::thread::sleep(Duration::from_millis(800));
    assert!(fenster() == umgestellt, "der Hinweis steht noch in der alten Sprache da");
    kern::zwangsbeenden(pid, 2000);
    bis(|| !titel_da("Wetter"), "Wetter zu (deutsch, 2)");
    desktop::konfig::sprache_setzen(kern::sprache::Sprache::Englisch);
    bis(|| !titel_da("Weather"), "Wetter zu (2)");

    // Ort ohne letzten Stand: Hinweis mit Knopf zum WLAN
    desktop::konfig::wetter_ort_setzen(&desktop::wetter::Ort { name: "Zürich Nord".into(), ..ort });
    let pid = kern::starte_name("wetter").unwrap();
    bis(|| gibt(K_WLAN), "Hinweis mit Knopf");
    assert!(!gibt(K_TAG));
    foto("q2_ohne_wlan");
    let (x, y) = knopf(K_WLAN);
    tipp(&mut g, &mut t, x, y);
    bis(|| kern::liste().iter().any(|p| p.name == "einstellungen"), "Einstellungen offen");
    std::thread::sleep(Duration::from_millis(400));
    let e = kern::liste().iter().find(|p| p.name == "einstellungen").unwrap().pid;
    kern::zwangsbeenden(e, 2000);

    // das WLAN kommt: die Vorhersage lädt ohne weiteres Zutun
    let sim = kern::wlan::Simulation::neu(vec![(
        kern::wlan::Netz { ssid: "Test".into(), rssi: -50, kanal: 6, sicherheit: kern::wlan::Sicherheit::Wpa2, ax: false },
        "geheim123".into(),
    )]);
    assert!(kern::wlan::treiber_setzen(Box::new(sim)));
    NETZ.store(true, Ordering::SeqCst);
    kern::wlan::verbinden("Test", "geheim123", false).unwrap();
    let t0 = Instant::now();
    bis(
        || {
            let _ = kern::wlan::wache(t0.elapsed().as_millis() as u64);
            gibt(K_TAG)
        },
        "Vorhersage nach dem Verbinden",
    );
    assert!(!gibt(K_WLAN));

    // Das WLAN fällt aus, während das Wetter offen ist, „Neu laden“ geht
    // daneben – und es lädt von selbst, sobald das WLAN wieder da ist
    NETZ.store(false, Ordering::SeqCst);
    kern::wlan::trennen();
    std::thread::sleep(Duration::from_millis(1500));
    let (x, y) = knopf(K_NEU);
    tipp(&mut g, &mut t, x, y);
    std::thread::sleep(Duration::from_millis(1200));
    let bisher = VORHERSAGEN.load(Ordering::SeqCst);
    NETZ.store(true, Ordering::SeqCst);
    kern::wlan::verbinden("Test", "geheim123", false).unwrap();
    bis(
        || {
            let _ = kern::wlan::wache(t0.elapsed().as_millis() as u64);
            VORHERSAGEN.load(Ordering::SeqCst) > bisher
        },
        "lädt nach dem Ausfall von selbst",
    );

    // Z128: das grosse Symbol bewegt sich, alles andere steht; ohne
    // „Animationen“ steht auch das Symbol
    std::thread::sleep(Duration::from_millis(600));
    let bewegt = || -> (usize, usize) {
        let (a, b) = (Foto::jetzt(), { std::thread::sleep(Duration::from_millis(400)); Foto::jetzt() });
        let (k, w) = (massstab::kante, a.w);
        let anders = (0..a.px.len()).filter(|&i| a.px[i] != b.px[i] && i / w < k(310)).map(|i| (k(43)..k(127)).contains(&(i % w)) && (k(88)..k(182)).contains(&(i / w)));
        anders.fold((0, 0), |(im, sonst), drin| if drin { (im + 1, sonst) } else { (im, sonst + 1) })
    };
    assert_eq!(bewegt(), (0, 0), "ohne Animationen steht alles");
    kern::fenster::BEWEGUNG.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(1200));
    let (im, sonst) = bewegt();
    kern::fenster::BEWEGUNG.store(false, Ordering::Relaxed);
    assert!(im > 100 && sonst == 0, "Bewegung nur im Symbol: {im} Punkte darin, {sonst} daneben");
    kern::zwangsbeenden(pid, 2000);

    // alle Arten zu festen Zeiten, die letzten vier Spalten nachts
    let arten = [(0, false), (2, false), (3, false), (45, false), (51, false), (61, false), (71, false), (95, false), (0, true), (2, true), (61, true)];
    let (sb, zeiten) = (72, [None, Some(0.1), Some(1.3), Some(2.7)]);
    let (w, h) = (sb * arten.len(), sb * zeiten.len());
    let mut p = kern::grafik::Puffer::neu(w, h, 0xDCE9F8);
    for (j, zeit) in zeiten.into_iter().enumerate() {
        for (i, (code, nacht)) in arten.into_iter().enumerate() {
            let l = ((i * sb) as i32 + 4, (j * sb) as i32 + 4, 64);
            desktop::wetterbild::malen(&mut kern::grafik::Zeichner::neu(&mut p), l, code, nacht, zeit);
        }
    }
    let px: Vec<u32> = p.px.iter().map(|&c| kern::grafik::von565(c)).collect();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("z128_arten.png"), &spatz::image::encode_png(w, h, &px));
    let _ = std::fs::remove_dir_all(&wurzel);
}
