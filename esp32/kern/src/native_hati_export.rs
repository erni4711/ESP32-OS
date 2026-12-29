//! Process-owned, bounded export of Home Assistant states to the SD card.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_FILE: u32 = 32 * 1024 * 1024;
pub(crate) const MAX_CHUNK: usize = 32 * 1024;
const INVALID: i32 = crate::native_ipc::INVALID;
const BUSY: i32 = crate::native_ipc::BUSY;
const NO_PEER: i32 = crate::native_ipc::NO_PEER;
const TOO_LARGE: i32 = -44;
const IO: i32 = -(crate::datei::FS_FEHLER as i32);

fn exists(path: &Path) -> Result<bool, i32> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(IO),
    }
}

struct Export {
    owner: u32,
    handle: u32,
    root: PathBuf,
    file: Option<File>,
    length: u32,
    failed: bool,
}

struct State {
    next: u32,
    active: Option<Export>,
}

impl State {
    const fn new() -> Self {
        Self { next: 1, active: None }
    }

    fn begin(&mut self, owner: u32, root: &Path) -> Result<u32, i32> {
        if owner == 0 { return Err(INVALID); }
        if self.active.is_some() || self.next > i32::MAX as u32 { return Err(BUSY); }
        let metadata = fs::symlink_metadata(root).map_err(|_| IO)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() { return Err(IO); }
        let target = root.join("api.states.json");
        let backup = root.join("api.states.json.hati-bak");
        if exists(&backup)? { return Err(BUSY); }
        if exists(&target)? {
            let metadata = fs::symlink_metadata(&target).map_err(|_| IO)?;
            if !metadata.is_file() || metadata.file_type().is_symlink() { return Err(INVALID); }
        }
        let path = root.join("api.states.json.hati-tmp");
        let file = OpenOptions::new().write(true).create_new(true).open(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists { BUSY } else { IO }
        })?;
        let handle = self.next;
        self.next += 1;
        self.active = Some(Export {
            owner, handle, root: root.to_path_buf(), file: Some(file), length: 0, failed: false,
        });
        Ok(handle)
    }

    fn entry(&mut self, owner: u32, handle: u32) -> Result<&mut Export, i32> {
        self.active.as_mut().filter(|entry| owner != 0 && entry.owner == owner && entry.handle == handle)
            .ok_or(NO_PEER)
    }

    fn append(&mut self, owner: u32, handle: u32, offset: u32, bytes: &[u8]) -> Result<(), i32> {
        let entry = self.entry(owner, handle)?;
        if entry.failed || bytes.is_empty() || bytes.len() > MAX_CHUNK || offset != entry.length {
            return Err(INVALID);
        }
        let next = offset.checked_add(bytes.len() as u32).filter(|length| *length <= MAX_FILE).ok_or(TOO_LARGE)?;
        if entry.file.as_mut().ok_or(INVALID)?.write_all(bytes).is_err() {
            entry.failed = true;
            return Err(IO);
        }
        entry.length = next;
        Ok(())
    }

    fn finish(&mut self, owner: u32, handle: u32) -> Result<(), i32> {
        let entry = self.entry(owner, handle)?;
        if entry.failed || entry.length == 0 { return Err(INVALID); }
        let file = entry.file.as_mut().ok_or(INVALID)?;
        if !matches!(file.sync_all().and_then(|_| file.metadata()), Ok(info) if info.len() == u64::from(entry.length)) {
            entry.failed = true;
            return Err(IO);
        }
        drop(entry.file.take());
        let target = entry.root.join("api.states.json");
        let temp = entry.root.join("api.states.json.hati-tmp");
        let backup = entry.root.join("api.states.json.hati-bak");
        if exists(&backup)? { return Err(BUSY); }
        let had_target = exists(&target)?;
        if had_target {
            let metadata = fs::symlink_metadata(&target).map_err(|_| IO)?;
            if !metadata.is_file() || metadata.file_type().is_symlink() { return Err(INVALID); }
            fs::rename(&target, &backup).map_err(|_| IO)?;
        }
        if fs::rename(&temp, &target).is_err() {
            if had_target && fs::rename(&backup, &target).is_err() {
                crate::sys::debug_text("HATi state export: failed to restore previous snapshot");
            }
            return Err(IO);
        }
        self.active = None;
        if had_target && fs::remove_file(&backup).is_err() {
            crate::sys::debug_text("HATi state export: published, but backup cleanup failed");
            return Err(IO);
        }
        Ok(())
    }

    fn abort(&mut self, owner: u32, handle: u32) -> Result<(), i32> {
        let entry = self.entry(owner, handle)?;
        drop(entry.file.take());
        let path = entry.root.join("api.states.json.hati-tmp");
        fs::remove_file(path).map_err(|_| IO)?;
        self.active = None;
        Ok(())
    }

    fn process_end(&mut self, owner: u32) {
        if let Some(handle) = self.active.as_ref().filter(|entry| owner != 0 && entry.owner == owner)
            .map(|entry| entry.handle)
        {
            if self.abort(owner, handle).is_err() {
                crate::sys::debug_text("HATi state export: temporary file cleanup failed");
            }
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        f(&mut STATE.lock().unwrap_or_else(|error| error.into_inner()))
    }))
}

