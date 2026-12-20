//! Read-only, process-owned gallery access to the board's FAT SD mount.

use std::sync::Mutex;

#[cfg(any(test, target_os = "espidf"))]
const MAX_FOLDERS: usize = 4;
#[cfg(any(test, target_os = "espidf"))]
const MAX_PATH: usize = 1024;
#[cfg(any(test, target_os = "espidf"))]
const MAX_IMAGES: usize = 128;
#[cfg(any(test, target_os = "espidf"))]
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const INVALID: i32 = crate::native_ipc::INVALID;
#[cfg(any(test, target_os = "espidf"))]
const TOO_LARGE: i32 = -44;
const NO_PEER: i32 = crate::native_ipc::NO_PEER;
#[cfg(any(test, target_os = "espidf"))]
const BUSY: i32 = crate::native_ipc::BUSY;
#[cfg(any(test, target_os = "espidf"))]
const NO_MEMORY: i32 = crate::native_ipc::NO_MEMORY;

struct Folder {
    owner: u32,
    handle: u32,
    #[cfg(any(test, target_os = "espidf"))]
    directories: bool,
    #[cfg(any(test, target_os = "espidf"))]
    path: String,
    names: Vec<String>,
}

struct State {
    folders: Vec<Folder>,
    #[cfg(any(test, target_os = "espidf"))]
    next_handle: u32,
}

static STATE: Mutex<State> = Mutex::new(State {
    folders: Vec::new(),
    #[cfg(any(test, target_os = "espidf"))]
    next_handle: 1,
});

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        f(&mut STATE.lock().unwrap_or_else(|error| error.into_inner()))
    }))
}

#[cfg(any(test, target_os = "espidf"))]
fn valid_folder(path: &str) -> bool {
    path.is_empty() || (path.len() <= MAX_PATH
        && !path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path.split('/').all(|part| !part.is_empty() && part != "." && !part.contains("..")))
}

#[cfg(any(test, target_os = "espidf"))]
fn image_name(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    ["jpg", "jpeg", "png", "gif"].iter().any(|supported| ext.eq_ignore_ascii_case(supported))
}

impl State {
    #[cfg(any(test, target_os = "espidf"))]
    fn insert(&mut self, owner: u32, path: String, names: Vec<String>, directories: bool) -> Result<u32, i32> {
        if owner == 0 || !valid_folder(&path) || names.len() > MAX_IMAGES { return Err(INVALID); }
        if self.folders.len() >= MAX_FOLDERS || self.next_handle > i32::MAX as u32 { return Err(BUSY); }
        self.folders.try_reserve(1).map_err(|_| NO_MEMORY)?;
        let handle = self.next_handle;
        self.next_handle += 1;
        self.folders.push(Folder { owner, handle, directories, path, names });
        Ok(handle)
    }

    fn folder(&self, owner: u32, handle: u32) -> Result<&Folder, i32> {
        self.folders.iter().find(|folder| owner != 0 && folder.owner == owner && folder.handle == handle)
            .ok_or(NO_PEER)
    }

    #[cfg(any(test, target_os = "espidf"))]
    fn image_folder(&self, owner: u32, handle: u32) -> Result<&Folder, i32> {
        let folder = self.folder(owner, handle)?;
        if folder.directories { Err(INVALID) } else { Ok(folder) }
    }

    fn close(&mut self, owner: u32, handle: u32) -> Result<(), i32> {
        let index = self.folders.iter().position(|folder| owner != 0 && folder.owner == owner && folder.handle == handle)
            .ok_or(NO_PEER)?;
        self.folders.remove(index);
        Ok(())
    }

    fn process_end(&mut self, owner: u32) {
        if owner != 0 { self.folders.retain(|folder| folder.owner != owner); }
    }
}

/// Only ESP-IDF's fixed FAT SD mount is supported. Host paths may contain
/// symlinks and cannot safely use this path-based interface.
pub fn available() -> bool {
    cfg!(target_os = "espidf")
}

#[cfg(any(test, target_os = "espidf"))]
fn fs_error(error: &std::io::Error) -> i32 {
    match error.kind() {
        std::io::ErrorKind::NotFound => -(crate::datei::NICHT_GEFUNDEN as i32),
        _ => -(crate::datei::FS_FEHLER as i32),
    }
}

#[cfg(any(test, target_os = "espidf"))]
fn list(root: &std::path::Path, path: &str) -> Result<Vec<String>, i32> {
    let entries = std::fs::read_dir(root.join(path)).map_err(|error| fs_error(&error))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| fs_error(&error))?;
        if !entry.file_type().map_err(|error| fs_error(&error))?.is_file() { continue; }
        let name = entry.file_name();
        let name = name.to_str().ok_or(INVALID)?;
        if !image_name(name) { continue; }
        let mut stored = String::new();
        stored.try_reserve_exact(name.len()).map_err(|_| NO_MEMORY)?;
        stored.push_str(name);
        names.try_reserve(1).map_err(|_| NO_MEMORY)?;
        names.push(stored);
        if names.len() == MAX_IMAGES { break; }
    }
    names.sort_unstable();
    Ok(names)
}

