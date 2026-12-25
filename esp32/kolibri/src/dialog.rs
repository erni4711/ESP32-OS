//! proc_lib nativ (KolibriOS `develop/libraries/proc_lib`): Datei-Dialog
//! (Öffnen/Speichern/Ordner wählen) und Farbdialog. Im Original startet
//! proc_lib die Programme `opendial`/`colrdial`; hier läuft der Dialog als
//! eigener Faden mit eigenem Touch-Fenster im aufrufenden Programm, der
//! Aufrufer wartet wie beim Original auf das Ergebnis.
//!
//! Touch: grosse Zeilen zum Wischen, Tippen auf einen Ordner öffnet ihn, auf
//! eine Datei wählt sie; beim Speichern Eingabefeld (Bildschirmtastatur über
//! box_lib).

use crate::boxlib::{EditBox, edit_box_draw, edit_box_key, edit_box_mouse};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t as sp;
use kern::{datei, sys};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modus {
    Oeffnen = 0,
    Speichern = 1,
    Ordner = 2,
}

/// Zeilenhöhe der Dateiliste.
const ZEILE: i32 = 42;
pub const KNOPF_OK: u32 = 2;
pub const KNOPF_AB: u32 = 3;
/// Blättern (nur im Stil „KolibriOS“, sonst wischt man).
const KNOPF_HOCH: u32 = 4;
const KNOPF_RUNTER: u32 = 5;
pub const KNOPF_ELTERN: u32 = 6;
pub const KNOPF_EINTRAG: u32 = 100;

/// Endungen von Bildern und PDF-Dateien für [`datei_waehlen`].
pub const BILDER: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp"];
pub const PDF: &[&str] = &["pdf"];

/// Ordner und Dateien mit einer der `endungen` (leer: alle); dazu, ob
/// deshalb etwas fehlt.
fn eintraege(pfad: &str, endungen: &[&str]) -> (Vec<(String, bool)>, bool) {
    let mut v = alle_eintraege(pfad);
    let n = v.len();
    let passt = |name: &str| name.rsplit_once('.').is_some_and(|(_, e)| endungen.iter().any(|x| e.eq_ignore_ascii_case(x)));
    v.retain(|(name, ordner)| *ordner || endungen.is_empty() || passt(name));
    let fehlt = v.len() < n;
    (v, fehlt)
}

fn alle_eintraege(pfad: &str) -> Vec<(String, bool)> {
    let mut v = Vec::new();
    let mut start = 0;
    loop {
        let mut b = vec![0u8; 32 + 64 * 560];
        let (c, n) = datei::ordner_lesen(pfad, start, 64, 3, &mut b);
        for i in 0..n as usize {
            let o = 32 + i * 560;
            let attr = u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let z = &b[o + 40..o + 560];
            let name = String::from_utf8_lossy(&z[..z.iter().position(|&c| c == 0).unwrap_or(0)]).into_owned();
            if name != "." && name != ".." {
                v.push((name, attr & 0x10 != 0));
            }
        }
        if c != 0 || n < 64 {
            break;
        }
        start += 64;
    }
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    v
}

/// Name eines Ordners für die Überschrift; Laufwerke heissen wie im
/// Dateimanager.
fn ordnername(pfad: &str) -> &str {
    match pfad.trim_matches('/') {
        "" => sp("Device", "Gerät"),
        "sd0/1" | "sd0" => sp("SD card", "SD-Karte"),
        "rd/1" | "rd" => sp("Internal", "Intern"),
        p => p.rsplit('/').next().unwrap_or(p),
    }
}

/// Weg bis zum Ordner, ohne ihn selbst: „SD-Karte / Fotos“; leer beim
/// Laufwerk. Andere Orte zeigen ihren Pfad.
pub fn weg_dorthin(pfad: &str) -> String {
    let p = pfad.trim_matches('/');
    let Some((geraet, rest)) = ["sd0/1", "rd/1"].iter().find_map(|g| p.strip_prefix(g).map(|r| (*g, r.trim_matches('/')))) else {
        return if p.contains('/') { pfad.to_string() } else { String::new() };
    };
    match rest.rsplit_once('/') {
        _ if rest.is_empty() => String::new(),
        Some((davor, _)) => format!("{} / {}", ordnername(geraet), davor.replace('/', " / ")),
        None => ordnername(geraet).to_string(),
    }
}

fn eltern(p: &str) -> String {
    let t = datei::normalisieren(p, "/");
    format!("/{}", t[..t.len().saturating_sub(1)].join("/"))
}

/// Zeichen zum Dateinamen.
pub fn zeichen_von(name: &str, ordner: bool) -> Zeichen {
    if ordner {
        return Zeichen::Ordner;
    }
    match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
        Some("jpg" | "jpeg" | "png" | "gif" | "bmp") => Zeichen::Bild,
        Some("mp3" | "wav" | "ogg" | "mid" | "midi") => Zeichen::Note,
        _ => Zeichen::Datei,
    }
}

/// Seite eines Vorschaubilds in einer Dateiliste.
pub const VORSCHAU_SEITE: i32 = 34;

