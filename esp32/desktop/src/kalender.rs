//! A4: Kalender (Auftrag Abschnitt 5) – Monatsansicht, Woche ab Montag,
//! heute hervorgehoben, Wochenende grau. Monat wechseln: nach links/oben
//! wischen = nächster Monat, nach rechts/unten = voriger (ein Wechsel je
//! Wischbewegung), oder die Knöpfe „<“ und „>“; der Monatsname springt
//! zurück auf heute. Links steht die Kalenderwoche (ISO 8601: Woche ab
//! Montag, Woche 1 enthält den ersten Donnerstag des Jahres).
//!
//! Z60: Termine. Tage mit Terminen tragen einen Punkt; ein Tipp auf einen
//! Tag zeigt seine Termine (Zeit, Titel, Erinnerung), „+“ legt einen an
//! (Titel, Uhrzeit, Erinnerung keine/zur Zeit/15 min/1 h/1 Tag vorher),
//! „X“ löscht nach einem zweiten Tipp. Die Erinnerung meldet die
//! Taskleiste (`termine::pruefen`).

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use crate::termine::Termin;
use crate::ui::{self, Lage, Schrift, Zeichen};
use kern::sys;

// Fenster (Arbeitsbereich-Koordinaten)
pub const FX: i32 = 70;
pub const FY: i32 = 2;
pub const FW: i32 = 500;
pub const FH: i32 = 308;
const IW: i32 = FW - 10;

pub const K_ZURUECK: u32 = 2;
pub const K_VOR: u32 = 3;
pub const K_HEUTE: u32 = 4;
/// Tagesansicht: zurück zum Monat, neuer Termin, Löschen (40 + Zeile)
pub const K_MONAT: u32 = 5;
pub const K_NEU: u32 = 6;
pub const K_LOESCHEN: u32 = 40;
/// Tage im Monat: 100 + Tag
pub const K_TAG: u32 = 100;
/// Terminzeilen der Tagesansicht
const ZEILE_Y: i32 = 50;
const ZEILE_H: i32 = 40;
pub const ZEILEN: usize = 5;

/// Kopfzeile, Wochentage, Raster (6 Wochen × 7 Tage)
const KOPF_Y: i32 = 0;
const KOPF_H: i32 = 40;
const TAGE_Y: i32 = 52;
/// Spalte der Kalenderwochen links vom Raster
const KW_X: i32 = 4;
const KW_W: i32 = 38;
pub const RASTER_X: i32 = 44;
pub const RASTER_Y: i32 = 63;
pub const ZELLE_W: i32 = 62;
pub const ZELLE_H: i32 = 32;

/// Angezeigter Monat (Jahr · 12 + Monat − 1) – für Tests und das Board-Log.
static ANGEZEIGT: AtomicU32 = AtomicU32::new(0);
/// Offener Tag (0 = Monatsansicht) – für Tests.
static TAG_OFFEN: AtomicU32 = AtomicU32::new(0);

/// Offener Tag der Tagesansicht (0 = Monat).
pub fn tag_zuletzt() -> u32 {
    TAG_OFFEN.load(Relaxed)
}

/// Zuletzt angezeigter Monat (Jahr, Monat 1..=12); (0, 0) vor dem ersten Bild.
pub fn monat_zuletzt() -> (i64, u32) {
    let a = ANGEZEIGT.load(Relaxed);
    if a == 0 { (0, 0) } else { (i64::from(a / 12), a % 12 + 1) }
}

