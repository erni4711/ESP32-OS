//! Bildbetrachter (P2) – nativ im KolibriOS-Stil (Vorbild kiv; KolibriOS hat
//! keinen Bildbetrachter in C). JPEG über die Hardware-JPEG-Einheit (Board,
//! Haken in `kolibri::dekoder`), PNG, GIF (animiert), BMP über libimg.
//! Grosse Fotos (Handy, 12–48 MP) werden stückweise gelesen und schon beim
//! Dekodieren verkleinert (JPEG 1/2, 1/4, 1/8, PNG zeilenweise) und nach
//! EXIF gedreht.
//!
//! Touch: Wischen nach links/rechts = nächstes/voriges Bild im selben
//! Ordner, das Bild hängt am Finger ([`kern::blaettern`]); zwei Finger = Zoom
//! um ihren Mittelpunkt; vergrössert verschiebt Wischen den Ausschnitt.
//! Rechts eine schmale Spalte: blättern, dazwischen die Stelle im Ordner,
//! „1:1“ bzw. einpassen mit dem Massstab, Diashow.
//! Z40: Die Diashow zeigt alle 5 s das nächste Bild des Ordners, am Ende
//! wieder von vorn, bis zum zweiten Tippen; Blättern von Hand beginnt die
//! 5 s neu.
//! Parameter: Pfad des Bildes (vom Dateimanager); ohne Parameter die Galerie
//! (Z109, [`crate::galerie`]), im Stil „KolibriOS“ der Dateidialog.

use crate::dateimanager::{Frisch, lesen as ordner_lesen, programm_fuer};
use crate::gesten::SCROLL_SCHRITT;
use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::sprache::t;
use crate::filter::{Filter, Quelle, vergroessern};
use core::cell::Cell;
use kern::grafik::zu565;
use kern::{blaettern, datei, sys};
use kolibri::dekoder::{self, Gif, Rgba};

/// Breite der Werkzeugspalte rechts.
pub const SPALTE: i32 = 52;
/// Grösstes Bild (Pixel). Ob es in den Programm-Heap (8 MB) passt, prüft
/// [`passt_in_speicher`] vor dem Dekodieren.
pub const MAX_PIXEL: u64 = 2_100_000;

/// Passt ein Bild `w`×`h` aus einer Datei mit `datei` Bytes in den freien
/// Speicher des Programms? Bedarf: die Datei (am Stück), das Bild als
/// RGBA (am Stück) und noch einmal so viel für Zwischenpuffer des Dekoders
/// (PNG: entpackte Zeilen, JPEG: YUV, GIF: Einzelbilder) und die geglättete
/// Ansicht. Vorher (O4, Board) reservierte der Bildbetrachter 12 MB und
/// startete neben dem Dateimanager nicht mehr; zu grosse Bilder beendeten
/// ihn mit „Speicher voll“.
fn passt_in_speicher(w: u32, h: u32, datei: u64) -> bool {
    let bild = u64::from(w) * u64::from(h) * 4;
    let gesamt = kern::sys::programm_speicher_frei().is_none_or(|f| f as u64 >= datei + 2 * bild + 1024 * 1024);
    let am_stueck = kern::sys::programm_passt_am_stueck(bild.max(datei) + 64 * 1024);
    gesamt && am_stueck
}
const MAX_DATEI: u64 = 16 << 20;
/// Kopf einer Datei (Format, Masse, EXIF) – so viel wird vorab gelesen.
const KOPF: u64 = 256 * 1024;

/// Masse der Datei bei verkleinert geladenen Bildern (in Anzeigelage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Original {
    pub w: u32,
    pub h: u32,
    pub teiler: u32,
    /// davon Lesen der Datei (ms)
    pub lesen_ms: u64,
}

pub const K_ZURUECK: u32 = 2;
pub const K_WEITER: u32 = 3;
pub const K_FIT: u32 = 4;
pub const K_DIAS: u32 = 5;
/// Z109: zurück zur Galerie
pub const K_GALERIE: u32 = 6;
/// Z114: Menü zum Bild (als Hintergrund, löschen)
pub const K_MENUE: u32 = 7;
/// Z40: Diashow – Zeit je Bild (1/100 s)
pub const DIAS_HUNDERTSTEL: u32 = 500;

/// So lange (1/100 s) ruht der Finger, dann wird das Bild fein gerechnet.
const RUHE: u32 = 12;
/// So viele Zeilen werden auf einmal gerechnet und dann gezeigt.
const STREIFEN: i32 = 16;

/// Geladenes Bild mit Ansicht.
struct Ansicht {
    bilder: Vec<Rgba>,
    bild: usize,
    /// Gerätepunkte je Bildpunkt (100 % = jeder Bildpunkt ein Punkt des
    /// Displays).
    s: f32,
    /// Bildkoordinate links oben im Bildbereich.
    vx: f32,
    vy: f32,
    /// Eingepasst: das fertige Bild, wie es auf dem Schirm steht (fehlt bei
    /// Animationen und wenn der Speicher nicht reicht)
    fertig: Option<Vec<u16>>,
    /// Beim Laden verkleinert: Masse der Datei
    original: Option<Original>,
    /// Animation: was jedes Einzelbild gegenüber dem davor ändert
    teile: Vec<[u32; 4]>,
    /// Eine Animation, deren Einzelbilder nicht alle Platz haben: Das eine
    /// in `bilder` ist ihre Leinwand (K358)
    lauf: Option<Gif<'static>>,
    /// Zeitzähler, als das Einzelbild kam
    seit: u32,
    /// Der Finger bewegt das Bild: schnell statt fein rechnen (H4)
    grob: bool,
    /// Was auf dem Schirm steht
    gezeigt: Cell<Option<Gezeigt>>,
}

/// Massstab, Ausschnitt, Einzelbild und Lage, wie zuletzt gemalt.
#[derive(Clone, Copy)]
struct Gezeigt {
    s: f32,
    vx: f32,
    vy: f32,
    bild: usize,
    lage: (i32, i32, i32, i32),
}

struct Zustand {
    /// Pfade, zwischen denen man blättert
    dateien: Vec<String>,
    /// aus der Galerie geöffnet: Knopf zurück
    galerie: bool,
    i: usize,
    ansicht: Option<Ansicht>,
    fehler: String,
    /// Wischen: Summe der Scroll-Schritte, Zeit des letzten (1/100 s).
    wisch: i32,
    wisch_t: u32,
    wisch_fertig: bool,
    /// Nach dem Umblättern keine weitere Seite vor dieser Zeit (1/100 s):
    /// der Rest derselben Wischbewegung kommt erst nach Laden und Zeichnen.
    wisch_sperre: u32,
    /// Z40: Diashow läuft – Zeitzähler des letzten Bildwechsels
    dias: Option<u32>,
    /// Gezeichneter Titel, und ob der Knopf „1:1“ zeigt (sonst einpassen)
    titel: String,
    fit_knopf: bool,
    /// Das Fenster steht schon, das erste Bild wird noch geladen
    laedt: bool,
    /// Byte der Datei, zum Wiedererkennen
    groesse: u64,
    /// Kam seit dem letzten Blick eine Datei dazu, weg oder heisst anders?
    frisch: Frisch,
}

/// Zweimal kurz nacheinander an dieselbe Stelle getippt (auch im
/// PDF-Betrachter).
pub(crate) struct Doppeltipp(Option<(u32, i32, i32)>);

impl Doppeltipp {
    pub fn neu() -> Doppeltipp {
        // (was noch in der Galerie angetippt wurde, zählt nicht mit)
        sys::maus(3);
        Doppeltipp(None)
    }