/// Vorschaubilder der sichtbaren Dateien (Pfade), nebenher geladen; die Bilder
/// sind [`VORSCHAU_SEITE`] Punkte breit und hoch (RGB565).
pub trait Vorschau {
    fn zeigen(&mut self, pfade: Vec<String>);
    fn bild(&self, pfad: &str) -> Option<&[u16]>;
    /// Es kommt noch etwas: bald [`Self::abholen`].
    fn laedt(&self) -> bool;
    /// true: Es gibt etwas Neues zu zeigen.
    fn abholen(&mut self) -> bool;
}

static VORSCHAU: OnceLock<fn() -> Box<dyn Vorschau>> = OnceLock::new();
static GEZEIGT: AtomicU32 = AtomicU32::new(0);

/// Z168: Quelle der Vorschaubilder für den Datei-Dialog.
pub fn vorschau_setzen(f: fn() -> Box<dyn Vorschau>) {
    let _ = VORSCHAU.set(f);
}

/// Für Tests: Vorschaubilder im zuletzt gezeichneten Datei-Dialog.
pub fn vorschauen() -> u32 {
    GEZEIGT.load(Relaxed)
}

/// Datei-Dialog (blockiert, bis gewählt oder abgebrochen). Liefert den
/// vollständigen KolibriOS-Pfad.
pub fn datei_dialog(modus: Modus, start: &str, name: &str, groesse: (u32, u32), lage: (u32, u32)) -> Option<String> {
    dialog(modus, start, name, groesse, lage, &[])
}

/// Datei mit einer der `endungen` wählen – ab der SD-Karte, ohne Karte ab dem
/// internen Speicher. `lage`: Ecke im Stil „KolibriOS“; dort stehen wie früher
/// alle Dateien in der Liste.
pub fn datei_waehlen(endungen: &'static [&'static str], lage: (u32, u32)) -> Option<String> {
    let start = if datei::speicherplatz("/sd0/1").is_some() { "/sd0/1" } else { "/rd/1" };
    dialog(Modus::Oeffnen, start, "", (420, 300), lage, if kern::thema::oldschool() { &[] } else { endungen })
}

fn dialog(modus: Modus, start: &str, name: &str, groesse: (u32, u32), lage: (u32, u32), endungen: &'static [&'static str]) -> Option<String> {
    let ergebnis: Arc<Mutex<Option<Option<String>>>> = Arc::new(Mutex::new(None));
    let e2 = ergebnis.clone();
    let start = if start.is_empty() { "/sys".to_string() } else { start.to_string() };
    let name = name.to_string();
    let tid = sys::faden(
        128,
        Box::new(move || {
            sys::rueckfrage();
            let r = dialog_lauf(modus, start, name, groesse, lage, endungen);
            *e2.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        }),
    );
    if tid < 0 {
        return None;
    }
    loop {
        if let Some(r) = ergebnis.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return r;
        }
        sys::warten(2);
    }
}

/// Farben eines Eingabefelds nach dem Design von jetzt (es kann wechseln,
/// solange der Dialog offen ist).
pub fn feldfarben(feld: &mut EditBox) {
    let (f, akzent) = (ui::farben(), kern::thema::akzent());
    feld.color = f.flaeche;
    feld.shift_color = kern::thema::misch(f.flaeche, akzent, 90);
    feld.focus_border_color = akzent;
    feld.blur_border_color = f.text3;
    // 0x30: UTF-8 (Z21; cp866 machte Umlaute im Namen zu Ersatzzeichen)
    feld.text_color = 0x3000_0000 | f.text;
}

