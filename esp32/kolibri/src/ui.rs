//! Z81: Bausteine der Oberfläche („Liquid Glass“) für die Programme: Text in
//! Inter, Glasflächen, Knöpfe, Schalter, Regler, Reiter, Seitenleiste, Listen
//! mit Bildlauf.
//!
//! Koordinaten wie bei den Systemfunktionen (relativ zum Arbeitsbereich).
//! Alles zeichnet mit den Farben des eingestellten Designs
//! ([`kern::thema::farben`]); der Grund eines Programms ist das Glas seines
//! Fensters ([`seite`]). Was man antippen kann, ist ein gewöhnlicher Knopf des
//! Kerns ohne eigenes Aussehen – er leuchtet beim Drücken von selbst auf.
//!
//! Im Stil „KolibriOS“ sehen die Bausteine aus wie in den Programmen vor Z81:
//! graue und blaue Knöpfe mit Kante, Reiter und Schalter als Knöpfe,
//! Pixelschrift (`alt_…`).

use kern::glas::{Kulisse, Material};
use kern::glatt::{self, Stil};
use kern::grafik::{Ecken, Zeichner, zu565};
use kern::sys;
use kern::thema::{self, Farben, Grundart, Schleier, akzent, akzent_text};
use crate::dekoder::Rgba;

pub use kern::glatt::Stil as Schrift;
pub use kern::glatt::Zeichen;

/// Lage: x, y, Breite, Höhe.
pub type Lage = (i32, i32, i32, i32);

/// Kleinstes Ziel für den Finger.
pub const FINGER: i32 = 44;

pub fn farben() -> &'static Farben {
    thema::farben()
}

/// Aussehen eines Knopfs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// Sanft hinterlegt: das Gewöhnliche
    Normal,
    /// Akzentfarbe: das, was man hier meistens will
    Haupt,
    /// Rot: löschen, beenden
    Gefahr,
    /// Helle, erhabene Taste
    Hell,
    /// Ohne Fläche
    Flach,
    /// In der Akzentfarbe getönt: gewählt
    Gewaehlt,
    /// Nicht bedienbar
    Aus,
}

// --------------------------------------------------------------- Stil KolibriOS

/// Knopf der alten Programme in einer ihrer Farben.
pub fn alt_knopf(z: &mut Zeichner<'_>, (x, y, w, h): Lage, farbe: u32) {
    kern::fenster::knopf_zeichnen(z, x, y, w, h, thema::alt(farbe));
}

/// Rechteck in einer Farbe der alten Programme.
pub fn alt_rechteck(z: &mut Zeichner<'_>, (x, y, w, h): Lage, farbe: u32) {
    z.fuellen565(x, y, w, h, zu565(thema::alt(farbe)));
}

/// Knopffläche nach `art`; liefert die Schriftfarbe.
fn alt_flaeche(z: &mut Zeichner<'_>, l: Lage, art: Art) -> u32 {
    let (farbe, schrift) = match art {
        Art::Normal => (0xD8D8D8, 0),
        Art::Haupt | Art::Gewaehlt => (akzent(), 0xFFFFFF),
        Art::Gefahr => (0xB03030, 0xFFFFFF),
        Art::Hell => (0xFFFFFF, 0x202020),
        Art::Flach => return farben().text,
        Art::Aus => (0xE8E8E8, 0x909090),
    };
    alt_knopf(z, l, farbe);
    if schrift == 0xFFFFFF { schrift } else { thema::alt(schrift) }
}

/// „Name: an“ als breiter Knopf, blau wenn an.
fn alt_schalter(z: &mut Zeichner<'_>, l: Lage, t: &str, an: bool) {
    let farbe = alt_flaeche(z, l, if an { Art::Haupt } else { Art::Normal });
    let wert = if an { kern::sprache::t(": on", ": an") } else { kern::sprache::t(": off", ": aus") };
    let b = |s: &str| glatt::breite(Stil::Text, s);
    let platz = l.2 - 12 - b(wert);
    let tb = b(t).min(platz);
    let x = l.0 + (l.2 - tb - b(wert)) / 2;
    z_text(z, x, l.1 + l.3 / 2, platz, Stil::Text, t, farbe);
    z_text(z, x + tb, l.1 + l.3 / 2, 60, Stil::Text, wert, farbe);
}

// ---------------------------------------------------------------- Zeichnen
// Alle Funktionen `z_…` zeichnen in einen Zeichner (in `sys::malen` oder in
// einen eigenen Puffer); die übrigen rufen sie im eigenen Fenster auf.

/// Text links bei `x`, Zeile senkrecht mittig um `cy`; höchstens `max` breit.
pub fn z_text(z: &mut Zeichner<'_>, x: i32, cy: i32, max: i32, stil: Stil, text: &str, farbe: u32) -> i32 {
    // Mitte der Grossbuchstaben: sie reichen von der Grundlinie rund 0,69 em
    // hoch, die Grundlinie liegt bei `grundlinie`
    let y = cy - glatt::grundlinie(stil) + glatt::versal(stil) / 2;
    let b = glatt::breite(stil, text);
    if b <= max {
        glatt::zeichnen(z, stil, x, y, text, farbe)
    } else {
        glatt::zeichnen_gekuerzt(z, stil, x, y, text, farbe, max)
    }
}

/// Text rechtsbündig bis `x`.
pub fn z_rechts(z: &mut Zeichner<'_>, x: i32, cy: i32, max: i32, stil: Stil, text: &str, farbe: u32) {
    let b = glatt::breite(stil, text).min(max);
    z_text(z, x - b, cy, max, stil, text, farbe);
}

/// Text mittig in `x..x + b`.
pub fn z_mitte(z: &mut Zeichner<'_>, x: i32, cy: i32, b: i32, stil: Stil, text: &str, farbe: u32) {
    let t = glatt::breite(stil, text).min(b);
    z_text(z, x + (b - t) / 2, cy, b, stil, text, farbe);
}

/// Einfarbiges Zeichen mittig um (`cx`, `cy`).
pub fn z_zeichen(z: &mut Zeichner<'_>, cx: i32, cy: i32, g: i32, was: Zeichen, farbe: u32) {
    glatt::zeichen(z, was, g, cx - g / 2, cy - g / 2, farbe);
}

