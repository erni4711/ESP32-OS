//! WLAN (Block D) über den ESP32-C6: esp_hosted (SDIO) + esp_wifi_remote,
//! angesteuert über `komponenten/esp32os/wlan.c`. Der Treiber [`C6`] wird
//! beim Start bei `kern::wlan` angemeldet; ein eigener Faden führt
//! `kern::wlan::wache` aus (Zustand, automatisch verbinden).
//!
//! Bekannte Netze liegen im NVS (Namensraum „pudding“, Schlüssel
//! `wlan_netze`). Zugangsdaten erscheinen nie im Log. Test-Zugangsdaten
//! kommen nur aus der lokalen, von Git ignorierten Datei `wlan.local`
//! (Build-Variablen, `bauen_flashen.ps1 -Wlan`).

use core::ffi::{c_char, c_int, c_uint};
use konsole::start::Speicher;
use std::ffi::CString;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
struct ZustandRoh {
    bereit: c_int,
    verbindet: c_int,
    verbunden: c_int,
    /// IPv4 in Netzwerk-Bytefolge.
    ip: c_uint,
    rssi: c_int,
    kanal: c_int,
    /// Bit 0 = b, 1 = g, 2 = n, 3 = ax; Bit 7 = ausgehandelt (sonst:
    /// Fähigkeiten des Zugangspunkts, alte C6-Firmware).
    phy: c_int,
    grund: c_int,
    /// Netzmaske, Gateway, DNS (Netzwerk-Bytefolge).
    maske: c_uint,
    gateway: c_uint,
    dns: c_uint,
    mac: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NetzRoh {
    ssid: [c_char; 33],
    rssi: c_int,
    kanal: c_int,
    sicherheit: c_int,
    ax: c_int,
}

unsafe extern "C" {
    fn esp32os_wlan_start() -> c_int;
    fn esp32os_wlan_verbinden(ssid: *const c_char, passwort: *const c_char, kanal: c_int) -> c_int;
    fn esp32os_wlan_trennen() -> c_int;
    fn esp32os_wlan_mitgebracht(ssid: *mut c_char, passwort: *mut c_char) -> c_int;
    fn esp32os_wlan_zustand(z: *mut ZustandRoh) -> c_int;
    static mut esp32os_signal_alter: c_int;
    fn esp32os_wlan_suchen(liste: *mut NetzRoh, max: c_int) -> c_int;
    fn esp32os_wlan_versionen(host: *mut u32, cp: *mut u32, cp_ziel: *mut c_char, ziel_len: c_int) -> c_int;
    #[cfg(esp32os_c6_ota)]
    fn esp32os_c6_ota(bild: *const u8, n: u32, alte_firmware: c_int) -> c_int;
    fn esp32os_wlan_sparen(an: c_int) -> c_int;
    fn esp32os_wlan_ausgefallen() -> c_int;
    fn esp32os_wlan_neu_starten() -> c_int;
    fn esp32os_wlan_test_ausfall();
    fn esp32os_wlan_pausen(an: c_int) -> c_int;
    fn esp32os_wlan_pakete() -> c_int;
    fn esp32os_ntp_start() -> c_int;
    fn esp32os_ntp_stopp();
    fn esp32os_ntp_gestellt() -> c_int;
}

/// Z21: angezeigter Name → echte SSID-Bytes (nur Namen, die kein UTF-8
/// sind), aus der letzten Suche.
static ROH_NAMEN: std::sync::Mutex<Vec<(String, Vec<u8>)>> = std::sync::Mutex::new(Vec::new());

/// Versionen von esp_hosted (Host) und C6-Firmware als (Haupt, Neben, Fix).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versionen {
    pub host: (u8, u8, u8),
    /// `None`, wenn der C6 die Abfrage nicht beantwortet.
    pub cp: Option<(u8, u8, u8)>,
    pub cp_ziel: String,
}

