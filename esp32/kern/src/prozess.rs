//! Prozessmodell: Programme laufen als Tasks (Fäden) im gemeinsamen
//! Adressraum, jedes Programm mit eigenem Heap in einem eigenen Bereich.
//! Ende (normal, Systemfunktion −1, Beenden von aussen, Absturz, Speicher
//! voll) gibt den Bereich als Ganzes frei, das System läuft weiter.

use crate::alloc::{PL, not_freigeben, region_austragen, region_eintragen};
use crate::heap::{Heap, MIN_BEREICH};
use crate::plattform::{Lauf, Plattform};
use core::cell::{Cell, RefCell};
use core::sync::atomic::Ordering::Relaxed;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// Statisch eingelinktes Programm.
#[derive(Clone, Copy)]
pub struct ProgrammEintrag {
    pub name: &'static str,
    /// Heap des Programms in KB.
    pub heap_kb: usize,
    /// So viel davon sind Bilder in Bildschirmpunkten (gerechnet im Massstab
    /// 1); auf einem feineren Display wächst dieser Teil mit
    /// ([`ProgrammEintrag::heap`]).
    pub bild_kb: usize,
    /// Stapel des Hauptfadens in KB.
    pub stapel_kb: usize,
    pub start: fn(),
}

impl ProgrammEintrag {
    /// Heap in KB auf diesem Display. Ein grosses Programm bekommt am Guition
    /// 2 MB mehr: Dort blieben neben dem Browser 3 MB ungenutzt, während er
    /// Bilder wegliess.
    pub fn heap(&self) -> usize {
        let v = crate::mass::display().viertel() as usize;
        let mehr = if self.heap_kb >= ELASTISCH_AB_KB && crate::bereichspool::reichlich() { 2048 } else { 0 };
        self.heap_kb + mehr + self.bild_kb * (v * v - 16) / 16
    }
}

/// Warum ein Programm endete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ende {
    Normal,
    /// Von aussen beendet (Taskmanager, Systemfunktion 18.2).
    Beendet,
    /// Rust-Panik mit Meldung.
    Absturz(String),
    /// Heap des Programms erschöpft.
    SpeicherVoll,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StartFehler {
    Unbekannt,
    KeinSpeicher,
    ZuVieleProgramme,
    TaskFehler,
}

/// Kontext eines Programm-Fadens (Thread-lokal über die Plattform).
pub struct Faden {
    pub pid: u32,
    /// Faden-Kennung (KolibriOS TID); beim Hauptfaden = PID.
    pub tid: u32,
    pub heap: *const Heap,
    #[cfg(feature = "native-global-heap")]
    global_heap: Option<std::sync::Arc<crate::native_heap::Shared>>,
    /// > 0, solange Kern-Code auf diesem Faden läuft (belegt dann aus dem
    /// System). Atomar: das Zwangsbeenden liest es von einem anderen Faden.
    pub im_kern: AtomicU32,
    /// > 0 in [`geschuetzt`]: Treiber, Netz, Update – hier wird nie
    /// zwangsweise angehalten und nicht an `pruefe_ende` beendet.
    pub geschuetzt: AtomicU32,
    pub speicher_voll: Cell<bool>,
    pub(crate) fehlbelegung: Cell<Option<(usize, usize, usize)>>,
    pub panik: RefCell<Option<String>>,
    /// Startfunktion bis zum Start des Fadens ([`faden_eintritt`]).
    start: Cell<Option<Start>>,
    /// Z95: womit der Faden gerade in sein Fenster zeichnet.
    pub(crate) pinsel: RefCell<Option<crate::pinsel::Pinsel>>,
    pub(crate) bemalt: crate::pinsel::Bemalt,
    /// Er rechnet mit dem freien Platz im Heap ([`crate::heap::Heap::halten`]).
    pub(crate) haelt_heap: Cell<bool>,
    /// Das Programm soll enden (gesetzt, wenn `soll_enden` des Prozesses
    /// gesetzt wird): `pruefe_ende` liest das ohne Kernsperre – sie läuft
    /// bei jeder Systemfunktion, auch bei jedem malloc/free (68.12/68.13),
    /// und die Kernsperre hält der Compositor oft lange.
    pub ende_flag: AtomicBool,
    /// Zähler für die seltene volle Prüfung in `pruefe_ende`.
    pub pruef_zaehler: Cell<u32>,
    /// Zeiger für Bibliotheken des Programms (C1: Zustand der Konsole,
    /// console.obj). Zeigt in den Heap des Programms und endet mit ihm.
    pub bibliothek: Cell<usize>,
    /// D5: Hardware-Fehler dieses Fadens (Ursache + 1, 0 = keiner), Befehls-
    /// und Datenadresse – gesetzt im Ausnahme-Handler der Plattform, gelesen
    /// beim Beenden. Ein zweiter Fehler startet das System neu.
    pub hw_fehler: AtomicU32,
    pub hw_pc: AtomicU32,
    pub hw_adresse: AtomicU32,
    /// Rücksprungadresse (Register ra) beim Fehler: bei einem Fehler in
    /// einer Blattfunktion wie `strcmp` die aufrufende Stelle (Extremtest
    /// 07.12.: Browser-Absturz in `strcmp` ohne Hinweis auf den Aufrufer).
    pub hw_ra: AtomicU32,
}

/// Setzt `ende_flag` in allen laufenden Fäden des Prozesses. Nur unter der
/// Sperre der Prozessliste (Kontexte leben, solange `beendet` nicht gesetzt
/// ist).
fn faeden_flaggen(p: &Prozess) {
    for e in &p.faeden_liste {
        if !e.beendet && e.kontext != 0 {
            // SAFETY: Kontext lebt, solange der Eintrag nicht beendet ist
            // (wir halten die Sperre der Prozessliste).
            unsafe { (*(e.kontext as *const Faden)).ende_flag.store(true, Relaxed) };
        }
    }
}

struct Prozess {
    pid: u32,
    name: &'static str,
    anzeige_name: Option<String>,
    basis: *mut u8,
    heap: *const Heap,
    heap_vorgabe: usize,
    stapel_vorgabe: usize,
    #[cfg(feature = "native-global-heap")]
    global_heap: Option<crate::native_heap::Owned>,
    faeden: u32,
    soll_enden: bool,
    /// Sein Fenster ist zu, es sichert noch und endet dann von selbst.
    geht: bool,
    /// Fäden des Programms: Task-Griff (sobald erzeugt), schon beendet?
    faeden_liste: Vec<FadenEintrag>,
    /// Start läuft noch – nicht aufräumen.
    startet: bool,
    ende: Option<Ende>,
    /// Startparameter (Funktion 70.7).
    argumente: String,
    /// M8 (Lecksuche): belegter System-Heap beim Start ([`crate::system_belegt`]).
    system_beim_start: isize,
    natives_abbild: Option<crate::native::Executable>,
}

// SAFETY: Zeiger werden nur unter der Prozesstabellen-Sperre benutzt.
unsafe impl Send for Prozess {}

impl Prozess {
    fn heap(&self) -> &Heap {
        // SAFETY: Er lebt, bis der Aufräumer den Bereich zurückgibt, und der
        // nimmt den Prozess vorher aus der Tabelle.
        unsafe { &*self.heap }
    }

    /// Länge des Bereichs, wie er jetzt ist ([`heap_abgeben`]).
    fn laenge(&self) -> usize {
        self.heap().ende() - self.basis as usize
    }
}

struct FadenEintrag {
    tid: u32,
    griff: Option<usize>,
    stapel: usize,
    beendet: bool,
    /// Kontext des Fadens (`*mut Faden`), für das Zwangsbeenden (läuft er
    /// gerade Kern-Code?).
    kontext: usize,
    /// Zwangsweise angehalten: Kontext gibt der Aufräumer frei (nach dem
    /// Löschen des Tasks).
    zwang: bool,
}

/// Öffentliche Sicht auf ein Programm (Taskmanager, Systemfunktion 9).
#[derive(Clone, Debug)]
pub struct ProzessInfo {
    pub pid: u32,
    pub name: &'static str,
    anzeige_name: Option<String>,
    pub faeden: u32,
    pub heap_belegt: usize,
    pub heap_spitze: usize,
    pub heap_groesse: usize,
    pub heap_vorgabe: usize,
    pub stapel_vorgabe: usize,
    pub stapel_groesse: usize,
    pub stapel_spitze: Option<usize>,
    pub abbild_groesse: usize,
    pub bildpuffer_groesse: usize,
    pub fenster_groesse: usize,
    pub not_belegt: usize,
    pub endet: bool,
}

impl ProzessInfo {
    /// Create an empty process-info record for callers that assemble their own
    /// diagnostics. The display name remains kernel-controlled.
    pub fn neu(pid: u32, name: &'static str) -> Self {
        Self {
            pid,
            name,
            anzeige_name: None,
            faeden: 0,
            heap_belegt: 0,
            heap_spitze: 0,
            heap_groesse: 0,
            heap_vorgabe: 0,
            stapel_vorgabe: 0,
            stapel_groesse: 0,
            stapel_spitze: None,
            abbild_groesse: 0,
            bildpuffer_groesse: 0,
            fenster_groesse: 0,
            not_belegt: 0,
            endet: false,
        }
    }

    /// Für die Anzeige: bei nativen Apps der Dateiname, sonst der Programmname.
    pub fn anzeigename(&self) -> &str {
        self.anzeige_name.as_deref().unwrap_or(self.name)
    }

    /// Attributable payload bytes from speicher_liste; liste omits external categories.
    /// Stack allocations already belong to the heap.
    pub fn ram_belegt(&self) -> usize {
        self.heap_belegt + self.not_belegt + self.abbild_groesse + self.bildpuffer_groesse + self.fenster_groesse
    }

    pub fn speicher_diagnose(&self) -> String {
        let stack_peak = self.stapel_spitze.map_or_else(|| "unavailable".into(), |n| n.to_string());
        format!(
            "{} pid={} bytes used={} arena={}/{} arena_peak={} heap_request={} stack_request={} \
             stacks={} stack_peak={} image={} image_buffers={} windows={} spill={}",
            self.anzeigename(), self.pid, self.ram_belegt(), self.heap_belegt, self.heap_groesse,
            self.heap_spitze, self.heap_vorgabe, self.stapel_vorgabe, self.stapel_groesse, stack_peak,
            self.abbild_groesse, self.bildpuffer_groesse, self.fenster_groesse, self.not_belegt
        )
    }
}

/// Von so vielen beendeten Programmen steht noch da, wie sie endeten.
const PROTOKOLL: usize = 256;

struct Kern {
    pl: &'static Plattform,
    programme: Mutex<&'static [ProgrammEintrag]>,
    prozesse: Mutex<Vec<Prozess>>,
    protokoll: Mutex<Vec<(u32, String, Ende)>>,
    /// Laufende Nummer des letzten Protokolleintrags / des zuletzt gemeldeten Absturzes.
    protokoll_nr: AtomicU32,
    gemeldet: AtomicU32,
    /// Bereiche beendeter Programme, frei beim nächsten Aufräumen (ein
    /// gleichzeitiges Freigeben kann ihren Heap-Kopf noch kurz lesen).
    frei_spaeter: Mutex<Vec<(usize, usize, bool)>>,
    naechste_pid: AtomicU32,
}

static KERN: OnceLock<Kern> = OnceLock::new();

fn kern() -> &'static Kern {
    KERN.get().expect("kern::init fehlt")
}

fn sperre<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Freier interner RAM (Plattform).
pub(crate) fn intern_frei() -> usize {
    KERN.get().map_or(usize::MAX, |k| (k.pl.intern_frei)())
}

/// Grösster freier Block für das System: in seinem Heap oder (Z119) im Pool
/// der Programme, in den grosse Blöcke ausweichen. Dort hat ein Block keinen
/// Kopf, für den [`crate::grafik::Puffer`] 1 KB dazurechnet: Ein Fenster passt
/// genau in die Lücke des alten.
pub fn system_frei() -> usize {
    KERN.get().map_or(usize::MAX, |k| (k.pl.system_frei)().max(crate::bereichspool::stand().map_or(0, |s| s.1 + 1024)))
}

/// Gesamter freier Platz für das System (alle Blöcke); der Pool zählt mit,
/// solange noch ein ganzes Fenster hineinpasst.
pub(crate) fn system_frei_gesamt() -> usize {
    let pool = crate::bereichspool::stand().filter(|s| s.1 >= START_RESERVE).map_or(0, |s| s.0);
    system_heap_frei().saturating_add(pool)
}

