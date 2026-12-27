//! WebP (RFC 9649): verlustbehaftet (VP8, RFC 6386), verlustfrei (VP8L),
//! Deckkraft dazu (ALPH), erweiterter Kopf (VP8X); von einer Animation das
//! erste Bild. Aufgerufen über [`crate::dekoder`].
//!
//! VP8 hält nur die Zeilen, die das Filter noch ändert, und verkleinert
//! gleich beim Umrechnen: Ein Foto braucht kaum mehr als das fertige Bild.
//! VP8L und ALPH greifen bis zum Anfang des Bilds zurück und brauchen es
//! deshalb einmal ganz (4 Byte je Punkt, im Speicher des Ergebnisses).

use crate::dekoder::{Fehler, Mittel, Rgba};
use crate::webp_tabellen::{ARTEN, KOEFF, KOEFF_NEU, Koeff, NAHE, SCHRITT_AC, SCHRITT_DC};

/// `n` Bytes, das kleinste zuerst.
#[inline(never)]
fn le(d: &[u8], ab: usize, n: usize) -> Option<u32> {
    Some(d.get(ab..ab + n)?.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b)))
}

/// Was die Datei enthält. `bild` ist leer, wenn `d` vorher endet.
#[derive(Default)]
struct Teile<'a> {
    w: u32,
    h: u32,
    alpha: Option<&'a [u8]>,
    verlustfrei: bool,
    bild: &'a [u8],
}

/// Stücke bis zum ersten Bild. Die Masse stehen schon im erweiterten Kopf;
/// nennt das Bild selbst andere, ist die Datei beschädigt.
fn teile(d: &[u8]) -> Option<Teile<'_>> {
    let mut t = Teile::default();
    let mut o = 12usize;
    while let Some(kopf) = d.get(o..o.saturating_add(8)) {
        let n = le(kopf, 4, 4)? as usize;
        o += 8;
        let inhalt = &d[o..o.saturating_add(n).min(d.len())];
        let mut masse = None;
        match &kopf[..4] {
            // Leinwand; bei Animationen zählt das Einzelbild
            b"VP8X" if inhalt.first()? & 2 == 0 => masse = Some((le(inhalt, 4, 3)? + 1, le(inhalt, 7, 3)? + 1)),
            b"ANMF" => {
                masse = Some((le(inhalt, 6, 3)? + 1, le(inhalt, 9, 3)? + 1));
                o += 16;
            }
            b"ALPH" => t.alpha = Some(inhalt),
            b"VP8 " => masse = Some((le(inhalt, 6, 2)? & 0x3FFF, le(inhalt, 8, 2)? & 0x3FFF)),
            b"VP8L" => {
                let v = le(inhalt, 1, 4)?;
                masse = Some(((v & 0x3FFF) + 1, (v >> 14 & 0x3FFF) + 1));
                t.verlustfrei = true;
            }
            _ => {}
        }
        if let Some((w, h)) = masse {
            if w == 0 || h == 0 || t.w != 0 && (t.w, t.h) != (w, h) {
                return None;
            }
            (t.w, t.h) = (w, h);
        }
        if kopf.starts_with(b"VP8 ") || t.verlustfrei {
            t.bild = inhalt;
            break;
        }
        if !kopf.starts_with(b"ANMF") {
            o = o.saturating_add(n).saturating_add(n & 1);
        }
    }
    (t.w != 0).then_some(t)
}

/// Breite und Höhe (`d`: mindestens der Anfang der Datei).
pub(crate) fn masse(d: &[u8]) -> Option<(u32, u32)> {
    teile(d).map(|t| (t.w, t.h))
}

/// Bild und Originalmasse, um den kleinsten Faktor verkleinert, mit dem
/// das Ergebnis höchstens `max_px` Punkte hat und das Dekodieren höchstens
/// `max_bytes` Speicher braucht.
pub(crate) fn dekodieren(d: &[u8], max_px: u64, max_bytes: u64) -> Result<(Rgba, (u32, u32)), Fehler> {
    let t = teile(d).filter(|t| !t.bild.is_empty()).ok_or(Fehler::Format)?;
    let (w, h) = (t.w, t.h);
    let voll = u64::from(w) * u64::from(h);
    let ganz = t.verlustfrei || t.alpha.is_some();
    // Zeilen für Filter und Vorhersage, Ränder, Summen
    let zeilen = u64::from(w) * 90 + 16 * 1024;
    let bedarf = |px: u64| if ganz { voll } else { px } * 4 + zeilen;
    let f = (1u32..=64).find(|&f| {
        let px = u64::from(w.div_ceil(f)) * u64::from(h.div_ceil(f));
        px <= max_px && bedarf(px) <= max_bytes
    });
    let f = f.ok_or(Fehler::ZuGross)?;
    let (bw, bh) = (w as usize, h as usize);
    let (ow, oh) = (w.div_ceil(f), h.div_ceil(f));
    // Codetabellen: bei echten Dateien ein Bruchteil des Bilds
    let frei = (max_bytes - bedarf(0)).min(voll * 12 + 128 * 1024);
    let mut px = Vec::new();
    if t.verlustfrei {
        // (`teile` hat 5 Byte Kopf gelesen: Kennung, Masse, Deckkraft, Version 0)
        if t.bild[0] != 0x2F || t.bild[4] >> 5 != 0 {
            return Err(Fehler::Format);
        }
        px = vp8l(&mut Lsb::neu(&t.bild[5..], frei), bw, bh)?;
        // ohne Kennung im Kopf gilt das Bild als deckend
        if t.bild[4] & 0x10 == 0 {
            px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
        }
    } else if let Some(a) = t.alpha {
        px = deckkraft(a, bw, bh, frei)?;
    }
    if ganz && f > 1 {
        let mut m = Mittel::neu(w, h, f, false);
        let mut zeile = vec![0; bw];
        for y in 0..bh {
            zeile.copy_from_slice(&px[y * bw..][..bw]);
            m.zeile(&mut px, y as u32, &zeile);
        }
        px.truncate(ow as usize * oh as usize);
        px.shrink_to_fit();
    }
    if !t.verlustfrei {
        if t.alpha.is_none() {
            px = vec![0xFF00_0000; ow as usize * oh as usize];
        }
        vp8(t.bild, bw, bh, &mut Mittel::neu(w, h, f, true), &mut px)?;
    }
    Ok((Rgba { w: ow, h: oh, px, delay: 0 }, (w, h)))
}

/// ALPH: Deckkraft als oberstes Byte, sonst 0.
fn deckkraft(a: &[u8], w: usize, h: usize, frei: u64) -> Result<Vec<u32>, Fehler> {
    let (&kopf, daten) = a.split_first().ok_or(Fehler::Format)?;
    let mut px;
    if kopf & 3 == 1 {
        px = vp8l(&mut Lsb::neu(daten, frei), w, h)?;
        px.iter_mut().for_each(|p| *p >>= 8);
    } else if kopf & 3 == 0 && daten.len() >= w * h {
        px = vec![0; w * h];
        px.iter_mut().zip(daten).for_each(|(p, &b)| *p = u32::from(b));
    } else {
        return Err(Fehler::Format);
    }
    // gefiltert (links, oben, Verlauf): dieselben Vorhersagen wie bei VP8L,
    // eine Kachel für das ganze Bild; es zählt das unterste Byte
    let filter = [0, 1, 2, 12][usize::from(kopf >> 2 & 3)];
    if filter != 0 {
        umkehren(&mut px, w, h, 0, 31, &[filter << 8]);
    }
    px.iter_mut().for_each(|p| *p <<= 24);
    Ok(px)
}

