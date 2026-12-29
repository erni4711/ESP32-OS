//! A3: Uhr mit Wecker und Timer (Auftrag Abschnitt 5).
//!
//! Vier Reiter: „Uhr“ (Uhrzeit gross, Datum, Schalter für den Wecker),
//! „Wecker“ (Stunde/Minute mit Pfeilen, Wochentage, an/aus – gespeichert in den
//! Einstellungen), „Timer“ (Minuten/Sekunden, Schnellwahl, Start/Pause,
//! Zurücksetzen; läuft er, zeigt ein Ring den Rest – Z132) und
//! „Stoppuhr“ (Zehntelsekunden, Runden; Z6 18.12.). Läuft der Timer ab oder
//! ist die Weckzeit erreicht, klingelt die Uhr: „Stoppen“, beim Wecker auch
//! „Schlummern“, Signalton jede Sekunde (höchstens eine Minute lang).
//!
//! Den Wecker prüft die Taskleiste zweimal je Sekunde ([`wecker_pruefen`]):
//! Er klingelt auch, wenn die Uhr nicht offen ist – sie wird dann gestartet.

use crate::konfig;
use crate::ui::{self, Art, Lage, Schrift, Zeichen};
use core::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};
use kern::sys;

// Fenster (Arbeitsbereich-Koordinaten)
pub const FX: i32 = 120;
pub const FY: i32 = 4;
pub const FW: i32 = 400;
pub const FH: i32 = 306;
/// Breite des Inhalts (Fenster ohne Rand)
const IW: i32 = FW - 10;

/// Knöpfe
pub const K_REITER: u32 = 2; // 2, 3, 4, 5
pub const K_STOPP: u32 = 10;
pub const K_STUNDE_PLUS: u32 = 11;
pub const K_STUNDE_MINUS: u32 = 12;
pub const K_MINUTE_PLUS: u32 = 13;
pub const K_MINUTE_MINUS: u32 = 14;
pub const K_WECKER_AN: u32 = 15;
/// Schalter neben den Wochentagen (Z133)
pub const K_WECKER_SCHALTER: u32 = 16;
/// Wochentage: 50 (Montag) … 56
pub const K_TAG: u32 = 50;
pub const K_T_MIN_PLUS: u32 = 20;
pub const K_T_MIN_MINUS: u32 = 21;
pub const K_T_SEK_PLUS: u32 = 22;
pub const K_T_SEK_MINUS: u32 = 23;
pub const K_T_START: u32 = 24;
pub const K_T_ZURUECK: u32 = 25;
/// Z132: während er läuft oder angehalten ist eine Minute mehr oder weniger;
/// nach dem Ende noch einmal von vorn
pub const K_T_PLUS: u32 = 26;
pub const K_T_MINUS: u32 = 27;
pub const K_T_NOCHMAL: u32 = 28;
/// Schnellwahl: 40 … 45
pub const K_T_WAHL: u32 = 40;
/// Minuten der Schnellwahl (links und rechts neben den Stellen)
const T_WAHL: [u32; 6] = [1, 3, 5, 10, 15, 30];
pub const K_S_START: u32 = 30;
pub const K_S_RUNDE: u32 = 31;
pub const K_SCHLUMMERN: u32 = 32;

/// Reiter oben
const REITER: Lage = (8, 0, IW - 16, 40);
/// Grosse Ziffern: Mitte der Zeile auf den Seiten „Uhr“ und „Stoppuhr“
const GROSS_CY: i32 = 92;
/// Stellen (Wecker, Timer): Mitte der beiden Spalten und Breite einer Spalte
const SPALTE: [i32; 2] = [IW / 2 - 58, IW / 2 + 58];
const SPALTE_W: i32 = 96;
const STELL_CY: i32 = 126;
/// Untere Knopfreihe
const UNTEN_Y: i32 = 204;
/// Ring des Timers: Mitte, Radius, Dicke
pub const RING: (i32, i32, i32, i32) = (IW / 2, 122, 67, 9);

/// Was klingelt: 0 nichts, 1 Wecker, 2 Timer.
pub static KLINGELN: AtomicU8 = AtomicU8::new(0);
/// Minute (lokal, seit 1970), in der der Wecker zuletzt geklingelt hat –
/// oder in der er gestellt wurde (die laufende Minute klingelt dann nicht).
/// Beim Zurückstellen der Uhr im Herbst wiederholt sich die lokale Minute,
/// der Wecker klingelt also auch dann nur einmal.
static WECKER_MINUTE: AtomicU32 = AtomicU32::new(0);
/// Bis zu dieser Minute (lokal, seit 1970) ist geprüft; 0 = seit dem Start
/// noch nie.
static GEPRUEFT: AtomicU32 = AtomicU32::new(0);
/// So viele Minuten holt der Wecker nach: War das Gerät zur Weckzeit aus, in
/// einem Spiel oder ging seine Uhr nach, klingelt es, sobald es geht.
const NACHHOLEN: i64 = 15;

/// Die Uhr wurde von Hand gestellt: Was sie übersprungen hat, klingelt nicht.
pub(crate) fn wecker_ab_jetzt() {
    if let Some(l) = lokal_jetzt() {
        GEPRUEFT.store(l.div_euclid(60) as u32, Relaxed);
    }
}
/// Schlummern: Minute (UTC, seit 1970: Eine Zeitumstellung dazwischen ändert
/// nichts), in der der Wecker wieder klingelt; 0 = nicht.
pub static SCHLUMMER: AtomicU32 = AtomicU32::new(0);
/// Timer für die Glas-Insel (Z85): Rest und Dauer in Sekunden, läuft.
static TIMER_REST: AtomicU32 = AtomicU32::new(0);
static TIMER_SOLL: AtomicU32 = AtomicU32::new(0);
static TIMER_LAEUFT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Timer, der läuft oder angehalten ist: (Rest, Dauer in Sekunden, läuft).
pub fn timer_stand() -> Option<(u32, u32, bool)> {
    let (rest, soll, laeuft) = (TIMER_REST.load(Relaxed), TIMER_SOLL.load(Relaxed), TIMER_LAEUFT.load(Relaxed));
    (laeuft || rest > 0 && rest < soll).then_some((rest, soll, laeuft))
}

/// Spiele (Bit je `konsole::SpielId`), die zum Klingeln von selbst hierher
/// zurückkehren (setzt die Firmware).
pub static SPIEL_KLINGELT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Ende des laufenden Timers (Sekunde seit 1970).
fn timer_ende() -> Option<i64> {
    // (endet die Uhr, bleibt ihr letzter Stand stehen)
    (TIMER_LAEUFT.load(Relaxed) && uhr_laeuft()).then(|| kern::zeit::unix() + i64::from(TIMER_REST.load(Relaxed)))
}

/// Wann es das nächste Mal klingelt: Wecker, Schlummern oder Timer (Sekunde
/// seit 1970). Ein grosses Spiel kehrt dann zurück.
pub fn naechstes_klingeln() -> Option<i64> {
    let wecker = lokal_jetzt().and_then(|l| {
        let w = konfig::WECKER.load(Relaxed);
        let m = (w & 1 << 16 != 0).then(|| naechstes(l.div_euclid(60), w & 0xFFFF, konfig::WECKER_TAGE.load(Relaxed)))??;
        // (dazwischen kann die Sommerzeit wechseln)
        Some(kern::zeit::utc_aus_lokal(60 * m))
    });
    let s = SCHLUMMER.load(Relaxed);
    wecker.into_iter().chain((s != 0).then(|| 60 * i64::from(s))).chain(timer_ende()).min()
}

/// Was nach einem Neustart weiterläuft: Ende des Timers, seine Dauer und die
/// Minute, bis zu der der Wecker schlummert.
pub(crate) fn merken() -> String {
    match (timer_ende().unwrap_or(0), SCHLUMMER.load(Relaxed)) {
        (0, 0) => String::new(),
        (ende, s) => format!("{ende} {} {s}", TIMER_SOLL.load(Relaxed)),
    }
}

/// Nach dem Neustart: [`merken`] gilt wieder.
fn fortsetzen(text: &str) {
    let z: Vec<i64> = text.split(' ').filter_map(|z| z.parse().ok()).collect();
    let &[ende, dauer, schlummer] = &z[..] else { return };
    SCHLUMMER.store(schlummer as u32, Relaxed);
    // (so lange her, dass niemand mehr darauf wartet?)
    if ende != 0 && kern::zeit::unix() - ende <= 60 * NACHHOLEN {
        let _ = kern::datei::starten("/sys/uhr", &format!("{WEITER}{ende} {dauer}"));
    }
}

/// So beginnt das Argument, mit dem die Uhr einen Timer fortsetzt.
const WEITER: &str = "@timer ";

/// Klingelt etwas in den nächsten `minuten`? Was und wann („Wecker 07:00“).
pub(crate) fn klingelt_bald(minuten: i64) -> Option<String> {
    if timer_ende().is_some() {
        let r = TIMER_REST.load(Relaxed);
        return Some(format!("{} {}:{:02}", kern::sprache::t("Timer", "Timer"), r / 60, r % 60));
    }
    let jetzt = lokal_jetzt()?.div_euclid(60);
    let w = konfig::WECKER.load(Relaxed);
    let wecker = (w & 1 << 16 != 0).then(|| naechstes(jetzt, w & 0xFFFF, konfig::WECKER_TAGE.load(Relaxed))).flatten();
    let schlummer = schlummer_lokal();
    let m = wecker.into_iter().chain(schlummer).min().filter(|&m| m <= jetzt + minuten)?;
    Some(format!("{} {:02}:{:02}", kern::sprache::t("Alarm", "Wecker"), m.rem_euclid(1440) / 60, m.rem_euclid(60)))
}

