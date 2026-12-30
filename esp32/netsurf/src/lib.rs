//! NetSurf-Browser (Auftrag 13.9): Upstream NetSurf 3.11 mit
//! Framebuffer-Frontend, JavaScript über QuickJS-ng (c/js_quickjs.c,
//! js/vorspann.js) und Neu-Layout nach DOM-Änderungen (c/neu_layout.c).
//! Auf 32 Bit (i686-Tests, Board) ein ESP32-OS-Programm „browser“ im
//! Kern-Fenster (c/flaeche_esp32os.c, Neustart c/programm_daten.c).
//! Quellen: `werkzeuge/quellen_holen.py` (festgelegte Archive, SHA-256).

pub mod aussehen;
pub mod rolle;

#[cfg(target_os = "espidf")]
mod ressourcen {
    include!(concat!(env!("OUT_DIR"), "/ressourcen.rs"));
}

/// Board: Ressourcen (CSS, Messages, Willkommensseiten, Symbole) als
/// schreibgeschütztes Dateisystem /nsres aus dem Firmware-Abbild anmelden
/// (firmware/komponenten/esp32os/eingebettet.c). Kein Schreiben in den
/// Flash: beim ersten Start ≈200 KB zu schreiben brachte das Board zum
/// Absturz (STATUS B1). Einmal je Systemlauf – die Marke liegt in Rust,
/// ausserhalb der statischen Daten von NetSurf, die jeder Start
/// zurückspielt.
#[cfg(target_os = "espidf")]
fn ressourcen_anmelden() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    unsafe extern "C" {
        fn esp32os_eingebettet_leeren();
        fn esp32os_eingebettet_anmelden(basis: *const core::ffi::c_char, dateien: *const ressourcen::Datei, n: usize) -> i32;
    }
    static ANGEMELDET: AtomicBool = AtomicBool::new(false);
    if ANGEMELDET.load(Ordering::Acquire) {
        // SAFETY: Nur der Browser öffnet hier Dateien, und es läuft kein
        // zweiter (prüft der Aufrufer).
        unsafe { esp32os_eingebettet_leeren() };
        return true;
    }
    // SAFETY: Tabelle und Namen sind statisch im Abbild.
    let r = unsafe { esp32os_eingebettet_anmelden(c"/nsres".as_ptr(), ressourcen::DATEIEN.as_ptr(), ressourcen::DATEIEN.len()) };
    if r != 0 {
        kern::sys::debug_text(&format!("browser: /nsres nicht angemeldet (Fehler {r})\n"));
        return false;
    }
    ANGEMELDET.store(true, Ordering::Release);
    true
}

/// Programm „browser“ (B1): NetSurf im Kern-Fenster (Fläche „esp32os“).
/// Startparameter: Adresse der Seite (leer: Startseite). Vor dem Start
/// werden die statischen Daten von NetSurf zurückgespielt – Programme
/// teilen den Adressraum, ein zweiter Start fände sonst den Zustand des
/// ersten vor (c/programm_daten.c).
#[cfg(target_pointer_width = "32")]
pub fn programm() {
    unsafe extern "C" {
        fn ns_programm_daten_start() -> usize;
        fn ns_esp32os_main(url: *const core::ffi::c_char) -> i32;
        fn ns_transport_neue_sitzung();
    }
    // NetSurf hat einen Satz statischer Daten: nur eine Instanz (auch
    // nicht, solange ein beendeter Browser noch aufgeräumt wird)
    let ich = kern::eigene_pid();
    if kern::liste().iter().any(|p| p.name == "browser" && Some(p.pid) != ich) {
        kern::sys::debug_text("browser: läuft schon\n");
        return;
    }
    #[cfg(target_os = "espidf")]
    if !ressourcen_anmelden() {
        return;
    }
    // Sprache der Meldungen (Messages unter de/ bzw. en/)
    // SAFETY: NetSurf läuft noch nicht; andere Programme lesen die
    // Umgebung nicht.
    unsafe { std::env::set_var("LANGUAGE", kern::sprache::kuerzel(kern::sprache::aktuell())) };
    // Entwicklung (BR1-Lecksuche): Build mit ESP32OS_JS_AUS – Browser ohne
    // JavaScript (c/flaeche_esp32os.c liest NS_JS_AUS)
    if option_env!("ESP32OS_JS_AUS").is_some() {
        // SAFETY: wie oben, NetSurf läuft noch nicht.
        unsafe { std::env::set_var("NS_JS_AUS", "1") };
    }
    // SAFETY: Aufruf im Programmfaden, einzige Instanz (oben geprüft).
    if unsafe { ns_programm_daten_start() } == 0 {
        kern::sys::debug_text("browser: statische Daten nicht gesichert (Rahmen leer oder kein Speicher)\n");
        return;
    }
    im_system(|| *WUNSCH.lock().unwrap_or_else(|e| e.into_inner()) = None);
    // Seiten rollen nach einem Wisch aus (eigene Bildlaufleisten)
    kern::sys::schwung(true);
    // „--daten=<ordner> [adresse]“: eigener Datenordner für Lesezeichen,
    // Verlauf und Cookies (Board-Tests schreiben so nie in die echten
    // Daten des Nutzers; c/lesezeichen.c liest NS_DATEN_ORDNER)
    let mut argumente = kern::argumente();
    // Z24: ohne „--daten=“ die echten Daten – ein Ordner aus einem
    // früheren Lauf (Umgebung des Systems) gilt nicht weiter
    // SAFETY: wie oben, NetSurf läuft noch nicht.
    unsafe { std::env::remove_var("NS_DATEN_ORDNER") };
    if let Some(rest) = argumente.strip_prefix("--daten=") {
        let (ordner, adresse) = rest.split_once(' ').unwrap_or((rest, ""));
        // SAFETY: wie oben, NetSurf läuft noch nicht.
        unsafe { std::env::set_var("NS_DATEN_ORDNER", ordner) };
        argumente = adresse.trim().to_string();
    }
    let url = std::ffi::CString::new(argumente).unwrap_or_default();
    // Endet der Browser mitten im Laden (Speicher voll, Task-Manager), hört
    // auch das Laden auf
    // SAFETY: verwirft nur Abrufe, deren Browser es nicht mehr gibt.
    kern::nach_ende(|| unsafe { ns_transport_neue_sitzung() });
    // SAFETY: nullterminierte Adresse, lebt bis zum Ende des Aufrufs.
    unsafe {
        ns_esp32os_main(url.as_ptr());
    }
}

/// Adresse, die der offene Browser zeigen soll (Text im System-Heap: Er
/// wandert zwischen zwei Programmen).
static WUNSCH: std::sync::Mutex<Option<std::ffi::CString>> = std::sync::Mutex::new(None);

/// Dem offenen Browser eine Adresse geben: Er zeigt sie in einem neuen Tab.
pub fn adresse_uebergeben(url: &str) {
    im_system(|| *WUNSCH.lock().unwrap_or_else(|e| e.into_inner()) = std::ffi::CString::new(url).ok());
}

/// Hauptschleife (c/tabs.c): eine übergebene Adresse nach `ziel`.
///
/// # Safety
/// `ziel` hat Platz für `max` Byte.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_wunsch_holen(ziel: *mut u8, max: usize) -> bool {
    im_system(|| {
        let Some(a) = WUNSCH.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        let b = a.as_bytes_with_nul();
        if b.len() > max {
            return false;
        }
        // SAFETY: Länge geprüft, Platz laut Aufrufer.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), ziel, b.len()) };
        true
    })
}

/// B6: Textfeld-Fokus aus der fbtk-Kopie (jede Schreibmarke): am Board und
/// im 32-Bit-Programm an den Kern (Bildschirmtastatur erscheint und
/// verdeckt das Feld nicht), am PC (64 Bit) für die Tests festgehalten.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_tastatur_fokus(an: i32, x: i32, y: i32, hoehe: i32) {
    #[cfg(target_pointer_width = "32")]
    {
        unsafe extern "C" {
            static ns_getippt: bool;
        }
        // SAFETY: c/flaeche_esp32os.c, nur der Browser selbst schreibt darin.
        if an != 0 && unsafe { ns_getippt } {
            kern::sys::textfeld_angetippt();
        } else {
            kern::sys::textfeld_fokus(an != 0);
        }
        if an != 0 {
            kern::sys::textfeld_lage(x, y, 2, hoehe.max(1));
        }
    }
    // Nur für die Tests (am Board fragt niemand ab – die Liste wuchs dort bei
    // jedem Fokuswechsel). Im Kern-Abschnitt: Sperre und Liste im
    // System-Heap. Vorher lagen beide im Heap des Browsers; nach seinem Ende
    // zeigte die statische Sperre in freigegebenen Speicher und der nächste
    // Browser stürzte beim Sperren ab (Board 25.11., Load access fault in
    // pthread_mutex_lock aus ns_tastatur_fokus).
    #[cfg(not(target_os = "espidf"))]
    im_system(|| TASTATUR.lock().unwrap_or_else(|e| e.into_inner()).push((an != 0, x, y, hoehe)));
    #[cfg(target_os = "espidf")]
    let _ = (x, y, hoehe);
}

/// Im Kern-Abschnitt (Belegungen im System-Heap); 64 Bit ohne Kern: direkt.
fn im_system<R>(f: impl FnOnce() -> R) -> R {
    #[cfg(target_pointer_width = "32")]
    {
        kern::kern_abschnitt(f)
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        f()
    }
}

/// Fokus-Meldungen an die Bildschirmtastatur seit dem letzten Abholen
/// (an, x, y, Höhe) – für die Tests.
pub fn tastatur_meldungen() -> Vec<(bool, i32, i32, i32)> {
    // Liste im System-Heap (siehe ns_tastatur_fokus): Kopie im Heap des
    // Aufrufers, geleert im Kern-Abschnitt
    let v = im_system(|| std::mem::take(&mut *TASTATUR.lock().unwrap_or_else(|e| e.into_inner())));
    let kopie = v.clone();
    im_system(|| drop(v));
    kopie
}

static TASTATUR: std::sync::Mutex<Vec<(bool, i32, i32, i32)>> = std::sync::Mutex::new(Vec::new());

/// B8 (c/flaeche_esp32os.c): Lage des letzten Drückens einer Maustaste
/// (Arbeitsbereich), damit Markieren dort beginnt, wo der Finger aufsetzte.
#[cfg(target_pointer_width = "32")]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_druck_lage_holen(x: *mut i32, y: *mut i32) -> bool {
    match kern::sys::druck_lage_holen() {
        Some((dx, dy)) => {
            // SAFETY: Zeiger vom Aufrufer (lokale Variablen).
            unsafe {
                *x = dx;
                *y = dy;
            }
            true
        }
        None => false,
    }
}

/// Unix-Zeit (UTC) in Ortssekunden, für den Verlauf (c/lesezeichen.c) und
/// `Date` in Skripten (c/qjs): Die C-Bibliothek kennt die Zone nicht.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_ortszeit(utc: i64) -> i64 {
    kern::zeit::lokal(utc)
}

/// B8 (c/flaeche_esp32os.c): Zeichen der Bildschirmtastatur in cp866 als
/// Unicode (Umlaute u. a.).
#[cfg(target_pointer_width = "32")]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_cp866_zu_uni(c: u8) -> u32 {
    kern::schrift::cp866_zu_uni(c)
}

/// Schliessen-Knopf (c/flaeche_esp32os.c): Fenster gleich vom Schirm –
/// Verlauf, Lesezeichen und Cookies sichert der Browser danach unsichtbar
/// (dauerte beim Laden bis 4,7 s, Extremtest 7.12.).
#[cfg(target_pointer_width = "32")]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_fenster_entfernen() {
    kern::sys::fenster_entfernen();
}

/// B5: Zoom-Geste des Desktops (Faktor in Tausendstel seit dem letzten
/// Abholen, Mittelpunkt) für die Fläche des Browsers (c/flaeche_esp32os.c).
#[cfg(target_pointer_width = "32")]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_zoom_holen(faktor: *mut u32, x: *mut i32, y: *mut i32) {
    let (f, mx, my) = kern::sys::zoom_holen();
    // SAFETY: Zeiger vom Aufrufer (lokale Variablen).
    unsafe {
        *faktor = f;
        *x = mx;
        *y = my;
    }
}

/// Board, Messung B5 (c/flaeche_esp32os.c, Zeile „Wischen“): Zeichenaufrufe
/// des Kerns – Warten auf die Sperre und Arbeit (µs), Anzahl.
#[cfg(target_os = "espidf")]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_kern_zeichnen_messung(warten: *mut u32, arbeit: *mut u32, aufrufe: *mut u32) {
    let (w, a, n) = kern::sys::zeichnen_messung_nehmen();
    // SAFETY: Zeiger vom Aufrufer (lokale Variablen).
    unsafe {
        *warten = w;
        *arbeit = a;
        *aufrufe = n;
    }
}

/// Q3 (c/js_quickjs.c): freier Platz im Heap des laufenden Programms in
/// Byte – JavaScript darf ihn nur bis auf eine Reserve für die Seite
/// verbrauchen. Ausserhalb eines Programms (64-Bit-Tests): unbegrenzt.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_programm_frei() -> usize {
    #[cfg(target_pointer_width = "32")]
    return kern::sys::programm_speicher_frei().unwrap_or(usize::MAX);
    #[cfg(not(target_pointer_width = "32"))]
    usize::MAX
}

/// c/meldung.c: Eine Seite lädt (halbsekündlich); das Programm braucht seinen
/// freien Platz gleich.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_programm_laedt() {
    kern::sys::speicher_gleich_gebraucht();
}

/// gui.c (Kopie, build.rs), wenn Verlauf und Cookies übergeben sind: Als
/// Programm endet der Browser hier. Seite, Bilder und Skripte einzeln
/// freizugeben dauerte am Waveshare 2 s, und sein Speicher wird ohnehin als
/// Ganzes frei. (Die Tests hier rufen ihn auf und prüfen danach weiter; sie
/// räumen wie bisher alles einzeln weg.)
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_programm_fertig() {
    if cfg!(not(test)) && kern::eigene_pid().is_some() {
        kern::sys::ende();
    }
}

/// c/lesezeichen.c: Verlauf oder Cookies sichern, ohne darauf zu warten
/// ([`kern::nachher`]). false: kein Platz dafür, er schreibt selbst.
///
/// # Safety
/// `ziel` endet mit 0, `text` hat `lang` Byte.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_sichern(ziel: *const core::ffi::c_char, text: *const u8, lang: usize) -> bool {
    let (ziel, text) = unsafe { (core::ffi::CStr::from_ptr(ziel), core::slice::from_raw_parts(text, lang)) };
    ziel.to_str().is_ok_and(|z| kern::nachher::sichern(z, text))
}

/// c/lesezeichen.c: warten, bis alles im Flash steht.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_sichern_abwarten() {
    kern::nachher::fertig();
}

/// c/lesezeichen.c: So viele Byte von `ziel` stehen noch nicht im Flash (0:
/// keine); passen sie in `platz`, stehen sie danach in `text`.
///
/// # Safety
/// `ziel` endet mit 0, `text` hat `platz` Byte.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_sichern_wartet(ziel: *const core::ffi::c_char, text: *mut u8, platz: usize) -> usize {
    let Some(v) = unsafe { core::ffi::CStr::from_ptr(ziel) }.to_str().ok().and_then(kern::nachher::wartet) else { return 0 };
    if v.inhalt.len() <= platz {
        unsafe { core::ptr::copy_nonoverlapping(v.inhalt.as_ptr(), text, v.inhalt.len()) };
    }
    v.inhalt.len()
}

/// Y2 (c/spaet.c): Notreserve des Browsers im Kern anlegen (Board und
/// i686-Tests: im Heap des Programms; 64 Bit ohne Programm-Heap: nichts zu
/// tun, gilt als vorhanden).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_notreserve_anlegen(groesse: usize) -> bool {
    #[cfg(target_pointer_width = "32")]
    return kern::sys::notreserve_anlegen(groesse) || kern::sys::programm_speicher_frei().is_none();
    #[cfg(not(target_pointer_width = "32"))]
    {
        let _ = groesse;
        true
    }
}

/// Y2 (c/spaet.c): wie oft der Kern die Notreserve schon freigab.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_notreserve_benutzt() -> u32 {
    #[cfg(target_pointer_width = "32")]
    return kern::sys::notreserve_benutzt() as u32;
    #[cfg(not(target_pointer_width = "32"))]
    0
}

/// Board, Messung (c/flaeche_esp32os.c, Zeile „ns_takt“): belegter Heap
/// des Browsers und Höchststand in KB.
#[cfg(target_os = "espidf")]
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_heap_stand_kb(belegt: *mut u32, spitze: *mut u32) {
    let (b, s) = kern::prozess::liste()
        .iter()
        .find(|p| p.name == "browser")
        .map_or((0, 0), |p| ((p.heap_belegt / 1024) as u32, (p.heap_spitze / 1024) as u32));
    // SAFETY: Zeiger vom Aufrufer (lokale Variablen).
    unsafe {
        *belegt = b;
        *spitze = s;
    }
}

/// B8 (c/ablage.c): Zwischenablage. Am Board und im 32-Bit-Programm die des
/// Systems (Funktion 54), am PC (64 Bit) ein Speicher für die Tests.
#[cfg(not(target_pointer_width = "32"))]
static ABLAGE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Z24: längster Text für Kopieren und Einfügen (Bytes). Der ganze Text
/// liegt dabei bis zu dreimal im Heap des Browsers; ist der zu knapp,
/// beendete der Kern den Browser.
pub const ABLAGE_MAX: usize = 256 * 1024;
/// Z24: so viel Heap bleibt beim Kopieren/Einfügen mindestens frei.
const ABLAGE_RESERVE: usize = 1024 * 1024;

/// Reicht der Heap des Browsers für `n` Bytes Zwischenablage (3 Kopien und
/// Reserve)?
fn ablage_passt(n: usize) -> bool {
    ns_programm_frei() >= n.saturating_mul(3).saturating_add(ABLAGE_RESERVE)
}

/// Text in die Zwischenablage (aus NetSurfs Kopieren). Z24: höchstens
/// ABLAGE_MAX Bytes (an einer Zeichengrenze gekürzt), nichts bei knappem
/// Heap.
///
/// # Safety
/// `text` zeigt auf `laenge` lesbare Bytes (UTF-8).
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_ablage_setzen(text: *const u8, laenge: usize) {
    if text.is_null() {
        return;
    }
    // SAFETY: laut Aufrufer.
    let mut roh = unsafe { core::slice::from_raw_parts(text, laenge) };
    if roh.len() > ABLAGE_MAX {
        let mut n = ABLAGE_MAX;
        // nicht mitten in einem UTF-8-Zeichen kürzen
        while n > 0 && roh[n] & 0xC0 == 0x80 {
            n -= 1;
        }
        #[cfg(target_pointer_width = "32")]
        kern::sys::debug_text(&format!("browser: Kopieren auf {n} von {} Bytes gekürzt\n", roh.len()));
        roh = &roh[..n];
    }
    if !ablage_passt(roh.len()) {
        #[cfg(target_pointer_width = "32")]
        kern::sys::debug_text(&format!("browser: Kopieren ({} Bytes) – zu wenig Speicher, nicht kopiert\n", roh.len()));
        return;
    }
    let t = String::from_utf8_lossy(roh).into_owned();
    #[cfg(target_pointer_width = "32")]
    {
        kern::sys::ablage_text_setzen(&t);
        // Nachweis im Log: Anfang des kopierten Textes (Text einer Webseite)
        let anfang: String = t.chars().take(60).collect();
        kern::sys::debug_text(&format!("browser: kopiert ({} Zeichen): {anfang}\n", t.chars().count()));
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        *ABLAGE.lock().unwrap_or_else(|e| e.into_inner()) = t;
    }
    ABLAGE_ZAEHLER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

static ABLAGE_ZAEHLER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Wie oft der Browser schon etwas in die Zwischenablage gelegt hat (die
/// gui.c-Kopie meldet „Text kopiert“ nur, wenn es mehr geworden sind).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_ablage_zaehler() -> u32 {
    ABLAGE_ZAEHLER.load(std::sync::atomic::Ordering::Relaxed)
}

/// Inhalt der Zwischenablage (Text) – auch für die Tests.
pub fn ablage_inhalt() -> String {
    #[cfg(target_pointer_width = "32")]
    {
        kern::sys::ablage_text().unwrap_or_default()
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        ABLAGE.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Rohlänge des Textes in der Zwischenablage, ohne ihn zu kopieren.
fn ablage_rohlaenge() -> usize {
    #[cfg(target_pointer_width = "32")]
    {
        kern::sys::ablage_text_laenge().unwrap_or(0)
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        ABLAGE.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// Länge des Textes in der Zwischenablage in Byte. Z24: 0 (nichts
/// einfügen) über ABLAGE_MAX oder bei knappem Heap – erst die Länge, dann
/// die Kopie.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_ablage_laenge() -> usize {
    let roh = ablage_rohlaenge();
    // die Umwandlung (CP866/CP1251, ungültiges UTF-8) macht aus einem Byte
    // bis zu 3: vorher dafür Platz, danach die Grenze prüfen
    if roh > ABLAGE_MAX || !ablage_passt(roh.saturating_mul(3)) {
        #[cfg(target_pointer_width = "32")]
        kern::sys::debug_text(&format!("browser: Einfügen ({roh} Bytes) – zu gross bzw. zu wenig Speicher\n"));
        return 0;
    }
    let n = ablage_inhalt().len();
    if n > ABLAGE_MAX { 0 } else { n }
}

/// Text der Zwischenablage nach `ziel` kopieren (höchstens `max` Byte, ohne
/// Null am Ende); Rückgabe: kopierte Bytes.
///
/// # Safety
/// `ziel` zeigt auf `max` beschreibbare Bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_ablage_kopieren(ziel: *mut u8, max: usize) -> usize {
    if ziel.is_null() {
        return 0;
    }
    let t = ablage_inhalt();
    let n = t.len().min(max);
    // SAFETY: laut Aufrufer.
    unsafe { core::ptr::copy_nonoverlapping(t.as_ptr(), ziel, n) };
    n
}

/// B8 (c/bild.c): Breite und Höhe eines JPEG/PNG aus dem Dateikopf.
///
/// # Safety
/// `daten` zeigt auf `laenge` lesbare Bytes, `breite`/`hoehe` sind gültig.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_bild_masse(daten: *const u8, laenge: usize, breite: *mut u32, hoehe: *mut u32) -> bool {
    if daten.is_null() || laenge == 0 {
        return false;
    }
    // SAFETY: laut Aufrufer.
    let d = unsafe { core::slice::from_raw_parts(daten, laenge) };
    match kolibri::dekoder::masse(d) {
        Some((w, h)) => {
            // SAFETY: laut Aufrufer.
            unsafe {
                *breite = w;
                *hoehe = h;
            }
            true
        }
        None => false,
    }
}

/// Der Dekoder (Rust) belegt im Faden des Browsers – also im Heap des
/// Browsers, wie NetSurf selbst. Ist der voll, beendet der Kern das Programm
/// („Speicher voll“, B9: tagesschau.de). Deshalb vorher prüfen, ob das Bild
/// sicher hineinpasst – sonst bleibt es ein leerer Kasten. Bedarf je
/// Bildpunkt: Ausgabe 4 Byte, progressives JPEG bis 6 Byte Koeffizienten +
/// 3 Byte Ebenen, PNG ~5 Byte entpackt → 16 Byte, dazu die Reserve des Kerns
/// und 256 KB für den Rest der Seite.
/// Dazu muss die grösste einzelne Belegung des Dekoders am Stück passen
/// (O1, Board: ein progressives JPEG beendete den Browser bei zerstückeltem
/// Heap, obwohl insgesamt genug frei war): Ausgabe 4 Byte, entpackte
/// PNG-Zeilen ~5 Byte je Bildpunkt → 6 Byte, dazu 64 KB.
#[cfg(target_pointer_width = "32")]
fn bild_passt(pixel: u64, dazu: u64) -> bool {
    let gesamt = kern::sys::programm_speicher_frei().is_none_or(|frei| frei as u64 >= pixel * 16 + 512 * 1024);
    gesamt && kern::sys::programm_passt_am_stueck(pixel * 6 + dazu * 1024)
}

#[cfg(not(target_pointer_width = "32"))]
fn bild_passt(_pixel: u64, _dazu: u64) -> bool {
    true
}

/// Y1: Speicher, den ein verkleinertes Dekodieren (siehe [`dekodieren_in`])
/// höchstens brauchen darf – am Board, was frei und am Stück frei ist,
/// abzüglich der Reserven wie in [`bild_passt`]; am PC unbegrenzt.
/// `in_stuecken`: Der Dekoder braucht nichts Grosses am Stück (JPEG).
#[cfg(target_pointer_width = "32")]
fn bild_budget(in_stuecken: bool) -> u64 {
    let frei = kern::sys::programm_speicher_frei().map_or(u64::MAX, |f| (f as u64).saturating_sub(512 * 1024));
    if in_stuecken && kern::sys::programm_passt_am_stueck(192 * 1024) {
        return frei;
    }
    let am_stueck = kern::sys::programm_speicher_groesster_block().map_or(u64::MAX, |g| (g as u64).saturating_sub(64 * 1024));
    am_stueck.min(frei / 2)
}

#[cfg(not(target_pointer_width = "32"))]
fn bild_budget(_in_stuecken: bool) -> u64 {
    u64::MAX
}

/// B8 (c/bild.c): Bild dekodieren und in die Bitmap schreiben (nicht
/// vormultipliziertes RGBA, Byte-Lage `r`/`g`/`b`/`a` je Bildpunkt), um
/// `teiler` verkleinert (Mittelwert je Block; 0: Die Bitmap ist schon halb so
/// fein, noch gröber soll das Bild nicht werden). Rückgabe 1 = deckend,
/// 0 = mit Transparenz, < 0 = Fehler (-1 Format, -2 Masse, -3 Speicher).
///
/// # Safety
/// `daten` zeigt auf `laenge` lesbare Bytes, `ziel` auf `zeile * hoehe`
/// beschreibbare Bytes (`zeile` ≥ 4 · `breite`).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C-unwind" fn ns_bild_dekodieren(
    daten: *const u8,
    laenge: usize,
    ziel: *mut u8,
    breite: u32,
    hoehe: u32,
    zeile: usize,
    teiler: u32,
    r: u8,
    g: u8,
    b: u8,
    a: u8,
) -> i32 {
    if daten.is_null() || ziel.is_null() || zeile < breite as usize * 4 {
        return -2;
    }
    // SAFETY: laut Aufrufer.
    let d = unsafe { core::slice::from_raw_parts(daten, laenge) };
    // SAFETY: laut Aufrufer.
    let aus = unsafe { core::slice::from_raw_parts_mut(ziel, zeile * hoehe as usize) };
    let Some((w, h)) = kolibri::dekoder::masse(d) else { return -1 };
    let einheit = kolibri::dekoder::format(d) == Some(kolibri::dekoder::Format::Jpeg);
    let einheit = if einheit { mit_einheit(d, aus, (w, h), (breite, hoehe), zeile, teiler, [r, g, b, a]) } else { None };
    if einheit == Some(true) {
        return 1;
    }
    kern::sys::speicher_behalten(|| {
        // Kann die JPEG-Einheit das Bild nicht (progressiv), braucht die
        // Software zeilenweise weniger Speicher und Zeit
        let voll = einheit.is_none() && teiler > 0 && bild_passt(u64::from(w) * u64::from(h), 64);
        let budget = if voll { u64::MAX } else { bild_budget(kolibri::dekoder::format(d) == Some(kolibri::dekoder::Format::Jpeg)) };
        dekodieren_in(d, aus, (breite, hoehe), zeile, teiler, [r, g, b, a], voll, budget)
    })
}

/// c/svg.c: natürliche Grösse; 0: kein SVG, 1: von der Datei genannt, 2: nur
/// ihr Seitenverhältnis
///
/// # Safety
/// `daten` zeigt auf `laenge` lesbare Bytes, `breite`/`hoehe` sind gültig.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_svg_masse(daten: *const u8, laenge: usize, breite: &mut u32, hoehe: &mut u32) -> i32 {
    // SAFETY: laut Aufrufer.
    let Some((w, h, frei)) = kolibri::svg::masse(unsafe { core::slice::from_raw_parts(daten, laenge) }) else { return 0 };
    (*breite, *hoehe) = (w, h);
    1 + i32::from(frei)
}

/// c/svg.c: zeichnet `breite` · `hoehe` Bildpunkte, Zeilen ohne Lücken
///
/// # Safety
/// `daten` zeigt auf `laenge` lesbare Bytes, `ziel` auf `breite` · `hoehe`
/// beschreibbare Bildpunkte.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ns_svg_zeichnen(daten: *const u8, laenge: usize, ziel: *mut u32, breite: u32, hoehe: u32, mass: f32) -> bool {
    // SAFETY: laut Aufrufer.
    let (d, aus) = unsafe { (core::slice::from_raw_parts(daten, laenge), core::slice::from_raw_parts_mut(ziel, (breite * hoehe) as usize)) };
    // (für den Anfang: Ein kleines Symbol braucht wenig, auf fast vollem Heap
    // fehlten sonst Menü, Suche und Pfeile. Wachsen die Listen einer
    // aufwendigen Zeichnung, prüft kolibri/src/svg.rs weiter.)
    bild_passt(u64::from(breite * hoehe).max(laenge as u64).clamp(1024, 32 * 1024), 32) && kern::sys::speicher_behalten(|| kolibri::svg::zeichnen_mass(d, aus, (breite, hoehe), mass))
}

/// K351: Ein JPEG von der JPEG-Einheit zeilenweise in die Bitmap, je Punkt der
/// Mittelwert aus `teiler`². Vorher ging das nur, wenn das ganze Bild noch
/// zweimal in den Speicher passte; sonst rechnete die Software ein Foto mit
/// 500×333 Punkten 0,7 s lang, und so lange blieb beim Wischen ein Stück der
/// Seite leer. None: Das Gerät hat keine Einheit; Some(false): Sie kann das
/// Bild nicht, oder es ist kein Platz.
fn mit_einheit(d: &[u8], aus: &mut [u8], (w, h): (u32, u32), (breite, hoehe): (u32, u32), zeile: usize, teiler: u32, lage: [u8; 4]) -> Option<bool> {
    let t = if teiler > 0 { teiler } else { w.div_ceil(breite.max(1)).max(1) };
    // 3 Byte je Punkt für die Ausgabe der Einheit, dazu ihre Kopie der Datei
    let bedarf = 3 * (u64::from(w) + 16) * (u64::from(h) + 16) + d.len() as u64 + 512 * 1024;
    if (w.div_ceil(t), h.div_ceil(t)) != (breite, hoehe) || kern::sys::programm_speicher_frei().is_some_and(|frei| (frei as u64) < bedarf) {
        return kolibri::dekoder::jpeg_hw_da().then_some(false);
    }
    let lage = lage.map(usize::from);
    let mut summen = vec![[0u32; 3]; if t > 1 { breite as usize } else { 0 }];
    kolibri::dekoder::jpeg_hw_zeilen(d, &mut |y, punkte| {
        if y >= h || punkte.len() < w as usize {
            return;
        }
        let ziel = aus[(y / t) as usize * zeile..][..breite as usize * 4].chunks_exact_mut(4);
        let setzen = |p: &mut [u8], rgb: [u8; 3]| (p[lage[0]], p[lage[1]], p[lage[2]], p[lage[3]]) = (rgb[0], rgb[1], rgb[2], 0xFF);
        if t == 1 {
            ziel.zip(punkte).for_each(|(p, &c)| setzen(p, [(c >> 16) as u8, (c >> 8) as u8, c as u8]));
            return;
        }
        for (s, p) in summen.iter_mut().zip(punkte[..w as usize].chunks(t as usize)) {
            for &c in p {
                *s = [s[0] + (c >> 16 & 0xFF), s[1] + (c >> 8 & 0xFF), s[2] + (c & 0xFF)];
            }
        }
        if (y + 1) % t == 0 || y + 1 == h {
            for (x, (p, s)) in ziel.zip(&mut summen).enumerate() {
                let n = (y % t + 1) * (w - x as u32 * t).min(t);
                setzen(p, core::mem::take(s).map(|s| (s / n) as u8));
            }
        }
    })
}

/// Kern von [`ns_bild_dekodieren`]. `voll`: das Bild passt in voller Grösse
/// in den Speicher (schneller Weg, am Board JPEG über die JPEG-Einheit).
/// Sonst (Y1, z. B. ein 800×640-Titelbild bei 20min.ch auf fast vollem
/// Heap) kommt ein JPEG Zeile für Zeile gleich in die Bitmap; PNG und WebP
/// werden schon beim Dekodieren verkleinert, so dass höchstens `budget` Byte
/// gebraucht werden, und dann auf die Bitmap gemittelt.
#[allow(clippy::too_many_arguments)]
fn dekodieren_in(d: &[u8], aus: &mut [u8], (breite, hoehe): (u32, u32), zeile: usize, teiler: u32, lage: [u8; 4], voll: bool, budget: u64) -> i32 {
    if !voll && kolibri::dekoder::format(d) == Some(kolibri::dekoder::Format::Jpeg) {
        let Some((w, h)) = kolibri::dekoder::masse(d) else { return -1 };
        let t = if teiler > 0 { teiler } else { w.div_ceil(breite.max(1)).max(1) };
        if (w.div_ceil(t), h.div_ceil(t)) != (breite, hoehe) {
            return -2;
        }
        return match kolibri::dekoder::jpeg_zeilen(d, t, budget, &mut |y, punkte| {
            for (p, &c) in aus.get_mut(y as usize * zeile..).unwrap_or_default().chunks_exact_mut(4).zip(punkte) {
                let [cb, cg, cr, _] = c.to_le_bytes();
                (p[usize::from(lage[0])], p[usize::from(lage[1])], p[usize::from(lage[2])], p[usize::from(lage[3])]) = (cr, cg, cb, 0xFF);
            }
        }) {
            Ok(()) => 1,
            Err(kolibri::dekoder::Fehler::ZuGross) => -3,
            Err(_) => -1,
        };
    }
    let bild = if voll {
        match kolibri::dekoder::dekodieren(d) {
            Ok((_, mut v)) if !v.is_empty() => v.swap_remove(0),
            _ => return -1,
        }
    } else {
        match kolibri::dekoder::verkleinert_aus(d, u64::MAX, budget) {
            Ok(v) => v.bild,
            Err(kolibri::dekoder::Fehler::ZuGross) => return -3,
            Err(_) => return -1,
        }
    };
    let t = teiler.max(1);
    if bild.px.len() < (bild.w * bild.h) as usize || bild.w == 0 || bild.h == 0 {
        return -2;
    }
    if voll && (bild.w.div_ceil(t) != breite || bild.h.div_ceil(t) != hoehe) {
        return -2;
    }
    // verkleinert dekodiert: nach EXIF gedreht (Seiten vertauscht) passt
    // nicht auf die Bitmap der ungedrehten Masse
    if !voll && (bild.w > bild.h) != (breite > hoehe) && bild.w != bild.h && breite != hoehe {
        return -2;
    }
    // weniger als halb so gross wie die Bitmap: vergrössert gezeichnet nur
    // noch ein grobes Mosaik (Board, 20min.ch bei 1/8) – dann lieber wie
    // bei Speichermangel leer lassen
    if !voll && (bild.w * 2 < breite || bild.h * 2 < hoehe || (teiler == 0 && bild.w < breite)) {
        return -3;
    }
    // Quellbereich je Bitmap-Punkt: bei vollem Bild genau `t`×`t`, sonst
    // anteilig (Bild kann schon kleiner sein als die Bitmap)
    let (sw, sh) = (u64::from(bild.w), u64::from(bild.h));
    let (dw, dh) = (u64::from(breite.max(1)), u64::from(hoehe.max(1)));
    let bereich = |i: u32, d_n: u64, s_n: u64, voll_t: u32| -> (u32, u32) {
        if voll {
            let a = i * voll_t;
            (a, ((i + 1) * voll_t).min(s_n as u32))
        } else {
            let a = (u64::from(i) * s_n / d_n) as u32;
            let e = ((u64::from(i + 1) * s_n / d_n) as u32).max(a + 1).min(s_n as u32);
            (a.min(s_n as u32 - 1), e)
        }
    };
    let [r, g, b, a] = lage;
    let mut deckend = true;
    for y in 0..hoehe {
        let (y0, y1) = bereich(y, dh, sh, t);
        let zeile_aus = &mut aus[y as usize * zeile..][..breite as usize * 4];
        for x in 0..breite {
            let (x0, x1) = bereich(x, dw, sw, t);
            let (mut s, mut n) = ([0u32; 4], 0u32);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = bild.px[(yy * bild.w + xx) as usize];
                    s[0] += (p >> 16) & 0xFF;
                    s[1] += (p >> 8) & 0xFF;
                    s[2] += p & 0xFF;
                    s[3] += p >> 24;
                    n += 1;
                }
            }
            let n = n.max(1);
            let px = &mut zeile_aus[x as usize * 4..][..4];
            px[usize::from(r)] = (s[0] / n) as u8;
            px[usize::from(g)] = (s[1] / n) as u8;
            px[usize::from(b)] = (s[2] / n) as u8;
            let alpha = (s[3] / n) as u8;
            px[usize::from(a)] = alpha;
            deckend &= alpha == 0xFF;
        }
    }
    i32::from(deckend)
}

#[cfg(not(target_os = "espidf"))]
unsafe extern "C" {
    fn ns_probe_html(daten: *const u8, laenge: usize, tag: *const core::ffi::c_char) -> i32;
    fn ns_probe_css(daten: *const u8, laenge: usize) -> core::ffi::c_long;
    #[cfg(test)]
    fn ns_probe_css_auswahl_fehler() -> i32;
    #[cfg(test)]
    fn ns_probe_status_ohne_speicher() -> i32;
    fn ns_probe_url(basis: *const core::ffi::c_char, rel: *const core::ffi::c_char, aus: *mut u8, max: usize) -> core::ffi::c_long;
    fn ns_probe_zeichensatz(richtung: i32, ein: *const u8, n: usize, enc: *const core::ffi::c_char, aus: *mut u8, max: usize) -> core::ffi::c_long;
    fn ns_probe_fb(innen: *mut u32, aussen: *mut u32, linie: *mut u32) -> i32;
    fn ns_probe_js(code: *const u8, laenge: usize, speicher: usize, max_ms: i32, aus: *mut u8, max: usize) -> i32;
    fn ns_js_konsole() -> *const core::ffi::c_char;
    fn ns_js_konsole_leeren();
    fn ns_neu_layout_anzahl() -> u32;
    fn ns_ohne_js_rueckfaelle() -> u32;
    fn ns_css_luecken_text(aus: *mut u8, max: usize, anzahl: u32) -> u32;
    fn ns_llcache_stand(groesse: *mut u32, grenze: *mut u32, frei: *mut u32);
    fn ns_bild_cache_stand(werte: *mut u32);
    static ns_hlcache_verlassen: u32;
    fn ns_ohne_js_test_setzen(adresse: *const core::ffi::c_char) -> bool;
    #[cfg(test)]
    fn ns_ohne_js_test_fragen(adresse: *const core::ffi::c_char, um: bool) -> bool;
    fn ns_eingabe_art(text: *const core::ffi::c_char, aus: *mut u8, max: usize) -> i32;
    fn ns_probe_setenv(name: *const core::ffi::c_char, wert: *const core::ffi::c_char) -> i32;
    #[cfg(test)]
    fn ns_probe_sichtbar() -> core::ffi::c_long;
    fn ns_probe_lauf(
        url: *const core::ffi::c_char,
        breite: i32,
        hoehe: i32,
        ms: i32,
        js: i32,
        mass: i32,
        aus: *mut *const u8,
        b: *mut i32,
        h: *mut i32,
        zeile: *mut i32,
        updates: *mut i32,
    ) -> i32;
}

/// JavaScript (QuickJS-ng) in einer eigenen Laufzeit mit `speicher` Byte
/// Grenze und `max_ms` Zeitgrenze: Ok(JSON des Ergebnisses bzw. von
/// `globalThis.ergebnis`) oder Err(Ausnahme als Text).
#[cfg(not(target_os = "espidf"))]
pub fn js(code: &str, speicher: usize, max_ms: i32) -> Result<String, String> {
    let mut buf = vec![0u8; 4096];
    // QuickJS verlangt ein Nullbyte hinter dem Quelltext (JS_Eval)
    let Ok(c) = std::ffi::CString::new(code) else { return Err("Nullbyte im Skript".into()) };
    // SAFETY: Zeiger und Längen gültig für die Dauer des Aufrufs.
    let r = unsafe { ns_probe_js(c.as_ptr().cast(), code.len(), speicher, max_ms, buf.as_mut_ptr(), buf.len()) };
    let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let t = String::from_utf8_lossy(&buf[..n]).into_owned();
    match r {
        0 => Ok(t),
        1 => Err(t),
        _ => Err(format!("Laufzeit nicht angelegt ({r})")),
    }
}

/// Bild eines Prüflaufs: Breite, Höhe, Pixel 0x00RRGGBB (XRGB8888 – das
/// Framebuffer-Frontend wählt dieses Format für 32 Bit).
#[cfg(not(target_os = "espidf"))]
pub struct Bild {
    pub breite: usize,
    pub hoehe: usize,
    pub px: Vec<u32>,
    /// Anzahl Bildaktualisierungen der Fläche (> 0: es wurde gezeichnet)
    pub updates: i32,
}

/// Umgebungsvariable für die C-Seite (Windows: eigene Kopie der C-Laufzeit).
#[cfg(not(target_os = "espidf"))]
pub fn c_umgebung(name: &str, wert: &str) -> bool {
    let (n, w) = (std::ffi::CString::new(name), std::ffi::CString::new(wert));
    let (Ok(n), Ok(w)) = (n, w) else { return false };
    // SAFETY: gültige C-Zeichenketten für die Dauer des Aufrufs.
    unsafe { ns_probe_setenv(n.as_ptr(), w.as_ptr()) == 0 }
}

/// Unverändertes Framebuffer-Frontend ohne Bildschirm: `url` laden, nach
/// `ms` beenden, Bild zurück. Ressourcen über `NETSURF_RES1/2`.
#[cfg(not(target_os = "espidf"))]
pub fn lauf(url: &str, breite: i32, hoehe: i32, ms: i32) -> Option<(i32, Bild)> {
    lauf_mit(url, breite, hoehe, ms, false)
}

/// Wie [`lauf`], mit `js` = JavaScript eingeschaltet (B7). Das Bild hat den
/// Massstab der Anzeige (`kern::mass::display`, H4).
#[cfg(not(target_os = "espidf"))]
pub fn lauf_mit(url: &str, breite: i32, hoehe: i32, ms: i32, js: bool) -> Option<(i32, Bild)> {
    let u = std::ffi::CString::new(url).ok()?;
    let (mut p, mut b, mut h, mut z, mut n) = (core::ptr::null(), 0, 0, 0, 0);
    let mass = kern::mass::display();
    // SAFETY: Zeiger auf lokale Variablen; das Bild bleibt bis zum nächsten
    // Lauf gültig und wird sofort kopiert.
    let r = unsafe { ns_probe_lauf(u.as_ptr(), breite, hoehe, ms, i32::from(js), mass.viertel(), &mut p, &mut b, &mut h, &mut z, &mut n) };
    kern::nachher::fertig();
    if p.is_null() || b <= 0 || h <= 0 {
        return None;
    }
    let mut px = Vec::with_capacity((b * h) as usize);
    for y in 0..h as usize {
        for x in 0..b as usize {
            // SAFETY: innerhalb des kopierten Puffers (zeile × hoehe Byte).
            px.push(unsafe {
                let zeile = p.add(y * z as usize);
                if mass.eins() { core::ptr::read_unaligned(zeile.cast::<u32>().add(x)) } else { kern::grafik::von565(zeile.cast::<u16>().add(x).read()) }
            });
        }
    }
    Some((r, Bild { breite: b as usize, hoehe: h as usize, px, updates: n }))
}

/// Ausgaben von console.* und JavaScript-Fehlern seit dem letzten Leeren
/// (`art: text` je Zeile; B7).
#[cfg(not(target_os = "espidf"))]
pub fn js_konsole(leeren: bool) -> String {
    // SAFETY: nullterminierter Puffer der C-Seite, nur aus diesem Faden.
    let t = unsafe { std::ffi::CStr::from_ptr(ns_js_konsole()) }.to_string_lossy().into_owned();
    if leeren {
        // SAFETY: setzt nur den Puffer zurück.
        unsafe { ns_js_konsole_leeren() };
    }
    t
}

/// Regel der Adressleiste (B2, c/eingabe.c): 0 = Suche, 1 = Adresse wie
/// eingegeben, 2 = Adresse mit https:// davor; dazu der bereinigte Text.
#[cfg(not(target_os = "espidf"))]
pub fn eingabe_art(text: &str) -> (i32, String) {
    let t = std::ffi::CString::new(text).unwrap_or_default();
    let mut aus = vec![0u8; 512];
    // SAFETY: nullterminierter Text, Puffer mit Länge.
    let art = unsafe { ns_eingabe_art(t.as_ptr(), aus.as_mut_ptr(), aus.len()) };
    let n = aus.iter().position(|&b| b == 0).unwrap_or(aus.len());
    (art, String::from_utf8_lossy(&aus[..n]).into_owned())
}

/// Adresse auf die Liste „ohne JavaScript“ setzen (c/ohne_js.c, Tests).
#[cfg(not(target_os = "espidf"))]
pub fn ohne_js_setzen(adresse: &str) -> bool {
    let a = std::ffi::CString::new(adresse).unwrap_or_default();
    // SAFETY: nullterminierte Adresse.
    unsafe { ns_ohne_js_test_setzen(a.as_ptr()) }
}

/// Zwischenspeicher nach dem letzten Aufräumen (B3, llcache-Kopie):
/// (Gesamtgrösse, Grenze, freigebbarer Teil) in Bytes.
#[cfg(not(target_os = "espidf"))]
pub fn zwischenspeicher() -> (u32, u32, u32) {
    let (mut g, mut l, mut f) = (0u32, 0u32, 0u32);
    // SAFETY: drei lokale Zahlen.
    unsafe { ns_llcache_stand(&mut g, &mut l, &mut f) };
    (g, l, f)
}

/// Bildzwischenspeicher (Y1, image_cache-Kopie): belegte Byte der
/// dekodierten Bilder, Grenze, Höchststand in Byte, Anzahl Bitmaps,
/// höchste Anzahl, verworfene Bitmaps, Neuversuche nach Speichermangel.
/// Nach dem Ende eines Laufs: die Werte beim Beenden (Höchststände bleiben).
#[cfg(not(target_os = "espidf"))]
pub fn bild_cache() -> [u32; 7] {
    let mut w = [0u32; 7];
    // SAFETY: Platz für sieben Zahlen.
    unsafe { ns_bild_cache_stand(w.as_mut_ptr()) };
    w
}

/// Y1: Zahl der verlassenen, noch ladenden HTML-Seiten, die der Cache
/// abgebrochen und freigegeben hat (hlcache.c-Kopie).
#[cfg(not(target_os = "espidf"))]
pub fn verlassene_seiten() -> u32 {
    // SAFETY: liest nur einen Zähler.
    unsafe { core::ptr::addr_of!(ns_hlcache_verlassen).read_volatile() }
}

/// Anzahl automatischer Rückfälle „ohne JavaScript“ (c/ohne_js.c).
#[cfg(not(target_os = "espidf"))]
pub fn ohne_js_rueckfaelle() -> u32 {
    // SAFETY: liest nur einen Zähler.
    unsafe { ns_ohne_js_rueckfaelle() }
}

/// Q3 (c/css_luecken.c): die häufigsten nicht verstandenen CSS-
/// Deklarationen dieses Laufs als „name n, …“ und die Anzahl der Arten.
#[cfg(not(target_os = "espidf"))]
pub fn css_luecken(anzahl: u32) -> (u32, String) {
    let mut buf = vec![0u8; 2048];
    // SAFETY: Puffer mit Länge; die C-Seite schreibt nullterminiert.
    let n = unsafe { ns_css_luecken_text(buf.as_mut_ptr(), buf.len(), anzahl) };
    let ende = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    (n, String::from_utf8_lossy(&buf[..ende]).into_owned())
}

/// Anzahl abgeschlossener Neu-Layouts nach DOM-Änderungen (B7).
#[cfg(not(target_os = "espidf"))]
pub fn neu_layouts() -> u32 {
    // SAFETY: liest nur einen Zähler.
    unsafe { ns_neu_layout_anzahl() }
}

/// libnsfb: auf eine RAM-Fläche zeichnen, Pixel (innen im Rechteck, aussen,
/// auf der Linie) zurücklesen; Err = Nummer der fehlgeschlagenen Prüfung.
#[cfg(not(target_os = "espidf"))]
pub fn fb_probe() -> Result<(u32, u32, u32), i32> {
    let (mut a, mut b, mut c) = (0, 0, 0);
    // SAFETY: Zeiger auf lokale Variablen.
    let r = unsafe { ns_probe_fb(&mut a, &mut b, &mut c) };
    if r == 0 { Ok((a, b, c)) } else { Err(r) }
}

/// Ergebnis einer Probe (Länge ≥ 0) in Bytes umwandeln.
#[cfg(not(target_os = "espidf"))]
fn probe_bytes(mut f: impl FnMut(*mut u8, usize) -> core::ffi::c_long) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 4096];
    let n = f(buf.as_mut_ptr(), buf.len());
    let n = usize::try_from(n).ok()?;
    buf.truncate(n);
    Some(buf)
}

/// URL mit dem NetSurf-Kern normalisieren bzw. `rel` gegen `basis` auflösen.
#[cfg(not(target_os = "espidf"))]
pub fn url(basis: &str, rel: Option<&str>) -> Option<String> {
    let b = std::ffi::CString::new(basis).ok()?;
    let r = rel.map(std::ffi::CString::new).transpose().ok()?;
    let rp = r.as_ref().map_or(core::ptr::null(), |r| r.as_ptr());
    // SAFETY: Zeiger gültig für die Dauer des Aufrufs, Puffer `max` Byte.
    let v = probe_bytes(|aus, max| unsafe { ns_probe_url(b.as_ptr(), rp, aus, max) })?;
    String::from_utf8(v).ok()
}

/// Zeichensatz wie NetSurf (`utils/utf8.c`): 0 = UTF-8 → `enc`,
/// 1 = `enc` → UTF-8, 2 = UTF-8 → HTML in `enc` (nicht Darstellbares als
/// `&#x…;`).
#[cfg(not(target_os = "espidf"))]
pub fn zeichensatz(richtung: i32, ein: &[u8], enc: &str) -> Option<Vec<u8>> {
    let e = std::ffi::CString::new(enc).ok()?;
    // SAFETY: Zeiger gültig für die Dauer des Aufrufs, Puffer `max` Byte.
    probe_bytes(|aus, max| unsafe { ns_probe_zeichensatz(richtung, ein.as_ptr(), ein.len(), e.as_ptr(), aus, max) })
}

/// HTML mit libhubbub in ein libdom-Dokument parsen; Anzahl der Elemente
/// `tag` ("*" = alle) oder None bei Fehler.
#[cfg(not(target_os = "espidf"))]
pub fn html_elemente(html: &str, tag: &str) -> Option<usize> {
    let t = std::ffi::CString::new(tag).ok()?;
    // SAFETY: Zeiger und Längen gültig für die Dauer des Aufrufs.
    let n = unsafe { ns_probe_html(html.as_ptr(), html.len(), t.as_ptr()) };
    usize::try_from(n).ok()
}

/// CSS mit libcss parsen; Grösse des Stylesheets oder der libcss-Fehler.
#[cfg(not(target_os = "espidf"))]
pub fn css_groesse(css: &str) -> Result<usize, i64> {
    // SAFETY: Zeiger und Länge gültig für die Dauer des Aufrufs.
    let n = unsafe { ns_probe_css(css.as_ptr(), css.len()) } as i64;
    if n > 0 { Ok(n as usize) } else { Err(-n - 1) }
}

#[cfg(all(test, not(target_os = "espidf")))]
mod tests {
    use super::*;

    /// Text kommt in beliebigen Stücken aus dem Netz und muss heil durch den
    /// Eingabefilter: ASCII am Stück, andere Zeichen über die Umwandler,
    /// auch zerrissene; ein falsches Byte wird ein Ersatzzeichen.
    #[test]
    fn eingabe_in_stuecken() {
        c(eingabe_in_stuecken_innen);
    }

    fn eingabe_in_stuecken_innen() {
        unsafe extern "C" {
            fn ns_probe_eingabe(ein: *const u8, n: usize, stuecke: *const u8, m: usize, aus: *mut core::ffi::c_char, max: usize) -> core::ffi::c_long;
        }
        let durch = |ein: &[u8], stuecke: &[u8]| {
            let mut aus = vec![0u8; ein.len() * 3 + 16];
            // SAFETY: Zeiger und Längen gültig für die Dauer des Aufrufs.
            let l = unsafe { ns_probe_eingabe(ein.as_ptr(), ein.len(), stuecke.as_ptr(), stuecke.len(), aus.as_mut_ptr().cast(), aus.len()) };
            aus.truncate(usize::try_from(l).expect("gelesen"));
            aus
        };
        let mut text = String::new();
        for i in 0..400 {
            text += &format!("<p class=\"k{i}\">Zürich – {} 漢字 😀{}é</p>\n", "abc ".repeat(i % 40), "ß".repeat(i % 60));
        }
        let mut z = 0x9E37_79B9u32;
        for k in 0..60usize {
            let stuecke: Vec<u8> = (0..1 + k % 7)
                .map(|_| {
                    z ^= z << 13;
                    z ^= z >> 17;
                    z ^= z << 5;
                    1 + (z >> 8) as u8 % if k % 3 == 0 { 5 } else { 250 }
                })
                .collect();
            assert!(durch(text.as_bytes(), &stuecke) == text.as_bytes(), "Stücke {stuecke:?}");
        }
        // Falsche Zeichen: am Stück genau; in kleinen Stücken verschluckt der
        // Umwandler von NetSurf höchstens die fünf Bytes danach, mehr nicht
        let falsch = b"B\xE4ume \xC3\xA4 \xE2\x82 x\xFFy, dann lange nichts und noch ein \xFC\xDFchen, das war alles";
        let richtig = "B\u{FFFD}ume ä \u{FFFD} x\u{FFFD}y, dann lange nichts und noch ein \u{FFFD}chen, das war alles";
        let eins = |v: Vec<u8>| String::from_utf8(v).expect("UTF-8").replace("\u{FFFD}\u{FFFD}", "\u{FFFD}");
        assert_eq!(eins(durch(falsch, &[200])), richtig);
        for s in [&[1u8][..], &[2], &[3, 1], &[7]] {
            let da = eins(durch(falsch, s));
            println!("{s:?} {da:?}");
            assert!(da.starts_with("B\u{FFFD}") && da.contains("e ä ") && da.contains(", dann lange nichts und noch ein \u{FFFD}") && da.ends_with(", das war alles"), "Stücke {s:?}: {da}");
            assert!(da.chars().count() + 15 >= richtig.chars().count(), "Stücke {s:?}: {da}");
        }
        assert!(durch(&[b'a'; 70_000], &[251]) == [b'a'; 70_000]);
        let gross: String = "Straße".repeat(20_000);
        assert!(durch(gross.as_bytes(), &[255]) == gross.as_bytes());
    }
    use std::sync::Mutex;

    /// NetSurf ist einfädig gebaut (z. B. zwischengespeicherter iconv-
    /// Deskriptor in utils/utf8.c): Tests nacheinander.
    static NACHEINANDER: Mutex<()> = Mutex::new(());

    #[cfg(target_pointer_width = "32")]
    mod nativ;

    fn allein() -> std::sync::MutexGuard<'static, ()> {
        NACHEINANDER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Führt die C-Teile eines Tests aus. 32 Bit (i686, wie am Board): als
    /// ESP32-OS-Programm im Kern – Speicher aus dem Heap des Programms,
    /// jeder Test ein neuer Programmstart mit zurückgespielten statischen
    /// Daten (Neustart, c/programm_daten.c). 64 Bit: direkt.
    #[cfg(not(target_pointer_width = "32"))]
    fn c(f: fn()) {
        let _a = allein();
        f();
    }

    /// Ein Absturz im Prüflauf nennt seine Stelle: Codeadressen vom Stapel,
    /// ab dem Anfang der Datei gezählt.
    #[cfg(target_pointer_width = "32")]
    fn absturz_zeigen() {
        unsafe extern "system" {
            fn AddVectoredExceptionHandler(erster: u32, f: unsafe extern "system" fn(*const [*const u32; 2]) -> i32) -> *mut core::ffi::c_void;
            fn GetModuleHandleA(name: *const u8) -> usize;
        }
        unsafe extern "system" fn falle(p: *const [*const u32; 2]) -> i32 {
            // SAFETY: Windows übergibt gültige Zeiger (EXCEPTION_RECORD und
            // CONTEXT, 32 Bit); der Stapel ist über Esp hinaus lesbar.
            unsafe {
                let [r, c] = *p;
                let code = *r;
                if ![0xC000_0005, 0xC000_00FD, 0xC000_001D, 0xC000_0094].contains(&code) {
                    return 0;
                }
                let basis = GetModuleHandleA(core::ptr::null());
                let (eip, esp) = (*c.add(46) as usize, *c.add(49) as usize);
                eprintln!("ABSTURZ {code:08x} bei {:x}, Zugriff {} auf {:08x}, Register {:x?}", eip.wrapping_sub(basis), *r.add(5), *r.add(6), core::slice::from_raw_parts(c.add(39), 7));
                let oben: usize;
                core::arch::asm!("mov {}, fs:[4]", out(reg) oben);
                let mut z = String::new();
                for i in (esp..oben.min(esp + 24_000)).step_by(4) {
                    let v = (*(i as *const usize)).wrapping_sub(basis);
                    if (0x1000..0x0200_0000).contains(&v) {
                        z += &format!(" {v:x}");
                    }
                }
                eprintln!("STAPEL{z}");
                std::process::exit(78);
            }
        }
        // SAFETY: Die Funktion lebt so lange wie der Prozess.
        unsafe { AddVectoredExceptionHandler(1, falle) };
    }

    #[cfg(target_pointer_width = "32")]
    static MIT_POOL: kern::Plattform = kern::Plattform {
        bereich_holen: |n| kern::bereichspool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
        bereich_frei: |p, n| assert!(kern::bereichspool::bereich_frei(p as usize, n), "Bereich nicht aus dem Pool"),
        ..kern::PC
    };

    /// Nimmt sich immer wieder Platz, den das Programm abgeben muss, und sieht
    /// nach, ob dort jemand anderes schreibt.
    #[cfg(target_pointer_width = "32")]
    fn stoeren() {
        let mut z = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() | 1;
        let mut zufall = move |bis: usize| {
            z ^= z << 13;
            z ^= z >> 17;
            z ^= z << 5;
            z as usize % bis
        };
        let (mut da, mut mal) = (Vec::<(usize, usize)>::new(), 0);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1 + zufall(150) as u64));
            let n = (256 + zufall(12) * 256) * 1024;
            let ort = kern::bereichspool::bereich_holen(n).or_else(|| {
                (0..3).any(|_| kern::prozess::heap_abgeben_test(n)).then(|| kern::bereichspool::bereich_holen(n)).flatten()
            });
            if let Some(ort) = ort {
                // SAFETY: eben geholt.
                unsafe { core::ptr::write_bytes(ort as *mut u8, 0xAA, n) };
                da.push((ort, n));
                mal += 1;
                if mal % 50 == 0 {
                    println!("Pool: {mal}-mal gestört, {:?}", kern::bereichspool::stand());
                }
            }
            while !da.is_empty() && (ort.is_none() || zufall(3) == 0) {
                let (ort, n) = da.swap_remove(zufall(da.len()));
                // SAFETY: gehört noch uns.
                let s = unsafe { core::slice::from_raw_parts_mut(ort as *mut u8, n) };
                if let Some(i) = s.iter().position(|&b| b != 0xAA) {
                    println!("FREMD GESCHRIEBEN bei {i} von {n}: {:02x?}", &s[i..(i + 32).min(n)]);
                    std::process::exit(77);
                }
                s.fill(0x55);
                assert!(kern::bereichspool::bereich_frei(ort, n));
            }
        }
    }

    #[cfg(target_pointer_width = "32")]
    fn c(f: fn()) {
        use std::time::{Duration, Instant};
        static AUFTRAG: Mutex<Option<fn()>> = Mutex::new(None);
        static ERGEBNIS: Mutex<Option<Result<usize, String>>> = Mutex::new(None);
        fn start() {
            unsafe extern "C" {
                fn ns_programm_daten_start() -> usize;
            }
            // SAFETY: einziges laufendes NetSurf-Programm (NACHEINANDER).
            let n = unsafe { ns_programm_daten_start() };
            let f = AUFTRAG.lock().unwrap().take().expect("Auftrag");
            let r = std::panic::catch_unwind(f).map(|()| n).map_err(|e| {
                e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()
            });
            if std::env::var_os("NS_STAPEL").is_some() {
                let (oben, unten): (usize, usize);
                // SAFETY: Windows, 32 Bit: Im TEB stehen der Anfang des Stapels
                // und die tiefste je benutzte Seite (die Wache davor zählt mit).
                unsafe { core::arch::asm!("mov {}, fs:[4]", "mov {}, fs:[8]", out(reg) oben, out(reg) unten) };
                println!("STAPEL {} KB", (oben - unten) / 1024);
            }
            *ERGEBNIS.lock().unwrap() = Some(r);
        }
        // (NS_HEAP: KB, um eine Seite wie am Board zu laden)
        static EINTRAG: std::sync::LazyLock<kern::ProgrammEintrag> = std::sync::LazyLock::new(|| {
            let heap_kb = std::env::var("NS_HEAP").ok().and_then(|v| v.parse().ok()).unwrap_or(128 * 1024);
            // (NS_STAPEL: KB; am Board sind es 384)
            let stapel_kb = std::env::var("NS_STAPEL").ok().and_then(|v| v.parse().ok()).unwrap_or(2048);
            kern::ProgrammEintrag { name: "netsurf_test", heap_kb, bild_kb: 0, stapel_kb, start }
        });
        let _a = allein();
        // NS_POOL (MB): Der Bereich kommt wie am Board aus einem Pool, und das
        // System nimmt dem Programm unterwegs Platz weg und gibt ihn zurück
        let pool: Option<usize> = std::env::var("NS_POOL").ok().and_then(|v| v.parse().ok());
        kern::init(if pool.is_some() { &MIT_POOL } else { &kern::PC }, kolibri::PROGRAMME);
        if let Some(mb) = pool {
            let n = mb << 20;
            kern::bereichspool::anlegen(Vec::leak(vec![0u64; n / 8 + 8]).as_ptr() as usize, n);
        }
        *AUFTRAG.lock().unwrap() = Some(f);
        *ERGEBNIS.lock().unwrap() = None;
        let pid = kern::starte(&EINTRAG).expect("Programm startet");
        if pool.is_some() {
            std::thread::spawn(stoeren);
        }
        absturz_zeigen();
        // NS_AUSFALL (n): Nach zwei Sekunden scheitert eine von n Anfragen um
        // Speicher, und Freigegebenes wird unbrauchbar gemacht
        if let Some(n) = std::env::var("NS_AUSFALL").ok().and_then(|v| v.parse::<usize>().ok()) {
            kern::heap::TEST_GIFT.store(true, std::sync::atomic::Ordering::Relaxed);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                kern::heap::TEST_AUSFALL.store(n, std::sync::atomic::Ordering::Relaxed);
            });
        }
        let t = Instant::now();
        loop {
            kern::aufraeumen();
            if let Some(e) = kern::ende_von(pid) {
                let r = ERGEBNIS.lock().unwrap().take();
                match r {
                    Some(Ok(n)) => assert!(n > 0, "Abschnitt der statischen Daten leer"),
                    Some(Err(m)) => panic!("im Programm: {m}"),
                    None => panic!("Programm endete ohne Ergebnis: {e:?}"),
                }
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(120), "Programm endet nicht");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn html_wird_zum_dom() {
        c(html_wird_zum_dom_innen);
    }

    fn html_wird_zum_dom_innen() {
        let html = "<!DOCTYPE html><html><head><title>Test</title></head><body>\
                    <h1>Überschrift</h1><p>Eins <b>fett</b></p><p>Zwei &amp; drei</p>\
                    <ul><li>a<li>b<li>c</ul></body></html>";
        assert_eq!(html_elemente(html, "p"), Some(2));
        assert_eq!(html_elemente(html, "li"), Some(3), "implizit geschlossene <li>");
        // html, head, title, body, h1, p, b, p, ul, li×3
        assert_eq!(html_elemente(html, "*"), Some(12));
        // fehlerhaftes HTML wird wie im Browser repariert
        assert_eq!(html_elemente("<p>offen<div>x", "p"), Some(1));
        assert_eq!(html_elemente("<p>offen<div>x", "html"), Some(1));
    }

    #[test]
    fn css_wird_geparst() {
        c(css_wird_geparst_innen);
    }

    /// Extremtest 07.12.: Scheitert die Stilauswahl eines Knotens nach dem
    /// Holen des Bloom-Filters seines Elternknotens (Speichermangel), gab
    /// libcss den geliehenen Filter frei; beim Löschen des Elternknotens
    /// folgte die zweite Freigabe (am Board Abstürze im Browser, am PC ein
    /// Kreis im Heap). Der Heap des Programms (32 Bit) erkennt doppelte
    /// Freigaben und lehnt sie ab – hier darf es keine geben.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn css_auswahl_fehlerpfad_ohne_doppelte_freigabe() {
        c(css_auswahl_fehlerpfad_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn css_auswahl_fehlerpfad_innen() {
        let vorher = kern::heap::abgelehnte_freigaben();
        // SAFETY: reine C-Probe ohne Zeiger von hier.
        let r = unsafe { ns_probe_css_auswahl_fehler() };
        assert_eq!(r, 0, "Ablauf der Probe");
        assert_eq!(kern::heap::abgelehnte_freigaben() - vorher, 0, "doppelte Freigabe im Fehlerpfad der Stilauswahl");
    }

    /// Extremtest 12.12. (Board): bei vollem Speicher gab der Browser NULL
    /// als Statustext an die Oberfläche weiter (strcmp(NULL) in
    /// fbtk_set_text). Die Probe füllt den Heap und setzt den Status.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn status_ohne_speicher_kein_null() {
        c(status_ohne_speicher_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn status_ohne_speicher_innen() {
        // SAFETY: reine C-Probe ohne Zeiger von hier.
        let r = unsafe { ns_probe_status_ohne_speicher() };
        assert_eq!(r, 0, "1 = NULL an die Oberfläche, 2 = Heap nicht voll");
    }

    fn css_wird_geparst_innen() {
        let klein = css_groesse("p { color: red }").unwrap();
        let gross = css_groesse("p { color: red } h1, h2 { font-size: 2em; margin: 0 auto } a:hover { text-decoration: underline }").unwrap();
        assert!(gross > klein, "{gross} > {klein}");
        // ungültige Deklarationen werden (wie im Browser) übersprungen
        assert!(css_groesse("p { color: ; } } {").is_ok());
    }

    /// 64 Bit (ohne Programm-Modus): NetSurf lässt sich in einem Prozess
    /// nur einmal starten (Tabellen wie `guit` bleiben gesetzt; STATUS B1
    /// „Neustart“). Jeder Test mit einem Prüflauf startet sich deshalb als
    /// eigener Kindprozess: true = im Elternprozess (Kind lief erfolgreich,
    /// Test endet), false = im Kind. 32 Bit: zurückgespielte Daten, kein
    /// Kindprozess nötig.
    fn im_eigenen_prozess(name: &str) -> bool {
        im_eigenen_prozess_mit(name, &[])
    }

    /// … mit diesen Umgebungsvariablen im Kindprozess
    fn im_eigenen_prozess_mit(name: &str, umgebung: &[(&str, &str)]) -> bool {
        // 32 Bit: jeder Test ist ein neuer Programmstart (siehe c())
        if cfg!(target_pointer_width = "32") || std::env::var_os("NS_EINZELN").is_some() {
            return false;
        }
        let aus = std::process::Command::new(std::env::current_exe().expect("Testprogramm"))
            .args([&format!("tests::{name}"), "--exact", "--test-threads=1", "--nocapture", "--include-ignored"])
            .env("NS_EINZELN", "1")
            .envs(umgebung.iter().copied())
            .output()
            .expect("Kindprozess");
        let text = format!("{}{}", String::from_utf8_lossy(&aus.stdout), String::from_utf8_lossy(&aus.stderr));
        assert!(aus.status.success() && text.contains("1 passed"), "{name} im Kindprozess:\n{text}");
        // Ausgaben des Kindes (nur sichtbar mit --nocapture)
        print!("{text}");
        true
    }

    /// data:-URL mit vollständig prozentkodiertem Inhalt (Skripte enthalten
    /// Zeichen wie `%`, `#`, `+`, die sonst falsch ankämen).
    fn data_url(html: &str) -> String {
        let mut u = String::from("data:text/html;charset=utf-8,");
        for b in html.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                u.push(b as char);
            } else {
                u.push_str(&format!("%{b:02X}"));
            }
        }
        u
    }

    fn ressourcen() {
        let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into());
        // Pfade ohne Laufwerk (':' trennt die Einträge), gleiches Laufwerk
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        // ohne abschliessenden Schrägstrich (stat der MSVC-Laufzeit)
        assert!(c_umgebung("NETSURF_RES1", &format!("{}/erzeugt/res", ohne_lw(&q))));
        assert!(c_umgebung("NETSURF_RES2", &format!("{}/netsurf/frontends/framebuffer/res", ohne_lw(&q))));
        assert!(c_umgebung("LANGUAGE", "de"));
        // eigene Ressourcen (Startseite, Suchanbieter)
        let res = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("res");
        assert!(c_umgebung("NETSURF_RES3", &ohne_lw(&res.to_string_lossy())));
    }

    /// B7: Skripte der Seite laufen in QuickJS und ändern das DOM (vor dem
    /// Layout), Ereignisse, Timer, Promise-Aufträge, console, Fehler.
    /// Kleiner HTTP-Prüfserver: Pfad → (Kopfzeilen, Inhalt); POST-Inhalt
    /// kommt bei „/post“ als Antwort zurück.
    fn pruefserver(antworten: fn(&str) -> (u16, &'static str, String)) -> u16 {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut kopf = Vec::new();
                    let mut b = [0u8; 1];
                    while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                        kopf.push(b[0]);
                    }
                    let k = String::from_utf8_lossy(&kopf).to_string();
                    let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let laenge = k.lines().find_map(|z| z.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    let mut rumpf = vec![0u8; laenge];
                    let _ = s.read_exact(&mut rumpf);
                    let (status, zusatz, inhalt) = if pfad == "/post" {
                        (200, "Content-Type: text/plain\r\n", format!("erhalten:{}", String::from_utf8_lossy(&rumpf)))
                    } else if pfad == "/cookie" {
                        // Cookies der Anfrage zurück
                        let c = k.lines().find_map(|z| z.strip_prefix("Cookie:").or_else(|| z.strip_prefix("cookie:"))).unwrap_or("").trim().to_string();
                        (200, "Content-Type: text/plain\r\n", format!("cookies:{c}"))
                    } else if pfad == "/setzen" {
                        (200, "Content-Type: text/plain\r\nSet-Cookie: srv=2; Path=/\r\n", "gesetzt".into())
                    } else {
                        antworten(&pfad)
                    };
                    let _ = s.write_all(format!("HTTP/1.0 {status} X\r\n{zusatz}Content-Length: {}\r\n\r\n{inhalt}", inhalt.len()).as_bytes());
                });
            }
        });
        port
    }

    /// B7: fetch und XMLHttpRequest über NetSurfs Abruf – JSON, Status 404,
    /// POST mit Inhalt, XHR mit responseType „json“, fremde Herkunft nur mit
    /// Access-Control-Allow-Origin; das Ergebnis ändert die Seite.
    #[test]
    fn javascript_fetch_xhr() {
        c(javascript_fetch_xhr_innen);
    }

    fn javascript_fetch_xhr_innen() {
        if im_eigenen_prozess("javascript_fetch_xhr") {
            return;
        }
        ressourcen();
        js_konsole(true);
        // fremde Herkunft (anderer Port)
        let fremd = pruefserver(|pfad| match pfad {
            "/offen" => (200, "Content-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\n", "frei".into()),
            _ => (200, "Content-Type: text/plain\r\n", "geheim".into()),
        });
        FREMD.store(fremd, std::sync::atomic::Ordering::Relaxed);
        static FREMD: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
        let port = pruefserver(|pfad| match pfad {
            "/daten.json" => (200, "Content-Type: application/json\r\n", r#"{"wert":42,"text":"Grüße"}"#.into()),
            "/langsam.png" => {
                // DOMContentLoaded wartet nicht auf das Bild
                std::thread::sleep(std::time::Duration::from_millis(1500));
                (200, "Content-Type: image/png\r\n", "x".into())
            }
            "/" => {
                let f = FREMD.load(std::sync::atomic::Ordering::Relaxed);
                (
                    200,
                    "Content-Type: text/html; charset=utf-8\r\n",
                    format!(
                        r#"<html><body style="margin:0;background:white"><div id="z" style="width:200px;height:100px;background:red">x</div>
<img src="/langsam.png" width="10" height="10">
<script>
let dclZeit = -1;
document.addEventListener('DOMContentLoaded', () => {{ dclZeit = performance.now(); console.log('dcl frueh', dclZeit < 1000, document.readyState); }});
window.addEventListener('load', () => console.log('load nach dcl', dclZeit >= 0, document.readyState));
fetch('/daten.json').then(r => {{ console.log('fetch', r.status, r.ok, r.headers.get('content-type')); return r.json(); }})
  .then(j => {{ console.log('json', j.wert, j.text); const z = document.getElementById('z'); z.textContent = j.wert; z.style.background = 'lime'; }});
fetch('/fehlt').then(r => console.log('404', r.status, r.ok));
fetch('/post', {{ method: 'POST', body: 'a=1&b=2' }}).then(r => r.text()).then(t => console.log('post', t));
const x = new XMLHttpRequest();
x.responseType = 'json';
x.onload = () => console.log('xhr', x.status, x.response.wert, x.readyState);
x.open('GET', '/daten.json');
x.send();
fetch('http://127.0.0.1:{f}/offen').then(r => r.text()).then(t => console.log('cors', t));
fetch('http://127.0.0.1:{f}/zu').then(r => r.text()).then(t => console.log('FALSCH: gelesen', t)).catch(e => console.log('cors blockiert', e instanceof TypeError));
fetch('/x', {{ method: 'TRACE' }}).catch(e => console.log('methode', e.message));
fetch('http://127.0.0.1:{f}/offen', {{ method: 'PUT' }}).catch(e => console.log('methode', e.message));
document.cookie = 'js=1; path=/';
fetch('/setzen').then(r => r.text()).then(() => {{
  console.log('doc.cookie', document.cookie.split('; ').sort().join(','));
  return fetch('/cookie');
}}).then(r => r.text()).then(t => console.log('server', t.replace('cookies:', '').split(/;\s*/).sort().join(',')));
</script></body></html>"#
                    ),
                )
            }
            _ => (404, "Content-Type: text/plain\r\n", "fehlt".into()),
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 4000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in [
            "log: fetch 200 true application/json",
            "log: json 42 Grüße",
            "log: 404 404 false",
            "log: post erhalten:a=1&b=2",
            "log: xhr 200 42 4",
            "log: cors frei",
            "log: cors blockiert true",
            "log: methode fetch: Methode TRACE nicht unterstützt",
            "log: methode fetch: PUT an fremde Herkunft nicht unterstützt",
            // Cookies: von JS gesetzt geht an den Server, vom Server gesetzt
            // sieht JS
            "log: doc.cookie js=1,srv=2",
            // DOMContentLoaded gleich nach dem Parsen – nicht erst nach dem
            // Bild, das 1,5 s braucht; load danach
            "log: dcl frueh true interactive",
            "log: load nach dcl true complete",
            "log: server js=1,srv=2",
        ] {
            assert!(k.contains(z), "fehlt in der Konsole: {z}");
        }
        assert!(!k.contains("FALSCH"), "{k}");
        // das Ergebnis des Abrufs hat die Seite geändert (grün)
        let px = bild.px[50 * bild.breite as usize + 100] & 0xFF_FFFF;
        assert_eq!(px, 0x00_FF00, "Block nach fetch grün");
    }

    /// fetch und XMLHttpRequest an die eigene Herkunft: eigene Köpfe, JSON als
    /// Rumpf, PUT, PATCH und DELETE. Köpfe, die nur der Browser setzt, bleiben
    /// weg; ein Zeilenende im Wert schmuggelt keinen dazu.
    #[test]
    fn fetch_eigene_koepfe() {
        c(fetch_eigene_koepfe_innen);
    }

    fn fetch_eigene_koepfe_innen() {
        if im_eigenen_prozess("fetch_eigene_koepfe") {
            return;
        }
        ressourcen();
        js_konsole(true);
        // antwortet mit dem, was ankam: Methode, eigene Köpfe, Rumpf
        let (port, log) = mitschreibender_server(|anfrage| {
            let (kopf, rumpf) = anfrage.split_once("\r\n\r\n").unwrap_or((anfrage, ""));
            let inhalt = if kopf.starts_with("GET / ") {
                r#"<html><body><script>
const z = (n) => (r) => r.text().then((t) => console.log(n, r.status, t));
const json = JSON.stringify({ a: 'ü', b: [1, 2] });
fetch('/a', { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Eigen': ' ja ', Cookie: 'x=1', Host: 'anders' }, body: json }).then(z('A'));
fetch('/b', { method: 'PUT', body: 'text' }).then(z('B'));
fetch('/c', { method: 'DELETE', headers: new Headers([['Authorization', 'Bearer t']]) }).then(z('C'));
fetch('/d', { headers: { 'X-Eigen': 'nur Kopf' } }).then(z('D'));
fetch('/e', { headers: { 'X-Eigen': 'a\r\nX-Zwei: b' } }).catch((e) => console.log('E', e instanceof TypeError));
const falsch = '\u0001PUT\nX-Eigen: geschmuggelt\r\n\r\nrest';
fetch('/f', { method: 'POST', body: falsch }).then(z('F'));
fetch('/g', { method: 'POST', body: '\u0001' }).then(z('G'));
fetch(`http://localhost:${location.port}/fremd`, { method: 'POST', headers: { 'X-Eigen': 'nein' }, body: falsch }).catch(() => console.log('H'));
const x = new XMLHttpRequest();
x.onload = () => console.log('X', x.status, x.responseText);
x.open('PATCH', '/x'); x.setRequestHeader('X-Eigen', 'xhr'); x.send(new URLSearchParams({ q: 'a b' }));
</script></body></html>"#
                    .to_string()
            } else {
                let mut zeilen: Vec<String> = kopf.lines().skip(1).map(|z| z.to_lowercase()).filter(|z| ["content-type", "x-", "authorization", "cookie"].iter().any(|k| z.starts_with(k))).collect();
                zeilen.dedup();
                format!("{} [{}] {rumpf}", kopf.split(' ').next().unwrap_or(""), zeilen.join("|"))
            };
            let typ = if kopf.starts_with("GET / ") { "text/html" } else { "text/plain" };
            format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}; charset=utf-8\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len())
        });
        let (r, _) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 3000, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        for z in [
            "log: A 200 POST [content-type: application/json|x-eigen: ja] {\"a\":\"ü\",\"b\":[1,2]}",
            "log: B 200 PUT [content-type: text/plain;charset=utf-8] text",
            "log: C 200 DELETE [authorization: bearer t] ",
            "log: D 200 GET [x-eigen: nur kopf] ",
            "log: E true",
            "log: X 200 PATCH [x-eigen: xhr|content-type: application/x-www-form-urlencoded;charset=utf-8] q=a+b",
            // Ein Rumpf ist nur ein Rumpf, auch wenn er wie unser Paket aussieht
            "log: F 200 POST [content-type: application/x-www-form-urlencoded] \u{1}PUT\nX-Eigen: geschmuggelt\r\n\r\nrest",
            "log: G 200 POST [content-type: application/x-www-form-urlencoded] \u{1}",
            "log: H",
        ] {
            assert!(k.contains(z), "fehlt in der Konsole: {z}\n{k}");
        }
        let l = log.lock().unwrap();
        let fremd = l.iter().find(|a| a.contains("/fremd ")).expect("Abruf an die fremde Herkunft");
        let (kopf, rumpf) = fremd.split_once("\r\n\r\n").unwrap();
        assert!(kopf.starts_with("POST ") && !kopf.contains("X-Eigen") && rumpf.starts_with('\u{1}'), "{fremd}");
    }

    /// history.pushState: neue Adresse ohne Neuladen (Verweise und Abrufe
    /// beziehen sich darauf, eine fremde Herkunft geht nicht); Zurück und Vor der
    /// Werkzeugleiste wechseln zuerst zwischen den Einträgen der Seite.
    #[test]
    fn verlauf_der_seite() {
        c(verlauf_der_seite_innen);
    }

    fn verlauf_der_seite_innen() {
        if im_eigenen_prozess("verlauf_der_seite") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let (port, log) = mitschreibender_server(|anfrage| {
            let inhalt = if anfrage.starts_with("GET / ") {
                r#"<html><body style="background:#0f0"><script>
const wo = () => location.pathname + location.search + location.hash, n = history.length;
onpopstate = (e) => console.log('pop', e.state && e.state.n, wo(), history.length - n);
onload = () => setTimeout(() => {
  history.replaceState({ n: 0 }, '', '?q=1');
  history.pushState({ n: 1 }, '', '/a/eins');
  history.pushState({ n: 2 }, '', 'zwei?x#y');
  console.log('neu', wo(), history.state.n, history.length - n, document.URL === location.href);
  for (const u of ['http://127.0.0.1:1/', 'https://example.org/'])
    try { history.pushState(null, '', u); console.log('ging'); } catch (e) { console.log('fremd', wo()); }
  fetch('daten');
}, 100);
setTimeout(() => history.go(-2), 3400);
</script></body></html>"#
            } else {
                "ok"
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len())
        });
        // Zurück, Vor
        assert!(c_umgebung("NS_TEST_EINGABE", "1800:22:20;2600:63:20"));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 4500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "verlauf_der_seite");
        let k = js_konsole(true);
        println!("{k}");
        let zeilen: Vec<&str> = k.lines().filter(|z| z.starts_with("log: ")).collect();
        assert_eq!(
            zeilen,
            [
                "log: neu /a/zwei?x#y 2 2 true",
                "log: fremd /a/zwei?x#y",
                "log: fremd /a/zwei?x#y",
                "log: pop 1 /a/eins 2",
                "log: pop 2 /a/zwei?x#y 2",
                "log: pop 0 /?q=1 2",
            ]
        );
        let l = log.lock().unwrap();
        assert_eq!(l.iter().filter(|a| a.starts_with("GET / ")).count(), 1, "nicht neu geladen");
        assert!(l.iter().any(|a| a.starts_with("GET /a/daten ")), "Abruf bezieht sich auf die neue Adresse");
        // K270: Seiten verlangen HTML, Skripte und Bilder nehmen alles
        let annahme = |anfang: &str| l.iter().find(|a| a.starts_with(anfang)).and_then(|a| a.lines().find(|z| z.starts_with("Accept: "))).map(str::to_string);
        assert_eq!(annahme("GET / ").as_deref(), Some("Accept: text/html,application/xhtml+xml,*/*;q=0.8"));
        assert_eq!(annahme("GET /a/daten ").as_deref(), Some("Accept: */*"));
    }

    /// 22.12.: Ein Skript baut die Seite um, während der Server auf ein Bild
    /// noch gar nicht geantwortet hat – danach ist die Seite trotzdem fertig,
    /// „Lädt …“ verschwindet. Einmal bleibt das Bild, einmal entfernt es das
    /// Skript.
    #[test]
    fn umbau_mit_wartendem_bild() {
        if !im_eigenen_prozess("umbau_mit_wartendem_bild") {
            c(umbau_mit_bild::<false>);
        }
    }

    #[test]
    fn umbau_entfernt_wartendes_bild() {
        if !im_eigenen_prozess("umbau_entfernt_wartendes_bild") {
            c(umbau_mit_bild::<true>);
        }
    }

    fn umbau_mit_bild<const ENTFERNEN: bool>() {
        ressourcen();
        let port = pruefserver(|pfad| match pfad {
            "/langsam.png" => {
                // die Antwort beginnt erst nach dem Umbau der Seite
                std::thread::sleep(std::time::Duration::from_millis(1200));
                (200, "Content-Type: image/png\r\n", "x".into())
            }
            _ => {
                let weg = if pfad == "/weg" { "document.getElementById('b').remove();" } else { "" };
                (
                    200,
                    "Content-Type: text/html; charset=utf-8\r\n",
                    format!(
                        r#"<html><body style="margin:0;background:white"><div id="z" style="width:200px;height:100px;background:red"></div>
<img id="b" src="/langsam.png" width="10" height="10">
<script>setTimeout(() => {{ document.getElementById('z').style.background = 'lime'; {weg} }}, 400);</script></body></html>"#
                    ),
                )
            }
        });
        let vorher = neu_layouts();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/{}", if ENTFERNEN { "weg" } else { "" }), 480, 320, 2600, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        assert!(neu_layouts() > vorher, "Seite umgebaut");
        let px = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        // die Leiste „Lädt …“ läge unter der Werkzeugleiste (y 40–60)
        assert_eq!((px(100, 50), px(400, 50)), (0x00_FF00, 0xFF_FFFF), "Leiste weg (Bild entfernt: {ENTFERNEN})");
    }

    // Cookie-Fix in urldb.c: Test nur lokal (build.rs, urldb_kopie)
    #[cfg(ns_cookie_fix)]
    include!("cookie_fix_test.local.rs");

    /// B7: Masse aus dem Layout – getBoundingClientRect, offset*/client*,
    /// getComputedStyle, display:none und entfernte Knoten (0, kein Absturz),
    /// scrollTo/scrollIntoView, normalize.
    #[test]
    fn javascript_masse() {
        c(javascript_masse_innen);
    }

    /// Q3: `<script type="module">` (und Import-Maps) überspringen wie ein
    /// Browser ohne ES-Module – vorher „SyntaxError: Unexpected token '{'“
    /// bei `import`; `nomodule`-Skripte laufen.
    #[test]
    fn module_skripte_uebersprungen() {
        c(module_skripte_innen);
    }

    /// Q3 Schritt 2: häufig fehlende APIs der Testseiten – `new Image()`,
    /// `performance.timing`, `document.implementation.hasFeature`.
    #[test]
    fn fehlende_apis_schritt2() {
        c(fehlende_apis_innen);
    }

    fn fehlende_apis_innen() {
        if im_eigenen_prozess("fehlende_apis_schritt2") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body><p>a</p><script>
const i = new Image(10, 20);
console.log('bild', i.tagName, i.getAttribute('width'), i.getAttribute('height'));
console.log('timing', typeof performance.timing.responseStart, performance.timing.responseStart > 0, performance.navigation.type);
console.log('feature', document.implementation.hasFeature('HTML', '1.0'));
const p = document.querySelector('p');
new ResizeObserver(e => console.log('resize', e.length, e[0].target === p, e[0].contentRect.width > 0)).observe(p);
new IntersectionObserver(e => console.log('schnitt', e[0].isIntersecting, e[0].intersectionRatio)).observe(p);
</script></body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 320, 200, 1500, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: bild IMG 10 20", "log: timing number true 0", "log: feature true", "log: resize 1 true true", "log: schnitt true 1"] {
            assert!(k.contains(z), "{z} fehlt in {k}");
        }
        assert!(!k.contains("Error"), "keine Fehler: {k}");
    }

    /// Q3 Schritt 5: `document.currentScript` – im externen Skript sein
    /// `<script>`-Element (Bundler bestimmen damit ihren Pfad, sonst
    /// „chunk path empty but not in a worker“), im Inline-Skript null.
    #[test]
    fn current_script() {
        c(current_script_innen);
    }

    fn current_script_innen() {
        if im_eigenen_prozess("current_script") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let port = pruefserver(|pfad| match pfad {
            "/teil.js" => (
                200,
                "Content-Type: application/javascript
",
                "const s = document.currentScript; console.log('extern', s && s.tagName, s && s.getAttribute('id'), s && s.getAttribute('src'));".into(),
            ),
            _ => (
                200,
                "Content-Type: text/html
",
                "<html><body><script id=\"t\" src=\"/teil.js\"></script><script>console.log('inline', document.currentScript);</script></body></html>".into(),
            ),
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 320, 200, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: extern SCRIPT t /teil.js", "log: inline null"] {
            assert!(k.contains(z), "{z} fehlt in {k}");
        }
    }

    /// Q3: die eigenen CSS-Eigenschaften gelten je Seite – eine neue Seite im
    /// Hauptfenster leert die Tabelle (Board 26.11.: nach der DuckDuckGo-App
    /// fehlte auf der nächsten Seite das Logo).
    #[test]
    fn css_variablen_je_seite() {
        c(css_variablen_je_seite_innen);
    }

    fn css_variablen_je_seite_innen() {
        if im_eigenen_prozess("css_variablen_je_seite") {
            return;
        }
        ressourcen();
        let b = data_url(r#"<html><head><style>.c { background: var(--x, #00ff00); width: 80px; height: 40px; }</style></head><body style="margin:0;background:white"><div class="c"></div></body></html>"#);
        let a = data_url(&format!(
            r#"<html><head><style>:root {{ --x: #000000; }}</style></head><body><script>setTimeout(function () {{ location.href = '{b}'; }}, 100);</script></body></html>"#
        ));
        let (r, bild) = lauf_mit(&a, 320, 200, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        let schwarz_block = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0).count();
        assert!(gruen >= 80 * 40 * 9 / 10, "Seite B mit Ersatzwert grün: {gruen} (schwarz {schwarz_block})");
    }

    /// Y3: abgerundete Ecken, Schatten, Grid als Spalten, Übergang springt
    /// auf den Endzustand (c/css_vorbereitung.c, c/ecken.c). Bild nach
    /// tests/erwartet/y3_css.png.
    #[test]
    fn y3_ecken_schatten_grid() {
        c(y3_ecken_schatten_grid_innen);
    }

    /// Y3: der umgeschriebene CSS-Text (c/css_vorbereitung.c) – Ecken,
    /// Schatten, Grid-Kinderregeln, verworfene Hilfseigenschaften.
    /// 32 Bit: malloc der C-Seite geht an den Programm-Heap (Programm-Modus).
    #[test]
    fn y3_css_umgeschrieben() {
        c(y3_css_umgeschrieben_innen);
    }

    fn y3_css_umgeschrieben_innen() {
        let css = ".k{border-radius:12px 12px 0 0;box-shadow:inset 0 0 2px #000, -2px 3px 4px rgb(0 0 0 / 50%) !important;columns:3}\n\
                   @media (min-width:10px){.g,.h > p{display:grid;grid-template-columns:1fr 2fr;gap:4px}}\n\
                   .r{border-radius:50%}.n{box-shadow:none}.f{grid-template-columns:repeat(auto-fill,minmax(120px,1fr))}\n\
                   :root{--hell:initial;--dunkel: }.v{color:var(--hell,#123)var(--dunkel,#456)}";
        let text = css_text(css);
        println!("{text}");
        for erwartet in [
            ".k{column-width:12px;column-count:auto;page-break-before:auto;page-break-after:avoid",
            "column-rule-style:dashed !important;column-gap:2px !important;column-rule-width:3px !important;orphans:5 !important;column-rule-color:rgba(0,0,0,0.5) !important",
            ".g,.h > p{display:flex;table-layout:fixed;counter-reset:fr 100 fr 200;outline-style:solid;outline-width:4px;vertical-align:baseline",
            ".r{column-width:auto;column-count:50",
            ".n{column-rule-style:none",
            ".f{counter-reset:fill 1 px 12000",
            // `initial` gilt als nicht gesetzt: der Ersatz
            ".v{color:#123",
        ] {
            assert!(text.contains(erwartet), "fehlt: {erwartet}\n{text}");
        }
        assert!(!text.contains("columns"), "Autor-Hilfseigenschaften verworfen\n{text}");
    }

    /// `calc()` mit verschiedenen Einheiten, `min()`, `max()`, `clamp()`, `env()`
    #[test]
    fn y3_rechnungen() {
        c(|| {
            for (alt, neu) in [
                ("calc(1rem + 4px)", "1.25rem"),
                ("calc(4px + 1em)", "1.25em"),
                ("calc(100vw - 32px)", "608px"),
                ("calc(1.375rem + 1.5vw)", "1.975rem"),
                // (eine Höhe, die der Inhalt überliefe: bleibt weg)
                ("calc(100vh - 60px)", "calc(100vh - 60px)"),
                ("min(100%, 20rem)", "20rem"),
                ("min(100%, 60rem)", "100%"),
                // (Prozent und Masse gemischt: verschlüsselt, das Layout rechnet)
                ("min(100% - 2rem, 60rem)", "1032281.000244%"),
                ("max(12px, 1rem)", "1rem"),
                ("calc(max(calc(1rem - 4px), 10px))", "0.75rem"),
                ("clamp(1rem, 2vw + 1rem, 3rem)", "1.8rem"),
                ("clamp(1rem, 1vw, 3rem)", "1rem"),
                ("CLAMP(1rem, 10vw, 3rem)", "3rem"),
                ("max(16px, env(safe-area-inset-left, 0px))", "16px"),
                ("clamp(1rem, 2rem)", "clamp(1rem, 2rem)"),
            ] {
                assert_eq!(css_text(&format!(".a{{width:{alt}}}")), format!(".a{{width:{neu};}}"), "{alt}");
            }
        });
    }

    /// Mit `float` oder `position: absolute` ordnen `flex` und `inline-flex` an
    /// wie ohne (`div` ist in `kaesten` absolut)
    #[test]
    fn y3_float_flex() {
        c(|| {
            if im_eigenen_prozess("y3_float_flex") {
                return;
            }
            ressourcen();
            kaesten(
                "y3_float_flex",
                ".f { display: flex; align-items: center; justify-content: center; width: 40px; height: 40px; background: #f00 } .f i { width: 20px; height: 20px }",
                &[
                    ("", "<div class=f><i class=b></i></div>", &[(3, 3, 'r'), (20, 20, 'b'), (37, 37, 'r')]),
                    ("", "<div class=f><i class=b></i></div>", &[(3, 3, 'r'), (20, 20, 'b'), (37, 37, 'r')]),
                    ("", "<div class=f style='display:inline-flex'><i class=b></i></div>", &[(3, 3, 'r'), (20, 20, 'b'), (37, 37, 'r')]),
                    ("", "<p class=f style='float:left;margin:0'><i class=b></i></p>", &[(3, 3, 'r'), (20, 20, 'b'), (37, 37, 'r')]),
                    ("", "<p class=f style='float:left;display:inline-flex;margin:0'><i class=b></i></p>", &[(3, 3, 'r'), (20, 20, 'b'), (37, 37, 'r')]),
                ],
            );
        });
    }

    /// `--x: var(--x, 1rem)` nennt sich selbst und gilt als nicht gesetzt: es
    /// gilt der Ersatz (Wikipedia, Grösse der Symbole im Kopf).
    #[test]
    fn y3_eigenschaft_nennt_sich_selbst() {
        c(|| {
            let css = css_text("html,.i{--g:var(--g,1rem)}.i{width:calc(var(--g,1rem) + 4px)}.x{width:var(--g,1rem)}");
            assert_eq!(css, ".i{width:1.25rem;}.x{width:1rem;}");
        });
    }

    /// Eigene Eigenschaften einer Regel gelten in ihr, die einer Abwandlung
    /// (`.kn--rot`) nur mit ihr.
    #[test]
    fn eigenschaften_je_regel() {
        c(eigenschaften_je_regel_innen);
    }

    fn eigenschaften_je_regel_innen() {
        let text = css_text(
            "/* a */ .kn{/* b */ --kn-g:#eee;--kn-r:6px 12px;padding:var(--kn-r);background-color:var(--kn-g)} .kn:hover{background-color:var(--kn-h,#ddd)}\n\
             .kn--rot{--kn-g:#f00;--kn-h:#c00} @media (min-width:9px){.kn--gross{--kn-r:8px 16px}}\n\
             .sch{--sch:0 0 #0000,0 1px 3px #111;box-shadow:var(--sch)} .sch-md{--sch:0 4px 6px #222;box-shadow:var(--sch)}\n\
             .kac{--kac-z:var(--kac-haken,auto);height:var(--kac-z);color:rgb(var(--kac-f))} .kac__bild{width:var(--kac-haken,50%)} .kac--klein{--kac-haken:7px;--kac-f:1,2,3}\n\
             .lis{background-color:rgb(var(--lis-f))} .lis--bunt{--lis-t:4,5,6} .lis--rot{--lis-f:var(--lis-t)}\n\
             .Kn_wurzel__a1{--km:#eee;background-color:var(--km)} .Kn_var-rot__b2{--km:#d00} .Kn_wurzel__a1:hover{color:var(--km)}",
        );
        println!("{text}");
        for erwartet in [
            ".kn{padding:6px 12px;background-color:#eee;}",
            ".kn:hover{background-color:#ddd;}",
            ".kn.kn--rot{background-color:#f00;}",
            ".kn.kn--rot:hover{background-color:#c00;}",
            "{.kn.kn--gross{padding:8px 16px;}",
            "column-rule-color:#111",
            ".sch-md{column-rule-style:dotted;column-gap:0;column-rule-width:4px",
            ".kac{height:auto;color:rgb(var(--kac-f));}",
            ".kac__bild{width:50%;}",
            ".kac.kac--klein{height:7px;color:rgb(1,2,3);}",
            ".lis.lis--rot{background-color:rgb(4,5,6);}",
            ".Kn_wurzel__a1.Kn_var-rot__b2{background-color:#d00;}",
        ] {
            assert!(text.contains(erwartet), "fehlt: {erwartet}\n{text}");
        }
    }

    /// Die gekürzte Namenliste (build.rs `zeichensatz_kopie`): alles, was die
    /// Bibliothek lesen kann, ist unter jedem Namen da, der Rest unbekannt.
    #[test]
    fn zeichensaetze() {
        unsafe extern "C" {
            fn parserutils_charset_mibenum_from_name(name: *const core::ffi::c_char, n: usize) -> u16;
        }
        for (name, soll) in [
            ("UTF-8", 106),
            ("utf8", 106),
            ("ISO-8859-1", 4),
            ("latin1", 4),
            ("iso_8859-15", 111),
            ("Latin-9", 111),
            ("ISO-8859-11", 4014),
            ("Windows-1252", 2252),
            ("cp1251", 2251),
            ("us-ascii", 3),
            ("UTF-16LE", 1014),
            ("UTF-32", 1017),
            ("Shift_JIS", 0),
            ("Big5", 0),
            ("gibtsnicht", 0),
        ] {
            // SAFETY: Zeiger und Länge passen zusammen, gelesen wird nur der Name
            let ist = unsafe { parserutils_charset_mibenum_from_name(name.as_ptr().cast(), name.len()) };
            assert_eq!(ist, soll, "{name}");
        }
    }

    fn y3_ecken_schatten_grid_innen() {
        unsafe extern "C" {
            fn ns_css_y3_stand(r: *mut u32, s: *mut u32, g: *mut u32, v: *mut u32);
        }
        if im_eigenen_prozess("y3_ecken_schatten_grid") {
            return;
        }
        ressourcen();
        let seite = data_url(
            r#"<html><head><style>
body { margin: 0; background: #ffffff }
.k { position: absolute; left: 10px; top: 10px; width: 100px; height: 60px; background: #0000ff; border-radius: 20px; border: 4px solid #000000 }
.o { position: absolute; left: 10px; top: 130px; width: 100px; height: 30px; background: #0000ff; border-radius: 12px 12px 0 0 }
.s { position: absolute; left: 150px; top: 10px; width: 60px; height: 40px; background: #00ff00; box-shadow: 8px 8px 0 #ff0000 }
.g { position: absolute; left: 10px; top: 90px; width: 240px; display: grid; grid-template-columns: repeat(3, 1fr); column-gap: 4px }
.g div { height: 20px }
.a { background: #ff00ff } .b { background: #00ffff } .c { background: #ffff00 }
.t { position: absolute; left: 260px; top: 10px; width: 40px; height: 40px; background: #800000 }
.m { position: absolute; left: 150px; top: 130px; width: 40px; height: 20px; background: #000080; columns: 3; orphans: 9 }
.w { position: absolute; left: 260px; top: 130px; width: 40px; height: 20px; background: #800000 }
.w.an { background: #008000 }
</style></head><body><div class="k"></div><div class="o"></div><div class="s"></div>
<div class="g"><div class="a"></div><div class="b"></div><div class="c"></div></div>
<div class="t" id="t" style="transition: background 3s"></div><div class="m"></div><div class="w an" id="w"></div>
<script>document.getElementById('t').style.background = '#008000';
setTimeout(function () { document.getElementById('w').className = 'w'; }, 200);</script></body></html>"#,
        );
        let (r, bild) = lauf_mit(&seite, 320, 240, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        let w = bild.breite;
        // Ursprung der Seite (über ihr liegt die Werkzeugleiste): oberer
        // schwarzer Rahmen der Box .k bei x = 60, linker bei dessen Mitte
        let oy = (0..bild.hoehe).find(|&y| bild.px[y * w + 60] & 0xFF_FFFF == 0).expect("Rahmen oben") - 10;
        let ox = (0..w).find(|&x| bild.px[(oy + 45) * w + x] & 0xFF_FFFF == 0).expect("Rahmen links") - 10;
        let px = |x: usize, y: usize| bild.px[(oy + y) * w + ox + x] & 0xFF_FFFF;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("y3_css.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        // Ecken: aussen weiss (dahinter), am Bogen der schwarze Rahmen, innen blau
        assert_eq!(px(10, 10), 0xFF_FFFF, "Ecke oben links ausserhalb des Bogens");
        assert_eq!(px(117, 77), 0xFF_FFFF, "Ecke unten rechts ausserhalb des Bogens");
        assert_eq!(px(60, 45), 0x00_00FF, "Mitte blau");
        assert_eq!(px(10, 45), 0x00_0000, "gerader Rahmen links");
        assert_eq!(px(16, 16), 0x00_0000, "Rahmen folgt dem Bogen");
        // nur oben abgerundet
        assert_eq!(px(10, 130), 0xFF_FFFF, "oben links rund");
        assert_eq!(px(10, 159), 0x00_00FF, "unten links eckig");
        // Schatten rechts unten, versetzt um 8 px
        assert_eq!(px(152, 12), 0x00_FF00, "Box grün");
        assert_eq!(px(214, 54), 0xFF_0000, "Schatten rot");
        assert_eq!(px(148, 8), 0xFF_FFFF, "kein Schatten oben links");
        // Grid: drei Spalten nebeneinander
        assert_eq!(px(40, 100), 0xFF_00FF, "Spalte 1");
        assert_eq!(px(130, 100), 0x00_FFFF, "Spalte 2");
        assert_eq!(px(220, 100), 0xFF_FF00, "Spalte 3");
        // Übergang: sofort der Endzustand
        assert_eq!(px(280, 30), 0x00_8000, "Endzustand des Übergangs");
        // columns/orphans des Autors verworfen (`column-gap` gilt fürs Raster): keine Ecken, kein Schatten
        assert_eq!(px(150, 130), 0x00_0080, "Mehrspalten-Angaben ohne Wirkung");
        // Klasse eines vorhandenen class-Attributs ersetzt (libdom-Kopie dom_element_kopie)
        assert_eq!(px(270, 140), 0x80_0000, "Klasse per Skript entfernt");
        let (mut ra, mut sc, mut gr, mut ve) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: Zähler aus c/css_vorbereitung.c.
        unsafe { ns_css_y3_stand(&mut ra, &mut sc, &mut gr, &mut ve) };
        assert!(ra >= 2 && sc >= 1 && gr >= 1 && ve >= 2, "Zähler: Radius {ra}, Schatten {sc}, Grid {gr}, verworfen {ve}");
    }

    /// Schatten mit Unschärfe laufen nach aussen weich aus (libcss verwarf
    /// die Unschärfe, helpers.c in build.rs)
    #[test]
    fn weicher_schatten() {
        c(weicher_schatten_innen);
    }

    fn weicher_schatten_innen() {
        if im_eigenen_prozess("weicher_schatten") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0; background: #fff } div { float: left; width: 150px; height: 80px; margin: 25px; background: #fff; border-radius: 12px } \
             .a { box-shadow: 0 2px 8px rgba(0,0,0,.25) } .b { box-shadow: 0 0 40px #000 } .c { box-shadow: 0 0 0 1px #ccc, 0 4px 12px rgba(0,0,0,.15) } .d { box-shadow: 0 0 0 3px #f00 } \
             .e { box-shadow: 0 20px 60px rgba(0,0,0,.4) }</style></head><body><div class=a></div><div class=b></div><div class=c></div><div class=d></div><div class=e></div></body></html>";
        let (r, bild) = lauf_mit(&data_url(html), 480, 460, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "weicher_schatten");
        // links neben .b, von aussen nach innen, ohne sichtbare Stufen
        let grau: Vec<u32> = (186..225).map(|x| bild.px[(40 + 65) * bild.breite + x] & 0xFF).collect();
        assert!(grau.windows(2).all(|g| g[0] >= g[1] && g[0] - g[1] < 10) && grau[0] > 245 && (115..150).contains(&grau[38]), "{grau:?}");
        // .c: der weiche, nicht der Ring davor; .d: ein Ring, rund wie der Kasten
        let px = |x: usize, y: usize| bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF;
        assert!(px(100, 238) & 0xFF < 0xF8 && px(100, 242) & 0xFF > px(100, 238) & 0xFF, "{:X} {:X}", px(100, 238), px(100, 242));
        assert_eq!([px(223, 190), px(221, 190), px(300, 236), px(300, 239), px(223, 153)], [0xFF_0000, 0xFF_FFFF, 0xFF_0000, 0xFF_FFFF, 0xFF_FFFF], "Ring");
        // in der Ecke von .a schimmert er neben dem Bogen durch, dort dunkler
        // als weiter weg
        let ecke = |i: usize| bild.px[(40 + 25 + 80 - 1 - i) * bild.breite + 25 + i] & 0xFF;
        assert!(ecke(0) > ecke(2) && ecke(2) < 0xF0 && ecke(10) == 0xFF, "{:?}", [0, 1, 2, 3, 4, 10].map(ecke));
    }

    /// Was in runden Ecken liegt, ist weich gerundet: Bilder, beschnittener
    /// Inhalt, Rahmen und Textstücke mit Hintergrund, auch über einem Verlauf
    #[test]
    fn runde_ecken() {
        c(runde_ecken_innen);
    }

    fn runde_ecken_innen() {
        if im_eigenen_prozess("runde_ecken") {
            return;
        }
        ressourcen();
        // 2 × 1 Punkte, blau und grün
        let foto = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='80' height='80'%3E%3Crect width='40' height='80' fill='%230000ff'/%3E%3Crect x='40' width='40' height='80' fill='%23008000'/%3E%3C/svg%3E";
        let html = format!(
            "<html><head><style>body {{ margin: 0; background: #fff }} .f {{ position: absolute; left: 10px; top: 10px; width: 80px; height: 80px; border-radius: 50% }} \
             .r {{ position: absolute; left: 110px; top: 10px; width: 72px; height: 72px; border-radius: 50%; border: 4px solid #ff0000 }} \
             .k {{ position: absolute; left: 210px; top: 10px; width: 120px; border-radius: 16px; overflow: hidden; background: #ffff00 }} .k b {{ display: block; height: 50px; background: #0000ff }} .k p {{ margin: 0; height: 30px }} \
             .t {{ position: absolute; left: 10px; top: 120px }} .t span {{ background: #ff00ff; border-radius: 9px; padding: 4px 12px; color: #ff00ff }} \
             .w img {{ width: 60px; height: 60px; border-radius: 50% }} .w {{ position: absolute; left: 130px; top: 110px }} \
             .b {{ position: absolute; left: 130px; top: 172px; margin: 0; width: 50px; height: 20px; border-left: 6px solid #0000ff; border-radius: 8px; background: #ffff00; color: #ff0000 }} \
             .g {{ position: absolute; left: 0; top: 200px; width: 340px; height: 20px; overflow: hidden }} .g div {{ width: 100040px; height: 100040px; border-radius: 50%; background: #ff0000 }} \
             .v {{ position: absolute; left: 210px; top: 110px; width: 120px; height: 80px; background: #00ffff }} .v div {{ margin: 10px; width: 100px; height: 60px; border-radius: 20px; background: #000 }}</style></head>\
             <body><img class=f src=\"{foto}\"><img class=r src=\"{foto}\"><div class=k><b></b><p></p></div><div class=t><span>Etikett</span></div><div class=v><div></div></div><a class=w><img src=\"{foto}\"></a><p class=b></p><div class=g><div></div></div></body></html>"
        );
        let (r, bild) = lauf_mit(&data_url(&html), 360, 260, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "runde_ecken");
        let px = |x: usize, y: usize| bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF;
        // rundes Foto: Ecke weiss, Mitte da, dazwischen ein weicher Rand
        assert_eq!([px(12, 12), px(87, 87), px(30, 50), px(70, 50)], [0xFF_FFFF, 0xFF_FFFF, 0x00_00FF, 0x00_8000], "Foto");
        let weich = (10..50).filter(|&x| px(x, 22) != 0xFF_FFFF && px(x, 22) != 0x00_00FF).count();
        assert!((1..=4).contains(&weich), "Kante des Fotos: {weich} Zwischentöne");
        // der Rahmen läuft rund mit
        assert_eq!([px(112, 12), px(150, 12), px(112, 50), px(123, 24), px(140, 50)], [0xFF_FFFF, 0xFF_0000, 0xFF_0000, 0xFF_0000, 0x00_00FF], "Rahmen");
        // Karte: oben schneidet sie das Bild, unten ihren Hintergrund
        assert_eq!([px(211, 11), px(328, 11), px(211, 88), px(240, 30), px(270, 80)], [0xFF_FFFF, 0xFF_FFFF, 0xFF_FFFF, 0x00_00FF, 0xFF_FF00], "Karte");
        // Etikett im Text
        let zeile = (100..160).find(|&y| px(40, y) == 0xFF_00FF).expect("Etikett");
        assert_eq!([px(10, zeile), px(16, zeile + 9)], [0xFF_FFFF, 0xFF_00FF], "Etikett");
        // neben den Ecken steht der Hintergrund des Vorfahren
        assert_eq!([px(221, 121), px(270, 150)], [0x00_FFFF, 0x00_0000], "über Farbe");
        // ein Bild im Text ebenso
        assert_eq!([px(131, 111), px(188, 168), px(145, 140), px(175, 140)], [0xFF_FFFF, 0xFF_FFFF, 0x00_00FF, 0x00_8000], "Bild im Text");
        // ein Balken nur links behält seine Farbe bis in die Ecken
        assert_eq!([px(130, 172), px(131, 182), px(133, 174), px(160, 182)], [0xFF_FFFF, 0x00_00FF, 0x00_00FF, 0xFF_FF00], "Balken");
        // der riesige Kreis (die Zahl seiner Eckpunkte lief über): nur seine
        // Ecke ist zu sehen, also nichts
        assert_eq!(px(40, 210), 0xFF_FFFF, "Riese");
    }

    fn module_skripte_innen() {
        if im_eigenen_prozess("module_skripte_uebersprungen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body><p>m</p>
<script type="importmap">{"imports":{"a":"./a.js"}}</script>
<script type="module">import{b}from"./b.js";export const x=1;console.log('modul lief');</script>
<script type="MODULE">import x from"./c.js";</script>
<script nomodule>console.log('nomodule lief');</script>
<script>console.log('klassisch lief');</script>
</body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 320, 200, 1500, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("log: nomodule lief") && k.contains("log: klassisch lief"), "{k}");
        assert!(!k.contains("log: modul lief"), "Modul lief: {k}");
        assert!(!k.contains("SyntaxError"), "kein Syntaxfehler mehr: {k}");
    }


    fn javascript_masse_innen() {
        if im_eigenen_prozess("javascript_masse") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><head><style>body{margin:0} #a{width:200px;height:100px;padding:10px;border:5px solid black;background:#ff0000;color:#0000ff;font-size:20px}</style></head>
<body><div id="a">x</div><div id="lang" style="height:3000px"></div><div id="b" style="height:20px">b</div><div style="height:1000px"></div><span id="w" style="display:none">w</span>
<script>
setTimeout(() => {
  const a = document.getElementById('a');
  const r = a.getBoundingClientRect();
  console.log('rechteck', r.x, r.y, r.width, r.height, r.right, r.bottom);
  console.log('offset', a.offsetWidth, a.offsetHeight, a.offsetLeft, a.offsetTop, 'client', a.clientWidth, a.clientHeight);
  const s = getComputedStyle(a);
  console.log('stil', s.display, s.width, s.height, s.color, s.backgroundColor, s.fontSize, s.getPropertyValue('position'));
  console.log('versteckt', document.getElementById('w').getBoundingClientRect().width, getComputedStyle(document.getElementById('w')).display);
  const weg = document.getElementById('lang');
  weg.remove();
  console.log('entfernt', weg.getBoundingClientRect().width, weg.offsetHeight);
  document.body.insertBefore(weg, document.getElementById('b'));
  console.log('fenster', innerWidth > 0, innerHeight > 0, scrollY);
  scrollTo(0, 500);
  console.log('gerollt', scrollY, document.documentElement.scrollTop);
  document.getElementById('b').scrollIntoView();
  console.log('ins bild', scrollY > 2500, Math.round(document.getElementById('b').getBoundingClientRect().top));
  const p = document.createElement('p');
  p.appendChild(document.createTextNode('a'));
  p.appendChild(document.createTextNode(''));
  p.appendChild(document.createTextNode('b'));
  p.normalize();
  console.log('normalize', p.childNodes.length, p.textContent);
}, 500);
</script></body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 2500, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in [
            "log: rechteck 0 0 230 130 230 130",
            "log: offset 230 130 0 0 client 220 120",
            "log: stil block 200px 100px rgb(0, 0, 255) rgb(255, 0, 0) 20px static",
            "log: versteckt 0 none",
            "log: entfernt 0 0",
            "log: fenster true true 0",
            "log: gerollt 500 500",
            "log: ins bild true 0",
            "log: normalize 1 ab",
        ] {
            assert!(k.contains(z), "fehlt in der Konsole: {z}");
        }
    }

    /// Q2.1: Schnelltippen wie auf der Bildschirmtastatur – in schnellen
    /// Folgen Zeichen aller Ebenen (auch ohne cp866 wie „¾“, „€“, „«“),
    /// Rück, Pfeile und Enter abwechselnd in die Adressleiste, ein Textfeld
    /// und ein Textfeld mit mehreren Zeilen; die Seite ändert bei jeder
    /// Eingabe ihr DOM (wie Suchvorschläge). Das Frontend muss normal enden
    /// und die Seite danach noch Skripte ausführen.
    #[test]
    fn schnelltippen() {
        c(schnelltippen_innen);
    }

    fn schnelltippen_innen() {
        if im_eigenen_prozess("schnelltippen") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let port = pruefserver(|_| {
            (
                200,
                "Content-Type: text/html; charset=utf-8\r\n",
                r#"<html><body style="margin:0;background:white">
<input id="q" style="display:block;margin:0;border:0;padding:0;width:300px;height:40px;font-size:24px;background:#eee">
<textarea id="t" style="display:block;margin:0;border:0;padding:0;width:300px;height:60px"></textarea>
<div id="aus"></div>
<script>
const q = document.getElementById('q'), t = document.getElementById('t'), aus = document.getElementById('aus');
let n = 0;
for (const f of [q, t]) f.addEventListener('input', () => {
  n++;
  aus.innerHTML = '<b>' + f.value.length + '</b> ' + f.value.replace(/&/g, '&amp;').replace(/</g, '&lt;');
});
setTimeout(() => console.log('lebt', n > 0, q.value.length >= 0, t.value.length >= 0), 13500);
</script></body></html>"#
                    .into(),
            )
        });
        // Zeichen der Bildschirmtastatur (alle Ebenen, CH und US)
        let zeichen: Vec<char> = "1234567890'^qwertzuiopü¨asdfghjklöä$<yxcvbnm,.-+\"*ç%&/()=?`QWERTZUIOPè!ASDFGHJKLéà£>YXCVBNM;:_\
             ¦@#°§¬|¢´~{}[]€\\«»¾·µ²³½¼¿¡ß !@#$%^&*()_+{}|:\"~<>?"
            .chars()
            .collect();
        let mut z: u64 = 0x2545_F491_4F6C_DD1D;
        let mut zufall = |m: usize| {
            z ^= z << 13;
            z ^= z >> 7;
            z ^= z << 17;
            (z % m as u64) as usize
        };
        // Text für NS_TEST_EINGABE: „;“, „\“ und Nicht-ASCII als \uXXXX
        let kodiert = |c: char| match c {
            ';' | '\\' => format!("\\u{:04x}", c as u32),
            c if c.is_ascii() => c.to_string(),
            c => format!("\\u{:04x}", c as u32),
        };
        let mut schritte = Vec::new();
        let mut t = 1200;
        // Ziele: Adressleiste, Textfeld (Seite ab y 40: 40–80), mehrzeilig (80–140)
        let ziele = [(300, 15, false), (100, 60, false), (100, 110, true)];
        for runde in 0..60 {
            let (x, y, enter) = ziele[runde % 3];
            schritte.push(format!("{t}:{x}:{y}"));
            for b in 0..3 {
                let mut s = String::new();
                for _ in 0..14 {
                    s += &match zufall(20) {
                        0 => "\\b".to_string(),
                        1 => "\\l".to_string(),
                        2 => "\\r".to_string(),
                        3 if enter => "\\n".to_string(),
                        _ => kodiert(zeichen[zufall(zeichen.len())]),
                    };
                }
                assert!(s.len() < 100, "Schritt zu lang: {s}");
                schritte.push(format!("{}:T:{s}", t + 60 + b * 40));
            }
            t += 200;
        }
        assert!(schritte.len() <= 256);
        assert!(c_umgebung("NS_TEST_EINGABE", &schritte.join(";")));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 15000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        assert!(k.contains("log: lebt true true true"), "Seite reagiert nach dem Tippen noch:\n{k}");
    }

    /// B7: Formulare mit Skript, per Tippen und Antippen bedient – „input“
    /// je Zeichen, „submit“ vor dem Abschicken (abbrechbar), value/focus()
    /// setzen NetSurfs Feld (Tippen ohne Antippen landet dort), select()
    /// lässt das nächste Zeichen alles ersetzen, abgebrochener Klick folgt
    /// dem Link nicht, checked/reset() ziehen NetSurfs Kästchen nach,
    /// submit() schickt ohne Ereignis ab. Das Neu-Layout nach der Eingabe
    /// zeigt die neue Höhe.
    #[test]
    fn javascript_formular() {
        c(javascript_formular_innen);
    }

    fn javascript_formular_innen() {
        if im_eigenen_prozess("javascript_formular") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        static ANFRAGEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        ANFRAGEN.lock().unwrap().clear();
        let port = pruefserver(|pfad| {
            ANFRAGEN.lock().unwrap().push(pfad.to_string());
            if pfad != "/" {
                return (200, "Content-Type: text/html\r\n", "<html><body style='background:#0000ff'>Ziel</body></html>".into());
            }
            (
                200,
                "Content-Type: text/html; charset=utf-8\r\n",
                r#"<html><body style="margin:0;background:white">
<form id="f" action="/ziel" method="get">
<input id="q" name="q" style="display:block;margin:0;border:0;padding:0;width:300px;height:40px;font-size:24px;background:#eee">
<input id="k" type="checkbox" name="k" style="display:block;margin:0;width:40px;height:40px">
<textarea id="t" name="t" style="display:block;margin:0;border:0;padding:0;width:300px;height:60px">vorgabe</textarea>
</form>
<a id="l" href="/weg" style="display:block;width:200px;height:40px;background:#ccc">link</a>
<div id="aus"></div>
<script>
const q = document.getElementById('q'), f = document.getElementById('f'), k = document.getElementById('k');
const t = document.getElementById('t'), aus = document.getElementById('aus');
let n = 0, runde = 0;
q.addEventListener('input', () => n++);
f.addEventListener('submit', (e) => {
  runde++;
  console.log('submit', runde, q.value, n, document.activeElement === q);
  e.preventDefault();
  if (runde === 1) { aus.style.cssText = 'height:50px;background:#00ff00'; q.select(); }
  if (runde === 2) setTimeout(() => {
    console.log('aus hoehe', aus.offsetHeight);
    f.reset();
    console.log('reset', JSON.stringify([q.value, t.value, k.checked]));
  }, 200);
});
document.getElementById('l').addEventListener('click', (e) => { e.preventDefault(); console.log('klick verhindert', location.pathname); });
k.addEventListener('click', () => console.log('kaestchen klick', k.checked));
k.addEventListener('change', () => console.log('kaestchen change', k.checked));
setTimeout(() => {
  q.value = 'vor'; q.focus();
  console.log('fokus', document.activeElement === q, q.value, q.defaultValue === '', t.value, t.defaultValue);
  t.value = 'neu'; console.log('textarea', t.value, t.defaultValue);
  k.checked = true; console.log('kaestchen', k.checked, k.defaultChecked);
}, 300);
setTimeout(() => f.submit(), 3000);
</script></body></html>"#
                    .into(),
            )
        });
        // Seite ab y 40 (Werkzeugleiste): q 40–80, k 80–120, t ab 120
        // Link 180–220. Tippen ohne Antippen (Fokus vom Skript), Eingabe,
        // „z“ ersetzt die Auswahl, Link antippen, Kästchen antippen.
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:T:abc\\n;1600:T:z\\n;2200:100:200;2600:20:100"));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 4500, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        let a = ANFRAGEN.lock().unwrap().clone();
        println!("{k}\nAnfragen {a:?}");
        for z in [
            "log: fokus true vor true vorgabe vorgabe",
            "log: textarea neu vorgabe",
            "log: kaestchen true false",
            "log: submit 1 vorabc 3 true",
            "log: submit 2 z 4 true",
            "log: aus hoehe 50",
            r#"log: reset ["","vorgabe",false]"#,
            "log: klick verhindert /",
            "log: kaestchen klick true",
            "log: kaestchen change true",
        ] {
            assert!(k.contains(z), "fehlt in der Konsole: {z}");
        }
        assert!(!k.contains("submit 3"), "submit() ohne Ereignis");
        assert!(!a.iter().any(|p| p == "/weg"), "abgebrochener Klick folgt dem Link nicht: {a:?}");
        assert!(a.iter().any(|p| p == "/ziel?q=&k=on&t=vorgabe"), "submit() schickt den zurückgesetzten Stand ab: {a:?}");
    }

    /// B7: Hilfen der Fensterumgebung – console.group/count, performance-
    /// Marken und -Messungen, matchMedia mit Hörer, XHR mit
    /// overrideMimeType (Bytes einzeln), document.cookie nur mit bekannten
    /// Merkmalen, fremde Herkunft mit Cookies nur mit genauer Freigabe und
    /// Allow-Credentials, AbortController stoppt einen langsamen Abruf,
    /// defaultValue, history.length und history.back() über NetSurfs
    /// Verlauf (Seite a → b → zurück auf a).
    #[test]
    fn javascript_fenster_hilfen() {
        c(javascript_fenster_hilfen_innen);
    }

    fn javascript_fenster_hilfen_innen() {
        if im_eigenen_prozess("javascript_fenster_hilfen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        static BESUCHE_A: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        BESUCHE_A.store(0, std::sync::atomic::Ordering::Relaxed);
        static HAUPT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
        static FREMD: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
        // fremde Herkunft (anderer Port, gleicher Rechner: bekommt die Cookies mit)
        let fremd = pruefserver(|pfad| {
            let herkunft = format!("http://127.0.0.1:{}", HAUPT.load(std::sync::atomic::Ordering::Relaxed));
            match pfad {
                "/stern" => (200, "Content-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\n", "x".into()),
                "/genau" => (200, Box::leak(format!("Content-Type: text/plain\r\nAccess-Control-Allow-Origin: {herkunft}\r\nAccess-Control-Allow-Credentials: true\r\n").into_boxed_str()), "x".into()),
                _ => (200, Box::leak(format!("Content-Type: text/plain\r\nAccess-Control-Allow-Origin: {herkunft}\r\n").into_boxed_str()), "x".into()),
            }
        });
        FREMD.store(fremd, std::sync::atomic::Ordering::Relaxed);
        let port = pruefserver(|pfad| match pfad {
            "/text" => (200, "Content-Type: text/plain\r\n", "ä".into()),
            "/fremdport" => (200, "Content-Type: text/plain\r\n", FREMD.load(std::sync::atomic::Ordering::Relaxed).to_string()),
            "/langsam" => {
                std::thread::sleep(std::time::Duration::from_millis(2000));
                (200, "Content-Type: text/plain\r\n", "spaet".into())
            }
            "/b" => (
                200,
                "Content-Type: text/html\r\nCache-Control: no-store\r\n",
                "<html><body><script>addEventListener('load', () => setTimeout(() => { console.log('b laenge', history.length); history.back(); }, 300));</script></body></html>".into(),
            ),
            _ if BESUCHE_A.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 => (
                200,
                "Content-Type: text/html\r\nCache-Control: no-store\r\n",
                r#"<html><body><script>
console.group('g'); console.log('innen'); console.groupEnd(); console.log('aussen');
console.count('z'); console.count('z');
performance.mark('m1');
console.log('marken', performance.getEntriesByType('mark').length, performance.measure('dauer', 'm1').entryType, performance.getEntriesByName('dauer').length);
const mm = matchMedia('(max-width: 800px)'); mm.addListener(() => {});
console.log('medien', mm.matches, matchMedia('(min-width: 800px)').matches, matchMedia('screen and (orientation: landscape), print').matches, matchMedia('not (hover: hover)').matches);
const x = new XMLHttpRequest();
x.open('GET', '/text');
x.overrideMimeType('text/plain; charset=x-user-defined');
x.onload = () => {
  console.log('binaer', x.responseText.length, x.responseText.charCodeAt(0), x.responseText.charCodeAt(1));
};
// Cookies aus Skripten, CORS mit Cookies, Abbrechen, defaultValue
async function pruefen() {
  document.cookie = 'hb=2; path=/';
  document.cookie = 'ha=1; unbekannt';
  console.log('cookie', document.cookie.includes('hb=2'), document.cookie.includes('ha=1'));
  const f = 'http://127.0.0.1:' + await (await fetch('/fremdport')).text();
  for (const p of ['stern', 'genau', 'genau_ohne']) {
    try { await (await fetch(f + '/' + p)).text(); console.log('cors', p, 'frei'); } catch (e) { console.log('cors', p, 'blockiert'); }
  }
  const ac = new AbortController(); let gemeldet = false;
  ac.signal.addEventListener('abort', () => { gemeldet = true; });
  const t0 = performance.now();
  const p = fetch('/langsam', { signal: ac.signal });
  setTimeout(() => ac.abort(), 100);
  try { await p; console.log('abbruch nein'); } catch (e) { console.log('abbruch', e.name, gemeldet, performance.now() - t0 < 1000); }
  const i = document.createElement('input'); document.body.appendChild(i);
  i.defaultValue = 'x'; console.log('vorgabe', i.value, i.defaultValue);
  document.cookie = 'hb=; max-age=0; path=/';
}
const fertig = pruefen().catch((e) => console.log('pruefen fehler', e));
// NetSurf nimmt eine Seite erst in den Verlauf, wenn sie fertig ist
addEventListener('load', () => fertig.then(() => setTimeout(() => { console.log('a laenge', history.length); location.href = '/b'; }, 300)));
x.send();
</script></body></html>"#
                    .into(),
            ),
            _ => (
                200,
                "Content-Type: text/html\r\nCache-Control: no-store\r\n",
                "<html><body><script>console.log('a wieder', history.length);</script></body></html>".into(),
            ),
        });
        HAUPT.store(port, std::sync::atomic::Ordering::Relaxed);
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 640, 360, 6000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in [
            "log: g\n",
            "log:   innen\n",
            "log: aussen\n",
            "log: z: 1\n",
            "log: z: 2\n",
            "log: marken 1 measure 1\n",
            "log: medien true false true true\n",
            "log: binaer 2 195 164\n",
            "log: cookie true false\n",
            "log: cors stern blockiert\n",
            "log: cors genau frei\n",
            "log: cors genau_ohne blockiert\n",
            "log: abbruch AbortError true true\n",
            "log: vorgabe x x\n",
            "log: a laenge 1\n",
            "log: b laenge 2\n",
            "log: a wieder 2\n",
        ] {
            assert!(k.contains(z), "fehlt in der Konsole: {z:?}");
        }
    }

    /// B7: Auswahlliste mit Skript – value/selectedIndex aus dem Skript
    /// ziehen NetSurfs Liste nach (Anzeige und Markierung im Menü), Auswahl
    /// per Tippen meldet „input“ und „change“.
    #[test]
    fn javascript_auswahl() {
        c(javascript_auswahl_innen);
    }

    fn javascript_auswahl_innen() {
        if im_eigenen_prozess("javascript_auswahl") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let html = r#"<html><body style="margin:0;background:white">
<select id="s" style="display:block;width:200px"><option value="1">eins<option value="2" selected>zwei<option value="3">drei</select>
<script>
const s = document.getElementById('s');
s.addEventListener('input', () => console.log('auswahl input', s.value));
s.addEventListener('change', () => console.log('auswahl change', s.value, s.selectedIndex));
setTimeout(() => { s.value = '3'; console.log('gesetzt', s.value, s.selectedIndex, s.options[2].selected); }, 300);
setTimeout(() => { s.selectedIndex = 2; console.log('index', s.value); }, 1800);
</script></body></html>"#;
        // Liste ab y 40: Menü öffnet darunter, Einträge bei y 90/130/170
        // (Bild beim Erkunden). „eins“ wählen, später Menü offen lassen.
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:50:52;1400:40:90;2200:50:52"));
        let (r, bild) = lauf_mit(&data_url(html), 800, 480, 2700, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: gesetzt 3 2 true\n", "log: auswahl input 1\n", "log: auswahl change 1 0\n", "log: index 3\n"] {
            assert!(k.contains(z), "fehlt in der Konsole: {z:?}");
        }
        // Menü offen: die markierte Zeile (blau) ist „drei“ (vom Skript), nicht „eins“
        let px = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        let blau = |c: u32| (c & 0xFF) > 0xC0 && ((c >> 16) & 0xFF) < 0xA0;
        assert!(blau(px(150, 170)), "„drei“ markiert: {:06x}", px(150, 170));
        assert!(!blau(px(150, 90)), "„eins“ nicht markiert: {:06x}", px(150, 90));
        // für den Finger: 40 Punkte je Zeile (einer ist Rand)
        let hoch = (60..300).filter(|&y| blau(px(150, y))).count();
        assert!(hoch >= 39, "Zeile {hoch} Punkte hoch");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b7_pc_auswahl.png"), ohne_adresse(&bild)).unwrap();
    }

    /// Eine lange Auswahlliste folgt dem Finger, und die Seite bleibt stehen.
    #[test]
    fn auswahlliste_rollt() {
        c(auswahlliste_rollt_innen);
    }

    fn auswahlliste_rollt_innen() {
        if im_eigenen_prozess("auswahlliste_rollt") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let zeilen: String = (1..31).map(|i| format!("<option value='{i}'>Zeile {i}")).collect();
        let html = format!(
            r#"<html><body style="margin:0;background:white"><select id="s" style="display:block;width:200px">{zeilen}</select>
<div style="height:3000px"></div><script>document.getElementById('s').addEventListener('change', (e) => console.log('gewählt', e.target.value, window.scrollY));</script></body></html>"#
        );
        // auf, um 400 (zehn Zeilen) rollen, die oberste antippen: Zeile 11
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:50:52;1300:S:200:60:120;1400:S:200:60:120;1700:60:92"));
        let (r, _) = lauf_mit(&data_url(&html), 800, 480, 2400, true).expect("Bild");
        // 32 Bit: alle Tests laufen in einem Prozess – sonst rollt der nächste
        assert!(c_umgebung("NS_TEST_EINGABE", ""));
        let k = js_konsole(true);
        println!("{k}");
        assert_eq!(r, 0);
        assert!(k.contains("log: gewählt 11 0\n"), "{k}");
    }

    /// Z25: Auswahlliste in einem Formular nach einem Neu-Layout – NetSurf
    /// verwendet das Feld des Formulars weiter und hängt die Optionen beim
    /// Neuaufbau ein zweites Mal an (Menü mit doppelten Zeilen, Einträge auf
    /// alte Knoten). Erwartet: das Menü zeigt genau die drei Optionen des
    /// aktuellen DOM, auch nachdem das Skript eine Option ersetzt hat.
    #[test]
    fn javascript_auswahl_formular_neu_layout() {
        c(javascript_auswahl_formular_neu_layout_innen);
    }

    fn javascript_auswahl_formular_neu_layout_innen() {
        if im_eigenen_prozess("javascript_auswahl_formular_neu_layout") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let html = r#"<html><body style="margin:0;background:white"><form>
<select id="s" style="display:block;width:200px"><option value="1">eins<option value="2" selected>zwei<option value="3">drei</select>
</form><div id="d"></div>
<script>
const s = document.getElementById('s');
setTimeout(() => { document.getElementById('d').appendChild(document.createElement('span')); }, 200);
setTimeout(() => {
  const o = document.createElement('option'); o.value = '4'; o.textContent = 'vier';
  s.replaceChild(o, s.options[0]);
  document.getElementById('d').appendChild(document.createElement('span'));
}, 700);
setTimeout(() => { s.value = '4'; console.log('wert', s.value, s.options.length); }, 1300);
</script></body></html>"#;
        // Menü öffnen, nachdem beide Neu-Layouts durch sind
        assert!(c_umgebung("NS_TEST_EINGABE", "1700:50:52"));
        let (r, bild) = lauf_mit(&data_url(html), 800, 480, 2200, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("log: wert 4 3\n"), "{k}");
        let px = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        let dunkel = |c: u32| ((c >> 16) & 0xFF) < 0x60 && ((c >> 8) & 0xFF) < 0x60 && (c & 0xFF) < 0x60;
        let zeile = |y0: usize, y1: usize| (y0..y1).flat_map(|y| (8..190).map(move |x| (x, y))).filter(|&(x, y)| dunkel(px(x, y))).count();
        let baender: Vec<usize> = (0..12).map(|i| zeile(60 + i * 10, 70 + i * 10)).collect();
        println!("dunkle Punkte je 10 Zeilen ab y 60: {baender:?}");
        // drei Zeilen Text im Menü (y 70–190), darunter nichts mehr
        assert!(zeile(150, 190) > 0, "Menü mit drei Zeilen: {baender:?}");
        assert_eq!(zeile(194, 270), 0, "keine weiteren Zeilen im Menü: {baender:?}");
    }

    /// Z25 (Review): Auch eine ausgeblendete Auswahlliste eines Formulars
    /// bekommt beim Neu-Layout keine doppelten Optionen (box_select läuft
    /// auch für display:none) – eingeblendet zeigt das Menü genau die drei
    /// Optionen. Eine zweite Liste verliert alle Optionen: kein Absturz,
    /// Formular sendet weiter.
    #[test]
    fn javascript_auswahl_formular_versteckt() {
        c(javascript_auswahl_formular_versteckt_innen);
    }

    fn javascript_auswahl_formular_versteckt_innen() {
        if im_eigenen_prozess("javascript_auswahl_formular_versteckt") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let html = r#"<html><body style="margin:0;background:white"><form>
<select id="s" style="display:none;width:200px"><option value="1">eins<option value="2" selected>zwei<option value="3">drei</select>
<select id="t" style="display:block;width:200px;margin-top:200px"><option>a<option>b</select>
</form><div id="d"></div>
<script>
const s = document.getElementById('s'), d = document.getElementById('d');
setTimeout(() => { d.appendChild(document.createElement('span')); }, 200);
setTimeout(() => { d.appendChild(document.createElement('span')); }, 800);
setTimeout(() => { document.getElementById('t').innerHTML = ''; s.style.display = 'block'; }, 1400);
setTimeout(() => { console.log('sichtbar', s.value, s.options.length, document.getElementById('t').options.length); }, 2100);
</script></body></html>"#;
        // Menü öffnen, nachdem die Liste eingeblendet ist
        assert!(c_umgebung("NS_TEST_EINGABE", "2300:50:52"));
        let (r, bild) = lauf_mit(&data_url(html), 800, 480, 2800, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("log: sichtbar 2 3 0\n"), "{k}");
        let px = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        let dunkel = |c: u32| ((c >> 16) & 0xFF) < 0x60 && ((c >> 8) & 0xFF) < 0x60 && (c & 0xFF) < 0x60;
        let zeile = |y0: usize, y1: usize| (y0..y1).flat_map(|y| (8..190).map(move |x| (x, y))).filter(|&(x, y)| dunkel(px(x, y))).count();
        let baender: Vec<usize> = (0..14).map(|i| zeile(60 + i * 10, 70 + i * 10)).collect();
        println!("dunkle Punkte je 10 Zeilen ab y 60: {baender:?}");
        // Menü unter der Liste (wie javascript_auswahl): drei Zeilen y 70–190,
        // darunter nichts (die zweite Liste steht tiefer)
        assert!(zeile(150, 190) > 0, "Menü mit Zeilen: {baender:?}");
        assert_eq!(zeile(194, 255), 0, "keine weiteren Zeilen im Menü: {baender:?}");
    }

    /// Was Skriptbibliotheken ohne nachzufragen benutzen (jQuery 3 baut aus
    /// `textContent = ''` jedes neue Element, `:visible` muss ein Fehler sein
    /// …): Jede Zeile der Seite nennt, was herauskommen soll.
    #[test]
    fn javascript_schnittstellen() {
        c(javascript_schnittstellen_innen);
    }

    fn javascript_schnittstellen_innen() {
        if im_eigenen_prozess("javascript_schnittstellen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let port = pruefserver(|_| (200, "Content-Type: text/html; charset=utf-8\r\n", include_str!("../tests/schnittstellen.html").into()));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        assert!(k.contains("Schnittstellen: 75 gut, 0 falsch"), "{k}");
    }

    /// Z25: Grundfunktionen prüfen die Art des Knotens – Attribute an einem
    /// Nicht-Element, replaceChild ohne alten Knoten: Ausnahme bzw. null,
    /// kein Zugriff auf falsche Strukturen.
    #[test]
    fn javascript_dom_robust() {
        c(javascript_dom_robust_innen);
    }

    fn javascript_dom_robust_innen() {
        if im_eigenen_prozess("javascript_dom_robust") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body><p id="x">Text</p><script>
const r = [];
const versuch = (f) => { try { f(); r.push('ok'); } catch (e) { r.push(e.name); } };
versuch(() => Element.prototype.setAttribute.call(document, 'a', 'b'));
versuch(() => Element.prototype.removeAttribute.call(document.createTextNode('t'), 'a'));
r.push(String(Element.prototype.getAttribute.call(document.createTextNode('t'), 'a')));
r.push(String(Element.prototype.getAttribute.call(document, 'a')));
versuch(() => document.body.replaceChild(document.createElement('i')));
versuch(() => document.body.replaceChild(document.createElement('i'), null));
versuch(() => document.body.replaceChild(document.createElement('i'), document.getElementById('x')));
console.log('robust', r.join(' '), document.getElementsByTagName('i').length);
</script></body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 800, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("log: robust TypeError TypeError null null TypeError TypeError ok 1\n"), "{k}");
    }

    /// Z25: `__ns_proto` (js/vorspann.js) kann eine Seite nicht ersetzen, und
    /// es bleibt bei einer Hülle je Knoten.
    #[test]
    fn javascript_huelle_wiedereintritt() {
        c(javascript_huelle_wiedereintritt_innen);
    }

    fn javascript_huelle_wiedereintritt_innen() {
        if im_eigenen_prozess("javascript_huelle_wiedereintritt") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body><p id="x">Text</p><script>
const alt = globalThis.__ns_proto;
let tiefe = 0;
globalThis.__ns_proto = (typ, name) => { if (tiefe++ === 0) document.getElementById('x'); return alt(typ, name); };
const aussen = document.getElementById('x');
console.log('huelle', tiefe === 0 && globalThis.__ns_proto === alt, aussen === document.getElementById('x'), aussen.textContent);
</script></body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 800, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("log: huelle true true Text\n"), "{k}");
    }

    /// Z25: Promise-Aufträge, die sich ständig neu anlegen, halten den
    /// Browser nicht fest – nach der Zeitgrenze geht es weiter (Zeitgeber,
    /// Ende des Laufs), der Rest läuft beim nächsten Eintritt.
    #[test]
    fn javascript_auftraege_zeitgrenze() {
        c(javascript_auftraege_zeitgrenze_innen);
    }

    fn javascript_auftraege_zeitgrenze_innen() {
        if im_eigenen_prozess("javascript_auftraege_zeitgrenze") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_JS_ZEIT_MS_TEST", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_JS_ZEIT_MS_TEST", "300"));
        js_konsole(true);
        let html = r#"<html><body><p>Text</p><script>
let n = 0;
function f() { n++; Promise.resolve().then(f); }
for (let i = 0; i < 100; i++) Promise.resolve().then(f);
setTimeout(() => console.log('weiter', n > 1000), 50);
</script></body></html>"#;
        let t0 = std::time::Instant::now();
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 1500, true).expect("Bild");
        let dauer = t0.elapsed();
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}\nDauer {dauer:?}");
        assert!(k.contains("log: weiter true\n"), "{k}");
        assert!(k.contains("Zeitgrenze erreicht"), "{k}");
        assert!(dauer < std::time::Duration::from_millis(6000), "Lauf dauerte {dauer:?}");
    }

    /// Z25 (Review): Eine lange, aber endliche Promise-Kette läuft in
    /// Runden (höchstens 500 ms am Stück) bis zum Ende weiter, auch ohne
    /// weitere Ereignisse – und Zeitgeber kommen zwischendurch dran.
    #[test]
    fn javascript_auftraege_runden() {
        c(javascript_auftraege_runden_innen);
    }

    fn javascript_auftraege_runden_innen() {
        if im_eigenen_prozess("javascript_auftraege_runden") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body><p>Text</p><script>
const N = 2000000, t0 = Date.now();
let i = 0;
function g() { if (++i < N) Promise.resolve().then(g); else console.log('kette fertig', i, Date.now() - t0 > 500); }
Promise.resolve().then(g);
setTimeout(() => console.log('zwischendurch', i > 0 && i < N), 10);
</script></body></html>"#;
        // (bis die Kette fertig ist: auf einem vollen Rechner dauert das)
        assert!(c_umgebung("NS_TEST_ENDE", "kette fertig"));
        let lauf = lauf_mit(&data_url(html), 480, 320, 100_000, true);
        c_umgebung("NS_TEST_ENDE", "");
        let (r, _bild) = lauf.expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: zwischendurch true\n", "log: kette fertig 2000000 true\n"] {
            assert!(k.contains(z), "fehlt in der Konsole: {z:?}\n{k}");
        }
    }

    /// Z25: Ein entfernter Knoten verliert beim Neu-Layout den Zeiger auf
    /// seine Box im alten Baum – wieder eingefügt hat er bis zum nächsten
    /// Neu-Layout keine Masse (statt Werten aus freigegebenem Speicher),
    /// danach die richtigen.
    #[test]
    fn javascript_box_nach_entfernen() {
        c(javascript_box_nach_entfernen_innen);
    }

    fn javascript_box_nach_entfernen_innen() {
        if im_eigenen_prozess("javascript_box_nach_entfernen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body style="margin:0"><div id="p" style="width:300px;height:40px;background:red"></div><div id="d">x</div><script>
const p = document.getElementById('p');
setTimeout(() => { p.remove(); }, 200);
setTimeout(() => { document.body.appendChild(p); const r = p.getBoundingClientRect(); console.log('masse', r.width, r.height); }, 1500);
setTimeout(() => { const r = p.getBoundingClientRect(); console.log('spaeter', r.width, r.height); }, 2600);
</script></body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 3000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: masse 0 0\n", "log: spaeter 300 40\n"] {
            assert!(k.contains(z), "fehlt in der Konsole: {z:?}\n{k}");
        }
    }

    /// Z25: localStorage-Datei mit der Herkunft im Kopf – eine Datei mit
    /// gleichem Namen, aber fremder Herkunft wird weder gelesen noch
    /// überschrieben; die Seite bekommt den nächsten Platz.
    #[test]
    fn javascript_localstorage_herkunft() {
        c(javascript_localstorage_herkunft_innen);
    }

    fn javascript_localstorage_herkunft_innen() {
        use std::sync::Mutex;
        static ORDNER: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
        static ERSTE: Mutex<String> = Mutex::new(String::new());
        if im_eigenen_prozess("javascript_localstorage_herkunft") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let ordner = std::env::temp_dir().join(format!("ns_lsh_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_DATEN_ORDNER", &ordner.to_string_lossy().replace('\\', "/")));
        *ORDNER.lock().unwrap() = Some(ordner.join("speicher"));
        let port = pruefserver(|pfad| match pfad {
            "/a" => (
                200,
                "Content-Type: text/html\r\n",
                "<html><body><script>localStorage.setItem('k', '1'); setTimeout(() => { location.href = '/b'; }, 300);</script></body></html>".into(),
            ),
            "/b" => {
                // Datei der ersten Seite merken und durch eine mit fremder
                // Herkunft (gleicher Name) ersetzen
                let o = ORDNER.lock().unwrap().clone().unwrap();
                let dateien: Vec<_> = std::fs::read_dir(&o).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
                if let [d] = dateien.as_slice() {
                    *ERSTE.lock().unwrap() = std::fs::read_to_string(d).unwrap_or_default();
                    std::fs::write(d, "NS-Speicher http://anderer.example\n[[\"geheim\",\"x\"]]").unwrap();
                }
                (
                    200,
                    "Content-Type: text/html\r\n",
                    "<html><body><script>console.log('fremd', localStorage.getItem('geheim'), localStorage.getItem('k')); localStorage.setItem('neu', '2');</script></body></html>".into(),
                )
            }
            _ => (404, "Content-Type: text/plain\r\n", "fehlt".into()),
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 480, 320, 2000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        let erste = ERSTE.lock().unwrap().clone();
        let kopf = format!("NS-Speicher http://127.0.0.1:{port}\n");
        assert!(erste.starts_with(&kopf) && erste.ends_with("[[\"k\",\"1\"]]"), "erste Datei: {erste:?}");
        assert!(k.contains("log: fremd null null\n"), "{k}");
        let mut dateien: Vec<_> = std::fs::read_dir(ordner.join("speicher")).unwrap().flatten().map(|e| e.path()).collect();
        dateien.sort();
        assert_eq!(dateien.len(), 2, "{dateien:?}");
        let fremd = std::fs::read_to_string(&dateien[0]).unwrap();
        assert_eq!(fremd, "NS-Speicher http://anderer.example\n[[\"geheim\",\"x\"]]", "fremde Datei unverändert");
        let stamm = dateien[0].file_stem().unwrap().to_string_lossy().into_owned();
        assert_eq!(dateien[1].file_name().unwrap().to_string_lossy(), format!("{stamm}_1.json"));
        let eigen = std::fs::read_to_string(&dateien[1]).unwrap();
        assert!(eigen.starts_with(&kopf) && eigen.contains("[\"neu\",\"2\"]") && !eigen.contains("geheim"), "{eigen:?}");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Z25: Wechselt der Parser die Zeichenkodierung (meta charset hinter
    /// dem Vorlauf), beginnt er mit einem neuen Dokument – die Skripte des
    /// ersten Durchgangs laufen nicht in derselben Laufzeit weiter
    /// (Zeitgeber, Variablen hingen am alten Dokument).
    #[test]
    fn javascript_kodierungswechsel() {
        c(javascript_kodierungswechsel_innen);
    }

    fn javascript_kodierungswechsel_innen() {
        if im_eigenen_prozess("javascript_kodierungswechsel") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let port = pruefserver(|pfad| match pfad {
            "/k" => (
                200,
                "Content-Type: text/html\r\n",
                format!(
                    "<html><head><script>window.zaehler = (window.zaehler || 0) + 1; console.log('zaehler', zaehler); setTimeout(() => console.log('zeitgeber', zaehler), 400);</script><!-- {} --><meta charset=\"utf-8\"></head><body><p>Gr\u{fc}\u{df}e</p></body></html>",
                    "x".repeat(3000)
                ),
            ),
            _ => (404, "Content-Type: text/plain\r\n", "fehlt".into()),
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/k"), 480, 320, 1500, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert_eq!(k.matches("log: zaehler 1\n").count(), 2, "zwei Durchgänge, je eine neue Laufzeit: {k}");
        assert!(!k.contains("zaehler 2"), "{k}");
        assert_eq!(k.matches("log: zeitgeber").count(), 1, "nur der Zeitgeber des zweiten Durchgangs: {k}");
    }

    /// Z25: Scheitert der Vorspann (z. B. zu wenig Speicher), läuft die
    /// Seite ohne JavaScript – die rohen Grundfunktionen `__ns` bleiben für
    /// ihre Skripte nicht erreichbar.
    #[test]
    fn javascript_vorspann_fehler() {
        c(javascript_vorspann_fehler_innen);
    }

    fn javascript_vorspann_fehler_innen() {
        if im_eigenen_prozess("javascript_vorspann_fehler") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_JS_VORSPANN_TEST", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_JS_VORSPANN_TEST", "1"));
        js_konsole(true);
        let html = "<html><body><p>Text</p><script>throw new Error('seite ' + typeof __ns);</script></body></html>";
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 800, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("Vorspann (Pruefung)"), "{k}");
        assert!(!k.contains("seite "), "Seitenskript lief ohne Vorspann: {k}");
    }

    /// Z25: Ersetzt ein Skript die Optionen einer Auswahlliste und setzt
    /// gleich danach den Wert, zieht der Browser seine (veraltete) Liste
    /// nicht nach – erst das Neu-Layout baut sie aus dem DOM.
    #[test]
    fn javascript_auswahl_optionen_ersetzt() {
        c(javascript_auswahl_optionen_ersetzt_innen);
    }

    fn javascript_auswahl_optionen_ersetzt_innen() {
        if im_eigenen_prozess("javascript_auswahl_optionen_ersetzt") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let html = r#"<html><body style="margin:0;background:white">
<select id="s" style="display:block;width:200px"><option value="1">eins<option value="2">zwei<option value="3">drei</select>
<script>
const s = document.getElementById('s');
setTimeout(() => {
  s.innerHTML = '<option value="a">A</option><option value="b">B</option>';
  s.value = 'b';
  console.log('ersetzt', s.value, s.options.length);
}, 300);
</script></body></html>"#;
        // Menü nach dem Neu-Layout öffnen: zwei Zeilen, die zweite markiert
        assert!(c_umgebung("NS_TEST_EINGABE", "1400:50:52"));
        let (r, bild) = lauf_mit(&data_url(html), 800, 480, 1900, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        assert!(k.contains("log: ersetzt b 2\n"), "{k}");
        let px = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        let blau = |c: u32| (c & 0xFF) > 0xC0 && ((c >> 16) & 0xFF) < 0xA0;
        assert!(blau(px(150, 130)), "„B“ markiert: {:06x}", px(150, 130));
        assert!(!blau(px(150, 90)), "„A“ nicht markiert: {:06x}", px(150, 90));
        assert!(!blau(px(150, 170)), "keine markierte dritte Zeile: {:06x}", px(150, 170));
    }

    /// B7: localStorage dauerhaft je Herkunft – Seite 1 schreibt und geht
    /// weiter, Seite 2 (neue JS-Laufzeit) liest den Wert aus der Datei im
    /// Datenordner; mehr als 512 KB → QuotaExceededError.
    #[test]
    fn javascript_localstorage() {
        c(javascript_localstorage_innen);
    }

    fn javascript_localstorage_innen() {
        if im_eigenen_prozess("javascript_localstorage") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let ordner = std::env::temp_dir().join(format!("ns_ls_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_DATEN_ORDNER", &ordner.to_string_lossy().replace('\\', "/")));
        let port = pruefserver(|pfad| match pfad {
            "/ls1" => (
                200,
                "Content-Type: text/html\r\n",
                r#"<html><body><script>
console.log('ls1 vorher', localStorage.getItem('wert'));
localStorage.setItem('wert', 'gespeichert');
localStorage.setItem('zahl', 7);
try { localStorage.setItem('gross', 'x'.repeat(600 * 1024)); console.log('FALSCH: kein Fehler'); }
catch (e) { console.log('quota', e.name, localStorage.getItem('gross')); }
sessionStorage.setItem('kurz', '1');
setTimeout(() => { location.href = '/ls2'; }, 100);
</script></body></html>"#
                    .into(),
            ),
            "/ls2" => (
                200,
                "Content-Type: text/html\r\n",
                r#"<html><body><script>
console.log('ls2', localStorage.getItem('wert'), localStorage.getItem('zahl'), localStorage.length, sessionStorage.getItem('kurz'));
</script></body></html>"#
                    .into(),
            ),
            _ => (404, "Content-Type: text/plain\r\n", "fehlt".into()),
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/ls1"), 480, 320, 3000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: ls1 vorher null", "log: quota QuotaExceededError null", "log: ls2 gespeichert 7 2 null"] {
            assert!(k.contains(z), "fehlt in der Konsole: {z}");
        }
        assert!(!k.contains("FALSCH"), "{k}");
        // eine Datei je Herkunft im Datenordner
        let dateien: Vec<_> = std::fs::read_dir(ordner.join("speicher")).expect("Ordner speicher").flatten().collect();
        assert_eq!(dateien.len(), 1, "eine Datei: {:?}", dateien.iter().map(|d| d.file_name()).collect::<Vec<_>>());
        let inhalt = std::fs::read_to_string(dateien[0].path()).unwrap();
        assert!(inhalt.contains("gespeichert") && !inhalt.contains("xxxx"), "{inhalt}");
    }

    #[test]
    fn javascript_aendert_seite() {
        c(javascript_aendert_seite_innen);
    }

    fn javascript_aendert_seite_innen() {
        if im_eigenen_prozess("javascript_aendert_seite") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><head><title>JS</title></head><body style="margin:0;background:white">
<div id="a" style="width:200px;height:100px;background:red"></div>
<script>
const a = document.getElementById('a');
a.style.background = 'lime';
const d = document.createElement('div');
d.setAttribute('style', 'width:100px;height:50px;background:blue');
document.body.appendChild(d);
a.classList.add('x', 'y');
a.classList.remove('y');
console.log('Klasse', a.className, document.querySelectorAll('div').length, document.getElementById('a') === a);
class K { #x = 1; get x() { return this.#x; } }
console.log('ES2022', new K().x, [1, 2, 3].at(-1), 10n ** 20n);
document.addEventListener('DOMContentLoaded', () => console.log('DCL', document.readyState));
window.addEventListener('load', () => console.log('load', document.readyState));
setTimeout((x) => console.log('timer', x), 20, 'mit Argument');
const iv = setInterval(() => { console.log('intervall'); clearInterval(iv); }, 5);
Promise.resolve().then(() => console.log('auftrag'));
a.addEventListener('click', e => console.log('click', e.target.id, e.currentTarget === a, e.eventPhase));
document.body.addEventListener('click', e => console.log('sprudelt', e.target.id, e.currentTarget.nodeName));
window.addEventListener('click', e => console.log('fenster', e.target.id, e.currentTarget === window, this === window));
a.click();
a.addEventListener('fokus', e => console.log('fokus', e.detail, e.bubbles));
document.body.addEventListener('fokus', () => console.log('FALSCH: sprudelt nicht'));
a.dispatchEvent(new CustomEvent('fokus', { detail: 7 }));
const sp = document.createElement('span');
a.appendChild(sp);
sp.addEventListener('stopp', e => { e.stopPropagation(); console.log('stopp'); });
a.addEventListener('stopp', () => console.log('FALSCH: gestoppt'));
sp.dispatchEvent(new Event('stopp', { bubbles: true }));
a.addEventListener('abbr', e => e.preventDefault());
const abbr = new Event('abbr', { cancelable: true });
console.log('abgebrochen', a.dispatchEvent(abbr), abbr.defaultPrevented);
const tb = document.createElement('tbody');
tb.innerHTML = '<tr><td>1</td><td>2</td></tr>';
console.log('tabelle', tb.querySelectorAll('td').length, tb.firstChild.nodeName);
const p = document.createElement('p');
p.innerHTML = '<b>fett</b> und <i>kursiv</i>';
console.log('innerHTML', p.innerHTML, p.textContent, p.children.length);
console.log('URL', new URL('../x?y=1#z', 'https://a.example/b/c/d').href, location.protocol);
</script>
<script>throw new Error('absichtlich');</script>
<script>console.log('weiter', typeof document.body.querySelector, document.title);</script>
</body></html>"#;
        let (r, bild) = lauf_mit(&data_url(html), 480, 320, 3000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in [
            "log: Klasse x 2 true",
            "log: ES2022 1 3 ",
            "log: click a true 2",
            "log: sprudelt a BODY",
            "log: fenster a true true",
            "log: fokus 7 false",
            "log: stopp",
            "log: abgebrochen false true",
            "log: tabelle 2 TR",
            "log: innerHTML <b>fett</b> und <i>kursiv</i> fett und kursiv 2",
            "log: URL https://a.example/b/x?y=1#z data:",
            "log: auftrag",
            "absichtlich",
            "log: weiter function JS",
            "log: DCL interactive",
            "log: load complete",
            "log: intervall",
            "log: timer mit Argument",
        ] {
            assert!(k.contains(z), "fehlt in der Konsole: {z:?}\n{k}");
        }
        assert_eq!(k.matches("intervall").count(), 1, "clearInterval wirkt");
        // je Ereignis genau ein Aufruf je Hörer (libdom ruft das Ziel mehrfach)
        assert_eq!(k.matches("log: click").count(), 1, "{k}");
        assert_eq!(k.matches("log: DCL").count(), 1, "{k}");
        assert!(!k.contains("FALSCH"), "{k}");
        // Promise-Aufträge laufen nach dem Skript
        assert!(k.find("auftrag") > k.find("URL"), "{k}");
        // Bild: das Skript hat Rot durch Grün ersetzt und Blau angehängt
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b7_pc_js_seite.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        assert_eq!(rot, 0, "kein Rot mehr");
        assert!(gruen >= 200 * 100 * 9 / 10, "grünes Rechteck: {gruen}");
        assert!(blau >= 100 * 50 * 9 / 10, "angehängtes blaues Rechteck: {blau}");
    }

    /// B7: Skripte ändern die Seite nach dem Laden (Timer): der Box-Baum
    /// wird aus dem DOM neu gebaut und neu gezeichnet – auch ein später
    /// eingefügtes Stylesheet wirkt; Formularfelder und ein iframe
    /// überstehen den Neuaufbau.
    #[test]
    fn javascript_neu_layout() {
        c(javascript_neu_layout_innen);
    }

    fn javascript_neu_layout_innen() {
        if im_eigenen_prozess("javascript_neu_layout") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><head><title>Neu</title></head><body style="margin:0;background:white">
<div id="a" style="width:200px;height:100px;background:red"></div>
<form><input id="f1" value="im Formular"></form>
<input id="f2" value="frei">
<iframe id="i" src="data:text/html,%3Cbody%20style%3D%22margin:0;background:%23ff0%22%3E%3C/body%3E" style="width:120px;height:40px;border:0"></iframe>
<script>
let n = 0;
document.getElementById('a').addEventListener('klick', () => n++);
setTimeout(() => {
  const a = document.getElementById('a');
  a.style.background = 'lime';
  const d = document.createElement('div');
  d.id = 'b';
  d.style.cssText = 'width:100px;height:50px;background:blue';
  a.after(d);
  console.log('geändert', document.querySelectorAll('div').length);
}, 300);
setTimeout(() => {
  const st = document.createElement('style');
  st.textContent = '#b { width: 150px !important }';
  document.head.appendChild(st);
  document.getElementById('f2').value = 'neu';
  console.log('stil');
}, 900);
</script>
</body></html>"#;
        let vorher = neu_layouts();
        let (r, bild) = lauf_mit(&data_url(html), 480, 360, 2500, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        let anzahl = neu_layouts() - vorher;
        assert!(k.contains("log: geändert 2") && k.contains("log: stil"), "{k}");
        assert!(!k.contains("Fehler"), "{k}");
        assert!(anzahl >= 2, "Neu-Layouts: {anzahl}");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b7_pc_neu_layout.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        let zaehlen = |farbe: u32| bild.px.iter().filter(|&&p| p & 0xFF_FFFF == farbe).count();
        let (rot, gruen, blau, gelb) = (zaehlen(0xFF_0000), zaehlen(0x00_FF00), zaehlen(0x00_00FF), zaehlen(0xFF_FF00));
        assert_eq!(rot, 0, "kein Rot mehr nach dem Timer");
        assert!(gruen >= 200 * 100 * 9 / 10, "grün: {gruen}");
        // späteres Stylesheet: Breite 150 statt 100
        assert!(blau >= 150 * 50 * 9 / 10, "blau mit Stylesheet-Breite: {blau}");
        assert!(gelb >= 100 * 30, "iframe noch da: {gelb}");
    }

    /// B1 Neustart (nur 32 Bit, wie am Board): NetSurf zweimal als
    /// Programm starten – der zweite Start läuft mit zurückgespielten
    /// statischen Daten und zeichnet dasselbe Bild.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn neustart_gleiches_bild() {
        static BILDER: Mutex<Vec<Vec<u32>>> = Mutex::new(Vec::new());
        fn einmal() {
            ressourcen();
            let html = "<html><body style='margin:0;background:white'><div style='width:120px;height:60px;background:red'></div>                        <h1 style='color:blue'>Neustart</h1></body></html>";
            let (r, bild) = lauf(&data_url(html), 320, 200, 1500).expect("Bild");
            assert_eq!(r, 0);
            BILDER.lock().unwrap().push(bild.px);
        }
        BILDER.lock().unwrap().clear();
        c(einmal);
        c(einmal);
        let b = BILDER.lock().unwrap();
        assert_eq!(b.len(), 2);
        let rot = b[1].iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        assert!(rot >= 120 * 60 * 9 / 10, "zweiter Start zeichnet: {rot}");
        assert!(b[0] == b[1], "beide Starts gleiches Bild");
    }

    /// B1: Programm „browser“ im Kern (i686, wie am Board): NetSurf zeichnet
    /// über die Fläche „esp32os“ in ein Kern-Fenster; nach dem Beenden
    /// startet es ein zweites Mal (zurückgespielte statische Daten).
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn browser_im_kern_fenster() {
        use kern::sys;
        use std::time::{Duration, Instant};
        static BROWSER: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "browser", heap_kb: 64 * 1024, bild_kb: 0, stapel_kb: 2048, start: programm };
        let _a = allein();
        ressourcen();
        kern::init(&kern::PC, kolibri::PROGRAMME);
        kern::fenster::bildschirm(640, 360);
        // Startparameter sind (wie bei KolibriOS) auf 256 Zeichen begrenzt:
        // kurze Seite, nur Leerzeichen kodiert
        let html = "<div style='width:200px;height:100px;background:red'></div>                    <h1 id=t style='color:blue'>ESP32-OS</h1><script>document.getElementById('t').textContent+=' JS'</script>";
        let url = format!("data:text/html,{}", html.replace(' ', "%20"));
        assert!(url.len() <= 256, "{}", url.len());
        let rot = || sys::foto().2.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        for runde in 1..=2 {
            let pid = kern::starte_mit(&BROWSER, &url).expect("browser startet");
            let t = Instant::now();
            while rot() < 200 * 100 * 9 / 10 {
                if t.elapsed() > Duration::from_secs(20) {
                    let (w, h, px) = sys::foto();
                    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
                    std::fs::write(dir.join("b1_pc_browser_fehler.ist.png"), spatz::image::encode_png(w, h, &px)).unwrap();
                    panic!("Runde {runde}: Seite erscheint nicht (rot {}), Bild b1_pc_browser_fehler.ist.png", rot());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(500));
            // Überschrift (blau) samt Text aus dem Skript
            let blau = sys::foto().2.iter().filter(|&&p| { let (r, g, b) = (p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF); b > 150 && r < 80 && g < 80 }).count();
            assert!(blau > 150, "Runde {runde}: blaue Überschrift fehlt ({blau})
{}", js_konsole(false));
            let (w, h, px) = sys::foto();
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
            std::fs::write(dir.join(format!("b1_pc_browser_{runde}.png")), spatz::image::encode_png(w, h, &px)).unwrap();
            // zweite Instanz wird abgelehnt
            if runde == 1 {
                let zweit = kern::starte_mit(&BROWSER, "about:blank").expect("startet");
                let t = Instant::now();
                while kern::ende_von(zweit).is_none() {
                    kern::aufraeumen();
                    assert!(t.elapsed() < Duration::from_secs(5), "zweite Instanz endet nicht");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            // Schliessen-Knopf (Fenster über die ganze Fläche 640 breit; wie
            // im Test von basic_gui: x + w − 12, y = 11). Am PC kann der Kern
            // C-Programme nicht von aussen beenden (Abwickeln durch C-Rahmen).
            sys::eingabe::maus(640 - 12, 11, 1);
            std::thread::sleep(Duration::from_millis(30));
            sys::eingabe::maus(640 - 12, 11, 0);
            let t = Instant::now();
            loop {
                kern::aufraeumen();
                if kern::ende_von(pid).is_some() {
                    break;
                }
                assert!(t.elapsed() < Duration::from_secs(10), "Runde {runde}: browser endet nicht");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// B2: Adressleiste – Adresse oder Suche
    #[test]
    fn eingabe_adresse_oder_suche() {
        c(eingabe_adresse_oder_suche_innen);
    }

    fn eingabe_adresse_oder_suche_innen() {
        for (text, art, rein) in [
            ("esp32", 0, "esp32"),
            ("was ist esp32", 0, "was ist esp32"),
            ("1.5", 0, "1.5"),
            ("wikipedia.org", 2, "wikipedia.org"),
            ("  de.wikipedia.org/wiki/ESP32 ", 2, "de.wikipedia.org/wiki/ESP32"),
            // im Heimnetz gibt es kein gültiges Zertifikat: http
            ("localhost:8080/test", 3, "localhost:8080/test"),
            ("192.168.1.10", 3, "192.168.1.10"),
            ("192.168.1.10:8080/a.b", 3, "192.168.1.10:8080/a.b"),
            ("drucker.local", 3, "drucker.local"),
            ("fritz.box/", 3, "fritz.box/"),
            ("fritz.box.example.org", 2, "fritz.box.example.org"),
            ("https://html.duckduckgo.com/html/?q=x", 1, "https://html.duckduckgo.com/html/?q=x"),
            ("about:blank", 1, "about:blank"),
            ("file:///nsres/de/start.html", 1, "file:///nsres/de/start.html"),
            ("", 0, ""),
        ] {
            assert_eq!(eingabe_art(text), (art, rein.to_string()), "Eingabe {text:?}");
        }
    }

    /// B2: Abruf über http durch NetSurf zu einem Prüfserver: Weiterleitung
    /// (302, relative Location) mit Set-Cookie, der Cookie kommt bei der
    /// nächsten Anfrage zurück → grüne Seite (sonst rot); 404 als Seite.
    #[test]
    fn abruf_ueber_http() {
        c(abruf_ueber_http_innen);
    }

    fn abruf_ueber_http_innen() {
        if im_eigenen_prozess("abruf_ueber_http") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                log.lock().unwrap().push(k.clone());
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                let seite = |farbe: &str| format!("<html><body style='margin:0;background:white'><div style='width:200px;height:100px;background:{farbe}'></div></body></html>");
                let antwort = match pfad.as_str() {
                    "/start" => "HTTP/1.0 302 Found\r\nLocation: /ziel\r\nSet-Cookie: probe=keks42; Path=/\r\nContent-Length: 0\r\n\r\n".to_string(),
                    "/ziel" => {
                        let farbe = if k.contains("probe=keks42") { "#00ff00" } else { "#ff0000" };
                        format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n{}", seite(farbe))
                    }
                    _ => format!("HTTP/1.0 404 Not Found\r\nContent-Type: text/html\r\n\r\n{}", seite("#0000ff")),
                };
                let _ = s.write_all(antwort.as_bytes());
            }
        });
        let (r, bild) = lauf(&format!("http://127.0.0.1:{port}/start"), 480, 320, 3000).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b2_pc_abruf.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        let a = anfragen.lock().unwrap().clone();
        println!("Anfragen: {a:#?}");
        assert!(a.iter().any(|k| k.starts_with("GET /start ")), "{a:?}");
        let ziel = a.iter().find(|k| k.starts_with("GET /ziel ")).expect("Weiterleitung befolgt");
        assert!(ziel.contains("Cookie: probe=keks42"), "Cookie mitgeschickt: {ziel}");
        assert!(ziel.contains("NetSurf/3.11"), "{ziel}");
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        assert!(gruen >= 200 * 100 * 9 / 10 && rot == 0, "grün {gruen}, rot {rot}");
    }

    /// B2: Startseite mit grossem Suchfeld (c/lesezeichen.c)
    #[test]
    fn startseite_mit_suchfeld() {
        c(startseite_mit_suchfeld_innen);
    }

    fn startseite_mit_suchfeld_innen() {
        if im_eigenen_prozess("startseite_mit_suchfeld") {
            return;
        }
        ressourcen();
        assert!(c_umgebung("LANGUAGE", "de"));
        let (r, bild) = lauf("about:welcome", 800, 480, 1500).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b2_pc_startseite.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        // blauer Knopf „Suchen“ (#1364e0), daneben das weisse Suchfeld
        let punkte = |farbe: u32| bild.px.iter().filter(|&&p| p & 0xFF_FFFF == farbe).count();
        assert!(punkte(0x13_64e0) > 2500, "Knopf blau: {}", punkte(0x13_64e0));
        assert!(punkte(0xFF_FFFF) > 12_000, "Suchfeld weiss: {}", punkte(0xFF_FFFF));
    }

    /// Leerer Datenordner, gelöscht mit dem Rückgabewert.
    fn leerer_datenordner(name: &str) -> impl Drop {
        struct Weg(std::path::PathBuf);
        impl Drop for Weg {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let o = std::env::temp_dir().join(format!("ns_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        let p = o.to_string_lossy().replace('\\', "/");
        assert!(c_umgebung("NS_DATEN_ORDNER", p.trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':')));
        Weg(o)
    }

    /// Das Feld der Startseite nimmt auch Adressen; Lesezeichen stehen darunter
    /// und sind nach einem neuen Stern sofort da.
    #[test]
    fn startseite_adresse_und_lesezeichen() {
        c(startseite_adresse_und_lesezeichen_innen);
    }

    fn startseite_adresse_und_lesezeichen_innen() {
        if im_eigenen_prozess("startseite_adresse_und_lesezeichen") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("LANGUAGE", "de"));
        let _ordner = leerer_datenordner("start_lz");
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                log.lock().unwrap().push(k.split_whitespace().nth(1).unwrap_or("/").to_string());
                let html = "<html><head><title>Die Seite über Käse &amp; Brot im Test</title></head><body style='background:#00ff00'>da</body></html>";
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{html}", html.len()).as_bytes());
            }
        });
        let auf = |ms: u32, name: &str| {
            let (x, y) = knopf(name, 800);
            format!("{ms}:{x}:{y}")
        };
        // Feld, Adresse, Eingabetaste → Seite; Stern; Zurück; der Knopf des
        // Lesezeichens führt wieder hin
        let schritte = ["1000:300:110".to_string(), format!("1200:T:http://127.0.0.1:{port}/kä se?a=1&b=2\\n").replace("ä", "\\u00e4"), auf(2800, "stern"), auf(3400, "zurueck"), "4600:400:200".into()];
        let n = nur_schritte().unwrap_or(5);
        assert!(c_umgebung("NS_TEST_EINGABE", &schritte[..n].join(";")));
        let (r, bild) = lauf_mit("about:welcome", 800, 480, [0, 1100, 2600, 3300, 4400, 5800][n], false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, &format!("start_{n}"));
        let a = anfragen.lock().unwrap().clone();
        println!("{a:?}");
        if n == 5 {
            assert_eq!(a.iter().filter(|p| p.starts_with("/k%C3%A4%20se?a=1&b=2")).count(), 2, "{a:?}");
        }
    }

    /// Echte Seite über den PC-Proxy (werkzeuge/proxy.py) nachstellen – nur
    /// auf Anforderung, braucht Netz bzw. eine Ablage:
    /// `NS_PROXY=127.0.0.1:8899 NS_SEITE=https://… [NS_MS=60000] [NS_JS=0]
    /// cargo test --release -- --ignored --nocapture seite_ueber_proxy`.
    /// Bild nach esp32/target/seite_ueber_proxy.png, JS-Ausgaben auf die Konsole.
    #[test]
    #[ignore]
    fn seite_ueber_proxy() {
        c(seite_ueber_proxy_innen);
    }

    fn seite_ueber_proxy_innen() {
        if im_eigenen_prozess("seite_ueber_proxy") {
            return;
        }
        let proxy = std::env::var("NS_PROXY").expect("NS_PROXY=host:port");
        let seite = std::env::var("NS_SEITE").expect("NS_SEITE=Adresse");
        let ms: i32 = std::env::var("NS_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(60_000);
        ressourcen();
        assert!(c_umgebung("NS_PROXY", &proxy));
        js_konsole(true);
        // NS_GROESSE=„BxH“ (z. B. die Fenstergrösse am Board), sonst 800×480
        let (b, h) = std::env::var("NS_GROESSE")
            .ok()
            .and_then(|g| {
                let (b, h) = g.split_once('x')?;
                Some((b.parse().ok()?, h.parse().ok()?))
            })
            .unwrap_or((800, 480));
        // NS_MASS: Gerätepunkte je Punkt in Vierteln (5 Guition, 8 Waveshare)
        match std::env::var("NS_MASS").as_deref() {
            Ok("5") => kern::mass::display_setzen(kern::mass::Mass::FUENF_VIERTEL),
            Ok("8") => kern::mass::display_setzen(kern::mass::Mass::ZWEI),
            _ => {}
        }
        if let Ok(e) = std::env::var("NS_TEST_EINGABE") {
            assert!(c_umgebung("NS_TEST_EINGABE", &e));
        }
        // Wie am Board (build.rs): So viel lässt JavaScript für die Seite übrig
        #[cfg(target_pointer_width = "32")]
        {
            unsafe extern "C" {
                fn ns_js_reserve_setzen(r: usize);
            }
            // SAFETY: setzt eine Zahl, bevor NetSurf läuft.
            unsafe { ns_js_reserve_setzen(3 << 20) };
        }
        let t = std::time::Instant::now();
        // NS_JS=0: ohne JavaScript (Y2: Speicherbedarf einer Seite ohne JS)
        let js = std::env::var("NS_JS").map_or(true, |v| v != "0");
        let (r, bild) = lauf_mit(&seite, b, h, ms, js).expect("Bild");
        // SAFETY: liest eine Zahl des letzten Laufs.
        println!("Ende {r} nach {:?}, Neu-Layouts {}, etwas zu sehen nach {} ms", t.elapsed(), neu_layouts(), unsafe { ns_probe_sichtbar() });
        println!("Hinweis: {}, ohne JavaScript neu geladen: {}", meldung(), ohne_js_rueckfaelle());
        let [_, b_grenze, b_spitze, _, b_hoechst, b_weg, b_neu] = bild_cache();
        println!(
            "Bilder: Grenze {} KB, Spitze {} KB in höchstens {b_hoechst} Bitmaps, verworfen {b_weg}, Neuversuche {b_neu}",
            b_grenze / 1024,
            b_spitze / 1024
        );
        #[cfg(target_pointer_width = "32")]
        if let Some(p) = kern::prozess::liste().iter().find(|p| p.name == "netsurf_test") {
            println!("Heap: belegt {} KB, Spitze {} KB", p.heap_belegt / 1024, p.heap_spitze / 1024);
        }
        #[cfg(target_pointer_width = "32")]
        {
            let (aufrufe, schritte) = kern::heap::zaehler(false);
            println!("Heap: {aufrufe} Aufrufe, {schritte} Schritte, {} je Aufruf", schritte / aufrufe.max(1));
        }
        println!("JS:
{}", js_konsole(true));
        let ziel = std::env::var("NS_BILD").map_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/seite_ueber_proxy.png"), Into::into);
        std::fs::write(&ziel, spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        println!("Bild: {}", ziel.display());
    }

    /// Rückfallebene (Nutzer 22.11.): ein Skript sprengt die JS-Speichergrenze
    /// → JavaScript wird für die Seite abgeschaltet, sie wird ohne weitere
    /// Skripte angezeigt: das zweite Skript (rot) läuft nicht mehr.
    #[test]
    fn ohne_js_rueckfall_speicher() {
        c(ohne_js_rueckfall_speicher_innen);
    }

    fn ohne_js_rueckfall_speicher_innen() {
        if im_eigenen_prozess("ohne_js_rueckfall_speicher") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body style="margin:0;background:white">
<div style="width:200px;height:100px;background:#0000ff"></div>
<div id="r"></div>
<script>
const a = []; while (true) a.push(new Array(1000).fill(1));
</script>
<script>
document.getElementById('r').innerHTML = '<div style="width:200px;height:100px;background:#ff0000"></div>';
</script></body></html>"#;
        let (r, bild) = lauf_mit(&data_url(html), 480, 320, 4000, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b2_pc_ohne_js.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        // „Fehler: null“ = kein Speicher mehr für das Fehlerobjekt (B10)
        assert!(k.contains("out of memory") || k.contains("Fehler: null"), "{k}");
        assert_eq!(ohne_js_rueckfaelle(), 1, "ein Rückfall");
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count();
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        // Q2.4: die Meldungsleiste (24 px) liegt über dem oberen Rand der Seite
        assert!(blau >= 200 * 70 && rot == 0, "blau {blau}, rot {rot}");
        // Q2.4: Hinweis in der Meldungsleiste oben (gelb), auf Deutsch
        assert_eq!(meldung(), "JavaScript-Speicher voll – Seite ohne JavaScript angezeigt");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste oben im Bild");
        std::fs::write(dir.join("q24_pc_js_speicher_voll.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
    }

    /// Reicht der Speicher schon beim Übersetzen eines Skripts nicht, meldet
    /// QuickJS „SyntaxError: invalid assignment left-hand side“ statt „out of
    /// memory“: Auch das ist die Speichergrenze (swissmilk.ch blieb halb fertig stehen).
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn ohne_js_rueckfall_beim_uebersetzen() {
        c(ohne_js_rueckfall_beim_uebersetzen_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn ohne_js_rueckfall_beim_uebersetzen_innen() {
        if im_eigenen_prozess("ohne_js_rueckfall_beim_uebersetzen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        // Fast bis an die Grenze (in den Tests 16 MB) füllen, dann ein grosses
        // Skript übersetzen
        let port = pruefserver(|_| {
            let html = format!(
                "<html><body>Inhalt<script>var a=[];for(var i=0;i<1830;i++)a.push(new Array(1000).fill(i));console.log('voll')</script>\
                 <script>function f(o){{{}}}console.log('übersetzt')</script></body></html>",
                "o.a[o.b]=o.c;".repeat(20_000)
            );
            (200, "Content-Type: text/html\r\n", html)
        });
        let (r, _) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 4000, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        assert!(k.contains("log: voll") && !k.contains("übersetzt"), "die Füllung trifft das Übersetzen nicht mehr: {k}");
        assert_eq!(ohne_js_rueckfaelle(), 1, "ein Rückfall: {k}");
    }

    /// Gegenprobe: Ein echter Schreibfehler im Skript schaltet JavaScript
    /// nicht ab, das nächste Skript läuft
    #[test]
    fn schreibfehler_ohne_rueckfall() {
        c(schreibfehler_ohne_rueckfall_innen);
    }

    fn schreibfehler_ohne_rueckfall_innen() {
        if im_eigenen_prozess("schreibfehler_ohne_rueckfall") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = "<html><body>Inhalt<script>f() = = 2;</script><script>console.log('weiter')</script></body></html>";
        lauf_mit(&data_url(html), 480, 320, 1500, true).expect("Bild");
        let k = js_konsole(true);
        assert!(k.contains("SyntaxError") && k.contains("weiter"), "{k}");
        assert_eq!(ohne_js_rueckfaelle(), 0, "{k}");
    }

    /// Review Q2: NetSurf meldet auch den Ladebeginn eines Iframes an das
    /// Hauptfenster. Das ist kein neues Laden: sonst zählte der Iframe des
    /// ersten Ladens als Neuladen ohne JavaScript, der Hinweis stand nur
    /// kurz da und fehlte nach dem echten Neuladen.
    #[test]
    fn ohne_js_hinweis_mit_iframe() {
        c(ohne_js_hinweis_mit_iframe_innen);
    }

    fn ohne_js_hinweis_mit_iframe_innen() {
        if im_eigenen_prozess("ohne_js_hinweis_mit_iframe") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let port = pruefserver(|_| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            (200, "Content-Type: text/html\r\n", "<html><body>rahmen</body></html>".into())
        });
        let html = format!(
            r#"<html><body style="margin:0;background:white">
<div style="width:200px;height:100px;background:#0000ff"></div>
<script>
const a = []; while (true) a.push(new Array(1000).fill(1));
</script>
<iframe src="http://127.0.0.1:{port}/a" width="100" height="40"></iframe>
<iframe src="http://127.0.0.1:{port}/b" width="100" height="40"></iframe>
</body></html>"#
        );
        // (der Hinweis bleibt 5 s stehen)
        let (r, bild) = lauf_mit(&data_url(&html), 480, 320, 3500, true).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(ohne_js_rueckfaelle(), 1, "ein Rückfall");
        assert_eq!(meldung(), "JavaScript-Speicher voll – Seite ohne JavaScript angezeigt");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste nach dem Neuladen noch da");
    }

    /// Z24: Prüfserver, der ganze Anfragen (Kopf und Körper) aufzeichnet;
    /// `antwort` bekommt die Anfrage und gibt die ganze Antwort zurück
    fn mitschreibender_server(antwort: fn(&str) -> String) -> (u16, std::sync::Arc<Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let log = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let l = log.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let l = l.clone();
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut kopf = Vec::new();
                    let mut b = [0u8; 1];
                    while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                        kopf.push(b[0]);
                    }
                    let k = String::from_utf8_lossy(&kopf).to_string();
                    let laenge = k
                        .lines()
                        .find_map(|z| z.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    let mut rumpf = vec![0u8; laenge];
                    let _ = s.read_exact(&mut rumpf);
                    let ganz = format!("{k}{}", String::from_utf8_lossy(&rumpf));
                    l.lock().unwrap().push(ganz.clone());
                    let _ = s.write_all(antwort(&ganz).as_bytes());
                });
            }
        });
        (port, log)
    }

    /// K283: Eine Seite mit Passwort (viele Router): Name und Passwort
    /// eingeben, zuerst falsch. Danach weisen sich auch ihre Teile aus.
    #[test]
    fn anmelden_am_router() {
        c(anmelden_am_router_innen);
    }

    fn anmelden_am_router_innen() {
        if im_eigenen_prozess("anmelden_am_router") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let (port, log) = mitschreibender_server(|anfrage| {
            let pfad = anfrage.split(' ').nth(1).unwrap_or("");
            // admin:geheim
            let rein = anfrage.contains("Authorization: Basic YWRtaW46Z2VoZWlt\r\n");
            let (kopf, inhalt) = match pfad {
                _ if !rein => ("401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"x\", nonce=\"1\"\r\nWWW-Authenticate: basic realm=\"Mein <b>Router\"\r\nContent-Type: text/html", "<html><body style='background:red'>401</body></html>"),
                "/a/stil.css" => ("200 OK\r\nContent-Type: text/css", "body{background:#00ff00}"),
                "/a/" => ("200 OK\r\nContent-Type: text/html", "<html><head><link rel=stylesheet href=stil.css></head><body>drin<script>fetch('../b/daten').then(r=>console.log('daten',r.status))</script></body></html>"),
                _ => ("200 OK\r\nContent-Type: text/plain", "x"),
            };
            format!("HTTP/1.1 {kopf}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{inhalt}", inhalt.len())
        });
        let url = format!("http://127.0.0.1:{port}/a/");
        // Name, falsches Passwort, „Anmelden“; danach steht beides noch da:
        // das Passwort löschen und richtig eingeben
        let eingabe = "1500:360:218;1600:T:admin;2000:360:261;2100:T:falsch;2500:450:326;\
                       4500:500:261;4600:T:\\b\\b\\b\\b\\b\\bgeheim;5200:450:326";
        assert!(c_umgebung("NS_TEST_EINGABE", if std::env::var_os("NS_ZEIGEN").is_some_and(|v| v == "2") { &eingabe[..62] } else { eingabe }));
        let (r, bild) = lauf_mit(&url, 640, 400, 7500, true).expect("Bild");
        assert!(c_umgebung("NS_TEST_EINGABE", ""));
        zeigen(&bild, "anmelden");
        let (log, k) = (log.lock().unwrap(), js_konsole(true));
        let seite: Vec<_> = log.iter().filter(|a| a.starts_with("GET /a/ ")).map(|a| a.lines().find_map(|z| z.strip_prefix("Authorization: Basic ")).unwrap_or("-")).collect();
        // (falsch schickt NetSurf ein zweites Mal, ehe es wieder fragt)
        assert!(seite[0] == "-" && seite[1..seite.len() - 1].iter().all(|a| *a == "YWRtaW46ZmFsc2No") && seite.last() == Some(&"YWRtaW46Z2VoZWlt"), "{seite:?}");
        assert!(r == 0 && k.contains("daten 200"), "{k}");
        assert_eq!(log.iter().filter(|a| a.starts_with("GET /a/stil.css ")).count(), 1, "gleich mit Ausweis");
        assert_eq!(bild.px[300 * bild.breite + 320] & 0xFF_FFFF, 0x00_FF00, "Stil der Seite");
        // (nur „Lädt …“; nach Name und Passwort zu fragen, ist kein Fehler)
        assert!(!meldung().contains("Fehler"), "{}", meldung());
    }

    /// Z24 (Review der Browser-Anbindung): Startet der Transport einen
    /// Abruf nicht (Speicher), kommt eine Fehlermeldung. Vorher reihte
    /// NetSurf den Abruf wieder ein und niemand fragte ihn mehr ab – die
    /// Seite blieb bei „Lädt …“ stehen.
    #[test]
    fn abruf_startfehler_meldet_fehler() {
        c(abruf_startfehler_meldet_fehler_innen);
    }

    fn abruf_startfehler_meldet_fehler_innen() {
        if im_eigenen_prozess("abruf_startfehler_meldet_fehler") {
            return;
        }
        ressourcen();
        // 32 Bit laufen die Tests in einem Prozess: Schalter danach löschen
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TRANSPORT_TEST_KEIN_START", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_TRANSPORT_TEST_KEIN_START", "1"));
        let (r, bild) = lauf_mit("http://127.0.0.1:1/", 640, 360, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(meldung(), "Fehler beim Laden: zu wenig Speicher (Seite zu gross)");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Fehler), "rote Leiste oben");
    }

    /// Z24: Viele Cookies einer Seite ergeben höchstens COOKIE_MAX (8000)
    /// Zeichen in der Cookie-Zeile, an einer Cookie-Grenze gekürzt. Am
    /// Board passte eine längere Zeile nicht in den Sendepuffer.
    #[test]
    fn cookie_zeile_begrenzt() {
        c(cookie_zeile_begrenzt_innen);
    }

    fn cookie_zeile_begrenzt_innen() {
        if im_eigenen_prozess("cookie_zeile_begrenzt") {
            return;
        }
        ressourcen();
        let (port, log) = mitschreibender_server(|anfrage| {
            if anfrage.starts_with("GET /start ") {
                let mut a = String::from("HTTP/1.0 302 Found\r\nLocation: /ziel\r\n");
                for i in 0..12 {
                    a += &format!("Set-Cookie: c{i}={}; Path=/\r\n", "w".repeat(900));
                }
                a + "Content-Length: 0\r\n\r\n"
            } else {
                let seite = "<html><body style='margin:0;background:#00ff00'>ziel</body></html>";
                format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{seite}", seite.len())
            }
        });
        let (r, _bild) = lauf(&format!("http://127.0.0.1:{port}/start"), 480, 320, 3000).expect("Bild");
        assert_eq!(r, 0);
        let a = log.lock().unwrap().clone();
        let ziel = a.iter().find(|k| k.starts_with("GET /ziel ")).expect("Weiterleitung befolgt");
        let zeile = ziel.lines().find_map(|z| z.strip_prefix("Cookie: ")).expect("Cookie-Zeile");
        println!("Cookie-Zeile: {} Zeichen", zeile.len());
        assert!(zeile.len() <= 8000, "höchstens 8000 Zeichen: {}", zeile.len());
        assert!(zeile.len() > 7000, "so viele ganze Cookies wie passen: {}", zeile.len());
        assert!(zeile.split("; ").all(|c| c.len() == 4 + 900 || c.len() == 3 + 900 || c.starts_with('$')), "nur ganze Cookies");
    }

    /// Z24: multipart/form-data – ein Feldname mit Anführungszeichen wird
    /// maskiert (%22), ein langer Name (600 Zeichen) bricht den Teilkopf
    /// nicht mehr ab (vorher 512-Byte-Puffer: die Leerzeile vor dem Wert
    /// fehlte, der Wert landete im Kopf).
    #[test]
    fn multipart_namen() {
        c(multipart_namen_innen);
    }

    fn multipart_namen_innen() {
        if im_eigenen_prozess("multipart_namen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let (port, log) = mitschreibender_server(|anfrage| {
            let seite = if anfrage.starts_with("GET / ") {
                format!(
                    r#"<html><body style="margin:0;background:white">
<form id="f" action="/senden" method="post" enctype="multipart/form-data">
<input name='a"b' value="eins">
<input name="{}" value="zwei">
</form>
<script>setTimeout(() => document.getElementById('f').submit(), 300);</script>
</body></html>"#,
                    "n".repeat(600)
                )
            } else {
                "<html><body style='background:#00ff00'>ok</body></html>".to_string()
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{seite}", seite.len())
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 3000, true).expect("Bild");
        assert_eq!(r, 0);
        let a = log.lock().unwrap().clone();
        let post = a.iter().find(|k| k.starts_with("POST /senden ")).expect("Formular abgeschickt");
        println!("{}", &post[post.len().saturating_sub(1200)..]);
        assert!(post.contains("Content-Disposition: form-data; name=\"a%22b\"\r\n\r\neins\r\n"), "maskierter Name");
        let lang = format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\nzwei\r\n", "n".repeat(600));
        assert!(post.contains(&lang), "langer Name ganz, Wert nach der Leerzeile");
    }

    /// Z24: Sprengt das Skript eines Iframes die JS-Speichergrenze, wird
    /// nur sein JavaScript abgeschaltet – kein Neuladen des Iframe-Fensters
    /// (das mit der Seite abgeräumt wird, ohne dass das Neuladen davon
    /// erfährt) und kein Eintrag auf der Liste „ohne JavaScript“.
    #[test]
    fn iframe_js_speicher_ohne_neuladen() {
        c(iframe_js_speicher_ohne_neuladen_innen);
    }

    fn iframe_js_speicher_ohne_neuladen_innen() {
        if im_eigenen_prozess("iframe_js_speicher_ohne_neuladen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let port = pruefserver(|_| {
            (
                200,
                "Content-Type: text/html\r\n",
                "<html><body><script>const a = []; while (true) a.push(new Array(1000).fill(1));</script></body></html>".into(),
            )
        });
        let html = format!(
            r#"<html><body style="margin:0;background:white">
<div id="r" style="width:200px;height:100px;background:#0000ff"></div>
<iframe src="http://127.0.0.1:{port}/rahmen" width="100" height="40"></iframe>
<script>setTimeout(() => {{ document.getElementById('r').style.background = '#00ff00'; }}, 1500);</script>
</body></html>"#
        );
        let (r, bild) = lauf_mit(&data_url(&html), 480, 320, 4000, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        assert_eq!(ohne_js_rueckfaelle(), 0, "kein Rückfall wegen des Iframes");
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        assert!(gruen >= 200 * 70, "JavaScript der Seite läuft weiter: grün {gruen}");
    }

    /// Z24 (#11): Die HTML-Menge wird je Adresse gemerkt – lädt nach der
    /// grossen Seite noch ein Iframe HTML, kann die Seite nach einem
    /// Speicherfehler trotzdem gekürzt neu geladen werden (vorher galt nur
    /// die zuletzt empfangene Adresse, dann kam die Fehlerseite).
    #[test]
    fn html_menge_je_adresse() {
        c(html_menge_je_adresse_innen);
    }

    fn html_menge_je_adresse_innen() {
        if im_eigenen_prozess("html_menge_je_adresse") {
            return;
        }
        unsafe extern "C" {
            fn ns_abruf_kuerzen_text(url: *const core::ffi::c_char) -> bool;
            fn ns_abruf_grenze_von_text(url: *const core::ffi::c_char) -> usize;
            fn ns_abruf_grenze_text(url: *const core::ffi::c_char, grenze: usize);
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                // SAFETY: NULL löscht die gemerkte Adresse.
                unsafe { ns_abruf_grenze_text(core::ptr::null(), 0) };
            }
        }
        let _z = Zuruecksetzen;
        static GROSS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let (port, _log) = mitschreibender_server(|anfrage| {
            let seite = if anfrage.starts_with("GET /rahmen ") {
                std::thread::sleep(std::time::Duration::from_millis(300));
                "<html><body>rahmen</body></html>".to_string()
            } else {
                GROSS
                    .get_or_init(|| {
                        let mut h = String::from("<html><body style='margin:0;background:white'><p>anfang</p>");
                        while h.len() < 200_000 {
                            h.push_str("<!-- Fuelltext, damit die Seite gross wird ------------------------------ -->\n");
                        }
                        h + "<iframe src='/rahmen' width='100' height='40'></iframe></body></html>"
                    })
                    .clone()
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{seite}", seite.len())
        });
        let url = format!("http://127.0.0.1:{port}/");
        let (r, _bild) = lauf_mit(&url, 640, 360, 2500, false).expect("Bild");
        assert_eq!(r, 0);
        let menge = GROSS.get().expect("Seite geladen").len();
        let z = std::ffi::CString::new(url).unwrap();
        // SAFETY: gültige C-Zeichenkette, NetSurf läuft nicht mehr.
        assert!(unsafe { ns_abruf_kuerzen_text(z.as_ptr()) }, "Seite mit gemerkter Menge kürzbar");
        // SAFETY: wie oben.
        let grenze = unsafe { ns_abruf_grenze_von_text(z.as_ptr()) };
        assert!(grenze >= menge / 2 && grenze < menge, "{grenze} von {menge}");
    }

    /// Z24 (#14): Kopieren und Einfügen höchstens 256 KB (an einer
    /// Zeichengrenze gekürzt bzw. gar nicht eingefügt) – der ganze Text lag
    /// sonst mehrfach im Heap des Browsers, bei knappem Heap beendete der
    /// Kern den Browser.
    #[test]
    fn ablage_begrenzt() {
        c(ablage_begrenzt_innen);
    }

    fn ablage_begrenzt_innen() {
        // „ä“ hat 2 Bytes: 300 000 Bytes, die Grenze 262 144 fällt mitten
        // in ein Zeichen
        let gross = "ä".repeat(150_000);
        // SAFETY: Zeiger und Länge der Zeichenkette.
        unsafe { ns_ablage_setzen(gross.as_ptr(), gross.len()) };
        let drin = ablage_inhalt();
        assert_eq!(drin.len(), ABLAGE_MAX, "gekürzt auf die Grenze");
        assert!(gross.starts_with(&drin), "Anfang unverändert, ganze Zeichen");
        assert_eq!(ns_ablage_laenge(), ABLAGE_MAX, "Grenze selbst lässt sich einfügen");
        // grösser als die Grenze (anderes Programm): nichts einfügen
        #[cfg(target_pointer_width = "32")]
        kern::sys::ablage_text_setzen(&"x".repeat(ABLAGE_MAX + 1));
        #[cfg(not(target_pointer_width = "32"))]
        {
            *ABLAGE.lock().unwrap() = "x".repeat(ABLAGE_MAX + 1);
        }
        assert_eq!(ns_ablage_laenge(), 0, "zu gross: nichts einfügen");
        let klein = "kurz";
        // SAFETY: wie oben.
        unsafe { ns_ablage_setzen(klein.as_ptr(), klein.len()) };
        assert_eq!(ns_ablage_laenge(), 4);
    }

    /// Z24 (#15): Die Grenze von 5 Tabs gilt auch für Links mit
    /// target="_blank" (vorher nur für „+ Neuer Tab“): achtmal den Link
    /// antippen ergibt höchstens 5 Tabs.
    #[test]
    fn tabs_grenze_blank() {
        c(tabs_grenze_blank_innen);
    }

    fn tabs_grenze_blank_innen() {
        if im_eigenen_prozess("tabs_grenze_blank") {
            return;
        }
        unsafe extern "C" {
            fn ns_tabs_hoechststand() -> i32;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let (port, _log) = mitschreibender_server(|_| {
            let html = "<html><body style='margin:0;background:#00ff00'>\
                        <a href='/b' target='_blank' style='display:block;width:400px;height:200px;background:#ff0000'>x</a></body></html>";
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len())
        });
        let tipps: Vec<String> = (0..8).map(|i| format!("{}:100:100", 1000 + i * 500)).collect();
        assert!(c_umgebung("NS_TEST_EINGABE", &tipps.join(";")));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 6000, false).expect("Bild");
        assert_eq!(r, 0);
        // SAFETY: Zähler aus c/tabs.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_tabs_hoechststand() }, 5, "höchstens 5 Tabs");
    }

    /// Z83: In der Tab-Liste haben auch am Board (Arbeitsbereich 630 × 259)
    /// alle fünf Tabs Platz: der erste steht zuunterst und lässt sich wählen.
    #[test]
    fn tabs_liste_fuenf_im_fenster() {
        c(tabs_liste_fuenf_im_fenster_innen);
    }

    fn tabs_liste_fuenf_im_fenster_innen() {
        if im_eigenen_prozess("tabs_liste_fuenf_im_fenster") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let (port, _log) = mitschreibender_server(|k| {
            let farbe = if k.starts_with("GET /a ") { "#0000ff" } else { "#ff0000" };
            let html = format!(
                "<html><body style='margin:0;background:{farbe}'><a href='/b' target='_blank' style='display:block;width:300px;height:80px'>x</a></body></html>"
            );
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len())
        });
        let mut tipps: Vec<String> = (0..4).map(|i| format!("{}:200:90", 1000 + i * 600)).collect();
        let (x, y) = knopf("tabs", 630);
        tipps.push(format!("4000:{x}:{y}"));
        // unterste Zeile: (259 - 40 - 10 - 4) / 6 = 34 Punkte je Zeile
        tipps.push(format!("4800:100:{}", 40 + 4 + 5 * 34 + 16));
        assert!(c_umgebung("NS_TEST_EINGABE", &tipps.join(";")));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 630, 259, 6500, false).expect("Bild");
        assert_eq!(r, 0);
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count();
        assert!(blau > 60_000, "erster Tab gewählt: blau {blau}");
    }

    /// Die Tab-Liste bleibt zu sehen, wenn die Seite darunter fertig lädt,
    /// und die Meldungsleiste liegt nicht über ihren Knöpfen.
    #[test]
    fn tabs_liste_beim_laden() {
        je_fall(2, tabs_liste_beim_laden_innen);
    }

    fn tabs_liste_beim_laden_innen() {
        let fall = DESIGN_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("tabs_liste_beim_laden", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        let port = pruefserver(|pfad| {
            if pfad == "/b" {
                std::thread::sleep(std::time::Duration::from_secs(4));
            }
            (200, "Content-Type: text/html\r\n", "<html><body style='margin:0;background:#f00'><a href='/b' target='_blank' style='display:block;height:200px'>x</a></body></html>".into())
        });
        let (x, y) = knopf("tabs", 640);
        assert!(c_umgebung("NS_TEST_EINGABE", &format!("1000:100:100;2500:{x}:{y}")));
        // (0: lädt noch, 1: fertig)
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 640, 360, [4000, 8000][fall], false).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, ["tabs_liste_laedt", "tabs_liste_geladen"][fall]);
        assert!(!leiste_sichtbar(&bild, Meldungsfarbe::Laden), "{fall}: keine Leiste über den Knöpfen");
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        assert!(rot < 100, "{fall}: Seite über der Liste ({rot})");
    }

    /// Z24 (#16): Ein Download über der Grenze (hier per
    /// NS_DOWNLOAD_MAX_TEST 100 000 Bytes, sonst 1 GB) wird abgebrochen,
    /// die halbe Datei gelöscht, und sein Grund bleibt stehen (wurde vorher
    /// gleich durch „Download abgebrochen“ ersetzt).
    #[test]
    fn download_grenze() {
        c(download_grenze_innen);
    }

    fn download_grenze_innen() {
        if im_eigenen_prozess("download_grenze") {
            return;
        }
        unsafe extern "C" {
            fn ns_download_meldung() -> *const core::ffi::c_char;
        }
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_dlg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
                c_umgebung("NS_TEST_EINGABE", "");
                c_umgebung("NS_DOWNLOAD_MAX_TEST", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        assert!(c_umgebung("NS_DOWNLOAD_MAX_TEST", "100000"));
        let (port, _log) = mitschreibender_server(|anfrage| {
            if anfrage.starts_with("GET /datei ") {
                let inhalt = "d".repeat(200 * 1024);
                format!(
                    "HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\n\
                     Content-Disposition: attachment; filename=\"gross.bin\"\r\nContent-Length: {}\r\n\r\n{inhalt}",
                    inhalt.len()
                )
            } else {
                let html = "<html><body style='margin:0'><a href='/datei' style='display:block;width:400px;height:150px;background:#ff0000'>x</a></body></html>";
                format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len())
            }
        });
        assert!(c_umgebung("NS_TEST_EINGABE", "1200:100:110"));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3500, false).expect("Bild");
        assert_eq!(r, 0);
        let dl = ordner.join("Downloads");
        let namen: Vec<String> = std::fs::read_dir(&dl).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        // SAFETY: nullterminierter Text aus c/download.c, NetSurf läuft nicht mehr.
        let m = unsafe { std::ffi::CStr::from_ptr(ns_download_meldung()) }.to_string_lossy().into_owned();
        println!("Downloads: {namen:?}, Meldung: {m}");
        assert!(!dl.join("gross.bin").exists(), "abgebrochener Download gelöscht: {namen:?}");
        assert!(m.contains("zu gross") || m.contains("too large"), "Grund bleibt stehen: {m}");
        assert!(meldungen().trim_end().ends_with(&m), "auch in der Leiste: {}", meldungen());
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Browser schliessen, während eine Datei lädt: Sie bleibt nicht halb in
    /// Downloads liegen (und am Board nicht offen).
    #[test]
    fn download_beim_beenden() {
        c(download_beim_beenden_innen);
    }

    fn download_beim_beenden_innen() {
        if im_eigenen_prozess("download_beim_beenden") {
            return;
        }
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_dle_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        // sagt 200 KB an, schickt 50; der Rest kommt nicht (NS_TEST_HAENGT)
        assert!(c_umgebung("NS_TEST_HAENGT", "1"));
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut anfrage = [0; 2048];
                let _ = s.read(&mut anfrage);
                if !anfrage.starts_with(b"GET /datei ") {
                    let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n<body style='margin:0'><a href='/datei' style='display:block;width:400px;height:150px;background:#ff0000'>x</a>");
                    continue;
                }
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"halb.bin\"\r\nContent-Length: 204800\r\n\r\n");
                let _ = s.write_all(&[b'd'; 51200]);
            }
        });
        let dl = ordner.join("Downloads");
        let (halb, da) = (dl.join("halb.bin"), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (h, d) = (halb.clone(), da.clone());
        std::thread::spawn(move || {
            while !h.exists() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            d.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(c_umgebung("NS_TEST_EINGABE", "1200:100:110"));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3000, false).expect("Bild");
        c_umgebung("NS_TEST_HAENGT", "");
        c_umgebung("NS_TEST_EINGABE", "");
        c_umgebung("NS_DATEN_ORDNER", "");
        assert_eq!(r, 0);
        assert!(da.load(std::sync::atomic::Ordering::Relaxed), "Download lief");
        assert!(!halb.exists(), "halbe Datei ist weg");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Z24 (#6): Verlauf und Cookies werden nach dem Laden gesichert, nicht
    /// erst beim sauberen Beenden (hier per NS_TEST_ENDE_OHNE_SPEICHERN wie
    /// nach einem Absturz übersprungen), atomar über „.neu“.
    #[test]
    fn daten_zwischendurch_gesichert() {
        c(daten_zwischendurch_gesichert_innen);
    }

    fn daten_zwischendurch_gesichert_innen() {
        if im_eigenen_prozess("daten_zwischendurch_gesichert") {
            return;
        }
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_sich_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
                c_umgebung("NS_TEST_ENDE_OHNE_SPEICHERN", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        assert!(c_umgebung("NS_TEST_ENDE_OHNE_SPEICHERN", "1"));
        let (port, _log) = mitschreibender_server(|_| {
            let html = "<html><head><title>Sicher</title></head><body style='margin:0;background:#00ff00'>x</body></html>";
            format!(
                "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\
                 Set-Cookie: dauer=ja; Expires=Wed, 01 Jan 2031 00:00:00 GMT; Path=/\r\nContent-Length: {}\r\n\r\n{html}",
                html.len()
            )
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 8000, false).expect("Bild");
        assert_eq!(r, 0);
        let namen: Vec<String> = std::fs::read_dir(&ordner).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        println!("Datenordner: {namen:?}");
        let cookies = std::fs::read_to_string(ordner.join("Cookies")).unwrap_or_default();
        assert!(cookies.contains("dauer"), "Cookie gesichert: {cookies}");
        assert!(ordner.join("Adressen").exists(), "Verlauf gesichert: {namen:?}");
        assert!(!namen.iter().any(|n| n.ends_with(".neu")), "keine Hilfsdatei übrig: {namen:?}");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Z24-Review: Bei vollem Speicher (hier NS_TEST_PLATZ_FREI=0) wird
    /// die neue, womöglich abgeschnittene Datei verworfen – die alte bleibt.
    #[test]
    fn daten_voll_alte_bleibt() {
        c(daten_voll_alte_bleibt_innen);
    }

    fn daten_voll_alte_bleibt_innen() {
        if im_eigenen_prozess("daten_voll_alte_bleibt") {
            return;
        }
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_voll_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let alt = "# alte Cookies\n";
        std::fs::write(ordner.join("Cookies"), alt).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
                c_umgebung("NS_TEST_ENDE_OHNE_SPEICHERN", "");
                c_umgebung("NS_TEST_PLATZ_FREI", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        assert!(c_umgebung("NS_TEST_ENDE_OHNE_SPEICHERN", "1"));
        assert!(c_umgebung("NS_TEST_PLATZ_FREI", "0"));
        let (port, _log) = mitschreibender_server(|_| {
            let html = "<html><body style='margin:0;background:#00ff00'>x</body></html>";
            format!(
                "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\
                 Set-Cookie: neu=ja; Expires=Wed, 01 Jan 2031 00:00:00 GMT; Path=/\r\nContent-Length: {}\r\n\r\n{html}",
                html.len()
            )
        });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 8000, false).expect("Bild");
        assert_eq!(r, 0);
        let namen: Vec<String> = std::fs::read_dir(&ordner).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        assert_eq!(std::fs::read_to_string(ordner.join("Cookies")).unwrap_or_default(), alt, "alte Datei bleibt: {namen:?}");
        assert!(!namen.iter().any(|n| n.ends_with(".neu")), "keine Hilfsdatei übrig: {namen:?}");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Q2.4: Fehler beim Laden – die Texte des Board-Abrufs
    /// (c/transport_esp.c, Deutsch) ergeben den kurzen Text der Leiste:
    /// Zertifikat, Zeitüberschreitung, Adresse nicht gefunden, keine
    /// Verbindung.
    #[test]
    fn meldung_fehlertexte() {
        unsafe extern "C" {
            fn ns_meldung_fehlertext(code: i32, text: *const core::ffi::c_char) -> *const core::ffi::c_char;
        }
        // deutsche Texte (die englischen prüft meldungsleiste_englisch)
        assert!(c_umgebung("LANGUAGE", "de"));
        let fall = |t: &str| {
            let c = std::ffi::CString::new(t).unwrap();
            // SAFETY: reine Funktion, gibt einen statischen Text zurück; Code 0
            // (OK) – zugeordnet wird nach dem Text des Abrufs.
            unsafe { std::ffi::CStr::from_ptr(ns_meldung_fehlertext(0, c.as_ptr())) }.to_string_lossy().into_owned()
        };
        for (eingabe, soll) in [
            ("Sichere Verbindung zu expired.badssl.com gescheitert (TLS): Zertifikat ungültig, abgelaufen oder die Uhrzeit stimmt nicht.", "Zertifikat ungültig"),
            ("Verbindung abgebrochen (Zeitüberschreitung)", "Zeitüberschreitung"),
            ("Keine Verbindung ins Internet: 10.255.255.1 (10.255.255.1) antwortet nicht. Das WLAN ist verbunden", "Zeitüberschreitung"),
            ("Keine Antwort vom Server", "Zeitüberschreitung"),
            ("Kein WLAN. In den Einstellungen verbinden.", "kein WLAN"),
            ("Adresse x.invalid nicht gefunden (DNS-Fehler): Der Namensserver antwortet nicht", "Adresse nicht gefunden"),
            ("Rechner nicht gefunden", "Adresse nicht gefunden"),
            ("Der Server 127.0.0.1 (127.0.0.1) lehnt die Verbindung auf Port 1 ab.", "keine Verbindung"),
            ("Verbindung abgelehnt", "keine Verbindung"),
            ("Verbindung abgebrochen (Fehler beim Lesen der Antwort)", "Verbindung abgebrochen"),
        ] {
            assert_eq!(fall(eingabe), format!("Fehler beim Laden: {soll}"), "{eingabe}");
        }
        // NetSurf: Speicher voll (NSERROR_NOMEM = 2) ist keine Verbindungsfrage
        // (20min.ch am Board 05.12.: die Leiste sagte „keine Verbindung“)
        let leer = std::ffi::CString::new("").unwrap();
        // SAFETY: reine Funktion, statischer Text
        let ist = unsafe { std::ffi::CStr::from_ptr(ns_meldung_fehlertext(2, leer.as_ptr())) }.to_string_lossy().into_owned();
        assert_eq!(ist, "Fehler beim Laden: zu wenig Speicher (Seite zu gross)");
    }

    /// Q2.4: zuletzt in der Meldungsleiste gezeigter Text (c/meldung.c).
    fn meldung() -> String {
        unsafe extern "C" {
            fn ns_meldung_text() -> *const core::ffi::c_char;
        }
        // SAFETY: nullterminierter statischer Text aus c/meldung.c.
        unsafe { std::ffi::CStr::from_ptr(ns_meldung_text()) }.to_string_lossy().into_owned()
    }

    /// Q2.4: Ist die Meldungsleiste zu sehen (Werkzeugleiste bis y 40, Leiste
    /// 40–62)? Ihr Grund hängt vom Design ab: rechts, neben dem Text, ist
    /// die Zeile einfarbig und nicht weiss; das Zeichen links hat die Farbe
    /// der Meldung.
    fn leiste_sichtbar(bild: &Bild, zeichen: Meldungsfarbe) -> bool {
        let b = bild.breite as usize;
        let punkt = |x: usize, y: usize| bild.px[y * b + x] & 0xFF_FFFF;
        let grund = punkt(b - 40, 50);
        let kanal = |c: u32| ((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32);
        let farbig = (44..58).flat_map(|y| (8..26).map(move |x| (x, y))).filter(|&(x, y)| {
            let (r, g, bl) = kanal(punkt(x, y));
            match zeichen {
                Meldungsfarbe::Laden => bl > r + 60,
                Meldungsfarbe::Hinweis => r > bl + 60 && g > bl + 20,
                Meldungsfarbe::Fehler => r > g + 80 && r > bl + 80,
            }
        });
        grund != 0xFF_FFFF && (b - 60..b - 20).all(|x| punkt(x, 50) == grund) && farbig.count() >= 12
    }

    enum Meldungsfarbe {
        Laden,
        Hinweis,
        Fehler,
    }

    /// Z83: Mitte eines Knopfs der Werkzeugleiste bei `breite` Punkten:
    /// links Zurück, Vor, Laden; rechts Stern, Tabs, Menü.
    fn knopf(name: &str, breite: i32) -> (i32, i32) {
        let x = match name {
            "zurueck" => 22,
            "vor" => 64,
            "laden" => 106,
            "adresse" => breite / 2,
            "stern" => breite - 106,
            "tabs" => breite - 64,
            "menue" => breite - 22,
            _ => panic!("{name}"),
        };
        (x, 20)
    }

    /// Q2.4: „Lädt …“ während des Ladens (Antwort nach 4 s, Bild nach 2 s) –
    /// keine leere weisse Seite; Bildschirmfoto.
    #[test]
    fn meldungsleiste_laedt() {
        let faelle = match std::env::var("NS_FALL").ok().and_then(|f| f.parse::<usize>().ok()) {
            Some(f) => f..f + 1,
            None => 0..2,
        };
        for i in faelle {
            LAEDT_FALL.store(i, core::sync::atomic::Ordering::Relaxed);
            c(meldungsleiste_laedt_innen);
        }
    }

    /// (nicht DESIGN_FALL: Das verstellt ein anderer Test, der gleichzeitig wartet)
    static LAEDT_FALL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    fn meldungsleiste_laedt_innen() {
        // (1: dunkles Design)
        let fall = LAEDT_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("meldungsleiste_laedt", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        let port = pruefserver(|_| {
            std::thread::sleep(std::time::Duration::from_secs(4));
            (200, "Content-Type: text/html\r\n", "<html><body>spaet</body></html>".into())
        });
        kern::dunkel::AN.store(fall == 1, core::sync::atomic::Ordering::Relaxed);
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 2000, false).expect("Bild");
        kern::dunkel::AN.store(false, core::sync::atomic::Ordering::Relaxed);
        assert_eq!(r, 0);
        assert!(meldung().starts_with("Lädt"), "während des Ladens: {:?}", meldung());
        // (dunkel blitzte es beim Öffnen weiss auf)
        let mitte = bild.px[bild.breite * bild.hoehe * 2 / 3 + bild.breite / 2] & 0xFF_FFFF;
        assert_eq!(mitte, [0xF3_F6FB, 0x12_1A2A][fall], "noch keine Seite: {mitte:06x}");
        if fall == 1 {
            return;
        }
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Laden), "graue Leiste oben – keine leere weisse Seite");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("q24_pc_laedt.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
    }

    /// Q2.4: Fehler beim Laden – geschlossener Port: „keine Verbindung“
    /// (rote Leiste oben); Bildschirmfoto.
    #[test]
    fn meldungsleiste_keine_verbindung() {
        c(meldungsleiste_keine_verbindung_innen);
    }

    fn meldungsleiste_keine_verbindung_innen() {
        if im_eigenen_prozess("meldungsleiste_keine_verbindung") {
            return;
        }
        ressourcen();
        let (r, bild) = lauf_mit("http://127.0.0.1:1/", 640, 360, 6000, false).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(meldung(), "Fehler beim Laden: keine Verbindung");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Fehler), "rote Leiste oben");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("q24_pc_keine_verbindung.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
    }

    /// Eine Seite, die immer wieder weiterleitet, ist keine Frage der
    /// Verbindung.
    #[test]
    fn meldungsleiste_umleitung() {
        c(meldungsleiste_umleitung_innen);
    }

    fn meldungsleiste_umleitung_innen() {
        if im_eigenen_prozess("meldungsleiste_umleitung") {
            return;
        }
        ressourcen();
        let port = pruefserver(|pfad| if pfad == "/a" { (302, "Location: /b\r\n", String::new()) } else { (302, "Location: /a\r\n", String::new()) });
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 3000, false).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(meldung(), "Fehler beim Laden: Die Seite leitet endlos weiter");
    }

    /// Seiten, die erst ihr JavaScript zeichnet und die hier weiss bleiben,
    /// sagen es. Kommt der Inhalt nur spät, verschwindet der Satz wieder.
    #[test]
    fn meldungsleiste_leere_seite() {
        je_fall(4, meldungsleiste_leere_seite_innen);
    }

    fn meldungsleiste_leere_seite_innen() {
        let fall = DESIGN_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("meldungsleiste_leere_seite", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        const LEER: &str = "Diese Website zeigt hier nichts an. Versuche es am Handy oder Computer.";
        let port = pruefserver(|pfad| {
            let rumpf = match pfad {
                "/app" => "<style>body { background: #fbfbfd }</style><div id=root style='height:300px;background:#fff url(/warten.svg)'></div><p style='visibility:hidden'>a</p><a style='position:absolute;left:-9999px'>Zum Inhalt</a><script>1</script>",
                "/spaet" => "<div id=root></div><script>setTimeout(() => { document.getElementById('root').textContent = 'da' }, 4500)</script>",
                "/warten.svg" => return (200, "Content-Type: image/svg+xml\r\n", "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'></svg>".into()),
                "/bild" => "<div style='height:50px;background:#048'></div>",
                _ => "<p>da</p>",
            };
            (200, "Content-Type: text/html; charset=utf-8\r\n", format!("<!DOCTYPE html><html><head><title>x</title></head><body>{rumpf}</body></html>"))
        });
        // gezeigt, und am Ende noch zu sehen?
        let (pfad, ms, gezeigt, da) = [("/app", 5000, true, true), ("/spaet", 9000, true, false), ("/bild", 5000, false, false), ("/text", 5000, false, false)][fall];
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}{pfad}"), 640, 360, ms, true).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!((meldung() == LEER, leiste_sichtbar(&bild, Meldungsfarbe::Hinweis)), (gezeigt, da), "{pfad}: {}", meldung());
    }

    /// Voller Speicher mitten beim Laden (K303): Seiten mit Stylesheets,
    /// Klassen, Cookies und Bildern gehen in schneller Folge auf, während
    /// immer wieder eine Anfrage um Speicher scheitert. Der Browser darf
    /// dabei nicht abstürzen und zeigt danach wieder ganze Seiten.
    #[test]
    fn voller_speicher() {
        c(voller_speicher_innen);
    }

    fn voller_speicher_innen() {
        if im_eigenen_prozess("voller_speicher") {
            return;
        }
        ressourcen();
        struct Aus;
        impl Drop for Aus {
            fn drop(&mut self) {
                kern::heap::TEST_AUSFALL.store(0, std::sync::atomic::Ordering::Relaxed);
                kern::heap::TEST_GIFT.store(false, std::sync::atomic::Ordering::Relaxed);
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _aus = Aus;
        let port = pruefserver(|pfad| {
            let nr = pfad.rsplit('/').next().unwrap_or("");
            if pfad == "/ende" {
                return (200, "Content-Type: text/html\r\n", "<!DOCTYPE html><body style='margin:0'><div style='height:300px;background:#0a0'></div>".into());
            }
            if pfad.starts_with("/stil") {
                return (200, "Content-Type: text/css\r\n", (0..80).map(|i| format!(".k{i}x{nr} {{ color: #123; margin: {i}px; background-image: url(/bild/{i}x{nr}) }}")).collect());
            }
            if pfad.starts_with("/bild") {
                return (200, "Content-Type: image/svg+xml\r\n", "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'><circle r='9' cx='9' cy='9' fill='red'/></svg>".into());
            }
            let stile: String = (0..4).map(|i| format!("<link rel=stylesheet href=/stil/{nr}{i}>")).collect();
            let teile: String = (0..120).map(|i| format!("<div id=d{i} class='k{i}x{nr}0 teil a{nr} b{i}'><a href='http://rechner{i}.example/{nr}'>Text {i}</a><img src=/bild/{nr}y{i}></div>")).collect();
            (200, "Content-Type: text/html\r\nSet-Cookie: s=1; Path=/\r\n", format!("<!DOCTYPE html><html><head><title>{nr}</title>{stile}</head><body>{teile}</body></html>"))
        });
        let mut schritte: Vec<String> = (0..24).map(|i| format!("{}:A:http://127.0.0.1:{port}/s/{i}", 1500 + i * 400)).collect();
        schritte.push(format!("12500:A:http://127.0.0.1:{port}/ende"));
        assert!(c_umgebung("NS_TEST_EINGABE", &schritte.join(";")));
        kern::heap::TEST_GIFT.store(true, std::sync::atomic::Ordering::Relaxed);
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1400));
            kern::heap::TEST_AUSFALL.store(300, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(10_000));
            kern::heap::TEST_AUSFALL.store(0, std::sync::atomic::Ordering::Relaxed);
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/s/anfang"), 640, 360, 16_000, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "voller_speicher");
        assert_eq!(seite_farbe(&bild, 320, 150), 0x00_AA00, "danach wieder eine ganze Seite");
    }

    /// Schickt der Server nur den Fehler und keinen Inhalt, bliebe die Seite
    /// ohne ein Wort leer. Leere Teile der Seite zählen nicht.
    #[test]
    fn meldungsleiste_leere_antwort() {
        c(meldungsleiste_leere_antwort_innen);
    }

    fn meldungsleiste_leere_antwort_innen() {
        if im_eigenen_prozess("meldungsleiste_leere_antwort") {
            return;
        }
        ressourcen();
        let port = pruefserver(|pfad| match pfad {
            "/" => (200, "Content-Type: text/html\r\n", "<html><body><img src='/teil.png'><script src='/teil.js'></script>da<script>setTimeout(() => location.href = '/weg', 900)</script></body></html>".into()),
            "/weg" => (404, "Content-Type: text/html\r\n", String::new()),
            _ => (500, "Content-Type: text/html\r\n", String::new()),
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 3000, true).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(meldung(), "Leere Antwort vom Server (404)");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Fehler), "rote Leiste oben");
        assert!(!meldungen().contains("(500)"), "{}", meldungen());
    }

    /// 1.0.7: Die Meldungsleiste folgt der Spracheinstellung (LANGUAGE),
    /// Englisch ist Standard: geschlossener Port → „Error loading: no
    /// connection“; Bildschirmfoto. Dazu die übrigen englischen Texte.
    #[test]
    fn meldungsleiste_englisch() {
        c(meldungsleiste_englisch_innen);
    }

    fn meldungsleiste_englisch_innen() {
        if im_eigenen_prozess("meldungsleiste_englisch") {
            return;
        }
        ressourcen();
        assert!(c_umgebung("LANGUAGE", "en"));
        let (r, bild) = lauf_mit("http://127.0.0.1:1/", 640, 360, 6000, false).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(meldung(), "Error loading: no connection");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Fehler), "rote Leiste oben");
        // Detailzeile der Fehlerseite (Text des Abrufs) ebenfalls Englisch
        unsafe extern "C" {
            fn ns_meldung_grund() -> *const core::ffi::c_char;
        }
        // SAFETY: statischer Puffer in c/meldung.c, NetSurf ist beendet
        let grund = unsafe { std::ffi::CStr::from_ptr(ns_meldung_grund()) }.to_string_lossy().into_owned();
        assert_eq!(grund, "Connection refused");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("q107_pc_englisch.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        unsafe extern "C" {
            fn ns_meldung_fehlertext(code: i32, text: *const core::ffi::c_char) -> *const core::ffi::c_char;
        }
        for (eingabe, soll) in [
            ("Zertifikat ungültig (TLS)", "Error loading: certificate invalid"),
            ("Zeitüberschreitung", "Error loading: timeout"),
            ("Adresse x.invalid nicht gefunden", "Error loading: address not found"),
            ("Verbindung abgebrochen (Fehler beim Lesen der Antwort)", "Error loading: connection aborted"),
            // englische Texte des Board-Abrufs (c/transport_esp.c)
            ("Secure connection to x failed (TLS): certificate invalid or expired, or the clock is wrong.", "Error loading: certificate invalid"),
            ("Address x.invalid not found (DNS error): the name server does not answer", "Error loading: address not found"),
            ("No connection to the internet: 10.255.255.1 (10.255.255.1) does not answer.", "Error loading: timeout"),
            ("No response from the server", "Error loading: timeout"),
            ("Connection aborted (timeout)", "Error loading: timeout"),
            ("Connection aborted (error reading the response)", "Error loading: connection aborted"),
            ("Not enough memory for another connection", "Error loading: not enough memory (page too large)"),
            ("The server 127.0.0.1 (127.0.0.1) refuses the connection on port 1.", "Error loading: no connection"),
        ] {
            let c = std::ffi::CString::new(eingabe).unwrap();
            // SAFETY: reine Funktion, gibt einen statischen Text zurück
            let ist = unsafe { std::ffi::CStr::from_ptr(ns_meldung_fehlertext(0, c.as_ptr())) }.to_string_lossy().into_owned();
            assert_eq!(ist, soll, "{eingabe}");
        }
        // ohne Angabe: Englisch
        assert!(c_umgebung("LANGUAGE", ""));
        let c = std::ffi::CString::new("Verbindung abgelehnt").unwrap();
        // SAFETY: wie oben
        let ist = unsafe { std::ffi::CStr::from_ptr(ns_meldung_fehlertext(0, c.as_ptr())) }.to_string_lossy().into_owned();
        assert_eq!(ist, "Error loading: no connection");
    }

    /// Q3: JavaScript darf den Heap des Programms nur bis auf eine Reserve
    /// füllen (NS_JS_RESERVE, am Board 3 MB), statt einer festen kleinen
    /// Grenze. Ein Skript mit etwa 2,4 MB (über der alten festen Grenze von
    /// 2 MB) läuft, wenn über der Reserve 8 MB frei sind; ist dort nur 1 MB
    /// frei, bricht es ab und die Seite kommt ohne JavaScript (Rückfall).
    /// Die Grenze der Laufzeit (16 MB am PC) greift dabei nicht.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn js_reserve_im_heap() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SPIELRAUM: AtomicUsize = AtomicUsize::new(0);
        static ERGEBNIS: Mutex<Vec<(usize, u32, String)>> = Mutex::new(Vec::new());
        unsafe extern "C" {
            fn ns_js_reserve_setzen(r: usize);
        }
        fn einmal() {
            ressourcen();
            js_konsole(true);
            let html = r#"<html><body style="margin:0;background:white"><div id="r"></div>
<script>
const a = new Array(300000).fill(1.5);
document.getElementById('r').innerHTML = '<div style="width:200px;height:100px;background:#00ff00"></div>';
</script></body></html>"#;
            let frei = super::ns_programm_frei();
            assert!(frei < usize::MAX, "im Programm");
            // SAFETY: setzt nur die Reserve in c/js_quickjs.c (dieses Programm).
            unsafe { ns_js_reserve_setzen(frei - SPIELRAUM.load(Ordering::Relaxed)) };
            let (r, bild) = lauf_mit(&data_url(html), 480, 320, 3000, true).expect("Bild");
            assert_eq!(r, 0);
            let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
            ERGEBNIS.lock().unwrap().push((gruen, ohne_js_rueckfaelle(), js_konsole(true)));
        }
        ERGEBNIS.lock().unwrap().clear();
        SPIELRAUM.store(8 << 20, Ordering::Relaxed);
        c(einmal);
        SPIELRAUM.store(1 << 20, Ordering::Relaxed);
        c(einmal);
        let e = ERGEBNIS.lock().unwrap();
        let (gruen, rueck, k) = &e[0];
        assert!(*gruen >= 200 * 100 * 9 / 10 && *rueck == 0, "8 MB Spielraum: grün {gruen}, Rückfälle {rueck}, Konsole {k}");
        let (gruen, rueck, k) = &e[1];
        assert!(*gruen == 0 && *rueck == 1, "1 MB Spielraum: grün {gruen}, Rückfälle {rueck}, Konsole {k}");
        assert!(k.contains("out of memory") || k.contains("Fehler: null"), "{k}");
    }

    /// Q3: nicht verstandene CSS-Deklarationen werden nach Art gezählt –
    /// unbekannte Eigenschaft, unbekannte Funktion im Wert, ungültiger Wert;
    /// Präfixe zusammengefasst.
    #[test]
    fn css_luecken_gezaehlt() {
        c(css_luecken_innen);
    }

    fn css_luecken_innen() {
        if im_eigenen_prozess("css_luecken_gezaehlt") {
            return;
        }
        ressourcen();
        let html = r#"<html><head><style>
:root { --farbe: red; --abstand: 4px; }
.a { color: var(--farbe); width: calc(50% - 5vw); transform: none; -webkit-box-flex: 1; -webkit-line-clamp: 2; }
.b { margin: var(--abstand); color: blue; width: 50%; display: grid; }
</style></head><body style="margin:0"><div class="a b">x</div></body></html>"#;
        let (r, _bild) = lauf(&data_url(html), 320, 200, 1500).expect("Bild");
        assert_eq!(r, 0);
        let (arten, text) = css_luecken(30);
        println!("CSS-Lücken ({arten}): {text}");
        for erwartet in ["-webkit-* 2", "calc() 1", "transform 1"] {
            assert!(text.contains(erwartet), "{erwartet:?} fehlt in {text:?}");
        }
        // gültige Deklarationen werden nicht gezählt
        assert!(!text.contains("wert:color") && !text.contains("wert:width"), "{text}");
        assert!(text.starts_with("-webkit-* 2"), "häufigste zuerst: {text}");
        // var() löst c/css_vorbereitung.c auf (Q3)
        assert!(!text.contains("var()"), "{text}");
        assert_eq!(arten, 3, "{text}");
    }

    /// Q3: c/css_vorbereitung.c – eigene Eigenschaften und `var()`,
    /// `calc()` mit gleichen Einheiten, `rgb()` in Leerzeichen-Schreibweise
    /// (auch im style-Attribut) und logische Eigenschaften wirken im Bild.
    #[test]
    fn css_vorbereitung_wirkt() {
        c(css_vorbereitung_innen);
    }

    fn css_vorbereitung_innen() {
        if im_eigenen_prozess("css_vorbereitung_wirkt") {
            return;
        }
        ressourcen();
        let html = r#"<html><head><style>
:root { --gruen: #00ff00; --breite: calc(2 * 50px); --rand: 20px; }
@media (prefers-color-scheme: dark) { :root { --gruen: #000000; } }
.a { background: var(--gruen); width: var(--breite); height: 40px; margin-inline-start: var(--rand, 5px); }
.b { background: var(--fehlt, #0000ff); width: 60px; height: 30px; }
[data-theme=dark] { --gruen: #000000; }
.theme-dark { --hg: #000000; }
.theme-light { --hg: #00ff00; }
.c { background: var(--hg); width: 50px; height: 10px; }
</style></head><body style="margin:0;background:white">
<div class="a"></div><div class="b"></div>
<div style="background: rgb(255 0 0 / 100%); width: calc(10px + 30px); height: 20px"></div>
<div class="c"></div>
</body></html>"#;
        let (r, bild) = lauf(&data_url(html), 320, 200, 1500).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("q3_css_vorbereitung.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        let px = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        // Seite beginnt unter der Werkzeugleiste: erste grüne Zeile bei x = 25
        let o = (0..bild.hoehe as usize).find(|&y| px(25, y) == 0x00_FF00).expect("grüner Block (var(), margin-inline-start)");
        // .a: grün 100 × 40 ab x = 20 (margin-inline-start → margin-left)
        assert_eq!(px(25, o + 39), 0x00_FF00, "Höhe 40");
        assert_eq!(px(115, o + 20), 0x00_FF00, "calc(2 * 50px) = 100px");
        assert_eq!(px(125, o + 20), 0xFF_FFFF, "Breite endet bei 120");
        assert_eq!(px(10, o + 20), 0xFF_FFFF, "links vom Rand weiss");
        // .b: Ersatzwert blau (60 × 30)
        assert_eq!(px(30, o + 55), 0x00_00FF, "var() mit Ersatz");
        // style-Attribut: rgb(255 0 0 / 100%), calc(10px + 30px)
        assert_eq!(px(20, o + 80), 0xFF_0000, "rgb() im style-Attribut");
        assert_eq!(px(45, o + 80), 0xFF_FFFF, "calc(10px + 30px) = 40px");
        // dunkles Design verdrängt nichts: .theme-light gilt, [data-theme=dark]
        // überschreibt :root nicht (Grün oben bleibt)
        assert_eq!(px(20, o + 95), 0x00_FF00, "helles statt dunkles Design");
        let (arten, text) = css_luecken(30);
        assert!(!text.contains("var()") && !text.contains("rgb()") && !text.contains("margin-inline-start"), "{arten}: {text}");
    }

    /// Ein Stylesheet je Design (GitHub): Es gilt das, das `<html>` nennt,
    /// gleich in welcher Reihenfolge sie ankommen.
    #[test]
    fn design_je_stylesheet() {
        c(design_je_stylesheet_innen);
    }

    fn design_je_stylesheet_innen() {
        if im_eigenen_prozess("design_je_stylesheet") {
            return;
        }
        ressourcen();
        let port = pruefserver(|pfad| {
            let (warten, css) = match pfad {
                "/kontrast.css" => (0, "[data-mode=light][data-hell=kontrast],[data-mode=auto][data-hell=kontrast]{--g:#ff0000}"),
                "/dunkel.css" => (0, "[data-mode=dark][data-dunkel=dark],[data-mode=auto][data-hell=dark]{--g:#000000;--h:#000000}"),
                "/seite.css" => (400, "p{margin:0;height:50px;background:var(--g)}div{height:50px;background:var(--h)}"),
                "/hell.css" => (1200, "[data-mode=light][data-hell=light],[data-mode=auto][data-hell=light]{--g:#00ff00;--h:#0000ff}"),
                _ => {
                    let blatt = ["kontrast", "dunkel", "seite", "hell"].map(|n| format!("<link rel=stylesheet href=/{n}.css>")).concat();
                    return (200, "Content-Type: text/html\r\n", format!("<!DOCTYPE html><html data-mode=auto data-hell=light data-dunkel=dark><head>{blatt}</head><body style='margin:0'><p></p><div></div></body></html>"));
                }
            };
            std::thread::sleep(std::time::Duration::from_millis(warten));
            (200, "Content-Type: text/css\r\n", css.into())
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 200, 4000, true).expect("Bild");
        assert_eq!(r, 0);
        let farbe = |y: usize| bild.px[y * bild.breite + 200] & 0xFF_FFFF;
        assert_eq!((farbe(65), farbe(115)), (0x00_FF00, 0x00_00FF), "{:06x} {:06x}", farbe(65), farbe(115));
    }

    /// Von Haus aus dunkel, ein Skript setzt `html.light` (lichess.org): Die
    /// hellen Farben gelten nur mit der Klasse.
    #[test]
    fn design_per_klasse() {
        c(design_per_klasse_innen);
    }

    fn design_per_klasse_innen() {
        if im_eigenen_prozess("design_per_klasse") {
            return;
        }
        ressourcen();
        let html = "<!DOCTYPE html><html><head><script>document.documentElement.classList.add('light')</script>\
            <style>html.light{--g:#00ff00}html.transp{--h:#ff0000}:root{--g:#000000;--h:#0000ff}\
            body{margin:0;background:var(--g)}p{margin:0;height:60px;background:var(--h)}</style></head><body><p></p></body></html>";
        let (r, bild) = lauf_mit(&data_url(html), 480, 200, 1500, true).expect("Bild");
        let farbe = |y: usize| bild.px[y * bild.breite as usize + 200] & 0xFF_FFFF;
        assert_eq!((r, farbe(70), farbe(150)), (0, 0x00_00FF, 0x00_FF00), "{:06x} {:06x}", farbe(70), farbe(150));
    }

    /// `vh` misst an der Höhe der Seite, `vw` an ihrer Breite.
    #[test]
    fn vh_und_vw() {
        c(vh_und_vw_innen);
    }

    fn vh_und_vw_innen() {
        if im_eigenen_prozess("vh_und_vw") {
            return;
        }
        ressourcen();
        let html = "<html><body style='margin:0;background:white'><div style='width:50vw;height:25vh;background:#ff0000'></div></body></html>";
        let (r, bild) = lauf(&data_url(html), 640, 240, 1500).expect("Bild");
        assert_eq!(r, 0);
        let rot = |x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF == 0xFF_0000;
        let (b, h) = ((0..640).filter(|&x| rot(x, 45)).count(), (0..240).filter(|&y| rot(5, y)).count());
        // (ein Streifen am Rand kann Rollbalken und Meldungen gehören)
        assert!((314..=320).contains(&b) && (46..=52).contains(&h), "die halbe Breite und ein Viertel der Höhe: {b}×{h}");
    }

    /// Kontrast zweier Farben (WCAG, 1 bis 21).
    fn kontrast(a: u32, b: u32) -> f32 {
        let hell = |c: u32| {
            let k = |v: u32| {
                let v = (v & 0xFF) as f32 / 255.0;
                if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * k(c >> 16) + 0.7152 * k(c >> 8) + 0.0722 * k(c) + 0.05
        };
        let (a, b) = (hell(a), hell(b));
        a.max(b) / a.min(b)
    }

    /// Farbe des Grunds in diesen Zeilen, und wie gut sich das davon abhebt,
    /// was darauf steht.
    fn grund_und_kontrast(bild: &Bild, zeilen: std::ops::Range<usize>) -> (u32, f32) {
        let b = bild.breite as usize;
        let px: Vec<u32> = bild.px[zeilen.start * b..zeilen.end * b].iter().map(|p| p & 0xFF_FFFF).collect();
        let mut zahl = std::collections::HashMap::new();
        px.iter().for_each(|p| *zahl.entry(*p).or_insert(0) += 1);
        let grund = *zahl.iter().max_by_key(|z| z.1).expect("Bild").0;
        (grund, px.iter().map(|&p| kontrast(p, grund)).fold(1.0, f32::max))
    }

    /// Wie Safari: Im dunklen System gelten die dunklen Regeln einer Seite,
    /// die welche hat, für Eigenschaften, `media` und `matchMedia` gleich. Eine
    /// ohne bleibt hell. Der Text ist immer lesbar.
    #[test]
    fn dunkles_design() {
        // (NS_FALL: nur dieser, so auch im Kindprozess)
        let faelle = match std::env::var("NS_FALL").ok().and_then(|f| f.parse::<usize>().ok()) {
            Some(f) => f..f + 1,
            None => 0..15,
        };
        for i in faelle {
            c_fall(i, dunkles_design_innen);
        }
    }

    /// Optionsfelder: ohne Namen (jedes für sich) und ausserhalb eines
    /// Formulars (eines je Name).
    #[test]
    fn optionsfelder() {
        c(optionsfelder_innen);
    }

    fn optionsfelder_innen() {
        if im_eigenen_prozess("optionsfelder") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0 } input { display: block; width: 40px; height: 40px; margin: 0 } form { margin: 0 }</style></head><body>
<form><input type=radio><input type=radio></form><input type=radio name=a checked><input type=radio name=a><input type=radio name=b>
<script>setTimeout(() => console.log([...document.querySelectorAll('input')].map(r => +r.checked).join('')), 1800)</script></body></html>";
        // (über der Seite liegt die Werkzeugleiste)
        assert!(c_umgebung("NS_TEST_EINGABE", "600:20:60;800:20:100;1000:20:180;1200:20:220"));
        let (r, bild) = lauf_mit(&data_url(html), 320, 300, 2500, true).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, "optionsfelder");
        let k = js_konsole(true);
        assert!(k.contains("11011"), "{k}");
    }

    /// Farbe der Seite bei (x, y) und wie viele dunkle Punkte ein Stück hat.
    fn seite_farbe(bild: &Bild, x: usize, y: usize) -> u32 {
        bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF
    }

    fn seite_dunkel(bild: &Bild, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> Vec<usize> {
        y.filter(|&y| x.clone().any(|x| seite_farbe(bild, x, y) >> 8 & 0xFF < 0x60)).collect()
    }

    /// Ein Menü, das neben dem Bildschirm wartet (`position:fixed` am Rand,
    /// `transform:translate(±100%)`), verdeckt die Seite nicht; hereingeschoben
    /// ist es da. Was am Rand sitzt, bleibt, was mittig sitzt, rückt um sich
    /// selbst zurück.
    #[test]
    fn menue_neben_dem_schirm() {
        c(menue_neben_dem_schirm_innen);
    }

    fn menue_neben_dem_schirm_innen() {
        if im_eigenen_prozess("menue_neben_dem_schirm") {
            return;
        }
        ressourcen();
        let seite = "<html><head><style>body { margin: 0 } input { display: none } nav { width: 60px; height: 40px; background: #f00 }
.a { position: fixed; top: 0; right: 0; transform: translate(100%) } .a u { display: block; height: 40px; background: #f00; transform: translateY(0) }
.b{background:#0f0;position:fixed;top:0;left:0;transform:translateX(-100%)}#zu:checked~.b{transform:translate(0)}#auf:checked~.b{transform:translateX(0)}
.c { position: fixed; bottom: 0; left: 0; transform: translate3d(0, 100%, 0) !important }
.d { background: #0f0; position: fixed; top: 100px; left: 50%; margin-left: -30px; transform: translate(-50%, -50%) }
.e { background: #0f0; position: fixed; top: 200px; left: 100px; transform: translateX(-100%) }
.f { background: #0f0; margin: 240px 0 0 200px; transform: translate(100%) }
.g { position: fixed; top: 200px; right: 0; visibility: hidden; transform: none }
.h { background: #0f0; position: fixed; bottom: 0; left: 50%; transform: translate(-50%, 100%) }
.i { position: absolute; top: 300px; left: 0; height: calc(100vh - 340px); transform: translate(-100%); transition: transform .2s }
.k { background: #0f0; position: absolute; top: 300px; left: 100px; transform: translate(-100%); transition: transform .2s; height: 40px }
</style></head><body><input type=checkbox id=zu><input type=checkbox id=auf checked>
<nav class=a><u>x</u></nav><nav class=b></nav><nav class=c>x</nav><nav class=d></nav><nav class=e></nav><nav class=f></nav><nav class=g>x</nav><nav class=h></nav><nav class=i>x</nav><nav class=k></nav></body></html>";
        let (r, bild) = lauf_mit(&data_url(seite), 480, 440, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "menue_neben_dem_schirm");
        // zu: rechts, unten, h; offen: links; verschoben: d, e; unberührt: f (im
        // Textfluss); weiter unsichtbar: g
        for (x, y, soll) in [(470, 20, 0xFF_FFFF), (10, 390, 0xFF_FFFF), (10, 20, 0x00_FF00), (190, 85, 0x00_FF00), (245, 100, 0xFF_FFFF), (215, 390, 0xFF_FFFF), (130, 220, 0xFF_FFFF), (70, 220, 0x00_FF00), (230, 260, 0x00_FF00), (20, 320, 0xFF_FFFF), (70, 320, 0x00_FF00), (470, 220, 0xFF_FFFF)] {
            assert_eq!(seite_farbe(&bild, x, y), soll, "({x}, {y})");
        }
    }

    /// `<details>`: zu ohne Inhalt, Tippen klappt auf und zu, davor ein Pfeil.
    #[test]
    fn aufklappen() {
        c(aufklappen_innen);
    }

    fn aufklappen_innen() {
        if im_eigenen_prozess("aufklappen") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0; line-height: 40px } summary { height: 40px } p { margin: 0; height: 40px } .r { background: #f00 } .g { background: #0f0 } .b { background: #00f }</style></head><body>
<details><summary>Eins</summary><p class=g></p></details><details open><summary>Zwei</summary><p class=r></p></details>
<details><summary>Drei</summary>Text <b>dazu</b><p class=r></p></details><details open><summary>Vier</summary><p class=b></p></details>
<details><summary></summary>x</details><details><summary style='list-style: none'></summary>x</details>
<script>setTimeout(() => console.log('offen ' + [...document.querySelectorAll('details')].map(d => +d.open).join('')), 1900)</script></body></html>";
        assert!(c_umgebung("NS_TEST_EINGABE", "700:100:60;1300:100:140"));
        let (r, bild) = lauf_mit(&data_url(html), 480, 400, 2500, true).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, "aufklappen");
        let k = js_konsole(true);
        assert!(k.contains("offen 100100"), "{k}");
        let farben: Vec<u32> = (0..8).map(|i| seite_farbe(&bild, 400, i * 40 + 20)).collect();
        assert_eq!(farben, [0xFF_FFFF, 0x00_FF00, 0xFF_FFFF, 0xFF_FFFF, 0xFF_FFFF, 0x00_00FF, 0xFF_FFFF, 0xFF_FFFF]);
        assert!(!seite_dunkel(&bild, 0..30, 240..280).is_empty(), "Pfeil");
        assert!(seite_dunkel(&bild, 0..400, 280..320).is_empty(), "abgeschaltet");
    }

    /// Rollbalken in der Seite: schmal über dem Inhalt, nehmen keinen Platz
    /// und fangen keinen Tipp ab.
    #[test]
    fn rollbalken_schmal() {
        c(rollbalken_schmal_innen);
    }

    fn rollbalken_schmal_innen() {
        if im_eigenen_prozess("rollbalken_schmal") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0 } div { width: 200px; overflow-x: auto } p, a { margin: 0; display: block; width: 600px; height: 40px; background: #0f0 } p { background: #ff0 }</style></head><body>
<div><a href='#x' onclick=\"this.style.background = '#00f'\"></a></div><div style='display: flex'><a style='flex: none'></a></div><div style='height: 40px'><a></a></div><p></p>
<div style='width: 200px; height: 80px; overflow-y: auto'><a style='width: auto; height: 300px'></a></div></body></html>";
        assert!(c_umgebung("NS_TEST_EINGABE", "700:100:72"));
        let (r, bild) = lauf_mit(&data_url(html), 480, 300, 1800, true).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, "rollbalken_schmal");
        // je Reihe: über dem Balken, neben seinem Griff
        for i in 0..3 {
            let soll = if i == 0 { 0x00_00FF } else { 0x00_FF00 };
            assert_eq!((seite_farbe(&bild, 100, i * 40 + 32), seite_farbe(&bild, 150, i * 40 + 36)), (soll, soll), "Reihe {i}");
            assert_ne!(seite_farbe(&bild, 30, i * 40 + 36), soll, "Griff {i}");
        }
        assert_eq!(seite_farbe(&bild, 100, 125), 0xFF_FF00, "gleich darunter");
        assert_eq!((seite_farbe(&bild, 190, 170), seite_farbe(&bild, 196, 230)), (0x00_FF00, 0x00_FF00), "senkrecht");
        assert_ne!(seite_farbe(&bild, 196, 170), 0x00_FF00, "Griff senkrecht");
    }

    /// Text in Knöpfen und Listen mit fester Höhe steht in der Mitte.
    #[test]
    fn knopftext_mitte() {
        c(knopftext_mitte_innen);
    }

    fn knopftext_mitte_innen() {
        if im_eigenen_prozess("knopftext_mitte") {
            return;
        }
        ressourcen();
        let arten = ["<button style='height: 60px'>HHH</button>", "<input type=submit value=HHH style='height: 60px'>", "<select style='height: 60px'><option>HHH</select>", "<button style='min-height: 60px'>HHH</button>", "<button style='padding: 20px 0'>HHH</button>"];
        let html = format!(
            "<html><head><style>body {{ margin: 0 }} div {{ position: absolute }} button, input, select {{ width: 200px; border: 0; margin: 0; background: #fff }}</style></head><body>{}</body></html>",
            arten.iter().enumerate().map(|(i, a)| format!("<div style='top: {}px'>{a}</div>", i * 60)).collect::<String>()
        );
        let (r, bild) = lauf_mit(&data_url(&html), 480, 360, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "knopftext_mitte");
        for (i, a) in arten.iter().enumerate() {
            let z = seite_dunkel(&bild, 0..150, i * 60..i * 60 + 60);
            let (oben, unten) = (z.first().expect("Text") - i * 60, (i + 1) * 60 - 1 - z.last().unwrap());
            assert!(oben.abs_diff(unten) <= 5, "{a}: oben {oben}, unten {unten}");
        }
    }

    /// Ordnerseiten sagen dem Browser, dass die Namen UTF-8 sind.
    #[test]
    fn ordner_umlaute() {
        unsafe extern "C" {
            fn dirlist_generate_top(puffer: *mut core::ffi::c_char, laenge: i32) -> bool;
        }
        let mut b = [0u8; 400];
        // SAFETY: Puffer mit seiner Länge.
        assert!(unsafe { dirlist_generate_top(b.as_mut_ptr().cast(), 400) });
        assert!(String::from_utf8_lossy(&b).contains("<meta charset=utf-8>"));
    }

    /// `gap`, `justify-content`, `flex: 1` und Raster: wo die Kästen stehen.
    #[test]
    fn raster_und_abstaende() {
        c(raster_und_abstaende_innen);
    }

    fn raster_und_abstaende_innen() {
        if im_eigenen_prozess("raster_und_abstaende") {
            return;
        }
        ressourcen();
        let fluss = "<p style='display:flex;margin:0 0 10px'><i class='r w' style='flex:1'></i></p>".repeat(2);
        kaesten("raster_und_abstaende", ".m { display: grid; grid-template-columns: 2fr 1fr } @media (max-width: 600px) { .m { grid-template-columns: 1fr } }", &[
            ("display:flex;gap:20px", "<i class=r></i><i class=g></i>", &[(39, 5, 'r'), (50, 5, ' '), (61, 5, 'g'), (101, 5, ' ')]),
            ("display:flex;column-gap:20px;row-gap:4px;flex-wrap:wrap", "<i class=r></i><i class=g></i><i class=b style='width:460px'></i>", &[(50, 5, ' '), (61, 5, 'g'), (5, 11, ' '), (5, 15, 'b')]),
            ("display:flex;justify-content:space-between", "<i class=r></i><i class=g></i>", &[(5, 5, 'r'), (45, 5, ' '), (439, 5, ' '), (441, 5, 'g')]),
            ("display:flex;justify-content:center;gap:10px", "<i class=r></i><i class=g></i>", &[(194, 5, ' '), (196, 5, 'r'), (240, 5, ' '), (246, 5, 'g'), (286, 5, ' ')]),
            ("display:flex;justify-content: end", "<i class=r></i>", &[(439, 5, ' '), (441, 5, 'r')]),
            ("display:flex;justify-content:space-between", "<a class=r>x</a> <span class=g>x</span>", &[(2, 2, 'r'), (240, 5, ' '), (478, 2, 'g')]),
            ("display:flex", "<i class=r style='height:30px'></i><button class=g style='border:0'>x</button>", &[(42, 2, 'g'), (42, 28, 'g')]),
            ("display:flex;min-height:40px;align-items:center", "<i class=r></i>", &[(5, 14, ' '), (5, 16, 'r'), (5, 26, ' ')]),
            ("display:flex", "<i class=r style='flex:1;min-width:0;white-space:nowrap;overflow:hidden'>EinsehrlangesWortEinsehrlangesWortEinsehrlangesWortEinsehrlangesWortEinsehrlangesWort</i><i class=g style='flex:none'></i>", &[(439, 1, 'r'), (441, 5, 'g'), (479, 5, 'g')]),
            ("display:flex", "<i class=r style='width:auto;white-space:nowrap'>WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW</i><i class=g></i>", &[(441, 1, 'r'), (479, 1, 'r')]),
            ("display:flex", "<i class=r style='flex:1;min-width:0;white-space:nowrap'>WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW</i><i class=g style='flex:none'></i>", &[(439, 1, 'r'), (441, 5, 'g'), (479, 5, 'g')]),
            ("display:flex;overflow-x:auto", "<i class=r style='width:500px;flex:none'></i>", &[(5, 9, 'r')]),
            ("display:flex;flex-direction:column", "<i class=r style='flex:1;height:auto'><b></b></i><i class=g></i>", &[(5, 19, 'r'), (5, 21, 'g')]),
            ("display:grid;grid-template-columns:100px 1fr;gap:20px", "<i class='r w'></i><i class='g w'></i>", &[(99, 5, 'r'), (110, 5, ' '), (121, 5, 'g'), (479, 5, 'g')]),
            ("display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:calc(3px * 2)", "<i class='r w'></i><i class='g w'></i><i class='b w'></i>", &[(155, 5, 'r'), (159, 5, ' '), (163, 5, 'g'), (321, 5, ' '), (325, 5, 'b'), (479, 5, 'b')]),
            ("display:grid;grid-template-columns:repeat(auto-fill,minmax(min(100%,100px),1fr));gap:20px", "<i class='r w'></i><i class='g w'></i>", &[(104, 5, 'r'), (115, 5, ' '), (126, 5, 'g'), (229, 5, 'g'), (236, 5, ' ')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<i class='r w' style='grid-column:1 / -1'></i><i class='g w'></i><i class='b w'></i>", &[(470, 5, 'r'), (5, 15, 'g'), (245, 15, 'b')]),
            ("display:grid;grid-template-columns:repeat(12,1fr)", "<i class='r w' style='grid-column:span 9'></i><i class='g w' style='grid-area:1 / 10 / 2 / -1'></i>", &[(355, 5, 'r'), (365, 5, 'g')]),
            ("display:grid;gap:10px", "<i class='r w'></i><i class='g w'></i>", &[(470, 5, 'r'), (5, 15, ' '), (470, 25, 'g')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<i class=r style='height:30px'></i><i class='b w' style='display:flex;flex-direction:column;height:auto'><b class=g style='margin-top:auto;height:4px'></b></i>", &[(245, 5, 'b'), (245, 24, 'b'), (245, 28, 'g'), (245, 31, ' ')]),
            ("display:flex;flex-direction:column;min-height:36px", "<i class='b w' style='flex:1;display:flex;align-items:center;height:auto'><b class=g style='width:9px;height:4px'></b></i>", &[(5, 2, 'b'), (5, 18, 'g'), (5, 34, 'b'), (5, 37, ' ')]),
            ("display:grid;place-items:center;width:100px;height:40px", "<i class=r></i>", &[(25, 20, ' '), (35, 20, 'r'), (65, 20, 'r'), (50, 12, ' ')]),
            // schmaler Schirm: eine Spalte
            ("' class='m", "<i class='r w'></i><i class='g w'></i>", &[(470, 5, 'r'), (470, 15, 'g')]),
            // Flex-Kästen im Fluss: Abstand auch nach unten
            ("", &fluss, &[(5, 5, 'r'), (5, 15, ' '), (5, 25, 'r'), (5, 35, ' ')]),
        ]);
    }

    /// Raster mit benannten Bereichen und Linien, mit Zeilen und Kindern, die
    /// über mehrere davon gehen.
    #[test]
    fn raster_bereiche() {
        c(raster_bereiche_innen);
    }

    fn raster_bereiche_innen() {
        if im_eigenen_prozess("raster_bereiche") {
            return;
        }
        ressourcen();
        kaesten("raster_bereiche", ".z { display: grid; grid-template-columns: repeat(12, minmax(0, 1fr)) } .s10 { grid-column: span 10 / span 10 } .ganz { grid-column: 1 / -1 } .s3e { grid-column: span 3 / -1 } .a2 { grid-column-start: 2 } .h2 { grid-row: span 2 / span 2 } .z2 { grid-row-start: 2 } .q { display: grid; grid-template-areas: \"a a\" \"b c\"; grid-template-columns: 100px 1fr } .l { display: grid; grid-template-areas: \"a b\" } .t { display: grid; grid-template: \"a b\" auto / 100px 1fr } .o { display: grid; grid-template-areas: \"a b\"; grid-template-columns: 1fr 1fr }", &[
            ("' class='q", "<i class='g w' style='grid-area:b'></i><i class='b w' style='grid-area:c'></i><i class='r w' style='grid-area:a'></i>", &[(470, 5, 'r'), (5, 15, 'g'), (105, 15, 'b'), (470, 15, 'b')]),
            ("' class='l", "<i class='r w' style='grid-area:b'></i><i class='g w' style='grid-area:a'></i>", &[(5, 5, 'g'), (245, 5, 'r'), (5, 15, ' ')]),
            ("' class='t", "<i class='r w' style='grid-area:b'></i><i class='g w' style='grid-area:a'></i>", &[(95, 5, 'g'), (105, 5, 'r')]),
            ("' class='o", "<p style='grid-area:b;display:grid;grid-template-columns:1fr 1fr;margin:0'><i class='r w'></i><i class='g w'></i></p>", &[(5, 5, ' '), (245, 5, 'r'), (365, 5, 'g'), (470, 5, 'g')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<i class='r w' style='grid-row:2;grid-column:1'></i><i class='g w' style='grid-column:2;grid-row:1'></i>", &[(5, 5, ' '), (5, 15, 'r'), (245, 5, 'g'), (245, 15, ' ')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<i class='r w' style='grid-row:1 / 3;height:auto'></i><i class='g w'></i><i class='b w'></i>", &[(5, 5, 'r'), (5, 15, 'r'), (5, 21, ' '), (245, 5, 'g'), (245, 15, 'b')]),
            ("display:grid;grid-template-columns:1fr 1fr;gap:4px 0", "<i class='g w'></i><i class='r w' style='grid-row:span 2;height:30px'></i><i class='b w'></i>", &[(245, 5, 'r'), (245, 25, 'r'), (5, 5, 'g'), (5, 12, ' '), (5, 16, ' '), (5, 19, 'b')]),
            ("display:grid", "<i class='r w' style='grid-area:1 / 1'></i><i class=g style='grid-area:1 / 1'></i>", &[(5, 5, 'g'), (100, 5, 'r'), (5, 15, ' ')]),
            ("display:grid;grid-template-columns:[voll-start] 40px [mitte-start] 1fr [mitte-end] 40px [voll-end]", "<i class='r w' style='grid-column:mitte'></i><i class='g w' style='grid-column:voll'></i><i class='b w' style='grid-column:mitte-start / voll-end'></i>", &[(5, 5, ' '), (45, 5, 'r'), (435, 5, 'r'), (445, 5, ' '), (5, 15, 'g'), (470, 15, 'g'), (35, 25, ' '), (470, 25, 'b')]),
            ("display:grid;place-content:center;height:40px", "<i class=r></i>", &[(215, 20, ' '), (225, 20, 'r'), (240, 12, ' ')]),
            ("display:grid;grid-template-columns:1fr 1fr;align-items:end", "<i class=r style='height:30px'></i><i class='g'></i>", &[(245, 15, ' '), (245, 25, 'g')]),
            // Anfang und Ende einzeln, wie Tailwind sie verteilt (twint.ch)
            ("' class='z", "<i class='r w s10 a2'></i>", &[(35, 5, ' '), (45, 5, 'r'), (435, 5, 'r'), (445, 5, ' ')]),
            ("' class='z", "<i class='g w a2 s10'></i><i class='r w ganz a2'></i>", &[(45, 5, 'g'), (435, 5, 'g'), (445, 5, ' '), (35, 15, ' '), (45, 15, 'r'), (475, 15, 'r')]),
            ("' class='z", "<i class='b w s3e'></i><i class='g w' style='grid-column-start:2;grid-column-end:5'></i>", &[(355, 5, ' '), (365, 5, 'b'), (475, 5, 'b'), (35, 15, ' '), (45, 15, 'g'), (155, 15, 'g'), (165, 15, ' ')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<i class='r w h2 z2' style='height:20px;grid-column:1'></i><i class='g w' style='grid-column:2;grid-row:1'></i>", &[(5, 5, ' '), (5, 15, 'r'), (5, 25, 'r'), (245, 5, 'g')]),
            // „. .main. .“ sind fünf Felder; minmax schrumpft auf den Platz (lichess.org)
            ("display:grid;grid-template-areas:&quot;. .main. .&quot;;grid-template-columns:10px 1fr minmax(auto,1300px) 1fr 10px", "<i class='r w' style='grid-area:main'></i>", &[(5, 5, ' '), (15, 5, 'r'), (465, 5, 'r'), (475, 5, ' ')]),
            ("display:grid;grid-template-columns:1fr minmax(auto,100px) 1fr", "<i class='g w'></i><i class='r w'></i><i class='b w'></i>", &[(185, 5, 'g'), (195, 5, 'r'), (285, 5, 'r'), (295, 5, 'b')]),
            ("display:grid;grid-template-columns:minmax(0,100px) minmax(200px,900px) [ende] 80px", "<i class='g w'></i><i class='r w'></i><i class='b w' style='grid-column:ende'></i>", &[(95, 5, 'g'), (105, 5, 'r'), (395, 5, 'r'), (405, 5, 'b')]),
        ]);
    }

    /// Hohe Kinder (`grid-row: span 26`, Kacheln) haben alle Platz, wie viele
    /// es auch sind.
    #[test]
    fn raster_hohe_kinder() {
        c(raster_hohe_kinder_innen);
    }

    fn raster_hohe_kinder_innen() {
        if im_eigenen_prozess("raster_hohe_kinder") {
            return;
        }
        ressourcen();
        let kinder = "<i></i>".repeat(99) + "<i class=r></i>";
        let html = format!("<html><head><style>body {{ margin: 0 }} div {{ display: grid; grid-template-columns: repeat(3, 1fr) }} i {{ grid-row-end: span 26; height: 10px; background: #0f0 }} .r {{ background: #f00 }}</style></head><body><div>{kinder}</div></body></html>");
        let (r, bild) = lauf_mit(&data_url(&html), 480, 400, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "raster_hohe_kinder");
        for zeile in 0..33 {
            for x in [5, 165, 325, 470] {
                assert_eq!(seite_farbe(&bild, x, zeile * 10 + 5), 0x00_FF00, "Zeile {zeile}, x {x}");
            }
        }
        assert_eq!((seite_farbe(&bild, 5, 335), seite_farbe(&bild, 165, 335), seite_farbe(&bild, 5, 345)), (0xFF_0000, 0xFF_FFFF, 0xFF_FFFF));
    }

    /// Einfarbiges Bild als Adresse
    fn bild_url(breite: usize, hoehe: usize, farbe: u32) -> String {
        spatz::image::encode_png(breite, hoehe, &vec![farbe; breite * hoehe]).iter().fold("data:image/png,".into(), |u: String, b| u + &format!("%{b:02X}"))
    }

    /// Kachel mit Bild unter der Schlagzeile (orf.at): Höhen in Prozent durch
    /// Link, Kasten und `<picture>` hindurch, `height=""` am Bild.
    #[test]
    fn kachel_mit_picture() {
        c(kachel_mit_picture_innen);
    }

    fn kachel_mit_picture_innen() {
        if im_eigenen_prozess("kachel_mit_picture") {
            return;
        }
        ressourcen();
        let rot = bild_url(8, 4, 0xFF_0000);
        let kachel = |links: i32, innen: String| format!("<div class=k style='left:{links}px'><a href=x><div class=b>{innen}</div><div class=t><h1>Titel</h1></div></a></div>");
        let bild = format!("<img src='{rot}' width=347 height=''>");
        let html = format!(
            "<html><style>body{{margin:0}}.o{{position:relative;width:100%;height:50vw;background:#0000ff}}.k{{position:absolute;top:0;width:20%;height:49%}}\
             .k>a{{display:block;width:100%;height:100%}}.b{{width:100%;height:100%}}.b img{{width:100%;height:100%;display:block}}\
             .t h1{{margin:0;color:#fff;font-size:14px}}.t{{position:absolute;bottom:0;left:0}}</style><body><div class=o>{}{}{}</div></body></html>",
            kachel(0, bild.clone()),
            kachel(120, format!("<picture>{bild}</picture>")),
            kachel(240, format!("<picture><source media='(max-width: 100px)' srcset='about:blank 1x'>{bild}</picture>")),
        );
        let (r, bild) = lauf_mit(&data_url(&html), 480, 400, 5000, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "kachel_mit_picture");
        // je 96 × 117 Punkte
        for x in [0, 120, 240] {
            assert_eq!([(x + 5, 5), (x + 90, 5), (x + 90, 110), (x + 90, 122), (x + 100, 50)].map(|(x, y)| seite_farbe(&bild, x, y)), [0xFF_0000, 0xFF_0000, 0xFF_0000, 0xFF, 0xFF], "Kachel bei {x}");
        }
    }

    /// Ein GIF, für das der Speicher nicht reicht (16 MB), fehlt nur, auch wenn
    /// die Seite danach nochmals gezeichnet wird (nzz.ch am Waveshare).
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn gif_ohne_platz() {
        c(|| {
            ressourcen();
            struct Zuruecksetzen(Vec<*mut u8>);
            impl Drop for Zuruecksetzen {
                fn drop(&mut self) {
                    c_umgebung("NS_TEST_EINGABE", "");
                    for &p in &self.0 {
                        // SAFETY: unten geholt, noch nicht freigegeben.
                        unsafe { kern::sys::speicher_frei(p) };
                    }
                }
            }
            let mut z = Zuruecksetzen(Vec::new());
            // Freier Platz zuletzt unter 16 MB, wie bei vollem Browser
            while super::ns_programm_frei() > 14 << 20 {
                let p = kern::sys::speicher_holen(4 << 20);
                assert!(!p.is_null(), "Speicher füllen");
                z.0.push(p);
            }
            let gif = b"GIF89a\0\x08\0\x08\x80\0\0\xff\0\0\xff\xff\xff,\0\0\0\0\0\x08\0\x08\0\x02\x02\x44\x01\0;";
            let gif: String = gif.iter().map(|b| format!("%{b:02X}")).collect();
            let html = format!("<body style='margin:0'><img src='data:image/gif,{gif}' width=300 height=100 style='display:block'><div style='height:900px;background:#0f0'></div></body>");
            assert!(c_umgebung("NS_TEST_EINGABE", "900:S:30:200:200;1300:S:-30:200:200;1700:S:30:200:200;2100:S:-30:200:200"));
            let (r, bild) = lauf_mit(&data_url(&html), 480, 320, 3000, true).expect("Bild");
            assert_eq!((r, seite_farbe(&bild, 300, 180)), (0, 0x00_FF00));
        });
    }

    /// Was ohne Zutun unsichtbar ist (`hidden`, `<template>`, zu gebliebenes
    /// `<dialog>`), welche Stylesheets gelten (`media`, erst mit `onload`
    /// eingeschaltete), `max-width: 100%` in einem Kasten nach Inhalt.
    #[test]
    fn vorgaben_und_stylesheets() {
        c(vorgaben_und_stylesheets_innen);
    }

    /// Eine Seite versteckt sich, bis ihre Skripte so weit sind, und setzt ihre
    /// Farben am <body>: alles gleich da, in der Farbe des <body>.
    #[test]
    fn seite_versteckt_sich_nicht() {
        c(|| {
            ressourcen();
            let seite = "<html><head><style>:root { --f: #f00 } html:not(.fertig) { visibility: hidden } .js body, body:not(.da) { opacity: 0 }
                body { margin: 0; display: none } b { display: block; height: 40px; background: var(--f, #f00) }
                body > .fort, body .fort { visibility: hidden } body.x .weg, body::before { display: none }</style></head>
                <body class='x' style='color: #000; --f: var(--g); --g: #0f0'><b></b><b class=fort></b><b class=weg></b><b></b></body></html>";
            let (r, bild) = lauf_mit(&data_url(seite), 480, 240, 1500, true).expect("Bild");
            assert_eq!(r, 0);
            let gruen: Vec<bool> = (0..4).map(|i| bild.px[(40 + 20 + i * 40) * bild.breite + 200] & 0xFF_FFFF == 0x00_FF00).collect();
            assert_eq!(gruen, [true, false, true, false]);
        });
    }

    fn vorgaben_und_stylesheets_innen() {
        if im_eigenen_prozess("vorgaben_und_stylesheets") {
            return;
        }
        ressourcen();
        let link = |k: &str, attr: &str| format!("<link {attr} href='data:text/css,.{k}{{background:lime}}'><b class={k}></b>");
        let da: &[(usize, usize, char)] = &[(20, 10, 'g')];
        let fort: &[(usize, usize, char)] = &[(20, 10, ' ')];
        let links = [
            (link("v0", "rel=preload as=style onload=\"this.rel='stylesheet'\""), da),
            (link("v1", "rel=stylesheet media=print onload=\"this.media='all'\""), da),
            (link("v2", "rel=stylesheet media=print"), fort),
            (link("v3", "rel=stylesheet media='(min-width: 400px)'"), da),
            (link("v4", "rel=stylesheet media='screen and (min-width:64em)'"), fort),
            (link("v5", "rel=stylesheet media='print, (max-width: 700px)'"), da),
            (link("v6", "rel=stylesheet media='(max-width:599px)'"), fort),
            (link("v7", "rel=stylesheet media=''"), da),
            (link("v8", "rel=stylesheet media='not print'"), da),
            (link("v9", "rel=preload as=style"), fort),
        ];
        let mut faelle: Vec<(&str, &str, &[(usize, usize, char)])> = vec![
            ("", "<section hidden class=r>x</section><b class=g></b>", da),
            ("", "<template><b class=r></b></template><b class=g></b>", da),
            ("", "<dialog class=r>x<button style='position:absolute;left:0;top:0'>x</button></dialog><b class=g></b>", da),
            ("", "<dialog open style='border:0;left:0;right:0;background:#0f0'></dialog>", da),
            ("", "<section style='float:left;padding-left:20px'><section style='box-sizing:border-box;width:470px;max-width:100%;height:20px;border-right:20px solid #0f0'></section></section>", &[(465, 10, 'g'), (475, 10, 'g')]),
        ];
        // Schleier und Sprechblasen über der Seite: erst mit Deckkraft zu sehen;
        // was im Fluss steht oder eine Animation einblendet, gleich
        let lage = "position:absolute;left:0;top:0;width:100%;height:100%;background:#f00";
        let schleier = [
            (format!("<b class=g></b><section style='{lage};opacity:0'>x</section>"), da),
            (format!("<b class=g></b><section style='{lage};opacity:0;position:fixed'>x</section>"), da),
            (format!("<b></b><section style='{lage};opacity:0;background:#0f0;animation:a 1s'></section>"), da),
            ("<section style='opacity:0;height:30px;background:#0f0'></section>".to_string(), da),
            // Eine Animation nimmt die Abdeckung am Ende weg (swissinfo.ch) …
            (format!("<style>@keyframes weg1{{to{{width:0;height:0}}}}.a1{{animation:1ms 3s linear weg1 forwards!important;display:block!important;{lage}}}</style><b class=g></b><section class=a1></section>"), da),
            (format!("<style>.a2{{{lage};animation-name:weg-2;animation-fill-mode:both}}@-webkit-keyframes weg-2{{0%{{opacity:1}}50%,100%{{opacity:0}}}}</style><b class=g></b><section class=a2></section>"), da),
            // … oder nur für einen Augenblick, immer wieder, oder eine andere
            (format!("<style>.a3{{{lage};background:#0f0;animation:weg1 1s}}</style><b></b><section class=a3></section>"), da),
            (format!("<style>.a4{{{lage};background:#0f0;animation:weg1 1s infinite both}}</style><b></b><section class=a4></section>"), da),
            (format!("<style>@keyframes her{{from{{opacity:0}}to{{opacity:1}}}}.a5{{{lage};background:#0f0;animation:her 1s forwards}}</style><b></b><section class=a5></section>"), da),
            // Text, den ein Skript beim Rollen einblendet, steht gleich da (gibb.ch) …
            ("<style>i:not(.x) .slide-up{transform:translateY(2rem);visibility:hidden}</style><i class=r1><b class='g slide-up'></b></i>".to_string(), da),
            ("<style>[data-aos^=fade][data-aos^=fade],.r2{visibility:hidden}</style><b class=g data-aos=fade-up></b>".to_string(), da),
            // … aber nicht, was darüber läge, was darin steht oder nur so ähnlich heisst
            (format!("<style>.reveal{{{lage};visibility:hidden}}</style><b class=g></b><section class=reveal></section>"), da),
            ("<style>.fade-in .r3{visibility:hidden}</style><i class=fade-in><b class='g r3'></b></i>".to_string(), fort),
            ("<style>.slide-up-menu{visibility:hidden}</style><b class='g slide-up-menu'></b>".to_string(), fort),
        ];
        faelle.extend(schleier.iter().map(|(l, s)| ("", l.as_str(), *s)));
        faelle.extend(links.iter().map(|(l, s)| ("", l.as_str(), *s)));
        kaesten("vorgaben_und_stylesheets", "", &faelle);
    }

    /// Was jQuery 3 und viele andere Skripte beim Start brauchen: ein Dokument
    /// neben der Seite, `<template>`, MutationObserver, `crypto`, `<dialog>`.
    #[test]
    fn js_grundlagen_grosser_seiten() {
        c(js_grundlagen_grosser_seiten_innen);
    }

    fn js_grundlagen_grosser_seiten_innen() {
        if im_eigenen_prozess("js_grundlagen_grosser_seiten") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><head><script>
new MutationObserver((l) => { if (l.some((m) => m.addedNodes.length > 3)) console.log('vom parser'); }).observe(document, { childList: true, subtree: true });
</script></head><body><div id=a><b>1</b></div><template id=t><i>Vorlage</i></template><dialog id=d>Frage</dialog><script>
const log = (...x) => console.log(...x), $ = (i) => document.getElementById(i);
const n = document.implementation.createHTMLDocument('Neu');
n.body.innerHTML = '<form></form><form id=f></form>';
log('dokument', n.body.childNodes.length, n.title, n.head.nodeName, n.getElementById('f').nodeName, n.getElementById('a'), document.title === 'Neu', document.querySelectorAll('form').length);
log('parser', new DOMParser().parseFromString('<p>Gr&uuml;n</p>', 'text/html').body.textContent);
const t = $('t');
$('a').appendChild(document.importNode(t.content, true));
$('a').appendChild(t.content.cloneNode(true));
log('vorlage', $('a').innerHTML, t.content.firstChild.nodeName);
const u = crypto.getRandomValues(new Uint32Array(4));
log('zufall', new Set(u).size > 1, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(crypto.randomUUID()));
const d = $('d');
d.addEventListener('close', () => log('zu', d.open, d.returnValue));
d.showModal();
log('auf', d.open);
d.close('ja');
log('option', new Option('Eins', '1', false, true).outerHTML);
const s = document.createElement('select'), v = document.createElement('a');
s.add(new Option('B'));
s.add(new Option('A'), 0);
v.href = 'https://a.example:81/b/c.html?d=e#f';
v.search = 'neu';
log('verweis', s.textContent, v.host, v.pathname, v.hash, v.href, document.createElement('p').search);
log('attribute', d.attributes.id.value, d.attributes.item(0).name, 'lang' in d.attributes, d.attributes.length, Object.keys(d.attributes).join());
new MutationObserver((l) => log('umbau', l.map((m) => [m.type, m.target.id || m.target.nodeName, m.addedNodes.length, m.removedNodes.length, m.attributeName, m.oldValue].join(' ')).join(' | ')))
  .observe($('a'), { childList: true, subtree: true, attributes: true, attributeFilter: ['class'], characterData: true });
const b = $('a').firstChild;
b.className = 'k';
b.id = 'nicht';
b.firstChild.data = '2';
b.remove();
t.className = 'aussen';
$('a').textContent = 'neu';
</script></body></html>"#;
        let (r, _) = lauf_mit(&data_url(html), 480, 320, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        let zeilen: Vec<&str> = k.lines().filter(|z| !z.trim().is_empty()).collect();
        assert_eq!(
            zeilen,
            [
                "log: dokument 2 Neu HEAD FORM null false 0",
                "log: parser Grün",
                "log: vorlage <b>1</b><i>Vorlage</i><i>Vorlage</i> I",
                "log: zufall true true",
                "log: auf true",
                "log: zu false ja",
                "log: option <option value=\"1\" selected=\"\">Eins</option>",
                "log: verweis AB a.example:81 /b/c.html #f https://a.example:81/b/c.html?neu#f undefined",
                "log: attribute d id false 1 0",
                "log: umbau attributes nicht 0 0 class  | characterData #text 0 0  1 | childList a 0 1   | childList a 1 2  ",
                "log: vom parser",
            ]
        );
    }

    /// Zeilen zu 40 Punkten: Stil des Kastens, Inhalt (r, g, b: Kasten in
    /// dieser Farbe; @g, @b: Bild 40 × 20, @G: 200 × 100), Farbe an den
    /// Stellen (x, y)
    fn kaesten(name: &str, stil: &str, faelle: &[(&str, &str, &[(usize, usize, char)])]) {
        let mut seite = format!("<html><head><style>body {{ margin: 0 }} i {{ display: block; width: 40px; height: 10px }} i.w {{ width: auto }} b {{ display: block; height: 20px }} .r {{ background: #f00; color: #f00 }} .g {{ background: #0f0 }} .b {{ background: #00f }} div {{ position: absolute; width: 480px }} {stil}</style></head><body>");
        for (i, (stil, inhalt, _)) in faelle.iter().enumerate() {
            seite.push_str(&format!("<div style='top:{}px;{stil}'>{inhalt}</div>", i * 40));
        }
        seite.push_str("</body></html>");
        let seite = seite.replace("@g", &bild_url(40, 20, 0x00_FF00)).replace("@b", &bild_url(40, 20, 0x00_00FF)).replace("@G", &bild_url(200, 100, 0x00_FF00));
        let (r, bild) = lauf_mit(&data_url(&seite), 480, 40 + faelle.len() as i32 * 40, if seite.len() > 100_000 { 8000 } else { 1500 }, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        let farbe = |x: usize, y: usize| match bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF {
            0xFF_0000 => 'r',
            0x00_FF00 => 'g',
            0x00_00FF => 'b',
            0xFF_FFFF => ' ',
            p if [p >> 16, p >> 8 & 255, p & 255].iter().all(|v| (0x70..0x90).contains(v)) => 'h',
            _ => '?',
        };
        let mut falsch = Vec::new();
        for (i, (stil, _, stellen)) in faelle.iter().enumerate() {
            for &(x, y, soll) in *stellen {
                if farbe(x, i * 40 + y) != soll {
                    falsch.push(format!("{stil}: ({x}, {y}) „{}“ statt „{soll}“", farbe(x, i * 40 + y)));
                }
            }
        }
        assert!(falsch.is_empty(), "{}", falsch.join("\n"));
    }

    /// Auswahl der Regeln (Kopien aus libcss, build.rs): Stellung unter den
    /// Geschwistern, `id`, Teile eines Attributs, geteilte Stile
    #[test]
    fn regeln_waehlen() {
        c(regeln_waehlen_innen);
    }

    fn regeln_waehlen_innen() {
        if im_eigenen_prozess("regeln_waehlen") {
            return;
        }
        ressourcen();
        let lang = "<i class=x></i>".repeat(12);
        kaesten(
            "regeln_waehlen",
            "u { display: block } :root { color: #000 } .e i, .m i { background: #00f } .e i:first-child { background: #f00 } .e i:last-child { background: #0f0 } \
             .n i:only-child { background: #0f0 } .t i:first-of-type { background: #f00 } .t i:last-of-type { background: #0f0 } .t b:only-of-type { background: #00f } \
             .m i:nth-child(2) { background: #0f0 } .m i:nth-last-child(1) { background: #f00 } #MwAb { background: #0f0 } .o i:not(#MwAb) { background: #f00 } #MwEf i { background: #00f } \
             [class*=mitte] { background: #0f0 } .x { height: 2px; background: #00f } .x:last-child { background: #0f0 }",
            &[
                ("", "<u class=e> <i></i> <!-- --> <i></i> <i></i> </u>", &[(5, 5, 'r'), (5, 15, 'b'), (5, 25, 'g')]),
                ("", "<u class=n> <i></i> </u>", &[(5, 5, 'g')]),
                ("", "<u class=n><i></i><i></i></u>", &[(5, 5, ' '), (5, 15, ' ')]),
                ("", "<u class=t><i></i><b></b><i></i></u>", &[(5, 5, 'r'), (5, 15, 'b'), (5, 35, 'g')]),
                ("", "<u class=t><b></b><b></b></u>", &[(5, 5, ' '), (5, 25, ' ')]),
                ("", "<u class=m><i></i><i></i><i></i></u>", &[(5, 5, 'b'), (5, 15, 'g'), (5, 25, 'r')]),
                ("", "<u class=o><i id=MwAb></i><i id=MwCd></i><i></i></u>", &[(5, 5, 'g'), (5, 15, 'r'), (5, 25, 'r')]),
                ("", "<u id=MwEf><i></i></u><u id=MwGh><i></i></u>", &[(5, 5, 'b'), (5, 15, ' ')]),
                ("", "<i class=b></i><i></i><i class=b></i>", &[(5, 5, 'b'), (5, 15, ' '), (5, 25, 'b')]),
                ("", "<i class='in-der-mitte-davon'></i><i class=mitt></i><i class=mitte></i>", &[(5, 5, 'g'), (5, 15, ' '), (5, 25, 'g')]),
                ("", &format!("<u>{lang}</u>"), &[(5, 1, 'b'), (5, 21, 'b'), (5, 23, 'g')]),
            ],
        );
    }

    /// Farben mit Deckkraft (c/ecken.c, libcss-Kopie): `#0000` ist nichts,
    /// halbes Schwarz grau, auch als Schrift und über einem Bild
    #[test]
    fn farbe_mit_deckkraft() {
        c(farbe_mit_deckkraft_innen);
    }

    fn farbe_mit_deckkraft_innen() {
        if im_eigenen_prozess("farbe_mit_deckkraft") {
            return;
        }
        ressourcen();
        kaesten(
            "farbe_mit_deckkraft",
            "i { background: #f00 } .n { background: #0000 } .v { background-color: #00ff00FF } .h { background: rgba(0,0,0,.5) } .k { background: #00000080 } \
             .s { font: 60px/40px sans-serif; color: rgba(0,0,0,.5); overflow: hidden; height: 40px } span { background: #0008 }",
            &[
                ("", "<i class=n></i><i class=v></i><i class=h></i><i class=k></i>", &[(5, 5, ' '), (5, 15, 'g'), (5, 25, 'h'), (5, 35, 'h')]),
                ("", "<b class=r><i class=n></i><i class=h></i></b>", &[(5, 5, 'r'), (5, 15, '?')]),
                ("background:url(@g) no-repeat", "<b class=h></b>", &[(5, 5, '?'), (100, 5, 'h')]),
                ("", "<span>&nbsp; &nbsp; &nbsp;</span>", &[(5, 8, 'h')]),
                ("", "<div class=s>III</div>", &[(9, 20, 'h')]),
            ],
        );
    }

    /// Ein Bild, das sich nicht zeichnen lässt (am Gerät meist: kein Speicher),
    /// ist ein blasser Kasten, ein kleines Symbol gar nichts
    #[test]
    fn bild_ohne_inhalt() {
        c(bild_ohne_inhalt_innen);
    }

    fn bild_ohne_inhalt_innen() {
        if im_eigenen_prozess("bild_ohne_inhalt") {
            return;
        }
        ressourcen();
        let halb = &bild_url(40, 20, 0x00_FF00)[..15 + 3 * 45];
        kaesten(
            "bild_ohne_inhalt",
            "",
            &[
                ("", &format!("<img src='{halb}' width=20 height=20>"), &[(1, 1, ' '), (10, 10, ' ')]),
                ("", &format!("<img src='{halb}' width=100 height=40>"), &[(5, 5, '?'), (50, 25, '?'), (110, 5, ' ')]),
            ],
        );
    }

    /// `background-size`, auch in der Kurzform (c/css_vorbereitung.c, c/svg.c);
    /// mehrere Lagen: das letzte Bild mit der Farbe darunter
    #[test]
    fn hintergrund_groesse() {
        c(hintergrund_groesse_innen);
    }

    fn hintergrund_groesse_innen() {
        if im_eigenen_prozess("hintergrund_groesse") {
            return;
        }
        ressourcen();
        kaesten(
            "hintergrund_groesse",
            "div { width: 100px; height: 40px; font-size: 10px } .s { background-size: 20px }",
            &[
                ("background:url(@G) no-repeat;background-size:contain", "", &[(75, 35, 'g'), (85, 5, ' ')]),
                ("background:#00f url(@g) no-repeat;background-size:cover", "", &[(75, 35, 'g'), (95, 35, 'g')]),
                ("background-size:20px 30px;background-image:url(@G);background-repeat:no-repeat", "", &[(15, 25, 'g'), (25, 5, ' '), (5, 35, ' ')]),
                ("background:url(@G)50%/50% no-repeat", "", &[(20, 20, ' '), (30, 20, 'g'), (70, 20, 'g'), (50, 4, ' ')]),
                ("background:url(@G) no-repeat 0 0/auto 2em #00f", "", &[(35, 15, 'g'), (45, 5, 'b'), (5, 25, 'b')]),
                ("background:url(@b) no-repeat, url(@g) right/10px 10px no-repeat, #f00", "", &[(5, 5, 'r'), (95, 20, 'g'), (85, 20, 'r')]),
                ("background:url(@g) 0 0/10px 10px repeat-x", "", &[(95, 5, 'g'), (95, 15, ' ')]),
                ("", "<b class=s style='background:url(@g) no-repeat'></b>", &[(35, 15, 'g')]),
                // weniger als ein Punkt, wiederholt; sehr hoch
                ("background:url(@g) 0 0/.2px .2px", "", &[(5, 5, 'g'), (95, 35, 'g')]),
                ("", "<i style='background:url(@g) 0 0/1% 1%'></i>", &[(35, 5, 'g'), (45, 5, ' ')]),
                (&format!("background:url({}) 0 0/cover", bild_url(1, 2000, 0x00_FF00)), "", &[(5, 5, 'g'), (95, 35, 'g')]),
            ],
        );
    }

    /// Symbole als Maske einer Farbfläche (`mask`) und als Bild in `::before`
    /// (c/css_vorbereitung.c, c/svg.c, c/erzeugt.c)
    #[test]
    fn symbol_als_maske() {
        c(symbol_als_maske_innen);
    }

    fn symbol_als_maske_innen() {
        if im_eigenen_prozess("symbol_als_maske") {
            return;
        }
        ressourcen();
        // schwarz ist nur die linke Hälfte
        let halb = "data:image/svg+xml,<svg xmlns=\\\"http://www.w3.org/2000/svg\\\" viewBox=\\\"0 0 20 20\\\"><path d=\\\"M0 0h10v20H0z\\\"/></svg>";
        let stil = "i { width: 20px; height: 20px } .m { mask: url(\"@m\") 50%/contain no-repeat; background-color: #f00 } .n { -webkit-mask-image: url(\"@m\"); mask-size: 40px; background: #00f; mask-image: url(\"@m\") } \
             .p { mask-image: url(\"@m\") } .v::before { content: \"\"; display: inline-block; width: 20px; height: 20px; background: currentColor; mask: url(\"@m\") } \
             .w { position: relative } .w::after { content: \"\"; position: absolute; left: 60px; top: 0; width: 20px; height: 20px; background: url(@g) 0 0/10px }";
        let bild = |vor: &str| format!("{vor}<img src='data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><path fill=\"%230f0\" d=\"M0 0h20v20H0z\"/></svg>'>");
        kaesten(
            "symbol_als_maske",
            &stil.replace("@m", halb),
            &[
                ("", "<i class=m></i>", &[(5, 10, 'r'), (15, 10, ' ')]),
                ("", "<i class=n style='height:40px'></i>", &[(5, 10, 'b'), (15, 30, 'b')]),
                ("", "<i class=p></i>", &[(5, 10, ' ')]),
                ("", "<i class=m style='background-color:#0f0'></i>", &[(5, 10, 'g'), (15, 10, ' ')]),
                ("color:#0f0", "<span class=v></span>", &[(5, 10, 'g'), (15, 10, ' ')]),
                ("", "<b class=w></b>", &[(5, 10, ' '), (75, 3, 'g')]),
                // zur Maske kommt es nicht: Das Bild danach behält seine Farbe
                ("", &bild("<i class=m style='background-position:-90px 0'></i>"), &[(5, 10, ' '), (5, 30, 'g')]),
                ("", &bild("<p style='margin:0;height:0;overflow:hidden'><i class=m></i></p>"), &[(5, 10, 'g')]),
            ],
        );
    }

    /// `filter: invert()`: Im dunklen Design werden so aus schwarzen Zeichen
    /// weisse (Wikipedia; c/css_vorbereitung.c, Kopie von framebuffer.c)
    #[test]
    fn bild_umgekehrt() {
        c(bild_umgekehrt_innen);
    }

    fn bild_umgekehrt_innen() {
        if im_eigenen_prozess("bild_umgekehrt") {
            return;
        }
        ressourcen();
        let url = |farbe: &str| format!("data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><path fill=\"%23{farbe}\" d=\"M0 0h20v20H0z\"/></svg>");
        let bild = |farbe: &str, stil: &str| format!("<img style='display:block;{stil}' src='{}'>", url(farbe));
        kaesten(
            "bild_umgekehrt",
            &format!("i {{ width: 20px; height: 20px; background: url('{}') }} .u {{ filter: brightness(1) invert() }}", url("ff0")),
            &[
                ("", &bild("0ff", "filter:invert(1)"), &[(5, 5, 'r')]),
                // vererbt; das Nächste ist wieder, wie es ist
                ("", &format!("<p style='margin:0;filter:invert(100%)'>{}</p>{}", bild("f0f", ""), bild("f00", "")), &[(5, 5, 'g'), (5, 25, 'r')]),
                ("", &format!("<i class=u></i>{}", bild("0f0", "filter:invert(0)")), &[(5, 5, 'b'), (5, 25, 'g')]),
                // dasselbe Bild zweimal: Es bleibt nicht umgekehrt
                ("", &format!("{}{}", bild("0f0", "filter:invert(.9);opacity:0"), bild("0f0", "filter:none")), &[(5, 25, 'g')]),
            ],
        );
    }

    /// Kehrt die Seite sich selbst um (die übliche Regel für dunkle Seiten),
    /// bleibt sie hell, und Bilder sind richtig, wie sie sind
    #[test]
    fn seite_umgekehrt() {
        c(seite_umgekehrt_innen);
    }

    fn seite_umgekehrt_innen() {
        if im_eigenen_prozess("seite_umgekehrt") {
            return;
        }
        ressourcen();
        kaesten(
            "seite_umgekehrt",
            "html { filter: invert(1) hue-rotate(180deg) } .u, img { filter: invert(1) hue-rotate(180deg) }",
            &[("", "<img style='display:block' src='@g'>", &[(5, 5, 'g')]), ("", "<p class=u style='margin:0'><img style='display:block' src='@b'></p>", &[(5, 5, 'b')])],
        );
    }

    /// `overflow` mit zwei Werten und `clip`, `@supports (aspect-ratio)`,
    /// Höhe von Ersatztexten (c/css_vorbereitung.c, layout.c), res/user.css
    #[test]
    fn kleine_luecken() {
        c(kleine_luecken_innen);
    }

    fn kleine_luecken_innen() {
        if im_eigenen_prozess("kleine_luecken") {
            return;
        }
        ressourcen();
        kaesten(
            "kleine_luecken",
            "@supports not (aspect-ratio: 1/1) { .s { padding-bottom: 20px } } .e { width: 40px; line-height: 0; font-size: 10px } .vector-column-start { display: block }",
            &[
                ("", "<i style='overflow:hidden auto'><b class=g></b></i>", &[(5, 5, 'g'), (5, 15, ' ')]),
                ("", "<i style='overflow:clip'><b class=g></b></i>", &[(5, 5, 'g'), (5, 15, ' ')]),
                ("", "<i class='s g'></i>", &[(5, 5, 'g'), (5, 15, ' ')]),
                ("", "<b class=e><img alt='mmm mmm'><i class=g></i></b>", &[(35, 20, ' '), (35, 31, 'g')]),
                ("", "<noscript class=r style='display:block;padding:5px'>x</noscript><i class=g></i>", &[(5, 5, 'g'), (5, 15, ' ')]),
                ("", "<i class='vector-column-start r'></i><i class=g></i>", &[(5, 5, 'g'), (5, 15, ' ')]),
            ],
        );
    }

    /// Ohne JavaScript kommen Attribute, nach denen niemand mehr fragt, nicht
    /// in den Baum (dom_parser_kopie); was ein Stylesheet wählt, bleibt.
    #[test]
    fn unnoetige_attribute() {
        c(unnoetige_attribute_innen);
    }

    fn unnoetige_attribute_innen() {
        if im_eigenen_prozess("unnoetige_attribute") {
            return;
        }
        ressourcen();
        let weg = "<i data-mw='{\"a\":1}'></i><i data-w='123456789012345678901234567890123456789012'></i><i about='#a'></i><i id=mwAb></i><i onclick='x()'></i><a href='/x' title='X'></a>";
        let bleibt = "<i class=j data-farbe=gruen></i><i class=j id=mw-text></i><i class=j title=T></i><a class=j rel=home href='/x'></a>";
        let seite = format!(
            "<html><head><style>body {{ margin: 0 }} i, a {{ display: block; width: 100px; height: 20px; background: #0f0 }} .j {{ background: #f00 }}
             [data-mw], [data-w], [about], #mwAb, [onclick], a[title] {{ background: #f00 }} [data-farbe=gruen], #mw-text, i[title], a[rel=home] {{ background: #0f0 }}</style></head><body>{weg}{bleibt}</body></html>"
        );
        let (r, bild) = lauf_mit(&data_url(&seite), 480, 320, 1500, false).expect("Bild");
        assert_eq!(r, 0);
        let zahl = |f: u32| bild.px.iter().filter(|&&p| p & 0xFF_FFFF == f).count();
        assert_eq!((zahl(0xFF_0000), zahl(0x00_FF00)), (0, 10 * 100 * 20));
    }

    /// Reicht der Speicher nicht für die Kästen der ganzen Seite, endet sie dort,
    /// statt zu scheitern (ns_kasten_voll in c/spaet.c); mit offenen Tabellen und
    /// Listen. Nach einem Speicherfehler sinkt die Grenze so weit, wie das
    /// Empfangene Speicher brauchte (c/abruf.c), nicht stur auf die Hälfte.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn seite_endet_mit_dem_speicher() {
        c(seite_endet_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn seite_endet_innen() {
        unsafe extern "C" {
            fn ns_abruf_kuerzen_text(url: *const core::ffi::c_char) -> bool;
            fn ns_abruf_grenze_von_text(url: *const core::ffi::c_char) -> usize;
            fn ns_abruf_grenze_text(url: *const core::ffi::c_char, grenze: usize);
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_KASTEN_RESERVE_TEST", "");
                // SAFETY: NULL löscht die gemerkte Adresse.
                unsafe { ns_abruf_grenze_text(core::ptr::null(), 0) };
            }
        }
        let _z = Zuruecksetzen;
        // (der Heap der Tests hat 132 MB, nach dem Parsen sind 125 MB frei)
        assert!(c_umgebung("NS_KASTEN_RESERVE_TEST", "126976000"));
        static SEITE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let (port, _log) = mitschreibender_server(|_| {
            let seite = SEITE.get_or_init(|| {
                let zeilen = "<tr><td><b class='eine Klasse'>a</b> <u>b</u></td></tr>".repeat(3500);
                format!("<html><body style='margin:0;background:white'><div style='width:300px;height:100px;background:#0f0'></div><ul><li><table>{zeilen}</table></ul></body></html>")
            });
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{seite}", seite.len())
        });
        let url = format!("http://127.0.0.1:{port}/");
        let (r, bild) = lauf_mit(&url, 640, 360, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "seite_endet_mit_dem_speicher");
        assert_eq!(meldung(), "Seite zu gross – nur der Anfang gezeigt");
        assert!(bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count() >= 300 * 76, "Anfang sichtbar");
        let schrift = bild.px[180 * bild.breite..].iter().filter(|&&p| p & 0xFF < 0x40).count();
        assert!(schrift > 200, "Zeilen der Tabelle sichtbar ({schrift})");
        let menge = SEITE.get().expect("Seite geladen").len();
        let z = std::ffi::CString::new(url).unwrap();
        // SAFETY: gültige C-Zeichenkette, NetSurf läuft nicht mehr.
        let neu = unsafe { ns_abruf_kuerzen_text(z.as_ptr()) }.then(|| unsafe { ns_abruf_grenze_von_text(z.as_ptr()) });
        assert!(neu.is_some_and(|n| n > menge / 2 && n <= menge - menge / 8), "{menge} auf {neu:?}");
    }

    /// Wird der Speicher knapp, gehen die Texte fertiger Stylesheets
    /// (ns_stil_texte_weg in c/spaet.c). Die Seite bleibt gestaltet, und die
    /// nächste mit denselben Stylesheets holt sie neu statt leer aus dem Speicher.
    #[test]
    fn stylesheets_ohne_text() {
        c(ohne_text_innen);
    }

    fn ohne_text_innen() {
        if im_eigenen_prozess("stylesheets_ohne_text") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_STIL_TEXTE_TEST", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_STIL_TEXTE_TEST", "4000000000"));
        let (port, log) = mitschreibender_server(|a| {
            let seite = |weiter: &str| format!("<html><head>{weiter}<title>Titel</title><link rel=stylesheet href=/a.css><link rel=stylesheet href=/b.css></head><body><p class=a>x</p><p class=b>x</p></body></html>");
            let (art, t) = match a.split(' ').nth(1).unwrap_or("") {
                "/a.css" => ("text/css", "body{margin:0;background:#fff} p{margin:0;height:100px;color:transparent} .a{background:#0f0}".into()),
                "/b.css" => ("text/css", ":root{--b:#00f} .b{background:var(--b)}".into()),
                "/zwei" => ("text/html", seite("")),
                _ => ("text/html", seite("<meta http-equiv=refresh content='1;url=/zwei'>")),
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: {art}\r\nCache-Control: max-age=600\r\nContent-Length: {}\r\n\r\n{t}", t.len())
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "stylesheets_ohne_text");
        for farbe in [0x00_FF00, 0x00_00FF] {
            assert!(bild.px.iter().filter(|&&p| p & 0xFF_FFFF == farbe).count() >= 600 * 95, "Farbe {farbe:06x} fehlt");
        }
        let log = log.lock().unwrap().join("\n");
        // (64 Bit: Der Speicher ist nie knapp, die Texte bleiben)
        let mal = if cfg!(target_pointer_width = "32") { 2 } else { 1 };
        assert_eq!((log.matches("GET /zwei").count(), log.matches("GET /a.css").count()), (1, mal), "{log}");
    }

    /// Der Text der `<script>` einer Seite, die ohne JavaScript lädt, zählt
    /// nicht zum HTML – auch über Stücke des Abrufs hinweg (c/abruf.c).
    #[test]
    fn html_ohne_skripte() {
        unsafe extern "C" {
            fn ns_ohne_skripte_text(d: *mut u8, n: usize, stueck: usize) -> usize;
        }
        for (html, soll) in [
            ("<p>a<b</p><script>var a = '<b>';</script><p>b", "<p>a<b</p><script><</script><p>b"),
            ("<SCRIPT src='x' type=json>{\"a\": 1}</Script >c<script></script>d", "<SCRIPT src='x' type=json></Script >c<script></script>d"),
            ("<scripts>a</scripts><<script\n>a<</script>", "<scripts>a</scripts><<script\n><</script>"),
            ("ä<script>ö", "ä<script>"),
            // Hier beginnt keines: Kommentar, Titel, Textfeld, Stil, Attribut
            ("<!-- <script src=a /> --><p>T</p><script>x</script>e", "<!-- <script src=a /> --><p>T</p><script></script>e"),
            ("<p><!--a--><script>b</script><!--><script>c</script>", "<p><!--a--><script></script><!--><script></script>"),
            ("<title>Das <script>-Element</title>a<script>b</script>", "<title>Das <script>-Element</title>a<script></script>"),
            ("<TextArea id=a><script></textarea>a<script>b</script>", "<TextArea id=a><script></textarea>a<script></script>"),
            ("<style>a::before{content:'<script>'}</style>b<script src=\"a>b\">c</script>d", "<style>a::before{content:'<script>'}</style>b<script src=\"a>b\"></script>d"),
            ("<a title = '<script>'b=c'>b</a><script>c</script>", "<a title = '<script>'b=c'>b</a><script></script>"),
            // ein Skript, das eines schreibt
            ("<script><!-- a('<script>b</script>') --></script>c", "<script><<</script>c"),
        ] {
            for stueck in [1, 2, 3, 7, 1000] {
                let mut d = html.as_bytes().to_vec();
                // SAFETY: Zeiger und Länge des Puffers.
                let n = unsafe { ns_ohne_skripte_text(d.as_mut_ptr(), d.len(), stueck) };
                assert_eq!(std::str::from_utf8(&d[..n]), Ok(soll), "Stücke zu {stueck}");
            }
        }
        // K267: Von einem riesigen Stil bleibt der Anfang, das nächste ist ganz da
        assert!(c_umgebung("NS_STIL_MAX_TEST", "10"));
        for stueck in [1, 3, 1000] {
            let mut d = b"<style>a{b:c}d{e:f}g<h</STYLE>i<style>j{}</style>k<script>l</script>".to_vec();
            // SAFETY: wie oben.
            let n = unsafe { ns_ohne_skripte_text(d.as_mut_ptr(), d.len(), stueck) };
            assert_eq!(std::str::from_utf8(&d[..n]), Ok("<style>a{b:c}d{e:<</STYLE>i<style>j{}</style>k<script></script>"), "Stücke zu {stueck}");
        }
        // Ein riesiger `<header>`: Danach bleiben Kästen darin leer, der Rest ist ganz da
        assert!(c_umgebung("NS_KOPF_MAX_TEST", "20"));
        for (html, soll) in [
            ("<header><div>Logo und mehr</div><div><div>a</div><p>b</p></div><ul class='x'><li>c<ul></ul></ul><p>d</p></header><main><div>Inhalt</div></main>",
             "<header><div>Logo und mehr</div><div></div><ul class='x'></ul><p>d</p></header><main><div>Inhalt</div></main>"),
            ("<div>a</div><header><b>kurz</b></header><div>b</div>", "<div>a</div><header><b>kurz</b></header><div>b</div>"),
            ("<header><p>1234567890123</p><nav><script>a('</nav>')</script></nav><i>z</i></header>", "<header><p>1234567890123</p><nav></nav><i>z</i></header>"),
        ] {
            for stueck in [1, 3, 7, 1000] {
                let mut d = html.as_bytes().to_vec();
                // SAFETY: wie oben.
                let n = unsafe { ns_ohne_skripte_text(d.as_mut_ptr(), d.len(), stueck) };
                assert_eq!(std::str::from_utf8(&d[..n]), Ok(soll), "Stücke zu {stueck}");
            }
        }
        c_umgebung("NS_KOPF_MAX_TEST", "");
        // die Grenze mitten in `</style`
        for grenze in 6..14 {
            assert!(c_umgebung("NS_STIL_MAX_TEST", &grenze.to_string()));
            let mut d = b"<style>a{b:c}</style>k<script>l</script>".to_vec();
            // SAFETY: wie oben.
            let n = unsafe { ns_ohne_skripte_text(d.as_mut_ptr(), d.len(), 1000) };
            let soll = format!("<style>{}</style>k<script></script>", &"a{b:c}"[..6.min(grenze)]);
            assert_eq!(std::str::from_utf8(&d[..n]), Ok(soll.as_str()), "Grenze {grenze}");
        }
        c_umgebung("NS_STIL_MAX_TEST", "");
    }

    /// Neben der alten Seite ist kaum Speicher frei (c/spaet.c): Sie macht der
    /// neuen Platz, und diese endet nie, bevor etwas Lesbares dasteht.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn naechste_seite_bei_knappem_speicher() {
        c(naechste_seite_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn naechste_seite_innen() {
        unsafe extern "C" {
            static ns_alte_seiten: u32;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_KASTEN_RESERVE_TEST", "");
            }
        }
        let _z = Zuruecksetzen;
        // immer zu wenig
        assert!(c_umgebung("NS_KASTEN_RESERVE_TEST", "4000000000"));
        let (port, _log) = mitschreibender_server(|anfrage| {
            let seite = if anfrage.starts_with("GET /zwei ") {
                format!("<html><body style='margin:0;background:white'>{}<div style='width:300px;height:100px;background:#0f0'></div>{}</body></html>", "<b>x</b> ".repeat(100), "<p>y</p>".repeat(3000))
            } else {
                "<html><head><meta http-equiv=refresh content='1;url=/zwei'></head><body style='background:#f00'>eins</body></html>".into()
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{seite}", seite.len())
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "naechste_seite_bei_knappem_speicher");
        assert!(bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count() >= 300 * 76, "Anfang sichtbar");
        assert_eq!(meldung(), "Seite zu gross – nur der Anfang gezeigt");
        // SAFETY: Zähler in c/tabs.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_alte_seiten }, 1, "die alte Seite machte Platz");
    }

    /// Köpfe, die eine Seite an den Prüfungen in js/vorspann.js vorbeibringt,
    /// ergeben eine Ausnahme und keine halbe Anfrage (g_abruf, c/abruf.c).
    #[test]
    fn fetch_halbe_koepfe() {
        c(fetch_halbe_koepfe_innen);
    }

    fn fetch_halbe_koepfe_innen() {
        if im_eigenen_prozess("fetch_halbe_koepfe") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let (port, log) = mitschreibender_server(|anfrage| {
            let inhalt = if anfrage.starts_with("GET / ") {
                r#"<html><body><script>
const z = (n, w) => { try { fetch('/' + n, { headers: { a: w } }).then((r) => console.log(n, r.status), (e) => console.log(n, e instanceof TypeError)); } catch (e) { console.log(n, 'wirft'); } };
const trim = String.prototype.trim, exec = RegExp.prototype.exec;
const anders = (w) => { String.prototype.trim = function () { return String(this) === 'b' ? w : trim.call(this); }; };
anders('\0'); z('A', 'b');
anders('b\r\n\r\nc'); z('B', 'b');
String.prototype.trim = trim;
RegExp.prototype.exec = function (s) { return this.source.startsWith('[\\r') ? null : exec.call(this, s); };
z('C', 'b\r\n\r\nx: y'); z('D', 'b\0'); z('E', 'b\nx: y');
RegExp.prototype.exec = exec;
z('F', ' b ');
</script></body></html>"#
            } else {
                "ok"
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len())
        });
        let (r, _) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        for n in ["A true", "B true", "C true", "D true", "E true", "F 200"] {
            assert!(k.contains(&format!("log: {n}")), "{n}\n{k}");
        }
        let l = log.lock().unwrap();
        assert!(l.iter().all(|a| ["GET / ", "GET /favicon.ico ", "GET /F "].iter().any(|p| a.starts_with(p))), "{l:?}");
        assert!(l.iter().all(|a| a.ends_with("\r\n\r\n")), "nichts nach den Köpfen: {l:?}");
    }

    /// Umleitung 307 und 308: Ein Abruf mit eigenen Köpfen folgt ihr und nimmt
    /// sie mit, zu einer fremden Herkunft geht er ohne sie (llcache_kopie).
    #[test]
    fn umleitung_mit_eigenen_koepfen() {
        c(umleitung_innen);
    }

    fn umleitung_innen() {
        if im_eigenen_prozess("umleitung_mit_eigenen_koepfen") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let (port, log) = mitschreibender_server(|anfrage| {
            let pfad = anfrage.split(' ').nth(1).unwrap_or("");
            let (kopf, inhalt) = match pfad {
                "/" => (
                    "200 OK\r\nContent-Type: text/html".to_string(),
                    r#"<html><body><script>
const z = (n, u, o) => fetch(u, o).then(async (r) => console.log(n, r.status, await r.text()), () => console.log(n, 'nein'));
const h = { headers: { 'X-Eigen': 'ja' } };
z('A', '/307/ziel', h); z('B', '/308/ziel', h); z('C', '/308/ziel'); z('D', '/307/fremd?' + location.port, h); z('E', '/302/ziel');
z('F', '/307/ziel', { method: 'PUT', body: 'x' }); z('G', '/302/ziel', h);
</script></body></html>"#
                        .to_string(),
                ),
                "/ziel" => ("200 OK\r\nContent-Type: text/plain".into(), if anfrage.contains("X-Eigen: ja") || anfrage.contains("x-eigen: ja") { "mit" } else { "ohne" }.into()),
                "/fremd" => ("200 OK\r\nContent-Type: text/plain".into(), "fremd".into()),
                _ => {
                    let (code, ziel) = pfad[1..].split_once('/').unwrap_or(("404", ""));
                    let ziel = ziel.strip_prefix("fremd?").map_or(format!("/{ziel}"), |p| format!("http://localhost:{p}/fremd"));
                    (format!("{code} Woanders\r\nLocation: {ziel}\r\nContent-Type: text/plain"), String::new())
                }
            };
            format!("HTTP/1.0 {kopf}\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len())
        });
        let (r, _) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        for z in ["A 200 mit", "B 200 mit", "C 200 ohne", "D nein", "E 200 ohne", "F 307 ", "G 200 mit"] {
            assert!(k.contains(&format!("log: {z}")), "{z}\n{k}");
        }
        let l = log.lock().unwrap();
        let fremd = l.iter().find(|a| a.starts_with("GET /fremd ")).expect("folgt auch zur fremden Herkunft");
        assert!(!fremd.to_lowercase().contains("x-eigen"), "{fremd}");
    }

    /// pushState: replaceState lässt stehen, was danach kommt; Sprungmarken
    /// rollen nur, „Neu laden“ lädt die gezeigte Adresse, und die Seite kann
    /// „Zurück“ nicht abstellen.
    #[test]
    fn verlauf_der_seite_weiter() {
        c(verlauf_weiter_innen);
    }

    fn verlauf_weiter_innen() {
        if im_eigenen_prozess("verlauf_der_seite_weiter") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        js_konsole(true);
        let (port, log) = mitschreibender_server(|anfrage| {
            let inhalt = if anfrage.starts_with("GET /a ") {
                r#"<html><body style="background:#0f0"><script>
const wo = () => location.pathname + location.search;
onpopstate = (e) => { console.log('pop', e.state && e.state.n, wo()); if (e.state && e.state.n === 1) history.replaceState({ n: 1 }, ''); };
onload = () => setTimeout(() => { history.pushState({ n: 1 }, '', '/b?y=2'); history.pushState({ n: 2 }, '', '/c'); }, 100);
setTimeout(() => { location.hash = '#x'; }, 2600);
setTimeout(() => { __ns_verlauf = () => {}; console.log('noch da', wo()); }, 3100);
</script></body></html>"#
            } else {
                "<html><body>andere</body></html>"
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len())
        });
        // Zurück, Vor, (Sprungmarke), Zurück, neu laden
        assert!(c_umgebung("NS_TEST_EINGABE", "1500:22:20;2100:63:20;3800:22:20;4400:104:20"));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 640, 360, 5500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "verlauf_der_seite_weiter");
        let k = js_konsole(true);
        println!("{k}");
        let zeilen: Vec<&str> = k.lines().filter(|z| z.starts_with("log: ")).collect();
        assert_eq!(zeilen, ["log: pop 1 /b?y=2", "log: pop 2 /c", "log: noch da /c", "log: pop 1 /b?y=2"]);
        let l = log.lock().unwrap();
        let geladen: Vec<&str> = l.iter().filter_map(|a| a.split(' ').nth(1)).filter(|p| *p != "/favicon.ico").collect();
        assert_eq!(geladen, ["/a", "/b?y=2"], "nur „Neu laden“ lädt, und zwar die gezeigte Adresse");
    }

    /// Erst ohne, dann mit JavaScript: Die gekürzte Fassung im
    /// Zwischenspeicher (c/abruf.c) zählt dann nicht.
    #[test]
    fn mit_js_wieder_ganz() {
        c(|| mit_js_wieder_ganz_innen("mit_js_wieder_ganz", "frisch"));
    }

    /// … auch wenn der Server sagt, sie sei noch gültig (304).
    #[test]
    fn mit_js_wieder_ganz_veraltet() {
        c(|| mit_js_wieder_ganz_innen("mit_js_wieder_ganz_veraltet", "alt"));
    }

    fn mit_js_wieder_ganz_innen(name: &str, pfad: &str) {
        if im_eigenen_prozess(name) {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let (port, log) = mitschreibender_server(|anfrage| {
            if anfrage.contains("If-None-Match") {
                return "HTTP/1.0 304 Not Modified\r\nETag: \"a\"\r\n\r\n".into();
            }
            let alt = anfrage.starts_with("GET /alt ");
            let inhalt = "<html><body style='margin:0;background:white'><div id=r style='width:300px;height:200px;background:#00f'></div><script>document.getElementById('r').style.background = '#0f0'</script></body></html>";
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nETag: \"a\"\r\nCache-Control: max-age={}\r\nContent-Length: {}\r\n\r\n{inhalt}", if alt { 0 } else { 600 }, inhalt.len())
        });
        let adresse = format!("http://127.0.0.1:{port}/{pfad}");
        assert!(ohne_js_setzen(&adresse));
        assert!(c_umgebung("NS_TEST_EINGABE", "1200:J:0"));
        let (r, bild) = lauf_mit(&adresse, 480, 320, 3500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        assert_eq!(seite_farbe(&bild, 100, 100), 0x00_FF00, "Skript lief");
        assert_eq!(log.lock().unwrap().iter().filter(|a| a.starts_with(&format!("GET /{pfad} "))).count(), 2);
    }

    /// Bei vollem Speicher bleiben die Lesezeichen, wie sie sind (Öffnen und
    /// Schliessen des Browsers genügte, und sie waren weg); fiel der Strom
    /// zwischen Löschen und Umbenennen aus, gilt die neue Datei.
    #[test]
    fn lesezeichen_bei_vollem_speicher() {
        c(lesezeichen_bei_vollem_speicher_innen);
    }

    fn lesezeichen_bei_vollem_speicher_innen() {
        if im_eigenen_prozess("lesezeichen_bei_vollem_speicher") {
            return;
        }
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_lz_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        assert!(c_umgebung("NS_TEST_PLATZ_FREI", "0"));
        let alt = "<html><head><title>Lesezeichen</title></head><body>\n<ul>\n<li><a href=\"http://127.0.0.1/eins\">Eins</a></li>\n<li><a href=\"http://127.0.0.1/zwei\">Zwei</a></li>\n</ul>\n</body></html>\n";
        // (unterbrochen: Es gibt nur die neue Datei)
        std::fs::write(ordner.join("Lesezeichen.neu"), alt).unwrap();
        let (r, _) = lauf_mit("about:blank", 480, 320, 1500, false).expect("Bild");
        c_umgebung("NS_TEST_PLATZ_FREI", ""); // (32 Bit: ein Prozess für alle)
        assert_eq!(r, 0);
        assert_eq!(std::fs::read_to_string(ordner.join("Lesezeichen")).unwrap_or_default(), alt, "Lesezeichen bleiben");
        assert!(!ordner.join("Lesezeichen.neu").exists(), "keine Hilfsdatei übrig");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ist die Seite, die ohne JavaScript neu geladen würde, die Antwort auf
    /// ein Formular, bleibt sie; ein GET brächte das leere Formular zurück.
    #[test]
    fn formular_ergebnis_bleibt() {
        c(formular_ergebnis_bleibt_innen);
    }

    fn formular_ergebnis_bleibt_innen() {
        if im_eigenen_prozess("formular_ergebnis_bleibt") {
            return;
        }
        ressourcen();
        assert!(c_umgebung("NS_RUECKFALL_MS", "300"));
        assert!(c_umgebung("NS_TEST_EINGABE", "1500:100:80"));
        let (port, log) = mitschreibender_server(|anfrage| {
            let antwort = |art: &str, t: &str| format!("HTTP/1.0 200 OK\r\nContent-Type: {art}\r\nContent-Length: {}\r\n\r\n{t}", t.len());
            if anfrage.starts_with("POST /senden") {
                antwort("text/html", "<html><head><script src=/langsam.js></script></head><body style='margin:0;background:#0f0'>Ergebnis</body></html>")
            } else if anfrage.starts_with("GET /langsam.js") {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                antwort("text/javascript", "1;")
            } else {
                antwort("text/html", "<html><body style='margin:0;background:#00f'><form method=post action=/senden><input type=submit value='Senden Senden Senden' style='width:400px;height:200px'></form></body></html>")
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 6000, true).expect("Bild");
        assert_eq!(r, 0);
        let l = log.lock().unwrap();
        let zeilen: Vec<&str> = l.iter().map(|a| a.lines().next().unwrap_or("")).collect();
        println!("{zeilen:?}");
        assert!(zeilen.iter().any(|z| z.starts_with("POST /senden")), "abgeschickt");
        assert!(!zeilen.iter().any(|z| z.starts_with("GET /senden")), "nicht als GET neu geladen");
        assert_eq!(seite_farbe(&bild, 300, 200), 0x00_FF00, "das Ergebnis ist da");
    }

    /// „Zurücksetzen“ stellt die Vorgaben wieder her; ein leeres Pflichtfeld
    /// hält das Abschicken auf, ein ausgefülltes nicht.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn formular_knoepfe() {
        for _ in 0..4 {
            c(formular_knoepfe_innen);
        }
    }

    #[cfg(target_pointer_width = "32")]
    fn formular_knoepfe_innen() {
        static FALL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
        ressourcen();
        const FELD: &str = "position:absolute;left:0;width:200px;height:30px;margin:0;box-sizing:border-box;top:";
        // (der Hinweis deckt oben 3 s lang zu)
        // was wohin getippt wird, dann „Senden“ (Seite ab y 40) – einmal ohne JavaScript
        let (js, pflicht, eingabe, soll) = [
            (false, "", "900:100:55;1100:T:neu;1300:10:95;1500:100:155;1900:100:195", Some("GET /senden?t=alt&k=an")),
            (true, "", "900:100:55;1100:T:neu;1300:10:95;1500:100:155;1900:100:195", Some("GET /senden?t=alt&k=an")),
            (true, "required value=''", "900:100:195", None),
            (true, "required value=''", "900:100:195;4300:100:55;4500:T:neu;4900:100:195", Some("GET /senden?t=neu&k=an")),
        ][FALL.fetch_add(1, core::sync::atomic::Ordering::Relaxed)];
        assert!(c_umgebung("NS_TEST_EINGABE", eingabe));
        let wert = if pflicht.is_empty() { "value=alt" } else { pflicht };
        let seite = format!("<html><body style='margin:0'><form action=/senden><input name=t {wert} style='{FELD}0'><input type=checkbox name=k value=an checked style='position:absolute;left:0;top:45px;margin:0;width:20px;height:20px'><input type=reset value=Leeren style='{FELD}100px'><input type=submit value=Senden style='{FELD}140px'></form></body></html>");
        SEITE_FORMULAR.lock().unwrap().clone_from(&seite);
        let (port, log) = mitschreibender_server(|_| {
            let t = SEITE_FORMULAR.lock().unwrap().clone();
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{t}", t.len())
        });
        let (r, _) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 6500, js).expect("Bild");
        assert_eq!(r, 0);
        let l = log.lock().unwrap();
        let gesendet: Vec<&str> = l.iter().filter_map(|a| a.lines().next()).filter(|z| z.contains("/senden")).collect();
        println!("{js} {pflicht:?}: {gesendet:?}");
        assert_eq!(gesendet.first().map(|z| z.trim_end_matches(" HTTP/1.1").trim_end_matches(" HTTP/1.0")), soll);
        c_umgebung("NS_TEST_EINGABE", "");
    }

    #[cfg(target_pointer_width = "32")]
    static SEITE_FORMULAR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

    /// Wer während des Rückfalls „ohne JavaScript“ anderswohin geht, landet
    /// dort und nicht wieder auf der Seite, die hing.
    #[test]
    fn rueckfall_gibt_nach() {
        c(rueckfall_gibt_nach_innen);
    }

    fn rueckfall_gibt_nach_innen() {
        if im_eigenen_prozess("rueckfall_gibt_nach") {
            return;
        }
        ressourcen();
        assert!(c_umgebung("NS_RUECKFALL_MS", "600"));
        // erst der obere Link, kurz nach dem Rückfall der untere
        assert!(c_umgebung("NS_TEST_EINGABE", "1500:100:80;2250:100:200"));
        let (port, log) = mitschreibender_server(|anfrage| {
            let antwort = |art: &str, t: &str| format!("HTTP/1.0 200 OK\r\nContent-Type: {art}\r\nContent-Length: {}\r\n\r\n{t}", t.len());
            if anfrage.starts_with("GET /haengt.js") {
                std::thread::sleep(std::time::Duration::from_millis(8000));
                antwort("text/javascript", "1;")
            } else if anfrage.starts_with("GET /haengt") {
                antwort("text/html", "<html><head><script src=/haengt.js></script></head><body style='margin:0;background:#f00'>hängt</body></html>")
            } else if anfrage.starts_with("GET /neu") {
                std::thread::sleep(std::time::Duration::from_millis(500));
                antwort("text/html", "<html><body style='margin:0;background:#0f0'>neu</body></html>")
            } else {
                antwort("text/html", "<html><body style='margin:0;background:#00f'><a href=/haengt style='display:block;height:100px;background:#888'>A</a><a href=/neu style='display:block;height:200px;background:#ccc'>B</a></body></html>")
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 6000, true).expect("Bild");
        assert_eq!(r, 0);
        let l = log.lock().unwrap();
        let zeilen: Vec<&str> = l.iter().map(|a| a.lines().next().unwrap_or("")).collect();
        println!("{zeilen:?}");
        assert_eq!(seite_farbe(&bild, 300, 200), 0x00_FF00, "die neue Seite bleibt");
        assert_eq!(zeilen.iter().filter(|z| z.starts_with("GET /haengt ")).count(), 1, "die alte kommt nicht wieder");
    }

    /// Ein Skript ändert `el.style`, und im style-Attribut steckt ein Bild als
    /// `data:…;base64,…`: Das „;“ darin trennt keine Angaben.
    #[test]
    fn stil_mit_eingebettetem_bild() {
        c(stil_mit_eingebettetem_bild_innen);
    }

    fn stil_mit_eingebettetem_bild_innen() {
        if im_eigenen_prozess("stil_mit_eingebettetem_bild") {
            return;
        }
        ressourcen();
        let (port, _log) = mitschreibender_server(|_| {
            let kasten = |id: &str, url: &str| format!("<div id={id} style=\"background-image:url({url});width:480px;height:150px;background-color:red\"></div>");
            let html = format!(
                "<html><body style='margin:0;background:#0f0'>{}{}<script>let gut=true;for(const i of ['a','b']){{const e=document.getElementById(i);e.style.display='none';if(!e.getAttribute('style').includes(';base64,AAAA')||e.style.width!=='480px')gut=false}}if(!gut)document.body.style.background='#f00'</script></body></html>",
                kasten("a", "'data:image/png;base64,AAAA'"),
                kasten("b", "data:image/png;base64,AAAA")
            );
            format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len())
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!((seite_farbe(&bild, 300, 60), seite_farbe(&bild, 300, 200)), (0x00_FF00, 0x00_FF00));
    }

    /// Kommt ein <style> in Stücken aus dem Netz, wird es einmal gelesen und
    /// nicht bei jedem Stück ganz von vorn (am Board Sekunden).
    #[test]
    fn stil_in_stuecken() {
        c(stil_in_stuecken_innen);
    }

    fn stil_in_stuecken_innen() {
        if im_eigenen_prozess("stil_in_stuecken") {
            return;
        }
        use std::io::{Read, Write};
        unsafe extern "C" {
            static ns_stil_gelesen: u32;
        }
        ressourcen();
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let _ = s.read(&mut [0u8; 4096]);
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n<html><head><style>");
                for i in 0..12 {
                    let regeln: String = (0..200).map(|k| format!(".k{i}_{k} {{ color: #123456 }}\n")).collect();
                    let _ = s.write_all(regeln.as_bytes());
                    let _ = s.flush();
                    std::thread::sleep(std::time::Duration::from_millis(80));
                }
                let _ = s.write_all(b"body { margin: 0; background: #0f0 }</style></head><body><p id=a>A<b>B<!--x-->C</b><i></i>D</p><p id=b></p><script>document.title = document.getElementById('a').textContent + '|' + document.getElementById('b').textContent + '|'; if (document.title !== 'ABCD||') document.body.style.background = '#f00'</script></body></html>");
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 4000, true).expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(seite_farbe(&bild, 300, 200), 0x00_FF00, "Stil gilt, textContent stimmt");
        // SAFETY: nur gelesen, der Browser ist zu Ende.
        let n = unsafe { ns_stil_gelesen };
        println!("gelesen: {n}");
        assert!(n <= 2, "Stylesheet {n}-mal gelesen");
    }

    /// „Neu laden“, und der Server sagt spät „unverändert“ (304): Wird in der
    /// Zwischenzeit der Speicher knapp, bleibt der Text der Seite trotzdem da.
    #[test]
    fn neu_laden_bei_wenig_speicher() {
        c(neu_laden_bei_wenig_speicher_innen);
    }

    fn neu_laden_bei_wenig_speicher_innen() {
        if im_eigenen_prozess("neu_laden_bei_wenig_speicher") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
                c_umgebung("NS_BILD_RESERVE_TEST", "");
            }
        }
        let _z = Zuruecksetzen;
        let (port, log) = mitschreibender_server(|anfrage| {
            if anfrage.contains("If-None-Match") {
                if anfrage.starts_with("GET / ") {
                    std::thread::sleep(std::time::Duration::from_millis(2000));
                }
                return "HTTP/1.0 304 Not Modified\r\nETag: \"a\"\r\n\r\n".into();
            }
            let (typ, inhalt) = if anfrage.starts_with("GET /b.svg ") {
                ("image/svg+xml", "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='200'><rect width='200' height='200' fill='#f00'/></svg>")
            } else {
                ("text/html", "<html><body style='margin:0;background:#0f0'><script>setTimeout(() => { const i = new Image(); i.src = '/b.svg'; document.body.append(i); }, 2300)</script></body></html>")
            };
            format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nETag: \"a\"\r\nCache-Control: max-age=0\r\nContent-Length: {}\r\n\r\n{inhalt}", inhalt.len())
        });
        // neu laden; ein Skript der alten Seite holt inzwischen noch ein Bild
        assert!(c_umgebung("NS_TEST_EINGABE", "1500:104:20"));
        let knapp = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1700));
            c_umgebung("NS_BILD_RESERVE_TEST", "4000000000");
            std::thread::sleep(std::time::Duration::from_millis(1300));
            c_umgebung("NS_BILD_RESERVE_TEST", "");
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 5000, true).expect("Bild");
        knapp.join().unwrap();
        assert_eq!(r, 0);
        zeigen(&bild, "neu_laden_bei_wenig_speicher");
        let l = log.lock().unwrap();
        assert!(l.iter().any(|a| a.starts_with("GET / ") && a.contains("If-None-Match")), "neu geladen");
        assert_eq!(seite_farbe(&bild, 100, 100), 0x00_FF00, "die Seite ist da");
    }

    /// Kleine Kacheln aus einem grossen Bild (c/nativ.c): Das Bild wird einmal
    /// verkleinert, nicht für jede Kachel neu gelesen.
    #[test]
    fn kleine_kacheln() {
        c(kleine_kacheln_innen);
    }

    fn kleine_kacheln_innen() {
        if im_eigenen_prozess("kleine_kacheln") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                kern::mass::display_setzen(kern::mass::Mass::EINS);
            }
        }
        let _z = Zuruecksetzen;
        kern::mass::display_setzen(kern::mass::Mass::ZWEI);
        // oben grün, unten blau
        let px: Vec<u32> = (0..256 * 256).map(|i| if i < 128 * 256 { 0x00_FF00 } else { 0x00_00FF }).collect();
        let bild = spatz::image::encode_png(256, 256, &px).iter().fold(String::from("data:image/png,"), |u, b| u + &format!("%{b:02X}"));
        let seite = format!("<html><body style='margin:0;background:url({bild}) 0 0/1px 2px'><div style='height:80px;background:url({bild}) 0 0/16px 16px'></div><div style='height:40px;background:#f00 url({bild}) 0 0/0'></div></body></html>");
        let t = std::time::Instant::now();
        let (r, bild) = lauf_mit(&data_url(&seite), 640, 360, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "kleine_kacheln");
        assert!(t.elapsed().as_secs() < 8, "zu langsam: {:?}", t.elapsed());
        // (Bild in Gerätepunkten: zwei je Punkt der Seite, 40 Punkte Leiste)
        let farbe = |x: usize, y: usize| bild.px[(80 + y) * bild.breite + x] & 0xFF_FFFF;
        for i in [0, 3, 17] {
            assert_eq!([farbe(i * 32 + 9, 32 + 5), farbe(i * 32 + 9, 32 + 24)], [0x00_FF00, 0x00_00FF], "Kachel {i}");
        }
        assert_eq!(farbe(600, 200), 0xFF_0000, "Grösse 0: kein Bild");
        let zeilen: Vec<u32> = (0..4).map(|y| farbe(700, 400 + y)).collect();
        assert_eq!(zeilen, [0x00_FF00, 0x00_FF00, 0x00_00FF, 0x00_00FF]);
    }

    /// Hintergrund und Maske in einer Regel; Verschachteltes nimmt ein Ende
    /// (c/css_vorbereitung.c)
    #[test]
    fn hintergrund_und_maske() {
        if !im_eigenen_prozess("hintergrund_und_maske") {
            c(hintergrund_und_maske_innen);
        }
    }

    fn hintergrund_und_maske_innen() {
        for (css, da, weg) in [
            // die Farben des `<svg>` bleiben beisammen
            (".i{fill:#fff;background:url(k.png) no-repeat;stroke:none}", "fill:#fff;stroke:none;", "\u{1}"),
            // Verlauf als Maske: Das Muster behält seine Lage
            (".h{background:url(m.png) repeat;-webkit-mask-image:linear-gradient(#000,transparent);-webkit-mask-repeat:no-repeat;-webkit-mask-size:100% 100%}", "url(m.png)", "no-repeat"),
            (".h{mask-size:100% 100%;mask-image:linear-gradient(#000,transparent);background:url(m.png)}", "url(m.png)", "order:1"),
            // ein Bild als Maske, auch in einer Variable oder in einer anderen Regel
            (":root{--i:url(k.svg)}.u{mask:var(--i) no-repeat;mask-size:100% 100%;background-color:red}", "order:1120800", "\u{1}"),
            (".v{mask-size:20px}", "order:28000", "\u{1}"),
            // die Farbe danach nimmt der Maske das Bild nicht weg
            (".w{mask:url(a.svg) no-repeat;background:currentColor}", "background-color:currentColor", "background:"),
            (".x{color:red;background:#fff}", "background:#fff", "background-color"),
        ] {
            let text = css_text(css);
            assert!(text.contains(da) && !text.contains(weg), "{css}\n{text}");
        }
        for wert in ["url(x)", "url(x) linear-gradient(red,blue)", "url(x),url(y)", "url(x),red"] {
            let text = css_text(&format!(".a{{background:{}{wert}}}.b{{color:red}}", "background:".repeat(5000)));
            assert!(text.contains(".b{color:red"), "{wert}: {} Byte … {}", text.len(), &text[text.len().saturating_sub(200)..]);
        }
    }

    /// Mehrere Menüs neben dem Bildschirm: Jedes geht wieder auf, auch wenn
    /// seine Regel nur ein Attribut nennt.
    #[test]
    fn menues_nach_attribut() {
        c(menues_nach_attribut_innen);
    }

    fn menues_nach_attribut_innen() {
        if im_eigenen_prozess("menues_nach_attribut") {
            return;
        }
        ressourcen();
        let seite = "<html><head><style>body { margin: 0 } nav { width: 60px; height: 40px; background: #0f0 }
.a { position: fixed; top: 0; right: 0; transform: translate(100%) }
[data-b] { position: fixed; top: 100px; right: 0; transform: translateX(100%) }
.a.auf { transform: none } [data-b].auf { transform: none } .c.auf { visibility: hidden } .c.auf { transform: none }
</style></head><body><nav class='a auf'></nav><nav data-b=1 class=auf></nav><nav data-b=2 style='top:200px'></nav></body></html>";
        let (r, bild) = lauf_mit(&data_url(seite), 480, 440, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "menues_nach_attribut");
        let da: Vec<bool> = [20, 120, 220].iter().map(|&y| seite_farbe(&bild, 470, y) == 0x00_FF00).collect();
        assert_eq!(da, [true, true, false]);
    }

    /// Zerstückelter Heap: Reicht er für die Kanten eines SVG nicht, fehlt das
    /// Bild; der Browser läuft weiter (kolibri/src/svg.rs).
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn svg_ohne_platz() {
        c(svg_ohne_platz_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn svg_ohne_platz_innen() {
        let groesster = || kern::sys::programm_speicher_groesster_block().expect("eigener Heap");
        // (die Listen selbst liegen im Test ausserhalb des Heaps)
        let stuecke: Vec<*mut u8> = (0..16).map(|_| kern::sys::speicher_holen(60 * 1024)).collect();
        let mut voll = Vec::new();
        let mut n = 64 << 20;
        while n > 1024 {
            let p = kern::sys::speicher_holen(n);
            if p.is_null() {
                n /= 2;
            } else {
                voll.push(p);
            }
        }
        for (i, &p) in stuecke.iter().enumerate() {
            // SAFETY: eben geholt, noch nicht freigegeben.
            assert!(!p.is_null() && (i % 2 == 0 || unsafe { kern::sys::speicher_frei(p) }));
        }
        let gross = format!("<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24'><path d='M0 0{}'/></svg>", "c1e6 0 0 1e6 1 1".repeat(400));
        let klein = "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24'><path d='M0 0h24v24H0z'/></svg>";
        let mut px = vec![0u32; 24 * 24];
        for (svg, soll) in [(klein, true), (&gross, false), (klein, true)] {
            let vorher = kern::sys::notreserve_benutzt();
            // SAFETY: Zeiger und Längen der beiden Puffer.
            let gut = unsafe { ns_svg_zeichnen(svg.as_ptr(), svg.len(), px.as_mut_ptr(), 24, 24, 0.0) };
            assert_eq!((gut, kern::sys::notreserve_benutzt() - vorher), (soll, 0), "grösster Block {}", groesster());
        }
        for p in voll {
            // SAFETY: wie oben.
            assert!(unsafe { kern::sys::speicher_frei(p) });
        }
        // SAFETY: wie oben.
        assert!(unsafe { ns_svg_zeichnen(gross.as_ptr(), gross.len(), px.as_mut_ptr(), 24, 24, 0.0) }, "mit genug Platz geht es");
    }

    /// `::after` mit `opacity: 0` über der Seite (Schleier für ein Menü): erst
    /// mit Deckkraft zu sehen (c/erzeugt.c).
    #[test]
    fn schleier_unsichtbar() {
        c(schleier_unsichtbar_innen);
    }

    fn schleier_unsichtbar_innen() {
        if im_eigenen_prozess("schleier_unsichtbar") {
            return;
        }
        ressourcen();
        let seite = "<html><head><style>body { margin: 0; background: #0f0 } div { position: relative; height: 100px }
div::after { content: ''; display: block; position: absolute; top: 0; left: 0; width: 100%; height: 100%; background: rgba(0,0,0,.6); opacity: 0 }
.auf::after { opacity: 1 }</style></head><body><div></div><div class=auf></div></body></html>";
        let (r, bild) = lauf_mit(&data_url(seite), 480, 320, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "schleier_unsichtbar");
        assert_eq!([50, 150].map(|y| seite_farbe(&bild, 100, y) == 0x00_FF00), [true, false]);
    }

    /// Skripte für Werbung und Zählung lädt der Browser nicht (c/ohne_js.c).
    #[test]
    fn fremde_skripte() {
        c(fremde_skripte_innen);
    }

    fn fremde_skripte_innen() {
        unsafe extern "C" {
            fn ns_fremdskript_text(adresse: *const core::ffi::c_char) -> bool;
        }
        if im_eigenen_prozess("fremde_skripte") {
            return;
        }
        ressourcen();
        lauf_mit(&data_url("<p>a"), 480, 200, 300, true).expect("Bild");
        for (adresse, soll) in [
            (c"https://www.googletagmanager.com/gtag/js?id=1", true),
            (c"https://cookielaw.org/a.js", true),
            (c"https://cdn.quantummetric.com/qscripts/quantum.js", true),
            (c"https://assets.adobedtm.com/a/launch.min.js", true),
            (c"https://example.org/googletagmanager.com/a.js", false),
            (c"https://nicht-cookielaw.org/a.js", false),
            (c"https://www.google.com/a.js", false),
            (c"data:text/javascript,1", false),
            (c"data:text/javascript,'/gtm.js'", false),
            (c"https://cdn.tinypass.com/api/tinypass.min.js", true),
            (c"https://example.org/ac-analytics/a.js", true),
            (c"https://example.org/stats/matomo.js", true),
            (c"https://example.org/x/launch-d1193b509421.min.js", true),
            (c"https://example.org/x/launch-app.js", false),
            (c"https://example.org/x/launch-d1193b509421/", false),
        ] {
            // SAFETY: nullterminierte Adresse, NetSurf läuft nicht mehr.
            assert_eq!(unsafe { ns_fremdskript_text(adresse.as_ptr()) }, soll, "{adresse:?}");
        }
    }

    /// `:visited` am Verweis und darüber, `link` und `vlink` am `<body>`:
    /// Beim Aufbau ist die Seite noch nicht besucht, danach schon.
    #[test]
    fn besuchte_verweise() {
        c(besuchte_verweise_innen);
    }

    fn besuchte_verweise_innen() {
        if im_eigenen_prozess("besuchte_verweise") {
            return;
        }
        ressourcen();
        let datei = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/besucht.html");
        let verweise = "<a href=besucht.html></a><a href=nie.html></a><p><a href=besucht.html></a><a href=nie.html></a></p>\
                        <a class=c href=besucht.html></a><a class=c href=nie.html></a><a class=d href=besucht.html><i></i></a><a class=d href=nie.html><i></i></a>";
        let seite = format!(
            "<html><head><style>body, p {{ margin: 0 }} a, i {{ display: block; width: 40px; height: 10px; background: #00f }} a:visited {{ background: #0f0 }} p a:not(:visited) {{ background: #f00 }} \
             a.c {{ height: 0; border-top: 10px solid }} a.d:visited i {{ background: #f00 }}</style></head><body link='#ff0000' vlink='#00ff00'>{verweise}\
             <script>setTimeout(function () {{ document.body.innerHTML = '<p></p>{verweise}' }}, 500)</script></body></html>"
        );
        std::fs::write(&datei, seite).expect("Seite");
        // ohne Laufwerk: NetSurfs file:-Abrufer kennt nur Pfade wie /a/b
        let pfad = datei.canonicalize().expect("Pfad").to_string_lossy().replace('\\', "/");
        let adresse = format!("file://{}", pfad.split_once(':').map_or(&*pfad, |p| p.1));
        let (r, bild) = lauf_mit(&adresse, 480, 200, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "besuchte_verweise");
        let farben: Vec<u32> = (0..8).map(|i| seite_farbe(&bild, 5, i * 10 + 5)).collect();
        assert_eq!(farben, [0x00_FF00, 0x00_00FF, 0x00_FF00, 0xFF_0000, 0x00_FF00, 0xFF_0000, 0xFF_0000, 0x00_00FF], "{farben:06X?}");
    }

    /// `<svg>` in der Seite, als `<img>` und als CSS-Hintergrund (c/svg.c)
    #[test]
    fn svg_in_seite() {
        c(svg_in_seite_innen);
    }

    fn svg_in_seite_innen() {
        if im_eigenen_prozess("svg_in_seite") {
            return;
        }
        ressourcen();
        // Kreuz aus Leere: links oben und rechts unten gefüllt
        const T: &str = "<path d='M0 0h20v10h-20zM20 10h20v10h-20z'/></svg>";
        let svg = |a: &str| format!("<svg viewBox='0 0 40 20' {a}>{T}");
        let datei = |a: &str| format!("data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 viewBox=%220 0 40 20%22 {a}%3E%3Cpath d=%22M0 0h20v10h-20zM20 10h20v10h-20z%22/%3E%3C/svg%3E").replace(' ', "%20");
        // in 40 × 20
        const G: &[(usize, usize, char)] = &[(1, 1, 'g'), (19, 9, 'g'), (21, 5, ' '), (5, 12, ' '), (39, 19, 'g'), (41, 5, ' '), (30, 21, ' ')];
        const B: &[(usize, usize, char)] = &[(1, 1, 'b'), (19, 9, 'b'), (21, 5, ' '), (5, 12, ' '), (39, 19, 'b'), (41, 5, ' '), (30, 21, ' ')];
        let hinten = |a: &str, mehr: &str| format!("<u style=\"background:url('{}') {mehr}\"></u>", datei(a));
        kaesten(
            "svg_in_seite",
            "svg, img { display: block } svg.i { display: inline } u { display: block; width: 80px; height: 20px } .k { fill: #00f } .f { color: #0f0 } .f svg { fill: currentColor } \
             .p path { fill: rgb(0 0 255 / 100%) } .s { fill: none; stroke: #00f; stroke-width: 8px } :root { --blau: #00f } .v { fill: var(--blau) } .h { fill: #0f0; background: linear-gradient(#fff, #fff); stroke: none } .z svg { transform-origin: 0 0; transform: scale(.5) }",
            &[
                ("", &svg("width=40 height=20 fill='#0f0'"), G),
                ("color:#0f0", &svg("width=40 height=20 fill=currentColor"), G),
                ("", &svg("width=40 height=20 class=k fill='#0f0'"), B),
                ("", &format!("<div class=f>{}</div>", svg("width=40 height=20")), G),
                ("", &svg("width=40 height=20 class=p"), B),
                ("", &svg("width=40 height=20 class=v fill='#f00'"), B),
                ("", &svg("width=40 height=20 class=h fill='#f00'"), G),
                ("", "<svg width=40 height=20 class=s><path d='M0 10H40'/></svg>", &[(5, 10, 'b'), (5, 13, 'b'), (5, 2, ' '), (5, 17, ' ')]),
                // Grösse: Angabe der Seite, Seitenverhältnis, Schriftgrösse, Anteil
                ("", &svg("width=400 height=200 fill='#0f0' style='width:40px;height:20px'"), G),
                ("", &svg("fill='#0f0' style='width:40px'"), G),
                ("font-size:24px", &svg("width=2em height=1em fill='#0f0'"), &[(1, 1, 'g'), (17, 9, 'g'), (30, 5, ' '), (5, 15, ' '), (39, 19, 'g'), (52, 5, ' '), (30, 26, ' ')]),
                ("width:80px", &svg("width='50%' fill='#0f0'"), G),
                ("font-size:4px", &svg("class=i width=40 height=20 fill='#0f0'"), G),
                // Teile von anderswo in der Seite, die Sammlung selbst bleibt unsichtbar
                ("color:#0f0", "<svg width=0 height=0 style='position:absolute'><symbol id=s1 viewBox='0 0 10 10'><rect width=10 height=10 fill='url(#lauf)' /></symbol></svg><svg width=20 height=20><use href='#s1'/></svg>", &[(5, 5, 'r'), (15, 15, 'r'), (21, 5, ' ')]),
                ("", "<svg style='display:none'><linearGradient id=lauf><stop stop-color=red /></linearGradient><symbol id=s2 viewBox='0 0 9 9'><path class=k d='M0 0h9v9H0z'/></symbol></svg><svg width=20 height=20><use xlink:href='#s2'/></svg>", &[(5, 5, 'b'), (21, 5, ' ')]),
                // Text darin ist kein Text der Seite, danach geht sie weiter
                ("", "<svg width=20 height=20><title>WWWWWWWWWWWWWWWW</title><rect width=20 height=20 fill=red /></svg><i class=b></i>", &[(5, 5, 'r'), (30, 5, ' '), (100, 5, ' '), (5, 25, 'b')]),
                // aus einem Skript
                ("", "<p id=p style='margin:0'></p><script>document.getElementById('p').innerHTML = \"<svg width='20' height='20'><circle cx='10' cy='10' r='9' fill='#f00'/></svg>\"</script>", &[(10, 10, 'r'), (0, 0, ' ')]),
                // Dateien
                ("", &format!("<img src=\"{}\">", datei("fill=%22%230f0%22")), G),
                ("", &format!("<img width=40 src=\"{}\">", datei("fill=%22%230f0%22 width=%22400%22 height=%22200%22")), G),
                // (riesige `viewBox`: Siehe unten)
                ("", "<img width=40 src=\"data:image/svg+xml,%3Csvg%20xmlns=%22http://www.w3.org/2000/svg%22%20viewBox=%220%200%202000%201000%22%3E%3Cpath%20fill=%22%230f0%22%20d=%22M0%200h1000v500h-1000zM1000%20500h1000v500h-1000z%22/%3E%3C/svg%3E\">", G),
                // dieselbe in zwei Grössen, beide in einem Durchgang gezeichnet
                ("overflow:hidden;height:40px", &{
                    let bild = |b: u32, x: u32| format!("<img width={b} height=600 style='position:absolute;top:-185px;left:{x}px' src=\"{}\">", datei("fill=%22%230f0%22"));
                    bild(460, 0) + &bild(458, 240)
                }, &[(1, 5, 'g'), (228, 35, 'g'), (235, 5, ' '), (242, 5, 'g'), (465, 35, 'g'), (475, 5, ' ')]),
                // Hintergrund: ohne eigene Grösse so gross wie der Kasten
                ("", &hinten("fill=%22%230f0%22", "no-repeat"), G),
                ("", &hinten("fill=%22%230f0%22", "no-repeat right"), &[(41, 1, 'g'), (61, 5, ' '), (79, 19, 'g'), (39, 5, ' ')]),
                ("", &hinten("fill=%22%230f0%22 width=%2220%22 height=%2210%22", ""), &[(1, 1, 'g'), (11, 2, ' '), (19, 9, 'g'), (21, 1, 'g'), (21, 11, 'g')]),
                // verkleinert (der Kopf von srf.ch)
                ("", "<b class=z><svg width=80 height=40><path d='M0 0h40v20H0zM40 20h40v20H40z' fill='#0f0'/></svg></b>", G),
                // kaputt: leerer Kasten, der Rest der Seite bleibt
                ("", "<svg width=20 height=20><path d='M0 0'></svg><i class=r></i>", &[(5, 5, ' '), (5, 25, 'r')]),
            ],
        );
        // Keine Bitmap in der Grösse der `viewBox` (8 MB)
        let spitze = bild_cache()[2];
        assert!(spitze < 3 << 20, "Bitmaps: {} KB", spitze >> 10);
    }

    /// Bilder, Kästchen und frei gesetzte Kinder in Flex-Kasten und Raster, so
    /// gross wie in anderen Browsern.
    #[test]
    fn flex_bilder() {
        c(flex_bilder_innen);
    }

    fn flex_bilder_innen() {
        if im_eigenen_prozess("flex_bilder") {
            return;
        }
        ressourcen();
        kaesten("flex_bilder", "img { display: inline } input { margin: 0 } span { font-size: 9px }", &[
            ("display:flex;width:60px", "<img src=\"@G\" style='max-width:100%;height:auto'>", &[(59, 29, 'g'), (61, 5, ' '), (5, 31, ' ')]),
            ("display:flex", "<img src=\"@G\" style='height:20px'>", &[(39, 19, 'g'), (41, 5, ' '), (5, 21, ' ')]),
            ("display:flex;flex-direction:column;width:60px", "<img src=\"@g\">", &[(59, 29, 'g'), (5, 31, ' ')]),
            ("display:flex;flex-direction:column;width:60px;align-items:center", "<img src=\"@g\">", &[(9, 5, ' '), (11, 5, 'g'), (49, 19, 'g'), (51, 5, ' '), (20, 21, ' ')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<img src=\"@g\"><i class=r style='height:36px'></i>", &[(39, 19, 'g'), (41, 5, ' '), (5, 21, ' '), (245, 35, 'r')]),
            ("display:grid;grid-template-columns:1fr 1fr;width:60px", "<img src=\"@G\" style='max-width:100%'><i class='r w'></i>", &[(29, 14, 'g'), (5, 16, ' '), (31, 5, 'r')]),
            ("display:flex", "<img class=r src='data:image/png,x' alt='WWWWWWWW'><i class=g></i>", &[(5, 5, 'r'), (40, 5, 'r'), (300, 5, ' ')]),
            ("display:flex;width:60px", "<img src=\"@g\" style='max-width:100%'><img src=\"@b\" style='max-width:100%'>", &[(29, 14, 'g'), (31, 14, 'b'), (59, 5, 'b'), (5, 16, ' ')]),
            ("display:flex", "<img src=\"@g\" width=20 height=20><i class='r w' style='flex:1'>Wort und noch ein Wort</i>", &[(19, 19, 'g'), (21, 5, 'r'), (470, 5, 'r')]),
            ("display:flex", "<input type=checkbox><i class=r style='height:38px'></i>", &[(4, 30, ' '), (100, 5, ' ')]),
            ("display:flex;flex-direction:column", "<input type=checkbox><i class=r></i>", &[(100, 8, ' '), (200, 3, ' ')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<input type=radio name=a><i class='r w' style='height:38px'></i>", &[(100, 8, ' '), (4, 30, ' '), (245, 30, 'r')]),
            ("display:flex;gap:20px", "<i class=r></i><span style='position:absolute;left:300px;top:0'>x</span><i class=g></i>", &[(39, 5, 'r'), (55, 5, ' '), (61, 5, 'g')]),
            ("display:grid;grid-template-columns:1fr 1fr", "<i class='r w'></i><span style='position:absolute;left:300px;top:20px'>x</span><i class='g w'></i>", &[(5, 5, 'r'), (245, 5, 'g'), (5, 15, ' ')]),
            ("", "<p style='display:inline-flex;margin:0;background:#f00'><i class=g style='width:24px'></i><i class=b style='width:24px'></i></p>", &[(23, 5, 'g'), (25, 5, 'b'), (47, 5, 'b'), (49, 5, ' ')]),
            ("display:flex;flex-direction:column", "<i class='r w' style='max-width:100px'></i><i class='g w' style='max-width:100px;margin:0 auto'>WWWWWWWWWWWWWWWWWWWWWWW</i>", &[(99, 5, 'r'), (101, 5, ' '), (189, 15, ' '), (191, 11, 'g'), (289, 11, 'g'), (291, 15, ' ')]),
            ("display:flex", "<i class=r style='width:300px'></i><i class=g style='width:300px'></i>", &[(239, 5, 'r'), (241, 5, 'g')]),
            ("display:flex", "<i class='r w' style='flex:1;max-width:100px;padding:0 20px'></i>", &[(139, 5, 'r'), (141, 5, ' ')]),
            // Was darüber schwebt, nimmt den anderen keinen Platz weg
            ("display:flex;width:200px", "<i class='g w' style='width:260px'></i><i class=r style='position:absolute;left:0;top:0;width:300px;height:4px'></i>", &[(5, 2, 'r'), (195, 8, 'g'), (201, 8, ' ')]),
        ]);
    }

    /// Knöpfe sind auch Flex-Kästen: Symbol in der Mitte, Schrift daneben.
    #[test]
    fn flex_knopf() {
        c(flex_knopf_innen);
    }

    fn flex_knopf_innen() {
        if im_eigenen_prozess("flex_knopf") {
            return;
        }
        ressourcen();
        let k = |art: &str, inhalt: &str| format!("<button style='display:{art};align-items:center;justify-content:center;width:80px;height:30px;padding:0;border:0;border-radius:0;background:#f00'>{inhalt}</button>");
        const G: &str = "<i class=g style='width:20px'></i>";
        const M: &[(usize, usize, char)] = &[(40, 15, 'g'), (28, 15, 'r'), (52, 15, 'r'), (40, 5, 'r'), (40, 25, 'r'), (81, 15, ' ')];
        const Z: &[(usize, usize, char)] = &[(30, 15, 'g'), (50, 15, 'b'), (18, 15, 'r'), (62, 15, 'r'), (81, 15, ' ')];
        let zwei = format!("{G}<i class=b style='width:20px'></i>");
        kaesten("flex_knopf", "", &[
            ("", &k("flex", G), M),
            ("", &k("inline-flex", G), M),
            ("display:flex", &k("flex", G), M),
            ("display:flex", &k("inline-flex", &zwei), Z),
            ("", &k("flex", &zwei), Z),
            // wo es eng ist, bleiben Symbol und Inhalt ganz
            ("display:flex;width:50px", &k("flex", "<svg width=20 height=30><rect width=20 height=30 fill='#0f0'/></svg><b class=b style='height:10px'><i></i></b>").replace("width:80px;", ""), &[(10, 15, 'g'), (18, 15, 'g'), (22, 15, 'b'), (58, 15, 'b'), (61, 15, ' ')]),
        ]);
    }

    /// `z-index` ab 1 liegt über dem, was danach kommt, aber nur in seiner
    /// Ebene (aufgeklappte Menüs).
    #[test]
    fn ebenen() {
        c(ebenen_innen);
    }

    fn ebenen_innen() {
        if im_eigenen_prozess("ebenen") {
            return;
        }
        ressourcen();
        const R: &str = "<i class=r style='position:absolute;z-index:3'></i>";
        kaesten("ebenen", "", &[
            ("", &format!("{R}<i class=g style='width:80px'></i>"), &[(5, 5, 'r'), (60, 5, 'g')]),
            ("", &format!("{R}<i class=g style='position:absolute;z-index:2'></i>"), &[(5, 5, 'r')]),
            ("", &format!("{R}<i class=g style='position:absolute;z-index:3'></i>"), &[(5, 5, 'g')]),
            ("", "<i class=r style='position:absolute;z-index:calc(9995 + 1)'></i><i class=g style='position:absolute;z-index:9995'></i>", &[(5, 5, 'r')]),
            ("", "<i class=r style='z-index:3;margin-bottom:-10px'></i><i class=g></i>", &[(5, 5, 'g')]),
            // In einem Raster zählt es auch ohne `position`
            ("display:grid", "<i class=g style='grid-area:1/1;z-index:1'></i><i class=r style='grid-area:1/1'></i>", &[(5, 5, 'g')]),
            ("display:flex", "<i class=g style='width:40px;z-index:1'></i><i class=r style='width:40px;margin-left:-40px'></i>", &[(5, 5, 'g')]),
            ("", &format!("<b style='position:relative;z-index:0;height:0'>{R}</b><i class=g style='position:relative'></i>"), &[(5, 5, 'g')]),
            ("", &format!("<b style='position:absolute;z-index:4;width:60px' class=b>{R}</b><i class=g style='position:absolute;z-index:1;width:80px'></i>"), &[(5, 5, 'r'), (50, 5, 'b'), (70, 5, 'g')]),
            // Aus dem Bild geschoben: nicht zuoberst (verschoben wird nichts)
            ("", "<i class=r style='position:absolute;top:0;z-index:3;transform:translate(-50%) translateY(-200%)'></i><i class=g></i>", &[(5, 5, 'g')]),
            // `z-index` vererbt sich nicht
            ("", "<b style='position:absolute;z-index:4'><i class=r style='position:absolute'></i><i class=g style='position:absolute;z-index:1'></i></b>", &[(5, 5, 'g')]),
        ]);
    }

    /// Tippen trifft, was oben liegt; `pointer-events: none` lässt es durch.
    #[test]
    fn ebenen_tippen() {
        c(ebenen_tippen_innen);
    }

    fn ebenen_tippen_innen() {
        if im_eigenen_prozess("ebenen_tippen") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0 } div { height: 60px; background: #fff } .m { position: absolute; z-index: 5; width: 200px } .d { pointer-events: none; background: none }</style></head><body>\
            <div class=m onclick=\"this.style.background='#0f0'\"></div><div onclick=\"this.style.background='#f00'\">Darunter</div>\
            <div class='m d'><b>Schleier</b></div><div onclick=\"this.style.background='#00f'\">Darunter</div></body></html>";
        assert!(c_umgebung("NS_TEST_EINGABE", "500:20:55;900:30:115"));
        let (r, bild) = lauf_mit(&data_url(html), 480, 200, 1800, true).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, "ebenen_tippen");
        let px = |x: usize, y: usize| bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF;
        assert_eq!([px(150, 50), px(300, 50), px(300, 110)], [0x00_FF00, 0xFF_FFFF, 0x00_00FF], "Menü, darunter, unter dem Schleier");
    }

    /// `text-transform` auch für Umlaute und andere Schriften.
    #[test]
    fn grossbuchstaben() {
        c(grossbuchstaben_innen);
    }

    fn grossbuchstaben_innen() {
        if im_eigenen_prozess("grossbuchstaben") {
            return;
        }
        ressourcen();
        gleiche_zeilen("grossbuchstaben", ".gross { text-transform: uppercase } .klein { text-transform: lowercase } .wort { text-transform: capitalize }", &[
            ("<p class=gross>Eintr&auml;ge &uuml;ber K&ouml;ln, gr&ouml;&szlig;er, &eacute;&ccedil;, &#1076;&#1072;</p>", "<p>EINTR&Auml;GE &Uuml;BER K&Ouml;LN, GR&Ouml;SSER, &Eacute;&Ccedil;, &#1044;&#1040;</p>"),
            ("<p class=klein>&Auml;RGER in &Ouml;STERREICH</p>", "<p>&auml;rger in &ouml;sterreich</p>"),
            ("<p class=wort>&uuml;bung macht den meister, &eacute;lan</p>", "<p>&Uuml;bung Macht Den Meister, &Eacute;lan</p>"),
        ]);
    }

    /// `<use href="/datei.svg#name">`: Symbole aus einer Sammlung daneben.
    #[test]
    fn svg_sammlung() {
        c(svg_sammlung_innen);
    }

    fn svg_sammlung_innen() {
        if im_eigenen_prozess("svg_sammlung") {
            return;
        }
        ressourcen();
        let port = pruefserver(|pfad| match pfad {
            "/s.svg" => {
                std::thread::sleep(std::time::Duration::from_millis(300));
                (200, "Content-Type: image/svg+xml\r\n", "<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg'><defs><symbol id='gruen2'/><symbol id='gruen' viewBox='0 0 4 2'><path fill='#0f0' d='M0 0h4v2H0z'/></symbol>\
                    <symbol id=\"rot\" viewBox='0 0 4 2'><g><g><path fill='#f00' d='M0 0h4v2H0z'/></g></g></symbol></defs></svg>".into())
            }
            "/" => {
                let s = |ziel: &str| format!("<svg width=40 height=20><use href='{ziel}'/></svg>");
                (200, "Content-Type: text/html; charset=utf-8\r\n", format!(
                    "<html><head><style>body {{ margin: 0 }} svg {{ display: block }} i {{ display: block; height: 20px; background: #00f }}</style></head><body>{}{}{}{}<i></i></body></html>",
                    s("/s.svg#gruen"), s("s.svg#rot"), s("/s.svg#fehlt"), s("/fehlt.svg#rot")))
            }
            _ => (404, "Content-Type: text/html\r\n", "<svg><symbol id='rot'><path fill='#f00' d='M0 0h99v99H0z'/></symbol></svg>".into()),
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 200, 2500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "svg_sammlung");
        let farben: Vec<u32> = (0..5).map(|i| bild.px[(50 + i * 20) * bild.breite + 20] & 0xFF_FFFF).collect();
        assert_eq!(farben, [0x00_FF00, 0xFF_0000, 0xFF_FFFF, 0xFF_FFFF, 0x00_00FF], "{farben:06X?}");
    }

    /// `onclick="dlg.showModal()"`: Elemente mit `id` heissen im Skript auch so,
    /// Namen der Skripte gehen vor.
    #[test]
    fn js_namen_aus_id() {
        c(js_namen_aus_id_innen);
    }

    fn js_namen_aus_id_innen() {
        if im_eigenen_prozess("js_namen_aus_id") {
            return;
        }
        ressourcen();
        js_konsole(true);
        let html = r#"<html><body><button id=a onclick="dlg.showModal(); console.log('dialog', dlg.open)">A</button>
<button id=b onclick="eigen.ruf()">B</button><button id=c onclick="spaet.ruf()">C</button><button id=d onclick="console.log('fehlt', typeof niemand); niemand.ruf()">D</button>
<dialog id=dlg>Frage</dialog><i id=eigen></i><i id=spaet></i><script>
var eigen = { ruf() { console.log('var'); } };
const spaet = { ruf() { console.log('const'); } };
for (const n of 'abcd') document.getElementById(n).click();
</script></body></html>"#;
        let (r, _) = lauf_mit(&data_url(html), 480, 200, 1200, true).expect("Bild");
        assert_eq!(r, 0);
        let k = js_konsole(true);
        println!("{k}");
        for z in ["dialog true", "log: var", "log: const", "fehlt undefined"] {
            assert!(k.contains(z), "fehlt: {z}\n{k}");
        }
    }

    /// `justify-self` gilt nur im Raster, und Aussenabstände bleiben.
    #[test]
    fn justify_self() {
        c(justify_self_innen);
    }

    fn justify_self_innen() {
        if im_eigenen_prozess("justify_self") {
            return;
        }
        ressourcen();
        kaesten("justify_self", "", &[
            ("display:grid", "<i class=r style='justify-self:end;margin-right:20px'></i>", &[(419, 5, ' '), (421, 5, 'r'), (459, 5, 'r'), (461, 5, ' ')]),
            ("display:grid", "<i class=r style='justify-self:center'></i>", &[(219, 5, ' '), (221, 5, 'r'), (259, 5, 'r')]),
            ("display:grid;justify-items:center", "<i class=r style='justify-self:start'></i><i class='g w' style='justify-self:stretch'></i>", &[(5, 5, 'r'), (5, 15, 'g'), (470, 15, 'g')]),
            ("display:flex", "<i class=r style='justify-self:end'></i>", &[(5, 5, 'r')]),
            ("", "<i class=r style='justify-self:end'></i><i class=g style='place-self:center'></i>", &[(5, 5, 'r'), (5, 15, 'g')]),
            ("", "<i class=r style='margin-left:40px;justify-self:center'></i>", &[(39, 5, ' '), (41, 5, 'r')]),
        ]);
    }

    /// Verläufe, die durchscheinen oder nur ein Strich sind, füllen nichts;
    /// `repeat( auto-fit, …)` mit Leerzeichen; grosse Anteile.
    #[test]
    fn verlauf_und_spuren() {
        c(verlauf_und_spuren_innen);
    }

    fn verlauf_und_spuren_innen() {
        if im_eigenen_prozess("verlauf_und_spuren") {
            return;
        }
        ressourcen();
        kaesten("verlauf_und_spuren", "div { height: 30px } .u { background-size: 100% 2px; background-repeat: no-repeat; background-image: linear-gradient(90deg, #f00, #00f) }", &[
            ("background:linear-gradient(rgb(255 0 0/.1),#00f)", "", &[(5, 5, ' ')]),
            ("background:linear-gradient(rgb(255 0 0/100%),#00f)", "", &[(5, 5, 'r')]),
            ("background:linear-gradient(rgba(255,0,0,1),rgba(0,0,255,1))", "", &[(5, 5, 'r')]),
            ("background:linear-gradient(rgba(255,0,0,.9),#00f)", "", &[(5, 5, ' ')]),
            ("background-image:linear-gradient(90deg,#f00,#00f);background-size:100% 2px;background-repeat:no-repeat", "", &[(5, 15, ' ')]),
            ("' class='u", "", &[(5, 15, ' ')]),
            ("background-image:linear-gradient(90deg,#f00,#00f);background-size:cover;background-repeat:no-repeat", "", &[(5, 15, 'r')]),
            ("display:grid;grid-template-columns:repeat( auto-fit , minmax( 100px , 1fr ) );gap:20px", "<i class='r w'></i><i class='g w'></i>", &[(5, 5, 'r'), (228, 5, 'r'), (240, 5, ' '), (252, 5, 'g'), (470, 5, 'g')]),
            // die Farbe unter dem Verlauf, Farbton mit Einheit (lichess.org)
            ("background:#f00 linear-gradient(to bottom, #00f, #f00 12px) no-repeat", "", &[(5, 15, 'r')]),
            ("background:linear-gradient(rgba(0,0,255,.2), transparent) #0f0", "", &[(5, 15, 'g')]),
            ("background:linear-gradient(#f00, #00f) no-repeat", "", &[(5, 5, 'r')]),
            ("background:linear-gradient(#f00, #f00) no-repeat 0 100% / 2px 100%", "", &[(5, 5, ' ')]),
            ("background:hsl(240deg 100% 50%)", "", &[(5, 5, 'b')]),
            ("background:hsla(.33333turn, 100%, 50%, 1)", "", &[(5, 5, 'g')]),
            ("display:grid;grid-template-columns:19999fr 19999fr 19999fr", "<i class='r w'></i><i class='g w'></i><i class='b w'></i>", &[(155, 5, 'r'), (165, 5, 'g'), (325, 5, 'b'), (470, 5, 'b')]),
        ]);
    }

    /// Ein Stylesheet wie beim Laden umschreiben (c/css_vorbereitung.c).
    fn css_text(css: &str) -> String {
        unsafe extern "C" {
            fn ns_css_stueck(k: *const core::ffi::c_void, s: *const u8, n: usize, aus_n: *mut usize) -> *mut u8;
            fn ns_css_ende(k: *const core::ffi::c_void, aus_n: *mut usize) -> *mut u8;
            #[cfg(not(target_pointer_width = "32"))]
            fn free(p: *mut core::ffi::c_void);
            fn ns_css_variablen_leeren();
            static mut ns_css_ort: bool;
        }
        let schluessel = 0x5933usize as *const core::ffi::c_void;
        let mut text = String::new();
        // SAFETY: Schalter der C-Seite, die Tests laufen nacheinander.
        unsafe {
            // (64 Bit: ein Prozess für alle Tests, die Reihenfolge wechselt)
            ns_css_variablen_leeren();
            ns_css_ort = false
        };
        for teil in [css.as_bytes(), b""] {
            let mut n = 0usize;
            // SAFETY: gültiger Puffer, Ergebnis mit malloc.
            let p = unsafe {
                if teil.is_empty() { ns_css_ende(schluessel, &mut n) } else { ns_css_stueck(schluessel, teil.as_ptr(), teil.len(), &mut n) }
            };
            if !p.is_null() {
                // SAFETY: n Byte ab p.
                text.push_str(&String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }));
                // SAFETY: von malloc. 32 Bit: der Puffer liegt im Heap des
                // Testprogramms (malloc der C-Seite), der mit dem Programm endet
                #[cfg(not(target_pointer_width = "32"))]
                unsafe {
                    free(p.cast())
                };
            }
        }
        // SAFETY: wie oben.
        unsafe { ns_css_ort = true };
        text
    }

    /// Ein `\'` im Selektor beginnt keine Zeichenkette.
    #[test]
    fn css_selektor_mit_anfuehrung() {
        c(|| {
            let text = css_text(".before\\:content-\\[\\'\\'\\]:before,.o\\'k{content:''}.z{gap:4px}\n.y{gap:5px}");
            for erwartet in [".z{outline-style:solid;outline-width:4px", ".y{outline-style:solid;outline-width:5px"] {
                assert!(text.contains(erwartet), "fehlt: {erwartet}\n{text}");
            }
        });
    }

    /// Stylesheets mit unsinnig vielen oder tiefen Angaben kosten kaum Zeit und
    /// Platz.
    #[test]
    fn css_ausufernd() {
        c(|| {
            let viel = |s: &str, n: usize| s.repeat(n);
            let ebenen = |a: &str| {
                let mut t = format!(":root{{--a:{a}");
                for (v, n) in [("a", "b"), ("b", "c"), ("c", "d")] {
                    t.push_str(&format!(";--{n}:{}", viel(&format!("var(--{v})"), 60)));
                }
                t + "}"
            };
            for (name, css) in [
                ("Klammern offen", format!("a{{{}", viel("a:(;", 125_000))),
                ("Klammern zu", format!("a{{{}{}}}", viel("a:(;", 60_000), viel(")", 60_000))),
                ("calc offen", format!("a{{width:{}", viel("calc(,", 80_000))),
                ("calc tief", format!("a{{width:{}1px{}}}", viel("calc(", 40_000), viel(")", 40_000))),
                ("Klammern in calc", format!("a{{gap:calc({}1px{})}}", viel("(", 100_000), viel(")", 100_000))),
                ("rgb offen", format!("a{{color:{}", viel("rgb(", 80_000))),
                ("rgb tief", format!("a{{color:{}{}}}", viel("rgb(", 60_000), viel(")", 60_000))),
                ("minmax", format!("a{{grid-template-columns:{}{}}}", viel("minmax(1px,", 20_000), viel(")", 20_000))),
                ("@layer", viel("@layer ", 70_000)),
                ("@supports", viel("@supports x ", 40_000)),
                ("@supports mit Block", format!("{}{{}}", viel("@supports x ", 40_000))),
                ("repeat", "a{grid-template-columns:repeat(2147483647,[a] [b])}".into()),
                ("var offen", format!("a{{color:{}", viel("var(--x,", 60_000))),
                ("var tief", format!("a{{color:{}{}}}", viel("var(--x,", 40_000), viel(")", 40_000))),
                ("var-Bombe", ebenen(&viel("x", 400)) + "a{color:var(--d)}"),
                ("var-Bombe leer", ebenen("") + &viel("a{color:var(--d)}", 2000)),
                ("Regeln in Regeln", format!("{}color:red{}", viel("a,b{", 60_000), viel("}", 60_000))),
                ("Listen in Listen", format!("{}{}", viel("a,b,c,d,e,f,g,h{", 20), viel("&{x:y}", 60_000))),
                ("leere Regeln", format!("{}{}", viel("a,b,c,d,e,f,g,h{", 20), viel("&{}", 120_000))),
                (":is", format!("{}{{x:y}}", viel(":is(a,b,.c)", 40_000))),
                (":is in :is", format!("a{}b{}{{x:y}}", viel(":is(", 60_000), viel(")", 60_000))),
                (":not", format!("a{}{{x:y}}", viel(":not(.a.b,.c.d)", 30))),
                ("@media", format!("{}a{{x:y", viel("@media (width>1px),(width>2px){", 12_000))),
                ("Listen mit &", format!("{}b{{{}b{{x:y}}}}", viel("a,", 3000), viel(".x&,", 20_000))),
                ("@supports tief", format!("@supports {}{} {{a{{x:y}}}}", viel("(", 100_000), viel(")", 100_000))),
            ] {
                let start = std::time::Instant::now();
                let text = css_text(&css);
                let zeit = start.elapsed();
                println!("{name}: {} ms, {} KB", zeit.as_millis(), text.len() / 1024);
                assert!(zeit.as_millis() < 1500 && text.len() < 4 << 20, "{name}: {} ms, {} KB", zeit.as_millis(), text.len() / 1024);
            }
        });
    }

    /// `\(` im Verlauf ist keine Klammer: Die Farbe endet mit ihrem Wort.
    #[test]
    fn css_verlauf_klammer() {
        c(|| {
            let text = css_text(&format!("a{{background:linear-gradient(red,#fff\\()}}b{{margin:x/{}}}", "1 ".repeat(40)));
            assert!(text.contains("b{margin:") && !text.contains("red"), "{text}");
        });
    }

    /// `flex` mit einer unsinnig grossen Länge bleibt, wie es ist.
    #[test]
    fn css_flex_gross() {
        c(|| {
            let text = css_text("a{flex:1 1 1e300px}b{flex:1 1 2e1px}");
            assert!(text.contains("flex-basis:1e300px") && text.contains("flex-basis:20.000000px"), "{text}");
        });
    }

    /// Die Adresse von `@import` bleibt ganz, was auch immer in ihr steht;
    /// `layer` und `supports()` dahinter fallen weg.
    #[test]
    fn css_import_adresse() {
        c(|| {
            for (css, soll) in [
                ("@import url(\"css/layers.css\");", "@import url(\"css/layers.css\");"),
                ("@import url(/LayerSlider/a.css);", "@import url(/LayerSlider/a.css);"),
                ("@import 'layers.css' layer(x);", "@import 'layers.css';"),
                ("@import \"supports(x).css\" layer;", "@import \"supports(x).css\";"),
                ("@import url( 'a.css' ) layer(x) supports(display:grid) print;", ""),
                ("@import url(a.css) supports(display:grid) (min-width:9px);", "@import url(a.css) (min-width:9px);"),
                ("@import url(a.css) supports(not (display:grid));", ""),
                ("@import url(a\\)b.css) print,screen;", "@import url(a\\)b.css) all;"),
                ("@import a.css;", ""),
            ] {
                let text = css_text(&format!("{css}i{{color:red}}"));
                assert_eq!(text, format!("{soll}i{{color:red;}}"), "{css}");
            }
        });
    }

    /// Verschachtelte Regeln mit Doppelpunkt (`&:hover {`) enden mit ihrer
    /// Klammer: Was danach kommt, bleibt im Block des dunklen Designs.
    #[test]
    fn css_verschachtelt_doppelpunkt() {
        c(|| {
            for (css, soll) in [
                (":root{--vd1:#fff}@media (prefers-color-scheme:dark){.a{&:hover{color:red}}:root{--vd1:#000}}b{color:var(--vd1)}", "b{color:#fff;"),
                (":root{--vd2:#fff;&:is(.dark){color:red;--vd2:#000}}b{color:var(--vd2)}", "b{color:#fff;"),
                (":root{--vd3:#fff}.a{color:red;b:hover{color:red}}:root{--vd3:#eee}b{color:var(--vd3)}", "b{color:#eee;"),
            ] {
                let text = css_text(css);
                assert!(text.contains(soll), "{css}\n{text}");
            }
        });
    }

    /// Kasten je Stylesheet: Klasse `m0`, `m1` …, `@` steht für die Klasse
    fn mit_stylesheet(name: &str, faelle: &[(&str, char)]) {
        let inhalt: Vec<_> = faelle.iter().enumerate().map(|(i, (html, _))| html.replace('@', &format!(".m{i}")).replace('§', "@") + &format!("<i class=m{i}></i>")).collect();
        let stellen: Vec<_> = faelle.iter().map(|&(_, soll)| [(5, 5, soll)]).collect();
        let zeilen: Vec<_> = inhalt.iter().zip(&stellen).map(|(html, s)| ("", html.as_str(), &s[..])).collect();
        kaesten(name, "", &zeilen);
    }

    /// Die Medienliste von `@import` gilt am Bildschirm wie die von `@media`,
    /// auch mit leeren Einträgen.
    #[test]
    fn import_medien() {
        c(import_medien_innen);
    }

    fn import_medien_innen() {
        if im_eigenen_prozess("import_medien") {
            return;
        }
        ressourcen();
        let import = |liste: &str| format!("<style>§import url(\"data:text/css,@{{background:%230f0}}\"){liste};</style>");
        mit_stylesheet("import_medien", &[
            (&import(""), 'g'),
            (&import(" screen"), 'g'),
            (&import(" screen, projection"), 'g'),
            (&import(" screen,"), 'g'),
            (&import(" (min-width:1px),"), 'g'),
            (&import(" , ,screen"), 'g'),
            (&import(" ,"), ' '),
            (&import(" print,"), ' '),
            (&import(" (min-width:9999px),print"), ' '),
            ("<style>§media screen,{@{background:#0f0}}</style>", 'g'),
            ("<style>§media ,{@{background:#f00}}</style>", ' '),
        ]);
    }

    /// Medienabfragen mit unsinnig vielen Klammern gelten nie, der Rest des
    /// Stylesheets schon.
    #[test]
    fn medien_klammern() {
        c(medien_klammern_innen);
    }

    fn medien_klammern_innen() {
        if im_eigenen_prozess("medien_klammern") {
            return;
        }
        ressourcen();
        let tief = |auf: &str, zu: &str| format!("{}x{}", auf.repeat(20_000), zu.repeat(20_000));
        let media = |liste: &str| format!("<style>§media {liste}{{@{{background:#f00}}}}@{{background:#0f0}}</style>");
        let import = |liste: &str| format!("<style>§import url(\"data:text/css,@{{background:%23f00 !important}}\") {liste};@{{background:#0f0}}</style>");
        mit_stylesheet("medien_klammern", &[
            (&media(&tief("(", ")")), 'g'),
            (&media(&format!("screen and (f({}))", tief("(", ")"))), 'g'),
            (&media(&format!("({})", tief("[", "]"))), 'g'),
            (&media(&format!("({})", tief("not (", ")"))), 'g'),
            (&(media(&format!("print, {}", "((a) and ".repeat(20_000))) + "<style>@{background:#0f0}</style>"), 'g'),
            (&import(&tief("(", ")")), 'g'),
            (&import(&format!("print, {}", tief("not (", ")"))), 'g'),
            (&import(&format!("({})", tief("[", "]"))), 'g'),
            ("<style>§media ((min-width:1px)) and (((not (print)))){@{background:#0f0}}</style>", 'g'),
        ]);
    }

    /// @-Regeln stehen nur da, wo die Vorbereitung sie schreibt; ein „@“ in
    /// Werten, Texten und Selektoren ist ein gewöhnliches Zeichen.
    #[test]
    fn css_at_zeichen() {
        c(|| {
            // zu gross für die Vorbereitung
            let gross = "a,".repeat(1000) + "b{" + &"&{x:y}".repeat(10_000) + "}";
            for (css, regeln) in [
                (".a\\@b{background:url(x@2.png);content:\"@\"}", ""),
                ("a{b:( } @media screen,{c{d:e}} )}", ""),
                ("a{--at1:( } @media screen,{c{d:e}} );b:var(--at1)}", ""),
                ("a{content:\"x\r} @import url(y) screen,;\"}", "@import url(y) all;"),
                ("a{b:c;}/*x*//**/*/ @media screen,{c{d:e}}", ""),
                ("a{b:u//**/* x }@media print{c{d:e}}/**/", ""),
                ("@import url(y) screen,;\0a{b:c}", "@import url(y) all;"),
                ("\u{1}media screen,{a{b:c}}", ""),
                ("@media (min-width:1px){a{b:c}}\r@media (min-width:2px){\x0ca{b:c}}", "@media (min-width:1px){@media (min-width:2px){"),
                ("@charset \"utf-8\";a{b:c}", "@charset \"utf-8\";"),
                ("@namespace a '';@namespace b url( );@namespace;a{b:c}", ""),
                ("@namespace \"http://a\";@namespace b url(http://b) c;a{b:c}", "@namespace \"http://a\";@namespace b url(http://b);"),
                (&format!("@import url(y) screen,;@media screen,{{a{{b:c}}}}{gross}"), ""),
            ] {
                let text = css_text(css);
                let da: String = text.match_indices('@').map(|(i, _)| &text[i..=i + text[i..].find(['{', ';']).expect("Ende der @-Regel")]).collect();
                assert_eq!(da, regeln, "{}", &css[..css.len().min(200)]);
            }
        });
    }

    /// Dasselbe auf der Seite: „@“ in Namen und Adressen, Text mit
    /// Nullbytes, viele Stylesheets zugleich.
    #[test]
    fn at_zeichen() {
        c(at_zeichen_innen);
    }

    fn at_zeichen_innen() {
        if im_eigenen_prozess("at_zeichen") {
            return;
        }
        ressourcen();
        let link = |text: &str| format!("<link rel=stylesheet href='data:text/css,{text}'>");
        // eines der Bytes als „@“ statt als %40
        let bild = (40..).map(|b| bild_url(b, 20, 0x00_FF00)).find(|u| u.contains("%40")).unwrap().replacen("%40", "§", 1);
        let utf16: String = "@{background:%230f0}".replace("%23", "#").bytes().map(|b| format!("%{b:02X}%00")).collect();
        let tief = format!("§media {}x{}{{i{{background:%23f00 !important}}}}", "(".repeat(20_000), ")".repeat(20_000));
        mit_stylesheet("at_zeichen", &[
            ("<style>.a\\§c{background:#0f0}</style><i class='a§c'></i>", 'g'),
            ("<style>[title='a§c']{background:#0f0}</style><i title='a§c'></i>", 'g'),
            (&format!("<style>.z{{background:url({bild})}}</style><i class=z></i>"), 'g'),
            (&link(&("%FF%FE".to_string() + &utf16.replace("%40%00", "%2E%00%6D%00%33%00"))), 'g'),
            (&(link(&format!("%00{tief}")) + "<style>@{background:#0f0}</style>"), 'g'),
            (&(link(&format!("a{{content:\"%0D}}{tief}\"}}")) + "<style>@{background:#0f0}</style>"), 'g'),
            (&(link(&format!("a{{b:( }} {tief} )}}")) + "<style>@{background:#0f0}</style>"), 'g'),
            (&("<link rel=stylesheet href='data:text/css,a{b:c}'>".repeat(30) + &link(&tief) + "<style>@{background:#0f0}</style>"), 'g'),
        ]);
    }

    /// Kommt „color-scheme“ in einer Seite sehr oft vor, lädt sie trotzdem
    /// schnell.
    #[test]
    fn farbschema_oft() {
        c(farbschema_oft_innen);
    }

    fn farbschema_oft_innen() {
        if im_eigenen_prozess("farbschema_oft") {
            return;
        }
        ressourcen();
        let start = std::time::Instant::now();
        let (r, _) = lauf_mit(&data_url(&format!("<html><body>{}", "color-scheme".repeat(40_000))), 480, 200, 500, true).expect("Bild");
        assert_eq!(r, 0);
        let zeit = start.elapsed().as_millis();
        assert!(zeit < 2000, "{zeit} ms");
    }

    /// Tief verschachtelte Flex-Kästen: jede Ebene wird nur einmal gemessen.
    #[test]
    fn flex_tief() {
        c(flex_tief_innen);
    }

    fn flex_tief_innen() {
        if im_eigenen_prozess("flex_tief") {
            return;
        }
        ressourcen();
        // `flex: 1` untereinander; daneben Reihen, die jede Ebene höher macht
        let spalten = format!("{}<i class=w style='background:#0f0;flex:1'></i>{}", "<p class=s>".repeat(20), "</p>".repeat(20)).replace("p", "section");
        let reihen = (0..14).fold(String::from("<i class=b></i>"), |t, i| format!("<section class=z>{t}<i style='width:4px;height:{}px'></i></section>", 20 + 10 * i));
        let start = std::time::Instant::now();
        let html = format!("<html><head><style>body {{ margin: 0 }} i {{ display: block; width: 40px }} i.w {{ width: auto }} .b {{ background: #00f }} .s {{ display: flex; flex-direction: column; flex: 1 }} .z {{ display: flex }} div {{ position: absolute; top: 0; width: 200px; height: 160px; display: flex; flex-direction: column }}</style></head><body><div>{spalten}</div><div style='left:240px;display:block'>{reihen}</div></body></html>");
        let (r, bild) = lauf_mit(&data_url(&html), 480, 240, 500, true).expect("Bild");
        let zeit = start.elapsed().as_millis();
        assert_eq!(r, 0);
        zeigen(&bild, "flex_tief");
        let farbe = |x: usize, y: usize| bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF;
        assert_eq!((farbe(100, 5), farbe(100, 155), farbe(100, 165)), (0x00_FF00, 0x00_FF00, 0xFF_FFFF), "Spalten füllen die Höhe");
        assert_eq!((farbe(260, 5), farbe(260, 145), farbe(260, 155)), (0x00_00FF, 0x00_00FF, 0xFF_FFFF), "gestreckt bis zur höchsten Reihe");
        assert!(zeit < 4000, "{zeit} ms");
    }

    /// Die letzte Angabe eines style-Attributs gilt bei jeder Länge (bei 65 und
    /// 129 Zeichen fehlte sie).
    #[test]
    fn stil_laengen() {
        c(stil_laengen_innen);
    }

    fn stil_laengen_innen() {
        if im_eigenen_prozess("stil_laengen") {
            return;
        }
        ressourcen();
        let mut seite = String::from("<html><head><style>body { margin: 0 } b { position: absolute; width: 4px; height: 10px }</style></head><body>");
        for n in 60..140 {
            let stil = format!("left:{}px;x-", (n - 60) * 5);
            seite.push_str(&format!("<b style='{stil}{}:b;background:#f00'></b>", "a".repeat(n - stil.len() - 18)));
        }
        seite.push_str("</body></html>");
        let (r, bild) = lauf_mit(&data_url(&seite), 480, 100, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "stil_laengen");
        let farbe = |x: usize, y: usize| bild.px[(40 + y) * bild.breite + x] & 0xFF_FFFF;
        let fehlt: Vec<usize> = (60..140).filter(|n| farbe((n - 60) * 5 + 2, 5) != 0xFF_0000).collect();
        assert!(fehlt.is_empty(), "letzte Angabe fehlt bei {fehlt:?} Zeichen");
    }

    /// Regeln in `@layer` und einem erfüllten `@supports` gelten, auch die in
    /// einem `@media` darin.
    #[test]
    fn schichten() {
        c(schichten_innen);
    }

    fn schichten_innen() {
        if im_eigenen_prozess("schichten") {
            return;
        }
        ressourcen();
        farbzeilen(
            "schichten",
            "@layer grund, teile; @layer grund { @media (min-width: 10px) { .a { background: #003300; color: #ffffff } } } @layer teile { .b { background: #330000 } :root { --c: #000033 } }
@supports (display: grid) { .c { background: var(--c); color: #ffffff } } @supports not (display: grid) { .c { background: #ffff00 } }",
            "<div class=a>Schicht</div><div class='a b'>Schicht</div><div class=c>Bedingung</div>",
            &[0x003300, 0x330000, 0x000033],
        );
    }

    /// Ein Verlauf füllt mit seiner ersten Farbe, sonst stünde helle Schrift
    /// auf Weiss; Schrift aus einem Verlauf bleibt lesbar.
    #[test]
    fn verlauf() {
        c(verlauf_innen);
    }

    fn verlauf_innen() {
        if im_eigenen_prozess("verlauf") {
            return;
        }
        ressourcen();
        farbzeilen(
            "verlauf",
            ".a { background: linear-gradient(90deg, #0f172a, #1e3a8a); color: #ffffff } .b { background-image: linear-gradient(to right, rgb(120 0 0), #300); color: #ffffff }
.c { background: linear-gradient(90deg, #ff0000, #0000ff); -webkit-background-clip: text; color: transparent }
.d { background: linear-gradient(rgba(0,0,0,.5), rgba(0,0,0,.5)), #440044; color: #ffffff } .e { background-image: linear-gradient(#ff0000, #ff0000) }",
            "<div class=a>Verlauf</div><div class=b>Verlauf</div><div class=c>Verlauf</div><div class=d>Lagen</div><div class=e>Strich</div>",
            &[0x0F172A, 0x780000, 0xFFFFFF, 0x440044, 0xFFFFFF],
        );
    }

    /// Seite mit Zeilen zu 40 Punkten: Grundfarbe je Zeile, Schrift lesbar.
    fn farbzeilen(name: &str, stil: &str, inhalt: &str, soll: &[u32]) {
        let html = format!("<html><head><style>{stil} body {{ margin: 0; font-size: 20px }} div {{ height: 40px }}</style></head><body>{inhalt}</body></html>");
        let (r, bild) = lauf_mit(&data_url(&html), 480, 40 + soll.len() as i32 * 40, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        for (i, &soll) in soll.iter().enumerate() {
            let (farbe, text) = grund_und_kontrast(&bild, 42 + i * 40..78 + i * 40);
            assert_eq!(farbe & 0xFF_FFFF, soll, "Zeile {i}: {farbe:06x}");
            assert!(text > 7.0, "Zeile {i}: Kontrast {text}");
        }
    }

    /// Ein Wort, breiter als seine Zeile (lange Adressen), geht darunter
    /// weiter, statt über den Rand zu laufen.
    #[test]
    fn langes_wort() {
        c(langes_wort_innen);
    }

    fn langes_wort_innen() {
        if im_eigenen_prozess("langes_wort") {
            return;
        }
        ressourcen();
        let wort = "https://ein.test/langer/Pfad/".repeat(4);
        let html = format!("<html><body style='margin:0;font-size:16px'><p style='width:200px;margin:0'>Siehe {wort} dort</p><p style='width:200px;margin:0'><a href='/'>{wort}</a></p></body></html>");
        let (r, bild) = lauf_mit(&data_url(&html), 480, 360, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "langes_wort");
        let dunkel = |x: std::ops::Range<usize>| (42..360).flat_map(|y| x.clone().map(move |x| (x, y))).filter(|&(x, y)| bild.px[y * bild.breite + x] >> 8 & 0xFF < 128).count();
        assert_eq!(dunkel(202..470), 0, "nichts über den Rand");
        assert!(dunkel(0..202) > 1500, "alles da: {}", dunkel(0..202));
    }

    /// Was der Server in `<template shadowrootmode>` schon ausgefüllt hat,
    /// gehört zur Seite; gewöhnliche Vorlagen bleiben unsichtbar.
    #[test]
    fn ausgefuellte_vorlagen() {
        c(ausgefuellte_vorlagen_innen);
    }

    fn ausgefuellte_vorlagen_innen() {
        if im_eigenen_prozess("ausgefuellte_vorlagen") {
            return;
        }
        ressourcen();
        gleiche_zeilen("ausgefuellte_vorlagen", "", &[("<x-wetter><template shadowrootmode=open><p>Sonne</p></template></x-wetter><template>Muster</template>", "<p>Sonne</p>")]);
    }

    /// Eine Auswahl ist am Pfeil rechts zu erkennen, auch auf dunklen Seiten.
    /// Seiten mit eigenem Pfeil (`appearance: none`) bekommen keinen zweiten.
    #[test]
    fn auswahl_mit_pfeil() {
        je_fall(3, auswahl_mit_pfeil_innen);
    }

    fn auswahl_mit_pfeil_innen() {
        let fall = DESIGN_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("auswahl_mit_pfeil", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        let (name, stil) = [("auswahl_mit_pfeil", ""), ("auswahl_mit_pfeil_dunkel", ":root { color-scheme: dark }"), ("auswahl_eigen", "select { -webkit-appearance: none }")][fall];
        let html = format!("<html><head><style>{stil} body {{ margin: 0 }} select {{ width: 200px; height: 40px; margin: 0; font-size: 16px }}</style></head><body><select><option>Bern<option>Basel</select></body></html>");
        let (r, bild) = lauf_mit(&data_url(&html), 480, 200, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        let grund = bild.px[50 * bild.breite + 120];
        let pfeil = (50..72).flat_map(|y| (175..196).map(move |x| (x, y))).filter(|&(x, y)| bild.px[y * bild.breite + x] != grund).count();
        assert!(if fall == 2 { pfeil == 0 } else { (20..200).contains(&pfeil) }, "{name}: {pfeil}");
    }

    /// Leere Felder zeigen ihren `placeholder`, bis etwas darin steht.
    #[test]
    fn platzhalter() {
        c(platzhalter_innen);
    }

    fn platzhalter_innen() {
        if im_eigenen_prozess("platzhalter") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0 } input, textarea { display: block; box-sizing: border-box; width: 480px; height: 40px; margin: 0; border: 0; padding: 4px; font-size: 20px; overflow: hidden }
.a::placeholder, .b .c::-webkit-input-placeholder { color: transparent; font-size: 30px } .d::placeholder { opacity: 0 } .a::placeholder { color: #f00 } .e, .e::placeholder { color: transparent } .e { color: #000 }</style></head>
<body><input class=a placeholder='Wonach suchst du?'><textarea placeholder='Nachricht schreiben'></textarea><input type=password placeholder='Passwort'><input placeholder='Wonach suchst du?'><input value='x' placeholder='Vorname'><input value='x'><div class=b><input class=c placeholder='Versteckt'></div><input class=d placeholder='Versteckt'><input><input class=e placeholder='Sichtbar'></body></html>";
        assert!(c_umgebung("NS_TEST_EINGABE", "600:200:180;900:T:x;1200:200:300"));
        let (r, bild) = lauf_mit(&data_url(html), 480, 460, 2000, true).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, "platzhalter");
        for i in 0..3 {
            let (farbe, text) = grund_und_kontrast(&bild, 42 + i * 40..78 + i * 40);
            assert!(farbe & 0xFF_FFFF == 0xFF_FFFF && (4.5..12.0).contains(&text), "Feld {i}: Kontrast {text}");
        }
        // hineingeschrieben (3), von Anfang an gefüllt (4), ohne (5): gleich
        // bis auf die Schreibmarke
        let feld = |i: usize| bild.px[(42 + i * 40) * bild.breite..(78 + i * 40) * bild.breite].iter().enumerate().filter(|(n, _)| n % bild.breite > 24).map(|x| *x.1).collect::<Vec<_>>();
        assert!(feld(3) == feld(5), "nach dem Schreiben bleibt nichts stehen");
        assert!(feld(4) == feld(5), "gefülltes Feld ohne Platzhalter");
        // Manche Seite versteckt den Platzhalter und legt eigenen Text darüber
        assert!(feld(6) == feld(8) && feld(7) == feld(8), "`::placeholder` durchsichtig");
        assert!(feld(9) != feld(8), "in einer Liste mit anderen: wie bisher");
    }

    /// Je zwei Zeilen zu 40 Punkten, die gleich aussehen müssen.
    fn gleiche_zeilen(name: &str, stil: &str, paare: &[(&str, &str)]) -> Bild {
        let mut seite = format!("<html><head><style>body {{ margin: 0; font-size: 15px; line-height: 18px }} .z {{ height: 40px; overflow: hidden }} p {{ margin: 0 }} i, b {{ font-style: normal; font-weight: normal }} .k {{ display: inline-block; width: 30px; height: 12px; background: #0a0 }} {stil}</style></head><body>");
        for (a, b) in paare {
            seite.push_str(&format!("<div class=z>{a}</div><div class=z>{b}</div>"));
        }
        seite.push_str("</body></html>");
        let seite = seite.replace("@b", &bild_url(40, 20, 0x00_00FF));
        let (r, bild) = lauf_mit(&data_url(&seite), 480, 40 + paare.len() as i32 * 80, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        let b = bild.breite;
        let zeile = |i: usize| &bild.px[(40 + i * 40) * b..(80 + i * 40) * b];
        let falsch: Vec<&str> = (0..paare.len()).filter(|&i| zeile(2 * i) != zeile(2 * i + 1)).map(|i| paare[i].0).collect();
        assert!(falsch.is_empty(), "{name}:\n{}", falsch.join("\n"));
        bild
    }

    /// Leerzeichen zwischen zwei Teilen einer Zeile bleiben, auch wenn das
    /// zweite damit beginnt oder das erste ein Bild oder Kasten ist.
    #[test]
    fn leerzeichen() {
        c(leerzeichen_innen);
    }

    fn leerzeichen_innen() {
        if im_eigenen_prozess("leerzeichen") {
            return;
        }
        ressourcen();
        gleiche_zeilen(
            "leerzeichen",
            ".f { display: inline-flex; width: 30px; height: 12px; background: #00a }",
            &[
                ("<a>Titel</a><i> (x)</i>", "Titel (x)"),
                ("Titel<i><b> x</b></i>", "Titel x"),
                ("<b>Titel </b> <i> x</i>", "Titel x"),
                ("<i class=k></i> <i class=k></i>", "<i class=k></i>&nbsp;<i class=k></i>"),
                ("<i class=k></i><i> x</i>", "<i class=k></i>&nbsp;x"),
                ("<i class=f></i> x", "<i class=f></i>&nbsp;x"),
                ("<img src=\"@b\" width=30> <img src=\"@b\" width=30> x", "<img src=\"@b\" width=30>&nbsp;<img src=\"@b\" width=30>&nbsp;x"),
                (" <i> x</i>", "x"),
                ("a<br> <i> x</i>", "a<br>x"),
                ("<p style='display:inline-block;background:#ff0'><i class=k></i> <i class=k></i> x</p>", "<p style='display:inline-block;background:#ff0'><i class=k></i>&nbsp;<i class=k></i>&nbsp;x</p>"),
            ],
        );
    }

    /// Text aus `::before` und `::after`.
    #[test]
    fn vor_und_nachtext() {
        c(vor_und_nachtext_innen);
    }

    fn vor_und_nachtext_innen() {
        if im_eigenen_prozess("vor_und_nachtext") {
            return;
        }
        ressourcen();
        gleiche_zeilen(
            "vor_und_nachtext",
            ".n::before { content: url(/a/b.png) } .a::before { content: \"Vor \" } .b:after { content: \" \\2192\" } .c::after { content: \" (\" attr(title) \")\" }
.d::before { content: \"A\"; color: red; margin-right: 6px } .a.e::before { content: none } .f::before { content: \"Neu\"; background: #ff0; padding: 0 4px }
.g { position: relative; padding-left: 20px } .g::before { content: \"•\"; position: absolute; left: 0; top: 0 } .h::before { content: \"A\"; display: block }
.i::before { counter-increment: x; content: counter(x) \". \" } .j::after { content: \"\"; display: inline-block; width: 30px; height: 12px; background: #0a0 }
.l::before { content: \"A\" / \"Alt\"; float: right } .m::before { content: \"\\e916\" }",
            &[
                ("<i class=a>x</i>", "Vor x"),
                ("<a class=b>x</a> y", "x → y"),
                ("<p class=a>x</p>", "Vor x"),
                ("<p class=b>x</p>", "x →"),
                ("<p class=a><i>x</i></p>", "Vor x"),
                ("<p class=a style='display:flex'>x</p>", "<p style='display:flex'><i>Vor</i><i>x</i></p>"),
                ("<p class=b style='display:flex'><i>x</i></p>", "<p style='display:flex'><i>x</i><i>→</i></p>"),
                ("<table cellpadding=0><tr><td class=a>x</table>", "<table cellpadding=0><tr><td>Vor x</table>"),
                ("<i class=c title=lang>k</i>", "k (lang)"),
                ("<i class=d>x</i>", "<i style='color:red;margin-right:6px'>A</i>x"),
                ("<i class='a e'>x</i>", "x"),
                ("<i class=f></i>x", "<i style='background:#ff0;padding:0 4px'>Neu</i>x"),
                ("<p class=g>x</p>", "<p style='position:relative;padding-left:20px'><i style='position:absolute;left:0;top:0'>•</i>x</p>"),
                ("<p class=h>x</p>", "A<br>x"),
                ("<i class=i>x</i>", "x"),
                ("<i class=j>x</i>", "x<i class=k></i>"),
                ("<p class=l>x</p>", "<i style='float:right'>A</i>x"),
                ("<i class=m>x</i>", "x"),
                ("<q>x</q>", "“x”"),
            ],
        );
    }

    /// Zeichen, die den Schriften fehlen, Trennstellen und Symbolschriften.
    #[test]
    fn besondere_zeichen() {
        c(besondere_zeichen_innen);
    }

    fn besondere_zeichen_innen() {
        if im_eigenen_prozess("besondere_zeichen") {
            return;
        }
        ressourcen();
        let bild = gleiche_zeilen(
            "besondere_zeichen",
            ".s { width: 62px; background: #ff0 } .o { font-family: 'Material Symbols Outlined', sans-serif }",
            &[
                ("12′ 30″ 1⁄2", "12' 30\" 1/2"),
                ("▶ ◀ ▸ ● ▪", "› ‹ › • •"),
                ("✓ ✔ ✕ ✖", "√ √ × ×"),
                ("ⓘ ① ▷ ⟩ ➡ ⋮", "i 1 › › → …"),
                // Zierzeichen, die den Schriften fehlen: weg statt als Kästchen
                ("❄Wintersale ❄ jetzt♥", "Wintersale&nbsp; jetzt"),
                ("a\u{E916}b\u{FE0F}c", "abc"),
                ("<p class=s>darge&shy;stellt</p>", "<p class=s>darge-<br>stellt</p>"),
                ("<p class=s>a darge&shy;stellt</p>", "<p class=s>a darge-<br>stellt</p>"),
                ("<p style='width:200px'>darge&shy;stellt</p>", "dargestellt"),
                ("<i class=o>arrow_left</i>x", "x"),
                ("<p style='font-size:20px'>★★★</p>", "<p style='font-size:20px'>★★★</p>"),
                ("<p style='font-size:20px'>☆☆☆</p>", "<p style='font-size:20px'>☆☆☆</p>"),
                // ein Wort bricht nicht um, wo der Quelltext &…; schreibt
                ("<p style='width:44px'>Gem&uuml;sesuppe</p>", "<p style='width:44px'>Gemüsesuppe</p>"),
                ("<p style='width:44px'>A &lt;Gem&uuml;se&gt;</p>", "<p style='width:44px'>A<br>&lt;Gemüse&gt;</p>"),
                // fremde Schriften: für jedes Zeichen dasselbe leere Kästchen
                ("<p style='font-size:20px'>日本語</p>", "<p style='font-size:20px'>中国人</p>"),
                // drei Striche statt eines Kästchens
                ("<p style='font-size:20px'>≡ Menü</p>", "<p style='font-size:20px'>☰ Menü</p>"),
            ],
        );
        let striche = (0..40).filter(|v| bild.px[(40 + 30 * 40 + v) * bild.breite + 10] & 0xFF < 128).count();
        assert!((3..=9).contains(&striche), "Menü: {striche}");
        let dunkel = |i: usize| bild.px[(40 + i * 40) * bild.breite..(80 + i * 40) * bild.breite].iter().filter(|&&p| p & 0xFF < 128).count();
        let (voll, leer) = (dunkel(20), dunkel(22));
        assert!(voll > 150 && voll < 700 && leer > 40 && voll > leer + 40, "Sterne: {voll} voll, {leer} leer");
    }

    /// Ein Symbol aus `mask-image` ist kein schwarzes Quadrat, und runde Ecken
    /// mit durchsichtigem Rand haben keinen schwarzen Bogen.
    #[test]
    fn masken_und_durchsichtiger_rand() {
        c(masken_und_durchsichtiger_rand_innen);
    }

    fn masken_und_durchsichtiger_rand_innen() {
        if im_eigenen_prozess("masken_und_durchsichtiger_rand") {
            return;
        }
        ressourcen();
        gleiche_zeilen(
            "masken_und_durchsichtiger_rand",
            ":root { --bild: url(data:image/svg+xml,x) } .m1 { mask-image: url(x.svg) } .k.m2 { background: #000 } .m2 { -webkit-mask: var(--bild) no-repeat } .m3 { mask-image: linear-gradient(#000, transparent) }
.e { height: 20px; border-radius: 9px; background: #9f9; border: 3px solid transparent }",
            &[
                ("<i class='k m1'></i>x", "<i class=k style='background:none'></i>x"),
                ("<i class='k m2'></i>x", "<i class=k style='background:none'></i>x"),
                ("<i class='k m3'></i>x", "<i class=k></i>x"),
                ("<p class=e></p>", "<p class=e style='border-color:#9f9'></p>"),
                ("<p class=e style='border-color:rgba(0,0,0,.2)'></p>", "<p class=e style='border-color:#7acc7a'></p>"),
            ],
        );
    }

    /// Regeln in Regeln, @media in @media, `:is()`, Listen mit Unbekanntem.
    #[test]
    fn verschachtelte_regeln() {
        c(verschachtelte_regeln_innen);
    }

    fn verschachtelte_regeln_innen() {
        if im_eigenen_prozess("verschachtelte_regeln") {
            return;
        }
        ressourcen();
        const ROT: &str = "<i style='color:red'>x</i>";
        gleiche_zeilen(
            "verschachtelte_regeln",
            ".a { color: #00f; & i { color: red } &.fett { font-weight: bold } .y & { text-decoration: underline } > u { color: #090; text-decoration: none } font-size: 20px }
@media (min-width: 10px) { .b { color: #00f } @media (max-width: 10px) { .b { color: #090 } } @media screen and (min-width: 20px) { .b { color: red } } .c { color: red } }
.d { color: #00f; @media (min-width: 10px), print { color: red; u { color: #090; text-decoration: none } } @media print { color: #090 } }
.e:is(.f, .g) > i { color: red } :where(.h, .i) i { color: red } .j:is(i) { color: red } .z .k, .z .l { &:is(u, i) { color: red } }
.m:focus-visible, .m { color: red } i:not(.n, .o).p { color: red } .q\\:r { color: red } .s { --t: { a: b }; color: red }
@container kasten (min-width: 200px) { .t { color: red } } @container (inline-size < 100px) { .t { color: #00f } }
@media (min-width: calc(1px + 1em)) { .u { color: red } } @supports not (anchor-name: --a) { .v { color: red } } @font-face { font-family: x; src: url(x) } .w { color: red }
@media not all and (min-width: 9999px) { @media (width >= 10px) { .x { color: red } } }",
            &[
                ("<i class=a><i>x</i></i>", "<i style='color:red;font-size:20px'>x</i>"),
                ("<i class='a fett'>x</i>", "<i style='color:#00f;font-size:20px;font-weight:bold'>x</i>"),
                ("<p class=y><i class='a'>x</i></p>", "<i style='color:#00f;font-size:20px;text-decoration:underline'>x</i>"),
                ("<i class=a><u>x</u></i>", "<i style='color:#090;font-size:20px'>x</i>"),
                ("<i class=b>x</i>", ROT),
                ("<i class=c>x</i>", ROT),
                ("<i class=d>x</i>", ROT),
                ("<i class=d><u>x</u></i>", "<i style='color:#090'>x</i>"),
                ("<p class='e g'><i>x</i></p>", ROT),
                ("<p class=i><i>x</i></p>", ROT),
                ("<i class=j>x</i>", ROT),
                ("<p class=z><i class=l>x</i></p>", ROT),
                ("<i class=m>x</i>", ROT),
                ("<i class=p>x</i>", ROT),
                ("<i class='p o'>x</i>", "x"),
                ("<i class='q:r'>x</i>", ROT),
                ("<i class=s>x</i>", ROT),
                ("<i class=t>x</i>", ROT),
                ("<i class=u>x</i>", ROT),
                ("<i class=v>x</i>", ROT),
                ("<i class=w>x</i>", ROT),
                ("<i class=x>x</i>", ROT),
            ],
        );
    }

    /// `text-overflow: ellipsis`: was nicht passt, endet mit „…“.
    #[test]
    fn auslassungspunkte() {
        c(auslassungspunkte_innen);
    }

    fn auslassungspunkte_innen() {
        if im_eigenen_prozess("auslassungspunkte") {
            return;
        }
        ressourcen();
        gleiche_zeilen(
            "auslassungspunkte",
            ".e { width: 100px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis } .o { width: 100px; white-space: nowrap; overflow: hidden }",
            &[
                ("<p class=e>Kurz</p>", "Kurz"),
                ("<p class=e>mmmmmmmmmmmmmmmmmmmm</p>", "mmmmmm…"),
                ("<p class=e><a>mmmmmmmmmmmmmmmmmmmm</a></p>", "mmmmmm…"),
                ("<p class=e><i>mmm</i> <i>mmmmmmmmmmmmmmmmmmmm</i> <i>m</i></p>", "mmm mmm…"),
                ("<p style='display:flex;width:100px'><i class=e style='flex:1;width:auto;min-width:0'>mmmmmmmmmmmmmmmmmmmm</i></p>", "mmmmmm…"),
                ("<p class=e style='overflow:visible'>mmmmmmmmmmmmmmmmmmmm</p>", "mmmmmmmmmmmmmmmmmmmm"),
            ],
        );
    }

    /// Reihenfolge von `@layer`: die spätere Schicht schlägt die frühere, was
    /// in keiner steht, schlägt alle.
    #[test]
    fn rang_der_schichten() {
        c(rang_der_schichten_innen);
    }

    fn rang_der_schichten_innen() {
        if im_eigenen_prozess("rang_der_schichten") {
            return;
        }
        ressourcen();
        const ROT: &str = "<i style='color:red'>x</i>";
        gleiche_zeilen(
            "rang_der_schichten",
            "@layer grund, teile; @layer teile { .a { color: red } } @layer grund { #a, p > i.a.a { color: #00f } }
.b { color: red } @layer teile { p > i.b.b { color: #00f } } .c { color: red } @layer teile.innen { #c.c { color: #00f } } @layer teile { #d { color: #00f } }",
            &[("<p><i class=a id=a>x</i></p>", ROT), ("<p><i class=b>x</i></p>", ROT), ("<p><i class=c id=c>x</i></p>", ROT), ("<p><i style='color:red' id=d>x</i></p>", ROT)],
        );
    }

    /// `(width >= 10px)`, `not all and (…)` und `em` in Bedingungen (1 em = 16
    /// Punkte).
    #[test]
    fn medien_vergleiche() {
        c(medien_vergleiche_innen);
    }

    fn medien_vergleiche_innen() {
        if im_eigenen_prozess("medien_vergleiche") {
            return;
        }
        ressourcen();
        let regel = |i: usize, b: &str| format!("@media {b} {{ .m{i} {{ color: red }} }}\n");
        // 480 Punkte Fenster sind bei 90 dpi 512 px
        let ja = ["(width >= 10px)", "(width > 10px) and (width <= 512px)", "not all and (min-width: 9999px)", "(min-width: 30em)", "(width >= 30rem)", "(10px < width <= 512px)", "(min-width: 0)", "(min-width:0) and (max-width:9999px)"];
        let nein = ["(width < 512px)", "(width > 512px)", "not all and (width >= 10px)", "(max-width: 29.9em)", "(max-width: 0)"];
        let stil: String = ja.iter().chain(&nein).enumerate().map(|(i, b)| regel(i, b)).collect();
        let zeilen: Vec<(String, String)> = ja.iter().map(|b| (*b, "<i style='color:red'>x</i>")).chain(nein.iter().map(|b| (*b, "x"))).enumerate().map(|(i, (b, soll))| (format!("<i class=m{i} title='{b}'>x</i>"), soll.into())).collect();
        let paare: Vec<(&str, &str)> = zeilen.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        gleiche_zeilen("medien_vergleiche", &stil, &paare);
    }

    /// `rem` folgt der Schrift an `<html>`, auch unter der kleinsten Schrift.
    #[test]
    fn wurzel_schrift() {
        c(wurzel_schrift_innen);
    }

    fn wurzel_schrift_innen() {
        if im_eigenen_prozess("wurzel_schrift") {
            return;
        }
        ressourcen();
        gleiche_zeilen(
            "wurzel_schrift",
            "html { font-size: 50% } .p { font-size: medium; line-height: 32px }",
            &[
                ("<p class=p style='font-size:2rem'>Wort</p>", "<p class=p>Wort</p>"),
                ("<p class=p style='line-height:4rem'>Wort</p>", "<p class=p>Wort</p>"),
                ("<p class=p style='padding-left:20rem'>Wort</p>", "<p class=p style='padding-left:160px'>Wort</p>"),
            ],
        );
    }

    /// Am Zeilenende: `inline-flex` rückt mit in die nächste Zeile, `nowrap`
    /// bricht auch zwischen Teilen nicht um.
    #[test]
    fn zeilen_am_rand() {
        c(zeilen_am_rand_innen);
    }

    fn zeilen_am_rand_innen() {
        if im_eigenen_prozess("zeilen_am_rand") {
            return;
        }
        ressourcen();
        gleiche_zeilen(
            "zeilen_am_rand",
            ".s { width: 90px } .f { display: inline-flex } .n { width: 60px; white-space: nowrap } .b { display: inline-block }",
            &[
                ("<p class=s>Eine Zeile <i class=f>oder zwei</i></p>", "<p class=s>Eine Zeile <i class=b>oder zwei</i></p>"),
                ("<p class=s>Eine Zeile <i class=f>oder</i> zwei</p>", "<p class=s>Eine Zeile <i class=b>oder</i> zwei</p>"),
                ("<p class=n><a>Eine lange Zeile</a></p>", "Eine lange Zeile"),
                ("<p class=n><i>Eine</i> <i>lange</i> <i class=b>Zeile</i></p>", "Eine lange Zeile"),
                ("<p class=n style='text-align:center'><i>Eine</i> <i>lange</i> Zeile</p>", "Eine lange Zeile"),
                ("<pre style='margin:0;width:60px;font:inherit'><i>Eine</i> <i>lange</i> Zeile\nmehr</pre>", "Eine lange Zeile<br>mehr"),
                ("<p style='display:flex'><i class=n style='width:auto'><i>Eine</i> <i class=b>lange</i></i><i style='width:480px;color:red'>x</i></p>", "<p style='display:flex'>Eine lange<i style='color:red'>x</i></p>"),
            ],
        );
    }

    /// `calc()` mit Prozent und Punkten: genau in den Spalten eines Rasters,
    /// sonst ungefähr (Prozent eines Kastens von 320 Punkten).
    #[test]
    fn calc_gemischt() {
        c(calc_gemischt_innen);
    }

    fn calc_gemischt_innen() {
        if im_eigenen_prozess("calc_gemischt") {
            return;
        }
        ressourcen();
        kaesten("calc_gemischt", ".q { display: grid; grid-template-columns: [a-start] minmax(0, 1fr) [b-start] 8px [c-start] minmax(calc(320px - 16px), calc(100% - (8px * 2))) [c-end] 8px 1fr [a-end] }", &[
            ("' class='q", "<i class='r w' style='grid-column:c'></i>", &[(5, 5, ' '), (10, 5, 'r'), (469, 5, 'r'), (474, 5, ' ')]),
            ("display:grid;grid-template-columns:min(900px, 50% - 40px) 1fr", "<i class='r w'></i><i class='g w'></i>", &[(195, 5, 'r'), (205, 5, 'g')]),
            ("", "<i class=r style='float:left;width:calc(50% - 8px);margin:0 4px'></i><i class=g style='float:left;width:calc((100% - 32px) / 2)'></i>", &[(225, 5, 'r'), (240, 5, 'g'), (450, 5, 'g')]),
            ("", "<i class=r style='width:calc(100% - 20px)'></i>", &[(5, 5, 'r'), (457, 5, 'r'), (463, 5, ' ')]),
            ("display:flex", "<i class='r w' style='flex:0 0 auto;width:calc((100% + 0px) / 1 - 24px)'>Ein langer Text, der hier nicht in eine Zeile passt und darum umbricht, statt den Kasten breiter zu machen</i><i class='g w' style='flex:0 0 calc(5% - 4px)'></i>", &[(453, 5, 'r'), (459, 5, 'g'), (473, 5, 'g'), (478, 5, ' ')]),
            ("", "<i class=r style='position:absolute;left:calc(50% + 100px);width:calc(25% - 40px)'></i><i class=g style='margin-left:calc(50% - 200px);width:calc(100% - 900px);min-width:calc(10% + 2px)'></i>", &[(338, 5, ' '), (343, 5, 'r'), (417, 5, 'r'), (423, 5, ' '), (37, 5, ' '), (43, 5, 'g'), (87, 5, 'g'), (93, 5, ' ')]),
            ("display:flex", "<i class='r w' style='flex:0 0 auto;width:calc((100% + 0px) / var(--n, 1) - 0px);margin-right:-10px'>Ein langer Text, der hier nicht in eine Zeile passt und darum umbricht, statt den Kasten breiter zu machen</i><i class=g></i>", &[(465, 5, 'r'), (475, 5, 'g')]),
            ("", "<table cellspacing=0 cellpadding=0 width=400><tr><td class=r style='width:calc(75% - 8px);height:10px'></td><td class=g></td></table>", &[(295, 5, 'r'), (305, 5, 'g')]),
        ]);
    }

    /// `flex: 0 0 25%`: Das Kind ist genau so breit und schrumpft nicht.
    #[test]
    fn flex_feste_masse() {
        c(flex_feste_masse_innen);
    }

    fn flex_feste_masse_innen() {
        if im_eigenen_prozess("flex_feste_masse") {
            return;
        }
        ressourcen();
        kaesten("flex_feste_masse", "div { display: flex } i.w { width: auto }", &[
            ("", "<i class='r w' style='flex:0 0 100px'></i><i class='g w' style='flex:0 0 25%'></i>", &[(95, 5, 'r'), (105, 5, 'g'), (215, 5, 'g'), (225, 5, ' ')]),
            ("", "<i class='r w' style='flex:1 0 100px'></i><i class=g style='flex:0 0 auto'></i>", &[(435, 5, 'r'), (445, 5, 'g')]),
            ("flex-wrap:wrap", "<i class='r w' style='flex:0 0 50%'></i><i class='g w' style='flex:0 0 50%'></i><i class='b w' style='flex:1 0 100%'></i>", &[(235, 5, 'r'), (245, 5, 'g'), (5, 15, 'b'), (470, 15, 'b')]),
            ("", "<i class='r w' style='flex:0 0 auto'></i><i class='g w' style='flex:3 1'></i><i class='b w' style='flex:1 1 0'></i>", &[(355, 5, 'g'), (365, 5, 'b')]),
            ("width:100px", "<i class=r style='flex:none;width:300px'></i>", &[(295, 5, 'r'), (305, 5, ' ')]),
        ]);
    }

    /// `translate(-50%, …)`: Kästen in der Mitte sitzen dort, frei stehend und
    /// `relative`; eine spätere Regel hebt es auf.
    #[test]
    fn mittig_verschoben() {
        c(|| {
            if im_eigenen_prozess("mittig_verschoben") {
                return;
            }
            ressourcen();
            const AB: &str = "position:absolute;width:40px;height:20px";
            const TW: &str = "transform:translate(var(--tw-translate-x),var(--tw-translate-y)) rotate(var(--tw-rotate)) scaleX(var(--tw-scale-x))";
            let stil = format!("*,::before,::after {{ --tw-translate-x:0; --tw-translate-y:0; --tw-rotate:0; --tw-scale-x:1 }} \
                .m {{ transform: translate(-50%, -50%) }} .n {{ transform: none }} .x {{ transform: translateX(-50%) }} .y {{ transform: translateY(-50%) rotate(0deg) }} p {{ margin: 0 }} \
                .tx {{ --tw-translate-x:-50% }} .tx,.tz {{ {TW} }} .ty,.tz {{ {TW} }} .ty {{ --tw-translate-y:-50% }} .t0 {{ --tw-translate-y:0px;{TW} }} .tn {{ transform:none }} \
                .vx {{ --tw-translate-x:calc(calc(1/2 * 100%) * -1); translate:var(--tw-translate-x) var(--tw-translate-y) }} .vy {{ --tw-translate-y:calc(calc(1/2 * 100%) * -1); translate:var(--tw-translate-x) var(--tw-translate-y) }} \
                .f {{ background: #0f0 fixed }} .q {{ --m:20px; margin:0 var(--m); position:relative; left:50%; height:20px; transform:translateX(calc(-50% - var(--m))) }}");
            kaesten("mittig_verschoben", &stil, &[
                // Mit einem Rest: 20 Punkte Rand links und rechts
                ("height:40px", "<p class='g q'></p>", &[(22, 10, 'g'), (457, 10, 'g'), (17, 10, ' '), (463, 10, ' ')]),
                // Tailwind: jede Richtung in einer eigenen Klasse
                ("height:40px", &format!("<p class='g tx ty' style='{AB};left:50%;top:50%'></p>"), &[(222, 12, 'g'), (258, 28, 'g'), (218, 20, ' '), (262, 20, ' '), (240, 8, ' '), (240, 32, ' ')]),
                ("height:40px", &format!("<p class='g vx vy' style='{AB};left:50%;top:50%'></p>"), &[(222, 12, 'g'), (258, 28, 'g'), (218, 20, ' '), (262, 20, ' '), (240, 8, ' '), (240, 32, ' ')]),
                ("height:40px", &format!("<p class='g ty' style='{AB};left:0;top:50%'></p>"), &[(2, 12, 'g'), (38, 28, 'g'), (20, 8, ' '), (20, 32, ' ')]),
                ("height:40px", &format!("<p class='g tx ty t0' style='{AB};left:50%;top:0'></p>"), &[(222, 2, 'g'), (258, 18, 'g'), (218, 10, ' '), (240, 22, ' ')]),
                ("height:40px", &format!("<p class='g tx ty tn' style='{AB};left:0;top:0'></p>"), &[(2, 2, 'g'), (38, 18, 'g'), (20, 22, ' ')]),
                ("height:40px", &format!("<p class=f style='{AB};left:0;top:10px'></p>"), &[(2, 12, 'g'), (38, 28, 'g'), (20, 8, ' ')]),
                ("height:40px", &format!("<p class='g m' style='{AB};left:50%;top:50%'></p>"), &[(222, 12, 'g'), (258, 28, 'g'), (218, 20, ' '), (262, 20, ' '), (240, 8, ' '), (240, 32, ' ')]),
                ("height:40px", &format!("<p class='g x' style='{AB};left:50%'></p>"), &[(222, 2, 'g'), (262, 10, ' '), (240, 18, 'g')]),
                ("height:40px", &format!("<p class='g y' style='{AB};left:0;top:50%;padding:0 10px'></p>"), &[(2, 12, 'g'), (58, 28, 'g'), (5, 8, ' '), (5, 32, ' ')]),
                ("height:40px", &format!("<p class='g m n' style='{AB};left:50%;top:50%'></p>"), &[(242, 22, 'g'), (278, 38, 'g'), (238, 25, ' ')]),
                ("height:40px", "<p class='g x' style='position:relative;left:50%;width:100px;height:20px'></p>", &[(192, 10, 'g'), (288, 10, 'g'), (188, 10, ' '), (292, 10, ' ')]),
            ]);
        });
    }

    /// Was erst ein Skript aufdecken würde, steht ohne JavaScript gleich da.
    #[test]
    fn platzhalter_ohne_js() {
        c(|| {
            if im_eigenen_prozess("platzhalter_ohne_js") {
                return;
            }
            ressourcen();
            let zeilen: String = [
                "<p class='x skeleton-active'><b></b></p>",
                "<p class='is-loading'><b></b></p>",
                "<b v-cloak></b>",
                "<b style='visibility: hidden'></b>",
                "<b style='visibility:hidden;'></b>",
                // Anderes bleibt, wie es ist
                "<b style='visibility:hidden;position:absolute'></b>",
            ]
            .iter()
            .enumerate()
            .map(|(i, f)| format!("<div style='position:absolute;top:{}px'>{f}</div>", i * 20))
            .collect();
            let seite = format!("<html><head><style>body, p {{ margin: 0 }} b {{ display: block; width: 40px; height: 10px; background: #0f0 }} .skeleton-active b, .is-loading b, [v-cloak] {{ display: none }} .invisible {{ visibility: hidden }}</style></head><body class=invisible>{zeilen}</body></html>");
            let (r, bild) = lauf_mit(&data_url(&seite), 480, 200, 1500, false).expect("Bild");
            assert_eq!(r, 0);
            let da: Vec<bool> = (0..6).map(|i| bild.px[(45 + i * 20) * bild.breite + 5] & 0xFF_FFFF == 0x00_FF00).collect();
            assert_eq!(da, [true, true, true, true, true, false]);
        });
    }

    /// K260: Bei „load“ steht die Seite, Masse sind keine Nullen mehr.
    #[test]
    fn load_nach_dem_layout() {
        c(|| {
            if im_eigenen_prozess("load_nach_dem_layout") {
                return;
            }
            ressourcen();
            let seite = "<style>body{margin:0}#a{width:200px;height:20px}#b{height:20px;background:#0f0}</style><div id=a></div><div id=b></div>\
                         <script>addEventListener('load',function(){var a=document.getElementById('a');document.getElementById('b').style.width=a.offsetWidth/2+a.getBoundingClientRect().height+'px'})</script>";
            let (r, bild) = lauf_mit(&data_url(seite), 480, 200, 1500, true).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "load_nach_dem_layout");
            let gruen = (0..480).filter(|&x| bild.px[(40 + 25) * bild.breite + x] & 0xff_ffff == 0x00_ff00).count();
            assert_eq!(gruen, 120, "die Breite aus dem Layout");
        });
    }

    /// K261: Schrift sitzt in hohen Zeilen in der Mitte und wird in engen
    /// oben nicht abgeschnitten.
    #[test]
    fn schrift_mitten_in_der_zeile() {
        c(|| {
            if im_eigenen_prozess("schrift_mitten_in_der_zeile") {
                return;
            }
            ressourcen();
            let seite = "<style>body{margin:0;background:#fff;color:#000}p{margin:0;font-size:16px;overflow:hidden}</style>\
                         <p style='line-height:60px'>HHH<p style='line-height:20px'>HHH<p style='font-size:32px;line-height:1'>HHH";
            let (r, bild) = lauf_mit(&data_url(seite), 480, 200, 600, false).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "schrift_mitten_in_der_zeile");
            // Zeilen mit Schrift von `ab` bis vor `bis` (Punkte der Seite)
            let schrift = |ab: usize, bis: usize| {
                let y: Vec<usize> = (ab..bis).filter(|y| (0..30).any(|x| bild.px[(40 + y) * bild.breite + x] & 0xff < 0x60)).collect();
                (y[0] - ab, y[y.len() - 1] + 1 - ab)
            };
            let (oben, unten) = schrift(0, 60);
            assert!((58..=62).contains(&(oben + unten)), "60 hoch: {oben} bis {unten}");
            let (oben, unten) = schrift(60, 80);
            assert!((18..=22).contains(&(oben + unten)), "20 hoch: {oben} bis {unten}");
            let (oben, unten) = schrift(80, 110);
            assert!((24..=29).contains(&unten), "eng: {oben} bis {unten}");
        });
    }

    /// K266: Eine Farbe aus einer eigenen Eigenschaft gilt so, wie sie der
    /// nächste Vorfahr setzt.
    #[test]
    fn farbe_am_ort() {
        c(|| {
            if im_eigenen_prozess("farbe_am_ort") {
                return;
            }
            ressourcen();
            const P: &str = "height:40px;";
            const X: &str = "<b class=x></b>";
            let in_dk = format!("<section class=dk><p>{X}</p></section>");
            let innen = format!("<section class=dk><p><span class=hl>{X}</span></p></section>");
            let gruppe = format!("<section class=zwei>{X}</section>");
            let hoch = "<i class=g style='grid-area:1/1'></i><i class=b style='grid-area:2/1'></i><p class=r style='grid-row:1/3;grid-column:2;width:40px;height:40px'></p>".to_string();
            kaesten(
                "farbe_am_ort",
                "p{margin:0}span{display:block}:root{--h:#00f;--gruen:rgb(0 255 0)}.x{background:var(--f,#00f)}.y{background-color:var(--h)}.z{color:var(--h)}.z b{background:currentColor}.dk{--f:var(--gruen);--h:#0f0}.hl{--f:red;--f:#f00}.eins,.zwei{--f:#0f0}",
                &[
                    (P, X, &[(5, 5, 'b')]),
                    (P, &in_dk, &[(5, 5, 'g')]),
                    (P, &innen, &[(5, 5, 'r')]),
                    (P, &gruppe, &[(5, 5, 'g')]),
                    (P, "<b class=y></b>", &[(5, 5, 'b')]),
                    (P, "<section class=dk><b class=y></b></section>", &[(5, 5, 'g')]),
                    (P, "<section class=z><b></b></section>", &[(5, 5, 'b')]),
                    (P, "<section class=dk><section class=z><b></b></section></section>", &[(5, 5, 'g')]),
                    (P, "<b class=dk style='background:var(--h)'></b>", &[(5, 5, 'g')]),
                    (P, "<b style='background:rgb(from var(--h) r g b)'></b>", &[(5, 5, 'b')]),
                    (P, "<b style='background:rgb(from rgb(0,255,0) r g b / 100%)'></b>", &[(5, 5, 'g')]),
                    (P, "<b style='background:rgb(from #0f0 r g b / 0)'></b>", &[(5, 5, ' ')]),
                    // Zeilen von hinten gezählt: das Rote liegt unter beiden
                    ("height:40px;display:grid", "<p class=r style='grid-row:1/-1;grid-column:1;height:40px'></p><b class=g style='grid-row:1;grid-column:1;width:50px'></b><b class=b style='grid-row:2;grid-column:1;width:50px'></b>", &[(5, 5, 'g'), (5, 25, 'b'), (60, 5, 'r'), (60, 35, 'r')]),
                    // Was über zwei Zeilen reicht: gleich verteilt oder nach `fr`
                    ("height:40px;display:grid;grid-template-columns:auto 40px", &hoch, &[(5, 5, 'g'), (5, 15, ' '), (5, 25, 'b'), (5, 35, ' '), (460, 5, 'r'), (460, 35, 'r')]),
                    ("height:40px;display:grid;grid-template-columns:auto 40px;grid-template-rows:auto 1fr", &hoch, &[(5, 5, 'g'), (5, 15, 'b'), (5, 25, ' ')]),
                    ("height:40px;display:grid;grid-template-columns:auto 40px;grid-template-rows:minmax(0,1fr) auto", &hoch, &[(5, 5, 'g'), (5, 15, ' '), (5, 35, 'b')]),
                ],
            );
        });
    }

    /// K264: `<source>` und `<track>` haben keinen Inhalt, was nach dem Video
    /// kommt, liegt nicht darin. `poster` ist zu sehen.
    #[test]
    fn nach_dem_video() {
        c(|| {
            if im_eigenen_prozess("nach_dem_video") {
                return;
            }
            ressourcen();
            const P: &str = "height:40px;";
            kaesten(
                "nach_dem_video",
                "video.weg,audio.weg{display:none}.k>i{background:#0f0;width:60px}",
                &[
                    (P, "<video class=weg><source src=x.mp4></video><b class=g></b>", &[(5, 5, 'g')]),
                    (P, "<audio class=weg><source src=x.mp3><track src=y></audio><b class=g></b>", &[(5, 5, 'g')]),
                    (P, "<section class=k><picture><source media='(max-width:1px)' srcset='@b'><img src='@g'></picture><i></i></section>", &[(5, 5, 'g'), (50, 24, 'g')]),
                    (P, "<video poster='@g' style='width:40px;height:20px'><source src=x.mp4>Fehlt</video><i class=b></i>", &[(5, 5, 'g'), (35, 15, 'g'), (60, 5, ' ')]),
                    // K268: ohne Vorschaubild dunkel, die Schrift darauf ist meist weiss
                    (P, "<video style='position:absolute;width:60px;height:30px'><source src=x.mp4></video><i class=b style='position:relative'></i>", &[(5, 5, 'b'), (50, 5, '?'), (50, 25, '?'), (70, 5, ' ')]),
                ],
            );
        });
    }

    /// K269: Eigene Eigenschaften aus Medienabfragen zählen nur, wenn die
    /// Abfrage auf dem Gerät gilt (640 Punkte breit).
    #[test]
    fn eigene_eigenschaften_nach_breite() {
        c(|| {
            if im_eigenen_prozess("eigene_eigenschaften_nach_breite") {
                return;
            }
            let faelle = [
                // nur in einer Abfrage, die nicht gilt: nicht gesetzt
                ("@media (width>=50em){:root{--k1:#f00}}", "--k1", "#0f0"),
                ("@media (min-width:800px){.a{--k2:#f00}}", "--k2", "#0f0"),
                ("@media screen and (max-width: 30rem){:root{--k3:#f00}}", "--k3", "#0f0"),
                ("@media print{:root{--k4:#f00}}", "--k4", "#0f0"),
                ("@media (900px < width){:root{--k5:#f00}}", "--k5", "#0f0"),
                ("@media (min-width:10px) and (min-width:calc(40em + 1px)){:root{--k6:#f00}}", "--k6", "#0f0"),
                (".a{color:red;@media (width>50em){--k7:#f00}}", "--k7", "#0f0"),
                // gilt: geht vor, was davor steht
                (":root{--l1:#f00}@media (min-width:40em){:root{--l1:#0f0}}", "--l1", "#0f0"),
                (":root{--l2:#f00}@media screen and (width<=640px){:root{--l2:#0f0}}", "--l2", "#0f0"),
                (":root{--l3:#f00}@media (30em<=width<60em){:root{--l3:#0f0}}", "--l3", "#0f0"),
                (":root{--l4:#f00}@media print,(max-width:1200px){:root{--l4:#0f0}}", "--l4", "#0f0"),
                // fragt nach anderem: wie bisher, was überall gilt geht vor
                (":root{--m1:#0f0}@media (hover:hover){:root{--m1:#f00}}", "--m1", "#0f0"),
                (":root{--m2:#0f0}@media (min-width:1px) and (orientation:portrait){:root{--m2:#f00}}", "--m2", "#0f0"),
                ("@media (hover:hover){:root{--m3:#0f0}}", "--m3", "#0f0"),
                (":root{--m4:#0f0}@media not all and (width>1px){:root{--m4:#f00}}", "--m4", "#0f0"),
                (":root{--m5:#0f0}@media (device-width:640px){:root{--m5:#f00}}", "--m5", "#0f0"),
            ];
            for (css, name, soll) in faelle {
                let aus = css_text(&format!("{css}b{{color:var({name},#0f0)}}"));
                assert!(aus.contains(&format!("b{{color:{soll}")), "{css}: {aus}");
            }
        });
    }

    /// K271: Reihenfolge, unsichtbar geschrumpft, Kasten ohne Kasten,
    /// Werte aus dem `style`, Schleier, Bezugskasten (galaxus.ch, esphome.io)
    #[test]
    fn reihenfolge_und_schleier() {
        c(|| {
            if im_eigenen_prozess("reihenfolge_und_schleier") {
                return;
            }
            ressourcen();
            const F: &str = "display:flex;height:40px;";
            const P: &str = "height:40px;";
            kaesten(
                "reihenfolge_und_schleier",
                "*::after{margin:0} p{margin:0} u{display:block;width:40px;height:10px} .o1{order:1}.o2{order:2}.m1{order:-1} .weg{position:absolute;inset:0;background:red;transform:scaleY(0)} \
                 .weg2{position:absolute;inset:0;background:red;scale:0} .da{position:absolute;inset:0;background:lime;transform:scale(1)} \
                 .con{display:contents} .rand{margin-left:var(--rand)} .rand2{margin-left:var(--rand2,0);width:20px} .rand2{width:40px} \
                 .sch:before{content:'';position:absolute;inset:0;width:100%;height:100%;background:#000;opacity:.5} .sch{background:#fff;position:absolute;width:100px;height:20px;padding:10px;display:flex} \
                 .st{fill:none;stroke:lime;stroke-width:10px} .vh{width:40px;aspect-ratio:var(--gibtsnicht3)}",
                &[
                    (F, "<u class='r o2'></u><u class='g o1'></u><u class=b></u>", &[(10, 5, 'b'), (50, 5, 'g'), (90, 5, 'r')]),
                    (F, "<u class=r></u><u class='g m1'></u><u class='b o1'></u><u class=r></u>", &[(10, 5, 'g'), (50, 5, 'r'), (90, 5, 'r'), (130, 5, 'b')]),
                    (P, "<b class=g></b><p class=weg></p>", &[(10, 5, 'g')]),
                    (P, "<b class=g></b><p class=weg2></p>", &[(10, 5, 'g')]),
                    (P, "<b class=r></b><p class=da></p>", &[(10, 5, 'g')]),
                    ("display:flex;height:40px;justify-content:space-between;width:200px;", "<p class=con style='margin:0'><u class=g></u><u class=b></u></p>", &[(10, 5, 'g'), (100, 5, ' '), (190, 5, 'b')]),
                    (P, "<u class='g rand' style='--rand:60px'></u>", &[(10, 5, ' '), (70, 5, 'g')]),
                    (P, "<u class='g rand2' style='--rand2:60px'></u>", &[(10, 5, ' '), (70, 5, 'g'), (110, 5, ' ')]),
                    (P, "<u class='g rand2'></u>", &[(10, 5, 'g'), (50, 5, ' ')]),
                    (P, "<section class=sch><u class=g></u></section>", &[(3, 3, 'h'), (117, 37, 'h'), (80, 20, 'h'), (123, 20, ' ')]),
                    (P, "<svg width=40 height=20 viewBox='0 0 40 20'><line x1=0 y1=10 x2=40 y2=10 class=st></line></svg>", &[(20, 10, 'g')]),
                ],
            );
        });
    }

    /// K272: Endet die Seite im `<style>`, wartete der Umbruch ohne JavaScript
    /// für immer darauf, dass noch etwas kommt (migrosbank.ch)
    #[test]
    fn stil_am_ende() {
        c(|| {
            if im_eigenen_prozess("stil_am_ende") {
                return;
            }
            ressourcen();
            let seite = "<!doctype html><html><head><title>t</title><style>body{margin:0;background:lime}body:after{display:none;content:'mobile'}</style></head><body><div><style>p{color:red}</style></div></body></html>";
            let (r, bild) = lauf(&data_url(seite), 200, 200, 2500).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "stil_am_ende");
            assert!(bild.px[60 * bild.breite..100 * bild.breite].iter().all(|p| p & 0xFF_FFFF == 0x00_FF00), "leer oder mit „mobile“");
        });
    }

    /// K273: Endet ein Stück gleich hinter `@layer a{…}`, verlor die nächste
    /// Regel ihren Anfang (esphome.io)
    #[test]
    fn regel_nach_stueckgrenze() {
        c(|| {
            if im_eigenen_prozess("regel_nach_stueckgrenze") {
                return;
            }
            ressourcen();
            let voll = "/*".to_string() + &".".repeat(40_000) + "*/";
            let seite = format!("<!DOCTYPE html><meta charset=utf-8><style>body{{margin:0}}@layer a{{.x{{top:0}}}}{voll}.ziel{{background:#0f0;height:200px}}{voll}</style><div class=ziel></div>");
            let (r, bild) = lauf(&data_url(&seite), 200, 200, 8000).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "regel_nach_stueckgrenze");
            assert_eq!(bild.px[100 * bild.breite + 20] & 0xFF_FFFF, 0x00_FF00);
        });
    }

    /// K274: `:root,::backdrop` ist die Wurzel; `:root[data-theme=light]`, das
    /// ein Skript setzt, geht vor (esphome.io)
    #[test]
    fn design_mit_backdrop() {
        c(|| {
            if im_eigenen_prozess("design_mit_backdrop") {
                return;
            }
            ressourcen();
            let seite = "<!DOCTYPE html><html data-theme=dark><head><script>document.documentElement.dataset.theme='light'</script><style>.karte .marke{--g:#f00}:root,::backdrop{--g:#101010}\
                         :root[data-theme=light],[data-theme=light] ::backdrop{--g:#0f0}body{margin:0;background:var(--g)}</style></head><body><p>&nbsp;</p></body></html>";
            let (r, bild) = lauf_mit(&data_url(seite), 200, 200, 2500, true).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "design_mit_backdrop");
            assert_eq!(bild.px[100 * bild.breite + 20] & 0xFF_FFFF, 0x00_FF00);
        });
    }

    /// K275: Funde der Durchsicht vom 27.12. an den Umschreibungen des CSS
    #[test]
    fn durchsicht_css() {
        c(|| {
            if im_eigenen_prozess("durchsicht_css") {
                return;
            }
            for (css, da, nicht) in [
                // Adressen bleiben, wie sie sind
                (".a{background-image:url(/m/3e5fa1.png)}", "/m/3e5fa1.png", "300000"),
                (".a{margin-left:-1e4px}", "-10000px", "1e4"),
                // `rem` nach der Schrift an <html>
                ("html{font-size:62.5%}.a{margin-left:calc(20px + 2rem)}.b{width:calc(100% - 32rem)}", ".b{width:", "xx"),
                // was in `::placeholder` steckt, gilt nicht für das Feld
                (".f::placeholder{color:#999;.dunkel &{color:#fff}&:hover{opacity:0}}.g{color:red}", ".g{color:red", "hover"),
                (".f::placeholder{color:#999;.dunkel &{color:#fff}}.g{color:red}", ".g{color:red", "dunkel"),
                // Zeile mit `fr` und runde Ecken in einer Regel
                (".k{border-radius:12px;display:grid;grid-template-rows:auto 1fr}", "break-inside:avoid-column", "page-break-before:avoid"),
                (".k{display:grid;grid-template-rows:auto auto 1fr auto}", "page-break-before:right", "page-break-before:avoid"),
            ] {
                let aus = css_text(css);
                assert!(aus.contains(da) && !aus.contains(nicht), "{css}: {aus}");
            }
            // SAFETY: C-Funktionen mit gültigen Puffern; Ergebnisse mit malloc.
            unsafe {
                unsafe extern "C" {
                    fn ns_css_vorab(k: *const core::ffi::c_void, s: *const u8, n: usize);
                    fn ns_css_stueck(k: *const core::ffi::c_void, s: *const u8, n: usize, aus_n: *mut usize) -> *mut u8;
                    fn ns_css_ende(k: *const core::ffi::c_void, aus_n: *mut usize) -> *mut u8;
                }
                // ein zweites, grosses Stück beginnt mitten in `:root{…}`
                let k = 0x5944usize as *const core::ffi::c_void;
                let mut aus = String::new();
                let mut n = 0;
                let mut dazu = |p: *mut u8, n: usize| {
                    if !p.is_null() {
                        aus.push_str(&String::from_utf8_lossy(core::slice::from_raw_parts(p, n)));
                    }
                };
                let eins = b":root{--vorab1:1px;--vorab2:";
                let zwei = b"7px;--vorab3:9px}.z{top:var(--vorab2);left:var(--vorab3)}";
                dazu(ns_css_stueck(k, eins.as_ptr(), eins.len(), &mut n), n);
                ns_css_vorab(k, zwei.as_ptr(), zwei.len());
                dazu(ns_css_stueck(k, zwei.as_ptr(), zwei.len(), &mut n), n);
                ns_css_vorab(core::ptr::null(), core::ptr::null(), 0);
                dazu(ns_css_ende(k, &mut n), n);
                assert!(aus.contains("7px") && aus.contains("9px"), "{aus}");
            }
            ressourcen();
            const P: &str = "height:40px;";
            kaesten(
                "durchsicht_css",
                "html{font-size:10px}.r{background:red}.calc{width:calc(100% - 20rem);height:10px} :root{--t:transparent}",
                &[
                    (P, "<p class='g calc' style='margin:0'></p>", &[(270, 5, 'g'), (290, 5, ' ')]),
                    ("display:grid;height:40px;grid-template-columns:minmax(200px,10%) 1fr;", "<i class='g w'></i><i class='b w'></i>", &[(190, 5, 'g'), (210, 5, 'b')]),
                    ("height:40px;overflow:hidden;width:100px;", "<p class=g style='width:8215%;height:10px;margin:0'></p>", &[(10, 5, 'g'), (90, 5, 'g')]),
                    (P, "<img src=@g style='height:20px;width:fit-content;display:block'>", &[(35, 10, 'g'), (45, 10, ' ')]),
                ],
            );
        });
    }

    /// K277, K279, K280: Symbole ohne `viewBox`, Bezug `sticky`, Vorlesetext in der Zeile,
    /// Farben je Ort in `rgb(var(--x))` (bs.ch, rtr.ch, zeitzone.ch)
    #[test]
    fn symbole_und_farben_am_ort() {
        c(|| {
            if im_eigenen_prozess("symbole_und_farben_am_ort") {
                return;
            }
            ressourcen();
            const P: &str = "height:40px;";
            kaesten(
                "symbole_und_farben_am_ort",
                ".s{display:block;width:30px;height:30px} p{margin:0;height:20px} .leiste{position:sticky;height:20px;width:60px} .leiste:before{content:'';position:absolute;inset:0;background:lime} \
                 .vor{position:absolute;width:1px;height:1px;clip:rect(0,0,0,0);overflow:hidden;margin:0} .z{display:inline-block;width:20px;height:20px} \
                 :root,.hell{--f:255,0,0;--h:0,0,0} .gut{--f:0,255,0} .rot{--f:255,0,0} .t{background:rgb(var(--f))} .t2{background:rgba(var(--f),1)} \
                 .knopf{--k:var(--r)} :root{--r:#f00} .innen{--r:#0f0} .t3{background:var(--k)} .blau{--f:0,0,255}",
                &[
                    (P, "<svg class=s><rect width=30 height=30 fill=lime></rect></svg>", &[(2, 2, 'g'), (28, 28, 'g')]),
                    (P, "<svg class=s><defs><symbol id=q viewBox='0 0 20 20'><rect width=20 height=20 fill=lime></rect></symbol></defs><use href='#q'></use></svg>", &[(2, 2, 'g'), (28, 28, 'g')]),
                    (P, "<p>&nbsp;</p><p class=leiste></p>", &[(10, 5, ' '), (10, 25, 'g'), (55, 38, 'g'), (70, 25, ' ')]),
                    (P, "<section style='width:200px;font-size:0'><span class='z g'></span><h3 class=vor>Text</h3><span class='z b'></span></section>", &[(5, 10, 'g'), (25, 10, 'b')]),
                    (P, "<section class=gut><p class=t></p></section>", &[(5, 10, 'g')]),
                    (P, "<section class=gut><p class=t2></p></section>", &[(5, 10, 'g')]),
                    (P, "<section class=blau><section class=hell><p class=t></p></section></section>", &[(5, 10, 'r')]),
                    (P, "<section class=innen><p class='knopf t3'></p></section>", &[(5, 10, 'g')]),
                    (P, "<p class='knopf t3'></p>", &[(5, 10, 'r')]),
                ],
            );
        });
    }

    /// K278: Ein Ladebild, das nur ein Skript wegnimmt, liegt ohne JavaScript
    /// nicht für immer über der Seite (zvb.ch)
    #[test]
    fn ladebild_ohne_skript() {
        c(|| {
            if im_eigenen_prozess("ladebild_ohne_skript") {
                return;
            }
            ressourcen();
            let text = "Die Seite unter dem Ladebild hat genug Text, damit klar ist, dass es hier etwas zu lesen gibt: Abfahrten, Tickets, Abos und Meldungen.";
            let seite = format!(
                "<!DOCTYPE html><html class=loader><head><style>body{{margin:0;background:lime}}.load{{position:absolute;top:0;right:0;bottom:0;left:0;z-index:9999;background:#313131}}.fest{{position:fixed!important}}\
                 .loaded .load{{opacity:0;visibility:hidden}}</style></head><body><div class='load fest'><span><b></b></span></div><p>{text}</p></body></html>"
            );
            let (r, bild) = lauf(&data_url(&seite), 300, 300, 2500).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "ladebild_ohne_skript");
            assert_eq!(bild.px[290 * bild.breite + 290] & 0xFF_FFFF, 0x00_FF00);
        });
    }

    /// K275: getComputedStyle() für Verstecktes sieht die Klassen, die ein
    /// Skript eben erst gesetzt hat
    #[test]
    fn stil_sofort_nach_klasse() {
        c(|| {
            if im_eigenen_prozess("stil_sofort_nach_klasse") {
                return;
            }
            ressourcen();
            let seite = "<!doctype html><style>body{margin:0}.menu{display:none}.open .menu{display:block}.hide{display:none}</style><div class=menu id=m></div><ul><li class=hide id=a>A</li><li class=hide id=b>B</li></ul>\
                         <script>setTimeout(function(){var g=function(i){return getComputedStyle(document.getElementById(i)).display};var v=g('m')+g('b');document.body.classList.add('open');\
                         document.getElementById('a').classList.remove('hide');document.getElementById('b').classList.remove('hide');var n=g('m')+' '+(g('b')!='none');\
                         for(var i=0;i<2000;i++)g('m');document.body.style.background=v=='nonenone'&&n=='block true'?'lime':'red'},300)</script>";
            let (r, bild) = lauf_mit(&data_url(seite), 200, 200, 3000, true).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "stil_sofort_nach_klasse");
            assert_eq!(bild.px[180 * bild.breite + 190] & 0xFF_FFFF, 0x00_FF00);
        });
    }

    /// K262, K263: `inset`, Abstände nach der Schreibrichtung, Breite nach dem
    /// Inhalt, Zahlen wie `1e4px`.
    #[test]
    fn kurze_abstaende() {
        c(|| {
            if im_eigenen_prozess("kurze_abstaende") {
                return;
            }
            ressourcen();
            const P: &str = "height:40px;";
            kaesten(
                "kurze_abstaende",
                ".p{position:absolute}.m{height:20px}.k{width:100px;height:20px}",
                &[
                    (P, "<p class='g p' style='inset:0;margin:0'></p>", &[(2, 2, 'g'), (477, 37, 'g')]),
                    (P, "<p class='g p' style='inset:10px 20px;margin:0'></p>", &[(240, 8, ' '), (18, 20, ' '), (21, 11, 'g'), (458, 28, 'g'), (462, 20, ' '), (240, 32, ' ')]),
                    (P, "<p class='g p' style='inset:auto 0 0 auto;width:50px;height:10px;margin:0'></p>", &[(470, 35, 'g'), (470, 25, ' '), (400, 35, ' ')]),
                    (P, "<p class='g p' style='inset-inline:30px;margin:0;height:20px'></p>", &[(28, 10, ' '), (32, 10, 'g'), (448, 10, 'g'), (452, 10, ' ')]),
                    (P, "<b class=g style='margin-inline:20px 40px'></b>", &[(18, 10, ' '), (22, 10, 'g'), (438, 10, 'g'), (442, 10, ' ')]),
                    (P, "<b class=g style='margin-inline:auto;width:80px'></b>", &[(198, 10, ' '), (202, 10, 'g'), (278, 10, 'g'), (282, 10, ' ')]),
                    (P, "<section style='padding-inline:calc(10px * 2.5)'><b class=g></b></section>", &[(23, 10, ' '), (27, 10, 'g'), (453, 10, 'g'), (457, 10, ' ')]),
                    (P, "<section style='padding-block:10px;padding-left:10px'><b class=g></b></section>", &[(20, 8, ' '), (20, 12, 'g'), (8, 12, ' ')]),
                    (P, "<b style='border-inline:10px solid #00f'></b>", &[(5, 10, 'b'), (15, 10, ' '), (475, 10, 'b')]),
                    (P, "<section class=g style='width:fit-content'><b style='width:70px'></b></section>", &[(68, 10, 'g'), (72, 10, ' ')]),
                    (P, "<section class=g style='width:max-content;margin:0 auto'><b style='width:80px'></b></section>", &[(198, 10, ' '), (202, 10, 'g'), (278, 10, 'g'), (282, 10, ' ')]),
                    (P, "<section class=g style='width:fit-content'><b style='width:900px'></b></section>", &[(470, 10, 'g')]),
                    (P, "<section class=g style='width:min-content;font-size:10px;line-height:13px;color:#0f0'>HHHH HHHH HHHH</section>", &[(10, 5, 'g'), (60, 5, ' '), (10, 35, 'g')]),
                    (P, "<p class='r p' style='left:-1e4px;margin:0;width:100px;height:20px'></p><b class=g style='width:1e2px'></b>", &[(50, 10, 'g'), (98, 10, 'g'), (102, 10, ' ')]),
                    (P, "<b style='background:#1e3a00;width:100px'></b><b class=g style='width:calc(1e2px + 20px)'></b>", &[(50, 10, '?'), (118, 30, 'g')]),
                ],
            );
        });
    }

    /// Sprungverweise, die `clip-path` ganz wegschneidet (jobs.ch), bleiben
    /// unsichtbar; echte Formen nicht.
    #[test]
    fn form_schneidet_alles_weg() {
        c(|| {
            if im_eigenen_prozess("form_schneidet_alles_weg") {
                return;
            }
            ressourcen();
            const AB: &str = "position:absolute;width:100px;height:20px;left:0;top:0;clip-path:";
            let faelle: Vec<(String, char)> = [
                ("polygon(0 0,0 0,0 0,0 0)", ' '),
                ("polygon(0 0, 0px 0px, 0% 0%)", ' '),
                ("inset(50%)", ' '),
                ("inset(100%)", ' '),
                ("circle(0)", ' '),
                ("circle(0% at 100% 50%)", ' '),
                ("polygon(0 0,100% 0,100% 100%,0 100%)", 'g'),
                ("inset(0)", 'g'),
                ("circle(90%)", 'g'),
                ("none", 'g'),
            ]
            .iter()
            .map(|(f, soll)| (format!("<p class=g style='{AB}{f}'></p>"), *soll))
            .collect();
            let punkte: Vec<_> = faelle.iter().map(|f| [(50, 10, f.1)]).collect();
            let liste: Vec<(&str, &str, &[(usize, usize, char)])> = faelle.iter().zip(&punkte).map(|(f, p)| ("height:40px", f.0.as_str(), &p[..])).collect();
            kaesten("form_schneidet_alles_weg", "p { margin: 0 }", &liste);
        });
    }

    /// Um die ganze eigene Grösse verschoben: Schubladen und Sprunglinks warten
    /// neben ihrem Platz und machen die Seite nicht breiter, eine Auswahl hängt
    /// unter ihrem Knopf. Was eine Bewegung hereinholt, ist da.
    #[test]
    fn ganz_verschoben() {
        c(|| {
            if im_eigenen_prozess("ganz_verschoben") {
                return;
            }
            ressourcen();
            const AB: &str = "position:absolute;width:100px;height:20px";
            let weg: Vec<(String, String)> = ["left:0;top:0'|xl", "right:0;top:0'|xr", "left:0;top:0'|yo", "left:0;top:0'|ca", "left:0;top:0'|vw", "left:0;top:0'|tw3", "left:0;top:0'|tw4"]
                .iter()
                .map(|z| z.split_once('|').expect("Fall"))
                .flat_map(|(ort, k)| [("absolute", ort, k), ("fixed", ort, k)])
                .map(|(lage, ort, k)| ("height:40px".to_string(), format!("<p class='g {k}' style='position:{lage};width:100px;height:20px;{ort}></p>")))
                .collect();
            let mut faelle: Vec<(&str, &str, &[(usize, usize, char)])> = weg.iter().map(|(s, h)| (s.as_str(), h.as_str(), &[(2, 2, ' '), (98, 18, ' '), (382, 2, ' '), (470, 18, ' ')][..])).collect();
            let unten = format!("<p class='g yu' style='{AB};left:0;bottom:0'></p>");
            let offen = format!("<p class='g xl auf' style='{AB};left:0;top:0'></p>");
            let bewegt = format!("<p class='g xl an' style='{AB};left:0;top:0'></p>");
            faelle.push(("height:20px", &unten, &[(2, 2, ' '), (98, 18, ' '), (2, 22, 'g'), (98, 38, 'g'), (102, 30, ' ')]));
            faelle.push(("height:40px", &offen, &[(2, 2, 'g'), (98, 18, 'g')]));
            faelle.push(("height:40px", &bewegt, &[(2, 2, 'g'), (98, 18, 'g')]));
            kaesten(
                "ganz_verschoben",
                ".xl { transform: translateX(-100%) } .xr { transform: translateX(100%) } .yo { transform: translateY(-100%) } .yu { transform: translateY(100%) } \
                 .ca { transform: translateX(calc(-100% - 16px)) } .vw { transform: translate3d(100vw, 0, 0) } .auf { transform: translateX(0) } \
                 .tw3 { --tx: -100%; transform: translate(var(--tx), 0) rotate(0deg) } .tw4 { --tx: -100%; translate: var(--tx) 0 } \
                 .an { transform: translateX(-100%); animation: rein 1s forwards } p { margin: 0 }",
                &faelle,
            );
        });
    }

    /// `aspect-ratio`: so hoch wie verlangt, auch wenn das Bild darin frei
    /// sitzt; höherer Inhalt behält Platz.
    #[test]
    fn seitenverhaeltnis() {
        c(seitenverhaeltnis_innen);
    }

    fn seitenverhaeltnis_innen() {
        if im_eigenen_prozess("seitenverhaeltnis") {
            return;
        }
        ressourcen();
        const FREI: &str = "<img src='@g' style='position:absolute;top:0;left:0;width:100%;height:100%'>";
        kaesten("seitenverhaeltnis", "p { margin: 0; width: 60px; background: #f00 } p + i { margin: 0 }", &[
            ("", &format!("<p style='position:relative;aspect-ratio:2/1'>{FREI}</p><i class=b></i>"), &[(5, 5, 'g'), (55, 28, 'g'), (5, 32, 'b')]),
            ("", &format!("<p style='position:relative;display:flex;aspect-ratio:auto 4 / 2;overflow:hidden;z-index:3'>{FREI}</p><i class=b></i>"), &[(5, 5, 'g'), (55, 28, 'g'), (5, 32, 'b')]),
            ("", "<p style='aspect-ratio:6'><b class=g></b></p><i class=b></i>", &[(5, 15, 'g'), (5, 25, 'b')]),
            ("", "<p style='aspect-ratio:6;overflow:hidden'><b class=g></b></p><i class=b></i>", &[(5, 5, 'g'), (5, 15, 'b')]),
            ("", "<p style='aspect-ratio:2;height:10px'></p><i class=b></i>", &[(5, 5, 'r'), (5, 15, 'b')]),
            ("", "<p style='aspect-ratio:1;max-height:10px'><b style='height:4px'></b></p><i class=b></i>", &[(5, 8, 'r'), (5, 15, 'b')]),
            ("", "<p style='aspect-ratio:6'></p><i class=b></i>", &[(5, 5, 'r'), (5, 15, 'b')]),
            // Seine Höhe gilt auch für Anteile davon
            ("", "<p style='aspect-ratio:2'><b class=g style='height:100%'></b></p><i class=b></i>", &[(5, 5, 'g'), (5, 28, 'g'), (5, 32, 'b')]),
            ("", "<p style='aspect-ratio:2'><b class=g style='height:50%'></b></p><i class=b></i>", &[(5, 12, 'g'), (5, 20, 'r'), (5, 32, 'b')]),
            ("", "<p style='aspect-ratio:6;margin:10px 0'></p><i class=b></i>", &[(5, 5, ' '), (5, 15, 'r'), (5, 25, ' '), (5, 35, 'b')]),
            ("", "<p style='min-height:10px;margin-bottom:10px'></p><i class=b></i>", &[(5, 5, 'r'), (5, 15, ' '), (5, 25, 'b')]),
            ("display:grid;grid-template-columns:60px 1fr", "<p style='aspect-ratio:3'></p><i class=b></i>", &[(5, 15, 'r'), (5, 25, ' '), (65, 5, 'b')]),
            // `height: 100%` ohne Höhe darum herum ist `auto`
            ("", &format!("<section style='display:flex'><p style='position:relative;aspect-ratio:2;height:100%'>{FREI}</p></section>"), &[(5, 5, 'g'), (55, 28, 'g'), (5, 32, ' ')]),
            ("height:10px", &format!("<p style='position:relative;aspect-ratio:2;height:100%'>{FREI}</p>"), &[(5, 5, 'g'), (5, 15, ' ')]),
        ]);
    }

    /// Späte Bilder ohne feste Höhe bekommen ihren Platz, auch wenn sie kurz
    /// nach dem letzten Umbruch der fertigen Seite ankommen.
    #[test]
    fn bilder_spaet_platz() {
        c(bilder_spaet_platz_innen);
    }

    fn bilder_spaet_platz_innen() {
        if im_eigenen_prozess("bilder_spaet_platz") {
            return;
        }
        ressourcen();
        const BILD: &str = "<img src='@g' loading=lazy width=40 height=20>";
        kaesten("bilder_spaet_platz", "img { display: block; max-width: 100%; height: auto } p { margin: 0; float: left }", &[
            ("", &format!("{BILD}<i class=b></i>"), &[(5, 5, 'g'), (35, 15, 'g'), (5, 25, 'b')]),
            ("", &format!("<p>{BILD}<i class=b></i></p>"), &[(5, 5, 'g'), (35, 15, 'g'), (5, 25, 'b')]),
            ("display:flex", &format!("{BILD}<i class=b></i>"), &[(5, 5, 'g'), (35, 15, 'g'), (45, 5, 'b')]),
        ]);
    }

    /// `all: unset` nimmt Knöpfen und Feldern das eigene Aussehen; was die
    /// Regel danach setzt, gilt.
    #[test]
    fn knopf_ohne_aussehen() {
        c(knopf_ohne_aussehen_innen);
    }

    fn knopf_ohne_aussehen_innen() {
        if im_eigenen_prozess("knopf_ohne_aussehen") {
            return;
        }
        ressourcen();
        const STIL: &str = "button { all: unset; cursor: pointer } .g { all: unset; background: #0f0; padding: 5px } .e { all: initial !important; border: 9px solid #00f }";
        kaesten("knopf_ohne_aussehen", STIL, &[
            ("", "<button><i class=r></i></button>", &[(0, 0, 'r'), (39, 9, 'r'), (42, 5, ' '), (5, 12, ' ')]),
            ("", "<button class=g><i class=r></i></button>", &[(1, 1, 'g'), (5, 5, 'r'), (47, 5, 'g'), (55, 5, ' ')]),
            ("", "<button class=e><i class=r></i></button>", &[(0, 0, 'r'), (42, 5, ' ')]),
            ("background:#00f", "<button><i class=r></i></button>", &[(1, 1, 'r'), (60, 5, 'b')]),
            ("", "<input type=submit value='' class=g>", &[(2, 2, 'g')]),
        ]);
    }

    /// Die verbreitete Rücksetzung für alles wiegt nichts: Jede Regel der Seite
    /// schlägt sie, und Bilder behalten ihre Masse.
    #[test]
    fn ruecksetzung_fuer_alles() {
        c(ruecksetzung_fuer_alles_innen);
    }

    fn ruecksetzung_fuer_alles_innen() {
        if im_eigenen_prozess("ruecksetzung_fuer_alles") {
            return;
        }
        ressourcen();
        const STIL: &str = "*:where(:not(html, iframe, canvas, img, svg, video, audio, .tw *):not(svg *, symbol *)), #x, #x * { all: unset; display: revert } .k { width: 60px; height: 10px; background: #0f0 }";
        kaesten("ruecksetzung_fuer_alles", STIL, &[
            ("", "<p class=k></p>", &[(2, 5, 'g'), (55, 5, 'g'), (62, 5, ' '), (5, 15, ' ')]),
            ("", "<h1><i class=r></i></h1>", &[(2, 2, 'r'), (38, 8, 'r')]),
            ("", "<img src=@g width=20 height=10 style='display:block'>", &[(15, 5, 'g'), (25, 5, ' '), (5, 15, ' ')]),
            ("", "<button><i class=r></i></button>", &[(0, 0, 'r'), (42, 5, ' ')]),
        ]);
    }

    /// `column-reverse` ohne feste Höhe: die Kästen von unten nach oben, im
    /// Behälter und nicht weit über der Seite; dazu Abstand und Innenabstand
    #[test]
    fn umgekehrt_ohne_hoehe() {
        c(umgekehrt_ohne_hoehe_innen);
    }

    fn umgekehrt_ohne_hoehe_innen() {
        if im_eigenen_prozess("umgekehrt_ohne_hoehe") {
            return;
        }
        ressourcen();
        const ZWEI: &str = "<i class=r></i><i class=b></i>";
        kaesten("umgekehrt_ohne_hoehe", "section { display: flex; flex-direction: column-reverse } .z { flex-direction: row-reverse } .s { display: block } .s::after { content: ''; display: block; height: 20px; background: #00f; filter: blur(120px) }", &[
            ("", &format!("<section>{ZWEI}</section><i class=g></i>"), &[(5, 5, 'b'), (5, 15, 'r'), (5, 25, 'g')]),
            ("", &format!("<section style='height:calc(100% - 9px)'>{ZWEI}</section><i class=g></i>"), &[(5, 5, 'b'), (5, 15, 'r'), (5, 25, 'g')]),
            ("", &format!("<section style='gap:5px;padding:3px 0 0 6px'>{ZWEI}</section>"), &[(8, 1, ' '), (8, 5, 'b'), (8, 15, ' '), (8, 20, 'r')]),
            ("", &format!("<section style='min-height:35px'>{ZWEI}</section>"), &[(5, 5, ' '), (5, 18, 'b'), (5, 30, 'r')]),
            ("", &format!("<section style='height:30px;padding-bottom:5px'>{ZWEI}</section>"), &[(5, 5, ' '), (5, 13, 'b'), (5, 25, 'r')]),
            ("", &format!("<section class=z style='width:100px;padding:0 7px'>{ZWEI}</section>"), &[(105, 5, 'r'), (65, 5, 'b'), (109, 5, ' '), (25, 5, ' ')]),
            // Die Mitte bleibt die Mitte, auch wenn mehr darin steht
            ("", "<section class='z g' style='align-items:center;height:4px;padding:14px 0;width:60px'><i class=r></i></section>", &[(5, 5, 'g'), (30, 9, 'g'), (30, 13, 'r'), (30, 19, 'r'), (30, 23, 'g')]),
            ("", "<section class='z g' style='align-items:center;min-height:4px;width:60px'><i class=r></i></section>", &[(30, 1, 'r'), (30, 8, 'r'), (30, 12, ' ')]),
            // Ein farbiger Schein hinter der Schrift ist keine Fläche
            ("", "<section class=s><i class=r></i></section>", &[(5, 5, 'r'), (5, 15, ' ')]),
        ]);
    }

    /// `:checked`: Tippen auf die Beschriftung schaltet ihr Kästchen um, und
    /// die Seite zeigt es; vom durchsichtigen Kästchen ist nur bei einem
    /// kleinen der Haken zu sehen.
    #[test]
    fn haekchen_der_seite() {
        c(haekchen_der_seite_innen);
    }

    fn haekchen_der_seite_innen() {
        if im_eigenen_prozess("haekchen_der_seite") {
            return;
        }
        ressourcen();
        let html = "<html><head><style>body { margin: 0 } div { position: relative; height: 40px } input { position: absolute; margin: 0; width: 40px; height: 40px; opacity: 0 }
label { position: absolute; left: 60px; width: 60px; height: 40px; background: #f00 } p { display: none; margin: 0 0 0 200px; height: 40px; background: #00f }
input:checked + label { background: #0f0 } input:checked ~ p { display: block } .k { display: none } label i { display: block; height: 40px } .k:checked + i { background: #00f }</style></head><body>
<div><input type=checkbox id=a><label for=a></label><p></p></div>
<div><input type=checkbox id=b checked><label for=b></label></div>
<div><label><input type=checkbox class=k><i></i></label></div>
<div><input type=radio name=r id=c checked><label for=c></label></div><div><input type=radio name=r id=d><label for=d></label></div>
<div><input type=checkbox id=e><label for=e></label></div><div><input type=checkbox disabled id=f><label for=f></label></div>
<div><input type=checkbox checked style='width: 20px; height: 20px'></div><div><input type=checkbox style='width: 20px; height: 20px'></div>
<script>let n = 0; document.addEventListener('change', (e) => { n++; }); setTimeout(() => console.log('gewechselt ' + n), 3300)</script></body></html>";
        // Beschriftungen von a, der dritten Zeile, d und f, das Kästchen e
        assert!(c_umgebung("NS_TEST_EINGABE", "700:90:60;1200:90:140;1700:90:220;2200:20:260;2700:90:300"));
        let (r, bild) = lauf_mit(&data_url(html), 480, 400, 3800, true).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        zeigen(&bild, "haekchen_der_seite");
        let k = js_konsole(true);
        assert!(k.contains("gewechselt 4"), "{k}");
        let farben: Vec<u32> = (0..7).map(|i| seite_farbe(&bild, 90, i * 40 + 20)).collect();
        assert_eq!(farben, [0x00_FF00, 0x00_FF00, 0x00_00FF, 0xFF_0000, 0x00_FF00, 0x00_FF00, 0xFF_0000]);
        assert_eq!(seite_farbe(&bild, 300, 20), 0x00_00FF, "Menü offen");
        assert!(seite_dunkel(&bild, 0..50, 0..280).is_empty(), "Kästchen durchsichtig");
        assert!(!seite_dunkel(&bild, 0..20, 280..300).is_empty(), "Haken");
        assert!(seite_dunkel(&bild, 0..50, 320..360).is_empty(), "ohne Haken");
    }

    /// Helle und dunkle Farben der Wurzel in eigenen Stylesheets: Es gilt das
    /// passende Design, auch wenn das helle zuletzt ankommt.
    #[test]
    fn farben_der_wurzel() {
        c(farben_der_wurzel_innen);
    }

    fn farben_der_wurzel_innen() {
        if im_eigenen_prozess("farben_der_wurzel") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                    while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                        kopf.push(b[0]);
                    }
                    let kopf = String::from_utf8_lossy(&kopf).into_owned();
                    let (ms, art, text) = if kopf.contains("/hell") {
                        (500, "css", "[data-farbe=auto][data-tag=hell] { --g: #f8f8f8 }")
                    } else if kopf.contains("/dunkel") {
                        (0, "css", "@media (prefers-color-scheme: dark) { [data-farbe=auto][data-nacht=dunkel] { --g: #101010 } }")
                    } else if kopf.contains("/seite") {
                        (900, "css", "body { background: var(--g) }")
                    } else {
                        (0, "html", "<html data-farbe=auto data-tag=hell data-nacht=dunkel><head><link rel=stylesheet href=/hell.css><link rel=stylesheet href=/dunkel.css><link rel=stylesheet href=/seite.css></head><body></body></html>")
                    };
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/{art}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                });
            }
        });
        kern::dunkel::AN.store(true, core::sync::atomic::Ordering::Relaxed);
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 240, 2500, true).expect("Bild");
        kern::dunkel::AN.store(false, core::sync::atomic::Ordering::Relaxed);
        assert_eq!(r, 0);
        assert_eq!(seite_farbe(&bild, 240, 100), 0x10_1010);
    }

    /// Nennt eine Seite selbst `color-scheme` mit `dark`, sind auch die Farben
    /// dunkel, die sie dem Browser überlässt: Grund, Verweise und Felder. Alle
    /// anderen behalten helle Felder, auch im dunklen System.
    #[test]
    fn dunkle_felder() {
        let faelle = match std::env::var("NS_FALL").ok().and_then(|f| f.parse::<usize>().ok()) {
            Some(f) => f..f + 1,
            None => 0..7,
        };
        for i in faelle {
            c_fall(i, dunkle_felder_innen);
        }
    }

    fn dunkle_felder_innen() {
        let fall = DESIGN_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("dunkle_felder", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        const DUNKEL: &str = "@media (prefers-color-scheme: dark) { body { background: #121212; color: #eeeeee } a { color: #99ccff } }";
        // Kopf der Seite, dunkles System?, dunkle Felder?, dunkler Grund?
        let (wurzel, kopf, system, felder, grund) = match fall {
            0 => ("", format!("<style>:root {{ color-scheme: light dark }} {DUNKEL}</style>"), true, true, true),
            1 => ("", "<meta name='color-scheme' content='light dark'>".into(), true, true, true),
            2 => ("style='color-scheme: dark'", String::new(), true, true, true),
            // ein Schalter der Seite, der nicht gilt
            3 => ("", format!("<style>.dark {{ color-scheme: dark }} :root {{ color-scheme: light }} {DUNKEL}</style>"), true, false, true),
            4 => ("", format!("<style>{DUNKEL}</style>"), true, false, true),
            5 => ("", format!("<style>:root {{ color-scheme: light dark }} {DUNKEL}</style>"), false, false, false),
            _ => ("", "<style>:root { color-scheme: dark }</style>".into(), false, true, true),
        };
        // (Wer seine Felder erben lässt, verlässt sich auf ihren Grund)
        let erben = if felder == grund { "input, select, button, textarea { color: inherit }" } else { "" };
        let html = format!(
            "<html {wurzel}><head>{kopf}<style>body {{ margin: 0; font-size: 20px }} div {{ height: 40px }} {erben}
input, select, button, textarea {{ display: block; box-sizing: border-box; width: 480px; height: 40px; margin: 0; border: 0; font-size: 20px; overflow: hidden }}</style></head>
<body><div>Lesbar</div><input value='Feld'><select><option>Liste</select><button>Knopf</button><textarea>Text</textarea><div><a href='x'>Verweis</a></div></body></html>"
        );
        kern::dunkel::AN.store(system, core::sync::atomic::Ordering::Relaxed);
        let (r, bild) = lauf_mit(&data_url(&html), 480, 300, 1500, true).expect("Bild");
        kern::dunkel::AN.store(false, core::sync::atomic::Ordering::Relaxed);
        assert_eq!(r, 0);
        zeigen(&bild, &format!("dunkle_felder_{fall}"));
        for (i, was) in ["Text", "Feld", "Liste", "Knopf", "Textfeld", "Verweis"].iter().enumerate() {
            let (farbe, text) = grund_und_kontrast(&bild, 44 + i * 40..72 + i * 40);
            let soll = if (1..5).contains(&i) { felder } else { grund };
            assert_eq!(kontrast(farbe, 0) < 6.0, soll, "Fall {fall}, {was}: Grund {farbe:06x}");
            assert!(text > 4.5, "Fall {fall}, {was}: Kontrast {text} auf {farbe:06x}");
        }
    }

    /// Die Listen des Browsers (Einstellungen, Ordner) sind auch dunkel lesbar.
    #[test]
    fn dunkle_listen() {
        let faelle = match std::env::var("NS_FALL").ok().and_then(|f| f.parse::<usize>().ok()) {
            Some(f) => f..f + 1,
            None => 0..2,
        };
        for i in faelle {
            c_fall(i, dunkle_listen_innen);
        }
    }

    fn dunkle_listen_innen() {
        let fall = DESIGN_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("dunkle_listen", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        // (Pfade ohne Laufwerk wie in `ressourcen`)
        let q = std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into()).replace('\\', "/");
        let url = if fall == 0 { "about:config".into() } else { format!("file://{}/netsurf/resources", q.split_once(':').map_or(&*q, |q| q.1)) };
        kern::dunkel::AN.store(true, core::sync::atomic::Ordering::Relaxed);
        let (r, bild) = lauf_mit(&url, 640, 360, 1500, false).expect("Bild");
        kern::dunkel::AN.store(false, core::sync::atomic::Ordering::Relaxed);
        assert_eq!(r, 0);
        zeigen(&bild, &format!("dunkle_listen_{fall}"));
        let mut zeilen = 0;
        for y in (140..320).step_by(12) {
            let (farbe, text) = grund_und_kontrast(&bild, y..y + 12);
            assert!(kontrast(farbe, 0) < 6.0, "{url}, Zeile {y}: Grund {farbe:06x}");
            zeilen += usize::from(text > 4.5);
        }
        assert!(zeilen >= 8, "{url}: nur {zeilen} Streifen mit lesbarem Text");
    }

    /// Ein Fall je Start (64 Bit: je Kindprozess, siehe `im_eigenen_prozess`)
    static DESIGN_FALL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    /// `f` für den Fall `i`; andere Tests mit Fällen warten so lange
    fn c_fall(i: usize, f: fn()) {
        static SPERRE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _s = SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        DESIGN_FALL.store(i, core::sync::atomic::Ordering::Relaxed);
        c(f);
    }

    /// `f` für die Fälle 0 bis n - 1, je in einem eigenen Start; im
    /// Kindprozess nur für seinen (NS_FALL)
    fn je_fall(n: usize, f: fn()) {
        let faelle = match std::env::var("NS_FALL").ok().and_then(|f| f.parse::<usize>().ok()) {
            Some(f) => f..f + 1,
            None => 0..n,
        };
        for i in faelle {
            DESIGN_FALL.store(i, core::sync::atomic::Ordering::Relaxed);
            c(f);
        }
    }

    fn dunkles_design_innen() {
        let fall = DESIGN_FALL.load(core::sync::atomic::Ordering::Relaxed);
        if im_eigenen_prozess_mit("dunkles_design", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        ressourcen();
        const STIL: &str = "body { margin: 0; font-size: 20px } div { height: 40px }";
        // Eigenschaften, Stylesheets nach `media`, Skript
        let design = format!(
            "<html><head><style>:root {{ --grund: #f8f8f8; --text: #202020 }}
@media screen and (prefers-color-scheme: dark) {{ :root {{ --grund: #101010; --text: #f0f0f0 }} }}
body {{ background: var(--grund); color: var(--text) }} {STIL}</style>
<style media='(prefers-color-scheme: light)'>.m {{ background: #ff0000 }}</style>
<style media='(prefers-color-scheme: dark)'>.m {{ background: #400000 }}</style></head><body><div>Lesbar</div><div class='m'></div><div id='s'></div>
<script>document.getElementById('s').style.background = matchMedia('(prefers-color-scheme: dark)').matches ? '#800000' : matchMedia('(prefers-color-scheme: light)').matches ? '#c00000' : '#000000';</script></body></html>"
        );
        // keine dunklen Regeln fürs System, nur ein eigener Schalter
        let hell = format!("<html><head><style>:root {{ --g: #ffe0c0 }} .dark {{ --g: #000000 }} body {{ background: var(--g) }} {STIL}</style></head><body><div>Lesbar</div></body></html>");
        // Schalter der Seite am Wurzelelement: Was dort steht, gilt
        let schalter = |wurzel: &str| {
            format!(
                "<html {wurzel}><head><style>:root {{ --g: #f8f8f8; --t: #202020 }} [data-theme=\"dark\"], html.dark {{ --g: #101010; --t: #f0f0f0 }}
@media (prefers-color-scheme: dark) {{ :root:not([data-theme=light]) {{ --g: #202020; --t: #ffffff }} }}
body {{ background: var(--g); color: var(--t) }} {STIL}</style></head><body><div>Lesbar</div></body></html>"
            )
        };
        const HELL: &str = "--g: #f8f8f8; --t: #202020";
        const DUNKEL: &str = "--g: #101010; --t: #f0f0f0";
        let eigen = |wurzel: &str, stil: &str| format!("<html {wurzel}><head><style>{stil}\nbody {{ background: var(--g); color: var(--t) }} {STIL}</style></head><body><div>Lesbar</div></body></html>");
        // Seite, dunkles System?, Rot im Grund der Zeilen ab 42 (Text), 84, 124
        let (seite, dunkel, soll): (String, bool, [u32; 3]) = match fall {
            0 => (design, false, [0xF8, 0xF8, 0xC0]),
            1 => (design, true, [0x10, 0x40, 0x80]),
            2 => (hell, false, [0xF8; 3]),
            3 => (hell, true, [0xF8; 3]),
            4 => (schalter(""), true, [0x20; 3]),
            5 => (schalter("data-theme='light'"), true, [0xF8; 3]),
            6 => (schalter("class='a dark'"), true, [0x20; 3]),
            7 => (schalter("class='a dark'"), false, [0xF8; 3]),
            8 | 9 => (String::new(), fall == 9, [0; 3]),
            // Kommentare: vor dem Block, vor dem Schalter, vor der Eigenschaft
            10 => (eigen("", &format!(":root {{ {HELL} }} /* dunkel */ @media (prefers-color-scheme: dark) {{ /* alles */ :root {{ {DUNKEL} }} body {{ color: #f0f0f0 }} }}")), true, [0x10; 3]),
            11 => (eigen("data-theme='dark'", &format!(":root {{ {HELL} }}\n/* dunkel */\n[data-theme=dark] {{ {DUNKEL} }}")), true, [0x10; 3]),
            12 => (eigen("", ":root {\n  /* Grund */\n  --g: #101010;\n  /* Schrift */\n  --t: #f0f0f0;\n}"), false, [0x10; 3]),
            13 => (eigen("", &format!(":root {{ {HELL} }} @media (prefers-color-scheme: dark) {{ :root {{\n  /* Grund */\n  --g: #101010;\n  --t: #f0f0f0 }} }}")), true, [0x10; 3]),
            // von Haus aus dunkel, das helle Design in der Abfrage
            _ => (eigen("", &format!(":root {{ {DUNKEL} }} @media (prefers-color-scheme: light) {{ :root {{ {HELL} }} }}")), false, [0xF8; 3]),
        };
        kern::dunkel::AN.store(dunkel, core::sync::atomic::Ordering::Relaxed);
        let url = if seite.is_empty() { "about:welcome".into() } else { data_url(&seite) };
        let (r, bild) = lauf_mit(&url, 480, 240, 1500, true).expect("Bild");
        kern::dunkel::AN.store(false, core::sync::atomic::Ordering::Relaxed);
        assert_eq!(r, 0);
        let rot = |c: u32| c >> 19 << 3;
        let (grund, text) = if seite.is_empty() {
            let (grund, text) = grund_und_kontrast(&bild, 60..220);
            assert_eq!(rot(grund), if dunkel { 0x10 } else { 0xF0 }, "Startseite, dunkel {dunkel}");
            (grund, text)
        } else {
            let (grund, text) = grund_und_kontrast(&bild, 42..80);
            assert_eq!([rot(grund), rot(grund_und_kontrast(&bild, 86..116).0), rot(grund_und_kontrast(&bild, 126..156).0)], soll, "Fall {fall}");
            (grund, text)
        };
        assert!(text > 7.0, "Fall {fall}: Kontrast {text} auf {grund:06x}");
    }

    /// Rückfallebene, Zeitgrenze: erscheint eine Seite nicht rechtzeitig
    /// (hier: Skript vom Prüfserver kommt erst nach 300 ms, Grenze 1 ms per
    /// NS_RUECKFALL_MS), wird JavaScript für sie abgeschaltet – das Skript
    /// läuft nicht mehr, die Seite lädt ohne JavaScript neu (B10), aus dem
    /// Speicher statt vom Netz, und zeigt ihr `<noscript>`. Y1: Das Skript kommt hier erst nach 2,5 s –
    /// die verlassene Seite lädt es nicht zu Ende, der Cache gibt sie frei.
    #[test]
    fn ohne_js_rueckfall_zeit() {
        c(ohne_js_rueckfall_zeit_innen);
    }

    fn ohne_js_rueckfall_zeit_innen() {
        if im_eigenen_prozess("ohne_js_rueckfall_zeit") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        // gilt nur für diesen Test (i686: alle Tests in einem Prozess)
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_RUECKFALL_MS", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        assert!(c_umgebung("NS_RUECKFALL_MS", "1"));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(pfad.clone());
                let antwort = match pfad.as_str() {
                    "/seite" => "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body style='margin:0;background:white'>\
<noscript><div style='width:200px;height:100px;background:#0000ff'></div></noscript><div id='r'></div>\
<script src='/langsam.js'></script></body></html>"
                        .to_string(),
                    "/langsam.js" => {
                        std::thread::sleep(std::time::Duration::from_millis(2500));
                        "HTTP/1.0 200 OK\r\nContent-Type: text/javascript\r\n\r\n\
document.getElementById('r').innerHTML = '<div style=\"width:200px;height:100px;background:#ff0000\"></div>';"
                            .to_string()
                    }
                    _ => "HTTP/1.0 404 Not Found\r\nContent-Type: text/plain\r\n\r\nweg".to_string(),
                };
                let _ = s.write_all(antwort.as_bytes());
            }
        });
        let verlassen_vorher = verlassene_seiten();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/seite"), 480, 320, 5000, true).expect("Bild");
        assert_eq!(r, 0);
        let a = anfragen.lock().unwrap().clone();
        assert_eq!(ohne_js_rueckfaelle(), 1, "ein Rückfall; Anfragen {a:?}");
        // Y1: die verlassene erste Seite (wartete noch auf ihr Skript) ist frei
        let verlassen = verlassene_seiten() - verlassen_vorher;
        println!("verlassene Seiten freigegeben: {verlassen}");
        assert!(verlassen >= 1, "verlassene, noch ladende Seite freigegeben");
        // das HTML war schon da (ns_llcache_halten), das Skript braucht es nicht mehr
        assert_eq!(a.iter().filter(|p| p.as_str() == "/seite").count(), 1, "Seite aus dem Speicher: {a:?}");
        assert_eq!(a.iter().filter(|p| p.as_str() == "/langsam.js").count(), 1, "Skript einmal geholt: {a:?}");
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        assert_eq!(rot, 0, "Skript lief nicht mehr");
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count();
        // Q2.4: die Meldungsleiste (24 px) liegt über dem oberen Rand der Seite
        assert!(blau >= 200 * 76, "<noscript> der neu geladenen Seite sichtbar ({blau} px)");
        assert_eq!(meldung(), "Seite erschien nicht – ohne JavaScript angezeigt");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste oben im Bild");
    }

    /// Seite auf der Liste „ohne JavaScript“ (Knopf „Ohne JS“, Neuladen):
    /// Skripte laufen nicht, `<noscript>` wird angezeigt.
    #[test]
    fn ohne_js_liste() {
        c(ohne_js_liste_innen);
    }

    fn ohne_js_liste_innen() {
        if im_eigenen_prozess("ohne_js_liste") {
            return;
        }
        ressourcen();
        let html = r#"<html><body style="margin:0;background:white">
<noscript><div style="width:200px;height:100px;background:#0000ff"></div></noscript>
<div id="r"></div>
<script>document.getElementById('r').innerHTML = '<div style="width:200px;height:100px;background:#ff0000"></div>';</script>
</body></html>"#;
        let adresse = data_url(html);
        assert!(ohne_js_setzen(&adresse));
        let (r, bild) = lauf_mit(&adresse, 480, 320, 1500, true).expect("Bild");
        assert_eq!(r, 0);
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count();
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        assert!(blau >= 200 * 100 * 9 / 10 && rot == 0, "blau {blau}, rot {rot}");
    }

    /// Sprengt eine Seite den JavaScript-Speicher, lädt ihr Rechner auch beim
    /// nächsten Start gleich ohne (Guition 25.12.: Jeder Artikel der Wikipedia
    /// lud zweimal). Mit dem Knopf lässt es sich umstellen, und „Verlauf
    /// löschen“ vergisst es.
    #[test]
    fn ohne_js_gemerkt() {
        // (jeder Fall ist ein neuer Start des Browsers, mit demselben Ordner)
        let faelle: [fn(); 3] = [|| ohne_js_gemerkt_innen(0), || ohne_js_gemerkt_innen(1), || ohne_js_gemerkt_innen(2)];
        match std::env::var("NS_FALL").ok().and_then(|f| f.parse::<usize>().ok()) {
            Some(fall) => c(faelle[fall]),
            None => faelle.into_iter().for_each(c),
        }
    }

    /// Ohne WLAN steht die Fehlerseite da; kommt es, lädt die Seite von selbst.
    #[test]
    fn laedt_sobald_das_wlan_da_ist() {
        c(laedt_sobald_innen);
    }

    /// … aber nicht nach einem Formular (die Adresse allein, ohne das
    /// Eingetippte, wäre etwas anderes) und nicht in einem Iframe.
    #[test]
    fn laedt_nach_dem_wlan_kein_formular() {
        c(|| nichts_von_selbst("laedt_nach_dem_wlan_kein_formular", "<form method=post action='@'><input name=a value=1></form><script>document.forms[0].submit()</script>"));
    }

    #[test]
    fn laedt_nach_dem_wlan_kein_iframe() {
        c(|| nichts_von_selbst("laedt_nach_dem_wlan_kein_iframe", "<iframe src='@'></iframe>"));
    }

    fn nichts_von_selbst(name: &str, html: &str) {
        if im_eigenen_prozess_mit(name, &[("NS_TEST_WLAN_NACH_MS", "1200")]) {
            return;
        }
        ressourcen();
        assert!(c_umgebung("NS_TEST_WLAN_NACH_MS", "1200") && c_umgebung("NS_TEST_SCHLAFEN", "1"));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        server.set_nonblocking(true).unwrap();
        let html = html.replace('@', &format!("http://127.0.0.1:{}/", server.local_addr().unwrap().port()));
        let (r, bild) = lauf_mit(&data_url(&format!("<html><body>{html}</body></html>")), 480, 320, 4000, true).expect("Bild");
        c_umgebung("NS_TEST_WLAN_NACH_MS", "");
        c_umgebung("NS_TEST_SCHLAFEN", "");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        assert!(server.accept().is_err(), "von selbst geladen");
    }

    fn laedt_sobald_innen() {
        if im_eigenen_prozess_mit("laedt_sobald_das_wlan_da_ist", &[("NS_TEST_WLAN_NACH_MS", "1200"), ("NS_TEST_SCHLAFEN", "1")]) {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        assert!(c_umgebung("NS_TEST_WLAN_NACH_MS", "1200") && c_umgebung("NS_TEST_SCHLAFEN", "1"));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let _ = s.read(&mut [0u8; 2048]);
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body style='margin:0;background:#0000ff'></body></html>");
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 320, 5000, true).expect("Bild");
        c_umgebung("NS_TEST_WLAN_NACH_MS", "");
        c_umgebung("NS_TEST_SCHLAFEN", "");
        assert_eq!(r, 0);
        assert!(bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count() > 100_000, "Seite nachgeladen");
    }

    fn ohne_js_gemerkt_innen(fall: usize) {
        let ordner = std::env::temp_dir().join("esp32os_ohne_js_gemerkt");
        if fall == 0 && std::env::var_os("NS_EINZELN").is_none() {
            let _ = std::fs::remove_dir_all(&ordner);
            std::fs::create_dir_all(&ordner).unwrap();
        }
        if im_eigenen_prozess_mit("ohne_js_gemerkt", &[("NS_FALL", &fall.to_string())]) {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        assert!(c_umgebung("NS_DATEN_ORDNER", &ordner.to_string_lossy().replace('\\', "/")));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let pfad = String::from_utf8_lossy(&kopf).split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(pfad);
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body style='margin:0;background:white'>\
<noscript><div style='width:200px;height:100px;background:#0000ff'></div></noscript>\
<script>const a = []; while (true) a.push(new Array(1000).fill(1));</script></body></html>");
            }
        });
        let besuch = |pfad: &str| {
            let vorher = ohne_js_rueckfaelle();
            let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}{pfad}"), 480, 320, 4000, true).expect("Bild");
            assert_eq!(r, 0);
            assert!(bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count() >= 200 * 70, "{pfad}: <noscript> sichtbar");
            let mal = anfragen.lock().unwrap().iter().filter(|p| *p == pfad).count();
            (ohne_js_rueckfaelle() - vorher, mal)
        };
        let datei = ordner.join("OhneJS");
        if fall == 0 {
            assert_eq!(besuch("/eins"), (1, 1), "zuerst mit, dann ohne JavaScript (HTML aus dem Speicher)");
            assert_eq!(std::fs::read_to_string(&datei).unwrap(), "-127.0.0.1\n");
            return;
        }
        if fall == 1 {
            assert_eq!(besuch("/zwei"), (0, 1), "gemerkt: gleich ohne");
        }
        let fragen = |adresse: &str, um: bool| {
            let a = std::ffi::CString::new(adresse).unwrap();
            // SAFETY: nullterminierte Adresse; NetSurf läuft gerade nicht.
            unsafe { ns_ohne_js_test_fragen(a.as_ptr(), um) }
        };
        if fall == 2 {
            // Unsinn in der Datei stört nicht
            std::fs::write(&datei, format!("-a.example\nx\n?b.example\n\n-{}\n+c.example\r\n-halb", "l".repeat(90))).unwrap();
            assert_eq!(lauf_mit(&data_url("<html><body>gut</body></html>"), 480, 320, 800, true).expect("Bild").0, 0);
            assert!(fragen("https://a.example/", false) && fragen("https://www.a.example/", false));
            assert!(!fragen("https://b.example/", false) && !fragen("https://halb/", false) && !fragen("https://c.example/", false));
            let _ = std::fs::remove_dir_all(&ordner);
            return;
        }
        let artikel = "https://de.wikipedia.org/wiki/Schweiz";
        assert!(fragen(artikel, false) && fragen("https://wikipedia.org/", false), "bekannt");
        assert!(!fragen("https://meinwikipedia.org/", false) && !fragen("https://wikipedia.org.example/", false) && !fragen("about:blank", false));
        assert!(!fragen(artikel, true), "der Knopf stellt um");
        assert!(!fragen("https://de.wikipedia.org/wiki/Bern", false) && fragen("https://en.wikipedia.org/", false), "für diesen Rechner");
        assert_eq!(std::fs::read_to_string(&datei).unwrap(), "-127.0.0.1\n+de.wikipedia.org\n");
        assert!(fragen(artikel, true) && !fragen("https://de.wikipedia.org/wiki/Bern", false), "zurück: nur diese Seite");
    }

    /// B3: Zwischenspeicher hält die Grenze. Sechs Seiten zu je 700 KB,
    /// zwischenspeicherbar (max-age), per meta refresh nacheinander geladen
    /// – 4,2 MB durch einen Zwischenspeicher mit 2 MB Grenze. Danach liegt
    /// der freigebbare Teil (Seiten ohne Nutzer) innerhalb der Grenze.
    #[test]
    fn zwischenspeicher_grenze() {
        c(zwischenspeicher_grenze_innen);
    }

    fn zwischenspeicher_grenze_innen() {
        if im_eigenen_prozess("zwischenspeicher_grenze") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        const GRENZE: u32 = 2 * 1024 * 1024;
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_CACHE_GRENZE", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        assert!(c_umgebung("NS_CACHE_GRENZE", &GRENZE.to_string()));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(pfad.clone());
                let n: usize = pfad.trim_start_matches("/seite/").parse().unwrap_or(0);
                let weiter = if n < 6 { format!("<meta http-equiv=\"refresh\" content=\"0;url=/seite/{}\">", n + 1) } else { String::new() };
                let fuell = "x".repeat(700 * 1024);
                let html = format!("<html><head>{weiter}</head><body style='margin:0;background:white'><p>Seite {n}</p><!-- {fuell} --></body></html>");
                let antwort = format!(
                    "HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nCache-Control: max-age=3600\r\nContent-Length: {}\r\n\r\n{html}",
                    html.len()
                );
                let _ = s.write_all(antwort.as_bytes());
            }
        });
        // 12 s: unter Volllast (Gesamtlauf 20.12.) reichten 6 s nicht für
        // alle sechs Seiten (je 700 KB über Weiterleitung)
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/seite/1"), 480, 320, 12000, false).expect("Bild");
        assert_eq!(r, 0);
        let a = anfragen.lock().unwrap().clone();
        let seiten = a.iter().filter(|p| p.starts_with("/seite/")).count();
        let (gesamt, grenze, frei) = zwischenspeicher();
        println!("Seiten {seiten}, Zwischenspeicher {gesamt} B, Grenze {grenze} B, freigebbar {frei} B");
        assert!(seiten >= 6, "alle Seiten geladen: {a:?}");
        // NetSurf teilt die Grenze: 25 % Bild-Zwischenspeicher, 75 % für die
        // Quelldaten (llcache) – desktop/netsurf.c
        let quelle = GRENZE - GRENZE / 4;
        assert_eq!(grenze, quelle, "Grenze übernommen");
        assert!(frei <= quelle, "freigebbarer Teil {frei} B über der Grenze {quelle} B");
        // es wurde wirklich aufgeräumt: 6 × 700 KB lagen nicht alle im Speicher
        assert!(gesamt < 6 * 700 * 1024, "Zwischenspeicher {gesamt} B");
    }

    /// B4: Lesezeichen, Verlauf und Adressleiste per Antippen und Tippen
    /// (Eingabe-Skript der Prüf-Fläche): Seite A merken, Link zu B
    /// antippen, in der Adressleiste die Adresse von C tippen, „Liste“
    /// antippen, dort das Lesezeichen A antippen. Danach liegen Lesezeichen
    /// und Adressen im Datenordner.
    #[test]
    fn lesezeichen_verlauf_adressleiste() {
        c(lesezeichen_verlauf_adressleiste_innen);
    }

    fn lesezeichen_verlauf_adressleiste_innen() {
        if im_eigenen_prozess("lesezeichen_verlauf_adressleiste") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_daten_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        // ohne Laufwerk: NetSurfs file:-Abrufer kennt nur Pfade wie /a/b
        // (Windows nimmt sie auf dem aktuellen Laufwerk)
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(pfad.clone());
                let (titel, farbe, mehr) = match pfad.as_str() {
                    "/a" => ("Seite A", "#00ff00", "<a href='/b' style='display:block;width:300px;height:60px;background:#0000ff'></a>"),
                    "/b" => ("Seite B", "#ffff00", ""),
                    "/c" => ("Seite C", "#00ffff", ""),
                    _ => ("weg", "#ff0000", ""),
                };
                let html = format!(
                    "<html><head><title>{titel}</title></head><body style='margin:0;background:white'>\
                     <div style='width:200px;height:100px;background:{farbe}'></div><div style='height:30px'></div>{mehr}</body></html>"
                );
                let antwort = format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len());
                let _ = s.write_all(antwort.as_bytes());
            }
        });
        // NS_SKRIPT_KUERZEN=n: nur die ersten n Schritte (Fehlersuche).
        // Stern (merken) – Link zu B – Adressleiste antippen (markiert alles)
        // und Adresse von C tippen – Menü (ohne Kern: gleich die Liste)
        let auf = |ms: u32, name: &str| {
            let (x, y) = knopf(name, 800);
            format!("{ms}:{x}:{y}")
        };
        let schritte = [
            auf(1000, "stern"),
            "1500:150:170".to_string(),
            auf(2500, "adresse"),
            format!("2800:T:http://127.0.0.1:{port}/c\\n"),
            // zweite Eingabe gleich danach: ersetzt die Adresse ebenso
            auf(3500, "adresse"),
            format!("3700:T:http://127.0.0.1:{port}/d\\n"),
            auf(4500, "menue"),
        ];
        let n = std::env::var("NS_SKRIPT_KUERZEN").ok().and_then(|v| v.parse().ok()).unwrap_or(schritte.len());
        let skript = schritte[..n.min(schritte.len())].join(";");
        assert!(c_umgebung("NS_TEST_EINGABE", &skript));
        // 32 Bit: das Menü ist ein Fenster des Systems und wartet auf eine
        // Wahl – ersten Eintrag antippen (Lesezeichen und Verlauf)
        #[cfg(target_pointer_width = "32")]
        std::thread::spawn(|| {
            for _ in 0..1500 {
                if let Some((x, y)) = kern::fenster::knopf_mitte("netsurf_test", 10) {
                    kern::sys::eingabe::maus(x, y, 1);
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    kern::sys::eingabe::maus(x, y, 0);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        });
        // Eine Zone, in der weder UTC noch die Uhr des PCs dieselbe Zeit zeigt
        kern::zeit::zone_setzen(19_800, false);
        let jetzt = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let von = jetzt();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 800, 480, 6000, false).expect("Bild");
        assert_eq!(r, 0);
        let zeiten: Vec<String> = (von / 60..=jetzt() / 60).map(|m| m + 330).map(|m| format!(" {:02}:{:02}<", m / 60 % 24, m % 60)).collect();
        kern::zeit::zone_setzen(3600, true);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        // ohne Werkzeugleiste (die Adresszeile kann lokale Pfade zeigen)
        let oben = 42 * bild.breite as usize;
        std::fs::write(dir.join("b4_pc_liste.png"), spatz::image::encode_png(bild.breite, bild.hoehe - 42, &bild.px[oben..])).unwrap();
        let a = anfragen.lock().unwrap().clone();
        println!("Anfragen {a:?}");
        let liste = std::fs::read_to_string(ordner.join("liste.html")).expect("liste.html");
        println!("{liste}");
        assert!(a.iter().any(|p| p == "/b"), "Link angetippt: {a:?}");
        assert!(a.iter().any(|p| p == "/c"), "Adressleiste: {a:?}");
        if n >= 5 {
            assert!(a.iter().any(|p| p == "/d"), "zweite Eingabe in der Adressleiste: {a:?}");
        }
        if n < schritte.len() {
            return;
        }
        // Liste: Lesezeichen A, Verlauf neueste zuerst C, B, A
        let (lz, verlauf) = liste.split_once("<h2>Verlauf</h2>").expect("Abschnitt Verlauf");
        assert!(lz.contains(&format!("127.0.0.1:{port}/a\">Seite A")), "Lesezeichen A: {lz}");
        let pos = |t: &str| verlauf.find(t).unwrap_or(usize::MAX);
        assert!(pos("Seite C") < pos("Seite B") && pos("Seite B") < pos("Seite A") && pos("Seite A") != usize::MAX, "Verlauf: {verlauf}");
        assert!(zeiten.iter().any(|z| verlauf.contains(z)), "Ortszeit {zeiten:?}: {verlauf}");
        // gespeichert beim Beenden
        let datei = std::fs::read_to_string(ordner.join("Lesezeichen")).expect("Datei Lesezeichen");
        assert!(datei.contains(&format!("127.0.0.1:{port}/a")), "{datei}");
        assert!(ordner.join("Adressen").exists(), "Datei Adressen");

        // zweiter Start (eigener Prozess, NetSurf startet nur einmal je
        // Prozess): Liste aus den gespeicherten Dateien, Lesezeichen A
        // antippen → Seite A. Nur 64 Bit – i686 hat alle Tests in einem
        // Programm.
        if cfg!(target_pointer_width = "64") {
            anfragen.lock().unwrap().clear();
            let aus = std::process::Command::new(std::env::current_exe().expect("Testprogramm"))
                .args(["tests::lesezeichen_zweiter_start", "--exact", "--test-threads=1", "--nocapture"])
                .env("NS_EINZELN", "1")
                .env("NS_ZWEITER_ORDNER", ohne_lw(&ordner.to_string_lossy()))
                .env("NS_ZWEITER_PORT", port.to_string())
                .output()
                .expect("Kindprozess");
            let text = format!("{}{}", String::from_utf8_lossy(&aus.stdout), String::from_utf8_lossy(&aus.stderr));
            assert!(aus.status.success() && text.contains("1 passed"), "zweiter Start:\n{text}");
            let a = anfragen.lock().unwrap().clone();
            assert!(a.iter().any(|p| p == "/a"), "Lesezeichen geöffnet: {a:?}");
        }
        let ohne_ordner = |n: &str| std::fs::read_to_string(ordner.join(n)).unwrap_or_default();
        if cfg!(target_pointer_width = "64") {
            // dritter Start: beides löschen (Verlauf mit Rückfrage)
            assert!(ohne_ordner("Adressen").contains(&port.to_string()));
            let aus = std::process::Command::new(std::env::current_exe().expect("Testprogramm"))
                .args(["tests::lesezeichen_loeschen", "--exact", "--test-threads=1", "--nocapture"])
                .env("NS_EINZELN", "1")
                .env("NS_ZWEITER_ORDNER", ohne_lw(&ordner.to_string_lossy()))
                .output()
                .expect("Kindprozess");
            let text = format!("{}{}", String::from_utf8_lossy(&aus.stdout), String::from_utf8_lossy(&aus.stderr));
            assert!(aus.status.success() && text.contains("1 passed"), "Löschen:\n{text}");
            for n in ["Lesezeichen", "Adressen", "liste.html"] {
                assert!(!ohne_ordner(n).contains(&format!("127.0.0.1:{port}")) && ordner.join(n).exists(), "{n}: {}", ohne_ordner(n));
            }
        }
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Adressleiste: Antippen markiert die Adresse. Woanders hingetippt, steht
    /// sie wieder da; Tippen ersetzt sie; ein zweiter Tipp oder ein Pfeil setzt
    /// die Schreibmarke.
    #[test]
    fn adressfeld_markieren() {
        c(adressfeld_markieren_innen);
    }

    fn adressfeld_markieren_innen() {
        if im_eigenen_prozess("adressfeld_markieren") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&kopf).split_whitespace().nth(1).unwrap_or("/").to_string());
                let html = "<html><body style='margin:0;background:white'>Seite</body></html>";
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len()).as_bytes());
            }
        });
        let feld = |ms: u32| format!("{ms}:500:20");
        let schritte = [
            feld(1000),
            // doch nicht: Zeichen getippt, dann in die Seite
            "1300:T:xyz".into(),
            "1600:400:300".into(),
            // die Adresse ist wieder da und ganz markiert: Eingabetaste
            feld(1900),
            "2100:T:\\n".into(),
            // zweiter Tipp: Schreibmarke ans Ende
            feld(3000),
            feld(3300),
            "3500:T:neu\\n".into(),
            // Rücktaste löscht alles
            feld(4500),
            format!("4700:T:\\bhttp://127.0.0.1:{port}/c\\n"),
            // Pfeil nach rechts: ans Ende
            feld(5700),
            "5900:T:\\rz\\n".into(),
        ];
        let n = nur_schritte().unwrap_or(schritte.len());
        assert!(c_umgebung("NS_TEST_EINGABE", &schritte[..n].join(";")));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 800, 480, if n < schritte.len() { 1900 } else { 7000 }, false).expect("Bild");
        assert_eq!(r, 0);
        if zeigen(&bild, &format!("adressfeld_{n}")) {
            return;
        }
        let a: Vec<String> = anfragen.lock().unwrap().iter().filter(|p| !p.contains("favicon")).cloned().collect();
        assert_eq!(a, ["/a", "/a", "/aneu", "/c", "/cz"]);
    }

    /// Teil von `lesezeichen_verlauf_adressleiste` (zweiter Start, eigener
    /// Prozess); allein aufgerufen tut er nichts.
    #[test]
    fn lesezeichen_zweiter_start() {
        c(lesezeichen_zweiter_start_innen);
    }

    fn lesezeichen_zweiter_start_innen() {
        let (Ok(ordner), Ok(port)) = (std::env::var("NS_ZWEITER_ORDNER"), std::env::var("NS_ZWEITER_PORT")) else {
            return;
        };
        ressourcen();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ordner));
        // „Liste“ antippen, dann das erste Lesezeichen (Seite A)
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:778:20;2500:300:167"));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/c"), 800, 480, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        let oben = 42 * bild.breite as usize;
        std::fs::write(dir.join("b4_pc_aus_liste.png"), spatz::image::encode_png(bild.breite, bild.hoehe - 42, &bild.px[oben..])).unwrap();
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        assert!(gruen >= 200 * 100 * 9 / 10, "Seite A aus der Liste geöffnet: grün {gruen}");
    }

    /// Teil von `lesezeichen_verlauf_adressleiste` (dritter Start): Lesezeichen
    /// entfernen, Verlauf leeren; `NS_ZEIGEN` = nach so vielen Tipps aufhören.
    #[test]
    fn lesezeichen_loeschen() {
        c(lesezeichen_loeschen_innen);
    }

    fn lesezeichen_loeschen_innen() {
        let Ok(ordner) = std::env::var("NS_ZWEITER_ORDNER") else {
            return;
        };
        ressourcen();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ordner));
        assert!(c_umgebung("LANGUAGE", "de"));
        let n = nur_schritte().unwrap_or(5);
        // Menü (Liste), Entfernen, Löschen, Löschen
        let schritte = ["800:778:20", "1800:730:160", "2800:730:200", "3800:730:220"];
        assert!(c_umgebung("NS_TEST_EINGABE", &schritte[..n.min(schritte.len())].join(";")));
        let (r, bild) = lauf_mit("about:blank", 800, 480, 800 + 1000 * n as i32, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, &format!("loeschen_{n}"));
    }

    /// Der Stern sagt, was er getan hat, auch über einer Fehlerleiste: So
    /// verschwindet das Lesezeichen auf eine Seite, die es nicht mehr gibt.
    #[test]
    fn stern_antwortet() {
        c(stern_antwortet_innen);
    }

    fn stern_antwortet_innen() {
        if im_eigenen_prozess("stern_antwortet") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("LANGUAGE", "de"));
        // ein Port, an dem niemand horcht
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let auf = |ms: u32, name: &str| {
            let (x, y) = knopf(name, 800);
            format!("{ms}:{x}:{y}")
        };
        let schritte = [auf(800, "stern"), auf(1200, "adresse"), format!("1300:T:http://127.0.0.1:{port}/\\n"), auf(5000, "stern"), auf(5600, "stern")];
        assert!(c_umgebung("NS_TEST_EINGABE", &schritte.join(";")));
        let (r, bild) = lauf_mit("about:blank", 800, 480, 6200, false).expect("Bild");
        assert_eq!(r, 0);
        let m = meldungen();
        println!("{m}");
        let mut ab = 0;
        for t in ["Diese Seite lässt sich nicht merken", "Fehler", "Lesezeichen gespeichert", "Lesezeichen entfernt"] {
            ab += m[ab..].find(t).unwrap_or_else(|| panic!("Leiste zeigt {t:?}: {m}")) + t.len();
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b4_pc_stern.png"), ohne_adresse(&bild)).unwrap();
    }

    /// Seite aus drei Blöcken (rot, grün, blau, je 400 × 300) für B5
    fn b5_seite() -> String {
        data_url(
            "<html><body style='margin:0;background:white'>\
             <div style='width:400px;height:300px;background:#ff0000'></div>\
             <div style='width:400px;height:300px;background:#00ff00'></div>\
             <div style='width:400px;height:300px;background:#0000ff'></div>\
             <div style='height:600px'></div></body></html>",
        )
    }

    /// Alle Texte der Meldungsleiste, einer je Zeile.
    fn meldungen() -> String {
        unsafe extern "C" {
            fn ns_meldung_verlauf() -> *const core::ffi::c_char;
        }
        // SAFETY: nullterminierter Text aus c/meldung.c, NetSurf läuft nicht mehr.
        unsafe { std::ffi::CStr::from_ptr(ns_meldung_verlauf()) }.to_string_lossy().into_owned()
    }

    /// Zum Nachsehen: `NS_ZEIGEN` = so viele Schritte einer Eingabe ausführen,
    /// das Bild danach steht in `target`.
    fn nur_schritte() -> Option<usize> {
        std::env::var("NS_ZEIGEN").ok()?.parse().ok()
    }

    fn zeigen(bild: &Bild, name: &str) -> bool {
        if nur_schritte().is_some() {
            let ziel = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../target/{name}.png"));
            std::fs::write(ziel, spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        }
        nur_schritte().is_some()
    }

    /// PNG des Bildes, Adressfeld weiss (Prüfserver mit wechselndem Port –
    /// das Erwartungsbild soll sich nicht bei jedem Lauf ändern).
    fn ohne_adresse(bild: &Bild) -> Vec<u8> {
        let mut px = bild.px.clone();
        let b = bild.breite as usize;
        for y in 3..37.min(bild.hoehe as usize) {
            for x in 134..(b.saturating_sub(134)) {
                px[y * b + x] = 0xFF_FFFF;
            }
        }
        // Statuszeile (zeigt beim Zeigen auf Links die Adresse)
        let h = bild.hoehe as usize;
        for y in h.saturating_sub(17)..h {
            for x in 0..b.saturating_sub(270) {
                px[y * b + x] = 0xDD_DDDD;
            }
        }
        spatz::image::encode_png(bild.breite, bild.hoehe, &px)
    }

    fn b5_farbe(bild: &Bild, x: usize, y: usize) -> u32 {
        bild.px[y * bild.breite as usize + x] & 0xFF_FFFF
    }

    /// B5: Wischen scrollt um den Fingerweg (300 px → oben grün, darunter
    /// blau); mit dem alten festen Schritt (100 px) stünde oben noch Rot.
    #[test]
    fn touch_scrollen() {
        c(touch_scrollen_innen);
    }

    fn touch_scrollen_innen() {
        if im_eigenen_prozess("touch_scrollen") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        // drei Wischbewegungen 120 + 120 + 60 px (Pixel werden gesammelt)
        assert!(c_umgebung("NS_TEST_EINGABE", "800:S:120:200:200;850:S:120:200:200;900:S:60:200:200"));
        let (r, bild) = lauf_mit(&b5_seite(), 800, 480, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b5_pc_gescrollt.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        // Seitenbereich beginnt unter der Werkzeugleiste (y = 40)
        assert_eq!(b5_farbe(&bild, 100, 50), 0x00_FF00, "oben grün (300 px gescrollt)");
        assert_eq!(b5_farbe(&bild, 100, 340), 0x00_00FF, "darunter blau");
    }

    /// H4: Prüffläche in Gerätepunkten. Die Aufteilung der Seite bleibt, die
    /// Kanten der Blöcke liegen auf denen des Massstabs.
    fn in_geraetepunkten(name: &str, mass: kern::mass::Mass) {
        if im_eigenen_prozess(name) {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                kern::mass::display_setzen(kern::mass::Mass::EINS);
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        kern::mass::display_setzen(mass);
        // 37 Punkte gerollt: noch 263 Zeilen Rot, dann Grün
        assert!(c_umgebung("NS_TEST_EINGABE", "800:S:37:200:200"));
        let (r, bild) = lauf_mit(&b5_seite(), 800, 480, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        let k = |x: i32| mass.kante(x) as usize;
        assert_eq!((bild.breite, bild.hoehe), (k(800), k(480)));
        assert_eq!(b5_farbe(&bild, k(400) - 1, k(100)), 0xFF_0000, "letzte Spalte des Blocks");
        assert_eq!(b5_farbe(&bild, k(400), k(100)), 0xFF_FFFF, "daneben Weiss");
        // die Seite beginnt unter der Werkzeugleiste (y = 40)
        let gruen = k(40) + k(300) - k(37);
        assert_eq!(b5_farbe(&bild, k(100), k(40) + 1), 0xFF_0000, "oben Rot");
        assert_eq!(b5_farbe(&bild, k(100), gruen - 1), 0xFF_0000, "letzte rote Zeile");
        assert_eq!(b5_farbe(&bild, k(100), gruen), 0x00_FF00, "erste grüne Zeile");
    }

    #[test]
    fn geraetepunkte_fuenf_viertel() {
        c(|| in_geraetepunkten("geraetepunkte_fuenf_viertel", kern::mass::Mass::FUENF_VIERTEL));
    }

    #[test]
    fn geraetepunkte_zwei() {
        c(|| in_geraetepunkten("geraetepunkte_zwei", kern::mass::Mass::ZWEI));
    }

    /// B5: Pinch-Zoom verdoppelt die Seite (roter Block reicht bis x 800).
    #[test]
    fn touch_zoomen() {
        c(touch_zoomen_innen);
    }

    fn touch_zoomen_innen() {
        if im_eigenen_prozess("touch_zoomen") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_TEST_EINGABE", "800:Z:200"));
        let (r, bild) = lauf_mit(&b5_seite(), 800, 480, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b5_pc_gezoomt.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        // ohne Zoom wäre bei x 600 Weiss (Block 400 breit)
        assert_eq!(b5_farbe(&bild, 600, 100), 0xFF_0000, "rot bis über x 600 (Faktor 2)");
        assert_eq!(meldungen().lines().last(), Some("Zoom 200 %"));
    }

    /// Vergrössert ist der Text so breit wie sein Kasten: Wörter kleben nicht
    /// aneinander und klaffen nicht.
    #[test]
    fn zoom_wortabstand_125() {
        c(|| zoom_wortabstand("zoom_wortabstand_125", 125));
    }

    #[test]
    fn zoom_wortabstand_200() {
        c(|| zoom_wortabstand("zoom_wortabstand_200", 200));
    }

    fn zoom_wortabstand(name: &str, zoom: u32) {
        if im_eigenen_prozess(name) {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                kern::mass::display_setzen(kern::mass::Mass::EINS);
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        kern::mass::display_setzen(kern::mass::Mass::ZWEI);
        let seite = data_url("<html><body style='margin:0'><span style='background:#0f0'>Handhabung handhabung handhabung mm</span></body></html>");
        assert!(c_umgebung("NS_TEST_EINGABE", &format!("500:Z:{zoom}")));
        // (nach der Meldung „Zoom … %“)
        let (r, bild) = lauf_mit(&seite, 800, 480, 6000, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, name);
        let letzte = |f: &dyn Fn(u32) -> bool| (0..1590).rev().find(|&x| (50..100).any(|y| f(seite_farbe(&bild, x, y)))).unwrap_or(0);
        let (kasten, text) = (letzte(&|f| f == 0x00_FF00), letzte(&|f| f >> 8 & 0xFF < 0x60));
        assert!(kasten.abs_diff(text) <= 10 && text > 600, "Text bis {text}, Kasten bis {kasten}");
    }

    /// Fast zurückgezoomt rastet bei 100 % ein; deutlich daneben bleibt.
    #[test]
    fn zoom_rastet_ein() {
        c(zoom_rastet_ein_innen);
    }

    fn zoom_rastet_ein_innen() {
        if im_eigenen_prozess("zoom_rastet_ein") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_TEST_EINGABE", "800:Z:200;1500:Z:60;2200:Z:87"));
        let (r, bild) = lauf_mit(&b5_seite(), 800, 480, 3000, false).expect("Bild");
        assert_eq!(r, 0);
        let m: Vec<String> = meldungen().lines().filter(|z| z.starts_with("Zoom")).map(str::to_string).collect();
        assert_eq!(m, ["Zoom 200 %", "Zoom 120 %", "Zoom 100 %"]);
        assert_eq!([b5_farbe(&bild, 398, 200), b5_farbe(&bild, 402, 200)], [0xFF_0000, 0xFF_FFFF], "Block genau 400 breit");
    }

    /// B6: Formularfeld antippen → die Schreibmarke meldet den Fokus samt
    /// Lage an die Bildschirmtastatur; Text tippen, Eingabetaste schickt das
    /// Formular ab.
    #[test]
    fn formular_tastatur() {
        c(formular_tastatur_innen);
    }

    fn formular_tastatur_innen() {
        if im_eigenen_prozess("formular_tastatur") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(pfad.clone());
                let html = if pfad == "/" {
                    "<html><body style='margin:0;background:white'><form action='/suche' method='get'>\
                     <input name='q' style='width:300px;height:40px;font-size:24px'></form></body></html>"
                        .to_string()
                } else {
                    "<html><body style='margin:0;background:#00ff00'>Ergebnis</body></html>".to_string()
                };
                let antwort = format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len());
                let _ = s.write_all(antwort.as_bytes());
            }
        });
        tastatur_meldungen();
        // Feld (Seite 0..300 × 0..40, unter der Werkzeugleiste ab y 40)
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:100:60;1400:T:abc\\n"));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3000, false).expect("Bild");
        assert_eq!(r, 0);
        let a = anfragen.lock().unwrap().clone();
        let m = tastatur_meldungen();
        println!("Anfragen {a:?}\nTastatur {m:?}");
        assert!(a.iter().any(|p| p == "/suche?q=abc"), "Formular abgeschickt: {a:?}");
        let an = m.iter().find(|e| e.0).expect("Fokus an gemeldet");
        assert!(an.2 >= 40 && an.2 <= 40 + 45 && an.3 > 0, "Lage im Feld: {an:?}");
        assert!(m.iter().any(|e| !e.0), "Fokus wieder abgegeben: {m:?}");
    }

    /// B8: JPEG (progressiv, B0b) und PNG mit Transparenz in einer Seite –
    /// über den Dekoder des Systems (c/bild.c). Das JPEG wird auf die halbe
    /// Grösse gezeichnet, durch das PNG scheint der grüne Hintergrund.
    #[test]
    fn bilder_jpeg_png() {
        c(bilder_jpeg_png_innen);
    }

    fn bilder_jpeg_png_innen() {
        if im_eigenen_prozess("bilder_jpeg_png") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
        let jpeg = std::fs::read(ordner.join("progressiv.jpg")).expect("progressiv.jpg");
        let png = std::fs::read(ordner.join("transparent.png")).expect("transparent.png");
        assert_eq!(jpeg.get(..2), Some(&[0xFF, 0xD8][..]));
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (typ, inhalt): (&str, Vec<u8>) = match pfad.as_str() {
                    "/p.jpg" => ("image/jpeg", jpeg.clone()),
                    "/t.png" => ("image/png", png.clone()),
                    _ => (
                        "text/html",
                        b"<html><body style='margin:0;background:#00ff00'>\
                          <img src='/p.jpg' width='320' height='240' style='display:block'>\
                          <img src='/t.png' style='display:block'></body></html>"
                            .to_vec(),
                    ),
                };
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\n\r\n", inhalt.len()).as_bytes());
                let _ = s.write_all(&inhalt);
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3000, false).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b8_pc_bilder.png"), ohne_adresse(&bild)).unwrap();
        // Bildpunkt als (r, g, b) aus 0x00RRGGBB
        let rgb = |x: usize, y: usize| {
            let p = bild.px[y * bild.breite as usize + x];
            ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF)
        };
        // Seite ab y = 40; JPEG halb so gross: rotes Feld (8..32), blaues
        // (64..88), Sonne um (246, 57)
        let (r0, g0, b0) = rgb(20, 40 + 20);
        assert!(r0 > 180 && g0 < 80 && b0 < 80, "rotes Feld im JPEG: {:?}", (r0, g0, b0));
        let (r1, g1, b1) = rgb(76, 40 + 20);
        assert!(b1 > 180 && r1 < 80 && g1 < 100, "blaues Feld im JPEG: {:?}", (r1, g1, b1));
        let (r2, g2, b2) = rgb(246, 40 + 57);
        assert!(r2 > 200 && g2 > 160 && b2 < 120, "Sonne im JPEG: {:?}", (r2, g2, b2));
        // PNG darunter (ab y = 280): Ecke durchsichtig → Grün, Rechteck blau
        assert_eq!(rgb(4, 284), (0, 255, 0), "Hintergrund scheint durchs PNG");
        let (r3, g3, b3) = rgb(50, 280 + 40);
        assert!(b3 > 180 && r3 < 100, "blaues Rechteck im PNG: {:?}", (r3, g3, b3));
    }

    /// WebP in einer Seite: verlustbehaftet (unter falschem Typ geliefert,
    /// erkannt am Inhalt) und verlustfrei mit durchsichtigem Rand.
    #[test]
    fn bilder_webp() {
        c(|| {
            if im_eigenen_prozess("bilder_webp") {
                return;
            }
            use std::io::{Read, Write};
            ressourcen();
            let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kolibri/tests/webp_bilder");
            let [foto, kreis] = ["foto.webp", "kreis.webp"].map(|n| std::fs::read(ordner.join(n)).expect(n));
            let soll = kolibri::dekoder::dekodieren(&foto).expect("WebP").1.remove(0);
            assert_eq!((soll.w, soll.h), (400, 300));
            let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
            let port = server.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for mut s in server.incoming().flatten() {
                    let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                    while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).is_ok_and(|n| n == 1) {
                        kopf.push(b[0]);
                    }
                    let (typ, inhalt): (&str, &[u8]) = match String::from_utf8_lossy(&kopf).split_whitespace().nth(1).unwrap_or("/") {
                        "/f.jpg" => ("image/jpeg", &foto),
                        "/k.webp" => ("image/webp", &kreis),
                        _ => (
                            "text/html",
                            b"<html><body style='margin:0;background:#00ff00'><img src='/f.jpg' style='display:block'>\
                              <picture><source srcset='/k.webp' type='image/webp'><img src='/k.webp' style='display:block'></picture></body></html>",
                        ),
                    };
                    let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\n\r\n", inhalt.len()).as_bytes());
                    let _ = s.write_all(inhalt);
                }
            });
            let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3000, false).expect("Bild");
            assert_eq!(r, 0);
            // Seite ab y = 40; die Farben des Schirms sind gröber (RGB565)
            let nah = |x: usize, y: usize, soll: u32| {
                let ist = bild.px[y * bild.breite as usize + x];
                let gut = [16, 8, 0].iter().all(|s| (ist >> s & 255).abs_diff(soll >> s & 255) <= 10);
                assert!(gut, "({x}, {y}): {ist:06X} statt {soll:06X}");
            };
            for (x, y) in [(10, 10), (200, 150), (390, 20), (30, 290), (333, 222)] {
                nah(x, 40 + y, soll.px[y * 400 + x]);
            }
            // Kreis 64 × 48 darunter: Ecke durchsichtig, Mitte rot
            nah(2, 40 + 300 + 2, 0x00FF00);
            nah(32, 40 + 300 + 24, 0xE02020);
        });
    }

    /// Bilder ohne `src`: nur `<source>`, nur `srcset`, nur `data-src` oder
    /// ein Platzhalter davor. Ein echtes `src` bleibt.
    #[test]
    fn bilder_ohne_src() {
        c(|| {
            if im_eigenen_prozess("bilder_ohne_src") {
                return;
            }
            ressourcen();
            let leer = bild_url(40, 20, 0xFF_0000);
            let faelle: Vec<String> = [
                "<picture><source srcset='@g'><img alt=x></picture>",
                "<picture><source type='image/avif' srcset='@b'><source media='(max-width:1px)' srcset='@b'><source srcset='@g'><img alt=x></picture>",
                "<img alt=x srcset='@g'>",
                "<img alt=x data-src='@g'>",
                "<img alt=x src='@leer' data-src='/g.svg'>",
                "<img alt=x src='@leer' loading=lazy data-srcset='/b.svg 100w, /g.svg 600w, /b.svg 2000w'>",
                "<img alt=x src='/g.svg' srcset='/b.svg 600w'>",
                // Steht in `src` die grösste der Liste, genügt eine kleinere
                "<img alt=x src='/r.svg?a=1,2' srcset='/r.svg 320w, /g.svg 750w, /b.svg 1920w, /r.svg?a=1,2 3840w'>",
                "<img alt=x src='/g.svg' srcset='/b.svg 320w, /g.svg 750w, /b.svg 1920w'>",
                "<img alt=x src='/g.svg' srcset='/b.svg 1x, /g.svg 2x'>",
                "<img alt=x src='@leer'>",
            ]
            .iter()
            .map(|f| f.replace("'@g'", "/g.svg").replace("'@b'", "/b.svg").replace("@leer", &leer))
            .collect();
            static SEITE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            let zeilen: String = faelle.iter().enumerate().map(|(i, f)| format!("<div style='position:absolute;top:{}px'>{f}</div>", i * 30)).collect();
            SEITE.set(format!("<html><head><style>body {{ margin: 0 }} img {{ display: block; width: 40px; height: 20px }}</style></head><body>{zeilen}</body></html>")).unwrap();
            let port = pruefserver(|pfad| {
                let svg = |f: &str| (200, "Content-Type: image/svg+xml\r\n", format!("<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><rect width='40' height='20' fill='{f}'/></svg>"));
                match pfad {
                    "/g.svg" => svg("#00ff00"),
                    "/b.svg" => svg("#0000ff"),
                    _ => (200, "Content-Type: text/html\r\n", SEITE.get().unwrap().clone()),
                }
            });
            let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 430, 3000, false).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "bilder_ohne_src");
            let ist: Vec<u32> = (0..faelle.len()).map(|i| bild.px[(40 + i * 30 + 10) * bild.breite + 20] & 0xFF_FFFF).collect();
            let mut soll = vec![0x00_FF00; faelle.len() - 1];
            soll.push(0xFF_0000);
            assert_eq!(ist, soll, "{ist:06X?}");
        });
    }

    /// Das Stylesheet mit den eigenen Eigenschaften kommt nach denen, die sie
    /// brauchen.
    #[test]
    fn eigenschaften_kommen_spaeter() {
        c(|| {
            if im_eigenen_prozess("eigenschaften_kommen_spaeter") {
                return;
            }
            ressourcen();
            let port = pruefserver(|pfad| {
                let css = |t: &str| (200, "Content-Type: text/css\r\n", t.to_string());
                match pfad {
                    "/spaet.css" => {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        css(":root { --f: #0f0; --h: 30px }")
                    }
                    "/frueh.css" => css(".a { background: var(--f); height: var(--h) } .b { background: var(--f, #f00); height: 20px } .c { background: var(--nie, #00f); height: 20px }"),
                    _ => (
                        200,
                        "Content-Type: text/html\r\n",
                        "<html><head><style>body { margin: 0 }</style><link rel=stylesheet href='/spaet.css'><link rel=stylesheet href='/frueh.css'></head><body><div class=a></div><div class=b></div><div class=c></div></body></html>".into(),
                    ),
                }
            });
            let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 480, 340, 3000, false).expect("Bild");
            assert_eq!(r, 0);
            zeigen(&bild, "eigenschaften_kommen_spaeter");
            let ist = [5, 25, 40, 60].map(|y| bild.px[(40 + y) * bild.breite + 20] & 0xFF_FFFF);
            assert_eq!(ist, [0x00_FF00, 0x00_FF00, 0x00_FF00, 0x00_00FF], "{ist:06X?}");
        });
    }

    /// Y1: passt ein Bild in voller Grösse nicht in den Speicher, wird es
    /// beim Dekodieren verkleinert (JPEG in der IDCT, PNG zeilenweise) und
    /// auf die Bitmap gemittelt – das Ergebnis gleicht dem schnellen Weg.
    /// Reicht auch das nicht (Budget 1 KB), kommt -3 (Speicher).
    #[test]
    fn bild_verkleinert_dekodiert_bei_knappem_speicher() {
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
        let kolibri = |name: &str| format!("../../../kolibri/tests/{name}");
        for (datei, t) in [
            ("foto.jpg".to_string(), 2u32),
            ("progressiv.jpg".to_string(), 2),
            ("foto.jpg".to_string(), 3),
            ("transparent.png".to_string(), 2),
            (kolibri("webp_bilder/foto.webp"), 2),
            // K356: vorher fehlten GIF und BMP dann ganz
            (kolibri("bilder/gif_ein.gif"), 2),
            (kolibri("bilder/bmp_24.bmp"), 3),
        ] {
            let d = std::fs::read(ordner.join(&datei)).expect("Testbild");
            let (w, h) = kolibri::dekoder::masse(&d).expect("Masse");
            let (bw, bh) = (w.div_ceil(t), h.div_ceil(t));
            let zeile = bw as usize * 4;
            let mut schnell = vec![0u8; zeile * bh as usize];
            let mut klein = vec![0u8; zeile * bh as usize];
            let r1 = dekodieren_in(&d, &mut schnell, (bw, bh), zeile, t, [0, 1, 2, 3], true, u64::MAX);
            // Budget unter dem der vollen Grösse (4 Byte je Punkt): erzwingt
            // 1/2 oder kleiner
            let budget = 2 * u64::from(w) * u64::from(h) + 256 * 1024;
            let r2 = dekodieren_in(&d, &mut klein, (bw, bh), zeile, t, [0, 1, 2, 3], false, budget);
            assert!(r1 >= 0 && r2 == r1, "{datei}/{t}: schnell {r1}, verkleinert {r2}");
            let abw: u64 = schnell.iter().zip(&klein).map(|(&a, &b)| u64::from(a.abs_diff(b))).sum();
            let mittel = abw as f64 / schnell.len() as f64;
            println!("{datei} ({w}×{h}, Teiler {t}): mittlere Abweichung {mittel:.2}");
            assert!(mittel < 12.0, "{datei}/{t}: verkleinert weicht ab ({mittel:.2})");
            let r3 = dekodieren_in(&d, &mut klein, (bw, bh), zeile, t, [0, 1, 2, 3], false, 1024);
            assert_eq!(r3, -3, "{datei}: zu wenig Speicher gemeldet");
            // Ein gewöhnliches JPEG kommt mit zwei Blockreihen aus, auch in
            // voller Grösse; ein progressives braucht die Werte aller Blöcke
            if datei.ends_with(".jpg") {
                let genug = if datei == "foto.jpg" { 100_000 } else { 7 * u64::from(w) * u64::from(h) + 100_000 };
                let (mut soll, mut ganz) = (vec![0u8; (w * h * 4) as usize], vec![0u8; (w * h * 4) as usize]);
                assert_eq!(dekodieren_in(&d, &mut soll, (w, h), w as usize * 4, 1, [2, 1, 0, 3], true, 0), 1);
                assert_eq!(dekodieren_in(&d, &mut ganz, (w, h), w as usize * 4, 0, [2, 1, 0, 3], false, genug), 1, "{datei}");
                assert!(soll == ganz, "{datei}: zeilenweise anders");
            }
        }
    }

    /// K351: Zeilenweise von der JPEG-Einheit (hier nachgestellt) kommt
    /// dasselbe in die Bitmap wie auf dem schnellen Weg, auch verkleinert.
    /// Was sie nicht kann, rechnet die Software.
    #[test]
    fn jpeg_einheit_schreibt_gleich_in_die_bitmap() {
        kolibri::dekoder::jpeg_hw_zeilen_setzen(|d, aus| {
            let b = kolibri::dekoder::jpeg_software(d).expect("Testbild");
            // wie die Einheit: Progressives lehnt sie ab
            let geht = !d.windows(2).any(|p| p == [0xFF, 0xC2]);
            if geht {
                b.px.chunks(b.w as usize).enumerate().for_each(|(y, z)| aus(y as u32, z));
            }
            geht
        });
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
        for (datei, geht) in [("foto.jpg", true), ("progressiv.jpg", false)] {
            let d = std::fs::read(ordner.join(datei)).expect("Testbild");
            let (w, h) = kolibri::dekoder::masse(&d).expect("Masse");
            for t in [1u32, 2, 3, 7] {
                let (bw, bh) = (w.div_ceil(t), h.div_ceil(t));
                let zeile = bw as usize * 4 + 8;
                let (mut soll, mut ist) = (vec![7u8; zeile * bh as usize], vec![7u8; zeile * bh as usize]);
                assert_eq!(dekodieren_in(&d, &mut soll, (bw, bh), zeile, t, [2, 1, 0, 3], true, u64::MAX), 1);
                assert_eq!(mit_einheit(&d, &mut ist, (w, h), (bw, bh), zeile, t, [2, 1, 0, 3]), Some(geht), "{datei}/{t}");
                if geht {
                    assert!(soll == ist, "{datei}/{t}: anders als auf dem schnellen Weg");
                } else {
                    assert!(ist.iter().all(|&b| b == 7), "{datei}/{t}: abgelehnt, aber geschrieben");
                }
            }
            // falsche Masse: nichts schreiben
            assert_eq!(mit_einheit(&d, &mut vec![0; 400], (w, h), (10, 10), 40, 1, [2, 1, 0, 3]), Some(false));
        }
    }

    /// Y1: feste Obergrenze für dekodierte Bilder. Sechs Bilder (eigene
    /// Adressen, je 640×480) werden nacheinander je 900 ms gezeigt, die
    /// anderen sind ausgeblendet. Mit der Grenze 1 Byte darf ausser dem
    /// sichtbaren (und dem gerade erst ausgeblendeten) kein Bild dekodiert
    /// bleiben: verworfen wird, was nicht mehr gezeichnet wird, und das
    /// zuletzt gezeigte Bild ist trotzdem richtig da.
    #[test]
    fn bilder_grenze_verwirft_unsichtbare() {
        c(bilder_grenze_verwirft_unsichtbare_innen);
    }

    fn bilder_grenze_verwirft_unsichtbare_innen() {
        if im_eigenen_prozess("bilder_grenze_verwirft_unsichtbare") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        assert!(c_umgebung("NS_BILD_GRENZE", "1"));
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
        let jpeg = std::fs::read(ordner.join("progressiv.jpg")).expect("progressiv.jpg");
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (typ, inhalt): (&str, Vec<u8>) = if pfad.ends_with(".jpg") {
                    ("image/jpeg", jpeg.clone())
                } else {
                    let bilder: String = (0..6).map(|i| format!("<img id='b{i}' src='/p{i}.jpg' width='320' height='240' style='display:none'>")).collect();
                    (
                        "text/html",
                        format!(
                            "<html><body style='margin:0;background:#00ff00'>{bilder}<script>\
                             var i = 0;\
                             function zeige() {{\
                               for (var j = 0; j < 6; j++) document.getElementById('b' + j).style.display = (j === i) ? 'block' : 'none';\
                               i++;\
                               if (i < 6) setTimeout(zeige, 900);\
                             }}\
                             setTimeout(zeige, 300);\
                             </script></body></html>"
                        )
                        .into_bytes(),
                    )
                };
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\n\r\n", inhalt.len()).as_bytes());
                let _ = s.write_all(&inhalt);
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 6500, true).expect("Bild");
        // 32 Bit: alle Tests laufen in einem Prozess – Umgebung zurücksetzen
        assert!(c_umgebung("NS_BILD_GRENZE", ""));
        assert_eq!(r, 0);
        let [_, grenze, spitze, _, hoechst, verworfen, _] = bild_cache();
        println!("Bilder: Spitze {spitze} Byte in höchstens {hoechst} Bitmaps, Grenze {grenze}, verworfen {verworfen}");
        assert_eq!(grenze, 1, "Grenze aus NS_BILD_GRENZE");
        // eine Bitmap ist höchstens 640×480×4 Byte: nie mehr als das
        // sichtbare und das eben ausgeblendete Bild gleichzeitig
        assert!(hoechst <= 2 && spitze <= 2 * 640 * 480 * 4, "nur sichtbare Bilder dekodiert: {hoechst} Bitmaps, {spitze} Byte");
        assert!(verworfen >= 3, "unsichtbare Bilder verworfen: {verworfen}");
        // das zuletzt gezeigte Bild (b5) ist richtig gezeichnet: rotes Feld
        let p = bild.px[(40 + 20) * bild.breite + 20];
        let (r0, g0, b0) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
        assert!(r0 > 180 && g0 < 80 && b0 < 80, "rotes Feld im zuletzt gezeigten Bild: {:?}", (r0, g0, b0));
    }

    /// Y1 (c/spaet.c): Prüfserver für die Bildtests – eine Seite mit einem
    /// späten Bild in Sicht (a), einem späten 5000 px tiefer (b) und einem
    /// normalen gleich tief (c); zählt die Abrufe je Bild.
    fn spaet_server() -> (u16, &'static [std::sync::atomic::AtomicUsize; 3]) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        static ABRUFE: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];
        for a in &ABRUFE {
            a.store(0, SeqCst);
        }
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
        let jpeg = std::fs::read(ordner.join("progressiv.jpg")).expect("progressiv.jpg");
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (typ, inhalt): (&str, Vec<u8>) = match pfad.as_str() {
                    "/a.jpg" | "/b.jpg" | "/c.jpg" => {
                        ABRUFE[(pfad.as_bytes()[1] - b'a') as usize].fetch_add(1, SeqCst);
                        ("image/jpeg", jpeg.clone())
                    }
                    "/reihe" => (
                        "text/html",
                        b"<html><body style='margin:0;background:#00ff00'>\
                          <div style='width:800px;height:240px;overflow-x:auto'><div style='width:4000px;height:240px'>\
                          <img src='/a.jpg' loading='lazy' width='320' height='240' style='float:left'>\
                          <img src='/b.jpg' loading='lazy' width='320' height='240' style='float:right'></div></div></body></html>"
                            .to_vec(),
                    ),
                    "/umbau" => (
                        "text/html",
                        b"<html><body style='margin:0'><p>Text oben</p>\
                          <img src='/a.jpg' loading='lazy' width='320' height='240' style='display:block'>\
                          <script>setTimeout(function () { document.body.className = 'neu'; }, 1200);</script></body></html>"
                            .to_vec(),
                    ),
                    _ => (
                        "text/html",
                        b"<html><body style='margin:0;background:#00ff00'>\
                          <p>Text oben</p>\
                          <img src='/a.jpg' loading='lazy' width='320' height='240' style='display:block'>\
                          <div style='height:5000px'></div>\
                          <img src='/b.jpg' loading='lazy' width='320' height='240' style='display:block'>\
                          <img src='/c.jpg' width='320' height='240' style='display:block'></body></html>"
                            .to_vec(),
                    ),
                };
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: {typ}\r\nContent-Length: {}\r\n\r\n", inhalt.len()).as_bytes());
                let _ = s.write_all(&inhalt);
            }
        });
        (port, &ABRUFE)
    }

    /// Y1 (c/spaet.c): `<img loading="lazy">` wird erst geholt, wenn es nahe
    /// der Sicht liegt – das in Sicht (a) ja, das 5000 px tiefer (b) nicht;
    /// ein normales Bild gleich tief (c) wie bisher sofort.
    #[test]
    fn bilder_spaet_laden() {
        c(bilder_spaet_laden_innen);
    }

    fn bilder_spaet_laden_innen() {
        if im_eigenen_prozess("bilder_spaet_laden") {
            return;
        }
        ressourcen();
        let (port, abrufe) = spaet_server();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3000, false).expect("Bild");
        assert_eq!(r, 0);
        let n = |i: usize| abrufe[i].load(std::sync::atomic::Ordering::SeqCst);
        println!("Abrufe: a {} b {} c {}", n(0), n(1), n(2));
        // (normale Bilder holt NetSurf zweimal: vorab beim Einfügen ins DOM
        // und für die Box – der Prüfserver erlaubt kein Zwischenspeichern)
        assert!(n(0) >= 1, "spätes Bild in Sicht geholt");
        assert_eq!(n(1), 0, "spätes Bild weit unten nicht geholt");
        assert!(n(2) >= 1, "normales Bild sofort geholt");
        // a ist gezeichnet: rotes Feld des JPEG (halbe Grösse) unter dem Text
        let rot = bild.px.iter().filter(|&&p| (p >> 16) & 0xFF > 180 && (p >> 8) & 0xFF < 80 && p & 0xFF < 80).count();
        assert!(rot > 200, "spätes Bild in Sicht gezeichnet: {rot} rote Punkte");
    }

    /// Baut ein Skript die Seite um, bleiben ihre späten Bilder.
    #[test]
    fn bilder_spaet_nach_umbau() {
        c(bilder_spaet_nach_umbau_innen);
    }

    fn bilder_spaet_nach_umbau_innen() {
        if im_eigenen_prozess("bilder_spaet_nach_umbau") {
            return;
        }
        ressourcen();
        let (port, _) = spaet_server();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/umbau"), 800, 480, 3000, true).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "bilder_spaet_nach_umbau");
        let rot = bild.px.iter().filter(|&&p| (p >> 16) & 0xFF > 180 && (p >> 8) & 0xFF < 80 && p & 0xFF < 80).count();
        assert!(rot > 200, "Bild nach dem Umbau: {rot} rote Punkte");
    }

    /// Y1 (c/spaet.c), nur 32 Bit (freier Platz im Heap des Programms wie am
    /// Board): bei knappem Speicher (Reserve grösser als der freie Platz)
    /// wird kein Bild geholt, die Seite lädt trotzdem.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn bilder_knapp_keine_bilder() {
        c(bilder_knapp_keine_bilder_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn bilder_knapp_keine_bilder_innen() {
        if im_eigenen_prozess("bilder_knapp_keine_bilder") {
            return;
        }
        ressourcen();
        assert!(c_umgebung("NS_BILD_RESERVE_TEST", "4000000000"));
        let (port, abrufe) = spaet_server();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 3000, false).expect("Bild");
        // 32 Bit: alle Tests laufen in einem Prozess – Umgebung zurücksetzen
        assert!(c_umgebung("NS_BILD_RESERVE_TEST", ""));
        assert_eq!(r, 0);
        let n = |i: usize| abrufe[i].load(std::sync::atomic::Ordering::SeqCst);
        println!("knapp – Abrufe: a {} b {} c {}", n(0), n(1), n(2));
        assert_eq!((n(0), n(1), n(2)), (0, 0, 0), "bei knappem Speicher keine Bilder");
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        assert!(gruen > 800 * 200, "Seite trotzdem geladen (grüner Hintergrund): {gruen}");
        assert!(!meldungen().contains("Bilder fehlen"), "ohne JavaScript hilft der Rat nicht: {}", meldungen());
    }

    /// … und mit JavaScript lädt die Seite ohne neu (K265): Bilder sind mehr
    /// wert als Skripte.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn bilder_knapp_mit_javascript() {
        c(|| {
            ressourcen();
            let (port, _) = spaet_server();
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", "4000000000"));
            let lauf = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 6000, true);
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", ""));
            assert_eq!(lauf.expect("Bild").0, 0);
            assert!(meldungen().contains("ohne JavaScript angezeigt"), "{}", meldungen());
        });
    }

    /// War der Speicher beim Aufbau der Seite knapp, kommt eine Zeichnung aus
    /// der Seite (Logo, Symbole) danach von selbst; vorher fehlte sie für immer.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn bilder_knapp_zeichnung_kommt_nach() {
        c(|| {
            ressourcen();
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", "4000000000"));
            let knapp = std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                assert!(c_umgebung("NS_BILD_RESERVE_TEST", ""));
            });
            let seite = "<html><body style='margin:0'><svg width=100 height=100><rect width=100 height=100 fill='#0000ff'/></svg></body></html>";
            let lauf = lauf_mit(&data_url(seite), 480, 240, 4000, false);
            knapp.join().unwrap();
            let (r, bild) = lauf.expect("Bild");
            assert_eq!(r, 0);
            assert_eq!(bild.px[(40 + 50) * bild.breite + 50] & 0xFF_FFFF, 0x00_00FF);
        });
    }

    /// In einer Bilderreihe zum Schieben kommen nur die Bilder in der Nähe.
    #[test]
    fn bilder_spaet_seitlich() {
        c(bilder_spaet_seitlich_innen);
    }

    fn bilder_spaet_seitlich_innen() {
        if im_eigenen_prozess("bilder_spaet_seitlich") {
            return;
        }
        ressourcen();
        let (port, abrufe) = spaet_server();
        let (r, _) = lauf_mit(&format!("http://127.0.0.1:{port}/reihe"), 800, 480, 3000, false).expect("Bild");
        assert_eq!(r, 0);
        let n = |i: usize| abrufe[i].load(std::sync::atomic::Ordering::SeqCst);
        assert!(n(0) >= 1, "links in Sicht");
        assert_eq!(n(1), 0, "3680 Punkte weiter rechts");
    }

    /// Ist der Speicher knapp, wenn ein spätes Bild in Sicht kommt, und danach
    /// nicht mehr, kommt es von selbst, auch wenn nichts mehr zeichnet.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn bilder_knapp_spaeter_nachgeholt() {
        c(bilder_knapp_spaeter_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn bilder_knapp_spaeter_innen() {
        ressourcen();
        let (port, abrufe) = spaet_server();
        let n = |i: usize| abrufe[i].load(std::sync::atomic::Ordering::SeqCst);
        // knapp von 1,2 bis 3,5 s, bei 1,8 s zum Bild b scrollen
        assert!(c_umgebung("NS_TEST_EINGABE", "1800:S:5000:400:240"));
        let knapp = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", "4000000000"));
            std::thread::sleep(std::time::Duration::from_millis(2300));
            let n = abrufe[1].load(std::sync::atomic::Ordering::SeqCst);
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", ""));
            n
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 6000, false).expect("Bild");
        assert!(c_umgebung("NS_TEST_EINGABE", ""));
        assert_eq!(r, 0);
        assert_eq!(knapp.join().unwrap(), 0, "solange er knapp ist, kommt kein Bild");
        println!("Abrufe: a {} b {} c {}", n(0), n(1), n(2));
        assert!(n(1) >= 1, "danach kommt es");
        let rot = bild.px.iter().filter(|&&p| (p >> 16) & 0xFF > 180 && (p >> 8) & 0xFF < 80 && p & 0xFF < 80).count();
        assert!(rot > 200, "gezeichnet: {rot} rote Punkte");
    }

    /// Ist der Speicher knapp, gehen die Dateien ferner Bilder; ihr Kasten bleibt
    /// so gross, und in der Nähe kommen sie wieder.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn bilder_fern_abgelegt() {
        c(bilder_fern_abgelegt_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn bilder_fern_abgelegt_innen() {
        ressourcen();
        let (port, abrufe) = spaet_server();
        let n = |i: usize| abrufe[i].load(std::sync::atomic::Ordering::SeqCst);
        // knapp von 1,2 bis 2,8 s; bei 1,8 s nach unten (wo b danach kommt und a
        // aus dem Bildspeicher verdrängt), bei 5,5 s zurück
        assert!(c_umgebung("NS_BILD_GRENZE", "1"));
        assert!(c_umgebung("NS_TEST_EINGABE", "1800:S:5000:400:240;5500:S:-5000:400:240"));
        let knapp = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", "4000000000"));
            let n = [0, 2].map(|i: usize| abrufe[i].load(std::sync::atomic::Ordering::SeqCst));
            std::thread::sleep(std::time::Duration::from_millis(1600));
            assert!(c_umgebung("NS_BILD_RESERVE_TEST", ""));
            n
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 8000, false).expect("Bild");
        let vorher = knapp.join().unwrap();
        assert!(c_umgebung("NS_TEST_EINGABE", ""));
        assert!(c_umgebung("NS_BILD_GRENZE", ""));
        assert_eq!(r, 0);
        zeigen(&bild, "bilder_fern");
        println!("Abrufe: a {} b {} c {}", n(0), n(1), n(2));
        assert_eq!(n(0), vorher[0] + 1, "nach der Rückkehr neu geholt");
        assert!(n(2) <= vorher[1] + 1, "in Sicht bleibt es");
        let rot = bild.px.iter().filter(|&&p| (p >> 16) & 0xFF > 180 && (p >> 8) & 0xFF < 80 && p & 0xFF < 80).count();
        assert!(rot > 200, "gezeichnet: {rot} rote Punkte");
    }

    /// Ein grosses `<style>` kommt in vielen Stücken an und wird einmal gelesen,
    /// nicht mit jedem Stück von vorn; Kommentare liegen ohne JavaScript nicht
    /// im Baum. (watson.ch, chefkoch.de: zusammen über 1,5 MB)
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn stil_in_stuecken_kommentare() {
        c(stil_in_stuecken_kommentare_innen);
    }

    #[cfg(target_pointer_width = "32")]
    fn stil_in_stuecken_kommentare_innen() {
        use std::io::{Read, Write};
        ressourcen();
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let (mut kopf, mut b) = (Vec::new(), [0u8; 1]);
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                if !kopf.starts_with(b"GET / ") {
                    let _ = s.write_all(b"HTTP/1.0 404 Fehlt\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><style>body{margin:0}");
                for i in 0..10 {
                    let t: String = (0..700).map(|k| format!(".r{i}x{k} b{{color:#1234{k:02x};margin:{k}px}}\n")).collect();
                    let _ = s.write_all(t.as_bytes());
                    let _ = s.flush();
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
                let _ = s.write_all(b"#z{height:300px;background:#00ff00}</style></head><body><div id=z></div>");
                let _ = s.write_all("<!-- ein Kommentar, den niemand liest -->".repeat(20_000).as_bytes());
                let _ = s.write_all(b"</body></html>");
            }
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        assert!(gruen > 800 * 200, "das Ende des Stils gilt: {gruen}");
        let spitze = kern::prozess::liste().iter().find(|p| p.name == "netsurf_test").expect("Programm").heap_spitze / 1024;
        println!("Spitze {spitze} KB");
        assert!(spitze < 9 * 1024, "Spitze {spitze} KB");
    }

    /// B8: Text markieren (Ziehen mit gedrückter Taste, am Board „Halten,
    /// dann Ziehen“) legt ihn gleich in die Zwischenablage des Systems.
    #[test]
    fn text_kopieren() {
        c(text_kopieren_innen);
    }

    fn text_kopieren_innen() {
        if im_eigenen_prozess("text_kopieren") {
            return;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let seite = data_url("<html><body style='margin:0;font-size:32px'><p style='margin:0'>Erste Zeile</p><p style='margin:0'>Hallo Welt Ablage</p></body></html>");
        // Zeile ab y = 40 (unter der Werkzeugleiste), von links über den Text
        assert!(c_umgebung("NS_TEST_EINGABE", "600:314:-23;800:D:5:92:700:92"));
        let (r, bild) = lauf_mit(&seite, 800, 480, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x10_63EB).count();
        assert!(blau > 4000, "markiert ist blau: {blau}");
        let t = ablage_inhalt();
        println!("Zwischenablage: {t:?}");
        assert!(t.starts_with("Hallo Welt Ablage"), "markierter Text in der Zwischenablage: {t:?}");
    }

    /// Länger auf ein Wort halten markiert und kopiert es, wie in Notizen.
    #[test]
    fn wort_halten() {
        c(wort_halten_innen);
    }

    fn wort_halten_innen() {
        if im_eigenen_prozess("wort_halten") {
            return;
        }
        ressourcen();
        let seite = data_url("<html><body style='margin:0;font-size:32px'><p style='margin:0'>Erste Zeile</p><p style='margin:0;width:300px'>Hallo Zürich, Ablage und noch mehr Text</p></body></html>");
        // (die Zeile ist umbrochen: Danach kam ein Leerzeichen mit)
        assert!(c_umgebung("NS_TEST_EINGABE", "800:R:140:92"));
        let (r, bild) = lauf_mit(&seite, 800, 480, 2000, false).expect("Bild");
        c_umgebung("NS_TEST_EINGABE", "");
        assert_eq!(r, 0);
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x10_63EB).count();
        assert_eq!(ablage_inhalt(), "Zürich");
        assert!((1000..8000).contains(&blau), "nur das Wort ist blau: {blau}");
    }

    /// B8: Tabs – ein Link mit target="_blank" öffnet einen zweiten Tab
    /// (blaue Seite); der Knopf mit der Zahl öffnet die Liste, die zweite Zeile (der erste
    /// Tab, grüne Seite) wechselt zurück.
    #[test]
    fn tabs_wechseln() {
        c(tabs_wechseln_innen);
    }

    fn tabs_wechseln_innen() {
        if im_eigenen_prozess("tabs_wechseln") {
            return;
        }
        use std::io::{Read, Write};
        unsafe extern "C" {
            fn ns_tabs_hoechststand() -> i32;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                let html = if pfad == "/b" {
                    "<html><head><title>Blau</title></head><body style='margin:0;background:#0000ff'></body></html>"
                } else {
                    "<html><head><title>Gruen</title></head><body style='margin:0;background:#00ff00'>\
                     <a href='/b' target='_blank' style='display:block;width:400px;height:200px;background:#ff0000'>x</a></body></html>"
                };
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len()).as_bytes());
            }
        });
        let farbe = |bild: &Bild, x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        // Link, dann die Tab-Liste (rechts in der Werkzeugleiste), zweite Zeile
        // (Liste ab y 40, Zeilen zu 42 Punkten)
        assert!(c_umgebung("NS_TEST_EINGABE", "1500:100:110;3000:736:20;3600:200:148"));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 5000, false).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b8_pc_tabs.png"), ohne_adresse(&bild)).unwrap();
        assert_eq!(farbe(&bild, 600, 300), 0x00_FF00, "zurück im ersten Tab (grün)");
        assert_eq!(farbe(&bild, 100, 100), 0xFF_0000, "Link des ersten Tabs");
        // SAFETY: Zähler aus c/tabs.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_tabs_hoechststand() }, 2, "zwei Tabs");
    }

    /// B8: Download – ein Link auf eine Datei, die NetSurf nicht anzeigt
    /// (application/octet-stream, 200 KB), landet unverändert im
    /// Download-Ordner; ein zweiter Download gleichen Namens überschreibt
    /// sie nicht.
    #[test]
    fn download_speichern() {
        c(download_speichern_innen);
    }

    fn download_speichern_innen() {
        if im_eigenen_prozess("download_speichern") {
            return;
        }
        use std::io::{Read, Write};
        unsafe extern "C" {
            fn ns_downloads_fertig() -> i32;
        }
        ressourcen();
        let ordner = std::env::temp_dir().join(format!("ns_dl_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_DATEN_ORDNER", "");
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _zurueck = Zuruecksetzen;
        let ohne_lw = |p: &str| p.replace('\\', "/").trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_start_matches(':').to_string();
        assert!(c_umgebung("NS_DATEN_ORDNER", &ohne_lw(&ordner.to_string_lossy())));
        let inhalt: Vec<u8> = (0..200 * 1024u32).map(|i| (i * 7 + i / 251) as u8).collect();
        let fuer_server = inhalt.clone();
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                if pfad == "/kaputt" {
                    // kündigt 200 KB an, schickt 50 KB und schliesst
                    let _ = s.write_all(
                        format!(
                            "HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\n\
                             Content-Disposition: attachment; filename=\"kaputt.bin\"\r\nContent-Length: {}\r\n\r\n",
                            fuer_server.len()
                        )
                        .as_bytes(),
                    );
                    let _ = s.write_all(&fuer_server[..50 * 1024]);
                } else if pfad == "/datei" {
                    let _ = s.write_all(
                        format!(
                            "HTTP/1.0 200 OK\r\nContent-Type: application/octet-stream\r\n\
                             Content-Disposition: attachment; filename=\"test.bin\"\r\nContent-Length: {}\r\n\r\n",
                            fuer_server.len()
                        )
                        .as_bytes(),
                    );
                    let _ = s.write_all(&fuer_server);
                } else {
                    let html = "<html><body style='margin:0'><a href='/datei' style='display:block;width:400px;height:150px;background:#ff0000'>x</a>\
                                <a href='/kaputt' style='display:block;width:400px;height:150px;background:#0000ff'>y</a></body></html>";
                    let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len()).as_bytes());
                }
            }
        });
        assert!(c_umgebung("LANGUAGE", "de"));
        // Link zweimal antippen: test.bin und test (2).bin; dann der Link auf
        // die Datei, deren Übertragung abbricht (B-Review: halbe Datei weg)
        assert!(c_umgebung("NS_TEST_EINGABE", "1200:100:110;2500:100:110;3800:100:260"));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 5500, false).expect("Bild");
        assert_eq!(r, 0);
        let dl = ordner.join("Downloads");
        let namen: Vec<String> = std::fs::read_dir(&dl).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        println!("Downloads: {namen:?}");
        assert_eq!(std::fs::read(dl.join("test.bin")).ok().as_deref(), Some(&inhalt[..]), "test.bin unverändert");
        assert_eq!(std::fs::read(dl.join("test (2).bin")).ok().as_deref(), Some(&inhalt[..]), "zweiter Download daneben");
        // SAFETY: Zähler aus c/download.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_downloads_fertig() }, 2);
        assert!(!dl.join("kaputt.bin").exists(), "abgebrochener Download gelöscht: {namen:?}");
        let m = meldungen();
        println!("{m}");
        let mut ab = 0;
        for t in ["Lädt 0 KB von 200 KB: test.bin", "In Downloads gespeichert: test.bin (200 KB)", "Lädt 0 KB von 200 KB: test (2).bin", "In Downloads gespeichert: test (2).bin (200 KB)", "Lädt 0 KB von 200 KB: kaputt.bin", "Download "] {
            ab += m[ab..].find(t).unwrap_or_else(|| panic!("Leiste zeigt {t:?}: {m}")) + t.len();
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b8_pc_download.png"), ohne_adresse(&bild)).unwrap();
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// B8: Zeichen der Bildschirmtastatur kommen als Unicode an – auch
    /// Grossbuchstaben, Umlaute, „%“ und „{}“ (nsfb hat dafür keine Codes).
    /// Adressleiste: „…/MÄ“, zweimal Rücktaste (ganze UTF-8-Zeichen), „X“
    /// → Abruf von /X; im Formular „Ä%M{x}“ → genau diese Zeichen.
    #[test]
    fn tastatur_sonderzeichen() {
        c(tastatur_sonderzeichen_innen);
    }

    fn tastatur_sonderzeichen_innen() {
        if im_eigenen_prozess("tastatur_sonderzeichen") {
            return;
        }
        use std::io::{Read, Write};
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        let anfragen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let log = anfragen.clone();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(pfad);
                let html = "<html><body style='margin:0;background:white'><form action='/suche' method='get'>\
                            <input name='q' style='width:300px;height:40px;font-size:24px'></form></body></html>";
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{html}", html.len()).as_bytes());
            }
        });
        let eingabe = format!("1000:450:15;1300:T:http://127.0.0.1:{port}/M\\u00C4\\b\\bX\\n;2600:100:50;2900:T:\\u00C4%M{{x}}\\n");
        assert!(c_umgebung("NS_TEST_EINGABE", &eingabe));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 4000, false).expect("Bild");
        assert_eq!(r, 0);
        let a = anfragen.lock().unwrap().clone();
        println!("Anfragen {a:?}");
        assert!(a.iter().any(|p| p == "/X"), "Adressleiste: /MÄ minus zwei Zeichen plus X: {a:?}");
        let suche = a.iter().find(|p| p.starts_with("/suche?q=")).expect("Formular abgeschickt");
        let q = &suche["/suche?q=".len()..];
        // Prozent-Kodierung auflösen (Formular: UTF-8)
        let mut bytes = Vec::new();
        let qb = q.as_bytes();
        let mut i = 0;
        while i < qb.len() {
            if qb[i] == b'%' && i + 2 < qb.len() {
                bytes.push(u8::from_str_radix(&q[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                bytes.push(if qb[i] == b'+' { b' ' } else { qb[i] });
                i += 1;
            }
        }
        assert_eq!(String::from_utf8_lossy(&bytes), "Ä%M{x}", "Formular: {suche}");
    }

    /// B10/Y2: Prüfserver mit einer 60-KB-Seite – rotes Feld am Anfang,
    /// grünes am Ende, dazwischen Kommentare.
    fn html_gross_server() -> u16 {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                let mut s = s;
                let mut kopf = Vec::new();
                let mut b = [0u8; 1];
                while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                    kopf.push(b[0]);
                }
                let k = String::from_utf8_lossy(&kopf).to_string();
                if k.split_whitespace().nth(1) != Some("/") {
                    let _ = s.write_all(b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
                let mut html = String::from(
                    "<html><body style='margin:0;background:white'>\
                     <div style='width:300px;height:100px;background:#ff0000'></div>",
                );
                while html.len() < 60_000 {
                    html.push_str("<!-- Fuelltext, damit die Seite gross wird ------------------------------ -->\n");
                }
                html.push_str("<div style='width:300px;height:100px;background:#00ff00'></div></body></html>");
                let _ = s.write_all(
                    format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len())
                        .as_bytes(),
                );
            }
        });
        port
    }

    /// Y2: Am Board entscheidet der freie Heap, nicht eine feste Grenze:
    /// über NS_HTML_MIN hinaus kommt HTML nur an, solange mehr als
    /// NS_HTML_RESERVE frei ist. Hier (32 Bit, Heap des Programms wie am
    /// Board) mit Mindestmenge 20 000 Byte und einer Reserve grösser als der
    /// Heap: abgeschnitten (Anfang da, Ende nicht).
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn html_grenze_nach_heap_knapp() {
        c(|| html_grenze_nach_heap("4000000000", Some("20000"), false, true));
    }

    /// Y2: dieselbe Seite mit Reserve 0 (genug Heap): ganz geladen.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn html_grenze_nach_heap_genug() {
        c(|| html_grenze_nach_heap("0", Some("20000"), false, false));
    }

    /// Y2: unter NS_HTML_MIN (512 KB) wird sonst nie gekürzt, auch bei
    /// knappem Heap: die 60-KB-Seite kommt ganz an.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn html_grenze_unter_min_ganz() {
        c(|| html_grenze_nach_heap("4000000000", None, false, false));
    }

    /// Y2, Stufe 2 (c/ohne_js.c): eine Seite, die auch ohne JavaScript am
    /// Speicher scheiterte, hat beim nächsten Laden eine feste Grenze (hier
    /// 20 000 Byte, sonst die Hälfte des zuvor Empfangenen) – auch unter
    /// NS_HTML_MIN und bei genug Heap.
    #[cfg(target_pointer_width = "32")]
    #[test]
    fn html_grenze_nach_speicherfehler() {
        c(|| html_grenze_nach_heap("0", None, true, true));
    }

    #[cfg(target_pointer_width = "32")]
    fn html_grenze_nach_heap(reserve: &str, min: Option<&str>, streng: bool, gekuerzt: bool) {
        unsafe extern "C" {
            fn ns_abruf_gekuerzt() -> u32;
            fn ns_abruf_grenze_text(url: *const core::ffi::c_char, grenze: usize);
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_HTML_MIN_TEST", "");
                c_umgebung("NS_HTML_RESERVE_TEST", "");
                // SAFETY: NULL löscht die gemerkte Adresse.
                unsafe { ns_abruf_grenze_text(core::ptr::null(), 0) };
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_HTML_MIN_TEST", min.unwrap_or("")));
        assert!(c_umgebung("NS_HTML_RESERVE_TEST", reserve));
        let port = html_gross_server();
        let url = format!("http://127.0.0.1:{port}/");
        if streng {
            let z = std::ffi::CString::new(url.clone()).unwrap();
            // SAFETY: gültige C-Zeichenkette, NetSurf läuft nicht.
            unsafe { ns_abruf_grenze_text(z.as_ptr(), 20_000) };
        }
        // SAFETY: Zähler aus c/abruf.c, NetSurf läuft nicht.
        let vorher = unsafe { ns_abruf_gekuerzt() };
        let (r, bild) = lauf_mit(&url, 640, 360, 2500, false).expect("Bild");
        assert_eq!(r, 0);
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        // SAFETY: wie oben.
        let n = unsafe { ns_abruf_gekuerzt() } - vorher;
        println!("Reserve {reserve}: abgeschnitten {n}, rot {rot}, grün {gruen}");
        assert!(rot >= 300 * 76, "Anfang der Seite sichtbar ({rot} px)");
        if gekuerzt {
            assert_eq!(n, 1, "bei knappem Heap abgeschnitten");
            assert_eq!(gruen, 0, "Ende der Seite abgeschnitten");
        } else {
            assert_eq!(n, 0, "genug Heap: nicht abgeschnitten");
        }
    }

    /// B10: Ein HTML-Dokument über der Grenze (hier per
    /// NS_HTML_MAX 20 000 Bytes) wird abgeschnitten: der Anfang erscheint,
    /// das Ende nicht, der Browser läuft weiter.
    #[test]
    fn html_abgeschnitten() {
        c(html_abgeschnitten_innen);
    }

    fn html_abgeschnitten_innen() {
        if im_eigenen_prozess("html_abgeschnitten") {
            return;
        }
        unsafe extern "C" {
            fn ns_abruf_gekuerzt() -> u32;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_HTML_MAX", "");
            }
        }
        let _z = Zuruecksetzen;
        assert!(c_umgebung("NS_HTML_MAX", "20000"));
        let port = html_gross_server();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 2500, false).expect("Bild");
        assert_eq!(r, 0);
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        let gruen = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_FF00).count();
        // Q2.4: die Meldungsleiste (24 px) liegt über dem oberen Rand der Seite
        assert!(rot >= 300 * 76, "Anfang der Seite sichtbar ({rot} px)");
        assert_eq!(gruen, 0, "Ende der Seite abgeschnitten");
        // SAFETY: Zähler aus c/abruf.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_abruf_gekuerzt() }, 1);
        // Q2.4: Hinweis oben (am Board „nach 512 KB“)
        assert_eq!(meldung(), "Seite zu gross – nur die ersten 20 KB gezeigt");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste oben im Bild");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("q24_pc_zu_gross.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
    }

    /// Bricht die Verbindung mitten in der Seite ab, bleibt zu sehen, was da
    /// ist, mit einem Hinweis statt der Fehlerseite.
    #[test]
    fn verbindung_bricht_ab() {
        c(verbindung_bricht_ab_innen);
    }

    /// Server, der mitten in der Seite aufhört
    fn abbruch_server() -> u16 {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let _ = s.read(&mut [0u8; 4096]);
                let html = format!("<html><body style='margin:0'><div style='width:300px;height:100px;background:#ff0000'></div>{}", "<p>Absatz mit Text</p>".repeat(200));
                let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: 60000\r\n\r\n{html}").as_bytes());
            }
        });
        port
    }

    /// Ein Tipp auf den Hinweis nimmt ihn weg, und die Seite steht ganz da.
    #[test]
    fn hinweis_weggetippt() {
        c(hinweis_weggetippt_innen);
    }

    fn hinweis_weggetippt_innen() {
        if im_eigenen_prozess("hinweis_weggetippt") {
            return;
        }
        ressourcen();
        let port = abbruch_server();
        assert!(c_umgebung("NS_TEST_EINGABE", "2000:300:52"));
        let r = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 3000, false);
        c_umgebung("NS_TEST_EINGABE", "");
        let (r, bild) = r.expect("Bild");
        assert_eq!(r, 0);
        assert_eq!(meldung(), "Verbindung abgebrochen – das Ende der Seite fehlt");
        assert_eq!(seite_farbe(&bild, 100, 6), 0xFF_0000, "Der Hinweis steht noch über der Seite");
    }

    fn verbindung_bricht_ab_innen() {
        if im_eigenen_prozess("verbindung_bricht_ab") {
            return;
        }
        ressourcen();
        let port = abbruch_server();
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        zeigen(&bild, "verbindung_bricht_ab");
        assert_eq!(meldung(), "Verbindung abgebrochen – das Ende der Seite fehlt");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste");
        assert_eq!(seite_farbe(&bild, 100, 60), 0xFF_0000, "die Seite ist da");
    }

    /// B-Review: Tab schliessen, während er noch lädt („X“ in der
    /// Tab-Liste). Danach Seite antippen und tippen (Eingabefokus der
    /// Wurzel zeigte sonst auf das zerstörte Fenster) und weiterlaufen lassen
    /// (der Throbber des geschlossenen Tabs lief sonst weiter) – der Browser
    /// endet normal, der erste Tab ist zu sehen.
    #[test]
    fn tab_schliessen_beim_laden() {
        c(tab_schliessen_beim_laden_innen);
    }

    fn tab_schliessen_beim_laden_innen() {
        if im_eigenen_prozess("tab_schliessen_beim_laden") {
            return;
        }
        use std::io::{Read, Write};
        unsafe extern "C" {
            fn ns_tabs_hoechststand() -> i32;
        }
        ressourcen();
        struct Zuruecksetzen;
        impl Drop for Zuruecksetzen {
            fn drop(&mut self) {
                c_umgebung("NS_TEST_EINGABE", "");
            }
        }
        let _z = Zuruecksetzen;
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("Prüfserver");
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in server.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut kopf = Vec::new();
                    let mut b = [0u8; 1];
                    while !kopf.ends_with(b"\r\n\r\n") && s.read(&mut b).map(|n| n == 1).unwrap_or(false) {
                        kopf.push(b[0]);
                    }
                    let k = String::from_utf8_lossy(&kopf).to_string();
                    let pfad = k.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let html = if pfad == "/langsam" {
                        // lädt noch, wenn der Tab geschlossen wird
                        std::thread::sleep(std::time::Duration::from_millis(3000));
                        "<html><body style='margin:0;background:#0000ff'></body></html>"
                    } else if pfad == "/" {
                        "<html><body style='margin:0;background:#00ff00'>\
                         <a href='/langsam' target='_blank' style='display:block;width:400px;height:200px;background:#ff0000'>x</a>\
                         <form action='/' method='get'><input name='q' style='width:300px;height:40px'></form></body></html>"
                    } else {
                        ""
                    };
                    let _ = s.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{html}", html.len()).as_bytes());
                });
            }
        });
        let farbe = |bild: &Bild, x: usize, y: usize| bild.px[y * bild.breite as usize + x] & 0xFF_FFFF;
        // Link (neuer Tab lädt 3 s), Tab-Liste, „X“ der ersten Zeile (der neue
        // Tab), dann Formularfeld antippen und tippen, weiterlaufen lassen
        assert!(c_umgebung("NS_TEST_EINGABE", "1200:100:110;1800:736:20;2400:762:106;3200:100:265;3500:T:abc"));
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 6000, false).expect("Bild");
        assert_eq!(r, 0, "Browser endet normal");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("b8_pc_tab_geschlossen.png"), ohne_adresse(&bild)).unwrap();
        // SAFETY: Zähler aus c/tabs.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_tabs_hoechststand() }, 2, "zwei Tabs offen gewesen");
        assert_eq!(farbe(&bild, 600, 150), 0x00_FF00, "erster Tab zu sehen");
        assert_eq!(farbe(&bild, 100, 100), 0xFF_0000, "Link des ersten Tabs");
    }

    #[test]
    fn zeichenflaeche_nsfb() {
        c(zeichenflaeche_nsfb_innen);
    }

    fn zeichenflaeche_nsfb_innen() {
        // XBGR8888: Rot (0xAABBGGRR = 0xFF0000FF) → Speicherwort 0x..0000FF
        let (innen, aussen, linie) = fb_probe().expect("libnsfb");
        assert_eq!(innen & 0x00FF_FFFF, 0x0000_00FF, "Rechteck rot: {innen:08x}");
        assert_eq!(aussen & 0x00FF_FFFF, 0x00FF_FFFF, "Hintergrund weiss: {aussen:08x}");
        assert_eq!(linie & 0x00FF_FFFF, 0x0000_FF00, "Linie grün: {linie:08x}");
    }

    /// B1 am PC: das unveränderte Framebuffer-Frontend rendert eine Seite
    /// (data:-URL) in die Prüf-Fläche; Bild nach tests/erwartet.
    #[test]
    fn seite_wird_gerendert() {
        c(seite_wird_gerendert_innen);
    }

    fn seite_wird_gerendert_innen() {
        if im_eigenen_prozess("seite_wird_gerendert") {
            return;
        }
        ressourcen();
        let html = "<html><head><title>ESP32-OS</title></head>\
                    <body style='margin:0;background:white'>\
                    <div style='width:200px;height:100px;background:red'></div>\
                    <h1 style='color:blue'>Hallo ESP32-OS</h1>\
                    <p>NetSurf 3.11 rendert diese Seite.</p></body></html>";
        let url = format!("data:text/html;charset=utf-8,{}", html.replace(' ', "%20").replace('#', "%23"));
        let (r, bild) = lauf(&url, 480, 320, 3000).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        assert!(bild.updates > 0, "es wurde gezeichnet");
        assert_eq!((bild.breite, bild.hoehe), (480, 320));
        // Farben zählen (XRGB8888: 0x00RRGGBB)
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        let blau = bild.px.iter().filter(|&&p| { let (r, g, b) = (p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF); b > 150 && r < 80 && g < 80 }).count();
        // PNG zum Ansehen (0x00RRGGBB wie die Fläche)
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b1_pc_seite.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
        assert!(rot >= 200 * 100 * 9 / 10, "rotes Rechteck 200×100: {rot} Pixel");
        assert!(blau > 100, "blaue Überschrift: {blau} Pixel");
    }

    /// B7: modernes JavaScript (ES2020+) mit QuickJS-ng
    #[test]
    fn javascript_modern() {
        c(javascript_modern_innen);
    }

    fn javascript_modern_innen() {
        let mb = 1 << 20;
        // ES2020: ?. ?? BigInt, Klassenfelder (ES2022), Array.at, Object.groupBy
        let r = js(
            "class Zaehler { #n = 0; plus() { return ++this.#n; } }             const z = new Zaehler(); z.plus(); z.plus();             const o = { a: { b: null } };             ({ kette: o.a?.b?.c ?? 'leer', gross: (2n ** 70n).toString(), zaehler: z.plus(),                letztes: [1, 2, 3].at(-1), gruppen: Object.keys(Object.groupBy([1, 2, 3, 4], x => x % 2 ? 'u' : 'g')).sort() })",
            8 * mb,
            1000,
        );
        assert_eq!(r.as_deref(), Ok(r#"{"kette":"leer","gross":"1180591620717411303424","zaehler":3,"letztes":3,"gruppen":["g","u"]}"#));
        // async/await + Promise-Aufträge
        let r = js("async function f() { await null; return [1, 2].map(async x => x * 2); }                    f().then(async l => { globalThis.ergebnis = await Promise.all(l); });", 8 * mb, 1000);
        assert_eq!(r.as_deref(), Ok("[2,4]"));
        // Fehler kommen als Ausnahme zurück
        assert!(js("nichtDa()", 8 * mb, 1000).unwrap_err().contains("ReferenceError"));
    }

    /// B7: Speicher- und Zeitgrenze je Seite – die Laufzeit bricht ab, der
    /// Browser (und das System) laufen weiter.
    #[test]
    fn javascript_grenzen() {
        c(javascript_grenzen_innen);
    }

    fn javascript_grenzen_innen() {
        let e = js("const a = []; while (true) a.push(new Array(1000).fill(1));", 2 << 20, 5000).unwrap_err();
        // „null“: nicht einmal das Fehlerobjekt passte noch (i686 mit der
        // Reserve des Programm-Heaps, B10) – ebenfalls die Speichergrenze
        assert!(e.contains("out of memory") || e.contains("memory") || e == "null", "{e}");
        let t = std::time::Instant::now();
        let e = js("for (;;) {}", 8 << 20, 200).unwrap_err();
        assert!(e.contains("interrupted"), "{e}");
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        // danach geht es normal weiter
        assert_eq!(js("6 * 7", 8 << 20, 1000).as_deref(), Ok("42"));
    }

    #[test]
    fn urls_wie_im_browser() {
        c(urls_wie_im_browser_innen);
    }

    fn urls_wie_im_browser_innen() {
        // Schema/Host klein, Standard-Port weg; Punkt-Segmente entfernt
        // NetSurf erst beim Auflösen (nsurl_join) – wie upstream
        assert_eq!(url("HTTP://Example.ORG:80/a/./b/../c?x=1#frag", None).as_deref(), Some("http://example.org/a/./b/../c?x=1#frag"));
        assert_eq!(url("http://example.org/a/b/", Some("./../c/./d")).as_deref(), Some("http://example.org/a/c/d"));
        assert_eq!(url("https://de.wikipedia.org/wiki/Hauptseite", Some("../w/index.php?search=ESP32")).as_deref(), Some("https://de.wikipedia.org/w/index.php?search=ESP32"));
        assert_eq!(url("file:///sys/netsurf/start.html", Some("bild.png")).as_deref(), Some("file:///sys/netsurf/bild.png"));
        // internationale Domain → Punycode (IDNA)
        assert_eq!(url("http://münchen.de/", None).as_deref(), Some("http://xn--mnchen-3ya.de/"));
        // Z74: zerlegt geschrieben (u + U+0308) – Normalform C, dieselbe
        // Domain; dazu Hangul, Kyrillisch und mehrere Teile
        assert_eq!(url("http://mu\u{308}nchen.de/", None).as_deref(), Some("http://xn--mnchen-3ya.de/"));
        assert_eq!(url("http://\u{1112}\u{1161}\u{11ab}국.kr/", None).as_deref(), Some("http://xn--3e0b707e.kr/"));
        assert_eq!(url("http://почта.рф/a", None).as_deref(), Some("http://xn--80a1acny.xn--p1ai/a"));
        // beginnt mit einem Kombinationszeichen: keine gültige Domain, bleibt
        // wie geschrieben
        assert_eq!(url("http://\u{308}a.de/", None).as_deref(), Some("http://\u{308}a.de/"));
    }

    /// Z74: die gepackte Tabelle der HTML-Zeichennamen antwortet bei jedem
    /// Namen, jedem Anfang davon und bei falschen Zeichen wie das Original.
    /// (Unter der Sperre der übrigen: in 32 Bit setzt ein neu startender
    /// Browser auch die Zähler der Probe zurück.)
    #[test]
    fn zeichennamen_wie_original() {
        c(zeichennamen_wie_original_innen);
    }

    fn zeichennamen_wie_original_innen() {
        unsafe extern "C" {
            fn ns_probe_zeichennamen(anzahl: *mut i32) -> i32;
        }
        let mut anzahl = 0;
        // SAFETY: Zeiger auf eine lokale Variable; ohne NetSurf-Zustand.
        let falsch = unsafe { ns_probe_zeichennamen(&mut anzahl) };
        assert_eq!(falsch, 0, "{falsch} von {anzahl} anders");
        assert!(anzahl > 6 * 11_000, "nur {anzahl} Folgen geprüft");
    }

    /// Z74: Unicode aus QuickJS statt utf8proc – für jedes Zeichen, das
    /// utf8proc kennt, dieselbe Antwort (Virama, Kombinationszeichen,
    /// Normalform C), dazu 300 000 Zufallsfolgen.
    #[test]
    fn unicode_wie_utf8proc() {
        c(unicode_wie_utf8proc_innen);
    }

    fn unicode_wie_utf8proc_innen() {
        unsafe extern "C" {
            fn ns_probe_unicode_alle(was: i32, erste: *mut u32, geprueft: *mut u32) -> i32;
            fn ns_probe_unicode_folgen(runden: u32) -> i32;
        }
        for (was, name, mindestens) in [(0, "Virama", 250_000), (1, "Kategorie M", 30_000), (2, "NFC", 250_000)] {
            let (mut erste, mut geprueft) = (0, 0);
            // SAFETY: Zeiger auf lokale Variablen.
            let falsch = unsafe { ns_probe_unicode_alle(was, &mut erste, &mut geprueft) };
            assert_eq!(falsch, 0, "{name}: {falsch} von {geprueft} anders, zuerst U+{erste:04X}");
            assert!(geprueft > mindestens, "{name}: nur {geprueft} Zeichen geprüft");
        }
        // SAFETY: ohne Zeiger.
        assert_eq!(unsafe { ns_probe_unicode_folgen(300_000) }, 0);
    }

    #[test]
    fn zeichensaetze_ueber_parserutils() {
        c(zeichensaetze_ueber_parserutils_innen);
    }

    fn zeichensaetze_ueber_parserutils_innen() {
        // UTF-8 → ISO-8859-1 und zurück
        let latin1 = zeichensatz(0, "Grüße".as_bytes(), "ISO-8859-1").unwrap();
        assert_eq!(latin1, b"Gr\xFC\xDFe");
        assert_eq!(zeichensatz(1, &latin1, "ISO-8859-1").unwrap(), "Grüße".as_bytes());
        // Windows-1252: € = 0x80
        assert_eq!(zeichensatz(0, "5 €".as_bytes(), "Windows-1252").unwrap(), b"5 \x80");
        // ISO-8859-5 (Kyrillisch)
        assert_eq!(zeichensatz(0, "Привет".as_bytes(), "ISO-8859-5").unwrap(), b"\xBF\xE0\xD8\xD2\xD5\xE2");
        // Zeichensätze ohne Codec in libparserutils (z. B. UTF-16LE) → abgelehnt
        assert!(zeichensatz(0, b"A", "UTF-16LE").is_none());
        // nicht darstellbar: € in ISO-8859-1 → Fehler; als HTML → &#x0020ac;
        assert!(zeichensatz(0, "5 €".as_bytes(), "ISO-8859-1").is_none());
        assert_eq!(zeichensatz(2, "5 € <b>".as_bytes(), "ISO-8859-1").unwrap(), b"5 &#x0020ac; &#x00003c;b&#x00003e;");
        // unbekannter Zeichensatz
        assert!(zeichensatz(0, b"x", "KEIN-ZEICHENSATZ").is_none());
    }

    /// firmware/komponenten/esp32os/p384.c gegen Werte aus einer eigenen
    /// Rechnung mit ganzen Zahlen (samt Sonderfällen: gleiche und entgegen-
    /// gesetzte Punkte, 0, n-1).
    #[test]
    fn p384_rechnet_richtig() {
        unsafe extern "C" {
            fn esp32os_p384(rx: *mut u32, ry: *mut u32, u1: *const u32, u2: *const u32, qx: *const u32, qy: *const u32) -> i32;
        }
        let zahl = |s: &str| {
            let mut w = [0u32; 12];
            for (i, w) in w.iter_mut().enumerate() {
                *w = u32::from_str_radix(&s[88 - 8 * i..96 - 8 * i], 16).unwrap();
            }
            w
        };
        let (mut n, mut unendlich) = (0, 0);
        for z in include_str!("../tests/p384.txt").lines() {
            let f: Vec<&str> = z.split(' ').collect();
            let (u1, u2, qx, qy) = (zahl(f[0]), zahl(f[1]), zahl(f[2]), zahl(f[3]));
            let (mut x, mut y) = ([0u32; 12], [0u32; 12]);
            // SAFETY: alle Felder haben 12 Worte
            let r = unsafe { esp32os_p384(x.as_mut_ptr(), y.as_mut_ptr(), u1.as_ptr(), u2.as_ptr(), qx.as_ptr(), qy.as_ptr()) };
            if f[4] == "0" {
                assert_eq!(r, 0, "Zeile {n}");
                unendlich += 1;
            } else {
                assert_eq!((r, x, y), (1, zahl(f[4]), zahl(f[5])), "Zeile {n}");
            }
            n += 1;
        }
        assert!(n == 50 && unendlich >= 3, "{n} {unendlich}");
    }

    /// c/entpacken.c: gzip in beliebigen Stücken, abgeschnitten und kaputt.
    #[test]
    fn gzip_beim_empfang_entpacken() {
        type Aus = unsafe extern "C" fn(*mut core::ffi::c_void, *const u8, usize) -> bool;
        unsafe extern "C" {
            fn ns_entpacker_neu(holen: unsafe extern "C" fn(usize) -> *mut core::ffi::c_void, geben: unsafe extern "C" fn(*mut core::ffi::c_void)) -> *mut core::ffi::c_void;
            fn ns_entpacken(e: *mut core::ffi::c_void, daten: *const u8, n: usize, aus: Aus, wer: *mut core::ffi::c_void) -> bool;
            fn ns_entpacker_ganz(e: *const core::ffi::c_void) -> bool;
            fn ns_entpacker_weg(e: *mut core::ffi::c_void);
            fn malloc(n: usize) -> *mut core::ffi::c_void;
            fn free(p: *mut core::ffi::c_void);
        }
        unsafe extern "C" fn sammeln(wer: *mut core::ffi::c_void, p: *const u8, n: usize) -> bool {
            // SAFETY: `wer` ist der Vec unten, `p` gilt für `n` Bytes.
            let (ziel, stueck) = unsafe { (&mut *wer.cast::<Vec<u8>>(), std::slice::from_raw_parts(p, n)) };
            ziel.extend_from_slice(stueck);
            ziel.len() < 1 << 20
        }
        // (gut, ganz, Klartext)
        let entpacken = |daten: &[u8], stueck: usize| {
            let mut klar = Vec::new();
            // SAFETY: Vertrag von c/entpacken.h.
            unsafe {
                let e = ns_entpacker_neu(malloc, free);
                assert!(!e.is_null());
                let gut = daten.chunks(stueck).all(|s| ns_entpacken(e, s.as_ptr(), s.len(), sammeln, (&raw mut klar).cast()));
                let ganz = ns_entpacker_ganz(e);
                ns_entpacker_weg(e);
                (gut, ganz, klar)
            }
        };
        let soll: Vec<u8> = (0..3000).flat_map(|i| format!("Zeile {i}\n").into_bytes()).collect();
        let gz = include_bytes!("../tests/seite.html.gz");
        for stueck in [1, 7, 1000, 8192] {
            assert_eq!(entpacken(gz, stueck), (true, true, soll.clone()), "Stücke zu {stueck}");
        }
        // Was nach dem Ende noch kommt, stört nicht
        assert_eq!(entpacken(&[&gz[..], b"mehr"].concat(), 4096), (true, true, soll.clone()));
        let (gut, ganz, klar) = entpacken(&gz[..gz.len() / 2], 512);
        assert!(gut && !ganz && !klar.is_empty() && soll.starts_with(&klar), "abgeschnitten");
        assert!(!entpacken(b"<html>kein gzip</html>", 100).0);
        let mut z = 1u32;
        for _ in 0..2000 {
            let mut k = gz.to_vec();
            for _ in 0..3 {
                z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = z as usize % k.len();
                k[i] ^= (z >> 24) as u8 | 1;
            }
            let (gut, ganz, klar) = entpacken(&k, 1000);
            assert!(!(gut && ganz) || klar == soll, "Fehler bemerkt");
        }
    }
}
