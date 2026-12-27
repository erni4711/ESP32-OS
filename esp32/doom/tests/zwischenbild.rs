//! Zwischenbilder (zwischenbild.c) mit der echten WAD (falls vorhanden):
//! Dooms eigene Vorführung läuft mit und ohne Zwischenbilder Tic für Tic
//! gleich ab, und die Kamera gleitet von Bild zu Bild gleichmässig.

use core::ffi::c_int;
use doom::Doom;
use konsole::Spiel;
use pudding_core::input::Input;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

unsafe extern "C" {
    fn DG_Zustand(karte: *mut c_int, tic: *mut c_int, blick: *mut c_int) -> u32;
}

const KIND: &str = "DOOM_ZWISCHENBILD_HZ";

struct Bild {
    karte: c_int,
    tic: c_int,
    summe: u32,
    /// Kamera des Bildes und Spieler nach dem Tic (Karteneinheiten).
    blick: (f64, f64),
    spieler: (f64, f64),
}

/// Kindprozess (Doom gibt es nur einmal je Prozess): spielt die Vorführung
/// mit `hz` Bildern je Sekunde und schreibt je Bild eine Zeile.
#[test]
fn kind() {
    let Some(hz) = std::env::var(KIND).ok().and_then(|h| h.parse::<f32>().ok()) else { return };
    let wad = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD")).unwrap();
    let ordner = std::env::temp_dir().join(format!("doom_zwischenbild_{hz}/"));
    std::fs::create_dir_all(&ordner).unwrap();
    doom::nur_lesen(true);
    let mut d = Doom::starten(Box::leak(wad.into_boxed_slice()), ordner.to_str().unwrap());
    for _ in 0..(hz * 45.0) as usize {
        d.update(&Input::default(), 1.0 / hz);
        let (mut karte, mut tic, mut b) = (0, 0, [0; 6]);
        // SAFETY: Doom läuft nur in diesem Faden; b hat die verlangten 6 Werte.
        let summe = unsafe { DG_Zustand(&mut karte, &mut tic, b.as_mut_ptr()) };
        println!("BILD {karte} {tic} {summe} {} {} {} {}", b[0], b[1], b[4], b[5]);
    }
    let _ = std::fs::remove_dir_all(&ordner);
}

fn vorfuehrung(hz: &str) -> Vec<Bild> {
    let aus = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "kind", "--nocapture"])
        .env(KIND, hz)
        .output()
        .unwrap();
    assert!(aus.status.success(), "{}", String::from_utf8_lossy(&aus.stderr));
    String::from_utf8_lossy(&aus.stdout)
        .lines()
        .filter_map(|z| {
            let w: Vec<i64> = z.split("BILD ").nth(1)?.split(' ').filter_map(|w| w.parse().ok()).collect();
            let e = |i: usize| w[i] as f64 / 65536.0;
            Some(Bild { karte: w[0] as c_int, tic: w[1] as c_int, summe: w[2] as u32, blick: (e(3), e(4)), spieler: (e(5), e(6)) })
        })
        .filter(|b| b.karte != 0)
        .collect()
}

#[test]
fn gleicher_ablauf_und_gleichmaessige_kamera() {
    if !Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD").exists() {
        eprintln!("DOOM1.WAD fehlt – Test übersprungen");
        return;
    }
    // 35 Bilder/s: jedes Bild ein Tic, nie eins dazwischen
    let ohne: BTreeMap<_, _> = vorfuehrung("35").iter().map(|b| ((b.karte, b.tic), b.summe)).collect();
    // (Fenster: rund 0,14 s, darin ändert sich das Tempo kaum)
    for (hz, fenster) in [("66.06", 9), ("60.46", 9), ("33.03", 5)] {
        let bilder = vorfuehrung(hz);
        let mut verglichen = 0;
        for b in &bilder {
            if let Some(s) = ohne.get(&(b.karte, b.tic)) {
                assert_eq!(*s, b.summe, "{hz} Hz: Karte {} Tic {} verläuft anders", b.karte, b.tic);
                verglichen += 1;
            }
        }
        assert!(verglichen > 600, "{hz} Hz: nur {verglichen} Bilder verglichen");
        // Wo der Spieler läuft: Schritt der Kamera je Bild gegen das Mittel
        // der Bilder rundherum
        let schritt = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
        let messen = |lage: fn(&Bild) -> (f64, f64)| {
            let s: Vec<f64> = bilder.windows(2).map(|p| schritt(lage(&p[0]), lage(&p[1]))).collect();
            let (mut n, mut ungleich) = (0, 0);
            for f in s.windows(fenster) {
                let m = f.iter().sum::<f64>() / fenster as f64;
                if m > 2.0 && f.iter().all(|x| *x < 40.0) {
                    n += 1;
                    ungleich += u32::from((f[fenster / 2] - m).abs() > m * 0.35);
                }
            }
            (n, ungleich)
        };
        let (n, kamera) = messen(|b| b.blick);
        let (_, tics) = messen(|b| b.spieler);
        println!("{hz} Hz: {n} Bilder in Bewegung, ungleiche Schritte: Kamera {kamera}, Tics allein {tics}");
        assert!(n > 200, "{hz} Hz: der Spieler läuft ({n})");
        assert!(kamera * 20 < n, "{hz} Hz: Kamera ruckelt in {kamera} von {n} Bildern");
    }
}
