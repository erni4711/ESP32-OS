//! Z97: Getippten Text setzen – glatte Schrift, Umbruch an Wortgrenzen und
//! die Stelle unter dem Finger (Notizen).
//!
//! Im Stil „KolibriOS“, und wenn der Text Zeichen enthält, die die glatte
//! Schrift nicht kennt (Kyrillisch, Rahmenlinien), bleibt es bei der
//! Pixelschrift mit 8 Punkten je Zeichen.

use kern::glatt::{self, Stil};
use kern::grafik::Zeichner;

const STIL: Stil = Stil::Text;
/// Für so viele Zeichen liegt die Breite bereit (Latein mit Akzenten).
const TABELLE: usize = 0x180;

pub struct Satz {
    pub glatt: bool,
    /// in 1/64 Punkten
    breiten: Vec<u16>,
}

/// Kennt die glatte Schrift das Zeichen?
pub fn kennt(c: char) -> bool {
    matches!(c, '\n' | '\t') || glatt::kennt(STIL, c)
}

impl Satz {
    pub fn fuer(text: &[char]) -> Satz {
        let glatt = !kern::thema::oldschool() && text.iter().all(|&c| kennt(c));
        let breite = |c: u32| char::from_u32(c).map_or(0, |c| glatt::vorschub64(STIL, c));
        Satz { glatt, breiten: if glatt { (0..TABELLE as u32).map(|c| breite(c).clamp(0, 0xFFFF) as u16).collect() } else { Vec::new() } }
    }

    /// Passt er noch: anderer Stil, oder ein Zeichen, das er nicht kann?
    pub fn passt(&self, neu: Option<char>) -> bool {
        self.glatt != kern::thema::oldschool() && (!self.glatt || neu.is_none_or(kennt))
    }

    /// Zeilenhöhe.
    pub fn zeile(&self) -> i32 {
        if self.glatt { 20 } else { 18 }
    }

    /// Breite eines Zeichens in 1/64 Punkten.
    fn breite64(&self, c: char) -> i32 {
        match c {
            '\n' => 0,
            _ if !self.glatt => 8 * 64,
            _ => self.breiten.get(c as usize).map_or_else(|| glatt::vorschub64(STIL, c), |&b| i32::from(b)),
        }
    }

    /// In Zeilen von höchstens `max` Punkten: je Zeile der Index ihres ersten
    /// Zeichens. Die Pixelschrift bricht wie früher nach vollen Zeilen um.
    pub fn zeilen(&self, text: &[char], max: i32) -> Vec<usize> {
        let mut v = vec![0];
        let max = max * 64;
        // Breite der Zeile bis hier; mögliche Umbruchstelle und Breite ab dort
        let (mut b, mut stelle, mut ab_stelle) = (0, 0, 0);
        for (i, &c) in text.iter().enumerate() {
            if c == '\n' {
                v.push(i + 1);
                (b, stelle, ab_stelle) = (0, i + 1, 0);
                continue;
            }
            let cb = self.breite64(c);
            if !self.glatt {
                b += cb;
                if b + cb > max {
                    v.push(i + 1);
                    b = 0;
                }
                continue;
            }
            // Leerzeichen dürfen über den Rand hängen: umgebrochen wird davor
            // nicht, danach schon
            if c == ' ' {
                b += cb;
                (stelle, ab_stelle) = (i + 1, 0);
                continue;
            }
            if b + cb > max {
                let anfang = v[v.len() - 1];
                if stelle > anfang {
                    v.push(stelle);
                    b = ab_stelle;
                } else if i > anfang {
                    // ein Wort länger als die Zeile
                    v.push(i);
                    b = 0;
                }
                (stelle, ab_stelle) = (v[v.len() - 1], b);
            }
            b += cb;
            ab_stelle += cb;
        }
        v
    }

    /// Weite von `text[a..b]`.
    pub fn weite(&self, text: &[char], a: usize, b: usize) -> i32 {
        (text[a..b].iter().map(|&c| self.breite64(c)).sum::<i32>() + 32) >> 6
    }

