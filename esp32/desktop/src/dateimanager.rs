//! Dateimanager (P1) – nativ im KolibriOS-Stil (Vorbild Eolite; KolibriOS
//! hat keinen Dateimanager in C: KFM/KFar sind FASM, Eolite ist C--).
//!
//! Touch: links die Geräte (SD-Karte, interner Speicher) mit dem freien
//! Platz, rechts die Liste zum Wischen. Tippen auf einen Ordner öffnet ihn,
//! auf eine Datei öffnet sie mit dem zugehörigen Programm. Der Knopf mit den
//! drei Punkten (oder langer Druck) zeigt das Menü eines Eintrags (Öffnen,
//! Kopieren, Ausschneiden, Umbenennen, Löschen); oben „Zurück“, „Neuer
//! Ordner“, „Einfügen“. Namen werden in einem Dialog mit Eingabefeld
//! eingegeben (Bildschirmtastatur öffnet sich).
//!
//! D4 Papierkorb: „Löschen“ verschiebt in den Papierkorb des Geräts (SD:
//! `ESP32-OS/Papierkorb` – auf der SD-Karte schreibt ESP32-OS nur in seinen
//! eigenen Ordner; intern: `Papierkorb`), der Herkunftspfad steht in der
//! Datei `.herkunft` im Papierkorb. Links unter den Geräten öffnet
//! „Papierkorb“ ihn; dort: Wiederherstellen, Endgültig löschen, Leeren.
//! Ohne Papierkorb (SD ohne Ordner ESP32-OS) wird wie bisher endgültig
//! gelöscht.
//! Jede Änderung schreibt die Dateiliste ins Systemprotokoll (`DM:`).
//! Z38: links unten steht der freie Speicher des Geräts (bei jedem Neulesen
//! bestimmt, nicht bei jedem Zeichnen).

use crate::kleinbild::{self, Listenbilder};
use crate::shell::{LEISTE_H, bild_auf, bildschirm, kontextmenue, symbol};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::{datei, sys};
use kolibri::boxlib::{EditBox, edit_box_draw, edit_box_key, edit_box_mouse, edit_box_set_text};
use kolibri::dekoder::Rgba;
use std::sync::{Arc, Mutex};

/// Zeilenhöhe der Liste (42 px ≈ 7,3 mm), Geräteleiste, Kopf und Liste.
pub const ZEILE: i32 = 42;
pub(crate) const SEITE: Lage = (2, 0, 158, 258);
const X: i32 = 172;
const B: i32 = 450;
const KOPF: i32 = 46;
/// Sicht der Dateiliste.
pub const LISTE: Lage = (X - 6, KOPF, B + 10, 258 - KOPF);
/// Lage der Liste im Stil „KolibriOS“ (gleich hoch).
const ALT_LISTE: Lage = (154, KOPF, 466, 258 - KOPF);
const BLOCK: usize = 32 * 1024;

pub const K_HOCH: u32 = 2;
pub const K_NEU: u32 = 3;
pub const K_EINFUEGEN: u32 = 4;
pub const K_KORB: u32 = 5;
pub const K_LEEREN: u32 = 6;
/// Name des Papierkorbs und der Herkunftsliste darin.
pub const KORB: &str = "Papierkorb";
const HERKUNFT: &str = ".herkunft";
pub const K_GERAET: u32 = 10;
pub const K_EINTRAG: u32 = 100;
/// Menü eines Eintrags (drei Punkte).
pub const K_MEHR: u32 = 100_000;

/// Eintrag eines Ordners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eintrag {
    pub name: String,
    pub ordner: bool,
    pub groesse: u64,
    /// geändert am (Tag, Monat, Jahr); 0 = unbekannt
    pub datum: (u8, u8, u16),
    /// … um (Sekunde, Minute, Stunde)
    pub zeit: (u8, u8, u8),
}

