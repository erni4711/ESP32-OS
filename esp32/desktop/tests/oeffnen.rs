//! Liegt der Finger auf dem Symbol eines Programms, entsteht dessen leeres
//! Fenster schon (`vorrat.rs`). Mit und ohne Finger davor muss am Ende genau
//! dasselbe Bild da sein, und lag er lange genug, kam das Fenster auch von dort.
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use rollen_gemeinsam::Geraet;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Programme, deren Bild sich von selbst nicht ändert.
const PROGRAMME: [&str; 7] = ["umrechner", "rechner", "notizen", "kalender", "dateimanager", "vier", "einstellungen"];

#[test]
fn leeres_fenster_entsteht_unter_dem_finger() {
    // (krummer Massstab: Da fallen verschobene Kanten auf)
    let m = Mass::FUENF_VIERTEL;
    let mut d = Geraet::neu(&format!("oeffnen{}", m.viertel()), m, |_| {});
    for stil in [1, 2] {
        d.stil(stil);
        for p in PROGRAMME {
            let mut bilder = Vec::new();
            for halten in [0, 400, 15] {
                let genutzt = kern::vorrat::GENUTZT.load(SeqCst);
                if halten > 0 {
                    let ort = desktop::shell::symbol_mitte("rechner").expect("Symbol");
                    let t = Instant::now();
                    while t.elapsed() < Duration::from_millis(halten) {
                        kern::sys::eingabe::leuchten(Some(ort));
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    kern::sys::eingabe::leuchten(None);
                }
                let pid = d.starten(p, "");
                d.ohne_mitteilung();
                d.ruhe(600);
                let neu = kern::vorrat::GENUTZT.load(SeqCst) - genutzt;
                // (nur Fenster über die ganze Fläche; im Stil „KolibriOS“
                // hat jedes seine eigene Grösse)
                let soll = u32::from(halten > 0 && stil != kern::thema::OLDSCHOOL && p != "rechner");
                assert!(neu == soll || halten == 15, "{p}, Stil {stil}, {m:?}, nach {halten} ms: {neu} vom Vorrat");
                let f = d.fenster();
                bilder.push(rollen_gemeinsam::ausschnitt(d.a.bild(), f));
                d.beenden(pid);
                d.ruhe(200);
            }
            assert!(bilder[1] == bilder[0], "{p}, Stil {stil}, {m:?}: anders als ohne Finger");
            assert!(bilder[2] == bilder[0], "{p}, Stil {stil}, {m:?}: anders nach kurzem Finger");
        }
    }
    // Was Menüs und Karten um sich herum zeigen, ist Punkt für Punkt der
    // Schirm darunter, wo immer sie liegen
    let pid = d.starten("kalender", "");
    d.ohne_mitteilung();
    d.ruhe(600);
    let (breite, _, schirm) = kern::sys::foto();
    for (x, y) in (0..4).flat_map(|i| (0..4).map(move |j| (200 + i, 100 + j))) {
        let k = kern::sys::unterlage(x, y, 120, 60, 1).expect("Untergrund");
        let mut p = kern::grafik::Puffer::fuer_display(120, 60, 0);
        k.einsetzen(&mut kern::grafik::Zeichner::neu(&mut p), (0, 0, 120, 60), (x, y));
        let anders = p.px.chunks_exact(p.gw()).zip(m.kante(y) as usize..).flat_map(|(z, j)| z.iter().zip(&schirm[j * breite + m.kante(x) as usize..])).filter(|(a, b)| kern::grafik::von565(**a) != **b).count();
        assert_eq!(anders, 0, "Untergrund ab ({x}, {y})");
    }
    d.beenden(pid);
    // Niemand öffnet etwas: Der Platz ist bald wieder frei
    let ort = desktop::shell::symbol_mitte("rechner").expect("Symbol");
    for _ in 0..40 {
        kern::sys::eingabe::leuchten(Some(ort));
        std::thread::sleep(Duration::from_millis(5));
    }
    kern::sys::eingabe::leuchten(None);
    std::thread::sleep(Duration::from_millis(1600));
    assert!(!kern::vorrat::da(), "{m:?}: Das leere Fenster liegt immer noch da");
}
