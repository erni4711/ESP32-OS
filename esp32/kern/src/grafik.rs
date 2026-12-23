//! Zeichenprimitive der KolibriOS-Systemfunktionen auf RGB565-Puffern:
//! Pixel (1), Rechteck (13), Linie (38), Bild (7), Palettenbild (65),
//! 32-Bit-Blit (73). Farben im KolibriOS-Format 0x00RRGGBB.

/// 0x00RRGGBB → RGB565.
#[inline]
pub fn zu565(c: u32) -> u16 {
    (((c >> 8) & 0xF800) | ((c >> 5) & 0x07E0) | ((c >> 3) & 0x001F)) as u16
}

/// RGB565 → 0x00RRGGBB (Bits aufgefüllt).
#[inline]
pub fn von565(p: u16) -> u32 {
    let r = u32::from(p >> 11) & 31;
    let g = u32::from(p >> 5) & 63;
    let b = u32::from(p) & 31;
    ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
}

/// Bildpuffer RGB565, zeilenweise.
#[derive(Clone)]
pub struct Puffer {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u16>,
}

impl Puffer {
    pub fn neu(w: usize, h: usize, farbe: u32) -> Puffer {
        Puffer { w, h, px: vec![zu565(farbe); w * h] }
    }

    /// Wie [`Puffer::neu`] für Puffer, die ein Programm anfordert
    /// (Fenster): None, wenn der System-Heap dafür nicht reicht – mit
    /// [`RESERVE`] Luft für WLAN und Kern. Fehlerbericht 24.11.: Mit offenem
    /// Browser war der PSRAM knapp; das Startmenü forderte seinen
    /// Fensterpuffer an, die Belegung schlug fehl und brach die ganze
    /// Firmware ab (Neustart, „@menu“). Jetzt endet nur das Programm.
    pub fn versuche(w: usize, h: usize, farbe: u32, system_frei: usize) -> Option<Puffer> {
        let n = w.checked_mul(h)?;
        if n.checked_mul(2)?.checked_add(RESERVE)? > system_frei {
            return None;
        }
        let mut px = Vec::new();
        px.try_reserve_exact(n).ok()?;
        px.resize(n, zu565(farbe));
        Some(Puffer { w, h, px })
    }
}

/// Mindestens so viel System-Heap bleibt frei, wenn ein Programm einen
/// Puffer anfordert.
pub const RESERVE: usize = 256 * 1024;

/// Zusätzlich frei bleibender System-Heap, wenn ein gewöhnliches Programm
/// (nicht „@…“) einen Fensterpuffer anfordert: Platz für Startmenü,
/// Meldungen und Tastatur. Extremtest 6.12. (Guition, viele Programme
/// offen, dann ein grosses): die Programme nahmen den System-Heap bis auf
/// [`RESERVE`], danach bekam das Startmenü kein Fenster mehr („@menu:
/// Speicher voll“, 13-mal in 2 h) – der Nutzer konnte nichts mehr starten.
/// Gemessen am gesamten freien System-Heap, nicht am grössten Block:
/// Extremtest 7.12., nach den Speicher-Szenarien war der PSRAM zerstückelt
/// (2,7 MB frei, grösster Block 1,3 MB) – vom grössten Block abgezogen
/// blieb für den Dateimanager kein Fenster, der Nutzer konnte auch in Ruhe
/// nichts mehr öffnen.
pub const VORBEHALT_DIENSTE: usize = 768 * 1024;

/// Obergrenze für einen Fensterpuffer samt [`RESERVE`] (Wert für
/// [`Puffer::versuche`], der `Puffer + RESERVE ≤ Grenze` verlangt):
/// - Dienste (Startmenü, Meldung): der Puffer passt in den grössten freien
///   Block, und vom gesamten freien Heap bleibt danach [`RESERVE`].
///   Extremtest 7.12., Lauf 4: zerstückelter Heap (grösster Block 544 KB,
///   gesamt 1347 KB), das Menü (298 KB) verlangte Puffer plus Reserve am
///   Stück und bekam kein Fenster.
/// - gewöhnliche Programme: der Puffer passt in den grössten freien Block,
///   und vom gesamten freien Heap bleiben [`VORBEHALT_DIENSTE`] und Reserve.
pub fn fenster_grenze(dienst: bool, groesster_block: usize, gesamt: usize) -> usize {
    if dienst {
        groesster_block.saturating_add(RESERVE).min(gesamt)
    } else {
        groesster_block.saturating_add(RESERVE).min(gesamt.saturating_sub(VORBEHALT_DIENSTE))
    }
}

