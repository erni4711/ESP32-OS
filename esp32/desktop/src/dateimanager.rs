//! Dateimanager (P1) – nativ im KolibriOS-Stil (Vorbild Eolite; KolibriOS
//! hat keinen Dateimanager in C: KFM/KFar sind FASM, Eolite ist C--).
//!
//! Touch: links die Geräte (SD-Karte, interner Speicher) mit dem freien
//! Platz, rechts die Liste zum Wischen. Tippen auf einen Ordner öffnet ihn,
//! auf eine Datei öffnet sie mit dem zugehörigen Programm. Der Knopf mit den
//! drei Punkten (oder langer Druck) zeigt das Menü eines Eintrags (Öffnen,
//! Kopieren, Ausschneiden, Umbenennen, Löschen, Auswählen); oben „Zurück“,
//! „Neuer Ordner“, „Einfügen“. Namen werden in einem Dialog mit Eingabefeld
//! eingegeben (Bildschirmtastatur öffnet sich).
//!
//! D4 Papierkorb: „Löschen“ verschiebt in den Papierkorb des Geräts (SD:
//! `ESP32-OS/Papierkorb` – auf der SD-Karte schreibt ESP32-OS nur in seinen
//! eigenen Ordner; intern: `Papierkorb`), der Herkunftspfad steht in der
//! Datei `.herkunft` im Papierkorb. Links unter den Geräten öffnet
//! „Papierkorb“ beide als eine Liste; dort: Wiederherstellen, Endgültig
//! löschen, Leeren.
//! Ohne Papierkorb (SD ohne Ordner ESP32-OS) wird wie bisher endgültig
//! gelöscht.
//! Jede Änderung schreibt die Dateiliste ins Systemprotokoll (`DM:`).
//! Z38: links unten steht der freie Speicher des Geräts (bei jedem Neulesen
//! bestimmt, nicht bei jedem Zeichnen).

use kern::ordnen::Ordnen;
use crate::kleinbild::{self, Listenbilder};
use crate::shell::{LEISTE_H, bild_auf, bildschirm, kontextmenue, symbol};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::{datei, sys};
use kolibri::boxlib::{EditBox, edit_box_draw, edit_box_key, edit_box_mouse, edit_box_set_text};
use kolibri::dekoder::Rgba;
use kolibri::orte;
use kern::schloss::Mutex;
use std::sync::Arc;

/// Zeilenhöhe der Liste (42 px ≈ 7,3 mm), Geräteleiste, Kopf und Liste.
pub const ZEILE: i32 = 42;
/// Seitenleiste, bis zum selben Rand unten wie die Liste (auch auf 384 Punkten).
pub(crate) fn seite() -> Lage {
    (2, 0, 158, kern::fenster::hoehe() - LEISTE_H - 54)
}
const X: i32 = 172;
const B: i32 = 450;
const KOPF: i32 = 46;
/// Sicht der Dateiliste.
pub fn liste() -> Lage {
    let h = seite().3 - KOPF;
    // (im Stil „KolibriOS“ gleich hoch)
    if kern::thema::oldschool() { (ALT_X, KOPF, 466, h) } else { (X - 6, KOPF, B + 10, h) }
}
/// Liste und Knöpfe im Stil „KolibriOS“ ab hier.
const ALT_X: i32 = 154;
const BLOCK: usize = 32 * 1024;

pub const K_HOCH: u32 = 2;
pub const K_NEU: u32 = 3;
pub const K_EINFUEGEN: u32 = 4;
pub const K_KORB: u32 = 5;
pub const K_LEEREN: u32 = 6;
/// Ablage leeren (neben „Einfügen“)
pub const K_ABLAGE_WEG: u32 = 50;
/// Etwas Längeres anhalten ([`Gang`])
pub const K_ABBRUCH: u32 = 51;
/// Kopf beim Auswählen mehrerer Einträge
pub const K_ALLE: u32 = 52;
pub const K_FERTIG: u32 = 53;
pub const K_KOPIEREN: u32 = 54;
pub const K_AUSSCHNEIDEN: u32 = 55;
pub const K_LOESCHEN: u32 = 56;
pub const K_HOLEN: u32 = 57;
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
    /// im Papierkorb: in welchem (`Zustand::koerbe`)
    pub korb: u8,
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
                    korb: 0,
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
    v.ordnen_je(|e| (!e.ordner, kern::ordnen::namen(&e.name)));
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
    kopieren_mit(q, z, &mut |_, _| true)
}

/// Gerufen, solange kopiert oder gelöscht wird: was gerade dran ist, so viele
/// Bytes mehr sind fertig. false hält an ([`ABGEBROCHEN`]).
type Takt<'a> = &'a mut dyn FnMut(&str, u64) -> bool;

/// Kein Code von Funktion 70: auf Wunsch angehalten.
const ABGEBROCHEN: u32 = u32::MAX;

/// Für Tests: so lange (ms) dauert jeder kopierte Block.
#[cfg(not(target_os = "espidf"))]
pub static TEST_BREMSE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn kopieren_mit(q: &str, z: &str, takt: Takt<'_>) -> Result<(), u32> {
    let neu = art(z).is_none();
    let r = kopieren_roh(q, z, takt);
    if r.is_err() && neu && art(z).is_some() {
        let _ = loeschen(z);
    }
    r
}

fn kopieren_roh(q: &str, z: &str, takt: Takt<'_>) -> Result<(), u32> {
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
                let von = verbinden(q, &e.name);
                if !takt(&von, 0) {
                    return Err(ABGEBROCHEN);
                }
                kopieren_mit(&von, &verbinden(z, &e.name), takt)?;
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
                #[cfg(not(target_os = "espidf"))]
                std::thread::sleep(std::time::Duration::from_millis(TEST_BREMSE.load(core::sync::atomic::Ordering::Relaxed).into()));
                let weiter = takt(q, n.into());
                if c == datei::EOF || n == 0 {
                    return Ok(());
                }
                if !weiter {
                    return Err(ABGEBROCHEN);
                }
            }
        }
    }
}

/// Datei oder Ordner (rekursiv) löschen.
pub fn loeschen(p: &str) -> Result<(), u32> {
    loeschen_mit(p, &mut |_, _| true)
}

