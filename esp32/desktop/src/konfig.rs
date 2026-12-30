//! Einstellungen des Systems in `/sys/settings/esp32os.ini` (bleiben nach dem
//! Neustart erhalten): Sprache und Tastaturlayout (Auftrag 12.1),
//! Helligkeit, Lautstärke, Touchpad-Modus, Hintergrund (P3) und die zuletzt
//! bekannte Uhrzeit (Rückfall, wenn die Uhr nach dem Ausschalten bei 1970
//! steht). Gelesen beim Start, geschrieben beim Ändern.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use kern::sprache::{self, Sprache};
use kolibri::libini;
use std::sync::Mutex;

pub const DATEI: &str = "/sys/settings/esp32os.ini";
const ORDNER: &str = "/sys/settings";
const SEKTION: &str = "system";

/// Helligkeit 1..=10 (Anzeigeschleife liest sie über `Spiel::helligkeit`).
pub static HELLIGKEIT: AtomicU8 = AtomicU8::new(8);
/// Bildschirm um 180° gedreht (Y10; Anzeigeschleife liest es über
/// `Spiel::gedreht`, Touch folgt dort).
pub static GEDREHT: AtomicBool = AtomicBool::new(false);
/// Freien PSRAM in der Taskleiste anzeigen.
pub static TASKLEISTE_SPEICHER: AtomicBool = AtomicBool::new(false);
/// Browser-Zustand für den aktuellen und den nächsten Start.
pub static BROWSER_AKTIV: AtomicBool = AtomicBool::new(true);
pub static BROWSER_NAECHSTER_START: AtomicBool = AtomicBool::new(true);
/// Lautstärke 0..=10 (Desktop schickt sie an den Synth).
pub static LAUTSTAERKE: AtomicU8 = AtomicU8::new(6);
/// Probeton nach dem Ändern der Lautstärke.
pub static TON_PROBE: AtomicBool = AtomicBool::new(false);
/// Angeforderte Signaltöne der Uhr (Wecker/Timer, A3); der Desktop schickt
/// sie an den Synth.
pub static SIGNAL: AtomicU32 = AtomicU32::new(0);
/// Wecker (A3): Minute des Tages (0..1440), Bit 16 = an. Standard 07:00 aus.
pub static WECKER: AtomicU32 = AtomicU32::new(7 * 60);
/// Z133: Tage, an denen der Wecker klingelt (Bit 0 = Montag); 0 = einmal,
/// danach geht er aus.
pub static WECKER_TAGE: AtomicU8 = AtomicU8::new(127);
/// Sekunden ohne Eingabe bis Bildschirm aus (0 = nie).
pub static BILDSCHIRM_AUS: AtomicU32 = AtomicU32::new(120);
/// Sekunden nach „Bildschirm aus“ bis zum Ruhezustand (0 = nie).
pub static RUHE_NACH: AtomicU32 = AtomicU32::new(300);
/// Ruhezustand sofort (Startmenü).
pub static RUHE_JETZT: AtomicBool = AtomicBool::new(false);

/// Entwicklung: ein Autopilot spielt Berührungen ein (Desktop::autopilot).
/// Dann startet kein Spiel – ein Tipp, der wegen eines fehlenden Fensters
/// auf ein Desktop-Symbol fällt, würde den Messlauf in ein Spiel umleiten
/// (Dauertest M4: Pudding-Panik).
pub static AUTOPILOT_AKTIV: AtomicBool = AtomicBool::new(false);
/// Extremtest: Autopilot-Zeit in ms (die Firmware merkt sie sich beim
/// Wechsel in ein Spiel, danach geht es dort weiter).
pub static AUTOPILOT_MS: AtomicU32 = AtomicU32::new(0);
/// Extremtest: Bildschirmfoto gewünscht (`!foto n` → n + 1; 0 = keins).
pub static FOTO_WUNSCH: AtomicU32 = AtomicU32::new(0);
/// H2: zählt mit, wenn sich ein Finger des Autopiloten bewegt (wie eine neue
/// Meldung des Touch-Chips).
pub static AP_BEWEGT: AtomicU32 = AtomicU32::new(0);
/// H2: Name des Ablaufs, der ab jetzt gemessen wird (`!mess name`); die
/// Firmware meldet dabei den vorigen ins Log (`MESSUNG …`).
pub static MESS_WUNSCH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// `!speicher`: Die Firmware schreibt den Speicherstand ins Protokoll.
pub static SPEICHER_WUNSCH: AtomicBool = AtomicBool::new(false);
/// Y10, Autopilot `!panel x y`: Tipp in Panel-Koordinaten (Bit 31 = neu,
/// x in Bit 16..30, y in Bit 0..15); die Firmware nimmt ihn ab und rechnet
/// ihn wie eine echte Berührung mit der Drehung ins Raster um.
pub static PANEL_TIPP: AtomicU32 = AtomicU32::new(0);
/// Extremtest: Spielstarts unter Autopilot erlaubt (der Ablauf hat
/// Wiederaufsetzpunkte für die Rückkehr aus Doom/Quake).
pub static AUTOPILOT_SPIELE: AtomicBool = AtomicBool::new(false);

/// Auswahl „Bildschirm aus nach“ (Sekunden, 0 = nie).
pub const AUS_WAHL: [u32; 6] = [30, 60, 120, 300, 600, 0];
/// Z67: Auswahl „Sperren nach“ (Sekunden; 0 = Sperrbildschirm aus).
pub const SPERREN_WAHL: [u32; 6] = [0, 60, 180, 300, 600, 1800];
/// Auswahl „Ruhezustand nach“ (Sekunden nach dem Abschalten, 0 = nie).
pub const RUHE_WAHL: [u32; 5] = [60, 300, 900, 1800, 0];

/// Touchpad-Modus beim Laden nicht einschalten (Autopilot-Läufe tippen
/// direkt; die gespeicherte Einstellung bleibt).
pub static TOUCHPAD_GESPERRT: AtomicBool = AtomicBool::new(false);

/// Akkustand in Prozent von der Firmware; 255 = nicht messbar.
pub static AKKU: AtomicU8 = AtomicU8::new(255);

/// Hintergrund des Desktops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hintergrund {
    /// Senkrechter Verlauf aus [`VERLAEUFE`].
    Verlauf(usize),
    /// Bilddatei (KolibriOS-Pfad), auf den Bildschirm skaliert.
    Bild(String),
    /// Mitgeliefertes Bild aus `shell::MOTIVE` (Z81), hell und dunkel.
    Motiv(usize),
}

/// Design der Oberfläche (Z81): fest oder nach der Uhrzeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Design {
    Hell = 0,
    Dunkel = 1,
    /// abends und nachts dunkel
    Auto = 2,
}

static DESIGN: AtomicU8 = AtomicU8::new(0);

/// Dunkel von 19 bis 7 Uhr (Design „Automatisch“).
pub const NACHT: (u32, u32) = (19, 7);

pub fn design() -> Design {
    match DESIGN.load(Ordering::Relaxed) {
        0 => Design::Hell,
        1 => Design::Dunkel,
        _ => Design::Auto,
    }
}

/// Soll das Design jetzt dunkel sein?
pub fn dunkel_soll() -> bool {
    match design() {
        Design::Hell => false,
        Design::Dunkel => true,
        Design::Auto => {
            let t = kern::zeit::unix();
            if (t as u32) < VORERST.load(Ordering::Relaxed) {
                return VORERST_DUNKEL.load(Ordering::Relaxed);
            }
            let stunde = (kern::zeit::lokal(t).rem_euclid(86_400) / 3600) as u32;
            t >= UHR_GUELTIG_AB && (stunde >= NACHT.0 || stunde < NACHT.1)
        }
    }
}

/// „Automatisch“, von Hand umgeschaltet: gilt bis zum nächsten Wechsel am
/// Morgen oder Abend (Unix-Sekunden).
static VORERST: AtomicU32 = AtomicU32::new(0);
static VORERST_DUNKEL: AtomicBool = AtomicBool::new(false);

/// Hell ↔ dunkel (Schnelleinstellungen). „Automatisch“ bleibt eingestellt.
pub fn design_umschalten() {
    let (dunkel, t) = (!dunkel_soll(), kern::zeit::unix());
    if design() != Design::Auto || t < UHR_GUELTIG_AB {
        design_setzen(if dunkel { Design::Dunkel } else { Design::Hell });
        return;
    }
    let s = kern::zeit::lokal(t).rem_euclid(86_400);
    let bis = |h: u32| (i64::from(h) * 3600 - s - 1).rem_euclid(86_400) + 1;
    kern::sys::vorhang(false);
    VORERST_DUNKEL.store(dunkel, Ordering::Relaxed);
    VORERST.store((t + bis(NACHT.0).min(bis(NACHT.1))) as u32, Ordering::Relaxed);
    crate::shell::aussehen_anwenden();
}

/// Design einstellen und anwenden.
pub fn design_setzen(d: Design) -> bool {
    kern::sys::vorhang(false);
    VORERST.store(0, Ordering::Relaxed);
    DESIGN.store(d as u8, Ordering::Relaxed);
    let ok = speichern("dark", &(d as u8).to_string());
    crate::shell::aussehen_anwenden();
    ok
}

/// Symbolsatz der neuen Stile (`symbole::GLAS_AKZENT`).
const GLAS_AKZENT: u8 = 5;

/// Hintergrund, solange keiner gewählt ist: im Stil „KolibriOS“ der blaue
/// Verlauf, sonst das erste Bild.
fn hintergrund_vorgabe() -> Hintergrund {
    if kern::thema::oldschool() { Hintergrund::Verlauf(0) } else { Hintergrund::Motiv(0) }
}

/// Wert von `wallpaper` in der ini.
fn hintergrund_wert(h: &Hintergrund) -> String {
    match h {
        Hintergrund::Verlauf(i) => i.to_string(),
        Hintergrund::Bild(p) => p.clone(),
        Hintergrund::Motiv(i) => format!("m{i}"),
    }
}

