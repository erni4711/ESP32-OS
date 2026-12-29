//! ESP32-OS-Shell: Startbild (`@start`), Schreibtisch (`@icon`), Meldungen
//! und Info-Dialog (`info`) – eigene Programme wie in KolibriOS, über die
//! Systemfunktionen des Kerns. Taskleiste: `leiste.rs`, Startmenü:
//! `startmenue.rs`, Schnelleinstellungen: `schnell.rs`.
//!
//! Der Schreibtisch hält auch das Aussehen zusammen (Z81): Er rechnet das
//! Hintergrundbild, legt es dem Kern als Kulisse für alles Glas hin und
//! schaltet erst dann Design und Stil um – so sieht man keinen Zwischenstand.

use crate::anordnung::Teil;
use crate::ordner::desktop_programme;
use crate::ui::{self, Zeichen};
use kern::mass::Mass;
use kern::sys;
use kolibri::dekoder::Rgba;
use std::sync::Mutex;

/// NVS-Schlüssel des früheren Merkers „Spiele“ (Neustart in den alten
/// Launcher); den Launcher gibt es nicht mehr – die Firmware löscht ihn nur.
pub const MODUS_SCHLUESSEL: &str = "esp32os_modus";

/// Höhe der Taskleiste (logische Pixel; Knöpfe 41 px ≈ 7,1 mm).
pub const LEISTE_H: i32 = 48;
/// Name des Systems (Startbild, Info, Taskleiste).
pub const NAME: &str = "ESP32-OS";
pub const VERSION: &str = "1.4";

/// Name, unter dem sich das System im jetzigen Stil zeigt: Das Aussehen von
/// KolibriOS trägt dessen Namen und den Kolibri, die übrigen „ESP32-OS“.
pub fn name() -> &'static str {
    if kern::thema::oldschool() { "KolibriOS" } else { NAME }
}

/// Grösse des Logos im Fenster „Info“.
pub const LOGO_INFO: u32 = 72;

/// Logo dazu, `g` × `g` Punkte: der Kolibri bzw. das Logo von ESP32-OS.
pub fn logo(g: u32) -> Rgba {
    logo_auf(ui::farben(), g)
}

/// Wie [`logo`] für Glas mit den Farben `f`.
pub fn logo_auf(f: &kern::thema::Farben, g: u32) -> Rgba {
    if kern::thema::oldschool() {
        return symbol(49, g);
    }
    gemerkt(100_000 + usize::from(f.dunkel), g, || crate::logo::in_toenen(kern::mass::punkte(g as i32), f.dunkel))
}

/// Eintrag im Startmenü und auf dem Desktop.
#[derive(Clone, Copy, Debug)]
pub struct Anwendung {
    /// Programmname (kern::ProgrammEintrag).
    pub programm: &'static str,
    /// Titel englisch / deutsch (Sprache: [`Anwendung::name`]).
    pub titel: &'static str,
    pub titel_de: &'static str,
    /// Index in icons32.png.
    pub symbol: usize,
    pub auf_desktop: bool,
}

impl Anwendung {
    /// Titel in der aktuellen Sprache.
    pub fn name(&self) -> &'static str {
        kern::sprache::t(self.titel, self.titel_de)
    }
}

/// Haken der Plattform (Board: Neustart, Spielekonsole). Am PC leer.
#[derive(Clone, Copy)]
pub struct Haken {
    pub neustart: fn(),
    /// Alles Eigene im Gerät löschen und neu starten (kehrt nur zurück, wenn
    /// das nicht ging).
    pub werkszustand: fn(),
    /// Spiel starten (Neustart mit Startziel, `konsole::SpielId` als u8).
    pub spiel: fn(u8),
}

static HAKEN: Mutex<Option<Haken>> = Mutex::new(None);
static ANWENDUNGEN: Mutex<Vec<Anwendung>> = Mutex::new(Vec::new());

pub fn haken_setzen(h: Haken) {
    *HAKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
}

/// Anwendungen für Menü und Desktop festlegen (Systemstart).
pub fn anwendungen_setzen(v: &[Anwendung]) {
    // Z81: Symbole der Titelleisten; Schriften jetzt entpacken, nicht erst
    // beim ersten Text
    kern::glatt::vorbereiten();
    kolibri::dialog::vorschau_setzen(|| Box::<crate::kleinbild::Listenbilder>::default());
    kern::kern_abschnitt(|| *ANWENDUNGEN.lock().unwrap_or_else(|e| e.into_inner()) = v.to_vec());
}

/// Programme fürs Startmenü und den Desktop (ohne im App-Store entfernte).
pub fn anwendungen() -> Vec<Anwendung> {
    // Sperre nur im Kern-Abschnitt (siehe SYMBOL_CACHE; Zwangsbeenden)
    // Kopie im Heap des Aufrufers (geschützt, nicht im Kern-Abschnitt): eine
    // Kopie im System-Heap bliebe liegen, wenn das Programm ohne Aufräumen
    // endet (M8, Dauertest 26.11.)
    sperre_vorbereiten(&ANWENDUNGEN);
    let mut v = kern::geschuetzt(|| ANWENDUNGEN.lock().unwrap_or_else(|e| e.into_inner()).clone());
    // D3: im App-Store entfernte Programme erscheinen nicht
    v.retain(|a| crate::appstore::sichtbar(a.programm));
    v
}

