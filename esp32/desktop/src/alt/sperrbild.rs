//! Sperrbildschirm im Stil „KolibriOS“ (wie vor Z81): grosse Uhr in
//! Segmentziffern, halbdurchsichtige Pillen über dem abgedunkelten
//! Hintergrund, Ziffernfeld, Always-on und Bilderrahmen. Alles entsteht in
//! einem RGB565-Puffer und geht in einem Aufruf ins Fenster.
//!
//! Der Puffer hat den Massstab des Displays: Lagen und Grössen sind logische
//! Punkte, gerundet wird erst beim Zeichnen auf Gerätepunkte ([`Geraet`]).

use super::{breit, kuerzen};
use crate::sperre::*;
use crate::ui::Lage;
use crate::widgets::Stand;
use kern::grafik::{Puffer, Zeichner, von565, zu565};
use kern::sprache::t;
use kern::sys;

/// Lage eines Knopfs auf dem w × h grossen Schirm; das Ziffernfeld hat 3 × 4
/// Tasten, darunter „Zurück“.
pub fn lage(w: i32, h: i32, id: u32) -> Lage {
    // Oberkante des Ziffernfelds (darüber Titel, Punkte, Meldung)
    let y0 = 96;
    let (kw, kh) = (112, ((h - y0 - 8) / 5 - 8).clamp(30, 64));
    let x0 = (w - 3 * kw - 2 * 12) / 2;
    let feld = |sp: i32, ze: i32| (x0 + sp * (kw + 12), y0 + ze * (kh + 8), kw, kh);
    match id {
        K_ENTSPERREN => (w / 2 - 140, h - 96, 280, 56),
        // Stopp und Schlummern nebeneinander über der Uhr
        K_STOPP if !wecker_klingelt() => (w / 2 - 130, 8, 260, 48),
        K_STOPP => (w / 2 - 196, 8, 188, 48),
        K_SCHLUMMERN => (w / 2 + 8, 8, 188, 48),
        K_LOESCHEN => feld(0, 3),
        K_OK => feld(2, 3),
        K_ABBRUCH => (x0, y0 + 4 * (kh + 8), 3 * kw + 24, kh.min(40)),
        K_ZIFFER => feld(1, 3),
        id => {
            let n = id.saturating_sub(K_ZIFFER + 1) as i32;
            feld(n % 3, n / 3)
        }
    }
}

/// Bildpunkt `i` mit `farbe` mischen (`alpha` 0–255).
fn mischen(p: &mut Puffer, i: usize, farbe: u32, alpha: u32) {
    let u = von565(p.px[i]);
    let k = |s: u32| ((farbe >> s & 255) * alpha + (u >> s & 255) * (255 - alpha)) / 255;
    p.px[i] = zu565(k(16) << 16 | k(8) << 8 | k(0));
}

/// Der Puffer in Gerätepunkten: Hier stehen die Formen Zeile für Zeile.
struct Geraet<'a>(&'a mut Puffer);

impl Geraet<'_> {
    /// Waagrechte Linie (x0..x1) in Zeile y mischen.
    fn zeile(&mut self, x0: i32, x1: i32, y: i32, farbe: u32, alpha: u32) {
        let p = &mut *self.0;
        let (w, h) = (p.gw(), p.gh() as i32);
        if y < 0 || y >= h {
            return;
        }
        for x in x0.max(0)..x1.min(w as i32) {
            let i = y as usize * w + x as usize;
            if alpha >= 255 {
                p.px[i] = zu565(farbe);
            } else {
                mischen(p, i, farbe, alpha);
            }
        }
    }

    /// Kreis um (cx, cy): gefüllt oder als Ring der Dicke `d`.
    fn kreis(&mut self, cx: i32, cy: i32, r: i32, d: Option<i32>, farbe: u32, alpha: u32) {
        for yy in -r..=r {
            let a = ((r * r - yy * yy).max(0) as f32).sqrt() as i32;
            match d {
                None => self.zeile(cx - a, cx + a + 1, cy + yy, farbe, alpha),
                Some(d) => {
                    let ri = r - d;
                    let b = if yy.abs() < ri { ((ri * ri - yy * yy).max(0) as f32).sqrt() as i32 } else { -1 };
                    if b < 0 {
                        self.zeile(cx - a, cx + a + 1, cy + yy, farbe, alpha);
                    } else {
                        self.zeile(cx - a, cx - b, cy + yy, farbe, alpha);
                        self.zeile(cx + b + 1, cx + a + 1, cy + yy, farbe, alpha);
                    }
                }
            }
        }
    }
}

