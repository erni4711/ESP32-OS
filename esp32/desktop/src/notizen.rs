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
//! setzt die Schreibmarke dorthin, Wischen rollt ihn (Z97).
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
use kern::{datei, sys};

// Fenster (Arbeitsbereich-Koordinaten)
pub const FX: i32 = 20;
pub const FY: i32 = 4;
pub const FW: i32 = 600;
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
static MASS_ALT: Mass = Mass { liste: (6, 50, 150), zeile: 42, text: (164, 50, 424, 172), tipp: (164, 4, 424, 66), rand: (6, 4) };
static MASS_NEU: Mass = Mass { liste: (4, 46, 172), zeile: 50, text: (186, 46, 402, 204), tipp: (4, 3, 536, 68), rand: (14, 8) };

fn mass() -> &'static Mass {
    if kern::thema::oldschool() { &MASS_ALT } else { &MASS_NEU }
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
    /// Z141: der eigene Ordner für Notizen (speichert von selbst)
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
    geaendert: bool,
    /// Meldung und ob es gut ging
    status: Option<(String, bool)>,
    /// Tastatur offen: die Zeile der Schreibmarke steht oben (die Tastatur
    /// liegt direkt darunter und ist höher als der Platz darunter)
    fokus: bool,
    /// erste sichtbare Notiz der Liste (Wischen blättert)
    oben: usize,
    /// Datei zu gross oder kein UTF-8: nur lesen
    nur_lesen: bool,
    /// Datei hatte Windows-Zeilenenden (CRLF): beim Speichern wieder so
    crlf: bool,
    /// Ungespeichertes verwerfen: erst beim zweiten Antippen desselben Knopfs
    verwerfen: Option<u32>,
    /// zuletzt gezeichnet im Schreibmodus? (Ein- und Ausblenden der Tastatur
    /// – „Weg“, Taskleiste – meldet sich nicht beim Programm.)
    modus: std::cell::Cell<bool>,
    gezeichnet: std::cell::Cell<bool>,
    /// Z97: Schrift und Umbruch, und wie weit der Text gerollt ist
    satz: Satz,
    lauf: Bildlauf,
    /// Tasten kamen ohne Tipp ins Feld (Fernbedienung): Marke zeigen
    tippt: bool,
    /// Weg des Fingers über der Liste, der noch keine Zeile ergab
    listenweg: i32,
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

/// Standardordner: eigener Ordner auf der SD-Karte, sonst intern.
fn standard_ordner() -> String {
    if dateimanager::art("/sd0/1/ESP32-OS") == Some(true) {
        "/sd0/1/ESP32-OS/Notizen".into()
    } else {
        "/rd/1/Notizen".into()
    }
}

/// Erste Notiz im Standardordner (fürs Widget, solange keine offen war).
pub(crate) fn erste() -> Option<String> {
    let o = standard_ordner();
    notizen_lesen(&o).first().map(|n| verbinden(&o, &n.name))
}

/// Anfang einer Notiz, höchstens `max` Byte (fürs Widget).
pub(crate) fn anfang(pfad: &str, max: usize) -> Option<String> {
    let mut v = vec![0u8; max];
    let (c, n) = datei::lesen(pfad, 0, &mut v);
    v.truncate(n as usize);
    (c == datei::OK || c == datei::EOF).then(|| String::from_utf8_lossy(&v).into_owned())
}

/// Notizen des Ordners (`*.txt`, nach Namen).
fn notizen_lesen(ordner: &str) -> Vec<Notiz> {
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
            v.into_iter().filter(|e| !e.ordner && e.name.to_lowercase().ends_with(".txt")).map(|e| Notiz { name: e.name, datum: e.datum, stand: (e.zeit, e.groesse), kurz: None }).collect()
        })
        .unwrap_or_default()
}

