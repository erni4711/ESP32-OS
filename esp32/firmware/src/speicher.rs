//! ESP32-OS: Speicher für das Dateisystem des Kerns (K6) einhängen:
//! interne FAT-Partition `daten` (/daten) als `/sys` und `/rd/1`,
//! microSD-Karte (/sdcard) als `/sd0/1`.

use kern::ordnen::Ordnen;
use core::ffi::c_char;
use core::sync::atomic::{AtomicI32, Ordering};

unsafe extern "C" {
    fn esp32os_sd_einbinden(ort: *const c_char, mit_ldo: i32) -> i32;
    fn esp32os_sd_ldo_fehlte() -> i32;
    fn esp32os_sd_mb() -> u32;
    fn esp32os_sd_versorgung_aus(ms: i32);
}

/// Grösse der eingehängten SD-Karte in MB (0 = keine).
pub fn sd_mb() -> u32 {
    // SAFETY: reine Abfrage.
    unsafe { esp32os_sd_mb() }
}

/// Speicherplatz (Gesamt, frei) eines Host-Pfads („/sdcard“, „/daten“).
fn speicherplatz(host: &std::path::Path) -> Option<(u64, u64)> {
    unsafe extern "C" {
        fn esp32os_fat_info(ort: *const core::ffi::c_char, gesamt: *mut u64, frei: *mut u64) -> i32;
    }
    let ort = std::ffi::CString::new(host.to_str()?).ok()?;
    let (mut g, mut f) = (0u64, 0u64);
    // SAFETY: gültige C-Zeichenkette, Ausgaben auf lokale Variablen.
    (unsafe { esp32os_fat_info(ort.as_ptr(), &mut g, &mut f) } == 0).then_some((g, f))
}

/// Freier Platz eines Host-Pfads in KB (`None`: nicht eingebunden).
pub fn frei_kb(host: &str) -> Option<u64> {
    speicherplatz(std::path::Path::new(host)).map(|(_, f)| f / 1024)
}

