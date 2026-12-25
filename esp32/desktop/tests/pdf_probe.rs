//! Werkzeug (kein Teil der Testsuite): eine Seite einer PDF-Datei am PC
//! zeichnen und als PNG ablegen, z. B. zum Prüfen eingebetteter Schriften.
//!
//! `PDF_DATEI=pfad.pdf PDF_SEITE=1 PDF_SKALA=1.5 cargo test --release
//! --test pdf_probe -- --ignored --nocapture` → `target/pdf_probe.png`

#[test]
#[ignore]
fn pdf_probe() {
    let datei = std::env::var("PDF_DATEI").expect("PDF_DATEI=Pfad");
    let seite: usize = std::env::var("PDF_SEITE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let skala: f64 = std::env::var("PDF_SKALA").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let d = std::fs::read(&datei).expect("Datei");
    let p = desktop::pdf::Pdf::oeffnen(d).expect("PDF");
    let t = std::time::Instant::now();
    let (l, texte) = desktop::pdf::seite_zeichnen(&p, seite.saturating_sub(1), skala, &desktop::pdf::systemschrift).expect("Seite");
    println!("Seite {seite}/{}: {}x{} in {:?}, {} Textstücke", p.seiten.len(), l.w, l.h, t.elapsed(), texte.len());
    let ziel = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/pdf_probe.png");
    std::fs::write(&ziel, spatz::image::encode_png(l.w, l.h, &l.px)).expect("PNG");
    println!("Bild: {}", ziel.display());
}