/// Obergrenze für einen Fensterpuffer des eigenen Programms (Wert für
/// [`crate::grafik::Puffer::versuche`]).
pub(crate) fn fenster_frei() -> usize {
    crate::grafik::fenster_grenze(eigener_ist_dienst(), system_frei(), system_frei_gesamt())
}

/// Freier Platz im eigenen Heap des Systems, ohne den Pool: Dort liegen alle
/// kleinen Belegungen.
pub(crate) fn system_heap_frei() -> usize {
    KERN.get().map_or(usize::MAX, |k| (k.pl.system_frei_gesamt)())
}

/// Ist für ein weiteres Programm zu wenig Platz im System?
fn start_zu_knapp() -> bool {
    system_frei() < START_RESERVE || system_heap_frei() < HEAP_RESERVE
}

/// M3: Puffer aus dem System-Heap für eine Anforderung eines Programms –
/// nur, wenn danach noch [`crate::grafik::RESERVE`] frei bleibt, und ohne
/// Abbruch bei fehlendem Speicher (None).
pub(crate) fn system_puffer(n: usize) -> Option<Vec<u8>> {
    if n.checked_add(crate::grafik::RESERVE)? > system_frei() {
        return None;
    }
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    v.resize(n, 0);
    Some(v)
}

/// Der eigene Faden soll mit „Speicher voll“ enden (bei der nächsten
/// Systemfunktion, [`pruefe_ende`]).
pub(crate) fn speicher_voll_melden() {
    let fd = faden();
    if !fd.is_null() {
        // SAFETY: eigener Faden.
        unsafe { (*fd).speicher_voll.set(true) };
    }
}

/// D5: Darf ein Hardware-Fehler (CPU-Ausnahme) des laufenden Fadens nur
/// dieses Programm beenden? Ja, wenn es ein Programm-Faden ist, der gerade
/// keinen Kern-Code ausführt, nicht geschützt ist und noch keinen Fehler
/// hatte. Merkt Ursache und Adressen. Läuft im Ausnahme-Handler: nur
/// Atomics, kein Speicher, keine Sperren.
pub fn hw_fehler_abfangen(ursache: u32, pc: u32, adresse: u32, ra: u32) -> bool {
    let fd = faden();
    if fd.is_null() {
        return false;
    }
    // SAFETY: eigener Faden (der Fehler kam aus ihm), lebt.
    let f = unsafe { &*fd };
    if f.im_kern.load(Relaxed) != 0 || f.geschuetzt.load(Relaxed) != 0 {
        return false;
    }
    // SAFETY: Heap des Fadens lebt, solange der Faden lebt.
    let heap = unsafe { &*f.heap };
    // Hält ein anderer Faden die Sperre, steht dieser vielleicht in ihrem
    // Weg: Neustart (Review 24.11.)
    // (ist er schon verworfen, wartet niemand mehr auf sie)
    let gesperrt = heap.gesperrt() && !heap.ist_verworfen();
    if gesperrt && heap.sperre_halter() != fd as usize {
        return false;
    }
    if f.hw_fehler.swap(ursache + 1, Relaxed) != 0 {
        return false;
    }
    // Mitten in malloc oder free: Die Verwaltung des Heaps ist beschädigt, und
    // die Sperre bleibt zu. Benutzt wird er nicht mehr, auch nicht zum
    // Aufräumen; der Bereich geht als Ganzes zurück. (Bis 27.12. startete das
    // ganze Gerät neu.)
    if gesperrt {
        heap.verwerfen();
    }
    f.hw_pc.store(pc, Relaxed);
    f.hw_adresse.store(adresse, Relaxed);
    f.hw_ra.store(ra, Relaxed);
    true
}

/// Die Sperre des eigenen Heaps nehmen und behalten, wie wenn mitten in malloc
/// ein Fehler geschieht (Tests).
#[cfg(not(target_os = "espidf"))]
pub fn heap_sperren_test() {
    // SAFETY: eigener Faden, sein Heap lebt.
    unsafe { (*(*faden()).heap).sperre_halten_test() };
}

/// D5: nach einem abgefangenen Hardware-Fehler (der Ausnahme-Handler hat
/// den Faden hierher umgeleitet): Programm mit „Absturz“ beenden wie bei
/// einer Rust-Panik, das System läuft weiter.
pub fn hw_fehler_beenden() -> ! {
    let fd = faden();
    // SAFETY: eigener Faden.
    let (u, pc, a, ra) = unsafe { ((*fd).hw_fehler.load(Relaxed).saturating_sub(1), (*fd).hw_pc.load(Relaxed), (*fd).hw_adresse.load(Relaxed), (*fd).hw_ra.load(Relaxed)) };
    let art = match u {
        0 => "Instruction address misaligned",
        1 => "Instruction access fault",
        2 => "Illegal instruction",
        4 => "Load address misaligned",
        5 => "Load access fault",
        6 => "Store address misaligned",
        7 => "Store access fault",
        100 => "Stack overflow",
        _ => "CPU exception",
    };
    // Text im System-Heap: er landet im Protokoll und überlebt den Bereich
    let msg = kern_abschnitt(|| format!("{art} bei 0x{pc:08x} (Adresse 0x{a:08x}, Rücksprung 0x{ra:08x})"));
    // SAFETY: eigener Faden.
    unsafe { *(*fd).panik.borrow_mut() = Some(kern_abschnitt(|| msg.clone())) };
    beende_selbst(Ende::Absturz(msg))
}

/// Bibliothekszeiger des eigenen Fadens (0 = keiner oder kein
/// Programm-Faden), siehe [`Faden::bibliothek`].
pub fn bibliothek() -> usize {
    let fd = faden();
    // SAFETY: eigener Faden, lebt während des Aufrufs.
    if fd.is_null() { 0 } else { unsafe { (*fd).bibliothek.get() } }
}

/// Bibliothekszeiger des eigenen Fadens setzen; false ohne Programm-Faden.
pub fn bibliothek_setzen(z: usize) -> bool {
    let fd = faden();
    if fd.is_null() {
        return false;
    }
    // SAFETY: eigener Faden, lebt während des Aufrufs.
    unsafe { (*fd).bibliothek.set(z) };
    true
}

/// Aktueller Faden-Kontext (null = Kern/System-Thread).
pub(crate) fn faden() -> *mut Faden {
    KERN.get().map_or(core::ptr::null_mut(), |k| (k.pl.faden_lesen)())
}

struct KernWache(*mut Faden);

impl Drop for KernWache {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: eigener Faden.
            unsafe { (*self.0).im_kern.fetch_sub(1, Relaxed) };
        }
    }
}

struct SchutzWache(*mut Faden);

impl Drop for SchutzWache {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: eigener Faden.
            unsafe { (*self.0).geschuetzt.fetch_sub(1, Relaxed) };
        }
    }
}

/// Geschützter Abschnitt: Der Faden darf hier nicht zwangsweise angehalten
/// werden (Taskmanager, A6) und endet nicht an `pruefe_ende` – er kann
/// Sperren, Treiber oder Verbindungen halten, die nicht dem Programm
/// gehören (WLAN-Suche, Sockets, Update, JPEG-Einheit). Belegungen bleiben
/// im Heap des Programms (anders als [`kern_abschnitt`]).
pub fn geschuetzt<R>(f: impl FnOnce() -> R) -> R {
    let fd = faden();
    if !fd.is_null() {
        // SAFETY: eigener Faden.
        unsafe { (*fd).geschuetzt.fetch_add(1, Relaxed) };
    }
    let _w = SchutzWache(fd);
    f()
}

/// Soll der laufende Faden enden? Für Warteschleifen in [`geschuetzt`]en
/// Abschnitten: Sie geben dann einen Fehler zurück, das Programm endet beim
/// nächsten Systemaufruf.
pub fn ende_angefordert() -> bool {
    let fd = faden();
    if fd.is_null() {
        return false;
    }
    // SAFETY: eigener Faden.
    let (pid, voll) = unsafe { ((*fd).pid, (*fd).speicher_voll.get()) };
    voll || kern_abschnitt(|| sperre(&kern().prozesse).iter().any(|p| p.pid == pid && p.soll_enden))
}

/// Führt Kern-Code aus: Belegungen gehen in den System-Heap, auch wenn ein
/// Programm-Faden aufruft. Regel: Alles, was ein Programm überlebt (Kern-
/// Tabellen, Warteschlangen, globale Puffer), wird nur hier belegt – der
/// Programm-Heap verschwindet beim Ende als Ganzes.
/// Q4 (internes RAM-Leck): Ergebnis eines Kern-Abschnitts in den Heap des
/// aufrufenden Programms kopieren und das Original gleich freigeben. Im
/// Kern-Abschnitt belegte Daten liegen im System-Heap (kleine am Board im
/// internen RAM); hielt ein Programm sie bei seinem Ende, blieben sie dort
/// liegen – am Board endet ein Programm ohne Abwickeln. Ausserhalb eines
/// Kern-Abschnitts aufrufen.
pub fn ins_programm<T: Clone>(v: T) -> T {
    // geschützt (Review 27.11.): zwischen Kopie und Freigabe nicht anhalten,
    // sonst bliebe das Original im System-Heap liegen
    geschuetzt(|| {
        let kopie = v.clone();
        drop(v);
        kopie
    })
}

pub fn kern_abschnitt<R>(f: impl FnOnce() -> R) -> R {
    let fd = faden();
    if !fd.is_null() {
        // SAFETY: eigener Faden.
        unsafe { (*fd).im_kern.fetch_add(1, Relaxed) };
    }
    let _w = KernWache(fd);
    f()
}

/// Startet den Kern. Einmal beim Systemstart; weitere Aufrufe werden ignoriert.
pub fn init(pl: &'static Plattform, programme: &'static [ProgrammEintrag]) {
    let mut neu = false;
    KERN.get_or_init(|| {
        neu = true;
        Kern {
            pl,
            programme: Mutex::new(programme),
            prozesse: Mutex::new(Vec::new()),
            // (gleich ganz: Am PC sind das 12 KB. Wüchse sie später, landete
            // sie bei knappem Heap für immer mitten im Pool)
            protokoll: Mutex::new(Vec::with_capacity(PROTOKOLL)),
            protokoll_nr: AtomicU32::new(0),
            gemeldet: AtomicU32::new(0),
            frei_spaeter: Mutex::new(Vec::new()),
            naechste_pid: AtomicU32::new(2),
        }
    });
    if !neu {
        return;
    }
    PL.store((pl as *const Plattform).cast_mut(), Ordering::Release);
    crate::zeit::start();
    // Gemeinsame Bedingungsvariable jetzt (System-Heap) anlegen.
    crate::fenster::wecken();
    let alt = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let fd = faden();
        // SAFETY: eigener Faden.
        let im_programm = !fd.is_null() && unsafe { (*fd).im_kern.load(Relaxed) } == 0;
        if im_programm {
            let msg = kern_abschnitt(|| info.to_string());
            // SAFETY: eigener Faden.
            // Kopie ebenfalls im System-Heap: sie landet im Protokoll und
            // überlebt die Speicherregion des Programms.
            unsafe { *(*fd).panik.borrow_mut() = Some(kern_abschnitt(|| msg.clone())) };
            // Ausgabe im Kern-Abschnitt: Puffer der Ausgabe (stdout, Test-
            // Mitschnitt) dürfen nicht im Programm-Heap wachsen.
            kern_abschnitt(|| alt(info));
            if kern().pl.panik_beendet_task {
                beende_selbst(Ende::Absturz(msg));
            }
            return;
        }
        alt(info);
    }));
    // Globale Ausgabepuffer jetzt (im System-Heap) anlegen, nicht später
    // zufällig aus einem Programm heraus.
    {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
    }
    let da = hilfsfaden(c"aufraeumer", if cfg!(target_os = "espidf") { 12 * 1024 } else { 256 * 1024 }, || {
        loop {
            aufraeumen();
            let eilt = crate::ablegen::GLEICH_ZU_SEHEN.load(Ordering::Relaxed) > 0;
            std::thread::sleep(std::time::Duration::from_millis(if eilt { 10 } else { 50 }));
        }
    });
    assert!(da, "Aufräum-Thread");
}