/// So lange klingelt es am Stück (Sekunden; die Tests kürzen ab).
pub static KLINGELDAUER: AtomicU32 = AtomicU32::new(3 * 60);
/// Stoppt niemand den Wecker, schlummert er so oft von selbst.
const NOCHMAL: u8 = 3;
/// So oft hat er schon von selbst geschlummert.
static VON_SELBST: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Niemand hat gestoppt: Der Wecker kommt wieder, sonst bleibt eine Meldung.
fn ausgeklingelt() {
    if KLINGELN.load(Relaxed) == 1 && VON_SELBST.fetch_add(1, Relaxed) < NOCHMAL && schlummern_bis() {
        sys::debug_text("Uhr: niemand da, der Wecker schlummert");
        return;
    }
    let was = if KLINGELN.swap(0, Relaxed) == 1 { kern::sprache::t("Alarm", "Wecker") } else { kern::sprache::t("Timer", "Timer") };
    VON_SELBST.store(0, Relaxed);
    sys::debug_text("Uhr: ausgeklingelt");
    let um = lokal_jetzt().map_or(String::new(), |l| format!(" ({:02}:{:02})", l.rem_euclid(86_400) / 3600, l.rem_euclid(3600) / 60));
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{was}\n{}{um}\" -tI >uhr", kern::sprache::t("Nobody stopped it.", "Niemand hat ihn gestoppt.")));
}

/// So viele Minuten schlummert der Wecker.
pub const SCHLUMMER_MIN: u32 = 10;

/// Klingelnden Wecker verschieben (Knopf „Schlummern“ in der Uhr und auf dem
/// Sperrbild). false, wenn gerade kein Wecker klingelt (ein Timer endet).
pub fn schlummern() -> bool {
    VON_SELBST.store(0, Relaxed);
    schlummern_bis()
}

fn schlummern_bis() -> bool {
    if lokal_jetzt().is_none() {
        return false;
    }
    if KLINGELN.compare_exchange(1, 0, Relaxed, Relaxed).is_err() {
        return false;
    }
    SCHLUMMER.store(utc_minute() + SCHLUMMER_MIN, Relaxed);
    true
}

fn utc_minute() -> u32 {
    kern::zeit::unix().div_euclid(60) as u32
}

/// Lokale Minute (seit 1970), bis zu der er schlummert.
pub(crate) fn schlummer_lokal() -> Option<i64> {
    let s = SCHLUMMER.load(Relaxed);
    (s != 0).then(|| kern::zeit::lokal(60 * i64::from(s)).div_euclid(60))
}

/// Ist das Schlummern in Minute `jetzt` vorbei? (klingeln, erledigt) – war
/// das Gerät zur rechten Zeit aus, klingelt es bis 30 Minuten danach noch.
fn schlummer_faellig(bis: u32, jetzt: u32) -> (bool, bool) {
    if bis == 0 || jetzt < bis {
        // Uhr weit zurückgestellt: nicht tagelang warten
        return (false, bis != 0 && bis - jetzt > 60);
    }
    (jetzt - bis <= 30, true)
}

/// Zuletzt gezeichneter Haupttext (für Tests und das Board-Log).
static ZULETZT: crate::Textmerker = crate::Textmerker::neu();

/// Text, den die Uhr zuletzt gross angezeigt hat.
pub fn anzeige_zuletzt() -> String {
    ZULETZT.holen()
}

fn anzeige_merken(s: &str) {
    ZULETZT.setzen(s);
}

fn reiternamen() -> [&'static str; 4] {
    use kern::sprache::t;
    [t("Clock", "Uhr"), t("Alarm", "Wecker"), "Timer", t("Stopwatch", "Stoppuhr")]
}

/// Lage eines Knopfs (x, y, Breite, Höhe; Arbeitsbereich des Fensters).
#[inline(never)]
pub fn knopf_lage(k: u32) -> Lage {
    if !kern::thema::oldschool() {
        // alles so breit wie die Reiter; auf der Weckerseite etwas höher, damit
        // unter den Wochentagen noch steht, wann er klingelt
        let (x, _, w, _) = REITER;
        let paar = |i: i32, y: i32| (x + i * (w + 8) / 2, y, (w - 8) / 2, 46);
        let l = match k {
            2..=5 => ui::reiter_feld(ui::reiter_lage(REITER), &reiternamen(), (k - K_REITER) as usize),
            K_STOPP => paar(0, 160),
            K_SCHLUMMERN | K_T_NOCHMAL => paar(1, 160),
            K_STUNDE_PLUS | K_MINUTE_PLUS => (SPALTE[usize::from(k == K_MINUTE_PLUS)] - SPALTE_W / 2, 48, SPALTE_W, 40),
            K_STUNDE_MINUS | K_MINUTE_MINUS => (SPALTE[usize::from(k == K_MINUTE_MINUS)] - SPALTE_W / 2, 144, SPALTE_W, 40),
            K_WECKER_AN => (x + 8, UNTEN_Y, w - 8, 46),
            50..=56 => (x - 3 + (k - K_TAG) as i32 * 42, 191, 40, 40),
            K_WECKER_SCHALTER => (x + w - 58, 191, 66, 40),
            K_T_START => paar(0, UNTEN_Y),
            K_T_ZURUECK => paar(1, UNTEN_Y),
            K_T_MINUS => (x, RING.1 - 23, 92, 46),
            K_T_PLUS => (x + w - 92, RING.1 - 23, 92, 46),
            40..=45 => {
                let i = (k - K_T_WAHL) as i32;
                (if i < 3 { x } else { x + w - 70 }, 50 + i % 3 * 51, 70, 48)
            }
            K_S_START => paar(0, 132),
            K_S_RUNDE => paar(1, 132),
            _ => (0, 0, 0, 0),
        };
        if l.2 > 0 {
            return l;
        }
    }
    let spalte = |i: usize, y: i32| (SPALTE[i] - SPALTE_W / 2, y, SPALTE_W, 42);
    let paar = |i: i32, y: i32| (IW / 2 - 178 + i * 182, y, 174, 46);
    match k {
        2..=5 => {
            let (x, y, w, h) = ui::reiter_lage(REITER);
            let i = (k - K_REITER) as i32;
            (x + w * i / 4, y, w / 4, h)
        }
        K_STOPP => paar(0, 160),
        K_SCHLUMMERN => paar(1, 160),
        K_STUNDE_PLUS | K_T_MIN_PLUS => spalte(0, 50),
        K_STUNDE_MINUS | K_T_MIN_MINUS => spalte(0, 158),
        K_MINUTE_PLUS | K_T_SEK_PLUS => spalte(1, 50),
        K_MINUTE_MINUS | K_T_SEK_MINUS => spalte(1, 158),
        K_WECKER_AN => (24, UNTEN_Y, IW - 48, 46),
        50..=56 => (18 + (k - K_TAG) as i32 * 41, 200, 40, 40),
        K_WECKER_SCHALTER => (IW - 78, 200, 66, 40),
        K_T_START => paar(0, UNTEN_Y),
        K_T_ZURUECK => paar(1, UNTEN_Y),
        K_T_MINUS => (17, RING.1 - 23, 84, 46),
        K_T_PLUS => (IW - 101, RING.1 - 23, 84, 46),
        K_T_NOCHMAL => paar(1, 160),
        40..=45 => {
            let i = (k - K_T_WAHL) as i32;
            (if i < 3 { 14 } else { IW - 14 - 64 }, 50 + i % 3 * 51, 64, 48)
        }
        K_S_START => paar(0, 132),
        K_S_RUNDE => paar(1, 132),
        _ => (0, 0, 0, 0),
    }
}

/// Mitte eines Knopfs (Arbeitsbereich) – für Tests und den Autopiloten.
pub fn knopf_mitte(k: u32) -> (i32, i32) {
    let (x, y, w, h) = knopf_lage(k);
    (x + w / 2, y + h / 2)
}

/// Lokale Zeit in Sekunden seit 1970 (None: Uhr nicht gestellt).
fn lokal_jetzt() -> Option<i64> {
    let t = kern::zeit::unix();
    (t >= konfig::UHR_GUELTIG_AB).then(|| kern::zeit::lokal(t))
}

/// Z133: Bit eines Tages (seit 1970) in `konfig::WECKER_TAGE`: Montag = 0.
fn tag_bit(tag: i64) -> u32 {
    (kern::zeit::wochentag(tag) + 6) % 7
}

/// Lokale Minute (seit 1970) nach `jetzt`, in der ein Wecker auf `minute` an
/// den Tagen `tage` das nächste Mal klingelt.
pub fn naechstes(jetzt: i64, minute: u32, tage: u8) -> Option<i64> {
    let heute = jetzt.div_euclid(1440);
    (heute..=heute + 7).filter(|&t| tage == 0 || tage >> tag_bit(t) & 1 != 0).map(|t| t * 1440 + i64::from(minute)).find(|&m| m > jetzt)
}

/// „heute“, „morgen“ oder der Wochentag der Minute `dann`.
pub fn tag_text(jetzt: i64, dann: i64) -> String {
    let tag = dann.div_euclid(1440);
    match tag - jetzt.div_euclid(1440) {
        0 => kern::sprache::t("today", "heute").into(),
        1 => kern::sprache::t("tomorrow", "morgen").into(),
        _ => tag_kurz(tag_bit(tag)).into(),
    }
}

/// Montag = 0.
fn tag_kurz(i: u32) -> &'static str {
    crate::wetter::tagname(i as usize)
}