/// Buntes Symbol an (x, y).
pub fn z_symbol(z: &mut Zeichner<'_>, b: &Rgba, x: i32, y: i32) {
    z.bild_alpha(&b.px, b.w as i32, b.h as i32, x, y);
}

/// Farbe mit Deckung als runde Fläche (im Stil „KolibriOS“ eckig).
pub fn z_schleier(z: &mut Zeichner<'_>, (x, y, w, h): Lage, r: i32, (c, a): Schleier) {
    let r = if thema::oldschool() { 0 } else { r };
    let c = zu565(c);
    z.rund_mit(x, y, w, h, Ecken::rund(r.min(w / 2).min(h / 2)), ((a + 4) / 8).clamp(1, 32) as u32, &|_| c);
}

/// Waagrechte Haarlinie.
pub fn z_linie(z: &mut Zeichner<'_>, f: &Farben, x: i32, y: i32, w: i32) {
    z.schleier(x, y, w, 1, f.linie.0, (f.linie.1 / 8) as u32);
}

/// Senkrechte Haarlinie.
pub fn z_senkrecht(z: &mut Zeichner<'_>, f: &Farben, x: i32, y: i32, h: i32) {
    z.schleier(x, y, 1, h, f.linie.0, (f.linie.1 / 8 + 1) as u32);
}

/// Glasfläche mit Schatten über der Kulisse `k` (`schirm` = Bildschirmpunkt
/// des Zeichner-Ursprungs). Ohne Kulisse oder bei der Klarheit „Deckend“ eine
/// feste Fläche.
pub fn z_glas(z: &mut Zeichner<'_>, (x, y, w, h): Lage, r: i32, m: &Material, k: Option<&Kulisse>, schirm: (i32, i32), schatten: bool) {
    let f = farben();
    if thema::oldschool() {
        // graue Fläche mit heller und dunkler Kante wie die Fenster damals
        z.fuellen565(x, y, w, h, zu565(f.grund));
        let (oben, unten) = if f.dunkel { (0x4A505A, 0x101214) } else { (0xFFFFFF, 0x8A929C) };
        z.fuellen565(x, y, w, 1, zu565(oben));
        z.fuellen565(x, y, 1, h, zu565(oben));
        z.fuellen565(x, y + h - 1, w, 1, zu565(unten));
        z.fuellen565(x + w - 1, y, 1, h, zu565(unten));
        return;
    }
    let e = Ecken::rund(r);
    if schatten {
        z.schatten(x, y, w, h, r, 9, 3, f.schatten);
    }
    match (k, thema::klarheit(m)) {
        (Some(k), Some(m)) => kern::glas::flaeche(z, (x, y, w, h), e, &m, k, schirm),
        _ => z.rund_rand(x, y, w, h, e, if f.dunkel { f.flaeche } else { f.grund }, thema::misch(f.grund, f.text, 40)),
    }
}

/// Erhabene helle Fläche auf Glas (Tasten, runde Knöpfe, gewählter Reiter).
pub fn z_perle(z: &mut Zeichner<'_>, (x, y, w, h): Lage, r: i32, farbe: Schleier) {
    let f = farben();
    if thema::oldschool() {
        kern::fenster::knopf_zeichnen(z, x, y, w, h, farbe.0);
        return;
    }
    z.schatten(x, y, w, h, r, 3, 1, if f.dunkel { 5 } else { 2 });
    if !glasig() && !f.dunkel {
        // auf hellem, festem Grund ginge Weiss unter: feine Kante
        z.rund_rand(x, y, w, h, Ecken::rund(r.min(w / 2).min(h / 2)), f.flaeche, thema::misch(f.grund, f.text, 34));
        return;
    }
    z_schleier(z, (x, y, w, h), r, farbe);
}

/// Gewählte Zeile einer Liste oder Seitenleiste. Auf hellem Glas eine weisse
/// Pille wie bei den Reitern: ein dunkler Schleier sah über warmen Stellen
/// des Hintergrunds schmutzig aus.
pub fn z_auswahl(z: &mut Zeichner<'_>, l: Lage) {
    let f = farben();
    if glasig() && !f.dunkel {
        z_perle(z, l, 11, (0xFFFFFF, 168));
    } else {
        z_schleier(z, l, 11, if f.dunkel || thema::oldschool() { (f.text, if f.dunkel { 36 } else { 26 }) } else { (f.fuellung.0, 46) });
    }
}

/// Fenster aus Glas? (sonst fester Grund: Stil „Schlicht“, Klarheit „Deckend“)
fn glasig() -> bool {
    thema::klarheit(&farben().fenster).is_some()
}

/// Karte: Gruppe zusammengehöriger Dinge, etwas heller als der Grund.
pub fn z_karte(z: &mut Zeichner<'_>, f: &Farben, l: Lage) {
    if !glasig() && !f.dunkel && !thema::oldschool() {
        z.rund_rand(l.0, l.1, l.2, l.3, Ecken::rund(16.min(l.3 / 2)), f.flaeche, thema::misch(f.grund, f.text, 22));
        return;
    }
    z_schleier(z, l, 16, if f.dunkel { (0xFFFFFF, 18) } else { (0xFFFFFF, 120) });
}

/// Knopffläche ohne Beschriftung; liefert die Farbe für die Schrift darauf.
pub fn z_flaeche(z: &mut Zeichner<'_>, f: &Farben, l: Lage, art: Art) -> u32 {
    if thema::oldschool() {
        return alt_flaeche(z, l, art);
    }
    let r = (l.3 * 3 / 10).clamp(4, 16);
    match art {
        Art::Normal => {
            z_schleier(z, l, r, f.fuellung);
            f.text
        }
        Art::Haupt | Art::Gefahr => {
            z_schleier(z, l, r, (if art == Art::Haupt { akzent() } else { f.rot }, 256));
            0xFFFFFF
        }
        Art::Hell => {
            z_perle(z, l, r, f.perle);
            f.text
        }
        Art::Gewaehlt => {
            z_schleier(z, l, r, (akzent(), if f.dunkel { 88 } else { 40 }));
            akzent_text()
        }
        Art::Flach => f.text,
        Art::Aus => {
            z_schleier(z, l, r, (f.fuellung.0, f.fuellung.1 / 2));
            f.text3
        }
    }
}

