//! Z63-Nachweis (PC, 640×360): Schach per Touch. Start → Spiele → Schach
//! setzt eine gespeicherte Partie fort (Schäfermatt in einem Zug: Dh5xf7#);
//! „Neues Spiel“, e2 antippen (Feld grün, Zielpunkte), e4 antippen, der
//! Computer antwortet; „Zug zurück“ nimmt beides zurück; Umwandlung a7-a8 mit
//! Auswahl „Springer“ neben dem Brett (daneben getippt: abgebrochen);
//! „Schwarz spielen“ dreht das Brett, der Computer eröffnet; die Partie steht
//! in der Konfiguration.

use desktop::gesten::Gesten;
use desktop::schach::{self, FX, FY, K_FARBE, K_NEU, K_STUFE, K_UMWANDLUNG, K_ZURUECK, WAHL, ZIEL, feld_mitte, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn tippen(&mut self, (x, y): (i32, i32)) {
        for d in [0, 50] {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn skin() -> i32 {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.skin.hoehe))
}

/// Mitte eines Knopfs auf dem Bildschirm.
fn knopf(id: u32) -> (i32, i32) {
    // das Fenster kann schon offen, aber noch nicht gezeichnet sein
    bis(|| desktop::ui::knopf_mitte("schach", id).is_some(), "Knopf gezeichnet");
    desktop::ui::knopf_mitte("schach", id).unwrap_or_else(|| panic!("Knopf {id}"))
}

/// Arbeitsbereich → Bildschirm.
fn b((x, y): (i32, i32)) -> (i32, i32) {
    (FX + 5 + x, FY + skin() + y)
}

fn foto(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn pixel((x, y): (i32, i32)) -> u32 {
    let (w, _, px) = sys::foto();
    px[(y * w as i32 + x) as usize] & 0xFF_FFFF
}

/// Farben gleich bis auf die Rundung des Bildspeichers.
fn nah(a: u32, b: u32) -> bool {
    (0..3).all(|i| ((a >> (8 * i) & 255) as i32 - (b >> (8 * i) & 255) as i32).abs() <= 8)
}

fn offen() -> bool {
    sys::fenster_liste().iter().any(|w| w.titel == "Chess")
}

fn ini(wurzel: &Path) -> String {
    desktop::konfig::nachsehen(&wurzel.join("settings/esp32os.ini")).unwrap_or_default()
}

#[test]
fn schach_per_touch() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_z63_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(
        wurzel.join("settings/esp32os.ini"),
        "[system]\nsetup=1\nwidgets=0\nschach=1;w;r1bqkbnr/pppp1ppp/2n5/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 2 4\n",
    )
    .unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // Start → Spiele → Schach
    // (auf die Knöpfe warten statt auf die Uhr: unter Last dauert es länger)
    f.tippen((40, 340));
    let steht = |p: (i32, i32)| {
        kern::fenster::mit_welt(|w| {
            w.slots.iter().flatten().any(|f| {
                f.name == "@menu" && f.neuzeichnen_seit.is_none() && f.fenster.as_ref().is_some_and(|w| w.knoepfe.iter().any(|k| (k.x..k.x + k.w).contains(&(p.0 - w.x)) && (k.y..k.y + k.h).contains(&(p.1 - w.y))))
            })
        })
    };
    let p = desktop::shell::menue_eintrag_mitte("@spiele").expect("Spiele");
    bis(|| steht(p), "Startmenü");
    f.tippen(p);
    let p = desktop::shell::menue_eintrag_mitte_in("spiele", "schach").expect("schach");
    std::thread::sleep(Duration::from_millis(600));
    bis(|| steht(p), "Ordner Spiele");
    f.tippen(p);
    bis(|| offen() && zuletzt().contains("Zug 0, DuDran"), "gespeicherte Partie");

    // Matt in einem Zug: Dh5xf7#
    f.tippen(b(feld_mitte("h5", true)));
    f.tippen(b(feld_mitte("f7", true)));
    bis(|| zuletzt().contains("Vorbei, Some(Matt), Qh5xf7#"), "Matt");
    foto("z63_matt");
    // nach dem Ende bewegt sich nichts mehr
    f.tippen(b(feld_mitte("e1", true)));
    f.tippen(b(feld_mitte("e2", true)));
    assert!(zuletzt().starts_with("Zug 1, Vorbei"), "{}", zuletzt());

    // Neues Spiel: e2 wählen – Feld grün, Punkt auf e4
    f.tippen(knopf(K_NEU));
    bis(|| zuletzt().starts_with("Zug 0, DuDran"), "neues Spiel");
    f.tippen(b(feld_mitte("e2", true)));
    std::thread::sleep(Duration::from_millis(300));
    let (ex, ey) = b(feld_mitte("e2", true));
    assert!(nah(pixel((ex - 13, ey - 13)), WAHL), "e2 gewählt: {:06X}", pixel((ex - 13, ey - 13)));
    assert!(nah(pixel(b(feld_mitte("e4", true))), ZIEL), "Zielpunkt e4");
    assert!(!nah(pixel(b(feld_mitte("e5", true))), ZIEL), "kein Punkt auf e5");
    foto("z63_auswahl");
    f.tippen(b(feld_mitte("e4", true)));
    bis(|| zuletzt().starts_with("Zug 2, DuDran"), "Computer antwortet");
    bis(|| desktop::ui::knopf_mitte("schach", K_ZURUECK).is_some(), "„Zug zurück“ geht nach dem ersten eigenen Zug");
    foto("z63_partie");
    assert!(ini(&wurzel).contains("schach=1;w;"), "gespeichert");
    assert!(!ini(&wurzel).contains("schach=1;w;rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP"), "nicht mehr die Startstellung");

    // Review Z63: der Verlauf übersteht Schliessen und Öffnen
    let schliessen = |f: &mut Finger| {
        let xy = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|w| {
                let fe = w
                    .fenster_liste()
                    .into_iter()
                    .filter_map(|f| w.slots[f.slot].as_ref().and_then(|z| z.fenster.as_ref()))
                    .find(|fe| fe.titel == "Chess")
                    .expect("Fenster");
                let k = fe.knoepfe.iter().find(|k| k.id == 1).expect("Schliessen");
                (fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2)
            })
        });
        f.tippen(xy);
        bis(|| !offen(), "geschlossen");
    };
    let vorher = zuletzt();
    schliessen(&mut f);
    kern::starte_name("schach").unwrap();
    bis(|| offen() && zuletzt() == vorher, "Partie mit letztem Zug wieder da");

    // „Neues Spiel“ und eine andere Stufe, dann schliessen: Das alte Spiel ist
    // noch da, die Stufe aber die neue
    let zeile = || ini(&wurzel).lines().find(|l| l.starts_with("schach=")).unwrap_or("").to_string();
    let alt = zeile();
    f.tippen(knopf(K_NEU));
    bis(|| zuletzt().starts_with("Zug 0, DuDran"), "neues Spiel");
    f.tippen(knopf(K_STUFE));
    bis(|| zeile() == alt.replace("schach=1;", "schach=2;"), "Stufe gespeichert, Partie auch");
    schliessen(&mut f);
    kern::starte_name("schach").unwrap();
    bis(|| offen() && zuletzt() == vorher, "altes Spiel wieder da");
    f.tippen(knopf(K_STUFE));
    f.tippen(knopf(K_STUFE));
    bis(|| zeile() == alt, "wieder Stufe 1");

    // Zurück: eigener Zug und Antwort
    let zurueck = knopf(K_ZURUECK);
    f.tippen(zurueck);
    bis(|| zuletzt().starts_with("Zug 0, DuDran"), "zurückgenommen");
    assert!(ini(&wurzel).contains("schach=1;w;rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"));

    // Umwandlung: Partie mit Bauer auf a7 laden (Fenster neu öffnen)
    schliessen(&mut f);
    desktop::konfig::schach_setzen("1;w;4k3/P7/8/8/8/8/8/4K3 w - - 0 1");
    kern::starte_name("schach").unwrap();
    bis(|| offen() && zuletzt().contains("Zug 0, DuDran"), "Umwandlungsstellung");
    f.tippen(b(feld_mitte("a7", true)));
    f.tippen(b(feld_mitte("a8", true)));
    // Auswahl neben dem Brett: Dame, Turm, Läufer, Springer
    let auswahl = || desktop::ui::knopf_mitte("schach", K_UMWANDLUNG + 3);
    bis(|| auswahl().is_some(), "Umwandlungsauswahl");
    // aufs Brett getippt: abgebrochen, der Bauer steht noch auf a7
    f.tippen(b(feld_mitte("e5", true)));
    bis(|| auswahl().is_none(), "Auswahl abgebrochen");
    assert!(zuletzt().contains("Zug 0, DuDran"), "{}", zuletzt());
    f.tippen(b(feld_mitte("a7", true)));
    f.tippen(b(feld_mitte("a8", true)));
    bis(|| auswahl().is_some(), "Umwandlungsauswahl wieder");
    foto("z63_umwandlung");
    f.tippen(auswahl().unwrap());
    // König und Springer gegen König: Remis
    bis(|| zuletzt().contains("Vorbei, Some(Material)"), "umgewandelt, zu wenig Material");
    assert!(ini(&wurzel).contains("schach=1;w;N"), "Springer auf a8: {}", ini(&wurzel));
    assert!(ini(&wurzel).contains(";a7a8n"), "Zug gespeichert: {}", ini(&wurzel));

    // Schwarz spielen: Brett gedreht, Computer eröffnet mit Weiss
    f.tippen(knopf(K_FARBE));
    bis(|| zuletzt().starts_with("Zug 1, DuDran"), "Computer eröffnet");
    assert!(ini(&wurzel).contains("schach=1;b;"));
    // nur der Zug des Computers: nichts zurückzunehmen (er zöge sonst gleich
    // wieder)
    let eroeffnet = zuletzt();
    assert!(desktop::ui::knopf_mitte("schach", K_ZURUECK).is_none(), "„Zug zurück“ ausgeschaltet");
    f.tippen(zurueck);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(zuletzt(), eroeffnet);
    // auf dem gedrehten Brett tippen: e7–e5
    f.tippen(b(feld_mitte("e7", false)));
    f.tippen(b(feld_mitte("e5", false)));
    bis(|| zuletzt().starts_with("Zug 3, DuDran"), "e7-e5 und Antwort");
    let s = ini(&wurzel);
    let zuege = s.lines().find(|l| l.starts_with("schach=")).and_then(|l| l.rsplit(';').next()).unwrap_or("").to_string();
    assert_eq!(zuege.split(' ').nth(1), Some("e7e5"), "{s}");
    // Brett gedreht: die schwarzen Figuren stehen unten (e8 unter e1)
    let (_, y_e8) = feld_mitte("e8", false);
    let (_, y_e1) = feld_mitte("e1", false);
    assert!(y_e8 > y_e1, "schwarz unten");
    assert!(pixel(b(feld_mitte("e8", false))) & 0xFF_FFFF != pixel(b(feld_mitte("e4", false))) & 0xFF_FFFF, "Figur auf e8");
    foto("z63_schwarz");

    // Z134: mit Animationen gleitet die Dame von d2 nach d8 (die geschlagene
    // steht, bis sie da ist); danach ist das Bild wie ohne Bewegung
    schliessen(&mut f);
    desktop::konfig::schach_setzen("0;w;3qk3/8/8/8/8/8/3Q4/4K3 w - - 0 1");
    kern::starte_name("schach").unwrap();
    bis(|| offen() && zuletzt().contains("Zug 0, DuDran"), "Stellung mit Damen");
    f.tippen(b(feld_mitte("d2", true)));
    kern::fenster::BEWEGUNG.store(true, std::sync::atomic::Ordering::Relaxed);
    let feld = |px: &[u32], name: &str| -> Vec<u32> {
        let (x, y) = b(feld_mitte(name, true));
        (-10..10).flat_map(|dy| (-10..10).map(move |dx| (x + dx, y + dy))).map(|(x, y)| px[(y * 640 + x) as usize] & 0xFF_FFFF).collect()
    };
    let vorher = sys::foto().2;
    let (frei, dame) = (feld(&vorher, "d5"), feld(&vorher, "d8"));
    let halt = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let a = halt.clone();
    let faden = std::thread::spawn(move || {
        let mut v = Vec::new();
        while !a.load(std::sync::atomic::Ordering::Relaxed) {
            v.push(sys::foto().2);
            std::thread::sleep(Duration::from_millis(5));
        }
        v
    });
    f.tippen(b(feld_mitte("d8", true)));
    bis(|| zuletzt().starts_with("Zug 2, "), "Dame schlägt, König nimmt");
    std::thread::sleep(Duration::from_millis(600));
    halt.store(true, std::sync::atomic::Ordering::Relaxed);
    let bilder = faden.join().unwrap();
    if std::env::var("BILDER").is_ok() {
        for (i, px) in bilder.iter().step_by(4).enumerate() {
            desktop::bild_schreiben(&Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("schach_{i:02}.png")), &spatz::image::encode_png(640, 360, px));
        }
    }
    // unterwegs über d5 (davor und danach leer, bis auf den Zielpunkt)
    let leer = feld(bilder.last().unwrap(), "d5");
    let ueber: Vec<_> = bilder.iter().filter(|p| feld(p, "d5") != frei && feld(p, "d5") != leer).collect();
    assert!(!ueber.is_empty(), "Dame unterwegs in {} Bildern", bilder.len());
    // auf d8 steht so lange noch die geschlagene (die Mitte ohne Zielring)
    // (das angetippte Feld klingt noch aus: ein wenig dunkler)
    let mitte = |v: &[u32]| -> Vec<u32> { (6..14).flat_map(|y| (6..14).map(move |x| y * 20 + x)).map(|i| v[i]).collect() };
    let nah = |a: u32, b: u32| [0, 8, 16].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) <= 44);
    assert!(ueber.iter().any(|p| mitte(&feld(p, "d8")).iter().zip(mitte(&dame)).all(|(&a, b)| nah(a, b))), "geschlagene Dame bleibt stehen");
    kern::fenster::BEWEGUNG.store(false, std::sync::atomic::Ordering::Relaxed);
    let danach = sys::foto().2;
    kern::kern_abschnitt(|| kern::fenster::mit_welt(kern::fenster::Welt::alle_neu_zeichnen));
    std::thread::sleep(Duration::from_millis(500));
    let neu = sys::foto().2;
    for name in ["d2", "d5", "d8", "e8", "d7", "e7", "c8"] {
        assert_eq!(feld(&danach, name), feld(&neu, name), "{name} wie frisch gezeichnet");
    }
    let _ = schach::START;
}
