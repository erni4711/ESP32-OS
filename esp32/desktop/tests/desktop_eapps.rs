use kern::{KernAlloc, datei, sys};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

fn wait_for(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(8), "timed out waiting for desktop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn has_shortcut(pid: u32) -> bool {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| {
        world.fenster_liste().iter().filter(|info| info.pid == pid).any(|info| {
            world.slots[info.slot].as_ref().and_then(|slot| slot.fenster.as_ref())
                .is_some_and(|window| window.knoepfe.iter().any(|button| button.id == 10))
        })
    }))
}

#[cfg(feature = "experimental-hati-eapps")]
fn shortcut_count(pid: u32) -> usize {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| {
        world.fenster_liste().iter().filter(|info| info.pid == pid).filter_map(|info| {
            world.slots[info.slot].as_ref().and_then(|slot| slot.fenster.as_ref())
        }).map(|window| window.knoepfe.iter().filter(|button| button.id >= 10).count()).sum()
    }))
}

fn icon_pixels(pid: u32) -> Vec<u16> {
    kern::kern_abschnitt(|| kern::fenster::mit_welt(|world| {
        let info = world.fenster_liste().into_iter().find(|info| info.pid == pid).unwrap();
        let window = world.slots[info.slot].as_ref().unwrap().fenster.as_ref().unwrap();
        let puffer = window.buf.lock().unwrap_or_else(|e| e.into_inner());
        let (pixels, width) = (&puffer.px, puffer.w);
        (12..60).flat_map(|y| (38..86).map(move |x| pixels[y * width + x])).collect()
    }))
}

fn desktop_image(title: &[u8]) -> Vec<u8> {
    let icon = include_bytes!("../daten/hati-icon.png");
    let mut image = b"\x7fELF invalid test executable".to_vec();
    image.extend_from_slice(&(title.len() as u16).to_le_bytes());
    image.extend_from_slice(title);
    image.extend_from_slice(icon);
    image.extend_from_slice(b"EAPPDESK");
    image.extend_from_slice(&1u32.to_le_bytes());
    image.extend_from_slice(&((2 + title.len() + icon.len()) as u32).to_le_bytes());
    image
}

#[test]
fn desktop_refresh_adds_launches_and_removes_opted_in_shortcuts() {
    let root = std::env::temp_dir().join(format!("esp32os-desktop-eapps-{}", std::process::id()));
    assert!(!root.exists());
    let internal = root.join("internal").join("apps");
    std::fs::create_dir_all(&internal).unwrap();
    kern::init(&kern::PC, desktop::PROGRAMME);
    datei::einhaengen("/sys", root.join("internal"));
    kern::fenster::bildschirm(640, 360);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    desktop::shell::anwendungen_setzen(&[]);
    let desktop = kern::starte_name("@icon").unwrap();
    wait_for(|| kern::sys::fenster_liste().iter().any(|window| window.pid == desktop));
    assert!(!has_shortcut(desktop));
    std::thread::sleep(Duration::from_millis(100));
    let before = icon_pixels(desktop);

    std::fs::write(internal.join("example.eapp"), desktop_image(b"Example")).unwrap();
    let launcher = kern::starte_name("apps").unwrap();
    wait_for(|| has_shortcut(desktop));
    assert_ne!(before, icon_pixels(desktop), "custom icon pixels appear on the desktop");
    kern::beende(launcher);
    wait_for(|| { kern::aufraeumen(); kern::ende_von(launcher).is_some() });

    sys::eingabe::maus(60, 40, 1);
    sys::eingabe::maus(60, 40, 0);
    wait_for(|| sys::fenster_liste().iter().any(|window| window.pid != desktop
        && window.titel == "Program not started"));

    std::fs::remove_file(internal.join("example.eapp")).unwrap();
    let launcher = kern::starte_name("apps").unwrap();
    wait_for(|| !has_shortcut(desktop));
    kern::beende(launcher);
    wait_for(|| { kern::aufraeumen(); kern::ende_von(launcher).is_some() });

    #[cfg(feature = "experimental-hati-eapps")]
    {
        std::fs::write(internal.join("hati-desktop.eapp"), desktop_image(b"HATi Panel")).unwrap();
        std::fs::write(internal.join("hati-services.eapp"), b"\x7fELF invalid services executable").unwrap();
        let launcher = kern::starte_name("apps").unwrap();
        wait_for(|| has_shortcut(desktop));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(shortcut_count(desktop), 1, "only Panel supplies a shortcut");
        kern::beende(launcher);
        wait_for(|| { kern::aufraeumen(); kern::ende_von(launcher).is_some() });

        sys::eingabe::maus(60, 40, 1);
        sys::eingabe::maus(60, 40, 0);
        std::thread::sleep(Duration::from_millis(250));
        assert!(kern::ende_von(desktop).is_none(), "@icon exited while launching HATi Panel");
        let icon = kern::liste().into_iter().find(|process| process.pid == desktop).unwrap();
        assert!(icon.heap_spitze <= 256 * 1024, "@icon peak while launching Panel: {} KiB", icon.heap_spitze / 1024);
        assert!(sys::fenster_liste().iter().any(|window| window.pid == desktop), "@icon window disappeared");

        std::fs::remove_file(internal.join("hati-services.eapp")).unwrap();
        std::fs::remove_file(internal.join("hati-desktop.eapp")).unwrap();
        let launcher = kern::starte_name("apps").unwrap();
        wait_for(|| !has_shortcut(desktop));
        kern::beende(launcher);
        wait_for(|| { kern::aufraeumen(); kern::ende_von(launcher).is_some() });
    }

    kern::beende(desktop);
    wait_for(|| { kern::aufraeumen(); kern::ende_von(desktop).is_some() });
    std::fs::remove_dir_all(&root).unwrap();
}