// =================================================================== VP8L

/// Bits von VP8L, das niederwertigste zuerst. Hinter dem Ende stehen
/// Nullen; [`Lsb::ende`] sagt, ob schon davon gelesen wurde.
struct Lsb<'a> {
    d: &'a [u8],
    pos: usize,
    wert: u32,
    n: u32,
    /// so viel Speicher dürfen Tabellen und Nebenbilder noch belegen
    frei: u64,
}

/// Präfixcode: Tabelle für die ersten Bits (Zeichen · 16 + Länge); gibt es
/// längere Codes, dahinter die Anzahl je Länge und die Zeichen der Reihe nach.
struct Baum {
    maske: usize,
    v: Vec<u16>,
}

/// Eintrag der Tabelle: Der Code ist länger.
const LANG: u16 = 15;
/// Grösstes Alphabet: Grün, Längen und Farbspeicher.
const ZEICHEN: usize = 280 + 2048;

impl Baum {
    /// Aus den Codelängen; ein unvollständiger Code ist ein Fehler.
    fn neu(laengen: &[u8], max_bits: usize) -> Result<Baum, Fehler> {
        let mut anzahl = [0u16; 16];
        laengen.iter().for_each(|&l| anzahl[usize::from(l)] += 1);
        anzahl[0] = 0;
        let alle: usize = anzahl.iter().map(|&n| usize::from(n)).sum();
        if alle == 1 {
            // einziges Zeichen: kostet kein Bit
            let z = laengen.iter().position(|&l| l != 0).unwrap_or(0);
            return Ok(Baum { maske: 0, v: vec![(z as u16) << 4] });
        }
        let laengste = anzahl.iter().rposition(|&n| n != 0).unwrap_or(0);
        let bits = laengste.min(max_bits);
        let tafel = 1usize << bits;
        // je Länge: nächster Code und nächster Platz in der Zeichenliste
        let (mut code, mut platz) = ([0usize; 17], [0usize; 17]);
        for l in 1..16 {
            code[l + 1] = (code[l] + usize::from(anzahl[l])) << 1;
            platz[l + 1] = platz[l] + usize::from(anzahl[l]);
        }
        if code[16] != 1 << 16 {
            return Err(Fehler::Format);
        }
        let mut v = vec![LANG; tafel + if laengste > bits { 16 + alle } else { 0 }];
        if laengste > bits {
            v[tafel..tafel + 16].copy_from_slice(&anzahl);
        }
        for (z, &l) in laengen.iter().enumerate().filter(|z| *z.1 != 0) {
            let l = usize::from(l);
            if l <= bits {
                let ab = ((code[l] as u32).reverse_bits() >> (32 - l)) as usize;
                v[ab..tafel].iter_mut().step_by(1 << l).for_each(|e| *e = (z << 4 | l) as u16);
            }
            if laengste > bits {
                v[tafel + 16 + platz[l]] = z as u16;
            }
            code[l] += 1;
            platz[l] += 1;
        }
        Ok(Baum { maske: tafel - 1, v })
    }
}

