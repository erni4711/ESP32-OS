//! ESP32-OS: Board-Plattform des Kerns (FreeRTOS).
//!
//! * Faden-Kontext im FreeRTOS-TLS-Zeiger `TLS_INDEX` (pthread benutzt andere).
//! * Programm-Tasks statisch erzeugt: Stapel im Prozess-Heap (PSRAM; optional
//!   PID-eigene Belegung im globalen Heap fuer native Apps),
//!   Task-Kopf (TCB) im internen RAM. Ein Faden endet, indem er sich selbst
//!   anhält (`vTaskSuspend(NULL)`); der Aufräumer löscht den angehaltenen
//!   Task (`vTaskDelete` – sofort, weil er nicht läuft) und gibt danach TCB
//!   und Stapel frei. Kein Warten auf die Idle-Tasks.
//! * Programm-Bereiche aus dem PSRAM.

use core::ffi::c_void;
use esp_idf_svc::sys;
use kern::heap::Heap;
use kern::{Faden, Lauf, Plattform};

/// FreeRTOS-TLS-Platz für den Faden-Kontext (sdkconfig: 3 Plätze).
const TLS_INDEX: i32 = 1;
/// Programme unter der Anzeige-/Eingabeschleife (5): ein rechnendes
/// Programm darf die Bedienung nie blockieren.
const PRIO: u32 = 3;

/// Frei unter jedem Stapel: Läuft er über, legt die Ausnahme dort ihre
/// Register ab (absturz.c, `__wrap_panicHandler`).
const STAPEL_RAND: usize = 1024;

struct Griff {
    handle: sys::TaskHandle_t,
    tcb: *mut sys::StaticTask_t,
    stapel: *mut u8,
    heap: *const Heap,
}

fn lesen() -> *mut Faden {
    // SAFETY: TLS des laufenden Tasks.
    unsafe { sys::pvTaskGetThreadLocalStoragePointer(core::ptr::null_mut(), TLS_INDEX).cast() }
}

fn setzen(f: *mut Faden) {
    // SAFETY: TLS des laufenden Tasks.
    unsafe { sys::vTaskSetThreadLocalStoragePointer(core::ptr::null_mut(), TLS_INDEX, f.cast()) }
}

extern "C" fn trampolin(arg: *mut c_void) {
    // arg = Fadenkontext aus `starten` (keine Box im System-Heap: am Board
    // endet ein Task ohne Abwickeln, eine Box bliebe liegen – Q4)
    kern::prozess::faden_eintritt(arg as usize);
    beenden();
}

fn starten(name: &str, stapel: usize, heap: &Heap, fd: usize) -> Option<usize> {
    let stapel = stapel.max(8 * 1024) & !15;
    // SAFETY: live context supplied by the kernel for this task.
    let st = unsafe { kern::prozess::stapel_holen(fd, heap, stapel + STAPEL_RAND) };
    if st.is_null() {
        return None;
    }
    // SAFETY: TCB muss intern liegen; Grösse aus den Bindungen.
    let tcb = unsafe {
        sys::heap_caps_malloc(
            core::mem::size_of::<sys::StaticTask_t>(),
            sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT,
        )
    }
    .cast::<sys::StaticTask_t>();
    if tcb.is_null() {
        // SAFETY: st stammt aus stapel_holen fuer diesen Prozess.
        unsafe { kern::prozess::stapel_frei(heap, st) };
        return None;
    }
    let mut cname = [0u8; 16];
    for (d, s) in cname.iter_mut().zip(name.bytes().take(15)) {
        *d = s;
    }
    let arg = fd as *mut c_void;
    // SAFETY: Stapel und TCB gehören dem Task, bis er gelöscht und abgeräumt ist.
    let handle = unsafe {
        sys::xTaskCreateStaticPinnedToCore(
            Some(trampolin),
            cname.as_ptr().cast(),
            stapel as u32,
            arg,
            PRIO,
            st.add(STAPEL_RAND).cast(),
            tcb,
            i32::MAX, // tskNO_AFFINITY (Makro, nicht in den Bindungen)
        )
    };
    if handle.is_null() {
        // SAFETY: Task wurde nicht erzeugt, alles wieder frei.
        unsafe {
            sys::heap_caps_free(tcb.cast());
            kern::prozess::stapel_frei(heap, st);
        }
        return None;
    }
    let g = Box::new(Griff { handle, tcb, stapel: st, heap: heap as *const Heap });
    Some(Box::into_raw(g) as usize)
}

