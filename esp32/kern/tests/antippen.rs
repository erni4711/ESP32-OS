//! Ein Tipp bekommt sofort eine Antwort, auch wenn das Programm für seine
//! nächste Seite lange braucht: Beim Aufsetzen leuchtet der Knopf, beim
//! Loslassen klingt er gleich aus, und bis die Seite steht, bleibt das alte
//! Bild ganz. Das leere Fenster dafür entsteht schon unter dem Finger
//! (`kern::vorrat`); Punkt für Punkt sieht es aus wie frisch gezeichnet.
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use kern::grafik::{Clip, Puffer};
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::sys::{self, eingabe};
use kern::{KernAlloc, ProgrammEintrag, fenster, handuhr, thema, vorrat};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// So lange braucht eine Seite (Hundertstel).
static DAUER: AtomicU32 = AtomicU32::new(15);

/// Die Zeit stellt der Test weiter ([`handuhr`]): Was in wie vielen Bildern
/// geschieht, hängt sonst davon ab, was der Rechner nebenher tut.
fn weiter(ms: u64) {
    handuhr::weiter(Duration::from_millis(ms));
}

/// Zwei Seiten; mit Knopf 9 wechselt auch der Titel, Knopf 8 ändert nur eine
/// Zahl, ohne das Fenster neu zu füllen.
fn seiten() {
    let (mut seite, mut titel, mut zahl) = (0u32, false, 0);
    let zeichnen = |seite: u32, titel: bool, zahl: i32, ganz: bool| {
        sys::neuzeichnen(1);
        if ganz {
            sys::fenster(20 << 16 | 599, 10 << 16 | 299, 0x33_F0F0F0, 0, Some(if titel { "Zweite" } else { "Erste" }));
        }
        sys::warten(DAUER.load(SeqCst));
        sys::rechteck(200 << 16 | 300, 60 << 16 | 150, [0x2060C0, 0xC04020][seite as usize]);
        sys::rechteck(200 << 16 | 40, 220 << 16 | 10, 0x202020 * zahl as u32);
        for (i, id) in [7, 8, 9].into_iter().enumerate() {
            sys::knopf(20 << 16 | 119, (60 + 50 * i as u32) << 16 | 35, id, 0xCCCCCC);
        }
        // (den gibt es nur auf der ersten Seite)
        if seite == 0 {
            sys::knopf(300 << 16 | 119, 220 << 16 | 35, 10, 0xCCCCCC);
        }
        sys::neuzeichnen(2);
    };
    loop {
        match sys::warte_ereignis() {
            1 => zeichnen(seite, titel, zahl, true),
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                8 => {
                    zahl += 1;
                    zeichnen(seite, titel, zahl, false);
                }
                id => {
                    seite ^= 1;
                    titel ^= id == 9;
                    zeichnen(seite, titel, zahl, true);
                }
            },
            _ => {}
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "seiten", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: seiten }];

/// Drei Bildspeicher im Wechsel, in Kacheln gefüllt wie am Board.
struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: Vec<Puffer>,
    kachel: Puffer,
    gezeigt: usize,
}

impl Anzeige {
    fn neu() -> Anzeige {
        let (kw, kh) = kachel();
        let bild = || Puffer::fuer_display(640, fenster::hoehe() as usize, 0);
        Anzeige { schirm: Kachelschirm::default(), fb: vec![bild(), bild(), bild()], kachel: Puffer::fuer_display(kw as usize, kh as usize, 0), gezeigt: 0 }
    }

    /// Ein Bild; true, wenn sich etwas geändert hat.
    fn bild(&mut self) -> bool {
        let ziel = (self.gezeigt + 1) % 3;
        let (kachel, fb, gezeigt) = (&mut self.kachel, &mut self.fb, self.gezeigt);
        let neu = self.schirm.aktualisieren(ziel, &mut |a| {
            let m = kachel.mass;
            for r in a.halten {
                let g = m.clip(*r);
                for y in g.y0 as usize..g.y1 as usize {
                    let (von, bis) = (y * fb[0].gw() + g.x0 as usize, y * fb[0].gw() + g.x1 as usize);
                    let zeile = fb[gezeigt].px[von..bis].to_vec();
                    fb[ziel].px[von..bis].copy_from_slice(&zeile);
                }
            }
            for i in 0..a.anzahl() {
                a.zeichnen(i, kachel);
                let g = m.clip(a.stueck(i));
                let (kb, b, gw) = (kachel.gw(), (g.x1 - g.x0) as usize, fb[ziel].gw());
                for y in 0..(g.y1 - g.y0) as usize {
                    let von = (g.y0 as usize + y) * gw + g.x0 as usize;
                    fb[ziel].px[von..von + b].copy_from_slice(&kachel.px[y * kb..y * kb + b]);
                }
            }
        });
        if neu {
            self.gezeigt = ziel;
        }
        neu
    }

    /// Bilder, bis sich nichts mehr bewegt und niemand mehr zeichnet (so
    /// lange steht das alte Bild, und mit ihm der Knopf).
    fn ruhe(&mut self) -> Puffer {
        let mut leer = 0;
        while leer < 25 {
            let zeichnet = fenster::mit_welt(|w| w.zeichnet_gerade(kern::zeit::nanos()));
            leer = if self.bild() || zeichnet { 0 } else { leer + 1 };
            weiter(8);
        }
        self.fb[self.gezeigt].clone()
    }

    fn punkte(&self, r: Clip) -> Vec<u16> {
        ausschnitt(&self.fb[self.gezeigt], r)
    }
}

fn ausschnitt(p: &Puffer, r: Clip) -> Vec<u16> {
    let g = p.mass.clip(r);
    (g.y0..g.y1).flat_map(|y| p.px[y as usize * p.gw() + g.x0 as usize..y as usize * p.gw() + g.x1 as usize].iter().copied()).collect()
}

