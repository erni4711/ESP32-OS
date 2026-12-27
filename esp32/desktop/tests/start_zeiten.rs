//! Messung am PC: die Stufen des Starts einzeln, kalt und warm.
//!
//! cargo test --profile sim --test start_zeiten -- --ignored --nocapture

use desktop::konfig::Hintergrund;
use kern::{KernAlloc, sys};
use std::time::Instant;

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn stufe<R>(name: &str, f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let r = f();
    println!("{name:<34} {:8.2} ms", t.elapsed().as_secs_f64() * 1000.0);
    r
}

#[test]
#[ignore = "Messung, kein Test"]
fn start_zeiten() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_startz_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=en\nstyle=0\n").unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    let mass = if std::env::var("ZEITEN_MASS").as_deref() == Ok("5") { kern::mass::Mass::FUENF_VIERTEL } else { kern::mass::Mass::ZWEI };
    kern::mass::display_setzen(mass);
    let h = if mass == kern::mass::Mass::ZWEI { 360 } else { 384 };
    kern::fenster::bildschirm(640, h);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &wurzel);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    stufe("konfig::laden kalt", desktop::konfig::laden);
    stufe("konfig::laden warm", desktop::konfig::laden);
    let mut z = kern::grafik::Puffer::fuer_display(640, h as usize, 0);
    for lauf in ["kalt", "warm"] {
        let g = kern::mass::punkte(120);
        let l = stufe(&format!("Logo {lauf}: rechnen"), || desktop::logo::in_toenen(g, true));
        stufe("  auftragen", || kern::grafik::Zeichner::neu(&mut z).bild_geraet(&l.px, g, g, 200, 60));
        stufe("  Name", || desktop::ui::z_mitte(&mut kern::grafik::Zeichner::neu(&mut z), 0, 200, 640, desktop::ui::Schrift::Riesig, desktop::shell::NAME, 0xFFFFFF));
    }
    let p = stufe("Hintergrund (Software-JPEG)", || desktop::shell::hintergrund_puffer(&Hintergrund::Motiv(0), false, 640, h));
    let mut q = Vec::new();
    let px: Vec<u32> = p.px.iter().map(|&c| kern::grafik::von565(c)).collect();
    let b = p.gw();
    stufe("  davon Rastern", || q.extend(px.iter().enumerate().map(|(i, c)| kern::glas::raster565((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32, (i % b) as i32, (i / b) as i32))));
    std::hint::black_box(&q);
    let k = stufe("Kulisse", || kern::glas::Kulisse::neu(p, 0, 0, 18)).unwrap();
    kern::glas::desktop_setzen(Some(k));
    stufe("Akzent", desktop::akzent::nachfuehren);
    stufe("Skin", kern::skin::neu_anwenden);
    stufe("Widgets: Stand kalt", desktop::widgets::stand);
    stufe("Widgets: Stand warm", desktop::widgets::stand);
    let f = kern::thema::farben();
    for (n, a) in desktop::anwendungen().iter().enumerate().take(6) {
        stufe(&format!("Symbol {n} ({})", a.programm), || desktop::symbole::bereit_auf(f, desktop::symbole::GLAS_AKZENT, a.symbol, 48));
    }
    let kulisse = kern::glas::desktop();
    let s = desktop::widgets::Stand { an: 0x1F, akku: Some(80), wecker: Some(7 * 60), ..desktop::widgets::stand() };
    for lauf in ["kalt", "warm"] {
        for (n, art) in desktop::widgets::ALLE.into_iter().enumerate() {
            stufe(&format!("Widget {n} {lauf}"), || desktop::widgets::zeichnen(&mut kern::grafik::Zeichner::neu(&mut z), art, (100, 60, 204, 76), &s, kulisse.as_deref(), (0, 0)));
        }
        stufe(&format!("Kachel {lauf}"), || desktop::glassymbole::kachel(&mut kern::grafik::Zeichner::neu(&mut z), f, (100, 100), 48));
        stufe(&format!("Namen {lauf}"), || {
            for (n, a) in desktop::anwendungen().iter().enumerate().take(17) {
                desktop::ui::z_mitte(&mut kern::grafik::Zeichner::neu(&mut z), 10, 10 + n as i32 * 15, 100, desktop::ui::Schrift::Klein, a.name(), 0xFFFFFF);
            }
        });
    }
    sys::debug_ausgabe_setzen(|z| println!("[debug] {}", z.trim_end()));
    kern::starte_name("@start").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3000));
    let _ = std::fs::remove_dir_all(&wurzel);
}
