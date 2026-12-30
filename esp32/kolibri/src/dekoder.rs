//! Bilddekoder für libimg (ohne externe Abhängigkeiten): BMP, PNG (inkl.
//! Interlace, alle Farbtypen/Tiefen, tRNS), GIF (inkl. Animation,
//! Transparenz, Interlace), JPEG Baseline und progressiv (Huffman, 1/3
//! Komponenten, Unterabtastung, Restart-Marker), WebP ([`crate::webp`]).
//! Ausgabe: Bilder in 0xAARRGGBB. Grosse JPEG/PNG liest [`verkleinert`]
//! stückweise und verkleinert schon beim Dekodieren, ebenso WebP.

use crate::webp;

/// Ein dekodiertes Einzelbild.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub w: u32,
    pub h: u32,
    /// 0xAARRGGBB, zeilenweise von oben.
    pub px: Vec<u32>,
    /// Anzeigedauer in 1/100 s (GIF-Animation).
    pub delay: u32,
}

/// Format eines Bildes (libimg-Kennungen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bmp = 1,
    Gif = 4,
    Png = 5,
    Jpeg = 6,
    /// kennt libimg nicht: erste freie Nummer
    Webp = 15,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fehler {
    /// Unbekanntes oder kaputtes Format.
    Format,
    /// Bekanntes Format, aber nicht unterstützte Variante (z. B. 12-Bit-JPEG).
    NichtUnterstuetzt,
    /// Auch verkleinert zu gross für Bildpunkt- bzw. Speichergrenze.
    ZuGross,
}

pub fn format(d: &[u8]) -> Option<Format> {
    if d.starts_with(b"BM") {
        Some(Format::Bmp)
    } else if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Format::Png)
    } else if d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a") {
        Some(Format::Gif)
    } else if d.starts_with(&[0xFF, 0xD8]) {
        Some(Format::Jpeg)
    } else if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"WEBP") {
        Some(Format::Webp)
    } else {
        None
    }
}

/// Hardware-JPEG der Plattform (Board: JPEG-Einheit des P4). `None` =
/// nicht dekodierbar (z. B. progressiv) → Software-Dekoder.
pub type JpegHw = fn(&[u8]) -> Option<Rgba>;

static JPEG_HW: std::sync::OnceLock<JpegHw> = std::sync::OnceLock::new();

/// Hardware-JPEG festlegen (einmal beim Systemstart).
pub fn jpeg_hw_setzen(f: JpegHw) {
    let _ = JPEG_HW.set(f);
}

/// Dasselbe gleich gerastert ([`jpeg_gerastert`]); false → Software.
pub type JpegHwRaster = fn(&[u8], usize, &mut [u16]) -> bool;

static JPEG_HW_RASTER: std::sync::OnceLock<JpegHwRaster> = std::sync::OnceLock::new();

/// Hardware-JPEG für [`jpeg_gerastert`] festlegen (einmal beim Systemstart).
pub fn jpeg_hw_raster_setzen(f: JpegHwRaster) {
    let _ = JPEG_HW_RASTER.set(f);
}

/// Dasselbe Zeile für Zeile (0xFFRRGGBB, ohne EXIF-Drehung): Das ganze Bild
/// liegt dann nie ein zweites Mal im Speicher. false: nichts abgegeben,
/// → Software.
pub type JpegHwZeilen = fn(&[u8], Abnehmer) -> bool;

static JPEG_HW_ZEILEN: std::sync::OnceLock<JpegHwZeilen> = std::sync::OnceLock::new();

/// Hardware-JPEG für [`jpeg_hw_zeilen`] festlegen (einmal beim Systemstart).
pub fn jpeg_hw_zeilen_setzen(f: JpegHwZeilen) {
    let _ = JPEG_HW_ZEILEN.set(f);
}

/// Hat das Gerät eine JPEG-Einheit für [`jpeg_hw_zeilen`]?
pub fn jpeg_hw_da() -> bool {
    JPEG_HW_ZEILEN.get().is_some()
}

/// Mit der JPEG-Einheit zeilenweise nach `aus`; None: Das Gerät hat keine.
pub fn jpeg_hw_zeilen(d: &[u8], aus: Abnehmer) -> Option<bool> {
    JPEG_HW_ZEILEN.get().map(|hw| kern::geschuetzt(|| hw(d, aus)))
}

/// Alle Einzelbilder (mehrere nur bei animiertem GIF).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn dekodieren(d: &[u8]) -> Result<(Format, Vec<Rgba>), Fehler> {
    let f = format(d).ok_or(Fehler::Format)?;
    let v = match f {
        Format::Bmp => vec![bmp(d)?],
        Format::Png => vec![png(d)?],
        Format::Gif => gif(d)?,
        // JPEG-Einheit: Treiber mit eigenen Sperren → geschützt (A6)
        Format::Jpeg => match JPEG_HW.get().and_then(|hw| kern::geschuetzt(|| hw(d))) {
            Some(b) => vec![b],
            None => vec![jpeg(d)?],
        },
        Format::Webp => vec![webp::dekodieren(d, u64::MAX, u64::MAX)?.0],
    };
    Ok((f, v))
}

/// Nur der Software-Dekoder (Vergleich mit der Hardware am Board).
pub fn jpeg_software(d: &[u8]) -> Result<Rgba, Fehler> {
    jpeg(d)
}

// =================================================================== Stückweise Eingabe

/// Bytequelle der Dekoder: ein Speicherbereich oder eine Datei, die
/// stückweise gelesen wird (`lesen(ab, puffer) -> gelesen`, 0 = Ende) –
/// so liegt ein grosses Foto nie ganz im Speicher.
pub struct Strom<'a> {
    quelle: Option<Box<dyn FnMut(u64, &mut [u8]) -> usize + 'a>>,
    puffer: Vec<u8>,
    speicher: &'a [u8],
    pos: usize,
    len: usize,
    /// Dateiposition hinter `puffer[..len]`
    datei: u64,
}

/// Lesepuffer bei Dateien.
/// 256 KB: jedes Lesen öffnet die Datei neu und sucht die Stelle (Funktion
/// 70), am Board je Aufruf 9–18 ms.
const STROM_PUFFER: usize = 256 * 1024;

impl<'a> Strom<'a> {
    pub fn speicher(d: &'a [u8]) -> Strom<'a> {
        Strom { quelle: None, puffer: Vec::new(), speicher: d, pos: 0, len: d.len(), datei: 0 }
    }

    pub fn datei(lesen: impl FnMut(u64, &mut [u8]) -> usize + 'a) -> Strom<'a> {
        Strom { quelle: Some(Box::new(lesen)), puffer: vec![0; STROM_PUFFER], speicher: &[], pos: 0, len: 0, datei: 0 }
    }

    /// Mindestens `n` (≤ Puffergrösse) Bytes ab `pos` bereitstellen.
    fn bereit(&mut self, n: usize) -> bool {
        if self.len - self.pos >= n {
            return true;
        }
        let Strom { quelle, puffer, pos, len, datei, .. } = self;
        let Some(q) = quelle.as_mut() else { return false };
        puffer.copy_within(*pos..*len, 0);
        *len -= *pos;
        *pos = 0;
        while *len < n {
            let m = q(*datei, &mut puffer[*len..]);
            if m == 0 {
                return false;
            }
            *len += m;
            *datei += m as u64;
        }
        true
    }

    /// Die gerade bereitstehenden Bytes (`[pos..len]` gültig).
    #[inline]
    fn daten(&self) -> &[u8] {
        if self.quelle.is_some() { &self.puffer } else { self.speicher }
    }

    /// Byte `i` ab der Leseposition, ohne weiterzugehen.
    #[inline]
    fn schauen(&mut self, i: usize) -> Option<u8> {
        if !self.bereit(i + 1) {
            return None;
        }
        Some(if self.quelle.is_some() { self.puffer[self.pos + i] } else { self.speicher[self.pos + i] })
    }

    /// Weitergehen (nur über schon angesehene Bytes).
    #[inline]
    fn vor(&mut self, n: usize) {
        self.pos += n;
    }

    fn byte(&mut self) -> Option<u8> {
        let b = self.schauen(0)?;
        self.pos += 1;
        Some(b)
    }

    /// Noch einmal ab dem ersten Byte lesen.
    fn von_vorn(&mut self) {
        self.pos = 0;
        if self.quelle.is_some() {
            (self.len, self.datei) = (0, 0);
        }
    }

    fn lesen_in(&mut self, ziel: &mut [u8]) -> Result<(), Fehler> {
        for z in ziel {
            *z = self.byte().ok_or(Fehler::Format)?;
        }
        Ok(())
    }

    fn be32(&mut self) -> Result<u32, Fehler> {
        let mut b = [0u8; 4];
        self.lesen_in(&mut b)?;
        Ok(u32::from_be_bytes(b))
    }

    /// `n` Bytes (Segmente, Kopfdaten – höchstens 16 MB).
    fn nehmen(&mut self, n: usize) -> Result<Vec<u8>, Fehler> {
        if n > 1 << 24 {
            return Err(Fehler::Format);
        }
        let mut v = vec![0u8; n];
        self.lesen_in(&mut v)?;
        Ok(v)
    }

    fn ueberspringen(&mut self, n: u64) -> Result<(), Fehler> {
        let da = (self.len - self.pos) as u64;
        if da >= n {
            self.pos += n as usize;
            return Ok(());
        }
        if self.quelle.is_none() {
            return Err(Fehler::Format);
        }
        // Datei: ohne zu lesen weiterspringen
        self.datei += n - da;
        self.pos = 0;
        self.len = 0;
        Ok(())
    }
}

/// Ein verkleinert dekodiertes Bild.
#[derive(Debug)]
pub struct Verkleinert {
    pub bild: Rgba,
    pub format: Format,
    /// Masse der Datei (vor Verkleinern und Drehen)
    pub original: (u32, u32),
    /// Verkleinerungsfaktor (1 = volle Grösse)
    pub teiler: u32,
}

/// Arbeitsspeicher für ein JPEG, um `f` verkleinert, ohne das Ergebnis: zwei
/// Blockreihen, Stützstellen, progressiv Masken und Werte.
/// Ab 1/8 genügt der erste Koeffizient, ohne Maske.
fn jpeg_bedarf(w: u32, h: u32, f: u32, progressiv: bool, bloecke: u64) -> u64 {
    let n = u64::from(8 / f.min(8));
    16 * 1024 + (u64::from(w) * 80 + u64::from(h) * 24).div_ceil(u64::from(f.min(8))) + if progressiv { bloecke * (if n > 1 { 8 } else { 0 } + 2 * n * n) } else { 0 }
}

/// Bytes für das fertige Bild (4 je Punkt).
fn bild_bytes(w: u32, h: u32, f: u32) -> u64 {
    u64::from(w.div_ceil(f)) * u64::from(h.div_ceil(f)) * 4
}

/// JPEG aus dem Speicher, so stark verkleinert (1/2, 1/4, 1/8), wie es
/// mindestens `min` gross bleibt, in höchstens `max_bytes` Speicher; ohne
/// EXIF-Drehung.
pub fn jpeg_klein(d: &[u8], min: (u32, u32), max_bytes: u64) -> Result<Rgba, Fehler> {
    let wahl = |w: u32, h: u32, progressiv: bool, bloecke: u64| {
        let f = [8u32, 4, 2].into_iter().find(|&f| w.div_ceil(f) >= min.0 && h.div_ceil(f) >= min.1).unwrap_or(1);
        Some((f, max_bytes.checked_sub(jpeg_bedarf(w, h, f, progressiv, bloecke) + bild_bytes(w, h, f))?))
    };
    jpeg_strom(&mut Strom::speicher(d), &wahl, false, None).map(|(b, _, _)| b)
}

/// JPEG aus dem Speicher, um `t` verkleinert, Zeile für Zeile an `aus`; ohne
/// EXIF-Drehung. Das Bild liegt so nur dort, wo es hinsoll (Browser), und
/// der Dekoder braucht neben höchstens `max_bytes` nichts, in Stücken von
/// zwei Blockreihen.
pub fn jpeg_zeilen(d: &[u8], t: u32, max_bytes: u64, aus: Abnehmer) -> Result<(), Fehler> {
    let (w, h) = masse(d).filter(|_| format(d) == Some(Format::Jpeg)).ok_or(Fehler::Format)?;
    // in Zweierschritten verkleinert schon die IDCT, den Rest das Mittel
    let f = [8u32, 4, 2].into_iter().find(|&f| t % f == 0).unwrap_or(1);
    let wahl = |w: u32, h: u32, progressiv: bool, bloecke: u64| Some((f, max_bytes.checked_sub(jpeg_bedarf(w, h, f, progressiv, bloecke))?));
    let mut m = Mittel::neu(w.div_ceil(f), h.div_ceil(f), t / f, false);
    let breite = w.div_ceil(f) as usize;
    let mut klein = vec![0u32; breite.div_ceil(m.f)];
    let mut grob = false;
    let nach: Abnehmer = &mut |y, zeile| {
        // (Reichten `max_bytes` nicht, käme das Bild noch kleiner.)
        grob |= zeile.len() != breite;
        if !grob && m.zeile_in(&mut klein, y, zeile) {
            aus(y / (t / f), &klein);
        }
    };
    jpeg_strom(&mut Strom::speicher(d), &wahl, false, Some(nach))?;
    if grob { Err(Fehler::ZuGross) } else { Ok(()) }
}

/// Grosses JPEG, PNG oder WebP stückweise lesen und beim Dekodieren
/// verkleinern (Bildbetrachter, Handyfotos mit 12–48 MP): JPEG um 1/2, 1/4
/// oder 1/8 gleich in der IDCT, PNG und WebP Zeile für Zeile um einen
/// ganzzahligen Faktor (die Datei eines WebP liegt dabei ganz im Speicher).
/// Gewählt wird der kleinste Faktor, bei dem das Ergebnis höchstens
/// `max_px` Bildpunkte hat und das Dekodieren höchstens `max_bytes`
/// Speicher braucht. JPEG wird nach EXIF gedreht. Die Datei
/// (`lesen(ab, puffer) -> gelesen`) liegt sonst nie ganz im Speicher.
pub fn verkleinert(lesen: impl FnMut(u64, &mut [u8]) -> usize, max_px: u64, max_bytes: u64) -> Result<Verkleinert, Fehler> {
    verkleinert_strom(&mut Strom::datei(lesen), max_px, max_bytes)
}

/// Dasselbe, wenn die Datei schon im Speicher liegt (Browser).
pub fn verkleinert_aus(d: &[u8], max_px: u64, max_bytes: u64) -> Result<Verkleinert, Fehler> {
    verkleinert_strom(&mut Strom::speicher(d), max_px, max_bytes)
}

fn verkleinert_strom(s: &mut Strom, max_px: u64, max_bytes: u64) -> Result<Verkleinert, Fehler> {
    // Liegt die Datei im Speicher, gibt es keinen Lesepuffer.
    let puffer = if s.quelle.is_some() { STROM_PUFFER as u64 } else { 0 };
    match (s.schauen(0), s.schauen(1)) {
        (Some(0xFF), Some(0xD8)) => {
            let wahl = |w: u32, h: u32, progressiv: bool, bloecke: u64| {
                [1u32, 2, 4, 8, 16, 32].into_iter().filter(|&f| bild_bytes(w, h, f) / 4 <= max_px).find_map(|f| {
                    let bedarf = jpeg_bedarf(w, h, f, progressiv, bloecke) + bild_bytes(w, h, f) + 2 * puffer;
                    Some((f, max_bytes.checked_sub(bedarf)?))
                })
            };
            let (bild, original, teiler) = jpeg_strom(s, &wahl, true, None)?;
            Ok(Verkleinert { bild, format: Format::Jpeg, original, teiler })
        }
        (Some(0x89), Some(b'P')) => {
            let wahl = |w: u32, h: u32| -> Option<u32> {
                (1u32..=64).find(|&f| {
                    let (ow, oh) = (u64::from(w.div_ceil(f)), u64::from(h.div_ceil(f)));
                    // Ergebnis, Zeilen (bis 8 Byte je Punkt), Summen, Fenster
                    let bedarf = ow * oh * 4 + u64::from(w) * 20 + ow * 20 + 4 * FENSTER as u64 + puffer;
                    ow * oh <= max_px && bedarf <= max_bytes
                })
            };
            let (bild, original) = png_strom(s, &wahl)?;
            let teiler = original.0.div_ceil(bild.w.max(1));
            Ok(Verkleinert { bild, format: Format::Png, original, teiler })
        }
        (Some(b'R'), Some(b'I')) => {
            let puffer;
            let mut frei = max_bytes;
            let d = if s.quelle.is_none() {
                s.speicher
            } else {
                // Länge aus dem Kopf; der Lesepuffer bleibt daneben bestehen
                let mut kopf = [0u8; 8];
                for (i, b) in kopf.iter_mut().enumerate() {
                    *b = s.schauen(i).ok_or(Fehler::Format)?;
                }
                let n = u64::from(u32le(&kopf, 4)?) + 8;
                frei = max_bytes.checked_sub(n + STROM_PUFFER as u64).ok_or(Fehler::ZuGross)?;
                puffer = s.nehmen(n as usize)?;
                &puffer
            };
            if format(d) != Some(Format::Webp) {
                return Err(Fehler::NichtUnterstuetzt);
            }
            let (bild, original) = webp::dekodieren(d, max_px, frei)?;
            let teiler = original.0.div_ceil(bild.w.max(1));
            Ok(Verkleinert { bild, format: Format::Webp, original, teiler })
        }
        (Some(b'B'), Some(b'M')) => {
            let wahl = |w: u32, h: u32| {
                // Ergebnis, Zeile (roh und als Farben), Summen
                (1u32..=64).find(|&f| bild_bytes(w, h, f) / 4 <= max_px && bild_bytes(w, h, f) + u64::from(w) * 28 + 4096 + puffer <= max_bytes)
            };
            let (bild, original) = bmp_strom(s, &wahl)?;
            let teiler = original.0.div_ceil(bild.w.max(1));
            Ok(Verkleinert { bild, format: Format::Bmp, original, teiler })
        }
        (Some(b'G'), Some(b'I')) => {
            let mut g = Gif::neu(core::mem::replace(s, Strom::speicher(&[])), max_px, max_bytes)?;
            let mut bild = g.leinwand();
            if !g.naechstes()? {
                return Err(Fehler::Format);
            }
            g.zeichnen(&mut bild)?;
            Ok(Verkleinert { bild, format: Format::Gif, original: g.masse, teiler: g.teiler })
        }
        _ => Err(Fehler::NichtUnterstuetzt),
    }
}

/// EXIF-Ausrichtung eines JPEG im Speicher (1 = normal; siehe
/// [`verkleinert`]): Bildbetrachter wählt danach den Weg.
pub fn jpeg_ausrichtung(d: &[u8]) -> u16 {
    exif(d, exif_ausrichtung).unwrap_or(1)
}

/// Das kleine Vorschaubild, das Kameras und Handys in den Kopf ihrer JPEG
/// legen (EXIF, zweites Verzeichnis; meist 160 × 120, nicht gedreht) – selbst
/// wieder ein JPEG. `d` = Anfang der Datei.
pub fn exif_vorschau(d: &[u8]) -> Option<&[u8]> {
    exif(d, |seg| {
        let t = Tiff::neu(seg)?;
        let eins = t.u32(4)? as usize;
        let zwei = t.u32(eins.checked_add(2 + 12 * usize::from(t.u16(eins)?))?)? as usize;
        if zwei == 0 {
            return None;
        }
        let ab = t.u32(t.eintrag(zwei, 0x0201)? + 8)? as usize;
        let n = t.u32(t.eintrag(zwei, 0x0202)? + 8)? as usize;
        t.d.get(ab..ab.checked_add(n)?).filter(|b| b.starts_with(&[0xFF, 0xD8]))
    })
}

/// Erstes Ergebnis von `f` über die APP1-Segmente eines JPEG.
fn exif<'a, T>(d: &'a [u8], f: impl Fn(&'a [u8]) -> Option<T>) -> Option<T> {
    let mut o = 2;
    while o + 4 <= d.len() && d[o] == 0xFF {
        let m = d[o + 1];
        let len = usize::from(u16::from_be_bytes([d[o + 2], d[o + 3]]));
        if m == 0xDA || len < 2 {
            break;
        }
        if m == 0xE1
            && let Some(v) = d.get(o + 4..o + 2 + len).and_then(&f)
        {
            return Some(v);
        }
        o += 2 + len;
    }
    None
}

/// Breite und Höhe aus dem Dateikopf (ohne zu dekodieren) – um zu grosse
/// Bilder abzulehnen, bevor Speicher belegt wird.
pub fn masse(d: &[u8]) -> Option<(u32, u32)> {
    let be16 = |o: usize| d.get(o..o + 2).map(|b| u32::from(u16::from_be_bytes([b[0], b[1]])));
    let be32 = |o: usize| d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    match format(d)? {
        Format::Png => Some((be32(16)?, be32(20)?)),
        Format::Gif => Some((u16le(d, 6).ok()?, u16le(d, 8).ok()?)),
        Format::Bmp => {
            let w = u32le(d, 18).ok()? as i32;
            let h = u32le(d, 22).ok()? as i32;
            Some((w.unsigned_abs(), h.unsigned_abs()))
        }
        Format::Jpeg => {
            let mut o = 2;
            while o + 4 <= d.len() {
                if d[o] != 0xFF {
                    o += 1;
                    continue;
                }
                let m = d[o + 1];
                if m == 0xFF || m == 0x01 || (0xD0..=0xD8).contains(&m) {
                    o += if m == 0xFF { 1 } else { 2 };
                    continue;
                }
                if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                    return Some((be16(o + 7)?, be16(o + 5)?));
                }
                o += 2 + be16(o + 2)? as usize;
            }
            None
        }
        Format::Webp => webp::masse(d),
    }
}

/// Zeilenweise um `f` verkleinern: Mittelwert aus je `f` × `f` Punkten.
pub(crate) struct Mittel {
    f: usize,
    h: u32,
    /// Die Deckkraft im Ziel steht schon fest
    deckkraft_bleibt: bool,
    /// Summen einer Ausgabezeile, je Punkt a, r, g, b, Anzahl
    summe: Vec<u32>,
}

impl Mittel {
    pub(crate) fn neu(w: u32, h: u32, f: u32, deckkraft_bleibt: bool) -> Mittel {
        Mittel { f: f as usize, h, deckkraft_bleibt, summe: vec![0; 5 * w.div_ceil(f) as usize] }
    }

