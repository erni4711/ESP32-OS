//! H6: Schauflächen – die Ausgabe holt eine Seite direkt aus dem Speicher
//! ihres Programms, solange sie sich bewegt. Jedes Bild muss Punkt für Punkt
//! die Seite an ihrer Lage zeigen, auf beiden Achsen, auch wo das Programm nur
//! ein Stück davon hat; und nach der Ruhe gilt wieder das Fenster.

use kern::fenster::Schleier;
use kern::grafik::{Clip, Puffer};
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::schau::{self, Auftrag, Ausschnitt, Vorlage, Zug};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Was die Seite des Programms ist: Grösse, wie viel davon es auf einmal hat
/// (Gerätepunkte), und ob es weitere gibt.
#[derive(Clone, Copy, Debug)]
struct Seite {
    ganz: (i32, i32),
    stueck: (i32, i32),
    weiter: bool,
}

static SEITE: Mutex<Seite> = Mutex::new(Seite { ganz: (1, 1), stueck: (1, 1), weiter: false });
static NR: AtomicI32 = AtomicI32::new(0);
/// So oft zeichnete das Programm ins Fenster, so oft rechnete es ein Stück.
static GEZEICHNET: AtomicU32 = AtomicU32::new(0);
static GERECHNET: AtomicU32 = AtomicU32::new(0);
/// Das Programm soll sein Bild hergeben und eine Weile nichts tun.
static FREIGEBEN: AtomicBool = AtomicBool::new(false);
static ENDE: AtomicBool = AtomicBool::new(false);
/// Ein Stück zu rechnen dauert (das vorige gilt so lange).
static LANGSAM: AtomicBool = AtomicBool::new(false);

/// Bildbereich im Fenster (logisch).
const BEREICH: (i32, i32) = (300, 190);

/// Punkt (x, y) der Seite `nr`: überall anders, damit jede Verschiebung
/// auffällt.
fn punkt(nr: i32, x: i32, y: i32) -> u16 {
    (x.wrapping_mul(0x2F35) ^ y.wrapping_mul(0x1D0B) ^ (nr * 0x5A5A)) as u16 & 0xFFDF
}

struct Programm {
    s: Seite,
    nr: i32,
    v: Option<Vorlage>,
    ab: (i32, i32),
    versatz: (i32, i32),
}

impl Programm {
    fn sicht(&self) -> (i32, i32) {
        let m = mass::display();
        (m.kante(BEREICH.0), m.kante(BEREICH.1))
    }