fn hintergrund_aus(w: String) -> Hintergrund {
    if w.starts_with('/') {
        Hintergrund::Bild(w)
    } else if let Some(m) = w.strip_prefix('m') {
        Hintergrund::Motiv(m.trim().parse::<usize>().unwrap_or(0).min(crate::shell::MOTIVE.len() - 1))
    } else {
        Hintergrund::Verlauf(w.trim().parse::<usize>().unwrap_or(0).min(VERLAEUFE.len() - 1))
    }
}

/// Symbole, solange keine gewählt sind.
fn symbole_vorgabe() -> u8 {
    if kern::thema::oldschool() { crate::symbole::KLASSISCH } else { GLAS_AKZENT }
}

/// Z81: Stil (`thema::GLAS`, `SCHLICHT`, `OLDSCHOOL`). Zum KolibriOS-Aussehen
/// gehören der blaue Verlauf und die klassischen Symbole, zu den übrigen das
/// erste Bild und die Glas-Symbole. Beides lässt sich frei wählen; die Wahl
/// merkt sich jede Seite für sich (`wallpaper_0`, `icons_0` bzw. `…_1`), wer
/// hin- und zurückschaltet, verliert nichts.
pub fn stil_setzen(s: u8) -> bool {
    let s = s.min(kern::thema::OLDSCHOOL);
    if s != kern::thema::OLDSCHOOL {
        // vor dem Vorhang, der selbst ein ganzes Bild belegt
        kern::glatt::laden();
    }
    kern::sys::vorhang(true);
    let seite = |s: u8| u8::from(s != kern::thema::OLDSCHOOL);
    let (hg, art) = (hintergrund(), crate::symbole::ART.load(Ordering::Relaxed));
    let vorher = kern::thema::STIL.swap(s, Ordering::Relaxed);
    let mut ok = speichern("style", &s.to_string());
    if seite(vorher) != seite(s) {
        let (von, nach) = (seite(vorher), seite(s));
        ok &= speichern(&format!("wallpaper_{von}"), &hintergrund_wert(&hg))
            && speichern(&format!("icons_{von}"), &art.to_string());
        let neu = match lesen(&format!("wallpaper_{nach}")) {
            Some(w) => hintergrund_aus(w),
            // ein eigenes Bild bleibt beim ersten Wechsel
            None if matches!(hg, Hintergrund::Bild(_)) => hg,
            None => hintergrund_vorgabe(),
        };
        ok &= hintergrund_merken(neu);
        let art = zahl(&format!("icons_{nach}"))
            .map_or(symbole_vorgabe(), |v| v.clamp(0, crate::symbole::NAMEN.len() as i64 - 1) as u8);
        crate::symbole::ART.store(art, Ordering::Relaxed);
        ok &= speichern("icons", &art.to_string());
    }
    crate::shell::aussehen_anwenden();
    ok
}

/// Z81: Klarheit des Glases (0 klar, 1 mittel, 2 matt).
pub fn klarheit_setzen(k: u8) -> bool {
    kern::sys::vorhang(false);
    kern::thema::KLARHEIT.store(k.min(2), Ordering::Relaxed);
    let ok = speichern("glass", &k.to_string());
    crate::shell::aussehen_anwenden();
    ok
}

/// Z81: Neue Fenster blenden ein (`kern::fenster::BEWEGUNG`).
pub fn bewegung_setzen(an: bool) -> bool {
    kern::fenster::BEWEGUNG.store(an, Ordering::Relaxed);
    speichern("motion", if an { "1" } else { "0" })
}

/// Z85: Glas-Insel in der Taskleiste.
pub fn insel_setzen(an: bool) -> bool {
    crate::insel::AN.store(an, Ordering::Relaxed);
    speichern("island", if an { "1" } else { "0" })
}

/// Z161: freier Arbeitsspeicher in der Taskleiste.
pub fn leiste_speicher_setzen(an: bool) -> bool {
    crate::leiste::SPEICHER.store(an, Ordering::Relaxed);
    speichern("taskbar_memory", if an { "1" } else { "0" })
}

/// Z81: Akzentfarbe (Index in `thema::AKZENTE`); eins dahinter =
/// automatisch, passend zum Hintergrund (Z94).
pub fn akzent_setzen(i: u8) -> bool {
    let auto = usize::from(i) >= kern::thema::AKZENTE.len();
    kern::sys::vorhang(false);
    crate::akzent::WAHL.store(if auto { crate::akzent::AUTO } else { crate::akzent::FEST }, Ordering::Relaxed);
    if auto {
        crate::akzent::nachfuehren();
    } else {
        kern::thema::AKZENT.store(i, Ordering::Relaxed);
    }
    let ok = speichern("accent", &if auto { "auto".to_string() } else { i.to_string() });
    crate::shell::aussehen_anwenden();
    ok
}

/// Z81: Darstellung der Programmsymbole (`symbole::NAMEN`).
pub fn symbole_setzen(a: u8) -> bool {
    kern::sys::vorhang(false);
    crate::symbole::ART.store(a.min(crate::symbole::NAMEN.len() as u8 - 1), Ordering::Relaxed);
    let ok = speichern("icons", &a.to_string());
    crate::shell::aussehen_anwenden();
    ok
}

/// Verläufe: (englisch, deutsch, oben, unten).
pub const VERLAEUFE: [(&str, &str, u32, u32); 4] = [
    ("Blue", "Blau", 0x3A6EA5, 0x12304F),
    ("Green", "Grün", 0x3F8F5A, 0x123F25),
    ("Grey", "Grau", 0x707A84, 0x2A3038),
    ("Purple", "Violett", 0x7A4FA0, 0x2A1640),
];

/// Liegt im System-Heap (überlebt das Programm, das ihn setzt).
static HINTERGRUND: Mutex<Option<Hintergrund>> = Mutex::new(None);

/// 2020-01-01: davor gilt die Uhr als nicht gestellt.
pub const UHR_GUELTIG_AB: i64 = 1_577_836_800;

/// Z115: Geänderte Werte, die schon gelten, aber noch nicht in der Datei
/// stehen. Ein Speichern dauert am Gerät gegen eine Sekunde (Journal,
/// Gegenlesen, Flash): Jeder Schalter wartete darauf, ein Stilwechsel sechsmal
/// (7 s). Jetzt schreibt der Schreibtisch sie gesammelt, wenn es kurz ruhig ist.
static WARTEND: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// Zeit der letzten und der ältesten wartenden Änderung (Hundertstel).
static WARTEND_T: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// Nur einer schreibt; sonst könnte ein älterer Wert den neueren ersetzen.
static SCHREIBT: Mutex<()> = Mutex::new(());
/// Der Faden dazu läuft.
static FADEN_LAEUFT: AtomicBool = AtomicBool::new(false);
/// Das letzte Schreiben ging nicht (Hinweis nur einmal).
static GESCHEITERT: AtomicBool = AtomicBool::new(false);

/// So lange muss es ruhig sein; spätestens dann wird geschrieben (Hundertstel).
const RUHIG: u32 = 120;
const SPAETESTENS: u32 = 800;

fn wartend<R>(f: impl FnOnce(&mut Vec<(String, String)>) -> R) -> R {
    kern::kern_abschnitt(|| f(&mut WARTEND.lock().unwrap_or_else(|e| e.into_inner())))
}

/// Ist es Zeit zu schreiben?
fn faellig() -> bool {
    let jetzt = kern::sys::zeitzaehler();
    let seit = |i: usize| jetzt.wrapping_sub(WARTEND_T[i].load(Ordering::Relaxed));
    let ruhig = if GESCHEITERT.load(Ordering::Relaxed) { 3000 } else { RUHIG };
    // `seit` als vorzeichenlose Zahl: eine eben erst gesetzte Zeit ist 0
    wartend(|v| !v.is_empty()) && (seit(0) >= ruhig || seit(1) >= SPAETESTENS.max(ruhig))
}

/// Aus dem Takt des Schreibtischs: wartende Änderungen in einem eigenen Faden
/// schreiben, damit er weiter auf Tipps reagiert.
pub fn sichern_wenn_ruhig() {
    if !faellig() || FADEN_LAEUFT.swap(true, Ordering::Relaxed) {
        return;
    }
    let lauf = || {
        let ok = sichern();
        FADEN_LAEUFT.store(false, Ordering::Relaxed);
        if ok {
            GESCHEITERT.store(false, Ordering::Relaxed);
        } else {
            WARTEND_T.iter().for_each(|t| t.store(kern::sys::zeitzaehler(), Ordering::Relaxed));
            if !GESCHEITERT.swap(true, Ordering::Relaxed) {
                crate::notify::warnung(sprache::t("Settings not saved yet", "Einstellungen noch nicht gespeichert"), sprache::t("Trying again in 30 seconds. If this stays, delete some files.", "Neuer Versuch in 30 Sekunden. Bleibt es so, lösche ein paar Dateien."));
            }
        }
    };
    if kern::sys::faden(48, Box::new(lauf)) < 0 {
        lauf();
    }
}

/// Der Schreibtisch beginnt (auch nach einem Absturz von vorn): Ein Faden zum
/// Schreiben läuft noch nicht.
pub fn schreiber_neu() {
    FADEN_LAEUFT.store(false, Ordering::Relaxed);
}