/// Knopf mit Zeichen und/oder Text, mittig.
pub fn z_knopf(z: &mut Zeichner<'_>, f: &Farben, l: Lage, art: Art, was: Option<Zeichen>, text: &str) {
    let farbe = z_flaeche(z, f, l, art);
    // die alten Knöpfe trugen nur Text
    let was = was.filter(|_| text.is_empty() || !thema::oldschool());
    let (x, y, w, h) = l;
    let stil = if glatt::breite(Stil::TextFett, text) + if was.is_some() { 38 } else { 14 } <= w { Stil::TextFett } else { Stil::KleinFett };
    let zb = if was.is_some() { 20 } else { 0 };
    let luecke = if was.is_some() && !text.is_empty() { 6 } else { 0 };
    let platz = (w - 10 - zb - luecke).max(0);
    let tb = glatt::breite(stil, text).min(platz);
    let x0 = x + (w - tb - zb - luecke) / 2;
    let cy = y + h / 2;
    if let Some(s) = was {
        z_zeichen(z, x0 + 10, cy, 20, s, farbe);
    }
    if !text.is_empty() {
        z_text(z, x0 + zb + luecke, cy, platz, stil, text, farbe);
    }
}

/// Runder, erhabener Knopf mit Zeichen (Zurück, Neu, Schliessen).
pub fn z_rund(z: &mut Zeichner<'_>, f: &Farben, cx: i32, cy: i32, r: i32, was: Zeichen) {
    if thema::oldschool() {
        let l = (cx - r, cy - r, 2 * r, 2 * r);
        match was {
            Zeichen::Zurueck => z_knopf(z, f, l, Art::Normal, None, "<"),
            Zeichen::Vor => z_knopf(z, f, l, Art::Normal, None, ">"),
            _ => z_knopf(z, f, l, Art::Normal, Some(was), ""),
        }
        return;
    }
    z_perle(z, (cx - r, cy - r, 2 * r, 2 * r), r, f.perle);
    z_zeichen(z, cx, cy, if r >= 18 { 20 } else { 16 }, was, f.text);
}

/// Schalter 50 × 28 mit linker Kante bei `x`, mittig um `cy`.
pub fn z_schalter(z: &mut Zeichner<'_>, f: &Farben, x: i32, cy: i32, an: bool) {
    let l = (x, cy - 14, 50, 28);
    if thema::oldschool() {
        return z_knopf(z, f, l, if an { Art::Haupt } else { Art::Normal }, None, if an { kern::sprache::t("on", "an") } else { kern::sprache::t("off", "aus") });
    }
    if an {
        z_schleier(z, l, 14, (akzent(), 256));
    } else {
        z_schleier(z, l, 14, f.bahn);
    }
    z_perle(z, (if an { x + 19 } else { x + 3 }, cy - 11, 28, 22), 11, (f.knauf, 256));
}

/// Regler: Bahn mit Griff; `t` = Stellung 0–1000. Der Griff bleibt ganz in
/// `x..x + w`.
pub fn z_regler(z: &mut Zeichner<'_>, f: &Farben, x: i32, cy: i32, w: i32, t: i32) {
    if thema::oldschool() {
        // zehn Felder, gefüllt bis zur Stellung
        for i in 0..10 {
            alt_rechteck(z, (x + w * i / 10, cy - 14, w / 10 - 4, 28), if i <= (t * 9 + 500) / 1000 { akzent() } else { 0xC8C8C8 });
        }
        return;
    }
    let gx = x + GRIFF / 2 + (w - GRIFF) * t.clamp(0, 1000) / 1000;
    z_schleier(z, (x, cy - 3, w, 6), 3, f.bahn);
    z_schleier(z, (x, cy - 3, (gx - x).max(6), 6), 3, (akzent(), 256));
    z_perle(z, (gx - GRIFF / 2, cy - 13, GRIFF, 26), 13, (f.knauf, 256));
}

/// Breite des Reglergriffs.
const GRIFF: i32 = 38;

/// Stellung (0–1000) eines Reglers `x..x + w` für den Finger bei `fx`.
pub fn regler_stelle(x: i32, w: i32, fx: i32) -> i32 {
    ((fx - x - GRIFF / 2) * 1000 / (w - GRIFF).max(1)).clamp(0, 1000)
}

/// Fortschrittsbalken (`t` 0–1000).
pub fn z_balken(z: &mut Zeichner<'_>, f: &Farben, (x, y, w, h): Lage, t: i32) {
    z_schleier(z, (x, y, w, h), h / 2, f.bahn);
    let b = w * t.clamp(0, 1000) / 1000;
    if b > 0 {
        z_schleier(z, (x, y, b.max(h), h), h / 2, (akzent(), 256));
    }
}

/// Auswahlpunkt (22 px): gefüllt mit Haken oder leerer Ring.
pub fn z_haken(z: &mut Zeichner<'_>, f: &Farben, cx: i32, cy: i32, an: bool) {
    if thema::oldschool() {
        // Kästchen mit Rahmen
        alt_rechteck(z, (cx - 10, cy - 10, 20, 20), 0x707070);
        alt_rechteck(z, (cx - 9, cy - 9, 18, 18), 0xFFFFFF);
        if an {
            z_zeichen(z, cx, cy, 16, Zeichen::Haken, akzent_text());
        }
        return;
    }
    if an {
        z_schleier(z, (cx - 11, cy - 11, 22, 22), 11, (akzent(), 256));
        z_zeichen(z, cx, cy, 16, Zeichen::Haken, 0xFFFFFF);
    } else {
        z_schleier(z, (cx - 11, cy - 11, 22, 22), 11, f.bahn);
        z_schleier(z, (cx - 9, cy - 9, 18, 18), 9, if f.dunkel { (f.grund, 200) } else { (0xFFFFFF, 220) });
    }
}