static ERGEBNIS: AtomicI32 = AtomicI32::new(-1);
static NACHEINANDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Nur die SD-Karte unter `/sdcard` einbinden (auch für Doom/Quake ohne
/// Kern). 0 = ok, sonst ESP-Fehlercode. Mehrfacher Aufruf schadet nicht.
pub fn sd_einbinden() -> i32 {
    let _s = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
    let alt = ERGEBNIS.load(Ordering::Relaxed);
    if alt != -1 {
        return alt;
    }
    // Erst mit LDO-Versorgung (P4-Referenzschaltung), sonst ohne.
    // SAFETY: einmal beim Start, Pfad lebt statisch.
    let mut r = unsafe { esp32os_sd_einbinden(c"/sdcard".as_ptr(), 1) };
    // Z21: zweiter Versuch nur, wenn der LDO-Kanal selbst fehlte – sonst
    // war es derselbe Versuch, und ohne Karte wartete jeder Start doppelt
    // SAFETY: reine Abfrage.
    if r != 0 && unsafe { esp32os_sd_ldo_fehlte() } != 0 {
        log::warn!("SD-Karte: LDO 4 nicht verfügbar (0x{r:x}) – Versuch ohne LDO");
        // SAFETY: wie oben.
        r = unsafe { esp32os_sd_einbinden(c"/sdcard".as_ptr(), 0) };
    }
    // Merker „beim letzten Start war eine Karte da“: nur dann retten (ohne
    // Karte kein Zusatz-Neustart und keine Wartezeit bei jedem Start)
    {
        use konsole::start::Speicher;
        let nvs = crate::store::Nvs::open().ok();
        let da = nvs.as_ref().is_some_and(|n| n.lesen(SD_DA).is_some());
        if r != 0 && da {
            r = sd_wiederherstellen(r);
        }
        if let Some(n) = &nvs {
            if r == 0 && n.lesen(SD_SYSTEM_RESET).is_some() {
                n.loeschen(SD_SYSTEM_RESET);
                log::warn!("SD-Karte nach dem System-Reset wieder eingehängt");
            }
            if r == 0 && !da {
                n.schreiben(SD_DA, &[1]);
            } else if r != 0 && da {
                n.loeschen(SD_DA);
            }
        }
    }
    ERGEBNIS.store(r, Ordering::Relaxed);
    r
}

/// Eine Karte, die erst nach dem Start eingelegt wurde, einhängen (Seite
/// „Speicher“). Der C6 hängt am zweiten Anschluss desselben SD-Hosts; der
/// Treiber führt beide getrennt, ein Fehlversuch lässt das WLAN stehen.
fn karte_nochmal() {
    use konsole::start::Speicher;
    karte_abwarten();
    let _s = NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: wie in `sd_einbinden`; keine Karte eingehängt.
    let r = if ERGEBNIS.load(Ordering::Relaxed) == 0 { 0 } else { unsafe { esp32os_sd_einbinden(c"/sdcard".as_ptr(), 1) } };
    log::info!("SD-Karte nochmals gesucht: 0x{r:x}");
    if r == 0 {
        ERGEBNIS.store(0, Ordering::Relaxed);
        kern::datei::einhaengen("/sd0/1", "/sdcard");
        if let Ok(n) = crate::store::Nvs::open() {
            n.schreiben(SD_DA, &[1]);
        }
    }
    kern::datei::KARTE_SUCHT.store(false, Ordering::Release);
}

/// NVS-Merker: beim letzten Start war eine SD-Karte eingehängt.
const SD_DA: &str = "sd_da";
/// NVS-Merker: einmal per System-Reset versucht, die SD-Karte zu retten.
const SD_SYSTEM_RESET: &str = "sd_sysreset";

/// Guition (Extremtest 6.12.): Nach einem Software-Neustart
/// (`esp_restart`, Wechsel in/aus Doom und Quake) antwortete die Karte
/// gelegentlich nicht mehr (sdmmc 0x106/0x107), bei jedem weiteren
/// Software-Neustart wieder nicht – erst ein Chip-Reset half. `esp_restart`
/// setzt auf dem P4 nur die CPUs und einzelne Module zurück, nicht den
/// SD-Host. Wiederherstellung: Versorgung (LDO 4) kurz aus, neu einhängen;
/// sonst einmal ein System-Reset (merkt sich das im NVS, keine Schleife).
fn sd_wiederherstellen(fehler: i32) -> i32 {
    use konsole::start::Speicher;
    // SAFETY: Versorgung aus/ein, danach wie oben.
    let r = unsafe {
        esp32os_sd_versorgung_aus(300);
        esp32os_sd_einbinden(c"/sdcard".as_ptr(), 1)
    };
    log::warn!("SD-Karte: Versorgung 300 ms aus, neu eingehängt: 0x{r:x}");
    let nvs = crate::store::Nvs::open().ok();
    if r == 0 {
        if let Some(n) = &nvs {
            n.loeschen(SD_SYSTEM_RESET);
        }
        return 0;
    }
    // SAFETY: reine Abfrage.
    let grund = unsafe { esp_idf_svc::sys::esp_reset_reason() };
    let schon = nvs.as_ref().is_some_and(|n| n.lesen(SD_SYSTEM_RESET).is_some());
    if grund == esp_idf_svc::sys::esp_reset_reason_t_ESP_RST_SW && !schon {
        // nur mit bestätigtem Merker: liesse er sich nicht schreiben (NVS
        // voll), folgte sonst ein System-Reset auf den anderen
        let gemerkt = nvs.as_ref().is_some_and(|n| {
            n.schreiben(SD_SYSTEM_RESET, &[1]);
            n.lesen(SD_SYSTEM_RESET).is_some()
        });
        if gemerkt {
            log::warn!("SD-Karte nach Software-Neustart weg (0x{fehler:x}) – System-Reset");
            // SAFETY: Neustart des ganzen Systems (setzt auch den SD-Host zurück).
            unsafe { esp_idf_svc::sys::esp_rom_software_reset_system() };
        }
        log::error!("SD-Karte weg (0x{fehler:x}), Merker für den System-Reset nicht speicherbar – kein Reset");
    }
    if let Some(n) = &nvs {
        n.loeschen(SD_SYSTEM_RESET);
    }
    r
}

/// Dateien, die übernommene KolibriOS-Programme in /sys erwarten (einmal
/// anlegen bzw. erneuern, wenn der Inhalt nicht stimmt): „Bild-Demo“
/// (libimg_demo) liest logo.png – ohne sie endete das Programm sofort
/// (Stabilitätsrunde 24.11.). Verglichen wird der ganze Inhalt, nicht nur
/// die Grösse: am Board (27.11.) hatte die Datei die richtige Grösse, liess
/// sich aber nur bis 4096 Byte lesen (ein Cluster) – die Bild-Demo stürzte
/// bei jedem Start ab.
fn sys_dateien_ablegen() {
    const DATEIEN: &[(&str, &[u8])] = &[("logo.png", include_bytes!("../../kolibri/daten/logo.png"))];
    for (n, d) in DATEIEN {
        let p = format!("/daten/{n}");
        let ist = std::fs::read(&p);
        if ist.as_deref().is_ok_and(|i| i == *d) {
            continue;
        }
        match &ist {
            Ok(i) => log::warn!("/sys/{n}: Inhalt weicht ab ({} von {} Byte lesbar) – neu geschrieben", i.len(), d.len()),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => log::warn!("/sys/{n} nicht lesbar ({e}) – neu geschrieben"),
            Err(_) => {}
        }
        // erst löschen: eine beschädigte Clusterkette wird so freigegeben
        let _ = std::fs::remove_file(&p);
        match std::fs::write(&p, d) {
            Ok(()) if std::fs::read(&p).is_ok_and(|i| i == *d) => log::info!("/sys/{n} angelegt ({} Byte)", d.len()),
            // Extremtest 6.12.: ein halb geschriebenes Logo (Partition voll)
            // liess die Bild-Demo abstürzen – lieber gar keine Datei
            Ok(()) => {
                let _ = std::fs::remove_file(&p);
                log::warn!("/sys/{n} geschrieben, aber beim Nachlesen falsch – entfernt");
            }
            Err(e) => {
                let _ = std::fs::remove_file(&p);
                log::warn!("/sys/{n} nicht angelegt: {e} – Rest entfernt");
            }
        }
    }
}

pub fn einhaengen() {
    kern::datei::speicher_info_setzen(speicherplatz);
    kern::datei::karte_suchen_setzen(|| {
        let _ = crate::hw::spawn_pinned(c"sd", 0, 3, 6 * 1024, karte_nochmal);
    });
    if crate::daten::einbinden() {
        kern::datei::einhaengen("/sys", "/daten");
        kern::datei::einhaengen("/rd/1", "/daten");
        sys_dateien_ablegen();
    }
    // War beim letzten Start keine Karte da, wartet niemand auf sie (ohne
    // Karte dauert es am Waveshare 3 s); steckt doch eine, erscheint sie kurz
    // nach dem Desktop.
    use konsole::start::Speicher;
    if option_env!("ESP32OS_KARTE_TEST").is_some() || crate::store::Nvs::open().is_ok_and(|n| n.lesen(SD_DA).is_some()) {
        karte_einhaengen();
    } else {
        // Erst das WLAN: Ohne Karte antwortet am Waveshare 2,5 s lang niemand,
        // und so lange müsste es warten
        KARTE_NACH_WLAN.store(true, core::sync::atomic::Ordering::Release);
        let _ = crate::hw::spawn_pinned(c"sd", 0, 3, 6 * 1024, || {
            crate::wlan::abwarten();
            karte_einhaengen();
        });
    }
}

/// Die Karte wird erst gesucht, wenn das WLAN steht.
static KARTE_NACH_WLAN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn karte_nach_wlan() -> bool {
    KARTE_NACH_WLAN.load(core::sync::atomic::Ordering::Acquire)
}

/// Der Versuch, die Karte einzuhängen, ist vorbei.
static KARTE_FERTIG: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Wartet, bis der Versuch vorbei ist: Der C6 hängt am selben SD-Host, beide
/// dürfen ihn nicht gleichzeitig einrichten.
pub fn karte_abwarten() {
    for _ in 0..800 {
        if KARTE_FERTIG.load(core::sync::atomic::Ordering::Acquire) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn karte_einhaengen() {
    let r = sd_einbinden();
    KARTE_FERTIG.store(true, core::sync::atomic::Ordering::Release);
    if r == 0 {
        kern::datei::einhaengen("/sd0/1", "/sdcard");
        log::info!("SD-Karte eingehängt: {} MB als /sd0/1", sd_mb());
    } else {
        log::warn!("Keine SD-Karte (Fehler 0x{r:x}) – /sd0/1 fehlt");
        // Entwicklung (Z78/Z79): `ESP32OS_KARTE_TEST=1` – ein Ordner im
        // internen Speicher als Karte, mit zwei Bildern und zwei PDFs
        if option_env!("ESP32OS_KARTE_TEST").is_some() {
            for o in ["/daten/karte", "/daten/karte/ESP32-OS", "/daten/karte/ESP32-OS/Fotos"] {
                let _ = std::fs::create_dir(o);
            }
            let ok = [
                ("ESP32-OS/Fotos/a.jpg", &include_bytes!("../../desktop/tests/bilder/foto.jpg")[..]),
                ("ESP32-OS/Fotos/b.jpg", include_bytes!("../../desktop/tests/bilder/progressiv.jpg")),
                ("bericht.pdf", include_bytes!("../../desktop/tests/pdf/bericht.pdf")),
                ("quickstart.pdf", include_bytes!("../../desktop/tests/pdf/quickstart.pdf")),
            ]
            .iter()
            .all(|(n, d)| std::fs::write(format!("/daten/karte/{n}"), d).is_ok());
            kern::datei::einhaengen("/sd0/1", "/daten/karte");
            log::warn!("Testbuild: /daten/karte als SD-Karte (Dateien {ok})");
        }
    }
}

/// V3 (Auftrag 13.6, Test-Build `ESP32OS_SD_AUFRAEUMEN=1`): die SD-Testreste
/// löschen – genau der leere Ordner `z`, `autoboot (Kopie).txt` und die
/// Bildschirmfotos (PNG) in `/Screenshots`. Verzeichnisse vorher und nachher
/// ins Log. Sonst wird nichts angefasst.
pub fn netsurf_testreste_loeschen() {
    // Entwicklungs-Build `ESP32OS_NETSURF_RESTE` (B1, 22.11.): Der Browser
    // schrieb beim ersten Board-Versuch seine Ressourcen nach /daten/netsurf
    // (Kern /sys/netsurf); heute liest er sie aus dem Abbild (/nsres).
    // Gelöscht werden nur Dateien mit genau diesen Namen, dann leere Ordner;
    // alles andere bleibt und steht im Log.
    const OBEN: &[&str] = &[
        "adblock.css", "credits.html", "default.css", "favicon.png", "internal.css", "licence.html", "netsurf.png", "quirks.css",
        "welcome.html", "stand",
    ];
    fn erwartet(rel: &str) -> bool {
        match rel.split_once('/') {
            None => OBEN.contains(&rel),
            Some(("de" | "en", n)) => n == "welcome.html" || n == "Messages",
            Some(("icons", n)) => !n.contains('/') && n.ends_with(".png"),
            _ => false,
        }
    }
    fn dateien(pfad: &str, rel: &str, v: &mut Vec<(String, u64)>) {
        let Ok(d) = std::fs::read_dir(pfad) else { return };
        for e in d.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            match e.metadata() {
                Ok(m) if m.is_dir() => dateien(&format!("{pfad}/{n}"), &r, v),
                Ok(m) => v.push((r, m.len())),
                Err(_) => {}
            }
        }
    }
    let wurzel = "/daten/netsurf";
    let mut v = Vec::new();
    dateien(wurzel, "", &mut v);
    v.ordnen();
    let summe: u64 = v.iter().map(|e| e.1).sum();
    log::warn!("NetSurf-Testreste – vorher {} Dateien, {summe} Byte: {:?}", v.len(), v.iter().map(|e| e.0.as_str()).collect::<Vec<_>>());
    for (rel, _) in &v {
        if erwartet(rel) {
            if let Err(e) = std::fs::remove_file(format!("{wurzel}/{rel}")) {
                log::warn!("  {rel}: {e}");
            }
        } else {
            log::warn!("  {rel}: unerwartet – bleibt");
        }
    }
    for d in ["icons", "de", "en", ""] {
        let p = if d.is_empty() { wurzel.to_string() } else { format!("{wurzel}/{d}") };
        if std::fs::read_dir(&p).is_ok_and(|mut x| x.next().is_none()) {
            log::warn!("  Ordner {p}: {:?}", std::fs::remove_dir(&p).map_err(|e| e.to_string()));
        }
    }
    let mut nachher = Vec::new();
    dateien(wurzel, "", &mut nachher);
    log::warn!("NetSurf-Testreste – nachher {} Dateien, Ordner vorhanden: {}", nachher.len(), std::fs::metadata(wurzel).is_ok());
}

/// Entwicklungs-Build `ESP32OS_TESTNOTIZEN_LOESCHEN` (Q1 Fund 5, OK des
/// Nutzers 25.11.): die Test-Notizen früherer Board-Läufe in
/// `ESP32-OS/Notizen` löschen. Gelöscht wird nur eine Datei, deren Name mit
/// „qasdfghjkl1234567890qwer“ beginnt (vom Autopiloten getippter Titel, auch
/// „… (Kopie).txt“) und deren Inhalt diese Folge enthält und sonst nur aus
/// Kleinbuchstaben, Ziffern und Leerraum besteht. Alle anderen Notizen
/// bleiben; von ihnen steht nur Name und Grösse im Log.
pub fn testnotizen_loeschen() {
    const ORDNER: &str = "/sdcard/ESP32-OS/Notizen";
    const FOLGE: &str = "qasdfghjkl1234567890qwer";
    fn testnotiz(name: &str, t: &str) -> bool {
        name.starts_with(FOLGE) && t.contains(FOLGE) && t.chars().all(|c| c.is_whitespace() || c.is_ascii_lowercase() || c.is_ascii_digit())
    }
    let Ok(d) = std::fs::read_dir(ORDNER) else {
        log::warn!("Test-Notizen: Ordner {ORDNER} fehlt");
        return;
    };
    let mut namen: Vec<(String, u64)> = d.flatten().filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), e.metadata().ok().filter(|m| m.is_file())?.len()))).collect();
    namen.ordnen();
    log::warn!("Test-Notizen – vorher {} Dateien in {ORDNER}", namen.len());
    for (n, laenge) in &namen {
        let p = format!("{ORDNER}/{n}");
        let inhalt = if *laenge <= 4096 { std::fs::read_to_string(&p).unwrap_or_default() } else { String::new() };
        if testnotiz(n, &inhalt) {
            log::warn!("  {n} ({laenge} Byte, Inhalt {:?}): gelöscht {:?}", inhalt.trim(), std::fs::remove_file(&p).map_err(|e| e.to_string()));
        } else {
            log::warn!("  {n} ({laenge} Byte): bleibt");
        }
    }
    let nachher = std::fs::read_dir(ORDNER).map(|d| d.count()).unwrap_or(0);
    log::warn!("Test-Notizen – nachher {nachher} Dateien");
}

