//! ESP32-OS-Desktop als `konsole::Spiel`: Touch → Kern-Eingabe, Kern-
//! Compositor (Dirty-Rects, Doppelpuffer) → Anzeige-Pipeline (Streifen auf
//! zwei Kernen, PPA vergrössert ×2). Ohne Änderung wird kein Bild gezeichnet.

pub mod aac;
pub mod aacdatei;
pub mod apps;
pub mod appstore;
pub mod bildbetrachter;
pub mod bildschirmfoto;
pub mod dateimanager;
pub mod einstellungen;
pub mod ersteinrichtung;
pub mod fern;
#[cfg(feature = "hati")]
pub mod fern_admin;
pub mod ftp;
/// Z79: Always-on mit Fotos von der SD-Karte
pub mod filter;
pub mod fotorahmen;
pub mod fuehler;
mod fundus;
pub mod galerie;
pub mod gesten;
pub mod glassymbole;
#[cfg(feature = "hati")]
pub mod hati_ha;
mod hls;
pub mod insel;
pub mod kalender;
pub mod klangbild;
pub mod kleinbild;
pub mod konfig;
pub mod logo;
pub mod malen;
pub mod midi;
pub mod minenfeld;
pub mod musik;
pub mod musikinfo;
pub mod notify;
pub mod notizen;
pub mod notizkachel;
pub mod ogg;
/// Passwörter erzeugen
pub mod passwort;
pub mod ordner;
pub mod paare;
pub mod pdf;
pub mod pdfbetrachter;
pub mod qr;
pub mod radio;
pub mod rechner;
pub mod schlange;
/// Z78: Einstellungen und Spielstände auf die SD-Karte sichern
pub mod sicherung;
/// Z81: Symbole und Bausteine der Oberfläche, Taskleiste, Startmenü und
/// Schnelleinstellungen
pub mod symbole;
pub mod textsatz;
pub use kolibri::ui;
pub mod aes;
/// Stil „KolibriOS“: die Oberfläche wie vor Z81
pub mod akzent;
pub mod alt;
pub mod anordnung;
pub mod dateiserver;
pub mod leiste;
pub mod mesh;
pub mod meshtastic;
pub mod netzwerk;
pub mod rss;
pub mod schach;
pub mod schnell;
pub mod shell;
pub mod solitaer;
pub mod sperre;
pub mod spulen;
pub mod startmenue;
/// Angefangene Partien der kleinen Spiele
pub mod spielstand;
pub mod suche;
pub mod sudoku;
pub mod sx1262;
pub mod taskmanager;
pub mod tastatur;
pub mod tempo;
pub mod termine;
pub mod toene;
pub mod uebersicht;
pub mod uhr;
pub mod uhrstile;
pub mod umrechner;
pub mod vier;
pub mod wetter;
pub mod wetterbild;
pub mod widgets;
pub mod wlananalyse;
pub mod wlankarte;
pub mod wol;
pub mod zahlenschieber;
pub mod zonen;

/// Test- und Erwartungsbild schreiben (Tests): unter Windows hält zuweilen
/// ein anderer Prozess (Dateibeobachter) die eben geschriebene Datei kurz
/// offen – dann bis 2 s erneut versuchen.
/// Gefülltes Dreieck als Pfeil (13 px breit, 7 px hoch) mit der Mitte bei
/// (cx, cy), nach oben bzw. unten – statt der kleinen Textzeichen „^“/„v“
/// auf den Blätterknöpfen.
pub fn pfeil(cx: i32, cy: i32, hoch: bool, farbe: u32) {
    dreieck((cx - 6, cy - 3, 13, 7), farbe, &|x, y| (x - 6).abs() <= if hoch { y } else { 6 - y });
}

/// Pfeil nach rechts (7 px breit, 13 px hoch), Mitte bei (cx, cy): Ordner im
/// Startmenü.
pub fn pfeil_rechts(cx: i32, cy: i32, farbe: u32) {
    dreieck((cx - 3, cy - 6, 7, 13), farbe, &|x, y| (y - 6).abs() <= 6 - x);
}

fn dreieck((x, y, b, h): ui::Lage, farbe: u32, an: &dyn Fn(i32, i32) -> bool) {
    kern::sys::malen(|z| z.form(x, y, (b, h), kern::thema::alt(farbe), an));
}

