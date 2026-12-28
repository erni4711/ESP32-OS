use kern::{KernAlloc, mass::{self, Mass}, native_scanout, sys};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

#[global_allocator]
static A: KernAlloc = KernAlloc;

struct Frame(Vec<u16>);

impl sys::DirektFoto for Frame {
    fn pixel(&self) -> &[u16] { &self.0 }
    fn flip(&self) -> bool { false }
}

struct Source;

fn color(x: usize, y: usize) -> u16 {
    if (x / 64 + y / 32).is_multiple_of(2) { 0xf800 } else { 0x001f }
}

fn frame() -> Box<dyn sys::DirektFoto> {
    Box::new(Frame((0..1280 * 800).map(|i| color(1279 - i / 800, i % 800)).collect()))
}

impl sys::DirektFotoQuelle for Source {
    fn aufnehmen(&self) -> Result<Box<dyn sys::DirektFoto>, String> {
        Ok(frame())
    }
}

struct Scanout(AtomicBool);

impl native_scanout::Provider for Scanout {
    fn query(&self) -> Result<native_scanout::Info, i32> { Err(-34) }
    fn command(&self, _: u32, _: u32, _: native_scanout::Lease) -> Result<native_scanout::Reply, i32> { Err(-34) }
    fn owns(&self, _: u32) -> bool { false }
    fn pointer(&self, _: u32, _: &mut kern::native::Event) -> Result<(), i32> { Err(-34) }
    fn process_end(&self, _: u32) {}
    fn snapshot(&self) -> Result<Option<(native_scanout::Info, Box<dyn sys::DirektFoto>)>, String> {
        Ok(self.0.load(Ordering::SeqCst).then(|| (
            native_scanout::Info { width: 1280, height: 800, ..Default::default() },
            frame(),
        )))
    }
}

fn check_capture(w: usize, h: usize, expected: impl Fn(usize, usize) -> u16) {
    let snapshot = desktop::bildschirmfoto::netz_aufnahme();
    kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, Ordering::SeqCst);
    let snapshot = snapshot.expect("native network screenshot capture failed");
    let mut png = Vec::new();
    desktop::bildschirmfoto::netz_png_ausgeben(&snapshot, |bytes| {
        png.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    let (_, images) = kolibri::dekoder::dekodieren(&png).expect("invalid network screenshot PNG");
    assert_eq!((images[0].w as usize, images[0].h as usize), (w, h));
    assert_eq!(images[0].px.len(), w * h);
    for (i, &pixel) in images[0].px.iter().enumerate() {
        assert_eq!(pixel & 0xff_ffff, kern::grafik::von565(expected(i % w, i / w)), "pixel {i}");
    }
}

#[test]
fn native_network_capture_handles_scaled_scanout_and_buffered_desktop() {
    kern::init(&kern::PC, &[]);
    mass::display_setzen(Mass::ZWEI);
    kern::fenster::bildschirm(640, 400);
    let scanout = Arc::new(Scanout(AtomicBool::new(true)));
    assert!(native_scanout::register(scanout.clone()).is_ok());
    check_capture(1280, 800, color);
    kern::grafik::TEST_SYSTEM_FREI.store(448 * 1024, Ordering::SeqCst);
    kern::grafik::TEST_SYSTEM_GESAMT.store(1536 * 1024, Ordering::SeqCst);
    check_capture(1280, 800, color);

    scanout.0.store(false, Ordering::SeqCst);
    for scale in [Mass::ZWEI, Mass::FUENF_VIERTEL] {
        mass::display_setzen(scale);
        kern::fenster::bildschirm(640, 402);
        kern::fenster::mit_welt(|world| world.hintergrund = 0x123456);
        let w = scale.kante(640) as usize;
        let h = scale.kante(402) as usize;
        check_capture(w, h, |_, _| kern::grafik::zu565(0x123456));
        kern::grafik::TEST_SYSTEM_FREI.store(448 * 1024, Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(1536 * 1024, Ordering::SeqCst);
        check_capture(w, h, |_, _| kern::grafik::zu565(0x123456));
    }

    mass::display_setzen(mass::gebaut().unwrap_or(Mass::EINS));
    kern::fenster::bildschirm(1280, 800);
    assert!(sys::direkt_fotoquelle_setzen(Arc::new(Source)).is_ok());
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|world| world.direkt_redraw_einschalten(0));
    });
    check_capture(1280, 800, color);
}
