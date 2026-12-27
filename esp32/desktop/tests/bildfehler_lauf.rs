//! Q2.3: Bildfehler suchen. Am PC wird jeder Schritt geprüft (Fenster
//! da/weg/verschoben, Menü auf/zu, kein Absturz); dieselben Schritte mit
//! Board-Wartezeiten ergeben den Autopiloten für den Board-Lauf
//! (`Q23_AUTOPILOT_NEU=1` schreibt `werkzeuge/board/q23_autopilot.txt` und
//! die Fotozeiten `q23_fotos.txt`, Sekunden ab Desktop-Start).
//!
//! Ablauf: jedes harmlose Programm aus dem Startmenü öffnen, am Titel
//! ziehen, mit dem X schliessen (Foto nach jedem Schritt); drei Fenster
//! offen und über die Taskleiste schnell hin und her wechseln; Startmenü
//! zehnmal schnell auf und zu. Bedient wird nur Harmloses: kein Programm
//! speichert oder löscht etwas (Notizen: X ohne Speichern), keine Spiele
//! (eigene Abbilder), kein Bildschirmfoto-Programm (schriebe eine Datei).
#![cfg(target_pointer_width = "32")]
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

const START: (i32, i32) = (40, 340);
/// Beginn am Board: Desktop steht, WLAN verbunden.
const BEGINN_MS: u64 = 25_000;
/// Abstand der Fingerpunkte beim Ziehen (Board-Zeit).
const TAKT_MS: u64 = 16;
/// Programme aus dem Startmenü (Ordner, Programm; harmlos, ohne eigene
/// Abbilder).
const PROGRAMME: [(&str, &str); 17] = [
    ("", "info"),
    ("", "rechner"),
    ("", "uhr"),
    ("", "kalender"),
    ("", "notizen"),
    ("", "einstellungen"),
    ("", "dateimanager"),
    ("", "musik"),
    ("", "wetter"),
    ("system", "taskmanager"),
    ("mehr", "shell"),
    ("mehr", "passwordgen"),
    ("mehr", "thashview"),
    ("mehr", "matrix"),
    ("mehr", "basic_gui"),
    ("mehr", "boxlib_demo"),
    ("mehr", "appstore"),
];

#[derive(Clone, Debug)]
enum Schritt {
    Tipp(i32, i32),
    /// Schneller Tipp (80 ms gedrückt, alle 150 ms).
    TippSchnell(i32, i32),
    /// Ziehen von (x0, y0) nach (x1, y1) in `ms`, vorher kurz halten.
    Ziehen(i32, i32, i32, i32, u64),
    Warte(u64),
    Foto,
}

struct Lauf {
    g: Gesten,
    t: u64,
    schritte: Vec<Schritt>,
}

