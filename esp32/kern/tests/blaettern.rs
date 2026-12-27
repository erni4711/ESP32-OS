//! Blättern am Finger (`kern::blaettern`): Die Seite wandert mit ihm, die
//! nächste kommt daneben nach, sobald das Programm sie gezeichnet hat.
//! Geprüft wird jedes Bild Punkt für Punkt gegen die ruhenden Seiten, in
//! Kacheln ausgegeben wie am Board: nichts flackert, nichts bleibt stehen.
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst};
use kern::blaettern;
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::sys::{self, eingabe};
use kern::fenster::{Grund, Schleier};
use kern::{KernAlloc, ProgrammEintrag, fenster, thema};
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// So lange braucht eine Seite (ms).
static DAUER: AtomicU32 = AtomicU32::new(0);
/// Diese Seite soll das Programm zeigen (−1: seine; [`LEER`]: gar nichts).
static ZEIGEN: AtomicI32 = AtomicI32::new(-1);
/// Auf den Seiten liegt ein Bogen.
static BOGEN: AtomicBool = AtomicBool::new(false);
static ZEILE: AtomicI32 = AtomicI32::new(0);
static SEITE: AtomicI32 = AtomicI32::new(0);
const LETZTE: i32 = 4;
const LEER: i32 = 99;

fn blaetter() {
    let mut seite = 0;
    sys::maske(0x27);
    let zeichnen = |seite: i32| {
        sys::neuzeichnen(1);
        let titel = if seite == LEER { "Leer".into() } else { format!("Seite {seite}") };
        sys::fenster(20 << 16 | 599, 10 << 16 | 299, 0x33_F0F0F0, 0, Some(&titel));
        std::thread::sleep(Duration::from_millis(u64::from(DAUER.load(SeqCst))));
        if seite != LEER {
            if BOGEN.load(SeqCst) {
                // (sogar in der Farbe des Fensters: Er wandert trotzdem)
                sys::rechteck(30 << 16 | 530, 50 << 16 | 180, if seite % 2 == 0 { thema::farben().grund } else { 0xE8E0D0 });
            }
            for i in 0..8u32 {
                let hoch = 40 + 13 * ((i + seite as u32 * 3) % 7);
                sys::rechteck((20 + 70 * i) << 16 | 50, 70 << 16 | hoch, 0x1F3355 * (seite as u32 + 1) ^ 0x070B0D * i);
            }
        }
        // (auf jeder Seite anders, bis in die Ecken neben der Sicht)
        sys::rechteck(589, 236 << 16 | 11, 0x305070 + 0x101010 * seite as u32);
        sys::knopf(20 << 16 | 79, 5 << 16 | 35, 7, 0xCCCCCC);
        sys::knopf(120 << 16 | 79, 5 << 16 | 35, 8, 0xCCCCCC);
        blaettern::anmelden((0, 50, 590, 180), seite > 0, seite < LETZTE, None);
        if BOGEN.load(SeqCst) {
            let k = mass::display();
            blaettern::bogen((k.kante(30), 0, k.kante(560) - k.kante(30), k.kante(180)), Some(0xFFFFFF));
        }
        SEITE.store(seite, SeqCst);
        sys::neuzeichnen(2);
    };
    loop {
        let mut neu = seite;
        match sys::warte_ereignis() {
            1 => {
                let z = ZEIGEN.swap(-1, SeqCst);
                if z >= 0 {
                    seite = z;
                }
                zeichnen(seite);
                neu = seite;
            }
            3 => match sys::knopf_id() >> 8 {
                1 => return,
                id => {
                    let d = if id == 7 { 1 } else { -1 };
                    if (0..=LETZTE).contains(&(seite + d)) && blaettern::selbst(d) {
                        neu = seite + d;
                    }
                }
            },
            6 => neu = seite + blaettern::auftrag(),
            _ => {}
        }
        if neu != seite {
            assert!((0..=LETZTE).contains(&neu), "bestellt: Seite {neu}");
            seite = neu;
            zeichnen(seite);
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "blaetter", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: blaetter }];

/// Drei Bildspeicher im Wechsel, in Kacheln gefüllt wie am Board, mit
/// demselben Weg für fertige Bilder (dort kopiert sie der 2D-DMA).
struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: Vec<Puffer>,
    kachel: Puffer,
    /// Daneben: das Stück der Seite, die wandert
    zweite: Puffer,
    /// Dieselbe Kachel, alles selbst gezeichnet
    soll: Puffer,
    /// So viele Stücke einer Seite kamen geholt.
    seiten: u32,
    gezeigt: usize,
    /// Stand im letzten Bild irgendwo noch das alte, weil ein Programm sein
    /// Fenster gerade gesperrt hielt?
    gehalten: bool,
    t: u64,
}

