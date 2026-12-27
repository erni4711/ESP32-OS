//! Kleine Vorschaubilder von Bilddateien: laden (für die Galerie und die
//! Liste in „Dateien“) und, für Listen, nebenher vorhalten.
//!
//! Handyfotos bringen ein kleines Bild im Kopf der Datei mit; sonst wird beim
//! Dekodieren verkleinert. Von Musikdateien (MP3) kommt das Cover (Z139).

use kern::{datei, sys};
use kolibri::dekoder::{self, Rgba};
use std::cell::Cell;
use std::collections::BTreeMap;
use kern::schloss::{Mutex, MutexGuard};
use std::sync::Arc;

/// Anfang der Datei mit EXIF und Massen.
const KOPF: u64 = 96 * 1024;

/// So viel darf das Laden belegen: Dem Programm bleiben `reserve` Bytes.
pub(crate) fn frei(reserve: u64) -> u64 {
    let f = sys::programm_speicher_frei().map_or(16 << 20, |f| f as u64).saturating_sub(reserve);
    f.min(sys::programm_speicher_groesster_block().map_or(u64::MAX, |g| (g as u64).saturating_sub(64 * 1024)))
}

/// Vorschaubild aus dem Kopf eines Handyfotos, wenn es für `b` × `h` reicht
/// und in `platz` Bytes dekodiert.
fn eingebettet(kopf: &[u8], (b, h): (i32, i32), platz: u64) -> Option<Rgba> {
    let v = dekoder::exif_vorschau(kopf)?;
    let (w0, h0) = dekoder::masse(v)?;
    if w0.max(h0) < b as u32 || w0.min(h0) + 8 < h as u32 || w0.max(h0) > 640 {
        return None;
    }
    // Z172: gleich beim Dekodieren verkleinern; etwas grösser als nötig, die
    // Balken oben und unten fallen noch weg
    dekoder::jpeg_klein(v, (b as u32 * 3 / 2, h as u32 * 3 / 2), platz).ok()
}

/// Das eingebettete Vorschaubild hat oft 4:3 mit schwarzen Balken, auch wenn
/// das Foto breiter ist: auf die Form des Fotos beschneiden.
fn ohne_balken(b: Rgba, foto: Option<(u32, u32)>) -> Rgba {
    let Some((w, h)) = foto.filter(|f| f.0 > 0 && f.1 > 0) else { return b };
    let (bw, bh) = (u64::from(b.w), u64::from(b.h));
    let nh = (bw * u64::from(h) / u64::from(w)).clamp(1, bh);
    let nw = (bh * u64::from(w) / u64::from(h)).clamp(1, bw);
    if nw + 2 >= bw && nh + 2 >= bh {
        return b;
    }
    let (x, y) = ((bw - nw) as usize / 2, (bh - nh) as usize / 2);
    let px = b.px.chunks_exact(b.w as usize).skip(y).take(nh as usize).flat_map(|z| z[x..x + nw as usize].iter().copied()).collect();
    Rgba { w: nw as u32, h: nh as u32, px, ..b }
}

/// Musikdatei, die ein Cover enthalten kann?
pub fn mit_cover(pfad: &str) -> bool {
    pfad.len() > 4 && pfad.is_char_boundary(pfad.len() - 4) && pfad[pfad.len() - 4..].eq_ignore_ascii_case(".mp3")
}

/// Vorschaubild einer Datei, füllend auf `b` × `h`. `Err(true)`: ein Bild,
/// aber zu gross für den freien Speicher; `Err(false)`: nicht lesbar (oder
/// `halt` sagte beim Lesen, dass es aufhören soll; das Ergebnis gilt dann
/// nicht: Ein JPEG gibt auch halb gelesen ein Bild).
///
/// `b` × `h` sind logische Punkte; das Bild besteht aus Gerätepunkten
/// ([`kern::mass::punkte`]).
pub fn laden(pfad: &str, (b, h): (i32, i32), reserve: u64, halt: &dyn Fn() -> bool) -> Result<Vec<u16>, bool> {
    // (gibt bis dahin nichts von dem Platz her, mit dem es rechnet)
    kern::sys::speicher_behalten(|| laden_innen(pfad, (b, h), reserve, halt))
}