fn haken() -> Option<Haken> {
    kern::kern_abschnitt(|| *HAKEN.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) fn neustart_anfordern() -> bool {
    let Some(h) = haken() else { return false };
    let _ = crate::konfig::uhr_sichern();
    let _ = crate::konfig::sichern();
    (h.neustart)();
    true
}

#[cfg(feature = "experimental-hati-eapps")]
pub(crate) fn hati_eapps_services_sicherstellen() -> Result<(), (&'static str, i32)> {
    const SERVICES: &str = "hati.documents.experimental";
    match kern::native_ipc_discover(SERVICES, 1) {
        Ok(_) => return Ok(()),
        Err(kern::NATIVE_IPC_NO_PEER) => {}
        Err(error) => return Err(("Services endpoint", error)),
    }
    let pid = kern::datei::starten("/sys/apps/hati-services.eapp", "");
    if pid <= 0 {
        return Err(("Services launch", if pid == 0 { -33 } else { pid }));
    }
    let pid = pid as u32;
    for _ in 0..100 {
        match kern::native_ipc_discover(SERVICES, 1) {
            Ok(owner) if owner == pid => return Ok(()),
            Ok(_) => return Err(("Services endpoint", kern::NATIVE_IPC_BUSY)),
            Err(kern::NATIVE_IPC_NO_PEER) if kern::ende_von(pid).is_none() => sys::warten(10),
            Err(kern::NATIVE_IPC_NO_PEER) => return Err(("Services exited", kern::NATIVE_IPC_PEER_GONE)),
            Err(error) => return Err(("Services endpoint", error)),
        }
    }
    Err(("Services startup", kern::NATIVE_IPC_TIMEOUT))
}

#[cfg(feature = "experimental-hati-eapps")]
fn hati_eapps_desktop_sicherstellen() -> Result<(), (&'static str, i32)> {
    hati_eapps_services_sicherstellen()?;
    const DESKTOP: &str = "hati.desktop.preview";
    match kern::native_ipc_discover(DESKTOP, 1) {
        Ok(_) => Ok(()),
        Err(kern::NATIVE_IPC_NO_PEER) => {
            let pid = kern::datei::starten("/sys/apps/hati-desktop.eapp", "");
            if pid > 0 { Ok(()) } else { Err(("Desktop launch", if pid == 0 { -33 } else { pid })) }
        }
        Err(error) => Err(("Desktop endpoint", error)),
    }
}

#[cfg(feature = "experimental-hati-eapps")]
fn hati_eapps_desktop_pfad_sicherstellen(desktop_path: &str) -> Result<(), (&'static str, i32)> {
    hati_eapps_services_sicherstellen()?;
    const DESKTOP: &str = "hati.desktop.preview";
    match kern::native_ipc_discover(DESKTOP, 1) {
        Ok(_) => Ok(()),
        Err(kern::NATIVE_IPC_NO_PEER) => {
            let pid = kern::datei::starten(desktop_path, "");
            if pid <= 0 {
                return Err(("Desktop launch", if pid == 0 { -33 } else { pid }));
            }
            let pid = pid as u32;
            for _ in 0..100 {
                match kern::native_ipc_discover(DESKTOP, 1) {
                    Ok(owner) if owner == pid => return Ok(()),
                    Ok(_) => return Err(("Desktop endpoint", kern::NATIVE_IPC_BUSY)),
                    Err(kern::NATIVE_IPC_NO_PEER) if kern::ende_von(pid).is_none() => sys::warten(10),
                    Err(kern::NATIVE_IPC_NO_PEER) => return Err(("Desktop exited", kern::NATIVE_IPC_PEER_GONE)),
                    Err(error) => return Err(("Desktop endpoint", error)),
                }
            }
            Err(("Desktop startup", kern::NATIVE_IPC_TIMEOUT))
        }
        Err(error) => Err(("Desktop endpoint", error)),
    }
}

pub fn hati_eapps_desktop_starten() {
    #[cfg(feature = "experimental-hati-eapps")]
    {
        let path = kern::argumente();
        if path.is_empty() {
            sys::debug_text("HATi Panel: missing desktop path");
            return;
        }
        if let Err((stage, error)) = hati_eapps_desktop_pfad_sicherstellen(&path) {
            sys::debug_text(&format!("HATi Panel: {stage} failed ({error})"));
            melden("HATi Panel", &format!("{stage} failed ({error}); see log"));
        }
    }
}

fn native_desktop_starten(app: &crate::apps::DesktopApp) {
    #[cfg(feature = "experimental-hati-eapps")]
    {
        let name = app.path.rsplit('/').next().unwrap_or("");
        if name.eq_ignore_ascii_case("hati-desktop.eapp") {
            let result = kern::datei::starten("/sys/@hati-start", &app.path);
            if result <= 0 {
                sys::debug_text(&format!("HATi Panel: launcher failed ({result})"));
                melden("HATi Panel", &format!("Launcher failed ({result}); see log"));
            }
            return;
        }
        if name.eq_ignore_ascii_case("hati-admin.eapp") {
            let message = crate::einstellungen::hati_admin_starten(Some(&app.path));
            melden("HATi Admin", &message);
            return;
        }
        if name.eq_ignore_ascii_case("hati-gallery.eapp") || name.eq_ignore_ascii_case("hati-camera.eapp") {
            if let Err((stage, error)) = hati_eapps_services_sicherstellen() {
                sys::debug_text(&format!("{}: {stage} failed ({error})", app.title));
                melden(&app.title, &format!("{stage} failed ({error}); see log"));
                return;
            }
        }
    }
    let result = kern::datei::starten(&app.path, "");
    if result <= 0 {
        sys::debug_text(&format!("Start {}: Fehler {}", app.path, -result));
        melden(
            kern::sprache::t("Program not started", "Programm nicht gestartet"),
            &crate::dateimanager::startfehler(&app.title, result),
        );
    }
}

// ------------------------------------------------------------ Symbole

/// Symbole einzeln aus `daten/icons32.png`, beim Bauen zerlegt (build.rs,
/// O1): entpackt wird nur, was gezeigt wird.
mod erzeugt {
    include!(concat!(env!("OUT_DIR"), "/symbole.rs"));
}

/// Symbol `i` aus der Tabelle `t` (Kantenlänge `g`) entpacken: seine Farben
/// und je Punkt deren Nummer (build.rs).
fn symbol_entpacken(t: &[(usize, usize)], i: usize, g: u32) -> Rgba {
    let n = (g * g) as usize;
    let (a, l) = t[i];
    #[cfg(not(target_os = "espidf"))]
    assert!(l > 0, "Symbol {i} fehlt in GEBRAUCHT (desktop/build.rs)");
    let px = kolibri::dekoder::inflate(&erzeugt::SYMBOLE_BLOB[a..a + l], 1 + 4 * n)
        .ok()
        .and_then(|d| {
            let (&f, d) = d.split_first()?;
            if f == 0 {
                return (d.len() == 4 * n).then(|| d.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect());
            }
            let (farben, d) = d.split_at_checked(4 * usize::from(f))?;
            let farbe = |k: &u8| u32::from_le_bytes(core::array::from_fn(|j| farben.get(j * usize::from(f) + usize::from(*k)).copied().unwrap_or(0)));
            (d.len() == n).then(|| d.iter().map(farbe).collect())
        })
        .unwrap_or_else(|| vec![0; n]);
    Rgba { w: g, h: g, px, delay: 0 }
}

/// Bereits skalierte Symbole (System-Heap; Skalieren kostet am Board viel
/// Zeit und verzögert das Neuzeichnen – währenddessen gehen Tipps verloren).
/// Nur im Kern-Abschnitt sperren: am Board legt `std::Mutex` sein
/// pthread-Objekt beim ersten Sperren im Heap des Aufrufers an – im
/// Programm-Heap wäre es nach dem Programmende weg (Absturz 22.11.).
static SYMBOL_CACHE: Mutex<Vec<Gemerktes>> = Mutex::new(Vec::new());

/// Bild `i` in Grösse `g`, zuletzt gebraucht um `t` (Hundertstelsekunden).
struct Gemerktes {
    i: usize,
    g: u32,
    t: u32,
    bild: Rgba,
}

/// Bild `i` in Grösse `g` im Zwischenspeicher (nur im Kern-Abschnitt oder
/// geschützt).
fn im_speicher<R>(i: usize, g: u32, f: impl FnOnce(&Rgba) -> R) -> Option<R> {
    let mut c = SYMBOL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let b = c.iter_mut().find(|b| b.i == i && b.g == g)?;
    // (auch in `sys::malen`: hier keine Systemfunktion)
    b.t = kern::zeit::hundertstel();
    Some(f(&b.bild))
}

/// Speicher knapp (`kern::glas::SPEICHER_KNAPP`): Bilder, die seit zwei
/// Sekunden niemand brauchte, freigeben – nach vielen Programmen liegt hier
/// ein halbes MB, das sonst dem nächsten Fenster fehlt. Jüngere bleiben: Wer
/// gerade zeichnet, hat sie eben bereitgelegt.
fn symbole_raeumen() -> bool {
    sperre_vorbereiten(&SYMBOL_CACHE);
    kern::kern_abschnitt(|| {
        let mut c = SYMBOL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        let (vorher, jetzt) = (c.len(), kern::zeit::hundertstel());
        c.retain(|b| jetzt.wrapping_sub(b.t) < 200);
        c.len() < vorher
    })
}

/// Liegen Bilder mitten im Pool der Programme, stehen sie den grossen im Weg:
/// eines beiseite rücken (`kern::glas::KLEINES_RUECKEN`). Neben drei Programmen
/// waren 5,7 MB frei, am Stück aber nur 1,4 (Waveshare 28.12.).
fn kleines_ruecken() -> bool {
    sperre_vorbereiten(&SYMBOL_CACHE);
    let symbole = || SYMBOL_CACHE.try_lock().is_ok_and(|mut c| c.iter_mut().any(|b| kern::im_pool_hoeher(&mut b.bild.px)));
    kern::kern_abschnitt(symbole) || crate::glassymbole::kacheln_ruecken() || crate::einstellungen::geraet_ruecken()
}

/// Symbol `i` in Grösse `g`.
/// Die Mutex der Standardbibliothek legt ihr Sperrobjekt beim ersten Sperren
/// an – im Heap dessen, der sperrt. Gemeinsame Mutexe deshalb zuerst im
/// Kern-Abschnitt sperren (Objekt im System-Heap); sonst läge es im Heap
/// eines Programms und zeigte nach dessen Ende ins Leere („failed to lock
/// mutex: Invalid argument“, Dauertest 26.11.).
pub(crate) fn sperre_vorbereiten<T>(m: &std::sync::Mutex<T>) {
    kern::kern_abschnitt(|| drop(m.lock()));
}

pub fn symbol(i: usize, g: u32) -> Rgba {
    // im Stil „KolibriOS“ weicher vergrössert, deshalb ein eigener Eintrag
    gemerkt(symbol_schluessel(i), g, || symbol_eigen(i, g))
}

/// Bild `i` in Grösse `g` aus dem Zwischenspeicher, sonst `erzeugen` und
/// merken.
pub fn gemerkt(i: usize, g: u32, erzeugen: impl FnOnce() -> Rgba) -> Rgba {
    // M8 (Dauertest 26.11.): die Kopie für das Programm entsteht in seinem
    // eigenen Heap (geschützter Abschnitt). Vorher im Kern-Abschnitt, also im
    // System-Heap – endete das Programm ohne Aufräumen (Startmenü nach dem
    // Start eines Programms), blieb sie liegen: 12 Symbole × 9216 Bytes je
    // Menü, ~1 MB je Stunde im Dauertest.
    sperre_vorbereiten(&SYMBOL_CACHE);
    // Review 27.11.: nur kopieren, wenn der eigene Heap die Kopie fasst –
    // sonst endete das Programm mit „Speicher voll“, während es die
    // gemeinsame Sperre hält (am Board bliebe sie für immer belegt); dann
    // ohne Zwischenspeicher neu entpacken
    // Glas-Symbole bringen ihren Schatten mit und sind bis 14 Punkte grösser
    let bytes = (kern::mass::punkte(g as i32 + 14) as usize).pow(2).saturating_mul(4);
    let passt = kern::sys::programm_passt_am_stueck(bytes + 4096);
    let gespeichert = if passt { kern::geschuetzt(|| im_speicher(i, g, Rgba::clone)) } else { None };
    if let Some(b) = gespeichert {
        return b;
    }
    let b = erzeugen();
    // in den gemeinsamen Zwischenspeicher eine eigene Kopie im System-Heap –
    // nur mit Reserve (eine Belegung im Kern-Abschnitt bricht bei leerem
    // System-Heap das ganze System ab; vorher geschah das mit der Meldung)
    if !kern::sys::system_belegung_moeglich(bytes) {
        return b;
    }
    kern::kern_abschnitt(|| {
        let _ = kern::glas::SPEICHER_KNAPP.set(symbole_raeumen);
        let _ = kern::glas::KLEINES_RUECKEN.set(kleines_ruecken);
        let mut c = SYMBOL_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if !c.iter().any(|b| b.i == i && b.g == g) {
            c.push(Gemerktes { i, g, t: kern::zeit::hundertstel(), bild: b.clone() });
        }
    });
    b
}

/// Schlüssel eines gewöhnlichen Symbols in [`gemerkt`].
pub(crate) fn symbol_schluessel(i: usize) -> usize {
    let i = i.min(erzeugt::SYMBOLE_ANZAHL - 1);
    match i {
        _ if kern::thema::oldschool() => i + 200_000,
        // jeden Tag ein anderes
        crate::symbole::KALENDER => i + 300_000 + 1000 * crate::symbole::tag() as usize,
        _ => i,
    }
}

/// Bild im Zwischenspeicher ansehen, ohne es zu kopieren; None, wenn es
/// (nicht mehr) da ist. Auch in `sys::malen` erlaubt.
pub fn gemerktes<R>(i: usize, g: u32, f: impl FnOnce(&Rgba) -> R) -> Option<R> {
    kern::kern_abschnitt(|| im_speicher(i, g, f))
}

/// Zwischenspeicher leeren (anderer Symbolsatz, anderes Design): die alten
/// Bilder braucht niemand mehr.
pub fn symbole_vergessen() {
    sperre_vorbereiten(&SYMBOL_CACHE);
    kern::kern_abschnitt(|| *SYMBOL_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Vec::new());
}

/// Symbol `i` in Grösse `g` nur im eigenen Heap, ohne den gemeinsamen
/// Zwischenspeicher (für Programme wie „Paare“, die viele verschiedene
/// Symbole zeigen – im System-Heap blieben sonst bis zu 20 Kopien liegen,
/// Lecktest 18.12.).
pub fn symbol_eigen(i: usize, g: u32) -> Rgba {
    let mut b = symbol_entpacken(&erzeugt::SYMBOLE_32, i.min(erzeugt::SYMBOLE_ANZAHL - 1), 32);
    if i == crate::symbole::KALENDER && !kern::thema::oldschool() {
        crate::symbole::tag_eintragen(&mut b.px, crate::symbole::tag());
    }
    let g = kern::mass::punkte(g as i32) as u32;
    if kern::thema::oldschool() && g != 32 {
        // im eigenen Massstab bleibt das Punktbild ein Punktbild, scharf
        // statt verwaschen
        return if kern::mass::display().eins() { kolibri::libimg::skalieren(&b, g, g, true) } else { crate::symbole::punktbild(&b, g) };
    }
    crate::symbole::skalieren(&b, g)
}

/// Bild mit Alpha (Gerätepunkte) über einen bekannten Untergrund `hg(x, y)` mischen und
/// zeichnen (Funktion 65 kennt kein Alpha).
pub fn bild_auf(b: &Rgba, x: i32, y: i32, hg: impl Fn(i32, i32) -> u32) {
    // Z81: der Kern mischt mit dem, was schon im Fenster steht
    let _ = hg;
    sys::malen(|z| z.bild_geraet(&b.px, b.w as i32, b.h as i32, x, y));
}

/// Knopf mit zentrierter Beschriftung (Schrift 8×16).
pub fn knopf_mit_text(id: u32, x: i32, y: i32, w: i32, h: i32, farbe: u32, beschriftung: &str, tf: u32) {
    sys::knopf((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, id, farbe);
    let n = beschriftung.chars().count() as i32 * 8;
    text(x + (w - n) / 2, y + (h - 16) / 2, beschriftung, tf);
}

fn text(x: i32, y: i32, t: &str, farbe: u32) {
    sys::text(
        (x as u32) << 16 | y as u32 & 0xFFFF,
        0x3000_0000 | farbe & 0xFF_FFFF,
        t.as_bytes(),
        t.chars().count() as u32,
        0,
    );
}

pub fn bildschirm() -> (i32, i32) {
    let g = sys::bildschirmgroesse();
    ((g >> 16) as i32 + 1, (g & 0xFFFF) as i32 + 1)
}

/// Spieldaten von Doom/Quake (Shareware von id Software, nicht in ESP32-OS):
/// Beide lesen sie bei jedem Start von der SD-Karte. Frühere Versionen
/// kopierten `DOOM1.WAD` auf die interne Partition; die Kopie gilt weiter.
pub const DOOM_WAD: [&str; 2] = ["/sys/doom/DOOM1.WAD", "/sd0/1/ESP32-OS/doom/DOOM1.WAD"];
pub const QUAKE_PAK: &str = "/sd0/1/ESP32-OS/quake/pak0.pak";

/// Hinweis (Titel, Text), wenn die Spieldaten von `id` fehlen.
pub fn spieldaten_fehlen(id: konsole::SpielId) -> Option<(&'static str, String)> {
    // Entwicklungs-Build (S5-Nachweis): Erststart nachstellen, ohne die
    // vorhandenen Spieldaten anzufassen – gesucht wird in einem leeren
    // Testordner
    let test = option_env!("ESP32OS_SPIELDATEN_TEST").is_some();
    let da = |p: &str| {
        crate::dateimanager::art(&if test {
            p.replace("/ESP32-OS/", "/ESP32-OS/Spieldaten_Test/").replace("/sys/", "/sys/Spieldaten_Test/")
        } else {
            p.to_string()
        }) == Some(false)
    };
    match id {
        konsole::SpielId::Doom if !DOOM_WAD.iter().any(|p| da(p)) => Some(spieldaten_hinweis(id, false)),
        konsole::SpielId::Quake if !da(QUAKE_PAK) => Some(spieldaten_hinweis(id, false)),
        _ => None,
    }
}

/// NVS-Schlüssel: das Spiel-Programm (Doom/Quake) konnte seine Spieldaten
/// nicht laden (beschädigt, abgeschnitten) und ist in den Desktop zurück –
/// der Desktop zeigt beim Start den Hinweis (`spieldaten_hinweis(id, true)`).
pub const SPIEL_FEHLER_SCHLUESSEL: &str = "spiel_fehler";

/// Hinweis (Titel, Text) zu den Spieldaten von Doom/Quake; `unbrauchbar`:
/// die Datei war da, liess sich aber nicht laden.
pub fn spieldaten_hinweis(id: konsole::SpielId, unbrauchbar: bool) -> (&'static str, String) {
    let (name, datei, ordner) =
        if id == konsole::SpielId::Quake { ("Quake", "pak0.pak", "quake") } else { ("Doom", "DOOM1.WAD", "doom") };
    if unbrauchbar {
        let text = match kern::sprache::aktuell() {
            kern::sprache::Sprache::Deutsch => format!(
                "{name} konnte {datei} nicht laden (beschädigt oder unvollständig). Shareware von id Software, nicht in ESP32-OS; nur unverändert und kostenlos weitergeben. Datei neu nach ESP32-OS/{ordner}/ auf die SD-Karte legen."
            ),
            kern::sprache::Sprache::Englisch => format!(
                "{name} could not load {datei} (damaged or incomplete). Shareware by id Software, not in ESP32-OS; pass on only unchanged and free of charge. Put the file again in ESP32-OS/{ordner}/ on the SD card."
            ),
        };
        return (kern::sprache::t("Game data unusable", "Spieldaten unbrauchbar"), text);
    }
    let text = match kern::sprache::aktuell() {
        kern::sprache::Sprache::Deutsch => format!(
            "{name} braucht {datei} (Shareware von id Software, nicht in ESP32-OS enthalten; darf nur unverändert und kostenlos weitergegeben werden). Lege die Datei auf die SD-Karte nach ESP32-OS/{ordner}/."
        ),
        kern::sprache::Sprache::Englisch => format!(
            "{name} needs {datei} (shareware by id Software, not included in ESP32-OS; may only be passed on unchanged and free of charge). Put the file on the SD card in ESP32-OS/{ordner}/."
        ),
    };
    (kern::sprache::t("Game data missing", "Spieldaten fehlen"), text)
}

use core::sync::atomic::Ordering::SeqCst as R;

pub use crate::leiste::{KNOPF_MEHR, wlan_stand};
pub(crate) use crate::startmenue::menue_starten;
pub use crate::startmenue::{MENUE_MAX, ORDNER, menue_eintrag_mitte, menue_eintrag_mitte_in, ordner_weg};

/// Mitte des Eintrags `i` in der Taskleiste (Tests, Autopilot; die Zahl der
/// Fenster spielt seit Z81 keine Rolle mehr).
pub fn fenster_eintrag_mitte(i: usize, _anzahl: usize) -> (i32, i32) {
    crate::leiste::fenster_eintrag_mitte(i)
}

/// Z154: zuletzt gestartetes Programm (PID) und wann (1/100 s).
static EBEN: (core::sync::atomic::AtomicU32, core::sync::atomic::AtomicU32) =
    (core::sync::atomic::AtomicU32::new(0), core::sync::atomic::AtomicU32::new(0));

/// Z154: Ist das Programm schon offen, nach vorn damit – auf dem kleinen
/// Bildschirm verdeckte ein zweites Fenster nur das erste. Auch der zweite Tipp
/// eines Doppeltipps öffnet keines, solange das Programm noch startet. Im Stil
/// „KolibriOS“ startet es wie früher jedes Mal neu, bis auf die Uhr: In der
/// Leiste läuft vielleicht noch ihr Timer.
fn schon_offen(programm: &str) -> bool {
    if kern::thema::oldschool() && programm != "uhr" || programm.starts_with('@') || !anwendungen().iter().any(|a| a.programm == programm) {
        return false;
    }
    if crate::leiste::nach_vorn(programm) {
        crate::konfig::zuletzt_merken(programm);
        return true;
    }
    let pid = EBEN.0.load(R);
    sys::zeitzaehler().wrapping_sub(EBEN.1.load(R)) < 300
        && kern::liste().iter().any(|p| p.pid == pid && p.name == programm && !p.endet)
        && kern::fenster::noch_ohne_fenster(pid)
}

/// Programm starten (wie Funktion 70.7 mit /sys/<name>); ist es schon offen,
/// nach vorn holen.
pub fn starten(programm: &str) {
    if !schon_offen(programm) {
        neu_starten(programm);
    }
}

/// Programm mit Parameter starten. Geht es nicht, sagt eine Meldung, warum
/// und was hilft – ein Tipp, auf den nichts geschieht, wirkt kaputt.
pub(crate) fn starten_mit(programm: &str, parameter: &str) -> i32 {
    if programm == "musik" && crate::musik::spielen(parameter) {
        return 0;
    }
    let los = || kern::datei::starten(&format!("/sys/{programm}"), parameter);
    // Startmenü und Suche schliessen ohnehin gleich. Ein grosses Programm
    // räumt am Waveshare erst bis zu 1 s lang Platz frei, und so lange stand
    // das Menü nach dem Tipp noch da (28.12.): Es geht vorher
    let ich = kern::eigene_pid();
    let menue = kern::liste().iter().any(|p| Some(p.pid) == ich && matches!(p.name, "@menu" | "@suche"));
    if menue && kern::programme().iter().any(|e| e.name == programm && e.heap() >= 4096) {
        sys::fenster_weg();
    }
    let mut r = los();
    // Fehlt der Speicher trotzdem, warten sie, bis auch ihr Bild fort ist (am
    // Waveshare 1,4 bis 1,6 MB)
    if r == -30 && menue {
        sys::fenster_weichen();
        r = los();
    }
    if r < 0 {
        sys::debug_text(&format!("Start {programm}: Fehler {}", -r));
        melden(kern::sprache::t("Program not started", "Programm nicht gestartet"), &startfehler(name_von(programm), r, groesstes(programm)));
    }
    r
}

/// Eine Adresse im Browser zeigen; ist er offen, kommt er damit nach vorn.
pub fn im_browser(adresse: &str) {
    if crate::leiste::offen("browser") {
        // (den Browser gibt es nur mit 32 Bit)
        #[cfg(target_pointer_width = "32")]
        netsurf::adresse_uebergeben(adresse);
        crate::leiste::nach_vorn("browser");
    } else {
        starten_mit("browser", adresse);
    }
}

/// Name eines Programms, wie er auf dem Desktop steht.
fn name_von(programm: &str) -> &str {
    anwendungen().into_iter().find(|a| a.programm == programm).map_or_else(|| crate::taskmanager::anzeige(programm), |a| a.name())
}

/// Offenes Programm mit dem grössten Bereich: Es zu schliessen hilft am
/// meisten. Das eigene nur, wenn es sonst keines gibt.
fn groesstes(ausser: &str) -> Option<&'static str> {
    let ich = kern::eigene_pid();
    let offen = kern::liste().into_iter().filter(|p| !p.endet && !p.name.starts_with('@') && p.name != ausser);
    offen.max_by_key(|p| (Some(p.pid) != ich, p.heap_groesse)).map(|p| name_von(p.name))
}

/// Text zur Rückgabe von `datei::starten`; `anderes`: Das könnte man schliessen.
fn startfehler(name: &str, r: i32, anderes: Option<&str>) -> String {
    use kern::sprache::t;
    match r {
        -30 => {
            let was = t("There isn't enough free memory for “{}”.", "Für „{}“ ist zu wenig Speicher frei.").replace("{}", name);
            let rat = match anderes {
                Some(a) => t("Close “{}” and try again.", "Schliesse „{}“ und versuche es noch einmal.").replace("{}", a),
                None => t("Restart the device and try again.", "Starte das Gerät neu und versuche es noch einmal.").to_string(),
            };
            format!("{was}\n{rat}")
        }
        -32 => t("Too many programs are open. Close one and try again.", "Es sind zu viele Programme offen. Schliesse eines und versuche es noch einmal.").to_string(),
        r if r == -(kern::datei::NICHT_GEFUNDEN as i32) => t("“{}” isn't on this device.", "„{}“ gibt es auf diesem Gerät nicht.").replace("{}", name),
        r => format!("{} ({})", t("“{}” didn't start. Restart the device and try again.", "„{}“ ist nicht gestartet. Starte das Gerät neu und versuche es noch einmal.").replace("{}", name), -r),
    }
}

/// Wann die Rückfrage kam, dass etwas noch offen ist (1/100 s; 0 = keine).
static GEFRAGT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// … und die, dass es im Spiel nicht klingelt. (Da ist noch nichts
/// geschlossen: Der zweite Tipp überspringt nur sie.)
static WECKER_GEFRAGT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn eben(wann: u32) -> bool {
    wann != 0 && sys::zeitzaehler().wrapping_sub(wann) < 1500
}

fn eben_gefragt() -> bool {
    eben(GEFRAGT.load(R))
}

/// Vor einem Neustart (auch in ein Spiel): Programme schliessen wie mit dem X,
/// dabei sichern sie Ungespeichertes. false = noch nicht: Eines fragt nach,
/// oder in einem alten Spiel ([`crate::uhr::SPIEL_KLINGELT`]) bliebe der Wecker
/// still. Das steht dann in einer Mitteilung,
/// und ein zweiter Tipp startet trotzdem.
pub(crate) fn bereit_zum_neustart(spiel: Option<konsole::SpielId>) -> bool {
    if crate::konfig::AUTOPILOT_AKTIV.load(R) {
        return true;
    }
    if [&GEFRAGT, &WECKER_GEFRAGT].into_iter().map(|w| w.load(R)).any(|w| w != 0 && crate::doppeltipp(w)) {
        return false;
    }
    let egal = eben(WECKER_GEFRAGT.swap(0, R));
    if eben(GEFRAGT.swap(0, R)) {
        return true;
    }
    let fragen = |wann: &core::sync::atomic::AtomicU32, titel: &str, text: &str| {
        wann.store(sys::zeitzaehler().max(1), R);
        let _ = kern::datei::starten("/sys/@notify", &format!("\"{titel}\n{text}\" -tW"));
        false
    };
    let still = |id: konsole::SpielId| crate::uhr::SPIEL_KLINGELT.load(R) >> id.als_u8() & 1 == 0;
    if let Some(was) = spiel.filter(|&id| !egal && still(id)).and_then(|_| crate::uhr::klingelt_bald(180)) {
        return fragen(&WECKER_GEFRAGT, &was, kern::sprache::t("Games keep it silent. Tap again to play anyway.", "Im Spiel klingelt es nicht. Nochmals tippen startet trotzdem."));
    }
    let ich = kern::eigene_pid();
    let mut alle = sys::fenster_liste();
    // Eine Uhr in der Leiste hat nichts zu sichern, und ein zweites X beendete
    // sie samt dem Timer, der danach weiterlaufen soll
    let uhr = kern::liste().iter().find(|p| p.name == "uhr" && !p.endet).map(|p| p.pid);
    alle.retain(|f| Some(f.pid) != ich && f.ebene == 0 && !(f.minimiert && Some(f.pid) == uhr));
    alle.iter().for_each(|f| crate::leiste::schliessen(f.slot));
    let mut titel = String::new();
    for i in 0..600 {
        let (programme, fenster) = (kern::liste(), sys::fenster_liste());
        let lebt = |pid| programme.iter().any(|p| p.pid == pid && !p.endet && !p.name.starts_with('@'));
        // (die Uhr legt sich beim X selbst in die Leiste: Sie hält nichts
        // auf. Was schon dort lag, sichert wie jedes andere)
        let lag = |pid| alle.iter().any(|f| f.pid == pid && f.minimiert);
        let offen = fenster.iter().find(|f| f.ebene == 0 && lebt(f.pid) && (!f.minimiert || lag(f.pid)) && alle.iter().any(|a| a.pid == f.pid));
        // Der Browser nimmt sein Fenster gleich weg und sichert erst dann
        // (am Board bis 4,7 s)
        let sichert = alle.iter().any(|a| lebt(a.pid) && !fenster.iter().any(|f| f.pid == a.pid));
        match offen {
            None if !sichert => return true,
            Some(f) if i >= 300 => {
                titel = f.titel.chars().filter(|c| *c != '"').take(40).collect();
                break;
            }
            _ => sys::warten(1),
        }
    }
    if titel.is_empty() {
        return true;
    }
    fragen(&GEFRAGT, &titel, kern::sprache::t("is still open. Tap again to restart anyway.", "ist noch offen. Nochmals tippen startet trotzdem neu."))
}

/// Erst alles schliessen und sichern lassen, dann neu starten; false = etwas
/// Offenes wartet noch auf eine Antwort.
pub(crate) fn neustart_sanft() -> bool {
    let geht = bereit_zum_neustart(None);
    if geht {
        neustart();
    }
    geht
}

/// Alles Eigene im Gerät löschen, dann startet es neu.
pub(crate) fn werkszustand() {
    if let Some(h) = haken() {
        (h.werkszustand)();
    }
}

/// Neu starten, ohne zu fragen.
pub(crate) fn neustart() {
    let _ = crate::konfig::uhr_sichern();
    crate::konfig::weiterlaufen_merken();
    let _ = crate::konfig::sichern();
    if let Some(h) = haken() {
        (h.neustart)();
    }
}

/// Programm starten, auch wenn es schon offen ist.
pub(crate) fn neu_starten(programm: &str) {
    if programm == "@menu" {
        crate::startmenue::umschalten();
        return;
    }
    match programm {
        // Autopilot: Spiele nur, wenn der Ablauf nach dem Neustart weitermachen
        // kann (Extremtest: Wiederaufsetzpunkte `!weiter`)
        p if p.starts_with("@spiel_")
            && crate::konfig::AUTOPILOT_AKTIV.load(core::sync::atomic::Ordering::Relaxed)
            && !crate::konfig::AUTOPILOT_SPIELE.load(core::sync::atomic::Ordering::Relaxed) =>
        {
            sys::debug_text(&format!("Autopilot: Spielstart {p} unterdrückt"));
        }
        p if p.starts_with("@spiel_") => {
            let id = match &p[7..] {
                "pudding" => konsole::SpielId::Pudding,
                "wuerfelwelt" => konsole::SpielId::Wuerfelwelt,
                "doom" => konsole::SpielId::Doom,
                "quake" => konsole::SpielId::Quake,
                _ => {
                    sys::debug_text(&format!("Start {p}: unbekanntes Spiel"));
                    return;
                }
            };
            // Doom/Quake: Spieldaten sind nicht in ESP32-OS (Auftrag 12.8) –
            // fehlen sie, Hinweis mit Lizenz und Ablageort statt Neustart
            if let Some((titel, text)) = spieldaten_fehlen(id) {
                sys::debug_text(&format!("Spiel {id:?}: Spieldaten fehlen – Hinweis"));
                melden(titel, &text);
                return;
            }
            if !bereit_zum_neustart(Some(id)) {
                return;
            }
            sys::debug_text(&format!("Spiel starten: {id:?}"));
            crate::konfig::zuletzt_merken(p);
            let _ = crate::konfig::uhr_sichern();
            crate::konfig::weiterlaufen_merken();
            let _ = crate::konfig::sichern();
            if let Some(h) = haken() {
                (h.spiel)(id.als_u8());
            }
        }
        "@spiele" => {
            menue_starten("spiele");
        }
        "@touchpad" => {
            let an = !sys::eingabe::touchpad();
            // Danach trifft ein Tipp nicht mehr, was unter dem Finger liegt
            let text = kern::sprache::t("The finger then moves a pointer, and a tap clicks there. Turn it off again under Start, System.", "Der Finger bewegt dann einen Zeiger, ein Tipp klickt dort. Ausschalten unter Start, System.");
            if !an || kern::thema::oldschool() || crate::dateimanager::fragen(kern::sprache::t("Touchpad mode", "Touchpad-Modus"), text, kern::sprache::t("Turn on", "Einschalten"), false) {
                let _ = crate::konfig::touchpad_setzen(an);
            }
        }
        "@sperren" => crate::sperre::sperren(),
        "@ruhe" => {
            // von Hand schlafen gelegt: gleich gesperrt, nicht erst nach der Zeit
            if crate::sperre::MODUS.load(core::sync::atomic::Ordering::Relaxed) & crate::sperre::SPERRE_AN != 0 {
                crate::sperre::sperren();
            }
            crate::konfig::RUHE_JETZT.store(true, core::sync::atomic::Ordering::Relaxed);
        }
        "@mehr" => {
            menue_starten("mehr");
        }
        "@system" => {
            menue_starten("system");
        }
        "@netz" => {
            menue_starten("netz");
        }
        "@neustart" => {
            let text = kern::sprache::t("Open programs are closed.", "Offene Programme werden geschlossen.");
            if !kern::thema::oldschool() && !eben_gefragt() && !crate::dateimanager::fragen(kern::sprache::t("Restart now?", "Jetzt neu starten?"), text, kern::sprache::t("Restart", "Neustart"), false) {
                return;
            }
            neustart_sanft();
        }
        #[cfg(feature = "experimental-hati-eapps")]
        "@hati-desktop" => {
            if let Err((stage, error)) = hati_eapps_desktop_sicherstellen() {
                sys::debug_text(&format!("HATi Panel: {stage} failed ({error})"));
                melden("HATi Panel", &format!("{stage} failed ({error}); see log"));
            }
        }
        p => {
            let r = starten_mit(p, "");
            if r > 0 {
                EBEN.1.store(sys::zeitzaehler(), R);
                EBEN.0.store(r as u32, R);
            }
            // Z54: für die Suche (nur Programme aus Menü/Desktop)
            if r >= 0 && !p.starts_with('@') && anwendungen().iter().any(|a| a.programm == p) {
                crate::konfig::zuletzt_merken(p);
            }
            if r < 0 {
                sys::debug_text(&format!("Start {p}: Fehler {}", -r));
                // Q1: sichtbare, verständliche Meldung statt nur im Log
                // (vorher geschah beim Antippen scheinbar nichts)
                let name = anwendungen()
                    .into_iter()
                    .find(|a| a.programm == p)
                    .map_or(p.to_string(), |a| kern::sprache::t(a.titel, a.titel_de).to_string());
                melden(
                    kern::sprache::t("Program not started", "Programm nicht gestartet"),
                    &crate::dateimanager::startfehler(&name, r),
                );
            }
        }
    }
}

// ------------------------------------------------------------ Kontextmenü

/// Kontextmenü (liegt in `kolibri::dialog`, damit auch box_lib es nutzt).
pub use kolibri::dialog::kontextmenue;

// ------------------------------------------------------------ @start

/// Farbe des Startbilds – auch Füllfarbe des Panels beim Einschalten und
/// Hintergrund des Kerns am Board (Q2.2: vorher lila Panel, dann 166 ms
/// hellblauer Kern-Hintergrund 0x3A6EA5 ohne Fenster, dann schwarz, dann
/// dieses Dunkelblau).
pub const START_GRUND: u32 = 0x0E1A2B;

/// Logo des Startbilds, wenn [`startbild_vorbereiten`] schon lief.
static START_LOGO: Mutex<Option<Rgba>> = Mutex::new(None);

/// Schriften entpacken und das Logo rechnen, während das Board noch startet:
/// Dabei ist ein Kern frei, im Startbild fehlte die Zeit. Vorher muss der
/// Massstab des Displays feststehen.
pub fn startbild_vorbereiten() {
    let t0 = kern::zeit::nanos();
    kern::glatt::vorbereiten();
    let t_schrift = kern::zeit::nanos();
    *START_LOGO.lock().unwrap_or_else(|e| e.into_inner()) = Some(crate::logo::in_toenen(kern::mass::punkte(120), true));
    let ms = |a, b| (b - a) / 1_000_000;
    sys::debug_text(&format!("Startbild: vorbereitet (Schrift {} ms, Logo {})\n", ms(t0, t_schrift), ms(t_schrift, kern::zeit::nanos())));
}

/// So viel Speicher belegt, was [`startbild_vorbereiten`] angelegt hat.
pub fn startbild_belegt() -> usize {
    let logo = START_LOGO.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |b| 4 * b.px.len());
    kern::glatt::belegt() + logo
}

