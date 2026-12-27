//! Z77: Journal für das Überschreiben einzelner Flash-Sektoren.
//!
//! Flash lässt sich nur sektorweise (4 KB) löschen und danach beschreiben.
//! FATFS überschreibt so Dateitabelle und Ordner an Ort und Stelle; ein
//! Reset oder Stromausfall zwischen Löschen und Schreiben lässt den Sektor
//! leer. Am 22.12.2026 verlor ein Gerät so Dateitabelle und Einstellungen.
//!
//! Ablauf je Sektor: neuen Inhalt in einen freien Platz des Journals
//! schreiben, Satz im Protokoll anlegen ([`Journal::sichern`]), Ziel löschen
//! und schreiben (Aufrufer), Satz abschliessen ([`Journal::fertig`]). Beim
//! Start holt [`Journal::nachholen`] ein unterbrochenes Schreiben nach. Das
//! Ziel hat danach immer den alten oder den neuen Inhalt, nie einen halben.
//!
//! Nachgeholt wird nur, was sicher noch gilt: der neueste Satz je Ziel, und
//! nur, wenn seither niemand sonst geschrieben hat – eine ältere Version ohne
//! Journal oder ein neu aufgespieltes Abbild. Das zeigt der Zähler des
//! Verschleissausgleichs ([`Umzug`]), den jeder Satz mitführt. Er steigt nur
//! mit jeder 16. Löschung: Schreibt eine ältere Version weniger als das,
//! bleibt es unbemerkt (dazu müsste sie direkt auf einen Abbruch folgen und
//! danach wieder diese Version starten).
//!
//! Aufbau: der erste Sektor ist das Protokoll (128 Sätze zu 32 Byte), die
//! übrigen sind Plätze, reihum benutzt (Verschleiss). Nur Rechnen und
//! Flash-Zugriff über [`Flash`] – der PC-Test schaltet nach jeder
//! Teiloperation den Strom ab.

use crate::ordnen::Ordnen;

/// Grösse eines Sektors.
pub const SEKTOR: usize = 4096;
const SATZ: usize = 32;
const SAETZE: usize = SEKTOR / SATZ;
const MARKE: u32 = 0x4A52_4E4D;

/// Roher Flash. `false` = Fehler.
pub trait Flash {
    fn lesen(&self, adresse: u32, ziel: &mut [u8]) -> bool;
    /// Einen Sektor löschen (alles 0xFF).
    fn loeschen(&self, adresse: u32) -> bool;
    /// Schreiben setzt nur Bits auf 0.
    fn schreiben(&self, adresse: u32, daten: &[u8]) -> bool;
}

/// Ein begonnenes Schreiben (für [`Journal::fertig`]).
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct Satz(usize);

impl Satz {
    /// Für die C-Schnittstelle der Firmware.
    pub fn nummer(self) -> usize {
        self.0
    }
    pub fn von(nummer: usize) -> Satz {
        Satz(nummer.min(SAETZE - 1))
    }
}

/// Ergebnis von [`Journal::nachholen`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nachgeholt {
    /// So viele Sektoren wurden zu Ende geschrieben.
    pub sektoren: usize,
    /// So viele Sätze verfielen, weil seither jemand anders schrieb.
    pub veraltet: usize,
}

/// Offener Satz: sein Platz bleibt, bis das Ziel geschrieben ist.
#[derive(Clone, Copy)]
struct Offen {
    satz: usize,
    platz: usize,
    ziel: u32,
}

/// Vollständiger Satz im Protokoll. Aufbau (Worte): Marke, Nummer, Ziel,
/// Platz, CRC des Inhalts, Epoche, CRC der Worte 1–5, Schlusswort.
struct Eintrag {
    nummer: u32,
    ziel: u32,
    platz: usize,
    crc: u32,
    epoche: u32,
    offen: bool,
}

