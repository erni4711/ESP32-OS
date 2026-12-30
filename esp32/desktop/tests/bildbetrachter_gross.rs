//! Bildbetrachter mit grossen Fotos (PC): 12-MP-JPEG wie aus einer
//! Handykamera (4032×3024, EXIF „90° drehen“) und ein 7,2-MP-PNG werden
//! nicht abgelehnt, sondern beim Dekodieren verkleinert; der Titel nennt
//! die Masse der Datei. K356: ebenso grosse BMP und GIF.

use desktop::bildbetrachter::stand;
use desktop::gesten::Gesten;
use kern::{KernAlloc, sys};
use kolibri::dekoder::Rgba;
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
        assert!(t.elapsed() < Duration::from_secs(30), "Zeitüberschreitung: {was}; zeigt: {}", stand());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn foto(name: &str) -> Vec<u32> {
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join(format!("{name}.png")), &spatz::image::encode_png(w, h, &px));
    px
}

/// Vier Farbfelder als GIF: jeder Code einzeln (8 Bit), Löschcode alle 100
/// Punkte.
fn gif(w: u32, h: u32) -> Vec<u8> {
    let mut d = b"GIF89a".to_vec();
    d.extend([w as u8, (w >> 8) as u8, h as u8, (h >> 8) as u8, 0xF6, 0, 0]);
    for f in [[250u8, 20, 20], [20, 250, 20], [20, 20, 250], [250, 250, 250]].into_iter().chain([[0; 3]; 124]) {
        d.extend(f);
    }
    d.extend([0x2C, 0, 0, 0, 0, w as u8, (w >> 8) as u8, h as u8, (h >> 8) as u8, 0, 7]);
    let mut codes = Vec::new();
    for i in 0..w * h {
        if i % 100 == 0 {
            codes.push(0x80);
        }
        codes.push((u32::from(i % w >= w / 2) + 2 * u32::from(i / w >= h / 2)) as u8);
    }
    codes.push(0x81);
    for s in codes.chunks(255) {
        d.push(s.len() as u8);
        d.extend(s);
    }
    d.extend([0, 0x3B]);
    d
}

/// GIF89a mit `n` Bildern: Auf orangem Grund wandert ein blaues Quadrat (120
/// Punkte) von links oben nach rechts unten; jedes Bild bringt nur das
/// Quadrat und nimmt es danach wieder weg. LZW ohne Verdichten (alle 100
/// Punkte beginnt die Tabelle neu).
fn animation(w: u32, h: u32, n: u32) -> Vec<u8> {
    let mut d = b"GIF89a".to_vec();
    d.extend([w as u8, (w >> 8) as u8, h as u8, (h >> 8) as u8, 0xF6, 0, 0]);
    (0..128u32).for_each(|i| d.extend(if i == 1 { [20, 20, 250] } else { [220, 130, 20] }));
    for i in 0..n {
        let (x, y, bw, bh) = if i == 0 { (0, 0, w, h) } else { ((i - 1) * WEITER, (i - 1) * 12, 120, 120) };
        d.extend([0x21, 0xF9, 4, if i == 0 { 4 } else { 12 }, 3, 0, 0, 0, 0x2C]);
        [x, y, bw, bh].iter().for_each(|v| d.extend((*v as u16).to_le_bytes()));
        d.extend([0, 7]);
        let mut codes = Vec::new();
        for k in 0..bw * bh {
            if k % 100 == 0 {
                codes.push(0x80);
            }
            codes.push(u8::from(i > 0));
        }
        codes.push(0x81);
        for s in codes.chunks(255) {
            d.push(s.len() as u8);
            d.extend(s);
        }
        d.push(0);
    }
    d.push(0x3B);
    d
}

/// So weit rückt das Quadrat je Bild nach rechts.
const WEITER: u32 = 17;

/// Dieselben Farbfelder als BMP mit 24 Bit, unterste Zeile zuerst.
fn bmp(w: u32, h: u32) -> Vec<u8> {
    let mut d = b"BM".to_vec();
    for v in [0u32, 0, 54, 40, w, h, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
        d.extend(v.to_le_bytes());
    }
    for y in (0..h).rev() {
        let a = d.len();
        for x in 0..w {
            d.extend(match (x >= w / 2, y >= h / 2) {
                (false, false) => [20u8, 20, 250],
                (true, false) => [20, 250, 20],
                (false, true) => [250, 20, 20],
                _ => [250; 3],
            });
        }
        d.resize(a + (3 * w as usize).next_multiple_of(4), 0);
    }
    d
}

