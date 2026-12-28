//! Bildschirmfoto (P6, Auftrag 12.3): `@screenshot` – ausgelöst über das
//! Startmenü oder einen langen Druck auf die Uhr der Taskleiste. Wartet,
//! bis Menü/Kontextmenü weg sind, nimmt den ganzen Bildschirm auf und
//! speichert ihn als PNG unter `/sd0/1/Screenshots` (ohne SD-Karte:
//! `/rd/1/Screenshots`). Die Datei wird zur Kontrolle wieder gelesen und
//! dekodiert; danach meldet ein Dialog den Pfad. Das Foto hat die volle
//! Auflösung des Displays; ausser dem Bild (RGB565) liegt nichts davon ganz
//! im Speicher.

use crate::shell::melden;
use kern::grafik::{Puffer, von565};
use kern::sprache::t;
use kern::{datei, sys};
use miniz_oxide::deflate::{core::CompressorOxide, stream::deflate};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use kolibri::dekoder::{Strom, png_zeilen};

/// Zielordner: SD-Karte, wenn eingehängt, sonst intern.
pub fn ordner() -> &'static str {
    if datei::einhaengungen().iter().any(|(p, _)| p == "sd0/1") { "/sd0/1/Screenshots" } else { "/rd/1/Screenshots" }
}

/// Dateiname aus der Ortszeit: `ESP32-OS_2026-11-22_01-23-45.png`.
pub fn dateiname() -> String {
    let l = kern::zeit::lokal(kern::zeit::unix());
    let (y, m, d) = kern::zeit::datum_aus_tagen(l.div_euclid(86_400));
    let s = l.rem_euclid(86_400);
    format!("ESP32-OS_{y:04}-{m:02}-{d:02}_{:02}-{:02}-{:02}.png", s / 3600, s / 60 % 60, s % 60)
}

fn zielpfad() -> String {
    let o = ordner();
    let _ = datei::ordner_erstellen(o);
    let mut pfad = format!("{o}/{}", dateiname());
    let mut n = 2;
    while crate::dateimanager::art(&pfad).is_some() {
        pfad = format!("{o}/{}", dateiname().replace(".png", &format!("_{n}.png")));
        n += 1;
    }
    pfad
}

fn grosses_bild() -> bool {
    let g = sys::bildschirmgroesse();
    ((g >> 16) as usize + 1) * ((g & 0xFFFF) as usize + 1) > 640 * 360
}

fn bild565() -> Result<kern::grafik::Puffer, String> {
    let g = sys::bildschirmgroesse();
    let (w, h) = ((g >> 16) as usize + 1, (g & 0xFFFF) as usize + 1);
    let bytes = w.checked_mul(h).and_then(|n| n.checked_mul(2)).ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
    if sys::programm_speicher_groesster_block().is_some_and(|n| n < bytes.saturating_add(4096)) {
        return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
    }
    let frei = sys::programm_speicher_frei().unwrap_or(usize::MAX);
    let mut bild = kern::grafik::Puffer::versuche(w, h, 0, frei).ok_or_else(|| t("Not enough memory", "Zu wenig Speicher").to_string())?;
    if !sys::foto_in(&mut bild) {
        return Err(t("Screen size changed", "Bildschirmgrösse geändert").to_string());
    }
    Ok(bild)
}

struct PngDatei<'a> {
    pfad: &'a str,
    pos: u64,
    pruef: Vec<u8>,
}

impl PngDatei<'_> {
    fn schreiben(&mut self, daten: &[u8]) -> Result<(), String> {
        let (c, n) = if self.pos == 0 { datei::erstellen(self.pfad, daten) } else { datei::schreiben(self.pfad, self.pos, daten) };
        if c != datei::OK {
            return Err(format!("{}: {}", self.pfad, crate::dateimanager::fehlertext(c)));
        }
        if n as usize != daten.len() {
            return Err(format!("{}: {}", self.pfad, t("short write", "unvollständig geschrieben")));
        }
        self.pruef.resize(daten.len(), 0);
        let (c, n) = datei::lesen(self.pfad, self.pos, &mut self.pruef);
        if (c != datei::OK && c != datei::EOF) || n as usize != daten.len() || self.pruef != daten {
            return Err(format!("{}: {}", self.pfad, t("check failed", "Prüfung fehlgeschlagen")));
        }
        self.pos += daten.len() as u64;
        Ok(())
    }
}

