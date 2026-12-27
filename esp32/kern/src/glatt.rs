//! Z81: Geglättete Schriften (Inter und JetBrains Mono, SIL OFL 1.1, siehe
//! `daten/schrift/LICENSE.txt`), mit 4 Bit Deckung je Bildpunkt vorberechnet
//! (`werkzeuge/schrift_bauen.py`, dort steht der Aufbau der Datei).
//!
//! Kennungen 1–4 sind JetBrains Mono im Raster der alten Systemschrift (8×16 und
//! das 2-, 3-, 4-Fache): Jeder Text eines Programms wird damit glatt, ohne
//! dass sich etwas verschiebt. Die übrigen sind Inter, proportional, für
//! neu gestaltete Oberflächen ([`Stil`]).
//!
//! Entpackt wird beim ersten Zeichnen, in den System-Heap (342 KB).

use crate::mass::{Mass, nur_fuer};
use crate::grafik::{Zeichner, zu565};
use crate::umriss;
use std::sync::OnceLock;

struct Schriften {
    d: Vec<u8>,
    /// je Schrift: (Kennung, Zeilenhöhe, Grundlinie, Zeichen, Tabelle)
    kopf: Vec<Kopf>,
}

struct Kopf {
    kennung: u8,
    hoehe: u8,
    grund: u8,
    n: usize,
    tabelle: usize,
    /// Index der Zeichen 0x20..0x7F (die Suche spart sich so das Meiste)
    ascii: [u16; 96],
}

static DATEN: OnceLock<Schriften> = OnceLock::new();

/// None, solange der Speicher dafür fehlt (dann zeichnet die alte Schrift) –
/// der nächste Text versucht es wieder.
fn daten() -> Option<&'static Schriften> {
    if DATEN.get().is_none() {
        // `kern_abschnitt`: die Daten überleben das Programm, das zuerst zeichnet
        crate::prozess::kern_abschnitt(|| {
            if DATEN.get().is_none()
                // H4: nur im Massstab 1; sonst zeichnen die Umrisse
                && crate::mass::gebraucht(crate::mass::Mass::EINS)
                && let Some(s) = crate::dicht::eingebaut(crate::mass::nur_fuer(crate::mass::Mass::EINS, include_bytes!("../daten/schrift/glatt.z"))).and_then(lesen)
            {
                let _ = DATEN.set(s);
            }
        });
    }
    DATEN.get()
}

/// Z172: Schrift schon jetzt entpacken, solange Platz ist (vor dem Wechsel
/// in einen Stil, der sie braucht).
pub fn laden() -> bool {
    if umriss::an() { umriss::vorbereiten() } else { daten().is_some() }
}

/// Beim Start schon entpacken (sonst beim ersten Text, am Board spürbar).
pub fn vorbereiten() -> bool {
    // die Zeichen (Symbole der Knöpfe) gelten in jedem Stil
    zeichen_daten(crate::mass::display());
    !crate::thema::oldschool() && laden()
}

/// So viel Speicher belegen die Schriften nach [`vorbereiten`].
pub fn belegt() -> usize {
    let zeichen = SAETZE.iter().filter_map(|s| s.get()?.as_ref()).map(|s| s.d.len()).sum::<usize>();
    zeichen + umriss::belegt() + DATEN.get().map_or(0, |s| s.d.len())
}

/// Schriften der Oberfläche (Inter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stil {
    /// 13 px: Nebentext
    Klein = 10,
    KleinFett = 11,
    /// 15 px: gewöhnlicher Text
    Text = 12,
    TextFett = 13,
    /// 18 px: Überschrift
    Titel = 14,
    /// 24 px
    Gross = 15,
    /// 34 px
    Riesig = 16,
    /// 56 px, nur Ziffern und `:.,-+%°/`
    Uhr = 17,
    /// 88 px, nur Ziffern
    UhrGross = 18,
    /// 46 px, nur Ziffern
    Mittel = 20,
    /// 132 px, kräftig, nur Ziffern und `:-` (Sperrbildschirm)
    Sperre = 19,
}

