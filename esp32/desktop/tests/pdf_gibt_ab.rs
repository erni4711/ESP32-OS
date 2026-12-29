//! Der PDF-Betrachter wartet auf die Auswahl einer Datei und hält dabei 5,6 MB,
//! von denen er 0,2 benutzt. Ein anderes Programm bekommt davon, was es
//! braucht. (Waveshare 28.12.: Die Einstellungen meldeten daneben „zu wenig
//! Speicher“, und das Startmenü stürzte ab.)
use kern::{KernAlloc, Plattform, ProgrammEintrag, bereichspool as pool};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const KB: usize = 1024;

static BOARD: Plattform = Plattform {
    bereich_holen: |n| pool::bereich_holen(n).map_or(core::ptr::null_mut(), |a| a as *mut u8),
    bereich_frei: |p, n| assert!(pool::bereich_frei(p as usize, n)),
    ..kern::PC
};

fn heap_kb(pid: u32) -> usize {
    kern::liste().iter().find(|p| p.pid == pid).map_or(0, |p| p.heap_groesse / KB)
}

#[test]
fn wer_auf_eine_auswahl_wartet_gibt_platz_ab() {
    let wurzel = std::env::temp_dir().join(format!("esp32os_pdf_gibt_ab_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    let speicher = Vec::leak(vec![0u8; 12 * 1024 * KB]);
    kern::init(&BOARD, desktop::PROGRAMME);
    pool::anlegen(speicher.as_ptr() as usize, speicher.len());
    kern::mass::display_setzen(kern::mass::Mass::ZWEI);
    kern::fenster::bildschirm(640, 360);
    kern::datei::einhaengen("/sys", &wurzel);
    kern::datei::einhaengen("/rd/1", &wurzel);
    let programme: &[ProgrammEintrag] = desktop::PROGRAMME;
    for e in programme.iter().filter(|e| ["pdfbetrachter", "bildbetrachter"].contains(&e.name)) {
        let pid = kern::starte(e).unwrap_or_else(|f| panic!("{}: {f:?}", e.name));
        let t = Instant::now();
        while kern::sys::fenster_liste().is_empty() {
            assert!(t.elapsed() < Duration::from_secs(10), "{}: kein Fenster", e.name);
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(800));
        let vorher = heap_kb(pid);
        let (frei, block, _) = pool::stand().unwrap();
        // mehr als jetzt am Stück frei ist: Das kann nur er abgeben
        let gab = kern::prozess::heap_abgeben_test(block + 1024 * KB);
        println!("{}: Heap {vorher} -> {} KB, Pool frei {} KB, am Stück {} KB", e.name, heap_kb(pid), frei / KB, block / KB);
        assert!(gab && heap_kb(pid) + 1000 < vorher, "{} behält {vorher} KB", e.name);
        assert!(kern::beende(pid));
        let t = Instant::now();
        while kern::ende_von(pid).is_none() || !kern::sys::fenster_liste().is_empty() {
            assert!(t.elapsed() < Duration::from_secs(10), "{} endet nicht", e.name);
            std::thread::sleep(Duration::from_millis(20));
            kern::aufraeumen();
        }
    }
    let _ = std::fs::remove_dir_all(&wurzel);
}
