//! P6-Nachweis (PC): Bildschirmfoto per langem Druck auf die Uhr der
//! Taskleiste und über das Startmenü – PNG im Ordner Screenshots der
//! SD-Karte, gelesen und mit dem Bildschirm verglichen. Z35: ein kurzer
//! Tipp auf die Uhr öffnet den Kalender (offen: nach vorne, kein zweiter).
//! Derselbe Ablauf läuft auch in den Massstäben der Boards (H4): Das Foto hat
//! dann alle Punkte des Displays.

use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn halten(&mut self, x: i32, y: i32, ms: u64) {
        let mut d = 0;
        while d <= ms {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            d += 50;
            std::thread::sleep(Duration::from_millis(5));
        }
        self.t += ms + 50;
        self.g.schritt(self.t, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(220));
    }
    fn tippen(&mut self, x: i32, y: i32) {
        self.halten(x, y, 80);
    }
}

/// Massstab in Vierteln, in dem der Ablauf laufen soll (sonst 4 = 1).
const MASSSTAB: &str = "FOTO_MASSSTAB";

fn foto(name: &str) {
    if !kern::mass::display().eins() {
        return;
    }
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
}

fn dateien(o: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(o).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn pruefen(datei: &Path) {
    // die Datei entsteht in Stücken: bis zum Ende (IEND) warten
    let mut d = Vec::new();
    bis(
        || {
            d = std::fs::read(datei).unwrap();
            d.ends_with(b"IEND\xAE\x42\x60\x82")
        },
        "ganze Datei",
    );
    let (_, v) = kolibri::dekoder::dekodieren(&d).expect("PNG lesbar");
    let g = |l: i32| kern::mass::punkte(l) as usize;
    assert_eq!((v[0].w as usize, v[0].h as usize), (g(640), g(360)));
    // Desktop rechts (unter dem Hinweis) und die Taskleiste links sind im Bild wie am Schirm.
    // Bis zu 2 s lang vergleichen: läuft gerade ein Neuzeichnen (z. B. die
    // Meldung erscheint, Startknopf hell), stimmt ein einzelnes Foto nicht
    // (einmal rot im Gesamtlauf 14.12.)
    let punkte = [(g(600), g(150)), (g(20), g(340))];
    let t = Instant::now();
    loop {
        let (w, _, px) = sys::foto();
        let abweichend: Vec<_> = punkte.iter().filter(|&&(x, y)| v[0].px[y * w + x] & 0xFF_FFFF != px[y * w + x] & 0xFF_FFFF).collect();
        if abweichend.is_empty() {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(2), "Pixel {abweichend:?} weichen ab");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// In den Massstäben der Boards, je in einem eigenen Prozess.
#[test]
fn bildschirmfoto_in_geraetepunkten() {
    for m in ["5", "8"] {
        let aus = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "bildschirmfoto_per_uhr_und_menue", "--nocapture"]).env(MASSSTAB, m).output().unwrap();
        let text = String::from_utf8_lossy(&aus.stdout) + String::from_utf8_lossy(&aus.stderr);
        assert!(aus.status.success() && text.contains("1 passed"), "Massstab {m}/4: {text}");
    }
}

#[test]
fn bildschirmfoto_per_uhr_und_menue() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_p6_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(match std::env::var(MASSSTAB).as_deref() {
        Ok("5") => kern::mass::Mass::FUENF_VIERTEL,
        Ok("8") => kern::mass::Mass::ZWEI,
        _ => kern::mass::Mass::EINS,
    });
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    for p in ["@icon", "@taskbar"] {
        kern::starte_name(p).unwrap();
    }
    std::thread::sleep(Duration::from_millis(800));
    let ordner = wurzel.join("Screenshots");
    let mut f = Finger { g: Gesten::default(), t: 1000 };

    // langer Druck auf die Uhr (rechts in der Taskleiste)
    f.halten(640 - 30, 360 - 24, 700);
    bis(|| dateien(&ordner).len() == 1, "Bildschirmfoto über die Uhr");
    pruefen(&dateien(&ordner)[0]);
    // Z107: der Hinweis nennt den Ordner und öffnet das Bild beim Antippen
    let hinweis = || kern::liste().iter().any(|p| p.name == "@notify" && !p.endet);
    // (das Programm trägt sich erst nach dem Start in den Verlauf ein)
    bis(|| hinweis() && !desktop::notify::verlauf().is_empty(), "Hinweis");
    let m = desktop::notify::verlauf().into_iter().next().unwrap();
    assert_eq!((m.titel.as_str(), m.text.as_str()), ("Screenshot saved", "SD card / Screenshots"));
    assert!(m.ziel.starts_with("/sd0/1/Screenshots/") && m.ziel.ends_with(".png"), "{}", m.ziel);
    let n = std::fs::metadata(&dateien(&ordner)[0]).unwrap().len();
    // mit dem weichen Hintergrundbild rund 190 KB
    let eins = kern::mass::display().eins();
    assert!(n < if eins { 260_000 } else { 800_000 }, "PNG klein: {n} Bytes");
    bis(|| desktop::ui::knopf_holen("@notify", 2).is_some(), "Hinweis antippbar");
    std::thread::sleep(Duration::from_millis(400));
    foto("z107_hinweis");
    f.tippen(500, 36);
    let betrachter = || kern::liste().iter().any(|p| p.name == "bildbetrachter" && !p.endet);
    bis(|| betrachter() && !hinweis(), "Bild offen, Hinweis weg");
    std::thread::sleep(Duration::from_millis(800));
    foto("z107_geoeffnet");
    for p in kern::liste().iter().filter(|p| p.name == "bildbetrachter") {
        kern::beende(p.pid);
    }
    bis(|| !betrachter(), "Betrachter zu");
    assert_eq!(desktop::notify::UNGELESEN.load(std::sync::atomic::Ordering::Relaxed), 0, "eigene Handlung");
    // dann über das Startmenü
    f.tippen(40, 360 - 20);
    bis(|| sys::fenster_liste().iter().any(|w| w.titel == "ESP32-OS"), "Startmenü");
    // Ordner „System“ im Startmenü, darin der Eintrag
    let (x, y) = desktop::shell::menue_eintrag_mitte("@system").unwrap();
    f.tippen(x, y);
    std::thread::sleep(Duration::from_millis(600));
    let (x, y) = desktop::shell::menue_eintrag_mitte_in("system", "@screenshot").unwrap();
    f.tippen(x, y);
    bis(|| dateien(&ordner).len() == 2, "Bildschirmfoto über das Menü");
    let zweites = dateien(&ordner)[1].clone();
    pruefen(&zweites);
    // Das Menü ist auf dem Foto nicht mehr zu sehen (vor der Aufnahme geschlossen)
    let d = std::fs::read(&zweites).unwrap();
    let (_, v) = kolibri::dekoder::dekodieren(&d).unwrap();
    let (x, y) = (kern::mass::punkte(100) as usize, kern::mass::punkte(160) as usize);
    assert!(v[0].px[y * v[0].w as usize + x] & 0xFF_FFFF != 0xF4F4F4, "Menü nicht im Bild");
    let ziel = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet/p6_screenshot.png");
    if eins {
        std::fs::copy(&zweites, ziel).unwrap();
    }

    // Z35: kurzer Tipp auf die Uhr → Kalender
    let kalender = || sys::fenster_liste().into_iter().filter(|w| w.titel == "Calendar" || w.titel == "Kalender").collect::<Vec<_>>();
    f.tippen(640 - 30, 360 - 24);
    bis(|| kalender().len() == 1, "Kalender über die Uhr");
    assert_eq!(dateien(&ordner).len(), 2, "kurzer Tipp macht kein Bildschirmfoto");
    // minimiert, dann wieder Tipp auf die Uhr: derselbe Kalender kommt nach vorne
    sys::minimieren(0, kalender()[0].slot as u32);
    bis(|| kalender().first().is_some_and(|w| w.minimiert), "Kalender minimiert");
    // Z37: Sprache gewechselt – das Fenster heisst noch „Calendar“, wird
    // aber am Programm erkannt (kein zweiter Kalender)
    kern::sprache::setzen(kern::sprache::Sprache::Deutsch);
    f.tippen(640 - 30, 360 - 24);
    bis(|| kalender().first().is_some_and(|w| !w.minimiert && w.aktiv), "Kalender wieder vorne");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(kalender().len(), 1, "kein zweiter Kalender");
}
