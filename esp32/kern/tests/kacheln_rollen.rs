//! H6: Rollt ein Inhalt, holt die Ausgabe in Kacheln fertige Bilder (Grund und
//! Inhalt getrennt). Es muss dasselbe herauskommen, als zeichnete sie alles
//! selbst – in jeder Lage des Fensters, auch wo es nicht auf dem Raster des
//! krummen Massstabs 5/4 liegt. Und sie wartet dabei nie auf das Programm.
//!
//! Auch neben den Stücken muss nach jedem Bild jeder der drei Bildspeicher
//! stimmen.

use kern::fenster::{Grund, Schleier};
use kern::grafik::{Clip, Puffer};
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::rollflaeche::{self, Auftrag, Grenzen, Sicht};
use kern::{KernAlloc, ProgrammEintrag, fenster, handuhr, sys, thema, zeit};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Die Liste malt in ihr Fenster und hört nicht auf, bis der Test es sagt (oder
/// nach langer Zeit, falls er auf sie wartet), und ob sie es gerade tut.
static MALEN: AtomicBool = AtomicBool::new(false);
static MALT: AtomicBool = AtomicBool::new(false);
/// Die Liste rührt nichts an, bis der Test es sagt, und ob sie so weit ist.
static STEHEN: AtomicBool = AtomicBool::new(false);
static STEHT: AtomicBool = AtomicBool::new(false);

/// Mit ihrem nächsten Streifen wartet sie, bis der Ring weg ist, und ob sie
/// es gerade tut.
static ZU_SPAET: AtomicBool = AtomicBool::new(false);
static ZOEGERT: AtomicBool = AtomicBool::new(false);

/// Ein Bild später. Die Uhr stellt der Test ([`handuhr`]): Wie weit eine Liste
/// ausrollt, hängt sonst davon ab, was der Rechner nebenher tut. Die Liste
/// arbeitet dabei weiter wie immer, mal schneller, mal langsamer.
fn schritt() {
    handuhr::vorstellen(Duration::from_millis(4));
    std::thread::sleep(Duration::from_millis(4));
}

fn bis(was: &str, f: impl Fn() -> bool) {
    let ab = Instant::now();
    while !f() {
        assert!(ab.elapsed() < Duration::from_secs(60), "Zeitüberschreitung: {was}");
        schritt();
    }
}

/// Ins Fenster malen, solange der Test es will.
fn lange_malen() {
    if !MALEN.load(SeqCst) {
        return;
    }
    sys::malen(|_| {
        MALT.store(true, SeqCst);
        let ab = Instant::now();
        while MALEN.load(SeqCst) && ab.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(1));
        }
        MALT.store(false, SeqCst);
    });
}

