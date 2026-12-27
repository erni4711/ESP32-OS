//! H6: Der Browser rollt seine Seite auf einer Rollfläche des Kerns
//! (netsurf/c/rolle.h), in jedem Massstab und mit gebremstem Programm: Jedes
//! Bild beim Rollen und danach sieht aus wie an dieser Lage ganz gezeichnet.
#![cfg(target_pointer_width = "32")]
mod rollen_gemeinsam;

use kern::mass::Mass;
use kern::{KernAlloc, rollflaeche};
use rollen_gemeinsam::{Erlaubt, Geraet, ausschnitt, foto, sys_neu};
use std::io::{Read, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Was der Prüfserver geliefert hat.
static GEHOLT: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// So lange hält er `/spaet.png` zurück.
static HALT: AtomicBool = AtomicBool::new(false);

const STIL: &str = "body { margin: 8px; background: #fffdf4; font-size: 15px }
h2 { color: #14488c; margin: 6px 0 } table { border-collapse: collapse } td { border: 1px solid #888888; padding: 3px 7px }
.k { width: 120px; height: 44px; margin: 9px; background: #2f6fd0; border-radius: 14px; border: 3px solid #102040; float: left }
.s { width: 90px; height: 44px; margin: 9px; background: #f4d35e; border-radius: 9px; box-shadow: 4px 5px 8px #555555; float: left }
.p { margin: 7px; padding: 5px; float: left; border: 3px dotted #aa0000 } .t { line-height: 12px; font-size: 19px; margin: 0 } .n { display: inline-block; width: 60px; height: 20px; background: #88cc88; box-shadow: 0 30px 12px #446644; margin-bottom: 40px }
.g { clear: both; height: 37px; background: url(/k.png) }";

/// Schrift, Rahmen, runde Ecken, Schatten, Bilder, Kacheln und Formulare.
fn lange_seite() -> String {
    let mut t = format!("<html><head><title>Lang</title><style>{STIL}</style></head><body>");
    for i in 0..9 {
        t += &format!(
            "<h2>Abschnitt {i}</h2><p>Fliesstext mit <b>fetten</b>, <i>schrägen</i> und <a href='/x{i}'>verlinkten</a> Wörtern, lang genug für mehrere Zeilen, \
             damit Streifen mitten durch die Buchstaben gehen: {}</p><table><tr><td>Eins</td><td>{}</td></tr><tr><td>Zwei</td><td>–</td></tr></table>\
             <div class='k'></div><div class='s'></div><div class='p'>Punkte</div><div class='g'></div><p class='t'>gjpqy ÄÖÜ eng<br>gjpqy ÄÖÜ eng</p><span class='n'></span><img src='/f.png' width='50' height='30'> <img src='/f.png' width='150' height='90'>\
             <form><input value='Eingabe {i}'> <input type='checkbox' checked> <input type='radio'> <input type='submit' value='Senden'> <select><option>Auswahl</option></select></form>",
            "Wort ".repeat(30 + 7 * i),
            1234 * i
        );
    }
    t + "</body></html>"
}

/// Die ganze lange Seite ist ein Verweis, der nicht antwortet.
const INS_LEERE: &str = "<html><head><title>Lang</title></head><body style='margin:0'><a href='/weg' style='display:block;height:2000px;background:#c0d0e0'>Verweis</a></body></html>";

/// Verweise, je 40 Punkte hoch.
fn verweise() -> String {
    let zeilen: String = (0..40).map(|i| format!("<a style='display:block;height:40px;background:#{:02x}{:02x}ff' href='/ziel{i}'>Verweis {i}</a>", 90 + i * 4, 250 - i * 4)).collect();
    format!("<html><head><title>Verweise</title></head><body style='margin:0;background:#ffffff'>{zeilen}</body></html>")
}

/// Textzeilen zum Markieren, je 40 Punkte hoch.
fn text() -> String {
    let zeilen: String = (0..40).map(|i| format!("<p>Zeile {i} mit <b>fettem</b> Text und noch mehr Text</p>")).collect();
    format!("<html><head><title>Text</title><style>p {{ margin: 0; height: 40px; line-height: 40px; font-size: 18px; color: #0000ff }}</style></head><body style='margin:0;background:#ffffff'>{zeilen}</body></html>")
}

/// Eine Seite, die sich beim Rollen ändert und wächst.
fn lebend() -> String {
    let zeilen: String = (0..30).map(|i| format!("<div id='z{i}' style='height:40px;background:#c0d0e0'>Zeile {i}</div>")).collect();
    format!(
        "<html><head><title>Lebend</title></head><body style='margin:0;background:#e0f0e0'><script>var n = 0;
function f() {{ n++; var i = n % 30; document.getElementById('z' + i).innerHTML = 'Zeile ' + i + ' Stand ' + n;
if (n == 12) {{ var d = document.createElement('div'); d.innerHTML = '<h1>dazu</h1>'; document.body.appendChild(d); }}
if (n < 60) setTimeout(f, 40); }}
setTimeout(f, 700);</script>{zeilen}<img src='/spaet.png' width='100' height='60'>{zeilen}</body></html>"
    )
}

/// Ein Kasten und ein Textfeld, die für sich rollen.
fn innen() -> String {
    let zeilen: String = (0..40).map(|i| format!("Zeile {i}<br>")).collect();
    format!(
        "<html><head><title>Innen</title></head><body style='margin:0;background:#ffffff'><div style='height:150px;width:300px;overflow:auto;background:#ffe0c0'>{zeilen}</div>\
         <div style='height:900px;background:#d0e8ff'>aussen</div></body></html>"
    )
}

/// Ein Textfeld weiter unten.
const FELD: &str = "<html><head><title>Feld</title></head><body style='margin:0;background:#ffffff'><div style='height:400px;background:#d0e8ff'></div>\
    <input style='width:400px;height:40px;background:#ffe000' value='Feld'><div style='height:900px;background:#d0e8ff'></div></body></html>";

/// Breiter als jedes Fenster, links rot, rechts blau; oben ein Kasten, der für
/// sich quer rollt.
const BREIT: &str = "<html><head><title>Breit</title><style>i { float: left; width: 700px; height: 900px; background: #ff2000 } i + i { background: #0020ff }
b { float: left; width: 300px; height: 60px; background: #ffe000 } b + b { background: #00c040 }</style></head><body style='margin:0;background:#ffffff'>
<div style='width:300px;height:80px;overflow:auto'><div style='width:600px'><b></b><b></b></div></div><div style='width:1400px'><i></i><i></i></div></body></html>";

/// Eine Seite mit eigenem dunklem Design, darin ein Textfeld: je Zeile eine
/// andere Farbe, hell mit viel Rot, dunkel mit wenig.
fn design() -> String {
    let farben = |rot: u32| (0..20u32).map(|i| format!("#z{i} {{ background: #{rot:02x}{:02x}80 }}", i * 8)).collect::<String>();
    let feld = |i| match i {
        0 => "<select style='width:200px;height:40px;margin-left:300px'><option>Eins<option>Zwei<option>Drei</select>",
        1 => "<input type=checkbox style='width:40px;height:40px;margin-left:300px'>",
        2 => "<input type=radio style='width:40px;height:40px;margin-left:300px'>",
        4 => "<input oninput='setTimeout(() => this.blur(), 300)' style='width:200px;height:30px;margin-left:300px' value='Feld'>",
        _ => "",
    };
    let zeilen: String = (0..20).map(|i| format!("<div id='z{i}'>{}</div>", feld(i))).collect();
    format!(
        "<html><head><title>Design</title><style>body {{ margin: 0; background: #ffffff }} div {{ height: 60px }} {} @media (prefers-color-scheme: dark) {{ body {{ background: #000000 }} {} }}</style></head><body>{zeilen}</body></html>",
        farben(0xF8),
        farben(0x10)
    )
}

fn bilddatei(w: u32, h: u32, f: impl Fn(u32) -> u32) -> Vec<u8> {
    let px: Vec<u32> = (0..w * h).map(|i| 0xFF00_0000 | f(i)).collect();
    spatz::image::encode_png(w as usize, h as usize, &px)
}

fn server() -> u16 {
    let fein = bilddatei(100, 60, |i| i.wrapping_mul(0x9E37_79B1) >> 8 & 0xF8_FCF8);
    let kachel = bilddatei(12, 12, |i| if (i % 12 + i / 12) % 12 < 2 { 0x336699 } else { 0xDDEEFF });
    let lauscher = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
    let port = lauscher.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in lauscher.incoming().flatten() {
            let (fein, kachel) = (fein.clone(), kachel.clone());
            std::thread::spawn(move || {
                let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).is_ok_and(|n| n == 1) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let weg = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (typ, inhalt): (&str, Vec<u8>) = match weg.as_str() {
                    "/lang" => ("text/html; charset=utf-8", lange_seite().into()),
                    "/verweise" => ("text/html; charset=utf-8", verweise().into()),
                    "/text" => ("text/html; charset=utf-8", text().into()),
                    "/lebend" => ("text/html; charset=utf-8", lebend().into()),
                    "/feld" => ("text/html; charset=utf-8", FELD.into()),
                    "/innen" => ("text/html; charset=utf-8", innen().into()),
                    "/breit" => ("text/html; charset=utf-8", BREIT.into()),
                    "/design" => ("text/html; charset=utf-8", design().into()),
                    "/ins_leere" => ("text/html; charset=utf-8", INS_LEERE.into()),
                    "/post" => ("text/html; charset=utf-8", INS_LEERE.replace("/weg", "mailto:a@example.org").into()),
                    // legt auf, ohne zu antworten
                    "/weg" => return GEHOLT.lock().unwrap().push(weg.clone()),
                    "/f.png" => ("image/png", fein),
                    "/k.png" => ("image/png", kachel),
                    "/spaet.png" => {
                        while HALT.load(Relaxed) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        ("image/png", fein)
                    }
                    _ => ("text/html; charset=utf-8", b"<html><body style='background:#ff8000'>Ziel</body></html>".to_vec()),
                };
                GEHOLT.lock().unwrap().push(weg);
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\n\r\n", inhalt.len()).as_bytes());
                let _ = s.write_all(&inhalt);
            });
        }
    });
    port
}

/// Mitte der Seite.
const P: (i32, i32) = (300, 230);

/// Farbe bei (x, y) auf dem Schirm (logisch).
fn farbe(d: &Geraet, x: i32, y: i32) -> u32 {
    let p = d.a.bild();
    kern::grafik::von565(p.px[d.m.kante(y) as usize * p.gw() + d.m.kante(x) as usize]) & 0xF8_FCF8
}

fn bis(d: &mut Geraet, sek: u64, was: &str, mut f: impl FnMut(&mut Geraet) -> bool) {
    let t = Instant::now();
    while !f(d) {
        if t.elapsed() > Duration::from_secs(sek) {
            foto(d.a.bild(), "browser_zeit");
            panic!("Zeitüberschreitung: {was}");
        }
        d.bild(None);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn oeffnen(d: &mut Geraet, port: u16, seite: &str) -> u32 {
    GEHOLT.lock().unwrap().clear();
    let pid = kern::datei::starten("/sys/browser", &format!("http://127.0.0.1:{port}/{seite}"));
    assert!(pid >= 0, "Browser startet: {pid}");
    bis(d, 30, seite, |_| GEHOLT.lock().unwrap().iter().any(|w| w.trim_start_matches('/') == seite));
    d.ruhe(1000);
    pid as u32
}

/// Wischen um `weg` Punkte nach oben in `n` Bildern, ohne Schwung loslassen.
fn schieben(d: &mut Geraet, (x, y): (i32, i32), weg: i32, n: i32) {
    for i in 0..=n {
        d.bild(Some((x, y - weg * i / n)));
        std::thread::sleep(Duration::from_millis(8));
    }
    for _ in 0..8 {
        d.bild(Some((x, y - weg)));
        std::thread::sleep(Duration::from_millis(8));
    }
}

/// Wischen und loslassen, solange der Finger schnell ist.
fn schwung(d: &mut Geraet, (x, y): (i32, i32), tempo: i32) {
    for i in 0..=6 {
        d.bild(Some((x, y - tempo * i)));
        std::thread::sleep(Duration::from_millis(12));
    }
    for _ in 0..3 {
        d.bild(None);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert!(rollflaeche::stand().is_some_and(|s| s.zeigt && !s.ruht), "rollt aus");
}

/// Leiste und Seite. (Rand und Ecken des Fensters rechnet der Kern jedes Mal
/// über das vorige Bild, sie runden anders.)
fn inhalt(d: &Geraet) -> kern::grafik::Clip {
    let c = d.fenster();
    let k = |v| d.m.kante(v);
    kern::grafik::Clip { x0: c.x0 + k(5), y0: c.y0 + k(44), x1: c.x1 - k(5), y1: c.y1 - k(12) }
}

/// Das Bild jetzt ist genau das, was der Browser ganz neu zeichnet.
fn wie_neu(d: &mut Geraet, was: &str) {
    let c = inhalt(d);
    let ist = ausschnitt(d.a.bild(), c);
    foto(d.a.bild(), &format!("browser_{was}_{}_ist", d.m.viertel()));
    sys_neu();
    d.ruhe(300);
    let soll = ausschnitt(d.a.bild(), c);
    let w = (c.x1 - c.x0) as usize;
    if let Some(i) = (0..ist.len()).find(|&i| ist[i] != soll[i]) {
        foto(d.a.bild(), &format!("browser_{was}_{}_soll", d.m.viertel()));
        panic!("{was}: anders als neu gezeichnet ab ({}, {}), {} Punkte", i % w, i / w, ist.iter().zip(&soll).filter(|(a, b)| a != b).count());
    }
}

/// Ein Tipp gleich nach dem Rollen trifft den Verweis, der dort steht.
fn treffer(d: &mut Geraet, port: u16) {
    rollflaeche::BREMSE_US.store(8_000, Relaxed);
    for warten in [0, 2, 40] {
        let pid = oeffnen(d, port, "verweise");
        schieben(d, P, 160, 10);
        for _ in 0..=warten {
            d.bild(None);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(d.versatz_logisch().unwrap_or(160), 160, "gerollt wie gewischt");
        // Oberkante der Seite: dort beginnt ohne Rollen Verweis 0
        let oben = seite_oben();
        d.tippen(P);
        let ziel = format!("/ziel{}", (P.1 - oben + 160) / 40);
        bis(d, 10, "Verweis", |_| GEHOLT.lock().unwrap().iter().any(|w| w.starts_with("/ziel")));
        assert_eq!(GEHOLT.lock().unwrap().iter().find(|w| w.starts_with("/ziel")), Some(&ziel), "{warten} Bilder nach dem Rollen");
        bis(d, 10, "Ziel", |d| farbe(d, P.0, P.1) == 0xF8_8000);
        assert!(rollflaeche::stand().is_none());
        d.beenden(pid);
    }
    rollflaeche::BREMSE_US.store(0, Relaxed);
}

/// Oberste Zeile der Seite auf dem Schirm: So hoch liegt die Sicht.
fn seite_oben() -> i32 {
    kern::fenster::mit_welt(|w| {
        let s = w.aktiv().expect("Fenster");
        let f = w.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).expect("Fenster");
        f.y
    }) + SEITE_AB.load(Relaxed)
}
static SEITE_AB: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Tippt der Finger beim Ausrollen, hält er nur an.
fn anhalten(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "verweise");
    schwung(d, P, 14);
    d.tippen(P);
    d.ruhe(400);
    assert!(!GEHOLT.lock().unwrap().iter().any(|w| w.starts_with("/ziel")), "nichts angetippt");
    wie_neu(d, "angehalten");
    d.beenden(pid);
}

/// Seite ändert sich, wächst und bekommt ein Bild, während sie rollt.
fn lebende_seite(d: &mut Geraet, port: u16) {
    HALT.store(true, Relaxed);
    let pid = oeffnen(d, port, "lebend");
    rollflaeche::BREMSE_US.store(5_000, Relaxed);
    for i in 0..10 {
        let weg = if i % 3 == 2 { -90 } else { 120 };
        schieben(d, P, weg, 12);
        if i == 4 {
            HALT.store(false, Relaxed);
        }
        for _ in 0..20 {
            d.bild(None);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    rollflaeche::BREMSE_US.store(0, Relaxed);
    d.ruhe(1500);
    assert!(GEHOLT.lock().unwrap().iter().any(|w| w == "/spaet.png"), "das Bild kam beim Rollen");
    wie_neu(d, "lebend");
    d.beenden(pid);
}

/// Mitten im Schwung kommt eine andere Seite, oder das Fenster geht zu.
fn mitten_im_lauf(d: &mut Geraet, port: u16) {
    for art in ["beendet", "abgeräumt", "Seite", "minimiert"] {
        let pid = oeffnen(d, port, "lang");
        schwung(d, P, 14);
        match art {
            "beendet" => drop(kern::beende(pid)),
            "abgeräumt" => drop(kern::zwangsbeenden(pid, 2000)),
            "minimiert" => {
                let slot = kern::fenster::mit_welt(|w| w.aktiv()).unwrap();
                kern::sys::minimieren(slot as u32, 0);
            }
            _ => {
                // F5 kennt der Browser nicht: der Knopf „Neu laden“
                kern::sys::eingabe::maus(NEU_LADEN.0, NEU_LADEN.1, 1);
                kern::sys::eingabe::maus(NEU_LADEN.0, NEU_LADEN.1, 0);
            }
        }
        d.ruhe(1200);
        assert!(rollflaeche::stand().is_none(), "{art}: kein Ring mehr");
        if art == "Seite" {
            assert!(GEHOLT.lock().unwrap().iter().filter(|w| *w == "/lang").count() >= 2, "neu geladen");
            wie_neu(d, "neu_geladen");
        }
        if kern::liste().iter().any(|q| q.pid == pid) {
            d.beenden(pid);
        }
    }
}
const NEU_LADEN: (i32, i32) = (108, 68);

/// Unter dem Finger rollt ein Kasten in der Seite: Die Seite bleibt stehen.
/// Daneben rollt sie selbst.
fn innen_rollt(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "innen");
    let oben = seite_oben();
    let (kasten, aussen) = ((100, oben + 100), (450, oben + 100));
    let grenze = |d: &Geraet| farbe(d, 100, oben + 160);
    let vorher = (ausschnitt(d.a.bild(), d.fenster()), grenze(d));
    schieben(d, kasten, 60, 10);
    d.bild(None);
    d.ruhe(300);
    assert_eq!(grenze(d), vorher.1, "die Seite steht");
    assert!(ausschnitt(d.a.bild(), d.fenster()) != vorher.0, "der Kasten rollt");
    wie_neu(d, "innen");
    schieben(d, aussen, 80, 10);
    assert_eq!(d.versatz_logisch(), Some(80), "daneben rollt die Seite im Ring");
    d.bild(None);
    d.ruhe(300);
    wie_neu(d, "daneben");
    d.beenden(pid);
}

/// Tipp in ein Textfeld gleich nach dem Rollen: Die Bildschirmtastatur
/// erfährt, wo es jetzt steht.
fn textfeld(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "feld");
    schieben(d, P, 160, 10);
    d.bild(None);
    schieben(d, P, 160, 10);
    d.bild(None);
    let y = seite_oben() + 400 - 320 + 20;
    d.tippen((200, y));
    bis(d, 10, "Fokus", |_| kern::sys::tastatur_soll().1.is_some());
    // (die Tastatur kann das Fenster schon gehoben haben)
    let l = kern::sys::textfeld_ungehoben().unwrap().0;
    assert!((l.y0..l.y1).contains(&y), "Schreibmarke {l:?}, getippt bei {y}");
    d.beenden(pid);
    // Die Tastatur kommt und hebt das Fenster, bevor der Tipp zu Ende ist
    // (gesten.rs, KLICK_MS): Er endet trotzdem, und das nächste Wischen
    // markiert nichts (der Finger liegt links im Wort, getippt war dahinter)
    let pid = oeffnen(d, port, "feld");
    for _ in 0..2 {
        schieben(d, P, 160, 10);
        d.bild(None);
    }
    d.ruhe(300);
    kern::sys::ablage_text_setzen("");
    d.tippen((200, y));
    let tastatur = || kern::fenster::mit_welt(|w| w.slots.iter().flatten().filter(|f| f.name == "@tastatur").find_map(|f| f.fenster.as_ref().filter(|f| !f.minimiert).map(|f| f.y)));
    let t = Instant::now();
    while tastatur().is_none() {
        assert!(t.elapsed() < Duration::from_secs(10), "Tastatur");
        d.a.schritt();
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..40 {
        d.a.schritt();
        std::thread::sleep(Duration::from_millis(8));
    }
    d.ruhe(600);
    schieben(d, (24, tastatur().unwrap() - 8), 40, 6);
    d.bild(None);
    d.ruhe(600);
    foto(d.a.bild(), &format!("browser_feld_{}", d.m.viertel()));
    assert_eq!(kern::sys::ablage_text().unwrap_or_default(), "", "nichts markiert");
    // Mit der Pfeiltaste ausgeblendet: Ein Tipp ins Feld zeigt sie wieder
    kern::sys::tastatur_umschalten();
    d.ruhe(600);
    assert!(!kern::sys::tastatur_soll().0);
    let y = (seite_oben()..300).find(|&y| farbe(d, 300, y) & 0xFF < 0x40).expect("gelbes Feld");
    d.tippen((200, y + 20));
    bis(d, 10, "Tastatur nach dem Ausblenden", |_| kern::sys::tastatur_soll().0);
    d.beenden(pid);
}

/// Waagrecht wischen von `x` nach `nach`.
fn quer(d: &mut Geraet, (x, y): (i32, i32), nach: i32) {
    for i in 0..=12 {
        d.bild(Some((x + (nach - x) * i / 12, y)));
        std::thread::sleep(Duration::from_millis(8));
    }
    d.bild(None);
    d.ruhe(300);
}

/// Eine breite Seite folgt dem Finger auch zur Seite, bis an ihren Rand;
/// eine schmale bleibt stehen.
fn quer_rollen(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "breit");
    let (rot, blau) = (0xF8_2000, 0x00_20F8);
    let oben = seite_oben();
    let kasten = (200, oben + 30);
    assert_eq!((farbe(d, P.0, P.1), farbe(d, kasten.0, kasten.1)), (rot, 0xF8_E000));
    quer(d, (280, kasten.1), 60);
    assert_eq!((farbe(d, P.0, P.1), farbe(d, kasten.0, kasten.1)), (rot, 0x00_C040), "nur der Kasten rollt");
    quer(d, (580, P.1), 100);
    assert_eq!(farbe(d, P.0, P.1), blau, "480 nach rechts");
    foto(d.a.bild(), &format!("browser_quer_{}", d.m.viertel()));
    // der Griff unten steht, wo sie steht
    let i = d.fenster();
    let da = |x: i32, seite: u32| (8..14).any(|k| farbe(d, x, d.m.logisch(i.y1) - k) != seite);
    assert_eq!([da(40, rot), da(300, blau), da(d.m.logisch(i.x1) - 60, blau)], [false, true, false], "Griff");
    schieben(d, P, 120, 10);
    assert_eq!(d.versatz_logisch(), Some(120));
    d.bild(None);
    d.ruhe(300);
    assert_eq!(farbe(d, P.0, P.1), blau, "senkrecht gewischt bleibt sie rechts");
    wie_neu(d, "quer");
    for _ in 0..3 {
        quer(d, (580, P.1), 100);
    }
    let rand = d.m.logisch(inhalt(d).x1) - 8;
    assert_eq!(farbe(d, rand, P.1), blau, "nicht über ihren Rand hinaus");
    for _ in 0..4 {
        quer(d, (100, P.1), 580);
    }
    assert_eq!(farbe(d, P.0, P.1), rot, "und zurück");
    d.beenden(pid);
    let pid = oeffnen(d, port, "verweise");
    let vorher = ausschnitt(d.a.bild(), inhalt(d));
    quer(d, (580, P.1), 100);
    assert!(ausschnitt(d.a.bild(), inhalt(d)) == vorher, "eine schmale Seite bleibt stehen");
    assert!(!GEHOLT.lock().unwrap().iter().any(|w| w.starts_with("/ziel")), "und nichts ist angetippt");
    d.beenden(pid);
}

/// Das Menü: Adresse kopieren, und nach dem Vergrössern zurück auf 100 %.
fn menue(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "verweise");
    let knopf = (d.m.logisch(d.fenster().x1) - 24, NEU_LADEN.1);
    let waehlen = |d: &mut Geraet, i: u32| {
        d.tippen(knopf);
        bis(d, 5, "Menü", |_| kern::fenster::knopf_mitte("browser", 10 + i).is_some());
        d.ruhe(300);
        foto(d.a.bild(), &format!("browser_menue_{i}_{}", d.m.viertel()));
        let p = kern::fenster::knopf_mitte("browser", 10 + i).unwrap();
        d.tippen(p);
        // (bis der Hinweis weg ist)
        d.ruhe(2600);
    };
    let vorher = ausschnitt(d.a.bild(), inhalt(d));
    kern::sys::eingabe::zoom(1500, P.0, P.1);
    d.ruhe(600);
    foto(d.a.bild(), &format!("browser_zoom_{}", d.m.viertel()));
    waehlen(d, 3);
    assert_eq!(kern::sys::ablage_text(), Some(format!("http://127.0.0.1:{port}/verweise")));
    assert!(ausschnitt(d.a.bild(), inhalt(d)) != vorher, "noch vergrössert");
    waehlen(d, 4);
    assert!(ausschnitt(d.a.bild(), inhalt(d)) == vorher, "wieder wie vorher");
    d.beenden(pid);
}

/// Ein Tipp neben das Menü schliesst nur dieses, und der nächste wirkt genau
/// einmal (zweimal hiess: Die Liste der Tabs ging auf und gleich wieder zu).
fn neben_dem_menue(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "verweise");
    let geholt = || GEHOLT.lock().unwrap().iter().filter(|w| *w == "/verweise").count();
    for runde in 2..5 {
        d.tippen((d.m.logisch(d.fenster().x1) - 24, NEU_LADEN.1));
        bis(d, 5, "Menü", |_| kern::fenster::knopf_mitte("browser", 10).is_some());
        d.ruhe(200);
        d.tippen(P);
        bis(d, 5, "Menü zu", |_| kern::fenster::knopf_mitte("browser", 10).is_none());
        d.ruhe(200);
        d.tippen(NEU_LADEN);
        d.ruhe(1200);
        assert_eq!(geholt(), runde, "einmal neu geladen");
    }
    // Wischen danach markiert nichts und hält den Zeiger nicht in der Seite fest
    d.tippen((d.m.logisch(d.fenster().x1) - 24, NEU_LADEN.1));
    bis(d, 5, "Menü", |_| kern::fenster::knopf_mitte("browser", 10).is_some());
    d.ruhe(200);
    d.tippen(P);
    d.ruhe(300);
    for _ in 0..2 {
        schieben(d, P, 160, 10);
        d.bild(None);
        d.ruhe(300);
    }
    d.tippen(NEU_LADEN);
    d.ruhe(1200);
    assert_eq!(geholt(), 5, "die Werkzeugleiste geht noch");
    assert!(!GEHOLT.lock().unwrap().iter().any(|w| w.starts_with("/ziel")), "der Verweis unter dem Tipp");
    d.beenden(pid);
}

/// Antwortet ein Server nicht, beginnt die Fehlerseite oben, auch wenn die
/// Seite davor gerollt war. Ein Verweis auf eine Mailadresse sagt, dass er
/// hier nicht geht.
fn ins_leere(d: &mut Geraet, port: u16) {
    let [oben, gerollt] = [0, 160].map(|weg| {
        let pid = oeffnen(d, port, "ins_leere");
        if weg > 0 {
            schieben(d, P, weg, 10);
            d.bild(None);
            d.ruhe(300);
        }
        d.tippen(P);
        bis(d, 15, "Abruf", |_| GEHOLT.lock().unwrap().iter().any(|w| w == "/weg"));
        bis(d, 15, "Fehlerseite", |d| farbe(d, P.0, P.1) != 0xC0_D0E0);
        d.ruhe(1500);
        foto(d.a.bild(), &format!("browser_fehler_{weg}_{}", d.m.viertel()));
        // ohne Werkzeugleiste und Meldung (die Punkte darin laufen)
        let mut c = inhalt(d);
        c.y0 = d.m.kante(seite_oben() + 40);
        let bild = ausschnitt(d.a.bild(), c);
        d.beenden(pid);
        bild
    });
    assert!(oben == gerollt, "Fehlerseite beginnt oben");
    let pid = oeffnen(d, port, "post");
    unsafe extern "C" {
        fn ns_meldung_text() -> *const core::ffi::c_char;
    }
    d.tippen(P);
    // SAFETY: nullterminierter statischer Text aus c/meldung.c.
    bis(d, 5, "Meldung", |_| unsafe { std::ffi::CStr::from_ptr(ns_meldung_text()) }.to_bytes() == b"This link cannot be opened here");
    d.ruhe(300);
    foto(d.a.bild(), &format!("browser_post_{}", d.m.viertel()));
    d.beenden(pid);
}

/// Ein anderes Programm (RSS) zeigt etwas im offenen Browser: Er kommt nach
/// vorn und öffnet es in einem neuen Tab, ab dem fünften in diesem.
fn von_aussen(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "verweise");
    let auf_schirm = |d: &Geraet| farbe(d, P.0, P.1) == 0xF8_8000;
    for i in 0..6 {
        let info = kern::starte_name("info").expect("info");
        d.ruhe(600);
        assert!(!auf_schirm(d), "anderes Programm davor");
        desktop::shell::im_browser(&format!("http://127.0.0.1:{port}/aussen{i}"));
        bis(d, 15, "Seite von aussen", |_| GEHOLT.lock().unwrap().iter().any(|w| *w == format!("/aussen{i}")));
        bis(d, 5, "Browser vorn", |d| auf_schirm(d));
        d.beenden(info);
    }
    foto(d.a.bild(), &format!("browser_von_aussen_{}", d.m.viertel()));
    assert_eq!(kern::liste().iter().filter(|p| p.name == "browser").count(), 1);
    d.beenden(pid);
}

/// Halten, dann ziehen markiert genau die Wörter unter dem Finger: gleich
/// nach dem Laden, nach dem Rollen und vergrössert.
fn markieren(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "text");
    let links = d.m.logisch(d.fenster().x0) + 5;
    // (gerollt, Zoom in Prozent)
    for (rollen, zoom) in [(0, 100), (164, 100), (0, 150), (120, 150)] {
        if zoom != 100 && rollen == 0 {
            d.an_den_anfang(P);
            d.ruhe(300);
            kern::sys::eingabe::zoom(1500, P.0, P.1);
            d.ruhe(800);
        }
        // wo die Seite jetzt steht: Zeile `i` beginnt bei `oben + i * hoch`
        let hoch = 40 * zoom / 100;
        if rollen > 0 {
            schieben(d, P, rollen, 10);
            d.bild(None);
            d.ruhe(400);
        }
        kern::sys::ablage_text_setzen("");
        let von = (links + 2, P.1);
        let bis_x = links + 200;
        // 300 bis 600 ms halten, dann ziehen (gesten.rs)
        let t = d.t + 420;
        while d.t < t {
            d.bild(Some(von));
            std::thread::sleep(Duration::from_millis(8));
        }
        for i in 0..=12 {
            d.bild(Some((von.0 + (bis_x - von.0) * i / 12, von.1)));
            std::thread::sleep(Duration::from_millis(8));
        }
        for _ in 0..8 {
            d.bild(Some((bis_x, von.1)));
            std::thread::sleep(Duration::from_millis(8));
        }
        d.bild(None);
        bis(d, 5, "Text kopiert", |_| kern::sys::ablage_text().is_some_and(|t| !t.is_empty()));
        d.ruhe(300);
        foto(d.a.bild(), &format!("browser_markiert_{rollen}_{zoom}_{}", d.m.viertel()));
        let t = kern::sys::ablage_text().unwrap();
        println!("Massstab {}/4, gerollt {rollen}, Zoom {zoom}: „{t}“", d.m.viertel());
        assert!(t.starts_with("Zeile ") && !t.contains('\n') && !t[6..].contains("Zeile"), "genau eine Zeile: „{t}“");
        // Der blaue Balken beginnt beim ersten Buchstaben, endet beim Finger
        // und ist nur in dieser Zeile. (Die Schrift ist gleich blau, füllt
        // aber keine halbe Zeile.)
        let blau = |d: &Geraet, x: i32, y: i32| farbe(d, x, y) == 0x00_00F8;
        let balken = |d: &Geraet, x: i32| (-hoch..=hoch).filter(|y| blau(d, x, von.1 + y)).count() as i32;
        let (da, weg) = (balken(d, links + 1), balken(d, bis_x + 30));
        assert!(da > hoch * 2 / 3 && da < hoch * 3 / 2 && weg < hoch / 2, "Balken {da} hoch, daneben {weg}");
        assert!(blau(d, links + 1, von.1) || blau(d, links, von.1), "unter dem Finger");
        d.tippen((bis_x + 60, von.1 + hoch));
        d.ruhe(2600);
    }
    d.beenden(pid);
}

/// Kein Platz für den Ring: Die Seite rollt wie früher.
fn ohne_ring(d: &mut Geraet, port: u16) {
    let pid = oeffnen(d, port, "lang");
    let vorher = ausschnitt(d.a.bild(), d.fenster());
    rollflaeche::AUS.store(true, Relaxed);
    schieben(d, P, 120, 10);
    d.bild(None);
    d.ruhe(300);
    rollflaeche::AUS.store(false, Relaxed);
    assert!(ausschnitt(d.a.bild(), d.fenster()) != vorher, "gerollt");
    wie_neu(d, "ohne_ring");
    d.beenden(pid);
}

/// Die Startseite passt genau ins Fenster, reicht bis an dessen Rand und
/// endet unten mit seinen runden Ecken.
fn startseite(d: &mut Geraet) {
    let pid = kern::datei::starten("/sys/browser", "");
    assert!(pid >= 0, "Browser startet: {pid}");
    let seite = |d: &Geraet, x: i32, y: i32| farbe(d, x, y) == 0xF0_F4F8;
    let c = |d: &Geraet| d.m.clip_logisch(d.fenster());
    bis(d, 30, "Startseite", |d| kern::fenster::mit_welt(|w| w.aktiv()).is_some() && seite(d, 300, c(d).y1 - 20));
    d.ruhe(1500);
    foto(d.a.bild(), &format!("browser_start_{}", d.m.viertel()));
    assert!(!rollflaeche::zu_rollen(), "die Startseite passt ganz ins Fenster");
    let c = c(d);
    for (x, y) in [(c.x0 + 6, 200), (c.x1 - 7, 200), (320, c.y1 - 7)] {
        assert!(seite(d, x, y), "Seite bis an den Rand bei ({x}, {y}): {:06x}", farbe(d, x, y));
    }
    for x in [c.x0 + 8, c.x1 - 9] {
        assert!(!seite(d, x, c.y1 - 8), "runde Ecke bei {x}");
    }
    d.beenden(pid as u32);
}

/// Wechselt das System das Design, tut es die offene Seite auch und steht
/// danach an derselben Stelle. Eine ohne dunkles Design bleibt, wie sie ist,
/// und eine, in der jemand etwas ausgefüllt hat, ebenfalls.
fn design_wechselt(d: &mut Geraet, port: u16) {
    let stellen = |d: &mut Geraet, dunkel: bool| {
        desktop::konfig::design_setzen(if dunkel { desktop::konfig::Design::Dunkel } else { desktop::konfig::Design::Hell });
        d.stil(0);
        assert_eq!(kern::dunkel::AN.load(Relaxed), dunkel);
        d.ruhe(1500);
    };
    let geholt = |seite: &str| GEHOLT.lock().unwrap().iter().filter(|w| *w == seite).count();
    let mitte = |d: &Geraet| farbe(d, 100, P.1);
    let pid = oeffnen(d, port, "design");
    schieben(d, P, 160, 10);
    d.bild(None);
    d.ruhe(300);
    let hell = mitte(d);
    assert_eq!(hell >> 16, 0xF8, "hell: {hell:06x}");
    stellen(d, true);
    assert_eq!((mitte(d), geholt("/design")), (hell & 0xFFFF | 0x10_0000, 2), "dieselbe Zeile, dunkel");
    foto(d.a.bild(), &format!("browser_design_{}", d.m.viertel()));
    wie_neu(d, "design");
    stellen(d, false);
    assert_eq!((mitte(d), geholt("/design")), (hell, 3), "und wieder hell");
    // Ein Zeichen ins Feld (Zeile 4), dann verlässt die Seite es selbst
    let y = seite_oben() + 4 * 60 - 160 + 15;
    d.tippen((400, y));
    bis(d, 10, "Fokus", |_| kern::sys::tastatur_soll().1.is_some());
    kern::sys::eingabe::taste(u32::from(b'x') << 8);
    bis(d, 10, "Fokus weg", |_| kern::sys::tastatur_soll().1.is_none());
    d.ruhe(300);
    stellen(d, true);
    foto(d.a.bild(), &format!("browser_ausgefuellt_{}", d.m.viertel()));
    assert_eq!((farbe(d, 100, seite_oben() + 40) >> 16, geholt("/design")), (0xF8, 3), "ausgefüllt: bleibt stehen");
    d.beenden(pid);
    stellen(d, false);
    // Ebenso mit einem Kästchen, einem Optionsfeld oder einem Eintrag der
    // Liste. Steht das Kästchen wieder wie am Anfang, wechselt sie
    for (was, zeile, weiter, soll) in [("Kästchen", 1, None, 1), ("Optionsfeld", 2, None, 1), ("Liste", 0, Some(80), 1), ("Kästchen zurück", 1, Some(0), 2)] {
        let pid = oeffnen(d, port, "design");
        let y = seite_oben() + zeile * 60 + 20;
        for y in [Some(0), weiter].into_iter().flatten().map(|v| y + v) {
            d.tippen((315, y));
            d.ruhe(500);
        }
        foto(d.a.bild(), &format!("browser_gewaehlt_{zeile}_{soll}_{}", d.m.viertel()));
        stellen(d, true);
        assert_eq!(geholt("/design"), soll, "{was}");
        d.beenden(pid);
        stellen(d, false);
    }
    stellen(d, true);
    let pid = oeffnen(d, port, "innen");
    let vorher = farbe(d, 450, P.1);
    stellen(d, false);
    stellen(d, true);
    assert_eq!((farbe(d, 450, P.1), geholt("/innen")), (vorher, 1), "ohne dunkles Design bleibt sie hell");
    d.beenden(pid);
    stellen(d, false);
}

fn alles(m: Mass) {
    let nur = std::env::var("ROLL_NUR").unwrap_or_default();
    let dran = |n: &str| nur.is_empty() || nur == n;
    let mut d = Geraet::neu("browser_rollen", m, |_| {});
    let port = server();
    if dran("start") {
        startseite(&mut d);
    }
    // wo die Seite beginnt: die erste Zeile mit ihrer Farbe
    let pid = oeffnen(&mut d, port, "innen");
    let fy = d.m.logisch(d.fenster().y0);
    let ab = (fy..300).find(|&y| farbe(&d, 200, y) == 0xF8_E0C0).expect("Seite") - fy;
    SEITE_AB.store(ab, Relaxed);
    foto(d.a.bild(), &format!("browser_{}", m.viertel()));
    d.beenden(pid);
    for stil in [0, 2] {
        if !dran("bild") {
            break;
        }
        d.stil(stil);
        let pid = oeffnen(&mut d, port, "lang");
        let e = d.pruefe(&format!("browser_{stil}"), P, Erlaubt::Karte(0));
        println!("Massstab {}/4, Stil {stil}: {e:?}", m.viertel());
        d.pruefe_ruhelage(&format!("browser_{stil}"), P);
        d.beenden(pid);
    }
    d.stil(0);
    if dran("folgt") {
        let pid = oeffnen(&mut d, port, "lang");
        let vorher = kern::system_belegt();
        schieben(&mut d, P, 120, 10);
        println!("Massstab {}/4: Ring und Streifen {} KB", m.viertel(), kern::system_belegt().saturating_sub(vorher) / 1024);
        d.bild(None);
        d.ruhe(300);
        for (tempo, bremse) in [(3, 0), (3, 15_000), (6, 15_000), (12, 15_000), (6, 30_000)] {
            d.an_den_anfang(P);
            d.ruhe(300);
            let f = d.folgt(P, tempo, bremse);
            println!("Massstab {}/4, {tempo} Punkte je Bild, {} ms je Streifen: {f:?}", m.viertel(), bremse / 1000);
            assert!(f.stillstand <= 2 && f.bewegt >= f.bilder - 2 && f.rueckstand <= 2 * d.m.kante(tempo) + 2, "hängt am Finger: {f:?}");
        }
        d.beenden(pid);
    }
    type Teil = (&'static str, fn(&mut Geraet, u16));
    let teile: [Teil; 14] = [("neben", neben_dem_menue), ("leere", ins_leere), ("markieren", markieren), ("treffer", treffer), ("anhalten", anhalten), ("lebend", lebende_seite), ("mitten", mitten_im_lauf), ("innen", innen_rollt), ("feld", textfeld), ("ohne", ohne_ring), ("design", design_wechselt), ("aussen", von_aussen), ("quer", quer_rollen), ("menue", menue)];
    for (name, f) in teile.into_iter().filter(|t| dran(t.0)) {
        println!("Massstab {}/4: {name}", m.viertel());
        f(&mut d, port);
    }
    assert!(kern::neue_abstuerze().is_empty());
}

/// NetSurf liest seine Dateien (Stilvorlagen) nach Umgebungsvariablen, und die
/// C-Laufzeit kennt nur die vom Programmstart; der Massstab gilt für den
/// ganzen Lauf. Darum startet der Test sich je Massstab noch einmal selbst.
/// `ROLL_MASS` (8, 5 oder 4) beschränkt es.
#[test]
fn seite_rollt_wie_neu_gezeichnet() {
    if let Ok(v) = std::env::var("BROWSER_MASS") {
        return alles(Mass::aus_vierteln(v.parse().unwrap()));
    }
    let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into());
    // ohne Laufwerk: „:“ trennt die Einträge
    let ohne_lw = |p: String| p.replace('\\', "/").split_once(':').map_or(p.clone(), |(_, rest)| rest.to_string());
    for v in ["8", "5", "4"].into_iter().filter(|v| std::env::var("ROLL_MASS").map_or(true, |m| m == *v)) {
        let aus = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--nocapture", "--test-threads=1"])
            .env("BROWSER_MASS", v)
            .env("NETSURF_RES1", ohne_lw(format!("{q}/erzeugt/res")))
            .env("NETSURF_RES2", ohne_lw(format!("{q}/netsurf/frontends/framebuffer/res")))
            .env("NETSURF_RES3", ohne_lw(env!("CARGO_MANIFEST_DIR").replace("desktop", "netsurf/res")))
            .status()
            .unwrap();
        assert!(aus.success(), "Massstab {v}/4 gescheitert (siehe oben)");
    }
}