/// Lage eines Knopfs (x, y, Breite, Höhe; Arbeitsbereich).
pub fn knopf_lage(k: u32) -> Lage {
    match k {
        K_ZURUECK | K_MONAT => (6, KOPF_Y, 48, KOPF_H),
        K_VOR | K_NEU => (IW - 54, KOPF_Y, 48, KOPF_H),
        K_HEUTE => (76, KOPF_Y, IW - 152, KOPF_H),
        k if (K_LOESCHEN..K_LOESCHEN + ZEILEN as u32).contains(&k) => (IW - 54, ZEILE_Y + (k - K_LOESCHEN) as i32 * ZEILE_H, 48, ZEILE_H - 1),
        k if k > K_TAG && k <= K_TAG + 31 => {
            // Zelle des Tages im angezeigten Monat
            let (j, m) = monat_zuletzt();
            if m == 0 {
                return (0, 0, 0, 0);
            }
            let p = erster_spalte(j, m) as i32 + (k - K_TAG) as i32 - 1;
            (RASTER_X + p % 7 * ZELLE_W, RASTER_Y + p / 7 * ZELLE_H, ZELLE_W, ZELLE_H)
        }
        _ => (0, 0, 0, 0),
    }
}

/// Mitte eines Knopfs (Arbeitsbereich) – für Tests und den Autopiloten.
pub fn knopf_mitte(k: u32) -> (i32, i32) {
    let (x, y, w, h) = knopf_lage(k);
    (x + w / 2, y + h / 2)
}

pub(crate) const MONATE: [(&str, &str); 12] = [
    ("January", "Januar"),
    ("February", "Februar"),
    ("March", "März"),
    ("April", "April"),
    ("May", "Mai"),
    ("June", "Juni"),
    ("July", "Juli"),
    ("August", "August"),
    ("September", "September"),
    ("October", "Oktober"),
    ("November", "November"),
    ("December", "Dezember"),
];

pub(crate) const WOCHENTAGE: [(&str, &str); 7] = [("Mo", "Mo"), ("Tu", "Di"), ("We", "Mi"), ("Th", "Do"), ("Fr", "Fr"), ("Sa", "Sa"), ("Su", "So")];

/// Tage im Monat.
pub fn tage_im_monat(j: i64, m: u32) -> u32 {
    let (nj, nm) = if m == 12 { (j + 1, 1) } else { (j, m + 1) };
    (kern::zeit::tage_aus_datum(nj, nm, 1) - kern::zeit::tage_aus_datum(j, m, 1)) as u32
}

/// Spalte des Ersten (0 = Montag).
pub fn erster_spalte(j: i64, m: u32) -> u32 {
    (kern::zeit::wochentag(kern::zeit::tage_aus_datum(j, m, 1)) + 6) % 7
}

/// Kalenderwoche nach ISO 8601 des Tages `tage` (Tage seit 1970).
pub fn kalenderwoche(tage: i64) -> u32 {
    // Donnerstag derselben Woche bestimmt das Jahr der Woche
    let donnerstag = tage - i64::from((kern::zeit::wochentag(tage) + 6) % 7) + 3;
    let (j, _, _) = kern::zeit::datum_aus_tagen(donnerstag);
    ((donnerstag - kern::zeit::tage_aus_datum(j, 1, 1)) / 7 + 1) as u32
}

/// Monat verschieben.
fn verschieben(j: i64, m: u32, d: i32) -> (i64, u32) {
    let i = j * 12 + i64::from(m) - 1 + i64::from(d);
    (i.div_euclid(12), i.rem_euclid(12) as u32 + 1)
}

/// Heute (lokal); vor dem Stellen der Uhr: None.
fn heute() -> Option<(i64, u32, u32)> {
    let t = kern::zeit::unix();
    (t >= crate::konfig::UHR_GUELTIG_AB).then(|| kern::zeit::datum_aus_tagen(kern::zeit::lokal(t).div_euclid(86_400)))
}

/// Runder Knopf mit Zeichen (Monat vor und zurück, Neu).
fn knopf(k: u32, was: Zeichen) {
    let l = knopf_lage(k);
    if kern::thema::oldschool() {
        // früher: breite Tasten mit grossem Zeichen
        let (farbe, s, schrift) = match was {
            Zeichen::Plus => (0x2E9E6F, "+", 0xFFFFFF),
            Zeichen::Vor => (0xC9D6EA, ">", kern::thema::alt(0x202020)),
            _ => (0xC9D6EA, "<", kern::thema::alt(0x202020)),
        };
        sys::malen(|z| {
            ui::alt_knopf(z, l, farbe);
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::Riesig, s, schrift);
        });
        return ui::ziel(k, l);
    }
    sys::malen(|z| ui::z_rund(z, ui::farben(), l.0 + l.2 / 2, l.1 + l.3 / 2, 18, was));
    ui::ziel(k, l);
}

