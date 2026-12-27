//! Z60: Termine des Kalenders und ihre Erinnerung.
//!
//! Gespeichert in `/sys/settings/termine.txt`, eine Zeile je Termin:
//! `JJJJ-MM-TT;HH:MM;Vorlauf;Titel` (Vorlauf in Minuten, `-` = keine
//! Erinnerung). Die Taskleiste prüft zweimal je Sekunde ([`pruefen`]), liest
//! die Datei aber nur, wenn eine neue Minute begonnen hat: ist die
//! Erinnerungszeit erreicht, erscheint eine Meldung (`@notify`) und der
//! Bildschirm geht für kurze Zeit an ([`wach`]).

use kern::ordnen::Ordnen;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kern::sprache::t;

pub const DATEI: &str = "/sys/settings/termine.txt";
pub const MAX: usize = 300;
/// Vorlauf der Erinnerung (Minuten) zur Auswahl; `None` = keine.
pub const VORLAEUFE: [Option<u32>; 5] = [None, Some(0), Some(15), Some(60), Some(1440)];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Termin {
    /// Tage seit 1970-01-01 (lokal)
    pub tag: i64,
    /// Minute des Tages (0..1440)
    pub minute: u32,
    pub vorher: Option<u32>,
    pub titel: String,
}

impl Termin {
    pub fn zeit_text(&self) -> String {
        format!("{:02}:{:02}", self.minute / 60, self.minute % 60)
    }

    /// Lokale Minute (seit 1970) der Erinnerung.
    pub fn erinnerung(&self) -> Option<i64> {
        self.vorher.map(|v| self.tag * 1440 + i64::from(self.minute) - i64::from(v))
    }
}

pub fn vorlauf_text(v: Option<u32>) -> &'static str {
    match v {
        None => t("No reminder", "Keine Erinnerung"),
        Some(0) => t("At start time", "Zur Startzeit"),
        Some(15) => t("15 minutes before", "15 Minuten vorher"),
        Some(60) => t("1 hour before", "1 Stunde vorher"),
        Some(1440) => t("1 day before", "1 Tag vorher"),
        Some(_) => t("Reminder", "Erinnerung"),
    }
}

/// Uhrzeit aus einer Eingabe: „9:30“, „09.30“, „0930“, „930“, „9“.
pub fn zeit_lesen(s: &str) -> Option<u32> {
    let s = s.trim();
    let (h, m): (u32, u32) = if let Some((a, b)) = s.split_once([':', '.', ' ', 'h']) {
        (a.trim().parse().ok()?, if b.trim().is_empty() { 0 } else { b.trim().parse().ok()? })
    } else {
        if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        match s.len() {
            1 | 2 => (s.parse().ok()?, 0),
            3 | 4 => (s[..s.len() - 2].parse().ok()?, s[s.len() - 2..].parse().ok()?),
            _ => return None,
        }
    };
    (h < 24 && m < 60).then(|| h * 60 + m)
}

/// Datei lesen (Zeilen, die nicht passen, fallen weg).
pub fn lesen_text(s: &str) -> Vec<Termin> {
    let mut v: Vec<Termin> = s
        .lines()
        .filter_map(|z| {
            let mut f = z.splitn(4, ';');
            let datum = f.next()?;
            let zeit = f.next()?;
            let vorher = f.next()?;
            let titel = f.next()?.trim().to_string();
            let mut d = datum.split('-');
            let (j, m, t) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
            if !(1..=9999).contains(&j) || !(1..=12).contains(&m) || t < 1 || t > crate::kalender::tage_im_monat(j, m) || titel.is_empty() {
                return None;
            }
            Some(Termin { tag: kern::zeit::tage_aus_datum(j, m, t), minute: zeit_lesen(zeit)?, vorher: if vorher == "-" { None } else { Some(vorher.parse().ok()?) }, titel })
        })
        .take(MAX)
        .collect();
    v.ordnen_je(|t| (t.tag, t.minute));
    v
}

