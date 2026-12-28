//! Z1-Nachweis (PC): PDF-Betrachter per Touch – Testdateien aus MuPDF
//! (Querverweis-Strom, Objektströme, Flate, JPEG, PNG mit Maske, gedrehte
//! Seite) und matplotlib (eingebettete TrueType-Schrift). Wischen hoch rollt,
//! seitwärts blättert, Knöpfe „<“ „>“ „+“ „−“, Zwei-Finger-Zoom; kaputte Datei
//! zeigt eine Meldung statt abzustürzen.

use desktop::bildbetrachter::SPALTE;
use desktop::gesten::Gesten;
use desktop::pdfbetrachter::{K_GROSS, K_KLEIN, K_SEITE, K_WEITER, K_ZURUECK, stand};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Zeigt der Betrachter das? Teile von „1/3 100% bericht.pdf“; der Name
/// steht auch im Titel des Fensters.
fn zeigt(was: &str) -> bool {
    let stand = stand();
    was.split(' ').all(|w| stand.split(' ').any(|s| s == w) && (!w.contains('.') || !titel(w).is_empty()))
}

fn titel(name: &str) -> String {
    sys::fenster_liste()
        .into_iter()
        .find(|f| f.titel.starts_with(name))
        .map(|f| f.titel)
        .unwrap_or_default()
}

fn bis(mut f: impl FnMut() -> bool, was: &str, name: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zeigt: {}, Titel: {}", stand(), titel(name));
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn foto(name: &str) -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(300));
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
        std::thread::sleep(Duration::from_millis(400));
    }
    fn wischen(&mut self, x: i32, y: i32, dx: i32, dy: i32) {
        self.schritt(0, [Some((x, y)), None]);
        for i in 1..=10 {
            self.schritt(25, [Some((x + dx * i / 10, y + dy * i / 10)), None]);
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
        let (x, y) = desktop::ui::knopf_holen("pdfbetrachter", id).expect("Knopf");
        self.tippen(x, y);
    }
    fn zoom(&mut self, x: i32, y: i32, a: i32, b: i32) {
        for i in 0..=10 {
            let d = (a + (b - a) * i / 10) / 2;
            self.schritt(30, [Some((x - d, y)), Some((x + d, y))]);
        }
        self.los();
    }
}

/// Anteil der Bildpunkte im Rechteck, die `passt` erfüllen.
fn anteil(px: &[u32], (x0, y0, x1, y1): (usize, usize, usize, usize), passt: impl Fn(u32, u32, u32) -> bool) -> f32 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = px[y * 640 + x];
            if passt(p >> 16 & 255, p >> 8 & 255, p & 255) {
                n += 1;
            }
        }
    }
    n as f32 / ((x1 - x0) * (y1 - y0)) as f32
}

