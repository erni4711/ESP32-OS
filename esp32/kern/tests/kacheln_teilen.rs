//! Liegen zwei Fenster auf derselben Höhe übereinander, läuft ihre Kante durch
//! dieselben Kacheln. Bringt die DMA nur den Schreibtisch und eines davon,
//! kopiert die CPU das andere: am Waveshare in jedem Bild ein paar
//! Millisekunden. Deshalb zerfallen solche Kacheln an der Kante, und das obere
//! Fenster kommt am Stück.
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema};
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn prog() {
    let n = kern::liste().iter().filter(|p| p.name == "karte").count() as u32;
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            sys::neuzeichnen(1);
            sys::fenster((100 + 60 * n) << 16 | 379, 4 << 16 | 305, 0x33_DDEEFF, 0, Some("Karte"));
            sys::malen(|z| (0..20).for_each(|i| z.rechteck(10, 12 * i, 300, 7, 0x0C_1503 * i as u32 * n)));
            sys::neuzeichnen(2);
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "karte", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: prog }];

#[test]
fn oberes_fenster_kommt_am_stueck() {
    kern::init(&kern::PC, P);
    fenster::BEWEGUNG.store(false, SeqCst);
    for (stil, m) in [(thema::SCHLICHT, Mass::ZWEI), (thema::GLAS, Mass::ZWEI)] {
        thema::STIL.store(stil, SeqCst);
        mass::display_setzen(m);
        fenster::bildschirm(640, 360);
        kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
        let mut grund = Puffer::fuer_display(640, 360, 0);
        grund.px.iter_mut().enumerate().for_each(|(i, p)| *p = (i / 640 * 7 + i % 1280) as u16);
        fenster::mit_welt(|w| w.hintergrund_bild = Some(grund));
        let pids: Vec<u32> = (0..2)
            .map(|_| {
                let pid = kern::starte_name("karte").unwrap();
                std::thread::sleep(Duration::from_millis(80));
                pid
            })
            .collect();
        let ((kw, kh), mut schirm) = (kachel(), Kachelschirm::<1>::default());
        let [mut ist, mut soll] = [0; 2].map(|_| Puffer::fuer_display(kw as usize, kh as usize, 0));
        let (mut darin, mut am_stueck) = (0, 0);
        schirm.aktualisieren(0, &mut |a| {
            for (i, r) in (0..a.anzahl()).map(|i| (i, a.stueck(i))) {
                let g = m.clip(r);
                // Wo beide liegen, neben den Ecken und dem Schatten
                if r.x0 >= 240 && r.x1 <= 460 && r.y0 >= 0 && r.y1 <= 320 {
                    darin += r.flaeche();
                    if a.grund(i).is_some_and(|q| q.masse == ((g.x1 - g.x0) as usize, (g.y1 - g.y0) as usize)) && a.schleier(i).is_none() {
                        am_stueck += r.flaeche();
                    }
                }
                a.zeichnen(i, &mut ist);
                a.vergleich(r, &mut soll);
                for y in 0..(g.y1 - g.y0) as usize {
                    let zeile = y * ist.gw()..y * ist.gw() + (g.x1 - g.x0) as usize;
                    assert!(ist.px[zeile.clone()] == soll.px[zeile], "{r:?}");
                }
            }
        });
        println!("Stil {stil}: {am_stueck} von {darin} Punkten am Stück");
        assert!(darin > 40_000 && am_stueck * 100 > darin * 90, "Stil {stil}: nur {am_stueck} von {darin} Punkten am Stück");
        for p in pids {
            kern::beende(p);
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}