/// Für [`kern::fenster::VORRANG_ZURUECK`]: Läuft gerade ein Programm mit
/// geliehenem Vorrang, bekommt es wieder seinen eigenen.
pub fn vorrang_zurueck() -> bool {
    if kern::prozess::eigene_tid().is_none() {
        return false;
    }
    // SAFETY: betrifft nur den laufenden Task.
    unsafe {
        let da = sys::uxTaskPriorityGet(core::ptr::null_mut());
        if da <= PRIO {
            return false;
        }
        // (solange der eigene ein anderer ist, bliebe der geliehene: erst
        // gleichziehen, dann beide senken)
        sys::vTaskPrioritySet(core::ptr::null_mut(), da);
        sys::vTaskPrioritySet(core::ptr::null_mut(), PRIO);
    }
    true
}

fn ausfuehren(f: Box<dyn FnOnce() + Send>) -> Lauf {
    f();
    Lauf::Normal
}

fn beenden() -> ! {
    // Anhalten statt selbst löschen: der Aufräumer löscht den Task, sobald er
    // angehalten ist, und gibt dann TCB und Stapel frei.
    loop {
        // SAFETY: hält den laufenden Task an.
        unsafe { sys::vTaskSuspend(core::ptr::null_mut()) };
    }
}

fn weg(g: usize) -> bool {
    // SAFETY: Griff lebt bis `freigeben`; nur der Aufräumer fragt. Gefragt
    // wird erst, wenn der Faden sich beim Kern abgemeldet hat – angehalten
    // heisst dann: er steht in `beenden`.
    let g = unsafe { &*(g as *const Griff) };
    // SAFETY: TCB gehört uns (statisch), bleibt gültig.
    unsafe { sys::eTaskGetState(g.handle) == sys::eTaskState_eSuspended }
}

unsafe extern "C" {
    /// komponenten/esp32os/faden_ende.c
    fn esp32os_faden_werte_weg(tot: sys::TaskHandle_t);
}

fn freigeben(g: usize) {
    // SAFETY: Griff aus `starten`, Task angehalten.
    let g = unsafe { Box::from_raw(g as *mut Griff) };
    // SAFETY: Der Task läuft nicht → vTaskDelete räumt sofort ab (TLS-
    // Rückrufe in diesem Faden); danach sind TCB und Stapel frei. Der Heap
    // des Programms lebt noch (Bereich wird danach freigegeben).
    unsafe {
        esp32os_faden_werte_weg(g.handle);
        sys::vTaskDelete(g.handle);
        sys::heap_caps_free(g.tcb.cast());
        kern::prozess::stapel_frei(&*g.heap, g.stapel);
    }
}

fn stapel_frei(g: usize) -> Option<usize> {
    // SAFETY: the kernel holds the owning process table lock; cleanup cannot
    // delete this task or its handle while the high-water mark is sampled.
    let g = unsafe { &*(g as *const Griff) };
    // ESP-IDF reports bytes, unlike the standard FreeRTOS word count.
    Some(unsafe { sys::uxTaskGetStackHighWaterMark(g.handle) } as usize)
}

/// Fremden Programm-Task anhalten (Zwangsbeenden, A6).
fn anhalten(g: usize) -> bool {
    // SAFETY: Griff lebt bis `freigeben` (nur der Kern ruft, unter seiner
    // Prozesstabelle).
    let g = unsafe { &*(g as *const Griff) };
    // SAFETY: gültiger Task; vTaskSuspend auf einen anderen Task ist erlaubt.
    // Läuft er gerade auf dem anderen Kern, nimmt vTaskSuspend ihn nur aus
    // der Bereitliste und stösst den Kern an – er rechnet noch, bis dieser
    // wechselt. Erst wenn er angehalten ist UND auf keinem Kern mehr läuft,
    // steht er (angehalten kann er nicht wieder an die Reihe kommen); erst
    // dann darf der Kern seinen Zustand (`im_kern`) lesen.
    unsafe {
        sys::vTaskSuspend(g.handle);
        for _ in 0..50 {
            let laeuft = (0..2).any(|k| sys::xTaskGetCurrentTaskHandleForCore(k) == g.handle);
            if !laeuft && sys::eTaskGetState(g.handle) == sys::eTaskState_eSuspended {
                return true;
            }
            sys::vTaskDelay(1);
        }
        // Steht nach 50 ms noch nicht: weiterlaufen lassen, nicht anhaltbar
        sys::vTaskResume(g.handle);
        false
    }
}

