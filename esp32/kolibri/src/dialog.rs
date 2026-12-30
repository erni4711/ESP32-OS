//! proc_lib nativ (KolibriOS `develop/libraries/proc_lib`): Datei-Dialog
//! (Öffnen/Speichern/Ordner wählen) und Farbdialog. Im Original startet
//! proc_lib die Programme `opendial`/`colrdial`; hier läuft der Dialog als
//! eigener Faden mit eigenem Touch-Fenster im aufrufenden Programm, der
//! Aufrufer wartet wie beim Original auf das Ergebnis.
//!
//! Touch: grosse Zeilen zum Wischen, Tippen auf einen Ordner öffnet ihn, auf
//! eine Datei wählt sie; beim Speichern Eingabefeld (Bildschirmtastatur über
//! box_lib).

use kern::ordnen::Ordnen;
use crate::boxlib::{EditBox, edit_box_draw, edit_box_key, edit_box_mouse};
use crate::orte;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t as sp;
use kern::{datei, sys};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::schloss::Mutex;
use std::sync::{Arc, OnceLock};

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
pub const BILDER: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp"];
pub const PDF: &[&str] = &["pdf"];

/// Ordner und Dateien mit einer der `endungen` (leer: alle); dazu, ob
/// deshalb etwas fehlt. Zuoberst stehen die Laufwerke; was dem System gehört,
/// fehlt (im Stil „KolibriOS“ steht alles da wie früher).
fn eintraege(pfad: &str, endungen: &[&str]) -> (Vec<(String, bool)>, bool) {
    let alt = kern::thema::oldschool();
    if pfad == "/" && !alt {
        return (orte::laufwerke().iter().map(|l| (l[1..].to_string(), true)).collect(), false);
    }
    let mut v = alle_eintraege(pfad);
    if !alt {
        let p = pfad.trim_end_matches('/');
        v.retain(|(name, _)| !orte::des_systems(&format!("{p}/{name}")));
        // nach dem Namen, der dasteht
        v.ordnen_je(|e| (!e.1, kern::ordnen::namen(&gezeigt(p, e))));
    }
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
    v.ordnen_je(|e| (!e.1, kern::ordnen::namen(&e.0)));
    v
}

/// Name eines Eintrags, wie er dasteht: eigene Ordner in der Sprache der
/// Oberfläche.
fn gezeigt(pfad: &str, (name, ordner): &(String, bool)) -> String {
    if *ordner { orte::name(&format!("{}/{name}", pfad.trim_end_matches('/'))).to_string() } else { name.clone() }
}

/// Ordner darüber; über einem Laufwerk kommt gleich die Liste der Laufwerke.
fn eltern(p: &str) -> String {
    if !kern::thema::oldschool() && orte::laufwerke().contains(&p) {
        return "/".into();
    }
    let t = datei::normalisieren(p, "/");
    format!("/{}", t[..t.len().saturating_sub(1)].join("/"))
}