/// Eine lange Liste; zwischen ihren Zeilen bleibt der Grund frei.
fn liste() {
    let l = (13, 7, 301, 203);
    let s = Sicht { nr: 0, seite: 0, l, inhalt: 1530, zeilen: (0, 24), grenzen: Grenzen::KEINE, leiste: (l.0 + l.2 - 6, l.1, 4, l.3), leiste_rand: 2, leiste_alt: None, eigener_grund: thema::STIL.load(SeqCst) == thema::GLAS, kanten: true, deckend: None };
    // (Streifen, damit eine verschobene Zeile auffällt)
    let grund = || {
        sys::malbereich(Some(l));
        sys::malen(|z| (0..l.3).for_each(|y| z.rechteck(l.0, l.1 + y, l.2, 1, 0x40_5060 + 0x02_0301 * (y as u32 % 60))));
        sys::malbereich(None);
    };
    let malen = |oben: i32, von: i32, bis: i32| {
        sys::malbereich(Some(l));
        sys::malen(|z| {
            for i in von / 24..=bis / 24 {
                let (y, farbe) = (l.1 + i * 24 - oben, (i as u32).wrapping_mul(0x12_3457) & 0xFF_FFFF);
                if i % 9 < 4 {
                    z.rechteck(l.0, y, l.2, 24, farbe ^ 0x40_4040);
                }
                z.rechteck(l.0 + i * 37 % 90, y + 5, 60, 9, farbe);
            }
        });
        sys::malbereich(None);
    };
    let neu = |oben: &mut i32| {
        sys::neuzeichnen(1);
        sys::fenster(90 << 16 | 340, 60 << 16 | 240, 0x33_DDEEFF, 0, Some("Liste"));
        *oben = rollflaeche::lage(0, 0, *oben);
        if s.eigener_grund {
            grund();
        }
        malen(*oben, *oben, *oben + l.3);
        rollflaeche::anmelden(s, *oben);
        sys::neuzeichnen(2);
    };
    let mut oben = 0;
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            neu(&mut oben);
        }
        lange_malen();
        while STEHEN.load(SeqCst) {
            STEHT.store(true, SeqCst);
            lange_malen();
            std::thread::sleep(Duration::from_millis(1));
        }
        STEHT.store(false, SeqCst);
        loop {
            match rollflaeche::auftrag(0) {
                Auftrag::Nichts => break,
                Auftrag::Grund => grund(),
                Auftrag::Streifen(t) => {
                    malen(t.oben, t.von, t.bis);
                    if ZU_SPAET.swap(false, SeqCst) {
                        ZOEGERT.store(true, SeqCst);
                        let ab = Instant::now();
                        while rollflaeche::stand().is_some() && ab.elapsed() < Duration::from_secs(20) {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        ZOEGERT.store(false, SeqCst);
                    }
                }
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

/// Drei Bildspeicher im Wechsel, eine Kachel und das zweite Bild.
struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: [Puffer; 3],
    gezeigt: usize,
    /// Bilder, in denen der Ring rollte, und Gerätepunkte darin
    rollte: (usize, i64),
    k: Puffer,
    soll: Puffer,
    zweite: Vec<u16>,
    /// Stücke mit Grund aus dem Ring, mit Inhalt darüber
    geholt: [usize; 2],
    /// Kacheln, die ein zeichnendes Programm hielt: kopiert, und was schon
    /// dastand
    gehalten: [usize; 2],
}

impl Anzeige {
    fn neu() -> Anzeige {
        let (kw, kh) = kachel();
        let k = || Puffer::fuer_display(kw as usize, kh as usize, 0);
        let fb = [0; 3].map(|_| Puffer::fuer_display(640, fenster::hoehe() as usize, 0));
        Anzeige { schirm: Kachelschirm::default(), fb, gezeigt: 0, rollte: (0, 0), k: k(), soll: k(), zweite: k().px, geholt: [0; 2], gehalten: [0; 2] }
    }

    /// Was in `c` (Gerätepunkte) auf dem Schirm steht.
    fn punkte(&self, c: Clip) -> Vec<u16> {
        let p = &self.fb[self.gezeigt];
        (c.y0..c.y1).flat_map(|y| p.px[y as usize * p.gw() + c.x0 as usize..y as usize * p.gw() + c.x1 as usize].iter().copied()).collect()
    }

    fn bild(&mut self, was: &str) {
        let Anzeige { schirm, fb, gezeigt, rollte, k, soll, zweite, geholt, gehalten } = self;
        let ziel = (*gezeigt + 1) % 3;
        let rollt = rollflaeche::stand().is_some_and(|s| s.zeigt);
        let hinueber = |fb: &mut [Puffer; 3], von: usize, r: Clip| {
            let (g, gw) = (fb[von].mass.clip(r), fb[von].gw());
            let [q, z] = fb.get_disjoint_mut([von, ziel]).unwrap();
            for y in g.y0 as usize..g.y1 as usize {
                let zeile = y * gw + g.x0 as usize..y * gw + g.x1 as usize;
                z.px[zeile.clone()].copy_from_slice(&q.px[zeile]);
            }
        };
        let neu = schirm.aktualisieren(ziel, &mut |a| {
            a.halten.iter().for_each(|r| hinueber(fb, *gezeigt, *r));
            rollte.0 += usize::from(rollt);
            for i in 0..a.anzahl() {
                let r = a.stueck(i);
                let g = k.mass.clip(r);
                let (b, h, kb) = ((g.x1 - g.x0) as usize, (g.y1 - g.y0) as usize, k.gw());
                // (Farben, die es sonst nicht gibt: verraten jedes Loch)
                k.px.fill(0xF81F);
                zweite.fill(0x07E0);
                soll.px.fill(0x001F);
                let holen = |q: Grund, ziel: &mut [u16]| {
                    for y in 0..q.masse.1 {
                        // SAFETY: Die Bilder gelten, solange die Ausgabe läuft.
                        let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), q.masse.0) };
                        ziel[(q.nach.1 + y) * kb + q.nach.0..][..q.masse.0].copy_from_slice(zeile);
                    }
                };
                let grund = a.grund(i);
                if let Some(q) = grund {
                    holen(q, &mut k.px);
                    geholt[0] += 1;
                }
                let schleier = a.schleier(i).map(|(s, q)| {
                    holen(q, if matches!(s, Schleier::Direkt(_)) { &mut k.px } else { &mut *zweite });
                    geholt[1] += usize::from(s == Schleier::Rolle);
                    s
                });
                a.zeichnen_ueber(i, k, grund.is_some(), schleier.map(|s| (s, &zweite[..])));
                a.zeichnen(i, soll);
                for y in 0..h {
                    let (ist, soll) = (&k.px[y * kb..][..b], &soll.px[y * kb..][..b]);
                    if let Some(x) = (0..b).find(|&x| ist[x] != soll[x]) {
                        panic!("{:?}, {was}: ({}, {}) ist {:04x} statt {:04x}", k.mass, g.x0 + x as i32, g.y0 + y as i32, ist[x], soll[x]);
                    }
                    let ab = (g.y0 as usize + y) * fb[ziel].gw() + g.x0 as usize;
                    fb[ziel].px[ab..][..b].copy_from_slice(ist);
                }
                rollte.1 += if rollt { (b * h) as i64 } else { 0 };
            }
            // Auch daneben steht alles richtig da
            let (kw, kh) = kachel();
            let schirm = Clip { x0: 0, y0: 0, x1: 640, y1: fenster::hoehe() };
            let kacheln = (0..schirm.y1).step_by(kh as usize).flat_map(|y| (0..640).step_by(kw as usize).map(move |x| (x, y)));
            for (nr, (x0, y0)) in kacheln.enumerate() {
                let r = Clip { x0, y0, x1: x0 + kw, y1: y0 + kh }.schnitt(schirm);
                let (g, gw) = (k.mass.clip(r), fb[ziel].gw());
                // Was ein zeichnendes Programm hält, ist genau das, was schon
                // zu sehen war
                if a.gehalten.contains(&nr) {
                    let zeile = |i: usize, y: i32| &fb[i].px[y as usize * gw + g.x0 as usize..][..(g.x1 - g.x0) as usize];
                    assert!((g.y0..g.y1).all(|y| zeile(ziel, y) == zeile(*gezeigt, y)), "{:?}, {was}: Im Bildspeicher {ziel} blieb bei {g:?} anderes stehen, als zu sehen ist", k.mass);
                    gehalten[usize::from(a.halten.iter().all(|h| h.schnitt(r).leer()))] += 1;
                    continue;
                }
                // (Malt das Programm gerade, wartete dieser Vergleich auf
                // sein Fenster)
                if MALT.load(SeqCst) {
                    continue;
                }
                a.vergleich(r, soll);
                for y in g.y0..g.y1 {
                    let ist = &fb[ziel].px[y as usize * gw + g.x0 as usize..][..(g.x1 - g.x0) as usize];
                    let soll = &soll.px[(y - g.y0) as usize * k.gw()..][..ist.len()];
                    if let Some(x) = (0..ist.len()).find(|&x| ist[x] != soll[x]) {
                        panic!("{:?}, {was}: Im Bildspeicher {ziel} steht bei ({}, {y}) noch {:04x} statt {:04x}", k.mass, g.x0 + x as i32, ist[x], soll[x]);
                    }
                }
            }
        });
        if neu {
            *gezeigt = ziel;
        } else {
            // Leerlauf: die beiden anderen nachziehen, ein Stück weit
            for n in 1..3 {
                let (von, ziel) = (*gezeigt, (*gezeigt + n) % 3);
                for r in schirm.nachziehen(ziel, von, 20_000).to_vec() {
                    let (g, gw) = (fb[von].mass.clip(r), fb[von].gw());
                    let [q, z] = fb.get_disjoint_mut([von, ziel]).unwrap();
                    for y in g.y0 as usize..g.y1 as usize {
                        let zeile = y * gw + g.x0 as usize..y * gw + g.x1 as usize;
                        z.px[zeile.clone()].copy_from_slice(&q.px[zeile]);
                    }
                }
            }
        }
    }
}

