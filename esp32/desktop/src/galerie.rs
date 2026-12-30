//! Z109: Galerie des Bildbetrachters – alle Bilder aus den üblichen Ordnern
//! als Vorschau, die neusten zuerst. Ein Tipp öffnet ein Bild, dort führt der
//! Knopf mit den vier Kacheln zurück.
//!
//! Ein eigener Faden sucht die Bilder und lädt die Vorschau, zuerst die
//! sichtbaren: Das Rollen wartet nie auf ein Bild (`kleinbild.rs`). Im Stil
//! „KolibriOS“ gibt es stattdessen wie früher den Dateidialog.

use kern::ordnen::Ordnen;
use crate::fotorahmen;
use crate::shell::LEISTE_H;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::{datei, sys};
use kern::schloss::{Mutex, MutexGuard};
use std::sync::Arc;

/// Kachel, Abstand, Kacheln je Reihe.
const KB: i32 = 146;
const KH: i32 = 98;
const L: i32 = 8;
const SPALTEN: usize = 4;
const RUND: i32 = 12;
/// Überschrift eines Abschnitts; in der ersten steht „Datei öffnen“.
const TITEL_H: i32 = 34;
const KOPF_H: i32 = 46;
const X0: i32 = 11;
/// Breite des Arbeitsbereichs.
const B: i32 = 630;

const K_DATEI: u32 = 2;
/// Bild `i`: K_BILD + i
pub const K_BILD: u32 = 100;

/// Gerätepunkte eines Vorschaubilds.
fn punkte() -> usize {
    (kern::mass::punkte(KB) * kern::mass::punkte(KH)) as usize
}
/// So viele Vorschaubilder bleiben höchstens im Speicher (am Waveshare je
/// 112 KB), und so viele, während ein Bild offen ist oder ein anderes Programm
/// vorn liegt.
const HALTEN: usize = 48;
const HALTEN_KNAPP: usize = 16;
/// Mehr als die wenigen nur, wenn daneben so viel frei bleibt (Datei und
/// ausgepacktes Bild).
const DANEBEN: usize = 3 << 20;
/// So lange (1/100 s) liegt ein anderes Programm vorn, ehe die Galerie Platz
/// hergibt.
const HINTEN: u32 = 50;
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
    /// (Fragt vorher: Scheitert eine grosse Belegung, endet das Programm.)
    fn wachsen(&mut self, n: usize) {
        let (da, frei) = (self.wem.len(), sys::programm_speicher_frei().unwrap_or(usize::MAX));
        let bytes = |m: usize| 2 * m * punkte();
        let geht = |&m: &usize| {
            let daneben = if da + m > HALTEN_KNAPP { DANEBEN } else { RESERVE as usize };
            bytes(m) + daneben <= frei && sys::programm_passt_am_stueck(bytes(da + m))
        };
        let mehr = (1..=n.saturating_sub(da)).rev().find(geht).unwrap_or(0);
        let n = punkte();
        if mehr > 0 && self.px.try_reserve_exact(mehr * n).is_ok() {
            self.px.resize((self.wem.len() + mehr) * n, 0);
            self.wem.resize(self.wem.len() + mehr, None);
        }
    }
    fn platz(&self, i: usize) -> &[u16] {
        let n = punkte();
        &self.px[i * n..][..n]
    }
}