/// Startet einen Faden (Name, Stapel, Arbeit); false, wenn es nicht ging.
pub type FadenStart = fn(&'static core::ffi::CStr, usize, Box<dyn FnOnce() + Send>) -> bool;

/// Plattformstarter für Fäden mit einem externen Stapel (Board: PSRAM).
/// Ein erfolgreicher Start muss den Stapel extern belegen. Vor [`crate::init`] setzen.
static HILFSFADEN: OnceLock<FadenStart> = OnceLock::new();

pub fn hilfsfaden_setzen(f: FadenStart) {
    let _ = HILFSFADEN.set(f);
}

pub(crate) fn hilfsfaden_hat_externen_stapel() -> bool { HILFSFADEN.get().is_some() }

/// Faden des Systems für etwas, das im Hintergrund wartet oder sucht.
pub fn hilfsfaden(name: &'static core::ffi::CStr, stapel: usize, f: impl FnOnce() + Send + 'static) -> bool {
    match HILFSFADEN.get() {
        Some(start) => start(name, stapel, Box::new(f)),
        None => std::thread::Builder::new().name(name.to_string_lossy().into()).stack_size(stapel).spawn(f).is_ok(),
    }
}

/// Programmtabelle.
pub fn programme() -> &'static [ProgrammEintrag] {
    kern_abschnitt(|| *sperre(&kern().programme))
}

/// Programmtabelle nach dem Laden der Starteinstellungen auswählen.
pub fn programme_setzen(programme: &'static [ProgrammEintrag]) {
    kern_abschnitt(|| *sperre(&kern().programme) = programme);
}

/// Startet ein Programm aus der Tabelle nach Namen.
pub fn starte_name(name: &str) -> Result<u32, StartFehler> {
    let e = programme().iter().find(|e| e.name == name).ok_or(StartFehler::Unbekannt)?;
    starte(e)
}

/// So viel muss am Stück frei bleiben, wenn ein Programm startet: Eines mit
/// grossem Heap füllt meist den Schirm. Sein Heap wird lieber kleiner, als
/// dass sein Fenster keinen Platz mehr hat (Waveshare 25.12.: Bildbetrachter
/// mit 8 MB, für das Fenster von 1,6 MB blieb kein Block). Genau so viel, wie
/// [`crate::grafik::Puffer`] verlangt: Mit 32 KB mehr startete der Browser
/// nicht, weil der Block 1824 statt 1832 KB hatte.
///
/// Gemessen wie beim Anlegen des Fensters ([`fenster_frei`]): Prüfte der
/// Start nur den grössten Block, startete der Browser neben der Musik und
/// endete gleich darauf mit „Speicher voll“ (25.12., Waveshare).
fn fenster_passt(e: &ProgrammEintrag) -> bool {
    if e.heap() < ELASTISCH_AB_KB {
        return system_frei() >= START_RESERVE;
    }
    let fenster = crate::mass::display().anzahl(640, crate::fenster::hoehe() as usize).unwrap_or(0) * 2;
    crate::grafik::fenster_grenze(false, system_frei(), system_frei_gesamt()) >= START_RESERVE.max(fenster + 1024) + crate::grafik::RESERVE
}

/// Startet ein Programm: eigener Bereich + Heap, Hauptfaden.
pub fn starte(e: &'static ProgrammEintrag) -> Result<u32, StartFehler> {
    starte_mit(e, "")
}

/// Wie [`starte`], mit Startparametern (Funktion 70.7).
///
/// M4 (Dauertest): Ein eben geschlossenes Programm gibt seinen Bereich erst
/// beim Aufräumen frei (asynchron). Fehlt der Speicher, zuerst aufräumen und
/// bis 1 s erneut versuchen – sonst scheiterte z. B. der PDF-Betrachter
/// (8 MB) direkt nach dem Schliessen des Musikplayers.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn starte_mit(e: &'static ProgrammEintrag, argumente: &str) -> Result<u32, StartFehler> {
    starte_mit_groessen(e, argumente, e.heap(), e.stapel_kb, true)
}

/// Start using validated EApp reservations, without substituting its runner.
pub fn starte_mit_reservierung(
    e: &'static ProgrammEintrag, argumente: &str, speicher: crate::native_image::MemoryRequirements,
) -> Result<u32, StartFehler> {
    starte_mit_groessen(e, argumente, speicher.heap_kb(), speicher.stack_kb(), false)
}

fn starte_mit_groessen(
    e: &'static ProgrammEintrag, argumente: &str, heap_kb: usize, stapel_kb: usize, elastisch: bool,
) -> Result<u32, StartFehler> {
    if !e.name.starts_with('@') {
        start_merken();
    }
    if !e.name.starts_with('@') && LUECKEN.swap(false, Ordering::Relaxed) {
        // (höchstens so oft: Der Desktop zeichnet vielleicht gerade nach)
        let _ = (0..100).all(|_| crate::glas::speicher_schaffen() || crate::ablegen::beiseite());
    }
    // M8: unter der Start-Reserve aufräumen und erneut prüfen; bis 1 s lang,
    // aber nur, wenn gleich noch etwas frei wird (Review 27.11.: sonst
    // blockierte das umsonst)
    let mut i = 0;
    while !e.name.starts_with('@') && start_zu_knapp() {
        aufraeumen();
        while system_frei() < START_RESERVE && heap_abgeben(START_RESERVE) {}
        // fertiges Glas und Symbole sind nur Zwischenspeicher (zusammen über
        // 1 MB)
        while start_zu_knapp() && crate::glas::speicher_schaffen() {}
        let (bald, geht) = (aufraeumen_ausstehend(), geht_eines());
        if !start_zu_knapp() {
            break;
        }
        if !bald || i >= 20 && !(i < GEHT_VERSUCHE && geht) {
            crate::sys::debug_text(&format!("Start {}: System-Heap unter {} KB – kein Start", e.name, START_RESERVE / 1024));
            return Err(StartFehler::KeinSpeicher);
        }
        i += 1;
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if !e.name.starts_with('@') && e.heap() < ELASTISCH_AB_KB {
        crate::ablegen::oben_platz(bereich_laenge(heap_kb, stapel_kb));
    }
    crate::ablegen::geduld_haben();
    for i in 0..=GEHT_VERSUCHE {
        if !e.name.starts_with('@') {
            start_merken();
        }
        let geht = geht_eines();
        let mut r = starte_mit_einmal(e, argumente, heap_kb, stapel_kb);
        // Ein kleines Programm bekommt gleich, was ein grosses nicht benutzt:
        // Das kostet nichts, Warten und Räumen schon
        while elastisch && r == Err(StartFehler::KeinSpeicher) && e.heap() < ELASTISCH_AB_KB && !aufraeumen_ausstehend() && heap_abgeben(bereich_laenge(e.heap(), e.stapel_kb) + START_RESERVE) {
            r = starte_mit_einmal(e, argumente, e.heap(), e.stapel_kb);
        }
        match r {

            Err(StartFehler::KeinSpeicher) => aufraeumen(),
            r => return r,
        }
        // Gibt kein eben beendetes Programm mehr Speicher frei (oder nach
        // 1 s): nach dem Aufräumen noch einmal in voller Grösse, dann – X4
        // (Waveshare, Pool 3 MB kleiner als beim Guition) – ein grosses
        // Programm mit kleinerem Heap; sonst startete der Browser neben
        // Musik und Dateimanager gar nicht
        // mindestens 150 ms warten: ein gerade geschlossenes Programm ist
        // erst nach seinem eigenen exit zum Aufräumen markiert (M4, Review X4)
        if i >= 20 || (i >= 3 && !aufraeumen_ausstehend()) {
            // Z119: fertiges Glas und Symbole können im Pool liegen, wo der
            // Bereich des Programms fehlt
            let laenge = bereich_laenge(heap_kb, stapel_kb);
            while crate::bereichspool::stand().is_some_and(|s| s.2 > 0 && s.1 < laenge) && crate::glas::speicher_schaffen() {}
            match starte_mit_einmal(e, argumente, heap_kb, stapel_kb) {
                Err(StartFehler::KeinSpeicher) => {}
                r => return r,
            }
            if !elastisch {
                return Err(StartFehler::KeinSpeicher);
            }
            // Ehe es weniger als genug bekommt, werden auch die Bilder der
            // anderen Programme klein
            let kleinster = e.heap() * 2 / 3;
            loop {
                match starte_bis(e, argumente, kleinster.max(GENUG_KB)) {
                    Err(StartFehler::KeinSpeicher) if crate::ablegen::ablegen(true) || crate::ablegen::gleich_frei() => {}
                    Err(StartFehler::KeinSpeicher) => break,
                    r => return r,
                }
            }
            // Und ehe es gar nicht startet, genügt die Hälfte: Neben dem
            // Bereich muss auch sein Fenster am Stück Platz haben (Waveshare
            // 26.12., neben drei Programmen: 9,3 MB frei, und dem Browser
            // fehlten dafür 60 KB). Später nimmt es sich, was frei wird.
            // Zuletzt drei Achtel: Liegt mitten im freien Platz ein Block, der
            // nicht rücken kann, passen Bereich und Fenster sonst nicht
            // nebeneinander (28.12.: 8,8 MB frei, gebraucht 7,3). Startmenü
            // und Suche schliessen aber erst und versuchen es noch einmal:
            // Dann ist es meistens doch mehr
            let schliesst = kern_abschnitt(|| {
                let ich = eigene_pid();
                crate::fenster::mit_welt(|w| w.slots.iter().flatten().any(|s| Some(s.pid) == ich && matches!(&s.name[..], "@menu" | "@suche") && (s.fenster.is_some() || !w.abgaenge.is_empty())))
            });
            let mut r = Err(StartFehler::KeinSpeicher);
            // Ehe es ganz aufgibt, noch einmal Geduld: Zeichnet ein Programm
            // länger, liess sich dessen Bild oben nicht packen (28.12.: „zu
            // wenig Speicher“ in einem von 14 Starts)
            crate::ablegen::geduld_haben();
            for achtel in (if schliesst { 4 } else { 3 }..=4).rev() {
                while r == Err(StartFehler::KeinSpeicher) {
                    r = starte_bis(e, argumente, e.heap() * achtel / 8);
                    if r != Err(StartFehler::KeinSpeicher) || !(crate::ablegen::wegwerfen() || crate::ablegen::ablegen(true) || crate::ablegen::gleich_frei()) {
                        break;
                    }
                }
            }
            if r != Err(StartFehler::KeinSpeicher) || !geht {
                return r;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Err(StartFehler::KeinSpeicher)
}

/// Wie [`starte_mit_einmal`]; fehlt der Speicher, weichen die
/// Zwischenspeicher (Bild des Startmenüs, Symbole, fertiges Glas) einer nach
/// dem anderen, bis Bereich und Fenster passen; das Bild des Schreibtischs
/// wird klein ([`crate::ablegen`]). Ist genug frei, nur nicht am Stück, rücken
/// zuerst die übrigen Bilder beiseite. Sie liegen im Heap des
/// Systems oder im Pool und stehen beidem im Weg (Waveshare 25.12.: neben dem
/// Desktop startete der Browser nie, weil nur für den Bereich geräumt wurde
/// und nicht für das Fenster). Zuletzt geben andere grosse Programme ab, was
/// sie nicht benutzen.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn starte_mit_raeumen(e: &'static ProgrammEintrag, argumente: &str, heap_kb: usize) -> Result<u32, StartFehler> {
    start_merken();
    let laenge = bereich_laenge(heap_kb, e.stapel_kb);
    let ruecken = crate::ablegen::beiseite;
    let zerteilt = || crate::bereichspool::stand().is_some_and(|s| s.0 >= laenge && s.1 < laenge);
    loop {
        match starte_mit_einmal(e, argumente, heap_kb, e.stapel_kb) {
            // Umsonst räumen kostet nur Zeit beim nächsten Zeichnen: nicht,
            // wenn der Bereich auch in einen leeren Pool nicht passte
            Err(StartFehler::KeinSpeicher) if crate::bereichspool::stand().is_none_or(|s| s.0 + s.2 >= laenge) && (zerteilt() && ruecken() || crate::glas::speicher_schaffen() || ruecken()) => {}
            Err(StartFehler::KeinSpeicher) if heap_abgeben(laenge) || zerteilt() && crate::ablegen::gleich_frei() => {}
            r => return r,
        }
    }
}

/// Bis dahin (Hundertstel) gehört der freie Platz einem Programm, das startet.
static START_BIS: AtomicU32 = AtomicU32::new(0);

/// So lange nach dem letzten Versuch: Das Fenster legt es erst danach an.
const START_FRIST: u32 = 50;

fn start_merken() {
    START_BIS.store(crate::sys::zeitzaehler().wrapping_add(START_FRIST), Ordering::Relaxed);
}

/// Startet gerade ein Programm? Dann baut niemand Zwischenspeicher auf: Der
/// Start gibt sie frei, um Platz am Stück zu bekommen, und fände ihn nie,
/// solange sie die Taskleiste in Ruhe gleich wieder füllt (Waveshare 26.12.:
/// „Bilder“ öffnete nach Malen in 4,2 statt 0,5 s, der Browser neben drei
/// Programmen gar nicht). Eine Frist statt eines Zählers: Wer startet, kann
/// selbst mittendrin enden.
pub fn start_laeuft() -> bool {
    let rest = START_BIS.load(Ordering::Relaxed).wrapping_sub(crate::sys::zeitzaehler());
    rest != 0 && rest <= START_FRIST
}

/// Wartet ein beendetes oder endendes Programm noch aufs Aufräumen (sein
/// Bereich ist dann noch belegt), oder gibt ein anderes gleich vielleicht etwas
/// ab ([`Heap::halten`])?
fn aufraeumen_ausstehend() -> bool {
    let ich = eigene_pid();
    endet_eines() || kern_abschnitt(|| sperre(&kern().prozesse).iter().any(|p| p.heap().gehalten() && Some(p.pid) != ich))
}

/// So viele Programme sind schon aus der Liste, ihr Bereich ist aber noch
/// belegt: Er wird erst eine Runde später frei. Steigt unter der Sperre der
/// Liste, damit jedes Programm entweder dort steht oder hier zählt. (Waveshare
/// 28.12.: Genau dazwischen fand ein Fenster keinen Platz und niemanden, auf
/// den es warten könnte; der Umrechner endete mit „Speicher voll“.)
static NOCH_BELEGT: AtomicU32 = AtomicU32::new(0);

/// Wartet ein beendetes oder endendes Programm noch aufs Aufräumen? (Wer
/// danach Speicher sucht, fragt vor dem Versuch: Sonst wird er vielleicht
/// genau dazwischen frei.)
pub(crate) fn endet_eines() -> bool {
    kern_abschnitt(|| {
        let l = sperre(&kern().prozesse);
        NOCH_BELEGT.load(Ordering::SeqCst) > 0 || l.iter().any(|p| p.soll_enden || p.geht || (p.faeden == 0 && !p.startet) || p.faeden_liste.iter().any(|f| f.beendet))
    })
}

/// Dann (1/100 s, 0 = nie) suchte zuletzt ein Fenster vergeblich nach Platz.
/// (Eine Zeit statt eines Zählers: Wird das Programm beim Warten beendet,
/// bleibt nichts stehen.)
static PLATZ_GESUCHT: AtomicU32 = AtomicU32::new(0);

/// Ein Fenster wartet auf Platz (`true`, alle 20 ms) oder hat ihn.
pub(crate) fn platz_gesucht(noch: bool) {
    PLATZ_GESUCHT.store(if noch { crate::zeit::hundertstel().max(1) } else { 0 }, Relaxed);
}

/// Wartet gerade eines?
pub(crate) fn platz_wird_gesucht() -> bool {
    let zuletzt = PLATZ_GESUCHT.load(Relaxed);
    // (ein Versuch dauert mit Räumen bis 0,2 s)
    zuletzt != 0 && crate::zeit::hundertstel().wrapping_sub(zuletzt) < 50
}

/// Rechnet ein anderes grosses Programm gerade mit seinem freien Platz
/// ([`crate::sys::speicher_behalten`])? Zwischen zwei Bildern gibt es davon
/// ab. (Waveshare 30.12.: „Bilder“ rechnete Vorschauen und hielt 8,4 MB;
/// „News“ endete daneben mit „Speicher voll“.)
pub(crate) fn rechnet_eines() -> bool {
    let ich = eigene_pid();
    kern_abschnitt(|| sperre(&kern().prozesse).iter().any(|p| Some(p.pid) != ich && p.heap().voll() >= ELASTISCH_AB_KB * 1024 && p.heap().gehalten()))
}

/// Das eigene Programm hat sein Fenster geschlossen, sichert noch und endet.
pub(crate) fn geht_gleich() {
    let ich = eigene_pid();
    kern_abschnitt(|| sperre(&kern().prozesse).iter_mut().filter(|p| Some(p.pid) == ich).for_each(|p| p.geht = true));
}

/// Tut das gerade eines? Dann lohnt sich Warten länger als sonst: Der Browser
/// sichert nach dem Schliessen 2 bis 4 s lang Verlauf und Cookies und hält
/// dabei bis 11 MB. (Guition 28.12.: „Malen“ gleich danach meldete „zu wenig
/// Speicher“, 0,6 s später waren 12 MB frei.) Auch, wenn es schon fort ist und
/// nur sein Bereich noch frei wird.
pub(crate) fn geht_eines() -> bool {
    kern_abschnitt(|| {
        let l = sperre(&kern().prozesse);
        NOCH_BELEGT.load(Ordering::SeqCst) > 0 || l.iter().any(|p| p.geht)
    })
}

/// So oft versucht ein Start es dann, alle 50 ms.
const GEHT_VERSUCHE: u32 = 120;

/// Fehlt im Pool Platz, gibt ein grosses Programm am Ende seines Bereichs ab,
/// was es nicht benutzt ([`Heap::abgeben`]): das, hinter dem danach am meisten
/// am Stück frei ist. So viel, dass dort `n` Byte Platz haben, mindestens
/// [`ABGEBEN_SCHRITT`] – wer noch mehr braucht, ruft wieder. false: Keines hat
/// etwas übrig, oder es reichte doch nicht für `n`.
///
/// Waveshare 25.12.: Neben Uhr, Wetter, Notizen und dem Browser startete kein
/// Programm mehr. Der hielt 9 MB und benutzte davon 2,6.
///
/// Nicht aus dem Allokator zu rufen: nimmt die Sperre der Prozesse, darunter
/// die eines Heaps und darunter die des Pools (überall in dieser Folge).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn heap_abgeben(n: usize) -> bool {
    heap_abgeben_von(n, false)
}

/// Wie wenn das System dringend `n` Byte braucht (Tests).
#[cfg(not(target_os = "espidf"))]
pub fn heap_abgeben_test(n: usize) -> bool {
    heap_abgeben(n)
}

/// Wie [`heap_abgeben`]; `nebenbei`: nur, was gerade niemand gleich braucht.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn heap_abgeben_von(n: usize, nebenbei: bool) -> bool {
    kern_abschnitt(|| {
        let Some((_, groesstes, _)) = crate::bereichspool::stand() else { return false };
        let l = sperre(&kern().prozesse);
        let platz = |p: &Prozess| {
            let (uebrig, danach) = (p.heap().entbehrlich(), crate::bereichspool::dahinter(p.heap().ende()).0);
            (uebrig > 0).then_some((uebrig + danach, danach))
        };
        let bester = l.iter().filter(|p| !p.name.starts_with('@') && !(nebenbei && p.heap().arbeitet(false))).filter_map(|p| Some((platz(p)?, p))).max_by_key(|x| x.0.0);
        let Some(((_, danach), p)) = bester.filter(|b| groesstes >= n || b.0.0 >= n) else { return false };
        let fehlt = if groesstes < n { n - danach.min(n) } else { 0 };
        let weg = p.heap().abgeben(fehlt.max(ABGEBEN_SCHRITT));
        let (name, noch) = (p.name, p.heap().groesse());
        drop(l);
        if weg > 0 {
            crate::sys::debug_text(&format!("Speicher: {name} gibt {} KB ab, behält {} KB", weg / 1024, noch / 1024));
        }
        weg > 0
    })
}

/// So viel könnten grosse Programme nebenbei abgeben, ausser dem vordersten
/// (`vorn`), und so viel hat dieses selbst schon abgegeben.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub(crate) fn abgebbar(vorn: u32) -> (usize, usize) {
    kern_abschnitt(|| {
        let l = sperre(&kern().prozesse);
        let mehr = l.iter().filter(|p| p.pid != vorn && !p.name.starts_with('@') && !p.heap().arbeitet(false)).map(|p| p.heap().entbehrlich()).sum();
        (mehr, l.iter().find(|p| p.pid == vorn).map_or(0, |p| p.heap().voll() - p.heap().groesse()))
    })
}