/// PDF-Datei aus ihren Objekten (das erste ist der Katalog).
fn pdf_aus(objekte: &[Vec<u8>]) -> Vec<u8> {
    let mut d = b"%PDF-1.4\n".to_vec();
    let mut orte = Vec::new();
    for (i, o) in objekte.iter().enumerate() {
        orte.push(d.len());
        d.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        d.extend_from_slice(o);
        d.extend_from_slice(b"\nendobj\n");
    }
    let (x, n) = (d.len(), objekte.len() + 1);
    d.extend_from_slice(format!("xref\n0 {n}\n0000000000 65535 f \n").as_bytes());
    for o in &orte {
        d.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    d.extend_from_slice(format!("trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
    d
}

#[test]
fn pdf_per_touch() {
    let pdf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdf");
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &pdf);
    kern::starte_name("@taskbar").unwrap();
    assert_eq!(desktop::dateimanager::programm_fuer("Bericht.PDF"), Some("pdfbetrachter"));

    // Seite 1 in Seitenbreite (595 pt über die Breite des Bereichs):
    // Überschrift, rote Fläche
    assert!(kern::datei::starten("/sys/pdfbetrachter", "/sd0/1/bericht.pdf") > 0);
    bis(|| zeigt("1/3 100% bericht.pdf"), "Seite 1", "bericht");
    let px = foto("z1_pdf_seite1");
    let breit = (640 - 10 - SPALTE) as usize;
    let s = breit as f32 / 595.0;
    let bx = |x: f32| (5.0 + x * s) as usize;
    let by = |y: f32| (48.0 + y * s) as usize;
    assert!(anteil(&px, (bx(70.0), by(230.0), bx(250.0), by(262.0)), |r, g, b| r > 200 && g < 60 && b < 60) > 0.95, "rote Fläche");
    // Überschrift (dunkelblau, 28 pt) und Absatz (schwarz) sind gezeichnet
    assert!(anteil(&px, (bx(60.0), by(66.0), bx(330.0), by(92.0)), |r, g, b| b > r + 40 && r < 120 && g < 140) > 0.08, "Überschrift");
    assert!(anteil(&px, (bx(60.0), by(112.0), bx(530.0), by(160.0)), |r, g, b| r < 90 && g < 90 && b < 90) > 0.015, "Absatz");

    // Wischen nach oben rollt die Seite (Kreis, Linie, Bilder kommen)
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    let (mx, my) = (280, 200);
    f.wischen(mx, my + 80, 0, -160);
    std::thread::sleep(Duration::from_millis(300));
    let gerollt = foto("z1_pdf_gerollt");
    assert!(zeigt("1/3 100% bericht.pdf"), "Rollen bleibt auf Seite 1: {}", stand());
    assert_ne!(gerollt, px, "Ausschnitt hat sich bewegt");
    f.wischen(mx, my + 80, 0, -160);
    f.wischen(mx, my + 80, 0, -160);
    std::thread::sleep(Duration::from_millis(300));
    let unten = foto("z1_pdf_bilder");
    // JPEG-Farbfelder (rot, grün, blau oben links im Foto) irgendwo sichtbar
    assert!(anteil(&unten, (5, 48, 300, 330), |r, g, b| r > 180 && g < 80 && b < 80) > 0.002, "JPEG rot");
    assert!(anteil(&unten, (5, 48, 300, 330), |r, g, b| b > 180 && r < 80 && g < 100) > 0.002, "JPEG blau");

    // Seitwärts wischen = nächste Seite (Tabelle)
    f.wischen(mx + 120, my, -240, 0);
    bis(|| zeigt("2/3 100% bericht.pdf"), "Seite 2 per Wischen", "bericht");
    foto("z1_pdf_seite2");

    // Knopf „>“ = Seite 3 (quer: gedreht, Seitenbreite = 842 pt)
    f.knopf(K_WEITER);
    bis(|| zeigt("3/3 100% bericht.pdf"), "Seite 3 per Knopf", "bericht");
    let quer = foto("z1_pdf_quer");
    // gelbe Fläche der quer gedrehten Seite
    assert!(anteil(&quer, (5, 48, 5 + breit, 307), |r, g, b| r > 230 && g > 190 && b < 90) > 0.10, "gelbe Fläche quer");

    // Knöpfe „+“ / „−“ ändern den Massstab, Zwei-Finger-Zoom auch
    f.knopf(K_GROSS);
    bis(|| zeigt("3/3 125% bericht.pdf"), "Zoom +", "bericht");
    f.knopf(K_KLEIN);
    bis(|| zeigt("3/3 100% bericht.pdf"), "Zoom −", "bericht");
    f.zoom(mx, my, 80, 240);
    bis(|| !zeigt("100%"), "Zwei-Finger-Zoom", "bericht");
    foto("z1_pdf_gezoomt");

    // Knopf „<“ zurück auf Seite 2
    f.knopf(K_ZURUECK);
    bis(|| zeigt("2/3"), "Knopf zurück", "bericht");
    // zweimal tippen: wieder die ganze Breite, dann heran
    f.doppelt(mx, my);
    bis(|| zeigt("2/3 100%"), "zweimal getippt: ganze Breite", "bericht");
    f.doppelt(mx, my);
    // (doppelt so gross, wenn der Speicher reicht)
    bis(|| zeigt("2/3") && !zeigt("100%"), "zweimal getippt: heran", "bericht");
    f.doppelt(mx, my);
    bis(|| zeigt("2/3 100%"), "und zurück", "bericht");

    // matplotlib-Diagramm: Balken in den Farben aus der Datei
    assert!(kern::datei::starten("/sys/pdfbetrachter", "/sd0/1/diagramm.pdf") > 0);
    bis(|| zeigt("1/1 100% diagramm.pdf"), "Diagramm", "diagramm");
    let d = foto("z1_pdf_diagramm");
    let ganz = (5, 48, 5 + breit, 307);
    assert!(anteil(&d, ganz, |r, g, b| r > 190 && g < 80 && b < 80) > 0.003, "roter Balken");
    assert!(anteil(&d, ganz, |r, g, b| r < 90 && g > 140 && b < 90) > 0.003, "grüner Balken");

    // Kaputte Datei: Meldung im Fenster, kein Absturz
    assert!(kern::datei::starten("/sys/pdfbetrachter", "/sd0/1/kaputt.pdf") > 0);
    bis(|| titel("kaputt").ends_with("kaputt.pdf"), "kaputte Datei", "kaputt");
    std::thread::sleep(Duration::from_millis(300));
    assert!(sys::fenster_liste().iter().any(|f| f.titel.contains("kaputt.pdf")), "Fenster bleibt offen");
    foto("z1_pdf_kaputt");

    // Datei über 4 MB (Y4): blockweise gelesen, Seite 1 wie oben
    let tmp = std::env::temp_dir().join(format!("esp32os_z1_test_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    // inkrementelles Update: 4 MB Kommentar, Querverweis mit /Prev
    let bericht = std::fs::read(pdf.join("bericht.pdf")).unwrap();
    let s = bericht.windows(9).rposition(|w| w == b"startxref").unwrap() + 9;
    let alt = String::from_utf8_lossy(&bericht[s..]).split_whitespace().next().unwrap().to_string();
    let mut gross = bericht.clone();
    for _ in 0..(4 << 20) / 64 {
        gross.extend_from_slice(b"%...............................................................
");
    }
    let x = gross.len();
    gross.extend_from_slice(format!("xref
0 1
0000000000 65535 f 
trailer
<< /Size 63 /Root 1 0 R /Prev {alt} >>
startxref
{x}
%%EOF
").as_bytes());
    std::fs::write(tmp.join("gross.pdf"), &gross).unwrap();
    kern::datei::einhaengen("/rd/1", &tmp);
    assert!(kern::datei::starten("/sys/pdfbetrachter", "/rd/1/gross.pdf") > 0);
    bis(|| zeigt("1/3 100% gross.pdf"), "Datei über 4 MB", "gross");
    let g = foto("z1_pdf_gross");
    assert!(anteil(&g, (bx(70.0), by(230.0), bx(250.0), by(262.0)), |r, g, b| r > 200 && g < 60 && b < 60) > 0.95, "rote Fläche (gross)");

    // Z20: Seite mit mehr Operatoren, als gezeichnet werden – der Titel sagt
    // „incomplete“, der gezeichnete Teil (rote Fläche) ist zu sehen
    // (ein Formular mit 1000 Operatoren, 2100-mal gezeichnet: über 2 Mio.)
    let mut inhalt = b"1 0 0 rg 0 0 595 842 re f\n".to_vec();
    inhalt.extend_from_slice(&b"/F Do\n".repeat(2100));
    let form = b"n\n".repeat(1000);
    let objekte = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 595 842] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> >> >>".to_vec(),
        [format!("<< /Length {} >>\nstream\n", inhalt.len()).as_bytes(), &inhalt[..], b"\nendstream"].concat(),
        [format!("<< /Type /XObject /Subtype /Form /BBox [0 0 595 842] /Length {} >>\nstream\n", form.len()).as_bytes(), &form[..], b"\nendstream"].concat(),
    ];
    std::fs::write(tmp.join("bombe.pdf"), pdf_aus(&objekte)).unwrap();
    assert!(kern::datei::starten("/sys/pdfbetrachter", "/rd/1/bombe.pdf") > 0);
    bis(|| zeigt("1/1 100% incomplete bombe.pdf") && titel("bombe").contains("incomplete"), "gekürzte Seite", "bombe");
    let gek = foto("z20_pdf_gekuerzt");
    assert!(anteil(&gek, (5, 48, 5 + breit, 307), |r, g, b| r > 200 && g < 60 && b < 60) > 0.9, "der gezeichnete Teil ist zu sehen");

    // Z20: „+“ bis an die Speichergrenze (sie hängt am freien Speicher, liegt
    // hier unter 300 %); ein weiteres „+“ zeichnet die Seite nicht noch einmal
    for _ in 0..6 {
        f.knopf(K_GROSS);
        std::thread::sleep(Duration::from_millis(800));
    }
    let grenze = stand();
    assert!(grenze.contains(" incomplete ") && !grenze.contains("300%"), "Zoom an der Speichergrenze: {grenze}");
    let gezeichnet = desktop::pdfbetrachter::GEZEICHNET.load(std::sync::atomic::Ordering::Relaxed);
    f.knopf(K_GROSS);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(stand(), grenze, "Zoom bleibt an der Grenze");
    assert_eq!(desktop::pdfbetrachter::GEZEICHNET.load(std::sync::atomic::Ordering::Relaxed), gezeichnet, "an der Grenze wird nicht neu gezeichnet");
    // „−“ geht weiter (per Touch) und zeichnet neu
    f.knopf(K_KLEIN);
    bis(|| stand() != grenze && zeigt("incomplete bombe.pdf"), "Zoom − von der Grenze", "bombe");
    assert!(desktop::pdfbetrachter::GEZEICHNET.load(std::sync::atomic::Ordering::Relaxed) > gezeichnet);

    // Querformat, auch als gedrehtes Hochformat: Bei 100 % ist die Seite so
    // breit wie das Fenster, der linke (rot) und der rechte Rand (blau) sind da
    for (name, kasten, drehen) in [("quer", "842 595", ""), ("gedreht", "595 842", "/Rotate 90")] {
        // (gedreht liegt links, was unten ist)
        let inhalt = if drehen.is_empty() { "1 0 0 rg 0 0 40 595 re f 0 0 1 rg 802 0 40 595 re f" } else { "1 0 0 rg 0 0 595 40 re f 0 0 1 rg 0 802 595 40 re f" };
        let datei = pdf_aus(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 {kasten}] >>").into_bytes(),
            format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R {drehen} >>").into_bytes(),
            format!("<< /Length {} >>\nstream\n{inhalt}\nendstream", inhalt.len()).into_bytes(),
        ]);
        std::fs::write(tmp.join(format!("{name}.pdf")), datei).unwrap();
        assert!(kern::datei::starten("/sys/pdfbetrachter", &format!("/rd/1/{name}.pdf")) > 0);
        bis(|| zeigt(&format!("1/1 100% {name}.pdf")), "Querformat", name);
        let px = foto(&format!("pdf_{name}"));
        assert!(anteil(&px, (12, 60, 28, 280), |r, g, b| r > 200 && g < 60 && b < 60) > 0.95, "{name}: linker Rand");
        assert!(anteil(&px, (breit - 20, 60, breit - 4, 280), |r, g, b| b > 200 && r < 60 && g < 60) > 0.95, "{name}: rechter Rand");
    }

    // Tipp auf die Seitenzahl: Seite wählen; beim nächsten Öffnen geht es
    // dort weiter
    let alle_zu = || {
        kern::liste().iter().filter(|p| p.name == "pdfbetrachter").for_each(|p| {
            kern::beende(p.pid);
        });
        bis(|| kern::liste().iter().all(|p| p.name != "pdfbetrachter" || p.endet), "alle zu", "");
        std::thread::sleep(Duration::from_millis(300));
    };
    alle_zu();
    std::fs::create_dir_all(tmp.join("settings")).unwrap();
    kern::datei::einhaengen("/sys", &tmp);
    let oeffnen = |name: &str| assert!(kern::datei::starten("/sys/pdfbetrachter", &format!("/sd0/1/{name}")) > 0);
    oeffnen("bericht.pdf");
    bis(|| zeigt("1/3 100% bericht.pdf"), "vorn", "bericht");
    foto("pdf_seitenzahl");
    f.knopf(K_SEITE);
    let dialog = || sys::fenster_liste().iter().any(|w| w.titel == "Page (1–3) or text to find");
    bis(dialog, "Dialog", "");
    std::thread::sleep(Duration::from_millis(300));
    // (die jetzige Seite ist markiert: Tippen ersetzt sie; „9“ gibt es nicht)
    let tippen = |s: &str| s.bytes().for_each(|c| sys::eingabe::taste(u32::from(c) << 8));
    tippen("9");
    foto("pdf_seite_waehlen");
    tippen("\r");
    bis(|| zeigt("3/3 100% bericht.pdf"), "letzte Seite", "bericht");
    f.knopf(K_ZURUECK);
    bis(|| zeigt("2/3"), "Seite 2", "bericht");
    // K282: Text statt einer Zahl: suchen, gelb zeigen, weitersuchen
    let suchen = |f: &mut Finger, s: &str| {
        f.knopf(K_SEITE);
        bis(dialog, "Dialog", "");
        std::thread::sleep(Duration::from_millis(300));
        tippen(s);
        tippen("\r");
        // der Finger auf der Seite stört die Suche nicht
        f.tippen(200, 200);
    };
    suchen(&mut f, "VON mupdf");
    bis(|| zeigt("1/3 100% bericht.pdf"), "Fund auf Seite 1", "bericht");
    std::thread::sleep(Duration::from_millis(600));
    foto("pdf_suche");
    suchen(&mut f, "gibtesnicht");
    bis(|| sys::fenster_liste().iter().any(|w| w.titel.starts_with("@notify: Not found")), "nicht gefunden", "");
    assert!(zeigt("1/3 100% bericht.pdf"), "bleibt auf der Seite: {}", stand());
    f.knopf(K_WEITER);
    bis(|| zeigt("2/3"), "Seite 2", "bericht");
    let merke = || std::fs::read_to_string(tmp.join("settings/pdfseiten.txt")).unwrap_or_default();
    assert_eq!(merke(), "", "noch wird geblättert");
    // (Kreuz oben rechts)
    f.tippen(608, 24);
    bis(|| merke().starts_with("1 ") && merke().ends_with("/sd0/1/bericht.pdf\n"), "gemerkt", "");
    std::thread::sleep(Duration::from_millis(300));
    oeffnen("diagramm.pdf");
    bis(|| zeigt("1/1 100% diagramm.pdf"), "eine andere beginnt vorn", "diagramm");
    alle_zu();
    oeffnen("bericht.pdf");
    bis(|| zeigt("2/3 100% bericht.pdf"), "dort weiter", "bericht");
    // Strom weg mitten im Ersetzen: Die Liste liegt noch in „…~“
    alle_zu();
    let liste = tmp.join("settings/pdfseiten.txt");
    std::fs::rename(&liste, tmp.join("settings/pdfseiten.txt~")).unwrap();
    oeffnen("bericht.pdf");
    bis(|| zeigt("2/3 100% bericht.pdf"), "nach dem Stromausfall dort weiter", "bericht");
    assert!(liste.exists() && !tmp.join("settings/pdfseiten.txt~").exists());
    // wieder vorn: Die Zeile verschwindet
    f.knopf(K_ZURUECK);
    bis(|| zeigt("1/3"), "Seite 1", "bericht");
    f.tippen(608, 24);
    bis(|| merke().is_empty(), "nichts mehr zu merken", "");
    std::fs::remove_dir_all(&tmp).ok();
}