fn zeichnen(j: i64, m: u32, termine: &[Termin]) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xF4F4F4), 0, Some(kern::sprache::t("Calendar", "Kalender")));
    ui::seite();
    knopf(K_ZURUECK, Zeichen::Zurueck);
    knopf(K_VOR, Zeichen::Vor);
    ui::ziel(K_HEUTE, knopf_lage(K_HEUTE));
    let (en, de) = MONATE[(m - 1) as usize];
    let heute = heute();
    let erster = erster_spalte(j, m) as i32;
    let tag1 = kern::zeit::tage_aus_datum(j, m, 1);
    let tage = tage_im_monat(j, m) as i32;
    let zeilen = (erster + tage - 1) / 7 + 1;
    let titel = format!("{} {j}", kern::sprache::t(en, de));
    let alt = kern::thema::oldschool();
    sys::malen(|z| {
        if alt {
            ui::alt_knopf(z, knopf_lage(K_HEUTE), 0xF4F4F4);
        }
        ui::z_mitte(z, 76, KOPF_Y + KOPF_H / 2, IW - 152, if alt { Schrift::Riesig } else { Schrift::Titel }, &titel, f.text);
        for (i, (en, de)) in WOCHENTAGE.iter().enumerate() {
            ui::z_mitte(z, RASTER_X + i as i32 * ZELLE_W, TAGE_Y, ZELLE_W, Schrift::KleinFett, kern::sprache::t(en, de), if i >= 5 && alt { f.text3 } else { f.text2 });
        }
        // Kalenderwochen: Kopf und je Zeile die Woche ihres Montags
        ui::z_mitte(z, KW_X, TAGE_Y, KW_W, Schrift::Klein, kern::sprache::t("Wk", "KW"), if alt { f.text3 } else { f.text2 });
        for ze in 0..zeilen {
            let montag = tag1 - i64::from(erster) + i64::from(ze) * 7;
            let y = RASTER_Y + ze * ZELLE_H;
            let woche = kalenderwoche(montag).to_string();
            if alt {
                ui::alt_rechteck(z, (KW_X + 2, y + 3, KW_W - 4, ZELLE_H - 6), 0xE4E9F2);
                ui::z_mitte(z, KW_X, y + ZELLE_H / 2, KW_W, Schrift::Klein, &woche, kern::thema::alt(0x5A6A86));
                continue;
            }
            ui::z_mitte(z, KW_X, y + ZELLE_H / 2, KW_W, Schrift::Klein, &woche, f.text2);
            ui::z_linie(z, f, RASTER_X, y, 7 * ZELLE_W);
        }
    });
    sys::malen(|z| {
        for d in 1..=tage {
            let p = erster + d - 1;
            let (sp, ze) = (p % 7, p / 7);
            let (cx, cy) = (RASTER_X + sp * ZELLE_W + ZELLE_W / 2, RASTER_Y + ze * ZELLE_H + ZELLE_H / 2);
            let ist_heute = heute == Some((j, m, d as u32));
            if ist_heute {
                let b = if alt { ZELLE_W / 2 - 6 } else { 15 };
                ui::z_schleier(z, (cx - b, cy - 15, 2 * b, 30), 15, (kern::thema::akzent(), 256));
            }
            let farbe = if ist_heute {
                0xFFFFFF
            } else if sp >= 5 {
                if alt { f.text3 } else { f.text2 }
            } else {
                f.text
            };
            ui::z_mitte(z, cx - 20, cy, 40, if ist_heute { Schrift::TextFett } else { Schrift::Text }, &d.to_string(), farbe);
            // Punkt neben Tagen mit Terminen
            if termine.iter().any(|t| t.tag == tag1 + i64::from(d) - 1) {
                ui::z_schleier(z, (cx + 17, cy - 3, 6, 6), 3, (f.rot, 256));
            }
        }
    });
    for d in 1..=tage {
        // Z60: Tag antippen öffnet seine Termine
        let p = erster + d - 1;
        ui::ziel(K_TAG + d as u32, (RASTER_X + p % 7 * ZELLE_W, RASTER_Y + p / 7 * ZELLE_H, ZELLE_W, ZELLE_H));
    }
    sys::neuzeichnen(2);
    TAG_OFFEN.store(0, Relaxed);
    ANGEZEIGT.store((j * 12 + i64::from(m) - 1) as u32, Relaxed);
    sys::debug_text(&format!("Kalender: {titel}"));
}