/// Was der ladende Faden und die Galerie gemeinsam haben.
#[derive(Default)]
struct Gemeinsam {
    /// gefundene Bilder und Abschnitte (Name, Anzahl)
    gefunden: Option<Gefunden>,
    /// noch einmal suchen
    nochmal: bool,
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

type Gefunden = (Arc<Vec<String>>, Vec<(Abschnitt, usize)>);

/// Name eines Abschnitts, englisch und deutsch: Die Sprache kann wechseln,
/// während das Fenster offen ist.
type Abschnitt = (&'static str, &'static str);

/// Ein Streifen des Inhalts: Überschrift oder Reihe von Kacheln.
enum Streifen {
    /// Name, Zahl der Bilder, Höhe
    Titel(Abschnitt, usize, i32),
    Reihe(std::ops::Range<usize>),
}

impl Streifen {
    fn hoehe(&self) -> i32 {
        match self {
            Streifen::Titel(.., h) => *h,
            Streifen::Reihe(_) => KH + L,
        }
    }
}

pub struct Galerie {
    /// `None`: sucht noch
    pfade: Option<Arc<Vec<String>>>,
    klein: Vec<Klein>,
    speicher: Speicher,
    /// Bilder, die zu sehen sind oder gleich kommen: Ihre Vorschau weicht
    /// keiner anderen
    nah: std::ops::Range<usize>,
    /// seit wann (1/100 s) ein anderes Programm vorn liegt
    hinten: Option<u32>,
    /// (Oberkante, Streifen)
    inhalt: Vec<(i32, Streifen)>,
    hoehe: i32,
    lauf: Bildlauf,
    g: Arc<Mutex<Gemeinsam>>,
    frisch: crate::dateimanager::Frisch,
}

fn sperre(g: &Mutex<Gemeinsam>) -> MutexGuard<'_, Gemeinsam> {
    g.lock().unwrap_or_else(|e| e.into_inner())
}

/// Name des Abschnitts für einen Ordner aus [`fotorahmen::ORDNER`] bzw. den
/// Bildschirmfotos.
fn abschnitt(ordner: &str) -> Abschnitt {
    match ordner.rsplit('/').next().unwrap_or("") {
        "DCIM" => ("Camera", "Kamera"),
        "Screenshots" => ("Screenshots", "Bildschirmfotos"),
        "Zeichnungen" => ("Drawings", "Zeichnungen"),
        _ => ("Photos", "Fotos"),
    }
}

/// Alle Bilder, je Abschnitt das neuste zuerst.
fn suchen() -> Gefunden {
    let mut v: Vec<(Abschnitt, Vec<((u16, u8, u8), String)>)> = Vec::new();
    for o in fotorahmen::ORDNER.into_iter().chain(["/sd0/1/Screenshots", "/rd/1/Screenshots"]) {
        let neu = fotorahmen::bilder_in(o, true);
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
        b.ordnen_je(|(d, p)| core::cmp::Reverse((*d, kern::ordnen::namen(p))));
        pfade.extend(b.into_iter().map(|b| b.1));
    }
    (Arc::new(pfade), namen)
}

impl Galerie {
    pub fn neu() -> Galerie {
        let speicher = Speicher { px: Vec::new(), wem: Vec::new() };
        let mut g = Galerie { pfade: None, klein: Vec::new(), speicher, nah: 0..0, hinten: None, inhalt: Vec::new(), hoehe: 0, lauf: Bildlauf::default(), g: Arc::default(), frisch: Default::default() };
        g.frisch.gelesen();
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
        let (pfade, namen) = {
            let mut g = sperre(&self.g);
            let Some(neu) = g.gefunden.take() else { return false };
            // (die Nummern gelten nicht mehr)
            g.wunsch.clear();
            g.fertig.clear();
            neu
        };
        let (mut y, mut von) = (4, 0);
        self.inhalt.clear();
        for (name, n) in namen {
            let h = if self.inhalt.is_empty() { KOPF_H } else { TITEL_H };
            self.inhalt.push((y, Streifen::Titel(name, n, h)));
            y += h;
            for a in (von..von + n).step_by(SPALTEN) {
                self.inhalt.push((y, Streifen::Reihe(a..(a + SPALTEN).min(von + n))));
                y += KH + L;
            }
            von += n;
        }
        self.hoehe = y;
        self.klein = vec![Klein::Offen; pfade.len()];
        let alt = self.pfade.replace(pfade.clone()).unwrap_or_default();
        for (k, wem) in self.speicher.wem.iter_mut().enumerate() {
            // was noch da ist, behält seine Vorschau
            *wem = wem.and_then(|i| alt.get(i)).and_then(|p| pfade.iter().position(|q| q == p));
            if let Some(i) = *wem {
                self.klein[i] = Klein::Da(k);
            }
        }
        self.lauf.setzen(self.lauf.oben, self.hoehe, Self::sicht().3);
        self.platz_holen();
        true
    }