#[test]
fn grosse_fotos_verkleinert() {
    let ordner = std::env::temp_dir().join(format!("esp32os_bv_gross_{}", std::process::id()));
    std::fs::create_dir_all(&ordner).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/gross/foto_12mp.jpg"), ordner.join("a_foto_12mp.jpg")).unwrap();
    // 3000×2400 PNG (7,2 MP, 29 MB roh): Verlauf mit hellem Rechteck
    let (w, h) = (3000u32, 2400u32);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let innen = (1000..2000).contains(&x) && (800..1600).contains(&y);
            px.push(if innen { 0xFFF0_F0F0 } else { 0xFF00_0000 | (x * 255 / w) << 16 | (y * 255 / h) << 8 | 0x40 });
        }
    }
    std::fs::write(ordner.join("b_gross.png"), kolibri::kodierer::png(&Rgba { w, h, px, delay: 0 })).unwrap();
    std::fs::write(ordner.join("c_gross.gif"), gif(3000, 2400)).unwrap();
    std::fs::write(ordner.join("d_gross.bmp"), bmp(4001, 3000)).unwrap();
    // 40 Bilder zu 1,9 MB: Zusammen passen sie nirgends hinein
    std::fs::write(ordner.join("e_lang.gif"), animation(800, 600, 40)).unwrap();

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sd0/1", &ordner);
    kern::starte_name("@taskbar").unwrap();
    assert!(kern::datei::starten("/sys/bildbetrachter", "/sd0/1/a_foto_12mp.jpg") > 0);
    // hochkant (EXIF 6), Masse der Datei im Titel
    bis(|| zeigt("1/5 3024x4032 a_foto_12mp.jpg"), "12-MP-JPEG");
    let bild = foto("p2_gross_jpeg");
    // Bildfläche zeigt das Foto (rot gefülltes Rechteck oben rechts nach dem
    // Drehen), keine Fehlermeldung
    let rot = bild.iter().filter(|&&c| c >> 16 & 255 > 180 && c >> 8 & 255 < 80 && c & 255 < 80).count();
    assert!(rot > 300, "rote Fläche sichtbar ({rot} Punkte); zeigt {}", stand());

    // Wischen → PNG
    let mut g = Gesten::default();
    let mut t = 1000u64;
    let mut wischen = || {
        for i in 0..=10 {
            g.schritt(t, [Some((400 - i * 24, 180)), None]);
            t += 25;
            std::thread::sleep(Duration::from_millis(8));
        }
        g.schritt(t + 30, [None, None]);
        g.schritt(t + 130, [None, None]);
        t += 2000;
    };
    wischen();
    bis(|| zeigt("2/5 3000x2400 b_gross.png"), "7,2-MP-PNG");
    let bild = foto("p2_gross_png");
    let hell = bild.iter().filter(|&&c| c >> 16 & 255 > 220 && c >> 8 & 255 > 220 && c & 255 > 220).count();
    assert!(hell > 2000, "helle Fläche sichtbar ({hell} Punkte)");
    // K356: GIF und BMP, vorher „Bild zu gross für den freien Speicher“
    for was in ["3/5 3000x2400 c_gross.gif", "4/5 4001x3000 d_gross.bmp"] {
        wischen();
        bis(|| zeigt(was), was);
        std::thread::sleep(Duration::from_millis(300));
        let (_, _, bild) = sys::foto();
        for f in [0xFA1414u32, 0x14FA14, 0x1414FA, 0xFAFAFA] {
            let nah = |c: u32, s: u32| (c >> s & 255).abs_diff(f >> s & 255) < 12;
            let n = bild.iter().filter(|&&c| nah(c, 16) && nah(c, 8) && nah(c, 0)).count();
            assert!(n > 5000, "{was}: Farbe {f:06X} nur {n} Punkte");
        }
    }
    // K358: Eine lange Animation läuft bis zum letzten Bild und wieder von
    // vorn, nicht nur, was in den Speicher passt
    wischen();
    bis(|| zeigt("5/5 800x600 e_lang.gif"), "Animation");
    // (Lage des Quadrats auf dem Schirm; es steht immer ganz da und nur
    // einmal, obwohl jedes Mal nur sein Umfeld neu kommt)
    let quadrat = || {
        let (w, _, px) = sys::foto();
        let blau = |c: u32| c & 0xFF > 225 && c >> 8 & 0xFF < 45 && c >> 16 & 0xFF < 45;
        let punkte: Vec<(u32, u32)> = (0..).zip(&px).filter(|(_, c)| blau(**c)).map(|(i, _)| (i % w as u32, i / w as u32)).collect();
        let (x0, x1) = (punkte.iter().map(|p| p.0).min()?, punkte.iter().map(|p| p.0).max()? + 1);
        let (y0, y1) = (punkte[0].1, punkte.last()?.1 + 1);
        let voll = ((x1 - x0) * (y1 - y0)) as usize;
        assert!(punkte.len() * 100 > voll * 90 && (x1 - x0).abs_diff(y1 - y0) < 6, "Quadrat {x0},{y0}..{x1},{y1}, davon {} Punkte blau", punkte.len());
        Some((x0, x1 - x0))
    };
    let (mut links, mut rechts, mut runden, mut zuletzt, mut lagen) = (u32::MAX, 0, 0, 0, 0);
    bis(
        || {
            // (im ersten Bild fehlt es)
            let Some((x, breite)) = quadrat() else { return false };
            (links, rechts) = (links.min(x), rechts.max(x));
            runden += u32::from(x < zuletzt);
            lagen += u32::from(x != zuletzt);
            zuletzt = x;
            runden >= 2 && (rechts - links) * 120 / breite + 25 > 38 * WEITER
        },
        "Animation bis zum letzten Bild und wieder von vorn",
    );
    println!("Animation: {lagen} Lagen, Weg {}", rechts - links);
    std::fs::remove_dir_all(&ordner).ok();
}
