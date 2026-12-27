//! Extremtest (06.12.): ein ungeduldiger Nutzer, gesteuert über den
//! Autopiloten. Ein fester Zufalls-Seed (`EXTREM_SEED`) mischt die
//! Szenarien zu einem Ablauf von `EXTREM_MINUTEN` Board-Minuten; jedes
//! kommt mindestens zweimal vor:
//!
//! - **programme**: zwei bis vier Programme öffnen, über die Taskleiste
//!   wechseln, ziehen, alle schliessen
//! - **browser**: Seite laden, wischen (blättern), Links antippen, beim
//!   Laden einer weiteren Seite schliessen (Abbruch)
//! - **tastatur**: Notizen, schnell tippen (Gross, klein, Zahlen), löschen,
//!   ungespeichert schliessen
//! - **musik**: Musik spielt, daneben Dateimanager und Browser
//! - **appstore**: Doom entfernen und neu installieren
//! - **doom**, **quake**: Spiel starten (Neustart ins Spielabbild), dort
//!   spielt `ESP32OS_SPIEL_TIPPEN` kurz und kehrt zurück; der Autopilot
//!   macht am Wiederaufsetzpunkt `!weiter` weiter
//! - **dateien**: im Testordner der SD-Karte einen Ordner anlegen (Name
//!   über die Tastatur), PDF und Bild öffnen, den Ordner löschen
//! - **wlan**: WLAN aus und wieder an, während der Browser lädt
//! - **speicher**: viele Programme offen, dann der Browser (gross)
//! - **hektik**: Startmenü schnell auf und zu
//!
//! Am PC läuft jeder Schritt mit und wird geprüft (Fenster, oberstes
//! Fenster, Tastatur, Dateien, keine Abstürze). Was nur das Board kann
//! (Spiele, App-Store, WLAN), prüft die Auswertung am Log. Jedes Szenario
//! endet mit einem Prüfpunkt (`!pruef n`: offene Programme und Tastatur)
//! und einem Foto. `EXTREM_AUTOPILOT_NEU=1` schreibt nach
//! `werkzeuge/board/` (oder in den Ordner `EXTREM_AUSGABE`): `extrem_autopilot.txt`, `extrem_ende_ms.txt`,
//! `extrem_erwartung.txt` (Prüfpunkte und Log-Muster je Szenario).
//!
//! Auf der SD-Karte arbeitet der Test nur in `ESP32-OS/Extremtest` (legt
//! die Firmware des Extremtests beim Start neu an) – der Dateimanager wird
//! direkt dort geöffnet, nie in der Wurzel der Karte.
#![cfg(target_pointer_width = "32")]
use desktop::gesten::Gesten;
use desktop::tastatur::{sondertaste, tastenmitte};
use kern::{KernAlloc, sys};
use std::fmt::Write as _;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Startknopf der Taskleiste.
const START: (i32, i32) = (40, 340);
/// Testordner auf der SD-Karte (Board: `/sdcard/ESP32-OS/Extremtest`).
const ORDNER: &str = "/sd0/1/ESP32-OS/Extremtest";
/// Leichte Programme mit genau einem Fenster und ohne Tastatur beim Öffnen:
/// (Ordner im Menü, Programm). Nicht dabei: „Steuerelemente“ (boxlib_demo)
/// setzt den Fokus in ein Textfeld unten, die Tastatur liegt dann über der
/// Taskleiste (gewollt: sie weicht dem Textfeld aus).
const LEICHT: &[(&str, &str)] = &[
    ("", "info"),
    ("", "rechner"),
    ("", "uhr"),
    ("", "kalender"),
    ("mehr", "basic_gui"),
    ("mehr", "libimg_demo"),
    ("mehr", "passwordgen"),
    ("mehr", "matrix"),
];
/// Seiten für den Browser (grosse und kleine; 20min.ch ist zu gross für den
/// Speicher des Browsers und muss die Speichermeldung zeigen, nicht abstürzen).
const SEITEN: &[&str] = &[
    "https://example.com/",
    "https://de.wikipedia.org/wiki/ESP32",
    "https://html.duckduckgo.com/html/?q=esp32",
    "https://www.20min.ch/",
    "https://news.ycombinator.com/",
    "https://en.wikipedia.org/wiki/RISC-V",
];
const SZENARIEN: &[&str] = &["programme", "browser", "tastatur", "musik", "appstore", "doom", "quake", "dateien", "wlan", "speicher", "hektik"];
/// Beginn am Board: Desktop steht, WLAN verbunden.
const BEGINN_MS: u64 = 25_000;
/// Nach dem letzten Szenario: ruhig, bis die Speicherwacht (alle 30 s) den
/// Endstand mit allen Programmen zu meldet.
const NACHLAUF_MS: u64 = 75_000;