    /// Stelle im Text bei `x` in der Zeile `a..ende` (`ende` = Anfang der
    /// nächsten oder Textende): vor oder nach dem Zeichen, je nachdem, welche
    /// Hälfte getroffen ist.
    pub fn stelle_bei(&self, text: &[char], a: usize, ende: usize, x: i32) -> usize {
        // das Zeichen, das die Zeile beendet, zählt nicht dazu
        let ende = if ende > a && ende < text.len() || ende > a && text[ende - 1] == '\n' { ende - usize::from(matches!(text[ende - 1], '\n' | ' ')) } else { ende };
        let (mut px, x) = (0, x * 64);
        for (i, &c) in text[a..ende].iter().enumerate() {
            let b = self.breite64(c);
            if x < px + b / 2 {
                return a + i;
            }
            px += b;
        }
        ende
    }

    /// Eine Zeile zeichnen (`y` = Oberkante).
    pub fn malen(&self, m: &mut Zeichner<'_>, x: i32, y: i32, zeile: &str, farbe: u32) {
        if self.glatt {
            glatt::zeichnen(m, STIL, x, y + (self.zeile() - glatt::zeile(STIL)) / 2, zeile, farbe);
            return;
        }
        // Raster von 8 Punkten, wie gemessen (zeichenweise: hier darf nichts
        // belegt werden)
        for (i, c) in zeile.chars().enumerate() {
            kern::schrift::glatt_zeichnen(m, &[c as u32], kern::schrift::Kodierung::Utf8, 1, x + 8 * i as i32, y, kern::grafik::zu565(farbe));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn umbruch_und_stelle() {
        let text: Vec<char> = "Heute einkaufen: Brot, Milch und Käse nicht vergessen\nzweite Zeile\n\nDonaudampfschifffahrtsgesellschaftskapitänsmütze".chars().collect();
        let s = Satz::fuer(&text);
        assert!(s.glatt);
        let z = s.zeilen(&text, 200);
        let zeile = |j: usize| text[z[j]..z.get(j + 1).copied().unwrap_or(text.len())].iter().collect::<String>();
        let alle: Vec<String> = (0..z.len()).map(zeile).collect();
        assert_eq!(alle.concat(), text.iter().collect::<String>(), "nichts verloren");
        for (j, l) in alle.iter().enumerate() {
            assert!(glatt::breite(STIL, l.trim_end()) <= 200, "{j}: {l}");
            // umgebrochen wird nach einem Leerzeichen, ausser mitten im langen Wort
            assert!(j + 1 == alle.len() || l.ends_with(['\n', ' ']) || l.starts_with("Donau") || j > 5, "{j}: {l:?}");
        }
        assert!(alle.contains(&"\n".to_string()), "leere Zeile bleibt: {alle:?}");
        // jede Stelle findet sich selbst wieder
        for (j, &a) in z.iter().enumerate() {
            let ende = z.get(j + 1).copied().unwrap_or(text.len());
            for i in a..ende {
                assert_eq!(s.stelle_bei(&text, a, ende, s.weite(&text, a, i)), i, "Zeile {j}, Stelle {i}");
            }
            assert!(s.stelle_bei(&text, a, ende, 10_000) <= ende, "rechts daneben: Zeilenende");
            assert_eq!(s.stelle_bei(&text, a, ende, -5), a);
        }
        // Zeichen, die die glatte Schrift nicht hat: Pixelschrift
        let russisch: Vec<char> = "Привет".chars().collect();
        assert!(!Satz::fuer(&russisch).glatt && !s.passt(Some('П')) && s.passt(Some('ü')));
        assert_eq!(Satz::fuer(&russisch).zeilen(&"x".repeat(60).chars().collect::<Vec<_>>(), 412), [0, 51]);
        // und auch so gezeichnet: jedes Zeichen in seiner Zelle, auch schmale
        // lateinische und Leerzeichen
        let s = Satz::fuer(&"Пi l".chars().collect::<Vec<_>>());
        let mut p = kern::grafik::Puffer::neu(64, 18, 0);
        s.malen(&mut Zeichner::neu(&mut p), 0, 0, "Пi l", 0xFFFFFF);
        let belegt = |z: usize| (0..18).any(|y| p.px[y * 64 + 8 * z..y * 64 + 8 * z + 8].iter().any(|&c| c != 0));
        assert_eq!([0, 1, 2, 3, 4].map(belegt), [true, true, false, true, false]);
    }
}
