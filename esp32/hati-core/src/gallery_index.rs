//! Fallible in-memory index for Gallery media traversal.
//!
//! The caller owns the index and must discard it after a failed scan. Its
//! allocations grow on demand and can fail before the protocol limits on a
//! memory-constrained device.

use alloc::{string::String, vec::Vec};
use crate::{
    gallery::{self, MAX_MEDIA_DIRECTORIES, MAX_MEDIA_IMAGES},
    gallery_scan::Store,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    TooMany,
    TooSmall,
    NoMemory,
}

#[derive(Default)]
struct Entries {
    values: Vec<String>,
    sorted: Vec<u16>,
}

fn display_title(title: &str, fallback: &str) -> Result<String, Error> {
    let mut label = String::new();
    label.try_reserve_exact(title.len().min(128).max(fallback.len())).map_err(|_| Error::NoMemory)?;
    for character in title.chars() {
        let character = if character.is_control() { ' ' } else { character };
        if label.len() + character.len_utf8() > 128 { break; }
        label.push(character);
    }
    if label.trim().is_empty() {
        label.clear();
        label.push_str(fallback);
    }
    Ok(label)
}

impl Entries {
    fn locate(&self, id: &str) -> Result<usize, usize> {
        self.sorted.binary_search_by(|index| self.values[usize::from(*index)].as_str().cmp(id))
    }

    fn add(&mut self, id: &str, max: usize) -> Result<Option<u16>, Error> {
        if !gallery::valid_media_id(id) { return Err(Error::Invalid); }
        let position = match self.locate(id) {
            Ok(_) => return Ok(None),
            Err(position) => position,
        };
        if self.values.len() >= max { return Err(Error::TooMany); }
        let mut stored = String::new();
        stored.try_reserve_exact(id.len()).map_err(|_| Error::NoMemory)?;
        stored.push_str(id);
        self.values.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.sorted.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let index = u16::try_from(self.values.len()).map_err(|_| Error::TooMany)?;
        self.values.push(stored);
        self.sorted.insert(position, index);
        Ok(Some(index))
    }

    fn clear(&mut self) {
        self.values.clear();
        self.sorted.clear();
    }
}

#[derive(Default)]
pub struct Index {
    directories: Entries,
    directory_titles: Vec<String>,
    directory_parents: Vec<Option<u16>>,
    active_directory: Option<u16>,
    images: Entries,
    image_titles: Vec<String>,
    pending: Vec<u16>,
}

impl Index {
    pub fn image_count(&self) -> usize { self.images.values.len() }

    pub fn image(&self, index: usize) -> Option<&str> {
        self.images.values.get(index).map(String::as_str)
    }

    pub fn image_title(&self, index: usize) -> Option<&str> {
        self.image_titles.get(index).map(String::as_str)
    }

    pub fn directory(&self, index: usize) -> Option<&str> {
        self.directories.values.get(index).map(String::as_str)
    }

    pub fn child(&self, parent: usize, index: usize) -> Option<(usize, &str)> {
        self.directory(parent)?;
        self.directory_parents.iter().enumerate()
            .filter(|(_, candidate)| **candidate == u16::try_from(parent).ok())
            .nth(index)
            .and_then(|(child, _)| Some((child, self.directory_titles.get(child)?.as_str())))
    }
}

impl Store for Index {
    type Error = Error;

    fn reset(&mut self) -> Result<(), Error> {
        self.directories.clear();
        self.directory_titles.clear();
        self.directory_parents.clear();
        self.active_directory = None;
        self.images.clear();
        self.image_titles.clear();
        self.pending.clear();
        Ok(())
    }

    fn has_directory(&self, id: &str) -> Result<bool, Error> {
        if !gallery::valid_media_id(id) { return Err(Error::Invalid); }
        Ok(self.directories.locate(id).is_ok())
    }

    fn has_image(&self, id: &str) -> Result<bool, Error> {
        if !gallery::valid_media_id(id) { return Err(Error::Invalid); }
        Ok(self.images.locate(id).is_ok())
    }

    fn add_directory(&mut self, id: &str) -> Result<(), Error> {
        self.add_directory_named(id, "")
    }

    fn add_directory_named(&mut self, id: &str, title: &str) -> Result<(), Error> {
        if !gallery::valid_media_id(id) { return Err(Error::Invalid); }
        if self.directories.locate(id).is_ok() { return Ok(()); }
        self.pending.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.directory_titles.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.directory_parents.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let label = display_title(title, if self.active_directory.is_some() { "(unnamed folder)" } else { "" })?;
        if let Some(index) = self.directories.add(id, MAX_MEDIA_DIRECTORIES)? {
            self.directory_titles.push(label);
            self.directory_parents.push(self.active_directory);
            self.pending.push(index);
        }
        Ok(())
    }

    fn add_image(&mut self, id: &str) -> Result<(), Error> {
        self.add_image_named(id, "")
    }

    fn add_image_named(&mut self, id: &str, title: &str) -> Result<(), Error> {
        if !gallery::valid_media_id(id) { return Err(Error::Invalid); }
        if self.images.locate(id).is_ok() { return Ok(()); }
        self.image_titles.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let label = display_title(title, "(unnamed image)")?;
        if self.images.add(id, MAX_MEDIA_IMAGES)?.is_some() {
            self.image_titles.push(label);
        }
        Ok(())
    }