/// Alles Wartende jetzt schreiben (vor einem Neustart, vor einer Sicherung).
pub fn sichern() -> bool {
    kern::nachher::fertig();
    kern::kern_abschnitt(|| {
        let _g = SCHREIBT.lock().unwrap_or_else(|e| e.into_inner());
        let v = WARTEND.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if v.is_empty() {
            return true;
        }
        let t0 = kern::sys::zeit_ns();
        let paare: Vec<(&str, &str)> = v.iter().map(|(k, w)| (k.as_str(), w.as_str())).collect();
        let _ = kern::datei::ordner_erstellen(ORDNER);
        // Sind alle Fassungen der Datei beschädigt, lehnt das Schreiben ab
        // (vielleicht war es nur ein Lesefehler). Beim zweiten Mal, eine halbe
        // Minute später, beginnt sie neu: Sonst liesse sich nie wieder etwas
        // speichern. Die alte bleibt als `.kaputt` liegen.
        let ok = libini::schreiben_mit(DATEI, GESCHEITERT.load(Ordering::Relaxed), SEKTION, &paare);
        if ok {
            // was sich inzwischen wieder geändert hat, bleibt für das nächste Mal
            WARTEND.lock().unwrap_or_else(|e| e.into_inner()).retain(|e| !v.contains(e));
        }
        kern::sys::debug_text(&format!(
            "Einstellungen: {} Werte in {} ms geschrieben ({ok})",
            v.len(),
            kern::sys::zeit_ns().wrapping_sub(t0) / 1_000_000
        ));
        ok
    })
}

/// Für Tests: was in der Datei steht, sobald nichts mehr wartet.
pub fn nachsehen(pfad: &std::path::Path) -> std::io::Result<String> {
    sichern();
    std::fs::read_to_string(pfad)
}

fn lesen(schluessel: &str) -> Option<String> {
    match wartend(|v| v.iter().find(|e| e.0 == schluessel).map(|e| e.1.clone())) {
        Some(w) => Some(kern::ins_programm(w)),
        None => libini::lesen(DATEI, SEKTION, schluessel),
    }
}

fn zahl(schluessel: &str) -> Option<i64> {
    lesen(schluessel)?.trim().parse().ok()
}

/// Z50: Werte der Widgets (z. B. letzter Wetterstand) speichern/lesen.
pub fn widget_speichern(schluessel: &str, wert: &str) -> bool {
    speichern(schluessel, wert)
}

pub fn widget_lesen(schluessel: &str) -> Option<String> {
    lesen(schluessel)
}

/// Z51: Sperrbildschirm (Bits `sperre::SPERRE_AN`, `sperre::ALWAYS_ON`).
pub fn sperre_setzen(bits: u8) -> bool {
    crate::sperre::MODUS.store(bits & 7, Ordering::Relaxed);
    speichern("lock", &(bits & 7).to_string())
}

/// Z91: Uhr auf dem Sperrbildschirm (Stelle in `uhrstile::NAMEN`).
pub fn uhrstil_setzen(i: u8) -> bool {
    crate::uhrstile::UHR.store(i, Ordering::Relaxed);
    speichern("lock_clock", &i.to_string())
}

/// Z67: „Sperren nach“ (0 = Sperrbildschirm aus, sonst an und Zeit).
pub fn sperren_nach_setzen(s: u32) -> bool {
    let m = crate::sperre::MODUS.load(Ordering::Relaxed);
    if s == 0 {
        // ohne Sperre auch kein Always-on (das gilt nur gesperrt)
        return sperre_setzen(m & !(crate::sperre::SPERRE_AN | crate::sperre::ALWAYS_ON | crate::sperre::FOTOS));
    }
    crate::sperre::SPERREN_NACH.store(s, Ordering::Relaxed);
    speichern("lock_after", &s.to_string()) && sperre_setzen(m | crate::sperre::SPERRE_AN)
}

/// Z51: PIN setzen (nur die Prüfsumme wird gespeichert) oder entfernen.
pub fn pin_setzen(pin: Option<&str>) -> bool {
    let s = pin.map_or(0, crate::sperre::pin_pruefsumme);
    crate::sperre::PIN.store(s, Ordering::Relaxed);
    speichern("pin", &format!("{s:08x}"))
}

/// Z50: eingeschaltete Widgets (Bits, siehe `widgets::Kachel::bit`).
pub fn widgets_setzen(bits: u16) -> bool {
    crate::widgets::AN.store(bits, Ordering::Relaxed);
    // In der Datei heisst 0x20: diese Fassung kennt auch den Termin (Bit 4);
    // alles ab dem Monatsblatt (Bit 5) steht darum eine Stelle weiter
    speichern("widgets", &(u32::from(bits & 0x1F) | 0x20 | u32::from(bits & !0x1F) << 1).to_string())
}

/// D3: im App-Store entfernte Programme speichern.
pub fn ausgeblendet_speichern(wert: &str) -> bool {
    speichern("hidden_apps", wert)
}

fn speichern(schluessel: &str, wert: &str) -> bool {
    // Zeilenumbrüche macht die Datei zu Leerzeichen: gleich hier, damit das
    // Zurücklesen vorher und nachher dasselbe liefert
    let wert = wert.replace(['\r', '\n'], " ");
    if crate::shell::schreibtisch_da()
        && wert.len() <= 8 * 1024
        && kern::sys::system_belegung_moeglich(wert.len() + 1024)
    {
        let jetzt = kern::sys::zeitzaehler();
        wartend(|v| {
            WARTEND_T[0].store(jetzt, Ordering::Relaxed);
            if v.is_empty() {
                WARTEND_T[1].store(jetzt, Ordering::Relaxed);
            }
            match v.iter_mut().find(|e| e.0 == schluessel) {
                Some(e) => e.1 = wert.as_str().to_string(),
                None => v.push((schluessel.to_string(), wert.as_str().to_string())),
            }
        });
        return true;
    }
    // ohne Schreibtisch (Tests einzelner Programme) oder Platz: gleich
    kern::kern_abschnitt(|| {
        let _g = SCHREIBT.lock().unwrap_or_else(|e| e.into_inner());
        let _ = kern::datei::ordner_erstellen(ORDNER);
        let ok = libini::schreiben(DATEI, SEKTION, schluessel, &wert);
        if ok {
            WARTEND.lock().unwrap_or_else(|e| e.into_inner()).retain(|e| e.0 != schluessel);
        }
        ok
    })
}

#[cfg(feature = "esphome-ota")]
static OTA_PASSWORD: Mutex<Option<Option<String>>> = Mutex::new(None);

#[cfg(feature = "esphome-ota")]
pub fn ota_password_valid(password: &str) -> bool {
    (16..=64).contains(&password.len()) && password.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[cfg(feature = "esphome-ota")]
pub fn ota_password() -> Result<Option<String>, &'static str> {
    crate::shell::sperre_vorbereiten(&OTA_PASSWORD);
    kern::geschuetzt(|| {
        let mut cached = OTA_PASSWORD.lock().unwrap_or_else(|error| error.into_inner());
        if cached.is_none() {
            let password = match libini::lesen_geprueft(DATEI, SEKTION, "ota_password")
                .map_err(|_| "Could not read OTA settings")?
            {
                None => None,
                Some(password) if password == "off" => None,
                Some(password) if ota_password_valid(&password) => Some(password),
                Some(_) => return Err("Invalid stored OTA password"),
            };
            kern::kern_abschnitt(|| *cached = Some(password.as_deref().map(str::to_string)));
        }
        Ok(cached.as_ref().cloned().flatten())
    })
}

#[cfg(feature = "esphome-ota")]
pub fn ota_password_setzen(password: Option<&str>) -> Result<(), &'static str> {
    if password.is_some_and(|value| !ota_password_valid(value)) {
        return Err("OTA password must be 16-64 ASCII letters or digits");
    }
    crate::shell::sperre_vorbereiten(&OTA_PASSWORD);
    kern::geschuetzt(|| {
        let mut cached = OTA_PASSWORD.lock().unwrap_or_else(|error| error.into_inner());
        if speichern("ota_password", password.unwrap_or("off")) {
            kern::kern_abschnitt(|| *cached = Some(password.map(str::to_string)));
            Ok(())
        } else {
            Err("Could not save OTA password")
        }
    })
}

#[cfg(feature = "esphome-ota")]
pub fn ota_password_ausfuehren<R>(password: &str, action: impl FnOnce() -> R) -> Option<R> {
    crate::shell::sperre_vorbereiten(&OTA_PASSWORD);
    kern::geschuetzt(|| {
        let cached = OTA_PASSWORD.lock().unwrap_or_else(|error| error.into_inner());
        if cached.as_ref().and_then(Option::as_deref) == Some(password) { Some(action()) } else { None }
    })
}

#[cfg(feature = "hati")]
pub fn hati_autostart() -> bool {
    if cfg!(feature = "experimental-hati-eapps-no-autostart") {
        return false;
    }
    zahl("hati_autostart").is_some_and(|wert| wert != 0)
}

#[cfg(all(feature = "hati", not(feature = "experimental-hati-eapps-no-autostart")))]
pub fn hati_autostart_setzen(an: bool) -> bool {
    speichern("hati_autostart", if an { "1" } else { "0" })
}

#[cfg(feature = "experimental-hati-eapps-no-autostart")]
pub fn hati_autostart_setzen(_an: bool) -> bool {
    false
}

#[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
pub(crate) fn hati_autostart_geprueft() -> Result<bool, i32> {
    hati_startwert_geprueft("hati_autostart")
}

#[cfg(feature = "experimental-hati-eapps")]
pub(crate) fn hati_admin_autostart_geprueft() -> Result<bool, i32> {
    hati_startwert_geprueft("hati_admin_autostart")
}

#[cfg(feature = "experimental-hati-eapps")]
fn hati_startwert_geprueft(name: &str) -> Result<bool, i32> {
    match libini::lesen_geprueft(DATEI, SEKTION, name).map_err(|_| -9)? {
        None => Ok(false),
        Some(value) => value.trim().parse::<i64>().map(|value| value != 0).map_err(|_| -33),
    }
}

#[cfg(feature = "hati")]
pub fn hati_home_assistant() -> Result<Option<(String, String)>, serde_json::Error> {
    let Some(value) = lesen("hati_home_assistant") else {
        return Ok(None);
    };
    let (url, token): (String, String) = serde_json::from_str(&value)?;
    if url.is_empty() || token.is_empty() { Ok(None) } else { Ok(Some((url, token))) }
}

