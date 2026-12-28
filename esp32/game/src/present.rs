//! Ausgabe auf das hochkant eingebaute Panel (720×1280): Aufteilung des
//! Bildes in Streifen, Lage jedes Blocks nach Vergrössern und Drehen durch den
//! PPA des ESP32-P4, Nearest-Neighbor-Vergrösserung und ein Rechenmodell des
//! PPA für Tests am PC.
//!
//! Ablauf pro Streifen (siehe Firmware, `pipeline.rs`):
//!
//! * Farbe und Tiefe eines Streifens liegen im **internen RAM** (je
//!   [`STRIP_PX`] Pixel); der Tiefenpuffer verlässt ihn nie.
//! * **Scharf (Nearest-Neighbor):** Die CPU vergrößert die Pixel blockweise
//!   ([`upscale_nearest`], je [`CHUNK_PX`] Pixel, ebenfalls intern); der PPA
//!   dreht den Block und vergrössert bei 320×180 noch einmal ×2 (bilinear auf
//!   schon verdoppelten Pixeln – bleibt fast scharf, siehe [`Layout::cpu_scale`]).
//! * **Weich (bilinear):** Der PPA vergrössert und dreht den Streifen direkt.

/// Pixel eines Render-Streifens (Farbe bzw. Tiefe, je 2 Byte = 20 KB):
/// 16 Zeilen bei 640, 32 Zeilen bei 320 Pixeln Breite.
pub const STRIP_PX: usize = 640 * 8;
/// Pixel eines vergrösserten Blocks (40 KB): 1280×16 Panelpixel, also
/// 8 Quellzeilen bei Faktor 2 bzw. 4 bei Faktor 4.
pub const CHUNK_PX: usize = 1280 * 16;

/// Geometrie eines Frames: Renderauflösung (quer) → Panel (hochkant).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Renderauflösung (quer).
    pub w: usize,
    pub h: usize,
    /// Scale factor in sixteenths, the PPA's resolution (32 = ×2 for 640×360
    /// on 720×1280, 20 = ×1.25 on 480×800).
    pub scale16: usize,
    /// The same for the lines (along `panel_w`). Differs by a few percent
    /// where only that fills the panel (512×320 on 480×800: 25 and 24).
    pub scale16_kurz: usize,
    /// Panel (hochkant), z. B. 480×800.
    pub panel_w: usize,
    pub panel_h: usize,
    /// 270° statt 90° gegen den Uhrzeigersinn drehen („Bild drehen“).
    pub flip: bool,
}

impl Layout {
    /// The largest picture with the same aspect ratio that fits the panel;
    /// the rest becomes black bars of equal width. Every block must come out
    /// as a whole number of panel lines, or there would be gaps between them.
    pub fn new(w: usize, h: usize, panel_w: usize, panel_h: usize, flip: bool) -> Self {
        let scale16 = (panel_h * 16 / w.max(1)).min(panel_w * 16 / h.max(1));
        // Exactly filled with two nearly equal factors? Then without bars.
        let (lang, kurz) = (panel_h * 16 / w.max(1), panel_w * 16 / h.max(1));
        let voll = lang * w == panel_h * 16 && kurz * h == panel_w * 16 && lang.abs_diff(kurz) * 20 <= lang;
        let (scale16, scale16_kurz) = if voll { (lang, kurz) } else { (scale16, scale16) };
        let l = Self { w, h, scale16, scale16_kurz, panel_w, panel_h, flip };
        let ganz = |rows: usize| (rows * scale16_kurz).is_multiple_of(16);
        let letzter = |step: usize| if h % step == 0 { step } else { h % step };
        assert!(
            (w * scale16).is_multiple_of(16)
                && [l.strip_rows(), l.chunk_rows()].into_iter().all(|r| ganz(r) && ganz(letzter(r))),
            "factor {scale16}/16 does not split the strips evenly: {w}x{h}"
        );
        l
    }

    /// `n` source pixels in panel pixels.
    pub fn scaled(&self, n: usize) -> usize {
        n * self.scale16 / 16
    }

    /// `n` source lines in panel lines.
    pub fn scaled_kurz(&self, n: usize) -> usize {
        n * self.scale16_kurz / 16
    }

    /// Left/right bar with the panel in landscape (along `panel_h`).
    pub fn margin_long(&self) -> usize {
        (self.panel_h - self.scaled(self.w)) / 2
    }

    /// Top/bottom bar with the panel in landscape (along `panel_w`).
    pub fn margin_short(&self) -> usize {
        (self.panel_w - self.scaled_kurz(self.h)) / 2
    }

    /// Zeilen pro Render-Streifen.
    pub fn strip_rows(&self) -> usize {
        // as many as fit, but only whole panel lines
        let r = (STRIP_PX / self.w).max(1);
        let schritt = (1..=16).find(|s| (s * self.scale16_kurz).is_multiple_of(16)).unwrap_or(1);
        (r / schritt * schritt).max(schritt).min(self.h)
    }

    /// Anzahl der Streifen.
    pub fn strips(&self) -> usize {
        self.h.div_ceil(self.strip_rows())
    }

    /// Zeilen `[y0, y1)` des Streifens `k`.
    pub fn strip(&self, k: usize) -> (usize, usize) {
        let r = self.strip_rows();
        let y0 = (k * r).min(self.h);
        (y0, (y0 + r).min(self.h))
    }

    /// Sharp upscaling by the CPU (nearest neighbour): ×2. The PPA does the
    /// rest (bilinear; on doubled pixels it stays nearly sharp, even when it
    /// scales down again as for ×1.25). An odd factor (512 → 800: 25/16)
    /// cannot be halved, the PPA then does all of it.
    pub fn cpu_scale(&self) -> usize {
        if (self.scale16 | self.scale16_kurz).is_multiple_of(2) { 2 } else { 1 }
    }

    /// The remaining factors (sixteenths; along the picture's width and
    /// height) the PPA applies to each block.
    pub fn ppa_scale16(&self) -> (usize, usize) {
        (self.scale16 / self.cpu_scale(), self.scale16_kurz / self.cpu_scale())
    }

    /// Quellzeilen pro vergrössertem Block (Nearest-Neighbor um [`Layout::cpu_scale`]).
    pub fn chunk_rows(&self) -> usize {
        let c = self.cpu_scale();
        (CHUNK_PX / (self.w * c * c)).max(1)
    }

    /// Stelle (x, y) im Panel, an die der PPA den (vergrösserten, gedrehten)
    /// Block der Quellzeilen `[y0, y1)` schreibt. 90° gegen den
    /// Uhrzeigersinn: quer (X, Y) → hochkant (Y, Breite−1−X); 270°:
    /// (Höhe−1−Y, X).
    pub fn block_offset(&self, y0: usize, y1: usize) -> (usize, usize) {
        let (long, short) = (self.margin_long(), self.margin_short());
        if self.flip { (self.panel_w - short - self.scaled_kurz(y1), long) } else { (short + self.scaled_kurz(y0), long) }
    }
}

/// Z95: Was sich in einem Bild (bis 640×360) geändert hat, je Gruppe von
/// [`Geaendert::ZEILEN`] Zeilen die Spalten von–bis. Ein Knopf, der aufleuchtet,
/// kostet so seine Breite, nicht die des Bildschirms; Uhr unten und Liste oben
/// ziehen nicht alles dazwischen mit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geaendert {
    spalten: [(u16, u16); Geaendert::GRUPPEN],
}

impl Geaendert {
    pub const ZEILEN: usize = 8;
    const GRUPPEN: usize = 360 / Self::ZEILEN;
    const LEER: (u16, u16) = (u16::MAX, 0);

