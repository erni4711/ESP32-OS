//! H5: Die Ausgabe in Kacheln wartet nie auf ein Programm, das gerade malt –
//! und schon gar nicht auf eines, das seinerseits ein Fensterbild will, das
//! sie selbst gesperrt hält (App-Übersicht): Da stünde alles für immer.
//!
//! Wer hier malt, hört erst auf, wenn der Test es sagt: Kommt ein Bild,
//! während noch gemalt wird, hat niemand darauf gewartet, auch auf einem
//! Rechner, der gerade alles andere rechnet.
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use kern::fenster;
use kern::grafik::{Clip, Puffer};
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, handuhr, sys, thema, vorschau};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Das Programm malt gerade (und hält damit sein Bild).
static MALT: AtomicBool = AtomicBool::new(false);
/// Das nächste Bild von Grund auf neu (Bildschirm gedreht).
static ALLES: AtomicBool = AtomicBool::new(false);
/// So viele Stücke kopierte das letzte Bild, weil jemand malt.
static KOPIERT: AtomicU32 = AtomicU32::new(0);
/// Es soll malen, bis das wieder aus ist.
static MALEN: AtomicBool = AtomicBool::new(false);
/// So viele Bilder hat die Ausgabe angefangen.
static BILDER: AtomicU32 = AtomicU32::new(0);

/// Malen, bis der Test es beendet (oder nach 20 s: Dann wartet er seinerseits
/// auf das Ende).
fn malt(genug: impl Fn() -> bool) {
    let ab = Instant::now();
    MALT.store(true, SeqCst);
    while MALEN.load(SeqCst) && !genug() && ab.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn ausgemalt() {
    MALEN.store(false, SeqCst);
    MALT.store(false, SeqCst);
}

fn ruhig() {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(20 << 16 | 279, 20 << 16 | 199, 0x33_DDEEFF, 0, Some("Ruhig"));
            sys::neuzeichnen(2);
        }
    }
}

/// Malt lange an einem Bild, wie ein Spiel oder ein Foto.
fn maler() {
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            sys::neuzeichnen(1);
            // (endet genau an einer Kachel: Beim Aufsteigen steht es darunter)
            sys::fenster(340 << 16 | 239, 76 << 16 | 179, 0x33_FFEEDD, 0, Some("Maler"));
            sys::knopf(20 << 16 | 59, 60 << 16 | 29, 5, 0xCCCCCC);
            sys::neuzeichnen(2);
        }
        if MALEN.load(SeqCst) {
            sys::malen(|z| {
                malt(|| false);
                z.rechteck(60, 60, 50, 50, 0x123456);
                ausgemalt();
            });
        }
    }
}

/// Zeichnet das andere Fenster klein ins eigene, wie die App-Übersicht.
fn karten() {
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            sys::neuzeichnen(1);
            sys::fenster(639, 299, 0x01_000000, 0, Some("Karten"));
            sys::neuzeichnen(2);
        }
        if MALEN.load(SeqCst) {
            let slot = sys::fenster_liste().iter().find(|f| f.titel == "Ruhig").unwrap().slot;
            vorschau::malen(|z, fm| {
                // (bis die Ausgabe an ihrem Bild ist und das andere hält)
                let bilder = BILDER.load(SeqCst);
                malt(|| BILDER.load(SeqCst) != bilder);
                std::thread::sleep(Duration::from_millis(100));
                fm.bild(z, vorschau::Bild { slot, ziel: (100, 100, 140, 100), r: 8, deckung: 32, glatt: false });
                ausgemalt();
            });
        }
    }
}

/// Zeichnet sich neu (das blendet über) und malt gleich darauf weiter.
fn leiste() {
    let mut farbe = 0x33_4455;
    loop {
        let nur_neu = sys::warte_ereignis_max(1) == 1;
        if !nur_neu && !MALEN.load(SeqCst) {
            continue;
        }
        farbe ^= 0x80_0000;
        sys::neuzeichnen(1);
        sys::fenster(639, 330 << 16 | 29, 0x01_000000 | farbe, 0, Some("Leiste"));
        sys::neuzeichnen(2);
        if !nur_neu {
            sys::malen(|_| {
                malt(|| false);
                ausgemalt();
            });
        }
    }
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 256, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("ruhig", ruhig), eintrag("maler", maler), eintrag("karten", karten), eintrag("@taskbar", leiste), eintrag("@uebersicht", uebersicht)];

/// Zeigt den Maler als Karte; die setzt die Ausgabe selbst ein.
fn uebersicht() {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(639, 299, 0x01_000000, 0, Some("Übersicht"));
            sys::neuzeichnen(2);
            let slot = sys::fenster_liste().iter().find(|f| f.titel == "Maler").unwrap().slot;
            vorschau::stellen(&[vorschau::Bild { slot, ziel: (300, 100, 200, 140), r: 8, deckung: 32, glatt: false }]);
        }
    }
}

