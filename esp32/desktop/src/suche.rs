//! Z54: Suche im Startmenü und zuletzt benutzte Programme.
//!
//! „Suchen“ im Startmenü öffnet oben am Bildschirm ein Suchfeld (die
//! Bildschirmtastatur liegt darunter und verdeckt solange die Taskleiste).
//! Ohne Eingabe stehen dort die zuletzt gestarteten Programme, mit Eingabe
//! die passenden – nach Namen in beiden Sprachen, Anfang vor Wortanfang vor
//! Teil des Namens – und die passenden Seiten der Einstellungen (Z81). Eine
//! Rechnung („12*3,5“) zeigt ihr Ergebnis; antippen kopiert es. Z143: ab
//! zwei Buchstaben auch Notizen (samt Text), Termine und Dateien
//! ([`crate::fundus`]; nicht im Stil „KolibriOS“).

use kern::ordnen::Ordnen;
use crate::fundus::{Ding, Fundus};
use crate::shell::{Anwendung, anwendungen};
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::sys;
use kolibri::boxlib::{ED_HOCH, EditBox, edit_box_draw, edit_box_key, edit_box_mouse};

/// Höhe des Suchfensters: füllt den Platz über der Bildschirmtastatur (sie
/// sitzt solange ganz unten: 360 − 234).
pub fn feld_hoehe() -> i32 {
    kern::fenster::hoehe() - crate::tastatur::HOEHE
}
const K_ZU: u32 = 2;
/// Treffer: 100 + Index.
pub const TREFFER: u32 = 100;
pub const MAX: usize = 6;

/// Lage des Treffers `i` im Fenster.
pub fn treffer_lage(i: usize, breite: i32) -> Lage {
    if kern::thema::oldschool() {
        return crate::alt::treffer_lage(i, breite);
    }
    let w = (breite - 16) / MAX as i32;
    (8 + i as i32 * w, 50, w, feld_hoehe() - 54)
}

/// Was die Suche findet.
#[derive(Clone, Debug)]
pub enum Fund {
    Programm(Anwendung),
    /// Index in `einstellungen::SEITEN`
    Seite(usize),
    /// Ergebnis einer Rechnung
    Zahl(String),
    /// Notiz, Termin oder Datei
    Ding(Ding),
}

impl Fund {
    fn schluessel(&self) -> String {
        match self {
            Fund::Programm(a) => a.programm.into(),
            Fund::Seite(i) => format!(":{}", crate::einstellungen::SEITEN[*i].1),
            Fund::Zahl(z) => format!("={z}"),
            Fund::Ding(d) => format!("#{}", d.name),
        }
    }
    /// (`q`: was gesucht war)
    fn starten(&self, q: &str) {
        match self {
            Fund::Programm(a) => {
                if a.programm == "uhr" {
                    crate::uhr::gesucht(q);
                }
                crate::shell::starten(a.programm)
            }
            Fund::Seite(i) => {
                let _ = crate::einstellungen::oeffnen(crate::einstellungen::SEITEN[*i].1);
            }
            Fund::Zahl(z) => {
                sys::ablage_text_setzen(z);
                crate::notify::erledigt(&format!("{} {z}", t("Copied:", "Kopiert:")), "");
            }
            Fund::Ding(d) => d.oeffnen(),
        }
    }
}

/// Was im Startmenü unter „System“ steht.
const BEFEHLE: [Anwendung; 5] = [
    Anwendung { programm: "taskmanager", titel: "Task manager", titel_de: "Task-Manager", symbol: 57, auf_desktop: false },
    Anwendung { programm: "@screenshot", titel: "Screenshot", titel_de: "Bildschirmfoto", symbol: 70, auf_desktop: false },
    Anwendung { programm: "@sperren", titel: "Lock", titel_de: "Sperren", symbol: 132, auf_desktop: false },
    Anwendung { programm: "@ruhe", titel: "Sleep", titel_de: "Ruhezustand", symbol: 76, auf_desktop: false },
    Anwendung { programm: "@neustart", titel: "Restart", titel_de: "Neustart", symbol: 12, auf_desktop: false },
];