#[doc(hidden)]
pub fn bild_schreiben(pfad: &std::path::Path, daten: &[u8]) {
    for i in 0..40 {
        match std::fs::write(pfad, daten) {
            Ok(()) => return,
            Err(e) if i < 39 => {
                if i == 0 {
                    eprintln!("{}: {e} – neuer Versuch", pfad.display());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => panic!("{}: {e}", pfad.display()),
        }
    }
}

/// Zahl für die Anzeige: Minuszeichen statt Bindestrich (so breit wie „+“).
/// Die Pixelschrift des Stils „KolibriOS“ hat nur diesen.
pub(crate) fn minus(zahl: &str) -> String {
    if kern::thema::oldschool() { zahl.into() } else { zahl.replace('-', "−") }
}

/// „Programm – Datei“ für den Fenstertitel; im Stil „KolibriOS“ mit
/// Bindestrich.
pub(crate) fn titel_mit(programm: &str, datei: &str) -> String {
    format!("{programm} {} {datei}", if kern::thema::oldschool() { '-' } else { '–' })
}

/// Kam die Rückfrage „wirklich?“ erst eben (`seit`, 1/100 s)? Dann ist ein
/// Tipp auf denselben Knopf noch keine Antwort, sondern ein Doppeltipp.
pub(crate) fn doppeltipp(seit: u32) -> bool {
    kern::sys::zeitzaehler().wrapping_sub(seit) < 35
}

/// Gilt seit `davor` eine andere Sprache? Eine Meldung, die noch dasteht, ist
/// dann in der falschen.
pub(crate) fn sprache_neu(davor: &mut kern::sprache::Sprache) -> bool {
    let jetzt = kern::sprache::aktuell();
    core::mem::replace(davor, jetzt) != jetzt
}

/// „Name“ in Anführungszeichen für Fragen und Meldungen (die Pixelschrift des
/// Stils „KolibriOS“ kennt nur gerade).
pub(crate) fn in_anfuehrung(name: &str) -> String {
    let t = kern::sprache::t;
    if kern::thema::oldschool() { format!("\"{name}\"") } else { format!("{}{name}{}", t("“", "„"), t("”", "“")) }
}

/// Fenstertitel eines Betrachters: der Name der Datei, wie in Notizen; im Stil
/// „KolibriOS“ steht das Programm davor.
pub(crate) fn dateititel(programm: &str, datei: &str) -> String {
    if datei.is_empty() {
        programm.to_string()
    } else if kern::thema::oldschool() {
        titel_mit(programm, datei)
    } else {
        datei.to_string()
    }
}

/// Fenster der breiten Programme: x und Breite. Mit 10 und 620 stehen Titel und
/// Ränder in allen Programmen gleich; im Stil „KolibriOS“ bleibt es bei 20 und
/// 600.
pub fn breites_fenster() -> (i32, i32) {
    if kern::thema::oldschool() { (20, 600) } else { (10, 620) }
}

/// Der Inhalt solcher Programme ist für 600 angelegt: `l` bis zum rechten Rand
/// verbreitert …
pub fn breit((x, y, b, h): ui::Lage) -> ui::Lage {
    (x, y, b + breites_fenster().1 - 600, h)
}

/// … bzw. dorthin gerückt.
pub fn rechts((x, y, b, h): ui::Lage) -> ui::Lage {
    (x + breites_fenster().1 - 600, y, b, h)
}

/// Programme mit Reitern: Kopfzeile und Inhalt liegen in allen gleich, 8 vom
/// Rand und gleich unter dem Titel. Angelegt sind Netzwerk-Tools und
/// WLAN-Analyse für den Stil „KolibriOS“: 10 vom Rand, 6 tiefer. `l` bis zum
/// rechten Rand …
pub(crate) fn kopf_breit(l: ui::Lage) -> ui::Lage {
    if kern::thema::oldschool() { l } else { (l.0 - 2, l.1 - KOPF_TIEFER, l.2 + 24, l.3) }
}

/// … bzw. dorthin gerückt.
pub(crate) fn kopf_rechts(l: ui::Lage) -> ui::Lage {
    if kern::thema::oldschool() { l } else { (l.0 + 22, l.1 - KOPF_TIEFER, l.2, l.3) }
}
const KOPF_TIEFER: i32 = 6;

/// So viel höher ist der Inhalt darunter; `n` wie bei [`hoeher`].
pub(crate) fn kopf_hoeher(n: i32) -> i32 {
    if kern::thema::oldschool() { 0 } else { KOPF_TIEFER + hoeher(n) }
}

/// Die Programme sind für 360 Punkte Höhe angelegt, das Guition hat 384. Von
/// diesen 24 nimmt ein Programm höchstens `n` dazu: Listen alle, Felder und
/// Knöpfe so viele, dass unten derselbe Rand bleibt wie an den Seiten. Bei 360
/// und im Stil „KolibriOS“ 0.
pub fn hoeher(n: i32) -> i32 {
    if kern::thema::oldschool() { 0 } else { (kern::fenster::hoehe() - 360).clamp(0, n) }
}

/// „1 Netz“, „3 Netze“: `eins` und `viele` je (englisch, deutsch).
pub fn anzahl(n: usize, eins: (&'static str, &'static str), viele: (&'static str, &'static str)) -> String {
    let (en, de) = if n == 1 { eins } else { viele };
    format!("{n} {}", kern::sprache::t(en, de))
}

/// Z134: Bewegung in Spielen zeigen? Nur mit Animationen, nicht im Stil

/// „KolibriOS“ und nicht, wenn das Fenster verdeckt ist.
pub(crate) fn bewegt() -> bool {
    kern::fenster::BEWEGUNG.load(core::sync::atomic::Ordering::Relaxed)
        && !kern::thema::oldschool()
        && kern::sys::sichtbar()
}

/// Zuletzt angezeigter Text eines Programms (Tests, Board-Log) – fester
/// Puffer statt `String`: Ein `static` mit Heap-Daten zeigte nach dem Ende
/// des Programms in dessen freigegebenen Heap (Neustart → Heap kaputt).
/// Gesperrt wird nur im Kern-Abschnitt: am Board legt `std::Mutex` sein
/// pthread-Objekt beim ersten Sperren im Heap des Aufrufers an (A-Review).
pub(crate) struct Textmerker(std::sync::Mutex<([u8; 64], usize)>);

impl Textmerker {
    pub(crate) const fn neu() -> Textmerker {
        Textmerker(std::sync::Mutex::new(([0; 64], 0)))
    }

    pub(crate) fn setzen(&self, s: &str) {
        let mut n = s.len().min(64);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        let mut b = [0u8; 64];
        b[..n].copy_from_slice(&s.as_bytes()[..n]);
        kern::kern_abschnitt(|| *self.0.lock().unwrap_or_else(|e| e.into_inner()) = (b, n));
    }

    pub(crate) fn holen(&self) -> String {
        let (b, n) = kern::kern_abschnitt(|| *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        String::from_utf8_lossy(&b[..n]).into_owned()
    }
}
pub mod wlan;

/// Meldung, die stehen bleibt: übersetzt wird erst beim Zeichnen, damit sie
/// einem Wechsel der Sprache folgt. `rest` (Name, Fehler) steht dahinter.
pub(crate) struct Satz {
    en: &'static str,
    de: &'static str,
    rest: String,
}

impl Satz {
    pub(crate) fn neu(en: &'static str, de: &'static str) -> Satz {
        Satz { en, de, rest: String::new() }
    }

    pub(crate) fn mit(en: &'static str, de: &'static str, rest: String) -> Satz {
        Satz { en, de, rest }
    }

    pub(crate) fn text(&self) -> String {
        let satz = kern::sprache::t(self.en, self.de);
        if self.rest.is_empty() { satz.into() } else { format!("{satz} {}", self.rest) }
    }
}

use kern::ordnen::Ordnen;
use kern::sys::Schirm;
use konsole::{Spiel, Wechsel};
use pudding_core::app::{FrameData, Perf};
use pudding_core::audio::AudioCmd;
use pudding_core::input::Input;

/// Logische Auflösung (quer). Das Panel (1280×720 quer) zeigt sie ×2.
pub const BREITE: usize = 640;
pub const HOEHE: usize = 360;

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Messwerte des Compositors seit dem letzten Abholen (Log der Firmware).
#[derive(Clone, Copy, Debug, Default)]
pub struct Messung {
    /// Neu zusammengesetzte Bilder.
    pub bilder: u32,
    /// Übersprungene Bilder (nichts geändert).
    pub leer: u32,
    /// Neu gesetzte Fläche in Pixeln (Summe).
    pub flaeche: u32,
    /// Zeit im Compositor (µs, Summe).
    pub zeit_us: u32,
}

static M_BILDER: AtomicU32 = AtomicU32::new(0);
static M_LEER: AtomicU32 = AtomicU32::new(0);
static M_FLAECHE: AtomicU32 = AtomicU32::new(0);
static M_ZEIT: AtomicU32 = AtomicU32::new(0);

/// H5: Die Firmware gibt selbst in Kacheln aus ([`kern::kacheln`]): 0 =
/// nein, 1 = kein neues Bild, 2 = neues Bild.
static KACHELN: AtomicU32 = AtomicU32::new(0);

/// H5: Vor [`Spiel::bild`] melden, ob es ein neues Bild gibt, wie viel davon
/// neu ist (logische Punkte) und wie lange es gedauert hat.
pub fn kachel_bild(neu: bool, flaeche: u32, us: u32) {
    KACHELN.store(1 + u32::from(neu), Relaxed);
    if neu {
        M_FLAECHE.fetch_add(flaeche, Relaxed);
        M_ZEIT.fetch_add(us, Relaxed);
    }
}

/// Messwerte abholen und zurücksetzen.
pub fn messung_holen() -> Messung {
    Messung {
        bilder: M_BILDER.swap(0, Relaxed),
        leer: M_LEER.swap(0, Relaxed),
        flaeche: M_FLAECHE.swap(0, Relaxed),
        zeit_us: M_ZEIT.swap(0, Relaxed),
    }
}

/// Zug eines Fingers (`!zug`, siehe [`Desktop::autopilot`]).
struct Zug {
    von: (i32, i32),
    nach: (i32, i32),
    beginn: u64,
    dauer: u64,
}

impl Zug {
    /// Lage des Fingers bei `ms`; nach dem Weg ist er weg.
    fn finger(&self, ms: u64) -> Option<(i32, i32)> {
        let t = ms.saturating_sub(self.beginn);
        let bei = |a: i32, b: i32| a + ((i64::from(b - a) * t as i64) / self.dauer as i64) as i32;
        (t < self.dauer).then(|| (bei(self.von.0, self.nach.0), bei(self.von.1, self.nach.1)))
    }
}

/// Wiederholter Autopilot-Block (siehe [`Desktop::autopilot`]).
struct Wiederholung {
    /// Einträge relativ zum Blockanfang, aufsteigend
    block: Vec<(u64, [Option<(i32, i32)>; 2])>,
    periode: u64,
    /// Anfang der laufenden Runde (ms seit Start)
    beginn: u64,
    naechster: usize,
    /// Runden einschliesslich der laufenden
    rest: u32,
}

pub struct Desktop {
    /// Eingespielte Finger: (ms seit Start, Finger), absteigend sortiert.
    autopilot: Vec<(u64, [Option<(i32, i32)>; 2])>,
    /// Q4 (Dauertest): Zeitpunkte (ms, absteigend), an denen der Autopilot
    /// alle noch offenen Programme beendet (Ereignis `t:0:0:9`, Anfang jeder
    /// Runde) – ein daneben gegangener Tipp hinterlässt sonst offene
    /// Fenster, die sich über die Runden summieren.
    ap_aufraeumen: Vec<u64>,
    ap_finger: [Option<(i32, i32)>; 2],
    /// `!zug`: Finger, der sich in jedem Durchgang weiterbewegt.
    ap_zug: Option<Zug>,
    /// Seit dem ersten `!mess` mit Namen.
    ap_misst: bool,
    /// Wiederholter Block (`a:b:n:7`), z. B. 10 Minuten Schnelltippen aus
    /// einem kurzen Muster (Q2.1) – das ausgeschriebene Skript passte nicht
    /// mehr in den Flash-Platz der Firmware.
    ap_wdh: Option<Wiederholung>,
    /// Die Firmware rückt den Autopiloten selbst vor (`fremde_eingabe`).
    ap_extern: bool,
    /// Extremtest (06.12.): Befehle `ms:!befehl text` (ms absteigend), siehe
    /// [`Desktop::autopilot`].
    ap_befehle: Vec<(u64, String)>,
    /// `!runden anfang n`: die Befehle einer Runde, ab ihrem Anfang.
    ap_runde: Vec<(u64, String)>,
    /// Wiederaufsetzpunkte `ms:!weiter` (aufsteigend): nach Doom/Quake
    /// (Neustart in ein anderes Abbild) geht es am ersten Punkt nach der
    /// Abfahrt weiter ([`Desktop::autopilot_ab`]).
    ap_weiter: Vec<u64>,
    /// Netz für `!wlan an` (gemerkt bei `!wlan aus`).
    ap_netz: Option<String>,
    /// Berührung dient nur dem Aufwecken (Firmware, Bildschirmschoner).
    gesperrt: bool,
    gesten: gesten::Gesten,
    waechter_ms: u64,
    /// Nächstes Sichern der Uhrzeit (alle 10 min, Rückfall nach dem Ausschalten).
    uhr_ms: u64,
    /// Zuletzt gesehener NTP-Abgleich (danach Uhr sichern).
    ntp_gesehen: Option<i64>,
    /// Zuletzt an den Synth geschickte Lautstärke.
    toene: toene::Toene,
    start_us: u64,
    /// Vorlauf der Autopilot-Uhr nach einem Spiel (Wiederaufsetzpunkt): die
    /// Uhr des Boards beginnt nach dem Neustart bei 0, der Ablauf nicht.
    ap_vorlauf_us: u64,
    schirm: Schirm,
    aktuell: Option<usize>,
    unveraendert: bool,
    schirm_fehler: bool,
    /// Bildwächter (Q2.2): Das zuletzt gezeigte Bild bestand zu einem grossen
    /// Teil aus dem nackten Kern-Hintergrund (kein Fenster darüber).
    leeres_bild: bool,
    /// Seit dem Start lag schon ein Fenster auf dem Schirm (vorher wird
    /// kein Bild gezeigt – das Panel behält seine Startfarbe, Q2.2).
    fenster_gesehen: bool,
    uhr: fn() -> u64,
}

impl Desktop {
    /// `uhr`: Mikrosekunden (Board: esp_timer, PC: Instant).
    pub fn neu(uhr: fn() -> u64) -> Desktop {
        Self::mit_schirm(uhr, Schirm::default())
    }

    /// Übernimmt bei Bedarf die vor dem Programm-Pool angelegten Bildpuffer.
    pub fn mit_schirm(uhr: fn() -> u64, schirm: Schirm) -> Desktop {
        Desktop {
            autopilot: Vec::new(),
            ap_aufraeumen: Vec::new(),
            ap_finger: [None, None],
            ap_zug: None,
            ap_misst: false,
            ap_wdh: None,
            ap_extern: false,
            ap_befehle: Vec::new(),
            ap_runde: Vec::new(),
            ap_weiter: Vec::new(),
            ap_netz: None,
            gesperrt: false,
            gesten: gesten::Gesten::default(),
            waechter_ms: 0,
            uhr_ms: 600_000,
            ntp_gesehen: None,
            toene: Default::default(),
            start_us: uhr(),
            ap_vorlauf_us: 0,
            schirm,
            aktuell: None,
            unveraendert: false,
            schirm_fehler: false,
            leeres_bild: false,
            fenster_gesehen: false,
            uhr,
        }
    }

    /// Bildwächter (Q2.2): Anteil des Bildes, über dem kein Fenster liegt
    /// (dort zeigt der Kern nur seinen Hintergrund – ein leeres Bild, z. B.
    /// wenn der Desktop fehlt). Gemessen an einem Raster von 32 × 18 Punkten
    /// über die Fensterlagen, unabhängig von Farben. Ab einem Viertel meldet
    /// das Log Beginn (mit Zeit und offenen Fenstern) und Ende.
    fn bild_pruefen(&mut self) {
        let (frei, fenster) = kern::fenster::mit_welt(|w| {
            let mut frei = 0usize;
            for gy in 0..18 {
                for gx in 0..32 {
                    let (x, y) = (gx * w.w / 32 + w.w / 64, gy * w.h / 18 + w.h / 36);
                    frei += usize::from(w.fenster_bei(x, y).is_none());
                }
            }
            (
                frei,
                if frei * 4 >= 32 * 18 {
                    w.fenster_liste().into_iter().map(|f| f.titel).collect::<Vec<_>>()
                } else {
                    Vec::new()
                },
            )
        });
        let anteil = frei * 100 / (32 * 18);
        let ms = self.autopilot_ms();
        if anteil >= 25 && !self.leeres_bild {
            self.leeres_bild = true;
            kern::sys::debug_text(&format!(
                "Bildwächter: leeres Bild ({anteil} % ohne Fenster) bei {ms} ms, Fenster {fenster:?}"
            ));
        } else if anteil < 25 && self.leeres_bild {
            self.leeres_bild = false;
            kern::sys::debug_text(&format!("Bildwächter: leeres Bild vorbei bei {ms} ms"));
        }
    }

    /// Autopilot um höchstens einen Eintrag vorrücken: stand die Schleife
    /// (Foto, Flash-Schreiben), sieht die Gestenerkennung trotzdem jeden
    /// Zustand – sonst fielen Druck und Loslassen in ein Bild.
    fn ap_vorruecken(&mut self) {
        let ms = self.autopilot_ms();
        if let Some(z) = &self.ap_zug {
            self.ap_finger = [z.finger(ms), None];
            if self.ap_finger[0].is_none() {
                self.ap_zug = None;
            }
            return;
        }
        // Block durch: nächste Runde (oder fertig)
        if let Some(w) = &mut self.ap_wdh
            && w.naechster >= w.block.len()
            && ms >= w.beginn + w.periode
        {
            w.rest -= 1;
            w.beginn += w.periode;
            w.naechster = 0;
            if w.rest == 0 {
                self.ap_wdh = None;
            }
        }
        if let Some(w) = &mut self.ap_wdh
            && let Some(&(dt, f)) = w.block.get(w.naechster)
            && w.beginn + dt <= ms
        {
            self.ap_finger = f;
            w.naechster += 1;
            return;
        }
        if self.autopilot.last().is_some_and(|e| e.0 <= ms)
            && let Some((_, f)) = self.autopilot.pop()
        {
            self.ap_finger = f;
        }
    }

    /// Touch-Autopilot (Tests am Board), Zeiten ab Start in ms:
    /// "ms:x:y:1" Finger auf/zu (x, y), "ms:x:y:0" Finger weg,
    /// "ms:x1:y1:x2:y2" zwei Finger. Die Fingerlage gilt bis zum nächsten
    /// Eintrag und geht durch die Gestenerkennung wie echte Berührungen.
    /// "a:b:n:7": die Einträge von a bis vor b n-mal hintereinander (spätere
    /// Einträge rücken um (n-1)·(b-a) nach hinten); "ms:0:0:9" räumt auf.
    ///
    /// Extremtest (06.12.): `ms:!befehl text` – `!pruef n` (Prüfpunkt:
    /// offene Programme ins Log), `!foto n` (Bildschirmfoto Nummer n), `!mess name` (Bilder, Aussetzer und
    /// Reaktion ab hier messen), `!zug x0 y0 x1 y1 ms` (Finger aufsetzen, in
    /// jedem Durchgang der Schleife weiterziehen, in Bewegung loslassen),
    /// `!start programm parameter`, `!stil stil design`, `!bild motiv`, `!zeiten text`, `!messen`, `!wlan aus|an`, `!log text`, `!ls ordner`,
    /// `!weiter`
    /// (Wiederaufsetzpunkt nach einem Spiel), `!vorn programm`,
    /// `!speicher` (Zeile SPEICHER ins Protokoll),
    /// `!runden anfang n` (die Befehle
    /// von `anfang` ms bis hierher noch n-mal; für den Stresstest am Board).
    pub fn autopilot(&mut self, skript: &str) {
        konfig::AUTOPILOT_AKTIV.store(true, Relaxed);
        self.ap_befehle = skript
            .split(',')
            .filter_map(|t| {
                let (ms, rest) = t.trim().split_once(':')?;
                let befehl = rest.strip_prefix('!')?;
                Some((ms.parse().ok()?, befehl.to_string()))
            })
            .collect::<Vec<_>>();
        // abgearbeitet wird vom Ende (pop): absteigend nach Zeit, bei gleicher
        // Zeit in der Reihenfolge des Ablaufs (erst umdrehen, dann stabil
        // sortieren) – sonst lief z. B. „!start“ vor dem „!log szenario“
        self.ap_befehle.reverse();
        self.ap_befehle.ordnen_je(|b| core::cmp::Reverse(b.0));
        self.ap_runde.clear();
        if let Some((ende, ab)) = self.ap_befehle.iter().find_map(|(t, b)| Some((*t, b.strip_prefix("runden ")?.split(' ').next()?.parse::<u64>().ok()?))) {
            self.ap_runde = self.ap_befehle.iter().filter(|(t, _)| (ab..ende).contains(t)).map(|(t, b)| (t - ab, b.clone())).collect();
        }
        self.ap_weiter = self.ap_befehle.iter().filter(|b| b.1 == "weiter").map(|b| b.0).collect();
        self.ap_weiter.ordnen();
        konfig::AUTOPILOT_SPIELE.store(!self.ap_weiter.is_empty(), Relaxed);
        self.ap_aufraeumen = skript
            .split(',')
            .filter_map(|t| {
                let v: Vec<i64> = t.split(':').filter_map(|z| z.trim().parse().ok()).collect();
                (v.len() == 4 && v[3] == 9).then(|| v[0] as u64)
            })
            .collect();
        self.ap_aufraeumen.ordnen();
        self.ap_aufraeumen.reverse();
        self.autopilot = skript
            .split(',')
            .filter_map(|t| {
                let v: Vec<i64> = t.split(':').filter_map(|z| z.trim().parse().ok()).collect();
                // Aufräumen (9) und Wiederholung (7) sind keine Finger
                if v.len() == 4 && (v[3] == 9 || v[3] == 7) {
                    return None;
                }
                // negativ: Auf diesem Platz liegt keiner
                let finger = |i: usize| (v[i] >= 0).then(|| (v[i] as i32, v[i + 1] as i32));
                let f = match v.len() {
                    4 if v[3] != 0 => [finger(1), None],
                    4 => [None, None],
                    5 => [finger(1), finger(3)],
                    _ => return None,
                };
                Some((v[0] as u64, f))
            })
            .collect();
        self.autopilot.ordnen_je(|e| e.0);
        let wdh = skript.split(',').find_map(|t| {
            let v: Vec<u64> = t.split(':').filter_map(|z| z.trim().parse().ok()).collect();
            (v.len() == 4 && v[3] == 7 && v[1] > v[0] && v[2] > 0).then(|| (v[0], v[1], v[2] as u32))
        });
        if let Some((a, b, n)) = wdh {
            let periode = b - a;
            let block: Vec<_> =
                self.autopilot.iter().filter(|e| (a..b).contains(&e.0)).map(|&(t, f)| (t - a, f)).collect();
            let spaeter = u64::from(n - 1) * periode;
            self.autopilot.retain(|e| !(a..b).contains(&e.0));
            for e in self.autopilot.iter_mut().filter(|e| e.0 >= b) {
                e.0 += spaeter;
            }
            for t in self.ap_aufraeumen.iter_mut().filter(|t| **t >= b) {
                *t += spaeter;
            }
            self.ap_wdh = Some(Wiederholung { block, periode, beginn: a, naechster: 0, rest: n });
        }
        self.autopilot.reverse();
    }
}

impl Desktop {
    /// Nach einem Spiel (Neustart) weitermachen: am Wiederaufsetzpunkt zu
    /// `abfahrt_ms` (Autopilot-Zeit beim Wechsel ins Spiel). Alles davor
    /// entfällt; die Uhr springt auf den Punkt.
    ///
    /// `!weiter` steht kurz nach dem Tipp, der das Spiel startet; der
    /// Wechsel kommt je nach Lauf etwas vor oder nach dem Punkt (Extremtest
    /// 6.12.: 0,4 s danach – „erster Punkt ab der Abfahrt“ übersprang so
    /// sieben Szenarien bis zum nächsten Spiel). Darum der nächstgelegene
    /// Punkt bis 10 s Abstand, sonst der erste danach.
    pub fn autopilot_ab(&mut self, abfahrt_ms: u64) {
        let nah = self
            .ap_weiter
            .iter()
            .copied()
            .min_by_key(|&t| t.abs_diff(abfahrt_ms))
            .filter(|&t| t.abs_diff(abfahrt_ms) <= 10_000);
        let Some(punkt) = nah.or_else(|| self.ap_weiter.iter().copied().find(|&t| t >= abfahrt_ms)) else {
            kern::sys::debug_text(&format!("Autopilot: kein Wiederaufsetzpunkt nach {abfahrt_ms} ms – Ende"));
            self.autopilot.clear();
            self.ap_aufraeumen.clear();
            self.ap_befehle.clear();
            return;
        };
        self.start_us = (self.uhr)();
        self.ap_vorlauf_us = punkt * 1000;
        self.autopilot.retain(|e| e.0 >= punkt);
        self.ap_aufraeumen.retain(|&t| t >= punkt);
        self.ap_befehle.retain(|b| b.0 > punkt);
        self.ap_finger = [None, None];
        kern::sys::debug_text(&format!("Autopilot: weiter ab {punkt} ms (Abfahrt ins Spiel bei {abfahrt_ms} ms)"));
    }

    /// Autopilot-Zeit (ms) – die Firmware merkt sie sich beim Wechsel ins Spiel.
    pub fn autopilot_ms(&self) -> u64 {
        ((self.uhr)() - self.start_us + self.ap_vorlauf_us) / 1000
    }

    fn befehl(&mut self, ms: u64, b: &str) {
        let (name, arg) = b.split_once(' ').unwrap_or((b, ""));
        match name {
            "pruef" => {
                // offene Programme (ohne Dienste, mit Menü und Meldung) und ob
                // die Tastatur zu sehen ist – die Auswertung vergleicht mit
                // dem Ablauf am PC
                // Offen heisst: mit Fenster (was der Nutzer sieht). Ein
                // Programm, das nach dem Schliessen ohne Fenster noch Daten
                // sichert (Browser: Verlauf, Cookies), steht unter
                // „hintergrund“ – die Auswertung verlangt dort am Ende nichts
                let liste = kern::liste();
                let fenster = kern::sys::fenster_liste();
                let gezaehlt =
                    |p: &&kern::ProzessInfo| !p.name.starts_with('@') || p.name == "@menu" || p.name == "@meldung";
                let mit_fenster = |pid: u32| fenster.iter().any(|f| f.pid == pid);
                let mut programme: Vec<&str> =
                    liste.iter().filter(gezaehlt).filter(|p| mit_fenster(p.pid)).map(|p| p.name).collect();
                programme.ordnen();
                let mut hintergrund: Vec<&str> =
                    liste.iter().filter(gezaehlt).filter(|p| !mit_fenster(p.pid)).map(|p| p.name).collect();
                hintergrund.ordnen();
                let tastatur: Vec<u32> = liste.iter().filter(|p| p.name == "@tastatur").map(|p| p.pid).collect();
                let sichtbar = fenster.iter().any(|f| tastatur.contains(&f.pid) && !f.minimiert);
                kern::sys::debug_text(&format!(
                    "PRUEFPUNKT {arg} bei {ms} ms: programme {programme:?} tastatur {} hintergrund {hintergrund:?}",
                    u8::from(sichtbar)
                ));
            }
            "foto" => konfig::FOTO_WUNSCH.store(arg.parse::<u32>().map_or(0, |n| n + 1), Relaxed),
            "zug" => {
                let v: Vec<i32> = arg.split(' ').filter_map(|z| z.trim().parse().ok()).collect();
                if let [x0, y0, x1, y1, dauer] = v[..]
                    && dauer > 0
                {
                    self.ap_zug = Some(Zug { von: (x0, y0), nach: (x1, y1), beginn: self.autopilot_ms(), dauer: dauer as u64 });
                }
            }
            "mess" => {
                self.ap_misst |= !arg.is_empty();
                *konfig::MESS_WUNSCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(arg.to_string());
            }
            // Y10: Tipp in Panel-Koordinaten (wie vom Touch-Chip) – die
            // Firmware rechnet ihn mit der aktuellen Drehung ins Raster um
            "panel" => {
                if let Some((x, y)) = arg
                    .split_once(' ')
                    .and_then(|(x, y)| Some((x.trim().parse::<u32>().ok()?, y.trim().parse::<u32>().ok()?)))
                {
                    konfig::PANEL_TIPP.store(1 << 31 | (x & 0x7FFF) << 16 | (y & 0xFFFF), Relaxed);
                }
            }
            // K303: ins aktive Fenster tippen, am Ende Enter (`!tippen text`)
            "tippen" => arg.chars().chain(['\r']).for_each(tastatur::senden),
            // K302: Rollen ohne Vorrat, wie es vorher war (`!vorrat 0|1`)
            "vorrat" => kern::rollflaeche::BEREIT_AUS.store(arg.trim() == "0", Relaxed),
            // Ausgangszustand der Drehung festlegen (`!drehen 0|1`), damit ein
            // Ablauf mit Umschalten per Touch nicht vom gespeicherten Stand abhängt
            "drehen" => {
                let ok = konfig::gedreht_setzen(arg.trim() == "1");
                kern::sys::debug_text(&format!("Autopilot: Drehung {arg} (gespeichert {ok})"));
            }
            // Z81: Stil (0 Glas, 1 Schlicht, 2 KolibriOS) und Design (0 hell,
            // 1 dunkel) – gespeichert wie in den Einstellungen
            "stil" => {
                let (s, d) = arg.split_once(' ').unwrap_or((arg, "0"));
                let ok = konfig::stil_setzen(s.trim().parse().unwrap_or(0));
                let _ =
                    konfig::design_setzen(if d.trim() == "1" { konfig::Design::Dunkel } else { konfig::Design::Hell });
                kern::sys::debug_text(&format!("Autopilot: Stil {arg} (gespeichert {ok})"));
            }
            // Übergänge an (1) oder aus (0), nur bis zum Neustart
            "bewegung" => kern::fenster::BEWEGUNG.store(arg.trim() == "1", Relaxed),
            // Lautstärke (0 bis 10), nur bis zum Neustart
            "laut" => konfig::LAUTSTAERKE.store(arg.trim().parse().unwrap_or(2), Relaxed),
            // Z110: Widgets auf dem Desktop (Bits wie `widgets::AN`), gespeichert
            "widgets" => {
                let ok = konfig::widgets_setzen(arg.trim().parse().unwrap_or(0));
                kern::sys::debug_text(&format!("Autopilot: Widgets {arg} (gespeichert {ok})"));
            }
            // Hintergrund (Stelle in `shell::MOTIVE`; -1, -2, … = Verlauf
            // aus `konfig::VERLAEUFE`), gespeichert
            "bild" => {
                let n: isize = arg.trim().parse().unwrap_or(0);
                let ok = konfig::hintergrund_setzen(if n < 0 {
                    konfig::Hintergrund::Verlauf(n.unsigned_abs() - 1)
                } else {
                    konfig::Hintergrund::Motiv(n as usize)
                });
                kern::sys::debug_text(&format!("Autopilot: Bild {arg} (gespeichert {ok})"));
            }
            // (Spiele nur mit `!weiter` im Ablauf)
            "start" if arg.starts_with("@spiel_") => shell::neu_starten(arg),
            "start" => {
                let (prog, param) = arg.split_once(' ').unwrap_or((arg, ""));
                // Wie von Hand in einem eigenen Faden: Von hier aus stünde die
                // Bildschleife bis zu 2 s, und Bilder, die sie gerade einblendet
                // oder ausblendet, könnten dem Programm nicht weichen
                let (prog, param) = (prog.to_string(), param.to_string());
                // (davor tippte jemand: Wer vorzeichnet, hört auf)
                kern::fenster::BERUEHRT.fetch_add(1, Relaxed);
                AP_STARTET.fetch_add(1, Relaxed);
                let los = std::sync::Arc::new(move || {
                    let r = kern::datei::starten(&format!("/sys/{prog}"), &param);
                    AP_STARTET.fetch_sub(1, Relaxed);
                    kern::sys::debug_text(&format!("Autopilot: Start {prog} {param}: {r}"));
                });
                let l = los.clone();
                if !kern::hilfsfaden(c"start", 12 * 1024, move || l()) {
                    los();
                }
            }
            "wlan" if arg == "aus" => {
                self.ap_netz = kern::wlan::verbunden_mit();
                kern::wlan::trennen();
                kern::sys::debug_text(&format!("Autopilot: WLAN aus (war {})", self.ap_netz.is_some()));
            }
            "wlan" if matches!(arg, "kaputt" | "wach" | "sparsam") => {
                kern::wlan::test(arg);
                kern::sys::debug_text(&format!("Autopilot: WLAN {arg}"));
            }
            "wlan" => {
                let netz = self.ap_netz.clone().or_else(|| kern::wlan::bekannte().into_iter().next());
                let r = netz.map(|n| {
                    let pw = kern::wlan::passwort_von(&n).or_else(|| kern::wlan::test_passwort(&n)).unwrap_or_default();
                    kern::wlan::verbinden(&n, &pw, false)
                });
                kern::sys::debug_text(&format!("Autopilot: WLAN an: {r:?}"));
            }
            // Programm von aussen beenden (wie der Taskmanager): Y4-Lauf
            // schliesst den PDF-Betrachter vor den Browser-Seiten
            "ende" => {
                let pids: Vec<u32> = kern::liste().iter().filter(|p| p.name == arg).map(|p| p.pid).collect();
                let r: Vec<bool> = pids.iter().map(|&p| kern::beende(p)).collect();
                kern::sys::debug_text(&format!("Autopilot: Ende {arg}: {r:?}"));
            }
            // wie ein Tipp auf seine Taste in der Leiste
            "vorn" => _ = leiste::nach_vorn(arg),
            // Z81: Zeiten der Bausteine einer Glasoberfläche ins Log
            "messen" => messung::glas(),
            // Wie lange zeichnen die Fenster, wie lange braucht ein Tipp?
            // Der erste Aufruf schaltet ein, jeder weitere meldet und leert
            "zeiten" => {
                if kern::fenster::MESSEN.swap(true, Relaxed) {
                    for z in kern::fenster::zeiten_nehmen() {
                        kern::sys::debug_text(&format!("ZEIT {arg} {z}"));
                    }
                    for z in kern::fenster::gewartet_nehmen() {
                        kern::sys::debug_text(&format!("WARTET {arg} {z}"));
                    }
                    for z in kern::sys::profil_nehmen() {
                        kern::sys::debug_text(&format!("PROFIL {arg} {z}"));
                    }
                }
            }
            "log" => kern::sys::debug_text(&format!("EXTREM: {arg}")),
            "speicher" => konfig::SPEICHER_WUNSCH.store(true, Relaxed),
            "runden" => {
                let v: Vec<u64> = arg.split(' ').filter_map(|z| z.trim().parse().ok()).collect();
                if let [ab, n] = v[..]
                    && n > 0
                    && ms > ab
                {
                    kern::sys::debug_text(&format!("Autopilot: noch {n} Runden"));
                    self.ap_befehle.extend(self.ap_runde.iter().map(|(t, b)| (ms + t, b.clone())));
                    self.ap_befehle.push((ms + (ms - ab), format!("runden {ms} {}", n - 1)));
                    self.ap_befehle.ordnen_je(|b| core::cmp::Reverse(b.0));
                }
            }
            // Inhalt eines Ordners (Ergebnis der Datei-Szenarien)
            "ls" => {
                let namen: Vec<String> =
                    dateimanager::lesen(arg).map(|v| v.into_iter().map(|e| e.name).collect()).unwrap_or_default();
                kern::sys::debug_text(&format!("LISTE {arg}: {namen:?}"));
            }
            // Eigene Testdateien wieder löschen (nur Ordner „…_Test“)
            "weg" if arg.ends_with("_Test") => {
                let ok = dateimanager::loeschen(arg).is_ok();
                kern::sys::debug_text(&format!("Autopilot: {arg} gelöscht: {ok}"));
            }
            // Knopf `id` im obersten Fenster des Programms `name` antippen –
            // die Lage wird erst jetzt bestimmt (wie ein Finger, der den
            // Knopf dort trifft, wo er gerade ist): Update-Tests am Board
            // („holen“ rollt das Fenster vorher zu ihm)
            "knopf" | "holen" => {
                let (prog, wer) = arg.split_once(' ').unwrap_or((arg, ""));
                let id: u32 = wer.trim().parse().unwrap_or(u32::MAX);
                let lage = match prog {
                    // Symbol eines Programms auf dem Desktop: öffnet es wie
                    // ein Finger
                    "symbol" => shell::symbol_mitte(wer.trim()),
                    // Z144: Taste des Musik-Widgets auf dem Desktop
                    "widget" => shell::widget_mitte(widgets::Kachel::Musik)
                        .map(|(x, y)| widgets::musik_taste((x - widgets::BREITE / 2, y - 76), id as i32)),
                    _ if name == "holen" => ui::knopf_holen(prog, id),
                    _ => ui::knopf_mitte(prog, id),
                };
                kern::sys::debug_text(&format!("Autopilot: Knopf {prog} {wer}: {lage:?}"));
                if let Some(p) = lage {
                    // (ab jetzt, nicht ab der geplanten Zeit: Die Suche nach
                    // der Lage wartet vielleicht auf das Dateisystem, der
                    // Druck wäre dann nur noch kurz)
                    let ms = self.autopilot_ms().max(ms);
                    // `autopilot` ist absteigend sortiert (der nächste Schritt hinten)
                    for (t, f) in [(ms + 1, [Some(p), None]), (ms + 150, [None, None])] {
                        let i = self.autopilot.iter().position(|e| e.0 < t).unwrap_or(self.autopilot.len());
                        self.autopilot.insert(i, (t, f));
                    }
                }
            }
            "weiter" => {}
            _ => kern::sys::debug_text(&format!("Autopilot: unbekannter Befehl {b}")),
        }
    }
}

/// Starts des Autopiloten, die noch laufen.
static AP_STARTET: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

impl Spiel for Desktop {
    fn update(&mut self, input: &Input, _dt: f32) -> Wechsel {
        let ms = self.autopilot_ms();
        if !self.ap_extern {
            self.ap_vorruecken();
        }
        konfig::AUTOPILOT_MS.store(ms as u32, Relaxed);
        // (ein Ende wartet, bis die Starts davor fertig sind)
        while self.ap_befehle.last().is_some_and(|b| b.0 <= ms && !(b.1.starts_with("ende ") && AP_STARTET.load(Relaxed) > 0)) {
            let (t, b) = self.ap_befehle.pop().unwrap_or_default();
            self.befehl(t, &b);
        }
        if self.ap_aufraeumen.last().is_some_and(|&t| ms >= t) {
            self.ap_aufraeumen.pop();
            // auch liegengebliebene Meldungen („Programm nicht gestartet“):
            // eine offene Meldung mitten im Bild lenkt sonst alle weiteren
            // Tipps der Runde um (Dauertest 27.11.: ein Startfehler zog so
            // weitere nach sich); im Protokoll stehen sie trotzdem
            let offen: Vec<(u32, &str)> = kern::liste()
                .iter()
                .filter(|p| !p.name.starts_with('@') || p.name == "@meldung")
                .map(|p| (p.pid, p.name))
                .collect();
            for &(pid, _) in &offen {
                kern::beende(pid);
            }
            kern::sys::debug_text(&format!(
                "Autopilot: Runde beginnt, {} Programme offen geblieben {:?}",
                offen.len(),
                offen.iter().map(|o| o.1).collect::<Vec<_>>()
            ));
        }
        let echt = [input.touch[0], input.touch.get(1).copied().flatten()]
            .map(|t| t.map(|(x, y)| (i32::from(x), i32::from(y))));
        // Z75: ferner Finger (immer abholen, auch wenn er nur weckt). Wer am
        // Gerät tippt, hat Vorrang und beendet eine ferne Berührung.
        let am_geraet = echt.iter().any(Option::is_some);
        if am_geraet {
            fern::loslassen();
        }
        let (fern, liegt) = fern::finger(ms);
        self.gesten.liegt = liegt.filter(|_| !am_geraet);
        if am_geraet || fern.is_some() {
            self.gesten.direkt = !am_geraet;
            // Z81: Ausrollen nur für echte Finger – Autopilot-Abläufe
            // rechnen mit genau so viel Weg, wie sie wischen
            self.gesten.mit_schwung = !konfig::AUTOPILOT_AKTIV.load(Relaxed);
        }
        // … ausser beim Messen: Da zählt, was ein Finger wirklich auslöst
        self.gesten.mit_schwung |= self.ap_misst;
        let ap = match fern {
            _ if self.gesperrt => [None, None],
            Some(_) => [fern, None],
            None => self.ap_finger,
        };
        let finger = if am_geraet { echt } else { ap };
        self.gesten.schritt(ms, finger);
        if ms >= self.waechter_ms {
            self.waechter_ms = ms + 500;
            shell::waechter();
        }
        // NTP hat die Uhr gestellt (W3b): gleich sichern (Rückfall nach dem
        // Ausschalten), sonst alle 10 min
        let ntp = kern::zeit::ntp_gestellt_um();
        if ms >= self.uhr_ms || ntp != self.ntp_gesehen {
            self.uhr_ms = ms + 600_000;
            self.ntp_gesehen = ntp;
            let _ = konfig::uhr_sichern();
        }
        Wechsel::Bleiben
    }

    fn render_size(&self) -> (usize, usize) {
        // jeder Punkt des Displays
        let m = kern::mass::display();
        (m.kante(BREITE as i32) as usize, m.kante(kern::fenster::hoehe()) as usize)
    }

    fn touch_raster(&self) -> (u16, u16) {
        (BREITE as u16, kern::fenster::hoehe() as u16)
    }

    fn bild(&mut self, fd: &mut FrameData, _perf: &Perf) {
        let kacheln = KACHELN.load(Relaxed);
        let neu = if kacheln == 0 {
            let t0 = (self.uhr)();
            let neu = match self.schirm.aktualisieren() {
                Ok(neu) => {
                    self.schirm_fehler = false;
                    neu
                }
                Err(e) => {
                    if !self.schirm_fehler {
                        kern::sys::debug_text(&format!("Bildpuffer konnte nicht aktualisiert werden: {e:?}; erneut beim nächsten Bild"));
                        self.schirm_fehler = true;
                    }
                    self.unveraendert = true;
                    return;
                }
            };
            M_ZEIT.fetch_add(((self.uhr)() - t0) as u32, Relaxed);
            neu
        } else {
            (kacheln == 2).then_some(0)
        };
        // Q2.2: Vor dem ersten Fenster (Startbild) ist das Bild nur der nackte
        // Kern-Hintergrund – nicht zeigen, das Panel bleibt in der Startfarbe
        if !self.fenster_gesehen {
            if kern::fenster::mit_welt(|w| w.fenster_liste().is_empty()) {
                self.unveraendert = true;
                return;
            }
            self.fenster_gesehen = true;
            let ms = self.autopilot_ms();
            kern::sys::debug_text(&format!("Bildwächter: erstes Bild mit Fenster bei {ms} ms (vorher nichts gezeigt)"));
        }
        match kern::fenster::EINBLENDEN_MESSUNG.swap(0, Relaxed) {
            0 => {}
            m => kern::sys::debug_text(&format!("Fenster eingeblendet: {} Stufen in {} ms", m >> 16, m & 0xFFFF)),
        }
        match kern::abgang::MESSUNG.swap(0, Relaxed) {
            0 => {}
            m => {
                let begann = match kern::abgang::BEGANN.swap(0, Relaxed) {
                    0 => String::new(),
                    t => format!(", begann {t} ms nach dem Tipp"),
                };
                kern::sys::debug_text(&format!("Übergang: {} Stufen in {} ms{begann}", m >> 16, m & 0xFFFF));
            }
        }
        match kern::blaettern::MESSUNG.0.swap(0, Relaxed) {
            0 => {}
            m => {
                let da = kern::blaettern::MESSUNG.1.load(Relaxed);
                kern::sys::debug_text(&format!("Blättern: {} Bilder in {} ms, neue Seite nach {da} ms", m >> 16, m & 0xFFFF));
            }
        }
        self.unveraendert = neu.is_none() && self.aktuell.is_some();
        if self.unveraendert {
            M_LEER.fetch_add(1, Relaxed);
            return;
        }
        M_BILDER.fetch_add(1, Relaxed);
        let i = neu.or(self.aktuell).unwrap_or(0);
        self.aktuell = Some(i);
        if neu.is_some() {
            self.bild_pruefen();
        }
        if kacheln != 0 {
            return;
        }
        M_FLAECHE.fetch_add(self.schirm.letzte_flaeche as u32, Relaxed);
        let p = &self.schirm.puffer[i];
        fd.flach(p.gw(), p.gh(), &|_| 0, &mut |_| {});
        // SAFETY: Doppelpuffer – Puffer i wird erst übernächstes Bild wieder
        // beschrieben; dann ist dieses Bild längst gezeichnet (join).
        unsafe { fd.vollbild565(p.px.as_ptr(), p.gw(), p.gh()) };
    }

    /// Lautstärke (Einstellungen) und angeforderte Töne an den Synth.
    fn ton(&mut self, f: &mut dyn FnMut(AudioCmd)) {
        self.toene.schritt(f);
    }

    /// Akkustand von der Firmware (nur mit Spannungsteiler, siehe board.rs).
    fn akku(&mut self, prozent: Option<u8>) {
        konfig::AKKU.store(prozent.map_or(255, |p| p.min(100)), Relaxed);
    }

    fn bildschirm_aus_s(&self) -> Option<u32> {
        Some(konfig::BILDSCHIRM_AUS.load(Relaxed)).filter(|&s| s > 0)
    }

    /// Z51: mit Always-on kein automatischer Ruhezustand (Panel bleibt an).
    fn ruhe_nach_s(&self) -> Option<u32> {
        Some(konfig::RUHE_NACH.load(Relaxed)).filter(|&s| s > 0 && sperre::ruhe_erlaubt())
    }

    /// Z51: Schoner an → sperren (wenn eingeschaltet), aus → Sperrbild wach.
    fn schoner(&mut self, an: bool) {
        sperre::schoner_meldung(an);
    }

    fn schoner_helligkeit(&self) -> u8 {
        sperre::schoner_helligkeit()
    }

    fn ruhe_jetzt(&mut self) -> bool {
        konfig::RUHE_JETZT.swap(false, Relaxed)
    }

    /// Wecker/Timer klingelt (A3): Bildschirm an, auch aus dem Ruhezustand.
    fn wach_halten(&mut self) -> bool {
        // Z60: auch kurz nach einer Termin-Erinnerung
        uhr::KLINGELN.load(Relaxed) != 0 || termine::wach() || bildbetrachter::diashow_laeuft()
    }

    fn fremde_eingabe(&mut self) -> bool {
        self.ap_extern = true;
        let vorher = self.ap_finger;
        self.ap_vorruecken();
        if vorher != self.ap_finger {
            konfig::AP_BEWEGT.fetch_add(1, Relaxed);
        }
        self.ap_finger.iter().any(Option::is_some) || fern::aktiv()
    }

    fn eingabe_sperren(&mut self, an: bool) {
        self.gesperrt = an;
    }

    /// Z67: nach der eingestellten Zeit ohne Berührung sperren.
    fn leerlauf(&mut self, sekunden: u32) {
        sperre::leerlauf(sekunden);
    }

    /// Helligkeit aus den Einstellungen (1..=10).
    fn helligkeit(&self) -> u8 {
        konfig::HELLIGKEIT.load(Relaxed)
    }

    fn speichern(&mut self) -> Option<Vec<u8>> {
        None
    }

    fn eigene_home_taste(&self) -> bool {
        true
    }

    fn eigene_fps(&self) -> bool {
        true
    }

    /// Text und Linien scharf: PPA vergrössert ohne Glättung.
    fn glatt(&self) -> bool {
        false
    }

    /// Y10: Einstellungen → Anzeige → „Bildschirm um 180° drehen“.
    fn gedreht(&self) -> bool {
        konfig::GEDREHT.load(Relaxed)
    }

    fn unveraendert(&self) -> bool {
        self.unveraendert
    }

    fn geaendert(&self) -> Option<pudding_core::present::Geaendert> {
        let mut g = pudding_core::present::Geaendert::nichts();
        // Z98: Das geglättete Verdoppeln (Waveshare) zieht den Rand mit: ein
        // geänderter Punkt wirkt auf seine Nachbarn
        let rand = i32::from(!cfg!(any(feature = "guition", feature = "waveshare-43")));
        self.schirm.letzte_bereiche.iter().for_each(|r| g.dazu(r.x0 - rand, r.y0 - rand, r.x1 + rand, r.y1 + rand));
        Some(g)
    }
}

/// Messprogramm K5: 10 s ruhig, dann Fenster im Kreis verschieben.
pub mod messung {
    use kern::sys;

    /// Z81: Was die Bausteine einer Glasoberfläche kosten (Autopilot
    /// `!messen`), ohne Fenster und ohne Sperre, je dreimal: kleinster Wert.
    pub fn glas() {
        use kern::grafik::{Clip, Ecken, Puffer, Zeichner};
        let Some(k) = kern::glas::desktop() else { return };
        let f = kern::thema::farben();
        let m = f.fenster;
        let (w, h) = (640, 312);
        let neu = |farbe| Puffer::versuche(w as usize, h as usize, farbe, usize::MAX);
        // (gleich alles, und einmal mehr für das Bild, das unten kurz dazukommt)
        let (Some(mut p), Some(mut ziel), Some(alt), Some(_)) = (neu(0), neu(0), neu(0x1234), neu(0)) else {
            return sys::debug_text("MESSEN: zu wenig Speicher");
        };
        let mut aus = String::from("MESSEN (us):");
        let mut zeit = |name: &str, f: &mut dyn FnMut()| {
            let us = (0..3)
                .map(|_| {
                    let t = kern::zeit::nanos();
                    f();
                    (kern::zeit::nanos() - t) / 1000
                })
                .min()
                .unwrap_or(0);
            aus += &format!(" {name} {us};");
        };
        zeit("Puffer neu", &mut || drop(core::hint::black_box(neu(0))));
        zeit("Bild einsetzen", &mut || k.einsetzen(&mut Zeichner::neu(&mut p), (0, 0, w, h), (0, 0)));
        zeit("Fenstergrund", &mut || {
            kern::glas::innen(&mut Zeichner::neu(&mut p), (5, 48, 630, 259), &m, (0, 0), &k, (0, 0))
        });
        zeit("Titelleiste", &mut || {
            let mut z = Zeichner::neu(&mut p);
            z.clip = Clip { x0: 0, y0: 0, x1: w, y1: 48 };
            kern::glas::flaeche(&mut z, (3, 3, w - 6, h - 6), Ecken::rund(20), &m, &k, (0, 0));
        });
        zeit("Rahmen seitlich", &mut || {
            let mut z = Zeichner::neu(&mut p);
            z.clip = Clip { x0: 0, y0: 48, x1: 5, y1: h };
            kern::glas::flaeche(&mut z, (3, 3, w - 6, h - 6), Ecken::rund(20), &m, &k, (0, 0));
        });
        zeit("Menüplatte", &mut || {
            kern::glas::flaeche(&mut Zeichner::neu(&mut p), (4, 4, 552, 300), Ecken::rund(24), &f.feld, &k, (0, 0))
        });
        zeit("Leiste 140x40", &mut || {
            kern::glas::flaeche(&mut Zeichner::neu(&mut p), (4, 4, 140, 40), Ecken::rund(20), &f.leiste, &k, (0, 0))
        });
        zeit("Schatten Fenster", &mut || Zeichner::neu(&mut p).schatten(20, 20, 600, 270, 16, 18, 6, f.schatten));
        zeit("Symbolkachel", &mut || {
            crate::glassymbole::kachel(&mut Zeichner::neu(&mut p), kern::thema::farben(), (100, 100), 48)
        });
        zeit("Text 40 Zeichen", &mut || {
            crate::ui::z_text(
                &mut Zeichner::neu(&mut p),
                20,
                200,
                600,
                crate::ui::Schrift::Text,
                "Einstellungen Personalisieren Hintergrund",
                f.text,
            );
        });
        zeit("Weichzeichnen", &mut || drop(core::hint::black_box(kern::glas::Kulisse::neu(Puffer { w: p.w, h: p.h, px: p.px.clone(), mass: p.mass }, 0, 0, 18))));
        // Z98: Ausgabe des Waveshare (×2, gedreht) auf einem Kern, linke Hälfte
        // des Bildschirms: hart und mit geglätteten Schrägen (nur, wenn im
        // Massstab 1 gezeichnet wird)
        let (bw, bh) = (320usize, 312usize);
        let halb: Vec<u16> = p.px.chunks_exact(p.gw()).flat_map(|z| &z[..bw]).copied().collect();
        let mut fb: Vec<u32> = Vec::new();
        if p.mass.eins() && fb.try_reserve_exact(2 * bw * bh).is_ok() {
            fb.resize(2 * bw * bh, 0);
            use pudding_core::present::{drehen_verdoppelt, drehen_verdoppelt_glatt};
            let streifen = |y0: usize| (y0, &halb[y0 * bw..(y0 + 8) * bw]);
            // SAFETY: fb hat 2·bh × 2·bw Pixel, u32-ausgerichtet.
            zeit("halb x2 hart", &mut || {
                (0..bh).step_by(8).map(streifen).for_each(|(y0, s)| unsafe {
                    drehen_verdoppelt(s, bw, 8, (0, bw), fb.as_mut_ptr().cast(), y0, 2 * bh, false)
                })
            });
            // SAFETY: wie oben.
            zeit("halb x2 glatt", &mut || {
                (0..bh).step_by(8).for_each(|y0| unsafe {
                    drehen_verdoppelt_glatt(&halb, bw, 8, (0, bw), fb.as_mut_ptr().cast(), y0, 2 * bh, false)
                })
            });
        }
        // Z123: Was ein Übergang kostet: Fenster einsetzen, altes Bild darüber
        // mischen – am Stück und in Streifen
        // Punkte eines Streifens
        let n = p.gw() * p.mass.kante(24) as usize;
        let mischen = kern::grafik::mischen_zeile;
        zeit("Kopie", &mut || core::hint::black_box(&mut ziel).px.copy_from_slice(&p.px));
        for a in [11, 8, 16] {
            zeit(&format!("Übergang {a}/32"), &mut || {
                for ((d, q), o) in ziel.px.chunks_mut(n).zip(p.px.chunks(n)).zip(alt.px.chunks(n)) {
                    d.copy_from_slice(q);
                    mischen(d, o, a);
                }
            });
        }
        sys::debug_text(&aus);
    }

    pub fn fenster_kreisen() {
        sys::pruefe_ereignis();
        sys::fenster(200 << 16 | 239, 100 << 16 | 159, 0x33 << 24 | 0xDDD7CF, 0, Some("Messung K5"));
        sys::text(10 << 16 | 10, 0xB0_000000, "Dirty-Rects\0".as_bytes(), 0, 0);
        let t0 = sys::zeitzaehler();
        let mut i = 0u32;
        loop {
            sys::warte_ereignis_max(2);
            let t = sys::zeitzaehler().wrapping_sub(t0);
            if t < 1000 {
                continue;
            }
            i += 1;
            let a = (i % 360) as f32 * core::f32::consts::PI / 180.0;
            let x = 200.0 + 150.0 * a.cos();
            let y = 100.0 + 80.0 * a.sin();
            sys::fenster_bewegen(x as i32, y as i32, -1, -1);
        }
    }
}

macro_rules! eintrag {
    ($name:expr, $f:path, $heap:expr) => {
        eintrag!($name, $f, $heap, 0)
    };
    ($name:expr, $f:path, $heap:expr, $bild:expr) => {
        kern::ProgrammEintrag { name: $name, heap_kb: $heap, bild_kb: $bild, stapel_kb: 48, start: $f }
    };
}

/// Heap von `@icon` am Board (KB).
pub const ICON_KB: usize = 512;

/// Shell-Programme (ohne C-Programme).
const SHELL: [kern::ProgrammEintrag; 59] = [
    // (Das Bild unter ihrem Glas passt bei grossen Displays nicht in den Heap
    // der Fenster des Systems, sondern liegt daneben: `sys::untergrund`)
    eintrag!("@meldung", shell::meldung, 256, 32),
    // Dienste: Spitze am Board (M4, 24.11.) @tastatur 56 KB, @taskbar
    // 54 KB, @menu 56 KB – vorher 512/512/1024 KB; der Browser (10,6 MB am
    // Stück) fand daneben im Programm-Pool keinen Platz mehr
    eintrag!("@tastatur", tastatur::dienst, 256, 64),
    // (braucht keine 100 KB: So gross liegt er unten im Pool. Oben bliebe
    // unter den Diensten, die er startet, für immer eine Lücke, und der
    // Browser bekäme 0,5 MB weniger)
    eintrag!("@start", shell::start, 4096),
    // Spitze am Board 127 KB (H4, 24.12.: Hintergrund Zeile für Zeile
    // entpackt; was nicht in den Punkten des Displays vorliegt, rechnet
    // „@hintergrund“ um), in 1280 × 720 mit Bilddatei 369 KB (25.12.). Eine
    // grosse Datei liest er in den System-Heap (`konfig::datei_platz`).
    // Im Massstab 1 (PC) noch das ganze Bild: 1350 KB
    eintrag!("@icon", shell::icon, if kern::mass::gebaut().is_some() { ICON_KB } else { 1792 }),
    eintrag!("@taskbar", leiste::taskbar, 256, 64),
    eintrag!("@leistenmenue", leiste::eintrag_menue, 512, 32),
    // Spitze am Waveshare ohne das Bild unter dem Glas 127 KB (26.12.)
    eintrag!("@menu", startmenue::menu, 384, 64),
    // Z122: zeichnet dessen Bild vor (dasselbe ohne Fenster)
    eintrag!("@menubild", startmenue::vorzeichnen, 384, 64),
    eintrag!("info", shell::info, 256),
    eintrag!("dateimanager", dateimanager::programm, 1024, 220),
    // 8 MB: startet neben Dateimanager und Diensten (O4; mit 12 MB blieb
    // am Board zu wenig PSRAM), grössere Bilder meldet der Bildbetrachter
    // H4: dazu 300 KB eingepasstes Bild und 16 Kacheln der Galerie zu 28 KB
    eintrag!("bildbetrachter", bildbetrachter::programm, 8192, 750),
    // Spitze am Waveshare 757 KB (25.12.). Ein eigenes Hintergrundbild packt
    // „@hintergrund“ aus; vorher standen dafür immer 6 MB bereit und fehlten
    // den Fenstern
    eintrag!("einstellungen", einstellungen::programm, 1536, 256),
    eintrag!("@hati-start", shell::hati_eapps_desktop_starten, 512),
    eintrag!("ersteinrichtung", ersteinrichtung::programm, 512, 64),
    // Bild (450 KB), zum Kodieren und Prüfen je unter 500 KB
    eintrag!("@screenshot", bildschirmfoto::programm, 4096, 460),
    eintrag!("messung", messung::fenster_kreisen, 128),
    eintrag!("taskmanager", taskmanager::programm, 256, 64),
    eintrag!("notizen", notizen::programm, 1024),
    // (Kopieren und Einfügen im Menü auf Glas, ebenso beim Umrechner)
    eintrag!("rechner", rechner::programm, 256, 130),
    eintrag!("uhr", uhr::programm, 128),
    // Q2: Wetter (Open-Meteo); JSON der Vorhersage ~10 KB, Abruf 64 KB
    eintrag!("wetter", wetter::programm, 512),
    // (das Erinnerungsmenü liegt auf Glas: Bild und Unschärfe dafür)
    eintrag!("kalender", kalender::programm, 256, 130),
    // Musik: Lesepuffer des Decoders (256 KB), Ausgabe, Dateiliste; der
    // Decoder braucht viel Stapel (am PC ~80 KB, am Board mehr; mit 48 KB
    // Stack-Überlauf), Stapel liegt im Heap des Programms (PSRAM)
    kern::ProgrammEintrag { name: "musik", heap_kb: 2048, bild_kb: 0, stapel_kb: 256, start: musik::programm },
    // Testprogramm (A6), nicht im Menü
    eintrag!("endlostest", taskmanager::endlostest, 64),
    // PDF-Betrachter: Datei (bis 4 MB ganz, grössere blockweise) und gezeichnete Seite (bis 1,2 MP, je nach freiem Speicher; H4: in
    // Gerätepunkten bis 2,4 MP in RGB565, also ebenso viel)
    eintrag!("pdfbetrachter", pdfbetrachter::programm, 8192),
    // Benachrichtigung wie KolibriOS notify3 (für C-Programme, Z3)
    eintrag!("@notify", notify::programm, 192, 140),
    // Z78: automatische Sicherung auf die SD-Karte (ohne Fenster)
    eintrag!("@sicherung", sicherung::programm, 512),
    // HATi: installierte native Anwendungen aus dem System- oder SD-Speicher.
    eintrag!("apps", apps::programm, 512),
    // Hintergrundfotos separat laden, damit Einstellungen keinen großen
    // temporären Decoder-Heap dauerhaft belegen.
    eintrag!("hintergrundfoto", einstellungen::hintergrundfoto_programm, 6144),
    // D3: App-Store (Liste; Download der Spiele-Abbilder läuft in der
    // Firmware, in einem eigenen Faden mit 192 KB Stapel)
    eintrag!("appstore", appstore::programm, 448, 64),
    // Malen: Leinwand mit 4 Bit je Punkt (Waveshare 1244 × 426: 265 KB), vier
    // Stände zum Zurücknehmen (1,3 MB) und beim Speichern das PNG – Spitze
    // 1,6 MB, schlimmstenfalls 2,3 MB (H4)
    eintrag!("malen", malen::programm, 3072),
    eintrag!("zahlenschieber", zahlenschieber::programm, 128, 150),
    eintrag!("minenfeld", minenfeld::programm, 128),
    // Sudoku: Erzeugen und Prüfen rekursiv (Tiefe höchstens 81, kleine Rahmen)
    eintrag!("sudoku", sudoku::programm, 128),
    // Vier in einer Reihe: Suche rekursiv (Tiefe höchstens 6)
    eintrag!("vier", vier::programm, 128),
    eintrag!("schlange", schlange::programm, 128),
    // Paare: zwölf Symbole 48 × 48 (je 9 KB) und die Kopie beim Zeichnen
    eintrag!("paare", paare::programm, 512, 220),
    eintrag!("solitaer", solitaer::programm, 128),
    eintrag!("umrechner", umrechner::programm, 256, 130),
    // (im Stil „KolibriOS“ das C-Programm, Z3)
    eintrag!("passwordgen", passwort::programm, 256),
    // Z45: WLAN-Analyse (Netzliste und Verlauf von höchstens 32 Netzen)
    eintrag!("wlananalyse", wlananalyse::programm, 256),
    // Z46: Netzwerk-Werkzeuge (Ergebnislisten klein)
    eintrag!("netzwerk", netzwerk::programm, 256),
    // Z56: Bild im Puffer (640 × 360 × 2) plus Hintergrund des Desktops
    eintrag!("@sperre", sperre::programm, 1792, 520),
    // Z79: lädt ein Foto für den Bilderrahmen und endet (das Laden lässt
    // 1,5 MB frei, das fertige Bild braucht 0,5 MB)
    eintrag!("@fotos", fotorahmen::programm, 6144, 480),
    // Z103: Foto-Widget, ebenso
    eintrag!("@fotokachel", fotorahmen::programm_kachel, 6144, 120),
    // H4: bereitet ein eigenes Hintergrundbild vor (gewählt, oder einmal neu,
    // wenn es nicht die Punkte dieses Displays hat) und endet
    eintrag!("@hintergrund", shell::hintergrund_programm, 6144, 480),
    eintrag!("@suche", suche::programm, 768, 32),
    // Z58: Wake-on-LAN
    eintrag!("wol", wol::programm, 256),
    // Z59: Nachrichten (RSS); Feed bis 512 KB plus Meldungen
    eintrag!("rss", rss::programm, 1536),
    // Z61: Dateien über WLAN (Ordnerseite und 16-KB-Blöcke)
    eintrag!("dateiserver", dateiserver::programm, 512),
    // Z47: Meshtastic (Beta) – Knoten, Nachrichten, Paketpuffer
    eintrag!("meshtastic", meshtastic::programm, 512),
    // Z63: Schach (Suche legt Zuglisten je Knoten an), Figuren
    eintrag!("schach", schach::programm, 256, 40),
    // Z72: Internetradio – Puffer für den Strom bis 128 KB (Vec wächst auf das
    // Doppelte), Decoder und Ausgabe; Stapel wie der Musikplayer
    kern::ProgrammEintrag { name: "radio", heap_kb: 1024, bild_kb: 0, stapel_kb: 256, start: radio::programm },
    // Z75: Fernbedienung – das kodierte Bild (500 KB, grössere gehen in
    // Teilen hinaus), ein Streifen des Bildschirms und Prüfwerte (110 KB)
    eintrag!("fern", fern::programm, 1024),
    // Z81: Schnelleinstellungen
    eintrag!("@schnell", schnell::programm, 448, 32),
    // Z125: Ordner des Desktops
    eintrag!("@ordner", ordner::programm, 448, 32),
    // Z85: Pille in der Taskleiste und ihre Karte
    eintrag!("@insel", insel::dienst, 96, 140),
    eintrag!("@inselkarte", insel::karte, 448, 32),
    // Z86: zeichnet gleich in sein Fenster (Spitze am Waveshare 28 KB, 26.12.)
    eintrag!("@uebersicht", uebersicht::programm, 320),
];

/// KolibriOS-C-Programme und Browser (nur 32 Bit).
#[cfg(target_pointer_width = "32")]
const C_PROGRAMME: [kern::ProgrammEintrag; 11] = [
    eintrag!("absturz_test", kolibri::absturz_test, 128),
    eintrag!("basic_gui", kolibri::basic_gui, 512),
    eintrag!("boxlib_demo", kolibri::boxlib_demo, 512),
    eintrag!("libimg_demo", kolibri::libimg_demo, 2048),
    eintrag!("dialog_demo", kolibri::dialog_demo, 512),
    eintrag!("http_tcp_demo", kolibri::http_tcp_demo, 256),
    eintrag!("netz_laden", kolibri::netz_laden, 256),
    eintrag!("thashview", kolibri::thashview, 1024),
    // C1: KolibriOS-Shell in der Konsole (console.obj nativ) und „Matrix“
    eintrag!("shell", kolibri::shell, 1024),
    eintrag!("matrix", kolibri::matrix, 256),
    // Browser (B1): NetSurf + QuickJS; Heap für Seiten, Bilder und die
    // JS-Laufzeit (bis 6 MB, 3 MB Reserve für die Seite, netsurf/build.rs), Stapel für Layout und
    // JS (Grenze 192 KB). 10,5 MB (M6 27.11.: +512 KB aus der kleineren
    // Reserve von @icon; im Pool bleibt neben den Diensten derselbe Abstand
    // wie vorher mit 10 MB)
    kern::ProgrammEintrag { name: "browser", heap_kb: 10 * 1024 + 512, bild_kb: 0, stapel_kb: 384, start: netsurf::programm },
];

/// Programme des Desktops (statisch eingelinkt): Shell + KolibriOS-C-Programme.
/// Zusammengesetzt statt aufgezählt: Die Aufzählung `SHELL[0], SHELL[1], …`
/// war beim Erweitern zu kurz geblieben – Radio und Fernbedienung standen im
/// Startmenü, liessen sich am Gerät aber nicht starten (22.12., Dauerlauf).
#[cfg(target_pointer_width = "32")]
pub static PROGRAMME: &[kern::ProgrammEintrag] = &{
    let mut v = [SHELL[0]; SHELL.len() + C_PROGRAMME.len()];
    let mut i = 0;
    while i < v.len() {
        v[i] = if i < SHELL.len() { SHELL[i] } else { C_PROGRAMME[i - SHELL.len()] };
        i += 1;
    }
    v
};

#[cfg(not(target_pointer_width = "32"))]
pub static PROGRAMME: &[kern::ProgrammEintrag] = &SHELL;

#[cfg(any(target_pointer_width = "32", test))]
fn programmwahl(programme: &'static [kern::ProgrammEintrag], browser_an: bool) -> &'static [kern::ProgrammEintrag] {
    if browser_an {
        return programme;
    }
    let (browser, rest) = programme.split_last().expect("browser program missing");
    assert_eq!(browser.name, "browser", "browser must be last in the program table");
    rest
}

pub fn programme_fuer_browser(browser_an: bool) -> &'static [kern::ProgrammEintrag] {
    #[cfg(target_pointer_width = "32")]
    {
        programmwahl(PROGRAMME, browser_an)
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        let _ = browser_an;
        PROGRAMME
    }
}

#[cfg(test)]
mod browser_programmwahl_tests {
    use super::*;

    fn programm() {}
    static PROGRAMME_TEST: &[kern::ProgrammEintrag] = &[
        kern::ProgrammEintrag { name: "other", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: programm },
        kern::ProgrammEintrag { name: "browser", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: programm },
    ];

    #[test]
    fn browser_is_removed_without_removing_other_programs() {
        assert_eq!(programmwahl(PROGRAMME_TEST, true).len(), 2);
        let disabled = programmwahl(PROGRAMME_TEST, false);
        assert_eq!(disabled.len(), 1);
        assert_eq!(disabled[0].name, "other");
    }

    #[cfg(target_pointer_width = "32")]
    #[test]
    fn actual_program_table_disables_only_browser() {
        let enabled = programme_fuer_browser(true);
        let disabled = programme_fuer_browser(false);
        assert!(enabled.iter().any(|entry| entry.name == "browser"));
        assert!(!disabled.iter().any(|entry| entry.name == "browser"));
        assert_eq!(enabled.len(), disabled.len() + 1);
        assert!(disabled.iter().any(|entry| entry.name == "einstellungen"));
    }
}

/// Anwendungen im Startmenü / auf dem Desktop (Stand D1; Alltagsprogramme
/// folgen mit P/A, Spiele mit S).
pub fn anwendungen() -> Vec<shell::Anwendung> {
    let a = |programm, titel, titel_de, symbol, auf_desktop| shell::Anwendung {
        programm,
        titel,
        titel_de,
        symbol,
        auf_desktop,
    };
    let mut v = vec![
        a("info", "Info", "Info", 113, true),
        a("dateimanager", "Files", "Dateien", 0, true),
        a("einstellungen", "Settings", "Einstellungen", 5, true),
        a("notizen", "Notes", "Notizen", 9, true),
        a("rechner", "Calculator", "Rechner", 4, true),
        a("uhr", "Clock", "Uhr", 119, true),
        a("kalender", "Calendar", "Kalender", 52, true),
        a("musik", "Music", "Musik", 65, true),
        a("wetter", "Weather", "Wetter", 128, true),
        a("appstore", "App store", "App-Store", 50, false),
        a("bildbetrachter", "Pictures", "Bilder", 70, false),
    ];
    v.push(a("apps", "Storage apps", "Apps vom Speicher", 50, false));
    if cfg!(target_pointer_width = "32") {
        if konfig::BROWSER_AKTIV.load(core::sync::atomic::Ordering::Relaxed) {
            v.push(a("browser", "Browser", "Browser", 125, true));
        }
        v.extend([
            a("pdfbetrachter", "PDF viewer", "PDF-Betrachter", 73, false),
            a("basic_gui", "Example GUI", "Beispiel-GUI", 2, false),
            a("boxlib_demo", "Controls", "Steuerelemente", 6, false),
            a("libimg_demo", "Image demo", "Bild-Demo", 70, false),
            a("http_tcp_demo", "Network test", "Netzwerk-Test", 33, false),
            a("netz_laden", "Download test", "Download-Test", 51, false),
            a("passwordgen", "Passwords", "Passwörter", 69, false),
            a("thashview", "Checksums", "Prüfsummen", 58, false),
            a("shell", "Console", "Konsole", 1, false),
            a("matrix", "Matrix", "Matrix", 104, false),
        ]);
    }
    // Z1/Z2 (18.12.): Malen mit Desktop-Symbol (im Startmenü hinten, bei
    // vollem Hauptmenü unter „Mehr Programme“), Zahlenschieber und Minenfeld
    // (Z3) bei den Spielen
    v.extend([
        a("wlananalyse", "Wi-Fi analyser", "WLAN-Analyse", 107, false),
        a("netzwerk", "Network tools", "Netzwerk-Tools", 33, false),
        a("wol", "Wake-on-LAN", "Wake-on-LAN", 38, false),
        a("dateiserver", "Wi-Fi files", "WLAN-Dateien", 51, false),
        a("meshtastic", "Meshtastic", "Meshtastic", 71, false),
        a("rss", "News", "Nachrichten", 88, false),
        a("radio", "Radio", "Radio", 133, false),
        a("fern", "Remote control", "Fernbedienung", 108, false),
        a("umrechner", "Unit converter", "Umrechner", 121, false),
        a("malen", "Paint", "Malen", 59, true),
        a("zahlenschieber", "Number Slide", "Zahlenschieber", 53, false),
        a("minenfeld", "Mine Field", "Minenfeld", 14, false),
        a("sudoku", "Sudoku", "Sudoku", 25, false),
        a("vier", "Four in a Row", "Viererreihe", 13, false),
        a("schlange", "Snake", "Schlange", 32, false),
        a("paare", "Pairs", "Paare", 116, false),
        a("solitaer", "Solitaire", "Solitär", 68, false),
        a("schach", "Chess", "Schach", 82, false),
    ]);
    // Spiele (S0, Auftrag 13.8): je ein Desktop-Symbol, im Startmenü im
    // Ordner „Spiele...“; Start per Neustart ins Spiel (alter Launcher weg)
    v.extend([
        a("@spiel_pudding", "Pudding Panic", "Pudding-Panik", 98, true),
        a("@spiel_wuerfelwelt", "Cube World", "Würfelwelt", 130, true),
        a("@spiel_doom", "Doom", "Doom", 43, true),
        a("@spiel_quake", "Quake", "Quake", 56, true),
    ]);
    v
}