impl Anzeige {
    fn neu() -> Anzeige {
        let (kw, kh) = kachel();
        let bild = || Puffer::fuer_display(640, fenster::hoehe() as usize, 0);
        let k = || Puffer::fuer_display(kw as usize, kh as usize, 0);
        Anzeige { schirm: Kachelschirm::default(), fb: vec![bild(), bild(), bild()], kachel: k(), zweite: k(), soll: k(), seiten: 0, gezeigt: 0, gehalten: false, t: 1000 }
    }

    /// Ein Bild; true, wenn sich etwas geändert hat.
    fn bild(&mut self) -> bool {
        let ziel = (self.gezeigt + 1) % 3;
        let (kachel, soll, fb, gezeigt) = (&mut self.kachel, &mut self.soll, &mut self.fb, self.gezeigt);
        let (zweite, seiten) = (&mut self.zweite, &mut self.seiten);
        let holen = |q: Grund, ziel: &mut [u16], kb: usize| {
            for y in 0..q.masse.1 {
                // SAFETY: Die Bilder gelten, solange die Ausgabe läuft.
                let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), q.masse.0) };
                ziel[(q.nach.1 + y) * kb + q.nach.0..][..q.masse.0].copy_from_slice(zeile);
            }
        };
        let mut gehalten = false;
        let neu = self.schirm.aktualisieren(ziel, &mut |a| {
            let m = kachel.mass;
            gehalten = a.halten.iter().any(|r| !r.leer());
            for r in a.halten {
                let g = m.clip(*r);
                for y in g.y0 as usize..g.y1 as usize {
                    let (von, bis) = (y * fb[0].gw() + g.x0 as usize, y * fb[0].gw() + g.x1 as usize);
                    let zeile = fb[gezeigt].px[von..bis].to_vec();
                    fb[ziel].px[von..bis].copy_from_slice(&zeile);
                }
            }
            for i in 0..a.anzahl() {
                let g = m.clip(a.stueck(i));
                let (kb, b, gw) = (kachel.gw(), (g.x1 - g.x0) as usize, fb[ziel].gw());
                // (Farben, die es sonst nicht gibt: verraten jedes Loch)
                kachel.px.fill(0xF81F);
                soll.px.fill(0x07E0);
                let grund = a.grund(i);
                if let Some(q) = grund {
                    holen(q, &mut kachel.px, kb);
                }
                zweite.px.fill(0x07FF);
                let seite = a.schleier(i).filter(|(s, _)| matches!(s, Schleier::Seite(_))).map(|(s, q)| {
                    holen(q, &mut zweite.px, kb);
                    *seiten += 1;
                    (s, &zweite.px[..s.punkte(&q, kb)])
                });
                a.zeichnen_ueber(i, kachel, grund.is_some(), seite);
                a.zeichnen(i, soll);
                for y in 0..(g.y1 - g.y0) as usize {
                    let von = (g.y0 as usize + y) * gw + g.x0 as usize;
                    let zeile = &kachel.px[y * kb..y * kb + b];
                    assert!(*zeile == soll.px[y * kb..y * kb + b], "{:?}: Reihe {y} ab ({}, {}) mit geholtem Grund anders", kachel.mass, g.x0, g.y0);
                    fb[ziel].px[von..von + b].copy_from_slice(zeile);
                }
            }
        });
        if neu {
            self.gezeigt = ziel;
        }
        self.gehalten = gehalten;
        neu
    }

    /// 16 ms weiter, mit oder ohne Finger.
    fn takt(&mut self, zieht: bool) -> bool {
        self.t += 16;
        eingabe::blatt_takt(self.t, zieht);
        let mut neu = self.bild();
        // (Unterbricht der PC das Programm, während es sein Bild hält, kommt
        // die Bewegung ein Bild später. Ob es ruckelt, prüfen
        // desktop/tests/blaettern.rs und die Messung am Board.)
        for _ in 0..50 {
            if neu && !self.gehalten || !zieht {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
            neu |= self.bild();
        }
        std::thread::sleep(Duration::from_millis(6));
        neu
    }

    /// Bilder, bis sich nichts mehr bewegt.
    fn ruhe(&mut self) -> Puffer {
        let (mut still, mut n) = (0, 0);
        while still < 25 || blaettern::lage().is_some() {
            still = if self.takt(false) { 0 } else { still + 1 };
            n += 1;
            assert!(n < 2000, "kommt nicht zur Ruhe");
        }
        self.jetzt().clone()
    }

    fn jetzt(&self) -> &Puffer {
        &self.fb[self.gezeigt]
    }
}

