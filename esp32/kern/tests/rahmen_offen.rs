//! Wird ein Fenster aktiv oder inaktiv, während jemand sein Bild gesperrt
//! hält, bleibt sein Rahmen offen, und der Halter holt ihn nach. Tat er es
//! nicht, sah ein Fenster, dessen Programm nichts mehr zeichnet, für immer
//! falsch aus (zwei aktive Fenster, alter Titel). Wer auf ein Ereignis wartet,
//! zeichnet seinen Rahmen beim Fensterwechsel selbst: Auch dann stimmt er.
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};
use kern::kacheln::Kachelschirm;
use kern::mass::{self, Mass};
use kern::{KernAlloc, ProgrammEintrag, fenster, sys, thema};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static LAUF: AtomicBool = AtomicBool::new(false);

fn zeichnen(titel: &str) {
    sys::neuzeichnen(1);
    sys::fenster(40 << 16 | 499, 40 << 16 | 249, 0x33_DDEEFF, 0, Some(titel));
    sys::neuzeichnen(2);
}

fn still() {
    loop {
        if sys::warte_ereignis() == 1 {
            zeichnen("Still");
        }
    }
}

/// Wartet nur; jedes mit eigenem Platz und Titel.
fn eigen() {
    let n = kern::argumente().trim().parse::<u32>().unwrap_or(0);
    loop {
        if sys::warte_ereignis() == 1 {
            sys::neuzeichnen(1);
            sys::fenster((30 + n * 60) << 16 | 299, (20 + n * 40) << 16 | 179, 0x33_DDEEFF, 0, Some(&format!("Fenster {n}")));
            sys::neuzeichnen(2);
        }
    }
}

/// Zeichnet sich neu, ohne dass sich etwas ändert.
fn neu() {
    loop {
        if sys::warte_ereignis_max(1) == 1 {
            zeichnen("Neu");
        }
        while LAUF.load(SeqCst) {
            sys::neuzeichnen(1);
            sys::neuzeichnen(2);
        }
    }
}

/// Wartet Bild um Bild, ob sich etwas bewegen soll, und zeichnet nichts.
fn takt() {
    loop {
        if sys::warte_bild() == 1 {
            zeichnen("Takt");
        }
    }
}

/// Öffnet und schliesst ein Fenster: Das bisher aktive verliert den Kopf.
fn auf() {
    loop {
        if LAUF.load(SeqCst) {
            sys::fenster(100 << 16 | 299, 80 << 16 | 149, 0x33_FFEEDD, 0, Some("Auf"));
            sys::fenster_entfernen();
        } else {
            sys::warte_ereignis_max(1);
        }
    }
}

const fn eintrag(name: &'static str, start: fn()) -> ProgrammEintrag {
    ProgrammEintrag { name, heap_kb: 256, bild_kb: 0, stapel_kb: 128, start }
}
static P: &[ProgrammEintrag] = &[eintrag("still", still), eintrag("neu", neu), eintrag("auf", auf), eintrag("eigen", eigen), eintrag("takt", takt)];

/// `n` Runden: Ein Finger tippt die Fenster abwechselnd an, während `wer`
/// arbeitet; danach muss jeder Rahmen gezeichnet sein.
fn runden(wer: &str, n: usize) -> usize {
    let p = kern::starte_name(wer).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let (mut offen, mut schirm) = (0, Kachelschirm::<1>::default());
    for _ in 0..n {
        LAUF.store(true, SeqCst);
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(8) {
            fenster::mit_welt(|w| {
                let da: Vec<usize> = (0..w.slots.len()).filter(|&s| w.slots[s].as_ref().is_some_and(|f| f.fenster.is_some())).collect();
                for &s in &da {
                    // (als käme jedes Neuzeichnen von einem Tipp: Dann bleibt
                    // das alte Bild darüber stehen und wird verglichen)
                    w.slots[s].as_mut().unwrap().knopf_um = Some(kern::zeit::nanos());
                }
                let aktiv = w.aktiv();
                match da.iter().find(|&&s| Some(s) != aktiv) {
                    Some(&s) if wer == "auf" => w.titel_neu(s),
                    Some(&s) => w.aktivieren(s),
                    None => {}
                }
            });
            schirm.aktualisieren(0, &mut |_| ());
        }
        LAUF.store(false, SeqCst);
        std::thread::sleep(Duration::from_millis(5));
        schirm.aktualisieren(0, &mut |_| ());
        // (wer gerade nachziehen will, kommt auf einem vollen Rechner nicht
        // gleich dran: Offen ist, was offen bleibt)
        let noch = || fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.fenster.as_ref().is_some_and(|f| f.rahmen_offen)).count());
        let t = Instant::now();
        while noch() > 0 && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(5));
        }
        offen += noch();
        // (für die nächste Runde wieder sauber)
        fenster::mit_welt(|w| w.slots.iter_mut().flatten().filter_map(|f| f.fenster.as_mut()).for_each(|f| f.rahmen_offen = false));
    }
    kern::beende(p);
    std::thread::sleep(Duration::from_millis(100));
    offen
}