/// Ganzen Puffer abdunkeln: oben `oben`, unten `unten` (von 255 Helligkeit).
fn abdunkeln(p: &mut Puffer, oben: u32, unten: u32) {
    let (w, h) = (p.gw(), p.gh());
    for y in 0..h {
        let f = (oben as i64 + (unten as i64 - oben as i64) * y as i64 / h as i64).clamp(0, 255) as u32;
        for i in y * w..(y + 1) * w {
            let c = von565(p.px[i]);
            let k = |s: u32| (c >> s & 255) * f / 255;
            p.px[i] = zu565(k(16) << 16 | k(8) << 8 | k(0));
        }
    }
}

/// Ab Zeile `ab` nach unten immer dunkler (Schrift auf Fotos, Z79);
/// `staerke` 0–255 an der Unterkante.
fn schatten_unten(p: &mut Puffer, ab: i32, staerke: u32) {
    let (ab, w, h) = (p.mass.kante(ab.max(0)), p.gw() as i32, p.gh() as i32);
    let mut g = Geraet(p);
    for y in ab..h {
        let a = staerke * (y - ab + 1) as u32 / (h - ab).max(1) as u32;
        g.zeile(0, w, y, 0, a);
    }
}

/// Gefülltes Rechteck mit runden Ecken (Radius `r`), gemischt.
fn pille(p: &mut Puffer, x: i32, y: i32, w: i32, h: i32, r: i32, farbe: u32, alpha: u32) {
    let m = p.mass;
    let (x1, y1) = (m.kante(x + w), m.kante(y + h));
    let (x, y) = (m.kante(x), m.kante(y));
    let (w, h) = (x1 - x, y1 - y);
    let r = m.laenge(r).min(w / 2).min(h / 2).max(0);
    let mut g = Geraet(p);
    for yy in 0..h {
        // Abstand zur nächsten Ecke (Kreis)
        let dy = if yy < r { r - yy } else if yy >= h - r { yy - (h - r) + 1 } else { 0 };
        let ein = if dy > 0 { r - ((r * r - dy * dy).max(0) as f32).sqrt() as i32 } else { 0 };
        g.zeile(x + ein, x + w - ein, y + yy, farbe, alpha);
    }
}

/// Kreis um den Punkt (cx, cy): gefüllt oder als Ring der Dicke `d`.
fn kreis(p: &mut Puffer, cx: i32, cy: i32, r: i32, d: Option<i32>, farbe: u32, alpha: u32) {
    let m = p.mass;
    Geraet(p).kreis(m.kante(cx), m.kante(cy), m.laenge(r), d.map(|d| m.laenge(d)), farbe, alpha);
}

/// Text (Schrift 8×16, `faktor`-fach) in den Puffer.
fn text(p: &mut Puffer, x: i32, y: i32, s: &str, farbe: u32, faktor: i32) {
    let n = s.chars().count();
    let zeichen = kern::schrift::zeichen(s.as_bytes(), kern::schrift::Kodierung::Utf8, false, n);
    kern::schrift::punkte_zeichnen(&mut Zeichner::neu(p), &zeichen, kern::schrift::Kodierung::Utf8, faktor, x, y, zu565(farbe));
}

/// Text waagrecht mittig in `w`.
fn mitte(p: &mut Puffer, w: i32, y: i32, s: &str, farbe: u32, faktor: i32) {
    text(p, (w - breit(s) * faktor) / 2, y, s, farbe, faktor);
}

/// Segmente der Ziffern 0–9 (a oben, b rechts oben, c rechts unten, d unten,
/// e links unten, f links oben, g Mitte).
const SEGMENTE: [u8; 10] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F];