/// Termine eines Tages (sortiert nach Zeit) mit ihrem Index in `alle`.
fn am_tag(alle: &[Termin], tag: i64) -> Vec<(usize, &Termin)> {
    alle.iter().enumerate().filter(|(_, t)| t.tag == tag).collect()
}

struct Tag {
    d: u32,
    oben: usize,
    loeschen: Option<usize>,
    /// Text und ob es gut ging
    meldung: Option<(String, bool)>,
}

fn zeichnen_tag(j: i64, m: u32, tag: &Tag, termine: &[Termin]) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xF4F4F4), 0, Some(kern::sprache::t("Calendar", "Kalender")));
    ui::seite();
    let tage = kern::zeit::tage_aus_datum(j, m, tag.d);
    let wt = LANG[(tage + 3).rem_euclid(7) as usize];
    knopf(K_MONAT, Zeichen::Zurueck);
    sys::zurueck_setzen(K_MONAT);
    knopf(K_NEU, Zeichen::Plus);
    let datum = format!("{}, {:02}.{m:02}.{j}", kern::sprache::t(wt.0, wt.1), tag.d);
    ui::mitte(76, KOPF_Y + KOPF_H / 2, IW - 152, Schrift::Titel, &datum, f.text);
    let liste = am_tag(termine, tage);
    let alt = kern::thema::oldschool();
    if liste.is_empty() && alt {
        ui::text(12, ZEILE_Y + 18, IW - 24, Schrift::Text, kern::sprache::t("No appointments.", "Keine Termine."), f.text2);
        ui::text(12, ZEILE_Y + 38, IW - 24, Schrift::Text, kern::sprache::t("Add one with +.", "Mit + einen anlegen."), f.text2);
    } else if liste.is_empty() {
        sys::malen(|z| {
            ui::z_schleier(z, (IW / 2 - 28, 82, 56, 56), 28, f.fuellung);
            ui::z_zeichen(z, IW / 2, 110, 24, Zeichen::Kalender, f.text2);
            ui::z_mitte(z, 0, 162, IW, Schrift::TextFett, kern::sprache::t("No appointments", "Keine Termine"), f.text);
            ui::z_mitte(z, 0, 184, IW, Schrift::Klein, kern::sprache::t("Tap + to add one", "Mit + einen anlegen"), f.text2);
        });
    }
    let sichtbar: Vec<_> = liste.iter().skip(tag.oben).take(ZEILEN).map(|t| t.1).collect();
    for (k, termin) in sichtbar.iter().enumerate() {
        let y = ZEILE_Y + k as i32 * ZEILE_H;
        let cy = y + ZEILE_H / 2;
        let sicher = tag.loeschen == Some(tag.oben + k);
        let erinnerung = termin.vorher.map(|_| crate::termine::vorlauf_text(termin.vorher));
        let id = K_LOESCHEN + k as u32;
        sys::malen(|z| {
            if alt {
                // Zeilen abwechselnd getönt, Löschen als Knopf
                ui::alt_rechteck(z, (4, y + 1, IW - 8, ZEILE_H - 2), if k % 2 == 0 { 0xFFFFFF } else { 0xECEFF4 });
                let (x, y, w, h) = knopf_lage(id);
                ui::z_knopf(z, f, (x, y + 2, w - 4, h - 4), if sicher { ui::Art::Gefahr } else { ui::Art::Normal }, None, if sicher { "?" } else { "X" });
            } else {
                ui::z_schleier(z, (10, y + 8, 3, ZEILE_H - 16), 1, (kern::thema::akzent(), 256));
            }
            ui::z_text(z, if alt { 10 } else { 22 }, cy, 60, Schrift::TextFett, &termin.zeit_text(), if alt { kern::thema::akzent_text() } else { f.text });
            let b = IW - 80 - 64;
            match erinnerung {
                Some(e) => {
                    ui::z_text(z, 80, cy - 8, b, Schrift::Text, &termin.titel, f.text);
                    ui::z_text(z, 80, cy + 10, b, Schrift::Klein, e, f.text2);
                }
                None => {
                    ui::z_text(z, 80, cy, b, Schrift::Text, &termin.titel, f.text);
                }
            }
            if alt {
                return;
            }
            if sicher {
                ui::z_schleier(z, (IW - 48, cy - 17, 36, 34), 17, (f.rot, 256));
            }
            ui::z_zeichen(z, IW - 30, cy, 20, if sicher { Zeichen::Haken } else { Zeichen::Papierkorb }, if sicher { 0xFFFFFF } else { f.text2 });
            if k + 1 < sichtbar.len() {
                ui::z_linie(z, f, 22, y + ZEILE_H - 1, IW - 40);
            }
        });
        ui::ziel(id, knopf_lage(id));
    }
    let hoch = ZEILEN as i32 * ZEILE_H;
    sys::malen(|z| ui::z_bildlauf(z, f, (IW - 5, ZEILE_Y + 4, 3, hoch - 8), liste.len() as i32, ZEILEN as i32, tag.oben as i32));
    if let Some((s, gut)) = &tag.meldung {
        let l = (10, FH - 53 - 36, IW - 20, 32);
        ui::grund(l);
        ui::meldung(l, s, *gut);
    }
    sys::neuzeichnen(2);
    TAG_OFFEN.store(tag.d, Relaxed);
}

