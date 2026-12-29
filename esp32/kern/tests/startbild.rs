//! Startbild: Malt ein Programm nach Funktion 0 noch lange, erscheint sein
//! leeres Fenster schon, und der Inhalt blendet hinein, sobald er fertig ist.
//! Ist er schnell da, kommt alles in einem Zug. Halb Gemaltes ist nie zu
//! sehen, und in jedem Bild steht auf dem ganzen Schirm, was dorthin gehört.
use kern::fenster::{self, BEWEGUNG};
use kern::grafik::{Clip, Puffer, von565};
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, sys, thema};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const GRUND: u32 = 0xF0_F0F0;
const HALB: u32 = 0x00_F800;
const INHALT: u32 = 0xF8_0000;
/// Hier wird nachgesehen (logische Punkte, im Inhalt aller Fenster).
const STELLE: (i32, i32) = (300, 170);

/// So lange malt das nächste Programm (ms).
static MALT_MS: AtomicU32 = AtomicU32::new(0);
/// Was es gerade tut: 0 = noch kein Fenster, 1 = malt, 2 = fertig.
static STAND: AtomicU32 = AtomicU32::new(0);
/// So oft kam Knopf 7 an.
static KLICKS: AtomicU32 = AtomicU32::new(0);

/// So kommt eine Farbe auf dem Display an.
fn auf_schirm(c: u32) -> u32 {
    von565(kern::grafik::zu565(c))
}

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn malen() {
    let ms = u64::from(MALT_MS.load(SeqCst));
    sys::neuzeichnen(1);
    sys::fenster(30 << 16 | 579, 20 << 16 | 299, 0x33_000000 | GRUND, 0, Some("Start"));
    STAND.store(1, SeqCst);
    sys::rechteck(20 << 16 | 500, 10 << 16 | 220, HALB);
    sys::knopf(100 << 16 | 79, 60 << 16 | 39, 7 | 0x4000_0000, 0);
    // (ein Teil, den es sonst allein erneuert, macht das Ganze nicht fertig)
    sys::neuzeichnen(3);
    sys::rechteck(530 << 16 | 20, 10 << 16 | 20, INHALT);
    sys::neuzeichnen(2);
    warten(ms);
    sys::rechteck(20 << 16 | 500, 10 << 16 | 220, INHALT);
    sys::neuzeichnen(2);
    STAND.store(2, SeqCst);
}

fn prog() {
    loop {
        match sys::warte_ereignis() {
            1 => malen(),
            3 if sys::knopf_id() >> 8 == 1 => return,
            3 => _ = KLICKS.fetch_add(1, SeqCst),
            _ => {}
        }
    }
}

/// Lädt lange, bevor es malt; sein leeres Fenster steht schon da.
fn laedt() {
    let fenster = || sys::fenster(30 << 16 | 579, 20 << 16 | 299, 0x33_000000 | GRUND, 0, Some("Lädt"));
    sys::fenster_voraus(&fenster);
    STAND.store(1, SeqCst);
    warten(u64::from(MALT_MS.load(SeqCst)));
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            fenster();
            sys::rechteck(20 << 16 | 500, 10 << 16 | 220, INHALT);
            sys::neuzeichnen(2);
            STAND.store(2, SeqCst);
        }
    }
}

/// Zeichnet zweimal, während sein leeres Fenster noch erscheint: erst eine
/// Zeile, dann alles (die Galerie sucht erst ihre Bilder).
fn zweimal() {
    let fenster = || sys::fenster(30 << 16 | 579, 20 << 16 | 299, 0x33_000000 | GRUND, 0, Some("Zweimal"));
    sys::fenster_voraus(&fenster);
    STAND.store(1, SeqCst);
    let ms = u64::from(MALT_MS.load(SeqCst));
    let mut mal = 0;
    loop {
        if sys::warte_ereignis_max(1) == 1 || (1..3).contains(&mal) {
            mal += 1;
            warten(ms);
            sys::neuzeichnen(1);
            fenster();
            sys::rechteck(20 << 16 | 60, 150 << 16 | 12, HALB);
            if mal > 1 {
                sys::rechteck(20 << 16 | 500, 10 << 16 | 220, INHALT);
            }
            sys::neuzeichnen(2);
        }
    }
}

/// Beginnt ein Fenster und endet gleich wieder.
fn kurz() {
    sys::warte_ereignis();
    sys::neuzeichnen(1);
    sys::fenster(30 << 16 | 579, 20 << 16 | 299, 0x33_000000 | GRUND, 0, Some("Kurz"));
    warten(u64::from(MALT_MS.load(SeqCst)));
}