fn dialog_lauf(modus: Modus, mut pfad: String, name: String, groesse: (u32, u32), lage: (u32, u32), endungen: &[&str]) -> Option<String> {
    let (mut w, mut h) = (groesse.0.max(300) as i32, groesse.1.max(240) as i32);
    let mut lage = (lage.0 as i32, lage.1 as i32);
    if !kern::thema::oldschool() {
        // mitten auf der Arbeitsfläche, mit Platz für lange Namen
        let (x, y) = sys::stil(5, 0, 0, &mut []);
        let (l, r, o, u) = ((x >> 16) as i32, (x & 0xFFFF) as i32, (y >> 16) as i32, (y & 0xFFFF) as i32);
        (w, h) = (w.max(480).min(r - l + 1), h.max(304).min(u - o + 1));
        lage = (l + (r - l + 1 - w) / 2, o + (u - o + 1 - h) / 2);
    }
    // (bei jedem Zeichnen: Die Sprache kann wechseln)
    let titel = || match modus {
        Modus::Oeffnen => kern::sprache::t("Open file", "Datei öffnen"),
        Modus::Speichern => kern::sprache::t("Save file", "Datei speichern"),
        Modus::Ordner => kern::sprache::t("Select folder", "Ordner wählen"),
    };
    let mut namenpuffer = vec![0u8; 256];
    let mut feld = EditBox {
        width: (w - 20) as u32,
        left: 5,
        top: 0,
        // (die Farben vor jedem Zeichnen, siehe `feldfarben`)
        color: 0,
        shift_color: 0,
        focus_border_color: 0,
        blur_border_color: 0,
        text_color: 0,
        max: 255,
        text: namenpuffer.as_mut_ptr(),
        mouse_variable: core::ptr::null_mut(),
        flags: 0,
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
    crate::boxlib::edit_box_set_text(&mut feld, name.as_bytes());
    // eigene Farben für das Eingabefeld (schon passend zum Design)
    sys::hell_bleiben();
    let (mut liste, mut fehlt) = eintraege(&pfad, endungen);
    let mut lauf = Bildlauf::default();
    // Bilder zeigen, was darin ist (wie in „Dateien“)
    let mut klein = VORSCHAU.get().filter(|_| !kern::thema::oldschool()).map(|f| f());
    sys::maske(0x27);
    loop {
        let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
        let (b, hoch) = (w - 10, h - skin - 5);
        // unten: Knöpfe, beim Speichern darüber das Feld
        let alt = kern::thema::oldschool();
        let speichern = modus == Modus::Speichern;
        let (fuss, zeile_h) = match (alt, speichern) {
            (false, true) => (96, ZEILE),
            (false, false) => (54, ZEILE),
            (true, true) => (90, ALT_ZEILE),
            (true, false) => (50, ALT_ZEILE),
        };
        // früher ganze Zeilen, daneben die Knöpfe zum Blättern
        let zeilen = ((hoch - 4 - ALT_ZEILE - fuss) / ALT_ZEILE).max(1);
        let sicht: Lage = if alt { (4, 4 + ALT_ZEILE, b - 50, zeilen * ALT_ZEILE) } else { (6, 46, b - 12, hoch - 46 - fuss) };
        let zeichnen = |liste: &[(String, bool)], fehlt: bool, lauf: Bildlauf, pfad: &str, feld: &mut EditBox, klein: &mut Option<Box<dyn Vorschau>>| {
            let f = ui::farben();
            feldfarben(feld);
            sys::neuzeichnen(1);
            sys::fenster((lage.0 as u32) << 16 | (w - 1) as u32, (lage.1 as u32) << 16 | (h - 1) as u32, 0x33 << 24 | ui::dialoggrund(), 0, Some(titel()));
            if alt {
                alt_zeichnen(liste, lauf, pfad, sicht, b);
                if speichern {
                    (feld.left, feld.top) = (5, (hoch - fuss + 5) as u32);
                    edit_box_draw(feld);
                }
                let by = hoch - 45;
                ui::knopf(KNOPF_AB, (b - 230, by, 110, 40), Art::Normal, sp("Cancel", "Abbrechen"));
                if modus != Modus::Oeffnen {
                    ui::knopf(KNOPF_OK, (b - 110, by, 110, 40), Art::Haupt, if speichern { sp("Save", "Speichern") } else { sp("Select", "Wählen") });
                }
                sys::neuzeichnen(2);
                return;
            }
            ui::seite();
            let oberst = eltern(pfad) == pfad || pfad.len() <= 1;
            ui::knopf_mit(KNOPF_ELTERN, (6, 2, 44, 38), if oberst { Art::Aus } else { Art::Normal }, Some(Zeichen::Zurueck), "");
            sys::zurueck_setzen(if oberst { 0 } else { KNOPF_ELTERN });
            // das Ende des Pfads ist das Wichtige
            let (name, weg) = (ordnername(pfad), weg_dorthin(pfad));
            ui::text(60, if weg.is_empty() { 21 } else { 13 }, b - 70, Schrift::TextFett, name, f.text);
            ui::text(60, 31, b - 70, Schrift::Klein, &weg, f.text2);
            let kanten = ui::Kanten::merken(sicht, lauf.oben, liste.len() as i32 * ZEILE);
            let ganz = |n: &str| format!("{}/{n}", pfad.trim_end_matches('/'));
            if let Some(k) = klein {
                let bilder = lauf.zeilen(liste.len(), ZEILE, sicht.3).map(|(i, _)| &liste[i]).filter(|e| !e.1 && zeichen_von(&e.0, false) == Zeichen::Bild);
                k.zeigen(bilder.map(|e| ganz(&e.0)).collect());
            }
            let mut gezeigt = 0;
            sys::malbereich(Some(sicht));
            for (i, y) in lauf.zeilen(liste.len(), ZEILE, sicht.3) {
                let (n, ordner) = &liste[i];
                let vorschau = klein.as_ref().filter(|_| !*ordner).and_then(|k| k.bild(&ganz(n)));
                gezeigt += u32::from(vorschau.is_some());
                let n = &kern::glatt::kuerzen_mitte(Schrift::Text, n, b - 84);
                let y = sicht.1 + y;
                sys::malen(|z| {
                    let cy = y + ZEILE / 2;
                    if let Some(px) = vorschau {
                        // feiner Rand: Eine weisse Zeichnung hat sonst keinen
                        const S: i32 = VORSCHAU_SEITE;
                        ui::z_schleier(z, (24 - S / 2 - 1, cy - S / 2 - 1, S + 2, S + 2), 8, (f.text, 44));
                        z.bild_rund(24 - S / 2, cy - S / 2, S, px, 7);
                    } else {
                        ui::z_zeichen(z, 24, cy, 20, zeichen_von(n, *ordner), if *ordner { kern::thema::akzent_text() } else { f.text2 });
                    }
                    ui::z_text(z, 50, cy, b - 84, Schrift::Text, n, f.text);
                    if *ordner {
                        ui::z_zeichen(z, b - 28, y + ZEILE / 2, 16, Zeichen::Vor, f.text3);
                    }
                    ui::z_linie(z, f, 50, y + ZEILE - 1, b - 68);
                });
            }
            kanten.malen();
            sys::malbereich(None);
            GEZEIGT.store(gezeigt, Relaxed);
            for (i, y) in lauf.zeilen(liste.len(), ZEILE, sicht.3) {
                ui::ziel_in(KNOPF_EINTRAG + i as u32, (sicht.0, sicht.1 + y, sicht.2 - 8, ZEILE - 1), sicht);
            }
            if liste.is_empty() {
                let text = if fehlt { sp("No matching files here", "Keine passenden Dateien hier") } else { sp("Empty folder", "Leerer Ordner") };
                ui::mitte(6, sicht.1 + sicht.3 / 2, b - 12, Schrift::Text, text, f.text2);
            }
            sys::malen(|z| ui::z_bildlauf(z, f, (b - 9, sicht.1 + 4, 4, sicht.3 - 8), liste.len() as i32 * ZEILE, sicht.3, lauf.oben));
            if modus == Modus::Speichern {
                feld.top = (hoch - fuss + 8) as u32;
                feld.left = 10;
                edit_box_draw(feld);
            }
            let by = hoch - 46;
            let kb = 124;
            let mut x = b - 8 - kb;
            if modus != Modus::Oeffnen {
                ui::knopf(KNOPF_OK, (x, by, kb, 40), Art::Haupt, if modus == Modus::Speichern { sp("Save", "Speichern") } else { sp("Select", "Wählen") });
                x -= kb + 8;
            }
            ui::knopf(KNOPF_AB, (x, by, kb, 40), Art::Normal, sp("Cancel", "Abbrechen"));
            sys::neuzeichnen(2);
        };
        let laedt = klein.as_ref().is_some_and(|k| k.laedt());
        match if laedt { sys::warte_ereignis_max(5) } else { sys::warte_ereignis() } {
            0 => {
                if klein.as_mut().is_some_and(|k| k.abholen()) {
                    zeichnen(&liste, fehlt, lauf, &pfad, &mut feld, &mut klein);
                }
            }
            1 => zeichnen(&liste, fehlt, lauf, &pfad, &mut feld, &mut klein),
            2 => {
                let k = sys::taste();
                if modus == Modus::Speichern {
                    edit_box_key(&mut feld, k);
                }
            }
            6 => {
                if modus == Modus::Speichern {
                    edit_box_mouse(&mut feld);
                }
                // im Stil „KolibriOS“ zeilenweise
                let s = if alt { sys::maus(7) as i16 as i32 } else { sys::rollen().1 };
                let inhalt = liste.len() as i32 * zeile_h;
                let bewegt = if alt { lauf.setzen((lauf.oben / ALT_ZEILE + s.signum() * 3) * ALT_ZEILE, inhalt, sicht.3) } else { lauf.schieben(s, inhalt, sicht.3) };
                if s != 0 && bewegt {
                    zeichnen(&liste, fehlt, lauf, &pfad, &mut feld, &mut klein);
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                match id {
                    1 | KNOPF_AB => return None,
                    KNOPF_HOCH | KNOPF_RUNTER => {
                        let d = if id == KNOPF_HOCH { -sicht.3 } else { sicht.3 };
                        let _ = lauf.setzen(lauf.oben + d, liste.len() as i32 * zeile_h, sicht.3);
                    }
                    KNOPF_OK => {
                        let n = String::from_utf8_lossy(&namenpuffer[..feld.size as usize]).into_owned();
                        return match modus {
                            Modus::Speichern if !n.is_empty() => Some(format!("{}/{}", pfad.trim_end_matches('/'), n)),
                            Modus::Ordner => Some(pfad),
                            _ => continue,
                        };
                    }
                    KNOPF_ELTERN => {
                        pfad = eltern(&pfad);
                        (liste, fehlt) = eintraege(&pfad, endungen);
                        lauf = Bildlauf::default();
                    }
                    id if id >= KNOPF_EINTRAG => {
                        if let Some((n, ordner)) = liste.get((id - KNOPF_EINTRAG) as usize).cloned() {
                            let ganz = format!("{}/{}", pfad.trim_end_matches('/'), n);
                            if ordner {
                                pfad = ganz;
                                (liste, fehlt) = eintraege(&pfad, endungen);
                                lauf = Bildlauf::default();
                            } else if modus == Modus::Oeffnen {
                                return Some(ganz);
                            } else if modus == Modus::Speichern {
                                crate::boxlib::edit_box_set_text(&mut feld, n.as_bytes());
                            }
                        }
                    }
                    _ => {}
                }
                zeichnen(&liste, fehlt, lauf, &pfad, &mut feld, &mut klein);
            }
            _ => {}
        }
    }
}

/// Zeilenhöhe der Dateiliste im Stil „KolibriOS“.
const ALT_ZEILE: i32 = 32;

/// Dateiliste im Stil „KolibriOS“: ganze Zeilen, rechts Knöpfe zum Blättern.
fn alt_zeichnen(liste: &[(String, bool)], lauf: Bildlauf, pfad: &str, sicht: Lage, b: i32) {
    use kern::thema::alt;
    ui::seite();
    ui::knopf(KNOPF_ELTERN, (4, 2, 40, ALT_ZEILE - 4), Art::Normal, "..");
    ui::text(52, 16, b - 60, Schrift::Text, pfad, alt(0x202020));
    for (i, y) in lauf.zeilen(liste.len(), ALT_ZEILE, sicht.3) {
        let (n, ordner) = &liste[i];
        let l = (sicht.0, sicht.1 + y, sicht.2, ALT_ZEILE - 1);
        let (vorn, farbe) = if *ordner { ("[+] ", 0x1A4A8A) } else { ("", 0x101010) };
        sys::malen(|z| {
            ui::alt_knopf(z, l, if i % 2 == 0 { 0xFFFFFF } else { 0xF4F4F4 });
            let farbe = kern::dunkel::textfarbe(farbe, alt(0xFFFFFF));
            let x = 12 + ui::z_text(z, 12, l.1 + 16, 40, Schrift::Text, vorn, farbe);
            ui::z_text(z, x, l.1 + 16, l.2 - x, Schrift::Text, n, farbe);
        });
        ui::ziel(KNOPF_EINTRAG + i as u32, l);
    }
    ui::knopf(KNOPF_HOCH, (b - 46, sicht.1, 44, 44), Art::Normal, "^");
    ui::knopf(KNOPF_RUNTER, (b - 46, sicht.1 + sicht.3 - 44, 44, 44), Art::Normal, "v");
}

// ------------------------------------------------------------ Kontextmenü

/// Zeilenhöhe; die Breite richtet sich nach dem längsten Eintrag.
const KM_ZEILE: i32 = 44;
/// Rand für den Schatten und Innenrand.
const KM_RAND: i32 = 8;

/// Innenrand (im Stil „KolibriOS“ nur der Rahmen).
fn km_innen() -> i32 {
    if kern::thema::oldschool() { 2 } else { 5 }
}

/// Z142: Zeichen vor einem Eintrag, aus seinem Text (deutsch oder englisch)
/// – so bleiben die Aufrufe eine Liste von Texten.
fn km_zeichen(text: &str) -> Option<ui::Zeichen> {
    use ui::Zeichen as Z;
    Some(match text {
        "Open" | "Öffnen" => Z::Start,
        "Copy" | "Kopieren" => Z::Kopieren,
        "Cut" | "Ausschneiden" => Z::Ausschneiden,
        "Paste" | "Einfügen" => Z::Einfuegen,
        "Select all" | "Alles markieren" => Z::Vollbild,
        "Rename" | "Umbenennen" => Z::Umbenennen,
        "Restore" | "Wiederherstellen" => Z::Rueckgaengig,
        "Reload" | "Neu laden" => Z::Aktualisieren,
        "Change wallpaper" | "Hintergrund ändern" | "Set as wallpaper" | "Als Hintergrund" => Z::Bild,
        "Choose widgets" | "Widgets wählen" => Z::Uhr,
        "Arrange desktop" | "Desktop anordnen" => Z::Gitter,
        "Add to desktop" | "Auf den Desktop" => Z::Plus,
        "Remove from desktop" | "Vom Desktop nehmen" => Z::Minus,
        "Ungroup" | "Auflösen" => Z::Vollbild,
        "Take out of the folder" | "Aus dem Ordner nehmen" => Z::Ordner,
        "Bookmarks and history" | "Lesezeichen und Verlauf" => Z::Stern,
        "New tab" | "Neuer Tab" | "New window" | "Neues Fenster" => Z::Plus,
        "Home page" | "Startseite" => Z::Welt,
        "Load with JavaScript" | "Mit JavaScript laden" | "Load without JavaScript" | "Ohne JavaScript laden" => Z::Konsole,
        "Cancel" | "Abbrechen" | "Close" | "Schliessen" => Z::Zu,
        "Delete" | "Löschen" | "Delete permanently" | "Endgültig löschen" | "Remove station" | "Sender entfernen" | "Remove feed" | "Feed entfernen" => Z::Papierkorb,
        _ => return None,
    })
}

/// Platz für die Zeichen: nur, wenn ein Eintrag eines hat.
fn km_spalte(namen: &[&str]) -> i32 {
    if !kern::thema::oldschool() && namen.iter().any(|n| km_zeichen(n).is_some()) { 28 } else { 0 }
}

/// Lage des Menüs für einen Klick bei (x, y): (x, y, Breite, Höhe) der Platte
/// auf dem Bildschirm.
pub fn kontextmenue_lage(x: i32, y: i32, namen: &[&str]) -> Lage {
    let g = sys::bildschirmgroesse();
    let (w, h) = ((g >> 16) as i32 + 1, (g & 0xFFFF) as i32 + 1);
    let b = namen.iter().map(|n| kern::glatt::breite(Schrift::Text, n)).max().unwrap_or(0);
    let mh = namen.len() as i32 * KM_ZEILE + 2 * km_innen();
    if kern::thema::oldschool() {
        let b = (b + 28).clamp(180, 320);
        return (x.clamp(0, w - b), y.clamp(0, h - mh), b, mh);
    }
    let b = b.clamp(110, 260) + 40 + km_spalte(namen);
    (x.clamp(4, w - b - 4), y.clamp(4, h - mh - 4), b, mh)
}

/// Bildschirm-Mitte des Eintrags `i` (Tests, Autopilot).
pub fn kontextmenue_mitte(x: i32, y: i32, namen: &[&str], i: usize) -> (i32, i32) {
    let (mx, my, b, _) = kontextmenue_lage(x, y, namen);
    (mx + b / 2, my + km_innen() + i as i32 * KM_ZEILE + KM_ZEILE / 2)
}

/// Kontextmenü an (x, y) (Bildschirm): blockiert, bis ein Eintrag gewählt
/// oder daneben getippt wurde. Läuft als eigener Faden mit eigenem Fenster
/// der obersten Ebene; nutzbar von jedem Programm (Desktop, box_lib).
pub fn kontextmenue(x: i32, y: i32, eintraege: &[&str]) -> Option<usize> {
    use std::sync::Arc;
    let namen: Vec<String> = eintraege.iter().map(|s| s.to_string()).collect();
    let ergebnis: Arc<Mutex<Option<Option<usize>>>> = Arc::new(Mutex::new(None));
    let e2 = ergebnis.clone();
    if sys::faden(48, Box::new(move || *e2.lock().unwrap_or_else(|e| e.into_inner()) = Some(km_lauf(x, y, &namen)))) < 0 {
        return None;
    }
    loop {
        if let Some(r) = ergebnis.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return r;
        }
        sys::warten(2);
    }
}

fn km_lauf(x: i32, y: i32, namen: &[String]) -> Option<usize> {
    let kurz: Vec<&str> = namen.iter().map(String::as_str).collect();
    let (x, y, b, mh) = kontextmenue_lage(x, y, &kurz);
    let spalte = km_spalte(&kurz);
    // Fenster ringsum um den Schatten grösser, ohne über den Schirm zu ragen
    let alt = kern::thema::oldschool();
    let (rand, innen) = (if alt { 0 } else { KM_RAND }, km_innen());
    let (fx, fy) = ((x - rand).max(0), (y - rand).max(0));
    let g = sys::bildschirmgroesse();
    let fw = (x + b + rand).min((g >> 16) as i32 + 1) - fx;
    let fh = (y + mh + rand).min((g & 0xFFFF) as i32 + 1) - fy;
    sys::maske(0x27);
    sys::klappe();
    // was unter dem Glas liegt
    let k = if alt { None } else { sys::unterlage(fx, fy, fw, fh, 14) };
    let mut gezeigt = false;
    loop {
        match sys::warte_ereignis() {
            1 => {
                let f = ui::farben();
                sys::neuzeichnen(1);
                sys::fenster((fx as u32) << 16 | (fw - 1) as u32, (fy as u32) << 16 | (fh - 1) as u32, 0x01_000000, 0, None);
                if !gezeigt {
                    sys::fensterebene(2, u32::MAX, 1);
                }
                let (ox, oy) = (x - fx, y - fy);
                sys::malen(|z| {
                    if alt {
                        // weisse Zeilen mit Kante in einem grauen Rahmen; immer
                        // hell wie die übrigen Dienste
                        let c = kern::grafik::zu565;
                        z.fuellen565(0, 0, fw, fh, c(0x6B6B6B));
                        z.fuellen565(1, 1, fw - 2, fh - 2, c(0xF8F8F8));
                        for (i, n) in namen.iter().enumerate() {
                            let yy = innen + i as i32 * KM_ZEILE;
                            kern::fenster::knopf_zeichnen(z, 2, yy, fw - 4, KM_ZEILE - 1, 0xF8F8F8);
                            ui::z_text(z, 14, yy + KM_ZEILE / 2, fw - 20, Schrift::Text, n, 0x101010);
                        }
                        return;
                    }
                    match &k {
                        Some(k) => k.einsetzen(z, (0, 0, fw, fh), (fx, fy)),
                        None => z.fuellen565(0, 0, fw, fh, kern::grafik::zu565(f.grund)),
                    }
                    ui::z_glas(z, (ox, oy, b, mh), 18, &f.feld, k.as_ref(), (fx, fy), true);
                    for (i, n) in namen.iter().enumerate() {
                        let yy = oy + innen + i as i32 * KM_ZEILE;
                        let was = km_zeichen(n);
                        // was etwas wegnimmt, ist rot
                        let farbe = if was == Some(ui::Zeichen::Papierkorb) { f.rot } else { f.text };
                        if let Some(was) = was {
                            ui::z_zeichen(z, ox + 24, yy + KM_ZEILE / 2, 20, was, farbe);
                        }
                        ui::z_text(z, ox + 20 + spalte, yy + KM_ZEILE / 2, b - 34 - spalte, Schrift::Text, n, farbe);
                        if i > 0 {
                            ui::z_linie(z, f, ox + 20 + spalte, yy, b - 40 - spalte);
                        }
                    }
                });
                for i in 0..namen.len() {
                    ui::ziel(10 + i as u32, (ox + innen, oy + innen + i as i32 * KM_ZEILE + 1, b - 2 * innen, KM_ZEILE - 2));
                }
                sys::neuzeichnen(2);
                gezeigt = true;
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if let Some(i) = id.checked_sub(10).filter(|&i| (i as usize) < namen.len()) {
                    return Some(i as usize);
                }
            }
            6 => {
                // Antippen ausserhalb schliesst das Menü
                let m = sys::maus(0);
                let (mx, my) = ((m >> 16) as i32, (m & 0xFFFF) as i32);
                // (ein kurzer Tipp ist hier schon wieder los)
                let gedrueckt = sys::maus(2) & 3 != 0 || sys::maus(3) & 3 << 8 != 0;
                if gezeigt && gedrueckt && !(mx >= x && my >= y && mx < x + b && my < y + mh) {
                    return None;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod km_tests {
    /// Jeder Eintrag der Menüs des Systems hat ein Zeichen, in beiden
    /// Sprachen; ein fremder Text keines.
    #[test]
    fn zeichen_je_eintrag() {
        for (en, de) in [("Open", "Öffnen"), ("Cut", "Ausschneiden"), ("Ungroup", "Auflösen"), ("Remove feed", "Feed entfernen"), ("Change wallpaper", "Hintergrund ändern"), ("New tab", "Neuer Tab"), ("Cancel", "Abbrechen")] {
            assert!(super::km_zeichen(en).is_some() && super::km_zeichen(en) == super::km_zeichen(de), "{en} / {de}");
        }
        assert_eq!(super::km_zeichen("15 minutes before"), None);
    }
}

/// Grundfarben des Farbdialogs (6 Helligkeiten × 8 Farbtöne + Grautöne).
fn farben() -> Vec<u32> {
    let mut v = Vec::new();
    let toene = [0xFF0000, 0xFF8000, 0xFFFF00, 0x00C000, 0x00C0C0, 0x0060FF, 0x8000FF, 0xFF00A0];
    for stufe in [0.25f32, 0.5, 0.75, 1.0] {
        for &t in &toene {
            let k = |s: u32| ((((t >> s) & 255) as f32) * stufe) as u32;
            v.push(k(16) << 16 | k(8) << 8 | k(0));
        }
    }
    for g in 0..8u32 {
        let x = g * 255 / 7;
        v.push(x << 16 | x << 8 | x);
    }
    v
}

/// Farbdialog (blockiert). Liefert 0x00RRGGBB.
pub fn farb_dialog(lage: (u32, u32)) -> Option<u32> {
    let ergebnis: Arc<Mutex<Option<Option<u32>>>> = Arc::new(Mutex::new(None));
    let e2 = ergebnis.clone();
    let lauf = move || {
        sys::rueckfrage();
        let r = farb_lauf(lage);
        *e2.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    };
    if sys::faden(64, Box::new(lauf)) < 0 {
        return None;
    }
    loop {
        if let Some(r) = ergebnis.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return r;
        }
        sys::warten(2);
    }
}

fn farb_lauf(lage: (u32, u32)) -> Option<u32> {
    let palette = farben();
    let mut gewaehlt: Option<u32> = None;
    let (w, h) = (8 * 44 + 26, 5 * 44 + 48 + 5 + 62);
    loop {
        let zeichnen = |gewaehlt: Option<u32>| {
            let f = ui::farben();
            sys::neuzeichnen(1);
            sys::fenster(lage.0 << 16 | (w - 1) as u32, lage.1 << 16 | (h - 1) as u32, 0x33 << 24 | 0xF0F0F0, 0, Some(sp("Select colour", "Farbe wählen")));
            ui::seite();
            for (i, &c) in palette.iter().enumerate() {
                let (x, y) = (8 + (i % 8) as i32 * 44, 4 + (i / 8) as i32 * 44);
                sys::malen(|z| {
                    if gewaehlt == Some(c) {
                        ui::z_schleier(z, (x, y, 42, 42), 13, (f.text, 256));
                    }
                    ui::z_schleier(z, (x + 3, y + 3, 36, 36), 10, (c, 256));
                });
                ui::ziel(10 + i as u32, (x, y, 43, 43));
            }
            let y = 4 + 5 * 44 + 8;
            sys::malen(|z| {
                ui::z_schleier(z, (8, y, 100, 42), 13, f.fuellung);
                if let Some(c) = gewaehlt {
                    ui::z_schleier(z, (8, y, 100, 42), 13, (c, 256));
                }
            });
            ui::knopf(KNOPF_AB, (120, y, 118, 42), Art::Normal, sp("Cancel", "Abbrechen"));
            ui::knopf(KNOPF_OK, (246, y, 110, 42), if gewaehlt.is_some() { Art::Haupt } else { Art::Aus }, "OK");
            sys::neuzeichnen(2);
        };
        match sys::warte_ereignis() {
            1 => zeichnen(gewaehlt),
            3 => match sys::knopf_id() >> 8 {
                1 | KNOPF_AB => return None,
                KNOPF_OK if gewaehlt.is_some() => return gewaehlt,
                id if id >= 10 => {
                    gewaehlt = palette.get((id - 10) as usize).copied();
                    zeichnen(gewaehlt);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

#[cfg(target_pointer_width = "32")]
mod c {
    use super::*;
    use core::ffi::c_char;

    #[repr(C, packed)]
    pub struct OpenDialog {
        mode: u32,
        procinfo: *mut c_char,
        com_area_name: *mut c_char,
        com_area: u32,
        opendir_path: *mut c_char,
        dir_default_path: *mut c_char,
        start_path: *mut c_char,
        draw_window: Option<extern "C" fn()>,
        status: u32,
        openfile_path: *mut c_char,
        filename_area: *mut c_char,
        filter_area: *mut u8,
        x_size: u16,
        x_start: u16,
        y_size: u16,
        y_start: u16,
    }

    #[repr(C, packed)]
    pub struct ColorDialog {
        typ: u32,
        procinfo: *mut c_char,
        com_area_name: *mut c_char,
        com_area: u32,
        start_path: *mut c_char,
        draw_window: Option<extern "C" fn()>,
        status: u32,
        x_size: u16,
        x_start: u16,
        y_size: u16,
        y_start: u16,
        color_type: u32,
        color: u32,
    }

    unsafe fn s(p: *const c_char) -> String {
        if p.is_null() {
            return String::new();
        }
        datei::pfad_text(unsafe { core::ffi::CStr::from_ptr(p) }.to_bytes(), 0)
    }

    unsafe fn kopieren(z: *mut c_char, n: usize, t: &str) {
        if z.is_null() {
            return;
        }
        let b = t.as_bytes();
        let k = b.len().min(n - 1);
        unsafe {
            core::ptr::copy_nonoverlapping(b.as_ptr(), z.cast(), k);
            *z.add(k) = 0;
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system-unwind" fn OpenDialog_init(_d: *mut OpenDialog) {}

    #[unsafe(no_mangle)]
    pub unsafe extern "system-unwind" fn OpenDialog_start(d: *mut OpenDialog) {
        let Some(d) = (unsafe { d.as_mut() }) else { return };
        let modus = match { d.mode } {
            1 => Modus::Speichern,
            2 => Modus::Ordner,
            _ => Modus::Oeffnen,
        };
        let start = unsafe { s(d.opendir_path) };
        let start = if start.is_empty() { unsafe { s(d.dir_default_path) } } else { start };
        let name = unsafe { s(d.filename_area) };
        let r = datei_dialog(modus, &start, &name, (u32::from(d.x_size), u32::from(d.y_size)), (u32::from(d.x_start), u32::from(d.y_start)));
        match r {
            Some(p) => {
                unsafe {
                    kopieren(d.openfile_path, 4096, &p);
                    kopieren(d.filename_area, 256, p.rsplit('/').next().unwrap_or(""));
                    kopieren(d.opendir_path, 4096, &eltern(&p));
                }
                d.status = 1;
            }
            None => d.status = 0,
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system-unwind" fn ColorDialog_init(_d: *mut ColorDialog) {}

    #[unsafe(no_mangle)]
    pub unsafe extern "system-unwind" fn ColorDialog_start(d: *mut ColorDialog) {
        let Some(d) = (unsafe { d.as_mut() }) else { return };
        match farb_dialog((u32::from(d.x_start), u32::from(d.y_start))) {
            Some(c) => {
                d.color = c;
                d.status = 1;
            }
            None => d.status = 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weg_statt_geraetepfad() {
        assert_eq!(weg_dorthin("/sd0/1"), "");
        assert_eq!(weg_dorthin("/sys"), "");
        assert_eq!(weg_dorthin("/sd0/1/Fotos"), sp("SD card", "SD-Karte"));
        assert_eq!(weg_dorthin("/rd/1/a/b/c"), format!("{} / a / b", sp("Internal", "Intern")));
        // unbekannte Geräte zeigen ihren Pfad
        assert_eq!(weg_dorthin("/hd0/1/x"), "/hd0/1/x");
    }

    #[test]
    fn nur_passende_dateien() {
        let d = std::env::temp_dir().join(format!("dialogfilter_{}", std::process::id()));
        std::fs::create_dir_all(d.join("Ordner")).unwrap();
        for n in ["a.JPG", "b.txt", "c.png", "ohne"] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        datei::einhaengen("sys", &d);
        let namen = |e: &[&str]| {
            let (v, fehlt) = eintraege("/sys", e);
            (v.into_iter().map(|(n, _)| n).collect::<Vec<_>>().join(" "), fehlt)
        };
        assert_eq!(namen(&[]), ("Ordner a.JPG b.txt c.png ohne".to_string(), false));
        assert_eq!(namen(BILDER), ("Ordner a.JPG c.png".to_string(), true));
        assert_eq!(namen(PDF), ("Ordner".to_string(), true));
        let _ = std::fs::remove_dir_all(d);
    }
}
