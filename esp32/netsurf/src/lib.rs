//! NetSurf-Browser (Auftrag 13.9): Upstream NetSurf 3.11 mit
//! Framebuffer-Frontend, JavaScript über QuickJS-ng (c/js_quickjs.c,
//! js/vorspann.js) und Neu-Layout nach DOM-Änderungen (c/neu_layout.c).
//! Auf 32 Bit (i686-Tests, Board) ein ESP32-OS-Programm „browser“ im
//! Kern-Fenster (c/flaeche_esp32os.c, Neustart c/programm_daten.c).
//! Quellen: `werkzeuge/quellen_holen.py` (festgelegte Archive, SHA-256).

pub mod aussehen;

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
    // SAFETY: nullterminierte Adresse, lebt bis zum Ende des Aufrufs.
    unsafe {
        ns_esp32os_main(url.as_ptr());
    }
}

/// B6: Textfeld-Fokus aus der fbtk-Kopie (jede Schreibmarke): am Board und
/// im 32-Bit-Programm an den Kern (Bildschirmtastatur erscheint und
/// verdeckt das Feld nicht), am PC (64 Bit) für die Tests festgehalten.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn ns_tastatur_fokus(an: i32, x: i32, y: i32, hoehe: i32) {
    #[cfg(target_pointer_width = "32")]
    {
        kern::sys::textfeld_fokus(an != 0);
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
fn bild_passt(pixel: u64) -> bool {
    let gesamt = kern::sys::programm_speicher_frei().is_none_or(|frei| frei as u64 >= pixel * 16 + 512 * 1024);
    let am_stueck = kern::sys::programm_speicher_groesster_block().is_none_or(|g| g as u64 >= pixel * 6 + 64 * 1024);
    gesamt && am_stueck
}

#[cfg(not(target_pointer_width = "32"))]
fn bild_passt(_pixel: u64) -> bool {
    true
}

/// Y1: Speicher, den ein verkleinertes Dekodieren (siehe [`dekodieren_in`])
/// höchstens brauchen darf – am Board, was frei und am Stück frei ist,
/// abzüglich der Reserven wie in [`bild_passt`]; am PC unbegrenzt.
#[cfg(target_pointer_width = "32")]
fn bild_budget() -> u64 {
    let gesamt = kern::sys::programm_speicher_frei().map_or(u64::MAX, |f| (f as u64).saturating_sub(512 * 1024) / 2);
    let am_stueck = kern::sys::programm_speicher_groesster_block().map_or(u64::MAX, |g| (g as u64).saturating_sub(64 * 1024));
    gesamt.min(am_stueck)
}

#[cfg(not(target_pointer_width = "32"))]
fn bild_budget() -> u64 {
    u64::MAX
}

/// B8 (c/bild.c): Bild dekodieren und in die Bitmap schreiben (nicht
/// vormultipliziertes RGBA, Byte-Lage `r`/`g`/`b`/`a` je Bildpunkt), um
/// `teiler` verkleinert (Mittelwert je Block). Rückgabe 1 = deckend,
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
    let voll = bild_passt(u64::from(w) * u64::from(h));
    dekodieren_in(d, aus, (breite, hoehe), zeile, teiler, [r, g, b, a], voll, bild_budget())
}