fn png_block(
    ausgabe: &mut impl FnMut(&[u8]) -> Result<(), String>,
    art: &[u8; 4],
    daten: &[u8],
) -> Result<(), String> {
    let mut block = Vec::with_capacity(daten.len() + 12);
    block.extend_from_slice(&(daten.len() as u32).to_be_bytes());
    block.extend_from_slice(art);
    block.extend_from_slice(daten);
    block.extend_from_slice(&kolibri::kodierer::crc32(&block[4..]).to_be_bytes());
    ausgabe(&block)
}

struct PngPruefer<'a> {
    state: Box<InflateState>,
    erwartet: Box<dyn Iterator<Item = u8> + 'a>,
    ausgabe: Vec<u8>,
    fertig: bool,
}

impl PngPruefer<'_> {
    fn pruefen(&mut self, mut daten: &[u8]) -> Result<(), String> {
        loop {
            let r = inflate(&mut self.state, daten, &mut self.ausgabe, MZFlush::None);
            daten = &daten[r.bytes_consumed..];
            for &b in &self.ausgabe[..r.bytes_written] {
                if self.erwartet.next() != Some(b) {
                    return Err(t("PNG pixels differ", "PNG-Bildpunkte weichen ab").to_string());
                }
            }
            match r.status {
                Ok(MZStatus::StreamEnd) => {
                    if !daten.is_empty() {
                        return Err(t("Extra PNG data", "Überzählige PNG-Daten").to_string());
                    }
                    self.fertig = true;
                    return Ok(());
                }
                Ok(_) => {}
                Err(MZError::Buf) if daten.is_empty() => return Ok(()),
                Err(e) => return Err(format!("PNG inflate: {e:?}")),
            }
            if daten.is_empty() && r.bytes_written < self.ausgabe.len() {
                return Ok(());
            }
            if r.bytes_consumed == 0 && r.bytes_written == 0 {
                return Err(t("PNG decoder stalled", "PNG-Dekoder angehalten").to_string());
            }
        }
    }
}

const KOMPAKT_MAX_BYTES: usize = 512 * 1024;
const KOMPAKT_BLOCK_WORDS: usize = 16 * 1024;
const KODIER_RESERVE: usize = 512 * 1024;

enum NetzPixel {
    Streifen(Vec<kern::grafik::Puffer>),
    Kompakt(Vec<Vec<u16>>),
}

/// A consistent snapshot stored as screen-width strips or bounded pixel runs.
pub struct NetzAufnahme {
    breite: usize,
    hoehe: usize,
    pixel: NetzPixel,
}

/// Snapshot the current screen without saving it or consuming pending display updates.
pub fn netz_aufnahme() -> Result<NetzAufnahme, String> {
    let g = sys::bildschirmgroesse();
    let (w, h) = ((g >> 16) as usize + 1, (g & 0xFFFF) as usize + 1);
    let mut aufnahme = match netz_streifen(w, h) {
        Ok(Some(aufnahme)) => Ok(aufnahme),
        Ok(None) => netz_kompakt(w, h),
        Err(error) => Err(error),
    }?;
    let mass = kern::mass::display();
    aufnahme.breite = mass.kante(w as i32) as usize;
    aufnahme.hoehe = mass.kante(h as i32) as usize;
    Ok(aufnahme)
}