pub(crate) fn begin(owner: u32) -> Result<u32, i32> {
    if !crate::datei::sd_karte_eingehaengt() { return Err(IO); }
    with_state(|state| state.begin(owner, Path::new("/sdcard")))
}

pub(crate) fn append(owner: u32, handle: u32, offset: u32, data: &[u8]) -> Result<(), i32> {
    with_state(|state| state.append(owner, handle, offset, data))
}

pub(crate) fn finish(owner: u32, handle: u32) -> Result<(), i32> {
    with_state(|state| state.finish(owner, handle))
}

pub(crate) fn abort(owner: u32, handle: u32) -> Result<(), i32> {
    with_state(|state| state.abort(owner, handle))
}

pub(crate) fn process_end(owner: u32) {
    with_state(|state| state.process_end(owner));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn root() -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("hati-states-{}-{nonce}", std::process::id()));
        fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    fn export_publishes_only_after_complete_and_preserves_old_data_on_abort() {
        let root = root();
        let target = root.join("api.states.json");
        fs::write(&target, b"[\"old\"]").unwrap();
        let mut state = State::new();
        let handle = state.begin(7, &root).unwrap();
        assert_eq!(state.append(8, handle, 0, b"["), Err(NO_PEER));
        assert_eq!(state.append(7, handle, 1, b"["), Err(INVALID));
        assert_eq!(state.append(7, handle, 0, &[0; MAX_CHUNK + 1]), Err(INVALID));
        assert_eq!(state.append(7, handle, 0, b"[\"new\""), Ok(()));
        assert_eq!(fs::read(&target).unwrap(), b"[\"old\"]");
        assert_eq!(state.abort(7, handle), Ok(()));
        assert_eq!(fs::read(&target).unwrap(), b"[\"old\"]");

        let handle = state.begin(7, &root).unwrap();
        assert_eq!(state.append(7, handle, 0, b"[\"new\""), Ok(()));
        assert_eq!(state.append(7, handle, 6, b"]"), Ok(()));
        assert_eq!(state.finish(7, handle), Ok(()));
        assert_eq!(fs::read(&target).unwrap(), b"[\"new\"]");
        assert!(!root.join("api.states.json.hati-tmp").exists());
        assert!(!root.join("api.states.json.hati-bak").exists());
        let large = vec![b'x'; 32 * 1024];
        let handle = state.begin(7, &root).unwrap();
        assert_eq!(state.append(7, handle, 0, &large), Ok(()));
        assert_eq!(state.finish(7, handle), Ok(()));
        assert_eq!(fs::read(&target).unwrap(), large);
        fs::remove_file(target).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn unknown_sidecars_are_never_overwritten() {
        let root = root();
        let temp = root.join("api.states.json.hati-tmp");
        let backup = root.join("api.states.json.hati-bak");
        let mut state = State::new();
        fs::write(&temp, b"unrelated").unwrap();
        assert_eq!(state.begin(1, &root), Err(BUSY));
        assert_eq!(fs::read(&temp).unwrap(), b"unrelated");
        fs::remove_file(temp).unwrap();
        fs::write(&backup, b"unrelated").unwrap();
        assert_eq!(state.begin(1, &root), Err(BUSY));
        assert_eq!(fs::read(&backup).unwrap(), b"unrelated");
        fs::remove_file(backup).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn missing_directory_size_limit_and_process_exit_leave_old_snapshot_intact() {
        let root = root();
        let target = root.join("api.states.json");
        fs::write(&target, b"[\"old\"]").unwrap();
        let mut state = State::new();
        assert_eq!(state.begin(1, &root.join("missing")), Err(IO));
        let handle = state.begin(1, &root).unwrap();
        state.active.as_mut().unwrap().length = MAX_FILE;
        assert_eq!(state.append(1, handle, MAX_FILE, b"x"), Err(TOO_LARGE));
        state.process_end(1);
        assert_eq!(fs::read(&target).unwrap(), b"[\"old\"]");
        assert!(!root.join("api.states.json.hati-tmp").exists());
        assert!(state.active.is_none());
        fs::remove_file(target).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