    /// Zeile `y` des grossen Bilds dazunehmen; `px` ist das kleine.
    pub(crate) fn zeile(&mut self, px: &mut [u32], y: u32, zeile: &[u32]) {
        let breite = self.summe.len() / 5;
        self.zeile_in(&mut px[y as usize / self.f * breite..][..breite], y, zeile);
    }

    /// Dasselbe in die eine Zeile `ziel` des kleinen; true: Sie ist fertig.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn zeile_in(&mut self, ziel: &mut [u32], y: u32, zeile: &[u32]) -> bool {
        let setzen = |p: &mut u32, c: u32| *p = if self.deckkraft_bleibt { *p & 0xFF00_0000 | c & 0xFF_FFFF } else { c };
        if self.f == 1 {
            ziel.iter_mut().zip(zeile).for_each(|(p, &c)| setzen(p, c));
            return true;
        }
        for (s, punkte) in self.summe.chunks_exact_mut(5).zip(zeile.chunks(self.f)) {
            for &c in punkte {
                s[0] += c >> 24;
                s[1] += c >> 16 & 255;
                s[2] += c >> 8 & 255;
                s[3] += c & 255;
            }
            s[4] += punkte.len() as u32;
        }
        let fertig = (y as usize + 1) % self.f == 0 || y + 1 == self.h;
        if fertig {
            for (p, s) in ziel.iter_mut().zip(self.summe.chunks_exact_mut(5)) {
                let n = s[4].max(1);
                setzen(p, argb(s[0] / n, s[1] / n, s[2] / n, s[3] / n));
                s.fill(0);
            }
        }
        fertig
    }
}

fn u16le(d: &[u8], o: usize) -> Result<u32, Fehler> {
    d.get(o..o + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]]))).ok_or(Fehler::Format)
}
fn u32le(d: &[u8], o: usize) -> Result<u32, Fehler> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Fehler::Format)
}

fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
    a << 24 | r << 16 | g << 8 | b
}

// =================================================================== BMP

fn bmp(d: &[u8]) -> Result<Rgba, Fehler> {
    bmp_strom(&mut Strom::speicher(d), &|_, _| Some(1)).map(|(b, _)| b)
}

/// BMP Zeile für Zeile, um `teiler(w, h)` verkleinert; dazu die Masse der
/// Datei.
fn bmp_strom(s: &mut Strom, teiler: &dyn Fn(u32, u32) -> Option<u32>) -> Result<(Rgba, (u32, u32)), Fehler> {
    // Kopf (höchstens 124 Byte) und Palette
    let mut d = Vec::with_capacity(1200);
    while d.len() < 1200 {
        let Some(b) = s.schauen(d.len()) else { break };
        d.push(b);
    }
    let d = &d[..];
    let off = u32le(d, 10)?;
    let kopf = u32le(d, 14)?;
    let w = u32le(d, 18)? as i32;
    let h_roh = u32le(d, 22)? as i32;
    let bpp = u16le(d, 28)?;
    let komp = if kopf >= 40 { u32le(d, 30)? } else { 0 };
    let (oben_unten, h) = (h_roh < 0, h_roh.unsigned_abs());
    if w <= 0 || h == 0 || w > 16384 || h > 16384 || kopf > 1024 {
        return Err(Fehler::Format);
    }
    let w = w as u32;
    let pal_off = 14 + kopf as usize;
    let pal_n = match u32le(d, 46).unwrap_or(0) {
        0 if bpp <= 8 => 1 << bpp,
        n => n,
    } as usize;
    let pal: Vec<u32> = (0..pal_n.min(256))
        .map(|i| {
            let o = pal_off + 4 * i;
            d.get(o..o + 3).map_or(0xFF00_0000, |c| argb(255, u32::from(c[2]), u32::from(c[1]), u32::from(c[0])))
        })
        .collect();
    // Bitfelder (BI_BITFIELDS = 3) für 16/32 bpp
    let (rm, gm, bm, am) = if komp == 3 {
        let o = if kopf >= 52 { 54 } else { pal_off };
        (u32le(d, o)?, u32le(d, o + 4)?, u32le(d, o + 8)?, if kopf >= 56 { u32le(d, 66).unwrap_or(0) } else { 0 })
    } else if bpp == 16 {
        (0x7C00, 0x03E0, 0x001F, 0)
    } else {
        (0xFF_0000, 0xFF00, 0xFF, 0)
    };
    // Maske, Lage und Breite je Farbe
    let [rm, gm, bm, am] = [rm, gm, bm, am].map(|m: u32| (m, m.trailing_zeros() & 31, m.count_ones()));
    let feld = |v: u32, (m, s, bits): (u32, u32, u32)| -> u32 {
        let x = (v & m) >> s;
        match bits {
            0 => 255,
            8.. => x >> (bits - 8),
            _ => x * 255 / ((1 << bits) - 1),
        }
    };
    let farbe = |i: u8| pal.get(usize::from(i)).copied().unwrap_or(0);
    s.ueberspringen(u64::from(off))?;
    let f = teiler(w, h).ok_or(Fehler::ZuGross)?.max(1);
    let (ow, oh) = (w.div_ceil(f), h.div_ceil(f));
    let mut px = vec![0xFF00_0000u32; ow as usize * oh as usize];
    // Meist kommt die unterste Zeile zuerst; dann ist ein Block bei seiner
    // obersten fertig
    let mut m = Mittel::neu(w, if oben_unten { h } else { u32::MAX }, f, false);
    let mut ablegen = |y: u32, zeile: &[u32]| {
        let (zy, takt) = if oben_unten { (y, y) } else { (h - 1 - y, f - 1 - (h - 1 - y) % f) };
        m.zeile_in(&mut px[(zy / f * ow) as usize..][..ow as usize], takt, zeile);
    };
    let mut punkte = vec![0xFF00_0000u32; w as usize];
    match (bpp, komp) {
        (8, 1) | (4, 2) => {
            // RLE8 / RLE4
            let (mut x, mut y) = (0usize, 0u32);
            let halb = |b: u8, k: usize| if bpp == 8 { b } else if k % 2 == 0 { b >> 4 } else { b & 15 };
            while let (Some(n), Some(v)) = (s.byte(), s.byte()) {
                let mut ab = 0;
                match (n, v) {
                    (0, 0) => (x, ab) = (0, 1),
                    (0, 1) => break,
                    (0, 2) => {
                        x += usize::from(s.byte().ok_or(Fehler::Format)?);
                        ab = u32::from(s.byte().ok_or(Fehler::Format)?);
                    }
                    _ => {
                        // `n` Punkte mit `v` oder `v` einzelne
                        let (einzeln, k) = (n == 0, usize::from(n.max(if n == 0 { v } else { 0 })));
                        let mut b = v;
                        for j in 0..k {
                            if einzeln && (bpp == 8 || j % 2 == 0) {
                                b = s.byte().ok_or(Fehler::Format)?;
                            }
                            if let Some(p) = punkte.get_mut(x + j) {
                                *p = farbe(halb(b, j));
                            }
                        }
                        x += k;
                        if einzeln && (if bpp == 8 { k } else { k.div_ceil(2) }) % 2 != 0 {
                            s.byte();
                        }
                    }
                }
                for _ in 0..ab.min(h - y) {
                    ablegen(y, &punkte);
                    punkte.fill(0xFF00_0000);
                    y += 1;
                }
                if y == h {
                    break;
                }
            }
            while y < h {
                ablegen(y, &punkte);
                punkte.fill(0xFF00_0000);
                y += 1;
            }
        }
        (1 | 4 | 8 | 16 | 24 | 32, 0 | 3) => {
            let laenge = (w as usize * bpp as usize).div_ceil(32) * 4;
            for y in 0..h {
                if !s.bereit(laenge) {
                    return Err(Fehler::Format);
                }
                let z = &s.daten()[s.pos..][..laenge];
                for (x, p) in punkte.iter_mut().enumerate() {
                    let v = z[x * bpp as usize / 8..].iter().take(4).rev().fold(0, |v, &b| v << 8 | u32::from(b));
                    *p = match bpp {
                        1 | 4 | 8 => farbe((v as u8) >> (8 - bpp - x as u32 * bpp % 8) & (0xFF >> (8 - bpp)) as u8),
                        16 | 24 => argb(255, feld(v, rm), feld(v, gm), feld(v, bm)),
                        _ => argb(feld(v, am), feld(v, rm), feld(v, gm), feld(v, bm)),
                    };
                }
                s.vor(laenge);
                ablegen(y, &punkte);
            }
        }
        _ => return Err(Fehler::NichtUnterstuetzt),
    }
    Ok((Rgba { w: ow, h: oh, px, delay: 0 }, (w, h)))
}

