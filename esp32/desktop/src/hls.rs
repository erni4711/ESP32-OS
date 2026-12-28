//! K281: Radiosender als HLS (`.m3u8`, z. B. BBC und viele grosse Sender): Statt
//! eines Stroms gibt es eine Liste mit Stücken zu wenigen Sekunden, die der
//! Server laufend erneuert. Liste und Stücke holt ein eigener Faden, der Ton
//! kommt in denselben Puffer wie bei gewöhnlichen Sendern ([`crate::radio`]).
//!
//! Gelesen werden MPEG-TS und blosse AAC- oder MP3-Stücke. Verschlüsseltes und
//! Stücke in MP4 spielen nicht; dann steht das im Fenster.

use crate::radio::{self, Filter, Kopf, Ziel};
use kern::abruf::Nebenher;
use kern::netz;
use kern::sprache::t;
use kern::sys;

/// Grösstes Stück (10 s zu 320 kbit/s sind 400 KB)
const STUECK_MAX: usize = 640 * 1024;
/// So viele Stücke vor dem Ende einer laufenden Liste geht es los.
const RUECKSTAND: usize = 3;
/// Fehlschläge nacheinander, bis die Verbindung als abgerissen gilt.
const FEHLER_MAX: u32 = 4;

/// Was in einer Liste steht.
#[derive(Debug, Default, PartialEq)]
pub struct Liste {
    /// Adressen der Stücke samt laufender Nummer
    pub stuecke: Vec<(u64, String)>,
    /// Längste Dauer eines Stücks in Sekunden
    pub dauer: u32,
    /// Es kommen keine weiteren
    pub ende: bool,
    /// Verschlüsselt oder in MP4
    pub fremd: bool,
}

/// Ausgabe einer Hauptliste, die für ein Radio reicht: die kleinste mit
/// mindestens 90 kbit/s, sonst die grösste (samt Bitrate in kbit/s).
pub fn ausgabe(text: &str) -> Option<(u32, String)> {
    let mut beste: Option<(u32, String)> = None;
    let mut rate = None;
    for z in text.lines().map(str::trim) {
        if let Some(r) = z.strip_prefix("#EXT-X-STREAM-INF:") {
            let zahl = r.split(',').find_map(|a| a.trim().strip_prefix("BANDWIDTH="));
            rate = Some(zahl.and_then(|b| b.parse::<u32>().ok()).unwrap_or(0) / 1000);
        } else if !z.is_empty() && !z.starts_with('#')
            && let Some(r) = rate.take()
        {
            let besser = |b: u32| if b < 90 { r > b } else { r >= 90 && r < b };
            if beste.as_ref().is_none_or(|b| besser(b.0)) {
                beste = Some((r, z.to_string()));
            }
        }
    }
    beste
}

pub fn lesen(text: &str) -> Liste {
    let mut l = Liste { dauer: 6, ..Default::default() };
    let mut nr = 0;
    for z in text.lines().map(str::trim) {
        let wert = |name: &str| z.strip_prefix(name);
        if let Some(n) = wert("#EXT-X-MEDIA-SEQUENCE:") {
            nr = n.trim().parse().unwrap_or(0);
        } else if let Some(d) = wert("#EXT-X-TARGETDURATION:") {
            l.dauer = d.trim().parse().unwrap_or(6).clamp(1, 60);
        } else if z == "#EXT-X-ENDLIST" {
            l.ende = true;
        } else if wert("#EXT-X-MAP").is_some() || wert("#EXT-X-KEY:").is_some_and(|k| !k.contains("METHOD=NONE")) {
            l.fremd = true;
        } else if !z.is_empty() && !z.starts_with('#') {
            l.stuecke.push((nr, z.to_string()));
            nr += 1;
        }
    }
    l
}

/// Ton aus einem Stück an `aus` hängen; false: nichts, was hier spielt.
pub fn ton(d: &[u8], aus: &mut Vec<u8>) -> bool {
    if d.first() == Some(&0x47) && d.get(188).is_none_or(|b| *b == 0x47) {
        return aus_ts(d, aus);
    }
    // Zeitmarke davor (ID3, Länge zu je 7 Bit)
    let ab = match d.get(..10) {
        Some(k) if k.starts_with(b"ID3") => 10 + k[6..].iter().fold(0, |n, b| n << 7 | usize::from(b & 127)),
        _ => 0,
    };
    let rest = d.get(ab..).unwrap_or(&[]);
    let gut = rest.len() > 1 && rest[0] == 0xFF && rest[1] & 0xE0 == 0xE0;
    if gut {
        aus.extend_from_slice(rest);
    }
    gut
}