#[derive(Clone, Debug)]
enum Schritt {
    Tipp(i32, i32),
    /// Ziehen von – nach in `n` Schritten zu je 60 ms.
    Ziehen(i32, i32, i32, i32, u64),
    /// Schneller Tastendruck (60 ms, danach 140 ms frei).
    Taste(i32, i32),
    /// Finger liegt `ms` still (langes Drücken).
    Halten(i32, i32, u64),
    Warte(u64),
    /// Alles beenden, was noch offen ist (`t:0:0:9`).
    Aufraeumen,
    /// Autopilot-Befehl `!…` (siehe `Desktop::autopilot`).
    Befehl(String),
}

/// xorshift64* – fester Seed, derselbe Ablauf auf jedem Rechner.
struct Zufall(u64);
impl Zufall {
    fn n(&mut self, m: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % m.max(1)
    }
    fn zwischen(&mut self, a: u64, b: u64) -> u64 {
        a + self.n((b - a + 1) as usize) as u64
    }
}

struct Lauf {
    g: Gesten,
    t: u64,
    schritte: Vec<Schritt>,
    z: Zufall,
    /// Prüfpunkte: Nummer, erwartete Programme, Tastatur, frei (am Board
    /// zählt jedes Ergebnis ohne Absturz, z. B. Speicher knapp).
    pruef: Vec<(u32, Vec<String>, bool, bool)>,
    /// Log-Muster je Szenario (Nummer, Regex).
    muster: Vec<(u32, String)>,
    /// erwartete Ordnerlisten (`!ls`): Szenario, Pfad, Namen.
    listen: Vec<(u32, String, Vec<String>)>,
    szenario: u32,
    foto: u32,
    /// Board-Dauer bisher (ms), wie `board_autopilot` sie zählt.
    board_ms: u64,
}

impl Lauf {
    fn takt(&mut self, f: [Option<(i32, i32)>; 2], ms: u64) {
        self.g.schritt(self.t, f);
        self.t += ms;
        std::thread::sleep(Duration::from_millis(ms.min(30)));
    }

    fn tipp(&mut self, (x, y): (i32, i32)) {
        self.schritte.push(Schritt::Tipp(x, y));
        self.board_ms += 300;
        self.takt([Some((x, y)), None], 120);
        for _ in 0..10 {
            self.takt([None, None], 20);
        }
    }

    fn taste(&mut self, (x, y): (i32, i32)) {
        self.schritte.push(Schritt::Taste(x, y));
        self.board_ms += 200;
        self.takt([Some((x, y)), None], 60);
        for _ in 0..7 {
            self.takt([None, None], 20);
        }
    }

    fn ziehen(&mut self, (x0, y0): (i32, i32), (x1, y1): (i32, i32), n: u64) {
        self.schritte.push(Schritt::Ziehen(x0, y0, x1, y1, n));
        self.board_ms += (n + 1) * 60 + 300;
        let k = n.max(1) as i32;
        for i in 0..=n as i32 {
            let (x, y) = (x0 + (x1 - x0) * i / k, y0 + (y1 - y0) * i / k);
            self.takt([Some((x, y)), None], 60);
        }
        for _ in 0..10 {
            self.takt([None, None], 20);
        }
    }

    fn halten(&mut self, (x, y): (i32, i32), ms: u64) {
        self.schritte.push(Schritt::Halten(x, y, ms));
        self.board_ms += ms + 300;
        let mut r = ms;
        while r > 0 {
            let d = r.min(50);
            self.takt([Some((x, y)), None], d);
            r -= d;
        }
        for _ in 0..10 {
            self.takt([None, None], 20);
        }
    }

