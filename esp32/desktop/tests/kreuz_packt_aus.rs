//! K362: Liegt der Schreibtisch gepackt, weil der Vorrat eines Programms den
//! Platz brauchte, packt ihn schon der Finger auf dem Kreuz aus: Gleich ist zu
//! sehen, was dahinter liegt, und mitten in der Bewegung des Schliessens fehlte
//! die Zeit dafür (Waveshare, Nachrichten: 17 statt 9 ms je Bild). Der Finger
//! auf dem Titel nicht: Beim Verschieben zählt jede Millisekunde.
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use kern::rollflaeche;
use rollen_gemeinsam::{Geraet, MS};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn gepackt() -> bool {
    kern::fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.name == "@icon" && f.fenster.as_ref().is_some_and(|f| f.abgelegt())))
}

/// Mitte des Kreuzes im vordersten Fenster.
fn kreuz() -> (i32, i32) {
    kern::fenster::mit_welt(|w| {
        let f = w.slots[w.aktiv()?].as_ref()?.fenster.as_ref()?;
        let k = f.knoepfe.iter().find(|k| k.system && k.id == 1)?;
        Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
    })
    .expect("Kreuz")
}

#[test]
fn der_finger_am_kreuz_packt_den_schreibtisch_aus() {
    let mut d = Geraet::neu("titel_packt_aus", Mass::ZWEI, |w| {
        std::fs::create_dir_all(w.join("viele")).unwrap();
        (0..60).for_each(|i| std::fs::write(w.join(format!("viele/datei{i:02}.txt")), "x").unwrap());
    });
    let pid = d.starten("dateimanager", "/sys/viele");
    let bis = |d: &mut Geraet, f: Option<(i32, i32)>, was: &str, ja: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !ja() {
            assert!(t.elapsed() < Duration::from_secs(10), "{was}");
            d.bild(f);
            std::thread::sleep(Duration::from_millis(MS));
        }
        t.elapsed()
    };
    bis(&mut d, None, "kein Vorrat", &|| rollflaeche::bereit().is_some_and(|b| b.1 > 0));
    bis(&mut d, None, "nicht gepackt", &|| gepackt() || kern::ablegen::ablegen(false));
    // (von selbst bleibt er es)
    d.ruhe(400);
    assert!(gepackt() && rollflaeche::bereit().is_some(), "von selbst ausgepackt, der Test sieht nichts");
    // Der Finger auf der Liste und auf dem Titel ändert daran nichts
    let liste = (300, 200);
    let titel = (300, kreuz().1);
    for (wo, was) in [(liste, "in der Liste"), (titel, "auf dem Titel")] {
        for _ in 0..30 {
            d.bild(Some(wo));
            std::thread::sleep(Duration::from_millis(MS));
        }
        assert!(gepackt(), "ausgepackt mit dem Finger {was}");
        // (woanders loslassen: kein Tipp)
        for i in 0..20 {
            d.bild(Some((wo.0, wo.1 + i)));
        }
        d.bild(None);
        d.ruhe(600);
        bis(&mut d, None, "kein Vorrat", &|| rollflaeche::bereit().is_some_and(|b| b.1 > 0));
        bis(&mut d, None, "nicht gepackt", &|| gepackt() || kern::ablegen::ablegen(false));
    }
    let t = bis(&mut d, Some(kreuz()), "am Kreuz nicht ausgepackt", &|| !gepackt());
    println!("ausgepackt nach {} ms", t.as_millis());
    // (daneben loslassen: Es bleibt offen)
    d.bild(Some((300, 200)));
    d.bild(None);
    // Auch ohne Vorrat: Nach dem Rollen und Verschieben liegt noch keiner da
    rollflaeche::BEREIT_AUS.store(true, std::sync::atomic::Ordering::Relaxed);
    for i in 0..20 {
        d.bild(Some((liste.0, liste.1 - 3 * i)));
    }
    d.bild(None);
    bis(&mut d, None, "nicht gepackt", &|| gepackt() || kern::ablegen::ablegen(false));
    d.ruhe(300);
    assert!(gepackt() && rollflaeche::bereit().is_none(), "von selbst ausgepackt, der Test sieht nichts");
    let t = bis(&mut d, Some(kreuz()), "ohne Vorrat nicht ausgepackt", &|| !gepackt());
    println!("ohne Vorrat ausgepackt nach {} ms", t.as_millis());
    assert!(t < Duration::from_millis(400), "ohne Vorrat erst nach {} ms ausgepackt", t.as_millis());
    d.bild(Some((300, 200)));
    d.bild(None);
    rollflaeche::BEREIT_AUS.store(false, std::sync::atomic::Ordering::Relaxed);
    // Fehlt der Platz dafür noch kurz, wartet er darauf
    bis(&mut d, None, "nicht gepackt", &|| gepackt() || kern::ablegen::ablegen(false));
    let frei = |n| kern::grafik::TEST_SYSTEM_FREI.store(n, std::sync::atomic::Ordering::Relaxed);
    frei(500 * 1024);
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(70) {
        d.bild(Some(kreuz()));
        std::thread::sleep(Duration::from_millis(MS));
    }
    assert!(gepackt(), "ausgepackt ohne Platz");
    frei(usize::MAX);
    let t = bis(&mut d, Some(kreuz()), "nicht ausgepackt, sobald Platz war", &|| !gepackt());
    println!("ausgepackt {} ms, nachdem Platz war", t.as_millis());
    d.bild(None);
    d.beenden(pid);
}