#[cfg(feature = "hati")]
pub fn hati_home_assistant_setzen(url: &str, token: &str) -> bool {
    serde_json::to_string(&(url, token)).is_ok_and(|value| speichern("hati_home_assistant", &value))
}

#[cfg(feature = "hati")]
static HATI_ADMIN_PIN: AtomicU32 = AtomicU32::new(u32::MAX);
#[cfg(feature = "hati")]
static HATI_ADMIN_PIN_LOCK: Mutex<()> = Mutex::new(());

#[cfg(feature = "hati")]
pub fn hati_admin_pin_code(pin: &str) -> Option<u32> {
    hati_core::admin::pin_code(pin)
}

#[cfg(feature = "hati")]
pub fn hati_admin_pin() -> Result<Option<u32>, &'static str> {
    kern::geschuetzt(|| {
        let _guard = HATI_ADMIN_PIN_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let mut code = HATI_ADMIN_PIN.load(Ordering::Acquire);
        if code == u32::MAX {
            code = match libini::lesen_geprueft(DATEI, SEKTION, "hati_admin_pin")
                .map_err(|_| "Could not read admin PIN settings")?
            {
                None => 0,
                Some(pin) if pin == "off" => 0,
                Some(pin) => match hati_core::admin::stored_pin(&pin) {
                    Some(hati_core::admin::StoredPin::Verifier { .. }) => 1,
                    Some(hati_core::admin::StoredPin::Legacy(_)) => {
                        let verifier = hati_admin_pin_verifier(&pin)?;
                        if !speichern("hati_admin_pin", &verifier) {
                            return Err("Could not migrate admin PIN");
                        }
                        1
                    }
                    None => return Err("Invalid stored admin PIN"),
                },
            };
            HATI_ADMIN_PIN.store(code, Ordering::Release);
        }
        Ok((code != 0).then_some(code))
    })
}

#[cfg(feature = "hati")]
pub fn hati_admin_pin_setzen(pin: Option<&str>) -> Result<(), &'static str> {
    let stored = match pin {
        Some(pin) => hati_admin_pin_verifier(pin)?,
        None => "off".into(),
    };
    let code = u32::from(pin.is_some());
    kern::geschuetzt(|| {
        let _guard = HATI_ADMIN_PIN_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        if !speichern("hati_admin_pin", &stored) {
            return Err("Could not save admin PIN");
        }
        HATI_ADMIN_PIN.store(code, Ordering::Release);
        Ok(())
    })
}

#[cfg(feature = "hati")]
fn hati_admin_pin_verifier(pin: &str) -> Result<String, &'static str> {
    hati_admin_pin_code(pin).ok_or("PIN must contain 4 to 8 digits")?;
    let mut salt = [0; 16];
    for chunk in salt.chunks_exact_mut(8) {
        chunk.copy_from_slice(&kern::zufall::zahl().to_le_bytes());
    }
    hati_core::admin::pin_verifier(pin, salt, hati_core::admin::PIN_VERIFIER_ROUNDS)
        .ok_or("Could not create admin PIN verifier")
}

#[cfg(feature = "hati")]
pub fn hati_admin_fingerprint() -> Option<String> {
    lesen("hati_admin_fingerprint").filter(|fingerprint| ist_sha256_hex(fingerprint))
}

#[cfg(feature = "hati")]
pub fn hati_admin_fingerprint_setzen(fingerprint: &str) -> bool {
    ist_sha256_hex(fingerprint) && speichern("hati_admin_fingerprint", fingerprint)
}

/// Call only after selecting the eapp implementation and stopping all other
/// HATi readers and writers. The fallback must not run while it is registered.
#[cfg(feature = "hati")]
pub fn hati_eapp_storage_registrieren() -> Result<(), i32> {
    if !cfg!(feature = "experimental-hati-eapps") {
        return Err(kern::native::UNSUPPORTED);
    }
    kern::native_storage::register_with_settings(
        "hati",
        "/sys/hati",
        kern::native_storage::Settings { read: hati_eapp_setting_read, write: hati_eapp_setting_write },
    )
}

#[cfg(feature = "hati")]
fn hati_eapp_setting_read(name: &str, output: &mut [u8]) -> Result<Option<usize>, i32> {
    if !matches!(name, "hati_autostart" | "hati_home_assistant" | "hati_admin_pin" | "hati_admin_fingerprint") {
        return Err(-33);
    }
    if cfg!(feature = "experimental-hati-eapps-no-autostart") && name == "hati_autostart" {
        return Err(kern::native::UNSUPPORTED);
    }
    let value = libini::lesen_geprueft(DATEI, SEKTION, name).map_err(|_| -9)?;
    let Some(value) = value else { return Ok(None) };
    if value.len() > output.len() {
        return Err(-37);
    }
    output[..value.len()].copy_from_slice(value.as_bytes());
    Ok(Some(value.len()))
}

#[cfg(feature = "hati")]
fn hati_eapp_setting_write(name: &str, value: &[u8]) -> Result<(), i32> {
    if cfg!(feature = "experimental-hati-eapps-no-autostart") && name == "hati_autostart" {
        return Err(kern::native::UNSUPPORTED);
    }
    let value = core::str::from_utf8(value).map_err(|_| -33)?;
    let saved = match name {
        "hati_autostart" => match value {
            "0" => hati_autostart_setzen(false),
            "1" => hati_autostart_setzen(true),
            _ => return Err(-33),
        },
        "hati_home_assistant" => {
            let (url, token): (String, String) = serde_json::from_str(value).map_err(|_| -33)?;
            if !(url.is_empty() && token.is_empty())
                && (hati_core::settings::normalize_ha_base_url(&url).as_deref() != Some(&url)
                    || token.is_empty()
                    || !hati_core::settings::valid_ha_token(&token))
            {
                return Err(-33);
            }
            hati_home_assistant_setzen(&url, &token)
        }
        "hati_admin_pin" => {
            let pin = if value == "off" {
                None
            } else {
                if hati_admin_pin_code(value).is_none() {
                    return Err(-33);
                }
                Some(value)
            };
            return hati_admin_pin_setzen(pin).map_err(|_| -9);
        }
        "hati_admin_fingerprint" => {
            if !ist_sha256_hex(value) {
                return Err(-33);
            }
            hati_admin_fingerprint_setzen(value)
        }
        _ => return Err(-33),
    };
    if saved { Ok(()) } else { Err(-9) }
}

#[cfg(feature = "hati")]
fn ist_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Q2: Ort der Wetter-App (Name, Breite, Länge), `None` ohne Auswahl.
pub fn wetter_ort() -> Option<crate::wetter::Ort> {
    let name = lesen("wetter_ort")?;
    let lat = kern::zahl::lesen(lesen("wetter_lat")?.trim())?;
    let lon = kern::zahl::lesen(lesen("wetter_lon")?.trim())?;
    Some(crate::wetter::Ort { name, lat, lon })
}

/// Q2: Ort der Wetter-App speichern.
pub fn wetter_ort_setzen(o: &crate::wetter::Ort) -> bool {
    let ok = speichern("wetter_ort", &o.name)
        && speichern("wetter_lat", &format!("{:.4}", o.lat))
        && speichern("wetter_lon", &format!("{:.4}", o.lon));
    crate::widgets::ort_geaendert();
    ok
}

/// Die Firmware hat die Einstellungen eben geladen; „@start“ liest sie dann
/// nicht noch einmal (am Board 130 ms). Gilt für einen Start.
pub static GELADEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Zum Start: laden und die Datei im Speicher halten, bis der Schreibtisch
/// steht (`shell::start`) – auch er und seine Widgets lesen daraus.
pub fn laden_zum_start() {
    libini::vorrat_anlegen(DATEI);
    laden();
    GELADEN.store(true, Ordering::Relaxed);
}

