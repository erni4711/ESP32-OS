//! Z126: Tempotest der Netzwerk-Werkzeuge (Reiter „Tempo“): Laden, Senden
//! und Reaktionszeit der Internet-Verbindung, gemessen gegen den offenen
//! Messdienst von Cloudflare. Übertragen werden nur Nullen bzw. Zufall des
//! Dienstes, keine Daten des Nutzers.
//!
//! Unverschlüsselt (Port 80): gemessen wird die Leitung, nicht das Rechnen an
//! der Verschlüsselung. Das Tempo der letzten Sekunde steht im Bogen; der
//! Wert am Ende ist der Schnitt ohne die erste Sekunde (Anlauf von TCP).

use crate::ui::{self, Lage, Schrift, Zeichen};
use kern::netz;
use kern::sprache::t;
use kern::sys;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

const HOST: &str = "speed.cloudflare.com";
/// So lange wird je Richtung gemessen.
const DAUER: Duration = Duration::from_millis(7000);
/// Höchstens so viel wird übertragen (Laden, Senden).
const LADEN_MAX: u32 = 40_000_000;
const SENDEN_MAX: u32 = 20_000_000;
/// Anlauf, der nicht zählt.
const ANLAUF: u32 = 1000;
/// Abstand der Messpunkte (ms).
const TAKT: u32 = 250;
/// Ohne ein einziges Byte in dieser Zeit gilt die Leitung als tot.
const STILL: Duration = Duration::from_millis(5000);

/// Testhaken: Messdienst statt [`HOST`] (Tests messen nie im Internet).
static TEST_IP: AtomicU32 = AtomicU32::new(0);
static TEST_PORT: AtomicU16 = AtomicU16::new(0);

pub fn test_ziel_setzen(a: SocketAddrV4) {
    TEST_IP.store(u32::from(*a.ip()), Relaxed);
    TEST_PORT.store(a.port(), Relaxed);
}

/// Letztes Ergebnis für die Tests und den Autopiloten: Schritt, Laden und
/// Senden in kbit/s (0 = keines), Reaktionszeit in ms.
static ZULETZT: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

pub fn zuletzt() -> [u32; 4] {
    ZULETZT.each_ref().map(|a| a.load(Relaxed))
}