/// Während der Schreibtisch sein Bild rechnet: Schriftzeichen und
/// Symbolbilder, die er gleich braucht, in die gemeinsamen Zwischenspeicher
/// holen. Am Board kostete ihn das zwei Drittel seiner Zeit zum Zeichnen, und
/// hier wartet ein Kern. Die Symbole vom Ende her, er beginnt vorn.
fn vorwaermen(h: i32, weiter: impl Fn() -> bool) {
    let art = crate::symbole::ART.load(R);
    let programme = desktop_programme();
    let stand = crate::widgets::stand();
    let lage = lage(h, &stand);
    // Gezeichnet wird neben diesen Puffer: Es entstehen nur die Zeichen
    let mut neben = kern::grafik::Puffer::fuer_display(4, 4, 0);
    let z = &mut kern::grafik::Zeichner::neu(&mut neben);
    for (i, a) in programme.iter().enumerate().take_while(|_| weiter()) {
        if let Some((x, y, w, _)) = lage.app(i, a.programm) {
            ui::z_mitte(z, x + 1, y + 8 + SYM + 10, w - 2, ui::Schrift::Klein, a.name(), 0);
        }
    }
    for p in lage.plaetze(&stand).iter().take_while(|_| weiter()) {
        crate::widgets::vorwaermen(z, p.art(), p.l, &stand);
    }
    // Welches Bild ein Symbol hat, hängt am Hintergrund (hell oder dunkel,
    // Akzentfarbe). Die übrigen Darstellungen merkt sich niemand
    while !AUSSEHEN_DA.load(core::sync::atomic::Ordering::Acquire) {
        if !weiter() {
            return;
        }
        sys::warten(1);
    }
    if !matches!(art, crate::symbole::KLASSISCH | crate::symbole::GLAS..=crate::symbole::GLAS_BUNT) {
        return;
    }
    let kulisse = kern::glas::desktop();
    for (i, a) in programme.iter().enumerate().rev().take_while(|_| weiter()) {
        if let Some(l) = lage.app(i, a.programm) {
            crate::symbole::bereit_auf(symbol_farben(kulisse.as_deref(), l), art, a.symbol, SYM);
        }
    }
}

/// Farben fürs Symbol in der Zelle: über einer dunklen Stelle dunkle Kachel
/// und helles Zeichen.
fn symbol_farben(k: Option<&kern::glas::Kulisse>, (x, y, w, _): ui::Lage) -> &'static kern::thema::Farben {
    kern::thema::farben_ueber(k, (x + w / 2 - SYM / 2, y + 6, SYM, SYM))
}

#[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
fn hati_autostarts(
    panel: Result<bool, i32>,
    admin: Result<bool, i32>,
    mut starten: impl FnMut(bool),
    mut fehler: impl FnMut(bool, i32),
) {
    for (ist_admin, setting) in [(false, panel), (true, admin)] {
        match setting {
            Ok(true) => starten(ist_admin),
            Ok(false) => {}
            Err(error) => fehler(ist_admin, error),
        }
    }
}

/// Startbild (Logo und Name des Stils), danach Desktop und Taskleiste.
pub fn start() {
    let (w, h) = bildschirm();
    sys::pruefe_ereignis();
    // Q2.2: Fenster gleich in der Startfarbe (der Kern füllt den neuen
    // Fensterpuffer mit dieser Farbe – vorher schwarz bis zum Rechteck) und
    // vor dem Laden der Einstellungen (das liest den Flash und dauerte am
    // Board über 100 ms, so lange lag kein Fenster auf dem Schirm)
    let hg = START_GRUND;
    sys::fensterebene(2, u32::MAX, 1);
    sys::fenster((w - 1) as u32, (h - 1) as u32, 0x01_000000 | hg, 0, None);
    let t0 = sys::zeit_ns();
    // erst mit den Einstellungen steht fest, welches Logo gilt
    if !crate::konfig::GELADEN.load(R) {
        crate::konfig::laden_zum_start();
    }
    crate::konfig::GELADEN.store(false, R);
    #[cfg(feature = "hati")]
    crate::konfig::native_device_registrieren();
    #[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
    if crate::apps::discover().is_ok_and(|apps| {
        apps.iter().any(|app| {
            ["hati-gallery.eapp", "hati-camera.eapp", "hati-desktop.eapp", "hati-admin.eapp"]
                .iter()
                .any(|name| app.name.eq_ignore_ascii_case(name))
        })
    }) {
        if let Err((stage, error)) = hati_eapps_services_sicherstellen() {
            sys::debug_text(&format!("HATi app services: {stage} failed ({error})"));
        }
    }
    let t_laden = sys::zeit_ns();
    // gleich den Desktop: Er rechnet unter dem Startbild auf dem anderen Kern
    starten("@icon");
    let vorab = kern::kern_abschnitt(|| START_LOGO.lock().unwrap_or_else(|e| e.into_inner()).take());
    if kern::thema::oldschool() {
        crate::alt::startbild(w, h);
    } else {
        // auf dunklem Grund die hellen Töne, auch im hellen Design
        let logo = vorab.unwrap_or_else(|| crate::logo::in_toenen(kern::mass::punkte(120), true));
        bild_auf(&logo, (w - 120) / 2, h / 2 - 104, |_, _| hg);
        ui::mitte(0, h / 2 + 54, w, ui::Schrift::Riesig, NAME, 0xFFFFFF);
    }
    // O7 (Startzeit): Das Startbild bleibt nur, bis die Symbole gezeichnet
    // sind (vorher fest 1,2 s), höchstens 3 s
    let t_bild = sys::zeit_ns();
    starten("@tastatur");
    let zeichen = kern::umriss::gerastert();
    if !kern::thema::oldschool() {
        vorwaermen(h, || !ICON_GEZEICHNET.load(R) && sys::zeit_ns() - t_bild < 3_000_000_000);
    }
    let (t_warm, zeichen) = (sys::zeit_ns(), kern::umriss::gerastert().wrapping_sub(zeichen));
    // mindestens 0,5 s (das Startbild blitzt sonst nur auf; am Board dauern
    // die Symbole ohnehin länger)
    while (!ICON_GEZEICHNET.load(R) || sys::zeit_ns() - t_bild < 500_000_000) && sys::zeit_ns() - t_bild < 3_000_000_000 {
        sys::warten(2);
    }
    // Taskleiste erst jetzt (startet sofort; läge sonst über dem Startbild)
    starten("@taskbar");
    kolibri::libini::vorrat_loslassen();
    let ms = |a, b| (b - a) / 1_000_000;
    sys::debug_text(&format!("Startbild: Desktop bereit nach {} ms (davor Einstellungen {}, Logo {}; vorgewärmt bis {} ms, {zeichen} Byte Zeichen)", ms(t_bild, sys::zeit_ns()), ms(t0, t_laden), ms(t_laden, t_bild), ms(t_bild, t_warm)));
    // Z51 (Review): mit PIN gleich gesperrt – sonst umginge ein Neustart sie
    crate::sperre::beim_start();
    // Erster Start: Ersteinrichtung (P4)
    if crate::konfig::einrichtung_noetig() {
        sys::debug_text("Ersteinrichtung: startet\n");
        starten("ersteinrichtung");
    } else {
        sys::debug_text("Ersteinrichtung: schon erledigt\n");
        #[cfg(feature = "experimental-hati-eapps-no-autostart")]
        sys::debug_text("HATi autostart: disabled by firmware build\n");
        #[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
        hati_autostarts(
            crate::konfig::hati_autostart_geprueft(),
            crate::konfig::hati_admin_autostart_geprueft(),
            |admin| {
                if admin {
                    let message = crate::einstellungen::hati_admin_starten(None);
                    sys::debug_text(&format!("HATi Admin autostart: {message}"));
                } else {
                    sys::fenster_entfernen();
                    if let Err((stage, error)) = hati_eapps_desktop_sicherstellen() {
                        sys::debug_text(&format!("HATi autostart: {stage} failed ({error})"));
                        melden("HATi autostart", &format!("{stage} failed ({error}); see log"));
                    }
                }
            },
            |admin, error| {
                let name = if admin { "HATi Admin autostart" } else { "HATi autostart" };
                sys::debug_text(&format!("{name}: setting read failed ({error})"));
                melden(name, "Could not read setting; see log");
            },
        );
    }
}

// ------------------------------------------------------------ @icon

/// Die Symbole des Desktops sind einmal gezeichnet (Startbild darf weg).
static ICON_GEZEICHNET: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Hintergrund, Farben und Schrift stehen; jetzt zeichnet der Schreibtisch.
static AUSSEHEN_DA: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Zelle 108 px breit: Beschriftung bis 13 Zeichen („Einstellungen“).
const ZELLE_W: i32 = 108;
const ZELLE_H: i32 = 84;
/// Z55: Lage der Desktop-Teile: das Raster aus `anordnung` (6 × 4 Zellen,
/// Widgets zwei Zellen breit). Mehr als 24 Programme stehen spaltenweise in
/// Zellen von 108 × 84.
pub(crate) enum Lage {
    Alt { zelle_h: i32, zeilen: i32 },
    Frei(crate::anordnung::Anordnung),
}

impl Lage {
    /// Rechteck (x, y, w, h) des `i`-ten Desktop-Programms.
    fn app(&self, i: usize, programm: &str) -> Option<(i32, i32, i32, i32)> {
        match self {
            Lage::Alt { zelle_h, zeilen } => {
                let (sp, ze) = (i as i32 / zeilen, i as i32 % zeilen);
                Some((8 + sp * ZELLE_W, 8 + ze * zelle_h, ZELLE_W, *zelle_h))
            }
            Lage::Frei(a) => {
                let &(t, c, r) = a.teile.iter().find(|t| matches!(t.0, Teil::App(p) if p == programm))?;
                Some(crate::anordnung::rechteck(t, c, r))
            }
        }
    }

    /// Kachel-Rechtecke der sichtbaren Widgets (x, y, w, h).
    fn widgets(&self) -> Vec<(crate::widgets::Kachel, (i32, i32, i32, i32))> {
        match self {
            Lage::Alt { .. } => Vec::new(),
            Lage::Frei(a) => {
                let breite = if kern::thema::oldschool() { crate::alt::WIDGET_W } else { crate::widgets::BREITE };
                a.teile
                    .iter()
                    .filter_map(|&(t, c, r)| match t {
                        Teil::Widget(k) => {
                            let (x, y, w, h) = crate::anordnung::rechteck(t, c, r);
                            Some((k, (x + (w - breite) / 2, y + KACHEL_LUFT / 2, breite, h - KACHEL_LUFT)))
                        }
                        _ => None,
                    })
                    .collect()
            }
        }
    }

    /// Z110: Widgets mit denen, die dahinter liegen.
    fn plaetze(&self, stand: &crate::widgets::Stand) -> Vec<Platz> {
        let mut v: Vec<Platz> = self.widgets().into_iter().map(|(k, l)| Platz { l, arten: vec![k], oben: 0 }).collect();
        if !kern::thema::oldschool() {
            for k in stand.sichtbar() {
                if !v.iter().any(|p| p.arten.contains(&k))
                    && let Some(p) = v.iter_mut().rev().find(|p| p.arten[0].zeilen() == k.zeilen())
                {
                    p.arten.push(k);
                }
            }
        }
        let oben = OBEN.load(R);
        for p in &mut v {
            p.oben = p.arten.iter().position(|a| a.bit() & oben != 0).unwrap_or(0);
        }
        v
    }
}

fn native_lagen(lage: &Lage, anzahl_apps: usize, anzahl_native: usize, w: i32, h: i32) -> Vec<ui::Lage> {
    if anzahl_native == 0 {
        return Vec::new();
    }
    match lage {
        Lage::Alt { zelle_h, zeilen } => (0..anzahl_native)
            .filter_map(|i| {
                let i = anzahl_apps + i;
                let (x, y) = (8 + i as i32 / zeilen * ZELLE_W, 8 + i as i32 % zeilen * zelle_h);
                (x + ZELLE_W <= w && y + zelle_h <= h - LEISTE_H).then_some((x, y, ZELLE_W, *zelle_h))
            })
            .collect(),
        Lage::Frei(anordnung) => {
            use crate::anordnung::{SPALTEN, ZEILEN, rechteck};
            let mut belegt = vec![false; (SPALTEN * ZEILEN) as usize];
            for &(teil, c, r) in &anordnung.teile {
                for y in r..r + teil.hoehe() {
                    for x in c..c + teil.breite() {
                        belegt[(y * SPALTEN + x) as usize] = true;
                    }
                }
            }
            let mut lagen = Vec::new();
            for c in 0..SPALTEN {
                for r in 0..ZEILEN {
                    let index = (r * SPALTEN + c) as usize;
                    if belegt[index] {
                        continue;
                    }
                    belegt[index] = true;
                    lagen.push(rechteck(Teil::App(""), c, r));
                    if lagen.len() == anzahl_native {
                        return lagen;
                    }
                }
            }
            lagen
        }
    }
}

/// Z110: Platz für ein Widget auf dem Desktop. Was keinen eigenen findet,
/// liegt hinter dem letzten gleich grossen; Wischen blättert.
struct Platz {
    l: ui::Lage,
    /// das erste hat den Platz (auch beim Anordnen)
    arten: Vec<crate::widgets::Kachel>,
    /// zu sehen
    oben: usize,
}

/// Welche Widgets in ihrem Stapel oben liegen (Bits wie `widgets::AN`).
static OBEN: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0);
/// Dieselben Bits in den Einstellungen: Nach einem Neustart (auch nach jedem
/// Spiel) liegt wieder oben, was der Nutzer dorthin geblättert hat.
const SCHLUESSEL_OBEN: &str = "widget_top";
/// Liegen irgendwo Widgets übereinander?
pub static STAPEL_DA: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

impl Platz {
    fn art(&self) -> crate::widgets::Kachel {
        self.arten[self.oben]
    }

    /// Kachel zeichnen, bei einem Stapel mit Punkten am rechten Rand.
    fn malen(&self, stand: &crate::widgets::Stand, k: Option<&kern::glas::Kulisse>) {
        crate::widgets::malen(self.art(), self.l, stand, k);
        sys::malen(|z| self.punkte(z, k));
    }

    fn punkte(&self, z: &mut kern::grafik::Zeichner<'_>, k: Option<&kern::glas::Kulisse>) {
        let n = self.arten.len() as i32;
        if n < 2 {
            return;
        }
        let (x, y, w, h) = self.l;
        // der gewählte ist länglich
        let (px, mut py) = (x + w - 10, y + (h - (n * 5 + 6 + (n - 1) * 4)) / 2);
        let foto = self.art() == crate::widgets::Kachel::Foto;
        let (farbe, blass) = if foto { (0xFFFFFF, 140) } else { (kern::thema::farben_ueber(k, self.l).text, 90) };
        if foto {
            // auch auf einem weissen Bild zu sehen
            ui::z_schleier(z, (px - 4, py - 5, 13, n * 9 + 12), 6, (0, 110));
        }
        for i in 0..n {
            let (hoch, a) = if i == self.oben as i32 { (11, 230) } else { (5, blass) };
            ui::z_schleier(z, (px, py, 5, hoch), 2, (farbe, a));
            py += hoch + 4;
        }
    }
}

/// Z110: im Stapel unter (x, y) blättern: +1 = nächstes (von unten herein).
fn stapel_blaettern(h: i32, stand: &crate::widgets::Stand, (mx, my): (i32, i32), dir: i32) {
    let plaetze = lage(h, stand).plaetze(stand);
    let Some(mut p) = plaetze
        .into_iter()
        .find(|p| p.arten.len() > 1 && (p.l.0..p.l.0 + p.l.2).contains(&mx) && (p.l.1..p.l.1 + p.l.3).contains(&my))
    else {
        return;
    };
    let alt = p.art();
    p.oben = (p.oben as i32 + dir).rem_euclid(p.arten.len() as i32) as usize;
    let alle = p.arten.iter().fold(0, |b, a| b | a.bit());
    OBEN.store(OBEN.load(R) & !alle | p.art().bit(), R);
    let kulisse = kern::glas::desktop();
    let k = kulisse.as_deref();
    if let Some(k) = k.filter(|_| kern::fenster::BEWEGUNG.load(R)) {
        stapel_schieben(&p, alt, stand, k, dir);
    }
    sys::neuzeichnen(3);
    p.malen(stand, k);
    sys::neuzeichnen(2);
    sys::debug_text(&format!("Stapel: {:?}\n", p.art()));
}

