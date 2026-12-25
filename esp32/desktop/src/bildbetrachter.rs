//! Bildbetrachter (P2) – nativ im KolibriOS-Stil (Vorbild kiv; KolibriOS hat
//! keinen Bildbetrachter in C). JPEG über die Hardware-JPEG-Einheit (Board,
//! Haken in `kolibri::dekoder`), PNG, GIF (animiert), BMP über libimg.
//! Grosse Fotos (Handy, 12–48 MP) werden stückweise gelesen und schon beim
//! Dekodieren verkleinert (JPEG 1/2, 1/4, 1/8, PNG zeilenweise) und nach
//! EXIF gedreht.
//!
//! Touch: Wischen nach links/rechts = nächstes/voriges Bild im selben
//! Ordner; zwei Finger = Zoom um ihren Mittelpunkt; vergrössert verschiebt
//! Wischen den Ausschnitt. Rechts eine schmale Spalte: blättern, dazwischen
//! die Stelle im Ordner, „1:1“ bzw. einpassen mit dem Massstab, Diashow.
//! Z40: Die Diashow zeigt alle 5 s das nächste Bild des Ordners, am Ende
//! wieder von vorn, bis zum zweiten Tippen; Blättern von Hand beginnt die
//! 5 s neu.
//! Parameter: Pfad des Bildes (vom Dateimanager); ohne Parameter die Galerie
//! (Z109, [`crate::galerie`]), im Stil „KolibriOS“ der Dateidialog.

use crate::dateimanager::{lesen as ordner_lesen, programm_fuer};
use crate::gesten::SCROLL_SCHRITT;
use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use kern::sprache::t;
use kern::{datei, sys};
use kolibri::dekoder::{self, Rgba};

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
    let am_stueck =
        kern::sys::programm_speicher_groesster_block().is_none_or(|g| g as u64 >= bild.max(datei) + 64 * 1024);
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

/// Geladenes Bild mit Ansicht.
struct Ansicht {
    bilder: Vec<Rgba>,
    bild: usize,
    /// Anzeigepixel je Bildpixel.
    s: f32,
    /// Bildkoordinate links oben im Bildbereich.
    vx: f32,
    vy: f32,
    /// Auf „Fit“ geglättet verkleinertes Bild (Qualität), sonst nächster Nachbar.
    fit_bild: Option<Rgba>,
    /// Beim Laden verkleinert: Masse der Datei
    original: Option<Original>,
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
}

fn bereich() -> (i32, i32) {
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let (w, h) = bildschirm();
    (w - 10 - SPALTE, h - LEISTE_H - skin - 5)
}

fn fit(w: u32, h: u32) -> f32 {
    let (aw, ah) = bereich();
    (aw as f32 / w as f32).min(ah as f32 / h as f32)
}

