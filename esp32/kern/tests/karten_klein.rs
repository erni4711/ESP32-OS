//! Karten der App-Übersicht unterwegs: In jeder Grösse, aus dem Fenster selbst
//! wie aus seinem verkleinerten Bild, zeigt der Schirm dasselbe, ob die DMA
//! ihre Teile bringt oder die CPU alles allein zeichnet.

use kern::fenster::{BEWEGUNG, Grund, Schleier};
use kern::grafik::Puffer;
use kern::kacheln::{Kachelschirm, SCHLEIER_AB, kachel};
use kern::mass::{self, Mass};
use kern::sys::{self, Schirm};
use kern::vorschau::{self, Bild};
use kern::{KernAlloc, ProgrammEintrag, thema};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Slots der beiden Fenster, die als Karten zu sehen sind.
static GEZEIGT: [AtomicUsize; 2] = [const { AtomicUsize::new(usize::MAX) }; 2];
/// Welche Lage die Karten einnehmen sollen und welche sie haben.
static SOLL: AtomicUsize = AtomicUsize::new(0);
static IST: AtomicUsize = AtomicUsize::new(usize::MAX);

const KLEIN: (i32, i32, i32, i32) = (40, 60, 236, 124);

/// Ein grosses Fenster mit einem Muster, an dem jede Stelle zu erkennen ist.
fn muster() {
    sys::neuzeichnen(1);
    sys::fenster(639, 311, 0x33_000000, 0, Some("Muster"));
    sys::malen(|z| {
        for y in 0..312 {
            for x in 0..160 {
                z.rechteck(x * 4, y, 4, 1, (x as u32) << 16 | (y as u32 & 0xFF) << 8 | (x * y) as u32 & 0xFF);
            }
        }
    });
    sys::neuzeichnen(2);
    loop {
        sys::warte_ereignis_max(5);
    }
}

/// (x, y, Breite, Höhe) in Gerätepunkten, Radius, Deckung.
fn lagen(m: Mass) -> Vec<Vec<(usize, [i32; 4], i32, u32)>> {
    let klein = m.clip(kern::grafik::Clip { x0: KLEIN.0, y0: KLEIN.1, x1: KLEIN.0 + KLEIN.2, y1: KLEIN.1 + KLEIN.3 });
    let (kb, kh) = (klein.x1 - klein.x0, klein.y1 - klein.y0);
    let (gx, gy, gb, gh) = vorschau::lage(GEZEIGT[0].load(SeqCst)).map(|(x, y, w, h)| (m.kante(x), m.kante(y), m.kante(x + w) - m.kante(x), m.kante(y + h) - m.kante(y))).unwrap();
    let mut v = vec![
        // genau das verkleinerte Bild, verschoben und unter dem Finger
        vec![(0, [klein.x0, klein.y0, kb, kh], 12, 32)],
        vec![(0, [klein.x0 + 3, klein.y0 - 7, kb, kh], 12, 32), (1, [klein.x0 + kb - 30, klein.y0 + 11, kb, kh], 12, 32)],
        vec![(1, [klein.x0 + 5, klein.y0 + 2, kb * 19 / 20, kh * 19 / 20], 12, 32)],
        vec![(1, [klein.x0 + 5, klein.y0 + 2, kb * 17 / 20, kh * 17 / 20], 12, 13), (0, [klein.x0 + 50, klein.y0 + 20, kb, kh], 12, 20)],
        // das ganze Fenster, Punkt für Punkt
        vec![(0, [gx, gy, gb, gh], 0, 32)],
    ];
    // unterwegs, von oben links zur Karte
    for t in [98, 90, 80, 72, 66, 55, 51, 45, 30, 10] {
        let ort = |i: usize, x: i32| (i, [x, 9, gb * t / 100, gh * t / 100], 12, 32);
        v.push(vec![ort(1, gb / 3), ort(0, 2)]);
    }
    v
}

fn uebersicht() {
    sys::neuzeichnen(1);
    sys::fenster(639, 311, 0x01_000000, 0, Some("Karten"));
    sys::malen(|z| {
        for y in 0..312 {
            z.rechteck(0, y, 640, 1, 0x20_4060 + y as u32 / 2);
        }
    });
    sys::neuzeichnen(2);
    let fuer = vorschau::hier().unwrap();
    for s in &GEZEIGT {
        let da = |ziel| vorschau::bereit(fuer, s.load(SeqCst), ziel);
        assert!(!da(KLEIN));
        vorschau::verkleinern(fuer, s.load(SeqCst), KLEIN, &|| true);
        assert!(!da(KLEIN), "trotz Halt fertig");
        vorschau::verkleinern(fuer, s.load(SeqCst), KLEIN, &|| false);
        assert!(da(KLEIN) && !da((KLEIN.0, KLEIN.1, KLEIN.2 / 2, KLEIN.3 / 2)));
    }
    let lagen = lagen(mass::display());
    loop {
        let i = SOLL.load(SeqCst);
        if i < lagen.len() && IST.load(SeqCst) != i {
            let karten: Vec<Bild> = lagen[i].iter().map(|&(s, [x, y, w, h], r, deckung)| Bild { slot: GEZEIGT[s].load(SeqCst), ziel: (x, y, w, h), r, deckung, glatt: false }).collect();
            vorschau::stellen(&karten);
            IST.store(i, SeqCst);
        }
        sys::warte_ereignis_max(1);
    }
}

