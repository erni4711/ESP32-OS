//! Z77: FAT12/16-Partition nach einem Abbruch in Ordnung bringen: beschädigte
//! Dateitabelle aus der Kopie ergänzen ([`tabelle_heilen`]) und verlorene
//! Cluster freigeben ([`freigeben`]).
//!
//! Bricht der Strom beim Speichern ab, kann ein Cluster in der
//! Dateitabelle belegt sein, ohne zu einer Datei zu gehören. Nichts geht
//! dabei kaputt, der Platz fehlt aber – auf einer kleinen Partition irgendwann
//! ganz. [`freigeben`] läuft beim Start vor dem Einbinden, geht alle Ordner
//! durch und liefert die berichtigten Sektoren der Dateitabelle. Passt
//! irgendetwas nicht zusammen (kaputte, zu kurze oder doppelt belegte Ketten,
//! gelöschte Ordner, verschiedene Kopien der Tabelle), ändert es nichts: Im
//! Zweifel gehört ein Cluster zu einer Datei.

use crate::journal::SEKTOR;

/// Höchstens so viele Sektoren je Dateitabelle bzw. Ordner im ganzen Baum.
const MAX_FAT: u32 = 32;
const MAX_ORDNER: usize = 4096;

struct Fat {
    d: Vec<u8>,
    ist12: bool,
}

impl Fat {
    fn lesen(&self, c: u32) -> u32 {
        let c = c as usize;
        let zwei = |o: usize| u32::from(u16::from_le_bytes([self.d[o], self.d[o + 1]]));
        if !self.ist12 {
            zwei(2 * c)
        } else if c % 2 == 1 {
            zwei(c * 3 / 2) >> 4
        } else {
            zwei(c * 3 / 2) & 0xFFF
        }
    }
    fn frei_setzen(&mut self, c: u32) {
        let c = c as usize;
        if !self.ist12 {
            self.d[2 * c..2 * c + 2].fill(0);
            return;
        }
        let o = c * 3 / 2;
        if c % 2 == 1 {
            self.d[o] &= 0x0F;
            self.d[o + 1] = 0;
        } else {
            self.d[o] = 0;
            self.d[o + 1] &= 0xF0;
        }
    }
    /// Ende einer Kette
    fn ende(&self, v: u32) -> bool {
        v >= if self.ist12 { 0xFF8 } else { 0xFFF8 }
    }
    fn defekt(&self) -> u32 {
        if self.ist12 { 0xFF7 } else { 0xFFF7 }
    }
}

/// Masse der Partition aus dem Startsektor.
struct Masse {
    /// Sektoren je Cluster
    je: u32,
    reserviert: u32,
    je_fat: u32,
    wurzel_ab: u32,
    daten_ab: u32,
    cluster: u32,
}

fn masse(b: &[u8]) -> Option<Masse> {
    let zwei = |o: usize| u32::from(u16::from_le_bytes([b[o], b[o + 1]]));
    let (je, reserviert, wurzel, je_fat) = (u32::from(b[13]), zwei(14), zwei(17), zwei(22));
    let gesamt = if zwei(19) != 0 { zwei(19) } else { u32::from_le_bytes([b[32], b[33], b[34], b[35]]) };
    if b[510..512] != [0x55, 0xAA] || zwei(11) != SEKTOR as u32 || je == 0 || reserviert == 0 || b[16] != 2 || !(1..=MAX_FAT).contains(&je_fat) {
        return None;
    }
    let wurzel_ab = reserviert + 2 * je_fat;
    let daten_ab = wurzel_ab + (wurzel * 32).div_ceil(SEKTOR as u32);
    let cluster = gesamt.checked_sub(daten_ab)? / je;
    (cluster > 0 && cluster <= 65_525).then_some(Masse { je, reserviert, je_fat, wurzel_ab, daten_ab, cluster })
}