// =================================================================== Inflate

/// Eingabe des Inflaters: Bytes nacheinander (Speicher oder Datei).
trait Eingabe {
    fn byte(&mut self) -> Option<u8>;
}

/// Bytes eines Speicherbereichs.
struct SpeicherEingabe<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Eingabe for SpeicherEingabe<'_> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        let b = self.d.get(self.pos).copied();
        self.pos += 1;
        b
    }
}

struct Bits<E: Eingabe> {
    e: E,
    puffer: u32,
    anzahl: u32,
}

impl<E: Eingabe> Bits<E> {
    #[inline]
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn bits(&mut self, n: u32) -> Result<u32, Fehler> {
        while self.anzahl < n {
            let b = self.e.byte().ok_or(Fehler::Format)?;
            self.puffer |= u32::from(b) << self.anzahl;
            self.anzahl += 8;
        }
        let v = self.puffer & ((1u64 << n) - 1) as u32;
        self.puffer >>= n;
        self.anzahl -= n;
        Ok(v)
    }
}

/// Ausgabe des Inflaters: ganzer Speicher ([`VecAusgabe`]) oder stückweise
/// mit 32-KB-Fenster ([`StromAusgabe`]).
trait Ausgabe {
    fn byte(&mut self, b: u8) -> Result<(), Fehler>;
    /// `len` Bytes ab `dist` zurück wiederholen (LZ77).
    fn kopieren(&mut self, dist: usize, len: usize) -> Result<(), Fehler>;
}

struct VecAusgabe {
    out: Vec<u8>,
    max: usize,
}

impl Ausgabe for VecAusgabe {
    #[inline]
    fn byte(&mut self, b: u8) -> Result<(), Fehler> {
        if self.out.len() >= self.max {
            return Err(Fehler::Format);
        }
        self.out.push(b);
        Ok(())
    }
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn kopieren(&mut self, dist: usize, len: usize) -> Result<(), Fehler> {
        if dist > self.out.len() || self.out.len() + len > self.max {
            return Err(Fehler::Format);
        }
        let start = self.out.len() - dist;
        for j in 0..len {
            let b = self.out[start + j];
            self.out.push(b);
        }
        Ok(())
    }
}

/// Fenster des Deflate-Formats.
const FENSTER: usize = 32 * 1024;

/// Ausgabe stückweise an `senke`; behält die letzten 32 KB für Rückverweise.
struct StromAusgabe<'s> {
    puf: Vec<u8>,
    gesamt: usize,
    senke: &'s mut dyn FnMut(&[u8]) -> Result<(), Fehler>,
}

impl StromAusgabe<'_> {
    fn abgeben(&mut self, alles: bool) -> Result<(), Fehler> {
        let behalten = if alles { 0 } else { FENSTER };
        if self.puf.len() > behalten {
            let n = self.puf.len() - behalten;
            (self.senke)(&self.puf[..n])?;
            self.puf.drain(..n);
        }
        Ok(())
    }
}

impl Ausgabe for StromAusgabe<'_> {
    #[inline]
    fn byte(&mut self, b: u8) -> Result<(), Fehler> {
        self.puf.push(b);
        self.gesamt += 1;
        if self.puf.len() >= 3 * FENSTER {
            self.abgeben(false)?;
        }
        Ok(())
    }
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn kopieren(&mut self, dist: usize, len: usize) -> Result<(), Fehler> {
        if dist > self.puf.len() {
            return Err(Fehler::Format);
        }
        for _ in 0..len {
            let b = self.puf[self.puf.len() - dist];
            self.byte(b)?;
        }
        Ok(())
    }
}

struct Huff {
    count: [u16; 16],
    sym: Vec<u16>,
}

impl Huff {
    fn neu(laengen: &[u8]) -> Huff {
        let mut count = [0u16; 16];
        for &l in laengen {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + count[i - 1];
        }
        let mut sym = vec![0u16; laengen.len()];
        for (s, &l) in laengen.iter().enumerate() {
            if l != 0 {
                sym[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Huff { count, sym }
    }
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn lesen<E: Eingabe>(&self, b: &mut Bits<E>) -> Result<u16, Fehler> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.bits(1)? as i32;
            let c = i32::from(self.count[len]);
            if code - c < first {
                return self.sym.get((index + code - first) as usize).copied().ok_or(Fehler::Format);
            }
            index += c;
            first += c;
            first <<= 1;
            code <<= 1;
        }
        Err(Fehler::Format)
    }
}

const LEN_BASIS: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASIS: [u16; 30] =
    [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Rohes Deflate (RFC 1951).
pub fn inflate(d: &[u8], groesse_hinweis: usize) -> Result<Vec<u8>, Fehler> {
    inflate_max(d, groesse_hinweis, usize::MAX)
}

/// Wie [`inflate`], aber höchstens `max` Bytes Ergebnis (sonst Fehler) –
/// gegen „Deflate-Bomben“ in fremden Dateien (PDF-Betrachter).
pub fn inflate_max(d: &[u8], groesse_hinweis: usize, max: usize) -> Result<Vec<u8>, Fehler> {
    let mut b = Bits { e: SpeicherEingabe { d, pos: 0 }, puffer: 0, anzahl: 0 };
    let mut a = VecAusgabe { out: Vec::with_capacity(groesse_hinweis.min(max)), max };
    inflate_kern(&mut b, &mut a)?;
    Ok(a.out)
}

/// Deflate-Blöcke bis zum letzten lesen.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn inflate_kern<E: Eingabe, A: Ausgabe>(b: &mut Bits<E>, out: &mut A) -> Result<(), Fehler> {
    loop {
        let letzter = b.bits(1)?;
        match b.bits(2)? {
            0 => {
                // unkomprimiert: auf Byte ausrichten, LEN/NLEN, Daten
                b.puffer = 0;
                b.anzahl = 0;
                let mut kopf = [0u8; 4];
                for k in &mut kopf {
                    *k = b.e.byte().ok_or(Fehler::Format)?;
                }
                let len = usize::from(u16::from_le_bytes([kopf[0], kopf[1]]));
                for _ in 0..len {
                    out.byte(b.e.byte().ok_or(Fehler::Format)?)?;
                }
            }
            t @ (1 | 2) => {
                let (lit, dist) = if t == 1 {
                    let mut l = [8u8; 288];
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    (Huff::neu(&l), Huff::neu(&[5u8; 30]))
                } else {
                    let hlit = b.bits(5)? as usize + 257;
                    let hdist = b.bits(5)? as usize + 1;
                    let hclen = b.bits(4)? as usize + 4;
                    const ORDNUNG: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19];
                    for &o in ORDNUNG.iter().take(hclen) {
                        cl[o] = b.bits(3)? as u8;
                    }
                    let ch = Huff::neu(&cl);
                    let mut l = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < l.len() {
                        let s = ch.lesen(b)?;
                        let (wert, n) = match s {
                            0..=15 => (s as u8, 1),
                            16 => (*l.get(i.wrapping_sub(1)).ok_or(Fehler::Format)?, 3 + b.bits(2)? as usize),
                            17 => (0, 3 + b.bits(3)? as usize),
                            _ => (0, 11 + b.bits(7)? as usize),
                        };
                        for _ in 0..n {
                            *l.get_mut(i).ok_or(Fehler::Format)? = wert;
                            i += 1;
                        }
                    }
                    (Huff::neu(&l[..hlit]), Huff::neu(&l[hlit..]))
                };
                loop {
                    let s = lit.lesen(b)?;
                    if s < 256 {
                        out.byte(s as u8)?;
                    } else if s == 256 {
                        break;
                    } else {
                        let k = (s - 257) as usize;
                        let len = *LEN_BASIS.get(k).ok_or(Fehler::Format)? as usize + b.bits(u32::from(LEN_EXTRA[k]))? as usize;
                        let ds = dist.lesen(b)? as usize;
                        let dd = *DIST_BASIS.get(ds).ok_or(Fehler::Format)? as usize + b.bits(u32::from(DIST_EXTRA[ds]))? as usize;
                        out.kopieren(dd, len)?;
                    }
                }
            }
            _ => return Err(Fehler::Format),
        }
        if letzter == 1 {
            return Ok(());
        }
    }
}

// =================================================================== PNG

/// Kopfdaten eines PNG.
struct PngKopf {
    w: u32,
    h: u32,
    tiefe: u8,
    typ: u8,
    interlace: u8,
    pal: Vec<[u8; 3]>,
    trns: Vec<u8>,
}

impl PngKopf {
    fn kanaele(&self) -> Result<u32, Fehler> {
        match self.typ {
            0 | 3 => Ok(1),
            2 => Ok(3),
            4 => Ok(2),
            6 => Ok(4),
            _ => Err(Fehler::Format),
        }
    }

    /// Bildpunkt `px_i` einer entfilterten Zeile als 0xAARRGGBB.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn pixel(&self, z: &[u8], px_i: usize, kanaele: usize) -> u32 {
        let tiefe = u32::from(self.tiefe);
        let max_wert = (1u32 << tiefe) - 1;
        let grau = |v: u32| if tiefe == 16 { v >> 8 } else { v * 255 / max_wert };
        let probe = |k: usize| -> u32 {
            match tiefe {
                16 => u32::from(u16::from_be_bytes([z[2 * k], z[2 * k + 1]])),
                8 => u32::from(z[k]),
                t => {
                    let bit = k * t as usize;
                    u32::from(z[bit / 8] >> (8 - t as usize - bit % 8)) & max_wert
                }
            }
        };
        let trns = &self.trns;
        let k = px_i * kanaele;
        match self.typ {
            0 => {
                let v = probe(k);
                let tr = trns.len() >= 2 && v == u32::from(u16::from_be_bytes([trns[0], trns[1]]));
                let g = grau(v);
                argb(if tr { 0 } else { 255 }, g, g, g)
            }
            2 => {
                let (r, g, b) = (probe(k), probe(k + 1), probe(k + 2));
                let tr = trns.len() >= 6
                    && r == u32::from(u16::from_be_bytes([trns[0], trns[1]]))
                    && g == u32::from(u16::from_be_bytes([trns[2], trns[3]]))
                    && b == u32::from(u16::from_be_bytes([trns[4], trns[5]]));
                argb(if tr { 0 } else { 255 }, grau(r), grau(g), grau(b))
            }
            3 => {
                let i = probe(k) as usize;
                let p = self.pal.get(i).copied().unwrap_or([0, 0, 0]);
                let a = trns.get(i).copied().unwrap_or(255);
                argb(u32::from(a), u32::from(p[0]), u32::from(p[1]), u32::from(p[2]))
            }
            4 => {
                let g = grau(probe(k));
                argb(grau(probe(k + 1)), g, g, g)
            }
            _ => argb(grau(probe(k + 3)), grau(probe(k)), grau(probe(k + 1)), grau(probe(k + 2))),
        }
    }
}

/// PNG-Filter einer Zeile rückgängig machen.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn png_entfiltern(filter: u8, z: &mut [u8], vorher: &[u8], bpp: usize) -> Result<(), Fehler> {
    for i in 0..z.len() {
        let a = if i >= bpp { i32::from(z[i - bpp]) } else { 0 };
        let b = i32::from(vorher[i]);
        let c = if i >= bpp { i32::from(vorher[i - bpp]) } else { 0 };
        let add = match filter {
            0 => 0,
            1 => a,
            2 => b,
            3 => (a + b) / 2,
            4 => {
                let p = a + b - c;
                let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
            }
            _ => return Err(Fehler::Format),
        };
        z[i] = (i32::from(z[i]) + add) as u8;
    }
    Ok(())
}

fn png(d: &[u8]) -> Result<Rgba, Fehler> {
    let mut s = Strom::speicher(d);
    png_strom(&mut s, &|w, h| (w <= 16384 && h <= 16384).then_some(1)).map(|(b, _)| b)
}