    /// Bei jedem Ereignis 6: Lage des zweiten Tipps im Arbeitsbereich.
    /// `gewischt`: dazwischen bewegte sich etwas.
    pub fn stelle(&mut self, gewischt: bool) -> Option<(i32, i32)> {
        if gewischt {
            self.0 = None;
        }
        let druck = sys::maus(3) & 1 << 8 != 0;
        let (x, y) = sys::druck_lage_holen().filter(|_| druck && crate::dateiserver::fenster_vorn())?;
        let jetzt = sys::zeitzaehler();
        let vorher = self.0.replace((jetzt, x, y));
        vorher.filter(|v| jetzt.wrapping_sub(v.0) < 45 && (v.1 - x).abs().max((v.2 - y).abs()) < 40)?;
        self.0 = None;
        Some((x, y))
    }
}

fn bereich() -> (i32, i32) {
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let (w, h) = bildschirm();
    (w - 10 - SPALTE, h - LEISTE_H - skin - 5)
}

/// Bildbereich in Gerätepunkten.
fn bereich_geraet() -> (i32, i32) {
    let ((aw, ah), m) = (bereich(), kern::mass::display());
    (m.kante(aw), m.kante(ah))
}

fn fit(w: u32, h: u32) -> f32 {
    let (aw, ah) = bereich_geraet();
    (aw as f32 / w as f32).min(ah as f32 / h as f32)
}

/// Datei lesen und dekodieren; Fehlertext bei Problemen (Hintergrundbild
/// der Einstellungen, Bilderrahmen). Danach entsteht höchstens noch ein Bild
/// in Schirmgrösse (450 KB):
/// 1 MB Reserve reicht, ein Handyfoto bleibt so doppelt so fein.
pub fn laden(pfad: &str) -> Result<Vec<Rgba>, String> {
    laden_mit(pfad, 1024 * 1024).map(|g| g.bilder)
}

fn fehlertext(e: dekoder::Fehler) -> String {
    match e {
        dekoder::Fehler::Format => t("Damaged image", "Bild beschädigt").to_string(),
        dekoder::Fehler::NichtUnterstuetzt => {
            t("Format variant not supported", "Formatvariante nicht unterstützt").to_string()
        }
        dekoder::Fehler::ZuGross => {
            t("Image too large for the free memory", "Bild zu gross für den freien Speicher").to_string()
        }
    }
}

/// Alle Einzelbilder oder, passen sie nicht alle, das erste und das GIF
/// selbst; dazu die Masse der Datei, wenn verkleinert.
struct Geladen {
    bilder: Vec<Rgba>,
    /// Animation: was jedes Einzelbild gegenüber dem davor ändert
    teile: Vec<[u32; 4]>,
    original: Option<Original>,
    lauf: Option<Gif<'static>>,
}

/// Wie [`laden`]; bei grossen Bildern mit den Massen der Datei. Kleine
/// Bilder: ganze Datei, JPEG über die Hardware. Grosse (über MAX_PIXEL oder
/// zu wenig Speicher) und gedrehte JPEG (EXIF): stückweise
/// gelesen und beim Dekodieren so weit verkleinert, wie der freie Speicher
/// verlangt.
fn laden_mit_original(pfad: &str) -> Result<Geladen, String> {
    // H4: das eingepasste Bild (Waveshare 1,2 MB) muss danach noch Platz haben
    let (aw, ah) = bereich_geraet();
    let reserve = if kern::mass::display().eins() { 1536 * 1024 } else { 700 * 1024 + (aw * ah * 2) as u64 };
    laden_mit(pfad, reserve)
}

/// Wie [`laden_mit_original`]; verkleinertes Dekodieren lässt `reserve` Bytes
/// des Programmspeichers frei.
fn laden_mit(pfad: &str, reserve: u64) -> Result<Geladen, String> {
    if datei::info(pfad, &mut [0; 40]) != datei::OK {
        return Err(t("File not found", "Datei nicht gefunden").to_string());
    }
    let groesse = groesse(pfad);
    let lesen_ns = std::cell::Cell::new(0u64);
    let lesen = |ab: u64, puf: &mut [u8]| -> usize {
        let t = sys::zeit_ns();
        let (c, n) = datei::lesen(pfad, ab, puf);
        lesen_ns.set(lesen_ns.get() + (sys::zeit_ns() - t));
        if c == datei::OK || c == datei::EOF { n as usize } else { 0 }
    };
    let mut kopf = vec![0u8; groesse.min(KOPF) as usize];
    if lesen(0, &mut kopf) != kopf.len() {
        return Err(t("The file can't be read", "Die Datei lässt sich nicht lesen").to_string());
    }
    let format =
        dekoder::format(&kopf).ok_or_else(|| t("Unknown image format", "Unbekanntes Bildformat").to_string())?;
    let gedreht = format == dekoder::Format::Jpeg && dekoder::jpeg_ausrichtung(&kopf) != 1;
    // Kleiner Weg nur, wenn Datei und Bild vorher sicher in den Speicher
    // passen (sonst beendete schon das Anlegen den Bildbetrachter)
    let klein = dekoder::masse(&kopf)
        .is_some_and(|(w, h)| u64::from(w) * u64::from(h) <= MAX_PIXEL && passt_in_speicher(w, h, groesse))
        && groesse <= MAX_DATEI;
    if klein && !gedreht && format != dekoder::Format::Gif {
        let mut d = vec![0u8; groesse as usize];
        if lesen(0, &mut d) as u64 != groesse {
            return Err(t("The file can't be read", "Die Datei lässt sich nicht lesen").to_string());
        }
        return match dekoder::dekodieren(&d) {
            Ok((_, bilder)) if !bilder.is_empty() => Ok(Geladen { bilder, teile: Vec::new(), original: None, lauf: None }),
            Ok(_) => Err(fehlertext(dekoder::Fehler::Format)),
            Err(e) => Err(fehlertext(e)),
        };
    }
    // Verkleinert: Dekodieren darf den freien Speicher bis auf die Reserve
    // nutzen (die Ansicht braucht danach ihre geglättete Kopie). Ergebnis
    // und Ebenen liegen je am Stück: der Bedarf muss auch in den grössten
    // freien Block passen (zerstückelter Heap).
    let frei = sys::programm_speicher_frei().map_or(64 << 20, |f| f as u64).saturating_sub(reserve);
    let frei =
        frei.min(sys::programm_speicher_groesster_block().map_or(u64::MAX, |g| (g as u64).saturating_sub(64 * 1024)));
    let max_px = MAX_PIXEL.min(frei / 4);
    if format == dekoder::Format::Gif {
        return gif_laden(pfad, max_px, frei).map_err(fehlertext);
    }
    let v = dekoder::verkleinert(lesen, max_px, frei).map_err(fehlertext)?;
    // Masse der Datei in Anzeigelage (EXIF-Drehung tauscht Breite/Höhe)
    let (ow, oh) = v.original;
    let quer = format == dekoder::Format::Jpeg && (5..=8).contains(&dekoder::jpeg_ausrichtung(&kopf));
    let (w, h) = if quer { (oh, ow) } else { (ow, oh) };
    let original = Original { w, h, teiler: v.teiler, lesen_ms: lesen_ns.get() / 1_000_000 };
    Ok(Geladen { bilder: vec![v.bild], teile: Vec::new(), original: Some(original), lauf: None })
}

