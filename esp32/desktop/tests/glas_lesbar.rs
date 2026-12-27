//! Z151: Schrift auf dem Desktop bleibt lesbar, auch wenn das Hintergrundbild
//! nicht zum Design passt: helles Design über einem dunklen Verlauf und einem
//! Foto, das oben hell und unten dunkel ist.

use core::sync::atomic::Ordering::Relaxed;
use desktop::konfig::{self, Hintergrund};
use kern::dunkel::helligkeit;
use kern::{KernAlloc, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "Zeitüberschreitung: {was}");
        warten(20);
    }
}

/// Dunkelster, mittlerer und hellster Punkt eines Rechtecks auf dem Schirm.
fn hell((x, y, w, h): (usize, usize, usize, usize)) -> (i32, i32, i32) {
    let (b, _, px) = sys::foto();
    let v: Vec<i32> = (y..y + h).flat_map(|j| (x..x + w).map(move |i| (i, j))).map(|(i, j)| helligkeit(px[j * b as usize + i])).collect();
    (*v.iter().min().unwrap(), v.iter().sum::<i32>() / v.len() as i32, *v.iter().max().unwrap())
}

/// Uhr-Widget (Innenfläche) und die Uhr rechts in der Taskleiste.
const WIDGET: (usize, usize, usize, usize) = (446, 14, 150, 60);
const STREIFEN: usize = 12;
const LEISTE: (usize, usize, usize, usize) = (580, 328, 48, 18);

#[test]
fn schrift_passt_zum_hintergrundbild() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_glas_lesbar_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nwidgets=1\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600 + 35 * 60);
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    assert!(konfig::stil_setzen(0) && konfig::design_setzen(konfig::Design::Hell) && konfig::klarheit_setzen(0));

    // heller Hintergrund: dunkle Schrift auf hellem Glas
    konfig::hintergrund_setzen(Hintergrund::Motiv(0));
    for (was, l) in [("Widget", WIDGET), ("Leiste", LEISTE)] {
        bis(|| matches!(hell(l), (a, m, _) if a < 70 && m > 140), &format!("{was} hell: {:?}", hell(l)));
    }
    // dunkler Verlauf im selben Design: helle Schrift auf dunklem Glas
    konfig::hintergrund_setzen(Hintergrund::Verlauf(3));
    for (was, l) in [("Widget", WIDGET), ("Leiste", LEISTE)] {
        bis(|| matches!(hell(l), (_, m, c) if c > 225 && m < 120), &format!("{was} dunkel: {:?}", hell(l)));
    }
    assert!(!kern::dunkel::AN.load(Relaxed), "das Design bleibt hell");
    // auch die einfarbigen Symbole: helles Zeichen auf dunkler Kachel
    assert!(konfig::symbole_setzen(desktop::symbole::GLAS));
    let zeichen = || {
        let (b, _, px) = sys::foto();
        (22..54).flat_map(|j| (43..75).map(move |i| j * b as usize + i)).filter(|&p| helligkeit(px[p]) > 200).count()
    };
    bis(|| zeichen() > 250, &format!("Symbol hell: {}", zeichen()));
    // im dunklen Design immer dunkel, auch über dem hellen Bild
    let mut weiss = kolibri::dekoder::Rgba { w: 640, h: 360, px: vec![0xFFFF_FFFF; 640 * 360], delay: 0 };
    assert!(konfig::hintergrund_vorbereiten(&weiss, 640, 360));
    konfig::hintergrund_setzen(Hintergrund::Bild("/sys/weiss.png".into()));
    assert!(konfig::design_setzen(konfig::Design::Dunkel));
    for (was, l) in [("Widget", WIDGET), ("Leiste", LEISTE)] {
        bis(|| matches!(hell(l), (_, m, c) if c > 225 && m < 120), &format!("{was} über Weiss: {:?}", hell(l)));
    }

    // Foto mit Kanten unter den Namen der Symbole: Sie sind weiss mit dunklem
    // Saum, auf beiden Seiten zu lesen
    assert!(konfig::design_setzen(konfig::Design::Hell));
    for (i, p) in weiss.px.iter_mut().enumerate() {
        // senkrechte Streifen
        *p = if i % 640 / STREIFEN % 2 == 0 { 0xFFFF_FFFF } else { 0xFF10_1820 };
    }
    assert!(konfig::hintergrund_vorbereiten(&weiss, 640, 360));
    konfig::hintergrund_setzen(Hintergrund::Bild("/sys/streifen.png".into()));
    // (zwischen Symbolen und Leiste steht nur das Bild)
    bis(|| matches!(hell((200, 200, 60, 8)), (a, _, c) if a < 60 && c > 230), "Streifen stehen");
    // Name unter dem ersten Symbol, je Streifen: hell braucht Dunkles darin,
    // dunkel braucht Weisses
    let name = (46, 62, 28, 14);
    bis(
        || {
            let (b, _, px) = sys::foto();
            let (mut auf_hell, mut auf_dunkel) = (0, 0);
            for j in name.1..name.1 + name.3 {
                for i in name.0..name.0 + name.2 {
                    let l = helligkeit(px[j * b as usize + i]);
                    // (der Übergang zwischen zwei Streifen zählt nicht)
                    if !(3..STREIFEN - 3).contains(&(i % STREIFEN)) {
                        continue;
                    }
                    if i / STREIFEN % 2 == 0 { auf_hell += i32::from(l < 80) } else { auf_dunkel += i32::from(l > 200) }
                }
            }
            auf_hell > 15 && auf_dunkel > 8
        },
        "Name auf Streifen",
    );
}