/// Kern von [`ns_bild_dekodieren`]. `voll`: das Bild passt in voller Grösse
/// in den Speicher (schneller Weg, am Board JPEG über die JPEG-Einheit).
/// Sonst (Y1, z. B. ein 800×640-Titelbild bei 20min.ch auf fast vollem
/// Heap) wird es stückweise gelesen und schon beim Dekodieren verkleinert
/// (JPEG in der IDCT um 1/2–1/8, PNG zeilenweise), so dass höchstens
/// `budget` Byte gebraucht werden, und dann auf die Bitmap gemittelt.
#[allow(clippy::too_many_arguments)]
fn dekodieren_in(d: &[u8], aus: &mut [u8], (breite, hoehe): (u32, u32), zeile: usize, teiler: u32, lage: [u8; 4], voll: bool, budget: u64) -> i32 {
    let bild = if voll {
        match kolibri::dekoder::dekodieren(d) {
            Ok((_, mut v)) if !v.is_empty() => v.swap_remove(0),
            _ => return -1,
        }
    } else {
        let lesen = |ab: u64, puffer: &mut [u8]| -> usize {
            let ab = (ab as usize).min(d.len());
            let n = puffer.len().min(d.len() - ab);
            puffer[..n].copy_from_slice(&d[ab..ab + n]);
            n
        };
        match kolibri::dekoder::verkleinert(lesen, u64::MAX, budget) {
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
    if !voll && (bild.w * 2 < breite || bild.h * 2 < hoehe) {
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
    fn ns_probe_css_auswahl_fehler() -> i32;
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
    fn ns_eingabe_art(text: *const core::ffi::c_char, aus: *mut u8, max: usize) -> i32;
    fn ns_probe_setenv(name: *const core::ffi::c_char, wert: *const core::ffi::c_char) -> i32;
    fn ns_probe_lauf(
        url: *const core::ffi::c_char,
        breite: i32,
        hoehe: i32,
        ms: i32,
        js: i32,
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

/// Wie [`lauf`], mit `js` = JavaScript eingeschaltet (B7).
#[cfg(not(target_os = "espidf"))]
pub fn lauf_mit(url: &str, breite: i32, hoehe: i32, ms: i32, js: bool) -> Option<(i32, Bild)> {
    let u = std::ffi::CString::new(url).ok()?;
    let (mut p, mut b, mut h, mut z, mut n) = (core::ptr::null(), 0, 0, 0, 0);
    // SAFETY: Zeiger auf lokale Variablen; das Bild bleibt bis zum nächsten
    // Lauf gültig und wird sofort kopiert.
    let r = unsafe { ns_probe_lauf(u.as_ptr(), breite, hoehe, ms, i32::from(js), &mut p, &mut b, &mut h, &mut z, &mut n) };
    if p.is_null() || b <= 0 || h <= 0 {
        return None;
    }
    let mut px = Vec::with_capacity((b * h) as usize);
    for y in 0..h as usize {
        for x in 0..b as usize {
            // SAFETY: innerhalb des kopierten Puffers (zeile × hoehe Byte).
            px.push(unsafe { core::ptr::read_unaligned(p.add(y * z as usize + x * 4).cast::<u32>()) });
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
    use std::sync::Mutex;

    /// NetSurf ist einfädig gebaut (z. B. zwischengespeicherter iconv-
    /// Deskriptor in utils/utf8.c): Tests nacheinander.
    static NACHEINANDER: Mutex<()> = Mutex::new(());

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
            *ERGEBNIS.lock().unwrap() = Some(r);
        }
        static EINTRAG: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "netsurf_test", heap_kb: 128 * 1024, stapel_kb: 2048, start };
        let _a = allein();
        kern::init(&kern::PC, kolibri::PROGRAMME);
        *AUFTRAG.lock().unwrap() = Some(f);
        *ERGEBNIS.lock().unwrap() = None;
        let pid = kern::starte(&EINTRAG).expect("Programm startet");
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
        // 32 Bit: jeder Test ist ein neuer Programmstart (siehe c())
        if cfg!(target_pointer_width = "32") || std::env::var_os("NS_EINZELN").is_some() {
            return false;
        }
        let aus = std::process::Command::new(std::env::current_exe().expect("Testprogramm"))
            .args([&format!("tests::{name}"), "--exact", "--test-threads=1", "--nocapture", "--include-ignored"])
            .env("NS_EINZELN", "1")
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
try {{ fetch('/x', {{ method: 'PUT' }}).catch(e => console.log('methode', e.message)); }} catch (e) {{ console.log('methode sofort', e.message); }}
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
            "log: methode fetch: Methode PUT nicht unterstützt (GET, HEAD, POST)",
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
        unsafe extern "C" {
            fn ns_css_stueck(k: *const core::ffi::c_void, s: *const u8, n: usize, aus_n: *mut usize) -> *mut u8;
            fn ns_css_ende(k: *const core::ffi::c_void, aus_n: *mut usize) -> *mut u8;
            #[cfg(not(target_pointer_width = "32"))]
            fn free(p: *mut core::ffi::c_void);
        }
        let css = ".k{border-radius:12px 12px 0 0;box-shadow:inset 0 0 2px #000, -2px 3px 4px rgb(0 0 0 / 50%) !important;columns:3}\n\
                   @media (min-width:10px){.g,.h > p{display:grid;grid-template-columns:1fr 2fr;gap:4px}}\n\
                   .r{border-radius:50%}.n{box-shadow:none}.f{grid-template-columns:repeat(auto-fill,minmax(120px,1fr))}";
        let schluessel = 0x5933usize as *const core::ffi::c_void;
        let mut text = String::new();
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
        println!("{text}");
        for erwartet in [
            ".k{column-width:12px;column-count:auto;page-break-before:auto;page-break-after:avoid",
            "column-rule-style:dashed !important;column-gap:2px !important;column-rule-width:3px !important;orphans:5 !important;column-rule-color:rgba(0,0,0,0.5) !important",
            "display:flex;flex-wrap:wrap;align-items:stretch",
            ".g>*:nth-child(2n+1){flex:0 0 auto;width:33.33%",
            ".h > p>*:nth-child(2n+2){flex:0 0 auto;width:66.67%",
            ".r{column-width:auto;column-count:50",
            ".n{column-rule-style:none}",
            ".f>*{flex:1 1 120px;min-width:0}",
        ] {
            assert!(text.contains(erwartet), "fehlt: {erwartet}\n{text}");
        }
        assert!(!text.contains("columns"), "Autor-Hilfseigenschaften verworfen\n{text}");
        // `gap` kennt libcss nicht: bleibt stehen (als CSS-Lücke gezählt)
        assert!(text.contains("gap:4px"), "gap bleibt\n{text}");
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
        // columns/orphans des Autors verworfen: keine Ecken, kein Schatten
        assert_eq!(px(150, 130), 0x00_0080, "Mehrspalten-Angaben ohne Wirkung");
        // Klasse eines vorhandenen class-Attributs ersetzt (libdom-Kopie dom_element_kopie)
        assert_eq!(px(270, 140), 0x80_0000, "Klasse per Skript entfernt");
        let (mut ra, mut sc, mut gr, mut ve) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: Zähler aus c/css_vorbereitung.c.
        unsafe { ns_css_y3_stand(&mut ra, &mut sc, &mut gr, &mut ve) };
        assert!(ra >= 2 && sc >= 1 && gr >= 1 && ve >= 3, "Zähler: Radius {ra}, Schatten {sc}, Grid {gr}, verworfen {ve}");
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
        // (NetSurf nimmt die Höhe aus rows: 37), Link 157–197. Tippen ohne Antippen (Fokus vom Skript), Eingabe,
        // „z“ ersetzt die Auswahl, Link antippen, Kästchen antippen.
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:T:abc\\n;1600:T:z\\n;2200:100:177;2600:20:100"));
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
        // Liste ab y 40: Menü öffnet darunter, Einträge bei y 79/98/118
        // (Bild beim Erkunden). „eins“ wählen, später Menü offen lassen.
        assert!(c_umgebung("NS_TEST_EINGABE", "1000:50:52;1400:40:79;2200:50:52"));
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
        assert!(blau(px(150, 118)), "„drei“ markiert: {:06x}", px(150, 118));
        assert!(!blau(px(150, 79)), "„eins“ nicht markiert: {:06x}", px(150, 79));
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
        // drei Zeilen Text im Menü (y 70–125), darunter nichts mehr
        assert!(zeile(70, 127) > 0, "Menü mit drei Zeilen: {baender:?}");
        assert_eq!(zeile(132, 185), 0, "keine weiteren Zeilen im Menü: {baender:?}");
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
        // Menü unter der Liste (wie javascript_auswahl): drei Zeilen y 70–127,
        // darunter nichts (die zweite Liste steht tiefer)
        assert!(zeile(70, 127) > 0, "Menü mit Zeilen: {baender:?}");
        assert_eq!(zeile(132, 185), 0, "keine weiteren Zeilen im Menü: {baender:?}");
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

    /// Z25: Ersetzt eine Seite `__ns_proto` und legt darin selbst eine Hülle
    /// für denselben Knoten an, bleibt es bei einer Hülle je Knoten.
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
let innen = null, tiefe = 0;
globalThis.__ns_proto = (typ, name) => { if (tiefe++ === 0) innen = document.getElementById('x'); return alt(typ, name); };
const aussen = document.getElementById('x');
globalThis.__ns_proto = alt;
console.log('huelle', innen === aussen, aussen === document.getElementById('x'), aussen.textContent);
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
const N = 6000000, t0 = Date.now();
let i = 0;
function g() { if (++i < N) Promise.resolve().then(g); else console.log('kette fertig', i, Date.now() - t0 > 500); }
Promise.resolve().then(g);
setTimeout(() => console.log('zwischendurch', i > 0 && i < N), 10);
</script></body></html>"#;
        let (r, _bild) = lauf_mit(&data_url(html), 480, 320, 8000, true).expect("Bild");
        assert_eq!(r, 0, "Frontend endet normal");
        let k = js_konsole(true);
        println!("{k}");
        for z in ["log: zwischendurch true\n", "log: kette fertig 6000000 true\n"] {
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
        assert!(blau(px(150, 98)), "„B“ markiert: {:06x}", px(150, 98));
        assert!(!blau(px(150, 79)), "„A“ nicht markiert: {:06x}", px(150, 79));
        assert!(!blau(px(150, 118)), "keine markierte dritte Zeile: {:06x}", px(150, 118));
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
        static BROWSER: kern::ProgrammEintrag = kern::ProgrammEintrag { name: "browser", heap_kb: 64 * 1024, stapel_kb: 2048, start: programm };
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
            ("localhost:8080/test", 2, "localhost:8080/test"),
            ("192.168.1.10", 2, "192.168.1.10"),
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

    /// B2: Startseite (eigene Ressource) mit grossem Suchfeld
    #[test]
    fn startseite_mit_suchfeld() {
        c(startseite_mit_suchfeld_innen);
    }

    fn startseite_mit_suchfeld_innen() {
        if im_eigenen_prozess("startseite_mit_suchfeld") {
            return;
        }
        ressourcen();
        let (r, bild) = lauf("resource:welcome.html", 800, 480, 1500).expect("Bild");
        assert_eq!(r, 0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        // ohne Werkzeugleiste (die Adresszeile zeigt den lokalen Pfad)
        let oben = 42 * bild.breite as usize;
        std::fs::write(dir.join("b2_pc_startseite.png"), spatz::image::encode_png(bild.breite, bild.hoehe - 42, &bild.px[oben..])).unwrap();
        // blauer Knopf „Suchen“ (#1364e0), daneben das weisse Suchfeld
        let punkte = |farbe: u32| bild.px.iter().filter(|&&p| p & 0xFF_FFFF == farbe).count();
        assert!(punkte(0x13_64e0) > 2500, "Knopf blau: {}", punkte(0x13_64e0));
        assert!(punkte(0xFF_FFFF) > 12_000, "Suchfeld weiss: {}", punkte(0xFF_FFFF));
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
        let t = std::time::Instant::now();
        // NS_JS=0: ohne JavaScript (Y2: Speicherbedarf einer Seite ohne JS)
        let js = std::env::var("NS_JS").map_or(true, |v| v != "0");
        let (r, bild) = lauf_mit(&seite, b, h, ms, js).expect("Bild");
        println!("Ende {r} nach {:?}, Neu-Layouts {}", t.elapsed(), neu_layouts());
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
        let ziel = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/seite_ueber_proxy.png");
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
        // Q2.4: die Meldungsleiste (22 px) liegt über dem oberen Rand der Seite
        assert!(blau >= 200 * 70 && rot == 0, "blau {blau}, rot {rot}");
        // Q2.4: Hinweis in der Meldungsleiste oben (gelb), auf Deutsch
        assert_eq!(meldung(), "JavaScript-Speicher voll – Seite ohne JavaScript angezeigt");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste oben im Bild");
        std::fs::write(dir.join("q24_pc_js_speicher_voll.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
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
        let (r, bild) = lauf_mit(&data_url(&html), 480, 320, 6000, true).expect("Bild");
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
        assert_eq!(unsafe { ns_abruf_grenze_von_text(z.as_ptr()) }, menge / 2, "Hälfte des Empfangenen");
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
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 2500, false).expect("Bild");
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
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 2500, false).expect("Bild");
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
        c(meldungsleiste_laedt_innen);
    }

    fn meldungsleiste_laedt_innen() {
        if im_eigenen_prozess("meldungsleiste_laedt") {
            return;
        }
        ressourcen();
        let port = pruefserver(|_| {
            std::thread::sleep(std::time::Duration::from_secs(4));
            (200, "Content-Type: text/html\r\n", "<html><body>spaet</body></html>".into())
        });
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 640, 360, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        assert!(meldung().starts_with("Lädt"), "während des Ladens: {:?}", meldung());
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
.a { color: var(--farbe); width: calc(100% - 10px); gap: 8px; -webkit-box-flex: 1; -webkit-line-clamp: 2; }
.b { margin: var(--abstand); color: blue; width: 50%; display: grid; }
</style></head><body style="margin:0"><div class="a b">x</div></body></html>"#;
        let (r, _bild) = lauf(&data_url(html), 320, 200, 1500).expect("Bild");
        assert_eq!(r, 0);
        let (arten, text) = css_luecken(30);
        println!("CSS-Lücken ({arten}): {text}");
        for erwartet in ["-webkit-* 2", "calc() 1", "gap 1"] {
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

    /// Rückfallebene, Zeitgrenze: erscheint eine Seite nicht rechtzeitig
    /// (hier: Skript vom Prüfserver kommt erst nach 300 ms, Grenze 1 ms per
    /// NS_RUECKFALL_MS), wird JavaScript für sie abgeschaltet – das Skript
    /// läuft nicht mehr, die Seite wird ohne JavaScript neu geholt (B10) und
    /// zeigt ihr `<noscript>`. Y1: Das Skript kommt hier erst nach 2,5 s –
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
        // B10: die Seite wird ohne JavaScript neu geholt, das Skript nicht
        assert_eq!(a.iter().filter(|p| p.as_str() == "/seite").count(), 2, "Seite ohne JS neu geholt: {a:?}");
        assert_eq!(a.iter().filter(|p| p.as_str() == "/langsam.js").count(), 1, "Skript einmal geholt: {a:?}");
        let rot = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0xFF_0000).count();
        assert_eq!(rot, 0, "Skript lief nicht mehr");
        let blau = bild.px.iter().filter(|&&p| p & 0xFF_FFFF == 0x00_00FF).count();
        // Q2.4: die Meldungsleiste (22 px) liegt über dem oberen Rand der Seite
        assert!(blau >= 200 * 78, "<noscript> der neu geladenen Seite sichtbar ({blau} px)");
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
        // Stern (merken) – Link zu B – Adressleiste antippen (leert sie) und
        // Adresse von C tippen – Menü (ohne Kern: gleich die Liste)
        let auf = |ms: u32, name: &str| {
            let (x, y) = knopf(name, 800);
            format!("{ms}:{x}:{y}")
        };
        let schritte = [
            auf(1000, "stern"),
            "1500:150:170".to_string(),
            auf(2500, "adresse"),
            format!("2800:T:http://127.0.0.1:{port}/c\\n"),
            // zweite Eingabe gleich danach: die Leiste muss wieder leer sein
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
        let (r, bild) = lauf_mit(&format!("http://127.0.0.1:{port}/a"), 800, 480, 6000, false).expect("Bild");
        assert_eq!(r, 0);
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
        let _ = std::fs::remove_dir_all(&ordner);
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

    /// PNG des Bildes, Adressfeld weiss (Prüfserver mit wechselndem Port –
    /// das Erwartungsbild soll sich nicht bei jedem Lauf ändern).
    fn ohne_adresse(bild: &Bild) -> Vec<u8> {
        let mut px = bild.px.clone();
        let b = bild.breite as usize;
        for y in 3..37.min(bild.hoehe as usize) {
            for x in 334..(b.saturating_sub(92)) {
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

    /// Y1: passt ein Bild in voller Grösse nicht in den Speicher, wird es
    /// beim Dekodieren verkleinert (JPEG in der IDCT, PNG zeilenweise) und
    /// auf die Bitmap gemittelt – das Ergebnis gleicht dem schnellen Weg.
    /// Reicht auch das nicht (Budget 1 KB), kommt -3 (Speicher).
    #[test]
    fn bild_verkleinert_dekodiert_bei_knappem_speicher() {
        let ordner = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/tests/bilder");
        for (datei, t) in [("foto.jpg", 2u32), ("progressiv.jpg", 2), ("foto.jpg", 3), ("transparent.png", 2)] {
            let d = std::fs::read(ordner.join(datei)).expect("Testbild");
            let (w, h) = kolibri::dekoder::masse(&d).expect("Masse");
            let (bw, bh) = (w.div_ceil(t), h.div_ceil(t));
            let zeile = bw as usize * 4;
            let mut schnell = vec![0u8; zeile * bh as usize];
            let mut klein = vec![0u8; zeile * bh as usize];
            let r1 = dekodieren_in(&d, &mut schnell, (bw, bh), zeile, t, [0, 1, 2, 3], true, u64::MAX);
            // Budget unter dem der vollen Grösse (JPEG ~5,5 Byte je Punkt,
            // dazu 2 × 256 KB Lesepuffer): erzwingt 1/2 oder kleiner
            let budget = 2 * u64::from(w) * u64::from(h) + 512 * 1024;
            let r2 = dekodieren_in(&d, &mut klein, (bw, bh), zeile, t, [0, 1, 2, 3], false, budget);
            assert!(r1 >= 0 && r2 == r1, "{datei}/{t}: schnell {r1}, verkleinert {r2}");
            let abw: u64 = schnell.iter().zip(&klein).map(|(&a, &b)| u64::from(a.abs_diff(b))).sum();
            let mittel = abw as f64 / schnell.len() as f64;
            println!("{datei} ({w}×{h}, Teiler {t}): mittlere Abweichung {mittel:.2}");
            assert!(mittel < 12.0, "{datei}/{t}: verkleinert weicht ab ({mittel:.2})");
            let r3 = dekodieren_in(&d, &mut klein, (bw, bh), zeile, t, [0, 1, 2, 3], false, 1024);
            assert_eq!(r3, -3, "{datei}: zu wenig Speicher gemeldet");
            // Budget nur für 1/8 (80×60 für eine 320×240-Bitmap): kein Mosaik
            if datei == "foto.jpg" && t == 2 {
                let r4 = dekodieren_in(&d, &mut klein, (bw, bh), zeile, t, [0, 1, 2, 3], false, 600_000);
                assert_eq!(r4, -3, "{datei}: unter halber Grösse leer statt Mosaik");
            }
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
        let (r, _bild) = lauf_mit(&seite, 800, 480, 2000, false).expect("Bild");
        assert_eq!(r, 0);
        let t = ablage_inhalt();
        println!("Zwischenablage: {t:?}");
        assert!(t.starts_with("Hallo Welt Ablage"), "markierter Text in der Zwischenablage: {t:?}");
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
        // Link zweimal antippen: test.bin und test (2).bin; dann der Link auf
        // die Datei, deren Übertragung abbricht (B-Review: halbe Datei weg)
        assert!(c_umgebung("NS_TEST_EINGABE", "1200:100:110;2500:100:110;3800:100:260"));
        let (r, _bild) = lauf_mit(&format!("http://127.0.0.1:{port}/"), 800, 480, 5500, false).expect("Bild");
        assert_eq!(r, 0);
        let dl = ordner.join("Downloads");
        let namen: Vec<String> = std::fs::read_dir(&dl).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        println!("Downloads: {namen:?}");
        assert_eq!(std::fs::read(dl.join("test.bin")).ok().as_deref(), Some(&inhalt[..]), "test.bin unverändert");
        assert_eq!(std::fs::read(dl.join("test (2).bin")).ok().as_deref(), Some(&inhalt[..]), "zweiter Download daneben");
        // SAFETY: Zähler aus c/download.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_downloads_fertig() }, 2);
        assert!(!dl.join("kaputt.bin").exists(), "abgebrochener Download gelöscht: {namen:?}");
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
        assert!(rot >= 300 * 78, "Anfang der Seite sichtbar ({rot} px)");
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
        // Q2.4: die Meldungsleiste (22 px) liegt über dem oberen Rand der Seite
        assert!(rot >= 300 * 78, "Anfang der Seite sichtbar ({rot} px)");
        assert_eq!(gruen, 0, "Ende der Seite abgeschnitten");
        // SAFETY: Zähler aus c/abruf.c, NetSurf läuft nicht mehr.
        assert_eq!(unsafe { ns_abruf_gekuerzt() }, 1);
        // Q2.4: Hinweis oben (am Board „nach 512 KB“)
        assert_eq!(meldung(), "Seite zu gross – nach 20 KB abgeschnitten");
        assert!(leiste_sichtbar(&bild, Meldungsfarbe::Hinweis), "gelbe Leiste oben im Bild");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/erwartet");
        std::fs::write(dir.join("q24_pc_zu_gross.png"), spatz::image::encode_png(bild.breite, bild.hoehe, &bild.px)).unwrap();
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
}