fn netz_streifen(w: usize, h: usize) -> Result<Option<NetzAufnahme>, String> {
    let mass = kern::mass::display();
    let bytes = mass.anzahl(w, h).and_then(|n| n.checked_mul(2))
        .and_then(|n| n.checked_add(KODIER_RESERVE))
        .ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
    if !sys::system_belegung_gesamt_moeglich(bytes) {
        return Ok(None);
    }
    let mut streifen = Vec::new();
    if streifen.try_reserve_exact(h.div_ceil(64)).is_err() { return Ok(None); }
    for y in (0..h).step_by(64) {
        let rows = (h - y).min(64);
        let size = mass.anzahl(w, rows).and_then(|n| n.checked_mul(2))
            .ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
        if !sys::system_belegung_moeglich(size) {
            return Ok(None);
        }
        let Some(bild) = kern::grafik::Puffer::versuche(w, rows, 0, usize::MAX) else { return Ok(None) };
        streifen.push(bild);
    }
    if !sys::foto_streifen(&mut streifen) {
        return Err(t("Screen size changed", "Bildschirmgrösse geändert").to_string());
    }
    Ok(Some(NetzAufnahme { breite: w, hoehe: h, pixel: NetzPixel::Streifen(streifen) }))
}

fn netz_kompakt(w: usize, h: usize) -> Result<NetzAufnahme, String> {
    let rows = h.min(16);
    let strip_bytes = kern::mass::display().anzahl(w, rows).and_then(|n| n.checked_mul(2))
        .ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
    let total = KOMPAKT_MAX_BYTES.checked_add(strip_bytes).and_then(|n| n.checked_add(KODIER_RESERVE))
        .ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
    if !sys::system_belegung_gesamt_moeglich(total)
        || !sys::system_belegung_moeglich((KOMPAKT_BLOCK_WORDS * 2).max(strip_bytes))
    {
        return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
    }
    let mut runs = Vec::new();
    let blocks = KOMPAKT_MAX_BYTES / (KOMPAKT_BLOCK_WORDS * 2);
    runs.try_reserve_exact(blocks).map_err(|_| t("Not enough memory", "Zu wenig Speicher").to_string())?;
    for _ in 0..blocks {
        if !sys::system_belegung_moeglich(KOMPAKT_BLOCK_WORDS * 2) {
            return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
        }
        let mut block = Vec::new();
        block.try_reserve_exact(KOMPAKT_BLOCK_WORDS)
            .map_err(|_| t("Not enough memory", "Zu wenig Speicher").to_string())?;
        block.resize(KOMPAKT_BLOCK_WORDS, 0);
        runs.push(block);
    }
    if !sys::system_belegung_moeglich(strip_bytes) {
        return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
    }
    let mut strip = kern::grafik::Puffer::versuche(w, rows, 0, usize::MAX)
        .ok_or_else(|| t("Not enough memory", "Zu wenig Speicher").to_string())?;
    if !sys::system_belegung_gesamt_moeglich(KODIER_RESERVE) {
        return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
    }
    let mut last = None;
    let mut count = 0u16;
    let mut words = 0usize;
    let captured = sys::foto_streifen_mit(&mut strip, h, |strip| {
        for &pixel in &strip.px[..strip.gw() * strip.gh()] {
            if last == Some(pixel) && count < u16::MAX {
                count += 1;
            } else {
                if let Some(value) = last {
                    if words + 2 > KOMPAKT_MAX_BYTES / 2 { return Err(()); }
                    let block = &mut runs[words / KOMPAKT_BLOCK_WORDS];
                    block[words % KOMPAKT_BLOCK_WORDS] = count;
                    block[words % KOMPAKT_BLOCK_WORDS + 1] = value;
                    words += 2;
                }
                last = Some(pixel);
                count = 1;
            }
        }
        Ok(())
    }).map_err(|()| t("Screenshot too complex for available memory", "Bildschirmfoto benötigt zu viel Speicher").to_string())?;
    if !captured { return Err(t("Screen size changed", "Bildschirmgrösse geändert").to_string()); }
    if let Some(value) = last {
        if words + 2 > KOMPAKT_MAX_BYTES / 2 {
            return Err(t("Screenshot too complex for available memory", "Bildschirmfoto benötigt zu viel Speicher").to_string());
        }
        let block = &mut runs[words / KOMPAKT_BLOCK_WORDS];
        block[words % KOMPAKT_BLOCK_WORDS] = count;
        block[words % KOMPAKT_BLOCK_WORDS + 1] = value;
        words += 2;
    }
    let used_blocks = words.div_ceil(KOMPAKT_BLOCK_WORDS);
    runs.truncate(used_blocks);
    if let Some(last) = runs.last_mut() {
        last.truncate(words - (used_blocks - 1) * KOMPAKT_BLOCK_WORDS);
    }
    Ok(NetzAufnahme { breite: w, hoehe: h, pixel: NetzPixel::Kompakt(runs) })
}