pub fn text(v: &[Termin]) -> String {
    v.iter()
        .map(|t| {
            let (j, m, d) = kern::zeit::datum_aus_tagen(t.tag);
            let vorher = t.vorher.map_or("-".to_string(), |v| v.to_string());
            format!("{j:04}-{m:02}-{d:02};{};{vorher};{}\n", t.zeit_text(), t.titel.replace(['\n', '\r'], " "))
        })
        .collect()
}

/// Alle Termine aus der Datei.
pub fn alle() -> Vec<Termin> {
    laden().unwrap_or_default()
}

/// Z172: wie [`alle`]; `None`, wenn es die Datei gibt, sie sich aber nicht
/// lesen lässt – wer dann speichert, verlöre alle Termine.
pub fn laden() -> Option<Vec<Termin>> {
    let mut d = vec![0u8; 64 * 1024];
    let (mut c, mut n) = kern::datei::lesen(DATEI, 0, &mut d);
    if c == kern::datei::NICHT_GEFUNDEN && kern::datei::umbenennen(&format!("{DATEI}~"), crate::dateimanager::name_von(DATEI)) == kern::datei::OK {
        // Strom weg mitten in [`speichern`]: zu Ende bringen
        (c, n) = kern::datei::lesen(DATEI, 0, &mut d);
    }
    if c == kern::datei::NICHT_GEFUNDEN {
        return Some(Vec::new());
    }
    if c != kern::datei::OK && c != kern::datei::EOF {
        return None;
    }
    d.truncate(n as usize);
    Some(lesen_text(&String::from_utf8_lossy(&d)))
}

/// Z172: Frisch lesen, ändern, speichern: Ein zweites Kalenderfenster kann
/// inzwischen etwas gespeichert haben.
pub fn aendern(f: impl FnOnce(&mut Vec<Termin>)) -> bool {
    laden().is_some_and(|mut v| {
        f(&mut v);
        speichern(&v)
    })
}

/// Z80: nächster Termin aus der sortierten Liste für die lokale Minute `jetzt`
/// (seit 1970): heute oder morgen, ein begonnener noch 15 Minuten lang.
pub fn naechster(v: &[Termin], jetzt: i64) -> Option<&Termin> {
    let heute = jetzt.div_euclid(1440);
    v.iter().find(|t| t.tag * 1440 + i64::from(t.minute) > jetzt - 15).filter(|t| t.tag <= heute + 1)
}

/// Z80: Zeile fürs Sperrbild: „18:00 Essen“, „Morgen 09:00 Zahnarzt“. Mit
/// PIN ohne Titel (jeder kann das Sperrbild lesen).
pub fn sperrzeile(termin: &Termin, jetzt: i64, geheim: bool) -> String {
    let titel = if geheim { t("Appointment", "Termin") } else { termin.titel.as_str() };
    let morgen = if termin.tag > jetzt.div_euclid(1440) { t("Tomorrow ", "Morgen ") } else { "" };
    format!("{morgen}{} {titel}", termin.zeit_text())
}

/// Termine speichern; die nächste Prüfung liest sie neu.
pub fn speichern(v: &[Termin]) -> bool {
    // (nie die einzige Fassung überschreiben: Fiele der Strom aus oder wäre
    // der Speicher voll, wären alle Termine weg)
    let c = crate::dateimanager::ersetzen(DATEI, text(v).as_bytes());
    // auch in der laufenden Minute (Erinnerung „jetzt“) neu prüfen
    let _ = GEPRUEFT.try_update(Relaxed, Relaxed, |g| (g != 0).then(|| g - 1));
    GEAENDERT.fetch_add(1, Relaxed);
    c == kern::datei::OK
}

/// Zählt jedes Speichern (die Kachel auf dem Desktop liest dann neu).
pub static GEAENDERT: AtomicU32 = AtomicU32::new(0);

/// Zuletzt geprüfte lokale Minute (seit 1970, 0 = noch nie).
static GEPRUEFT: AtomicU32 = AtomicU32::new(0);
/// Schon gemeldete Erinnerungen (Minute, Kennwert) der letzten Minuten.
/// Inhalt nur im Kern-Abschnitt anlegen (gehört dem System-Heap).
static GEMELDET: std::sync::Mutex<Vec<(i64, u32)>> = std::sync::Mutex::new(Vec::new());

