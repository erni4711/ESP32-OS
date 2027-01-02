use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn track_tree(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let child = entry.path();
            if child.is_dir() {
                track_tree(&child);
            } else {
                println!("cargo:rerun-if-changed={}", child.display());
            }
        }
    }
}

fn run(command: &mut Command, name: &str) {
    let status = command.status().unwrap_or_else(|error| panic!("could not start {name}: {error}"));
    if !status.success() {
        panic!("{name} failed with status {status}");
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=LVGL_NATIVE_DIRECT");
    println!("cargo:rerun-if-env-changed=ESP32OS_TOUCH_EVENTS");
    let touch_events = if env::var_os("ESP32OS_TOUCH_EVENTS").is_some() { "ON" } else { "OFF" };
    let native = match env::var("LVGL_NATIVE_DIRECT").as_deref() {
        Ok("1") => "ON",
        Ok("0") | Err(env::VarError::NotPresent) => "OFF",
        _ => panic!("LVGL_NATIVE_DIRECT must be 0, 1, or unset"),
    };
    let target = env::var("TARGET").expect("Cargo did not provide TARGET");
    if target != "riscv32imac-unknown-none-elf" {
        return;
    }

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("missing CARGO_MANIFEST_DIR"));
    let apps = manifest.join("../..");
    let source = apps.join("lvgl");
    let lvgl_sources = apps.join("third_party/lvgl/src");
    let hati_dart_ui = apps.join("rust/hatidart/lvgl");
    let toolchain = apps.join("toolchain.cmake");
    let build = PathBuf::from(env::var_os("OUT_DIR").expect("missing OUT_DIR")).join("lvgl-cmake");
    let compact = if env::var_os("CARGO_FEATURE_COMPACT").is_some() { "ON" } else { "OFF" };
    track_tree(&source);
    track_tree(&lvgl_sources);
    track_tree(&hati_dart_ui);
    println!("cargo:rerun-if-changed={}", toolchain.display());
    println!("cargo:rerun-if-changed={}", apps.join("include/esp32os_app.h").display());
    println!("cargo:rerun-if-changed={}", apps.join("include/esp32os_scanout.h").display());

    run(
        Command::new("cmake")
            .arg("-S")
            .arg(&source)
            .arg("-B")
            .arg(&build)
            .args(["-G", "Ninja", "-DCMAKE_BUILD_TYPE=Release"])
            .arg(format!("-DESP32OS_LVGL_COMPACT={compact}"))
            .arg(format!("-DLVGL_NATIVE_DIRECT={native}"))
            .arg(format!("-DESP32OS_TOUCH_EVENTS={touch_events}"))
            .arg(format!("-DCMAKE_TOOLCHAIN_FILE={}", toolchain.display())),
        "LVGL CMake configure",
    );
    let mut targets = vec!["esp32os_lvgl", "esp32os_lvgl_runtime"];
    if env::var_os("CARGO_FEATURE_HATIDART_UI").is_some() {
        targets.push("hatidart_lvgl_ui");
    }
    let mut build_command = Command::new("cmake");
    build_command.arg("--build").arg(&build).args(["--config", "Release", "--target"]);
    build_command.args(targets);
    run(&mut build_command, "LVGL native library build");

    println!("cargo:rustc-link-search=native={}", build.join("lib").display());
    println!("cargo:rustc-link-lib=static=esp32os_lvgl");
    if env::var_os("CARGO_FEATURE_HATIDART_UI").is_some() {
        println!("cargo:rustc-link-lib=static=hatidart_lvgl_ui");
    }
    println!("cargo:rustc-link-lib=static=lvgl");
    println!("cargo:rustc-link-lib=static=esp32os_lvgl_runtime");
}