/// Die alte Kachel weicht nach oben (`dir` 1) bzw. unten, die neue folgt.
fn stapel_schieben(
    p: &Platz,
    alt: crate::widgets::Kachel,
    stand: &crate::widgets::Stand,
    k: &kern::glas::Kulisse,
    dir: i32,
) {
    const DAUER_MS: u64 = 240;
    let (x, y, w, h) = p.l;
    let bild = |art| {
        crate::widgets::malen(art, p.l, stand, Some(k));
        let mut p = kern::grafik::Puffer::fuer_display(w as usize, h as usize, 0);
        sys::malen(|z| z.lesen_in(x, y, &mut p));
        p
    };
    // der Bildschirm zeigt erst das fertige Fenster (12.2)
    sys::neuzeichnen(3);
    let bilder = [bild(alt), bild(p.art())];
    let weg = kern::mass::display().laenge(h + crate::widgets::RAND);
    let t0 = sys::zeit_ns();
    sys::malbereich(Some(p.l));
    loop {
        let t = (sys::bild_zeit().saturating_sub(t0) as f32 / (DAUER_MS * 1_000_000) as f32).min(1.0);
        // schnell los, weich an; in Gerätepunkten
        let s = weg - (weg as f32 * (1.0 - t) * (1.0 - t)).round() as i32;
        sys::malen(|z| {
            k.einsetzen(z, p.l, (0, 0));
            for (bild, dy) in [(&bilder[0], -s), (&bilder[1], weg - s)] {
                z.versetzt((0, dir * dy), |z| z.puffer_rund(bild, x, y, crate::widgets::RUND));
            }
            p.punkte(z, Some(k));
        });
        sys::neuzeichnen(2);
        if t >= 1.0 {
            break;
        }
        sys::warten_bild();
        sys::neuzeichnen(3);
    }
    sys::malbereich(None);
}

/// Z110: ein Wisch auf dem Desktop blättert einmal, auch ein langer.
#[derive(Default)]
struct Wisch {
    weg: i32,
    nr: u32,
    /// letzte Bewegung (1/100 s; das Mausrad kennt keine Wische)
    zuletzt: u32,
    fertig: bool,
}

impl Wisch {
    /// `dy` Punkte weiter; liefert die Richtung, sobald es reicht.
    fn dazu(&mut self, dy: i32) -> Option<i32> {
        let (jetzt, nr) = (sys::zeitzaehler(), sys::wisch_nr());
        if nr != self.nr || jetzt.wrapping_sub(self.zuletzt) > 60 {
            (self.weg, self.fertig, self.nr) = (0, false, nr);
        }
        self.zuletzt = jetzt;
        self.weg += dy;
        if self.fertig || self.weg.abs() < 20 {
            return None;
        }
        self.fertig = true;
        Some(self.weg.signum())
    }
}

/// Ereignisse des Desktops: Neuzeichnen und Knöpfe; Wischen nur, wo es
/// Stapel gibt (nicht im Stil „KolibriOS“). Bit 31: keine Maus, solange ein
/// anderes Fenster aktiv ist.
fn icon_maske() -> u32 {
    if kern::thema::oldschool() { 0x05 } else { 0x8000_0025 }
}

/// Anordnung aus Symbolen (Programme, Ordner), sichtbaren Widgets und der
/// gespeicherten Lage.
fn anordnung_berechnen(symbole: &[Teil], stand: &crate::widgets::Stand) -> crate::anordnung::Anordnung {
    let widgets: Vec<crate::widgets::Kachel> =
        crate::widgets::kacheln(stand, 0, 1 << 20).into_iter().map(|l| l.0).collect();
    crate::anordnung::Anordnung::berechnen(symbole, &widgets, &crate::anordnung::lesen(&crate::konfig::anordnung()))
}

/// Z125: Zellen des Desktops, in denen nichts liegt.
pub(crate) fn freie_zellen() -> i32 {
    let symbole = crate::ordner::teile(&desktop_programme());
    anordnung_berechnen(&symbole, &crate::widgets::stand()).freie()
}

/// Z125: Bildschirm-Mitte eines Ordners auf dem Desktop.
pub fn ordner_mitte(nr: u8) -> Option<(i32, i32)> {
    let (_, h) = bildschirm();
    let Lage::Frei(a) = lage(h, &crate::widgets::stand()) else { return None };
    let &(t, c, r) = a.teile.iter().find(|t| t.0 == Teil::Ordner(nr))?;
    let (x, y, w, zh) = crate::anordnung::rechteck(t, c, r);
    Some((x + w / 2, y + zh / 2))
}

/// Der Desktop hat andere Symbole: neu zeichnen.
pub(crate) fn schreibtisch_neu() {
    if schreibtisch_da() {
        kern::fenster::neu_zeichnen(ICON_PID.load(R));
    }
}

/// Z55: Lage des Desktops (siehe [`Lage`]). Passen nicht alle Programme
/// ins Raster, stehen sie spaltenweise ohne Widgets.
pub(crate) fn lage(h: i32, stand: &crate::widgets::Stand) -> Lage {
    let symbole = crate::ordner::teile(&desktop_programme());
    let a = anordnung_berechnen(&symbole, stand);
    let zeilen = ((h - LEISTE_H - 8) / ZELLE_H).max(1);
    // Stil „KolibriOS“: ohne Widgets und eigene Anordnung spaltenweise wie
    // früher, solange alle zu sehen sind (Z125: es können mehr sein)
    let spalten = kern::thema::oldschool()
        && stand.sichtbar().is_empty()
        && crate::konfig::anordnung().is_empty()
        && symbole.len() as i32 <= zeilen * ((bildschirm().0 - 8) / ZELLE_W);
    if !spalten && a.teile.iter().filter(|t| !matches!(t.0, Teil::Widget(_))).count() == symbole.len() {
        return Lage::Frei(a);
    }
    Lage::Alt { zelle_h: ZELLE_H, zeilen }
}
const SYM: i32 = 48;

/// Senkrechter Verlauf `oben` → `unten` an Zeile `y` von `h`.
fn verlauf(oben: u32, unten: u32, y: i32, h: i32) -> u32 {
    let t = y.clamp(0, h) as u32 * 255 / h.max(1) as u32;
    let mix = |a: u32, b: u32, s: u32| ((a >> s & 255) * (255 - t) + (b >> s & 255) * t) / 255;
    mix(oben, unten, 16) << 16 | mix(oben, unten, 8) << 8 | mix(oben, unten, 0)
}

/// Bild füllend auf w×h skalieren und mittig beschneiden.
pub fn fuellend(b: &Rgba, w: u32, h: u32) -> Rgba {
    let s = (w as f32 / b.w as f32).max(h as f32 / b.h as f32);
    let (sw, sh) = (((b.w as f32 * s).ceil() as u32).max(w), ((b.h as f32 * s).ceil() as u32).max(h));
    let g = kolibri::libimg::skalieren(b, sw, sh, true);
    let (ox, oy) = ((sw - w) / 2, (sh - h) / 2);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let z = ((y + oy) * g.w + ox) as usize;
        px.extend(g.px[z..z + w as usize].iter().map(|p| p | 0xFF00_0000));
    }
    Rgba { w, h, px, delay: 0 }
}

/// Z79: wie [`fuellend`], aber gleich als RGB565 und ohne Zwischenbild – das
/// eines Hochformat-Fotos (640 × volle Höhe) sprengte den Heap von `@fotos`.
/// Verkleinern mittelt, Vergrössern glättet.
pub fn fuellend565(b: &Rgba, w: u32, h: u32) -> Vec<u16> {
    let mut aus = Vec::with_capacity((w * h) as usize);
    let mut zeile = vec![0; w as usize];
    for y in 0..h {
        fuellend_zeile(b, w, h, y, &mut zeile);
        aus.extend(zeile.iter().map(|&p| kern::grafik::zu565(p)));
    }
    aus
}

/// Quadrat mit `seite` logischen Punkten für [`kern::grafik::Zeichner::bild_rund`].
pub fn fuellend_quadrat(b: &Rgba, seite: i32) -> Vec<u16> {
    let s = kern::mass::punkte(seite) as u32;
    fuellend565(b, s, s)
}

/// Wie [`fuellend565`] als Puffer für `w` × `h` logische Punkte.
pub fn fuellend_puffer(b: &Rgba, w: i32, h: i32) -> kern::grafik::Puffer {
    let mut p = kern::grafik::Puffer { w: w.max(1) as usize, h: h.max(1) as usize, px: Vec::new(), mass: kern::mass::display() };
    p.px = fuellend565(b, p.gw() as u32, p.gh() as u32);
    p
}

/// Zeile `y` des Bilds, das `b` füllend auf `w` × `h` zeigt (0xRRGGBB).
pub fn fuellend_zeile(b: &Rgba, w: u32, h: u32, y: u32, zeile: &mut [u32]) {
    let (bw, bh) = (b.w as f32, b.h as f32);
    let schritt = (bw / w as f32).min(bh / h as f32);
    let (qx, qy) = ((bw - w as f32 * schritt) / 2.0, (bh - h as f32 * schritt) / 2.0);
    let punkt =
        |x: i32, y: i32| b.px[y.clamp(0, b.h as i32 - 1) as usize * b.w as usize + x.clamp(0, b.w as i32 - 1) as usize];
    for (x, aus) in zeile.iter_mut().enumerate().take(w as usize) {
        let (x0, y0) = (qx + x as f32 * schritt, qy + y as f32 * schritt);
        let mut s = [0f32; 3];
        let mut dazu = |c: u32, g: f32| {
            for (i, s) in s.iter_mut().enumerate() {
                *s += (c >> (8 * i) & 255) as f32 * g;
            }
        };
        if schritt > 1.0 {
            // höchstens 6 × 6 Stützstellen im Quellfeld
            let n = (schritt.ceil() as i32).clamp(2, 6);
            let g = 1.0 / (n * n) as f32;
            let f = |k: i32| (k as f32 + 0.5) / n as f32 * schritt;
            for j in 0..n {
                for i in 0..n {
                    dazu(punkt((x0 + f(i)) as i32, (y0 + f(j)) as i32), g);
                }
            }
        } else {
            let (fx, fy) = (x0 + 0.5 * schritt - 0.5, y0 + 0.5 * schritt - 0.5);
            let (ix, iy) = (fx.floor(), fy.floor());
            let (ax, ay) = (fx - ix, fy - iy);
            for (dx, dy, g) in
                [(0, 0, (1.0 - ax) * (1.0 - ay)), (1, 0, ax * (1.0 - ay)), (0, 1, (1.0 - ax) * ay), (1, 1, ax * ay)]
            {
                dazu(punkt(ix as i32 + dx, iy as i32 + dy), g);
            }
        }
        let k = |i: usize| (s[i] + 0.5) as u32 & 255;
        *aus = k(2) << 16 | k(1) << 8 | k(0);
    }
}

/// Z81: mitgelieferte Hintergrundbilder: (englisch, deutsch, hell, dunkel) –
/// gerechnet mit `werkzeuge/hintergruende_bauen.py`, je Display in seiner
/// Auflösung ([`motiv`]), gepackt mit `werkzeuge/packen.py`: So weiche JPEGs
/// werden damit noch um ein Sechstel kleiner.
pub static MOTIVE: [(&str, &str); 5] = [("Shells", "Schalen"), ("Dunes", "Dünen"), ("Forest", "Wald"), ("Graphite", "Graphit"), ("Feathers", "Federn")];