static P: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "muster", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: muster },
    ProgrammEintrag { name: "karten", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: uebersicht },
];

fn warten(was: &str, mut f: impl FnMut() -> bool) {
    let bis = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < bis, "{was}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn holen(q: Grund, ziel: &mut [u16], breit: usize) {
    let ((zx, zy), (b, h)) = (q.nach, q.masse);
    assert!(q.x + b <= q.b && q.y + h <= q.h && zx + b <= breit, "{q:?}");
    for y in 0..h {
        // SAFETY: Das Stück liegt im Bild, das der Auftrag gesperrt hält.
        let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), b) };
        ziel[(zy + y) * breit + zx..][..b].copy_from_slice(zeile);
    }
}

/// Das ganze Bild, ein Stück nach dem anderen wie am Board; liefert dazu, wie
/// viele Stücke gleich als Ganzes kamen und bei wie vielen die Karte daneben.
fn wie_am_board(m: Mass) -> (Puffer, usize, usize) {
    let (kw, kh) = kachel();
    let mut stueck = Puffer::fuer_display(kw as usize, kh as usize, 0);
    let mut zweite = vec![0u16; stueck.px.len()];
    let mut fb = Puffer::fuer_display(640, kern::fenster::hoehe() as usize, 0);
    let (mut ganz, mut daneben) = (0, 0);
    Kachelschirm::<1>::default().aktualisieren(0, &mut |a| {
        for i in 0..a.anzahl() {
            let r = a.stueck(i);
            assert!(r.x0 % 4 == 0 && r.y0 % 4 == 0 && r.x1 - r.x0 <= kw && r.y1 - r.y0 <= kh, "{r:?}");
            let g = m.clip(r);
            stueck.px.fill(0xF81F);
            zweite.fill(0xF81F);
            let gw = stueck.gw();
            let grund = a.grund(i);
            if let Some(q) = grund {
                holen(q, &mut stueck.px, gw);
            }
            let schleier = a.schleier(i).filter(|(_, q)| q.masse.0 * q.masse.1 >= SCHLEIER_AB).map(|(s, q)| {
                holen(q, &mut zweite, s.zeile(&q, gw));
                daneben += usize::from(matches!(s, Schleier::Karte(_)));
                (s, &zweite[..s.punkte(&q, gw)])
            });
            ganz += usize::from(grund.is_some() && schleier.is_none());
            a.zeichnen_ueber(i, &mut stueck, grund.is_some(), schleier);
            let (fw, b) = (fb.gw(), (g.x1 - g.x0) as usize);
            for y in 0..(g.y1 - g.y0) as usize {
                fb.px[(g.y0 as usize + y) * fw + g.x0 as usize..][..b].copy_from_slice(&stueck.px[y * gw..][..b]);
            }
        }
    });
    (fb, ganz, daneben)
}

#[test]
fn karten_wie_von_der_cpu() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    BEWEGUNG.store(false, SeqCst);
    for m in [Mass::FUENF_VIERTEL, Mass::ZWEI, Mass::EINS] {
        mass::display_setzen(m);
        kern::fenster::bildschirm(640, 360);
        let mut schirm = Schirm::default();
        IST.store(usize::MAX, SeqCst);
        SOLL.store(0, SeqCst);
        let slot = |pid: u32| sys::fenster_liste().iter().find(|f| f.pid == pid).map(|f| f.slot);
        let muster: Vec<u32> = GEZEIGT
            .iter()
            .map(|g| {
                let pid = kern::starte_name("muster").unwrap();
                warten("Fenster", || slot(pid).is_some() && !sys::fenster_liste().is_empty());
                g.store(slot(pid).unwrap(), SeqCst);
                std::thread::sleep(Duration::from_millis(200));
                pid
            })
            .collect();
        let karten = kern::starte_name("karten").unwrap();
        for (i, l) in lagen(m).iter().enumerate() {
            SOLL.store(i, SeqCst);
            warten("Lage", || IST.load(SeqCst) == i);
            while schirm.aktualisieren().unwrap().is_some() {}
            let (fb, ganz, daneben) = wie_am_board(m);
            let (b, _, soll) = sys::foto();
            let anders: Vec<usize> = (0..soll.len()).filter(|&i| soll[i] != kern::grafik::von565(fb.px[i])).collect();
            if let Some(&p) = anders.first() {
                panic!("{m:?}, Lage {i} {l:?}: {} Punkte anders, der erste bei {:?}: {:06x} statt {:06x}", anders.len(), (p % b, p / b), kern::grafik::von565(fb.px[p]), soll[p]);
            }
            eprintln!("{m:?}, Lage {i}: {ganz} am Stück, {daneben} mit der Karte daneben");
            match i {
                // (alles, was die Karte ganz deckt, kommt fertig)
                0 | 1 | 4 => assert!(ganz > 0, "Lage {i}"),
                2 | 3 | 5..=8 => assert!(daneben > 8, "{m:?}, Lage {i}: nur {daneben}"),
                _ => {}
            }
        }
        for pid in muster.into_iter().chain([karten]) {
            kern::beende(pid);
            warten("Ende", || kern::liste().iter().all(|p| p.pid != pid));
        }
    }
}