/// Wonach man sonst noch sucht (Wortanfang, ab drei Buchstaben), je Seite der
/// Einstellungen.
const WORTE: [(&str, &str); 10] = [
    ("wifi", "wifi internet network netzwerk router passwort password"),
    ("style", "stil style farbe color akzent accent animationen wallpaper background hintergrund widgets icons symbole theme design dark dunkel light"),
    ("display", "brightness helligkeit screen bildschirm drehen rotate"),
    ("sound", "volume lautstärke lautstaerke klingelton ringtone stumm mute mitteilungen notifications"),
    ("power", "pin screensaver bildschirmschoner always-on"),
    ("battery", "batterie"),
    ("touch", "keyboard tastatur touchpad"),
    ("storage", "backup sicherung sd-karte sd-card"),
    ("system", "version reset factory zurücksetzen werkszustand"),
    ("time", "zeitzone timezone uhrzeit clock"),
];

/// Wie man ein Programm sonst noch nennt (Wortanfang, ab drei Buchstaben).
const NAMEN: [(&str, &str); 19] = [
    ("@ruhe", "ausschalten herunterfahren shutdown"),
    ("info", "anleitung manual hilfe help about"),
    ("uhr", "wecker alarm timer stoppuhr stopwatch countdown weltzeit"),
    ("bildbetrachter", "fotos photos galerie gallery album kamera"),
    ("rechner", "taschenrechner prozent"),
    ("umrechner", "einheiten währung currency waehrung"),
    ("browser", "internet webseite website surfen"),
    ("dateimanager", "ordner folders papierkorb trash recycle explorer"),
    ("kalender", "termine erinnerung appointments events reminder"),
    ("notizen", "memo zettel text"),
    ("malen", "zeichnen zeichnung drawing sketch"),
    ("wetter", "regen temperatur vorhersage forecast rain"),
    ("musik", "lieder songs mp3 player audio"),
    ("radio", "sender stations"),
    ("rss", "nachrichten news zeitung"),
    ("solitaer", "karten cards patience klondike"),
    ("paare", "memory"),
    ("vier", "connect"),
    ("taskmanager", "prozesse processes auslastung"),
];

fn klein(s: &str) -> String {
    s.to_lowercase()
}

/// Meint `q` den Eintrag `was` einer der Wortlisten?
fn gemeint(worte: &[(&str, &str)], was: &str, q: &str) -> bool {
    q.chars().count() >= 3 && worte.iter().any(|w| w.0 == was && w.1.split(' ').any(|w| w.starts_with(q)))
}

/// Rang eines Namens für die Suche (`None` = passt nicht): 0 Anfang,
/// 1 Wortanfang, 2 irgendwo.
pub(crate) fn rang(name: &str, q: &str) -> Option<u8> {
    let n = klein(name);
    if n.starts_with(q) {
        Some(0)
    } else if n.split([' ', '-', '_']).any(|w| w.starts_with(q)) {
        Some(1)
    } else if n.contains(q) || n.replace('-', "").contains(q) {
        // (den Bindestrich in „Wi-Fi“ tippt kaum jemand)
        Some(2)
    } else {
        None
    }
}

/// Passende Programme zu `eingabe` (leer: die zuletzt benutzten, aufgefüllt
/// mit den Programmen vom Desktop), höchstens [`MAX`].
pub fn treffer(eingabe: &str, alle: &[Anwendung], zuletzt: &[String]) -> Vec<Anwendung> {
    let q = klein(eingabe.trim());
    if q.is_empty() {
        let mut v: Vec<Anwendung> = zuletzt.iter().filter_map(|p| alle.iter().find(|a| a.programm == p).cloned()).collect();
        for a in alle.iter().filter(|a| a.auf_desktop) {
            if v.len() >= MAX {
                break;
            }
            if !v.iter().any(|b| b.programm == a.programm) {
                v.push(*a);
            }
        }
        v.truncate(MAX);
        return v;
    }
    let befehle = BEFEHLE.iter().filter(|_| q.chars().count() >= 2);
    let mut v: Vec<(u8, Anwendung)> = alle
        .iter()
        .chain(befehle)
        .filter_map(|a| {
            let r = [rang(a.name(), &q), rang(a.titel, &q), rang(a.titel_de, &q), rang(a.programm, &q).map(|r| r + 3), gemeint(&NAMEN, a.programm, &q).then_some(1)].into_iter().flatten().min()?;
            Some((r, *a))
        })
        .collect();
    v.ordnen_nach(|a, b| a.0.cmp(&b.0).then_with(|| klein(a.1.name()).cmp(&klein(b.1.name()))));
    v.into_iter().take(MAX).map(|(_, a)| a).collect()
}

