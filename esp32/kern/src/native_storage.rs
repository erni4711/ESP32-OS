//! Exclusive, explicitly registered storage namespaces for trusted apps.

use std::sync::Mutex;

const MAX_NAMESPACES: usize = 4;
const MAX_NAMESPACE_NAME: usize = 32;
const MAX_ROOT: usize = 192;
const MAX_HANDLE: u32 = i32::MAX as u32;
pub const MAX_SETTING_VALUE: usize = 2048;

/// Callbacks operate on one explicitly registered namespace. They must not
/// retain buffers, call native storage recursively, or log setting values.
#[derive(Clone, Copy)]
pub struct Settings {
    pub read: fn(&str, &mut [u8]) -> Result<Option<usize>, i32>,
    pub write: fn(&str, &[u8]) -> Result<(), i32>,
}

struct Namespace {
    name: &'static str,
    root: &'static str,
    owner: u32,
    handle: u32,
    settings: Option<Settings>,
}

struct State {
    namespaces: [Option<Namespace>; MAX_NAMESPACES],
    next_handle: u32,
}

impl State {
    const fn new() -> Self {
        Self { namespaces: [const { None }; MAX_NAMESPACES], next_handle: 1 }
    }

    fn register(&mut self, name: &'static str, root: &'static str) -> Result<(), i32> {
        if !valid_namespace_name(name) || !valid_root(root) {
            return Err(crate::native_ipc::INVALID);
        }
        if self.namespaces.iter().flatten().any(|entry| {
            entry.name.eq_ignore_ascii_case(name) || roots_overlap(entry.root, root)
        }) {
            return Err(crate::native_ipc::BUSY);
        }
        let slot = self.namespaces.iter_mut().find(|entry| entry.is_none()).ok_or(crate::native_ipc::BUSY)?;
        *slot = Some(Namespace { name, root, owner: 0, handle: 0, settings: None });
        Ok(())
    }

    fn register_settings(&mut self, name: &str, settings: Settings) -> Result<(), i32> {
        let entry = self.namespaces.iter_mut().flatten()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
            .ok_or(crate::native_ipc::NO_PEER)?;
        if entry.owner != 0 || entry.settings.is_some() { return Err(crate::native_ipc::BUSY); }
        entry.settings = Some(settings);
        Ok(())
    }

    fn claim(&mut self, pid: u32, name: &str) -> Result<u32, i32> {
        if pid == 0 || !valid_namespace_name(name) { return Err(crate::native_ipc::INVALID); }
        let entry = self.namespaces.iter_mut().flatten()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
            .ok_or(crate::native_ipc::NO_PEER)?;
        if entry.owner != 0 { return Err(crate::native_ipc::BUSY); }
        if self.next_handle > MAX_HANDLE { return Err(crate::native_ipc::BUSY); }
        let handle = self.next_handle;
        self.next_handle += 1;
        entry.owner = pid;
        entry.handle = handle;
        Ok(handle)
    }

    fn file_root(&self, pid: u32, handle: u32, name: &str) -> Result<&'static str, i32> {
        let entry = self.namespaces.iter().flatten()
            .find(|entry| pid != 0 && handle != 0 && entry.owner == pid && entry.handle == handle)
            .ok_or(crate::native_ipc::NO_PEER)?;
        let valid = valid_file_name(name) || (entry.name.eq_ignore_ascii_case("hati")
            && name.strip_prefix("ha.cache/").is_some_and(valid_file_name));
        if !valid { return Err(crate::native_ipc::INVALID); }
        Ok(entry.root)
    }

    fn settings(&self, pid: u32, handle: u32) -> Result<Settings, i32> {
        self.namespaces.iter().flatten()
            .find(|entry| pid != 0 && handle != 0 && entry.owner == pid && entry.handle == handle)
            .ok_or(crate::native_ipc::NO_PEER)?
            .settings.ok_or(crate::native_ipc::UNSUPPORTED)
    }

    fn release(&mut self, pid: u32, handle: u32) -> Result<(), i32> {
        let entry = self.namespaces.iter_mut().flatten()
            .find(|entry| pid != 0 && handle != 0 && entry.owner == pid && entry.handle == handle)
            .ok_or(crate::native_ipc::NO_PEER)?;
        entry.owner = 0;
        entry.handle = 0;
        Ok(())
    }

    fn process_end(&mut self, pid: u32) {
        for entry in self.namespaces.iter_mut().flatten().filter(|entry| entry.owner == pid && pid != 0) {
            entry.owner = 0;
            entry.handle = 0;
        }
    }
}