/// PNG zeilenweise aus `s`: Daten werden beim Entpacken Zeile für Zeile
/// entfiltert und um den ganzzahligen Faktor `teiler(w, h)` verkleinert
/// (Mittelwert der Bildpunkte; bei Interlace der nächste Bildpunkt). So
/// passt auch ein Bild, dessen Rohdaten den Speicher weit übersteigen.
/// Liefert das Bild und die Originalmasse.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn png_strom(s: &mut Strom, teiler: &dyn Fn(u32, u32) -> Option<u32>) -> Result<(Rgba, (u32, u32)), Fehler> {
    let mut sig = [0u8; 8];
    s.lesen_in(&mut sig)?;
    if &sig != b"\x89PNG\r\n\x1a\n" {
        return Err(Fehler::Format);
    }
    let mut k = PngKopf { w: 0, h: 0, tiefe: 0, typ: 0, interlace: 0, pal: Vec::new(), trns: Vec::new() };
    // Stücke bis zum ersten IDAT
    let rest_idat;
    let mut erstes = true;
    loop {
        let len = s.be32()? as usize;
        let mut art = [0u8; 4];
        s.lesen_in(&mut art)?;
        // Z21: IHDR genau einmal und als erstes Stück – ein zweites IHDR
        // umging die Grössenprüfung der Aufrufer (`masse` liest das erste)
        if (&art == b"IHDR") != erstes {
            return Err(Fehler::Format);
        }
        erstes = false;
        match &art {
            b"IHDR" => {
                // immer 13 Byte; die Länge nicht ungeprüft anlegen
                if len != 13 {
                    return Err(Fehler::Format);
                }
                let inhalt = s.nehmen(len)?;
                k.w = u32::from_be_bytes([inhalt[0], inhalt[1], inhalt[2], inhalt[3]]);
                k.h = u32::from_be_bytes([inhalt[4], inhalt[5], inhalt[6], inhalt[7]]);
                k.tiefe = inhalt[8];
                k.typ = inhalt[9];
                k.interlace = inhalt[12];
            }
            b"PLTE" if len <= 768 => k.pal = s.nehmen(len)?.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" if len <= 256 => k.trns = s.nehmen(len)?,
            b"IDAT" => {
                rest_idat = len;
                break;
            }
            b"IEND" => return Err(Fehler::Format),
            _ => s.ueberspringen(len as u64)?,
        }
        s.ueberspringen(4)?; // CRC
    }
    let (w, h) = (k.w, k.h);
    if w == 0 || h == 0 || w > 65535 || h > 65535 || !matches!(k.tiefe, 1 | 2 | 4 | 8 | 16) {
        return Err(Fehler::Format);
    }
    let kanaele = k.kanaele()? as usize;
    let f = teiler(w, h).ok_or(Fehler::ZuGross)?.max(1);
    let (ow, oh) = (w.div_ceil(f), h.div_ceil(f));
    let bpp_bits = kanaele * usize::from(k.tiefe);
    let bpp = bpp_bits.div_ceil(8).max(1);
    let mut px = vec![0u32; ow as usize * oh as usize];
    let durchgaenge: &[(u32, u32, u32, u32)] = if k.interlace == 1 {
        &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    } else {
        &[(0, 0, 1, 1)]
    };
    // Zustand der Zeilenverarbeitung
    let mut gang = 0usize;
    let mut py = 0u32;
    let mut zeile: Vec<u8> = Vec::new();
    let mut vorher: Vec<u8> = Vec::new();
    let mut voll = 0usize;
    let mut mittel = Mittel::neu(w, h, f, false);
    let mut farben = vec![0u32; w as usize];
    let mut fertig = false;
    // Masse des aktuellen Durchgangs (leere Durchgänge übersprungen)
    let gang_masse = |g: usize| -> Option<(u32, usize)> {
        let (x0, y0, dx, dy) = durchgaenge[g];
        (x0 < w && y0 < h).then(|| {
            let pw = (w - x0).div_ceil(dx);
            ((h - y0).div_ceil(dy), (pw as usize * bpp_bits).div_ceil(8))
        })
    };
    let naechster_gang = |g: &mut usize, zeile: &mut Vec<u8>, vorher: &mut Vec<u8>| -> bool {
        while *g < durchgaenge.len() {
            if let Some((_, zb)) = gang_masse(*g) {
                *zeile = vec![0; 1 + zb];
                *vorher = vec![0; zb];
                return true;
            }
            *g += 1;
        }
        false
    };
    if !naechster_gang(&mut gang, &mut zeile, &mut vorher) {
        return Err(Fehler::Format);
    }
    let entpackt: Result<(), Fehler>;
    {
        let mut senke = |daten: &[u8]| -> Result<(), Fehler> {
            let mut i = 0;
            // Z21: Bild fertig – nicht weiter entpacken (Megabytes aus Nullen
            // hinter dem letzten Bildpunkt kosteten am Board Minuten); das
            // Signal ist ein Fehler, den der Aufrufer bei `fertig` verwirft
            if fertig && !daten.is_empty() {
                return Err(Fehler::Format);
            }
            while i < daten.len() {
                if fertig {
                    return Ok(());
                }
                let n = (zeile.len() - voll).min(daten.len() - i);
                zeile[voll..voll + n].copy_from_slice(&daten[i..i + n]);
                voll += n;
                i += n;
                if voll < zeile.len() {
                    break;
                }
                // ganze Zeile: entfiltern, Bildpunkte ausgeben
                voll = 0;
                let (filter, z) = zeile.split_first_mut().ok_or(Fehler::Format)?;
                png_entfiltern(*filter, z, &vorher, bpp)?;
                let (x0, y0, dx, dy) = durchgaenge[gang];
                let (ph, _) = gang_masse(gang).ok_or(Fehler::Format)?;
                let pw = (w - x0).div_ceil(dx) as usize;
                let y = y0 + py * dy;
                if k.interlace == 1 {
                    // nächster Bildpunkt: nur Punkte auf dem Raster des Faktors
                    if y % f == 0 {
                        for px_i in 0..pw {
                            let x = x0 + px_i as u32 * dx;
                            if x % f == 0 {
                                px[((y / f) * ow + x / f) as usize] = k.pixel(z, px_i, kanaele);
                            }
                        }
                    }
                } else {
                    farben.iter_mut().enumerate().for_each(|(px_i, c)| *c = k.pixel(z, px_i, kanaele));
                    mittel.zeile(&mut px, y, &farben);
                }
                vorher.copy_from_slice(z);
                py += 1;
                if py == ph {
                    py = 0;
                    gang += 1;
                    if !naechster_gang(&mut gang, &mut zeile, &mut vorher) {
                        fertig = true;
                    }
                }
            }
            Ok(())
        };
        // IDAT-Stücke hintereinander als eine zlib-Folge
        let mut idat = IdatEingabe { s, rest: rest_idat, ende: false };
        let mut kopf = [0u8; 2];
        for b in &mut kopf {
            *b = idat.byte().ok_or(Fehler::Format)?;
        }
        let mut bits = Bits { e: idat, puffer: 0, anzahl: 0 };
        let mut aus = StromAusgabe { puf: Vec::with_capacity(4 * FENSTER), gesamt: 0, senke: &mut senke };
        entpackt = inflate_kern(&mut bits, &mut aus).and_then(|_| aus.abgeben(true));
    }
    if !fertig {
        entpackt?;
        return Err(Fehler::Format);
    }
    Ok((Rgba { w: ow, h: oh, px, delay: 0 }, (w, h)))
}

/// Eigenes PNG ([`crate::kodierer`]: RGB, 8 Bit) zur Kontrolle wieder lesen:
/// jede Zeile geht an `zeile(y, rgb)`, das Bild liegt nie ganz im Speicher.
/// Gibt sie false zurück, ist das ein Fehler. Liefert die Masse.
#[cfg_attr(target_os = "espidf", optimize(speed))]
pub fn png_zeilen(s: &mut Strom, zeile: &mut dyn FnMut(usize, &[u8]) -> bool) -> Result<(u32, u32), Fehler> {
    let mut kopf = [0u8; 29];
    s.lesen_in(&mut kopf)?;
    if !kopf.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR") || kopf[24..] != [8, 2, 0, 0, 0] {
        return Err(Fehler::Format);
    }
    let zahl = |i: usize| u32::from_be_bytes([kopf[i], kopf[i + 1], kopf[i + 2], kopf[i + 3]]);
    let (w, h) = (zahl(16), zahl(20));
    s.ueberspringen(4)?;
    let rest = s.be32()? as usize;
    let mut art = [0u8; 4];
    s.lesen_in(&mut art)?;
    if &art != b"IDAT" || w == 0 || w > 65535 {
        return Err(Fehler::Format);
    }
    let mut idat = IdatEingabe { s, rest, ende: false };
    if (idat.byte(), idat.byte()) != (Some(0x78), Some(0x01)) {
        return Err(Fehler::Format);
    }
    let mut roh = vec![0u8; 1 + 3 * w as usize];
    let mut vorher = vec![0u8; 3 * w as usize];
    let (mut voll, mut y) = (0, 0);
    let mut senke = |mut d: &[u8]| {
        while !d.is_empty() {
            let (jetzt, danach) = d.split_at(d.len().min(roh.len() - voll));
            roh[voll..voll + jetzt.len()].copy_from_slice(jetzt);
            voll += jetzt.len();
            d = danach;
            if voll == roh.len() {
                let (filter, z) = roh.split_first_mut().ok_or(Fehler::Format)?;
                png_entfiltern(*filter, z, &vorher, 3)?;
                if y >= h as usize || !zeile(y, z) {
                    return Err(Fehler::Format);
                }
                vorher.copy_from_slice(z);
                (voll, y) = (0, y + 1);
            }
        }
        Ok(())
    };
    let mut bits = Bits { e: idat, puffer: 0, anzahl: 0 };
    let mut aus = StromAusgabe { puf: Vec::with_capacity(4 * FENSTER), gesamt: 0, senke: &mut senke };
    inflate_kern(&mut bits, &mut aus)?;
    aus.abgeben(true)?;
    if y == h as usize && voll == 0 { Ok((w, h)) } else { Err(Fehler::Format) }
}

/// Bytes aller aufeinanderfolgenden IDAT-Stücke.
struct IdatEingabe<'s, 'a> {
    s: &'s mut Strom<'a>,
    rest: usize,
    ende: bool,
}

impl Eingabe for IdatEingabe<'_, '_> {
    fn byte(&mut self) -> Option<u8> {
        while self.rest == 0 {
            if self.ende {
                return None;
            }
            // CRC, dann nächstes Stück
            self.s.ueberspringen(4).ok()?;
            let len = self.s.be32().ok()? as usize;
            let mut art = [0u8; 4];
            self.s.lesen_in(&mut art).ok()?;
            if &art != b"IDAT" {
                self.ende = true;
                return None;
            }
            self.rest = len;
        }
        self.rest -= 1;
        self.s.byte()
    }
}

// =================================================================== GIF

fn gif(d: &[u8]) -> Result<Vec<Rgba>, Fehler> {
    // Z21: Einzelbilder höchstens bis zu diesem Speicher (jedes ist eine
    // ganze Leinwand); danach bleibt es bei den bisherigen – ein gültiges
    // GIF mit hundert Bildern füllte sonst den Heap des Programms
    let budget = gif_budget();
    let mut g = Gif::neu(Strom::speicher(d), u64::MAX, u64::MAX)?;
    let mut bild = g.leinwand();
    let mut frames = Vec::new();
    while g.naechstes()? {
        g.zeichnen(&mut bild)?;
        frames.push(bild.clone());
        if (frames.len() + 1) * bild.px.len() * 4 > budget {
            break;
        }
    }
    if frames.is_empty() { Err(Fehler::Format) } else { Ok(frames) }
}

/// Die Daten eines Einzelbilds: Stücke mit ihrer Länge davor, 0 beendet sie.
struct GifDaten<'s, 'a> {
    s: &'s mut Strom<'a>,
    rest: u8,
    ende: bool,
    /// Die Datei endet mitten in einem Stück
    kaputt: bool,
}

impl GifDaten<'_, '_> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        if self.rest == 0 && !self.ende {
            self.rest = self.s.byte().unwrap_or(0);
            self.ende = self.rest == 0;
        }
        if self.ende {
            return None;
        }
        self.rest -= 1;
        let b = self.s.byte();
        (self.ende, self.kaputt) = (b.is_none(), b.is_none());
        b
    }
}

/// Ein GIF, Einzelbild für Einzelbild (K356, K358): Im Speicher liegt nur
/// eine Leinwand, auf Wunsch verkleinert – Durchsichtiges nimmt seine Farbe
/// von dort. So läuft auch eine Animation, deren Bilder zusammen nicht in
/// den Speicher passen.
pub struct Gif<'a> {
    s: Strom<'a>,
    /// Masse der Datei
    pub masse: (u32, u32),
    /// Verkleinerungsfaktor (1 = volle Grösse)
    pub teiler: u32,
    global: Vec<u32>,
    m: Mittel,
    /// Eine Zeile in voller Breite
    voll: Vec<u32>,
    /// Zum nächsten Einzelbild: durchsichtige Farbe, Dauer, Entsorgung
    transparent: Option<u8>,
    delay: u32,
    entsorgung: u8,
    /// Davor zu leeren (x0, y0, x1, y1 auf der Leinwand) bzw. ihr Stand
    leeren: [u32; 4],
    vorher: Vec<u32>,
    /// Wo das letzte Einzelbild wieder verschwindet
    weg: [u32; 4],
    gezeigt: bool,
}

