//! Bounded traversal of Home Assistant media folders.
//!
//! The caller supplies storage so the image index need not fit in an eapp heap.
//! Do not publish the index until `finished` is true.

use crate::gallery::{self, MAX_MEDIA_DIRECTORIES, MAX_MEDIA_IMAGES};

/// Stores the pending directory stack and deduplicated IDs. Implementations
/// must not remove IDs from their seen sets when popping the pending stack.
pub trait Store {
    type Error;
    fn reset(&mut self) -> Result<(), Self::Error>;
    fn has_directory(&self, id: &str) -> Result<bool, Self::Error>;
    fn has_image(&self, id: &str) -> Result<bool, Self::Error>;
    fn add_directory(&mut self, id: &str) -> Result<(), Self::Error>;
    fn add_directory_named(&mut self, id: &str, _title: &str) -> Result<(), Self::Error> {
        self.add_directory(id)
    }
    fn add_image(&mut self, id: &str) -> Result<(), Self::Error>;
    fn add_image_named(&mut self, id: &str, _title: &str) -> Result<(), Self::Error> {
        self.add_image(id)
    }
    /// Pop a directory into `output`, returning its UTF-8 byte length.
    fn pop_directory(&mut self, output: &mut [u8]) -> Result<Option<usize>, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Invalid,
    TooManyDirectories,
    TooManyImages,
    Store(E),
}

pub struct Item<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub media_type: &'a str,
    pub can_expand: bool,
    pub can_play: bool,
}

pub struct Scanner {
    directories: usize,
    images: usize,
    active: bool,
    finished: bool,
    failed: bool,
    folders_only: bool,
}

impl Scanner {
    pub fn start<S: Store>(store: &mut S, root: &str) -> Result<Self, Error<S::Error>> {
        if !gallery::valid_media_id(root) { return Err(Error::Invalid); }
        store.reset().map_err(Error::Store)?;
        store.add_directory(root).map_err(Error::Store)?;
        Ok(Self { directories: 1, images: 0, active: false, finished: false, failed: false, folders_only: false })
    }

    /// Browse only the immediate folders, without indexing images or descendants.
    pub fn start_folders<S: Store>(store: &mut S, root: &str) -> Result<Self, Error<S::Error>> {
        let mut scanner = Self::start(store, root)?;
        scanner.folders_only = true;
        Ok(scanner)
    }

    fn fail<E>(&mut self, error: Error<E>) -> Error<E> {
        self.failed = true;
        error
    }

    /// Start the next browse request, or return `None` when traversal ends.
    pub fn next_directory<S: Store>(&mut self, store: &mut S, output: &mut [u8]) -> Result<Option<usize>, Error<S::Error>> {
        if self.failed || self.active { return Err(self.fail(Error::Invalid)); }
        if self.finished { return Ok(None); }
        let length = match store.pop_directory(output) {
            Ok(length) => length,
            Err(error) => return Err(self.fail(Error::Store(error))),
        };
        let Some(length) = length else {
            self.finished = true;
            return Ok(None);
        };
        let valid = output.get(..length)
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .is_some_and(gallery::valid_media_id);
        if !valid { return Err(self.fail(Error::Invalid)); }
        self.active = true;
        Ok(Some(length))
    }

    /// Process one fully validated child of the active browse response.
    pub fn item<S: Store>(&mut self, store: &mut S, item: Item<'_>) -> Result<(), Error<S::Error>> {
        let title = item.title;
        self.item_named(store, item, title)
    }

    pub fn item_named<S: Store>(&mut self, store: &mut S, item: Item<'_>, title: &str) -> Result<(), Error<S::Error>> {
        if self.failed || !self.active || !gallery::valid_media_id(item.id) {
            return Err(self.fail(Error::Invalid));
        }
        if item.can_expand {
            let exists = match store.has_directory(item.id) {
                Ok(exists) => exists,
                Err(error) => return Err(self.fail(Error::Store(error))),
            };
            if !exists {
                if self.directories == MAX_MEDIA_DIRECTORIES { return Err(self.fail(Error::TooManyDirectories)); }
                if let Err(error) = store.add_directory_named(item.id, title) { return Err(self.fail(Error::Store(error))); }
                self.directories += 1;
            }
        }
        let image = !self.folders_only && item.can_play && (matches!(item.media_type, "image/jpeg" | "image/png" | "image/gif")
            || gallery::image_extension(item.title) || gallery::image_extension(item.id));
        if image {
            let exists = match store.has_image(item.id) {
                Ok(exists) => exists,
                Err(error) => return Err(self.fail(Error::Store(error))),
            };
            if !exists {
                if self.images == MAX_MEDIA_IMAGES { return Err(self.fail(Error::TooManyImages)); }
                if let Err(error) = store.add_image_named(item.id, title) { return Err(self.fail(Error::Store(error))); }
                self.images += 1;
            }
        }
        Ok(())
    }

    /// Call only after the whole browse message has been validated.
    pub fn end_directory<E>(&mut self) -> Result<(), Error<E>> {
        if self.failed || !self.active { return Err(self.fail(Error::Invalid)); }
        self.active = false;
        if self.folders_only { self.finished = true; }
        Ok(())
    }

    /// Discard this scan after a failed, cancelled, or malformed response.
    pub fn cancel(&mut self) {
        self.failed = true;
    }

    pub fn finished(&self) -> bool {
        self.finished && !self.failed
    }

    pub fn image_count(&self) -> Option<usize> {
        self.finished().then_some(self.images)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeSet, format, string::{String, ToString}, vec::Vec};