fn valid_namespace_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAMESPACE_NAME
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

fn valid_root(root: &str) -> bool {
    root.len() <= MAX_ROOT && root.starts_with('/') && !root.ends_with('/')
        && root[1..].split('/').all(|segment| {
            !segment.is_empty() && segment != "." && segment != ".."
                && segment.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        })
}

fn roots_overlap(a: &str, b: &str) -> bool {
    fn contains(parent: &str, child: &str) -> bool {
        child.get(..parent.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(parent))
            && (child.len() == parent.len() || child.as_bytes().get(parent.len()) == Some(&b'/'))
    }
    contains(a, b) || contains(b, a)
}

pub(crate) fn valid_file_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name != "." && name != ".." && !name.ends_with('.')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && !name.as_bytes().get(name.len().saturating_sub(4)..).unwrap_or_default().eq_ignore_ascii_case(b".tmp")
        && !name.as_bytes().get(name.len().saturating_sub(4)..).unwrap_or_default().eq_ignore_ascii_case(b".bak")
}

pub(crate) fn valid_relative_file_name(name: &str) -> bool {
    name.len() <= 64 && (valid_file_name(name)
        || name.strip_prefix("ha.cache/").is_some_and(valid_file_name))
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        f(&mut STATE.lock().unwrap_or_else(|error| error.into_inner()))
    }))
}

/// Register only after the firmware has excluded all other writers to this
/// root. No namespace is registered by default.
pub fn register(name: &'static str, root: &'static str) -> Result<(), i32> {
    with_state(|state| state.register(name, root))
}

/// Attach settings before the namespace is claimed and only after excluding
/// other writers to the underlying settings. No adapter is registered by default.
pub fn register_settings(name: &str, settings: Settings) -> Result<(), i32> {
    with_state(|state| state.register_settings(name, settings))
}

/// Register a namespace and its settings adapter atomically.
pub fn register_with_settings(name: &'static str, root: &'static str, settings: Settings) -> Result<(), i32> {
    with_state(|state| {
        state.register(name, root)?;
        state.register_settings(name, settings)
    })
}

pub(crate) fn claim(pid: u32, name: &str) -> Result<u32, i32> {
    with_state(|state| state.claim(pid, name))
}

pub(crate) fn release(pid: u32, handle: u32) -> Result<(), i32> {
    with_state(|state| state.release(pid, handle))
}

pub(crate) fn process_end(pid: u32) {
    with_state(|state| state.process_end(pid));
}

pub(crate) fn read(pid: u32, handle: u32, name: &str, offset: u32, output: &mut [u8]) -> i32 {
    with_state(|state| match state.file_root(pid, handle, name) {
        Ok(root) => crate::datei::atomar_lesen(&format!("{root}/{name}"), u64::from(offset), output),
        Err(error) => error,
    })
}

pub(crate) fn replace(pid: u32, handle: u32, name: &str, data: &[u8]) -> i32 {
    with_state(|state| match state.file_root(pid, handle, name) {
        Ok(root) if root.eq_ignore_ascii_case("/sys/hati") && name.starts_with("ha.cache/") => {
            crate::native_hati_cache::replace_named(&name["ha.cache/".len()..], data)
        }
        Ok(root) => crate::datei::atomar_ersetzen(&format!("{root}/{name}"), data),
        Err(error) => error,
    })
}

fn valid_setting_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

pub(crate) fn setting_read(pid: u32, handle: u32, name: &str, output: &mut [u8]) -> i32 {
    if !valid_setting_name(name) || output.len() > MAX_SETTING_VALUE { return crate::native_ipc::INVALID; }
    with_state(|state| {
        let result = state.settings(pid, handle).and_then(|settings| (settings.read)(name, output));
        match result {
            Ok(Some(size)) if size <= output.len() => size as i32,
            Ok(Some(_)) => crate::native_ipc::INVALID,
            Ok(None) => -(crate::datei::NICHT_GEFUNDEN as i32),
            Err(error) if error < 0 => error,
            Err(_) => -(crate::datei::FS_FEHLER as i32),
        }
    })
}