/// Gespeicherte Einstellungen übernehmen (Standard: Englisch, Layout CH,
/// Helligkeit 8, Lautstärke 6, Touchpad aus, blauer Verlauf).
pub fn laden() {
    #[cfg(feature = "hati")]
    {
        HATI_ADMIN_PIN.store(u32::MAX, Ordering::Release);
        if let Err(error) = hati_admin_pin() {
            kern::sys::debug_text(&format!("HATi Admin PIN migration failed: {error}\n"));
        }
    }
    // D3: im App-Store entfernte Programme
    crate::appstore::laden(&lesen("hidden_apps").unwrap_or_default());
    // Entwicklungs-Builds (`ESP32OS_SPRACHE=en`, z. B. Pressefotos): feste
    // Sprache, die gespeicherte Einstellung bleibt unverändert
    let s = option_env!("ESP32OS_SPRACHE")
        .and_then(sprache::aus_kuerzel)
        .or_else(|| lesen("language").and_then(|k| sprache::aus_kuerzel(&k)))
        .unwrap_or(Sprache::Englisch);
    sprache::setzen(s);
    crate::zonen::laden(lesen("timezone"));
    let l =
        lesen("keyboard").and_then(|k| crate::tastatur::Layout::aus_kuerzel(&k)).unwrap_or(crate::tastatur::Layout::Ch);
    crate::tastatur::layout_setzen(l);
    if let Some(h) = zahl("brightness") {
        HELLIGKEIT.store(h.clamp(1, 10) as u8, Ordering::Relaxed);
    }
    GEDREHT.store(zahl("rotate_180").is_some_and(|d| d != 0), Ordering::Relaxed);
    TASKLEISTE_SPEICHER.store(zahl("taskbar_memory").is_some_and(|d| d != 0), Ordering::Relaxed);
    let browser = zahl("browser_enabled").is_none_or(|d| d != 0);
    BROWSER_NAECHSTER_START.store(browser, Ordering::Relaxed);
    // Z53: dunkles Design (Standard: aus)
    // (Entwicklungs-Build `ESP32OS_DUNKEL_TEST=1`: an, ohne zu speichern)
    let oder = |s: &str, max: u8, sonst: u8| zahl(s).map_or(sonst, |v| v.clamp(0, i64::from(max)) as u8);
    let z = |s: &str, max: u8| oder(s, max, 0);
    DESIGN.store(if option_env!("ESP32OS_DUNKEL_TEST").is_some() { 1 } else { z("dark", 2) }, Ordering::Relaxed);
    // Z81: Stil, Glas, Akzentfarbe, Symbole – vor dem ersten Fenster
    // (Entwicklungs-Build `ESP32OS_STIL_TEST=2`: KolibriOS, ohne zu speichern)
    let stil = option_env!("ESP32OS_STIL_TEST").and_then(|s| s.parse().ok()).unwrap_or(oder(
        "style",
        kern::thema::OLDSCHOOL,
        kern::thema::vorgabe(),
    ));
    let stil_neu = kern::thema::STIL.swap(stil, Ordering::Relaxed) != stil;
    kern::thema::KLARHEIT.store(z("glass", 2), Ordering::Relaxed);
    kern::fenster::BEWEGUNG.store(oder("motion", 1, u8::from(cfg!(target_os = "espidf"))) == 1, Ordering::Relaxed);
    crate::insel::AN.store(oder("island", 1, 1) == 1, Ordering::Relaxed);
    crate::leiste::SPEICHER.store(oder("taskbar_memory", 1, 0) == 1, Ordering::Relaxed);
    let wahl = match lesen("accent") {
        None => crate::akzent::OFFEN,
        Some(a) if a.trim() == "auto" => crate::akzent::AUTO,
        _ => crate::akzent::FEST,
    };
    crate::akzent::WAHL.store(wahl, Ordering::Relaxed);
    kern::thema::AKZENT.store(z("accent", kern::thema::AKZENTE.len() as u8 - 1), Ordering::Relaxed);
    crate::symbole::ART
        .store(oder("icons", crate::symbole::NAMEN.len() as u8 - 1, symbole_vorgabe()), Ordering::Relaxed);
    // die geglättete Schrift braucht nur, wer sie zeigt (370 KB)
    kern::glatt::vorbereiten();
    if stil_neu {
        kern::skin::neu_anwenden();
    }
    kern::dunkel::setzen(dunkel_soll());
    if let Some(v) = zahl("volume") {
        LAUTSTAERKE.store(v.clamp(0, 10) as u8, Ordering::Relaxed);
    }
    if let Some(s) = zahl("screen_off") {
        BILDSCHIRM_AUS.store(s.clamp(0, 86_400) as u32, Ordering::Relaxed);
    }
    if let Some(s) = zahl("sleep_after") {
        RUHE_NACH.store(s.clamp(0, 86_400) as u32, Ordering::Relaxed);
    }
    // Wecker „HH:MM“ und an/aus (A3)
    if let Some((h, m)) = lesen("alarm").and_then(|w| {
        let (h, m) = w.trim().split_once(':')?;
        Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?))
    }) && h < 24
        && m < 60
    {
        let an = zahl("alarm_on").is_some_and(|a| a != 0);
        WECKER.store(h * 60 + m | u32::from(an) << 16, Ordering::Relaxed);
    }
    // Z133: „12345“ = Montag bis Freitag, „0“ = einmal; fehlt es: jeden Tag
    if let Some(s) = lesen("alarm_days") {
        WECKER_TAGE.store(
            s.bytes().filter(|c| (b'1'..=b'7').contains(c)).fold(0, |m, c| m | 1 << (c - b'1')),
            Ordering::Relaxed,
        );
    }
    // Z140: Töne
    if let Some(i) = zahl("alarm_sound").filter(|i| (0..crate::toene::NAMEN.len() as i64).contains(i)) {
        crate::toene::WECKTON.store(i as u8, Ordering::Relaxed);
    }
    for (name, wo) in TOENE {
        // (nur die Satzanfänge sind an, solange niemand etwas anderes sagt)
        wo.store(zahl(name).unwrap_or(i64::from(name == "auto_caps")) == 1, Ordering::Relaxed);
    }
    // Z51: Sperrbildschirm (Standard: aus) und PIN-Prüfsumme
    if let Some(b) = zahl("lock") {
        crate::sperre::MODUS.store((b & 7) as u8, Ordering::Relaxed);
    }
    if let Some(i) = zahl("lock_clock").filter(|i| (0..crate::uhrstile::NAMEN.len() as i64).contains(i)) {
        crate::uhrstile::UHR.store(i as u8, Ordering::Relaxed);
    }
    if let Some(s) = zahl("lock_after").filter(|&s| s > 0) {
        crate::sperre::SPERREN_NACH.store(s.clamp(10, 86_400) as u32, Ordering::Relaxed);
    }
    if let Some(p) = lesen("pin").and_then(|p| u32::from_str_radix(p.trim(), 16).ok()) {
        crate::sperre::PIN.store(p, Ordering::Relaxed);
    }
    // Z50: Widgets (Standard: alle an)
    if let Some(b) = zahl("widgets") {
        // (Z89: ältere Fassungen kannten den Termin noch nicht – dann an, ausser es waren alle aus)
        let b = if b & 0x20 == 0 && b != 0 { b | 0x10 } else { b };
        crate::widgets::AN.store((b & 0x1F | b >> 1 & 0xFFE0) as u16, Ordering::Relaxed);
    }
    // Z78: automatisch auf die SD-Karte sichern (Standard: aus)
    crate::sicherung::AUTOMATISCH.store(zahl("backup_auto").is_some_and(|a| a != 0), Ordering::Relaxed);
    // Internetzeit (W3b), Standard an
    kern::zeit::ntp_an_setzen(zahl("ntp").is_none_or(|n| n != 0));
    if let Some(t) = zahl("touchpad") {
        kern::sys::eingabe::touchpad_setzen(t != 0 && !TOUCHPAD_GESPERRT.load(Ordering::Relaxed));
    }
    let hg = lesen("wallpaper").map_or_else(hintergrund_vorgabe, hintergrund_aus);
    // Kopie im System-Heap: „@start“ endet gleich, der Pfad eines eigenen
    // Bilds zeigte sonst in seinen freigegebenen Speicher
    kern::kern_abschnitt(|| *HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(hg.clone()));
    // Uhr nach dem Ausschalten (1970) → zuletzt gesicherte Zeit
    // („clock“ nur als Rückfall: Ältere Versionen schrieben es, seit Z77
    // ändert es niemand mehr)
    if let Some(t) = UHR_ABLAGE.get().and_then(|(_, lesen)| lesen()).or_else(|| zahl("clock"))
        && t >= UHR_GUELTIG_AB
    {
        GESICHERT.store((t / 60) as u32, Ordering::Relaxed);
        if kern::zeit::unix() < UHR_GUELTIG_AB {
            kern::zeit::unix_setzen(t);
        }
    }
}

/// Zeit, die beim Start gesichert war (Minuten seit 1970, UTC; 0 = keine).
static GESICHERT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Vor einem Neustart: Timer und Schlummern, damit sie danach weiterlaufen
/// (`uhr::merken`).
pub(crate) fn weiterlaufen_merken() {
    let text = crate::uhr::merken();
    if !text.is_empty() {
        let _ = speichern("running", &text);
    }
}

/// Was [`weiterlaufen_merken`] sich gemerkt hat; gilt nur einmal.
pub(crate) fn weiterlaufen_nehmen() -> String {
    let text = lesen("running").unwrap_or_default();
    if !text.is_empty() {
        let _ = speichern("running", "");
    }
    text
}

/// Diese Zeit als lokale Minute (0 = keine): Bis dahin lief das Gerät. Was
/// seither fällig war (Wecker, Termine), hat niemand gemeldet.
pub(crate) fn gesicherte_minute() -> i64 {
    match GESICHERT.load(Ordering::Relaxed) {
        0 => 0,
        m => kern::zeit::lokal(i64::from(m) * 60).div_euclid(60),
    }
}

/// Z78: automatisch sichern ein/aus; nach dem Einschalten bald zum ersten Mal.
pub fn sicherung_automatisch_setzen(an: bool) -> bool {
    crate::sicherung::AUTOMATISCH.store(an, Ordering::Relaxed);
    let ok = speichern("backup_auto", if an { "1" } else { "0" });
    crate::sicherung::automatisch_in(10);
    ok
}

/// Internetzeit (NTP) ein/aus und speichern.
pub fn ntp_setzen(an: bool) -> bool {
    kern::zeit::ntp_an_setzen(an);
    speichern("ntp", if an { "1" } else { "0" })
}

/// Sprache umschalten, speichern, alle Fenster neu zeichnen.
pub fn sprache_setzen(s: Sprache) -> bool {
    sprache::setzen(s);
    let ok = speichern("language", sprache::kuerzel(s));
    kern::sys::alle_neu_zeichnen();
    ok
}

/// Tastaturlayout umschalten und speichern.
pub fn layout_setzen(l: crate::tastatur::Layout) -> bool {
    crate::tastatur::layout_setzen(l);
    speichern("keyboard", l.kuerzel())
}

pub fn helligkeit_setzen(h: u8) -> bool {
    let h = h.clamp(1, 10);
    HELLIGKEIT.store(h, Ordering::Relaxed);
    speichern("brightness", &h.to_string())
}

/// Bildschirm um 180° drehen (Y10) und speichern; gilt ab dem nächsten Bild.
pub fn gedreht_setzen(an: bool) -> bool {
    GEDREHT.store(an, Ordering::Relaxed);
    speichern("rotate_180", if an { "1" } else { "0" })
}

pub fn taskleiste_speicher_setzen(an: bool) -> bool {
    TASKLEISTE_SPEICHER.store(an, Ordering::Relaxed);
    speichern("taskbar_memory", if an { "1" } else { "0" })
}

