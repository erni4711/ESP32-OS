//! Eine Liste folgt dem Finger auch, während ihr Programm rechnet: Es wandert
//! das Bild des Fensters. Sie bleibt dann stehen, wo sie losgelassen wurde, ein
//! Tipp trifft, was unter dem Finger steht, und bekommt sie keinen Speicher
//! fürs Rollen, landet sie trotzdem dort.

use kern::grafik::{TEST_SYSTEM_FREI, TEST_SYSTEM_GESAMT};
use kern::mass::{self, Mass};
use kern::rollflaeche::{self, Auftrag, Grenzen, Sicht};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema, zeit};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const ZEILE: i32 = 40;
/// Es rechnet und holt nichts ab.
static RECHNET: AtomicBool = AtomicBool::new(false);
/// Dort steht die Liste laut Programm, und diese Zeile wurde angetippt (+1).
static OBEN: AtomicI32 = AtomicI32::new(0);
static GETIPPT: AtomicU32 = AtomicU32::new(0);

fn liste() {
    let l = (10, 6, 421, 240);
    let s = Sicht { nr: 0, seite: 0, l, inhalt: 60 * ZEILE, zeilen: (0, ZEILE), grenzen: Grenzen::KEINE, leiste: (0, 0, 0, 0), leiste_rand: 0, leiste_alt: None, eigener_grund: false, kanten: false, deckend: None };
    let malen = |oben: i32, von: i32, bis: i32| {
        sys::malbereich(Some(l));
        for i in von / ZEILE..=(bis - 1) / ZEILE {
            let y = l.1 + i * ZEILE - oben;
            sys::malen(|z| z.rechteck(l.0, y, l.2, ZEILE, (i as u32 + 1).wrapping_mul(0x12_3457) & 0xFF_FFFF));
            // (Breite und Höhe wie bei KolibriOS um eins kleiner)
            sys::knopf((l.0 << 16 | l.2 - 1) as u32, (y as u32) << 16 | (ZEILE - 1) as u32, 100 + i as u32 | 0x4000_0000, 0);
        }
        sys::malbereich(None);
    };
    let neu = |oben: &mut i32| {
        sys::neuzeichnen(1);
        sys::fenster(70 << 16 | 460, 40 << 16 | 290, 0x33_DDEEFF, 0, Some("Liste"));
        *oben = rollflaeche::lage(0, 0, *oben);
        malen(*oben, *oben, *oben + l.3);
        rollflaeche::anmelden(s, *oben);
        sys::neuzeichnen(2);
    };
    let mut oben = 0;
    loop {
        while RECHNET.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        match sys::warte_ereignis_max(1) {
            1 => neu(&mut oben),
            3 => GETIPPT.store((sys::knopf_id() >> 8) - 99, SeqCst),
            6 => {
                // (rollt selbst)
                let weg = sys::rollen().1;
                if weg != 0 {
                    oben = (oben + weg).clamp(0, 60 * ZEILE - l.3);
                    neu(&mut oben);
                }
            }
            _ => {}
        }
        loop {
            match rollflaeche::auftrag(0) {
                Auftrag::Nichts | Auftrag::Grund => break,
                Auftrag::Streifen(t) => malen(t.oben, t.von, t.bis),
                Auftrag::Stand(o) => oben = o,
                Auftrag::Neu(o) => {
                    oben = o;
                    neu(&mut oben);
                }
            }
        }
        OBEN.store(oben, SeqCst);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag { name: "liste", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: liste }];

fn bis(was: &str, f: impl Fn() -> bool) {
    let ende = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < ende, "{was}: {:?}, Lage {}, Zeile {}", rollflaeche::stand(), OBEN.load(SeqCst), GETIPPT.load(SeqCst));
        takt();
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn ms() -> u64 {
    zeit::nanos() / 1_000_000
}

fn takt() {
    sys::eingabe::roll_takt(ms(), false);
}

/// 120 Punkte nach oben wischen, stehen bleiben, loslassen.
fn wischen() {
    sys::eingabe::roll_fassen(250, 200, ms());
    for i in 0..30 {
        sys::eingabe::roll_ziehen((250, 200), (0, 4 * i + 4), i == 0, true, ms());
        sys::eingabe::roll_takt(ms(), true);
        std::thread::sleep(Duration::from_millis(4));
    }
    sys::eingabe::roll_los((0.0, 0.0), ms());
}

/// Farbe der Liste in Höhe `y` auf dem Schirm.
fn farbe(y: i32) -> u32 {
    let (b, _, px) = sys::foto();
    let m = mass::display();
    px[m.kante(y) as usize * b + m.kante(300) as usize]
}

#[test]
fn folgt_auch_wenn_das_programm_rechnet() {
    kern::init(&kern::PC, P);
    let frei = |n: usize| [&TEST_SYSTEM_FREI, &TEST_SYSTEM_GESAMT].iter().for_each(|t| t.store(n, SeqCst));
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    for (m, h) in [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)] {
        mass::display_setzen(m);
        fenster::bildschirm(640, h);
        for ring in [true, false] {
            let was = format!("{m:?}, Ring {ring}");
            frei(usize::MAX / 2);
            let pid = kern::starte_name("liste").unwrap();
            bis(&was, rollflaeche::zu_rollen);
            let davor = farbe(200);
            RECHNET.store(true, SeqCst);
            std::thread::sleep(Duration::from_millis(30));
            frei(if ring { usize::MAX / 2 } else { 0 });
            wischen();
            bis(&was, || rollflaeche::stand().is_none_or(|s| s.ruht));
            let steht = farbe(150);
            assert_ne!(farbe(200), davor, "{was}: nicht gefolgt");
            // sie wartet, bis das Programm Zeit hat, auch länger
            let seit = Instant::now();
            while seit.elapsed() < Duration::from_millis(3300) {
                takt();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(farbe(150), steht, "{was}: zurückgesprungen");
            // Tipp auf das, was dort jetzt steht
            GETIPPT.store(0, SeqCst);
            for t in [1, 0] {
                sys::eingabe::maus(250, 150, t);
                std::thread::sleep(Duration::from_millis(20));
            }
            RECHNET.store(false, SeqCst);
            bis(&was, || rollflaeche::stand().is_none() && GETIPPT.load(SeqCst) != 0 && OBEN.load(SeqCst) != 0);
            std::thread::sleep(Duration::from_millis(150));
            takt();
            let oben = OBEN.load(SeqCst);
            println!("{was}: Lage {oben}, Zeile {}", GETIPPT.load(SeqCst));
            assert!((100..=130).contains(&oben), "{was}: Lage {oben} statt 120");
            assert_eq!(farbe(150), steht, "{was}: steht woanders");
            // (Kopf 24, Rahmen 5: der Inhalt beginnt bei 40)
            let zeile = (150 - 40 - 6 + oben) / ZEILE + 1;
            assert!((zeile - 1..=zeile).contains(&(GETIPPT.load(SeqCst) as i32)), "{was}: Zeile {} statt {zeile}", GETIPPT.load(SeqCst));
            kern::beende(pid);
            OBEN.store(0, SeqCst);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