/// Ein Zeichen: Vorschub, Lage ab Schreibpunkt und Zeilenoberkante, Masse,
/// Deckung (4 Bit je Punkt, zeilenweise, Zeilen auf Byte gerundet).
pub struct Glyphe<'a> {
    pub vorschub: i32,
    pub dx: i32,
    pub dy: i32,
    pub b: i32,
    pub h: i32,
    pub px: &'a [u8],
}

/// Einfarbige Zeichen der Oberfläche (selbst gezeichnet,
/// `werkzeuge/symbole_bauen.py`, gleiche Reihenfolge).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Zeichen {
    Zurueck,
    Vor,
    Hoch,
    Runter,
    Menue,
    Mehr,
    Plus,
    Minus,
    Zu,
    Haken,
    Suche,
    Zahnrad,
    Papierkorb,
    OrdnerNeu,
    Kopieren,
    Ausschneiden,
    Einfuegen,
    Umbenennen,
    Teilen,
    Laden,
    Speichern,
    Stern,
    SternVoll,
    Herz,
    Wlan0,
    Wlan1,
    Wlan2,
    Wlan3,
    WlanAus,
    AkkuRahmen,
    Blitz,
    Tastatur,
    Mond,
    Sonne,
    Lautsprecher,
    LautsprecherAus,
    Schloss,
    SchlossOffen,
    Glocke,
    GlockeAus,
    Uhr,
    Kalender,
    Start,
    Pause,
    Stopp,
    Naechster,
    Voriger,
    Zufall,
    Wiederholen,
    Drehen,
    Aktualisieren,
    Neustart,
    Aus,
    Info,
    Warnung,
    Frage,
    Thermometer,
    Wind,
    Tropfen,
    Ort,
    Karte,
    Telefon,
    Monitor,
    Maus,
    Stift,
    Radierer,
    Eimer,
    Pipette,
    Rueckgaengig,
    Wiederherstellen,
    Vollbild,
    Verkleinern,
    Link,
    Qr,
    Funk,
    Sd,
    Chip,
    Palette,
    Welt,
    Bild,
    Ordner,
    Datei,
    Note,
    /// Rücktaste, Eingabetaste, Umschalttaste
    Loeschen,
    Eingabe,
    Umschalt,
    /// für den Symbolsatz „Neu“
    Rechner,
    Wuerfel,
    Zeitung,
    Konsole,
    Karten,
    Schlange,
    Mine,
    Figur,
    Pudding,
    Lineal,
    Schluessel,
    Wolke,
    Puls,
    Gitter,
    Zahlen,
    Viererreihe,
    Spiel,
    Kontrast,
    Aufloesen,
    /// [`Zeichen::WlanAus`] im Stil „KolibriOS“ (setzt [`zeichen`] selbst ein)
    WlanAusAlt,
}

/// Zahl der Zeichen in der Datei.
pub const ZEICHEN_ANZAHL: usize = Zeichen::WlanAusAlt as usize + 1;

static SAETZE: [OnceLock<Option<Schriften>>; 3] = [const { OnceLock::new() }; 3];

/// Zeichen in den Punkten des Displays, je Massstab ein eigener Satz (am
/// Board steht nur der eigene im Abbild).
fn zeichen_daten(m: Mass) -> Option<&'static Schriften> {
    static DATEN: [&[u8]; 3] = [
        nur_fuer(Mass::EINS, include_bytes!("../daten/zeichen.z")),
        nur_fuer(Mass::FUENF_VIERTEL, include_bytes!("../daten/zeichen_5.z")),
        nur_fuer(Mass::ZWEI, include_bytes!("../daten/zeichen_8.z")),
    ];
    let i = match m {
        Mass::EINS => 0,
        Mass::FUENF_VIERTEL => 1,
        Mass::ZWEI => 2,
        _ => return None,
    };
    SAETZE[i].get_or_init(|| crate::prozess::kern_abschnitt(|| lesen(crate::dicht::eingebaut(DATEN[i])?))).as_ref()
}