    /// Board-Wartezeit; am PC kürzer.
    fn warte(&mut self, board_ms: u64) {
        self.schritte.push(Schritt::Warte(board_ms));
        self.board_ms += board_ms;
        let ms = (board_ms / 6).clamp(150, 2000);
        self.t += ms;
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn befehl(&mut self, b: &str) {
        self.schritte.push(Schritt::Befehl(b.to_string()));
        // am PC ausführen, was der PC kann
        if let Some(rest) = b.strip_prefix("start ") {
            let (prog, param) = rest.split_once(' ').unwrap_or((rest, ""));
            let r = kern::datei::starten(&format!("/sys/{prog}"), param);
            assert!(r > 0, "Start {rest}: {r}");
        }
    }

    fn aufraeumen(&mut self) {
        self.schritte.push(Schritt::Aufraeumen);
        self.board_ms += 1_000;
        let offen = programme();
        assert!(offen.is_empty(), "Szenario {}: vor dem Aufräumen noch offen: {offen:?}", self.szenario);
    }

    fn pruef(&mut self, frei: bool) {
        let n = self.pruef.len() as u32 + 1;
        self.befehl(&format!("pruef {n}"));
        self.pruef.push((n, programme(), tastatur_sichtbar(), frei));
    }

    fn foto(&mut self) {
        self.befehl(&format!("foto {}", self.foto));
        self.foto += 1;
        self.warte(500);
    }

    fn erwarte_log(&mut self, muster: &str) {
        self.muster.push((self.szenario, muster.to_string()));
    }
}

/// Offene Programme wie `!pruef` am Board: ohne Dienste, mit Menü und Meldung.
fn programme() -> Vec<String> {
    let mut v: Vec<String> = kern::liste().iter().filter(|p| !p.name.starts_with('@') || p.name == "@menu" || p.name == "@meldung").map(|p| p.name.to_string()).collect();
    v.sort_unstable();
    v
}

fn tastatur_sichtbar() -> bool {
    let tastatur: Vec<u32> = kern::liste().iter().filter(|p| p.name == "@tastatur").map(|p| p.pid).collect();
    sys::fenster_liste().iter().any(|f| tastatur.contains(&f.pid) && !f.minimiert)
}

/// Fenster von Programmen (ohne Dienste).
fn programmfenster() -> Vec<usize> {
    let dienste: Vec<u32> = kern::liste().iter().filter(|p| p.name.starts_with('@')).map(|p| p.pid).collect();
    sys::fenster_liste().into_iter().filter(|f| !dienste.contains(&f.pid)).map(|f| f.slot).collect()
}

fn menue_offen() -> bool {
    kern::liste().iter().any(|p| p.name == "@menu")
}

/// Rechteck des Fensters in `slot` (Bildschirm).
fn rechteck(slot: usize) -> (i32, i32, i32, i32) {
    kern::fenster::mit_welt(|w| {
        let f = w.slots[slot].as_ref().and_then(|s| s.fenster.as_ref()).expect("Fenster");
        (f.x, f.y, f.w, f.h)
    })
}

/// Knöpfe eines Fensters: (Kennung, Mitte auf dem Bildschirm), ohne Systemknöpfe.
fn knoepfe(slot: usize) -> Vec<(u32, (i32, i32))> {
    kern::fenster::mit_welt(|w| {
        let Some(f) = w.slots.get(slot).and_then(|s| s.as_ref()).and_then(|s| s.fenster.as_ref()) else {
            return Vec::new();
        };
        f.knoepfe.iter().filter(|k| !k.system).map(|k| (k.id, (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))).collect()
    })
}

fn kreuz(slot: usize) -> Option<(i32, i32)> {
    kern::fenster::mit_welt(|w| {
        let f = w.slots.get(slot)?.as_ref()?.fenster.as_ref()?;
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
        Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
    })
}

fn titelpunkt(slot: usize) -> (i32, i32) {
    let (x, y, w, _) = rechteck(slot);
    (x + w / 3, y + 8)
}

/// Oberstes Programmfenster mit Kreuz.
fn oberstes() -> Option<usize> {
    let p = programmfenster();
    let stapel = kern::fenster::mit_welt(|w| w.stapel.clone());
    stapel.into_iter().rev().find(|s| p.contains(s) && kreuz(*s).is_some())
}

/// Slot des (obersten) Fensters von Programm `name`.
fn fenster_von(name: &str) -> Option<usize> {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name).map(|p| p.pid).collect();
    let stapel = kern::fenster::mit_welt(|w| w.stapel.clone());
    let liste = sys::fenster_liste();
    stapel.into_iter().rev().find(|s| liste.iter().any(|f| f.slot == *s && pids.contains(&f.pid)))
}

fn taskleisten_eintrag(slot: usize) -> Option<(i32, i32)> {
    kern::fenster::mit_welt(|w| {
        w.slots.iter().flatten().filter_map(|z| z.fenster.as_ref()).find_map(|f| {
            f.knoepfe.iter().find(|k| !k.system && k.id == 100 + slot as u32).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
        })
    })
}

fn keine_abstuerze(was: &str) {
    let a: Vec<String> = kern::neue_abstuerze().into_iter().map(|(n, e)| format!("{n}: {e:?}")).collect();
    assert!(a.is_empty(), "{was}: Abstürze {a:?}");
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    for _ in 0..500 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("Zeitüberschreitung: {was} (offen {:?})", programme());
}

/// Programm über das Startmenü öffnen; liefert den Slot seines Fensters.
fn oeffnen(l: &mut Lauf, ordner: &str, programm: &str, board_ms: u64) -> usize {
    l.tipp(START);
    l.warte(1200);
    assert!(menue_offen(), "{programm}: Menü öffnet nicht");
    if !ordner.is_empty() {
        let p = desktop::shell::menue_eintrag_mitte(&format!("@{ordner}")).unwrap_or_else(|| panic!("Ordner {ordner}"));
        l.tipp(p);
        l.warte(1200);
    }
    let p = desktop::shell::menue_eintrag_mitte_in(ordner, programm).unwrap_or_else(|| panic!("{programm} im Menü"));
    l.tipp(p);
    l.warte(board_ms);
    bis(|| fenster_von(programm).is_some(), programm);
    assert!(!menue_offen(), "{programm}: Menü nach dem Start offen");
    assert!(programm == "notizen" || !tastatur_sichtbar(), "{programm}: Tastatur erschienen");
    keine_abstuerze(programm);
    fenster_von(programm).unwrap()
}

