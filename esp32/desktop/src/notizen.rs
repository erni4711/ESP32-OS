//! A1: Notizen – kleiner Texteditor (Auftrag Abschnitt 5).
//!
//! Links die Notizen des Ordners (`*.txt`), rechts der Text. „Neu“ beginnt
//! eine leere Notiz, „Speichern“ schreibt sie (Name aus der ersten Zeile,
//! vorhandene Dateien werden nicht überschrieben, ausser es ist dieselbe
//! Notiz). Antippen des Textes öffnet die Bildschirmtastatur (Textfeld-Fokus
//! samt Lage der Zeile mit der Schreibmarke, die sie nicht verdeckt). Solange
//! sie offen ist, gilt der Schreibmodus: drei Textzeilen oben, die Liste
//! entfällt, „Neu“/„Speichern“ klein daneben. Tasten: Zeichen (auch
//! Umlaute), Rücktaste, Eingabe, Pfeil links/rechts. Ein Tipp in den Text
//! setzt die Schreibmarke dorthin, Wischen rollt ihn (Z97). Ein langer Druck
//! markiert das Wort und zeigt das Menü (Ausschneiden, Kopieren, Einfügen);
//! an den zwei Griffen lässt sich die Markierung ziehen.
//!
//! Z141: Ausser im Stil „KolibriOS“ zeigt die Liste je Notiz auch den Anfang
//! des Textes, und eigene Notizen speichern sich von selbst (Tastatur zu,
//! andere Notiz, Schliessen, kurze Pause). Dateien anderer Ordner (aus dem
//! Dateimanager, z. B. eine .ini) schreibt weiter nur „Speichern“.
//!
//! Ordner: Argument des Programms (Ordner oder Datei, die geöffnet wird –
//! der Dateimanager öffnet so .txt/.ini/.log/.md/.cfg), sonst `/sd0/1/ESP32-OS/Notizen` (eigener Ordner von ESP32-OS auf
//! der SD-Karte), ohne SD-Karte `/rd/1/Notizen` (interne Partition).

use crate::dateimanager;
use crate::textsatz::Satz;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::ordnen::Ordnen;
use kern::{datei, rollflaeche, sys};
use std::cell::RefCell;
use std::rc::Rc;

// Fenster (Arbeitsbereich-Koordinaten)
pub const FY: i32 = 4;
pub const FH: i32 = 306;

/// Wo was steht (Arbeitsbereich).
struct Mass {
    /// Zeilen der Liste: x, y, Breite; Zeilenhöhe (≥ 7 mm, 1 px = 0,173 mm)
    liste: (i32, i32, i32),
    zeile: i32,
    /// Text: ganz, und im Schreibmodus (die Bildschirmtastatur bedeckt das
    /// Fenster ab y ≈ 73: drei Textzeilen, die Liste entfällt)
    text: Lage,
    tipp: Lage,
    /// Platz um den Text: links und rechts, oben und unten
    rand: (i32, i32),
}

/// Sichtbare Zeilen der Liste.
const LISTE_ZEILEN: usize = 4;

/// Stil „KolibriOS“: wie früher.
const MASS_ALT: Mass = Mass { liste: (6, 50, 150), zeile: 42, text: (164, 50, 424, 172), tipp: (164, 4, 424, 66), rand: (6, 4) };
const MASS_NEU: Mass = Mass { liste: (4, 46, 172), zeile: 50, text: (186, 46, 416, 204), tipp: (4, 3, 550, 68), rand: (14, 8) };

/// Auf dem höheren Schirm reichen Liste und Text weiter hinab.
fn mass() -> Mass {
    if kern::thema::oldschool() {
        return MASS_ALT;
    }
    let mut m = MASS_NEU;
    m.text.3 += mehr();
    m
}

fn mehr() -> i32 {
    crate::hoeher(10)
}

/// Knöpfe des Stils „KolibriOS“ (x, Breite; y 4, Höhe 40), auch im
/// Schreibmodus; Z41: „Löschen“ nur bei einer gespeicherten Notiz.
const NEU: (i32, i32) = (6, 70);
const SPEICHERN: (i32, i32) = (82, 100);
const LOESCHEN: (i32, i32) = (188, 100);
const NEU_TIPP: (i32, i32) = (6, 60);
const SPEICHERN_TIPP: (i32, i32) = (70, 88);
const KNOPF_Y: i32 = 4;
const KNOPF_H: i32 = 40;
/// So lange ohne Taste, bis eine eigene Notiz sich speichert.
const PAUSE: u64 = 4_000_000_000;
/// Grösste Datei, die sich bearbeiten lässt; grössere nur lesen (sonst
/// würde „Speichern“ sie gekürzt zurückschreiben); der Text liegt als
/// `Vec<char>` (4 Byte je Zeichen) im Heap des Programms, Tippen endet
/// ebenfalls bei 64 KB (in UTF-8 gerechnet).
const MAX_DATEI: usize = 64 * 1024;

pub const K_NEU: u32 = 2;
pub const K_SPEICHERN: u32 = 3;
pub const K_TEXT: u32 = 4;
pub const K_LOESCHEN: u32 = 5;
pub const K_EINTRAG: u32 = 100;

/// Eine Notiz der Liste.
struct Notiz {
    ordner: Rc<str>,
    name: String,
    datum: (u8, u8, u16),
    /// Uhrzeit und Grösse: Mit ihnen ändert sich auch der Anfang
    stand: ((u8, u8, u8), u64),
    /// Titel und Anfang des Textes, sobald gelesen
    kurz: Option<(String, String)>,
}

struct Zustand {
    ordner: String,
    notizen: Vec<Notiz>,
    /// Z141: einer der eigenen Ordner für Notizen ([`ORTE`], speichert von
    /// selbst); die Liste zeigt dann beide, `ordner` ist der der geöffneten
    eigen: bool,
    /// Zeit und Grösse der Datei beim letzten Lesen oder Schreiben, und ihr
    /// Inhalt als Prüfsumme
    datei: ([u8; 16], u64),
    /// Speichern ging nicht, und die Meldung war schon zu sehen
    gewarnt: bool,
    /// letzte Taste (`zeit::nanos`)
    getippt: u64,
    /// Name der geöffneten Notiz (None = neu, noch nicht gespeichert)
    name: Option<String>,
    /// Z157: Er stammt aus der ersten Zeile und folgt ihr ([`benannt`])
    folgt: bool,
    text: Vec<char>,
    marke: usize,
    /// Markiert ist der Text zwischen hier und der Schreibmarke
    anker: Option<usize>,
    geaendert: bool,
    /// Meldung und ob es gut ging
    status: Option<(String, bool)>,
    /// Tastatur offen: die Zeile der Schreibmarke steht oben (die Tastatur
    /// liegt direkt darunter und ist höher als der Platz darunter)
    fokus: bool,
    /// so weit ist die Liste gerollt (im Stil „KolibriOS“ ganze Zeilen)
    liste: Bildlauf,
    /// Datei zu gross oder kein UTF-8: nur lesen
    nur_lesen: bool,
    /// Datei hatte Windows-Zeilenenden (CRLF): beim Speichern wieder so
    crlf: bool,
    /// Ungespeichertes verwerfen: erst beim zweiten Antippen desselben Knopfs
    /// (und seit wann er fragt)
    verwerfen: Option<(u32, u32)>,
    /// zuletzt gezeichnet im Schreibmodus? (Ein- und Ausblenden der Tastatur
    /// – „Weg“, Taskleiste – meldet sich nicht beim Programm.)
    modus: std::cell::Cell<bool>,
    gezeichnet: std::cell::Cell<bool>,
    /// Z97: Schrift und Umbruch, und wie weit der Text gerollt ist
    satz: Satz,
    lauf: Bildlauf,
    /// Umbruch und seine Breite, solange nur gerollt wird
    umbruch: RefCell<Option<(i32, Rc<Vec<usize>>)>>,
    /// Tasten kamen ohne Tipp ins Feld (Fernbedienung): Marke zeigen
    tippt: bool,
    /// Weg des Fingers über der Liste, der noch keine Zeile ergab
    listenweg: i32,
    /// seit dem letzten Lesen der Liste kam eine Notiz dazu oder weg?
    frisch: dateimanager::Frisch,
}

impl Zustand {
    /// Ist das die geöffnete Notiz?
    fn ist_offen(&self, n: &Notiz) -> bool {
        self.name.as_ref() == Some(&n.name) && *n.ordner == *self.ordner
    }

    /// Der Knopf `id` fragt „nochmals tippen“.
    fn nachfragen(&mut self, id: u32) {
        self.verwerfen = self.verwerfen.filter(|v| v.0 == id).or_else(|| Some((id, sys::zeitzaehler())));
    }

    /// War das die Antwort darauf (und kein Doppeltipp)?
    fn bestaetigt(&self, id: u32) -> bool {
        self.verwerfen.is_some_and(|v| v.0 == id && !crate::doppeltipp(v.1))
    }
}

/// Schreibmodus: eigener Textfokus und die Tastatur ist zu sehen (nach
/// „Weg“ wieder die volle Ansicht – das Ausblenden zeichnet das Fenster neu).
/// Review Z26: nur mit dem eigenen Textfokus – nimmt ein anderes Programm
/// ihn (Adressleiste im Browser), gilt hier wieder die volle Ansicht.
fn schreibmodus(z: &Zustand) -> bool {
    z.fokus && sys::textfeld_mit_fokus().is_some_and(|t| Some(t) == kern::eigene_tid()) && sys::tastatur_soll().0
}