fn laden_innen(pfad: &str, (b, h): (i32, i32), reserve: u64, halt: &dyn Fn() -> bool) -> Result<Vec<u16>, bool> {
    let (b, h) = (kern::mass::punkte(b), kern::mass::punkte(h));
    let mut info = [0u8; 40];
    if datei::info(pfad, &mut info) != datei::OK {
        return Err(false);
    }
    let mut groesse = u64::from_le_bytes(info[32..40].try_into().unwrap_or([0; 8]));
    let cover = if mit_cover(pfad) { Some(crate::musikinfo::lesen(pfad, "", true).cover.and_then(|c| c.holen(pfad)).ok_or(false)?) } else { None };
    if let Some(c) = &cover {
        groesse = c.laenge();
    }
    let lesen = |ab: u64, puf: &mut [u8]| -> usize {
        if halt() {
            return 0;
        }
        if let Some(c) = &cover {
            return c.lesen(pfad, ab, puf);
        }
        let (c, n) = datei::lesen(pfad, ab, puf);
        if c == datei::OK || c == datei::EOF { n as usize } else { 0 }
    };
    let mut kopf = vec![0u8; groesse.min(KOPF) as usize];
    if lesen(0, &mut kopf) != kopf.len() {
        return Err(false);
    }
    let format = dekoder::format(&kopf).ok_or(false)?;
    if cover.is_some() && !matches!(format, dekoder::Format::Jpeg | dekoder::Format::Png) {
        return Err(false);
    }
    let masse = dekoder::masse(&kopf);
    let bild = if let Some(v) = eingebettet(&kopf, (b, h), frei(reserve)) {
        dekoder::drehen(ohne_balken(v, masse), dekoder::jpeg_ausrichtung(&kopf))
    } else if matches!(format, dekoder::Format::Jpeg | dekoder::Format::Png | dekoder::Format::Webp) {
        drop(kopf);
        // möglichst stark verkleinern, das Ergebnis muss nur `b` × `h` füllen
        let (w0, h0) = masse.map_or((0, 0), |(w, h)| (u64::from(w), u64::from(h)));
        let max_px = (w0.div_ceil(8) * h0.div_ceil(8)).clamp(4 * (b * h) as u64, crate::bildbetrachter::MAX_PIXEL);
        dekoder::verkleinert(lesen, max_px, frei(reserve)).map_err(|e| e == dekoder::Fehler::ZuGross)?.bild
    } else {
        let (w0, h0) = masse.ok_or(false)?;
        // Datei, Bild und das Zusammensetzen
        if groesse.saturating_add((u64::from(w0) * u64::from(h0)).saturating_mul(8)) > frei(reserve) {
            return Err(true);
        }
        drop(kopf);
        crate::bildbetrachter::laden(pfad).ok().and_then(|b| b.into_iter().next()).ok_or(false)?
    };
    if bild.w == 0 || bild.h == 0 {
        return Err(false);
    }
    let mut bild = bild;
    hinterlegen(&mut bild);
    Ok(crate::shell::fuellend565(&bild, b as u32, h as u32))
}

/// Durchsichtige Bilder (PNG, GIF) auf hellen Grund legen: Darunter steht im
/// Bild meist Schwarz, dunkle Zeichnungen wären in der Vorschau unsichtbar.
fn hinterlegen(bild: &mut dekoder::Rgba) {
    if kern::thema::oldschool() {
        return;
    }
    for p in bild.px.iter_mut().filter(|p| **p >> 24 != 255) {
        *p = 0xFF00_0000 | kern::thema::misch(0xE1E5EC, *p & 0xFF_FFFF, (*p >> 24) as i32 * 256 / 255);
    }
}

/// So viele Punkte Vorschaubild hält eine Liste (64 Bilder zu 2,3 KB, auf dem
/// Waveshare 16); was zu sehen ist, bleibt immer.
const HALTEN: usize = 64 * (SEITE * SEITE) as usize;
/// So viel bleibt dem Programm mit der Liste beim Laden frei.
const RESERVE: u64 = 256 * 1024;
/// Seite eines Vorschaubilds in einer Liste.
pub const SEITE: i32 = kolibri::dialog::VORSCHAU_SEITE;

/// Was der ladende Faden und die Liste gemeinsam haben.
#[derive(Default)]
struct Gemeinsam {
    /// (Schlüssel, Pfad), der Reihe nach zu laden
    wunsch: Vec<(String, String)>,
    /// `None`: keine Vorschau möglich
    fertig: Vec<(String, Option<Vec<u16>>)>,
    faden: bool,
}

/// Vorschaubilder der sichtbaren Zeilen einer Liste. Der ladende Faden läuft
/// nur, solange etwas fehlt.
#[derive(Default)]
pub struct Listenbilder {
    bilder: BTreeMap<String, Option<Vec<u16>>>,
    g: Arc<Mutex<Gemeinsam>>,
}

fn sperre(g: &Mutex<Gemeinsam>) -> MutexGuard<'_, Gemeinsam> {
    g.lock().unwrap_or_else(|e| e.into_inner())
}

impl Listenbilder {
    /// Vorschau zum Schlüssel (Pfad mit Grösse und Datum), wenn sie da ist.
    pub fn bild(&self, schluessel: &str) -> Option<&[u16]> {
        self.bilder.get(schluessel)?.as_deref()
    }