/// Kommt das Programm `pid` auch mit weniger Heap aus ([`ELASTISCH_AB_KB`])?
pub(crate) fn ist_elastisch(pid: u32) -> bool {
    kern_abschnitt(|| sperre(&kern().prozesse).iter().any(|p| p.pid == pid && p.heap().voll() >= ELASTISCH_AB_KB * 1024))
}

/// Ein Programm ist zu Ende; gepackte Bilder können zurück, sobald kein
/// anderes mehr startet.
static WIEDER_PLATZ: AtomicBool = AtomicBool::new(false);

/// Ein Programm, das Platz abgegeben hatte, ist zu Ende. Dort liegen nun Bilder
/// und fertiges Glas mitten im Pool: vor dem nächsten Start weg damit oder nach
/// oben. Sonst legt es sich davor, und dem nächsten grossen fehlt der Platz.
static LUECKEN: AtomicBool = AtomicBool::new(false);

/// So viel gibt ein Programm mindestens ab, wenn es etwas übrig hat.
const ABGEBEN_SCHRITT: usize = 256 * 1024;

/// Ab dieser Heap-Grösse (KB) darf ein Programm mit kleinerem Heap starten.
pub const ELASTISCH_AB_KB: usize = 4096;
/// Schrittweite (KB) beim Verkleinern.
const ELASTISCH_SCHRITT_KB: usize = 256;

/// Damit kommt jedes Programm gut aus (KB).
const GENUG_KB: usize = 8192;

/// Programm starten; ein grosses (Heap ab [`ELASTISCH_AB_KB`]) mit dem
/// grössten Heap ab `kleinster` KB, der noch passt. Solche Programme richten
/// sich nach dem freien Platz (Browser: Cache und JavaScript, Bild- und
/// PDF-Betrachter: Bildgrösse) und melden, was nicht mehr passt.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn starte_bis(e: &'static ProgrammEintrag, argumente: &str, kleinster: usize) -> Result<u32, StartFehler> {
    let mut kb = e.heap();
    loop {
        match starte_mit_raeumen(e, argumente, kb) {
            Err(StartFehler::KeinSpeicher) if e.heap() >= ELASTISCH_AB_KB && kb >= kleinster + ELASTISCH_SCHRITT_KB => kb -= ELASTISCH_SCHRITT_KB,
            r => {
                if r.is_ok() && kb < e.heap() {
                    crate::sys::debug_text(&format!("Start {}: kein Block für {} KB Heap – startet mit {} KB", e.name, e.heap(), kb));
                }
                return r;
            }
        }
    }
}

/// M8 (Dauertest 26.11.): unter so viel freiem System-Heap startet kein
/// Programm mehr (Systemdienste „@…“ ausgenommen – die Absturzmeldung muss
/// noch erscheinen). Bei leerem System-Heap bricht eine Belegung des Kerns
/// das ganze System ab; im normalen Dauertest-Betrieb lag der Tiefstwert bei
/// 835 KB.
pub const START_RESERVE: usize = 512 * 1024;
/// Z119: … und unter so viel freiem Platz im eigenen Heap des Systems, auch
/// wenn der Pool noch grosse Blöcke aufnimmt.
const HEAP_RESERVE: usize = 256 * 1024;

/// Bereich, den ein Programm mit `heap_kb` Heap braucht.
fn bereich_laenge(heap_kb: usize, stapel_kb: usize) -> usize {
    ((heap_kb + stapel_kb) * 1024 + MIN_BEREICH + 4096).next_multiple_of(crate::bereichspool::AUSRICHTUNG)
}

fn starte_mit_einmal(
    e: &'static ProgrammEintrag, argumente: &str, heap_kb: usize, stapel_kb: usize,
) -> Result<u32, StartFehler> {
    starte_mit_heapmodus(e, argumente, heap_kb, stapel_kb, crate::native::global_heap(e))
}