/// GIF: Passen alle Einzelbilder in den Speicher, liegen sie dort bereit;
/// sonst (oder dauert das über eine Sekunde) rechnet der Betrachter jedes,
/// wenn es dran ist. Braucht schon eines über eine halbe Sekunde, steht das
/// erste.
fn gif_laden(pfad: &str, max_px: u64, frei: u64) -> Result<Geladen, dekoder::Fehler> {
    let name = pfad.to_string();
    let lesen = move |ab: u64, puf: &mut [u8]| {
        let (c, n) = datei::lesen(&name, ab, puf);
        if c == datei::OK || c == datei::EOF { n as usize } else { 0 }
    };
    let t0 = sys::zeit_ns();
    let mut g = Gif::neu(dekoder::Strom::datei(lesen), max_px, frei)?;
    let mut bild = g.leinwand();
    if !g.naechstes()? {
        return Err(dekoder::Fehler::Format);
    }
    g.zeichnen(&mut bild)?;
    let ms = |t0: u64| (sys::zeit_ns() - t0) / 1_000_000;
    let (erstes, groesse) = (ms(t0), bild.px.len() as u64 * 4);
    let ((w, h), teiler) = (g.masse, g.teiler);
    let mut teile = vec![[0, 0, bild.w, bild.h]];
    let fertig = |bilder, teile, lauf| Ok(Geladen { bilder, teile, original: (teiler > 1).then_some(Original { w, h, teiler, lesen_ms: 0 }), lauf });
    let mut bilder = Vec::new();
    while g.naechstes().unwrap_or(false) {
        if erstes > 500 {
            break;
        }
        // (Leinwand, ihr Stand davor und das nächste)
        if (bilder.len() as u64 + 3) * groesse + 400 * 1024 > frei || ms(t0) > 1000 {
            if !bilder.is_empty() {
                bilder.clear();
                teile.truncate(1);
                g.von_vorn()?;
                g.naechstes()?;
                g.zeichnen(&mut bild)?;
            }
            return fertig(vec![bild], teile, Some(g));
        }
        bilder.push(bild.clone());
        match g.zeichnen(&mut bild) {
            Ok(t) => teile.push(t),
            Err(_) => return fertig(bilder, teile, None),
        }
    }
    bilder.push(bild);
    fertig(bilder, teile, None)
}

impl Zustand {
    /// Dateiname des gezeigten Bilds
    fn name(&self) -> &str {
        self.dateien.get(self.i).map_or("", |p| p.rsplit('/').next().unwrap_or(p))
    }

    fn oeffnen(&mut self) {
        self.ansicht = None;
        self.fehler.clear();
        let Some(pfad) = self.dateien.get(self.i).cloned() else {
            self.fehler = t("No images", "Keine Bilder").to_string();
            return;
        };
        self.groesse = groesse(&pfad);
        let t0 = sys::zeit_ns();
        match laden_mit_original(&pfad) {
            Ok(Geladen { bilder, teile, original, lauf }) => {
                let (w, h) = (bilder[0].w, bilder[0].h);
                let ms = (sys::zeit_ns() - t0) / 1_000_000;
                match original {
                    Some(o) => sys::debug_text(&format!(
                        "BV: {pfad} {}x{} -> {w}x{h} (1/{}) in {ms} ms (Lesen {} ms)\n",
                        o.w, o.h, o.teiler, o.lesen_ms
                    )),
                    None => sys::debug_text(&format!("BV: {pfad} {w}x{h} in {ms} ms, {} Einzelbilder{}\n", bilder.len(), if lauf.is_some() { ", weitere laufend" } else { "" })),
                }
                let mut a = Ansicht { bilder, teile, bild: 0, s: 1.0, vx: 0.0, vy: 0.0, fertig: None, original, lauf, seit: sys::zeitzaehler(), grob: false, gezeigt: Cell::new(None) };
                a.fit_setzen();
                self.ansicht = Some(a);
            }
            Err(f) => {
                sys::debug_text(&format!("BV: {pfad}: {f}\n"));
                self.fehler = f;
            }
        }
    }

    fn blaettern(&mut self, d: i32) {
        if self.dateien.is_empty() {
            return;
        }
        // Diashow: nach jedem Wechsel wieder volle 5 s
        if self.dias.is_some() {
            self.dias = Some(sys::zeitzaehler());
        }
        let n = self.dateien.len() as i32;
        self.i = (self.i as i32 + d).rem_euclid(n) as usize;
        self.oeffnen();
    }
}

impl Ansicht {
    fn wh(&self) -> (u32, u32) {
        (self.bilder[0].w, self.bilder[0].h)
    }

    fn ist_fit(&self) -> bool {
        let (w, h) = self.wh();
        (self.s - fit(w, h)).abs() < 1e-4
    }

    /// Ragt das Bild über den Bereich hinaus (dann verschiebt Wischen den
    /// Ausschnitt, sonst blättert es)?
    fn kann_schwenken(&self) -> bool {
        let (aw, ah) = bereich_geraet();
        let (w, h) = self.wh();
        w as f32 * self.s > aw as f32 + 0.5 || h as f32 * self.s > ah as f32 + 0.5
    }

    fn fit_setzen(&mut self) {
        let (w, h) = self.wh();
        self.s = fit(w, h);
        self.begrenzen();
        self.grob = false;
        if self.fertig.is_none() && self.bilder.len() == 1 && self.lauf.is_none() {
            let (x0, y0, x1, y1) = self.lage();
            let (b, n) = ((x1 - x0) as usize, ((x1 - x0) * (y1 - y0)) as usize);
            let mut px: Vec<u16> = Vec::new();
            if n == 0 || !crate::pdf::speicher_reicht(2 * n as u64) || px.try_reserve_exact(n).is_err() {
                return;
            }
            px.resize(n, 0);
            // im Massstab 1 wie eh und je aus dem verkleinerten Bild
            let klein = kern::mass::display().eins().then(|| {
                let (nw, nh) = (((w as f32 * self.s).round() as u32).max(1), ((h as f32 * self.s).round() as u32).max(1));
                kolibri::libimg::skalieren(&self.bilder[0], nw, nh, true)
            });
            let mut r = Reihen::neu(self, klein.as_ref(), x0, b);
            (y0..).zip(px.chunks_exact_mut(b)).for_each(|(y, z)| r.zeile(y, z));
            self.fertig = Some(px);
        }
    }

    /// Animation: Hundertstel bis zum nächsten Einzelbild
    fn naechstes_in(&self) -> Option<u32> {
        (self.bilder.len() > 1 || self.lauf.is_some()).then(|| self.bilder[self.bild].delay.max(2).saturating_sub(sys::zeitzaehler().wrapping_sub(self.seit)).max(1))
    }

    /// Das nächste Einzelbild; nach dem letzten kommt wieder das erste.
    /// Zurück kommt fertig gerechnet, was sich auf dem Schirm ändert (Punkte
    /// und Lage): Erst danach beginnt das Malen, sonst wären lange Teile von
    /// zweien zu sehen. `None`: Das ganze Bild ist zu malen.
    fn weiter(&mut self) -> Option<(Vec<u16>, Lage)> {
        self.seit = sys::zeitzaehler();
        let davor = self.bild;
        if let Some(g) = &mut self.lauf {
            let da = g.naechstes().unwrap_or(false) || g.von_vorn().and_then(|()| g.naechstes()).unwrap_or(false);
            let teil = da.then(|| g.zeichnen(&mut self.bilder[0]).ok()).flatten();
            if teil.is_none() {
                // (Datei gelöscht oder beschädigt: Das letzte bleibt stehen)
                self.lauf = None;
            }
            self.teile[0] = teil.unwrap_or([0, 0, self.bilder[0].w, self.bilder[0].h]);
        } else {
            self.bild = (self.bild + 1) % self.bilder.len();
        }
        let lage @ (x0, y0, x1, y1) = self.lage();
        let da = self.gezeigt.get().filter(|g| (g.s, g.vx, g.vy, g.bild, g.lage) == (self.s, self.vx, self.vy, davor, lage))?;
        // (gemittelt reicht ein Punkt etwas über seinen Platz hinaus)
        let rand = self.s.max(1.0) + 1.0;
        let t = self.teile.get(self.bild)?.map(|v| v as f32 * self.s);
        let (l, o) = (t[0] - self.vx * self.s - rand, t[1] - self.vy * self.s - rand);
        let (r, u) = (t[2] - self.vx * self.s + rand, t[3] - self.vy * self.s + rand);
        let (l, o) = ((l.floor() as i32).clamp(x0, x1), (o.floor() as i32).clamp(y0, y1));
        let (r, u) = ((r.ceil() as i32).clamp(l, x1), (u.ceil() as i32).clamp(o, y1));
        let (b, n) = ((r - l) as usize, ((r - l) * (u - o)) as usize);
        let mut px: Vec<u16> = Vec::new();
        if !crate::pdf::speicher_reicht(2 * n as u64) || px.try_reserve_exact(n).is_err() {
            return None;
        }
        px.resize(n, 0);
        let bild = &self.bilder[self.bild];
        if self.s >= 1.0 && !kern::mass::display().eins() && bild.px.iter().fold(!0, |u, p| u & p) >> 24 == 255 {
            let k = |v: f32| (f64::from(v), 1.0 / f64::from(self.s));
            vergroessern(&bild.px, (bild.w as usize, bild.h as usize), k(self.vx), k(self.vy), (l, o, b), &mut px);
        } else if n > 0 {
            let mut reihen = Reihen::neu(self, None, l, b);
            (o..).zip(px.chunks_exact_mut(b)).for_each(|(y, z)| reihen.zeile(y, z));
        }
        self.gezeigt.set(Some(Gezeigt { bild: self.bild, ..da }));
        Some((px, (l, o, r, u)))
    }

