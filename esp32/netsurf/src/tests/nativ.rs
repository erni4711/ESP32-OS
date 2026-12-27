//! H4: Der Browser in echten Displaypunkten (c/nativ.c) – das Programm wie am
//! Board im Fenster des Kerns, bei Massstab 5/4 und 2.

use super::*;
use kern::mass::Mass;
use kern::sys;
use kern::thema::{GLAS, OLDSCHOOL};
use std::io::{Read, Write};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

static BROWSER: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "browser", heap_kb: 64 * 1024, bild_kb: 0, stapel_kb: 2048, start: programm };

/// Schrift, Tabelle, Rahmen aller Arten, runde Ecken, Schatten, Bilder,
/// Kacheln und Formular; lang genug zum Rollen.
const SEITE: &str = r#"<html><head><style>
body { margin: 8px; background: #ffffff; font-size: 15px }
h1 { font-size: 26px; margin: 4px 0; color: #14488c }
table { border-collapse: collapse } td, th { border: 1px solid #888888; padding: 3px 7px }
.k { width: 120px; height: 44px; margin: 9px; background: #2f6fd0; border-radius: 14px; border: 3px solid #102040; float: left }
.s { width: 90px; height: 44px; margin: 9px; background: #f4d35e; border-radius: 9px; box-shadow: 4px 5px 8px #555555; float: left }
.r { margin: 7px; padding: 5px; float: left }
.g { clear: both; height: 37px; background: url(/k.png) }
</style></head><body><h1>Überschrift in Gerätepunkten</h1>
<p>Fliesstext mit <b>fetten</b>, <i>schrägen</i> und <a href="/x">verlinkten</a> Wörtern, dazu
<code>let x = 0xFF;</code> <b><code>fett()</code></b>, Griechisch αβγ, Kyrillisch жук, Zeichen 漢.</p>
<table><tr><th>Name</th><th>Wert</th></tr><tr><td>Eins</td><td>1234567890</td></tr><tr><td>Zwei</td><td>–</td></tr></table>
<div class="k"></div><div class="s"></div>
<div class="r" style="border: 1px solid #000000">ein Punkt</div><div class="r" style="border: 3px dotted #aa0000">Punkte</div>
<div class="r" style="border: 3px dashed #00aa00">Striche</div><div class="r" style="border: 6px ridge #8888cc">Kante</div>
<div class="g"></div>
<img src="/f.png" width="50" height="30"> <img src="/f.png" width="150" height="90"> <img src="/p.jpg" width="160" height="120"> <img src="/t.png">
<form><input value="Eingabe"> <input type="checkbox" checked> <input type="checkbox"> <input type="radio" checked> <input type="radio">
<input type="submit" value="Senden"> <select><option>Auswahl</option><option>zwei</option></select></form>
<ul><li>eins</li><li>zwei</li></ul><hr><p>Ein langer Absatz, der über mehrere Zeilen läuft, damit beim Rollen Zeilen an jeder
Stelle geschnitten werden und die Kanten der Buchstaben auf jedes Raster treffen, das der Massstab hergibt.</p>
<table><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td><td>e</td><td>f</td></tr><tr><td>g</td><td>h</td><td>i</td></tr></table>
<div style="height:700px;background:#eef2f7;border:1px solid #000000">Unten</div></body></html>"#;

/// 100 × 60 Punkte, keiner wie sein Nachbar.
fn feines_bild() -> Vec<u32> {
    (0..6000u32).map(|i| 0xFF00_0000 | i.wrapping_mul(0x9E37_79B1) >> 8 & 0xF8_FCF8).collect()
}

/// Seite und Bilder ausliefern; Port zurück.
fn server() -> u16 {
    let bilder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
    let datei = |n: &str| std::fs::read(bilder.join(n)).expect("Testbild");
    let (jpeg, png) = (datei("progressiv.jpg"), datei("transparent.png"));
    let fein = spatz::image::encode_png(100, 60, &feines_bild());
    let kachel: Vec<u32> = (0..144u32).map(|i| if (i % 12 + i / 12) % 12 < 2 { 0xFF_336699 } else { 0xFF_DDEEFF }).collect();
    let kachel = spatz::image::encode_png(12, 12, &kachel);
    let lauscher = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
    let port = lauscher.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in lauscher.incoming().flatten() {
            let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
            while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).is_ok_and(|n| n == 1) {
                kopf.push(b[0]);
            }
            let k = String::from_utf8_lossy(&kopf).to_string();
            let (typ, inhalt): (&str, &[u8]) = match k.split_whitespace().nth(1).unwrap_or("/") {
                "/p.jpg" => ("image/jpeg", &jpeg),
                "/t.png" => ("image/png", &png),
                "/f.png" => ("image/png", &fein),
                "/k.png" => ("image/png", &kachel),
                _ => ("text/html; charset=utf-8", SEITE.as_bytes()),
            };
            let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\n\r\n", inhalt.len()).as_bytes());
            let _ = s.write_all(inhalt);
        }
    });
    port
}

type Foto = (usize, usize, Vec<u32>);

/// Warten, bis der Bildschirm 400 ms gleich bleibt.
fn ruhig(was: &str) -> Foto {
    let t = Instant::now();
    let (mut bild, mut seit) = (sys::foto(), Instant::now());
    while seit.elapsed() < Duration::from_millis(400) {
        assert!(t.elapsed() < Duration::from_secs(20), "{was}: das Bild kommt nicht zur Ruhe");
        std::thread::sleep(Duration::from_millis(20));
        let neu = sys::foto();
        if neu != bild {
            (bild, seit) = (neu, Instant::now());
        }
    }
    bild
}

/// Bilder zum Ansehen (nicht im Repo).
fn ablegen(name: &str, (w, h, px): &Foto) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/nativ");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join(format!("{name}.png")), spatz::image::encode_png(*w, *h, px)).unwrap();
}

/// Browser im Fenster bei `mass`; `f` bekommt seine Kennung und das Bild der
/// fertig geladenen Seite.
fn im_fenster(mass: Mass, stil: u8, url: &str, f: impl FnOnce(u32, Foto)) {
    struct Zurueck;
    impl Drop for Zurueck {
        fn drop(&mut self) {
            kern::mass::display_setzen(Mass::EINS);
            kern::thema::STIL.store(kern::thema::GLAS, Relaxed);
            kern::fenster::bildschirm(640, 360);
        }
    }
    let _a = allein();
    let _z = Zurueck;
    ressourcen();
    kern::init(&kern::PC, kolibri::PROGRAMME);
    kern::mass::display_setzen(mass);
    kern::thema::STIL.store(stil, Relaxed);
    kern::fenster::bildschirm(640, if mass == Mass::FUENF_VIERTEL { 384 } else { 360 });
    let pid = kern::starte_mit(&BROWSER, url).expect("Browser startet");
    // schliesst auch nach einem Fehler: der nächste Test startet ihn neu
    struct Ende(u32);
    impl Drop for Ende {
        fn drop(&mut self) {
            sys::eingabe::maus(640 - 12, 11, 1);
            std::thread::sleep(Duration::from_millis(30));
            sys::eingabe::maus(640 - 12, 11, 0);
            let t = Instant::now();
            while kern::ende_von(self.0).is_none() && t.elapsed() < Duration::from_secs(10) {
                kern::aufraeumen();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    let ende = Ende(pid);
    // blaue Überschrift
    let t = Instant::now();
    while sys::foto().2.iter().filter(|&&p| p & 0xFF < 0xA0 && p & 0xFF > 0x70 && p >> 16 & 0xFF < 0x30).count() < 300 {
        assert!(t.elapsed() < Duration::from_secs(20), "Seite erscheint nicht");
        std::thread::sleep(Duration::from_millis(20));
    }
    f(pid, ruhig("Laden"));
    drop(ende);
    assert!(kern::ende_von(pid).is_some(), "Browser endet nicht");
}

fn abweichung(a: &Foto, b: &Foto) -> Vec<(usize, usize)> {
    a.2.iter().zip(&b.2).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % a.0, i / a.0)).collect()
}

/// Rollen in beliebigen Schritten ergibt dasselbe Bild wie alles neu
/// gezeichnet: keine Nahtstellen, keine Reste.
fn rollen(mass: Mass, stil: u8) {
    let v = mass.viertel();
    im_fenster(mass, stil, &format!("http://127.0.0.1:{}/", server()), |pid, oben| {
        assert_eq!((oben.0, oben.1), (640 * v as usize / 4, if v == 5 { 480 } else { 720 }));
        ablegen(&format!("seite_{v}_{stil}"), &oben);
        sys::eingabe::maus(300, 200, 0);
        for (i, schritt) in [1, 2, 3, 1, 5, -1, -4, 7, 1, 1, 9, -2].into_iter().enumerate() {
            sys::eingabe::scroll(0, schritt);
            let gerollt = ruhig("Rollen");
            kern::fenster::neu_zeichnen(pid);
            std::thread::sleep(Duration::from_millis(150));
            let neu = ruhig("Neuzeichnen");
            let d = abweichung(&gerollt, &neu);
            if i == 4 || !d.is_empty() {
                ablegen(&format!("gerollt_{v}_{stil}"), &gerollt);
                ablegen(&format!("neu_{v}_{stil}"), &neu);
            }
            assert!(d.is_empty(), "Massstab {v}/4, Schritt {i}: {} Punkte anders, zuerst {:?}", d.len(), &d[..d.len().min(5)]);
            assert_ne!(gerollt.2, oben.2, "Schritt {i}: gerollt");
        }
    });
}

#[test]
fn nativ_rollen_fuenf_viertel() {
    rollen(Mass::FUENF_VIERTEL, GLAS);
}

/// Stil „KolibriOS“: Pixelschrift, eckige Knöpfe.
#[test]
fn nativ_rollen_alter_stil() {
    rollen(Mass::FUENF_VIERTEL, OLDSCHOOL);
}

#[test]
fn nativ_rollen_zwei() {
    rollen(Mass::ZWEI, GLAS);
}

/// Ein Bild mit doppelt so vielen Punkten wie sein Platz in der Seite steht
/// bei Massstab 2 Punkt für Punkt da; Schrift nutzt jeden Punkt.
#[test]
fn nativ_bild_und_schrift_scharf() {
    im_fenster(Mass::ZWEI, GLAS, &format!("http://127.0.0.1:{}/", server()), |_, (w, h, px)| {
        // Quadrate aus zwei mal zwei Punkten, die nicht einfarbig sind
        let gemischt = |y0: usize, y1: usize| (y0 / 2..y1 / 2).flat_map(|y| (0..w / 2).map(move |x| (x * 2, y * 2))).filter(|&(x, y)| px[y * w + x..][..2] != px[(y + 1) * w + x..][..2] || px[y * w + x] != px[y * w + x + 1]).count();
        let n = gemischt(190, 330);
        assert!(n > 1500, "Schrift aus doppelten Punkten: {n}");
        sys::eingabe::maus(300, 200, 0);
        sys::eingabe::scroll(0, 5);
        let px = ruhig("Rollen").2;
        let fein: Vec<u32> = feines_bild().iter().map(|&p| kern::grafik::von565(kern::grafik::zu565(p)) & 0xFF_FFFF).collect();
        let da = |x: usize, y: usize| fein.chunks(100).enumerate().all(|(v, z)| z.iter().zip(&px[(y + v) * w + x..]).all(|(a, b)| *a == b & 0xFF_FFFF));
        assert!((0..h - 60).any(|y| (0..w - 100).any(|x| px[y * w + x] & 0xFF_FFFF == fein[0] && da(x, y))), "Bild steht nicht Punkt für Punkt da");
    });
}
