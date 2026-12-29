//! H4: Den Bildschirm in Streifen mitlesen (Fernbedienung, Bildschirmfoto)
//! ergibt in jedem Massstab genau das Bild, das am Stück entsteht.

use kern::fenster;
use kern::grafik::Puffer;
use kern::mass::{self, Mass};
use kern::sys;
use kern::{KernAlloc, ProgrammEintrag, thema};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn prog() {
    // je Start eine andere Stelle
    let n = kern::liste().iter().filter(|p| p.name == "bunt").count() as u32;
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster((30 + 90 * n) << 16 | 259, (17 + 50 * n) << 16 | 171, 0x33_DDEEFF, 0, Some("Streifen"));
            for i in 0..12 {
                sys::linie(200, (i * 11) << 16 | (150 - i * 3), 0x10_1010 * i);
            }
            sys::neuzeichnen(2);
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "bunt", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

#[test]
fn streifen_wie_am_stueck() {
    kern::init(&kern::PC, P);
    sys::eingabe::touchpad_setzen(true);
    for (m, h) in [(Mass::EINS, 360), (Mass::FUENF_VIERTEL, 384), (Mass::ZWEI, 360)] {
        mass::display_setzen(m);
        for stil in [thema::SCHLICHT, thema::OLDSCHOOL] {
            thema::STIL.store(stil, SeqCst);
            fenster::bildschirm(640, h);
            let pids: Vec<_> = (0..3)
                .map(|_| {
                    let pid = kern::starte_name("bunt").unwrap();
                    std::thread::sleep(Duration::from_millis(150));
                    pid
                })
                .collect();
            sys::eingabe::maus(300, 14 * 16 - 3, 0);
            let mut ganz = Puffer::fuer_display(640, h as usize, 1);
            let mut stueck = Puffer::fuer_display(640, 16, 2);
            assert!(sys::mitlesen(&mut ganz, None).is_some());
            let bunt = ganz.px.iter().collect::<std::collections::BTreeSet<_>>().len();
            assert!(bunt > 8, "Fenster zu sehen: {bunt} Farben");
            let gw = ganz.gw();
            for y in (0..h - 15).step_by(4) {
                assert!(sys::mitlesen_streifen(&mut stueck, y, None).is_some());
                let ab = m.kante(y) as usize * gw;
                assert!(ganz.px[ab..][..stueck.px.len()] == stueck.px[..], "{m:?}, Stil {stil}, Zeile {y}");
            }
            // passt nicht: neben dem Raster oder über den Rand
            assert!(sys::mitlesen_streifen(&mut stueck, 2, None).is_none() && sys::mitlesen_streifen(&mut stueck, h - 12, None).is_none());
            // Ein zeichnendes Programm darf das Mitlesen nicht blockieren.
            let bild = fenster::mit_welt(|w| w.slots.iter().flatten().find_map(|f| f.fenster.as_ref()).unwrap().buf.clone());
            let zeichnet = bild.lock().unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let nebenan = std::thread::spawn(move || tx.send(sys::mitlesen_streifen(&mut Puffer::fuer_display(640, h as usize, 3), 0, None).is_none()));
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true), "Mitlesen wartet auf ein Programm, das zeichnet");
            nebenan.join().unwrap().unwrap();
            if m.eins() {
                let (tx, rx) = std::sync::mpsc::channel();
                let nebenan = std::thread::spawn(move || {
                    tx.send(sys::fern_streifen(&mut Puffer::fuer_display(640, h as usize, 3), 0, h as usize, None))
                });
                assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Ok(None)), "Native Fernaufnahme wartet auf ein zeichnendes Programm");
                nebenan.join().unwrap().unwrap();
            }
            drop(zeichnet);
            assert!(sys::mitlesen_streifen(&mut ganz, 0, None).is_some());
            if m.eins() {
                assert!(sys::fern_streifen(&mut ganz, 0, h as usize, None).unwrap().is_some());
            }
            for pid in pids {
                kern::beende(pid);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}
