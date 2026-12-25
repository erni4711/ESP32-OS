use kern::{KernAlloc, sys};
use konsole::Spiel;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

#[test]
fn fullscreen_apps_use_native_screen_space() {
    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());
    kern::fenster::bildschirm(640, 360);
    assert_eq!(desktop::ersteinrichtung::weiter_lage(), (462, 207, 160, 44));
    kern::fenster::bildschirm(1280, 800);

    let (x, y, w, h) = desktop::ersteinrichtung::weiter_lage();
    assert_eq!((x, y, w, h), (1102, 647, 160, 44));

    for (name, args, side_button) in [
        ("einstellungen", "", None),
        ("ersteinrichtung", "", None),
        ("dateimanager", "", None),
        ("bildbetrachter", "/missing/image.png", Some(2)),
        ("pdfbetrachter", "/missing/document.pdf", Some(2)),
    ] {
        let entry = desktop::PROGRAMME.iter().find(|p| p.name == name).unwrap();
        let pid = kern::prozess::starte_mit(entry, args).unwrap();
        let start = Instant::now();
        loop {
            let groesse = kern::kern_abschnitt(|| {
                kern::fenster::mit_welt(|welt| {
                    let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                    let fenster = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                    let knopf = side_button.and_then(|id| fenster.knoepfe.iter().find(|k| !k.system && k.id == id).map(|k| k.x));
                    Some((fenster.w, fenster.h, knopf))
                })
            });
            if let Some((w, h, knopf)) = groesse {
                if side_button.is_some() && knopf.is_none() {
                    assert!(start.elapsed() < Duration::from_secs(8), "{name}: no sidebar button");
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                assert_eq!((w, h), (1280, 800 - desktop::shell::LEISTE_H), "{name}");
                if let Some(x) = knopf {
                    assert!(x > 1180, "{name}: sidebar button at {x}");
                }
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8), "{name}: no window: {:?}", sys::fenster_liste());
            std::thread::sleep(Duration::from_millis(10));
        }
        if name == "ersteinrichtung" {
            let start = Instant::now();
            let next = loop {
                let point = kern::kern_abschnitt(|| {
                    kern::fenster::mit_welt(|welt| {
                        let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                        let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                        let b = f.knoepfe.iter().find(|b| !b.system && b.id == desktop::ersteinrichtung::WEITER)?;
                        Some((f.x + b.x + b.w / 2, f.y + b.y + b.h / 2))
                    })
                });
                if let Some(point) = point {
                    break point;
                }
                assert!(start.elapsed() < Duration::from_secs(8), "setup Next button did not appear");
                std::thread::sleep(Duration::from_millis(10));
            };
            assert!(next.0 > 1100 && next.1 > 680, "Next button at {next:?}");
            sys::eingabe::maus(next.0, next.1, 1);
            std::thread::sleep(Duration::from_millis(50));
            sys::eingabe::maus(next.0, next.1, 0);
            let start = Instant::now();
            loop {
                let keyboard_step = kern::kern_abschnitt(|| {
                    kern::fenster::mit_welt(|welt| {
                        welt.fenster_liste().into_iter().find(|f| f.pid == pid)
                            .and_then(|f| welt.slots[f.slot].as_ref()?.fenster.as_ref())
                            .is_some_and(|f| f.knoepfe.iter().any(|b| !b.system && b.id == desktop::ersteinrichtung::LAYOUT))
                    })
                });
                if keyboard_step {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(8), "setup did not advance");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(kern::beende(pid));
    }

    let pid = kern::starte_name("@icon").unwrap();
    let start = Instant::now();
    loop {
        let painted = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|welt| {
                let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                Some((f.w, f.h, f.buf.px[799 * 1280 + 1279], f.knoepfe.len()))
            })
        });
        if let Some((1280, 800, pixel, buttons)) = painted {
            if pixel != 0 && buttons > 0 {
                break;
            }
        }
        assert!(kern::liste().iter().any(|p| p.pid == pid && !p.endet), "@icon exited before painting");
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not paint the full screen");
        std::thread::sleep(Duration::from_millis(10));
    }

    {
        let mut desktop = desktop::Desktop::neu(|| 0);
        let mut frame = pudding_core::app::FrameData::new();
        let perf = pudding_core::app::Perf::default();
        kern::grafik::TEST_SYSTEM_FREI.store(1280 * 800 * 2 - 1, std::sync::atomic::Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(8 * 1024 * 1024, std::sync::atomic::Ordering::SeqCst);
        desktop.bild(&mut frame, &perf);
        kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
        kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
        assert!(desktop.unveraendert(), "no frame should be submitted when the compositor cannot allocate");
        desktop.bild(&mut frame, &perf);
        assert!(!desktop.unveraendert(), "desktop should recover after memory becomes available");
        if desktop::NATIV_LCD_X_TEST {
            use pudding_core::render::{Scratch, Target};
            assert_eq!(desktop.render_size(), (1280, 800));
            assert_eq!(desktop.touch_raster(), (1280, 800));
            let mut pixels = vec![0; 1280 * 800];
            let mut depth = vec![0; 1280 * 800];
            frame.render_band(&mut Scratch::default(), &mut Target::new(&mut pixels, &mut depth, 1280, 800));
            let mut snapshot = kern::grafik::Puffer::neu(1280, 800, 0);
            assert!(sys::foto_in(&mut snapshot));
            assert_eq!(pixels, snapshot.px, "native desktop frame differs from the compositor");
            let mut streifen = kern::grafik::Puffer::neu(1280, 8, 0);
            for flip in [false, true] {
                assert!(sys::foto_in(&mut snapshot));
                let layout = pudding_core::present::Layout::new(1280, 800, 800, 1280, flip);
                let mut panel = vec![0u16; 1280 * 800];
                kern::kern_abschnitt(|| kern::fenster::mit_welt(|w| w.alles()));
                kern::grafik::TEST_SYSTEM_FREI.store(2016 * 1024, std::sync::atomic::Ordering::SeqCst);
                kern::grafik::TEST_SYSTEM_GESAMT.store(2874 * 1024, std::sync::atomic::Ordering::SeqCst);
                let start = Instant::now();
                loop {
                    let gezeichnet = sys::streifen_ausgeben(&mut streifen, false, |y, p| {
                        // SAFETY: panel has exactly the dimensions of layout.
                        unsafe { pudding_core::present::drehen_skaliert(&p.px, p.h, panel.as_mut_ptr(), y, &layout) };
                        Ok::<(), ()>(())
                    }).unwrap();
                    if gezeichnet {
                        break;
                    }
                    assert!(start.elapsed() < Duration::from_secs(8), "strip rendering did not start");
                    std::thread::sleep(Duration::from_millis(10));
                }
                kern::grafik::TEST_SYSTEM_FREI.store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
                kern::grafik::TEST_SYSTEM_GESAMT.store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
                for y in 0..800 {
                    for x in 0..1280 {
                        let (px, py) = if flip { (799 - y, x) } else { (y, 1279 - x) };
                        assert_eq!(panel[py * 800 + px], snapshot.px[y * 1280 + x], "panel pixel ({x}, {y}), flip {flip}");
                    }
                }
                let mut back = panel.clone();
                for (x, y, color) in [(7, 9, 0xf800), (1260, 799, 0x07e0), (31, 401, 0x001f)] {
                    kern::fenster::mit_welt(|world| {
                        let slot = world.fenster_liste().into_iter().find(|f| f.pid == pid).unwrap().slot;
                        let f = world.slots[slot].as_mut().unwrap().fenster.as_mut().unwrap();
                        f.buf.px[y * 1280 + x] = color;
                        world.markiere(kern::grafik::Clip {
                            x0: x as i32, y0: y as i32, x1: x as i32 + 1, y1: y as i32 + 1,
                        });
                    });
                    let mut strips = 0;
                    assert!(sys::streifen_ausgeben(&mut streifen, true, |row, p| {
                        strips += 1;
                        // SAFETY: back retains the complete prior physical frame.
                        unsafe { pudding_core::present::drehen_skaliert(&p.px, p.h, back.as_mut_ptr(), row, &layout) };
                        Ok::<(), ()>(())
                    }).unwrap());
                    assert_eq!(strips, 1, "one changed pixel must rotate only one 8-row strip");
                    assert!(sys::foto_in(&mut snapshot));
                    for y in 0..800 {
                        for x in 0..1280 {
                            let (px, py) = if flip { (799 - y, x) } else { (y, 1279 - x) };
                            assert_eq!(back[py * 800 + px], snapshot.px[y * 1280 + x],
                                "seeded partial pixel ({x}, {y}), flip {flip}");
                        }
                    }
                    std::mem::swap(&mut panel, &mut back);
                    back.copy_from_slice(&panel);
                }
            }
        }
    }

    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("esp32os-native-{}-{unique}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    println!("test directory: {}", root.display());
    kern::datei::einhaengen("/sys", &root);
    std::fs::create_dir(root.join("settings")).unwrap();
    let wallpaper = root.join("settings").join("wallpaper.rgb");
    let mut legacy = Vec::new();
    legacy.extend_from_slice(&320u32.to_le_bytes());
    legacy.extend_from_slice(&180u32.to_le_bytes());
    for _ in 0..180 {
        for x in 0..320 {
            let pixel = if x < 20 || x >= 300 { 0xf800u16 } else { 0x001fu16 };
            legacy.extend_from_slice(&pixel.to_le_bytes());
        }
    }
    std::fs::write(&wallpaper, &legacy).unwrap();
    let unchanged = desktop::konfig::hintergrund_lesen(640, 360).unwrap();
    assert_eq!(unchanged.px[180 * 640], 0xf800);
    assert_eq!(unchanged.px[180 * 640 + 320], 0x001f);
    drop(unchanged);
    let migrated = desktop::konfig::hintergrund_lesen(1280, 800).unwrap_or_else(|| panic!("legacy wallpaper should remain usable: {}", root.display()));
    for (x, expected) in [(0, 0xf800), (30, 0x001f), (1249, 0x001f), (1279, 0xf800)] {
        assert_eq!(migrated.px[400 * 1280 + x], expected, "cropped wallpaper at x={x}");
    }
    assert_eq!(std::fs::read(&wallpaper).unwrap(), legacy, "loading must not overwrite the original wallpaper");
    drop(migrated);
    assert!(desktop::konfig::hintergrund_setzen(desktop::konfig::Hintergrund::Bild("/missing/legacy.png".into())));
    let start = Instant::now();
    loop {
        let pixel = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|welt| {
                let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                Some(welt.slots[info.slot].as_ref()?.fenster.as_ref()?.buf.px[400 * 1280 + 1279])
            })
        });
        if pixel == Some(0xf800) {
            break;
        }
        assert!(kern::liste().iter().any(|p| p.pid == pid && !p.endet), "@icon exited loading legacy wallpaper");
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not render legacy wallpaper");
        std::thread::sleep(Duration::from_millis(10));
    }
    let image = kolibri::dekoder::Rgba { w: 2, h: 2, px: vec![0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF], delay: 0 };
    assert!(desktop::konfig::hintergrund_vorbereiten(&image, 1280, 800));
    let expected = desktop::konfig::hintergrund_lesen(1280, 800).unwrap();
    assert!(desktop::konfig::hintergrund_setzen(desktop::konfig::Hintergrund::Bild("/missing/original.png".into())));
    let start = Instant::now();
    loop {
        let pixel = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|welt| {
                let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                Some(f.buf.px[799 * 1280 + 1279])
            })
        });
        if pixel == Some(expected.px[799 * 1280 + 1279]) {
            break;
        }
        assert!(kern::liste().iter().any(|p| p.pid == pid && !p.endet), "@icon exited loading native wallpaper");
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not render native wallpaper");
        std::thread::sleep(Duration::from_millis(10));
    }
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|welt| {
            let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid).unwrap();
            let f = welt.slots[info.slot].as_ref().unwrap().fenster.as_ref().unwrap();
            for y in [0, 63, 64, 127, 128, 399, 799] {
                let i = y * 1280 + 1279;
                assert_eq!(f.buf.px[i], expected.px[i], "wallpaper at row {y}");
            }
        });
    });
    assert!(kern::beende(pid));
    let start = Instant::now();
    while sys::fenster_liste().iter().any(|f| f.pid == pid) {
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not stop");
        std::thread::sleep(Duration::from_millis(10));
    }
    let resized = desktop::konfig::hintergrund_lesen(640, 360).expect("native wallpaper should remain usable at the old resolution");
    let expected_pixel = resized.px[20 * 640 + 600];
    assert_eq!(expected_pixel, 0x07e0);
    drop(resized);
    kern::fenster::bildschirm(640, 360);
    let legacy_icon = kern::starte_name("@icon").unwrap();
    let start = Instant::now();
    loop {
        let pixel = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|welt| {
                let info = welt.fenster_liste().into_iter().find(|f| f.pid == legacy_icon)?;
                let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                (f.w == 640 && f.h == 360).then(|| f.buf.px[20 * 640 + 600])
            })
        });
        if pixel == Some(expected_pixel) {
            break;
        }
        assert!(kern::liste().iter().any(|p| p.pid == legacy_icon && !p.endet), "@icon exited loading native wallpaper at the old resolution");
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not render native wallpaper at the old resolution");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(kern::beende(legacy_icon));
    let start = Instant::now();
    while sys::fenster_liste().iter().any(|f| f.pid == legacy_icon) {
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not stop");
        std::thread::sleep(Duration::from_millis(10));
    }
    for bad in [vec![0; 8], vec![0xff; 8], vec![1, 0, 0, 0, 1, 0, 0, 0]] {
        std::fs::write(&wallpaper, bad).unwrap();
        assert!(desktop::konfig::hintergrund_lesen(1280, 800).is_none(), "invalid wallpaper must be rejected");
    }
    std::fs::remove_file(root.join("settings").join("wallpaper.rgb")).unwrap();
    std::fs::remove_file(root.join("settings").join("esp32os.ini")).unwrap();
    std::fs::remove_file(root.join("settings").join("esp32os.ini.bak")).unwrap();
    std::fs::remove_dir(root.join("settings")).unwrap();
    std::fs::remove_dir(root).unwrap();
}