impl<'a> Gif<'a> {
    /// So wenig verkleinert, dass die Leinwand höchstens `max_px` Punkte hat
    /// und mit allem dazu in `max_bytes` passt.
    pub fn neu(s: Strom<'a>, max_px: u64, max_bytes: u64) -> Result<Gif<'a>, Fehler> {
        let puffer = if s.quelle.is_some() { STROM_PUFFER as u64 } else { 0 };
        let mut g = Gif {
            s,
            masse: (0, 0),
            teiler: 1,
            global: Vec::new(),
            m: Mittel::neu(0, 0, 1, false),
            voll: Vec::new(),
            transparent: None,
            delay: 0,
            entsorgung: 0,
            leeren: [0; 4],
            vorher: Vec::new(),
            weg: [0; 4],
            gezeigt: false,
        };
        g.kopf()?;
        let (w, h) = g.masse;
        // Leinwand, Zeilen, Summen und Tabellen
        let rest = u64::from(w) * 28 + 32 * 1024 + puffer;
        g.teiler = (1u32..=64).find(|&f| bild_bytes(w, h, f) / 4 <= max_px && bild_bytes(w, h, f).saturating_add(rest) <= max_bytes).ok_or(Fehler::ZuGross)?;
        g.m = Mittel::neu(w, h, g.teiler, false);
        g.voll = vec![0; w as usize];
        Ok(g)
    }

    fn tabelle(&mut self, flags: u8) -> Result<Vec<u32>, Fehler> {
        Ok(self.s.nehmen(6 << (flags & 7))?.chunks_exact(3).map(|c| argb(255, u32::from(c[0]), u32::from(c[1]), u32::from(c[2]))).collect())
    }

    fn kopf(&mut self) -> Result<(), Fehler> {
        let kopf = self.s.nehmen(13)?;
        self.masse = (u16le(&kopf, 6)?, u16le(&kopf, 8)?);
        if self.masse.0 == 0 || self.masse.1 == 0 {
            return Err(Fehler::Format);
        }
        if kopf[10] & 0x80 != 0 {
            self.global = self.tabelle(kopf[10])?;
        }
        Ok(())
    }

    /// Eine leere Leinwand für [`Gif::zeichnen`].
    pub fn leinwand(&self) -> Rgba {
        let (w, h) = (self.masse.0.div_ceil(self.teiler), self.masse.1.div_ceil(self.teiler));
        Rgba { w, h, px: vec![0; w as usize * h as usize], delay: 0 }
    }

    /// Noch einmal ab dem ersten Einzelbild.
    pub fn von_vorn(&mut self) -> Result<(), Fehler> {
        self.s.von_vorn();
        self.vorher = Vec::new();
        self.leeren = [0, 0, u32::MAX, u32::MAX];
        self.weg = self.leeren;
        self.kopf()
    }

    /// Weiter bis zum nächsten Einzelbild; false: Das war das letzte.
    pub fn naechstes(&mut self) -> Result<bool, Fehler> {
        (self.transparent, self.delay, self.entsorgung) = (None, 0, 0);
        let s = &mut self.s;
        while let Some(art) = s.byte() {
            match art {
                0x21 => {
                    if s.byte().ok_or(Fehler::Format)? == 0xF9 && s.schauen(0) == Some(4) {
                        // Z21: geprüft – die Datei kann hier enden (Download abgebrochen)
                        let g = s.nehmen(5)?;
                        self.delay = u16le(&g, 2)?;
                        self.transparent = (g[1] & 1 != 0).then_some(g[4]);
                        self.entsorgung = (g[1] >> 2) & 7;
                    }
                    while let Some(n) = s.byte() {
                        if n == 0 || s.ueberspringen(u64::from(n)).is_err() {
                            break;
                        }
                    }
                }
                0x2C => return Ok(true),
                0x3B => break,
                // Z21: Füllbytes am Ende: die schon gelesenen Bilder gelten
                _ if self.gezeigt => break,
                _ => return Err(Fehler::Format),
            }
        }
        Ok(false)
    }

    /// Das mit [`Gif::naechstes`] gefundene Einzelbild auf die Leinwand;
    /// zurück kommt, wo sie sich höchstens ändert (x0, y0, x1, y1).
    pub fn zeichnen(&mut self, bild: &mut Rgba) -> Result<[u32; 4], Fehler> {
        let (h, f, ow) = (self.masse.1, self.teiler, bild.w);
        // erst jetzt, damit das letzte stehen bleibt
        if !self.vorher.is_empty() {
            bild.px = core::mem::take(&mut self.vorher);
        }
        let [x0, y0, x1, y1] = core::mem::take(&mut self.leeren);
        for z in bild.px.chunks_exact_mut(ow as usize).take(y1 as usize).skip(y0 as usize) {
            z.get_mut(x0 as usize..x1.min(ow) as usize).unwrap_or_default().fill(0);
        }
        let k = self.s.nehmen(9)?;
        let (fx, fy, fw, fh, lf) = (u16le(&k, 0)?, u16le(&k, 2)?, u16le(&k, 4)?, u16le(&k, 6)?, k[8]);
        let lokal = if lf & 0x80 != 0 { self.tabelle(lf)? } else { Vec::new() };
        let tab = if lokal.is_empty() { &self.global } else { &lokal };
        let min_code = u32::from(self.s.byte().ok_or(Fehler::Format)?);
        let hier = [fx / f, fy / f, (fx + fw).div_ceil(f), (fy + fh).div_ceil(f)];
        let weg = core::mem::replace(&mut self.weg, if self.entsorgung > 1 { hier } else { [0; 4] });
        let neu = if weg == [0; 4] { hier } else { [hier[0].min(weg[0]), hier[1].min(weg[1]), hier[2].max(weg[2]), hier[3].max(weg[3])] };
        match self.entsorgung {
            2 => self.leeren = hier,
            // (ohne Platz dafür bleibt es stehen)
            3 if kern::sys::programm_speicher_frei().is_none_or(|n| n as usize > 8 * bild.px.len()) => self.vorher.clone_from(&bild.px),
            _ => {}
        }
        bild.delay = self.delay;
        self.gezeigt = true;
        // Z21: nur der Teil auf der Leinwand zählt (ein Einzelbild
        // 65535×65535 in einer 1×1-Leinwand: Gigabytes und 10^9 Schritte)
        let fh_sicht = fh.min(h.saturating_sub(fy));
        // Zeilen in Schichten: Zum Mitteln fehlen die Nachbarn, dort gilt die
        // mittlere Zeile jedes Blocks
        let schichten = lf & 0x40 != 0;
        let (px, m, voll, transparent) = (&mut bild.px, &mut self.m, &mut self.voll, self.transparent);
        let mut ablegen = |y: u32, idx: &[u8]| {
            if schichten && y % f != f / 2 && y + 1 != h {
                return;
            }
            let klein = &mut px[(y / f * ow) as usize..][..ow as usize];
            for (p, &c) in voll.chunks_mut(f as usize).zip(klein.iter()).take(if f > 1 { ow as usize } else { 0 }) {
                p.fill(c);
            }
            // (in voller Grösse gleich auf die Leinwand)
            let ziel = if f > 1 { &mut voll[..] } else { &mut *klein };
            for (p, &i) in ziel.iter_mut().skip(fx as usize).zip(idx) {
                if Some(i) != transparent {
                    *p = tab.get(usize::from(i)).copied().unwrap_or(0xFF00_0000);
                }
            }
            if f > 1 {
                m.zeile_in(klein, if schichten { f - 1 } else { y }, voll);
            }
        };
        // Ein Block beginnt vielleicht über dem Einzelbild und endet darunter
        let bis = (fy + fh_sicht).div_ceil(f).saturating_mul(f).min(h);
        if fh_sicht > 0 && !schichten {
            (fy / f * f..fy).for_each(|y| ablegen(y, &[]));
        }
        let (mut y, mut gang) = (0, 0);
        let mut zeile = Vec::with_capacity(fw as usize);
        let mut fertig = |idx: &[u8]| {
            if y < fh_sicht {
                ablegen(fy + y, idx);
            }
            if !schichten {
                y += 1;
                return;
            }
            y += [8, 8, 4, 2][gang];
            while y >= fh && gang < 3 {
                gang += 1;
                y = [0, 4, 2, 1][gang];
            }
        };
        let mut daten = GifDaten { s: &mut self.s, rest: 0, ende: false, kaputt: false };
        let r = lzw(&mut daten, min_code, fw as usize * fh_sicht as usize, |mut stueck| {
            while !stueck.is_empty() {
                let n = stueck.len().min(fw as usize - zeile.len());
                zeile.extend_from_slice(&stueck[..n]);
                stueck = &stueck[n..];
                if zeile.len() == fw as usize {
                    fertig(&zeile);
                    zeile.clear();
                }
            }
        });
        if !zeile.is_empty() {
            fertig(&zeile);
        }
        if fh_sicht > 0 && !schichten {
            (fy + y..bis).for_each(|y| ablegen(y, &[]));
        }
        r?;
        while daten.byte().is_some() {}
        if daten.kaputt { Err(Fehler::Format) } else { Ok([neu[0], neu[1], neu[2].min(ow), neu[3].min(bild.h)]) }
    }
}

/// Z21: Speicher für alle Einzelbilder eines GIF zusammen: ein Drittel des
/// freien Programmspeichers, höchstens 32 MB (am PC ohne Angabe: 32 MB).
/// Z21: höchstens so viele Scans je progressivem JPEG (übliche Dateien: 6–12).
const MAX_SCANS: u32 = 100;

fn gif_budget() -> usize {
    kern::sys::programm_speicher_frei().map_or(32 << 20, |f| (f as usize / 3).min(32 << 20))
}

#[cfg_attr(target_os = "espidf", optimize(speed))]
#[inline(never)]
fn lzw(d: &mut GifDaten, min: u32, max: usize, mut aus: impl FnMut(&[u8])) -> Result<(), Fehler> {
    if !(1..=11).contains(&min) {
        return Err(Fehler::Format);
    }
    let clear = 1u32 << min;
    let ende = clear + 1;
    let mut praefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    let mut laenge = vec![0u16; 4096];
    for i in 0..clear {
        suffix[i as usize] = i as u8;
        laenge[i as usize] = 1;
    }
    let (mut groesse, mut naechster, mut alt) = (min + 1, clear + 2, None::<u32>);
    let mut offen = max;
    let (mut puffer, mut bits) = (0u32, 0u32);
    let mut tmp = Vec::new();
    loop {
        while bits < groesse {
            let Some(b) = d.byte() else { return Ok(()) };
            puffer |= u32::from(b) << bits;
            bits += 8;
        }
        let code = puffer & ((1 << groesse) - 1);
        puffer >>= groesse;
        bits -= groesse;
        if code == clear {
            groesse = min + 1;
            naechster = clear + 2;
            alt = None;
            continue;
        }
        if code == ende {
            return Ok(());
        }
        let ausgeben = |c: u32, tmp: &mut Vec<u8>| {
            tmp.clear();
            let mut c = c as usize;
            loop {
                tmp.push(suffix[c]);
                if laenge[c] <= 1 {
                    break;
                }
                c = praefix[c] as usize;
            }
            tmp.reverse();
        };
        match alt {
            None => {
                if code >= clear {
                    return Err(Fehler::Format);
                }
                ausgeben(code, &mut tmp);
            }
            Some(a) => {
                let erstes;
                if code < naechster {
                    ausgeben(code, &mut tmp);
                    erstes = tmp[0];
                } else if code == naechster {
                    ausgeben(a, &mut tmp);
                    erstes = tmp[0];
                    tmp.push(erstes);
                } else {
                    return Err(Fehler::Format);
                }
                if naechster < 4096 {
                    praefix[naechster as usize] = a as u16;
                    suffix[naechster as usize] = erstes;
                    laenge[naechster as usize] = laenge[a as usize] + 1;
                    naechster += 1;
                    if naechster == 1 << groesse && groesse < 12 {
                        groesse += 1;
                    }
                }
            }
        }
        tmp.truncate(offen);
        aus(&tmp);
        offen -= tmp.len();
        if offen == 0 {
            return Ok(());
        }
        alt = Some(code);
    }
}

// =================================================================== JPEG

#[derive(Clone)]
struct JHuff {
    /// (Länge, Code) → Wert: je Länge erster Code und Index
    min: [i32; 17],
    max: [i32; 18],
    val_ptr: [i32; 17],
    werte: Vec<u8>,
    /// Schnelltabelle für Codes bis 9 Bit: Länge << 8 | Wert (0 = länger)
    lut: Vec<u16>,
}

impl Default for JHuff {
    fn default() -> JHuff {
        JHuff { min: [0; 17], max: [-1; 18], val_ptr: [0; 17], werte: Vec::new(), lut: vec![0; 1 << LUT_BITS] }
    }
}

const LUT_BITS: u32 = 9;

impl JHuff {
    fn neu(anz: &[u8; 16], werte: Vec<u8>) -> JHuff {
        let mut h = JHuff { werte, ..Default::default() };
        let (mut code, mut k) = (0i32, 0i32);
        for l in 1..=16 {
            let n = i32::from(anz[l - 1]);
            h.val_ptr[l] = k;
            h.min[l] = code;
            if l as u32 <= LUT_BITS {
                for c in code..code + n {
                    let Some(&wert) = h.werte.get((k + c - code) as usize) else { break };
                    let schieben = LUT_BITS - l as u32;
                    let anfang = (c as usize) << schieben;
                    for e in anfang..(anfang + (1 << schieben)).min(1 << LUT_BITS) {
                        h.lut[e] = (l as u16) << 8 | u16::from(wert);
                    }
                }
            }
            code += n;
            k += n;
            h.max[l] = if n > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        h.max[17] = i32::MAX;
        h
    }
}

/// Bitleser für die Entropiedaten eines Scans (Füllbytes FF 00, Halt an
/// Markern: danach Nullen). 32-Bit-Speicher, linksbündig (RISC-V-32 hat
/// keine 64-Bit-Register): nach `fuellen` mindestens 25 gültige Bits.
struct JBits<'s, 'a> {
    s: &'s mut Strom<'a>,
    acc: u32,
    n: u32,
    marker: bool,
}

impl<'s, 'a> JBits<'s, 'a> {
    fn neu(s: &'s mut Strom<'a>) -> JBits<'s, 'a> {
        JBits { s, acc: 0, n: 0, marker: false }
    }

    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn fuellen(&mut self) {
        while self.n <= 24 {
            let mut b = 0u8;
            if !self.marker {
                // schnell: zwei Bytes liegen im Puffer
                let (pos, len) = (self.s.pos, self.s.len);
                let (x, y) = if pos + 1 < len {
                    let d = self.s.daten();
                    (Some(d[pos]), Some(d[pos + 1]))
                } else {
                    (self.s.schauen(0), self.s.schauen(1))
                };
                match x {
                    Some(0xFF) => {
                        if y == Some(0) {
                            self.s.vor(2);
                            b = 0xFF;
                        } else {
                            // Marker (oder Dateiende): nicht weiterlesen
                            self.marker = true;
                        }
                    }
                    Some(x) => {
                        self.s.vor(1);
                        b = x;
                    }
                    None => self.marker = true,
                }
            }
            self.acc |= u32::from(b) << (24 - self.n);
            self.n += 8;
        }
    }

    /// `k` Bits (0–16) lesen.
    #[inline]
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn bits(&mut self, k: u32) -> i32 {
        if k == 0 {
            return 0;
        }
        if self.n < k {
            self.fuellen();
        }
        let v = self.acc >> (32 - k);
        self.acc <<= k;
        self.n -= k;
        v as i32
    }

    #[inline]
    fn bit(&mut self) -> u32 {
        self.bits(1) as u32
    }

    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn huff(&mut self, h: &JHuff) -> Result<u8, Fehler> {
        if self.n < 16 {
            self.fuellen();
        }
        let e = h.lut[(self.acc >> (32 - LUT_BITS)) as usize];
        if e != 0 {
            let l = u32::from(e >> 8);
            self.acc <<= l;
            self.n -= l;
            return Ok(e as u8);
        }
        for l in 1..=16u32 {
            let code = (self.acc >> (32 - l)) as i32;
            if code <= h.max[l as usize] {
                self.acc <<= l;
                self.n -= l;
                return h.werte.get((h.val_ptr[l as usize] + code - h.min[l as usize]) as usize).copied().ok_or(Fehler::Format);
            }
        }
        Err(Fehler::Format)
    }

    fn erweitern(v: i32, n: u32) -> i32 {
        if n == 0 { 0 } else if v < 1 << (n - 1) { v - (1 << n) + 1 } else { v }
    }

    /// Restart: Bits verwerfen, hinter den RSTn-Marker springen.
    fn neu_ausrichten(&mut self) {
        self.acc = 0;
        self.n = 0;
        self.marker = false;
        while let Some(b) = self.s.schauen(0) {
            if b == 0xFF && self.s.schauen(1).is_some_and(|m| (0xD0..=0xD7).contains(&m)) {
                self.s.vor(2);
                return;
            }
            self.s.vor(1);
        }
    }