fn schliessen_oberstes(l: &mut Lauf, board_ms: u64) {
    let s = oberstes().expect("ein Fenster oben");
    let k = kreuz(s).expect("Kreuz");
    l.tipp(k);
    l.warte(board_ms);
    keine_abstuerze("schliessen");
}

fn alle_schliessen(l: &mut Lauf) {
    let mut n = 0;
    while oberstes().is_some() {
        schliessen_oberstes(l, 1_500);
        n += 1;
        assert!(n < 20, "Fenster gehen nicht zu: {:?}", programme());
    }
    bis(|| programme().is_empty(), "alles zu");
}

/// Tastatur: Lage der Tasten (Bildschirm) für das aktuelle Textfeld.
struct Tasten {
    oben: i32,
}
impl Tasten {
    fn neu() -> Tasten {
        bis(|| sys::tastatur_soll().0 && tastatur_sichtbar(), "Tastatur erscheint");
        std::thread::sleep(Duration::from_millis(200));
        let oben = desktop::tastatur::oben();
        Tasten { oben }
    }
    fn auf(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (x, self.oben + y)
    }
    /// Text tippen; Grossbuchstaben über Shift, Ziffern über „123“ (zurück
    /// mit „123“).
    fn tippen(&self, l: &mut Lauf, text: &str) {
        for c in text.chars() {
            let (ebene, x, y) = tastenmitte(c, 640).unwrap_or_else(|| panic!("Taste {c}"));
            match ebene {
                "gross" => {
                    l.taste(self.auf(sondertaste("shift", 640)));
                    let (_, x, y) = tastenmitte(c.to_ascii_lowercase(), 640).unwrap();
                    l.taste(self.auf((x, y)));
                }
                "sonder" => {
                    l.taste(self.auf(sondertaste("123", 640)));
                    l.taste(self.auf((x, y)));
                    l.taste(self.auf(sondertaste("123", 640)));
                }
                _ => l.taste(self.auf((x, y))),
            }
        }
    }
    fn loeschen(&self, l: &mut Lauf, n: usize) {
        for _ in 0..n {
            l.taste(self.auf(sondertaste("rueck", 640)));
        }
    }
}

const WOERTER: &[&str] = &["Hallo", "esp", "Welt", "Test", "Kolibri", "board", "Guition", "tippen", "schnell", "Notiz"];

fn text_zufall(z: &mut Zufall) -> String {
    let mut t = String::new();
    for i in 0..z.zwischen(3, 5) {
        if i > 0 {
            t.push(' ');
        }
        t.push_str(WOERTER[z.n(WOERTER.len())]);
        if z.n(3) == 0 {
            let _ = write!(t, "{}", z.zwischen(0, 999));
        }
    }
    t
}

// ------------------------------------------------------------- Szenarien

fn programme_szenario(l: &mut Lauf) {
    let k = l.z.zwischen(2, 4) as usize;
    let mut wahl: Vec<(&str, &str)> = Vec::new();
    while wahl.len() < k {
        let p = LEICHT[l.z.n(LEICHT.len())];
        if !wahl.contains(&p) {
            wahl.push(p);
        }
    }
    let mut slots = Vec::new();
    for (o, p) in &wahl {
        let ms = l.z.zwischen(1_500, 3_000);
        slots.push(oeffnen(l, o, p, ms));
    }
    for _ in 0..l.z.zwischen(3, 6) {
        // zu einem anderen Fenster wechseln (der Eintrag des obersten
        // Fensters minimiert es)
        let andere: Vec<usize> = slots.iter().copied().filter(|s| Some(*s) != oberstes()).collect();
        let s = andere[l.z.n(andere.len())];
        let p = taskleisten_eintrag(s).expect("Taskleisten-Eintrag");
        l.tipp(p);
        let ms = l.z.zwischen(400, 900);
        l.warte(ms);
        bis(|| oberstes() == Some(s), "Taskleiste holt das Fenster nach vorn");
    }
    let s = oberstes().unwrap();
    let t = titelpunkt(s);
    let ziel = (t.0 + l.z.zwischen(0, 80) as i32 - 40, t.1 + l.z.zwischen(0, 60) as i32 - 20);
    l.ziehen(t, ziel, 4);
    l.warte(500);
    l.pruef(false);
    l.foto();
    alle_schliessen(l);
}

