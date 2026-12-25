//! PDF-Betrachter („Wenn Zeit bleibt“) – Seiten aus `crate::pdf`, im Stil
//! des Bildbetrachters.
//!
//! Touch: Wischen nach oben/unten rollt die Seite (am Ende weiter auf die
//! nächste bzw. vorige Seite), nach links/rechts blättert; zwei Finger
//! zoomen. Rechts die Werkzeugspalte des Bildbetrachters: Seite zurück,
//! Seitenzahl, Seite weiter, „+“, Zoom, „−“. Parameter: Pfad der PDF-Datei
//! (vom Dateimanager); ohne Parameter Dateidialog.

use crate::bildbetrachter::{
    SPALTE, W_OBEN, W_UNTEN, W_WEITER, W_ZURUECK, hinweis_zeichnen, prozent_zeichnen, rand_malen, stelle_zeichnen,
    werkzeug,
};
use crate::gesten::SCROLL_SCHRITT;
use crate::pdf::{self, Leinwand, Pdf};
use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Art, Zeichen};
use kern::sprache::t;
use kern::{datei, sys};

pub const K_ZURUECK: u32 = 2;
pub const K_WEITER: u32 = 3;
pub const K_GROSS: u32 = 4;
pub const K_KLEIN: u32 = 5;
/// Grösste Datei, die ganz im Speicher bleibt (grössere werden blockweise
/// aus der Datei gelesen, Y4), und grösste gezeichnete Seite (Bildpunkte,
/// 4 Byte je Punkt). Heap 8 MB: Datei 4 MB, Seite in Seitenbreite (A4)
/// 1,8 MB, der Rest für Bilder und Objektströme.
const MAX_GANZ: u64 = 4 << 20;
/// Grösste Datei überhaupt (Versätze im PDF bleiben unter 2 GB)
const MAX_DATEI: u64 = 2 << 30;
const MAX_SEITE_PX: f64 = 1_200_000.0;
/// Frei zu haltender Speicher für die Bilder einer Seite.
const RESERVE_BILDER: f64 = 1_500_000.0;

/// Grösste Seite (Bildpunkte), die gerade in den Speicher passt.
/// Z20: Zahl der gezeichneten Seiten seit dem Start (Diagnose und Tests:
/// ein Zoom an der Speichergrenze zeichnet nicht neu).
pub static GEZEICHNET: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn seiten_grenze() -> f64 {
    let am_stueck = sys::programm_speicher_groesster_block().map_or(f64::MAX, |g| g as f64);
    let frei = sys::programm_speicher_frei().map_or(f64::MAX, |f| f as f64 - RESERVE_BILDER);
    MAX_SEITE_PX.min(am_stueck.min(frei) / 4.0).max(100_000.0)
}

fn bereich() -> (i32, i32) {
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let (w, h) = bildschirm();
    (w - 10 - SPALTE, h - LEISTE_H - skin - 5)
}

struct Zustand {
    name: String,
    pdf: Option<Pdf>,
    seite: usize,
    /// Zoom gegenüber „Seitenbreite = Bereich“ (1.0)
    zoom: f64,
    bild: Option<Leinwand>,
    /// Ausschnitt (Bildpunkte der gezeichneten Seite)
    vx: f64,
    vy: f64,
    fehler: String,
    wisch_x: i32,
    wisch_t: u32,
    /// am Ende der Seite weitergewischt (Punkte)
    ueber: i32,
    wisch_fertig: bool,
    /// Nach dem Blättern kurz keine weitere Wischgeste (Nachlauf, langsames
    /// Zeichnen der Seite) – wie im Bildbetrachter.
    wisch_sperre: u32,
    /// Zwei-Finger-Zoom läuft: gesammelter Faktor (Vorschau aus der
    /// gezeichneten Seite) und Zeit des letzten Schritts; neu gezeichnet wird
    /// erst, wenn die Finger ruhen
    zoom_offen: f64,
    zoom_t: u32,
    /// Z20: die Seite ist gekürzt gezeichnet (Zeitgrenze, zu viel Inhalt)
    gekuerzt: bool,
    /// Gezeichnet: Titel, Seite und Prozent (ändern sie sich nicht, bleibt
    /// beim Rollen alles neben der Seite stehen)
    titel: String,
    gezeigt: (usize, i32),
}

/// So lange (Hundertstel) ohne Zoom-Schritt, dann wird neu gezeichnet.
const ZOOM_RUHE: u32 = 25;