/// Stream a bounded-memory PNG from an RGB565 snapshot.
pub fn png_ausgeben(
    bild: &kern::grafik::Puffer,
    ziel: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    png_streifen_ausgeben(bild.w, bild.h, std::slice::from_ref(bild), ziel)
}

/// Stream a PNG from a network snapshot.
pub fn netz_png_ausgeben(
    bild: &NetzAufnahme,
    ziel: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    match &bild.pixel {
        NetzPixel::Streifen(streifen) => png_streifen_ausgeben(bild.breite, bild.hoehe, streifen, ziel),
        NetzPixel::Kompakt(runs) => {
            let pixels = runs.iter().flat_map(|block| block.chunks_exact(2))
                .flat_map(|run| std::iter::repeat_n(run[1], usize::from(run[0])));
            png_pixel_ausgeben(bild.breite, bild.hoehe, pixels, ziel)
        }
    }
}

fn png_streifen_ausgeben(
    breite: usize,
    hoehe: usize,
    streifen: &[kern::grafik::Puffer],
    ziel: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let pixels = streifen.iter().flat_map(|bild| bild.px.iter().copied());
    png_pixel_ausgeben(breite, hoehe, pixels, ziel)
}

fn png_pixel_ausgeben<'a>(
    breite: usize,
    hoehe: usize,
    pixels: impl Iterator<Item = u16> + Clone + 'a,
    mut ziel: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let gefiltert = pixels.enumerate().scan([0u8; 3], move |links, (index, pixel)| {
        let first = index % breite == 0;
        if first { *links = [0; 3]; }
        let p = kern::grafik::von565(pixel);
        let rgb = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
        let filtered = [1, rgb[0].wrapping_sub(links[0]), rgb[1].wrapping_sub(links[1]), rgb[2].wrapping_sub(links[2])];
        *links = rgb;
        Some((first, filtered))
    }).flat_map(|(first, bytes)| bytes.into_iter().skip(usize::from(!first)));
    ziel(b"\x89PNG\r\n\x1a\n")?;
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(breite as u32).to_be_bytes());
    ihdr.extend_from_slice(&(hoehe as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_block(&mut ziel, b"IHDR", &ihdr)?;
    let mut pruefer = PngPruefer {
        state: InflateState::new_boxed(DataFormat::Zlib),
        erwartet: Box::new(gefiltert.clone()),
        ausgabe: vec![0; 8192],
        fertig: false,
    };
    let mut kompressor = Box::<CompressorOxide>::default();
    let mut ausgabe = vec![0; 8192];
    let mut roh = Vec::with_capacity(8192);
    let mut eingabe_pixel = gefiltert;
    loop {
        roh.clear();
        roh.extend(eingabe_pixel.by_ref().take(8192));
        if roh.is_empty() { break; }
        let mut eingabe = roh.as_slice();
        while !eingabe.is_empty() {
            let r = deflate(&mut kompressor, eingabe, &mut ausgabe, MZFlush::None);
            r.status.map_err(|e| format!("PNG deflate: {e:?}"))?;
            eingabe = &eingabe[r.bytes_consumed..];
            if r.bytes_written != 0 {
                png_block(&mut ziel, b"IDAT", &ausgabe[..r.bytes_written])?;
                pruefer.pruefen(&ausgabe[..r.bytes_written])?;
            }
            if r.bytes_consumed == 0 && r.bytes_written == 0 {
                return Err(t("PNG encoder stalled", "PNG-Kodierer angehalten").to_string());
            }
        }
    }
    loop {
        let r = deflate(&mut kompressor, &[], &mut ausgabe, MZFlush::Finish);
        let status = r.status.map_err(|e| format!("PNG deflate: {e:?}"))?;
        if r.bytes_written != 0 {
            png_block(&mut ziel, b"IDAT", &ausgabe[..r.bytes_written])?;
            pruefer.pruefen(&ausgabe[..r.bytes_written])?;
        }
        if status == MZStatus::StreamEnd {
            break;
        }
        if r.bytes_written == 0 {
            return Err(t("PNG encoder stalled", "PNG-Kodierer angehalten").to_string());
        }
    }
    if !pruefer.fertig || pruefer.erwartet.next().is_some() {
        return Err(t("PNG check failed", "PNG-Prüfung fehlgeschlagen").to_string());
    }
    png_block(&mut ziel, b"IEND", &[])?;
    Ok(())
}

fn gross_speichern(bild: &kern::grafik::Puffer) -> Result<(String, usize), String> {
    let pfad = zielpfad();
    let result: Result<usize, String> = (|| {
        let mut datei = PngDatei { pfad: &pfad, pos: 0, pruef: Vec::new() };
        png_ausgeben(bild, |daten| datei.schreiben(daten))?;
        Ok(datei.pos as usize)
    })();
    match result {
        Ok(n) => Ok((pfad, n)),
        Err(e) => Err(format!("{e} ({pfad}: {})", t("partial file may remain", "unvollständige Datei möglicherweise vorhanden"))),
    }
}

/// Bildschirm in `p` aufnehmen, möglichst ohne halb gezeichnete Fenster.
fn aufnehmen_in(p: &mut Puffer) {
    for _ in 0..20 {
        if sys::mitlesen(p, None).is_some() {
            return;
        }
        sys::warten(1);
    }
    sys::komponieren(p, true);
}

/// Aufnahme speichern und prüfen. Ergebnis: Pfad und Grösse.
fn speichern(p: &Puffer) -> Result<(String, usize), String> {
    let (w, h) = (p.gw(), p.gh());
    let pfad = zielpfad();
    let (mut n, mut code) = (0usize, datei::OK);
    let ganz = kolibri::kodierer::png_strom(w, h, &mut |y, x| von565(p.px[y * w + x]), &mut |stueck| {
        (code, _) = if n == 0 { datei::erstellen(&pfad, stueck) } else { datei::schreiben(&pfad, n as u64, stueck) };
        n += stueck.len();
        code == datei::OK
    });
    if !ganz {
        // kein halbes Bild liegen lassen
        let _ = datei::loeschen(&pfad);
        return Err(format!("{}: {}", pfad, crate::dateimanager::fehlertext(code)));
    }
    // Kontrolle: zurücklesen und dekodieren
    let mut gelesen = 0;
    let mut datei = Strom::datei(|ab, ziel| {
        let (c, m) = datei::lesen(&pfad, ab, ziel);
        let m = if c == datei::OK || c == datei::EOF { m as usize } else { 0 };
        gelesen += m;
        m
    });
    let gleich = png_zeilen(&mut datei, &mut |y, rgb| {
        let soll = p.px[y * w..].iter().map(|&c| von565(c).to_be_bytes());
        rgb.chunks_exact(3).zip(soll).all(|(a, b)| *a == b[1..])
    });
    drop(datei);
    if gleich != Ok((w as u32, h as u32)) || gelesen != n {
        return Err(format!("{pfad}: {}", t("check failed", "Prüfung fehlgeschlagen")));
    }
    Ok((pfad, n))
}

/// Bildschirm aufnehmen, speichern und prüfen.
pub fn aufnehmen() -> Result<(String, usize), String> {
    if kern::mass::display().eins() && grosses_bild() {
        return gross_speichern(&bild565()?);
    }
    let (w, h) = crate::shell::bildschirm();
    let mut p = Puffer::fuer_display(w as usize, h as usize, 0);
    aufnehmen_in(&mut p);
    speichern(&p)
}

/// Programm „@screenshot“.
pub fn programm() {
    // Menü bzw. Kontextmenü verschwinden lassen, dann aufnehmen
    sys::warten(60);
    if kern::mass::display().eins() && grosses_bild() {
        let ergebnis = (|| {
            let mut bild = bild565()?;
            let pruefsumme = |b: &Puffer| b.px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3));
            let mut alt = pruefsumme(&bild);
            for _ in 0..15 {
                sys::warten(10);
                if !sys::foto_in(&mut bild) {
                    return Err(t("Screen size changed", "Bildschirmgrösse geändert").to_string());
                }
                let neu = pruefsumme(&bild);
                if neu == alt {
                    break;
                }
                alt = neu;
            }
            gross_speichern(&bild)
        })();
        return ergebnis_melden(ergebnis);
    }
    // … und warten, bis das Bild ruhig steht (höchstens 1,5 s): unter Last
    // zeigte die Taskleiste sonst noch den gedrückten Startknopf
    let (w, h) = crate::shell::bildschirm();
    let mut p = Puffer::fuer_display(w as usize, h as usize, 0);
    let mut pruefsumme = || {
        aufnehmen_in(&mut p);
        p.px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3))
    };
    let mut alt = pruefsumme();
    for _ in 0..15 {
        sys::warten(10);
        let neu = pruefsumme();
        if neu == alt {
            break;
        }
        alt = neu;
    }
    ergebnis_melden(speichern(&p));
}

