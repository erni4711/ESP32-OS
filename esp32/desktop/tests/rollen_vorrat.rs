//! K302: Beim Rollen darf nichts erst erscheinen. Liegt kein Finger auf,
//! zeichnet das Programm schon, was als Nächstes kommt
//! (`kern::rollflaeche`, „bereit“); sein Ring weicht, sobald jemand den
//! Speicher braucht. Massstab 2 (Waveshare), jeder Streifen so langsam wie dort unter Last.
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use kern::rollflaeche;
use rollen_gemeinsam::{Geraet, MS};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Schnell hinunterwischen, mit Schwung loslassen, viermal hintereinander:
/// (Bilder in Bewegung, davon mit etwas, das noch fehlt oder alt ist, davon
/// gebremste, und davon mit leeren Reihen, wie sie das Gerät zählt).
fn wischen(d: &mut Geraet, (x, y): (i32, i32)) -> (u32, u32, u32, u32) {
    let (mut bilder, mut leer) = (0, 0);
    kern::bewegung::GEBREMST.swap(0, Relaxed);
    rollflaeche::GEROLLT[1].store(0, Relaxed);
    let mut takt = Instant::now();
    for _ in 0..4 {
        for i in 0..42 {
            let f = (i < 9).then_some((x, y - 18 * (i - 1).max(0)));
            d.bild(f);
            if let Some(s) = rollflaeche::stand().filter(|s| s.zeigt && !s.ruht) {
                bilder += 1;
                leer += u32::from(!s.frisch);
            }
            takt += Duration::from_millis(MS);
            std::thread::sleep(takt.saturating_duration_since(Instant::now()));
        }
    }
    let gebremst = kern::bewegung::GEBREMST.swap(0, Relaxed);
    d.ruhe(300);
    (bilder, leer, gebremst, rollflaeche::GEROLLT[1].swap(0, Relaxed))
}

#[test]
fn nichts_erscheint_erst_beim_rollen() {
    let mut d = Geraet::neu("rollen_vorrat", Mass::ZWEI, |w| {
        std::fs::create_dir_all(w.join("viele")).unwrap();
        (0..60).for_each(|i| std::fs::write(w.join(format!("viele/datei{i:02}.txt")), "x").unwrap());
    });
    for (name, parameter, p) in [("einstellungen", "style", (400, 250)), ("dateimanager", "/sys/viele", (400, 250)), ("appstore", "", (250, 270))] {
        let mut werte = Vec::new();
        for ohne in [true, false] {
            rollflaeche::BEREIT_AUS.store(ohne, Relaxed);
            rollflaeche::BREMSE_US.store(60_000, Relaxed);
            let pid = d.starten(name, parameter);
            // so lange sieht man die Seite an, bevor man rollt
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(3000) {
                d.bild(None);
                std::thread::sleep(Duration::from_millis(MS));
            }
            let da = rollflaeche::bereit();
            assert_eq!(da.is_some(), !ohne, "{name}");
            let w = wischen(&mut d, p);
            println!("{name}, {}: bereit {da:?}, {} Bilder, {} mit Fehlendem, {} gebremst, {} mit leeren Reihen", if ohne { "vorher" } else { "nachher" }, w.0, w.1, w.2, w.3);
            werte.push(w);
            // Der Ring bleibt liegen, bis jemand den Platz braucht
            assert_eq!(rollflaeche::bereit().is_some(), !ohne, "{name}: danach");
            rollflaeche::BREMSE_US.store(0, Relaxed);
            d.beenden(pid);
            assert!(rollflaeche::bereit().is_none(), "{name}: beendet");
        }
        let [vorher, nachher] = werte[..] else { unreachable!() };
        assert!(vorher.1 > 5 && vorher.3 > 0, "{name}: ohne Vorrat fehlt etwas ({vorher:?})");
        assert_eq!((nachher.1, nachher.2, nachher.3), (0, 0, 0), "{name}: {nachher:?}");
    }
}