fn kennwert(t: &Termin) -> u32 {
    t.titel.bytes().fold(t.tag as u32 ^ t.minute.wrapping_mul(2_654_435_761), |h, b| h.rotate_left(5) ^ u32::from(b))
}
/// Bis zu dieser Zeit (Sekunden seit Start, `zeitzaehler`/100) bleibt der
/// Bildschirm nach einer Erinnerung an.
static WACH_BIS: AtomicU32 = AtomicU32::new(0);
/// Zahl der gezeigten Erinnerungen (für Tests).
pub static GEZEIGT: AtomicU32 = AtomicU32::new(0);

/// Taskleiste: Erinnerungen fällig? (je Minute einmal, verpasste Minuten
/// bis [`NACHHOLEN`] zurück werden nachgeholt, auch über einen Neustart hinweg:
/// Im Spiel und ausgeschaltet meldet sich niemand).
pub fn pruefen() {
    let u = kern::zeit::unix();
    if u < crate::konfig::UHR_GUELTIG_AB {
        return;
    }
    let jetzt = kern::zeit::lokal(u).div_euclid(60);
    let vorher = i64::from(GEPRUEFT.swap(jetzt as u32, Relaxed));
    if vorher == jetzt {
        return;
    }
    // seit dem Start noch nie: ab der Zeit, die zuletzt gesichert war
    let vorher = if vorher == 0 { crate::konfig::gesicherte_minute() } else { vorher };
    // unbekannt oder Uhr zurückgestellt: nur die laufende Minute; sonst
    // die verpassten Minuten (Review Z60)
    let seit = if vorher == 0 || vorher > jetzt { jetzt - 1 } else { vorher };
    // schon Gemeldetes (nach dem Speichern wird die laufende Minute neu
    // geprüft) nicht noch einmal: je Termin ein Kennwert aus Zeit und Titel
    // Sperre im Kern-Abschnitt holen, die Kopie gehört dem Programm
    let mut gemeldet = {
        let g = kern::kern_abschnitt(|| GEMELDET.lock().unwrap_or_else(|e| e.into_inner()));
        g.clone()
    };
    gemeldet.retain(|(m, _)| *m > jetzt - 2 * NACHHOLEN && *m <= jetzt);
    let mut neu = false;
    for termin in alle() {
        let Some(e) = termin.erinnerung() else { continue };
        let kennung = (e, kennwert(&termin));
        // Steht der Termin noch bevor, gilt die Erinnerung, so lange sie auch
        // her ist („1 Tag vorher“, und das Gerät war über Nacht aus)
        let ab = if termin.tag * 1440 + i64::from(termin.minute) > jetzt { seit } else { seit.max(jetzt - NACHHOLEN) };
        if e > ab && e <= jetzt && !gemeldet.contains(&kennung) {
            gemeldet.push(kennung);
            neu = true;
            melden(&termin);
        }
    }
    if neu || vorher > jetzt {
        kern::kern_abschnitt(|| {
            let mut g = GEMELDET.lock().unwrap_or_else(|e| e.into_inner());
            *g = gemeldet.clone();
        });
    }
}

/// So viele Minuten zurück gilt die Erinnerung an einen Termin noch, der
/// schon vorbei ist.
const NACHHOLEN: i64 = 12 * 60;

fn melden(termin: &Termin) {
    let (_, m, d) = kern::zeit::datum_aus_tagen(termin.tag);
    let heute = kern::zeit::lokal(kern::zeit::unix()).div_euclid(86_400);
    let wann = match termin.tag - heute {
        0 => t("Today", "Heute").to_string(),
        1 => t("Tomorrow", "Morgen").to_string(),
        -1 => t("Yesterday", "Gestern").to_string(),
        _ => format!("{d:02}.{m:02}."),
    };
    let titel = termin.titel.replace('\\', "/").replace('\'', "\\'");
    let was = if termin.tag * 1440 + i64::from(termin.minute) < kern::zeit::lokal(kern::zeit::unix()).div_euclid(60) { t("Missed reminder", "Verpasste Erinnerung") } else { t("Appointment", "Termin") };
    // (Glocke; im Stil „KolibriOS“ wie immer das blaue i)
    let symbol = if kern::thema::oldschool() { 'I' } else { 'A' };
    let text = format!("'{was}\\n{wann} {}\\n{titel}' -t{symbol} >kalender", termin.zeit_text());
    kern::sys::debug_text(&format!("Termin: Erinnerung {} {}", termin.zeit_text(), termin.titel));
    GEZEIGT.fetch_add(1, Relaxed);
    WACH_BIS.store(kern::sys::zeitzaehler() / 100 + 20, Relaxed);
    let _ = kern::datei::starten("/sys/@notify", &text);
}