fn drei(v: u32) -> (u8, u8, u8) {
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Versionen abfragen (nach dem Start).
pub fn versionen() -> Versionen {
    let (mut h, mut c) = (0u32, 0u32);
    let mut ziel = [0 as c_char; 16];
    // SAFETY: Ausgaben in lokale Variablen, Puffergrösse übergeben.
    let r = unsafe { esp32os_wlan_versionen(&mut h, &mut c, ziel.as_mut_ptr(), ziel.len() as c_int) };
    let b: Vec<u8> = ziel.iter().take_while(|&&x| x != 0).map(|&x| x as u8).collect();
    Versionen { host: drei(h), cp: (r == 0).then(|| drei(c)), cp_ziel: String::from_utf8_lossy(&b).into_owned() }
}

/// C2 (W2), Entwicklungs-Build `ESP32OS_C6_OTA` (Board-Test 6, nur mit OK
/// des Nutzers): die eigene C6-Firmware (werkzeuge/c6_bauen.ps1) vom P4 aus
/// auf den C6 schreiben – einmal je Build (NVS-Merker), danach Neustart des
/// Boards (der P4 setzt den C6 beim Start zurück, er startet die neue
/// Firmware). Rückweg: die C6-Firmware schaltet selbst auf die alte zurück,
/// wenn sich der P4 in der Probezeit nicht meldet (c6_firmware/main/main.c).
#[cfg(esp32os_c6_ota)]
fn c6_aktualisieren(alte_firmware: bool) {
    static BILD: &[u8] = include_bytes!(env!("ESP32OS_C6_BILD"));
    const MERKER: &str = "c6_ota";
    let Ok(n) = crate::store::Nvs::open() else {
        log::error!("C6-Update: NVS nicht offen – kein Update");
        return;
    };
    if n.lesen(MERKER).is_some() {
        log::warn!("C6-Update: schon einmal versucht (NVS „{MERKER}“) – kein zweites Mal");
        return;
    }
    n.schreiben(MERKER, &[1]);
    let laenge = BILD.len() as u32;
    let _ = std::thread::Builder::new().name("c6_ota".into()).stack_size(8192).spawn(move || {
        // SAFETY: Bild ist statisch, Länge passt.
        let r = unsafe { esp32os_c6_ota(BILD.as_ptr(), laenge, c_int::from(alte_firmware)) };
        if r == 0 {
            log::warn!("C6-Update: fertig – Neustart in 3 s");
            std::thread::sleep(std::time::Duration::from_secs(3));
            // SAFETY: Neustart des Boards (setzt auch den C6 zurück).
            unsafe { esp_idf_svc::sys::esp_restart() };
        } else {
            log::error!("C6-Update: gescheitert ({r}) – alte C6-Firmware bleibt aktiv");
        }
    });
}

fn ip_text(ip: [u8; 4]) -> String {
    format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
}

const NVS_SCHLUESSEL: &str = "wlan_netze";
const NVS_FORMAT: u8 = 1;

/// Bekannte Netze → NVS-Blob: Format-Byte, dann je Netz Länge + SSID,
/// Länge + Passwort.
pub fn netze_kodieren(netze: &[(String, String)]) -> Vec<u8> {
    let mut b = vec![NVS_FORMAT];
    for (s, p) in netze {
        for t in [s, p] {
            let t = &t.as_bytes()[..t.len().min(64)];
            b.push(t.len() as u8);
            b.extend_from_slice(t);
        }
    }
    b
}

/// NVS-Blob → bekannte Netze (unbekanntes Format oder abgeschnitten: leer
/// bzw. bis zum letzten vollständigen Eintrag).
pub fn netze_dekodieren(b: &[u8]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if b.first() != Some(&NVS_FORMAT) {
        return v;
    }
    let feld = |i: &mut usize| -> Option<String> {
        let n = usize::from(*b.get(*i)?);
        let t = b.get(*i + 1..*i + 1 + n)?;
        *i += 1 + n;
        Some(String::from_utf8_lossy(t).into_owned())
    };
    let mut i = 1;
    while i < b.len() {
        let (Some(s), Some(p)) = (feld(&mut i), feld(&mut i)) else { break };
        v.push((s, p));
    }
    v
}

/// Ein Netz, das der Funkteil selbst gespeichert hatte (siehe wlan.c), in die
/// Liste der bekannten Netze aufnehmen – nur solange sie leer ist: Sonst käme
/// ein vergessenes Netz zurück.
fn mitgebrachtes_uebernehmen() {
    use kern::wlan::Treiber;
    let (mut s, mut p) = ([0 as c_char; 33], [0 as c_char; 65]);
    // SAFETY: Puffer der verlangten Grösse, danach mit 0 beendet.
    if unsafe { esp32os_wlan_mitgebracht(s.as_mut_ptr(), p.as_mut_ptr()) } == 0 {
        return;
    }
    let text = |b: &[c_char]| String::from_utf8(b.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect()).ok();
    if let (Some(s), Some(p)) = (text(&s), text(&p))
        && C6.laden().is_empty()
    {
        C6.sichern(&[(s, p)]);
    }
}

/// Treiber für `kern::wlan`.
pub struct C6;

impl kern::wlan::Treiber for C6 {
    fn test(&self, was: &str) {
        // SAFETY: setzt nur den C6 zurück (sein Reset-Anschluss) bzw. stellt
        // seine Pausen ein.
        unsafe {
            match was {
                "kaputt" => esp32os_wlan_test_ausfall(),
                _ => log::info!("WLAN: Pausen des Funkteils vorher {}, jetzt {was}", esp32os_wlan_pausen(c_int::from(was != "wach"))),
            }
        }
    }

    fn zustand(&self) -> kern::wlan::Zustand {
        let mut z = ZustandRoh::default();
        // SAFETY: einfache Zahl; Ausgabe in lokale Struktur.
        unsafe {
            esp32os_signal_alter = kern::wlan::signal_alter_ms() as c_int * 1000;
            esp32os_wlan_zustand(&mut z);
        }
        kern::wlan::Zustand {
            bereit: z.bereit != 0,
            verbindet: z.verbindet != 0,
            verbunden: z.verbunden != 0,
            ip: z.ip.to_le_bytes(),
            rssi: z.rssi,
            kanal: z.kanal.clamp(0, 255) as u8,
            he: z.phy & 8 != 0,
            grund: z.grund.clamp(0, 0xFFFF) as u16,
            maske: z.maske.to_le_bytes(),
            gateway: z.gateway.to_le_bytes(),
            dns: z.dns.to_le_bytes(),
            mac: z.mac,
        }
    }

    fn suchen(&self) -> Result<Vec<kern::wlan::Netz>, i32> {
        let mut roh_namen = Vec::new();
        let mut roh = vec![NetzRoh { ssid: [0; 33], rssi: 0, kanal: 0, sicherheit: 0, ax: 0 }; 32];
        // SAFETY: Puffer für 32 Einträge.
        let n = unsafe { esp32os_wlan_suchen(roh.as_mut_ptr(), roh.len() as c_int) };
        if n < 0 {
            return Err(-n);
        }
        let netze: Vec<kern::wlan::Netz> = roh[..n as usize]
            .iter()
            .map(|r| {
                let b: Vec<u8> = r.ssid.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
                let ssid = String::from_utf8_lossy(&b).into_owned();
                if ssid.as_bytes() != b.as_slice() {
                    roh_namen.push((ssid.clone(), b));
                }
                kern::wlan::Netz {
                    ssid,
                    rssi: r.rssi,
                    kanal: r.kanal.clamp(0, 255) as u8,
                    sicherheit: kern::wlan::Sicherheit::aus_authmode(r.sicherheit),
                    ax: r.ax != 0,
                }
            })
            .collect();
        // im Kern-Abschnitt: Sperrobjekt und Liste in den System-Heap. Hier
        // läuft das suchende Programm – sein Heap ist nach dem Ende weg, die
        // nächste Suche griff ins Leere (Dauerprobe 22.12.: WLAN-Seite der
        // Einstellungen, danach WLAN-Analyse → Absturz des Systems)
        kern::kern_abschnitt(|| {
            if let Ok(mut r) = ROH_NAMEN.lock() {
                *r = roh_namen.clone();
            }
        });
        kern::kern_abschnitt(|| {
            for (i, n) in netze.iter().enumerate() {
                // (je Name das stärkste)
                if !netze.iter().enumerate().any(|(j, m)| m.ssid == n.ssid && (m.rssi, j) > (n.rssi, i)) {
                    kanal_merken(&n.ssid, n.kanal);
                }
            }
        });
        Ok(netze)
    }

    fn verbinden(&self, ssid: &str, passwort: &str) -> Result<(), i32> {
        // Z21: Namen, die kein UTF-8 sind (etwa Latin-1-Umlaute älterer
        // Router), mit den echten Bytes aus der letzten Suche – der
        // angezeigte Name mit Ersatzzeichen passte nie
        let bytes = kern::kern_abschnitt(|| ROH_NAMEN.lock().ok().and_then(|r| r.iter().find(|(n, _)| n == ssid).map(|(_, b)| b.clone())));
        let bytes = bytes.unwrap_or_else(|| ssid.as_bytes().to_vec());
        let (Ok(s), Ok(p)) = (CString::new(bytes), CString::new(passwort)) else { return Err(-1) };
        // SAFETY: gültige C-Zeichenketten während des Aufrufs.
        match unsafe { esp32os_wlan_verbinden(s.as_ptr(), p.as_ptr(), kanal_nehmen(ssid)) } {
            0 => Ok(()),
            e => Err(e),
        }
    }

    fn trennen(&self) {
        // SAFETY: einfacher Aufruf.
        unsafe { esp32os_wlan_trennen() };
    }

    fn laden(&self) -> Vec<(String, String)> {
        crate::store::Nvs::open().ok().and_then(|n| n.lesen(NVS_SCHLUESSEL)).map(|b| netze_dekodieren(&b)).unwrap_or_default()
    }

    fn sichern(&self, netze: &[(String, String)]) -> bool {
        match crate::store::Nvs::open() {
            Ok(n) => {
                let b = netze_kodieren(netze);
                n.schreiben(NVS_SCHLUESSEL, &b);
                // Ist das NVS voll, steht dort noch die alte Liste
                let ok = n.lesen(NVS_SCHLUESSEL).as_ref() == Some(&b);
                log::info!("WLAN: {} bekannte Netze gespeichert: {ok}", netze.len());
                // Ein vergessenes Netz hinterlässt auch seinen Kanal nicht
                let bekannt = |k: Vec<u8>| netze.iter().any(|(s, _)| Some(s.as_bytes()) == k.get(1..));
                if n.lesen(NVS_KANAL).is_some_and(|k| !bekannt(k)) {
                    n.loeschen(NVS_KANAL);
                }
                ok
            }
            Err(e) => {
                log::error!("WLAN: NVS: {e}");
                false
            }
        }
    }
}

/// Auf welchem Kanal ein Netz zuletzt war (Suche oder Verbindung).
static KANAELE: std::sync::Mutex<Vec<(String, u8)>> = std::sync::Mutex::new(Vec::new());
/// Dasselbe für das zuletzt verbundene Netz, über Neustarts: Kanal, Name.
const NVS_KANAL: &str = "wlan_kanal";

/// (im Kern-Abschnitt aufrufen: Die Liste gehört dem System)
fn kanal_merken(ssid: &str, kanal: u8) {
    if ssid.is_empty() || kanal == 0 {
        return;
    }
    let Ok(mut k) = KANAELE.lock() else { return };
    k.retain(|x| x.0 != ssid);
    k.insert(0, (ssid.to_string(), kanal));
    k.truncate(16);
}

/// Kanal für den nächsten Versuch, 0 = unbekannt. Gilt für einen Versuch: Geht
/// er daneben, sucht der nächste überall.
fn kanal_nehmen(ssid: &str) -> c_int {
    kern::kern_abschnitt(|| {
        let mut k = KANAELE.lock().ok()?;
        let i = k.iter().position(|x| x.0 == ssid)?;
        Some(c_int::from(k.swap_remove(i).1))
    })
    .unwrap_or(0)
}

fn kanal_laden() {
    let Some(b) = crate::store::Nvs::open().ok().and_then(|n| n.lesen(NVS_KANAL)) else { return };
    if let Some((&kanal, name)) = b.split_first()
        && let Ok(name) = core::str::from_utf8(name)
    {
        kanal_merken(name, kanal);
    }
}

/// Verbunden: Der Kanal gilt wieder, auch nach dem nächsten Einschalten.
fn kanal_sichern(kanal: u8) {
    let Some(ssid) = kern::wlan::verbunden_mit() else { return };
    kanal_merken(&ssid, kanal);
    let Ok(n) = crate::store::Nvs::open() else { return };
    let mut b = vec![kanal];
    b.extend_from_slice(ssid.as_bytes());
    if n.lesen(NVS_KANAL).as_ref() != Some(&b) {
        n.schreiben(NVS_KANAL, &b);
    }
}

/// Bildschirm dunkel (Schoner/Ruhezustand): WLAN spart Strom per iTWT (W5).
/// Setzt die Anzeigeschleife; der WLAN-Faden folgt (RPCs können warten).
pub static SPAREN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Interner RAM, den die Bildpuffer für das WLAN frei lassen (Bytes).
pub const INTERN_RESERVE: usize = 64 * 1024;

/// Freier interner RAM (für W1/W7).
fn intern_frei() -> usize {
    // SAFETY: reine Abfrage.
    unsafe { esp_idf_svc::sys::heap_caps_get_free_size(esp_idf_svc::sys::MALLOC_CAP_INTERNAL) }
}

/// Darf der Funkteil zwischen zwei Baken schlafen ([`kern::wlan::Pausen`])?
/// false: Er hat es nicht angenommen.
fn pausen_stellen(an: bool) -> bool {
    // SAFETY: einfacher Aufruf.
    let r = unsafe { esp32os_wlan_pausen(c_int::from(an)) };
    if r < 0 {
        log::warn!("WLAN: Pausen des Funkteils {} abgelehnt, Code 0x{:x}", if an { "an" } else { "aus" }, -r);
    } else {
        log::info!("WLAN: Der Funkteil {}", if an { "macht Pausen (Bildschirm dunkel)" } else { "bleibt wach" });
    }
    r >= 0
}

/// Der Start des Funkteils ist vorbei (gelungen oder nicht).
static GESTARTET: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Wartet, bis das Gerät im WLAN ist oder feststeht, dass es dauert (für die
/// SD-Karte: Sie zu suchen hält den Funkteil sonst auf).
pub fn abwarten() {
    let warten = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    for _ in 0..200 {
        if GESTARTET.load(core::sync::atomic::Ordering::Relaxed) {
            break;
        }
        warten(20);
    }
    for i in 0..40 {
        let z = kern::wlan::zustand();
        if z.verbunden || i >= 10 && !z.verbindet {
            return;
        }
        warten(100);
    }
}

/// WLAN im Hintergrund starten, Treiber anmelden, danach alle 0,5 s
/// (beim Verbinden alle 0,1 s) `kern::wlan::wache`. Mit Build-Variablen aus `wlan.local`
/// (`bauen_flashen.ps1 -Wlan`) ist das Testnetz bekannt (Anzeige
/// anonymisiert, siehe `kern::wlan::test_netz_setzen`); ist noch kein Netz
/// gemerkt, wird einmal damit verbunden (ohne es zu merken).
/// Protokolliert nur Zustand, IP, Signal, Kanal und PHY – nie SSID oder
/// Passwort.
pub fn im_hintergrund_starten() {
    kern::wlan::start_melden(false);
    // Den IP-Stapel vor allen Programmen: Der Funkteil braucht rund eine
    // Sekunde (und kommt vielleicht nie). Ein Socket davor bräche in lwIP mit
    // abort() ab und risse das ganze Gerät mit.
    // SAFETY: darf mehrmals gerufen werden (`esp32os_wlan_start` tut es auch).
    let r = unsafe { esp_idf_svc::sys::esp_netif_init() };
    if r != 0 {
        log::error!("WLAN: IP-Stapel startet nicht, Code 0x{r:x}");
    }
    // Startwächter: Ein hängender Start (z. B. kein interner RAM) soll im Log
    // auffallen statt still zu bleiben.
    // (die Stapel hier liegen im PSRAM: Diese Fäden warten fast nur)
    let _ = crate::update::psram_faden(c"wlan_w", 3072, || {
        std::thread::sleep(std::time::Duration::from_secs(15));
        if !GESTARTET.load(core::sync::atomic::Ordering::Relaxed) {
            log::error!("WLAN: Start nach 15 s nicht fertig (interner RAM frei {} KB) – hängt", intern_frei() / 1024);
        }
    });
    let _ = crate::update::psram_faden(c"wlan", 8192, || {
        if !crate::speicher::karte_nach_wlan() {
            crate::speicher::karte_abwarten();
        }
        kanal_laden();
        let frei_vorher = intern_frei();
        let t0 = crate::hw::now_us();
        // SAFETY: einmaliger Start.
        let r = unsafe { esp32os_wlan_start() };
        GESTARTET.store(true, core::sync::atomic::Ordering::Relaxed);
        if r != 0 {
            log::error!("WLAN: Start fehlgeschlagen, Code 0x{r:x} – kein WLAN");
            kern::wlan::start_melden(true);
            return;
        }
        log::info!(
            "WLAN: Transport zum C6 bereit, WLAN gestartet in {} ms, interner RAM frei {} → {} KB",
            (crate::hw::now_us() - t0) / 1000,
            frei_vorher / 1024,
            intern_frei() / 1024
        );
        // Versionen nebenher (alte C6-Firmware antwortet nicht → 5 s warten)
        let _ = crate::update::psram_faden(c"wlan_ver", 4096, || {
            let v = versionen();
            let (a, b, c) = v.host;
            match v.cp {
                Some((x, y, z)) => log::info!(
                    "WLAN: Versionen Host {a}.{b}.{c}, Koprozessor {} {x}.{y}.{z} – {}",
                    v.cp_ziel,
                    if (x, y, z) == v.host { "gleich" } else { "VERSCHIEDEN (W2)" }
                ),
                None => log::warn!(
                    "WLAN: Versionen Host {a}.{b}.{c}, Koprozessor {} kennt die Versionsabfrage nicht (alte Firmware, siehe eh_init_evt)",
                    v.cp_ziel
                ),
            }
            #[cfg(esp32os_c6_ota)]
            if v.cp != Some(v.host) {
                // ohne Versionsantwort: alte Firmware (vor 2.6, ohne activate)
                c6_aktualisieren(v.cp.is_none());
            }
        });
        mitgebrachtes_uebernehmen();
        kern::wlan::treiber_setzen(Box::new(C6));
        // Updates und App-Store von GitHub (U1, D3), je Board nur dessen
        // Dateien (update.rs); Entwicklung: lokale Testquelle
        if crate::update::verfuegbar() {
            kern::aktualisierung::quelle_setzen(Box::new(crate::update::GitHub));
            kern::aktualisierung::abbilder_setzen(Box::new(crate::update::GitHubAbbilder));
        }
        // Q2: HTTPS-Abrufe der Programme (Wetter-App)
        kern::abruf::abrufer_setzen(Box::new(crate::update::Https));
        if !kern::native_http::set_getter(crate::update::native_authenticated_get) {
            log::error!("Native app: HTTP connector was already registered");
        }
        if !kern::native_http::set_controlled_getter(crate::update::native_authenticated_get_controlled) {
            log::error!("Native app: controlled HTTP connector was already registered");
        }
        if !kern::native_http::set_streamer(crate::update::native_authenticated_get_streamed) {
            log::error!("Native app: streaming HTTP connector was already registered");
        }
        if !kern::native_http::set_public_streamer(crate::update::native_public_get_streamed) {
            log::error!("Native app: public streaming HTTP connector was already registered");
        }
        // Entwicklung (W8): Durchsatz-Messung mit werkzeuge/durchsatz.py,
        // Testdateien mit werkzeuge/datei_senden.py
        if option_env!("ESP32OS_DURCHSATZ").is_some() || option_env!("ESP32OS_DATEI_EMPFANG").is_some() {
            crate::durchsatz::starten();
        }
        // Entwicklung (Autopilot-Läufe wiederholbar): gemerkte Netze löschen
        if option_env!("ESP32OS_WLAN_VERGESSEN").is_some() {
            for s in kern::wlan::bekannte() {
                kern::wlan::vergessen(&s);
            }
            log::warn!("WLAN: gemerkte Netze gelöscht (ESP32OS_WLAN_VERGESSEN)");
        }
        log::info!("WLAN: {} bekannte Netze", kern::wlan::bekannte().len());
        let mut t_verbinden = None;
        // Testnetz (nur Entwicklungs-Builds): bis zur ersten Verbindung alle
        // 15 s erneut versuchen – das automatische Wiederverbinden kennt nur
        // gemerkte Netze, ein einmal gescheiterter Versuch (Extremtest 6.12.:
        // Grund 201, Zugangspunkt kurz nicht gefunden) liess das Board sonst
        // ohne Netz
        let mut testnetz_nochmal_ms: Option<u64> = None;
        if let (Some(s), Some(p)) = (option_env!("ESP32OS_WLAN_SSID"), option_env!("ESP32OS_WLAN_PASSWORT")) {
            kern::wlan::test_netz_setzen(s, p);
            if kern::wlan::bekannte().is_empty() {
                testnetz_nochmal_ms = Some(15_000);
                log::info!("WLAN: verbinde mit dem Testnetz aus wlan.local (nicht gemerkt)");
                t_verbinden = Some(crate::hw::now_us());
                if let Err(e) = kern::wlan::verbinden(s, p, false) {
                    log::error!("WLAN: Verbinden abgelehnt, Code 0x{e:x}");
                }
            }
        }
        let start = crate::hw::now_us();
        let mut ntp_laeuft = false;
        // iTWT: zuletzt angefordert (Bildschirm dunkel) – nur bei Verbindung
        let mut spart = false;
        let mut dunkel = false;
        // Alte C6-Firmware kennt iTWT nicht (keine Antwort): nicht bei jedem
        // Abdunkeln erneut 5 s warten
        let mut itwt_moeglich = true;
        let mut pausen = kern::wlan::Pausen::default();
        let mut nach_wlan_gestartet = false;
        let mut seitenliste_gestartet = false;
        let mut update_getestet = false;
        // Der Funkteil ist ausgefallen: Versuche, ihn neu zu starten
        let (mut ausfaelle, mut neustart_ab_ms) = (0u32, 0u64);
        loop {
            let jetzt_ms = ((crate::hw::now_us() - start) / 1000) as u64;
            // SAFETY: liest eine Zahl.
            if unsafe { esp32os_wlan_ausgefallen() } != 0 && jetzt_ms >= neustart_ab_ms {
                log::error!("WLAN: Der Funkteil antwortet nicht mehr und startet neu (Versuch {})", ausfaelle + 1);
                let t = crate::hw::now_us();
                // SAFETY: wartet laufende Aufträge ab, danach gehört der
                // Funkteil diesem Faden.
                let r = unsafe { esp32os_wlan_neu_starten() };
                let ms = (crate::hw::now_us() - t) / 1000;
                if r == 0 {
                    log::warn!("WLAN: Der Funkteil läuft wieder nach {ms} ms, interner RAM frei {} KB", intern_frei() / 1024);
                    ausfaelle = 0;
                    spart = false;
                    pausen = kern::wlan::Pausen::default();
                    kern::wlan::jetzt_versuchen();
                } else {
                    ausfaelle += 1;
                    log::error!("WLAN: Neustart des Funkteils gescheitert nach {ms} ms, Code 0x{r:x}");
                    // immer seltener, höchstens alle 5 min
                    neustart_ab_ms = jetzt_ms + ms as u64 + (5_000 << ausfaelle.min(6));
                    if ausfaelle == 3 {
                        desktop::wlan::ausgefallen();
                    }
                }
            }
            // Bildschirm wieder an: nicht die Pause abwarten
            if core::mem::replace(&mut dunkel, SPAREN.load(core::sync::atomic::Ordering::Relaxed)) && !dunkel {
                kern::wlan::jetzt_versuchen();
            }
            for e in kern::wlan::wache(jetzt_ms) {
                match e {
                    kern::wlan::Ereignis::Verbunden { ip, rssi, kanal, he } => {
                        testnetz_nochmal_ms = None;
                        // Entwicklung (W9): Programm starten, sobald das Netz steht
                        if let Some(prog) = option_env!("ESP32OS_START_NACH_WLAN").filter(|_| !nach_wlan_gestartet) {
                            nach_wlan_gestartet = true;
                            let (name, param) = prog.split_once(' ').unwrap_or((prog, ""));
                            let r = kern::datei::starten(&format!("/sys/{name}"), param);
                            log::info!("WLAN: {prog} gestartet ({r})");
                        }
                        // Entwicklung (BR1/BR2): Seitenliste im Browser abarbeiten
                        if option_env!("ESP32OS_SEITENLISTE").is_some() && !seitenliste_gestartet {
                            seitenliste_gestartet = true;
                            crate::seitenliste::starten();
                        }
                        // Entwicklung (U1): Selbsttest HTTPS/Prüfsumme/Abbild
                        if option_env!("ESP32OS_UPDATE_TEST").is_some() && !update_getestet {
                            update_getestet = true;
                            if !crate::update::psram_faden(c"update_test", 16 * 1024, crate::update::selbsttest) {
                                log::error!("UPDATE-TEST: Faden nicht gestartet");
                            }
                        }
                        let dauer = t_verbinden.take().map(|t| format!(" in {} ms", (crate::hw::now_us() - t) / 1000)).unwrap_or_default();
                        let mut roh = ZustandRoh::default();
                        // SAFETY: Ausgabe in lokale Struktur (Wert zwischengespeichert).
                        unsafe { esp32os_wlan_zustand(&mut roh) };
                        kanal_sichern(kanal);
                        let quelle = if roh.phy & 0x80 != 0 { "ausgehandelt" } else { "laut Zugangspunkt, C6 kann 802.11ax" };
                        log::info!(
                            "WLAN: verbunden{dauer}, IP {}, Signal {rssi} dBm, Kanal {kanal}, PHY {} ({quelle})",
                            ip_text(ip),
                            if he { "802.11ax (HE)" } else { "802.11n oder älter" }
                        );
                    }
                    kern::wlan::Ereignis::Getrennt { grund } => log::warn!("WLAN: getrennt, Grund {grund}"),
                    kern::wlan::Ereignis::Versuch { nr } => {
                        t_verbinden = Some(crate::hw::now_us());
                        log::info!("WLAN: automatischer Versuch mit bekanntem Netz Nr. {nr}");
                    }
                    kern::wlan::Ereignis::KeinBekanntesNetz => log::info!("WLAN: kein bekanntes Netz in Reichweite"),
                    kern::wlan::Ereignis::NichtGesichert { gemerkt } => desktop::wlan::nicht_gesichert(gemerkt),
                }
            }
            // Pausen des Funkteils: ab Werk immer an, und jede Antwort dauert
            // 60 statt 2 ms (gemessen mit ping, 25.12.)
            // SAFETY: liest eine Zahl.
            let pakete = unsafe { esp32os_wlan_pakete() };
            let neu = pausen.neu(jetzt_ms, dunkel, kern::wlan::zustand().verbunden, pakete);
            if neu == Some(true) && !pausen_stellen(true) {
                pausen = kern::wlan::Pausen::default();
            }
            // Stromsparen (W5): bei dunklem Bildschirm iTWT vereinbaren
            // (das geht nur, solange er Pausen machen darf)
            let soll = SPAREN.load(core::sync::atomic::Ordering::Relaxed) && pausen.an() && kern::wlan::zustand().verbunden && itwt_moeglich;
            if soll != spart {
                // SAFETY: einfacher Aufruf (Ergebnis als Ereignis im C-Teil).
                let r = unsafe { esp32os_wlan_sparen(c_int::from(soll)) };
                if r == 0 {
                    log::info!("WLAN: iTWT {} angefordert", if soll { "Einrichtung" } else { "Abbau" });
                } else if r == -1 {
                    // ESP_FAIL: keine Antwort vom C6 (RPC unbekannt)
                    log::warn!("WLAN: iTWT – der C6 antwortet nicht (Firmware zu alt, siehe W2); bis zum Neustart kein weiterer Versuch");
                    itwt_moeglich = false;
                } else {
                    log::warn!("WLAN: iTWT {} abgelehnt, Code 0x{r:x}", if soll { "Einrichtung" } else { "Abbau" });
                }
                spart = soll && itwt_moeglich;
            }
            if !kern::wlan::zustand().verbunden {
                spart = false;
            }
            if neu == Some(false) && !pausen_stellen(false) {
                pausen = kern::wlan::Pausen::default();
            }
            // Internetzeit (W3b): mit WLAN starten, beim Ausschalten anhalten
            let an = kern::zeit::ntp_an();
            if an && !ntp_laeuft && kern::wlan::zustand().verbunden {
                // SAFETY: einfacher Aufruf (lwIP läuft, IP vorhanden).
                let r = unsafe { esp32os_ntp_start() };
                ntp_laeuft = r == 0;
                if ntp_laeuft {
                    log::info!("NTP: Abgleich gestartet (pool.ntp.org)");
                } else {
                    log::error!("NTP: Start fehlgeschlagen, Code 0x{r:x}");
                }
            } else if !an && ntp_laeuft {
                // SAFETY: einfacher Aufruf.
                unsafe { esp32os_ntp_stopp() };
                ntp_laeuft = false;
                log::info!("NTP: aus (Einstellungen)");
            }
            // SAFETY: einfacher Aufruf.
            if unsafe { esp32os_ntp_gestellt() } != 0 {
                kern::zeit::ntp_gemeldet();
                let l = kern::zeit::lokal(kern::zeit::unix());
                let (y, m, d) = kern::zeit::datum_aus_tagen(l.div_euclid(86_400));
                let sek = l.rem_euclid(86_400);
                log::info!(
                    "NTP: Uhr gestellt – {d:02}.{m:02}.{y} {:02}:{:02}:{:02} Ortszeit",
                    sek / 3600,
                    sek / 60 % 60,
                    sek % 60
                );
            }
            if let (Some(t), Some(s), Some(p)) = (testnetz_nochmal_ms, option_env!("ESP32OS_WLAN_SSID"), option_env!("ESP32OS_WLAN_PASSWORT")) {
                let z = kern::wlan::zustand();
                if jetzt_ms >= t && z.bereit && !z.verbunden && !z.verbindet {
                    testnetz_nochmal_ms = Some(jetzt_ms + 15_000);
                    log::info!("WLAN: Testnetz noch nicht verbunden (Grund {}) – neuer Versuch", z.grund);
                    t_verbinden = Some(crate::hw::now_us());
                    if let Err(e) = kern::wlan::verbinden(s, p, false) {
                        log::error!("WLAN: Verbinden abgelehnt, Code 0x{e:x}");
                    }
                }
            }
            // während des Verbindens öfter: Das Ergebnis zeigt sich gleich
            std::thread::sleep(std::time::Duration::from_millis(if kern::wlan::zustand().verbindet { 100 } else { 500 }));
        }
    });
}
