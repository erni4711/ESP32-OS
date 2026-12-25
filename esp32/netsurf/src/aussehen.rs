//! Z83: Aussehen des Browsers – die Bedienelemente aus den Bausteinen der
//! Oberfläche (`kolibri::ui`) und die geglättete Schrift für Webseiten
//! (`kern::glatt`). C-Seite: c/aussehen.c.

use core::ffi::{CStr, c_char};
use kern::grafik::{Puffer, Zeichner};
use kern::thema;
use kolibri::ui::{self, Art, Schrift, Zeichen};

/// Ein Zeichen für c/aussehen.c (`struct ns_glyphe`): Vorschub, Lage ab
/// Schreibpunkt und Grundlinie, Masse, 4 Bit Deckung je Punkt.
#[repr(C)]
pub struct Glyphe {
    vorschub: i32,
    dx: i32,
    dy: i32,
    b: i32,
    h: i32,
    px: *const u8,
}

/// Geglättete Schrift und neue Bedienelemente? Im Stil „KolibriOS“ bleibt
/// der Browser bei der Pixelschrift.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_glatt() -> bool {
    !thema::oldschool() && kern::glatt::vorbereiten()
}

/// Zeichen `c` der Schrift `kennung`; false = nicht darin.
///
/// # Safety
/// `aus` zeigt auf eine `struct ns_glyphe`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_glyphe_holen(kennung: u8, c: u32, aus: *mut Glyphe) -> bool {
    let Some(g) = kern::glatt::glyphe(kennung, c) else { return false };
    let grund = kern::glatt::grund_von(kennung);
    // SAFETY: Zeiger vom Aufrufer; die Bilddaten leben bis zum Ausschalten.
    unsafe { aus.write(Glyphe { vorschub: g.vorschub, dx: g.dx, dy: g.dy - grund, b: g.b, h: g.h, px: g.px.as_ptr() }) };
    true
}

/// Zeichen der Pixelschrift 8 × 16 (16 Zeilen, Bit 7 links) für den Stil
/// „KolibriOS“ und Zeichen, die der glatten Schrift fehlen.
///
/// # Safety
/// `aus` fasst 16 Byte.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_pixel_glyphe(c: u32, fett: bool, aus: *mut u8) -> bool {
    // Satzzeichen, die die Schrift nicht kennt
    let c = match char::from_u32(c).unwrap_or('\u{FFFD}') {
        '„' | '“' | '”' | '«' | '»' => '"',
        '‚' | '‘' | '’' => '\'',
        '–' | '—' | '−' | '\u{2010}' | '\u{2011}' => '-',
        '•' => '·',
        '…' => '.',
        '\u{2009}' | '\u{202F}' | '\u{3000}' => ' ',
        c => c,
    };
    let g = kern::schrift::glyphe(c);
    let unbekannt = c != '\0' && g == kern::schrift::glyphe('\0');
    if unbekannt && !c.is_whitespace() {
        return false;
    }
    for (i, b) in g.iter().enumerate() {
        let b = if fett { b | b << 1 } else { *b };
        // SAFETY: siehe oben.
        unsafe { aus.add(i).write(if unbekannt { 0 } else { b.reverse_bits() }) };
    }
    true
}

/// 0xRRGGBB → 0xFFBBGGRR (Farben in NetSurf).
fn abgr(c: u32) -> u32 {
    0xFF00_0000 | (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF
}

/// Schriftfarbe (0) und Akzentfarbe (1) der Bedienelemente.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_farbe(welche: i32) -> u32 {
    abgr(if welche == 1 { thema::akzent() } else { ui::farben().text })
}

/// Kennung des jetzigen Aussehens (nie 0): ändert sie sich, zeichnet
/// c/aussehen.c alle Bedienelemente neu.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_aussehen_stand() -> u32 {
    use core::sync::atomic::Ordering::Relaxed;
    let teile = [u32::from(thema::STIL.load(Relaxed)), u32::from(ui::farben().dunkel), u32::from(thema::KLARHEIT.load(Relaxed)), u32::from(thema::AKZENT.load(Relaxed)), kern::glas::DESKTOP_STAND.load(Relaxed)];
    teile.iter().fold(1, |h: u32, t| h.wrapping_mul(31).wrapping_add(*t)) | 1 << 31
}