    /// Nach einem Scan: bis zum nächsten Marker (nicht RSTn, nicht Füllbyte).
    fn zum_marker(self) {
        while let Some(b) = self.s.schauen(0) {
            if b == 0xFF {
                match self.s.schauen(1) {
                    Some(m) if m != 0 && m != 0xFF && !(0xD0..=0xD7).contains(&m) => return,
                    _ => {}
                }
            }
            self.s.vor(1);
        }
    }
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57,
    50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Kosinus-Tabelle der IDCT mit `n` Punkten: cos((2x+1)uπ/(2n)), der
/// Gleichanteil (u = 0) schon mal √½.
fn cos_tabelle(n: usize) -> &'static [[f32; 8]; 8] {
    static TAB: [std::sync::OnceLock<[[f32; 8]; 8]>; 4] =
        [std::sync::OnceLock::new(), std::sync::OnceLock::new(), std::sync::OnceLock::new(), std::sync::OnceLock::new()];
    let i = n.trailing_zeros() as usize;
    TAB[i].get_or_init(|| {
        let mut t = [[0f32; 8]; 8];
        for (x, z) in t.iter_mut().enumerate().take(n) {
            for (u, c) in z.iter_mut().enumerate().take(n) {
                *c = ((2 * x + 1) as f32 * u as f32 * core::f32::consts::PI / (2 * n) as f32).cos();
            }
            z[0] = core::f32::consts::FRAC_1_SQRT_2;
        }
        t
    })
}

/// Auf 0–255 begrenzen und runden. Ohne `f32::round`: das ist auf
/// RISC-V ein Bibliotheksaufruf (je Bildpunkt mehrmals).
#[inline]
fn runden_u8(v: f32) -> u8 {
    (v.clamp(0.0, 255.0) + 0.5) as u8
}

/// IDCT eines Blocks auf `n`×`n` Bildpunkte (n = 8, 4, 2, 1; verkleinert
/// wie libjpeg: nur die n×n tiefsten Frequenzen, gleicher Faktor ½ je
/// Richtung, sodass der Mittelwert erhalten bleibt). `k` in natürlicher
/// Reihenfolge, dequantisiert; Ergebnis zeilenweise in `out[..n*n]`.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn idct_n(k: &[i32; 64], n: usize, out: &mut [u8; 64]) {
    if n == 1 {
        out[0] = runden_u8(k[0] as f32 / 8.0 + 128.0);
        return;
    }
    // K352: Fast alle Blöcke eines Fotos haben nur ein paar tiefe Frequenzen.
    // Gerechnet wird bis zur letzten davon, und Punkt x und n−1−x teilen sich
    // die Summen: gerade u zählen bei beiden gleich, ungerade mit anderem
    // Vorzeichen. Alle n³ Produkte auszurechnen dauerte am Board bei einem
    // Bild mit 500×333 Punkten 0,6 s.
    let cos = cos_tabelle(n);
    let haelften = |f: &[f32; 8], letzte: usize, x: usize| {
        let (c, mut gerade, mut ungerade) = (&cos[x], 0.0, 0.0);
        for (f, c) in f.chunks_exact(2).zip(c.chunks_exact(2)).take(letzte / 2 + 1) {
            gerade += f[0] * c[0];
            ungerade += f[1] * c[1];
        }
        ((gerade + ungerade) / 2.0, (gerade - ungerade) / 2.0)
    };
    // je Frequenzzeile v die n Punkte, spaltenweise abgelegt
    let (mut t, mut unten) = ([[0f32; 8]; 8], 0);
    for v in 0..n {
        let z = &k[v * 8..][..n];
        let Some(letzte) = z.iter().rposition(|&k| k != 0) else { continue };
        unten = v;
        let mut f = [0f32; 8];
        for (f, &k) in f.iter_mut().zip(&z[..=letzte]) {
            *f = k as f32;
        }
        if letzte == 0 {
            let s = f[0] * cos[0][0] / 2.0;
            t[..n].iter_mut().for_each(|t| t[v] = s);
            continue;
        }
        for x in 0..n / 2 {
            (t[x][v], t[n - 1 - x][v]) = haelften(&f, letzte, x);
        }
    }
    for x in 0..n {
        for y in 0..n / 2 {
            let (o, u) = haelften(&t[x], unten, y);
            (out[y * n + x], out[(n - 1 - y) * n + x]) = (runden_u8(o + 128.0), runden_u8(u + 128.0));
        }
    }
}

/// Ein Baseline-Block der Komponente `k` an Blockstelle (`bx`, `by`):
/// Huffman, dequantisieren, IDCT auf n×n, in die Ebene schreiben.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn baseline_block(b: &mut JBits, k: &mut Komp, dc: &JHuff, ac: &JHuff, q: &[i32; 64], n: usize, bx: usize, by: usize) -> Result<(), Fehler> {
    let mut koeff = [0i32; 64];
    let t = u32::from(b.huff(dc)?);
    // DC-Klasse höchstens 16 (kaputte Tabelle)
    if t > 16 {
        return Err(Fehler::Format);
    }
    let diff = JBits::erweitern(b.bits(t), t);
    k.pred = k.pred.wrapping_add(diff);
    koeff[0] = k.pred.wrapping_mul(q[0]);
    let mut i = 1;
    while i < 64 {
        let rs = b.huff(ac)?;
        let (r, t) = (usize::from(rs >> 4), u32::from(rs & 15));
        if t == 0 {
            if r == 15 {
                i += 16;
                continue;
            }
            break;
        }
        i += r;
        if i > 63 {
            break;
        }
        let z = ZIGZAG[i];
        let v = JBits::erweitern(b.bits(t), t);
        // nur die gebrauchten Frequenzen dequantisieren
        if z / 8 < n && z % 8 < n {
            koeff[z] = v.wrapping_mul(q[z]);
        }
        i += 1;
    }
    let mut blk = [0u8; 64];
    idct_n(&koeff, n, &mut blk);
    let (x0, y0) = (bx * n, by * n);
    for yy in 0..n {
        let a = (y0 + yy) * k.breite + x0;
        if let Some(z) = k.ebene.get_mut(a..a + n) {
            z.copy_from_slice(&blk[yy * n..yy * n + n]);
        }
    }
    Ok(())
}

struct Komp {
    id: u8,
    h: u32,
    v: u32,
    q: usize,
    dc: usize,
    ac: usize,
    pred: i32,
    ebene: Vec<u8>,
    breite: usize,
    /// Progressiv: je Block die Koeffizienten ≠ 0 (Bit = natürlicher Index)
    /// und die behaltenen n×n Werte (nicht dequantisiert), diese je
    /// Blockreihe für sich: Am Stück braucht ein Foto bis zu 1 MB
    masken: Vec<u64>,
    werte: Vec<Vec<i16>>,
    /// Blöcke je Zeile (mit MCU-Auffüllung)
    bw_voll: usize,
}

/// Ein Block eines progressiven Scans: vollständig wird nur festgehalten,
/// ob ein Koeffizient ≠ 0 ist (nötig, um den Bitstrom zu lesen); Werte nur
/// für die n×n tiefsten Frequenzen, die das verkleinerte Bild braucht.
struct Block<'b> {
    maske: &'b mut u64,
    werte: &'b mut [i16],
    n: usize,
}

impl Block<'_> {
    #[inline]
    fn platz(&self, z: usize) -> Option<usize> {
        let (r, c) = (z / 8, z % 8);
        (r < self.n && c < self.n).then_some(r * self.n + c)
    }
    #[inline]
    fn nicht_null(&self, z: usize) -> bool {
        *self.maske >> z & 1 != 0
    }
    fn setzen(&mut self, z: usize, v: i32) {
        if v != 0 {
            *self.maske |= 1 << z;
        } else {
            *self.maske &= !(1 << z);
        }
        if let Some(i) = self.platz(z) {
            self.werte[i] = v as i16;
        }
    }
    fn wert(&self, z: usize) -> i32 {
        self.platz(z).map_or(0, |i| i32::from(self.werte[i]))
    }
}

/// Ergebnis: Bild, Originalmasse, Faktor (1, 2, 4, 8, 16, 32).
type JpegErgebnis = (Rgba, (u32, u32), u32);

fn jpeg(d: &[u8]) -> Result<Rgba, Fehler> {
    let mut s = Strom::speicher(d);
    // libimg: Rohbild ohne EXIF-Drehung, volle Grösse
    jpeg_strom(&mut s, &|w, h, _, _| (w <= 16384 && h <= 16384).then_some((1, u64::MAX)), false, None).map(|(b, _, _)| b)
}

/// Wählt den Verkleinerungsfaktor: (Breite, Höhe, progressiv, Blöcke aller
/// Komponenten) → 1, 2, 4, 8, 16, 32 und wie viele Bytes dann noch frei sind (für
/// ein JPEG, das jede Farbe für sich speichert) oder None (zu gross).
type TeilerWahl<'t> = &'t dyn Fn(u32, u32, bool, u64) -> Option<(u32, u64)>;

/// Nimmt die Zeilen eines Bilds der Reihe nach ab: (Zeile, 0xFFRRGGBB).
pub type Abnehmer<'a> = &'a mut dyn FnMut(u32, &[u32]);

/// Rechnet die Ebenen in RGB um, sobald die Zeilen da sind, und legt sie ab:
/// bei `ziel` oder nach der EXIF-Ausrichtung `o` gedreht in `px`.
struct JpegAusgabe<'a> {
    u: Umrechnung,
    ziel: Option<Abnehmer<'a>>,
    px: Vec<u32>,
    masse: (u32, u32),
    o: u16,
    naechste: usize,
    zeile: Vec<u32>,
    /// Über 1/8 hinaus: Mittel aus den Zeilen, seine Zeile und sein Faktor
    m: Mittel,
    klein: Vec<u32>,
    grob: u32,
}

impl<'a> JpegAusgabe<'a> {
    fn neu(komp: &[Komp], (w, h): (u32, u32), f: u32, adobe: Option<u8>, o: u16, ziel: Option<Abnehmer<'a>>) -> JpegAusgabe<'a> {
        let grob = f.div_ceil(8);
        let (w, h) = (w.div_ceil(f.min(8)), h.div_ceil(f.min(8)));
        let masse = (w.div_ceil(grob), h.div_ceil(grob));
        let px = vec![0u32; if ziel.is_some() { 0 } else { (masse.0 * masse.1) as usize }];
        let zeile = |b: u32| vec![0; b as usize];
        JpegAusgabe { u: Umrechnung::neu(komp, w, h, adobe), ziel, px, masse, o, naechste: 0, zeile: zeile(w), m: Mittel::neu(w, h, grob, false), klein: zeile(masse.0), grob }
    }

    /// Alle Zeilen, deren Stützstellen da sind: Von jeder Komponente gibt es
    /// `reihen` · v Blockreihen zu `n` Zeilen.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn bis(&mut self, komp: &[Komp], reihen: u32, n: usize) {
        let (w, h) = (self.masse.0 as usize, self.masse.1 as usize);
        while self.naechste < self.m.h as usize && (0..komp.len()).all(|ki| self.u.braucht(ki, self.naechste) < (reihen * komp[ki].v) as usize * n) {
            let mut y = self.naechste;
            self.naechste += 1;
            self.u.zeile(komp, y, &mut self.zeile);
            let mut zeile = &self.zeile;
            if self.grob > 1 {
                if !self.m.zeile_in(&mut self.klein, y as u32, zeile) {
                    continue;
                }
                (y, zeile) = (y / self.grob as usize, &self.klein);
            }
            if let Some(ziel) = &mut self.ziel {
                ziel(y as u32, zeile);
            } else if self.o <= 1 {
                self.px[y * w..][..w].copy_from_slice(zeile);
            } else {
                let zw = if self.o >= 5 { h } else { w };
                for (x, c) in zeile.iter().enumerate() {
                    let (zx, zy) = gedreht(x, y, w, h, self.o);
                    self.px[zy * zw + zx] = *c;
                }
            }
        }
    }

    fn fertig(self) -> Rgba {
        let (w, h) = if self.o >= 5 { (self.masse.1, self.masse.0) } else { self.masse };
        Rgba { w, h, px: self.px, delay: 0 }
    }
}

/// JPEG in voller Grösse, gleich gerastert nach RGB565, in `ziel` mit `w`
/// Punkten je Zeile (so breit muss das Bild sein). Der Dekoder hält nur zwei
/// Blockreihen: Ein Bild so gross wie das Display (1280 × 720) braucht rund
/// 60 KB statt 5 MB. Nur gewöhnliche JPEG (Baseline, verschachtelt), sonst
/// `ZuGross`. Mit der JPEG-Einheit (H5) viel
/// schneller, wenn der Speicher dafür reicht ([`crate::jpegraster`]).
pub fn jpeg_gerastert(d: &[u8], w: usize, ziel: &mut [u16]) -> Result<(), Fehler> {
    if JPEG_HW_RASTER.get().is_some_and(|hw| kern::geschuetzt(|| hw(d, w, ziel))) {
        return Ok(());
    }
    let aus: Abnehmer = &mut |y, zeile| {
        for (x, (p, q)) in ziel[y as usize * w..].iter_mut().zip(zeile).enumerate() {
            *p = kern::glas::raster565((q >> 16 & 255) as i32, (q >> 8 & 255) as i32, (q & 255) as i32, x as i32, y as i32);
        }
    };
    jpeg_strom(&mut Strom::speicher(d), &|_, _, progressiv, _| (!progressiv).then_some((1, 0)), false, Some(aus)).map(|_| ())
}