/// Die gewählten Tage kurz: „Mo–Fr“, „Sa, So“, „einmal“; jeden Tag: leer.
fn tage_text(tage: u8) -> String {
    match tage {
        127 => String::new(),
        0 => kern::sprache::t("once", "einmal").into(),
        31 => format!("{}–{}", tag_kurz(0), tag_kurz(4)),
        _ => (0..7).filter(|i| tage >> i & 1 != 0).map(tag_kurz).collect::<Vec<_>>().join(", "),
    }
}

/// „Schlummert bis 07:10“, solange er schlummert.
fn schlummert_bis() -> Option<String> {
    schlummer_lokal().map(|s| format!("{} {:02}:{:02}", kern::sprache::t("Snoozing until", "Schlummert bis"), s.rem_euclid(1440) / 60, s.rem_euclid(60)))
}

/// „Wecker 07:00“, mit den Tagen dahinter, wenn es nicht alle sind.
fn wecker_zeile(minute: u32) -> String {
    if let Some(s) = schlummert_bis() {
        return s;
    }
    let tage = tage_text(konfig::WECKER_TAGE.load(Relaxed));
    let punkt = if tage.is_empty() { "" } else { " · " };
    format!("{} {:02}:{:02}{punkt}{tage}", kern::sprache::t("Alarm", "Wecker"), minute / 60, minute % 60)
}

/// Unter den Wochentagen: wann er das nächste Mal klingelt.
fn klingelt_text() -> String {
    if let Some(s) = schlummert_bis() {
        return s;
    }
    let (minute, an) = wecker();
    if !an {
        return kern::sprache::t("Alarm off", "Wecker aus").into();
    }
    let tage = konfig::WECKER_TAGE.load(Relaxed);
    let naechstes = lokal_jetzt().and_then(|l| Some((l.div_euclid(60), naechstes(l.div_euclid(60), minute, tage)?)));
    let Some((jetzt, dann)) = naechstes else { return kern::sprache::t("Clock not set", "Uhr nicht gestellt").into() };
    let s = format!("{} {} {:02}:{:02}", kern::sprache::t("Rings", "Klingelt"), tag_text(jetzt, dann), minute / 60, minute % 60);
    if tage == 0 { s + kern::sprache::t(", once", ", einmal") } else { s }
}

/// Hat der Wecker die Uhrzeit von eben gesehen? (Tests: Am ausgelasteten PC
/// dauerte das länger als die 1,5 s, die sie warteten.)
#[cfg(not(target_os = "espidf"))]
pub fn test_geprueft() -> bool {
    lokal_jetzt().is_some_and(|l| l.div_euclid(60) as u32 == GEPRUEFT.load(Relaxed))
}

/// Wecker prüfen (Taskleiste, alle 0,5 s): Weckzeit erreicht → klingeln,
/// die Uhr starten, wenn sie nicht läuft.
pub fn wecker_pruefen() {
    static GESTARTET: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    if !GESTARTET.swap(true, Relaxed) {
        fortsetzen(&konfig::weiterlaufen_nehmen());
    }
    // Klingeln ohne laufende Uhr (Start fehlgeschlagen, zwangsweise beendet):
    // nach 3 s zurücksetzen – sonst bliebe der Bildschirm für immer an
    // (`wach_halten`) und die nächste Uhr klingelte ohne Anlass
    static VERWAIST: AtomicU32 = AtomicU32::new(0);
    if KLINGELN.load(Relaxed) != 0 && !uhr_laeuft() {
        if VERWAIST.fetch_add(1, Relaxed) >= 6 {
            KLINGELN.store(0, Relaxed);
            VERWAIST.store(0, Relaxed);
            sys::debug_text("Uhr: Klingeln ohne laufende Uhr beendet");
        }
    } else {
        VERWAIST.store(0, Relaxed);
    }
    // Erst der Timer: Ist er gestoppt, holt der Wecker es gleich nach
    if KLINGELN.load(Relaxed) == 2 {
        return;
    }
    let Some(l) = lokal_jetzt() else { return };
    let (jetzt_klingeln, erledigt) = schlummer_faellig(SCHLUMMER.load(Relaxed), utc_minute());
    if erledigt {
        SCHLUMMER.store(0, Relaxed);
    }
    if jetzt_klingeln {
        sys::debug_text("Uhr: Schlummern vorbei");
        if !klingeln() {
            // Start gescheitert: gleich noch einmal
            SCHLUMMER.store(utc_minute(), Relaxed);
        }
        return;
    }
    let jetzt = l.div_euclid(60);
    let vorher = match GEPRUEFT.swap(jetzt as u32, Relaxed) {
        0 => konfig::gesicherte_minute(),
        g => i64::from(g),
    };
    // (unbekannt oder zurückgestellt: nur die laufende Minute)
    // (im Frühling fehlt eine Stunde: Was in ihr läge, klingelt gleich danach)
    let vor = |min: i64| kern::zeit::lokal(kern::zeit::unix() - 60 * min).div_euclid(60);
    let von = if vorher == 0 || vorher >= jetzt { jetzt - 1 } else { vorher.max(vor(NACHHOLEN).min(jetzt - NACHHOLEN)) };
    let w = konfig::WECKER.load(Relaxed);
    if w & 1 << 16 == 0 {
        return;
    }
    let tage = konfig::WECKER_TAGE.load(Relaxed);
    let dran = |m: &i64| m.rem_euclid(1440) as u32 == w & 0xFFFF && (tage == 0 || tage >> tag_bit(m.div_euclid(1440)) & 1 != 0);
    let Some(minute) = (von + 1..=jetzt).find(dran).map(|m| m as u32) else { return };
    if WECKER_MINUTE.swap(minute, Relaxed) == minute {
        return;
    }
    // ein neuer Wecker ersetzt das Schlummern des vorigen
    SCHLUMMER.store(0, Relaxed);
    sys::debug_text(&format!("Uhr: Wecker {:02}:{:02} klingelt", (w & 0xFFFF) / 60, (w & 0xFFFF) % 60));
    if !klingeln() {
        // Speicher gerade knapp? Weiter versuchen, statt den Wecker still
        // ausfallen zu lassen
        WECKER_MINUTE.store(u32::MAX, Relaxed);
        GEPRUEFT.store(minute - 1, Relaxed);
    } else if tage == 0 && !konfig::wecker_setzen(w & 0xFFFF, false) {
        // Z133: nur einmal
        sys::debug_text("Uhr: Wecker nicht gespeichert");
    } else {
        // (fällt gleich der Strom aus, klingelt er danach nicht noch einmal)
        let _ = konfig::uhr_sichern();
    }
}

/// Wecker klingeln lassen und die Uhr starten, wenn sie nicht läuft.
fn klingeln() -> bool {
    KLINGELN.store(1, Relaxed);
    if uhr_laeuft() {
        return true;
    }
    let r = kern::datei::starten("/sys/uhr", "");
    if r < 0 {
        KLINGELN.store(0, Relaxed);
        sys::debug_text(&format!("Uhr: Start für den Wecker fehlgeschlagen ({}), neuer Versuch", -r));
    }
    r >= 0
}

/// Läuft die Uhr (und endet nicht gerade)?
fn uhr_laeuft() -> bool {
    kern::liste().iter().any(|p| p.name == "uhr" && !p.endet)
}

fn knopf(k: u32, art: Art, text: &str) {
    ui::knopf(k, knopf_lage(k), art, text);
}

/// Pfeil zum Stellen (keine eigene Fläche: die Ziffern dazwischen gehören dazu).
fn pfeil(k: u32, was: Zeichen) {
    let l = knopf_lage(k);
    let f = ui::farben();
    sys::malen(|z| {
        if kern::thema::oldschool() {
            // früher: helle blaue Tasten mit + und −
            ui::alt_knopf(z, l, 0xC9D6EA);
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::Riesig, if was == Zeichen::Hoch { "+" } else { "-" }, f.text);
            return;
        }
        ui::z_schleier(z, l, ui::KNOPF_R, f.fuellung);
        ui::z_zeichen(z, l.0 + l.2 / 2, l.1 + l.3 / 2, 24, was, f.text);
    });
    ui::ziel(k, l);
}

const WOCHENTAGE: [(&str, &str); 7] = [
    ("Sunday", "Sonntag"),
    ("Monday", "Montag"),
    ("Tuesday", "Dienstag"),
    ("Wednesday", "Mittwoch"),
    ("Thursday", "Donnerstag"),
    ("Friday", "Freitag"),
    ("Saturday", "Samstag"),
];

/// Timer: eingestellte Dauer, Rest, Ende (läuft).
#[derive(Default)]
struct Timer {
    soll_s: u32,
    /// Rest in ms, solange er nicht läuft
    rest_ms: u64,
    /// Ende (zeit_ns), wenn er läuft
    ende_ns: Option<u64>,
}

impl Timer {
    fn rest_ms(&self, jetzt_ns: u64) -> u64 {
        match self.ende_ns {
            Some(e) => e.saturating_sub(jetzt_ns) / 1_000_000,
            None => self.rest_ms,
        }
    }

    /// Anzeige „MM:SS“ (Sekunden aufgerundet).
    fn text(&self, jetzt_ns: u64) -> String {
        let s = self.rest_ms(jetzt_ns).div_ceil(1000);
        format!("{:02}:{:02}", s / 60, s % 60)
    }