/// Akku: Rahmen mit Füllstand (28 × 12), links bei `x`; rot unter 20 %.
pub fn z_akku(z: &mut Zeichner<'_>, f: &Farben, x: i32, cy: i32, prozent: u8) {
    let c = if prozent < 20 { thema::rot_text_auf(f) } else { f.text };
    z.rund(x, cy - 6, 25, 12, Ecken::rund(4), thema::misch(z.lesen(x + 12, cy - 5), c, 130));
    // Innenraum wieder so, wie es daneben aussieht
    let innen = z.lesen(x + 26, cy - 5);
    z.rund(x + 1, cy - 5, 23, 10, Ecken::rund(3), innen);
    z_schleier(z, (x + 2, cy - 4, (21 * i32::from(prozent.min(100)) / 100).max(3), 8), 2, (c, 240));
    z_schleier(z, (x + 26, cy - 2, 2, 4), 1, (c, 140));
}

/// Bildlaufleiste rechts in `l`: `n` Einträge, davon `sichtbar` ab `erste`.
pub fn z_bildlauf(z: &mut Zeichner<'_>, f: &Farben, (x, y, w, h): Lage, n: i32, sichtbar: i32, erste: i32) {
    if n <= sichtbar || sichtbar <= 0 {
        return;
    }
    z.rollt = true;
    let g = (h * sichtbar / n).max(24).min(h);
    let o = (h - g) * erste.clamp(0, n - sichtbar) / (n - sichtbar).max(1);
    z_schleier(z, (x, y + o, w, g), w / 2, (f.text, 90));
}

/// Eintrag der Seitenleiste.
pub struct Seite<'a> {
    pub was: Zeichen,
    pub name: &'a str,
}

/// Seitenleiste (Glas im Glas) mit Titel und Einträgen; `oben` = gerollte
/// Punkte. In `aus` kommt die Lage der sichtbaren Einträge; der Platz dafür
/// muss schon belegt sein (`Vec::with_capacity(eintraege.len())`): hier, im
/// Kern-Abschnitt, läge er im System-Heap; ebenso `kanten` aus
/// [`leisten_kanten`].
#[allow(clippy::too_many_arguments)]
pub fn z_seitenleiste(z: &mut Zeichner<'_>, l: Lage, eintraege: &[Seite<'_>], gewaehlt: usize, oben: i32, kanten: &mut Kanten, aus: &mut Vec<(usize, Lage)>) {
    let f = farben();
    let (x, y, w, h) = l;
    let schirm = (z.schirm.0 + z.ox, z.schirm.1 + z.oy);
    let k = kern::glas::desktop();
    let deckend = k.is_none() || thema::klarheit(&f.seite).is_none();
    if deckend {
        z_karte(z, f, l);
    } else {
        z_glas(z, l, 16, &f.seite, k.as_deref(), schirm, false);
    }
    let alt = z.clip;
    z.clip = alt.schnitt(kern::grafik::Clip { x0: x + z.ox, y0: y + z.oy + 4, x1: x + z.ox + w, y1: y + z.oy + h - 4 });
    kanten.z_merken(z);
    for (i, e) in eintraege.iter().enumerate() {
        let zy = y + 5 + i as i32 * SEITE_ZEILE - oben;
        if zy + SEITE_ZEILE <= y || zy >= y + h {
            continue;
        }
        if i == gewaehlt {
            z_auswahl(z, (x + 5, zy, w - 10, SEITE_ZEILE));
        }
        let cy = zy + SEITE_ZEILE / 2;
        z_zeichen(z, x + 25, cy, 20, e.was, if i == gewaehlt { akzent_text() } else { f.text2 });
        let stil = if i == gewaehlt { Stil::TextFett } else { Stil::Text };
        z_text(z, x + 43, cy, w - 50, if glatt::breite(stil, e.name) <= w - 50 { stil } else { Stil::Klein }, e.name, f.text);
        if aus.len() < aus.capacity() {
            aus.push((i, (x + 5, zy, w - 10, SEITE_ZEILE)));
        }
    }
    kanten.z_malen(z);
    z.clip = alt;
}

/// Weiche Kanten für [`z_seitenleiste`] mit `n` Einträgen.
pub fn leisten_kanten((x, y, w, h): Lage, n: usize, oben: i32) -> Kanten {
    Kanten::neu((x + 2, y + 4, w - 4, h - 8), oben, n as i32 * SEITE_ZEILE + 2)
}

/// Höhe eines Eintrags der Seitenleiste.
pub const SEITE_ZEILE: i32 = 38;

// ------------------------------------------------------- im eigenen Fenster

