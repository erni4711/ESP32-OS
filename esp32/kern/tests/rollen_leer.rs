//! H6: Rollt ein Inhalt, zeichnet die Ausgabe nur neu, wo vorher oder nachher
//! etwas steht. In jedem der drei Bildspeicher muss trotzdem dasselbe stehen
//! wie in einem ganz neu gezeichneten Bild.

use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::rollflaeche::{self, Auftrag, Grenzen, Sicht};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema, zeit};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Zeile 20 leeren und wieder füllen, während es rollt
static LEEREN: AtomicBool = AtomicBool::new(false);

/// Eine lange Liste mit viel Platz: links ein Name, rechts ein Knopf, dazu
/// einige Zeilen ganz ohne etwas.
fn liste() {
    let l = (10, 6, 421, 251);
    let s = Sicht { nr: 0, seite: 0, l, inhalt: 60 * 44, zeilen: (0, 44), grenzen: Grenzen::KEINE, leiste: (l.0 + l.2 - 6, l.1, 4, l.3), leiste_rand: 2, leiste_alt: None, eigener_grund: thema::STIL.load(SeqCst) == thema::GLAS, kanten: true, deckend: None };
    let grund = || {
        sys::malbereich(Some(l));
        sys::malen(|z| (0..l.3).for_each(|y| z.rechteck(l.0, l.1 + y, l.2, 1, 0x40_5060 + 0x02_0301 * (y as u32 % 60))));
        sys::malbereich(None);
    };
    let malen = |oben: i32, von: i32, bis: i32| {
        sys::malbereich(Some(l));
        sys::malen(|z| {
            for i in (von / 44..=bis / 44).filter(|i| i % 7 < 5 && (*i != 20 || !LEEREN.load(SeqCst))) {
                let y = l.1 + i * 44 - oben;
                z.rechteck(l.0 + 9, y + 9, 80 + i * 13 % 60, 13, 0x20_3040 + 0x05_0903 * i as u32);
                z.rechteck(l.0 + 340, y + 8, 60, 24, 0x10_70C0);
            }
        });
        sys::malbereich(None);
    };
    let neu = |oben: &mut i32| {
        sys::neuzeichnen(1);
        sys::fenster(70 << 16 | 460, 40 << 16 | 290, 0x33_DDEEFF, 0, Some("Liste"));
        *oben = rollflaeche::lage(0, 0, *oben);
        if s.eigener_grund {
            grund();
        }
        malen(*oben, *oben, *oben + l.3);
        rollflaeche::anmelden(s, *oben);
        sys::neuzeichnen(2);
    };
    let (mut oben, mut leer) = (0, false);
    loop {
        let anders = leer != LEEREN.load(SeqCst);
        if sys::warte_ereignis_max(1) == 1 || anders {
            leer = LEEREN.load(SeqCst);
            neu(&mut oben);
        }
        loop {
            match rollflaeche::auftrag(0) {
                Auftrag::Nichts => break,
                Auftrag::Grund => grund(),
                Auftrag::Streifen(t) => malen(t.oben, t.von, t.bis),
                Auftrag::Stand(o) => oben = o,
                Auftrag::Neu(o) => {
                    oben = o;
                    neu(&mut oben);
                }
            }
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "liste", heap_kb: 512, bild_kb: 0, stapel_kb: 128, start: liste }];

struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: [Puffer; 3],
    k: Puffer,
    voll: Puffer,
    ziel: usize,
    verglichen: usize,
}

impl Anzeige {
    fn neu(h: i32) -> Anzeige {
        let bild = |b: i32, h: i32| Puffer::fuer_display(b as usize, h as usize, 0);
        Anzeige { schirm: Kachelschirm::default(), fb: [0; 3].map(|_| bild(640, h)), k: bild(kachel().0, kachel().1), voll: bild(640, h), ziel: 0, verglichen: 0 }
    }

