fn main() {
    println!("cargo:rerun-if-env-changed=LVGL_NATIVE_DIRECT");
    println!("cargo:rustc-check-cfg=cfg(lvgl_native_direct)");
    match std::env::var("LVGL_NATIVE_DIRECT").as_deref() {
        Ok("1") => println!("cargo:rustc-cfg=lvgl_native_direct"),
        Ok("0") | Err(std::env::VarError::NotPresent) => (),
        _ => panic!("LVGL_NATIVE_DIRECT must be 0, 1, or unset"),
    }
}
