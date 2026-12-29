//! Service-owned media traversal and bounded entity discovery.

use alloc::{string::String, vec::Vec};
use esp32os_app::Error;
use hati_core::{
    gallery::MAX_MEDIA_ID_BYTES,
    gallery_index,
    ha_discovery_cache::{Category, Manifest},
    gallery_media_json::{self, Input},
    gallery_scan::{self, Scanner},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Scanning,
    Ready(usize),
    Failed(Error),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Browse(&'a str),
    Cameras,
    Energy,
}

enum EntityKind {
    Cameras,
    Switches,
    Climates,
    Sensors,
    MediaPlayers,
    OtherEntities,
    Energy,
}

pub struct Catalog {
    index: gallery_index::Index,
    scanner: Scanner,
    directory: Option<String>,
    pending: Option<u64>,
    status: Status,
    browsing: bool,
    ancestors: Vec<String>,
    entities: Option<Vec<gallery_media_json::EntityChoice>>,
    entity_kind: EntityKind,
    cached: Option<Manifest>,
}

fn scan_error(error: gallery_scan::Error<gallery_index::Error>) -> Error {
    match error {
        gallery_scan::Error::TooManyDirectories
        | gallery_scan::Error::TooManyImages
        | gallery_scan::Error::Store(gallery_index::Error::TooMany) => Error::MEDIA_TOO_LARGE,
        gallery_scan::Error::Store(gallery_index::Error::NoMemory) => Error(-30),
        _ => Error::INVALID,
    }
}

impl Catalog {
    pub fn start(root: &str) -> Result<Self, Error> {
        let mut index = gallery_index::Index::default();
        let scanner = Scanner::start(&mut index, root).map_err(scan_error)?;
        Ok(Self {
            index,
            scanner,
            directory: None,
            pending: None,
            status: Status::Scanning,
            browsing: false,
            ancestors: Vec::new(),
            entities: None,
            entity_kind: EntityKind::Cameras,
            cached: None,
        })
    }

    pub fn browse(root: &str) -> Result<Self, Error> {
        let mut index = gallery_index::Index::default();
        let scanner = Scanner::start_folders(&mut index, root).map_err(scan_error)?;
        Ok(Self {
            index,
            scanner,
            directory: None,
            pending: None,
            status: Status::Scanning,
            browsing: true,
            ancestors: Vec::new(),
            entities: None,
            entity_kind: EntityKind::Cameras,
            cached: None,
        })
    }

    pub fn cameras() -> Result<Self, Error> {
        let mut catalog = Self::start("media-source://")?;
        catalog.entities = Some(Vec::new());
        Ok(catalog)
    }

    pub fn switches() -> Result<Self, Error> {
        let mut catalog = Self::cameras()?;
        catalog.entity_kind = EntityKind::Switches;
        Ok(catalog)
    }

    pub fn climates() -> Result<Self, Error> {
        let mut catalog = Self::cameras()?;
        catalog.entity_kind = EntityKind::Climates;
        Ok(catalog)
    }

    pub fn sensors() -> Result<Self, Error> {
        let mut catalog = Self::cameras()?;
        catalog.entity_kind = EntityKind::Sensors;
        Ok(catalog)
    }

    pub fn media_players() -> Result<Self, Error> {
        let mut catalog = Self::cameras()?;
        catalog.entity_kind = EntityKind::MediaPlayers;
        Ok(catalog)
    }

    pub fn other_entities() -> Result<Self, Error> {
        let mut catalog = Self::cameras()?;
        catalog.entity_kind = EntityKind::OtherEntities;
        Ok(catalog)
    }

    pub fn energy() -> Result<Self, Error> {
        let mut catalog = Self::cameras()?;
        catalog.entity_kind = EntityKind::Energy;
        Ok(catalog)
    }

    pub fn is_energy_catalog(&self) -> bool {
        self.entities.is_some() && matches!(self.entity_kind, EntityKind::Energy)
    }

    pub fn ingest_energy(&mut self, id: u64, message: &[u8]) -> Result<(), Error> {
        self.received(id)?;
        let result = (|| {
            let (success, preferences) = hati_core::ha_energy::result(message, id)
                .map_err(|_| Error::INVALID)?.ok_or(Error::INVALID)?;
            if !success { return Err(Error::IO); }
            let sources = hati_core::energy::sources(&preferences).map_err(|_| Error::INVALID)?;
            let mut entities = Vec::new();
            entities.try_reserve_exact(sources.len() + 1).map_err(|_| Error(-30))?;
            if sources.iter().any(|source| source.electricity)
                && !sources.iter().any(|source| source.id == "consumption_total") {
                entities.push(gallery_media_json::EntityChoice {
                    id: String::from("consumption_total"), name: String::from("House consumed"),
                });
            }
            for source in sources {
                entities.push(gallery_media_json::EntityChoice { name: source.id.clone(), id: source.id });
            }
            self.status = Status::Ready(entities.len());
            self.entities = Some(entities);
            Ok(())
        })();
        if let Err(error) = result { self.fail(error); }
        result
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn owns_reply(&self, id: u64) -> bool {
        self.pending == Some(id)
    }

    pub fn pending(&self) -> Option<u64> {
        self.pending
    }

    pub fn received(&mut self, id: u64) -> Result<(), Error> {
        if self.pending != Some(id) { return Err(Error::INVALID); }
        self.pending = None;
        Ok(())
    }

    pub fn is_sensor_catalog(&self) -> bool {
        self.entities.is_some() && matches!(self.entity_kind, EntityKind::Sensors)
    }

    pub fn cache_category(&self) -> Option<Category> {
        self.entities.as_ref()?;
        Some(match self.entity_kind {
            EntityKind::Cameras => Category::Cameras,
            EntityKind::Switches => Category::Switches,
            EntityKind::Climates => Category::Climates,
            EntityKind::Sensors => Category::Sensors,
            EntityKind::MediaPlayers => Category::MediaPlayers,
            EntityKind::OtherEntities => Category::OtherEntities,
            EntityKind::Energy => return None,
        })
    }

    pub fn cached(&self) -> Option<(&Manifest, Category)> {
        Some((self.cached.as_ref()?, self.cache_category()?))
    }

    pub fn set_cached(&mut self, manifest: Manifest) -> Result<(), Error> {
        let category = self.cache_category().ok_or(Error::INVALID)?;
        self.pending = None;
        self.status = if manifest.overflowed(category) {
            Status::Failed(Error::MEDIA_TOO_LARGE)
        } else {
            Status::Ready(manifest.count(category))
        };
        self.cached = Some(manifest);
        Ok(())
    }

    pub fn fail_cache(&mut self, error: Error) {
        self.fail(error);
    }

    fn fail(&mut self, error: Error) {
        self.scanner.cancel();
        self.index = gallery_index::Index::default();
        self.directory = None;
        self.pending = None;
        self.status = Status::Failed(error);
    }

    /// Queue at most one directory. A busy shared socket is retried.
    pub fn advance(&mut self, mut queue: impl FnMut(Request<'_>) -> Result<u64, i32>) {
        if self.status != Status::Scanning || self.pending.is_some() {
            return;
        }
        if self.entities.is_some() {
            match queue(if self.is_energy_catalog() { Request::Energy } else { Request::Cameras }) {
                Ok(id) if id >= 2 => self.pending = Some(id),
                Ok(_) => self.fail(Error::INVALID),
                Err(code) if code == Error::BUSY.0 => {}
                Err(code) => self.fail(Error(code)),
            }
            return;
        }
        if self.directory.is_none() {
            let mut bytes = [0; MAX_MEDIA_ID_BYTES];
            let length = match self.scanner.next_directory(&mut self.index, &mut bytes) {
                Ok(Some(length)) => length,
                Ok(None) => {
                    self.status = match self.scanner.image_count() {
                        Some(count) => Status::Ready(count),
                        None => Status::Failed(Error::INVALID),
                    };
                    return;
                }
                Err(error) => {
                    self.fail(scan_error(error));
                    return;
                }
            };
            let Ok(value) = core::str::from_utf8(&bytes[..length]) else {
                self.fail(Error::INVALID);
                return;
            };
            let mut directory = String::new();
            if directory.try_reserve_exact(value.len()).is_err() {
                self.fail(Error(-30));
                return;
            }
            directory.push_str(value);
            self.directory = Some(directory);
        }
        let Some(directory) = self.directory.as_deref() else {
            self.fail(Error::INVALID);
            return;
        };
        let request_id = if self.browsing && directory == "media-source://" { "" } else { directory };
        match queue(Request::Browse(request_id)) {
            Ok(id) if id >= 2 => {
                self.pending = Some(id);
                self.directory = None;
            }
            Ok(_) => self.fail(Error::INVALID),
            Err(code) if code == Error::BUSY.0 => {}
            Err(code) => self.fail(Error(code)),
        }
    }

    pub fn ingest<I: Input<Error = Error>>(&mut self, id: u64, input: &mut I) -> Result<(), Error> {
        if !self.owns_reply(id) {
            return Err(Error::INVALID);
        }
        if self.entities.is_some() {
            self.pending = None;
            let entities = match self.entity_kind {
                EntityKind::Cameras => gallery_media_json::cameras(input, id),
                EntityKind::Switches => gallery_media_json::switches(input, id),
                EntityKind::Climates => gallery_media_json::climates(input, id),
                EntityKind::Sensors => gallery_media_json::sensors(input, id),
                EntityKind::MediaPlayers => gallery_media_json::media_players(input, id),
                EntityKind::OtherEntities => gallery_media_json::other_entities(input, id),
                EntityKind::Energy => Err(gallery_media_json::Error::Invalid),
            };
            return match entities {
                Ok(entities) => {
                    self.status = Status::Ready(entities.len());
                    self.entities = Some(entities);
                    Ok(())
                }
                Err(error) => {
                    let error = match error {
                        gallery_media_json::Error::Input(error) => error,
                        gallery_media_json::Error::TooLarge => Error::MEDIA_TOO_LARGE,
                        gallery_media_json::Error::NoMemory => Error(-30),
                        gallery_media_json::Error::RemoteFailure => Error::IO,
                        _ => Error::INVALID,
                    };
                    self.fail(error);
                    Err(error)
                }
            };
        }
        let result = gallery_media_json::browse(input, &mut self.scanner, &mut self.index, id);
        self.pending = None;
        match result {
            Ok(()) => {
                if self.scanner.finished() {
                    self.status = Status::Ready(self.scanner.image_count().ok_or(Error::INVALID)?);
                }
                Ok(())
            }
            Err(error) => {
                let error = match error {
                    gallery_media_json::Error::Input(error) => error,
                    gallery_media_json::Error::Scan(error) => scan_error(error),
                    gallery_media_json::Error::TooLarge => Error::MEDIA_TOO_LARGE,
                    gallery_media_json::Error::NoMemory => Error(-30),
                    gallery_media_json::Error::RemoteFailure => Error::IO,
                    gallery_media_json::Error::Invalid => Error::INVALID,
                };
                self.fail(error);
                Err(error)
            }
        }
    }

    pub fn image(&self, index: usize) -> Option<&str> {
        matches!(self.status, Status::Ready(_)).then(|| self.index.image(index)).flatten()
    }

    pub fn image_title(&self, index: usize) -> Result<&str, Error> {
        match self.status {
            Status::Scanning => return Err(Error::BUSY),
            Status::Failed(error) => return Err(error),
            Status::Ready(_) => {}
        }
        if let Some(entities) = &self.entities {
            entities.get(index).map(|entity| entity.id.as_str()).ok_or(Error::INVALID)
        } else {
            self.index.image_title(index).ok_or(Error::INVALID)
        }
    }

    pub fn entity_name(&self, index: usize) -> Result<&str, Error> {
        self.image_title(index)?;
        let entity = self.entities.as_ref().and_then(|entities| entities.get(index)).ok_or(Error::INVALID)?;
        Ok(if entity.name.trim().is_empty() { &entity.id } else { entity.name.trim() })
    }

    pub fn location(&self) -> Result<&str, Error> {
        if !self.browsing {
            return Err(Error::INVALID);
        }
        match self.status {
            Status::Scanning => return Err(Error::BUSY),
            Status::Failed(error) => return Err(error),
            Status::Ready(_) => {}
        }

        self.index.directory(0).ok_or(Error::INVALID)
    }

    pub fn child(&self, directory: usize, index: usize) -> Result<Option<(usize, &str)>, Error> {
        match self.status {
            Status::Scanning => return Err(Error::BUSY),
            Status::Failed(error) => return Err(error),
            Status::Ready(_) => {}
        }
        self.index.directory(directory).ok_or(Error::INVALID)?;
        Ok(self.index.child(directory, index))
    }

    pub fn rebase(&mut self, directory: usize) -> Result<(), Error> {
        match self.status {
            Status::Scanning => return Err(Error::BUSY),
            Status::Failed(error) => return Err(error),
            Status::Ready(_) => {}
        }
        let root = self.index.directory(directory).ok_or(Error::INVALID)?;
        *self = Self::start(root)?;
        Ok(())
    }

    pub fn enter(&mut self, directory: usize) -> Result<(), Error> {
        if !self.browsing {
            return Err(Error::INVALID);
        }
        match self.status {
            Status::Scanning => return Err(Error::BUSY),
            Status::Failed(error) => return Err(error),
            Status::Ready(_) => {}
        }
        if directory == 0 {
            return Err(Error::INVALID);
        }
        if self.ancestors.len() >= hati_core::gallery::MAX_MEDIA_DIRECTORIES - 1 {
            return Err(Error::MEDIA_TOO_LARGE);
        }
        let child = self.index.directory(directory).ok_or(Error::INVALID)?;
        let mut next = Self::browse(child)?;
        let root = self.index.directory(0).ok_or(Error::INVALID)?;
        let mut parent = String::new();
        parent.try_reserve_exact(root.len()).map_err(|_| Error(-30))?;
        parent.push_str(root);
        self.ancestors.try_reserve(1).map_err(|_| Error(-30))?;
        self.ancestors.push(parent);
        next.ancestors = core::mem::take(&mut self.ancestors);
        *self = next;
        Ok(())
    }

    pub fn up(&mut self) -> Result<(), Error> {
        if !self.browsing {
            return Err(Error::INVALID);
        }
        match self.status {
            Status::Scanning => return Err(Error::BUSY),
            Status::Failed(error) => return Err(error),
            Status::Ready(_) => {}
        }
        let parent = self.ancestors.last().ok_or(Error::INVALID)?;
        let mut next = Self::browse(parent)?;
        self.ancestors.pop();
        next.ancestors = core::mem::take(&mut self.ancestors);
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, vec::Vec};

    struct Bytes<'a>(&'a [u8]);
    impl Input for Bytes<'_> {
        type Error = Error;
        fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
            let count = output.len().min(self.0.len()).min(7);
            output[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    #[test]
    fn folder_browser_does_not_scan_unopened_descendants() {
        let mut catalog = Catalog::browse("media-source://root").unwrap();
        catalog.advance(|_| Ok(2));
        let root = br#"{"id":2,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://large","title":"Large","media_content_type":"directory","can_expand":true,"can_play":false}]}}"#;
        catalog.ingest(2, &mut Bytes(root)).unwrap();
        assert_eq!(catalog.status(), Status::Ready(0));
        assert_eq!(catalog.child(0, 0), Ok(Some((1, "Large"))));
        catalog.advance(|_| panic!("an unopened descendant must not be scanned"));
    }

    #[test]
    fn camera_catalog_publishes_only_camera_ids_after_a_complete_matching_reply() {
        let mut catalog = Catalog::cameras().unwrap();
        catalog.advance(|request| {
            assert_eq!(request, Request::Cameras);
            Ok(9)
        });
        assert_eq!(catalog.image_title(0), Err(Error::BUSY));
        let states = br#"{"id":9,"type":"result","success":true,"result":[{"entity_id":"sensor.private","state":"secret"},{"entity_id":"camera.front"},{"entity_id":"camera.back"}]}"#;
        catalog.ingest(9, &mut Bytes(states)).unwrap();
        assert_eq!(catalog.status(), Status::Ready(2));
        assert_eq!(catalog.image_title(0), Ok("camera.front"));
        assert_eq!(catalog.image_title(1), Ok("camera.back"));
        assert_eq!(catalog.image_title(2), Err(Error::INVALID));
        assert_eq!(catalog.image(0), None);

        let mut failed = Catalog::cameras().unwrap();
        failed.advance(|_| Ok(10));
        assert_eq!(
            failed.ingest(
                10,
                &mut Bytes(br#"{"id":10,"type":"result","success":true,"result":[{"entity_id":"camera.front"}"#)
            ),
            Err(Error::INVALID)
        );
        assert_eq!(failed.status(), Status::Failed(Error::INVALID));
        assert_eq!(failed.image_title(0), Err(Error::INVALID));
    }

    #[test]
    fn browser_lists_home_assistant_media_sources_at_root() {
        let mut catalog = Catalog::browse("media-source://").unwrap();
        catalog.advance(|root| {
            assert_eq!(root, Request::Browse(""));
            Ok(2)
        });
        let root = br#"{"type":"result","id":2,"success":true,"result":{"children":[{"media_content_id":"media-source://media_source","title":"My media","media_content_type":"app","can_expand":true},{"media_content_id":"media-source://synology_photos","title":"Synology Photos","media_content_type":"app","can_expand":true}]}}"#;
        catalog.ingest(2, &mut Bytes(root)).unwrap();
        assert_eq!(catalog.child(0, 0), Ok(Some((1, "My media"))));
        assert_eq!(catalog.child(0, 1), Ok(Some((2, "Synology Photos"))));
        catalog.enter(2).unwrap();
        catalog.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://synology_photos"));
            Ok(3)
        });
    }

    #[test]
    fn virtual_root_requests_empty_id_and_navigation_preserves_location() {
        let mut catalog = Catalog::browse("media-source://").unwrap();
        assert_eq!(catalog.location(), Err(Error::BUSY));
        catalog.advance(|id| {
            assert_eq!(id, Request::Browse(""));
            let request = hati_core::gallery::media_request(2, hati_core::gallery::MediaRequest::Browse, "").unwrap();
            assert!(request.contains(r#""media_content_id":"""#));
            Ok(2)
        });
        let root = br#"{"id":2,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://source/folder","title":"Folder","can_expand":true}]}}"#;
        catalog.ingest(2, &mut Bytes(root)).unwrap();
        assert_eq!(catalog.location(), Ok("media-source://"));
        catalog.enter(1).unwrap();
        assert_eq!(catalog.location(), Err(Error::BUSY));
        catalog.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://source/folder"));
            Ok(3)
        });
        catalog.ingest(3, &mut Bytes(br#"{"id":3,"type":"result","success":true,"result":{"children":[]}}"#)).unwrap();
        assert_eq!(catalog.location(), Ok("media-source://source/folder"));
        catalog.up().unwrap();
        assert_eq!(catalog.location(), Err(Error::BUSY));
        catalog.advance(|id| {
            assert_eq!(id, Request::Browse(""));
            Ok(4)
        });
        catalog.ingest(4, &mut Bytes(br#"{"id":4,"type":"result","success":true,"result":{"children":[]}}"#)).unwrap();
        assert_eq!(catalog.location(), Ok("media-source://"));
        let mut recursive = Catalog::start("media-source://").unwrap();
        assert_eq!(recursive.location(), Err(Error::INVALID));
        recursive.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://"));
            Ok(5)
        });
    }

    #[test]
    fn browsing_large_library_limits_only_the_current_folder() {
        let mut catalog = Catalog::browse("media-source://root").unwrap();
        catalog.advance(|_| Ok(2));
        let mut root = String::from(r#"{"id":2,"type":"result","success":true,"result":{"children":["#);
        for index in 0..127 {
            if index != 0 {
                root.push(',');
            }
            root.push_str(&format!(r#"{{"media_content_id":"media-source://dir{index}","title":"Folder {index}","media_content_type":"directory","can_expand":true,"can_play":false}}"#));
        }
        for index in 0..4100 {
            root.push_str(&format!(r#",{{"media_content_id":"media-source://image{index}","title":"photo.jpg","media_content_type":"image/jpeg","can_expand":false,"can_play":true}}"#));
        }
        root.push_str("]}}");
        catalog.ingest(2, &mut Bytes(root.as_bytes())).unwrap();
        assert_eq!(catalog.status(), Status::Ready(0));
        assert_eq!(catalog.child(0, 126), Ok(Some((127, "Folder 126"))));
        assert_eq!(catalog.child(0, 127), Ok(None));
        catalog.enter(127).unwrap();
        let mut requested = String::new();
        catalog.advance(|id| {
            let Request::Browse(id) = id else { panic!("expected browse") };
            requested.push_str(id);
            Ok(3)
        });
        assert_eq!(requested, "media-source://dir126");
        catalog.ingest(3, &mut Bytes(br#"{"id":3,"type":"result","success":true,"result":{"children":[]}}"#)).unwrap();
        assert_eq!(catalog.child(0, 0), Ok(None));
        catalog.up().unwrap();
        catalog.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://root"));
            Ok(4)
        });
        let empty = br#"{"id":4,"type":"result","success":true,"result":{"children":[]}}"#;
        catalog.ingest(4, &mut Bytes(empty)).unwrap();
        assert_eq!(catalog.up(), Err(Error::INVALID));
        assert_eq!(catalog.enter(1), Err(Error::INVALID));
        catalog.rebase(0).unwrap();
        assert_eq!(catalog.status(), Status::Scanning);
    }

    #[test]
    fn traverses_privately_and_retries_busy_requests() {
        let mut catalog = Catalog::start("media-source://root").unwrap();
        catalog.advance(|_| Err(Error::BUSY.0));
        assert_eq!(catalog.status(), Status::Scanning);
        let mut requested = Vec::new();
        catalog.advance(|id| {
            let Request::Browse(id) = id else { panic!("expected browse") };
            requested.push(String::from(id));
            Ok(2)
        });
        assert_eq!(requested, ["media-source://root"]);
        let result = br#"{"id":2,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://dir","title":"dir","media_content_type":"directory","can_expand":true,"can_play":false},{"media_content_id":"media-source://one","title":"one.jpg","media_content_type":"image/jpeg","can_expand":false,"can_play":true}]}}"#;
        catalog.ingest(2, &mut Bytes(result)).unwrap();
        assert_eq!(catalog.image(0), None);
        catalog.advance(|id| {
            let Request::Browse(id) = id else { panic!("expected browse") };
            requested.push(String::from(id));
            Ok(3)
        });
        assert_eq!(requested[1], "media-source://dir");
        let result = br#"{"id":3,"type":"result","success":true,"result":{"children":[{"media_content_id":"media-source://one","title":"one.jpg","media_content_type":"image/jpeg","can_expand":false,"can_play":true}]}}"#;
        catalog.ingest(3, &mut Bytes(result)).unwrap();
        catalog.advance(|_| panic!("scan was complete"));
        assert_eq!(catalog.status(), Status::Ready(1));
        assert_eq!(catalog.image(0), Some("media-source://one"));
    }

    #[test]
    fn malformed_or_stale_replies_never_publish_a_partial_catalog() {
        let mut catalog = Catalog::start("media-source://root").unwrap();
        catalog.advance(|_| Ok(2));
        assert_eq!(catalog.ingest(3, &mut Bytes(b"{}")), Err(Error::INVALID));
        assert!(catalog.owns_reply(2));
        let invalid = format!(r#"{{"id":3,"type":"result","success":true,"result":{{"children":[]}}}}"#);
        assert_eq!(catalog.ingest(2, &mut Bytes(invalid.as_bytes())), Err(Error::INVALID));
        assert_eq!(catalog.status(), Status::Failed(Error::INVALID));
        assert_eq!(catalog.image(0), None);
        catalog.advance(|_| panic!("failed scan must not restart"));
    }
}
