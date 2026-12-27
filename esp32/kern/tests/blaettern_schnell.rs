//! Ein Finger wischt schneller weiter, als das Programm Seiten zeichnet (ein
//! PDF braucht am Gerät Sekunden). Erst danach meldet es, dass schon die
//! nächste Seite die letzte war, oder dass sich gar nichts mehr blättern
//! lässt: Der Finger ist dann weiter draussen, als es Seiten gibt.
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};
use kern::kacheln::Kachelschirm;
use kern::mass::{self, Mass};
use kern::sys::{self, eingabe};
use kern::{KernAlloc, ProgrammEintrag, blaettern, fenster, thema};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Zeichnet gerade an einer Seite, bis es weiter darf.
static ZEICHNET: AtomicBool = AtomicBool::new(false);
static WEITER: AtomicBool = AtomicBool::new(true);
/// Seite, die zu sehen ist; die letzte; ab da meldet es nichts mehr an.
static SEITE: AtomicI32 = AtomicI32::new(-1);
static LETZTE: AtomicI32 = AtomicI32::new(0);
static OHNE_AB: AtomicI32 = AtomicI32::new(0);
/// Übermalt die Seite, ohne das Fenster neu zu füllen (der Bildbetrachter):
/// Das alte Bild wird dann kopiert statt getauscht.
static UEBERMALT: AtomicBool = AtomicBool::new(false);

fn blaetter() {
    let mut seite = 0;
    sys::maske(0x27);
    loop {
        let n = match sys::warte_ereignis() {
            1 => Some(0),
            6 => Some(blaettern::auftrag()).filter(|&n| n != 0),
            _ => None,
        };
        let Some(n) = n else { continue };
        seite += n;
        sys::neuzeichnen(1);
        if seite == 0 || !UEBERMALT.load(SeqCst) {
            sys::fenster(20 << 16 | 599, 10 << 16 | 299, 0x33_F0F0F0, 0, Some("Seiten"));
        }
        sys::rechteck(100 << 16 | 200, 80 << 16 | 60, 0x203040 * (seite as u32 + 1));
        ZEICHNET.store(true, SeqCst);
        while !WEITER.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        ZEICHNET.store(false, SeqCst);
        if seite < OHNE_AB.load(SeqCst) {
            blaettern::anmelden((0, 50, 590, 180), seite > 0, seite < LETZTE.load(SeqCst), None);
        }
        SEITE.store(seite, SeqCst);
        sys::neuzeichnen(2);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "blaetter", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: blaetter }];

struct Finger {
    schirm: Kachelschirm<1>,
    t: u64,
}

impl Finger {
    fn takte(&mut self, n: u32, zieht: bool) {
        for _ in 0..n {
            self.t += 16;
            eingabe::blatt_takt(self.t, zieht);
            self.schirm.aktualisieren(0, &mut |_| ());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Der Finger greift die Seite.
    fn greifen(&mut self) {
        // (zuerst erscheint das Fenster noch)
        let greift = (0..500).any(|_| {
            let da = eingabe::blatt_ziehen((500, 150), -20, self.t);
            if !da {
                self.takte(1, false);
            }
            da
        });
        assert!(greift, "Hier blättert nichts");
    }

    /// Nach links wischen; `halten`: noch nicht loslassen.
    fn wischen(&mut self, halten: bool) {
        self.greifen();
        for i in 1..=4 {
            eingabe::blatt_ziehen((500, 150), -100 * i, self.t);
            self.takte(1, true);
        }
        if !halten {
            eingabe::blatt_los(-1.5, self.t);
            // (bis die Seiten beinahe stehen)
            self.takte(60, false);
        }
    }

    /// Bis nichts mehr wandert.
    fn ruhe(&mut self) {
        for _ in 0..500 {
            if blaettern::lage().is_none() {
                return;
            }
            self.takte(1, false);
        }
        panic!("Die Seiten kommen nicht zur Ruhe: {:?}", blaettern::lage());
    }
}

fn runde(letzte: i32, ohne_ab: i32, halten: bool) {
    (LETZTE.store(letzte, SeqCst), OHNE_AB.store(ohne_ab, SeqCst));
    WEITER.store(true, SeqCst);
    let p = kern::starte_name("blaetter").unwrap();
    let mut f = Finger { schirm: Kachelschirm::default(), t: 1000 };
    f.takte(200, false);
    assert_eq!(SEITE.load(SeqCst), 0);
    WEITER.store(false, SeqCst);
    // Es zeichnet noch an Seite 1, da ist der Finger schon bei der vierten
    f.wischen(false);
    assert!(ZEICHNET.load(SeqCst), "Seite 1 ist nicht bestellt");
    f.wischen(false);
    f.wischen(false);
    f.wischen(halten);
    WEITER.store(true, SeqCst);
    f.takte(40, halten);
    if halten {
        eingabe::blatt_los(0.0, f.t);
    }
    f.ruhe();
    assert_eq!(SEITE.load(SeqCst), 1, "letzte {letzte}, ohne ab {ohne_ab}, halten {halten}");
    kern::beende(p);
    SEITE.store(-1, SeqCst);
    f.takte(100, false);
}

#[test]
fn schneller_als_die_seiten() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    fenster::BEWEGUNG.store(true, SeqCst);
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);
    for halten in [true, false] {
        // Seite 1 ist die letzte; dort lässt sich nichts mehr blättern
        runde(1, 9, halten);
        runde(9, 1, halten);
    }
    kopiert();
    assert_eq!(kern::neue_abstuerze(), []);
}

/// Während das alte Bild kopiert wird, gibt jemand Bilder aus: Die Seiten
/// hängen weiter am Finger.
fn kopiert() {
    (LETZTE.store(99, SeqCst), OHNE_AB.store(99, SeqCst), UEBERMALT.store(true, SeqCst));
    let p = kern::starte_name("blaetter").unwrap();
    let mut f = Finger { schirm: Kachelschirm::default(), t: 1000 };
    f.takte(200, false);
    for n in 1..=40 {
        f.greifen();
        eingabe::blatt_ziehen((500, 150), -400, f.t);
        let t = Instant::now();
        while SEITE.load(SeqCst) < n {
            f.t += 1;
            eingabe::blatt_takt(f.t, true);
            assert!(blaettern::lage().is_some(), "Seite {n}: Der Finger hat sie verloren");
            assert!(t.elapsed() < Duration::from_secs(5), "Seite {n} kommt nicht");
        }
        eingabe::blatt_los(-1.5, f.t);
        f.ruhe();
    }
    kern::beende(p);
}