fn fortsetzen(g: usize) {
    // SAFETY: wie `anhalten`.
    let g = unsafe { &*(g as *const Griff) };
    // SAFETY: gültiger, angehaltener Task.
    unsafe { sys::vTaskResume(g.handle) };
}

/// Minimum pool size; LCD-X also uses this as its fixed pool size.
const POOL_MIN: usize = 8 * 1024 * 1024;
/// So viel grösster freier PSRAM-Block bleibt dem System, wenn ein Bereich
/// am Pool vorbei aus dem System-Heap kommt.
const RUECKFALL_RESERVE: usize = 2 * 1024 * 1024;

/// Stand des Pools (frei, grösstes Stück, Gesamtgrösse, Systemblöcke) in KB.
pub fn pool_stand() -> Option<(usize, usize, usize, usize)> {
    pool_standwerte().map(|(f, b, g, s)| (f / 1024, b / 1024, g / 1024, s / 1024))
}

/// Stand des reservierten Pools in Bytes.
pub fn pool_stand_bytes() -> Option<(usize, usize, usize)> {
    pool_standwerte().map(|(frei, block, groesse, _)| (frei, block, groesse))
}

fn pool_standwerte() -> Option<(usize, usize, usize, usize)> {
    let (frei, block, system) = kern::bereichspool::stand()?;
    let groesse = POOL_GROESSE.load(core::sync::atomic::Ordering::Relaxed);
    Some((frei, block, groesse, system))
}
static POOL_GROESSE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// M4: Pool für Programmbereiche (kern::bereichspool) – einmal reserviert:
/// grösster freier PSRAM-Block ohne das, was dem System bleibt
/// (`kern::bereichspool::system_reserve`). Ohne Pool lagen die Bereiche
/// zwischen den System-Belegungen, der PSRAM zerfiel (Dauertest: 10 MB frei,
/// grösster Block 6 MB, Browser startete nicht).
///
/// Angelegt wird er nach Anzeige und Pipeline (deren Bildspeicher müssen
/// vorher liegen, sonst bliebe dem System zu wenig; erster Versuch am
/// Board: Pool beim ersten Programmstart nach 2,9 s, danach nur 1,3 MB PSRAM
/// für das System). Programme, die vorher starten, kommen aus dem
/// System-Heap.
///
/// `vorab`: Bytes, die schon liegen und sonst erst danach kämen; sie zählen
/// zum Teil des Systems.
pub fn pool_anlegen(vorab: usize) {
    if kern::bereichspool::angelegt() {
        return;
    }
    // SAFETY: reine Abfrage.
    let block = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_SPIRAM) };
    let groesse = kern::bereichspool::groesse(block.saturating_add(vorab))
        .min(block);
    // LCD-X reserviert genau 8 MiB; weitere Programmbereiche nutzen den System-Rueckfall.
    let groesse = if cfg!(feature = "waveshare-lcd-x") { groesse.min(POOL_MIN) } else { groesse };
    if groesse < POOL_MIN {
        log::warn!("Programm-Pool: PSRAM-Block nur {} KB – ohne Pool", block / 1024);
        return;
    }
    // SAFETY: Belegung im PSRAM, lebt für immer (Pool).
    let p = unsafe { sys::heap_caps_malloc(groesse, sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT) };
    if !p.is_null() {
        kern::bereichspool::anlegen(p as usize, groesse);
        POOL_GROESSE.store(groesse, core::sync::atomic::Ordering::Relaxed);
        log::info!("Programm-Pool: {} KB reserviert (PSRAM-Block war {} KB, davor {} KB)", groesse / 1024, block / 1024, vorab / 1024);
    } else {
        log::error!("Programm-Pool: Reservierung von {} KB fehlgeschlagen", groesse / 1024);
    }
}