    /// Ein Bild; liefert seine Fläche.
    fn bild(&mut self, was: &str) -> Option<i64> {
        let Anzeige { schirm, fb, k, voll, ziel, verglichen } = self;
        let fb = &mut fb[*ziel];
        let da = schirm.aktualisieren(*ziel, &mut |a| {
            for i in 0..a.anzahl() {
                let g = k.mass.clip(a.stueck(i));
                k.px.fill(0xF81F);
                a.zeichnen(i, k);
                let (b, gw) = ((g.x1 - g.x0) as usize, fb.gw());
                for y in 0..(g.y1 - g.y0) as usize {
                    fb.px[(g.y0 as usize + y) * gw + g.x0 as usize..][..b].copy_from_slice(&k.px[y * k.mass.kante(kachel().0) as usize..][..b]);
                }
            }
        });
        if !da {
            return None;
        }
        *ziel = (*ziel + 1) % 3;
        // (hat sich seither etwas geändert, gilt der Vergleich nicht)
        if sys::mitlesen(voll, None) == Some(schirm.stand) {
            *verglichen += 1;
            if let Some(i) = (0..voll.px.len()).find(|&i| fb.px[i] != voll.px[i]) {
                panic!("{:?}, {was}: ({}, {}) ist {:04x} statt {:04x}, {:?}", voll.mass, i % voll.gw(), i / voll.gw(), fb.px[i], voll.px[i], rollflaeche::stand());
            }
        }
        Some(schirm.letzte_flaeche)
    }
}

#[test]
fn leeres_bleibt_stehen_und_stimmt() {
    kern::init(&kern::PC, P);
    let masse = [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)];
    for (stil, (m, h)) in [thema::SCHLICHT, thema::GLAS].into_iter().flat_map(|s| masse.map(|m| (s, m))) {
        thema::STIL.store(stil, SeqCst);
        mass::display_setzen(m);
        fenster::bildschirm(640, h);
        let pid = kern::starte_name("liste").unwrap();
        let mut a = Anzeige::neu(h);
        let bis = Instant::now() + Duration::from_secs(60);
        while !rollflaeche::zu_rollen() {
            assert!(Instant::now() < bis, "{m:?}: Die Liste kommt nicht");
            std::thread::sleep(Duration::from_millis(5));
        }
        let ms = || zeit::nanos() / 1_000_000;
        let mut flaechen = Vec::new();
        for runde in 0..4 {
            // (nach jedem Rollen einen Punkt weiter)
            sys::eingabe::verschieben(sys::fenster_liste()[0].slot, 1, 1);
            sys::eingabe::roll_fassen(250, 180, ms());
            let mut weg = 0;
            for i in 0..160 {
                // schnell, langsam, zurück; dazwischen steht der Finger
                weg += [17, 3, 41, 0, -29, 1, 23][(i / 5 + runde) % 7];
                LEEREN.store(i / 20 % 2 == 1, SeqCst);
                sys::eingabe::roll_ziehen((250, 180), (0, weg), i == 0, true, ms());
                sys::eingabe::roll_takt(ms(), true);
                let rollt = rollflaeche::stand().is_some_and(|s| s.zeigt);
                if let Some(f) = a.bild(&format!("Runde {runde}, Bild {i}")).filter(|_| rollt) {
                    flaechen.push(f);
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            sys::eingabe::roll_los((0.0, 1.5), ms());
            while rollflaeche::stand().is_some() {
                assert!(Instant::now() < bis, "{m:?}: Der Ring bleibt");
                sys::eingabe::roll_takt(ms(), false);
                a.bild("auslaufen");
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        flaechen.sort_unstable();
        println!("{m:?}, Stil {stil}: {} Bilder verglichen, Fläche im Mittel {}, die Sicht hat {}", a.verglichen, flaechen[flaechen.len() / 2], 421 * 251);
        assert!(a.verglichen > 200, "{m:?}, Stil {stil}: nur {} verglichen", a.verglichen);
        assert!(flaechen[flaechen.len() / 2] < 421 * 251 / 2, "{m:?}, Stil {stil}: Leeres wurde neu gezeichnet: {flaechen:?}");
        LEEREN.store(false, SeqCst);
        kern::beende(pid);
        std::thread::sleep(Duration::from_millis(100));
    }
}