    /// Das Stück um die Ansicht, weiter nach `wohin`.
    fn rechnen(&mut self, wohin: (i32, i32)) {
        if LANGSAM.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(40));
        }
        self.v = None;
        let (aw, ah) = self.sicht();
        let ab = |von: i32, sicht: i32, n: i32, ganz: i32, w: i32| (von - (n - sicht) * (1 - w) / 2).clamp(0, (ganz - n).max(0));
        self.ab = (ab(self.versatz.0, aw, self.s.stueck.0, self.s.ganz.0, wohin.0), ab(self.versatz.1, ah, self.s.stueck.1, self.s.ganz.1, wohin.1));
        let (b, h) = (self.s.stueck.0.min(self.s.ganz.0), self.s.stueck.1.min(self.s.ganz.1));
        // (breiter als nötig: Der Rest ist nie zu sehen)
        let breit = (b as usize).next_multiple_of(64);
        let mut px = vec![0xF81F; breit * h as usize];
        for y in 0..h {
            for x in 0..b {
                px[y as usize * breit + x as usize] = punkt(self.nr, self.ab.0 + x, self.ab.1 + y);
            }
        }
        self.v = Some(Vorlage::neu(px, breit, h as usize));
        GERECHNET.fetch_add(1, SeqCst);
    }

    fn zeigen(&self) {
        let ((aw, ah), v) = (self.sicht(), self.v.as_ref().unwrap());
        let (gw, gh) = self.s.ganz;
        let drin = |v: i32, ab: i32, sicht: i32, n: i32, ganz: i32| v >= ab && v + sicht.min(ganz) <= ab + n.min(ganz);
        assert!(drin(self.versatz.0, self.ab.0, aw, self.s.stueck.0, gw) && drin(self.versatz.1, self.ab.1, ah, self.s.stueck.1, gh), "{:?} liegt nicht im Stück ab {:?}, {:?}", self.versatz, self.ab, self.s);
        // Rand neben einer kleineren Seite
        let (rx, ry) = (((aw - gw) / 2).max(0), ((ah - gh) / 2).max(0));
        let (b, h) = (gw.min(aw), gh.min(ah));
        sys::malen(|z| {
            fenster::grund_malen(z, (0, 0, BEREICH.0, BEREICH.1), thema::Grundart::Grund);
            z.clip = z.clip.schnitt(Clip { x0: z.ox, y0: z.oy, x1: z.ox + BEREICH.0, y1: z.oy + BEREICH.1 });
            z.geraet(|z, l| {
                schau::rand(z, (l.l(8), l.l(2), l.l(1)), (rx, ry, b, h));
                for y in 0..h {
                    let von = (self.versatz.1 - self.ab.1 + y) as usize * v.masse().0 + (self.versatz.0 - self.ab.0) as usize;
                    z.zeile565(rx, ry + y, &v.px()[von..][..b as usize]);
                }
            });
        });
        let (sw, sh) = (self.s.stueck.0.min(gw), self.s.stueck.1.min(gh));
        let a = Ausschnitt {
            seite: self.nr as u32,
            l: (rx, 0, b, ah),
            ganz: (gw.max(b), gh.max(ah)),
            bild: (self.ab.0, ry + self.ab.1, sw, sh),
            mehr: [self.ab.0 > 0, self.ab.1 > 0, self.ab.0 + sw < gw, self.ab.1 + sh < gh],
            weiter: if self.s.weiter { 30 } else { 0 },
        };
        schau::anmelden(v, a, self.versatz);
        GEZEICHNET.fetch_add(1, SeqCst);
    }

    fn alles(&mut self) {
        sys::neuzeichnen(1);
        sys::fenster(90 << 16 | (BEREICH.0 as u32 + 9), 60 << 16 | (BEREICH.1 as u32 + 40), 0x33_F0F0F0, 0, Some("Seite"));
        self.zeigen();
        sys::neuzeichnen(2);
    }
}

fn seite() {
    let s = *SEITE.lock().unwrap();
    let mut p = Programm { s, nr: 0, v: None, ab: (0, 0), versatz: (0, 0) };
    p.rechnen((0, 0));
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            p.alles();
        }
        if ENDE.load(SeqCst) {
            return;
        }
        if FREIGEBEN.swap(false, SeqCst) {
            if let Some(l) = p.v.as_ref().unwrap().abmelden() {
                p.versatz = l;
            }
            p.v = None;
            std::thread::sleep(Duration::from_millis(100));
            p.rechnen((0, 0));
            p.alles();
        }
        let mut neu = false;
        loop {
            match schau::auftrag() {
                Auftrag::Nichts => break,
                Auftrag::Stand(l) => (p.versatz, neu) = (l, true),
                Auftrag::Nachladen(l, wohin) => {
                    p.versatz = l;
                    p.rechnen(wohin);
                    neu = true;
                }
                Auftrag::Weiter(r) => {
                    p.nr += r;
                    NR.store(p.nr, SeqCst);
                    p.versatz = (0, if r < 0 { (p.s.ganz.1 - p.sicht().1).max(0) } else { 0 });
                    p.rechnen((0, 0));
                    p.alles();
                }
            }
        }
        if neu {
            sys::neuzeichnen(3);
            p.zeigen();
            sys::neuzeichnen(2);
        }
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "seite", heap_kb: 8192, bild_kb: 0, stapel_kb: 128, start: seite }];

/// Drei Bildspeicher im Wechsel, wie am Board.
struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: Vec<Puffer>,
    gezeigt: usize,
    k: Puffer,
    /// Stücke direkt aus der Vorlage
    direkt: usize,
    stuecke: usize,
}

impl Anzeige {
    fn neu() -> Anzeige {
        let (kw, kh) = kachel();
        let bild = || Puffer::fuer_display(640, fenster::hoehe() as usize, 0);
        Anzeige { schirm: Kachelschirm::default(), fb: vec![bild(), bild(), bild()], gezeigt: 0, k: Puffer::fuer_display(kw as usize, kh as usize, 0), direkt: 0, stuecke: 0 }
    }