/// Einfarbiges Zeichen in der Kantenlänge `g` (16, 20, 24 oder 30; sonst die
/// nächstkleinere, mittig) mit der linken oberen Ecke (x, y).
pub fn zeichen(z: &mut Zeichner<'_>, was: Zeichen, g: i32, x: i32, y: i32, farbe: u32) {
    let was = if was == Zeichen::WlanAus && crate::thema::oldschool() { Zeichen::WlanAusAlt } else { was };
    let (kennung, echt) = match g {
        ..20 => (30, 16),
        20..24 => (31, 20),
        24..30 => (32, 24),
        _ => (33, 30),
    };
    if let Some(d) = zeichen_daten(z.p.mass)
        && let Some(k) = d.schrift(kennung)
        && let Some(q) = d.glyphe(k, 0xE000 + was as u32)
    {
        // (Lage und Deckung stehen in Gerätepunkten)
        let rand = (g - echt) / 2;
        z.geraet(|z, l| z.deckung(l.x(x + rand) + q.dx, l.y(y + rand) + q.dy, q.b, q.h, q.px, zu565(farbe)));
    }
}

fn u16_(d: &[u8], o: usize) -> usize {
    usize::from(u16::from_le_bytes([d[o], d[o + 1]]))
}
fn u32_(d: &[u8], o: usize) -> usize {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize
}

fn lesen(d: Vec<u8>) -> Option<Schriften> {
    if d.len() < 8 || &d[..4] != b"GLAT" {
        return None;
    }
    let mut kopf = Vec::new();
    for i in 0..u16_(&d, 4) {
        let k = d.get(8 + 16 * i..24 + 16 * i)?;
        let (n, tabelle) = (u16_(k, 4), u32_(k, 8));
        // alles vorab prüfen, danach ohne Grenzen im Zweifel
        d.get(tabelle..tabelle.checked_add(12 * n)?)?;
        let mut ascii = [u16::MAX; 96];
        for j in 0..n {
            let e = tabelle + 12 * j;
            let groesse = usize::from(d[e + 5]).div_ceil(2) * usize::from(d[e + 6]);
            d.get(u32_(&d, e + 8)..u32_(&d, e + 8).checked_add(groesse)?)?;
            if (0x20..0x80).contains(&u16_(&d, e)) {
                ascii[u16_(&d, e) - 0x20] = j as u16;
            }
        }
        kopf.push(Kopf { kennung: k[0], hoehe: k[1], grund: k[2], n, tabelle, ascii });
    }
    Some(Schriften { d, kopf })
}

impl Schriften {
    fn schrift(&self, kennung: u8) -> Option<&Kopf> {
        self.kopf.iter().find(|k| k.kennung == kennung)
    }
    fn glyphe(&self, k: &Kopf, c: u32) -> Option<Glyphe<'_>> {
        let j = if (0x20..0x80).contains(&c) {
            Some(usize::from(k.ascii[c as usize - 0x20])).filter(|&j| j < k.n)?
        } else {
            let (mut a, mut b) = (0, k.n);
            while a < b {
                let m = (a + b) / 2;
                match (u16_(&self.d, k.tabelle + 12 * m) as u32).cmp(&c) {
                    std::cmp::Ordering::Equal => {
                        a = m;
                        break;
                    }
                    std::cmp::Ordering::Less => a = m + 1,
                    std::cmp::Ordering::Greater => b = m,
                }
            }
            (a < k.n && u16_(&self.d, k.tabelle + 12 * a) as u32 == c).then_some(a)?
        };
        let e = &self.d[k.tabelle + 12 * j..k.tabelle + 12 * j + 12];
        let (b, h, o) = (i32::from(e[5]), i32::from(e[6]), u32_(e, 8));
        let n = (b as usize).div_ceil(2) * h as usize;
        Some(Glyphe { vorschub: i32::from(e[2]), dx: i32::from(e[3] as i8), dy: i32::from(e[4] as i8), b, h, px: &self.d[o..o + n] })
    }
}

/// Eigener Satz Zeichen eines Programms im Format der Schriftdatei (z. B.
/// die Glas-Symbole des Desktops).
pub struct Satz(Schriften);