fn starte_mit_heapmodus(
    e: &'static ProgrammEintrag, argumente: &str, heap_kb: usize, stapel_kb: usize, global_heap: bool,
) -> Result<u32, StartFehler> {
    kern_abschnitt(|| {
        let k = kern();
        let arena_kb = if global_heap { 0 } else { heap_kb + stapel_kb };
        let laenge = bereich_laenge(arena_kb, 0);
        let basis = (k.pl.bereich_holen)(laenge);
        if basis.is_null() {
            return Err(StartFehler::KeinSpeicher);
        }
        // Z119: `system_frei` zählte den Block mit, den das Programm eben
        // bekam – ohne ihn muss noch ein Fenster Platz haben
        if !e.name.starts_with('@') && (start_zu_knapp() || !fenster_passt(e)) {
            (k.pl.bereich_frei)(basis, laenge);
            return Err(StartFehler::KeinSpeicher);
        }
        // SAFETY: frischer, exklusiver Bereich.
        let heap = unsafe { Heap::anlegen(basis, laenge) };
        if !region_eintragen(heap) {
            (k.pl.bereich_frei)(basis, laenge);
            return Err(StartFehler::ZuVieleProgramme);
        }
        let pid = k.naechste_pid.fetch_add(1, Ordering::Relaxed);
        sperre(&k.prozesse).push(Prozess {
            pid,
            name: e.name,
            anzeige_name: crate::native::anzeigename(e, argumente).map(str::to_owned),
            basis,
            heap,
            heap_vorgabe: heap_kb * 1024,
            stapel_vorgabe: stapel_kb * 1024,
            #[cfg(feature = "native-global-heap")]
            global_heap: global_heap.then(crate::native_heap::Owned::new),
            faeden: 0,
            soll_enden: false,
            geht: false,
            faeden_liste: Vec::new(),
            startet: true,
            ende: None,
            argumente: argumente.chars().take(256).collect(),
            system_beim_start: crate::system_belegt(),
            natives_abbild: None,
        });
        let start = e.start;
        if starte_faden_fuer(pid, Some(pid), e.name, stapel_kb, Start::Programm(start)).is_none() {
            let mut l = sperre(&k.prozesse);
            if let Some(i) = l.iter().position(|p| p.pid == pid) {
                let p = l.remove(i);
                region_austragen(p.heap);
                (k.pl.bereich_frei)(p.basis, p.laenge());
            }
            return Err(StartFehler::TaskFehler);
        }
        if let Some(p) = sperre(&k.prozesse).iter_mut().find(|p| p.pid == pid) {
            p.startet = false;
        }
        Ok(pid)
    })
}

#[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
pub(crate) fn natives_abbild_setzen(abbild: crate::native::Executable) -> Result<(), crate::native::Executable> {
    let Some(pid) = eigene_pid() else { return Err(abbild) };
    kern_abschnitt(|| {
        let mut l = sperre(&kern().prozesse);
        match l.iter_mut().find(|p| p.pid == pid && p.natives_abbild.is_none()) {
            Some(p) => {
                p.natives_abbild = Some(abbild);
                Ok(())
            }
            None => Err(abbild),
        }
    })
}

/// Weiterer Faden im laufenden Programm (Systemfunktion 51). Liefert die
/// Faden-Kennung (TID) oder None.
pub fn faden_starten(stapel_kb: usize, f: Box<dyn FnOnce() + Send>) -> Option<u32> {
    let fd = faden();
    if fd.is_null() {
        return None;
    }
    // SAFETY: eigener Faden.
    let pid = unsafe { (*fd).pid };
    kern_abschnitt(|| {
        let name = sperre(&kern().prozesse).iter().find(|p| p.pid == pid)?.name;
        starte_faden_fuer(pid, None, name, stapel_kb, Start::Faden(f))
    })
}

/// Was ein neuer Faden ausführt. Q4 (internes RAM-Leck): keine Box im
/// System-Heap beim Start – bei `Box<dyn FnOnce>` bleibt der Speicher belegt,
/// bis der Aufruf zurückkehrt, und ein Faden, der ohne Abwickeln endet (am
/// Board immer), kehrt nie zurück. Programme starten über ihren `fn()`-
/// Zeiger; die Box eines Nebenfadens legt das Programm selbst an (Heap des
/// Programms).
pub(crate) enum Start {
    Programm(fn()),
    Faden(Box<dyn FnOnce() + Send>),
}

/// PSRAM stack allocation for a platform task.
///
/// # Safety
/// `fd` is the live context passed to `Plattform::task_starten`.
pub unsafe fn stapel_holen(_fd: usize, heap: &Heap, size: usize) -> *mut u8 {
    #[cfg(feature = "native-global-heap")]
    {
        let context = unsafe { &*(_fd as *const Faden) };
        if let Some(owner) = context.global_heap.as_ref() {
            return core::alloc::Layout::from_size_align(size, 16)
                .map_or(core::ptr::null_mut(), |layout| owner.alloc(layout));
        }
    }
    heap.alloc_stapel(size, 16)
}

/// Return a platform task's stack after the task has stopped.
///
/// # Safety
/// `pointer` was returned by `stapel_holen` with this process heap.
pub unsafe fn stapel_frei(heap: &Heap, pointer: *mut u8) -> bool {
    #[cfg(feature = "native-global-heap")]
    if crate::native_heap::free(pointer, None) { return true; }
    unsafe { heap.free_stapel(pointer) }
}

#[cfg_attr(target_os = "espidf", optimize(size))]
fn starte_faden_fuer(pid: u32, tid: Option<u32>, name: &str, stapel_kb: usize, start: Start) -> Option<u32> {
    let k = kern();
    let tid = tid.unwrap_or_else(|| k.naechste_pid.fetch_add(1, Ordering::Relaxed));
    let (heap, _global_heap) = {
        let mut l = sperre(&k.prozesse);
        let p = l.iter_mut().find(|p| p.pid == pid)?;
        p.faeden += 1;
        // Eintrag vor dem Task: endet der Faden, bevor sein Griff da ist,
        // wartet der Aufräumer auf den Griff.
        p.faeden_liste.push(FadenEintrag { tid, griff: None, stapel: stapel_kb * 1024, beendet: false, kontext: 0, zwang: false });
        #[cfg(feature = "native-global-heap")]
        let global_heap = p.global_heap.as_ref().map(|owner| std::sync::Arc::clone(owner));
        #[cfg(not(feature = "native-global-heap"))]
        let global_heap = ();
        (p.heap, global_heap)
    };
    crate::fenster::mit_welt(|w| w.faden_neu(tid, pid, name));
    let fd = Box::into_raw(Box::new(Faden {
        pid,
        tid,
        heap,
        #[cfg(feature = "native-global-heap")]
        global_heap: _global_heap,
        im_kern: AtomicU32::new(0),
        geschuetzt: AtomicU32::new(0),
        speicher_voll: Cell::new(false),
        fehlbelegung: Cell::new(None),
        panik: RefCell::new(None),
        start: Cell::new(Some(start)),
        pinsel: RefCell::new(None),
        bemalt: Default::default(),
        haelt_heap: Cell::new(false),
        ende_flag: AtomicBool::new(false),
        pruef_zaehler: Cell::new(0),
        bibliothek: Cell::new(0),
        hw_fehler: AtomicU32::new(0),
        hw_pc: AtomicU32::new(0),
        hw_adresse: AtomicU32::new(0),
        hw_ra: AtomicU32::new(0),
    })) as usize;
    if let Some(p) = sperre(&k.prozesse).iter_mut().find(|p| p.pid == pid) {
        // Programm soll schon enden: neuer Faden bekommt das Flag gleich mit
        if p.soll_enden {
            // SAFETY: eben angelegt, noch nicht gestartet.
            unsafe { (*(fd as *const Faden)).ende_flag.store(true, Relaxed) };
        }
        if let Some(e) = p.faeden_liste.iter_mut().find(|e| e.tid == tid) {
            e.kontext = fd;
        }
    }
    let pl = k.pl;
    // SAFETY: Heap lebt, bis der Prozess aufgeräumt ist.
    let griff = (pl.task_starten)(name, stapel_kb * 1024, unsafe { &*heap }, fd);
    let mut l = sperre(&k.prozesse);
    let p = l.iter_mut().find(|p| p.pid == pid)?;
    match griff {
        Some(g) => {
            if let Some(e) = p.faeden_liste.iter_mut().find(|e| e.tid == tid) {
                e.griff = Some(g);
            }
            Some(tid)
        }
        None => {
            p.faeden -= 1;
            p.faeden_liste.retain(|e| e.tid != tid);
            drop(l);
            crate::fenster::mit_welt(|w| w.faden_weg(tid));
            // Der Faden lief nie: Kontext selbst freigeben.
            // SAFETY: nie an einen Thread übergeben.
            drop(unsafe { Box::from_raw(fd as *mut Faden) });
            None
        }
    }
}

/// Eintritt jedes Programm-Fadens (von der Plattform im neuen Task
/// gerufen, `fd` = Kontext aus [`starte_faden_fuer`]). Die Box der
/// Startfunktion entsteht erst hier – nach `faden_setzen` im Heap des
/// Programms, sie verschwindet mit seinem Bereich.
pub fn faden_eintritt(fd: usize) {
    let pl = kern().pl;
    (pl.faden_setzen)(fd as *mut Faden);
    // SAFETY: Kontext lebt, solange der Faden läuft; nur dieser Faden nimmt `start`.
    let Some(start) = (unsafe { (*(fd as *const Faden)).start.take() }) else { return };
    let f: Box<dyn FnOnce() + Send> = match start {
        Start::Programm(p) => Box::new(p),
        Start::Faden(b) => b,
    };
    match (pl.ausfuehren)(f) {
        Lauf::SchonBeendet => {}
        Lauf::Normal => faden_ende(Ende::Normal),
        Lauf::Panik => {
            // SAFETY: eigener Faden, noch gesetzt.
            let msg = unsafe { (*(fd as *mut Faden)).panik.borrow_mut().take() };
            let grund = kern_abschnitt(|| Ende::Absturz(msg.unwrap_or_else(|| "Panik".into())));
            faden_ende(grund);
        }
    }
}

/// Meldet den laufenden Faden ab und entfernt seinen Kontext.
fn faden_ende(grund: Ende) {
    let fd = faden();
    if fd.is_null() {
        return;
    }
    kern_abschnitt(|| {
        // SAFETY: eigener Faden.
        let (pid, tid, verworfen) = unsafe { ((*fd).pid, (*fd).tid, (*(*fd).heap).ist_verworfen()) };
        if grund == Ende::SpeicherVoll {
            if let Some(info) = speicher_liste().into_iter().find(|p| p.pid == pid) {
                // SAFETY: the context belongs to this thread until faden_ende returns.
                let failed = unsafe { (*fd).fehlbelegung.get() };
                let allocation = failed.map_or_else(
                    || "allocation=unavailable".to_string(),
                    |(request, free, largest)| format!("request={request} arena_free={free} arena_largest={largest}"),
                );
                crate::sys::debug_text(&format!(
                    "MEM failure {} {allocation} system_largest={} system_free={}",
                    info.speicher_diagnose(), system_frei(), system_frei_gesamt()
                ));
            }
        }
        crate::fenster::mit_welt(|w| w.faden_weg(tid));
        crate::datei::faden_weg(tid);
        let mut l = sperre(&kern().prozesse);
        if let Some(p) = l.iter_mut().find(|p| p.pid == pid) {
            // Schon ausgetragen (Zwangsbeenden am PC: lief weiter)? Dann
            // nicht noch einmal zählen.
            if let Some(e) = p.faeden_liste.iter_mut().find(|e| e.tid == tid && !e.beendet) {
                e.beendet = true;
                p.faeden = p.faeden.saturating_sub(1);
            }
            if grund != Ende::Normal {
                p.soll_enden = true;
                faeden_flaggen(p);
            }
            // Ein Absturz in malloc verwirft den Heap: Die anderen Fäden
            // bekommen dann keinen Speicher und enden vielleicht vor diesem
            let folge = verworfen && p.ende == Some(Ende::SpeicherVoll) && matches!(grund, Ende::Absturz(_));
            if p.ende.is_none() || (p.ende == Some(Ende::Normal) && grund != Ende::Normal) || folge {
                p.ende = Some(grund);
            }
        }
    });
    (kern().pl.faden_setzen)(core::ptr::null_mut());
    // SAFETY: Kontext stammt aus `Box::into_raw`, ist jetzt nicht mehr gesetzt.
    drop(unsafe { Box::from_raw(fd) });
}

/// Beendet den laufenden Programm-Faden sofort (Systemfunktion −1).
pub fn beende_selbst(grund: Ende) -> ! {
    faden_ende(grund);
    (kern().pl.task_beenden)()
}