#[cfg(any(test, target_os = "espidf"))]
fn list_directories(root: &std::path::Path, path: &str) -> Result<Vec<String>, i32> {
    if !valid_folder(path) { return Err(INVALID); }
    let entries = std::fs::read_dir(root.join(path)).map_err(|error| fs_error(&error))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| fs_error(&error))?;
        if !entry.file_type().map_err(|error| fs_error(&error))?.is_dir() { continue; }
        let name = entry.file_name();
        let name = name.to_str().ok_or(INVALID)?;
        if name.starts_with('.') || !valid_folder(name) || name.contains('/') { continue; }
        if names.len() == MAX_IMAGES { return Err(TOO_LARGE); }
        let mut stored = String::new();
        stored.try_reserve_exact(name.len()).map_err(|_| NO_MEMORY)?;
        stored.push_str(name);
        names.try_reserve(1).map_err(|_| NO_MEMORY)?;
        names.push(stored);
    }
    names.sort_unstable();
    Ok(names)
}

#[cfg(target_os = "espidf")]
pub(crate) fn open(owner: u32, path: &str) -> Result<u32, i32> {
    open_kind(owner, path, false)
}

#[cfg(target_os = "espidf")]
pub(crate) fn open_directories(owner: u32, path: &str) -> Result<u32, i32> {
    open_kind(owner, path, true)
}

#[cfg(target_os = "espidf")]
fn open_kind(owner: u32, path: &str, directories: bool) -> Result<u32, i32> {
    if owner == 0 || !valid_folder(path) { return Err(INVALID); }
    with_state(|state| {
        if state.folders.len() >= MAX_FOLDERS { return Err(BUSY); }
        let root = std::path::Path::new("/sdcard");
        let names = if directories { list_directories(root, path)? } else { list(root, path)? };
        let mut stored_path = String::new();
        stored_path.try_reserve_exact(path.len()).map_err(|_| NO_MEMORY)?;
        stored_path.push_str(path);
        state.insert(owner, stored_path, names, directories)
    })
}

#[cfg(not(target_os = "espidf"))]
pub(crate) fn open(_: u32, _: &str) -> Result<u32, i32> {
    Err(crate::native::UNSUPPORTED)
}

#[cfg(not(target_os = "espidf"))]
pub(crate) fn open_directories(_: u32, _: &str) -> Result<u32, i32> {
    Err(crate::native::UNSUPPORTED)
}

pub(crate) fn count(owner: u32, handle: u32) -> Result<usize, i32> {
    with_state(|state| Ok(state.folder(owner, handle)?.names.len()))
}

pub(crate) fn name(owner: u32, handle: u32, index: usize, output: &mut [u8]) -> Result<usize, i32> {
    with_state(|state| {
        let name = state.folder(owner, handle)?.names.get(index).ok_or(INVALID)?;
        let target = output.get_mut(..name.len()).ok_or(crate::native_ipc::TOO_SMALL)?;
        target.copy_from_slice(name.as_bytes());
        Ok(name.len())
    })
}

#[cfg(any(test, target_os = "espidf"))]
fn read_file(root: &std::path::Path, folder: &str, name: &str, offset: u32, output: &mut [u8]) -> Result<usize, i32> {
    use std::io::{Read, Seek, SeekFrom};
    let path = root.join(folder).join(name);
    let mut file = std::fs::File::open(path).map_err(|error| fs_error(&error))?;
    let metadata = file.metadata().map_err(|error| fs_error(&error))?;
    if !metadata.is_file() || u64::from(offset) > MAX_IMAGE_BYTES { return Err(INVALID); }
    if metadata.len() > MAX_IMAGE_BYTES { return Err(TOO_LARGE); }
    file.seek(SeekFrom::Start(u64::from(offset))).map_err(|error| fs_error(&error))?;
    let length = output.len().min((MAX_IMAGE_BYTES - u64::from(offset)) as usize);
    let count = file.read(&mut output[..length]).map_err(|error| fs_error(&error))?;
    if file.metadata().map_err(|error| fs_error(&error))?.len() > MAX_IMAGE_BYTES { return Err(TOO_LARGE); }
    Ok(count)
}

#[cfg(target_os = "espidf")]
pub(crate) fn read(owner: u32, handle: u32, index: usize, offset: u32, output: &mut [u8]) -> Result<usize, i32> {
    with_state(|state| {
        let folder = state.image_folder(owner, handle)?;
        let name = folder.names.get(index).ok_or(INVALID)?;
        read_file(std::path::Path::new("/sdcard"), &folder.path, name, offset, output)
    })
}

#[cfg(not(target_os = "espidf"))]
pub(crate) fn read(_: u32, _: u32, _: usize, _: u32, _: &mut [u8]) -> Result<usize, i32> {
    Err(crate::native::UNSUPPORTED)
}

pub(crate) fn close(owner: u32, handle: u32) -> Result<(), i32> {
    with_state(|state| state.close(owner, handle))
}

