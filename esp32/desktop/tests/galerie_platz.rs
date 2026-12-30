//! Waveshare 30.12.: „Bilder“ hielt immer Platz für 48 Vorschaubilder, seit der
//! vollen Auflösung 5,5 MB, auch für vier Bilder. Daneben endete jedes weitere
//! Programm mit „Speicher voll“ (3 von 3). Jetzt richtet er sich nach der Zahl
//! der Bilder, und liegt ein anderes Programm vorn, bleiben nur die sichtbaren.
use desktop::galerie::K_BILD;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(30), "Zeitüberschreitung: {was}; belegt {} KB", belegt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// So viel benutzt „Bilder“ gerade (KB).
fn belegt() -> usize {
    kern::liste().iter().find(|p| p.name == "bildbetrachter").map_or(0, |p| p.heap_belegt / 1024)
}

fn farbe(i: u32) -> u32 {
    let k = |n: u32| 40 + (i * n % 5) * 45;
    k(1) << 16 | k(2) << 8 | k(3)
}

/// Zeigt die Kachel von Bild `i` seine Vorschau?
fn zu_sehen(i: u32) -> bool {
    let Some((x, y)) = desktop::ui::knopf_holen("bildbetrachter", K_BILD + i) else { return false };
    let (w, _, px) = sys::foto();
    let da = px[2 * y as usize * w + 2 * x as usize] & 0xFF_FFFF;
    (0..3).all(|k| (da >> (8 * k) & 255).abs_diff(farbe(i) >> (8 * k) & 255) < 24)
}

fn bilder(ordner: &Path, von: u32, bis: u32) {
    for i in von..bis {
        // gleiches Datum: nach Namen, das letzte zuerst
        let png = spatz::image::encode_png(320, 200, &vec![0xFF00_0000 | farbe(i); 320 * 200]);
        std::fs::write(ordner.join(format!("bild{:02}.png", 99 - i)), png).unwrap();
    }
}

fn oeffnen() -> u32 {
    let pid = kern::datei::starten("/sys/bildbetrachter", "") as u32;
    assert!(pid > 0);
    bis(|| (0..4).all(zu_sehen), "Vorschaubilder");
    pid
}

fn beenden(pid: u32) {
    kern::beende(pid);
    bis(|| !kern::liste().iter().any(|p| p.pid == pid), "beendet");
}

#[test]
fn platz_nach_bedarf() {
    let sd = std::env::temp_dir().join(format!("esp32os_galerie_platz_{}", std::process::id()));
    let fotos = sd.join("Fotos");
    std::fs::create_dir_all(&fotos).unwrap();
    bilder(&fotos, 0, 4);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &sd);
    kern::starte_name("@taskbar").unwrap();

    // vier Bilder: vier Plätze
    let b = oeffnen();
    std::thread::sleep(Duration::from_millis(300));
    println!("4 Bilder: {} KB", belegt());
    assert!(belegt() < 1200, "{} KB für vier Bilder", belegt());
    // eines kommt dazu
    bilder(&fotos, 4, 5);
    kern::datei::loeschen("/sd0/1/Fotos/gibtesnicht.png");
    kern::datei::erstellen("/sd0/1/Fotos/bild00.png", &std::fs::read(fotos.join("bild95.png")).unwrap());
    bis(|| zu_sehen(4), "das fünfte");
    beenden(b);

    // sechzig: so viele wie bisher, solange sie vorn liegt
    bilder(&fotos, 4, 60);
    let b = oeffnen();
    bis(|| belegt() > 48 * 112, "Platz für 48");
    let viel = belegt();
    // Ein anderes Programm vorn: nur, was zu sehen ist
    let uhr = kern::starte_name("uhr").unwrap();
    bis(|| belegt() < 16 * 112 + 700, "gibt den Platz her");
    println!("60 Bilder: vorn {viel} KB, dahinter {} KB", belegt());
    // … und nichts lädt im Kreis
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) {
        assert!(belegt() < 16 * 112 + 1500, "{} KB", belegt());
        std::thread::sleep(Duration::from_millis(20));
    }
    beenden(uhr);
    bis(|| belegt() > 48 * 112, "wieder vorn, wieder alles da");
    assert!((0..8).all(zu_sehen), "die sichtbaren blieben");
    beenden(b);
    assert!(kern::neue_abstuerze().is_empty());
    let _ = std::fs::remove_dir_all(&sd);
}