    fn pop_directory(&mut self, output: &mut [u8]) -> Result<Option<usize>, Error> {
        let Some(&index) = self.pending.last() else { return Ok(None) };
        let id = self.directories.values.get(usize::from(index)).ok_or(Error::Invalid)?;
        let target = output.get_mut(..id.len()).ok_or(Error::TooSmall)?;
        target.copy_from_slice(id.as_bytes());
        self.pending.pop();
        self.active_directory = Some(index);
        Ok(Some(id.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;
    use crate::gallery_scan::{Item, Scanner};

    #[test]
    fn directories_keep_their_parent_and_display_title() {
        let mut index = Index::default();
        let mut scanner = Scanner::start(&mut index, "media-source://root").unwrap();
        let mut output = [0; 1024];
        scanner.next_directory(&mut index, &mut output).unwrap();
        scanner.item(&mut index, Item {
            id: "media-source://one", title: "Family", media_type: "directory", can_expand: true, can_play: false,
        }).unwrap();
        scanner.end_directory::<Error>().unwrap();
        scanner.next_directory(&mut index, &mut output).unwrap();
        scanner.item(&mut index, Item {
            id: "media-source://two", title: "Holiday", media_type: "directory", can_expand: true, can_play: false,
        }).unwrap();
        assert_eq!(index.child(0, 0), Some((1, "Family")));
        assert_eq!(index.child(1, 0), Some((2, "Holiday")));
        assert_eq!(index.child(0, 1), None);
        assert_eq!(index.child(3, 0), None);
    }

    #[test]
    fn image_titles_are_bounded_sanitized_and_follow_unique_ids() {
        let mut index = Index::default();
        index.add_image_named("media-source://one", "first\nphoto.jpg").unwrap();
        index.add_image_named("media-source://one", "duplicate.jpg").unwrap();
        index.add_image_named("media-source://two", "").unwrap();
        index.add_image_named("media-source://three", &"ä".repeat(100)).unwrap();
        assert_eq!(index.image_title(0), Some("first photo.jpg"));
        assert_eq!(index.image_title(1), Some("(unnamed image)"));
        assert_eq!(index.image_title(2).unwrap(), "ä".repeat(64));
        assert_eq!(index.image_title(3), None);
        index.reset().unwrap();
        assert_eq!(index.image_title(0), None);
    }

    #[test]
    fn stores_the_full_protocol_limits_without_losing_traversal_order() {
        let mut index = Index::default();
        for n in 0..MAX_MEDIA_DIRECTORIES {
            index.add_directory(&format!("media-source://folder/{n}")).unwrap();
        }
        for n in 0..MAX_MEDIA_IMAGES {
            index.add_image(&format!("media-source://image/{n}")).unwrap();
        }
        index.add_image("media-source://image/0").unwrap();
        assert_eq!(index.image_count(), MAX_MEDIA_IMAGES);
        assert_eq!(index.image(0), Some("media-source://image/0"));
        assert_eq!(index.image(MAX_MEDIA_IMAGES - 1), Some("media-source://image/4095"));
        assert_eq!(index.add_image("media-source://extra"), Err(Error::TooMany));
        assert_eq!(index.add_directory("media-source://extra"), Err(Error::TooMany));
        let mut output = [0; 1024];
        let length = index.pop_directory(&mut output).unwrap().unwrap();
        assert_eq!(&output[..length], b"media-source://folder/127");
        assert!(index.has_directory("media-source://folder/127").unwrap());
        index.reset().unwrap();
        assert_eq!(index.image_count(), 0);
        assert_eq!(index.pop_directory(&mut output), Ok(None));
    }

    #[test]
    fn failed_pop_and_duplicates_do_not_consume_or_requeue_directories() {
        let mut index = Index::default();
        index.add_directory("media-source://root").unwrap();
        index.add_directory("media-source://root").unwrap();
        assert_eq!(index.pop_directory(&mut [0; 1]), Err(Error::TooSmall));
        let mut output = [0; 32];
        assert_eq!(index.pop_directory(&mut output), Ok(Some(19)));
        assert_eq!(index.pop_directory(&mut output), Ok(None));
        assert_eq!(index.add_image("invalid"), Err(Error::Invalid));
    }

    #[test]
    fn scanner_deduplicates_an_index_before_publication() {
        let mut index = Index::default();
        let mut scanner = Scanner::start(&mut index, "media-source://root").unwrap();
        scanner.next_directory(&mut index, &mut [0; 128]).unwrap();
        for id in ["media-source://b", "media-source://a", "media-source://b"] {
            scanner.item(&mut index, Item {
                id, title: "", media_type: "image/png", can_expand: false, can_play: true,
            }).unwrap();
        }
        scanner.end_directory::<Error>().unwrap();
        assert_eq!(scanner.next_directory(&mut index, &mut [0; 128]), Ok(None));
        assert_eq!(scanner.image_count(), Some(2));
        assert_eq!((index.image(0), index.image(1)), (Some("media-source://b"), Some("media-source://a")));
    }
}