    /// Nichts geändert.
    pub const fn nichts() -> Geaendert {
        Geaendert { spalten: [Self::LEER; Self::GRUPPEN] }
    }

    /// Alles geändert.
    pub const fn alles() -> Geaendert {
        Geaendert { spalten: [(0, u16::MAX); Self::GRUPPEN] }
    }

    /// Wie viele Punkte eines `w` breiten Bilds das sind.
    pub fn flaeche(&self, w: usize) -> usize {
        self.spalten.iter().map(|s| usize::from(s.1).min(w).saturating_sub(usize::from(s.0)) * Self::ZEILEN).sum()
    }

    /// Rechteck `x0..x1` × `y0..y1` dazu (Teile ausserhalb zählen nicht).
    pub fn dazu(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (x0, y0, x1) = (x0.clamp(0, 0xFFFF), y0.max(0) as usize, x1.clamp(0, 0xFFFF));
        if x0 >= x1 || y1 <= y0 as i32 {
            return;
        }
        let bis = (y1 as usize).div_ceil(Self::ZEILEN).min(Self::GRUPPEN);
        for s in self.spalten.iter_mut().take(bis).skip(y0 / Self::ZEILEN) {
            *s = (s.0.min(x0 as u16), s.1.max(x1 as u16));
        }
    }

    /// Was sich in `self` oder `o` geändert hat.
    pub fn vereint(mut self, o: &Geaendert) -> Geaendert {
        for (s, o) in self.spalten.iter_mut().zip(&o.spalten) {
            *s = (s.0.min(o.0), s.1.max(o.1));
        }
        self
    }

    /// Geänderte Spalten der Zeilen `y0..y1` eines `w` breiten Bilds, auf
    /// Vierergruppen erweitert (Faktor 1,25 rechnet mit vier Punkten).
    pub fn in_zeilen(&self, y0: usize, y1: usize, w: usize) -> Option<(usize, usize)> {
        let gruppen = self.spalten.iter().take(y1.div_ceil(Self::ZEILEN)).skip(y0 / Self::ZEILEN);
        let (a, b) = gruppen.fold(Self::LEER, |g, s| (g.0.min(s.0), g.1.max(s.1)));
        (a < b && usize::from(a) < w).then(|| (usize::from(a) & !3, usize::from(b).next_multiple_of(4).min(w)))
    }
}

/// S3: Quellzeilen `y0..y0+rows` (je `w` Pixel, quer) verdoppeln und wie
/// der PPA gedreht in den Bildspeicher `fb` (hochkant, `panel_w` breit,
/// 2·w hoch) schreiben. 90° gegen den Uhrzeigersinn: Quellpixel (x, y) →
/// Panelspalten 2y, 2y+1 und Panelzeilen 2w−1−2x, 2w−2−2x; gedreht (270°):
/// Spalten panel_w−2−2y, panel_w−1−2y und Zeilen 2x, 2x+1. Je Panelzeile
/// entstehen 2·rows Pixel am Stück (als u32-Paare geschrieben). Nur die
/// Quellspalten `spalten` (von, bis).
///
/// # Safety
/// `fb` zeigt auf panel_w × 2w Pixel, 4-Byte-ausgerichtet; 2·(y0+rows) ≤
/// panel_w; `src` hat mindestens w·rows Pixel.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn drehen_verdoppelt(src: &[u16], w: usize, rows: usize, spalten: (usize, usize), fb: *mut u16, y0: usize, panel_w: usize, flip: bool) {
    assert!(spalten.1 <= w && src.len() >= w * rows && 2 * (y0 + rows) <= panel_w, "Streifen ausserhalb");
    for x in spalten.0..spalten.1 {
        // zwei Panelzeilen je Quellspalte
        let (za, zb) = if flip { (2 * x, 2 * x + 1) } else { (2 * w - 1 - 2 * x, 2 * w - 2 - 2 * x) };
        // SAFETY: za, zb < 2w; Spalten im Bereich laut Vorbedingung; gerade
        // Spalte → 4-Byte-ausgerichtet.
        unsafe {
            let a = fb.add(za * panel_w).cast::<u32>();
            let b = fb.add(zb * panel_w).cast::<u32>();
            for r in 0..rows {
                let p = u32::from(*src.get_unchecked(r * w + x));
                let v = p | p << 16;
                let spalte = if flip { (panel_w - 2 - 2 * (y0 + r)) / 2 } else { y0 + r };
                a.add(spalte).write(v);
                b.add(spalte).write(v);
            }
        }
    }
}

/// Eine der vier Ecken des Punkts `c`; `a`, `b` = die Nachbarn an ihren beiden
/// Seiten. Sind die einander ähnlich und `c` anders, läuft eine schräge Kante
/// durch die Ecke: halb mischen. Sonst bleibt sie hart. (Verglichen wird das
/// Grün, es trägt fast die ganze Helligkeit.)
#[inline(always)]
fn ecke(c: u32, a: u32, b: u32) -> u32 {
    let gruen = |p: u32| p >> 5 & 63;
    let (gc, ga, gb) = (gruen(c), gruen(a), gruen(b));
    let anders = ga.abs_diff(gc).min(gb.abs_diff(gc));
    if ga.abs_diff(gb) + 2 < anders { mittel_ab(c, mittel_auf(a, b)) } else { c }
}

/// Zwei Punktepaare vergleichen: 0, wenn sich das Grün je um höchstens 3–4
/// Stufen unterscheidet (Verläufe und Raster sind keine Kanten); sonst steht in
/// der Hälfte des betroffenen Punkts etwas.
#[inline(always)]
fn kante(a: u32, b: u32) -> u32 {
    const GRUEN: u32 = 0x07E0_07E0;
    const EINS: u32 = 0x0800_0800;
    ((((a & GRUEN) | EINS) - (b & GRUEN) + 0x0060_0060) & 0x0F00_0F00) ^ EINS
}