/// Liste neu lesen; was von den anderen Notizen schon bekannt ist, bleibt.
fn liste_neu(z: &mut Zustand) {
    let alt = core::mem::replace(&mut z.notizen, notizen_lesen(&z.ordner));
    for n in &mut z.notizen {
        if z.name.as_ref() != Some(&n.name) {
            n.kurz = alt.iter().find(|a| a.name == n.name && (a.datum, a.stand) == (n.datum, n.stand)).and_then(|a| a.kurz.clone());
        }
    }
    z.oben = z.oben.min(z.notizen.len().saturating_sub(LISTE_ZEILEN));
}

/// Z158: So weit blättern, dass die geöffnete Notiz in der Liste zu sehen ist.
fn liste_zeigen(z: &mut Zustand) {
    if let Some(i) = z.notizen.iter().position(|n| z.name.as_ref() == Some(&n.name)).filter(|_| !kern::thema::oldschool()) {
        z.oben = z.oben.clamp((i + 1).saturating_sub(LISTE_ZEILEN), i);
    }
}

/// Anfang der sichtbaren Notizen lesen (erst nach dem Zeichnen: das Fenster
/// steht sofort da); true = es kam etwas dazu.
fn kurz_lesen(z: &mut Zustand) -> bool {
    let mut neu = false;
    for n in z.notizen.iter_mut().skip(z.oben).take(LISTE_ZEILEN).filter(|n| n.kurz.is_none()) {
        let inhalt = anfang(&verbinden(&z.ordner, &n.name), 256).unwrap_or_default();
        n.kurz = Some(kurzform(&n.name, &inhalt));
        neu = true;
    }
    neu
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
    /// kein gültiges UTF-8 (z. B. Windows-1252): Ersatzzeichen beim Lesen,
    /// Speichern würde die Datei verändern
    KeinUtf8,
}

/// Datei ganz lesen (UTF-8, Fehler ersetzt).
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
            return Some((String::from_utf8_lossy(&v).into_owned(), Gelesen::Abgeschnitten));
        }
    }
    Some(text_aus_bytes(v))
}

fn text_aus_bytes(v: Vec<u8>) -> (String, Gelesen) {
    match String::from_utf8(v) {
        Ok(s) => (s, Gelesen::Ganz),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), Gelesen::KeinUtf8),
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

