//! PDF-Betrachter mit Bildern, für die der Speicher nicht reicht (ein Scan
//! vom Handy, eine Seite mit einem grossen Graubild): Das Programm bleibt
//! offen und zeigt eine graue Fläche; was passt, zeigt es als Bild.

use desktop::pdfbetrachter::stand;
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Eine Seite A4 mit einem Bild (`kopf`: seine Angaben) über alles.
fn seite_mit_bild(kopf: &str, daten: &[u8]) -> Vec<u8> {
    let inhalt = "q 595 0 0 842 0 0 cm /B Do Q";
    let strom = |kopf: &str, d: &[u8]| [format!("<< {kopf} /Length {} >>\nstream\n", d.len()).as_bytes(), d, b"\nendstream"].concat();
    let objekte = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 595 842] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /XObject << /B 5 0 R >> >> >>".to_vec(),
        strom("", inhalt.as_bytes()),
        strom(&format!("/Type /XObject /Subtype /Image {kopf}"), daten),
    ];
    let mut d = b"%PDF-1.4\n".to_vec();
    let mut orte = Vec::new();
    for (i, o) in objekte.iter().enumerate() {
        orte.push(d.len());
        d.extend([format!("{} 0 obj\n", i + 1).as_bytes(), o, b"\nendobj\n"].concat());
    }
    let x = d.len();
    d.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    orte.iter().for_each(|o| d.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes()));
    d.extend_from_slice(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
    d
}

#[test]
fn grosse_bilder_beenden_das_programm_nicht() {
    let tmp = std::env::temp_dir().join("esp32os_pdf_speicher");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/rd/1", &tmp);
    kern::starte_name("@taskbar").unwrap();
    // zeigt die Datei: Farbe mitten in der Seite, None = Programm zu Ende
    let zeigen = |name: &str, daten: Vec<u8>| -> Option<u32> {
        let mb = daten.len() as f32 / 1e6;
        std::fs::write(tmp.join(name), daten).unwrap();
        let pid = kern::datei::starten("/sys/pdfbetrachter", &format!("/rd/1/{name}")) as u32;
        let t = Instant::now();
        while !stand().ends_with(name) && kern::ende_von(pid).is_none() {
            assert!(t.elapsed() < Duration::from_secs(20), "{name}: {}", stand());
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(500));
        let ende = kern::ende_von(pid);
        let farbe = sys::foto().2[180 * 640 + 200] & 0xFF_FFFF;
        println!("{name} ({mb:.1} MB): {} {farbe:06X} {ende:?}", stand());
        kern::zwangsbeenden(pid, 2000);
        ende.is_none().then_some(farbe)
    };
    let mut fehler = Vec::new();
    const FLAECHE: u32 = 0xE4_E4E4;

    // Scan vom Handy: ein JPEG von 3,6 MB, ganz im Speicher gehalten
    let scan = seite_mit_bild("/Filter /DCTDecode /ColorSpace /DeviceRGB /BitsPerComponent 8 /Width 2480 /Height 3508", &vec![0x55; 3_600_000]);
    let f = zeigen("scan.pdf", scan);
    if !f.is_some_and(|f| nah(f, FLAECHE)) {
        fehler.push(format!("Scan: {f:06X?}"));
    }

    // Graubild (0x40), gut gepackt: Neben dem entpackten Bild muss noch das
    // fertige Platz haben
    for h in (600..=1500).step_by(100) {
        let zeile: Vec<u8> = [0x81, 0x40].repeat(9).into_iter().chain([0xD1, 0x40]).collect();
        let bild = [zeile.repeat(h), vec![128]].concat();
        let f = zeigen(&format!("grau{h}.pdf"), seite_mit_bild(&format!("/Filter /RunLengthDecode /ColorSpace /DeviceGray /BitsPerComponent 8 /Width 1200 /Height {h}"), &bild));
        // was klein genug ist, erscheint weiterhin als Bild
        if !f.is_some_and(|f| nah(f, 0x40_4040) || h > 800 && nah(f, FLAECHE)) {
            fehler.push(format!("Graubild 1200 x {h}: {f:06X?}"));
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(fehler.is_empty(), "{fehler:#?}");
}

fn nah(a: u32, b: u32) -> bool {
    [16, 8, 0].iter().all(|s| (a >> s & 255).abs_diff(b >> s & 255) < 10)
}
