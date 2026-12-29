//! Z47 (c): App „Meshtastic (Beta)“ – ESP32-OS als Meshtastic-Knoten mit
//! einem SX1262-Modul an der Stiftleiste (Waveshare, siehe
//! `docs/development/LORA.md`).
//!
//! Reiter „Chat“ (öffentlicher Kanal LongFast in Sprechblasen, eigene
//! rechts mit „weitergeleitet“, sobald ein anderer Knoten sie weitergibt),
//! „Knoten“ (Name, ID, Sprünge, SNR, zuletzt gehört) und „Info“ (eigener
//! Name, Funkeinstellungen, Sendezeit, Zähler); Wischen rollt. Der Funk läuft
//! nur, solange das Fenster offen ist; ohne Modul sagt die App, was fehlt.
//!
//! Beta: am PC gegen eine Nachbildung des Chips getestet, mit Funk erst,
//! wenn das Modul da ist.

use kern::ordnen::Ordnen;
use crate::mesh::{self, Mesh, Neu};
use crate::sx1262::{self, Ereignis, Fehler, Sx1262};
use crate::ui::{self, Art, Bildlauf, Lage, Schrift, Zeichen};
use kern::glatt;
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::sys;

pub const FX: i32 = 10;
pub const FY: i32 = 4;
pub const FW: i32 = 620;
pub const FH: i32 = 306;
pub const K_REITER: u32 = 10;
pub const K_SCHREIBEN: u32 = 20;
pub const K_NAME: u32 = 23;
pub const K_NEU_VERSUCHEN: u32 = 24;

// Aufbau (Arbeitsbereich 610 × 253)
const X: i32 = 8;
const B: i32 = 594;
const REITER: Lage = (X, 0, 370, 40);
/// Inhalt unter den Reitern: bis zum Rand oder bis zur unteren Zeile
const SICHT_Y: i32 = 46;
fn sicht_ganz() -> i32 {
    253 + crate::hoeher(24) - SICHT_Y
}
fn sicht_kurz() -> i32 {
    unten_y() - 4 - SICHT_Y
}
/// Untere Zeile: Eingabefeld, ohne Funk daneben „Erneut prüfen“
fn unten_y() -> i32 {
    205 + crate::hoeher(13)
}
const UNTEN_H: i32 = 42;
const PRUEFEN_W: i32 = 150;
/// Zeilenhöhen
const KNOTEN_H: i32 = 50;
const WERT_H: i32 = 34;
const NAME_H: i32 = 44;
const KOPF_H: i32 = 32;
/// Marke mit dem Kurznamen
const MARKE: (i32, i32) = (52, 28);
/// Sprechblase: grösste Textbreite, Zeile, Rand, Abstand zur nächsten
const BLASE_TEXT: i32 = 430;
const BLASE_ZEILE: i32 = 20;
const BLASE_RAND: (i32, i32) = (13, 7);
const BLASE_LUFT: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reiter {
    Chat,
    Knoten,
    Info,
}

struct Zustand {
    mesh: Mesh,
    funk: Result<Sx1262, Fehler>,
    reiter: Reiter,
    /// Gerollte Punkte – Chat: über der neuesten Nachricht, sonst von oben
    oben: i32,
    /// Meldung und ob alles gut ist
    meldung: Option<(String, bool)>,
    /// Länge des gerade gesendeten Pakets.
    sendet: Option<usize>,
    /// Nachricht, die noch nicht hinaus durfte
    entwurf: String,
    /// Umbrochene Nachrichten und wofür sie gelten
    blasen: Vec<Blase>,
    blasen_von: BlasenStand,
}

/// Zahl der Nachrichten, letzte, weitergeleitete, Pixelschrift, englisch.
type BlasenStand = (usize, u32, usize, bool, bool);

/// Sprechblase, fertig umbrochen.
struct Blase {
    zeilen: Vec<String>,
    /// Uhrzeit und Stand, in der letzten Zeile rechts oder darunter
    neben: String,
    b: i32,
    h: i32,
}

static ZUSTAND: crate::Textmerker = crate::Textmerker::neu();
static MELDUNG: crate::Textmerker = crate::Textmerker::neu();

/// Für Tests: „Reiter Funk N<Nachrichten> K<Knoten> S<gesendet>
/// W<weitergeleitet> o<oben>“.
pub fn stand() -> String {
    ZUSTAND.holen()
}

