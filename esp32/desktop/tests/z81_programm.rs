//! Z81: ein Programm in allen Stilen ansehen (Werkzeug, kein Vergleich).
//! Ohne `Z81_SCHRITTE` nur ein kurzer Lauf.
//!
//! `Z81_SCHRITTE`: Schritte, getrennt mit `;`
//!   `start NAME ARGUMENT` · `knopf NAME ID` (Tipp auf den Knopf, rollt
//!   dorthin) · `tipp X Y` · `wisch X0 Y0 X1 Y1`
//!   · `lang X Y` (Kontextmenü) · `warte MS` · `foto NAME` · `zu NAME` ·
//!   `sprache en|de` · `widgets BITS` · `pin ZIFFERN` · `schoner 0|1` ·
//!   `bewegung 0|1` (Übergänge, Klangbild) · `sperren` · `melden TEXT` · `wetter` (Ort und Daten, für „start wetter“)
//! `Z81_BILDER`: Ordner für die Bilder; `Z81_STILE`: Buchstaben der Stile
//! (a Glas hell, b Glas dunkel, d Schlicht hell, e KolibriOS hell,
//! f KolibriOS dunkel), Vorgabe `abe`. `Z81_DATEN`: Ordner als SD-Karte.

use core::sync::atomic::Ordering::Relaxed;
use desktop::gesten::Gesten;
use desktop::konfig;
use kern::{KernAlloc, sys};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn warten(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn bis(mut f: impl FnMut() -> bool, was: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(8), "Zeitüberschreitung: {was}; Fenster: {:?}", sys::fenster_liste().iter().map(|f| f.titel.clone()).collect::<Vec<_>>());
        warten(10);
    }
}

fn da(name: &str) -> bool {
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    sys::fenster_liste().iter().any(|f| pids.contains(&f.pid))
}