    fn schritt(&mut self) -> bool {
        let ziel = (self.gezeigt + 1) % 3;
        let Anzeige { schirm, fb, gezeigt, k, direkt, stuecke } = self;
        let neu = schirm.aktualisieren(ziel, &mut |a| {
            let gw = fb[0].gw();
            for r in a.halten {
                let g = k.mass.clip(*r);
                for y in g.y0 as usize..g.y1 as usize {
                    let r = y * gw + g.x0 as usize..y * gw + g.x1 as usize;
                    let zeile = fb[*gezeigt].px[r.clone()].to_vec();
                    fb[ziel].px[r].copy_from_slice(&zeile);
                }
            }
            for i in 0..a.anzahl() {
                let g = k.mass.clip(a.stueck(i));
                let (b, kb) = ((g.x1 - g.x0) as usize, k.gw());
                k.px.fill(0xF81F);
                let holen = |q: kern::fenster::Grund, ziel: &mut [u16]| {
                    for y in 0..q.masse.1 {
                        // SAFETY: Die Bilder gelten, solange die Ausgabe läuft.
                        let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), q.masse.0) };
                        ziel[(q.nach.1 + y) * kb + q.nach.0..][..q.masse.0].copy_from_slice(zeile);
                    }
                };
                *stuecke += 1;
                let grund = a.grund(i);
                if let Some(q) = grund {
                    holen(q, &mut k.px);
                    *direkt += usize::from(q.b % 64 == 0 && q.b != gw);
                }
                let mut zweite = vec![0x07E0; k.px.len()];
                let schleier = a.schleier(i).map(|(s, q)| {
                    holen(q, if matches!(s, Schleier::Direkt(_)) { &mut k.px } else { &mut zweite });
                    (s, &zweite[..])
                });
                a.zeichnen_ueber(i, k, grund.is_some(), schleier);
                for y in 0..(g.y1 - g.y0) as usize {
                    let von = (g.y0 as usize + y) * gw + g.x0 as usize;
                    fb[ziel].px[von..von + b].copy_from_slice(&k.px[y * kb..][..b]);
                }
            }
        });
        if neu {
            self.gezeigt = ziel;
        }
        neu
    }

    fn bild(&self) -> &Puffer {
        &self.fb[self.gezeigt]
    }
}

struct Lauf {
    a: Anzeige,
    t: u64,
    s: Seite,
    was: String,
    /// verglichene Bilder, davon aus der Vorlage
    bilder: (usize, usize),
}

impl Lauf {
    fn schritt(&mut self, wischt: bool) {
        self.t += 16;
        sys::eingabe::roll_takt(self.t, wischt);
        self.a.schritt();
        self.pruefen();
        std::thread::sleep(Duration::from_millis(1));
    }