/// Textbereich je nach Modus, und der Platz um den Text.
fn lage(z: &Zustand) -> (Lage, (i32, i32)) {
    let m = mass();
    if schreibmodus(z) { (m.tipp, (m.rand.0, 4)) } else { (m.text, m.rand) }
}

/// Z141: Speichert diese Notiz sich von selbst?
fn selbst(z: &Zustand) -> bool {
    z.eigen && !kern::thema::oldschool()
}

fn t(en: &'static str, de: &'static str) -> &'static str {
    kern::sprache::t(en, de)
}

fn verbinden(ordner: &str, name: &str) -> String {
    if ordner.ends_with('/') { format!("{ordner}{name}") } else { format!("{ordner}/{name}") }
}

/// Hier liegen eigene Notizen: auf der SD-Karte und im internen Speicher.
const ORTE: [&str; 2] = ["/sd0/1/ESP32-OS/Notizen", "/rd/1/Notizen"];

/// Ordner für neue Notizen: eigener Ordner auf der SD-Karte, sonst intern. Den
/// Ordner ESP32-OS auf der Karte legt auch die Sicherung an: Wer seine Notizen
/// schon intern hat, schreibt dort weiter.
fn standard_ordner() -> String {
    let da = |p| dateimanager::art(p) == Some(true);
    let [karte, intern] = ORTE;
    if da(karte) || da("/sd0/1/ESP32-OS") && !da(intern) { karte } else { intern }.into()
}

/// Erste eigene Notiz (fürs Widget, solange keine offen war).
pub(crate) fn erste() -> Option<String> {
    eigene_lesen().first().map(|n| verbinden(&n.ordner, &n.name))
}

/// Anfang einer Notiz, höchstens `max` Byte (fürs Widget).
pub(crate) fn anfang(pfad: &str, max: usize) -> Option<String> {
    let mut v = vec![0u8; max];
    let (c, n) = datei::lesen(pfad, 0, &mut v);
    v.truncate(n as usize);
    (c == datei::OK || c == datei::EOF).then(|| crate::musikinfo::fremder_text(&v))
}

/// Notizen des Ordners (`*.txt`, nach Namen).
fn notizen_lesen(ordner: &str) -> Vec<Notiz> {
    let o: Rc<str> = ordner.into();
    dateimanager::lesen(ordner)
        .map(|mut v| {
            // Strom weg mitten in [`dateimanager::ersetzen`]: zu Ende bringen
            for i in 0..v.len() {
                if let Some(n) = v[i].name.strip_suffix(".txt~").map(|n| format!("{n}.txt"))
                    && v.iter().all(|e| e.name != n)
                    && datei::umbenennen(&verbinden(ordner, &v[i].name), &n) == datei::OK
                {
                    v[i].name = n;
                }
            }
            v.into_iter().filter(|e| !e.ordner && e.name.to_lowercase().ends_with(".txt")).map(|e| Notiz { ordner: o.clone(), name: e.name, datum: e.datum, stand: (e.zeit, e.groesse), kurz: None }).collect()
        })
        .unwrap_or_default()
}

/// Alle eigenen Notizen, von der Karte und aus dem internen Speicher: Wer erst
/// später eine Karte einsteckt, dem fehlt so keine.
fn eigene_lesen() -> Vec<Notiz> {
    let [mut v, intern] = ORTE.map(notizen_lesen);
    v.extend(intern);
    if kern::thema::oldschool() {
        v.ordnen_je(|n| n.name.to_lowercase());
    } else {
        // woran man zuletzt schrieb, steht oben
        v.ordnen_je(|n| {
            let ((tag, monat, jahr), (s, m, h)) = (n.datum, n.stand.0);
            (core::cmp::Reverse((jahr, monat, tag, h, m, s)), kern::ordnen::namen(&n.name))
        });
    }
    v
}

/// Liste neu lesen; was von den anderen Notizen schon bekannt ist, bleibt.
fn liste_neu(z: &mut Zustand) {
    let neu = if z.eigen { eigene_lesen() } else { notizen_lesen(&z.ordner) };
    z.frisch.gelesen();
    let alt = core::mem::replace(&mut z.notizen, neu);
    for n in &mut z.notizen {
        if z.name.as_ref() != Some(&n.name) || *n.ordner != *z.ordner {
            n.kurz = alt.iter().find(|a| a.name == n.name && a.ordner == n.ordner && (a.datum, a.stand) == (n.datum, n.stand)).and_then(|a| a.kurz.clone());
        }
    }
    let _ = z.liste.schieben(0, z.notizen.len() as i32 * mass().zeile, liste_sicht().3);
}

/// Sicht auf die Zeilen der Liste.
fn liste_sicht() -> Lage {
    let m = mass();
    (m.liste.0, m.liste.1, m.liste.2, LISTE_ZEILEN as i32 * m.zeile + mehr())
}

/// Z158: So weit blättern, dass die geöffnete Notiz in der Liste zu sehen ist.
fn liste_zeigen(z: &mut Zustand) {
    if let Some(i) = z.notizen.iter().position(|n| z.ist_offen(n)).filter(|_| !kern::thema::oldschool()) {
        let zh = mass().zeile;
        z.liste.zeigen_frei(i as i32, zh, z.notizen.len() as i32 * zh, liste_sicht().3);
    }
}

/// Eine Notiz, deren Anfang noch fehlt, lesen (erst nach dem Zeichnen: Das
/// Fenster steht sofort da): zuerst, was zu sehen ist, dann die nächsten.
/// Liefert ihre Nummer.
fn kurz_lesen(z: &mut Zustand) -> Option<usize> {
    let (von, bis) = mit_liste(z, |r, lauf, _| r.sichtbar(lauf));
    let zh = mass().zeile;
    let (von, bis) = ((von / zh).max(0) as usize, ((bis + zh - 1) / zh) as usize);
    let i = (von..bis + LISTE_ZEILEN).chain(von.saturating_sub(LISTE_ZEILEN)..von).find(|&i| z.notizen.get(i).is_some_and(|n| n.kurz.is_none()))?;
    let n = &mut z.notizen[i];
    let inhalt = anfang(&verbinden(&n.ordner, &n.name), 256).unwrap_or_default();
    n.kurz = Some(kurzform(&n.name, &inhalt));
    Some(i)
}

/// Titel und die erste Zeile danach.
fn kurzform(name: &str, inhalt: &str) -> (String, String) {
    let k = crate::notizkachel::aufteilen(name, inhalt);
    // (eine einzige lange Zeile: weiter, wo der Name aufhört)
    let rest = k.text.trim_start().strip_prefix(k.titel.as_str()).unwrap_or(&k.text);
    let zeile = rest.lines().map(str::trim).find(|z| !z.is_empty()).unwrap_or("").to_string();
    (k.titel, zeile)
}

/// Wie eine Datei gelesen wurde.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Gelesen {
    Ganz,
    /// grösser als `MAX_DATEI`: abgeschnitten
    Abgeschnitten,
    /// kein gültiges UTF-8 (z. B. Windows-1252): lesbar, aber Speichern würde
    /// die Datei verändern
    KeinUtf8,
}

/// Datei ganz lesen.
fn datei_lesen(pfad: &str) -> Option<(String, Gelesen)> {
    let mut v = Vec::new();
    let mut puffer = vec![0u8; 4096];
    loop {
        let (c, n) = datei::lesen(pfad, v.len() as u64, &mut puffer);
        if c != datei::OK && c != datei::EOF {
            return None;
        }
        v.extend_from_slice(&puffer[..n as usize]);
        if c == datei::EOF || n == 0 {
            break;
        }
        // grösser als MAX_DATEI: abgeschnitten (zweiter Wert), nur lesen
        if v.len() > MAX_DATEI {
            v.truncate(MAX_DATEI);
            return Some((crate::musikinfo::fremder_text(&v), Gelesen::Abgeschnitten));
        }
    }
    Some(text_aus_bytes(v))
}

fn text_aus_bytes(v: Vec<u8>) -> (String, Gelesen) {
    match String::from_utf8(v) {
        Ok(s) => (s, Gelesen::Ganz),
        Err(e) => (crate::musikinfo::fremder_text(e.as_bytes()), Gelesen::KeinUtf8),
    }
}

/// Inhalt zum Speichern (mit CRLF, wenn die Datei sie hatte).
fn inhalt(text: &[char], crlf: bool) -> String {
    let s: String = text.iter().collect();
    if crlf { s.replace('\n', "\r\n") } else { s }
}

/// Grösse des Textes in Byte (UTF-8), wie er gespeichert würde.
fn bytes(text: &[char]) -> usize {
    text.iter().map(|c| c.len_utf8()).sum()
}

/// Die erste Zeile, in der etwas steht.
fn erste_zeile(text: &[char]) -> String {
    text.iter().skip_while(|c| c.is_whitespace()).take_while(|&&c| c != '\n').collect()
}

/// Name aus der ersten Zeile (gekürzt mit `notizkachel::namensteil`).
fn name_aus_text(text: &[char]) -> String {
    name_aus(&crate::notizkachel::namensteil(&erste_zeile(text)))
}

/// Nur unbedenkliche Zeichen (die anderen werden „_“, so findet ihn
/// `notizkachel::aufteilen` wieder).
fn name_aus(teil: &str) -> String {
    let mut n = teil.chars().map(|c| if c.is_alphanumeric() || " -_.,!&()+".contains(c) { c } else { '_' }).collect::<String>().trim().to_string();
    if n.is_empty() {
        n = t("Note", "Notiz").into();
    }
    format!("{n}.txt")
}