impl<'a> Lsb<'a> {
    fn neu(d: &'a [u8], frei: u64) -> Lsb<'a> {
        Lsb { d, pos: 0, wert: 0, n: 0, frei }
    }

    /// Mindestens 24 Bits bereitstellen.
    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn fuellen(&mut self) {
        if let Some(b) = self.d.get(self.pos..self.pos + 4) {
            self.wert |= u32::from_le_bytes([b[0], b[1], b[2], b[3]]) << self.n;
            self.pos += (31 - self.n as usize) >> 3;
            self.n |= 24;
        } else {
            while self.n <= 24 {
                self.wert |= u32::from(self.d.get(self.pos).copied().unwrap_or(0)) << self.n;
                self.pos += 1;
                self.n += 8;
            }
        }
    }

    fn ende(&self) -> bool {
        self.pos * 8 - self.n as usize > self.d.len() * 8
    }

    /// `n` ≤ 24 Bits.
    fn bits(&mut self, n: u32) -> u32 {
        if self.n < n {
            self.fuellen();
        }
        let v = self.wert & ((1 << n) - 1);
        self.wert >>= n;
        self.n -= n;
        v
    }

    #[inline(never)]
    fn belegen(&mut self, bytes: usize) -> Result<(), Fehler> {
        self.frei = self.frei.checked_sub(bytes as u64).ok_or(Fehler::ZuGross)?;
        Ok(())
    }

    #[inline(never)]
    #[cfg_attr(target_os = "espidf", optimize(speed))]
    fn zeichen(&mut self, b: &Baum) -> usize {
        if self.n < 15 {
            self.fuellen();
        }
        let e = b.v[self.wert as usize & b.maske];
        if e == LANG {
            return self.zeichen_lang(b);
        }
        self.wert >>= e & 15;
        self.n -= u32::from(e & 15);
        usize::from(e >> 4)
    }

    /// Code, der nicht in die Tabelle passt: Bit für Bit.
    #[inline(never)]
    fn zeichen_lang(&mut self, b: &Baum) -> usize {
        let rest = &b.v[b.maske + 1..];
        let (mut code, mut erste, mut i) = (0usize, 0usize, 16usize);
        for &n in &rest[1..16] {
            code |= self.bits(1) as usize;
            let n = usize::from(n);
            if code < erste + n {
                return usize::from(rest[i + code - erste]);
            }
            i += n;
            erste = (erste + n) << 1;
            code <<= 1;
        }
        0
    }

    /// Länge oder Abstand: Zeichen mit angehängten Bits.
    #[inline(never)]
    fn weite(&mut self, z: usize) -> usize {
        if z < 4 {
            return z + 1;
        }
        let n = (z as u32 - 2) >> 1;
        ((2 + (z & 1)) << n) + self.bits(n) as usize + 1
    }

    /// Einen Präfixcode über `n` Zeichen lesen.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn code(&mut self, n: usize, max_bits: usize) -> Result<Baum, Fehler> {
        let mut puffer = [0u8; ZEICHEN];
        let laengen = &mut puffer[..n];
        if self.bits(1) == 1 {
            // ein oder zwei Zeichen direkt
            let zwei = self.bits(1) == 1;
            let kurz = self.bits(1) == 0;
            let z = self.bits(if kurz { 1 } else { 8 }) as usize;
            *laengen.get_mut(z).ok_or(Fehler::Format)? = 1;
            if zwei {
                let z = self.bits(8) as usize;
                *laengen.get_mut(z).ok_or(Fehler::Format)? = 1;
            }
        } else {
            const ORDNUNG: [u8; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
            let mut l = [0u8; 19];
            let k = self.bits(4) as usize + 4;
            for &o in &ORDNUNG[..k] {
                l[usize::from(o)] = self.bits(3) as u8;
            }
            let b = Baum::neu(&l, 7)?;
            let mut uebrig = n;
            if self.bits(1) == 1 {
                let k = 2 + 2 * self.bits(3);
                uebrig = 2 + self.bits(k) as usize;
            }
            let (mut i, mut letzte) = (0, 8u8);
            while i < n && uebrig > 0 {
                uebrig -= 1;
                let z = self.zeichen(&b);
                let (wert, mal) = match z {
                    16 => (letzte, 3 + self.bits(2) as usize),
                    17 => (0, 3 + self.bits(3) as usize),
                    18 => (0, 11 + self.bits(7) as usize),
                    _ => (z as u8, 1),
                };
                laengen.get_mut(i..i + mal).ok_or(Fehler::Format)?.fill(wert);
                i += mal;
                if z < 16 && z != 0 {
                    letzte = z as u8;
                }
            }
        }
        if self.ende() {
            return Err(Fehler::Format);
        }
        let b = Baum::neu(laengen, max_bits)?;
        self.belegen(b.v.len() * 2 + 16)?;
        Ok(b)
    }

    /// Ein Bild aus `w` × `h` Werten. Nur das Hauptbild hat Gruppen von
    /// Codes; sein Speicher (`platz` Werte) ist schon mitgerechnet.
    fn bild(&mut self, w: usize, h: usize, platz: usize) -> Result<Vec<u32>, Fehler> {
        let haupt = platz != 0;
        let mut farben = 0usize;
        let mut schieben = 0;
        if self.bits(1) == 1 {
            let n = self.bits(4);
            if !(1..=11).contains(&n) {
                return Err(Fehler::Format);
            }
            farben = 1 << n;
            schieben = 32 - n;
        }
        let (mut kachel, mut karte) = (31, Vec::new());
        if haupt && self.bits(1) == 1 {
            kachel = self.bits(3) + 2;
            karte = self.bild(w.div_ceil(1 << kachel), h.div_ceil(1 << kachel), 0)?;
        }
        let karte_w = w.div_ceil(1 << kachel);
        let gruppe = |v: u32| (v >> 8 & 0xFFFF) as usize;
        let anzahl = karte.iter().map(|&v| gruppe(v) + 1).max().unwrap_or(1);
        // (jede braucht fünf Codes zu mindestens 4 Bits: Ein paar Bytes sollen
        // nicht nach Megabytes verlangen)
        if anzahl * 20 > (self.d.len() + 8).saturating_sub(self.pos) * 8 {
            return Err(Fehler::Format);
        }
        self.belegen(anzahl * size_of::<[Baum; 5]>())?;
        // viele Gruppen: kleinere Tabellen
        let max_bits = if anzahl > 64 { 6 } else { 8 };
        let mut codes = Vec::new();
        codes.try_reserve_exact(anzahl).map_err(|_| Fehler::ZuGross)?;
        for _ in 0..anzahl {
            let mut c = [const { Baum { maske: 0, v: Vec::new() } }; 5];
            for (c, n) in c.iter_mut().zip([280 + farben, 256, 256, 256, 40]) {
                *c = self.code(n, max_bits)?;
            }
            codes.push(c);
        }
        let n = w * h;
        if !haupt {
            self.belegen(n * 4)?;
        }
        let mut px = vec![0u32; platz.max(n)];
        let mut speicher = vec![0u32; farben];
        let merken = |speicher: &mut [u32], p: u32| {
            if let Some(s) = speicher.get_mut((p.wrapping_mul(0x1E35_A7BD) >> (schieben & 31)) as usize) {
                *s = p;
            }
        };
        let maske = (1usize << kachel) - 1;
        let (mut i, mut x, mut y) = (0, 0, 0);
        let mut c = &codes[0];
        let mut neu = true;
        while i < n {
            if (neu || x & maske == 0) && !karte.is_empty() {
                c = &codes[gruppe(karte[(y >> kachel) * karte_w + (x >> kachel)])];
            }
            neu = false;
            let z = self.zeichen(&c[0]);
            if (256..280).contains(&z) {
                let laenge = self.weite(z - 256);
                let z = self.zeichen(&c[4]);
                let mut weg = self.weite(z);
                if weg > NAHE.len() {
                    weg -= NAHE.len();
                } else {
                    let lage = usize::from(NAHE[weg - 1]);
                    weg = ((lage >> 4) * w + 8).saturating_sub(lage & 15).max(1);
                }
                if weg > i || laenge > n - i || self.ende() {
                    return Err(Fehler::Format);
                }
                for k in i..i + laenge {
                    let p = px[k - weg];
                    px[k] = p;
                    merken(&mut speicher, p);
                }
                i += laenge;
                x += laenge;
                while x >= w {
                    x -= w;
                    y += 1;
                }
                neu = true;
                continue;
            }
            let p = if z < 256 {
                let r = self.zeichen(&c[1]);
                let b = self.zeichen(&c[2]);
                let a = self.zeichen(&c[3]);
                (a << 24 | r << 16 | z << 8 | b) as u32
            } else {
                speicher[z - 280]
            };
            px[i] = p;
            merken(&mut speicher, p);
            i += 1;
            x += 1;
            if x == w {
                (x, y) = (0, y + 1);
                if i < n && self.ende() {
                    return Err(Fehler::Format);
                }
            }
        }
        Ok(px)
    }
}

/// Je Kanal addieren (ohne Übertrag).
#[inline]
fn plus(a: u32, b: u32) -> u32 {
    (a & 0xFF00_FF00).wrapping_add(b & 0xFF00_FF00) & 0xFF00_FF00 | (a & 0xFF_00FF) + (b & 0xFF_00FF) & 0xFF_00FF
}

/// Je Kanal der Mittelwert.
#[inline]
fn halb(a: u32, b: u32) -> u32 {
    ((a ^ b) >> 1 & 0x7F7F_7F7F) + (a & b)
}

/// Vorhersage eines Punkts aus dem linken und denen darüber (4.1).
#[inline]
fn vorhersage(art: u32, l: u32, o: u32, ol: u32, or: u32) -> u32 {
    let k = |v: u32, s: u32| (v >> s & 255) as i32;
    match art {
        1 => l,
        2 => o,
        3 => or,
        4 => ol,
        5 => halb(halb(l, or), o),
        6 => halb(l, ol),
        7 => halb(l, o),
        8 => halb(ol, o),
        9 => halb(o, or),
        10 => halb(halb(l, ol), halb(o, or)),
        11 => {
            let mut naeher = 0;
            for s in [0, 8, 16, 24] {
                naeher += (k(l, s) - k(ol, s)).abs() - (k(o, s) - k(ol, s)).abs();
            }
            if naeher <= 0 { o } else { l }
        }
        12 | 13 => {
            let mut v = 0;
            for s in [24, 16, 8, 0] {
                let (l, o, ol) = (k(l, s), k(o, s), k(ol, s));
                let m = (l + o) >> 1;
                v = v << 8 | u32::from(klemmen(if art == 12 { l + o - ol } else { m + (m - ol) / 2 }));
            }
            v
        }
        _ => 0xFF00_0000,
    }
}

/// Verlustfreies Bild (ohne die 5 Byte Kopf) als 0xAARRGGBB.
#[inline(never)]
fn vp8l(s: &mut Lsb, w: usize, h: usize) -> Result<Vec<u32>, Fehler> {
    let mut schritte = Vec::new();
    let (mut breite, mut gesehen) = (w, 0);
    while s.bits(1) == 1 {
        let art = s.bits(2);
        if gesehen >> art & 1 == 1 {
            return Err(Fehler::Format);
        }
        gesehen |= 1 << art;
        let (kachel, daten) = match art {
            0 | 1 => {
                let k = s.bits(3) + 2;
                (k, s.bild(breite.div_ceil(1 << k), h.div_ceil(1 << k), 0)?)
            }
            2 => (0, Vec::new()),
            _ => {
                let n = s.bits(8) as usize + 1;
                let mut palette = s.bild(n, 1, 0)?;
                for i in 1..n {
                    palette[i] = plus(palette[i], palette[i - 1]);
                }
                let k = match n {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                (k, palette)
            }
        };
        schritte.push((art, kachel, breite, daten));
        if art == 3 {
            breite = breite.div_ceil(1 << kachel);
        }
    }
    let mut px = s.bild(breite, h, w * h)?;
    while let Some((art, kachel, w, daten)) = schritte.pop() {
        umkehren(&mut px, w, h, art, kachel, &daten);
    }
    Ok(px)
}

/// Einen Schritt des Kodierers an Ort und Stelle umkehren (4). `daten`:
/// eine Angabe je Kachel bzw. die Palette.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn umkehren(px: &mut [u32], w: usize, h: usize, art: u32, kachel: u32, daten: &[u32]) {
    let kachel_w = w.div_ceil(1 << kachel);
    let maske = (1usize << kachel) - 1;
    let aus = |d: &[u32], i: usize| d.get(i).copied().unwrap_or(0);
    // die Palette von hinten: Gelesen wird nie hinter dem Schreiben
    let um = |i: usize, n: usize| if art == 3 { n - 1 - i } else { i };
    for i in 0..h {
        let y = um(i, h);
        for i in 0..w {
            let x = um(i, w);
            let i = y * w + x;
            let kachel_i = (y >> kachel) * kachel_w + (x >> kachel);
            let p = aus(px, i);
            let neu = match art {
                0 => {
                    let (l, o) = (aus(px, i.wrapping_sub(1)), aus(px, i.wrapping_sub(w)));
                    let v = match (x, y) {
                        (0, 0) => 0xFF00_0000,
                        (_, 0) => l,
                        (0, _) => o,
                        // rechts aussen: der erste Punkt dieser Zeile
                        _ => vorhersage(aus(daten, kachel_i) >> 8 & 15, l, o, aus(px, i - w - 1), aus(px, i - w + 1)),
                    };
                    plus(p, v)
                }
                1 => {
                    let k = aus(daten, kachel_i);
                    let anteil = |k: u32, f: u32| i32::from(k as u8 as i8) * i32::from(f as u8 as i8) >> 5;
                    let r = (p >> 16).wrapping_add(anteil(k, p >> 8) as u32) & 255;
                    let b = p.wrapping_add((anteil(k >> 8, p >> 8) + anteil(k >> 16, r)) as u32) & 255;
                    p & 0xFF00_FF00 | r << 16 | b
                }
                2 => plus(p, (p >> 8 & 255) * 0x1_0001),
                _ => {
                    let bits = 8 >> kachel;
                    let p = aus(px, y * kachel_w + (x >> kachel)) >> 8 & 255;
                    aus(daten, (p >> ((x & maske) as u32 * bits) & ((1 << bits) - 1)) as usize)
                }
            };
            if let Some(p) = px.get_mut(i) {
                *p = neu;
            }
        }
    }
}

// =================================================================== VP8

/// Arithmetischer Dekoder (RFC 6386, 7). Hinter dem Ende stehen Nullen.
struct Bool<'a> {
    d: &'a [u8],
    wert: u32,
    /// Bereich − 1
    bereich: u32,
    /// Bits in `wert` unter den 8, die gerade verglichen werden
    n: i32,
    ende: bool,
}

