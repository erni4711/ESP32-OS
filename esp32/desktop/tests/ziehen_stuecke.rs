//! H5: Ein Fenster über die ganze Breite wird gezogen: Wie viele Stücke
//! braucht ein Bild? Je Stück kostet am Waveshare rund 70 µs, mehr als rund
//! 150 passen nicht in einen Bildabstand. Das gilt auch, wenn das Bild des
//! Schreibtischs abgelegt ist (neben dem Browser und dem Bildbetrachter).

use kern::fenster::{Grund, Schleier};
use kern::grafik::Puffer;
use kern::kacheln::{AUSGEPACKT, Auftrag, Kachelschirm, SCHLEIER_AB, kachel};
use kern::mass::Mass;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

/// Aus dem geholten Grund (`q`; None: Das Bild darunter liegt gepackt da)
/// entsteht dasselbe wie ganz neu gezeichnet. Liefert, wie viele Gerätepunkte
/// dafür ausgepackt wurden.
fn vergleichen(a: &Auftrag<'_>, i: usize, q: Option<Grund>) -> usize {
    let (kw, kh) = kachel();
    let [mut soll, mut ist] = [0; 2].map(|c| Puffer::fuer_display(kw as usize, kh as usize, c));
    a.vergleich(a.stueck(i), &mut soll);
    let gw = ist.gw();
    let holen = |q: &Grund, ziel: &mut Puffer| {
        for y in 0..q.masse.1 {
            // SAFETY: Das Stück liegt im Bild, das der Auftrag gesperrt hält.
            let zeile = unsafe { std::slice::from_raw_parts(q.px.add((q.y + y) * q.b + q.x), q.masse.0) };
            ziel.px[(q.nach.1 + y) * gw + q.nach.0..][..q.masse.0].copy_from_slice(zeile);
        }
    };
    if let Some(q) = &q {
        holen(q, &mut ist);
    }
    let direkt = a.schleier(i).filter(|(s, _)| matches!(s, Schleier::Direkt(_)));
    if let Some((_, q)) = &direkt {
        holen(q, &mut ist);
    }
    AUSGEPACKT.store(0, Relaxed);
    a.zeichnen_ueber(i, &mut ist, q.is_some(), direkt.map(|(s, _)| (s, &[][..])));
    let ausgepackt = AUSGEPACKT.load(Relaxed);
    let r = a.stueck(i);
    let g = ist.mass.clip(r.verschoben(-r.x0, -r.y0));
    let gleich = (g.y0..g.y1).all(|y| (g.x0..g.x1).all(|x| ist.px[y as usize * gw + x as usize] == soll.px[y as usize * gw + x as usize]));
    assert!(gleich, "{r:?} sieht anders aus");
    ausgepackt
}

#[test]
fn breites_fenster_braucht_wenig_stuecke() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_ziehen_stuecke_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=15\nmotion=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::mass::display_setzen(Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::starte_name("@start").unwrap();
    let _ = desktop::konfig::stil_setzen(0);
    std::thread::sleep(Duration::from_millis(1500));
    kern::starte_name("musik").unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    let mut schirm = Kachelschirm::<1>::default();
    let f = kern::sys::fenster_liste().into_iter().rev().find(|f| f.ebene == 0 && !f.titel.starts_with('@')).expect("Fenster");
    for abgelegt in [false, true] {
        // Der Schreibtisch, wie er neben grossen Programmen liegt
        assert!(!abgelegt || kern::ablegen::ablegen(false));
        let mut meiste = 0;
        for (n, (dx, dy)) in [(0, 0), (3, 5), (-7, 9), (2, -11), (-5, 17), (9, -6), (-12, 3), (1, 30)].into_iter().enumerate() {
            kern::sys::eingabe::verschieben(f.slot, dx, dy);
            std::thread::sleep(Duration::from_millis(60));
            schirm.aktualisieren(0, &mut |a| {
                let stuecke: Vec<_> = (0..a.anzahl()).map(|i| (a.stueck(i), a.schleier(i))).collect();
                let halb: Vec<_> = stuecke.iter().filter(|(_, s)| s.is_some_and(|(s, q)| !matches!(s, Schleier::Direkt(_)) && q.masse.0 * q.masse.1 >= SCHLEIER_AB)).collect();
                let flaeche: i64 = stuecke.iter().map(|s| s.0.flaeche()).sum();
                println!("Bild {n}: {} Stücke, {flaeche} Punkte, {} davon mit zweitem Bild", stuecke.len(), halb.len());
                if n > 0 {
                    halb.iter().for_each(|(r, s)| println!("  {r:?} {s:?}"));
                    meiste = meiste.max(stuecke.len());
                }
                // Jeden Grund holt die DMA: Was die CPU aus dem PSRAM liest,
                // kostet ein Vielfaches (Browser am Waveshare: jedes vierte
                // Bild zu spät, 25.12.)
                for i in 0..stuecke.len() {
                    let Some(q) = a.grund(i) else { panic!("{:?} hat keinen Grund", stuecke[i].0) };
                    vergleichen(a, i, Some(q));
                }
            });
        }
        // (Am Fensterrand zerfallen Kacheln, damit die DMA beide Teile holt:
        // bis 18 Stücke mehr, aber keine Kopie der CPU)
        assert!(meiste <= 160, "{meiste} Stücke");
    }

    // Dahinter liegen weitere Programme, ihre Bilder sind gepackt: Ausgepackt
    // wird nur, was davon zu sehen ist, nicht ganze Kacheln und nicht eines
    // über dem anderen. (Waveshare 26.12.: Auspacken 13 ms je Bild, jedes
    // fünfte fiel aus.)
    let namen = ["wetter", "notizen", "dateimanager", "einstellungen"];
    for name in namen {
        kern::starte_name(name).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
    }
    let vorn = kern::sys::fenster_liste().into_iter().rev().find(|f| f.ebene == 0 && !f.titel.starts_with('@')).expect("Fenster");
    assert_ne!(vorn.slot, f.slot);
    // (von unten nach oben, das vordere bleibt)
    let gepackt = (0..200).filter(|_| {
        std::thread::sleep(Duration::from_millis(20));
        kern::ablegen::ablegen(true)
    });
    assert_eq!(gepackt.take(namen.len()).count(), namen.len());
    for (n, (dx, dy)) in [(0, 0), (6, 3), (5, 4), (20, 12), (25, 9), (-60, -8), (-20, -14)].into_iter().enumerate() {
        kern::sys::eingabe::verschieben(vorn.slot, dx, dy);
        std::thread::sleep(Duration::from_millis(60));
        schirm.aktualisieren(0, &mut |a| {
            let ausgepackt: usize = (0..a.anzahl()).map(|i| vergleichen(a, i, a.grund(i))).sum();
            println!("Dahinter gepackt, Bild {n}: {} Stücke, {ausgepackt} Punkte ausgepackt", a.anzahl());
            assert!(ausgepackt < 60_000, "{ausgepackt} Punkte ausgepackt");
        });
    }
}