    fn stellen(&mut self, delta_s: i32) {
        if self.ende_ns.is_some() {
            return;
        }
        let alt = self.soll_s;
        self.soll_s = (self.soll_s as i32 + delta_s).clamp(0, 99 * 60 + 59) as u32;
        let voll = u64::from(alt) * 1000;
        // angehalten (Rest unter der Dauer): der Rest ändert sich um dasselbe
        // (03:20 von 05:00, +1 min → 04:20 statt neu 06:00); fällt er auf 0,
        // beginnt er neu mit der ganzen Dauer
        let rest = if self.rest_ms < voll {
            (self.rest_ms as i64 + (i64::from(self.soll_s) - i64::from(alt)) * 1000).max(0) as u64
        } else {
            0
        };
        self.rest_ms = if rest > 0 { rest } else { u64::from(self.soll_s) * 1000 };
    }

    /// Angefangen (läuft oder angehalten): Der Ring zeigt den Rest.
    fn begonnen(&self) -> bool {
        self.ende_ns.is_some() || self.rest_ms < u64::from(self.soll_s) * 1000
    }

    /// Z132: angefangen, eine Minute mehr oder weniger. Dauer und Rest ändern
    /// sich um dasselbe; unter null oder über 99 Minuten geht es nicht.
    fn minute(&mut self, mehr: bool, jetzt_ns: u64) {
        if !self.minute_geht(mehr, jetzt_ns) {
            return;
        }
        self.soll_s = if mehr { self.soll_s + 60 } else { self.soll_s - 60 };
        let neu = |ms: u64, m: u64| if mehr { ms + m } else { ms - m };
        match &mut self.ende_ns {
            Some(e) => *e = neu(*e, 60_000_000_000),
            None => self.rest_ms = neu(self.rest_ms, 60_000),
        }
    }

    fn minute_geht(&self, mehr: bool, jetzt_ns: u64) -> bool {
        if mehr { self.soll_s + 60 <= 99 * 60 + 59 } else { self.rest_ms(jetzt_ns) > 60_000 }
    }
}

/// Stoppuhr: Zeit bis zum letzten Anhalten, Start (läuft), Runden
/// (Gesamtzeit beim Drücken von „Runde“).
#[derive(Default)]
struct Stoppuhr {
    bisher_ns: u64,
    seit_ns: Option<u64>,
    runden: Vec<u64>,
    /// So weit (Punkte) ist ihre Liste geschoben.
    lauf: i32,
}

impl Stoppuhr {
    fn stand_ns(&self, jetzt_ns: u64) -> u64 {
        self.bisher_ns + self.seit_ns.map_or(0, |s| jetzt_ns.saturating_sub(s))
    }

    fn start_stopp(&mut self, jetzt_ns: u64) {
        match self.seit_ns.take() {
            Some(s) => self.bisher_ns += jetzt_ns.saturating_sub(s),
            None => self.seit_ns = Some(jetzt_ns),
        }
    }

    /// Läuft sie: Runde merken (höchstens `RUNDEN_MAX`); steht sie: auf null.
    fn runde_zurueck(&mut self, jetzt_ns: u64) {
        if self.seit_ns.is_some() {
            if self.runden.len() < RUNDEN_MAX {
                self.lauf = 0;
                self.runden.push(self.stand_ns(jetzt_ns));
            }
        } else {
            *self = Stoppuhr::default();
        }
    }
}

/// Höchstens 99 Runden: „99. MM:SS.z“ (11 Zeichen) passt in eine Spalte
/// der Rundenliste (96 px), eine dreistellige Nummer nicht mehr.
const RUNDEN_MAX: usize = 99;

/// „MM:SS.z“ (Zehntel abgeschnitten).
fn stoppuhr_text(ns: u64) -> String {
    let z = ns / 100_000_000;
    format!("{:02}:{:02}.{}", z / 600, z / 10 % 60, z % 10)
}

struct Zustand {
    reiter: u32,
    timer: Timer,
    stoppuhr: Stoppuhr,
    /// Klingeln: seit (zeit_ns) und letzter Ton
    klingeln_seit: Option<u64>,
    letzter_ton: u64,
    /// zuletzt gezeichnete Zeitanzeige (nur bei Änderung neu zeichnen)
    gezeichnet: String,
    /// Z132: Länge des Rings (in [`umfang`]) im letzten Bild; ging „−1 min“?
    ring: u32,
    weniger: bool,
    /// Rad beim Stellen: Spalte und wie weit (Punkte) es zwischen zwei Zahlen
    /// steht.
    rad: (usize, i32),
}

/// Der Timer als Ring (im Stil „KolibriOS“ bleibt es bei den Pfeilen).
fn als_ring(z: &Zustand) -> bool {
    z.reiter == 2 && z.timer.begonnen() && !kern::thema::oldschool()
}

fn wecker() -> (u32, bool) {
    let w = konfig::WECKER.load(Relaxed);
    (w & 0xFFFF, w & 1 << 16 != 0)
}

/// Grosse Anzeige des aktuellen Reiters.
fn anzeige_text(z: &Zustand, jetzt_ns: u64) -> String {
    if z.klingeln_seit.is_some() {
        return match KLINGELN.load(Relaxed) {
            1 => {
                let (m, _) = wecker();
                format!("{} {:02}:{:02}", kern::sprache::t("Alarm", "Wecker"), m / 60, m % 60)
            }
            _ => kern::sprache::t("Timer done", "Timer abgelaufen").to_string(),
        };
    }
    match z.reiter {
        0 => match lokal_jetzt() {
            Some(l) => {
                let s = l.rem_euclid(86_400);
                format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
            }
            None => "--:--:--".into(),
        },
        1 => {
            let (m, _) = wecker();
            format!("{:02}:{:02}", m / 60, m % 60)
        }
        2 => z.timer.text(jetzt_ns),
        _ => stoppuhr_text(z.stoppuhr.stand_ns(jetzt_ns)),
    }
}

fn zeichnen(z: &mut Zustand) {
    sys::neuzeichnen(1);
    sys::fenster((FX as u32) << 16 | (FW - 1) as u32, (FY as u32) << 16 | (FH - 1) as u32, 0x33 << 24 | ui::fenstergrund(0xE8EAEE), 0, Some(kern::sprache::t("Clock", "Uhr")));
    ui::seite();
    z.gezeichnet.clear();
    if z.klingeln_seit.is_some() {
        klingeln_zeichnen(z);
        sys::neuzeichnen(2);
        return;
    }
    ui::reiter(K_REITER, REITER, &reiternamen(), z.reiter as usize);
    match z.reiter {
        0 => {
            let (m, an) = wecker();
            ui::schalter_zeile(K_WECKER_AN, knopf_lage(K_WECKER_AN), &wecker_zeile(m), an || SCHLUMMER.load(Relaxed) != 0, false);
        }
        1 => {
            for (k, was) in [(K_STUNDE_PLUS, Zeichen::Hoch), (K_MINUTE_PLUS, Zeichen::Hoch), (K_STUNDE_MINUS, Zeichen::Runter), (K_MINUTE_MINUS, Zeichen::Runter)] {
                pfeil(k, was);
            }
            let (_, an) = wecker();
            if kern::thema::oldschool() {
                // ohne Wochentage, wie früher (gewählte gelten trotzdem)
                let tage = tage_text(konfig::WECKER_TAGE.load(Relaxed));
                let punkt = if tage.is_empty() { "" } else { " " };
                ui::schalter_zeile(K_WECKER_AN, knopf_lage(K_WECKER_AN), &format!("{}{punkt}{tage}", kern::sprache::t("Alarm", "Wecker")), an, false);
            } else {
                tage_zeichnen(an || SCHLUMMER.load(Relaxed) != 0);
            }
        }
        3 => {
            let u = &z.stoppuhr;
            let (a, b) = match (u.seit_ns.is_some(), u.bisher_ns > 0) {
                (true, _) => (kern::sprache::t("Stop", "Stopp"), kern::sprache::t("Lap", "Runde")),
                (false, true) => (kern::sprache::t("Resume", "Weiter"), kern::sprache::t("Reset", "Zurücksetzen")),
                (false, false) => ("Start", kern::sprache::t("Reset", "Zurücksetzen")),
            };
            knopf(K_S_START, if u.seit_ns.is_some() { Art::Gefahr } else { Art::Haupt }, a);
            knopf(K_S_RUNDE, if u.seit_ns.is_some() || u.bisher_ns > 0 { Art::Normal } else { Art::Aus }, b);
            runden_zeichnen(u);
        }
        _ if als_ring(z) => {
            let jetzt = sys::zeit_ns();
            z.weniger = z.timer.minute_geht(false, jetzt);
            for (k, geht, text) in [(K_T_MINUS, z.weniger, "−1 min"), (K_T_PLUS, z.timer.minute_geht(true, jetzt), "+1 min")] {
                knopf(k, if geht { Art::Normal } else { Art::Aus }, text);
            }
            let laeuft = z.timer.ende_ns.is_some();
            knopf(K_T_START, if laeuft { Art::Normal } else { Art::Haupt }, if laeuft { "Pause" } else { kern::sprache::t("Resume", "Weiter") });
            knopf(K_T_ZURUECK, Art::Normal, kern::sprache::t("Reset", "Zurücksetzen"));
        }
        _ => {
            if !kern::thema::oldschool() {
                for (i, m) in T_WAHL.iter().enumerate() {
                    let art = if z.timer.soll_s == m * 60 { Art::Gewaehlt } else { Art::Normal };
                    let l = knopf_lage(K_T_WAHL + i as u32);
                    sys::malen(|z| {
                        let farbe = ui::z_flaeche(z, ui::farben(), l, art);
                        ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::KleinFett, &format!("{m} min"), farbe);
                    });
                    ui::ziel(K_T_WAHL + i as u32, l);
                }
            }
            for (k, was) in [(K_T_MIN_PLUS, Zeichen::Hoch), (K_T_SEK_PLUS, Zeichen::Hoch), (K_T_MIN_MINUS, Zeichen::Runter), (K_T_SEK_MINUS, Zeichen::Runter)] {
                pfeil(k, was);
            }
            knopf(K_T_START, if z.timer.soll_s > 0 { Art::Haupt } else { Art::Aus }, if z.timer.ende_ns.is_some() { "Pause" } else { "Start" });
            knopf(K_T_ZURUECK, if z.timer.begonnen() { Art::Normal } else { Art::Aus }, kern::sprache::t("Reset", "Zurücksetzen"));
        }
    }
    anzeige_zeichnen(z, sys::zeit_ns());
    sys::neuzeichnen(2);
}