/// Vergisst, dass es fertig ist (kein 12.2).
fn vergesslich() {
    sys::warte_ereignis();
    sys::neuzeichnen(1);
    sys::fenster(30 << 16 | 579, 20 << 16 | 299, 0x33_000000 | GRUND, 0, Some("Vergisst"));
    sys::rechteck(20 << 16 | 500, 10 << 16 | 220, INHALT);
    STAND.store(1, SeqCst);
    loop {
        warten(20);
        sys::pruefe_ereignis();
    }
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 256, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("lang", prog), eintrag("flink", prog), eintrag("zweites", prog), eintrag("kurz", kurz), eintrag("vergesslich", vergesslich), eintrag("laedt", laedt), eintrag("zweimal", zweimal)];

/// Drei Bildspeicher wie am Board.
struct Anzeige {
    schirm: Kachelschirm<3>,
    fb: [Puffer; 3],
    gezeigt: usize,
    kachel: Puffer,
}

impl Anzeige {
    fn neu(h: i32) -> Anzeige {
        let bild = |w: i32, h: i32| Puffer::fuer_display(w as usize, h as usize, 0);
        let (kw, kh) = kachel();
        Anzeige { schirm: Kachelschirm::default(), fb: std::array::from_fn(|_| bild(640, h)), gezeigt: 0, kachel: bild(kw, kh) }
    }

    /// Das nächste Bild; true, wenn es eines gab. Danach muss auf dem ganzen
    /// Schirm stehen, was frisch zusammengesetzt herauskommt.
    fn bild(&mut self, was: &str) -> bool {
        let ziel = (self.gezeigt + 1) % 3;
        let (fb, k, gezeigt) = (&mut self.fb, &mut self.kachel, self.gezeigt);
        let mut veraltet = None;
        let neu = self.schirm.aktualisieren(ziel, &mut |a| {
            let (m, kb, gw) = (k.mass, k.gw(), fb[0].gw());
            let hinein = |fb: &mut Puffer, k: &Puffer, g: Clip| {
                for y in 0..(g.y1 - g.y0) as usize {
                    let b = (g.x1 - g.x0) as usize;
                    fb.px[(g.y0 as usize + y) * gw + g.x0 as usize..][..b].copy_from_slice(&k.px[y * kb..][..b]);
                }
            };
            for g in a.halten.iter().map(|r| m.clip(*r)) {
                for y in g.y0 as usize..g.y1 as usize {
                    let (von, bis) = (y * gw + g.x0 as usize, y * gw + g.x1 as usize);
                    let zeile = fb[gezeigt].px[von..bis].to_vec();
                    fb[ziel].px[von..bis].copy_from_slice(&zeile);
                }
            }
            for i in 0..a.anzahl() {
                k.px.fill(0xF81F);
                a.zeichnen(i, k);
                hinein(&mut fb[ziel], k, m.clip(a.stueck(i)));
            }
            let mut probe = fb[ziel].clone();
            let (kw, kh) = kachel();
            for (x, y) in (0..fenster::hoehe()).step_by(kh as usize).flat_map(|y| (0..640).step_by(kw as usize).map(move |x| (x, y))) {
                let r = Clip { x0: x, y0: y, x1: x + kw, y1: (y + kh).min(fenster::hoehe()) };
                a.vergleich(r, k);
                hinein(&mut probe, k, m.clip(r));
            }
            let anders: Vec<_> = (0..probe.px.len()).filter(|&i| probe.px[i] != fb[ziel].px[i]).map(|i| (i % gw, i / gw)).collect();
            veraltet = anders.first().map(|ab| format!("{} Punkte veraltet, ab {ab:?} bis {:?}\n{}", anders.len(), anders[anders.len() - 1], a.beschreibung(0)));
        });
        // (auf ein Programm, das malt, wartet nur, wer daran etwas ändert;
        // „zweimal“ malt, während sein Fenster noch erscheint)
        assert!(!self.schirm.wartet || was.contains("gestört") || was == "zweimal", "{was}: Die Ausgabe hält etwas zurück");
        if let Some(v) = veraltet.filter(|_| !self.schirm.wartet) {
            panic!("{was}, {:?}: {v}", self.kachel.mass);
        }
        if neu {
            self.gezeigt = ziel;
        }
        neu
    }

    fn farbe(&self, (x, y): (i32, i32)) -> u32 {
        von565(self.fb[self.gezeigt].punkt(x, y))
    }