/// Entwicklungs-Builds: eigene Testdateien in einen Testordner
/// `ESP32-OS/<ordner>` der SD-Karte legen – nur in den eigenen Ordner von
/// ESP32-OS, vorhandene gleich grosse Dateien bleiben.
#[cfg(any(esp32os_musik_test, esp32os_pdf_test))]
fn testdaten_ablegen(was: &str, ordner: &str, dateien: &[(&str, &[u8])]) {
    if std::fs::metadata("/sdcard/ESP32-OS").is_err() {
        log::warn!("{was}: kein Ordner ESP32-OS auf der SD-Karte");
        return;
    }
    let ordner = format!("/sdcard/ESP32-OS/{ordner}");
    let _ = std::fs::create_dir_all(&ordner);
    for (n, d) in dateien {
        let p = format!("{ordner}/{n}");
        if std::fs::metadata(&p).is_ok_and(|m| m.len() == d.len() as u64) {
            log::warn!("{was}: {n} schon da");
            continue;
        }
        log::warn!("{was}: {n} ({} Byte): {:?}", d.len(), std::fs::write(&p, d).map_err(|e| e.to_string()));
    }
}

/// Entwicklungs-Build (A5, D2): die eigenen Testtöne
/// (`werkzeuge/test_mp3.py`) und die Test-Melodie (`werkzeuge/test_midi.py`)
/// nach `ESP32-OS/Musik_Test`.
#[cfg(esp32os_musik_test)]
pub fn musik_testdaten() {
    testdaten_ablegen("Musik-Test", "Musik_Test", &[
        ("Testton 1.mp3", include_bytes!("../../desktop/tests/daten/Testton 1.mp3")),
        ("Testton 2.mp3", include_bytes!("../../desktop/tests/daten/Testton 2.mp3")),
        // D2: eigene Test-Melodie (`werkzeuge/test_midi.py`)
        ("Testmelodie.mid", include_bytes!("../../desktop/tests/daten/Testmelodie.mid")),
        // englischer Name für die Pressefotos
        ("Test tone.mp3", include_bytes!("../../desktop/tests/daten/Testton 1.mp3")),
        // D2: freie Ogg-Vorbis-Datei (CC0, tests/daten/LIESMICH_OGG.txt)
        ("Ogg sample.ogg", include_bytes!("../../desktop/tests/daten/cc0_daring_heart.ogg")),
    ]);
    // D2: Ogg-Datei aus `ESP32OS_OGG_TEST` (bleibt lokal)
    #[cfg(esp32os_ogg_test)]
    testdaten_ablegen("Musik-Test", "Musik_Test", &[("Test.ogg", include_bytes!(env!("ESP32OS_OGG_PFAD")))]);
}

