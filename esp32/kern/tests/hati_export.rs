mod native_ipc {
    pub const INVALID: i32 = -33;
    pub const BUSY: i32 = -35;
    pub const NO_PEER: i32 = -36;
}

mod datei {
    pub const FS_FEHLER: u32 = 9;
    pub fn sd_karte_eingehaengt() -> bool { false }
}

mod sys {
    pub fn debug_text(_: &str) {}
}

mod prozess {
    pub fn geschuetzt<T>(f: impl FnOnce() -> T) -> T { f() }
    pub fn kern_abschnitt<T>(f: impl FnOnce() -> T) -> T { f() }
}

#[path = "../src/native_hati_export.rs"]
mod native_hati_export;

#[test]
fn export_rejects_an_unmounted_sd_card() {
    assert_eq!(native_hati_export::begin(1), Err(-(datei::FS_FEHLER as i32)));
}
