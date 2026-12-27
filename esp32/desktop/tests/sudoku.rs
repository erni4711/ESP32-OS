//! Sudoku per Touch (PC): ein leeres Feld (im Bildschirmfoto gesucht)
//! antippen, Ziffer aus dem Zahlenblock, Löschen, Hinweis, eine Vorgabe
//! lässt sich nicht ändern, Pfeiltaste und Zifferntaste, Stufe wechseln
//! (neues Rätsel), Bildschirmfoto.

use desktop::gesten::Gesten;
use desktop::sudoku::{BX, BY, FX, FY, K_HINWEIS, K_LOESCHEN, K_NOTIZ, K_STUFE, K_ZIFFER, K_ZURUECK, ZELLE, feld_mitte, zuletzt};
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "Zeitüberschreitung: {was}; zuletzt {:?}", zuletzt());
        std::thread::sleep(Duration::from_millis(10));
    }
}

const AX: i32 = FX + 5;
const AY: i32 = FY + 48;

/// Mitte eines Knopfs im Arbeitsbereich.
fn knopf(id: u32) -> (i32, i32) {
    let (x, y) = desktop::ui::knopf_holen("sudoku", id).unwrap_or_else(|| panic!("Knopf {id}; zuletzt {:?}", zuletzt()));
    (x - AX, y - AY)
}