    /// `f` nach jedem Bild rufen, bis sie true liefert.
    fn bis(&mut self, was: &str, mut f: impl FnMut(&mut Anzeige) -> bool) {
        let t = Instant::now();
        loop {
            self.bild(was);
            if f(self) {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "{was}: kommt nicht");
            warten(4);
        }
    }

    /// Bilder, bis sich 250 ms lang nichts mehr ändert.
    fn ruhe(&mut self, was: &str) {
        let mut t = Instant::now();
        while t.elapsed() < Duration::from_millis(250) {
            if self.bild(was) {
                t = Instant::now();
            }
            warten(4);
        }
    }
}

/// Was an [`STELLE`] nacheinander zu sehen war.
struct Ablauf {
    farben: Vec<u32>,
    /// Zeit vom leeren Grund bis zur ersten Änderung
    erste: Duration,
    /// … und tat das Programm dann noch etwas?
    malte: bool,
}

fn oeffnen(a: &mut Anzeige, name: &str, ms: u32) -> (u32, Ablauf) {
    MALT_MS.store(ms, SeqCst);
    STAND.store(0, SeqCst);
    let vorher = a.fb[a.gezeigt].clone();
    let pid = kern::starte_name(name).unwrap();
    while STAND.load(SeqCst) == 0 {
        std::hint::spin_loop();
    }
    let ab = Instant::now();
    let (mut farben, mut erste) = (vec![a.farbe(STELLE)], None);
    a.bis(name, |a| {
        let malt = STAND.load(SeqCst) == 1;
        if erste.is_none() && a.fb[a.gezeigt].px != vorher.px {
            erste = Some((ab.elapsed(), malt));
        }
        let c = a.farbe(STELLE);
        if farben.last() != Some(&c) {
            farben.push(c);
        }
        c == auf_schirm(INHALT)
    });
    a.ruhe(name);
    assert!(!a.schirm.wartet, "{name}: Etwas bleibt zurück");
    let (erste, malte) = erste.unwrap();
    (pid, Ablauf { farben, erste, malte })
}

/// Ein Programm starten, das 200 ms malt, und `n` Bilder seines leeren
/// Fensters abwarten.
fn leeres(a: &mut Anzeige, ms: u32, n: u32) -> u32 {
    MALT_MS.store(ms, SeqCst);
    STAND.store(0, SeqCst);
    let pid = kern::starte_name("lang").unwrap();
    a.bis("steht", |_| fenster::mit_welt(|w| w.startbild_steht()));
    for _ in 0..n {
        a.bild("erscheint");
        warten(8);
    }
    pid
}

fn slot(pid: u32) -> Option<usize> {
    sys::fenster_liste().iter().find(|f| f.pid == pid).map(|f| f.slot)
}

fn knopf(pid: u32, id: u32) -> (i32, i32) {
    fenster::mit_welt(|w| {
        let f = w.slots.iter().flatten().find(|f| f.pid == pid).unwrap().fenster.as_ref().unwrap();
        if id == 7 {
            // (die Welt erfährt erst mit dem Ende des Malens davon)
            let (x, y) = f.ursprung(&w.skin);
            return (f.x + x + 140, f.y + y + 80);
        }
        let k = f.knoepfe.iter().find(|k| k.id == id).unwrap();
        (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2)
    })
}

fn tippen((x, y): (i32, i32)) {
    [0, 1, 0].into_iter().for_each(|t| sys::eingabe::maus(x, y, t));
}