/// Zeichen zum Dateinamen.
pub fn zeichen_von(name: &str, ordner: bool) -> Zeichen {
    if ordner {
        return Zeichen::Ordner;
    }
    match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
        Some("jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp") => Zeichen::Bild,
        Some("mp3" | "wav" | "ogg" | "oga" | "mid" | "midi" | "aac" | "m4a" | "m4b") => Zeichen::Note,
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
    /// Zu diesen Pfaden gibt es jetzt ein Bild.
    fn abholen(&mut self) -> Vec<String>;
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

/// Wartet, bis der Faden eines Dialogs sein Ergebnis hinlegt. So lange
/// braucht das Programm nichts von seinem freien Speicher.
fn abwarten<T>(ergebnis: &Mutex<Option<T>>) -> T {
    sys::speicher_loslassen(|| {
        loop {
            if let Some(r) = ergebnis.lock().unwrap_or_else(|e| e.into_inner()).take() {
                return r;
            }
            sys::warten(2);
        }
    })
}

#[cfg_attr(target_os = "espidf", optimize(size))]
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
    abwarten(&ergebnis)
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

/// Was die Liste zeigt.
struct Dateiliste {
    pfad: String,
    /// Name und ob es ein Ordner ist
    zeilen: Vec<(String, bool)>,
    /// Dateien gäbe es, aber keine passenden
    fehlt: bool,
    lauf: Bildlauf,
    /// Bilder zeigen, was darin ist (wie in „Dateien“)
    klein: Option<Box<dyn Vorschau>>,
    /// zählt die geöffneten Ordner
    nr: u32,
    /// Seit wann der angetippte Ordner zu sehen ist (1/100 s)
    ab: u32,
}

impl Dateiliste {
    fn oeffnen(&mut self, pfad: String, endungen: &[&str]) {
        let pfad = if kern::thema::oldschool() { pfad } else { orte::einheitlich(&pfad) };
        (self.zeilen, self.fehlt) = eintraege(&pfad, endungen);
        (self.pfad, self.lauf, self.nr) = (pfad, Bildlauf::default(), self.nr + 1);
    }

    fn ganz(&self, name: &str) -> String {
        format!("{}/{name}", self.pfad.trim_end_matches('/'))
    }

    /// Als Rollfläche; `b`: Breite des Arbeitsbereichs.
    fn mit<R>(&mut self, sicht: Lage, b: i32, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
        let n = self.zeilen.len() as i32;
        let r = ui::Rollbild::neu(sicht, n * ZEILE).nr(0, self.nr).zeilen(0, ZEILE).leiste((b - 9, sicht.1 + 4, 4, sicht.3 - 8), 0);
        let mut lauf = self.lauf;
        let e = f(&r, &mut lauf, &mut |teil| self.malen(b, teil));
        self.lauf = lauf;
        if let Some(mut k) = self.klein.take() {
            let (von, bis) = r.sichtbar(&lauf);
            let zeilen = (von / ZEILE).clamp(0, n) as usize..((bis + ZEILE - 1) / ZEILE).clamp(0, n) as usize;
            let bilder = self.zeilen[zeilen].iter().filter(|e| !e.1 && zeichen_von(&e.0, false) == Zeichen::Bild);
            let bilder: Vec<String> = bilder.map(|e| self.ganz(&e.0)).collect();
            GEZEIGT.store(bilder.iter().filter(|p| k.bild(p).is_some()).count() as u32, Relaxed);
            k.zeigen(bilder);
            self.klein = Some(k);
        }
        e
    }

    fn malen(&self, b: i32, teil: &ui::Teil) {
        let f = ui::farben();
        if self.zeilen.is_empty() {
            let (titel, satz) = if self.fehlt {
                (sp("No matching files", "Keine passenden Dateien"), sp("Look in another folder.", "Schau in einem anderen Ordner nach."))
            } else {
                (sp("Empty folder", "Leerer Ordner"), sp("There are no files here yet.", "Hier liegen noch keine Dateien."))
            };
            ui::leerzustand((6, teil.sicht.1, b - 12, teil.sicht.3), Zeichen::Ordner, titel, satz, false);
        }
        for (i, y) in teil.zeilen(self.zeilen.len(), ZEILE) {
            let (n, ordner) = &self.zeilen[i];
            let vorschau = self.klein.as_ref().filter(|_| !*ordner).and_then(|k| k.bild(&self.ganz(n)));
            let zeichen = match n.as_str() {
                "sd0/1" => Zeichen::Sd,
                "rd/1" => Zeichen::Chip,
                n => zeichen_von(n, *ordner),
            };
            let n = &kern::glatt::kuerzen_mitte(Schrift::Text, &gezeigt(&self.pfad, &self.zeilen[i]), b - 94);
            sys::malen(|z| {
                let cy = y + ZEILE / 2;
                if let Some(px) = vorschau {
                    // feiner Rand: Eine weisse Zeichnung hat sonst keinen
                    const S: i32 = VORSCHAU_SEITE;
                    ui::z_schleier(z, (24 - S / 2 - 1, cy - S / 2 - 1, S + 2, S + 2), 8, (f.text, 44));
                    z.bild_rund(24 - S / 2, cy - S / 2, S, px, 7);
                } else {
                    ui::z_zeichen(z, 24, cy, 20, zeichen, if *ordner { kern::thema::akzent_text() } else { f.text2 });
                }
                ui::z_text(z, 50, cy, b - 94, Schrift::Text, n, f.text);
                if *ordner {
                    ui::z_zeichen(z, b - 28, cy, 16, Zeichen::Vor, f.text3);
                }
                ui::z_linie(z, f, 50, y + ZEILE - 1, b - 68);
            });
            teil.ziel(KNOPF_EINTRAG + i as u32, (teil.sicht.0, y, teil.sicht.2 - 8, ZEILE - 1));
        }
    }
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn dialog_lauf(modus: Modus, pfad: String, name: String, groesse: (u32, u32), lage: (u32, u32), endungen: &[&str]) -> Option<String> {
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
    let klein = VORSCHAU.get().filter(|_| !kern::thema::oldschool()).map(|f| f());
    let mut l = Dateiliste { pfad: String::new(), zeilen: Vec::new(), fehlt: false, lauf: Bildlauf::default(), klein, nr: 0, ab: 0 };
    l.oeffnen(pfad, endungen);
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
        let zeichnen = |l: &mut Dateiliste, feld: &mut EditBox| {
            let f = ui::farben();
            feldfarben(feld);
            sys::neuzeichnen(1);
            sys::fenster((lage.0 as u32) << 16 | (w - 1) as u32, (lage.1 as u32) << 16 | (h - 1) as u32, 0x33 << 24 | ui::dialoggrund(), 0, Some(titel()));
            if alt {
                alt_zeichnen(&l.zeilen, l.lauf, &l.pfad, sicht, b);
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
            let pfad = l.pfad.as_str();
            // (bei nur einem Laufwerk gibt es darüber nichts zu wählen)
            let oben = pfad == "/";
            let oberst = oben || eltern(pfad) == "/" && orte::laufwerke().len() < 2;
            // rund wie überall sonst; zuoberst blass
            sys::malen(|z| {
                if oberst {
                    ui::z_schleier(z, (10, 3, 36, 36), 18, (f.fuellung.0, f.fuellung.1 / 2));
                    ui::z_zeichen(z, 28, 21, 20, Zeichen::Zurueck, f.text3);
                } else {
                    ui::z_rund(z, f, 28, 21, 18, Zeichen::Zurueck);
                }
            });
            if !oberst {
                ui::ziel(KNOPF_ELTERN, (4, 0, 48, 43));
            }
            sys::zurueck_setzen(if oberst { 0 } else { KNOPF_ELTERN });
            // das Ende des Pfads ist das Wichtige
            let (name, weg) = (orte::name(pfad), orte::weg_dorthin(pfad));
            ui::text(60, if weg.is_empty() { 21 } else { 13 }, b - 70, Schrift::TextFett, name, f.text);
            ui::text(60, 31, b - 70, Schrift::Klein, &weg, f.text2);
            l.mit(sicht, b, |r, lauf, malen| r.zeichnen(lauf, malen));
            if modus == Modus::Speichern {
                feld.top = (hoch - fuss + 8) as u32;
                feld.left = 10;
                edit_box_draw(feld);
            }
            let by = hoch - 46;
            let kb = 124;
            let mut x = b - 8 - kb;
            if modus != Modus::Oeffnen {
                // die Liste der Laufwerke ist kein Ordner
                ui::knopf(KNOPF_OK, (x, by, kb, 40), if oben { Art::Aus } else { Art::Haupt }, if modus == Modus::Speichern { sp("Save", "Speichern") } else { sp("Select", "Wählen") });
                x -= kb + 8;
            }
            ui::knopf(KNOPF_AB, (x, by, kb, 40), Art::Normal, sp("Cancel", "Abbrechen"));
            sys::neuzeichnen(2);
        };
        let laedt = l.klein.as_ref().is_some_and(|k| k.laedt());
        match if laedt { sys::warte_ereignis_max(5) } else { sys::warte_ereignis() } {
            0 => {
                for p in l.klein.as_mut().map_or(Vec::new(), |k| k.abholen()) {
                    if let Some(i) = l.zeilen.iter().position(|e| !e.1 && l.ganz(&e.0) == p) {
                        let y = i as i32 * ZEILE;
                        l.mit(sicht, b, |r, lauf, malen| r.erneuern(lauf, (y, y + ZEILE), malen));
                    }
                }
            }
            1 => zeichnen(&mut l, &mut feld),
            2 => {
                let k = sys::taste();
                if k & 0xFF == 0 && k >> 8 & 0xFF == 27 {
                    return None;
                }
                if modus == Modus::Speichern {
                    edit_box_key(&mut feld, k);
                }
            }
            6 => {
                if modus == Modus::Speichern {
                    edit_box_mouse(&mut feld);
                }
                if !alt {
                    l.mit(sicht, b, |r, lauf, malen| r.rollen(lauf, malen));
                    continue;
                }
                // im Stil „KolibriOS“ zeilenweise
                let s = sys::maus(7) as i16 as i32;
                let ziel = (l.lauf.oben / ALT_ZEILE + s.signum() * 3) * ALT_ZEILE;
                if l.lauf.setzen(ziel, l.zeilen.len() as i32 * zeile_h, sicht.3) && s != 0 {
                    zeichnen(&mut l, &mut feld);
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                match id {
                    1 | KNOPF_AB => return None,
                    KNOPF_HOCH | KNOPF_RUNTER => {
                        let d = if id == KNOPF_HOCH { -sicht.3 } else { sicht.3 };
                        let _ = l.lauf.setzen(l.lauf.oben + d, l.zeilen.len() as i32 * zeile_h, sicht.3);
                    }
                    KNOPF_OK => {
                        let n = String::from_utf8_lossy(&namenpuffer[..feld.size as usize]).into_owned();
                        return match modus {
                            Modus::Speichern if !n.is_empty() => Some(l.ganz(&n)),
                            Modus::Ordner => Some(l.pfad),
                            _ => continue,
                        };
                    }
                    KNOPF_ELTERN => {
                        l.oeffnen(eltern(&l.pfad), endungen);
                    }
                    // (ein Doppeltipp auf einen Ordner meint nicht auch, was
                    // darin an derselben Stelle liegt)
                    id if id >= KNOPF_EINTRAG && sys::zeitzaehler().wrapping_sub(l.ab) >= 35 => {
                        if let Some((n, ordner)) = l.zeilen.get((id - KNOPF_EINTRAG) as usize).cloned() {
                            let ganz = l.ganz(&n);
                            if ordner {
                                l.oeffnen(ganz, endungen);
                                l.ab = sys::zeitzaehler();
                            } else if modus == Modus::Oeffnen {
                                return Some(ganz);
                            } else if modus == Modus::Speichern {
                                crate::boxlib::edit_box_set_text(&mut feld, n.as_bytes());
                            }
                        }
                    }
                    _ => {}
                }
                zeichnen(&mut l, &mut feld);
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
        "Copy" | "Kopieren" | "Copy address" | "Adresse kopieren" => Z::Kopieren,
        "Cut" | "Ausschneiden" => Z::Ausschneiden,
        "Paste" | "Einfügen" => Z::Einfuegen,
        "Select" | "Auswählen" => Z::Haken,
        "Select all" | "Alles markieren" => Z::Vollbild,
        "Rename" | "Umbenennen" => Z::Umbenennen,
        "Restore" | "Wiederherstellen" => Z::Rueckgaengig,
        "Reload" | "Neu laden" => Z::Aktualisieren,
        "Change wallpaper" | "Hintergrund ändern" | "Set as wallpaper" | "Als Hintergrund" => Z::Bild,
        "Choose widgets" | "Widgets wählen" => Z::Uhr,
        "Arrange desktop" | "Desktop anordnen" => Z::Gitter,
        "Add to desktop" | "Auf den Desktop" => Z::Plus,
        "Remove from desktop" | "Vom Desktop nehmen" | "Remove widget" | "Widget entfernen" => Z::Minus,
        "Ungroup" | "Auflösen" => Z::Aufloesen,
        "Take out of the folder" | "Aus dem Ordner nehmen" => Z::Ordner,
        "Bookmarks and history" | "Lesezeichen und Verlauf" => Z::Stern,
        "New tab" | "Neuer Tab" | "New window" | "Neues Fenster" => Z::Plus,
        "Home page" | "Startseite" => Z::Welt,
        "Zoom 100 %" => Z::Suche,
        "Load with JavaScript" | "Mit JavaScript laden" | "Load without JavaScript" | "Ohne JavaScript laden" => Z::Konsole,
        "Close" | "Schliessen" => Z::Zu,
        "Delete" | "Löschen" | "Delete permanently" | "Endgültig löschen" | "Remove station" | "Sender entfernen" | "Remove feed" | "Feed entfernen" => Z::Papierkorb,
        // ein Fenster der Taskleiste nach vorn
        s if s.starts_with("Show ") || s.ends_with(" anzeigen") => Z::Vollbild,
        _ => return None,
    })
}

/// Daneben tippen schliesst jedes Menü: Eine Zeile „Abbrechen“ (die letzte)
/// hat nur der Stil „KolibriOS“ wie früher.
fn km_zeilen<'a, 'b>(namen: &'a [&'b str]) -> &'a [&'b str] {
    match namen {
        [davor @ .., "Cancel" | "Abbrechen"] if !kern::thema::oldschool() => davor,
        _ => namen,
    }
}

/// Platz für die Zeichen: nur, wenn ein Eintrag eines hat.
fn km_spalte(namen: &[&str]) -> i32 {
    if !kern::thema::oldschool() && namen.iter().any(|n| km_zeichen(n).is_some()) { 28 } else { 0 }
}

/// Lage des Menüs für einen Klick bei (x, y): (x, y, Breite, Höhe) der Platte
/// auf dem Bildschirm.
pub fn kontextmenue_lage(x: i32, y: i32, namen: &[&str]) -> Lage {
    let namen = km_zeilen(namen);
    let g = sys::bildschirmgroesse();
    let (w, h) = ((g >> 16) as i32 + 1, (g & 0xFFFF) as i32 + 1);
    let b = namen.iter().map(|n| kern::glatt::breite(Schrift::Text, n)).max().unwrap_or(0);
    let mh = namen.len() as i32 * KM_ZEILE + 2 * km_innen();
    if kern::thema::oldschool() {
        let b = (b + 28).clamp(180, 320);
        return (x.min(w - b).max(0), y.min(h - mh).max(0), b, mh);
    }
    let b = b.clamp(110, 260) + 40 + km_spalte(namen);
    (x.min(w - b - 4).max(4), y.min(h - mh - 4).max(4), b, mh)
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
    kontextmenue_solange(x, y, eintraege, || true)
}

/// Wie [`kontextmenue`]; das Menü geht auch zu, sobald `da` false meldet
/// (das Programm, um das es geht, hat sich inzwischen beendet).
pub fn kontextmenue_solange(x: i32, y: i32, eintraege: &[&str], da: impl Fn() -> bool + Send + 'static) -> Option<usize> {
    use std::sync::Arc;
    let namen: Vec<String> = km_zeilen(eintraege).iter().map(|s| s.to_string()).collect();
    let ergebnis: Arc<Mutex<Option<Option<usize>>>> = Arc::new(Mutex::new(None));
    let e2 = ergebnis.clone();
    if sys::faden(48, Box::new(move || *e2.lock().unwrap_or_else(|e| e.into_inner()) = Some(km_lauf(x, y, &namen, &da)))) < 0 {
        return None;
    }
    abwarten(&ergebnis)
}

fn km_lauf(x: i32, y: i32, namen: &[String], gilt: &dyn Fn() -> bool) -> Option<usize> {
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
    // was unter dem Glas liegt (nicht ersatzweise der Desktop: Ringsum stünde
    // sein Bild als Rechteck im Fenster darunter)
    let k = if alt { None } else { sys::unterlage(fx, fy, fw, fh, 14).filter(|k| !matches!(k, kern::glas::Unterlage::Desktop(_))) };
    let mut gezeigt = false;
    // (nur gewöhnliche Fenster: Eine Mitteilung stört das Menü nicht)
    let vorn = || sys::fenster_liste().iter().find(|f| f.aktiv && f.ebene == 0).map(|f| f.pid);
    let da = [vorn(), kern::eigene_pid()];
    loop {
        match sys::warte_ereignis_max(20) {
            // Ein anderes Fenster kam nach vorn, etwa der Wecker: Der nächste
            // Tipp gilt dort und nicht mehr dem Menü
            0 if gezeigt && (!gilt() || vorn().is_some_and(|p| !da.contains(&Some(p)))) => return None,
            1 => {
                let f = ui::farben();
                sys::neuzeichnen(1);
                if !gezeigt {
                    sys::fensterebene(2, u32::MAX, 1);
                }
                sys::fenster((fx as u32) << 16 | (fw - 1) as u32, (fy as u32) << 16 | (fh - 1) as u32, 0x01_000000, 0, None);
                let (ox, oy) = (x - fx, y - fy);
                if !alt && k.is_none() {
                    // Speicher zu knapp fürs Glas: den Untergrund wenigstens
                    // in Streifen holen, sonst stünde die Platte auf einem
                    // hellen Rechteck
                    for yy in (0..fh).step_by(16) {
                        let l = (0, yy, fw, (fh - yy).min(16));
                        let s = sys::unterlage(fx, fy + yy, fw, l.3, 1);
                        sys::malen(|z| match &s {
                            Some(s) => s.einsetzen(z, l, (fx, fy)),
                            None => z.fuellen565(l.0, l.1, l.2, l.3, kern::grafik::zu565(f.grund)),
                        });
                    }
                }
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
                    if let Some(k) = k.as_deref() {
                        k.einsetzen(z, (0, 0, fw, fh), (fx, fy));
                    }
                    // Rand weich: gespiegelte Schrift darin sähe wie ein Fehler aus
                    ui::z_platte(z, (ox, oy, b, mh), 18, &kern::glas::Material { scharf: 0, ..f.feld }, k.as_deref(), (fx, fy));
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
        for (en, de) in [("Open", "Öffnen"), ("Cut", "Ausschneiden"), ("Ungroup", "Auflösen"), ("Remove feed", "Feed entfernen"), ("Change wallpaper", "Hintergrund ändern"), ("New tab", "Neuer Tab")] {
            assert!(super::km_zeichen(en).is_some() && super::km_zeichen(en) == super::km_zeichen(de), "{en} / {de}");
        }
        assert_eq!(super::km_zeichen("15 minutes before"), None);
    }

    /// „Abbrechen“ am Ende hat nur der Stil „KolibriOS“ (`oldschool.rs`).
    #[test]
    fn ohne_abbrechen() {
        assert_eq!(super::km_zeilen(&["Öffnen", "Abbrechen"]), ["Öffnen"]);
        assert_eq!(super::km_zeilen(&["Open", "Close"]), ["Open", "Close"]);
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
    abwarten(&ergebnis)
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
    fn nur_passende_dateien() {
        let d = std::env::temp_dir().join(format!("dialogfilter_{}", std::process::id()));
        std::fs::create_dir_all(d.join("Ordner")).unwrap();
        // die Ordner des Systems stehen nicht zur Wahl
        std::fs::create_dir_all(d.join("settings")).unwrap();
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
