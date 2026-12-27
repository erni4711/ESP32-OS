//! P2-Nachweis (PC): Bildbetrachter per Touch – je Format ein Foto (BMP,
//! JPEG, PNG mit Transparenz, animiertes GIF), Wischen = nächstes Bild,
//! Zwei-Finger-Zoom, vergrössert verschiebt Wischen den Ausschnitt, Knöpfe.
//! Progressives JPEG (B0b): Software-Dekoder zeigt es wie das Baseline-Bild.

use desktop::bildbetrachter::{K_DIAS, K_FIT, K_WEITER, diashow_laeuft, stand};
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn titel() -> String {
    sys::fenster_liste().into_iter().find(|f| f.titel.contains('.')).map(|f| f.titel).unwrap_or_default()
}

/// Zeigt der Betrachter das? Teile von „3/5 640x480 54% foto.jpg“; der Name
/// steht auch im Fenstertitel.
fn zeigt(was: &str) -> bool {
    let stand = stand();
    was.split(' ').all(|w| stand.split(' ').any(|s| s == w) && (!w.contains('.') || titel().contains(w)))
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; zeigt: {}", stand());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(250));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    px
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn schritt(&mut self, dt: u64, f: [Option<(i32, i32)>; 2]) {
        self.t += dt;
        self.g.schritt(self.t, f);
        std::thread::sleep(Duration::from_millis(8));
    }
    fn los(&mut self) {
        self.schritt(30, [None, None]);
        std::thread::sleep(Duration::from_millis(60));
        self.schritt(100, [None, None]);
        self.t += 600;
        std::thread::sleep(Duration::from_millis(250));
    }
    /// Wischen waagrecht um `dx` (links negativ).
    fn wischen(&mut self, x: i32, y: i32, dx: i32) {
        self.schritt(0, [Some((x, y)), None]);
        for i in 1..=10 {
            self.schritt(25, [Some((x + dx * i / 10, y)), None]);
        }
        self.los();
    }
    fn tippen(&mut self, x: i32, y: i32) {
        self.schritt(0, [Some((x, y)), None]);
        self.schritt(80, [Some((x, y)), None]);
        self.los();
    }
    /// Zweimal kurz nacheinander.
    fn doppelt(&mut self, x: i32, y: i32) {
        for _ in 0..2 {
            self.schritt(100, [Some((x, y)), None]);
            self.schritt(60, [Some((x, y)), None]);
            self.schritt(30, [None, None]);
            std::thread::sleep(Duration::from_millis(40));
        }
        self.los();
    }
    fn knopf(&mut self, id: u32) {
        let (x, y) = desktop::ui::knopf_holen("bildbetrachter", id).expect("Knopf");
        self.tippen(x, y);
    }
    /// Zwei Finger um (x, y) von Abstand `a` auf `b`.
    fn zoom(&mut self, x: i32, y: i32, a: i32, b: i32) {
        for i in 0..=10 {
            let d = (a + (b - a) * i / 10) / 2;
            self.schritt(30, [Some((x - d, y)), Some((x + d, y))]);
        }
        self.los();
    }
}

