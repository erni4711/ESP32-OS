use kern::fenster::{self, BEWEGUNG};
use kern::grafik::Puffer;
use kern::sys;
use kern::{KernAlloc, ProgrammEintrag, thema};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

static GEZEICHNET: AtomicBool = AtomicBool::new(false);

fn panel() {
    sys::neuzeichnen(1);
    sys::fenster(50 << 16 | 299, 40 << 16 | 199, 0x33_000000, 0, Some("Native redraw"));
    sys::rechteck(100 << 16 | 30, 100 << 16 | 30, 0xF80000);
    sys::neuzeichnen(2);
    GEZEICHNET.store(true, SeqCst);
    loop {
        sys::warte_ereignis_max(10);
    }
}

static P: &[ProgrammEintrag] = &[ProgrammEintrag {
    name: "native-redraw", heap_kb: 256, bild_kb: 0, stapel_kb: 128, start: panel,
}];

#[test]
fn native_strips_reveal_completed_glass_window_without_input() {
    kern::init(&kern::PC, P);
    thema::STIL.store(thema::GLAS, SeqCst);
    BEWEGUNG.store(true, SeqCst);
    fenster::bildschirm(1280, 800);
    let mut strip = Puffer::neu(1280, 8, 0);
    let mut frame = vec![0u16; 1280 * 800];
    let mut render = |seeded| {
        sys::streifen_ausgeben(&mut strip, seeded, |y, p| {
            frame[y * 1280..(y + p.h) * 1280].copy_from_slice(&p.px);
            Ok::<(), ()>(())
        }).unwrap()
    };
    assert!(render(false));
    kern::starte_name("native-redraw").unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !GEZEICHNET.load(SeqCst) {
        assert!(Instant::now() < deadline, "window drawing did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(350) {
        render(true);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(!render(true), "finished animation must not force idle redraws");
    BEWEGUNG.store(false, SeqCst);
    let expected = sys::foto().2;
    assert!(
        frame.iter().map(|&pixel| kern::grafik::von565(pixel)).eq(expected),
        "completed Glass window remains invisible in native strips until another input"
    );
}
