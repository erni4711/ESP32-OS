//! H6: Seiten und Bilder schieben ([`kern::schau`]) – gemeinsamer Teil der
//! Tests in den feinen Massstäben. Gewischt wird über die Gesten, ausgegeben in
//! Kacheln auf drei Bildspeicher. Jedes Bild muss Punkt für Punkt die Seite
//! zeigen, die ihr Programm an dieser Lage zeichnen würde.
#![allow(dead_code)]

use crate::rollen_gemeinsam::{Geraet, abstand, ausfaelle_merken, ausschnitt, darf_im_fenster, foto, sys_neu};
use desktop::pdf::{self, Stueck};
use desktop::pdfbetrachter;
use kern::mass::Mass;
use kern::schau;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// Eine fertige Seite: Breite, Höhe, Punkte.
struct Seite {
    b: i32,
    h: i32,
    px: Vec<u16>,
}

impl Seite {
    fn rechnen(pdf: &pdf::Pdf, nr: usize, breite: f64, zoom: f64) -> Seite {
        let (pw, _) = pdf::seite_masse(pdf, nr, 1.0).unwrap();
        let skala = breite / pw * zoom;
        let (b, h) = pdf::seite_masse(pdf, nr, skala).unwrap();
        let (b, h) = (b.round() as usize, h.round() as usize);
        let (l, ..) = pdf::stueck_zeichnen(pdf, nr, skala, Stueck { x: 0, y: 0, w: b, h }, &pdf::systemschrift).unwrap();
        Seite { b: b as i32, h: h as i32, px: l.px565 }
    }
}

struct Lauf<'a> {
    d: &'a mut Geraet,
    was: String,
    /// verglichene Bilder, davon aus dem Speicher des Programms
    bilder: (usize, usize),
    lagen: std::collections::HashSet<(i32, i32)>,
}

