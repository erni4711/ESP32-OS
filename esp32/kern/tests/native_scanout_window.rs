use kern::{KernAlloc, ProgrammEintrag, fenster, native_scanout as scanout, sys};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static READY: AtomicBool = AtomicBool::new(false);
static FINISH: AtomicBool = AtomicBool::new(false);

struct MetadataOwner;

impl scanout::Provider for MetadataOwner {
    fn query(&self) -> Result<scanout::Info, i32> { Err(-34) }
    fn command(&self, _: u32, _: u32, _: scanout::Lease) -> Result<scanout::Reply, i32> { Err(-34) }
    fn owns(&self, pid: u32) -> bool { pid != 0 }
    fn pointer(&self, _: u32, _: &mut kern::native::Event) -> Result<(), i32> { Err(-34) }
    fn process_end(&self, _: u32) {}
    fn snapshot(&self) -> Result<Option<(scanout::Info, Box<dyn sys::DirektFoto>)>, String> { Ok(None) }
}

fn metadata_window() {
    sys::fenster(7, 5, 0x01000000, 0, Some("native metadata"));
    fenster::mit_welt(|world| {
        let slot = world.slot_von(kern::eigene_tid().unwrap()).unwrap();
        let window = world.slots[slot].as_ref().unwrap().fenster.as_ref().unwrap();
        assert_eq!((window.w, window.h), (8, 6));
        let retained = window.bild();
        assert_eq!((retained.w, retained.h, retained.px.len()), (0, 0, 0));
    });
    READY.store(true, Ordering::SeqCst);
    while !FINISH.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(1)); }
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "metadata-test", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: metadata_window },
];

#[test]
fn exclusive_owner_retains_window_metadata_without_a_pixel_surface() {
    kern::init(&kern::PC, PROGRAMS);
    fenster::bildschirm(8, 6);
    assert!(scanout::register(Arc::new(MetadataOwner)).is_ok());
    let pid = kern::starte_name("metadata-test").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !READY.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "metadata window did not initialize");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(fenster::mit_welt(|world| world.fenster_liste().iter()
        .any(|window| window.pid == pid && window.titel == "native metadata")));
    FINISH.store(true, Ordering::SeqCst);
    kern::beende(pid);
}
