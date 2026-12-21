//! Symbole einzeln vorbereiten (O1): Der Streifen `daten/icons32.png`
//! (131 Symbole 32×32) wird beim Bauen zerlegt – je Symbol die Bildpunkte
//! (ARGB, little-endian) als rohes Deflate (miniz_oxide, beste Stufe). Am
//! Board entpackt der Desktop so nur die Symbole, die er zeigt (vorher: den
//! ganzen Streifen dekodieren, mit Skalieren 455 ms beim Start).
//! Vorskalierte 48×48-Fassungen bräuchten ~280 KB Flash (Verläufe packen
//! schlecht) – skaliert wird darum weiter zur Laufzeit (gemerkt).

use std::io::Write;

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
    let hati = std::env::var_os("CARGO_FEATURE_EXPERIMENTAL_HATI_EAPPS").is_some();
    let n = streifen_n + usize::from(hati);
    let aus = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let mut blob = Vec::new();
    let mut tabelle = format!(
        "/// Erzeugt von desktop/build.rs: {n} Symbole.\npub const SYMBOLE_ANZAHL: usize = {n};\n\
         /// (Anfang, Länge) im Blob je Symbol 32×32.\npub static SYMBOLE_32: [(usize, usize); SYMBOLE_ANZAHL] = ["
    );
    for i in 0..streifen_n {
        let roh: Vec<u8> = streifen.px[i * 1024..(i + 1) * 1024].iter().flat_map(|p| p.to_le_bytes()).collect();
        let d = miniz_oxide::deflate::compress_to_vec(&roh, 10);
        tabelle.push_str(&format!("({}, {}), ", blob.len(), d.len()));
        blob.extend_from_slice(&d);
    }
    if hati {
        assert_eq!(streifen_n, 131, "HATi icon index must follow the original strip");
        let path = "daten/hati-icon.png";
        println!("cargo:rerun-if-changed={path}");
        let png = std::fs::read(path).expect("HATi icon");
        let icon = kolibri::dekoder::dekodieren(&png).expect("HATi icon PNG").1.pop().expect("HATi image");
        assert_eq!((icon.w, icon.h), (32, 32), "HATi icon dimensions");
        let raw: Vec<u8> = icon.px.iter().flat_map(|p| p.to_le_bytes()).collect();
        let compressed = miniz_oxide::deflate::compress_to_vec(&raw, 10);
        tabelle.push_str(&format!("({}, {}), ", blob.len(), compressed.len()));
        blob.extend_from_slice(&compressed);
    }
    tabelle.push_str("];\n/// Alle Symbole (rohes Deflate).\npub static SYMBOLE_BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/symbole.bin\"));\n");
    std::fs::write(aus.join("symbole.bin"), &blob).expect("symbole.bin");
    std::fs::File::create(aus.join("symbole.rs")).and_then(|mut f| f.write_all(tabelle.as_bytes())).expect("symbole.rs");
}