#[test]
fn geholt_wie_selbst_gezeichnet() {
    let mut stuecke = 0;
    kern::init(&kern::PC, P);
    handuhr::anhalten();
    // Schlicht: Der Ring deckt alles. Glas: Der Grund darunter ist ein Bild
    let stile = [thema::SCHLICHT, thema::GLAS];
    let masse = [(Mass::FUENF_VIERTEL, 384), (Mass::ZWEI, 360), (Mass::EINS, 360)];
    for (stil, (m, h)) in stile.into_iter().flat_map(|s| masse.map(|m| (s, m))) {
        thema::STIL.store(stil, SeqCst);
        mass::display_setzen(m);
        fenster::bildschirm(640, h);
        let pid = kern::starte_name("liste").unwrap();
        let mut a = Anzeige::neu();
        bis("Die Liste kommt nicht", rollflaeche::zu_rollen);
        let ms = || zeit::nanos() / 1_000_000;
        let mut mitgezogen = 0;
        for lage in 0..4 {
            let slot = sys::fenster_liste()[0].slot;
            // (nach jedem Rollen einen Punkt weiter)
            sys::eingabe::verschieben(slot, 1, 1);
            sys::eingabe::roll_fassen(250, 180, ms());
            let mut gezeigt = 0;
            for i in 0..400 {
                // (kommt das Programm nicht nach, wartet der Finger: Sonst
                // risse er die Liste nachher bis ans Ende)
                let weg = 3 * i.min(gezeigt as i32 + 10);
                sys::eingabe::roll_ziehen((250, 180), (0, weg), i == 0, true, ms());
                sys::eingabe::roll_takt(ms(), true);
                gezeigt += usize::from(rollflaeche::stand().is_some_and(|s| s.zeigt));
                a.bild(&format!("Lage {lage}, Bild {i}"));
                if gezeigt >= 40 {
                    break;
                }
                schritt();
            }
            assert!(gezeigt >= 40, "{m:?}, Lage {lage}: nur {gezeigt} Bilder aus dem Ring");
            // Es rollt weiter, während das Programm ins Fenster malt
            if lage == 0 {
                MALEN.store(true, SeqCst);
                bis("Die Liste malt nicht", || MALT.load(SeqCst));
                let (vorher, mut schnellstes) = (a.geholt[0], Duration::MAX);
                for i in 0..20 {
                    let t = Instant::now();
                    sys::eingabe::roll_ziehen((250, 180), (0, 100 + 2 * i), false, true, ms());
                    a.bild("während das Programm malt");
                    schnellstes = schnellstes.min(t.elapsed());
                    // (wartete sie auf das Programm, wäre es jetzt fertig)
                    assert!(MALT.load(SeqCst), "{m:?}: Die Ausgabe wartet {:?}", t.elapsed());
                    schritt();
                }
                // (jedes Bild zu messen, mässe auf einem vollen Rechner diesen)
                assert!(schnellstes < Duration::from_millis(250), "{m:?}: Die Ausgabe wartet immer {schnellstes:?}");
                assert!(a.geholt[0] > vorher, "{m:?}: nichts gerollt");
                MALEN.store(false, SeqCst);
                bis("Die Liste malt immer noch", || !MALT.load(SeqCst));
            }
            // Mitten im Ausrollen am Titel gefasst: Die Liste steht, und ihr
            // Ring wandert mit dem Fenster. (Ihn dafür erst ins Fensterbild zu
            // setzen, hielt am Waveshare das erste Bild 30 ms auf)
            if lage > 0 {
                let zurueck = rollflaeche::stand().is_some_and(|s| 2 * s.versatz > s.ende);
                sys::eingabe::roll_los((0.0, if zurueck { -1.5 } else { 1.5 }), ms());
                // (bis er da, wo er stehen bliebe, schon alles hat: Fehlt am
                // Rand noch ein Streifen, kommt der erst im Stehen dazu)
                let (r, mut i) = (m.kante(rollflaeche::raster()), 0);
                let vorher = loop {
                    schritt();
                    sys::eingabe::roll_takt(ms(), false);
                    a.bild("Schwung");
                    let s = rollflaeche::stand().filter(|s| s.zeigt && !s.ruht).expect("rollt nicht");
                    i += 1;
                    if i >= 4 && s.frisch && s.versatz % r == 0 {
                        break s;
                    }
                };
                // Am Kopf des Fensters setzt sich der Ring gleich ein; hält
                // ihn ein Finger anderswo an, wandert er mit
                let am_kopf = lage == 2;
                // (Beim letzten Mal hat das Programm sicher noch nichts
                // eingesetzt, sonst kommt es ihm auch einmal zuvor)
                if lage == 3 {
                    STEHEN.store(true, SeqCst);
                    bis("Die Liste steht nicht", || STEHT.load(SeqCst));
                }
                // Oder das Programm setzt ihn schon ein und hat dabei noch
                // einen Streifen in der Hand, wenn der Ring weg ist
                let zu_spaet = am_kopf && m != Mass::EINS;
                if zu_spaet {
                    ZU_SPAET.store(true, SeqCst);
                    sys::eingabe::roll_fassen(620, 66, ms());
                    bis("Die Liste setzt nichts ein", || ZOEGERT.load(SeqCst));
                }
                sys::eingabe::roll_fassen(if am_kopf { 100 } else { 620 }, 66, ms());
                a.bild("angehalten");
                let s = rollflaeche::stand();
                assert!(s.map_or(lage == 1, |s| s.zeigt && s.frisch), "{m:?}, Lage {lage}: {s:?}");
                let da = a.punkte(vorher.sicht);
                if am_kopf {
                    // (Stück für Stück, damit die Anzeige nicht steht)
                    let mut n = 0;
                    while rollflaeche::stand().is_some() {
                        n += 1;
                        assert!(n < 8, "{m:?}: setzt sich nicht ein");
                        sys::eingabe::roll_takt(ms(), true);
                        a.bild("setzt sich ein");
                        assert!(a.punkte(vorher.sicht) == da, "{m:?}: nach Stück {n} steht anderes da");
                    }
                    // (setzt das Programm sie selbst ein, war es schneller)
                    stuecke = stuecke.max(n);
                }
                bis("Die Liste zögert immer noch", || !ZOEGERT.load(SeqCst));
                // So weit gezogen steht sie auf dem Schirm
                let mut dort = 0;
                for i in 1..=8 {
                    // Malt das Programm dabei, steht das Fenster samt Liste,
                    // und nachher springt beides
                    let malt = lage == 3 && (4..7).contains(&i);
                    if MALEN.swap(malt, SeqCst) != malt {
                        bis("Die Liste malt nicht oder immer noch", || MALT.load(SeqCst) == malt);
                    }
                    sys::eingabe::verschieben(slot, 4, 4);
                    sys::eingabe::roll_takt(ms(), false);
                    // (vielleicht hat das Programm schon alles eingesetzt)
                    if i == 1 && !am_kopf {
                        assert!(rollflaeche::stand().is_none_or(|s| s.zeigt), "{m:?}: Der Ring blieb zurück");
                        mitgezogen += usize::from(rollflaeche::stand().is_some());
                    }
                    a.bild(&format!("gezogen, Schritt {i}"));
                    let weg = m.kante(4 * i);
                    let b = (vorher.sicht.x1 - vorher.sicht.x0) as usize;
                    let anders = |weg: i32| -> Vec<(usize, usize)> {
                        let ist = a.punkte(vorher.sicht.verschoben(weg, weg));
                        (0..da.len()).filter(|&i| ist[i] != da[i]).map(|i| (i % b, i / b)).collect()
                    };
                    assert!(!malt || a.schirm.wartet, "{m:?}: Schritt {i} hält nichts");
                    // (setzt es gerade einen Streifen ein, ist es dasselbe)
                    if !a.schirm.wartet || !anders(dort).is_empty() {
                        dort = weg;
                    }
                    let falsch = anders(dort);
                    assert!(falsch.is_empty(), "{m:?}, Stil {stil}, Lage {lage}: nach Schritt {i} steht anderes in der Liste, {} Punkte von {:?} bis {:?}, breit {:?}; hält {}, {:?}", falsch.len(), falsch[0], falsch.last(), falsch.iter().map(|a| a.0).fold((b, 0), |(k, g), x| (k.min(x), g.max(x))), a.schirm.wartet, rollflaeche::stand());
                    schritt();
                }
                STEHEN.store(false, SeqCst);
                sys::eingabe::verschieben(slot, -32, -32);
            }
            sys::eingabe::roll_los((0.0, 0.0), ms());
            let ab = Instant::now();
            while rollflaeche::stand().is_some() {
                assert!(ab.elapsed() < Duration::from_secs(60), "{m:?}: Der Ring bleibt");
                sys::eingabe::roll_takt(ms(), false);
                a.bild("auslaufen");
                schritt();
            }
        }
        assert!(mitgezogen > 0, "{m:?}: Beim Ziehen war der Ring nie mehr da");
        println!("{m:?}, Stil {stil}: {:?} Stücke mit Grund und mit Inhalt geholt, {:?} Kacheln gehalten, {} Punkte je Bild", a.geholt, a.gehalten, a.rollte.1 / a.rollte.0.max(1) as i64);
        assert!(a.geholt[0] > 200 && (a.geholt[1] > 20 || stil != thema::GLAS), "{m:?}, Stil {stil}: {:?}", a.geholt);
        kern::beende(pid);
        bis("Die Liste endet nicht", || kern::liste().is_empty());
    }
    assert!(stuecke > 1, "Am Titel gefasst setzte sich die Liste immer in einem Zug ein");
}