/// Die Bilder (hell, dunkel) je Massstab; am Board steht nur der eigene Satz
/// im Abbild.
type Motivsatz = [[&'static [u8]; 2]; 5];
macro_rules! motivsatz {
    ($m:expr, $ordner:literal) => {
        [
            motivsatz!($m, $ordner, "schalen"),
            motivsatz!($m, $ordner, "duenen"),
            motivsatz!($m, $ordner, "wald"),
            motivsatz!($m, $ordner, "graphit"),
            motivsatz!($m, $ordner, "federn"),
        ]
    };
    ($m:expr, $ordner:literal, $name:literal) => {
        [
            kern::mass::nur_fuer($m, include_bytes!(concat!("../daten/hintergrund/", $ordner, $name, "_hell.z"))),
            kern::mass::nur_fuer($m, include_bytes!(concat!("../daten/hintergrund/", $ordner, $name, "_dunkel.z"))),
        ]
    };
}
static MOTIVBILDER: [Motivsatz; 3] = [motivsatz!(Mass::EINS, ""), motivsatz!(Mass::FUENF_VIERTEL, "800x480/"), motivsatz!(Mass::ZWEI, "1280x720/")];

/// JPEG des Motivs `i` in der Auflösung des Displays.
fn motiv(i: usize, dunkel: bool) -> Vec<u8> {
    let satz = match kern::mass::display() {
        Mass::FUENF_VIERTEL => 1,
        Mass::ZWEI => 2,
        _ => 0,
    };
    kern::dicht::eingebaut(MOTIVBILDER[satz][i][usize::from(dunkel)]).unwrap_or_default()
}

/// Hintergrund als RGB565-Bild w × h: Motiv und Verlauf gerastert (weiche
/// Übergänge ohne Streifen), eigenes Bild wie beim Auswählen vorbereitet.
/// Lässt sich ein Bild nicht lesen, das erste Motiv.
pub fn hintergrund_puffer(hg: &crate::konfig::Hintergrund, dunkel: bool, w: i32, h: i32) -> kern::grafik::Puffer {
    hintergrund_in(hg, dunkel, w, h, &mut |n| vec![0; n])
}

/// Wie [`hintergrund_puffer`]; `platz` liefert den Speicher für `n` Punkte
/// (nur einmal gerufen).
fn hintergrund_in(hg: &crate::konfig::Hintergrund, dunkel: bool, w: i32, h: i32, platz: &mut dyn FnMut(usize) -> Vec<u16>) -> kern::grafik::Puffer {
    use crate::konfig::{Hintergrund, VERLAEUFE};
    use kern::glas::raster565;
    let mass = kern::mass::display();
    let (lw, lh) = (w.max(1) as usize, h.max(1) as usize);
    // ab hier Gerätepunkte
    let (w, h) = (mass.kante(lw as i32), mass.kante(lh as i32));
    let (bw, bh) = (w as usize, h as usize);
    let mut eigen = None;
    let motiv = match hg {
        Hintergrund::Verlauf(i) => {
            let v = VERLAEUFE[(*i).min(VERLAEUFE.len() - 1)];
            let alt = kern::thema::oldschool();
            let mut p = kern::grafik::Puffer { w: lw, h: lh, px: platz(bw * bh), mass };
            for (y, zeile) in p.px.chunks_exact_mut(bw).enumerate() {
                let c = verlauf(v.2, v.3, y as i32, h);
                if alt {
                    zeile.fill(kern::grafik::zu565(c));
                    continue;
                }
                for (x, p) in zeile.iter_mut().enumerate() {
                    *p = raster565((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32, x as i32, y as i32);
                }
            }
            return p;
        }
        // H4: Hat es nicht die Punkte dieses Displays, rechnet „@hintergrund“
        // es gerade um; so lange steht das erste Motiv da
        Hintergrund::Bild(_) if !mass.eins() => {
            let (sw, sh) = bildschirm();
            eigen = crate::konfig::hintergrund_passend(sw, sh);
            0
        }
        Hintergrund::Bild(datei) => {
            // Geht das Lesen einmal schief (Speicher, Karte), stünde sonst bis
            // zum Neustart ein fremdes Bild da
            for versuch in 0..3 {
                eigen = crate::konfig::hintergrund_jpeg();
                if eigen.is_some() {
                    break;
                }
                if let Some(b) = crate::konfig::hintergrund_roh() {
                    let mut p = kern::grafik::Puffer { w: lw, h: lh, px: platz(bw * bh), mass };
                    let mut zeile = vec![0u32; bw];
                    for (y, ziel) in p.px.chunks_exact_mut(bw).enumerate() {
                        fuellend_zeile(&b, w as u32, h as u32, y as u32, &mut zeile);
                        ziel.iter_mut().zip(&zeile).for_each(|(p, &q)| *p = kern::grafik::zu565(q));
                    }
                    return p;
                }
                sys::debug_text(&format!("Hintergrund {datei}: vorbereitetes Bild fehlt ({versuch})\n"));
                sys::warten(10);
            }
            0
        }
        Hintergrund::Motiv(i) => (*i).min(MOTIVE.len() - 1),
    };
    let mitgeliefert = if eigen.is_none() { self::motiv(motiv, dunkel) } else { Vec::new() };
    let daten = eigen.as_deref().unwrap_or(&mitgeliefert);
    // Vorschau: gleich klein entpacken (ein Viertel), das hält die Seite
    // „Personalisieren“ nicht auf
    let klein = (lw <= 160 && lh <= 90).then(|| kolibri::dekoder::verkleinert(|ab, p| { let q = daten.get(ab as usize..).unwrap_or(&[]); let n = q.len().min(p.len()); p[..n].copy_from_slice(&q[..n]); n }, (4 * bw * bh / 3) as u64, 1 << 20).ok().map(|v| v.bild)).flatten();
    // erst entpacken, dann den Puffer anlegen: der Dekoder braucht neben dem
    // Bild (900 KB) noch die Farbebenen (700 KB)
    if klein.is_none() && kolibri::dekoder::masse(daten) == Some((bw as u32, bh as u32)) {
        // genau so gross wie das Display: gleich an seinen Platz
        let mut p = kern::grafik::Puffer { w: lw, h: lh, px: platz(bw * bh), mass };
        if kolibri::dekoder::jpeg_gerastert(daten, bw, &mut p.px).is_ok() {
            return p;
        }
    }
    let dekoder_fehler = |e: kolibri::dekoder::Fehler| {
        sys::debug_text(&format!("Hintergrund: Dekodierung fehlgeschlagen: {e:?}\n"));
        None
    };
    let bild = klein.or_else(|| {
        if mass.eins() {
            return match kolibri::dekoder::dekodieren(daten) {
                Ok((_, mut v)) => v.pop().or_else(|| {
                    sys::debug_text("Hintergrund: Dekoder lieferte kein Bild\n");
                    None
                }),
                Err(e) => dekoder_fehler(e),
            };
        }
        // H4: anderes Display oder von früher: so gross, wie der Speicher es
        // erlaubt
        const GENUG: u64 = 900 << 10;
        let frei = sys::programm_speicher_frei().map_or(8 << 20, |f| (f as u64).saturating_sub(128 << 10));
        let lesen = |ab: u64, p: &mut [u8]| {
            let q = daten.get(ab as usize..).unwrap_or(&[]);
            let n = q.len().min(p.len());
            p[..n].copy_from_slice(&q[..n]);
            n
        };
        // (im kleinen Heap des Schreibtischs käme es unscharf heraus)
        if frei < GENUG && sys::system_platz_fuer(GENUG as usize / 2, GENUG as usize) {
            return kern::kern_abschnitt(|| kolibri::dekoder::verkleinert(lesen, u64::MAX, GENUG))
                .map(|v| Some(v.bild)).unwrap_or_else(dekoder_fehler);
        }
        kolibri::dekoder::verkleinert(lesen, u64::MAX, frei).map(|v| Some(v.bild)).unwrap_or_else(dekoder_fehler)
    });
    drop(eigen);
    // Im Massstab 1 wie bisher mit dem ganzen Zwischenbild, solange es in
    // den Programm-Heap passt. Ein natives Display kann aber auch bei
    // Massstab 1 sehr gross sein: dann wie bei H4 zeilenweise skalieren.
    let bild = bild.map(|b| {
        if (b.w, b.h) == (w as u32, h as u32) || !mass.eins() {
            return b;
        }
        let s = (w as f32 / b.w as f32).max(h as f32 / b.h as f32);
        let (sw, sh) = (((b.w as f32 * s).ceil() as usize).max(bw), ((b.h as f32 * s).ceil() as usize).max(bh));
        let zwischen = sw.checked_mul(sh).and_then(|n| n.checked_mul(4)).expect("Hintergrund-Zwischenbild zu gross");
        let gesamt = bw.checked_mul(bh).and_then(|n| n.checked_mul(4))
            .and_then(|n| n.checked_add(zwischen)).and_then(|n| n.checked_add(32 * 1024))
            .expect("Hintergrund-Speicherbedarf zu gross");
        let passt = sys::programm_speicher_groesster_block().is_none_or(|frei| frei >= zwischen)
            && sys::programm_speicher_frei().is_none_or(|frei| frei >= gesamt);
        if passt { fuellend(&b, w as u32, h as u32) } else { b }
    });
    let mut p = kern::grafik::Puffer { w: lw, h: lh, px: platz(bw * bh), mass };
    p.px.fill(kern::grafik::zu565(if dunkel { 0x141E32 } else { 0xC4D9F2 }));
    let raster = |q: u32, x: usize, y: usize| raster565((q >> 16 & 255) as i32, (q >> 8 & 255) as i32, (q & 255) as i32, x as i32, y as i32);
    if let Some(b) = bild.as_ref().filter(|b| (b.w, b.h) == (w as u32, h as u32)) {
        p.px.iter_mut().zip(&b.px).enumerate().for_each(|(i, (p, &q))| *p = raster(q, i % bw, i / bw));
    } else if let Some(b) = &bild {
        let mut zeile = vec![0u32; bw];
        for (y, ziel) in p.px.chunks_exact_mut(bw).enumerate() {
            fuellend_zeile(b, w as u32, h as u32, y as u32, &mut zeile);
            ziel.iter_mut().zip(&zeile).enumerate().for_each(|(x, (p, &q))| *p = raster(q, x, y));
        }
    }
    p
}

/// Allocate the desktop wallpaper on demand outside @icon's arena. Decode
/// temporaries are freed before return; the retained RGB565 buffer remains in
/// the global heap until the replacement no longer owns it.
fn hintergrund_global(
    hg: &crate::konfig::Hintergrund, dunkel: bool, w: i32, h: i32,
) -> Option<kern::grafik::Puffer> {
    let pixels = kern::mass::display().anzahl(w.max(1) as usize, h.max(1) as usize)?;
    let bytes = pixels.checked_mul(2)?;
    let reserve = bytes.checked_mul(2)?;
    if !sys::system_platz_fuer(reserve.checked_add(1024)?, reserve.checked_add(512 * 1024)?) {
        return None;
    }
    Some(kern::kern_abschnitt(|| hintergrund_puffer(hg, dunkel, w, h)))
}

/// H4: Das vorbereitete Hintergrundbild ist neu geschrieben: noch einmal
/// rechnen, auch wenn sich sonst nichts geändert hat.
static HINTERGRUND_NEU: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// H4: Das vorbereitete Bild hat nicht die Punkte dieses Displays (von früher
/// oder aus der Sicherung eines anderen Boards): Es entsteht einmal neu, aus
/// dem Original oder, wenn es das nicht mehr gibt, aus dem alten.
fn hintergrund_nachholen(hg: &crate::konfig::Hintergrund, w: i32, h: i32) {
    // (je Bild nur ein Versuch, sonst liefe es bei vollem Flash im Kreis)
    static VERSUCHT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    let crate::konfig::Hintergrund::Bild(pfad) = hg else { return };
    let kennung = pfad.bytes().fold(0x811C_9DC5u32, |a, b| (a ^ u32::from(b)).wrapping_mul(0x0100_0193));
    if kern::mass::display().eins() || crate::konfig::hintergrund_passt(w, h) || VERSUCHT.swap(kennung, R) == kennung {
        return;
    }
    if let Err(e) = kern::starte_name("@hintergrund") {
        sys::debug_text(&format!("Hintergrund: Start fehlgeschlagen ({e:?})\n"));
    }
}

/// Was „@hintergrund“ beim letzten Auftrag meldete (im System-Heap: das
/// Programm ist dann schon zu Ende).
static HINTERGRUND_FEHLER: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Bild `pfad` als eigenes Hintergrundbild vorbereiten und einsetzen. Es
/// auszupacken braucht mehrere MB; die reserviert nur „@hintergrund“ und nur
/// für diesen Augenblick. `warten` läuft zehnmal je Sekunde.
pub fn hintergrund_waehlen(pfad: &str, warten: &mut dyn FnMut()) -> Result<(), String> {
    let merken = |f: Option<String>| kern::kern_abschnitt(|| *HINTERGRUND_FEHLER.lock().unwrap_or_else(|e| e.into_inner()) = f);
    merken(Some(kern::sprache::t("Not enough memory", "Zu wenig Speicher").to_string()));
    let pid = kern::datei::starten("/sys/@hintergrund", pfad);
    if pid > 0 {
        while kern::ende_von(pid as u32).is_none() {
            sys::warten(10);
            warten();
        }
    }
    // (kopieren, solange die Sperre gilt; das Original gehört dem System)
    let f = HINTERGRUND_FEHLER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    f.map_or_else(|| if crate::konfig::hintergrund_setzen(crate::konfig::Hintergrund::Bild(pfad.to_string())) { Ok(()) } else { Err(String::new()) }, Err)
}

/// Programm „@hintergrund“ (unsichtbar): eigenes Hintergrundbild in den
/// Punkten dieses Displays vorbereiten, am liebsten aus dem Original. Mit
/// Pfad: für [`hintergrund_waehlen`].
pub fn hintergrund_programm() {
    let pfad = kern::argumente();
    if !pfad.is_empty() {
        let (w, h) = bildschirm();
        let fehler = match crate::bildbetrachter::laden(&pfad) {
            Ok(v) if crate::konfig::hintergrund_vorbereiten(&v[0], w as u32, h as u32) => None,
            Ok(_) => Some(String::new()),
            Err(f) => Some(f),
        };
        kern::kern_abschnitt(|| *HINTERGRUND_FEHLER.lock().unwrap_or_else(|e| e.into_inner()) = fehler.clone());
        sys::ende();
    }
    let hg = crate::konfig::hintergrund();
    let (w, h) = bildschirm();
    if let crate::konfig::Hintergrund::Bild(pfad) = &hg {
        let original = crate::bildbetrachter::laden(pfad).ok().and_then(|v| v.into_iter().next());
        let vom_original = original.is_some();
        let alt = || crate::konfig::hintergrund_jpeg().and_then(|d| kolibri::dekoder::dekodieren(&d).ok()).and_then(|(_, mut v)| v.pop()).or_else(crate::konfig::hintergrund_roh);
        let d = original.or_else(alt).map(|b| crate::konfig::hintergrund_rechnen(&b, w as u32, h as u32));
        // Inzwischen ein anderes gewählt? Dann gilt das.
        if let Some(d) = d
            && crate::konfig::hintergrund() == hg
            && if vom_original { crate::konfig::hintergrund_ablegen(&d) } else { crate::konfig::hintergrund_passend_ablegen(&d) }
        {
            HINTERGRUND_NEU.store(true, R);
            aussehen_anwenden();
        }
    }
    sys::ende();
}

/// Z81: So wurde das Aussehen zuletzt aufgebaut (Hintergrund, dunkel?, Stil
/// „KolibriOS“?).
type Aufbau = (crate::konfig::Hintergrund, bool, bool);

/// Der Schreibtisch läuft (sonst wendet [`aussehen_anwenden`] selbst an).
static ICON_PID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Design, Stil, Glas oder Hintergrund geändert: der Schreibtisch soll es
/// anwenden.
static AUSSEHEN_NEU: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Von da an, bis alle Fenster den Auftrag zum Neuzeichnen haben.
static AUSSEHEN_LAEUFT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Kommt gleich ein Neuzeichnen, weil das Aussehen eben gewechselt hat? Vorher
/// noch im alten zu zeichnen hielte nur auf (Z115).
pub fn aussehen_kommt() -> bool {
    schreibtisch_da() && AUSSEHEN_LAEUFT.load(R)
}

/// Läuft der Schreibtisch? Er schreibt geänderte Einstellungen in die Datei.
pub(crate) fn schreibtisch_da() -> bool {
    let pid = ICON_PID.load(R);
    pid != 0 && kern::ende_von(pid).is_none()
}

/// Geändertes Aussehen anwenden: der Schreibtisch rechnet zuerst den
/// Hintergrund und schaltet dann um. Läuft er nicht (Tests einzelner
/// Programme), gleich hier.
pub fn aussehen_anwenden() {
    symbole_vergessen();
    if schreibtisch_da() {
        AUSSEHEN_NEU.store(true, R);
        AUSSEHEN_LAEUFT.store(true, R);
        // sein Fenster neu zeichnen lassen: weckt ihn sofort
        kern::fenster::neu_zeichnen(ICON_PID.load(R));
        return;
    }
    kern::dunkel::AN.store(crate::konfig::dunkel_soll(), R);
    kern::skin::neu_anwenden();
}

/// Hintergrund rechnen, als Kulisse hinlegen, Design und Stil umschalten,
/// alles neu zeichnen lassen. `alt` = letzter Aufbau (spart das Rechnen);
/// bei wenig globalem Speicher bleibt vorübergehend die Grundfarbe sichtbar.
fn aussehen_aufbauen(alt: &mut Option<Aufbau>, ersatz: &mut Option<kern::grafik::Puffer>, w: i32, h: i32) {
    use crate::konfig::Hintergrund;
    let neu = (crate::konfig::hintergrund(), crate::konfig::dunkel_soll(), kern::thema::oldschool());
    // „Automatisch“ hat umgeschaltet: auch das weich (sonst läuft er schon)
    if alt.as_ref().is_some_and(|a| a.1 != neu.1) {
        sys::vorhang(false);
    }
    // andere Symbole (Stil) oder andere Farben (Design): die alten Bilder
    // braucht niemand mehr
    if alt.as_ref().is_some_and(|a| (a.1, a.2) != (neu.1, neu.2)) {
        symbole_vergessen();
    }
    // ein Verlauf oder eigenes Bild sieht hell und dunkel gleich aus, ein
    // Verlauf im Stil „KolibriOS“ etwas anders (nicht gerastert)
    let gleich = !HINTERGRUND_NEU.swap(false, R) && alt.as_ref().is_some_and(|a| {
        a.0 == neu.0 && (a.1 == neu.1 || !matches!(neu.0, Hintergrund::Motiv(_))) && (a.2 == neu.2 || !matches!(neu.0, Hintergrund::Verlauf(_)))
    });
    if !gleich || kern::glas::desktop().is_none() {
        let t0 = sys::zeit_ns();
        let mut t_bild = t0;
        // altes Bild zuerst freigeben (M6: nicht zwei auf einmal), wenn der
        // System-Heap nicht für beide reicht
        let bild = kern::mass::display().anzahl(w as usize, h as usize).unwrap_or(0) * 2;
        let punkte = bild / 2;
        let platz = || sys::system_platz_fuer(bild + 1024, bild + 160 * 1024);
        if !platz() {
            kern::glas::desktop_setzen(None);
        }
        // das alte Ersatzbild zuerst weg: Mit ihm reicht der Heap des
        // Schreibtischs nicht für ein eigenes Bild (900 KB entpackt)
        *ersatz = None;
        // gleich im System-Heap: die Kulisse gehört allen Programmen
        let mut gemeinsam: Vec<u16> = Vec::new();
        if platz() {
            kern::kern_abschnitt(|| {
                if gemeinsam.try_reserve_exact(punkte).is_ok() {
                    gemeinsam.resize(punkte, 0);
                }
            });
        }
        let k = if gemeinsam.is_empty() {
            None
        } else {
            let p = hintergrund_in(&neu.0, neu.1, w, h, &mut |_| core::mem::take(&mut gemeinsam));
            t_bild = sys::zeit_ns();
            kern::kern_abschnitt(|| kern::glas::Kulisse::neu(p, 0, 0, 18))
        };
        // ohne Glas bleibt wenigstens das Bild (im Heap des Schreibtischs,
        // wenn es dort Platz hat); ein neuer Versuch folgt, sobald wieder
        // Platz ist
        *ersatz = if k.is_none() { hintergrund_global(&neu.0, neu.1, w, h) } else { None };
        if k.is_none() {
            sys::debug_text("Hintergrund: zu wenig Speicher für das Glas\n");
        }
        kern::glas::desktop_setzen(k);
        let t = sys::zeit_ns();
        sys::debug_text(&format!("Hintergrund gerechnet in {} ms (Bild {}, Glas {})\n", (t - t0) / 1_000_000, (t_bild - t0) / 1_000_000, (t - t_bild) / 1_000_000));
        hintergrund_nachholen(&neu.0, w, h);
    }
    let t0 = sys::zeit_ns();
    crate::akzent::nachfuehren();
    let t_akzent = sys::zeit_ns();
    kern::glatt::vorbereiten();
    kern::dunkel::AN.store(neu.1, R);
    *alt = Some(neu);
    // Titelleisten und alle Fenster neu
    kern::skin::neu_anwenden();
    sys::debug_text(&format!("Aussehen: Akzent {} ms, Schrift und Skin {} ms\n", (t_akzent - t0) / 1_000_000, (sys::zeit_ns() - t_akzent) / 1_000_000));
    AUSSEHEN_LAEUFT.store(AUSSEHEN_NEU.load(R), R);
    AUSSEHEN_DA.store(true, core::sync::atomic::Ordering::Release);
}

/// Vorerst nur das Hintergrundbild (siehe `davor` in `icon_main`).
fn grund_zeichnen(w: i32, h: i32, ersatz: Option<&kern::grafik::Puffer>) {
    sys::neuzeichnen(1);
    sys::fenster((w - 1) as u32, (h - 1) as u32, 0x41_000000, 0, None);
    grund_malen(w, h, kern::glas::desktop().as_deref(), ersatz);
    sys::neuzeichnen(2);
}

fn grund_malen(w: i32, h: i32, k: Option<&kern::glas::Kulisse>, ersatz: Option<&kern::grafik::Puffer>) {
    sys::malen(|z| match k {
        Some(k) => k.einsetzen(z, (0, 0, w, h), (0, 0)),
        None => match ersatz {
            Some(p) => z.puffer(p, 0, 0),
            None => z.fuellen565(0, 0, w, h, kern::grafik::zu565(START_GRUND)),
        },
    });
}

/// Z50: Knopf-Kennungen der Widgets (200 + Index in `widgets::ALLE`).
const WIDGET_KNOPF: u32 = 200;
/// Z125: Ordner (+ Nummer, höchstens `ordner::NR_MAX`).
const ORDNER_KNOPF: u32 = 220;
/// Freie Stelle des Desktops: langer Druck öffnet ihr Menü.
const FREI: u32 = 5;

/// Menü einer freien Stelle des Desktops.
pub fn frei_menue() -> [&'static str; 4] {
    use kern::sprache::t;
    [
        t("Change wallpaper", "Hintergrund ändern"),
        t("Choose widgets", "Widgets wählen"),
        t("Arrange desktop", "Desktop anordnen"),
        t("Cancel", "Abbrechen"),
    ]
}

/// So viel niedriger als ihre Zellen ist eine Kachel.
pub(crate) const KACHEL_LUFT: i32 = 4;

/// Schrift auf dem Hintergrundbild: dunkel auf hellen, weiss auf dunklen
/// Stellen.
fn schrift_auf(k: Option<&kern::glas::Kulisse>, l: ui::Lage) -> u32 {
    if k.is_some_and(|k| k.helligkeit(l) > 138) { 0x101624 } else { 0xFFFFFF }
}

/// Farbe für den Namen unter dem Symbol der Zelle `l`.
fn name_farbe(k: Option<&kern::glas::Kulisse>, (x, y, w, _): ui::Lage) -> u32 {
    schrift_auf(k, (x + 8, y + 8 + SYM + 2, w - 16, 16))
}

/// Name unter dem Symbol der Zelle `l`.
fn z_name(z: &mut kern::grafik::Zeichner<'_>, (x, y, w, _): ui::Lage, name: &str, farbe: u32) {
    let ty = y + 8 + SYM + 10;
    // Geht darunter eine Kante zwischen hell und dunkel durch (Skyline vor
    // Abendhimmel), ist keine Farbe überall lesbar: weiss mit dunklem Saum
    let b = kern::glatt::breite(ui::Schrift::Klein, name).min(w - 2);
    let (mut hell, mut dunkel, mut n) = (0, 0, 0);
    for j in (ty - 5..ty + 7).step_by(3) {
        for i in (x + (w - b) / 2..x + (w + b) / 2).step_by(3) {
            let l = kern::dunkel::helligkeit(z.lesen(i, j));
            hell += i32::from(l > 165);
            dunkel += i32::from(l < 105);
            n += 1;
        }
    }
    if hell.min(dunkel) * 12 > n {
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (1, 1)] {
            ui::z_mitte(z, x + 1 + dx, ty + dy, w - 2, ui::Schrift::Klein, name, 0x141C2C);
        }
        ui::z_mitte(z, x + 1, ty, w - 2, ui::Schrift::Klein, name, 0xFFFFFF);
        return;
    }
    if farbe == 0xFFFFFF {
        // leichter Schatten: auch über unruhigen Bildern lesbar
        let schatten = kern::thema::misch(z.lesen(x + w / 2, ty + 9), 0, 150);
        ui::z_mitte(z, x + 2, ty + 1, w - 2, ui::Schrift::Klein, name, schatten);
    }
    ui::z_mitte(z, x + 1, ty, w - 2, ui::Schrift::Klein, name, farbe);
}

/// Was der Finger im Modus „Anordnen“ hält, und (Z125) der Ordner bzw. das
/// Symbol, in das es beim Loslassen fällt.
#[derive(Clone, Copy, Default)]
struct Griff {
    gezogen: Option<usize>,
    hinein: Option<usize>,
}

/// Was von `ganz` übrig bleibt, wenn `teile` fehlen.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn ohne_teile(ganz: ui::Lage, teile: &[ui::Lage]) -> Vec<ui::Lage> {
    let mut rest = vec![ganz];
    for &(x, y, w, h) in teile {
        let mut neu = Vec::with_capacity(rest.len() + 3);
        for (rx, ry, rw, rh) in rest {
            let (x0, y0, x1, y1) = (x.max(rx), y.max(ry), (x + w).min(rx + rw), (y + h).min(ry + rh));
            if x0 >= x1 || y0 >= y1 {
                neu.push((rx, ry, rw, rh));
                continue;
            }
            neu.extend([(rx, ry, rw, y0 - ry), (rx, y0, x0 - rx, y1 - y0), (x1, y0, rx + rw - x1, y1 - y0), (rx, y1, rw, ry + rh - y1)].into_iter().filter(|l| l.2 > 0 && l.3 > 0));
        }
        rest = neu;
    }
    rest
}

/// So lange wartet der Schreibtisch vor jedem Teil (ms, nur Tests).
#[cfg(not(target_os = "espidf"))]
pub static TEST_BREMSE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn test_bremse() {
    #[cfg(not(target_os = "espidf"))]
    match TEST_BREMSE.load(R) {
        0 => {}
        ms => std::thread::sleep(std::time::Duration::from_millis(ms.into())),
    }
}

/// Desktop zeichnen; true = Widgets sind zu sehen (Z50). `ordnen`: im
/// Modus „Anordnen“ (Z55) mit dem gerade gezogenen Teil – dann Raster statt
/// Knöpfen; der ganze Desktop ist Zeichenfläche (Finger zieht).
///
/// Gezeichnet wird Stück für Stück direkt ins Fenster (zwischen den Stücken
/// ist der Kern frei, Tipps kommen durch); der Bildschirm zeigt das Ergebnis
/// erst am Ende.
fn icon_zeichnen(
    w: i32,
    h: i32,
    stand: &crate::widgets::Stand,
    lage: &Lage,
    ordnen: Option<Griff>,
    native: &[crate::apps::DesktopApp],
    ersatz: Option<&kern::grafik::Puffer>,
) -> bool {
    let (t0, zeichen) = (sys::zeit_ns(), kern::umriss::gerastert());
    let f = ui::farben();
    let alt = kern::thema::oldschool();
    let kulisse = kern::glas::desktop();
    let k = kulisse.as_deref();
    sys::neuzeichnen(1);
    sys::fenster((w - 1) as u32, (h - 1) as u32, 0x41_000000, 0, None);
    // Dauert es lange (Speicher geräumt, ein anderes Programm rechnet), zeigt
    // der Bildschirm den Stand mittendrin. Darum bleibt jedes Teil stehen, bis
    // sein neues da ist: Den Grund darunter malt es selbst, der Rest zuerst.
    let programme = desktop_programme();
    let kacheln = lage.plaetze(stand);
    let einzeln_ab = k.filter(|_| ordnen.is_none() && !alt);
    match einzeln_ab {
        Some(k) => {
            let mut teile: Vec<ui::Lage> = kacheln.iter().map(|p| p.l).collect();
            teile.extend(programme.iter().enumerate().filter_map(|(i, a)| lage.app(i, a.programm)));
            if let Lage::Frei(a) = lage {
                teile.extend(a.teile.iter().filter(|t| matches!(t.0, Teil::Ordner(_))).map(|&(t, c, r)| crate::anordnung::rechteck(t, c, r)));
            }
            let rest = ohne_teile((0, 0, w, h), &teile);
            sys::malen(|z| rest.iter().for_each(|&l| k.einsetzen(z, l, (0, 0))));
        }
        None => grund_malen(w, h, k, ersatz),
    }
    let grund = |z: &mut kern::grafik::Zeichner<'_>, l: ui::Lage| {
        if let Some(k) = einzeln_ab {
            k.einsetzen(z, l, (0, 0));
        }
    };
    // Z55: im Modus „Anordnen“ leere Zellen und Teile sanft hinterlegt, das
    // gezogene kräftig
    if let (Some(Griff { gezogen, hinein }), Lage::Frei(a)) = (ordnen, lage) {
        use crate::anordnung::{SPALTEN, ZEILEN, rechteck};
        sys::malen(|z| {
            if alt {
                return crate::alt::raster_zeichnen(z, a, gezogen);
            }
            for c in 0..SPALTEN {
                for r in 0..ZEILEN {
                    if a.bei(c, r).is_none() {
                        let (x, y, cw, ch) = rechteck(Teil::App(""), c, r);
                        ui::z_schleier(z, (x + 3, y + 3, cw - 6, ch - 6), 16, (0xFFFFFF, 26));
                    }
                }
            }
            // (Widgets sind selbst Karten: eine Platte darunter schaute nur
            // als zweite Kante hervor)
            for (i, &(t, c, r)) in a.teile.iter().enumerate().filter(|(_, t)| !matches!(t.0, Teil::Widget(_))) {
                let (x, y, cw, ch) = rechteck(t, c, r);
                // (im dunklen Design schwächer: der Name darauf ist weiss)
                let deckung = if Some(i) == gezogen { 150 } else { 60 };
                ui::z_schleier(z, (x + 3, y + 3, cw - 6, ch - 6), 16, (0xFFFFFF, if f.dunkel { deckung / 2 } else { deckung }));
                if Some(i) == hinein {
                    // hier entsteht ein Ordner bzw. kommt das Symbol hinein
                    ui::z_schleier(z, (x + 3, y + 3, cw - 6, ch - 6), 16, (kern::thema::akzent(), 96));
                }
            }
        });
    }
    let mut knoepfe = Vec::new();
    // Zeiten fürs Log: Symbolbilder holen, alle Programme, Ordner, Widgets
    let (t_grund, mut symbole, mut einzeln) = (sys::zeit_ns(), 0, String::new());
    for (i, a) in programme.iter().enumerate() {
        let Some((x, y, zw, zh)) = lage.app(i, a.programm) else { continue };
        if ordnen.is_none() {
            knoepfe.push((10 + i as u32, (x, y, zw, zh)));
        }
        let sf = if alt { f } else { symbol_farben(k, (x, y, zw, zh)) };
        let t = sys::zeit_ns();
        let s = crate::symbole::bereit_auf(sf, crate::symbole::ART.load(R), a.symbol, SYM);
        symbole += sys::zeit_ns() - t;
        if alt {
            sys::malen(|z| s.mit(|s| crate::alt::zelle_zeichnen(z, s, a.name(), (x, y, zw, zh))));
            continue;
        }
        let farbe = name_farbe(k, (x, y, zw, zh));
        test_bremse();
        sys::malen(|z| {
            grund(z, (x, y, zw, zh));
            s.mit(|s| crate::symbole::zeichnen_auf(sf, z, s, (x + zw / 2, y + 6 + SYM / 2), SYM, k));
            z_name(z, (x, y, zw, zh), a.name(), farbe);
        });
    }
    let native_positions = native_lagen(lage, programme.len(), native.len(), w, h);
    for (i, app) in native.iter().enumerate() {
        let Some((x, y, zw, zh)) = native_positions.get(i).copied() else { break };
        if ordnen.is_none() {
            knoepfe.push((10 + programme.len() as u32 + i as u32, (x, y, zw, zh)));
        }
        let farbe = name_farbe(k, (x, y, zw, zh));
        sys::malen(|z| {
            crate::symbole::zeichnen_auf(f, z, &app.icon, (x + zw / 2, y + 6 + SYM / 2), SYM, k);
            z_name(z, (x, y, zw, zh), &app.title, farbe);
        });
    }
    let t_apps = sys::zeit_ns();
    // Z125: Ordner
    if let Lage::Frei(a) = lage {
        let ordner = crate::ordner::sichtbar(&programme);
        for &(t, c, r) in &a.teile {
            let Teil::Ordner(nr) = t else { continue };
            let Some(o) = ordner.iter().find(|o| o.nr == nr) else { continue };
            let l = crate::anordnung::rechteck(t, c, r);
            if ordnen.is_none() {
                knoepfe.push((ORDNER_KNOPF + u32::from(nr), l));
            }
            let (bilder, farbe, titel) = (crate::ordner::kachelbilder(&o.programme()), name_farbe(k, l), o.titel());
            sys::malen(|z| {
                grund(z, l);
                crate::ordner::z_kachel(z, &bilder, (l.0 + l.2 / 2, l.1 + 6 + SYM / 2), SYM, k);
                z_name(z, l, &titel, farbe);
            });
        }
    }
    let t_ordner = sys::zeit_ns();
    // Z50/Z55: Widgets an ihrer Stelle im Raster
    STAPEL_DA.store(kacheln.iter().any(|p| p.arten.len() > 1), R);
    for p in &kacheln {
        let t = sys::zeit_ns();
        test_bremse();
        p.malen(stand, k);
        einzeln += &format!(" {:?} {}", p.art(), (sys::zeit_ns() - t) / 1_000_000);
        if let (Some(Griff { gezogen: Some(i), .. }), Lage::Frei(a), false) = (ordnen, lage, alt)
            && a.teile.get(i).is_some_and(|t| t.0 == Teil::Widget(p.arten[0]))
        {
            sys::malen(|z| z.ring(p.l, crate::widgets::RUND, 2, kern::thema::akzent()));
        }
        if ordnen.is_none() {
            // (Kennung nach dem untersten: bleibt beim Blättern)
            let i = crate::widgets::ALLE.iter().position(|&a| a == p.arten[0]).unwrap_or(0) as u32;
            knoepfe.push((WIDGET_KNOPF + i, p.l));
        }
    }
    // Z55: Hinweis unten (deckt nur die Beschriftung der letzten Zeile)
    if ordnen.is_some() && alt {
        sys::malen(|z| crate::alt::anordnen_hinweis(z, w, h));
    } else if ordnen.is_some() {
        let t = match ordnen {
            Some(Griff { hinein: Some(_), .. }) => kern::sprache::t("Let go to put it in the folder", "Loslassen legt es in den Ordner"),
            _ => kern::sprache::t("Drag to move. Icon on icon makes a folder. Tap to finish.", "Ziehen verschiebt. Symbol auf Symbol gibt einen Ordner. Tippen beendet."),
        };
        let b = kern::glatt::breite(ui::Schrift::KleinFett, t) + 36;
        let l = ((w - b) / 2, h - LEISTE_H - 32, b, 28);
        sys::malen(|z| {
            ui::z_glas(z, l, 14, &f.feld, k, (0, 0), true);
            ui::z_mitte(z, l.0, l.1 + 14, b, ui::Schrift::KleinFett, t, f.text);
        });
    }
    if ordnen.is_none() && !kern::thema::oldschool() {
        // zuerst, also unter allem anderen
        ui::ziel(FREI, (0, 0, w, h - LEISTE_H));
    }
    for (id, l) in knoepfe {
        ui::ziel(id, l);
    }
    sys::zeichenflaeche_setzen(ordnen.map(|_| (0, 0, w, h - LEISTE_H)));
    sys::neuzeichnen(2);
    ICON_GEZEICHNET.store(true, core::sync::atomic::Ordering::Relaxed);
    crate::widgets::GEZEICHNET.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    let t = sys::zeit_ns();
    let ms = |ns: u64| ns / 1_000_000;
    sys::debug_text(&format!(
        "@icon: gezeichnet in {} ms (Grund {}, Symbolbilder {}, Programme {}, Ordner {}, Widgets {}:{einzeln}; {} Byte neue Zeichen)\n",
        ms(t - t0),
        ms(t_grund - t0),
        ms(symbole),
        ms(t_apps - t_grund - symbole),
        ms(t_ordner - t_apps),
        ms(t - t_ordner),
        kern::umriss::gerastert().wrapping_sub(zeichen)
    ));
    !kacheln.is_empty()
}