fn browser_szenario(l: &mut Lauf) {
    let url = SEITEN[l.z.n(SEITEN.len())];
    l.befehl(&format!("start browser {url}"));
    l.warte(18_000);
    let s = fenster_von("browser").expect("Browser-Fenster");
    let (x, y, w, h) = rechteck(s);
    l.pruef(false);
    l.foto();
    // wischen: blättern nach unten und zurück
    for _ in 0..l.z.zwischen(2, 4) {
        l.ziehen((x + w / 2, y + h * 3 / 4), (x + w / 2, y + h / 3), 6);
        l.warte(1_500);
    }
    l.ziehen((x + w / 2, y + h / 3), (x + w / 2, y + h * 3 / 4), 6);
    l.warte(1_500);
    // Links antippen
    for _ in 0..2 {
        let p = (x + w / 6 + l.z.n((w * 2 / 3) as usize) as i32, y + h / 3 + l.z.n((h / 2) as usize) as i32);
        l.tipp(p);
        l.warte(10_000);
    }
    l.foto();
    // Abbruch: Link antippen und gleich schliessen
    l.tipp((x + w / 3, y + h * 2 / 3));
    let ms = l.z.zwischen(800, 2_500);
    l.warte(ms);
    let k = kreuz(fenster_von("browser").expect("Browser")).unwrap();
    l.tipp(k);
    l.warte(4_000);
    bis(|| fenster_von("browser").is_none(), "Browser zu");
    l.pruef(false);
}

fn tastatur_szenario(l: &mut Lauf) {
    // im Testordner: eigene Notizen speicherten sich von selbst (Z141)
    l.befehl(&format!("start notizen {ORDNER}"));
    l.warte(3_000);
    let s = fenster_von("notizen").expect("Notizen");
    let (x, y, w, h) = rechteck(s);
    l.tipp((x + w / 2, y + h / 2));
    l.warte(1_500);
    let t = Tasten::neu();
    let text = text_zufall(&mut l.z);
    t.tippen(l, &text);
    let weg = l.z.zwischen(2, 6) as usize;
    t.loeschen(l, weg);
    let mehr = text_zufall(&mut l.z);
    t.tippen(l, &format!(" {mehr}"));
    l.warte(800);
    l.befehl(&format!("log getippt {text}|{weg}| {mehr}"));
    l.pruef(false);
    l.foto();
    // ungespeichert: zweimal das Kreuz
    let k = kreuz(fenster_von("notizen").unwrap()).unwrap();
    l.tipp(k);
    l.warte(800);
    l.tipp(k);
    l.warte(1_500);
    bis(|| fenster_von("notizen").is_none(), "Notizen zu");
    l.pruef(false);
}

fn musik_szenario(l: &mut Lauf) {
    let titel = if l.z.n(2) == 0 { "Testmelodie.mid" } else { "daring_heart.ogg" };
    l.befehl(&format!("start musik {ORDNER}/{titel}"));
    l.warte(3_000);
    l.erwarte_log(&format!("Musik: spielt {}", titel.replace('.', "\\.")));
    l.befehl(&format!("start dateimanager {ORDNER}"));
    l.warte(3_000);
    let s = fenster_von("dateimanager").unwrap();
    let (x, y, w, h) = rechteck(s);
    l.ziehen((x + w * 2 / 3, y + h * 2 / 3), (x + w * 2 / 3, y + h / 3), 5);
    l.warte(1_000);
    let url = SEITEN[l.z.n(SEITEN.len())];
    l.befehl(&format!("start browser {url}"));
    l.warte(15_000);
    l.pruef(false);
    l.foto();
    alle_schliessen(l);
    l.pruef(false);
}

fn appstore_szenario(l: &mut Lauf) {
    oeffnen(l, "mehr", "appstore", 3_000);
    let k = desktop::appstore::knopf_mitte(0).expect("Knopf Doom");
    // Entfernen braucht ein zweites Tippen
    l.tipp(k);
    l.warte(1_500);
    l.tipp(k);
    l.warte(6_000);
    l.erwarte_log("APP-STORE: doomapp entfernt");
    l.foto();
    // neu installieren (lokale Testquelle)
    l.tipp(k);
    l.warte(70_000);
    l.erwarte_log("APP-STORE: (guition-)?doomapp\\.bin installiert und geprüft");
    l.pruef(false);
    l.foto();
    alle_schliessen(l);
    l.pruef(false);
}

fn spiel_szenario(l: &mut Lauf, spiel: &str) {
    l.tipp(START);
    l.warte(1_200);
    let p = desktop::shell::menue_eintrag_mitte("@spiele").expect("Spiele im Menü");
    l.tipp(p);
    l.warte(1_200);
    let p = desktop::shell::menue_eintrag_mitte_in("spiele", &format!("@spiel_{spiel}")).expect("Spiel im Menü");
    l.tipp(p);
    // am Board: Neustart ins Spiel; zurück geht es hier weiter. Am PC fehlen
    // die Spieldaten – der Hinweis (nur am PC) geht ohne Board-Schritt zu
    l.befehl("weiter");
    std::thread::sleep(Duration::from_millis(300));
    for p in kern::liste().iter().filter(|p| p.name == "@meldung") {
        kern::beende(p.pid);
    }
    l.warte(25_000);
    let name = if spiel == "doom" { "Doom" } else { "Quake" };
    l.erwarte_log(&format!("{name} gestartet in"));
    l.erwarte_log(&format!("Wechsel {name} -> Konsole"));
    l.erwarte_log("Autopilot: weiter ab");
    bis(|| !menue_offen(), "Menü zu");
    l.pruef(false);
    l.foto();
}