fn holen(n: usize) -> *mut u8 {
    if let Some(a) = kern::bereichspool::bereich_holen(n) {
        return a as *mut u8;
    }
    let mit_pool = kern::bereichspool::angelegt();
    // Rückfall: System-Heap (Pool voll oder nicht angelegt). Mit Pool nur,
    // wenn dem System danach noch RUECKFALL_RESERVE bleibt – sonst endet der
    // Start mit „kein Speicher“ statt die Reserve für Fenster, WLAN und Kern
    // zu leeren (Review 24.11.).
    if mit_pool {
        // SAFETY: reine Abfrage.
        let block = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT) };
        if block < n.saturating_add(RUECKFALL_RESERVE) {
            return core::ptr::null_mut();
        }
    }
    // SAFETY: einfache Belegung im PSRAM.
    unsafe { sys::heap_caps_malloc(n, sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT) }.cast()
}

fn frei(p: *mut u8, n: usize) {
    if kern::bereichspool::bereich_frei(p as usize, n) {
        return;
    }
    // SAFETY: p aus `holen` (Rückfall).
    unsafe { sys::heap_caps_free(p.cast()) }
}

/// Plattform des Boards.
pub static BOARD: Plattform = Plattform {
    faden_lesen: lesen,
    faden_setzen: setzen,
    task_starten: starten,
    ausfuehren,
    task_beenden: beenden,
    task_weg: weg,
    task_freigeben: freigeben,
    task_stapel_frei: Some(stapel_frei),
    task_anhalten: Some(anhalten),
    task_fortsetzen: fortsetzen,
    bereich_holen: holen,
    bereich_frei: frei,
    panik_beendet_task: true,
    system_frei,
    system_frei_gesamt,
    #[cfg(feature = "native-global-heap")]
    native_heap_alloc: |layout| unsafe {
        sys::heap_caps_aligned_alloc(
            layout.align(), layout.size(), sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT,
        ).cast()
    },
    #[cfg(feature = "native-global-heap")]
    native_heap_free: |pointer, _| unsafe { sys::heap_caps_free(pointer.cast()) },
    intern_frei,
};

fn intern_frei() -> usize {
    // SAFETY: reine Abfrage der Heap-Verwaltung.
    unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL) }
}

/// D5: vom Ausnahme-Handler (absturz.c) gefragt – darf der Fehler nur das
/// Programm beenden? Im Handler: nur Atomics (siehe kern::hw_fehler_abfangen).
#[unsafe(no_mangle)]
pub extern "C" fn esp32os_programm_fehler_abfangen(ursache: u32, pc: u32, adresse: u32, ra: u32) -> bool {
    kern::hw_fehler_abfangen(ursache, pc, adresse, ra)
}

/// D5: Ziel der Umleitung – läuft wieder im Faden des Programms.
#[unsafe(no_mangle)]
pub extern "C" fn esp32os_programm_fehler_ende() -> ! {
    // Ausgabe im Kern-Abschnitt (System-Heap), wie der Panik-Hook
    kern::kern_abschnitt(|| log::error!("Hardware-Fehler in Programm {:?} – nur dieses Programm wird beendet", kern::eigene_pid()));
    kern::hw_fehler_beenden()
}

fn system_frei() -> usize {
    // SAFETY: reine Abfrage der Heap-Verwaltung.
    unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT) }
}

fn system_frei_gesamt() -> usize {
    // SAFETY: reine Abfrage der Heap-Verwaltung.
    unsafe { sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM | sys::MALLOC_CAP_8BIT) }
}

/// Selbsttest K1 am Board (Build mit `KERN_SELBSTTEST=1`): startet Programme,
/// die normal enden, abstürzen, beendet werden und den Heap sprengen, und
/// meldet das Ergebnis im Log.
pub mod selbsttest {
    use core::sync::atomic::{AtomicBool, Ordering};
    use kern::{Ende, ProgrammEintrag};
    use std::time::{Duration, Instant};

    static LAEUFT: AtomicBool = AtomicBool::new(false);