    /// Steht die Seite dort, wo der Kern sagt?
    fn pruefen(&mut self) {
        for versuch in 0..200 {
            let (vorher, nr) = (schau::stand(), NR.load(SeqCst));
            let neu = self.a.schritt();
            if neu || vorher != schau::stand() || nr != NR.load(SeqCst) {
                // das Programm hat eben etwas geändert: Bild und Stand
                // müssen zusammengehören
                continue;
            }
            let Some(s) = vorher else { return };
            let Some(f) = self.falsch(&s, nr) else {
                self.bilder.0 += 1;
                self.bilder.1 += usize::from(s.zeigt);
                return;
            };
            // Zeichnet das Programm gerade ins Fenster, bleibt das vorige Bild
            // stehen, bis es fertig ist (am Rand der Sicht auch in Bewegung)
            assert!((!s.zeigt || self.a.schirm.wartet) && versuch < 199, "{}: {f}, Seite {nr}, {s:?}", self.was);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn falsch(&self, s: &schau::Stand, nr: i32) -> Option<String> {
        let (p, (gw, gh)) = (self.a.bild(), self.s.ganz);
        let ry = ((s.sicht.y1 - s.sicht.y0 - gh) / 2).max(0);
        // (die nächste Seite rechnet das Programm erst: so lange steht noch
        // ganz die alte da)
        let mut nummern = vec![nr - 1, nr, nr + 1];
        // (die runden Ecken des Fensters unten gehören nicht dazu)
        for y in 0..s.sicht.y1 - s.sicht.y0 - 40 {
            for x in 0..s.sicht.x1 - s.sicht.x0 {
                let (sx, sy) = (x + s.versatz.0, y + s.versatz.1 - ry);
                if (0..gw).contains(&sx) && (0..gh).contains(&sy) {
                    let ist = p.px[(y + s.sicht.y0) as usize * p.gw() + (x + s.sicht.x0) as usize];
                    if nummern.len() > 1 {
                        nummern.retain(|&n| punkt(n, sx, sy) == ist);
                    }
                    let soll = nummern.first().map(|&n| punkt(n, sx, sy));
                    if soll != Some(ist) {
                        return Some(format!("Punkt ({x}, {y}) der Sicht ist {ist:04x} statt {soll:04x?}"));
                    }
                }
            }
        }
        None
    }

    /// Wischen um `weg` in `n` Schritten; losgelassen mit dem Tempo `v`.
    fn wischen(&mut self, weg: (i32, i32), n: i32, v: Option<(f32, f32)>) -> Zug {
        sys::eingabe::roll_fassen(200, 150, self.t);
        let mut zug = Zug::Nichts;
        for i in 1..=n {
            zug = sys::eingabe::roll_ziehen((200, 150), (weg.0 * i / n, weg.1 * i / n), i == 1, true, self.t);
            self.schritt(true);
        }
        if let Some(v) = v {
            sys::eingabe::roll_los(v, self.t);
        }
        zug
    }

    fn ruhe(&mut self) {
        let ab = Instant::now();
        while schau::stand().is_some() {
            assert!(ab.elapsed() < Duration::from_secs(20), "{}: kommt nicht zur Ruhe, {:?}", self.was, schau::stand());
            self.schritt(false);
        }
        while self.a.schritt() {
            assert!(ab.elapsed() < Duration::from_secs(20), "{}: Die Ausgabe hört nicht auf", self.was);
        }
        // genau das, was ein frisch gezeichnetes Fenster zeigt
        let ist = self.a.bild().px.clone();
        let vorher = GEZEICHNET.load(SeqCst);
        sys::alle_neu_zeichnen();
        while GEZEICHNET.load(SeqCst) == vorher {
            assert!(ab.elapsed() < Duration::from_secs(20), "{}: Das Programm zeichnet nicht mehr", self.was);
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..20 {
            self.a.schritt();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(ist == self.a.bild().px, "{}: nach der Ruhe anders als frisch gezeichnet", self.was);
    }
}

#[test]
fn die_seite_haengt_am_finger() {
    kern::init(&kern::PC, P);
    fenster::BEWEGUNG.store(false, SeqCst);
    let laeufe: [(Mass, i32, &[u8]); 3] = [(Mass::ZWEI, 360, &[thema::GLAS, thema::OLDSCHOOL]), (Mass::FUENF_VIERTEL, 384, &[thema::GLAS, thema::SCHLICHT]), (Mass::EINS, 360, &[thema::SCHLICHT])];
    for (m, h, stile) in laeufe {
        for &stil in stile {
            thema::STIL.store(stil, SeqCst);
            mass::display_setzen(m);
            fenster::bildschirm(640, h);
            let k = |v: i32| m.kante(v);
            let (aw, ah) = (k(BEREICH.0), k(BEREICH.1));
            let gross = Seite { ganz: (aw + k(373), ah + k(410)), stueck: (i32::MAX / 4, i32::MAX / 4), weiter: false };
            let faelle = [
                ("ganze Seite", gross),
                ("Stück", Seite { stueck: (aw + k(60), ah + k(80)), ..gross }),
                ("schmal", Seite { ganz: (aw - 35, ah + k(300)), weiter: true, ..gross }),
                ("klein", Seite { ganz: (aw - 34, ah - 51), weiter: true, ..gross }),
            ];
            for (name, s) in faelle {
                let was = format!("{name}, {m:?}, Stil {stil}");
                *SEITE.lock().unwrap() = Seite { stueck: (s.stueck.0.min(s.ganz.0), s.stueck.1.min(s.ganz.1)), ..s };
                (NR.store(0, SeqCst), ENDE.store(false, SeqCst));
                kern::starte_name("seite").unwrap();
                let mut l = Lauf { a: Anzeige::neu(), t: 1000, s, was, bilder: (0, 0) };
                let bis = Instant::now() + Duration::from_secs(20);
                while !schau::zu_schieben() {
                    assert!(Instant::now() < bis, "{}: kommt nicht", l.was);
                    std::thread::sleep(Duration::from_millis(2));
                }
                while l.a.schritt() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if name == "Stück" {
                    // Quer geht es nicht weiter, und oben ist er ein wenig über
                    // den Anfang hinaus: Er springt zurück, bevor das Programm
                    // das nächste Stück rechnet
                    LANGSAM.store(true, SeqCst);
                    let gerechnet = GERECHNET.load(SeqCst);
                    l.wischen((90, -2), 20, Some((0.0, 0.0)));
                    l.ruhe();
                    assert!(GERECHNET.load(SeqCst) > gerechnet, "{}: kein neues Stück", l.was);
                    LANGSAM.store(false, SeqCst);
                }
                let quer = s.ganz.0 > aw;
                (l.a.direkt, l.a.stuecke) = (0, 0);
                let vorher = GEZEICHNET.load(SeqCst);
                // schräg ziehen, ohne Schwung loslassen
                let zug = l.wischen((70, 90), 30, Some((0.0, 0.0)));
                assert_eq!(zug, if quer { Zug::Beide } else { Zug::Hoch }, "{}", l.was);
                if name == "ganze Seite" {
                    assert_eq!(GEZEICHNET.load(SeqCst), vorher, "{}: Das Programm musste zeichnen", l.was);
                    assert!(l.a.direkt * 2 > l.a.stuecke, "{}: nur {} von {} Stücken direkt", l.was, l.a.direkt, l.a.stuecke);
                }
                l.ruhe();
                // Schwung, unterwegs auffangen, zurück über den Anfang hinaus
                l.wischen((40, 60), 6, Some((0.9, 1.4)));
                for _ in 0..12 {
                    l.schritt(false);
                }
                l.wischen((-20, -30), 5, Some((-1.5, -2.5)));
                l.ruhe();
                // Das Programm braucht den Speicher, während der Finger zieht
                l.wischen((30, 44), 8, None);
                let gerechnet = GERECHNET.load(SeqCst);
                FREIGEBEN.store(true, SeqCst);
                for i in 0..400 {
                    sys::eingabe::roll_ziehen((200, 150), (30, 44 + i % 40), false, true, l.t);
                    l.schritt(true);
                    if GERECHNET.load(SeqCst) > gerechnet && i > 60 {
                        break;
                    }
                }
                sys::eingabe::roll_los((0.0, 0.0), l.t);
                l.ruhe();
                if s.weiter {
                    // bis ans Ende, dann darüber hinaus
                    for _ in 0..12 {
                        l.wischen((0, 150), 6, Some((0.0, 3.0)));
                        for _ in 0..60 {
                            l.schritt(false);
                        }
                    }
                    l.ruhe();
                    assert!(NR.load(SeqCst) > 0, "{}: keine nächste Seite", l.was);
                    let nr = NR.load(SeqCst);
                    l.wischen((0, -160), 6, Some((0.0, 0.0)));
                    l.ruhe();
                    if name == "klein" {
                        assert_eq!(NR.load(SeqCst), nr - 1, "{}: keine vorige Seite", l.was);
                    }
                }
                // Das Programm endet mitten im Schwung
                l.wischen((0, 60), 6, Some((0.0, 1.5)));
                l.schritt(false);
                ENDE.store(true, SeqCst);
                let ab = Instant::now();
                while !kern::liste().iter().all(|p| p.name != "seite") || schau::stand().is_some() {
                    assert!(ab.elapsed() < Duration::from_secs(10), "{}: endet nicht", l.was);
                    l.t += 16;
                    sys::eingabe::roll_takt(l.t, false);
                    l.a.schritt();
                }
                l.a.schritt();
                println!("{}: {} Bilder verglichen, {} direkt aus der Seite; {} von {} Stücken", l.was, l.bilder.0, l.bilder.1, l.a.direkt, l.a.stuecke);
                assert!(l.bilder.1 >= 30, "{}: {:?}", l.was, l.bilder);
            }
        }
    }
}
