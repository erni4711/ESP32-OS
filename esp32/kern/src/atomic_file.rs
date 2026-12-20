//! Recoverable single-file replacement using sibling temporary and backup files.
//! Callers must serialize access to a path and reserve its `.tmp`/`.bak` siblings.
//! Directory metadata durability depends on the underlying filesystem.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum ReplaceError {
    Io { operation: &'static str, path: PathBuf, source: io::Error },
    RecoveryFailed { path: PathBuf, replacement: io::Error, restore: io::Error },
    CommittedCleanup { path: PathBuf, source: io::Error },
}

fn io_error(operation: &'static str, path: &Path, source: io::Error) -> ReplaceError {
    ReplaceError::Io { operation, path: path.to_path_buf(), source }
}

fn sidecar(path: &Path, suffix: &str) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "storage file has no name"))?;
    Ok(path.with_file_name(format!("{}.{suffix}", name.to_string_lossy())))
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn recover(path: &Path) -> io::Result<()> {
    let backup = sidecar(path, "bak")?;
    let temporary = sidecar(path, "tmp")?;
    let target_exists = exists(path)?;
    let backup_exists = exists(&backup)?;
    if target_exists {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "storage target is not a file"));
        }
        if backup_exists {
            if !fs::symlink_metadata(&backup)?.is_file() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "storage backup is not a file"));
            }
            fs::remove_file(backup)?;
        }
    } else if backup_exists {
        if !fs::symlink_metadata(&backup)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "storage backup is not a file"));
        }
        fs::rename(backup, path)?;
    }
    if exists(&temporary)? {
        if !fs::symlink_metadata(&temporary)?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "storage temporary path is not a file"));
        }
        fs::remove_file(temporary)?;
    }
    Ok(())
}

pub fn replace(path: &Path, data: &[u8]) -> Result<(), ReplaceError> {
    let parent = path.parent().ok_or_else(|| io_error(
        "inspect storage path", path, io::Error::new(io::ErrorKind::InvalidInput, "storage file has no parent"),
    ))?;
    fs::create_dir_all(parent).map_err(|source| io_error("create storage directory", parent, source))?;
    recover(path).map_err(|source| io_error("recover", path, source))?;
    let temporary = sidecar(path, "tmp").map_err(|source| io_error("inspect storage path", path, source))?;
    let backup = sidecar(path, "bak").map_err(|source| io_error("inspect storage path", path, source))?;

    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)
        .map_err(|source| io_error("create temporary file", &temporary, source))?;
    file.write_all(data).map_err(|source| io_error("write temporary file", &temporary, source))?;
    file.sync_all().map_err(|source| io_error("sync temporary file", &temporary, source))?;
    drop(file);

    if exists(path).map_err(|source| io_error("inspect", path, source))? {
        fs::rename(path, &backup).map_err(|source| io_error("back up existing file", path, source))?;
    }
    if let Err(replacement) = fs::rename(&temporary, path) {
        if exists(&backup).map_err(|source| io_error("inspect backup", &backup, source))? {
            if let Err(restore) = fs::rename(&backup, path) {
                return Err(ReplaceError::RecoveryFailed { path: path.to_path_buf(), replacement, restore });
            }
        }
        return Err(io_error("install new file", path, replacement));
    }
    if exists(&backup).map_err(|source| io_error("inspect backup", &backup, source))? {
        fs::remove_file(&backup).map_err(|source| ReplaceError::CommittedCleanup { path: path.to_path_buf(), source })?;
    }
    Ok(())
}
