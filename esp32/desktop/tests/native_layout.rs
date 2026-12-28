use kern::{KernAlloc, sys};
use konsole::Spiel;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn window_pixel(pid: u32, x: usize, y: usize) -> Option<u16> {
    kern::kern_abschnitt(|| {
        kern::fenster::mit_welt(|world| {
            let info = world.fenster_liste().into_iter().find(|f| f.pid == pid)?;
            let fenster = world.slots[info.slot].as_ref()?.fenster.as_ref()?;
            let puffer = fenster.buf.lock().unwrap_or_else(|e| e.into_inner());
            Some(puffer.px[y * puffer.w + x])
        })
    })
}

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
        ("einstellungen", "", None::<u32>),
        ("ersteinrichtung", "", None::<u32>),
        ("dateimanager", "", None::<u32>),
        ("bildbetrachter", "/missing/image.png", None::<u32>),
        ("pdfbetrachter", "/missing/document.pdf", None::<u32>),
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
                let appearance_step = kern::kern_abschnitt(|| {
                    kern::fenster::mit_welt(|welt| {
                        welt.fenster_liste()
                            .into_iter()
                            .find(|f| f.pid == pid)
                            .and_then(|f| welt.slots[f.slot].as_ref()?.fenster.as_ref())
                            .is_some_and(|f| {
                                f.knoepfe.iter().any(|b| {
                                    !b.system && (desktop::ersteinrichtung::STIL..desktop::ersteinrichtung::STIL + 3).contains(&b.id)
                                })
                            })
                    })
                });
                if appearance_step {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(8), "setup did not show appearance step");
                std::thread::sleep(Duration::from_millis(10));
            }
            let next = kern::kern_abschnitt(|| {
                kern::fenster::mit_welt(|welt| {
                    let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                    let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                    let b = f.knoepfe.iter().find(|b| !b.system && b.id == desktop::ersteinrichtung::WEITER)?;
                    Some((f.x + b.x + b.w / 2, f.y + b.y + b.h / 2))
                })
            })
            .expect("appearance step has no Next button");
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
        let cleanup = Instant::now();
        while kern::liste().iter().any(|process| process.pid == pid) {
            assert!(cleanup.elapsed() < Duration::from_secs(8), "{name}: process did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    let pid = kern::starte_name("@icon").unwrap();
    let start = Instant::now();
    loop {
        let painted = kern::kern_abschnitt(|| {
            kern::fenster::mit_welt(|welt| {
                let info = welt.fenster_liste().into_iter().find(|f| f.pid == pid)?;
                let f = welt.slots[info.slot].as_ref()?.fenster.as_ref()?;
                let puffer = f.buf.lock().unwrap_or_else(|e| e.into_inner());
                Some((f.w, f.h, puffer.px[799 * puffer.w + 1279], f.knoepfe.len()))
            })
        });
        if let Some((1280, 800, pixel, buttons)) = painted {
            if pixel != 0 && buttons > 0 {
                break;
            }
        }
        if let Some(end) = kern::prozess::ende_von(pid) {
            panic!("@icon exited before painting: {end:?}, allocation: {:?}", kern::letzte_volle_belegung());
        }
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
        let pixel = window_pixel(pid, 1279, 400);
        if pixel == Some(0xf800) {
            break;
        }
        assert!(kern::liste().iter().any(|p| p.pid == pid && !p.endet), "@icon exited loading legacy wallpaper");
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not render legacy wallpaper");
        std::thread::sleep(Duration::from_millis(10));
    }
    let image = kolibri::dekoder::Rgba { w: 2, h: 2, px: vec![0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF], delay: 0 };
    assert!(desktop::konfig::hintergrund_vorbereiten(&image, 1280, 800));
    let jpeg = desktop::konfig::hintergrund_jpeg().unwrap();
    let decoded = kolibri::dekoder::verkleinert(
        |ab, p| {
            let bytes = jpeg.get(ab as usize..).unwrap_or(&[]);
            let n = bytes.len().min(p.len());
            p[..n].copy_from_slice(&bytes[..n]);
            n
        },
        320 * 200,
        2 << 20,
    )
    .unwrap()
    .bild;
    let expected = desktop::shell::fuellend565(&decoded, 1280, 800);
    assert!(desktop::konfig::hintergrund_setzen(desktop::konfig::Hintergrund::Bild("/missing/original.png".into())));
    let start = Instant::now();
    loop {
        let pixel = window_pixel(pid, 1279, 799);
        if pixel == Some(expected[799 * 1280 + 1279]) {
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
            let puffer = f.buf.lock().unwrap_or_else(|e| e.into_inner());
            for y in [0, 63, 64, 127, 128, 399, 799] {
                let i = y * 1280 + 1279;
                assert_eq!(puffer.px[i], expected[i], "wallpaper at row {y}");
            }
        });
    });
    assert!(kern::beende(pid));
    let start = Instant::now();
    while sys::fenster_liste().iter().any(|f| f.pid == pid) {
        assert!(start.elapsed() < Duration::from_secs(8), "@icon did not stop");
        std::thread::sleep(Duration::from_millis(10));
    }
    let jpeg = desktop::konfig::hintergrund_jpeg().expect("native wallpaper JPEG should remain usable at the old resolution");
    let resized = kolibri::dekoder::verkleinert(
        |ab, p| {
            let bytes = jpeg.get(ab as usize..).unwrap_or(&[]);
            let n = bytes.len().min(p.len());
            p[..n].copy_from_slice(&bytes[..n]);
            n
        },
        320 * 200,
        2 << 20,
    )
    .unwrap()
    .bild;
    let expected = desktop::shell::fuellend565(&resized, 640, 360);
    let expected_pixel = expected[20 * 640 + 600];
    kern::fenster::bildschirm(640, 360);
    let legacy_icon = kern::starte_name("@icon").unwrap();
    let start = Instant::now();
    loop {
        let pixel = window_pixel(legacy_icon, 600, 20);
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
    for name in ["wallpaper.rgb", "esp32os.ini", "esp32os.ini.bak"] {
        let path = root.join("settings").join(name);
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }
    std::fs::remove_dir(root.join("settings")).unwrap();
    std::fs::remove_dir(root).unwrap();
}