impl Satz {
    /// Eingebaute Datei (gepackt) lesen.
    pub fn lesen(d: &[u8]) -> Option<Satz> {
        lesen(crate::dicht::eingebaut(d)?).map(Satz)
    }
    pub fn glyphe(&self, kennung: u8, c: u32) -> Option<Glyphe<'_>> {
        self.0.glyphe(self.0.schrift(kennung)?, c)
    }
}

/// Zeichen `c` der Schrift `kennung`; None = nicht darin.
pub fn glyphe(kennung: u8, c: u32) -> Option<Glyphe<'static>> {
    let s = daten()?;
    s.glyphe(s.schrift(kennung)?, c)
}

/// Grundlinie der Schrift `kennung` ab der Zeilenoberkante.
pub fn grund_von(kennung: u8) -> i32 {
    daten().and_then(|d| d.schrift(kennung)).map_or(12, |k| i32::from(k.grund))
}

/// Umrisse eines Stils, wenn das Display einen eigenen Massstab hat (H4).
fn umrisse(s: Stil) -> Option<&'static umriss::Stil> {
    if umriss::an() { umriss::daten()?.stil(s as u8) } else { None }
}

/// Zeilenhöhe eines Stils.
pub fn zeile(s: Stil) -> i32 {
    if let Some(k) = pixel(s) {
        return 16 * k;
    }
    if let Some(u) = umrisse(s) {
        return u.zeile;
    }
    daten().and_then(|d| d.schrift(s as u8)).map_or(16, |k| i32::from(k.hoehe))
}

/// Grundlinie ab der Zeilenoberkante.
pub fn grundlinie(s: Stil) -> i32 {
    if let Some(k) = pixel(s) {
        return 12 * k;
    }
    if let Some(u) = umrisse(s) {
        return u.grund;
    }
    daten().and_then(|d| d.schrift(s as u8)).map_or(12, |k| i32::from(k.grund))
}

/// Höhe der Grossbuchstaben (zum senkrechten Ausrichten).
pub fn versal(s: Stil) -> i32 {
    if let Some(k) = pixel(s) {
        return 9 * k;
    }
    if let Some(u) = umrisse(s) {
        return u.versal;
    }
    daten().and_then(|d| d.glyphe(d.schrift(s as u8)?, u32::from(b'0'))).map_or(10, |g| g.h)
}

/// Grundbuchstaben zu U+0100–U+017F.
const LATEIN_BASIS: &[u8; 128] = b"AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIiIiJjKkkLlLlLlLlLlNnNnNnnNnOoOoOoOoRrRrRrSsSsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZzs";

/// Ersatz für Zeichen, die der Schrift fehlen.
fn ersatz(s: &'static Schriften, k: &'static Kopf, c: char) -> Option<Glyphe<'static>> {
    // Griechisch und Kyrillisch hat nur die Schrift mit fester Breite
    let fest = || {
        let f = s.schrift(1).filter(|_| (0x370..0x530).contains(&(c as u32)))?;
        s.glyphe(f, c as u32).map(|g| Glyphe { dy: g.dy + i32::from(k.grund) - i32::from(f.grund), ..g })
    };
    s.glyphe(k, c as u32).or_else(fest).or_else(|| s.glyphe(k, ersatzzeichen(c) as u32))
}

/// Was dasteht, wenn eine Schrift `c` nicht kennt.
pub(crate) fn ersatzzeichen(c: char) -> char {
    match c {
        '\u{2009}' | '\u{202F}' | '\t' => ' ',
        '\u{2010}' | '\u{2011}' => '-',
        '−' => '-',
        // die grossen Schnitte kennen nur westeuropäische Buchstaben:
        // sonst ohne Akzent (č → c)
        '\u{100}'..='\u{17F}' => LATEIN_BASIS[c as usize - 0x100] as char,
        _ => '?',
    }
}

/// Stil „KolibriOS“: Vergrösserung der Pixelschrift 8 × 16 statt der glatten;
/// None in den anderen Stilen.
fn pixel(stil: Stil) -> Option<i32> {
    crate::thema::oldschool().then_some(match stil {
        Stil::Riesig | Stil::Mittel => 2,
        Stil::Uhr => 3,
        Stil::UhrGross => 5,
        Stil::Sperre => 7,
        _ => 1,
    })
}