/// Z133: Wochentage als Kreise, daneben der Schalter.
fn tage_zeichnen(an: bool) {
    let f = ui::farben();
    let tage = konfig::WECKER_TAGE.load(Relaxed);
    let (sx, sy, sw, sh) = knopf_lage(K_WECKER_SCHALTER);
    sys::malen(|z| {
        for i in 0..7 {
            let (x, y, w, h) = knopf_lage(K_TAG + i);
            let ein = tage >> i & 1 != 0;
            let kreis = (x + (w - 34) / 2, y + (h - 34) / 2, 34, 34);
            // ausgeschaltet bleiben die gewählten Tage zu erkennen
            let (flaeche, farbe) = match (ein, an) {
                (true, true) => ((kern::thema::akzent(), 256), 0xFFFFFF),
                (true, false) => ((kern::thema::akzent(), 60), f.text),
                _ => (f.fuellung, f.text2),
            };
            ui::z_schleier(z, kreis, 17, flaeche);
            let (en, de) = crate::kalender::WOCHENTAGE[i as usize];
            ui::z_mitte(z, x, y + h / 2, w, Schrift::KleinFett, kern::sprache::t(en, de), farbe);
        }
        ui::z_schalter(z, f, sx + (sw - 50) / 2, sy + sh / 2, an);
    });
    for i in 0..7 {
        ui::ziel(K_TAG + i, knopf_lage(K_TAG + i));
    }
    // (um den Schalter allein stünde sonst ein grauer Kasten)
    ui::ziel(ui::OHNE_LEUCHTEN | K_WECKER_SCHALTER, (sx, sy, sw, sh));
}

/// Runden (neueste zuerst): Nummer und Rundenzeit, die schnellste grün. Sechs
/// haben Platz, ältere kommen mit dem Finger.
fn runden_zeichnen(u: &Stoppuhr) {
    let f = ui::farben();
    let zeit = |i: usize| u.runden[i] - if i == 0 { 0 } else { u.runden[i - 1] };
    let beste = (0..u.runden.len()).filter(|_| u.runden.len() > 1).min_by_key(|&i| zeit(i));
    let texte: Vec<(usize, String)> = (0..u.runden.len()).rev().skip((u.lauf / RUNDE_H * 3) as usize).take(6).map(|i| (i, stoppuhr_text(zeit(i)))).collect();
    sys::malen(|z| {
        for (platz, (i, s)) in texte.iter().enumerate() {
            let x0 = if kern::thema::oldschool() { 26 } else { 20 };
            let (x, y) = (x0 + platz as i32 % 3 * 118, 202 + platz as i32 / 3 * RUNDE_H);
            let farbe = if Some(*i) == beste { f.gruen } else { f.text };
            ui::z_text(z, x, y, 30, Schrift::Klein, &(i + 1).to_string(), f.text2);
            ui::z_text(z, x + 24, y, 90, Schrift::Text, s, farbe);
        }
        ui::z_bildlauf(z, f, (IW - 7, 192, 3, 2 * RUNDE_H - 4), u.runden.len().div_ceil(3) as i32, 2, u.lauf / RUNDE_H);
    });
}
const RUNDE_H: i32 = 26;

/// Von wo bis wo sich `s` von `alt` unterscheidet, beide mittig um `mitte`
/// gesetzt (x, mit etwas Luft): Von „12:34.5“ ändert sich meist nur das Ende.
fn unterschied(alt: &str, s: &str, stil: Schrift, mitte: i32) -> (i32, i32) {
    let breite = |t: &str| kern::glatt::breite(stil, t);
    let (ba, b) = (breite(alt), breite(s));
    let gleich = if ba == b { alt.char_indices().zip(s.chars()).find(|((_, a), b)| a != b).map_or(0, |((i, _), _)| i) } else { 0 };
    let halb = b.max(ba) / 2 + 3;
    (mitte - halb + breite(&s[..gleich]), mitte + halb)
}

/// Nur die Zeitanzeige neu (jede Sekunde bzw. nach dem Stellen).
fn anzeige_zeichnen(z: &mut Zustand, jetzt_ns: u64) {
    let s = anzeige_text(z, jetzt_ns);
    if z.klingeln_seit.is_some() {
        return;
    }
    if als_ring(z) {
        return ring_zeichnen(z, s, jetzt_ns);
    }
    // Z133: auf der Weckerseite steht darunter, wann er klingelt
    let klingelt = if z.reiter == 1 && !kern::thema::oldschool() { klingelt_text() } else { String::new() };
    let stand = format!("{s}{klingelt}{:?}", z.rad);
    if stand == z.gezeichnet {
        return;
    }
    anzeige_merken(&s);
    let alt = core::mem::replace(&mut z.gezeichnet, stand);
    let f = ui::farben();
    sys::neuzeichnen(3);
    match z.reiter {
        0 => {
            // Stunde und Minute gross, Sekunden klein daneben; Datum
            let datum = lokal_jetzt().map(|l| {
                let tage = l.div_euclid(86_400);
                let (j, m, d) = kern::zeit::datum_aus_tagen(tage);
                let (en, de) = WOCHENTAGE[kern::zeit::wochentag(tage) as usize % 7];
                format!("{}, {d:02}.{m:02}.{j}", kern::sprache::t(en, de))
            });
            if kern::thema::oldschool() {
                ui::grund((0, 44, IW, 150));
                use crate::alt::{breit, text_mal};
                text_mal((IW - 4 * breit(&s)) / 2, 62, &s, 0x101010, 4);
                let d = datum.as_deref().unwrap_or(kern::sprache::t("Clock not set", "Uhr nicht gestellt"));
                text_mal((IW - 2 * breit(d)) / 2, 144, d, 0x303030, 2);
                sys::neuzeichnen(2);
                return;
            }
            let (gross, sek) = s.split_at(5);
            let sek = sek.trim_start_matches(':');
            let b = kern::glatt::breite(Schrift::UhrGross, gross);
            let x = (IW - b - 44) / 2;
            // Sekunden auf der Grundlinie der grossen Ziffern
            let hoch = kern::glatt::versal(Schrift::Gross) / 2;
            let unten = GROSS_CY + 8 + kern::glatt::versal(Schrift::UhrGross) / 2 - hoch;
            // meist sind nur sie anders (ganz: erst unter dem Schatten der
            // Reiter, dort steht der Grund noch)
            let teil = if alt.starts_with(gross) { (x + b + 6, unten - hoch - 4, 62, 2 * hoch + 8) } else { (0, 45, IW, 149) };
            sys::malen(|m| {
                m.nur(teil, |m| {
                    ui::z_grund(m, teil);
                    ui::z_text(m, x, GROSS_CY + 8, IW, Schrift::UhrGross, gross, f.text);
                    ui::z_text(m, x + b + 8, unten, 60, Schrift::Gross, sek, f.text2);
                    let d = datum.as_deref().unwrap_or(kern::sprache::t("Clock not set", "Uhr nicht gestellt"));
                    ui::z_mitte(m, 0, 164, IW, Schrift::Text, d, f.text2);
                })
            });
        }
        3 => {
            if kern::thema::oldschool() {
                ui::grund((0, 50, IW, 78));
                crate::alt::text_mal((IW - 4 * crate::alt::breit(&s)) / 2, GROSS_CY - 34, &s, 0x101010, 4);
            } else {
                let (ab, bis) = unterschied(&alt, &s, Schrift::Uhr, IW / 2);
                let hoch = kern::glatt::versal(Schrift::Uhr) / 2 + 4;
                let teil = if alt.is_empty() { (0, 50, IW, 78) } else { (ab, GROSS_CY - 2 - hoch, bis - ab, 2 * hoch) };
                sys::malen(|m| {
                    m.nur(teil, |m| {
                        ui::z_grund(m, teil);
                        ui::z_mitte(m, 0, GROSS_CY - 2, IW, Schrift::Uhr, &s, f.text);
                    })
                });
            }
        }
        _ => {
            // „HH:MM“ bzw. „MM:SS“ zwischen den Pfeilen
            let cy = if z.reiter == 1 && !kern::thema::oldschool() { 116 } else { STELL_CY };
            let feld = (SPALTE[0] - SPALTE_W / 2, cy - 28, SPALTE[1] - SPALTE[0] + SPALTE_W, 56);
            ui::grund(feld);
            let ende = if z.reiter == 1 { [24, 60] } else { [100, 60] };
            sys::malen(|m| {
                m.nur(feld, |m| {
                    let (a, b) = s.split_once(':').unwrap_or((&s, ""));
                    for (i, (cx, w)) in SPALTE.iter().zip([a, b]).enumerate() {
                        let weg = if z.rad.0 == i { z.rad.1 * 50 / RAD } else { 0 };
                        ui::z_mitte(m, cx - SPALTE_W / 2, cy - weg, SPALTE_W, Schrift::Uhr, w, f.text);
                        if weg != 0 {
                            // die nächste Zahl schiebt sich ins Bild
                            let schritt = weg.signum() * if z.reiter == 2 && i == 1 { 10 } else { 1 };
                            let n = (w.parse().unwrap_or(0) + schritt).rem_euclid(ende[i]);
                            ui::z_mitte(m, cx - SPALTE_W / 2, cy - weg + weg.signum() * 50, SPALTE_W, Schrift::Uhr, &format!("{n:02}"), f.text2);
                        }
                    }
                    ui::z_mitte(m, IW / 2 - 20, if kern::thema::oldschool() { cy - 4 } else { cy }, 40, Schrift::Uhr, ":", f.text2);
                })
            });
            if !klingelt.is_empty() {
                ui::grund((0, 233, IW, 16));
                ui::mitte(0, 241, IW, Schrift::Klein, &klingelt, f.text2);
            }
        }
    }
    sys::neuzeichnen(2);
}