/// Z98: wie [`drehen_verdoppelt`], danach schräge Kanten geglättet: Schrift
/// und Rundungen verlieren die Treppen, gerade Kanten und Flächen bleiben
/// scharf. Gesucht werden die Kanten zeilenweise, zwei Punkte auf einmal;
/// gerechnet wird nur an ihnen.
///
/// `bild` = das ganze Quellbild (`w` breit, gerade), denn die Zeilen über und
/// unter dem Streifen zählen mit: Ändert sich ein Punkt, ändern sich auch
/// seine Nachbarn.
///
/// # Safety
/// Wie [`drehen_verdoppelt`]; `y0 + rows` Zeilen liegen im Bild.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn drehen_verdoppelt_glatt(bild: &[u16], w: usize, rows: usize, spalten: (usize, usize), fb: *mut u16, y0: usize, panel_w: usize, flip: bool) {
    /// Zeilen eines Streifens und Punkte einer Zeile höchstens.
    const H: usize = 16;
    const W: usize = 640;
    let hoch = bild.len() / w.max(1);
    assert!(w.is_multiple_of(2) && w <= W && rows <= H && spalten.1 <= w && y0 + rows <= hoch && 2 * (y0 + rows) <= panel_w, "Streifen ausserhalb");
    if spalten.0 >= spalten.1 {
        return;
    }
    // SAFETY: vom Aufrufer.
    unsafe { drehen_verdoppelt(&bild[y0 * w..(y0 + rows) * w], w, rows, spalten, fb, y0, panel_w, flip) };
    // Je Zeile ein Bit je Punkt: hat er eine Kante zu einem Nachbarn?
    let mut marken = [[0u32; W / 32 + 1]; H];
    let mut merken = |zeile: usize, x: usize, k: u32, breit: u32| {
        // Bit 0: Punkt x, Bit 1: Punkt x + 1
        let bits = u32::from(k & 0xFFFF != 0) * breit | u32::from(k >> 16 != 0) * (breit << 1);
        let (wort, b) = (x / 32, x % 32);
        marken[zeile][wort] |= bits << b;
        if b >= 30 {
            marken[zeile][wort + 1] |= bits >> (32 - b);
        }
    };
    let (von, bis) = (spalten.0.saturating_sub(2) & !1, (spalten.1 + 2).next_multiple_of(2).min(w));
    // Zwei Punkte auf einmal: Das Bild beginnt auf 4 Byte ausgerichtet (Vec im
    // Heap), `w` und `x` sind gerade. `read_unaligned` übersetzt Rust für den
    // P4 in vier einzelne Bytes.
    let ausgerichtet = bild.as_ptr().align_offset(4) == 0;
    // SAFETY: x + 1 < w, y < hoch, also beide Punkte im Bild; ausgerichtet
    // gelesen nur, wenn es das Bild ist.
    let paar = |y: usize, x: usize| unsafe {
        let p = bild.as_ptr().add(y * w + x);
        if ausgerichtet { p.cast::<u32>().read() } else { u32::from(p.read()) | u32::from(p.add(1).read()) << 16 }
    };
    if y0 > 0 {
        // die Zeile über dem Streifen: nur ihre Kanten zur ersten darin
        for x in (von..bis).step_by(2) {
            let k = kante(paar(y0 - 1, x), paar(y0, x));
            if k != 0 {
                merken(0, x, k, 1);
            }
        }
    }
    for y in y0..y0 + rows {
        let mut c = paar(y, von);
        for x in (von..bis).step_by(2) {
            // rechter Nachbar beider Punkte; am Rand der letzte selbst
            let danach = if x + 2 < w { paar(y, x + 2) } else { c >> 16 };
            let k = kante(c, c >> 16 | danach << 16);
            if k != 0 {
                // beide Seiten der Kante: der Punkt und der rechts davon
                merken(y - y0, x, k, 0b11);
            }
            if y + 1 < hoch {
                let k = kante(c, paar(y + 1, x));
                if k != 0 {
                    merken(y - y0, x, k, 1);
                    if y + 1 < y0 + rows {
                        merken(y + 1 - y0, x, k, 1);
                    }
                }
            }
            c = danach;
        }
    }
    for (k, zeile) in marken.iter().enumerate().take(rows) {
        let y = y0 + k;
        let (oben, unten) = (y.saturating_sub(1), (y + 1).min(hoch - 1));
        for (wort, &bits) in zeile.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let x = wort * 32 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if x < spalten.0 || x >= spalten.1 {
                    continue;
                }
                // SAFETY: Stellen im Bild; Ziele wie in `drehen_verdoppelt`.
                unsafe {
                    let p = |y: usize, x: usize| u32::from(*bild.get_unchecked(y * w + x));
                    let (m, o, u, li, re) = (p(y, x), p(oben, x), p(unten, x), p(y, x.saturating_sub(1)), p(y, (x + 1).min(w - 1)));
                    let (lo, lu, ro, ru) = (ecke(m, li, o), ecke(m, li, u), ecke(m, re, o), ecke(m, re, u));
                    if (lo ^ m) | (lu ^ m) | (ro ^ m) | (ru ^ m) == 0 {
                        continue;
                    }
                    let (za, zb) = if flip { (2 * x, 2 * x + 1) } else { (2 * w - 1 - 2 * x, 2 * w - 2 - 2 * x) };
                    let s = if flip { (panel_w - 2 - 2 * y) / 2 } else { y };
                    let (va, vb) = if flip { (lu | lo << 16, ru | ro << 16) } else { (lo | lu << 16, ro | ru << 16) };
                    fb.add(za * panel_w).cast::<u32>().add(s).write(va);
                    fb.add(zb * panel_w).cast::<u32>().add(s).write(vb);
                }
            }
        }
    }
}

/// Quellzeilen `y0..y0+rows` (je `l.w` Pixel, quer) nach dem Layout `l`
/// (beliebiger Faktor in Sechzehnteln, Nearest Neighbor; 1,25 mit `glatt`
/// geglättet, [`drehen_fuenfviertel`]) gedreht in den
/// Bildspeicher `fb` schreiben – Lage und Drehung wie der PPA
/// ([`Layout::block_offset`]): 90° gegen den Uhrzeigersinn: Blockpixel
/// (X, Y) → Panel (ox + Y, oy + B − 1 − X), B = skalierte Breite; gedreht
/// (270°): (ox + H − 1 − Y, oy + X), H = skalierte Blockhöhe. Die Ränder
/// bleiben unberührt, ebenso alles ausserhalb der Quellspalten `spalten`
/// (von, bis; bei 1,25 mit `glatt` Vielfache von 4). Für den Guition (×1,25): dort blieb der PPA beim
/// Laden von Seiten im Browser stehen (Auftrag kam nie zurück).
///
/// # Safety
/// `fb` zeigt auf `l.panel_w` × `l.panel_h` Pixel; `src` hat mindestens
/// `l.w`·`rows` Pixel; `y0 + rows` ≤ `l.h`.
#[inline(never)]
pub unsafe fn drehen_skaliert(src: &[u16], rows: usize, spalten: (usize, usize), fb: *mut u16, y0: usize, l: &Layout, glatt: bool) {
    let w = l.w;
    assert!(spalten.1 <= w && src.len() >= w * rows && y0 + rows <= l.h, "Streifen ausserhalb");
    // Ausgabe des Blocks quer: B × H, ganzzahlig (Layout::new prüft Streifen)
    let (bb, bh) = (l.scaled(w), l.scaled(y0 + rows) - l.scaled(y0));
    let (ox, oy) = l.block_offset(y0, y0 + rows);
    assert!(ox + bh <= l.panel_w && oy + bb <= l.panel_h, "Block ausserhalb des Panels");
    if glatt && l.scale16 == 20 && y0.is_multiple_of(4) && rows.is_multiple_of(4) && w.is_multiple_of(4) {
        // SAFETY: Grössen eben geprüft.
        unsafe { drehen_fuenfviertel(src, rows, (spalten.0 / 4, spalten.1.div_ceil(4)), fb.add(oy * l.panel_w + ox), l.panel_w, w, l.flip) };
        return;
    }
    // Quellzeile je Ausgabezeile des Blocks (wie die Zeilen des ganzen
    // Bildes, damit Streifengrenzen nahtlos bleiben)
    let a = l.scaled(y0);
    for xs in 0..bb {
        let x = xs * 16 / l.scale16;
        if x < spalten.0 || x >= spalten.1 {
            continue;
        }
        let zeile = if l.flip { oy + xs } else { oy + bb - 1 - xs };
        // SAFETY: zeile < panel_h, Spalten ox..ox+bh < panel_w (geprüft).
        let z = unsafe { fb.add(zeile * l.panel_w + ox) };
        for ys in 0..bh {
            let r = ((a + ys) * 16 / l.scale16).clamp(y0, y0 + rows - 1) - y0;
            let spalte = if l.flip { bh - 1 - ys } else { ys };
            // SAFETY: r < rows, x < w; Zielspalte innerhalb des Blocks.
            unsafe { z.add(spalte).write(*src.get_unchecked(r * w + x)) };
        }
    }
}