fn kanal(c: u16) -> [i32; 3] {
    [i32::from(c >> 11), i32::from(c >> 5 & 63), i32::from(c & 31)]
}

/// Liegt `c` zwischen `a` und `b` (eine Stufe Rundung)?
fn dazwischen(c: u16, a: u16, b: u16) -> bool {
    kanal(c).iter().zip(kanal(a)).zip(kanal(b)).all(|((&c, a), b)| (a.min(b) - 1..=a.max(b) + 1).contains(&c))
}

/// Die ruhenden Seiten, an letzter Stelle das leere Fenster.
struct Vorlage {
    seiten: Vec<Puffer>,
    leer: Puffer,
}

static FALSCH: std::sync::Mutex<Vec<(i32, i32, bool, bool)>> = std::sync::Mutex::new(Vec::new());

impl Vorlage {
    /// Prüft das Bild `p`, während von der Seite `von` aus um `d`
    /// Gerätepunkte geblättert ist: Die Seite `da` (die alte) muss überall
    /// genau so stehen, die andere darf noch fehlen. Liefert, wie viele Punkte
    /// der anderen schon stimmen und wie viele es wären.
    fn pruefen(&self, p: &Puffer, von: i32, was: &str) -> (usize, usize) {
        let Some((v, d)) = blaettern::lage() else { return (0, 0) };
        let m = p.mass;
        let (b, gw, kante) = (v.x1 - v.x0, p.gw() as i32, m.kante(13));
        let bogen = BOGEN.load(SeqCst).then(|| (m.kante(30), m.kante(560)));
        let weite = b + if bogen.is_some() { m.kante(16) } else { 0 };
        let (mut da, mut alle) = (0, 0);
        let andere = &self.seiten[(von + d.signum()).clamp(0, LETZTE) as usize];
        // (jedes Bild andere Zeilen: ohne Optimierung dauerte es sonst Minuten)
        let ab = ZEILE.fetch_add(3, SeqCst) % 8;
        for y in (ab..p.gh() as i32).step_by(8) {
            for x in 0..gw {
                let i = (y * gw + x) as usize;
                let c = p.px[i];
                if y < v.y0 || y >= v.y1 || x < v.x0 || x >= v.x1 {
                    // (der Titel geht über)
                    assert!(dazwischen(c, self.seiten[von as usize].px[i], andere.px[i]), "{was}: ({x}, {y}) neben der Sicht bei {d}");
                    continue;
                }
                let u = x - v.x0;
                let k = (u + d).div_euclid(weite);
                let stelle = u + d - k * weite;
                // Was auf der Seite mehr ist als Grund, wandert; das Glas
                // darunter bleibt stehen
                let (hier, dort) = (self.leer.px[i], (y * gw + v.x0 + stelle.min(b - 1)) as usize);
                let papier = bogen.is_some_and(|r| (r.0..r.1).contains(&stelle));
                let soll = |q: &Puffer| if q.px[dort] == self.leer.px[dort] && !papier { hier } else { q.px[dort] };
                let am_rand = u.min(b - 1 - u) < kante;
                match k {
                    _ if stelle >= b => assert_eq!(c, hier, "{was}: ({x}, {y}) zwischen den Seiten bei {d}"),
                    0 => {
                        let soll = soll(&self.seiten[von as usize]);
                        if !(c == soll || am_rand && dazwischen(c, soll, hier)) {
                            FALSCH.lock().unwrap().push((x, y, c == self.seiten[von as usize].px[i], c == hier));
                        }
                    }
                    k if (0..=LETZTE).contains(&(von + k)) => {
                        let soll = soll(&self.seiten[(von + k) as usize]);
                        assert!(dazwischen(c, soll, if papier && !am_rand { 0xFFFF } else { hier }) || papier && am_rand, "{was}: ({x}, {y}) in der neuen Seite bei {d}: {c:04x}, Seite {soll:04x}, Grund {hier:04x}");
                        if soll != hier && !am_rand {
                            alle += 1;
                            da += usize::from(c == soll);
                        }
                    }
                    _ => assert_eq!(c, hier, "{was}: ({x}, {y}) hinter dem letzten Blatt bei {d}"),
                }
            }
        }
        let f = std::mem::take(&mut *FALSCH.lock().unwrap());
        if !f.is_empty() {
            let (x0, x1) = (f.iter().map(|f| f.0).min().unwrap(), f.iter().map(|f| f.0).max().unwrap());
            let (y0, y1) = (f.iter().map(|f| f.1).min().unwrap(), f.iter().map(|f| f.1).max().unwrap());
            panic!("{was}: d {d}, {} Punkte falsch ({x0}..{x1}, {y0}..{y1}), davon unbewegt {}, Grund {}; Sicht {v:?}", f.len(), f.iter().filter(|f| f.2).count(), f.iter().filter(|f| f.3).count());
        }
        (da, alle)
    }