    /// Platz für die Vorschau aller Bilder, höchstens [`HALTEN`]. (Waveshare
    /// 30.12.: Er war immer für 48 da, 5,5 MB für vier Bilder; daneben endete
    /// jedes weitere Programm mit „Speicher voll“.)
    fn platz_holen(&mut self) {
        let n = if self.hinten.is_some() { HALTEN_KNAPP } else { HALTEN };
        self.speicher.wachsen(self.klein.len().min(n));
    }

    /// Liegt ein anderes Programm länger vorn, bekommt es den Platz der
    /// Bilder, die nicht zu sehen sind; danach kommen sie wieder.
    fn platz_teilen(&mut self) {
        if sys::vorn() {
            if self.hinten.take().is_some() {
                self.platz_holen();
                self.wuenschen();
            }
            return;
        }
        let jetzt = kern::zeit::hundertstel();
        let seit = *self.hinten.get_or_insert(jetzt);
        if self.speicher.wem.len() > HALTEN_KNAPP && jetzt.wrapping_sub(seit) >= HINTEN {
            self.schrumpfen();
            self.wuenschen();
        }
    }

    /// Bereich der Kacheln im Arbeitsbereich.
    fn sicht() -> Lage {
        let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
        (0, 0, B, kern::fenster::hoehe() - LEISTE_H - skin - 5)
    }

    /// Was gerade zu sehen ist (von, bis im Inhalt), auch mitten im Rollen.
    fn fenster(&self) -> (i32, i32) {
        self.rollbild().sichtbar(&self.lauf)
    }