impl Lauf<'_> {
    /// Ein Bild weiter und mit der Seite vergleichen.
    fn bild(&mut self, f: Option<(i32, i32)>, seite: &Seite) {
        self.d.bild(f);
        for versuch in 0..300 {
            let vorher = schau::stand();
            let neu = self.d.a.schritt();
            if neu || vorher != schau::stand() {
                continue;
            }
            let Some(s) = vorher else { return };
            let Some((x, y)) = self.falsch(&s, seite) else {
                self.bilder.0 += 1;
                self.bilder.1 += usize::from(s.zeigt);
                self.lagen.insert(s.versatz);
                return;
            };
            if s.zeigt && !self.d.a.wartet() || versuch == 299 {
                foto(self.d.a.bild(), &format!("schau_ist_{}_{}", self.d.m.viertel(), std::process::id()));
                panic!("{}: falscher Punkt ({x}, {y}) in der Sicht, {s:?}", self.was);
            }
            // (gerade zeichnet das Programm ins Fenster)
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn falsch(&self, s: &schau::Stand, seite: &Seite) -> Option<(i32, i32)> {
        let (p, gw) = (self.d.a.bild(), self.d.a.bild().gw() as i32);
        let (sb, sh) = (s.sicht.x1 - s.sicht.x0, s.sicht.y1 - s.sicht.y0);
        let rand = ((sh - seite.h) as f64 / 2.0).round().max(0.0) as i32;
        // (die runden Ecken des Fensters gehören nicht dazu)
        let ecke = self.d.m.kante(20);
        for y in 0..sh {
            let am_rand = if y > sh - ecke { ecke } else { 0 };
            let (x0, x1) = ((-s.versatz.0).max(am_rand), (seite.b - s.versatz.0).min(sb - am_rand));
            let q = y + s.versatz.1 - rand;
            if !(0..seite.h).contains(&q) || x0 >= x1 {
                continue;
            }
            let ist = &p.px[((y + s.sicht.y0) * gw + s.sicht.x0 + x0) as usize..][..(x1 - x0) as usize];
            let soll = &seite.px[(q * seite.b + s.versatz.0 + x0) as usize..][..(x1 - x0) as usize];
            // (ein Stück für sich gerechnet rundet hier und da um eine Stufe
            // anders als die ganze Seite)
            if ist != soll
                && let Some(x) = (0..ist.len()).find(|&i| abstand(ist[i], soll[i]) > 1)
            {
                return Some((x0 + x as i32, y));
            }
        }
        None
    }

    fn wischen(&mut self, von: (i32, i32), weg: (i32, i32), n: i32, seite: &Seite) {
        for i in 0..=n {
            self.bild(Some((von.0 + weg.0 * i / n, von.1 + weg.1 * i / n)), seite);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Bis alles ruht; dann muss das Fenster dasselbe zeigen wie frisch
    /// gezeichnet.
    fn ruhe(&mut self, seite: &Seite) {
        let t = Instant::now();
        while schau::stand().is_some() {
            assert!(t.elapsed() < Duration::from_secs(20), "{}: kommt nicht zur Ruhe: {:?}", self.was, schau::stand());
            self.bild(None, seite);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.d.ruhe(100);
        let c = self.d.fenster();
        let ist = ausschnitt(self.d.a.bild(), c);
        sys_neu();
        self.d.ruhe(200);
        let soll = ausschnitt(self.d.a.bild(), c);
        let b = (c.x1 - c.x0) as usize;
        let anders: Vec<_> = (0..ist.len()).filter(|&i| ist[i] != soll[i]).filter(|&i| {
            let darf = darf_im_fenster(self.d.m, i, b, ist.len());
            darf == 0 || abstand(ist[i], soll[i]) > darf
        }).collect();
        if let (Some(&erster), Some(&letzter)) = (anders.first(), anders.last()) {
            let ort = |i: usize| (i % b, i / b, format!("{:04x} statt {:04x}", ist[i], soll[i]));
            if std::env::var_os("ROLL_ZEIG").is_some() {
                anders.iter().for_each(|&i| println!("{:?}", ort(i)));
            }
            panic!("{}: nach der Ruhe {} Punkte anders, {:?} bis {:?}", self.was, anders.len(), ort(erster), ort(letzter));
        }
    }

    /// Mit `ROLL_ZEIG`: das Bild zum Ansehen ablegen.
    fn zeigen(&self, name: &str) {
        if std::env::var_os("ROLL_ZEIG").is_some() {
            foto(self.d.a.bild(), &format!("schau_{name}_{}_{}", self.d.m.viertel(), kern::thema::STIL.load(Relaxed)));
        }
    }

    /// Warten, bis der Betrachter das zeigt.
    fn seite_ist(&mut self, was: &str) {
        let t = Instant::now();
        while !pdfbetrachter::stand().starts_with(was) {
            assert!(t.elapsed() < Duration::from_secs(20), "{}: zeigt {} statt {was}", self.was, pdfbetrachter::stand());
            self.d.bild(None);
            std::thread::sleep(Duration::from_millis(4));
        }
        self.d.ruhe(200);
    }
}

pub fn pdf(m: Mass) {
    ausfaelle_merken();
    let ordner = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdf");
    let mut d = Geraet::neu("schau_pdf", m, |_| {});
    kern::datei::einhaengen("/sd0/1", &ordner);
    let datei = pdf::Pdf::oeffnen(std::fs::read(ordner.join("bericht.pdf")).unwrap()).unwrap();
    let breite = f64::from(m.kante(640 - 10 - desktop::bildbetrachter::SPALTE));
    let seite = |nr: usize, zoom: f64| Seite::rechnen(&datei, nr, breite, zoom);
    for stil in [0, 1, 2] {
        d.stil(stil);
        let pid = d.starten("pdfbetrachter", "/sd0/1/bericht.pdf");
        let mut l = Lauf { d: &mut d, was: format!("PDF {m:?}, Stil {stil}"), bilder: (0, 0), lagen: Default::default() };
        l.seite_ist("1/3 100%");
        let (erste, mitte) = (seite(0, 1.0), (300, 250));
        // Ziehen und loslassen: Das Programm rechnet dafür keine Seite neu
        let gerechnet = pdfbetrachter::GEZEICHNET.load(Relaxed);
        l.wischen(mitte, (3, -120), 30, &erste);
        l.ruhe(&erste);
        // Schwung, auffangen, zurück bis über den Anfang
        l.wischen(mitte, (0, -80), 6, &erste);
        for _ in 0..10 {
            l.bild(None, &erste);
        }
        l.wischen(mitte, (0, 60), 5, &erste);
        l.ruhe(&erste);
        l.wischen((300, 120), (0, 200), 8, &erste);
        l.zeigen("oben");
        l.ruhe(&erste);
        assert_eq!(pdfbetrachter::GEZEICHNET.load(Relaxed), gerechnet, "{}: neu gerechnet", l.was);
        assert!(l.bilder.1 > 40 && l.lagen.len() > 30, "{}: {:?} Bilder, {} Lagen", l.was, l.bilder, l.lagen.len());
        // Über den Anfang gezogen: Davor kommt nichts, es bleibt Seite 1
        assert!(pdfbetrachter::stand().starts_with("1/3"), "{}: {}", l.was, pdfbetrachter::stand());
        // … und unten geht es zur nächsten
        for _ in 0..30 {
            if !pdfbetrachter::stand().starts_with("1/3") {
                break;
            }
            for i in 0..=6 {
                l.d.bild(Some((300, 300 - 30 * i)));
                std::thread::sleep(Duration::from_millis(2));
            }
            l.d.ruhe(60);
        }
        l.seite_ist("2/3 100%");
        // Vergrössert geht es auf beiden Achsen, bis an den Rand der Seite
        l.d.druecken("pdfbetrachter", pdfbetrachter::K_GROSS);
        l.d.druecken("pdfbetrachter", pdfbetrachter::K_GROSS);
        l.seite_ist("2/3 156%");
        let gross = seite(1, 1.25 * 1.25);
        l.lagen.clear();
        l.wischen(mitte, (-90, -60), 25, &gross);
        l.ruhe(&gross);
        assert!(l.lagen.iter().any(|p| p.0 > 60) && l.lagen.iter().any(|p| p.1 > 60), "{}: {:?}", l.was, l.lagen);
        l.wischen(mitte, (150, -40), 6, &gross);
        l.zeigen("gross");
        l.ruhe(&gross);
        for _ in 0..4 {
            l.wischen(mitte, (-200, -20), 5, &gross);
        }
        l.ruhe(&gross);
        // Verkleinert ist die Seite schmaler als der Bereich: quer blättert
        // es, hoch rollt es
        for _ in 0..3 {
            l.d.druecken("pdfbetrachter", pdfbetrachter::K_KLEIN);
        }
        l.seite_ist("2/3 80%");
        let klein = seite(1, (1.25f64 * 1.25 * 0.8 * 0.8 * 0.8).max(0.5));
        l.wischen(mitte, (0, -50), 12, &klein);
        l.zeigen("klein");
        l.ruhe(&klein);
        // (blättert noch unter dem Finger)
        for i in 0..=10 {
            l.d.bild(Some((400 - 20 * i, 200)));
            std::thread::sleep(Duration::from_millis(2));
        }
        l.seite_ist("3/3 80%");
        println!("{}: {} Bilder verglichen, {} direkt aus der Seite", l.was, l.bilder.0, l.bilder.1);
        // Schliessen mitten im Schwung
        let dritte = seite(2, 0.8);
        l.wischen(mitte, (0, -60), 5, &dritte);
        l.d.bild(None);
        l.d.beenden(pid);
        assert!(schau::stand().is_none());
    }
}
