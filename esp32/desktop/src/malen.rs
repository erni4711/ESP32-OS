//! Malen: mit dem Finger auf einer weissen Leinwand zeichnen. Stift,
//! Radierer und Füllen (Farbeimer), drei Strichstärken, fünf Farben direkt in
//! der Leiste und alle sechzehn in der Palette, Rückgängig (bis zu vier
//! Schritte), neue Leinwand und Speichern als PNG unter
//! `/sd0/1/Zeichnungen` (ohne SD-Karte `/rd/1/Zeichnungen`; öffnen lässt sich
//! das Bild im Bildbetrachter).
//!
//! Die Leinwand ist eine Zeichenfläche im Sinn von
//! `sys::zeichenflaeche_setzen`: Ein Finger malt dort sofort, ohne dass die
//! Geste erst als Wischen (Scrollen) erkannt wird.

use crate::ui::{self, Art, Lage, Zeichen};
use kern::grafik::{Zeichner, eckendeckung, mischen565, zu565};
use kern::sprache::t;
use kern::{datei, sys};
use kolibri::dekoder::Rgba;

// Fenster (Bildschirmkoordinaten) – Arbeitsbereich 622 × 255
pub const FX: i32 = 4;
pub const FY: i32 = 2;
pub const FW: i32 = 632;
pub const FH: i32 = 308;

/// Leinwand (Arbeitsbereich-Koordinaten)
pub const LX: i32 = 0;
pub const LY: i32 = 42;
pub const LW: i32 = FW - 10;
pub const LH: i32 = FH - 48 - 5 - LY;
/// Eckenradius der Leinwand (wie die Fensterecke innen)
const LR: i32 = 12;
/// Deckung der feinen Kante um die Leinwand (von 32)
const KANTE: u32 = 5;

/// Farben (0xRRGGBB).
pub const FARBEN: [u32; 16] = [
    0x000000, 0xFFFFFF, 0xE53935, 0xFB8C00, 0xFDD835, 0x43A047, 0x1E88E5, 0x8E24AA, // seit der ersten Fassung
    0x5F6B7A, 0xB8C0CC, 0x795548, 0xF2C49B, 0x9CCC65, 0x29B6F6, 0x1A3A8A, 0xEC6BA0,
];
/// Farben direkt in der Leiste (Index in [`FARBEN`]).
const SCHNELL: [usize; 5] = [0, 2, 4, 5, 6];
/// Reihenfolge in der Palette: unbunt und Hauttöne, dann der Farbkreis.
const PALETTE: [usize; 16] = [0, 8, 9, 1, 10, 11, 2, 15, 3, 4, 12, 5, 13, 6, 14, 7];
/// Strichstärken (Radius in Pixeln).
pub const STAERKEN: [i32; 3] = [2, 5, 10];
const RUECKGAENGIG_MAX: usize = 4;

/// Farbe `i` aus [`FARBEN`]: Kennung `K_FARBE + i` (Leiste und Palette).
pub const K_FARBE: u32 = 100;
pub const K_STAERKE: u32 = 20;
pub const K_RADIERER: u32 = 21;
pub const K_FUELLEN: u32 = 22;
pub const K_ZURUECK: u32 = 23;
pub const K_NEU: u32 = 24;
pub const K_SPEICHERN: u32 = 25;
pub const K_STIFT: u32 = 26;
pub const K_PALETTE: u32 = 27;

/// Werkzeugleiste (Arbeitsbereich): Finger treffen 40 × 40, gezeichnet ist
/// jede Taste oben und unten etwas kleiner.
const TASTE: i32 = 40;
const SCHRITT: i32 = TASTE + 4;
const WERKZEUG_X: i32 = 10;
const STAERKE_X: i32 = WERKZEUG_X + 3 * SCHRITT + 9;
const STAERKE_W: i32 = 56;
const FARBE_X: i32 = STAERKE_X + STAERKE_W + 9;
const AKTION_X: i32 = LW - 8 - 3 * SCHRITT + 4;

/// Lage einer Taste der Leiste.
fn taste(id: u32) -> Lage {
    let reihe = |x: i32, i: i32| (x + i * SCHRITT, 0, TASTE, TASTE);
    match id {
        K_STIFT => reihe(WERKZEUG_X, 0),
        K_RADIERER => reihe(WERKZEUG_X, 1),
        K_FUELLEN => reihe(WERKZEUG_X, 2),
        K_STAERKE => (STAERKE_X, 0, STAERKE_W, TASTE),
        K_PALETTE => reihe(FARBE_X, SCHNELL.len() as i32),
        K_ZURUECK => reihe(AKTION_X, 0),
        K_SPEICHERN => reihe(AKTION_X, 1),
        K_NEU => reihe(AKTION_X, 2),
        _ => reihe(FARBE_X, (id - K_FARBE) as i32),
    }
}