    fn rollbild(&self) -> ui::Rollbild<'static> {
        let sicht = Self::sicht();
        ui::Rollbild::neu(sicht, self.hoehe).grenzen(self.inhalt.iter().map(|s| s.0)).leiste((B - 7, 6, 4, sicht.3 - 12), 0)
    }

    /// Alle Bilder als Rollfläche.
    fn mit_bildern<R>(&mut self, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
        let mut lauf = self.lauf;
        let e = f(&self.rollbild(), &mut lauf, &mut |teil| self.malen(teil));
        self.lauf = lauf;
        self.wuenschen();
        e
    }

    fn malen(&self, teil: &ui::Teil) {
        let f = ui::farben();
        for (c, s) in self.inhalt.iter().filter(|(c, s)| teil.trifft(*c, s.hoehe())) {
            let y = teil.y(*c);
            match s {
                Streifen::Titel(name, n, h) => {
                    // Text vorher: beim Malen nichts belegen
                    let (cy, zahl) = (y + if *h == KOPF_H { 20 } else { 17 }, n.to_string());
                    sys::malen(|z| {
                        let b = ui::z_text(z, X0 + 2, cy, 400, Schrift::TextFett, t(name.0, name.1), f.text);
                        ui::z_text(z, X0 + 2 + b + 8, cy, 100, Schrift::Text, &zahl, f.text2);
                    });
                }
                Streifen::Reihe(r) => {
                    let lage = |i: usize| (X0 + (i - r.start) as i32 * (KB + L), y, KB, KH);
                    sys::malen(|z| {
                        for i in r.clone() {
                            let l = lage(i);
                            match self.klein[i] {
                                Klein::Da(p) => z.bild_rund(l.0, l.1, KB, self.speicher.platz(p), RUND),
                                k => {
                                    ui::z_schleier(z, l, RUND, f.fuellung);
                                    let was = if k == Klein::Kaputt { Zeichen::Warnung } else { Zeichen::Bild };
                                    ui::z_zeichen(z, l.0 + KB / 2, l.1 + KH / 2, 24, was, f.text3);
                                }
                            }
                        }
                    });
                    r.clone().for_each(|i| teil.ziel(K_BILD + i as u32, lage(i)));
                }
            }
        }
        // „Datei öffnen“ rechts in der ersten Überschrift
        if teil.trifft(4, 40) {
            let l = (B - 11 - 136, teil.y(4), 136, 40);
            sys::malen(|z| ui::z_knopf(z, f, l, Art::Normal, Some(Zeichen::Ordner), t("Open file", "Datei öffnen")));
            teil.ziel(K_DATEI, l);
        }
    }

    fn leeres_fenster() {
        sys::fenster(639, (kern::fenster::hoehe() - LEISTE_H - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xF4F4F4), 0, Some(t("Pictures", "Bilder")));
    }

    fn zeichnen(&mut self) {
        let titel = t("Pictures", "Bilder");
        sys::neuzeichnen(1);
        Self::leeres_fenster();
        sys::titel(titel);
        match &self.pfade {
            None => {
                ui::seite();
                let (f, m) = (ui::farben(), Self::sicht().3 / 2 - 12);
                sys::malen(|z| ui::z_mitte(z, 20, m, B - 40, Schrift::Text, t("Looking for pictures...", "Suche Bilder..."), f.text2));
            }
            Some(p) if p.is_empty() => self.leer(),
            _ => {
                ui::seite();
                self.mit_bildern(|r, lauf, malen| r.zeichnen(lauf, malen));
            }
        }
        sys::neuzeichnen(2);
    }

    fn leer(&self) {
        ui::seite();
        let karte = datei::speicherplatz("/sd0/1").is_some();
        let satz = if karte { t("Put photos into the folder “Fotos” on the SD card.", "Lege Fotos in den Ordner „Fotos“ der SD-Karte.") } else { t("Screenshots, drawings and photos sent with “Wi-Fi files” appear here.", "Hier erscheinen Bildschirmfotos, Zeichnungen und Fotos, die über „WLAN-Dateien“ kommen.") };
        let l = (20, 0, B - 40, Self::sicht().3 - 16);
        let y = crate::netzwerk::leerzustand(l, Zeichen::Bild, t("No pictures yet", "Noch keine Bilder"), satz, true);
        crate::netzwerk::leerknopf(K_DATEI, l, y, None, t("Open file", "Datei öffnen"));
    }

    /// Dem Faden sagen, was fehlt: das Sichtbare, dann die nächsten
    /// Reihen (ein schneller Wisch läuft zwei Seiten weit).
    fn wuenschen(&mut self) {
        let (oben, unten) = self.fenster();
        let mut w: Vec<usize> = Vec::new();
        // (nie mehr, als Platz haben: Sonst verdrängten sie sich im Kreis)
        let mut plaetze = self.speicher.wem.len();
        let mut nah: Option<std::ops::Range<usize>> = None;
        for (y, s) in &self.inhalt {
            if let Streifen::Reihe(r) = s
                && y + KH > oben
                && *y < unten + 4 * (KH + L)
            {
                if plaetze < r.len() {
                    break;
                }
                plaetze -= r.len();
                nah = Some(nah.map_or(r.start, |n| n.start)..r.end);
                w.extend(r.clone().filter(|&i| self.klein[i] == Klein::Offen));
            }
        }
        self.nah = nah.unwrap_or(0..0);
        sperre(&self.g).wunsch = w;
    }

    fn laedt(&self) -> bool {
        self.pfade.is_none() || !sperre(&self.g).wunsch.is_empty()
    }

    /// Bilder, die gerade zu sehen sind.
    fn zu_sehen(&self) -> Vec<usize> {
        let (oben, unten) = self.fenster();
        let sichtbar = self.inhalt.iter().filter(|(y, s)| y + s.hoehe() > oben && *y < unten);
        sichtbar.filter_map(|(_, s)| if let Streifen::Reihe(r) = s { Some(r.clone()) } else { None }).flatten().collect()
    }

    /// Fertige Vorschaubilder übernehmen; liefert, welche es sind.
    fn abholen(&mut self) -> Vec<usize> {
        let neu = core::mem::take(&mut sperre(&self.g).fertig);
        if neu.is_empty() {
            return Vec::new();
        }
        let sicht = self.zu_sehen();
        let mitte = sicht.get(sicht.len() / 2).copied().unwrap_or(0);
        let mut da = Vec::with_capacity(neu.len());
        for (i, p) in neu {
            da.push(i);
            self.klein[i] = match p {
                Ok(p) => self.ablegen(i, &p, mitte),
                Err(true) => Klein::Ohne,
                Err(false) => Klein::Kaputt,
            };
        }
        da
    }

    /// Vorschau von Bild `i` ablegen: auf einen freien Platz, sonst dort, wo
    /// das Bild liegt, das am weitesten von `mitte` weg ist, zuerst eines, das
    /// nicht `nah` ist.
    fn ablegen(&mut self, i: usize, p: &[u16], mitte: usize) -> Klein {
        if let da @ Klein::Da(_) = self.klein[i] {
            return da;
        }
        let weg = |w: &Option<usize>| w.map_or(usize::MAX, |w| w.abs_diff(mitte) + if self.nah.contains(&w) { 0 } else { usize::MAX / 2 });
        let Some(platz) = (0..self.speicher.wem.len()).max_by_key(|&k| weg(&self.speicher.wem[k])) else { return Klein::Ohne };
        if !self.nah.contains(&i) && self.speicher.wem[platz].is_some_and(|w| self.nah.contains(&w)) {
            // (kam an, als schon weitergerollt war)
            return Klein::Offen;
        }
        if let Some(alt) = self.speicher.wem[platz].replace(i) {
            self.klein[alt] = Klein::Offen;
        }
        let n = punkte();
        self.speicher.px[platz * n..][..n].copy_from_slice(p);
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
        self.schrumpfen();
    }

    /// Nur die Vorschau um das Sichtbare behalten ([`HALTEN_KNAPP`]).
    fn schrumpfen(&mut self) {
        let sicht = self.zu_sehen();
        let mitte = sicht.get(sicht.len() / 2).copied().unwrap_or(0);
        let mut behalten: Vec<usize> = self.speicher.wem.iter().flatten().copied().collect();
        behalten.ordnen_je(|&i| i.abs_diff(mitte));
        behalten.truncate(HALTEN_KNAPP);
        // auf die vorderen Plätze: Was schon dort liegt, bleibt
        let n = punkte();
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
                self.speicher.px.copy_within(von * n..(von + 1) * n, nach * n);
                self.speicher.wem[nach] = Some(i);
                Klein::Da(nach)
            } else {
                Klein::Offen
            };
        }
        self.speicher.wem.truncate(HALTEN_KNAPP);
        self.speicher.px.truncate(HALTEN_KNAPP * n);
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
        self.hinten = None;
        self.platz_holen();
        sperre(&self.g).pause = false;
        sys::maske(0x27);
        sys::fenster_voraus(&Self::leeres_fenster);
        // meist sind die Bilder gefunden, bevor es etwas zu zeichnen gibt
        for _ in 0..12 {
            if self.pfade.is_some() || self.gefunden() {
                break;
            }
            sys::warten(1);
        }
        self.zeichnen();
        loop {
            // (gleich gibt sie Platz her: nicht erst nach einer Sekunde)
            let bald = self.hinten.is_some() && self.speicher.wem.len() > HALTEN_KNAPP;
            let e = sys::warte_ereignis_max(if self.laedt() { 4 } else if bald { 10 } else { 100 });
            self.platz_teilen();
            match e {
                1 => self.zeichnen(),
                2 => {
                    let c = sys::taste();
                    if c & 0xFF == 0 && (c >> 8) & 0xFF == 27 {
                        return None;
                    }
                }
                3 => match sys::knopf_id() {
                    // (rechte Taste: länger gehalten)
                    k if k & 2 != 0 && k >> 8 >= K_BILD => self.menue(((k >> 8) - K_BILD) as usize),
                    k if k >> 8 == 1 => return None,
                    k if k >> 8 == K_DATEI => {
                        if let Some(p) = kolibri::dialog::datei_waehlen(kolibri::dialog::BILDER, (10, 10)) {
                            return Some(Err(p));
                        }
                        self.zeichnen();
                    }
                    k if k >> 8 >= K_BILD && (((k >> 8) - K_BILD) as usize) < self.klein.len() => return Some(Ok(((k >> 8) - K_BILD) as usize)),
                    _ => {}
                },
                6 => {
                    if self.klein.is_empty() {
                        sys::rollen();
                    } else {
                        self.mit_bildern(|r, lauf, malen| r.rollen(lauf, malen));
                    }
                }
                _ => {}
            }
            if self.pfade.is_some() && self.frisch.veraltet() {
                // ein neues Bildschirmfoto, etwas über WLAN …
                self.frisch.gelesen();
                sperre(&self.g).nochmal = true;
            }
            if self.gefunden() {
                self.zeichnen();
            } else {
                // (jede Reihe einmal)
                let neu = self.abholen();
                let reihen = self.inhalt.iter().filter(|(_, s)| matches!(s, Streifen::Reihe(r) if neu.iter().any(|i| r.contains(i))));
                for y in reihen.map(|s| s.0).collect::<Vec<_>>() {
                    self.mit_bildern(|r, lauf, malen| r.erneuern(lauf, (y, y + KH), malen));
                }
            }
        }
    }
}