/// Z50: Bildschirm-Mitte der Widget-Kachel `k` (Lage wie beim Zeichnen);
/// `None` ohne Platz oder wenn sie aus ist – für Tests und den Autopiloten.
pub fn widget_mitte(k: crate::widgets::Kachel) -> Option<(i32, i32)> {
    let (_, h) = bildschirm();
    let stand = crate::widgets::stand();
    let (x, y, kw, kh) = lage(h, &stand).plaetze(&stand).into_iter().find(|p| p.art() == k)?.l;
    Some((x + kw / 2, y + kh / 2))
}

/// Z144: Tipp auf eine Taste des Musik-Widgets: an Musik oder Radio geben und
/// warten, bis es sich zeigt (höchstens 0,4 s).
fn musik_getippt(p: &Platz, stand: &crate::widgets::Stand) -> bool {
    if p.art() != crate::widgets::Kachel::Musik {
        return false;
    }
    let m = sys::maus(0);
    let punkt = ((m >> 16) as i32 - p.l.0, (m & 0xFFFF) as i32 - p.l.1);
    // (jetzt fragen: Der gezeigte Stand ist bis zu einer Sekunde alt)
    let Some(m) = crate::insel::medien() else { return false };
    let Some((_, knopf)) =
        crate::widgets::musik_taste_bei(punkt).and_then(|i| crate::insel::tasten(&m).get(i).copied())
    else {
        // daneben: das Programm zeigen, das spielt
        return crate::leiste::nach_vorn(m.art.programm());
    };
    kern::fenster::knopf_druecken(m.art.programm(), knopf);
    for _ in 0..20 {
        sys::warten(2);
        if crate::insel::medien() != stand.musik {
            break;
        }
    }
    true
}

/// Z50: Programm einer Widget-Kachel starten (Akku: Einstellungen, Seite Akku).
fn widget_starten(k: crate::widgets::Kachel) {
    let (p, arg) = k.programm();
    // Zwei Fenster mit derselben Notiz: Das eine überschriebe, was im
    // anderen steht. Die laufenden zeigen sie schon (die zuletzt geöffnete).
    if k == crate::widgets::Kachel::Notiz && crate::leiste::nach_vorn(p) {
        return;
    }
    // was spielt: Musik oder Radio
    if k == crate::widgets::Kachel::Musik
        && crate::insel::medien().is_some_and(|m| crate::leiste::nach_vorn(m.art.programm()))
    {
        return;
    }
    // Notiz und Foto: genau das öffnen, was die Kachel zeigt
    let arg = match k {
        crate::widgets::Kachel::Notiz => crate::notizkachel::pfad().unwrap_or_default(),
        crate::widgets::Kachel::Foto => crate::fotorahmen::kachel_pfad().unwrap_or_default(),
        _ => arg.to_string(),
    };
    if arg.is_empty() {
        starten(p);
    } else {
        starten_mit(p, &arg);
    }
}

/// Bildschirm-Mitte des Desktop-Symbols von `programm` – für Tests und den
/// Autopiloten (Lage wie beim Zeichnen, siehe [`Lage`]).
pub fn symbol_mitte(programm: &str) -> Option<(i32, i32)> {
    let (_, h) = bildschirm();
    let i = desktop_programme().iter().position(|a| a.programm == programm)?;
    let (x, y, zw, zh) = lage(h, &crate::widgets::stand()).app(i, programm)?;
    Some((x + zw / 2, y + zh / 2))
}

/// Z55: Läuft der Modus „Anordnen“? (für Tests)
pub static ORDNEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Z55: Zustand des Modus „Anordnen“.
struct Ordnen {
    a: crate::anordnung::Anordnung,
    /// Laufender Zug: Teil, Griff (Zelle unter dem Finger minus Zelle des
    /// Teils), Ziel, Vorschau (andere Teile schon nachgerückt), Startpunkt,
    /// bewegt.
    zug: Option<Zug>,
    /// Druck auf eine leere Stelle (Tippen dort beendet den Modus).
    leer: Option<(i32, i32)>,
}

struct Zug {
    i: usize,
    griff: (i32, i32),
    ziel: (i32, i32),
    vorschau: Option<crate::anordnung::Anordnung>,
    /// Z125: Teil, in dessen Ordner es beim Loslassen fällt
    hinein: Option<usize>,
    start: (i32, i32),
    bewegt: bool,
}

/// Z55: Modus „Anordnen“ beginnen (aus dem Kontextmenü).
fn ordnen_beginnen(stand: &crate::widgets::Stand) -> Ordnen {
    ORDNEN.store(true, R);
    sys::maske(0x4000_0027);
    // alte Maus-Bits (Druck/Loslassen seit dem letzten Abruf) verwerfen
    let _ = sys::maus(3);
    Ordnen { a: anordnung_berechnen(&crate::ordner::teile(&desktop_programme()), stand), zug: None, leer: None }
}

/// Während „Anordnen“ geht ein Widget oder Programm an oder aus (Einstellungen
/// oder App-Store über die Taskleiste, Musik zu Ende).
#[cfg_attr(target_os = "espidf", optimize(size))]
fn ordnen_nachfuehren(ordnen: &mut Option<Ordnen>, stand: &crate::widgets::Stand) {
    if let Some(o) = ordnen.as_mut().filter(|o| o.zug.is_none()) {
        o.a = anordnung_berechnen(&crate::ordner::teile(&desktop_programme()), stand);
    }
}

/// Z125: Das Teil unter `p`, wenn das gezogene `i` dort in einen Ordner fällt:
/// ein Symbol mitten auf einem anderen oder auf einem Ordner mit Platz (am
/// Rand der Zelle tauschen sie wie bisher).
fn faellt_hinein(a: &crate::anordnung::Anordnung, i: usize, p: (i32, i32)) -> Option<usize> {
    if kern::thema::oldschool() || !matches!(a.teile.get(i)?.0, Teil::App(_)) {
        return None;
    }
    let (c, r) = crate::anordnung::zelle(p.0, p.1);
    let ziel = a.bei(c, r).filter(|&j| j != i)?;
    let (t, tc, tr) = a.teile[ziel];
    let (x, _, w, _) = crate::anordnung::rechteck(t, tc, tr);
    let voll = match t {
        Teil::Widget(_) => true,
        Teil::App(_) => false,
        Teil::Ordner(nr) => crate::ordner::sichtbar(&desktop_programme())
            .iter()
            .any(|o| o.nr == nr && o.apps.len() >= crate::ordner::MAX),
    };
    (!voll && (p.0 - (x + w / 2)).abs() <= HINEIN).then_some(ziel)
}

/// So weit neben der Mitte einer Zelle fällt ein Symbol noch in den Ordner.
const HINEIN: i32 = 32;

/// Einen Zug abschliessen: in den Ordner oder an die neue Stelle.
fn zug_ablegen(o: &mut Ordnen, z: Zug) {
    if let Some(ziel) = z.hinein {
        let (Teil::App(was), t) = (o.a.teile[z.i].0, o.a.teile[ziel].0) else { return };
        let Some(nr) = crate::ordner::hinein(was, t) else { return };
        o.a.einordnen(z.i, ziel, nr);
    } else if let Some(v) = z.vorschau {
        o.a = v;
    } else {
        return;
    }
    let mut text = o.a.text_mit(&crate::konfig::anordnung());
    // Der Stil „KolibriOS“ zeigt keine Ordner: Ihre Stelle bleibt gemerkt
    if kern::thema::oldschool() {
        for e in crate::konfig::anordnung().split(';').filter(|e| e.trim().starts_with("o:")) {
            text = format!("{text};{e}");
        }
    }
    crate::konfig::anordnung_setzen(&text);
    sys::debug_text(&format!("Desktop angeordnet: {text}\n"));
}

/// Z55: Mausereignis im Modus „Anordnen“. Rückgabe: (neu zeichnen, fertig).
fn ordnen_maus(o: &mut Ordnen) -> (bool, bool) {
    use crate::anordnung::zelle;
    let tasten = sys::maus(3);
    let m = sys::maus(1);
    let p = ((m >> 16) as i16 as i32, m as i16 as i32);
    let (unten, neu) = (tasten & 1 != 0, tasten & 1 << 8 != 0);
    let mut neu_zeichnen = false;
    if neu {
        // Review Z55: Loslassen über der Taskleiste kommt hier nie an – ein
        // neuer Druck schliesst den alten Zug ab
        if let Some(z) = o.zug.take() {
            if z.bewegt {
                zug_ablegen(o, z);
            }
            neu_zeichnen = true;
        }
        o.leer = None;
    }
    // nur ein neuer Druck beginnt (kein Finger, der aus einem Fenster herüberzieht)
    if o.zug.is_none() && o.leer.is_none() && neu {
        // nur, wo der Desktop oben liegt (die Maske meldet auch unter Fenstern:
        // Ein Regler der Schnelleinstellungen zöge sonst das Widget darunter)
        if sys::vorn_bei(p.0, p.1) {
            let (c, r) = zelle(p.0, p.1);
            match o.a.bei(c, r) {
                Some(i) => {
                    let (_, tc, tr) = o.a.teile[i];
                    o.zug = Some(Zug {
                        i,
                        griff: (c - tc, r - tr),
                        ziel: (tc, tr),
                        vorschau: None,
                        hinein: None,
                        start: p,
                        bewegt: false,
                    });
                    neu_zeichnen = true;
                }
                None => o.leer = Some(p),
            }
        }
    }
    if let Some(z) = o.zug.as_mut() {
        if (p.0 - z.start.0).abs() + (p.1 - z.start.1).abs() > crate::gesten::SCHWELLE {
            z.bewegt = true;
        }
        if z.bewegt {
            let (c, r) = zelle(p.0, p.1);
            // (das Monatsblatt ist zwei Zeilen hoch: auch die Zeile abziehen;
            // am Rand bleibt das Teil im Raster)
            let ziel = crate::anordnung::im_rahmen(o.a.teile[z.i].0, c - z.griff.0, r - z.griff.1);
            let hinein = faellt_hinein(&o.a, z.i, p);
            if (ziel, hinein) != (z.ziel, z.hinein) {
                (z.ziel, z.hinein) = (ziel, hinein);
                let mut v = o.a.clone();
                z.vorschau = v.verschieben(z.i, ziel.0, ziel.1).then_some(v);
                neu_zeichnen = true;
            }
        }
    }
    if unten {
        return (neu_zeichnen, false);
    }
    // losgelassen
    if let Some(z) = o.zug.take() {
        if !z.bewegt {
            return (true, true);
        }
        zug_ablegen(o, z);
        return (true, false);
    }
    if let Some(s) = o.leer.take() {
        return (false, (p.0 - s.0).abs() + (p.1 - s.1).abs() <= crate::gesten::SCHWELLE);
    }
    (neu_zeichnen, false)
}

