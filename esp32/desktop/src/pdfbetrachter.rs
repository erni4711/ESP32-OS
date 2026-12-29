//! PDF-Betrachter („Wenn Zeit bleibt“) – Seiten aus `crate::pdf`, im Stil
//! des Bildbetrachters.
//!
//! Touch: Wischen nach oben/unten rollt die Seite (am Ende weiter auf die
//! nächste bzw. vorige Seite), nach links/rechts blättert; zwei Finger
//! zoomen. Rechts die Werkzeugspalte des Bildbetrachters: Seite zurück,
//! Seitenzahl (ein Tipp darauf fragt nach der Seite), Seite weiter, „+“,
//! Zoom, „−“. Beim Öffnen geht es dort weiter, wo zuletzt gelesen wurde. Parameter: Pfad der PDF-Datei
//! (vom Dateimanager); ohne Parameter Dateidialog.
//!
//! H4: Die Seite entsteht in Gerätepunkten. Passt sie so nicht am Stück in
//! den Speicher (stark vergrössert), gibt es davon ein Stück um die Ansicht
//! herum und beim Rollen das nächste. Im Massstab 1 begrenzt wie früher der
//! Speicher den Zoom.
//!
//! H6: Schieben, Schwung und Gummiband führt der Kern gleich aus der
//! gerechneten Seite ([`kern::schau`]); hier kommt erst wieder an, wo sie
//! stehen blieb, dass ein Stück nicht reicht oder dass es weitergehen soll.

use crate::bildbetrachter::{
    Doppeltipp, SPALTE, W_OBEN, W_UNTEN, W_WEITER, W_ZURUECK, hinweis_zeichnen, prozent_zeichnen, rand_malen,
    reihen_zeigen, stelle_zeichnen, werkzeug,
};
use crate::filter::{Filter, Quelle};
use crate::gesten::SCROLL_SCHRITT;
use crate::pdf::{self, Leinwand, Pdf, Stueck};
use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Art, Zeichen};
use kern::schau::{self, Ausschnitt, Auftrag, Vorlage};
use kern::sprache::t;
use kern::{blaettern, datei, sys};

pub const K_ZURUECK: u32 = 2;
pub const K_WEITER: u32 = 3;
pub const K_GROSS: u32 = 4;
pub const K_KLEIN: u32 = 5;
pub const K_SEITE: u32 = 6;
/// Grösste Datei, die ganz im Speicher bleibt (grössere werden blockweise
/// aus der Datei gelesen, Y4), und grösste gezeichnete Seite (Bildpunkte,
/// 4 Byte je Punkt). Heap 8 MB: Datei 4 MB, Seite in Seitenbreite (A4)
/// 1,8 MB, der Rest für Bilder und Objektströme.
const MAX_GANZ: u64 = 4 << 20;
/// Grösste Datei überhaupt (Versätze im PDF bleiben unter 2 GB)
const MAX_DATEI: u64 = 2 << 30;
const MAX_SEITE_PX: f64 = 1_200_000.0;
/// H4: ebenso in Gerätepunkten, 2 Byte je Punkt (derselbe Speicher): auf dem
/// Waveshare eine A4-Seite in voller Breite am Stück (1156 × 1635).
const MAX_STUECK_PX: f64 = 2_400_000.0;
/// Frei zu haltender Speicher für die Bilder einer Seite.
const RESERVE_BILDER: f64 = 1_500_000.0;

/// Grösste Seite (Bildpunkte), die gerade in den Speicher passt.
/// Z20: Zahl der gezeichneten Seiten seit dem Start (Diagnose und Tests:
/// ein Zoom an der Speichergrenze zeichnet nicht neu).
pub static GEZEICHNET: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Wo in welcher Datei zuletzt gelesen wurde, die neuste zuerst: Zeilen
/// „Seite Grösse Pfad“.
const LESEZEICHEN: &str = "/sys/settings/pdfseiten.txt";
const LESEZEICHEN_MAX: usize = 12;

fn lesezeichen() -> String {
    crate::dateimanager::nachholen(LESEZEICHEN);
    crate::notizen::anfang(LESEZEICHEN, 4096).unwrap_or_default()
}

/// Die gemerkte Seite; `datei` = „Grösse Pfad“ (eine andere Datei gleichen
/// Namens beginnt vorn).
fn gemerkte_seite(datei: &str) -> usize {
    lesezeichen().lines().filter_map(|l| l.split_once(' ')).find(|l| l.1 == datei).and_then(|l| l.0.parse().ok()).unwrap_or(0)
}

fn seite_merken(datei: &str, seite: usize) {
    let alt = lesezeichen();
    let mut neu = if seite > 0 { format!("{seite} {datei}\n") } else { String::new() };
    for l in alt.lines().filter(|l| l.split_once(' ').is_some_and(|l| l.1 != datei)).take(LESEZEICHEN_MAX - 1) {
        neu.push_str(l);
        neu.push('\n');
    }
    if neu != alt {
        crate::dateimanager::ersetzen(LESEZEICHEN, neu.as_bytes());
    }
}

