//! Z109: Galerie des Bildbetrachters – alle Bilder aus den üblichen Ordnern
//! als Vorschau, die neusten zuerst. Ein Tipp öffnet ein Bild, dort führt der
//! Knopf mit den vier Kacheln zurück.
//!
//! Ein eigener Faden sucht die Bilder und lädt die Vorschau, zuerst die
//! sichtbaren: Das Rollen wartet nie auf ein Bild (`kleinbild.rs`). Im Stil
//! „KolibriOS“ gibt es stattdessen wie früher den Dateidialog.

use crate::fotorahmen;
use crate::shell::LEISTE_H;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::{datei, sys};
use std::sync::{Arc, Mutex, MutexGuard};

/// Kachel, Abstand, Kacheln je Reihe.
const KB: i32 = 146;
const KH: i32 = 98;
const L: i32 = 8;
const SPALTEN: usize = 4;
const RUND: i32 = 12;
/// Überschrift eines Abschnitts.
const TITEL_H: i32 = 34;
const X0: i32 = 11;
/// Breite des Arbeitsbereichs.
const B: i32 = 630;

const K_DATEI: u32 = 2;
/// Bild `i`: K_BILD + i
pub const K_BILD: u32 = 100;

/// Bildpunkte eines Vorschaubilds.
const N: usize = (KB * KH) as usize;
/// So viele Vorschaubilder bleiben im Speicher (je 28 KB), und so viele,
/// während ein Bild offen ist.
const HALTEN: usize = 48;
const HALTEN_KNAPP: usize = 16;
/// So viel bleibt dem Programm beim Laden frei.
const RESERVE: u64 = 1536 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Klein {
    Offen,
    /// Platz im [`Speicher`]
    Da(usize),
    /// keine Vorschau, aber ein Bild (zu gross für den freien Speicher)
    Ohne,
    Kaputt,
}

/// Vorschaubilder am Stück: Einzeln belegt zerstückelten sie den Speicher
/// des Programms, und für das offene Bild fehlte ein grosser Block.
struct Speicher {
    px: Vec<u16>,
    /// welches Bild auf welchem Platz liegt
    wem: Vec<Option<usize>>,
}

impl Speicher {
    /// So viele Plätze wie möglich, höchstens `n`; die Bilder bleiben.
    fn wachsen(&mut self, n: usize) {
        let mehr = n.saturating_sub(self.wem.len());
        if mehr > 0 && self.px.try_reserve_exact(mehr * N).is_ok() {
            self.px.resize((self.wem.len() + mehr) * N, 0);
            self.wem.resize(self.wem.len() + mehr, None);
        }
    }
    fn platz(&self, i: usize) -> &[u16] {
        &self.px[i * N..][..N]
    }
}

/// Was der ladende Faden und die Galerie gemeinsam haben.
#[derive(Default)]
struct Gemeinsam {
    /// gefundene Bilder und Abschnitte (Name, Anzahl)
    gefunden: Option<Gefunden>,
    /// der Reihe nach zu laden
    wunsch: Vec<usize>,
    /// (Bild, Vorschau); sonst: es ist ein Bild, nur ohne Vorschau
    fertig: Vec<(usize, Result<Vec<u16>, bool>)>,
    /// ein Bild ist offen: Speicher und Rechenzeit gehören ihm
    pause: bool,
    /// der Faden lädt gerade
    arbeitet: bool,
    ende: bool,
}