/// Umfang des Rings in Viertelpunkten des Displays: So fein geht er weiter,
/// weniger sähe man nicht.
fn umfang() -> f32 {
    core::f32::consts::TAU * RING.2 as f32 * kern::mass::display().faktor() * 4.0
}

/// So lange (1/100 s) kann die Uhr warten, bis sich etwas bewegt haben kann;
/// None: mit jedem Bild.
fn pause(z: &Zustand) -> Option<u32> {
    if z.klingeln_seit.is_some() || !crate::klangbild::Klangbild::an() {
        return Some(10);
    }
    match z.reiter {
        _ if z.rad.1 != 0 => None,
        // (Zehntel: im Takt, damit jedes gleich lang steht)
        3 if z.stoppuhr.seit_ns.is_some() => None,
        2 if als_ring(z) && z.timer.ende_ns.is_some() => {
            let schritt = z.timer.soll_s as f32 * 100.0 / umfang();
            (schritt > 3.0).then_some((schritt as u32 / 2).clamp(2, 10))
        }
        _ => Some(10),
    }
}

/// Z132: Ring mit dem Rest, darin die Zeit und wann der Timer endet. Neu
/// gezeichnet wird, was sich ändert: jede Sekunde die Zeit, dazwischen nur
/// das Ende des Rings (ohne Animationen auch das jede Sekunde).
fn ring_zeichnen(z: &mut Zustand, s: String, jetzt_ns: u64) {
    if z.weniger != z.timer.minute_geht(false, jetzt_ns) {
        // die letzte Minute beginnt: „−1 min“ geht nicht mehr
        return zeichnen(z);
    }
    let (cx, cy, r, dicke) = RING;
    let rest = z.timer.rest_ms(jetzt_ns);
    // (der Ring gilt für das nächste Bild, die Zeit für jetzt)
    let rest_ring = if kern::fenster::BEWEGUNG.load(Relaxed) { z.timer.rest_ms(sys::bild_zeit()) } else { rest.div_ceil(1000) * 1000 };
    let ganz = umfang();
    let laenge = (rest_ring as f32 / (z.timer.soll_s.max(1) as f32 * 1000.0) * ganz).ceil().min(ganz.ceil()) as u32;
    if s == z.gezeichnet && laenge == z.ring {
        return;
    }
    let teil = |laenge: u32| (laenge as f32 / ganz).min(1.0);
    let laeuft = z.timer.ende_ns.is_some();
    let unter = if laeuft {
        lokal_jetzt().map(|l| {
            let e = (l + rest.div_ceil(1000) as i64).rem_euclid(86_400);
            format!("{} {:02}:{:02}", kern::sprache::t("until", "bis"), e / 3600, e / 60 % 60)
        })
    } else {
        Some(kern::sprache::t("Paused", "Pause").to_string())
    };
    let f = ui::farben();
    let akzent = kern::thema::akzent();
    let rand = dicke / 2 + 2;
    let halb = r + rand;
    let malen = |l: Lage| {
        sys::malen(|m| {
            m.nur(l, |m| {
                ui::z_grund(m, l);
                let mitte = (cx as f32, cy as f32);
                m.bogen(mitte, r as f32, dicke as f32, (0.0, 1.0), f.fuellung.0, f.fuellung.1);
                // läuft im Uhrzeigersinn leer
                m.bogen(mitte, r as f32, dicke as f32, (1.0 - teil(laenge), 1.0), akzent, if laeuft { 256 } else { 130 });
                ui::z_mitte(m, cx - r, cy - if unter.is_some() { 6 } else { 0 }, 2 * r, Schrift::Riesig, &s, f.text);
                if let Some(u) = &unter {
                    ui::z_mitte(m, cx - r, cy + 24, 2 * r, Schrift::Klein, u, f.text2);
                }
            })
        });
    };
    sys::neuzeichnen(3);
    // das Ende vorher und jetzt; springt es, dann alles (zwischen weiter
    // entfernten Enden wölbt sich der Bogen über ihren Kasten hinaus)
    let enden = [z.ring, laenge].map(|l| ((1.0 - teil(l)) * core::f32::consts::TAU).sin_cos()).map(|(sin, cos)| (cx as f32 + r as f32 * sin, cy as f32 - r as f32 * cos));
    let von = (enden[0].0.min(enden[1].0).floor() as i32 - rand, enden[0].1.min(enden[1].1).floor() as i32 - rand);
    let bis = (enden[0].0.max(enden[1].0).ceil() as i32 + rand, enden[0].1.max(enden[1].1).ceil() as i32 + rand);
    let ende = (von.0, von.1, bis.0 - von.0, bis.1 - von.1);
    if z.gezeichnet.is_empty() || ende.2.max(ende.3) > 2 * rand + 16 {
        malen((cx - halb, cy - halb, 2 * halb, 2 * halb));
    } else {
        if laenge != z.ring {
            malen(ende);
        }
        if s != z.gezeichnet {
            malen((cx - r, cy - 32, 2 * r, 66));
        }
    }
    sys::neuzeichnen(2);
    if s != z.gezeichnet {
        anzeige_merken(&s);
        z.gezeichnet = s;
    }
    z.ring = laenge;
}

fn klingeln_zeichnen(z: &Zustand) {
    let f = ui::farben();
    let s = anzeige_text(z, 0);
    anzeige_merken(&s);
    let wecker_klingelt = KLINGELN.load(Relaxed) == 1;
    sys::malen(|m| {
        ui::z_schleier(m, (IW / 2 - 30, 14, 60, 60), 30, (kern::thema::akzent(), if f.dunkel { 90 } else { 40 }));
        ui::z_zeichen(m, IW / 2, 44, 24, if wecker_klingelt { Zeichen::Glocke } else { Zeichen::Uhr }, kern::thema::akzent_text());
        ui::z_mitte(m, 0, 112, IW, Schrift::Riesig, &s, f.text);
    });
    if wecker_klingelt {
        knopf(K_STOPP, Art::Gefahr, kern::sprache::t("Stop", "Stoppen"));
        knopf(K_SCHLUMMERN, Art::Normal, &format!("{} {SCHLUMMER_MIN} min", kern::sprache::t("Snooze", "Schlummern")));
    } else if !kern::thema::oldschool() {
        knopf(K_STOPP, Art::Gefahr, kern::sprache::t("Stop", "Stoppen"));
        knopf(K_T_NOCHMAL, Art::Normal, kern::sprache::t("Repeat", "Nochmal"));
    } else {
        // Timer: nur stoppen, der Knopf über beide Plätze
        let (a, b) = (knopf_lage(K_STOPP), knopf_lage(K_SCHLUMMERN));
        ui::knopf(K_STOPP, (a.0, a.1, b.0 + b.2 - a.0, a.3), Art::Gefahr, kern::sprache::t("Stop", "Stoppen"));
    }
}

/// Eigenes Fenster nach vorn (Wecker klingelt, Fenster liegt hinten).
fn nach_vorn() {
    let pid = kern::eigene_pid();
    if let Some(f) = sys::fenster_liste().iter().find(|f| Some(f.pid) == pid) {
        sys::system(3, f.slot as u32);
    }
}

/// Eigenes Fenster in die Leiste legen; false, wenn es da schon ist.
fn im_hintergrund() -> bool {
    let Some(pid) = kern::eigene_pid() else { return false };
    let offen = sys::fenster_liste().iter().any(|f| f.pid == pid && !f.minimiert);
    offen && sys::minimieren(1, pid) == 0
}

/// Den Wecker auf Minute `m` des Tages stellen; ein Schlummern endet damit.
fn wecker_stellen(m: u32, an: bool) {
    SCHLUMMER.store(0, Relaxed);
    if !konfig::wecker_setzen(m, an) {
        sys::debug_text("Uhr: Wecker nicht gespeichert");
    }
    // beim Durchstellen über die aktuelle Uhrzeit nicht sofort klingeln
    if let Some(l) = lokal_jetzt() {
        WECKER_MINUTE.store(l.div_euclid(60) as u32, Relaxed);
    }
    let (m, an) = wecker();
    sys::debug_text(&format!("Uhr: Wecker {:02}:{:02} {}", m / 60, m % 60, if an { "an" } else { "aus" }));
}

/// Stunde (Spalte 0) oder Minute um `n` weiter. Wer stellt, will geweckt
/// werden: Der Wecker ist danach an.
fn wecker_drehen(z: &mut Zustand, spalte: usize, n: i32) {
    let (m, an) = wecker();
    let m = m as i32;
    let neu = if spalte == 0 { (m + n * 60).rem_euclid(24 * 60) } else { m / 60 * 60 + (m % 60 + n).rem_euclid(60) };
    let ganz = !an || SCHLUMMER.load(Relaxed) != 0;
    wecker_stellen(neu as u32, true);
    if ganz {
        zeichnen(z);
    }
}

