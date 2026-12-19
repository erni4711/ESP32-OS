//! Malen: mit dem Finger auf einer weissen Leinwand zeichnen. Acht Farben,
//! drei Strichstärken, Radierer, Füllen (Farbeimer), Rückgängig (bis zu vier Schritte), neue
//! Leinwand und Speichern als PNG unter `/sd0/1/Zeichnungen` (ohne SD-Karte
//! `/rd/1/Zeichnungen`; öffnen lässt sich das Bild im Bildbetrachter).
//!
//! Die Leinwand ist eine Zeichenfläche im Sinn von
//! `sys::zeichenflaeche_setzen`: Ein Finger malt dort sofort, ohne dass die
//! Geste erst als Wischen (Scrollen) erkannt wird.

use kern::sprache::t;
use kern::{datei, sys};
use kolibri::dekoder::Rgba;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 610 × 253
pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;

/// Werkzeugleiste: Farbfelder und Knöpfe (Arbeitsbereich-Koordinaten)
const LEISTE_Y: i32 = 3;
const LEISTE_H: i32 = 34;
const FARBE_X: i32 = 3;
const FARBE_W: i32 = 28;
const FARBE_SCHRITT: i32 = 31;
const KNOPF_X: i32 = FARBE_X + 8 * FARBE_SCHRITT;
const KNOPF_W: i32 = 57;
const KNOPF_SCHRITT: i32 = 59;

/// Leinwand (Arbeitsbereich-Koordinaten)
pub const LX: i32 = 0;
pub const LY: i32 = 40;
pub const LW: i32 = FW - 10;
pub const LH: i32 = FH - 48 - 5 - LY;

/// Farben der Palette (0xRRGGBB).
pub const FARBEN: [u32; 8] = [0x000000, 0xFFFFFF, 0xE53935, 0xFB8C00, 0xFDD835, 0x43A047, 0x1E88E5, 0x8E24AA];
/// Strichstärken (Radius in Pixeln).
pub const STAERKEN: [i32; 3] = [2, 5, 10];
const RUECKGAENGIG_MAX: usize = 4;

const K_FARBE: u32 = 10;
pub const K_STAERKE: u32 = 20;
pub const K_RADIERER: u32 = 21;
pub const K_FUELLEN: u32 = 22;
pub const K_ZURUECK: u32 = 23;
pub const K_NEU: u32 = 24;
pub const K_SPEICHERN: u32 = 25;

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Letzte Meldung des Malprogramms (für Tests und das Board-Log).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

fn melden(s: &str) {
    ZULETZT.setzen(s);
    sys::debug_text(&format!("Malen: {s}"));
}

/// Mitte des Farbfelds `i` (Arbeitsbereich) – für Tests/Autopilot.
pub fn farbe_mitte(i: usize) -> (i32, i32) {
    (FARBE_X + i as i32 * FARBE_SCHRITT + FARBE_W / 2, LEISTE_Y + LEISTE_H / 2)
}

/// Mitte des Knopfs mit Kennung `id` (K_STAERKE … K_SPEICHERN).
pub fn knopf_mitte(id: u32) -> (i32, i32) {
    (KNOPF_X + (id - K_STAERKE) as i32 * KNOPF_SCHRITT + KNOPF_W / 2, LEISTE_Y + LEISTE_H / 2)
}

/// Leinwand mit Werkzeugzustand (ohne Oberfläche – auch für Tests).
pub struct Leinwand {
    pub w: i32,
    pub h: i32,
    /// BGR, 3 Byte je Pixel, zeilenweise (Format von Funktion 7)
    pub px: Vec<u8>,
    pub farbe: usize,
    pub staerke: usize,
    pub radierer: bool,
    /// Füllen: Tippen füllt die zusammenhängende Fläche gleicher Farbe
    pub fuellen: bool,
    zurueck: Vec<Vec<u8>>,
}