/// Feste Wetterdaten (Schritt `wetter`: Ort Zürich).
struct Fest;
impl kern::abruf::Abrufer for Fest {
    fn text(&self, url: &str) -> Result<(i32, String), String> {
        if url.contains("api.open-meteo.com/v1/forecast") {
            return Ok((200, r#"{"current":{"time":"2026-12-22T14:30","temperature_2m":4.6,"relative_humidity_2m":81,"weather_code":61,"wind_speed_10m":12.3},"daily":{"time":["2026-12-22","2026-12-23","2026-12-24","2026-12-25","2026-12-26"],"weather_code":[61,3,0,71,95],"temperature_2m_max":[6.1,5.0,7.9,1.0,9.4],"temperature_2m_min":[1.2,-0.4,-2.0,-3.5,4.0]}}"#.into()));
        }
        Ok((404, String::new()))
    }
}

struct Finger {
    g: Gesten,
    t: u64,
}

impl Finger {
    fn weg(&mut self, von: (i32, i32), nach: (i32, i32), n: i32) {
        for i in 0..=n {
            let p = (von.0 + (nach.0 - von.0) * i / n, von.1 + (nach.1 - von.1) * i / n);
            self.g.schritt(self.t, [Some(p), None]);
            self.t += 25;
            warten(8);
        }
        self.g.schritt(self.t, [None, None]);
        warten(60);
        self.t += 100;
        self.g.schritt(self.t, [None, None]);
        self.t += 600;
        warten(150);
    }
}

fn schritt(f: &mut Finger, s: &str, stil: &str, ordner: Option<&PathBuf>) {
    let w: Vec<&str> = s.split_whitespace().collect();
    let zahl = |i: usize| w[i].parse::<i32>().unwrap_or_else(|_| panic!("Zahl in „{s}“"));
    match w[0] {
        "start" => {
            let r = kern::datei::starten(&format!("/sys/{}", w[1]), &w[2..].join(" "));
            assert!(r > 0, "{s}: {r}");
            bis(|| da(w[1]), s);
            warten(400);
        }
        "knopf" => {
            let p = desktop::ui::knopf_holen(w[1], zahl(2) as u32).unwrap_or_else(|| panic!("kein Knopf: {s}"));
            f.weg(p, p, 3);
            warten(200);
        }
        // Übergänge ansehen: Knopf antippen und alle 30 ms ein Bild
        "film" => {
            kern::fenster::BEWEGUNG.store(true, Relaxed);
            let p = match w[1] {
                // Schliessen-Knopf des Programms w[2]
                "zu" => kern::fenster::mit_welt(|we| {
                    let s = we.aktiv()?;
                    let f = we.slots[s].as_ref()?.fenster.as_ref()?;
                    f.knoepfe.iter().find(|k| k.id == 1).map(|k| (f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
                }),
                "start" => {
                    let _ = kern::datei::starten(&format!("/sys/{}", w[2]), &w.get(4..).unwrap_or_default().join(" "));
                    None
                }
                prog => desktop::ui::knopf_holen(prog, zahl(2) as u32),
            };
            if let Some(p) = p {
                println!("ORT {s}: {p:?}");
                f.g.schritt(f.t, [Some(p), None]);
                f.t += 60;
                f.g.schritt(f.t, [None, None]);
                f.t += 100;
                f.g.schritt(f.t, [None, None]);
                f.t += 600;
            }
            let t0 = Instant::now();
            for i in 0..12u64 {
                let (b, h, px) = sys::foto();
                if let Some(o) = ordner {
                    std::fs::write(o.join(format!("{}{i:02}_{stil}.png", w[3])), spatz::image::encode_png(b, h, &px)).unwrap();
                }
                while t0.elapsed() < Duration::from_millis(30 * (i + 1)) {
                    warten(1);
                }
            }
            warten(400);
            kern::fenster::BEWEGUNG.store(false, Relaxed);
        }
        "tipp" => {
            let p = (zahl(1), zahl(2));
            f.weg(p, p, 3);
            warten(200);
        }
        "lang" => {
            let p = (zahl(1), zahl(2));
            for _ in 0..40 {
                f.g.schritt(f.t, [Some(p), None]);
                f.t += 25;
                warten(8);
            }
            f.g.schritt(f.t, [None, None]);
            f.t += 600;
            warten(300);
        }
        "akzent" => {
            let _ = konfig::akzent_setzen(zahl(1) as u8);
        }
        "symbole" => {
            let _ = konfig::symbole_setzen(zahl(1) as u8);
        }
        "bild" => {
            let _ = konfig::hintergrund_setzen(konfig::Hintergrund::Motiv(zahl(1) as usize));
        }
        "widgets" => {
            let _ = konfig::widgets_setzen(zahl(1) as u16);
            warten(400);
        }
        "wetter" => {
            let _ = kern::abruf::abrufer_setzen(Box::new(Fest));
            let _ = konfig::wetter_ort_setzen(&desktop::wetter::Ort { name: "Zürich, Schweiz".into(), lat: 47.3667, lon: 8.55 });
        }
        "pin" => desktop::sperre::PIN.store(desktop::sperre::pin_pruefsumme(w[1]), Relaxed),
        "bewegung" => kern::fenster::BEWEGUNG.store(w[1] == "1", Relaxed),
        "schoner" => {
            desktop::sperre::schoner_meldung(zahl(1) != 0);
            warten(1300);
        }
        // Uhr des Sperrbilds
        "uhr" => desktop::uhrstile::UHR.store(zahl(1) as u8, Relaxed),
        "sperren" => {
            desktop::sperre::sperren();
            bis(|| da("@sperre"), s);
            warten(400);
        }
        "melden" => {
            desktop::shell::melden("Program crashed", &w[1..].join(" "));
            bis(|| da("@meldung"), s);
            warten(300);
        }
        "wisch" => f.weg((zahl(1), zahl(2)), (zahl(3), zahl(4)), 10),
        "warte" => warten(zahl(1) as u64),
        "zu" => {
            for p in kern::liste().iter().filter(|p| p.name == w[1]).map(|p| p.pid).collect::<Vec<_>>() {
                kern::zwangsbeenden(p, 2000);
            }
            bis(|| !da(w[1]), s);
            warten(150);
        }
        "sprache" => {
            kern::sprache::setzen(if w[1] == "en" { kern::sprache::Sprache::Englisch } else { kern::sprache::Sprache::Deutsch });
            sys::alle_neu_zeichnen();
            warten(400);
        }
        "foto" => {
            warten(350);
            if let Some(o) = ordner {
                let (b, h, px) = sys::foto();
                desktop::bild_schreiben(&o.join(format!("{}_{stil}.png", w[1])), &spatz::image::encode_png(b, h, &px));
            }
        }
        _ => panic!("unbekannter Schritt: {s}"),
    }
}

#[test]
fn programm_ansehen() {
    let schritte = std::env::var("Z81_SCHRITTE").unwrap_or_else(|_| "start rechner; foto rechner; zu rechner".into());
    let ordner = std::env::var("Z81_BILDER").ok().map(PathBuf::from);
    let stile = std::env::var("Z81_STILE").unwrap_or_else(|_| "abe".into());
    let wurzel = std::env::temp_dir().join(format!("esp32os_z81_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(wurzel.join("settings")).unwrap();
    std::fs::write(wurzel.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nwidgets=0\n").unwrap();
    let karte = std::env::var("Z81_DATEN").map_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder"), PathBuf::from);
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::speicher_info_setzen(|_| Some((1024 << 20, 300 << 20)));
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    kern::datei::einhaengen("/sd0/1", &karte);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    konfig::AKKU.store(76, Relaxed);
    kern::zeit::unix_setzen(kern::zeit::tage_aus_datum(2026, 12, 22) * 86_400 + 13 * 3600 + 35 * 60);
    kern::starte_name("@start").unwrap();
    bis(|| kern::glas::desktop().is_some(), "Hintergrund");
    warten(1200);
    let mut f = Finger { g: Gesten::default(), t: 1000 };
    for (stil, dunkel, kurz) in [(0u8, false, 'a'), (0, true, 'b'), (1, false, 'd'), (2, false, 'e'), (2, true, 'f')] {
        if !stile.contains(kurz) {
            continue;
        }
        let _ = konfig::stil_setzen(stil);
        let _ = konfig::design_setzen(if dunkel { konfig::Design::Dunkel } else { konfig::Design::Hell });
        bis(|| kern::dunkel::AN.load(Relaxed) == dunkel, "Design");
        warten(900);
        for s in schritte.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            schritt(&mut f, s, &kurz.to_string(), ordner.as_ref());
        }
    }
    let ab = kern::neue_abstuerze();
    println!("Heap: {:?}", kern::liste().iter().map(|p| (p.name, p.heap_belegt / 1024, p.heap_spitze / 1024)).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&wurzel);
    assert!(ab.is_empty(), "Abstürze: {ab:?}");
}