/// Z55: Lage zum Zeichnen: im Modus „Anordnen“ die Vorschau des Zugs.
fn ordnen_lage(o: &Ordnen) -> (Lage, Griff) {
    match &o.zug {
        // (die anderen bleiben liegen, solange es in einen Ordner fiele)
        Some(z) if z.hinein.is_some() => (Lage::Frei(o.a.clone()), Griff { gezogen: Some(z.i), hinein: z.hinein }),
        Some(z) => {
            let a = z.vorschau.clone().unwrap_or_else(|| o.a.clone());
            let gezogen = a.teile.iter().position(|t| t.0 == o.a.teile[z.i].0);
            (Lage::Frei(a), Griff { gezogen, hinein: None })
        }
        None => (Lage::Frei(o.a.clone()), Griff::default()),
    }
}

/// Desktop: Hintergrund und Symbole (unterste Ebene).
pub fn icon() {
    let (w, h) = bildschirm();
    sys::maske(icon_maske());
    sys::startet_programme();
    let mut wisch = Wisch::default();
    let mut erst = true;
    // Z81: Hintergrund, Design und Stil, wie zuletzt aufgebaut
    let mut aufbau: Option<Aufbau> = None;
    let mut ersatz = None;
    ICON_PID.store(kern::eigene_pid().unwrap_or(0), R);
    // Z50: Stand der Widgets; jede Sekunde prüfen, bei Änderung neu zeichnen
    let mut stand = crate::widgets::stand();
    let mut tag = crate::symbole::tag();
    let mut widgets_da = false;
    // Z55: Modus „Anordnen“
    let mut ordnen: Option<Ordnen> = None;
    let mut native_generation = crate::apps::desktop_generation();
    let mut native = match crate::apps::desktop_apps() {
        Ok(apps) => apps,
        Err(error) => {
            sys::debug_text(&format!("@icon: native app scan failed: {error}"));
            Vec::new()
        }
    };
    let mut versuch = 0u32;
    let mut davor = false;
    let mut oben_fest = crate::konfig::widget_lesen(SCHLUESSEL_OBEN).and_then(|w| w.trim().parse().ok()).unwrap_or(0);
    let mut oben_zuletzt = oben_fest;
    OBEN.store(oben_fest, R);
    let zeichnen = |stand: &crate::widgets::Stand,
                    ordnen: &Option<Ordnen>,
                    native: &[crate::apps::DesktopApp],
                    ersatz: &Option<kern::grafik::Puffer>|
     -> bool {
            match ordnen {
                Some(o) => {
                    let (l, griff) = ordnen_lage(o);
                    icon_zeichnen(w, h, stand, &l, Some(griff), native, ersatz.as_ref())
                }
                None => icon_zeichnen(w, h, stand, &lage(h, stand), None, native, ersatz.as_ref()),
            }
        };
    // ein Schreiber aus einem früheren Leben des Schreibtischs endete mit ihm
    crate::konfig::schreiber_neu();
    let mut platz = Platzwacht { naechste: sys::zeitzaehler().wrapping_add(500), gemeldet: false };
    let mut akku = Akkuwacht(0);
    crate::konfig::update_melden();
    loop {
        crate::konfig::sichern_wenn_ruhig();
        platz.schritt();
        akku.schritt();
        match sys::warte_ereignis_max(100) {
            0 => {
                let generation = crate::apps::desktop_generation();
                if generation != native_generation {
                    native_generation = generation;
                    match crate::apps::desktop_apps() {
                        Ok(apps) => {
                            native = apps;
                            widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                        }
                        Err(error) => sys::debug_text(&format!("@icon: native app refresh failed: {error}")),
                    }
                    continue;
                }
                // geblättert, und seit einer Sekunde ruht es: merken
                let oben = OBEN.load(R);
                if oben != oben_fest && oben == oben_zuletzt {
                    crate::konfig::widget_speichern(SCHLUESSEL_OBEN, &oben.to_string());
                    oben_fest = oben;
                }
                oben_zuletzt = oben;
                // Z81: Design „Automatisch“ – abends dunkel, morgens hell. Eine
                // offene Rückfrage abwarten (Z153): das Programm dahinter kann
                // sich erst nach der Antwort neu zeichnen
                if crate::konfig::dunkel_soll() != kern::dunkel::AN.load(R)
                    && !kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.frage_offen()))
                {
                    aussehen_aufbauen(&mut aufbau, &mut ersatz, w, h);
                    continue;
                }
                // Glas fehlt: alle 5 s nachsehen, ob jetzt Platz ist
                versuch = (versuch + 1) % 5;
                if kern::glas::desktop().is_none()
                    && versuch == 0
                    && sys::system_platz_fuer(
                        w as usize * h as usize * 2 + 1024,
                        w as usize * h as usize * 2 + 512 * 1024,
                    )
                {
                    aussehen_aufbauen(&mut aufbau, &mut ersatz, w, h);
                    continue;
                }
                // Mitternacht oder Uhr gestellt: Das Symbol des Kalenders
                // zeigt den Tag
                if core::mem::replace(&mut tag, crate::symbole::tag()) != tag {
                    symbole_vergessen();
                    stand = crate::widgets::stand();
                    widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                    continue;
                }
                // Review Z51: auch ohne sichtbare Kachel prüfen (z. B. Wecker
                // eben eingeschaltet → Wecker-Kachel erscheint)
                if crate::widgets::AN.load(R) != 0 || crate::widgets::AN.load(R) != stand.an {
                    if widgets_da {
                        let _ = crate::widgets::wetter_abruf_anstossen();
                    }
                    let s = crate::widgets::stand();
                    crate::fotorahmen::kachel_takt(&s);
                    if s != stand {
                        // Lage gleich, nur der Inhalt anders: nur die Kacheln
                        if ordnen.is_none() && widgets_da && s.sichtbar() == stand.sichtbar() {
                            kacheln_erneuern(h, &stand, &s);
                            stand = s;
                            continue;
                        }
                        stand = s;
                        ordnen_nachfuehren(&mut ordnen, &stand);
                        widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                        KACHELN.fetch_add(1, R);
                    }
                }
            }
            1 => {
                if erst {
                    sys::fensterebene(2, u32::MAX, (-2i32) as u32);
                }
                // geändertes Aussehen: umschalten, danach kommt das nächste
                // Neuzeichnen (für alle Fenster)
                if AUSSEHEN_NEU.swap(false, R) || aufbau.is_none() {
                    aussehen_aufbauen(&mut aufbau, &mut ersatz, w, h);
                    davor = !erst;
                    if !erst {
                        continue;
                    }
                }
                // Z115: Liegt ein Fenster davor, wartet man auf dieses. Der
                // Schreibtisch rechnete gleichzeitig (0,8 s statt 0,2 s) und
                // hielt es auf: vorerst nur das Bild, die Symbole danach
                if core::mem::take(&mut davor) && ordnen.is_none() && sys::verdeckt() {
                    grund_zeichnen(w, h, ersatz.as_ref());
                    for _ in 0..80 {
                        if sys::andere_fertig() {
                            break;
                        }
                        sys::warten(1);
                    }
                }
                if ordnen.is_none() {
                    // der Stil kann gewechselt haben
                    sys::maske(icon_maske());
                }
                stand = crate::widgets::stand();
                ordnen_nachfuehren(&mut ordnen, &stand);
                widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                if erst {
                    sys::fensterebene(2, u32::MAX, (-2i32) as u32);
                    erst = false;
                }
            }
            2 => {
                // Esc beendet „Anordnen“ (Tastatur am PC)
                let k = sys::taste();
                if ordnen.is_some() && k & 0xFF == 0 && (k >> 8) & 0xFF == 27 {
                    ordnen = None;
                    ordnen_beenden();
                    widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                }
            }
            3 => {
                let k = sys::knopf_id();
                let (id, rechts) = (k >> 8, k & 2 != 0);
                if ordnen.is_some() {
                    continue;
                }
                if id == FREI {
                    let m = sys::maus(0);
                    match if rechts { kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &frei_menue()) } else { None }
                    {
                        Some(0) => _ = crate::einstellungen::oeffnen("wallpaper"),
                        Some(1) => _ = crate::einstellungen::oeffnen("widgets"),
                        Some(2) => {
                            ordnen = Some(ordnen_beginnen(&stand));
                            widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                        }
                        _ => {}
                    }
                    continue;
                }
                let liste = desktop_programme();
                // Langer Druck (Rechtsklick): Kontextmenü; vor „Abbrechen“
                // steht, was nur für dieses Teil gilt
                let wahl = |mehr: &[&str]| {
                    let m = sys::maus(0);
                    let mut v = vec![
                        kern::sprache::t("Open", "Öffnen"),
                        kern::sprache::t("Arrange desktop", "Desktop anordnen"),
                    ];
                    v.extend(mehr);
                    v.push(kern::sprache::t("Cancel", "Abbrechen"));
                    kontextmenue((m >> 16) as i32, (m & 0xFFFF) as i32, &v)
                };
                if let Some(&k) = id.checked_sub(WIDGET_KNOPF).and_then(|i| crate::widgets::ALLE.get(i as usize)) {
                    let weg = [kern::sprache::t("Remove widget", "Widget entfernen")];
                    match if rechts { wahl(&weg[..usize::from(!kern::thema::oldschool())]) } else { Some(0) } {
                        Some(0) => {
                            let p = lage(h, &stand).plaetze(&stand).into_iter().find(|p| p.arten[0] == k);
                            // (nach „Öffnen“ im Menü war der Finger dort)
                            if let Some(p) = &p
                                && !rechts
                                && musik_getippt(p, &stand)
                            {
                                // gleich zeigen, nicht erst nach einer Sekunde
                                let s = crate::widgets::stand();
                                if s.sichtbar() == stand.sichtbar() {
                                    kacheln_erneuern(h, &stand, &s);
                                    stand = s;
                                }
                                continue;
                            }
                            widget_starten(p.map_or(k, |p| p.art()));
                        }
                        Some(1) => ordnen = Some(ordnen_beginnen(&stand)),
                        Some(2) if !kern::thema::oldschool() => {
                            // im Stapel nur das, was gerade oben liegt
                            let art = lage(h, &stand).plaetze(&stand).into_iter().find(|p| p.arten[0] == k).map_or(k, |p| p.art());
                            _ = crate::konfig::widgets_setzen(crate::widgets::AN.load(R) & !art.bit());
                            crate::notify::erledigt(kern::sprache::t("Widget removed. Bring it back with “Choose widgets”", "Widget entfernt. Zurück über „Widgets wählen“"), "");
                        }
                        _ => {}
                    }
                } else if let Some(nr) =
                    id.checked_sub(ORDNER_KNOPF).filter(|n| (1..=u32::from(crate::ordner::NR_MAX)).contains(n))
                {
                    use kern::sprache::t;
                    let oeffnen = |arg: &str| _ = kern::datei::starten("/sys/@ordner", &format!("{nr}{arg}"));
                    match if rechts { wahl(&[t("Rename", "Umbenennen"), t("Ungroup", "Auflösen")]) } else { Some(0) } {
                        Some(0) => oeffnen(""),
                        Some(1) => ordnen = Some(ordnen_beginnen(&stand)),
                        Some(2) => oeffnen(" name"),
                        Some(3) => crate::ordner::aufloesen(nr as u8),
                        _ => {}
                    }
                } else if let Some(i) = id.checked_sub(10) {
                    if let Some(a) = liste.get(i as usize) {
                        // (im Stil „KolibriOS“ das Menü von früher)
                        let weg = [
                            kern::sprache::t("Remove from desktop", "Vom Desktop nehmen"),
                            kern::sprache::t("New window", "Neues Fenster"),
                        ];
                        let n =
                            if kern::thema::oldschool() { 0 } else { 1 + usize::from(crate::leiste::offen(a.programm)) };
                        match if rechts { wahl(&weg[..n]) } else { Some(0) } {
                            Some(0) => starten(a.programm),
                            Some(1) => ordnen = Some(ordnen_beginnen(&stand)),
                            Some(2) if n > 0 => crate::ordner::vom_desktop(a),
                            Some(3) if n > 1 => neu_starten(a.programm),
                            _ => {}
                        }
                    } else if !rechts
                        && let Some(app) = i.checked_sub(liste.len() as u32).and_then(|i| native.get(i as usize))
                    {
                        native_desktop_starten(app);
                    }
                }
                if ordnen.is_some() {
                    widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                }
            }
            6 => {
                let Some(o) = ordnen.as_mut() else {
                    let dy = sys::rollen().1;
                    if dy != 0
                        && widgets_da
                        && let Some(dir) = wisch.dazu(dy)
                    {
                        let m = sys::maus(0);
                        stapel_blaettern(h, &stand, ((m >> 16) as i32, (m & 0xFFFF) as i32), dir);
                    }
                    continue;
                };
                let (neu, fertig) = ordnen_maus(o);
                if fertig {
                    ordnen = None;
                    ordnen_beenden();
                }
                if neu || fertig {
                    widgets_da = zeichnen(&stand, &ordnen, &native, &ersatz);
                }
            }
            _ => {}
        }
    }
}

/// Z150: zählt, wie oft sich Widgets geändert haben. Offene Glasmenüs merken
/// sich beim Öffnen, was unter ihnen liegt, samt dem Schatten rings um die
/// Platte – ändert es sich, holen sie es neu.
static KACHELN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Hat sich hinter dem offenen Menü ein Widget geändert oder ein anderes Menü
/// geschlossen (der Tipp, der dieses öffnete), und liegt gerade kein Finger
/// auf dem Schirm (er hielte einen Knopf, der neu entsteht)?
pub(crate) fn dahinter_neu(stand: &mut u32) -> bool {
    let jetzt = dahinter();
    *stand != jetzt && sys::maus(2) & 1 == 0 && {
        *stand = jetzt;
        true
    }
}

pub(crate) fn dahinter() -> u32 {
    KACHELN.load(R).wrapping_add(sys::klappen() << 24)
}

/// Die Bildschirmtastatur ging auf oder zu: Wer das Startmenü antippt, während
/// sie offen ist, sähe sie sonst weiter durch dessen Glas.
pub(crate) fn dahinter_anders() {
    KACHELN.fetch_add(1, R);
}

/// Z81: Nur die Widget-Kacheln neu zeichnen, deren Inhalt sich geändert hat
/// (jede Minute die Uhr) – der übrige Schreibtisch bleibt stehen.
fn kacheln_erneuern(h: i32, alt: &crate::widgets::Stand, neu: &crate::widgets::Stand) {
    let kulisse = kern::glas::desktop();
    for p in lage(h, neu).plaetze(neu) {
        if p.art().inhalt(alt) != p.art().inhalt(neu) {
            p.malen(neu, kulisse.as_deref());
        }
    }
    KACHELN.fetch_add(1, R);
}

/// Z55: Modus „Anordnen“ verlassen (Maske wie sonst, keine Zeichenfläche).
fn ordnen_beenden() {
    ORDNEN.store(false, R);
    sys::maske(icon_maske());
}

// ------------------------------------------------------------ @meldung

/// Meldungsdialog starten (Titel, Text); eigenes Programm, damit er auch
/// erscheint, wenn der Absender nicht mehr läuft.
pub fn melden(titel: &str, text: &str) {
    let a: String = format!("{titel}\n{text}").chars().take(250).collect();
    let r = kern::datei::starten("/sys/@meldung", &a);
    if r < 0 {
        sys::debug_text(&format!("Meldung: Fehler {}", -r));
        crate::notify::nachtragen(titel, text);
    }
}

/// Text einer Meldung auf Zeilen von höchstens `breite` Punkten umbrechen;
/// zu lange Wörter (Pfade, Panikmeldungen) werden geteilt, mehr als `max`
/// Zeilen enden mit „…“ (das Fenster bliebe sonst nicht im Bild).
pub fn meldung_zeilen(inhalt: &str, breite: i32, max: usize) -> Vec<String> {
    let mut zeilen: Vec<String> = inhalt
        .split('\n')
        .flat_map(
            |a| if a.is_empty() { vec![String::new()] } else { kern::glatt::umbrechen(ui::Schrift::Text, a, breite) },
        )
        .collect();
    if zeilen.len() > max {
        zeilen.truncate(max);
        let l = zeilen.last_mut().expect("max >= 1");
        l.push_str(" …");
        *l = kern::glatt::kuerzen(ui::Schrift::Text, l, breite);
    }
    zeilen
}

/// Zeilenabstand einer Meldung, und Grösse von „OK“.
const MELDUNG_ZEILE: i32 = 21;
const OK_KNOPF: (i32, i32) = (110, 40);