fn timer_drehen(z: &mut Zustand, sekunden: i32) {
    // (bei null ist „Start“ blass)
    let gewaehlt = |s: u32| s == 0 || T_WAHL.iter().any(|m| m * 60 == s);
    let vorher = gewaehlt(z.timer.soll_s);
    z.timer.stellen(sekunden);
    if vorher || gewaehlt(z.timer.soll_s) {
        // die Schnellwahl zeigt, was eingestellt ist
        zeichnen(z);
    }
}

/// Stehen auf dem Reiter Ziffern, die sich stellen lassen?
fn stellbar(z: &Zustand) -> bool {
    !kern::thema::oldschool() && z.klingeln_seit.is_none() && (z.reiter == 1 || z.reiter == 2 && !als_ring(z) && z.timer.ende_ns.is_none())
}

/// Die Ziffern der `spalte` drehen sich mit dem Finger wie ein Rad.
fn drehen(z: &mut Zustand, spalte: usize, weg: i32) {
    let px = if z.rad.0 == spalte { z.rad.1 } else { 0 } + weg;
    let n = (px + RAD / 2).div_euclid(RAD);
    z.rad = (spalte, px - n * RAD);
    match (n, z.reiter) {
        (0, _) => {}
        (_, 1) => wecker_drehen(z, spalte, n),
        _ => timer_drehen(z, n * if spalte == 0 { 60 } else { 10 }),
    }
}

/// So weit (Punkte) wischt der Finger für eine Zahl.
const RAD: i32 = 26;

/// Reiter, den die Suche meinte, plus 1 (0 = keiner).
static WUNSCH: AtomicU8 = AtomicU8::new(0);

/// Gesucht war `q`: „Timer“ öffnet die Uhr gleich beim Timer.
pub(crate) fn gesucht(q: &str) {
    const WORTE: [&str; 3] = ["wecker alarm", "timer countdown", "stoppuhr stopwatch"];
    let q = q.trim().to_lowercase();
    let i = WORTE.iter().position(|w| q.len() > 2 && w.split(' ').any(|w| w.starts_with(&q)));
    WUNSCH.store(i.map_or(0, |i| i as u8 + 2), Relaxed);
}