impl Leinwand {
    pub fn neu(w: i32, h: i32) -> Leinwand {
        Leinwand { w, h, px: vec![0xFF; (w * h * 3) as usize], farbe: 0, staerke: 1, radierer: false, fuellen: false, zurueck: Vec::new() }
    }

    /// Zeichenfarbe (0xRRGGBB); der Radierer malt weiss.
    pub fn stiftfarbe(&self) -> u32 {
        if self.radierer { 0xFFFFFF } else { FARBEN[self.farbe] }
    }

    pub fn radius(&self) -> i32 {
        STAERKEN[self.staerke] * if self.radierer { 2 } else { 1 }
    }

    /// Farbe eines Pixels (0xRRGGBB).
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        let i = ((y * self.w + x) * 3) as usize;
        (self.px[i + 2] as u32) << 16 | (self.px[i + 1] as u32) << 8 | self.px[i] as u32
    }

    /// Zustand vor einer Änderung merken (für Rückgängig).
    pub fn merken(&mut self) {
        if self.zurueck.len() == RUECKGAENGIG_MAX {
            self.zurueck.remove(0);
        }
        self.zurueck.push(self.px.clone());
    }

    /// Letzte Änderung zurücknehmen; false, wenn nichts mehr da ist.
    pub fn rueckgaengig(&mut self) -> bool {
        match self.zurueck.pop() {
            Some(p) => {
                self.px = p;
                true
            }
            None => false,
        }
    }

    pub fn leeren(&mut self) {
        self.merken();
        self.px.fill(0xFF);
    }

    /// Ausgefüllten Kreis um (cx, cy) setzen.
    fn punkt(&mut self, cx: i32, cy: i32, r: i32, farbe: u32) {
        let (b, g, rr) = (farbe as u8, (farbe >> 8) as u8, (farbe >> 16) as u8);
        for y in (cy - r).max(0)..=(cy + r).min(self.h - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(self.w - 1) {
                if (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r + r {
                    let i = ((y * self.w + x) * 3) as usize;
                    self.px[i] = b;
                    self.px[i + 1] = g;
                    self.px[i + 2] = rr;
                }
            }
        }
    }

    /// Strich von a nach b mit der aktuellen Farbe und Stärke; liefert das
    /// geänderte Rechteck (x, y, w, h) innerhalb der Leinwand.
    pub fn strich(&mut self, a: (i32, i32), b: (i32, i32)) -> Option<(i32, i32, i32, i32)> {
        let (r, farbe) = (self.radius(), self.stiftfarbe());
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let schritte = dx.abs().max(dy.abs()).max(1);
        for i in 0..=schritte {
            self.punkt(a.0 + dx * i / schritte, a.1 + dy * i / schritte, r, farbe);
        }
        let x0 = (a.0.min(b.0) - r).max(0);
        let y0 = (a.1.min(b.1) - r).max(0);
        let x1 = (a.0.max(b.0) + r).min(self.w - 1);
        let y1 = (a.1.max(b.1) + r).min(self.h - 1);
        (x1 >= x0 && y1 >= y0).then_some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    /// Füllen mit Rückgängig: merkt den Stand nur, wenn sich etwas ändert
    /// (sonst kostete ein wirkungsloses Füllen bei voller Liste den ältesten
    /// Rückgängig-Schritt); liefert die Anzahl Pixel.
    pub fn ausfuellen(&mut self, x: i32, y: i32) -> usize {
        if self.pixel(x, y) == FARBEN[self.farbe] {
            return 0;
        }
        self.merken();
        self.fuellen_bei(x, y)
    }

    /// Zusammenhängende Fläche der Farbe bei (x, y) mit der Stiftfarbe
    /// füllen (vier Nachbarn, Zeile für Zeile); liefert die Anzahl Pixel.
    pub fn fuellen_bei(&mut self, x: i32, y: i32) -> usize {
        let alt = self.pixel(x, y);
        let neu = FARBEN[self.farbe];
        if alt == neu {
            return 0;
        }
        let setzen = |px: &mut [u8], i: usize| {
            px[i] = neu as u8;
            px[i + 1] = (neu >> 8) as u8;
            px[i + 2] = (neu >> 16) as u8;
        };
        let mut n = 0;
        let mut stapel = vec![(x, y)];
        while let Some((sx, sy)) = stapel.pop() {
            if self.pixel(sx, sy) != alt {
                continue;
            }
            // Zeile nach links und rechts bis zum Rand der Fläche
            let mut l = sx;
            while l > 0 && self.pixel(l - 1, sy) == alt {
                l -= 1;
            }
            let mut r = sx;
            while r + 1 < self.w && self.pixel(r + 1, sy) == alt {
                r += 1;
            }
            for zx in l..=r {
                setzen(&mut self.px, ((sy * self.w + zx) * 3) as usize);
                n += 1;
            }
            // darüber und darunter: je ein Startpunkt pro Abschnitt
            for ny in [sy - 1, sy + 1] {
                if ny < 0 || ny >= self.h {
                    continue;
                }
                let mut zx = l;
                while zx <= r {
                    if self.pixel(zx, ny) == alt {
                        stapel.push((zx, ny));
                        while zx <= r && self.pixel(zx, ny) == alt {
                            zx += 1;
                        }
                    }
                    zx += 1;
                }
            }
        }
        n
    }

    /// Ausschnitt als BGR-Daten für Funktion 7.
    fn ausschnitt(&self, x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 3) as usize);
        for zy in y..y + h {
            let i = ((zy * self.w + x) * 3) as usize;
            v.extend_from_slice(&self.px[i..i + (w * 3) as usize]);
        }
        v
    }

    /// Als PNG (undurchsichtig).
    pub fn png(&self) -> Vec<u8> {
        let px = (0..self.w * self.h).map(|i| 0xFF00_0000 | self.pixel(i % self.w, i / self.w)).collect();
        kolibri::kodierer::png(&Rgba { w: self.w as u32, h: self.h as u32, px, delay: 0 })
    }
}

