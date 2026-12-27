//! Symbole einzeln vorbereiten (O1): Der Streifen `daten/icons32.png`
//! (134 Symbole 32×32) wird beim Bauen zerlegt – je Symbol, das ein Programm
//! zeigt, seine Farben und je Bildpunkt deren Nummer als rohes Deflate
//! (miniz_oxide, beste Stufe; so 24 statt 55 KB Flash). Am
//! Board entpackt der Desktop so nur die Symbole, die er zeigt (vorher: den
//! ganzen Streifen dekodieren, mit Skalieren 455 ms beim Start).
//! Vorskalierte 48×48-Fassungen bräuchten ~280 KB Flash (Verläufe packen
//! schlecht) – skaliert wird darum weiter zur Laufzeit (gemerkt).

use std::io::Write;

/// Diese Symbole zeigt ein Programm; die übrigen kommen nicht in die Firmware.
/// (Fragt am PC jemand nach einem anderen, meldet es sich sofort.)
const GEBRAUCHT: &[usize] = &[
    0, 1, 2, 4, 5, 6, 7, 9, 12, 13, 14, 25, 27, 31, 32, 33, 35, 37, 38, 43, 45, 46, 49, 50, 51, 52, 53, 54, 56, 57, 58, 59, 64, 65, 68, 69, 70, 71, 73, 76, 81, 82, 88, 95, 97, 98, 101, 104,
    107, 108, 110, 113, 116, 118, 119, 120, 121, 125, 128, 130, 131, 132, 133,
];

fn main() {
    // D2: Ogg-Vorbis-Dekoder (stb_vorbis v1.25, unverändert) – am PC hier,
    // am Board baut ihn ESP-IDF (firmware/komponenten/stb_vorbis). NDEBUG:
    // eine kaputte Datei darf kein assert/abort auslösen.
    println!("cargo:rerun-if-changed=c/stb_vorbis.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("espidf") {
        cc::Build::new()
            .file("c/stb_vorbis.c")
            .define("STB_VORBIS_NO_STDIO", None)
            .define("STB_VORBIS_NO_PULLDATA_API", None)
            .define("NDEBUG", None)
            .warnings(false)
            .opt_level(2)
            .compile("stb_vorbis");
    }
    let quelle = std::path::Path::new("daten/icons32.png");
    println!("cargo:rerun-if-changed={}", quelle.display());
    let png = std::fs::read(quelle).expect("daten/icons32.png");
    let streifen = kolibri::dekoder::dekodieren(&png).expect("icons32.png dekodieren").1.pop().expect("Bild");
    assert_eq!(streifen.w, 32, "Symbolstreifen 32 Bildpunkte breit");
    let streifen_n = (streifen.h / 32) as usize;
    let n = streifen_n;
    let aus = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let mut blob = Vec::new();
    let mut tabelle = format!(
        "/// Erzeugt von desktop/build.rs: {n} Symbole.\npub const SYMBOLE_ANZAHL: usize = {n};\n\
         /// (Anfang, Länge) im Blob je Symbol 32×32.\npub static SYMBOLE_32: [(usize, usize); SYMBOLE_ANZAHL] = ["
    );
    for i in 0..n {
        let d = if GEBRAUCHT.contains(&i) { packen(&streifen.px[i * 1024..(i + 1) * 1024]) } else { Vec::new() };
        tabelle.push_str(&format!("({}, {}), ", blob.len(), d.len()));
        blob.extend_from_slice(&d);
    }
    tabelle.push_str("];\n/// Alle Symbole (rohes Deflate).\npub static SYMBOLE_BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/symbole.bin\"));\n");
    std::fs::write(aus.join("symbole.bin"), &blob).expect("symbole.bin");
    std::fs::File::create(aus.join("symbole.rs")).and_then(|mut f| f.write_all(tabelle.as_bytes())).expect("symbole.rs");
}

/// Zahl der Farben, die Farben (alle Blau-, dann Grün-, Rot-, Deckungswerte),
/// die Nummern der Punkte. Sind es zu viele Farben: 0, dann die Punkte.
fn packen(px: &[u32]) -> Vec<u8> {
    let mut farben = px.to_vec();
    farben.sort_unstable();
    farben.dedup();
    let Ok(n) = u8::try_from(farben.len()) else {
        let roh: Vec<u8> = core::iter::once(0).chain(px.iter().flat_map(|p| p.to_le_bytes())).collect();
        return miniz_oxide::deflate::compress_to_vec(&roh, 10);
    };
    let mut roh = vec![n];
    for k in 0..4 {
        roh.extend(farben.iter().map(|f| f.to_le_bytes()[k]));
    }
    roh.extend(px.iter().map(|p| farben.binary_search(p).expect("Farbe") as u8));
    miniz_oxide::deflate::compress_to_vec(&roh, 10)
}