/// Fläche, die man antippen kann (kein eigenes Aussehen).
pub fn ziel(id: u32, (x, y, w, h): Lage) {
    sys::knopf((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, 0x4000_0000 | id, 0);
}

/// Arbeitsbereich des eigenen Fensters: (Breite, Höhe).
pub fn bereich() -> (i32, i32) {
    sys::arbeitsbereich()
}

/// Farbe des Arbeitsbereichs für `sys::fenster`: im Stil „KolibriOS“ die
/// eigene des Programms.
pub fn fenstergrund(alt: u32) -> u32 {
    if thema::oldschool() { alt } else { 0xF0F0F0 }
}

/// Dasselbe für Fenster, die eigene Farben zeichnen (`sys::hell_bleiben`):
/// der Kern rechnet dort nichts um, also schon passend zum Design.
pub fn dialoggrund() -> u32 {
    if thema::oldschool() { thema::alt(0xF0F0F0) } else { 0xF0F0F0 }
}

/// Ganzen Arbeitsbereich mit dem Glas des Fensters füllen (nur, wenn das
/// nicht eben `sys::fenster` getan hat).
#[track_caller]
pub fn seite() {
    if sys::grund_frisch() {
        return;
    }
    let (w, h) = bereich();
    grund((0, 0, w, h));
}

/// Teil des Arbeitsbereichs mit dem Glas des Fensters füllen (Neuzeichnen).
#[track_caller]
pub fn grund(l: Lage) {
    sys::malen(|z| kern::fenster::grund_malen(z, l, Grundart::Grund));
}

#[track_caller]
pub fn text(x: i32, cy: i32, max: i32, stil: Stil, t: &str, farbe: u32) {
    sys::malen(|z| z_text(z, x, cy, max, stil, t, farbe));
}

#[track_caller]
pub fn mitte(x: i32, cy: i32, b: i32, stil: Stil, t: &str, farbe: u32) {
    sys::malen(|z| z_mitte(z, x, cy, b, stil, t, farbe));
}

#[track_caller]
pub fn rechts(x: i32, cy: i32, max: i32, stil: Stil, t: &str, farbe: u32) {
    sys::malen(|z| z_rechts(z, x, cy, max, stil, t, farbe));
}

#[track_caller]
pub fn karte(l: Lage) {
    sys::malen(|z| z_karte(z, farben(), l));
}

/// Knopf mit Text.
#[track_caller]
pub fn knopf(id: u32, l: Lage, art: Art, t: &str) {
    knopf_mit(id, l, art, None, t);
}

/// Knopf mit Zeichen und Text (`t` leer: nur das Zeichen).
#[track_caller]
pub fn knopf_mit(id: u32, l: Lage, art: Art, was: Option<Zeichen>, t: &str) {
    sys::malen(|z| z_knopf(z, farben(), l, art, was, t));
    if art != Art::Aus {
        ziel(id, l);
    }
}

/// Zeile einer Liste von Einstellungen: Text links, Schalter rechts, darunter
/// eine Haarlinie; die ganze Zeile schaltet.
pub fn schalter_zeile(id: u32, l: Lage, t: &str, an: bool, linie: bool) {
    schalter_zeile_in(id, l, t, an, linie, UEBERALL);
}

/// Sicht ohne Grenzen (für die Funktionen mit `…_in`).
pub const UEBERALL: Lage = (-10_000, -10_000, 20_000, 20_000);

/// Wie [`schalter_zeile`], antippbar nur in der Sicht `sicht`.
pub fn schalter_zeile_in(id: u32, (x, y, w, h): Lage, t: &str, an: bool, linie: bool, sicht: Lage) {
    let f = farben();
    if thema::oldschool() {
        let l = (x, y + 2, w, h - 5);
        sys::malen(|z| alt_schalter(z, l, t, an));
        return ziel_in(id, l, sicht);
    }
    sys::malen(|z| {
        let cy = y + h / 2;
        z_text(z, x, cy, w - 64, Stil::Text, t, f.text);
        z_schalter(z, f, x + w - 50, cy, an);
        if linie {
            z_linie(z, f, x, y + h - 1, w);
        }
    });
    ziel_in(id, (x - 6, y, w + 12, h), sicht);
}

/// Zeile mit Text links, Wert rechts und Pfeil (öffnet eine Unterseite).
pub fn wert_zeile(id: u32, l: Lage, t: &str, wert: &str, linie: bool) {
    wert_zeile_in(id, l, t, wert, linie, UEBERALL);
}

/// Wie [`wert_zeile`], antippbar nur in der Sicht `sicht`.
pub fn wert_zeile_in(id: u32, (x, y, w, h): Lage, t: &str, wert: &str, linie: bool, sicht: Lage) {
    let f = farben();
    // früher: weisse Zeile mit Kante, nur Angaben ohne
    let knopf = thema::oldschool() && id != 0;
    let (x, w, linie) = if knopf { (x + 8, w - 16, false) } else { (x, w, linie && !thema::oldschool()) };
    sys::malen(|z| {
        let cy = y + h / 2;
        if knopf {
            alt_knopf(z, (x - 8, y + 1, w + 16, h - 4), 0xFFFFFF);
        }
        let b = z_text(z, x, cy, w * 6 / 10, Stil::Text, t, f.text);
        if id != 0 {
            z_zeichen(z, x + w - 8, cy, 16, Zeichen::Vor, f.text3);
        }
        let xr = x + w - if id != 0 { 20 } else { 0 };
        z_rechts(z, xr, cy, xr - x - b - 12, Stil::Text, wert, f.text2);
        if linie {
            z_linie(z, f, x, y + h - 1, w);
        }
    });
    if id != 0 {
        ziel_in(id, (x - 6, y, w + 12, h), sicht);
    }
}

/// Bildschirm-Mitte des Knopfs `id` im Fenster von `programm` (Tests,
/// Autopilot).
pub fn knopf_mitte(programm: &str, id: u32) -> Option<(i32, i32)> {
    kern::fenster::knopf_mitte(programm, id)
}

/// Wie [`knopf_mitte`]; liegt der Knopf ausserhalb der Sicht, rollt es das
/// Fenster dorthin (rechts den Inhalt, links die Seitenleiste) und wartet auf
/// das Bild. Für Tests und den Autopiloten, nicht aus einem Programm.
pub fn knopf_holen(programm: &str, id: u32) -> Option<(i32, i32)> {
    let warten = || std::thread::sleep(std::time::Duration::from_millis(60));
    // gerade beim Zeichnen? kurz warten
    for _ in 0..5 {
        if let Some(p) = knopf_mitte(programm, id) {
            return Some(p);
        }
        warten();
    }
    let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == programm && !p.endet).map(|p| p.pid).collect();
    let (x, y, w, h) = kern::fenster::mit_welt(|we| {
        we.stapel.iter().rev().find_map(|s| {
            let f = we.slots.get(*s)?.as_ref()?;
            f.fenster.as_ref().filter(|_| pids.contains(&f.pid)).map(|f| (f.x, f.y, f.w, f.h))
        })
    })?;
    for mx in [x + w * 7 / 10, x + w / 8] {
        for richtung in [-6, 6] {
            for _ in 0..30 {
                sys::eingabe::maus(mx, y + h * 2 / 3, 0);
                sys::eingabe::scroll(0, richtung);
                warten();
                if let Some(p) = knopf_mitte(programm, id) {
                    // ruhiges Bild abwarten, dann die endgültige Lage
                    warten();
                    return knopf_mitte(programm, id).or(Some(p));
                }
            }
        }
    }
    None
}