pub(crate) fn setting_write(pid: u32, handle: u32, name: &str, value: &[u8]) -> i32 {
    if !valid_setting_name(name) || value.len() > MAX_SETTING_VALUE { return crate::native_ipc::INVALID; }
    with_state(|state| match state.settings(pid, handle).and_then(|settings| (settings.write)(name, value)) {
        Ok(()) => 0,
        Err(error) if error < 0 => error,
        Err(_) => -(crate::datei::FS_FEHLER as i32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_ownership_and_exit_are_bounded() {
        fn read(_: &str, _: &mut [u8]) -> Result<Option<usize>, i32> { Ok(None) }
        fn write(_: &str, _: &[u8]) -> Result<(), i32> { Ok(()) }
        let settings = Settings { read, write };
        let mut state = State::new();
        assert!(state.register("hati", "/daten/hati").is_ok());
        assert_eq!(state.register("HATI", "/daten/other"), Err(crate::native_ipc::BUSY));
        assert_eq!(state.register("nested", "/DATEN/HATI/child"), Err(crate::native_ipc::BUSY));
        assert_eq!(state.register("bad", "/daten/../hati"), Err(crate::native_ipc::INVALID));
        let old = state.claim(2, "hati").unwrap();
        assert!(matches!(state.settings(2, old), Err(crate::native_ipc::UNSUPPORTED)));
        assert_eq!(state.register_settings("hati", settings), Err(crate::native_ipc::BUSY));
        assert_eq!(state.claim(3, "hati"), Err(crate::native_ipc::BUSY));
        assert_eq!(state.file_root(3, old, "file"), Err(crate::native_ipc::NO_PEER));
        state.process_end(2);
        let new = state.claim(3, "hati").unwrap();
        assert_ne!(old, new);
        assert_eq!(state.file_root(3, old, "file"), Err(crate::native_ipc::NO_PEER));
        assert_eq!(state.file_root(3, new, "file"), Ok("/daten/hati"));
        state.release(3, new).unwrap();
        assert_eq!(state.file_root(3, new, "file"), Err(crate::native_ipc::NO_PEER));
        assert!(state.register_settings("HATI", settings).is_ok());
        assert_eq!(state.register_settings("hati", settings), Err(crate::native_ipc::BUSY));
        let current = state.claim(4, "hati").unwrap();
        assert!(state.settings(4, current).is_ok());
        assert!(matches!(state.settings(3, current), Err(crate::native_ipc::NO_PEER)));
        state.process_end(4);
        assert!(matches!(state.settings(4, current), Err(crate::native_ipc::NO_PEER)));
    }

    #[test]
    fn filenames_do_not_escape_or_alias_reserved_sidecars() {
        for name in ["", ".", "..", "../x", "x/y", "x\\y", "file.tmp", "file.BAK", "x.", "a b"] {
            assert!(!valid_file_name(name), "{name}");
        }
        assert!(valid_file_name("t_f0.json"));
    }

    #[test]
    fn only_hati_can_access_valid_cache_files() {
        let mut state = State::new();
        state.register("hati", "/sys/hati").unwrap();
        state.register("other", "/sys/other").unwrap();
        let hati = state.claim(1, "hati").unwrap();
        let other = state.claim(2, "other").unwrap();
        assert_eq!(state.file_root(1, hati, "ha.cache/sensors.json"), Ok("/sys/hati"));
        for path in ["ha.cache/../secret", "ha.cache/x/y", "ha.cache/file.tmp", "ha.cache/", "HA.CACHE/file"] {
            assert_eq!(state.file_root(1, hati, path), Err(crate::native_ipc::INVALID));
        }
        assert_eq!(state.file_root(2, other, "ha.cache/sensors.json"), Err(crate::native_ipc::INVALID));
        assert_eq!(state.file_root(2, hati, "ha.cache/sensors.json"), Err(crate::native_ipc::NO_PEER));
    }
}