fn loeschen_mit(p: &str, takt: Takt<'_>) -> Result<(), u32> {
    if !takt(p, 0) {
        return Err(ABGEBROCHEN);
    }
    if art(p) == Some(true) {
        for e in lesen(p)? {
            loeschen_mit(&verbinden(p, &e.name), takt)?;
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

/// Vor dem Lesen: Fiel mitten in [`ersetzen`] der Strom aus, fehlt `p`, und
/// der neue Stand liegt ganz in „…~“. Zu Ende bringen.
pub(crate) fn nachholen(p: &str) {
    if art(p).is_none() {
        datei::umbenennen(&format!("{p}~"), name_von(p));
    }
}

/// Verschieben: auf derselben Partition umbenennen, sonst kopieren + löschen.
pub fn verschieben(q: &str, z: &str) -> Result<(), u32> {
    verschieben_mit(q, z, &mut |_, _| true)
}

fn verschieben_mit(q: &str, z: &str, takt: Takt<'_>) -> Result<(), u32> {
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
    kopieren_mit(q, z, takt)?;
    // (hier nicht mehr anhalten: Von der Quelle bliebe ein halber Ordner)
    loeschen_mit(q, &mut |p, n| {
        takt(p, n);
        true
    })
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

/// Liegt `p` im Papierkorb?
fn im_papierkorb(p: &str) -> bool {
    papierkorb_von(p).is_some_and(|k| liegt_in(p, &k))
}

/// Ist `p` selbst ein Papierkorb?
fn ist_korb(p: &str) -> bool {
    papierkorb_von(p).is_some_and(|k| liegt_in(p, &k) && liegt_in(&k, p))
}

/// Herkunftsliste (Name im Papierkorb, ursprünglicher Pfad) – ganz, in
/// Blöcken (vorher höchstens 64 KB: bei vielen Einträgen ging beim nächsten
/// Schreiben die Herkunft der übrigen verloren).
fn herkunft_lesen(korb: &str) -> Result<Vec<(String, String)>, u32> {
    let pfad = verbinden(korb, HERKUNFT);
    nachholen(&pfad);
    let mut v = Vec::new();
    let mut buf = vec![0u8; BLOCK];
    loop {
        let (c, n) = datei::lesen(&pfad, v.len() as u64, &mut buf);
        match c {
            datei::OK | datei::EOF => {}
            datei::NICHT_GEFUNDEN => break,
            // (nicht mit einer halben Liste weitermachen: Das nächste
            // Schreiben machte sie endgültig)
            c => return Err(c),
        }
        v.extend_from_slice(&buf[..n as usize]);
        if c == datei::EOF || n == 0 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&v).lines().filter_map(|z| z.split_once('\t').map(|(a, b)| (a.to_string(), b.to_string()))).collect())
}

/// Gehört der Eintrag `name` im Papierkorb zur Herkunftsliste?
fn ist_herkunft(name: &str) -> bool {
    name.trim_end_matches('~').eq_ignore_ascii_case(HERKUNFT)
}

fn herkunft_schreiben(korb: &str, liste: &[(String, String)]) -> Result<(), u32> {
    let text: String = liste.iter().map(|(n, p)| format!("{n}\t{p}\n")).collect();
    match ersetzen(&verbinden(korb, HERKUNFT), text.as_bytes()) {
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
    alle_in_papierkorb(&[p.to_string()], korb, &mut |_, _| true).1.map(|mut n| n.pop().unwrap_or_default())
}

/// [`in_papierkorb`] für mehrere; die Herkunftsliste wird nur einmal
/// geschrieben. Liefert, wie viele dort sind, und ihre Namen oder den Fehler,
/// der es anhielt.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn alle_in_papierkorb(pfade: &[String], korb: &str, takt: Takt<'_>) -> (usize, Result<Vec<String>, u32>) {
    let mut h = match ordner_pfad_anlegen(korb).and_then(|()| herkunft_lesen(korb)) {
        Ok(h) => h,
        Err(c) => return (0, Err(c)),
    };
    let mut hinein = |p: &String| {
        if !takt(p, 0) {
            return Err(ABGEBROCHEN);
        }
        // (eine Datei, die heisst wie die Herkunftsliste, würde sonst zu ihr)
        let name = name_von(p);
        let name = if ist_herkunft(name) { &name[1..] } else { name };
        let name = freier_name(korb, name).ok_or(datei::VERWEIGERT)?;
        verschieben(p, &verbinden(korb, &name))?;
        h.retain(|(n, _)| n != &name);
        h.push((name.clone(), p.clone()));
        Ok(name)
    };
    let (mut namen, mut fehler) = (Vec::new(), None);
    for p in pfade {
        match hinein(p) {
            Ok(n) => namen.push(n),
            Err(c) => {
                fehler = Some(c);
                break;
            }
        }
    }
    if !namen.is_empty()
        && let Err(c) = herkunft_schreiben(korb, &h)
    {
        // ohne Herkunft kämen sie nicht an ihren Ort zurück: jetzt gleich
        // zurücklegen, Löschen meldet den Fehler
        for (n, p) in namen.iter().zip(pfade) {
            let _ = verschieben(&verbinden(korb, n), p);
        }
        return (0, Err(c));
    }
    (namen.len(), fehler.map_or(Ok(namen), Err))
}

/// Eintrag `name` aus dem Papierkorb an seinen alten Ort zurück (fehlende
/// Ordner werden angelegt, belegter Name → „(Kopie)“; ist der Ort nicht
/// bekannt, zuoberst aufs Gerät). Liefert den Pfad.
pub fn wiederherstellen(korb: &str, name: &str) -> Result<String, u32> {
    let mut h = herkunft_lesen(korb)?;
    let orig = match h.iter().find(|(n, _)| n == name) {
        Some((_, p)) => p.clone(),
        None => verbinden(&format!("/{}", einhaengung(korb).ok_or(datei::NICHT_GEFUNDEN)?.trim_matches('/')), name),
    };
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
    vergessen(korb, name)
}

/// `name` aus der Herkunftsliste nehmen.
fn vergessen(korb: &str, name: &str) -> Result<(), u32> {
    let mut h = herkunft_lesen(korb)?;
    h.retain(|(n, _)| n != name);
    herkunft_schreiben(korb, &h)
}

/// Papierkorb leeren: alle Einträge und die Herkunftsliste löschen.
pub fn papierkorb_leeren(korb: &str) -> Result<(), u32> {
    leeren_mit(korb, &mut |_, _| true)
}

fn leeren_mit(korb: &str, takt: Takt<'_>) -> Result<(), u32> {
    // die Liste zuletzt: Was beim Anhalten übrig ist, weiss noch, woher es kam
    let mut l = lesen(korb)?;
    l.ordnen_je(|e| ist_herkunft(&e.name));
    for e in l {
        loeschen_mit(&verbinden(korb, &e.name), takt)?;
    }
    Ok(())
}

/// Etwas liess sich nicht speichern, ohne dass der Grund bekannt ist.
pub(crate) fn ungespeichert() -> &'static str {
    t("Not saved. Is the storage full?", "Nicht gespeichert. Ist der Speicher voll?")
}

pub fn fehlertext(c: u32) -> &'static str {
    match c {
        datei::NICHT_UNTERSTUETZT => t("not supported", "nicht unterstützt"),
        datei::NICHT_GEFUNDEN => t("not found", "nicht gefunden"),
        datei::VOLL => t("storage full, delete some files", "Speicher voll, lösche Dateien"),
        datei::FS_FEHLER => t("file is damaged", "Datei ist beschädigt"),
        datei::VERWEIGERT => t("not allowed here", "hier nicht erlaubt"),
        // (einmal herausgenommen, antwortet sie erst nach einem Neustart wieder)
        datei::GERAET => t("SD card does not answer. Insert it and restart the device", "SD-Karte antwortet nicht. Einstecken und Gerät neu starten"),
        ABGEBROCHEN => t("cancelled", "abgebrochen"),
        _ => t("error", "Fehler"),
    }
}

/// Programm zum Öffnen einer Datei (nach Endung).
pub fn programm_fuer(name: &str) -> Option<&'static str> {
    let e = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match e.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" => Some("bildbetrachter"),
        "txt" | "ini" | "log" | "md" | "cfg" => Some("notizen"),
        "pdf" => Some("pdfbetrachter"),
        _ => crate::musik::spielbar(name).then_some("musik"),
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
pub(crate) fn im_faden<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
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
    eingabe_dialog(titel, vorgabe, Eingabe::Text(vorgabe.len())).map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// Wie [`name_dialog`] für einen Titel oder Namen, der gross beginnt.
pub fn titel_dialog(titel: &str, vorgabe: &str) -> Option<String> {
    eingabe_dialog(titel, vorgabe, Eingabe::Titel).map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// Wie [`name_dialog`], um Getipptes zu verbessern: Die Schreibmarke steht am
/// Ende, nichts ist markiert.
pub fn nochmal_dialog(titel: &str, text: &str) -> Option<String> {
    eingabe_dialog(titel, text, Eingabe::Text(0)).map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// Wie [`name_dialog`] für den Namen einer Datei: Tippen ersetzt nur den
/// Stamm, die Endung bleibt.
fn dateiname_dialog(titel: &str, vorgabe: &str) -> Option<String> {
    let stamm = vorgabe.rfind('.').filter(|&i| i > 0).unwrap_or(vorgabe.len());
    eingabe_dialog(titel, vorgabe, Eingabe::Text(stamm)).map(|n| n.trim().to_string()).filter(|n| !n.is_empty())
}

/// Zeichen, die das Dateisystem in Namen nicht kennt: nochmals fragen, das
/// Getippte bleibt stehen. (Vorher kam „Datei ist beschädigt“.)
#[cfg_attr(target_os = "espidf", optimize(size))]
fn brauchbar(mut name: Option<String>) -> Option<String> {
    while let Some(n) = name.as_ref().filter(|n| n.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])) {
        name = nochmal_dialog(t("Name without / \\ : * ? \" < > |", "Name ohne / \\ : * ? \" < > |"), n);
    }
    name
}

/// Passwort eingeben (WLAN): verdeckt (`*`), „Zeigen“ schaltet um; nicht
/// gekürzt (Leerzeichen gehören zum Passwort). `None` = abgebrochen.
pub fn passwort_dialog(titel: &str, vorgabe: &str) -> Option<String> {
    eingabe_dialog(titel, vorgabe, Eingabe::Passwort)
}

/// Art der Eingabe; bei Text: So viel der Vorgabe ist markiert (Bytes).
#[derive(Clone, Copy, PartialEq)]
enum Eingabe {
    Text(usize),
    /// ganz markiert, der erste Buchstabe gross
    Titel,
    Passwort,
}

/// Eingabefeld-Dialog (gemeinsam für Namen und Passwörter).
fn eingabe_dialog(titel: &str, vorgabe: &str, art: Eingabe) -> Option<String> {
    let (titel, vorgabe) = (titel.to_string(), vorgabe.to_string());
    let passwort = art == Eingabe::Passwort;
    im_faden(move || {
        // (ein Dateiname hat bis zu 255 Zeichen aus höchstens drei Bytes)
        let mut puffer = vec![0u8; 766];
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
            max: puffer.len() as u32 - 1,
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
        kolibri::dialog::feldfarben(&mut feld);
        edit_box_set_text(&mut feld, vorgabe.as_bytes());
        let bis = match art {
            Eingabe::Text(bis) => bis as u32,
            Eingabe::Titel => feld.size,
            Eingabe::Passwort => 0,
        };
        if bis > 0 {
            (feld.shift_old, feld.shift, feld.pos) = (0, bis, bis);
        }
        // (was markiert ist, ersetzt der erste Buchstabe)
        let mut frisch = true;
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
                    if k & 0xFF == 0 && k >> 8 & 0xFF == 27 {
                        sys::textfeld_fokus(false);
                        return None;
                    }
                    edit_box_key(&mut feld, k);
                    frisch = false;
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
            sys::textfeld_gross(art == Eingabe::Titel && (frisch || feld.size == 0));
        }
    })
    .flatten()
}