/// Zielordner der Zeichnungen: SD-Karte, wenn eingehängt, sonst intern.
pub fn ordner() -> &'static str {
    if datei::einhaengungen().iter().any(|(p, _)| p == "sd0/1") { "/sd0/1/Zeichnungen" } else { "/rd/1/Zeichnungen" }
}

/// Zeichnung speichern; neuer Dateiname aus der Ortszeit, nie überschreiben.
pub fn speichern(l: &Leinwand) -> Result<String, String> {
    let o = ordner();
    let _ = datei::ordner_erstellen(o);
    let name = crate::bildschirmfoto::dateiname().replace("ESP32-OS_", "Zeichnung_");
    let mut pfad = format!("{o}/{name}");
    let mut n = 2;
    while crate::dateimanager::art(&pfad).is_some() {
        pfad = format!("{o}/{}", name.replace(".png", &format!("_{n}.png")));
        n += 1;
    }
    let png = l.png();
    let (c, _) = datei::erstellen(&pfad, &png);
    if c != datei::OK {
        return Err(format!("{pfad}: {}", crate::dateimanager::fehlertext(c)));
    }
    Ok(pfad)
}

fn text(x: i32, y: i32, s: &str, farbe: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

fn rahmen(x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | 2, farbe);
    sys::rechteck((x as u32) << 16 | w as u32, ((y + h - 2) as u32) << 16 | 2, farbe);
    sys::rechteck((x as u32) << 16 | 2, (y as u32) << 16 | h as u32, farbe);
    sys::rechteck(((x + w - 2) as u32) << 16 | 2, (y as u32) << 16 | h as u32, farbe);
}

