//! Eine angefangene Partie geht nie verloren (PC, per Touch): In jedem
//! kleinen Spiel ziehen, mit dem X schliessen und wieder öffnen: dieselbe
//! Lage. „Neues Spiel“ holt „Altes Spiel“ zurück oder fragt erst. In der
//! Taskleiste stehen die Uhren, die Schlange macht Pause. Im Solitär zieht
//! der Finger Karten; passt es nicht, fliegen sie zurück. Eine beschädigte
//! Datei ist einfach ein neues Spiel.

use desktop::gesten::Gesten;
use desktop::{minenfeld, paare, schach, schlange, solitaer, sudoku, vier, zahlenschieber};
use kern::fenster::Knopf;
use kern::{KernAlloc, sys};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

type Punkt = (i32, i32);

fn ms(n: u64) {
    std::thread::sleep(Duration::from_millis(n));
}

struct Probe {
    g: Gesten,
    t: u64,
    ordner: PathBuf,
}

/// Knopf des Fensters von `programm`: Mitte auf dem Schirm.
fn knopf(programm: &str, welcher: impl Fn(&Knopf) -> bool) -> Option<Punkt> {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|w| {
            let f = w.slots.iter().flatten().filter(|s| s.name == programm && s.neuzeichnen_seit.is_none()).find_map(|s| s.fenster.as_ref())?;
            f.knoepfe.iter().rfind(|k| welcher(k)).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
        })
    })
}

/// Arbeitsbereich → Schirm.
fn b(ecke: Punkt, (x, y): Punkt) -> Punkt {
    (ecke.0 + 5 + x, ecke.1 + 48 + y)
}

impl Probe {
    fn bis(&self, zuletzt: fn() -> String, mut f: impl FnMut(&str) -> bool, was: &str) {
        let t = Instant::now();
        while !f(&zuletzt()) {
            assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
            ms(10);
        }
    }

    fn finger(&mut self, p: Option<Punkt>) {
        self.g.schritt(self.t, [p, None]);
        self.t += 16;
        ms(16);
    }

    fn tipp(&mut self, p: Punkt) {
        for _ in 0..4 {
            self.finger(Some(p));
        }
        self.finger(None);
        self.t += 600;
        self.finger(None);
        ms(150);
    }

    fn druecken(&mut self, programm: &str, id: u32) {
        let ab = Instant::now();
        let p = loop {
            if let Some(p) = knopf(programm, |k| !k.system && k.id == id) {
                break p;
            }
            assert!(ab.elapsed() < Duration::from_secs(5), "{programm}: Knopf {id} fehlt");
            ms(20);
        };
        self.tipp(p);
    }

    fn offen(&self, programm: &str) -> bool {
        kern::liste().iter().any(|p| p.name == programm)
    }

    fn starten(&self, programm: &str) {
        kern::starte_name(programm).unwrap();
        let ab = Instant::now();
        while knopf(programm, |k| !k.system).is_none() {
            assert!(ab.elapsed() < Duration::from_secs(10), "{programm} öffnet nicht");
            ms(20);
        }
        ms(200);
    }

    /// Mit dem X.
    fn schliessen(&mut self, programm: &str) {
        self.tipp(knopf(programm, |k| k.system && k.id == 1).expect("Kreuz"));
        let ab = Instant::now();
        while self.offen(programm) {
            assert!(ab.elapsed() < Duration::from_secs(5), "{programm} schliesst nicht");
            ms(20);
        }
    }

    fn nochmal(&mut self, programm: &str) {
        self.schliessen(programm);
        self.starten(programm);
    }

    fn slot(&self, programm: &str) -> u32 {
        let pid = kern::liste().iter().find(|p| p.name == programm).expect("läuft").pid;
        sys::fenster_liste().iter().find(|f| f.pid == pid).expect("Fenster").slot as u32
    }

    fn datei(&self, name: &str) -> PathBuf {
        self.ordner.join(format!("settings/{name}.partie"))
    }