/// Ordner lesen (ohne „.“/„..“), Ordner zuerst, dann nach Namen.
pub fn lesen(pfad: &str) -> Result<Vec<Eintrag>, u32> {
    let mut v = Vec::new();
    let mut start = 0;
    loop {
        let mut b = vec![0u8; 32 + 64 * 560];
        let (c, n) = datei::ordner_lesen(pfad, start, 64, 3, &mut b);
        if c != datei::OK && c != datei::EOF {
            return Err(c);
        }
        for i in 0..n as usize {
            let o = 32 + i * 560;
            let attr = u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let mut g = [0u8; 8];
            g.copy_from_slice(&b[o + 32..o + 40]);
            let z = &b[o + 40..o + 560];
            let name = String::from_utf8_lossy(&z[..z.iter().position(|&c| c == 0).unwrap_or(0)]).into_owned();
            if name != "." && name != ".." && !name.is_empty() {
                v.push(Eintrag {
                    name,
                    ordner: attr & 0x10 != 0,
                    groesse: u64::from_le_bytes(g),
                    datum: (b[o + 28], b[o + 29], u16::from_le_bytes([b[o + 30], b[o + 31]])),
                    zeit: (b[o + 24], b[o + 25], b[o + 26]),
                });
            }
        }
        if c != datei::OK || n < 64 {
            break;
        }
        start += 64;
    }
    v.sort_by(|a, b| b.ordner.cmp(&a.ordner).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

pub(crate) fn verbinden(ordner: &str, name: &str) -> String {
    format!("{}/{}", ordner.trim_end_matches('/'), name)
}

pub(crate) fn eltern(p: &str) -> String {
    let t = datei::normalisieren(p, "/");
    format!("/{}", t[..t.len().saturating_sub(1)].join("/"))
}

pub(crate) fn name_von(p: &str) -> &str {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

/// Ist `p` eine Datei (Some(false)), ein Ordner (Some(true)) oder fehlt sie?
pub fn art(p: &str) -> Option<bool> {
    let mut b = [0u8; 40];
    (datei::info(p, &mut b) == datei::OK).then_some(b[0] & 0x10 != 0)
}

/// Einhängung, zu der `p` gehört (längstes Präfix, Gross/Klein egal).
fn einhaengung(p: &str) -> Option<String> {
    let t: Vec<String> = datei::normalisieren(p, "/").iter().map(|s| s.to_lowercase()).collect();
    datei::einhaengungen()
        .into_iter()
        .map(|(e, _)| e)
        .filter(|e| {
            let et: Vec<&str> = e.trim_matches('/').split('/').collect();
            t.len() >= et.len() && t[..et.len()].iter().zip(&et).all(|(a, b)| a == b)
        })
        .max_by_key(|e| e.len())
}

/// Freier Name im Ordner: „x.png“, sonst „x (Kopie).png“, „x (Kopie 2).png“ …
/// Höchstens 100 Versuche (ein Dateisystem ohne lange Namen bildet alle
/// Varianten auf denselben Kurznamen ab – dann `None` statt Endlosschleife).
pub fn freier_name(ordner: &str, name: &str) -> Option<String> {
    let kopie = t("Copy", "Kopie");
    frei(ordner, name, |stamm, n| if n == 1 { format!("{stamm} ({kopie})") } else { format!("{stamm} ({kopie} {n})") })
}

/// Für Neues, das keine Kopie ist: „x.txt“, sonst „x 2.txt“, „x 3.txt“ …
pub fn neuer_name(ordner: &str, name: &str) -> Option<String> {
    frei(ordner, name, |stamm, n| format!("{stamm} {}", n + 1))
}

fn frei(ordner: &str, name: &str, bauen: impl Fn(&str, u32) -> String) -> Option<String> {
    if art(&verbinden(ordner, name)).is_none() {
        return Some(name.to_string());
    }
    let (stamm, endung) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..=100).map(|n| bauen(stamm, n) + endung).find(|k| art(&verbinden(ordner, k)).is_none())
}

fn liegt_in(kind: &str, eltern: &str) -> bool {
    let k = datei::normalisieren(kind, "/").iter().map(|s| s.to_lowercase()).collect::<Vec<_>>();
    let e = datei::normalisieren(eltern, "/").iter().map(|s| s.to_lowercase()).collect::<Vec<_>>();
    k.len() >= e.len() && k[..e.len()] == e[..]
}

/// Datei oder Ordner (rekursiv) kopieren. Fehlercode wie Funktion 70.
/// Schlägt es fehl (Speicher voll, Lesefehler), wird das angefangene Ziel
/// wieder entfernt – sonst stünde eine abgeschnittene Datei oder ein halber
/// Ordner da, der wie eine echte Kopie aussieht.
pub fn kopieren(q: &str, z: &str) -> Result<(), u32> {
    let neu = art(z).is_none();
    let r = kopieren_roh(q, z);
    if r.is_err() && neu && art(z).is_some() {
        let _ = loeschen(z);
    }
    r
}

fn kopieren_roh(q: &str, z: &str) -> Result<(), u32> {
    match art(q) {
        None => Err(datei::NICHT_GEFUNDEN),
        Some(true) => {
            if liegt_in(z, q) {
                return Err(datei::VERWEIGERT);
            }
            let c = datei::ordner_erstellen(z);
            if c != datei::OK {
                return Err(c);
            }
            for e in lesen(q)? {
                kopieren(&verbinden(q, &e.name), &verbinden(z, &e.name))?;
            }
            Ok(())
        }
        Some(false) => {
            let mut buf = vec![0u8; BLOCK];
            let mut off = 0u64;
            loop {
                let (c, n) = datei::lesen(q, off, &mut buf);
                if c != datei::OK && c != datei::EOF {
                    return Err(c);
                }
                let (w, _) = if off == 0 {
                    datei::erstellen(z, &buf[..n as usize])
                } else {
                    datei::schreiben(z, off, &buf[..n as usize])
                };
                if w != datei::OK {
                    return Err(w);
                }
                off += u64::from(n);
                if c == datei::EOF || n == 0 {
                    return Ok(());
                }
            }
        }
    }
}

/// Datei oder Ordner (rekursiv) löschen.
pub fn loeschen(p: &str) -> Result<(), u32> {
    if art(p) == Some(true) {
        for e in lesen(p)? {
            loeschen(&verbinden(p, &e.name))?;
        }
    }
    match datei::loeschen(p) {
        datei::OK => Ok(()),
        c => Err(c),
    }
}

/// Datei anlegen oder ersetzen, ohne den alten Stand zu gefährden: erst die
/// neue daneben („…~“), dann die alte weg und umbenennen (FAT benennt nicht
/// über eine bestehende Datei). Reicht der Platz nicht, bleibt die alte.
/// Fällt mittendrin der Strom aus, liegt der neue Stand in „…~“.
pub fn ersetzen(p: &str, daten: &[u8]) -> u32 {
    let neu = art(p).is_none();
    let ziel = if neu { p.to_string() } else { format!("{p}~") };
    let (c, _) = datei::erstellen(&ziel, daten);
    if c != datei::OK {
        // kein halber Rest
        datei::loeschen(&ziel);
        return c;
    }
    if neu {
        return c;
    }
    let c = datei::loeschen(p);
    if c != datei::OK {
        datei::loeschen(&ziel);
        return c;
    }
    match datei::umbenennen(&ziel, name_von(p)) {
        // (schon da: Ein anderes Fenster hat es beim Lesen nachgeholt)
        c if c != datei::OK && art(p) != Some(false) => datei::erstellen(p, daten).0,
        _ => datei::OK,
    }
}

/// Verschieben: auf derselben Partition umbenennen, sonst kopieren + löschen.
pub fn verschieben(q: &str, z: &str) -> Result<(), u32> {
    if liegt_in(z, q) {
        return Err(datei::VERWEIGERT);
    }
    let (eq, ez) = (einhaengung(q), einhaengung(z));
    if let (Some(a), Some(b)) = (&eq, &ez)
        && a == b
    {
        // Ziel relativ zur Wurzel der Partition (Funktion 70.10, absolut)
        let rel = datei::normalisieren(z, "/")[a.trim_matches('/').split('/').count()..].join("/");
        if datei::umbenennen(q, &format!("/{rel}")) == datei::OK {
            return Ok(());
        }
    }
    kopieren(q, z)?;
    loeschen(q)
}

/// Fehlertext zu einem Code von Funktion 70.
/// D4: Papierkorb des Geräts, zu dem `p` gehört (None: SD-Karte ohne
/// Ordner ESP32-OS – dann gibt es keinen, gelöscht wird endgültig).
pub fn papierkorb_von(p: &str) -> Option<String> {
    let wurzel = format!("/{}", einhaengung(p)?.trim_matches('/'));
    if liegt_in(&wurzel, "/sd0/1") {
        let eigen = verbinden(&wurzel, "ESP32-OS");
        (art(&eigen) == Some(true)).then(|| verbinden(&eigen, KORB))
    } else {
        Some(verbinden(&wurzel, KORB))
    }
}

/// Liegt `p` im Papierkorb, oder enthält es ihn?
pub(crate) fn beim_korb(p: &str) -> bool {
    papierkorb_von(p).is_some_and(|k| beruehrt(p, &k))
}

pub(crate) fn beruehrt(p: &str, korb: &str) -> bool {
    liegt_in(p, korb) || liegt_in(korb, p)
}

/// Ist `p` selbst ein Papierkorb?
fn ist_korb(p: &str) -> bool {
    papierkorb_von(p).is_some_and(|k| liegt_in(p, &k) && liegt_in(&k, p))
}

/// Herkunftsliste (Name im Papierkorb, ursprünglicher Pfad) – ganz, in
/// Blöcken (vorher höchstens 64 KB: bei vielen Einträgen ging beim nächsten
/// Schreiben die Herkunft der übrigen verloren).
fn herkunft_lesen(korb: &str) -> Vec<(String, String)> {
    let pfad = verbinden(korb, HERKUNFT);
    let mut v = Vec::new();
    let mut buf = vec![0u8; BLOCK];
    loop {
        let (c, n) = datei::lesen(&pfad, v.len() as u64, &mut buf);
        if c != datei::OK && c != datei::EOF {
            break;
        }
        v.extend_from_slice(&buf[..n as usize]);
        if c == datei::EOF || n == 0 {
            break;
        }
    }
    String::from_utf8_lossy(&v)
        .lines()
        .filter_map(|z| z.split_once('\t').map(|(a, b)| (a.to_string(), b.to_string())))
        .collect()
}

fn herkunft_schreiben(korb: &str, liste: &[(String, String)]) -> Result<(), u32> {
    let text: String = liste.iter().map(|(n, p)| format!("{n}\t{p}\n")).collect();
    match datei::erstellen(&verbinden(korb, HERKUNFT), text.as_bytes()).0 {
        datei::OK => Ok(()),
        c => Err(c),
    }
}

/// Ordner samt fehlenden Elternordnern anlegen.
pub(crate) fn ordner_pfad_anlegen(p: &str) -> Result<(), u32> {
    if art(p) == Some(true) {
        return Ok(());
    }
    let e = eltern(p);
    if e != p && art(&e).is_none() {
        ordner_pfad_anlegen(&e)?;
    }
    match datei::ordner_erstellen(p) {
        datei::OK => Ok(()),
        c => Err(c),
    }
}

/// `p` in den Papierkorb `korb` verschieben (Name dort ggf. „(Kopie)“).
/// Liefert den Namen im Papierkorb.
pub fn in_papierkorb(p: &str, korb: &str) -> Result<String, u32> {
    ordner_pfad_anlegen(korb)?;
    // (eine Datei, die heisst wie die Herkunftsliste, würde sonst zu ihr)
    let name = name_von(p);
    let name = if name.eq_ignore_ascii_case(HERKUNFT) { &name[1..] } else { name };
    let name = freier_name(korb, name).ok_or(datei::VERWEIGERT)?;
    verschieben(p, &verbinden(korb, &name))?;
    let mut h = herkunft_lesen(korb);
    h.retain(|(n, _)| n != &name);
    h.push((name.clone(), p.to_string()));
    if let Err(c) = herkunft_schreiben(korb, &h) {
        // ohne Herkunft liesse sich der Eintrag nicht wiederherstellen:
        // zurück an den alten Ort, Löschen meldet den Fehler
        let _ = verschieben(&verbinden(korb, &name), p);
        return Err(c);
    }
    Ok(name)
}

/// Eintrag `name` aus dem Papierkorb an seinen alten Ort zurück (fehlende
/// Ordner werden angelegt, belegter Name → „(Kopie)“). Liefert den Pfad.
pub fn wiederherstellen(korb: &str, name: &str) -> Result<String, u32> {
    let mut h = herkunft_lesen(korb);
    let orig = h.iter().find(|(n, _)| n == name).map(|(_, p)| p.clone()).ok_or(datei::NICHT_GEFUNDEN)?;
    // Die Liste auf der Karte kann von irgendwo stammen: nie von dort in den
    // internen Speicher
    if liegt_in(&orig, "/sd0/1") != liegt_in(korb, "/sd0/1") {
        return Err(datei::VERWEIGERT);
    }
    let ordner = eltern(&orig);
    ordner_pfad_anlegen(&ordner)?;
    let ziel = verbinden(&ordner, &freier_name(&ordner, name_von(&orig)).ok_or(datei::VERWEIGERT)?);
    verschieben(&verbinden(korb, name), &ziel)?;
    h.retain(|(n, _)| n != name);
    herkunft_schreiben(korb, &h)?;
    Ok(ziel)
}

/// Eintrag endgültig löschen (und aus der Herkunftsliste nehmen).
pub fn endgueltig_loeschen(korb: &str, name: &str) -> Result<(), u32> {
    loeschen(&verbinden(korb, name))?;
    let mut h = herkunft_lesen(korb);
    h.retain(|(n, _)| n != name);
    herkunft_schreiben(korb, &h)
}

/// Papierkorb leeren: alle Einträge und die Herkunftsliste löschen.
pub fn papierkorb_leeren(korb: &str) -> Result<(), u32> {
    for e in lesen(korb)? {
        loeschen(&verbinden(korb, &e.name))?;
    }
    Ok(())
}

pub fn fehlertext(c: u32) -> &'static str {
    match c {
        datei::NICHT_UNTERSTUETZT => t("not supported", "nicht unterstützt"),
        datei::NICHT_GEFUNDEN => t("not found", "nicht gefunden"),
        datei::VOLL => t("storage full", "Speicher voll"),
        datei::FS_FEHLER => t("file system error", "Dateisystemfehler"),
        datei::VERWEIGERT => t("access denied", "Zugriff verweigert"),
        datei::GERAET => t("device error", "Gerätefehler"),
        _ => t("error", "Fehler"),
    }
}

/// Programm zum Öffnen einer Datei (nach Endung).
pub fn programm_fuer(name: &str) -> Option<&'static str> {
    let e = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match e.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" => Some("bildbetrachter"),
        "txt" | "ini" | "log" | "md" | "cfg" => Some("notizen"),
        "mp3" | "wav" | "mid" | "midi" | "ogg" | "oga" => Some("musik"),
        "pdf" => Some("pdfbetrachter"),
        _ => None,
    }
}

