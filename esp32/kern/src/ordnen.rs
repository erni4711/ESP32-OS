//! Stabiles Sortieren mit wenig Code und Stapel.
//!
//! `[T]::sort_by` der Standardbibliothek ist auf grosse Listen getrimmt: Jede
//! Art Eintrag und jeder Vergleich brachte rund 5 KB Code ins Abbild, 31-mal,
//! und legt 4 KB auf den Stapel (die WLAN-Fäden haben 3 bis 8 KB). Hier ist nur
//! das Nötigste je Art doppelt; die Reihenfolge rechnet eine Funktion für alle.

use core::cmp::Ordering;

/// Bis hierher an Ort und Stelle einfügen, ganz ohne Speicher.
const KURZ: usize = 16;

pub trait Ordnen<T> {
    /// Wie `sort_by`.
    fn ordnen_nach(&mut self, vergleich: impl FnMut(&T, &T) -> Ordering);
    /// Wie `sort_by_key`, rechnet jeden Schlüssel aber nur einmal.
    fn ordnen_je<K: Ord>(&mut self, schluessel: impl FnMut(&T) -> K);
    /// Wie `sort`.
    fn ordnen(&mut self)
    where
        T: Ord;
}

impl<T> Ordnen<T> for [T] {
    fn ordnen_nach(&mut self, mut vergleich: impl FnMut(&T, &T) -> Ordering) {
        if self.len() <= KURZ {
            for i in 1..self.len() {
                let mut j = i;
                while j > 0 && vergleich(&self[j], &self[j - 1]) == Ordering::Less {
                    self.swap(j, j - 1);
                    j -= 1;
                }
            }
            return;
        }
        let r = reihenfolge(self.len(), &mut |a, b| vergleich(&self[a], &self[b]) == Ordering::Less);
        umstellen(self, r);
    }

    fn ordnen_je<K: Ord>(&mut self, schluessel: impl FnMut(&T) -> K) {
        if self.len() < 2 {
            return;
        }
        let k: Vec<K> = self.iter().map(schluessel).collect();
        umstellen(self, reihenfolge(k.len(), &mut |a, b| k[a] < k[b]));
    }

    fn ordnen(&mut self)
    where
        T: Ord,
    {
        self.ordnen_nach(T::cmp);
    }
}

/// Schlüssel, um Namen so zu ordnen, wie man sie erwartet: „Bild 2“ vor
/// „Bild 10“, „Äpfel“ bei A. Im Stil „KolibriOS“ Zeichen für Zeichen wie früher.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn namen(name: &str) -> String {
    let klein = name.to_lowercase();
    if crate::thema::oldschool() {
        return klein;
    }
    let mut aus = String::with_capacity(klein.len() + 4);
    let mut rest = klein.as_str();
    while let Some(c) = rest.chars().next() {
        let zahl = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if zahl > 0 {
            // vor jeder Zahl, wie lang sie ist: Die kürzere ist die kleinere
            let z = rest[..zahl].trim_start_matches('0');
            aus.push(char::from(b'0' + z.len().min(40) as u8));
            aus.push_str(z);
            rest = &rest[zahl..];
        } else {
            aus.push(match c {
                'ä' | 'à' | 'â' => 'a',
                'é' | 'è' | 'ê' => 'e',
                'ö' | 'ô' => 'o',
                'ü' | 'û' => 'u',
                c => c,
            });
            rest = &rest[c.len_utf8()..];
        }
    }
    aus
}

/// Welche Stelle an welchen Platz gehört (Mischen von unten, stabil).
fn reihenfolge(n: usize, kleiner: &mut dyn FnMut(usize, usize) -> bool) -> Vec<u32> {
    let mut von: Vec<u32> = (0..n as u32).collect();
    let mut nach = von.clone();
    let mut breit = 1;
    while breit < n {
        for ab in (0..n).step_by(2 * breit) {
            let (mitte, ende) = ((ab + breit).min(n), (ab + 2 * breit).min(n));
            let (mut i, mut j) = (ab, mitte);
            for platz in &mut nach[ab..ende] {
                // (bei Gleichstand der linke: stabil)
                let rechts = i >= mitte || (j < ende && kleiner(von[j] as usize, von[i] as usize));
                let q = if rechts { &mut j } else { &mut i };
                *platz = von[*q];
                *q += 1;
            }
        }
        core::mem::swap(&mut von, &mut nach);
        breit *= 2;
    }
    von
}

/// Jeden Eintrag an seinen Platz tauschen: `r[i]` = wo der für `i` steht.
fn umstellen<T>(liste: &mut [T], mut r: Vec<u32>) {
    for anfang in 0..liste.len() {
        let mut i = anfang;
        loop {
            let q = core::mem::replace(&mut r[i], i as u32) as usize;
            if q == anfang {
                break;
            }
            liste.swap(i, q);
            i = q;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_wie_erwartet() {
        let soll = ["2026-01-05", "2026-12-24", "Äpfel", "Bild 1.jpg", "Bild 2.jpg", "bild 02b.jpg", "Bild 10.jpg", "Bild 100.jpg", "Birnen", "IMG_99999999999999.jpg", "IMG_100000000000000.jpg", "Übung", "Zebra"];
        let mut l = soll;
        l.reverse();
        l.ordnen_je(|n| namen(n));
        assert_eq!(l, soll);
    }

    #[test]
    fn wie_die_standardbibliothek() {
        let mut z = 12345u32;
        let mut zufall = move || {
            z = z.wrapping_mul(1664525).wrapping_add(1013904223);
            z >> 16
        };
        for n in (0..40).chain([63, 64, 65, 100, 1000]) {
            for stufen in [1, 2, 7, 60000] {
                let liste: Vec<(u32, usize)> = (0..n).map(|i| (zufall() % stufen, i)).collect();
                let mut soll = liste.clone();
                soll.sort_by(|a, b| b.0.cmp(&a.0));
                let mut a = liste.clone();
                a.ordnen_nach(|a, b| b.0.cmp(&a.0));
                assert_eq!(a, soll, "{n} Einträge, {stufen} Stufen");
                let mut b = liste.clone();
                b.ordnen_je(|e| core::cmp::Reverse(e.0));
                assert_eq!(b, soll);
                let mut c = liste;
                c.ordnen();
                assert!(c.is_sorted());
            }
        }
    }
}