/// Wird von jeder Systemfunktion eines Programms aufgerufen: beendet den
/// Faden, wenn das Programm beendet werden soll oder sein Heap voll ist.
pub fn pruefe_ende() {
    faden_pruefen(faden());
}

/// Wie [`pruefe_ende`], dazu der Heap des laufenden Programms (für jedes
/// malloc und free: nur einmal nach dem Faden fragen).
pub(crate) fn heap_geprueft() -> Option<&'static Heap> {
    let fd = faden();
    faden_pruefen(fd);
    // SAFETY: eigener Faden; Heap lebt, solange der Faden läuft.
    (!fd.is_null()).then(|| unsafe { &*(*fd).heap })
}

fn faden_pruefen(fd: *mut Faden) {
    if fd.is_null() {
        return;
    }
    // In einem geschützten Abschnitt (Treiber, Update) nicht: Am Board
    // bliebe der Faden dort mit Sperren stehen. Er endet beim nächsten
    // Systemaufruf danach. Im Kern-Abschnitt ebenso (Prüfung 23.12.): Wer
    // dort eine Sperre des Systems hält und nur die Zeit abfragt, liesse sie
    // für immer zu.
    // SAFETY: eigener Faden.
    if unsafe { (*fd).geschuetzt.load(Relaxed) > 0 || (*fd).im_kern.load(Relaxed) > 0 } {
        return;
    }
    // SAFETY: eigener Faden.
    if unsafe { (*fd).speicher_voll.get() } {
        beende_selbst(Ende::SpeicherVoll);
    }
    // SAFETY: eigener Faden.
    if unsafe { (*fd).ende_flag.load(Relaxed) } {
        beende_selbst(Ende::Beendet);
    }
    // Sicherheitsnetz (z. B. Faden, der beim Setzen gerade erst startete):
    // jede 1024. Prüfung mit Blick in die Prozessliste – selten genug, dass
    // die Kernsperre nicht bremst.
    // SAFETY: eigener Faden.
    let n = unsafe { (*fd).pruef_zaehler.get() };
    // SAFETY: eigener Faden.
    unsafe { (*fd).pruef_zaehler.set(n.wrapping_add(1)) };
    if n % 1024 != 0 {
        return;
    }
    // SAFETY: eigener Faden.
    let pid = unsafe { (*fd).pid };
    let soll = kern_abschnitt(|| sperre(&kern().prozesse).iter().any(|p| p.pid == pid && p.soll_enden));
    if soll {
        beende_selbst(Ende::Beendet);
    }
}

/// Beendet ein Programm von aussen (kooperativ: bei seiner nächsten
/// Systemfunktion). false = unbekannte PID.
pub fn beende(pid: u32) -> bool {
    kern_abschnitt(|| {
        let mut l = sperre(&kern().prozesse);
        match l.iter_mut().find(|p| p.pid == pid) {
            Some(p) => {
                p.soll_enden = true;
                faeden_flaggen(p);
                if p.ende.is_none() {
                    p.ende = Some(Ende::Beendet);
                }
                crate::fenster::wecken();
                true
            }
            None => false,
        }
    })
}

/// Ergebnis von [`zwangsbeenden`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zwang {
    /// Programm hat sich (kooperativ) beendet.
    Beendet,
    /// Fäden angehalten und ausgetragen (Board: Task wird gelöscht, Heap frei).
    Angehalten,
    /// Nicht (ganz) angehalten: Plattform kann es nicht (PC: Fenster weg,
    /// Thread läuft weiter, sein Speicher bleibt), oder ein Faden blieb
    /// dauerhaft im Kern bzw. in einem geschützten Abschnitt (endet dann
    /// beim nächsten Systemaufruf).
    Verwaist,
    UnbekanntePid,
}

/// Darf der angehaltene bzw. laufende Faden ausgetragen werden? Nicht, wenn
/// er Kern-Code oder einen geschützten Abschnitt ausführt. Die Sperre seines
/// Programm-Heaps hindert nicht mehr (Q3, Board 26.11.: der Browser blieb mit
/// gesetzter Sperre 5 s lang unanhaltbar, sein Bereich blockierte den Pool):
/// steht er mit gesetzter Sperre, wird der Heap verworfen
/// ([`Heap::verwerfen`]) – der Aufräumer gibt den Stapel dann nicht mehr
/// einzeln frei, der Bereich geht als Ganzes zurück.
///
/// # Safety
/// `kontext` ist 0 oder ein lebender `Faden`.
unsafe fn frei_anhaltbar(kontext: usize) -> bool {
    if kontext == 0 {
        return false;
    }
    // SAFETY: Vertrag des Aufrufers.
    let f = unsafe { &*(kontext as *const Faden) };
    f.im_kern.load(Ordering::Acquire) == 0 && f.geschuetzt.load(Ordering::Acquire) == 0
}

/// Beendet ein Programm auch dann, wenn es keine Systemfunktion mehr ruft
/// (Endlosschleife; Taskmanager, A6). Erst kooperativ (bis `warte_ms`),
/// dann wird jeder noch laufende Faden angehalten – aber nur, wenn er
/// gerade keinen Kern-Code und keinen [`geschuetzt`]en Abschnitt ausführt
/// (ist danach die Sperre seines Heaps gesetzt, wird der Heap verworfen,
/// siehe [`frei_anhaltbar`]): Alles, was ein Programm
/// mit dem System teilt (Kern-Tabellen, Sperren, Treiber, Ausgabe), wird
/// nur dort angefasst (stdout/stderr der C-Programme gehen deshalb über das
/// Debug-Board). Geprüft wird vor dem Anhalten (dann wird ein Faden, der im
/// Kern wartet, gar nicht angefasst) und danach noch einmal (er könnte
/// gerade eingetreten sein → fortsetzen, später erneut).
///
/// Anhalten, Prüfen und Austragen geschehen unter der Prozesstabelle: Der
/// Faden kann nicht zugleich selbst enden, der Aufräumer seinen Griff nicht
/// freigeben, ein zweiter Aufruf ihn nicht noch einmal austragen. Fenster
/// und Dateien werden gleich danach entfernt; Task, Stapel, Kontext, Heap
/// und Sockets gibt [`aufraeumen`] frei (räumt auch die Fenster ab, falls
/// der Aufrufer selbst vorher endet).
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn zwangsbeenden(pid: u32, warte_ms: u32) -> Zwang {
    if eigene_pid() == Some(pid) {
        beende_selbst(Ende::Beendet);
    }
    if !beende(pid) {
        return Zwang::UnbekanntePid;
    }
    let k = kern();
    let laeuft = || {
        kern_abschnitt(|| {
            sperre(&k.prozesse).iter().find(|p| p.pid == pid).is_some_and(|p| p.startet || p.faeden_liste.iter().any(|e| !e.beendet))
        })
    };
    let mut gewartet = 0;
    while gewartet < warte_ms {
        if !laeuft() {
            return Zwang::Beendet;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        gewartet += 20;
    }
    let mut verwaist = false;
    for _versuch in 0..250 {
        let (weg, offen) = kern_abschnitt(|| {
            let mut l = sperre(&k.prozesse);
            let Some(p) = l.iter_mut().find(|p| p.pid == pid) else { return (Vec::new(), false) };
            let heap = p.heap;
            let mut weg = Vec::new();
            let mut offen = p.startet;
            for e in p.faeden_liste.iter_mut().filter(|e| !e.beendet) {
                let Some(g) = e.griff else {
                    offen = true; // Task startet gerade
                    continue;
                };
                let Some(anhalten) = k.pl.task_anhalten else {
                    // Plattform kann nicht anhalten (PC): nur austragen. Der
                    // Eintrag bleibt, bis der Thread wirklich endet – so wird
                    // kein Speicher unter laufendem Code freigegeben.
                    e.beendet = true;
                    e.kontext = 0;
                    weg.push(e.tid);
                    verwaist = true;
                    continue;
                };
                // SAFETY: nicht beendet → Kontext lebt.
                if !unsafe { frei_anhaltbar(e.kontext) } {
                    offen = true; // im Kern / geschützt: nicht anfassen
                    continue;
                }
                if !anhalten(g) {
                    offen = true; // stand nicht rechtzeitig: später erneut
                    continue;
                }
                // SAFETY: wie oben; Faden steht.
                if !unsafe { frei_anhaltbar(e.kontext) } {
                    (k.pl.task_fortsetzen)(g);
                    offen = true;
                    continue;
                }
                // Sperre des Heaps gesetzt (vom angehaltenen Faden oder
                // einem, der gleich angehalten wird): Heap verwerfen, damit
                // niemand mehr auf sie wartet (Aufräumer, TLS-Rückrufe)
                // SAFETY: Heap lebt mit dem Prozess.
                let h = unsafe { &*heap };
                if h.gesperrt() && !h.ist_verworfen() {
                    h.verwerfen();
                    let halter = h.sperre_halter();
                    crate::sys::debug_text(&format!(
                        "Zwangsbeenden pid {pid}: tid {} stand mit gesetzter Heap-Sperre (zuletzt genommen von {}) – Heap verworfen",
                        e.tid,
                        if halter == e.kontext { "diesem Faden" } else if halter == 0 { "unbekannt" } else { "einem anderen Faden" }
                    ));
                }
                // Steht für immer: `task_weg` meldet ihn ab jetzt als weg
                e.beendet = true;
                e.zwang = true;
                weg.push(e.tid);
            }
            p.faeden = p.faeden.saturating_sub(weg.len() as u32);
            if p.ende.is_none() {
                p.ende = Some(Ende::Beendet);
            }
            (weg, offen)
        });
        for &tid in &weg {
            kern_abschnitt(|| {
                crate::fenster::mit_welt(|w| w.faden_weg(tid));
                crate::datei::faden_weg(tid);
            });
        }
        if !offen {
            return if verwaist { Zwang::Verwaist } else { Zwang::Angehalten };
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Q3-Fund (Board 25.11.): Browser blieb verwaist, sein Bereich im Pool –
    // je Faden festhalten, warum er sich nicht anhalten liess
    let grund = kern_abschnitt(|| {
        let l = sperre(&k.prozesse);
        let Some(p) = l.iter().find(|p| p.pid == pid) else { return String::new() };
        // SAFETY: Heap lebt mit dem Prozess.
        let heap_zu = unsafe { &*p.heap }.gesperrt();
        p.faeden_liste
            .iter()
            .filter(|e| !e.beendet)
            .map(|e| {
                if e.kontext == 0 {
                    return format!("tid {} ohne Kontext (startet)", e.tid);
                }
                // SAFETY: nicht beendet → Kontext lebt.
                let f = unsafe { &*(e.kontext as *const Faden) };
                format!("tid {} im_kern {} geschuetzt {} heap_gesperrt {}", e.tid, f.im_kern.load(Ordering::Acquire), f.geschuetzt.load(Ordering::Acquire), heap_zu)
            })
            .collect::<Vec<_>>()
            .join("; ")
    });
    crate::sys::debug_text(&format!("Zwangsbeenden pid {pid}: verwaist – {grund}"));
    Zwang::Verwaist
}

/// PID des laufenden Programms (None = Kern/System).
pub fn eigene_pid() -> Option<u32> {
    let fd = faden();
    // SAFETY: eigener Faden.
    (!fd.is_null()).then(|| unsafe { (*fd).pid })
}

/// Ist das laufende Programm ein Systemdienst („@…“: Menü, Meldung,
/// Tastatur, Taskleiste)? Kern/System zählt dazu.
pub(crate) fn eigener_ist_dienst() -> bool {
    let Some(pid) = eigene_pid() else { return true };
    kern_abschnitt(|| sperre(&kern().prozesse).iter().find(|p| p.pid == pid).is_none_or(|p| p.name.starts_with('@')))
}

/// Startparameter des laufenden Programms.
pub fn argumente() -> String {
    let Some(pid) = eigene_pid() else { return String::new() };
    ins_programm(kern_abschnitt(|| {
        sperre(&kern().prozesse).iter().find(|p| p.pid == pid).map(|p| p.argumente.clone()).unwrap_or_default()
    }))
}

/// Display name of the current process, including an EApp's executable basename.
pub(crate) fn eigener_anzeigename() -> Option<String> {
    let pid = eigene_pid()?;
    Some(ins_programm(kern_abschnitt(|| {
        sperre(&kern().prozesse)
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| p.anzeige_name.as_deref().unwrap_or(p.name).to_owned())
            .unwrap_or_else(|| format!("pid {pid}"))
    })))
}

/// TID des laufenden Fadens (None = Kern/System).
pub fn eigene_tid() -> Option<u32> {
    let fd = faden();
    // SAFETY: eigener Faden.
    (!fd.is_null()).then(|| unsafe { (*fd).tid })
}

/// Heap des laufenden Programm-Fadens (Funktion 68.12).
pub(crate) fn eigener_heap() -> Option<&'static Heap> {
    let fd = faden();
    // SAFETY: eigener Faden; Heap lebt, solange der Faden läuft.
    (!fd.is_null()).then(|| unsafe { &*(*fd).heap })
}

#[cfg(feature = "native-global-heap")]
pub(crate) fn eigener_global_heap() -> Option<&'static std::sync::Arc<crate::native_heap::Shared>> {
    let fd = faden();
    // SAFETY: this thread's owner remains alive until all its tasks have stopped.
    unsafe { fd.as_ref()?.global_heap.as_ref() }
}