/// MPEG-TS: Pakete zu 188 Byte. Der Ton ist der erste Strom, dessen Pakete mit
/// der Kennung C0 bis DF beginnen.
fn aus_ts(d: &[u8], aus: &mut Vec<u8>) -> bool {
    let mut strom = None;
    for p in d.chunks_exact(188) {
        let nummer = u16::from(p[1] & 0x1F) << 8 | u16::from(p[2]);
        let ab = if p[3] & 0x20 != 0 { 5 + usize::from(p[4]) } else { 4 };
        if p[0] != 0x47 || p[3] & 0x10 == 0 || ab >= 188 {
            continue;
        }
        let mut n = &p[ab..];
        if p[1] & 0x40 != 0 {
            if n.len() < 9 || n[..3] != [0, 0, 1] || n[3] & 0xE0 != 0xC0 {
                continue;
            }
            strom = strom.or(Some(nummer));
            n = n.get(9 + usize::from(n[8])..).unwrap_or(&[]);
        }
        if strom == Some(nummer) {
            aus.extend_from_slice(n);
        }
    }
    strom.is_some()
}

/// Eine Adresse ganz holen (blockiert, nur im eigenen Faden).
fn holen(mut z: Ziel) -> Result<Vec<u8>, String> {
    let weg = || t("The station doesn't answer. Try again later.", "Der Sender antwortet nicht. Versuche es später nochmals.").to_string();
    for _ in 0..radio::MAX_WEGE {
        let l = radio::verbinden(&z)?;
        let (mut roh, mut inhalt) = (Vec::new(), Vec::new());
        let mut kopf: Option<(Kopf, Filter)> = None;
        let mut b = [0u8; 4096];
        let mut letzte = sys::zeitzaehler();
        loop {
            match netz::empfangen(l.nummer(), &mut b, netz::MSG_DONTWAIT) {
                Ok(0) => break,
                Ok(n) => {
                    letzte = sys::zeitzaehler();
                    match kopf.as_mut() {
                        Some((_, f)) => {
                            f.durch(&b[..n], &mut inhalt);
                        }
                        None => {
                            roh.extend_from_slice(&b[..n]);
                            if let Some((k, ab)) = radio::kopf_lesen(&roh) {
                                let mut f = Filter::neu(&k);
                                f.durch(&roh[ab..], &mut inhalt);
                                kopf = Some((k, f));
                            }
                        }
                    }
                    if inhalt.len().max(roh.len()) > STUECK_MAX || kopf.as_ref().is_some_and(|(_, f)| f.zu_ende()) {
                        break;
                    }
                }
                Err(netz::fehler::EWOULDBLOCK) if sys::zeitzaehler().wrapping_sub(letzte) <= radio::STILL_FRIST => sys::warten(1),
                Err(_) => break,
            }
        }
        match kopf.map(|(k, _)| k) {
            Some(k) if k.status / 100 == 3 => z = radio::umleitung(&z, &k.ort.unwrap_or_default())?,
            Some(k) if k.status == 200 && !inhalt.is_empty() => return Ok(inhalt),
            _ => return Err(weg()),
        }
    }
    Err(weg())
}

/// Ein laufender Sender.
pub struct Hls {
    /// Adresse der Liste, darauf beziehen sich die Stücke
    basis: Ziel,
    /// nächstes Stück, das noch fehlt; `None`: erste Liste
    naechstes: Option<u64>,
    offen: Vec<(u64, String)>,
    dauer: u32,
    ende: bool,
    /// Unterwegs: Liste (true) oder Stück
    lauf: Option<(bool, Nebenher<Result<Vec<u8>, String>>)>,
    fehler: u32,
    /// frühestens dann wieder etwas holen (Hundertstel)
    ab: u32,
}

impl Hls {
    /// `text`: die Liste, eben von `basis` geholt.
    pub fn neu(basis: Ziel, text: &str) -> Result<Hls, String> {
        let mut h = Hls { basis, naechstes: None, offen: Vec::new(), dauer: 6, ende: false, lauf: None, fehler: 0, ab: sys::zeitzaehler() };
        h.liste(text)?;
        Ok(h)
    }

    fn liste(&mut self, text: &str) -> Result<(), String> {
        let l = lesen(text);
        if l.fremd {
            return Err(t("Encrypted or unknown format", "Verschlüsselt oder unbekanntes Format").into());
        }
        (self.dauer, self.ende) = (l.dauer, l.ende);
        let anfang = match self.naechstes {
            // (fängt die Liste neu an zu zählen, geht es am Ende weiter)
            Some(n) if l.stuecke.last().is_none_or(|s| s.0 + 1 >= n) => n,
            _ if l.ende => 0,
            _ => l.stuecke.len().checked_sub(RUECKSTAND).map_or(0, |i| l.stuecke[i].0),
        };
        for s in l.stuecke.into_iter().filter(|s| s.0 >= anfang) {
            self.naechstes = Some(s.0 + 1);
            self.offen.push(s);
        }
        Ok(())
    }