impl<'a> Bool<'a> {
    fn neu(d: &'a [u8]) -> Bool<'a> {
        Bool { d, wert: 0, bereich: 254, n: -8, ende: false }
    }

    #[inline(never)]
    fn laden(&mut self) {
        if let Some((b, rest)) = self.d.split_first_chunk::<3>() {
            self.wert = self.wert << 24 | u32::from_be_bytes([0, b[0], b[1], b[2]]);
            self.n += 24;
            self.d = rest;
        } else {
            let b = self.d.split_first();
            self.ende |= b.is_none();
            self.wert = self.wert << 8 | b.map_or(0, |b| u32::from(*b.0));
            self.n += 8;
            self.d = b.map_or(&[], |b| b.1);
        }
    }

    /// Ein Bit, das mit Wahrscheinlichkeit `p` / 256 null ist.
    #[inline(always)]
    fn bit(&mut self, p: u8) -> bool {
        if self.n < 0 {
            self.laden();
        }
        let grenze = self.bereich * u32::from(p) >> 8;
        let eins = self.wert >> self.n > grenze;
        if eins {
            self.wert -= (grenze + 1) << self.n;
            self.bereich -= grenze + 1;
        } else {
            self.bereich = grenze;
        }
        while self.bereich < 127 {
            self.bereich = self.bereich * 2 + 1;
            self.n -= 1;
        }
        eins
    }

    /// Dasselbe als Aufruf: Köpfe und Arten, wo Kürze zählt.
    #[inline(never)]
    fn wahl(&mut self, p: u8) -> bool {
        self.bit(p)
    }

    #[inline(never)]
    fn zahl(&mut self, n: u32) -> i32 {
        (0..n).fold(0, |v, _| v << 1 | i32::from(self.wahl(128)))
    }

    /// `n` Bits und Vorzeichen.
    fn mit_vorzeichen(&mut self, n: u32) -> i32 {
        let v = self.zahl(n);
        if self.zahl(1) == 1 { -v } else { v }
    }

    /// Dasselbe, wenn es dasteht, sonst 0.
    fn vielleicht(&mut self, n: u32) -> i32 {
        if self.zahl(1) == 1 { self.mit_vorzeichen(n) } else { 0 }
    }
}

/// Lage der Koeffizienten im Block.
const ZICKZACK: [u8; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
/// Band der Wahrscheinlichkeiten je Stelle.
const BAND: [u8; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];

/// Koeffizienten eines Blocks ab Stelle `n` (13.2), schon mit der
/// Schrittweite vervielfacht. Rückgabe: Stelle hinter dem letzten.
#[cfg_attr(target_os = "espidf", optimize(speed))]
#[inline(never)]
fn koeffizienten(b: &mut Bool, art: &[[[u8; 11]; 3]; 8], umfeld: usize, schritt: [i32; 2], ab: usize, aus: &mut [i32; 16]) -> usize {
    /// Bits der grossen Werte (13.2, Klassen 1 bis 6)
    static GROSS: [[u8; 12]; 6] = [
        [159, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [165, 145, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [173, 148, 140, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [176, 155, 140, 135, 0, 0, 0, 0, 0, 0, 0, 0],
        [180, 157, 141, 134, 130, 0, 0, 0, 0, 0, 0, 0],
        [254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129, 0],
    ];
    let mut n = ab;
    let mut p = &art[usize::from(BAND[n])][umfeld];
    while n < 16 {
        if !b.bit(p[0]) {
            return n;
        }
        while !b.bit(p[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = &art[usize::from(BAND[n])][0];
        }
        let v = if !b.bit(p[2]) {
            1
        } else if !b.wahl(p[3]) {
            // ab hier selten: Aufrufe statt eingesetzter Code
            if !b.wahl(p[4]) { 2 } else { 3 + i32::from(b.wahl(p[5])) }
        } else {
            // Klasse und ihre Bits; die Klasse k beginnt bei 3 + 2 << k
            let k = if !b.wahl(p[6]) {
                usize::from(b.wahl(p[7]))
            } else {
                let hoch = usize::from(b.wahl(p[8]));
                2 + 2 * hoch + usize::from(b.wahl(p[9 + hoch]))
            };
            GROSS[k].iter().take_while(|p| **p != 0).fold(0, |v, &p| v << 1 | i32::from(b.wahl(p))) + 3 + (2 << k)
        };
        // 16 Bit, wie es das Format vorsieht: So bleibt die Rückrechnung
        // auch bei verfälschten Dateien im Bereich
        let wert = (v * schritt[usize::from(n > 0)]) as i16;
        aus[usize::from(ZICKZACK[n])] = i32::from(if b.bit(128) { wert.wrapping_neg() } else { wert });
        n += 1;
        p = &art[usize::from(BAND[n])][if v > 1 { 2 } else { 1 }];
    }
    16
}

#[inline]
fn klemmen(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Rücktransformation (14.3) auf den 4 × 4-Block ab `i` addieren.
#[cfg_attr(target_os = "espidf", optimize(speed))]
#[inline(never)]
fn addieren(p: &mut [u8], i: usize, s: usize, k: &[i32; 16]) {
    let a = |v: i32| (v.wrapping_mul(20091) >> 16) + v;
    let b = |v: i32| v.wrapping_mul(35468) >> 16;
    let gang = |[e0, e1, e2, e3]: [i32; 4]| {
        let (s0, s1) = (e0 + e2, e0 - e2);
        let (t0, t1) = (a(e1) + b(e3), b(e1) - a(e3));
        [s0 + t0, s1 + t1, s1 - t1, s0 - t0]
    };
    let spalten: [[i32; 4]; 4] = core::array::from_fn(|x| gang([k[x], k[4 + x], k[8 + x], k[12 + x]]));
    for y in 0..4 {
        let z = gang([spalten[0][y] + 4, spalten[1][y], spalten[2][y], spalten[3][y]]);
        for (p, v) in p[i + y * s..][..4].iter_mut().zip(z) {
            *p = klemmen(i32::from(*p) + (v >> 3));
        }
    }
}

/// Rücktransformation der Gleichanteile (14.3).
fn gleichanteile(k: &mut [i32; 16]) {
    let gang = |[e0, e1, e2, e3]: [i32; 4]| {
        let (a, b, c, d) = (e0 + e3, e1 + e2, e1 - e2, e0 - e3);
        [a + b, d + c, a - b, d - c]
    };
    let spalten: [[i32; 4]; 4] = core::array::from_fn(|x| gang([k[x], k[4 + x], k[8 + x], k[12 + x]]));
    for (y, z) in k.chunks_exact_mut(4).enumerate() {
        z.copy_from_slice(&gang([spalten[0][y] + 3, spalten[1][y], spalten[2][y], spalten[3][y]]));
        z.iter_mut().for_each(|v| *v = i32::from((*v >> 3) as i16));
    }
}

/// Arten der Vorhersage (Reihenfolge der Tabelle [`ARTEN`]); für ganze
/// Blöcke gelten die ersten vier, V und H ohne Glätten.
const DC: u8 = 0;
const TM: u8 = 1;
const V: u8 = 2;
const H: u8 = 3;

/// 4 × 4-Vorhersage aus der Kante L L L K J I X A … H H: ab dieser Stelle drei
/// Punkte gewichtet, mit `Z +` zwei. Ab Art 2 (VE).
const Z: u8 = 16;
#[rustfmt::skip]
static KANTE: [[u8; 16]; 8] = [
    [6, 7, 8, 9, 6, 7, 8, 9, 6, 7, 8, 9, 6, 7, 8, 9],
    [4, 4, 4, 4, 3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1],
    [5, 6, 7, 8, 4, 5, 6, 7, 3, 4, 5, 6, 2, 3, 4, 5],
    [Z + 6, Z + 7, Z + 8, Z + 9, 5, 6, 7, 8, 4, Z + 6, Z + 7, Z + 8, 3, 5, 6, 7],
    [7, 8, 9, 10, 8, 9, 10, 11, 9, 10, 11, 12, 10, 11, 12, 13],
    [Z + 7, Z + 8, Z + 9, Z + 10, 7, 8, 9, 10, Z + 8, Z + 9, Z + 10, 11, 8, 9, 10, 12],
    [Z + 5, 5, 6, 7, Z + 4, 4, Z + 5, 5, Z + 3, 3, Z + 4, 4, Z + 2, 2, Z + 3, 3],
    [Z + 4, 3, Z + 3, 2, Z + 3, 2, Z + 2, 1, Z + 2, 1, 0, 0, 0, 0, 0, 0],
];

/// Zeilen vor dem laufenden Makroblock: Das Filter ändert davon noch drei
/// und liest vier.
const VOR: usize = 8;

/// Eine Farbebene: die Zeilen der laufenden Makroblockreihe und [`VOR`]
/// davor; links eine Spalte Rand.
struct Ebene {
    p: Vec<u8>,
    s: usize,
    /// Kante eines Makroblocks: 16 oder 8
    n: usize,
    /// ungefilterte Zeile über der Reihe: Ecke, Zeile, 4 Punkte rechts davon
    oben: Vec<u8>,
}

impl Ebene {
    fn neu(bloecke: usize, n: usize) -> Ebene {
        let s = bloecke * n + 1;
        Ebene { p: vec![129; s * (VOR + n)], s, n, oben: vec![127; s + 4] }
    }

    /// Ganzen Block ab Spalte `x` vorhersagen (12.2). `rand`: Nachbarn
    /// oben und links vorhanden.
    #[inline(never)]
    fn ganz(&mut self, x: usize, art: u8, rand: (bool, bool)) {
        let (n, s) = (self.n, self.s);
        let ab = VOR * s + 1 + x;
        let (ecke, oben) = (i32::from(self.oben[x]), &self.oben[x + 1..][..n]);
        let mut dc = 128;
        if art == DC && (rand.0 || rand.1) {
            let o: usize = if rand.0 { oben.iter().map(|&v| usize::from(v)).sum() } else { 0 };
            let l: usize = if rand.1 { (0..n).map(|y| usize::from(self.p[ab + y * s - 1])).sum() } else { 0 };
            let teiler = if rand.0 && rand.1 { 2 * n } else { n };
            dc = ((o + l + teiler / 2) / teiler) as u8;
        }
        for y in 0..n {
            let (links, zeile) = self.p[ab + y * s - 1..][..n + 1].split_at_mut(1);
            match art {
                DC => zeile.fill(dc),
                V => zeile.copy_from_slice(oben),
                H => zeile.fill(links[0]),
                _ => zeile.iter_mut().zip(oben).for_each(|(z, &o)| *z = klemmen(i32::from(o) + i32::from(links[0]) - ecke)),
            }
        }
    }

    /// 4 × 4-Block (`bx`, `by`) des Makroblocks ab Spalte `x` vorhersagen (12.3).
    #[inline(never)]
    fn klein(&mut self, x: usize, (bx, by): (usize, usize), art: u8) {
        let s = self.s;
        let ab = (VOR + 4 * by) * s + 1 + x + 4 * bx;
        let mut e = [0u8; 16];
        for (k, e) in e[2..6].iter_mut().enumerate() {
            *e = self.p[ab + (3 - k) * s - 1];
        }
        let o = x + 4 * bx;
        e[6..15].copy_from_slice(if by == 0 { &self.oben[o..o + 9] } else { &self.p[ab - s - 1..][..9] });
        if bx == 3 {
            // rechts daneben ist noch nichts: für alle vier Reihen die Zeile
            // über dem nächsten Makroblock
            e[11..15].copy_from_slice(&self.oben[x + 17..x + 21]);
        }
        (e[0], e[1], e[15]) = (e[2], e[2], e[14]);
        let w = |k: usize| i32::from(e[k]);
        let dc = ((e[2..6].iter().chain(&e[7..11]).map(|&v| i32::from(v)).sum::<i32>() + 4) >> 3) as u8;
        for y in 0..4 {
            for (k, z) in self.p[ab + y * s..][..4].iter_mut().enumerate() {
                *z = match art {
                    DC => dc,
                    TM => klemmen(w(7 + k) + w(5 - y) - w(6)),
                    _ => {
                        let q = KANTE[usize::from(art - 2) & 7][4 * y + k];
                        let i = usize::from(q & 15);
                        (if q >= Z { (w(i) + w(i + 1) + 1) >> 1 } else { (w(i) + 2 * w(i + 1) + w(i + 2) + 2) >> 2 }) as u8
                    }
                };
            }
        }
    }

    /// Ungefilterte unterste Zeile für die nächste Reihe merken.
    #[inline(never)]
    fn merken(&mut self) {
        let s = self.s;
        self.oben[0] = 129;
        self.oben[1..s].copy_from_slice(&self.p[(VOR + self.n - 1) * s + 1..][..s - 1]);
        let letzter = self.oben[s - 1];
        self.oben[s..].fill(letzter);
    }

    /// Filter um den Makroblock in Spalte `x` (15): Kanten links und oben
    /// (`rand`), mit `innen` auch zwischen den 4 × 4-Blöcken.
    #[inline(never)]
    fn filtern(&mut self, x: usize, rand: (bool, bool), innen: bool, f: &Filter) {
        let (n, s) = (self.n, self.s);
        let ab = VOR * s + 1 + x;
        for (quer, laengs, rand) in [(1, s, rand.1), (s, 1, rand.0)] {
            if rand {
                kante(&mut self.p, ab, quer, laengs, n, f, true);
            }
            for k in (4..if innen { n } else { 0 }).step_by(4) {
                kante(&mut self.p, ab + k * quer, quer, laengs, n, f, false);
            }
        }
    }

    /// Zeile `y` der laufenden Reihe (`y` ab −[`VOR`], hier schon dazugezählt).
    fn zeile(&self, y: usize, w: usize) -> &[u8] {
        &self.p[y * self.s + 1..][..w]
    }
}

/// Stärke des Filters für einen Makroblock.
struct Filter {
    einfach: bool,
    /// Grenze an den Kanten zwischen 4 × 4-Blöcken; zwischen Makroblöcken 4 mehr
    grenze: i32,
    innen: i32,
    hoch: i32,
}

#[inline]
fn setzen(a: &mut [u8], i: usize, v: i32) {
    if let Some(p) = a.get_mut(i) {
        *p = klemmen(v);
    }
}

/// Eine Kante filtern: `n` Punkte ab `i` im Abstand `laengs`, quer dazu `q`.
#[cfg_attr(target_os = "espidf", optimize(speed))]
fn kante(p: &mut [u8], mut i: usize, q: usize, laengs: usize, n: usize, f: &Filter, rand: bool) {
    let grenze = 2 * (f.grenze + if rand { 4 } else { 0 }) + 1;
    for _ in 0..n {
        let a = &mut p[i - 4 * q..i + 3 * q + 1];
        i += laengs;
        let w = |k: usize| i32::from(a.get(k * q).copied().unwrap_or(0));
        let (p1, p0, q0, q1) = (w(2), w(3), w(4), w(5));
        if 4 * (p0 - q0).abs() + (p1 - q1).abs() > grenze {
            continue;
        }
        let mut hoch = true;
        let (mut p2, mut q2) = (0, 0);
        if !f.einfach {
            (p2, q2) = (w(1), w(6));
            let glatt = |a: i32, b: i32| (a - b).abs() <= f.innen;
            if !(glatt(w(0), p2) && glatt(p2, p1) && glatt(p1, p0) && glatt(q0, q1) && glatt(q1, q2) && glatt(q2, w(7))) {
                continue;
            }
            hoch = (p1 - p0).abs() > f.hoch || (q1 - q0).abs() > f.hoch;
        }
        let aussen = if hoch || rand { (p1 - q1).clamp(-128, 127) } else { 0 };
        let d = (3 * (q0 - p0) + aussen).clamp(-128, 127);
        if rand && !hoch {
            for (k, (vorn, hinten)) in [(p0, q0), (p1, q1), (p2, q2)].into_iter().enumerate() {
                let v = (d * (27 - 9 * k as i32) + 63) >> 7;
                setzen(a, (3 - k) * q, vorn + v);
                setzen(a, (4 + k) * q, hinten - v);
            }
        } else {
            let (v, u) = ((d + 4).min(127) >> 3, (d + 3).min(127) >> 3);
            setzen(a, 3 * q, p0 + u);
            setzen(a, 4 * q, q0 - v);
            if !hoch {
                let v = (v + 1) >> 1;
                setzen(a, 2 * q, p1 + v);
                setzen(a, 5 * q, q1 - v);
            }
        }
    }
}

/// Was Makroblöcke untereinander bzw. nebeneinander wissen müssen, als
/// Bytes: Blöcke mit Koeffizienten (4 × Y, 2 × U, 2 × V, Gleichanteile), ab
/// hier die Arten der 4 × 4-Blöcke, dann Stärke des Filters und ob innen.
const ARTEN_AB: usize = 9;
const FILTER_AB: usize = 13;
const UMFELD: usize = 15;

/// Schrittweiten und Filter eines Segments.
#[derive(Clone, Copy, Default)]
struct Segment {
    y: [i32; 2],
    gleich: [i32; 2],
    uv: [i32; 2],
    /// Filterstärke für ganze Blöcke und für 4 × 4
    filter: [i32; 2],
}

/// Kopf des Einzelbilds (9.2 bis 9.11).
struct Kopf {
    /// Wahrscheinlichkeiten der Segmentnummer, wenn sie je Block dasteht
    karte: Option<[u8; 3]>,
    segmente: [Segment; 4],
    einfach: bool,
    /// Filter überhaupt eingeschaltet
    filter: bool,
    schaerfe: i32,
    teile: usize,
    koeff: Koeff,
    /// Wahrscheinlichkeit, dass ein Block Koeffizienten hat (falls angegeben)
    leer: Option<u8>,
}

#[cfg_attr(target_os = "espidf", optimize(size))]
#[inline(never)]
fn kopf_lesen(b: &mut Bool) -> Kopf {
    b.zahl(2); // Farbraum, Klemmen: hier ohne Bedeutung
    let segmente = b.zahl(1) == 1;
    let (mut karte, mut absolut) = (None, false);
    let mut werte = [[0i32; 4]; 2];
    if segmente {
        let mit_karte = b.zahl(1) == 1;
        if b.zahl(1) == 1 {
            absolut = b.zahl(1) == 1;
            for (w, bits) in werte.iter_mut().zip([7, 6]) {
                w.iter_mut().for_each(|w| *w = b.vielleicht(bits));
            }
        }
        if mit_karte {
            let mut p = [255u8; 3];
            for p in &mut p {
                if b.zahl(1) == 1 {
                    *p = b.zahl(8) as u8;
                }
            }
            karte = Some(p);
        }
    }
    let einfach = b.zahl(1) == 1;
    let staerke = b.zahl(6);
    let schaerfe = b.zahl(3);
    // Zuschläge: Einzelbild und 4 × 4 (die übrigen gelten nur im Video)
    let mut zuschlag = [0i32; 8];
    if b.zahl(1) == 1 && b.zahl(1) == 1 {
        zuschlag.iter_mut().for_each(|z| *z = b.vielleicht(6));
    }
    let teile = 1 << b.zahl(2);
    let basis = b.zahl(7);
    // Zuschläge: Y (Gleichanteil), Gleichanteile (beide), Farbe (beide)
    let mut mehr = [0i32; 5];
    mehr.iter_mut().for_each(|m| *m = b.vielleicht(4));
    let mut segmente = [Segment::default(); 4];
    for (i, s) in segmente.iter_mut().enumerate() {
        let q = werte[0][i] + if absolut { 0 } else { basis };
        let stufe = |d: i32, max: i32| (q + d).clamp(0, max) as usize & 127;
        let ac = |d: i32| i32::from(SCHRITT_AC[stufe(d, 127)]);
        let f = (werte[1][i] + if absolut { 0 } else { staerke }).clamp(0, 63) + zuschlag[0];
        s.y = [i32::from(SCHRITT_DC[stufe(mehr[0], 127)]), ac(0)];
        s.gleich = [i32::from(SCHRITT_DC[stufe(mehr[1], 127)]) * 2, (ac(mehr[2]) * 155 / 100).max(8)];
        s.uv = [i32::from(SCHRITT_DC[stufe(mehr[3], 117)]), ac(mehr[4])];
        s.filter = [f.clamp(0, 63), (f + zuschlag[4]).clamp(0, 63)];
    }
    b.zahl(1); // gilt nur für folgende Bilder
    let mut koeff = KOEFF;
    let mut neu = KOEFF_NEU.iter();
    let mut naechster = neu.next();
    let mut davor = 0;
    for k in koeff.as_flattened_mut().as_flattened_mut().as_flattened_mut() {
        let mut p = 255;
        match naechster {
            Some(&(n, wert)) if n == davor => {
                p = wert;
                davor = 0;
                naechster = neu.next();
            }
            _ => davor += 1,
        }
        if b.wahl(p) {
            *k = b.zahl(8) as u8;
        }
    }
    let leer = (b.zahl(1) == 1).then(|| b.zahl(8) as u8);
    Kopf { karte, segmente, einfach, filter: staerke != 0, schaerfe, teile, koeff, leer }
}

/// Art eines 4 × 4-Blocks (11.2).
fn art_lesen(b: &mut Bool, p: &[u8; 9]) -> u8 {
    // Baum: Paare (null, eins); ab 16 ein Blatt
    const BAUM: [u8; 18] = [16, 1, 17, 2, 18, 3, 4, 6, 19, 5, 20, 21, 22, 7, 23, 8, 24, 25];
    let mut i = 0;
    loop {
        let k = BAUM[2 * i + usize::from(b.wahl(p[i]))];
        if k >= 16 {
            return k - 16;
        }
        i = usize::from(k);
    }
}

/// Einzelbild dekodieren und zeilenweise an `m` geben. In `px` steht schon
/// die Deckkraft.
#[inline(never)]
fn vp8(d: &[u8], w: usize, h: usize, m: &mut Mittel, px: &mut [u32]) -> Result<(), Fehler> {
    let kennung = le(d, 0, 3).ok_or(Fehler::Format)?;
    if kennung & 1 != 0 || kennung >> 1 & 7 > 3 || d.get(3..6) != Some(&[0x9D, 1, 0x2A]) {
        return Err(Fehler::Format);
    }
    let (erster, rest) = d[10..].split_at_checked(kennung as usize >> 5).ok_or(Fehler::Format)?;
    let mut b = Bool::neu(erster);
    let kopf = kopf_lesen(&mut b);
    let mut daten = rest.get(3 * (kopf.teile - 1)..).ok_or(Fehler::Format)?;
    let mut teile = [(); 8].map(|_| Bool::neu(&[]));
    for (i, t) in teile[..kopf.teile].iter_mut().enumerate() {
        // das letzte Stück reicht bis zum Ende
        let n = le(rest, 3 * i, 3).filter(|_| i + 1 < kopf.teile).map_or(daten.len(), |n| (n as usize).min(daten.len()));
        let (teil, danach) = daten.split_at(n);
        t.d = teil;
        daten = danach;
    }
    let (bw, bh) = (w.div_ceil(16), h.div_ceil(16));
    let mut ebenen = [Ebene::neu(bw, 16), Ebene::neu(bw, 8), Ebene::neu(bw, 8)];
    let mut umfeld = vec![0u8; UMFELD * bw];
    let mut farben = vec![0u32; w];
    for y in 0..bh {
        let t = &mut teile[y & (kopf.teile - 1)];
        let mut links = [0u8; UMFELD];
        for x in 0..bw {
            let oben = &mut umfeld[UMFELD * x..][..UMFELD];
            let segment = kopf.karte.map_or(0, |p| if b.wahl(p[0]) { 2 + usize::from(b.wahl(p[2])) } else { usize::from(b.wahl(p[1])) });
            let segment = &kopf.segmente[segment];
            let leer = kopf.leer.is_some_and(|p| b.wahl(p));
            let klein = !b.wahl(145);
            let mut arten = [0u8; 16];
            if klein {
                for (i, a) in arten.iter_mut().enumerate() {
                    let (o, l) = (&mut oben[ARTEN_AB + (i & 3)], &mut links[ARTEN_AB + (i >> 2)]);
                    *a = art_lesen(&mut b, &ARTEN[usize::from(*o)][usize::from(*l)]);
                    (*o, *l) = (*a, *a);
                }
            } else {
                let a = if b.wahl(156) {
                    if b.wahl(128) { TM } else { H }
                } else if b.wahl(163) {
                    V
                } else {
                    DC
                };
                arten[0] = a;
                oben[ARTEN_AB..ARTEN_AB + 4].fill(a);
                links[ARTEN_AB..ARTEN_AB + 4].fill(a);
            }
            let farbart = if !b.wahl(142) { DC } else if !b.wahl(114) { V } else if b.wahl(183) { TM } else { H };
            // Koeffizienten lesen, vorhersagen und addieren in einem Gang
            let mut belegt = false;
            let mut gleich = [0; 16];
            if !klein {
                if !leer {
                    let n = koeffizienten(t, &kopf.koeff[1], usize::from(oben[8] + links[8]), segment.gleich, 0, &mut gleich);
                    belegt = n > 0;
                    gleichanteile(&mut gleich);
                }
                (oben[8], links[8]) = (u8::from(belegt), u8::from(belegt));
            }
            for (e, ebene) in ebenen.iter_mut().enumerate() {
                if e > 0 || !klein {
                    ebene.ganz(ebene.n * x, if e == 0 { arten[0] } else { farbart }, (y > 0, x > 0));
                }
            }
            for i in 0..24usize {
                // Ebene, Lage darin, Stelle im Umfeld, Tabelle und Schrittweite
                let (e, bx, by) = if i < 16 { (0, i & 3, i >> 2) } else { (1 + (i - 16) / 4, i & 1, i >> 1 & 1) };
                let ebene = &mut ebenen[e];
                if e == 0 && klein {
                    ebene.klein(16 * x, (bx, by), arten[i]);
                }
                let stelle = if e == 0 { 0 } else { 2 + 2 * e };
                let (o, l) = (&mut oben[stelle + bx], &mut links[stelle + by]);
                if leer {
                    (*o, *l) = (0, 0);
                    continue;
                }
                let (tabelle, schritt) = if e > 0 { (2, segment.uv) } else if klein { (3, segment.y) } else { (0, segment.y) };
                let ab = usize::from(tabelle == 0);
                let mut k = [0; 16];
                let n = koeffizienten(t, &kopf.koeff[tabelle], usize::from(*o + *l), schritt, ab, &mut k);
                (*o, *l) = (u8::from(n > ab), u8::from(n > ab));
                belegt |= n > ab;
                if ab == 1 {
                    k[0] = gleich[i];
                }
                if n > ab || k[0] != 0 {
                    let s = ebene.s;
                    addieren(&mut ebene.p, (VOR + 4 * by) * s + 1 + ebene.n * x + 4 * bx, s, &k);
                }
            }
            oben[FILTER_AB] = segment.filter[usize::from(klein)] as u8;
            oben[FILTER_AB + 1] = u8::from(klein || belegt);
        }
        if b.ende || t.ende {
            return Err(Fehler::Format);
        }
        ebenen.iter_mut().for_each(Ebene::merken);
        for (x, u) in umfeld.chunks_exact(UMFELD).enumerate() {
            let staerke = i32::from(u[FILTER_AB]);
            if !kopf.filter || staerke == 0 {
                continue;
            }
            let mut i = staerke;
            if kopf.schaerfe > 0 {
                i = (i >> if kopf.schaerfe > 4 { 2 } else { 1 }).min(9 - kopf.schaerfe);
            }
            let i = i.max(1);
            let hoch = i32::from(staerke >= 40) + i32::from(staerke >= 15);
            let f = Filter { einfach: kopf.einfach, grenze: 2 * staerke + i, innen: i, hoch };
            for e in &mut ebenen[..if kopf.einfach { 1 } else { 3 }] {
                e.filtern(x * e.n, (y > 0, x > 0), u[FILTER_AB + 1] != 0, &f);
            }
        }
        // fertig sind alle Zeilen, die die nächste Reihe nicht mehr ändert
        let ab = 16 * y;
        let bis = if y + 1 == bh { h } else { ab + 16 - VOR };
        for z in ab.saturating_sub(VOR)..bis {
            // Farbe: die nähere Zeile und die andere daneben
            let nah = z / 2;
            let fern = if z & 1 == 1 { (nah + 1).min(h.div_ceil(2) - 1) } else { nah.saturating_sub(1) };
            let farbe = |e: usize, c: usize| ebenen[e].zeile(c + VOR - 8 * y, w.div_ceil(2));
            umrechnen(ebenen[0].zeile(z + VOR - ab, w), [farbe(1, nah), farbe(1, fern)], [farbe(2, nah), farbe(2, fern)], &mut farben);
            m.zeile(px, z as u32, &farben);
        }
        for e in &mut ebenen {
            e.p.copy_within(e.n * e.s.., 0);
        }
    }
    Ok(())
}

/// Eine Zeile in RGB. Die halb so feine Farbe wird aus den vier nächsten
/// Werten gemischt (9 : 3 : 3 : 1), gerundet wie in libwebp.
#[cfg_attr(target_os = "espidf", optimize(speed))]
#[inline(never)]
fn umrechnen(y: &[u8], u: [&[u8]; 2], v: [&[u8]; 2], aus: &mut [u32]) {
    let letzte = u[0].len() - 1;
    for (x, (aus, &y)) in aus.iter_mut().zip(y).enumerate() {
        let i = x / 2;
        let j = if x & 1 == 1 { (i + 1).min(letzte) } else { i.saturating_sub(1) };
        let farbe = |z: [&[u8]; 2]| {
            let [a, b, c, d] = [z[0][i], z[0][j], z[1][i], z[1][j]].map(i32::from);
            (((a + 3 * (b + c) + d + 8) >> 3) + a) >> 1
        };
        let (y, u, v) = ((i32::from(y) * 19077) >> 8, farbe(u), farbe(v));
        let r = y + (v * 26149 >> 8) - 14234;
        let g = y - (u * 6419 >> 8) - (v * 13320 >> 8) + 8708;
        let b = y + (u * 33050 >> 8) - 17685;
        *aus = [r, g, b].iter().fold(0, |p, &k| p << 8 | u32::from(klemmen(k >> 6)));
    }
}