/// Laufende Programme.
pub fn liste() -> Vec<ProzessInfo> {
    liste_mit_stapel(false)
}

/// Detailed independently sampled memory counters; only diagnostic callers scan stacks.
pub fn speicher_liste() -> Vec<ProzessInfo> {
    let mut entries = liste_mit_stapel(true);
    kern_abschnitt(|| {
        let windows = crate::fenster::speicher_je_pid();
        for entry in &mut entries {
            entry.fenster_groesse = windows.iter().find(|w| w.0 == entry.pid).map_or(0, |w| w.1);
            entry.bildpuffer_groesse = crate::native_image_buffer::bytes(entry.pid);
            entry.not_belegt = crate::alloc::not_belegt(entry.pid);
        }
    });
    entries
}

#[cfg(feature = "hati-memory-stats")]
pub(crate) fn eigene_heap_metriken() -> Option<(usize, usize, usize, bool, usize, usize)> {
    let pid = eigene_pid()?;
    kern_abschnitt(|| {
        let prozesse = sperre(&kern().prozesse);
        let p = prozesse.iter().find(|p| p.pid == pid)?;
        let h = p.heap();
        #[cfg(feature = "native-global-heap")]
        let (shared, peak, global) = p.global_heap.as_ref().map_or((0, 0, false), |heap| (heap.used(), heap.peak(), true));
        #[cfg(not(feature = "native-global-heap"))]
        let (shared, peak, global) = (0, 0, false);
        let overhead = h.verwaltungs_groesse(p.basis);
        Some((
            h.belegt().saturating_add(shared),
            h.spitze().saturating_add(peak),
            p.faeden_liste.iter().map(|thread| thread.stapel).sum(),
            global,
            h.heap_belegt().saturating_add(overhead),
            h.heap_spitze().saturating_add(overhead),
        ))
    })
}

pub(crate) fn speicher_fehler_loggen(kind: &str, request: usize) {
    kern_abschnitt(|| {
        let Some(pid) = eigene_pid() else {
            crate::sys::debug_text(&format!("MEM failure {kind} pid=unavailable request={request}"));
            return;
        };
        if let Some(info) = speicher_liste().into_iter().find(|p| p.pid == pid) {
            let heap = eigener_heap();
            let free = heap.map_or(0, |h| h.groesse().saturating_sub(h.belegt()));
            let largest = heap.map_or(0, |h| h.groesster_freier_block());
            crate::sys::debug_text(&format!(
                "MEM failure {kind} {} request={request} arena_free={free} arena_largest={largest} system_largest={} system_free={}",
                info.speicher_diagnose(), system_frei(), system_frei_gesamt()
            ));
        } else {
            crate::sys::debug_text(&format!("MEM failure {kind} pid={pid} request={request} process=unavailable"));
        }
    });
}

#[cfg(all(target_os = "espidf", target_arch = "riscv32"))]
pub(crate) fn eigene_speichervorgabe() -> Option<(usize, usize)> {
    let pid = eigene_pid()?;
    kern_abschnitt(|| {
        sperre(&kern().prozesse).iter().find(|p| p.pid == pid)
            .map(|p| (p.heap_vorgabe / 1024, p.stapel_vorgabe / 1024))
    })
}

fn liste_mit_stapel(messen: bool) -> Vec<ProzessInfo> {
    ins_programm(kern_abschnitt(|| {
        sperre(&kern().prozesse)
            .iter()
            .map(|p| {
                // SAFETY: Heap lebt, solange der Prozess in der Tabelle steht.
                let h = unsafe { &*p.heap };
                #[cfg(feature = "native-global-heap")]
                let (shared, peak) = p.global_heap.as_ref().map_or((0, 0), |h| (h.used(), h.peak()));
                #[cfg(not(feature = "native-global-heap"))]
                let (shared, peak) = (0, 0);
                ProzessInfo {
                    pid: p.pid,
                    name: p.name,
                    anzeige_name: p.anzeige_name.clone(),
                    faeden: p.faeden,
                    heap_belegt: h.belegt().saturating_add(shared),
                    heap_spitze: h.spitze().saturating_add(peak),
                    heap_groesse: h.groesse().saturating_add(shared),
                    heap_vorgabe: p.heap_vorgabe,
                    stapel_vorgabe: p.stapel_vorgabe,
                    stapel_groesse: p.faeden_liste.iter().map(|f| f.stapel).sum(),
                    stapel_spitze: messen.then(|| p.faeden_liste.iter().try_fold(0usize, |sum, f| {
                        let frei = (kern().pl.task_stapel_frei?)(f.griff?)?;
                        Some(sum + f.stapel.saturating_sub(frei))
                    })).flatten(),
                    abbild_groesse: p.natives_abbild.as_ref().map_or(0, |image| image.allocated_bytes()),
                    bildpuffer_groesse: 0,
                    fenster_groesse: 0,
                    not_belegt: 0,
                    endet: p.soll_enden || p.faeden == 0,
                }
            })
            .collect()
    }))
}

/// Wie ein beendetes Programm endete (None = läuft noch oder unbekannt).
pub fn ende_von(pid: u32) -> Option<Ende> {
    kern_abschnitt(|| {
        sperre(&kern().protokoll)
            .iter()
            .rev()
            .find(|(p, _, _)| *p == pid)
            .map(|(_, _, e)| e.clone())
    })
}

/// Native-app process state: 0 running, 1 normal, 2 terminated, 3 crash,
/// 4 memory exhaustion, or -36 when unknown or cleanup has not recorded exit.
pub(crate) fn nativer_status(pid: u32) -> i32 {
    if pid == 0 { return -33; }
    let Some(k) = KERN.get() else { return -36 };
    kern_abschnitt(|| {
        if let Some((_, _, end)) = sperre(&k.protokoll).iter().rev().find(|(id, _, _)| *id == pid) {
            return match end {
                Ende::Normal => 1,
                Ende::Beendet => 2,
                Ende::Absturz(_) => 3,
                Ende::SpeicherVoll => 4,
            };
        }
        if sperre(&k.prozesse).iter().any(|process| process.pid == pid) { 0 } else { -36 }
    })
}

/// Abstürze (Panik, Speicher voll) seit dem letzten Aufruf – für die
/// Meldung der Shell (D12). (Name, Grund)
pub fn neue_abstuerze() -> Vec<(String, Ende)> {
    ins_programm(kern_abschnitt(|| {
        let k = kern();
        // Zähler unter der Protokollsperre lesen (aufraeumen erhöht ihn dort)
        let prot = sperre(&k.protokoll);
        let nr = k.protokoll_nr.load(Ordering::Acquire);
        let alt = k.gemeldet.swap(nr, Ordering::AcqRel);
        let neu = nr.wrapping_sub(alt) as usize;
        prot.iter()
            .rev()
            .take(neu.min(prot.len()))
            .filter(|(_, _, e)| matches!(e, Ende::Absturz(_) | Ende::SpeicherVoll))
            .map(|(_, n, e)| (n.clone(), e.clone()))
            .collect()
    }))
}

/// Was nach dem Ende eines Programms noch zu tun ist, je Aufgabe ein Eintrag;
/// 0: gerade für keines.
static NACH_ENDE: Mutex<Vec<(u32, fn())>> = Mutex::new(Vec::new());

/// `f` rufen, wenn das eigene Programm zu Ende ist, auch wenn es beendet wird
/// oder sein Speicher voll ist: für das, was ausserhalb von ihm weiterliefe.
/// `f` hält sich kurz und ruft nichts vom Kern.
pub fn nach_ende(f: fn()) {
    let Some(pid) = eigene_pid() else { return };
    kern_abschnitt(|| {
        let mut l = sperre(&NACH_ENDE);
        match l.iter_mut().find(|e| core::ptr::fn_addr_eq(e.1, f)) {
            Some(e) => e.0 = pid,
            None => l.push((pid, f)),
        }
    });
}

/// Räumt ab: beendete Fäden einzeln (Stapel und Task-Kopf frei, auch
/// solange das Programm weiterläuft), beendete Programme ganz (Bereich wird
/// erst beim nächsten Durchlauf freigegeben). Läuft periodisch im
/// Aufräum-Thread.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn aufraeumen() {
    kern_abschnitt(|| {
        crate::native_websocket::retry_cleanup();
        crate::native_font_cache::maintain();
        let k = kern();
        let alt_frei = core::mem::take(&mut *sperre(&k.frei_spaeter));
        let mut fertig = Vec::new();
        let mut griffe = Vec::new();
        // (TID, Kontext eines zwangsweise angehaltenen Fadens)
        let mut weg = Vec::new();
        {
            let mut l = sperre(&k.prozesse);
            for p in l.iter_mut() {
                p.faeden_liste.retain(|e| match e.griff {
                    Some(g) if e.beendet && (k.pl.task_weg)(g) => {
                        griffe.push(g);
                        weg.push((e.tid, if e.zwang { e.kontext } else { 0 }));
                        false
                    }
                    _ => true,
                });
            }
            let mut i = 0;
            while i < l.len() {
                let p = &l[i];
                if p.faeden == 0 && !p.startet && p.faeden_liste.is_empty() {
                    // (vor dem Austragen: Danach darf es neu starten)
                    let pid = p.pid;
                    for e in sperre(&NACH_ENDE).iter_mut().filter(|e| e.0 == pid) {
                        e.0 = 0;
                        (e.1)();
                    }
                    fertig.push(l.remove(i));
                    NOCH_BELEGT.fetch_add(1, Ordering::SeqCst);
                } else {
                    i += 1;
                }
            }
        }
        for g in griffe {
            (k.pl.task_freigeben)(g);
        }
        for (tid, kontext) in weg {
            // Fenster/Dateien: meist schon weg (faden_ende, zwangsbeenden);
            // hier nur, falls der Beendende vorher selbst endete.
            crate::fenster::mit_welt(|w| w.faden_weg(tid));
            crate::datei::faden_weg(tid);
            if kontext != 0 {
                // SAFETY: Task ist gelöscht; Kontext aus Box::into_raw, nie
                // anderswo freigegeben (zwangsweise angehalten).
                let f = unsafe { Box::from_raw(kontext as *mut Faden) };
                // Review 27.11.: wurde der Faden vor seinem Start angehalten,
                // liegt die Startfunktion noch hier – ihren Destruktor
                // (Programmcode, kann Sperren nehmen) nicht im Aufräumer
                // ausführen; der Speicher liegt im Heap des Programms und
                // geht mit dessen Bereich
                if let Some(start) = f.start.take() {
                    core::mem::forget(start);
                }
                drop(f);
            }
        }
        let mut neu_frei = Vec::new();
        for mut p in fertig {
            // Offene Sockets des Programms schließen (W9)
            crate::netz::prozess_ende(p.pid);
            crate::native_ipc::process_end(p.pid);
            crate::native_scanout::process_end(p.pid);
            crate::native_font_cache::process_end(p.pid);
            crate::native_image_buffer::process_end(p.pid);
            crate::native_storage::process_end(p.pid);
            crate::native_hati_cache::process_end(p.pid);
            crate::native_hati_export::process_end(p.pid);
            crate::native_sd_media::process_end(p.pid);
            crate::native_https::process_end(p.pid);
            crate::native_async_http::BROKER.process_end(p.pid);
            crate::native_stream_http::BROKER.process_end(p.pid);
            crate::native_async_websocket::BROKER.process_end(p.pid);
            crate::native_websocket::process_end(p.pid);
            drop(p.natives_abbild.take());
            #[cfg(feature = "native-global-heap")]
            drop(p.global_heap.take());
            region_austragen(p.heap);
            // M8 (Lecksuche am Board): wuchs der System-Heap seit dem Start
            // deutlich, Programm nennen (auch andere Fäden können belegt
            // haben – ein Hinweis, kein Beweis)
            let zuwachs = crate::system_belegt() - p.system_beim_start;
            if zuwachs > 16 * 1024 {
                crate::sys::debug_text(&format!("System-Heap: {} endete, seit seinem Start {:+} KB", p.name, zuwachs / 1024));
            }
            not_freigeben(p.pid);
            neu_frei.push((p.basis as usize, p.laenge(), p.heap().geschrumpft()));
            let mut prot = sperre(&k.protokoll);
            if prot.len() >= PROTOKOLL {
                prot.remove(0);
            }
            prot.push((p.pid, p.anzeige_name.take().unwrap_or_else(|| p.name.to_owned()), p.ende.unwrap_or(Ende::Normal)));
            k.protokoll_nr.fetch_add(1, Ordering::AcqRel);
            drop(prot);
        }
        // (ein Bild lang kann die Ausgabe noch daraus lesen)
        let (noch, alt_frei): (Vec<_>, Vec<_>) = alt_frei.into_iter().partition(|&(b, n, _)| crate::alloc::geliehen(b, n));
        neu_frei.extend(noch);
        let wieder_platz = !alt_frei.is_empty();
        for (b, n, abgegeben) in alt_frei {
            (k.pl.bereich_frei)(b as *mut u8, n);
            NOCH_BELEGT.fetch_sub(1, Ordering::SeqCst);
            LUECKEN.fetch_or(abgegeben, Ordering::Relaxed);
        }
        sperre(&k.frei_spaeter).extend(neu_frei);
        if wieder_platz {
            WIEDER_PLATZ.store(true, Ordering::Relaxed);
        }
        if !start_laeuft() {
            let gleich = crate::ablegen::GLEICH_ZU_SEHEN.swap(0, Ordering::Relaxed);
            if (WIEDER_PLATZ.swap(false, Ordering::Relaxed) || gleich > 0) && !crate::ablegen::zurueck(gleich > 0) {
                crate::ablegen::GLEICH_ZU_SEHEN.fetch_max(gleich.saturating_sub(1), Ordering::Relaxed);
            }
        }
    });
}