/// Beschädigte Sektoren einer Kopie der Dateitabelle aus der anderen holen
/// (Schaden von Versionen ohne Journal). Ein abgebrochenes Überschreiben
/// lässt den Sektor ganz oder vom Abbruch an gelöscht (0xFF) zurück; so viele
/// Kettenenden hintereinander gibt es sonst nicht. FATFS liest nur die erste
/// Kopie und schriebe ihren Schaden in die zweite.
pub fn tabelle_heilen(mut lesen: impl FnMut(u32, &mut [u8]) -> bool) -> Vec<(u32, Vec<u8>)> {
    let mut aus = Vec::new();
    let (mut a, mut b) = (vec![0u8; SEKTOR], vec![0u8; SEKTOR]);
    if !lesen(0, &mut a) {
        return aus;
    }
    let Some(m) = masse(&a) else { return aus };
    // gelöschtes Ende: so viele 0xFF am Schluss
    let ende = |d: &[u8]| d.iter().rev().take_while(|&&x| x == 0xFF).count();
    for i in 0..m.je_fat {
        let (s1, s2) = (m.reserviert + i, m.reserviert + m.je_fat + i);
        if !lesen(s1, &mut a) || !lesen(s2, &mut b) {
            continue;
        }
        let (e1, e2) = (ende(&a), ende(&b));
        // Bis zum Abbruch stimmen die Kopien bis auf wenige Einträge überein.
        // Sonst ist eher die zweite kaputt (halb gelöscht: Unsinn), und die
        // erste endet zufällig mit lauter Kettenenden
        let anders = |n: usize| a[..n].iter().zip(&b[..n]).filter(|(x, y)| x != y).count();
        if e1 >= GELOESCHT && e2 < e1 && anders(SEKTOR - e1) <= 256 {
            aus.push((s1, b.clone()));
        } else if e2 >= GELOESCHT && e1 < e2 {
            aus.push((s2, a.clone()));
        }
    }
    aus
}

/// Ab so vielen 0xFF am Ende gilt ein Sektor der Tabelle als abgebrochen.
const GELOESCHT: usize = 48;

/// Ergebnis: Zahl der freigegebenen Cluster und die zu schreibenden Sektoren
/// (Nummer, Inhalt) – beide Kopien der Dateitabelle.
pub type Aenderung = (usize, Vec<(u32, Vec<u8>)>);

