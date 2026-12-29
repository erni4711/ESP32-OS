//! A4: Kalender (Auftrag Abschnitt 5) – Monatsansicht, Woche ab Montag,
//! heute hervorgehoben, Wochenende grau. Monat wechseln: nach links/oben
//! wischen = nächster Monat, nach rechts/unten = voriger (ein Wechsel je
//! Wischbewegung), oder die Knöpfe „<“ und „>“; „Heute“ (im Stil „KolibriOS“
//! der Monatsname) springt zurück. Am Finger wandert der Monat mit
//! ([`kern::blaettern`]). Links steht die Kalenderwoche (ISO 8601: Woche ab
//! Montag, Woche 1 enthält den ersten Donnerstag des Jahres).
//!
//! Z60: Termine. Tage mit Terminen tragen einen Punkt; ein Tipp auf einen
//! Tag zeigt seine Termine (Zeit, Titel, Erinnerung), „+“ legt einen an
//! (Titel, Uhrzeit, Erinnerung keine/zur Zeit/15 min/1 h/1 Tag vorher),
//! „X“ löscht nach einem zweiten Tipp. Die Erinnerung meldet die
//! Taskleiste (`termine::pruefen`).

use kern::ordnen::Ordnen;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use crate::termine::Termin;
use crate::ui::{self, Lage, Schrift, Zeichen};
use kern::{blaettern, sys};

/// Fenster: über den ganzen Schirm, damit die Tage zum Tippen gross genug sind;
/// im Stil „KolibriOS“ wie früher.
pub fn fensterlage() -> Lage {
    if kern::thema::oldschool() { (70, 2, 500, 308) } else { (10, 0, 620, kern::fenster::hoehe() - crate::shell::LEISTE_H) }
}

/// Breite und Höhe des Arbeitsbereichs.
fn innen() -> (i32, i32) {
    let (_, _, w, h) = fensterlage();
    (w - 10, h - 53)
}

pub const K_ZURUECK: u32 = 2;
pub const K_VOR: u32 = 3;
pub const K_HEUTE: u32 = 4;
/// Tagesansicht: zurück zum Monat, neuer Termin, Löschen (40 + Zeile)
pub const K_MONAT: u32 = 5;
pub const K_NEU: u32 = 6;
/// Monat, solange ein Termin einen neuen Tag bekommt: abbrechen
pub const K_ABBRECHEN: u32 = 7;
pub const K_LOESCHEN: u32 = 40;
/// Zeile eines Termins: Menü zum Ändern
pub const K_TERMIN: u32 = 50;
/// Tage im Monat: 100 + Tag
pub const K_TAG: u32 = 100;
/// Terminzeilen der Tagesansicht
const ZEILE_Y: i32 = 50;
const ZEILE_H: i32 = 40;
pub const ZEILEN: usize = 5;

/// Kopfzeile
const KOPF_Y: i32 = 0;
const KOPF_H: i32 = 40;
/// Spalte der Kalenderwochen links vom Raster, Breite eines Tages
const KW_W: i32 = 38;
/// Linke Kante von Monat und Knöpfen neben dem Raster: unter dem Fenstertitel.
const LINKS: i32 = 10;
const ZELLE_W: i32 = 62;

/// Raster der Tage (x, y, Höhe einer Woche); darüber die Wochentage, links die
/// Kalenderwochen.
fn raster(j: i64, m: u32) -> (i32, i32, i32) {
    if kern::thema::oldschool() {
        // unter der Kopfzeile, immer Platz für sechs Wochen
        return (44, 63, 32);
    }
    // Monat und Knöpfe stehen links daneben: Auch sechs Wochen sind so
    // mindestens 40 Punkte hoch
    let oben = 17;
    let wochen = (erster_spalte(j, m) + tage_im_monat(j, m)).div_ceil(7) as i32;
    (172, oben, ((innen().1 - oben - 2) / wochen).min(52))
}