/// Wochentage ausgeschrieben, ab Montag.
const LANG: [(&str, &str); 7] =
    [("Monday", "Montag"), ("Tuesday", "Dienstag"), ("Wednesday", "Mittwoch"), ("Thursday", "Donnerstag"), ("Friday", "Freitag"), ("Saturday", "Samstag"), ("Sunday", "Sonntag")];

/// Neuer Termin am Tag `tage`: Titel, Uhrzeit, Erinnerung.
fn neuer_termin(tage: i64, tag: &mut Tag) {
    use kern::sprache::t;
    let Some(titel) = crate::dateimanager::name_dialog(t("New appointment", "Neuer Termin"), "") else { return };
    let Some(zeit) = crate::dateimanager::name_dialog(t("Time (e.g. 14:30)", "Uhrzeit (z. B. 14:30)"), "") else { return };
    let Some(minute) = crate::termine::zeit_lesen(&zeit) else {
        tag.meldung = Some((t("Invalid time", "Ungültige Uhrzeit").into(), false));
        return;
    };
    let namen: Vec<&str> = crate::termine::VORLAEUFE.iter().map(|v| crate::termine::vorlauf_text(*v)).collect();
    let (x, y, _, _) = knopf_lage(K_NEU);
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let wahl = kolibri::dialog::kontextmenue(FX + 5 + x - 120, FY + skin + y, &namen);
    let vorher = wahl.and_then(|i| crate::termine::VORLAEUFE.get(i).copied()).flatten();
    if crate::termine::alle().len() >= crate::termine::MAX {
        tag.meldung = Some((t("Too many appointments", "Zu viele Termine").into(), false));
        return;
    }
    let neu = Termin { tag: tage, minute, vorher, titel: titel.replace(['\n', '\r'], " ") };
    let gespeichert = crate::termine::aendern(|v| {
        v.push(neu);
        v.sort_by_key(|t| (t.tag, t.minute));
    });
    tag.meldung = Some(if gespeichert {
        (format!("{} {:02}:{:02}", t("Saved:", "Gespeichert:"), minute / 60, minute % 60), true)
    } else {
        (t("Could not save", "Speichern fehlgeschlagen").into(), false)
    });
    sys::debug_text(&format!("Kalender: Termin {:02}:{:02} {titel} ({vorher:?})", minute / 60, minute % 60));
}