/// Reiter: gleich breite Felder in einer Schiene; Kennungen ab `id`.
pub fn reiter(id: u32, l: Lage, texte: &[&str], gewaehlt: usize) {
    reiter_in(id, l, texte, Some(gewaehlt), true, UEBERALL);
}

/// Wie [`reiter`]; `gewaehlt` None = keiner, `aktiv` false = blass und nicht
/// antippbar.
pub fn reiter_in(id: u32, l: Lage, texte: &[&str], gewaehlt: Option<usize>, aktiv: bool, sicht: Lage) {
    let f = farben();
    let (x, y, w, h) = l;
    let n = texte.len().max(1) as i32;
    let alt = thema::oldschool();
    let feld = |i: i32| {
        if alt {
            // einzelne Knöpfe nebeneinander
            return (x + (w + 4) * i / n, y, (w + 4) / n - 4, h);
        }
        (x + 3 + (w - 6) * i / n, y + 3, (w - 6) * (i + 1) / n - (w - 6) * i / n, h - 6)
    };
    sys::malen(|z| {
        if alt {
            for (i, t) in texte.iter().enumerate() {
                let art = match (gewaehlt == Some(i), aktiv) {
                    (true, true) => Art::Haupt,
                    (false, true) => Art::Normal,
                    _ => Art::Aus,
                };
                z_knopf(z, f, feld(i as i32), art, None, t);
            }
            return;
        }
        z_schleier(z, l, h / 2, f.fuellung);
        for (i, t) in texte.iter().enumerate() {
            let k = feld(i as i32);
            let an = gewaehlt == Some(i);
            if an {
                z_perle(z, k, k.3 / 2, match (f.dunkel, aktiv) {
                    (true, true) => (0xFFFFFF, 52),
                    (false, true) => (0xFFFFFF, 225),
                    (dunkel, false) => (0xFFFFFF, if dunkel { 20 } else { 90 }),
                });
            }
            let stil = if glatt::breite(Stil::TextFett, t) + 8 <= k.2 { if an { Stil::TextFett } else { Stil::Text } } else { Stil::Klein };
            z_mitte(z, k.0 + 2, k.1 + k.3 / 2, k.2 - 4, stil, t, if !aktiv { f.text3 } else if an { f.text } else { thema::text_schiene(f) });
        }
    });
    for i in 0..if aktiv { texte.len() } else { 0 } {
        ziel_in(id + i as u32, feld(i as i32), sicht);
    }
}

/// Mitte des Reiters `i` (Tests).
pub fn reiter_mitte((x, y, w, h): Lage, n: usize, i: usize) -> (i32, i32) {
    let (n, i) = (n.max(1) as i32, i as i32);
    (x + 3 + (w - 6) * (2 * i + 1) / (2 * n), y + h / 2)
}

/// Kopf einer Unterseite: runder Zurück-Knopf und Überschrift.
pub fn kopf(id_zurueck: u32, titel: &str) {
    let f = farben();
    sys::malen(|z| {
        let (x, y, w, h) = ZURUECK;
        if thema::oldschool() {
            z_knopf(z, f, (x, y, w, h - 2), Art::Normal, None, "<");
        } else {
            z_rund(z, f, x + w / 2, y + h / 2, 17, Zeichen::Zurueck);
        }
        z_text(z, 58, y + h / 2, 420, Stil::Titel, titel, if thema::oldschool() { akzent_text() } else { f.text });
    });
    ziel(id_zurueck, ZURUECK);
    sys::zurueck_setzen(id_zurueck);
}

/// Lage des Zurück-Knopfs in [`kopf`].
pub const ZURUECK: Lage = (8, 2, 44, 44);

/// Finger auf einem Regler oder einer Zeichenfläche verfolgen. Der Bereich
/// gehört mit [`sys::zeichenflaeche_setzen`] angemeldet, damit der Finger dort
/// sofort zieht; Masken-Bit 5 (Maus) muss an sein. In jedem Durchlauf mit dem
/// Ergebnis von `sys::maus(3)` aufrufen.
pub struct Zug {
    pub flaeche: Lage,
    aktiv: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zugbild {
    Nichts,
    /// Finger bei (x, y) im Arbeitsbereich
    Zieht(i32, i32),
    Los,
}

impl Zug {
    pub fn neu(flaeche: Lage) -> Zug {
        Zug { flaeche, aktiv: false }
    }

    /// Bits 0–4 von `tasten`: jetzt gedrückt; Bit 8: seit dem letzten Abruf
    /// gedrückt (auch, wenn der Finger schon wieder weg ist).
    pub fn schritt(&mut self, tasten: u32) -> Zugbild {
        let m = sys::maus(1);
        self.schritt_bei(tasten, ((m >> 16) as i16 as i32, m as i16 as i32))
    }

    fn schritt_bei(&mut self, tasten: u32, p: (i32, i32)) -> Zugbild {
        let (x, y, w, h) = self.flaeche;
        let neu = tasten & 1 << 8 != 0;
        if neu {
            self.aktiv = p.0 >= x && p.1 >= y && p.0 < x + w && p.1 < y + h;
        }
        match (self.aktiv, tasten & 1 != 0 || neu) {
            (true, true) => Zugbild::Zieht(p.0, p.1),
            (true, false) => {
                self.aktiv = false;
                Zugbild::Los
            }
            _ => Zugbild::Nichts,
        }
    }

    pub fn aktiv(&self) -> bool {
        self.aktiv
    }

