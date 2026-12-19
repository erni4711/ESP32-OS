#![cfg(feature = "esphome-ota")]

use desktop::konfig;
use kern::KernAlloc;

#[global_allocator]
static ALLOCATOR: KernAlloc = KernAlloc;

#[test]
fn password_is_disabled_by_default_and_changes_are_persisted() {
    let dir = std::env::temp_dir().join(format!("esp32os_ota_settings_{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    kern::init(&kern::PC, &[]);
    kern::datei::einhaengen("/sys", &dir);

    assert_eq!(konfig::ota_password(), Ok(None));
    assert!(konfig::ota_password_setzen(Some("short")).is_err());
    assert!(konfig::ota_password_setzen(Some("spaces are not allowed")).is_err());
    assert_eq!(konfig::ota_password(), Ok(None));

    let password = "TestOnly12345678";
    assert_eq!(konfig::ota_password_setzen(Some(password)), Ok(()));
    assert_eq!(konfig::ota_password().unwrap().as_deref(), Some(password));
    assert_eq!(konfig::ota_password_ausfuehren(password, || 42), Some(42));
    assert_eq!(konfig::ota_password_ausfuehren("wrong", || 42), None);
    assert_eq!(kolibri::libini::lesen_geprueft(konfig::DATEI, "system", "ota_password").unwrap().as_deref(), Some(password));
    assert_eq!(konfig::ota_password_setzen(None), Ok(()));
    assert_eq!(konfig::ota_password(), Ok(None));
    assert_eq!(konfig::ota_password_ausfuehren(password, || 42), None);
    assert_eq!(kolibri::libini::lesen_geprueft(konfig::DATEI, "system", "ota_password").unwrap().as_deref(), Some("off"));

    std::fs::remove_dir_all(dir).unwrap();
}
