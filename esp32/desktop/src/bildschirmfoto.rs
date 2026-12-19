//! Bildschirmfoto (P6, Auftrag 12.3): `@screenshot` – ausgelöst über das
//! Startmenü oder einen langen Druck auf die Uhr der Taskleiste. Wartet,
//! bis Menü/Kontextmenü weg sind, nimmt den ganzen Bildschirm auf und
//! speichert ihn als PNG unter `/sd0/1/Screenshots` (ohne SD-Karte:
//! `/rd/1/Screenshots`). Die Datei wird zur Kontrolle wieder gelesen und
//! dekodiert; danach meldet ein Dialog den Pfad.

use crate::shell::melden;
use kern::sprache::t;
use kern::{datei, sys};
use kolibri::dekoder::Rgba;
use miniz_oxide::deflate::{core::CompressorOxide, stream::deflate};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};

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

fn gefilterte_zeile(zeile: &[u16]) -> impl Iterator<Item = u8> + '_ {
    std::iter::once(1).chain(zeile.iter().scan([0u8; 3], |links, &pixel| {
        let p = kern::grafik::von565(pixel);
        let rgb = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
        let rest = [rgb[0].wrapping_sub(links[0]), rgb[1].wrapping_sub(links[1]), rgb[2].wrapping_sub(links[2])];
        *links = rgb;
        Some(rest)
    }).flatten())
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

/// A consistent snapshot in separately allocated screen-width strips.
pub struct NetzAufnahme {
    breite: usize,
    hoehe: usize,
    streifen: Vec<kern::grafik::Puffer>,
}

/// Snapshot the current screen without saving it or consuming pending display updates.
pub fn netz_aufnahme() -> Result<NetzAufnahme, String> {
    let g = sys::bildschirmgroesse();
    let (w, h) = ((g >> 16) as usize + 1, (g & 0xFFFF) as usize + 1);
    let bytes = w.checked_mul(h).and_then(|n| n.checked_mul(2))
        .and_then(|n| n.checked_add(512 * 1024))
        .ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
    if !sys::system_belegung_gesamt_moeglich(bytes) {
        return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
    }
    let mut streifen = Vec::new();
    streifen.try_reserve_exact(h.div_ceil(64)).map_err(|_| t("Not enough memory", "Zu wenig Speicher").to_string())?;
    for y in (0..h).step_by(64) {
        let rows = (h - y).min(64);
        let size = w.checked_mul(rows).and_then(|n| n.checked_mul(2))
            .ok_or_else(|| t("Image too large", "Bild zu gross").to_string())?;
        if !sys::system_belegung_moeglich(size) {
            return Err(t("Not enough memory", "Zu wenig Speicher").to_string());
        }
        let bild = kern::grafik::Puffer::versuche(w, rows, 0, usize::MAX)
            .ok_or_else(|| t("Not enough memory", "Zu wenig Speicher").to_string())?;
        streifen.push(bild);
    }
    if !sys::foto_streifen(&mut streifen) {
        return Err(t("Screen size changed", "Bildschirmgrösse geändert").to_string());
    }
    Ok(NetzAufnahme { breite: w, hoehe: h, streifen })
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
    png_streifen_ausgeben(bild.breite, bild.hoehe, &bild.streifen, ziel)
}

fn png_streifen_ausgeben(
    breite: usize,
    hoehe: usize,
    streifen: &[kern::grafik::Puffer],
    mut ziel: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    ziel(b"\x89PNG\r\n\x1a\n")?;
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(breite as u32).to_be_bytes());
    ihdr.extend_from_slice(&(hoehe as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_block(&mut ziel, b"IHDR", &ihdr)?;
    let mut pruefer = PngPruefer {
        state: InflateState::new_boxed(DataFormat::Zlib),
        erwartet: Box::new(streifen.iter().flat_map(|bild| bild.px.chunks_exact(breite)).flat_map(gefilterte_zeile)),
        ausgabe: vec![0; 8192],
        fertig: false,
    };
    let mut kompressor = Box::<CompressorOxide>::default();
    let mut ausgabe = vec![0; 8192];
    let mut roh = Vec::with_capacity(1 + breite * 3);
    for zeile in streifen.iter().flat_map(|bild| bild.px.chunks_exact(breite)) {
        roh.clear();
        roh.extend(gefilterte_zeile(zeile));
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

/// Bildschirm aufnehmen, speichern, prüfen. Ergebnis: Pfad und Grösse.
pub fn aufnehmen() -> Result<(String, usize), String> {
    if grosses_bild() {
        return gross_speichern(&bild565()?);
    }
    let (w, h, px) = sys::foto();
    let bild = Rgba { w: w as u32, h: h as u32, px: px.into_iter().map(|p| p | 0xFF00_0000).collect(), delay: 0 };
    let png = kolibri::kodierer::png(&bild);
    let pfad = zielpfad();
    let (c, _) = datei::erstellen(&pfad, &png);
    if c != datei::OK {
        return Err(format!("{}: {}", pfad, crate::dateimanager::fehlertext(c)));
    }
    // Kontrolle: zurücklesen und dekodieren
    let mut zurueck = vec![0u8; png.len()];
    let (c, n) = datei::lesen(&pfad, 0, &mut zurueck);
    let ok = (c == datei::OK || c == datei::EOF)
        && n as usize == png.len()
        && kolibri::dekoder::dekodieren(&zurueck).is_ok_and(|(_, v)| v[0].w == bild.w && v[0].h == bild.h && v[0].px == bild.px);
    if !ok {
        return Err(format!("{pfad}: {}", t("check failed", "Prüfung fehlgeschlagen")));
    }
    Ok((pfad, png.len()))
}

/// Programm „@screenshot“.
pub fn programm() {
    // Menü bzw. Kontextmenü verschwinden lassen, dann aufnehmen
    sys::warten(60);
    // … und warten, bis das Bild ruhig steht (höchstens 1,5 s).
    let ergebnis = if grosses_bild() {
        (|| {
            let mut bild = bild565()?;
            let checksum = |b: &kern::grafik::Puffer| b.px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3));
            let mut alt = checksum(&bild);
            for _ in 0..15 {
                sys::warten(10);
                if !sys::foto_in(&mut bild) {
                    return Err(t("Screen size changed", "Bildschirmgrösse geändert").to_string());
                }
                let neu = checksum(&bild);
                if neu == alt {
                    break;
                }
                alt = neu;
            }
            gross_speichern(&bild)
        })()
    } else {
        let pruefsumme = || sys::foto().2.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3));
        let mut alt = pruefsumme();
        for _ in 0..15 {
            sys::warten(10);
            let neu = pruefsumme();
            if neu == alt {
                break;
            }
            alt = neu;
        }
        aufnehmen()
    };
    match ergebnis {
        Ok((pfad, n)) => {
            sys::debug_text(&format!("Screenshot: {pfad} ({n} Bytes, gelesen und geprüft)\n"));
            melden(t("Screenshot", "Bildschirmfoto"), &format!("{}\n{pfad}", t("Saved:", "Gespeichert:")));
        }
        Err(f) => {
            sys::debug_text(&format!("Screenshot: Fehler {f}\n"));
            melden(t("Screenshot", "Bildschirmfoto"), &format!("{} {f}", t("Not saved:", "Nicht gespeichert:")));
        }
    }
}
