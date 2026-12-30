//! H5: Ein Fenster, das um einzelne Punkte wandert, hinterlässt in der Ausgabe
//! in Kacheln nichts, und seine Ecken stimmen – in jeder Lage zum Raster, auch
//! im krummen Massstab 5/4, wo Bild und Ecken auf ganze Punkte gerundet sind.

use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, kachel};
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Das Fenster [`WER`] malt eine Stelle neu (Nummer; danach wieder 0).
static FLECK: AtomicU32 = AtomicU32::new(0);
static WER: AtomicU32 = AtomicU32::new(1);
/// Nummer für das Programm, das gerade startet; es nimmt sie sich (dann 0).
static NUMMER: AtomicU32 = AtomicU32::new(0);

/// Warten, bis `null` 0 ist, aber nicht ewig.
fn bis_null(null: &AtomicU32, was: &str) {
    let t = Instant::now();
    while null.load(SeqCst) != 0 {
        assert!(t.elapsed() < Duration::from_secs(60), "Zeitüberschreitung: {was}");
        std::thread::sleep(Duration::from_micros(200));
    }
}

fn malen_lassen(fleck: u32) {
    FLECK.store(fleck, SeqCst);
    bis_null(&FLECK, "malen");
}

/// „bunt“ Nummer `n` starten. (Zählte es selbst, wie viele laufen, bekamen
/// auf einem ausgelasteten PC zwei dieselbe Nummer.)
fn starten(n: u32) -> u32 {
    NUMMER.store(n, SeqCst);
    let pid = kern::starte_name("bunt").unwrap();
    bis_null(&NUMMER, "Start");
    pid
}

fn prog() {
    let n = NUMMER.swap(0, SeqCst);
    loop {
        // (wer malen soll, ist gleich da: Eine Stufe dauert nur Millisekunden)
        let ereignis = if n == WER.load(SeqCst) && n > 1 { sys::pruefe_ereignis() } else { sys::warte_ereignis_max(1) };
        let fleck = FLECK.load(SeqCst);
        if n == WER.load(SeqCst) && fleck > 0 {
            let (x, y) = (20 + fleck as i32 / 16, 20 + fleck as i32 % 5);
            sys::malen(|z| z.rechteck(x, y, 30, 20, fleck.wrapping_mul(0x35_791B) & 0xFF_FFFF));
            FLECK.store(0, SeqCst);
        }
        if ereignis == 1 {
            sys::neuzeichnen(1);
            sys::fenster((60 + 170 * n) << 16 | (150 + 4 * n), (40 + 60 * n) << 16 | (122 + 4 * n), 0x33_DDEEFF, 0, Some("Raster"));
            for i in 0..12 {
                sys::linie(100, (i * 9) << 16 | (90 - i * 3), 0x10_1010 * i);
            }
            sys::neuzeichnen(2);
        }
    }
}

/// Ein einziger Bildspeicher: Was einmal falsch ist, bleibt stehen.
struct Anzeige {
    schirm: Kachelschirm<1>,
    fb: Puffer,
    kachel: Puffer,
    voll: Puffer,
}

impl Anzeige {
    fn neu(h: i32) -> Anzeige {
        let ((kw, kh), bild) = (kachel(), |w: i32, h: i32| Puffer::fuer_display(w as usize, h as usize, 0));
        Anzeige { schirm: Kachelschirm::default(), fb: bild(640, h), kachel: bild(kw, kh), voll: bild(640, h) }
    }

    /// Liefert, wie viele Stücke es zu zeichnen gab.
    fn bild(&mut self) -> usize {
        let (fb, k, mut n) = (&mut self.fb, &mut self.kachel, 0);
        self.schirm.aktualisieren(0, &mut |a| {
            n = a.anzahl();
            for (i, r) in (0..a.anzahl()).map(|i| (i, a.stueck(i))) {
                // (Farbe, die es sonst nicht gibt: verrät jedes Loch)
                k.px.fill(0xF81F);
                a.zeichnen(i, k);
                let g = k.mass.clip(r);
                let (b, kb, gw) = ((g.x1 - g.x0) as usize, k.gw(), fb.gw());
                for y in 0..(g.y1 - g.y0) as usize {
                    fb.px[(g.y0 as usize + y) * gw + g.x0 as usize..][..b].copy_from_slice(&k.px[y * kb..][..b]);
                }
            }
        });
        n
    }

