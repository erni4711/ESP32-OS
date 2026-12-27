use kern::{KernAlloc, ProgrammEintrag, fenster, sys};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicU32 = AtomicU32::new(0);
static WORLD_READ: AtomicBool = AtomicBool::new(false);

fn wait_phase(phase: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while PHASE.load(Ordering::Acquire) != phase {
        assert!(Instant::now() < deadline, "timed out waiting for phase {phase}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn app() {
    sys::fenster(7, 5, 0x01000000, 0, Some("double framebuffer"));
    sys::rechteck(8, 6, 0x00ff00);
    PHASE.store(1, Ordering::Release);
    wait_phase(2);
    PHASE.store(3, Ordering::Release);
    sys::rechteck((2 << 16) | 3, (1 << 16) | 2, 0x0000ff);
    PHASE.store(4, Ordering::Release);
    wait_phase(5);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "double-frame-test", heap_kb: 64, bild_kb: 0, stapel_kb: 64, start: app },
];

#[test]
fn swap_and_seed_excludes_kernel_users_and_resumes_drawing_only_on_the_new_backbuffer() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::bildschirm(8, 6);
    fenster::mit_welt(|world| world.direkt_redraw_einschalten(0));
    let mut front = vec![0u16; 48];
    let mut back = vec![0u16; 48];
    let pid = fenster::mit_direkt_ziel(&mut back, false, |_| {
        assert_eq!(fenster::mit_direkt_wechsel::<()>(|| panic!("must not switch an exposed draw target")),
            Err(fenster::DirektZielFehler::BereitsBelegt));
        let pid = kern::starte_name("double-frame-test").unwrap();
        wait_phase(1);
        pid
    }).unwrap();
    let (attempt_tx, attempt_rx) = mpsc::channel();
    let reader = fenster::mit_direkt_wechsel(|| {
        std::mem::swap(&mut front, &mut back);
        PHASE.store(2, Ordering::Release);
        wait_phase(3);
        let reader = std::thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            fenster::mit_welt(|_| WORLD_READ.store(true, Ordering::Release));
        });
        attempt_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(!WORLD_READ.load(Ordering::Acquire), "kernel framebuffer users must pause during handoff");
        assert_eq!(PHASE.load(Ordering::Acquire), 3);
        back.copy_from_slice(&front);
        reader
    }).unwrap();
    reader.join().unwrap();
    assert!(WORLD_READ.load(Ordering::Acquire));
    assert_eq!(PHASE.load(Ordering::Acquire), 3, "no drawing until the seeded buffer is published");
    fenster::mit_direkt_ziel(&mut back, false, |_| wait_phase(4)).unwrap();
    assert!(front.iter().all(|&pixel| pixel == 0x07e0), "scanout must stay untouched");
    for y in 0..6 {
        for x in 0..8 {
            assert_eq!(back[(7 - x) * 6 + y],
                if (2..5).contains(&x) && (1..3).contains(&y) { 0x001f } else { 0x07e0 });
        }
    }
    PHASE.store(5, Ordering::Release);
    kern::beende(pid);
}