#[test]
fn bildbetrachter_per_touch() {
    let bilder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder");
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &bilder);
    kern::starte_name("@taskbar").unwrap();
    // Ordner: animation.gif, farben.bmp, foto.jpg, progressiv.jpg, transparent.png
    assert!(kern::datei::starten("/sys/bildbetrachter", "/sd0/1/farben.bmp") > 0);
    bis(|| zeigt("2/5 128x96 farben.bmp"), "BMP");
    foto("p2_bmp");
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let (mx, my) = (280, 180);

    // Wischen nach links = nächstes Bild
    f.wischen(mx + 120, my, -240);
    bis(|| zeigt("3/5 640x480 foto.jpg"), "JPEG nach Wischen");
    let px = foto("p2_jpeg");
    // Farbfelder oben links (rot, grün, blau) richtig herum
    let (aw, ah) = (640 - 10 - desktop::bildbetrachter::SPALTE, 360 - desktop::shell::LEISTE_H - 48 - 5);
    let s = (aw as f32 / 640.0).min(ah as f32 / 480.0);
    let ox = 5.0 + (aw as f32 - 640.0 * s) / 2.0;
    let feld = |i: usize| {
        let (x, y) = ((ox + (16.0 + i as f32 * 56.0 + 24.0) * s) as usize, (48.0 + 40.0 * s) as usize);
        px[y * 640 + x]
    };
    let (r, g, b) = (feld(0), feld(1), feld(2));
    assert!(r >> 16 & 255 > 180 && r & 255 < 80, "rot {r:06x}");
    assert!(g >> 8 & 255 > 150 && g >> 16 & 255 < 80, "grün {g:06x}");
    assert!(b & 255 > 180 && b >> 16 & 255 < 80, "blau {b:06x}");

    // Zoomen (zwei Finger auseinander), dann verschiebt Wischen nur den Ausschnitt
    f.zoom(mx, my, 80, 260);
    bis(|| !zeigt(&format!("{}%", (s * 100.0).round())), "gezoomt");
    let gezoomt = stand();
    foto("p2_zoom");
    f.wischen(mx + 100, my, -200);
    std::thread::sleep(Duration::from_millis(200));
    assert!(zeigt("foto.jpg"), "beim Zoomen kein Bildwechsel: {}", stand());
    assert_eq!(stand(), gezoomt, "Massstab bleibt beim Verschieben");
    foto("p2_zoom_verschoben");
    // Knopf „Fit“ → wieder ganzes Bild
    f.knopf(K_FIT);
    bis(|| zeigt(&format!("{}%", (s * 100.0).round())), "Fit");

    // Zweimal tippen: heran an die Stelle (das rote Feld oben links wird
    // grösser), nochmals: wieder ganz
    f.doppelt(ox as i32 + (40.0 * s) as i32, 48 + (40.0 * s) as i32);
    bis(|| zeigt(&format!("{}%", (s * 250.0).round())), "zweimal getippt: heran");
    let px = foto("p2_doppelt");
    let rot = px[(48 + (40.0 * s) as usize) * 640 + 5 + (100.0 * s) as usize];
    assert!(rot >> 16 & 255 > 180 && rot & 255 < 80, "die Ecke mit dem roten Feld: {rot:06x}");
    f.doppelt(mx, my);
    bis(|| zeigt(&format!("{}%", (s * 100.0).round())), "zweimal getippt: ganz");

    // Progressives JPEG (B0b): Software-Dekoder zeigt es (gleiches Motiv
    // wie foto.jpg); Farbfeld rot oben links wie beim Baseline-Bild
    f.wischen(mx + 120, my, -240);
    bis(|| zeigt("4/5 640x480 progressiv.jpg"), "progressiv");
    foto("p2_progressiv_pc");

    // PNG mit Transparenz (Schachbrett darunter)
    f.wischen(mx + 120, my, -240);
    bis(|| zeigt("5/5 240x180 transparent.png"), "PNG");
    foto("p2_png");
    // Z17: kleines Bild (Fit vergrössert) – „1:1“ zeigt die echte Grösse,
    // Wischen blättert dann weiter (nichts zu verschieben), „Fit“ zurück
    f.knopf(K_FIT);
    bis(|| zeigt("100%"), "1:1 beim kleinen Bild");
    f.wischen(mx + 120, my, -240);
    bis(|| zeigt("1/5 animation.gif"), "Wischen blättert bei 1:1");
    f.wischen(mx - 120, my, 240);
    bis(|| zeigt("5/5 transparent.png"), "wieder PNG");

    // weiter → von vorn: animiertes GIF, Einzelbilder wechseln
    f.wischen(mx + 120, my, -240);
    bis(|| zeigt("1/5 120x90 animation.gif"), "GIF");
    let a = foto("p2_gif");
    std::thread::sleep(Duration::from_millis(500));
    let b = foto("p2_gif_2");
    assert_ne!(a, b, "GIF animiert");

    // Wischen nach rechts = voriges Bild (zurück zum PNG), Knopf „>“ = weiter
    f.wischen(mx - 120, my, 240);
    bis(|| zeigt("transparent.png"), "zurück");
    f.knopf(K_WEITER);
    bis(|| zeigt("animation.gif"), "Knopf weiter");

    // Z40: „Dias“ – nach 5 s von selbst das nächste Bild, dann das
    // übernächste; „Stopp“ – danach bleibt das Bild stehen
    let start = Instant::now();
    f.knopf(K_DIAS);
    bis(|| zeigt("2/5 farben.bmp"), "Diashow: nächstes Bild");
    // solange sie vorn läuft, bleibt der Bildschirm an
    assert!(diashow_laeuft());
    let dauer = start.elapsed();
    assert!(dauer >= Duration::from_millis(4500), "erst nach 5 s: {dauer:?}");
    foto("p2_diashow");
    bis(|| zeigt("3/5 foto.jpg"), "Diashow: übernächstes Bild");
    f.knopf(K_DIAS);
    let jetzt = stand();
    std::thread::sleep(Duration::from_millis(6000));
    assert_eq!(stand(), jetzt, "nach „Stopp“ kein Wechsel mehr");
    assert!(!diashow_laeuft(), "angehalten: Der Bildschirm darf ausgehen");
    // im Hintergrund auch
    f.knopf(K_DIAS);
    bis(diashow_laeuft, "läuft wieder");
    let pid = kern::liste().iter().find(|p| p.name == "bildbetrachter" && !p.endet).unwrap().pid;
    sys::minimieren(1, pid);
    bis(|| !diashow_laeuft(), "verkleinert");
}