    /// Nächster Schritt; `platz`: ein weiteres Stück hat Platz. Der Ton kommt
    /// an `aus`. false: zu Ende oder abgerissen.
    pub fn schritt(&mut self, platz: bool, aus: &mut Vec<u8>) -> Result<bool, String> {
        let jetzt = sys::zeitzaehler();
        if let Some((war_liste, l)) = &self.lauf {
            let war_liste = *war_liste;
            let Some(r) = l.fertig() else { return Ok(true) };
            self.lauf = None;
            match r {
                Ok(b) if war_liste => {
                    self.fehler = 0;
                    let vorher = self.offen.len();
                    self.liste(&String::from_utf8_lossy(&b))?;
                    // nichts Neues: nach der halben Dauer wieder nachsehen
                    self.ab = jetzt.wrapping_add(if self.offen.len() > vorher { 0 } else { self.dauer * 50 });
                }
                Ok(b) => {
                    self.fehler = 0;
                    if !ton(&b, aus) {
                        return Err(t("Nothing from this station plays here", "Von diesem Sender spielt hier nichts").into());
                    }
                }
                Err(_) => {
                    self.fehler += 1;
                    self.ab = jetzt.wrapping_add(100 * self.fehler);
                }
            }
        }
        if self.fehler >= FEHLER_MAX || (self.ende && self.offen.is_empty()) {
            return Ok(false);
        }
        if platz && jetzt.wrapping_sub(self.ab) as i32 >= 0 {
            let (liste, z) = if self.offen.is_empty() { (true, self.basis.clone()) } else { (false, radio::umleitung(&self.basis, &self.offen.remove(0).1)?) };
            self.lauf = Some((liste, Nebenher::neu(kern::abruf::STAPEL_TLS, move || holen(z))));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen() {
        let haupt = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=48000,CODECS=\"mp4a.40.5\"\na.m3u8\n#EXT-X-STREAM-INF:PROGRAM-ID=1,BANDWIDTH=96000\nb.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=320000\nc.m3u8\n";
        assert_eq!(ausgabe(haupt), Some((96, "b.m3u8".into())));
        assert_eq!(ausgabe("#EXT-X-STREAM-INF:BANDWIDTH=48000\na\n#EXT-X-STREAM-INF:BANDWIDTH=64000\nb\n"), Some((64, "b".into())));
        assert_eq!(ausgabe("#EXTM3U\n#EXTINF:6,\nx.ts\n"), None);
        let l = lesen("#EXTM3U\r\n#EXT-X-TARGETDURATION:8\r\n#EXT-X-MEDIA-SEQUENCE:41\r\n#EXTINF:7.9,\r\na.ts\r\n#EXTINF:8,\r\nb.ts\r\n");
        assert_eq!(l, Liste { stuecke: vec![(41, "a.ts".into()), (42, "b.ts".into())], dauer: 8, ende: false, fremd: false });
        assert!(lesen("#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n").fremd && lesen("#EXT-X-MAP:URI=\"i.mp4\"\n").fremd);
        assert!(!lesen("#EXT-X-KEY:METHOD=NONE\n").fremd);
    }

    #[test]
    fn ton_aus_stuecken() {
        let mut aus = Vec::new();
        // Zeitmarke mit 4 Byte Inhalt, dann AAC
        assert!(ton(b"ID3\x04\0\0\0\0\0\x04abcd\xFF\xF1xy", &mut aus));
        assert_eq!(aus, b"\xFF\xF1xy");
        assert!(!ton(b"\0\0\0\x18ftypmp42", &mut aus) && !ton(b"", &mut aus) && !ton(b"ID3", &mut aus));
        // MPEG-TS: Tabelle, Bild, Ton in zwei Paketen (das zweite mit Füllung)
        let paket = |id: u8, anfang: bool, inhalt: &[u8]| {
            let mut p = vec![0x47, if anfang { 0x40 } else { 0 }, id, 0x10];
            if inhalt.len() < 184 {
                p[3] = 0x30;
                let n = 183 - inhalt.len();
                p.push(n as u8);
                p.extend(vec![0xFF; n]);
            }
            p.extend_from_slice(inhalt);
            p
        };
        let mut ts = paket(0, true, &[0; 184]);
        ts.extend(paket(5, true, b"\0\0\x01\xE0\0\0\x80\0\0BILD"));
        ts.extend(paket(6, true, b"\0\0\x01\xC0\0\0\x80\x80\x05zeit!TON"));
        ts.extend(paket(5, false, b"BILD"));
        ts.extend(paket(6, false, b"-WEITER"));
        aus.clear();
        assert!(ton(&ts, &mut aus));
        assert_eq!(aus, b"TON-WEITER");
        // abgeschnitten: kein Absturz
        for n in 0..ts.len() {
            aus.clear();
            ton(&ts[..n], &mut aus);
        }
    }
}