/// Programm „kalender“.
pub fn programm() {
    // Ereignisse: Neuzeichnen, Tasten, Knöpfe, Maus (Wischen = Scrollen)
    sys::maske(0x27);
    let (mut j, mut m) = heute().map_or((2026, 1), |(j, m, _)| (j, m));
    let stand = || crate::termine::GEAENDERT.load(core::sync::atomic::Ordering::Relaxed);
    let mut gelesen = stand();
    let mut termine = crate::termine::alle();
    let mut tag: Option<Tag> = None;
    // Z143: Argument = Tag seit 1970 (Treffer der Suche)
    if let Ok(t) = kern::argumente().trim().parse::<i64>()
        && (0..100_000).contains(&t)
    {
        let d;
        (j, m, d) = kern::zeit::datum_aus_tagen(t);
        tag = Some(Tag { d, oben: 0, loeschen: None, meldung: None });
    }
    // Wischen: Summe der Scrollschritte einer Bewegung, ein Wechsel je Bewegung
    let (mut wisch, mut wisch_t, mut fertig) = (0i32, 0u32, false);
    loop {
        let mut neu = None;
        let mut neu_zeichnen = false;
        match sys::warte_ereignis_max(100) {
            1 => neu_zeichnen = true,
            2 => {
                // Pfeiltasten/Bild auf/ab wechseln den Monat
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    match (c >> 8) & 0xFF {
                        // Escape: aus dem Tag zurück
                        27 if tag.is_some() => {
                            tag = None;
                            neu_zeichnen = true;
                        }
                        // links, oben, Bild auf
                        176 | 178 | 184 if tag.is_none() => neu = Some(verschieben(j, m, -1)),
                        // rechts, unten, Bild ab
                        179 | 177 | 183 if tag.is_none() => neu = Some(verschieben(j, m, 1)),
                        _ => {}
                    }
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                let loeschen_vorher = tag.as_mut().and_then(|t| t.loeschen.take());
                match (id, tag.as_mut()) {
                    (1, _) => return,
                    (K_MONAT, Some(_)) => tag = None,
                    (K_NEU, Some(t)) => {
                        neuer_termin(kern::zeit::tage_aus_datum(j, m, t.d), t);
                    }
                    (k, Some(t)) if (K_LOESCHEN..K_LOESCHEN + ZEILEN as u32).contains(&k) => {
                        let zeile = t.oben + (k - K_LOESCHEN) as usize;
                        let tage = kern::zeit::tage_aus_datum(j, m, t.d);
                        if loeschen_vorher == Some(zeile) {
                            if let Some(&(i, _)) = am_tag(&termine, tage).get(zeile) {
                                let weg = termine[i].clone();
                                let gut = crate::termine::aendern(|v| {
                                    if let Some(i) = v.iter().position(|t| *t == weg) {
                                        v.remove(i);
                                    }
                                });
                                t.meldung = Some(if gut { (format!("{} {}", kern::sprache::t("Deleted:", "Gelöscht:"), weg.titel), true) } else { (kern::sprache::t("Could not save", "Speichern fehlgeschlagen").into(), false) });
                            }
                        } else {
                            t.loeschen = Some(zeile);
                            t.meldung = None;
                        }
                    }
                    (K_ZURUECK, None) => {
                        neu = Some(verschieben(j, m, -1));
                        sys::uebergang(24);
                    }
                    (K_VOR, None) => {
                        neu = Some(verschieben(j, m, 1));
                        sys::uebergang(-24);
                    }
                    (K_HEUTE, None) => neu = heute().map(|(j, m, _)| (j, m)),
                    (k, None) if k > K_TAG && k <= K_TAG + tage_im_monat(j, m) => {
                        tag = Some(Tag { d: k - K_TAG, oben: 0, loeschen: None, meldung: None });
                    }
                    _ => {}
                }
                neu_zeichnen = true;
            }
            6 => {
                let s = sys::maus(7);
                let (sx, sy) = ((s >> 16) as i16 as i32, s as i16 as i32);
                if let Some(t) = tag.as_mut() {
                    // Tagesansicht: senkrecht blättern
                    if sy != 0 {
                        let n = am_tag(&termine, kern::zeit::tage_aus_datum(j, m, t.d)).len();
                        let oben = (t.oben as i32 + sy.signum()).clamp(0, n.saturating_sub(ZEILEN) as i32) as usize;
                        if oben != t.oben {
                            t.oben = oben;
                            neu_zeichnen = true;
                        }
                    }
                } else if sx != 0 || sy != 0 {
                    let jetzt = sys::zeitzaehler();
                    if jetzt.wrapping_sub(wisch_t) > 30 {
                        wisch = 0;
                        fertig = false;
                    }
                    wisch_t = jetzt;
                    // nach links/oben wischen (Inhalt weiter) = nächster Monat
                    wisch += if sx.abs() >= sy.abs() { sx } else { sy };
                    if !fertig && wisch.abs() >= 5 {
                        fertig = true;
                        neu = Some(verschieben(j, m, wisch.signum()));
                        sys::uebergang(-24 * wisch.signum());
                    }
                }
            }
            _ => {}
        }
        // Z172: gespeichert, hier oder in einem zweiten Kalenderfenster
        if gelesen != stand() {
            gelesen = stand();
            termine = crate::termine::alle();
            if let Some(t) = tag.as_mut() {
                t.loeschen = None;
                t.oben = t.oben.min(am_tag(&termine, kern::zeit::tage_aus_datum(j, m, t.d)).len().saturating_sub(ZEILEN));
            }
            neu_zeichnen = true;
        }
        if let Some((nj, nm)) = neu
            && (nj, nm) != (j, m)
        {
            (j, m) = (nj, nm);
            neu_zeichnen = true;
        }
        if neu_zeichnen {
            match &tag {
                Some(t) => zeichnen_tag(j, m, t, &termine),
                None => zeichnen(j, m, &termine),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monate_und_wochentage() {
        assert_eq!(tage_im_monat(2026, 2), 28);
        assert_eq!(tage_im_monat(2028, 2), 29);
        assert_eq!(tage_im_monat(2026, 11), 30);
        assert_eq!(tage_im_monat(2026, 12), 31);
        // 1.11.2026 ist ein Sonntag, 1.12.2026 ein Dienstag
        assert_eq!(erster_spalte(2026, 11), 6);
        assert_eq!(erster_spalte(2026, 12), 1);
        assert_eq!(verschieben(2026, 12, 1), (2027, 1));
        assert_eq!(verschieben(2026, 1, -1), (2025, 12));
        assert_eq!(verschieben(2026, 11, -13), (2025, 10));
    }

    /// ISO-Kalenderwochen an den Jahresgrenzen.
    #[test]
    fn kalenderwochen() {
        let kw = |j, m, d| kalenderwoche(kern::zeit::tage_aus_datum(j, m, d));
        assert_eq!(kw(2026, 12, 20), 51, "Sonntag 20.12.2026");
        assert_eq!(kw(2026, 12, 21), 52);
        assert_eq!(kw(2026, 1, 1), 1, "Do 1.1.2026");
        assert_eq!(kw(2027, 1, 1), 53, "Fr 1.1.2027 gehört zu KW 53/2026");
        assert_eq!(kw(2027, 1, 4), 1);
        assert_eq!(kw(2024, 12, 30), 1, "Mo 30.12.2024 ist KW 1/2025");
        assert_eq!(kw(2021, 1, 3), 53, "So 3.1.2021: KW 53/2020");
    }
}