    fn foto(&self, name: &str) {
        ms(250);
        let (w, h, px) = sys::foto();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    }
}

/// Zahl hinter `wort` in „Zuege 4, du 0, …“.
fn zahl(text: &str, wort: &str) -> i64 {
    text.split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(-1)
}

/// Alles ausser der Zeit.
fn ohne_zeit(text: &str) -> String {
    text.split(", ").filter(|t| !t.starts_with("Zeit ") && !t.starts_with("Zuletzt")).collect::<Vec<_>>().join(", ")
}

#[test]
fn partien_gehen_weiter() {
    let ordner = std::env::temp_dir().join(format!("esp32os_partie_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(ordner.join("settings")).unwrap();
    std::fs::write(ordner.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &ordner);
    kern::datei::einhaengen("/rd/1", &ordner);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    ms(2500);
    let mut p = Probe { g: Gesten::default(), t: 1000, ordner };

    zahlenschieber_weiter(&mut p);
    sudoku_weiter(&mut p);
    minenfeld_weiter(&mut p);
    vier_weiter(&mut p);
    paare_weiter(&mut p);
    schlange_weiter(&mut p);
    solitaer_weiter(&mut p);
    schach_weiter(&mut p);
    let _ = std::fs::remove_dir_all(&p.ordner);
}

fn zahlenschieber_weiter(p: &mut Probe) {
    use zahlenschieber::*;
    // grösster 64, ein Zug nach links geht
    START[0].store(0x1121_1212, Relaxed);
    START[1].store(0x3121_4560, Relaxed);
    p.starten("zahlenschieber");
    let (x, y) = b((FX, FY), feld_mitte(1, 1));
    for i in 0..=6 {
        p.finger(Some((x + 60 - i * 15, y)));
    }
    p.finger(None);
    p.bis(zuletzt, |_| zuege() == 1, "ein Zug");
    ms(400);
    let stand = zuletzt();
    p.nochmal("zahlenschieber");
    assert_eq!(zuletzt(), stand, "geht weiter");
    p.druecken("zahlenschieber", K_NEU);
    p.bis(zuletzt, |z| z.starts_with("Punkte 0,") && z != stand, "neues Spiel");
    p.foto("partie_altes_spiel");
    p.druecken("zahlenschieber", K_ZURUECK);
    p.bis(zuletzt, |z| z == stand, "altes Spiel");
    // auch ein unberührtes neues Spiel gibt das alte nicht auf
    p.druecken("zahlenschieber", K_NEU);
    p.bis(zuletzt, |z| z != stand, "wieder neu");
    p.nochmal("zahlenschieber");
    assert_eq!(zuletzt(), stand, "nach dem Schliessen das alte");
    p.schliessen("zahlenschieber");
    // beschädigt: neues Spiel, kein Absturz
    let datei = p.datei("zahlenschieber");
    let mut d = std::fs::read(&datei).unwrap();
    d[2] ^= 0x10;
    std::fs::write(&datei, &d).unwrap();
    p.starten("zahlenschieber");
    assert!(zuletzt().starts_with("Punkte 0,"), "beschädigt: {}", zuletzt());
    p.schliessen("zahlenschieber");
    assert!(!datei.exists(), "nichts angefangen, nichts gespeichert");
}

fn sudoku_weiter(p: &mut Probe) {
    use sudoku::*;
    p.starten("sudoku");
    p.druecken("sudoku", K_STUFE);
    p.bis(zuletzt, |z| z.contains("Mittel"), "Stufe Mittel");
    let frei = zahl(&zuletzt(), "frei ");
    // leeres Feld suchen: Eine Ziffer macht `frei` kleiner
    let feld = (0..81).map(|i| (i % 9, i / 9)).find(|&(x, y)| {
        p.tipp(b((FX, FY), feld_mitte(x, y)));
        p.druecken("sudoku", K_ZIFFER + 5);
        zahl(&zuletzt(), "frei ") == frei - 1
    });
    assert!(feld.is_some(), "leeres Feld");
    // eine Notiz zählt nicht als Ziffer
    p.druecken("sudoku", K_LOESCHEN);
    p.bis(zuletzt, |z| zahl(z, "frei ") == frei, "gelöscht");
    p.druecken("sudoku", K_NOTIZ);
    for z in 0..9 {
        p.druecken("sudoku", K_ZIFFER + z);
    }
    assert_eq!(zahl(&zuletzt(), "frei "), frei, "Notizen sind keine Ziffern");
    p.foto("sudoku_notizen");
    let stand = ohne_zeit(&zuletzt());
    // in der Taskleiste steht die Uhr
    let slot = p.slot("sudoku");
    sys::minimieren(0, slot);
    ms(400);
    let zeit = zahl(&zuletzt(), "Zeit ");
    ms(2500);
    sys::minimieren(2, slot);
    ms(400);
    assert!(zahl(&zuletzt(), "Zeit ") <= zeit + 1, "Uhr lief weiter: {} statt {zeit}", zuletzt());
    p.nochmal("sudoku");
    assert_eq!(ohne_zeit(&zuletzt()), stand, "Rätsel geht weiter");
    p.druecken("sudoku", K_NEU);
    ms(300);
    p.druecken("sudoku", K_ZURUECK);
    p.bis(zuletzt, |z| ohne_zeit(z) == stand, "altes Rätsel");
    p.schliessen("sudoku");
    std::fs::remove_file(p.datei("sudoku")).unwrap();
    p.starten("sudoku");
    assert!(zuletzt().contains("Mittel"), "Stufe gemerkt: {}", zuletzt());
    p.schliessen("sudoku");
}

fn minenfeld_weiter(p: &mut Probe) {
    use minenfeld::*;
    p.starten("minenfeld");
    p.tipp(b((FX, FY), feld_mitte(LEICHT, 4, 4)));
    p.bis(zuletzt, |z| z.contains("Laeuft"), "Minenfeld läuft");
    let stand = ohne_zeit(&zuletzt());
    p.nochmal("minenfeld");
    assert_eq!(ohne_zeit(&zuletzt()), stand, "Minenfeld geht weiter");
    // „Fahne“ gilt nicht fürs nächste Spiel, und das fragt erst
    p.druecken("minenfeld", K_MODUS);
    p.druecken("minenfeld", K_NEU);
    assert_eq!(ohne_zeit(&zuletzt()), stand, "fragt erst");
    // (gleich nochmals wäre ein Doppeltipp und keine Antwort)
    ms(300);
    p.druecken("minenfeld", K_NEU);
    p.bis(zuletzt, |z| z.contains("Bereit"), "neues Minenfeld");
    p.tipp(b((FX, FY), feld_mitte(LEICHT, 4, 4)));
    p.bis(zuletzt, |z| z.contains("Laeuft") && zahl(z, "offen ") > 0, "erster Tipp öffnet");
    // die Frage vergeht von selbst
    p.druecken("minenfeld", K_NEU);
    ms(3300);
    p.druecken("minenfeld", K_NEU);
    assert!(zuletzt().contains("Laeuft"), "zu spät zählt nicht: {}", zuletzt());
    p.schliessen("minenfeld");
}

fn vier_weiter(p: &mut Probe) {
    use vier::*;
    p.starten("vier");
    p.druecken("vier", K_STUFE);
    // (nach dem Wechsel der Stufe beginnt der Computer)
    p.bis(zuletzt, |z| z.contains("Leicht, DuDran"), "Stufe Leicht");
    let zuege = zahl(&zuletzt(), "Zuege ") + 2;
    p.tipp(b((FX, FY), feld_mitte(3, 0)));
    p.bis(zuletzt, |z| zahl(z, "Zuege ") == zuege && z.contains("DuDran"), "Computer antwortet");
    let stand = zuletzt();
    p.nochmal("vier");
    assert_eq!(zuletzt(), stand, "Viererreihe geht weiter");
    p.druecken("vier", K_NEU);
    assert_eq!(zuletzt(), stand, "fragt erst");
    ms(300);
    p.druecken("vier", K_NEU);
    p.bis(zuletzt, |z| zahl(z, "Zuege ") < zuege, "neues Spiel");
    p.schliessen("vier");
}

fn paare_weiter(p: &mut Probe) {
    use paare::*;
    p.starten("paare");
    for i in 0..2 {
        p.tipp(b((FX, FY), karte_mitte(i)));
    }
    p.bis(zuletzt, |z| z.starts_with("Zuege 1,") && z.contains("offen 0"), "ein Zug, wieder zu");
    let stand = ohne_zeit(&zuletzt());
    p.nochmal("paare");
    assert_eq!(ohne_zeit(&zuletzt()), stand, "Paare geht weiter");
    p.druecken("paare", K_NEU);
    assert_eq!(ohne_zeit(&zuletzt()), stand, "fragt erst");
    ms(300);
    p.druecken("paare", K_NEU);
    p.bis(zuletzt, |z| z.starts_with("Zuege 0,"), "neues Spiel");
    p.schliessen("paare");
}

fn schlange_weiter(p: &mut Probe) {
    use schlange::*;
    // ein Apfel gleich vor ihr
    let saat = (1..100_000).find(|&n| {
        let s = Spiel::neu(n);
        let k = s.kopf();
        s.apfel.1 == k.1 && (2..4).contains(&(s.apfel.0 - k.0))
    });
    let saat = saat.expect("Saat");
    let (kx, ky) = Spiel::neu(saat).kopf();
    SAAT.store(saat, Relaxed);
    p.starten("schlange");
    p.tipp(b((FX, FY), feld_mitte(kx + 5, ky)));
    p.bis(zuletzt, |z| z.contains("Punkte 1"), "Apfel");
    let slot = p.slot("schlange");
    sys::minimieren(0, slot);
    p.bis(zuletzt, |z| z.contains("Pause"), "Pause in der Taskleiste");
    let stand = zuletzt();
    ms(1500);
    sys::minimieren(2, slot);
    ms(400);
    assert_eq!(zuletzt(), stand, "steht noch da");
    // der Rechner davor lässt links und rechts etwas von ihr frei: Auch dann
    // steuert sie niemand
    p.druecken("schlange", K_PAUSE);
    p.bis(zuletzt, |z| z.contains("Laeuft"), "läuft weiter");
    p.starten("rechner");
    p.bis(zuletzt, |z| !z.contains("Laeuft"), "läuft nicht hinter dem Rechner");
    assert!(zuletzt().contains("Pause"), "Pause statt Unfall: {}", zuletzt());
    p.schliessen("rechner");
    let stand = zuletzt();
    p.nochmal("schlange");
    assert_eq!(zuletzt(), stand, "Schlange geht weiter");
    p.druecken("schlange", K_NEU);
    assert_eq!(zuletzt(), stand, "fragt erst");
    ms(300);
    p.druecken("schlange", K_NEU);
    p.bis(zuletzt, |z| z.contains("Bereit"), "neue Schlange");
    p.schliessen("schlange");
}

fn solitaer_weiter(p: &mut Probe) {
    use solitaer::*;
    // eine Saat mit einem Zug von Spalte zu Spalte und einem, der nicht geht
    let geht = |saat: u32, von: usize, nach: usize| Spiel::neu(saat).bewegen(Wahl::Spalte(von, von), Ort::Spalte(nach, None));
    let (saat, von, nach, nicht) = (1..5000)
        .find_map(|n| {
            let paar = (1..7).flat_map(|v| (0..7).map(move |n| (v, n))).find(|&(v, z)| v != z && geht(n, v, z))?;
            let nicht = (0..7).find(|&z| z != paar.0 && !geht(n, paar.0, z))?;
            Some((n, paar.0, paar.1, nicht))
        })
        .expect("Saat");
    let s = Spiel::neu(saat);
    let ecke = (FX, FY);
    SAAT.store(saat, Relaxed);
    p.starten("solitaer");
    p.foto("solitaer_hinweis");
    let (a, z, n) = (b(ecke, spalte_karte(&s, von, von)), b(ecke, spalte_karte(&s, nach, nach)), b(ecke, spalte_karte(&s, nicht, nicht)));
    let ziehen = |p: &mut Probe, von: Punkt, nach: Punkt, foto: Option<&str>| {
        for i in 0..=12 {
            p.finger(Some((von.0 + (nach.0 - von.0) * i / 12, von.1 + (nach.1 - von.1) * i / 12)));
            if i == 7
                && let Some(name) = foto
            {
                p.foto(name);
            }
        }
        p.finger(None);
        p.t += 600;
        ms(400);
    };
    // passt nicht: Sie fliegt zurück, und alles sieht aus wie vorher
    ziehen(p, a, n, None);
    assert_eq!(zahl(&zuletzt(), "Zuege "), 0, "passt nicht: {}", zuletzt());
    let schirm = |c: usize| {
        let ((w, _, px), (x, y)) = (sys::foto(), b(ecke, spalte_karte(&s, c, c)));
        (0..KW * 60).map(|i| px[(y - 30 + i / KW) as usize * w + (x - KW / 2 + i % KW) as usize]).collect::<Vec<_>>()
    };
    let vorher = (schirm(von), schirm(nicht), schirm(nach));
    ziehen(p, a, n, None);
    assert!((schirm(von), schirm(nicht), schirm(nach)) == vorher, "Reste vom Ziehen");
    // passt
    ziehen(p, a, z, Some("solitaer_ziehen"));
    p.bis(zuletzt, |t| zahl(t, "Zuege ") == 1, "Karte gezogen und abgelegt");
    let mut soll = Spiel::neu(saat);
    assert!(soll.bewegen(Wahl::Spalte(von, von), Ort::Spalte(nach, None)));
    let stand = zuletzt();
    p.nochmal("solitaer");
    // (was gewählt war, steht nicht in der Datei)
    assert_eq!(ohne_zeit(&zuletzt()), ohne_zeit(&stand), "Solitär geht weiter");
    p.druecken("solitaer", K_NEU);
    p.bis(zuletzt, |t| zahl(t, "Zuege ") == 0, "neu ausgeteilt");
    p.druecken("solitaer", K_ZURUECK);
    p.bis(zuletzt, |t| ohne_zeit(t) == ohne_zeit(&stand), "altes Spiel");
    // „Zurück“ geht auch nach dem Öffnen noch weiter
    p.druecken("solitaer", K_ZURUECK);
    p.bis(zuletzt, |t| zahl(t, "Zuege ") == 0, "Zug zurück");
    p.schliessen("solitaer");
}

fn schach_weiter(p: &mut Probe) {
    use schach::*;
    p.starten("schach");
    // (Schach misst seine Ecke am Skin wie alle)
    p.tipp(b((FX, FY), feld_mitte("e2", true)));
    p.tipp(b((FX, FY), feld_mitte("e4", true)));
    p.bis(zuletzt, |z| z.starts_with("Zug 2, DuDran"), "Computer antwortet");
    let stand = zuletzt();
    p.druecken("schach", K_FARBE);
    p.bis(zuletzt, |z| z.starts_with("Zug 1, DuDran"), "du spielst Schwarz");
    p.druecken("schach", K_ZURUECK);
    p.bis(zuletzt, |z| z.starts_with("Zug 2, DuDran"), "alte Partie");
    p.druecken("schach", K_NEU);
    p.bis(zuletzt, |z| z.starts_with("Zug 0, DuDran"), "neue Partie");
    p.nochmal("schach");
    p.bis(zuletzt, |z| z.starts_with("Zug 2, DuDran"), "die alte ist noch gespeichert");
    eprintln!("{stand} / {}", zuletzt());
    p.schliessen("schach");
}