type Gefunden = (Arc<Vec<String>>, Vec<(&'static str, usize)>);

/// Ein Streifen des Inhalts: Überschrift oder Reihe von Kacheln.
enum Streifen {
    Titel(&'static str, usize),
    Reihe(std::ops::Range<usize>),
}

impl Streifen {
    fn hoehe(&self) -> i32 {
        match self {
            Streifen::Titel(..) => TITEL_H,
            Streifen::Reihe(_) => KH + L,
        }
    }
}

pub struct Galerie {
    /// `None`: sucht noch
    pfade: Option<Arc<Vec<String>>>,
    klein: Vec<Klein>,
    speicher: Speicher,
    /// (Oberkante, Streifen)
    inhalt: Vec<(i32, Streifen)>,
    hoehe: i32,
    lauf: Bildlauf,
    g: Arc<Mutex<Gemeinsam>>,
}

fn sperre(g: &Mutex<Gemeinsam>) -> MutexGuard<'_, Gemeinsam> {
    g.lock().unwrap_or_else(|e| e.into_inner())
}

/// Name des Abschnitts für einen Ordner aus [`fotorahmen::ORDNER`] bzw. den
/// Bildschirmfotos.
fn abschnitt(ordner: &str) -> &'static str {
    match ordner.rsplit('/').next().unwrap_or("") {
        "DCIM" => t("Camera", "Kamera"),
        "Screenshots" => t("Screenshots", "Bildschirmfotos"),
        "Zeichnungen" => t("Drawings", "Zeichnungen"),
        _ => t("Photos", "Fotos"),
    }
}

/// Alle Bilder, je Abschnitt das neuste zuerst.
fn suchen() -> Gefunden {
    let mut v: Vec<(&str, Vec<((u16, u8, u8), String)>)> = Vec::new();
    for o in fotorahmen::ORDNER.into_iter().chain(["/sd0/1/Screenshots", "/rd/1/Screenshots"]) {
        let neu = fotorahmen::bilder_in(o);
        if neu.is_empty() {
            continue;
        }
        let name = abschnitt(o);
        match v.iter_mut().find(|a| a.0 == name) {
            Some(a) => a.1.extend(neu),
            None => v.push((name, neu)),
        }
    }
    let namen = v.iter().map(|a| (a.0, a.1.len())).collect();
    let mut pfade = Vec::with_capacity(v.iter().map(|a| a.1.len()).sum());
    for (_, mut b) in v {
        b.sort_by_cached_key(|(d, p)| core::cmp::Reverse((*d, p.to_lowercase())));
        pfade.extend(b.into_iter().map(|b| b.1));
    }
    (Arc::new(pfade), namen)
}

impl Galerie {
    pub fn neu() -> Galerie {
        let mut speicher = Speicher { px: Vec::new(), wem: Vec::new() };
        speicher.wachsen(HALTEN);
        let g = Galerie { pfade: None, klein: Vec::new(), speicher, inhalt: Vec::new(), hoehe: 0, lauf: Bildlauf::default(), g: Arc::default() };
        let gem = g.g.clone();
        if sys::faden(96, Box::new(move || lader(&gem))) < 0 {
            sys::debug_text("Galerie: kein Faden für die Vorschaubilder");
            sperre(&g.g).gefunden = Some(suchen());
        }
        g
    }

    /// Dateien sind weg: von vorn suchen (die Vorschau gilt je Stelle), an
    /// derselben Stelle weiter.
    pub fn neu_suchen(self) -> Galerie {
        let oben = self.lauf.oben;
        drop(self);
        let mut g = Galerie::neu();
        for _ in 0..200 {
            if g.gefunden() {
                break;
            }
            sys::warten(1);
        }
        g.lauf.setzen(oben, g.hoehe, Self::sicht().3);
        g
    }

    /// Ergebnis der Suche übernehmen; true: ist eben gekommen.
    fn gefunden(&mut self) -> bool {
        let Some((pfade, namen)) = sperre(&self.g).gefunden.take() else { return false };
        let (mut y, mut von) = (4, 0);
        for (name, n) in namen {
            self.inhalt.push((y, Streifen::Titel(name, n)));
            y += TITEL_H;
            for a in (von..von + n).step_by(SPALTEN) {
                self.inhalt.push((y, Streifen::Reihe(a..(a + SPALTEN).min(von + n))));
                y += KH + L;
            }
            von += n;
        }
        self.hoehe = y;
        self.klein = vec![Klein::Offen; pfade.len()];
        self.pfade = Some(pfade);
        true
    }

    /// Bereich der Kacheln im Arbeitsbereich.
    fn sicht() -> Lage {
        let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
        (0, 0, B, 360 - LEISTE_H - skin - 5)
    }

    /// Lage des Bilds `i` der Reihe bei `y`.
    fn lage(&self, reihe: &std::ops::Range<usize>, i: usize, y: i32) -> Lage {
        (X0 + (i - reihe.start) as i32 * (KB + L), y - self.lauf.oben, KB, KH)
    }

    fn sichtbar(&self) -> impl Iterator<Item = &(i32, Streifen)> {
        let (oben, h) = (self.lauf.oben, Self::sicht().3);
        self.inhalt.iter().filter(move |(y, s)| y + s.hoehe() > oben && *y < oben + h)
    }

    fn malen(&mut self) {
        let f = ui::farben();
        let sicht = Self::sicht();
        self.lauf.setzen(self.lauf.oben, self.hoehe, sicht.3);
        self.wuenschen();
        let mut kanten = ui::Kanten::neu(sicht, self.lauf.oben, self.hoehe);
        // Texte vorher: beim Malen nichts belegen
        let streifen: Vec<_> = self
            .sichtbar()
            .map(|(y, s)| (*y, s, if let Streifen::Titel(_, n) = s { n.to_string() } else { String::new() }))
            .collect();
        sys::malbereich(Some(sicht));
        sys::malen(|z| {
            kern::fenster::grund_malen(z, sicht, kern::thema::Grundart::Grund);
            kanten.z_merken(z);
            for (y, s, zahl) in &streifen {
                match s {
                    Streifen::Titel(name, _) => {
                        let cy = y - self.lauf.oben + 17;
                        let b = ui::z_text(z, X0 + 2, cy, 400, Schrift::TextFett, name, f.text);
                        ui::z_text(z, X0 + 2 + b + 8, cy, 100, Schrift::Text, zahl, f.text2);
                    }
                    Streifen::Reihe(r) => {
                        for i in r.clone() {
                            let l = self.lage(r, i, *y);
                            match self.klein[i] {
                                Klein::Da(p) => z.bild_rund(l.0, l.1, KB, self.speicher.platz(p), RUND),
                                k => {
                                    ui::z_schleier(z, l, RUND, f.fuellung);
                                    let was = if k == Klein::Kaputt { Zeichen::Warnung } else { Zeichen::Bild };
                                    ui::z_zeichen(z, l.0 + KB / 2, l.1 + KH / 2, 24, was, f.text3);
                                }
                            }
                        }
                    }
                }
            }
            kanten.z_malen(z);
            ui::z_bildlauf(z, f, (B - 7, 6, 4, sicht.3 - 12), self.hoehe, sicht.3, self.lauf.oben);
            // liegt über dem Bildlauf, immer an derselben Stelle
            if self.lauf.oben < TITEL_H {
                ui::z_knopf(z, f, self.knopf_lage(), Art::Normal, Some(Zeichen::Ordner), t("Open file", "Datei öffnen"));
            }
        });
        sys::malbereich(None);
    }

    /// „Datei öffnen“ rechts in der ersten Überschrift.
    fn knopf_lage(&self) -> Lage {
        (B - 11 - 132, 2 - self.lauf.oben, 132, 32)
    }

    fn ziele(&self) {
        let sicht = Self::sicht();
        for (y, s) in self.sichtbar() {
            if let Streifen::Reihe(r) = s {
                for i in r.clone() {
                    ui::ziel_in(K_BILD + i as u32, self.lage(r, i, *y), sicht);
                }
            }
        }
        if self.lauf.oben < TITEL_H {
            ui::ziel_in(K_DATEI, self.knopf_lage(), sicht);
        }
    }

    fn zeichnen(&mut self) {
        let titel = t("Pictures", "Bilder");
        sys::neuzeichnen(1);
        sys::fenster(639, (360 - LEISTE_H - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xF4F4F4), 0, Some(titel));
        sys::titel(titel);
        match &self.pfade {
            None => {
                ui::seite();
                let (f, m) = (ui::farben(), Self::sicht().3 / 2 - 12);
                sys::malen(|z| ui::z_mitte(z, 20, m, B - 40, Schrift::Text, t("Looking for pictures …", "Suche Bilder …"), f.text2));
            }
            Some(p) if p.is_empty() => self.leer(),
            _ => {
                self.malen();
                self.ziele();
            }
        }
        sys::neuzeichnen(2);
    }

    fn leer(&self) {
        let f = ui::farben();
        ui::seite();
        let m = Self::sicht().3 / 2 - 16;
        let karte = datei::speicherplatz("/sd0/1").is_some();
        let satz = if karte { t("Put photos into the folder “Fotos” on the SD card.", "Lege Fotos in den Ordner „Fotos“ der SD-Karte.") } else { t("Screenshots, drawings and photos on an SD card appear here.", "Hier erscheinen Bildschirmfotos, Zeichnungen und Fotos einer SD-Karte.") };
        sys::malen(|z| {
            ui::z_schleier(z, (B / 2 - 24, m - 74, 48, 48), 24, f.fuellung);
            ui::z_zeichen(z, B / 2, m - 50, 24, Zeichen::Bild, f.text2);
            ui::z_mitte(z, 20, m - 8, B - 40, Schrift::Titel, t("No pictures yet", "Noch keine Bilder"), f.text);
            ui::z_mitte(z, 20, m + 14, B - 40, Schrift::Klein, satz, f.text2);
        });
        ui::knopf_mit(K_DATEI, (B / 2 - 88, m + 38, 176, 42), Art::Haupt, Some(Zeichen::Ordner), t("Open file", "Datei öffnen"));
    }

    /// Dem Faden sagen, was fehlt: das Sichtbare, dann die nächste Reihe.
    fn wuenschen(&mut self) {
        let (oben, h) = (self.lauf.oben, Self::sicht().3);
        let mut w: Vec<usize> = Vec::new();
        for (y, s) in &self.inhalt {
            if let Streifen::Reihe(r) = s
                && y + KH > oben
                && *y < oben + h + 2 * (KH + L)
            {
                w.extend(r.clone().filter(|&i| self.klein[i] == Klein::Offen));
            }
        }
        sperre(&self.g).wunsch = w;
    }

    fn laedt(&self) -> bool {
        self.pfade.is_none() || !sperre(&self.g).wunsch.is_empty()
    }

    /// Bilder, die gerade zu sehen sind.
    fn zu_sehen(&self) -> Vec<usize> {
        self.sichtbar().filter_map(|(_, s)| if let Streifen::Reihe(r) = s { Some(r.clone()) } else { None }).flatten().collect()
    }

    /// Fertige Vorschaubilder übernehmen; true: eines davon ist zu sehen.
    fn abholen(&mut self) -> bool {
        let neu = core::mem::take(&mut sperre(&self.g).fertig);
        if neu.is_empty() {
            return false;
        }
        let sicht = self.zu_sehen();
        let mitte = sicht.get(sicht.len() / 2).copied().unwrap_or(0);
        let mut da = false;
        for (i, p) in neu {
            da |= sicht.contains(&i);
            self.klein[i] = match p {
                Ok(p) => self.ablegen(i, &p, mitte),
                Err(true) => Klein::Ohne,
                Err(false) => Klein::Kaputt,
            };
        }
        da
    }

    /// Vorschau von Bild `i` ablegen: auf einen freien Platz, sonst dort, wo
    /// das Bild liegt, das am weitesten von `mitte` weg ist.
    fn ablegen(&mut self, i: usize, p: &[u16], mitte: usize) -> Klein {
        if let da @ Klein::Da(_) = self.klein[i] {
            return da;
        }
        let weg = |w: &Option<usize>| w.map_or(usize::MAX, |w| w.abs_diff(mitte));
        let Some(platz) = (0..self.speicher.wem.len()).max_by_key(|&k| weg(&self.speicher.wem[k])) else { return Klein::Ohne };
        if let Some(alt) = self.speicher.wem[platz].replace(i) {
            self.klein[alt] = Klein::Offen;
        }
        self.speicher.px[platz * N..][..N].copy_from_slice(p);
        Klein::Da(platz)
    }

    /// Vor dem Öffnen eines Bilds: nichts mehr laden, nur die Vorschau um das
    /// Sichtbare behalten.
    pub fn ruhen(&mut self) {
        sperre(&self.g).pause = true;
        // ein angefangenes Vorschaubild belegt Speicher; der Faden bricht es
        // beim nächsten Lesen ab
        for _ in 0..100 {
            if !sperre(&self.g).arbeitet {
                break;
            }
            sys::warten(1);
        }
        self.abholen();
        let sicht = self.zu_sehen();
        let mitte = sicht.get(sicht.len() / 2).copied().unwrap_or(0);
        let mut behalten: Vec<usize> = self.speicher.wem.iter().flatten().copied().collect();
        behalten.sort_by_key(|&i| i.abs_diff(mitte));
        behalten.truncate(HALTEN_KNAPP);
        // auf die vorderen Plätze: Was schon dort liegt, bleibt
        let vorn = |k: &Klein| matches!(k, Klein::Da(p) if *p < HALTEN_KNAPP);
        for k in 0..self.speicher.wem.len() {
            if let Some(i) = self.speicher.wem[k]
                && !behalten.contains(&i)
            {
                self.speicher.wem[k] = None;
                self.klein[i] = Klein::Offen;
            }
        }
        for i in behalten {
            let Klein::Da(von) = self.klein[i] else { continue };
            if vorn(&self.klein[i]) {
                continue;
            }
            self.speicher.wem[von] = None;
            self.klein[i] = if let Some(nach) = self.speicher.wem.iter().take(HALTEN_KNAPP).position(|w| w.is_none()) {
                self.speicher.px.copy_within(von * N..(von + 1) * N, nach * N);
                self.speicher.wem[nach] = Some(i);
                Klein::Da(nach)
            } else {
                Klein::Offen
            };
        }
        self.speicher.wem.truncate(HALTEN_KNAPP);
        self.speicher.px.truncate(HALTEN_KNAPP * N);
        self.speicher.px.shrink_to_fit();
    }

    /// Bild `i` in die Sicht holen (nach dem Blättern im Betrachter).
    pub fn zeigen(&mut self, i: usize) {
        let h = Self::sicht().3;
        if let Some((y, _)) = self.inhalt.iter().find(|(_, s)| matches!(s, Streifen::Reihe(r) if r.contains(&i))) {
            let oben = self.lauf.oben.clamp((y + KH + L - h).min(*y - L), *y - L);
            self.lauf.setzen(oben, self.hoehe, h);
        }
    }

    /// Alle Bilder in der Reihenfolge der Galerie.
    pub fn bilder(&self) -> Vec<String> {
        self.pfade.as_ref().map_or_else(Vec::new, |p| p.to_vec())
    }

    /// Bis ein Bild gewählt ist (`Err`: eine andere Datei) oder das Fenster
    /// zugeht (`None`).
    pub fn waehlen(&mut self) -> Option<Result<usize, String>> {
        self.speicher.wachsen(HALTEN);
        sperre(&self.g).pause = false;
        sys::maske(0x27);
        // meist sind die Bilder gefunden, bevor es etwas zu zeichnen gibt
        for _ in 0..12 {
            if self.pfade.is_some() || self.gefunden() {
                break;
            }
            sys::warten(1);
        }
        self.zeichnen();
        loop {
            match sys::warte_ereignis_max(if self.laedt() { 4 } else { 100 }) {
                1 => self.zeichnen(),
                2 => {
                    let c = sys::taste();
                    if c & 0xFF == 0 && (c >> 8) & 0xFF == 27 {
                        return None;
                    }
                }
                3 => match sys::knopf_id() >> 8 {
                    1 => return None,
                    K_DATEI => {
                        if let Some(p) = kolibri::dialog::datei_waehlen(kolibri::dialog::BILDER, (10, 10)) {
                            return Some(Err(p));
                        }
                        self.zeichnen();
                    }
                    id if id >= K_BILD && ((id - K_BILD) as usize) < self.klein.len() => return Some(Ok((id - K_BILD) as usize)),
                    _ => {}
                },
                6 => {
                    let s = sys::rollen().1;
                    if s != 0 && !self.klein.is_empty() && self.lauf.schieben(s, self.hoehe, Self::sicht().3) {
                        // sonst wünschte sie Fertiges noch einmal
                        self.abholen();
                        // (12.1 nähme auch die Knöpfe der Titelleiste weg)
                        sys::neuzeichnen(3);
                        sys::knoepfe_weg(Self::sicht());
                        self.malen();
                        sys::malbereich(Some(Self::sicht()));
                        self.ziele();
                        sys::malbereich(None);
                        sys::neuzeichnen(2);
                    }
                }
                _ => {}
            }
            if self.gefunden() {
                self.zeichnen();
            } else if self.abholen() {
                self.malen();
            }
        }
    }
}

/// Der Faden: Bilder suchen, dann laden, was die Galerie wünscht.
fn lader(g: &Mutex<Gemeinsam>) {
    let gefunden = suchen();
    let pfade = gefunden.0.clone();
    sperre(g).gefunden = Some(gefunden);
    loop {
        let naechstes = {
            let mut g = sperre(g);
            if g.ende {
                return;
            }
            let i = g.wunsch.first().copied().filter(|_| !g.pause);
            g.arbeitet = i.is_some();
            i
        };
        let Some(i) = naechstes else {
            sys::warten(4);
            continue;
        };
        let unterbrochen = core::cell::Cell::new(false);
        let halt = || {
            let g = sperre(g);
            unterbrochen.set(unterbrochen.get() || g.pause || g.ende);
            unterbrochen.get()
        };
        let p = crate::kleinbild::laden(&pfade[i], (KB, KH), RESERVE, &halt);
        let mut g = sperre(g);
        // unterbrochen: später noch einmal
        if !unterbrochen.get() {
            g.wunsch.retain(|&w| w != i);
            g.fertig.push((i, p));
        }
        g.arbeitet = false;
        drop(g);
        // der Galerie Zeit zum Zeichnen lassen
        sys::warten(1);
    }
}

/// Der ladende Faden hört mit der Galerie auf.
impl Drop for Galerie {
    fn drop(&mut self) {
        sperre(&self.g).ende = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reihe_passt_ins_fenster() {
        const { assert!(X0 + SPALTEN as i32 * (KB + L) - L <= B - 11 && N * 2 * HALTEN < 3 << 19 && HALTEN_KNAPP >= 3 * SPALTEN) };
    }
}