/// JPEG (Baseline und progressiv) aus `s`. Mit dem Faktor von `teiler`
/// rechnet die IDCT gleich auf 8/Faktor Bildpunkte je Block; der Speicher
/// wächst nur mit dem verkleinerten Bild. `drehen`: EXIF-Ausrichtung
/// anwenden (beim Umrechnen in RGB, ohne zweiten Puffer). Mit `ziel` gehen
/// die Zeilen dorthin, und das Bild im Ergebnis ist leer.
// (Was rechnet, sind eigene, schnelle Funktionen)
fn jpeg_strom(s: &mut Strom, teiler: TeilerWahl, drehen: bool, mut ziel: Option<Abnehmer>) -> Result<JpegErgebnis, Fehler> {
    if s.byte() != Some(0xFF) || s.byte() != Some(0xD8) {
        return Err(Fehler::Format);
    }
    let mut q = [[0i32; 64]; 4];
    let mut dc: [JHuff; 4] = Default::default();
    let mut ac: [JHuff; 4] = Default::default();
    let mut komp: Vec<Komp> = Vec::new();
    let (mut w, mut h, mut restart) = (0u32, 0u32, 0u32);
    // Farbumwandlung laut Adobe-Marker (0: RGB bzw. CMYK, 1: YCbCr, 2: YCCK)
    let mut adobe: Option<u8> = None;
    let mut ausrichtung = 1u16;
    let mut progressiv = false;
    let mut f = 1u32;
    let mut n = 8usize;
    let (mut frei, mut alle_bloecke) = (0u64, 0u64);
    let mut koeff_bereit = false;
    // Z21: Zahl der Scans (progressiv höchstens MAX_SCANS)
    let mut scans = 0u32;
    // Z21: Baseline in mehreren Scans (je Komponente einer): Ebenen angelegt,
    // welche Komponenten schon dekodiert sind
    let mut ebenen_bereit = false;
    let mut komp_fertig: Vec<bool> = Vec::new();
    loop {
        // Marker: FF (Füllbytes FF) m
        let Some(b) = s.byte() else {
            // Z21: progressiv ohne Ende (abgeschnitten): zeigen, was da ist
            if (progressiv && koeff_bereit) || (!progressiv && ebenen_bereit) {
                break;
            }
            return Err(Fehler::Format);
        };
        if b != 0xFF {
            return Err(Fehler::Format);
        }
        let mut m = s.byte().ok_or(Fehler::Format)?;
        while m == 0xFF {
            m = s.byte().ok_or(Fehler::Format)?;
        }
        if m == 0xD9 {
            break;
        }
        if m == 0x01 || (0xD0..=0xD7).contains(&m) {
            continue;
        }
        let len = usize::from(u16::from_be_bytes([s.byte().ok_or(Fehler::Format)?, s.byte().ok_or(Fehler::Format)?]));
        if len < 2 {
            return Err(Fehler::Format);
        }
        let len = len - 2;
        // unwichtige Segmente (APPn ausser EXIF/Adobe, Kommentare) überspringen
        if matches!(m, 0xE0 | 0xE2..=0xED | 0xEF | 0xFE) {
            s.ueberspringen(len as u64)?;
            continue;
        }
        let seg = s.nehmen(len)?;
        let byte = |i: usize| seg.get(i).copied().ok_or(Fehler::Format);
        match m {
            0xDB => {
                let mut i = 0;
                while i < seg.len() {
                    let (p, t) = (seg[i] >> 4, usize::from(seg[i] & 3));
                    i += 1;
                    for z in ZIGZAG {
                        q[t][z] = if p == 0 {
                            i32::from(byte(i)?)
                        } else {
                            i32::from(u16::from_be_bytes([byte(i)?, byte(i + 1)?]))
                        };
                        i += if p == 0 { 1 } else { 2 };
                    }
                }
            }
            0xC0..=0xC2 => {
                // Z21: nur ein Bildkopf – ein zweiter umging die Grössenprüfung
                // (`masse` liest den ersten) und liess progressive Daten zu
                // einem anderen Kopf passen (Indexfehler)
                if !komp.is_empty() {
                    return Err(Fehler::Format);
                }
                if byte(0)? != 8 {
                    return Err(Fehler::NichtUnterstuetzt);
                }
                progressiv = m == 0xC2;
                h = u32::from(u16::from_be_bytes([byte(1)?, byte(2)?]));
                w = u32::from(u16::from_be_bytes([byte(3)?, byte(4)?]));
                komp.clear();
                for i in 0..usize::from(byte(5)?) {
                    let (id, hv, qt) = (byte(6 + 3 * i)?, byte(7 + 3 * i)?, byte(8 + 3 * i)?);
                    komp.push(Komp {
                        id,
                        h: u32::from(hv >> 4).clamp(1, 4),
                        v: u32::from(hv & 15).clamp(1, 4),
                        q: usize::from(qt & 3),
                        dc: 0,
                        ac: 0,
                        pred: 0,
                        ebene: Vec::new(),
                        breite: 0,
                        masken: Vec::new(),
                        werte: Vec::new(),
                        bw_voll: 0,
                    });
                }
                if w == 0 || h == 0 || komp.is_empty() || komp.len() > 4 {
                    return Err(Fehler::Format);
                }
                let hmax = komp.iter().map(|k| k.h).max().unwrap_or(1);
                let vmax = komp.iter().map(|k| k.v).max().unwrap_or(1);
                let (mx, my) = (u64::from(w.div_ceil(8 * hmax)), u64::from(h.div_ceil(8 * vmax)));
                alle_bloecke = komp.iter().map(|k| mx * u64::from(k.h) * my * u64::from(k.v)).sum();
                (f, frei) = teiler(w, h, progressiv, alle_bloecke).ok_or(Fehler::ZuGross)?;
                if !matches!(f, 1 | 2 | 4 | 8 | 16 | 32) {
                    return Err(Fehler::NichtUnterstuetzt);
                }
                n = 8 / f.min(8) as usize;
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(Fehler::NichtUnterstuetzt),
            0xC4 => {
                let mut i = 0;
                while i < seg.len() {
                    let (klasse, id) = (seg[i] >> 4, usize::from(seg[i] & 3));
                    let mut anz = [0u8; 16];
                    anz.copy_from_slice(seg.get(i + 1..i + 17).ok_or(Fehler::Format)?);
                    let zahl: usize = anz.iter().map(|&c| usize::from(c)).sum();
                    let werte = seg.get(i + 17..i + 17 + zahl).ok_or(Fehler::Format)?.to_vec();
                    let t = JHuff::neu(&anz, werte);
                    if klasse == 0 {
                        dc[id] = t;
                    } else {
                        ac[id] = t;
                    }
                    i += 17 + zahl;
                }
            }
            0xDD => restart = u32::from(u16::from_be_bytes([byte(0)?, byte(1)?])),
            0xEE => {
                if seg.len() >= 12 && seg.starts_with(b"Adobe") {
                    adobe = Some(seg[11]);
                }
            }
            0xE1 => ausrichtung = exif_ausrichtung(&seg).unwrap_or(ausrichtung),
            0xDA => {
                if w == 0 || h == 0 || komp.is_empty() || w > 65535 || h > 65535 {
                    return Err(Fehler::Format);
                }
                // Z21: jeder Scan besucht alle Blöcke – 100 000 leere Scans
                // in 1 MB liefen Stunden; danach gilt, was da ist
                scans += 1;
                if progressiv && koeff_bereit && scans > MAX_SCANS {
                    break;
                }
                let zahl = usize::from(byte(0)?);
                let mut im_scan = Vec::new();
                for i in 0..zahl {
                    let (id, t) = (byte(1 + 2 * i)?, byte(2 + 2 * i)?);
                    if let Some(ki) = komp.iter().position(|k| k.id == id) {
                        komp[ki].dc = usize::from(t >> 4 & 3);
                        komp[ki].ac = usize::from(t & 3);
                        im_scan.push(ki);
                    }
                }
                let hmax = komp.iter().map(|k| k.h).max().unwrap_or(1);
                let vmax = komp.iter().map(|k| k.v).max().unwrap_or(1);
                let (mx, my) = (w.div_ceil(8 * hmax), h.div_ceil(8 * vmax));
                if progressiv {
                    let p = 1 + 2 * zahl;
                    let (ss, se) = (usize::from(byte(p)?), usize::from(byte(p + 1)?));
                    let a = byte(p + 2)?;
                    let (ah, al) = (u32::from(a >> 4), u32::from(a & 15));
                    if ss > se || se > 63 || (ss == 0 && se != 0) || (ss > 0 && im_scan.len() != 1) || al > 13 {
                        return Err(Fehler::Format);
                    }
                    if !koeff_bereit {
                        for k in komp.iter_mut() {
                            k.bw_voll = (mx * k.h) as usize;
                            let reihen = (my * k.v) as usize;
                            k.masken = vec![0u64; if n > 1 { k.bw_voll * reihen } else { 0 }];
                            k.werte = (0..reihen).map(|_| vec![0i16; k.bw_voll * n * n]).collect();
                        }
                        koeff_bereit = true;
                    }
                    for k in komp.iter_mut() {
                        k.pred = 0;
                    }
                    let mut b = JBits::neu(s);
                    // Um 1/8 verkleinert zählt nur der erste Koeffizient
                    if n == 1 && ss > 0 {
                        b.zum_marker();
                        continue;
                    }
                    let mut ohne = 0;
                    let mut eobrun = 0u32;
                    let scan = ScanProg { ss, se, ah, al };
                    if im_scan.len() == 1 {
                        // nicht verschachtelt: Blöcke der Komponente zeilenweise
                        let ki = im_scan[0];
                        let k = &komp[ki];
                        let bw = ((w * k.h).div_ceil(hmax)).div_ceil(8) as usize;
                        let bh = ((h * k.v).div_ceil(vmax)).div_ceil(8) as usize;
                        let mut zaehler = 0u32;
                        for by in 0..bh {
                            for bx in 0..bw {
                                if restart > 0 && zaehler > 0 && zaehler % restart == 0 {
                                    b.neu_ausrichten();
                                    komp[ki].pred = 0;
                                    eobrun = 0;
                                }
                                zaehler += 1;
                                let k = &mut komp[ki];
                                let mut blk = Block { maske: k.masken.get_mut(by * k.bw_voll + bx).unwrap_or(&mut ohne), werte: &mut k.werte[by][bx * n * n..(bx + 1) * n * n], n };
                                prog_block(&mut b, &mut blk, &scan, &dc[k.dc], &ac[k.ac], &mut k.pred, &mut eobrun)?;
                            }
                        }
                    } else {
                        // verschachtelt (nur DC-Scans): MCU-Reihenfolge
                        let mut zaehler = 0u32;
                        for my_i in 0..my {
                            for mx_i in 0..mx {
                                if restart > 0 && zaehler > 0 && zaehler % restart == 0 {
                                    b.neu_ausrichten();
                                    for k in komp.iter_mut() {
                                        k.pred = 0;
                                    }
                                }
                                zaehler += 1;
                                for &ki in &im_scan {
                                    let k = &mut komp[ki];
                                    for by in 0..k.v {
                                        for bx in 0..k.h {
                                            let (x, y) = ((mx_i * k.h + bx) as usize, (my_i * k.v + by) as usize);
                                            let mut blk = Block { maske: k.masken.get_mut(y * k.bw_voll + x).unwrap_or(&mut ohne), werte: &mut k.werte[y][x * n * n..(x + 1) * n * n], n };
                                            prog_block(&mut b, &mut blk, &scan, &dc[k.dc], &ac[0], &mut k.pred, &mut eobrun)?;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    b.zum_marker();
                    continue;
                }
                // Baseline: Block für Block dekodieren und gleich verkleinert
                // in die Ebenen schreiben. Z21: nur die Komponenten dieses
                // Scans – ein Scan mit einer Komponente ist nicht verschachtelt
                // (eigenes Blockraster, z. B. Graustufen mit Abtastung 2×2),
                // weitere Komponenten folgen in eigenen Scans. Sind alle in
                // einem, genügt ein Ring aus zwei Blockreihen
                let ring = im_scan.len() == komp.len() && im_scan.len() > 1;
                if !ebenen_bereit {
                    while !ring && alle_bloecke * (n * n) as u64 > frei {
                        if f >= 8 {
                            return Err(Fehler::ZuGross);
                        }
                        (f, n) = (f * 2, n / 2);
                    }
                    for k in komp.iter_mut() {
                        k.breite = (mx * k.h) as usize * n;
                        k.ebene = vec![0; k.breite * (if ring { 2 } else { my } * k.v) as usize * n];
                    }
                    komp_fertig = vec![false; komp.len()];
                    ebenen_bereit = true;
                }
                if im_scan.is_empty() {
                    return Err(Fehler::Format);
                }
                for &ki in &im_scan {
                    komp[ki].pred = 0;
                }
                let mut b = JBits::neu(s);
                let mut zaehler = 0u32;
                if im_scan.len() == 1 {
                    let ki = im_scan[0];
                    let k = &mut komp[ki];
                    let bw = (w * k.h).div_ceil(hmax).div_ceil(8) as usize;
                    let bh = (h * k.v).div_ceil(vmax).div_ceil(8) as usize;
                    let (tdc, tac, tq) = (&dc[k.dc], &ac[k.ac], &q[k.q]);
                    for by in 0..bh {
                        for bx in 0..bw {
                            if restart > 0 && zaehler > 0 && zaehler % restart == 0 {
                                b.neu_ausrichten();
                                k.pred = 0;
                            }
                            zaehler += 1;
                            baseline_block(&mut b, k, tdc, tac, tq, n, bx, by)?;
                        }
                    }
                } else {
                    let mut aus = ring.then(|| JpegAusgabe::neu(&komp, (w, h), f, adobe, if drehen { ausrichtung } else { 1 }, ziel.take()));
                    for my_i in 0..my {
                        for mx_i in 0..mx {
                            if restart > 0 && zaehler > 0 && zaehler % restart == 0 {
                                b.neu_ausrichten();
                                for &ki in &im_scan {
                                    komp[ki].pred = 0;
                                }
                            }
                            zaehler += 1;
                            for &ki in &im_scan {
                                let k = &mut komp[ki];
                                let (tdc, tac, tq) = (&dc[k.dc], &ac[k.ac], &q[k.q]);
                                for by in 0..k.v {
                                    for bx in 0..k.h {
                                        let (x, y) = ((mx_i * k.h + bx) as usize, ((if ring { my_i % 2 } else { my_i }) * k.v + by) as usize);
                                        baseline_block(&mut b, k, tdc, tac, tq, n, x, y)?;
                                    }
                                }
                            }
                        }
                        if let Some(aus) = &mut aus {
                            aus.bis(&komp, my_i + 1, n);
                        }
                    }
                    if let Some(aus) = aus {
                        return Ok((aus.fertig(), (w, h), f));
                    }
                }
                for &ki in &im_scan {
                    komp_fertig[ki] = true;
                }
                if komp_fertig.iter().all(|&f| f) {
                    break;
                }
                b.zum_marker();
                continue;
            }
            _ => {}
        }
    }
    if !(if progressiv { koeff_bereit } else { ebenen_bereit }) {
        return Err(Fehler::Format);
    }
    let vmax = komp.iter().map(|k| k.v).max().unwrap_or(1);
    let my = h.div_ceil(8 * vmax);
    let mut aus = JpegAusgabe::neu(&komp, (w, h), f, adobe, if drehen { ausrichtung } else { 1 }, ziel.take());
    if !progressiv {
        // (Z21: fehlen weitere Scans, zeigen, was da ist)
        aus.bis(&komp, my, n);
        return Ok((aus.fertig(), (w, h), f));
    }
    // Progressiv: dequantisieren, IDCT, in einen Ring aus zwei Blockreihen
    for k in komp.iter_mut() {
        k.masken = Vec::new();
        k.breite = k.bw_voll * n;
        k.ebene = vec![0; k.breite * 2 * k.v as usize * n];
    }
    for my_i in 0..my {
        for k in komp.iter_mut() {
            for by in 0..k.v {
                let werte = core::mem::take(&mut k.werte[(my_i * k.v + by) as usize]);
                prog_reihe(k, &werte, &q[k.q], (my_i % 2 * k.v + by) as usize * n, n);
            }
        }
        aus.bis(&komp, my_i + 1, n);
    }
    Ok((aus.fertig(), (w, h), f))
}

/// Eine Blockreihe eines progressiven JPEG: dequantisieren, IDCT, in die
/// Ebene ab Zeile `y0`.
#[cfg_attr(target_os = "espidf", optimize(speed))]
#[inline(never)]
fn prog_reihe(k: &mut Komp, werte: &[i16], q: &[i32; 64], y0: usize, n: usize) {
    let mut deq = [0i32; 64];
    let mut blk = [0u8; 64];
    for (bx, w) in werte.chunks_exact(n * n).enumerate() {
        for (r, w) in w.chunks_exact(n).enumerate() {
            for (c, &w) in w.iter().enumerate() {
                deq[r * 8 + c] = i32::from(w).wrapping_mul(q[r * 8 + c]);
            }
        }
        idct_n(&deq, n, &mut blk);
        for (yy, z) in blk.chunks_exact(n).take(n).enumerate() {
            k.ebene[(y0 + yy) * k.breite + bx * n..][..n].copy_from_slice(z);
        }
    }
}

/// Parameter eines progressiven Scans (Spektralauswahl Ss..Se,
/// schrittweise Näherung Ah/Al).
struct ScanProg {
    ss: usize,
    se: usize,
    ah: u32,
    al: u32,
}

/// Ein Block eines progressiven Scans (ITU T.81, G.1.2): DC erster Scan /
/// Verfeinerung, AC erster Scan (mit EOB-Läufen) / Verfeinerung.
/// Koeffizienten in natürlicher Reihenfolge, nicht dequantisiert.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn prog_block(b: &mut JBits, blk: &mut Block, s: &ScanProg, dc: &JHuff, ac: &JHuff, pred: &mut i32, eobrun: &mut u32) -> Result<(), Fehler> {
    if s.ss == 0 {
        if s.ah == 0 {
            let t = u32::from(b.huff(dc)?);
            if t > 16 {
                return Err(Fehler::Format);
            }
            let diff = JBits::erweitern(b.bits(t), t);
            *pred = pred.wrapping_add(diff);
            blk.setzen(0, pred.wrapping_mul(1 << s.al));
        } else if b.bit() != 0 {
            blk.setzen(0, blk.wert(0) | 1 << s.al);
        }
        return Ok(());
    }
    if s.ah == 0 {
        // AC, erster Scan
        if *eobrun > 0 {
            *eobrun -= 1;
            return Ok(());
        }
        let mut k = s.ss;
        while k <= s.se {
            let rs = b.huff(ac)?;
            let (r, t) = (u32::from(rs >> 4), u32::from(rs & 15));
            if t == 0 {
                if r < 15 {
                    *eobrun = (1 << r) - 1;
                    if r > 0 {
                        *eobrun += b.bits(r) as u32;
                    }
                    break;
                }
                k += 16;
            } else {
                k += r as usize;
                if k > 63 {
                    return Err(Fehler::Format);
                }
                blk.setzen(ZIGZAG[k], JBits::erweitern(b.bits(t), t).wrapping_mul(1 << s.al));
                k += 1;
            }
        }
        return Ok(());
    }
    // AC, Verfeinerung
    let p1 = 1i32 << s.al;
    let verfeinern = |b: &mut JBits, blk: &mut Block, z: usize| {
        if b.bit() != 0 {
            let c = blk.wert(z);
            if blk.platz(z).is_some() && c & p1 == 0 {
                blk.setzen(z, if c >= 0 { c + p1 } else { c - p1 });
            }
        }
    };
    let mut k = s.ss;
    if *eobrun == 0 {
        while k <= s.se {
            let rs = b.huff(ac)?;
            let (mut r, t) = (u32::from(rs >> 4), u32::from(rs & 15));
            let mut wert = 0i32;
            if t == 0 {
                if r < 15 {
                    *eobrun = 1 << r;
                    if r > 0 {
                        *eobrun += b.bits(r) as u32;
                    }
                    break;
                }
                // r = 15: 16 Nullen (übersprungen, Ungleiche verfeinert)
            } else {
                if t != 1 {
                    return Err(Fehler::Format);
                }
                wert = if b.bit() != 0 { p1 } else { -p1 };
            }
            while k <= s.se {
                let z = ZIGZAG[k];
                k += 1;
                if blk.nicht_null(z) {
                    verfeinern(b, blk, z);
                } else {
                    if r == 0 {
                        if wert != 0 {
                            blk.setzen(z, wert);
                        }
                        break;
                    }
                    r -= 1;
                }
            }
        }
    }
    if *eobrun > 0 {
        // Rest des Blocks: nur vorhandene Koeffizienten verfeinern
        while k <= s.se {
            let z = ZIGZAG[k];
            if blk.nicht_null(z) {
                verfeinern(b, blk, z);
            }
            k += 1;
        }
        *eobrun -= 1;
    }
    Ok(())
}

/// EXIF-Ausrichtung (Tag 0x0112) aus einem APP1-Segment: 1 = normal,
/// 3 = 180°, 6 = 90° im Uhrzeigersinn, 8 = 90° dagegen, 2/4/5/7 gespiegelt.
fn exif_ausrichtung(seg: &[u8]) -> Option<u16> {
    let t = Tiff::neu(seg)?;
    let v = t.u16(t.eintrag(t.u32(4)? as usize, 0x0112)? + 8)?;
    (1..=8).contains(&v).then_some(v)
}

/// Daten eines EXIF-Segments (Stellen zählen ab hier).
struct Tiff<'a> {
    d: &'a [u8],
    le: bool,
}

impl<'a> Tiff<'a> {
    fn neu(seg: &'a [u8]) -> Option<Tiff<'a>> {
        let d = seg.strip_prefix(b"Exif\0\0")?;
        let le = match d.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        Some(Tiff { d, le })
    }
    fn u16(&self, o: usize) -> Option<u16> {
        let b = self.d.get(o..o.checked_add(2)?)?;
        Some(if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    }
    fn u32(&self, o: usize) -> Option<u32> {
        let b = self.d.get(o..o.checked_add(4)?)?;
        Some(if self.le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    }
    /// Stelle des Eintrags `was` im Verzeichnis bei `ifd`.
    fn eintrag(&self, ifd: usize, was: u16) -> Option<usize> {
        let n = usize::from(self.u16(ifd)?).min(200);
        (0..n).map(|i| ifd + 2 + 12 * i).find(|&e| self.u16(e) == Some(was))
    }
}

/// Bild nach der EXIF-Ausrichtung `o` drehen (siehe [`jpeg_ausrichtung`]).
#[cfg_attr(target_os = "espidf", optimize(speed))]
pub fn drehen(b: Rgba, o: u16) -> Rgba {
    if !(2..=8).contains(&o) {
        return b;
    }
    let (w, h) = (b.w as usize, b.h as usize);
    let (nw, nh) = if o >= 5 { (h, w) } else { (w, h) };
    let mut px = vec![0u32; w * h];
    for (i, &p) in b.px.iter().enumerate().take(w * h) {
        let (x, y) = gedreht(i % w, i / w, w, h, o);
        px[y * nw + x] = p;
    }
    Rgba { w: nw as u32, h: nh as u32, px, ..b }
}

/// Zielpunkt eines Bildpunkts (x, y) eines w×h-Bildes nach der
/// EXIF-Ausrichtung `o` (2/4 spiegeln, 3 = 180°, 5/7 quer gespiegelt,
/// 6 = 90° im Uhrzeigersinn, 8 = 90° dagegen).
fn gedreht(x: usize, y: usize, w: usize, h: usize, o: u16) -> (usize, usize) {
    match o {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (h - 1 - y, x),
        7 => (h - 1 - y, w - 1 - x),
        8 => (y, w - 1 - x),
        _ => (x, y),
    }
}

/// Stützstellen und Gewicht einer unterabgetasteten Achse.
type Stelle = (usize, usize, f32);

/// Ebenen eines JPEG in RGB umrechnen. Unterabgetastete Komponenten
/// zentriert-bilinear wie libjpegs „fancy upsampling“;
/// Stützstellen und Gewichte je Spalte und Zeile einmal vorab (nicht je
/// Bildpunkt teilen).
struct Umrechnung {
    adobe_rgb: bool,
    mit_k: bool,
    /// leer: volle Auflösung
    spalten: Vec<Vec<Stelle>>,
    zeilen: Vec<Vec<Stelle>>,
    /// Zwischenzeilen: senkrecht gemischt, je Komponente auf Bildbreite
    gemischt: Vec<f32>,
    breit: [Vec<u8>; 4],
}

/// Zeile `y` einer Komponente. Ihre Ebene darf ein Ring sein.
fn reihe(k: &Komp, y: usize) -> &[u8] {
    let n = (k.ebene.len() / k.breite.max(1)).max(1);
    &k.ebene[y % n * k.breite..][..k.breite]
}

/// Waagrecht auf die Bildbreite gemischt
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn strecken(quelle: impl Iterator<Item = f32>, spalten: &[Stelle], gemischt: &mut Vec<f32>, aus: &mut Vec<u8>) {
    let braucht = spalten.last().map_or(0, |s| s.1 + 1);
    gemischt.clear();
    gemischt.extend(quelle.take(braucht));
    let g = &gemischt[..];
    aus.clear();
    aus.extend(spalten.iter().map(|&(x0, x1, ax)| (g[x0] * (1.0 - ax) + g[x1] * ax + 0.5) as u8));
}

impl Umrechnung {
    fn neu(komp: &[Komp], w: u32, h: u32, adobe: Option<u8>) -> Umrechnung {
        let hmax = komp.iter().map(|k| k.h).max().unwrap_or(1);
        let vmax = komp.iter().map(|k| k.v).max().unwrap_or(1);
        let achse = |aus: u32, f: u32, fmax: u32| -> Vec<Stelle> {
            let kn = (aus * f).div_ceil(fmax);
            (0..aus)
                .map(|i| {
                    let v = ((i as f32 + 0.5) * f as f32 / fmax as f32 - 0.5).clamp(0.0, kn as f32 - 1.0);
                    let i0 = v as usize;
                    (i0, (i0 + 1).min(kn as usize - 1), v - i0 as f32)
                })
                .collect()
        };
        Umrechnung {
            adobe_rgb: adobe == Some(0),
            // Z21: vier Komponenten – CMYK (Adobe 0) bzw. YCCK (Adobe 2), von
            // Adobe invertiert gespeichert; K wurde vorher übergangen (falsche
            // Farben). Ohne Marker bleibt die vierte Komponente unbeachtet
            // (wie libjpeg/stb).
            mit_k: komp.len() == 4 && matches!(adobe, Some(0 | 2)),
            spalten: komp.iter().map(|k| if k.h == hmax { Vec::new() } else { achse(w, k.h, hmax) }).collect(),
            zeilen: komp.iter().map(|k| if k.v == vmax { Vec::new() } else { achse(h, k.v, vmax) }).collect(),
            gemischt: Vec::new(),
            breit: Default::default(),
        }
    }

    /// Letzte Zeile der Komponente `ki`, die die Bildzeile `y` braucht.
    fn braucht(&self, ki: usize, y: usize) -> usize {
        self.zeilen[ki].get(y).map_or(y, |z| z.1)
    }

    /// Bildzeile `y` (0xFFRRGGBB). Die Ebenen dürfen Ringe sein: Es zählt die
    /// Zeile modulo ihrer Höhe.
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn zeile(&mut self, komp: &[Komp], y: usize, aus: &mut [u32]) {
        // K352: erst jede Komponente auf Bildbreite bringen (senkrecht, dann
        // waagrecht gemischt), dann die Farben. Beides je Punkt zugleich zu
        // rechnen dauerte am Board ein Mehrfaches.
        let b = aus.len();
        let ebenen = if komp.len() < 3 { 1 } else { 3 + usize::from(self.mit_k) };
        for (ki, k) in komp.iter().enumerate().take(ebenen) {
            let spalten = &self.spalten[ki];
            let Some(&(y0, y1, ay)) = self.zeilen[ki].get(y) else {
                if !spalten.is_empty() {
                    strecken(reihe(k, y).iter().map(|&p| f32::from(p)), spalten, &mut self.gemischt, &mut self.breit[ki]);
                }
                continue;
            };
            let zwei = reihe(k, y0).iter().zip(reihe(k, y1)).map(|(&o, &u)| f32::from(o) * (1.0 - ay) + f32::from(u) * ay);
            if spalten.is_empty() {
                self.breit[ki].clear();
                self.breit[ki].extend(zwei.take(b).map(|v| (v + 0.5) as u8));
            } else {
                strecken(zwei, spalten, &mut self.gemischt, &mut self.breit[ki]);
            }
        }
        let zeile = |ki: usize| {
            let direkt = self.spalten[ki].is_empty() && self.zeilen[ki].is_empty();
            if direkt { &reihe(&komp[ki], y)[..b] } else { &self.breit[ki][..b] }
        };
        let z0 = zeile(0);
        if komp.len() < 3 {
            for (c, &g) in aus.iter_mut().zip(z0) {
                *c = argb(255, g.into(), g.into(), g.into());
            }
            return;
        }
        let farbig = z0.iter().zip(zeile(1)).zip(zeile(2)).map(|((&yy, &cb), &cr)| {
            if self.adobe_rgb {
                return (u32::from(yy), u32::from(cb), u32::from(cr));
            }
            let (yy, cb, cr) = (f32::from(yy), f32::from(cb) - 128.0, f32::from(cr) - 128.0);
            let r = u32::from(runden_u8(yy + 1.402 * cr));
            let g = u32::from(runden_u8(yy - 0.344_136 * cb - 0.714_136 * cr));
            let bl = u32::from(runden_u8(yy + 1.772 * cb));
            (r, g, bl)
        });
        if !self.mit_k {
            aus.iter_mut().zip(farbig).for_each(|(c, (r, g, bl))| *c = argb(255, r, g, bl));
            return;
        }
        for ((c, (r, g, bl)), &k) in aus.iter_mut().zip(farbig).zip(zeile(3)) {
            let k = u32::from(k);
            // CMYK: gespeichert ist 255−C usw.; YCCK: Umwandlung ergibt C, M, Y
            let (r, g, bl) = if self.adobe_rgb { (r, g, bl) } else { (255 - r, 255 - g, 255 - bl) };
            *c = argb(255, (r * k + 127) / 255, (g * k + 127) / 255, (bl * k + 127) / 255);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die IDCT nach der Formel, alle n³ Produkte
    fn nach_formel(k: &[i32; 64], n: usize) -> Vec<f64> {
        let c = |u: usize| if u == 0 { 0.5f64.sqrt() } else { 1.0 };
        let cos = |x: usize, u: usize| ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / (2 * n) as f64).cos();
        let punkt = |x: usize, y: usize| -> f64 {
            let teil = |v: usize| (0..n).map(|u| c(u) * f64::from(k[v * 8 + u]) * cos(x, u)).sum::<f64>();
            (0..n).map(|v| c(v) * teil(v) * cos(y, v)).sum::<f64>() / 4.0
        };
        (0..n * n).map(|i| (punkt(i % n, i / n) + 128.0).clamp(0.0, 255.0)).collect()
    }

    /// K352: Die kurze Rechnung ergibt dasselbe Bild, bei jeder Grösse und
    /// gleich, wie viele Frequenzen ein Block hat.
    #[test]
    fn idct_wie_nach_formel() {
        let mut z = 1u32;
        let mut zufall = |n: u32| {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (z >> 8) % n
        };
        for runde in 0..4000 {
            let mut k = [0i32; 64];
            k[0] = zufall(2000) as i32 - 1000;
            for _ in 0..[0, 1, 3, 8, 40][runde % 5] {
                k[zufall(if runde % 2 == 0 { 64 } else { 12 }) as usize] = zufall(400) as i32 - 200;
            }
            for n in [1, 2, 4, 8] {
                let mut aus = [0u8; 64];
                idct_n(&k, n, &mut aus);
                for (i, (&a, s)) in aus.iter().zip(nach_formel(&k, n)).enumerate() {
                    // genau auf der Mitte darf es auf beide Seiten runden
                    assert!((f64::from(a) - s).abs() < 0.501, "Runde {runde}, n {n}, Punkt {i}: {a} statt {s}");
                }
            }
        }
    }
}