pub fn browser_setzen(an: bool) -> bool {
    if !speichern("browser_enabled", if an { "1" } else { "0" }) {
        return false;
    }
    BROWSER_NAECHSTER_START.store(an, Ordering::Relaxed);
    true
}

pub fn browser_beim_start_uebernehmen() {
    BROWSER_AKTIV.store(BROWSER_NAECHSTER_START.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// FTP-Server aktivieren; der Standard ist aus.
pub fn ftp_aktiv() -> bool {
    zahl("ftp_enabled").is_some_and(|wert| wert != 0)
}

/// FTP-Server dauerhaft aktivieren oder deaktivieren.
pub fn ftp_aktiv_setzen(an: bool) -> bool {
    speichern("ftp_enabled", if an { "1" } else { "0" })
}

/// Z54: zuletzt gestartete Programme (neueste zuerst, höchstens 8).
pub fn zuletzt_benutzt() -> Vec<String> {
    lesen("recent")
        .map(|s| s.split(',').map(str::trim).filter(|p| !p.is_empty()).map(String::from).take(8).collect())
        .unwrap_or_default()
}

/// Z54: Programm als zuletzt benutzt merken (schreibt nur, wenn sich die
/// Reihenfolge ändert).
pub fn zuletzt_merken(programm: &str) {
    let mut v = zuletzt_benutzt();
    if v.first().is_some_and(|p| p == programm) {
        return;
    }
    v.retain(|p| p != programm);
    v.insert(0, programm.to_string());
    v.truncate(8);
    let _ = speichern("recent", &v.join(","));
}

pub fn lautstaerke_setzen(v: u8) -> bool {
    TON_PROBE.store(true, Ordering::Relaxed);
    lautstaerke_still_setzen(v)
}

/// Z72: Lautstärke ohne Probeton (im Radio hört man sie sofort).
pub fn lautstaerke_still_setzen(v: u8) -> bool {
    let v = v.min(10);
    LAUTSTAERKE.store(v, Ordering::Relaxed);
    speichern("volume", &v.to_string())
}

/// Rekord im Zahlenschieber (0 ohne Eintrag).
pub fn rekord_zahlenschieber() -> u32 {
    zahl("best_number_slide").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn rekord_zahlenschieber_setzen(punkte: u32) -> bool {
    speichern("best_number_slide", &punkte.to_string())
}

/// Z7: Rekord der Schlange (Äpfel).
pub fn rekord_schlange() -> u32 {
    zahl("best_snake").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn rekord_schlange_setzen(punkte: u32) -> bool {
    speichern("best_snake", &punkte.to_string())
}

/// Z8: wenigste Züge bei „Paare“ (0 = noch keiner).
pub fn bestwert_paare() -> u32 {
    zahl("best_pairs").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn bestwert_paare_setzen(zuege: u32) -> bool {
    speichern("best_pairs", &zuege.to_string())
}

/// Z34: kürzeste Zeit (Sekunden) im Minenfeld (0 = noch keine).
pub fn bestzeit_minenfeld() -> u32 {
    zahl("best_minefield").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn bestzeit_minenfeld_setzen(sekunden: u32) -> bool {
    speichern("best_minefield", &sekunden.to_string())
}

/// Z11: kürzeste Zeit (Sekunden) bei „Solitär“ (0 = noch keine).
pub fn bestzeit_solitaer() -> u32 {
    zahl("best_solitaire").map_or(0, |v| v.clamp(0, u32::MAX as i64) as u32)
}

pub fn bestzeit_solitaer_setzen(sekunden: u32) -> bool {
    speichern("best_solitaire", &sekunden.to_string())
}

/// Z14: Umrechner – zuletzt gewählter Bereich und Einheiten
/// (`Umrechner::als_text`), `None` vor dem ersten Schliessen.
pub fn umrechner() -> Option<String> {
    lesen("converter")
}

pub fn umrechner_setzen(wert: &str) -> bool {
    speichern("converter", wert)
}

/// Wecker stellen (Minute des Tages) und speichern.
pub fn wecker_setzen(minute: u32, an: bool) -> bool {
    let minute = minute % (24 * 60);
    WECKER.store(minute | u32::from(an) << 16, Ordering::Relaxed);
    speichern("alarm", &format!("{:02}:{:02}", minute / 60, minute % 60))
        && speichern("alarm_on", if an { "1" } else { "0" })
}

/// Z140: schaltbare Töne (Name in der Datei, Merker).
/// Zuletzt: Satzanfänge gross.
const TOENE: [(&str, &AtomicBool); 4] = [
    ("alarm_fade", &crate::toene::ANSCHWELLEN),
    ("key_sound", &crate::toene::TASTENTON),
    ("notify_sound", &crate::toene::HINWEISTON),
    ("auto_caps", &crate::tastatur::SATZ_GROSS),
];

/// Einen davon umschalten (`i` in [`TOENE`]).
pub fn ton_umschalten(i: usize) -> bool {
    let (name, wo) = TOENE[i];
    let an = !wo.fetch_xor(true, Ordering::Relaxed);
    speichern(name, if an { "1" } else { "0" })
}

/// Weckton wählen, speichern und einmal vorspielen.
pub fn weckton_setzen(i: u8) -> bool {
    crate::toene::WECKTON.store(i.min(crate::toene::NAMEN.len() as u8 - 1), Ordering::Relaxed);
    crate::toene::weckton_probe();
    speichern("alarm_sound", &i.to_string())
}

/// Z133: Tage des Weckers setzen und speichern.
pub fn wecker_tage_setzen(tage: u8) -> bool {
    WECKER_TAGE.store(tage & 127, Ordering::Relaxed);
    let s: String = (0..7u8).filter(|i| tage >> i & 1 != 0).map(|i| char::from(b'1' + i)).collect();
    speichern("alarm_days", if s.is_empty() { "0" } else { &s })
}

pub fn bildschirm_aus_setzen(s: u32) -> bool {
    BILDSCHIRM_AUS.store(s, Ordering::Relaxed);
    speichern("screen_off", &s.to_string())
}

pub fn native_device_registrieren() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        if !kern::native_device::register(kern::native_device::Adapter {
            read: native_device_read,
            write: native_device_write,
        }) {
            kern::sys::debug_text("Native app: device adapter was already registered");
        }
    });
}

fn native_device_read(key: u32) -> Result<i32, i32> {
    use kern::native_device as device;
    Ok(match key {
        device::LANGUAGE => i32::from(sprache::aktuell() == Sprache::Deutsch),
        device::WIFI_CONNECTED => i32::from(kern::wlan::zustand().verbunden),
        device::BATTERY_PERCENT => i32::from(AKKU.load(Ordering::Relaxed)),
        device::BRIGHTNESS => i32::from(HELLIGKEIT.load(Ordering::Relaxed)),
        device::SCREEN_TIMEOUT => i32::try_from(BILDSCHIRM_AUS.load(Ordering::Relaxed)).map_err(|_| -33)?,
        #[cfg(feature = "experimental-hati-eapps-no-autostart")]
        device::HATI_AUTOSTART => return Err(kern::native::UNSUPPORTED),
        #[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
        device::HATI_AUTOSTART => i32::from(hati_autostart_geprueft()?),
        #[cfg(feature = "experimental-hati-eapps")]
        device::HATI_ADMIN_AUTOSTART => i32::from(hati_admin_autostart_geprueft()?),
        #[cfg(feature = "experimental-hati-eapps")]
        device::HATI_ADMIN_PIN => i32::from(hati_admin_pin().map_err(|_| -9)?.is_some()),
        device::WIFI_IPV4 => {
            let state = kern::wlan::zustand();
            if state.verbunden { u32::from_be_bytes(state.ip) as i32 } else { 0 }
        }
        device::WIFI_RSSI | device::WIFI_CHANNEL => {
            let state = kern::wlan::zustand();
            if !state.verbunden {
                return Err(-5);
            }
            if key == device::WIFI_RSSI { state.rssi } else { i32::from(state.kanal) }
        }
        device::INTERNAL_FREE_KIB | device::INTERNAL_TOTAL_KIB | device::PSRAM_FREE_KIB | device::PSRAM_TOTAL_KIB => {
            let memory = crate::taskmanager::speicher_status().ok_or(-34)?;
            let bytes = match key {
                device::INTERNAL_FREE_KIB => memory[0].0,
                device::INTERNAL_TOTAL_KIB => memory[0].1,
                device::PSRAM_FREE_KIB => memory[1].0,
                _ => memory[1].1,
            };
            i32::try_from(bytes / 1024).map_err(|_| -33)?
        }
        device::POOL_FREE_KIB => {
            let (free, _, _) = kern::bereichspool::stand().ok_or(-34)?;
            i32::try_from(free / 1024).map_err(|_| -33)?
        }
        device::POOL_TOTAL_KIB => {
            let total = kern::bereichspool::gesamt().ok_or(-34)?;
            i32::try_from(total / 1024).map_err(|_| -33)?
        }
        _ => return Err(-33),
    })
}

fn native_device_write(key: u32, value: i32) -> Result<(), i32> {
    use kern::native_device as device;
    let saved = match key {
        device::LANGUAGE => match value {
            0 => sprache_setzen(Sprache::Englisch),
            1 => sprache_setzen(Sprache::Deutsch),
            _ => return Err(-33),
        },
        device::BRIGHTNESS if (1..=10).contains(&value) => helligkeit_setzen(value as u8),
        device::SCREEN_TIMEOUT if value >= 0 && AUS_WAHL.contains(&(value as u32)) => {
            bildschirm_aus_setzen(value as u32)
        }
        #[cfg(feature = "experimental-hati-eapps-no-autostart")]
        device::HATI_AUTOSTART => return Err(kern::native::UNSUPPORTED),
        #[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
        device::HATI_AUTOSTART if matches!(value, 0 | 1) => hati_autostart_setzen(value == 1),
        #[cfg(feature = "experimental-hati-eapps")]
        device::HATI_ADMIN_AUTOSTART if matches!(value, 0 | 1) => {
            speichern("hati_admin_autostart", if value == 1 { "1" } else { "0" })
        }
        #[cfg(feature = "experimental-hati-eapps")]
        device::HATI_ADMIN_PIN => {
            if value == 0 {
                hati_admin_pin_setzen(None).map_err(|_| -9)?;
            } else {
                let code = u32::try_from(value).map_err(|_| -33)?;
                let length = (code >> 27) as usize;
                let digits = code & ((1 << 27) - 1);
                if !(4..=8).contains(&length) || digits >= 10_u32.pow(length as u32) {
                    return Err(-33);
                }
                let pin = format!("{digits:0length$}");
                if hati_admin_pin_code(&pin) != Some(code) {
                    return Err(-33);
                }
                hati_admin_pin_setzen(Some(&pin)).map_err(|_| -9)?;
            }
            return Ok(());
        }
        device::REBOOT if value == 1 => {
            return if crate::shell::neustart_anfordern() { Ok(()) } else { Err(-34) };
        }
        _ => return Err(-33),
    };
    if saved { Ok(()) } else { Err(-9) }
}

pub fn ruhe_nach_setzen(s: u32) -> bool {
    RUHE_NACH.store(s, Ordering::Relaxed);
    speichern("sleep_after", &s.to_string())
}

pub fn touchpad_setzen(an: bool) -> bool {
    kern::sys::eingabe::touchpad_setzen(an);
    speichern("touchpad", if an { "1" } else { "0" })
}

pub fn hintergrund() -> Hintergrund {
    // Nur im Kern-Abschnitt sperren (pthread-Objekt im System-Heap; ein
    // zwangsweise angehaltenes Programm hält die Sperre nie)
    // Kopie im Heap des Aufrufers (M8, wie shell::symbol)
    crate::shell::sperre_vorbereiten(&HINTERGRUND);
    kern::geschuetzt(|| HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner()).clone())
        .unwrap_or_else(hintergrund_vorgabe)
}

/// Vorbereitetes Hintergrundbild: JPEG in Bildschirmgrösse (Z113, meist unter
/// 100 KB: Schreiben in den Flash hält das System auf), seit H4 in den
/// Punkten des Displays. Bis 1.3 stand hier ein Rohbild halber Grösse
/// ([`hintergrund_roh`]); der Name bleibt, damit Sicherungen beider Fassungen
/// passen.
pub const HG_DATEI: &str = "/sys/settings/wallpaper.rgb";

/// H4: Hat [`HG_DATEI`] nicht die Punkte dieses Displays (von früher, anderes
/// Board) und ist das Original weg, steht hier dasselbe Bild in seinen
/// Punkten. Die alte Datei bleibt, wie sie ist.
const HG_PASSEND: &str = "/sys/settings/wallpaper.fit";

/// Bild füllend auf Bildschirmgrösse (`w` × `h` logische Punkte) bringen und
/// speichern.
pub fn hintergrund_vorbereiten(b: &kolibri::dekoder::Rgba, w: u32, h: u32) -> bool {
    hintergrund_ablegen(&hintergrund_rechnen(b, w, h))
}

/// Bild füllend auf Bildschirmgrösse als JPEG.
pub fn hintergrund_rechnen(b: &kolibri::dekoder::Rgba, w: u32, h: u32) -> Vec<u8> {
    let m = kern::mass::display();
    let (w, h) = (m.kante(w as i32) as u32, m.kante(h as i32) as u32);
    kolibri::jpegschreiber::schreiben(w as u16, h as u16, 90, &mut |y, z| crate::shell::fuellend_zeile(b, w, h, y, z))
}

/// Vorbereitetes Bild (JPEG) speichern.
pub fn hintergrund_ablegen(d: &[u8]) -> bool {
    let _ = kern::datei::ordner_erstellen(ORDNER);
    // (reicht der Platz nicht, bleibt das bisherige Bild)
    let ok = crate::dateimanager::ersetzen(HG_DATEI, d) == kern::datei::OK;
    if ok {
        kern::datei::loeschen(HG_PASSEND);
    }
    ok
}

/// Dasselbe Bild in den Punkten dieses Displays daneben legen.
pub fn hintergrund_passend_ablegen(d: &[u8]) -> bool {
    crate::dateimanager::ersetzen(HG_PASSEND, d) == kern::datei::OK
}

/// H4: Hat das vorbereitete Bild `w` × `h` logische Punkte dieses Displays?
/// Sonst stammt es von früher oder aus der Sicherung eines anderen Boards.
pub fn hintergrund_passt(w: i32, h: i32) -> bool {
    passende_datei(w, h).is_some()
}

fn passende_datei(w: i32, h: i32) -> Option<&'static str> {
    let m = kern::mass::display();
    [HG_DATEI, HG_PASSEND].into_iter().find(|pfad| {
        crate::dateimanager::nachholen(pfad);
        let mut kopf = [0u8; 1024];
        let (c, n) = kern::datei::lesen(pfad, 0, &mut kopf);
        if c != kern::datei::OK && c != kern::datei::EOF && c != kern::datei::NICHT_GEFUNDEN {
            kern::sys::debug_text(&format!("Hintergrund {pfad}: Lesen fehlgeschlagen ({c})\n"));
        }
        kolibri::dekoder::masse(&kopf[..(n as usize).min(1024)]) == Some((m.kante(w) as u32, m.kante(h) as u32))
    })
}

/// Das vorbereitete Bild genau in den Punkten dieses Displays (JPEG).
pub fn hintergrund_passend(w: i32, h: i32) -> Option<Vec<u8>> {
    datei_ganz(passende_datei(w, h)?)
}

/// Das vorbereitete Hintergrundbild als JPEG (`None`: fehlt oder noch das
/// Rohbild von früher).
pub fn hintergrund_jpeg() -> Option<Vec<u8>> {
    crate::dateimanager::nachholen(HG_DATEI);
    datei_ganz(HG_DATEI).filter(|d| d.starts_with(&[0xFF, 0xD8]))
}

/// Platz für eine Bilddatei: im eigenen Heap, wenn daneben noch der Dekoder
/// arbeiten kann, sonst im System-Heap. So reserviert der Schreibtisch nicht
/// dauernd ein MB für den Augenblick, in dem er sein Bild liest.
fn datei_platz(n: usize) -> Option<Vec<u8>> {
    let eigen = kern::sys::programm_passt_am_stueck(n + 320 * 1024);
    let anlegen = || {
        let mut d = Vec::new();
        d.try_reserve_exact(n).ok()?;
        d.resize(n, 0);
        Some(d)
    };
    match eigen {
        true => anlegen(),
        false if kern::sys::system_platz_fuer(n, n) => kern::kern_abschnitt(anlegen),
        false => None,
    }
}

fn datei_ganz(pfad: &str) -> Option<Vec<u8>> {
    let mut info = [0u8; 40];
    let c = kern::datei::info(pfad, &mut info);
    if c != kern::datei::OK {
        if c != kern::datei::NICHT_GEFUNDEN {
            kern::sys::debug_text(&format!("Hintergrund {pfad}: Dateiinfo fehlgeschlagen ({c})\n"));
        }
        return None;
    }
    let n = u64::from_le_bytes(info[32..40].try_into().ok()?);
    if n > 1 << 20 {
        kern::sys::debug_text(&format!("Hintergrund {pfad}: Datei zu gross ({n} Bytes)\n"));
        return None;
    }
    let Some(mut d) = datei_platz(n as usize) else {
        kern::sys::debug_text("Hintergrund: nicht genug Speicher für die Bilddatei\n");
        return None;
    };
    let (c, gelesen) = kern::datei::lesen(pfad, 0, &mut d);
    if (c != kern::datei::OK && c != kern::datei::EOF) || gelesen as usize != d.len() {
        kern::sys::debug_text(&format!("Hintergrund {pfad}: Lesen fehlgeschlagen ({c}, {gelesen}/{n} Bytes)\n"));
        return None;
    }
    Some(d)
}

/// Hintergrundbild in Bildschirmgrösse, RGB565 (wie der Fensterpuffer).
pub struct Bild565 {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u16>,
}

/// Vorbereitetes Hintergrundbild, beim Zeichnen skaliert und mittig beschnitten.
pub struct HintergrundBild {
    bw: u32,
    bh: u32,
    w: u32,
    h: u32,
    sx: f32,
    sy: f32,
    ox: f32,
    oy: f32,
    daten: Vec<u8>,
}

impl HintergrundBild {
    pub(crate) fn lesen(w: u32, h: u32) -> Option<Self> {
        if w / 2 == 0 || h / 2 == 0 {
            return None;
        }
        let mut kopf = [0u8; 8];
        let (c, n) = kern::datei::lesen(HG_DATEI, 0, &mut kopf);
        if c != kern::datei::OK || n as usize != kopf.len() {
            return None;
        }
        let bw = u32::from_le_bytes(kopf[..4].try_into().ok()?);
        let bh = u32::from_le_bytes(kopf[4..].try_into().ok()?);
        let pixel = (bw as usize).checked_mul(bh as usize)?;
        // Auch nach einem Wechsel zurück zu 640×360 darf der native Cache
        // (640×400) gelesen werden; ungültige Grössen bleiben begrenzt.
        let max_pixel = ((w / 2) as usize).checked_mul((h / 2) as usize)?.max(640 * 400);
        if bw == 0 || bh == 0 || pixel > max_pixel {
            return None;
        }
        let groesse = pixel.checked_mul(2)?.checked_add(8)?;
        if kern::sys::programm_speicher_groesster_block().is_some_and(|n| n < groesse.saturating_add(4096)) {
            return None;
        }
        let mut daten = vec![0u8; groesse];
        let (c, n) = kern::datei::lesen(HG_DATEI, 0, &mut daten);
        if (c != kern::datei::OK && c != kern::datei::EOF) || n as usize != daten.len() || daten[..8] != kopf {
            return None;
        }
        let (crop_w, crop_h) = if bw == w / 2 && bh == h / 2 {
            (bw as f32, bh as f32)
        } else if u64::from(bw) * u64::from(h) > u64::from(bh) * u64::from(w) {
            (bh as f32 * w as f32 / h as f32, bh as f32)
        } else {
            (bw as f32, bw as f32 * h as f32 / w as f32)
        };
        Some(Self {
            bw,
            bh,
            w,
            h,
            sx: crop_w / w as f32,
            sy: crop_h / h as f32,
            ox: (bw as f32 - crop_w) / 2.0,
            oy: (bh as f32 - crop_h) / 2.0,
            daten,
        })
    }

    pub(crate) fn pixel(&self, x: u32, y: u32) -> u16 {
        let (bw, bh, w, h) = (self.bw, self.bh, self.w, self.h);
        let klein = |x: u32, y: u32| {
            let i = 8 + 2 * (y * bw + x) as usize;
            kern::grafik::von565(u16::from_le_bytes([self.daten[i], self.daten[i + 1]]))
        };
        if (bw < 2 || bh < 2) && bw == w / 2 && bh == h / 2 {
            return kern::grafik::zu565(klein(x * bw / w, y * bh / h));
        }
        let fx = ((x as f32 + 0.5) * self.sx + self.ox - 0.5).clamp(0.0, (bw - 1) as f32);
        let fy = ((y as f32 + 0.5) * self.sy + self.oy - 0.5).clamp(0.0, (bh - 1) as f32);
        let (x0, y0) = (fx as u32, fy as u32);
        let (x1, y1) = ((x0 + 1).min(bw - 1), (y0 + 1).min(bh - 1));
        let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
        let (a, b, c, e) = (klein(x0, y0), klein(x1, y0), klein(x0, y1), klein(x1, y1));
        let mut v = 0u32;
        for s in 0..3 {
            let k = |q: u32| (q >> (8 * s) & 255) as f32;
            let o = k(a) * (1.0 - ax) + k(b) * ax;
            let u = k(c) * (1.0 - ax) + k(e) * ax;
            v |= ((o * (1.0 - ay) + u * ay).round() as u32 & 255) << (8 * s);
        }
        kern::grafik::zu565(v)
    }
}

/// Vorbereitetes Hintergrundbild bilinear auf Bildschirmgrösse vergrössern.
pub fn hintergrund_lesen(w: u32, h: u32) -> Option<Bild565> {
    let b = HintergrundBild::lesen(w, h)?;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            px.push(b.pixel(x, y));
        }
    }
    Some(Bild565 { w, h, px })
}