/// `lesen(sektor, puffer)` liest einen 4096-Byte-Sektor. None = nichts zu tun
/// oder nicht sicher.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn freigeben(mut lesen: impl FnMut(u32, &mut [u8]) -> bool) -> Option<Aenderung> {
    let mut b = vec![0u8; SEKTOR];
    lesen(0, &mut b).then_some(())?;
    let Masse { je, reserviert, je_fat, wurzel_ab, daten_ab, cluster } = masse(&b)?;
    // Grenze wie in FATFS (MAX_FAT12 = 4085)
    let ist12 = cluster <= 4085;
    let platz = je_fat as usize * SEKTOR;
    if (cluster as usize + 2) * if ist12 { 3 } else { 4 } / 2 + 1 > platz {
        return None;
    }
    let mut fat = Fat { d: vec![0; platz], ist12 };
    for (i, s) in fat.d.chunks_exact_mut(SEKTOR).enumerate() {
        lesen(reserviert + i as u32, s).then_some(())?;
        // beide Kopien gleich? Sonst ein andermal (FATFS gleicht sie beim
        // nächsten Schreiben an)
        lesen(reserviert + je_fat + i as u32, &mut b).then_some(())?;
        (b == *s).then_some(())?;
    }
    let vorher = fat.d.clone();

    // Alles markieren, was von der Wurzel aus erreichbar ist
    let mut da = vec![false; cluster as usize + 2];
    let mut kette = |fat: &Fat, ab: u32| -> Option<Vec<u32>> {
        let (mut c, mut v) = (ab, Vec::new());
        loop {
            if !(2..cluster + 2).contains(&c) || std::mem::replace(&mut da[c as usize], true) {
                return None;
            }
            v.push(c);
            c = fat.lesen(c);
            if fat.ende(c) {
                return Some(v);
            }
        }
    };
    // (Sektoren, Wurzel?)
    let mut offen: Vec<(Vec<u32>, bool)> = vec![((wurzel_ab..daten_ab).collect(), true)];
    let mut ordner = 0;
    let mut eintraege = 0;
    while let Some((sektoren, wurzel)) = offen.pop() {
        ordner += 1;
        if ordner > MAX_ORDNER {
            return None;
        }
        let mut schluss = false;
        for (k, s) in sektoren.into_iter().enumerate() {
            lesen(s, &mut b).then_some(())?;
            // jeder Unterordner beginnt mit „.“
            if k == 0 && !wurzel && (b[0] != b'.' || b[11] & 0x10 == 0) {
                return None;
            }
            for e in b.chunks_exact(32) {
                // nach dem Ende ist alles 0 – sonst wurde ein Sektor davor
                // beschädigt, und dahinter stehen noch Dateien
                if schluss && e.iter().any(|&x| x != 0) {
                    return None;
                }
                match e[0] {
                    0 => {
                        schluss = true;
                        continue;
                    }
                    0xE5 | b'.' => continue,
                    // gelöschter Sektor in einem Ordner: nichts anfassen
                    0xFF => return None,
                    _ => {}
                }
                eintraege += 1;
                let ab = u32::from(u16::from_le_bytes([e[26], e[27]]));
                let groesse = u32::from_le_bytes([e[28], e[29], e[30], e[31]]);
                // lange Namen, Datenträgername
                if e[11] & 0x08 != 0 {
                    continue;
                }
                let ist_ordner = e[11] & 0x10 != 0;
                if ab == 0 {
                    // leere Datei; ein Ordner oder eine Datei mit Inhalt
                    // ohne Anfang ist ein Schaden
                    if ist_ordner || groesse != 0 {
                        return None;
                    }
                    continue;
                }
                let v = kette(&fat, ab)?;
                if ist_ordner {
                    offen.push((v.iter().flat_map(|c| (0..je).map(move |i| daten_ab + (c - 2) * je + i)).collect(), false));
                } else if (v.len() as u64) * u64::from(je) * (SEKTOR as u64) < u64::from(groesse) {
                    // Kette kürzer als die Datei: die Tabelle ist beschädigt
                    return None;
                }
            }
        }
    }
    // Eine leere Wurzel neben belegten Clustern sieht nach Schaden aus
    if eintraege == 0 {
        return None;
    }
    let mut anzahl = 0;
    for c in 2..cluster + 2 {
        let v = fat.lesen(c);
        if v != 0 && v != fat.defekt() && !da[c as usize] {
            fat.frei_setzen(c);
            anzahl += 1;
        }
    }
    if anzahl == 0 {
        return None;
    }
    let mut aus = Vec::new();
    for (i, (neu, alt)) in fat.d.chunks_exact(SEKTOR).zip(vorher.chunks_exact(SEKTOR)).enumerate() {
        if neu != alt {
            aus.push((reserviert + i as u32, neu.to_vec()));
            aus.push((reserviert + je_fat + i as u32, neu.to_vec()));
        }
    }
    Some((anzahl, aus))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleine Partition: 1 reservierter Sektor, 2 Dateitabellen, 512 Einträge
    /// in der Wurzel (4 Sektoren), 1 Sektor je Cluster.
    struct Bild {
        d: Vec<u8>,
        fat: u32,
        je_fat: u32,
        ist12: bool,
    }

    impl Bild {
        fn neu(cluster: u32) -> Bild {
            let ist12 = cluster < 4085;
            let je_fat = ((cluster + 2) * if ist12 { 3 } else { 4 } / 2 + 1).div_ceil(SEKTOR as u32);
            let gesamt = 1 + 2 * je_fat + 4 + cluster;
            let mut d = vec![0u8; gesamt as usize * SEKTOR];
            d[11..13].copy_from_slice(&4096u16.to_le_bytes());
            d[13] = 1;
            d[14] = 1;
            d[16] = 2;
            d[17..19].copy_from_slice(&512u16.to_le_bytes());
            d[19..21].copy_from_slice(&(gesamt as u16).to_le_bytes());
            d[22..24].copy_from_slice(&(je_fat as u16).to_le_bytes());
            d[510..512].copy_from_slice(&[0x55, 0xAA]);
            let mut b = Bild { d, fat: 1, je_fat, ist12 };
            b.setzen(0, 0xFFF8);
            b.setzen(1, 0xFFFF);
            b
        }
        fn setzen(&mut self, c: u32, v: u32) {
            for k in 0..2 {
                let ab = (self.fat + k * self.je_fat) as usize * SEKTOR;
                if !self.ist12 {
                    self.d[ab + 2 * c as usize..][..2].copy_from_slice(&(v as u16).to_le_bytes());
                    continue;
                }
                let o = ab + c as usize * 3 / 2;
                let v = v & 0xFFF;
                if c % 2 == 1 {
                    self.d[o] = self.d[o] & 0x0F | (v << 4) as u8;
                    self.d[o + 1] = (v >> 4) as u8;
                } else {
                    self.d[o] = v as u8;
                    self.d[o + 1] = self.d[o + 1] & 0xF0 | (v >> 8) as u8;
                }
            }
        }
        fn kette(&mut self, c: &[u32]) {
            for (i, &x) in c.iter().enumerate() {
                self.setzen(x, c.get(i + 1).copied().unwrap_or(0xFFFF));
            }
        }
        fn groesse(&mut self, sektor: u32, nr: usize, n: u32) {
            let o = sektor as usize * SEKTOR + nr * 32;
            self.d[o + 28..o + 32].copy_from_slice(&n.to_le_bytes());
        }
        fn eintrag(&mut self, sektor: u32, nr: usize, name: &[u8; 11], art: u8, ab: u32) {
            let o = sektor as usize * SEKTOR + nr * 32;
            self.d[o..o + 11].copy_from_slice(name);
            self.d[o + 11] = art;
            self.d[o + 26..o + 28].copy_from_slice(&(ab as u16).to_le_bytes());
        }
        fn daten(&self, c: u32) -> u32 {
            1 + 2 * self.je_fat + 4 + c - 2
        }
        fn freigeben(&self) -> Option<Aenderung> {
            freigeben(|s, z| {
                z.copy_from_slice(&self.d[s as usize * SEKTOR..][..SEKTOR]);
                true
            })
        }
    }

    /// Wurzel mit Datei (3 Cluster, verstreut), leerer Datei und Ordner über
    /// zwei Cluster mit einer Datei im zweiten.
    fn beispiel(cluster: u32) -> Bild {
        let mut b = Bild::neu(cluster);
        let w = 1 + 2 * b.je_fat;
        let hoch = cluster - 5;
        b.eintrag(w, 0, b"GROSS   BIN", 0x20, 7);
        b.groesse(w, 0, 2 * SEKTOR as u32 + 1);
        b.kette(&[7, 5, hoch]);
        b.eintrag(w, 1, b"\xE5LT     TXT", 0x20, 9);
        b.eintrag(w, 2, b"LEER    TXT", 0x20, 0);
        b.eintrag(w, 3, b"SETTINGS   ", 0x10, 2);
        b.kette(&[2, 11]);
        let (o1, o2) = (b.daten(2), b.daten(11));
        b.eintrag(o1, 0, b".          ", 0x10, 2);
        b.eintrag(o1, 1, b"..         ", 0x10, 0);
        for i in 2..128 {
            b.eintrag(o1, i, b"\xE5          ", 0x20, 0);
        }
        b.eintrag(o2, 0, b"A\0B\0C\0D\0E\0F", 0x0F, 0);
        b.eintrag(o2, 1, b"ESP32OS INI", 0x20, 12);
        b.kette(&[12]);
        b
    }

    #[test]
    fn verlorene_cluster() {
        for cluster in [181, 4051, 5000] {
            let sauber = beispiel(cluster);
            assert!(sauber.freigeben().is_none(), "{cluster}: nichts verloren");
            let mut b = beispiel(cluster);
            b.kette(&[9, 10]);
            b.kette(&[20]);
            b.kette(&[21, cluster]);
            b.setzen(30, 0xFFF7); // defekter Cluster bleibt
            let (n, sektoren) = b.freigeben().expect("verlorene gefunden");
            assert_eq!(n, 5, "{cluster}");
            for (s, d) in sektoren {
                b.d[s as usize * SEKTOR..][..SEKTOR].copy_from_slice(&d);
            }
            let mut soll = sauber;
            soll.setzen(30, 0xFFF7);
            assert!(b.d == soll.d, "{cluster}: danach genau wie ohne die verlorenen");
        }
    }

    /// Von Hand: `FAT_ABBILD=<Datei>` (Partition ohne Verschleissausgleich,
    /// siehe firmware/werkzeuge/fat_lesen.py) auswerten.
    #[test]
    #[ignore = "braucht ein Abbild"]
    fn abbild_auswerten() {
        let d = std::fs::read(std::env::var("FAT_ABBILD").unwrap()).unwrap();
        let r = freigeben(|s, z| {
            z.copy_from_slice(&d[s as usize * SEKTOR..][..SEKTOR]);
            true
        });
        println!("freigegeben: {:?}", r.map(|(n, s)| (n, s.iter().map(|s| s.0).collect::<Vec<_>>())));
    }

    /// Halb geschriebene Dateitabelle (wie nach einem Reset in einer Version
    /// ohne Journal), an jeder Stelle: Sie kommt aus der anderen Kopie
    /// zurück, und nie wird ein Cluster einer Datei frei.
    #[test]
    fn halbe_tabelle() {
        for (kopie, ab) in (0..2).flat_map(|k| (0..SEKTOR).step_by(16).map(move |a| (k, a))) {
            let mut b = beispiel(4051);
            b.kette(&(100..1100).collect::<Vec<_>>());
            let w = 1 + 2 * b.je_fat;
            b.eintrag(w, 4, b"DOOM1   WAD", 0x20, 100);
            b.groesse(w, 4, 1000 * SEKTOR as u32 - 5);
            let heil = b.d.clone();
            let s = (1 + kopie * b.je_fat) as usize * SEKTOR;
            b.d[s + ab..s + SEKTOR].fill(0xFF);
            for (s, d) in tabelle_heilen(|s, z| {
                z.copy_from_slice(&b.d[s as usize * SEKTOR..][..SEKTOR]);
                true
            }) {
                b.d[s as usize * SEKTOR..][..SEKTOR].copy_from_slice(&d);
            }
            assert!(b.d == heil || ab > SEKTOR - GELOESCHT, "Kopie {kopie} ab {ab} nicht geheilt");
            assert!(b.freigeben().is_none(), "Kopie {kopie} ab {ab}");
        }
        // Erste heil mit vielen Kettenenden am Schluss, zweite halb gelöscht
        // (beliebige Bits auf 1): die erste bleibt
        let mut b = beispiel(4051);
        for c in 2690..2732 {
            b.setzen(c, 0xFFF);
        }
        let s = (1 + b.je_fat) as usize * SEKTOR;
        for (i, x) in b.d[s..s + SEKTOR].iter_mut().enumerate() {
            *x = if i + 40 > SEKTOR { 0x6D } else { *x | (i * 73 + 5) as u8 & 0x6D };
        }
        assert!(b.d[2 * SEKTOR - GELOESCHT..2 * SEKTOR].iter().all(|&x| x == 0xFF));
        for (s, _) in tabelle_heilen(|s, z| {
            z.copy_from_slice(&b.d[s as usize * SEKTOR..][..SEKTOR]);
            true
        }) {
            assert!(s > b.je_fat, "Sektor {s} der ersten Tabelle überschrieben");
        }
        // unversehrte, aber verschiedene Kopien: nichts zu heilen
        let mut b = beispiel(4051);
        b.d[SEKTOR + 60] ^= 1;
        assert!(tabelle_heilen(|s, z| {
            z.copy_from_slice(&b.d[s as usize * SEKTOR..][..SEKTOR]);
            true
        })
        .is_empty());
    }

    /// Bei Schäden ändert es nichts.
    #[test]
    fn nichts_bei_schaeden() {
        let kaputt: [fn(&mut Bild); 13] = [
            // Kette kürzer als die Datei (Tabelle nur halb geschrieben)
            |b| b.setzen(5, 0xFFF),
            // die Kopien der Tabelle sind verschieden
            |b| b.d[SEKTOR + 60] ^= 1,
            // Datei mit Inhalt bzw. Ordner ohne Anfang
            |b| {
                let w = 1 + 2 * b.je_fat;
                b.groesse(w, 2, 5);
            },
            |b| {
                let w = 1 + 2 * b.je_fat;
                b.eintrag(w, 4, b"ORDNER     ", 0x10, 0);
            },
            // genullte Sektoren: Wurzel, Anfang eines Ordners
            |b| {
                let o = (1 + 2 * b.je_fat) as usize * SEKTOR;
                b.d[o..o + SEKTOR].fill(0);
            },
            |b| {
                let o = b.daten(2) as usize * SEKTOR;
                b.d[o..o + SEKTOR].fill(0);
            },
            // im ersten Sektor des Ordners fehlt der Rest, dahinter steht
            // noch eine Datei
            |b| {
                let o = b.daten(2) as usize * SEKTOR;
                b.d[o + 1024..o + SEKTOR].fill(0);
            },
            // zwei Dateien teilen einen Cluster
            |b| b.kette(&[12, 5]),
            // Kette zeigt auf einen freien Cluster bzw. ins Leere
            |b| b.setzen(12, 0),
            |b| b.setzen(12, 0xF00),
            // Schleife
            |b| b.setzen(5, 7),
            // Ordner ist ein gelöschter Sektor
            |b| {
                let o = b.daten(2) as usize * SEKTOR;
                b.d[o..o + SEKTOR].fill(0xFF);
            },
            |b| b.d[510] = 0,
        ];
        for (i, k) in kaputt.iter().enumerate() {
            let mut b = beispiel(181);
            b.kette(&[20]);
            k(&mut b);
            assert!(b.freigeben().is_none(), "Fall {i}");
        }
    }
}