    /// Steht auf dem Schirm, was das ganze Bild zeigt?
    fn vergleichen(&mut self, was: &str) {
        // (erscheint gerade ein Fenster, kann es schon weiter sein)
        if sys::mitlesen(&mut self.voll, None) != Some(self.schirm.stand) {
            return;
        }
        let gw = self.voll.gw();
        let anders: Vec<_> = (0..self.voll.px.len()).filter(|&i| self.voll.px[i] != self.fb.px[i]).map(|i| (i % gw, i / gw)).collect();
        assert!(anders.is_empty(), "{was}: {} Punkte anders, ab {:?} bis {:?}", anders.len(), anders[0], anders[anders.len() - 1]);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "bunt", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: prog }];

#[test]
fn wandern_ohne_spuren() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    for (m, h) in [(Mass::FUENF_VIERTEL, 384), (Mass::ZWEI, 360), (Mass::EINS, 360)] {
        mass::display_setzen(m);
        fenster::bildschirm(640, h);
        // (ein buntes Bild: Auf einer Farbe fiele der schwächste Schatten nicht auf)
        fenster::mit_welt(|w| {
            w.hg_groesse = (64, 40);
            w.hg_daten = (0..64 * 40 * 3).map(|i| (120 + i * 7 % 131) as u8).collect();
            w.hintergrund_rendern();
        });
        let pids: Vec<_> = (1..=2)
            .map(|n| {
                let pid = starten(n);
                let t = Instant::now();
                while sys::fenster_liste().len() < n as usize {
                    assert!(t.elapsed() < Duration::from_secs(60), "{m:?}: Fenster {n} erscheint nicht");
                    std::thread::sleep(Duration::from_millis(5));
                }
                std::thread::sleep(Duration::from_millis(150));
                pid
            })
            .collect();
        let mut a = Anzeige::neu(h);
        let slots: Vec<usize> = sys::fenster_liste().iter().map(|f| f.slot).collect();
        // Die Ecken und Kanten des Fensters um die einer Kachel herum
        for schritt in 0..128 {
            let slot = slots[schritt / 64];
            let r = fenster::mit_welt(|w| w.fenster_rechteck(slot));
            let (nx, ny) = (schritt as i32 % 8 - 4, schritt as i32 / 8 % 8 - 4);
            sys::eingabe::verschieben(slot, 320 + 22 + nx - r.x1, 256 + ny - r.y1);
            a.bild();
            a.vergleichen(&format!("{m:?}, Schritt {schritt}"));
        }
        // Eine Stelle neu gemalt, überall im Fenster und mit ihm überall
        for schritt in 0..64 {
            let r = fenster::mit_welt(|w| w.fenster_rechteck(slots[0]));
            sys::eingabe::verschieben(slots[0], 100 + schritt % 4 - r.x0, 80 + schritt / 4 % 4 - r.y0);
            a.bild();
            malen_lassen(1 + schritt as u32);
            a.bild();
            a.vergleichen(&format!("{m:?}, Fleck {schritt}"));
        }
        // Verschoben oder zu, während es erscheint (und noch etwas tiefer steht)
        for zu in [false, true] {
            fenster::BEWEGUNG.store(true, SeqCst);
            let pid = starten(3);
            // die ersten Stufen, dort liegt es am tiefsten
            let (t, mut stufen) = (Instant::now(), 0);
            while stufen < 3 {
                assert!(t.elapsed() < Duration::from_secs(3), "{m:?}: Das dritte Fenster erscheint nicht");
                stufen += u32::from(a.bild() > 0);
                std::thread::sleep(Duration::from_millis(1));
            }
            // Dabei malt es schon weiter
            WER.store(3, SeqCst);
            for fleck in 1..if zu { 5 } else { 200 } {
                malen_lassen(fleck);
                a.bild();
                a.vergleichen(&format!("{m:?}, beim Erscheinen gemalt, {fleck}"));
            }
            WER.store(1, SeqCst);
            if zu {
                // (ohne Übergang: Der zeichnete dort ohnehin neu)
                fenster::BEWEGUNG.store(false, SeqCst);
                kern::beende(pid);
            } else {
                let slot = sys::fenster_liste().iter().find(|f| f.pid == pid).unwrap().slot;
                sys::eingabe::verschieben(slot, 7, -60);
            }
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(250) {
                a.bild();
                std::thread::sleep(Duration::from_millis(5));
            }
            a.vergleichen(&format!("{m:?}, beim Erscheinen {}", if zu { "geschlossen" } else { "verschoben" }));
            fenster::BEWEGUNG.store(false, SeqCst);
            kern::beende(pid);
            std::thread::sleep(Duration::from_millis(100));
        }
        pids.into_iter().for_each(|p| {
            kern::beende(p);
        });
        std::thread::sleep(Duration::from_millis(200));
    }
}