fn leiste_zeichnen(l: &Leinwand) {
    for (i, &f) in FARBEN.iter().enumerate() {
        let x = FARBE_X + i as i32 * FARBE_SCHRITT;
        sys::knopf((x as u32) << 16 | (FARBE_W - 1) as u32, (LEISTE_Y as u32) << 16 | (LEISTE_H - 1) as u32, K_FARBE + i as u32, f);
        if i == l.farbe && !l.radierer {
            rahmen(x + 6, LEISTE_Y + 7, FARBE_W - 12, LEISTE_H - 14, if f == 0x000000 { 0xFFFFFF } else { 0x000000 });
        }
    }
    let staerke = [t("Thin", "Dünn"), t("Medium", "Mittel"), t("Thick", "Dick")][l.staerke];
    let knoepfe = [
        (K_STAERKE, staerke, false),
        (K_RADIERER, t("Eraser", "Gummi"), l.radierer),
        (K_FUELLEN, t("Fill", "Füllen"), l.fuellen),
        (K_ZURUECK, t("Undo", "Zurück"), false),
        (K_NEU, t("New", "Neu"), false),
        (K_SPEICHERN, t("Save", "Sichern"), false),
    ];
    for (id, name, an) in knoepfe {
        let x = KNOPF_X + (id - K_STAERKE) as i32 * KNOPF_SCHRITT;
        sys::knopf((x as u32) << 16 | (KNOPF_W - 1) as u32, (LEISTE_Y as u32) << 16 | (LEISTE_H - 1) as u32, id, if an { 0x3A7BD5 } else { 0xFFFFFF });
        let breite = name.chars().count() as i32 * 8;
        text(x + (KNOPF_W - breite) / 2, LEISTE_Y + (LEISTE_H - 16) / 2, name, if an { 0xFFFFFF } else { 0x202020 });
    }
}

fn leinwand_zeigen(l: &Leinwand, x: i32, y: i32, w: i32, h: i32) {
    sys::bild(&l.ausschnitt(x, y, w, h), (w as u32) << 16 | h as u32, ((LX + x) as u32) << 16 | (LY + y) as u32);
}

fn zeichnen(l: &Leinwand) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | 0xE8EAEE, 0, Some(t("Paint", "Malen")));
    leiste_zeichnen(l);
    leinwand_zeigen(l, 0, 0, l.w, l.h);
    sys::zeichenflaeche_setzen(Some((LX, LY, l.w, l.h)));
    sys::neuzeichnen(2);
}