impl Zustand {
    fn seite_zeichnen(&mut self) {
        self.bild = None;
        self.gekuerzt = false;
        let Some(p) = &self.pdf else { return };
        let Some(s) = p.seiten.get(self.seite) else { return };
        let (aw, _) = bereich();
        let quer = s.drehung == 90 || s.drehung == 270;
        let (bw, bh) = (s.kasten[2] - s.kasten[0], s.kasten[3] - s.kasten[1]);
        let (pw, ph) = if quer { (bh, bw) } else { (bw, bh) };
        // Seitenbreite = Bereich, mal Zoom; nicht grösser als der Speicher
        // erlaubt (dann bleibt der Zoom kleiner)
        let mut skala = aw as f64 / pw.max(1.0) * self.zoom;
        let flaeche = pw * ph * skala * skala;
        let grenze = seiten_grenze();
        if flaeche > grenze {
            skala *= (grenze / flaeche).sqrt();
            self.zoom = skala * pw.max(1.0) / aw as f64;
        }
        let t0 = sys::zeit_ns();
        GEZEICHNET.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        match pdf::seite_zeichnen_voll(p, self.seite, skala, &pdf::systemschrift) {
            Ok((l, texte, gekuerzt)) => {
                sys::debug_text(&format!(
                    "PDF: Seite {}/{} {}x{} in {} ms, {} Textstücke\n",
                    self.seite + 1,
                    p.seiten.len(),
                    l.w,
                    l.h,
                    (sys::zeit_ns() - t0) / 1_000_000,
                    texte.len()
                ));
                self.bild = Some(l);
                self.gekuerzt = gekuerzt;
                self.fehler.clear();
            }
            Err(f) => self.fehler = f,
        }
        self.begrenzen();
    }

    fn begrenzen(&mut self) {
        let (aw, ah) = bereich();
        if let Some(b) = &self.bild {
            let (w, h) = (b.w as f64, b.h as f64);
            self.vx = if w <= aw as f64 { -(aw as f64 - w) / 2.0 } else { self.vx.clamp(0.0, w - aw as f64) };
            self.vy = if h <= ah as f64 { -(ah as f64 - h) / 2.0 } else { self.vy.clamp(0.0, h - ah as f64) };
        }
    }

    fn seiten(&self) -> usize {
        self.pdf.as_ref().map_or(0, |p| p.seiten.len())
    }

    /// Zur Seite `i` (oben bzw. unten anfangen).
    fn gehe_zu(&mut self, i: isize, unten: bool) {
        let n = self.seiten() as isize;
        if n == 0 || i < 0 || i >= n {
            return;
        }
        self.seite = i as usize;
        self.seite_zeichnen();
        self.vy = if unten { f64::MAX } else { 0.0 };
        self.begrenzen();
    }

    /// Z20: grösster Zoom, den der Speicher für diese Seite erlaubt (gleiche
    /// Rechnung wie in `seite_zeichnen`).
    fn zoom_grenze(&self) -> f64 {
        let Some(s) = self.pdf.as_ref().and_then(|p| p.seiten.get(self.seite)) else { return 3.0 };
        let (aw, _) = bereich();
        let quer = s.drehung == 90 || s.drehung == 270;
        let (bw, bh) = (s.kasten[2] - s.kasten[0], s.kasten[3] - s.kasten[1]);
        let (pw, ph) = if quer { (bh, bw) } else { (bw, bh) };
        (seiten_grenze() / (pw * ph).max(1.0)).sqrt() * pw.max(1.0) / aw as f64
    }

    fn zoomen(&mut self, f: f64) {
        let alt = self.zoom;
        // Z20: der Speicher begrenzt den Zoom. Steht er schon an der Grenze,
        // nicht die ganze Seite neu zeichnen, nur um wieder dort zu landen
        self.zoom = (self.zoom * f).clamp(0.5, 3.0).min(self.zoom_grenze().max(alt));
        if (self.zoom - alt).abs() < alt * 1e-3 {
            self.zoom = alt;
            return;
        }
        // Mitte des Ausschnitts festhalten
        let (aw, ah) = bereich();
        let (mx, my) = (self.vx + aw as f64 / 2.0, self.vy + ah as f64 / 2.0);
        self.seite_zeichnen();
        let k = self.zoom / alt;
        self.vx = mx * k - aw as f64 / 2.0;
        self.vy = my * k - ah as f64 / 2.0;
        self.begrenzen();
    }
}

/// Zuletzt gezeigt: „1/3 100% bericht.pdf“ (für Tests).
static STAND: crate::Textmerker = crate::Textmerker::neu();

