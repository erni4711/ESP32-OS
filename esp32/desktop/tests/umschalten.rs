//! Z159: Wechseln Sprache, Design, Akzentfarbe und Symbole, während ein
//! Programm offen ist, sieht sein Fenster danach aus wie frisch geöffnet, mit
//! demselben Titel – in allen Programmen. Mit `WECHSEL_BILDER=<Ordner>` legt
//! der Test beide Bilder ab, wo sie sich unterscheiden.

use kern::sprache::Sprache;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Greifen am PC ins Netz, öffnen einen Port oder sind keine Fenster. Das
/// Wetter fragt ohne Ort zuerst nach ihm und zeichnet sich erst danach neu.
/// „Prüfsummen“ (nur in 32 Bit) fragt zuerst nach einer Datei; dabei lässt sich
/// ein C-Programm am PC nicht gewaltsam beenden.
const OHNE: &[&str] = &["netzwerk", "wol", "fern", "dateiserver", "meshtastic", "http_tcp_demo", "netz_laden", "absturz_test", "endlostest", "browser", "wetter", "thashview", "doom", "quake", "pudding", "wuerfelwelt"];

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Titel des Fensters von `pid`, sobald er 400 ms gleich bleibt.
fn titel(pid: u32) -> Option<String> {
    let (mut alt, mut seit, t) = (None, Instant::now(), Instant::now());
    while t.elapsed() < Duration::from_secs(5) {
        let neu = sys::fenster_liste().into_iter().find(|f| f.pid == pid).map(|f| f.titel.clone());
        if neu != alt {
            (alt, seit) = (neu, Instant::now());
        } else if alt.is_some() && seit.elapsed() > Duration::from_millis(400) {
            break;
        }
        warten(20);
    }
    alt
}

/// Neue Karten, Zahlen, Futter und Passwörter bei jedem Start, laufende
/// Sekunden.
const ANDERS: &[&str] = &["zahlenschieber", "sudoku", "schlange", "solitaer", "uhr", "matrix", "passwordgen"];

/// Zeigen im Titel anderes als ihren Namen: „Über …“, die offene Notiz, zuerst
/// den Datei-Dialog; dazu zwei Beispiele aus KolibriOS.
const EIGENER_NAME: &[&str] = &["info", "notizen", "pdfbetrachter", "basic_gui", "boxlib_demo"];

/// Bildpunkte über der Taskleiste, die deutlich anders sind.
fn unterschied(a: &[u32], b: &[u32]) -> usize {
    a.iter().zip(b).take(640 * 318).filter(|(p, q)| p.to_le_bytes().iter().zip(q.to_le_bytes()).any(|(p, q)| p.abs_diff(q) > 24)).count()
}

fn aussehen(neu: bool) {
    use desktop::konfig::{self, Design};
    konfig::sprache_setzen(if neu { Sprache::Deutsch } else { Sprache::Englisch });
    konfig::design_setzen(if neu { Design::Dunkel } else { Design::Hell });
    konfig::symbole_setzen(if neu { desktop::symbole::GLAS_AKZENT } else { desktop::symbole::NEU });
    warten(if neu { 800 } else { 0 });
    // allein und zuletzt: sonst verdeckt der Wechsel der Symbole, dass ein
    // Programm sie bei einer neuen Akzentfarbe nicht neu lädt
    konfig::akzent_setzen(if neu { 4 } else { 1 });
    warten(if neu { 1000 } else { 300 });
}

#[test]
fn umschalten_bei_offenem_fenster() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_sprachwechsel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    for o in ["sys/settings", "sys/Notizen", "karte"] {
        std::fs::create_dir_all(wurzel.join(o)).unwrap();
    }
    std::fs::write(wurzel.join("sys/settings/esp32os.ini"), "[system]\nsetup=1\nstyle=0\nlanguage=en\nanimations=0\n").unwrap();
    std::fs::write(wurzel.join("sys/Notizen/Einkauf.txt"), "Milch\nBrot\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel.join("sys"));
    kern::datei::einhaengen("/rd/1", &wurzel.join("sys"));
    kern::datei::einhaengen("/sd0/1", &wurzel.join("karte"));
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    warten(2000);
    let mut falsch = Vec::new();
    let mut geprueft = 0;
    for a in desktop::anwendungen().iter().filter(|a| !OHNE.contains(&a.programm)) {
        aussehen(false);
        let zu = |pid: u32| {
            kern::beende(pid);
            warten(150);
            kern::zwangsbeenden(pid, 2000);
            kern::aufraeumen();
        };
        let Ok(pid) = kern::starte_name(a.programm) else { continue };
        let Some(englisch) = titel(pid) else {
            zu(pid);
            continue;
        };
        aussehen(true);
        let gewechselt = titel(pid);
        let (w, h, vorher) = sys::foto();
        zu(pid);
        let pid = kern::starte_name(a.programm).unwrap();
        let frisch = titel(pid);
        warten(800);
        let (_, _, nachher) = sys::foto();
        zu(pid);
        // Z169: Das Fenster heisst wie sein Symbol
        if !EIGENER_NAME.contains(&a.programm) && (englisch != a.titel || frisch.as_deref() != Some(a.titel_de)) {
            falsch.push(format!("{}: heisst {englisch:?}, {frisch:?} statt {:?}, {:?}", a.programm, a.titel, a.titel_de));
        }
        geprueft += 1;
        let punkte = unterschied(&vorher, &nachher);
        if punkte > 250 && !ANDERS.contains(&a.programm) {
            falsch.push(format!("{}: {punkte} Bildpunkte anders als frisch geöffnet", a.programm));
            if let Ok(o) = std::env::var("WECHSEL_BILDER") {
                for (n, px) in [("a", &vorher), ("b", &nachher)] {
                    desktop::bild_schreiben(&Path::new(&o).join(format!("{}_{n}.png", a.programm)), &spatz::image::encode_png(w, h, px));
                }
            }
        }
        if gewechselt != frisch {
            falsch.push(format!("{}: {englisch:?} → {gewechselt:?}, frisch {frisch:?}", a.programm));
        }
    }
    let _ = std::fs::remove_dir_all(&wurzel);
    assert!(geprueft > 20, "nur {geprueft} Programme geprüft");
    assert!(falsch.is_empty(), "{geprueft} geprüft, nach dem Wechsel anders:\n{}", falsch.join("\n"));
}