/// Je Farbkanal das Mittel zweier (u32: von zwei Paaren) RGB565-Punkte, ab-
/// bzw. aufgerundet.
#[inline(always)]
fn mittel_ab(a: u32, b: u32) -> u32 {
    (a & b) + (((a ^ b) & 0xF7DE_F7DE) >> 1)
}
#[inline(always)]
fn mittel_auf(a: u32, b: u32) -> u32 {
    (a | b) - (((a ^ b) & 0xF7DE_F7DE) >> 1)
}

/// Vier Punkte auf fünf strecken: Der erste und der letzte bleiben, dazwischen
/// wird gemischt (Lagen 0; 0,75; 1,5; 2,25; 3). Jeder Quellpunkt nimmt so
/// gleich viel Platz ein. Vorher stand jeder vierte doppelt da – Buchstaben
/// mit geglätteten Kanten wirkten ungleich dick. Benachbarte Vierergruppen
/// brauchen einander nicht, Streifen passen nahtlos zusammen.
#[inline(always)]
fn fuenf_aus_vier(q: [u32; 4]) -> [u32; 5] {
    let [a, b, c, d] = q;
    [a, mittel_auf(mittel_ab(a, b), b), mittel_ab(b, c), mittel_auf(mittel_ab(c, d), c), d]
}

/// Faktor 1,25 (Guition), geglättet und gedreht: Block aus `w` × `rows`
/// Quellpunkten (beide durch 4 teilbar) nach `ziel` = Panelpunkt der oberen
/// linken Ecke des Blocks; `zeile` = Breite des Panels; nur die Vierergruppen
/// `gruppen` (von, bis) der Quellspalten.
///
/// # Safety
/// `ziel` hat Platz für den Block (rows · 5/4 breit, w · 5/4 hoch).
#[inline(never)]
unsafe fn drehen_fuenfviertel(src: &[u16], rows: usize, gruppen: (usize, usize), ziel: *mut u16, zeile: usize, w: usize, flip: bool) {
    let (bb, bh) = (w / 4 * 5, rows / 4 * 5);
    for gx in gruppen.0..gruppen.1.min(w / 4) {
        for gy in 0..rows / 4 {
            // erst quer: je Quellzeile fünf Punkte; zwei Panelzeilen teilen
            // sich ein u32
            let mut paare = [[0u32; 4]; 3];
            for r in 0..4 {
                let i = (gy * 4 + r) * w + gx * 4;
                // SAFETY: gx * 4 + 3 < w, Zeile < rows (Länge vom Aufrufer geprüft).
                let q = unsafe { [0, 1, 2, 3].map(|k| u32::from(*src.get_unchecked(i + k))) };
                let h = fuenf_aus_vier(q);
                paare[0][r] = h[0] | h[1] << 16;
                paare[1][r] = h[2] | h[3] << 16;
                paare[2][r] = h[4];
            }
            // dann längs
            let y = gy * 5;
            for (k, p) in paare.iter().enumerate() {
                let v = fuenf_aus_vier(*p);
                let xs = gx * 5 + 2 * k;
                let (za, zb) = if flip { (xs, xs + 1) } else { (bb - 1 - xs, (bb - 1 - xs).wrapping_sub(1)) };
                for (d, v) in v.iter().enumerate() {
                    let s = if flip { bh - 1 - y - d } else { y + d };
                    // SAFETY: Zeilen < bb, Spalten < bh; die zweite Zeile nur
                    // bei vollen Paaren.
                    unsafe {
                        ziel.add(za * zeile + s).write(*v as u16);
                        if k < 2 {
                            ziel.add(zb * zeile + s).write((*v >> 16) as u16);
                        }
                    }
                }
            }
        }
    }
}

/// Nearest-Neighbor-Vergrösserung um den ganzzahligen Faktor `s`: `rows`
/// Zeilen zu je `w` Pixeln aus `src` → `dst` mit (w·s)×(rows·s) Pixeln.
#[inline(never)]
pub fn upscale_nearest(src: &[u16], w: usize, rows: usize, s: usize, dst: &mut [u16]) {
    let ow = w * s;
    assert!(src.len() >= w * rows && dst.len() >= ow * rows * s, "Puffer zu klein");
    for r in 0..rows {
        let srow = &src[r * w..(r + 1) * w];
        let o = r * s * ow;
        let drow = &mut dst[o..o + ow];
        match s {
            1 => drow.copy_from_slice(srow),
            2 => {
                // Beide Zielzeilen direkt, je Pixel ein 32-Bit-Wort (statt
                // erst eine Zeile zu schreiben und sie dann zu kopieren).
                let (r0, r1) = dst[o..o + 2 * ow].split_at_mut(ow);
                double_row(srow, r0, r1);
                continue;
            }
            4 => {
                for (d, &p) in drow.as_chunks_mut::<4>().0.iter_mut().zip(srow) {
                    *d = [p; 4];
                }
            }
            _ => {
                for (d, &p) in drow.chunks_exact_mut(s).zip(srow) {
                    d.fill(p);
                }
            }
        }
        for k in 1..s {
            dst.copy_within(o..o + ow, o + k * ow);
        }
    }
}

/// Verdoppelt `src` in die Zeilen `r0` und `r1` (je doppelt so breit).
#[inline]
fn double_row(src: &[u16], r0: &mut [u16], r1: &mut [u16]) {
    let n = src.len();
    assert!(r0.len() >= 2 * n && r1.len() >= 2 * n);
    // SAFETY: `align_to_mut` liefert nur korrekt ausgerichtete u32; ohne
    // Ausrichtung fällt es auf die einfache Schleife zurück.
    let (h0, w0, _) = unsafe { r0[..2 * n].align_to_mut::<u32>() };
    let (h1, w1, _) = unsafe { r1[..2 * n].align_to_mut::<u32>() };
    if h0.is_empty() && h1.is_empty() && w0.len() == n && w1.len() == n {
        let (sp, p0, p1) = (src.as_ptr(), w0.as_mut_ptr(), w1.as_mut_ptr());
        let mut i = 0;
        // SAFETY: i + 3 < n bzw. i < n; alle drei Puffer haben n Elemente.
        unsafe {
            while i + 4 <= n {
                let a = *sp.add(i) as u32;
                let b = *sp.add(i + 1) as u32;
                let c = *sp.add(i + 2) as u32;
                let d = *sp.add(i + 3) as u32;
                let (a, b, c, d) = (a | a << 16, b | b << 16, c | c << 16, d | d << 16);
                *p0.add(i) = a;
                *p0.add(i + 1) = b;
                *p0.add(i + 2) = c;
                *p0.add(i + 3) = d;
                *p1.add(i) = a;
                *p1.add(i + 1) = b;
                *p1.add(i + 2) = c;
                *p1.add(i + 3) = d;
                i += 4;
            }
            while i < n {
                let a = *sp.add(i) as u32;
                let a = a | a << 16;
                *p0.add(i) = a;
                *p1.add(i) = a;
                i += 1;
            }
        }
        return;
    }
    for ((d0, d1), &p) in r0.as_chunks_mut::<2>().0.iter_mut().zip(r1.as_chunks_mut::<2>().0.iter_mut()).zip(src) {
        *d0 = [p, p];
        *d1 = [p, p];
    }
}

/// Rechenmodell des PPA (nur für Tests und die PC-Vorschau): Block `bw`×`bh`
/// aus `src` um `s16`/16 skalieren (Nearest-Neighbor), um 90° (bzw. 270° bei
/// `rot270`) gegen den Uhrzeigersinn drehen und bei (`ox`, `oy`) in das Bild
/// `dst` (Breite `dw`) schreiben.
#[allow(clippy::too_many_arguments)]
pub fn ppa_model(
    src: &[u16],
    bw: usize,
    bh: usize,
    s16: usize,
    rot270: bool,
    dst: &mut [u16],
    dw: usize,
    ox: usize,
    oy: usize,
) {
    let (sw, sh) = (bw * s16 / 16, bh * s16 / 16);
    for y in 0..sh {
        for x in 0..sw {
            let p = src[(y * 16 / s16) * bw + x * 16 / s16];
            let (px, py) = if rot270 { (sh - 1 - y, x) } else { (y, sw - 1 - x) };
            dst[(oy + py) * dw + ox + px] = p;
        }
    }
}

