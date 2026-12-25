//! Z138: Wo in der Datei steht die gewünschte Zeit? Für das Spulen im
//! Musikplayer, ohne die Datei ganz zu lesen (SD-Karte).
//!
//! * MP3: Byte im Verhältnis der Zeit; bei wechselnder Bitrate hilft die
//!   Tabelle im ersten Rahmen („Xing“/„Info“, 100 Einträge).
//! * Ogg: Jede Seite nennt die Zahl der Abtastwerte bis zu ihrem Ende –
//!   einschachteln. Daraus kommt auch die Länge.

use crate::musikinfo::Lesen;

/// Tondaten einer MP3-Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct Mp3Karte {
    ab: u64,
    laenge: u64,
    tabelle: Option<Box<[u8; 100]>>,
}

impl Mp3Karte {
    /// `kopf`: Anfang der Tondaten, die bei `ab` beginnen und `laenge` Bytes
    /// lang sind.
    pub fn neu(kopf: &[u8], ab: u64, laenge: u64) -> Mp3Karte {
        let kopf = &kopf[..kopf.len().min(2048)];
        let tabelle = kopf.windows(4).position(|w| w == b"Xing" || w == b"Info").and_then(|i| {
            let merker = kopf.get(i + 7)?;
            // Rahmenzahl und Bytezahl stehen, wenn gesetzt, davor
            let t = i + 8 + 4 * (merker & 1) as usize + 4 * (merker >> 1 & 1) as usize;
            let t: &[u8; 100] = kopf.get(t..t + 100)?.try_into().ok()?;
            (merker & 4 != 0 && t.is_sorted() && t[99] > 0).then(|| Box::new(*t))
        });
        Mp3Karte { ab, laenge, tabelle }
    }

    /// Stelle in der Datei für den Anteil `teil` (0–1) der Dauer.
    pub fn stelle(&self, teil: f64) -> u64 {
        let teil = teil.clamp(0.0, 1.0);
        let b = match &self.tabelle {
            None => teil,
            Some(t) => {
                let i = ((teil * 100.0) as usize).min(99);
                let (von, bis) = (f64::from(t[i]), t.get(i + 1).map_or(256.0, |&b| f64::from(b)));
                (von + (bis - von) * (teil * 100.0 - i as f64)) / 256.0
            }
        };
        self.ab + (self.laenge as f64 * b) as u64
    }
}

/// Grösste Seite (Kopf 27 + 255 Längen + 255 × 255 Bytes).
const SEITE_MAX: u64 = 27 + 255 + 255 * 255;

/// Erste Ogg-Seite mit bekannter Lage ab `ab`, vor `bis`: (Anfang der Seite,
/// Abtastwerte bis zu ihrem Ende).
fn ogg_seite(lesen: &mut Lesen, ab: u64, bis: u64) -> Option<(u64, u64)> {
    let mut puf = vec![0u8; 8 * 1024];
    let mut pos = ab;
    while pos < bis && pos < ab + 4 * SEITE_MAX {
        let n = lesen(pos, &mut puf);
        if n < 14 {
            return None;
        }
        for i in 0..n - 13 {
            if puf[i..].starts_with(b"OggS\0") && pos + (i as u64) < bis {
                let lage = u64::from_le_bytes(puf[i + 6..i + 14].try_into().ok()?);
                // −1: auf dieser Seite endet kein Paket
                if lage != u64::MAX {
                    return Some((pos + i as u64, lage));
                }
            }
        }
        pos += n as u64 - 13;
    }
    None
}

/// Lage am Ende der Datei: die der letzten Seite. Von hinten gesucht, in
/// wenigen grossen Stücken (jeder Zugriff öffnet die Datei neu).
pub fn ogg_ende(lesen: &mut Lesen, groesse: u64) -> Option<u64> {
    let grenze = groesse.saturating_sub(2 * SEITE_MAX);
    let mut puf = vec![0u8; 32 * 1024];
    let mut bis = groesse;
    while bis > grenze {
        // (ein Seitenkopf kann über `bis` hinausgehen)
        let von = bis.saturating_sub(puf.len() as u64 - 13).max(grenze);
        let n = lesen(von, &mut puf);
        for i in (0..(bis - von) as usize).rev() {
            if let Some(k) = puf[..n].get(i..i + 14).filter(|k| k.starts_with(b"OggS\0")) {
                let lage = u64::from_le_bytes(k[6..].try_into().ok()?);
                if lage != u64::MAX {
                    return Some(lage).filter(|&l| l > 0 && l < 1 << 40);
                }
            }
        }
        bis = von;
    }
    None
}

/// Lage, bei der die Datei beginnt: 0, ausser bei Mitschnitten eines Senders,
/// der schon länger lief (mehr, als auf eine Seite passt).
pub fn ogg_null(lesen: &mut Lesen, groesse: u64) -> u64 {
    let mut von = 0;
    // die ersten Seiten sind Köpfe mit Lage 0
    for _ in 0..8 {
        match ogg_seite(lesen, von, groesse) {
            Some((s, 0)) => von = s + 5,
            Some((_, lage)) if lage > 1 << 20 => return lage,
            _ => break,
        }
    }
    0
}