/// K282: Suche nach einem Text, eine Seite nach der anderen.
struct Suche {
    text: String,
    seite: usize,
    /// so viele Seiten noch
    rest: usize,
    /// auf der ersten Seite erst nach so vielen Fundstellen
    ab: usize,
}

/// Zu welcher Seite, oder welcher Text?
fn seite_waehlen(z: &mut Zustand) {
    let n = z.seiten();
    let frage = format!("{} (1–{n}) {}", t("Page", "Seite"), t("or text to find", "oder Suchtext"));
    // (nach einem Fund steht der Text da: OK sucht die nächste Stelle)
    let gefunden = z.fund.as_ref().filter(|f| f.1 == z.seite).cloned();
    let vorgabe = gefunden.as_ref().map_or_else(|| (z.seite + 1).to_string(), |f| f.0.clone());
    let Some(s) = crate::dateimanager::name_dialog(&frage, &vorgabe) else { return };
    if let Ok(k) = s.parse::<usize>()
        && (k <= n || gefunden.is_none())
    {
        z.fund = None;
        return z.gehe_zu(k.clamp(1, n) as isize - 1, 0.0);
    }
    let ab = gefunden.filter(|f| f.0 == s).map_or(0, |f| f.2 + 1);
    z.suche = Some(Suche { text: s, seite: z.seite, rest: n + 1, ab });
}

/// Die nächste Seite durchsuchen; true: Es gibt etwas Neues zu sehen.
fn weitersuchen(z: &mut Zustand) -> bool {
    let (Some(mut s), Some(p)) = (z.suche.take(), z.pdf.as_ref()) else { return false };
    let texte = pdf::seitentext(p, s.seite);
    let funde = pdf::fundstellen(&texte, &pdf::suchtext(&s.text));
    if let Some(t) = funde.get(s.ab).and_then(|f| texte.get(f[0].0 as usize)) {
        // ein Drittel des Bereichs darüber
        let oben = (t.y - t.h) * z.grundskala_von(s.seite) * z.zoom - f64::from(bereich_geraet().1) / 3.0;
        z.fund = Some((s.text, s.seite, s.ab));
        z.gehe_zu(s.seite as isize, oben);
        return true;
    }
    s.rest -= 1;
    if s.rest == 0 {
        z.fund = None;
        crate::notify::warnung(t("Not found", "Nicht gefunden"), &s.text);
        return true;
    }
    (s.seite, s.ab) = ((s.seite + 1) % z.seiten().max(1), 0);
    z.suche = Some(s);
    false
}

fn seiten_grenze() -> f64 {
    let am_stueck = sys::programm_speicher_groesster_block().map_or(f64::MAX, |g| g as f64);
    let frei = sys::programm_speicher_frei().map_or(f64::MAX, |f| f as f64 - RESERVE_BILDER);
    MAX_SEITE_PX.min(am_stueck.min(frei) / 4.0).max(100_000.0)
}