/// Zeichen der Pixelschrift: „…“ kennt sie nicht, dafür zwei Punkte.
fn pixelzeichen(text: &str) -> impl Iterator<Item = u32> + '_ {
    text.chars().flat_map(|c| {
        let (a, b) = match c {
            '…' => ('.', Some('.')),
            '\u{202F}' | '\u{00A0}' => (' ', None),
            '„' | '“' | '”' => ('"', None),
            '‚' | '‘' | '’' => ('\'', None),
            '–' | '—' | '−' => ('-', None),
            c => (c, None),
        };
        [Some(a), b].into_iter().flatten().map(|c| c as u32)
    })
}

/// Hat der Schnitt `stil` ein eigenes Zeichen für `c`?
pub fn kennt(stil: Stil, c: char) -> bool {
    if let Some(s) = umrisse(stil) {
        return umriss::daten().is_some_and(|u| u.kennt(s, c));
    }
    daten().and_then(|d| d.schrift(stil as u8).and_then(|k| d.glyphe(k, c as u32))).is_some()
}

/// Breite eines Textes in Bildpunkten.
pub fn breite(stil: Stil, text: &str) -> i32 {
    if let Some(k) = pixel(stil) {
        return 8 * k * pixelzeichen(text).count() as i32;
    }
    if let Some((s, u)) = umrisse(stil).zip(umriss::daten()) {
        return (u.breite64(s, text.chars()) + 63) >> 6;
    }
    let Some((d, k)) = daten().and_then(|d| Some((d, d.schrift(stil as u8)?))) else { return 8 * text.chars().count() as i32 };
    text.chars().filter_map(|c| ersatz(d, k, c)).map(|g| g.vorschub).sum()
}

/// Vorschub eines Zeichens in 1/64 Punkten. Wer Breiten zusammenzählt
/// (Schreibmarke, Umbruch, Kürzen), rechnet damit: [`breite`] je Zeichen
/// rundet jedes auf, im feinen Massstab stand die Schreibmarke dadurch nach
/// 50 Zeichen 28 Punkte zu weit rechts.
pub fn vorschub64(stil: Stil, c: char) -> i32 {
    if pixel(stil).is_none()
        && let Some((s, u)) = umrisse(stil).zip(umriss::daten())
    {
        return u.breite64(s, core::iter::once(c));
    }
    64 * breite(stil, c.encode_utf8(&mut [0; 4]))
}

/// Text in den Zeichner (Oberkante der Zeile bei `y`); liefert die Breite.
pub fn zeichnen(z: &mut Zeichner<'_>, stil: Stil, x: i32, y: i32, text: &str, farbe: u32) -> i32 {
    let farbe = zu565(farbe);
    if let Some(k) = pixel(stil) {
        // zeichenweise: hier darf nichts belegt werden (siehe `sys::malen`)
        let mut px = x;
        for c in pixelzeichen(text) {
            crate::schrift::punkte_zeichnen(z, &[c], crate::schrift::Kodierung::Utf8, k, px, y, farbe);
            px += 8 * k;
        }
        return px - x;
    }
    if let Some(s) = umrisse(stil) {
        let r = z.geraet(|g, l| umriss::zeichnen(g, l.mass, stil as u8, l.x(x), l.y(y + s.grund), text.chars(), farbe));
        if let Some(b) = r {
            return (b + 63) >> 6;
        }
    }
    let Some((d, k)) = daten().and_then(|d| Some((d, d.schrift(stil as u8)?))) else {
        let zeichen: Vec<u32> = text.chars().map(|c| c as u32).collect();
        return crate::schrift::punkte_zeichnen(z, &zeichen, crate::schrift::Kodierung::Utf8, 1, x, y, farbe);
    };
    let mut px = x;
    for g in text.chars().filter_map(|c| ersatz(d, k, c)) {
        z.deckung(px + g.dx, y + g.dy, g.b, g.h, g.px, farbe);
        px += g.vorschub;
    }
    px - x
}

