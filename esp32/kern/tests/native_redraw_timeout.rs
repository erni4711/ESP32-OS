use core::ffi::c_void;
use kern::{KernAlloc, ProgrammEintrag, fenster, native, sys};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicU32 = AtomicU32::new(0);

fn wait_phase(value: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while PHASE.load(Ordering::SeqCst) != value {
        assert!(Instant::now() < deadline, "timed out waiting for phase {value}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn app() {
    sys::fenster(7, 5, 0x01000000, 0, Some("redraw timeout"));
    let mut table: *const c_void = core::ptr::null();
    unsafe {
        assert_eq!((native::API.get_interface)(native::CAP_SINGLE_FRAMEBUFFER, 1, &mut table), native::UNSUPPORTED);
        assert!(table.is_null(), "retired framebuffer capability must not expose an interface");
        assert_eq!((native::API.get_interface)(native::CAP_PARTIAL_REDRAW, 2, &mut table), 0);
        let api = &*table.cast::<native::PartialRedrawInterfaceV2>();
        assert_eq!((api.set_timeout_ms)(99), native::INVALID_APP);
        assert_eq!((api.set_timeout_ms)(60_001), native::INVALID_APP);
        assert_eq!((api.set_timeout_ms)(100), 0);
        assert_eq!((api.set_timeout_ms)(60_000), 0);
        assert_eq!((native::API.redraw)(1), 0);
        PHASE.store(1, Ordering::SeqCst);
        wait_phase(2);
        assert_eq!((native::API.redraw)(0), 0);
        assert_eq!((api.set_timeout_ms)(0), 0);
        assert_eq!((native::API.redraw)(1), 0);
        PHASE.store(3, Ordering::SeqCst);
        wait_phase(4);
        assert_eq!((native::API.redraw)(0), 0);
        assert_eq!((api.set_timeout_ms)(60_000), 0);
        let mut process_table: *const c_void = core::ptr::null();
        assert_eq!((native::API.get_interface)(native::CAP_PROCESS, 2, &mut process_table), 0);
        let process = &*process_table.cast::<native::ProcessInterfaceV2>();
        assert_eq!((process.close_window)(), 0);
        sys::fenster(7, 5, 0x01000000, 0, Some("new window"));
        assert_eq!((native::API.redraw)(1), 0);
        PHASE.store(5, Ordering::SeqCst);
        wait_phase(6);
        assert_eq!((native::API.redraw)(0), 0);
        assert_eq!((api.set_timeout_ms)(500), 0);
        assert_eq!((native::API.redraw)(1), 0);
        PHASE.store(7, Ordering::SeqCst);
        wait_phase(8);
        assert_eq!((native::API.redraw)(0), 0);
        PHASE.store(9, Ordering::SeqCst);
    }
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "redraw-timeout", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: app },
];

#[test]
fn extended_redraw_holds_the_direct_frame_and_default_is_restored() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::BEWEGUNG.store(false, Ordering::SeqCst);
    fenster::bildschirm(8, 6);
    fenster::mit_welt(|world| world.direkt_redraw_einschalten(0));
    let mut pixels = vec![0u16; 48];
    let mut pid = None;
    fenster::mit_direkt_ziel(&mut pixels, false, |session| {
        pid = Some(kern::starte_name("redraw-timeout").unwrap());
        wait_phase(1);
        let now = kern::zeit::nanos();
        fenster::mit_welt(|world| {
            assert!(!world.in_arbeit(now + 200_000_000).is_empty());
            assert!(world.in_arbeit(now + 60_001_000_000).is_empty());
        });
        assert!(matches!(session.abschliessen(now + 200_000_000, true).unwrap(), fenster::DirektAbschluss::Warten(_)));
        assert!(matches!(session.abschliessen(now + 60_001_000_000, true).unwrap(), fenster::DirektAbschluss::Fertig { .. }));
    }).unwrap();
    let default_ns = fenster::NEUZEICHNEN_HALTEN_NS;
    assert_eq!(default_ns, 400_000_000);
    // Explicit reset and reopening the window must both restore the default.
    for (resume, ready) in [(2, 3), (4, 5)] {
        let target_start_lower_bound = kern::zeit::nanos();
        fenster::mit_direkt_ziel(&mut pixels, false, |session| {
            let target_start_upper_bound = kern::zeit::nanos();
            PHASE.store(resume, Ordering::SeqCst);
            wait_phase(ready);
            let started = fenster::mit_welt(|world| {
                world.slots.iter().flatten().find(|f| Some(f.pid) == pid).unwrap().neuzeichnen_seit.unwrap()
            });
            fenster::mit_welt(|world| {
                assert!(!world.in_arbeit(started + default_ns - 1).is_empty());
                assert!(world.in_arbeit(started + default_ns).is_empty());
            });
            assert!(matches!(session.abschliessen(target_start_lower_bound + default_ns - 1, true).unwrap(), fenster::DirektAbschluss::Warten(_)));
            assert!(matches!(session.abschliessen(target_start_upper_bound + default_ns, true).unwrap(), fenster::DirektAbschluss::Fertig { .. }));
        }).unwrap();
    }
    let target_start_lower_bound = kern::zeit::nanos();
    fenster::mit_direkt_ziel(&mut pixels, false, |session| {
        let target_start_upper_bound = kern::zeit::nanos();
        PHASE.store(6, Ordering::SeqCst);
        wait_phase(7);
        let started = fenster::mit_welt(|world| {
            world.slots.iter().flatten().find(|f| Some(f.pid) == pid).unwrap().neuzeichnen_seit.unwrap()
        });
        fenster::mit_welt(|world| {
            assert!(!world.in_arbeit(started + 499_999_999).is_empty());
            assert!(world.in_arbeit(started + 500_000_000).is_empty());
        });
        assert!(matches!(session.abschliessen(target_start_lower_bound + 499_999_999, true).unwrap(), fenster::DirektAbschluss::Warten(_)));
        assert!(matches!(session.abschliessen(target_start_upper_bound + 500_000_000, true).unwrap(), fenster::DirektAbschluss::Fertig { .. }));
    }).unwrap();
    PHASE.store(8, Ordering::SeqCst);
    wait_phase(9);
    kern::beende(pid.unwrap());
}
