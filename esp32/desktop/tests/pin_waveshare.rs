//! PIN festlegen, entfernen, wieder festlegen in den Einstellungen am
//! Waveshare (Massstab 2): Das Bild unter dem Ziffernfeld braucht 1,8 MB am
//! Stück. Lag im Heap der Einstellungen vom ersten Mal etwas im Weg, stürzten
//! sie ab.
#![cfg(target_pointer_width = "64")]
mod rollen_gemeinsam;

use desktop::einstellungen::PIN;
use kern::KernAlloc;
use rollen_gemeinsam::Geraet;
use std::sync::atomic::Ordering::Relaxed;

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn ziffernfeld_geht_immer_wieder_auf() {
    let mut d = Geraet::neu("pin", kern::mass::Mass::ZWEI, |w| {
        std::fs::write(w.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nstyle=0\nwidgets=0\nlock=3\nlock_after=60\nlock_clock=1\n").unwrap();
    });
    let pid = d.starten("einstellungen", "power");
    // mit dem Finger zu „PIN festlegen“
    for i in 0..=20 {
        d.bild(Some((400, 280 - 9 * i)));
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    d.ruhe(300);
    for felder in [2, 1, 2, 1, 2] {
        d.druecken("einstellungen", PIN);
        for _ in 0..felder {
            "2468".chars().for_each(desktop::tastatur::senden);
            d.ruhe(100);
            d.tippen(desktop::sperre::knopf_mitte(21));
            d.ruhe(500);
        }
        let da = kern::liste().iter().any(|p| p.pid == pid && !p.endet);
        assert!(da, "Einstellungen: {:?}, {:?}", kern::neue_abstuerze(), kern::letzte_volle_belegung());
        assert_eq!(desktop::sperre::PIN.load(Relaxed) != 0, felder == 2, "gesetzt oder entfernt");
    }
    d.beenden(pid);
    let _ = std::fs::remove_dir_all(&d.wurzel);
}
