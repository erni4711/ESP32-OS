//! Die Levels gepackt ins Abbild (Z136): Kommentare weg, dann DEFLATE –
//! 81 KB Text werden etwa 17 KB. Format wie `packen::eingebaut`: 4 Byte
//! Grösse, dahinter die Daten; entpackt wird beim Laden des Kapitels.
use std::path::Path;

/// In Spielreihenfolge (Namen dazu in src/level.rs).
const DATEIEN: [&str; 8] = [
    "level1.txt",
    "level2_herd.txt",
    "level3_kuehlschrank.txt",
    "level4_kuehlschranktuer.txt",
    "level5_gefrierfach.txt",
    "level6_eishoehle.txt",
    "level7_kuehlschrankdach.txt",
    "level8_buffet.txt",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=levels");
    let aus = std::env::var("OUT_DIR").expect("OUT_DIR");
    let mut t = format!("static GEPACKT: [&[u8]; {}] = [\n", DATEIEN.len());
    for (i, n) in DATEIEN.iter().enumerate() {
        let quelle = Path::new("levels").join(n);
        let text = std::fs::read_to_string(&quelle).unwrap_or_else(|e| panic!("{}: {e}", quelle.display()));
        // wie `level::parse`: ab # ist Kommentar, leere Zeilen zählen nicht
        let kurz: String = text.lines().map(|z| z.split('#').next().unwrap_or("").trim()).filter(|z| !z.is_empty()).flat_map(|z| [z, "\n"]).collect();
        let mut z = (kurz.len() as u32).to_le_bytes().to_vec();
        z.extend(miniz_oxide::deflate::compress_to_vec(kurz.as_bytes(), 10));
        std::fs::write(Path::new(&aus).join(format!("level{i}.z")), z).expect("level.z");
        t.push_str(&format!("    include_bytes!(concat!(env!(\"OUT_DIR\"), \"/level{i}.z\")),\n"));
    }
    t.push_str("];\n");
    std::fs::write(Path::new(&aus).join("levels.rs"), t).expect("levels.rs");
}