    #[derive(Default)]
    struct Memory {
        directories: BTreeSet<String>,
        images: BTreeSet<String>,
        pending: Vec<String>,
    }

    impl Store for Memory {
        type Error = ();
        fn reset(&mut self) -> Result<(), ()> {
            self.directories.clear();
            self.images.clear();
            self.pending.clear();
            Ok(())
        }
        fn has_directory(&self, id: &str) -> Result<bool, ()> { Ok(self.directories.contains(id)) }
        fn has_image(&self, id: &str) -> Result<bool, ()> { Ok(self.images.contains(id)) }
        fn add_directory(&mut self, id: &str) -> Result<(), ()> {
            self.directories.insert(id.to_string());
            self.pending.push(id.to_string());
            Ok(())
        }
        fn add_image(&mut self, id: &str) -> Result<(), ()> {
            self.images.insert(id.to_string());
            Ok(())
        }
        fn pop_directory(&mut self, output: &mut [u8]) -> Result<Option<usize>, ()> {
            let Some(id) = self.pending.pop() else { return Ok(None) };
            let target = output.get_mut(..id.len()).ok_or(())?;
            target.copy_from_slice(id.as_bytes());
            Ok(Some(id.len()))
        }
    }

    fn item(id: &str, expand: bool, play: bool) -> Item<'_> {
        Item { id, title: "", media_type: "image/png", can_expand: expand, can_play: play }
    }

    #[test]
    fn traverses_deduplicates_and_requires_complete_responses() {
        let mut store = Memory::default();
        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        let mut output = [0; 1024];
        let len = scan.next_directory(&mut store, &mut output).unwrap().unwrap();
        assert_eq!(&output[..len], b"media-source://root");
        scan.item(&mut store, item("media-source://folder", true, false)).unwrap();
        scan.item(&mut store, item("media-source://folder", true, false)).unwrap();
        scan.item(&mut store, item("media-source://picture", false, true)).unwrap();
        assert_eq!(scan.image_count(), None);
        scan.end_directory::<()>().unwrap();
        assert!(scan.next_directory(&mut store, &mut output).unwrap().is_some());
        scan.item(&mut store, item("media-source://root", true, false)).unwrap();
        scan.item(&mut store, item("media-source://picture", false, true)).unwrap();
        scan.end_directory::<()>().unwrap();
        assert_eq!(scan.next_directory(&mut store, &mut output), Ok(None));
        assert_eq!(scan.image_count(), Some(1));
    }

    #[test]
    fn limits_fail_closed_at_the_exact_boundaries() {
        let mut store = Memory::default();
        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        scan.next_directory(&mut store, &mut [0; 1024]).unwrap();
        for i in 0..MAX_MEDIA_IMAGES {
            scan.item(&mut store, item(&format!("media-source://photo/{i}"), false, true)).unwrap();
        }
        scan.end_directory::<()>().unwrap();
        assert_eq!(scan.next_directory(&mut store, &mut [0; 1024]), Ok(None));
        assert_eq!(scan.image_count(), Some(MAX_MEDIA_IMAGES));

        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        scan.next_directory(&mut store, &mut [0; 1024]).unwrap();
        for i in 0..MAX_MEDIA_IMAGES {
            scan.item(&mut store, item(&format!("media-source://photo/{i}"), false, true)).unwrap();
        }
        assert_eq!(scan.item(&mut store, item("media-source://extra", false, true)), Err(Error::TooManyImages));
        assert_eq!(scan.image_count(), None);
        assert_eq!(scan.end_directory::<()>(), Err(Error::Invalid));

        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        scan.next_directory(&mut store, &mut [0; 1024]).unwrap();
        for i in 1..MAX_MEDIA_DIRECTORIES {
            scan.item(&mut store, item(&format!("media-source://folder/{i}"), true, false)).unwrap();
        }
        scan.end_directory::<()>().unwrap();
        for _ in 1..MAX_MEDIA_DIRECTORIES {
            assert!(scan.next_directory(&mut store, &mut [0; 1024]).unwrap().is_some());
            scan.end_directory::<()>().unwrap();
        }
        assert_eq!(scan.next_directory(&mut store, &mut [0; 1024]), Ok(None));
        assert_eq!(scan.image_count(), Some(0));

        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        scan.next_directory(&mut store, &mut [0; 1024]).unwrap();
        for i in 1..MAX_MEDIA_DIRECTORIES {
            scan.item(&mut store, item(&format!("media-source://folder/{i}"), true, false)).unwrap();
        }
        assert_eq!(scan.item(&mut store, item("media-source://extra", true, false)), Err(Error::TooManyDirectories));
        assert_eq!(scan.image_count(), None);
    }

    #[test]
    fn cancellation_and_invalid_items_never_publish_partial_results() {
        let mut store = Memory::default();
        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        scan.next_directory(&mut store, &mut [0; 1024]).unwrap();
        scan.item(&mut store, item("media-source://one", false, true)).unwrap();
        scan.cancel();
        assert_eq!(scan.image_count(), None);
        assert_eq!(scan.end_directory::<()>(), Err(Error::Invalid));

        let mut scan = Scanner::start(&mut store, "media-source://root").unwrap();
        scan.next_directory(&mut store, &mut [0; 1024]).unwrap();
        assert_eq!(scan.item(&mut store, item("https://untrusted", true, true)), Err(Error::Invalid));
        assert_eq!(scan.image_count(), None);
    }
}
