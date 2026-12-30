//! K362: Zieht jemand ein Fenster am Titel, wartet alles, was nur auf Vorrat
//! entsteht (`kern::rollflaeche`, „bereit“). Ein eigener Prozess: Es zählt,
//! was alle Programme zusammen zeichnen.
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use kern::rollflaeche;
use rollen_gemeinsam::{Geraet, MS};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// K362: Zieht jemand das Fenster, zeichnet das Programm nichts auf Vorrat –
/// am Waveshare fehlte die Zeit dem Bild –, danach aber gleich weiter.
#[test]
fn beim_ziehen_wartet_der_vorrat() {
    let mut d = Geraet::neu("rollen_vorrat_ziehen", Mass::ZWEI, |w| {
        std::fs::create_dir_all(w.join("viele")).unwrap();
        (0..60).for_each(|i| std::fs::write(w.join(format!("viele/datei{i:02}.txt")), "x").unwrap());
    });
    rollflaeche::BREMSE_US.store(200_000, Relaxed);
    let pid = d.starten("dateimanager", "/sys/viele");
    let voll = |b: Option<(i32, i32)>| b.is_some_and(|(k, n)| n > 0 && n >= k - 1);
    // sobald der Vorrat begonnen hat, fasst ein Finger die Titelleiste
    let t = Instant::now();
    while rollflaeche::bereit().is_none_or(|b| b.1 == 0) {
        assert!(t.elapsed() < Duration::from_secs(10), "kein Vorrat");
        d.bild(None);
        std::thread::sleep(Duration::from_millis(MS));
    }
    assert!(!voll(rollflaeche::bereit()), "schon fertig, der Test sieht nichts");
    let mut vorher = (0, None);
    for i in 0..60 {
        d.bild(Some((300 + i, 30)));
        std::thread::sleep(Duration::from_millis(MS));
        // (auch was er schon angefangen hatte, bleibt liegen)
        if i == 3 {
            vorher = (rollflaeche::STREIFEN_ZAHL.load(Relaxed), rollflaeche::bereit());
        }
    }
    let nachher = (rollflaeche::STREIFEN_ZAHL.load(Relaxed), rollflaeche::bereit());
    println!("Streifen beim Ziehen: {vorher:?}, danach {nachher:?}");
    assert_eq!(nachher, vorher, "zeichnet beim Ziehen auf Vorrat");
    rollflaeche::BREMSE_US.store(20_000, Relaxed);
    d.bild(None);
    let t = Instant::now();
    while !voll(rollflaeche::bereit()) {
        assert!(t.elapsed() < Duration::from_secs(10), "danach nicht weiter: {:?}", rollflaeche::bereit());
        d.bild(None);
        std::thread::sleep(Duration::from_millis(MS));
    }
    rollflaeche::BREMSE_US.store(0, Relaxed);
    d.beenden(pid);
}
