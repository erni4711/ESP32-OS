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
use kern::grafik::{Ecken, Puffer, Zeichner, zu565};
use kern::mass::Mass;
use kern::rollflaeche::{self, KANTE};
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

/// Auf zwei Zeilen von höchstens `platz` Punkten, geteilt an einem Leerzeichen
/// oder nach einem Bindestrich; was dann noch zu breit ist, kürzt das Zeichnen.
/// Die zweite ist leer, wenn der Text in eine passt oder sich nicht teilen lässt.
pub fn zwei_zeilen(stil: Stil, s: &str, platz: i32) -> (&str, &str) {
    let s = s.trim();
    if glatt::breite(stil, s) <= platz {
        return (s, "");
    }
    let stellen = || s.match_indices([' ', '-']).map(|(i, c)| i + c.len());
    // die letzte, bis zu der es passt, sonst die erste
    let i = stellen().take_while(|&i| glatt::breite(stil, s[..i].trim_end()) <= platz).last().or_else(|| stellen().next());
    i.map_or((s, ""), |i| (s[..i].trim_end(), s[i..].trim_start()))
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

/// Buntes Symbol (Gerätepunkte) an (x, y).
pub fn z_symbol(z: &mut Zeichner<'_>, b: &Rgba, x: i32, y: i32) {
    z.bild_geraet(&b.px, b.w as i32, b.h as i32, x, y);
}

/// Buntes Symbol (Gerätepunkte) mittig um (cx, cy).
pub fn z_symbol_mitte(z: &mut Zeichner<'_>, b: &Rgba, cx: i32, cy: i32) {
    z.bild_mitte(&b.px, b.w as i32, b.h as i32, cx, cy);
}

/// Farbe mit Deckung als runde Fläche (im Stil „KolibriOS“ eckig).
pub fn z_schleier(z: &mut Zeichner<'_>, (x, y, w, h): Lage, r: i32, (c, a): Schleier) {
    let r = if thema::oldschool() { 0 } else { r };
    let c = zu565(c);
    z.rund_mit(x, y, w, h, Ecken::rund(r.min(w / 2).min(h / 2)), ((a + 4) / 8).clamp(1, 32) as u32, &|_| c);
}

/// Waagrechte Haarlinie, in jedem Massstab an jeder Stelle gleich dick.
pub fn z_linie(z: &mut Zeichner<'_>, f: &Farben, x: i32, y: i32, w: i32) {
    z.haarschleier(x, y, w, 1, f.linie.0, (f.linie.1 / 8) as u32);
}

/// Senkrechte Haarlinie.
pub fn z_senkrecht(z: &mut Zeichner<'_>, f: &Farben, x: i32, y: i32, h: i32) {
    z.haarschleier(x, y, 1, h, f.linie.0, (f.linie.1 / 8 + 1) as u32);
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
        z.rahmen((x, y, w, h), 1, oben, unten);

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

/// Glasplatte in einem eigenen, knappen Fenster (Menüs, Schnelleinstellungen).
/// Ihr Schatten läuft im Rand des Fensters ganz aus: breiter als der Rand
/// endete er in einer harten Linie.
pub fn z_platte(z: &mut Zeichner<'_>, l: Lage, r: i32, m: &Material, k: Option<&Kulisse>, schirm: (i32, i32)) {
    let fenster = (-z.ox, -z.oy, z.p.w as i32, z.p.h as i32);
    z_platte_in(z, fenster, l, r, m, k, schirm);
}

/// Wie [`z_platte`] im Fenster `fenster`, auch wenn `z` (Grund einer
/// [`Rollbild`]-Sicht) nur ein Stück davon zeichnet.
pub fn z_platte_in(z: &mut Zeichner<'_>, fenster: Lage, l: Lage, r: i32, m: &Material, k: Option<&Kulisse>, schirm: (i32, i32)) {
    if !thema::oldschool() {
        let (x, y) = (l.0 - fenster.0, l.1 - fenster.1);
        let unten = fenster.3 - y - l.3;
        let versatz = (unten / 4).clamp(0, 3);
        let n = (unten - versatz).min(y + versatz).min(x).min(fenster.2 - x - l.2).min(9);
        z.schatten(l.0, l.1, l.2, l.3, r, n, versatz, farben().schatten);
    }
    z_glas(z, l, r, m, k, schirm, false);
}

/// Erhabene helle Fläche auf Glas (Tasten, runde Knöpfe, gewählter Reiter).
pub fn z_perle(z: &mut Zeichner<'_>, (x, y, w, h): Lage, r: i32, farbe: Schleier) {
    let f = farben();
    if thema::oldschool() {
        kern::fenster::knopf_zeichnen(z, x, y, w, h, farbe.0);
        return;
    }
    z.schatten(x, y, w, h, r.min(w / 2).min(h / 2), 3, 1, if f.dunkel { 5 } else { 2 });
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

/// Knöpfe sind Kapseln, sehr hohe Tasten rund wie die Fenster: dieselbe Form
/// wie die Reiter und die runden Knöpfe daneben.
pub const KNOPF_R: i32 = 24;

/// Knopffläche ohne Beschriftung; liefert die Farbe für die Schrift darauf.
pub fn z_flaeche(z: &mut Zeichner<'_>, f: &Farben, l: Lage, art: Art) -> u32 {
    if thema::oldschool() {
        return alt_flaeche(z, l, art);
    }
    let r = KNOPF_R;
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
        // wie der gewählte Reiter; ein Hauch Akzentfarbe ging auf hellem
        // Glas neben den übrigen Knöpfen unter. (Auf deckendem Weiss, auch
        // ohne Hintergrundbild, wäre diese Form nicht zu sehen.)
        Art::Gewaehlt if !f.dunkel && glasig() && kern::glas::desktop().is_some() => {
            z_perle(z, l, r, (0xFFFFFF, 225));
            akzent_text()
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

/// Ein Satz, der nicht in `w` passt, in zwei etwa gleich langen Zeilen.
fn satzzeilen(satz: &str, w: i32) -> Vec<String> {
    let b = glatt::breite(Schrift::Klein, satz);
    glatt::umbrechen(Schrift::Klein, satz, if b > w && !thema::oldschool() { (b * 3 / 5).min(w) } else { i32::MAX })
}

/// Leere Seite: Zeichen im Kreis, Überschrift und ein Satz, mittig in `l`;
/// mit `knopf` bleibt darunter Platz für einen Knopf (44 hoch), dessen
/// Oberkante es liefert. Für alle Programme und Dialoge.
pub fn leerzustand((x, y, w, h): Lage, was: Zeichen, titel: &str, satz: &str, knopf: bool) -> i32 {
    let f = farben();
    let satz = satzzeilen(satz, w);
    let mehr = 18 * (satz.len() as i32 - 1);
    let hoch = 98 + mehr + if knopf { 58 } else { 0 };
    let o = y + (h - hoch) / 2;
    sys::malen(|z| {
        let cx = x + w / 2;
        z_schleier(z, (cx - 24, o, 48, 48), 24, f.fuellung);
        z_zeichen(z, cx, o + 24, 24, was, f.text2);
        z_mitte(z, x, o + 66, w, Schrift::Titel, titel, f.text);
        for (i, s) in satz.iter().enumerate() {
            z_mitte(z, x, o + 88 + 18 * i as i32, w, Schrift::Klein, s, f.text2);
        }
    });
    o + 112 + mehr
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
    z_schalter_weg(z, f, x, cy, i32::from(an) * 1000);
}

/// … unterwegs von 0 (aus) nach 1000 (an).
fn z_schalter_weg(z: &mut Zeichner<'_>, f: &Farben, x: i32, cy: i32, t: i32) {
    let an = t >= 500;
    let l = (x, cy - 14, 50, 28);
    if thema::oldschool() {
        return z_knopf(z, f, l, if an { Art::Haupt } else { Art::Normal }, None, if an { kern::sprache::t("on", "an") } else { kern::sprache::t("off", "aus") });
    }
    if t < 1000 {
        z_schleier(z, l, 14, f.bahn);
    }
    if t > 0 {
        z_schleier(z, l, 14, (akzent(), t * 256 / 1000));
    }
    z_perle(z, (x + 3 + 16 * t / 1000, cy - 11, 28, 22), 11, (f.knauf, 256));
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

/// Was an ihm zwischen zwei Stellungen anders wird: x und Breite, mit dem
/// Schatten des Griffs.
pub fn regler_teil(x: i32, w: i32, von: i32, nach: i32) -> (i32, i32) {
    let links = |t: i32| x + (w - GRIFF) * t.clamp(0, 1000) / 1000;
    let ab = links(von.min(nach)) - 6;
    (ab, links(von.max(nach)) + GRIFF + 6 - ab)
}

/// Ein Bild des Fensters aus mehreren Teilen: Es beginnt mit dem ersten und
/// endet mit diesem Wert. (Ein eigenes Paar `sys::neuzeichnen` je Teil wartete
/// jedes Mal, bis der vorige auf dem Schirm ist: halbe Bildrate.)
#[derive(Default)]
pub struct Bild(bool);

impl Bild {
    /// Gleich wird ein Teil gezeichnet; der Rest bleibt stehen.
    pub fn beginnen(&mut self) {
        if !core::mem::replace(&mut self.0, true) {
            sys::neuzeichnen(3);
        }
    }
    /// Nur in den `flaechen` zeichnen, auf frischem Grund des Fensters;
    /// `malen` malt je Fläche alles.
    pub fn erneuern(&mut self, flaechen: &[Lage], mut malen: impl FnMut()) {
        self.beginnen();
        for &l in flaechen {
            sys::malbereich(Some(l));
            grund(l);
            malen();
        }
        sys::malbereich(None);
    }
}

impl Drop for Bild {
    fn drop(&mut self) {
        if self.0 {
            sys::neuzeichnen(2);
        }
    }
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
pub fn z_bildlauf(z: &mut Zeichner<'_>, f: &Farben, l: Lage, n: i32, sichtbar: i32, erste: i32) {
    if let Some(g) = rollflaeche::griff(l, n, sichtbar, erste) {
        z_griff(z, f, g);
    }
}

fn z_griff(z: &mut Zeichner<'_>, f: &Farben, g: Lage) {
    z.rollt = true;
    z_schleier(z, g, g.2 / 2, (f.text, rollflaeche::GRIFF_DECKUNG));
}

/// Eintrag der Seitenleiste.
pub struct Seite<'a> {
    pub was: Zeichen,
    pub name: &'a str,
}

/// Seitenleiste (Glas im Glas) mit wenigen Einträgen (viele:
/// [`Rollleiste`]). In `aus` kommt ihre Lage; der Platz dafür muss schon
/// belegt sein (`Vec::with_capacity(eintraege.len())`): hier, im
/// Kern-Abschnitt, läge er im System-Heap.
pub fn z_seitenleiste(z: &mut Zeichner<'_>, l: Lage, eintraege: &[Seite<'_>], gewaehlt: usize, aus: &mut Vec<(usize, Lage)>) {
    let (x, y, w, _) = l;
    z_seitenglas(z, l);
    for (i, e) in eintraege.iter().enumerate() {
        let zy = y + 5 + i as i32 * SEITE_ZEILE;
        z_seite(z, (x, zy, w), e, i == gewaehlt);
        if aus.len() < aus.capacity() {
            aus.push((i, (x + 5, zy, w - 10, SEITE_ZEILE)));
        }
    }
}

/// Glas einer Seitenleiste; ohne Glas eine Karte wie alle anderen.
pub fn z_seitenglas(z: &mut Zeichner<'_>, l: Lage) {
    let f = farben();
    let k = kern::glas::desktop();
    if k.is_none() || thema::klarheit(&f.seite).is_none() {
        z_karte(z, f, l);
    } else {
        let schirm = (z.schirm.0 + z.ox, z.schirm.1 + z.oy);
        z_glas(z, l, 16, &f.seite, k.as_deref(), schirm, false);
    }
}

/// Der Grund hinter dem Teil `teil` einer Glasfläche `l` (Ecken 16 rund), die
/// gleich darüber kommt: Zu sehen ist er nur an ihren Ecken, überall sonst
/// wäre es das teure Glas noch einmal.
pub fn eckengrund((x, y, w, h): Lage, teil: Lage) {
    let r = 16;
    for (x, y) in [(x, y), (x + w - r, y), (x, y + h - r), (x + w - r, y + h - r)] {
        let (a, b) = (x.max(teil.0), y.max(teil.1));
        let ecke = (a, b, (x + r).min(teil.0 + teil.2) - a, (y + r).min(teil.1 + teil.3) - b);
        if ecke.2 > 0 && ecke.3 > 0 {
            grund(ecke);
        }
    }
}

/// Teil `teil` der Glaskarte `l` samt dem Grund dahinter, etwa für eine Liste,
/// die darin rollt.
pub fn seitengrund(l: Lage, teil: Lage) {
    // (ohne Glas ist die Karte nur ein Schleier)
    if kern::glas::desktop().is_some() && thema::klarheit(&farben().seite).is_some() {
        eckengrund(l, teil);
    } else {
        grund(teil);
    }
    sys::malbereich(Some(teil));
    sys::malen(|z| z_seitenglas(z, l));
    sys::malbereich(None);
}

/// Farbe der Kachel hinter dem Zeichen eines Eintrags: Man findet die Seite
/// an der Farbe, bevor man liest.
fn kachelfarbe(was: Zeichen) -> u32 {
    match was {
        Zeichen::Info | Zeichen::Schloss => 0x4A5468,
        Zeichen::Palette => 0xA550D8,
        Zeichen::Sonne => 0xF08300,
        Zeichen::Lautsprecher => 0xF0325A,
        Zeichen::AkkuRahmen => 0x2CB350,
        Zeichen::Uhr => 0x119DBB,
        Zeichen::Welt => 0x5B57D8,
        Zeichen::Sd => 0xA07A50,
        Zeichen::Aktualisieren => 0x0BA387,
        Zeichen::Tastatur | Zeichen::Papierkorb => 0x7A8496,
        _ => 0x1878F5,
    }
}

/// Ein Eintrag mit Oberkante `zy` in der Seitenleiste (x, Breite `w`).
fn z_seite(z: &mut Zeichner<'_>, (x, zy, w): (i32, i32, i32), e: &Seite<'_>, gewaehlt: bool) {
    let f = farben();
    if gewaehlt {
        z_auswahl(z, (x + 5, zy, w - 10, SEITE_ZEILE));
    }
    let cy = zy + SEITE_ZEILE / 2;
    z_schleier(z, (x + 12, cy - 14, 28, 28), 8, (kachelfarbe(e.was), 256));
    z_zeichen(z, x + 26, cy, 20, e.was, 0xFFFFFF);
    let stil = if gewaehlt { Stil::TextFett } else { Stil::Text };
    z_text(z, x + 49, cy, w - 56, if glatt::breite(stil, e.name) <= w - 56 { stil } else { Stil::Klein }, e.name, f.text);
}

/// H6: Seitenleiste in `l` mit Bildlauf: zuerst das Glas ganz
/// ([`Rollleiste::zeichnen`]), beim Rollen nur die Einträge.
pub struct Rollleiste<'a> {
    pub l: Lage,
    pub eintraege: &'a [Seite<'a>],
    pub gewaehlt: usize,
    /// Kennung des ersten Eintrags
    pub basis: u32,
}

impl Rollleiste<'_> {
    /// `ziele`: Die Einträge sind auch Knöpfe.
    fn bild<R>(&self, ziele: bool, f: impl FnOnce(&Rollbild<'_>, &mut dyn FnMut(&Teil)) -> R) -> R {
        let (x, y, w, h) = self.l;
        let n = self.eintraege.len();
        let glas = |teil: Lage| seitengrund(self.l, teil);
        let r = Rollbild::neu((x + 2, y + 4, w - 4, h - 8), n as i32 * SEITE_ZEILE + 2);
        // Rollt sie, endet die Auswahl vor dem Griff
        let rollbar = r.s.inhalt > h - 8;
        let breit = w - if rollbar { 8 } else { 0 };
        let r = r.nr(1, 0).zeilen(1, SEITE_ZEILE);
        let r = if rollbar {
            r.leiste((x + w - 8, y + 8, 5, h - 16), 8).leiste_alt(
                (x + w - 8, y + 8, 5, h - 16),
                thema::akzent(),
            )
        } else {
            r
        }.grund(&glas);
        f(&r, &mut |teil| {
            for (i, zy) in teil.zeilen_ab(1, n, SEITE_ZEILE) {
                sys::malen(|z| z_seite(z, (x, zy, breit), &self.eintraege[i], i == self.gewaehlt));
                if ziele {
                    teil.ziel(self.basis + i as u32, (x + 5, zy, w - 10, SEITE_ZEILE));
                }
            }
        })
    }
    pub fn zeichnen(&self, lauf: &mut Bildlauf) {
        let oben = self.bild(true, |r, _| r.lage(lauf));
        let stand = stand(self.eintraege.iter().map(|e| (e.was as u32, e.name)), oben as u32);
        // Steht sie vom letzten Mal noch da, ändern sich höchstens zwei
        // Zeilen: Das Glas ganz zu rechnen ist mit das Teuerste einer Seite
        if let Some(davor) = sys::wie_vorher(self.l, stand, self.gewaehlt as u32) {
            return self.nachfuehren(oben, davor as usize);
        }
        sys::malen(|z| z_seitenglas(z, self.l));
        self.bild(true, |r, malen| r.zeichnen(lauf, malen));
    }

    /// Alles wie vorher bis auf die beiden Zeilen, zwischen denen die Auswahl
    /// gewechselt hat.
    fn nachfuehren(&self, oben: i32, davor: usize) {
        /// so weit reicht der Schatten der Auswahl über ihre Zeile
        const RAND: i32 = 6;
        let (x, y, w, h) = self.l;
        let ende = y + h;
        let n = self.eintraege.len();
        let neu = [davor.min(self.gewaehlt), davor.max(self.gewaehlt)];
        self.bild(false, |r, malen| {
            let sicht = r.s.l;
            let mut ab = y;
            for i in neu.into_iter().filter(|&i| davor != self.gewaehlt && i < n) {
                let von = (1 + i as i32 * SEITE_ZEILE - RAND).max(oben).max(oben + ab - sicht.1);
                let bis = (1 + (i as i32 + 1) * SEITE_ZEILE + RAND).min(oben + sicht.3);
                if von < bis {
                    let teil = Teil { oben, von, bis, sicht };
                    if teil.y(von) > ab {
                        sys::uebernehmen((x, ab, w, teil.y(von) - ab));
                    }
                    ab = teil.y(bis);
                    // neben der Sicht steht ein Strich Glas
                    [(x, sicht.0 - x), (sicht.0 + sicht.2, x + w - sicht.0 - sicht.2)].into_iter().for_each(|(x, b)| sys::uebernehmen((x, teil.y(von), b, bis - von)));
                    r.streifen_neu(&teil, (teil.sicht.0, teil.y(teil.von), teil.sicht.2, teil.bis - teil.von), malen);
                }
            }
            if ab < ende {
                sys::uebernehmen((x, ab, w, ende - ab));
            }
            rollflaeche::anmelden(r.s, oben);
        });
        for (i, _) in self.eintraege.iter().enumerate() {
            let (sx, sy, sw, sh) = (x + 2, y + 4, w - 4, h - 8);
            ziel_in(self.basis + i as u32, (x + 5, sy + 1 + i as i32 * SEITE_ZEILE - oben, w - 10, SEITE_ZEILE), (sx, sy, sw, sh));
        }
    }
    pub fn auftraege(&self, lauf: &mut Bildlauf) -> bool {
        self.bild(true, |r, malen| r.auftraege(lauf, malen))
    }
    pub fn schieben(&self, s: i32, lauf: &mut Bildlauf) {
        self.bild(true, |r, malen| r.schieben(s, lauf, malen));
    }
}

/// Kurzer Wert für [`sys::wie_vorher`]: was in einem Stück steht.
pub fn stand<'a>(eintraege: impl IntoIterator<Item = (u32, &'a str)>, dazu: u32) -> u32 {
    let mut h = 0x811C_9DC5u32;
    let mut rein = |b: u32| h = (h ^ b).wrapping_mul(0x0100_0193);
    rein(dazu);
    for (zahl, name) in eintraege {
        rein(zahl);
        name.bytes().for_each(|b| rein(b.into()));
        rein(0x100);
    }
    h
}

/// Höhe eines Eintrags der Seitenleiste.
pub const SEITE_ZEILE: i32 = 40;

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

/// Teil des Arbeitsbereichs mit dem Glas des Fensters füllen (Neuzeichnen),
/// wenn es dort nicht noch vom leeren Fenster steht.
#[track_caller]
pub fn grund(l: Lage) {
    if !sys::grund_steht(l) {
        sys::malen(|z| kern::fenster::grund_malen(z, l, Grundart::Grund));
    }
}

/// [`grund`] mitten in [`sys::malen`].
pub fn z_grund(z: &mut Zeichner<'_>, l: Lage) {
    let (x, y) = (l.0 + z.ox, l.1 + z.oy);
    if !z.beruehrt.schnitt(kern::grafik::Clip { x0: x, y0: y, x1: x + l.2, y1: y + l.3 }).leer() || !sys::grund_steht(l) {
        kern::fenster::grund_malen(z, l, Grundart::Grund);
    }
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
    schalter_zeile_in(id, l, t, i32::from(an) * 1000, linie, UEBERALL);
}

/// Der Schalter von [`schalter_zeile`] ist angetippt: Sein Knauf gleitet
/// hinüber, danach zeichnet das Programm neu.
pub fn schalter_gleiten((x, y, w, h): Lage, an: bool) {
    let x = x + w - 50;
    gleiten((x - 2, y + h / 2 - 16, 54, 34), i32::from(!an), i32::from(an), &|s| {
        sys::malen(|z| z_schalter_weg(z, farben(), x, y + h / 2, s));
    });
}

/// Was in `l` liegt, gleitet von Feld `von` auf Feld `nach`; `malen` bekommt
/// die Stelle in Tausendsteln.
fn gleiten(l: Lage, von: i32, nach: i32, malen: &dyn Fn(i32)) {
    if !thema::oldschool() {
        einrasten(von * 1000, nach * 1000, &mut |s| Bild::default().erneuern(&[l], || malen(s)));
    }
}

/// Sicht ohne Grenzen (für die Funktionen mit `…_in`).
pub const UEBERALL: Lage = (-10_000, -10_000, 20_000, 20_000);

/// Wie [`schalter_zeile`], antippbar nur in der Sicht `sicht`; `an` von 0
/// (aus) bis 1000 (an).
pub fn schalter_zeile_in(id: u32, (x, y, w, h): Lage, t: &str, an: i32, linie: bool, sicht: Lage) {
    let f = farben();
    if thema::oldschool() {
        let l = (x, y + 2, w, h - 5);
        sys::malen(|z| alt_schalter(z, l, t, an >= 500));
        return ziel_in(id, l, sicht);
    }
    sys::malen(|z| {
        let cy = y + h / 2;
        z_text(z, x, cy, w - 64, Stil::Text, t, f.text);
        z_schalter_weg(z, f, x + w - 50, cy, an);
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

/// Höhe aller Reiter (im Stil „KolibriOS“ hat jedes Programm seine alte).
pub const REITER_H: i32 = 44;

/// Lage einer Schiene mit Reitern: [`REITER_H`] hoch, höhere um ihre Mitte
/// gekürzt.
pub fn reiter_lage(l: Lage) -> Lage {
    if thema::oldschool() { l } else { (l.0, l.1 + ((l.3 - REITER_H) / 2).max(0), l.2, REITER_H) }
}

/// Kanten der Felder in einer Schiene von `w` Punkten: gleich breit; wird es
/// einem Namen darin eng (`rand` um den Text), bekommen alle gleich viel Luft.
fn reiter_kanten(w: i32, texte: &[&str], rand: i32) -> Vec<i32> {
    let n = texte.len().max(1) as i32;
    let mut kanten: Vec<i32> = (0..=n).map(|i| w * i / n).collect();
    let breiten: Vec<i32> = texte.iter().map(|t| glatt::breite(Stil::TextFett, t)).collect();
    let luft = w - breiten.iter().sum::<i32>();
    if luft >= 8 * n && breiten.iter().any(|b| b + rand > w / n) {
        let mut vor = 0;
        for (i, b) in breiten.iter().enumerate() {
            vor += b;
            kanten[i + 1] = vor + luft * (i as i32 + 1) / n;
        }
    }
    kanten
}

/// Luft neben dem Text in einem Feld von `w` Punkten: Ein gekürzter Name klebt
/// sonst an den runden Enden und am Nachbarn.
fn reiter_rand(w: i32, stil: Stil, t: &str) -> i32 {
    if glatt::breite(stil, t) > w - 4 { 8 } else { 2 }
}

/// Reiter: Felder in einer Schiene ([`reiter_lage`]); Kennungen ab `id`.
pub fn reiter(id: u32, l: Lage, texte: &[&str], gewaehlt: usize) {
    reiter_in(id, reiter_lage(l), texte, Some(gewaehlt as i32 * 1000), true, UEBERALL);
}

/// In [`reiter`] ist ein anderes Feld angetippt: Die Auswahl gleitet hinüber,
/// danach zeichnet das Programm neu.
pub fn reiter_gleiten(id: u32, l: Lage, texte: &[&str], von: usize, nach: usize) {
    let l = reiter_lage(l);
    gleiten(l, von as i32, nach as i32, &|s| {
        sys::knoepfe_weg(l);
        reiter_in(id, l, texte, Some(s), true, UEBERALL);
    });
}

/// Wie [`reiter`]; `gewaehlt` in Tausendsteln (dazwischen: unterwegs), None =
/// keiner, `aktiv` false = blass und nicht antippbar.
pub fn reiter_in(id: u32, l: Lage, texte: &[&str], gewaehlt: Option<i32>, aktiv: bool, sicht: Lage) {
    let f = farben();
    let (x, y, w, h) = l;
    let alt = thema::oldschool();
    // (dort einzelne Knöpfe nebeneinander, 4 dazwischen und 5 Rand um den Text)
    let kanten = if alt { reiter_kanten(w + 4, texte, 14) } else { reiter_kanten(w - 6, texte, 16) };
    let feld = |i: i32| {
        let (a, b) = (kanten[i as usize], kanten[i as usize + 1]);
        if alt {
            return (x + a, y, b - a - 4, h);
        }
        (x + 3 + a, y + 3, b - a, h - 6)
    };
    let gewaehlt = gewaehlt.filter(|s| (0..texte.len() as i32 * 1000).contains(s));
    let ist = |i: usize| gewaehlt.is_some_and(|s| (s + 500) / 1000 == i as i32);
    sys::malen(|z| {
        if alt {
            for (i, t) in texte.iter().enumerate() {
                let art = match (ist(i), aktiv) {
                    (true, true) => Art::Haupt,
                    (false, true) => Art::Normal,
                    _ => Art::Aus,
                };
                z_knopf(z, f, feld(i as i32), art, None, t);
            }
            return;
        }
        z_schleier(z, l, h / 2, f.fuellung);
        if let Some(s) = gewaehlt {
            let (a, b) = (feld(s / 1000), feld((s + 999) / 1000));
            let dazwischen = |a: i32, b: i32| a + (b - a) * (s % 1000) / 1000;
            z_perle(z, (dazwischen(a.0, b.0), a.1, dazwischen(a.2, b.2), a.3), a.3 / 2, match (f.dunkel, aktiv) {
                (true, true) => (0xFFFFFF, 52),
                (false, true) => (0xFFFFFF, 225),
                (dunkel, false) => (0xFFFFFF, if dunkel { 20 } else { 90 }),
            });
        }
        for (i, t) in texte.iter().enumerate() {
            let k = feld(i as i32);
            let an = ist(i);
            let stil = if glatt::breite(Stil::TextFett, t) + 8 <= k.2 { if an { Stil::TextFett } else { Stil::Text } } else { Stil::Klein };
            let rand = reiter_rand(k.2, stil, t);
            z_mitte(z, k.0 + rand, k.1 + k.3 / 2, k.2 - 2 * rand, stil, t, if !aktiv { f.text3 } else if an { f.text } else { thema::text_schiene(f) });
        }
    });
    for i in 0..if aktiv { texte.len() } else { 0 } {
        let k = feld(i as i32);
        if !alt {
            // die ganze Schiene trifft (40 statt 34 hoch); es leuchtet
            // trotzdem nur das Feld auf, das danach darüber kommt
            ziel_teil(OHNE_LEUCHTEN | id + i as u32, (k.0, y, k.2, h), sicht);
        }
        ziel_in(id + i as u32, k, sicht);
    }
}

/// Feld des Reiters `i` in der Schiene `l` (nicht im Stil „KolibriOS“).
pub fn reiter_feld((x, y, w, h): Lage, texte: &[&str], i: usize) -> Lage {
    let k = reiter_kanten(w - 6, texte, 16);
    (x + 3 + k[i], y + 3, k[i + 1] - k[i], h - 6)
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

    /// [`Zug::schritt`], wenn die Lage des Drückens bekannt ist
    /// (`sys::druck_lage_holen`): Ist der Finger schon wieder weg, gilt sie.
    /// (Wo er jetzt ist, tippte er vielleicht schon ein zweites Mal.)
    pub fn schritt_ab(&mut self, tasten: u32, druck: Option<(i32, i32)>) -> Zugbild {
        match druck.filter(|_| tasten & 1 == 0) {
            Some(p) => self.schritt_bei(tasten, p),
            None => self.schritt(tasten),
        }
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

/// Losgelassen gleitet ein Regler das letzte Stück auf seine Stufe: Seit `t0`
/// (`sys::zeit_ns`) ist er von `von` nach `nach` unterwegs; wo er im nächsten
/// Bild steht.
pub fn rastet(t0: u64, von: i32, nach: i32) -> i32 {
    const DAUER_NS: u64 = 100_000_000;
    let rest = (1.0 - sys::bild_zeit().saturating_sub(t0) as f32 / DAUER_NS as f32).max(0.0);
    let rest = if kern::fenster::BEWEGUNG.load(core::sync::atomic::Ordering::Relaxed) { rest * rest } else { 0.0 };
    nach - ((nach - von) as f32 * rest).round() as i32
}

/// Den ganzen Weg von [`rastet`] zeichnen, je Bild des Displays eine Stelle.
pub fn einrasten(von: i32, nach: i32, malen: &mut dyn FnMut(i32)) {
    // (die Bewegung ist die Antwort auf den Tipp: Der graue Knopf läge schief
    // über dem, was da gleitet)
    sys::leuchten_weg();
    let (t0, mut da) = (sys::zeit_ns(), von);
    while da != nach {
        let hier = rastet(t0, von, nach);
        if core::mem::replace(&mut da, hier) != hier {
            malen(hier);
        }
        sys::warten_bild();
    }
}

/// Hinweis oder Meldung am unteren Rand: Zeichen, Text, Farbe je nach Art.
pub fn meldung(l: Lage, t: &str, gut: bool) {
    let f = farben();
    if t.is_empty() {
        return;
    }
    // (die Pixelschrift des Stils „KolibriOS“ behält drei Punkte)
    let t = &if thema::oldschool() { t.to_string() } else { t.replace("...", "…") };
    let (x, y, w, h) = l;
    sys::malen(|z| {
        let (was, farbe) = if gut { (Zeichen::Info, akzent_text()) } else { (Zeichen::Warnung, f.orange) };
        if thema::oldschool() {
            z_text(z, x + 4, y + h / 2, w - 8, Stil::Text, t, if gut { farbe } else if f.dunkel { 0xFF8A80 } else { f.rot });
            return;
        }
        z_schleier(z, l, 12, (farbe, if f.dunkel { 44 } else { 26 }));
        z_zeichen(z, x + 18, y + h / 2, 16, was, farbe);
        // (ein langer Satz auf zwei Zeilen: Sein Ende sagt oft, was los ist)
        let (a, b) = if h < 32 { (t.as_str(), "") } else { zwei_zeilen(Stil::Klein, t, w - 42) };
        let d = if b.is_empty() { 0 } else { 8 };
        z_text(z, x + 32, y + h / 2 - d, w - 42, Stil::Klein, a, f.text);
        z_text(z, x + 32, y + h / 2 + d, w - 42, Stil::Klein, b, f.text);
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
        let neu = oben.clamp(0, rollflaeche::hoechstens(inhalt, sicht));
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

/// Was hinter etwas Bewegtem steht: einmal gemalt und gemerkt, danach für jedes
/// Bild nur noch eingesetzt (Glas zu rechnen dauert länger als die Bewegung
/// darauf). Zeichnet sich das Fenster ganz neu: [`Hinten::weg`].
#[derive(Default)]
pub struct Hinten {
    l: Lage,
    /// Gerätepunkte von `l`, und ob sie schon stimmen
    px: Vec<u16>,
    da: bool,
}

impl Hinten {
    pub fn weg(&mut self) {
        self.da = false;
    }
    pub fn da(&self) -> bool {
        self.da
    }
    /// Es geht um die Fläche `l`. Vor [`sys::malen`] rufen: Darin belegter
    /// Speicher gehörte dem System und bliebe am Board nach dem Programm
    /// liegen.
    pub fn platz(&mut self, l: Lage, mass: Mass) {
        if self.l == l && !self.px.is_empty() {
            return;
        }
        (self.l, self.px, self.da) = (l, Vec::new(), false);
        let n = ((mass.laenge(l.2) + 1) * (mass.laenge(l.3) + 1)) as usize;
        self.px = punkte(n).unwrap_or_default();
    }
    /// Die Fläche so füllen, wie `malen` es zeichnet (in einem
    /// [`Zeichner::nur`] nur den Teil davon; das erste Mal ganz).
    pub fn setzen(&mut self, z: &mut Zeichner<'_>, malen: impl FnOnce(&mut Zeichner<'_>)) {
        let (l, neu) = (self.l, !self.da);
        if neu {
            z.nur(l, malen);
        }
        z.geraet(|g, m| {
            let (x, y, b, h) = m.kasten(l.0, l.1, l.2, l.3);
            // (ohne Platz: jedes Mal neu gemalt)
            if self.px.len() < (b * h) as usize {
                return;
            }
            self.da = true;
            let von = (g.clip.y0 - g.oy - y).max(0) as usize;
            let bis = (g.clip.y1 - g.oy - y).max(0) as usize;
            for (j, zeile) in (y..).zip(self.px.chunks_exact_mut(b.max(1) as usize)).take(bis.min(h as usize)).skip(von) {
                if neu {
                    g.zeile_lesen(x, j, zeile);
                } else {
                    g.zeile565(x, j, zeile);
                }
            }
        });
    }
}

/// Platz für `n` Bildpunkte, wenn das Programm ihn hat (und etwas übrig
/// behält). Erst fragen: Eine Belegung, die nicht geht, beendet es.
pub fn punkte(n: usize) -> Option<Vec<u16>> {
    sys::programm_passt_am_stueck(2 * n + 48 * 1024).then(|| vec![0; n])
}

/// Was unter Bewegtem liegt (Karten und Steine im Flug): gelesen, bevor es
/// darüber gezeichnet wird, und vor dem nächsten Bild zurückgesetzt. So
/// entsteht der Grund mit allem, was darauf steht, nicht für jedes Bild neu.
pub struct Darunter {
    /// Kasten in Gerätepunkten und wo seine Punkte beginnen
    teile: Vec<(Lage, usize)>,
    px: Vec<u16>,
}

impl Darunter {
    /// Platz für `n` Stücke zu höchstens `b` × `h` Punkten (vor
    /// [`sys::malen`], siehe [`Hinten::platz`]).
    pub fn neu(n: usize, (b, h): (i32, i32), mass: Mass) -> Darunter {
        Darunter { teile: Vec::with_capacity(n), px: vec![0; n * ((mass.laenge(b) + 1) * (mass.laenge(h) + 1)) as usize] }
    }
    /// Alles Bewegte weg: Es steht wieder da, was vorher dort war.
    pub fn zurueck(&mut self, z: &mut Zeichner<'_>) {
        z.geraet(|g, _| {
            for ((x, y, b, h), ab) in self.teile.drain(..).rev() {
                for (j, zeile) in (y..y + h).zip(self.px[ab..].chunks_exact(b.max(1) as usize)) {
                    g.zeile565(x, j, zeile);
                }
            }
        });
    }
    /// `malen` zeichnet innerhalb von `l`, um `weg` Gerätepunkte versetzt.
    pub fn malen(&mut self, z: &mut Zeichner<'_>, l: Lage, weg: (i32, i32), malen: impl FnOnce(&mut Zeichner<'_>)) {
        let ab = self.teile.last().map_or(0, |((_, _, b, h), ab)| ab + (b * h) as usize);
        z.geraet(|g, m| {
            let (x, y, b, h) = m.kasten(l.0, l.1, l.2, l.3);
            let (x, y) = (x + weg.0, y + weg.1);
            for (j, zeile) in (y..y + h).zip(self.px[ab..].chunks_exact_mut(b.max(1) as usize)) {
                g.zeile_lesen(x, j, zeile);
            }
            self.teile.push(((x, y, b, h), ab));
        });
        z.versetzt(weg, malen);
    }
}

/// Wo etwas auf dem Weg von `von` nach `nach` gerade ist, wenn es `anteil`
/// (0–1) davon hinter sich hat: Gerätepunkte ab `nach`, für
/// [`Darunter::malen`].
pub fn unterwegs(von: (i32, i32), nach: (i32, i32), anteil: f32) -> (i32, i32) {
    let rest = (1.0 - anteil) * kern::mass::display().faktor();
    (((von.0 - nach.0) as f32 * rest).round() as i32, ((von.1 - nach.1) as f32 * rest).round() as i32)
}

/// Weiche Kanten eines Bildlaufs: Was oben oder unten weitergeht, läuft dort
/// aus, statt mitten in der Zeile abgeschnitten zu sein. Erst den Grund malen,
/// dann [`Kanten::merken`], dann den Inhalt, dann [`Kanten::malen`].
pub struct Kanten {
    l: Lage,
    /// Grund der beiden Streifen (leer: dort ist der Inhalt zu Ende)
    grund: [Option<Puffer>; 2],
    /// so viele Punkte des Inhalts sind darüber und darunter verborgen
    rest: [i32; 2],
}


impl Kanten {
    /// Für die Sicht `l` auf `inhalt` Punkte ab `oben`; belegt den Platz (vor
    /// [`sys::malen`] rufen).
    pub fn neu(l: Lage, oben: i32, inhalt: i32) -> Kanten {
        let rest = [oben, inhalt - oben - l.3];
        let platz = rollflaeche::kanten_da(l.2, l.3);
        Kanten { l, grund: rest.map(|r| (platz && r > 0).then(|| Puffer::fuer_display(l.2 as usize, KANTE as usize, 0))), rest }
    }
    /// Obere Kante des Streifens `i`.
    fn oben(&self, i: usize) -> i32 {
        if i == 0 { self.l.1 } else { self.l.1 + self.l.3 - KANTE }
    }
    pub fn z_merken(&mut self, z: &mut Zeichner<'_>) {
        for i in 0..2 {
            let y = self.oben(i);
            if let Some(p) = &mut self.grund[i] {
                z.lesen_in(self.l.0, y, p);
            }
        }
    }
    pub fn z_malen(&self, z: &mut Zeichner<'_>) {
        for (i, grund) in self.grund.iter().enumerate() {
            let Some(p) = grund else { continue };
            let (b, n) = (p.gw(), p.gh() as i32);
            z.geraet(|g, l| {
                let (x, y) = (l.x(self.l.0), l.y(self.oben(i)));
                for (v, px) in (0..n).zip(p.px.chunks_exact(b.max(1))) {
                    // Gerätepunkte von der Kante nach innen
                    let d = if i == 0 { v } else { n - 1 - v };
                    g.zeile_mischen(x, y + v, px, rollflaeche::kante_anteil(d, n, self.rest[i]));
                }
            });
        }
    }
    fn noetig(&self) -> bool {
        self.grund.iter().any(|g| g.is_some())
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

/// H6: Eine Liste oder Seite, die der Kern mit der Bildrate des Displays rollt
/// ([`kern::rollflaeche`]). Das Programm liefert nur eine Funktion, die einen
/// Teil des Inhalts zeichnet ([`Teil`]); Grund, weiche Kanten, Leiste und
/// der Lauf selbst sind hier.
#[derive(Clone, Copy)]
pub struct Rollbild<'a> {
    s: rollflaeche::Sicht,
    grund: Option<&'a dyn Fn(Lage)>,
}

impl<'a> Rollbild<'a> {
    /// Die Sicht `sicht` auf einen Inhalt, der `inhalt` Punkte hoch ist.
    pub fn neu(sicht: Lage, inhalt: i32) -> Rollbild<'a> {
        let s = rollflaeche::Sicht { nr: 0, seite: 0, l: sicht, inhalt, zeilen: (0, 0), grenzen: rollflaeche::Grenzen::KEINE, leiste: (0, 0, 0, 0), leiste_rand: 0, leiste_alt: None, eigener_grund: false, kanten: true, deckend: None };
        Rollbild { s, grund: None }
    }
    /// Welche im Fenster (0 = die Hauptsache) und was sie gerade zeigt
    /// ([`rollflaeche::Sicht`]).
    pub fn nr(mut self, nr: u32, seite: u32) -> Self {
        (self.s.nr, self.s.seite) = (nr, seite);
        self
    }
    /// Zeilen gleicher Höhe `h`, die erste beginnt bei `ab`.
    pub fn zeilen(mut self, ab: i32, h: i32) -> Self {
        self.s.zeilen = (ab, h);
        self
    }
    /// Zeilen verschiedener Höhe: ihre Oberkanten im Inhalt.
    pub fn grenzen(mut self, oben: impl IntoIterator<Item = i32>) -> Self {
        oben.into_iter().for_each(|y| self.s.grenzen.dazu(y));
        self
    }
    /// Bildlaufleiste, neben der Sicht oder darin; `rand` zählt sie zu Sicht
    /// und Inhalt dazu.
    pub fn leiste(mut self, l: Lage, rand: i32) -> Self {
        (self.s.leiste, self.s.leiste_rand) = (l, rand);
        self
    }
    /// Eckige Leiste im Stil „KolibriOS“.
    pub fn leiste_alt(mut self, l: Lage, farbe: u32) -> Self {
        (self.s.leiste, self.s.leiste_alt) = (l, Some(thema::umrechnen(farbe, sys::farbwelt())));
        self
    }
    /// Unter dem Inhalt liegt nicht das Glas des Fensters, sondern was `g`
    /// zeichnet (für jede Stelle dasselbe, egal in wie vielen Teilen).
    pub fn grund(mut self, g: &'a dyn Fn(Lage)) -> Self {
        (self.grund, self.s.eigener_grund) = (Some(g), true);
        self
    }
    /// Mit weichen Kanten (die Vorgabe)?
    pub fn kanten(mut self, ja: bool) -> Self {
        self.s.kanten = ja;
        self
    }
    fn kanten_merken(&self, oben: i32) -> Kanten {
        if self.s.kanten { Kanten::merken(self.s.l, oben, self.s.inhalt) } else { Kanten::merken(self.s.l, 0, 0) }
    }
    pub fn sicht(&self) -> Lage {
        self.s.l
    }
    pub fn inhalt(&self) -> i32 {
        self.s.inhalt
    }
    /// Was gerade zu sehen ist (von, bis im Inhalt), auch mitten im Rollen.
    pub fn sichtbar(&self, lauf: &Bildlauf) -> (i32, i32) {
        let oben = rollflaeche::versatz(self.s.nr).unwrap_or(lauf.oben);
        (oben, oben + self.s.l.3)
    }
}

/// Karte unter einer Liste, für [`Rollbild::grund`].
pub fn karte_grund(karte: Lage) -> impl Fn(Lage) {
    move |l| {
        grund(l);
        sys::malbereich(Some(l));
        sys::malen(|z| z_karte(z, farben(), karte));
        sys::malbereich(None);
    }
}

/// Was gerade zu zeichnen ist: die Punkte `von..bis` des Inhalts, der bei
/// `oben` beginnt. Mehr zu zeichnen schadet nicht (es wird beschnitten),
/// kostet aber Zeit.
#[derive(Clone, Copy, Debug)]
pub struct Teil {
    pub oben: i32,
    pub von: i32,
    pub bis: i32,
    pub sicht: Lage,
}

impl Teil {
    /// Alles, für Seiten ohne Bildlauf.
    pub const GANZ: Teil = Teil { oben: 0, von: 0, bis: 4096, sicht: (0, 0, 4096, 4096) };

    /// Wo der Punkt `c` des Inhalts im Arbeitsbereich liegt.
    pub fn y(&self, c: i32) -> i32 {
        self.sicht.1 + c - self.oben
    }
    /// Ist von den Punkten `c..c + h` etwas zu zeichnen?
    pub fn trifft(&self, c: i32, h: i32) -> bool {
        c < self.bis && c + h > self.von
    }
    /// Zeilen der Höhe `zh`, von denen etwas zu zeichnen ist: (Index, y im
    /// Arbeitsbereich). `ab`: Dort im Inhalt beginnt die erste.
    pub fn zeilen_ab(&self, ab: i32, n: usize, zh: i32) -> impl Iterator<Item = (usize, i32)> + use<> {
        let erste = (self.von - ab).div_euclid(zh).max(0);
        let bis = (self.bis - ab + zh - 1).div_euclid(zh).clamp(0, n as i32);
        let y = self.y(ab);
        (erste..bis).map(move |i| (i as usize, y + i * zh))
    }
    pub fn zeilen(&self, n: usize, zh: i32) -> impl Iterator<Item = (usize, i32)> + use<> {
        self.zeilen_ab(0, n, zh)
    }
    /// Dasselbe für eine Zeile bei `y` im Arbeitsbereich.
    pub fn zeigt(&self, y: i32, h: i32) -> bool {
        self.trifft(y - self.y(0), h)
    }
    /// Knopf im Inhalt, auf die Sicht beschnitten.
    pub fn ziel(&self, id: u32, l: Lage) {
        ziel_in(id, l, self.sicht);
    }
}

impl Rollbild<'_> {
    /// Sicht und Leiste ohne Inhalt.
    fn grund_malen(&self) {
        let (l, (x, y, w, h)) = (self.s.leiste, self.s.l);
        let (x1, y1) = ((x + w).max(l.0 + l.2), (y + h).max(l.1 + l.3));
        let (x0, y0) = (x.min(l.0), y.min(l.1));
        let g = |l: Lage| self.grund.map_or_else(|| grund(l), |g| g(l));
        if l.2 > 0 && (x0, y0, x1, y1) != (x, y, x + w, y + h) {
            if self.grund.is_some() {
                return g((x0, y0, x1 - x0, y1 - y0));
            }
            grund(l);
        }
        g(self.s.l);
    }

    /// Wo der Inhalt beim nächsten Zeichnen liegt.
    fn lage(&self, lauf: &mut Bildlauf) -> i32 {
        let (h, inhalt) = (self.s.l.3, self.s.inhalt);
        lauf.setzen(lauf.oben, inhalt, h);
        lauf.oben = rollflaeche::lage(self.s.nr, self.s.seite, lauf.oben);
        lauf.setzen(lauf.oben, inhalt, h);
        lauf.oben
    }

    /// Die Sicht samt Knöpfen zeichnen, zwischen `sys::neuzeichnen` 1 und 2.
    /// Der Grund steht schon da ([`seite`]).
    pub fn zeichnen(&self, lauf: &mut Bildlauf, malen: &mut dyn FnMut(&Teil)) {
        let (sicht, h, inhalt) = (self.s.l, self.s.l.3, self.s.inhalt);
        let oben = self.lage(lauf);
        let kanten = self.kanten_merken(oben);
        sys::malbereich(Some(sicht));
        malen(&Teil { oben, von: oben, bis: (oben + h).min(inhalt.max(oben)), sicht });
        sys::malbereich(None);
        self.rand_malen(&kanten, oben);
        rollflaeche::anmelden(self.s, oben);
    }

    /// Weiche Kanten und Griff der Leiste.
    fn rand_malen(&self, kanten: &Kanten, oben: i32) {
        let griff = self.s.griff(oben);
        if kanten.noetig() || griff.is_some() {
            sys::malen(|z| {
                kanten.z_malen(z);
                match (griff, self.s.leiste_alt) {
                    (Some(g), Some(c)) => z.rechteck(g.0, g.1, g.2, g.3, c),
                    (Some(g), None) => z_griff(z, farben(), g),
                    _ => {}
                }
            });
        }
    }

    /// Nur die Sicht neu, an der Lage von `lauf`, auf frischem Grund.
    pub fn neu_zeichnen(&self, lauf: &mut Bildlauf, malen: &mut dyn FnMut(&Teil)) {
        sys::neuzeichnen(3);
        sys::knoepfe_weg(self.s.l);
        self.grund_malen();
        self.zeichnen(lauf, malen);
        sys::neuzeichnen(2);
    }

    /// Bei jedem Ereignis 6: zeichnen, was der Kern zum Rollen braucht.
    /// true = der Inhalt liegt jetzt anderswo (und ist gezeichnet).
    pub fn rollen(&self, lauf: &mut Bildlauf, malen: &mut dyn FnMut(&Teil)) -> bool {
        let vorher = lauf.oben;
        self.auftraege(lauf, malen);
        // Rad, Schritte des Autopiloten, kein Platz: wie früher am Stück
        self.schieben(sys::rollen().1, lauf, malen);
        lauf.oben != vorher
    }

    /// Um `s` Punkte rollen und neu zeichnen, wie vor H6.
    pub fn schieben(&self, s: i32, lauf: &mut Bildlauf, malen: &mut dyn FnMut(&Teil)) {
        if s != 0 && lauf.schieben(s, self.s.inhalt, self.s.l.3) {
            self.neu_zeichnen(lauf, malen);
        }
    }

    /// Nur, was der Kern will (Fenster mit mehreren Sichten: danach selbst
    /// `sys::rollen` verteilen); true = der Inhalt liegt jetzt anderswo.
    pub fn auftraege(&self, lauf: &mut Bildlauf, malen: &mut dyn FnMut(&Teil)) -> bool {
        use rollflaeche::Auftrag;
        let vorher = lauf.oben;
        loop {
            match rollflaeche::auftrag(self.s.nr) {
                Auftrag::Nichts => return lauf.oben != vorher,
                Auftrag::Grund => self.grund_malen(),
                Auftrag::Streifen(s) => malen(&Teil { oben: s.oben, von: s.von, bis: s.bis.min(self.s.inhalt), sicht: self.s.l }),
                Auftrag::Stand(o) => lauf.oben = o,
                Auftrag::Neu(o) => {
                    lauf.oben = o;
                    self.neu_zeichnen(lauf, malen);
                }
            }
        }
    }

    /// Ein Finger liegt darauf und rollt vielleicht gleich. Wer jetzt malt,
    /// hält das Bild unter ihm an.
    pub fn gefasst(&self) -> bool {
        rollflaeche::gefasst(self.s.nr).is_some()
    }

    /// Punkte `von..bis` des Inhalts sehen anders aus: nur sie neu zeichnen,
    /// auch mitten im Rollen.
    pub fn erneuern(&self, lauf: &Bildlauf, zeilen: (i32, i32), malen: &mut dyn FnMut(&Teil)) {
        self.erneuern_teil(lauf, zeilen, (self.s.l.0, self.s.l.2), malen);
    }

    /// … und davon nur `b` Punkte ab `x`.
    pub fn erneuern_teil(&self, lauf: &Bildlauf, (von, bis): (i32, i32), (x, b): (i32, i32), malen: &mut dyn FnMut(&Teil)) {
        // (rollt es, liegt der Inhalt schon anderswo als in `lauf`, und auch
        // was gleich ins Bild kommt, ist schon gezeichnet)
        if rollflaeche::erneuern(self.s.nr, von, bis) {
            return;
        }
        let (oben, sicht) = (lauf.oben, self.s.l);
        let (von, bis) = (von.max(oben), bis.min(oben + sicht.3));
        if von >= bis {
            return;
        }
        let teil = Teil { oben, von, bis, sicht };
        sys::neuzeichnen(3);
        let band = (x, teil.y(von), b, bis - von);
        sys::knoepfe_weg(band);
        self.streifen_neu(&teil, band, malen);
        rollflaeche::anmelden(self.s, oben);
        sys::neuzeichnen(2);
    }

    /// Nur `band` im Streifen `teil` der Sicht, auf frischem Grund.
    fn streifen_neu(&self, teil: &Teil, band: Lage, malen: &mut dyn FnMut(&Teil)) {
        match self.grund {
            Some(g) => g(band),
            None => grund(band),
        }
        let kanten = self.kanten_merken(teil.oben);
        sys::malbereich(Some(band));
        malen(teil);
        // (die Leiste kann in der Sicht stehen; daneben bleibt sie, wie sie ist)
        self.rand_malen(&kanten, teil.oben);
        sys::malbereich(None);
    }
}

/// Knopf einer Listenzeile, auf die Sicht `l` beschnitten (halb sichtbare
/// Zeilen lassen sich antippen, aber nicht ausserhalb der Liste).
pub fn ziel_in(id: u32, l: Lage, sicht: Lage) {
    ziel_teil(id, l, sicht);
}

/// Kennzeichen für [`ziel`]: leuchtet unter dem Finger nicht auf.
pub const OHNE_LEUCHTEN: u32 = 0x2000_0000;

fn ziel_teil(id: u32, (x, y, w, h): Lage, (sx, sy, sw, sh): Lage) {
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
    fn langer_satz_auf_zwei_zeilen() {
        let satz = "Schicke MP3-, AAC-, WAV-, MIDI- oder Ogg-Dateien von Handy oder PC in den Ordner „Musik“.";
        let b = glatt::breite(Schrift::Klein, satz);
        assert_eq!(satzzeilen(satz, b), [satz]);
        let z = satzzeilen(satz, b - 1);
        assert_eq!((z.len(), z.join(" ").as_str()), (2, satz));
        assert!(z.iter().all(|s| glatt::breite(Schrift::Klein, s) > b / 3), "{z:?}");
        assert!(satzzeilen(satz, b / 3).iter().all(|s| glatt::breite(Schrift::Klein, s) <= b / 3));
    }

    #[test]
    fn reiter_teilen_die_luft() {
        let b = |t: &str| glatt::breite(Stil::TextFett, t);
        // kurze Namen: gleich breite Felder
        assert_eq!(reiter_kanten(300, &["Tag", "Nacht", "Auto"], 16), [0, 100, 200, 300]);
        // ein langer: überall gleich viel Luft, zusammen genau die Schiene
        let texte = ["Info", "Ping", "Devices", "Ports", "Speed"];
        let k = reiter_kanten(326, &texte, 16);
        let luft: Vec<i32> = texte.iter().enumerate().map(|(i, t)| k[i + 1] - k[i] - b(t)).collect();
        assert_eq!((k[0], k[5]), (0, 326));
        assert!(luft.iter().all(|l| (l - luft[0]).abs() <= 1), "{luft:?}");
        // im Stil „KolibriOS“ (Knöpfe, 4 dazwischen, 5 Rand um den Text) auch
        assert!(336 / 5 - 4 < b("Devices") + 10);
        let k = reiter_kanten(336, &texte, 14);
        assert!(texte.iter().enumerate().all(|(i, t)| k[i + 1] - k[i] - 4 >= b(t) + 10), "{k:?}");
        // gar kein Platz: gleich breit, der Text wird kleiner
        assert_eq!(reiter_kanten(60, &texte, 16), [0, 12, 24, 36, 48, 60]);
        // was gekürzt wird, hält Abstand; was gerade passt, bleibt ganz
        let name = "Tagesschau";
        let ganz = glatt::breite(Stil::Klein, name) + 4;
        assert_eq!([ganz, ganz - 1].map(|w| reiter_rand(w, Stil::Klein, name)), [2, 8]);
    }

    #[test]
    fn seitenleiste_ohne_glas_ist_eine_karte() {
        let bild = |karte: bool| {
            let mut p = kern::grafik::Puffer::neu(60, 60, 0x808080);
            let (mut z, l) = (Zeichner::neu(&mut p), (5, 5, 50, 50));
            if karte { z_karte(&mut z, farben(), l) } else { z_seitenglas(&mut z, l) }
            p.px
        };
        assert!(kern::glas::desktop().is_none());
        assert!(bild(false) == bild(true));
    }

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
            k.z_merken(&mut Zeichner::neu(&mut p));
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
