//! Am Board holt die DMA Grund und zweites Bild einer Kachel, die CPU zeichnet
//! nur noch den Rest. Das muss Punkt für Punkt dasselbe geben wie ohne –
//! auch solange ein Fenster erscheint, geht oder am Rand übersteht.
use core::sync::atomic::Ordering::SeqCst;
use kern::fenster::{self, Grund, Schleier};
use kern::grafik::Puffer;
use kern::kacheln::{Auftrag, Kachelschirm, SCHLEIER_AB, kachel};
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, sys, thema};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn zeigen(x: u32, y: u32, w: u32, h: u32, farbe: u32) {
    zeigen_mit(0x33 << 24 | farbe, x, y, w, h);
}

fn zeigen_mit(stil: u32, x: u32, y: u32, w: u32, h: u32) {
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster(x << 16 | (w - 1), y << 16 | (h - 1), stil, 0, Some("Fenster"));
            // (kein Punkt wie der andere: Ein versetztes Bild fällt auf)
            sys::malen(|z| {
                for i in 0..h as i32 / 6 {
                    z.rechteck(12, 40 + 6 * i, w as i32 - 30, 3, 0x204060 + 0x01_0305 * i as u32);
                }
            });
            sys::neuzeichnen(2);
        }
    }
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 256, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[
    eintrag("voll", || zeigen(0, 0, 640, 312, 0xDDEEFF)),
    eintrag("voll2", || zeigen(0, 0, 640, 312, 0xFFEEDD)),
    eintrag("mitte", || zeigen(93, 31, 401, 203, 0xCCFFCC)),
    eintrag("rand", || zeigen(301, 101, 339, 231, 0x223344)),
    // eckig, und im Massstab 5/4 auf dem Schirm (373..780, 126..410) einen
    // Punkt breiter und höher als sein Bild (406 × 283)
    eintrag("@menu", || zeigen_mit(1 << 24 | 0x883311, 299, 101, 325, 227)),
];

fn holen(q: Grund, ziel: &mut [u16], kb: usize) {
    for y in 0..q.masse.1 {
        // SAFETY: Das Stück liegt im Bild, das der Auftrag gesperrt hält.
        let zeile = unsafe { std::slice::from_raw_parts(q.px.add(q.reihe(y) * q.b + q.x), q.masse.0) };
        ziel[(q.nach.1 + y) * kb + q.nach.0..][..q.masse.0].copy_from_slice(zeile);
    }
}

/// Jedes Stück mit und ohne Vorholen; liefert ihre Zahl und die Funde.
fn vergleichen(a: &Auftrag<'_>, [kachel, zweite, probe]: &mut [Puffer; 3], funde: &mut Vec<String>) {
    for i in 0..a.anzahl() {
        let g = kachel.mass.clip(a.stueck(i));
        let kb = kachel.gw();
        kachel.px.fill(0xF81F);
        zweite.px.fill(0x07E0);
        let grund = a.grund(i);
        if let Some(q) = grund {
            holen(q, &mut kachel.px, kb);
        }
        let schleier = a.schleier(i).filter(|(s, q)| matches!(s, Schleier::Direkt(_)) || q.masse.0 * q.masse.1 >= SCHLEIER_AB).map(|(s, q)| {
            holen(q, if matches!(s, Schleier::Direkt(_)) { &mut kachel.px } else { &mut zweite.px }, kb);
            (s, &zweite.px[..s.punkte(&q, kb)])
        });
        a.zeichnen_ueber(i, kachel, grund.is_some(), schleier);
        probe.px.fill(0xF81F);
        a.zeichnen(i, probe);
        let anders: Vec<String> = (0..(g.y1 - g.y0) as usize * kb).filter(|n| n % kb < (g.x1 - g.x0) as usize && kachel.px[*n] != probe.px[*n]).map(|n| format!("({}, {}) {:04X} statt {:04X}", n % kb, n / kb, kachel.px[n], probe.px[n])).collect();
        if !anders.is_empty() {
            funde.push(format!("{:?}, Grund {}, zweites {:?}: {} Punkte, {:?}", a.stueck(i), grund.is_some(), schleier.map(|s| s.0), anders.len(), &anders[..anders.len().min(6)]));
        }
    }
}

#[test]
fn mit_und_ohne_vorholen_gleich() {
    kern::init(&kern::PC, P);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    fenster::BEWEGUNG.store(true, SeqCst);
    let mut funde = Vec::new();
    for (m, h) in [(Mass::ZWEI, 360), (Mass::FUENF_VIERTEL, 384), (Mass::EINS, 360)] {
        for stil in [thema::GLAS, thema::SCHLICHT, thema::OLDSCHOOL] {
            thema::STIL.store(stil, SeqCst);
            mass::display_setzen(m);
            fenster::bildschirm(640, h);
            let (kw, kh) = kachel();
            let mut schirm = Kachelschirm::<3>::default();
            let mut ein = [0; 3].map(|_| Puffer::fuer_display(kw as usize, kh as usize, 0));
            let (mut n, mut bilder) = (0, 0);
            let mut lauf = |ms: u64, funde: &mut Vec<String>| {
                let t = Instant::now();
                while t.elapsed() < Duration::from_millis(ms) {
                    schirm.aktualisieren(n % 3, &mut |a| {
                        vergleichen(a, &mut ein, funde);
                        bilder += 1;
                    });
                    n += 1;
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            lauf(30, &mut funde);
            let pids: Vec<u32> = ["voll", "mitte", "voll2", "rand", "@menu"]
                .iter()
                .map(|p| {
                    let pid = kern::starte_name(p).unwrap();
                    lauf(260, &mut funde);
                    pid
                })
                .collect();
            for (i, &p) in pids.iter().enumerate() {
                sys::minimieren(1, p);
                lauf(120, &mut funde);
                sys::minimieren(3, p);
                lauf(200, &mut funde);
                fenster::mit_welt(|w| w.alle_neu_zeichnen());
                lauf(60, &mut funde);
                if i % 2 == 0 {
                    kern::beende(p);
                    lauf(150, &mut funde);
                }
            }
            pids.iter().for_each(|&p| {
                kern::beende(p);
            });
            lauf(200, &mut funde);
            assert!(bilder > 15, "{m:?}, Stil {stil}: nur {bilder} Bilder");
            assert!(funde.is_empty(), "{m:?}, Stil {stil}: {} Stücke anders als ohne Vorholen\n{}", funde.len(), funde[..funde.len().min(8)].join("\n"));
        }
    }
}