    /// Zoom um Faktor `z` mit festem Punkt (mx, my) im Bildbereich
    /// (Gerätepunkte).
    fn zoomen(&mut self, z: f32, mx: f32, my: f32) {
        let (w, h) = self.wh();
        let f = fit(w, h);
        // kleinste Stufe: Fit, bei kleinen Bildern (Fit vergrössert) 1:1 –
        // sonst wäre die echte Pixelgrösse nie erreichbar
        let neu = (self.s * z).clamp(f.min(1.0), (f * 8.0).max(4.0 * kern::mass::display().faktor()));
        let (ix, iy) = (self.vx + mx / self.s, self.vy + my / self.s);
        self.s = neu;
        self.vx = ix - mx / neu;
        self.vy = iy - my / neu;
        self.begrenzen();
    }

    /// Ausschnitt im Bild halten; kleiner als der Bereich = zentriert.
    fn begrenzen(&mut self) {
        let (aw, ah) = bereich_geraet();
        let (w, h) = self.wh();
        let (sw, sh) = (aw as f32 / self.s, ah as f32 / self.s);
        self.vx = if (w as f32) <= sw { -(sw - w as f32) / 2.0 } else { self.vx.clamp(0.0, w as f32 - sw) };
        self.vy = if (h as f32) <= sh { -(sh - h as f32) / 2.0 } else { self.vy.clamp(0.0, h as f32 - sh) };
    }

    /// Lage des Bildes auf dem Bildbereich in Gerätepunkten: links, oben,
    /// rechts, unten.
    fn lage(&self) -> (i32, i32, i32, i32) {
        let (aw, ah) = bereich_geraet();
        let b = &self.bilder[self.bild];
        let (bw, bh) = (b.w as f32 * self.s, b.h as f32 * self.s);
        let (ox, oy) = (-self.vx * self.s, -self.vy * self.s);
        let (x0, y0) = (ox.max(0.0).ceil() as i32, oy.max(0.0).ceil() as i32);
        (x0, y0, ((ox + bw).ceil() as i32).min(aw).max(x0), ((oy + bh).ceil() as i32).min(ah).max(y0))
    }

    /// Bild in den Bildbereich zeichnen (Schachbrett unter Transparenz),
    /// daneben der Grund des Fensters. Gerechnet wird streifenweise, unter der
    /// Kernsperre nur kopiert. `rand` = auch daneben (nicht nötig beim
    /// nächsten Einzelbild).
    fn malen(&self, rand: bool) {
        let lage @ (x0, y0, x1, y1) = self.lage();
        self.gezeigt.set(Some(Gezeigt { s: self.s, vx: self.vx, vy: self.vy, bild: self.bild, lage }));
        if rand {
            rand_malen((x0, y0, x1 - x0, y1 - y0), bereich());
        }
        let breite = (x1 - x0) as usize;
        if breite == 0 {
            return;
        }
        if let Some(px) = self.fertig.as_ref().filter(|_| self.ist_fit()) {
            reihen_zeigen(px, x0, y0, breite);
            return;
        }
        self.teil_malen(lage);
    }

    /// Den Teil von links, oben bis rechts, unten rechnen und zeigen.
    fn teil_malen(&self, (x0, y0, x1, y1): (i32, i32, i32, i32)) {
        let breite = (x1 - x0).max(0) as usize;
        if breite == 0 {
            return;
        }
        let mut r = Reihen::neu(self, None, x0, breite);
        let mut streifen = vec![0u16; breite * STREIFEN as usize];
        for ab in (y0..y1).step_by(STREIFEN as usize) {
            let teil = &mut streifen[..breite * STREIFEN.min(y1 - ab) as usize];
            (ab..).zip(teil.chunks_exact_mut(breite)).for_each(|(y, z)| r.zeile(y, z));
            reihen_zeigen(teil, x0, ab, breite);
        }
    }

    /// Der Ausschnitt ist weitergerückt: Was schon auf dem Schirm steht, rückt
    /// mit, gerechnet wird nur, was dazukommt – und was unter den Knöpfen
    /// (`belegt`, logisch) lag, die gleich wieder auf das Bild kommen.
    /// `false`: Das ganze Bild ist neu zu malen.
    fn nachruecken(&mut self, belegt: &[Lage]) -> bool {
        let lage @ (x0, y0, x1, y1) = self.lage();
        let Some(g) = self.gezeigt.get().filter(|g| (g.s, g.bild, g.lage) == (self.s, self.bild, lage)) else { return false };
        let weg = [(g.vx - self.vx) * self.s, (g.vy - self.vy) * self.s];
        let [dx, dy] = weg.map(|v| v.round() as i32);
        if dx.abs() >= x1 - x0 || dy.abs() >= y1 - y0 {
            return false;
        }
        // (am Rand des Bilds endet der Weg zwischen zwei Punkten: Dann rechnet
        // es der ruhende Finger noch einmal genau)
        self.grob |= weg.iter().any(|v| (v - v.round()).abs() > 0.02);
        let m = kern::mass::display();
        let knopf = |l: &Lage| {
            let (x, y) = (m.kante(l.0) + dx, m.kante(l.1) + dy);
            (x.max(x0), y.max(y0), (x + m.laenge(l.2) + 1).min(x1), (y + m.laenge(l.3) + 1).min(y1))
        };
        // oben oder unten auf ganzer Breite, links oder rechts den Rest
        let (oben, unten) = (y0 + dy.max(0), y1 + dy.min(0));
        let neu = [
            if dy > 0 { (x0, y0, x1, oben) } else { (x0, unten, x1, y1) },
            if dx > 0 { (x0, oben, x0 + dx, unten) } else { (x1 + dx, oben, x1, unten) },
        ];
        let neu = neu.into_iter().chain(belegt.iter().map(knopf)).filter(|t| t.2 > t.0 && t.3 > t.1);
        let punkte: i32 = neu.clone().map(|t| (t.2 - t.0) * (t.3 - t.1)).sum();
        // Ein schneller Wisch bringt viel Neues: grob, bis der Finger ruht
        self.grob |= self.s < 1.0 && punkte * 8 > (x1 - x0) * (y1 - y0);
        let ruecken = |von: i32, bis: i32| sys::malen(|z| z.geraet(|z, _| z.verschieben((x0, von - dy.max(0), x1 - x0, bis - von + dy.abs()), (dx, dy))));
        for i in 0..(unten - oben + STREIFEN - 1) / STREIFEN {
            // ein Streifen des Ziels, der seine Quelle nicht überholt
            let (a, b) = if dy > 0 { ((unten - (i + 1) * STREIFEN).max(oben), unten - i * STREIFEN) } else { (oben + i * STREIFEN, (oben + (i + 1) * STREIFEN).min(unten)) };
            if ruecken(a, b) != Some(true) {
                return false;
            }
        }
        self.gezeigt.set(Some(Gezeigt { vx: g.vx - dx as f32 / self.s, vy: g.vy - dy as f32 / self.s, ..g }));
        neu.for_each(|t| self.teil_malen(t));
        true
    }
}

