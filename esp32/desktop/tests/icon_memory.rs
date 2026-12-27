use desktop::konfig;
use kern::{KernAlloc, sys};
use std::path::Path;
use std::time::{Duration, Instant};

#[global_allocator]
static A: KernAlloc = KernAlloc;

fn wait_for(mut ready: impl FnMut() -> bool, description: &str) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(Instant::now() < deadline, "{description}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn wallpaper_uses_global_heap_with_small_icon_arena() {
    let root = std::env::temp_dir().join("esp32os_icon_memory");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("settings")).unwrap();
    std::fs::write(
        root.join("settings/esp32os.ini"),
        "[system]\nsetup=1\nlanguage=en\nwidgets=0\n",
    )
    .unwrap();
    let images = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bilder");

    kern::init(&kern::PC, desktop::PROGRAMME);
    kern::fenster::bildschirm(1280, 800);
    kern::skin::anwenden(kern::skin::STANDARD, 2).unwrap();
    kern::datei::einhaengen("/sys", &root);
    kern::datei::einhaengen("/rd/1", &root);
    kern::datei::einhaengen("/sd0/1", &images);
    desktop::shell::anwendungen_setzen(&desktop::anwendungen());

    let system_before = kern::system_belegt();
    konfig::laden();
    kern::starte_name("@start").unwrap();
    wait_for(|| kern::glas::desktop().is_some(), "global desktop wallpaper was not created");
    wait_for(
        || sys::fenster_liste().iter().any(|window| window.titel == "@icon"),
        "desktop did not finish drawing",
    );

    let icon = kern::liste().into_iter().find(|process| process.name == "@icon").unwrap();
    assert!(icon.heap_spitze <= 256 * 1024, "@icon peak is {} KB", icon.heap_spitze / 1024);
    assert_eq!(icon.heap_vorgabe, 256 * 1024);
    let system_growth = kern::system_belegt().saturating_sub(system_before);
    assert!(system_growth > 2 * 1024 * 1024, "wallpaper did not move to global heap: +{} KB", system_growth / 1024);
    assert!(kern::neue_abstuerze().is_empty());
}
