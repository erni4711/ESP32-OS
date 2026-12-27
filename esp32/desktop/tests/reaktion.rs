//! Jede Berührung antwortet sofort: Setzt der Finger auf ein Bedienelement,
//! ändert spätestens das übernächste Bild dort etwas.
//!
//! Jedes Programm wird geöffnet und abgetastet: erst alle seine Knöpfe (der
//! Finger rutscht danach weg, es wird also nichts ausgelöst), dann ein Raster
//! dazwischen. Tut ein Tipp dort etwas, war es ein Bedienelement, und auch
//! das muss schon beim Aufsetzen antworten.
//!
//! Fast die ganze Zeit klingt etwas aus. Deshalb teilen sich mehrere Prozesse
//! die Programme (`REAKTION_TEIL`: der wievielte dieser ist).
//!
//! `REAKTION=uhr,rss` beschränkt auf diese Programme (in einem Prozess),
//! `REAKTION_LISTE=1` nennt nur die Funde.
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::fenster::{self, Knopf};
use kern::grafik::Clip;
use kern::mass::Mass;
use kern::sys;
use rollen_gemeinsam::Geraet;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[global_allocator]
static A: KernAlloc = KernAlloc;

/// Programm, Parameter
const PROGRAMME: &[(&str, &str)] = &[
    ("einstellungen", ""),
    ("einstellungen", "style"),
    ("einstellungen", "display"),
    ("einstellungen", "power"),
    ("einstellungen", "time"),
    ("einstellungen", "sound"),
    ("einstellungen", "storage"),
    ("dateimanager", "/sys/bilder"),
    ("dateimanager", "/sys"),
    ("bildbetrachter", ""),
    ("bildbetrachter", "/sys/bilder/a.png"),
    ("pdfbetrachter", "/sd0/1/bericht.pdf"),
    ("notizen", ""),
    ("notizen", "/sys/Notizen/Einkauf.txt"),
    ("rechner", ""),
    ("uhr", ""),
    ("wetter", ""),
    ("kalender", ""),
    ("musik", ""),
    ("malen", ""),
    ("umrechner", ""),
    ("passwordgen", ""),
    ("wlananalyse", ""),
    ("netzwerk", ""),
    ("rss", ""),
    ("taskmanager", ""),
    ("info", ""),
    ("appstore", ""),
    ("wol", ""),
    ("dateiserver", ""),
    ("meshtastic", ""),
    ("radio", ""),
    ("fern", ""),
    ("zahlenschieber", ""),
    ("minenfeld", ""),
    ("sudoku", ""),
    ("vier", ""),
    ("schlange", ""),
    ("paare", ""),
    ("solitaer", ""),
    ("schach", ""),
];

/// So viele Prozesse teilen sich die Programme.
const TEILE: usize = 6;
/// Abstand des Rasters zwischen den Knöpfen
const RASTER: i32 = 44;
/// Der Text einer Notiz: Beim Aufsetzen steht noch nicht fest, ob der Finger
/// rollt oder die Marke setzt; die erscheint erst beim Loslassen.
const TEXT: (&str, u32) = ("notizen", 4);

/// Knöpfe des aktiven Fensters, wie der Finger sie trifft, und das Fenster.
fn knoepfe() -> (Clip, Vec<Knopf>) {
    fenster::mit_welt(|w| {
        let s = w.aktiv().expect("Fenster");
        let f = w.slots[s].as_ref().unwrap().fenster.as_ref().unwrap();
        (w.fenster_rechteck(s), f.knoepfe.clone())
    })
}

fn ausschnitt(d: &Geraet, c: Clip) -> Vec<u16> {
    let g = d.m.clip(c);
    rollen_gemeinsam::ausschnitt(d.a.bild(), g.schnitt(Clip { x0: 0, y0: 0, x1: d.a.bild().gw() as i32, y1: d.a.bild().gh() as i32 }))
}

/// Setzt den Finger auf und zählt die Bilder, bis sich in `c` etwas ändert.
fn aufsetzen(d: &mut Geraet, p: (i32, i32), c: Clip) -> Option<u32> {
    let vorher = ausschnitt(d, c);
    (1..=2).find(|_| {
        d.bild(Some(p));
        // (Regler, Zeichenflächen und Tasten beantwortet das Programm selbst)
        std::thread::sleep(Duration::from_millis(12));
        ausschnitt(d, c) != vorher
    })
}