/// Programm „uhr“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    sys::maske(0x27);
    let mut z = Zustand { reiter: 0, timer: Timer::default(), stoppuhr: Stoppuhr::default(), klingeln_seit: None, letzter_ton: 0, gezeichnet: String::new(), ring: 0, weniger: false, rad: (0, 0) };
    z.timer.stellen(5 * 60);
    let arg = kern::argumente();
    if let Some((ende, dauer)) = arg.trim().strip_prefix(WEITER).and_then(|a| a.split_once(' ')) {
        let rest = ende.parse::<i64>().unwrap_or(0) - kern::zeit::unix();
        z.reiter = 2;
        z.timer.soll_s = dauer.parse().unwrap_or(0);
        z.timer.ende_ns = Some(sys::zeit_ns() + rest.max(0) as u64 * 1_000_000_000);
        if rest > 0 {
            zeichnen(&mut z);
            im_hintergrund();
        }
    }
    loop {
        let e = pause(&z).map_or_else(sys::warte_bild, sys::warte_ereignis_max);
        let jetzt = sys::zeit_ns();
        let wunsch = WUNSCH.swap(0, Relaxed);
        if wunsch != 0 && z.klingeln_seit.is_none() {
            z.reiter = wunsch as u32 - 1;
            if e != 1 {
                zeichnen(&mut z);
            }
        }
        match e {
            1 => zeichnen(&mut z),
            3 => {
                let k = sys::knopf_id();
                let (id, lang) = (k >> 8, k & 2 != 0);
                match id {
                    1 => {
                        // Schliessen beendet auch das Klingeln
                        VON_SELBST.store(0, Relaxed);
                        let klingelt = KLINGELN.swap(0, Relaxed) != 0;
                        // Timer und Stoppuhr laufen weiter wie der Wecker
                        // (auch angehalten): Das Fenster geht nur in die
                        // Leiste (von dort geschlossen, enden sie)
                        let offen = z.timer.begonnen() || z.stoppuhr.seit_ns.is_some() || z.stoppuhr.bisher_ns > 0;
                        if !offen || !im_hintergrund() {
                            return;
                        }
                        if klingelt {
                            z.klingeln_seit = None;
                            zeichnen(&mut z);
                        }
                        continue;
                    }
                    2..=5 => {
                        ui::reiter_gleiten(K_REITER, REITER, &reiternamen(), z.reiter as usize, (id - K_REITER) as usize);
                        z.reiter = id - K_REITER;
                        zeichnen(&mut z);
                    }
                    K_STOPP => {
                        sys::debug_text("Uhr: Stopp");
                        VON_SELBST.store(0, Relaxed);
                        KLINGELN.store(0, Relaxed);
                        z.klingeln_seit = None;
                        zeichnen(&mut z);
                    }
                    K_SCHLUMMERN => {
                        let ok = schlummern();
                        sys::debug_text(&format!("Uhr: Schlummern ({ok})"));
                        if !ok {
                            KLINGELN.store(0, Relaxed);
                        }
                        z.klingeln_seit = None;
                        zeichnen(&mut z);
                    }
                    50..=56 => {
                        let tage = konfig::WECKER_TAGE.load(Relaxed) ^ 1 << (id - K_TAG);
                        if !konfig::wecker_tage_setzen(tage) {
                            sys::debug_text("Uhr: Wecker nicht gespeichert");
                        }
                        // wie beim Stellen: in dieser Minute klingelt er nicht
                        if let Some(l) = lokal_jetzt() {
                            WECKER_MINUTE.store(l.div_euclid(60) as u32, Relaxed);
                        }
                        zeichnen(&mut z);
                    }
                    K_STUNDE_PLUS | K_STUNDE_MINUS | K_MINUTE_PLUS | K_MINUTE_MINUS | K_WECKER_AN | K_WECKER_SCHALTER => {
                        match id {
                            K_STUNDE_PLUS => wecker_drehen(&mut z, 0, 1),
                            K_STUNDE_MINUS => wecker_drehen(&mut z, 0, -1),
                            // (lang gedrückt: zehn auf einmal)
                            K_MINUTE_PLUS => wecker_drehen(&mut z, 1, if lang { 10 } else { 1 }),
                            K_MINUTE_MINUS => wecker_drehen(&mut z, 1, if lang { -10 } else { -1 }),
                            _ => {
                                // Schlummert er, geht auch das aus
                                let (m, an) = wecker();
                                let an = !(SCHLUMMER.load(Relaxed) != 0 || an);
                                let (x, y, w, h) = knopf_lage(id);
                                ui::schalter_gleiten((x, y, if id == K_WECKER_AN { w } else { (w + 50) / 2 }, h), an);
                                wecker_stellen(m, an);
                                zeichnen(&mut z);
                            }
                        }
                        anzeige_zeichnen(&mut z, jetzt);
                    }
                    K_T_WAHL..=45 => {
                        z.timer = Timer::default();
                        z.timer.stellen(T_WAHL[(id - K_T_WAHL) as usize] as i32 * 60);
                        sys::debug_text(&format!("Uhr: Timer {} gewählt", z.timer.text(jetzt)));
                        zeichnen(&mut z);
                    }
                    K_T_PLUS | K_T_MINUS => {
                        z.timer.minute(id == K_T_PLUS, jetzt);
                        zeichnen(&mut z);
                    }
                    K_T_NOCHMAL => {
                        KLINGELN.store(0, Relaxed);
                        z.klingeln_seit = None;
                        z.timer.ende_ns = Some(jetzt + z.timer.rest_ms * 1_000_000);
                        sys::debug_text(&format!("Uhr: Timer nochmal ({})", z.timer.text(jetzt)));
                        zeichnen(&mut z);
                    }
                    K_T_MIN_PLUS | K_T_MIN_MINUS | K_T_SEK_PLUS | K_T_SEK_MINUS => {
                        timer_drehen(&mut z, match id {
                            K_T_MIN_PLUS => 60,
                            K_T_MIN_MINUS => -60,
                            K_T_SEK_PLUS => 10,
                            _ => -10,
                        });
                        anzeige_zeichnen(&mut z, jetzt);
                    }
                    K_T_START => {
                        match z.timer.ende_ns {
                            Some(_) => {
                                z.timer.rest_ms = z.timer.rest_ms(jetzt);
                                z.timer.ende_ns = None;
                                sys::debug_text(&format!("Uhr: Timer Pause bei {}", z.timer.text(jetzt)));
                            }
                            None if z.timer.rest_ms > 0 => {
                                z.timer.ende_ns = Some(jetzt + z.timer.rest_ms * 1_000_000);
                                sys::debug_text(&format!("Uhr: Timer läuft ({})", z.timer.text(jetzt)));
                            }
                            None => {}
                        }
                        zeichnen(&mut z);
                    }
                    K_S_START | K_S_RUNDE => {
                        if id == K_S_START {
                            z.stoppuhr.start_stopp(jetzt);
                        } else {
                            z.stoppuhr.runde_zurueck(jetzt);
                        }
                        sys::debug_text(&format!("Uhr: Stoppuhr {} ({} Runden)", stoppuhr_text(z.stoppuhr.stand_ns(jetzt)), z.stoppuhr.runden.len()));
                        zeichnen(&mut z);
                    }
                    K_T_ZURUECK => {
                        z.timer.ende_ns = None;
                        z.timer.rest_ms = u64::from(z.timer.soll_s) * 1000;
                        zeichnen(&mut z);
                    }
                    _ => {}
                }
            }
            6 => {
                let weg = sys::rollen().1;
                if stellbar(&z) {
                    drehen(&mut z, usize::from(sys::wisch_x() > IW / 2), weg);
                } else if z.reiter == 3 && z.klingeln_seit.is_none() {
                    let u = &mut z.stoppuhr;
                    let vorher = u.lauf / RUNDE_H;
                    u.lauf = (u.lauf + weg).clamp(0, (u.runden.len().div_ceil(3) as i32 - 2).max(0) * RUNDE_H);
                    if u.lauf / RUNDE_H != vorher {
                        sys::neuzeichnen(3);
                        ui::grund((0, 189, IW, 2 * RUNDE_H + 4));
                        runden_zeichnen(u);
                        sys::neuzeichnen(2);
                    }
                }
            }
            // losgelassen: die Ziffern rasten ein
            _ => z.rad.1 = z.rad.1 * 6 / 10,
        }
        // Timer abgelaufen (klingelt gerade der Wecker, danach: Sonst stünde
        // noch der Wecker da, „Schlummern“ gälte aber dem Timer)
        if z.timer.ende_ns.is_some_and(|e| jetzt >= e) && z.klingeln_seit.is_none() && KLINGELN.compare_exchange(0, 2, Relaxed, Relaxed).is_ok() {
            z.timer.ende_ns = None;
            z.timer.rest_ms = u64::from(z.timer.soll_s) * 1000;
            sys::debug_text("Uhr: Timer abgelaufen");
        }
        TIMER_REST.store(z.timer.rest_ms(jetzt).div_ceil(1000) as u32, Relaxed);
        TIMER_SOLL.store(z.timer.soll_s, Relaxed);
        TIMER_LAEUFT.store(z.timer.ende_ns.is_some(), Relaxed);
        // Klingeln beginnt (Timer oder Wecker aus der Taskleiste)
        let k = KLINGELN.load(Relaxed);
        // Z172: auf dem Sperrbild gestoppt oder verschoben: hier auch still
        if k == 0 && z.klingeln_seit.take().is_some() {
            VON_SELBST.store(0, Relaxed);
            zeichnen(&mut z);
        }
        if k != 0 && z.klingeln_seit.is_none() {
            z.klingeln_seit = Some(jetzt);
            z.letzter_ton = 0;
            z.reiter = if k == 1 { 1 } else { 2 };
            nach_vorn();
            zeichnen(&mut z);
        }
        if let Some(seit) = z.klingeln_seit {
            if jetzt.saturating_sub(seit) > u64::from(KLINGELDAUER.load(Relaxed)) * 1_000_000_000 {
                ausgeklingelt();
                z.klingeln_seit = None;
                zeichnen(&mut z);
            } else if z.letzter_ton == 0 || jetzt.saturating_sub(z.letzter_ton) >= crate::toene::abstand_ns() {
                z.letzter_ton = jetzt.max(1);
                konfig::SIGNAL.fetch_add(1, Relaxed);
            }
        } else {
            anzeige_zeichnen(&mut z, jetzt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schlummern_zur_rechten_zeit() {
        assert_eq!(schlummer_faellig(0, 1000), (false, false));
        assert_eq!(schlummer_faellig(1010, 1000), (false, false));
        assert_eq!(schlummer_faellig(1010, 1010), (true, true));
        // Gerät war kurz aus: noch klingeln; lange aus: nicht mehr
        assert_eq!(schlummer_faellig(1010, 1040), (true, true));
        assert_eq!(schlummer_faellig(1010, 1041), (false, true));
        // Uhr zurückgestellt: verfällt
        assert_eq!(schlummer_faellig(1010, 100), (false, true));
    }

    /// Z133: der nächste Tag, an dem er klingelt.
    #[test]
    fn wecker_nach_wochentagen() {
        // Mittwoch, 23.12.2026, 08:00
        let jetzt = kern::zeit::tage_aus_datum(2026, 12, 23) * 1440 + 8 * 60;
        let in_tagen = |minute: u32, tage: u8| naechstes(jetzt, minute, tage).map(|m| m.div_euclid(1440) - jetzt.div_euclid(1440));
        assert_eq!((in_tagen(9 * 60, 127), in_tagen(7 * 60, 127)), (Some(0), Some(1)));
        assert_eq!((in_tagen(9 * 60, 0), in_tagen(8 * 60, 0)), (Some(0), Some(1)), "einmal");
        // nur mittwochs: heute oder in einer Woche; montags; Mo–Fr
        assert_eq!((in_tagen(9 * 60, 1 << 2), in_tagen(7 * 60, 1 << 2)), (Some(0), Some(7)));
        assert_eq!((in_tagen(7 * 60, 1), in_tagen(7 * 60, 31), in_tagen(7 * 60, 96)), (Some(5), Some(1), Some(3)));
        assert_eq!(tag_text(jetzt, jetzt + 5 * 1440), "Mon");
        assert_eq!([tage_text(127), tage_text(31), tage_text(96), tage_text(0), tage_text(0b10101)], ["", "Mon–Fri", "Sat, Sun", "once", "Mon, Wed, Fri"]);
    }

    #[test]
    fn timer_stellen_und_anzeigen() {
        let mut t = Timer::default();
        t.stellen(5 * 60);
        assert_eq!(t.text(0), "05:00");
        t.stellen(-60);
        t.stellen(10);
        assert_eq!(t.text(0), "04:10");
        t.stellen(-1000);
        assert_eq!(t.text(0), "00:00");
        t.stellen(10);
        // läuft: 10 s ab 0 → nach 0,5 s zeigt er aufgerundet 10, nach 9,2 s 1
        t.ende_ns = Some(10_000_000_000);
        assert_eq!(t.text(500_000_000), "00:10");
        assert_eq!(t.text(9_200_000_000), "00:01");
        assert_eq!(t.text(11_000_000_000), "00:00");
        // während er läuft, lässt er sich nicht verstellen
        t.stellen(60);
        assert_eq!(t.soll_s, 10);
        // angehalten bei 03:20 von 05:00: +1 min → 04:20 (Dauer 06:00)
        let mut t = Timer::default();
        t.stellen(5 * 60);
        t.rest_ms = 200_000;
        t.stellen(60);
        assert_eq!((t.text(0), t.soll_s), ("04:20".to_string(), 360));
        t.stellen(-10);
        assert_eq!(t.text(0), "04:10");
        // fällt der Rest auf 0: neu mit der ganzen Dauer
        t.stellen(-5 * 60);
        assert_eq!((t.text(0), t.soll_s), ("00:50".to_string(), 50));
        let mut t = Timer::default();
        t.stellen(60);
        t.rest_ms = 5_000;
        t.stellen(-10);
        assert_eq!(t.text(0), "00:50", "Rest unter 0 → ganze Dauer");
    }

    /// Z132: eine Minute mehr oder weniger, während er läuft oder steht.
    #[test]
    fn timer_minute_mehr_oder_weniger() {
        let s = 1_000_000_000u64;
        let mut t = Timer::default();
        t.stellen(120);
        assert!(!t.begonnen());
        t.ende_ns = Some(120 * s);
        assert!(t.begonnen());
        t.minute(true, 10 * s);
        assert_eq!((t.text(10 * s), t.soll_s), ("02:50".to_string(), 180));
        t.minute(false, 10 * s);
        t.minute(false, 10 * s);
        assert_eq!((t.text(10 * s), t.soll_s), ("00:50".to_string(), 60));
        t.minute(false, 10 * s);
        assert_eq!(t.text(10 * s), "00:50", "weniger als eine Minute übrig: geht nicht");
        // angehalten
        t.rest_ms = t.rest_ms(10 * s);
        t.ende_ns = None;
        t.minute(true, 0);
        assert_eq!((t.text(0), t.soll_s, t.begonnen()), ("01:50".to_string(), 120, true));
        // Grenze der Anzeige: 99:59
        t.stellen(97 * 60);
        t.minute(true, 0);
        assert_eq!(t.soll_s, 99 * 60);
    }

    #[test]
    fn stoppuhr_runden_und_pause() {
        let s = 1_000_000_000u64;
        let mut u = Stoppuhr::default();
        assert_eq!(stoppuhr_text(u.stand_ns(5 * s)), "00:00.0");
        u.start_stopp(10 * s);
        assert_eq!(stoppuhr_text(u.stand_ns(10 * s + 1_250_000_000)), "00:01.2");
        u.runde_zurueck(13 * s);
        u.runde_zurueck(20 * s);
        assert_eq!(u.runden, [3 * s, 10 * s]);
        // anhalten, 100 s Pause zählen nicht, weiter
        u.start_stopp(20 * s);
        assert_eq!(u.stand_ns(120 * s), 10 * s);
        u.start_stopp(120 * s);
        assert_eq!(stoppuhr_text(u.stand_ns(185 * s + 900_000_000)), "01:15.9");
        // angehalten: „Zurück“ setzt alles auf null
        u.start_stopp(130 * s);
        u.runde_zurueck(131 * s);
        assert_eq!((u.stand_ns(200 * s), u.runden.len()), (0, 0));
        // höchstens 99 Runden
        u.start_stopp(300 * s);
        for i in 0..120 {
            u.runde_zurueck(300 * s + i * s);
        }
        assert_eq!(u.runden.len(), RUNDEN_MAX);
        assert!(format!("{}. {}", RUNDEN_MAX, stoppuhr_text(u.runden[RUNDEN_MAX - 1])).chars().count() * 8 < 96);
    }
}
