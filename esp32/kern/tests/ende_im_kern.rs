//! Prüfung vom 23.12.: Ein Programm, das beendet werden soll oder dessen Heap
//! voll ist, endet nicht mitten in einem Kern-Abschnitt. Dort hält es oft eine
//! Sperre des Systems (Symbolspeicher, Einstellungen); am Board wird nichts
//! abgewickelt, sie bliebe für immer zu und alle anderen warteten auf sie.
use kern::{KernAlloc, ProgrammEintrag, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static SPERRE: Mutex<u32> = Mutex::new(0);
static STUFE: AtomicU32 = AtomicU32::new(0);

fn programm() {
    kern::kern_abschnitt(|| {
        let mut g = SPERRE.lock().unwrap();
        STUFE.store(1, SeqCst);
        while STUFE.load(SeqCst) == 1 {
            std::thread::sleep(Duration::from_millis(2));
        }
        // soll jetzt enden: Systemaufrufe mit gehaltener Sperre
        sys::zeitzaehler();
        let _ = sys::zeit_ns();
        *g = 7;
        drop(g);
        STUFE.store(3, SeqCst);
    });
    sys::zeitzaehler();
    STUFE.store(4, SeqCst);
}

static PROGRAMME: &[ProgrammEintrag] = &[ProgrammEintrag { name: "probe", heap_kb: 128, bild_kb: 0, stapel_kb: 48, start: programm }];

#[test]
fn endet_erst_nach_dem_kern_abschnitt() {
    kern::init(&kern::PC, PROGRAMME);
    let bis = |f: &dyn Fn() -> bool, was: &str| {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(5), "Zeitüberschreitung: {was}, Stufe {}", STUFE.load(SeqCst));
            std::thread::sleep(Duration::from_millis(2));
            kern::aufraeumen();
        }
    };
    let p = kern::starte_name("probe").unwrap();
    bis(&|| STUFE.load(SeqCst) == 1, "Sperre gehalten");
    assert!(kern::beende(p));
    STUFE.store(2, SeqCst);
    bis(&|| kern::ende_von(p).is_some() && !kern::liste().iter().any(|q| q.pid == p), "Programm zu Ende");
    assert_eq!(STUFE.load(SeqCst), 3, "im Kern-Abschnitt zu Ende gelaufen, danach gleich beendet");
    assert_eq!(*SPERRE.lock().expect("Sperre heil"), 7);
}