/// Z100: Knopf-Kennung fürs Wischen vom linken Rand (Ereignis 3 in
/// c/flaeche_esp32os.c tippt dann auf „Zurück“ der Werkzeugleiste).
const K_ZURUECK: u32 = 90;
static ZURUECK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Gibt es eine Seite zurück? `an` < 0: noch einmal melden (nach 12.1 ist es
/// vergessen).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_zurueck_melden(an: i32) {
    use core::sync::atomic::Ordering::Relaxed;
    if an >= 0 {
        ZURUECK.store(an > 0, Relaxed);
    }
    kern::sys::zurueck_setzen(if ZURUECK.load(Relaxed) { K_ZURUECK } else { 0 });
}

/// Dunkles Design (für die eigenen Seiten des Browsers)?
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_dunkel() -> bool {
    ui::farben().dunkel
}

/// Zeichen der Bedienelemente (NS_Z_… in c/aussehen.h).
const ZEICHEN: [Zeichen; 9] =
    [Zeichen::Zurueck, Zeichen::Vor, Zeichen::Aktualisieren, Zeichen::Zu, Zeichen::Stern, Zeichen::SternVoll, Zeichen::Mehr, Zeichen::Plus, Zeichen::Info];

/// Bits von `zustand` (NS_ZU_… in c/aussehen.h).
const AUS: u32 = 1;
const GEDRUECKT: u32 = 2;
const GEWAEHLT: u32 = 4;
const FEHLER: u32 = 8;
const HINWEIS: u32 = 16;

