//! M8 (Dauertest 26.11.): Bleibt nach dem Schliessen eines Programms
//! Speicher im System-Heap belegt? Am Board sank der freie System-PSRAM im
//! Dauertest um etwa 110 KB je Runde (alle Programme einmal). Jedes Programm
//! wird mehrmals gestartet und beendet; der erste Durchgang füllt nur
//! Zwischenspeicher (Symbole, Schriften), danach darf je Durchgang nichts
//! mehr im System-Heap bleiben (`kern::system_belegt`).
//!
//! Grenze: Am PC wickelt das Ende eines Programms ab (Destruktoren laufen),
//! am Board wird der Task ohne Abwickeln gelöscht. Kopien im System-Heap,
//! die ein Programm beim Ende noch hält (z. B. Symbole aus einem
//! Kern-Abschnitt), bleiben deshalb nur am Board liegen – diese Klasse zeigt
//! erst die Speicherwacht („Kern-System“) im Dauertest. Am Board fand sie
//! das Leck der Symbolkopien des Startmenüs (M8).
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Durchgänge je Programm (der erste zählt nicht).
const DURCHGAENGE: usize = 4;
/// Erlaubter mittlerer Zuwachs je Durchgang nach dem ersten (Protokoll-
/// Einträge des Kerns: höchstens 256, dann fest).
const ERLAUBT: isize = 512;

fn ruhig() -> isize {
    // Z90: die Liste der Mitteilungen wächst gewollt (höchstens 20 Einträge) –
    // TinyHashView meldet sich ohne Datei bei jedem Start
    desktop::notify::verlauf_leeren();
    // Bereiche beendeter Programme gehen beim Aufräumen frei (zweimal:
    // frei_spaeter wird erst beim nächsten Aufräumen zurückgegeben)
    for _ in 0..4 {
        kern::aufraeumen();
        std::thread::sleep(Duration::from_millis(60));
    }
    // ohne die Thread-Daten der PC-Plattform (gibt es am Board nicht; im
    // Modus ohne Abwickeln bleiben sie am PC liegen)
    kern::system_belegt() - kern::pc_plattform_belegt()
}

/// Kreuz des Fensters im Slot `slot` (Bildschirmkoordinaten).
fn kreuz(slot: usize) -> Option<(i32, i32)> {
    kern::fenster::mit_welt(|w| {
        let f = w.slots.get(slot)?.as_ref()?.fenster.as_ref()?;
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
        Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
    })
}

fn tippen(x: i32, y: i32) {
    sys::eingabe::maus(x, y, 1);
    std::thread::sleep(Duration::from_millis(50));
    sys::eingabe::maus(x, y, 0);
    std::thread::sleep(Duration::from_millis(150));
}

/// Starten, Fenster abwarten, über das Kreuz schliessen (wie ein Nutzer;
/// auch Folgefenster), notfalls kooperativ beenden. false = nicht
/// gestartet oder nicht zu beenden.
fn einmal(name: &str) -> bool {
    let Ok(pid) = kern::starte_name(name) else { return false };
    let t = Instant::now();
    while !sys::fenster_liste().iter().any(|f| f.pid == pid) && kern::ende_von(pid).is_none() && t.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..4 {
        let Some(slot) = sys::fenster_liste().iter().rev().find(|f| f.pid == pid).map(|f| f.slot) else { break };
        let Some((x, y)) = kreuz(slot) else { break };
        tippen(x, y);
        std::thread::sleep(Duration::from_millis(400));
    }
    let t = Instant::now();
    while kern::liste().iter().any(|p| p.pid == pid) && t.elapsed() < Duration::from_secs(4) {
        kern::aufraeumen();
        std::thread::sleep(Duration::from_millis(20));
    }
    kern::liste().iter().all(|p| p.pid != pid)
}