#[cfg(test)]
mod display_name_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    static RELEASE: AtomicBool = AtomicBool::new(false);
    static ENTRY: ProgrammEintrag = ProgrammEintrag {
        name: "native-app", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: crash,
    };

    fn crash() {
        while !RELEASE.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("test crash");
    }

    #[test]
    fn eapp_names_survive_process_cleanup_and_do_not_include_arguments() {
        crate::init(&crate::PC, &[]);
        RELEASE.store(false, Ordering::Release);
        let requests = ["/sys/apps/alpha.eapp\0private-one", "/sd/apps/beta.eapp\0private-two"];
        let pids: Vec<_> = requests.iter().map(|request| {
            let pid = starte_mit(&ENTRY, request).unwrap();
            let name = crate::native::anzeigename(&crate::native::RUNNER, request).unwrap();
            sperre(&kern().prozesse).iter_mut().find(|p| p.pid == pid).unwrap().anzeige_name = Some(name.to_owned());
            pid
        }).collect();
        let live = liste();
        assert_eq!(live.iter().find(|p| p.pid == pids[0]).unwrap().anzeigename(), "alpha.eapp");
        assert_eq!(live.iter().find(|p| p.pid == pids[1]).unwrap().anzeigename(), "beta.eapp");
        RELEASE.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(5);
        while pids.iter().any(|pid| ende_von(*pid).is_none()) {
            aufraeumen();
            assert!(Instant::now() < deadline, "process cleanup timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        let crashes = neue_abstuerze();
        for expected in ["alpha.eapp", "beta.eapp"] {
            assert!(crashes.iter().any(|(name, end)| name == expected && matches!(end, Ende::Absturz(_))), "{crashes:?}");
        }
        assert!(crashes.iter().all(|(name, _)| !name.contains("private")));
    }
}

#[cfg(all(test, feature = "native-global-heap"))]
mod native_heap_tests {
    use super::*;
    use crate::native_heap::{Owned, RESERVE};
    use core::alloc::{GlobalAlloc, Layout};
    use core::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    static SERIAL: Mutex<()> = Mutex::new(());
    static MODE: AtomicUsize = AtomicUsize::new(0);
    static READY: AtomicBool = AtomicBool::new(false);
    static CHILD: AtomicBool = AtomicBool::new(false);
    static LEAK: AtomicUsize = AtomicUsize::new(0);
    static ENTRY: ProgrammEintrag =
        ProgrammEintrag { name: "shared-test", heap_kb: 512, bild_kb: 0, stapel_kb: 64, start: entry };

    fn setup() -> std::sync::MutexGuard<'static, ()> {
        let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        init(&crate::PC, &[]);
        guard
    }

    fn wait(mut predicate: impl FnMut() -> bool) {
        let start = Instant::now();
        while !predicate() {
            aufraeumen();
            assert!(start.elapsed() < Duration::from_secs(5), "shared heap test timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn entry() {
        let owner = eigener_global_heap().unwrap();
        let heap = eigener_heap().unwrap();
        assert!(heap.groesse() < 16 * 1024, "must not reserve a fixed app heap/stack arena");
        let layout = Layout::from_size_align(768 * 1024, 4096).unwrap();
        // Exercise the real Rust GlobalAlloc path in a process context.
        let p = unsafe { crate::KernAlloc.alloc_zeroed(layout) };
        assert!(!p.is_null());
        assert_eq!(p as usize % 4096, 0);
        assert!(!heap.enthaelt(p));
        assert!(unsafe { core::slice::from_raw_parts(p, layout.size()) }.iter().all(|&b| b == 0));
        let grown = unsafe { crate::KernAlloc.realloc(p, layout, 1024 * 1024) };
        assert!(!grown.is_null());
        assert_eq!(grown as usize % 4096, 0);
        assert!(unsafe { core::slice::from_raw_parts(grown, layout.size()) }.iter().all(|&b| b == 0));
        unsafe { crate::KernAlloc.dealloc(grown, Layout::from_size_align(1024 * 1024, 4096).unwrap()) };
        assert_eq!(owner.used(), 0);

        // The firmware platform allocates all native task stacks through this path.
        let stack = unsafe { stapel_holen(faden() as usize, heap, 64 * 1024) };
        assert!(!stack.is_null());
        assert!(owner.used() >= 64 * 1024);
        assert!(unsafe { stapel_frei(heap, stack) });
        assert_eq!(owner.used(), 0);
        let native = (crate::native::API.alloc)(800 * 1024);
        assert!(!native.is_null());
        let resized = unsafe { crate::sys::speicher_neu(native.cast(), 800 * 1024, 900 * 1024) };
        assert!(!resized.is_null());
        assert!(unsafe { (crate::native::API.free)(resized.cast()) } == 0);
        assert_eq!(owner.used(), 0);
        // Leave an ABI block and a child-thread Rust allocation for exit cleanup.
        let native = (crate::native::API.alloc)(800 * 1024);
        LEAK.store(native as usize, Ordering::SeqCst);
        assert!(!native.is_null());
        faden_starten(64, Box::new(|| {
            let owner = eigener_global_heap().unwrap();
            let layout = Layout::from_size_align(900 * 1024, 256).unwrap();
            let p = unsafe { crate::KernAlloc.alloc(layout) };
            assert!(!p.is_null());
            assert!(owner.used() >= 1700 * 1024);
            CHILD.store(true, Ordering::SeqCst);
        })).unwrap();
        while !CHILD.load(Ordering::SeqCst) {
            pruefe_ende();
            std::thread::sleep(Duration::from_millis(1));
        }
        let info = liste().into_iter().find(|p| p.pid == eigene_pid().unwrap()).unwrap();
        assert!(info.heap_belegt >= 1700 * 1024);
        assert!(info.heap_spitze >= info.heap_belegt);
        assert!(info.heap_groesse >= info.heap_belegt);
        assert!(crate::sys::programm_speicher_frei().unwrap() > 512 * 1024);
        READY.store(true, Ordering::SeqCst);
        match MODE.load(Ordering::SeqCst) {
            1 => panic!("shared heap crash"),
            2 => loop {
                pruefe_ende();
                std::thread::sleep(Duration::from_millis(1));
            },
            3 => beende_selbst(Ende::Normal),
            _ => {}
        }
    }

    #[test]
    fn shared_process_routing_accounting_and_exit_cleanup() {
        let _guard = setup();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) { crate::TEST_OHNE_ABWICKELN.store(false, Ordering::SeqCst); }
        }
        let _reset = Reset;
        let baseline = crate::system_belegt();
        for mode in 0..4 {
            MODE.store(mode, Ordering::SeqCst);
            READY.store(false, Ordering::SeqCst);
            CHILD.store(false, Ordering::SeqCst);
            crate::TEST_OHNE_ABWICKELN.store(mode == 3, Ordering::SeqCst);
            let pid = starte_mit_heapmodus(&ENTRY, "", ENTRY.heap_kb, ENTRY.stapel_kb, true).unwrap();
            wait(|| READY.load(Ordering::SeqCst) || ende_von(pid).is_some());
            assert!(READY.load(Ordering::SeqCst), "process failed before exercising shared allocation paths");
            if mode == 2 { assert!(beende(pid)); }
            wait(|| ende_von(pid).is_some());
            crate::TEST_OHNE_ABWICKELN.store(false, Ordering::SeqCst);
            let end = ende_von(pid).unwrap();
            assert!(match mode {
                1 => matches!(end, Ende::Absturz(_)),
                2 => end == Ende::Beendet,
                _ => end == Ende::Normal,
            }, "{end:?}");
            assert!(!crate::native_heap::free(LEAK.load(Ordering::SeqCst) as *mut u8, None));
            assert_eq!(crate::system_belegt(), baseline, "all owned leaks must be reclaimed");
            aufraeumen();
        }
    }

    #[test]
    fn shared_ownership_unbounded_tracking_and_cross_thread_free() {
        let _guard = setup();
        let baseline = crate::system_belegt();
        let owner = Owned::new();
        let other = Owned::new();
        let layout = Layout::from_size_align(37, 256).unwrap();
        let pointer = owner.alloc(layout);
        assert!(!pointer.is_null());
        assert_eq!(pointer as usize % 256, 0);
        assert!(!other.free(pointer));
        assert!(!owner.free(unsafe { pointer.add(1) }));
        let address = pointer as usize;
        std::thread::spawn(move || unsafe { crate::KernAlloc.dealloc(address as *mut u8, layout) }).join().unwrap();
        assert_eq!(owner.used(), 0);
        assert!(!owner.free(pointer));
        assert!(owner.peak() >= layout.size());
        let pointers: Vec<usize> = (0..512).map(|_| {
            let pointer = owner.alloc(layout);
            assert!(!pointer.is_null());
            pointer as usize
        }).collect();
        assert!(owner.used() >= 512 * layout.size());
        let worker = std::thread::spawn(move || {
            for pointer in pointers { crate::native_heap::free(pointer as *mut u8, None); }
        });
        drop(owner);
        worker.join().unwrap();
        assert_eq!(crate::system_belegt(), baseline);
    }

    #[test]
    fn shared_reserve_counts_headers_and_checks_contiguous_room() {
        let _guard = setup();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                crate::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
                crate::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
            }
        }
        let _reset = Reset;
        let owner = Owned::new();
        let layout = Layout::from_size_align(4096, 16).unwrap();
        crate::grafik::TEST_SYSTEM_GESAMT.store(RESERVE + 4096, Ordering::SeqCst);
        assert!(owner.alloc(layout).is_null());
        crate::grafik::TEST_SYSTEM_GESAMT.store(RESERVE + 8192, Ordering::SeqCst);
        crate::grafik::TEST_SYSTEM_FREI.store(4096, Ordering::SeqCst);
        assert!(owner.alloc(layout).is_null());
        crate::grafik::TEST_SYSTEM_FREI.store(8192, Ordering::SeqCst);
        let pointer = owner.alloc(layout);
        assert!(!pointer.is_null());
        assert!(owner.used() > layout.size());
        assert!(owner.free(pointer));
        assert!(owner.alloc(Layout::from_size_align(isize::MAX as usize, 1).unwrap()).is_null());
        assert_eq!(owner.used(), 0);
    }
}
