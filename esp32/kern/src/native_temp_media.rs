//! Process-owned, bounded scratch media. The directory is never adopted if
//! it already exists, so unknown card contents are not removed.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

const MAX_FILE: u32 = 10 * 1024 * 1024;
const MAX_TOTAL: u32 = 20 * 1024 * 1024;
const MAX_FILES: usize = 2;
const DIRECTORY: &str = "01375928";
const INVALID: i32 = crate::native_ipc::INVALID;
const BUSY: i32 = crate::native_ipc::BUSY;
const NO_PEER: i32 = crate::native_ipc::NO_PEER;
const TOO_LARGE: i32 = -44;
const IO: i32 = -(crate::datei::FS_FEHLER as i32);

struct Entry {
    owner: u32,
    handle: u32,
    path: PathBuf,
    file: Option<File>,
    maximum: u32,
    length: u32,
    sealed: bool,
    failed: bool,
    cleanup_failed: bool,
}

struct Broker {
    root: PathBuf,
    directory_owned: bool,
    next: u32,
    entries: Vec<Entry>,
}

impl Broker {
    fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), directory_owned: false, next: 1, entries: Vec::new() }
    }

    fn create(&mut self, owner: u32, maximum: u32) -> Result<u32, i32> {
        if owner == 0 || maximum == 0 { return Err(INVALID); }
        if maximum > MAX_FILE { return Err(TOO_LARGE); }
        self.cleanup_orphans()?;
        if self.entries.len() >= MAX_FILES || self.next > i32::MAX as u32
            || self.entries.iter().map(|entry| u64::from(entry.maximum)).sum::<u64>() + u64::from(maximum) > u64::from(MAX_TOTAL)
        {
            return Err(BUSY);
        }
        self.entries.try_reserve(1).map_err(|_| crate::native_ipc::NO_MEMORY)?;
        let directory = self.root.join(DIRECTORY);
        if !self.directory_owned {
            fs::create_dir(&directory).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists { BUSY } else { IO }
            })?;
            self.directory_owned = true;
        }
        let handle = self.next;
        let path = directory.join(format!("{handle:08X}.TMP"));
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&path).map_err(|_| IO)?;
        self.next += 1;
        self.entries.push(Entry {
            owner, handle, path, file: Some(file), maximum, length: 0,
            sealed: false, failed: false, cleanup_failed: false,
        });
        Ok(handle)
    }

    fn entry(&mut self, owner: u32, handle: u32) -> Result<&mut Entry, i32> {
        self.entries.iter_mut().find(|entry| owner != 0 && entry.owner == owner && entry.handle == handle).ok_or(NO_PEER)
    }

    fn append(&mut self, owner: u32, handle: u32, offset: u32, bytes: &[u8]) -> Result<(), i32> {
        let entry = self.entry(owner, handle)?;
        if entry.sealed || entry.failed || offset != entry.length || bytes.is_empty() { return Err(INVALID); }
        let length = u32::try_from(bytes.len()).map_err(|_| TOO_LARGE)?;
        let next = offset.checked_add(length).filter(|next| *next <= entry.maximum).ok_or(TOO_LARGE)?;
        let file = entry.file.as_mut().ok_or(INVALID)?;
        if file.seek(SeekFrom::Start(u64::from(offset))).and_then(|_| file.write_all(bytes)).is_err() {
            entry.failed = true;
            return Err(IO);
        }
        entry.length = next;
        Ok(())
    }

    fn seal(&mut self, owner: u32, handle: u32) -> Result<(), i32> {
        let entry = self.entry(owner, handle)?;
        if entry.sealed || entry.failed || entry.length == 0 { return Err(INVALID); }
        let file = entry.file.as_mut().ok_or(INVALID)?;
        if !matches!(file.sync_all().and_then(|_| file.metadata()), Ok(metadata) if metadata.len() == u64::from(entry.length)) {
            entry.failed = true;
            return Err(IO);
        }
        entry.sealed = true;
        Ok(())
    }

    fn read(&mut self, owner: u32, handle: u32, offset: u32, output: &mut [u8]) -> Result<usize, i32> {
        let entry = self.entry(owner, handle)?;
        if !entry.sealed || entry.failed || offset > entry.length { return Err(INVALID); }
        let count = output.len().min((entry.length - offset) as usize);
        let file = entry.file.as_mut().ok_or(INVALID)?;
        if file.seek(SeekFrom::Start(u64::from(offset)))
            .and_then(|_| file.read_exact(&mut output[..count])).is_err()
        {
            entry.failed = true;
            return Err(IO);
        }
        Ok(count)
    }

    fn close(&mut self, owner: u32, handle: u32) -> Result<(), i32> {
        let index = self.entries.iter().position(|entry| owner != 0 && entry.owner == owner && entry.handle == handle).ok_or(NO_PEER)?;
        let entry = &mut self.entries[index];
        if entry.cleanup_failed { return Err(IO); }
        drop(entry.file.take());
        entry.failed = true;
        if let Err(error) = fs::remove_file(&entry.path) {
            entry.cleanup_failed = true;
            crate::sys::debug_text(&format!("Temporary media cleanup failed: {error}"));
            return Err(IO);
        }
        self.entries.remove(index);
        if self.entries.is_empty() {
            fs::remove_dir(self.root.join(DIRECTORY)).map_err(|_| IO)?;
            self.directory_owned = false;
        }
        Ok(())
    }

    fn process_end(&mut self, owner: u32) -> Result<(), i32> {
        let mut result = Ok(());
        while let Some(handle) = self.entries.iter().find(|entry| owner != 0 && entry.owner == owner).map(|entry| entry.handle) {
            if let Err(error) = self.close(owner, handle) {
                if let Some(entry) = self.entries.iter_mut().find(|entry| entry.owner == owner && entry.handle == handle) {
                    entry.owner = 0;
                }
                result = Err(error);
            }
        }
        result
    }

    fn cleanup_orphans(&mut self) -> Result<(), i32> {
        if self.entries.iter().any(|entry| entry.owner == 0 || entry.cleanup_failed) {
            crate::sys::debug_text("Temporary media cleanup requires verified file identity");
            return Err(IO);
        }
        if self.directory_owned && self.entries.is_empty() {
            fs::remove_dir(self.root.join(DIRECTORY)).map_err(|_| IO)?;
            self.directory_owned = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_owner_scoped_media_is_sealed_and_cleaned_up() {
        let root = std::env::temp_dir().join(format!("esp32os-temp-media-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut broker = Broker::new(&root);
        let handle = broker.create(1, 4).unwrap();
        assert_eq!(broker.read(1, handle, 0, &mut [0; 1]), Err(INVALID));
        assert_eq!(broker.append(2, handle, 0, b"a"), Err(NO_PEER));
        assert_eq!(broker.append(1, handle, 0, b"ab"), Ok(()));
        assert_eq!(broker.append(1, handle, 1, b"x"), Err(INVALID));
        assert_eq!(broker.append(1, handle, 2, b"cde"), Err(TOO_LARGE));
        assert_eq!(broker.append(1, handle, 2, b"cd"), Ok(()));
        assert_eq!(broker.seal(1, handle), Ok(()));
        assert_eq!(broker.append(1, handle, 4, b"x"), Err(INVALID));
        let mut output = [0; 4];
        assert_eq!(broker.read(1, handle, 1, &mut output), Ok(3));
        assert_eq!(&output[..3], b"bcd");
        assert_eq!(broker.process_end(1), Ok(()));
        assert!(!root.join(DIRECTORY).exists());
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn existing_directory_is_never_adopted_or_removed() {
        let root = std::env::temp_dir().join(format!("esp32os-temp-existing-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(DIRECTORY)).unwrap();
        let user_file = root.join(DIRECTORY).join("00000001.TMP");
        fs::write(&user_file, b"user data").unwrap();
        let mut broker = Broker::new(&root);
        assert_eq!(broker.create(1, MAX_FILE), Err(BUSY));
        assert_eq!(fs::read(&user_file).unwrap(), b"user data");
        fs::remove_file(user_file).unwrap();
        fs::remove_dir(root.join(DIRECTORY)).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn unexpected_files_prevent_directory_cleanup_without_being_removed() {
        let root = std::env::temp_dir().join(format!("esp32os-temp-unexpected-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut broker = Broker::new(&root);
        let handle = broker.create(1, MAX_FILE).unwrap();
        let unexpected = root.join(DIRECTORY).join("user.txt");
        fs::write(&unexpected, b"user data").unwrap();

        assert_eq!(broker.close(1, handle), Err(IO));
        assert_eq!(broker.create(1, MAX_FILE), Err(IO));
        assert_eq!(fs::read(&unexpected).unwrap(), b"user data");

        fs::remove_file(unexpected).unwrap();
        let handle = broker.create(1, MAX_FILE).unwrap();
        assert_eq!(broker.close(1, handle), Ok(()));
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn failed_cleanup_does_not_remove_a_replacement_file() {
        let root = std::env::temp_dir().join(format!("esp32os-temp-cleanup-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut broker = Broker::new(&root);
        let handle = broker.create(1, MAX_FILE).unwrap();
        let path = broker.entry(1, handle).unwrap().path.clone();
        drop(broker.entry(1, handle).unwrap().file.take());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();

        assert_eq!(broker.close(1, handle), Err(IO));
        fs::remove_dir(&path).unwrap();
        fs::write(&path, b"user data").unwrap();
        assert_eq!(broker.close(1, handle), Err(IO));
        assert_eq!(broker.create(2, MAX_FILE), Err(IO));
        assert_eq!(broker.process_end(1), Err(IO));
        assert_eq!(broker.create(2, MAX_FILE), Err(IO));
        assert_eq!(fs::read(&path).unwrap(), b"user data");

        fs::remove_file(&path).unwrap();
        fs::remove_dir(root.join(DIRECTORY)).unwrap();
        fs::remove_dir(root).unwrap();
    }

}