pub fn stand() -> String {
    STAND.holen()
}

fn titel(z: &Zustand) -> String {
    let mut s = format!("{} - {}", t("PDF Viewer", "PDF-Betrachter"), z.name);
    if z.gekuerzt {
        // Z20: die Seite ist gekürzt gezeichnet (Zeitgrenze, zu viel Inhalt)
        s += t(" (page incomplete)", " (Seite unvollständig)");
    }
    s
}

fn prozent(z: &Zustand) -> i32 {
    (z.zoom * z.zoom_offen * 100.0).round() as i32
}

/// Ausschnitt der Seite (daneben der Grund des Fensters) in den Bildbereich.
fn seite_zeigen(z: &Zustand) {
    let (aw, ah) = bereich();
    match &z.bild {
        // Zwei-Finger-Zoom läuft: Vorschau aus der gezeichneten Seite
        Some(b) if z.zoom_offen != 1.0 => {
            let f = z.zoom_offen as f32;
            let (mx, my) = (z.vx as f32 + aw as f32 / 2.0, z.vy as f32 + ah as f32 / 2.0);
            // Lage der Seite im Bereich
            let lage = |m: f32, a: i32, n: usize| {
                let null = a as f32 / 2.0 - m * f;
                let von = (null.ceil() as i32).clamp(0, a);
                (von, ((null + n as f32 * f).ceil() as i32).clamp(von, a))
            };
            let ((x0, x1), (y0, y1)) = (lage(mx, aw, b.w), lage(my, ah, b.h));
            rand_malen((x0, y0, x1 - x0, y1 - y0), (aw, ah));
            let punkt =
                |v: i32, m: f32, a: i32, n: usize| ((m + (v as f32 - a as f32 / 2.0) / f).max(0.0) as usize).min(n - 1);
            let spalten: Vec<usize> = (x0..x1).map(|x| punkt(x, mx, aw, b.w)).collect();
            let mut zeile = vec![0u32; spalten.len()];
            for ab in (y0..y1).step_by(32) {
                sys::malen(|m| {
                    for y in ab..(ab + 32).min(y1) {
                        let quelle = &b.px[punkt(y, my, ah, b.h) * b.w..][..b.w];
                        for (p, &x) in zeile.iter_mut().zip(&spalten) {
                            *p = 0xFF00_0000 | quelle[x];
                        }
                        m.bild_alpha(&zeile, zeile.len() as i32, 1, x0, y);
                    }
                });
            }
        }
        // Ausschnitt direkt aus der Seite (Funktion 73 mit Zeilenlänge),
        // ohne Zwischenkopie
        Some(b) => {
            let (ox, oy) = (z.vx.round() as i32, z.vy.round() as i32);
            let (zx, qx) = if ox < 0 { (-ox, 0) } else { (0, ox) };
            let (zy, qy) = if oy < 0 { (-oy, 0) } else { (0, oy) };
            let w = (aw - zx).min(b.w as i32 - qx).max(0);
            let h = (ah - zy).min(b.h as i32 - qy).max(0);
            rand_malen((zx, zy, w, h), (aw, ah));
            // SAFETY: u32-Bildpunkte als Bytes lesen (gleiche Speicherstelle,
            // Länge × 4); Funktion 73 erwartet 32 bpp BGRX, die Seite ist
            // 0xAARRGGBB in Little Endian – Byte 0 = Blau.
            let daten = unsafe { std::slice::from_raw_parts(b.px.as_ptr().cast::<u8>(), b.px.len() * 4) };
            sys::blit(0x2000_0000, [zx, zy, w, h, qx, qy, w, h], daten, b.w * 4);
        }
        // ohne Datei gibt es rechts keine Werkzeuge
        None => hinweis_zeichnen(
            (if z.pdf.is_some() { aw } else { aw + SPALTE }, ah),
            Zeichen::Datei,
            if z.fehler.is_empty() { t("Loading...", "Lädt...") } else { &z.fehler },
        ),
    }
}