/// Die Ausgabe in einem eigenen Faden: Bleibt sie stehen, merkt es der Test.
struct Ausgabe {
    auftrag: mpsc::Sender<()>,
    fertig: mpsc::Receiver<(Duration, Vec<Clip>)>,
}

impl Ausgabe {
    fn neu() -> Ausgabe {
        let (auftrag, rx) = mpsc::channel::<()>();
        let (tx, fertig) = mpsc::channel();
        std::thread::spawn(move || {
            let (kw, kh) = kachel();
            let mut schirm = Kachelschirm::<3>::default();
            let mut bild = Puffer::fuer_display(kw as usize, kh as usize, 0);
            for (n, ()) in rx.into_iter().enumerate() {
                if ALLES.swap(false, SeqCst) {
                    schirm.alles();
                }
                let (t, mut stuecke) = (Instant::now(), Vec::new());
                BILDER.fetch_add(1, SeqCst);
                schirm.aktualisieren(n % 3, &mut |a| {
                    stuecke = (0..a.anzahl()).map(|i| a.stueck(i)).collect();
                    KOPIERT.store(a.halten.len() as u32, SeqCst);
                    for i in 0..a.anzahl() {
                        let _ = (a.grund(i), a.schleier(i));
                        a.zeichnen(i, &mut bild);
                    }
                });
                if tx.send((t.elapsed(), stuecke)).is_err() {
                    return;
                }
            }
        });
        Ausgabe { auftrag, fertig }
    }

    fn bild(&self, was: &str) -> (Duration, Vec<Clip>) {
        self.auftrag.send(()).unwrap();
        self.fertig.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("{was}: Die Ausgabe steht"))
    }

    /// Bilder, bis sich nichts mehr bewegt.
    fn ruhe(&self) {
        let mut leer = 0;
        while leer < 20 {
            leer = if self.bild("Ruhe").1.is_empty() { leer + 1 } else { 0 };
            handuhr::weiter(Duration::from_millis(10));
        }
    }

    /// Ein Bild nach `vor`, während jemand malt; liefert seine Stücke. Es
    /// kommt sofort. (Nicht jedes Mal: Ein voller Rechner braucht auch für
    /// ein einfaches Bild ab und zu lange, aber nicht immer.)
    fn sofort(&self, was: &str, vor: impl Fn()) -> Vec<Clip> {
        let mut zeiten = Vec::new();
        for _ in 0..8 {
            vor();
            let (t, stuecke) = self.bild(was);
            assert!(MALT.load(SeqCst), "{was}: Das Bild kam erst nach dem Malen ({t:?})");
            assert!(!stuecke.is_empty(), "{was}: kein Stück");
            if t < Duration::from_millis(250) {
                return stuecke;
            }
            zeiten.push(t);
        }
        panic!("{was}: {zeiten:?}");
    }

    /// 30 Bilder lang, während jemand malt; `vor` jedem. Liefert, in wie
    /// vielen sich etwas änderte.
    fn waehrend(&self, was: &str, vor: impl Fn()) -> usize {
        let (mut stufen, mut kurz) = (0, Duration::MAX);
        for _ in 0..30 {
            vor();
            let (t, stuecke) = self.bild(was);
            assert!(MALT.load(SeqCst), "{was}: Das Bild kam erst nach dem Malen ({t:?})");
            stufen += usize::from(!stuecke.is_empty());
            kurz = kurz.min(t);
            handuhr::vorstellen(Duration::from_millis(16));
        }
        assert!(kurz < Duration::from_millis(250), "{was}: mindestens {kurz:?}");
        stufen
    }
}