/// Grösse einer Segmentziffer (Breite, Höhe, Strich) für die Höhe `h`.
fn masse(h: i32) -> (i32, i32, i32) {
    (h * 52 / 100, h, (h / 10).max(3))
}

/// Breite von `s` (Ziffern, „:“) in Segmentschrift der Höhe `h`.
fn ziffern_breite(s: &str, h: i32) -> i32 {
    let (zw, _, t) = masse(h);
    // ohne den Abstand nach der letzten Ziffer
    let ende = if s.ends_with(|c: char| c.is_ascii_digit()) { 2 * t } else { 0 };
    s.chars().map(|c| if c == ':' { 3 * t } else { zw + 2 * t }).sum::<i32>() - ende
}

/// Uhrzeit in Segmentziffern (Strich-Enden abgeschrägt).
fn ziffern(p: &mut Puffer, x: i32, y: i32, s: &str, h: i32, farbe: u32) {
    // Schrittweite von Ziffer zu Ziffer logisch, sonst Gerätepunkte
    let m = p.mass;
    let (breit, _, strich) = masse(h);
    let (zw, zh, t) = (m.laenge(breit), m.laenge(h), m.laenge(strich));
    let (halb, luecke) = (t / 2, m.laenge(1));
    let y = m.kante(y);
    let mut stelle = x;
    let mut p = Geraet(p);
    for c in s.chars() {
        let x = m.kante(stelle);
        if c == ':' {
            let r = (t * 6 / 10).max(m.laenge(2));
            p.kreis(x + 3 * t / 2, y + zh * 32 / 100, r, None, farbe, 255);
            p.kreis(x + 3 * t / 2, y + zh * 70 / 100, r, None, farbe, 255);
            stelle += 3 * strich;
            continue;
        }
        let seg = c.to_digit(10).map_or(0x40, |d| SEGMENTE[d as usize]);
        // waagrechtes Segment ab (sx, sy) der Länge l
        let waag = |p: &mut Geraet<'_>, sx: i32, sy: i32, l: i32| {
            for i in 0..t {
                let ein = (i - halb).abs();
                p.zeile(sx + ein + luecke, sx + l - ein - luecke, sy + i, farbe, 255);
            }
        };
        let mitte_y = y + (zh - t) / 2;
        if seg & 0x01 != 0 {
            waag(&mut p, x, y, zw);
        }
        if seg & 0x40 != 0 {
            waag(&mut p, x, mitte_y, zw);
        }
        if seg & 0x08 != 0 {
            waag(&mut p, x, y + zh - t, zw);
        }
        // senkrechte Segmente: (Seite, oben?)
        for (bit, rechts, oben) in [(0x02, true, true), (0x04, true, false), (0x10, false, false), (0x20, false, true)] {
            if seg & bit == 0 {
                continue;
            }
            let sx = if rechts { x + zw - t } else { x };
            let (y0, y1) = if oben { (y, mitte_y + halb) } else { (mitte_y + halb, y + zh) };
            for yy in y0..y1 {
                // Enden spitz zulaufen lassen
                let ende = (yy - y0).min(y1 - 1 - yy);
                let ein = if ende < halb { halb - ende } else { 0 };
                p.zeile(sx + ein, sx + t - ein, yy, farbe, 255);
            }
        }
        stelle += breit + 2 * strich;
    }
}

/// Schloss-Symbol (Bügel und Körper), Mitte unten bei (cx, y + 28).
fn schloss(p: &mut Puffer, cx: i32, y: i32, farbe: u32) {
    kreis(p, cx, y + 9, 9, Some(3), farbe, 255);
    // untere Hälfte des Bügels weg: Körper deckt sie
    pille(p, cx - 12, y + 10, 24, 18, 3, farbe, 255);
    kreis(p, cx, y + 18, 2, None, 0x202838, 255);
}