/// Anfang der Seite, auf der Abtastwert `ziel` liegt (oder kurz davor).
pub fn ogg_stelle(lesen: &mut Lesen, groesse: u64, ziel: u64) -> u64 {
    let (mut von, mut bis) = (0, groesse);
    let mut gut = 0;
    // 20 Halbierungen: auch bei 1 GB genauer als eine Seite
    for _ in 0..20 {
        // (eine Seite kann ganz kurz vor `bis` beginnen)
        if bis.saturating_sub(von) < 4096 {
            break;
        }
        let mitte = von + (bis - von) / 2;
        match ogg_seite(lesen, mitte, bis) {
            Some((s, lage)) if lage < ziel => {
                gut = s;
                von = s + 5;
            }
            _ => bis = mitte,
        }
    }
    gut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mp3_mit_und_ohne_tabelle() {
        let k = Mp3Karte::neu(&[0xFF, 0xFB, 0x90, 0], 1000, 8000);
        assert_eq!([k.stelle(0.0), k.stelle(0.5), k.stelle(1.0), k.stelle(7.0)], [1000, 5000, 9000, 9000]);
        // erste Hälfte der Zeit belegt nur ein Viertel der Datei
        let t: Vec<u8> = (0..100).map(|i| if i < 50 { i * 64 / 50 } else { 64 + (i - 50) * 191 / 50 }).map(|x: u32| x as u8).collect();
        let kopf = [vec![0xFF, 0xFB, 0x90, 0], vec![0; 32], b"Xing\0\0\0\x07".to_vec(), vec![0; 8], t.clone(), vec![0; 50]].concat();
        let k = Mp3Karte::neu(&kopf, 0, 256_000);
        assert_eq!(k.stelle(0.5), 64_000);
        assert!(k.stelle(0.25) < 33_000 && k.stelle(1.0) == 256_000);
        assert!((0..1000).map(|i| k.stelle(f64::from(i) / 1000.0)).is_sorted());
        // nur die Bytezahl davor; ohne Tabelle; abgeschnitten
        let kopf = [b"Info\0\0\0\x06".to_vec(), vec![0; 4], t].concat();
        assert_eq!(Mp3Karte::neu(&kopf, 0, 256_000).stelle(0.5), 64_000);
        for kaputt in [&kopf[..60], b"Xing\0\0\0\x03aaaabbbb", b"Xing"] {
            assert_eq!(Mp3Karte::neu(kaputt, 0, 1000).stelle(0.5), 500);
        }
    }

    #[test]
    fn ogg_einschachteln() {
        let d = include_bytes!("../tests/daten/cc0_daring_heart.ogg");
        let mut lesen = |ab: u64, puf: &mut [u8]| {
            let r = d.get(ab as usize..).unwrap_or_default();
            let n = r.len().min(puf.len());
            puf[..n].copy_from_slice(&r[..n]);
            n
        };
        let g = d.len() as u64;
        let ganz = ogg_ende(&mut lesen, g).unwrap();
        assert_eq!(ogg_null(&mut lesen, g), 0);
        let seiten: Vec<(u64, u64)> = d.windows(5).enumerate().filter(|(_, w)| *w == b"OggS\0").map(|(i, _)| (i as u64, u64::from_le_bytes(d[i + 6..i + 14].try_into().unwrap()))).collect();
        assert_eq!(seiten.last().unwrap().1, ganz);
        for ziel in (0..ganz).step_by(ganz as usize / 50) {
            let s = ogg_stelle(&mut lesen, g, ziel);
            // von dort bis zum Ziel liegt höchstens, was in 4 KB passt
            assert!(s == 0 || seiten.iter().any(|x| x.0 == s && x.1 < ziel), "{ziel}: {s}");
        }
        assert_eq!(ogg_ende(&mut lesen, 100), None);
        assert_eq!(ogg_ende(&mut |_, _| 0, 5000), None);
        assert_eq!(ogg_null(&mut |_, _| 0, 5000), 0);
        assert_eq!(ogg_stelle(&mut |_, _| 0, 5000, 77), 0);
    }

    /// Kleine Seiten bis knapp ans Ende, Zählung ab fünf Stunden, und nie viele
    /// Zugriffe auf die Datei.
    #[test]
    fn ogg_kleine_seiten_und_mitschnitt() {
        const NULL: u64 = 5 * 3600 * 44_100;
        for (inhalt, null) in [(0usize, 0u64), (3, NULL), (300, NULL), (4300, 0)] {
            let mut d = Vec::new();
            for i in 0..2000u64 {
                d.extend(b"OggS\0\0");
                d.extend(if i < 2 { 0 } else { null + (i - 1) * 960 }.to_le_bytes());
                d.extend(vec![1u8; 13 + inhalt]);
            }
            let zugriffe = std::cell::Cell::new(0);
            let mut lesen = |ab: u64, puf: &mut [u8]| {
                zugriffe.set(zugriffe.get() + 1);
                let r = d.get(ab as usize..).unwrap_or_default();
                let n = r.len().min(puf.len());
                puf[..n].copy_from_slice(&r[..n]);
                n
            };
            let g = d.len() as u64;
            assert_eq!(ogg_ende(&mut lesen, g), Some(null + 1998 * 960));
            assert!(zugriffe.get() <= 5, "{inhalt}: {} Zugriffe", zugriffe.get());
            assert_eq!(ogg_null(&mut lesen, g), if null > 0 { null + 960 } else { 0 });
            for ziel in (null..null + 1998 * 960).step_by(77_777) {
                let s = ogg_stelle(&mut lesen, g, ziel) as usize;
                let lage = u64::from_le_bytes(d[s + 6..s + 14].try_into().unwrap());
                assert!(s == 0 || lage < ziel && ziel - lage < (960 * (8192 / (27 + inhalt as u64) + 2)), "{inhalt} {ziel}: {lage}");
            }
        }
    }
}