fn anders(a: &Puffer, b: &Puffer) -> usize {
    a.px.iter().zip(&b.px).filter(|(a, b)| a != b).count()
}

/// Umrandung der Unterschiede (Gerätepunkte) und ihre Zahl.
fn wo_anders(a: &Puffer, b: &Puffer) -> Option<(usize, usize, usize, usize, usize)> {
    let gw = a.gw();
    let stellen = || a.px.iter().zip(&b.px).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % gw, i / gw));
    let (x, y) = (|| stellen().map(|s| s.0), || stellen().map(|s| s.1));
    Some((x().min()?, y().min()?, x().max()?, y().max()?, stellen().count()))
}

#[test]
fn antwort_beim_naechsten_bild() {
    kern::init(&kern::PC, P);
    handuhr::anhalten();
    thema::STIL.store(thema::GLAS, SeqCst);
    fenster::BEWEGUNG.store(true, SeqCst);
    for (m, h) in [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)] {
        mass::display_setzen(m);
        fenster::bildschirm(640, h);
        kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
        // Glas über einem bunten Verlauf
        let mut grund = Puffer::fuer_display(640, h as usize, 0);
        let gw = grund.gw();
        grund.px.iter_mut().enumerate().for_each(|(i, p)| *p = ((i % gw / 40) << 11 | (i / gw / 16 & 63) << 5 | (i / 97 & 31)) as u16);
        fenster::mit_welt(|w| w.hintergrund_bild = Some(grund.clone()));
        kern::glas::desktop_setzen(kern::glas::Kulisse::neu(grund, 0, 0, 12));
        let mut a = Anzeige::neu();
        DAUER.store(0, SeqCst);
        let pid = kern::starte_name("seiten").unwrap();
        // (die runden Ecken des Rahmens mischen sich mit dem, was von ihm
        // schon da ist: erst nach einigen Malen bleiben sie gleich)
        for _ in 0..40 {
            weiter(20);
            fenster::neu_zeichnen(pid);
        }
        weiter(20);
        DAUER.store(15, SeqCst);
        a.ruhe();
        for (id, halten) in [(7, 150), (7, 0), (9, 150), (9, 20), (8, 150), (8, 150)] {
            let was = format!("{m:?}, Knopf {id} nach {halten} ms");
            let vorher = a.ruhe();
            let p = fenster::knopf_mitte("seiten", id).unwrap();
            let knopf = Clip { x0: p.0 - 20, y0: p.1 - 10, x1: p.0 + 20, y1: p.1 + 10 };
            let mitte = Clip { x0: 260, y0: 110, x1: 500, y1: 240 };
            // Aufsetzen
            eingabe::leuchten(Some(p));
            assert!(a.bild() && a.punkte(knopf) != ausschnitt(&vorher, knopf), "{was}: nichts beim Aufsetzen");
            for _ in 0..halten / 5 {
                eingabe::leuchten(Some(p));
                weiter(5);
            }
            let gedrueckt = a.punkte(knopf);
            let genutzt = vorrat::GENUTZT.load(SeqCst);
            // Loslassen
            eingabe::maus(p.0, p.1, 1);
            eingabe::maus(p.0, p.1, 0);
            eingabe::leuchten(None);
            // (das erste Bild vielleicht noch, bevor das Programm davon weiss)
            let antwort = (0..2).any(|i| {
                if i > 0 {
                    weiter(8);
                }
                a.bild() && a.punkte(knopf) != gedrueckt
            });
            assert!(antwort, "{was}: nichts beim Loslassen");
            // Während das Programm zeichnet, geht es weiter – und nur dort
            let mut stufen = 0;
            for _ in 0..14 {
                stufen += u32::from(a.bild());
                assert!(a.punkte(mitte) == ausschnitt(&vorher, mitte), "{was}: halbe Seite zu sehen");
                weiter(8);
            }
            assert!(stufen >= 2, "{was}: nur {stufen} Stufen");
            let nachher = a.ruhe();
            assert!(anders(&vorher, &nachher) > 0, "{was}: keine neue Seite");
            if id != 8 && halten >= 150 {
                assert!(vorrat::GENUTZT.load(SeqCst) > genutzt, "{was}: Das leere Fenster kam nicht vom Vorrat");
            }
            // Dasselbe von Grund auf
            DAUER.store(0, SeqCst);
            fenster::neu_zeichnen(pid);
            weiter(60);
            let frisch = a.ruhe();
            assert_eq!(wo_anders(&nachher, &frisch), None, "{was}: anders als frisch gezeichnet");
            DAUER.store(15, SeqCst);
        }
        // Gibt es den Knopf auf der neuen Seite nicht mehr, klingt dort auch
        // nichts aus
        DAUER.store(0, SeqCst);
        fenster::BEWEGUNG.store(false, SeqCst);
        let p = fenster::knopf_mitte("seiten", 10).expect("erste Seite");
        eingabe::leuchten(Some(p));
        a.bild();
        eingabe::maus(p.0, p.1, 1);
        eingabe::maus(p.0, p.1, 0);
        eingabe::leuchten(None);
        weiter(8);
        a.bild();
        assert_eq!(fenster::knopf_mitte("seiten", 10), None, "{m:?}: zweite Seite");
        let gleich = a.fb[a.gezeigt].clone();
        assert_eq!(wo_anders(&a.ruhe(), &gleich), None, "{m:?}: ein Kasten auf der neuen Seite");
        fenster::BEWEGUNG.store(true, SeqCst);
        kern::beende(pid);
        weiter(100);
        a.ruhe();
    }
}