/// Bis jemand malt, und die Ausgabe damit nichts mehr zu warten hat.
fn malen_lassen() {
    MALEN.store(true, SeqCst);
    let ab = Instant::now();
    while !MALT.load(SeqCst) {
        assert!(ab.elapsed() < Duration::from_secs(60), "niemand malt");
        handuhr::vorstellen(Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn fertig_malen() {
    MALEN.store(false, SeqCst);
    while MALT.load(SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn ausgabe_wartet_nie() {
    kern::init(&kern::PC, P);
    handuhr::anhalten();
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    fenster::BEWEGUNG.store(true, SeqCst);
    for (m, h) in [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)] {
        mass::display_setzen(m);
        fenster::bildschirm(640, h);
        let a = Ausgabe::neu();
        let start = |n: &str| {
            let pid = kern::starte_name(n).unwrap();
            handuhr::ruhe();
            a.ruhe();
            pid
        };
        let stelle = |c: Clip| fenster::mit_welt(|w| w.markiere(c));
        let unten = start("ruhig");
        // Er malt schon, während sein Fenster erst erscheint
        MALEN.store(true, SeqCst);
        let maler = kern::starte_name("maler").unwrap();
        malen_lassen();
        let stufen = a.waehrend("beim Erscheinen", || ());
        assert!(stufen > 1, "{m:?}: nur {stufen} Stufen beim Erscheinen");
        fertig_malen();
        a.ruhe();
        // weit weg vom Fenster des Malers, nur in seinem Schatten, auf dem
        // Fenster darunter
        for (was, c) in [
            ("daneben", Clip { x0: 0, y0: 320, x1: 64, y1: 352 }),
            ("im Schatten", Clip { x0: 400, y0: 260, x1: 480, y1: 272 }),
            ("im anderen Fenster", Clip { x0: 60, y0: 80, x1: 200, y1: 180 }),
        ] {
            malen_lassen();
            // (dabei leuchtet noch der Knopf, auf den er antwortet)
            let knopf = fenster::knopf_mitte("maler", 5);
            assert!(knopf.is_some());
            fenster::mit_welt(|w| w.leuchten_setzen(knopf, kern::zeit::nanos()));
            a.sofort(&format!("{m:?}, {was}"), || stelle(c));
            fertig_malen();
            fenster::mit_welt(|w| w.leuchten_setzen(None, 0));
            a.ruhe();
        }
        // Was er hält, kommt einmal in jeden der drei Bildspeicher, nicht mit
        // jedem Bild neu
        stelle(Clip { x0: 0, y0: 0, x1: 640, y1: 300 });
        a.bild("vor dem Malen");
        malen_lassen();
        let mut kopiert = Vec::new();
        for _ in 0..6 {
            stelle(Clip { x0: 0, y0: 320, x1: 64, y1: 352 });
            assert!(!a.bild("neben dem Maler").1.is_empty());
            kopiert.push(KOPIERT.load(SeqCst));
        }
        assert!(MALT.load(SeqCst) && kopiert[0] > 0 && kopiert[2..].iter().all(|&n| n == 0), "{m:?}: kopiert {kopiert:?}");
        fertig_malen();
        a.ruhe();
        // Als Karte in der Übersicht: Daneben geht es weiter
        let karten = start("@uebersicht");
        for (was, c) in [("neben seiner Karte", Clip { x0: 0, y0: 64, x1: 64, y1: 288 }), ("an seiner Karte", Clip { x0: 0, y0: 0, x1: 640, y1: 300 })] {
            malen_lassen();
            a.sofort(&format!("{m:?}, {was}"), || stelle(c));
            fertig_malen();
            a.ruhe();
        }
        kern::beende(karten);
        handuhr::ruhe();
        a.ruhe();
        // Der Finger, der es minimiert, hält die Welt in der Hand
        malen_lassen();
        let zeiten: Vec<Duration> = (0..8)
            .map(|_| {
                assert_eq!(sys::minimieren(3, maler), 0);
                let t = Instant::now();
                assert_eq!(sys::minimieren(1, maler), 0);
                t.elapsed()
            })
            .collect();
        assert!(MALT.load(SeqCst) && zeiten.iter().any(|t| *t < Duration::from_millis(250)), "{m:?}, Minimieren: {zeiten:?}");
        fertig_malen();
        kern::beende(maler);
        handuhr::ruhe();
        a.ruhe();
        // Die Übersicht will das Bild, das die Ausgabe gerade hält
        let karten = start("karten");
        for (was, alles) in [("neben den Karten", false), ("alles neu", true)] {
            malen_lassen();
            stelle(Clip { x0: 0, y0: 320, x1: 640, y1: 352 });
            ALLES.store(alles, SeqCst);
            a.bild(was);
            fertig_malen();
            a.ruhe();
        }
        kern::beende(karten);
        // Ein Übergang vergleicht das alte Bild mit dem neuen
        let leiste = start("@taskbar");
        malen_lassen();
        // (unter dem alten Bild der Leiste ändert sich nichts, daneben schon)
        let stufen = a.waehrend("beim Überblenden", || stelle(Clip { x0: 0, y0: 300, x1: 640, y1: 352 }));
        fertig_malen();
        a.ruhe();
        assert!(stufen > 0, "{m:?}: nichts gezeichnet, während die Leiste malt");
        kern::beende(leiste);
        kern::beende(unten);
        handuhr::ruhe();
        // (ihre letzten Bilder treten noch in diesem Massstab ab)
        a.ruhe();
    }
}
