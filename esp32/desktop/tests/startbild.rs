//! Öffnet ein Programm, dessen Inhalt auf sich warten lässt, steht zuerst sein
//! leeres Fenster da (`kern/src/startbild.rs`), auch das unter dem Finger
//! vorbereitete. Am Ende ist es dasselbe Bild wie ohne.
//!
//! `STARTBILD_FOTOS=1` legt den Ablauf nach `<temp>/rollen_bilder`.
mod rollen_gemeinsam;

use kern::fenster::BEWEGUNG;
use kern::mass::Mass;
use kern::startbild::{GEZEIGT, TEST_LANGSAM};
use kern::{KernAlloc, sys};
use rollen_gemeinsam::Geraet;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Programme; ob ihr Fenster die Arbeitsfläche füllt, und ob es schon dasteht,
/// bevor sie laden, was sie zeichnen (`sys::fenster_voraus`).
const PROGRAMME: [(&str, bool, bool); 7] = [
    ("einstellungen", true, false),
    ("umrechner", true, false),
    ("dateimanager", true, false),
    ("notizen", true, true),
    ("rechner", false, false),
    ("schach", true, true),
    ("solitaer", true, true),
];

fn steht() -> bool {
    kern::fenster::mit_welt(|w| w.startbild_steht())
}

/// Das Programm öffnen wie mit dem Finger: Er liegt `halten` ms auf dem Symbol.
fn oeffnen(p: &str, halten: u64) -> u32 {
    let ort = desktop::shell::symbol_mitte("rechner").expect("Symbol");
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(halten) {
        sys::eingabe::leuchten(Some(ort));
        std::thread::sleep(Duration::from_millis(5));
    }
    sys::eingabe::leuchten(None);
    kern::starte_mit(desktop::PROGRAMME.iter().find(|e| e.name == p).unwrap(), "").unwrap()
}

#[test]
fn leeres_fenster_zuerst() {
    let fotos = std::env::var_os("STARTBILD_FOTOS").is_some();
    let m = match std::env::var("KACHEL_MASS").as_deref() {
        Ok("4") => Mass::EINS,
        Ok("8") => Mass::ZWEI,
        _ => Mass::FUENF_VIERTEL,
    };
    let mut d = Geraet::neu(&format!("startbild{}", m.viertel()), m, |_| {});
    for (stil, dunkel) in [(1, false), (1, true), (0, false)] {
        d.stil(stil);
        let _ = desktop::konfig::design_setzen(if dunkel { desktop::konfig::Design::Dunkel } else { desktop::konfig::Design::Hell });
        d.ruhe(700);
        for (p, voll, voraus) in PROGRAMME {
            let wer = format!("{p}, Stil {stil}, dunkel {dunkel}, {m:?}");
            // ohne Bewegung: So muss es am Ende aussehen
            BEWEGUNG.store(false, SeqCst);
            TEST_LANGSAM.store(0, SeqCst);
            let pid = d.starten(p, "");
            d.ohne_mitteilung();
            d.ruhe(300);
            let soll = d.a.bild().clone();
            d.beenden(pid);
            BEWEGUNG.store(true, SeqCst);
            for halten in [0, 400] {
                TEST_LANGSAM.store(500, SeqCst);
                let (gezeigt, genutzt) = (GEZEIGT.load(SeqCst), kern::vorrat::GENUTZT.load(SeqCst));
                let pid = oeffnen(p, halten);
                let (t, mut n, mut leer) = (Instant::now(), 0, None);
                while leer.is_none() || steht() {
                    assert!(t.elapsed() < Duration::from_secs(10), "{wer}: Das leere Fenster kommt nicht oder geht nicht mehr");
                    if d.bild(None) && fotos && halten > 0 {
                        n += 1;
                        rollen_gemeinsam::foto(d.a.bild(), &format!("start_{p}_{stil}{}_{}_{n:02}", if dunkel { "dunkel" } else { "hell" }, m.viertel()));
                    }
                    if steht() {
                        leer = Some(d.a.bild().clone());
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                for _ in 0..if fotos { 30 } else { 0 } {
                    if d.bild(None) && halten > 0 {
                        n += 1;
                        rollen_gemeinsam::foto(d.a.bild(), &format!("start_{p}_{stil}{}_{}_{n:02}", if dunkel { "dunkel" } else { "hell" }, m.viertel()));
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                TEST_LANGSAM.store(0, SeqCst);
                d.ruhe(500);
                assert_eq!(GEZEIGT.load(SeqCst) - gezeigt, 1, "{wer}, nach {halten} ms: Das leere Fenster kam nicht zuerst");
                assert_eq!(kern::vorrat::GENUTZT.load(SeqCst) - genutzt, u32::from(halten > 0 && voll) + u32::from(voraus), "{wer}, nach {halten} ms: Den Grund gab es zweimal");
                let leer = leer.expect("leeres Fenster");
                assert!(leer.px != soll.px, "{wer}: Es war nie leer");
                let ist = d.a.bild();
                // (in der Leiste läuft die Uhr weiter; an den runden Ecken im
                // Glas mischt das Bild vom Vorrat den Titel ein zweites Mal)
                let unten = m.kante(kern::fenster::mit_welt(|w| w.arbeitsflaeche.3 + 1)) as usize;
                // (die Karten liegen jedes Mal anders)
                let unten = if p == "solitaer" { 0 } else { unten };
                let anders: Vec<_> = (0..unten * soll.gw()).filter(|&i| rollen_gemeinsam::abstand(ist.px[i], soll.px[i]) > 2).map(|i| (i % soll.gw(), i / soll.gw())).collect();
                if !anders.is_empty() {
                    rollen_gemeinsam::foto(ist, "startbild_ist");
                    rollen_gemeinsam::foto(&soll, "startbild_soll");
                    panic!("{wer}, nach {halten} ms: {} Punkte anders als ohne Bewegung, ab {:?} bis {:?}", anders.len(), anders[0], anders[anders.len() - 1]);
                }
                d.beenden(pid);
            }
        }
    }
}