/// Fertige Reihen (je `breite` Punkte) ab (x, y) im Bildbereich, alles in
/// Gerätepunkten.
pub(crate) fn reihen_zeigen(px: &[u16], x: i32, y: i32, breite: usize) {
    sys::malen(|z| z.geraet(|z, _| (y..).zip(px.chunks_exact(breite.max(1))).for_each(|(y, r)| z.zeile565(x, y, r))));
}

/// Rechnet die Reihen des Ausschnitts, den eine [`Ansicht`] zeigt.
struct Reihen<'a> {
    x0: i32,
    roh: Vec<u32>,
    art: Reihenart<'a>,
}

enum Reihenart<'a> {
    Fein(Filter<'a>),
    /// Massstab 1: nächster Punkt; Bild, Massstab, Oberkante, Spalten
    Nah(&'a Rgba, f32, f32, Vec<usize>),
}

impl<'a> Reihen<'a> {
    /// `breite` Punkte ab `x0`. `klein`: dasselbe Bild, schon passend (nur im
    /// Massstab 1).
    fn neu(a: &'a Ansicht, klein: Option<&'a Rgba>, x0: i32, breite: usize) -> Reihen<'a> {
        let b = &a.bilder[a.bild];
        let art = if kern::mass::display().eins() {
            let (q, k) = klein.map_or((b, a.s), |q| (q, 1.0));
            let (ox, oy) = (-a.vx * a.s, -a.vy * a.s);
            Reihenart::Nah(q, k, oy, (x0..).take(breite).map(|x| (((x as f32 - ox) / k) as u32).min(q.w - 1) as usize).collect())
        } else {
            let k = |v: f32| (f64::from(v), 1.0 / f64::from(a.s));
            Reihenart::Fein(Filter::neu(Quelle::Rgba(&b.px), (b.w as usize, b.h as usize), k(a.vx), k(a.vy), (x0, breite), a.grob))
        };
        Reihen { x0, roh: vec![0; breite], art }
    }

    fn zeile(&mut self, y: i32, aus: &mut [u16]) {
        let feld = kern::mass::punkte(8);
        // Schachbrett hinter durchsichtigen Punkten
        let brett = |x: i32| if (x / feld + y / feld) % 2 == 0 { 0xC8 } else { 0x98 };
        match &mut self.art {
            Reihenart::Fein(f) => {
                f.zeile(y, &mut self.roh);
                for ((z, &p), x) in aus.iter_mut().zip(&self.roh).zip(self.x0..) {
                    *z = zu565(match p >> 24 {
                        255 => p,
                        a => p + (brett(x) * (255 - a) / 255) * 0x01_0101,
                    });
                }
            }
            Reihenart::Nah(q, k, oy, spalten) => {
                let j = (((y as f32 - *oy) / *k) as u32).min(q.h - 1) as usize;
                let quelle = &q.px[j * q.w as usize..][..q.w as usize];
                for ((z, &i), x) in aus.iter_mut().zip(spalten.iter()).zip(self.x0..) {
                    let p = quelle[i];
                    *z = zu565(match p >> 24 {
                        255 => p,
                        a => {
                            let m = |s: u32| ((p >> s & 255) * a + brett(x) * (255 - a)) / 255;
                            m(16) << 16 | m(8) << 8 | m(0)
                        }
                    });
                }
            }
        }
    }
}

// ------------------------------------ Werkzeugspalte (auch für PDF-Seiten)

/// Grund neben dem Bild `(x, y, w, h)` (Gerätepunkte) im Bereich `(0, 0, aw,
/// ah)`, mit Schatten – helle Bilder heben sich sonst nicht vom Glas ab. Das
/// Bild selbst kommt danach.
pub(crate) fn rand_malen((x, y, w, h): Lage, (aw, ah): (i32, i32)) {
    let m = kern::mass::display();
    // Der Grund entsteht in logischen Punkten: bis unter den Rand des Bilds,
    // wenn das zwischen zwei davon liegt
    let mehr = i32::from(!m.eins());
    let (voll_b, voll_h) = (m.kante(aw), m.kante(ah));
    let (l, r) = (m.logisch(x) + mehr, m.logisch(x + w) - mehr);
    let o = if y > 0 { m.logisch(y) + mehr } else { 0 };
    let u = if y + h < voll_h { m.logisch(y + h) - mehr } else { ah };
    for (da, r) in [(y > 0, (0, 0, aw, o)), (y + h < voll_h, (0, u, aw, ah - u)), (x > 0, (0, o, l, u - o)), (x + w < voll_b, (r, o, aw - r, u - o))] {
        if da && r.2 > 0 && r.3 > 0 {
            ui::grund(r);
        }
    }
    if x > 0 || y > 0 || x + w < voll_b || y + h < voll_h {
        sys::malen(|z| {
            z.clip = z.clip.schnitt(kern::grafik::Clip { x0: z.ox, y0: z.oy, x1: z.ox + aw, y1: z.oy + ah });
            z.geraet(|z, g| kern::schau::rand(z, (g.l(8), g.l(2), g.l(1)), (x, y, w, h)));
        });
    }
}

/// Mitte der Werkzeugspalte (unter dem Kreuz der Titelleiste) und Breite
/// der Texte darin.
const W_MITTE: i32 = 29;
const W_TEXT: i32 = 46;
/// Senkrechte Mitten der Werkzeugspalte: zurück, Stelle (zwei Zeilen),
/// weiter, oberer Knopf, Prozent, unterer Knopf.
pub(crate) const W_ZURUECK: i32 = 26;
pub(crate) const W_STELLE: i32 = 57;
pub(crate) const W_WEITER: i32 = 105;
pub(crate) const W_OBEN: i32 = 163;
pub(crate) const W_PROZENT: i32 = 194;
pub(crate) const W_UNTEN: i32 = 225;

/// Runder Knopf der Spalte bei `x`: Zeichen oder kurzer Text; `Aus` = blass
/// und nicht antippbar, `Haupt` = läuft gerade.
pub(crate) fn werkzeug(x: i32, id: u32, cy: i32, was: Result<Zeichen, &str>, art: Art) {
    let f = ui::farben();
    let cx = x + W_MITTE;
    sys::malen(|z| {
        let l = (cx - 20, cy - 20, 40, 40);
        let farbe = match art {
            Art::Aus => {
                ui::z_schleier(z, l, 20, (f.fuellung.0, f.fuellung.1 / 2));
                f.text3
            }
            Art::Haupt => {
                ui::z_schleier(z, l, 20, (kern::thema::akzent(), 256));
                0xFFFFFF
            }
            _ => {
                ui::z_perle(z, l, 20, f.perle);
                f.text
            }
        };
        match was {
            Ok(s) => ui::z_zeichen(z, cx, cy, 20, s, farbe),
            Err(t) => ui::z_mitte(z, l.0, cy, l.2, Schrift::KleinFett, t, farbe),
        }
    });
    if art != Art::Aus {
        ui::ziel(id, (cx - 23, cy - 22, 46, 44));
    }
}

/// „3“ über „von 12“ zwischen den Blätterknöpfen (`mehr`: „von 12+“).
pub(crate) fn stelle_zeichnen(x: i32, i: usize, n: usize, mehr: bool) {
    let f = ui::farben();
    let mehr = if mehr { "+" } else { "" };
    let mut von = format!("{} {n}{mehr}", t("of", "von"));
    if kern::glatt::breite(Schrift::Klein, &von) > W_TEXT {
        von = format!("/{n}{mehr}");
    }
    let x = x + W_MITTE - W_TEXT / 2;
    ui::mitte(x, W_STELLE, W_TEXT, Schrift::TextFett, &i.to_string(), f.text);
    ui::mitte(x, W_STELLE + 17, W_TEXT, Schrift::Klein, &von, f.text2);
}