/// Text als Maske (Deckung 0–15 je Punkt): (Breite, Höhe, Punkte), Oberkante
/// = Oberkante der Zeile, in Gerätepunkten. Für Glasziffern; None in der
/// Pixelschrift.
pub fn maske(stil: Stil, text: &str) -> Option<(i32, i32, Vec<u8>)> {
    if pixel(stil).is_some() {
        return None;
    }
    if let Some(s) = umrisse(stil) {
        let m = crate::mass::display();
        let (b, h) = (m.kante(breite(stil, text) + 4), m.kante(s.zeile));
        let mut form = vec![0u8; (b * h) as usize];
        umriss::maske(stil as u8, m, m.kante(2), m.kante(s.grund), text.chars(), (b, h), &mut form)?;
        return Some((b, h, form));
    }
    let (d, k) = daten().and_then(|d| Some((d, d.schrift(stil as u8)?)))?;
    let (b, h) = (breite(stil, text) + 4, zeile(stil));
    let mut form = vec![0u8; (b * h) as usize];
    let mut x = 2;
    for g in text.chars().filter_map(|c| ersatz(d, k, c)) {
        let je_zeile = (g.b as usize).div_ceil(2);
        for j in 0..g.h {
            for i in 0..g.b {
                let a = g.px[j as usize * je_zeile + i as usize / 2] >> (4 * (i & 1)) & 15;
                let (u, v) = (x + g.dx + i, g.dy + j);
                if a > 0 && u >= 0 && u < b && v >= 0 && v < h {
                    let p = &mut form[(v * b + u) as usize];
                    *p = (*p).max(a);
                }
            }
        }
        x += g.vorschub;
    }
    Some((b, h, form))
}

/// Wie [`zeichnen`], auf `max` Bildpunkte gekürzt mit „…“ (ohne etwas zu
/// belegen, für [`crate::sys::malen`]); liefert die Breite.
#[allow(clippy::too_many_arguments)]
pub fn zeichnen_gekuerzt(z: &mut Zeichner<'_>, stil: Stil, x: i32, y: i32, text: &str, farbe: u32, max: i32) -> i32 {
    if breite(stil, text) <= max {
        return zeichnen(z, stil, x, y, text, farbe);
    }
    let punkte = breite(stil, "…");
    let ende = passt_bis(stil, text, max - punkte);
    let kurz = text[..ende].trim_end();
    let b = zeichnen(z, stil, x, y, kurz, farbe);
    if max < punkte {
        return b;
    }
    b + zeichnen(z, stil, x + b, y, "…", farbe)
}

/// So viele Byte vom Anfang des Textes passen in `max` Punkte.
fn passt_bis(stil: Stil, text: &str, max: i32) -> usize {
    let mut rest = max * 64;
    for (i, c) in text.char_indices() {
        rest -= vorschub64(stil, c);
        if rest < 0 {
            return i;
        }
    }
    text.len()
}

/// Dateinamen auf `max` Bildpunkte kürzen, mit „…“ in der Mitte: Nummer und
/// Endung am Schluss sagen oft mehr als der gemeinsame Anfang.
pub fn kuerzen_mitte(stil: Stil, text: &str, max: i32) -> String {
    if breite(stil, text) <= max {
        return text.to_string();
    }
    let platz = max - breite(stil, "…");
    // zwei Fünftel für das Ende
    let (mut rest, mut hinten) = (platz * 64 * 2 / 5, text.len());
    for (i, c) in text.char_indices().rev() {
        rest -= vorschub64(stil, c);
        if rest < 0 {
            break;
        }
        hinten = i;
    }
    let vorn = passt_bis(stil, &text[..hinten], platz - breite(stil, &text[hinten..]));
    format!("{}…{}", text[..vorn].trim_end(), text[hinten..].trim_start())
}

/// Text auf `max` Bildpunkte kürzen, mit „…“ am Ende.
pub fn kuerzen(stil: Stil, text: &str, max: i32) -> String {
    if breite(stil, text) <= max {
        return text.to_string();
    }
    let ende = passt_bis(stil, text, max - breite(stil, "…"));
    format!("{}…", text[..ende].trim_end())
}

