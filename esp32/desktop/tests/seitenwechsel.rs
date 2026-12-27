//! Antippen: Was eine Seite vom alten Bild übernimmt (`sys::wie_vorher`), muss
//! genau so aussehen, als hätte das Programm es frisch gezeichnet. Je Schritt
//! ein Tipp mit Übergang, danach dasselbe ganz frisch gezeichnet.
//!
//! `KACHEL_MASS=5` bzw. `=4`: anderer Massstab (Vorgabe 2, Waveshare).
mod rollen_gemeinsam;

use core::sync::atomic::Ordering::Relaxed;
use kern::KernAlloc;
use kern::abgang::{IMMER_FRISCH, UEBERNOMMEN};
use kern::fenster::BEWEGUNG;
use kern::mass::Mass;
use rollen_gemeinsam::{Geraet, ausschnitt, foto, sys_neu};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Programm, Parameter, Knöpfe reihum, so viele davon müssen übernehmen.
const FAELLE: &[(&str, &str, &[u32], u32)] = &[("einstellungen", "style", &[203, 204, 202, 206, 207, 208, 206, 206], 4)];

/// Das Fenster ohne seine runden Ecken: Die mischen sich bei jedem Zeichnen
/// mit dem, was dort schon steht.
fn inneres(d: &Geraet) -> kern::grafik::Clip {
    let c = d.fenster();
    let rand = d.m.kante(20);
    kern::grafik::Clip { x0: c.x0 + rand, y0: c.y0 + rand, x1: c.x1 - rand, y1: c.y1 - rand }
}

#[test]
fn uebernommenes_ist_wie_frisch_gezeichnet() {
    let m = match std::env::var("KACHEL_MASS").as_deref() {
        Ok("5") => Mass::FUENF_VIERTEL,
        Ok("4") => Mass::EINS,
        _ => Mass::ZWEI,
    };
    let mut d = Geraet::neu("seitenwechsel", m, |_| ());
    for (stil, dunkel) in [(kern::thema::GLAS, false), (kern::thema::SCHLICHT, false), (kern::thema::GLAS, true)] {
        let _ = desktop::konfig::design_setzen(if dunkel { desktop::konfig::Design::Dunkel } else { desktop::konfig::Design::Hell });
        d.stil(stil);
        for &(name, parameter, knoepfe, mindestens) in FAELLE {
            BEWEGUNG.store(true, Relaxed);
            let pid = d.starten(name, parameter);
            let mut mit = 0;
            for &id in knoepfe {
                d.ohne_mitteilung();
                let vorher = UEBERNOMMEN.load(Relaxed);
                d.druecken(name, id);
                mit += u32::from(UEBERNOMMEN.load(Relaxed) != vorher);
                let c = inneres(&d);
                let (ist, bild) = (ausschnitt(d.a.bild(), c), d.a.bild().clone());
                IMMER_FRISCH.store(true, Relaxed);
                let vorher = UEBERNOMMEN.load(Relaxed);
                sys_neu();
                d.ruhe(300);
                assert_eq!(UEBERNOMMEN.load(Relaxed), vorher, "alles neu gezeichnet");
                IMMER_FRISCH.store(false, Relaxed);
                let soll = ausschnitt(d.a.bild(), c);
                let n = ist.iter().zip(&soll).filter(|(a, b)| a != b).count();
                if n > 0 {
                    let (i, w) = (ist.iter().zip(&soll).position(|(a, b)| a != b).unwrap(), (c.x1 - c.x0) as usize);
                    foto(&bild, &format!("{name}_{id}_ist"));
                    foto(d.a.bild(), &format!("{name}_{id}_soll"));
                    panic!("{name}, Stil {stil}, dunkel {dunkel}, Knopf {id}: {n} Punkte anders, der erste bei ({}, {}) im Inneren", i % w, i / w);
                }
            }
            assert!(mit >= mindestens, "{name}, Stil {stil}: nur {mit} von {} Mal übernommen", knoepfe.len());
            d.beenden(pid);
        }
    }
    let _ = std::fs::remove_dir_all(&d.wurzel);
}