/// Massstab zwischen den unteren Knöpfen (auch einzeln neu).
pub(crate) fn prozent_zeichnen(x: i32, p: i32) {
    ui::grund((x, W_PROZENT - 8, SPALTE, 16));
    ui::mitte(x + W_MITTE - W_TEXT / 2, W_PROZENT, W_TEXT, Schrift::Klein, &format!("{p} %"), ui::farben().text2);
}

/// Hinweis in der Mitte des Bereichs (lädt, Fehler).
pub(crate) fn hinweis_zeichnen((aw, ah): (i32, i32), was: Zeichen, s: &str) {
    let f = ui::farben();
    ui::grund((0, 0, aw, ah));
    sys::malen(|z| {
        ui::z_zeichen(z, aw / 2, ah / 2 - 24, 30, was, f.text3);
        ui::z_mitte(z, 16, ah / 2 + 10, aw - 32, Schrift::Text, s, f.text);
    });
}

/// Zuletzt gezeigt: „3/5 640x480 54% foto.jpg“ (für Tests).
static STAND: crate::Textmerker = crate::Textmerker::neu();

pub fn stand() -> String {
    STAND.holen()
}

/// Masse der Datei und Massstab darauf in Prozent (verkleinert geladen: Masse
/// der Datei, nicht des Bildes im Speicher).
fn masse(a: &Ansicht) -> (u32, u32, i32) {
    let ((w, h), s) = match a.original {
        Some(o) => ((o.w, o.h), a.s * a.wh().0 as f32 / o.w as f32),
        None => (a.wh(), a.s),
    };
    (w, h, (s * 100.0).round() as i32)
}

fn titel(z: &Zustand) -> String {
    let name = z.name();
    let mut t = crate::dateititel(t("Pictures", "Bilder"), name);
    if let Some(a) = z.ansicht.as_ref().filter(|_| kern::thema::oldschool()) {
        let (w, h, _) = masse(a);
        t += &format!(" ({w} × {h})");
    }
    t
}

/// Bilder ab dieser Grösse (Byte) laden spürbar lang.
const LANGE: u64 = 256 * 1024;

fn groesse(pfad: &str) -> u64 {
    let mut info = [0u8; 40];
    if datei::info(pfad, &mut info) == datei::OK { u64::from_le_bytes(info[32..40].try_into().unwrap_or([0; 8])) } else { 0 }
}

/// Der Titel nennt das Bild (im Stil „KolibriOS“ auch seine Masse).
fn titel_neu(z: &mut Zustand) {
    let t = titel(z);
    if z.titel != t {
        sys::titel(&t);
        z.titel = t;
    }
}

fn bild_zeichnen(z: &Zustand) {
    match &z.ansicht {
        Some(a) => a.malen(true),
        // (was gleich da ist, kündigt niemand an)
        None if z.laedt && groesse(&z.dateien[z.i]) < LANGE => ui::grund((0, 0, bereich().0, bereich().1)),
        None if z.fehler.is_empty() => hinweis_zeichnen(bereich(), Zeichen::Bild, t("Loading...", "Lädt...")),
        None => hinweis_zeichnen(bereich(), Zeichen::Bild, &z.fehler),
    }
    auf_dem_bild(z);
}

/// Knöpfe auf dem Bild: oben links vier Kacheln, zurück zur Galerie; oben
/// rechts das Menü zum Bild (nicht im Stil „KolibriOS“).
const GALERIE: Lage = (8, W_ZURUECK - 20, 40, 40);

/// In einer Reihe mit dem obersten Knopf der Spalte, 12 Abstand wie oben im
/// Titel.
fn menue_lage() -> Lage {
    (bereich().0 + W_MITTE - 20 - 12 - 40, W_ZURUECK - 20, 40, 40)
}

fn hat_menue(z: &Zustand) -> bool {
    !z.dateien.is_empty() && !kern::thema::oldschool()
}

fn auf_dem_bild(z: &Zustand) {
    let f = ui::farben();
    let (galerie, menue) = (z.galerie, hat_menue(z).then(menue_lage));
    // auf jedem Bild zu sehen: dunkler Rand unter der hellen Fläche
    let platte = |z: &mut kern::grafik::Zeichner<'_>, l: Lage| {
        ui::z_schleier(z, (l.0 - 1, l.1 - 1, l.2 + 2, l.3 + 2), 21, (0, 60));
        ui::z_schleier(z, l, 20, (if f.dunkel { 0x20242C } else { 0xFFFFFF }, 224));
    };
    sys::malen(|z| {
        if galerie {
            platte(z, GALERIE);
            for (u, v) in [(0, 0), (9, 0), (0, 9), (9, 9)] {
                ui::z_schleier(z, (GALERIE.0 + 12 + u, GALERIE.1 + 12 + v, 7, 7), 2, (f.text, 256));
            }
        }
        if let Some(l) = menue {
            platte(z, l);
            for u in [0, 7, 14] {
                ui::z_schleier(z, (l.0 + 11 + u, l.1 + 18, 4, 4), 2, (f.text, 256));
            }
        }
    });
}

/// Menü zum Bild. false: kein Bild mehr übrig.
fn menue(z: &mut Zustand, geloescht: &mut bool) -> bool {
    let Some(pfad) = z.dateien.get(z.i).cloned() else { return true };
    let m = sys::maus(0);
    // ein kaputtes Bild lässt sich nur löschen
    let ohne = usize::from(z.ansicht.is_none());
    let namen = [t("Set as wallpaper", "Als Hintergrund"), t("Delete", "Löschen")];
    match crate::shell::kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &namen[ohne..]).map(|i| i + ohne) {
        Some(0) => {
            let Some(b) = z.ansicht.as_ref().and_then(|a| a.bilder.first()) else { return true };
            let (w, h) = crate::shell::bildschirm();
            if crate::konfig::hintergrund_vorbereiten(b, w as u32, h as u32)
                && crate::konfig::hintergrund_setzen(crate::konfig::Hintergrund::Bild(pfad))
            {
                crate::notify::erledigt(t("Wallpaper changed", "Hintergrund geändert"), "einstellungen style");
            } else {
                crate::notify::warnung(crate::dateimanager::ungespeichert(), "");
            }
        }
        Some(1) => match crate::dateimanager::loeschen_fragen(&pfad, z.name(), false) {
            Some(Ok(satz)) => {
                crate::notify::erledigt(&satz, "");
                *geloescht = true;
                z.dateien.remove(z.i);
                if z.dateien.is_empty() {
                    return false;
                }
                z.i = z.i.min(z.dateien.len() - 1);
                z.oeffnen();
            }
            Some(Err(satz)) => crate::notify::warnung(&satz, ""),
            None => {}
        },
        _ => {}
    }
    true
}

/// Bild und Massstab; `z.titel` bleibt.
fn ansicht_zeichnen(z: &Zustand) {
    let t0 = sys::zeit_ns();
    bild_zeichnen(z);
    let name = z.name();
    let mut s = format!("{}/{}", z.i + 1, z.dateien.len());
    if let Some(a) = &z.ansicht {
        let (w, h, p) = masse(a);
        prozent_zeichnen(bereich().0, p);
        s += &format!(" {w}x{h} {p}%");
        sys::debug_text(&format!("BV: Zeichnen {} ms\n", (sys::zeit_ns() - t0) / 1_000_000));
    }
    STAND.setzen(&format!("{s} {name}"));
}