/// Entwicklungs-Build (Z137): MP3 mit Cover nach `/sys/Musik_Test`, dazu
/// dieselbe ohne Angaben, der Ton je dreimal hintereinander.
#[cfg(esp32os_cover_test)]
pub fn cover_testdaten() {
    const DATEI: &[u8] = include_bytes!(env!("ESP32OS_COVER_PFAD"));
    const ORDNER: &str = "/daten/Musik_Test";
    let ton = desktop::musikinfo::id3_laenge(DATEI) as usize;
    let _ = std::fs::create_dir_all(ORDNER);
    for (n, kopf) in [("01.mp3", &DATEI[..ton]), ("02 - Night Trio - Headlights.mp3", &[])] {
        let d = [kopf, &DATEI[ton..], &DATEI[ton..], &DATEI[ton..]].concat();
        log::warn!("Cover-Test: {n} ({} Byte): {:?}", d.len(), std::fs::write(format!("{ORDNER}/{n}"), d).map_err(|e| e.to_string()));
    }
}

/// Entwicklungs-Build (Z1): die Test-PDFs des PDF-Betrachters
/// (`desktop/tests/pdf`) nach `ESP32-OS/PDF_Test`.
#[cfg(esp32os_pdf_test)]
pub fn pdf_testdaten() {
    testdaten_ablegen("PDF-Test", "PDF_Test", &[
        ("bericht.pdf", include_bytes!("../../desktop/tests/pdf/bericht.pdf")),
        ("diagramm.pdf", include_bytes!("../../desktop/tests/pdf/diagramm.pdf")),
        // englisches Dokument für die Pressefotos (`werkzeuge/test_pdf_en.py`)
        ("quickstart.pdf", include_bytes!("../../desktop/tests/pdf/quickstart.pdf")),
        // Y4: eingebettete TrueType-Schrift und CCITT-Faxbild (`werkzeuge/test_pdf_y4.py`)
        ("schrift.pdf", include_bytes!("../../desktop/tests/pdf/schrift.pdf")),
    ]);
    // Y4: Datei über 4 MB (blockweise gelesen): bericht.pdf mit einem
    // inkrementellen Update aus 4 MB Kommentarzeilen und einem Querverweis,
    // der auf den alten zeigt – hier erzeugt statt im Abbild
    let bericht: &[u8] = include_bytes!("../../desktop/tests/pdf/bericht.pdf");
    let zeile: &[u8] = b"%...............................................................
";
    let zeilen = (4 << 20) / zeile.len();
    let Some(s) = bericht.windows(9).rposition(|w| w == b"startxref") else { return };
    let alt = String::from_utf8_lossy(&bericht[s + 9..]).split_whitespace().next().unwrap_or("0").to_string();
    let x = bericht.len() + zeilen * zeile.len();
    let schwanz = format!("xref
0 1
0000000000 65535 f 
trailer
<< /Size 63 /Root 1 0 R /Prev {alt} >>
startxref
{x}
%%EOF
");
    let p = "/sdcard/ESP32-OS/PDF_Test/gross.pdf";
    let laenge = (x + schwanz.len()) as u64;
    if std::fs::metadata(p).is_ok_and(|m| m.len() == laenge) {
        log::warn!("PDF-Test: gross.pdf schon da");
        return;
    }
    let schreiben = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::with_capacity(16 * 1024, std::fs::File::create(p)?);
        f.write_all(bericht)?;
        for _ in 0..zeilen {
            f.write_all(zeile)?;
        }
        f.write_all(schwanz.as_bytes())?;
        f.flush()
    };
    log::warn!("PDF-Test: gross.pdf ({laenge} Byte): {:?}", schreiben().map_err(|e| e.to_string()));
}