/// Für Tests: angezeigte Meldung.
pub fn meldung() -> String {
    MELDUNG.holen()
}

/// Anschluss an der Stiftleiste (Leisten-Pins, siehe LORA.md).
pub const VERDRAHTUNG: &str = "NSS 16, MISO 20, SCK 22, MOSI 24, BUSY 12, DIO1 14, RESET 11, RF 17, 3V3 18, GND 19";

fn jetzt_ms() -> u64 {
    u64::from(sys::zeitzaehler()) * 10
}

fn unix() -> i64 {
    let u = kern::zeit::unix();
    if u >= crate::konfig::UHR_GUELTIG_AB { u } else { 0 }
}

/// Eigene Daten: (Nummer, langer Name, Kurzname). Die Nummer kommt beim
/// ersten Start aus der WLAN-MAC (wie bei Meshtastic) und bleibt dann.
fn eigene_daten() -> (u32, String, String) {
    if let Some(s) = crate::konfig::mesh() {
        let mut t = s.split(';');
        if let (Some(n), Some(l), Some(k)) = (t.next(), t.next(), t.next()) {
            if let Ok(n) = u32::from_str_radix(n, 16) {
                if n != 0 && n != mesh::RUNDRUF && !l.is_empty() && !k.is_empty() {
                    return (n, l.into(), k.into());
                }
            }
        }
    }
    let mac = kern::wlan::zustand().mac;
    let mut n = mesh::knoten_aus_mac(&mac);
    if n == 0 || n == mesh::RUNDRUF {
        n = zufall() | 0x1000_0000;
    }
    let kurz = format!("{:04x}", n & 0xFFFF);
    let lang = format!("ESP32-OS {kurz}");
    crate::konfig::mesh_setzen(&format!("{n:08x};{lang};{kurz}"));
    (n, lang, kurz)
}

fn zufall() -> u32 {
    kern::zufall::zahl() as u32
}

/// Uhrzeit (lokal); leer, wenn die Uhr nicht gestellt ist.
fn zeit_text(unix: i64) -> String {
    if unix == 0 {
        return String::new();
    }
    let l = kern::zeit::lokal(unix).rem_euclid(86_400);
    format!("{:02}:{:02}", l / 3600, l / 60 % 60)
}

fn vor_text(ms: u64, jetzt: u64) -> String {
    let s = jetzt.saturating_sub(ms) / 1000;
    match s {
        0..=59 => t("just now", "gerade eben").into(),
        60..=3599 => format!("{} min", s / 60),
        _ => format!("{} h", s / 3600),
    }
}

fn funk_text(f: &Result<Sx1262, Fehler>) -> &'static str {
    match f {
        Ok(_) => t("LoRa on: LongFast, EU 868", "LoRa an: LongFast, EU 868"),
        Err(Fehler::KeinBus) => t("No LoRa connection on this board (Waveshare only)", "Kein LoRa-Anschluss auf diesem Board (nur Waveshare)"),
        Err(Fehler::KeinModul) => t("No LoRa module found (SX1262 at the pin header)", "Kein LoRa-Modul gefunden (SX1262 an der Stiftleiste)"),
        Err(Fehler::Haengt) => t("LoRa module does not respond (BUSY)", "LoRa-Modul antwortet nicht (BUSY)"),
    }
}

/// Nachrichten umbrechen und ausmessen (nur, wenn sich etwas geändert hat).
fn blasen_ordnen(z: &mut Zustand) {
    let v = &z.mesh.nachrichten;
    let stand = (v.len(), v.last().map_or(0, |n| n.id), v.iter().filter(|n| n.weitergeleitet).count(), kern::thema::oldschool(), t("e", "d") == "e");
    if stand == z.blasen_von {
        return;
    }
    z.blasen_von = stand;
    z.blasen = v
        .iter()
        .map(|m| {
            let mut neben = zeit_text(m.zeit);
            let mut dazu = |s: &str| {
                if !neben.is_empty() {
                    neben.push_str(" · ");
                }
                neben.push_str(s);
            };
            if m.direkt {
                dazu(t("direct", "direkt"));
            }
            if m.eigene {
                dazu(if m.weitergeleitet { t("relayed", "weitergeleitet") } else { t("sent", "gesendet") });
            }
            let zeilen = glatt::umbrechen(Schrift::Text, &crate::rss::darstellbar(&m.text), BLASE_TEXT);
            let breit = zeilen.iter().map(|s| glatt::breite(Schrift::Text, s)).max().unwrap_or(0);
            let letzte = zeilen.last().map_or(0, |s| glatt::breite(Schrift::Text, s));
            let n = glatt::breite(Schrift::Klein, &neben);
            // passt der Stand neben die letzte Zeile?
            let (b, h) = if n == 0 {
                (breit, 0)
            } else if letzte + 14 + n <= BLASE_TEXT {
                (breit.max(letzte + 14 + n), 0)
            } else {
                (breit.max(n), BLASE_ZEILE - 4)
            };
            let h = h + zeilen.len() as i32 * BLASE_ZEILE + 2 * BLASE_RAND.1;
            Blase { zeilen, neben, b: b + 2 * BLASE_RAND.0, h }
        })
        .collect();
}

