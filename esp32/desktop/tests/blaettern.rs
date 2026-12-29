//! Seiten hängen am Finger ([`kern::blaettern`]): Kalender, PDF, Bilder und
//! „Zurück vom Rand“. Gezogen wird über die Gesten, ausgegeben in Kacheln auf
//! drei Bildspeicher wie am Board. Geprüft wird, dass sich vom ersten Bild an
//! etwas bewegt und dass am Ende genau das steht, was das Programm frisch
//! zeichnet.
//!
//! `BLATT_FOTOS=1` legt Zwischenbilder nach `<temp>/rollen_bilder`,
//! `KACHEL_MASS` wählt den Massstab (4, 5, 8; Vorgabe 8).
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::blaettern;
use kern::grafik::Puffer;
use kern::mass::Mass;
use rollen_gemeinsam::{Geraet, abstand, ausschnitt, foto, sys_neu};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

struct Fall<'a> {
    name: &'a str,
    /// Hier setzt der Finger auf.
    p: (i32, i32),
    /// Welche Seite das Programm zeigt
    stand: &'a dyn Fn() -> String,
}

fn fotos() -> bool {
    std::env::var_os("BLATT_FOTOS").is_some()
}

/// Zieht in Schritten von `je` Punkten, `n` Bilder lang, und liefert die,
/// die nichts bewegt haben, nachdem der Finger über der Schwelle war.
///
/// Zeichnet das Programm gerade die neue Seite, steht das Bild so lange (am PC
/// ist das kürzer als ein Bild, ausser er ist voll). Danach muss es ohne den
/// Finger nachkommen, und das darf nur für das eine Zeichnen vorkommen.
fn ziehen(d: &mut Geraet, f: &Fall<'_>, je: i32, n: i32, was: &str) -> Vec<String> {
    let ab = |i: i32| (f.p.0 + je * i, f.p.1);
    let (mut ohne, mut gewartet) = (Vec::new(), 0);
    d.a.arbeit.clear();
    for i in 0..=n {
        let mut neu = d.bild(Some(ab(i)));
        let seit = Instant::now();
        gewartet += u32::from(!neu && d.a.wartet());
        while !neu && d.a.wartet() {
            assert!(seit.elapsed() < Duration::from_secs(60), "{} {was}: Bild {i} steht immer noch", f.name);
            std::thread::sleep(Duration::from_millis(1));
            neu = d.a.schritt();
        }
        if fotos() && i % 5 == 0 {
            foto(d.a.bild(), &format!("{}_{was}_{i:02}", f.name));
        }
        // (beim Aufsetzen, und noch einmal, wenn sie eben noch rollte, sucht
        // das Programm, was auf der Seite liegt; auf einem vollen PC käme es
        // sonst manchmal zu spät)
        while blaettern::lage().is_none() && blaettern::sucht() {
            assert!(seit.elapsed() < Duration::from_secs(60), "{} {was}: sucht immer noch", f.name);
            std::thread::sleep(Duration::from_millis(1));
        }
        // (beim Aufsetzen und bis zur Schwelle bewegt sich noch nichts)
        if (je * i).abs() > 2 * desktop::gesten::SCHWELLE {
            ohne.extend((!neu).then(|| format!("{was} {i}")));
            let (_, v) = blaettern::lage().unwrap_or_else(|| panic!("{} {was}: Bild {i}, nichts hängt am Finger", f.name));
            let soll = -(je * i) as f32 * d.m.faktor();
            assert!((v as f32 - soll).abs() <= 1.0 || v.signum() == soll.signum() as i32 && v.abs() < soll.abs() as i32, "{} {was}: Bild {i}, Versatz {v} statt {soll}", f.name);
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    aufwand(d, f, was);
    assert!(gewartet <= 2, "{} {was}: Das Bild stand {gewartet}-mal, weil das Programm zeichnete", f.name);
    ohne
}

/// Was die Bilder seit dem Aufsetzen gekostet haben (nur zum Nachsehen: Die
/// Zeit am PC hängt davon ab, was er sonst tut).
fn aufwand(d: &mut Geraet, f: &Fall<'_>, was: &str) {
    let v = core::mem::take(&mut d.a.arbeit);
    let us = |i: usize| v[i].0.as_micros();
    let mut nach: Vec<usize> = (0..v.len()).collect();
    nach.sort_by_key(|&i| us(i));
    if let (Some(&m), Some(&z)) = (nach.get(v.len() / 2), nach.last()) {
        println!("Aufwand {} {was}: {} Bilder, je {} µs in {} Stücken, längstes {} µs in {}", f.name, v.len(), us(m), v[m].1, us(z), v[z].1);
    }
}

fn loslassen(d: &mut Geraet, f: &Fall<'_>, was: &str) {
    // (400 Bilder, in denen sich etwas bewegt, sind sicher zu viel; wie lange
    // das Programm für die neue Seite braucht, hängt vom Rechner ab)
    let (seit, mut bewegt) = (Instant::now(), 0);
    for i in 0.. {
        bewegt += u32::from(d.bild(None));
        if fotos() && i % 5 == 0 && i < 40 {
            foto(d.a.bild(), &format!("{}_{was}_los_{i:02}", f.name));
        }
        if blaettern::lage().is_none() {
            break;
        }
        assert!(bewegt < 400 && seit.elapsed() < Duration::from_secs(60), "{} {was}: kommt nicht zur Ruhe, {bewegt} Bilder", f.name);
        std::thread::sleep(Duration::from_millis(8));
    }
    d.ruhe(250);
}

/// Was steht, muss sein, was das Programm frisch zeichnet.
fn wie_frisch(d: &mut Geraet, f: &Fall<'_>, was: &str) {
    d.ohne_mitteilung();
    let c = d.fenster();
    let ist = ausschnitt(d.a.bild(), c);
    sys_neu();
    // (unter Last zeichnen Bild und PDF länger, ohne dass sich etwas rührt)
    d.ruhe(800);
    let soll = ausschnitt(d.a.bild(), c);
    let b = (c.x1 - c.x0) as usize;
    // (die runden Ecken mischen sich mit dem, was von ihnen schon da ist)
    let (ecke, h) = (d.m.kante(24) as usize, soll.len() / b);
    let darf = |i: usize| if (i % b).min(b - 1 - i % b) < ecke && (i / b).min(h - 1 - i / b) < ecke { 2 } else { 0 };
    let anders: Vec<usize> = (0..ist.len()).filter(|&i| abstand(ist[i], soll[i]) > darf(i)).collect();
    if let (Some(a), Some(z)) = (anders.first(), anders.last()) {
        let p = d.a.bild();
        let mut q = Puffer { w: p.w, h: p.h, px: p.px.clone(), mass: p.mass };
        for (y, zeile) in (c.y0 as usize..).zip(ist.chunks(b)) {
            let ab = y * q.gw() + c.x0 as usize;
            q.px[ab..ab + b].copy_from_slice(zeile);
        }
        foto(&q, &format!("{}_{was}_ist", f.name));
        foto(d.a.bild(), &format!("{}_{was}_soll", f.name));
        panic!("{} {was}: {} Punkte anders als frisch gezeichnet, von ({}, {}) bis ({}, {})", f.name, anders.len(), a % b, a / b, z % b, z / b);
    }
}

/// Über die Hälfte nach links, kurz angezogen, zurückgeschnippt.
fn blaettern_am_finger(d: &mut Geraet, f: &Fall<'_>) {
    let start = (f.stand)();
    let mut ohne = ziehen(d, f, -13, 26, "weiter");
    loslassen(d, f, "weiter");
    let naechste = (f.stand)();
    assert_ne!(naechste, start, "{}: nicht weitergeblättert", f.name);
    wie_frisch(d, f, "weiter");
    ohne.extend(ziehen(d, f, 9, 8, "angezogen"));
    for _ in 0..8 {
        // (der Finger hält still: kein Schwung)
        d.bild(Some((f.p.0 + 72, f.p.1)));
    }
    loslassen(d, f, "angezogen");
    assert_eq!((f.stand)(), naechste, "{}: federt nicht zurück", f.name);
    wie_frisch(d, f, "angezogen");
    ohne.extend(ziehen(d, f, 16, 6, "geschnippt"));
    loslassen(d, f, "geschnippt");
    assert_eq!((f.stand)(), start, "{}: ein kurzer Wisch genügt nicht", f.name);
    wie_frisch(d, f, "geschnippt");
    assert!(ohne.is_empty(), "{}: Bilder ohne Bewegung: {ohne:?}", f.name);
}

/// „Weiter“ und „Zurück“ antippen: Dieselbe Bewegung von selbst.
fn knoepfe(d: &mut Geraet, f: &Fall<'_>) {
    let start = (f.stand)();
    for (id, was) in [(3, "knopf_weiter"), (2, "knopf_zurueck")] {
        let vorher = blaettern::GEBLAETTERT.load(std::sync::atomic::Ordering::SeqCst);
        d.tippen(desktop::ui::knopf_mitte(f.name, id).unwrap());
        loslassen(d, f, was);
        assert_eq!(blaettern::GEBLAETTERT.load(std::sync::atomic::Ordering::SeqCst), vorher + 1, "{} {was}: wandert nicht", f.name);
        wie_frisch(d, f, was);
        assert_eq!((f.stand)() == start, id == 2, "{} {was}", f.name);
    }
}

/// Ein schneller Wisch, kaum dass der Finger aufliegt (Waveshare 28.12.): Zur
/// Seite hängt der Monat sofort an ihm, nach oben und unten wandert er gleich
/// los, statt auf das neue Bild zu warten.
fn schnell(d: &mut Geraet, f: &Fall<'_>) {
    use std::sync::atomic::Ordering::SeqCst;
    for ((dx, dy), was) in [((-90, 0), "schnell"), ((90, 0), "schnell_zurueck"), ((0, -90), "hoch"), ((0, 90), "runter")] {
        let seit = Instant::now();
        while !blaettern::gesucht() {
            assert!(seit.elapsed() < Duration::from_secs(20), "{} {was}: Niemand bereitet die Seite vor", f.name);
            d.bild(None);
            std::thread::sleep(Duration::from_millis(4));
        }
        let (start, vorher) = ((f.stand)(), blaettern::GEBLAETTERT.load(SeqCst));
        d.bild(Some(f.p));
        d.bild(Some((f.p.0 + dx / 3, f.p.1 + dy / 3)));
        assert_eq!(blaettern::lage().is_some(), dx != 0, "{} {was}: beim zweiten Bild", f.name);
        d.bild(Some((f.p.0 + dx, f.p.1 + dy)));
        let seit = Instant::now();
        while blaettern::lage().is_none() {
            assert!(seit.elapsed() < Duration::from_secs(5), "{} {was}: nichts wandert", f.name);
            d.bild(Some((f.p.0 + dx, f.p.1 + dy)));
        }
        loslassen(d, f, was);
        assert_eq!(blaettern::GEBLAETTERT.load(SeqCst), vorher + 1, "{} {was}: nicht genau einmal geblättert", f.name);
        assert_ne!((f.stand)(), start, "{} {was}", f.name);
        wie_frisch(d, f, was);
    }
}

/// Bei `p` eine Ebene tiefer, dann vom linken Rand zurück: erst nur
/// angezogen, dann ganz.
fn vom_rand(d: &mut Geraet, name: &str, p: (i32, i32)) {
    d.tippen(p);
    d.ruhe(700);
    let da = kern::sys::eingabe::zurueck_da;
    assert!(da(), "{name}: keine Ebene tiefer");
    let f = Fall { name, p: (3, 200), stand: &|| String::new() };
    let mut ohne = ziehen(d, &f, 11, 8, "angezogen");
    for _ in 0..8 {
        d.bild(Some((f.p.0 + 88, f.p.1)));
    }
    loslassen(d, &f, "angezogen");
    assert!(da(), "{name}: federt nicht zurück");
    wie_frisch(d, &f, "angezogen");
    ohne.extend(ziehen(d, &f, 14, 30, "zurueck"));
    loslassen(d, &f, "zurueck");
    assert!(!da(), "{name}: nicht zurück");
    wie_frisch(d, &f, "zurueck");
    assert!(ohne.is_empty(), "{name}: Bilder ohne Bewegung: {ohne:?}");
}

#[test]
fn am_finger() {
    use desktop::{bildbetrachter, pdfbetrachter};
    let m = match std::env::var("KACHEL_MASS").as_deref() {
        Ok("4") => Mass::EINS,
        Ok("5") => Mass::FUENF_VIERTEL,
        _ => Mass::ZWEI,
    };
    let mut d = Geraet::neu("blaettern", m, |w| {
        std::fs::create_dir_all(w.join("bilder")).unwrap();
        // quer, hoch, klein: nebeneinander nie gleich gross
        for (name, w0, h0, ton) in [("a", 1200, 800, 0x30u32), ("b", 500, 900, 0x80), ("c", 300, 200, 0xD0)] {
            let px: Vec<u32> = (0..w0 * h0).map(|i| 0xFF00_0000 | ton << 16 | (i % w0 * 255 / w0) << 8 | i / w0 * 255 / h0).collect();
            std::fs::write(w.join(format!("bilder/{name}.png")), spatz::image::encode_png(w0 as usize, h0 as usize, &px)).unwrap();
        }
    });
    kern::fenster::BEWEGUNG.store(true, std::sync::atomic::Ordering::Relaxed);

    let pid = d.starten("kalender", "");
    let monat = || format!("{:?}", desktop::kalender::monat_zuletzt());
    let f = Fall { name: "kalender", p: (420, 180), stand: &monat };
    blaettern_am_finger(&mut d, &f);
    schnell(&mut d, &f);
    // Ein Tag, und vom Rand zurück zum Monat
    vom_rand(&mut d, "kalender_tag", (420, 180));
    d.beenden(pid);

    let pid = d.starten("bildbetrachter", "/sys/bilder/a.png");
    let bild = || desktop::bildbetrachter::stand().split(' ').next().unwrap().to_string();
    blaettern_am_finger(&mut d, &Fall { name: "bild", p: (420, 180), stand: &bild });
    knoepfe(&mut d, &Fall { name: "bildbetrachter", p: (420, 180), stand: &bild });
    d.beenden(pid);

    let daten = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    kern::datei::einhaengen("/sd0/1", &daten.join("bilder"));
    kern::datei::einhaengen("/sd0/2", &daten.join("pdf"));
    let pid = d.starten("bildbetrachter", "/sd0/1/foto.jpg");
    let f = Fall { name: "bilder", p: (420, 180), stand: &bildbetrachter::stand };
    blaettern_am_finger(&mut d, &f);
    // Die Knöpfe führen gleich dorthin, vergrössert verschiebt der Wisch
    let vorher = bildbetrachter::stand();
    d.druecken("bildbetrachter", bildbetrachter::K_WEITER);
    loslassen(&mut d, &f, "Knopf");
    assert_ne!(bildbetrachter::stand(), vorher, "bilder: Knopf blättert nicht");
    wie_frisch(&mut d, &f, "Knopf");
    d.druecken("bildbetrachter", bildbetrachter::K_ZURUECK);
    loslassen(&mut d, &f, "Knopf");
    for i in 0..=12 {
        d.t += rollen_gemeinsam::MS;
        d.g.schritt(d.t, [Some((240 - 5 * i, 190)), Some((320 + 5 * i, 190))]);
        std::thread::sleep(Duration::from_millis(4));
    }
    d.ruhe(400);
    let vorher = bildbetrachter::stand();
    for i in 0..=12 {
        d.bild(Some((f.p.0 - 13 * i, f.p.1)));
        assert!(blaettern::lage().is_none(), "bilder: Ein vergrössertes Bild blättert");
        std::thread::sleep(Duration::from_millis(4));
    }
    d.ruhe(400);
    assert_eq!(bildbetrachter::stand(), vorher, "bilder: Ein vergrössertes Bild blättert");
    d.beenden(pid);

    let pid = d.starten("pdfbetrachter", "/sd0/2/bericht.pdf");
    let f = Fall { name: "pdf", p: (420, 180), stand: &pdfbetrachter::stand };
    blaettern_am_finger(&mut d, &f);
    // Mitten auf der Seite angezogen: Zurückgefedert steht sie wieder dort
    let oben = ausschnitt(d.a.bild(), d.fenster());
    for i in 0..=12 {
        d.bild(Some((300, 260 - 8 * i)));
        std::thread::sleep(Duration::from_millis(4));
    }
    d.ruhe(400);
    let vorher = ausschnitt(d.a.bild(), d.fenster());
    assert!(vorher != oben, "pdf: nicht gerollt");
    ziehen(&mut d, &f, -9, 8, "mitten");
    for _ in 0..20 {
        d.bild(Some((f.p.0 - 72, f.p.1)));
        std::thread::sleep(Duration::from_millis(8));
    }
    loslassen(&mut d, &f, "mitten");
    let (jetzt, c) = (ausschnitt(d.a.bild(), d.fenster()), d.fenster());
    let anders = (0..jetzt.len()).filter(|&i| abstand(jetzt[i], vorher[i]) > rollen_gemeinsam::darf_im_fenster(m, i, (c.x1 - c.x0) as usize, jetzt.len())).count();
    assert_eq!(anders, 0, "pdf: steht nach dem Zurückfedern woanders");
    // Danach rollt sie weiter, und auch aus dem Schwung heraus lässt sie sich
    // zur Seite ziehen
    let weiter = |d: &mut Geraet| {
        for i in 0..=6 {
            d.bild(Some((300, 200 + 12 * i)));
            std::thread::sleep(Duration::from_millis(4));
        }
        for _ in 0..3 {
            d.bild(None);
        }
    };
    weiter(&mut d);
    assert!(ausschnitt(d.a.bild(), d.fenster()) != jetzt, "pdf: rollt nach dem Zurückfedern nicht mehr");
    ziehen(&mut d, &f, -9, 8, "aus dem Schwung");
    for _ in 0..20 {
        d.bild(Some((f.p.0 - 72, f.p.1)));
        std::thread::sleep(Duration::from_millis(8));
    }
    loslassen(&mut d, &f, "aus dem Schwung");
    wie_frisch(&mut d, &f, "aus dem Schwung");
    knoepfe(&mut d, &Fall { name: "pdfbetrachter", ..f });
    d.beenden(pid);
}