/// Zeile des Eintrags `name` im Dateimanager (Knopf 100 + Index).
fn zeile(slot: usize, name: &str) -> (i32, i32) {
    let liste = desktop::dateimanager::lesen(ORDNER).unwrap();
    let i = liste.iter().position(|e| e.name == name).unwrap_or_else(|| panic!("{name} im Testordner"));
    knoepfe(slot).into_iter().find(|k| k.0 & 0xFFFF == 100 + i as u32).unwrap_or_else(|| panic!("Zeile {name}")).1
}

fn ordnerliste(l: &mut Lauf) {
    l.befehl(&format!("ls {ORDNER}"));
    let namen: Vec<String> = desktop::dateimanager::lesen(ORDNER).unwrap().into_iter().map(|e| e.name).collect();
    l.listen.push((l.szenario, ORDNER.to_string(), namen));
}

fn dateien_szenario(l: &mut Lauf) {
    let name = format!("extrem{}", l.szenario);
    l.befehl(&format!("start dateimanager {ORDNER}"));
    l.warte(3_000);
    bis(|| fenster_von("dateimanager").is_some(), "Dateimanager");
    let s = fenster_von("dateimanager").unwrap();
    // „Neuer Ordner“ (Knopf 3), Name über die Tastatur, Enter
    let neu = knoepfe(s).into_iter().find(|k| k.0 == 3).expect("Knopf Neuer Ordner").1;
    l.tipp(neu);
    l.warte(1_500);
    let t = Tasten::neu();
    t.loeschen(l, 20);
    t.tippen(l, &name);
    l.warte(500);
    l.taste(t.auf(sondertaste("enter", 640)));
    l.warte(2_000);
    bis(|| desktop::dateimanager::lesen(ORDNER).is_ok_and(|v| v.iter().any(|e| e.name == name)), "neuer Ordner");
    ordnerliste(l);
    l.pruef(false);
    for datei in ["quickstart.pdf", "foto.jpg"] {
        let s = fenster_von("dateimanager").unwrap();
        l.tipp(zeile(s, datei));
        l.warte(5_000);
        let prog = if datei.ends_with(".pdf") { "pdfbetrachter" } else { "bildbetrachter" };
        bis(|| fenster_von(prog).is_some(), prog);
        l.pruef(false);
        l.foto();
        schliessen_oberstes(l, 2_000);
        bis(|| fenster_von(prog).is_none(), "Betrachter zu");
    }
    // den neuen Ordner löschen: lange drücken → Kontextmenü → Löschen → Ja
    let s = fenster_von("dateimanager").unwrap();
    let z = zeile(s, &name);
    let vorher: Vec<usize> = sys::fenster_liste().into_iter().map(|f| f.slot).collect();
    l.halten(z, 900);
    l.warte(1_200);
    let menue = sys::fenster_liste().into_iter().map(|f| f.slot).find(|s| !vorher.contains(s)).expect("Kontextmenü");
    let mut eintraege = knoepfe(menue);
    eintraege.sort_by_key(|k| k.1.1);
    assert_eq!(eintraege.len(), 5, "Kontextmenü mit 5 Einträgen: {eintraege:?}");
    l.tipp(eintraege[4].1);
    l.warte(1_500);
    // die Rückfrage (Knöpfe 2 „Löschen“ und 3 „Abbrechen“) liegt oben; sie
    // kann den Slot des Kontextmenüs wiederverwenden
    let stapel = kern::fenster::mit_welt(|w| w.stapel.clone());
    let eigene = programmfenster();
    let frage = stapel.into_iter().rev().filter(|s| eigene.contains(s)).find(|s| {
        let k = knoepfe(*s);
        k.iter().any(|k| k.0 == 2) && k.iter().any(|k| k.0 == 3)
    });
    let frage = frage.expect("Rückfrage");
    let ja = knoepfe(frage).into_iter().find(|k| k.0 == 2).expect("Knopf Löschen").1;
    l.tipp(ja);
    l.warte(3_000);
    bis(|| desktop::dateimanager::lesen(ORDNER).is_ok_and(|v| !v.iter().any(|e| e.name == name)), "Ordner gelöscht");
    ordnerliste(l);
    l.pruef(false);
    l.foto();
    alle_schliessen(l);
}

fn wlan_szenario(l: &mut Lauf) {
    let url = SEITEN[l.z.n(SEITEN.len())];
    l.befehl(&format!("start browser {url}"));
    let ms = l.z.zwischen(2_000, 6_000);
    l.warte(ms);
    l.befehl("wlan aus");
    l.warte(8_000);
    l.erwarte_log("Autopilot: WLAN aus \\(war true\\)");
    l.pruef(false);
    l.foto();
    l.befehl("wlan an");
    l.warte(20_000);
    l.erwarte_log("Autopilot: WLAN an: Some\\(Ok");
    l.erwarte_log("WLAN: verbunden");
    let s = fenster_von("browser").expect("Browser");
    let (x, y, w, h) = rechteck(s);
    l.tipp((x + w / 3, y + h / 2));
    l.warte(10_000);
    l.pruef(false);
    l.foto();
    alle_schliessen(l);
}