    fn ruht(&self, p: &Puffer, seite: i32, was: &str) {
        assert_eq!(SEITE.load(SeqCst), seite, "{was}: Seite des Programms");
        let q = &self.seiten[seite as usize];
        let anders = p.px.iter().zip(&q.px).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % p.gw(), i / p.gw()));
        let v: Vec<_> = anders.collect();
        assert!(v.is_empty(), "{was}: {} Punkte anders als die ruhende Seite {seite}, von {:?} bis {:?}", v.len(), v.first(), v.last());
    }
}

/// Alles hinter dem Fenster und die Seiten in Ruhe.
fn aufbauen(a: &mut Anzeige, pid: u32) -> Vorlage {
    let mut seite = |nr: i32| {
        // (die runden Ecken des Rahmens mischen sich mit dem, was von ihm
        // schon da ist: erst nach einigen Malen bleiben sie gleich)
        for _ in 0..12 {
            ZEIGEN.store(nr, SeqCst);
            // (zeichnet es gerade noch, geht der Wunsch darin auf)
            while ZEIGEN.load(SeqCst) >= 0 {
                fenster::neu_zeichnen(pid);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        std::thread::sleep(Duration::from_millis(30));
        a.ruhe()
    };
    let leer = seite(LEER);
    let seiten = (0..=LETZTE).map(&mut seite).collect();
    seite(0);
    Vorlage { seiten, leer }
}

/// Der Finger setzt auf: Das Programm sucht, was auf seiner Seite liegt.
fn aufsetzen((x, y): (i32, i32)) {
    eingabe::blatt_fassen(x, y);
    std::thread::sleep(Duration::from_millis(60));
}

#[test]
fn seiten_wandern_mit_dem_finger() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::GLAS, SeqCst);
    fenster::BEWEGUNG.store(true, SeqCst);
    for (m, h) in [(Mass::FUENF_VIERTEL, 384), (Mass::ZWEI, 360), (Mass::EINS, 360)] {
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
        BOGEN.store(false, SeqCst);
        let pid = kern::starte_name("blaetter").unwrap();
        std::thread::sleep(Duration::from_millis(60));
        let start = (400, 150);
        let ohne = aufbauen(&mut a, pid);
        BOGEN.store(true, SeqCst);
        let mit = aufbauen(&mut a, pid);
        for (dauer, bogen) in [(0, false), (25, false), (120, false), (25, true), (120, true)] {
            DAUER.store(dauer, SeqCst);
            // Ab der dritten Runde liegt das Glas des Schirms fertig bereit
            assert_eq!(kern::glasbild::bereit(), bogen);
            while dauer == 120 && kern::glasbild::weiter() {}
            let was = |s: &str| format!("{m:?}, {dauer} ms je Seite{}, {s}", if bogen { " mit Bogen" } else { "" });
            let v = if bogen { &mit } else { &ohne };
            if BOGEN.swap(bogen, SeqCst) != bogen {
                fenster::neu_zeichnen(pid);
                std::thread::sleep(Duration::from_millis(30 + u64::from(dauer)));
            }
            v.ruht(&a.ruhe(), 0, &was("vorher"));
            // Langsam nach links bis über die Hälfte: weiter
            let mut stand = 0;
            aufsetzen(start);
            for i in 1..=30 {
                assert!(eingabe::blatt_ziehen(start, -11 * i, a.t), "{}", was("greift"));
                let neu = a.takt(true);
                assert!(neu, "{}", was("nichts bewegt sich"));
                let (da, alle) = v.pruefen(a.jetzt(), 0, &was("ziehen"));
                let anteil = da * 100 / alle.max(1);
                assert!(anteil + 8 >= stand, "{}: {anteil} % nach {stand} %", was("die neue Seite verschwindet wieder"));
                stand = anteil;
            }
            assert!(stand >= 95, "{}: {stand} %", was("die neue Seite steht nicht"));
            assert!(core::mem::take(&mut a.seiten) > 100, "{}", was("die Seiten kommen nicht geholt"));
            eingabe::blatt_los(0.0, a.t);
            while blaettern::lage().is_some() {
                a.takt(false);
                v.pruefen(a.jetzt(), 0, &was("weiter"));
            }
            v.ruht(&a.ruhe(), 1, &was("weiter"));
            // Kurz angezogen: federt zurück
            aufsetzen(start);
            for i in 1..=6 {
                assert!(eingabe::blatt_ziehen(start, 14 * i, a.t));
                a.takt(true);
                v.pruefen(a.jetzt(), 1, &was("anziehen"));
            }
            eingabe::blatt_los(0.0, a.t);
            v.ruht(&a.ruhe(), 1, &was("zurückgefedert"));
            // Schnippen: ein kurzer Weg genügt
            aufsetzen(start);
            for i in 1..=4 {
                assert!(eingabe::blatt_ziehen(start, 14 * i, a.t));
                a.takt(true);
            }
            eingabe::blatt_los(0.9, a.t);
            v.ruht(&a.ruhe(), 0, &was("geschnippt"));
            // Vor der ersten Seite ist nichts: Es gibt nach und kommt zurück
            aufsetzen(start);
            for i in 1..=20 {
                assert!(eingabe::blatt_ziehen(start, 12 * i, a.t));
                a.takt(true);
                v.pruefen(a.jetzt(), 0, &was("Gummi"));
            }
            let (sicht, d) = blaettern::lage().unwrap();
            let weg = m.kante(12 * 20);
            assert!(d < 0 && -d < weg * 6 / 10 && -d > weg / 4, "{}: {d} von {weg} in {sicht:?}", was("Gummi"));
            eingabe::blatt_los(0.9, a.t);
            v.ruht(&a.ruhe(), 0, &was("Gummi"));
            // Der Knopf „weiter“, und noch einmal, ehe es steht
            for (id, pause) in [(7, 60), (7, 3), (8, 40), (8, 60)] {
                assert!(fenster::knopf_druecken("blaetter", id));
                for _ in 0..pause {
                    a.takt(false);
                }
            }
            v.ruht(&a.ruhe(), 0, &was("Knöpfe"));
            eprintln!("{} in Ordnung", was("alles"));
        }
        // Rasch hin und her, mitten in der Bewegung wieder gegriffen
        let mut zufall = 12345u32;
        let mut wurf = |n: u32| {
            zufall = zufall.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (zufall >> 16 & 0x7FFF) % n.max(1)
        };
        for runde in 0..40 {
            DAUER.store([0, 10, 40, 90][wurf(4) as usize % 4], SeqCst);
            let vor = wurf(100) % 100 < 55;
            eingabe::blatt_fassen(start.0, start.1);
            if wurf(2) == 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            for i in 1..=(3 + wurf(12) as i32 % 12) {
                eingabe::blatt_ziehen(start, (if vor { -17 } else { 17 }) * i, a.t);
                a.takt(true);
            }
            let v = [0.0, 0.5, 1.5][wurf(3) as usize % 3];
            eingabe::blatt_los(if vor { -v } else { v }, a.t);
            for _ in 0..wurf(20) % 20 {
                a.takt(false);
            }
            if runde % 5 == 4 {
                fenster::neu_zeichnen(pid);
            }
        }
        DAUER.store(0, SeqCst);
        let ende = a.ruhe();
        mit.ruht(&ende, SEITE.load(SeqCst), &format!("{m:?}, hin und her"));
        assert!(blaettern::GEBLAETTERT.load(SeqCst) > 10);
        kern::beende(pid);
        std::thread::sleep(Duration::from_millis(100));
        a.ruhe();
    }
}