/// Mitten im Öffnen geschieht etwas anderes.
fn stoeren(a: &mut Anzeige, m: Mass) {
    let ohne = a.fb[a.gezeigt].clone();
    for &n in if m == Mass::ZWEI { &[0, 6, 14][..] } else { &[2] } {
        for was in ["zu", "minimiert", "gezogen", "maximiert", "Zweites", "neu"] {
            let text = format!("{m:?}, nach {n} gestört: {was}");
            let pid = leeres(a, 200, n);
            let s = slot(pid).unwrap();
            let mut zweites = None;
            match was {
                "zu" => _ = kern::beende(pid),
                "minimiert" => _ = sys::minimieren(1, pid),
                "gezogen" => {
                    sys::eingabe::greifen(s);
                    for _ in 0..12 {
                        sys::eingabe::verschieben(s, 3, 2);
                        a.bild(&text);
                    }
                    sys::eingabe::verschieben_ende();
                }
                "maximiert" => sys::eingabe::maximieren(s),
                "Zweites" => zweites = Some(kern::starte_name("zweites").unwrap()),
                _ => sys::alle_neu_zeichnen(),
            }
            a.ruhe(&text);
            assert!(fenster::mit_welt(|w| !w.startbild_steht()), "{text}: Das leere Fenster steht noch");
            if was == "zu" || was == "minimiert" {
                assert!(a.fb[a.gezeigt].px == ohne.px, "{text}: Es ist noch etwas zu sehen");
            } else {
                assert_eq!(a.farbe(STELLE), auf_schirm(INHALT), "{text}");
            }
            zweites.into_iter().chain([pid]).for_each(|p| beenden(a, p));
        }
    }
    // Es endet, ohne etwas zu malen, oder meldet nie, dass es fertig ist
    MALT_MS.store(120, SeqCst);
    kern::starte_name("kurz").unwrap();
    a.bis("kurz", |_| fenster::mit_welt(|w| w.startbild_steht()));
    a.bis("kurz", |_| !kern::liste().iter().any(|p| p.name == "kurz"));
    a.ruhe("kurz");
    assert!(a.fb[a.gezeigt].px == ohne.px, "{m:?}: Ein leeres Fenster blieb stehen");
    let pid = kern::starte_name("vergesslich").unwrap();
    let t = Instant::now();
    a.bis("vergesslich gestört", |a| a.farbe(STELLE) == auf_schirm(INHALT));
    assert!(t.elapsed() < Duration::from_millis(1500), "{m:?}: leer bis {:?}", t.elapsed());
    beenden(a, pid);
}

/// Tipps ins leere Fenster.
fn tipps(a: &mut Anzeige, m: Mass) {
    // Gleich nach dem Öffnen (Doppeltipp auf das Symbol): Er galt nicht ihm
    let bild = |a: &mut Anzeige, ms: u64| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            a.bild("Tipp");
            warten(4);
        }
    };
    // (die Schonzeit zählt, seit das Fenster zu sehen ist; auf einem vollen
    // Rechner kommt sein erstes Bild später)
    for (nach, klicks, malt) in [(60, 0, 500), (600, 1, 1000)] {
        // (auf einem vollen Rechner kommt der frühe Tipp vielleicht zu spät:
        // dann noch einmal)
        let (pid, auf) = loop {
            let auf = Instant::now();
            let pid = leeres(a, malt, 0);
            bild(a, nach);
            if klicks > 0 || auf.elapsed() < Duration::from_millis(150) {
                break (pid, auf);
            }
            beenden(a, pid);
        };
        let vorher = KLICKS.load(SeqCst);
        let ort = knopf(pid, 7);
        sys::eingabe::leuchten(Some(ort));
        assert!(!a.bild("Tipp") || nach < 200, "{m:?}: Im leeren Fenster leuchtet ein Knopf");
        sys::eingabe::leuchten(None);
        tippen(ort);
        let getippt = auf.elapsed();
        assert_eq!(STAND.load(SeqCst), 1, "{m:?}: Es malt noch");
        a.ruhe("Tipp");
        assert_eq!(KLICKS.load(SeqCst) - vorher, klicks, "{m:?}, Tipp nach {nach} ms ({getippt:?})");
        // Danach gilt wieder jeder
        tippen(ort);
        a.ruhe("Tipp");
        assert_eq!(KLICKS.load(SeqCst) - vorher, klicks + 1, "{m:?}, Tipp auf den Inhalt");
        beenden(a, pid);
    }
    // Schliessen geht auch, solange es leer ist
    let pid = leeres(a, 300, 4);
    tippen(knopf(pid, 1));
    a.bis("Kreuz", |_| !kern::liste().iter().any(|p| p.pid == pid));
    a.ruhe("Kreuz");
}

fn einrichten(m: Mass, h: i32) -> Anzeige {
    mass::display_setzen(m);
    fenster::bildschirm(640, h);
    // (ein buntes Bild: Auf einer Farbe fiele ein falscher Rand nicht auf)
    fenster::mit_welt(|w| {
        w.hg_groesse = (64, 40);
        w.hg_daten = (0..64 * 40 * 3).map(|i| (20 + i * 7 % 61) as u8).collect();
        w.hintergrund_rendern();
    });
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    let mut a = Anzeige::neu(h);
    a.ruhe("Anfang");
    a
}

fn beenden(a: &mut Anzeige, pid: u32) {
    kern::beende(pid);
    warten(60);
    a.ruhe("Ende");
}

