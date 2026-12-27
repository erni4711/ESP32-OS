//! Z83: Aussehen des Browsers – die Bedienelemente aus den Bausteinen der
//! Oberfläche (`kolibri::ui`) und die geglättete Schrift für Webseiten
//! (`kern::glatt`, H4: `kern::umriss`). C-Seite: c/aussehen.c, c/nativ.c.

use core::ffi::{CStr, c_char, c_void};
use kern::grafik::{Puffer, Zeichner};
use kern::mass::Mass;
use kern::{rollflaeche, thema, umriss};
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

/// H4: Kommt die Schrift aus Umrissen (Massstab nicht 1)?
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_umriss() -> bool {
    umriss::an()
}

/// Vorschub von `c` in 1/64 Punkten; < 0 = nicht in der Schrift.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_umriss_vorschub(kennung: u8, c: u32) -> i32 {
    char::from_u32(c).and_then(|c| umriss::vorschub_von(kennung, c)).unwrap_or(-1)
}

/// Ein Zeichen an seiner Stelle für c/aussehen.c (`struct ns_gesetzt`).
#[repr(C)]
pub struct Gesetzt {
    /// Schreibpunkt in 1/64 Gerätepunkten.
    lage: i32,
    zeichen: u32,
    kennung: u8,
}

/// `n` Zeichen im Massstab `mass` (Viertel) nacheinander an `f`: `dx` ab dem
/// Ursprung von `lage`, `dy` ab der Grundlinie.
///
/// `f` ist `extern "C"`: Es läuft im Kern-Abschnitt, dort endet kein Programm.
/// (Mit `"C-unwind"` an dieser Stelle fehlt der Firmware beim Linken
/// `rust_eh_personality`; Compiler vom 19.10.)
///
/// # Safety
/// `liste` zeigt auf `n` Zeichen.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_umriss_zeichen(liste: *const Gesetzt, n: usize, mass: i32, f: extern "C" fn(*mut c_void, *const Glyphe), pw: *mut c_void) {
    // SAFETY: siehe oben.
    let liste = unsafe { core::slice::from_raw_parts(liste, n) };
    let zeichen = liste.iter().map(|z| umriss::Einzeln { kennung: z.kennung, zeichen: char::from_u32(z.zeichen).unwrap_or(' '), lage: z.lage });
    umriss::einzeln(Mass::aus_vierteln(mass), zeichen, |_, dx, dy, b, h, px| {
        f(pw, &Glyphe { vorschub: 0, dx, dy, b, h, px: px.as_ptr() });
    });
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

/// Schriftfarbe (0), Akzentfarbe (1), die der Hinweise in leeren Feldern (2)
/// und die hinter markiertem Text (3).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_farbe(welche: i32) -> u32 {
    abgr(match welche {
        1 => thema::akzent(),
        2 => ui::farben().text2,
        3 => thema::misch(ui::farben().flaeche, thema::akzent(), if ui::farben().dunkel { 140 } else { 90 }),
        _ => ui::farben().text,
    })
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

/// Käme eine Seite aus dem Netz jetzt an? (Am PC immer.)
#[unsafe(no_mangle)]
extern "C-unwind" fn ns_netz_da() -> bool {
    !kern::wlan::vorhanden() || kern::wlan::zustand().verbunden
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
const FERTIG: u32 = 32;

/// Geliehenes Bild für c/nativ.c (`struct ns_ziel`).
#[repr(C)]
pub struct Ziel {
    /// Punkt (0, 0) des Arbeitsbereichs, `zeile` Byte je Zeile.
    px: *mut u16,
    zeile: i32,
    mass: i32,
    /// Lage des Arbeitsbereichs im Fenster (logisch).
    ox: i32,
    oy: i32,
    /// Sichtbar in Gerätepunkten ab (0, 0); zurück: was bemalt wurde.
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

/// H4: `f` zeichnet direkt in das Bild des eigenen Fensters (Gerätepunkte).
/// So lange ist es gesperrt: `f` wartet auf nichts.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_fenster_leihen(f: extern "C" fn(*mut c_void, *mut Ziel), pw: *mut c_void) {
    kern::sys::malen(|z| {
        z.geraet(|g, l| {
            let (gx, gy) = (g.ox, g.oy);
            let mut ziel = Ziel {
                // (für einen Streifen der Rollfläche liegt der Punkt (0, 0)
                // vor dem Bild; bemalt wird nur, was in x0..y1 liegt)
                px: g.p.px.as_mut_ptr().wrapping_offset(gy as isize * g.p.w as isize + gx as isize),
                zeile: g.p.w as i32 * 2,
                mass: l.mass.viertel(),
                ox: l.ox,
                oy: l.oy,
                x0: g.clip.x0 - gx,
                y0: g.clip.y0 - gy,
                x1: g.clip.x1 - gx,
                y1: g.clip.y1 - gy,
            };
            f(pw, &mut ziel);
            let gemalt = kern::grafik::Clip { x0: ziel.x0 + gx, y0: ziel.y0 + gy, x1: ziel.x1 + gx, y1: ziel.y1 + gy };
            g.beruehrt = g.beruehrt.vereinigung(gemalt);
        });
    });
}

/// Bedienelement direkt in das eigene Fenster zeichnen, samt dem Glas
/// darunter: `kasten` = Lage und Grösse im Arbeitsbereich, `sicht` = Ecken
/// des Ausschnitts. `t0`/`t1`: oberste Zeile und Höhe der Seite bei der
/// Bildlaufleiste rechts, Anfang und Länge des Schiebers bei der unten,
/// Fortschritt (0–1000, sonst −1) bei Meldungen.
///
/// # Safety
/// `text` ist null oder nullterminiert, `kasten` und `sicht` haben 4 Zahlen.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C-unwind" fn ns_malen_fenster(art: i32, zeichen: i32, zustand: u32, text: *const c_char, kasten: *const [i32; 4], sicht: *const [i32; 4], t0: i32, t1: i32) {
    // SAFETY: siehe oben.
    let (text, [x, y, w, h], [x0, y0, x1, y1]) = unsafe { (text_von(text), *kasten, *sicht) };
    kern::sys::malen(|z| {
        let (ox, oy) = (z.ox, z.oy);
        z.clip = z.clip.schnitt(kern::grafik::Clip { x0: ox + x0.max(x), y0: oy + y0.max(y), x1: ox + x1.min(x + w), y1: oy + y1.min(y + h) });
        (z.ox, z.oy) = (ox + x, oy + y);
        if !z.clip.leer() {
            teil(z, art, zeichen, zustand, &text, w, h, t0, t1);
        }
    });
}