/// Programme, Seiten der Einstellungen (ab zwei Buchstaben), Rechnung und was
/// sonst passt; für zwei davon bleibt immer Platz.
fn funde(eingabe: &str, alle: &[Anwendung], zuletzt: &[String], dinge: &[Ding]) -> Vec<Fund> {
    let mut v: Vec<Fund> = rechnen(eingabe).map(|z| Fund::Zahl(crate::rechner::formatieren(z))).into_iter().collect();
    v.extend(treffer(eingabe, alle, zuletzt).into_iter().map(Fund::Programm));
    let q = klein(eingabe.trim());
    if q.chars().count() >= 2 {
        for (i, s) in crate::einstellungen::SEITEN.iter().enumerate().skip(1) {
            if [rang(s.2, &q), rang(s.3, &q)].into_iter().flatten().any(|r| r < 2) || gemeint(&WORTE, s.1, &q) {
                v.push(Fund::Seite(i));
            }
        }
        let d = crate::fundus::suchen(&q, dinge, MAX);
        v.truncate(MAX - d.len().min(2));
        v.extend(d.into_iter().cloned().map(Fund::Ding));
    }
    v.truncate(MAX);
    v
}

/// Rechnung auswerten: Zahlen mit Komma oder Punkt, + − * / ( ), auch × ÷.
/// None, wenn es keine Rechnung ist (eine Zahl allein zählt nicht).
pub fn rechnen(s: &str) -> Option<f64> {
    struct Leser {
        z: Vec<char>,
        i: usize,
        rechenarten: u32,
        tiefe: u32,
    }
    impl Leser {
        fn naechstes(&self) -> Option<char> {
            self.z.get(self.i).copied()
        }
        fn summe(&mut self) -> Option<f64> {
            let mut a = self.produkt()?;
            while let Some(c @ ('+' | '-')) = self.naechstes() {
                self.i += 1;
                self.rechenarten += 1;
                let b = self.produkt()?;
                a = if c == '+' { a + b } else { a - b };
            }
            Some(a)
        }
        fn produkt(&mut self) -> Option<f64> {
            let mut a = self.wert()?;
            while let Some(c @ ('*' | '/')) = self.naechstes() {
                self.i += 1;
                self.rechenarten += 1;
                let b = self.wert()?;
                a = if c == '*' { a * b } else { a / b };
            }
            Some(a)
        }
        fn wert(&mut self) -> Option<f64> {
            match self.naechstes()? {
                '-' => {
                    self.i += 1;
                    self.wert().map(|v| -v)
                }
                '(' => {
                    // tief verschachtelte Klammern: nicht rechnen (Stapel)
                    self.tiefe += 1;
                    if self.tiefe > 20 {
                        return None;
                    }
                    self.i += 1;
                    let v = self.summe()?;
                    (self.naechstes()? == ')').then(|| self.i += 1)?;
                    self.tiefe -= 1;
                    Some(v)
                }
                _ => {
                    let a = self.i;
                    while self.naechstes().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                        self.i += 1;
                    }
                    kern::zahl::lesen(&self.z[a..self.i].iter().collect::<String>())
                }
            }
        }
    }
    let z: Vec<char> = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            ',' => '.',
            '×' | 'x' => '*',
            '÷' | ':' => '/',
            '−' => '-',
            c => c,
        })
        .collect();
    // viele Vorzeichen hintereinander: keine Rechnung (und kein tiefer Stapel)
    if z.windows(3).any(|w| w == ['-', '-', '-']) {
        return None;
    }
    let mut l = Leser { z, i: 0, rechenarten: 0, tiefe: 0 };
    let v = l.summe()?;
    (l.i == l.z.len() && l.rechenarten > 0 && v.is_finite()).then_some(v)
}