/// Vorbereitetes Rohbild (bis 1.3): Breite und Höhe, dann RGB565.
pub fn hintergrund_roh() -> Option<kolibri::dekoder::Rgba> {
    let d = datei_ganz(HG_DATEI)?;
    let zahl = |ab: usize| Some(u32::from_le_bytes(d.get(ab..ab + 4)?.try_into().ok()?));
    let (w, h) = (zahl(0)?, zahl(4)?);
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) * 2 + 8 != d.len() as u64 {
        return None;
    }
    let px = d[8..].chunks_exact(2).map(|p| kern::grafik::von565(u16::from_le_bytes([p[0], p[1]]))).collect();
    Some(kolibri::dekoder::Rgba { w, h, px, delay: 0 })
}

/// Hintergrund setzen, speichern, Desktop neu zeichnen.
pub fn hintergrund_setzen(h: Hintergrund) -> bool {
    kern::sys::vorhang(false);
    let ok = hintergrund_merken(h);
    crate::shell::aussehen_anwenden();
    ok
}

/// Hintergrund speichern, ohne ihn schon anzuwenden.
fn hintergrund_merken(h: Hintergrund) -> bool {
    let wert = hintergrund_wert(&h);
    kern::kern_abschnitt(|| *HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(h.clone()));
    speichern("wallpaper", &wert)
}