/// Gleichmässiger Spieltakt bei VSync.
///
/// Statt der gemessenen CPU-Zeit (die je nach Renderdauer um einige ms
/// schwankt) rückt die Spielzeit pro angezeigtem Bild um genau die Zahl der
/// Bildwechsel des Panels seit dem vorigen Bild × Bilddauer vor. Bei stabiler
/// Bildrate ist das jedes Mal exakt eine Bilddauer – die Bewegung wirkt
/// gleichmässig. Fällt ein Bild aus (Rendern länger als eine Bilddauer), rückt
/// das nächste um zwei Bilddauern vor, die Spielgeschwindigkeit bleibt also
/// richtig. Die Bilddauer wird laufend aus Zähler und Uhr nachgemessen.
#[derive(Clone, Debug)]
pub struct FramePacer {
    period: f32,
    last_shown: Option<u32>,
    /// Beginn der Messung: (Zähler, µs).
    start: Option<(u32, i64)>,
}

impl FramePacer {
    /// `nominal_hz`: rechnerische Bildwiederholrate des Panels.
    pub fn new(nominal_hz: f32) -> Self {
        Self { period: 1.0 / nominal_hz, last_shown: None, start: None }
    }

    /// Gemessene (bzw. anfangs rechnerische) Bilddauer in Sekunden.
    pub fn period(&self) -> f32 {
        self.period
    }

    /// Nach dem Anzeigen eines Bildes: `shown_at` = Bildwechsel-Zähler, ab dem
    /// es sichtbar ist; `now_us` = Uhrzeit. Liefert die Spielzeit für das
    /// nächste Bild.
    pub fn frame(&mut self, shown_at: u32, now_us: i64) -> f32 {
        match self.start {
            None => self.start = Some((shown_at, now_us)),
            Some((c0, t0)) => {
                let n = shown_at.wrapping_sub(c0);
                // Erst nach ~2 s messen: dann ist der Fehler (< 1 Bild) klein.
                if n >= 100 {
                    self.period = ((now_us - t0) as f32 * 1e-6 / n as f32).clamp(1.0 / 240.0, 1.0 / 20.0);
                }
            }
        }
        let frames = match self.last_shown {
            Some(prev) => shown_at.wrapping_sub(prev).clamp(1, 6),
            None => 1,
        };
        self.last_shown = Some(shown_at);
        frames as f32 * self.period
    }
}

/// Bildzeiten über einen Messzeitraum (für Vorher/Nachher-Messungen am
/// Board): Arbeitszeit je Bild als Mittel, 99. Perzentil und Maximum, dazu
/// verpasste Bildwechsel. Feste Eimer zu 0,25 ms (bis 128 ms), keine Zuteilung.
#[derive(Clone, Debug)]
pub struct Bildbilanz {
    eimer: [u32; Self::EIMER],
    bilder: u32,
    summe_us: u64,
    max_us: u32,
    verpasst: u32,
}

impl Default for Bildbilanz {
    fn default() -> Self {
        Self { eimer: [0; Self::EIMER], bilder: 0, summe_us: 0, max_us: 0, verpasst: 0 }
    }
}

impl Bildbilanz {
    const EIMER: usize = 512;
    const EIMER_US: u32 = 250;

    /// Ein Bild: Arbeitszeit in µs und dabei verpasste Bildwechsel.
    pub fn bild(&mut self, arbeit_us: u32, verpasst: u32) {
        let i = ((arbeit_us / Self::EIMER_US) as usize).min(Self::EIMER - 1);
        self.eimer[i] += 1;
        self.bilder += 1;
        self.summe_us += arbeit_us as u64;
        self.max_us = self.max_us.max(arbeit_us);
        self.verpasst += verpasst;
    }

    pub fn bilder(&self) -> u32 {
        self.bilder
    }

    pub fn verpasst(&self) -> u32 {
        self.verpasst
    }

    pub fn mittel_ms(&self) -> f32 {
        if self.bilder == 0 { 0.0 } else { self.summe_us as f32 / self.bilder as f32 / 1000.0 }
    }

    pub fn max_ms(&self) -> f32 {
        self.max_us as f32 / 1000.0
    }

    /// Perzentil `p` (0..=1) in ms: Obergrenze des Eimers, in dem es liegt.
    pub fn perzentil_ms(&self, p: f32) -> f32 {
        if self.bilder == 0 {
            return 0.0;
        }
        // Aufrunden ohne `std` (no_std).
        let z = self.bilder as f32 * p;
        let ziel = ((z as u32) + (z > (z as u32) as f32) as u32).max(1);
        let mut n = 0;
        for (i, &c) in self.eimer.iter().enumerate() {
            n += c;
            if n >= ziel {
                return ((i as u32 + 1) * Self::EIMER_US).min(self.max_us.max(1)) as f32 / 1000.0;
            }
        }
        self.max_ms()
    }
}

/// Ownership model for scanout buffers. The caller serializes access and
/// advances it after observing the driver's frame-complete counter.
pub struct ScanoutFrames<const N: usize> {
    owner: u32,
    scanning: usize,
    rendering: Option<usize>,
    queued: Option<(usize, u32)>,
    pins: [Option<u64>; N],
    next_pin: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramePin {
    owner: u32,
    index: usize,
    generation: u64,
}

impl FramePin {
    pub fn index(self) -> usize {
        self.index
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOwnershipError {
    Busy,
    InvalidBuffer,
    InvalidPin,
    PinGenerationExhausted,
}

pub type TripleFrames = ScanoutFrames<3>;

impl<const N: usize> Default for ScanoutFrames<N> {
    fn default() -> Self {
        assert!(N >= 2);
        static NEXT_OWNER: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);
        let owner = loop {
            let current = NEXT_OWNER.load(core::sync::atomic::Ordering::Relaxed);
            let next = current.checked_add(1).expect("frame ownership identifiers exhausted");
            if NEXT_OWNER.compare_exchange_weak(current, next, core::sync::atomic::Ordering::Relaxed, core::sync::atomic::Ordering::Relaxed).is_ok() {
                break current;
            }
        };
        Self { owner, scanning: 0, rendering: None, queued: None, pins: [None; N], next_pin: 1 }
    }
}

impl<const N: usize> ScanoutFrames<N> {
    /// Adopt a legacy front only after the driver has confirmed its scanout.
    pub fn from_confirmed(index: usize) -> Result<Self, FrameOwnershipError> {
        if N < 2 || index >= N {
            return Err(FrameOwnershipError::InvalidBuffer);
        }
        Ok(Self { scanning: index, ..Self::default() })
    }

    pub fn confirmed_index(&self) -> usize {
        self.scanning
    }

    pub fn idle(&self) -> bool {
        self.rendering.is_none() && self.queued.is_none() && self.pins.iter().all(Option::is_none)
    }

    /// Begin rendering into a free buffer; returns (target, stable source).
    pub fn acquire(&mut self) -> Result<(usize, usize), FrameOwnershipError> {
        if self.rendering.is_some() {
            return Err(FrameOwnershipError::Busy);
        }
        let queued = self.queued.map(|(index, _)| index);
        let target = (1..N).map(|offset| (self.scanning + offset) % N)
            .find(|&i| Some(i) != queued && self.pins[i].is_none()).ok_or(FrameOwnershipError::Busy)?;
        self.rendering = Some(target);
        Ok((target, queued.unwrap_or(self.scanning)))
    }