/// Z157: Heisst die Datei `name` wie ihre erste Zeile (`zeile` aus
/// [`name_aus_text`]), auch mit einer Zahl dahinter („Einkauf 2.txt“)?
fn benannt(name: &str, zeile: &str) -> bool {
    let (Some(n), Some(z)) = (name.strip_suffix(".txt"), zeile.strip_suffix(".txt")) else { return false };
    let zahl = |r: &str| r.strip_prefix(' ').is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()));
    n.strip_prefix(z).is_some_and(|r| r.is_empty() || zahl(r))
}

/// Z157: Die erste Zeile heisst jetzt anders – die gespeicherte Datei auch.
/// Gespeichert wurde oft schon in einer Pause mitten im Wort. Liefert den
/// Namen, den sie danach hat.
fn nachbenennen(ordner: &str, name: String, text: &[char]) -> String {
    let neu = name_aus_text(text);
    if benannt(&name, &neu) || text.iter().all(|c| c.is_whitespace()) {
        return name;
    }
    // (nur Gross und Klein anders: Der Name ist nicht belegt, er ist es selbst)
    let frei = if neu.to_lowercase() == name.to_lowercase() { Some(neu) } else { dateimanager::neuer_name(ordner, &neu) };
    match frei {
        Some(n) if datei::umbenennen(&verbinden(ordner, &name), &n) == datei::OK => n,
        _ => name,
    }
}

impl Zustand {
    fn zeilen(&self) -> Rc<Vec<usize>> {
        let ((_, _, w, _), (rx, _)) = lage(self);
        let mut u = self.umbruch.borrow_mut();
        let b = w - 2 * rx;
        match &*u {
            Some((breite, v)) if *breite == b => v.clone(),
            _ => u.insert((b, Rc::new(self.satz.zeilen(&self.text, b)))).1.clone(),
        }
    }

    /// Text neu setzen, wenn Stil oder Zeichen es verlangen.
    fn satz_pruefen(&mut self, neu: Option<char>) {
        if !self.satz.passt(neu) {
            self.satz = Satz::fuer(&self.text);
        }
    }

    /// Text so rollen, dass die Schreibmarke zu sehen ist.
    fn marke_zeigen(&mut self) {
        let zeilen = self.zeilen();
        let i = zeile_von(&zeilen, self.marke) as i32;
        let (zh, sicht) = (self.satz.zeile(), self.sicht());
        // ganze Zeilen: oben stünde sonst eine angeschnittene
        self.lauf.zeigen(i, zh, zeilen.len() as i32 * zh, sicht / zh * zh);
    }

    /// Um `px` rollen; true = hat sich bewegt.
    fn rollen(&mut self, px: i32) -> bool {
        let inhalt = self.zeilen().len() as i32 * self.satz.zeile();
        self.lauf.schieben(px, inhalt, self.sicht())
    }

    /// Höhe des sichtbaren Textes.
    fn sicht(&self) -> i32 {
        let ((_, _, _, h), (_, ry)) = lage(self);
        h - 2 * ry
    }

    /// Rollt noch etwas, liegt es anderswo, als hier zuletzt gezeichnet: vor
    /// allem, was von der Lage ausgeht.
    fn lage_holen(&mut self) {
        for (nr, lauf) in [(text_nr(), &mut self.lauf), (LISTE_NR, &mut self.liste)] {
            lauf.oben = rollflaeche::versatz(nr).unwrap_or(lauf.oben);
        }
    }

    /// Schreibt gerade jemand? Dann ist jede Zeile ganz zu lesen.
    fn schreibt(&self) -> bool {
        self.fokus || self.tippt
    }

    /// Stelle im Text beim Punkt (x, y) des Arbeitsbereichs.
    fn stelle_bei(&self, x: i32, y: i32) -> usize {
        let ((tx, ty, _, _), (rx, ry)) = lage(self);
        let zeilen = self.zeilen();
        let i = (y - ty - ry + self.lauf.oben).div_euclid(self.satz.zeile());
        if i >= zeilen.len() as i32 {
            // unter dem Text: ans Ende
            return self.text.len();
        }
        let i = i.max(0) as usize;
        self.satz.stelle_bei(&self.text, zeilen[i], zeilen.get(i + 1).copied().unwrap_or(self.text.len()), x - tx - rx)
    }

    /// Was markiert ist (von, bis), nie leer.
    fn wahl(&self) -> Option<(usize, usize)> {
        let a = self.anker?.min(self.text.len());
        (a != self.marke).then(|| (a.min(self.marke), a.max(self.marke)))
    }

    /// Das Zeichen beim Punkt (x, y); neben dem Text: keines.
    fn zeichen_bei(&self, x: i32, y: i32) -> Option<usize> {
        let ((tx, ty, _, _), (rx, ry)) = lage(self);
        let zeilen = self.zeilen();
        let j = usize::try_from((y - ty - ry + self.lauf.oben).div_euclid(self.satz.zeile())).ok()?;
        let (a, ende) = (*zeilen.get(j)?, zeilen.get(j + 1).copied().unwrap_or(self.text.len()));
        (a..ende).find(|&i| self.satz.weite(&self.text, a, i + 1) > x - tx - rx)
    }

    /// Wort beim Punkt (x, y): bis zum nächsten Leerraum (so bleibt eine
    /// Adresse ganz), ohne Satzzeichen am Rand.
    fn wort_bei(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let (i, text) = (self.zeichen_bei(x, y)?, &self.text);
        let leer = |i: usize| text[i].is_whitespace();
        if leer(i) {
            return None;
        }
        let (mut von, mut bis) = (i, i + 1);
        while von > 0 && !leer(von - 1) {
            von -= 1;
        }
        while bis < text.len() && !leer(bis) {
            bis += 1;
        }
        let rand = |i: usize| ".,;:!?()\"„“”«»".contains(text[i]);
        while bis > i + 1 && rand(bis - 1) {
            bis -= 1;
        }
        while von < i && rand(von) {
            von += 1;
        }
        Some((von, bis))
    }

    /// Griffe an Anfang und Ende der Markierung: x neben dem Textrand, Zeile.
    fn griffe(&self, zeilen: &[usize]) -> Option<[(i32, i32); 2]> {
        let (von, bis) = self.wahl()?;
        let ort = |j: usize, i: usize| (self.satz.weite(&self.text, zeilen[j], i), j as i32);
        Some([ort(zeile_von(zeilen, von), von), ort(zeile_von(zeilen, bis - 1), bis)])
    }
}

/// Zeile, in der die Stelle `marke` steht.
fn zeile_von(zeilen: &[usize], marke: usize) -> usize {
    zeilen.iter().rposition(|&a| a <= marke).unwrap_or(0)
}

/// Bildschirmzeile der Schreibmarke (Arbeitsbereich-Koordinate y).
fn marke_y(z: &Zustand) -> i32 {
    let ((_, ty, _, _), (_, ry)) = lage(z);
    ty + ry + zeile_von(&z.zeilen(), z.marke) as i32 * z.satz.zeile() - z.lauf.oben
}

/// Lage des Textfelds für die Bildschirmtastatur: die Zeile der
/// Schreibmarke – die Tastatur verdeckt sie nicht.
/// Im Schreibmodus der ganze (niedrige) Textbereich: Die Tastatur steht
/// dann fest darunter und springt nicht mit der Schreibmarke.
fn feld_melden(z: &Zustand) {
    let ((x, y, w, h), _) = lage(z);
    if schreibmodus(z) {
        sys::textfeld_lage(x, y, w, h);
    } else {
        sys::textfeld_lage(x, marke_y(z) - 2, w, z.satz.zeile() + 2);
    }
    sys::textfeld_gross(crate::tastatur::satzanfang(&z.text[..z.marke.min(z.text.len())]));
}

/// Länge des zuletzt gezeichneten Textes (für Tests).
static ZEICHEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub fn zeichen_zuletzt() -> u32 {
    ZEICHEN.load(core::sync::atomic::Ordering::Relaxed)
}

fn zeichnen(z: &mut Zustand) {
    z.satz_pruefen(None);
    z.umbruch.take();
    if z.schreibt() {
        z.marke_zeigen();
    } else {
        // (nach dem Ausblenden der Tastatur ist mehr Platz)
        z.rollen(0);
    }
    sys::neuzeichnen(1);
    let titel = titel(z);
    fenster(&titel);
    // Funktion 0 setzt den Titel nur beim Anlegen (71.1 danach)
    sys::titel(&titel);
    ui::seite();
    let tipp = schreibmodus(z);
    z.modus.set(tipp);
    if kern::thema::oldschool() {
        alt_zeichnen(z, tipp);
    } else if tipp {
        // Fertig: Tastatur zu; eigene Notizen speichern sich dabei
        ui::knopf_mit(K_SPEICHERN, (560, 3, 44, 68), Art::Haupt, Some(Zeichen::Haken), "");
    } else {
        kopf_zeichnen(z);
        liste_zeichnen(z);
        ui::ziel(K_NEU, (134, 0, 44, 44));
    }
    text_zeichnen(z);
    z.gezeichnet.set(true);
    sys::neuzeichnen(2);
}

fn fenster(titel: &str) {
    let (x, b) = crate::breites_fenster();
    sys::fenster_fuellend((x, FY, b, FH + crate::hoeher(24)), ui::fenstergrund(0xF2F0EA), titel);
}

/// Name der Notiz, wie er im Titel steht.
fn anzeigename(name: Option<&str>) -> &str {
    name.map_or(t("New note", "Neue Notiz"), |n| n.strip_suffix(".txt").unwrap_or(n))
}