/// H4: grösstes Stück einer Seite in Gerätepunkten.
fn stueck_grenze() -> f64 {
    let am_stueck = sys::programm_speicher_groesster_block().map_or(f64::MAX, |g| g as f64 - 80.0 * 1024.0);
    let frei = sys::programm_speicher_frei().map_or(f64::MAX, |f| f as f64 - RESERVE_BILDER);
    MAX_STUECK_PX.min(am_stueck.min(frei) / 2.0).max(100_000.0)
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

struct Zustand {
    name: String,
    pdf: Option<Pdf>,
    seite: usize,
    /// Zoom gegenüber „Seitenbreite = Bereich“ (1.0)
    zoom: f64,
    /// Massstab 1: die ganze Seite
    bild: Option<Leinwand>,
    /// H4: die Seite oder ein Stück davon in Gerätepunkten
    vorlage: Option<Vorlage>,
    /// Grösse der ganzen Seite im jetzigen Zoom (Gerätepunkte)
    masse: (f64, f64),
    /// H4: Dieses Stück der Seite liegt in `vorlage` (rechts bis zur nächsten
    /// geraden Breite, auch über die Seite hinaus), mit so vielen Bildpunkten
    /// je Gerätepunkt (unter 1 nur, wenn der Speicher sonst nicht einmal für
    /// die Ansicht reicht)
    stueck: Stueck,
    dichte: f64,
    /// Ausschnitt (Gerätepunkte der gezeichneten Seite)
    vx: f64,
    vy: f64,
    fehler: String,
    wisch_x: i32,
    wisch_t: u32,
    /// Von dieser Seite kam der Finger zuletzt: Nummer, Zoom, Ausschnitt.
    /// Federt sie zurück, steht sie wieder dort.
    zuletzt: (usize, f64, f64),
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
    suche: Option<Suche>,
    /// Letzter Fund: Text, Seite, der wievielte dort (gelb hinterlegt)
    fund: Option<(String, usize, usize)>,
    /// Gezeichnet: Titel, Seite und Prozent (ändern sie sich nicht, bleibt
    /// beim Rollen alles neben der Seite stehen)
    titel: String,
    gezeigt: (usize, i32),
}

/// So weit (Punkte) über das Ende gezogen, geht es zur nächsten Seite.
const WEITER: i32 = 3 * SCROLL_SCHRITT;

/// So lange (Hundertstel) ohne Zoom-Schritt, dann wird neu gezeichnet.
const ZOOM_RUHE: u32 = 25;

impl Zustand {
    /// Bildpunkte je Punkt der Seite, damit sie im Zoom 1 den Bereich füllt.
    fn grundskala(&self) -> f64 {
        self.grundskala_von(self.seite)
    }

    fn grundskala_von(&self, seite: usize) -> f64 {
        let masse = self.pdf.as_ref().and_then(|p| pdf::seite_masse(p, seite, 1.0));
        f64::from(bereich_geraet().0) / masse.map_or(1.0, |m| m.0.max(1.0))
    }

    /// Seite im jetzigen Zoom: im Massstab 1 gleich ganz gezeichnet, sonst
    /// folgt [`Zustand::nachzeichnen`], sobald der Ausschnitt feststeht.
    fn seite_zeichnen(&mut self) {
        (self.bild, self.vorlage) = (None, None);
        self.gekuerzt = false;
        let Some(p) = &self.pdf else { return };
        let Some((pw, ph)) = pdf::seite_masse(p, self.seite, 1.0) else { return };
        // Seitenbreite = Bereich, mal Zoom; nicht grösser als der Speicher
        // erlaubt (dann bleibt der Zoom kleiner)
        let mut skala = self.grundskala() * self.zoom;
        if !kern::mass::display().eins() {
            self.masse = ((pw * skala).round().max(1.0), (ph * skala).round().max(1.0));
            self.begrenzen();
            return;
        }
        let (aw, _) = bereich();
        let flaeche = pw * ph * skala * skala;
        let grenze = seiten_grenze();
        if flaeche > grenze {
            skala *= (grenze / flaeche).sqrt();
            self.zoom = skala * pw.max(1.0) / aw as f64;
        }
        let t0 = sys::zeit_ns();
        GEZEICHNET.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        let r = pdf::seite_zeichnen_voll(p, self.seite, skala, &pdf::systemschrift);
        self.uebernehmen(r, t0);
        if let Some(b) = &self.bild {
            self.masse = (b.w as f64, b.h as f64);
        }
        self.begrenzen();
    }

    /// Gezeichnete Seite (oder ein Stück davon) übernehmen.
    fn uebernehmen(&mut self, r: Result<(Leinwand, Vec<pdf::TextStueck>, bool), String>, t0: u64) {
        match r {
            Ok((mut l, texte, gekuerzt)) => {
                sys::debug_text(&format!(
                    "PDF: Seite {}/{} {}x{} in {} ms, {} Textstücke\n",
                    self.seite + 1,
                    self.seiten(),
                    l.w,
                    l.h,
                    (sys::zeit_ns() - t0) / 1_000_000,
                    texte.len()
                ));
                if let Some(f) = self.fund.as_ref().filter(|f| f.1 == self.seite) {
                    pdf::markieren(&mut l, &texte, &pdf::suchtext(&f.0));
                }
                if kern::mass::display().eins() {
                    self.bild = Some(l);
                } else {
                    self.vorlage = Some(Vorlage::neu(std::mem::take(&mut l.px565), l.w, l.h));
                }
                self.gekuerzt = gekuerzt;
                self.fehler.clear();
            }
            Err(f) => self.fehler = f,
        }
    }

    /// Gibt es eine Seite zu sehen?
    fn da(&self) -> bool {
        self.bild.is_some() || self.vorlage.is_some()
    }

    /// Der Kern hat die Seite hierhin geschoben.
    fn geschoben(&mut self, (x, y): (i32, i32)) {
        let (aw, ah) = bereich_geraet();
        if self.masse.0 > f64::from(aw) {
            self.vx = f64::from(x);
        }
        if self.masse.1 > f64::from(ah) {
            self.vy = f64::from(y);
        }
    }

    /// H6: Was der Bildbereich zeigt, für den Kern, und wo es dort beginnt;
    /// None, solange er es nicht Punkt für Punkt übernehmen kann.
    fn ausschnitt(&self) -> Option<(Ausschnitt, (i32, i32))> {
        if self.zoom_offen != 1.0 || self.dichte != 1.0 {
            return None;
        }
        let ((aw, ah), s) = (bereich_geraet(), &self.stueck);
        let (w, h) = (self.masse.0 as i32, self.masse.1 as i32);
        let (vx, vy) = (self.vx.round() as i32, self.vy.round() as i32);
        let (sx, sy, sw, sh) = (s.x as i32, s.y as i32, s.w as i32, s.h as i32);
        // Neben einer schmalen Seite bewegt sich nichts; über und unter ihr
        // schon: Sie gibt dem Finger nach, bevor es weiterblättert
        let a = Ausschnitt {
            seite: self.seite as u32,
            l: ((-vx).max(0), 0, w.min(aw), ah),
            ganz: (w, h.max(ah)),
            bild: (sx, (-vy).max(0) + sy, sw.min(w - sx), sh.min(h - sy)),
            mehr: [sx > 0, sy > 0, sx + sw < w, sy + sh < h],
            weiter: if self.seiten() > 1 { WEITER } else { 0 },
        };
        Some((a, (vx.max(0), vy.max(0))))
    }

    /// H4: Sichtbarer Teil der Seite (Gerätepunkte): links, oben, Breite, Höhe.
    fn sicht(&self) -> (f64, f64, f64, f64) {
        let (aw, ah) = bereich_geraet();
        let (x, y) = (self.vx.round().max(0.0), self.vy.round().max(0.0));
        (x, y, f64::from(aw).min(self.masse.0 - x), f64::from(ah).min(self.masse.1 - y))
    }

    /// H4: Fehlt in `vorlage` etwas von dem, was zu sehen ist, die Seite neu
    /// zeichnen – ganz, wenn sie in den Speicher passt, sonst das Stück um
    /// die Ansicht, weiter in die Richtung, in die es geht. `wohin`: Dorthin
    /// (−1, 0, 1) fehlt gleich etwas, quer und hoch.
    fn nachzeichnen(&mut self, wohin: (i32, i32)) {
        if kern::mass::display().eins() || self.pdf.is_none() {
            return;
        }
        let (x, y, w, h) = self.sicht();
        let d = self.dichte;
        let da = |von: f64, n: f64, ab: usize, len: usize| (von * d).floor() >= ab as f64 && ((von + n) * d).floor() <= (ab + len) as f64;
        let s = self.stueck;
        if wohin == (0, 0) && self.vorlage.is_some() && da(x, w, s.x, s.w) && da(y, h, s.y, s.h) {
            return;
        }
        let hoch = wohin.1 < 0 || self.vorlage.is_some() && wohin.1 == 0 && y * d < s.y as f64;
        // (erst weg damit, für beide reicht der Speicher nicht)
        self.vorlage = None;
        let grenze = stueck_grenze();
        // eine halbe Ansicht mehr, sonst entstünde bei jedem Rollen alles neu
        self.dichte = (grenze / ((w + 2.0) * (1.5 * h + 2.0))).sqrt().min(1.0);
        let d = self.dichte;
        let (gw, gh) = ((self.masse.0 * d).round().max(1.0), (self.masse.1 * d).round().max(1.0));
        // so breit wie die Seite, solange es in der Höhe für zweieinhalb
        // Ansichten reicht (meist wird nach unten gerollt); fehlte es an der
        // Seite, für eineinviertel
        let hoehen = if wohin.0 == 0 { 2.5 } else { 1.25 };
        let sw = gw.min((grenze / (hoehen * (h * d + 2.0))).floor()).max(((w * d).ceil() + 1.0).min(gw));
        // (gerade Zeilen holt die DMA schneller, siehe [`Vorlage::neu`])
        let sw = (sw as usize).next_multiple_of(64) as f64;
        let sh = gh.min((grenze / sw).floor()).max(1.0);
        let vor = if hoch { 0.8 } else { 0.2 };
        let quer = [0.8, 0.5, 0.2][(wohin.0 + 1) as usize];
        let ab = |von: f64, n: f64, teil: f64, stueck: f64, ganz: f64| (von * d - (stueck - n * d) * teil).floor().clamp(0.0, (ganz - stueck).max(0.0)) as usize;
        self.stueck = Stueck { x: ab(x, w, quer, sw, gw), y: ab(y, h, vor, sh, gh), w: sw as usize, h: sh as usize };
        let Some(p) = &self.pdf else { return };
        let t0 = sys::zeit_ns();
        GEZEICHNET.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        let r = pdf::stueck_zeichnen(p, self.seite, self.grundskala() * self.zoom * d, self.stueck, &pdf::systemschrift);
        self.uebernehmen(r, t0);
    }

    fn begrenzen(&mut self) {
        let (aw, ah) = bereich_geraet();
        if self.da() || !kern::mass::display().eins() {
            let (w, h) = self.masse;
            self.vx = if w <= aw as f64 { -(aw as f64 - w) / 2.0 } else { self.vx.clamp(0.0, w - aw as f64) };
            self.vy = if h <= ah as f64 { -(ah as f64 - h) / 2.0 } else { self.vy.clamp(0.0, h - ah as f64) };
        }
    }

    fn seiten(&self) -> usize {
        self.pdf.as_ref().map_or(0, |p| p.seiten.len())
    }

    /// Zur Seite `i`, ab der Höhe `vy`.
    fn gehe_zu(&mut self, i: isize, vy: f64) {
        let n = self.seiten() as isize;
        if n == 0 || i < 0 || i >= n {
            return;
        }
        self.seite = i as usize;
        self.seite_zeichnen();
        self.vy = vy;
        self.begrenzen();
        self.nachzeichnen((0, 0));
    }

    /// Der Finger blättert um `n` Seiten.
    fn umblaettern(&mut self, n: i32) {
        let i = self.seite as isize + n as isize;
        let vor = std::mem::replace(&mut self.zuletzt, (self.seite, self.zoom, self.vy));
        self.gehe_zu(i, if (vor.0 as isize, vor.1) == (i, self.zoom) { vor.2 } else { 0.0 });
    }

    /// Ist die Seite breiter als der Bereich?
    fn breit(&self) -> bool {
        self.masse.0 as i32 > bereich_geraet().0
    }

    /// Z20: grösster Zoom, den der Speicher für diese Seite erlaubt (gleiche
    /// Rechnung wie in `seite_zeichnen`).
    fn zoom_grenze(&self) -> f64 {
        if !kern::mass::display().eins() {
            return 3.0;
        }
        let Some((pw, ph)) = self.pdf.as_ref().and_then(|p| pdf::seite_masse(p, self.seite, 1.0)) else { return 3.0 };
        let (aw, _) = bereich();
        (seiten_grenze() / (pw * ph).max(1.0)).sqrt() * pw.max(1.0) / aw as f64
    }

    fn zoomen(&mut self, f: f64) {
        // Mitte des Ausschnitts festhalten
        let (aw, ah) = bereich_geraet();
        self.zoomen_bei(f, (f64::from(aw) / 2.0, f64::from(ah) / 2.0));
    }

    /// Zoom mit festem Punkt (Gerätepunkte im Bereich).
    fn zoomen_bei(&mut self, f: f64, (px, py): (f64, f64)) {
        let alt = self.zoom;
        // Z20: der Speicher begrenzt den Zoom. Steht er schon an der Grenze,
        // nicht die ganze Seite neu zeichnen, nur um wieder dort zu landen
        self.zoom = (self.zoom * f).clamp(0.5, 3.0).min(self.zoom_grenze().max(alt));
        if (self.zoom - alt).abs() < alt * 1e-3 {
            self.zoom = alt;
            return;
        }
        let (mx, my) = (self.vx + px, self.vy + py);
        self.seite_zeichnen();
        let k = self.zoom / alt;
        self.vx = mx * k - px;
        self.vy = my * k - py;
        self.begrenzen();
        self.nachzeichnen((0, 0));
    }
}

/// Zuletzt gezeigt: „1/3 100% bericht.pdf“ (für Tests).
static STAND: crate::Textmerker = crate::Textmerker::neu();

pub fn stand() -> String {
    STAND.holen()
}

fn titel(z: &Zustand) -> String {
    let mut s = crate::dateititel(t("PDF Viewer", "PDF-Betrachter"), &z.name);
    if let Some(f) = &z.suche {
        s = format!("{} „{}“", t("Searching for", "Suche"), f.text);
    }
    if z.gekuerzt {
        // Z20: die Seite ist gekürzt gezeichnet (Zeitgrenze, zu viel Inhalt)
        s += t(" (page incomplete)", " (Seite unvollständig)");
    }
    s
}

fn prozent(z: &Zustand) -> i32 {
    (z.zoom * z.zoom_offen * 100.0).round() as i32
}

/// H4: Ausschnitt aus dem gezeichneten Stück in den Bildbereich, auch
/// vergrössert (Zoom mit zwei Fingern läuft, oder der Speicher war knapp).
fn stueck_zeigen(z: &Zustand, v: &Vorlage) {
    let ((aw, ah), (vw, vh)) = (bereich_geraet(), v.masse());
    let f = z.zoom_offen;
    let ruhig = f == 1.0;
    // Lage der Seite im Bereich
    let lage = |v: f64, a: i32, n: f64| {
        let null = if ruhig { -v.round() } else { f64::from(a) / 2.0 - (v + f64::from(a) / 2.0) * f };
        let von = (null.ceil() as i32).clamp(0, a);
        (null, von, ((null + n * f).ceil() as i32).clamp(von, a))
    };
    let ((nx, x0, x1), (ny, y0, y1)) = (lage(z.vx, aw, z.masse.0), lage(z.vy, ah, z.masse.1));
    rand_malen((x0, y0, x1 - x0, y1 - y0), bereich());
    let breite = (x1 - x0) as usize;
    if breite == 0 {
        return;
    }
    let genau = ruhig && z.dichte == 1.0;
    // davon liegt im Stück (daneben, nur beim Zoomen, vorerst weiss)
    let s = &z.stueck;
    let teil = |null: f64, ab: usize, len: usize, von: i32, bis: i32| {
        let k = |v: usize| null + v as f64 / z.dichte * f;
        let a = (k(ab).ceil() as i32).clamp(von, bis);
        (a, (k(ab + len).ceil() as i32).clamp(a, bis))
    };
    let ((sx0, sx1), (sy0, sy1)) = (teil(nx, s.x, s.w, x0, x1), teil(ny, s.y, s.h, y0, y1));
    if genau && (sx0, sx1, sy0, sy1) == (x0, x1, y0, y1) {
        // Beim Verschieben liegt alles schon da, Punkt für Punkt: ohne Umweg
        // ins Fenster (sonst ginge jeder zweimal durch den langsamen Speicher)
        let (qx, qy) = ((f64::from(x0) - nx) as usize - s.x, (f64::from(y0) - ny) as usize - s.y);
        let mut reihen = (y0..y1).zip(v.px()[qy * vw..].chunks_exact(vw));
        for _ in (y0..y1).step_by(64) {
            sys::malen(|m| m.geraet(|m, _| reihen.by_ref().take(64).for_each(|(y, r)| m.zeile565(x0, y, &r[qx..][..breite]))));
        }
        if let Some((a, versatz)) = z.ausschnitt() {
            schau::anmelden(v, a, versatz);
        }
        return;
    }
    let schritt = z.dichte / f;
    let von = |null: f64, ab: usize| -null * schritt - ab as f64;
    let mut filter = (!genau).then(|| Filter::neu(Quelle::Rgb565(v.px()), (vw, vh), (von(nx, s.x), schritt), (von(ny, s.y), schritt), (sx0, (sx1 - sx0) as usize), !ruhig));
    let mut roh = vec![0u32; if genau { 0 } else { (sx1 - sx0) as usize }];
    const STREIFEN: i32 = 16;
    let mut streifen = vec![0u16; breite * STREIFEN as usize];
    for ab in (y0..y1).step_by(STREIFEN as usize) {
        let reihen = &mut streifen[..breite * STREIFEN.min(y1 - ab) as usize];
        for (y, reihe) in (ab..).zip(reihen.chunks_exact_mut(breite)) {
            reihe.fill(0xFFFF);
            if !(sy0..sy1).contains(&y) || sx0 == sx1 {
                continue;
            }
            let ziel = &mut reihe[(sx0 - x0) as usize..(sx1 - x0) as usize];
            if let Some(f) = &mut filter {
                f.zeile(y, &mut roh);
                ziel.iter_mut().zip(&roh).for_each(|(p, &c)| *p = kern::grafik::zu565(c));
            } else {
                let (qx, qy) = ((f64::from(sx0) - nx) as usize - s.x, (f64::from(y) - ny) as usize - s.y);
                ziel.copy_from_slice(&v.px()[qy * vw + qx..][..ziel.len()]);
            }
        }
        reihen_zeigen(reihen, x0, ab, breite);
    }
}

/// Ausschnitt der Seite (daneben der Grund des Fensters) in den Bildbereich.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn seite_zeigen(z: &Zustand) {
    let (aw, ah) = bereich();
    if let Some(v) = &z.vorlage {
        return stueck_zeigen(z, v);
    }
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

/// Ist die Seite nicht breiter als der Bereich, hängt sie quer am Finger, und
/// die nächste kommt daneben nach ([`kern::blaettern`]).
fn seite_anmelden(z: &Zustand) {
    let ((aw, ah), (gw, gh), n) = (bereich(), bereich_geraet(), z.seiten());
    if n < 2 || !z.da() || z.zoom_offen != 1.0 || z.breit() {
        return blaettern::abmelden();
    }
    let teil = |v: f64, a: i32, n: f64| {
        let null = -v.round();
        let von = (null.ceil() as i32).clamp(0, a);
        (von, ((null + n).ceil() as i32).clamp(von, a))
    };
    let ((x0, x1), (y0, y1)) = (teil(z.vx, gw, z.masse.0), teil(z.vy, gh, z.masse.1));
    blaettern::anmelden((0, 0, aw, ah), z.seite > 0, z.seite + 1 < n, None);
    blaettern::bogen((x0, y0, x1 - x0, y1 - y0), Some(0xFFFFFF));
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
    seite_anmelden(z);
    let n = z.seiten();
    if n > 0 {
        // blass, wo es nicht weitergeht
        let art = |an: bool| if an { Art::Normal } else { Art::Aus };
        werkzeug(aw, K_ZURUECK, W_ZURUECK, Ok(Zeichen::Zurueck), art(z.seite > 0));
        // Z20: „+“, wenn die Datei mehr Seiten hat, als gezeigt werden
        if n > 1 {
            if !kern::thema::oldschool() {
                sys::malen(|m| ui::z_schleier(m, (aw + 7, 48, 44, 35), ui::KNOPF_R, ui::farben().fuellung));
            }
            ui::ziel(K_SEITE, (aw, 45, SPALTE, 40));
        }
        stelle_zeichnen(aw, z.seite + 1, n, z.pdf.as_ref().is_some_and(|p| p.seiten_gekuerzt));
        werkzeug(aw, K_WEITER, W_WEITER, Ok(Zeichen::Vor), art(z.seite + 1 < n));
        werkzeug(aw, K_GROSS, W_OBEN, Ok(Zeichen::Plus), art(z.da()));
        prozent_zeichnen(aw, gezeigt.1);
        werkzeug(aw, K_KLEIN, W_UNTEN, Ok(Zeichen::Minus), art(z.da()));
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
    seite_anmelden(z);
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
        return Err(t("The file can't be read", "Die Datei lässt sich nicht lesen").to_string());
    }
    Pdf::oeffnen(d)
}

/// Programm „pdfbetrachter“ (Parameter: Pfad der PDF-Datei).
pub fn programm() {
    // (richtet sich nach dem freien Platz: Seiten, Schriften, Bilder)
    sys::speicher_behalten(lauf);
}

fn lauf() {
    let mut pfad = kern::argumente();
    if pfad.is_empty() {
        match kolibri::dialog::datei_waehlen(kolibri::dialog::PDF, (10, 10)) {
            Some(p) => pfad = p,
            None => sys::ende(),
        }
    }
    let name = pfad.rsplit('/').next().unwrap_or(&pfad).to_string();
    let mut z = Zustand { name, pdf: None, seite: 0, zoom: 1.0, bild: None, vorlage: None, masse: (0.0, 0.0), stueck: Stueck::default(), dichte: 1.0, vx: 0.0, vy: 0.0, fehler: String::new(), wisch_x: 0, wisch_t: 0, zuletzt: (usize::MAX, 1.0, 0.0), ueber: 0, wisch_fertig: false, wisch_sperre: 0, zoom_offen: 1.0, zoom_t: 0, gekuerzt: false, suche: None, fund: None, titel: String::new(), gezeigt: (usize::MAX, 0) };
    let t0 = sys::zeit_ns();
    let mut b = [0u8; 40];
    datei::info(&pfad, &mut b);
    let groesse: [u8; 8] = b[32..].try_into().unwrap_or_default();
    let datei = format!("{} {}", u64::from_le_bytes(groesse), kolibri::orte::einheitlich(&pfad));
    match laden(&pfad) {
        Ok(p) => {
            sys::debug_text(&format!(
                "PDF: {pfad}: {} Seiten, geöffnet in {} ms\n",
                p.seiten.len(),
                (sys::zeit_ns() - t0) / 1_000_000
            ));
            z.seite = gemerkte_seite(&datei).min(p.seiten.len().saturating_sub(1));
            z.pdf = Some(p);
            z.seite_zeichnen();
            z.nachzeichnen((0, 0));
        }
        Err(f) => {
            sys::debug_text(&format!("PDF: {pfad}: {f}\n"));
            z.fehler = f;
        }
    }
    let faktor = f64::from(kern::mass::display().faktor());
    sys::maske(0x27);
    let mut gemerkt = z.seite;
    let mut doppelt = Doppeltipp::neu();
    loop {
        // (die Seite merken, sobald jemand eine Weile darauf bleibt)
        let ereignis = match () {
            _ if z.suche.is_some() => sys::warte_ereignis_max(1),
            _ if z.zoom_offen != 1.0 => sys::warte_ereignis_max(5),
            _ if gemerkt != z.seite => sys::warte_ereignis_max(2000),
            _ => sys::warte_ereignis(),
        };
        if ereignis == 0 && gemerkt != z.seite && z.zoom_offen == 1.0 {
            gemerkt = z.seite;
            seite_merken(&datei, gemerkt);
        }
        // Finger ruhen: Zoom übernehmen und die Seite neu zeichnen
        if z.zoom_offen != 1.0 && sys::zeitzaehler().wrapping_sub(z.zoom_t) >= ZOOM_RUHE {
            let f = std::mem::replace(&mut z.zoom_offen, 1.0);
            z.zoomen(f);
            zeichnen(&mut z);
        }
        // (jeder Knopf bricht die Suche ab. Der Finger nicht: Vom OK im Dialog
        // kommt noch ein Ereignis nach, das sie sonst gleich beendete)
        match ereignis {
            0 if z.suche.is_some() => {
                if weitersuchen(&mut z) {
                    zeichnen(&mut z);
                }
                continue;
            }
            3 => z.suche = None,
            _ => {}
        }
        match ereignis {
            1 => zeichnen(&mut z),
            3 => {
                match sys::knopf_id() >> 8 {
                    1 => {
                        if gemerkt != z.seite {
                            seite_merken(&datei, z.seite);
                        }
                        sys::ende()
                    }
                    // (die alte Seite geht schon, während die neue entsteht;
                    // so lange liegt dort ein leeres Blatt)
                    k @ (K_ZURUECK | K_WEITER) => {
                        let n = if k == K_WEITER { 1 } else { -1 };
                        if (0..z.seiten() as i32).contains(&(z.seite as i32 + n)) {
                            blaettern::selbst(n);
                            z.gehe_zu(z.seite as isize + n as isize, 0.0);
                        }
                    }
                    K_GROSS => z.zoomen(1.25),
                    K_KLEIN => z.zoomen(0.8),
                    K_SEITE => seite_waehlen(&mut z),
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                let mut neu = false;
                loop {
                    match schau::auftrag() {
                        Auftrag::Nichts => break,
                        Auftrag::Stand(p) => {
                            z.geschoben(p);
                            neu = true;
                        }
                        Auftrag::Nachladen(p, wohin) => {
                            z.geschoben(p);
                            z.nachzeichnen(wohin);
                            neu = true;
                        }
                        Auftrag::Weiter(r) => {
                            let alt = z.seite;
                            z.gehe_zu(alt as isize + r as isize, if r < 0 { f64::MAX } else { 0.0 });
                            neu |= z.seite != alt;
                        }
                    }
                }
                let n = blaettern::auftrag();
                if n != 0 {
                    z.umblaettern(n);
                    zeichnen(&mut z);
                    neu = false;
                }
                let (zf, _, _) = sys::zoom_holen();
                if zf != 1000 && z.da() {
                    // die Vorschau zeichnet das Programm, von da aus, wo die
                    // Seite gerade ist
                    if let Some(p) = z.vorlage.as_ref().and_then(Vorlage::abmelden) {
                        z.geschoben(p);
                    }
                    // nur sammeln (Vorschau); gezeichnet wird, wenn die
                    // Finger ruhen – sonst je Schritt eine ganze Seite
                    z.zoom_offen = (z.zoom_offen * f64::from(zf) / 1000.0).clamp(0.5 / z.zoom, 3.0 / z.zoom);
                    z.zoom_t = sys::zeitzaehler();
                    neu = true;
                }
                let (sx, sy) = sys::rollen();
                // zweimal getippt: heran an die Stelle, sonst wieder die ganze
                // Breite
                if let Some((x, y)) = doppelt.stelle(neu || n != 0 || (sx, sy) != (0, 0)).filter(|p| p.0 < bereich().0 && p.1 >= 0 && z.da()) {
                    if let Some(p) = z.vorlage.as_ref().and_then(Vorlage::abmelden) {
                        z.geschoben(p);
                    }
                    let f = if (z.zoom - 1.0).abs() < 0.01 { 2.0 } else { 1.0 / z.zoom };
                    z.zoomen_bei(f, (f64::from(x) * faktor, f64::from(y) * faktor));
                    zeichnen(&mut z);
                    continue;
                }
                if sy != 0 && z.da() {
                    let (_, ah) = bereich_geraet();
                    let alt = z.vy;
                    z.vy += f64::from(sy) * faktor;
                    z.begrenzen();
                    // am Ende der Seite weiter auf die nächste bzw. vorige
                    let h = z.masse.1;
                    if (z.vy - alt).abs() < 0.5 && h > 0.0 {
                        z.ueber += sy;
                        if z.ueber >= SCROLL_SCHRITT && z.vy >= h - f64::from(ah) - 0.5 {
                            z.ueber = 0;
                            z.gehe_zu(z.seite as isize + 1, 0.0);
                        } else if z.ueber <= -SCROLL_SCHRITT && z.vy <= 0.5 {
                            z.ueber = 0;
                            z.gehe_zu(z.seite as isize - 1, f64::MAX);
                        }
                    } else {
                        z.ueber = 0;
                    }
                    neu = true;
                }
                if sx != 0 && z.da() {
                    let jetzt = sys::zeitzaehler();
                    if jetzt.wrapping_sub(z.wisch_t) > 30 {
                        z.wisch_x = 0;
                        z.wisch_fertig = false;
                    }
                    z.wisch_t = jetzt;
                    if z.breit() {
                        z.vx += f64::from(sx) * faktor;
                        z.begrenzen();
                        neu = true;
                    } else {
                        z.wisch_x += sx;
                        let gesperrt = (jetzt.wrapping_sub(z.wisch_sperre) as i32) < 0;
                        if !z.wisch_fertig && !gesperrt && z.wisch_x.abs() >= 5 * SCROLL_SCHRITT {
                            z.wisch_fertig = true;
                            z.gehe_zu(z.seite as isize + z.wisch_x.signum() as isize, 0.0);
                            zeichnen(&mut z);
                            z.wisch_sperre = sys::zeitzaehler().wrapping_add(30);
                            z.wisch_t = sys::zeitzaehler();
                        }
                    }
                }
                if neu {
                    if z.zoom_offen == 1.0 {
                        z.nachzeichnen((0, 0));
                    }
                    seite_neu(&mut z);
                }
            }
            _ => {}
        }
    }
}
