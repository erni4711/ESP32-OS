//! Z18 (Review 19.12.): mehr Fenster, als Einträge in die Taskleiste
//! passen. Vorher hatten die übrigen gar keinen Eintrag – minimiert waren
//! sie nicht mehr zu erreichen. Jetzt wird der letzte Platz „+N“, jeder Tipp
//! darauf holt das nächste verdeckte Fenster nach vorn (reihum). Das gilt im
//! Stil „KolibriOS“; in den neuen Stilen öffnet „+N“ die App-Übersicht mit
//! allen Fenstern (Z86).
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Knöpfe der Taskleiste: Fenstereinträge (100..) und Mitte von „+N“.
fn knoepfe(leiste: u32) -> (usize, Option<(i32, i32)>) {
    kern::fenster::mit_welt(|w| {
        let mut n = 0;
        let mut mehr = None;
        for f in w.slots.iter().flatten().filter(|f| f.pid == leiste) {
            let Some(fe) = f.fenster.as_ref() else { continue };
            for k in fe.knoepfe.iter().filter(|k| !k.system) {
                if (100..200).contains(&k.id) {
                    n += 1;
                }
                if k.id == desktop::shell::KNOPF_MEHR {
                    mehr = Some((fe.x + k.x + k.w / 2, fe.y + k.y + k.h / 2));
                }
            }
        }
        (n, mehr)
    })
}

fn tippen((x, y): (i32, i32)) {
    kern::fenster::mit_welt(|w| w.maus(x, y, 1));
    std::thread::sleep(Duration::from_millis(30));
    kern::fenster::mit_welt(|w| w.maus(x, y, 0));
    std::thread::sleep(Duration::from_millis(300));
}

fn aktiv() -> Option<u32> {
    sys::fenster_liste().into_iter().find(|f| f.aktiv && !f.minimiert).map(|f| f.pid)
}

#[test]
fn ueberzaehlige_fenster_ueber_plus_n() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::thema::STIL.store(kern::thema::OLDSCHOOL, std::sync::atomic::Ordering::SeqCst);
    let leiste = kern::starte_name("@taskbar").unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let programme = ["rechner", "uhr", "kalender", "info", "umrechner", "zahlenschieber", "minenfeld", "sudoku", "vier", "schlange", "solitaer", "notizen", "taskmanager"];
    let mut pids = Vec::new();
    for p in programme {
        let pid = kern::starte_name(p).unwrap();
        bis(|| sys::fenster_liste().iter().any(|f| f.pid == pid), p);
        pids.push(pid);
    }
    // mehr Fenster als Plätze: der letzte Platz ist „+N“
    bis(|| knoepfe(leiste).1.is_some() && knoepfe(leiste).0 < programme.len(), "Einträge und +N");
    std::thread::sleep(Duration::from_millis(300));
    let sichtbar = knoepfe(leiste).0;
    assert!(sichtbar >= 6, "nur {sichtbar} Einträge");
    let (w, h, px) = sys::foto();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
    desktop::bild_schreiben(&dir.join("z18_taskleiste_plus.png"), &spatz::image::encode_png(w, h, &px));
    // alle verdeckten minimieren: ohne „+N“ wären sie nicht mehr erreichbar
    let verdeckt = &pids[sichtbar..];
    for &p in verdeckt {
        assert!(sys::minimieren(1, p) != u32::MAX);
    }
    bis(|| verdeckt.iter().all(|&p| sys::fenster_liste().iter().any(|f| f.pid == p && f.minimiert)), "minimiert");
    // „+N“ reihum: sudoku, minenfeld … in Startreihenfolge, dann von vorn
    // die Taskleiste baut ihre Knöpfe nach dem Minimieren neu auf: auf „+N“
    // warten statt sofort zu lesen (unter Last im vollen Testlauf einmal leer)
    bis(|| knoepfe(leiste).1.is_some(), "+N nach dem Minimieren");
    let mehr = knoepfe(leiste).1.expect("+N");
    for runde in 0..2 {
        for &p in verdeckt {
            tippen(mehr);
            bis(|| aktiv() == Some(p), &format!("Runde {runde}: +N holt {p}"));
        }
    }
    // im Glas: „+N“ zeigt die Übersicht mit allen dreizehn
    desktop::konfig::stil_setzen(kern::thema::GLAS);
    bis(|| kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.pid == leiste && f.neuzeichnen_seit.is_none() && !f.redraw)), "Leiste neu");
    std::thread::sleep(Duration::from_millis(1200));
    let mehr = knoepfe(leiste).1.expect("+N im Glas");
    tippen(mehr);
    bis(|| desktop::uebersicht::karte_mitte(programme.len() - 1).is_some(), "dreizehn Karten");
    let (x, y) = desktop::uebersicht::karte_mitte(12).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    tippen((x, y));
    bis(|| aktiv() == Some(pids[12]), "die letzte Karte geholt");
    desktop::konfig::stil_setzen(kern::thema::OLDSCHOOL);
    std::thread::sleep(Duration::from_millis(1200));
    // so viele Fenster wie Plätze: alle haben wieder einen Eintrag
    for &p in &pids[sichtbar + 1..] {
        kern::zwangsbeenden(p, 2000);
    }
    bis(|| knoepfe(leiste) == (sichtbar + 1, None), "alle Einträge ohne +N");
}