#[test]
fn kein_leck_im_system_heap() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_leck_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kolibri/daten/logo.png"), wurzel.join("logo.png")).unwrap();
    // wie am Gerät ohne eigene Wahl; Lagen und Abläufe gelten für diesen Stil
    kern::thema::vorgabe_setzen(kern::thema::OLDSCHOOL);
    kern::init(&kern::PC, desktop::PROGRAMME);
    // wie am Board: Programme enden ohne Abwickeln (keine Destruktoren)
    kern::TEST_OHNE_ABWICKELN.store(true, std::sync::atomic::Ordering::Relaxed);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    // wie am Board: SD-Karte mit dem Ordner von ESP32-OS (Notizen, Musik …)
    let sd = wurzel.join("sd");
    std::fs::create_dir_all(sd.join("ESP32-OS/Notizen")).unwrap();
    std::fs::write(sd.join("ESP32-OS/Notizen/Einkauf.txt"), b"Brot
Milch
").unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let anwendungen = desktop::anwendungen();
    desktop::shell::anwendungen_setzen(&anwendungen);
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // Fehlersuche: LECK_SPUR=<programm> – zweiter Durchgang mit Spur, noch
    // belegte Blöcke mit Backtrace ausgeben, dann Ende
    if let Ok(name) = std::env::var("LECK_SPUR") {
        einmal(&name);
        ruhig();
        kern::spur_starten();
        einmal(&name);
        ruhig();
        for (n, bt) in kern::spur_offen() {
            let zeilen: Vec<&str> = bt.lines().filter(|z| z.contains("esp32") && !z.contains("alloc.rs") && !z.contains("backtrace")).take(14).collect();
            println!("=== {n} B
{}", zeilen.join("
"));
        }
        return;
    }
    let mut programme: Vec<&str> = anwendungen.iter().map(|a| a.programm).filter(|p| !p.starts_with('@')).collect();
    programme.extend(["@menu", "@meldung"]);
    let mut zeilen = Vec::new();
    let mut lecks = Vec::new();
    for name in programme {
        let mut stand = Vec::new();
        for _ in 0..DURCHGAENGE {
            let vorher = ruhig();
            if !einmal(name) {
                break;
            }
            stand.push(ruhig() - vorher);
        }
        if stand.len() < DURCHGAENGE {
            zeilen.push(format!("{name:16} nicht gestartet"));
            continue;
        }
        let danach: isize = stand[1..].iter().sum::<isize>() / (DURCHGAENGE as isize - 1);
        zeilen.push(format!("{name:16} erster {:>8} B, danach je Durchgang {:>7} B  {stand:?}", stand[0], danach));
        // Leck: jeder Durchgang nach dem ersten lässt etwas zurück (ein
        // einzelner Wert ist ein spät gefüllter Zwischenspeicher)
        if stand[1..].iter().all(|&d| d > 0) && danach > ERLAUBT {
            lecks.push(format!("{name}: {danach} B je Durchgang"));
        }
    }
    // wie im Alltag und im Dauertest: das Startmenü endet, weil man darin ein
    // Programm startet (vorher blieben dabei 12 Symbolkopien im System-Heap)
    let mut stand = Vec::new();
    for _ in 0..DURCHGAENGE {
        let vorher = ruhig();
        tippen(40, 340);
        let t = Instant::now();
        while !sys::fenster_liste().iter().any(|f| f.titel == "ESP32-OS") && t.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        let (x, y) = desktop::shell::menue_eintrag_mitte("rechner").expect("Rechner im Menü");
        tippen(x, y);
        let t = Instant::now();
        while !sys::fenster_liste().iter().any(|f| f.titel == "Calculator") && t.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        if let Some(slot) = sys::fenster_liste().iter().find(|f| f.titel == "Calculator").map(|f| f.slot)
            && let Some((x, y)) = kreuz(slot)
        {
            tippen(x, y);
        }
        std::thread::sleep(Duration::from_millis(500));
        stand.push(ruhig() - vorher);
    }
    let danach: isize = stand[1..].iter().sum::<isize>() / (DURCHGAENGE as isize - 1);
    zeilen.push(format!("{:16} erster {:>8} B, danach je Durchgang {:>7} B  {stand:?}", "Menü→Rechner", stand[0], danach));
    if stand[1..].iter().all(|&d| d > 0) && danach > ERLAUBT {
        lecks.push(format!("Menü startet Programm: {danach} B je Durchgang"));
    }
    println!("System-Heap je Programm (Start und Ende):\n{}", zeilen.join("\n"));
    let a = kern::neue_abstuerze();
    assert!(a.is_empty(), "Abstürze {a:?}");
    assert!(lecks.is_empty(), "Leck im System-Heap: {lecks:?}\n{}", zeilen.join("\n"));
    let _ = std::fs::remove_dir_all(&wurzel);
}