    /// Der Finger, der noch liegt, gilt nicht mehr.
    pub fn loslassen(&mut self) {
        self.aktiv = false;
    }
}

/// Hinweis oder Meldung am unteren Rand: Zeichen, Text, Farbe je nach Art.
pub fn meldung(l: Lage, t: &str, gut: bool) {
    let f = farben();
    if t.is_empty() {
        return;
    }
    let (x, y, w, h) = l;
    sys::malen(|z| {
        let (was, farbe) = if gut { (Zeichen::Info, akzent_text()) } else { (Zeichen::Warnung, f.orange) };
        if thema::oldschool() {
            z_text(z, x + 4, y + h / 2, w - 8, Stil::Text, t, if gut { farbe } else if f.dunkel { 0xFF8A80 } else { f.rot });
            return;
        }
        z_schleier(z, l, 12, (farbe, if f.dunkel { 44 } else { 26 }));
        z_zeichen(z, x + 18, y + h / 2, 16, was, farbe);
        z_text(z, x + 32, y + h / 2, w - 42, Stil::Klein, t, f.text);
    });
}

/// Wischweg je Rollschritt des Kerns (Funktion 37.7, siehe `desktop::gesten`).
pub use kern::fenster::SCROLL_SCHRITT;

/// Liste mit Bildlauf in Bildpunkten: Zeilen gleicher Höhe, der Finger
/// schiebt den Inhalt (Rollereignisse des Kerns, mit Schwung).
#[derive(Clone, Copy, Debug, Default)]
pub struct Bildlauf {
    /// oberster sichtbarer Punkt des Inhalts
    pub oben: i32,
}

impl Bildlauf {
    /// Um `schritte` rollen (Funktion 37.7); true = hat sich bewegt.
    pub fn rollen(&mut self, schritte: i32, inhalt: i32, sicht: i32) -> bool {
        self.schieben(schritte * SCROLL_SCHRITT, inhalt, sicht)
    }
    /// Um `px` Bildpunkte schieben ([`sys::rollen`]); true = hat sich bewegt.
    pub fn schieben(&mut self, px: i32, inhalt: i32, sicht: i32) -> bool {
        self.setzen(self.oben + px, inhalt, sicht)
    }
    pub fn setzen(&mut self, oben: i32, inhalt: i32, sicht: i32) -> bool {
        let neu = oben.clamp(0, (inhalt - sicht).max(0));
        core::mem::replace(&mut self.oben, neu) != neu
    }
    /// Zeile `i` (Höhe `zh`) ganz ins Bild holen.
    pub fn zeigen(&mut self, i: i32, zh: i32, inhalt: i32, sicht: i32) -> bool {
        let (a, b) = (i * zh, (i + 1) * zh - sicht);
        self.setzen(if self.oben > a { a } else { self.oben.max(b) }, inhalt, sicht)
    }
    /// Wie [`Bildlauf::zeigen`], aber mit einem Stück der Nachbarzeile: Sonst
    /// läge die Zeile halb im weichen Auslauf der Liste ([`Kanten`]), und
    /// dass es dahinter weitergeht, sähe man nicht.
    pub fn zeigen_frei(&mut self, i: i32, zh: i32, inhalt: i32, sicht: i32) -> bool {
        let rand = if thema::oldschool() { 0 } else { (zh / 2).min((sicht - zh) / 2).max(0) };
        let (a, b) = (i * zh - rand, (i + 1) * zh + rand - sicht);
        self.setzen(if self.oben > a { a } else { self.oben.max(b) }, inhalt, sicht)
    }
    /// Sichtbare Zeilen bei Zeilenhöhe `zh`: (Index, y relativ zur Sicht).
    pub fn zeilen(&self, n: usize, zh: i32, sicht: i32) -> impl Iterator<Item = (usize, i32)> + use<> {
        let oben = self.oben;
        let erste = (oben / zh).max(0);
        (erste..n as i32).map(move |i| (i as usize, i * zh - oben)).take_while(move |&(_, y)| y < sicht)
    }
}

/// Weiche Kanten eines Bildlaufs: Was oben oder unten weitergeht, läuft dort
/// aus, statt mitten in der Zeile abgeschnitten zu sein. Erst den Grund malen,
/// dann [`Kanten::merken`], dann den Inhalt, dann [`Kanten::malen`].
pub struct Kanten {
    l: Lage,
    /// Grund der beiden Streifen (leer: dort ist der Inhalt zu Ende)
    grund: [Vec<u16>; 2],
    /// so viele Punkte des Inhalts sind darüber und darunter verborgen
    rest: [i32; 2],
}

/// Höhe des Auslaufs.
const KANTE: i32 = 12;
/// Anteil des Grunds je Reihe, von der Kante nach innen (von 32).
const AUSLAUF: [u32; KANTE as usize] = [31, 29, 26, 22, 18, 14, 11, 8, 5, 3, 2, 1];

impl Kanten {
    /// Für die Sicht `l` auf `inhalt` Punkte ab `oben`; belegt den Platz (vor
    /// [`sys::malen`] rufen).
    pub fn neu(l: Lage, oben: i32, inhalt: i32) -> Kanten {
        let rest = [oben, inhalt - oben - l.3];
        let platz = !thema::oldschool() && l.2 > 0 && l.3 >= 4 * KANTE;
        Kanten { l, grund: rest.map(|r| if platz && r > 0 { vec![0; (l.2 * KANTE) as usize] } else { Vec::new() }), rest }
    }
    /// Reihe `j` des Streifens `i`, von der Kante nach innen.
    fn reihe(&self, i: usize, j: i32) -> i32 {
        if i == 0 { self.l.1 + j } else { self.l.1 + self.l.3 - 1 - j }
    }
    pub fn z_merken(&mut self, z: &Zeichner<'_>) {
        for i in 0..2 {
            for j in 0..if self.grund[i].is_empty() { 0 } else { KANTE } {
                let y = self.reihe(i, j);
                z.zeile_lesen(self.l.0, y, &mut self.grund[i][(j * self.l.2) as usize..][..self.l.2 as usize]);
            }
        }
    }
    pub fn z_malen(&self, z: &mut Zeichner<'_>) {
        for (i, grund) in self.grund.iter().enumerate() {
            for (j, px) in grund.chunks_exact(self.l.2.max(1) as usize).enumerate() {
                // gerade erst angerollt: noch schwach
                let a = AUSLAUF[j] * self.rest[i].min(KANTE) as u32 / KANTE as u32;
                z.zeile_mischen(self.l.0, self.reihe(i, j as i32), px, a);
            }
        }
    }
    fn noetig(&self) -> bool {
        self.grund.iter().any(|g| !g.is_empty())
    }
    /// Im eigenen Fenster: den Grund merken, der jetzt dort steht.
    pub fn merken(l: Lage, oben: i32, inhalt: i32) -> Kanten {
        let mut k = Kanten::neu(l, oben, inhalt);
        if k.noetig() {
            sys::malen(|z| k.z_merken(z));
        }
        k
    }
    pub fn malen(&self) {
        if self.noetig() {
            sys::malen(|z| self.z_malen(z));
        }
    }
}

/// Knopf einer Listenzeile, auf die Sicht `l` beschnitten (halb sichtbare
/// Zeilen lassen sich antippen, aber nicht ausserhalb der Liste).
pub fn ziel_in(id: u32, (x, y, w, h): Lage, (sx, sy, sw, sh): Lage) {
    let (x0, y0) = (x.max(sx), y.max(sy));
    let (x1, y1) = ((x + w).min(sx + sw), (y + h).min(sy + sh));
    if x1 - x0 >= 8 && y1 - y0 >= 8 {
        ziel(id, (x0, y0, x1 - x0, y1 - y0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weiche_kanten() {
        use kern::grafik::Puffer;
        const GRUND: u32 = 0x0000FF;
        const INHALT: u32 = 0xFF0000;
        let sicht = (4, 10, 30, 80);
        // Spalte in der Mitte nach dem Malen: (oben gerollt, Inhalt)
        let spalte = |oben: i32, inhalt: i32| {
            let mut p = Puffer::neu(40, 100, GRUND);
            let mut k = Kanten::neu(sicht, oben, inhalt);
            k.z_merken(&Zeichner::neu(&mut p));
            let mut z = Zeichner::neu(&mut p);
            z.rechteck(sicht.0, sicht.1, sicht.2, sicht.3, INHALT);
            k.z_malen(&mut z);
            assert!((0..100).all(|y| p.px[y * 40 + 3] == zu565(GRUND)), "daneben unberührt");
            (0..100).map(|y| p.px[y * 40 + 20]).collect::<Vec<u16>>()
        };
        let rot = |c: u16| c >> 11;
        let v = spalte(40, 500);
        assert_eq!((v[9], v[90]), (zu565(GRUND), zu565(GRUND)), "ausserhalb der Sicht");
        assert!(rot(v[10]) <= 2 && rot(v[89]) <= 2, "aussen fast nur Grund: {} {}", rot(v[10]), rot(v[89]));
        assert!(v[10..22].windows(2).all(|w| rot(w[0]) <= rot(w[1])), "oben gleichmässig");
        assert!(v[78..90].windows(2).all(|w| rot(w[0]) >= rot(w[1])), "unten gleichmässig");
        assert!(v[22..78].iter().all(|&c| c == zu565(INHALT)), "in der Mitte nur Inhalt");
        // am Anfang und am Ende hart, denn dort geht nichts weiter
        assert!(spalte(0, 500)[10..78].iter().all(|&c| c == zu565(INHALT)));
        assert!(spalte(420, 500)[22..90].iter().all(|&c| c == zu565(INHALT)));
        assert!(spalte(0, 60)[10..90].iter().all(|&c| c == zu565(INHALT)), "passt ganz hinein");
        // gerade erst angerollt: noch schwach
        assert!(rot(spalte(2, 500)[10]) > 20);
    }

    #[test]
    fn bildlauf() {
        let mut b = Bildlauf::default();
        // 20 Zeilen zu 42, Sicht 200
        assert!(!b.rollen(-3, 840, 200), "oben ist Schluss");
        assert!(b.rollen(5, 840, 200) && b.oben == 60);
        let z: Vec<_> = b.zeilen(20, 42, 200).collect();
        assert_eq!((z[0], z.len()), ((1, -18), 6));
        assert!(b.rollen(1000, 840, 200) && b.oben == 640);
        assert_eq!(b.zeilen(20, 42, 200).last(), Some((19, 158)));
        assert!(b.zeigen(0, 42, 840, 200) && b.oben == 0);
        assert!(!b.zeigen(3, 42, 840, 200), "schon sichtbar");
        assert!(b.zeigen(9, 42, 840, 200) && b.oben == 220);
        let alt = thema::STIL.swap(0, core::sync::atomic::Ordering::Relaxed);
        assert!(b.zeigen_frei(9, 42, 840, 200) && b.oben == 241, "die nächste halb");
        assert!(!b.zeigen_frei(7, 42, 840, 200), "ganz zu sehen, samt Stück davor");
        assert!(b.zeigen_frei(0, 42, 840, 200) && b.oben == 0, "am Anfang bündig");
        thema::STIL.store(alt, core::sync::atomic::Ordering::Relaxed);
        // kürzer als die Sicht: rollt nicht
        assert!(!Bildlauf::default().rollen(4, 100, 200));
    }

    #[test]
    fn zug_folgt_dem_finger() {
        let mut z = Zug::neu((10, 10, 100, 40));
        // Druck daneben zählt nicht, auch wenn der Finger hineinwandert
        assert_eq!(z.schritt_bei(1 | 1 << 8, (5, 5)), Zugbild::Nichts);
        assert_eq!(z.schritt_bei(1, (50, 20)), Zugbild::Nichts);
        assert_eq!(z.schritt_bei(0, (50, 20)), Zugbild::Nichts);
        // Druck auf der Fläche, ziehen (auch hinaus), loslassen
        assert_eq!(z.schritt_bei(1 | 1 << 8, (20, 20)), Zugbild::Zieht(20, 20));
        assert_eq!(z.schritt_bei(1, (300, 20)), Zugbild::Zieht(300, 20));
        assert_eq!(z.schritt_bei(0, (300, 20)), Zugbild::Los);
        assert_eq!(z.schritt_bei(0, (300, 20)), Zugbild::Nichts);
        // kurzer Tipp zwischen zwei Abfragen
        assert_eq!(z.schritt_bei(1 << 8, (60, 30)), Zugbild::Zieht(60, 30));
        assert_eq!(z.schritt_bei(0, (60, 30)), Zugbild::Los);
    }

    #[test]
    fn regler() {
        assert_eq!(regler_stelle(100, 224, 100), 0);
        assert_eq!(regler_stelle(100, 224, 119), 0);
        assert_eq!(regler_stelle(100, 224, 212), 500);
        assert_eq!(regler_stelle(100, 224, 400), 1000);
    }
}