/// Ist die Ersteinrichtung (P4) schon abgeschlossen?
pub fn einrichtung_fertig() -> bool {
    zahl("setup") == Some(1)
}

/// Ersteinrichtung zeigen? Nur wenn `/sys` eingehängt ist (sonst lässt sich
/// nichts speichern) und sie noch nicht abgeschlossen wurde.
pub fn einrichtung_noetig() -> bool {
    kern::datei::einhaengungen().iter().any(|(p, _)| p == "sys") && !einrichtung_fertig()
}

/// Ersteinrichtung abschliessen (nicht mehr beim Start zeigen).
pub fn einrichtung_abschliessen() -> bool {
    // den Stil hat man eben gewählt: kein Hinweis darauf
    speichern("hint_styles", "1");
    speichern("setup", "1")
}

/// Zeitzone (Kürzel aus `zonen::ZONEN`) speichern.
pub(crate) fn zone_speichern(kuerzel: &str) -> bool {
    speichern("timezone", kuerzel)
}

/// Eine neue Version liegt bereit: Der nächste Start sagt, ob sie läuft.
pub fn update_merken(version: &str) -> bool {
    speichern("update", version)
}

/// Beim Start nach einem Update: „ist installiert“, oder die neue Version kam
/// nicht hoch und das Gerät ist zur bisherigen zurückgekehrt.
pub(crate) fn update_melden() {
    let Some(neu) = lesen("update").filter(|v| !v.trim().is_empty()) else { return };
    let _ = speichern("update", "");
    let zahl = |v: &str| v.trim().trim_start_matches(['v', 'V']).to_string();
    let jetzt = crate::shell::VERSION;
    let name = crate::shell::NAME;
    let (titel, text, zeichen) = if zahl(&neu) == zahl(jetzt) {
        (format!("{name} {jetzt}"), sprache::t("The update is installed.", "Das Update ist installiert.").to_string(), 'O')
    } else {
        (sprache::t("Update did not start", "Update startete nicht").to_string(), format!("{} {jetzt}", sprache::t("The device went back to version", "Das Gerät ist zurück bei Version")), 'W')
    };
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{titel}\\n{text}\" -t{zeichen} >einstellungen system"));
}

/// Uhr stellen (UTC) und die Zeit als Rückfall sichern.
pub fn uhr_setzen(utc: i64) -> bool {
    kern::zeit::unix_setzen(utc);
    // (von Hand übersprungen heisst nicht verpasst)
    crate::uhr::wecker_ab_jetzt();
    uhr_sichern()
}

/// Z77: Ablage der Uhrzeit ausserhalb der Einstellungsdatei (Firmware: NVS):
/// (speichern, lesen). Alle 10 Minuten die ganze Datei neu zu schreiben
/// nutzt den Flash ab und öffnet jedes Mal ein Fenster für Stromausfälle.
pub type UhrAblage = (fn(i64) -> bool, fn() -> Option<i64>);
static UHR_ABLAGE: std::sync::OnceLock<UhrAblage> = std::sync::OnceLock::new();

pub fn uhr_ablage_setzen(a: UhrAblage) {
    let _ = UHR_ABLAGE.set(a);
}

/// Aktuelle Zeit sichern (nur wenn gestellt).
pub fn uhr_sichern() -> bool {
    let t = kern::zeit::unix();
    t >= UHR_GUELTIG_AB
        && match UHR_ABLAGE.get() {
            Some((speichern, _)) => speichern(t),
            None => speichern("clock", &t.to_string()),
        }
}

/// Z55: Gespeicherte Anordnung des Desktops (`schluessel@spalte,zeile;…`,
/// siehe `anordnung`); leer = keine.
pub fn anordnung() -> String {
    lesen("layout").unwrap_or_default()
}

/// Z55: Anordnung des Desktops speichern.
pub fn anordnung_setzen(text: &str) -> bool {
    speichern("layout", text)
}

/// Z125: Programme, die der Nutzer auf den Desktop gelegt oder von dort
/// genommen hat (siehe `ordner`).
pub fn desktop_apps() -> String {
    lesen("desktop_apps").unwrap_or_default()
}

pub fn desktop_apps_setzen(text: &str) -> bool {
    speichern("desktop_apps", text)
}

/// Z125: Ordner auf dem Desktop (siehe `ordner`).
pub fn ordner() -> String {
    lesen("folders").unwrap_or_default()
}

pub fn ordner_setzen(text: &str) -> bool {
    speichern("folders", text)
}

/// Z58: Geräte für Wake-on-LAN (`Name=MAC;…`, siehe `wol`).
pub fn wol() -> String {
    lesen("wol").unwrap_or_default()
}

/// Z58: Geräte für Wake-on-LAN speichern.
pub fn wol_setzen(text: &str) -> bool {
    speichern("wol", text)
}

/// Z59: Feeds der Nachrichten-App (`Name=URL;…`); `None` = nie gespeichert
/// (dann die Vorgaben).
pub fn rss() -> Option<String> {
    lesen("rss")
}

/// Z59: Feeds speichern.
pub fn rss_setzen(text: &str) -> bool {
    speichern("rss", text)
}

/// Z47: eigener Meshtastic-Knoten (`Nummer hex;langer Name;Kurzname`).
pub fn mesh() -> Option<String> {
    lesen("mesh")
}

/// Z47: eigenen Meshtastic-Knoten speichern.
pub fn mesh_setzen(text: &str) -> bool {
    speichern("mesh", text)
}

/// Z72: Sender des Internetradios (`Name=URL;…`); `None` = nie gespeichert
/// (dann die Vorgaben).
pub fn radio() -> Option<String> {
    lesen("radio")
}

/// Z72: Sender speichern.
pub fn radio_setzen(text: &str) -> bool {
    speichern("radio", text)
}

/// Z63: laufende Schachpartie (`Stufe;Farbe w|b;FEN`).
pub fn schach() -> Option<String> {
    lesen("schach")
}

/// Z63: Schachpartie speichern.
pub fn schach_setzen(text: &str) -> bool {
    speichern("schach", text)
}