fn speicher_szenario(l: &mut Lauf) {
    let k = l.z.zwischen(5, 8) as usize;
    let mut wahl: Vec<(&str, &str)> = Vec::new();
    while wahl.len() < k {
        let p = LEICHT[l.z.n(LEICHT.len())];
        if !wahl.contains(&p) {
            wahl.push(p);
        }
    }
    for (o, p) in &wahl {
        oeffnen(l, o, p, 2_000);
    }
    l.pruef(false);
    // dann das grosse Programm: Browser (10,5 MB)
    l.tipp(START);
    l.warte(1_200);
    let p = desktop::shell::menue_eintrag_mitte_in("", "browser").expect("Browser im Menü");
    l.tipp(p);
    l.warte(20_000);
    // am Board darf der Start mangels Speicher abgelehnt werden (Meldung)
    l.pruef(true);
    l.foto();
    // aufräumen (`t:0:0:9`): am Board kann die Lage abweichen
    let alle: Vec<u32> = kern::liste().iter().filter(|p| !p.name.starts_with('@') || p.name == "@meldung").map(|p| p.pid).collect();
    l.schritte.push(Schritt::Aufraeumen);
    l.board_ms += 1_000;
    for pid in alle {
        kern::beende(pid);
    }
    bis(|| programme().is_empty(), "nach dem Aufräumen leer");
    l.warte(3_000);
    l.pruef(false);
}

fn hektik_szenario(l: &mut Lauf) {
    let n = 2 * l.z.zwischen(5, 12) as usize;
    for _ in 0..n {
        l.tipp(START);
        let ms = l.z.zwischen(150, 450);
        l.warte(ms);
    }
    l.warte(2_000);
    bis(|| !menue_offen(), "Menü zu");
    l.pruef(false);
    l.foto();
}

fn szenario(l: &mut Lauf, name: &str) {
    match name {
        "programme" => programme_szenario(l),
        "browser" => browser_szenario(l),
        "tastatur" => tastatur_szenario(l),
        "musik" => musik_szenario(l),
        "appstore" => appstore_szenario(l),
        "doom" | "quake" => spiel_szenario(l, name),
        "dateien" => dateien_szenario(l),
        "wlan" => wlan_szenario(l),
        "speicher" => speicher_szenario(l),
        "hektik" => hektik_szenario(l),
        _ => unreachable!(),
    }
}

/// Autopilot für das Board und das Ende (ms) samt Nachlauf.
fn board_autopilot(schritte: &[Schritt]) -> (String, u64) {
    let mut ev = Vec::new();
    let mut t = BEGINN_MS;
    for s in schritte {
        match s {
            Schritt::Tipp(x, y) => {
                ev.push(format!("{t}:{x}:{y}:1"));
                ev.push(format!("{}:{x}:{y}:0", t + 120));
                t += 300;
            }
            Schritt::Taste(x, y) => {
                ev.push(format!("{t}:{x}:{y}:1"));
                ev.push(format!("{}:{x}:{y}:0", t + 60));
                t += 200;
            }
            Schritt::Ziehen(x0, y0, x1, y1, n) => {
                let k = (*n).max(1) as i32;
                for i in 0..=*n {
                    let (x, y) = (x0 + (x1 - x0) * i as i32 / k, y0 + (y1 - y0) * i as i32 / k);
                    ev.push(format!("{}:{x}:{y}:1", t + i * 60));
                }
                ev.push(format!("{}:{x1}:{y1}:0", t + (n + 1) * 60));
                t += (n + 1) * 60 + 300;
            }
            Schritt::Halten(x, y, ms) => {
                ev.push(format!("{t}:{x}:{y}:1"));
                ev.push(format!("{}:{x}:{y}:0", t + ms));
                t += ms + 300;
            }
            Schritt::Warte(ms) => t += ms,
            Schritt::Aufraeumen => {
                ev.push(format!("{t}:0:0:9"));
                t += 1_000;
            }
            Schritt::Befehl(b) => {
                assert!(!b.contains(','), "Befehl mit Komma: {b}");
                ev.push(format!("{t}:!{b}"));
            }
        }
    }
    ev.push(format!("{t}:0:0:9"));
    (ev.join(","), t + NACHLAUF_MS)
}