/// Ändert sich dort ohne Finger nichts (Sekunden, eine Meldung, die kommt)?
fn steht_still(d: &mut Geraet, c: Clip) -> bool {
    let vorher = ausschnitt(d, c);
    (0..120).all(|_| {
        d.bild(None);
        std::thread::sleep(Duration::from_millis(10));
        ausschnitt(d, c) == vorher
    })
}

/// `REAKTION_FOTOS=1` legt zu jedem Fund ein Bild nach `<temp>/rollen_bilder`.
fn fund_foto(d: &Geraet, name: &str, nr: i32) {
    if std::env::var_os("REAKTION_FOTOS").is_some() {
        rollen_gemeinsam::foto(d.a.bild(), &format!("fund_{name}_{nr}"));
    }
}

/// Der Finger rutscht aus dem Knopf und geht weg: kein Tipp.
fn wegrutschen(d: &mut Geraet, p: (i32, i32)) {
    let dy = if p.1 > 180 { -1 } else { 1 };
    for i in 1..=8 {
        d.bild(Some((p.0, p.1 + 6 * i * dy)));
    }
    for _ in 0..6 {
        // (kein Schwung)
        d.bild(Some((p.0, p.1 + 48 * dy)));
    }
    d.bild(None);
    d.ruhe(60);
}

fn pruefen(d: &mut Geraet, name: &str, arg: &str) -> Vec<String> {
    let stil = kern::thema::STIL.load(Relaxed);
    let pid = d.starten(name, arg);
    let mut funde = Vec::new();
    let (f, alle) = knoepfe();
    let mitte = |k: &Knopf| (f.x0 + k.x + k.w / 2, f.y0 + k.y + k.h / 2);
    for k in alle.iter().filter(|k| (name, k.id) != TEXT) {
        d.ruhe(30);
        // (er rollt mit; am Rand der Liste ist er angeschnitten)
        let jetzt = knoepfe().1.into_iter().find(|n| (n.id, n.w, n.h) == (k.id, k.w, k.h) && n.h >= 24);
        let Some(k) = jetzt.filter(|k| (0..640).contains(&mitte(k).0) && (0..fenster::hoehe()).contains(&mitte(k).1)) else { continue };
        let p = mitte(&k);
        let lage = Clip { x0: f.x0 + k.x, y0: f.y0 + k.y, x1: f.x0 + k.x + k.w, y1: f.y0 + k.y + k.h };
        if aufsetzen(d, p, lage).is_none() {
            fund_foto(d, name, k.id as i32);
            funde.push(format!("{name} {arg}: Knopf {} ({}, {}, {}, {}){}", k.id, k.x, k.y, k.w, k.h, if k.kein_rahmen { " ohne Rahmen" } else { "" }));
        }
        wegrutschen(d, p);
    }
    'raster: for y in (f.y0 + 60..f.y1 - 16).step_by(RASTER as usize) {
        for x in (f.x0 + 24..f.x1 - 16).step_by(RASTER as usize) {
            d.ruhe(30);
            let (px, py) = (x - f.x0, y - f.y0);
            let dort = knoepfe().1.into_iter().rev().find(|k| (k.x..k.x + k.w).contains(&px) && (k.y..k.y + k.h).contains(&py));
            // (in einer gerollten Liste liegt er bis zu einen Punkt daneben)
            if dort.as_ref().is_some_and(|k| py < k.y + 2 || py >= k.y + k.h - 2) {
                continue;
            }
            let hier = Clip { x0: x - 20, y0: y - 20, x1: x + 20, y1: y + 20 };
            if let Some(k) = dort {
                // (auch am Rand der Liste, wo er halb verdeckt ist)
                if (name, k.id) != TEXT && aufsetzen(d, (x, y), hier).is_none() {
                    funde.push(format!("{name} {arg}: Stelle ({x}, {y}) auf {k:?}"));
                    fund_foto(d, name, x * 1000 + y);
                }
                wegrutschen(d, (x, y));
                continue;
            }
            let (vorher, fokus) = (ausschnitt(d, f), sys::textfeld_mit_fokus());
            let n = aufsetzen(d, (x, y), hier);
            d.bild(None);
            // (ein Tipp ohne Folgen verklingt)
            d.ruhe(120);
            // (daneben getippt: Das Eingabefeld gibt die Tastatur ab)
            if fokus.is_some() && sys::textfeld_mit_fokus().is_none() {
                continue;
            }
            if n.is_none() && ausschnitt(d, f) != vorher && steht_still(d, f) {
                fund_foto(d, name, x * 1000 + y);
                funde.push(format!("{name} {arg}: Stelle ({x}, {y})"));
            }
            let da = kern::liste().iter().any(|p| p.pid == pid && !p.endet);
            if !da || knoepfe().0 != f || kern::thema::STIL.load(Relaxed) != stil {
                break 'raster;
            }
        }
    }
    d.beenden(pid);
    funde
}

