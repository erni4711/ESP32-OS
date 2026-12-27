use esp32os_app::App;
use kern::{Ende, KernAlloc, ProgrammEintrag, native, ton};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;
static PHASE: AtomicU32 = AtomicU32::new(0);

fn wait_phase(phase: u32) {
    let start = Instant::now();
    while PHASE.load(Ordering::SeqCst) < phase {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn music() {
    ton::uebernehmen();
    assert!(ton::meiner());
    assert_eq!(ton::schreiben(&[ton::frame(1000, 1000); 1024]), 1024);
    PHASE.store(1, Ordering::SeqCst);
    wait_phase(3);
    assert_eq!(ton::belegt(), 0);
    assert_eq!(ton::schreiben(&[ton::frame(2000, 2000)]), 1);
    ton::freigeben();
}

fn touch() {
    wait_phase(1);
    assert!(!ton::meiner());
    let app = unsafe { App::from_raw(core::ptr::addr_of!(native::API).cast()).unwrap() };
    app.audio().unwrap().switch_click().unwrap();
    app.audio().unwrap().knock().unwrap();
    app.audio().unwrap().click().unwrap();
    assert!(!ton::meiner());
    PHASE.store(2, Ordering::SeqCst);
    wait_phase(3);
}

static PROGRAMS: &[ProgrammEintrag] = &[
    ProgrammEintrag { name: "audio-music", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: music },
    ProgrammEintrag { name: "audio-touch", heap_kb: 128, bild_kb: 0, stapel_kb: 64, start: touch },
];

#[test]
fn click_mixes_over_music_without_taking_or_clearing_its_stream() {
    kern::init(&kern::PC, PROGRAMS);
    ton::klick_lautstaerke(10);
    let music = kern::starte_name("audio-music").unwrap();
    wait_phase(1);
    let touch = kern::starte_name("audio-touch").unwrap();
    wait_phase(2);
    assert_eq!(ton::belegt(), 1024);
    let mut output = [0i16; 2048];
    assert_eq!(ton::dazumischen(&mut output), 1024);
    assert_eq!(&output[..2], &[10_000, 10_000]);
    assert!(output[1920..].iter().all(|sample| *sample == 1000));
    PHASE.store(3, Ordering::SeqCst);
    let start = Instant::now();
    loop {
        kern::aufraeumen();
        if let (Some(music), Some(touch)) = (kern::ende_von(music), kern::ende_von(touch)) {
            assert_eq!(music, Ende::Normal);
            assert_eq!(touch, Ende::Normal);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(2));
    }
    ton::klick();
    let mut partial = [0i16; 64];
    ton::dazumischen(&mut partial);
    ton::klick();
    let mut restarted = [0i16; 2048];
    ton::dazumischen(&mut restarted);
    assert_eq!(&restarted[..2], &[9000, 9000]);
    assert!(restarted[1920..].iter().all(|sample| *sample == 0));
    ton::schalter_klick();
    let mut mechanical = [0i16; 2048];
    ton::dazumischen(&mut mechanical);
    assert_ne!(mechanical, restarted);
    assert!(mechanical[..320].iter().any(|sample| *sample != 0));
    assert!(mechanical[320..440].iter().all(|sample| *sample == 0));
    assert!(mechanical[440..1240].iter().any(|sample| *sample != 0));
    assert!(mechanical[1240..].iter().all(|sample| *sample == 0));
    assert!(mechanical.chunks_exact(2).all(|frame| frame[0] == frame[1]));
    ton::klopfen();
    let mut knock = [0i16; 2048];
    ton::dazumischen(&mut knock);
    assert_ne!(knock, restarted);
    assert_ne!(knock, mechanical);
    assert!(knock[..1280].iter().any(|sample| *sample != 0));
    assert!(knock[1280..].iter().all(|sample| *sample == 0));
    assert!(knock.chunks_exact(2).all(|frame| frame[0] == frame[1]));
    ton::klick_lautstaerke(0);
    ton::klick();
    let mut silent = [0i16; 64];
    ton::dazumischen(&mut silent);
    assert!(silent.iter().all(|sample| *sample == 0));
    ton::schalter_klick();
    ton::dazumischen(&mut silent);
    assert!(silent.iter().all(|sample| *sample == 0));
    ton::klopfen();
    ton::dazumischen(&mut silent);
    assert!(silent.iter().all(|sample| *sample == 0));
}