/// Ja/Nein-Frage vor etwas Endgültigem (rot).
pub fn frage(titel: &str, text: &str, ja: &str) -> bool {
    fragen(titel, text, ja, true)
}

/// Ja/Nein-Frage mit Touch-Knöpfen; `gefahr`: Es geht etwas verloren.
pub fn fragen(titel: &str, frage: &str, ja: &str, gefahr: bool) -> bool {
    let (titel, frage, ja) = (titel.to_string(), frage.to_string(), ja.to_string());
    im_faden(move || {
        let w = 430;
        let zeilen = kern::glatt::umbrechen(Schrift::Text, &frage, w - 10 - 80);
        let text_h = (zeilen.len() as i32 * 21).max(44);
        let h = 48 + 5 + 8 + text_h + 10 + 42 + 10;
        let (sw, sh) = bildschirm();
        let (x, y) = ((sw - w) / 2, ((sh - LEISTE_H - h) / 2).max(0));
        sys::maske(0x07);
        // seit wann die Frage zu lesen ist
        let mut seit = None;
        loop {
            match sys::warte_ereignis() {
                // echte Tastatur: Esc bricht ab, Enter bestätigt, ausser es
                // ginge etwas verloren
                2 => match sys::taste() {
                    k if k & 0xFF != 0 => {}
                    k if k >> 8 & 0xFF == 27 => return false,
                    k if k >> 8 & 0xFF == 13 && !gefahr => return true,
                    _ => {}
                },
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
                    if alt && gefahr {
                        bild_auf(&symbol(14, 32), 14, 14, |_, _| 0);
                    }
                    sys::malen(|m| {
                        if !alt {
                            let farbe = if gefahr { f.rot } else { kern::thema::akzent() };
                            ui::z_schleier(m, (12, 6, 44, 44), 22, (farbe, if f.dunkel { 90 } else { 36 }));
                            let hell = kern::thema::misch(farbe, 0xFFFFFF, 110);
                            ui::z_zeichen(m, 34, 28, 24, if gefahr { Zeichen::Warnung } else { Zeichen::Info }, if !f.dunkel { farbe } else if gefahr { 0xFF8A80 } else { hell });
                        }
                        if alt && !gefahr {
                            ui::z_zeichen(m, 30, 30, 32, Zeichen::Info, kern::thema::akzent_text());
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
                    ui::knopf(2, tun, if gefahr { Art::Gefahr } else { Art::Haupt }, &ja);
                    sys::neuzeichnen(2);
                    seit.get_or_insert_with(sys::zeitzaehler);
                }
                3 => match sys::knopf_id() >> 8 {
                    // (der Knopf, der fragt, kann genau darunter liegen)
                    2 if seit.is_none_or(crate::doppeltipp) => {}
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
    pfad: &'static str,
    zeichen: Zeichen,
}

fn geraete() -> Vec<Geraet> {
    let zeichen = |p| match p {
        "/sd0/1" => Zeichen::Sd,
        "/rd/1" => Zeichen::Chip,
        _ => Zeichen::Monitor,
    };
    orte::laufwerke().into_iter().map(|pfad| Geraet { pfad, zeichen: zeichen(pfad) }).collect()
}

/// Blasses Bild für Ordner, die dem System gehören.
fn blass(b: &Rgba) -> Rgba {
    Rgba { px: b.px.iter().map(|p| ((p >> 24) * 5 / 12) << 24 | p & 0xFF_FFFF).collect(), ..*b }
}

/// Zwischenablage des Dateimanagers: Pfade, ausschneiden?
type Ablage = Option<(Vec<String>, bool)>;

struct Zustand {
    pfad: String,
    liste: Vec<Eintrag>,
    lauf: Bildlauf,
    meldung: String,
    /// Der Ordner liess sich nicht lesen: warum
    unlesbar: Option<&'static str>,
    ablage: Ablage,
    geraete: Vec<Geraet>,
    symbole: Vec<(usize, Rgba)>,
    /// zählt geöffnete Ordner und gelesene Listen
    ordner: u32,
    /// Seit wann er zu sehen ist (1/100 s)
    ordner_ab: u32,
    stand: u32,
    /// Zeilen, für die Vorschaubilder bestellt sind (samt `stand`)
    gewuenscht: Option<(u32, usize, usize)>,
    /// Z38: freier Speicher des Geräts beim letzten Neulesen
    frei: Option<(u64, u64)>,
    /// Vorschau der Bilddateien in der Liste
    klein: Listenbilder,
    /// Papierkörbe, die im Papierkorb zusammen zu sehen sind
    koerbe: Vec<String>,
    /// beim Auswählen: Pfade der gewählten Einträge
    auswahl: Option<Vec<String>>,
    /// läuft gerade etwas Längeres?
    gang: Option<Gang>,
    /// [`aenderungen`] beim letzten Lesen, dann beim letzten Nachsehen und wann
    frisch: Frisch,
}

/// Etwas, das dauern kann: Der Kopf zeigt, wie weit es ist.
struct Gang {
    was: &'static str,
    name: String,
    /// Bytes, von allen (0: zählt nur `n`)
    fertig: u64,
    alles: u64,
    n: usize,
    /// wann es begann (Hundertstel), wann zuletzt gezeichnet
    beginn: u32,
    gemalt: Option<u32>,
    /// anhalten, und danach das Fenster zu
    halt: bool,
    zu: bool,
}

/// So viel hat sich seit dem Einschalten in Ordnern geändert (Empfangenes
/// zählt auch am Ende: Erst dann stimmt die Grösse).
fn aenderungen() -> u32 {
    use core::sync::atomic::Ordering::Relaxed;
    datei::GEAENDERT.load(Relaxed).wrapping_add(crate::dateiserver::EMPFANGEN.load(Relaxed))
}

/// Wann muss eine offene Liste von Dateien neu gelesen werden?
#[derive(Default)]
pub(crate) struct Frisch {
    /// Stand von [`aenderungen`] beim letzten Lesen
    gelesen: u32,
    /// und zuletzt gesehen, seit wann (Hundertstel)
    gesehen: (u32, u32),
}

impl Frisch {
    /// Eben gelesen.
    pub(crate) fn gelesen(&mut self) {
        self.gelesen = aenderungen();
    }

    /// Es kam etwas dazu oder weg, seit einer halben Sekunde nichts mehr, und
    /// das eigene Fenster ist vorn (oder davor empfängt „WLAN-Dateien“ gerade).
    pub(crate) fn veraltet(&mut self) -> bool {
        let (n, jetzt) = (aenderungen(), sys::zeitzaehler());
        if n != self.gesehen.0 {
            self.gesehen = (n, jetzt);
        }
        n != self.gelesen && jetzt.wrapping_sub(self.gesehen.1) >= 50 && (sys::vorn() || !crate::dateiserver::schluessel().is_empty())
    }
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
    /// Name eines Eintrags, wie er dasteht: Eigene Ordner heissen in der
    /// Sprache der Oberfläche, im Stil „KolibriOS“ wie am Speicher.
    fn gezeigt(&self, e: &Eintrag) -> String {
        if e.ordner && !kern::thema::oldschool() { orte::name(&self.voll(e)).to_string() } else { e.name.clone() }
    }

    /// Ordner, in dem ein Eintrag liegt (im Papierkorb einer von zweien).
    fn ordner_von(&self, e: &Eintrag) -> &str {
        self.koerbe.get(e.korb as usize).unwrap_or(&self.pfad)
    }

    fn voll(&self, e: &Eintrag) -> String {
        verbinden(self.ordner_von(e), &e.name)
    }

    fn gang(&mut self, was: &'static str) {
        self.gang = Some(Gang { was, name: String::new(), fertig: 0, alles: 0, n: 0, beginn: sys::zeitzaehler(), gemalt: None, halt: false, zu: false });
    }

    /// Zwischenschritt (siehe [`Takt`]): zeigen, wie weit es ist, und
    /// abholen, was getippt wurde – sonst gälte es danach.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn takt(&mut self, p: &str, bytes: u64) -> bool {
        let Some(g) = &mut self.gang else { return true };
        let jetzt = sys::zeitzaehler();
        g.fertig += bytes;
        if bytes == 0 {
            g.n += 1;
            g.name = name_von(p).to_string();
        }
        let mut ganz = false;
        loop {
            match sys::pruefe_ereignis() {
                0 => break,
                // (bleibt, bis neu gezeichnet ist, und verdeckte solange die
                // Knöpfe: erst nach der Schleife wieder)
                1 => {
                    ganz = true;
                    sys::maske(0x26);
                }
                2 => {
                    sys::taste();
                }
                3 => match sys::knopf_id() >> 8 {
                    1 => (g.halt, g.zu) = (true, true),
                    // (nicht gleich: Er kommt unter den Finger, der noch
                    // einmal „Einfügen“ tippt)
                    K_ABBRUCH if jetzt.wrapping_sub(g.beginn) > 100 => g.halt = true,
                    _ => {}
                },
                _ => {}
            }
        }
        if ganz {
            sys::maske(0x27);
        }
        let weiter = !g.halt;
        // was gleich fertig ist, zeigt nichts
        let seit = g.gemalt.map(|m| jetzt.wrapping_sub(m));
        let erst = seit.is_none() && jetzt.wrapping_sub(g.beginn) >= 30;
        if erst || seit.is_some_and(|s| s >= 20) || ganz {
            g.gemalt = Some(jetzt);
            if erst || ganz {
                zeichnen(self);
            } else {
                sys::neuzeichnen(3);
                gang_malen(self);
                sys::neuzeichnen(2);
            }
        }
        weiter
    }

    /// Fertig oder angehalten; auch, was zuletzt noch getippt wurde, gilt
    /// nicht mehr.
    fn gang_ende(&mut self) {
        self.takt("", 0);
        if self.gang.take().is_some_and(|g| g.zu) {
            sys::ende();
        }
    }

    /// Bytes in `p`, Ordner samt Inhalt.
    fn umfang(&mut self, p: &str) -> u64 {
        if art(p) != Some(true) {
            let mut b = [0u8; 40];
            return if datei::info(p, &mut b) == datei::OK { u64::from_le_bytes(b[32..40].try_into().unwrap_or_default()) } else { 0 };
        }
        if !self.takt(p, 0) {
            return 0;
        }
        lesen(p).unwrap_or_default().iter().map(|e| if e.ordner { self.umfang(&verbinden(p, &e.name)) } else { e.groesse }).sum()
    }

    /// Meldung, sonst warum sich der Ordner nicht lesen liess; leer ohne.
    fn hinweis(&self) -> String {
        match self.unlesbar {
            Some(grund) if self.meldung.is_empty() => format!("{}: {grund}", t("Read", "Lesen")),
            _ => self.meldung.clone(),
        }
    }

    fn vergeben(&self, name: &str) -> bool {
        art(&verbinden(&self.pfad, name)).is_some() || self.liste.iter().any(|e| self.gezeigt(e) == name)
    }

    /// Liegt der Eintrag ausgeschnitten in der Ablage?
    fn ausgeschnitten(&self, e: &Eintrag) -> bool {
        self.ablage.as_ref().is_some_and(|(p, aus)| *aus && p.contains(&self.voll(e)))
    }

    fn neu_lesen(&mut self) {
        self.stand += 1;
        self.frisch.gelesen();
        self.koerbe.clear();
        let l = if ist_korb(&self.pfad) {
            self.koerbe = self.geraete.iter().filter_map(|g| papierkorb_von(g.pfad)).filter(|k| art(k) == Some(true)).collect();
            let mut alle = Ok(Vec::new());
            for (korb, k) in (0..).zip(&self.koerbe) {
                match (&mut alle, lesen(k)) {
                    (Ok(a), Ok(l)) => a.extend(l.into_iter().filter(|e| !ist_herkunft(&e.name)).map(|e| Eintrag { korb, ..e })),
                    // (der andere ist trotzdem zu sehen)
                    (Ok(a), Err(c)) if a.is_empty() => alle = Err(c),
                    (Err(_), Ok(l)) if !l.is_empty() => alle = Ok(l.into_iter().filter(|e| !ist_herkunft(&e.name)).map(|e| Eintrag { korb, ..e }).collect()),
                    _ => {}
                }
            }
            alle
        } else {
            lesen(&self.pfad)
        };
        match l {
            Ok(mut l) => {
                if self.koerbe.is_empty() {
                    // der Papierkorb steht links unter den Orten
                    l.retain(|e| !e.ordner || !ist_korb(&verbinden(&self.pfad, &e.name)));
                }
                if !kern::thema::oldschool() {
                    // nach dem Namen, der dasteht; was dem System gehört, zuletzt
                    l.ordnen_je(|e| (orte::des_systems(&self.voll(e)), !e.ordner, kern::ordnen::namen(&self.gezeigt(e))));
                }
                let da: Vec<String> = l.iter().map(|e| self.voll(e)).collect();
                if let Some(a) = &mut self.auswahl {
                    a.retain(|p| da.contains(p));
                }
                (self.liste, self.unlesbar) = (l, None);
            }
            Err(c) => {
                self.liste.clear();
                self.unlesbar = Some(fehlertext(c));
            }
        }
        self.lauf.setzen(self.lauf.oben, self.liste.len() as i32 * ZEILE, liste().3);
        // freier Speicher des Geräts (im Papierkorb: des Geräts darunter)
        self.frei = self.geraete.iter().find(|g| liegt_in(&self.pfad, g.pfad)).and_then(|g| datei::speicherplatz(g.pfad)).filter(|p| p.0 > 0);
        protokoll(&self.pfad, &self.liste);
    }

    fn oeffne_ordner(&mut self, p: String) {
        // über den Laufwerken gibt es nichts zu zeigen: sie stehen links
        self.pfad = match (orte::einheitlich(&p), self.geraete.first()) {
            (p, Some(g)) if p == "/" => g.pfad.into(),
            (p, _) => p,
        };
        self.ordner += 1;
        self.lauf = Bildlauf::default();
        self.meldung.clear();
        self.auswahl = None;
        self.neu_lesen();
        self.ordner_ab = sys::zeitzaehler();
    }

    /// Den Eintrag `name` in die Sicht holen.
    fn zeigen(&mut self, name: &str) {
        if let Some(i) = self.liste.iter().position(|e| e.name == name) {
            self.lauf.zeigen_frei(i as i32, ZEILE, self.liste.len() as i32 * ZEILE, liste().3);
        }
    }

    /// Ein anderes Programm hat etwas abgelegt, gelöscht oder umbenannt: neu
    /// lesen, sobald es ruhig ist. true: Es ist etwas anderes zu sehen.
    fn auffrischen(&mut self) -> bool {
        if !self.frisch.veraltet() {
            return false;
        }
        let alt = (core::mem::take(&mut self.liste), self.unlesbar);
        // (eine Karte, die erst jetzt da ist)
        let laufwerke = self.geraete.len();
        self.geraete = geraete();
        self.neu_lesen();
        laufwerke != self.geraete.len() || alt != (self.liste.clone(), self.unlesbar)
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
    if ist_korb(&z.pfad) { String::new() } else { orte::weg_dorthin(&z.pfad) }
}

/// Name des Ordners für die Überschrift (Gerät, Papierkorb oder Ordner).
fn ueberschrift(z: &Zustand) -> String {
    if ist_korb(&z.pfad) {
        return t("Recycle bin", "Papierkorb").into();
    }
    orte::name(&z.pfad).into()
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
        let (x, y, w, h) = liste();
        alter_grund((x, y, w + 10, h + 1));
        mit_liste(z, |r, lauf, malen| r.zeichnen(lauf, malen));
        sys::neuzeichnen(2);
        return;
    }
    let n = z.geraete.len();
    // (auch in einem Ordner, der im Papierkorb liegt)
    let gewaehlt = if im_papierkorb(&z.pfad) { n } else { z.geraete.iter().position(|g| liegt_in(&z.pfad, g.pfad)).unwrap_or(usize::MAX) };
    let mut namen: Vec<ui::Seite> = z.geraete.iter().map(|g| ui::Seite { was: g.zeichen, name: orte::name(g.pfad) }).collect();
    // D4: Papierkorb unter den Geräten
    namen.push(ui::Seite { was: Zeichen::Papierkorb, name: t("Recycle bin", "Papierkorb") });
    let frei = z.frei.map(|(ges, frei)| {
        (
            format!("{} {}", crate::einstellungen::mb(frei), t("free", "frei")),
            (ges.saturating_sub(frei) * 1000 / ges.max(1)) as i32,
        )
    });
    let mut ziele = Vec::with_capacity(namen.len());
    let links = seite();
    sys::malen(|m| {
        ui::z_seitenleiste(m, links, &namen, gewaehlt, &mut ziele);
        if let Some((text, belegt)) = &frei {
            let (x, y) = (links.0 + 16, links.1 + links.3 - 32);
            ui::z_text(m, x, y, links.2 - 30, Schrift::Klein, text, f.text2);
            ui::z_balken(m, f, (x, y + 13, links.2 - 32, 5), *belegt);
        }
    });
    for (i, l) in ziele {
        ui::ziel(if i == n { K_KORB } else { K_GERAET + i as u32 }, l);
    }
    if z.gang.is_some() || z.auswahl.is_some() {
        if z.gang.is_some() { gang_malen(z) } else { auswahl_kopf(z, im_korb) }
        if z.gang.is_some() {
            gang_knopf();
        }
        mit_liste(z, |r, lauf, malen| r.zeichnen(lauf, malen));
        sys::neuzeichnen(2);
        return;
    }
    // Kopf: Zurück, Ordner mit Zahl der Objekte, rechts die Knöpfe
    let hoch = z.geraete.iter().any(|g| liegt_in(&eltern(&z.pfad), g.pfad));
    if hoch {
        sys::malen(|m| ui::z_rund(m, f, X + 16, 22, 18, Zeichen::Zurueck));
        ui::ziel(K_HOCH, (X - 6, 0, 46, 44));
        sys::zurueck_setzen(K_HOCH);
    }
    let mut rechts = X + B;
    let mut knopf = |id: u32, was: Zeichen, text: &str, art: Art| kopfknopf(&mut rechts, id, was, text, art);
    if im_korb {
        knopf(
            K_LEEREN,
            Zeichen::Papierkorb,
            t("Empty", "Leeren"),
            if z.liste.is_empty() { Art::Aus } else { Art::Normal },
        );
    } else if !im_papierkorb(&z.pfad) {
        knopf(K_NEU, Zeichen::OrdnerNeu, "", Art::Normal);
    }
    // (im Papierkorb wüsste niemand, wohin es einmal zurück soll)
    let ab = z.ablage.as_ref().filter(|_| !im_papierkorb(&z.pfad)).map_or(0, |a| a.0.len());
    if ab > 0 {
        knopf(K_ABLAGE_WEG, Zeichen::Zu, "", Art::Normal);
        knopf(K_EINFUEGEN, Zeichen::Einfuegen, t("Paste", "Einfügen"), Art::Haupt);
    }
    let hinweis = z.hinweis();
    let info = match (hinweis.is_empty(), ab, &frei) {
        (false, ..) => hinweis,
        (true, 1.., _) => format!("{}: {ab}", t("Clipboard", "Ablage")),
        (true, 0, Some((s, _))) => format!("{}, {s}", anzahl_text(z.liste.len())),
        _ => anzahl_text(z.liste.len()),
    };
    INFO.setzen(&info);
    let x = if hoch { X + 50 } else { X + 4 };
    let name = ueberschrift(z);
    // Der freie Platz steht schon links: hier nur die Zahl der Objekte
    let unten = if z.meldung.is_empty() {
        match weg_dorthin(z).as_str() {
            // (der Grund steht gross in der leeren Liste)
            weg if z.unlesbar.is_some() => weg.into(),
            // wohin eingefügt wird, zählt jetzt mehr als die Zahl
            "" if ab > 0 => info,
            weg if ab > 0 => format!("{weg} · {info}"),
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
    mit_liste(z, |r, lauf, malen| r.zeichnen(lauf, malen));
    sys::neuzeichnen(2);
}

/// Knopf im Kopf, von rechts nach links.
fn kopfknopf(rechts: &mut i32, id: u32, was: Zeichen, text: &str, art: Art) {
    let b = if text.is_empty() { 44 } else { kern::glatt::breite(Schrift::TextFett, text) + 44 };
    *rechts -= b;
    ui::knopf_mit(id, (*rechts, 2, b, 40), art, Some(was), text);
    *rechts -= 6;
}

/// Kopf, solange etwas läuft: was, wie weit; rechts [`gang_knopf`].
#[cfg_attr(target_os = "espidf", optimize(size))]
fn gang_malen(z: &Zustand) {
    let Some(g) = &z.gang else { return };
    let f = ui::farben();
    let (x, b) = (liste().0 + 8, liste().2 - 142);
    ui::grund((x - 4, 0, b + 4, KOPF - 2));
    let menge = if g.alles > 0 { format!("{} / {}", groesse_text(g.fertig.min(g.alles)), groesse_text(g.alles)) } else { anzahl_text(g.n) };
    sys::malen(|m| {
        ui::z_text(m, x, 13, b, Schrift::TextFett, &format!("{}: {}", g.was, g.name), f.text);
        ui::z_text(m, x + if g.alles > 0 { b - 134 } else { 0 }, 32, 134, Schrift::Klein, &menge, f.text2);
        if g.alles > 0 {
            ui::z_balken(m, f, (x, 29, b - 144, 6), (g.fertig * 1000 / g.alles).min(1000) as i32);
        }
    });
}

fn gang_knopf() {
    ui::knopf(K_ABBRUCH, (liste().0 + liste().2 - 126, 2, 120, 40), Art::Normal, t("Cancel", "Abbrechen"));
}

/// Kopf beim Auswählen: wie viele, rechts, was mit ihnen geschehen soll.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn auswahl_kopf(z: &Zustand, im_korb: bool) {
    let f = ui::farben();
    let n = z.auswahl.as_ref().map_or(0, Vec::len);
    let art = if n > 0 { Art::Normal } else { Art::Aus };
    let mut rechts = X + B;
    kopfknopf(&mut rechts, K_FERTIG, Zeichen::Zu, "", Art::Normal);
    kopfknopf(&mut rechts, K_LOESCHEN, Zeichen::Papierkorb, "", art);
    if im_korb {
        kopfknopf(&mut rechts, K_HOLEN, Zeichen::Rueckgaengig, "", art);
    } else {
        kopfknopf(&mut rechts, K_AUSSCHNEIDEN, Zeichen::Ausschneiden, "", art);
        kopfknopf(&mut rechts, K_KOPIEREN, Zeichen::Kopieren, "", art);
    }
    kopfknopf(&mut rechts, K_ALLE, Zeichen::Haken, t("All", "Alle"), Art::Normal);
    sys::zurueck_setzen(K_FERTIG);
    let gewaehlt = format!("{n} {}", t("selected", "ausgewählt"));
    INFO.setzen(&gewaehlt);
    sys::malen(|m| {
        ui::z_text(m, X + 4, 13, rechts - X - 4, Schrift::TextFett, &gewaehlt, f.text);
        ui::z_text(m, X + 4, 32, rechts - X - 4, Schrift::Klein, &ueberschrift(z), f.text2);
    });
}

/// Orte und Knopfleiste im Stil „KolibriOS“: Orte mit Symbolen, Knöpfe mit
/// Text, daneben die Zahl der Objekte oder die Meldung.
fn alt_zeichnen(z: &mut Zustand, im_korb: bool) {
    use crate::alt::{breit, kuerzen, rechteck, text, wahl};
    let rand = 0xE2E6EC;
    rechteck((0, 0, 148, seite().3 + 1), rand);
    let mut orte: Vec<(u32, bool, usize, &str)> = Vec::new();
    for (i, g) in z.geraete.iter().enumerate() {
        let bild = match g.zeichen {
            Zeichen::Sd => 50,
            Zeichen::Chip => 37,
            _ => 7,
        };
        orte.push((K_GERAET + i as u32, !im_korb && liegt_in(&z.pfad, g.pfad), bild, orte::name(g.pfad)));
    }
    // (unter den alten Symbolen ist kein Papierkorb)
    orte.push((K_KORB, im_korb, usize::MAX, t("Recycle bin", "Papierkorb")));
    for (i, (id, an, bild, name)) in orte.into_iter().enumerate() {
        let l = (2, 4 + i as i32 * 48, 142, 44);
        rechteck(l, if an { 0xCFE0F5 } else { rand });
        if bild == usize::MAX {
            sys::malen(|m| ui::z_zeichen(m, 24, l.1 + 22, 28, Zeichen::Papierkorb, kern::thema::alt(0x202020)));
        } else {
            bild_auf(&z.sym(bild), 8, l.1 + 6, |_, _| 0);
        }
        text(46, l.1 + 14, name, 0x202020);
        ui::ziel(id, l);
    }
    if z.gang.is_some() {
        gang_malen(z);
        gang_knopf();
        return;
    }
    let x0 = ALT_X;
    wahl(K_HOCH, (x0, 2, 80, 42), false, t("Up", "Hoch"));
    let (id, s) = if im_korb { (K_LEEREN, t("Empty", "Leeren")) } else { (K_NEU, t("New folder", "Neuer Ordner")) };
    wahl(id, (x0 + 86, 2, 130, 42), false, s);
    let ab = z.ablage.as_ref().filter(|_| !im_papierkorb(&z.pfad)).map_or(0, |a| a.0.len());
    if ab > 0 {
        wahl(K_EINFUEGEN, (x0 + 222, 2, 100, 42), true, t("Paste", "Einfügen"));
    }
    let hinweis = z.hinweis();
    let info = match (hinweis.is_empty(), ab, z.frei) {
        (false, ..) => hinweis,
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

/// Grund der Liste im Stil „KolibriOS“.
fn alter_grund(teil: Lage) {
    use crate::alt::rechteck;
    let (lx, ly, lw, lh) = liste();
    sys::malbereich(Some(teil));
    rechteck((lx, ly, lw, lh + 1), 0xFFFFFF);
    rechteck((lx + lw, ly, 10, lh + 1), 0xF0F0F0);
    sys::malbereich(None);
}

/// Dateiliste im Stil „KolibriOS“: weisse Zeilen abwechselnd getönt, Ordner
/// blau, rechts die Grösse. Mehr zu einer Datei: länger halten.
fn alte_zeilen(z: &mut Zustand, teil: &ui::Teil) {
    use crate::alt::{breit, kuerzen, rechteck, text};
    let (lx, ly, lw, _) = liste();
    // (warum sich ein Ordner nicht lesen lässt, steht oben)
    if z.liste.is_empty() && z.unlesbar.is_none() {
        text(lx + 12, ly + 12, t("(empty)", "(leer)"), 0x808080);
    }
    for (i, y) in teil.zeilen(z.liste.len(), ZEILE) {
        let e = z.liste[i].clone();
        let markiert = z.ausgeschnitten(&e);
        rechteck((lx, y, lw, ZEILE), if markiert { 0xE8E8E8 } else if i % 2 == 0 { 0xFFFFFF } else { 0xF4F6F8 });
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
        teil.ziel(K_EINTRAG + i as u32, (lx, y, lw, ZEILE));
    }
}

/// Die Dateiliste als Rollfläche.
fn mit_liste<R>(z: &mut Zustand, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let alt = kern::thema::oldschool();
    let sicht = liste();
    let r = ui::Rollbild::neu(sicht, z.liste.len() as i32 * ZEILE).nr(0, z.ordner).zeilen(0, ZEILE);
    let r = if alt {
        r.leiste_alt((sicht.0 + sicht.2 + 2, sicht.1, 6, sicht.3), 0x9AA4B0).grund(&alter_grund)
    } else {
        r.leiste((X + B + 1, sicht.1 + 4, 3, sicht.3 - 8), 0)
    };
    let mut lauf = z.lauf;
    let e = f(&r, &mut lauf, &mut |teil| if alt { alte_zeilen(z, teil) } else { zeilen_malen(z, teil) });
    z.lauf = lauf;
    if !alt {
        vorschau_wuenschen(z, r.sichtbar(&lauf));
    }
    e
}

/// Schlüssel der Vorschau: Wird die Datei ersetzt, ändern sich Grösse oder
/// Zeit.
fn vorschau_schluessel(ordner: &str, e: &Eintrag) -> String {
    format!("{}/{}|{}|{:?}{:?}", ordner.trim_end_matches('/'), e.name, e.groesse, e.datum, e.zeit)
}

/// Vorschaubilder für die Zeilen in `von..bis` (Punkte) laden.
fn vorschau_wuenschen(z: &mut Zustand, (von, bis): (i32, i32)) {
    let n = z.liste.len();
    let (a, b) = ((von / ZEILE).clamp(0, n as i32) as usize, ((bis + ZEILE - 1) / ZEILE).clamp(0, n as i32) as usize);
    if z.gewuenscht == Some((z.stand, a, b)) {
        return;
    }
    z.gewuenscht = Some((z.stand, a, b));
    // zuerst, was zu sehen ist, dann die nächsten und die davor: Wer rollt,
    // soll sie nicht erst erscheinen sehen (K302)
    let bilder = (a..b).chain(b..(b + 10).min(n)).chain((a.saturating_sub(4)..a).rev()).map(|i| &z.liste[i]).filter(|e| !e.ordner && (programm_fuer(&e.name) == Some("bildbetrachter") || kleinbild::mit_cover(&e.name)));
    let bilder = bilder.map(|e| (vorschau_schluessel(z.ordner_von(e), e), z.voll(e))).collect();
    z.klein.zeigen(bilder);
}

/// Zeilen der Dateiliste mit ihren Knöpfen.
fn zeilen_malen(z: &mut Zustand, teil: &ui::Teil) {
    let f = ui::farben();
    if z.liste.is_empty() {
        let (was, titel, satz) = if let Some(grund) = z.unlesbar {
            (Zeichen::Warnung, t("This folder cannot be read", "Dieser Ordner lässt sich nicht lesen"), grund)
        } else if ist_korb(&z.pfad) {
            (Zeichen::Papierkorb, t("Recycle bin is empty", "Der Papierkorb ist leer"), t("Deleted files stay here until you empty it.", "Gelöschtes bleibt hier, bis du ihn leerst."))
        } else {
            (Zeichen::Ordner, t("Empty folder", "Leerer Ordner"), t("There are no files here yet.", "Hier liegen noch keine Dateien."))
        };
        crate::netzwerk::leerzustand((X, KOPF, B, liste().3 - 12), was, titel, satz, false);
    }
    for (i, y) in teil.zeilen(z.liste.len(), ZEILE) {
        let e = z.liste[i].clone();
        let markiert = z.ausgeschnitten(&e);
        let voll = z.voll(&e);
        let system = orte::des_systems(&voll);
        let gewaehlt = z.auswahl.as_ref().map(|a| a.contains(&voll));
        let b = z.listenbild(&e).map(|b| if system { blass(&b) } else { b });
        let vorschau = z.klein.bild(&vorschau_schluessel(z.ordner_von(&e), &e));
        let g = if e.ordner { String::new() } else { groesse_text(e.groesse) };
        let name = kern::glatt::kuerzen_mitte(Schrift::Text, &z.gezeigt(&e), B - 46 - 176);
        let (tag, monat, jahr) = e.datum;
        // im gemeinsamen Papierkorb zählt, auf welchem Gerät es liegt
        let geraet = z.geraete.iter().find(|g| z.koerbe.len() > 1 && liegt_in(&voll, g.pfad));
        let d = if let Some(g) = geraet { orte::name(g.pfad).to_string() } else if tag > 0 && jahr > 1980 { format!("{tag:02}.{monat:02}.{:02}", jahr % 100) } else { String::new() };
        sys::malen(|m| {
            let cy = y + ZEILE / 2;
            match (vorschau, &b) {
                (Some(px), _) => {
                    // feiner Rand: Eine weisse Zeichnung hat sonst keinen
                    // (in Gerätepunkten: rundum gleich dick)
                    const S: i32 = kleinbild::SEITE;
                    m.geraet(|g, l| {
                        let (x, y, s, r, d) = (l.x(X + 20 - S / 2), l.y(cy - S / 2), l.l(S), l.l(7), l.l(1));
                        ui::z_schleier(g, (x - d, y - d, s + 2 * d, s + 2 * d), r + d, (f.text, 44));
                        g.bild_rund(x, y, s, px, r);
                    });
                }
                (None, Some(b)) => ui::z_symbol_mitte(m, b, X + 20, cy),
                (None, None) => ui::z_zeichen(m, X + 20, cy, 24, Zeichen::Datei, f.text2),
            }
            ui::z_text(m, X + 46, cy, B - 46 - 176, Schrift::Text, &name, if markiert || system { f.text3 } else { f.text });
            ui::z_rechts(m, X + B - 110, cy, 80, Schrift::Klein, &d, f.text2);
            ui::z_rechts(m, X + B - 42, cy, 66, Schrift::Klein, &g, f.text2);
            match gewaehlt {
                Some(an) => ui::z_haken(m, f, X + B - 20, cy, an),
                None => ui::z_zeichen(m, X + B - 20, cy, 16, Zeichen::Mehr, f.text2),
            }
            if i + 1 < z.liste.len() {
                ui::z_linie(m, f, X + 46, y + ZEILE - 1, B - 50);
            }
        });
        teil.ziel(K_EINTRAG + i as u32, (X - 4, y, B - 36, ZEILE - 1));
        teil.ziel(K_MEHR + i as u32, (X + B - 40, y, 40, ZEILE - 1));
    }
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
    let p = z.voll(e);
    if e.ordner {
        z.oeffne_ordner(p);
        sys::uebergang(-20);
        return;
    }
    match programm_fuer(&e.name) {
        Some(prog) => {
            crate::shell::starten_mit(prog, &p);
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

#[cfg_attr(target_os = "espidf", optimize(size))]
fn einfuegen(z: &mut Zustand) {
    let Some((pfade, aus)) = z.ablage.clone().filter(|_| !im_papierkorb(&z.pfad)) else { return };
    let ordner = z.pfad.clone();
    let hier = einhaengung(&ordner);
    z.gang(if aus { t("Move", "Verschieben") } else { t("Copy", "Kopieren") });
    let mut alles = 0;
    for q in pfade.iter().filter(|q| !aus || einhaengung(q) != hier) {
        alles += z.umfang(q);
    }
    if let Some(g) = &mut z.gang {
        (g.alles, g.n) = (alles, 0);
    }
    // (nicht erst nach Minuten merken, dass es nicht passt)
    let voll = z.frei.is_some_and(|(_, frei)| alles > frei);
    let (mut fehler, mut rest, mut erster) = (None, Vec::new(), None);
    for q in &pfade {
        let r = if voll {
            Err(datei::VOLL)
        } else if !z.takt(q, 0) {
            Err(ABGEBROCHEN)
        } else if aus && liegt_in(&eltern(q), &ordner) && liegt_in(&ordner, &eltern(q)) {
            Ok(())
        } else {
            freier_name(&ordner, name_von(q)).ok_or(datei::VERWEIGERT).and_then(|n| {
                let ziel = verbinden(&ordner, &n);
                let takt: Takt<'_> = &mut |p, n| z.takt(p, n);
                if aus { verschieben_mit(q, &ziel, takt) } else { kopieren_mit(q, &ziel, takt) }?;
                erster.get_or_insert(n);
                Ok(())
            })
        };
        if let Err(c) = r {
            fehler = Some(c);
            rest.push(q.clone());
        }
    }
    z.gang_ende();
    let n = pfade.len() - rest.len();
    z.meldung = match fehler {
        Some(c) if n > 0 => format!("{}: {} ({n} {} {})", t("Paste", "Einfügen"), fehlertext(c), t("of", "von"), pfade.len()),
        Some(c) => format!("{}: {}", t("Paste", "Einfügen"), fehlertext(c)),
        None => format!("{n} {}", t("pasted", "eingefügt")),
    };
    // was nicht gelang, bleibt in der Ablage (ausser es gibt es nicht mehr)
    if aus || fehler.is_some() {
        rest.retain(|q| art(q).is_some());
        z.ablage = (!rest.is_empty()).then_some((rest, aus));
    }
    z.neu_lesen();
    if let Some(n) = erster {
        z.zeigen(&n);
    }
}

/// Mit den gewählten Einträgen (oder einem aus dem Menü) etwas tun, in einem
/// Zug: `je` für jeden (ruft [`Zustand::takt`]), `gut` ist der Satz danach.
fn fuer_alle(z: &mut Zustand, was: &'static str, gut: &str, pfade: &[String], je: fn(&mut Zustand, &str) -> Result<(), u32>) {
    z.gang(was);
    let r = pfade.iter().try_for_each(|p| je(z, p));
    z.gang_ende();
    z.auswahl = None;
    z.meldung = match r {
        Ok(()) => format!("{gut}: {}", mehrere(pfade)),
        Err(c) => format!("{was}: {}", fehlertext(c)),
    };
    z.neu_lesen();
}

/// „Ferien.jpg“ oder „3 Objekte“.
fn mehrere(pfade: &[String]) -> String {
    match pfade {
        [p] => name_von(p).to_string(),
        _ => anzahl_text(pfade.len()),
    }
}

/// Nach Rückfrage in den Papierkorb legen oder, wo es keinen gibt, löschen.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn entfernen(z: &mut Zustand, pfade: &[String], name: &str, ordner: bool) {
    let was = t("Delete", "Löschen");
    let Some(erster) = pfade.first() else { return };
    // (enthält einer den Papierkorb, kann er nicht hinein)
    let korb = papierkorb_von(erster).filter(|k| !pfade.iter().any(|p| beruehrt(p, k)));
    if !loeschen_ok(korb.is_some(), pfade.len(), name, ordner) {
        return;
    }
    let Some(korb) = korb else {
        fuer_alle(z, was, t("Deleted", "Gelöscht"), pfade, |z, p| loeschen_mit(p, &mut |p, n| z.takt(p, n)));
        return;
    };
    z.gang(was);
    let r = alle_in_papierkorb(pfade, &korb, &mut |p, n| z.takt(p, n)).1;
    z.gang_ende();
    z.auswahl = None;
    z.meldung = match r {
        Ok(_) => format!("{}: {}", t("In the recycle bin", "Im Papierkorb"), if pfade.len() == 1 { name.to_string() } else { mehrere(pfade) }),
        Err(c) => format!("{was}: {}", fehlertext(c)),
    };
    z.neu_lesen();
}

/// Rückfrage vor dem Löschen von `n` Einträgen (einer: `name`).
fn loeschen_ok(korb: bool, n: usize, name: &str, ordner: bool) -> bool {
    use kern::sprache::Sprache::{Deutsch, Englisch};
    let was = if n == 1 { crate::in_anfuehrung(name) } else { anzahl_text(n) };
    let f = match (kern::sprache::aktuell(), korb, ordner && n == 1) {
        (Englisch, true, _) => format!("Move {was} to the recycle bin?"),
        (Deutsch, true, _) => format!("{was} in den Papierkorb?"),
        (Englisch, false, true) => format!("Delete the folder {was} permanently?"),
        (Englisch, false, false) => format!("Delete {was} permanently?"),
        (Deutsch, false, true) => format!("Ordner {was} endgültig löschen?"),
        (Deutsch, false, false) => format!("{was} endgültig löschen?"),
    };
    frage(t("Delete", "Löschen"), &f, t("Delete", "Löschen"))
}

/// Aus dem Papierkorb: Wiederherstellen.
fn holen(z: &mut Zustand, pfade: &[String]) {
    fuer_alle(z, t("Restore", "Wiederherstellen"), t("Restored", "Wiederhergestellt"), pfade, |z, p| {
        if z.takt(p, 0) { wiederherstellen(&eltern(p), name_von(p)).map(drop) } else { Err(ABGEBROCHEN) }
    });
}

/// Aus dem Papierkorb: Endgültig löschen, nach Rückfrage.
fn endgueltig(z: &mut Zustand, pfade: &[String]) {
    if loeschen_ok(false, pfade.len(), &mehrere(pfade), false) {
        fuer_alle(z, t("Delete", "Löschen"), t("Deleted", "Gelöscht"), pfade, |z, p| {
            loeschen_mit(p, &mut |p, n| z.takt(p, n))?;
            vergessen(&eltern(p), name_von(p))
        });
    }
}

/// Knöpfe im Kopf beim Auswählen.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn auswahl_knopf(z: &mut Zustand, id: u32) {
    let im_korb = ist_korb(&z.pfad);
    let pfade = z.auswahl.clone().unwrap_or_default();
    match id {
        K_FERTIG => z.auswahl = None,
        K_ALLE => {
            // was dem System gehört, nur einzeln; ist alles gewählt: nichts
            let alle: Vec<String> = z.liste.iter().map(|e| z.voll(e)).filter(|p| im_korb || !orte::des_systems(p) && !beim_korb(p)).collect();
            z.auswahl = Some(if alle.iter().all(|p| pfade.contains(p)) { Vec::new() } else { alle });
        }
        _ if pfade.is_empty() => {}
        K_KOPIEREN | K_AUSSCHNEIDEN => {
            z.meldung = format!("{}: {}", if id == K_KOPIEREN { t("Copied", "Kopiert") } else { t("Cut", "Ausgeschnitten") }, mehrere(&pfade));
            z.ablage = Some((pfade, id == K_AUSSCHNEIDEN));
            z.auswahl = None;
        }
        K_HOLEN => holen(z, &pfade),
        K_LOESCHEN if im_korb => endgueltig(z, &pfade),
        K_LOESCHEN => {
            let ordner = z.liste.iter().any(|e| e.ordner && z.voll(e) == pfade[0]);
            entfernen(z, &pfade, &mehrere(&pfade), ordner);
        }
        _ => {}
    }
}

/// Beim Auswählen: Eintrag `i` dazu oder weg.
fn umschalten(z: &mut Zustand, i: usize) {
    let Some(p) = z.liste.get(i).map(|e| z.voll(e)) else { return };
    let a = z.auswahl.get_or_insert_default();
    match a.iter().position(|q| *q == p) {
        Some(j) => {
            a.remove(j);
        }
        None => a.push(p),
    }
}

/// Kontextmenü im Papierkorb.
fn kontext_korb(z: &mut Zustand, i: usize, e: &Eintrag) {
    let m = sys::maus(0);
    let menue = [t("Restore", "Wiederherstellen"), t("Delete permanently", "Endgültig löschen"), t("Select", "Auswählen")];
    let p = [z.voll(e)];
    match kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &menue[..if kern::thema::oldschool() { 2 } else { 3 }]) {
        Some(0) => {
            z.meldung = match wiederherstellen(z.ordner_von(e), &e.name) {
                Ok(p) if kern::thema::oldschool() => format!("{}: {p}", t("Restored", "Wiederhergestellt")),
                Ok(p) => format!("{}: {} / {}", t("Restored", "Wiederhergestellt"), orte::weg_dorthin(&p), orte::name(&p)),
                Err(c) => format!("{}: {}", t("Restore", "Wiederherstellen"), fehlertext(c)),
            };
            z.neu_lesen();
        }
        Some(1) => endgueltig(z, &p),
        Some(2) => umschalten(z, i),
        _ => {}
    }
}

/// Papierkorb öffnen: der des aktuellen Geräts, sonst der interne.
fn korb_oeffnen(z: &mut Zustand) {
    let korb = papierkorb_von(&z.pfad).or_else(|| z.geraete.iter().find_map(|g| papierkorb_von(g.pfad).filter(|_| !g.pfad.starts_with("/sd0"))));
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
        z.gang(t("Empty", "Leeren"));
        let r = z.koerbe.clone().iter().try_for_each(|k| leeren_mit(k, &mut |p, n| z.takt(p, n)));
        z.gang_ende();
        z.meldung = match r {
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
    let korb = papierkorb_von(p).filter(|k| !beruehrt(p, k));
    loeschen_ok(korb.is_some(), 1, name, ordner).then(|| {
        let r = match &korb {
            Some(k) => in_papierkorb(p, k).map(|_| t("In the recycle bin", "Im Papierkorb")),
            None => loeschen(p).map(|()| t("Deleted", "Gelöscht")),
        };
        r.map(|gut| format!("{gut}: {name}")).map_err(|c| format!("{}: {}", t("Delete", "Löschen"), fehlertext(c)))
    })
}

fn kontext(z: &mut Zustand, i: usize) {
    let Some(e) = z.liste.get(i).cloned() else { return };
    if ist_korb(&z.pfad) {
        kontext_korb(z, i, &e);
        return;
    }
    let m = sys::maus(0);
    let menue = [t("Open", "Öffnen"), t("Copy", "Kopieren"), t("Cut", "Ausschneiden"), t("Rename", "Umbenennen"), t("Delete", "Löschen"), t("Select", "Auswählen")];
    let wahl = kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &menue[..if kern::thema::oldschool() { 5 } else { 6 }]);
    let (p, gezeigt) = (verbinden(&z.pfad, &e.name), z.gezeigt(&e));
    match wahl {
        Some(0) => oeffnen(z, &e),
        Some(1) => {
            z.ablage = Some((vec![p], false));
            z.meldung = format!("{}: {gezeigt}", t("Copied", "Kopiert"));
        }
        Some(2) => {
            z.ablage = Some((vec![p], true));
            z.meldung = format!("{}: {gezeigt}", t("Cut", "Ausgeschnitten"));
        }
        Some(3) => {
            let dialog = if e.ordner { name_dialog } else { dateiname_dialog };
            if let Some(neu) = brauchbar(dialog(t("Rename", "Umbenennen"), &e.name))
                && neu != e.name
            {
                z.meldung = if z.vergeben(&neu) && neu.to_lowercase() != e.name.to_lowercase() {
                    format!("{neu} {}", t("already exists", "gibt es schon"))
                } else {
                    match datei::umbenennen(&p, &neu) {
                        datei::OK => format!("{}: {neu}", t("Renamed", "Umbenannt")),
                        c => format!("{}: {}", t("Rename", "Umbenennen"), fehlertext(c)),
                    }
                };
                z.neu_lesen();
                z.zeigen(&neu);
            }
        }
        Some(4) => entfernen(z, &[p], &gezeigt, e.ordner),
        Some(5) => umschalten(z, i),
        _ => {}
    }
}

fn neuer_ordner(z: &mut Zustand) {
    let vorschlag = neuer_name(&z.pfad, t("New folder", "Neuer Ordner")).unwrap_or_default();
    if let Some(n) = brauchbar(titel_dialog(t("New folder", "Neuer Ordner"), &vorschlag)) {
        z.meldung = if z.vergeben(&n) {
            format!("{n} {}", t("already exists", "gibt es schon"))
        } else {
            match datei::ordner_erstellen(&verbinden(&z.pfad, &n)) {
                datei::OK => format!("{}: {n}", t("Created", "Angelegt")),
                c => format!("{}: {}", t("Create", "Anlegen"), fehlertext(c)),
            }
        };
        z.neu_lesen();
        z.zeigen(&n);
    }
}

/// Programm „dateimanager“ (Parameter: Startordner).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let geraete = geraete();
    let a = kern::argumente();
    let start = if !a.is_empty() && art(&a) == Some(true) {
        a
    } else {
        geraete.first().map_or("/sys", |g| g.pfad).to_string()
    };
    let mut z = Zustand {
        pfad: String::new(),
        liste: Vec::new(),
        lauf: Bildlauf::default(),
        meldung: String::new(),
        unlesbar: None,
        ablage: None,
        geraete,
        symbole: Vec::new(),
        ordner: 0,
        ordner_ab: 0,
        stand: 0,
        gewuenscht: None,
        frei: None,
        klein: Listenbilder::default(),
        koerbe: Vec::new(),
        auswahl: None,
        gang: None,
        frisch: Frisch::default(),
    };
    z.oeffne_ordner(start);
    sys::maske(0x27);
    let mut sprache = kern::sprache::aktuell();
    loop {
        match sys::warte_ereignis_max(if z.klein.laedt() { 5 } else { 50 }) {
            1 => {
                z.gewuenscht = None;
                if crate::sprache_neu(&mut sprache) {
                    z.meldung.clear();
                }
                zeichnen(&mut z);
            }
            3 => {
                let k = sys::knopf_id();
                let (id, rechts) = (k >> 8, k & 2 != 0);
                match id {
                    1 => sys::ende(),
                    K_HOCH => {
                        let e = eltern(&z.pfad);
                        // nicht über die Wurzel des Geräts hinaus
                        if z.geraete.iter().any(|g| liegt_in(&e, g.pfad)) {
                            // (wieder dort, wo man hineinging)
                            let kam = z.pfad.clone();
                            z.oeffne_ordner(e);
                            z.zeigen(name_von(&kam));
                            sys::uebergang(20);
                        }
                    }
                    K_NEU => neuer_ordner(&mut z),
                    K_EINFUEGEN => einfuegen(&mut z),
                    K_KORB => korb_oeffnen(&mut z),
                    K_LEEREN => leeren(&mut z),
                    K_ABLAGE_WEG => {
                        z.ablage = None;
                        z.meldung.clear();
                    }
                    K_ALLE..=K_HOLEN => auswahl_knopf(&mut z, id),
                    id if (K_GERAET..K_EINTRAG).contains(&id) => {
                        if let Some(g) = z.geraete.get((id - K_GERAET) as usize) {
                            z.oeffne_ordner(g.pfad.into());
                        }
                    }
                    id if id >= K_EINTRAG && z.auswahl.is_some() => umschalten(&mut z, ((id - K_EINTRAG) % (K_MEHR - K_EINTRAG)) as usize),
                    id if id >= K_MEHR => kontext(&mut z, (id - K_MEHR) as usize),
                    // (wer einen Ordner doppelt antippt, meint nicht auch noch,
                    // was darin an derselben Stelle liegt)
                    id if id >= K_EINTRAG && (rechts || !crate::doppeltipp(z.ordner_ab)) => {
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
                mit_liste(&mut z, |r, lauf, malen| r.rollen(lauf, malen));
            }
            _ => {}
        }
        // Vorschaubilder sind da: nur ihre Zeilen neu
        let neu = z.klein.abholen();
        if !neu.is_empty() && !kern::thema::oldschool() {
            let zeilen: Vec<i32> = (0..).zip(&z.liste).filter(|(_, e)| !e.ordner && neu.contains(&vorschau_schluessel(z.ordner_von(e), e))).map(|(i, _)| i * ZEILE).collect();
            for y in zeilen {
                mit_liste(&mut z, |r, lauf, malen| r.erneuern(lauf, (y, y + ZEILE), malen));
            }
        }
        if z.auffrischen() {
            zeichnen(&mut z);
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