impl Eintrag {
    fn lesen(s: &[u8], plaetze: usize) -> Option<Eintrag> {
        let platz = wort(s, 3) as usize;
        (wort(s, 6) == crc32(&s[4..24]) && platz < plaetze).then(|| Eintrag {
            nummer: wort(s, 1),
            ziel: wort(s, 2),
            platz,
            crc: wort(s, 4),
            epoche: wort(s, 5),
            // Marke und Schlusswort müssen beide „offen“ sagen: Ein halb
            // gelöschtes Protokoll macht aus einem fertigen Satz (0) nicht
            // zufällig wieder die Marke
            offen: wort(s, 0) == MARKE && wort(s, 7) == u32::MAX,
        })
    }
}

pub struct Journal {
    /// Adresse des Protokolls, dahinter die Plätze
    start: u32,
    plaetze: usize,
    /// nächster freier Satz im Protokoll
    satz: usize,
    platz: usize,
    nummer: u32,
    /// Platz ist gelöscht (Bit je Platz)
    leer: u32,
    /// Offene Sätze; fest belegt (`sichern` läuft im Heap fremder Programme)
    offen: Vec<Offen>,
    /// Zum Gegenlesen, aus demselben Grund fest belegt
    puffer: Vec<u8>,
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in d {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn wort(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([d[4 * i], d[4 * i + 1], d[4 * i + 2], d[4 * i + 3]])
}

impl Journal {
    /// `sektoren` ab `start` (mindestens 3, höchstens 33) gehören dem
    /// Journal. Liest den Stand; ein nie benutzter Bereich gilt als leer.
    /// None = Bereich zu klein oder nicht lesbar.
    pub fn oeffnen(f: &impl Flash, start: u32, sektoren: usize) -> Option<Journal> {
        if !(3..=33).contains(&sektoren) {
            return None;
        }
        let mut j = Journal { start, plaetze: sektoren - 1, satz: 0, platz: 0, nummer: 0, leer: 0, offen: Vec::with_capacity(SAETZE), puffer: vec![0; SEKTOR] };
        let mut p = vec![0u8; SEKTOR];
        if !f.lesen(start, &mut p) {
            return None;
        }
        for (i, s) in p.chunks_exact(SATZ).enumerate() {
            if s.iter().any(|&b| b != 0xFF) {
                // auch angefangene und fremde Sätze sind verbraucht
                j.satz = i + 1;
            }
            if let Some(e) = Eintrag::lesen(s, j.plaetze) {
                j.nummer = j.nummer.max(e.nummer);
                j.platz = (e.platz + 1) % j.plaetze;
                if e.offen {
                    j.offen.push(Offen { satz: i, platz: e.platz, ziel: e.ziel });
                }
            }
        }
        for i in 0..j.plaetze {
            if !f.lesen(j.adresse(i), &mut p) {
                return None;
            }
            if p.iter().all(|&b| b == 0xFF) {
                j.leer |= 1 << i;
            }
        }
        Some(j)
    }

    fn adresse(&self, platz: usize) -> u32 {
        self.start + ((platz + 1) * SEKTOR) as u32
    }

    fn gehalten(&self, platz: usize) -> bool {
        self.offen.iter().any(|o| o.platz == platz)
    }

    /// Beim Start: ein unterbrochenes Schreiben nachholen. `epoche` ist der
    /// jetzige Stand ([`Umzug::epoche`]); `ziel(sektor, daten)` schreibt den
    /// Sektor (löschen, schreiben) und liefert Erfolg.
    pub fn nachholen(&mut self, f: &impl Flash, epoche: u32, mut ziel: impl FnMut(u32, &[u8]) -> bool) -> Nachgeholt {
        let mut aus = Nachgeholt::default();
        let mut p = vec![0u8; SEKTOR];
        if !f.lesen(self.start, &mut p) {
            return aus;
        }
        let alle: Vec<(usize, Eintrag)> = p.chunks_exact(SATZ).enumerate().filter_map(|(i, s)| Some((i, Eintrag::lesen(s, self.plaetze)?))).collect();
        let mut offen: Vec<&(usize, Eintrag)> = alle.iter().filter(|(_, e)| e.offen).collect();
        offen.ordnen_je(|(_, e)| e.nummer);
        let mut d = vec![0u8; SEKTOR];
        for (i, e) in offen {
            // Dasselbe Ziel wurde danach noch einmal geschrieben (auch wenn
            // jenes fertig wurde): dieser Inhalt ist überholt
            let ueberholt = alle.iter().any(|(_, x)| x.ziel == e.ziel && x.nummer > e.nummer);
            if !ueberholt && !epoche_passt(e.epoche, epoche) {
                aus.veraltet += 1;
            } else if !ueberholt {
                if !f.lesen(self.adresse(e.platz), &mut d) {
                    // beim nächsten Start noch einmal
                    continue;
                }
                if crc32(&d) == e.crc {
                    if !ziel(e.ziel, &d) {
                        continue;
                    }
                    aus.sektoren += 1;
                }
            }
            self.schliessen(f, *i);
            self.offen.retain(|o| o.satz != *i);
        }
        aus
    }

    /// Nächster Platz, der zu keinem offenen Satz gehört.
    fn freier_platz(&self) -> Option<usize> {
        (0..self.plaetze).map(|k| (self.platz + k) % self.plaetze).find(|&p| !self.gehalten(p))
    }

    /// Neuen Inhalt des Sektors `ziel` sichern. None = Journal nicht
    /// benutzbar (Flash-Fehler); dann ungeschützt schreiben.
    pub fn sichern(&mut self, f: &impl Flash, epoche: u32, ziel: u32, daten: &[u8]) -> Option<Satz> {
        if daten.len() != SEKTOR {
            return None;
        }
        if self.satz >= SAETZE {
            // hier läuft kein Schreiben; offen sind höchstens gescheiterte
            if !f.loeschen(self.start) {
                return None;
            }
            self.satz = 0;
            self.offen.clear();
        }
        // gegenlesen: ein abgenutzter oder nur scheinbar gelöschter Platz
        // fiele sonst erst beim Nachholen auf; dann der nächste
        let mut platz = None;
        for _ in 0..3 {
            let p = self.freier_platz()?;
            self.platz = (p + 1) % self.plaetze;
            let leer = self.leer & 1 << p != 0;
            self.leer &= !(1 << p);
            if (leer || f.loeschen(self.adresse(p))) && f.schreiben(self.adresse(p), daten) && f.lesen(self.start + ((p + 1) * SEKTOR) as u32, &mut self.puffer) && self.puffer == daten {
                platz = Some(p);
                break;
            }
        }
        let platz = platz?;
        self.nummer = self.nummer.wrapping_add(1);
        let mut s = [0xFFu8; 28];
        for (i, v) in [MARKE, self.nummer, ziel, platz as u32, crc32(daten), epoche].into_iter().enumerate() {
            s[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        let c = crc32(&s[4..24]);
        s[24..28].copy_from_slice(&c.to_le_bytes());
        let i = self.satz;
        self.satz += 1;
        self.offen.push(Offen { satz: i, platz, ziel });
        f.schreiben(self.start + (i * SATZ) as u32, &s).then_some(Satz(i))
    }

    /// Das Ziel ist geschrieben: Satz abschliessen, dazu ältere offene
    /// desselben Ziels (gescheiterte Versuche).
    pub fn fertig(&mut self, f: &impl Flash, s: Satz) {
        let Some(ziel) = self.offen.iter().find(|o| o.satz == s.0).map(|o| o.ziel) else { return };
        let mut i = 0;
        while i < self.offen.len() {
            let o = self.offen[i];
            if o.ziel == ziel && o.satz <= s.0 {
                self.schliessen(f, o.satz);
                self.offen.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn schliessen(&self, f: &impl Flash, satz: usize) {
        let a = self.start + (satz * SATZ) as u32;
        // erst das Schlusswort, dann die Marke
        let _ = f.schreiben(a + 28, &[0; 4]) && f.schreiben(a, &[0; 4]);
    }

    /// Einen benutzten Platz im Voraus löschen (nebenher; spart beim
    /// nächsten Speichern das Löschen). Läuft in einem anderen Faden, also
    /// auch mitten in einem Schreiben: Plätze offener Sätze bleiben. true =
    /// es gab etwas zu tun.
    pub fn vorbereiten(&mut self, f: &impl Flash) -> bool {
        for k in 0..self.plaetze {
            let i = (self.platz + k) % self.plaetze;
            if self.leer & 1 << i == 0 && !self.gehalten(i) {
                if f.loeschen(self.adresse(i)) {
                    self.leer |= 1 << i;
                }
                return true;
            }
        }
        false
    }
}

/// Gehört ein Satz der Epoche `alt` zum jetzigen Stand? Der Schreibvorgang
/// selbst kann den Zähler um eins weiterstellen.
fn epoche_passt(alt: u32, jetzt: u32) -> bool {
    alt >> 24 == jetzt >> 24 && jetzt.wrapping_sub(alt) & 0xFF_FFFF <= 1
}

/// Stand des Verschleissausgleichs von ESP-IDF (`WL_Flash.cpp`, Version 2),
/// roh aus der Partition gelesen. Er zieht nach je 16 Löschungen einen
/// Sektor um und vermerkt das im Flash – ein Zähler, den auch Versionen ohne
/// Journal weiterstellen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Umzug {
    /// Adresse des Zustands (Kopf 64 Byte, dann 16 Byte je Umzug)
    adresse: u32,
    geraet: u32,
    /// Umzüge je Runde
    je_runde: u32,
    runde: u32,
    stelle: u32,
}

impl Umzug {
    /// Partition ab `start` mit `laenge` Byte. None = kein lesbarer Zustand.
    pub fn lesen(f: &impl Flash, start: u32, laenge: u32) -> Option<Umzug> {
        let sektoren = laenge / SEKTOR as u32;
        let zustand = (64 + sektoren * 16).div_ceil(SEKTOR as u32) * SEKTOR as u32;
        let adresse = start + laenge.checked_sub(SEKTOR as u32 + 2 * zustand)?;
        let mut k = [0u8; 32];
        f.lesen(adresse, &mut k).then_some(())?;
        let mut u = Umzug { adresse, geraet: wort(&k, 7), je_runde: wort(&k, 1), runde: wort(&k, 2), stelle: 0 };
        if wort(&k, 5) != SEKTOR as u32 || wort(&k, 6) != 2 || !(2..=sektoren).contains(&u.je_runde) || u.runde > sektoren {
            return None;
        }
        let mut b = [0u8; 256];
        while u.stelle < u.je_runde {
            f.lesen(adresse + 64 + u.stelle * 16, &mut b).then_some(())?;
            let n = b.chunks_exact(16).take_while(|v| v.iter().any(|&x| x != 0xFF)).count() as u32;
            u.stelle = (u.stelle + n).min(u.je_runde);
            if n < 16 {
                break;
            }
        }
        Some(u)
    }

    /// Jetziger Stand: Zahl der Umzüge (24 Bit) und ein Byte des Geräts.
    /// Liest nur, was sich geändert haben kann.
    pub fn epoche(&mut self, f: &impl Flash) -> u32 {
        let mut k = [0u8; 16];
        if f.lesen(self.adresse, &mut k) && wort(&k, 2) != self.runde && wort(&k, 2) != u32::MAX {
            // neue Runde: die Vermerke beginnen von vorn
            self.runde = wort(&k, 2);
            self.stelle = 0;
        }
        while self.stelle < self.je_runde && f.lesen(self.adresse + 64 + self.stelle * 16, &mut k) && k.iter().any(|&x| x != 0xFF) {
            self.stelle += 1;
        }
        let zahl = self.runde.wrapping_mul(self.je_runde).wrapping_add(self.stelle);
        zahl & 0xFF_FFFF | (self.geraet ^ self.geraet >> 8 ^ self.geraet >> 16 ^ self.geraet >> 24) << 24
    }

    /// (Runde, Stelle) – zum Vergleich mit `fat_lesen.py`.
    pub fn stand(&self) -> (u32, u32) {
        (self.runde, self.stelle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const JOURNAL: usize = 5;
    const ZIELE: usize = 4;

    /// Flash mit Stromausfall: Nach `rest` Schritten (Löschen = 4 Schritte,
    /// Schreiben = 1 je 256 Byte) bricht die Operation mittendrin ab, alles
    /// Weitere schlägt fehl.
    struct Sim {
        d: RefCell<Vec<u8>>,
        rest: Cell<usize>,
        zufall: Cell<u32>,
    }

    impl Sim {
        fn schritt(&self) -> bool {
            let r = self.rest.get();
            self.rest.set(r.saturating_sub(1));
            r > 0
        }
        fn wuerfel(&self) -> u32 {
            let mut r = self.zufall.get();
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            self.zufall.set(r);
            r
        }
    }

    impl Flash for Sim {
        fn lesen(&self, a: u32, z: &mut [u8]) -> bool {
            z.copy_from_slice(&self.d.borrow()[a as usize..][..z.len()]);
            true
        }
        fn loeschen(&self, a: u32) -> bool {
            for _ in 0..4 {
                if !self.schritt() {
                    // halb gelöscht: beliebige Bits sind schon 1
                    let mut d = self.d.borrow_mut();
                    for b in &mut d[a as usize..][..SEKTOR] {
                        *b |= self.wuerfel() as u8;
                    }
                    return false;
                }
            }
            self.d.borrow_mut()[a as usize..][..SEKTOR].fill(0xFF);
            true
        }
        fn schreiben(&self, a: u32, q: &[u8]) -> bool {
            for (i, seite) in q.chunks(256).enumerate() {
                let ganz = self.schritt();
                let n = if ganz { seite.len() } else { self.wuerfel() as usize % seite.len() };
                let mut d = self.d.borrow_mut();
                for (z, b) in d[a as usize + i * 256..].iter_mut().zip(&seite[..n]) {
                    *z &= b;
                }
                if !ganz {
                    return false;
                }
            }
            true
        }
    }

    fn adresse(ziel: u32) -> u32 {
        ((JOURNAL + ziel as usize) * SEKTOR) as u32
    }

    fn ueberschreiben(f: &Sim, ziel: u32, d: &[u8]) -> bool {
        f.loeschen(adresse(ziel)) && f.schreiben(adresse(ziel), d)
    }

    fn inhalt(n: u32) -> Vec<u8> {
        // auch Inhalte, die fast nur aus FF bestehen
        (0..SEKTOR as u32).map(|i| if n % 3 == 0 && i > 100 { 0xFF } else { (n.wrapping_mul(2_654_435_761) >> 7).wrapping_add(i * n) as u8 }).collect()
    }

    /// `anzahl` Sektoren über das Journal schreiben; liefert, wie viele ganz
    /// durchgingen.
    fn schreiben(f: &Sim, j: &mut Journal, ab: u32, anzahl: u32, soll: &mut [Vec<u8>]) -> u32 {
        for n in ab..ab + anzahl {
            let z = n % ZIELE as u32;
            let d = inhalt(n);
            if let Some(s) = j.sichern(f, 7, z, &d) {
                // der andere Faden räumt gerade jetzt alles auf
                if n % 4 == 0 {
                    while j.vorbereiten(f) && f.rest.get() > 0 {}
                }
                if !ueberschreiben(f, z, &d) {
                    return n;
                }
                j.fertig(f, s);
            } else {
                return n;
            }
            if n % 5 == 0 {
                j.vorbereiten(f);
            }
            soll[z as usize] = d;
        }
        ab + anzahl
    }

    /// Strom aus an jeder Stelle einer Folge von 140 Schreibvorgängen (das
    /// Protokoll mit 128 Sätzen läuft dabei einmal über), auch noch während
    /// des Nachholens: Jeder Sektor hat danach den alten oder den neuen
    /// Inhalt, und das Journal arbeitet weiter.
    #[test]
    fn strom_aus_an_jeder_stelle() {
        let leer = || Sim { d: RefCell::new(vec![0xFF; (JOURNAL + ZIELE) * SEKTOR]), rest: Cell::new(usize::MAX), zufall: Cell::new(1) };
        // Ausgangslage: 100 Vorgänge sind schon durch
        let start = leer();
        let mut anfang = vec![vec![0xFF; SEKTOR]; ZIELE];
        let mut j = Journal::oeffnen(&start, 0, JOURNAL).unwrap();
        assert_eq!(schreiben(&start, &mut j, 0, 100, &mut anfang), 100);
        let bild = start.d.borrow().clone();
        // wie viele Schritte brauchen die nächsten 40?
        let ganz = leer();
        *ganz.d.borrow_mut() = bild.clone();
        ganz.rest.set(1_000_000);
        let mut j = Journal::oeffnen(&ganz, 0, JOURNAL).unwrap();
        schreiben(&ganz, &mut j, 100, 40, &mut anfang.clone());
        let schritte = 1_000_000 - ganz.rest.get();
        assert!(schritte > 40 * 40, "{schritte}");
        let mut nachgeholt = 0;
        for aus in 0..schritte {
            let f = leer();
            *f.d.borrow_mut() = bild.clone();
            f.zufall.set(aus as u32 + 1);
            f.rest.set(aus);
            let mut soll = anfang.clone();
            let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
            let bei = schreiben(&f, &mut j, 100, 40, &mut soll);
            // Neustart; jedes zweite Mal fällt der Strom auch beim Nachholen
            // aus
            if aus % 2 == 1 {
                f.rest.set(aus % 29);
                if let Some(mut j) = Journal::oeffnen(&f, 0, JOURNAL) {
                    j.nachholen(&f, 7, |z, d| ueberschreiben(&f, z, d));
                }
            }
            f.rest.set(usize::MAX);
            let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
            nachgeholt += j.nachholen(&f, 8, |z, d| ueberschreiben(&f, z, d)).sektoren;
            for z in 0..ZIELE as u32 {
                let ist = f.d.borrow()[adresse(z) as usize..][..SEKTOR].to_vec();
                let neu = bei % ZIELE as u32 == z && ist == inhalt(bei);
                assert!(ist == soll[z as usize] || neu, "Strom aus nach {aus} Schritten: Sektor {z} ist beschädigt (Vorgang {bei})");
            }
            // danach geht es normal weiter
            let mut soll = vec![Vec::new(); ZIELE];
            assert_eq!(schreiben(&f, &mut j, 200, 150, &mut soll), 350);
            for z in 0..ZIELE {
                assert!(f.d.borrow()[adresse(z as u32) as usize..][..SEKTOR] == soll[z][..]);
            }
            assert_eq!(Journal::oeffnen(&f, 0, JOURNAL).unwrap().nachholen(&f, 7, |_, _| true), Nachgeholt::default(), "nichts mehr offen");
        }
        assert!(nachgeholt > 100, "nur {nachgeholt} nachgeholt");
    }

    /// Ohne Journal zerstört derselbe Stromausfall den Sektor – der Test
    /// oben prüft also wirklich etwas.
    #[test]
    fn ohne_journal_geht_es_kaputt() {
        let f = Sim { d: RefCell::new(vec![0; (JOURNAL + ZIELE) * SEKTOR]), rest: Cell::new(5), zufall: Cell::new(1) };
        assert!(!ueberschreiben(&f, 0, &inhalt(1)));
        let d = f.d.borrow();
        let ist = &d[adresse(0) as usize..][..SEKTOR];
        assert!(ist != inhalt(1) && ist.iter().any(|&b| b != 0));
    }

    /// Fremder Inhalt im Bereich (z. B. Reste): kein Absturz, nichts wird
    /// nachgeholt, danach benutzbar; Plätze werden gleichmässig benutzt.
    #[test]
    fn fremder_inhalt_und_verschleiss() {
        let f = Sim { d: RefCell::new((0..(JOURNAL + ZIELE) * SEKTOR).map(|i| (i * 31 % 251) as u8).collect()), rest: Cell::new(usize::MAX), zufall: Cell::new(1) };
        let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
        assert_eq!(j.nachholen(&f, 7, |_, _| panic!("nichts nachzuholen")), Nachgeholt::default());
        let mut soll = vec![Vec::new(); ZIELE];
        assert_eq!(schreiben(&f, &mut j, 0, 300, &mut soll), 300);
        while j.vorbereiten(&f) {}
        assert_eq!(j.leer.count_ones() as usize, JOURNAL - 1);
        assert!(Journal::oeffnen(&f, 0, 2).is_none());
    }

    fn sim(rest: usize) -> Sim {
        Sim { d: RefCell::new(vec![0xFF; (JOURNAL + ZIELE) * SEKTOR]), rest: Cell::new(rest), zufall: Cell::new(1) }
    }

    /// Ein offener Satz wird nicht über Neueres geschrieben: seither lief eine
    /// Version ohne Journal, oder das Abbild wurde ersetzt (Epoche).
    #[test]
    fn veraltetes_bleibt_liegen() {
        for (jetzt, gilt) in [(500, true), (501, true), (502, false), (499, false), (500 | 9 << 24, false)] {
            let f = sim(usize::MAX);
            let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
            let _ = j.sichern(&f, 500, 1, &inhalt(1)).unwrap();
            // Reset; danach schrieb jemand anders
            assert!(ueberschreiben(&f, 1, &inhalt(2)));
            let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
            let r = j.nachholen(&f, jetzt, |z, d| ueberschreiben(&f, z, d));
            assert_eq!(r, if gilt { Nachgeholt { sektoren: 1, veraltet: 0 } } else { Nachgeholt { sektoren: 0, veraltet: 1 } }, "Epoche {jetzt}");
            let ist = f.d.borrow()[adresse(1) as usize..][..SEKTOR].to_vec();
            assert!(ist == inhalt(if gilt { 1 } else { 2 }), "Epoche {jetzt}");
            // verfallen heisst endgültig
            assert_eq!(Journal::oeffnen(&f, 0, JOURNAL).unwrap().nachholen(&f, 500, |_, _| panic!()), Nachgeholt::default());
        }
        // der Zähler läuft nach 24 Bit über
        assert!(epoche_passt(0x05FF_FFFF, 0x0500_0000) && !epoche_passt(0x0500_0000, 0x05FF_FFFF));
    }

    /// Schreibfehler mit Wiederholung: Der erste Satz bleibt offen, der
    /// zweite wird fertig – der erste darf nicht zurückkommen. Und solange
    /// ein Satz offen ist, bleibt sein Platz.
    #[test]
    fn gescheitertes_schreiben() {
        let f = sim(usize::MAX);
        let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
        let _ = j.sichern(&f, 7, 0, &inhalt(1)).unwrap(); // Schreiben scheitert
        let andere = j.sichern(&f, 7, 2, &inhalt(5)).unwrap();
        j.fertig(&f, andere);
        assert_eq!(j.offen.len(), 1);
        for n in 10..30 {
            // viele andere Vorgänge und Aufräumen: Platz des offenen bleibt
            let s = j.sichern(&f, 7, 3, &inhalt(n)).unwrap();
            j.fertig(&f, s);
            while j.vorbereiten(&f) {}
        }
        {
            // Neustart: jetzt würde es nachgeholt, auch nach einem Fehler dabei
            let mut k = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
            assert_eq!(k.nachholen(&f, 7, |_, _| false), Nachgeholt::default());
            while k.vorbereiten(&f) {}
            let mut k = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
            let mut richtig = false;
            let r = k.nachholen(&f, 7, |z, d| {
                richtig = z == 0 && d == inhalt(1);
                false
            });
            assert!(richtig && r == Nachgeholt::default(), "Inhalt noch da");
        }
        // Wiederholung mit neuerem Inhalt wird fertig, der alte Satz mit ihr
        let s = j.sichern(&f, 7, 0, &inhalt(4)).unwrap();
        // Satz fertig, aber der alte wird durch einen Reset nicht mehr
        // geschlossen: die höhere Nummer zählt trotzdem
        j.schliessen(&f, s.0);
        let mut k = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
        assert_eq!(k.offen.len(), 1);
        assert_eq!(k.nachholen(&f, 7, |_, _| panic!("überholt")), Nachgeholt::default());
        assert!(k.offen.is_empty());
        j.fertig(&f, s);
        assert!(j.offen.is_empty());
    }

    /// Ein Platz, der nicht mehr hält, was man schreibt, wird übersprungen.
    #[test]
    fn abgenutzter_platz() {
        struct Defekt(Sim, u32);
        impl Flash for Defekt {
            fn lesen(&self, a: u32, z: &mut [u8]) -> bool {
                self.0.lesen(a, z)
            }
            fn loeschen(&self, a: u32) -> bool {
                self.0.loeschen(a)
            }
            fn schreiben(&self, a: u32, d: &[u8]) -> bool {
                let ok = self.0.schreiben(a, d);
                if a == self.1 {
                    self.0.d.borrow_mut()[a as usize + 77] = 0x5A;
                }
                ok
            }
        }
        let f = Defekt(sim(usize::MAX), 2 * SEKTOR as u32);
        let mut j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
        for n in 0..20 {
            let _ = j.sichern(&f, 7, 0, &inhalt(n)).unwrap();
            assert_ne!(j.offen[0].platz, 1);
            let mut da = false;
            Journal::oeffnen(&f, 0, JOURNAL).unwrap().nachholen(&f, 7, |_, d| {
                da = d == inhalt(n);
                true
            });
            assert!(da, "Vorgang {n}");
            j = Journal::oeffnen(&f, 0, JOURNAL).unwrap();
        }
    }

    /// Zustand des Verschleissausgleichs: Umzüge zählen, neue Runde, Unsinn.
    #[test]
    fn umzug_zaehlen() {
        const L: usize = 100 * SEKTOR;
        let f = Sim { d: RefCell::new(vec![0xFF; L]), rest: Cell::new(usize::MAX), zufall: Cell::new(1) };
        assert!(Umzug::lesen(&f, 0, L as u32).is_none(), "leere Partition");
        let kopf = L - 3 * SEKTOR;
        let setzen = |runde: u32| {
            let mut d = f.d.borrow_mut();
            d[kopf..kopf + SEKTOR].fill(0xFF);
            for (i, v) in [0, 97, runde, 0, 16, 4096, 2, 0xA1B2_C3D4].into_iter().enumerate() {
                d[kopf + 4 * i..][..4].copy_from_slice(&u32::to_le_bytes(v));
            }
        };
        setzen(3);
        let mut u = Umzug::lesen(&f, 0, L as u32).unwrap();
        let e0 = u.epoche(&f);
        assert_eq!(e0 & 0xFF_FFFF, 3 * 97);
        for n in 1..=96u32 {
            f.d.borrow_mut()[kopf + 64 + (n as usize - 1) * 16..][..16].fill(n as u8);
            assert_eq!(u.epoche(&f), e0 + n);
            assert_eq!(Umzug::lesen(&f, 0, L as u32).unwrap().stand(), (3, n));
        }
        setzen(4);
        assert_eq!(u.epoche(&f), e0 + 97);
        assert_eq!(Umzug::lesen(&f, 0, L as u32).unwrap().epoche(&f), e0 + 97);
    }

    /// Von Hand: Rohabbild der Partition (`WL_ABBILD`), Ausgabe wie
    /// firmware/werkzeuge/fat_lesen.py.
    #[test]
    #[ignore = "braucht ein Abbild"]
    fn umzug_im_abbild() {
        let d = std::fs::read(std::env::var("WL_ABBILD").unwrap()).unwrap();
        let l = d.len() as u32;
        let f = Sim { d: RefCell::new(d), rest: Cell::new(usize::MAX), zufall: Cell::new(1) };
        println!("Umzug: {:?}", Umzug::lesen(&f, 0, l).map(|u| u.stand()));
    }
}