impl Galerie {
    /// Bild länger gehalten: dasselbe Menü wie im geöffneten Bild.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn menue(&mut self, i: usize) {
        let Some(pfad) = self.pfade.as_ref().and_then(|p| p.get(i)).cloned() else { return };
        let m = sys::maus(0);
        let satz = match crate::shell::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &[t("Set as wallpaper", "Als Hintergrund"), t("Delete", "Löschen")]) {
            Some(0) => {
                // (das Bild auszupacken braucht Platz)
                self.ruhen();
                let r = crate::shell::hintergrund_waehlen(&pfad, &mut || {});
                self.platz_holen();
                sperre(&self.g).pause = false;
                match r {
                    Ok(()) => return crate::notify::erledigt(t("Wallpaper changed", "Hintergrund geändert"), "einstellungen style"),
                    Err(f) if f.is_empty() => crate::dateimanager::ungespeichert().into(),
                    Err(f) => f,
                }
            }
            Some(_) => match crate::dateimanager::loeschen_fragen(&pfad, pfad.rsplit('/').next().unwrap_or(&pfad), false) {
                Some(Ok(satz)) => {
                    self.frisch.gelesen();
                    sperre(&self.g).nochmal = true;
                    satz
                }
                Some(Err(satz)) => return crate::notify::warnung(&satz, ""),
                None => return,
            },
            None => return,
        };
        crate::notify::erledigt(&satz, "");
    }
}

/// Der Faden: Bilder suchen, dann laden, was die Galerie wünscht.
fn lader(g: &Mutex<Gemeinsam>) {
    let mut pfade = Arc::default();
    let mut nochmal = true;
    let mut erste = true;
    loop {
        if nochmal {
            let neu = suchen();
            if core::mem::take(&mut erste) || neu.0 != pfade {
                pfade = neu.0.clone();
                sperre(g).gefunden = Some(neu);
            }
        }
        let naechstes = {
            let mut g = sperre(g);
            if g.ende {
                return;
            }
            nochmal = core::mem::take(&mut g.nochmal);
            // (bis die Galerie die neue Liste hat, wünscht sie alte Nummern)
            let i = g.wunsch.first().copied().filter(|_| !g.pause && !nochmal && g.gefunden.is_none());
            g.arbeitet = i.is_some();
            i
        };
        let Some(i) = naechstes else {
            sys::warten(if nochmal { 0 } else { 4 });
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
        const { assert!(X0 + SPALTEN as i32 * (KB + L) - L <= B - 11 && (KB * KH) as usize * 2 * HALTEN < 3 << 19 && HALTEN_KNAPP >= 3 * SPALTEN) };
    }
}