/// Kurzer Fingertipp auf (x, y) im Arbeitsbereich.
fn tippen(g: &mut Gesten, t: &mut u64, (x, y): (i32, i32)) {
    for d in [0, 50] {
        g.schritt(*t + d, [Some((AX + x, AY + y)), None]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *t += 100;
    g.schritt(*t, [None, None]);
    std::thread::sleep(Duration::from_millis(60));
    *t += 100;
    g.schritt(*t, [None, None]);
    *t += 600;
    std::thread::sleep(Duration::from_millis(150));
}

/// Zahl hinter `wort` in „frei 43, Konflikte 0, Zeit 3, Leicht, Laeuft“.
fn zahl(wort: &str) -> usize {
    let z = zuletzt();
    z.split(", ").find_map(|t| t.strip_prefix(wort)).and_then(|n| n.trim().parse().ok()).unwrap_or(usize::MAX)
}

/// Felder ohne Ziffer laut Bildschirmfoto: im Inneren der Zelle hebt sich
/// nichts ab (das Glas darunter verläuft nur leicht).
fn leere_felder() -> Vec<(usize, usize)> {
    let (w, _, px) = sys::foto();
    let mut v = Vec::new();
    for fy in 0..9 {
        for fx in 0..9 {
            let (x0, y0) = (AX + BX + fx as i32 * ZELLE, AY + BY + fy as i32 * ZELLE);
            let hg = px[((y0 + 3) * w as i32 + x0 + 3) as usize];
            let gleich = |p: u32| [16, 8, 0].iter().all(|s| (p >> s & 255).abs_diff(hg >> s & 255) < 48);
            if (y0 + 3..y0 + ZELLE - 4).all(|y| (x0 + 3..x0 + ZELLE - 4).all(|x| gleich(px[(y * w as i32 + x) as usize]))) {
                v.push((fx, fy));
            }
        }
    }
    v
}

#[test]
fn sudoku_tippen_ziffern_hinweis() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_sudoku_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    kern::starte_name("sudoku").unwrap();
    bis(|| zuletzt().contains("Leicht"), "Sudoku offen");
    std::thread::sleep(Duration::from_millis(300));
    let frei = zahl("frei ");
    let leer = leere_felder();
    assert_eq!(leer.len(), frei, "leere Felder im Bild = frei: {}", zuletzt());
    let mut g = Gesten::default();
    let mut t = 1000u64;
    // gleiche Abstände zwischen allen vier Tastenreihen
    let reihen = [K_ZIFFER, K_ZIFFER + 3, K_ZIFFER + 6, K_NOTIZ].map(|k| knopf(k).1);
    assert!(reihen.windows(2).all(|p| p[1] - p[0] == reihen[1] - reihen[0]), "Tastenreihen: {reihen:?}");
    // leeres Feld antippen, Ziffer 5 → ein Feld weniger frei
    let (lx, ly) = leer[0];
    tippen(&mut g, &mut t, feld_mitte(lx, ly));
    tippen(&mut g, &mut t, knopf(K_ZIFFER + 4));
    bis(|| zahl("frei ") == frei - 1, "Ziffer eingetragen");
    // Löschen → wieder frei, Hinweis → richtige Ziffer, kein Widerspruch
    tippen(&mut g, &mut t, knopf(K_LOESCHEN));
    bis(|| zahl("frei ") == frei, "gelöscht");
    tippen(&mut g, &mut t, knopf(K_HINWEIS));
    bis(|| zahl("frei ") == frei - 1 && zahl("Konflikte ") == 0, "Hinweis");
    // Vorgabe antippen und überschreiben wollen → bleibt
    let vorgabe = (0..81).map(|i| (i % 9, i / 9)).find(|p| !leer.contains(p)).unwrap();
    tippen(&mut g, &mut t, feld_mitte(vorgabe.0, vorgabe.1));
    tippen(&mut g, &mut t, knopf(K_LOESCHEN));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(zahl("frei "), frei - 1, "Vorgabe fest: {}", zuletzt());
    // Tastatur: zurück aufs leere Feld (antippen), Taste 0 löscht den Hinweis
    tippen(&mut g, &mut t, feld_mitte(lx, ly));
    sys::eingabe::taste(u32::from(b'0') << 8);
    bis(|| zahl("frei ") == frei, "Taste 0 löscht");
    sys::eingabe::taste(u32::from(b'7') << 8);
    bis(|| zahl("frei ") == frei - 1, "Taste 7");
    std::thread::sleep(Duration::from_millis(300));
    let (w, h, px) = sys::foto();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("sudoku.png"), &spatz::image::encode_png(w, h, &px));
    // Z39: Zurück nimmt Taste 7 zurück, dann Taste 0 (der Hinweis ist wieder da)
    tippen(&mut g, &mut t, knopf(K_ZURUECK));
    bis(|| zahl("frei ") == frei, "Zurück: 7 weg");
    tippen(&mut g, &mut t, knopf(K_ZURUECK));
    bis(|| zahl("frei ") == frei - 1 && zahl("Konflikte ") == 0, "Zurück: Hinweis wieder da");
    // bis zum Anfang: Hinweis, Löschen, Ziffer 5 – dann bleibt alles
    let zurueck = knopf(K_ZURUECK);
    for _ in 0..3 {
        tippen(&mut g, &mut t, zurueck);
    }
    bis(|| zahl("frei ") == frei, "Zurück bis zum Anfang");
    assert_eq!(leere_felder().len(), frei, "Bild wie am Anfang");
    assert!(desktop::ui::knopf_mitte("sudoku", K_ZURUECK).is_none(), "„Zurück“ ausgeschaltet");
    tippen(&mut g, &mut t, zurueck);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(zahl("frei "), frei, "nichts mehr zurückzunehmen: {}", zuletzt());
    // „Notiz“: Jede Ziffer tut sichtbar etwas; steht sie schon daneben, sagt
    // es die Zeile unter „Freie Felder“
    let ausschnitt = |(x, y): (i32, i32), (b, h): (i32, i32)| {
        let (w, _, px) = sys::foto();
        (AY + y - h / 2..AY + y + h / 2).flat_map(|y| px[(y * w as i32 + AX + x - b / 2) as usize..][..b as usize].to_vec()).collect::<Vec<u32>>()
    };
    let feld = feld_mitte(lx, ly);
    let zeile = (knopf(K_ZIFFER + 2).0, feld_mitte(0, 0).1 - ZELLE / 2 + 30);
    tippen(&mut g, &mut t, feld);
    tippen(&mut g, &mut t, knopf(K_NOTIZ));
    let ohne = ausschnitt(zeile, (120, 14));
    let mut erklaert = 0;
    for z in 0..9 {
        let vorher = ausschnitt(feld, (ZELLE - 6, ZELLE - 6));
        tippen(&mut g, &mut t, knopf(K_ZIFFER + z));
        let notiert = ausschnitt(feld, (ZELLE - 6, ZELLE - 6)) != vorher;
        let sagt = ausschnitt(zeile, (120, 14)) != ohne;
        assert!(notiert != sagt, "Ziffer {}: notiert {notiert}, erklärt {sagt}", z + 1);
        erklaert += u32::from(sagt);
    }
    assert!((1..9).contains(&erklaert), "{erklaert}");
    tippen(&mut g, &mut t, knopf(K_NOTIZ));
    // Stufe wechseln → neues Rätsel „Mittel“
    tippen(&mut g, &mut t, knopf(K_STUFE));
    bis(|| zuletzt().contains("Mittel") && zahl("frei ") > frei, "Stufe Mittel");
    eprintln!("Sudoku: {}", zuletzt());
    // Im Stil „Schlicht“ hat das Feld einen Rand; er bleibt auch in der Ecke,
    // wenn nur deren Feld neu gezeichnet wird
    desktop::konfig::stil_setzen(kern::thema::SCHLICHT);
    std::thread::sleep(Duration::from_millis(1200));
    let ecke = || {
        let (w, _, px) = sys::foto();
        // (ausserhalb der Rundung, dort ändert die Tönung nichts)
        (0..7).flat_map(|y| (0..7 - y).map(move |x| (x, y))).map(|(x, y)| px[(AY + BY - 1 + y) as usize * w + (AX + BX - 1 + x) as usize]).collect::<Vec<_>>()
    };
    tippen(&mut g, &mut t, feld_mitte(4, 4));
    let vorher = ecke();
    assert!(vorher.iter().any(|&p| p != vorher[0]), "Rand in der Ecke: {vorher:06X?}");
    tippen(&mut g, &mut t, feld_mitte(0, 0));
    assert_eq!(ecke(), vorher, "Rand, Ecke gewählt");
    tippen(&mut g, &mut t, feld_mitte(4, 4));
    assert_eq!(ecke(), vorher, "Rand, Ecke wieder frei");
    let (w, h, px) = sys::foto();
    desktop::bild_schreiben(&dir.join("sudoku_schlicht.png"), &spatz::image::encode_png(w, h, &px));
}