#[test]
fn extremtest() {
    let seed: u64 = std::env::var("EXTREM_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(20_261_206);
    let minuten: u64 = std::env::var("EXTREM_MINUTEN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    // /sys und /rd/1 wie am Board (/daten) mit logo.png; /sd0/1 mit dem
    // Testordner, wie ihn die Firmware des Extremtests anlegt
    let wurzel = std::env::temp_dir().join(format!("esp32os_extrem_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let intern = wurzel.join("intern");
    let sd = wurzel.join("sd");
    let test = sd.join("ESP32-OS/Extremtest");
    std::fs::create_dir_all(&intern).unwrap();
    std::fs::create_dir_all(&test).unwrap();
    std::fs::create_dir_all(sd.join("ESP32-OS/Papierkorb")).unwrap();
    std::fs::copy(tests.join("../../kolibri/daten/logo.png"), intern.join("logo.png")).unwrap();
    for (von, nach) in TESTDATEIEN {
        std::fs::copy(tests.join(von), test.join(nach)).unwrap();
    }
    // wie am Gerät ohne eigene Wahl; Lagen und Abläufe gelten für diesen Stil
    kern::thema::vorgabe_setzen(kern::thema::OLDSCHOOL);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::datei::einhaengen("/sys", &intern);
    kern::datei::einhaengen("/rd/1", &intern);
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let anwendungen = desktop::anwendungen();
    desktop::shell::anwendungen_setzen(&anwendungen);
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // die Ersteinrichtung erscheint nur am PC (am Board ist sie erledigt)
    for p in kern::liste().iter().filter(|p| p.name == "ersteinrichtung") {
        kern::beende(p.pid);
    }
    bis(|| programme().is_empty(), "am Anfang leer");
    let _ = kern::neue_abstuerze();
    let mut l = Lauf {
        g: Gesten::default(),
        t: 5000,
        schritte: Vec::new(),
        z: Zufall(seed | 1),
        pruef: Vec::new(),
        muster: Vec::new(),
        listen: Vec::new(),
        szenario: 0,
        foto: 0,
        board_ms: 0,
    };
    // jedes Szenario zweimal (gemischt), danach zufällig bis zur Dauer;
    // ohne EXTREM_MINUTEN (alle_tests) jedes einmal
    let runden = if minuten == 0 { 1 } else { 2 };
    let mut folge: Vec<&str> = (0..runden).flat_map(|_| SZENARIEN.iter().copied()).collect();
    for i in (1..folge.len()).rev() {
        let j = l.z.n(i + 1);
        folge.swap(i, j);
    }
    let mut erledigt = Vec::new();
    let mut i = 0;
    while i < folge.len() || l.board_ms < minuten * 60_000 {
        let name = if i < folge.len() { folge[i] } else { SZENARIEN[l.z.n(SZENARIEN.len())] };
        i += 1;
        l.szenario += 1;
        l.aufraeumen();
        let n = l.szenario;
        l.befehl(&format!("log szenario {n} {name}"));
        let vorher = l.board_ms;
        szenario(&mut l, name);
        keine_abstuerze(name);
        erledigt.push(format!("{n} {name} {} s", (l.board_ms - vorher) / 1000));
        eprintln!("Szenario {n} {name}: {} s, bisher {} min", (l.board_ms - vorher) / 1000, l.board_ms / 60_000);
    }
    let (ap, ende) = board_autopilot(&l.schritte);
    eprintln!("Extremtest Seed {seed}: {} Szenarien, {} min am Board, {} Ereignisse, {} Prüfpunkte", l.szenario, ende / 60_000, ap.split(',').count(), l.pruef.len());
    if std::env::var_os("EXTREM_AUTOPILOT_NEU").is_some() {
        // Ziel: `werkzeuge/board/`, oder `EXTREM_AUSGABE` (z. B. ein kürzerer
        // Ablauf für einen zweiten Lauf, ohne den laufenden zu überschreiben)
        let dir = std::env::var_os("EXTREM_AUSGABE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../werkzeuge/board"));
        std::fs::write(dir.join("extrem_autopilot.txt"), &ap).unwrap();
        std::fs::write(dir.join("extrem_ende_ms.txt"), format!("{ende}\n")).unwrap();
        let mut e = format!("# Extremtest Seed {seed}, {} Szenarien, Ende nach {ende} ms\n", l.szenario);
        for s in &erledigt {
            let _ = writeln!(e, "szenario {s}");
        }
        for (n, p, t, frei) in &l.pruef {
            let _ = writeln!(e, "pruef {n}|{}|{}|{}", p.join(","), u8::from(*t), u8::from(*frei));
        }
        for (n, m) in &l.muster {
            let _ = writeln!(e, "log {n}|{m}");
        }
        for (n, pfad, namen) in &l.listen {
            let _ = writeln!(e, "liste {n}|{pfad}|{}", namen.join(","));
        }
        std::fs::write(dir.join("extrem_erwartung.txt"), e).unwrap();
    }
}

/// Dateien des Testordners (Quelle unter `desktop/tests`, Name auf der SD).
/// Die Firmware des Extremtests legt dieselben an (`build.rs`).
const TESTDATEIEN: [(&str, &str); 4] = [
    ("pdf/quickstart.pdf", "quickstart.pdf"),
    ("bilder/foto.jpg", "foto.jpg"),
    ("daten/Testmelodie.mid", "Testmelodie.mid"),
    ("daten/cc0_daring_heart.ogg", "daring_heart.ogg"),
];