/// Zeile der Seite „Info“.
enum Zeile {
    Kopf(&'static str),
    Wert(u32, &'static str, String),
    Hinweis(&'static str),
}

impl Zeile {
    fn hoehe(&self) -> i32 {
        match self {
            Zeile::Kopf(_) => KOPF_H,
            Zeile::Wert(0, ..) => WERT_H,
            Zeile::Wert(..) => NAME_H,
            Zeile::Hinweis(_) => 44,
        }
    }
}

fn info_zeilen(z: &Zustand) -> Vec<Zeile> {
    let (m, e) = (&z.mesh, &z.mesh.e);
    let wert = |name, w| Zeile::Wert(0, name, w);
    vec![
        Zeile::Kopf(t("This node", "Dieser Knoten")),
        Zeile::Wert(K_NAME, "Name", format!("{} ({})", crate::rss::darstellbar(&m.lang), m.kurz)),
        wert("ID", mesh::knoten_id(m.ich)),
        Zeile::Kopf(t("Radio", "Funk")),
        wert("LoRa", if z.funk.is_ok() { t("On", "An").into() } else { funk_text(&z.funk).into() }),
        wert(t("Channel", "Kanal"), "LongFast".into()),
        wert(t("Frequency", "Frequenz"), format!("EU 868, {}.{:03} MHz", e.frequenz_hz / 1_000_000, e.frequenz_hz / 1000 % 1000)),
        wert(t("Modulation", "Modulation"), format!("SF {}, {} kHz, 4/{}", e.sf, e.bandbreite_hz / 1000, e.coderate)),
        wert(t("Transmit power", "Sendeleistung"), format!("{} dBm", e.leistung_dbm)),
        Zeile::Kopf(t("Traffic", "Verkehr")),
        wert(t("Airtime last hour", "Sendezeit letzte Stunde"), format!("{} % ({} 10 %)", kern::sprache::zahl(f64::from(m.sendezeit(jetzt_ms())) * 100.0, 1), t("max", "höchstens"))),
        wert(t("Received", "Empfangen"), m.zaehler.empfangen.to_string()),
        wert(t("Sent", "Gesendet"), m.zaehler.gesendet.to_string()),
        wert(t("Relayed", "Weitergeleitet"), m.zaehler.weitergeleitet.to_string()),
        wert(t("Unreadable", "Nicht lesbar"), m.zaehler.fremd.to_string()),
        Zeile::Hinweis(t("Beta: radio only while this window is open; public channel only.", "Beta: Funk nur bei offenem Fenster; nur der öffentliche Kanal.")),
    ]
}

impl Zustand {
    /// Dieses Board hat keinen Anschluss für LoRa; das ändert sich nie.
    fn ohne_bus(&self) -> bool {
        matches!(self.funk, Err(Fehler::KeinBus))
    }

    /// Zeile unten: im Chat das Eingabefeld, ohne Funk „Erneut prüfen“ (wo es
    /// etwas zu prüfen gibt).
    fn mit_unten(&self) -> bool {
        !self.ohne_bus() && (self.reiter == Reiter::Chat || (self.reiter == Reiter::Info && self.funk.is_err()))
    }

    /// Höhe des Inhalts und der Sicht darauf.
    fn masse(&self) -> (i32, i32) {
        let inhalt = match self.reiter {
            Reiter::Chat => self.blasen.iter().map(|b| b.h + BLASE_LUFT).sum(),
            Reiter::Knoten => self.mesh.knoten.len() as i32 * KNOTEN_H,
            Reiter::Info => info_zeilen(self).iter().map(Zeile::hoehe).sum(),
        };
        // eine Meldung steht unter dem Inhalt, nicht darüber
        let hoch = match (&self.meldung, self.reiter) {
            (Some(_), Reiter::Chat) => sicht_kurz() - 38,
            (Some(_), _) => sicht_kurz(),
            _ if self.mit_unten() => sicht_kurz(),
            _ => sicht_ganz(),
        };
        (inhalt, hoch)
    }
}

/// Kurzname weiss auf der Farbe des Knotens (aus seiner Nummer).
fn marke_malen(z: &mut Zeichner<'_>, x: i32, cy: i32, nummer: u32, kurz: &str) {
    ui::z_schleier(z, (x, cy - MARKE.1 / 2, MARKE.0, MARKE.1), MARKE.1 / 2, (0x404040 | (nummer & 0x7F7F7F), 256));
    let platz = MARKE.0 - 8;
    let stil = if glatt::breite(Schrift::KleinFett, kurz) <= platz { Schrift::KleinFett } else { Schrift::Klein };
    ui::z_mitte(z, x + 4, cy, platz, stil, kurz, 0xFFFFFF);
}

/// Zeichen, Überschrift und Nebentext mittig in der Sicht.
fn leer_zeichnen(y: i32, h: i32, was: Zeichen, titel: &str, neben: &str) {
    if !kern::thema::oldschool() {
        crate::netzwerk::leerzustand((X, y, B, h), was, titel, neben, false);
        return;
    }
    let f = ui::farben();
    let cy = y + h / 2 - if neben.is_empty() { 0 } else { 10 };
    sys::malen(|z| {
        ui::z_zeichen(z, X + B / 2, cy - 18, 30, was, f.text3);
        ui::z_mitte(z, X, cy + 14, B, Schrift::TextFett, titel, f.text);
        ui::z_mitte(z, X, cy + 36, B, Schrift::Klein, neben, f.text2);
    });
}

/// Statt Chat und Knoten: Hier gibt es kein LoRa.
fn ohne_bus_zeichnen() {
    if kern::thema::oldschool() {
        leer_zeichnen(SICHT_Y, sicht_ganz(), Zeichen::Funk, funk_text(&Err(Fehler::KeinBus)), "");
    } else {
        leer_zeichnen(SICHT_Y, sicht_ganz(), Zeichen::Funk, t("No LoRa on this device", "Kein LoRa auf diesem Gerät"), t("Meshtastic needs the Waveshare board with a LoRa module.", "Meshtastic braucht das Waveshare-Board mit einem LoRa-Modul."));
    }
}

fn chat_zeichnen(z: &Zustand, teil: &ui::Teil) {
    let f = ui::farben();
    if z.blasen.is_empty() {
        match &z.funk {
            Ok(_) => leer_zeichnen(SICHT_Y, sicht_kurz(), Zeichen::Funk, t("No messages yet", "Noch keine Nachrichten"), t("Messages on the public channel appear here.", "Nachrichten im öffentlichen Kanal erscheinen hier.")),
            Err(Fehler::KeinBus) => ohne_bus_zeichnen(),
            Err(_) => {
                // was fehlt, darunter der Anschluss: Signal und Pin, zwei
                // Reihen zu fünf (eine Meldung hat darunter noch Platz)
                sys::malen(|m| {
                    ui::z_mitte(m, X, SICHT_Y + 20, B, Schrift::TextFett, funk_text(&z.funk), f.text);
                    ui::z_mitte(m, X, SICHT_Y + 42, B, Schrift::Klein, t("Module: Waveshare Pico-LoRa-SX1262 (868 MHz). Pin header:", "Modul: Waveshare Pico-LoRa-SX1262 (868 MHz). Stiftleiste:"), f.text2);
                    let (y, h) = (SICHT_Y + 58, 58);
                    ui::z_karte(m, f, (X, y, B, h));
                    for (i, p) in VERDRAHTUNG.split(", ").enumerate() {
                        let (signal, pin) = p.split_once(' ').unwrap_or((p, ""));
                        let (x, cy) = (X + 18 + i as i32 % 5 * 116, y + 17 + i as i32 / 5 * 24);
                        ui::z_text(m, x, cy, 52, Schrift::Klein, signal, f.text2);
                        ui::z_text(m, x + 56, cy, 40, Schrift::KleinFett, pin, f.text);
                    }
                });
            }
        }
        return;
    }
    let mut c = 0;
    for (n, b) in z.mesh.nachrichten.iter().zip(&z.blasen) {
        let oben = c;
        c += b.h + BLASE_LUFT;
        if !teil.trifft(oben, b.h) {
            continue;
        }
        let y = teil.y(oben);
        // (beim Malen nichts belegen)
        let kurz = if n.eigene { String::new() } else { crate::rss::darstellbar(&z.mesh.name_von(n.von)) };
        sys::malen(|m| {
            let (x, grund, text, neben) = if n.eigene {
                let a = kern::thema::akzent();
                (X + B - b.b, (a, 256), 0xFFFFFF, kern::thema::misch(a, 0xFFFFFF, 205))
            } else {
                (X + MARKE.0 + 8, f.fuellung, f.text, f.text2)
            };
            ui::z_schleier(m, (x, y, b.b, b.h), 16, grund);
            let zeile = |i: usize| y + BLASE_RAND.1 + BLASE_ZEILE / 2 + i as i32 * BLASE_ZEILE;
            if !n.eigene {
                marke_malen(m, X, zeile(0), n.von, &kurz);
            }
            for (i, s) in b.zeilen.iter().enumerate() {
                ui::z_text(m, x + BLASE_RAND.0, zeile(i), BLASE_TEXT, Schrift::Text, s, text);
            }
            // unten rechts, neben oder unter der letzten Zeile
            let cy = y + b.h - BLASE_RAND.1 - BLASE_ZEILE / 2 + if b.h == b.zeilen.len() as i32 * BLASE_ZEILE + 2 * BLASE_RAND.1 { 1 } else { 2 };
            ui::z_rechts(m, x + b.b - BLASE_RAND.0, cy, BLASE_TEXT, Schrift::Klein, &b.neben, neben);
        });
    }
}

fn knoten_zeichnen(z: &Zustand, teil: &ui::Teil) {
    if z.mesh.knoten.is_empty() {
        if z.ohne_bus() {
            ohne_bus_zeichnen();
        } else if kern::thema::oldschool() {
            leer_zeichnen(SICHT_Y, sicht_ganz(), Zeichen::Funk, t("No other nodes heard yet.", "Noch keine anderen Knoten gehört."), "");
        } else {
            leer_zeichnen(SICHT_Y, sicht_ganz(), Zeichen::Funk, t("No nodes yet", "Noch keine Knoten"), t("Other devices appear here as soon as they are heard.", "Andere Geräte erscheinen hier, sobald sie zu hören sind."));
        }
        return;
    }
    let f = ui::farben();
    let jetzt = jetzt_ms();
    let mut knoten: Vec<&mesh::Knoten> = z.mesh.knoten.iter().collect();
    knoten.ordnen_je(|k| std::cmp::Reverse(k.zuletzt_ms));
    for (i, y) in teil.zeilen(knoten.len(), KNOTEN_H) {
        let kn = knoten[i];
        let hops = match kn.hops {
            Some(0) => t("direct", "direkt").to_string(),
            Some(1) => t("1 hop", "1 Sprung").to_string(),
            Some(n) => format!("{n} {}", t("hops", "Sprünge")),
            None => "?".into(),
        };
        let info = format!("{} · {hops} · SNR {} dB", mesh::knoten_id(kn.nummer), crate::minus(&kern::sprache::zahl(f64::from(kn.snr), 1)));
        let (kurz, lang, vor) = (crate::rss::darstellbar(&kn.kurz), crate::rss::darstellbar(&kn.lang), vor_text(kn.zuletzt_ms, jetzt));
        let cy = y + KNOTEN_H / 2;
        sys::malen(|m| {
            marke_malen(m, X + 4, cy, kn.nummer, &kurz);
            ui::z_text(m, X + 68, cy - 10, B - 68 - 110, Schrift::TextFett, &lang, f.text);
            ui::z_text(m, X + 68, cy + 11, B - 68 - 110, Schrift::Klein, &info, f.text2);
            ui::z_rechts(m, X + B - 12, cy, 96, Schrift::Klein, &vor, f.text2);
            if i + 1 < knoten.len() {
                ui::z_linie(m, f, X + 68, y + KNOTEN_H - 1, B - 80);
            }
        });
    }
}

fn info_zeichnen(z: &Zustand, teil: &ui::Teil) {
    let f = ui::farben();
    let zeilen = info_zeilen(z);
    let mut c = 0;
    for (i, zeile) in zeilen.iter().enumerate() {
        let h = zeile.hoehe();
        let y = teil.y(c);
        if teil.trifft(c, h) {
            match zeile {
                Zeile::Kopf(s) => ui::text(X + 6, y + h - 12, B - 20, Schrift::KleinFett, s, f.text2),
                Zeile::Wert(id, name, wert) => {
                    let linie = matches!(zeilen.get(i + 1), Some(Zeile::Wert(..)));
                    ui::wert_zeile_in(*id, (X + 6, y, B - 18, h), name, wert, linie, teil.sicht);
                }
                Zeile::Hinweis(s) => ui::text(X + 6, y + h / 2 + 2, B - 20, Schrift::Klein, s, f.text2),
            }
        }
        c += h;
    }
}

/// Der Inhalt des Reiters als Rollfläche.
fn mit_inhalt<R>(z: &mut Zustand, f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let (inhalt, hoch) = z.masse();
    let r = ui::Rollbild::neu((X - 4, SICHT_Y, B + 12, hoch), inhalt).nr(0, z.reiter as u32).leiste((X + B + 4, SICHT_Y + 4, 3, hoch - 8), 0);
    let summen = |h: &mut dyn Iterator<Item = i32>| h.scan(0, |c, h| Some(std::mem::replace(c, *c + h))).collect::<Vec<_>>();
    let r = match z.reiter {
        Reiter::Chat => r.grenzen(summen(&mut z.blasen.iter().map(|b| b.h + BLASE_LUFT))),
        Reiter::Knoten => r.zeilen(0, KNOTEN_H),
        Reiter::Info => r.grenzen(summen(&mut info_zeilen(z).iter().map(Zeile::hoehe))),
    };
    // Chat: 0 = neueste ganz unten; kurzer Verlauf beginnt oben
    let ende = kern::rollflaeche::hoechstens(inhalt, hoch);
    let anders_herum = |oben: i32| if z.reiter == Reiter::Chat { ende - oben } else { oben };
    let mut lauf = Bildlauf { oben: anders_herum(z.oben.clamp(0, ende)) };
    let e = f(&r, &mut lauf, &mut |teil| match z.reiter {
        Reiter::Chat => chat_zeichnen(z, teil),
        Reiter::Knoten => knoten_zeichnen(z, teil),
        Reiter::Info => info_zeichnen(z, teil),
    });
    z.oben = anders_herum(lauf.oben);
    e
}

fn reiternamen(z: &Zustand) -> [String; 3] {
    let zahl = |s: &str, n: usize| if n > 0 { format!("{s} ({n})") } else { s.to_string() };
    [zahl("Chat", z.mesh.nachrichten.len()), zahl(t("Nodes", "Knoten"), z.mesh.knoten.len()), "Info".to_string()]
}

fn zeichnen(z: &mut Zustand) {
    let f = ui::farben();
    blasen_ordnen(z);
    sys::neuzeichnen(1);
    sys::fenster_fuellend((FX, FY, FW, FH + crate::hoeher(24)), 0xF0F0F0, "Meshtastic (Beta)");
    ui::seite();
    let namen = reiternamen(z);
    ui::reiter(K_REITER, REITER, &namen.each_ref().map(|s| s.as_str()), z.reiter as usize);
    // Funkzustand oben rechts
    let an = z.funk.is_ok();
    let (wort, farbe) = if an { ("LoRa", f.gruen) } else { (t("No LoRa", "Kein LoRa"), f.orange) };
    sys::malen(|m| {
        let (xr, cy) = (X + B - 12, ui::reiter_lage(REITER).3 / 2);
        ui::z_rechts(m, xr, cy, 140, Schrift::KleinFett, wort, f.text2);
        ui::z_zeichen(m, xr - glatt::breite(Schrift::KleinFett, wort) - 18, cy, 20, Zeichen::Funk, farbe);
    });
    mit_inhalt(z, |r, lauf, malen| r.zeichnen(lauf, malen));
    let unten = z.mit_unten();
    if unten && z.reiter == Reiter::Chat {
        // Eingabefeld; ohne Funk auch antippbar (sagt, was fehlt)
        let l = (X, unten_y(), if an { B } else { B - PRUEFEN_W - 8 }, UNTEN_H);
        sys::malen(|m| {
            ui::z_schleier(m, l, UNTEN_H / 2, f.fuellung);
            let farbe = if an { f.text2 } else { f.text3 };
            ui::z_zeichen(m, l.0 + 24, l.1 + l.3 / 2, 20, Zeichen::Stift, farbe);
            ui::z_text(m, l.0 + 44, l.1 + l.3 / 2, l.2 - 60, Schrift::Text, t("Write message...", "Nachricht schreiben..."), farbe);
        });
        ui::ziel(K_SCHREIBEN, l);
    }
    if unten && !an {
        ui::knopf(K_NEU_VERSUCHEN, (X + B - PRUEFEN_W, unten_y(), PRUEFEN_W, UNTEN_H), Art::Haupt, t("Try again", "Erneut prüfen"));
    }
    if let Some((s, gut)) = &z.meldung {
        // Info ohne Funk: neben dem Knopf, sonst über der unteren Zeile
        let l = match (z.reiter, an) {
            (Reiter::Info, false) => (X, unten_y() + 4, B - PRUEFEN_W - 8, 34),
            (Reiter::Chat, _) => (X, unten_y() - 38, B, 34),
            _ => (X, unten_y() + 6, B, 34),
        };
        ui::meldung(l, s, *gut);
    }
    stand_merken(z);
    MELDUNG.setzen(z.meldung.as_ref().map_or("", |m| m.0.as_str()));
    sys::neuzeichnen(2);
}

fn stand_merken(z: &Zustand) {
    ZUSTAND.setzen(&format!(
        "{:?} {} N{} K{} S{} W{} o{} R{}",
        z.reiter,
        match &z.funk {
            Ok(_) => "an".to_string(),
            Err(e) => format!("{e:?}"),
        },
        z.mesh.nachrichten.len(),
        z.mesh.knoten.len(),
        z.mesh.zaehler.gesendet,
        z.mesh.zaehler.weitergeleitet,
        z.oben,
        z.mesh.nachrichten.iter().filter(|n| n.weitergeleitet).count(),
    ));
}

fn schreiben(z: &mut Zustand) {
    if z.funk.is_err() {
        z.meldung = Some((funk_text(&z.funk).into(), false));
        return;
    }
    let mut titel = t("Message to everyone (public channel)", "Nachricht an alle (öffentlicher Kanal)").to_string();
    let mut text = core::mem::take(&mut z.entwurf);
    z.meldung = loop {
        let Some(s) = crate::dateimanager::nochmal_dialog(&titel, &text) else { break None };
        match z.mesh.text_senden(jetzt_ms(), unix(), &s) {
            Ok(()) => {
                z.oben = 0;
                break None;
            }
            Err("zu lang") => {
                // (Umlaute und Emojis zählen mehrfach)
                let kurz = mesh::kuerzen(&s, mesh::MAX_TEXT).chars().count();
                titel = format!("{} {} {}", t("Too long: remove", "Zu lang: noch"), s.chars().count() - kurz, t("more characters", "Zeichen kürzen"));
                text = s;
            }
            Err("Sendezeit") => {
                z.entwurf = s;
                break Some((t("Airtime limit (10 %) reached, your text is kept", "Sendezeit-Grenze (10 %) erreicht, dein Text bleibt").into(), false));
            }
            Err(_) => break None,
        }
    };
}

fn name_aendern(z: &mut Zustand) {
    let Some(lang) = crate::dateimanager::name_dialog(t("Long name of this node", "Langer Name dieses Knotens"), &z.mesh.lang) else { return };
    let vorgabe: String = lang.chars().filter(|c| c.is_alphanumeric()).take(4).collect();
    let Some(kurz) = crate::dateimanager::name_dialog(t("Short name (max. 4 characters)", "Kurzname (höchstens 4 Zeichen)"), &vorgabe) else { return };
    // Grenzen von Meshtastic in Bytes (Umlaute zählen doppelt)
    let lang = mesh::kuerzen(lang.replace(';', ",").trim(), mesh::MAX_LANG);
    let kurz = mesh::kuerzen(kurz.replace(';', ",").trim(), mesh::MAX_KURZ);
    if lang.is_empty() || kurz.is_empty() {
        return;
    }
    z.mesh.lang = lang;
    z.mesh.kurz = kurz;
    crate::konfig::mesh_setzen(&format!("{:08x};{};{}", z.mesh.ich, z.mesh.lang, z.mesh.kurz));
    // gleich bekannt machen
    if z.funk.is_ok() {
        z.mesh.knoteninfo_senden(jetzt_ms(), mesh::RUNDRUF, 0);
    }
    z.meldung = Some((t("Name saved", "Name gespeichert").into(), true));
}

/// Funk abfragen und Fälliges senden; true = neu zeichnen.
fn funk_schritt(z: &mut Zustand) -> bool {
    let Ok(f) = &mut z.funk else { return false };
    let mut neu = false;
    match f.abfragen() {
        Ok(Some(Ereignis::Empfangen { daten, rssi, snr })) => {
            let r = z.mesh.empfangen(jetzt_ms(), unix(), &daten, rssi, snr);
            sys::debug_text(&format!("Meshtastic: {} B, RSSI {rssi}, SNR {snr:.1} – {r:?}", daten.len()));
            neu = r != Neu::Nichts || z.reiter == Reiter::Info;
            if r == Neu::Nachricht && z.reiter == Reiter::Chat {
                z.oben = 0;
            }
        }
        Ok(Some(Ereignis::Gesendet)) => {
            if let Some(n) = z.sendet.take() {
                z.mesh.gesendet(jetzt_ms(), n);
            }
            neu = true;
        }
        Ok(Some(Ereignis::Kaputt) | None) => {}
        Err(e) => {
            sys::debug_text(&format!("Meshtastic: Funkfehler {e:?}"));
            z.funk = Err(e);
            // eine laufende Sendung kommt nie mehr an (Review Z47)
            z.sendet = None;
            return true;
        }
    }
    if z.sendet.is_none() {
        if let Ok(f) = &mut z.funk {
            if let Some(p) = z.mesh.faellig(jetzt_ms(), f.belegt()) {
                let n = p.len();
                match f.senden(&p) {
                    Ok(()) => z.sendet = Some(n),
                    Err(e) => {
                        z.funk = Err(e);
                        z.sendet = None;
                    }
                }
                neu = true;
            }
        }
    }
    neu
}

fn funk_starten() -> Result<Sx1262, Fehler> {
    if !sx1262::hat_bus() {
        return Err(Fehler::KeinBus);
    }
    let r = Sx1262::starten(mesh::LONGFAST_EU868);
    sys::debug_text(&format!("Meshtastic: Funk {:?}", r.as_ref().map(|_| "an")));
    r
}

/// Programm „meshtastic“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let (ich, lang, kurz) = eigene_daten();
    let mut z = Zustand { mesh: Mesh::neu(ich, &lang, &kurz, zufall()), funk: funk_starten(), reiter: Reiter::Chat, oben: 0, meldung: None, sendet: None, entwurf: String::new(), blasen: Vec::new(), blasen_von: (0, 0, 0, false, false) };
    sys::maske(0x27);
    zeichnen(&mut z);
    loop {
        let ereignis = if z.funk.is_ok() { sys::warte_ereignis_max(5) } else { sys::warte_ereignis() };
        match ereignis {
            1 => zeichnen(&mut z),
            3 => {
                let id = sys::knopf_id() >> 8;
                z.meldung = None;
                match id {
                    1 => {
                        if let Ok(f) = std::mem::replace(&mut z.funk, Err(Fehler::KeinModul)) {
                            f.aus();
                        }
                        return;
                    }
                    K_SCHREIBEN => schreiben(&mut z),
                    K_NAME => name_aendern(&mut z),
                    K_NEU_VERSUCHEN => {
                        z.funk = funk_starten();
                        z.sendet = None;
                        if z.funk.is_err() {
                            z.meldung = Some((t("Still no module", "Immer noch kein Modul").into(), false));
                        }
                    }
                    id if (K_REITER..K_REITER + 3).contains(&id) => {
                        ui::reiter_gleiten(K_REITER, REITER, &reiternamen(&z).each_ref().map(|s| s.as_str()), z.reiter as usize, (id - K_REITER) as usize);
                        z.reiter = [Reiter::Chat, Reiter::Knoten, Reiter::Info][(id - K_REITER) as usize];
                        z.oben = 0;
                    }
                    _ => {}
                }
                zeichnen(&mut z);
            }
            6 => {
                if mit_inhalt(&mut z, |r, lauf, malen| r.rollen(lauf, malen)) {
                    stand_merken(&z);
                }
            }
            _ => {}
        }
        if funk_schritt(&mut z) {
            zeichnen(&mut z);
        }
    }
}