fn ergebnis_melden(ergebnis: Result<(String, usize), String>) {
    match ergebnis {
        Ok((pfad, n)) => {
            sys::debug_text(&format!("Screenshot: {pfad} ({n} Bytes, gelesen und geprüft)\n"));
            crate::notify::gespeichert(t("Screenshot", "Bildschirmfoto"), t("Screenshot saved", "Bildschirmfoto gespeichert"), &pfad);
        }
        Err(f) => {
            sys::debug_text(&format!("Screenshot: Fehler {f}\n"));
            melden(t("Screenshot", "Bildschirmfoto"), &format!("{} {f}", t("Not saved:", "Nicht gespeichert:")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_png_crosses_block_and_row_boundaries() {
        let (w, h) = (257, 65);
        let mut blocks = Vec::new();
        let mut block = Vec::new();
        let mut expected = Vec::new();
        for index in 0..w * h {
            let pixel = (index as u16).wrapping_mul(997);
            block.extend_from_slice(&[1, pixel]);
            expected.push(kern::grafik::von565(pixel));
            if block.len() == KOMPAKT_BLOCK_WORDS {
                blocks.push(std::mem::take(&mut block));
            }
        }
        blocks.push(block);
        assert!(blocks.len() >= 3);
        let snapshot = NetzAufnahme { breite: w, hoehe: h, pixel: NetzPixel::Kompakt(blocks) };
        let png = std::thread::scope(|scope| {
            std::thread::Builder::new().stack_size(256 * 1024).spawn_scoped(scope, || {
                let mut png = Vec::new();
                netz_png_ausgeben(&snapshot, |bytes| {
                    png.extend_from_slice(bytes);
                    Ok(())
                }).unwrap();
                png
            }).unwrap().join().unwrap()
        });
        let (_, images) = kolibri::dekoder::dekodieren(&png).unwrap();
        assert_eq!((images[0].w as usize, images[0].h as usize), (w, h));
        assert!(images[0].px.iter().zip(expected).all(|(&actual, expected)| actual & 0xFF_FFFF == expected));
    }
}