/// Name aus der ersten Zeile: höchstens 24 Zeichen, nur unbedenkliche.
fn name_aus_text(text: &[char]) -> String {
    let erste: String = text.iter().skip_while(|c| c.is_whitespace()).take_while(|&&c| c != '\n').collect();
    let mut n: String = erste
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
        .take(24)
        .collect::<String>()
        .trim()
        .to_string();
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
    fn zeilen(&self) -> Vec<usize> {
        let ((_, _, w, _), (rx, _)) = lage(self);
        self.satz.zeilen(&self.text, w - 2 * rx)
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
}

/// Länge des zuletzt gezeichneten Textes (für Tests).
static ZEICHEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub fn zeichen_zuletzt() -> u32 {
    ZEICHEN.load(core::sync::atomic::Ordering::Relaxed)
}

fn zeichnen(z: &mut Zustand) {
    z.satz_pruefen(None);
    if z.fokus || z.tippt {
        z.marke_zeigen();
    } else {
        // (nach dem Ausblenden der Tastatur ist mehr Platz)
        z.rollen(0);
    }
    let z = &*z;
    sys::neuzeichnen(1);
    let titel = titel(z);
    sys::fenster_fuellend((FX, FY, FW, FH), ui::fenstergrund(0xF2F0EA), &titel);
    // Funktion 0 setzt den Titel nur beim Anlegen (71.1 danach)
    sys::titel(&titel);
    ui::seite();
    let tipp = schreibmodus(z);
    z.modus.set(tipp);
    if kern::thema::oldschool() {
        alt_zeichnen(z, tipp);
    } else if tipp {
        // Fertig: Tastatur zu; eigene Notizen speichern sich dabei
        ui::knopf_mit(K_SPEICHERN, (546, 3, 44, 68), Art::Haupt, Some(Zeichen::Haken), "");
    } else {
        kopf_zeichnen(z);
        liste_zeichnen(z);
        ui::ziel(K_NEU, (134, 0, 44, 44));
        let (x, y, w) = mass().liste;
        for i in (z.oben..z.notizen.len()).take(LISTE_ZEILEN) {
            ui::ziel(K_EINTRAG + i as u32, (x, y + (i - z.oben) as i32 * mass().zeile, w, mass().zeile - 1));
        }
    }
    // Textbereich (als Knopf: Antippen öffnet die Tastatur)
    ui::ziel(K_TEXT, lage(z).0);
    text_zeichnen(z);
    z.gezeichnet.set(true);
    sys::neuzeichnen(2);
}

/// Titel des Fensters.
fn titel(z: &Zustand) -> String {
    let stern = if z.geaendert && !selbst(z) { " *" } else { "" };
    if kern::thema::oldschool() {
        let name = z.name.as_deref().unwrap_or(t("New note", "Neue Notiz"));
        return format!("{} - {name}{stern}", t("Notes", "Notizen"));
    }
    let name = z.name.as_deref().map_or(t("New note", "Neue Notiz"), |n| n.strip_suffix(".txt").unwrap_or(n));
    format!("{name}{stern}")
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
        let scharf = z.verwerfen == Some(K_LOESCHEN);
        ui::knopf(K_LOESCHEN, lage(LOESCHEN), if scharf { Art::Gefahr } else { Art::Normal }, t("Delete", "Löschen"));
    }
    let ((x, y, w), zh) = (mass().liste, mass().zeile);
    sys::malen(|m| {
        for (i, n) in z.notizen.iter().enumerate().skip(z.oben).take(LISTE_ZEILEN) {
            // je Notiz ein weisser Knopf, die offene blau getönt
            let l = (x, y + (i - z.oben) as i32 * zh, w, zh - 2);
            ui::alt_knopf(m, l, if z.name.as_ref() == Some(&n.name) { 0xCFE0F5 } else { 0xFFFFFF });
            ui::z_text(m, l.0 + 8, l.1 + l.3 / 2, l.2 - 12, Schrift::Text, n.name.trim_end_matches(".txt"), kern::thema::alt(0x202020));
        }
        if z.notizen.is_empty() {
            ui::z_text(m, x + 4, y + 14, w, Schrift::Text, t("(no notes)", "(keine Notizen)"), ui::farben().text3);
        }
    });
    for i in (z.oben..z.notizen.len()).take(LISTE_ZEILEN) {
        ui::ziel(K_EINTRAG + i as u32, (x, y + (i - z.oben) as i32 * zh, w, zh - 1));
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
        let scharf = z.verwerfen == Some(K_LOESCHEN);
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
    let datum = z.notizen.iter().find(|n| Some(&n.name) == z.name.as_ref()).map(|n| n.datum).filter(|d| d.2 != 0);
    let text = match datum {
        Some((tag, monat, jahr)) => format!("{} {tag:02}.{monat:02}.{jahr}", t("Changed on", "Geändert am")),
        None if selbst(z) => t("Saves by itself", "Speichert von selbst").to_string(),
        None => return,
    };
    ui::text(x + 14, 22, rechts - x - 20, Schrift::Klein, &text, ui::farben().text2);
}

/// Karte links: Überschrift, Plus und die Notizen mit dem Anfang ihres Textes.
fn liste_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let ((x, y, w), zh) = (mass().liste, mass().zeile);
    let karte = (x - 2, 0, w + 4, y + LISTE_ZEILEN as i32 * zh + 4);
    let hoch = LISTE_ZEILEN as i32 * zh;
    let k = kern::glas::desktop();
    sys::neuzeichnen(3);
    ui::grund(karte);
    sys::malen(|m| {
        let schirm = (m.schirm.0 + m.ox, m.schirm.1 + m.oy);
        ui::z_glas(m, karte, 16, &f.seite, k.as_deref(), schirm, false);
        let breit = ui::z_text(m, x + 12, 23, 90, Schrift::TextFett, t("Notes", "Notizen"), f.text);
        if !z.notizen.is_empty() {
            ui::z_text(m, x + 12 + breit + 7, 23, 30, Schrift::Klein, &z.notizen.len().to_string(), f.text2);
        }
        ui::z_rund(m, f, x + w - 20, 23, 15, Zeichen::Plus);
        for (i, n) in z.notizen.iter().enumerate().skip(z.oben).take(LISTE_ZEILEN) {
            let y = y + (i - z.oben) as i32 * zh;
            let gewaehlt = z.name.as_ref() == Some(&n.name);
            if gewaehlt {
                ui::z_auswahl(m, (x + 2, y, w - 4, zh - 2));
            }
            let (titel, zeile) = n.kurz.as_ref().map_or((n.name.trim_end_matches(".txt"), ""), |(a, b)| (a, b));
            ui::z_text(m, x + 12, y + 16, w - 24, if gewaehlt { Schrift::TextFett } else { Schrift::Text }, titel, f.text);
            let (tag, monat, jahr) = n.datum;
            let datum = if n.kurz.is_some() && zeile.is_empty() && jahr != 0 { format!("{tag:02}.{monat:02}.{jahr}") } else { String::new() };
            ui::z_text(m, x + 12, y + 34, w - 24, Schrift::Klein, if zeile.is_empty() { &datum } else { zeile }, f.text2);
        }
        if z.notizen.is_empty() {
            ui::z_zeichen(m, x + w / 2, y + hoch / 2 - 26, 24, Zeichen::Stift, f.text3);
            ui::z_mitte(m, x, y + hoch / 2, w, Schrift::Klein, t("No notes yet", "Noch keine Notizen"), f.text2);
        }
        ui::z_bildlauf(m, f, (x + w - 3, y + 6, 3, hoch - 12), z.notizen.len() as i32, LISTE_ZEILEN as i32, z.oben as i32);
    });
    sys::neuzeichnen(2);
}