impl Lauf {
    fn takt(&mut self, f: [Option<(i32, i32)>; 2], ms: u64) {
        self.g.schritt(self.t, f);
        self.t += ms;
        std::thread::sleep(Duration::from_millis(ms.min(30)));
    }
    fn tipp(&mut self, x: i32, y: i32) {
        self.schritte.push(Schritt::Tipp(x, y));
        self.takt([Some((x, y)), None], 120);
        for _ in 0..10 {
            self.takt([None, None], 20);
        }
    }
    fn tipp_schnell(&mut self, x: i32, y: i32) {
        self.schritte.push(Schritt::TippSchnell(x, y));
        self.takt([Some((x, y)), None], 80);
        for _ in 0..4 {
            self.takt([None, None], 20);
        }
    }
    fn ziehen(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, ms: u64) {
        self.schritte.push(Schritt::Ziehen(x0, y0, x1, y1, ms));
        let n = (ms / TAKT_MS).max(1) as i32;
        for i in 0..=n {
            self.takt([Some((x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n)), None], TAKT_MS);
        }
        for _ in 0..10 {
            self.takt([None, None], 20);
        }
    }
    fn warte(&mut self, board_ms: u64) {
        self.schritte.push(Schritt::Warte(board_ms));
        let ms = (board_ms / 4).clamp(200, 2500);
        self.t += ms;
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn foto(&mut self) {
        self.schritte.push(Schritt::Foto);
    }
}

fn fenster_slots() -> Vec<(usize, String)> {
    sys::fenster_liste().into_iter().filter(|f| !f.titel.starts_with('@')).map(|f| (f.slot, f.titel)).collect()
}

/// Kreuz und Rechteck eines Fensters.
fn fenster_teile(slot: usize) -> Option<((i32, i32), (i32, i32, i32, i32))> {
    kern::fenster::mit_welt(|w| {
        let f = w.slots.get(slot)?.as_ref()?.fenster.as_ref()?;
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
        Some(((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2), (f.x, f.y, f.w, f.h)))
    })
}

fn abstuerze() -> Vec<String> {
    kern::neue_abstuerze().into_iter().map(|(n, e)| format!("{n}: {e:?}")).collect()
}

/// Programm aus dem Startmenü öffnen; Slot seines Fensters.
fn oeffnen(l: &mut Lauf, ordner: &str, programm: &str, board_ms: u64) -> usize {
    let vorher = fenster_slots();
    l.tipp(START.0, START.1);
    l.warte(1200);
    if !ordner.is_empty() {
        let (x, y) = desktop::shell::menue_eintrag_mitte(&format!("@{ordner}")).unwrap_or_else(|| panic!("Ordner {ordner}"));
        l.tipp(x, y);
        l.warte(1200);
    }
    let (x, y) = desktop::shell::menue_eintrag_mitte_in(ordner, programm).unwrap_or_else(|| panic!("{programm} im Menü"));
    l.tipp(x, y);
    l.warte(board_ms);
    let neu: Vec<(usize, String)> = fenster_slots().into_iter().filter(|f| !vorher.contains(f)).collect();
    let (slot, _) = neu.iter().rev().find(|(s, _)| fenster_teile(*s).is_some()).cloned().unwrap_or_else(|| panic!("{programm}: kein Fenster (neu {neu:?})"));
    slot
}

fn schliessen(l: &mut Lauf, slot: usize, programm: &str) {
    let (kreuz, _) = fenster_teile(slot).unwrap_or_else(|| panic!("{programm}: kein Kreuz"));
    l.tipp(kreuz.0, kreuz.1);
    l.warte(2000);
    assert!(
        !fenster_slots().iter().any(|f| f.0 == slot),
        "{programm}: nach dem Kreuz {kreuz:?} noch offen; Fenster {:?}",
        sys::fenster_liste().iter().map(|f| (f.slot, f.titel.clone(), f.aktiv, f.minimiert)).collect::<Vec<_>>()
    );
    let a = abstuerze();
    assert!(a.is_empty(), "{programm}: Abstürze {a:?}");
}

fn board_autopilot(schritte: &[Schritt]) -> (String, Vec<u64>) {
    let mut ev = Vec::new();
    let mut fotos = Vec::new();
    let mut t = BEGINN_MS;
    for s in schritte {
        match *s {
            Schritt::Tipp(x, y) => {
                ev.push(format!("{t}:{x}:{y}:1"));
                ev.push(format!("{}:{x}:{y}:0", t + 120));
                t += 300;
            }
            Schritt::TippSchnell(x, y) => {
                ev.push(format!("{t}:{x}:{y}:1"));
                ev.push(format!("{}:{x}:{y}:0", t + 80));
                t += 150;
            }
            Schritt::Ziehen(x0, y0, x1, y1, ms) => {
                let n = (ms / TAKT_MS).max(1);
                for i in 0..=n {
                    let (x, y) = (x0 + (x1 - x0) * i as i32 / n as i32, y0 + (y1 - y0) * i as i32 / n as i32);
                    ev.push(format!("{}:{x}:{y}:1", t + i * TAKT_MS));
                }
                ev.push(format!("{}:{x1}:{y1}:0", t + (n + 1) * TAKT_MS));
                t += (n + 1) * TAKT_MS + 250;
            }
            Schritt::Warte(ms) => t += ms,
            // Foto in der nächsten vollen Sekunde danach (Autopilot-Uhr)
            Schritt::Foto => {
                fotos.push(t.div_ceil(1000));
                t = t.div_ceil(1000) * 1000 + 500;
            }
        }
    }
    (ev.join(","), fotos)
}

#[test]
fn bildfehler_ablauf() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_q23_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let sd = wurzel.join("sd");
    std::fs::create_dir_all(&sd).unwrap();
    // wie am Board: Ersteinrichtung schon erledigt (sonst läge ihr Fenster
    // in der Taskleiste und verschöbe die Einträge)
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]
setup=1
language=de
").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let _ = abstuerze();
    let mut l = Lauf { g: Gesten::default(), t: 5000, schritte: Vec::new() };

    // 1) jedes Programm: öffnen, ziehen, schliessen
    for (ordner, p) in PROGRAMME {
        let s = oeffnen(&mut l, ordner, p, if p == "wetter" { 6000 } else { 2500 });
        l.foto();
        let (_, (x, y, w, _)) = fenster_teile(s).unwrap();
        // am Titel (Mitte der Titelleiste, links vom Kreuz) ziehen
        let (tx, ty) = (x + w / 3, y + 12);
        let vorher = (x, y);
        l.ziehen(tx, ty, tx - 60, ty + 40, 400);
        l.warte(800);
        let (_, (nx, ny, _, _)) = fenster_teile(s).unwrap();
        // unbewegliche Fenster bleiben (z. B. maximiert) – dann kein Foto nötig
        if (nx, ny) != vorher {
            l.foto();
            l.ziehen(tx - 60, ty + 40, tx, ty, 400);
            l.warte(800);
        }
        schliessen(&mut l, s, p);
        l.foto();
    }

    // 2) drei Fenster offen, über die Taskleiste schnell wechseln
    let offen: Vec<usize> = ["rechner", "uhr", "kalender"].iter().map(|p| oeffnen(&mut l, "", p, 2500)).collect();
    let eintraege: Vec<(i32, i32)> = (0..3).map(|i| desktop::shell::fenster_eintrag_mitte(i, 3)).collect();
    for runde in 0..10 {
        for &(x, y) in &eintraege {
            l.tipp_schnell(x, y);
        }
        if runde % 3 == 0 {
            l.foto();
        }
    }
    l.warte(1000);
    l.foto();
    assert!(abstuerze().is_empty());
    for (s, p) in offen.into_iter().zip(["rechner", "uhr", "kalender"]) {
        // minimiert (Eintrag des aktiven Fensters antippen minimiert)? Über
        // seinen Eintrag in der Taskleiste zurückholen
        // Reihenfolge wie die Taskleiste: nach dem Start (Q2.3)
        let mut liste: Vec<_> = sys::fenster_liste().into_iter().filter(|f| f.ebene == 0 && !f.titel.starts_with('@')).collect();
        liste.sort_by_key(|f| (f.pid, f.tid));
        // (auch inaktiv: Kreuz könnte unter einem anderen Fenster liegen)
        if let Some(i) = liste.iter().position(|f| f.slot == s && (f.minimiert || !f.aktiv)) {
            let (x, y) = desktop::shell::fenster_eintrag_mitte(i, liste.len());
            l.tipp(x, y);
            l.warte(800);
        }
        assert!(sys::fenster_liste().iter().any(|f| f.slot == s && !f.minimiert), "{p}: wieder sichtbar");
        schliessen(&mut l, s, p);
    }

    // 3) Startmenü zehnmal schnell auf und zu
    let n = fenster_slots().len();
    for i in 0..10 {
        l.tipp_schnell(START.0, START.1);
        if i == 4 {
            l.foto();
        }
        l.tipp_schnell(START.0, START.1);
    }
    // die Gestenerkennung gibt einen Klick erst im nächsten Schritt frei –
    // ohne weitere Schritte käme der letzte Tipp am PC nie an (am Board
    // läuft sie jedes Bild weiter)
    for _ in 0..10 {
        l.takt([None, None], 20);
    }
    l.warte(1500);
    l.foto();
    assert_eq!(fenster_slots().len(), n, "Menü bleibt nicht offen");
    let a = abstuerze();
    assert!(a.is_empty(), "Abstürze {a:?}");

    let (ap, fotos) = board_autopilot(&l.schritte);
    eprintln!("Q23-Lauf am Board: {} Ereignisse, {} Fotos, letztes bei {} s", ap.split(',').count(), fotos.len(), fotos.last().unwrap_or(&0));
    if std::env::var_os("Q23_AUTOPILOT_NEU").is_some() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../werkzeuge/board");
        std::fs::write(dir.join("q23_autopilot.txt"), &ap).unwrap();
        std::fs::write(dir.join("q23_fotos.txt"), fotos.iter().map(u64::to_string).collect::<Vec<_>>().join(",")).unwrap();
    }
    let _ = std::fs::remove_dir_all(&wurzel);
}