/// Meldungsdialog (Parameter: „Titel\nText“), OK per Touch.
pub fn meldung() {
    let a = kern::argumente();
    let (titel, inhalt) = a.split_once('\n').unwrap_or((kern::sprache::t("Message", "Meldung"), a.as_str()));
    let (titel, inhalt) = (titel.to_string(), inhalt.to_string());
    let (sw, sh) = bildschirm();
    let w = 420;
    let platz = w - 10 - 72 - 14;
    let zeilen = meldung_zeilen(&inhalt, platz, ((sh - LEISTE_H - 128) / MELDUNG_ZEILE).max(1) as usize);
    // (eine Zeile allein steht mittig neben dem Zeichen)
    let ab = if zeilen.len() == 1 { 12 } else { 0 };
    let text_h = (zeilen.len() as i32 * MELDUNG_ZEILE).max(48);
    let h = 48 + 6 + text_h + 10 + 44 + 8 + 5;
    let (x, y) = ((sw - w) / 2, ((sh - LEISTE_H - h) / 2).max(0));
    let ok: ui::Lage = (w - 10 - OK_KNOPF.0 - 8, 6 + text_h + 10, OK_KNOPF.0, OK_KNOPF.1);
    let mut stil = kern::thema::oldschool();
    loop {
        match sys::warte_ereignis() {
            1 => {
                let f = ui::farben();
                let alt = kern::thema::oldschool();
                let (x, y, w, h) = if alt { crate::alt::meldung_lage(&inhalt) } else { (x, y, w, h) };
                if core::mem::replace(&mut stil, alt) != alt {
                    sys::fenster_bewegen(x, y, w - 1, h - 1);
                }
                if alt {
                    sys::neuzeichnen(1);
                    sys::fenster(
                        (x as u32) << 16 | (w - 1) as u32,
                        (y as u32) << 16 | (h - 1) as u32,
                        0x33 << 24 | 0xF4F4F4,
                        0,
                        Some(&titel),
                    );
                    crate::alt::meldung_zeichnen(&inhalt);
                    sys::neuzeichnen(2);
                    continue;
                }
                sys::neuzeichnen(1);
                sys::fenster(
                    (x as u32) << 16 | (w - 1) as u32,
                    (y as u32) << 16 | (h - 1) as u32,
                    0x33 << 24 | 0xF4F4F4,
                    0,
                    Some(&titel),
                );
                sys::malen(|z| {
                    ui::z_schleier(z, (12, 6, 44, 44), 22, (kern::thema::akzent(), 36));
                    ui::z_zeichen(z, 34, 28, 24, Zeichen::Info, kern::thema::akzent_text());
                    for (i, s) in zeilen.iter().enumerate() {
                        ui::z_text(
                            z,
                            72,
                            6 + ab + i as i32 * MELDUNG_ZEILE + MELDUNG_ZEILE / 2,
                            w - 90,
                            ui::Schrift::Text,
                            s,
                            f.text,
                        );
                    }
                });
                ui::knopf(2, ok, ui::Art::Haupt, "OK");
                sys::neuzeichnen(2);
            }
            2 => {
                // Enter oder Esc schliesst
                let c = sys::taste();
                if c & 0xFF == 0 && matches!((c >> 8) & 0xFF, 13 | 27) {
                    return;
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if id == 1 || id == 2 {
                    return;
                }
            }
            _ => {}
        }
    }
}

/// Systemdienste, die nach einem Absturz neu gestartet werden.
pub const DIENSTE: [&str; 3] = ["@icon", "@taskbar", "@tastatur"];

/// Z145: Ist der interne Speicher fast voll, gehen Einstellungen, Notizen
/// und Lesezeichen verloren – das soll man erfahren, bevor es geschieht.
struct Platzwacht {
    /// nächster Blick (1/100 s)
    naechste: u32,
    gemeldet: bool,
}

/// Unter so viel freiem Platz kommt die Meldung, darüber gilt er wieder als
/// frei (sonst meldete sie sich an der Grenze immer wieder).
const PLATZ_KNAPP: (u64, u64) = (24 << 10, 48 << 10);

impl Platzwacht {
    /// Einmal in der Minute nachsehen.
    fn schritt(&mut self) {
        let jetzt = sys::zeitzaehler();
        if (jetzt.wrapping_sub(self.naechste) as i32) < 0 {
            return;
        }
        self.naechste = jetzt.wrapping_add(6000);
        let Some((gesamt, frei)) = kern::datei::speicherplatz("/sys") else { return };
        if gesamt == 0 || frei >= PLATZ_KNAPP.1 {
            self.gemeldet = false;
        } else if frei < PLATZ_KNAPP.0 && !core::mem::replace(&mut self.gemeldet, true) {
            let text = kern::sprache::t("Storage almost full\nSettings and notes may not be saved.", "Speicher fast voll\nEinstellungen und Notizen gehen vielleicht verloren.");
            let _ = kern::datei::starten("/sys/@notify", &format!("\"{text}\" -tW >einstellungen storage"));
        }
    }
}

/// Warnt, bevor der Akku leer ist: unter 20 % und nochmals unter 10 %.
struct Akkuwacht(u8);

impl Akkuwacht {
    fn schritt(&mut self) {
        let p = crate::konfig::AKKU.load(R);
        // (255: das Board misst keinen; unter Last schwankt die Spannung,
        // darum gilt er erst ab 25 % wieder als geladen)
        if p >= 25 {
            self.0 = 0;
        }
        let stufe = match p {
            0..10 => 2,
            10..20 => 1,
            _ => 0,
        };
        if stufe > self.0 {
            self.0 = stufe;
            let (titel, rest) = (kern::sprache::t("Battery low", "Akku schwach"), kern::sprache::t("left. Please charge.", "übrig. Bitte laden."));
            // unter 10 % bleibt sie stehen
            let bleibt = if stufe == 2 { "d" } else { "" };
            let _ = kern::datei::starten("/sys/@notify", &format!("\"{titel}\n{p} % {rest}\" -t{bleibt}W >einstellungen battery"));
        }
    }
}

/// Wächter (läuft in der Anzeigeschleife, nicht als Programm – so überlebt
/// er jeden Programmabsturz): meldet Abstürze aller Programme und startet
/// abgestürzte Systemdienste neu.
pub fn waechter() {
    for (name, ende) in kern::neue_abstuerze() {
        let grund = match &ende {
            kern::Ende::Absturz(m) => m.lines().last().unwrap_or("Panik").to_string(),
            kern::Ende::SpeicherVoll => speicher_voll().to_string(),
            _ => continue,
        };
        // im Log (Extremtest-Auswertung zählt diese Zeilen); bei „Speicher
        // voll“ dahinter, welche Rust-Belegung scheiterte
        let genauer = match &ende {
            kern::Ende::SpeicherVoll => kern::letzte_volle_belegung()
                .map(|(g, f, b)| format!(" (Belegung {g} Byte, frei {} KB, grösster Block {} KB)", f / 1024, b / 1024))
                .unwrap_or_default(),
            _ => String::new(),
        };
        sys::debug_text(&format!("ABSTURZ: Programm {name}: {grund}{genauer}"));
        // „@fotos“ läuft unsichtbar unter der Sperre: nur ins Log (Z79);
        // „@hintergrund“ hat niemand gestartet
        if !matches!(name.as_str(), "@meldung" | "@fotos" | "@hintergrund") {
            absturz_melden(&name, &grund);
        }
        // (was in `…` steht, kann aus einer Datei des Nutzers sein)
        absturz_aufschreiben(&format!("{name}: {}{genauer}", grund.split('`').next().unwrap_or_default()));
        if DIENSTE.contains(&name.as_str()) {
            let _ = kern::starte_name(&name);
        }
    }
}

/// Board, Fassung und Prüfsumme des laufenden Abbilds (setzt die Firmware).
pub static ABBILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// So oft je Start, damit ein Dienst, der immer wieder abstürzt, nicht
/// dauernd in den Flash schreibt.
const BERICHTE: u32 = 10;

/// Damit sich ein Absturz auch später noch untersuchen lässt: Fassung, Grund
/// und Codeadressen in eine Datei (keine Namen, keine Adressen von Seiten).
/// Die letzten paar bleiben.
pub fn absturz_aufschreiben(was: &str) {
    const DATEI: &str = "/sys/settings/crash.txt";
    static ZAHL: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    if ZAHL.fetch_add(1, core::sync::atomic::Ordering::Relaxed) >= BERICHTE {
        return;
    }
    crate::dateimanager::nachholen(DATEI);
    let alt = crate::notizen::anfang(DATEI, 8192).unwrap_or_default();
    let ab = alt.len().saturating_sub(3000);
    let ab = if ab == 0 { 0 } else { alt.get(ab..).and_then(|r| r.find("\n\n")).map_or(alt.len(), |i| ab + i + 2) };
    let neu = format!("{}{}\n{was}\n\n", &alt[ab..], ABBILD.get().map_or("PC", |a| a));
    crate::dateimanager::ersetzen(DATEI, neu.as_bytes());
}

/// Grund, wenn der Speicher des Programms nicht reichte.
fn speicher_voll() -> &'static str {
    kern::sprache::t("program memory full", "Speicher des Programms voll")
}

/// Absturz melden (Rust-Panik/Speicher voll ohne Neustart, oder nach dem
/// Neustart nach einer CPU-Ausnahme).
pub fn absturz_melden(programm: &str, grund: &str) {
    // (von der Firmware: Die Anzeige stand still)
    if programm == "@anzeige" {
        return melden(
            kern::sprache::t("Restarted", "Neu gestartet"),
            kern::sprache::t("The screen had stopped responding, so the device restarted by itself.", "Der Bildschirm reagierte nicht mehr, darum hat das Gerät selbst neu gestartet."),
        );
    }
    melden(kern::sprache::t("Program crashed", "Programm abgestürzt"), &absturztext(programm, grund));
}

pub fn absturztext(programm: &str, grund: &str) -> String {
    let t = kern::sprache::t;
    if kern::thema::oldschool() {
        format!("{}\n{} {grund}", t("The program \"{}\" crashed and was closed.", "Das Programm \"{}\" ist abgestürzt und wurde beendet.").replace("{}", programm), t("Reason:", "Grund:"))
    } else {
        // Was jetzt hilft; der Grund ist für niemanden am Gerät und steht im Log
        let was = if DIENSTE.contains(&programm) {
            t("“{}” had a problem and was restarted.", "„{}“ hatte ein Problem und wurde neu gestartet.")
        } else if grund == speicher_voll() {
            t("“{}” ran out of memory and was closed. Close other programs, then open it again.", "Für „{}“ reichte der Speicher nicht, darum wurde es beendet. Schliesse andere Programme und öffne es dann noch einmal.")
        } else {
            t("“{}” closed unexpectedly. You can open it again.", "„{}“ wurde unerwartet beendet. Du kannst es wieder öffnen.")
        };
        was.replace("{}", crate::taskmanager::anzeige(programm))
    }
}

// ------------------------------------------------------------ info

#[cfg(not(any(feature = "guition", feature = "waveshare-lcd-x")))]
const BOARD_NAME: &str = "Waveshare ESP32-P4-WIFI6-Touch-LCD-5";
#[cfg(feature = "guition")]
const BOARD_NAME: &str = "Guition JC4880P443C_I_W";
#[cfg(all(feature = "waveshare-lcd-x", not(feature = "guition")))]
const BOARD_NAME: &str = "Waveshare ESP32-P4-WIFI6-Touch-LCD-10.1";

/// „Läuft seit 2 h 05 min“ aus Sekunden seit dem Start.
pub fn laufzeit_text(s: u64) -> String {
    format!("{} {}", kern::sprache::t("Running for", "Läuft seit"), laufzeit_wert(s))
}

/// „2 h 05 min“ aus Sekunden.
fn laufzeit_wert(s: u64) -> String {
    let (t, h, m) = (s / 86_400, s / 3600 % 24, s / 60 % 60);
    if t > 0 {
        format!(
            "{t} {} {h} h",
            kern::sprache::t(if t == 1 { "day" } else { "days" }, if t == 1 { "Tag" } else { "Tage" })
        )
    } else if h > 0 {
        format!("{h} h {m:02} min")
    } else {
        format!("{m} min")
    }
}

/// Info-Dialog: „Anleitung“ (dort zurück zu den Angaben), links neben „OK“.
pub const INFO_HILFE: ui::Lage = (430 - 2 * OK_KNOPF.0 - 8, 201, OK_KNOPF.0, OK_KNOPF.1);

/// Seite „Anleitung“ des Info-Dialogs: Lesen lässt sie sich am Handy oder am
/// Computer besser als hier.
fn anleitung_zeichnen() {
    let (t, f) = (kern::sprache::t, ui::farben());
    let seite = t("https://github.com/TheUnkn0wnC0DE/ESP32-OS/blob/main/docs/guide.md", "https://github.com/TheUnkn0wnC0DE/ESP32-OS/blob/main/docs/anleitung.md");
    let qr = crate::qr::kodieren(seite);
    sys::malen(|z| {
        if let Some(q) = &qr {
            crate::dateiserver::qr_zeichnen(z, q, (16, 8, 184, 184));
        }
        let (x, w) = (218, 212);
        ui::z_text(z, x, 24, w, ui::Schrift::Titel, t("User guide", "Anleitung"), f.text);
        let mut y = 50;
        for absatz in [t("Scan the code with the camera of your phone.", "Lies den Code mit der Kamera deines Handys."), t("The guide covers all programs, the microSD card, backups and problems.", "Sie erklärt alle Programme, die microSD-Karte, die Sicherung und was bei Problemen hilft.")] {
            for zeile in kern::glatt::umbrechen(ui::Schrift::Text, absatz, w) {
                ui::z_text(z, x, y, w, ui::Schrift::Text, &zeile, f.text2);
                y += 19;
            }
            y += 8;
        }
    });
    ui::knopf(3, INFO_HILFE, ui::Art::Normal, t("Back", "Zurück"));
}

/// Info-Dialog „Über ESP32-OS“.
pub fn info() {
    let t = kern::sprache::t;
    let mut stil = kern::thema::oldschool();
    let (mut hilfe, mut neu, mut seite_ab) = (false, false, 0);
    loop {
        match if core::mem::take(&mut neu) { 1 } else { sys::warte_ereignis() } {
            1 => {
                let f = ui::farben();
                let alt = kern::thema::oldschool();
                let (x, y, w, h) = if alt { crate::alt::INFO } else { (92, 6, 456, 300) };
                let titel = format!("{} {}", t("About", "Über"), name());
                if core::mem::replace(&mut stil, alt) != alt {
                    sys::titel(&titel);
                    sys::fenster_bewegen(x, y, w - 1, h - 1);
                }
                sys::neuzeichnen(1);
                sys::fenster(
                    (x as u32) << 16 | (w - 1) as u32,
                    (y as u32) << 16 | (h - 1) as u32,
                    0x33 << 24 | 0xF4F4F4,
                    0,
                    Some(&titel),
                );
                if alt {
                    crate::alt::info_zeichnen(BOARD_NAME);
                    sys::neuzeichnen(2);
                    continue;
                }
                if hilfe {
                    anleitung_zeichnen();
                    ui::knopf(2, (430 - OK_KNOPF.0, 201, OK_KNOPF.0, OK_KNOPF.1), ui::Art::Haupt, "OK");
                    sys::neuzeichnen(2);
                    continue;
                }
                bild_auf(&logo(LOGO_INFO), 18, 6, |_, _| 0);
                let frei = kern::system_frei();
                let rechts = if (frei as u64) < 1 << 32 { crate::einstellungen::mb(frei as u64) } else { "–".into() };
                let programme = kern::liste().len().to_string();
                let laeuft = laufzeit_wert(sys::zeit_ns() / 1_000_000_000);
                sys::malen(|z| {
                    ui::z_text(z, 106, 26, 330, ui::Schrift::Gross, NAME, f.text);
                    ui::z_text(z, 106, 50, 330, ui::Schrift::Text, &format!("Version {VERSION}"), f.text2);
                    ui::z_text(
                        z,
                        106,
                        70,
                        330,
                        ui::Schrift::Klein,
                        t("Runs KolibriOS programs, without emulator", "Führt KolibriOS-Programme aus, ohne Emulator"),
                        f.text2,
                    );
                });
                let zeilen = [
                    (t("Device", "Gerät"), BOARD_NAME),
                    (t("Running for", "Läuft seit"), laeuft.as_str()),
                    (t("Running programs", "Laufende Programme"), programme.as_str()),
                    (t("Free memory", "Freier Speicher"), rechts.as_str()),
                ];
                for (i, (name, wert)) in zeilen.iter().enumerate() {
                    ui::wert_zeile(0, (16, 92 + i as i32 * 26, 414, 26), name, wert, i < 3);
                }
                sys::malen(|z| ui::z_text(z, 16, 221, INFO_HILFE.0 - 24, ui::Schrift::Klein, t("KolibriOS parts: GPL-2.0", "KolibriOS-Teile: GPL-2.0"), f.text2));
                ui::knopf(3, INFO_HILFE, ui::Art::Normal, t("User guide", "Anleitung"));
                ui::knopf(2, (430 - OK_KNOPF.0, 201, OK_KNOPF.0, OK_KNOPF.1), ui::Art::Haupt, "OK");
                sys::neuzeichnen(2);
            }
            2 => {
                let c = sys::taste();
                if c & 0xFF == 0 && matches!((c >> 8) & 0xFF, 13 | 27) {
                    return;
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                if id == 1 || id == 2 {
                    return;
                }
                // (beide Seiten haben den Knopf an derselben Stelle: Ein
                // Doppeltipp führte gleich wieder zurück)
                if id == 3 && !crate::doppeltipp(seite_ab) {
                    hilfe = !hilfe;
                    neu = true;
                    seite_ab = sys::zeitzaehler();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(all(feature = "experimental-hati-eapps", not(feature = "experimental-hati-eapps-no-autostart")))]
    #[test]
    fn hati_admin_autostart_is_independent_of_panel_and_read_failures() {
        for (panel, admin, expected, errors) in [
            (Ok(false), Ok(true), vec![true], vec![]),
            (Ok(true), Ok(false), vec![false], vec![]),
            (Ok(true), Ok(true), vec![false, true], vec![]),
            (Err(-9), Ok(true), vec![true], vec![(false, -9)]),
            (Ok(true), Err(-33), vec![false], vec![(true, -33)]),
        ] {
            let mut started = Vec::new();
            let mut failed = Vec::new();
            super::hati_autostarts(panel, admin, |which| started.push(which), |which, error| failed.push((which, error)));
            assert_eq!(started, expected);
            assert_eq!(failed, errors);
        }
    }

    /// Die Meldung nennt den Grund und was hilft.
    #[test]
    fn startfehler_nennt_grund_und_rat() {
        let s = startfehler("Browser", -30, Some("Musik"));
        let (grund, rat) = s.split_once('\n').expect("zwei Sätze");
        assert!(grund.contains("„Browser“") || grund.contains("“Browser”"), "{s}");
        assert!(rat.contains("„Musik“") || rat.contains("“Music”") || rat.contains("“Musik”"), "{s}");
        assert!(startfehler("Browser", -30, None).lines().count() == 2);
        assert!(!startfehler("Browser", -(kern::datei::NICHT_GEFUNDEN as i32), Some("Musik")).contains("Musik"));
        assert!(startfehler("Browser", -31, None).contains("31"));
        // auch eines ohne Symbol auf dem Desktop heisst, wie es der Nutzer kennt
        assert!(kern::thema::oldschool() || ["Setup", "Einrichtung"].contains(&name_von("ersteinrichtung")), "{}", name_von("ersteinrichtung"));
    }

    #[test]
    fn laufzeit() {
        // Sprache nicht umstellen (gilt für alle Tests im Prozess)
        let v = kern::sprache::t("Running for", "Läuft seit");
        let tag = |en, de| kern::sprache::t(en, de);
        assert_eq!(laufzeit_text(59), format!("{v} 0 min"));
        assert_eq!(laufzeit_text(7_500), format!("{v} 2 h 05 min"));
        assert_eq!(laufzeit_text(86_400 + 3 * 3600), format!("{v} 1 {} 3 h", tag("day", "Tag")));
        assert_eq!(laufzeit_text(3 * 86_400), format!("{v} 3 {} 0 h", tag("days", "Tage")));
        // Z37: über 497 Tage (u32-Hundertstel liefen dort über)
        assert_eq!(laufzeit_text(600 * 86_400 + 7_500), format!("{v} 600 {} 2 h", tag("days", "Tage")));
    }

    use super::*;

    #[test]
    fn meldung_bricht_lange_woerter_und_zeilen() {
        let passt = |z: &[String]| z.iter().all(|z| kern::glatt::breite(ui::Schrift::Text, z) <= 320);
        let pfad = "/sd0/1/ESP32-OS/Programme/ein_sehr_langer_ordnername/noch_einer/und_noch_viel_mehr/programm.kex";
        let z = meldung_zeilen(&format!("Absturz in {pfad}"), 320, 8);
        assert!(passt(&z) && z.len() >= 2, "{z:?}");
        assert_eq!(z.concat().replace(' ', ""), format!("Absturzin{pfad}"));
        assert_eq!(meldung_zeilen("kurz und gut", 320, 8), ["kurz und gut"]);
        // zu viele Zeilen: abgeschnitten mit „…“
        let z = meldung_zeilen(&"zeile\n".repeat(20), 320, 5);
        assert_eq!((z.len(), z[4].as_str()), (5, "zeile …"));
        assert!(passt(&meldung_zeilen(&"wort ".repeat(400), 320, 6)));
    }

    /// Was einen Platz im neuen Satz hat, zeigt der Stil „KolibriOS“ als altes
    /// Symbol: Es muss in der Firmware sein (GEBRAUCHT in build.rs).
    #[test]
    fn alte_symbole_sind_dabei() {
        let fehlen: Vec<usize> = crate::symbole::nummern().filter(|&i| erzeugt::SYMBOLE_32[i].1 == 0).collect();
        assert!(fehlen.is_empty(), "{fehlen:?}");
    }

    /// O1: Die beim Bauen zerlegten Symbole stimmen mit dem Streifen überein.
    #[test]
    fn symbole_wie_streifen() {
        let s =
            kolibri::dekoder::dekodieren(include_bytes!("../daten/icons32.png")).expect("PNG").1.pop().expect("Bild");
        assert_eq!(s.h as usize / 32, erzeugt::SYMBOLE_ANZAHL);
        for i in (0..erzeugt::SYMBOLE_ANZAHL).filter(|&i| erzeugt::SYMBOLE_32[i].1 > 0) {
            let k = symbol_entpacken(&erzeugt::SYMBOLE_32, i, 32);
            assert_eq!(k.px, s.px[i * 1024..(i + 1) * 1024], "Symbol {i} 32×32");
        }
    }

    /// Kein Eintrag steht ohne Bild da: Was Menüs, Desktop, Einstellungen und
    /// App-Store zeigen, kommt in die Firmware (am Gerät fehlte es still).
    #[test]
    fn symbole_dabei() {
        let mut v: Vec<(String, usize)> = crate::anwendungen().iter().map(|a| (a.programm.into(), a.symbol)).collect();
        for o in crate::startmenue::ORDNER {
            v.extend(crate::startmenue::eintraege(o).into_iter().chain(crate::alt::menue_eintraege(o)).map(|e| (e.0, e.2)));
        }
        v.extend(crate::alt::seiten::KACHELN.iter().map(|k| (k.2.into(), k.3)));
        v.extend(crate::appstore::KATALOG.iter().map(|e| (e.titel_de.into(), e.symbol)));
        v.extend(crate::symbole::SATZ.iter().map(|s| (format!("{:?}", s.1), s.0)));
        // Orte im Dateimanager des Stils „KolibriOS“
        v.extend([7, 37, 50].map(|i| ("Ort".into(), i)));
        for (name, i) in v {
            assert!(erzeugt::SYMBOLE_32[i].1 > 0, "{name}: Symbol {i} fehlt in GEBRAUCHT (desktop/build.rs)");
        }
    }
}