/// Akku-Symbol (20 × 10) mit Füllstand `prozent`.
fn akku(p: &mut Puffer, x: i32, y: i32, prozent: u8, farbe: u32) {
    let mut z = Zeichner::neu(p);
    z.kasten(x, y, 18, 10, 1, farbe, None);
    z.fuellen565(x + 18, y + 3, 2, 4, zu565(farbe));
    let f = if prozent < 20 { 0xFF6060 } else { 0x70E080 };
    z.fuellen565(x + 2, y + 2, (14 * i32::from(prozent.min(100)) / 100).max(1), 6, zu565(f));
}

/// Glocke (Wecker), 12 × 12.
fn glocke(p: &mut Puffer, x: i32, y: i32, farbe: u32) {
    Zeichner::neu(p).form(x, y, (12, 12), farbe, &|x, y| match y {
        ..4 => (4 - y..8 + y).contains(&x),
        4..9 => (1 - (y - 4) / 3..11 + (y - 4) / 3).contains(&x),
        9 => true,
        10 => false,
        _ => (5..7).contains(&x),
    });
}

/// Pille mit Text mittig.
fn pillen_knopf(p: &mut Puffer, (x, y, w, h): Lage, (farbe, alpha): (u32, u32), s: &str, tf: u32, faktor: i32) {
    pille(p, x, y, w, h, h / 2, farbe, alpha);
    text(p, x + (w - breit(s) * faktor) / 2, y + (h - 16 * faktor) / 2, s, tf, faktor);
}

/// Wetter, Akku und Wecker als kleine Zeile mit Symbolen ab `x` (`p` None:
/// nur messen); liefert ihre Breite.
fn status(mut p: Option<&mut Puffer>, x0: i32, y: i32, s: &Stand, farbe: u32) -> i32 {
    let mut x = x0;
    let mut teil = |bild: i32, s: String, malen: &dyn Fn(&mut Puffer, i32)| {
        if let Some(p) = p.as_deref_mut() {
            malen(p, x);
            text(p, x + bild, y, &s, farbe, 1);
        }
        x += bild + breit(&s) + 16;
    };
    if let Some(w) = wetter_kurz(s) {
        teil(0, w, &|_, _| {});
    }
    if let Some(a) = s.akku {
        teil(26, format!("{a} %"), &|p, x| akku(p, x, y + 3, a, farbe));
    }
    if let Some(m) = s.wecker_bald() {
        teil(18, format!("{:02}:{:02}", m / 60, m % 60), &|p, x| glocke(p, x, y + 2, farbe));
    }
    (x - x0 - 16).max(0)
}