/// Datei lesen und dekodieren; Fehlertext bei Problemen (Hintergrundbild
/// der Einstellungen, Bilderrahmen). Danach entsteht höchstens noch ein Bild
/// in Schirmgrösse (450 KB):
/// 1 MB Reserve reicht, ein Handyfoto bleibt so doppelt so fein.
pub fn laden(pfad: &str) -> Result<Vec<Rgba>, String> {
    laden_mit(pfad, 1024 * 1024).map(|(v, _)| v)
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

/// Wie [`laden`]; bei grossen Bildern mit den Massen der Datei. Kleine
/// Bilder: ganze Datei, JPEG über die Hardware. Grosse JPEG/PNG (über
/// MAX_PIXEL oder zu wenig Speicher) und gedrehte JPEG (EXIF): stückweise
/// gelesen und beim Dekodieren so weit verkleinert, wie der freie Speicher
/// verlangt.
pub fn laden_mit_original(pfad: &str) -> Result<(Vec<Rgba>, Option<Original>), String> {
    laden_mit(pfad, 1536 * 1024)
}

/// Wie [`laden_mit_original`]; verkleinertes Dekodieren lässt `reserve` Bytes
/// des Programmspeichers frei.
fn laden_mit(pfad: &str, reserve: u64) -> Result<(Vec<Rgba>, Option<Original>), String> {
    let mut info = [0u8; 40];
    if datei::info(pfad, &mut info) != datei::OK {
        return Err(t("File not found", "Datei nicht gefunden").to_string());
    }
    let groesse = u64::from_le_bytes(info[32..40].try_into().unwrap_or([0; 8]));
    let lesen_ns = std::cell::Cell::new(0u64);
    let lesen = |ab: u64, puf: &mut [u8]| -> usize {
        let t = sys::zeit_ns();
        let (c, n) = datei::lesen(pfad, ab, puf);
        lesen_ns.set(lesen_ns.get() + (sys::zeit_ns() - t));
        if c == datei::OK || c == datei::EOF { n as usize } else { 0 }
    };
    let mut kopf = vec![0u8; groesse.min(KOPF) as usize];
    if lesen(0, &mut kopf) != kopf.len() {
        return Err(t("Read error", "Lesefehler").to_string());
    }
    let format =
        dekoder::format(&kopf).ok_or_else(|| t("Unknown image format", "Unbekanntes Bildformat").to_string())?;
    let gedreht = format == dekoder::Format::Jpeg && dekoder::jpeg_ausrichtung(&kopf) != 1;
    // Kleiner Weg nur, wenn Datei und Bild vorher sicher in den Speicher
    // passen (sonst beendete schon das Anlegen den Bildbetrachter)
    let klein = dekoder::masse(&kopf)
        .is_some_and(|(w, h)| u64::from(w) * u64::from(h) <= MAX_PIXEL && passt_in_speicher(w, h, groesse))
        && groesse <= MAX_DATEI;
    if klein && !gedreht {
        let mut d = vec![0u8; groesse as usize];
        if lesen(0, &mut d) as u64 != groesse {
            return Err(t("Read error", "Lesefehler").to_string());
        }
        return match dekoder::dekodieren(&d) {
            Ok((_, v)) if !v.is_empty() => Ok((v, None)),
            Ok(_) => Err(fehlertext(dekoder::Fehler::Format)),
            Err(e) => Err(fehlertext(e)),
        };
    }
    if !matches!(format, dekoder::Format::Jpeg | dekoder::Format::Png) {
        let (w, h) = dekoder::masse(&kopf).unwrap_or((0, 0));
        return Err(format!("{w}×{h}: {}", fehlertext(dekoder::Fehler::ZuGross)));
    }
    // Verkleinert: Dekodieren darf den freien Speicher bis auf die Reserve
    // nutzen (die Ansicht braucht danach ihre geglättete Kopie). Ergebnis
    // und Ebenen liegen je am Stück: der Bedarf muss auch in den grössten
    // freien Block passen (zerstückelter Heap).
    let frei = sys::programm_speicher_frei().map_or(64 << 20, |f| f as u64).saturating_sub(reserve);
    let frei =
        frei.min(sys::programm_speicher_groesster_block().map_or(u64::MAX, |g| (g as u64).saturating_sub(64 * 1024)));
    let max_px = MAX_PIXEL.min(frei / 4);
    let v = dekoder::verkleinert(lesen, max_px, frei).map_err(fehlertext)?;
    // Masse der Datei in Anzeigelage (EXIF-Drehung tauscht Breite/Höhe)
    let (ow, oh) = v.original;
    let quer = format == dekoder::Format::Jpeg && (5..=8).contains(&dekoder::jpeg_ausrichtung(&kopf));
    let (w, h) = if quer { (oh, ow) } else { (ow, oh) };
    let original = Original { w, h, teiler: v.teiler, lesen_ms: lesen_ns.get() / 1_000_000 };
    Ok((vec![v.bild], Some(original)))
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
        let t0 = sys::zeit_ns();
        match laden_mit_original(&pfad) {
            Ok((bilder, original)) => {
                let (w, h) = (bilder[0].w, bilder[0].h);
                let ms = (sys::zeit_ns() - t0) / 1_000_000;
                match original {
                    Some(o) => sys::debug_text(&format!(
                        "BV: {pfad} {}x{} -> {w}x{h} (1/{}) in {ms} ms (Lesen {} ms)\n",
                        o.w, o.h, o.teiler, o.lesen_ms
                    )),
                    None => sys::debug_text(&format!("BV: {pfad} {w}x{h} in {ms} ms\n")),
                }
                let mut a = Ansicht { bilder, bild: 0, s: 1.0, vx: 0.0, vy: 0.0, fit_bild: None, original };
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
        let (aw, ah) = bereich();
        let (w, h) = self.wh();
        w as f32 * self.s > aw as f32 + 0.5 || h as f32 * self.s > ah as f32 + 0.5
    }

    fn fit_setzen(&mut self) {
        let (w, h) = self.wh();
        self.s = fit(w, h);
        self.begrenzen();
        if self.fit_bild.is_none() && self.bilder.len() == 1 {
            let (nw, nh) = (((w as f32 * self.s).round() as u32).max(1), ((h as f32 * self.s).round() as u32).max(1));
            self.fit_bild = Some(kolibri::libimg::skalieren(&self.bilder[0], nw, nh, true));
        }
    }

    /// Zoom um Faktor `z` mit festem Punkt (mx, my) im Bildbereich.
    fn zoomen(&mut self, z: f32, mx: f32, my: f32) {
        let (w, h) = self.wh();
        let f = fit(w, h);
        // kleinste Stufe: Fit, bei kleinen Bildern (Fit vergrössert) 1:1 –
        // sonst wäre die echte Pixelgrösse nie erreichbar
        let neu = (self.s * z).clamp(f.min(1.0), (f * 8.0).max(4.0));
        let (ix, iy) = (self.vx + mx / self.s, self.vy + my / self.s);
        self.s = neu;
        self.vx = ix - mx / neu;
        self.vy = iy - my / neu;
        self.begrenzen();
    }

    /// Ausschnitt im Bild halten; kleiner als der Bereich = zentriert.
    fn begrenzen(&mut self) {
        let (aw, ah) = bereich();
        let (w, h) = self.wh();
        let (sw, sh) = (aw as f32 / self.s, ah as f32 / self.s);
        self.vx = if (w as f32) <= sw { -(sw - w as f32) / 2.0 } else { self.vx.clamp(0.0, w as f32 - sw) };
        self.vy = if (h as f32) <= sh { -(sh - h as f32) / 2.0 } else { self.vy.clamp(0.0, h as f32 - sh) };
    }

    /// Bild in den Bildbereich zeichnen (Schachbrett unter Transparenz),
    /// daneben der Grund des Fensters. Zeile für Zeile ohne Zwischenbild;
    /// je Streifen einmal unter der Kernsperre. `rand` = auch daneben (nicht
    /// nötig beim nächsten Einzelbild).
    fn malen(&self, rand: bool) {
        let (aw, ah) = bereich();
        let b = &self.bilder[self.bild];
        let fitb = if self.ist_fit() { self.fit_bild.as_ref() } else { None };
        // Lage des Bildes auf dem Bereich
        let (bw, bh) = (b.w as f32 * self.s, b.h as f32 * self.s);
        let (ox, oy) = (-self.vx * self.s, -self.vy * self.s);
        let (x0, y0) = (ox.max(0.0).ceil() as i32, oy.max(0.0).ceil() as i32);
        let (x1, y1) = (((ox + bw).ceil() as i32).min(aw).max(x0), ((oy + bh).ceil() as i32).min(ah).max(y0));
        if rand {
            rand_malen((x0, y0, x1 - x0, y1 - y0), (aw, ah));
        }
        let q = fitb.unwrap_or(b);
        // Punkt des Bildes zu einem Punkt des Bereichs (fit: schon passend)
        let k = if fitb.is_some() { 1.0 } else { self.s };
        let punkt = |v: i32, o: f32, n: u32| (((v as f32 - o) / k) as u32).min(n - 1) as usize;
        let spalten: Vec<usize> = (x0..x1).map(|x| punkt(x, ox, q.w)).collect();
        let mut zeile = vec![0u32; spalten.len()];
        for ab in (y0..y1).step_by(32) {
            sys::malen(|z| {
                for y in ab..(ab + 32).min(y1) {
                    let quelle = &q.px[punkt(y, oy, q.h) * q.w as usize..][..q.w as usize];
                    for ((ziel, &sx), x) in zeile.iter_mut().zip(&spalten).zip(x0..) {
                        let p = quelle[sx];
                        let a = p >> 24;
                        *ziel = if a == 255 {
                            p
                        } else {
                            let k = if (x / 8 + y / 8) % 2 == 0 { 0xC8 } else { 0x98 };
                            let m = |s: u32| ((p >> s & 255) * a + k * (255 - a)) / 255;
                            0xFF00_0000 | m(16) << 16 | m(8) << 8 | m(0)
                        };
                    }
                    z.bild_alpha(&zeile, zeile.len() as i32, 1, x0, y);
                }
            });
        }
    }
}

// ------------------------------------ Werkzeugspalte (auch für PDF-Seiten)

/// Grund neben dem Bild `(x, y, w, h)` im Bereich `(0, 0, aw, ah)`, mit
/// Schatten – helle Bilder heben sich sonst nicht vom Glas ab.
pub(crate) fn rand_malen((x, y, w, h): Lage, (aw, ah): (i32, i32)) {
    for r in [(0, 0, aw, y), (0, y + h, aw, ah - y - h), (0, y, x, h), (x + w, y, aw - x - w, h)] {
        if r.2 > 0 && r.3 > 0 {
            ui::grund(r);
        }
    }
    if x > 0 || y > 0 || x + w < aw || y + h < ah {
        let f = ui::farben();
        sys::malen(|z| {
            z.clip = z.clip.schnitt(kern::grafik::Clip { x0: z.ox, y0: z.oy, x1: z.ox + aw, y1: z.oy + ah });
            if f.schatten > 0 {
                z.schatten(x, y, w, h, 0, 8, 2, f.schatten);
            } else {
                for (x, y, w, h) in
                    [(x - 1, y - 1, w + 2, 1), (x - 1, y + h, w + 2, 1), (x - 1, y, 1, h), (x + w, y, 1, h)]
                {
                    z.schleier(x, y, w, h, f.text, 10);
                }
            }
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
    let mut t = format!("{} - {name}", t("Image Viewer", "Bildbetrachter"));
    if let Some(a) = &z.ansicht {
        let (w, h, _) = masse(a);
        t += &format!(" ({w} × {h})");
    }
    t
}

fn bild_zeichnen(z: &Zustand) {
    match &z.ansicht {
        Some(a) => a.malen(true),
        None if z.fehler.is_empty() => hinweis_zeichnen(bereich(), Zeichen::Bild, t("Loading...", "Lädt...")),
        None => hinweis_zeichnen(bereich(), Zeichen::Bild, &z.fehler),
    }
    auf_dem_bild(z);
}

/// Knöpfe auf dem Bild: oben links vier Kacheln, zurück zur Galerie; oben
/// rechts das Menü zum Bild (nicht im Stil „KolibriOS“).
const GALERIE: Lage = (8, 8, 40, 40);

fn menue_lage() -> Lage {
    (bereich().0 - 48, 8, 40, 40)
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
                crate::notify::erledigt(t("Could not be saved", "Nicht gespeichert"), "");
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
            Some(Err(satz)) => crate::notify::erledigt(&satz, ""),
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
    if z.titel != t {
        sys::titel(&t);
        z.titel = t;
    }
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
    z.fit_knopf = z.ansicht.as_ref().is_some_and(Ansicht::ist_fit);
    werkzeug(
        aw,
        K_FIT,
        W_OBEN,
        if z.fit_knopf { Err("1:1") } else { Ok(Zeichen::Vollbild) },
        if z.ansicht.is_some() { Art::Normal } else { Art::Aus },
    );
    // Z40: Diashow (läuft: in der Akzentfarbe)
    if z.dias.is_some() {
        werkzeug(aw, K_DIAS, W_UNTEN, Ok(Zeichen::Stopp), Art::Haupt);
    } else {
        werkzeug(aw, K_DIAS, W_UNTEN, Ok(Zeichen::Start), Art::Normal);
    }
    sys::neuzeichnen(2);
}

/// Nach Zoomen oder Verschieben: nur Bild und Massstab, das ganze Fenster
/// nur, wenn der Knopf „1:1“/einpassen wechselt.
fn bild_neu(z: &mut Zustand) {
    if z.fit_knopf != z.ansicht.as_ref().is_some_and(Ansicht::ist_fit) {
        zeichnen(z);
        return;
    }
    sys::neuzeichnen(3);
    ansicht_zeichnen(z);
    sys::neuzeichnen(2);
}

/// Bilder (nach Endung) im selben Ordner, sortiert wie im Dateimanager, und
/// die Stelle von `pfad` darin.
fn nachbarn(pfad: &str) -> (Vec<String>, usize) {
    let ordner = pfad.rsplit_once('/').map_or("", |p| p.0);
    let mut v: Vec<String> = ordner_lesen(if ordner.is_empty() { "/" } else { ordner })
        .unwrap_or_default()
        .into_iter()
        .filter(|e| !e.ordner && programm_fuer(&e.name) == Some("bildbetrachter"))
        .map(|e| format!("{ordner}/{}", e.name))
        .collect();
    let i = v.iter().position(|d| d.eq_ignore_ascii_case(pfad)).unwrap_or_else(|| {
        v.insert(0, pfad.to_string());
        0
    });
    (v, i)
}

/// Programm „bildbetrachter“ (Parameter: Bildpfad).
pub fn programm() {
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

/// Bilder ansehen, ab `i`. Liefert die Stelle, an der es zurück zur Galerie
/// geht, oder `None`, wenn das Fenster zugeht. `geloescht`: Dateien sind weg.
fn ansehen(dateien: Vec<String>, i: usize, galerie: bool, geloescht: &mut bool) -> Option<usize> {
    let mut z = Zustand {
        dateien,
        galerie,
        i,
        ansicht: None,
        fehler: String::new(),
        wisch: 0,
        wisch_t: 0,
        wisch_fertig: false,
        wisch_sperre: 0,
        dias: None,
        titel: String::new(),
        fit_knopf: false,
    };
    z.oeffnen();
    sys::maske(0x27);
    if galerie {
        zeichnen(&mut z);
    }
    loop {
        // GIF-Animation: nächstes Einzelbild nach seiner Anzeigedauer
        let gif = z.ansicht.as_ref().filter(|a| a.bilder.len() > 1).map(|a| a.bilder[a.bild].delay.max(2));
        // Diashow: höchstens bis zum nächsten Bildwechsel warten
        let dias_rest = z.dias.map(|t0| DIAS_HUNDERTSTEL.saturating_sub(sys::zeitzaehler().wrapping_sub(t0)).max(1));
        let warten = match (gif, dias_rest) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let e = match warten {
            Some(d) => sys::warte_ereignis_max(d),
            None => sys::warte_ereignis(),
        };
        match e {
            0 if z.dias.is_some_and(|t0| sys::zeitzaehler().wrapping_sub(t0) >= DIAS_HUNDERTSTEL) => {
                if z.dateien.len() > 1 {
                    z.blaettern(1);
                    sys::debug_text(&format!("BV: Diashow → {}", z.name()));
                    zeichnen(&mut z);
                } else {
                    z.dias = Some(sys::zeitzaehler());
                }
            }
            0 => {
                if let Some(a) = z.ansicht.as_mut()
                    && a.bilder.len() > 1
                {
                    a.bild = (a.bild + 1) % a.bilder.len();
                    sys::neuzeichnen(3);
                    a.malen(false);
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
                    K_ZURUECK => z.blaettern(-1),
                    K_WEITER => z.blaettern(1),
                    K_DIAS => {
                        z.dias = if z.dias.is_some() { None } else { Some(sys::zeitzaehler()) };
                        sys::debug_text(&format!("BV: Diashow {}", if z.dias.is_some() { "an" } else { "aus" }));
                    }
                    K_FIT => {
                        if let Some(a) = z.ansicht.as_mut() {
                            if a.ist_fit() {
                                let (aw, ah) = bereich();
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
                let mut neu = false;
                let (zf, mx, my) = sys::zoom_holen();
                if zf != 1000
                    && let Some(a) = z.ansicht.as_mut()
                {
                    a.zoomen(zf as f32 / 1000.0, mx as f32, my as f32);
                    neu = true;
                }
                let (sx, sy) = sys::rollen();
                if sx != 0 || sy != 0 {
                    let jetzt = sys::zeitzaehler();
                    if jetzt.wrapping_sub(z.wisch_t) > 30 {
                        z.wisch = 0;
                        z.wisch_fertig = false;
                    }
                    z.wisch_t = jetzt;
                    match z.ansicht.as_mut() {
                        Some(a) if a.kann_schwenken() => {
                            a.vx += sx as f32 / a.s;
                            a.vy += sy as f32 / a.s;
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
                    bild_neu(&mut z);
                }
            }
            _ => {}
        }
    }
}