/// Q1: nur der Textbereich (beim Tippen – vorher zeichnete jeder
/// Tastendruck das ganze Fenster neu: am Board 174 725 px je Bild, 15,9
/// Bilder/s bei schnellem Tippen).
fn text_zeichnen(z: &Zustand) {
    ZEICHEN.store(z.text.len() as u32, core::sync::atomic::Ordering::Relaxed);
    let ((tx, ty, tw, th), (rx, ry)) = lage(z);
    let f = ui::farben();
    let alt = kern::thema::oldschool();
    sys::neuzeichnen(3);
    ui::grund((tx, ty, tw, th));
    let glas = kern::glas::desktop().is_some();
    sys::malen(|m| {
        if alt {
            ui::z_schleier(m, (tx, ty, tw, th), 12, (f.flaeche, 256));
        } else if glas {
            ui::z_karte(m, f, (tx, ty, tw, th));
        } else {
            // ohne Glas wäre die Karte weiss auf weiss: mit Rand
            ui::z_glas(m, (tx, ty, tw, th), 16, &f.seite, None, (0, 0), false);
        }
    });
    if z.text.is_empty() && !z.fokus && !alt {
        ui::text(tx + rx, ty + ry + 10, tw - 2 * rx, Schrift::Text, t("Tap here to write", "Hier tippen zum Schreiben"), f.text3);
    }
    let zeilen = z.zeilen();
    let marke_zeile = zeile_von(&zeilen, z.marke);
    let (zh, sicht) = (z.satz.zeile(), th - 2 * ry);
    // (beim Schreiben ist jede Zeile ganz zu lesen)
    let schreibt = z.fokus || z.tippt;
    let kanten = ui::Kanten::merken((tx, ty + ry, tw, sicht), if schreibt { 0 } else { z.lauf.oben }, if schreibt { 0 } else { zeilen.len() as i32 * zh });
    sys::malbereich(Some((tx, ty + ry, tw, sicht)));
    for (j, y) in z.lauf.zeilen(zeilen.len(), zh, sicht) {
        let (a, ende) = (zeilen[j], zeilen.get(j + 1).copied().unwrap_or(z.text.len()));
        let s: String = z.text[a..ende].iter().filter(|&&c| c != '\n').collect();
        let y = ty + ry + y;
        // (die Marke steht nur, wo getippt wird; früher stand sie immer da)
        let marke = (j == marke_zeile && (z.fokus || z.tippt || alt)).then(|| z.satz.weite(&z.text, a, z.marke));
        sys::malen(|m| {
            z.satz.malen(m, tx + rx, y, &s, f.text);
            if let Some(x) = marke {
                m.fuellen565(tx + rx + x, y + 1, 2, zh - 2, kern::grafik::zu565(if alt { 0xC03020 } else { kern::thema::akzent() }));
            }
        });
    }
    kanten.malen();
    sys::malen(|m| ui::z_bildlauf(m, f, (tx + tw - 5, ty + 8, 3, th - 16), zeilen.len() as i32 * zh, sicht, z.lauf.oben));
    sys::malbereich(None);
    sys::neuzeichnen(2);
}