/// Sperrbildschirm zeichnen: Always-on (`aod`), Ziffernfeld oder Uhr mit
/// „Entsperren“.
pub(crate) fn zeichnen(z: &Zustand, (w, h): (i32, i32), aod: bool, s: &Stand, zeit: &str, datum: &str, termin: Option<&str>) {
    let mut knoepfe: Vec<u32> = Vec::new();
    let termin = termin.map(|t| kuerzen(t, (w / 8 - 6).max(10) as usize));
    let foto = crate::fotorahmen::puffer(w, h);
    let mit_foto = foto.is_some();
    // Grund: Foto, sonst schwarz (Always-on) oder der Hintergrund
    let mut p = foto.unwrap_or_else(|| {
        let mut p = Puffer::fuer_display(w.max(1) as usize, h.max(1) as usize, 0);
        if !aod {
            match kern::glas::desktop() {
                Some(k) => k.einsetzen(&mut Zeichner::neu(&mut p), (0, 0, w, h), (0, 0)),
                None => p = crate::shell::hintergrund_puffer(&crate::konfig::hintergrund(), crate::konfig::dunkel_soll(), w, h),
            }
        }
        p
    });
    if !aod {
        abdunkeln(&mut p, if z.pin.is_some() { 90 } else { 130 }, 60);
    }
    let minute = s.minute.unwrap_or(0) / 60;
    let sb = status(None, 0, 0, s, 0);
    if aod && mit_foto {
        // Z79 Bilderrahmen: Uhr klein unten links auf einem Schatten
        let zh = (h / 8).clamp(40, 90);
        let (dx, dy) = versatz(minute, 16, 8);
        let (x, y) = (28 + dx, h - zh - 50 + dy);
        schatten_unten(&mut p, h - zh - 90, 190);
        ziffern(&mut p, x + 2, y + 2, zeit, zh, 0x101010);
        ziffern(&mut p, x, y, zeit, zh, 0xFFFFFF);
        text(&mut p, x, y + zh + 10, datum, 0xE6ECF5, 1);
        if let Some(t) = &termin {
            // rechts über der Statuszeile, höchstens bis zur Uhr
            let platz = ((w - 28 + dx - x - ziffern_breite(zeit, zh) - 24) / 8).max(0) as usize;
            let t = kuerzen(t, platz);
            text(&mut p, w - 28 - breit(&t) + dx, y + zh - 12, &t, 0xE6ECF5, 1);
        }
        status(Some(&mut p), w - 28 - sb + dx, y + zh + 10, s, 0xE6ECF5);
    } else if aod {
        // Always-on: Grau auf Schwarz, Block wandert jede Minute
        let zh = (h / 5).clamp(48, 120);
        let block_h = zh + 56 + if termin.is_some() { 24 } else { 0 };
        let (dx, dy) = versatz(minute, w / 3, (h - block_h) / 2);
        let y = (h - block_h) / 2 + dy;
        ziffern(&mut p, (w - ziffern_breite(zeit, zh)) / 2 + dx, y, zeit, zh, 0x9AA4B0);
        text(&mut p, (w - breit(datum)) / 2 + dx, y + zh + 14, datum, 0x707A86, 1);
        status(Some(&mut p), (w - sb) / 2 + dx, y + zh + 38, s, 0x707A86);
        if let Some(t) = &termin {
            // darf nicht über den Rand, wenn der Block wandert
            let x = ((w - breit(t)) / 2 + dx).clamp(8, (w - breit(t) - 8).max(8));
            text(&mut p, x, y + zh + 62, t, 0x707A86, 1);
        }
    } else if let Some(pin) = &z.pin {
        mitte(&mut p, w, 12, z.ueberschrift(), 0xFFFFFF, 2);
        // Punkte: gefüllt je Ziffer, Ringe bis mindestens 4
        let n = pin.len().max(4) as i32;
        let x0 = (w - (n - 1) * 26) / 2;
        for i in 0..n {
            kreis(&mut p, x0 + i * 26, 60, 7, if (i as usize) < pin.len() { None } else { Some(2) }, 0xFFFFFF, 230);
        }
        if let Some(m) = crate::sperre::hinweis(z) {
            mitte(&mut p, w, 74, &m, 0xFF8A8A, 1);
        }
        let wartet = wartet(z);
        let tf = if wartet { 0x7A8494 } else { 0xFFFFFF };
        for n in 0..=9 {
            pillen_knopf(&mut p, lage(w, h, K_ZIFFER + n), (0xFFFFFF, if wartet { 14 } else { 34 }), &n.to_string(), tf, 2);
            knoepfe.push(K_ZIFFER + n);
        }
        pillen_knopf(&mut p, lage(w, h, K_LOESCHEN), (0xFFFFFF, 20), "<-", 0xFFFFFF, 2);
        pillen_knopf(&mut p, lage(w, h, K_OK), (0x3A8AE0, if wartet { 90 } else { 230 }), "OK", tf, 2);
        pillen_knopf(&mut p, lage(w, h, K_ABBRUCH), (0xFFFFFF, 14), t("Back", "Zurück"), 0xC8D4E8, 1);
        knoepfe.extend([K_LOESCHEN, K_OK, K_ABBRUCH]);
    } else {
        // oben Wetter, Akku und Wecker (klingelt er: Stopp und Schlummern,
        // die Uhr etwas tiefer)
        let y = if klingelt() {
            66
        } else {
            if sb > 0 {
                pille(&mut p, (w - sb) / 2 - 14, 12, sb + 28, 26, 13, 0, 70);
                status(Some(&mut p), (w - sb) / 2, 17, s, 0xE6ECF5);
            }
            52
        };
        let zh = (h * 27 / 100).clamp(56, 160);
        let x = (w - ziffern_breite(zeit, zh)) / 2;
        ziffern(&mut p, x + 2, y + 2, zeit, zh, 0x101820);
        ziffern(&mut p, x, y, zeit, zh, 0xFFFFFF);
        mitte(&mut p, w, y + zh + 14, datum, 0xE6ECF5, 2);
        if let Some(t) = &termin {
            mitte(&mut p, w, y + zh + 50, t, 0xC8D4E8, 1);
        }
        // Entsperren: Pille mit Schloss
        let a = if PIN.load(core::sync::atomic::Ordering::Relaxed) != 0 { t("Unlock with PIN", "Mit PIN entsperren") } else { t("Unlock", "Entsperren") };
        let l = lage(w, h, K_ENTSPERREN);
        pille(&mut p, l.0, l.1, l.2, l.3, l.3 / 2, 0xFFFFFF, 46);
        let faktor = if 2 * breit(a) <= l.2 - 96 { 2 } else { 1 };
        let x0 = l.0 + (l.2 - breit(a) * faktor - 36) / 2;
        schloss(&mut p, x0 + 12, l.1 + (l.3 - 28) / 2, 0xFFFFFF);
        text(&mut p, x0 + 36, l.1 + (l.3 - 16 * faktor) / 2, a, 0xFFFFFF, faktor);
        knoepfe.push(K_ENTSPERREN);
        mitte(&mut p, w, h - 28, t("or swipe", "oder wischen"), 0xB0BCD0, 1);
    }
    // klingelt Wecker oder Timer (die Uhr liegt unter der Sperre)
    if klingelt() && !aod {
        pillen_knopf(&mut p, lage(w, h, K_STOPP), (0xD04848, 240), t("Stop alarm", "Stoppen"), 0xFFFFFF, 2);
        knoepfe.push(K_STOPP);
        if wecker_klingelt() {
            pillen_knopf(&mut p, lage(w, h, K_SCHLUMMERN), (0xFFFFFF, 46), t("Snooze", "Schlummern"), 0xFFFFFF, 2);
            knoepfe.push(K_SCHLUMMERN);
        }
    }
    sys::neuzeichnen(1);
    sys::fenster((w - 1) as u32, (h - 1) as u32, 0x41_000000, 0, None);
    sys::malen(|m| m.puffer(&p, 0, 0));
    for id in knoepfe {
        crate::ui::ziel(id, lage(w, h, id));
    }
    sys::neuzeichnen(2);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmentziffern_und_formen() {
        let mut p = Puffer::neu(200, 120, 0);
        ziffern(&mut p, 0, 0, "08:", 100, 0xFFFFFF);
        let weiss = zu565(0xFFFFFF);
        // „0“: oberes Segment gesetzt, Mitte (g) frei; „8“: Mitte gesetzt
        let (zw, _, t) = masse(100);
        assert_eq!(p.px[(t / 2) as usize * 200 + (zw / 2) as usize], weiss);
        assert_ne!(p.px[50 * 200 + (zw / 2) as usize], weiss);
        assert_eq!(p.px[50 * 200 + (zw + 2 * t + zw / 2) as usize], weiss);
        assert_eq!(ziffern_breite("08:", 100), 2 * (zw + 2 * t) + 3 * t);
        // Pille: Ecke frei, Mitte gefüllt; Ring: Mitte frei
        let mut q = Puffer::neu(40, 40, 0);
        pille(&mut q, 0, 0, 40, 20, 10, 0xFFFFFF, 255);
        assert_eq!(q.px[0], 0);
        assert_eq!(q.px[10 * 40 + 20], weiss);
        let mut q = Puffer::neu(40, 40, 0);
        kreis(&mut q, 20, 20, 10, Some(3), 0xFFFFFF, 255);
        assert_eq!(q.px[20 * 40 + 20], 0);
        assert_eq!(q.px[20 * 40 + 11], weiss);
        // Abdunkeln auf die Hälfte
        let mut q = Puffer::neu(2, 2, 0xFFFFFF);
        abdunkeln(&mut q, 128, 128);
        assert!(von565(q.px[0]) & 255 < 140);
    }
}