    /// Reserve a copy destination only when it can be submitted immediately.
    pub fn acquire_for_submission(&mut self) -> Result<(usize, usize), FrameOwnershipError> {
        if self.queued.is_some() {
            return Err(FrameOwnershipError::Busy);
        }
        self.acquire()
    }

    /// Check before touching the driver, without changing buffer ownership.
    pub fn ready_to_submit(&self, index: usize) -> Result<(), FrameOwnershipError> {
        if self.rendering != Some(index) {
            return Err(FrameOwnershipError::InvalidBuffer);
        }
        if self.queued.is_some() {
            return Err(FrameOwnershipError::Busy);
        }
        Ok(())
    }

    /// An atomic switch-and-seed transaction also excludes existing readers.
    pub fn ready_to_handoff(&self, index: usize) -> Result<(), FrameOwnershipError> {
        self.ready_to_submit(index)?;
        if self.pins.iter().any(Option::is_some) {
            return Err(FrameOwnershipError::Busy);
        }
        Ok(())
    }

    /// Record a successful driver submission with a counter sampled after it.
    pub fn submitted(&mut self, index: usize, counter: u32) -> Result<(), FrameOwnershipError> {
        self.ready_to_submit(index)?;
        self.rendering = None;
        self.queued = Some((index, counter));
        Ok(())
    }

    pub fn cancel(&mut self, index: usize) -> Result<(), FrameOwnershipError> {
        if self.rendering != Some(index) {
            return Err(FrameOwnershipError::InvalidBuffer);
        }
        self.rendering = None;
        Ok(())
    }

    /// Two callbacks after submission are required: the first may already
    /// have selected the old buffer before its counter was incremented.
    pub fn frame_complete(&mut self, counter: u32) -> bool {
        if let Some((index, submitted)) = self.queued
            && (counter.wrapping_sub(submitted) as i32) >= 2
        {
            self.scanning = index;
            self.queued = None;
            return true;
        }
        false
    }

    /// Pin the last frame whose scanout was confirmed by the caller.
    pub fn pin_confirmed(&mut self) -> Result<FramePin, FrameOwnershipError> {
        if self.pins[self.scanning].is_some() {
            return Err(FrameOwnershipError::Busy);
        }
        let generation = self.next_pin;
        self.next_pin = generation.checked_add(1).ok_or(FrameOwnershipError::PinGenerationExhausted)?;
        self.pins[self.scanning] = Some(generation);
        Ok(FramePin { owner: self.owner, index: self.scanning, generation })
    }