fn symbol_fuer(e: &Eintrag) -> usize {
    if e.ordner {
        return 45;
    }
    match programm_fuer(&e.name) {
        Some("bildbetrachter") => 70,
        Some("notizen") => 9,
        Some("musik") => 64,
        Some("pdfbetrachter") => 73,
        _ => 95,
    }
}

fn groesse_text(g: u64) -> String {
    match g {
        g if g < 1024 => format!("{g} B"),
        g if g < 1024 * 1024 => format!("{} KB", g.div_ceil(1024)),
        g => format!("{} MB", kern::sprache::zahl(g as f64 / (1024.0 * 1024.0), 1)),
    }
}

fn protokoll(pfad: &str, liste: &[Eintrag]) {
    let namen: Vec<String> = liste
        .iter()
        .map(|e| if e.ordner { format!("{}/", e.name) } else { format!("{} ({})", e.name, e.groesse) })
        .collect();
    sys::debug_text(&format!("DM: {pfad}: {}\n", namen.join(", ")));
}

// ------------------------------------------------------------ Dialoge

/// Läuft `f` in einem eigenen Faden (eigenes Fenster) und wartet darauf.
fn im_faden<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let erg: Arc<Mutex<Option<T>>> = Arc::new(Mutex::new(None));
    let e2 = erg.clone();
    let fertig = Arc::new(Mutex::new(false));
    let f2 = fertig.clone();
    if sys::faden(
        96,
        Box::new(move || {
            sys::rueckfrage();
            let r = f();
            *e2.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            *f2.lock().unwrap_or_else(|e| e.into_inner()) = true;
        }),
    ) < 0
    {
        return None;
    }
    while !*fertig.lock().unwrap_or_else(|e| e.into_inner()) {
        sys::warten(2);
    }
    erg.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Namen eingeben (Umbenennen, neuer Ordner). Feld und Knöpfe liegen in