/// Titel des Fensters.
fn titel(z: &Zustand) -> String {
    let stern = if z.geaendert && !selbst(z) { " *" } else { "" };
    if kern::thema::oldschool() {
        let name = z.name.as_deref().unwrap_or(t("New note", "Neue Notiz"));
        return format!("{} - {name}{stern}", t("Notes", "Notizen"));
    }
    let name = anzeigename(z.name.as_deref());
    // („_“ steht für ein Zeichen, das ein Dateiname nicht haben darf)
    if z.folgt { format!("{}{stern}", name.replace("_ ", " ").replace('_', " ").trim_end()) } else { format!("{name}{stern}") }
}

/// Stil „KolibriOS“: Knöpfe, Liste und Meldung wie früher.
fn alt_zeichnen(z: &Zustand, tipp: bool) {
    let (neu, speichern) = if tipp { (NEU_TIPP, SPEICHERN_TIPP) } else { (NEU, SPEICHERN) };
    let lage = |(x, w): (i32, i32)| -> Lage { (x, KNOPF_Y, w, KNOPF_H) };
    ui::knopf(K_NEU, lage(neu), Art::Normal, t("New", "Neu"));
    let speicherbar = z.geaendert && !z.nur_lesen;
    // auch ohne Änderung antippbar (sagt, warum nichts geschieht)
    ui::knopf(K_SPEICHERN, lage(speichern), if speicherbar { Art::Haupt } else { Art::Normal }, t("Save", "Speichern"));
    if tipp {
        return;
    }
    // Z41: Löschen – zweimal tippen (wie beim Verwerfen), dann Papierkorb
    if z.name.is_some() && !z.nur_lesen {
        let scharf = z.verwerfen.is_some_and(|v| v.0 == K_LOESCHEN);
        ui::knopf(K_LOESCHEN, lage(LOESCHEN), if scharf { Art::Gefahr } else { Art::Normal }, t("Delete", "Löschen"));
    }
    let ((x, y, w), zh) = (mass().liste, mass().zeile);
    let oben = (z.liste.oben / zh) as usize;
    sys::malen(|m| {
        for (i, n) in z.notizen.iter().enumerate().skip(oben).take(LISTE_ZEILEN) {
            // je Notiz ein weisser Knopf, die offene blau getönt
            let l = (x, y + (i - oben) as i32 * zh, w, zh - 2);
            ui::alt_knopf(m, l, if z.ist_offen(n) { 0xCFE0F5 } else { 0xFFFFFF });
            ui::z_text(m, l.0 + 8, l.1 + l.3 / 2, l.2 - 12, Schrift::Text, n.name.trim_end_matches(".txt"), kern::thema::alt(0x202020));
        }
        if z.notizen.is_empty() {
            ui::z_text(m, x + 4, y + 14, w, Schrift::Text, t("(no notes)", "(keine Notizen)"), ui::farben().text3);
        }
    });
    for i in (oben..z.notizen.len()).take(LISTE_ZEILEN) {
        ui::ziel(K_EINTRAG + i as u32, (x, y + (i - oben) as i32 * zh, w, zh - 1));
    }
    if let Some((s, gut)) = z.status.as_ref() {
        let (tx, ty, tw, th) = mass().text;
        ui::meldung((tx, ty + th + 3, tw, 28), s, *gut);
    }
}

/// Über dem Text: Datum oder Meldung, Löschen, bei fremden Dateien Speichern.
fn kopf_zeichnen(z: &Zustand) {
    let (x, _, w, _) = mass().text;
    let mut rechts = x + w;
    if z.name.is_some() && !z.nur_lesen {
        let scharf = z.verwerfen.is_some_and(|v| v.0 == K_LOESCHEN);
        ui::knopf_mit(K_LOESCHEN, (rechts - 40, 1, 40, 40), if scharf { Art::Gefahr } else { Art::Normal }, Some(Zeichen::Papierkorb), "");
        rechts -= 48;
    }
    if !selbst(z) {
        // auch ohne Änderung antippbar (sagt, warum nichts geschieht)
        let speicherbar = z.geaendert && !z.nur_lesen;
        ui::knopf(K_SPEICHERN, (rechts - 96, 1, 96, 40), if speicherbar { Art::Haupt } else { Art::Normal }, t("Save", "Speichern"));
        rechts -= 104;
    }
    if let Some((s, gut)) = &z.status {
        ui::meldung((x, 6, rechts - x, 30), s, *gut);
        return;
    }
    let datum = z.notizen.iter().find(|n| z.ist_offen(n)).map(|n| n.datum).filter(|d| d.2 != 0);
    let text = match datum {
        Some((tag, monat, jahr)) => format!("{} {tag:02}.{monat:02}.{jahr}", t("Changed on", "Geändert am")),
        None if selbst(z) => t("Saves by itself", "Speichert von selbst").to_string(),
        None => return,
    };
    ui::text(x + 14, 22, rechts - x - 20, Schrift::Klein, &text, ui::farben().text2);
}

/// Karte links, ohne etwas darauf.
fn listengrund(l: Lage) {
    let (x, y, w, hoch) = liste_sicht();
    ui::seitengrund((x - 2, 0, w + 4, y + hoch + 4), l);
}

/// Karte links: Überschrift, Plus und die Notizen mit dem Anfang ihres Textes.
fn liste_zeichnen(z: &mut Zustand) {
    let f = ui::farben();
    let (x, y, w, hoch) = liste_sicht();
    listengrund((x - 2, 0, w + 4, y + hoch + 4));
    sys::malen(|m| {
        let breit = ui::z_text(m, x + 12, 23, 90, Schrift::TextFett, t("Notes", "Notizen"), f.text);
        if !z.notizen.is_empty() {
            ui::z_text(m, x + 12 + breit + 7, 23, 30, Schrift::Klein, &z.notizen.len().to_string(), f.text2);
        }
        ui::z_rund(m, f, x + w - 20, 23, 15, Zeichen::Plus);
        if z.notizen.is_empty() {
            ui::z_zeichen(m, x + w / 2, y + hoch / 2 - 26, 24, Zeichen::Stift, f.text3);
            ui::z_mitte(m, x, y + hoch / 2, w, Schrift::Klein, t("No notes yet", "Noch keine Notizen"), f.text2);
        }
    });
    mit_liste(z, |r, lauf, malen| r.zeichnen(lauf, malen));
}

/// Die Liste als Rollfläche.
fn mit_liste<R>(z: &mut Zustand, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let ((x, y, w, hoch), zh) = (liste_sicht(), mass().zeile);
    let r = ui::Rollbild::neu((x, y, w, hoch), z.notizen.len() as i32 * zh).nr(LISTE_NR, 0).zeilen(0, zh).leiste((x + w - 3, y + 6, 3, hoch - 12), 0).grund(&listengrund);
    let mut lauf = z.liste;
    let e = f(&r, &mut lauf, &mut |teil| liste_malen(z, teil));
    z.liste = lauf;
    e
}

fn liste_malen(z: &Zustand, teil: &ui::Teil) {
    let (f, zh) = (ui::farben(), mass().zeile);
    let (x, _, w, _) = teil.sicht;
    for (i, y) in teil.zeilen(z.notizen.len(), zh) {
        let n = &z.notizen[i];
        let gewaehlt = z.ist_offen(n);
        let (titel, zeile) = n.kurz.as_ref().map_or((n.name.trim_end_matches(".txt"), ""), |(a, b)| (a, b));
        let (tag, monat, jahr) = n.datum;
        let datum = if n.kurz.is_some() && zeile.is_empty() && jahr != 0 { format!("{tag:02}.{monat:02}.{jahr}") } else { String::new() };
        sys::malen(|m| {
            if gewaehlt {
                ui::z_auswahl(m, (x + 2, y, w - 4, zh - 2));
            }
            ui::z_text(m, x + 12, y + 16, w - 24, if gewaehlt { Schrift::TextFett } else { Schrift::Text }, titel, f.text);
            ui::z_text(m, x + 12, y + 34, w - 24, Schrift::Klein, if zeile.is_empty() { &datum } else { zeile }, f.text2);
        });
        teil.ziel(K_EINTRAG + i as u32, (x, y, w, zh - 1));
    }
}

/// Q1: nur der Textbereich (beim Tippen – vorher zeichnete jeder
/// Tastendruck das ganze Fenster neu: am Board 174 725 px je Bild, 15,9
/// Bilder/s bei schnellem Tippen).
fn text_zeichnen(z: &mut Zustand) {
    ZEICHEN.store(z.text.len() as u32, core::sync::atomic::Ordering::Relaxed);
    let (l, (rx, ry)) = lage(z);
    sys::neuzeichnen(3);
    sys::knoepfe_weg(l);
    textgrund(l, l);
    // Ist etwas markiert, gehört der Text dem Finger ([`finger`]), sonst ist
    // er ein Knopf: Antippen öffnet die Tastatur
    let wahl = z.wahl();
    sys::zeichenflaeche_setzen(wahl.map(|_| l));
    if wahl.is_none() {
        ui::ziel(K_TEXT, l);
    }
    if z.text.is_empty() && !z.fokus && !kern::thema::oldschool() {
        ui::text(l.0 + rx, l.1 + ry + 10, l.2 - 2 * rx, Schrift::Text, t("Tap here to write", "Hier tippen zum Schreiben"), ui::farben().text2);
    }
    mit_text(z, |r, lauf, malen| r.zeichnen(lauf, malen));
    sys::neuzeichnen(2);
}