/// Extremtest-Build (`ESP32OS_EXTREM`): Testdateien nach
/// `ESP32-OS/Extremtest` legen und die Reste früherer Läufe entfernen – nur
/// Ordner `extrem<Zahl>` im Testordner selbst und Papierkorb-Einträge, deren
/// Herkunft im Testordner liegt (samt ihrer Zeile in `.herkunft`). Alles
/// andere auf der Karte bleibt unberührt.
#[cfg(esp32os_extrem)]
pub fn extrem_testdaten() {
    const TEST: &str = "/sdcard/ESP32-OS/Extremtest";
    const KORB: &str = "/sdcard/ESP32-OS/Papierkorb";
    const HERKUNFT_TEST: &str = "/sd0/1/ESP32-OS/Extremtest/";
    fn testname(n: &str) -> bool {
        n.strip_prefix("extrem").is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
    }
    fn baum_loeschen(p: &str) -> std::io::Result<()> {
        if std::fs::metadata(p)?.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
    }
    // Testdateien schickt extrem_lauf.ps1 per WLAN in den Testordner
    // Bild_Test (im Abbild war auf dem Guition kein Platz mehr); hier in den
    // Ordner des Extremtests verschieben
    const GESENDET: &str = "/sdcard/ESP32-OS/Bild_Test";
    let _ = std::fs::create_dir_all(TEST);
    for n in ["quickstart.pdf", "foto.jpg", "Testmelodie.mid", "daring_heart.ogg"] {
        let (von, nach) = (format!("{GESENDET}/{n}"), format!("{TEST}/{n}"));
        if std::fs::metadata(&von).is_ok() {
            let _ = std::fs::remove_file(&nach);
            log::warn!("Extremtest: {n} aus Bild_Test: {:?}", std::fs::rename(&von, &nach).map_err(|e| e.to_string()));
        } else if std::fs::metadata(&nach).is_err() {
            log::error!("Extremtest: {n} fehlt (extrem_lauf.ps1 schickt die Testdateien)");
        }
    }
    // Doom-WAD für das Guition (dort nur auf der SD-Karte): einmal per
    // werkzeuge/datei_senden.py in den Testordner Bild_Test geschickt, hier an
    // ihren Platz ESP32-OS/doom/ verschoben – nur wenn dort noch keine liegt
    // und die Datei eine WAD ist
    const WAD_GESENDET: &str = "/sdcard/ESP32-OS/Bild_Test/DOOM1.WAD";
    const WAD_ZIEL: &str = "/sdcard/ESP32-OS/doom/DOOM1.WAD";
    if std::fs::metadata(WAD_ZIEL).is_err() {
        let kopf = std::fs::File::open(WAD_GESENDET).and_then(|mut f| {
            let mut k = [0u8; 4];
            std::io::Read::read_exact(&mut f, &mut k).map(|()| k)
        });
        if kopf.is_ok_and(|k| &k == b"IWAD") {
            let _ = std::fs::create_dir_all("/sdcard/ESP32-OS/doom");
            log::warn!("Extremtest: DOOM1.WAD nach ESP32-OS/doom: {:?}", std::fs::rename(WAD_GESENDET, WAD_ZIEL).map_err(|e| e.to_string()));
        }
    }
    if let Ok(d) = std::fs::read_dir(TEST) {
        for e in d.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if testname(&n) {
                log::warn!("Extremtest: Rest {n}: {:?}", baum_loeschen(&format!("{TEST}/{n}")).map_err(|e| e.to_string()));
            }
        }
    }
    let hp = format!("{KORB}/.herkunft");
    let Ok(text) = std::fs::read_to_string(&hp) else { return };
    let (weg, bleibt): (Vec<&str>, Vec<&str>) = text.lines().partition(|z| {
        z.split_once('\t').is_some_and(|(n, p)| p.starts_with(HERKUNFT_TEST) && !n.contains('/') && !n.starts_with('.'))
    });
    if weg.is_empty() {
        return;
    }
    for z in &weg {
        let n = z.split_once('\t').map_or("", |(n, _)| n);
        log::warn!("Extremtest: Papierkorb {n}: {:?}", baum_loeschen(&format!("{KORB}/{n}")).map_err(|e| e.to_string()));
    }
    let neu: String = bleibt.iter().map(|z| format!("{z}\n")).collect();
    log::warn!("Extremtest: .herkunft {} -> {} Zeilen: {:?}", weg.len() + bleibt.len(), bleibt.len(), std::fs::write(&hp, neu).map_err(|e| e.to_string()));
}