/// An Wortgrenzen umbrechen (zu lange Wörter mitten im Wort).
pub fn umbrechen(stil: Stil, text: &str, max: i32) -> Vec<String> {
    let mut zeilen = Vec::new();
    for absatz in text.split('\n') {
        let mut z = String::new();
        for wort in absatz.split(' ') {
            let probe = if z.is_empty() { wort.to_string() } else { format!("{z} {wort}") };
            if breite(stil, &probe) <= max {
                z = probe;
                continue;
            }
            if !z.is_empty() {
                zeilen.push(core::mem::take(&mut z));
            }
            for c in wort.chars() {
                z.push(c);
                if breite(stil, &z) > max && z.chars().count() > 1 {
                    z.pop();
                    // (ein Dateiname trennt vor der Endung oder hinter „_“)
                    let teil = z.rfind(['_', '-', '/', '.']).filter(|&i| i > z.len() / 2).map_or(z.len(), |i| i + usize::from(!z[i..].starts_with('.')));
                    let mut rest = z.split_off(teil);
                    rest.push(c);
                    zeilen.push(core::mem::replace(&mut z, rest));
                }
            }
        }
        zeilen.push(z);
    }
    zeilen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tests_daten() -> Vec<u8> {
        crate::dicht::eingebaut(include_bytes!("../daten/schrift/glatt.z")).unwrap()
    }

    fn laden() -> Schriften {
        lesen(tests_daten()).expect("Schriftdatei")
    }

    #[test]
    fn messen_kuerzen_umbrechen() {
        assert_eq!(breite(Stil::Text, ""), 0);
        let b = breite(Stil::Text, "Einstellungen");
        assert!((70..110).contains(&b), "{b}");
        assert!(breite(Stil::TextFett, "Einstellungen") >= b);
        assert_eq!(kuerzen(Stil::Text, "Einstellungen", b), "Einstellungen");
        let k = kuerzen(Stil::Text, "Einstellungen", b - 1);
        assert!(k.ends_with('…') && breite(Stil::Text, &k) < b, "{k}");
        // Dateinamen: das Ende bleibt
        let name = "Zeichnung_2026-12-23_00-38-46.png";
        assert_eq!(kuerzen_mitte(Stil::Text, name, 400), name);
        for max in (40..230).step_by(7) {
            let k = kuerzen_mitte(Stil::Text, name, max);
            assert!(breite(Stil::Text, &k) <= max && k.contains('…') && k.starts_with('Z'), "{max}: {k}");
            assert!(max < 90 || k.ends_with(".png"), "{max}: {k}");
        }
        assert!(kuerzen_mitte(Stil::Text, "ÄÖÜäöüßéèÄÖÜäöüßéè", 60).contains('…'));
        let z = umbrechen(Stil::Klein, "Bildschirm um 180 Grad drehen\nzweiter Absatz", 90);
        assert!(z.len() >= 3 && z.iter().all(|z| breite(Stil::Klein, z) <= 90), "{z:?}");
        assert_eq!(z.join(" "), "Bildschirm um 180 Grad drehen zweiter Absatz");
        let z = umbrechen(Stil::Klein, "Donaudampfschifffahrtsgesellschaft", 60);
        assert!(z.len() > 1 && z.concat() == "Donaudampfschifffahrtsgesellschaft");
        // Dateinamen: nicht mitten in der Endung oder in einer Zahl
        for (name, soll) in [
            ("IMG_20261222_143501.jpg", ["IMG_20261222_143501", ".jpg"]),
            ("Screenshot_20261222-143501.png", ["Screenshot_20261222-", "143501.png"]),
        ] {
            let max = breite(Stil::Klein, &format!("{}15", soll[0]));
            assert_eq!(umbrechen(Stil::Klein, name, max), soll);
        }
    }

    #[test]
    fn datei_und_masse() {
        let s = laden();
        for (k, h) in [(1, 16), (2, 32)] {
            let f = s.schrift(k).unwrap();
            assert_eq!(i32::from(f.hoehe), h);
            // im Raster: Vorschub genau die halbe Höhe, nichts ausserhalb
            for c in "AZagqÄ|_@W0189~".chars() {
                let g = s.glyphe(f, c as u32).unwrap_or_else(|| panic!("{c} fehlt in Schrift {k}"));
                assert_eq!(g.vorschub, h / 2);
                assert!(g.dx >= 0 && g.dy >= 0 && g.dx + g.b <= h / 2 && g.dy + g.h <= h, "{c} in Schrift {k}");
            }
        }
        for k in 10..=15 {
            let f = s.schrift(k).unwrap();
            let text = if k < 15 { "Grösse über ÄÖÜß € – „Zürich“ °C 0123456789 é č ł" } else { "Grösse über ÄÖÜß € – „Zürich“ °C 0123456789 é" };
            for c in text.chars() {
                assert!(s.glyphe(f, c as u32).is_some(), "{c} fehlt in Schrift {k}");
            }
            if k == 15 {
                assert_eq!(breite(Stil::Gross, "č ł"), breite(Stil::Gross, "c l"), "ohne Akzent statt „?“");
            }
            assert!(s.glyphe(f, 0x4E00).is_none());
        }
        assert!(s.glyphe(s.schrift(17).unwrap(), u32::from(b'A')).is_none(), "nur Ziffern");
    }

    /// Der Stil gilt für alle Fäden: In einem Prozess mit den übrigen Tests
    /// messen die Schriften, Farben und Glas mittendrin im alten. Deshalb
    /// läuft dieser hier in einem eigenen.
    #[test]
    fn pixelschrift_im_alten_stil() {
        if std::env::var_os("KERN_TEST_ALLEIN").is_none() {
            let selbst = std::env::current_exe().unwrap();
            let aus = std::process::Command::new(selbst).args(["glatt::tests::pixelschrift_im_alten_stil", "--exact"]).env("KERN_TEST_ALLEIN", "1").output().unwrap();
            let text = String::from_utf8_lossy(&aus.stdout);
            assert!(aus.status.success() && text.contains("1 passed"), "{text}{}", String::from_utf8_lossy(&aus.stderr));
            return;
        }
        crate::thema::STIL.store(crate::thema::OLDSCHOOL, std::sync::atomic::Ordering::Relaxed);
        let mut p = crate::grafik::Puffer::neu(100, 20, 0xFFFFFF);
        let b = zeichnen(&mut Zeichner::neu(&mut p), Stil::Text, 2, 2, "Grüße…", 0);
        let (breit, hoch) = (breite(Stil::Text, "Grüße…"), zeile(Stil::Uhr));
        assert_eq!((b, breit, hoch), (56, 56, 48));
        assert!(p.px.iter().filter(|&&p| p == 0).count() > 60);
    }

    #[test]
    fn alle_zeichen_da() {
        let s = lesen(crate::dicht::eingebaut(include_bytes!("../daten/zeichen.z")).unwrap()).unwrap();
        for (k, g) in [(30, 16), (31, 20), (32, 24)] {
            let f = s.schrift(k).unwrap();
            assert_eq!(f.n, ZEICHEN_ANZAHL);
            for i in 0..ZEICHEN_ANZAHL as u32 {
                let q = s.glyphe(f, 0xE000 + i).unwrap();
                assert!(q.b > 0 && q.h > 0 && q.dx >= 0 && q.dy >= 0 && q.dx + q.b <= g && q.dy + q.h <= g, "Zeichen {i} in {g} px");
            }
        }
    }

    /// Beschädigte Dateien lehnt es ab, statt später daneben zu lesen.
    #[test]
    fn kaputte_datei() {
        let d = tests_daten();
        for n in [0, 3, 8, 30, 300, d.len() - 1] {
            assert!(lesen(d[..n].to_vec()).is_none(), "{n} Byte");
        }
        let mut k = d.clone();
        k[8 + 11] = 0xFF;
        assert!(lesen(k).is_none());
    }
}