    fn normal() {
        let v = vec![7u8; 100 * 1024];
        core::hint::black_box(&v);
    }
    fn absturz() {
        panic!("Absicht");
    }
    /// Ruft sich auf, bis der Stapel überläuft.
    #[inline(never)]
    fn tiefer(n: u32) -> u32 {
        let v = core::hint::black_box([n; 64]);
        if n == u32::MAX { 0 } else { tiefer(n + 1) + v[(n % 64) as usize] }
    }
    fn stapel_voll() {
        core::hint::black_box(tiefer(0));
    }
    fn endlos() {
        LAEUFT.store(true, Ordering::SeqCst);
        loop {
            kern::pruefe_ende();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn gierig() {
        let mut v: Vec<Vec<u8>> = Vec::new();
        loop {
            v.push(vec![0u8; 32 * 1024]);
            kern::pruefe_ende();
        }
    }

    /// 20 Nebenfäden à 16 KB Stapel nacheinander in 256 KB Heap: geht nur,
    /// wenn beendete Fäden ihren Stapel sofort zurückgeben.
    fn faeden() {
        for _ in 0..20 {
            let fertig = std::sync::Arc::new(AtomicBool::new(false));
            let f2 = fertig.clone();
            if kern::faden_starten(16, Box::new(move || f2.store(true, Ordering::SeqCst))).is_none() {
                panic!("Faden startet nicht");
            }
            while !fertig.load(Ordering::SeqCst) {
                kern::pruefe_ende();
                std::thread::sleep(Duration::from_millis(2));
            }
            std::thread::sleep(Duration::from_millis(60));
            kern::pruefe_ende();
        }
    }

    pub static PROGRAMME: &[ProgrammEintrag] = &[
        ProgrammEintrag { name: "faeden", heap_kb: 256, bild_kb: 0, stapel_kb: 16, start: faeden },
        ProgrammEintrag { name: "normal", heap_kb: 256, bild_kb: 0, stapel_kb: 16, start: normal },
        ProgrammEintrag { name: "absturz", heap_kb: 32, bild_kb: 0, stapel_kb: 16, start: absturz },
        ProgrammEintrag { name: "stapel", heap_kb: 32, bild_kb: 0, stapel_kb: 16, start: stapel_voll },
        ProgrammEintrag { name: "endlos", heap_kb: 32, bild_kb: 0, stapel_kb: 16, start: endlos },
        ProgrammEintrag { name: "gierig", heap_kb: 256, bild_kb: 0, stapel_kb: 16, start: gierig },
    ];

    fn warte(pid: u32) -> Option<Ende> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if let Some(e) = kern::ende_von(pid) {
                return Some(e);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    fn psram_frei() -> usize {
        // SAFETY: reine Abfrage.
        unsafe { esp_idf_svc::sys::heap_caps_get_free_size(esp_idf_svc::sys::MALLOC_CAP_SPIRAM) }
    }

    pub fn laufen() {
        let vorher = psram_frei();
        let mut nach_runde1 = vorher;
        let mut ok = true;
        for runde in 0..10 {
            for name in ["normal", "absturz", "stapel", "gierig", "endlos", "faeden"] {
                let pid = match kern::starte_name(name) {
                    Ok(p) => p,
                    Err(e) => {
                        log::error!("K1: {name} startet nicht: {e:?}");
                        ok = false;
                        continue;
                    }
                };
                if name == "endlos" {
                    while !LAEUFT.swap(false, Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    kern::beende(pid);
                }
                let e = warte(pid);
                let erwartet = match (name, &e) {
                    ("normal" | "faeden", Some(Ende::Normal)) | ("endlos", Some(Ende::Beendet)) => true,
                    ("absturz" | "stapel", Some(Ende::Absturz(_))) | ("gierig", Some(Ende::SpeicherVoll)) => true,
                    _ => false,
                };
                if !erwartet {
                    ok = false;
                }
                if runde == 0 {
                    log::info!("K1: {name} pid {pid} -> {e:?}");
                }
            }
            std::thread::sleep(Duration::from_millis(100));
            if runde == 0 {
                nach_runde1 = psram_frei();
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        let nachher = psram_frei();
        // Ab Runde 2 darf nichts mehr verloren gehen (Runde 1: einmalige
        // Kern-Tabellen, Protokoll).
        let leck = nach_runde1.saturating_sub(nachher);
        log::info!(
            "K1-SELBSTTEST {}: 50 Starts (davon 10 mit je 20 Nebenfäden), PSRAM frei vorher {} KB, nach Runde 1 {} B, nachher {} B, Verlust ab Runde 2 {} B, Regionen {}, Notbelegungen {}",
            if ok && kern::regionen() == 0 && kern::notbelegungen() == 0 && leck < 4096 { "OK" } else { "FEHLER" },
            vorher / 1024,
            nach_runde1,
            nachher,
            leck,
            kern::regionen(),
            kern::notbelegungen()
        );
    }
}

/// Selbsttest K6 am Board (Build mit `KERN_DATEITEST=1`): Funktionen 70 auf
/// der internen Partition (/sys) und der SD-Karte (/sd0/1).
pub mod dateitest {
    use core::sync::atomic::{AtomicU32, Ordering};
    use kern::datei as d;
    use kern::ProgrammEintrag;
    use std::time::{Duration, Instant};

    static FEHLER: AtomicU32 = AtomicU32::new(0);
    static FERTIG: AtomicU32 = AtomicU32::new(0);

    fn pruefe(ok: bool, was: &str) {
        if ok {
            log::info!("K6 ok: {was}");
        } else {
            log::error!("K6 FEHLER: {was}");
            FEHLER.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn auf(basis: &str) {
        let p = |n: &str| format!("{basis}/{n}");
        let _ = d::loeschen(&p("k6test/b.txt"));
        let _ = d::loeschen(&p("k6test/a.txt"));
        let _ = d::loeschen(&p("k6test"));
        pruefe(d::ordner_erstellen(&p("k6test")) == 0, &format!("{basis}: Ordner anlegen"));
        let daten: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        pruefe(d::erstellen(&p("k6test/a.txt"), &daten) == (0, 20_000), &format!("{basis}: 20 KB schreiben"));
        let mut r = vec![0u8; 20_000];
        pruefe(d::lesen(&p("k6test/a.txt"), 0, &mut r) == (0, 20_000) && r == daten, &format!("{basis}: 20 KB lesen, gleich"));
        pruefe(d::umbenennen(&p("k6test/a.txt"), "b.txt") == 0, &format!("{basis}: umbenennen"));
        let mut b = vec![0u8; 32 + 8 * 304];
        let (_, n) = d::ordner_lesen(&p("k6test"), 0, 8, 1, &mut b);
        pruefe(n == 3, &format!("{basis}: Ordner lesen (., .., b.txt) = {n}"));
        pruefe(d::loeschen(&p("k6test")) == d::VERWEIGERT, &format!("{basis}: nicht leer → 10"));
        pruefe(d::loeschen(&p("k6test/b.txt")) == 0 && d::loeschen(&p("k6test")) == 0, &format!("{basis}: löschen"));
    }

    fn prog() {
        let mut b = vec![0u8; 32 + 8 * 304];
        let (_, n) = d::ordner_lesen("/", 0, 8, 1, &mut b);
        log::info!("K6: Wurzel hat {n} Einträge");
        auf("/sys");
        if crate::speicher::sd_mb() > 0 {
            auf("/sd0/1");
            let (_, n) = d::ordner_lesen("/sd0/1", 0, 8, 1, &mut b);
            log::info!("K6: /sd0/1 hat {n} Einträge (erste 8)");
        } else {
            pruefe(false, "SD-Karte fehlt");
        }
        FERTIG.store(1, Ordering::SeqCst);
    }

    pub static PROGRAMME: &[ProgrammEintrag] = &[ProgrammEintrag { name: "dateitest", heap_kb: 256, bild_kb: 0, stapel_kb: 32, start: prog }];

    pub fn laufen() {
        let t = Instant::now();
        if kern::starte_name("dateitest").is_err() {
            log::error!("K6-SELBSTTEST FEHLER: Start");
            return;
        }
        while FERTIG.load(Ordering::SeqCst) == 0 && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let f = FEHLER.load(Ordering::SeqCst);
        log::info!(
            "K6-SELBSTTEST {}: {} Fehler, SD {} MB, {} ms",
            if f == 0 && FERTIG.load(Ordering::SeqCst) == 1 { "OK" } else { "FEHLER" },
            f,
            crate::speicher::sd_mb(),
            t.elapsed().as_millis()
        );
    }
}