fn oeffnen(z: &mut Zustand, name: &str) {
    match datei_lesen(&verbinden(&z.ordner, name)) {
        Some((s, gelesen)) => {
            z.crlf = s.contains("\r\n");
            z.text = s.chars().filter(|&c| c != '\r').collect();
            z.marke = z.text.len();
            (z.satz, z.lauf, z.tippt) = (Satz::fuer(&z.text), Bildlauf::default(), false);
            if z.ordner == standard_ordner() && name.to_lowercase().ends_with(".txt") {
                crate::notizkachel::benutzt(&verbinden(&z.ordner, name));
            }
            z.name = Some(name.into());
            z.folgt = benannt(name, &name_aus_text(&z.text));
            liste_zeigen(z);
            z.datei = (datei_stand(&verbinden(&z.ordner, name)), pruefsumme(&s));
            z.geaendert = false;
            z.nur_lesen = gelesen != Gelesen::Ganz;
            z.status = match gelesen {
                Gelesen::Ganz => None,
                Gelesen::Abgeschnitten => Some((t("File too large (over 64 KB) - read only", "Datei zu gross (über 64 KB) - nur lesen").to_string(), false)),
                Gelesen::KeinUtf8 => Some((t("Not UTF-8 text - read only", "Kein UTF-8-Text - nur lesen").to_string(), false)),
            };
        }
        None => z.status = Some((format!("{} {name}", t("Cannot open", "Nicht zu öffnen:")), false)),
    }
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
    let r = match dateimanager::papierkorb_von(&pfad) {
        Some(korb) => dateimanager::in_papierkorb(&pfad, &korb).map(|_| ()),
        None => dateimanager::loeschen(&pfad),
    };
    match r {
        Ok(()) => {
            sys::debug_text(&format!("Notizen: gelöscht {pfad}"));
            crate::notizkachel::geaendert();
            z.name = None;
            z.text.clear();
            z.marke = 0;
            z.geaendert = false;
            z.crlf = false;
            liste_neu(z);
            z.status = Some((format!("{} {name}", t("Deleted:", "Gelöscht:")), true));
        }
        Err(c) => z.status = Some((format!("{} ({})", t("Delete failed", "Löschen fehlgeschlagen"), dateimanager::fehlertext(c)), false)),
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
    if dateimanager::art(&z.ordner).is_none() && datei::ordner_erstellen(&z.ordner) != datei::OK {
        z.status = Some((format!("{} {}", t("Cannot create folder", "Ordner nicht anlegbar:"), z.ordner), false));
        return;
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
        z.status = Some((format!("{} ({})", t("Save failed", "Speichern fehlgeschlagen"), dateimanager::fehlertext(c)), false));
        return;
    }
    let name = if z.folgt && selbst(z) { nachbenennen(&z.ordner, name, &z.text) } else { name };
    let pfad = verbinden(&z.ordner, &name);
    sys::debug_text(&format!("Notizen: gespeichert {pfad} ({} Byte)", inhalt.len()));
    if z.ordner == standard_ordner() {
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
                if z.marke > 0 {
                    z.marke -= 1;
                    z.text.remove(z.marke);
                    z.geaendert = true;
                }
                return true;
            }
            13 => Some('\n'),
            0xB0 => {
                z.marke = z.marke.saturating_sub(1);
                return true;
            }
            0xB3 => {
                z.marke = (z.marke + 1).min(z.text.len());
                return true;
            }
            // übrige Sondertasten (hoch/runter, Pos1/Ende, Entf …) sind
            // keine Zeichen
            0xB1..=0xB9 => return false,
            c if c >= 32 => char::from_u32(kern::schrift::cp866_zu_uni(c as u8)),
            _ => None,
        }
    };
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
    let mut z = Zustand { notizen: notizen_lesen(&ordner), eigen: ordner.trim_end_matches('/') == standard_ordner(), getippt: 0, datei: ([0; 16], 0), gewarnt: false, gezeichnet: std::cell::Cell::new(false), ordner, name: None, folgt: false, text: Vec::new(), marke: 0, geaendert: false, status: None, fokus: false, oben: 0, nur_lesen: false, crlf: false, verwerfen: None, modus: std::cell::Cell::new(false), satz: Satz::fuer(&[]), lauf: Bildlauf::default(), tippt: false, listenweg: 0 };
    // Ereignisse: Neuzeichnen, Tasten, Knöpfe, Maus (Wischen = Scrollen)
    sys::maske(0x27);
    if let Some(n) = datei_name {
        oeffnen(&mut z, &n);
    }
    sys::debug_text(&format!("Notizen: Ordner {}, {} Notizen", z.ordner, z.notizen.len()));
    loop {
        // Mit Textfokus alle 0,2 s nachsehen, ob die Tastatur noch so steht
        // wie gezeichnet (Schreibmodus an/aus)
        if z.gezeichnet.get() && !z.modus.get() && !kern::thema::oldschool() && kurz_lesen(&mut z) {
            liste_zeichnen(&z);
        }
        let offen = z.geaendert && !z.nur_lesen && selbst(&z);
        let e = if z.fokus || offen { sys::warte_ereignis_max(20) } else { sys::warte_ereignis() };
        // Tastatur zu (auch „Weg“, Taskleiste, ein anderes Feld): speichern
        if z.modus.get() && !schreibmodus(&z) {
            sichern(&mut z);
        }
        match e {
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
                let vorher = (z.geaendert, z.status.clone());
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
                    if vorher == (z.geaendert, z.status.clone()) && schreibmodus(&z) == z.modus.get() {
                        {
                            z.marke_zeigen();
                            text_zeichnen(&z);
                        }
                    } else {
                        zeichnen(&mut z);
                    }
                    feld_melden(&z);
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                // (vor dem Speichern merken: Es ordnet die Liste neu)
                let eintrag = id.checked_sub(K_EINTRAG).and_then(|i| z.notizen.get(i as usize)).map(|n| n.name.clone());
                if id == 1 || id == K_NEU || id >= K_EINTRAG {
                    // (geht es nicht, folgt die Warnung wie bei fremden Dateien)
                    sichern(&mut z);
                }
                match id {
                    1 if z.geaendert && !z.nur_lesen && z.verwerfen != Some(1) => {
                        // Schliessen verwirft Ungespeichertes erst beim zweiten Tipp
                        z.verwerfen = Some(1);
                        z.status = Some((t("Not saved - tap X again to close", "Nicht gespeichert - nochmal X zum Schliessen").into(), false));
                        // Tastatur zu, sonst verdeckt sie die Warnung
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    1 => {
                        sys::textfeld_fokus(false);
                        return;
                    }
                    K_NEU | K_EINTRAG.. if z.geaendert && !z.nur_lesen && z.verwerfen != Some(id) => {
                        // Ungespeichertes nicht stillschweigend verwerfen
                        z.verwerfen = Some(id);
                        z.status = Some((t("Not saved - tap again to discard", "Nicht gespeichert - nochmal tippen zum Verwerfen").into(), false));
                        // Tastatur zu, sonst verdeckt sie die Warnung
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    K_NEU => {
                        z.verwerfen = None;
                        z.nur_lesen = false;
                        z.crlf = false;
                        z.name = None;
                        z.text.clear();
                        z.marke = 0;
                        (z.satz, z.lauf, z.tippt) = (Satz::fuer(&[]), Bildlauf::default(), false);
                        z.geaendert = false;
                        z.status = None;
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    K_LOESCHEN if z.name.is_some() && !z.nur_lesen && z.verwerfen != Some(K_LOESCHEN) => {
                        z.verwerfen = Some(K_LOESCHEN);
                        let alt = kern::thema::oldschool();
                        z.status = Some((if alt { t("Tap Delete again to delete the note", "Nochmal Löschen tippen zum Löschen") } else { t("Tap again to delete", "Zum Löschen nochmal tippen") }.into(), false));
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
                        z.status = Some((t("File too large (over 64 KB) - read only", "Datei zu gross (über 64 KB) - nur lesen").into(), false));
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
                        if let Some(n) = eintrag {
                            oeffnen(&mut z, &n);
                        }
                        sys::textfeld_fokus(false);
                        z.fokus = false;
                    }
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                let px = sys::rollen().1;
                if (sys::maus(1) >> 16) as u16 as i16 as i32 >= mass().text.0 - 6 || z.modus.get() {
                    // über dem Text: ihn rollen
                    z.tippt = false;
                    if z.rollen(px) {
                        text_zeichnen(&z);
                    }
                    continue;
                }
                // Wischen blättert die Liste (mehr Notizen als Zeilen)
                z.listenweg += px;
                let halb = mass().zeile / 2;
                let s = z.listenweg / halb;
                z.listenweg -= s * halb;
                let max = z.notizen.len().saturating_sub(LISTE_ZEILEN);
                let neu = (z.oben as i32 + s).clamp(0, max as i32) as usize;
                if neu != z.oben {
                    z.oben = neu;
                    zeichnen(&mut z);
                }
            }
            _ => {}
        }
    }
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
        // „ä“ in Windows-1252 (0xE4) ist kein UTF-8: nur lesen
        let (s, g) = text_aus_bytes(b"K\xE4se".to_vec());
        assert_eq!((s.as_str(), g), ("K\u{FFFD}se", Gelesen::KeinUtf8));
        let text: Vec<char> = "a\nb\n".chars().collect();
        assert_eq!(inhalt(&text, true), "a\r\nb\r\n");
        assert_eq!(inhalt(&text, false), "a\nb\n");
        let k = |n: &str, t: &str| kurzform(n, t);
        assert_eq!(k("Einkauf.txt", "Einkauf\n\n Milch\nBrot"), ("Einkauf".into(), "Milch".into()));
        assert_eq!(k("Einkauf.txt", "Milch\nBrot"), ("Einkauf".into(), "Milch".into()));
        assert_eq!(k("Nur Titel.txt", "Nur Titel\n"), ("Nur Titel".into(), String::new()));
        assert_eq!(k("Den Schlüssel bitte beim.txt", "Den Schlüssel bitte beim Nachbarn abgeben"), ("Den Schlüssel bitte beim".into(), "Nachbarn abgeben".into()));
        assert_eq!(name_aus_text(&"\n  Titel?\nText".chars().collect::<Vec<_>>()), "Titel_.txt");
        assert_eq!(bytes(&"aä€".chars().collect::<Vec<_>>()), 1 + 2 + 3);
    }
}