/// Bedienelement in `aus` zeichnen (RGB565, `w` × `h`), samt dem Glas des
/// Fensters darunter. (`x`, `y`): Lage im Arbeitsbereich. `t0`/`t1`: Anfang
/// und Länge des Schiebers bei Bildlaufleisten, Fortschritt (0–1000, sonst
/// −1) bei Meldungen.
///
/// # Safety
/// `text` ist null oder nullterminiert, `aus` fasst `w * h` Punkte.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C-unwind" fn ns_malen(art: i32, zeichen: i32, zustand: u32, text: *const c_char, x: i32, y: i32, w: i32, h: i32, t0: i32, t1: i32, aus: *mut u16) {
    if w <= 0 || h <= 0 {
        return;
    }
    let n = (w * h) as usize;
    // SAFETY: siehe oben.
    let (text, ziel) = unsafe { (if text.is_null() { "".into() } else { CStr::from_ptr(text).to_string_lossy() }, core::slice::from_raw_parts_mut(aus, n)) };
    let f = ui::farben();
    // knapper Heap: einfarbig statt „Speicher voll“
    let mut px = Vec::new();
    if px.try_reserve_exact(n).is_err() {
        ziel.fill(kern::grafik::zu565(f.grund));
        return;
    }
    px.resize(n, kern::grafik::zu565(f.grund));
    let mut p = Puffer { w: w as usize, h: h as usize, px };
    let mut z = Zeichner::neu(&mut p);
    // Lage auf dem Bildschirm: Fenster bei (0, 0), Rand 5, Kopf 48
    z.schirm = (x + 5, y + 48);
    kern::fenster::grund_malen(&mut z, (0, 0, w, h), thema::Grundart::Grund);
    let z = &mut z;
    let (cx, cy) = (w / 2, h / 2);
    let was = ZEICHEN.get(zeichen as usize).copied();
    let farbe = if zustand & AUS != 0 { f.text3 } else { f.text };
    let gedrueckt = zustand & GEDRUECKT != 0;
    match art {
        // runder Knopf mit Zeichen (Zurück, Vor, Laden, Stern, Menü)
        1 => {
            let r = (w.min(h) / 2 - 1).min(17);
            if zustand & AUS == 0 {
                ui::z_perle(z, (cx - r, cy - r, 2 * r, 2 * r), r, f.perle);
            }
            if gedrueckt {
                ui::z_schleier(z, (cx - r, cy - r, 2 * r, 2 * r), r, f.druck);
            }
            if let Some(s) = was {
                ui::z_zeichen(z, cx, cy, 20, s, if zustand & GEWAEHLT != 0 { thema::akzent_text() } else { farbe });
            }
        }
        // Eingabefeld (Adresse)
        2 => ui::z_schleier(z, (0, 1, w, h - 2), (h - 2) / 2, f.fuellung),
        // Zahl der Tabs in einem Rahmen
        3 => {
            let r = (h / 2 - 1).min(17);
            ui::z_perle(z, (cx - r, cy - r, 2 * r, 2 * r), r, f.perle);
            if gedrueckt {
                ui::z_schleier(z, (cx - r, cy - r, 2 * r, 2 * r), r, f.druck);
            }
            let l = (cx - 9, cy - 9, 18, 18);
            ui::z_schleier(z, l, 5, (f.text, 256));
            z.rund(l.0 + 2, l.1 + 2, 14, 14, kern::grafik::Ecken::rund(if thema::oldschool() { 0 } else { 3 }), thema::misch(f.grund, f.flaeche, 128));
            ui::z_mitte(z, l.0 + 1, cy, 16, Schrift::KleinFett, &text, f.text);
        }
        // Zeile einer Liste (Tabs)
        4 => {
            if zustand & GEWAEHLT != 0 {
                ui::z_schleier(z, (0, 1, w, h - 2), 11, (thema::akzent(), if f.dunkel { 84 } else { 36 }));
            }
            if gedrueckt {
                ui::z_schleier(z, (0, 1, w, h - 2), 11, f.druck);
            }
            ui::z_text(z, 14, cy, w - 28, if zustand & GEWAEHLT != 0 { Schrift::TextFett } else { Schrift::Text }, &text, f.text);
        }
        // Knopf mit Text
        5 => {
            ui::z_knopf(z, f, (0, 0, w, h), if zustand & AUS != 0 { Art::Aus } else { Art::Normal }, was, &text);
            if gedrueckt {
                ui::z_schleier(z, (0, 0, w, h), (h * 3 / 10).clamp(4, 16), f.druck);
            }
        }
        // Bildlaufleisten: nur der Schieber; keiner, wenn alles zu sehen ist
        6 | 7 if t0 <= 0 && t1 >= (if art == 6 { h } else { w }) - 4 => {}
        6 => ui::z_schleier(z, (w / 2 - 2, t0 + 2, 4, (t1 - 4).max(20)), 2, (f.text, 100)),
        7 => ui::z_schleier(z, (t0 + 2, h / 2 - 2, (t1 - 4).max(20), 4), 2, (f.text, 100)),
        // Meldung über der Seite
        8 => {
            let (s, c) = if zustand & FEHLER != 0 {
                (Zeichen::Warnung, f.rot)
            } else if zustand & HINWEIS != 0 {
                (Zeichen::Info, f.orange)
            } else {
                (Zeichen::Laden, thema::akzent_text())
            };
            ui::z_schleier(z, (0, 0, w, h), 0, (c, if f.dunkel { 50 } else { 28 }));
            ui::z_zeichen(z, 16, cy, 16, s, c);
            ui::z_text(z, 30, cy, w - 40, Schrift::Klein, &text, f.text);
            if t0 >= 0 {
                z.fuellen565(w * t0 / 1000, h - 2, w * t1 / 1000, 2, kern::grafik::zu565(thema::akzent()));
            }
        }
        _ => {}
    }
    ziel.copy_from_slice(&p.px);
}

/// Menü des Browsers als Fenster des Systems (Glas): gewählter Eintrag oder
/// −1. (`x`, `y`): rechte obere Ecke im Arbeitsbereich; `texte`: Einträge,
/// mit Zeilenende getrennt.
///
/// # Safety
/// `texte` ist nullterminiert.
#[cfg(target_pointer_width = "32")]
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_menue(texte: *const c_char, x: i32, y: i32) -> i32 {
    // SAFETY: siehe oben.
    let t = unsafe { CStr::from_ptr(texte) }.to_string_lossy().into_owned();
    let eintraege: Vec<&str> = t.lines().collect();
    kolibri::dialog::kontextmenue(x + 5, y + 48, &eintraege).map_or(-1, |i| i as i32)
}