fn zeichnen(z: &mut Zustand) {
    let (aw, ah) = bereich();
    let (sw, sh) = bildschirm();
    let t = titel(z);
    sys::neuzeichnen(1);
    // 0x40: Arbeitsbereich nicht füllen (hier füllt ihn das Bild)
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x73 << 24 | 0xF0F0F0, 0, Some(&t));
    titel_neu(z);
    ui::grund((aw, 0, SPALTE, ah));
    ansicht_zeichnen(z);
    let blaettern = if z.dateien.len() > 1 { Art::Normal } else { Art::Aus };
    werkzeug(aw, K_ZURUECK, W_ZURUECK, Ok(Zeichen::Zurueck), blaettern);
    stelle_zeichnen(aw, z.i + 1, z.dateien.len(), false);
    werkzeug(aw, K_WEITER, W_WEITER, Ok(Zeichen::Vor), blaettern);
    if z.galerie {
        ui::ziel(K_GALERIE, (0, 0, 54, 54));
        // auch mit dem Wisch vom Rand (Z100)
        sys::zurueck_setzen(K_GALERIE);
    }
    if hat_menue(z) {
        ui::ziel(K_MENUE, (aw - 54, 0, 54, 54));
    }
    z.fit_knopf = z.laedt || z.ansicht.as_ref().is_some_and(Ansicht::ist_fit);
    werkzeug(
        aw,
        K_FIT,
        W_OBEN,
        if z.fit_knopf { Err("1:1") } else { Ok(Zeichen::Vollbild) },
        if z.laedt || z.ansicht.is_some() { Art::Normal } else { Art::Aus },
    );
    // Z40: Diashow (läuft: in der Akzentfarbe)
    if z.dias.is_some() {
        werkzeug(aw, K_DIAS, W_UNTEN, Ok(Zeichen::Stopp), Art::Haupt);
    } else {
        werkzeug(aw, K_DIAS, W_UNTEN, Ok(Zeichen::Start), Art::Normal);
    }
    blatt_melden(z);
    sys::neuzeichnen(2);
}

/// Ganz zu sehen, blättert ein Wisch zum nächsten Bild; ragt es hinaus,
/// verschiebt er es.
fn blatt_melden(z: &Zustand) {
    let geht = z.dateien.len() > 1 && !z.ansicht.as_ref().is_some_and(Ansicht::kann_schwenken);
    let (aw, ah) = if geht { bereich() } else { (0, 0) };
    blaettern::anmelden((0, 0, aw, ah), geht, geht, None);
    if let Some(a) = z.ansicht.as_ref().filter(|_| geht) {
        let (x0, y0, x1, y1) = a.lage();
        blaettern::bogen((x0, y0, x1 - x0, y1 - y0), None);
    }
}

/// Nach Zoomen oder Verschieben (`gerueckt`: nur das): nur Bild und Massstab,
/// das ganze Fenster nur, wenn der Knopf „1:1“/einpassen wechselt.
fn bild_neu(z: &mut Zustand, gerueckt: bool) {
    if z.fit_knopf != z.ansicht.as_ref().is_some_and(Ansicht::ist_fit) {
        zeichnen(z);
        return;
    }
    let knoepfe = [z.galerie.then_some(GALERIE), hat_menue(z).then(menue_lage)].map(|l| l.map_or((0, 0, 0, 0), |l| (l.0 - 1, l.1 - 1, l.2 + 2, l.3 + 2)));
    let knoepfe = &knoepfe[..];
    sys::neuzeichnen(3);
    if gerueckt && z.ansicht.as_mut().is_some_and(|a| a.nachruecken(knoepfe)) {
        auf_dem_bild(z);
    } else {
        ansicht_zeichnen(z);
    }
    blatt_melden(z);
    sys::neuzeichnen(2);
}

fn ordner_von(pfad: &str) -> &str {
    pfad.rsplit_once('/').map_or("", |p| p.0)
}

/// Bilder (nach Endung) im Ordner von `pfad`, sortiert wie im Dateimanager.
fn im_ordner(pfad: &str) -> Option<Vec<String>> {
    let ordner = ordner_von(pfad);
    let da = ordner_lesen(if ordner.is_empty() { "/" } else { ordner }).ok()?;
    Some(da.into_iter().filter(|e| !e.ordner && programm_fuer(&e.name) == Some("bildbetrachter")).map(|e| format!("{ordner}/{}", e.name)).collect())
}

/// Es hat sich etwas geändert: Heisst das gezeigte Bild jetzt anders, geht es
/// unter dem neuen Namen weiter; was es in seinem Ordner nicht mehr gibt,
/// kommt aus der Reihe. false: kein Bild mehr übrig.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn auffrischen(z: &mut Zustand) -> bool {
    z.frisch.gelesen();
    let Some(pfad) = z.dateien.get(z.i).cloned() else { return true };
    let Some(neu) = im_ordner(&pfad) else { return true };
    let da = |p: &String| ordner_von(p) != ordner_von(&pfad) || neu.iter().any(|n| n.eq_ignore_ascii_case(p));
    let mut weg = !da(&pfad);
    if weg && let Some(n) = neu.iter().find(|n| !z.dateien.contains(n) && groesse(n) == z.groesse) {
        z.dateien[z.i] = n.clone();
        weg = false;
    }
    z.i = z.dateien[..z.i].iter().filter(|p| da(p)).count();
    z.dateien.retain(da);
    if weg && !z.dateien.is_empty() {
        z.i = z.i.min(z.dateien.len() - 1);
        z.oeffnen();
    }
    !z.dateien.is_empty()
}

/// [`im_ordner`] und die Stelle von `pfad` darin.
fn nachbarn(pfad: &str) -> (Vec<String>, usize) {
    let mut v = im_ordner(pfad).unwrap_or_default();
    let i = v.iter().position(|d| d.eq_ignore_ascii_case(pfad)).unwrap_or_else(|| {
        v.insert(0, pfad.to_string());
        0
    });
    (v, i)
}

/// Programm „bildbetrachter“ (Parameter: Bildpfad).
pub fn programm() {
    // (richtet sich nach dem freien Platz: wie gross ein Bild sein darf)
    sys::speicher_behalten(lauf);
}

fn lauf() {
    let pfad = kern::argumente();
    if !pfad.is_empty() || kern::thema::oldschool() {
        let pfad = if pfad.is_empty() {
            kolibri::dialog::datei_waehlen(kolibri::dialog::BILDER, (10, 10))
        } else {
            Some(pfad)
        };
        if let Some(p) = pfad {
            let (v, i) = nachbarn(&p);
            ansehen(v, i, false, &mut false);
        }
        return;
    }
    let mut g = crate::galerie::Galerie::neu();
    while let Some(wahl) = g.waehlen() {
        g.ruhen();
        sys::uebergang(-20);
        let ((v, i), eigene) = match wahl {
            Ok(i) => ((g.bilder(), i), true),
            Err(p) => (nachbarn(&p), false),
        };
        let mut geloescht = false;
        let stelle = ansehen(v, i, true, &mut geloescht);
        if geloescht && stelle.is_some() {
            // die Bilder neu suchen, an derselben Stelle weiter
            g = g.neu_suchen();
        }
        match stelle {
            Some(i) if eigene => g.zeigen(i),
            Some(_) => {}
            None => return,
        }
        sys::uebergang(20);
    }
}

/// Letztes Lebenszeichen einer Diashow im vorderen Fenster (0 = keine).
static DIASHOW: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Läuft gerade eine? Dann bleibt der Bildschirm an, ausser er ist schon
/// gesperrt oder aus. (Ein beendetes Programm meldet sich nicht ab.)
pub fn diashow_laeuft() -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    let t = DIASHOW.load(Relaxed);
    t != 0 && sys::zeitzaehler().wrapping_sub(t) < 3 * DIAS_HUNDERTSTEL && !crate::sperre::GESPERRT.load(Relaxed) && !crate::sperre::SCHLAEFT.load(Relaxed)
}