pub(crate) fn process_end(owner: u32) {
    with_state(|state| state.process_end(owner));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sd_paths_and_image_names() {
        for path in ["", "gallery", "photos/2026", "ö/ü"] { assert!(valid_folder(path)); }
        for path in ["/gallery", "gallery/", ".", "../secret", "a/../b", "a\\b", "a//b", "C:foo", "a/\nb"] {
            assert!(!valid_folder(path), "{path:?}");
        }
        for name in ["photo.JPG", "x.jpeg", "a.png", "a.GIF"] { assert!(image_name(name)); }
        for name in [".hidden.jpg", "../a.jpg", "a/b.png", "a\\b.png", "a.txt", "a\n.png"] {
            assert!(!image_name(name));
        }
    }

    #[test]
    fn handles_are_owner_scoped_and_cleaned_up() {
        let mut state = State { folders: Vec::new(), next_handle: 1 };
        let handle = state.insert(4, "gallery".into(), vec!["a.jpg".into()], false).unwrap();
        assert_eq!(state.folder(5, handle).err(), Some(NO_PEER));
        assert_eq!(state.folder(4, handle).unwrap().names, ["a.jpg"]);
        assert_eq!(state.folder(4, handle).unwrap().path, "gallery");
        assert_eq!(state.close(5, handle), Err(NO_PEER));
        state.process_end(4);
        assert_eq!(state.folder(4, handle).err(), Some(NO_PEER));
        let next = state.insert(4, "gallery".into(), Vec::new(), true).unwrap();
        assert_ne!(handle, next);
        assert_eq!(state.image_folder(4, next).err(), Some(INVALID));
    }

    #[test]
    fn lists_only_safe_sorted_subdirectories() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("esp32os-gallery-dirs-{}-{unique}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for name in ["z", "a", ".hidden", "a..b"] { std::fs::create_dir(root.join(name)).unwrap(); }
        std::fs::write(root.join("file"), b"x").unwrap();
        assert_eq!(list_directories(&root, "").unwrap(), ["a", "z"]);
        assert_eq!(list_directories(&root, "../bad"), Err(INVALID));
        for index in 0..MAX_IMAGES - 2 { std::fs::create_dir(root.join(format!("dir-{index}"))).unwrap(); }
        assert_eq!(list_directories(&root, "").unwrap().len(), MAX_IMAGES);
        std::fs::create_dir(root.join("extra")).unwrap();
        assert_eq!(list_directories(&root, ""), Err(TOO_LARGE));
        std::fs::remove_dir(root.join("extra")).unwrap();
        for index in 0..MAX_IMAGES - 2 { std::fs::remove_dir(root.join(format!("dir-{index}"))).unwrap(); }
        for name in ["z", "a", ".hidden", "a..b"] { std::fs::remove_dir(root.join(name)).unwrap(); }
        std::fs::remove_file(root.join("file")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn lists_sorted_images_and_reads_with_size_and_removal_checks() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("esp32os-gallery-{}-{unique}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let folder = root.join("gallery");
        std::fs::create_dir(&folder).unwrap();
        let small = folder.join("b.JPG");
        let large = folder.join("a.png");
        let ignored = folder.join("not-image.txt");
        std::fs::write(&small, b"abcd").unwrap();
        std::fs::write(&ignored, b"x").unwrap();
        let large_file = std::fs::File::create(&large).unwrap();
        large_file.set_len(MAX_IMAGE_BYTES).unwrap();
        assert_eq!(list(&root, "gallery").unwrap(), ["a.png", "b.JPG"]);
        let mut bytes = [0; 8];
        assert_eq!(read_file(&root, "gallery", "b.JPG", 1, &mut bytes), Ok(3));
        assert_eq!(&bytes[..3], b"bcd");
        assert_eq!(read_file(&root, "gallery", "a.png", MAX_IMAGE_BYTES as u32, &mut bytes), Ok(0));
        large_file.set_len(MAX_IMAGE_BYTES + 1).unwrap();
        assert_eq!(read_file(&root, "gallery", "a.png", 0, &mut bytes), Err(TOO_LARGE));
        assert_eq!(read_file(&root, "gallery", "b.JPG", MAX_IMAGE_BYTES as u32 + 1, &mut bytes), Err(INVALID));
        for index in 0..MAX_IMAGES {
            std::fs::write(folder.join(format!("extra-{index}.jpg")), b"x").unwrap();
        }
        assert_eq!(list(&root, "gallery").unwrap().len(), MAX_IMAGES);
        for index in 0..MAX_IMAGES {
            std::fs::remove_file(folder.join(format!("extra-{index}.jpg"))).unwrap();
        }
        std::fs::remove_file(&small).unwrap();
        assert_eq!(read_file(&root, "gallery", "b.JPG", 0, &mut bytes), Err(-(crate::datei::NICHT_GEFUNDEN as i32)));
        drop(large_file);
        std::fs::remove_file(&large).unwrap();
        std::fs::remove_file(&ignored).unwrap();
        std::fs::remove_dir(&folder).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
}