pub fn sd_testreste_loeschen() {
    fn liste(pfad: &str) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(pfad)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        v.ordnen();
        v
    }
    let wurzel = "/sdcard";
    let fotos = "/sdcard/Screenshots";
    log::warn!("SD aufräumen – vorher: {:?}", liste(wurzel));
    log::warn!("SD aufräumen – vorher Screenshots: {:?}", liste(fotos));
    let z = format!("{wurzel}/z");
    match std::fs::read_dir(&z).map(|d| d.count()) {
        Ok(0) => log::warn!("  z (leerer Ordner): {:?}", std::fs::remove_dir(&z).map_err(|e| e.to_string())),
        Ok(n) => log::warn!("  z enthält {n} Einträge – nicht gelöscht"),
        Err(_) => log::warn!("  z nicht vorhanden"),
    }
    let kopie = format!("{wurzel}/autoboot (Kopie).txt");
    log::warn!("  autoboot (Kopie).txt: {:?}", std::fs::remove_file(&kopie).map_err(|e| e.to_string()));
    for n in liste(fotos) {
        if n.to_ascii_lowercase().ends_with(".png") {
            log::warn!("  Screenshots/{n}: {:?}", std::fs::remove_file(format!("{fotos}/{n}")).map_err(|e| e.to_string()));
        }
    }
    log::warn!("SD aufräumen – nachher: {:?}", liste(wurzel));
    log::warn!("SD aufräumen – nachher Screenshots: {:?}", liste(fotos));
}