/// Bilder ansehen, ab `i`. Liefert die Stelle, an der es zurück zur Galerie
/// geht, oder `None`, wenn das Fenster zugeht. `geloescht`: Dateien sind weg.
fn ansehen(dateien: Vec<String>, i: usize, galerie: bool, geloescht: &mut bool) -> Option<usize> {
    let mut z = Zustand { dateien, galerie, i, ansicht: None, fehler: String::new(), wisch: 0, wisch_t: 0, wisch_fertig: false, wisch_sperre: 0, dias: None, titel: String::new(), fit_knopf: false, laedt: false, groesse: 0, frisch: Frisch::default() };
    z.frisch.gelesen();
    let faktor = kern::mass::display().faktor();
    // H4: Zeit der letzten Bewegung, bis das Bild fein gerechnet ist
    let mut bewegt: Option<u32> = None;
    let mut rest = [0.0f32; 2];
    let mut doppelt = Doppeltipp::neu();
    sys::maske(0x27);
    if galerie || kern::thema::oldschool() {
        z.oeffnen();
        if galerie {
            zeichnen(&mut z);
        }
    } else {
        // Zuerst das Fenster: Ein grosses Foto zu laden dauert, und ein Tipp
        // ohne Antwort sieht aus wie ein Fehler
        z.laedt = true;
        zeichnen(&mut z);
        z.oeffnen();
        z.laedt = false;
        bild_neu(&mut z, false);
        titel_neu(&mut z);
    }
    loop {
        // GIF-Animation: nächstes Einzelbild nach seiner Anzeigedauer
        // (rechnet es sie erst, hat der Finger Vorrang)
        let gif = z.ansicht.as_ref().filter(|a| bewegt.is_none() || a.lauf.is_none()).and_then(Ansicht::naechstes_in);
        // Diashow: höchstens bis zum nächsten Bildwechsel warten
        let laeuft = z.dias.is_some() && crate::dateiserver::fenster_vorn();
        DIASHOW.store(if laeuft { sys::zeitzaehler().max(1) } else { 0 }, core::sync::atomic::Ordering::Relaxed);
        let dias_rest = z.dias.map(|t0| DIAS_HUNDERTSTEL.saturating_sub(sys::zeitzaehler().wrapping_sub(t0)).max(1));
        let ruhe_rest = bewegt.map(|t0| RUHE.saturating_sub(sys::zeitzaehler().wrapping_sub(t0)).max(1));
        // (ohne Einzelbilder: jede halbe Sekunde nach den Dateien sehen)
        let e = sys::warte_ereignis_max([gif.or(Some(50)), dias_rest, ruhe_rest].into_iter().flatten().min().unwrap_or(50));
        // (nicht vor einem Tipp: Der meint, was da steht)
        if e == 0 && !blaettern::wandert() && z.frisch.veraltet() {
            *geloescht = true;
            if !auffrischen(&mut z) {
                return galerie.then_some(0);
            }
            zeichnen(&mut z);
            continue;
        }
        match e {
            0 if bewegt.is_some_and(|t0| sys::zeitzaehler().wrapping_sub(t0) >= RUHE) => {
                bewegt = None;
                if let Some(a) = z.ansicht.as_mut().filter(|a| a.grob) {
                    a.grob = false;
                    bild_neu(&mut z, false);
                }
            }
            0 if z.dias.is_some_and(|t0| sys::zeitzaehler().wrapping_sub(t0) >= DIAS_HUNDERTSTEL) => {
                if z.dateien.len() > 1 && !blaettern::wandert() {
                    z.blaettern(1);
                    // (erst laden, dann wandern: Hier wartet niemand darauf)
                    blaettern::selbst(1);
                    sys::debug_text(&format!("BV: Diashow → {}", z.name()));
                    zeichnen(&mut z);
                } else {
                    z.dias = Some(sys::zeitzaehler());
                }
            }
            0 => {
                if let Some(a) = z.ansicht.as_mut()
                    && gif.is_some()
                    && a.naechstes_in() == Some(1)
                    && !blaettern::wandert()
                {
                    let teil = a.weiter();
                    sys::neuzeichnen(3);
                    match teil {
                        Some((px, (x0, y0, x1, _))) => reihen_zeigen(&px, x0, y0, (x1 - x0) as usize),
                        None => a.malen(false),
                    }
                    auf_dem_bild(&z);
                    sys::neuzeichnen(2);
                }
            }
            1 => zeichnen(&mut z),
            3 => {
                match sys::knopf_id() >> 8 {
                    1 => return None,
                    K_GALERIE => return Some(z.i),
                    K_MENUE => {
                        z.dias = None;
                        if !menue(&mut z, geloescht) {
                            return galerie.then_some(0);
                        }
                    }
                    // (erst laden, dann wandern: So lange steht das alte)
                    k @ (K_ZURUECK | K_WEITER) => {
                        let n = if k == K_WEITER { 1 } else { -1 };
                        z.blaettern(n);
                        blaettern::selbst(n);
                    }
                    K_DIAS => {
                        z.dias = if z.dias.is_some() { None } else { Some(sys::zeitzaehler()) };
                        sys::debug_text(&format!("BV: Diashow {}", if z.dias.is_some() { "an" } else { "aus" }));
                    }
                    K_FIT => {
                        if let Some(a) = z.ansicht.as_mut() {
                            if a.ist_fit() {
                                let (aw, ah) = bereich_geraet();
                                let f = 1.0 / a.s;
                                a.zoomen(f, aw as f32 / 2.0, ah as f32 / 2.0);
                            } else {
                                a.fit_setzen();
                            }
                        }
                    }
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                let (mut neu, mut gezoomt) = (false, false);
                let n = blaettern::auftrag();
                if n != 0 {
                    z.blaettern(n);
                    zeichnen(&mut z);
                }
                let (zf, mx, my) = sys::zoom_holen();
                if zf != 1000
                    && let Some(a) = z.ansicht.as_mut()
                {
                    a.zoomen(zf as f32 / 1000.0, mx as f32 * faktor, my as f32 * faktor);
                    (neu, gezoomt) = (true, true);
                }
                let (sx, sy) = sys::rollen();
                // heran an die Stelle, sonst wieder das ganze Bild (nicht auf
                // den Knöpfen darüber und daneben)
                let (aw, _) = bereich();
                if let Some((x, y)) = doppelt.stelle(n != 0 || gezoomt || (sx, sy) != (0, 0)).filter(|p| p.0 < aw && p.1 >= 0 && (p.1 > 54 || (54..aw - 54).contains(&p.0)))
                    && let Some(a) = z.ansicht.as_mut()
                {
                    if a.ist_fit() {
                        a.zoomen(2.5, x as f32 * faktor, y as f32 * faktor);
                    } else {
                        a.fit_setzen();
                    }
                    (neu, gezoomt) = (true, true);
                }
                if sx != 0 || sy != 0 {
                    let jetzt = sys::zeitzaehler();
                    if jetzt.wrapping_sub(z.wisch_t) > 30 {
                        z.wisch = 0;
                        z.wisch_fertig = false;
                    }
                    z.wisch_t = jetzt;
                    match z.ansicht.as_mut() {
                        Some(a) if a.kann_schwenken() => {
                            // um ganze Punkte des Displays, der Rest kommt
                            // beim nächsten Mal dazu
                            let mut weg = |i: usize, s: i32| {
                                let v = s as f32 * faktor + rest[i];
                                rest[i] = v - v.round();
                                v.round() / a.s
                            };
                            let (dx, dy) = (weg(0, sx), weg(1, sy));
                            a.vx += dx;
                            a.vy += dy;
                            a.begrenzen();
                            neu = true;
                        }
                        _ => {
                            z.wisch += sx;
                            let gesperrt = (jetzt.wrapping_sub(z.wisch_sperre) as i32) < 0;
                            if !z.wisch_fertig && !gesperrt && z.wisch.abs() >= 5 * SCROLL_SCHRITT {
                                z.wisch_fertig = true;
                                z.blaettern(z.wisch.signum());
                                zeichnen(&mut z);
                                z.wisch_sperre = sys::zeitzaehler().wrapping_add(30);
                                z.wisch_t = sys::zeitzaehler();
                            }
                        }
                    }
                }
                if neu {
                    if let Some(a) = z.ansicht.as_mut().filter(|_| faktor > 1.0) {
                        a.grob |= gezoomt && a.s < 1.0 && !a.ist_fit();
                        bewegt = Some(sys::zeitzaehler());
                    }
                    bild_neu(&mut z, faktor > 1.0 && !gezoomt);
                }
            }
            _ => {}
        }
    }
}