    pub fn unpin(&mut self, pin: FramePin) -> Result<(), FrameOwnershipError> {
        if pin.owner != self.owner || self.pins.get(pin.index).copied().flatten() != Some(pin.generation) {
            return Err(FrameOwnershipError::InvalidPin);
        }
        self.pins[pin.index] = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// S3: CPU-Ausgabe gleich dem Weg über den PPA (×2 vergrössern, 90°
    /// gegen den Uhrzeigersinn bzw. 270° drehen, an `block_offset`).
    #[test]
    fn drehen_verdoppelt_wie_ppa() {
        let (w, h) = (16usize, 10usize);
        let (pw, ph) = (2 * h, 2 * w);
        let bild: Vec<u16> = (0..w * h).map(|i| (i as u16).wrapping_mul(7919) | 1).collect();
        for flip in [false, true] {
            let l = Layout::new(w, h, pw, ph, flip);
            // Bezug: Block vergrössern und wie der PPA drehen
            let mut erwartet = vec![0u16; pw * ph];
            for (y0, y1) in [(0usize, 4usize), (4, 8), (8, 10)] {
                let rows = y1 - y0;
                let mut blk = vec![0u16; 2 * w * 2 * rows];
                upscale_nearest(&bild[y0 * w..], w, rows, 2, &mut blk);
                let (bw, bh) = (2 * w, 2 * rows);
                let (ox, _) = l.block_offset(y0, y1);
                for yb in 0..bh {
                    for xb in 0..bw {
                        let (px, py) = if flip { (ox + (bh - 1 - yb), xb) } else { (ox + yb, bw - 1 - xb) };
                        erwartet[py * pw + px] = blk[yb * bw + xb];
                    }
                }
            }
            let mut fb = vec![0u32; pw * ph / 2];
            for (y0, y1) in [(0usize, 4usize), (4, 8), (8, 10)] {
                // SAFETY: fb hat pw × ph Pixel, u32-ausgerichtet; 2·y1 ≤ pw.
                unsafe { drehen_verdoppelt(&bild[y0 * w..y1 * w], w, y1 - y0, (0, w), fb.as_mut_ptr().cast(), y0, pw, flip) };
            }
            let ist: Vec<u16> = fb.iter().flat_map(|v| [*v as u16, (*v >> 16) as u16]).collect();
            assert_eq!(ist, erwartet, "flip {flip}");
        }
    }

    use super::*;
    use alloc::{vec, vec::Vec};

    #[test]
    fn triple_frames_wait_for_completion_and_preserve_pinned_snapshots() {
        let mut frames = TripleFrames::default();
        let snapshot = frames.pin_confirmed().unwrap();
        assert_eq!(snapshot.index(), 0);
        let (target, source) = frames.acquire().unwrap();
        assert_eq!((target, source), (1, 0));
        assert_eq!(frames.acquire(), Err(FrameOwnershipError::Busy));
        frames.submitted(target, 7).unwrap();
        let (next, source) = frames.acquire().unwrap();
        assert_eq!((next, source), (2, 1));
        assert_eq!(frames.submitted(next, 7), Err(FrameOwnershipError::Busy));
        assert!(!frames.frame_complete(6));
        assert!(!frames.frame_complete(7));
        assert!(!frames.frame_complete(8));
        assert_eq!(frames.acquire(), Err(FrameOwnershipError::Busy));
        assert!(frames.frame_complete(9));
        frames.submitted(next, u32::MAX).unwrap();
        assert!(!frames.frame_complete(u32::MAX - 1));
        assert!(!frames.frame_complete(0));
        assert!(frames.frame_complete(1));
        assert_eq!(frames.acquire().unwrap(), (1, 2));
        assert_eq!(frames.cancel(0), Err(FrameOwnershipError::InvalidBuffer));
        frames.cancel(1).unwrap();
        frames.unpin(snapshot).unwrap();
        assert_eq!(frames.unpin(snapshot), Err(FrameOwnershipError::InvalidPin));
        assert_eq!(frames.acquire().unwrap(), (0, 2));
    }

    #[test]
    fn triple_frames_reject_invalid_submissions_and_pins() {
        let mut frames = TripleFrames::default();
        assert_eq!(frames.submitted(1, 1), Err(FrameOwnershipError::InvalidBuffer));
        let pin = frames.pin_confirmed().unwrap();
        let mut other = TripleFrames::default();
        let other_pin = other.pin_confirmed().unwrap();
        assert_eq!(other.unpin(pin), Err(FrameOwnershipError::InvalidPin));
        other.unpin(other_pin).unwrap();
        assert_eq!(frames.pin_confirmed(), Err(FrameOwnershipError::Busy));
        frames.unpin(pin).unwrap();
        let later = frames.pin_confirmed().unwrap();
        assert_eq!(frames.unpin(pin), Err(FrameOwnershipError::InvalidPin));
        frames.unpin(later).unwrap();
        frames.next_pin = u64::MAX;
        assert_eq!(frames.pin_confirmed(), Err(FrameOwnershipError::PinGenerationExhausted));
    }

    #[test]
    fn triple_frames_never_reuse_two_pinned_frames() {
        let mut frames = TripleFrames::default();
        let first = frames.pin_confirmed().unwrap();
        let (target, _) = frames.acquire().unwrap();
        frames.submitted(target, 10).unwrap();
        let (next, source) = frames.acquire().unwrap();
        assert_eq!((next, source), (2, 1));
        assert!(frames.frame_complete(12));
        let second = frames.pin_confirmed().unwrap();
        frames.submitted(next, 12).unwrap();
        assert!(frames.frame_complete(14));
        assert_eq!(frames.acquire(), Err(FrameOwnershipError::Busy));
        frames.unpin(first).unwrap();
        assert_eq!(frames.acquire().unwrap(), (0, 2));
        frames.cancel(0).unwrap();
        frames.unpin(second).unwrap();
    }

    #[test]
    fn triple_frames_seed_incremental_changes_and_keep_snapshots_stable() {
        let mut frames = TripleFrames::default();
        let mut pixels = [[0u32; 8]; 3];
        let mut expected = [0u32; 8];
        let mut counter = 0u32;

        for step in 0..24 {
            let snapshot = frames.pin_confirmed().unwrap();
            let pinned = pixels[snapshot.index()];

            let (target, source) = frames.acquire().unwrap();
            assert_ne!(target, snapshot.index());
            pixels[target] = pixels[source];
            let index = step % expected.len();
            expected[index] += 1;
            pixels[target][index] += 1;
            frames.submitted(target, counter).unwrap();

            let (next, source) = frames.acquire().unwrap();
            assert_ne!(next, snapshot.index());
            assert_eq!(source, target);
            pixels[next] = pixels[source];
            pixels[next][(index + 1) % expected.len()] = u32::MAX;
            frames.cancel(next).unwrap();

            assert!(!frames.frame_complete(counter + 1));
            counter += 2;
            assert!(frames.frame_complete(counter));
            assert_eq!(pixels[snapshot.index()], pinned);
            assert_eq!(pixels[target], expected);
            frames.unpin(snapshot).unwrap();
        }
    }

    #[test]
    fn scanout_copy_waits_for_pending_submission_without_leaking_a_buffer() {
        let mut frames = TripleFrames::default();
        let snapshot = frames.pin_confirmed().unwrap();
        let (target, _) = frames.acquire_for_submission().unwrap();
        frames.submitted(target, 10).unwrap();
        assert_eq!(frames.acquire_for_submission(), Err(FrameOwnershipError::Busy));
        assert!(!frames.frame_complete(11));
        assert_eq!(frames.acquire_for_submission(), Err(FrameOwnershipError::Busy));
        assert!(frames.frame_complete(12));
        let (next, source) = frames.acquire_for_submission().unwrap();
        assert_eq!((next, source), (2, 1));
        frames.ready_to_submit(next).unwrap();
        frames.submitted(next, 12).unwrap();
        assert!(frames.frame_complete(14));
        let second = frames.pin_confirmed().unwrap();
        let (free, _) = frames.acquire_for_submission().unwrap();
        assert_eq!(free, 1);
        frames.cancel(free).unwrap();
        frames.unpin(snapshot).unwrap();
        frames.unpin(second).unwrap();
        let mut counter = 14;
        for expected in [0, 1, 2, 0] {
            let (target, _) = frames.acquire_for_submission().unwrap();
            assert_eq!(target, expected);
            frames.submitted(target, counter).unwrap();
            counter += 2;
            assert!(frames.frame_complete(counter));
        }
    }

    #[test]
    fn double_frames_wait_for_confirmed_scanout_and_snapshot_release() {
        let mut frames = ScanoutFrames::<2>::default();
        let snapshot = frames.pin_confirmed().unwrap();
        let (target, source) = frames.acquire().unwrap();
        assert_eq!((target, source), (1, 0));
        frames.submitted(target, u32::MAX).unwrap();
        assert_eq!(frames.acquire(), Err(FrameOwnershipError::Busy));
        assert!(!frames.frame_complete(0));
        assert_eq!(frames.acquire(), Err(FrameOwnershipError::Busy));
        assert!(frames.frame_complete(1));
        assert_eq!(frames.acquire(), Err(FrameOwnershipError::Busy));
        frames.unpin(snapshot).unwrap();
        assert_eq!(frames.acquire().unwrap(), (0, 1));
        frames.cancel(0).unwrap();
        assert_eq!(frames.acquire().unwrap(), (0, 1));
    }

    #[test]
    fn fullscreen_adopts_the_confirmed_legacy_front_without_seeding() {
        let mut frames = ScanoutFrames::<2>::from_confirmed(1).unwrap();
        assert!(frames.idle());
        assert_eq!(frames.confirmed_index(), 1);
        assert_eq!(frames.acquire_for_submission().unwrap(), (0, 1));
        assert!(!frames.idle());
        frames.submitted(0, u32::MAX).unwrap();
        assert!(!frames.frame_complete(0));
        assert_eq!(frames.confirmed_index(), 1);
        assert!(frames.frame_complete(1));
        assert_eq!(frames.confirmed_index(), 0);
        let pin = frames.pin_confirmed().unwrap();
        assert!(!frames.idle());
        assert_eq!(frames.acquire_for_submission().unwrap(), (1, 0));
        frames.cancel(1).unwrap();
        assert!(!frames.idle());
        frames.unpin(pin).unwrap();
        assert!(frames.idle());
    }

    #[test]
    fn fullscreen_rejects_an_invalid_initial_front() {
        assert!(matches!(ScanoutFrames::<2>::from_confirmed(2),
            Err(FrameOwnershipError::InvalidBuffer)));
        assert!(matches!(ScanoutFrames::<1>::from_confirmed(0),
            Err(FrameOwnershipError::InvalidBuffer)));
    }

    #[test]
    fn atomic_handoff_waits_for_all_readers_before_switching_and_seeding() {
        let mut frames = ScanoutFrames::<2>::default();
        let snapshot = frames.pin_confirmed().unwrap();
        let (target, _) = frames.acquire().unwrap();
        assert_eq!(frames.ready_to_handoff(target), Err(FrameOwnershipError::Busy));
        frames.unpin(snapshot).unwrap();
        frames.ready_to_handoff(target).unwrap();
        frames.submitted(target, u32::MAX).unwrap();
        assert_eq!(frames.acquire_for_submission(), Err(FrameOwnershipError::Busy));
        assert!(!frames.frame_complete(0));
        assert!(frames.frame_complete(1));
        assert_eq!(frames.acquire_for_submission().unwrap(), (0, 1));
        frames.ready_to_handoff(0).unwrap();
    }

    #[test]
    fn pacer_steps_in_whole_refreshes() {
        let mut p = FramePacer::new(55.0);
        let t = |n: u32| (n as f64 * 1e6 / 54.8) as i64; // echtes Panel: 54,8 Hz
        let mut shown = 10;
        let mut dts = vec![];
        for i in 0..400 {
            // Jedes 50. Bild dauert zwei Bildwechsel (Ruckler beim Rendern).
            shown += if i % 50 == 49 { 2 } else { 1 };
            dts.push(p.frame(shown, t(shown) + 300 * (i % 7) as i64));
        }
        assert!((p.period() - 1.0 / 54.8).abs() < 2e-5, "nachgemessen: {}", p.period());
        let one = p.period();
        assert!((dts[398] - one).abs() < 2e-5);
        assert!((dts[349] - 2.0 * one).abs() < 4e-5, "ausgefallenes Bild zählt doppelt");
    }

    #[test]
    fn strips_cover_the_frame_and_blocks_tile_the_panel() {
        for (w, h) in [(640, 360), (320, 180)] {
            for flip in [false, true] {
                let l = Layout::new(w, h, 720, 1280, flip);
                assert_eq!(l.scale16, 16 * 1280 / w);
                assert_eq!((l.margin_long(), l.margin_short()), (0, 0));
                let mut next = 0;
                let mut cols = vec![false; 720];
                for k in 0..l.strips() {
                    let (y0, y1) = l.strip(k);
                    assert_eq!(y0, next);
                    assert!(y1 > y0 && (y1 - y0) * w <= STRIP_PX);
                    next = y1;
                    let (ox, oy) = l.block_offset(y0, y1);
                    assert_eq!(oy, 0);
                    for c in &mut cols[ox..ox + l.scaled(y1 - y0)] {
                        assert!(!*c, "Spalte doppelt");
                        *c = true;
                    }
                }
                assert_eq!(next, h);
                assert!(cols.iter().all(|&c| c), "Panel lückenlos");
                assert!(w * l.cpu_scale() * l.chunk_rows() * l.cpu_scale() <= CHUNK_PX);
                assert_eq!(l.cpu_scale() * l.ppa_scale16().0, l.scale16);
            }
        }
    }

    /// Guition JC4880P443C: 640×360 ×1.25 = 800×450 on 480×800, with 15-line
    /// bars; the blocks cover the 450 columns without gaps.
    #[test]
    fn fractional_scale_is_centred_without_gaps() {
        for (w, h) in [(640, 360), (320, 180)] {
            for flip in [false, true] {
                let l = Layout::new(w, h, 480, 800, flip);
                assert_eq!((l.margin_long(), l.margin_short()), (0, 15));
                let mut cols = vec![0u8; 480];
                for k in 0..l.strips() {
                    let (s0, s1) = l.strip(k);
                    let mut r0 = s0;
                    while r0 < s1 {
                        let r1 = (r0 + l.chunk_rows()).min(s1);
                        let (ox, oy) = l.block_offset(r0, r1);
                        assert_eq!(oy, 0);
                        // how the PPA computes the block height
                        let out = (r1 - r0) * l.cpu_scale() * l.ppa_scale16().1 / 16;
                        cols[ox..ox + out].iter_mut().for_each(|c| *c += 1);
                        r0 = r1;
                    }
                }
                assert!(cols.iter().enumerate().all(|(x, &n)| n == u8::from((15..465).contains(&x))));
            }
        }
    }

    #[test]
    fn lcd_x_frame_is_centered_in_both_orientations() {
        for (w, h) in [(640, 360), (320, 180)] {
            for flip in [false, true] {
                let l = Layout::new(w, h, 800, 1280, flip);
                assert_eq!((l.margin_long(), l.margin_short()), (0, 40));
                let mut cols = vec![0u8; 800];
                for k in 0..l.strips() {
                    let (y0, y1) = l.strip(k);
                    let (x, y) = l.block_offset(y0, y1);
                    assert_eq!(y, 0);
                    cols[x..x + l.scaled(y1 - y0)].iter_mut().for_each(|n| *n += 1);
                }
                assert!(cols.iter().enumerate().all(|(x, &n)| n == u8::from((40..760).contains(&x))));
            }
        }
    }

    #[test]
    fn lcd_x_native_frame_covers_the_panel_without_scaling() {
        for flip in [false, true] {
            let l = Layout::new(1280, 800, 800, 1280, flip);
            assert_eq!((l.scale16, l.cpu_scale(), l.ppa_scale16()), (16, 2, (8, 8)));
            assert_eq!((l.margin_long(), l.margin_short()), (0, 0));
            let mut covered = vec![false; 800];
            for k in 0..l.strips() {
                let (y0, y1) = l.strip(k);
                let (x, y) = l.block_offset(y0, y1);
                assert_eq!(y, 0);
                for pixel in &mut covered[x..x + y1 - y0] {
                    assert!(!*pixel);
                    *pixel = true;
                }
            }
            assert!(covered.iter().all(|v| *v));
        }
    }

    #[test]
    fn lcd_x_native_rotation_preserves_every_pixel() {
        let (w, h) = (1280, 800);
        let src: Vec<u16> = (0..w * h).map(|i| (i ^ (i >> 16)) as u16).collect();
        for flip in [false, true] {
            let l = Layout::new(w, h, h, w, flip);
            let mut out = vec![0u16; w * h];
            for k in 0..l.strips() {
                let (y0, y1) = l.strip(k);
                // SAFETY: out covers the entire panel and src covers the strip.
                unsafe { super::drehen_skaliert(&src[y0 * w..y1 * w], y1 - y0, (0, w), out.as_mut_ptr(), y0, &l, false) };
            }
            for y in 0..h {
                for x in 0..w {
                    let (px, py) = if flip { (h - 1 - y, x) } else { (y, w - 1 - x) };
                    assert_eq!(out[py * h + px], src[y * w + x], "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }
    /// Der schnelle ×2-Weg (32-Bit-Wörter, beide Zeilen) stimmt mit der
    /// einfachen Verdopplung überein – ausgerichtet und versetzt.
    #[test]
    fn fast_double_matches_reference() {
        for w in [1usize, 3, 4, 7, 640] {
            let rows = 3;
            let src: Vec<u16> = (0..w * rows).map(|i| (i * 7919 + 13) as u16).collect();
            for off in [0usize, 1] {
                let mut d = vec![0u16; off + w * rows * 4];
                upscale_nearest(&src, w, rows, 2, &mut d[off..]);
                for y in 0..rows * 2 {
                    for x in 0..w * 2 {
                        assert_eq!(d[off + y * w * 2 + x], src[(y / 2) * w + x / 2], "w={w} off={off} ({x},{y})");
                    }
                }
            }
        }
    }

    #[test]
    fn nearest_upscale_and_model() {
        let src = [1u16, 2, 3, 4, 5, 6]; // 3×2
        let mut d = [0u16; 6 * 4];
        upscale_nearest(&src, 3, 2, 2, &mut d);
        assert_eq!(&d[..6], &[1, 1, 2, 2, 3, 3]);
        assert_eq!(&d[6..12], &[1, 1, 2, 2, 3, 3]);
        assert_eq!(&d[18..], &[4, 4, 5, 5, 6, 6]);
        // 90° gegen den Uhrzeigersinn: oberste Zeile → linke Spalte, von unten.
        let mut out = [0u16; 2 * 3];
        ppa_model(&src, 3, 2, 16, false, &mut out, 2, 0, 0);
        assert_eq!(out, [3, 6, 2, 5, 1, 4]);
        ppa_model(&src, 3, 2, 16, true, &mut out, 2, 0, 0);
        assert_eq!(out, [4, 1, 5, 2, 6, 3]);
    }

    #[test]
    fn bildbilanz_perzentile() {
        let mut b = Bildbilanz::default();
        for k in 0..99 {
            b.bild(10_000 + k, 0);
        }
        b.bild(40_000, 2);
        assert_eq!(b.bilder(), 100);
        assert_eq!(b.verpasst(), 2);
        assert!((b.mittel_ms() - 10.35).abs() < 0.01, "{}", b.mittel_ms());
        assert!((b.perzentil_ms(0.99) - 10.25).abs() < 1e-3, "{}", b.perzentil_ms(0.99));
        assert!((b.perzentil_ms(1.0) - 40.0).abs() < 1e-3);
        assert!((b.max_ms() - 40.0).abs() < 1e-3);
    }
}