/// Offene Palette über der Leinwand, rechtsbündig mit der Leiste.
const PAL_FELD: i32 = 44;
const PAL: Lage = (LW - 8 - 8 * PAL_FELD - 16, LY + 8, 8 * PAL_FELD + 16, 2 * PAL_FELD + 16);

fn palette_feld(platz: usize) -> Lage {
    (PAL.0 + 8 + platz as i32 % 8 * PAL_FELD, PAL.1 + 8 + platz as i32 / 8 * PAL_FELD, PAL_FELD, PAL_FELD)
}

static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Letzte Meldung des Malprogramms (für Tests und das Board-Log).
pub fn zuletzt() -> String {
    ZULETZT.holen()
}

fn melden(s: &str) {
    ZULETZT.setzen(s);
    sys::debug_text(&format!("Malen: {s}"));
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

    /// Lässt sich etwas zurücknehmen?
    pub fn kann_zurueck(&self) -> bool {
        !self.zurueck.is_empty()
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

/// Farbpunkt mit feinem Rand (damit Weiss auf hellem und Schwarz auf dunklem
/// Glas zu sehen ist); gewählt mit Ring in der Akzentfarbe.
fn farbpunkt(z: &mut Zeichner<'_>, (x, y, w, h): Lage, farbe: u32, gewaehlt: bool) {
    let f = ui::farben();
    let (cx, cy) = (x + w / 2, y + h / 2);
    if gewaehlt {
        z.scheibe(cx, cy, 36, kern::thema::akzent());
        z.scheibe(cx, cy, 30, f.flaeche);
    }
    z.scheibe(cx, cy, 26, kern::thema::misch(farbe, if f.dunkel { 0xFFFFFF } else { 0x101624 }, 72));
    z.scheibe(cx, cy, 24, farbe);
}

/// Gewählte Farbe (beim Radieren keine).
fn farbe_an(l: &Leinwand, i: usize) -> bool {
    i == l.farbe && !l.radierer
}

fn zurueck_zeichnen(z: &mut Zeichner<'_>, l: &Leinwand) {
    let f = ui::farben();
    let (x, y, w, h) = taste(K_ZURUECK);
    ui::z_knopf(z, f, (x, y + 1, w, h - 4), if l.kann_zurueck() { Art::Normal } else { Art::Aus }, Some(Zeichen::Rueckgaengig), "");
}

/// Nur „Rückgängig“ neu (nach dem ersten Strich, nach der Rücktaste).
fn zurueck_zeigen(l: &Leinwand) {
    sys::malen(|z| {
        kern::fenster::grund_malen(z, taste(K_ZURUECK), kern::thema::Grundart::Grund);
        zurueck_zeichnen(z, l);
    });
}

fn leiste_zeichnen(l: &Leinwand) {
    let f = ui::farben();
    sys::malen(|z| {
        // Stift, Radierer, Eimer: eine Schiene, immer eines gewählt
        let schiene = (WERKZEUG_X - 2, 1, 3 * SCHRITT, TASTE - 4);
        ui::z_schleier(z, schiene, 12, f.fuellung);
        for (id, was, an) in [
            (K_STIFT, Zeichen::Stift, !l.radierer && !l.fuellen),
            (K_RADIERER, Zeichen::Radierer, l.radierer),
            (K_FUELLEN, Zeichen::Eimer, l.fuellen),
        ] {
            let (x, y, w, h) = taste(id);
            if an {
                ui::z_schleier(z, (x, y + 3, w, h - 8), 10, (kern::thema::akzent(), 256));
            }
            ui::z_zeichen(z, x + w / 2, y + h / 2 - 1, 20, was, if an { 0xFFFFFF } else { f.text });
        }
        // Strichstärke: die drei Punkte in echter Grösse, der gewählte kräftig
        let (x, y, w, h) = taste(K_STAERKE);
        ui::z_schleier(z, (x, y + 1, w, h - 4), 11, f.fuellung);
        for (i, (dx, d)) in [(9, 4), (20, 10), (39, 20)].into_iter().enumerate() {
            z.scheibe(x + dx, y + h / 2 - 1, d, if i == l.staerke { f.text } else { kern::thema::misch(f.grund, f.text, 72) });
        }
        for i in SCHNELL {
            farbpunkt(z, schnell_lage(i), FARBEN[i], farbe_an(l, i));
        }
        // Palette: Zeichen, oder die Farbe, die nur dort zu haben ist
        let p = taste(K_PALETTE);
        let p = (p.0, p.1, p.2, p.3 - 2);
        let eigen = !SCHNELL.contains(&l.farbe) && !l.radierer;
        if eigen {
            farbpunkt(z, p, FARBEN[l.farbe], true);
        } else {
            ui::z_schleier(z, (p.0 + 2, p.1 + 1, p.2 - 4, p.3 - 2), 18, f.fuellung);
        }
        let hell = kern::dunkel::helligkeit(FARBEN[l.farbe]) > 140;
        ui::z_zeichen(z, p.0 + p.2 / 2, p.1 + p.3 / 2, if eigen { 16 } else { 20 }, Zeichen::Palette, if !eigen { f.text } else if hell { 0x101624 } else { 0xFFFFFF });
        zurueck_zeichnen(z, l);
        for (id, was) in [(K_SPEICHERN, Zeichen::Speichern), (K_NEU, Zeichen::Papierkorb)] {
            let (x, y, w, h) = taste(id);
            ui::z_knopf(z, f, (x, y + 1, w, h - 4), Art::Normal, Some(was), "");
        }
    });
}

/// Nach einem Tipp in der Leiste: nur sie neu, die Knöpfe bleiben – die
/// Leinwand (`bild`) nur, wenn sich dort etwas geändert hat.
fn leiste_erneuern(l: &Leinwand, bild: bool) {
    sys::neuzeichnen(3);
    sys::malen(|z| kern::fenster::grund_malen(z, (0, 0, l.w, LY), kern::thema::Grundart::Grund));
    leiste_zeichnen(l);
    if bild {
        leinwand_zeigen(l, 0, 0, l.w, l.h);
    }
    sys::neuzeichnen(2);
}

/// Lage der Farbe `i` in der Leiste (gezeichnet).
fn schnell_lage(i: usize) -> Lage {
    let platz = SCHNELL.iter().position(|&s| s == i).unwrap_or(0) as i32;
    (FARBE_X + platz * SCHRITT, 0, TASTE, TASTE - 2)
}

fn palette_zeichnen(l: &Leinwand) {
    let f = ui::farben();
    sys::malen(|z| {
        // feste Fläche: darunter liegt die Leinwand, kein Glas
        ui::z_glas(z, PAL, 18, &f.feld, None, (0, 0), true);
        for (platz, &i) in PALETTE.iter().enumerate() {
            farbpunkt(z, palette_feld(platz), FARBEN[i], farbe_an(l, i));
        }
    });
    for (platz, &i) in PALETTE.iter().enumerate() {
        ui::ziel(K_FARBE + i as u32, palette_feld(platz));
    }
}

/// Teil der Leinwand zeigen (Koordinaten der Leinwand). Runde Ecken und im
/// hellen Design eine feine Kante (Weiss auf hellem Grund) entstehen nur in
/// der Anzeige, die Zeichnung selbst bleibt ganz.
fn leinwand_zeigen(l: &Leinwand, x: i32, y: i32, w: i32, h: i32) {
    let r = if kern::thema::oldschool() { 0 } else { LR };
    let kante = if ui::farben().dunkel { 0 } else { KANTE };
    let grau = zu565(ui::farben().linie.0);
    sys::malen(|z| {
        z.bild(&l.px[((y * l.w + x) * 3) as usize..], w, h, LX + x, LY + y, 24, &[], (l.w - w) * 3);
        // gerade Teile der Kante, soweit sie im neuen Teil liegen
        let (x0, x1) = (x.max(r), (x + w).min(l.w - r));
        let (y0, y1) = (y.max(r), (y + h).min(l.h - r));
        for ky in [0, l.h - 1] {
            if (y..y + h).contains(&ky) {
                z.schleier(LX + x0, LY + ky, x1 - x0, 1, ui::farben().linie.0, kante);
            }
        }
        for kx in [0, l.w - 1] {
            if (x..x + w).contains(&kx) {
                z.schleier(LX + kx, LY + y0, 1, y1 - y0, ui::farben().linie.0, kante);
            }
        }
        // Ecken: das Glas des Fensters, darüber die Leinwand mit runder Kante
        for (ex, ey) in [(0, 0), (l.w - r, 0), (0, l.h - r), (l.w - r, l.h - r)] {
            if x >= ex + r || y >= ey + r || x + w <= ex || y + h <= ey {
                continue;
            }
            kern::fenster::grund_malen(z, (LX + ex, LY + ey, r, r), kern::thema::Grundart::Grund);
            for py in ey..ey + r {
                for px in ex..ex + r {
                    let (dx, dy) = (px.min(l.w - 1 - px), py.min(l.h - 1 - py));
                    let aussen = eckendeckung(dx, dy, r);
                    let innen = if dx == 0 || dy == 0 { 0 } else { eckendeckung(dx - 1, dy - 1, r - 1) };
                    let c = mischen565(zu565(l.pixel(px, py)), grau, kante * (32 - innen) / 32);
                    z.mischen565_bei(LX + px, LY + py, c, aussen);
                }
            }
        }
    });
}

fn zeichnen(l: &Leinwand, palette: bool) {
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH), 0xF0F0F0, t("Paint", "Malen"));
    ui::seite();
    leiste_zeichnen(l);
    for id in [K_STIFT, K_RADIERER, K_FUELLEN, K_STAERKE, K_PALETTE, K_ZURUECK, K_SPEICHERN, K_NEU] {
        ui::ziel(id, taste(id));
    }
    leinwand_zeigen(l, 0, 0, l.w, l.h);
    sys::zeichenflaeche_setzen(Some((LX, LY, l.w, l.h)));
    for i in SCHNELL {
        let (x, y, w, _) = schnell_lage(i);
        ui::ziel(K_FARBE + i as u32, (x, y, w, TASTE));
    }
    if palette {
        palette_zeichnen(l);
    }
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
    // Farbauswahl offen (liegt über der Leinwand)
    let mut palette = false;
    melden(t("ready", "bereit"));
    loop {
        match sys::warte_ereignis() {
            1 => zeichnen(&l, palette),
            2 => {
                // Rücktaste = Rückgängig
                loop {
                    let c = sys::taste();
                    if c & 0xFF == 1 {
                        break;
                    }
                    if (c >> 8) & 0xFF == 8 && l.rueckgaengig() {
                        palette = false;
                        zeichnen(&l, palette);
                        melden(t("undone", "zurückgenommen"));
                    }
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                let offen = std::mem::take(&mut palette);
                match id {
                    1 => return,
                    K_PALETTE => palette = !offen,
                    K_STIFT => {
                        l.radierer = false;
                        l.fuellen = false;
                        melden(t("pen", "Stift"));
                    }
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
                            melden(t("undone", "zurückgenommen"));
                        } else {
                            melden(t("nothing to undo", "nichts zurückzunehmen"));
                        }
                    }
                    K_NEU => {
                        l.leeren();
                        melden(t("new canvas", "neue Leinwand"));
                    }
                    K_SPEICHERN => match speichern(&l) {
                        Ok(p) => {
                            melden(&format!("{} {}", t("saved", "gespeichert"), p.rsplit('/').next().unwrap_or(&p)));
                            crate::notify::gespeichert(t("Paint", "Malen"), t("Drawing saved", "Zeichnung gespeichert"), &p);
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
                match id {
                    // die Palette kommt oder geht: mit ihren Knöpfen
                    _ if offen || palette => zeichnen(&l, palette),
                    K_SPEICHERN => {}
                    _ => leiste_erneuern(&l, matches!(id, K_ZURUECK | K_NEU)),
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
                    // Palette offen: ein Druck daneben schliesst sie nur
                    (true, None) if palette => {
                        let (x, y, w, h) = (PAL.0 - LX, PAL.1 - LY, PAL.2, PAL.3);
                        if drin && !(p.0 >= x && p.1 >= y && p.0 < x + w && p.1 < y + h) {
                            palette = false;
                            zeichnen(&l, palette);
                        }
                        letzt = Some((-1, -1));
                    }
                    (true, None) if drin && l.fuellen => {
                        let erster = !l.kann_zurueck();
                        let n = l.ausfuellen(p.0, p.1);
                        leinwand_zeigen(&l, 0, 0, l.w, l.h);
                        if erster && l.kann_zurueck() {
                            zurueck_zeigen(&l);
                        }
                        // kein Strich: erst nach dem Loslassen wieder bereit
                        letzt = Some((-1, -1));
                        melden(&format!("{} {n}", t("filled", "gefüllt")));
                    }
                    (true, Some((-1, -1))) => {}
                    (true, None) if drin => {
                        let erster = !l.kann_zurueck();
                        l.merken();
                        if let Some((x, y, w, h)) = l.strich(p, p) {
                            leinwand_zeigen(&l, x, y, w, h);
                        }
                        if erster {
                            zurueck_zeigen(&l);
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