/// Vier wartende Programme wechseln `n`-mal dicht hintereinander (nach vorn,
/// verkleinert, gross). Danach sieht der Schirm aus wie frisch gezeichnet:
/// Liefert die Runden, in denen er es nicht tat.
fn wechseln(n: usize) -> Vec<(usize, usize)> {
    let p: Vec<u32> = (0..4).map(|i| kern::starte_mit(&P[3], &i.to_string()).unwrap()).collect();
    let mut schirm = Kachelschirm::<1>::default();
    // wartet, bis nichts mehr offen ist und zwei Bilder gleich sind
    let ruhig = |schirm: &mut Kachelschirm<1>| {
        let (t, mut bild) = (Instant::now(), Vec::new());
        while t.elapsed() < Duration::from_secs(5) {
            for _ in 0..6 {
                schirm.aktualisieren(0, &mut |_| ());
                std::thread::sleep(Duration::from_millis(10));
            }
            let offen = fenster::mit_welt(|w| w.slots.iter().flatten().any(|f| f.redraw || f.fenster.as_ref().is_some_and(|f| f.rahmen_offen && !f.abgelegt())));
            let neu = sys::foto().2;
            if !offen && neu == bild {
                break;
            }
            bild = neu;
        }
        bild
    };
    ruhig(&mut schirm);
    let (mut z, mut falsch) = (0x2545_F491_4F6C_DD1Du64, Vec::new());
    let mut zufall = |n: u64| {
        z ^= z << 13;
        z ^= z >> 7;
        z ^= z << 17;
        z % n
    };
    for runde in 0..n {
        for _ in 0..2 + zufall(10) {
            let p = p[zufall(4) as usize];
            match zufall(8) {
                0 => _ = sys::minimieren(1, p),
                1 => fenster::mit_welt(|w| {
                    let s = w.slots.iter().position(|f| f.as_ref().is_some_and(|f| f.pid == p)).unwrap();
                    w.maximieren_umschalten(s);
                }),
                _ => _ = sys::minimieren(3, p),
            }
            schirm.aktualisieren(0, &mut |_| ());
            std::thread::sleep(Duration::from_micros(zufall(4000)));
        }
        let ist = ruhig(&mut schirm);
        fenster::mit_welt(|w| w.alle_neu_zeichnen());
        fenster::wecken();
        let soll = ruhig(&mut schirm);
        // (Ein ganz verdecktes Fenster liegt ungefähr gepackt und mit altem
        // Rahmen da, bis man es wieder sieht. An den runden Ecken des ganzen
        // Fensters darüber scheint sein Rand durch: Die Ecken zählen nicht)
        let ecke = |i: usize| {
            let (b, h, r) = (mass::display().laenge(640), mass::display().laenge(360), mass::display().laenge(22));
            let (x, y) = (i as i32 % b, i as i32 / b);
            x.min(b - 1 - x) < r && y.min(h - 1 - y) < r
        };
        let anders = (0..ist.len()).filter(|&i| ist[i] != soll[i] && !ecke(i)).count();
        if anders > 0 {
            let wo = |i: usize| (i as i32 % mass::display().laenge(640), i as i32 / mass::display().laenge(640));
            let orte: Vec<_> = (0..ist.len()).filter(|&i| ist[i] != soll[i] && !ecke(i)).map(|i| (wo(i), ist[i], soll[i])).collect();
            let kasten = orte.iter().fold((i32::MAX, i32::MAX, 0, 0), |k, &((x, y), ..)| (k.0.min(x), k.1.min(y), k.2.max(x), k.3.max(y)));
            let lagen = fenster::mit_welt(|w| w.slots.iter().flatten().filter_map(|f| f.fenster.as_ref().map(|f| (f.x, f.y, f.w, f.h, f.stil, f.minimiert))).collect::<Vec<_>>());
            println!("Runde {runde}: Kasten {kasten:?} (Gerätepunkte), {:x?}, Fenster {lagen:?}", &orte[..orte.len().min(4)]);
            falsch.push((runde, anders));
        }
    }
    p.iter().for_each(|&p| _ = kern::beende(p));
    std::thread::sleep(Duration::from_millis(100));
    falsch
}

#[test]
fn kein_rahmen_bleibt_offen() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::SCHLICHT, SeqCst);
    fenster::BEWEGUNG.store(true, SeqCst);
    mass::display_setzen(Mass::ZWEI);
    fenster::bildschirm(640, 360);
    kern::starte_name("still").unwrap();
    let funde = ["neu", "auf"].map(|wer| (wer, runden(wer, 60)));
    assert_eq!(funde, [("neu", 0), ("auf", 0)], "Runden mit offenem Rahmen");
    assert_eq!(wechseln(40), [], "Runden mit falschem Rahmen (Runde, Punkte)");
    // Ist es inzwischen in der Leiste, gibt es auf dem Schirm nichts zu tun
    let mut schirm = Kachelschirm::<1>::default();
    let mut zeigen = |ms: u64| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            schirm.aktualisieren(0, &mut |_| ());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let p = kern::starte_name("neu").unwrap();
    zeigen(500);
    assert_eq!(sys::minimieren(1, p), 0);
    zeigen(500);
    fenster::mit_welt(|w| w.slots.iter_mut().flatten().filter(|f| f.pid == p).filter_map(|f| f.fenster.as_mut()).for_each(|f| f.rahmen_offen = true));
    LAUF.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(50));
    LAUF.store(false, SeqCst);
    // Auch wer auf Bilder statt auf Ereignisse wartet, holt ihn nach
    let p = kern::starte_name("takt").unwrap();
    zeigen(500);
    let offen = |neu: bool| {
        fenster::mit_welt(|w| {
            let f = w.slots.iter_mut().flatten().find(|f| f.pid == p).unwrap().fenster.as_mut().unwrap();
            f.rahmen_offen |= neu;
            f.rahmen_offen
        })
    };
    assert!(offen(true));
    let t = Instant::now();
    while offen(false) {
        assert!(t.elapsed() < Duration::from_secs(2), "Der Rahmen bleibt offen, solange es auf Bilder wartet");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(kern::neue_abstuerze(), []);
}