/// Was beim Blättern wandert: die Wochen samt ihren Nummern. Monat, Knöpfe
/// und Wochentage stehen daneben und darüber.
fn blatt(j: i64, m: u32) -> Lage {
    let ((x, y, _), (w, h)) = (raster(j, m), innen());
    (x - KW_W - 2, y, w - (x - KW_W - 2), h - y)
}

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
    let iw = innen().0;
    let alt = kern::thema::oldschool();
    match k {
        // neben dem Raster, unter Monat und Jahr (die Kreise der Pfeile, 36
        // Punkte breit, beginnen und enden mit „Heute“)
        K_ZURUECK if !alt => (0, 62, 56, 48),
        K_VOR if !alt => (60, 62, 56, 48),
        K_HEUTE if !alt => (LINKS, 118, 96, 42),
        K_ABBRECHEN => (LINKS, 212, 108, 42),
        K_ZURUECK | K_MONAT => (6, KOPF_Y, 48, KOPF_H),
        K_VOR | K_NEU => (iw - 54, KOPF_Y, 48, KOPF_H),
        K_HEUTE => (76, KOPF_Y, iw - 152, KOPF_H),
        k if (K_TERMIN..K_TERMIN + ZEILEN as u32).contains(&k) => (10, ZEILE_Y + (k - K_TERMIN) as i32 * ZEILE_H, iw - 70, ZEILE_H - 1),
        k if (K_LOESCHEN..K_LOESCHEN + ZEILEN as u32).contains(&k) => (iw - 54, ZEILE_Y + (k - K_LOESCHEN) as i32 * ZEILE_H, 48, ZEILE_H - 1),
        k if k > K_TAG && k <= K_TAG + 31 => {
            // Zelle des Tages im angezeigten Monat
            let (j, m) = monat_zuletzt();
            if m == 0 {
                return (0, 0, 0, 0);
            }
            let p = erster_spalte(j, m) as i32 + (k - K_TAG) as i32 - 1;
            let (x, y, h) = raster(j, m);
            (x + p % 7 * ZELLE_W, y + p / 7 * h, ZELLE_W, h)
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
pub(crate) fn heute() -> Option<(i64, u32, u32)> {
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

fn fenster() {
    sys::fenster_fuellend(fensterlage(), ui::fenstergrund(0xF4F4F4), kern::sprache::t("Calendar", "Kalender"));
    ui::seite();
}

/// `verschiebt`: Der nächste Tipp gibt einem Termin seinen neuen Tag.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn zeichnen(j: i64, m: u32, termine: &[Termin], verschiebt: bool) {
    let f = ui::farben();
    sys::neuzeichnen(1);
    fenster();
    if verschiebt {
        let satz = [kern::sprache::t("Tap the", "Neuen Tag"), kern::sprache::t("new day", "antippen")];
        if kern::thema::oldschool() {
            sys::titel(&satz.join(" "));
        } else {
            for (i, s) in satz.into_iter().enumerate() {
                ui::text(LINKS, 176 + 18 * i as i32, 120, Schrift::TextFett, s, kern::thema::akzent_text());
            }
            ui::knopf(K_ABBRECHEN, knopf_lage(K_ABBRECHEN), ui::Art::Normal, kern::sprache::t("Cancel", "Abbrechen"));
        }
    }
    knopf(K_ZURUECK, Zeichen::Zurueck);
    knopf(K_VOR, Zeichen::Vor);
    let (en, de) = MONATE[(m - 1) as usize];
    let heute = heute();
    let erster = erster_spalte(j, m) as i32;
    let tag1 = kern::zeit::tage_aus_datum(j, m, 1);
    let tage = tage_im_monat(j, m) as i32;
    let zeilen = (erster + tage - 1) / 7 + 1;
    let monat = kern::sprache::t(en, de);
    let titel = format!("{monat} {j}");
    let alt = kern::thema::oldschool();
    let (rx, ry, zh) = raster(j, m);
    let kw_x = rx - KW_W - 2;
    if alt {
        ui::ziel(K_HEUTE, knopf_lage(K_HEUTE));
    } else if heute.is_some_and(|h| (h.0, h.1) != (j, m)) {
        ui::knopf(K_HEUTE, knopf_lage(K_HEUTE), ui::Art::Normal, kern::sprache::t("Today", "Heute"));
    }
    sys::malen(|z| {
        if alt {
            let l = knopf_lage(K_HEUTE);
            ui::alt_knopf(z, l, 0xF4F4F4);
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::Riesig, &titel, f.text);
        } else {
            ui::z_text(z, LINKS, 18, 120, Schrift::Titel, monat, f.text);
            ui::z_text(z, LINKS, 42, 120, Schrift::Text, &j.to_string(), f.text2);
        }
        let tage_y = ry - if alt { 11 } else { 9 };
        for (i, (en, de)) in WOCHENTAGE.iter().enumerate() {
            ui::z_mitte(z, rx + i as i32 * ZELLE_W, tage_y, ZELLE_W, Schrift::KleinFett, kern::sprache::t(en, de), if i >= 5 && alt { f.text3 } else { f.text2 });
        }
        // Kalenderwochen: Kopf und je Zeile die Woche ihres Montags
        ui::z_mitte(z, kw_x, tage_y, KW_W, Schrift::Klein, kern::sprache::t("Wk", "KW"), if alt { f.text3 } else { f.text2 });
        for ze in 0..zeilen {
            let montag = tag1 - i64::from(erster) + i64::from(ze) * 7;
            let y = ry + ze * zh;
            let woche = kalenderwoche(montag).to_string();
            if alt {
                ui::alt_rechteck(z, (kw_x + 2, y + 3, KW_W - 4, zh - 6), 0xE4E9F2);
                ui::z_mitte(z, kw_x, y + zh / 2, KW_W, Schrift::Klein, &woche, kern::thema::alt(0x5A6A86));
                continue;
            }
            ui::z_mitte(z, kw_x, y + zh / 2, KW_W, Schrift::Klein, &woche, f.text2);
            ui::z_linie(z, f, rx, y, 7 * ZELLE_W);
        }
    });
    sys::malen(|z| {
        for d in 1..=tage {
            let p = erster + d - 1;
            let (sp, ze) = (p % 7, p / 7);
            let (cx, cy) = (rx + sp * ZELLE_W + ZELLE_W / 2, ry + ze * zh + zh / 2);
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
        ui::ziel(K_TAG + d as u32, (rx + p % 7 * ZELLE_W, ry + p / 7 * zh, ZELLE_W, zh));
    }
    blaettern::anmelden(blatt(j, m), true, true, None);
    sys::neuzeichnen(2);
    blaettern::vorbereiten();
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
    /// Zeile, die „nochmals tippen“ fragt, und seit wann
    loeschen: Option<(usize, u32)>,
    /// Text und ob es gut ging
    meldung: Option<(String, bool)>,
}

impl Tag {
    fn neu(d: u32) -> Tag {
        Tag { d, oben: 0, loeschen: None, meldung: None }
    }
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn zeichnen_tag(j: i64, m: u32, tag: &Tag, termine: &[Termin]) {
    let f = ui::farben();
    let (iw, ih) = innen();
    sys::neuzeichnen(1);
    fenster();
    let tage = kern::zeit::tage_aus_datum(j, m, tag.d);
    let wt = LANG[(tage + 3).rem_euclid(7) as usize];
    // (ein Wisch zur Seite wechselt den Tag wie sonst den Monat)
    blaettern::anmelden((0, KOPF_H, iw, ih - KOPF_H), true, true, None);
    knopf(K_MONAT, Zeichen::Zurueck);
    sys::zurueck_setzen(K_MONAT);
    knopf(K_NEU, Zeichen::Plus);
    let datum = format!("{}, {:02}.{m:02}.{j}", kern::sprache::t(wt.0, wt.1), tag.d);
    ui::mitte(76, KOPF_Y + KOPF_H / 2, iw - 152, Schrift::Titel, &datum, f.text);
    let liste = am_tag(termine, tage);
    let alt = kern::thema::oldschool();
    if liste.is_empty() && alt {
        ui::text(12, ZEILE_Y + 18, iw - 24, Schrift::Text, kern::sprache::t("No appointments.", "Keine Termine."), f.text2);
        ui::text(12, ZEILE_Y + 38, iw - 24, Schrift::Text, kern::sprache::t("Add one with +.", "Mit + einen anlegen."), f.text2);
    } else if liste.is_empty() {
        crate::netzwerk::leerzustand((0, 66, iw, 160), Zeichen::Kalender, kern::sprache::t("No appointments", "Keine Termine"), kern::sprache::t("Tap + to add one.", "Mit + einen anlegen."), false);
    }
    let sichtbar: Vec<_> = liste.iter().skip(tag.oben).take(ZEILEN).map(|t| t.1).collect();
    for (k, termin) in sichtbar.iter().enumerate() {
        let y = ZEILE_Y + k as i32 * ZEILE_H;
        let cy = y + ZEILE_H / 2;
        let sicher = tag.loeschen.is_some_and(|l| l.0 == tag.oben + k);
        let erinnerung = termin.vorher.map(|_| crate::termine::vorlauf_text(termin.vorher));
        let id = K_LOESCHEN + k as u32;
        sys::malen(|z| {
            if alt {
                // Zeilen abwechselnd getönt, Löschen als Knopf
                ui::alt_rechteck(z, (4, y + 1, iw - 8, ZEILE_H - 2), if k % 2 == 0 { 0xFFFFFF } else { 0xECEFF4 });
                let (x, y, w, h) = knopf_lage(id);
                ui::z_knopf(z, f, (x, y + 2, w - 4, h - 4), if sicher { ui::Art::Gefahr } else { ui::Art::Normal }, None, if sicher { "?" } else { "X" });
            } else {
                ui::z_schleier(z, (10, y + 8, 3, ZEILE_H - 16), 1, (kern::thema::akzent(), 256));
            }
            ui::z_text(z, if alt { 10 } else { 22 }, cy, 60, Schrift::TextFett, &termin.zeit_text(), if alt { kern::thema::akzent_text() } else { f.text });
            let b = iw - 80 - 64;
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
                ui::z_schleier(z, (iw - 48, cy - 17, 36, 34), 17, (f.rot, 256));
            }
            ui::z_zeichen(z, iw - 30, cy, 20, if sicher { Zeichen::Haken } else { Zeichen::Papierkorb }, if sicher { 0xFFFFFF } else { f.text2 });
            if k + 1 < sichtbar.len() {
                ui::z_linie(z, f, 22, y + ZEILE_H - 1, iw - 40);
            }
        });
        ui::ziel(K_TERMIN + k as u32, knopf_lage(K_TERMIN + k as u32));
        ui::ziel(id, knopf_lage(id));
    }
    let hoch = ZEILEN as i32 * ZEILE_H;
    sys::malen(|z| ui::z_bildlauf(z, f, (iw - 5, ZEILE_Y + 4, 3, hoch - 8), liste.len() as i32, ZEILEN as i32, tag.oben as i32));
    if let Some((s, gut)) = &tag.meldung {
        // (sind alle Zeilen voll, oben: Unten läge sie auf dem letzten Termin)
        let l = if sichtbar.len() == ZEILEN { (66, KOPF_Y + 4, iw - 132, 32) } else { (10, ih - 36, iw - 20, 32) };
        ui::grund(l);
        ui::meldung(l, s, *gut);
    }
    sys::neuzeichnen(2);
    TAG_OFFEN.store(tag.d, Relaxed);
}

/// Wochentage ausgeschrieben, ab Montag.
const LANG: [(&str, &str); 7] =
    [("Monday", "Montag"), ("Tuesday", "Dienstag"), ("Wednesday", "Mittwoch"), ("Thursday", "Donnerstag"), ("Friday", "Freitag"), ("Saturday", "Samstag"), ("Sunday", "Sonntag")];

fn titel_fragen(kopf: &str, vorgabe: &str) -> Option<String> {
    crate::dateimanager::titel_dialog(kopf, vorgabe).map(|s| s.replace(['\n', '\r'], " "))
}

fn zeit_fragen(mut zeit: String) -> Option<u32> {
    use kern::sprache::t;
    // vertippt: nochmals fragen, das Getippte bleibt stehen
    let mut frage = t("Time (e.g. 14:30)", "Uhrzeit (z. B. 14:30)");
    loop {
        let z = crate::dateimanager::name_dialog(frage, &zeit)?;
        if let Some(m) = crate::termine::zeit_lesen(&z) {
            return Some(m);
        }
        (frage, zeit) = (t("Not a time, e.g. 14:30", "Keine Uhrzeit, z. B. 14:30"), z);
    }
}

/// Wie lange vorher erinnern (None: daneben getippt).
fn erinnerung_fragen() -> Option<Option<u32>> {
    let namen: Vec<&str> = crate::termine::VORLAEUFE.iter().map(|v| crate::termine::vorlauf_text(*v)).collect();
    let (x, y, _, _) = knopf_lage(K_NEU);
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let (fx, fy, ..) = fensterlage();
    kolibri::dialog::kontextmenue(fx + 5 + x - 120, fy + skin + y, &namen).and_then(|i| crate::termine::VORLAEUFE.get(i).copied())
}

/// Was zuletzt nicht zu speichern war, und an Stelle welches Termins (None: ein
/// neuer): Beim nächsten Versuch steht das Getippte wieder da.
type Entwurf = Option<(Option<Termin>, Termin)>;

/// Neuer Termin am Tag `tage`: Titel, Uhrzeit, Erinnerung.
fn termin_eingeben(tage: i64, tag: &mut Tag, entwurf: &mut Entwurf) {
    use kern::sprache::t;
    if crate::termine::alle().len() >= crate::termine::MAX {
        tag.meldung = Some((t("Calendar is full. Delete old appointments first.", "Kalender voll. Lösche zuerst alte Termine.").into(), false));
        return;
    }
    // (abgebrochen: dann ist er verworfen)
    let (zeit, titel) = entwurf.take_if(|e| e.0.is_none()).map_or_else(Default::default, |(_, e)| (e.zeit_text(), e.titel));
    let Some(titel) = titel_fragen(t("New appointment", "Neuer Termin"), &titel) else { return };
    let Some(minute) = zeit_fragen(zeit) else { return };
    termin_speichern(None, Termin { tag: tage, minute, vorher: erinnerung_fragen().flatten(), titel }, tag, entwurf);
}

/// Termin angetippt: Was soll anders werden? true: ein anderer Tag.
fn termin_aendern(alt: &Termin, tag: &mut Tag, entwurf: &mut Entwurf) -> bool {
    use kern::sprache::t;
    let m = sys::maus(0);
    let namen = [t("Edit title", "Titel ändern"), t("Change time", "Uhrzeit ändern"), t("Move to another day", "Auf anderen Tag legen"), t("Change reminder", "Erinnerung ändern")];
    let mut neu = entwurf.as_ref().filter(|e| e.0.as_ref() == Some(alt)).map_or(alt, |e| &e.1).clone();
    // (ein gescheitertes Verschieben holt das nicht nach)
    neu.tag = alt.tag;
    let geht = match kolibri::dialog::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &namen) {
        Some(0) => titel_fragen(t("Edit appointment", "Termin ändern"), &neu.titel).map(|s| neu.titel = s),
        Some(1) => zeit_fragen(neu.zeit_text()).map(|m| neu.minute = m),
        Some(2) => return true,
        Some(_) => erinnerung_fragen().map(|v| neu.vorher = v),
        None => None,
    };
    if geht.is_some() {
        termin_speichern(Some(alt), neu, tag, entwurf);
    }
    false
}

/// Den Termin `neu` speichern, an Stelle von `alt`.
fn termin_speichern(alt: Option<&Termin>, neu: Termin, tag: &mut Tag, entwurf: &mut Entwurf) {
    use kern::sprache::t;
    // samt Erinnerung: Daneben getippt heisst keine, das soll man sehen
    let gut = format!("{} {} · {}", t("Saved:", "Gespeichert:"), neu.zeit_text(), crate::termine::vorlauf_text(neu.vorher));
    sys::debug_text(&format!("Kalender: Termin {} {} ({:?})", neu.zeit_text(), neu.titel, neu.vorher));
    let gespeichert = crate::termine::aendern(|v| {
        if let Some(i) = alt.and_then(|a| v.iter().position(|t| t == a)) {
            v.remove(i);
        }
        v.push(neu.clone());
        v.ordnen_je(|t| (t.tag, t.minute));
        // zu sehen sein soll er auch an einem vollen Tag
        let i = v.iter().filter(|t| t.tag == neu.tag).position(|t| *t == neu).unwrap_or(0);
        tag.oben = tag.oben.clamp((i + 1).saturating_sub(ZEILEN), i);
    });
    tag.meldung = Some(if gespeichert { (gut, true) } else { (crate::dateimanager::ungespeichert().into(), false) });
    *entwurf = (!gespeichert).then(|| (alt.cloned(), neu));
}

/// Programm „kalender“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    // Ereignisse: Neuzeichnen, Tasten, Knöpfe, Maus (Wischen = Scrollen)
    sys::maske(0x27);
    let monat = |h: Option<(i64, u32, u32)>| h.map_or((2026, 1), |(j, m, _)| (j, m));
    let mut heutig = heute();
    let (mut j, mut m) = monat(heutig);
    let stand = || crate::termine::GEAENDERT.load(core::sync::atomic::Ordering::Relaxed);
    let mut gelesen = stand();
    let mut termine = crate::termine::alle();
    let mut tag: Option<Tag> = None;
    // bekommt einen neuen Tag, sobald einer angetippt ist
    let mut verschiebt: Option<Termin> = None;
    let mut entwurf: Entwurf = None;
    // Z143: Argument = Tag seit 1970 (Treffer der Suche)
    if let Ok(t) = kern::argumente().trim().parse::<i64>()
        && (0..100_000).contains(&t)
    {
        let d;
        (j, m, d) = kern::zeit::datum_aus_tagen(t);
        tag = Some(Tag::neu(d));
    }
    // Wischen: Summe der Scrollschritte einer Bewegung, ein Wechsel je Bewegung
    let (mut wisch, mut wisch_t, mut fertig) = (0i32, 0u32, false);
    // Sekunden ohne Ereignis
    let mut ruhe = 0;
    let mut sprache = kern::sprache::aktuell();
    loop {
        let mut neu = None;
        let mut neu_zeichnen = false;
        let e = sys::warte_ereignis_max(100);
        ruhe = if e == 0 { ruhe + 1 } else { 0 };
        match e {
            // gelesen: Die Meldung geht, und mit ihr „nochmals tippen“
            0 if ruhe == 5 => {
                if let Some(t) = tag.as_mut().filter(|t| t.meldung.is_some()) {
                    (t.meldung, t.loeschen) = (None, None);
                    neu_zeichnen = true;
                }
            }
            1 => {
                if crate::sprache_neu(&mut sprache)
                    && let Some(t) = &mut tag
                {
                    t.meldung = None;
                }
                neu_zeichnen = true;
            }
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
                if loeschen_vorher.is_some()
                    && let Some(t) = tag.as_mut()
                {
                    t.meldung = None;
                }
                match (id, tag.as_mut()) {
                    (1, _) => return,
                    (K_MONAT, Some(_)) => tag = None,
                    (K_NEU, Some(t)) => {
                        termin_eingeben(kern::zeit::tage_aus_datum(j, m, t.d), t, &mut entwurf);
                    }
                    (k, Some(t)) if (K_TERMIN..K_TERMIN + ZEILEN as u32).contains(&k) => {
                        let tage = kern::zeit::tage_aus_datum(j, m, t.d);
                        if let Some(alt) = am_tag(&termine, tage).get(t.oben + (k - K_TERMIN) as usize).map(|e| e.1.clone())
                            && termin_aendern(&alt, t, &mut entwurf)
                        {
                            (verschiebt, tag) = (Some(alt), None);
                        }
                    }
                    (k, Some(t)) if (K_LOESCHEN..K_LOESCHEN + ZEILEN as u32).contains(&k) => {
                        let zeile = t.oben + (k - K_LOESCHEN) as usize;
                        let tage = kern::zeit::tage_aus_datum(j, m, t.d);
                        let gefragt = loeschen_vorher.filter(|l| l.0 == zeile);
                        if gefragt.is_some_and(|l| !crate::doppeltipp(l.1)) {
                            if let Some(&(i, _)) = am_tag(&termine, tage).get(zeile) {
                                let weg = termine[i].clone();
                                let gut = crate::termine::aendern(|v| {
                                    if let Some(i) = v.iter().position(|t| *t == weg) {
                                        v.remove(i);
                                    }
                                });
                                t.meldung = Some(if gut { (format!("{} {}", kern::sprache::t("Deleted:", "Gelöscht:"), weg.titel), true) } else { (crate::dateimanager::ungespeichert().into(), false) });
                            }
                        } else {
                            t.loeschen = gefragt.or_else(|| Some((zeile, sys::zeitzaehler())));
                            t.meldung = Some((kern::sprache::t("Tap again to delete", "Zum Löschen nochmals tippen").into(), false));
                        }
                    }
                    (K_ZURUECK, None) => {
                        neu = Some(verschieben(j, m, -1));
                        if !blaettern::selbst(-1) {
                            sys::uebergang(24);
                        }
                    }
                    (K_VOR, None) => {
                        neu = Some(verschieben(j, m, 1));
                        if !blaettern::selbst(1) {
                            sys::uebergang(-24);
                        }
                    }
                    (K_HEUTE, None) => neu = heute().map(|(j, m, _)| (j, m)),
                    (K_ABBRECHEN, None) => verschiebt = None,
                    (k, None) if k > K_TAG && k <= K_TAG + tage_im_monat(j, m) => {
                        let mut t = Tag::neu(k - K_TAG);
                        if let Some(alt) = verschiebt.take() {
                            let neu = Termin { tag: kern::zeit::tage_aus_datum(j, m, t.d), ..alt.clone() };
                            termin_speichern(Some(&alt), neu, &mut t, &mut entwurf);
                        }
                        tag = Some(t);
                    }
                    _ => {}
                }
                neu_zeichnen = true;
            }
            6 => {
                let mut n = blaettern::auftrag();
                let s = sys::maus(7);
                let (sx, sy) = ((s >> 16) as i16 as i32, s as i16 as i32);
                if let Some(t) = tag.as_mut().filter(|_| sy.abs() > sx.abs()) {
                    // Tagesansicht: senkrecht blättern
                    let zahl = am_tag(&termine, kern::zeit::tage_aus_datum(j, m, t.d)).len();
                    let oben = (t.oben as i32 + sy.signum()).clamp(0, zahl.saturating_sub(ZEILEN) as i32) as usize;
                    if oben != t.oben {
                        t.oben = oben;
                        neu_zeichnen = true;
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
                        n = wisch.signum();
                        if !blaettern::gewischt(n) {
                            sys::uebergang(-24 * n);
                        }
                    }
                }
                match tag.as_mut() {
                    _ if n == 0 => {}
                    Some(t) => {
                        let d;
                        (j, m, d) = kern::zeit::datum_aus_tagen(kern::zeit::tage_aus_datum(j, m, t.d) + i64::from(n));
                        *t = Tag::neu(d);
                        neu_zeichnen = true;
                    }
                    None => neu = Some(verschieben(j, m, n)),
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
        // Mitternacht, oder die Uhr ist erst jetzt gestellt: Der Kreis wandert
        // mit, und wer den laufenden Monat vor sich hat, behält ihn
        let jetzt = heute();
        if jetzt != heutig {
            if tag.is_none() && verschiebt.is_none() && (j, m) == monat(heutig) {
                neu = neu.or(Some(monat(jetzt)));
            }
            heutig = jetzt;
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
                None => zeichnen(j, m, &termine, verschiebt.is_some()),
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