/// Der Teil `l` der Karte `karte` unter dem Text.
fn textgrund(karte: Lage, l: Lage) {
    let f = ui::farben();
    let glas = kern::glas::desktop().is_some();
    ui::grund(l);
    sys::malbereich(Some(l));
    sys::malen(|m| {
        if kern::thema::oldschool() {
            ui::z_schleier(m, karte, 12, (f.flaeche, 256));
        } else if glas {
            ui::z_karte(m, f, karte);
        } else {
            // ohne Glas wäre die Karte weiss auf weiss: mit Rand
            ui::z_glas(m, karte, 16, &f.seite, None, (0, 0), false);
        }
    });
    sys::malbereich(None);
}

/// Welche Rollfläche der Text ist: die Hauptsache. Nur im Stil „KolibriOS“
/// nicht: Dort blättert ein Wisch über der Liste diese.
fn text_nr() -> u32 {
    2 * u32::from(kern::thema::oldschool())
}
const LISTE_NR: u32 = 1;

/// Der Text als Rollfläche.
fn mit_text<R>(z: &mut Zustand, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let (karte, (_, ry)) = lage(z);
    let (x, y, w, h) = karte;
    let (zeilen, zh) = (z.zeilen(), z.satz.zeile());
    let grund = |l: Lage| textgrund(karte, l);
    let r = ui::Rollbild::neu((x, y + ry, w, h - 2 * ry), zeilen.len() as i32 * zh)
        .nr(text_nr(), 0)
        .zeilen(0, zh)
        .leiste((x + w - 5, y + 8, 3, h - 16), 0)
        .grund(&grund)
        .kanten(!z.schreibt());
    let mut lauf = z.lauf;
    let e = f(&r, &mut lauf, &mut |teil| text_malen(z, &zeilen, teil));
    z.lauf = lauf;
    e
}

fn text_malen(z: &Zustand, zeilen: &[usize], teil: &ui::Teil) {
    let (_, (rx, _)) = lage(z);
    let (f, alt, zh) = (ui::farben(), kern::thema::oldschool(), z.satz.zeile());
    let x = teil.sicht.0 + rx;
    let marke_zeile = zeile_von(zeilen, z.marke);
    let farbe = if alt { 0xC03020 } else { kern::thema::akzent() };
    let wahl = z.wahl();
    for (j, y) in teil.zeilen(zeilen.len(), zh) {
        let (a, ende) = (zeilen[j], zeilen.get(j + 1).copied().unwrap_or(z.text.len()));
        let s: String = z.text[a..ende].iter().filter(|&&c| c != '\n').collect();
        // (die Marke steht nur, wo getippt wird; früher stand sie immer da)
        let marke = (j == marke_zeile && wahl.is_none() && (z.schreibt() || alt)).then(|| z.satz.weite(&z.text, a, z.marke));
        // (eine leere Zeile mittendrin: ein schmaler Streifen)
        let hell = wahl.map(|(von, bis)| (von.max(a), bis.min(ende))).filter(|(von, bis)| von < bis).map(|(von, bis)| (z.satz.weite(&z.text, a, von), z.satz.weite(&z.text, von, bis).max(5)));
        sys::malen(|m| {
            if let Some((w, b)) = hell {
                // (auf dunklem Grund kräftiger, sonst sieht man es kaum)
                let deckend = if kern::dunkel::AN.load(core::sync::atomic::Ordering::Relaxed) { 150 } else { 72 };
                ui::z_schleier(m, (x + w, y, b, zh), 3, (farbe, deckend));
            }
            z.satz.malen(m, x, y, &s, f.text);
            if let Some(w) = marke {
                m.fuellen565(x + w, y + 1, 2, zh - 2, kern::grafik::zu565(farbe));
            }
        });
    }
    let Some(griffe) = z.griffe(zeilen) else {
        teil.ziel(K_TEXT, (teil.sicht.0, teil.y(teil.von), teil.sicht.2, teil.bis - teil.von));
        return;
    };
    sys::malen(|m| {
        for (w, j) in griffe {
            let y = teil.y(j * zh);
            m.fuellen565(x + w - 1, y, 2, zh, kern::grafik::zu565(farbe));
            // unter der Zeile, in der untersten darüber
            let unten = y + zh + GRIFF <= teil.sicht.1 + teil.sicht.3;
            ui::z_schleier(m, (x + w - GRIFF / 2, if unten { y + zh - 1 } else { y - GRIFF + 1 }, GRIFF, GRIFF), GRIFF / 2, (farbe, 256));
        }
    });
}

/// Grösse des Punkts an den Enden der Markierung.
const GRIFF: i32 = 13;

/// Zeiger im Arbeitsbereich.
fn zeiger() -> (i32, i32) {
    let p = sys::maus(1);
    ((p >> 16) as u16 as i16 as i32, p as u16 as i16 as i32)
}

/// Liegt der Zeiger im Textbereich?
fn im_text(z: &Zustand) -> bool {
    let ((tx, ty, w, h), (x, y)) = (lage(z).0, zeiger());
    (tx..tx + w).contains(&x) && (ty..ty + h).contains(&y)
}

/// Markiertes (sonst: nichts, an der Schreibmarke) durch `neu` ersetzen;
/// false: So lang darf eine Notiz nicht werden. (An Ort und Stelle: Für
/// Zwischenstände einer langen Notiz reicht der Speicher des Programms nicht.)
fn einsetzen(z: &mut Zustand, neu: &str) -> bool {
    let (von, bis) = z.wahl().unwrap_or((z.marke, z.marke));
    let neu = || neu.chars().filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'));
    let (n, alt) = (neu().count(), z.text.len());
    let mehr = n.saturating_sub(bis - von);
    if bytes(&z.text) - bytes(&z.text[von..bis]) + neu().map(char::len_utf8).sum::<usize>() > MAX_DATEI || z.text.try_reserve_exact(mehr).is_err() {
        return false;
    }
    z.text.resize(alt + mehr, ' ');
    z.text.copy_within(bis..alt, von + n);
    z.text.truncate(alt + n - (bis - von));
    neu().zip(&mut z.text[von..]).for_each(|(c, ziel)| *ziel = c);
    (z.marke, z.anker) = (von + n, None);
    z.satz = Satz::fuer(&z.text);
    z.umbruch.take();
    (z.geaendert, z.getippt, z.verwerfen) = (true, kern::zeit::nanos(), None);
    true
}

/// Menü unter dem Finger, wie man es vom Handy kennt; nur, was gerade geht.
/// false: Es gäbe nichts zu wählen.
fn menue(z: &mut Zustand) -> bool {
    let m = sys::maus(0);
    loop {
        let wahl = z.wahl();
        let mut v = Vec::new();
        if wahl.is_some() {
            if !z.nur_lesen {
                v.push(t("Cut", "Ausschneiden"));
            }
            v.push(t("Copy", "Kopieren"));
        }
        if !z.nur_lesen && sys::ablage_text_laenge().is_some_and(|n| n > 0) {
            v.push(t("Paste", "Einfügen"));
        }
        if !z.text.is_empty() && wahl != Some((0, z.text.len())) {
            v.push(t("Select all", "Alles markieren"));
        }
        if v.is_empty() {
            return false;
        }
        // (etwas tiefer: Das Wort unter dem Finger bleibt zu sehen)
        let i = kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32 + 16, &v);
        // was der Finger bis hier tat, ist erledigt
        sys::maus(3);
        match i.map(|i| v[i]) {
            Some("Select all" | "Alles markieren") => {
                (z.anker, z.marke) = (Some(0), z.text.len());
                text_zeichnen(z);
                continue;
            }
            Some("Paste" | "Einfügen") => {
                if sys::ablage_text_laenge().is_some_and(|n| n <= MAX_DATEI) && sys::ablage_text().is_some_and(|s| einsetzen(z, &s)) {
                    (z.status, z.tippt) = (None, true);
                } else {
                    z.status = Some((t("Too long for one note", "Zu lang für eine Notiz").into(), false));
                    // Tastatur zu, sonst verdeckt sie die Meldung
                    sys::textfeld_fokus(false);
                    z.fokus = false;
                }
            }
            Some(was) => {
                if let Some((von, bis)) = wahl {
                    sys::ablage_text_setzen(&z.text[von..bis].iter().collect::<String>());
                }
                if matches!(was, "Copy" | "Kopieren") {
                    z.anker = None;
                    z.status = Some((t("Copied", "Kopiert").into(), true));
                } else {
                    einsetzen(z, "");
                }
            }
            None => {}
        }
        return true;
    }
}

/// Langer Druck in den Text: das Wort markieren, dann das Menü.
fn langer_druck(z: &mut Zustand) -> bool {
    auffrischen(z);
    let (x, y) = zeiger();
    let wort = z.wort_bei(x, y);
    z.marke = wort.map_or_else(|| z.stelle_bei(x, y), |w| w.1);
    z.anker = wort.map(|w| w.0);
    text_zeichnen(z);
    menue(z)
}