/// PC-Tests: grösster freier Block des System-Heaps vortäuschen
/// (Plattform `PC`, `system_frei`); Standard unbegrenzt.
pub static TEST_SYSTEM_FREI: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// PC-Tests: gesamten freien System-Heap vortäuschen (zerstückelt: grösser
/// als [`TEST_SYSTEM_FREI`]); Standard: gleich [`TEST_SYSTEM_FREI`].
pub static TEST_SYSTEM_GESAMT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// PC-Tests: grösster Programmbereich, den die Plattform `PC` noch hergibt
/// (knapper Programm-Pool, X4); Standard unbegrenzt.
pub static TEST_BEREICH_MAX: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(usize::MAX);

/// Zeichenbereich in Pufferkoordinaten (Ende exklusiv).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Clip {
    pub fn schnitt(self, o: Clip) -> Clip {
        Clip { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    pub fn leer(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// Zeichnet in einen Puffer: Koordinaten relativ zum Ursprung (`ox`, `oy`),
/// beschnitten auf `clip`.
pub struct Zeichner<'a> {
    pub p: Zeichenflaeche<'a>,
    /// Fensterecke auf der Zeichenfläche, unabhängig vom Client-Ursprung.
    pub bx: i32,
    pub by: i32,
    pub ox: i32,
    pub oy: i32,
    pub clip: Clip,
    /// Umrandung aller geschriebenen Pixel (Pufferkoordinaten, Dirty-Rect).
    pub beruehrt: Clip,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ausrichtung {
    Zeilen,
    Gedreht { flip: bool },
}

/// Eine ausgeliehene RGB565-Zeichenfläche; die Pixeldaten bleiben beim Besitzer.
pub struct Zeichenflaeche<'a> {
    pub w: usize,
    pub h: usize,
    pub px: &'a mut [u16],
    ausrichtung: Ausrichtung,
}

impl Zeichenflaeche<'_> {
    fn index(&self, x: usize, y: usize) -> usize {
        match self.ausrichtung {
            Ausrichtung::Zeilen => y * self.w + x,
            Ausrichtung::Gedreht { flip: false } => (self.w - 1 - x) * self.h + y,
            Ausrichtung::Gedreht { flip: true } => x * self.h + self.h - 1 - y,
        }
    }
}

/// Leere Umrandung (für `beruehrt`).
pub const LEER: Clip = Clip { x0: i32::MAX, y0: i32::MAX, x1: i32::MIN, y1: i32::MIN };

impl Clip {
    /// Kleinstes Rechteck, das beide enthält (leere zählen nicht).
    pub fn vereinigung(self, o: Clip) -> Clip {
        if o.leer() {
            return self;
        }
        if self.leer() {
            return o;
        }
        Clip { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn flaeche(self) -> i64 {
        if self.leer() { 0 } else { i64::from(self.x1 - self.x0) * i64::from(self.y1 - self.y0) }
    }
    pub fn verschoben(self, dx: i32, dy: i32) -> Clip {
        if self.leer() {
            return self;
        }
        Clip { x0: self.x0 + dx, y0: self.y0 + dy, x1: self.x1 + dx, y1: self.y1 + dy }
    }

    /// Nicht von undurchsichtigen Rechtecken verdeckte Teile ohne Pixelpuffer ausgeben.
    pub fn sichtbare_teile<I: Iterator<Item = Clip> + Clone>(self, verdeckt: I, mut ausgabe: impl FnMut(Clip)) {
        if self.leer() {
            return;
        }
        let mut y = self.y0;
        while y < self.y1 {
            let mut naechstes_y = self.y1;
            for r in verdeckt.clone().map(|r| r.schnitt(self)).filter(|r| !r.leer()) {
                if r.y0 > y {
                    naechstes_y = naechstes_y.min(r.y0);
                } else if r.y1 > y {
                    naechstes_y = naechstes_y.min(r.y1);
                }
            }
            let mut x = self.x0;
            while x < self.x1 {
                let mut naechstes_x = self.x1;
                let mut bedeckt = false;
                for r in verdeckt.clone().map(|r| r.schnitt(self)).filter(|r| !r.leer() && r.y0 <= y && y < r.y1) {
                    if r.x0 > x {
                        naechstes_x = naechstes_x.min(r.x0);
                    } else if r.x1 > x {
                        naechstes_x = naechstes_x.min(r.x1);
                        bedeckt = true;
                    }
                }
                if !bedeckt {
                    ausgabe(Clip { x0: x, y0: y, x1: naechstes_x, y1: naechstes_y });
                }
                x = naechstes_x;
            }
            y = naechstes_y;
        }
    }
}

/// Invertier-Bit für Pixel/Linien (0x01xxxxxx).
pub const INVERT: u32 = 0x0100_0000;
/// Verlaufs-Bit für Rechtecke (0x80RRGGBB).
pub const VERLAUF: u32 = 0x8000_0000;

impl Zeichner<'_> {
    pub fn neu(p: &mut Puffer) -> Zeichner<'_> {
        let clip = Clip { x0: 0, y0: 0, x1: p.w as i32, y1: p.h as i32 };
        let p = Zeichenflaeche { w: p.w, h: p.h, px: &mut p.px, ausrichtung: Ausrichtung::Zeilen };
        Zeichner { p, bx: 0, by: 0, ox: 0, oy: 0, clip, beruehrt: LEER }
    }

    /// Querformat-Koordinaten auf eine ausgeliehene, hochkant liegende Fläche abbilden.
    pub fn neu_gedreht(px: &mut [u16], w: usize, h: usize, flip: bool) -> Result<Zeichner<'_>, &'static str> {
        if w == 0 || h == 0 || w > i32::MAX as usize || h > i32::MAX as usize || w.checked_mul(h) != Some(px.len()) {
            return Err("invalid rotated surface dimensions");
        }
        let clip = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
        let p = Zeichenflaeche { w, h, px, ausrichtung: Ausrichtung::Gedreht { flip } };
        Ok(Zeichner { p, bx: 0, by: 0, ox: 0, oy: 0, clip, beruehrt: LEER })
    }

    fn begrenzter_clip(&self) -> Clip {
        self.clip.schnitt(Clip { x0: 0, y0: 0, x1: self.p.w as i32, y1: self.p.h as i32 })
    }

    /// Rechteck (Koordinaten wie Zeichenaufrufe) als berührt merken.
    fn merke(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let r = Clip { x0: x + self.ox, y0: y + self.oy, x1: x + self.ox + w, y1: y + self.oy + h }.schnitt(self.begrenzter_clip());
        self.beruehrt = self.beruehrt.vereinigung(r);
    }

    #[inline]
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x + self.ox, y + self.oy);
        let clip = self.begrenzter_clip();
        (x >= clip.x0 && x < clip.x1 && y >= clip.y0 && y < clip.y1)
            .then(|| self.p.index(x as usize, y as usize))
    }

    /// Funktion 1: Pixel setzen (oder invertieren).
    pub fn pixel(&mut self, x: i32, y: i32, farbe: u32) {
        if let Some(i) = self.index(x, y) {
            self.p.px[i] = if farbe & INVERT != 0 { !self.p.px[i] } else { zu565(farbe) };
            self.merke(x, y, 1, 1);
        }
    }

    /// Pixel lesen (0x00RRGGBB), ausserhalb 0.
    pub fn lesen(&self, x: i32, y: i32) -> u32 {
        self.index(x, y).map_or(0, |i| von565(self.p.px[i]))
    }

    /// Blend a tightly packed, high-nibble-first 4-bit alpha mask.
    pub fn maske4(&mut self, data: &[u8], x: i32, y: i32, w: usize, h: usize, farbe: u32, clip: Option<(i32, i32, i32, i32)>) {
        let Some(pixels) = w.checked_mul(h) else { return };
        if data.len() < pixels.div_ceil(2) { return; }
        for row in 0..h {
            for col in 0..w {
                let offset = row * w + col;
                let byte = data[offset / 2];
                let alpha = u32::from(if offset % 2 == 0 { byte >> 4 } else { byte & 15 });
                if alpha == 0 { continue; }
                let (px, py) = (x + col as i32, y + row as i32);
                if clip.is_some_and(|(cx, cy, cw, ch)| px < cx || py < cy || px >= cx + cw || py >= cy + ch) {
                    continue;
                }
                let Some(index) = self.index(px, py) else { continue };
                let background = von565(self.p.px[index]);
                let blend = |shift: u32| -> u32 {
                    let fg = (farbe >> shift) & 255u32;
                    let bg = (background >> shift) & 255u32;
                    ((fg * alpha + bg * (15 - alpha) + 7) / 15) << shift
                };
                self.p.px[index] = zu565(blend(16) | blend(8) | blend(0));
            }
        }
        self.merke(x, y, w as i32, h as i32);
    }

    /// Gefülltes Rechteck, Farbe direkt in RGB565.
    pub fn fuellen565(&mut self, x: i32, y: i32, w: i32, h: i32, c: u16) {
        let r = Clip { x0: x + self.ox, y0: y + self.oy, x1: x + self.ox + w, y1: y + self.oy + h }.schnitt(self.begrenzter_clip());
        if r.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        for yy in r.y0..r.y1 {
            if self.p.ausrichtung == Ausrichtung::Zeilen {
                let a = yy as usize * self.p.w;
                self.p.px[a + r.x0 as usize..a + r.x1 as usize].fill(c);
            } else {
                for xx in r.x0..r.x1 {
                    let i = self.p.index(xx as usize, yy as usize);
                    self.p.px[i] = c;
                }
            }
        }
    }

    /// Funktion 13: Rechteck `w`×`h`; mit Verlaufs-Bit wird die Farbe je
    /// Zeile um 1 je Kanal dunkler (wie der KolibriOS-Kern).
    pub fn rechteck(&mut self, x: i32, y: i32, w: i32, h: i32, farbe: u32) {
        if farbe & VERLAUF == 0 {
            self.fuellen565(x, y, w, h, zu565(farbe));
            return;
        }
        let mut c = farbe & 0xFF_FFFF;
        for k in 0..h {
            self.fuellen565(x, y + k, w, 1, zu565(c));
            let ab = |v: u32| v.saturating_sub(1);
            c = (ab(c >> 16 & 0xFF) << 16) | (ab(c >> 8 & 0xFF) << 8) | ab(c & 0xFF);
        }
    }

    /// Funktion 38: Linie inklusive Endpunkt (Bresenham), Invertieren möglich.
    pub fn linie(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, farbe: u32) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.pixel(x, y, farbe);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Funktion 65 (und 7 = 24 bpp, Zeilenabstand 0): Bild mit `bpp` Bit je
    /// Pixel, Palette für bpp ≤ 8, `zeilen_extra` Bytes nach jeder Zeile.
    #[allow(clippy::too_many_arguments)]
    pub fn bild(&mut self, data: &[u8], w: i32, h: i32, x: i32, y: i32, bpp: u32, palette: &[u32], zeilen_extra: i32) {
        let zeile_bits = |w: i32| (w as usize * bpp as usize).div_ceil(8);
        let schritt = match bpp {
            9 => w as usize,
            15 | 16 => 2 * w as usize,
            24 => 3 * w as usize,
            32 => 4 * w as usize,
            1 | 2 | 4 | 8 => zeile_bits(w),
            _ => return,
        };
        let pal = |i: usize| palette.get(i).copied().unwrap_or(0);
        self.merke(x, y, w, h);
        // 16 bpp ist schon das Format des Puffers (RGB565): einmal je Bild
        // beschneiden, dann ganze Zeilen übernehmen (B5: Browser scrollt
        // flüssig – vorher Umweg über 24 Bit und Prüfung je Bildpunkt)
        if bpp == 16 && zeilen_extra >= 0 {
            self.bild565(data, w, h, x, y, schritt + zeilen_extra as usize);
            return;
        }
        let mut off = 0usize;
        for yy in 0..h {
            let z = match data.get(off..off + schritt) {
                Some(z) => z,
                None => return,
            };
            for xx in 0..w {
                let xu = xx as usize;
                let c = match bpp {
                    1 => pal(usize::from(z[xu / 8] >> (7 - xu % 8) & 1)),
                    2 => pal(usize::from(z[xu / 4] >> (6 - 2 * (xu % 4)) & 3)),
                    4 => pal(usize::from(z[xu / 2] >> (4 - 4 * (xu % 2)) & 15)),
                    8 => pal(usize::from(z[xu])),
                    9 => {
                        let g = u32::from(z[xu]);
                        g << 16 | g << 8 | g
                    }
                    15 => {
                        let v = u32::from(u16::from_le_bytes([z[2 * xu], z[2 * xu + 1]]));
                        let (r, g, b) = (v >> 10 & 31, v >> 5 & 31, v & 31);
                        (r << 3 | r >> 2) << 16 | (g << 3 | g >> 2) << 8 | (b << 3 | b >> 2)
                    }
                    16 => von565(u16::from_le_bytes([z[2 * xu], z[2 * xu + 1]])),
                    24 => u32::from(z[3 * xu + 2]) << 16 | u32::from(z[3 * xu + 1]) << 8 | u32::from(z[3 * xu]),
                    _ => u32::from(z[4 * xu + 2]) << 16 | u32::from(z[4 * xu + 1]) << 8 | u32::from(z[4 * xu]),
                };
                if let Some(i) = self.index(x + xx, y + yy) {
                    self.p.px[i] = zu565(c);
                }
            }
            off = (off as isize + schritt as isize + zeilen_extra as isize).max(0) as usize;
        }
    }

    /// Funktion 65 mit 16 bpp: RGB565 (Little Endian) zeilenweise in den
    /// Puffer, `abstand` Bytes von Zeile zu Zeile. Wie der allgemeine Weg:
    /// fehlt einer Zeile ein Teil der Daten, endet das Bild dort.
    fn bild565(&mut self, data: &[u8], w: i32, h: i32, x: i32, y: i32, abstand: usize) {
        let r = Clip { x0: x + self.ox, y0: y + self.oy, x1: x + self.ox + w, y1: y + self.oy + h }.schnitt(self.begrenzter_clip());
        if r.leer() {
            return;
        }
        let zeile = 2 * w as usize;
        let links = 2 * (r.x0 - x - self.ox) as usize;
        let n = (r.x1 - r.x0) as usize;
        for zy in r.y0..r.y1 {
            let off = (zy - y - self.oy) as usize * abstand;
            let Some(z) = data.get(off..off + zeile) else { return };
            if self.p.ausrichtung == Ausrichtung::Zeilen {
                let a = zy as usize * self.p.w + r.x0 as usize;
                #[cfg(target_endian = "little")]
                {
                    let source = &z[links..links + 2 * n];
                    let destination = &mut self.p.px[a..a + n];
                    // SAFETY: the source and destination rows are disjoint, and
                    // little-endian RGB565 bytes match the row-major u16 buffer.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            source.as_ptr(),
                            destination.as_mut_ptr().cast::<u8>(),
                            source.len(),
                        );
                    }
                }
                #[cfg(target_endian = "big")]
                for (d, s) in self.p.px[a..a + n].iter_mut().zip(z[links..links + 2 * n].chunks_exact(2)) {
                    *d = u16::from_le_bytes([s[0], s[1]]);
                }
            } else {
                for (x, s) in (r.x0..r.x1).zip(z[links..links + 2 * n].chunks_exact(2)) {
                    let i = self.p.index(x as usize, zy as usize);
                    self.p.px[i] = u16::from_le_bytes([s[0], s[1]]);
                }
            }
        }
    }

    /// Funktion 73 (ROP 0 = Kopie): 32-bpp-Quelle (BGRX), Ziel- und
    /// Quellrechteck mit Beschnitt, `transparent`: Pixel mit Alpha 0 auslassen.
    #[allow(clippy::too_many_arguments)]
    pub fn blit32(
        &mut self,
        ziel: (i32, i32, i32, i32),
        quelle: (i32, i32, i32, i32),
        data: &[u8],
        zeile_bytes: usize,
        transparent: bool,
    ) {
        let (zx, zy, zw, zh) = ziel;
        let (qx, qy, qw, qh) = quelle;
        let w = zw.min(qw);
        let h = zh.min(qh);
        self.merke(zx, zy, w, h);
        for yy in 0..h {
            let sy = qy + yy;
            if sy < 0 {
                continue;
            }
            for xx in 0..w {
                let sx = qx + xx;
                if sx < 0 {
                    continue;
                }
                let o = sy as usize * zeile_bytes + sx as usize * 4;
                let Some(p) = data.get(o..o + 4) else { continue };
                if transparent && p[3] == 0 {
                    continue;
                }
                let c = u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]);
                if let Some(i) = self.index(zx + xx, zy + yy) {
                    self.p.px[i] = zu565(c);
                }
            }
        }
    }

    /// Puffer `q` an (x, y) kopieren (Compositor).
    pub fn puffer(&mut self, q: &Puffer, x: i32, y: i32) {
        let r = Clip { x0: x + self.ox, y0: y + self.oy, x1: x + self.ox + q.w as i32, y1: y + self.oy + q.h as i32 }
            .schnitt(self.begrenzter_clip());
        if r.leer() {
            return;
        }
        self.beruehrt = self.beruehrt.vereinigung(r);
        let qx0 = (r.x0 - x - self.ox) as usize;
        let n = (r.x1 - r.x0) as usize;
        for yy in r.y0..r.y1 {
            let qy = (yy - y - self.oy) as usize;
            let b = qy * q.w + qx0;
            if self.p.ausrichtung == Ausrichtung::Zeilen {
                let a = yy as usize * self.p.w + r.x0 as usize;
                self.p.px[a..a + n].copy_from_slice(&q.px[b..b + n]);
            } else {
                for (x, &pixel) in (r.x0..r.x1).zip(&q.px[b..b + n]) {
                    let i = self.p.index(x as usize, yy as usize);
                    self.p.px[i] = pixel;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_ausserhalb_der_flaeche_bleibt_begrenzt() {
        let ausgabe = |z: &mut Zeichner<'_>| {
            z.clip = Clip { x0: -20, y0: -20, x1: 20, y1: 20 };
            z.pixel(-1, 0, 0xff0000);
            z.pixel(4, 3, 0x00ff00);
            z.fuellen565(-2, -2, 4, 4, zu565(0x0000ff));
            z.bild(&[0x34, 0x12, 0x78, 0x56, 0xbc, 0x9a, 0xf0, 0xde], 2, 2, 3, 2, 16, &[], 0);
            z.puffer(&Puffer::neu(2, 2, 0xabcdef), -1, 2);
            assert_eq!(z.beruehrt, Clip { x0: 0, y0: 0, x1: 4, y1: 3 });
        };
        let mut referenz = Puffer::neu(4, 3, 0);
        ausgabe(&mut Zeichner::neu(&mut referenz));
        for flip in [false, true] {
            let mut px = vec![0; 12];
            ausgabe(&mut Zeichner::neu_gedreht(&mut px, 4, 3, flip).unwrap());
            for y in 0..3 {
                for x in 0..4 {
                    let index = if flip { x * 3 + 2 - y } else { (3 - x) * 3 + y };
                    assert_eq!(px[index], referenz.px[y * 4 + x]);
                }
            }
        }
    }

    #[test]
    fn sichtbare_teile_sind_lueckenlos_und_ueberlappen_nicht() {
        let bereich = Clip { x0: 0, y0: 0, x1: 7, y1: 6 };
        let verdeckt = [
            Clip { x0: -2, y0: 1, x1: 3, y1: 4 },
            Clip { x0: 2, y0: 2, x1: 6, y1: 5 },
            Clip { x0: 4, y0: -1, x1: 8, y1: 3 },
            Clip { x0: 4, y0: 4, x1: 4, y1: 6 },
        ];
        let mut gezeichnet = [0u8; 42];
        bereich.sichtbare_teile(verdeckt.iter().copied(), |teil| {
            for y in teil.y0..teil.y1 {
                for x in teil.x0..teil.x1 {
                    gezeichnet[y as usize * 7 + x as usize] += 1;
                }
            }
        });
        for y in 0..6 {
            for x in 0..7 {
                let soll = !verdeckt.iter().any(|r| !r.leer() && x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1);
                assert_eq!(gezeichnet[y as usize * 7 + x as usize], u8::from(soll), "x={x}, y={y}");
            }
        }
        let mut aufrufe = 0;
        bereich.sichtbare_teile([bereich].into_iter(), |_| aufrufe += 1);
        assert_eq!(aufrufe, 0);
        LEER.sichtbare_teile([bereich].into_iter(), |_| aufrufe += 1);
        assert_eq!(aufrufe, 0);
    }

    #[test]
    fn sichtbare_teile_stimmen_fuer_verschiedene_ueberdeckungen() {
        let basis = Clip { x0: 0, y0: 0, x1: 4, y1: 3 };
        let rechtecke: Vec<_> = (-1..=4).flat_map(|x0| {
            (-1..=3).flat_map(move |y0| {
                (x0..=4).flat_map(move |x1| (y0..=3).map(move |y1| Clip { x0, y0, x1, y1 }))
            })
        }).collect();
        for &a in &rechtecke {
            for &b in &rechtecke {
                let mut pixel = [0u8; 12];
                basis.sichtbare_teile([a, b].into_iter(), |r| {
                    for y in r.y0..r.y1 {
                        for x in r.x0..r.x1 {
                            pixel[y as usize * 4 + x as usize] += 1;
                        }
                    }
                });
                for y in 0..3 {
                    for x in 0..4 {
                        let verdeckt = [a, b].iter().any(|r| !r.leer() && r.x0 <= x && x < r.x1 && r.y0 <= y && y < r.y1);
                        assert_eq!(pixel[y as usize * 4 + x as usize], u8::from(!verdeckt), "{a:?} {b:?} at {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn gedrehte_flaeche_ordnet_panelpixel_und_prueft_groesse() {
        for (flip, erwartet) in [
            (false, [2, 5, 1, 4, 0, 3]),
            (true, [3, 0, 4, 1, 5, 2]),
        ] {
            let mut px = [0; 6];
            let mut z = Zeichner::neu_gedreht(&mut px, 3, 2, flip).unwrap();
            for y in 0..2 {
                for x in 0..3 {
                    z.fuellen565(x, y, 1, 1, (y * 3 + x) as u16);
                }
            }
            assert_eq!(px, erwartet);
        }
        assert!(Zeichner::neu_gedreht(&mut [0; 5], 3, 2, false).is_err());
        assert!(Zeichner::neu_gedreht(&mut [], 0, 0, false).is_err());
    }

    #[test]
    fn gedrehte_flaeche_zeichnet_wie_zeilenpuffer() {
        fn zeichnen(z: &mut Zeichner<'_>) {
            z.ox = 1;
            z.oy = 1;
            z.clip = Clip { x0: 1, y0: 1, x1: 6, y1: 4 };
            z.rechteck(0, 0, 5, 3, 0x385676);
            z.linie(-1, 0, 4, 2, 0xFF0000);
            z.pixel(1, 1, INVERT);
            z.maske4(&[0xF8, 0x40], 1, 0, 3, 1, 0xFFFFFF, None);
            z.bild(&[0x00, 0xF8, 0xE0, 0x07, 0x1F, 0x00, 0xFF, 0xFF], 2, 2, 2, 1, 16, &[], 0);
            z.blit32((0, 2, 2, 1), (0, 0, 2, 1), &[0, 0, 255, 255, 255, 0, 0, 255], 8, false);
            z.puffer(&Puffer::neu(2, 2, 0x00FFFF), -1, 1);
        }
        let (w, h) = (7, 5);
        let mut reference = Puffer::neu(w, h, 0x102030);
        zeichnen(&mut Zeichner::neu(&mut reference));
        for flip in [false, true] {
            let mut pixels = vec![zu565(0x102030); w * h];
            let mut z = Zeichner::neu_gedreht(&mut pixels, w, h, flip).unwrap();
            zeichnen(&mut z);
            z.ox = 0;
            z.oy = 0;
            z.clip = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
            for y in 0..h {
                for x in 0..w {
                    assert_eq!(z.lesen(x as i32, y as i32), von565(reference.px[y * w + x]), "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }

    #[test]
    fn gedrehte_flaeche_schont_ueberlappende_fenster() {
        let (w, h) = (8usize, 5usize);
        let ganz = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
        let oben = Clip { x0: 2, y0: 1, x1: 6, y1: 4 };
        for flip in [false, true] {
            let mut px = vec![0; w * h];
            let mut z = Zeichner::neu_gedreht(&mut px, w, h, flip).unwrap();
            z.fuellen565(oben.x0, oben.y0, oben.x1 - oben.x0, oben.y1 - oben.y0, zu565(0x0000FF));
            ganz.sichtbare_teile([oben].into_iter(), |clip| {
                z.clip = clip;
                z.fuellen565(0, 0, w as i32, h as i32, zu565(0xFF0000));
            });
            z.clip = ganz;
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    let in_oben = x >= oben.x0 && x < oben.x1 && y >= oben.y0 && y < oben.y1;
                    assert_eq!(z.lesen(x, y), if in_oben { 0x0000FF } else { 0xFF0000 }, "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }

    #[test]
    fn maske4_blends_and_clips() {
        let mut p = Puffer::neu(3, 1, 0x0000FF);
        let mut z = Zeichner::neu(&mut p);
        z.maske4(&[0x0F, 0x80], -1, 0, 3, 1, 0xFF0000, None);
        assert_eq!(z.lesen(0, 0), 0xFF0000);
        let mixed = z.lesen(1, 0);
        assert!((mixed >> 16) > 100 && (mixed & 255) > 100);
        assert_eq!(z.lesen(2, 0), 0x0000FF);
        z.maske4(&[0xFF, 0xF0], 0, 0, 3, 1, 0x00FF00, Some((1, 0, 1, 1)));
        assert_eq!(z.lesen(0, 0), 0xFF0000);
        assert_eq!(z.lesen(1, 0), 0x00FF00);
        assert_eq!(z.lesen(2, 0), 0x0000FF);
    }

    #[test]
    fn bild_16bpp_zeilen_beschnitten() {
        // 5×4-Bild mit 2 Byte Zeilen-Zusatz, teils ausserhalb (links, unten)
        // und mit Versatz des Arbeitsbereichs – Ergebnis wie je Bildpunkt
        let (w, h, extra) = (5i32, 4i32, 2usize);
        let mut data = Vec::new();
        for yy in 0..h {
            for xx in 0..w {
                data.extend_from_slice(&(0x1234u16.wrapping_mul((yy * 7 + xx + 1) as u16)).to_le_bytes());
            }
            data.extend_from_slice(&[0xEE; 2]);
        }
        let mut p = Puffer::neu(8, 6, 0);
        let mut z = Zeichner::neu(&mut p);
        z.ox = 1;
        z.oy = 1;
        z.clip = Clip { x0: 1, y0: 1, x1: 8, y1: 4 };
        z.bild(&data, w, h, -2, 1, 16, &[], extra as i32);
        let beruehrt = z.beruehrt;
        for py in 0..6i32 {
            for px in 0..8i32 {
                let (bx, by) = (px - 1 + 2, py - 1 - 1);
                let innen = (1..8).contains(&px) && (1..4).contains(&py) && (0..w).contains(&bx) && (0..h).contains(&by);
                let soll = if innen {
                    let o = by as usize * (2 * w as usize + extra) + 2 * bx as usize;
                    u16::from_le_bytes([data[o], data[o + 1]])
                } else {
                    zu565(0)
                };
                assert_eq!(p.px[py as usize * 8 + px as usize], soll, "Bildpunkt {px},{py}");
            }
        }
        assert_eq!(beruehrt, Clip { x0: 1, y0: 2, x1: 4, y1: 4 });
        // zu wenig Daten: endet an der ersten unvollständigen Zeile
        let mut p = Puffer::neu(4, 4, 0);
        let mut z = Zeichner::neu(&mut p);
        z.bild(&[0xFF; 2 * 4 + 3], 4, 2, 0, 0, 16, &[], 0);
        assert_eq!(&p.px[..4], &[0xFFFF; 4]);
        assert_eq!(&p.px[4..8], &[0; 4]);
    }

    #[test]
    fn bild_16bpp_zeilenkopie_behandelt_unaligned_source_und_padding() {
        let mut storage = vec![0; 11];
        let start = if (storage.as_ptr() as usize) & 1 == 0 { 1 } else { 2 };
        let pixels = [0x34, 0x12, 0x78, 0x56, 0xBB, 0xEF, 0xCD, 0xCD, 0xAB];
        storage[start..start + pixels.len()].copy_from_slice(&pixels);
        let data = &storage[start..start + pixels.len()];
        assert_eq!((data.as_ptr() as usize) & 1, 1);

        let mut p = Puffer::neu(2, 2, 0);
        Zeichner::neu(&mut p).bild(data, 2, 2, 0, 0, 16, &[], 1);
        assert_eq!(p.px, [0x1234, 0x5678, 0xCDEF, 0xABCD]);
    }

    #[test]
    fn farben_hin_und_zurueck() {
        for c in [0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF] {
            assert_eq!(von565(zu565(c)), c);
        }
    }

    #[test]
    fn linie_mit_endpunkt_und_clip() {
        let mut p = Puffer::neu(10, 10, 0);
        let mut z = Zeichner::neu(&mut p);
        z.linie(0, 0, 9, 9, 0xFFFFFF);
        z.linie(-5, 2, 20, 2, 0xFF0000);
        assert_eq!(z.lesen(9, 9), 0xFFFFFF);
        assert_eq!(z.lesen(0, 2), 0xFF0000);
        assert_eq!(z.lesen(9, 2), 0xFF0000);
        assert_eq!(z.lesen(3, 4), 0);
    }

    #[test]
    fn palettenbild_1bit_msb_zuerst() {
        let mut p = Puffer::neu(8, 1, 0);
        let mut z = Zeichner::neu(&mut p);
        z.bild(&[0b1000_0001], 8, 1, 0, 0, 1, &[0x000000, 0xFFFFFF], 0);
        assert_eq!(z.lesen(0, 0), 0xFFFFFF);
        assert_eq!(z.lesen(1, 0), 0);
        assert_eq!(z.lesen(7, 0), 0xFFFFFF);
    }
}