    /// Diese Bilder (Schlüssel, Pfad) sind zu sehen: Fehlende laden, was
    /// sonst noch zu laden war, nicht mehr.
    pub fn zeigen(&mut self, sichtbar: Vec<(String, String)>) {
        if self.bilder.len() * (kern::mass::punkte(SEITE) as usize).pow(2) > HALTEN {
            self.bilder.retain(|k, _| sichtbar.iter().any(|s| s.0 == *k));
        }
        let mut g = sperre(&self.g);
        g.wunsch = sichtbar;
        let Gemeinsam { wunsch, fertig, .. } = &mut *g;
        wunsch.retain(|w| !self.bilder.contains_key(&w.0) && !fertig.iter().any(|f| f.0 == w.0));
        if g.wunsch.is_empty() || g.faden {
            return;
        }
        g.faden = true;
        drop(g);
        let gem = self.g.clone();
        if sys::faden(96, Box::new(move || lader(&gem))) < 0 {
            // ohne Faden keine Vorschau; beim nächsten Zeichnen noch einmal
            let mut g = sperre(&self.g);
            g.faden = false;
            g.wunsch.clear();
        }
    }

    /// Es kommt noch etwas: bald [`Self::abholen`].
    pub fn laedt(&self) -> bool {
        let g = sperre(&self.g);
        !g.wunsch.is_empty() || !g.fertig.is_empty()
    }

    /// Fertige übernehmen: die Schlüssel, zu denen es jetzt ein Bild gibt.
    pub fn abholen(&mut self) -> Vec<String> {
        let neu = core::mem::take(&mut sperre(&self.g).fertig);
        let da = neu.iter().filter(|n| n.1.is_some()).map(|n| n.0.clone()).collect();
        self.bilder.extend(neu);
        da
    }
}

/// Z168: für „Datei öffnen“ (der Pfad allein genügt, solange er offen ist).
impl kolibri::dialog::Vorschau for Listenbilder {
    fn zeigen(&mut self, pfade: Vec<String>) {
        Listenbilder::zeigen(self, pfade.into_iter().map(|p| (p.clone(), p)).collect());
    }

    fn bild(&self, pfad: &str) -> Option<&[u16]> {
        Listenbilder::bild(self, pfad)
    }

    fn laedt(&self) -> bool {
        Listenbilder::laedt(self)
    }

    fn abholen(&mut self) -> Vec<String> {
        Listenbilder::abholen(self)
    }
}

/// Mit der Liste hört auch das Laden auf.
impl Drop for Listenbilder {
    fn drop(&mut self) {
        sperre(&self.g).wunsch.clear();
    }
}

/// Der Faden: lädt, was die Liste wünscht, und endet, wenn nichts mehr fehlt.
fn lader(g: &Mutex<Gemeinsam>) {
    loop {
        let (k, pfad) = {
            let mut g = sperre(g);
            match g.wunsch.first() {
                Some(w) => w.clone(),
                None => {
                    g.faden = false;
                    return;
                }
            }
        };
        let weg = Cell::new(false);
        let halt = || {
            weg.set(weg.get() || !sperre(g).wunsch.iter().any(|w| w.0 == k));
            weg.get()
        };
        let p = laden(&pfad, (SEITE, SEITE), RESERVE, &halt);
        if !weg.get() {
            let mut g = sperre(g);
            g.wunsch.retain(|w| w.0 != k);
            g.fertig.push((k, p.ok()));
        }
        // der Liste Zeit zum Zeichnen lassen
        sys::warten(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balken_weg() {
        // 160 × 120 mit schwarzen Balken, das Foto ist 16:9
        let mut px = vec![0xFF00_0000u32; 160 * 120];
        px[160 * 15..160 * 105].fill(0xFFFF_FFFF);
        let b = ohne_balken(Rgba { w: 160, h: 120, px, delay: 0 }, Some((4000, 2250)));
        assert_eq!((b.w, b.h, b.px.len()), (160, 90, 160 * 90));
        assert!(b.px.iter().all(|&p| p == 0xFFFF_FFFF));
        // gleiche Form: unverändert
        let b = ohne_balken(Rgba { w: 160, h: 120, px: vec![1; 160 * 120], delay: 0 }, Some((4000, 3000)));
        assert_eq!((b.w, b.h), (160, 120));
        // hochkant abgelegt
        let b = ohne_balken(Rgba { w: 160, h: 120, px: vec![1; 160 * 120], delay: 0 }, Some((3000, 4000)));
        assert_eq!((b.w, b.h, b.px.len()), (90, 120, 90 * 120));
    }
}