/// Der Finger liegt auf dem Text, in dem etwas markiert ist: An einem Griff
/// zieht er die Markierung, sonst rollt er. Danach oder nach einem Tipp auf
/// das Markierte kommt das Menü, ein Tipp daneben hebt die Markierung auf.
fn finger(z: &mut Zustand) {
    let Some((von, bis)) = z.wahl() else { return };
    let ((tx, ty, _, th), (rx, ry)) = lage(z);
    let (zeilen, zh, start) = (z.zeilen(), z.satz.zeile(), zeiger());
    // der nächste Griff, nicht weiter weg als eine halbe Fingerbreite: das
    // andere Ende, und wie weit der Finger neben der Stelle liegt
    let mut griff = None;
    let mut nah = 26;
    for ((w, j), fest) in z.griffe(&zeilen).into_iter().flatten().zip([bis, von]) {
        let (x, y) = (tx + rx + w, ty + ry + j * zh - z.lauf.oben);
        let d = (start.0 - x).abs().max(y - GRIFF - start.1).max(start.1 - y - zh - GRIFF);
        if d < nah {
            nah = d;
            griff = Some((fest, x - start.0, y + zh / 2 - start.1));
        }
    }
    let (mut letzt, mut bewegt) = (start, false);
    loop {
        let (p, liegt) = (zeiger(), sys::maus(2) & 1 != 0);
        bewegt |= (p.0 - start.0).abs().max((p.1 - start.1).abs()) > crate::gesten::SCHWELLE;
        match griff {
            _ if !bewegt => {}
            Some((fest, dx, dy)) => {
                // am Rand rollt der Text mit
                let rand = i32::from(p.1 > ty + th - 8) - i32::from(p.1 < ty + 8);
                let gerollt = rand != 0 && z.rollen(rand * zh / 2);
                let i = z.stelle_bei(p.0 + dx, p.1 + dy);
                if i != fest && (gerollt || i != z.marke) {
                    (z.anker, z.marke) = (Some(fest), i);
                    text_zeichnen(z);
                }
            }
            None => {
                if p.1 != letzt.1 && z.rollen(letzt.1 - p.1) {
                    text_zeichnen(z);
                }
            }
        }
        letzt = p;
        if !liegt {
            break;
        }
        sys::warten(2);
    }
    if griff.is_some() || !bewegt && z.zeichen_bei(start.0, start.1).is_some_and(|i| (von..bis).contains(&i)) {
        menue(z);
    } else if !bewegt {
        (z.marke, z.anker) = (z.stelle_bei(start.0, start.1), None);
    }
}

fn oeffnen(z: &mut Zustand, name: &str) -> bool {
    let gelesen = datei_lesen(&verbinden(&z.ordner, name));
    let da = gelesen.is_some();
    match gelesen {
        Some((s, gelesen)) => {
            z.crlf = s.contains("\r\n");
            z.text = s.chars().filter(|&c| c != '\r').collect();
            (z.marke, z.anker) = (z.text.len(), None);
            (z.satz, z.lauf, z.tippt) = (Satz::fuer(&z.text), Bildlauf::default(), false);
            if z.eigen && name.to_lowercase().ends_with(".txt") {
                crate::notizkachel::benutzt(&verbinden(&z.ordner, name));
            }
            z.name = Some(name.into());
            // (früher endete der Name nach 24 Zeichen, auch mitten im Wort)
            z.folgt = benannt(name, &name_aus_text(&z.text)) || benannt(name, &name_aus(&erste_zeile(&z.text).chars().take(24).collect::<String>()));
            liste_zeigen(z);
            z.datei = (datei_stand(&verbinden(&z.ordner, name)), pruefsumme(&s));
            z.geaendert = false;
            z.nur_lesen = gelesen != Gelesen::Ganz;
            z.status = match gelesen {
                Gelesen::Ganz => None,
                Gelesen::Abgeschnitten => Some((t("Larger than 64 KB: read only", "Grösser als 64 KB: nur lesen").to_string(), false)),
                Gelesen::KeinUtf8 => Some((t("Older text format: read only", "Älteres Textformat: nur lesen").to_string(), false)),
            };
        }
        None => z.status = Some((format!("{} {name}", t("Cannot open", "Nicht zu öffnen:")), false)),
    }
    da
}

/// Zeit der letzten Änderung und Grösse der Datei (0 = nicht da).
fn datei_stand(pfad: &str) -> [u8; 16] {
    let mut b = [0u8; 40];
    datei::info(pfad, &mut b);
    let mut s = [0; 16];
    s.copy_from_slice(&b[24..]);
    s
}

fn pruefsumme(s: &str) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(s.as_bytes());
    h.finish()
}

/// Hat ein anderes Fenster (oder „Dateien über WLAN“) die Notiz inzwischen
/// geändert? Nur eine andere Zeit zählt nicht: Die Uhr kann seither gestellt
/// worden sein.
fn fremd_geaendert(z: &mut Zustand) -> bool {
    let Some(name) = &z.name else { return false };
    let pfad = verbinden(&z.ordner, name);
    let jetzt = datei_stand(&pfad);
    if jetzt == z.datei.0 || jetzt == [0; 16] {
        return false;
    }
    let gleich = datei_lesen(&pfad).is_some_and(|(s, _)| pruefsumme(&s) == z.datei.1);
    if gleich {
        z.datei.0 = jetzt;
    }
    !gleich
}

/// Wurde die geöffnete Notiz inzwischen umbenannt („Dateien“)? Dann geht es
/// unter dem neuen Namen weiter: Sonst entstünde beim nächsten Speichern eine
/// zweite mit dem alten. Zeit und Grösse bleiben beim Umbenennen gleich.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn folgen(z: &mut Zustand) {
    if z.name.as_ref().is_none_or(|n| datei_stand(&verbinden(&z.ordner, n)) != [0; 16]) {
        return;
    }
    let dieselbe = |p: &str| datei_stand(p) == z.datei.0 && datei_lesen(p).is_some_and(|(s, _)| pruefsumme(&s) == z.datei.1);
    let Some((ordner, name)) = z.notizen.iter().map(|n| (n.ordner.to_string(), n.name.clone())).find(|(o, n)| dieselbe(&verbinden(o, n))) else { return };
    if z.eigen {
        crate::notizkachel::benutzt(&verbinden(&ordner, &name));
    }
    // (wer ihr selbst einen Namen gibt, behält ihn)
    (z.ordner, z.name, z.folgt) = (ordner, Some(name), false);
}

/// Z143: Dann gilt deren Text – sonst ginge er beim nächsten Speichern
/// verloren.
fn auffrischen(z: &mut Zustand) {
    if !z.geaendert
        && fremd_geaendert(z)
        && let Some(name) = z.name.clone()
    {
        let marke = z.marke;
        oeffnen(z, &name);
        z.marke = marke.min(z.text.len());
    }
}

/// Z41: geöffnete Notiz löschen – in den Papierkorb des Geräts (ohne
/// Papierkorb endgültig), danach eine leere neue Notiz.
fn loeschen(z: &mut Zustand) {
    let Some(name) = z.name.clone() else { return };
    let pfad = verbinden(&z.ordner, &name);
    let korb = dateimanager::papierkorb_von(&pfad);
    let r = match &korb {
        Some(korb) => dateimanager::in_papierkorb(&pfad, korb).map(|_| ()),
        None => dateimanager::loeschen(&pfad),
    };
    let korb = korb.is_some();
    match r {
        Ok(()) => {
            sys::debug_text(&format!("Notizen: gelöscht {pfad}"));
            // Rest eines abgebrochenen Speicherns: käme als Notiz zurück
            datei::loeschen(&format!("{pfad}~"));
            crate::notizkachel::geaendert();
            z.name = None;
            z.text.clear();
            z.marke = 0;
            z.geaendert = false;
            z.crlf = false;
            liste_neu(z);
            neu_hierher(z);
            let wohin = if korb { t("In the recycle bin:", "Im Papierkorb:") } else { t("Deleted:", "Gelöscht:") };
            z.status = Some((format!("{wohin} {}", name.trim_end_matches(".txt")), true));
        }
        Err(c) => z.status = Some((format!("{} ({})", t("Delete failed", "Löschen fehlgeschlagen"), dateimanager::fehlertext(c)), false)),
    }
}

/// Eine neue Notiz kommt in den Standardordner, egal, wo die letzte lag.
fn neu_hierher(z: &mut Zustand) {
    if z.eigen {
        z.ordner = standard_ordner();
    }
}

/// So lange ruht das Schreiben, bis gespeichert wird.
fn pause(z: &Zustand) -> u64 {
    if z.name.is_some() || z.text.iter().skip_while(|c| c.is_whitespace()).any(|&c| c == '\n') { PAUSE } else { PAUSE * 4 }
}

/// Z141: eigene Notiz von selbst speichern; true = nichts ging verloren, wenn
/// jetzt eine andere kommt.
fn sichern(z: &mut Zustand) -> bool {
    if z.geaendert && !z.nur_lesen && selbst(z) {
        if z.name.is_none() && z.text.iter().all(|c| c.is_whitespace()) {
            z.geaendert = false;
        } else {
            z.getippt = kern::zeit::nanos();
            speichern(z);
        }
    }
    !z.geaendert || z.nur_lesen
}