fn zeichnen(z: &mut Zustand) {
    let (aw, ah) = bereich();
    let (sw, sh) = bildschirm();
    let t = titel(z);
    let gezeigt = (z.seite, prozent(z));
    sys::neuzeichnen(1);
    // 0x40: Arbeitsbereich nicht füllen (hier füllt ihn die Seite)
    sys::fenster((sw - 1) as u32, (sh - LEISTE_H - 1) as u32, 0x73 << 24 | 0xF0F0F0, 0, Some(&t));
    if z.titel != t {
        sys::titel(&t);
        z.titel = t;
    }
    ui::grund((aw, 0, SPALTE, ah));
    seite_zeigen(z);
    let n = z.seiten();
    if n > 0 {
        // blass, wo es nicht weitergeht
        let art = |an: bool| if an { Art::Normal } else { Art::Aus };
        werkzeug(aw, K_ZURUECK, W_ZURUECK, Ok(Zeichen::Zurueck), art(z.seite > 0));
        // Z20: „+“, wenn die Datei mehr Seiten hat, als gezeigt werden
        stelle_zeichnen(aw, z.seite + 1, n, z.pdf.as_ref().is_some_and(|p| p.seiten_gekuerzt));
        werkzeug(aw, K_WEITER, W_WEITER, Ok(Zeichen::Vor), art(z.seite + 1 < n));
        werkzeug(aw, K_GROSS, W_OBEN, Ok(Zeichen::Plus), art(z.bild.is_some()));
        prozent_zeichnen(aw, gezeigt.1);
        werkzeug(aw, K_KLEIN, W_UNTEN, Ok(Zeichen::Minus), art(z.bild.is_some()));
        STAND.setzen(&format!(
            "{}/{n} {}%{} {}",
            z.seite + 1,
            gezeigt.1,
            if z.gekuerzt { " incomplete" } else { "" },
            z.name
        ));
    } else {
        STAND.setzen(&z.name);
    }
    z.gezeigt = gezeigt;
    sys::neuzeichnen(2);
}

/// Nach Rollen oder während des Zoomens: nur die Seite und der Zoom.
fn seite_neu(z: &mut Zustand) {
    if z.gezeigt.0 != z.seite || z.titel != titel(z) {
        zeichnen(z);
        return;
    }
    sys::neuzeichnen(3);
    seite_zeigen(z);
    let p = prozent(z);
    if p != z.gezeigt.1 {
        prozent_zeichnen(bereich().0, p);
        z.gezeigt.1 = p;
    }
    sys::neuzeichnen(2);
}

/// Y4: Datei blockweise lesen (über MAX_GANZ)
struct DateiQuelle {
    pfad: String,
    groesse: usize,
}

impl pdf::Quelle for DateiQuelle {
    fn laenge(&self) -> usize {
        self.groesse
    }
    fn lesen(&self, pos: usize, buf: &mut [u8]) -> usize {
        let (c, n) = datei::lesen(&self.pfad, pos as u64, buf);
        if c == datei::OK || c == datei::EOF { (n as usize).min(buf.len()) } else { 0 }
    }
}

/// PDF-Datei lesen und öffnen.
pub fn laden(pfad: &str) -> Result<Pdf, String> {
    let mut info = [0u8; 40];
    if datei::info(pfad, &mut info) != datei::OK {
        return Err(t("File not found", "Datei nicht gefunden").to_string());
    }
    let groesse = u64::from_le_bytes(info[32..40].try_into().unwrap_or([0; 8]));
    if groesse > MAX_DATEI {
        return Err(t("File too large (max. 2 GB)", "Datei zu gross (max. 2 GB)").to_string());
    }
    if groesse > MAX_GANZ || !pdf::speicher_reicht(groesse * 2) {
        sys::debug_text(&format!(
            "PDF: {} KB, blockweise gelesen
",
            groesse / 1024
        ));
        return Pdf::oeffnen_quelle(Box::new(DateiQuelle { pfad: pfad.to_string(), groesse: groesse as usize }))
            .map_err(|f| format!("PDF: {f}"));
    }
    let mut d = vec![0u8; groesse as usize];
    let (c, n) = datei::lesen(pfad, 0, &mut d);
    if (c != datei::OK && c != datei::EOF) || u64::from(n) != groesse {
        return Err(t("Read error", "Lesefehler").to_string());
    }
    Pdf::oeffnen(d).map_err(|f| format!("PDF: {f}"))
}