/// Programm „malen“.
pub fn programm() {
    let mut l = Leinwand::neu(LW, LH);
    // Mausereignisse nur im aktiven Fenster – auch ausserhalb von ihm, damit
    // das Loslassen nach einem Strich über den Rand hinaus ankommt
    sys::maske(0x8000_0027);
    // laufender Strich: letzte Lage auf der Leinwand
    let mut letzt: Option<(i32, i32)> = None;
    melden(t("ready", "bereit"));
    loop {
        match sys::warte_ereignis() {
            1 => zeichnen(&l),
            2 => {
                // Rücktaste = Rückgängig
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    if (c >> 8) & 0xFF == 8 && l.rueckgaengig() {
                        leinwand_zeigen(&l, 0, 0, l.w, l.h);
                        melden(t("undone", "zurückgenommen"));
                    }
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                match id {
                    1 => return,
                    K_STAERKE => {
                        l.staerke = (l.staerke + 1) % STAERKEN.len();
                        melden(&format!("{} {}", t("size", "Stärke"), STAERKEN[l.staerke]));
                    }
                    K_RADIERER => {
                        l.radierer = !l.radierer;
                        l.fuellen &= !l.radierer;
                        melden(if l.radierer { t("eraser on", "Radierer an") } else { t("eraser off", "Radierer aus") });
                    }
                    K_FUELLEN => {
                        l.fuellen = !l.fuellen;
                        l.radierer &= !l.fuellen;
                        melden(if l.fuellen { t("fill on", "Füllen an") } else { t("fill off", "Füllen aus") });
                    }
                    K_ZURUECK => {
                        if l.rueckgaengig() {
                            leinwand_zeigen(&l, 0, 0, l.w, l.h);
                            melden(t("undone", "zurückgenommen"));
                        } else {
                            melden(t("nothing to undo", "nichts zurückzunehmen"));
                        }
                    }
                    K_NEU => {
                        l.leeren();
                        leinwand_zeigen(&l, 0, 0, l.w, l.h);
                        melden(t("new canvas", "neue Leinwand"));
                    }
                    K_SPEICHERN => match speichern(&l) {
                        Ok(p) => {
                            melden(&format!("{} {}", t("saved", "gespeichert"), p.rsplit('/').next().unwrap_or(&p)));
                            crate::shell::melden(t("Paint", "Malen"), &format!("{}\n{p}", t("Drawing saved:", "Zeichnung gespeichert:")));
                        }
                        Err(e) => {
                            melden(&format!("{} {e}", t("error", "Fehler")));
                            crate::shell::melden(t("Paint", "Malen"), &e);
                        }
                    },
                    i if (K_FARBE..K_FARBE + FARBEN.len() as u32).contains(&i) => {
                        l.farbe = (i - K_FARBE) as usize;
                        l.radierer = false;
                        melden(&format!("{} {:06X}", t("color", "Farbe"), FARBEN[l.farbe]));
                    }
                    _ => {}
                }
                // Leiste neu (Auswahl, Beschriftung): ganzes Fenster, damit
                // die Knöpfe nicht doppelt angemeldet werden
                if id != 1 {
                    zeichnen(&l);
                }
            }
            6 => {
                // Bits 0–4: Tasten jetzt, Bit 8: linke Taste seit dem letzten
                // Abruf gedrückt, Bit 16: losgelassen. Ein neuer Druck beendet
                // einen laufenden Strich – auch wenn sein Loslassen nie ankam
                // (über der Taskleiste gehört die Maus nur ihr), sonst entstünde
                // eine Linie vom alten Ende zum neuen Finger
                let tasten = sys::maus(3);
                let gedrueckt = tasten & 1 != 0;
                if tasten & (1 << 8 | 1 << 16) != 0 && gedrueckt && letzt.is_some() {
                    if letzt != Some((-1, -1)) {
                        melden(t("stroke", "Strich"));
                    }
                    letzt = None;
                }
                let m = sys::maus(1);
                let p = ((m >> 16) as i16 as i32 - LX, m as i16 as i32 - LY);
                let drin = p.0 >= 0 && p.1 >= 0 && p.0 < l.w && p.1 < l.h;
                match (gedrueckt, letzt) {
                    (true, None) if drin && l.fuellen => {
                        let n = l.ausfuellen(p.0, p.1);
                        leinwand_zeigen(&l, 0, 0, l.w, l.h);
                        // kein Strich: erst nach dem Loslassen wieder bereit
                        letzt = Some((-1, -1));
                        melden(&format!("{} {n}", t("filled", "gefüllt")));
                    }
                    (true, Some((-1, -1))) => {}
                    (true, None) if drin => {
                        l.merken();
                        if let Some((x, y, w, h)) = l.strich(p, p) {
                            leinwand_zeigen(&l, x, y, w, h);
                        }
                        letzt = Some(p);
                    }
                    (true, Some(a)) => {
                        let b = (p.0.clamp(0, l.w - 1), p.1.clamp(0, l.h - 1));
                        if b != a {
                            if let Some((x, y, w, h)) = l.strich(a, b) {
                                leinwand_zeigen(&l, x, y, w, h);
                            }
                            letzt = Some(b);
                        }
                    }
                    (false, Some(a)) => {
                        letzt = None;
                        if a != (-1, -1) {
                            melden(t("stroke", "Strich"));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strich_und_rueckgaengig() {
        let mut l = Leinwand::neu(100, 50);
        assert_eq!(l.pixel(50, 25), 0xFFFFFF);
        l.farbe = 2;
        l.merken();
        let r = l.strich((10, 25), (90, 25)).unwrap();
        assert_eq!(r, (5, 20, 91, 11), "Rechteck um den Strich mit Radius 5");
        assert_eq!(l.pixel(50, 25), 0xE53935);
        assert_eq!(l.pixel(50, 31), 0xFFFFFF, "ausserhalb des Radius bleibt weiss");
        // Radierer malt weiss mit doppeltem Radius
        l.radierer = true;
        l.merken();
        l.strich((50, 25), (50, 25));
        assert_eq!(l.pixel(50, 25), 0xFFFFFF);
        assert!(l.rueckgaengig());
        assert_eq!(l.pixel(50, 25), 0xE53935);
        assert!(l.rueckgaengig());
        assert_eq!(l.pixel(50, 25), 0xFFFFFF);
        assert!(!l.rueckgaengig(), "nichts mehr zurückzunehmen");
    }

    #[test]
    fn fuellen_bleibt_in_der_flaeche() {
        let mut l = Leinwand::neu(40, 20);
        // senkrechte schwarze Linie teilt die Leinwand
        l.strich((20, -5), (20, 30));
        l.farbe = 6;
        let n = l.fuellen_bei(2, 2);
        assert_eq!(l.pixel(2, 2), 0x1E88E5);
        assert_eq!(l.pixel(10, 19), 0x1E88E5);
        assert_eq!(l.pixel(35, 10), 0xFFFFFF, "rechts der Linie bleibt weiss");
        assert_eq!(l.pixel(20, 10), 0x000000);
        assert_eq!(n, (0..40 * 20).filter(|i| l.pixel(i % 40, i / 40) == 0x1E88E5).count());
        assert_eq!(l.fuellen_bei(2, 2), 0, "gleiche Farbe: nichts zu tun");
    }

    #[test]
    fn wirkungsloses_fuellen_kostet_keinen_schritt() {
        let mut l = Leinwand::neu(40, 20);
        l.farbe = 6;
        for x in [2, 6, 10, 14] {
            l.merken();
            l.strich((x, 2), (x, 4));
        }
        assert_eq!(l.zurueck.len(), RUECKGAENGIG_MAX);
        // Strich in der Stiftfarbe: Füllen ändert nichts und merkt nichts
        let vorher = l.zurueck.clone();
        assert_eq!(l.ausfuellen(14, 3), 0);
        assert!(l.zurueck == vorher, "Rückgängig-Liste unverändert");
        assert_eq!((0..9).filter(|_| l.rueckgaengig()).count(), 4, "alle vier Schritte noch da");
        assert_eq!(l.pixel(2, 3), 0xFFFFFF, "bis zum ersten Strich zurück");
        // wirkendes Füllen merkt den Stand
        assert!(l.ausfuellen(30, 10) > 0);
        assert!(l.rueckgaengig());
        assert_eq!(l.pixel(30, 10), 0xFFFFFF);
    }

    #[test]
    fn rand_und_png() {
        let mut l = Leinwand::neu(20, 10);
        // Strich über den Rand hinaus bleibt in der Leinwand
        assert_eq!(l.strich((-5, -5), (3, 3)), Some((0, 0, 9, 9)));
        assert_eq!(l.pixel(0, 0), 0x000000);
        let (_, bilder) = kolibri::dekoder::dekodieren(&l.png()).expect("PNG lesbar");
        assert_eq!((bilder[0].w, bilder[0].h), (20, 10));
        assert_eq!(bilder[0].px[0] & 0xFF_FFFF, 0x000000);
        assert_eq!(bilder[0].px[19] & 0xFF_FFFF, 0xFFFFFF);
        // Rückgängig hält höchstens vier Schritte
        for _ in 0..6 {
            l.merken();
        }
        assert_eq!((0..6).filter(|_| l.rueckgaengig()).count(), 4);
    }
}