fn speichern(z: &mut Zustand) {
    if dateimanager::art(&z.ordner).is_none() {
        let c = datei::ordner_erstellen(&z.ordner);
        if c != datei::OK {
            z.status = Some((ungespeichert(c), false));
            return;
        }
    }
    // Hier geschrieben, und zugleich hat ein anderes Fenster die Notiz
    // geändert: beide behalten
    let doppelt = selbst(z) && fremd_geaendert(z);
    let name = match &z.name {
        Some(n) if !doppelt => n.clone(),
        n => {
            let frei = match n {
                Some(n) => dateimanager::freier_name(&z.ordner, n),
                None => dateimanager::neuer_name(&z.ordner, &name_aus_text(&z.text)),
            };
            match frei {
                Some(n) => n,
                None => {
                    z.status = Some((t("No free file name", "Kein freier Dateiname").into(), false));
                    return;
                }
            }
        }
    };
    // eben aus der ersten Zeile benannt, oder weiter wie bisher
    z.folgt = z.name.is_none() || z.folgt && !doppelt;
    let pfad = verbinden(&z.ordner, &name);
    let inhalt = inhalt(&z.text, z.crlf);
    let c = dateimanager::ersetzen(&pfad, inhalt.as_bytes());
    if c != datei::OK {
        z.status = Some((ungespeichert(c), false));
        return;
    }
    let name = if z.folgt && selbst(z) { nachbenennen(&z.ordner, name, &z.text) } else { name };
    let pfad = verbinden(&z.ordner, &name);
    sys::debug_text(&format!("Notizen: gespeichert {pfad} ({} Byte)", inhalt.len()));
    if z.eigen {
        crate::notizkachel::benutzt(&pfad);
    }
    let anders = z.name.replace(name.clone()) != Some(name.clone());
    z.datei = (datei_stand(&pfad), pruefsumme(&inhalt));
    (z.geaendert, z.gewarnt) = (false, false);
    liste_neu(z);
    if anders {
        liste_zeigen(z);
    }
    z.status = match () {
        _ if doppelt => Some((t("Changed elsewhere: this is a copy", "Anderswo geändert: hier eine Kopie").into(), false)),
        _ if selbst(z) => None,
        _ => Some((format!("{} {name}", t("Saved:", "Gespeichert:")), true)),
    };
}

/// Taste (Funktion 2): Zeichen, Rücktaste, Eingabe, Pfeile.
fn taste(z: &mut Zustand, code: u32) -> bool {
    // zu grosse Datei: nur Pfeile (lesen), keine Änderung
    if z.nur_lesen && !matches!((code >> 8) & 0xFF, 0xB0 | 0xB3) {
        return false;
    }
    z.verwerfen = None;
    z.getippt = kern::zeit::nanos();
    let zeichen = if code & 0xFF == 3 {
        char::from_u32(code >> 16)
    } else {
        match (code >> 8) & 0xFF {
            8 => {
                if z.wahl().is_some() {
                    einsetzen(z, "");
                } else if z.marke > 0 {
                    z.marke -= 1;
                    z.text.remove(z.marke);
                    z.geaendert = true;
                }
                return true;
            }
            13 => Some('\n'),
            0xB0 => {
                (z.marke, z.anker) = (z.marke.saturating_sub(1), None);
                return true;
            }
            0xB3 => {
                (z.marke, z.anker) = ((z.marke + 1).min(z.text.len()), None);
                return true;
            }
            // übrige Sondertasten (hoch/runter, Pos1/Ende, Entf …) sind
            // keine Zeichen
            0xB1..=0xB9 => return false,
            c if c >= 32 => char::from_u32(kern::schrift::cp866_zu_uni(c as u8)),
            _ => None,
        }
    };
    if zeichen.is_some() && z.wahl().is_some() {
        // was markiert ist, wird überschrieben
        einsetzen(z, "");
    }
    match zeichen {
        // Grenze in Byte wie beim Öffnen (Umlaute zählen doppelt)
        Some(c) if bytes(&z.text) + c.len_utf8() <= MAX_DATEI => {
            z.text.insert(z.marke, c);
            z.satz_pruefen(Some(c));
            z.marke += 1;
            z.geaendert = true;
            true
        }
        _ => false,
    }
}

