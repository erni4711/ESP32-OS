//! Malen: Eine Zeichnung, die noch niemand gespeichert hat, übersteht einen
//! Stromausfall (hier: Das Programm endet ohne jede Vorwarnung). Beim nächsten
//! Öffnen steht sie wieder da; ist sie gespeichert, bleibt kein Entwurf.

use desktop::gesten::Gesten;
use desktop::malen::{FX, FY, K_NEU, LX, LY, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn ms(n: u64) {
    std::thread::sleep(Duration::from_millis(n));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(12), "Zeitüberschreitung: {was}; Malen: {:?}", zuletzt());
        ms(10);
    }
}

/// Arbeitsbereich des Fensters (Rand 5, Kopf 48), darin die Leinwand.
const X: i32 = FX + 5 + LX;
const Y: i32 = FY + 48 + LY;

struct Probe {
    g: Gesten,
    t: u64,
}

impl Probe {
    /// Malen öffnen.
    fn auf(&mut self) -> u32 {
        let pid = kern::starte_name("malen").unwrap();
        bis(|| sys::fenster_liste().iter().any(|f| f.aktiv && f.pid == pid), "Malen offen");
        ms(800);
        pid
    }
    fn strich(&mut self, y: i32) {
        for i in 0..=15 {
            self.g.schritt(self.t, [Some((X + 100 + i * 20, Y + y)), None]);
            self.t += 16;
            ms(16);
        }
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        ms(200);
        assert!(schwarz(y), "Strich bei {y}");
    }
    fn tippen(&mut self, (x, y): (i32, i32)) {
        for d in [0, 50] {
            self.g.schritt(self.t + d, [Some((x, y)), None]);
            ms(5);
        }
        self.t += 130;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        ms(300);
    }
}

/// Steht der Strich bei `y` auf der Leinwand?
fn schwarz(y: i32) -> bool {
    let (w, _, px) = sys::foto();
    px[((Y + y) * w as i32 + X + 250) as usize] & 0xFF_FFFF == 0
}

fn weg(pid: u32) {
    kern::zwangsbeenden(pid, 2000);
    bis(|| !kern::liste().iter().any(|p| p.pid == pid), "Malen weg");
}

fn schliessen(pid: u32) {
    let slot = sys::fenster_liste().iter().find(|f| f.pid == pid).unwrap().slot;
    kern::fenster::knopf_druecken_in(slot, 1);
    bis(|| !kern::liste().iter().any(|p| p.pid == pid), "Malen zu");
}

#[test]
fn zeichnung_uebersteht_stromausfall() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_malen_entwurf_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    ms(2500);
    let bilder = || std::fs::read_dir(wurzel.join("Zeichnungen")).map_or(0, |r| r.count());
    let entwurf = Path::new(&wurzel).join("settings/malen.partie");
    let mut p = Probe { g: Gesten::default(), t: 1000 };

    let pid = p.auf();
    p.strich(60);
    ms(3500);
    weg(pid);
    assert_eq!(bilder(), 0);
    let pid = p.auf();
    assert!(schwarz(60), "die Zeichnung ist wieder da");

    // ein zweites Fenster fängt leer an und lässt den Entwurf in Ruhe
    let zwei = p.auf();
    assert!(!schwarz(60), "zweites Fenster leer");
    schliessen(zwei);
    assert!(entwurf.exists());
    ms(500);

    // weitermalen, schliessen: gespeichert, kein Entwurf mehr
    p.strich(120);
    schliessen(pid);
    assert_eq!(bilder(), 1);
    assert!(!entwurf.exists(), "Entwurf bleibt nicht liegen");
    let pid = p.auf();
    assert!(!schwarz(60) && !schwarz(120), "neu und leer");

    // „Neu“ verwirft auch den Entwurf
    p.strich(60);
    ms(3500);
    assert!(entwurf.exists());
    p.tippen(desktop::ui::knopf_mitte("malen", K_NEU).unwrap());
    ms(3500);
    assert!(!entwurf.exists());
    weg(pid);

    // beschädigter Entwurf: einfach leer
    std::fs::write(&entwurf, [0x78; 5000]).unwrap();
    let pid = p.auf();
    assert!(!schwarz(60));
    schliessen(pid);
}