/// Programm „pdfbetrachter“ (Parameter: Pfad der PDF-Datei).
pub fn programm() {
    let mut pfad = kern::argumente();
    if pfad.is_empty() {
        match kolibri::dialog::datei_waehlen(kolibri::dialog::PDF, (10, 10)) {
            Some(p) => pfad = p,
            None => sys::ende(),
        }
    }
    let name = pfad.rsplit('/').next().unwrap_or(&pfad).to_string();
    let mut z = Zustand {
        name,
        pdf: None,
        seite: 0,
        zoom: 1.0,
        bild: None,
        vx: 0.0,
        vy: 0.0,
        fehler: String::new(),
        wisch_x: 0,
        wisch_t: 0,
        ueber: 0,
        wisch_fertig: false,
        wisch_sperre: 0,
        zoom_offen: 1.0,
        zoom_t: 0,
        gekuerzt: false,
        titel: String::new(),
        gezeigt: (usize::MAX, 0),
    };
    let t0 = sys::zeit_ns();
    match laden(&pfad) {
        Ok(p) => {
            sys::debug_text(&format!(
                "PDF: {pfad}: {} Seiten, geöffnet in {} ms\n",
                p.seiten.len(),
                (sys::zeit_ns() - t0) / 1_000_000
            ));
            z.pdf = Some(p);
            z.seite_zeichnen();
        }
        Err(f) => {
            sys::debug_text(&format!("PDF: {pfad}: {f}\n"));
            z.fehler = f;
        }
    }
    sys::maske(0x27);
    loop {
        let ereignis = if z.zoom_offen != 1.0 { sys::warte_ereignis_max(5) } else { sys::warte_ereignis() };
        // Finger ruhen: Zoom übernehmen und die Seite neu zeichnen
        if z.zoom_offen != 1.0 && sys::zeitzaehler().wrapping_sub(z.zoom_t) >= ZOOM_RUHE {
            let f = std::mem::replace(&mut z.zoom_offen, 1.0);
            z.zoomen(f);
            zeichnen(&mut z);
        }
        match ereignis {
            1 => zeichnen(&mut z),
            3 => {
                match sys::knopf_id() >> 8 {
                    1 => sys::ende(),
                    K_ZURUECK => z.gehe_zu(z.seite as isize - 1, false),
                    K_WEITER => z.gehe_zu(z.seite as isize + 1, false),
                    K_GROSS => z.zoomen(1.25),
                    K_KLEIN => z.zoomen(0.8),
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                let mut neu = false;
                let (zf, _, _) = sys::zoom_holen();
                if zf != 1000 && z.bild.is_some() {
                    // nur sammeln (Vorschau); gezeichnet wird, wenn die
                    // Finger ruhen – sonst je Schritt eine ganze Seite
                    z.zoom_offen = (z.zoom_offen * f64::from(zf) / 1000.0).clamp(0.5 / z.zoom, 3.0 / z.zoom);
                    z.zoom_t = sys::zeitzaehler();
                    neu = true;
                }
                let (sx, sy) = sys::rollen();
                if sy != 0 && z.bild.is_some() {
                    let (_, ah) = bereich();
                    let alt = z.vy;
                    z.vy += f64::from(sy);
                    z.begrenzen();
                    // am Ende der Seite weiter auf die nächste bzw. vorige
                    let h = z.bild.as_ref().map_or(0.0, |b| b.h as f64);
                    if (z.vy - alt).abs() < 0.5 && h > 0.0 {
                        z.ueber += sy;
                        if z.ueber >= SCROLL_SCHRITT && z.vy >= h - f64::from(ah) - 0.5 {
                            z.ueber = 0;
                            z.gehe_zu(z.seite as isize + 1, false);
                        } else if z.ueber <= -SCROLL_SCHRITT && z.vy <= 0.5 {
                            z.ueber = 0;
                            z.gehe_zu(z.seite as isize - 1, true);
                        }
                    } else {
                        z.ueber = 0;
                    }
                    neu = true;
                }
                if sx != 0 && z.bild.is_some() {
                    let jetzt = sys::zeitzaehler();
                    if jetzt.wrapping_sub(z.wisch_t) > 30 {
                        z.wisch_x = 0;
                        z.wisch_fertig = false;
                    }
                    z.wisch_t = jetzt;
                    let breit = z.bild.as_ref().is_some_and(|b| b.w as i32 > bereich().0);
                    if breit {
                        z.vx += f64::from(sx);
                        z.begrenzen();
                        neu = true;
                    } else {
                        z.wisch_x += sx;
                        let gesperrt = (jetzt.wrapping_sub(z.wisch_sperre) as i32) < 0;
                        if !z.wisch_fertig && !gesperrt && z.wisch_x.abs() >= 5 * SCROLL_SCHRITT {
                            z.wisch_fertig = true;
                            z.gehe_zu(z.seite as isize + z.wisch_x.signum() as isize, false);
                            zeichnen(&mut z);
                            z.wisch_sperre = sys::zeitzaehler().wrapping_add(30);
                            z.wisch_t = sys::zeitzaehler();
                        }
                    }
                }
                if neu {
                    seite_neu(&mut z);
                }
            }
            _ => {}
        }
    }
}
