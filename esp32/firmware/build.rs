// Gibt die Link- und Umgebungsdaten von ESP-IDF an Cargo weiter.
fn main() {
    for removed in [
        "ESP32OS_NATIVE_LCD_X", "ESP32OS_DIRECT_LCD_X", "ESP32OS_BUFFERLOS_LCD_X",
        "ESP32OS_HATI_SINGLE_FRAME", "ESP32OS_ATOMIC_FRAMEBUFFERS", "ESP32OS_BUFFERLOS_TRACE",
    ] {
        println!("cargo:rerun-if-env-changed={removed}");
        assert!(std::env::var_os(removed).is_none(),
            "{removed} has been removed; unset it and use LVGL_NATIVE_DIRECT=1 for native LVGL scanout");
    }
    println!("cargo:rerun-if-env-changed=LVGL_NATIVE_DIRECT");
    println!("cargo:rustc-check-cfg=cfg(lvgl_native_direct)");
    match std::env::var("LVGL_NATIVE_DIRECT").as_deref() {
        Ok("1") => println!("cargo:rustc-cfg=lvgl_native_direct"),
        Ok("0") | Err(std::env::VarError::NotPresent) => (),
        _ => panic!("LVGL_NATIVE_DIRECT must be 0, 1, or unset"),
    }
    embuild::espidf::sysenv::output();
    // used by the board check in src/lib.rs
    println!("cargo:rustc-check-cfg=cfg(esp_idf_esp_console_usb_serial_jtag)");
    println!("cargo:rustc-check-cfg=cfg(esp_idf_bsp_lcd_type_800_1280_10_1_inch)");
    // Entwicklungs-Build mit Testbildern (P2-Nachweis)
    println!("cargo:rustc-check-cfg=cfg(esp32os_testbilder)");
    println!("cargo:rerun-if-env-changed=ESP32OS_TESTBILDER");
    if std::env::var_os("ESP32OS_TESTBILDER").is_some() {
        println!("cargo:rustc-cfg=esp32os_testbilder");
    }
    // Entwicklungs-Build mit Testtönen für den Musikplayer (A5-Nachweis)
    println!("cargo:rustc-check-cfg=cfg(esp32os_musik_test)");
    println!("cargo:rerun-if-env-changed=ESP32OS_MUSIK_TEST");
    if std::env::var_os("ESP32OS_MUSIK_TEST").is_some() {
        println!("cargo:rustc-cfg=esp32os_musik_test");
    }
    // D2: dazu eine Ogg-Datei für den Board-Nachweis (Pfad; die Datei bleibt
    // lokal, nur im Entwicklungs-Build)
    println!("cargo:rustc-check-cfg=cfg(esp32os_ogg_test)");
    println!("cargo:rerun-if-env-changed=ESP32OS_OGG_TEST");
    if let Ok(p) = std::env::var("ESP32OS_OGG_TEST") {
        assert!(std::path::Path::new(&p).exists(), "Ogg-Datei {p} fehlt");
        println!("cargo:rerun-if-changed={p}");
        println!("cargo:rustc-env=ESP32OS_OGG_PFAD={p}");
        println!("cargo:rustc-cfg=esp32os_ogg_test");
    }
    // Z137: MP3 mit Cover (`werkzeuge/test_cover.py`), auch ohne SD-Karte
    println!("cargo:rustc-check-cfg=cfg(esp32os_cover_test)");
    println!("cargo:rerun-if-env-changed=ESP32OS_COVER_TEST");
    if let Ok(p) = std::env::var("ESP32OS_COVER_TEST") {
        assert!(std::path::Path::new(&p).exists(), "MP3-Datei {p} fehlt");
        println!("cargo:rerun-if-changed={p}");
        println!("cargo:rustc-env=ESP32OS_COVER_PFAD={p}");
        println!("cargo:rustc-cfg=esp32os_cover_test");
    }
    // Entwicklungs-Build mit Heap-Tracing des Systemheaps (BR1: Leck im
    // internen RAM); braucht CONFIG_HEAP_TRACING_STANDALONE im sdkconfig
    println!("cargo:rustc-check-cfg=cfg(esp32os_heap_trace)");
    println!("cargo:rerun-if-env-changed=ESP32OS_HEAP_TRACE");
    if std::env::var_os("ESP32OS_HEAP_TRACE").is_some() {
        println!("cargo:rustc-cfg=esp32os_heap_trace");
    }
    // C2 (W2): Entwicklungs-Build, der die eigene C6-Firmware vom P4 aus
    // schreibt (Bild aus werkzeuge/c6_bauen.ps1, Bauordner C:\eo\c6)
    println!("cargo:rustc-check-cfg=cfg(esp32os_c6_ota)");
    println!("cargo:rerun-if-env-changed=ESP32OS_C6_OTA");
    if std::env::var_os("ESP32OS_C6_OTA").is_some() {
        let bild = std::env::var("ESP32OS_C6_BILD").unwrap_or_else(|_| "C:/eo/c6/esp32os_c6.bin".into());
        assert!(std::path::Path::new(&bild).exists(), "C6-Bild {bild} fehlt – zuerst werkzeuge/c6_bauen.ps1");
        println!("cargo:rerun-if-changed={bild}");
        println!("cargo:rustc-env=ESP32OS_C6_BILD={bild}");
        println!("cargo:rustc-cfg=esp32os_c6_ota");
    }
    // Autopilot aus einer Datei (lange Abläufe: Umgebungsvariablen sind unter
    // Windows auf 32767 Zeichen begrenzt; Stabilitätsrunde 66 KB)
    println!("cargo:rustc-check-cfg=cfg(esp32os_autopilot_datei)");
    println!("cargo:rerun-if-env-changed=ESP32OS_AUTOPILOT_DATEI");
    if let Ok(p) = std::env::var("ESP32OS_AUTOPILOT_DATEI") {
        assert!(std::path::Path::new(&p).exists(), "Autopilot-Datei {p} fehlt");
        println!("cargo:rerun-if-changed={p}");
        println!("cargo:rustc-env=ESP32OS_AUTOPILOT_PFAD={p}");
        // gepackt (rohes Deflate) nach OUT_DIR: der 2-h-Extremtest hat
        // über 100 KB Text, der Guition-Platz nur rund 100 KB Reserve
        let roh = std::fs::read(&p).expect("Autopilot-Datei lesen");
        let gepackt = miniz_oxide::deflate::compress_to_vec(&roh, 10);
        let aus = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("autopilot.deflate");
        std::fs::write(&aus, &gepackt).expect("autopilot.deflate schreiben");
        println!("cargo:rustc-env=ESP32OS_AUTOPILOT_LAENGE={}", roh.len());
        println!("cargo:warning=Autopilot {} Byte, gepackt {} Byte", roh.len(), gepackt.len());
        println!("cargo:rustc-cfg=esp32os_autopilot_datei");
    }
    // Entwicklungs-Build mit Test-PDFs für den PDF-Betrachter (Z1-Nachweis)
    println!("cargo:rustc-check-cfg=cfg(esp32os_pdf_test)");
    println!("cargo:rerun-if-env-changed=ESP32OS_PDF_TEST");
    if std::env::var_os("ESP32OS_PDF_TEST").is_some() {
        println!("cargo:rustc-cfg=esp32os_pdf_test");
    }
    // Extremtest-Build: Testdateien nach ESP32-OS/Extremtest der SD-Karte
    println!("cargo:rustc-check-cfg=cfg(esp32os_extrem)");
    println!("cargo:rerun-if-env-changed=ESP32OS_EXTREM");
    if std::env::var_os("ESP32OS_EXTREM").is_some() {
        println!("cargo:rustc-cfg=esp32os_extrem");
    }
    // Autopilot von der SD-Karte (Pfad am Board), siehe main.rs
    println!("cargo:rustc-check-cfg=cfg(esp32os_autopilot_sd)");
    println!("cargo:rerun-if-env-changed=ESP32OS_AUTOPILOT_SD");
    if let Ok(p) = std::env::var("ESP32OS_AUTOPILOT_SD") {
        println!("cargo:rustc-env=ESP32OS_AUTOPILOT_SD_PFAD={p}");
        println!("cargo:rustc-cfg=esp32os_autopilot_sd");
    }
    // Autopilot aus dem Flash (Ende von esp32os_b): Ein Build reicht so für
    // viele Abläufe, `werkzeuge/ablauf_schreiben.py` legt sie dorthin
    println!("cargo:rustc-check-cfg=cfg(esp32os_autopilot_flash)");
    println!("cargo:rerun-if-env-changed=ESP32OS_AUTOPILOT_FLASH");
    if std::env::var_os("ESP32OS_AUTOPILOT_FLASH").is_some() {
        println!("cargo:rustc-cfg=esp32os_autopilot_flash");
    }
}