/// einer Zeile oben, damit die Bildschirmtastatur sie nicht verdeckt;
/// „Enter“ der Tastatur bestätigt.
pub fn name_dialog(titel: &str, vorgabe: &str) -> Option<String> {
    eingabe_dialog(titel, vorgabe, false).map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// Passwort eingeben (WLAN): verdeckt (`*`), „Zeigen“ schaltet um; nicht
/// gekürzt (Leerzeichen gehören zum Passwort). `None` = abgebrochen.
pub fn passwort_dialog(titel: &str, vorgabe: &str) -> Option<String> {
    eingabe_dialog(titel, vorgabe, true)
}

/// Eingabefeld-Dialog (gemeinsam für Namen und Passwörter).
fn eingabe_dialog(titel: &str, vorgabe: &str, passwort: bool) -> Option<String> {
    let (titel, vorgabe) = (titel.to_string(), vorgabe.to_string());
    im_faden(move || {
        let mut puffer = vec![0u8; 256];
        let mut feld = EditBox {
            width: if passwort { 262 } else { 352 },
            left: 10,
            top: 4,
            // (die Farben vor jedem Zeichnen, `feldfarben`)
            color: 0,
            shift_color: 0,
            focus_border_color: 0,
            blur_border_color: 0,
            text_color: 0,
            max: 255,
            text: puffer.as_mut_ptr(),
            mouse_variable: core::ptr::null_mut(),
            flags: kolibri::boxlib::ED_HOCH | if passwort { 2 | 1 } else { 2 },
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
        edit_box_set_text(&mut feld, vorgabe.as_bytes());
        if !passwort {
            // Namensstamm markieren: Tippen ersetzt ihn, die Endung bleibt
            let stamm = match vorgabe.rfind('.') {
                Some(i) if i > 0 => i,
                _ => vorgabe.len(),
            };
            feld.shift_old = 0;
            feld.shift = stamm as u32;
            feld.pos = stamm as u32;
        }
        sys::maske(0x27);
        // eigene Farben für das Eingabefeld (schon passend zum Design)
        sys::hell_bleiben();
        let zeigen = |verdeckt: bool| {
            ui::knopf(
                4,
                (282, 3, 92, 42),
                Art::Normal,
                if verdeckt { t("Show", "Zeigen") } else { t("Hide", "Verbergen") },
            )
        };
        let ergebnis =
            |feld: &EditBox, puffer: &[u8]| String::from_utf8_lossy(&puffer[..feld.size as usize]).into_owned();
        loop {
            match sys::warte_ereignis() {
                1 => {
                    sys::neuzeichnen(1);
                    sys::fenster(20 << 16 | 599, 48 + 5 + 54 - 1, 0x33 << 24 | ui::dialoggrund(), 0, Some(&titel));
                    ui::seite();
                    kolibri::dialog::feldfarben(&mut feld);
                    edit_box_draw(&mut feld);
                    if passwort {
                        zeigen(feld.flags & 1 != 0);
                    }
                    ui::knopf(2, (380, 3, 90, 42), Art::Haupt, "OK");
                    ui::knopf(3, (476, 3, 108, 42), Art::Normal, t("Cancel", "Abbrechen"));
                    sys::neuzeichnen(2);
                }
                2 => {
                    let k = sys::taste();
                    if k & 0xFF != 3 && (k >> 8 & 0xFF) == 13 {
                        let n = ergebnis(&feld, &puffer);
                        if passwort || !n.trim().is_empty() {
                            sys::textfeld_fokus(false);
                            return Some(n);
                        }
                    }
                    edit_box_key(&mut feld, k);
                }
                3 => match sys::knopf_id() >> 8 {
                    2 => {
                        let n = ergebnis(&feld, &puffer);
                        if passwort || !n.trim().is_empty() {
                            sys::textfeld_fokus(false);
                            return Some(n);
                        }
                    }
                    4 if passwort => {
                        feld.flags ^= 1;
                        edit_box_draw(&mut feld);
                        ui::grund((282, 3, 92, 42));
                        zeigen(feld.flags & 1 != 0);
                    }
                    1 | 3 => {
                        sys::textfeld_fokus(false);
                        return None;
                    }
                    _ => {}
                },
                6 => edit_box_mouse(&mut feld),
                _ => {}
            }
        }
    })
    .flatten()
}

/// Ja/Nein-Frage mit Touch-Knöpfen.
pub fn frage(titel: &str, frage: &str, ja: &str) -> bool {
    let (titel, frage, ja) = (titel.to_string(), frage.to_string(), ja.to_string());
    im_faden(move || {
        let w = 430;
        let zeilen = kern::glatt::umbrechen(Schrift::Text, &frage, w - 10 - 80);
        let text_h = (zeilen.len() as i32 * 21).max(44);
        let h = 48 + 5 + 8 + text_h + 10 + 42 + 10;
        let (sw, sh) = bildschirm();
        let (x, y) = ((sw - w) / 2, ((sh - LEISTE_H - h) / 2).max(0));
        sys::maske(0x07);
        loop {
            match sys::warte_ereignis() {
                1 => {
                    let f = ui::farben();
                    sys::neuzeichnen(1);
                    sys::fenster(
                        (x as u32) << 16 | (w - 1) as u32,
                        (y as u32) << 16 | (h - 1) as u32,
                        0x33 << 24 | 0xF0F0F0,
                        0,
                        Some(&titel),
                    );
                    ui::seite();
                    let alt = kern::thema::oldschool();
                    if alt {
                        bild_auf(&symbol(14, 32), 14, 14, |_, _| 0);
                    }
                    sys::malen(|m| {
                        if !alt {
                            ui::z_schleier(m, (12, 6, 44, 44), 22, (f.rot, if f.dunkel { 90 } else { 36 }));
                            ui::z_zeichen(m, 34, 28, 24, Zeichen::Warnung, if f.dunkel { 0xFF8A80 } else { f.rot });
                        }
                        for (i, s) in zeilen.iter().enumerate() {
                            let dy = if zeilen.len() == 1 { 12 } else { 0 };
                            ui::z_text(m, 70, 18 + dy + i as i32 * 21, w - 86, Schrift::Text, s, f.text);
                        }
                    });
                    let by = 8 + text_h + 10;
                    // früher stand „Abbrechen“ rechts
                    let (links, rechts) = ((w - 18 - 2 * 124 - 8, by, 124, 42), (w - 18 - 124, by, 124, 42));
                    let (nein, tun) = if alt { (rechts, links) } else { (links, rechts) };
                    ui::knopf(3, nein, Art::Normal, t("Cancel", "Abbrechen"));
                    ui::knopf(2, tun, Art::Gefahr, &ja);
                    sys::neuzeichnen(2);
                }
                3 => match sys::knopf_id() >> 8 {
                    2 => return true,
                    1 | 3 => return false,
                    _ => {}
                },
                _ => {}
            }
        }
    })
    .unwrap_or(false)
}

// ------------------------------------------------------------ Programm

struct Geraet {
    pfad: String,
    /// Titel englisch / deutsch.
    titel: (&'static str, &'static str),
    zeichen: Zeichen,
}

fn geraete() -> Vec<Geraet> {
    let e = datei::einhaengungen();
    let mut v: Vec<Geraet> = Vec::new();
    let mut gesehen = Vec::new();
    for (p, titel, sym) in [
        ("/sd0/1", ("SD card", "SD-Karte"), Zeichen::Sd),
        ("/rd/1", ("Internal", "Intern"), Zeichen::Chip),
        ("/sys", ("System", "System"), Zeichen::Monitor),
    ] {
        if let Some((_, host)) = e.iter().find(|(k, _)| k == p.trim_matches('/'))
            && !gesehen.contains(host)
        {
            gesehen.push(host.clone());
            v.push(Geraet { pfad: p.to_string(), titel, zeichen: sym });
        }
    }
    v
}

/// Zwischenablage des Dateimanagers: Pfade, ausschneiden?
type Ablage = Option<(Vec<String>, bool)>;

struct Zustand {
    pfad: String,
    liste: Vec<Eintrag>,
    lauf: Bildlauf,
    meldung: String,
    ablage: Ablage,
    geraete: Vec<Geraet>,
    symbole: Vec<(usize, Rgba)>,
    /// Kennungen der zuletzt gezeichneten Zeilen (S2: beim Blättern werden
    /// nur sie ersetzt, nicht das ganze Fenster)
    gezeichnet: (usize, usize),
    /// Z38: freier Speicher des Geräts beim letzten Neulesen
    frei: Option<(u64, u64)>,
    /// Vorschau der Bilddateien in der Liste
    klein: Listenbilder,
}

/// „1 Objekt“, „3 Objekte“.
fn anzahl_text(n: usize) -> String {
    format!("{n} {}", if n == 1 { t("item", "Objekt") } else { t("items", "Objekte") })
}

/// Z38: Zahl der Objekte und freier Speicher bzw. Meldung, wie zuletzt
/// gezeichnet (Tests).
static INFO: crate::Textmerker = crate::Textmerker::neu();

pub fn info_zeile() -> String {
    INFO.holen()
}

impl Zustand {
    fn neu_lesen(&mut self) {
        match lesen(&self.pfad) {
            Ok(mut l) => {
                if ist_korb(&self.pfad) {
                    l.retain(|e| e.name != HERKUNFT);
                } else {
                    // der Papierkorb steht links unter den Orten
                    l.retain(|e| !e.ordner || !ist_korb(&verbinden(&self.pfad, &e.name)));
                }
                self.liste = l;
            }
            Err(c) => {
                self.liste.clear();
                self.meldung = format!("{}: {}", t("Read", "Lesen"), fehlertext(c));
            }
        }
        self.lauf.setzen(self.lauf.oben, self.liste.len() as i32 * ZEILE, LISTE.3);
        // freier Speicher des Geräts (im Papierkorb: des Geräts darunter)
        self.frei = self
            .geraete
            .iter()
            .find(|g| liegt_in(&self.pfad, &g.pfad))
            .and_then(|g| datei::speicherplatz(&g.pfad))
            .filter(|p| p.0 > 0);
        protokoll(&self.pfad, &self.liste);
    }

    fn oeffne_ordner(&mut self, p: String) {
        self.pfad = p;
        self.lauf = Bildlauf::default();
        self.meldung.clear();
        self.neu_lesen();
    }

    /// Bild eines Eintrags im gewählten Symbolsatz; None: keins dafür, dann
    /// ein einfaches Blatt.
    fn listenbild(&mut self, e: &Eintrag) -> Option<Rgba> {
        use crate::symbole::{ART, AUF_GLAS, KLASSISCH};
        if matches!(ART.load(core::sync::atomic::Ordering::Relaxed), KLASSISCH | AUF_GLAS) {
            return Some(self.sym(symbol_fuer(e)));
        }
        // dieselben Zeichen wie die Programme, die sie öffnen
        let i = match programm_fuer(&e.name) {
            _ if e.ordner => 0,
            Some("bildbetrachter") => 70,
            Some("notizen") => 9,
            Some("musik") => 65,
            Some("pdfbetrachter") => 73,
            _ => return None,
        };
        // (je Stil, Design und Akzentfarbe ein eigenes)
        let schluessel = (crate::leiste::aussehen_stand() as usize) << 8 | 0x80 | i;
        if let Some((_, b)) = self.symbole.iter().find(|(k, _)| *k == schluessel) {
            return Some(b.clone());
        }
        let b = crate::symbole::ohne_platte(ui::farben(), i, 32);
        self.symbole.retain(|(k, _)| k >> 8 == schluessel >> 8 || k >> 8 == 0);
        self.symbole.push((schluessel, b.clone()));
        Some(b)
    }

    fn sym(&mut self, i: usize) -> Rgba {
        if let Some((_, b)) = self.symbole.iter().find(|(k, _)| *k == i) {
            return b.clone();
        }
        let b = symbol(i, 32);
        self.symbole.push((i, b.clone()));
        b
    }
}

/// Gezeigter Ordner (Tests; im Titel steht er nur im Stil „KolibriOS“).
static PFAD: crate::Textmerker = crate::Textmerker::neu();

pub fn pfad_zuletzt() -> String {
    PFAD.holen()
}

/// Weg dorthin, ohne den Ordner selbst: „SD-Karte / ESP32-OS“; leer auf der
/// obersten Ebene eines Geräts.
fn weg_dorthin(z: &Zustand) -> String {
    if ist_korb(&z.pfad) {
        return String::new();
    }
    let Some(g) = z.geraete.iter().find(|g| liegt_in(&z.pfad, &g.pfad)) else { return String::new() };
    let rest = z.pfad[g.pfad.len()..].trim_matches('/');
    match rest.rsplit_once('/') {
        _ if rest.is_empty() => String::new(),
        Some((davor, _)) => format!("{} / {}", t(g.titel.0, g.titel.1), davor.replace('/', " / ")),
        None => t(g.titel.0, g.titel.1).into(),
    }
}

/// Name des Ordners für die Überschrift (Gerät, Papierkorb oder Ordner).
fn ueberschrift(z: &Zustand) -> String {
    if ist_korb(&z.pfad) {
        return t("Recycle bin", "Papierkorb").into();
    }
    match z.geraete.iter().find(|g| liegt_in(&z.pfad, &g.pfad) && liegt_in(&g.pfad, &z.pfad)) {
        Some(g) => t(g.titel.0, g.titel.1).into(),
        None => name_von(&z.pfad).to_string(),
    }
}

fn zeichnen(z: &mut Zustand) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    PFAD.setzen(&z.pfad);
    // (wo man ist, steht als Überschrift über der Liste)
    let titel = if kern::thema::oldschool() {
        format!("{} - {}", t("File Manager", "Dateimanager"), z.pfad)
    } else {
        t("Files", "Dateien").to_string()
    };
    let (sw, sh) = bildschirm();
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(&titel));
    // Titel folgt dem Ordner (Funktion 0 übernimmt ihn nur beim ersten Mal)
    sys::titel(&titel);
    ui::seite();
    // Q1: im Papierkorb ist nur „Papierkorb“ hervorgehoben (nicht auch das
    // Gerät, auf dem er liegt)
    let im_korb = ist_korb(&z.pfad);
    if kern::thema::oldschool() {
        alt_zeichnen(z, im_korb);
        liste_zeichnen(z);
        sys::neuzeichnen(2);
        return;
    }
    let n = z.geraete.len();
    let gewaehlt =
        if im_korb { n } else { z.geraete.iter().position(|g| liegt_in(&z.pfad, &g.pfad)).unwrap_or(usize::MAX) };
    let mut namen: Vec<ui::Seite> =
        z.geraete.iter().map(|g| ui::Seite { was: g.zeichen, name: t(g.titel.0, g.titel.1) }).collect();
    // D4: Papierkorb unter den Geräten
    namen.push(ui::Seite { was: Zeichen::Papierkorb, name: t("Recycle bin", "Papierkorb") });
    let frei = z.frei.map(|(ges, frei)| {
        (
            format!("{} {}", crate::einstellungen::mb(frei), t("free", "frei")),
            (ges.saturating_sub(frei) * 1000 / ges.max(1)) as i32,
        )
    });
    let mut ziele = Vec::with_capacity(namen.len());
    let mut kanten = ui::leisten_kanten(SEITE, namen.len(), 0);
    sys::malen(|m| {
        ui::z_seitenleiste(m, SEITE, &namen, gewaehlt, 0, &mut kanten, &mut ziele);
        if let Some((text, belegt)) = &frei {
            let (x, y) = (SEITE.0 + 16, SEITE.1 + SEITE.3 - 32);
            ui::z_text(m, x, y, SEITE.2 - 30, Schrift::Klein, text, f.text2);
            ui::z_balken(m, f, (x, y + 13, SEITE.2 - 32, 5), *belegt);
        }
    });
    for (i, l) in ziele {
        ui::ziel(if i == n { K_KORB } else { K_GERAET + i as u32 }, l);
    }
    // Kopf: Zurück, Ordner mit Zahl der Objekte, rechts die Knöpfe
    let hoch = z.geraete.iter().any(|g| liegt_in(&eltern(&z.pfad), &g.pfad));
    if hoch {
        ui::knopf_mit(K_HOCH, (X - 4, 2, 44, 40), Art::Normal, Some(Zeichen::Zurueck), "");
        sys::zurueck_setzen(K_HOCH);
    }
    let mut rechts = X + B;
    let mut knopf = |id: u32, was: Zeichen, text: &str, art: Art| {
        let b = if text.is_empty() { 44 } else { kern::glatt::breite(Schrift::TextFett, text) + 44 };
        rechts -= b;
        ui::knopf_mit(id, (rechts, 2, b, 40), art, Some(was), text);
        rechts -= 6;
    };
    if im_korb {
        knopf(
            K_LEEREN,
            Zeichen::Papierkorb,
            t("Empty", "Leeren"),
            if z.liste.is_empty() { Art::Aus } else { Art::Normal },
        );
    } else {
        knopf(K_NEU, Zeichen::OrdnerNeu, "", Art::Normal);
    }
    let ab = z.ablage.as_ref().map_or(0, |a| a.0.len());
    if ab > 0 {
        knopf(K_EINFUEGEN, Zeichen::Einfuegen, t("Paste", "Einfügen"), Art::Haupt);
    }
    let info = match (z.meldung.is_empty(), ab, &frei) {
        (false, ..) => z.meldung.clone(),
        (true, 1.., _) => format!("{}: {ab}", t("Clipboard", "Ablage")),
        (true, 0, Some((s, _))) => format!("{}, {s}", anzahl_text(z.liste.len())),
        _ => anzahl_text(z.liste.len()),
    };
    INFO.setzen(&info);
    let x = if hoch { X + 50 } else { X + 4 };
    let name = ueberschrift(z);
    // Der freie Platz steht schon links: hier nur die Zahl der Objekte
    let unten = if z.meldung.is_empty() && ab == 0 {
        match weg_dorthin(z).as_str() {
            "" => anzahl_text(z.liste.len()),
            weg => format!("{weg} · {}", anzahl_text(z.liste.len())),
        }
    } else {
        info
    };
    sys::malen(|m| {
        ui::z_text(m, x, 13, rechts - x, Schrift::TextFett, &name, f.text);
        ui::z_text(m, x, 32, rechts - x, Schrift::Klein, &unten, f.text2);
    });
    liste_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Orte und Knopfleiste im Stil „KolibriOS“: Orte mit Symbolen, Knöpfe mit
/// Text, daneben die Zahl der Objekte oder die Meldung.
fn alt_zeichnen(z: &mut Zustand, im_korb: bool) {
    use crate::alt::{breit, kuerzen, rechteck, text, wahl};
    let rand = 0xE2E6EC;
    rechteck((0, 0, 148, 259), rand);
    let mut orte: Vec<(u32, bool, usize, &str)> = Vec::new();
    for (i, g) in z.geraete.iter().enumerate() {
        let bild = match g.zeichen {
            Zeichen::Sd => 50,
            Zeichen::Chip => 37,
            _ => 7,
        };
        orte.push((K_GERAET + i as u32, !im_korb && liegt_in(&z.pfad, &g.pfad), bild, t(g.titel.0, g.titel.1)));
    }
    orte.push((K_KORB, im_korb, 39, t("Recycle bin", "Papierkorb")));
    for (i, (id, an, bild, name)) in orte.into_iter().enumerate() {
        let l = (2, 4 + i as i32 * 48, 142, 44);
        rechteck(l, if an { 0xCFE0F5 } else { rand });
        bild_auf(&z.sym(bild), 8, l.1 + 6, |_, _| 0);
        text(46, l.1 + 14, name, 0x202020);
        ui::ziel(id, l);
    }
    let x0 = ALT_LISTE.0;
    wahl(K_HOCH, (x0, 2, 80, 42), false, t("Up", "Hoch"));
    let (id, s) = if im_korb { (K_LEEREN, t("Empty", "Leeren")) } else { (K_NEU, t("New folder", "Neuer Ordner")) };
    wahl(id, (x0 + 86, 2, 130, 42), false, s);
    let ab = z.ablage.as_ref().map_or(0, |a| a.0.len());
    if ab > 0 {
        wahl(K_EINFUEGEN, (x0 + 222, 2, 100, 42), true, t("Paste", "Einfügen"));
    }
    let info = match (z.meldung.is_empty(), ab, z.frei) {
        (false, ..) => z.meldung.clone(),
        (true, 1.., _) => format!("{}: {ab}", t("Clipboard", "Ablage")),
        (true, 0, Some((_, frei))) => {
            format!("{}, {} {}", anzahl_text(z.liste.len()), crate::einstellungen::mb(frei), t("free", "frei"))
        }
        _ => anzahl_text(z.liste.len()),
    };
    let x = x0 + if ab > 0 { 330 } else { 224 };
    let info = kuerzen(&info, ((626 - x) / 8) as usize);
    debug_assert!(breit(&info) <= 626 - x);
    text(x, 15, &info, 0x404040);
    INFO.setzen(&info);
}

/// Dateiliste im Stil „KolibriOS“: weisse Zeilen abwechselnd getönt, Ordner
/// blau, rechts die Grösse. Mehr zu einer Datei: länger halten.
fn alte_liste(z: &mut Zustand) {
    use crate::alt::{breit, kuerzen, rechteck, text};
    let (lx, ly, lw, lh) = ALT_LISTE;
    rechteck((lx, ly, lw, lh + 1), 0xFFFFFF);
    rechteck((lx + lw, ly, 10, lh + 1), 0xF0F0F0);
    if z.liste.is_empty() {
        text(lx + 12, ly + 12, t("(empty)", "(leer)"), 0x808080);
    }
    let zeilen: Vec<(usize, i32)> = z.lauf.zeilen(z.liste.len(), ZEILE, lh).collect();
    sys::malbereich(Some(ALT_LISTE));
    for &(i, y) in &zeilen {
        let e = z.liste[i].clone();
        let y = ly + y;
        let markiert = z.ablage.as_ref().is_some_and(|(p, aus)| *aus && p.contains(&verbinden(&z.pfad, &e.name)));
        rechteck(
            (lx, y, lw, ZEILE),
            if markiert {
                0xE8E8E8
            } else if i % 2 == 0 {
                0xFFFFFF
            } else {
                0xF4F6F8
            },
        );
        bild_auf(&z.sym(symbol_fuer(&e)), lx + 6, y + (ZEILE - 32) / 2, |_, _| 0);
        let ty = y + (ZEILE - 16) / 2;
        text(
            lx + 46,
            ty,
            &kuerzen(&e.name, 41),
            if markiert {
                0x808080
            } else if e.ordner {
                0x1A4A8A
            } else {
                0x101010
            },
        );
        if !e.ordner {
            let g = groesse_text(e.groesse);
            text(lx + lw - 8 - breit(&g), ty, &g, 0x606060);
        }
    }
    sys::malbereich(None);
    let inhalt = z.liste.len() as i32 * ZEILE;
    if inhalt > lh {
        let h = (lh * lh / inhalt).max(12);
        rechteck((lx + lw + 2, ly + (lh - h) * z.lauf.oben / (inhalt - lh), 6, h), 0x9AA4B0);
    }
    for &(i, y) in &zeilen {
        ui::ziel_in(K_EINTRAG + i as u32, (lx, ly + y, lw, ZEILE), ALT_LISTE);
    }
    z.gezeichnet = zeilen.first().map_or((0, 0), |a| (a.0, a.0 + zeilen.len()));
}

/// Dateiliste mit Bildlauf (S2: beim Blättern nur dieser Teil).
fn liste_zeichnen(z: &mut Zustand) {
    if kern::thema::oldschool() {
        return alte_liste(z);
    }
    let zeilen = liste_malen(z);
    let ly = LISTE.1;
    sys::malbereich(Some(LISTE));
    for &(i, y) in &zeilen {
        ui::ziel_in(K_EINTRAG + i as u32, (X - 4, ly + y, B - 36, ZEILE - 1), LISTE);
        ui::ziel_in(K_MEHR + i as u32, (X + B - 40, ly + y, 40, ZEILE - 1), LISTE);
    }
    sys::malbereich(None);
    z.gezeichnet = zeilen.first().map_or((0, 0), |a| (a.0, a.0 + zeilen.len()));
}

/// Schlüssel der Vorschau: Wird die Datei ersetzt, ändern sich Grösse oder
/// Zeit.
fn vorschau_schluessel(ordner: &str, e: &Eintrag) -> String {
    format!("{}/{}|{}|{:?}{:?}", ordner.trim_end_matches('/'), e.name, e.groesse, e.datum, e.zeit)
}

/// Nur das Bild der Liste, ohne ihre Knöpfe; liefert die sichtbaren Zeilen.
fn liste_malen(z: &mut Zustand) -> Vec<(usize, i32)> {
    let f = ui::farben();
    let (_, ly, _, lh) = LISTE;
    ui::grund(LISTE);
    if z.liste.is_empty() {
        let s = if ist_korb(&z.pfad) {
            t("The recycle bin is empty", "Der Papierkorb ist leer")
        } else {
            t("Empty folder", "Leerer Ordner")
        };
        ui::mitte(X, ly + lh / 2 - 10, B, Schrift::Text, s, f.text2);
    }
    let zeilen: Vec<(usize, i32)> = z.lauf.zeilen(z.liste.len(), ZEILE, lh).collect();
    let bilder = zeilen.iter().map(|&(i, _)| &z.liste[i]).filter(|e| {
        !e.ordner
            && (programm_fuer(&e.name) == Some("bildbetrachter")
                || kleinbild::mit_cover(&e.name) && !kern::thema::oldschool())
    });
    z.klein.zeigen(bilder.map(|e| (vorschau_schluessel(&z.pfad, e), verbinden(&z.pfad, &e.name))).collect());
    let inhalt = z.liste.len() as i32 * ZEILE;
    let kanten = ui::Kanten::merken(LISTE, z.lauf.oben, inhalt);
    sys::malbereich(Some(LISTE));
    for &(i, y) in &zeilen {
        let e = z.liste[i].clone();
        let y = ly + y;
        let markiert = z.ablage.as_ref().is_some_and(|(p, aus)| *aus && p.contains(&verbinden(&z.pfad, &e.name)));
        let b = z.listenbild(&e);
        let vorschau = z.klein.bild(&vorschau_schluessel(&z.pfad, &e));
        let g = if e.ordner { String::new() } else { groesse_text(e.groesse) };
        let name = kern::glatt::kuerzen_mitte(Schrift::Text, &e.name, B - 46 - 176);
        let (tag, monat, jahr) = e.datum;
        let d = if tag > 0 && jahr > 1980 { format!("{tag:02}.{monat:02}.{:02}", jahr % 100) } else { String::new() };
        sys::malen(|m| {
            let cy = y + ZEILE / 2;
            match (vorschau, &b) {
                (Some(px), _) => {
                    // feiner Rand: Eine weisse Zeichnung hat sonst keinen
                    const S: i32 = kleinbild::SEITE;
                    let (x, y) = (X + 20 - S / 2, cy - S / 2);
                    ui::z_schleier(m, (x - 1, y - 1, S + 2, S + 2), 8, (f.text, 44));
                    m.bild_rund(x, y, S, px, 7);
                }
                (None, Some(b)) => ui::z_symbol(m, b, X + 20 - b.w as i32 / 2, cy - b.h as i32 / 2),
                (None, None) => ui::z_zeichen(m, X + 20, cy, 24, Zeichen::Datei, f.text2),
            }
            ui::z_text(m, X + 46, cy, B - 46 - 176, Schrift::Text, &name, if markiert { f.text3 } else { f.text });
            ui::z_rechts(m, X + B - 110, cy, 80, Schrift::Klein, &d, f.text2);
            ui::z_rechts(m, X + B - 42, cy, 66, Schrift::Klein, &g, f.text2);
            ui::z_zeichen(m, X + B - 20, cy, 16, Zeichen::Mehr, f.text2);
            if i + 1 < z.liste.len() {
                ui::z_linie(m, f, X + 46, y + ZEILE - 1, B - 50);
            }
        });
    }
    kanten.malen();
    sys::malen(|m| ui::z_bildlauf(m, f, (X + B + 1, ly + 4, 3, lh - 8), inhalt, lh, z.lauf.oben));
    sys::malbereich(None);
    zeilen
}

/// S2: Blättern – Knöpfe der bisher sichtbaren Zeilen entfernen, dann nur
/// die Liste neu zeichnen (nicht das ganze Fenster mit Geräten und Kopf).
fn liste_blaettern(z: &mut Zustand) {
    sys::neuzeichnen(3);
    for i in z.gezeichnet.0..z.gezeichnet.1 {
        for k in [K_EINTRAG, K_MEHR] {
            sys::knopf(0, 0, (k + i as u32) | 0x8000_0000, 0);
        }
    }
    liste_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Meldung, wenn ein Programm nicht startet (Rückgabe von `datei::starten`).
pub(crate) fn startfehler(prog: &str, r: i32) -> String {
    match r {
        -30 => format!(
            "{prog}: {}",
            t("not enough memory, close other programs", "zu wenig Speicher, andere Programme schliessen")
        ),
        -32 => format!("{prog}: {}", t("too many programs", "zu viele Programme")),
        native_error if native_error == kern::native::INVALID_APP => format!(
            "{prog}: {}",
            t(
                "invalid or unsupported native app (see log)",
                "Ungueltige oder nicht unterstuetzte native App (siehe Log)"
            )
        ),
        native_error if native_error == kern::native::UNSUPPORTED => format!(
            "{prog}: {}",
            t(
                "native apps require ESP32-P4 firmware built with -NativeApps",
                "Native Apps benoetigen ESP32-P4-Firmware mit -NativeApps"
            )
        ),
        r if r == -(datei::NICHT_GEFUNDEN as i32) => format!("{prog} {}", t("missing", "fehlt")),
        r => format!("{prog}: {} ({})", t("start failed", "Start fehlgeschlagen"), -r),
    }
}

fn oeffnen(z: &mut Zustand, e: &Eintrag) {
    let p = verbinden(&z.pfad, &e.name);
    if e.ordner {
        z.oeffne_ordner(p);
        sys::uebergang(-20);
        return;
    }
    match programm_fuer(&e.name) {
        Some(prog) => {
            let r = datei::starten(&format!("/sys/{prog}"), &p);
            if r < 0 {
                z.meldung = startfehler(prog, r);
            }
        }
        None => {
            // Programmdatei? (Name = eingelinktes Programm)
            let result = datei::starten(&p, "");
            if result < 0 {
                z.meldung = if kern::native::ist_app(&p) {
                    startfehler(&e.name, result)
                } else {
                    t("No program for this", "Kein Programm dafür").to_string()
                };
            }
        }
    }
}

fn einfuegen(z: &mut Zustand) {
    let Some((pfade, aus)) = z.ablage.clone() else { return };
    let mut fehler = None;
    for q in &pfade {
        let ziel_name = name_von(q).to_string();
        let gleicher_ordner = liegt_in(&eltern(q), &z.pfad) && liegt_in(&z.pfad, &eltern(q));
        if aus && gleicher_ordner {
            continue;
        }
        let Some(n) = freier_name(&z.pfad, &ziel_name) else {
            fehler = Some(t("no free name", "kein freier Name").to_string());
            continue;
        };
        let ziel = verbinden(&z.pfad, &n);
        let r = if aus { verschieben(q, &ziel) } else { kopieren(q, &ziel) };
        if let Err(c) = r {
            fehler = Some(fehlertext(c).to_string());
        }
    }
    if aus {
        z.ablage = None;
    }
    z.meldung = match fehler {
        Some(f) => format!("{}: {f}", t("Paste", "Einfügen")),
        None => format!("{} {}", pfade.len(), t("pasted", "eingefügt")),
    };
    z.neu_lesen();
}

/// Kontextmenü im Papierkorb: Wiederherstellen, Endgültig löschen.
fn kontext_korb(z: &mut Zustand, e: &Eintrag) {
    let m = sys::maus(0);
    let wahl = kontextmenue(
        (m >> 16) as i32,
        (m & 0xFFFF) as i32,
        &[t("Restore", "Wiederherstellen"), t("Delete permanently", "Endgültig löschen")],
    );
    let korb = z.pfad.clone();
    match wahl {
        Some(0) => {
            z.meldung = match wiederherstellen(&korb, &e.name) {
                Ok(p) => format!("{}: {p}", t("Restored", "Wiederhergestellt")),
                Err(c) => format!("{}: {}", t("Restore", "Wiederherstellen"), fehlertext(c)),
            };
            z.neu_lesen();
        }
        Some(1) => {
            let f = match kern::sprache::aktuell() {
                kern::sprache::Sprache::Englisch => format!("Delete \"{}\" permanently?", e.name),
                kern::sprache::Sprache::Deutsch => format!("\"{}\" endgültig löschen?", e.name),
            };
            if frage(t("Delete", "Löschen"), &f, t("Delete", "Löschen")) {
                z.meldung = match endgueltig_loeschen(&korb, &e.name) {
                    Ok(()) => format!("{}: {}", t("Deleted", "Gelöscht"), e.name),
                    Err(c) => format!("{}: {}", t("Delete", "Löschen"), fehlertext(c)),
                };
                z.neu_lesen();
            }
        }
        _ => {}
    }
}

/// Papierkorb öffnen: der des aktuellen Geräts, sonst der interne.
fn korb_oeffnen(z: &mut Zustand) {
    let korb = papierkorb_von(&z.pfad)
        .or_else(|| z.geraete.iter().find_map(|g| papierkorb_von(&g.pfad).filter(|_| !g.pfad.starts_with("/sd0"))));
    let Some(korb) = korb else {
        z.meldung = t("No recycle bin", "Kein Papierkorb").to_string();
        return;
    };
    if let Err(c) = ordner_pfad_anlegen(&korb) {
        z.meldung = format!("{}: {}", t("Recycle bin", "Papierkorb"), fehlertext(c));
        return;
    }
    z.oeffne_ordner(korb);
}

fn leeren(z: &mut Zustand) {
    if z.liste.is_empty() {
        return;
    }
    let f = match kern::sprache::aktuell() {
        kern::sprache::Sprache::Englisch => format!("Delete all {} objects permanently?", z.liste.len()),
        kern::sprache::Sprache::Deutsch => format!("Alle {} Objekte endgültig löschen?", z.liste.len()),
    };
    if frage(t("Empty", "Leeren"), &f, t("Empty", "Leeren")) {
        let korb = z.pfad.clone();
        z.meldung = match papierkorb_leeren(&korb) {
            Ok(()) => t("Recycle bin emptied", "Papierkorb geleert").to_string(),
            Err(c) => format!("{}: {}", t("Empty", "Leeren"), fehlertext(c)),
        };
        z.neu_lesen();
    }
}

/// Nach Rückfrage `p` in den Papierkorb legen, ohne Papierkorb löschen (auch
/// aus dem Bildbetrachter). `None`: abgelehnt; sonst der Satz dazu (`Err`:
/// nicht gelungen).
pub(crate) fn loeschen_fragen(p: &str, name: &str, ordner: bool) -> Option<Result<String, String>> {
    use kern::sprache::Sprache;
    let titel = t("Delete", "Löschen");
    let gescheitert = |c| format!("{titel}: {}", fehlertext(c));
    // D4: in den Papierkorb (Rückfrage bleibt: langer Druck aus Versehen)
    if let Some(korb) = papierkorb_von(p).filter(|k| !liegt_in(p, k) && !liegt_in(k, p)) {
        let f = match kern::sprache::aktuell() {
            Sprache::Englisch => format!("Move \"{name}\" to the recycle bin?"),
            Sprache::Deutsch => format!("\"{name}\" in den Papierkorb?"),
        };
        return frage(titel, &f, titel).then(|| {
            in_papierkorb(p, &korb)
                .map(|_| format!("{}: {name}", t("In the recycle bin", "Im Papierkorb")))
                .map_err(gescheitert)
        });
    }
    let f = match (kern::sprache::aktuell(), ordner) {
        (Sprache::Englisch, true) => format!("Delete the folder \"{name}\" permanently?"),
        (Sprache::Englisch, false) => format!("Delete \"{name}\" permanently?"),
        (Sprache::Deutsch, true) => format!("Ordner \"{name}\" endgültig löschen?"),
        (Sprache::Deutsch, false) => format!("\"{name}\" endgültig löschen?"),
    };
    frage(titel, &f, titel)
        .then(|| loeschen(p).map(|()| format!("{}: {name}", t("Deleted", "Gelöscht"))).map_err(gescheitert))
}

fn kontext(z: &mut Zustand, i: usize) {
    let Some(e) = z.liste.get(i).cloned() else { return };
    if ist_korb(&z.pfad) {
        kontext_korb(z, &e);
        return;
    }
    let m = sys::maus(0);
    let wahl = kontextmenue(
        (m >> 16) as i32,
        (m & 0xFFFF) as i32,
        &[
            t("Open", "Öffnen"),
            t("Copy", "Kopieren"),
            t("Cut", "Ausschneiden"),
            t("Rename", "Umbenennen"),
            t("Delete", "Löschen"),
        ],
    );
    let p = verbinden(&z.pfad, &e.name);
    match wahl {
        Some(0) => oeffnen(z, &e),
        Some(1) => {
            z.ablage = Some((vec![p], false));
            z.meldung = format!("{}: {}", t("Copied", "Kopiert"), e.name);
        }
        Some(2) => {
            z.ablage = Some((vec![p], true));
            z.meldung = format!("{}: {}", t("Cut", "Ausgeschnitten"), e.name);
        }
        Some(3) => {
            if let Some(neu) = name_dialog(t("Rename", "Umbenennen"), &e.name)
                && neu != e.name
            {
                z.meldung = if neu.contains('/') {
                    t("Name without /", "Name ohne /").to_string()
                } else if art(&verbinden(&z.pfad, &neu)).is_some() && neu.to_lowercase() != e.name.to_lowercase() {
                    format!("{neu} {}", t("already exists", "gibt es schon"))
                } else {
                    match datei::umbenennen(&p, &neu) {
                        datei::OK => format!("{}: {neu}", t("Renamed", "Umbenannt")),
                        c => format!("{}: {}", t("Rename", "Umbenennen"), fehlertext(c)),
                    }
                };
                z.neu_lesen();
            }
        }
        Some(4) => {
            if let Some(r) = loeschen_fragen(&p, &e.name, e.ordner) {
                z.meldung = r.unwrap_or_else(|f| f);
                z.neu_lesen();
            }
        }
        _ => {}
    }
}

fn neuer_ordner(z: &mut Zustand) {
    let vorschlag = neuer_name(&z.pfad, t("New folder", "Neuer Ordner")).unwrap_or_default();
    if let Some(n) = name_dialog(t("New folder", "Neuer Ordner"), &vorschlag) {
        z.meldung = if n.contains('/') {
            t("Name without /", "Name ohne /").to_string()
        } else if art(&verbinden(&z.pfad, &n)).is_some() {
            format!("{n} {}", t("already exists", "gibt es schon"))
        } else {
            match datei::ordner_erstellen(&verbinden(&z.pfad, &n)) {
                datei::OK => format!("{}: {n}", t("Created", "Angelegt")),
                c => format!("{}: {}", t("Create", "Anlegen"), fehlertext(c)),
            }
        };
        z.neu_lesen();
    }
}

/// Programm „dateimanager“ (Parameter: Startordner).
pub fn programm() {
    let geraete = geraete();
    let a = kern::argumente();
    let start = if !a.is_empty() && art(&a) == Some(true) {
        a
    } else {
        geraete.first().map_or_else(|| "/sys".to_string(), |g| g.pfad.clone())
    };
    let mut z = Zustand {
        pfad: String::new(),
        liste: Vec::new(),
        lauf: Bildlauf::default(),
        meldung: String::new(),
        ablage: None,
        geraete,
        symbole: Vec::new(),
        gezeichnet: (0, 0),
        frei: None,
        klein: Listenbilder::default(),
    };
    z.oeffne_ordner(start);
    sys::maske(0x27);
    loop {
        match if z.klein.laedt() { sys::warte_ereignis_max(5) } else { sys::warte_ereignis() } {
            1 => zeichnen(&mut z),
            3 => {
                let k = sys::knopf_id();
                let (id, rechts) = (k >> 8, k & 2 != 0);
                match id {
                    1 => sys::ende(),
                    K_HOCH => {
                        let e = eltern(&z.pfad);
                        // nicht über die Wurzel des Geräts hinaus
                        if z.geraete.iter().any(|g| liegt_in(&e, &g.pfad)) {
                            z.oeffne_ordner(e);
                            sys::uebergang(20);
                        }
                    }
                    K_NEU => neuer_ordner(&mut z),
                    K_EINFUEGEN => einfuegen(&mut z),
                    K_KORB => korb_oeffnen(&mut z),
                    K_LEEREN => leeren(&mut z),
                    id if (K_GERAET..K_EINTRAG).contains(&id) => {
                        if let Some(g) = z.geraete.get((id - K_GERAET) as usize) {
                            let p = g.pfad.clone();
                            z.oeffne_ordner(p);
                        }
                    }
                    id if id >= K_MEHR => kontext(&mut z, (id - K_MEHR) as usize),
                    id if id >= K_EINTRAG => {
                        let i = (id - K_EINTRAG) as usize;
                        if rechts {
                            kontext(&mut z, i);
                        } else if let Some(e) = z.liste.get(i).cloned() {
                            oeffnen(&mut z, &e);
                        }
                    }
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                let s = sys::rollen().1;
                if s != 0 && z.lauf.schieben(s, z.liste.len() as i32 * ZEILE, LISTE.3) {
                    liste_blaettern(&mut z);
                }
            }
            _ => {}
        }
        // Vorschaubilder sind da: nur das Bild der Liste neu
        if z.klein.abholen() && !kern::thema::oldschool() {
            sys::neuzeichnen(3);
            liste_malen(&mut z);
            sys::neuzeichnen(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O4: Startet ein Programm nicht, nennt der Dateimanager den Grund
    /// (vorher hiess jeder Fehler „fehlt“, auch „zu wenig Speicher“).
    #[test]
    fn startfehler_nennt_den_grund() {
        assert!(
            startfehler("bildbetrachter", -30).contains("Speicher")
                || startfehler("bildbetrachter", -30).contains("memory")
        );
        assert!(
            startfehler("bildbetrachter", -(datei::NICHT_GEFUNDEN as i32)).ends_with("fehlt")
                || startfehler("bildbetrachter", -5).ends_with("missing")
        );
        assert!(!startfehler("bildbetrachter", -30).contains("fehlt"));
        assert!(startfehler("x", -31).contains("31"));
    }
}