/// Programm „notizen“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let arg = kern::argumente();
    let arg = arg.trim();
    // Argument: Datei (aus dem Dateimanager, auch .ini/.log/.md/.cfg) oder Ordner
    let ist_datei = dateimanager::art(arg) == Some(false) || arg.to_lowercase().ends_with(".txt");
    let (ordner, datei_name) = if ist_datei {
        match arg.rfind('/') {
            Some(i) => (arg[..i].to_string(), Some(arg[i + 1..].to_string())),
            None => (standard_ordner(), Some(arg.to_string())),
        }
    } else if !arg.is_empty() {
        (arg.to_string(), None)
    } else {
        (standard_ordner(), None)
    };
    let ordner = ordner.trim_end_matches('/').to_string();
    let eigen = ORTE.contains(&ordner.as_str());
    sys::fenster_voraus(&|| fenster(anzeigename(datei_name.as_deref())));
    let mut z = Zustand { notizen: if eigen { eigene_lesen() } else { notizen_lesen(&ordner) }, eigen, getippt: 0, datei: ([0; 16], 0), gewarnt: false, gezeichnet: std::cell::Cell::new(false), ordner, name: None, folgt: false, text: Vec::new(), marke: 0, anker: None, geaendert: false, status: None, fokus: false, liste: Bildlauf::default(), nur_lesen: false, crlf: false, verwerfen: None, modus: std::cell::Cell::new(false), satz: Satz::fuer(&[]), lauf: Bildlauf::default(), umbruch: RefCell::new(None), tippt: false, listenweg: 0, frisch: Default::default() };
    z.frisch.gelesen();
    // Ereignisse: Neuzeichnen, Tasten, Knöpfe, Maus (Wischen = Scrollen)
    sys::maske(0x27);
    if let Some(n) = datei_name {
        oeffnen(&mut z, &n);
    }
    sys::debug_text(&format!("Notizen: Ordner {}, {} Notizen", z.ordner, z.notizen.len()));
    loop {
        // Mit Textfokus alle 0,2 s nachsehen, ob die Tastatur noch so steht
        // wie gezeichnet (Schreibmodus an/aus)
        let mut gelesen = false;
        if z.gezeichnet.get()
            && !z.modus.get()
            && !kern::thema::oldschool()
            && let Some(i) = kurz_lesen(&mut z)
        {
            let y = i as i32 * mass().zeile;
            mit_liste(&mut z, |r, lauf, malen| r.erneuern(lauf, (y, y + mass().zeile), malen));
            gelesen = true;
        }
        let offen = z.geaendert && !z.nur_lesen && selbst(&z);
        let e = match () {
            _ if gelesen => sys::pruefe_ereignis(),
            _ if z.fokus || offen => sys::warte_ereignis_max(20),
            _ => sys::warte_ereignis_max(50),
        };
        if e != 6 {
            z.umbruch.take();
            z.lage_holen();
        }
        // Tastatur zu (auch „Weg“, Taskleiste, ein anderes Feld): speichern
        if z.modus.get() && !schreibmodus(&z) {
            sichern(&mut z);
        }
        match e {
            // (nicht vor einem Tipp: Der meint eine Zeile der alten Liste)
            0 if z.frisch.veraltet() => {
                liste_neu(&mut z);
                folgen(&mut z);
                zeichnen(&mut z);
            }
            0 if schreibmodus(&z) != z.modus.get() => {
                zeichnen(&mut z);
                feld_melden(&z);
            }
            // Pause beim Schreiben. (Eine neue Notiz nach der ersten Zeile:
            // die gibt ihr den Namen; ohne zweite nach einer langen Pause)
            0 if offen && kern::zeit::nanos().saturating_sub(z.getippt) > pause(&z) => {
                let vorher = titel(&z);
                sichern(&mut z);
                // Es ging nicht: einmal die Tastatur zu, sie verdeckt die Meldung
                if z.geaendert && !core::mem::replace(&mut z.gewarnt, true) {
                    sys::textfeld_fokus(false);
                    z.fokus = false;
                }
                if !schreibmodus(&z) || titel(&z) != vorher {
                    zeichnen(&mut z);
                }
            }
            1 => {
                // Review Z26: Lage des Felds auch hier – fällt ein
                // Moduswechsel auf ein Neuzeichnen, sähe Ereignis 0 ihn nicht
                zeichnen(&mut z);
                if z.fokus {
                    feld_melden(&z);
                }
            }
            2 => {
                let mut neu = false;
                // Titel (*), Speichern-Knopf und Meldung ändern sich nur
                // beim ersten Tastendruck bzw. selten: dann ganzes Fenster,
                // sonst nur der Text (Q1)
                // Im Schreibmodus steht davon nur der Titel da, und den zeichnet
                // der Kern allein.
                let (vorher, davor) = ((z.geaendert, z.status.clone()), titel(&z));
                auffrischen(&mut z);
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    neu |= taste(&mut z, c);
                }
                if neu {
                    z.tippt = true;
                    // Tastatur über die Taskleiste geöffnet: auch das ist der
                    // Schreibmodus (und beim Ausblenden wird gespeichert)
                    if !z.fokus && !kern::thema::oldschool() && sys::tastatur_soll().0 {
                        sys::textfeld_fokus(true);
                        z.fokus = true;
                    }
                    // Review Z26: Modus inzwischen gewechselt (Taskleiste) –
                    // ganzes Fenster, sonst stünde der Text im alten Rahmen
                    let tipp = z.modus.get() && !kern::thema::oldschool();
                    if (tipp || vorher == (z.geaendert, z.status.clone())) && schreibmodus(&z) == z.modus.get() {
                        let titel = titel(&z);
                        if titel != davor {
                            sys::titel(&titel);
                        }
                        z.umbruch.take();
                        z.marke_zeigen();
                        text_zeichnen(&mut z);
                    } else {
                        zeichnen(&mut z);
                    }
                    feld_melden(&z);
                }
            }
            3 => {
                let k = sys::knopf_id();
                let id = k >> 8;
                z.anker = None;
                // (vor dem Speichern merken: Es ordnet die Liste neu)
                let eintrag = id.checked_sub(K_EINTRAG).and_then(|i| z.notizen.get(i as usize)).map(|n| (n.ordner.clone(), n.name.clone()));
                if id == 1 || id == K_NEU || id >= K_EINTRAG {
                    // (geht es nicht, folgt die Warnung wie bei fremden Dateien)
                    sichern(&mut z);
                }
                match id {
                    1 if z.geaendert && !z.nur_lesen && !z.bestaetigt(1) => {
                        // Schliessen verwirft Ungespeichertes erst beim zweiten Tipp
                        z.nachfragen(1);
                        z.status = Some((t("Not saved. Tap X again to close", "Nicht gespeichert. Nochmals X schliesst").into(), false));
                        // Tastatur zu, sonst verdeckt sie die Warnung
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    1 => {
                        sys::textfeld_fokus(false);
                        return;
                    }
                    K_NEU | K_EINTRAG.. if z.geaendert && !z.nur_lesen && !z.bestaetigt(id) => {
                        // Ungespeichertes nicht stillschweigend verwerfen
                        z.nachfragen(id);
                        z.status = Some((t("Not saved. Tap again to discard", "Nicht gespeichert. Nochmals tippen verwirft").into(), false));
                        // Tastatur zu, sonst verdeckt sie die Warnung
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    K_NEU => {
                        z.verwerfen = None;
                        z.nur_lesen = false;
                        z.crlf = false;
                        z.name = None;
                        neu_hierher(&mut z);
                        z.text.clear();
                        z.marke = 0;
                        (z.satz, z.lauf, z.tippt) = (Satz::fuer(&[]), Bildlauf::default(), false);
                        z.geaendert = false;
                        z.status = None;
                        // wer „+“ tippt, will schreiben: die Tastatur gleich dazu
                        z.fokus = !kern::thema::oldschool();
                        if z.fokus {
                            sys::textfeld_angetippt();
                            zeichnen(&mut z);
                            feld_melden(&z);
                        } else {
                            sys::textfeld_fokus(false);
                        }
                    }
                    K_LOESCHEN if z.name.is_some() && !z.nur_lesen && !z.bestaetigt(K_LOESCHEN) => {
                        z.nachfragen(K_LOESCHEN);
                        let alt = kern::thema::oldschool();
                        z.status = Some((if alt { t("Tap Delete again to delete the note", "Nochmal Löschen tippen zum Löschen") } else { t("Tap again to delete", "Zum Löschen nochmals tippen") }.into(), false));
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    K_LOESCHEN if z.name.is_some() && !z.nur_lesen => {
                        z.verwerfen = None;
                        loeschen(&mut z);
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    K_SPEICHERN if z.nur_lesen => {
                        z.status = Some((t("This note is read only", "Diese Notiz ist nur zum Lesen").into(), false));
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    K_SPEICHERN => {
                        z.verwerfen = None;
                        if selbst(&z) {
                            sichern(&mut z);
                        } else if z.geaendert || !z.modus.get() || kern::thema::oldschool() {
                            // (der Haken schreibt nichts Unverändertes)
                            speichern(&mut z);
                        }
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    // (rechte Taste: langer Druck)
                    K_TEXT if k & 2 != 0 && langer_druck(&mut z) => {}
                    // (keine Tastatur, die nichts schreibt)
                    K_TEXT if z.nur_lesen => {}
                    K_TEXT => {
                        z.verwerfen = None;
                        auffrischen(&mut z);
                        // Die Schreibmarke kommt dorthin, wo der Finger war
                        let p = sys::maus(1);
                        z.marke = z.stelle_bei((p >> 16) as u16 as i16 as i32, p as u16 as i16 as i32);
                        // Tastatur auf, ohne den Text zu verdecken (auch
                        // nach „Weg“ wieder)
                        sys::textfeld_angetippt();
                        z.fokus = true;
                        zeichnen(&mut z);
                        feld_melden(&z);
                    }
                    K_EINTRAG.. => {
                        z.verwerfen = None;
                        let mut offen = false;
                        if let Some((o, n)) = eintrag {
                            let vorher = core::mem::replace(&mut z.ordner, o.to_string());
                            offen = oeffnen(&mut z, &n);
                            if !offen {
                                z.ordner = vorher;
                                // (inzwischen fort?)
                                liste_neu(&mut z);
                            }
                        }
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                        // länger gehalten: Menü wie bei Dateien und Bildern
                        if k & 2 != 0 && offen && !z.nur_lesen {
                            zeichnen(&mut z);
                            let m = sys::maus(0);
                            if kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &[t("Delete", "Löschen")]).is_some() {
                                loeschen(&mut z);
                            }
                        }
                    }
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 if z.wahl().is_some() && sys::maus(3) & 0x101 != 0 && im_text(&z) => {
                finger(&mut z);
                zeichnen(&mut z);
                if z.fokus {
                    feld_melden(&z);
                }
            }
            6 => {
                let alt = kern::thema::oldschool();
                if !z.modus.get() && !alt {
                    mit_liste(&mut z, |r, lauf, malen| r.auftraege(lauf, malen));
                }
                mit_text(&mut z, |r, lauf, malen| r.auftraege(lauf, malen));
                let px = sys::rollen().1;
                if sys::wisch_x() >= mass().text.0 - 6 || z.modus.get() {
                    // über dem Text: ihn rollen (ohne Schreibmarke)
                    if core::mem::take(&mut z.tippt) {
                        text_zeichnen(&mut z);
                    }
                    mit_text(&mut z, |r, lauf, malen| r.schieben(px, lauf, malen));
                } else if !alt {
                    mit_liste(&mut z, |r, lauf, malen| r.schieben(px, lauf, malen));
                } else {
                    // Wischen blättert die Liste (mehr Notizen als Zeilen)
                    z.listenweg += px;
                    let (zh, halb) = (mass().zeile, mass().zeile / 2);
                    let s = z.listenweg / halb;
                    z.listenweg -= s * halb;
                    if z.liste.schieben(s * zh, z.notizen.len() as i32 * zh, liste_sicht().3) {
                        zeichnen(&mut z);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Über dem Text (die Zeile fasst rund 50 Zeichen).
pub fn ungespeichert(c: u32) -> String {
    // (nicht gefunden heisst hier: Der Speicher ist weg; kürzer als im
    // Dateimanager, sonst fehlt das Ende)
    let grund = if matches!(c, datei::NICHT_GEFUNDEN | datei::GERAET) { t("insert the card, then restart", "Karte einstecken, neu starten") } else { dateimanager::fehlertext(c) };
    format!("{} {grund}", t("Not saved:", "Nicht gespeichert:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_folgt_der_ersten_zeile() {
        for (name, zeile, ja) in [("Ein.txt", "Ein.txt", true), ("Ein 2.txt", "Ein.txt", true), ("Ein.txt", "Einkauf.txt", false), ("Einkauf.txt", "Ein.txt", false), ("Ein (Copy).txt", "Ein.txt", false), ("Ein 2b.txt", "Ein.txt", false), ("Ein.md", "Ein.txt", false)] {
            assert_eq!(benannt(name, zeile), ja, "{name} {zeile}");
        }
    }

    #[test]
    fn kodierung_und_zeilenenden() {
        assert_eq!(text_aus_bytes("Grüsse\r\nZeile".into()), ("Grüsse\r\nZeile".to_string(), Gelesen::Ganz));
        // „ä“ in Windows-1252 (0xE4) ist kein UTF-8: nur lesen, aber lesbar
        let fremd = |d: &[u8], soll: &str| assert_eq!(text_aus_bytes(d.to_vec()), (soll.to_string(), Gelesen::KeinUtf8));
        fremd(b"K\xE4se \x96 5 \x80", "Käse – 5 €");
        fremd(b"\xFF\xFEK\0\xE4\0", "Kä");
        // beschädigtes UTF-8 bleibt sonst, wie es ist; abgeschnittenes auch
        fremd(b"K\xC3\xA4se \xE4!", "Käse \u{FFFD}!");
        fremd(b"K\xC3", "K\u{FFFD}");
        let text: Vec<char> = "a\nb\n".chars().collect();
        assert_eq!(inhalt(&text, true), "a\r\nb\r\n");
        assert_eq!(inhalt(&text, false), "a\nb\n");
        let k = |n: &str, t: &str| kurzform(n, t);
        assert_eq!(k("Einkauf.txt", "Einkauf\n\n Milch\nBrot"), ("Einkauf".into(), "Milch".into()));
        assert_eq!(k("Einkauf.txt", "Milch\nBrot"), ("Einkauf".into(), "Milch".into()));
        assert_eq!(k("Nur Titel.txt", "Nur Titel\n"), ("Nur Titel".into(), String::new()));
        assert_eq!(k("Zweite Notiz mit einem.txt", "Zweite Notiz mit einem sehr langen Satz"), ("Zweite Notiz mit einem".into(), "sehr langen Satz".into()));
        assert_eq!(k("Den Schlüssel bitte beim.txt", "Den Schlüssel bitte beim Nachbarn abgeben"), ("Den Schlüssel bitte beim".into(), "Nachbarn abgeben".into()));
        for (text, name) in [("\n  Titel?\nText", "Titel_.txt"), ("Zweite Notiz mit einem sehr langen Satz", "Zweite Notiz mit einem.txt")] {
            assert_eq!(name_aus_text(&text.chars().collect::<Vec<_>>()), name);
        }
        assert_eq!(bytes(&"aä€".chars().collect::<Vec<_>>()), 1 + 2 + 3);
    }
}