/// Jeden Teil in einem eigenen Prozess prüfen.
fn verteilen() {
    let ich = std::env::current_exe().unwrap();
    let teile: Vec<_> = (0..TEILE)
        .map(|i| std::process::Command::new(&ich).arg("--nocapture").env("REAKTION_TEIL", i.to_string()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap())
        .map(|p| std::thread::spawn(move || p.wait_with_output().unwrap()))
        .collect();
    let mut gut = true;
    for t in teile {
        let aus = t.join().unwrap();
        gut &= aus.status.success();
        for z in [&aus.stdout, &aus.stderr].iter().flat_map(|a| String::from_utf8_lossy(a).lines().map(str::to_owned).collect::<Vec<_>>()) {
            if !aus.status.success() || z.contains("Funde") {
                println!("{z}");
            }
        }
    }
    assert!(gut, "Berührungen ohne sofortige Antwort (oben)");
}

#[test]
fn jede_beruehrung_antwortet() {
    let nur = std::env::var("REAKTION").ok();
    let teil: Option<usize> = std::env::var("REAKTION_TEIL").ok().and_then(|t| t.parse().ok());
    if nur.is_none() && teil.is_none() {
        return verteilen();
    }
    let m = match std::env::var("KACHEL_MASS").as_deref() {
        Ok("4") => Mass::EINS,
        Ok("5") => Mass::FUENF_VIERTEL,
        _ => Mass::ZWEI,
    };
    let mut d = Geraet::neu(&format!("reaktion{}", teil.unwrap_or(TEILE)), m, |w| {
        std::fs::create_dir_all(w.join("bilder")).unwrap();
        std::fs::create_dir_all(w.join("Notizen")).unwrap();
        std::fs::write(w.join("Notizen/Einkauf.txt"), "Milch\nBrot\nÄpfel\n").unwrap();
        for (name, ton) in [("a", 0x30u32), ("b", 0x80), ("c", 0xD0)] {
            let px: Vec<u32> = (0..300 * 200).map(|i| 0xFF00_0000 | ton << 16 | (i % 300) / 2 << 8 | i / 300).collect();
            std::fs::write(w.join(format!("bilder/{name}.png")), spatz::image::encode_png(300, 200, &px)).unwrap();
        }
    });
    kern::datei::einhaengen("/sd0/1", &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdf"));
    fenster::BEWEGUNG.store(true, Relaxed);
    let mut funde = Vec::new();
    let stil = kern::thema::STIL.load(Relaxed);
    let gefragt = |(i, p): &(usize, &(&str, &str))| match &nur {
        Some(n) => n.split(',').any(|n| n == p.0),
        None => teil.is_none_or(|t| i % TEILE == t),
    };
    for (_, &(name, arg)) in PROGRAMME.iter().enumerate().filter(gefragt) {
        d.ohne_mitteilung();
        // (auf der Seite „Stil“ wählt das Raster einen; in „KolibriOS“
        // leuchtet mit Absicht nichts)
        if kern::thema::STIL.load(Relaxed) != stil {
            d.stil(stil);
        }
        let neu = pruefen(&mut d, name, arg);
        println!("{name} {arg}: {} Funde", neu.len());
        neu.iter().for_each(|f| println!("  {f}"));
        funde.extend(neu);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(funde.is_empty() || std::env::var_os("REAKTION_LISTE").is_some(), "{} Berührungen ohne sofortige Antwort:\n{}", funde.len(), funde.join("\n"));
}