fn merken(m: &Tempo) {
    let werte = [m.schritt as u32, m.laden.unwrap_or(0), m.senden.unwrap_or(0), m.reaktion.unwrap_or(0)];
    for (a, w) in ZULETZT.iter().zip(werte) {
        a.store(w, Relaxed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Schritt {
    /// noch nicht gemessen
    #[default]
    Ruhe,
    Reaktion,
    Laden,
    Senden,
    Fertig,
}

/// Stand einer Messung.
#[derive(Clone, Debug, Default)]
pub struct Tempo {
    pub schritt: Schritt,
    /// Reaktionszeit in ms
    pub reaktion: Option<u32>,
    /// Ergebnisse in kbit/s
    pub laden: Option<u32>,
    pub senden: Option<u32>,
    /// Tempo der letzten Sekunde (kbit/s)
    pub jetzt: u32,
    /// Verlauf beider Richtungen (kbit/s je Messpunkt)
    pub verlauf: [Vec<u32>; 2],
}

/// Bytes in `ms` → kbit/s.
fn kbit(bytes: u32, ms: u32) -> u32 {
    (u64::from(bytes) * 8 / u64::from(ms.max(1))) as u32
}

/// Messpunkte einer Richtung: (ms seit dem Start, Bytes bis dahin).
#[derive(Default)]
struct Messung(Vec<(u32, u32)>);

impl Messung {
    /// Tempo der letzten Sekunde.
    fn jetzt(&self) -> u32 {
        let Some(&(t1, b1)) = self.0.last() else { return 0 };
        let &(t0, b0) = self.0.iter().rev().find(|p| p.0 + 1000 <= t1).unwrap_or(&(0, 0));
        kbit(b1 - b0, t1 - t0)
    }

    /// Schnitt ohne den Anlauf (bei sehr kurzer Messung: über alles).
    fn ergebnis(&self) -> Option<u32> {
        let &(t1, b1) = self.0.last().filter(|p| p.1 > 0)?;
        let &(t0, b0) = self.0.iter().find(|p| p.0 >= ANLAUF && p.0 + ANLAUF <= t1).unwrap_or(&(0, 0));
        Some(kbit(b1 - b0, t1 - t0))
    }
}

/// Mbit/s für die Anzeige: „0,42“, „8,4“, „94“.
pub fn zahl(kbit: u32) -> String {
    let s = match kbit {
        0 => "0".into(),
        1..=994 => format!("{}.{:02}", kbit / 1000, (kbit % 1000 + 5) / 10),
        995..=99_949 => format!("{}.{}", (kbit + 50) / 1000, (kbit + 50) % 1000 / 100),
        _ => ((kbit + 500) / 1000).to_string(),
    };
    if kern::sprache::aktuell() == kern::sprache::Sprache::Deutsch { s.replace('.', ",") } else { s }
}

/// Offener Socket; schliesst sich beim Verwerfen (beim Programmende tut es
/// der Kern).
struct Leitung(u32);

impl Drop for Leitung {
    fn drop(&mut self) {
        let _ = netz::schliessen(self.0);
    }
}

fn verbinden(a: SocketAddrV4) -> Result<Leitung, String> {
    let fehler = |_| t("The test server does not answer", "Der Messdienst antwortet nicht").to_string();
    let l = Leitung(netz::oeffnen(netz::AF_INET4, netz::SOCK_STREAM, netz::IPPROTO_TCP).map_err(fehler)?);
    netz::verbinden(l.0, a).map_err(fehler)?;
    Ok(l)
}

/// Bekam das Programm sein Ende gesagt (Kreuz) oder „Stopp“?
pub enum Weiter {
    Ja,
    Stopp,
    Ende,
}

/// Ganze Messung; `zeigen` zeichnet den Stand und sagt, ob es weitergeht.
/// Liefert `Ok(true)`, wenn das Programm enden soll.
pub fn messen(m: &mut Tempo, zeigen: &mut dyn FnMut(&Tempo) -> Weiter) -> Result<bool, String> {
    *m = Tempo { schritt: Schritt::Reaktion, ..Tempo::default() };
    let r = ablauf(m, zeigen);
    m.jetzt = 0;
    m.schritt = if m.laden.is_some() { Schritt::Fertig } else { Schritt::Ruhe };
    merken(m);
    r
}

fn ablauf(m: &mut Tempo, zeigen: &mut dyn FnMut(&Tempo) -> Weiter) -> Result<bool, String> {
    macro_rules! stand {
        () => {
            merken(m);
            match zeigen(m) {
                Weiter::Ja => {}
                Weiter::Stopp => return Ok(false),
                Weiter::Ende => return Ok(true),
            }
        };
    }
    stand!();
    let ziel = match TEST_PORT.load(Relaxed) {
        port if port != 0 => SocketAddrV4::new(Ipv4Addr::from(TEST_IP.load(Relaxed)), port),
        _ if !kern::wlan::zustand().verbunden => return Err(t("Not connected to Wi-Fi", "Nicht mit einem WLAN verbunden").into()),
        _ => *netz::aufloesen(HOST, 80).ok().as_ref().and_then(|v| v.first()).ok_or_else(|| t("No internet connection", "Keine Internet-Verbindung").to_string())?,
    };
    // Reaktion: der schnellste von vier Verbindungsaufbauten
    for _ in 0..4 {
        let start = Instant::now();
        drop(verbinden(ziel)?);
        let ms = start.elapsed().as_millis().max(1) as u32;
        m.reaktion = Some(m.reaktion.map_or(ms, |r| r.min(ms)));
        stand!();
    }
    for richtung in [Schritt::Laden, Schritt::Senden] {
        let i = usize::from(richtung == Schritt::Senden);
        (m.schritt, m.jetzt) = (richtung, 0);
        stand!();
        let l = verbinden(ziel)?;
        let kopf = if i == 0 {
            format!("GET /__down?bytes={LADEN_MAX} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\r\n")
        } else {
            format!("POST /__up HTTP/1.1\r\nHost: {HOST}\r\nContent-Type: application/octet-stream\r\nContent-Length: {SENDEN_MAX}\r\nConnection: close\r\n\r\n")
        };
        netz::senden(l.0, kopf.as_bytes(), 0).map_err(|_| abgerissen())?;
        let mut puffer = vec![0u8; 16 * 1024];
        if i == 0 {
            antwort_pruefen(&l, &mut puffer)?;
        }
        let mut punkte = Messung::default();
        let (start, mut bytes, mut zuletzt, mut punkt) = (Instant::now(), 0u32, Instant::now(), 0);
        loop {
            let r = if i == 0 { netz::empfangen(l.0, &mut puffer, netz::MSG_DONTWAIT) } else { netz::senden(l.0, &puffer, netz::MSG_DONTWAIT) };
            let fertig = match r {
                Ok(0) => true,
                Ok(n) => {
                    bytes += n as u32;
                    zuletzt = Instant::now();
                    bytes >= if i == 0 { LADEN_MAX } else { SENDEN_MAX }
                }
                Err(netz::fehler::EWOULDBLOCK) => {
                    if zuletzt.elapsed() > STILL {
                        return Err(abgerissen());
                    }
                    std::thread::sleep(Duration::from_millis(2));
                    false
                }
                // schon gemessen: das bisherige Ergebnis gilt
                Err(_) if bytes > 0 => true,
                Err(_) => return Err(abgerissen()),
            };
            let ms = start.elapsed().as_millis() as u32;
            let ende = fertig || start.elapsed() >= DAUER;
            if ms >= punkt + TAKT || ende {
                punkt = ms;
                punkte.0.push((ms, bytes));
                m.jetzt = punkte.jetzt();
                m.verlauf[i].push(m.jetzt);
                if ende {
                    break;
                }
                stand!();
            }
        }
        let e = punkte.ergebnis();
        *(if i == 0 { &mut m.laden } else { &mut m.senden }) = e;
        stand!();
    }
    Ok(false)
}

fn abgerissen() -> String {
    t("The connection was lost during the test", "Die Verbindung riss während der Messung ab").into()
}

/// Statuszeile der Antwort lesen (was vom Inhalt schon mitkam, zählt nicht).
fn antwort_pruefen(l: &Leitung, puffer: &mut [u8]) -> Result<(), String> {
    let start = Instant::now();
    let n = loop {
        match netz::empfangen(l.0, puffer, netz::MSG_DONTWAIT) {
            Ok(n) if n > 0 => break n,
            Err(netz::fehler::EWOULDBLOCK) if start.elapsed() < STILL => std::thread::sleep(Duration::from_millis(2)),
            _ => return Err(abgerissen()),
        }
    };
    let status = std::str::from_utf8(&puffer[..n.min(12)]).ok().and_then(|s| s.strip_prefix("HTTP/1.")?.get(2..5)?.parse::<u32>().ok());
    match status {
        Some(200) => Ok(()),
        Some(429) => Err(t("Too many tests in a row. Try again later.", "Zu viele Messungen hintereinander. Später nochmals versuchen.").into()),
        s => Err(format!("{} (HTTP {})", t("The test server refused", "Der Messdienst lehnte ab"), s.unwrap_or(0))),
    }
}

// --------------------------------------------------------------- Zeichnen

/// Punkte des Bogens: Mitte (0, 0), Radius 1000, von unten links über oben
/// nach unten rechts (270°).
const PUNKTE: usize = 41;

fn bogen_punkt(i: usize) -> (f32, f32) {
    let w = (135.0 + 270.0 * i as f32 / (PUNKTE - 1) as f32).to_radians();
    (w.cos(), w.sin())
}

/// So viele Punkte leuchten: logarithmisch, 0 … 100 Mbit/s (1 Mbit/s bei
/// 15 %, 10 bei der Hälfte).
fn leuchtende(kbit: u32) -> usize {
    if kbit == 0 {
        return 0;
    }
    let t = (1.0 + kbit as f32 / 1000.0).ln() / 101f32.ln();
    ((t * (PUNKTE - 1) as f32).round() as usize + 1).min(PUNKTE)
}

/// Der Reiter: links der Bogen mit dem Tempo, rechts die drei Werte.
pub fn zeichnen(m: &Tempo, (x, y, b, h): Lage) {
    let f = ui::farben();
    let akzent = kern::thema::akzent();
    let bb = 214;
    let laeuft = matches!(m.schritt, Schritt::Reaktion | Schritt::Laden | Schritt::Senden);
    let gross = match m.schritt {
        Schritt::Laden | Schritt::Senden => m.jetzt,
        _ => m.laden.unwrap_or(0),
    };
    let unter = match m.schritt {
        Schritt::Ruhe => t("ready", "bereit"),
        Schritt::Reaktion => t("connecting", "verbindet"),
        Schritt::Senden => t("Upload", "Senden"),
        _ => t("Download", "Laden"),
    };
    let zeilen = [
        (Zeichen::Laden, t("Download", "Laden"), m.laden, Schritt::Laden, &m.verlauf[0][..]),
        (Zeichen::Teilen, t("Upload", "Senden"), m.senden, Schritt::Senden, &m.verlauf[1][..]),
    ];
    let wert = |k: Option<u32>, an: bool| match k {
        Some(k) => (zahl(k), " Mbit/s"),
        None if an => (zahl(m.jetzt), " Mbit/s"),
        None => ("–".to_string(), ""),
    };
    let texte: Vec<(String, &str)> = zeilen.iter().map(|z| wert(z.2, m.schritt == z.3)).collect();
    let reaktion = m.reaktion.map_or("–".into(), |ms| format!("{ms} ms"));
    let (mitte, an) = (zahl(gross), leuchtende(gross));
    sys::malen(|z| {
        // Bogen
        ui::z_karte(z, f, (x, y, bb, h));
        // (über einer Meldung ist er kleiner)
        let r = (h * 76 / 186) as f32;
        let (cx, cy) = (x + bb / 2, y + h / 2 + h / 23);
        for i in 0..PUNKTE {
            let (px, py) = bogen_punkt(i);
            let (px, py) = (cx + (px * r).round() as i32, cy + (py * r).round() as i32);
            let (g, farbe) = if i < an { (8, (akzent, 256)) } else { (6, f.fuellung) };
            ui::z_schleier(z, (px - g / 2, py - g / 2, g, g), g / 2, farbe);
        }
        ui::z_mitte(z, x, cy - 6, bb, Schrift::Riesig, &mitte, f.text);
        ui::z_mitte(z, x, cy + 22, bb, Schrift::Klein, "Mbit/s", f.text2);
        ui::z_mitte(z, x, cy + h / 3, bb, Schrift::KleinFett, unter, if laeuft { akzent } else { f.text2 });
        // Werte
        let (rx, rb) = (x + bb + 10, b - bb - 10);
        ui::z_karte(z, f, (rx, y, rb, h));
        let zh = h / 3;
        for (i, ((zeichen, name, _, schritt, verlauf), (zahl, einheit))) in zeilen.iter().zip(&texte).enumerate() {
            let zy = y + i as i32 * zh;
            let aktiv = m.schritt == *schritt;
            ui::z_zeichen(z, rx + 24, zy + zh / 2, 20, *zeichen, if aktiv { akzent } else { f.text2 });
            ui::z_text(z, rx + 46, zy + zh / 2 - 11, 130, Schrift::Klein, name, f.text2);
            let e = ui::z_text(z, rx + 46, zy + zh / 2 + 10, 90, Schrift::Titel, zahl, f.text);
            ui::z_text(z, rx + 46 + e, zy + zh / 2 + 11, 60, Schrift::Klein, einheit, f.text2);
            // Verlauf als feine Balken, der höchste füllt die Zeile
            let hoch = verlauf.iter().copied().max().unwrap_or(0).max(1);
            for (j, &k) in verlauf.iter().take(28).enumerate() {
                let bh = (k as i32 * (zh - 22) / hoch as i32).max(3);
                ui::z_schleier(z, (rx + rb - 14 - 28 * 6 + j as i32 * 6, zy + zh - 11 - bh, 4, bh), 2, (akzent, if aktiv { 256 } else { 150 }));
            }
            ui::z_linie(z, f, rx + 14, zy + zh, rb - 28);
        }
        let zy = y + 2 * zh;
        ui::z_zeichen(z, rx + 24, zy + zh / 2, 20, Zeichen::Puls, if m.schritt == Schritt::Reaktion { akzent } else { f.text2 });
        ui::z_text(z, rx + 46, zy + zh / 2 - 11, 130, Schrift::Klein, t("Response", "Reaktion"), f.text2);
        ui::z_text(z, rx + 46, zy + zh / 2 + 10, 90, Schrift::Titel, &reaktion, f.text);
        let fuss = ["Server: Cloudflare", t("Up to 60 MB of data", "Bis zu 60 MB Daten")];
        for (i, s) in fuss.iter().enumerate() {
            ui::z_rechts(z, rx + rb - 14, zy + zh / 2 - 9 + i as i32 * 18, rb - 150, Schrift::Klein, s, f.text3);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechnet_das_tempo() {
        // 1 MB in 1 s sind 8 Mbit/s
        assert_eq!(kbit(1_000_000, 1000), 8000);
        assert_eq!(kbit(u32::MAX, 1000), 34_359_738);
        assert_eq!(kbit(5, 0), 40);
        // Anlauf (langsam), dann gleichmässig 2 MB/s
        let m = Messung((1..=16).map(|i| (i * 250, if i <= 4 { i * 10_000 } else { 40_000 + (i - 4) * 500_000 })).collect());
        assert_eq!(m.ergebnis(), Some(16_000));
        assert_eq!(m.jetzt(), 16_000);
        // kurze Messung: alles zählt
        assert_eq!(Messung(vec![(500, 1_000_000)]).ergebnis(), Some(16_000));
        assert_eq!(Messung(vec![(500, 0)]).ergebnis(), None);
        assert_eq!(Messung::default().ergebnis(), None);
        assert_eq!(Messung::default().jetzt(), 0);
    }

    #[test]
    fn zahlen_und_bogen() {
        let z = |k| zahl(k).replace(',', ".");
        assert_eq!([z(0), z(424), z(994), z(995), z(8449), z(8450), z(99_949), z(99_950), z(123_400)], ["0", "0.42", "0.99", "1.0", "8.4", "8.5", "99.9", "100", "123"]);
        assert_eq!((leuchtende(0), leuchtende(1), leuchtende(100_000), leuchtende(900_000)), (0, 1, PUNKTE, PUNKTE));
        assert!((8..11).contains(&(leuchtende(1000) + 1)) || leuchtende(1000) == 7, "{}", leuchtende(1000));
        assert!((18..24).contains(&leuchtende(10_000)));
    }
}