/// Bildschirm wach halten (20 s nach einer Erinnerung).
pub fn wach() -> bool {
    let bis = WACH_BIS.load(Relaxed);
    bis != 0 && kern::sys::zeitzaehler() / 100 < bis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naechster_fuers_sperrbild() {
        let v = lesen_text("2026-12-22;09:00;-;Früh\n2026-12-22;18:00;60;Essen\n2026-12-23;08:30;-;Zahnarzt\n2026-12-26;12:00;-;Später\n");
        let um = |tag: u32, h: i64, m: i64| kern::zeit::tage_aus_datum(2026, 12, tag) * 1440 + h * 60 + m;
        let titel = |jetzt: i64| naechster(&v, jetzt).map(|t| sperrzeile(t, jetzt, false));
        assert_eq!(titel(um(22, 7, 0)).as_deref(), Some("09:00 Früh"));
        assert_eq!(titel(um(22, 9, 14)).as_deref(), Some("09:00 Früh"));
        assert_eq!(titel(um(22, 9, 15)).as_deref(), Some("18:00 Essen"));
        assert_eq!(titel(um(22, 20, 0)).as_deref(), Some("Tomorrow 08:30 Zahnarzt"));
        assert_eq!(titel(um(23, 0, 1)).as_deref(), Some("08:30 Zahnarzt"));
        // erst übermorgen: nichts
        assert_eq!(titel(um(23, 12, 0)), None);
        let t = naechster(&v, um(22, 10, 0)).unwrap();
        assert_eq!(sperrzeile(t, um(22, 10, 0), true), "18:00 Appointment");
    }

    #[test]
    fn zeiten_und_datei() {
        assert_eq!(zeit_lesen("9:30"), Some(570));
        assert_eq!(zeit_lesen("09.30"), Some(570));
        assert_eq!(zeit_lesen("0930"), Some(570));
        assert_eq!(zeit_lesen("930"), Some(570));
        assert_eq!(zeit_lesen("9"), Some(540));
        assert_eq!(zeit_lesen("23:59"), Some(1439));
        assert_eq!(zeit_lesen("24:00"), None);
        assert_eq!(zeit_lesen("12:60"), None);
        assert_eq!(zeit_lesen("abc"), None);
        assert_eq!(zeit_lesen(""), None);
        let tag = kern::zeit::tage_aus_datum(2026, 12, 21);
        let v = vec![
            Termin { tag, minute: 14 * 60, vorher: Some(15), titel: "Zahnarzt; Kontrolle".into() },
            Termin { tag, minute: 8 * 60 + 5, vorher: None, titel: "Frühstück".into() },
        ];
        let s = text(&v);
        assert_eq!(s, "2026-12-21;14:00;15;Zahnarzt; Kontrolle\n2026-12-21;08:05;-;Frühstück\n");
        let l = lesen_text(&(s + "kaputt\n2026-13-01;10:00;-;x\n2026-12-22;10:00;5;\n"));
        // sortiert, Titel mit „;“ bleibt ganz, kaputte Zeilen fallen weg
        assert_eq!(l, vec![v[1].clone(), v[0].clone()]);
        assert_eq!(v[0].erinnerung(), Some(tag * 1440 + 14 * 60 - 15));
        assert_eq!(v[1].erinnerung(), None);
        // Review Z60: 30. Februar gibt es nicht
        assert_eq!(lesen_text("2026-02-30;10:00;-;x\n"), vec![]);
    }
}