/// SAFETY: `text` ist null oder nullterminiert und lebt lange genug.
unsafe fn text_von<'a>(text: *const c_char) -> std::borrow::Cow<'a, str> {
    if text.is_null() { "".into() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy() }
}

/// Wie [`ns_malen_fenster`] ohne Fenster (Prüf-Fläche der PC-Tests): in `aus`
/// (RGB565 im Massstab `mass`, Viertel).
///
/// # Safety
/// `text` ist null oder nullterminiert, `aus` fasst alle Gerätepunkte des
/// Kastens.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C-unwind" fn ns_malen(art: i32, zeichen: i32, zustand: u32, text: *const c_char, x: i32, y: i32, w: i32, h: i32, t0: i32, t1: i32, mass: i32, aus: *mut u16) {
    if w <= 0 || h <= 0 {
        return;
    }
    let mass = Mass::aus_vierteln(mass);
    // auf dem Raster beginnen, damit die Kanten wie in der Fläche liegen
    let (rx, ry) = (x.rem_euclid(4), y.rem_euclid(4));
    let mut p = Puffer::im_mass((w + rx) as usize, (h + ry) as usize, ui::farben().grund, mass);
    let mut z = Zeichner::neu(&mut p);
    // Lage auf dem Bildschirm: Fenster bei (0, 0), Rand 5, Kopf 48
    z.schirm = (x - rx + 5, y - ry + 48);
    (z.ox, z.oy) = (rx, ry);
    // SAFETY: siehe oben.
    teil(&mut z, art, zeichen, zustand, &unsafe { text_von(text) }, w, h, t0, t1);
    let (gx, gy, gb) = (mass.kante(rx) as usize, mass.kante(ry) as usize, p.gw());
    for (i, zeile) in p.px.chunks_exact(gb).skip(gy).enumerate() {
        // SAFETY: siehe oben.
        unsafe { core::ptr::copy_nonoverlapping(zeile[gx..].as_ptr(), aus.add(i * (gb - gx)), gb - gx) };
    }
}

#[allow(clippy::too_many_arguments)]
fn teil(z: &mut Zeichner<'_>, art: i32, zeichen: i32, zustand: u32, text: &str, w: i32, h: i32, t0: i32, t1: i32) {
    kern::fenster::grund_malen(z, (0, 0, w, h), thema::Grundart::Grund);
    let f = ui::farben();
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
            ui::z_mitte(z, l.0 + 1, cy, 16, Schrift::KleinFett, text, f.text);
        }
        // Zeile einer Liste (Tabs)
        4 => {
            if zustand & GEWAEHLT != 0 {
                ui::z_schleier(z, (0, 1, w, h - 2), 11, (thema::akzent(), if f.dunkel { 84 } else { 36 }));
            }
            if gedrueckt {
                ui::z_schleier(z, (0, 1, w, h - 2), 11, f.druck);
            }
            ui::z_text(z, 14, cy, w - 28, if zustand & GEWAEHLT != 0 { Schrift::TextFett } else { Schrift::Text }, text, f.text);
        }
        // Knopf mit Text
        5 => {
            ui::z_knopf(z, f, (0, 0, w, h), if zustand & AUS != 0 { Art::Aus } else { Art::Normal }, was, text);
            if gedrueckt {
                ui::z_schleier(z, (0, 0, w, h), (h * 3 / 10).clamp(4, 16), f.druck);
            }
        }
        // Bildlaufleisten: nur der Schieber; keiner, wenn alles zu sehen ist
        7 if t0 <= 0 && t1 >= w - 4 => {}
        6 => {
            if let Some(g) = rollflaeche::griff((w / 2 - 2, 2, 4, h - 4), t1, h, t0) {
                ui::z_schleier(z, g, g.2 / 2, (f.text, rollflaeche::GRIFF_DECKUNG));
            }
        }
        7 => ui::z_schleier(z, (t0 + 2, h / 2 - 2, (t1 - 4).max(20), 4), 2, (f.text, 100)),
        // Meldung über der Seite
        8 => {
            let (s, c) = if zustand & FEHLER != 0 {
                (Zeichen::Warnung, f.rot)
            } else if zustand & HINWEIS != 0 {
                (Zeichen::Info, f.orange)
            } else if zustand & FERTIG != 0 {
                (Zeichen::Haken, thema::akzent_text())
            } else {
                (Zeichen::Laden, thema::akzent_text())
            };
            ui::z_schleier(z, (0, 0, w, h), 0, (c, if f.dunkel { 50 } else { 28 }));
            ui::z_zeichen(z, 16, cy, 16, s, c);
            ui::z_text(z, 30, cy, w - 40, Schrift::Klein, text, f.text);
            if t0 >= 0 {
                z.fuellen565(w * t0 / 1000, h - 2, w * t1 / 1000, 2, kern::grafik::zu565(thema::akzent()));
            }
        }
        _ => {}
    }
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