/// Letzte Treffer (Tests, Board-Log).
static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Treffer der letzten Anzeige („rechner,uhr“; Einstellungen „:wifi“,
/// Rechnung „=42“) – Tests.
pub fn angezeigt() -> String {
    ZULETZT.holen()
}

/// Reihe der Treffer zeichnen.
fn liste_zeichnen(liste: &[Fund], bw: i32) {
    if kern::thema::oldschool() {
        return alte_liste(liste, bw);
    }
    let f = ui::farben();
    ui::grund((0, 48, bw, feld_hoehe() - 48));
    if liste.is_empty() {
        ui::mitte(0, 84, bw, Schrift::Text, t("Nothing found", "Nichts gefunden"), f.text2);
    }
    let k = kern::glas::desktop();
    for (i, a) in liste.iter().enumerate() {
        let l = treffer_lage(i, bw);
        let (x, y, w, _) = l;
        let cx = x + w / 2;
        match a {
            Fund::Programm(a) => {
                let s = crate::symbole::holen(a.symbol, 40);
                sys::malen(|z| {
                    crate::symbole::zeichnen(z, &s, cx, y + 24, 40, k.as_deref(), (0, 0), true);
                    ui::z_mitte(z, x + 3, y + 57, w - 6, Schrift::Klein, a.name(), f.text);
                });
            }
            Fund::Seite(i) => {
                let s = &crate::einstellungen::SEITEN[*i];
                sys::malen(|z| {
                    ui::z_schleier(z, (cx - 20, y + 4, 40, 40), 12, f.fuellung);
                    ui::z_zeichen(z, cx, y + 24, 24, s.4, kern::thema::akzent_text());
                    ui::z_mitte(z, x + 3, y + 57, w - 6, Schrift::Klein, t(s.2, s.3), f.text);
                });
            }
            Fund::Zahl(s) => {
                sys::malen(|z| {
                    ui::z_schleier(z, (x + 4, y + 4, w - 8, 40), 12, (kern::thema::akzent(), if f.dunkel { 90 } else { 40 }));
                    let stil = if kern::glatt::breite(Schrift::Titel, s) <= w - 16 { Schrift::Titel } else { Schrift::KleinFett };
                    ui::z_mitte(z, x + 6, y + 24, w - 12, stil, s, f.text);
                    ui::z_mitte(z, x + 3, y + 57, w - 6, Schrift::Klein, t("Copy", "Kopieren"), f.text2);
                });
            }
            Fund::Ding(d) => {
                // auf hellem Grund wie die Seiten der Einstellungen: kein Programm
                let was = match d.programm() {
                    "notizen" => Zeichen::Stift,
                    "musik" => Zeichen::Note,
                    "bildbetrachter" => Zeichen::Bild,
                    _ => Zeichen::Datei,
                };
                sys::malen(|z| {
                    ui::z_schleier(z, (cx - 20, y + 4, 40, 40), 12, f.fuellung);
                    if let Ok(tag) = d.pfad.parse::<i64>() {
                        // Termin: der Tag, wie auf einem Kalenderblatt
                        let (_, monat, tag) = kern::zeit::datum_aus_tagen(tag);
                        let (en, de) = crate::kalender::MONATE[monat as usize - 1];
                        let kurz: String = t(en, de).chars().take(3).collect();
                        ui::z_mitte(z, cx - 20, y + 14, 40, Schrift::Klein, &kurz, kern::thema::akzent_text());
                        ui::z_mitte(z, cx - 20, y + 31, 40, Schrift::TextFett, &tag.to_string(), f.text);
                    } else {
                        ui::z_zeichen(z, cx, y + 24, 24, was, kern::thema::akzent_text());
                    }
                    ui::z_mitte(z, x + 3, y + 57, w - 6, Schrift::Klein, &d.name, f.text);
                });
            }
        }
        ui::ziel(TREFFER + i as u32, (x + 1, y, w - 2, feld_hoehe() - y - 2));
    }
    ZULETZT.setzen(&liste.iter().map(Fund::schluessel).collect::<Vec<_>>().join(","));
}

/// Reihe der Treffer im Stil „KolibriOS“: Knöpfe mit Symbol und Name.
fn alte_liste(liste: &[Fund], bw: i32) {
    let grund = |z: &mut kern::grafik::Zeichner<'_>| ui::alt_rechteck(z, (0, 39, bw, crate::alt::suche_h() - 40), 0xF4F4F4);
    sys::malen(grund);
    if liste.is_empty() {
        ui::text(12, 58, bw - 24, Schrift::Text, t("Nothing found", "Nichts gefunden"), kern::thema::alt(0x606060));
    }
    for (i, a) in liste.iter().enumerate() {
        let l = treffer_lage(i, bw);
        match a {
            Fund::Programm(a) => crate::alt::treffer_zeichnen(l, a.symbol, a.name()),
            Fund::Seite(i) => {
                let s = &crate::einstellungen::SEITEN[*i];
                crate::alt::treffer_zeichnen(l, crate::alt::seiten::symbol_von(s.0), t(s.2, s.3));
            }
            Fund::Zahl(s) => crate::alt::treffer_zeichnen(l, 4, s),
            // (hier sucht der Stil „KolibriOS“ nicht)
            Fund::Ding(d) => crate::alt::treffer_zeichnen(l, 9, &d.name),
        }
        ui::ziel(TREFFER + i as u32, l);
    }
    ZULETZT.setzen(&liste.iter().map(Fund::schluessel).collect::<Vec<_>>().join(","));
}

/// Fenster der Suche und Eingabefeld für den jetzigen Stil; liefert die Höhe.
fn einrichten(feld: &mut EditBox, bw: i32) -> i32 {
    let f = ui::farben();
    let alt = kern::thema::oldschool();
    let rand = if alt { (0x3A7AC0, 0x8A8A8A) } else { (f.flaeche, f.flaeche) };
    // (neu: zwischen den runden Enden der Pille)
    (feld.left, feld.top, feld.width) = if alt { (8, 8, (bw - 140) as u32) } else { (36, 5, (bw - 172) as u32) };
    // hohes Feld mit der glatten Schrift
    feld.flags = feld.flags & !ED_HOCH | if alt { 0 } else { ED_HOCH };
    (feld.color, feld.text_color) = (f.flaeche, 0x3000_0000 | f.text);
    feld.shift_color = kern::thema::misch(f.flaeche, kern::thema::akzent(), 90);
    (feld.focus_border_color, feld.blur_border_color) = rand;
    if alt { crate::alt::suche_h() } else { feld_hoehe() }
}

/// Im leeren Feld: was sich finden lässt.
fn platzhalter(feld: &EditBox) {
    if feld.size == 0 && !kern::thema::oldschool() {
        let text = t("Programs, notes, appointments, files", "Programme, Notizen, Termine, Dateien");
        ui::text(feld.left as i32 + 17, feld.top as i32 + 20, feld.width as i32 - 30, Schrift::Text, text, ui::farben().text2);
    }
}

/// Programm „@suche“.
pub fn programm() {
    let (bw, _) = crate::shell::bildschirm();
    let alle = anwendungen();
    let f = ui::farben();
    let mut puffer = vec![0u8; 64];
    let mut feld = EditBox {
        width: (bw - 160) as u32,
        left: 38,
        top: 14,
        color: f.flaeche,
        shift_color: kern::thema::misch(f.flaeche, kern::thema::akzent(), 90),
        focus_border_color: f.flaeche,
        blur_border_color: f.flaeche,
        text_color: 0x3000_0000 | f.text,
        max: 40,
        text: puffer.as_mut_ptr(),
        mouse_variable: core::ptr::null_mut(),
        flags: 2,
        size: 0,
        pos: 0,
        offset: 0,
        cl_curs_x: 0,
        cl_curs_y: 0,
        shift: 0,
        shift_old: 0,
        height: 0,
        char_width: 0,
    };
    sys::maske(0x27);
    sys::startet_programme();
    // eigene Farben für das Eingabefeld (schon passend zum Design)
    sys::hell_bleiben();
    let mut liste: Vec<Fund> = Vec::new();
    let eingabe = |feld: &EditBox, puffer: &[u8]| String::from_utf8_lossy(&puffer[..feld.size as usize]).into_owned();
    let mut zuletzt_gezeichnet: Option<String> = None;
    let mut hoehe = einrichten(&mut feld, bw);
    let mut fundus = (!kern::thema::oldschool()).then(Fundus::laden);
    let (eigen, mut war_vorn) = (kern::eigene_tid(), false);
    loop {
        // Wie das Startmenü: Kommt etwas anderes nach vorn oder tippt jemand
        // daneben (ohne Tastatur liegt dort der Desktop), geht sie zu
        if !kern::thema::oldschool() {
            let vorn = eigen.is_some_and(|t| sys::system(21, t) == sys::system(7, 0));
            let daneben = sys::maus(3) & 3 << 8 != 0 && (sys::maus(0) & 0xFFFF) as i32 >= hoehe;
            if war_vorn && (daneben || !vorn && sys::fenster_liste().iter().any(|f| f.aktiv)) {
                sys::textfeld_fokus(false);
                return;
            }
            war_vorn |= vorn;
        }
        let jetzt = eingabe(&feld, &puffer);
        // (nicht unter dem Finger: Der Tipp träfe einen anderen Treffer)
        let mehr = sys::maus(2) == 0 && fundus.as_mut().is_some_and(Fundus::abholen);
        let dinge = fundus.as_ref().filter(|_| !kern::thema::oldschool()).map_or(&[][..], |f| &f.dinge);
        if mehr || zuletzt_gezeichnet.as_deref() != Some(jetzt.as_str()) {
            liste = funde(&jetzt, &alle, &crate::konfig::zuletzt_benutzt(), dinge);
            if kern::thema::oldschool() {
                liste.truncate(crate::alt::SUCHE_MAX);
            }
            if zuletzt_gezeichnet.is_some() {
                sys::neuzeichnen(3);
                for i in 0..MAX as u32 {
                    sys::knopf(0, 0, (TREFFER + i) | 0x8000_0000, 0);
                }
                liste_zeichnen(&liste, bw);
                platzhalter(&feld);
                sys::neuzeichnen(2);
                // Review Z54: gezeichnet merken (sonst bei jedem Ereignis neu)
                zuletzt_gezeichnet = Some(jetzt.clone());
            }
        }
        // (hin und wieder nachsehen, auch ob der Fundus fertig gelesen ist)
        match sys::warte_ereignis_max(10) {
            1 => {
                let f = ui::farben();
                let h = einrichten(&mut feld, bw);
                if h != hoehe {
                    // Stil gewechselt: andere Höhe und Zahl der Treffer
                    hoehe = h;
                    sys::fenster_bewegen(0, 0, bw - 1, h - 1);
                    liste = funde(&jetzt, &alle, &crate::konfig::zuletzt_benutzt(), dinge);
                    liste.truncate(if kern::thema::oldschool() { crate::alt::SUCHE_MAX } else { MAX });
                }
                sys::neuzeichnen(1);
                sys::fenster(bw as u32 - 1, (hoehe - 1) as u32, 0x01_000000 | f.grund, 0, Some(t("Search", "Suchen")));
                if kern::thema::oldschool() {
                    crate::alt::suche_grund(K_ZU, bw);
                } else {
                    ui::grund((0, 0, bw, feld_hoehe()));
                    sys::malen(|z| {
                        // Pille und Lupe wie im Startmenü
                        // (mit Rand: im Dunkeln und in „Schlicht“ ist das Feld
                        // fast so hell wie der Grund)
                        ui::z_schleier(z, (7, 4, bw - 122, 42), 21, f.fuellung);
                        ui::z_schleier(z, (8, 5, bw - 124, 40), 20, (f.flaeche, 256));
                        ui::z_zeichen(z, 30, 25, 20, Zeichen::Suche, f.text2);
                    });
                    ui::knopf(K_ZU, (bw - 108, 5, 100, 40), Art::Normal, t("Close", "Schliessen"));
                }
                edit_box_draw(&mut feld);
                platzhalter(&feld);
                if zuletzt_gezeichnet.is_none() && !kern::thema::oldschool() {
                    // Beim Öffnen gleich zeigen: Die Glassymbole der Treffer
                    // brauchen am Waveshare noch 150 ms
                    sys::neuzeichnen(2);
                    sys::neuzeichnen(3);
                }
                liste_zeichnen(&liste, bw);
                sys::neuzeichnen(2);
                zuletzt_gezeichnet = Some(jetzt);
            }
            2 => {
                let k = sys::taste();
                if k & 0xFF != 3 && (k >> 8 & 0xFF) == 13 {
                    // Eingabe: ersten Treffer starten
                    if let Some(a) = liste.first() {
                        sys::textfeld_fokus(false);
                        sys::debug_text(&format!("Suche: {} startet (Eingabe)", a.schluessel()));
                        a.starten(&jetzt);
                        return;
                    }
                } else if k & 0xFF != 3 && (k >> 8 & 0xFF) == 27 {
                    sys::textfeld_fokus(false);
                    return;
                } else {
                    edit_box_key(&mut feld, k);
                }
            }
            3 => match sys::knopf_id() >> 8 {
                K_ZU | 1 => {
                    sys::textfeld_fokus(false);
                    return;
                }
                id if (TREFFER..TREFFER + MAX as u32).contains(&id) => {
                    if let Some(a) = liste.get((id - TREFFER) as usize) {
                        sys::textfeld_fokus(false);
                        sys::debug_text(&format!("Suche: {} startet", a.schluessel()));
                        a.starten(&jetzt);
                        return;
                    }
                }
                _ => {}
            },
            6 => edit_box_mouse(&mut feld),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(programm: &'static str, titel: &'static str, titel_de: &'static str, auf_desktop: bool) -> Anwendung {
        Anwendung { programm, titel, titel_de, symbol: 0, auf_desktop }
    }

    #[test]
    fn suche_nach_rang_und_sprachen() {
        let alle = [
            a("rechner", "Calculator", "Rechner", true),
            a("kalender", "Calendar", "Kalender", true),
            a("zahlenschieber", "Number Slide", "Zahlenschieber", false),
            a("uhr", "Clock", "Uhr", true),
            a("umrechner", "Unit converter", "Umrechner", false),
            a("dateiserver", "Wi-Fi files", "WLAN-Dateien", false),
        ];
        let p = |v: Vec<Anwendung>| v.iter().map(|a| a.programm).collect::<Vec<_>>();
        // Anfang vor Teil: „ca“ → Calculator, Calendar (Anfang)
        assert_eq!(p(treffer("ca", &alle, &[])), ["rechner", "kalender"]);
        // deutscher Name findet auch in Englisch
        assert_eq!(p(treffer("rech", &alle, &[])), ["rechner", "umrechner"]);
        // Wortanfang: „slide“
        assert_eq!(p(treffer("SLIDE", &alle, &[])), ["zahlenschieber"]);
        assert!(treffer("xyz", &alle, &[]).is_empty());
        // leer: zuletzt benutzte zuerst, dann Desktop-Programme
        let z = ["umrechner".to_string(), "uhr".to_string()];
        assert_eq!(p(treffer(" ", &alle, &z)), ["umrechner", "uhr", "rechner", "kalender"]);
        // Seiten der Einstellungen in beiden Sprachen, Rechnung zuerst
        let s = |q: &str| funde(q, &alle, &[], &[]).iter().map(Fund::schluessel).collect::<Vec<_>>();
        assert_eq!(s("speicher"), [":storage"]);
        assert_eq!(s("disp"), [":display"]);
        assert_eq!(s("2*21"), ["=42"]);
        // … und was darin steht
        assert_eq!([s("hellig"), s("hintergr"), s("pin"), s("lautst")], [[":display"], [":style"], [":power"], [":sound"]]);
        // … und wie ein Programm sonst noch heisst (ab drei Buchstaben)
        assert_eq!([s("wecker"), s("stopp"), s("taschenr"), s("termi")], [["uhr"], ["uhr"], ["rechner"], ["kalender"]]);
        assert!(s("we").is_empty());
        // Der Stil heisst „Personalisieren“, ganz aus geht das Gerät nicht
        assert_eq!([s("stil"), s("farbe"), s("batterie"), s("drehen"), s("ausschalten")], [[":style"], [":style"], [":battery"], [":display"], ["@ruhe"]]);
        // „Wi-Fi“ ohne Bindestrich
        assert_eq!([s("wifi"), s("wlan")], [["dateiserver", ":wifi"]; 2]);
        assert_eq!([s("task"), s("prozess")], [["taskmanager"]; 2]);
        assert_eq!([s("neust"), s("sperr")], [vec!["@neustart"], vec!["@sperren", ":power"]]);
    }

    #[test]
    fn rechnungen() {
        for (s, w) in [("12*3,5", 42.0), ("2 + 3 × 4", 14.0), ("(2+3)*4", 20.0), ("-3+5", 2.0), ("10/4", 2.5), ("7−-2", 9.0), ("1.5+1,5", 3.0)] {
            assert_eq!(rechnen(s), Some(w), "{s}");
        }
        // keine Rechnung: Zahl allein, Text, halb getippt, durch null, unsinnig tief
        let tief = format!("{}1+1{}", "(".repeat(60), ")".repeat(60));
        for s in ["42", "uhr", "12*", "(1+2", "1/0", "", "1..2+1", "---1+1", "x", &tief] {
            assert_eq!(rechnen(s), None, "{s}");
        }
    }
}