/// Entwicklungs-Build (`ESP32OS_DATEN_LISTE`): Inhalt von `/daten` und der
/// Papierkörbe ins Log – nur lesen (Suche nach verschwundenen Spieldaten).
pub fn daten_liste() {
    fn liste(pfad: &str, tiefe: usize) {
        let Ok(d) = std::fs::read_dir(pfad) else {
            log::warn!("DATEN-LISTE: {pfad}: nicht lesbar");
            return;
        };
        let mut v: Vec<_> = d.flatten().collect();
        v.ordnen_je(|e| e.file_name());
        for e in v {
            let p = format!("{pfad}/{}", e.file_name().to_string_lossy());
            match e.metadata() {
                Ok(m) if m.is_dir() => {
                    log::warn!("DATEN-LISTE: {p}/");
                    if tiefe > 0 {
                        liste(&p, tiefe - 1);
                    }
                }
                Ok(m) => log::warn!("DATEN-LISTE: {p} ({} Byte)", m.len()),
                Err(e) => log::warn!("DATEN-LISTE: {p}: {e}"),
            }
        }
    }
    liste("/daten", 3);
    liste("/sdcard/ESP32-OS/Papierkorb", 2);
    for p in ["/daten/Papierkorb/.herkunft", "/sdcard/ESP32-OS/Papierkorb/.herkunft"] {
        if let Ok(t) = std::fs::read_to_string(p) {
            log::warn!("DATEN-LISTE: {p}: {}", t.replace('\n', " | "));
        }
    }
}