/// Kein Punkt an der Stelle zeigt etwas vom halb gemalten Bild: Vom
/// Hintergrund geht es zum Grund, vom Grund zum Inhalt.
fn nie_halb(v: &Ablauf, was: &str) {
    let gruen = |c: u32| (c >> 8 & 0xFF) as i32 - ((c >> 16 & 0xFF).max(c & 0xFF)) as i32;
    assert!(v.farben.iter().all(|&c| gruen(c) < 60), "{was}: halb Gemaltes zu sehen: {:06X?}", v.farben);
}

#[test]
fn leeres_fenster_wartet_nicht_auf_den_inhalt() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    let voll = |c: &u32| *c == auf_schirm(thema::farben().grund);
    for (m, h) in [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)] {
        BEWEGUNG.store(true, SeqCst);
        let mut a = einrichten(m, h);
        // Kommt der Inhalt bald, wartet das Fenster auf ihn. War ein Programm
        // langsam, erscheint es beim nächsten Mal gleich leer; das bremst das
        // Programm, darum zählt dann erst doppelt so lang als langsam
        kern::startbild::WARTEN_MS.store(160, SeqCst);
        for (ms, leer) in [(90, false), (90, false), (400, false), (250, true), (90, false)] {
            let (pid, v) = oeffnen(&mut a, "flink", ms);
            nie_halb(&v, "bald");
            assert_eq!(v.farben.iter().any(voll), leer, "{m:?}, {ms} ms: {:06X?}", v.farben);
            beenden(&mut a, pid);
        }
        kern::startbild::WARTEN_MS.store(40, SeqCst);
        // Es malt lange: Das leere Fenster ist schon da
        for mal in 0..2 {
            let (pid, v) = oeffnen(&mut a, "lang", 200);
            println!("{m:?}, {mal}: erste Änderung nach {:?}, {:06X?}", v.erste, v.farben);
            nie_halb(&v, "lang");
            assert!(v.malte, "{m:?}: Nichts zu sehen, bis der Inhalt fertig ist ({:?})", v.erste);
            assert!(v.farben.iter().any(voll), "{m:?}: Das leere Fenster war nie ganz da: {:06X?}", v.farben);
            let stufen = v.farben.iter().skip_while(|c| !voll(c)).count();
            assert!(stufen > 2, "{m:?}: Der Inhalt springt hinein: {:06X?}", v.farben);
            beenden(&mut a, pid);
        }
        // Es lädt noch, bevor es malt: ebenso, und den Grund gibt es nur einmal
        for _ in 0..2 {
            let genutzt = kern::vorrat::GENUTZT.load(SeqCst);
            let (pid, v) = oeffnen(&mut a, "laedt", 200);
            assert!(v.malte && v.farben.iter().any(voll), "{m:?}: Das leere Fenster kam erst nach {:?}: {:06X?}", v.erste, v.farben);
            assert_eq!(kern::vorrat::GENUTZT.load(SeqCst) - genutzt, 1, "{m:?}: Grund zweimal gemalt");
            beenden(&mut a, pid);
        }
        // Es ist gleich fertig: alles in einem Zug
        for _ in 0..2 {
            let (pid, v) = oeffnen(&mut a, "flink", 5);
            nie_halb(&v, "flink");
            assert!(!v.farben.iter().any(voll), "{m:?}: Es blendet zweimal: {:06X?}", v.farben);
            beenden(&mut a, pid);
        }
        // Es zeichnet noch einmal, während es erscheint: Nichts davon fehlt
        for ms in [2, 10, 20, 30, 40, 60] {
            let (pid, _) = oeffnen(&mut a, "zweimal", ms);
            beenden(&mut a, pid);
        }
        stoeren(&mut a, m);
        tipps(&mut a, m);
        // Ohne Animationen und im Stil „KolibriOS“ wartet alles wie immer
        for (bewegung, stil) in [(false, thema::SCHLICHT), (true, thema::OLDSCHOOL)] {
            BEWEGUNG.store(bewegung, SeqCst);
            thema::STIL.store(stil, SeqCst);
            a.ruhe("Stil");
            MALT_MS.store(60, SeqCst);
            STAND.store(0, SeqCst);
            let pid = kern::starte_name("lang").unwrap();
            while STAND.load(SeqCst) == 0 {
                std::hint::spin_loop();
            }
            assert!(fenster::mit_welt(|w| !w.startbild_steht()), "{m:?}: Startbild ohne Animation");
            warten(200);
            beenden(&mut a, pid);
        }
        thema::STIL.store(thema::SCHLICHT, SeqCst);
    }
}
