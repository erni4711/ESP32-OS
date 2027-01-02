//! Independent Gallery lease and result inbox on the shared HA session.

use crate::{
    gallery_catalog::{Catalog, Request, Status},
    gallery_fetch::Fetch,
    ha_session::{DiscoveryStream, Session, Socket, StreamEvent},
};
use alloc::{borrow::Cow, vec::Vec};
use core::cell::RefCell;
use esp32os_app::{Error, StreamingGet};
use hati_core::{
    desktop_lease::{Lease, LeaseError},
    document_wire, gallery, gallery_media_json, ha, ha_discovery_cache as cache,
    ha_events::{self, Connection, ExternalMessage, Inbox},
};

pub struct MissingSocket;
impl ExternalMessage for MissingSocket {
    fn read(&mut self, _: u32, _: &mut [u8]) -> Result<usize, i32> {
        Err(Error::NO_PEER.0)
    }
    fn acknowledge(&mut self) -> Result<(), i32> {
        Err(Error::NO_PEER.0)
    }
}

#[derive(Clone, Copy)]
struct Pending {
    id: u64,
    owner: u32,
}

struct WebSocketJob {
    id: u64,
    source: [u8; 32],
    plan: cache::WebSocketPlan,
    cancelled: bool,
}

struct RestCacheJob {
    token: u32,
    parser: cache::DeferredRestRefresh,
    started: bool,
}

enum StreamMessage {
    Candidate { parser: cache::WebSocketRefresh, probe: Option<cache::WebSocketRefresh>, raw: Option<Vec<u8>> },
    Expected(cache::WebSocketRefresh),
    UnrelatedResult { parser: cache::WebSocketRefresh, probe: bool },
    UnidentifiedFailure { probe: cache::WebSocketRefresh, raw: Option<Vec<u8>>, code: i32 },
    Other(Vec<u8>),
    Failed(i32),
}

fn cache_error(error: cache::Error<(), crate::StorageError>) -> i32 {
    match error {
        cache::Error::Input(()) => Error::INVALID.0,
        cache::Error::Storage(error) => crate::storage_status(error),
        cache::Error::TooLarge => Error::MEDIA_TOO_LARGE.0,
        cache::Error::NoMemory => -30,
        cache::Error::RemoteFailure => Error::IO.0,
        cache::Error::Invalid => Error::INVALID.0,
    }
}

#[derive(Default)]
pub struct Gallery<'a> {
    lease: Lease,
    inbox: Inbox,
    pending: [Option<Pending>; 8],
    external_deadline: u64,
    catalog: Option<(u32, Catalog)>,
    cached_only: bool,
    cache_validation: Option<(u32, u8, [u8; 32], cache::Validator)>,
    catalog_orphan: Option<u64>,
    next_catalog: u32,
    fetch: Option<(u32, Fetch<StreamingGet<'a>>)>,
    fetch_orphan: Option<u64>,
    next_fetch: u32,
    cache_store: Option<&'a dyn cache::Store<Error = crate::StorageError>>,
    cache: Option<(cache::Manifest, u64)>,
    cache_page: RefCell<Option<(cache::Manifest, cache::Category, usize, Vec<gallery_media_json::EntityChoice>)>>,
    websocket_cache_job: Option<WebSocketJob>,
    rest_cache_job: Option<RestCacheJob>,
    rest_export_owner: Option<u32>,
    rest_export_cancelled: bool,
    stream_message: Option<StreamMessage>,
    stream_flush: bool,
    stream_end: bool,
    cache_failure: Option<i32>,
    states_export_requested: bool,
    #[cfg(feature = "HATI_DEBUG_STATES_SD")]
    websocket_export: crate::ha_websocket_export::Capture<esp32os_app::HatiExport<'a>>,
    #[cfg(feature = "HATI_DEBUG_STATES_SD")]
    websocket_export_published: Option<u32>,
    #[cfg(feature = "HATI_DEBUG_STATES_SD")]
    websocket_export_failure: Option<i32>,
}

impl<'a> Gallery<'a> {
    pub fn configure_cache(&mut self, store: &'a dyn cache::Store<Error = crate::StorageError>) {
        self.cache_store = Some(store);
    }

    pub fn invalidate_cache(&mut self) {
        self.cache = None;
        self.cache_page.get_mut().take();
        self.cache_validation = None;
        if self.cached_only {
            self.catalog = None;
            self.cached_only = false;
        }
    }

    pub fn take_cache_failure(&mut self) -> Option<i32> {
        self.cache_failure.take()
    }

    pub fn take_states_export_request(&mut self) -> bool {
        core::mem::take(&mut self.states_export_requested)
    }

    pub fn owner(&self) -> Option<u32> {
        self.lease.owner()
    }
    pub fn has_external(&self) -> bool {
        self.inbox.has_external()
    }
    pub fn external_expired(&self, now: u64) -> bool {
        self.has_external() && now >= self.external_deadline
    }

    pub fn acquire(&mut self, peer: u32) -> Result<bool, LeaseError> {
        self.lease.acquire(peer)
    }

    pub fn release(&mut self, peer: u32) -> Result<(), i32> {
        self.lease.release(peer).map_err(|error| match error {
            LeaseError::NotOwner => Error::NO_PEER.0,
            _ => Error::INVALID.0,
        })?;
        self.orphan(peer)
    }

    pub fn peer_exit(&mut self, peer: u32) -> Result<(), i32> {
        if self.owner() == Some(peer) {
            self.lease.peer_exit(peer);
            self.orphan(peer)?;
        }
        Ok(())
    }

    fn orphan(&mut self, peer: u32) -> Result<(), i32> {
        self.inbox.discard();
        let result = self.discard_catalog();
        for item in self.pending.iter_mut().flatten().filter(|item| item.owner == peer) {
            item.owner = 0;
        }
        result
    }

    pub fn reset(&mut self) -> Result<(), i32> {
        #[cfg(feature = "HATI_DEBUG_STATES_SD")]
        self.websocket_export.cancel();
        #[cfg(feature = "HATI_DEBUG_STATES_SD")]
        {
            self.websocket_export_failure = None;
            self.websocket_export_published = None;
        }
        self.inbox.clear()?;
        let cleanup = self.discard_fetch();
        self.pending = [None; 8];
        if !self.cached_only { self.catalog = None; }
        self.catalog_orphan = None;
        self.fetch_orphan = None;
        self.websocket_cache_job = None;
        if self.rest_cache_job.take().is_some() && self.rest_export_owner.take().is_some() {
            self.rest_export_cancelled = true;
        }
        self.states_export_requested = false;
        self.stream_message = None;
        self.stream_flush = false;
        self.stream_end = false;
        #[cfg(feature = "HATI_DEBUG_STATES_SD")]
        if let Some(error) = self.websocket_export.take_cleanup_error() { return Err(error); }
        cleanup
    }

    fn discard_fetch(&mut self) -> Result<(), i32> {
        if let Some((_, fetch)) = self.fetch.take() {
            self.fetch_orphan = fetch.pending();
            fetch.release().map_err(|error| error.0)?;
        }
        Ok(())
    }

    fn discard_catalog(&mut self) -> Result<(), i32> {
        let result = self.discard_fetch();
        self.cache_validation = None;
        self.states_export_requested = false;
        if let Some(job) = &mut self.websocket_cache_job { job.cancelled = true; }
        let filtering = self.rest_cache_job.take().is_some();
        if filtering && self.rest_export_owner.is_some_and(|owner| self.catalog.as_ref().is_some_and(|(token, _)| *token == owner)) {
            self.rest_export_owner = None;
            self.rest_export_cancelled = true;
        }
        if let Some((_, catalog)) = self.catalog.take() {
            self.catalog_orphan = catalog.pending();
        }
        self.cached_only = false;
        result
    }

    pub fn open_cached(&mut self, peer: u32, category: u8, source: [u8; 32], buffer: &mut [u8; 4096]) -> Result<(u32, u32, u32), i32> {
        if peer == 0 || self.owner() != Some(peer) { return Err(Error::NO_PEER.0); }
        if self.catalog.is_some() || self.catalog_orphan.is_some() || self.fetch.is_some() || self.fetch_orphan.is_some()
            || self.websocket_cache_job.is_some() || self.rest_cache_job.is_some() || self.rest_export_owner.is_some() {
            return Err(Error::BUSY.0);
        }
        let create = match category {
            0 => Catalog::cameras,
            1 => Catalog::switches,
            2 => Catalog::climates,
            3 => Catalog::sensors,
            4 => Catalog::media_players,
            5 => Catalog::other_entities,
            _ => return Err(Error::INVALID.0),
        };
        let store = self.cache_store.ok_or(Error::UNSUPPORTED.0)?;
        if self.cache_validation.is_none() {
            let validator = cache::Validator::for_source_with_buffer(store, source, buffer).map_err(cache_error)?.ok_or(Error::NOT_FOUND.0)?;
            self.cache_validation = Some((peer, category, source, validator));
        }
        let Some((owner, selected, expected, validator)) = self.cache_validation.as_mut() else { return Err(Error::INVALID.0) };
        if (*owner, *selected, *expected) != (peer, category, source) { return Err(Error::BUSY.0); }
        let mut complete = false;
        for _ in 0..4 {
            match validator.step_with_buffer(store, buffer) {
                Ok(true) => { complete = true; break; }
                Ok(false) => {}
                Err(error) => {
                    self.cache_validation = None;
                    return Err(cache_error(error));
                }
            }
        }
        if !complete { return Err(Error::BUSY.0); }
        let (_, _, _, validator) = self.cache_validation.take().ok_or(Error::INVALID.0)?;
        let manifest = validator.into_manifest().ok_or(Error::INVALID.0)?;
        let mut catalog = create().map_err(|error| error.0)?;
        let kind = catalog.cache_category().ok_or(Error::INVALID.0)?;
        let (length, _) = manifest.read_category(store, kind, 0, &mut []).map_err(cache_error)?;
        let count = u32::try_from(manifest.count(kind)).map_err(|_| Error::INVALID.0)?;
        catalog.set_cached(manifest).map_err(|error| error.0)?;
        let token = self.next_catalog.checked_add(1).ok_or(Error::INVALID.0)?;
        self.next_catalog = token;
        self.catalog = Some((token, catalog));
        self.cached_only = true;
        Ok((token, count, length))
    }

    pub fn read_cached(&self, peer: u32, token: u32, source: [u8; 32], offset: u32, output: &mut [u8]) -> Result<(u32, usize), i32> {
        if !self.cached_only { return Err(Error::NO_PEER.0); }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        let (manifest, _) = catalog.cached().ok_or(Error::INVALID.0)?;
        if !manifest.belongs_to(source) { return Err(Error::NO_PEER.0); }
        if peer == 0 || self.owner() != Some(peer) { return Err(Error::NO_PEER.0); }
        let (_, category) = catalog.cached().ok_or(Error::INVALID.0)?;
        let store = self.cache_store.ok_or(Error::INVALID.0)?;
        manifest.read_category(store, category, offset, output).map_err(cache_error)
    }

    pub fn start_catalog(&mut self, peer: u32, root: &str) -> Result<u32, i32> {
        self.start_catalog_mode(peer, root, false)
    }

    pub fn start_browser(&mut self, peer: u32, root: &str) -> Result<u32, i32> {
        self.start_catalog_mode(peer, root, true)
    }

    pub fn start_cameras(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::cameras)
    }

    pub fn start_switches(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::switches)
    }

    pub fn start_climates(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::climates)
    }

    pub fn start_sensors(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::sensors)
    }

    pub fn start_media_players(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::media_players)
    }

    pub fn start_other_entities(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::other_entities)
    }

    pub fn start_energy(&mut self, peer: u32, now: u64) -> Result<u32, i32> {
        self.start_entities(peer, now, Catalog::energy)
    }

    fn start_entities(&mut self, peer: u32, now: u64, create: fn() -> Result<Catalog, Error>) -> Result<u32, i32> {
        self.start_entities_mode(peer, now, create, false)
    }

    pub fn start_refresh(&mut self, peer: u32, now: u64, category: u8) -> Result<u32, i32> {
        let create = match category {
            0 => Catalog::cameras,
            1 => Catalog::switches,
            2 => Catalog::climates,
            3 => Catalog::sensors,
            4 => Catalog::media_players,
            5 => Catalog::other_entities,
            _ => return Err(Error::INVALID.0),
        };
        let token = self.start_entities_mode(peer, now, create, true)?;
        self.states_export_requested = crate::HA_STATES_SD_EXPORT_ENABLED;
        Ok(token)
    }

    fn start_entities_mode(&mut self, peer: u32, now: u64, create: fn() -> Result<Catalog, Error>, force: bool) -> Result<u32, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.cache_validation.is_some() || self.catalog.is_some()
            || self.catalog_orphan.is_some()
            || self.fetch.is_some()
            || self.fetch_orphan.is_some()
            || self.websocket_cache_job.is_some() || self.rest_cache_job.is_some() || self.rest_export_owner.is_some()
        {
            return Err(Error::BUSY.0);
        }
        let token = self.next_catalog.checked_add(1).ok_or(Error::INVALID.0)?;
        let mut catalog = create().map_err(|error| error.0)?;
        if let Some((manifest, expires)) = self.cache.as_ref().filter(|_| !force && catalog.cache_category().is_some()) {
            if now < *expires {
                catalog.set_cached(manifest.clone()).map_err(|error| error.0)?;
            }
        }
        self.next_catalog = token;
        self.catalog = Some((token, catalog));
        Ok(token)
    }

    fn start_catalog_mode(&mut self, peer: u32, root: &str, browsing: bool) -> Result<u32, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.cache_validation.is_some() || self.catalog.is_some()
            || self.catalog_orphan.is_some()
            || self.fetch.is_some()
            || self.fetch_orphan.is_some()
            || self.websocket_cache_job.is_some() || self.rest_cache_job.is_some() || self.rest_export_owner.is_some()
        {
            return Err(Error::BUSY.0);
        }
        let token = self.next_catalog.checked_add(1).ok_or(Error::INVALID.0)?;
        let catalog = if browsing { Catalog::browse(root) } else { Catalog::start(root) }.map_err(|error| error.0)?;
        self.next_catalog = token;
        self.catalog = Some((token, catalog));
        Ok(token)
    }

    pub fn catalog_status(&self, peer: u32, token: u32) -> Result<Status, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        self.catalog
            .as_ref()
            .filter(|(current, _)| *current == token)
            .map(|(_, catalog)| catalog.status())
            .ok_or(Error::NO_PEER.0)
    }

    pub fn stop_catalog(&mut self, peer: u32, token: u32) -> Result<(), i32> {
        self.catalog_status(peer, token)?;
        self.discard_catalog()
    }

    pub fn catalog_child(
        &self,
        peer: u32,
        token: u32,
        directory: usize,
        index: usize,
    ) -> Result<Option<(usize, &str)>, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        catalog.child(directory, index).map_err(|error| error.0)
    }

    pub fn catalog_location(&self, peer: u32, token: u32) -> Result<&str, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        catalog.location().map_err(|error| error.0)
    }

    pub fn catalog_image_title(&self, peer: u32, token: u32, index: usize, buffer: &mut [u8; 4096]) -> Result<Cow<'_, str>, i32> {
        self.catalog_text(peer, token, index, false, buffer)
    }

    pub fn catalog_entity_name(&self, peer: u32, token: u32, index: usize, buffer: &mut [u8; 4096]) -> Result<Cow<'_, str>, i32> {
        self.catalog_text(peer, token, index, true, buffer)
    }

    pub fn catalog_bytes(&self, peer: u32, token: u32, offset: u32, output: &mut [u8]) -> Result<(u32, usize), i32> {
        if self.cached_only || peer == 0 || self.owner() != Some(peer) { return Err(Error::NO_PEER.0); }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        let (manifest, category) = catalog.cached().ok_or(Error::INVALID.0)?;
        let store = self.cache_store.ok_or(Error::INVALID.0)?;
        manifest.read_category(store, category, offset, output).map_err(cache_error)
    }

    pub fn read_live(&self, peer: u32, token: u32, offset: u32, output: &mut [u8]) -> Result<(bool, usize), i32> {
        if self.cached_only || peer == 0 || self.owner() != Some(peer) { return Err(Error::NO_PEER.0); }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        let category = catalog.cache_category().ok_or(Error::INVALID.0)?;
        let store = self.cache_store.ok_or(Error::UNSUPPORTED.0)?;
        match catalog.status() {
            Status::Failed(error) => Err(error.0),
            Status::Scanning => {
                let count = if let Some(StreamMessage::Expected(refresh) | StreamMessage::Candidate { parser: refresh, .. }) = &self.stream_message {
                    refresh.read_visible(store, category, offset, output).map_err(cache_error)?
                        .ok_or(Error::BUSY.0)?
                } else if let Some(job) = self.rest_cache_job.as_ref().filter(|job| job.token == token) {
                    if !job.started { return Err(Error::BUSY.0); }
                    job.parser.read_visible(store, category, offset, output).map_err(cache_error)?
                } else {
                    return Err(Error::BUSY.0);
                };
                Ok((false, count))
            }
            Status::Ready(_) => {
                let (manifest, _) = catalog.cached().ok_or(Error::INVALID.0)?;
                let (length, count) = manifest.read_category(store, category, offset, output).map_err(cache_error)?;
                Ok((offset + count as u32 == length, count))
            }
        }
    }

    fn catalog_text(&self, peer: u32, token: u32, index: usize, friendly_name: bool, buffer: &mut [u8; 4096]) -> Result<Cow<'_, str>, i32> {
        if self.cached_only || peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        if let Some((manifest, category)) = catalog.cached() {
            let store = self.cache_store.ok_or(Error::INVALID.0)?;
            let page_number = index / cache::PAGE_SIZE;
            let mut cached = self.cache_page.borrow_mut();
            if !cached.as_ref().is_some_and(|(old, kind, page, _)| old == manifest && *kind == category && *page == page_number) {
                let choices = cache::page_with_buffer(store, manifest, category, index, buffer).map_err(cache_error)?;
                *cached = Some((manifest.clone(), category, page_number, choices));
            }
            let choice = cached.as_ref().and_then(|(_, _, _, rows)| rows.get(index % cache::PAGE_SIZE))
                .ok_or(Error::INVALID.0)?;
            let text = if friendly_name { &choice.name } else { &choice.id };
            let mut result = alloc::string::String::new();
            result.try_reserve_exact(text.len()).map_err(|_| -30)?;
            result.push_str(text);
            return Ok(Cow::Owned(result));
        }
        (if friendly_name { catalog.entity_name(index) } else { catalog.image_title(index) })
            .map(Cow::Borrowed).map_err(|error| error.0)
    }

    pub fn rebase_catalog(&mut self, peer: u32, token: u32, directory: usize) -> Result<(), i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.fetch.is_some() || self.fetch_orphan.is_some() {
            return Err(Error::BUSY.0);
        }
        let (_, catalog) = self.catalog.as_mut().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        catalog.rebase(directory).map_err(|error| error.0)
    }

    pub fn navigate_catalog(&mut self, peer: u32, token: u32, directory: Option<usize>) -> Result<(), i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.fetch.is_some() || self.fetch_orphan.is_some() {
            return Err(Error::BUSY.0);
        }
        let (_, catalog) = self.catalog.as_mut().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        match directory {
            Some(directory) => catalog.enter(directory),
            None => catalog.up(),
        }
        .map_err(|error| error.0)
    }

    pub fn advance_catalog<S: Socket>(&mut self, session: &mut Session<S>) {
        if let Some((_, catalog)) = self.catalog.as_mut() {
            if self.cache_store.is_some() && catalog.cache_category().is_some() { return; }
            catalog.advance(|request| match request {
                Request::Browse(directory) => session.queue_media(gallery::MediaRequest::Browse, directory),
                Request::Cameras => session.queue_camera_states(),
                Request::Energy => session.queue_energy(&hati_core::ha_energy::Request::Preferences),
            });
        }
    }

    pub fn needs_websocket_cache(&self) -> bool {
        self.cache_store.is_some() && self.websocket_cache_job.is_none() && self.rest_cache_job.is_none()
            && self.catalog.as_ref().is_some_and(|(_, catalog)|
                catalog.cache_category().is_some() && catalog.status() == Status::Scanning && catalog.pending().is_none())
    }

    #[cfg(feature = "experimental-rest-snapshot")]
    pub fn transfer_active(&self) -> bool {
        self.websocket_cache_job.is_some() || self.rest_cache_job.is_some() || self.rest_export_owner.is_some()
            || self.needs_websocket_cache()
            || self.fetch.as_ref().is_some_and(|(_, fetch)| fetch.status() == crate::gallery_fetch::Status::Pending)
    }

    pub fn start_rest_cache(&mut self, source: [u8; 32], buffer: &mut [u8; 4096]) -> Result<(), i32> {
        if !self.needs_websocket_cache() { return Err(Error::INVALID.0); }
        let token = self.catalog.as_ref().ok_or(Error::INVALID.0)?.0;
        self.rest_export_owner = Some(token);
        let store = self.cache_store.ok_or(Error::INVALID.0)?;
        let plan = cache::prepare_websocket(store, buffer).map_err(cache_error)?;
        self.cache_page.get_mut().take();
        self.rest_cache_job = Some(RestCacheJob {
            token, parser: cache::DeferredRestRefresh::new(source, plan), started: false,
        });
        Ok(())
    }

    pub fn feed_rest_cache(&mut self, buffer: &mut [u8], length: usize) {
        let Some(mut job) = self.rest_cache_job.take() else { return };
        let result = match self.cache_store {
            Some(store) if length <= buffer.len() => buffer.chunks_mut(4096).enumerate()
                .take(length.saturating_add(4095) / 4096)
                .try_for_each(|(index, chunk)| {
                    let count = (length - index * 4096).min(chunk.len());
                    job.parser.feed(store, &chunk[..count])
                        .and_then(|()| job.parser.flush(store, chunk)).map_err(cache_error)
                }),
            _ => Err(Error::INVALID.0),
        };
        match result {
            Ok(()) => {
                job.started = true;
                self.rest_cache_job = Some(job);
            }
            Err(code) => self.fail_rest_cache(job.token, code),
        }
    }

    pub fn finish_rest_cache(&mut self, buffer: &mut [u8; 4096], now: u64) {
        self.rest_export_owner = None;
        let Some(job) = self.rest_cache_job.take() else { return };
        let result = self.cache_store.ok_or(Error::INVALID.0)
            .and_then(|store| job.parser.finish(store, buffer).map_err(cache_error));
        match result {
            Ok(manifest) => {
                if let Some((_, catalog)) = self.catalog.as_mut().filter(|(token, _)| *token == job.token) {
                    match catalog.set_cached(manifest.clone()) {
                        Ok(()) => self.cache = Some((manifest, now.saturating_add(60_000_000_000))),
                        Err(error) => self.fail_rest_cache(job.token, error.0),
                    }
                }
            }
            Err(code) => self.fail_rest_cache(job.token, code),
        }
    }

    pub fn abandon_rest_cache(&mut self) {
        self.rest_export_owner = None;
        self.rest_cache_job = None;
    }

    pub fn take_rest_export_cancellation(&mut self) -> bool {
        core::mem::take(&mut self.rest_export_cancelled)
    }

    fn fail_rest_cache(&mut self, token: u32, code: i32) {
        if let Some((_, catalog)) = self.catalog.as_mut().filter(|(current, _)| *current == token) {
            catalog.fail_cache(Error(code));
            self.cache_failure = Some(code);
        }
    }

    pub fn start_websocket_cache<S: Socket>(
        &mut self, source: [u8; 32], session: &mut Session<S>, now: u64, buffer: &mut [u8; 4096],
    ) -> Result<(), i32> {
        if !self.needs_websocket_cache() { return Err(Error::INVALID.0); }
        let plan = cache::prepare_websocket(self.cache_store.ok_or(Error::INVALID.0)?, buffer).map_err(cache_error)?;
        let id = session.queue_discovery(now)?;
        self.cache_page.get_mut().take();
        self.websocket_cache_job = Some(WebSocketJob { id, source, plan, cancelled: false });
        Ok(())
    }

    pub fn reject_websocket_cache(&mut self, id: u64, code: i32) -> Result<(), i32> {
        if !self.websocket_cache_job.as_ref().is_some_and(|job| job.id == id) { return Err(Error::INVALID.0); }
        self.finish_websocket_failure(code).map(|_| ())
    }

    pub fn cancel_queued_websocket<S: Socket>(&mut self, session: &mut Session<S>) -> Result<(), i32> {
        if let Some(job) = &self.websocket_cache_job {
            if job.cancelled && session.cancel_queued_discovery(job.id)? {
                self.websocket_cache_job = None;
            }
        }
        Ok(())
    }

    pub fn fail_websocket_cache(&mut self, error: i32) {
        if let Some((_, catalog)) = &mut self.catalog { catalog.fail_cache(Error(error)); }
    }

    pub fn sensor_progress(&self) -> Option<(Option<u64>, Status)> {
        let (_, catalog) = self.catalog.as_ref()?;
        catalog.is_sensor_catalog().then(|| (catalog.pending(), catalog.status()))
    }

    pub fn catalog_owns(&self, id: u64) -> bool {
        self.catalog_orphan == Some(id)
            || self.fetch_orphan == Some(id)
            || self.fetch.as_ref().is_some_and(|(_, fetch)| fetch.pending() == Some(id))
            || self.catalog.as_ref().is_some_and(|(_, catalog)| catalog.owns_reply(id))
    }

    fn consume_catalog<I: gallery_media_json::Input<Error = Error>>(
        &mut self,
        id: u64,
        input: &mut I,
    ) -> Result<(), i32> {
        if self.catalog_orphan == Some(id) {
            self.catalog_orphan = None;
            return Ok(());
        }
        if self.fetch_orphan == Some(id) {
            self.fetch_orphan = None;
            return Ok(());
        }
        if let Some((_, fetch)) = self.fetch.as_mut().filter(|(_, fetch)| fetch.pending() == Some(id)) {
            return match fetch.ingest(id, input) {
                Ok(()) => Ok(()),
                Err(error) if fetch.status() == crate::gallery_fetch::Status::Failed(error) => Ok(()),
                Err(error) => Err(error.0),
            };
        }
        let (_, catalog) =
            self.catalog.as_mut().filter(|(_, catalog)| catalog.owns_reply(id)).ok_or(Error::INVALID.0)?;
        match catalog.ingest(id, input) {
            Ok(()) => Ok(()),
            Err(error) if catalog.status() == Status::Failed(error) => Ok(()),
            Err(error) => Err(error.0),
        }
    }

    pub fn open_fetch<S: Socket>(
        &mut self,
        peer: u32,
        token: u32,
        index: usize,
        session: &mut Session<S>,
    ) -> Result<u32, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.fetch.is_some() || self.fetch_orphan.is_some() {
            return Err(Error::BUSY.0);
        }
        let catalog = self
            .catalog
            .as_ref()
            .filter(|(current, _)| *current == token)
            .map(|(_, catalog)| catalog)
            .ok_or(Error::NO_PEER.0)?;
        match catalog.status() {
            Status::Scanning => return Err(Error::BUSY.0),
            Status::Failed(error) => return Err(error.0),
            Status::Ready(_) => {}
        }
        let image = catalog.image(index).ok_or(Error::INVALID.0)?;
        let next = self.next_fetch.checked_add(1).ok_or(Error::INVALID.0)?;
        let request = session.queue_media(gallery::MediaRequest::Resolve, image)?;
        let fetch = Fetch::new(request).map_err(|error| error.0)?;
        self.next_fetch = next;
        self.fetch = Some((next, fetch));
        Ok(next)
    }

    pub fn open_entity_fetch(
        &mut self,
        peer: u32,
        entity: &str,
        start: impl FnOnce() -> Result<StreamingGet<'a>, Error>,
    ) -> Result<u32, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.catalog.is_some()
            || self.catalog_orphan.is_some()
            || self.fetch.is_some()
            || self.fetch_orphan.is_some()
            || self.websocket_cache_job.is_some() || self.rest_cache_job.is_some() || self.rest_export_owner.is_some()
        {
            return Err(Error::BUSY.0);
        }
        let next = self.next_fetch.checked_add(1).ok_or(Error::INVALID.0)?;
        let fetch = Fetch::new_entity(entity, start).map_err(|error| error.0)?;
        self.next_fetch = next;
        self.fetch = Some((next, fetch));
        Ok(next)
    }

    pub fn advance_entity_fetch(&mut self, buffer: &mut [u8; 4096]) -> Result<(), i32> {
        if let Some((_, fetch)) = &mut self.fetch {
            if fetch.entity_metadata_pending() {
                return fetch.advance_entity(buffer).map_err(|error| error.0);
            }
        }
        Ok(())
    }

    pub fn fetch_stream_limit(&self) -> Result<u32, i32> {
        let (_, fetch) = self.fetch.as_ref().ok_or(Error::NO_PEER.0)?;
        u32::try_from(fetch.stream_limit()).map_err(|_| Error::INVALID.0)
    }

    pub fn fetch_resolved(&self) -> bool {
        self.fetch.as_ref().is_some_and(|(_, fetch)| fetch.resolved())
    }

    pub fn take_fetch_failure(&mut self) -> Option<crate::gallery_fetch::FailureDetail> {
        self.fetch.as_mut().and_then(|(_, fetch)| fetch.take_failure())
    }

    pub fn fail_fetch(&mut self, error: Error) {
        if let Some((_, fetch)) = &mut self.fetch {
            fetch.reject(error);
        }
    }

    pub fn start_fetch_stream(
        &mut self,
        base: &str,
        start: impl FnOnce(gallery::MediaUrl) -> Result<StreamingGet<'a>, Error>,
    ) -> Result<(), i32> {
        let (_, fetch) = self.fetch.as_mut().ok_or(Error::NO_PEER.0)?;
        fetch.start_stream(base, start).map_err(|error| error.0)
    }

    pub fn read_fetch(&mut self, peer: u32, token: u32, offset: usize, output: &mut [u8]) -> Result<usize, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        let (_, fetch) = self.fetch.as_mut().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        if fetch.offset() != offset {
            return Err(Error::INVALID.0);
        }
        fetch.read(output).map_err(|error| error.0)
    }

    pub fn stop_fetch(&mut self, peer: u32, token: u32) -> Result<(), i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if !self.fetch.as_ref().is_some_and(|(current, _)| *current == token) {
            return Err(Error::NO_PEER.0);
        }
        self.discard_fetch()
    }
    pub fn consume_large<S: Socket>(
        &mut self, id: u64, length: usize, session: &mut Session<S>, buffer: &mut [u8; 4096],
    ) -> Result<(), i32> {
        struct Input<'a, S> {
            session: &'a mut Session<S>,
            buffer: &'a mut [u8; 4096],
            offset: usize,
            length: usize,
        }
        impl<S: Socket> gallery_media_json::Input for Input<'_, S> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                if self.offset == self.length {
                    return Ok(0);
                }
                let count = output.len().min(self.buffer.len()).min(self.length - self.offset);
                let read = self.session.read(self.offset as u32, &mut self.buffer[..count]).map_err(Error)?;
                if read != count {
                    return Err(Error::INVALID);
                }
                output[..count].copy_from_slice(&self.buffer[..count]);
                self.offset += read;
                Ok(read)
            }
        }
        if let Some((_, catalog)) = self.catalog.as_mut().filter(|(_, catalog)| catalog.owns_reply(id) && catalog.is_energy_catalog()) {
            catalog.fail_cache(Error::MEDIA_TOO_LARGE);
            session.acknowledge()?;
            return Ok(());
        }
        let result = self.consume_catalog(id, &mut Input { session, buffer, offset: 0, length });
        session.acknowledge()?;
        result
    }

    pub fn slot(&self, peer: u32) -> Result<usize, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if !self.inbox.is_empty() || self.pending.iter().flatten().any(|item| item.owner == peer) {
            return Err(Error::BUSY.0);
        }
        self.pending.iter().position(Option::is_none).ok_or(Error::BUSY.0)
    }

    pub fn track(&mut self, slot: usize, peer: u32, id: u64) {
        self.pending[slot] = Some(Pending { id, owner: peer });
    }

    /// Return unrelated traffic to the Desktop inbox; discard orphaned replies.
    pub fn route(&mut self, message: Vec<u8>) -> Result<Option<Vec<u8>>, i32> {
        let header = ha::parse_message_header(&message).map_err(|error| match error {
            ha::ProtocolError::NoMemory => -30,
            _ => Error::INVALID.0,
        })?;
        let Some(ha::MessageHeader::Result { id, .. }) = header else { return Ok(Some(message)) };
        if self.catalog_owns(id) {
            if let Some((_, catalog)) = self.catalog.as_mut().filter(|(_, catalog)| catalog.owns_reply(id) && catalog.is_energy_catalog()) {
                let _ = catalog.ingest_energy(id, &message);
                return Ok(None);
            }
            struct Input<'a>(&'a [u8]);
            impl gallery_media_json::Input for Input<'_> {
                type Error = Error;
                fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                    let count = output.len().min(self.0.len());
                    output[..count].copy_from_slice(&self.0[..count]);
                    self.0 = &self.0[count..];
                    Ok(count)
                }
            }
            self.consume_catalog(id, &mut Input(&message))?;
            return Ok(None);
        }
        let Some(index) = self.pending.iter().position(|item| item.is_some_and(|item| item.id == id)) else {
            return Ok(Some(message));
        };
        let pending = self.pending[index].take().ok_or(Error::INVALID.0)?;
        if pending.owner != 0 && self.owner() == Some(pending.owner) {
            self.inbox.push(message)?;
        }
        Ok(None)
    }

    /// False means the reply belonged to a client that has since exited.
    pub fn route_large(&mut self, id: u64, length: u32, now: u64) -> Result<bool, i32> {
        let index =
            self.pending.iter().position(|item| item.is_some_and(|item| item.id == id)).ok_or(Error::INVALID.0)?;
        let pending = self.pending[index].ok_or(Error::INVALID.0)?;
        if pending.owner != 0 && self.owner() == Some(pending.owner) {
            self.inbox.push_external(length)?;
            self.external_deadline = now.saturating_add(120_000_000_000);
            self.pending[index] = None;
            Ok(true)
        } else {
            self.pending[index] = None;
            Ok(false)
        }
    }

    pub fn dispatch(
        &mut self,
        peer: u32,
        connection: Connection,
        request: &[u8],
        output: &mut [u8],
        external: &mut (impl ExternalMessage + ?Sized),
    ) -> Option<usize> {
        let op = *request.get(1)?;
        let mapped = match op {
            gallery::MEDIA_STATUS => ha_events::STATUS,
            gallery::MEDIA_READ => ha_events::READ,
            gallery::MEDIA_ACK => ha_events::ACK,
            _ => return None,
        };
        if request.len() > document_wire::MAX_FRAME {
            return None;
        }
        let mut frame = [0; document_wire::MAX_FRAME];
        frame[..request.len()].copy_from_slice(request);
        frame[1] = mapped;
        let owner = self.owner();
        let length =
            self.inbox.dispatch_external(owner, peer, connection, &frame[..request.len()], output, external)?;
        output[1] = op;
        Some(length)
    }
}

fn append_stream_message(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), i32> {
    if output.len().checked_add(bytes.len()).is_none_or(|length| length > ha::MAX_MESSAGE_BYTES) {
        return Err(Error::MEDIA_TOO_LARGE.0);
    }
    output.try_reserve(bytes.len()).map_err(|_| -30)?;
    output.extend_from_slice(bytes);
    Ok(())
}

fn feed_probe(
    probe: &mut cache::WebSocketRefresh,
    store: &dyn cache::Store<Error = crate::StorageError>,
    raw: &mut Option<Vec<u8>>,
    data: &[u8],
) -> Result<bool, i32> {
    let mut capture_error = None;
    let parsed = probe.feed_probe_filtered(store, data, |part| {
        if capture_error.is_none() {
            if let Some(raw) = raw.as_mut() {
                if let Err(code) = append_stream_message(raw, part) { capture_error = Some(code); }
            }
        }
    });
    if let Some(code) = capture_error { return Err(code); }
    let Ok(consumed) = parsed else { *raw = None; return Ok(false); };
    if probe.is_non_result_message() {
        if let Some(raw) = raw.as_mut() { append_stream_message(raw, &data[consumed..])?; }
    } else if probe.is_known_unrelated_result() {
        if probe.feed_deferred(store, &data[consumed..], false).is_err() {
            *raw = None;
            return Ok(false);
        }
    }
    Ok(true)
}

fn unidentified_message(
    probe: cache::WebSocketRefresh, raw: Option<Vec<u8>>, code: i32,
) -> Result<StreamMessage, i32> {
    if probe.is_non_result_message() {
        return raw.map(StreamMessage::Other).ok_or(Error::INVALID.0);
    }
    if probe.is_known_unrelated_result() {
        return Ok(StreamMessage::UnrelatedResult { parser: probe, probe: true });
    }
    if probe.message_match() == cache::WebSocketMatch::Expected {
        return Ok(StreamMessage::Failed(code));
    }
    Ok(StreamMessage::UnidentifiedFailure { probe, raw, code })
}

impl Gallery<'_> {
    fn finish_websocket_failure(&mut self, code: i32) -> Result<StreamEvent, i32> {
        let job = self.websocket_cache_job.take().ok_or(Error::INVALID.0)?;
        if !job.cancelled {
            let (_, catalog) = self.catalog.as_mut().ok_or(Error::NO_PEER.0)?;
            catalog.fail_cache(Error(code));
            self.cache_failure = Some(code);
        }
        Ok(StreamEvent::Finished(job.id))
    }
}

#[cfg(feature = "HATI_DEBUG_STATES_SD")]
pub struct DiagnosticRouter<'g, 'a, 'api> {
    pub gallery: &'g mut Gallery<'a>,
    pub app: &'a esp32os_app::App<'api>,
}

#[cfg(feature = "HATI_DEBUG_STATES_SD")]
impl DiscoveryStream for DiagnosticRouter<'_, '_, '_> {
    fn chunk(&mut self, buffer: &mut [u8; 4096], length: usize, start: bool, end: bool, now: u64) -> Result<StreamEvent, i32> {
        let job = self.gallery.websocket_cache_job.as_ref().ok_or(Error::INVALID.0)?;
        let id = job.id;
        let publish = !job.cancelled;
        if self.gallery.websocket_export_failure.is_none() {
            let store = self.gallery.cache_store.ok_or(Error::INVALID.0)?;
            let data = buffer.get(..length).ok_or(Error::INVALID.0)?;
            match self.gallery.websocket_export.chunk(store, id, data, start, end, publish, || self.app.begin_hati_export()) {
                Ok(crate::ha_websocket_export::Event::Published(bytes)) =>
                    self.gallery.websocket_export_published = Some(bytes),
                Ok(_) => {}
                Err(code) => {
                    self.gallery.websocket_export_failure = Some(code);
                    crate::log_code(self.app, "HA WebSocket states SD export failed", code).map_err(|error| error.0)?;
                }
            }
        }
        if let Some(code) = self.gallery.websocket_export.take_cleanup_error() {
            crate::log_code(self.app, "HA WebSocket states export cleanup failed", code).map_err(|error| error.0)?;
            self.gallery.websocket_export_failure = Some(code);
        }
        let result = self.gallery.chunk(buffer, length, start, end, now);
        if matches!(result, Ok(StreamEvent::Finished(_)) | Err(_)) {
            self.gallery.websocket_export.cancel();
            if let Some(code) = self.gallery.websocket_export.take_cleanup_error() {
                crate::log_code(self.app, "HA WebSocket states export cleanup failed", code).map_err(|error| error.0)?;
            }
            self.gallery.websocket_export_failure = None;
        }
        result
    }

    fn pending(&mut self, buffer: &mut [u8; 4096], now: u64) -> Result<Option<StreamEvent>, i32> {
        let result = DiscoveryStream::pending(self.gallery, buffer, now);
        if matches!(result, Ok(Some(StreamEvent::Finished(_))) | Err(_)) {
            self.gallery.websocket_export.cancel();
            if let Some(code) = self.gallery.websocket_export.take_cleanup_error() {
                crate::log_code(self.app, "HA WebSocket states export cleanup failed", code).map_err(|error| error.0)?;
            }
            self.gallery.websocket_export_failure = None;
        }
        result
    }
}

#[cfg(feature = "HATI_DEBUG_STATES_SD")]
impl Gallery<'_> {
    pub fn take_websocket_export_published(&mut self) -> Option<u32> {
        self.websocket_export_published.take()
    }
}

impl DiscoveryStream for Gallery<'_> {
    fn chunk(&mut self, buffer: &mut [u8; 4096], length: usize, start: bool, end: bool, now: u64) -> Result<StreamEvent, i32> {
        let data = buffer.get(..length).ok_or(Error::INVALID.0)?;
        let current = if start {
            if self.stream_message.is_some() { return Err(Error::INVALID.0); }
            match &self.websocket_cache_job {
                Some(job) => {
                    let store = self.cache_store.ok_or(Error::INVALID.0)?;
                    let parser = cache::WebSocketRefresh::new_prepared(store, job.source, job.id, job.plan).map_err(cache_error)?;
                    let probe = cache::WebSocketRefresh::new_probe(store, job.id).map_err(cache_error)?;
                    StreamMessage::Candidate { parser, probe: Some(probe), raw: Some(Vec::new()) }
                }
                None => StreamMessage::Other(Vec::new()),
            }
        } else {
            self.stream_message.take().ok_or(Error::INVALID.0)?
        };
        let store = self.cache_store.ok_or(Error::INVALID.0)?;
        let current = match current {
            StreamMessage::Candidate { mut parser, mut probe, mut raw } => {
                let parsed = parser.feed_deferred(store, data, true);
                match parsed {
                    Ok(consumed) if parser.message_match() == cache::WebSocketMatch::Expected => {
                        drop(raw);
                        drop(probe);
                        match parser.feed_deferred(store, &data[consumed..], false) {
                            Ok(_) => StreamMessage::Expected(parser),
                            Err(error) => StreamMessage::Failed(cache_error(error)),
                        }
                    }
                    Ok(_) if parser.message_match() == cache::WebSocketMatch::Other && !parser.saw_result() => {
                        let mut raw = raw.ok_or(Error::INVALID.0)?;
                        append_stream_message(&mut raw, data)?;
                        StreamMessage::Other(raw)
                    }
                    other => {
                        if let Some(tracker) = &mut probe {
                            if !feed_probe(tracker, store, &mut raw, data)? { probe = None; }
                        } else {
                            raw = None;
                        }
                        match other {
                            Ok(consumed) if parser.message_match() == cache::WebSocketMatch::Other => {
                                if let Some(probe) = probe {
                                    unidentified_message(probe, raw, Error::INVALID.0)?
                                } else {
                                    parser.feed_deferred(store, &data[consumed..], false).map_err(cache_error)?;
                                    StreamMessage::UnrelatedResult { parser, probe: false }
                                }
                            }
                            Ok(_) => StreamMessage::Candidate { parser, probe, raw },
                            Err(error) => match probe {
                                Some(probe) => unidentified_message(probe, raw, cache_error(error))?,
                                None => StreamMessage::Failed(cache_error(error)),
                            },
                        }
                    }
                }
            }
            StreamMessage::Expected(mut parser) => {
                match parser.feed_deferred(store, data, false) {
                    Ok(_) => StreamMessage::Expected(parser),
                    Err(error) => StreamMessage::Failed(cache_error(error)),
                }
            }
            StreamMessage::UnrelatedResult { mut parser, probe } => {
                parser.feed_deferred(store, data, false).map_err(cache_error)?;
                StreamMessage::UnrelatedResult { parser, probe }
            }
            StreamMessage::UnidentifiedFailure { mut probe, mut raw, code } => {
                if feed_probe(&mut probe, store, &mut raw, data)? {
                    unidentified_message(probe, raw, code)?
                } else {
                    StreamMessage::Failed(code)
                }
            }
            StreamMessage::Other(mut raw) => {
                append_stream_message(&mut raw, data)?;
                StreamMessage::Other(raw)
            }
            StreamMessage::Failed(code) => StreamMessage::Failed(code),
        };
        self.stream_flush = matches!(&current, StreamMessage::Candidate { .. } | StreamMessage::Expected(_)
            | StreamMessage::UnrelatedResult { probe: false, .. });
        self.stream_end = end;
        if self.stream_flush {
            self.stream_message = Some(current);
            return Ok(StreamEvent::Pending);
        }
        if !end {
            self.stream_message = Some(current);
            return Ok(StreamEvent::Pending);
        }
        self.stream_end = false;
        self.finish_stream(current, buffer, now)
    }

    fn pending(&mut self, buffer: &mut [u8; 4096], now: u64) -> Result<Option<StreamEvent>, i32> {
        if !self.stream_flush && !self.stream_end { return Ok(None); }
        let store = self.cache_store.ok_or(Error::INVALID.0)?;
        let mut current = self.stream_message.take().ok_or(Error::INVALID.0)?;
        if self.stream_flush {
            let result = match &mut current {
                StreamMessage::Candidate { parser, .. } | StreamMessage::Expected(parser)
                | StreamMessage::UnrelatedResult { parser, probe: false } =>
                    parser.flush_deferred_next(store, buffer).map_err(cache_error),
                _ => return Err(Error::INVALID.0),
            };
            match result {
                Ok(false) => {
                    self.stream_message = Some(current);
                    return Ok(Some(StreamEvent::Pending));
                }
                Ok(true) => self.stream_flush = false,
                Err(code) => {
                    current = match current {
                        StreamMessage::Candidate { probe: Some(probe), raw, .. } => unidentified_message(probe, raw, code)?,
                        _ => StreamMessage::Failed(code),
                    };
                    self.stream_flush = false;
                }
            }
        }
        if !self.stream_end {
            self.stream_message = Some(current);
            return Ok(Some(StreamEvent::Pending));
        }
        if let StreamMessage::Expected(parser) = &mut current {
            let cancelled = self.websocket_cache_job.as_ref().ok_or(Error::INVALID.0)?.cancelled;
            if !cancelled {
                match parser.finish_deferred_next(store, buffer).map_err(cache_error) {
                    Ok(None) => {
                        self.stream_message = Some(current);
                        return Ok(Some(StreamEvent::Pending));
                    }
                    Ok(Some(manifest)) => {
                        let job = self.websocket_cache_job.take().ok_or(Error::INVALID.0)?;
                        let (_, catalog) = self.catalog.as_mut().ok_or(Error::NO_PEER.0)?;
                        catalog.set_cached(manifest.clone()).map_err(|error| error.0)?;
                        self.cache = Some((manifest, now.saturating_add(60_000_000_000)));
                        self.stream_end = false;
                        return Ok(Some(StreamEvent::Finished(job.id)));
                    }
                    Err(code) => current = StreamMessage::Failed(code),
                }
            }
        }
        self.stream_end = false;
        self.finish_stream(current, buffer, now).map(Some)
    }
}

impl Gallery<'_> {
    fn finish_stream(&mut self, current: StreamMessage, buffer: &mut [u8; 4096], now: u64) -> Result<StreamEvent, i32> {
        let store = self.cache_store.ok_or(Error::INVALID.0)?;
        match current {
            StreamMessage::Candidate { raw: Some(raw), parser, .. } if !parser.saw_result() =>
                Ok(StreamEvent::Message(raw)),
            StreamMessage::Other(raw) => Ok(StreamEvent::Message(raw)),
            StreamMessage::Candidate { .. } => Err(Error::INVALID.0),
            StreamMessage::UnrelatedResult { parser, .. } if parser.is_complete_unrelated_result() =>
                Ok(StreamEvent::Pending),
            StreamMessage::UnrelatedResult { .. } => Err(Error::INVALID.0),
            StreamMessage::UnidentifiedFailure { probe, .. } if probe.is_complete_unrelated_result() =>
                Ok(StreamEvent::Pending),
            StreamMessage::UnidentifiedFailure { probe, .. } if probe.message_match() != cache::WebSocketMatch::Expected =>
                Err(Error::INVALID.0),
            StreamMessage::UnidentifiedFailure { code, .. } => self.finish_websocket_failure(code),
            StreamMessage::Failed(code) => self.finish_websocket_failure(code),
            StreamMessage::Expected(parser) => {
                let job = self.websocket_cache_job.take().ok_or(Error::INVALID.0)?;
                if !job.cancelled {
                    match parser.finish_with_buffer(store, buffer) {
                        Ok(manifest) => {
                            let (_, catalog) = self.catalog.as_mut().ok_or(Error::NO_PEER.0)?;
                            catalog.set_cached(manifest.clone()).map_err(|error| error.0)?;
                            self.cache = Some((manifest, now.saturating_add(60_000_000_000)));
                        }
                        Err(error) => {
                            let code = cache_error(error);
                            let (_, catalog) = self.catalog.as_mut().ok_or(Error::NO_PEER.0)?;
                            catalog.fail_cache(Error(code));
                            self.cache_failure = Some(code);
                        }
                    }
                }
                Ok(StreamEvent::Finished(job.id))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, format, rc::Rc, string::String, vec};
    use core::cell::{Cell, RefCell};

    #[test]
    fn explicit_refresh_requests_websocket_discovery_without_an_export() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(7).unwrap();
        assert_eq!(gallery.start_refresh(8, 0, 3), Err(Error::NO_PEER.0));
        assert!(!gallery.take_states_export_request());
        let token = gallery.start_sensors(7, 0).unwrap();
        assert!(!gallery.take_states_export_request());
        gallery.stop_catalog(7, token).unwrap();
        let token = gallery.start_refresh(7, 0, 3).unwrap();
        assert!(!gallery.take_states_export_request());
        assert!(gallery.needs_websocket_cache());
        gallery.stop_catalog(7, token).unwrap();
        let token = gallery.start_refresh(7, 0, 3).unwrap();
        gallery.stop_catalog(7, token).unwrap();
        assert!(!gallery.take_states_export_request());
    }

    impl Gallery<'_> {
        fn chunk(&mut self, data: &[u8], start: bool, end: bool, now: u64) -> Result<StreamEvent, i32> {
            let mut buffer = [0; 4096];
            buffer[..data.len()].copy_from_slice(data);
            chunk_to_completion(self, &mut buffer, data.len(), start, end, now)
        }
    }

    fn chunk_to_completion(gallery: &mut Gallery<'_>, buffer: &mut [u8; 4096], length: usize, start: bool, end: bool, now: u64) -> Result<StreamEvent, i32> {
            let event = DiscoveryStream::chunk(gallery, buffer, length, start, end, now)?;
            if !matches!(event, StreamEvent::Pending) { return Ok(event); }
            for _ in 0..10_000 {
                match DiscoveryStream::pending(gallery, buffer, now)? {
                    None => return Ok(StreamEvent::Pending),
                    Some(StreamEvent::Pending) => {}
                    Some(event) => return Ok(event),
                }
            }
            panic!("discovery did not yield");
    }

    #[derive(Default)]
    struct CacheStore(RefCell<BTreeMap<String, Vec<u8>>>, Cell<bool>);
    impl cache::Store for CacheStore {
        type Error = crate::StorageError;
        fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error> {
            let files = self.0.borrow();
            let Some(bytes) = files.get(name) else { return Ok(None) };
            let bytes = bytes.get(offset as usize..).ok_or(crate::StorageError::Host(Error::INVALID))?;
            let count = bytes.len().min(output.len());
            output[..count].copy_from_slice(&bytes[..count]);
            Ok(Some(count))
        }
        fn reset(&self, name: &str) -> Result<(), Self::Error> {
            self.0.borrow_mut().insert(name.into(), Vec::new());
            Ok(())
        }
        fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
            if self.1.replace(false) { return Err(crate::StorageError::Host(Error::MEDIA_TOO_LARGE)); }
            let mut files = self.0.borrow_mut();
            let bytes = files.get_mut(name).ok_or(crate::StorageError::Host(Error::NOT_FOUND))?;
            if bytes.len() != offset as usize { return Err(crate::StorageError::Host(Error::INVALID)); }
            bytes.extend_from_slice(data);
            Ok(())
        }
        fn publish(&self, data: &[u8]) -> Result<(), Self::Error> {
            self.0.borrow_mut().insert("manifest.json".into(), data.into());
            Ok(())
        }
    }

    fn websocket_job(store: &CacheStore, source: [u8; 32]) -> WebSocketJob {
        let plan = cache::prepare_websocket(store, &mut [0; 4096]).unwrap();
        WebSocketJob { id: 2, source, plan, cancelled: false }
    }

    #[test]
    fn receiving_discovery_yields_before_initializing_the_cache() {
        #[derive(Default)]
        struct CountedStore {
            inner: CacheStore,
            operations: Cell<usize>,
        }
        impl cache::Store for CountedStore {
            type Error = crate::StorageError;
            fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error> {
                self.inner.read(name, offset, output)
            }
            fn reset(&self, name: &str) -> Result<(), Self::Error> {
                self.operations.set(self.operations.get() + 1);
                self.inner.reset(name)
            }
            fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
                self.operations.set(self.operations.get() + 1);
                self.inner.append(name, offset, data)
            }
            fn publish(&self, data: &[u8]) -> Result<(), Self::Error> {
                self.operations.set(self.operations.get() + 1);
                self.inner.publish(data)
            }
        }
        let store = CountedStore::default();
        let mut buffer = [0; 4096];
        let source = [1; 32];
        let plan = cache::prepare_websocket(&store, &mut buffer).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(WebSocketJob { id: 2, source, plan, cancelled: false });
        let response = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.one"}"#;
        buffer[..response.len()].copy_from_slice(response);

        assert!(matches!(DiscoveryStream::chunk(&mut gallery, &mut buffer, response.len(), true, false, 1),
            Ok(StreamEvent::Pending)));
        assert!(store.operations.get() <= 1, "discovery must yield before initializing all cache files");
        assert_eq!(gallery.read_live(8, token, 0, &mut buffer), Err(Error::BUSY.0));

        loop {
            let before = store.operations.get();
            let event = DiscoveryStream::pending(&mut gallery, &mut buffer, 2).unwrap();
            assert!(store.operations.get() - before <= 3);
            assert!(cache::load_for_source(&store, source).unwrap().is_none());
            if event.is_none() { break; }
        }
        let (_, count) = gallery.read_live(8, token, 0, &mut buffer).unwrap();
        assert!(buffer[..count].windows(b"sensor.one".len()).any(|part| part == b"sensor.one"));
        buffer[..2].copy_from_slice(b"]}");
        assert!(matches!(DiscoveryStream::chunk(&mut gallery, &mut buffer, 2, false, true, 3),
            Ok(StreamEvent::Pending)));
        loop {
            let before = store.operations.get();
            let event = DiscoveryStream::pending(&mut gallery, &mut buffer, 4).unwrap().unwrap();
            assert!(store.operations.get() - before <= 3);
            if matches!(event, StreamEvent::Finished(2)) { break; }
            assert!(cache::load_for_source(&store, source).unwrap().is_none());
        }
        assert_eq!(cache::load_for_source(&store, source).unwrap().unwrap().count(cache::Category::Sensors), 1);
    }

    struct RestTransfer {
        data: Vec<u8>,
        offset: Cell<usize>,
        released: Rc<Cell<bool>>,
    }

    impl crate::ha_states_export::Transfer for RestTransfer {
        fn poll(&self) -> Result<esp32os_app::StreamingHttpObservation, Error> {
            let remaining = self.data.len() - self.offset.get();
            Ok(esp32os_app::StreamingHttpObservation {
                status: if remaining == 0 { esp32os_app::StreamingHttpStatus::Complete }
                    else { esp32os_app::StreamingHttpStatus::Pending },
                http_status: Some(200),
                available: remaining.min(32 * 1024) as u32,
                worker_running: remaining != 0,
            })
        }
        fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
            let start = self.offset.get();
            let count = output.len().min(self.data.len() - start);
            output[..count].copy_from_slice(&self.data[start..start + count]);
            self.offset.set(start + count);
            Ok(count)
        }
        fn release(self) -> Result<(), Error> { self.released.set(true); Ok(()) }
    }

    #[derive(Default)]
    struct RestDisk {
        temporary: Vec<u8>,
        published: Vec<u8>,
        aborted: bool,
    }
    struct RestSink(Rc<RefCell<RestDisk>>);
    impl crate::ha_states_export::Sink for RestSink {
        fn append(&mut self, data: &[u8]) -> Result<(), Error> {
            self.0.borrow_mut().temporary.extend_from_slice(data);
            Ok(())
        }
        fn finish(&mut self) -> Result<(), Error> {
            let mut disk = self.0.borrow_mut();
            disk.published = core::mem::take(&mut disk.temporary);
            Ok(())
        }
        fn abort(&mut self) -> Result<(), Error> {
            let mut disk = self.0.borrow_mut();
            disk.temporary.clear();
            disk.aborted = true;
            Ok(())
        }
    }

    #[test]
    fn one_rest_response_exports_all_states_and_populates_live_discovery() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut buffer = [0; 4096];
        gallery.start_rest_cache([1; 32], &mut buffer).unwrap();
        assert!(!gallery.needs_websocket_cache());
        assert_eq!(gallery.read_live(8, token, 0, &mut buffer), Err(Error::BUSY.0));
        let data = format!(
            r#"[{{"entity_id":"sensor.one","state":"23","attributes":{{"friendly_name":"Room","extra":"{}"}}}},{{"entity_id":"switch.test","state":"on"}}]"#,
            "x".repeat(9000),
        ).into_bytes();
        let disk = Rc::new(RefCell::new(RestDisk::default()));
        let released = Rc::new(Cell::new(false));
        let mut export = crate::ha_states_export::Export::default();
        export.start(RestTransfer { data: data.clone(), offset: Cell::new(0), released: released.clone() },
            RestSink(disk.clone())).unwrap();
        let mut chunks = 0;
        loop {
            let result = export.tick_with_discovery(&mut buffer, |buffer, length| {
                chunks += 1;
                let written = disk.borrow().temporary.len();
                assert!(written >= length);
                assert_eq!(&disk.borrow().temporary[written - length..], &buffer[..length]);
                gallery.feed_rest_cache(buffer, length);
            }).unwrap_or_else(|failure| panic!("export failed: {}", failure.error.0));
            if result.is_some() {
                gallery.finish_rest_cache(&mut buffer, 1);
                break;
            }
        }
        assert!(chunks >= 3 && released.get());
        assert_eq!(disk.borrow().published, data);
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(1)));
        assert_eq!(gallery.catalog_entity_name(8, token, 0, &mut buffer).unwrap(), "Room");
        assert!(cache::load_for_source(&store, [1; 32]).unwrap().is_some());
    }

    #[test]
    fn large_rest_chunk_populates_discovery_without_losing_export_data() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut scratch = [0; 4096];
        gallery.start_rest_cache([1; 32], &mut scratch).unwrap();
        let data = format!(
            r#"[{{"entity_id":"sensor.one","state":"23","attributes":{{"friendly_name":"Room","extra":"{}"}}}}]"#,
            "x".repeat(40_000),
        ).into_bytes();
        let disk = Rc::new(RefCell::new(RestDisk::default()));
        let mut export = crate::ha_states_export::Export::default();
        export.start(RestTransfer {
            data: data.clone(), offset: Cell::new(0), released: Rc::new(Cell::new(false)),
        }, RestSink(disk.clone())).unwrap();
        let mut buffer = vec![0; 32 * 1024];
        let mut lengths = Vec::new();
        loop {
            let result = export.tick_with_discovery(&mut buffer, |buffer, length| {
                lengths.push(length);
                gallery.feed_rest_cache(buffer, length);
            }).unwrap();
            if result.is_some() { break; }
        }
        gallery.finish_rest_cache(&mut scratch, 1);
        assert_eq!(lengths[0], 32 * 1024);
        assert_eq!(disk.borrow().published, data);
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(1)));
        assert_eq!(gallery.catalog_entity_name(8, token, 0, &mut scratch).unwrap(), "Room");
    }

    #[test]
    fn cancelling_rest_discovery_aborts_the_shared_export() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut buffer = [0; 4096];
        gallery.start_rest_cache([1; 32], &mut buffer).unwrap();
        let disk = Rc::new(RefCell::new(RestDisk { published: b"old".to_vec(), ..RestDisk::default() }));
        let released = Rc::new(Cell::new(false));
        let mut export = crate::ha_states_export::Export::default();
        export.start(RestTransfer { data: b"[{\"entity_id\":\"sensor.one\"}]".to_vec(),
            offset: Cell::new(0), released: released.clone() }, RestSink(disk.clone())).unwrap();
        export.tick_with_discovery(&mut buffer, |buffer, length| gallery.feed_rest_cache(buffer, length))
            .unwrap_or_else(|failure| panic!("export failed: {}", failure.error.0));
        gallery.stop_catalog(8, token).unwrap();
        assert!(gallery.take_rest_export_cancellation());
        assert!(export.cancel().is_ok());
        assert!(released.get() && disk.borrow().aborted);
        assert_eq!(disk.borrow().published, b"old");
        assert!(!gallery.take_rest_export_cancellation());
    }

    #[test]
    fn filtering_failure_keeps_the_complete_export_and_previous_cache() {
        let store = CacheStore::default();
        let source = [1; 32];
        let mut initial = cache::RestRefresh::new_for_source(&store, source).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let old = initial.finish(&store).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut buffer = [0; 4096];
        gallery.start_rest_cache(source, &mut buffer).unwrap();
        let data = format!(r#"[{{"entity_id":"sensor.{}"}}]"#, "x".repeat(512)).into_bytes();
        let disk = Rc::new(RefCell::new(RestDisk::default()));
        let mut export = crate::ha_states_export::Export::default();
        export.start(RestTransfer { data: data.clone(), offset: Cell::new(0), released: Rc::new(Cell::new(false)) },
            RestSink(disk.clone())).unwrap();
        loop {
            let result = export.tick_with_discovery(&mut buffer, |buffer, length| gallery.feed_rest_cache(buffer, length))
                .unwrap_or_else(|failure| panic!("export failed: {}", failure.error.0));
            if result.is_some() {
                gallery.finish_rest_cache(&mut buffer, 1);
                break;
            }
        }
        assert_eq!(disk.borrow().published, data);
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Failed(Error::INVALID)));
        assert_eq!(gallery.take_cache_failure(), Some(Error::INVALID.0));
        assert_eq!(cache::load_for_source(&store, source).unwrap(), Some(old));
    }

    #[test]
    fn failed_discovery_cleanup_does_not_cancel_the_remaining_export() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut buffer = [0; 4096];
        gallery.start_rest_cache([1; 32], &mut buffer).unwrap();
        let data = format!(
            r#"[{{"entity_id":"sensor.{}"}},{{"entity_id":"switch.test","attributes":{{"extra":"{}"}}}}]"#,
            "x".repeat(512), "y".repeat(9000),
        ).into_bytes();
        let disk = Rc::new(RefCell::new(RestDisk::default()));
        let mut export = crate::ha_states_export::Export::default();
        export.start(RestTransfer { data: data.clone(), offset: Cell::new(0), released: Rc::new(Cell::new(false)) },
            RestSink(disk.clone())).unwrap();
        assert!(export.tick_with_discovery(&mut buffer, |buffer, length| gallery.feed_rest_cache(buffer, length)).is_ok());
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Failed(Error::INVALID)));
        gallery.stop_catalog(8, token).unwrap();
        gallery.reset().unwrap();
        assert!(!gallery.take_rest_export_cancellation());
        assert_eq!(gallery.start_refresh(8, 0, 3), Err(Error::BUSY.0));
        loop {
            let result = export.tick_with_discovery(&mut buffer, |buffer, length| gallery.feed_rest_cache(buffer, length))
                .unwrap_or_else(|failure| panic!("export failed: {}", failure.error.0));
            if result.is_some() {
                gallery.finish_rest_cache(&mut buffer, 1);
                break;
            }
        }
        assert_eq!(disk.borrow().published, data);
        assert!(gallery.start_refresh(8, 2, 3).is_ok());
    }

    #[test]
    fn failed_rest_transfer_can_fall_back_to_websocket_discovery() {
        struct FailingTransfer { sent: Cell<bool>, released: Rc<Cell<bool>> }
        impl crate::ha_states_export::Transfer for FailingTransfer {
            fn poll(&self) -> Result<esp32os_app::StreamingHttpObservation, Error> {
                if self.sent.get() { return Err(Error::IO); }
                Ok(esp32os_app::StreamingHttpObservation {
                    status: esp32os_app::StreamingHttpStatus::Pending, http_status: Some(200),
                    available: br#"[{"entity_id":"sensor.partial"}"#.len() as u32, worker_running: true,
                })
            }
            fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
                let data = br#"[{"entity_id":"sensor.partial"}"#;
                output[..data.len()].copy_from_slice(data);
                self.sent.set(true);
                Ok(data.len())
            }
            fn release(self) -> Result<(), Error> { self.released.set(true); Ok(()) }
        }
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut buffer = [0; 4096];
        gallery.start_rest_cache([1; 32], &mut buffer).unwrap();
        let disk = Rc::new(RefCell::new(RestDisk::default()));
        let released = Rc::new(Cell::new(false));
        let mut export = crate::ha_states_export::Export::default();
        export.start(FailingTransfer { sent: Cell::new(false), released: released.clone() },
            RestSink(disk.clone())).unwrap();
        assert!(export.tick_with_discovery(&mut buffer, |buffer, length| gallery.feed_rest_cache(buffer, length)).is_ok());
        assert!(export.tick_with_discovery(&mut buffer, |buffer, length| gallery.feed_rest_cache(buffer, length)).is_err());
        gallery.abandon_rest_cache();
        assert!(released.get() && disk.borrow().aborted);
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Scanning));
        assert!(gallery.needs_websocket_cache());
        assert!(cache::load_for_source(&store, [1; 32]).unwrap().is_none());
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        assert!(matches!(gallery.chunk(
            br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.fallback"}]}"#,
            true, true, 1,
        ), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(1)));
    }

    #[test]
    fn discovery_cache_reads_and_writes_use_the_service_transfer_buffer() {
        #[derive(Default)]
        struct TrackedStore {
            inner: CacheStore,
            buffer: Cell<usize>,
            reads: Cell<usize>,
            writes: Cell<usize>,
        }
        impl TrackedStore {
            fn check(&self, bytes: &[u8]) {
                let start = self.buffer.get();
                let pointer = bytes.as_ptr() as usize;
                assert!(pointer >= start && pointer + bytes.len() <= start + 4096);
            }
        }
        impl cache::Store for TrackedStore {
            type Error = crate::StorageError;
            fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error> {
                self.check(output);
                self.reads.set(self.reads.get() + 1);
                self.inner.read(name, offset, output)
            }
            fn reset(&self, name: &str) -> Result<(), Self::Error> { self.inner.reset(name) }
            fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
                self.check(data);
                self.writes.set(self.writes.get() + 1);
                self.inner.append(name, offset, data)
            }
            fn publish(&self, data: &[u8]) -> Result<(), Self::Error> {
                self.check(data);
                self.writes.set(self.writes.get() + 1);
                self.inner.publish(data)
            }
        }

        let store = TrackedStore::default();
        let mut buffer = [0; 4096];
        store.buffer.set(buffer.as_ptr() as usize);
        let source = [1; 32];
        let plan = cache::prepare_websocket(&store, &mut buffer).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(WebSocketJob { id: 2, source, plan, cancelled: false });
        let response = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.one"}"#;
        buffer[..response.len()].copy_from_slice(response);
        assert!(matches!(
            chunk_to_completion(&mut gallery, &mut buffer, response.len(), true, false, 1),
            Ok(StreamEvent::Pending)
        ));
        let (done, count) = gallery.read_live(8, token, 0, &mut buffer).unwrap();
        assert!(!done && count > 0);
        let ignored = "x".repeat(1500);
        for index in 0..800 {
            let record = format!(r#",{{"entity_id":"sensor.item_{index}","attributes":{{"ignored":"{ignored}"}}}}"#);
            buffer[..record.len()].copy_from_slice(record.as_bytes());
            assert!(matches!(
                chunk_to_completion(&mut gallery, &mut buffer, record.len(), false, false, 2),
                Ok(StreamEvent::Pending)
            ));
        }
        buffer[..2].copy_from_slice(b"]}");
        assert!(matches!(
            chunk_to_completion(&mut gallery, &mut buffer, 2, false, true, 3),
            Ok(StreamEvent::Finished(2))
        ));
        let mut offset = 0u32;
        loop {
            let (done, count) = gallery.read_live(8, token, offset, &mut buffer).unwrap();
            offset += count as u32;
            if done { break; }
            assert!(count > 0);
        }
        assert!(offset > 4096);
        assert_eq!(gallery.catalog_entity_name(8, token, 800, &mut buffer).unwrap(), "sensor.item_799");
        gallery.stop_catalog(8, token).unwrap();
        let (cached, _, _) = loop {
            match gallery.open_cached(8, 3, source, &mut buffer) {
                Err(code) if code == Error::BUSY.0 => continue,
                result => break result.unwrap(),
            }
        };
        assert!(gallery.read_cached(8, cached, source, 0, &mut buffer).unwrap().1 > 0);
        assert!(store.reads.get() > 0 && store.writes.get() > 0);
    }

    #[test]
    fn large_catalog_consumption_reads_through_the_shared_buffer() {
        struct TestSocket {
            bytes: Vec<u8>,
            reads: Rc<RefCell<Vec<(usize, usize)>>>,
            acknowledgements: Rc<Cell<usize>>,
        }
        impl Socket for TestSocket {
            fn poll(&self) -> Result<esp32os_app::AsyncWebSocketObservation, Error> { Err(Error::UNSUPPORTED) }
            fn send(&self, _: &str, _: u32) -> Result<(), Error> { Err(Error::UNSUPPORTED) }
            fn take_send_result(&self) -> Result<(), Error> { Err(Error::UNSUPPORTED) }
            fn receive(&self, _: &mut [u8]) -> Result<usize, Error> { Err(Error::UNSUPPORTED) }
            fn close(&self) -> Result<(), Error> { Ok(()) }
            fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize, Error> {
                let bytes = self.bytes.get(offset as usize..).ok_or(Error::INVALID)?;
                let count = bytes.len().min(output.len());
                output[..count].copy_from_slice(&bytes[..count]);
                self.reads.borrow_mut().push((output.len(), output.as_ptr() as usize));
                Ok(count)
            }
            fn acknowledge(&self) -> Result<(), Error> {
                self.acknowledgements.set(self.acknowledgements.get() + 1);
                Ok(())
            }
        }

        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_browser(8, "media-source://root").unwrap();
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        let bytes = format!(
            r#"{{"type":"result","id":2,"success":true,"result":{{"children":[],"padding":"{}"}}}}"#,
            "x".repeat(hati_core::ha::MAX_MESSAGE_BYTES),
        ).into_bytes();
        let length = bytes.len();
        let reads = Rc::new(RefCell::new(Vec::new()));
        let acknowledgements = Rc::new(Cell::new(0));
        let mut session = Session::new(TestSocket { bytes, reads: reads.clone(), acknowledgements: acknowledgements.clone() }, String::new(), 0);
        let mut buffer = [0; 4096];
        let address = buffer.as_ptr() as usize;
        gallery.consume_large(2, length, &mut session, &mut buffer).unwrap();
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(0)));
        assert_eq!(acknowledgements.get(), 1);
        assert!(reads.borrow().iter().all(|(size, pointer)| *size <= 4096 && *pointer == address));
        assert!(reads.borrow().len() > 1);
    }

    #[test]
    fn offline_cache_validation_yields_and_remains_bound_to_owner_and_source() {
        let store = CacheStore::default();
        let source = [7; 32];
        let mut refresh = cache::RestRefresh::new_for_source(&store, source).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"}]"#).unwrap();
        refresh.finish(&store).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let mut scratch = [0; 4096];
        assert_eq!(gallery.open_cached(8, 3, source, &mut scratch), Err(Error::BUSY.0));
        assert_eq!(gallery.open_cached(9, 3, source, &mut scratch), Err(Error::NO_PEER.0));
        assert_eq!(gallery.start_sensors(8, 0), Err(Error::BUSY.0));
        let (token, count, length) = loop {
            match gallery.open_cached(8, 3, source, &mut scratch) {
                Err(code) if code == Error::BUSY.0 => continue,
                result => break result.unwrap(),
            }
        };
        assert_eq!(count, 1);
        let mut bytes = [0; 128];
        assert_eq!(gallery.read_cached(9, token, source, 0, &mut bytes), Err(Error::NO_PEER.0));
        assert_eq!(gallery.read_cached(8, token, [8; 32], 0, &mut bytes), Err(Error::NO_PEER.0));
        assert_eq!(gallery.catalog_bytes(8, token, 0, &mut bytes), Err(Error::NO_PEER.0));
        assert_eq!(gallery.catalog_image_title(8, token, 0, &mut [0; 4096]), Err(Error::NO_PEER.0));
        assert_eq!(gallery.read_cached(8, token, source, 0, &mut bytes).unwrap(), (length, length as usize));
        gallery.reset().unwrap();
        assert!(gallery.read_cached(8, token, source, 0, &mut bytes).is_ok());
        gallery.invalidate_cache();
        assert_eq!(gallery.read_cached(8, token, source, 0, &mut bytes), Err(Error::NO_PEER.0));
    }

    #[test]
    fn live_reads_wait_for_refresh_and_end_only_after_commit() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        let mut bytes = [0; 128];
        assert_eq!(gallery.read_live(8, token, 0, &mut bytes), Err(Error::BUSY.0));
        assert_eq!(gallery.read_live(9, token, 0, &mut bytes), Err(Error::NO_PEER.0));
        let mut refresh = cache::RestRefresh::new_for_source(&store, [1; 32]).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        gallery.catalog.as_mut().unwrap().1.set_cached(manifest).unwrap();
        let (done, count) = gallery.read_live(8, token, 0, &mut bytes).unwrap();
        assert!(done);
        assert_eq!(&bytes[..count], br#"[["sensor.example","sensor.example"]]"#);
    }

    #[test]
    fn websocket_refresh_routes_events_and_streams_one_cache_for_all_categories() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let event = br#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#;
        assert!(matches!(gallery.chunk(&event[..13], true, false, 1), Ok(StreamEvent::Pending)));
        match gallery.chunk(&event[13..], false, true, 1).unwrap() {
            StreamEvent::Message(actual) => assert_eq!(actual, event),
            _ => panic!("event was not routed"),
        }
        assert!(store.0.borrow().is_empty());
        let first = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.one"},"#;
        assert!(matches!(gallery.chunk(first, true, false, 2), Ok(StreamEvent::Pending)));
        let mut bytes = [0; 128];
        let (done, count) = gallery.read_live(8, token, 0, &mut bytes).unwrap();
        assert!(!done);
        assert!(bytes[..count].windows(b"sensor.one".len()).any(|part| part == b"sensor.one"));
        let last = br#"{"entity_id":"switch.two"}]}"#;
        assert!(matches!(gallery.chunk(last, false, true, 3), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(1)));
        gallery.stop_catalog(8, token).unwrap();
        let switches = gallery.start_switches(8, 4).unwrap();
        assert_eq!(gallery.catalog_status(8, switches), Ok(Status::Ready(1)));
        assert_eq!(gallery.catalog_entity_name(8, switches, 0, &mut [0; 4096]).unwrap(), "switch.two");
    }

    #[test]
    fn reordered_event_result_does_not_interrupt_discovery_or_hide_panel_state() {
        let expected = br#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#;
        for result in [
            r#"[{"entity_id":"sensor.unrelated"}]"#, r#"{"nested":[1,2,3]}"#,
            r#""a,} string""#, "123", "true", "null",
        ] {
            for chunk_size in [1, 7, 4096] {
                let store = CacheStore::default();
                let mut gallery = Gallery::default();
                gallery.configure_cache(&store);
                gallery.acquire(8).unwrap();
                gallery.start_refresh(8, 0, 3).unwrap();
                gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
                let event = format!(
                    r#"{{"result":{result},"id":1,"type":"event","event":{{"event_type":"state_changed","data":{{"entity_id":"light.room","new_state":null}}}}}}"#,
                );
                let chunks: Vec<_> = event.as_bytes().chunks(chunk_size).collect();
                for (index, chunk) in chunks.iter().enumerate() {
                    match gallery.chunk(chunk, index == 0, index + 1 == chunks.len(), 1).unwrap() {
                        StreamEvent::Pending if index + 1 < chunks.len() => {}
                        StreamEvent::Message(actual) if index + 1 == chunks.len() => {
                            assert_eq!(ha::parse_message(&actual), ha::parse_message(expected));
                            assert!(!actual.windows(b"sensor.unrelated".len()).any(|part| part == b"sensor.unrelated"));
                        }
                        _ => panic!("event was not routed"),
                    }
                }
                assert!(matches!(
                    gallery.chunk(br#"{"id":2,"type":"result","success":true,"result":[]}"#, true, true, 2),
                    Ok(StreamEvent::Finished(2))
                ));
            }
        }
    }

    #[test]
    fn reordered_event_is_not_reparsed_after_its_type_is_known() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let deep = format!("{}0{}", "[".repeat(32), "]".repeat(32));
        let event = format!(
            r#"{{"result":{{}},"id":1,"type":"event","irrelevant":{deep},"event":{{"event_type":"state_changed","data":{{"entity_id":"light.room","new_state":null}}}}}}"#,
        );
        match gallery.chunk(event.as_bytes(), true, true, 1).unwrap() {
            StreamEvent::Message(actual) => assert!(ha::parse_message(&actual).unwrap().is_some()),
            _ => panic!("event was not routed"),
        }
    }

    #[test]
    fn reordered_large_discovery_never_buffers_the_result_as_a_message() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        assert!(matches!(gallery.chunk(br#"{"result":["#, true, false, 1), Ok(StreamEvent::Pending)));
        let ignored = "x".repeat(1500);
        for index in 0..800 {
            let state = format!(
                r#"{}{{"entity_id":"sensor.item_{index}","attributes":{{"ignored":"{ignored}"}}}}"#,
                if index == 0 { "" } else { "," },
            );
            assert!(matches!(gallery.chunk(state.as_bytes(), false, false, 2), Ok(StreamEvent::Pending)));
            match &gallery.stream_message {
                Some(StreamMessage::Candidate { raw: Some(raw), .. }) => {
                    assert_eq!(raw.as_slice(), br#"{"result":null"#);
                }
                _ => panic!("missing unidentified response"),
            }
        }
        assert!(matches!(
            gallery.chunk(br#"],"id":2,"type":"result","success":true}"#, false, true, 3),
            Ok(StreamEvent::Finished(2))
        ));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(800)));
    }

    #[test]
    fn reordered_event_discards_a_large_unrelated_result() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        assert!(matches!(gallery.chunk(br#"{"result":["#, true, false, 1), Ok(StreamEvent::Pending)));
        let ignored = "x".repeat(1500);
        for index in 0..800 {
            let state = format!(
                r#"{}{{"entity_id":"sensor.stale_{index}","attributes":{{"ignored":"{ignored}"}}}}"#,
                if index == 0 { "" } else { "," },
            );
            assert!(matches!(gallery.chunk(state.as_bytes(), false, false, 2), Ok(StreamEvent::Pending)));
        }
        let tail = br#"],"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#;
        match gallery.chunk(tail, false, true, 3).unwrap() {
            StreamEvent::Message(actual) => {
                assert!(actual.len() < 256);
                assert!(ha::parse_message(&actual).unwrap().is_some());
            }
            _ => panic!("event was not routed"),
        }
        assert!(matches!(
            gallery.chunk(br#"{"id":2,"type":"result","success":true,"result":[]}"#, true, true, 4),
            Ok(StreamEvent::Finished(2))
        ));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(0)));
    }

    #[test]
    fn websocket_large_catalog_is_filtered_incrementally() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        assert!(matches!(gallery.chunk(br#"{"id":2,"type":"result","success":true,"result":["#, true, false, 1), Ok(StreamEvent::Pending)));
        let ignored = "x".repeat(1500);
        for index in 0..800 {
            let state = format!(
                r#"{}{{"entity_id":"sensor.item_{index}","attributes":{{"ignored":"{ignored}"}}}}"#,
                if index == 0 { "" } else { "," },
            );
            assert!(state.len() < 4096);
            assert!(matches!(gallery.chunk(state.as_bytes(), false, false, 2), Ok(StreamEvent::Pending)));
            assert!(matches!(&gallery.stream_message, Some(StreamMessage::Expected(_))));
        }
        assert!(matches!(gallery.chunk(b"]}", false, true, 3), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(800)));
        assert_eq!(gallery.catalog_entity_name(8, token, 799, &mut [0; 4096]).unwrap(), "sensor.item_799");
    }

    #[test]
    fn websocket_reordered_metadata_and_cancellation_preserve_published_cache() {
        let store = CacheStore::default();
        let source = [1; 32];
        let mut initial = cache::RestRefresh::new_for_source(&store, source).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let old = initial.finish(&store).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, source));
        let first = br#"{"result":[{"entity_id":"sensor.new"}],"#;
        assert!(matches!(gallery.chunk(first, true, false, 2), Ok(StreamEvent::Pending)));
        assert_eq!(gallery.read_live(8, token, 0, &mut [0; 128]), Err(Error::BUSY.0));
        gallery.stop_catalog(8, token).unwrap();
        assert_eq!(gallery.start_sensors(8, 2), Err(Error::BUSY.0));
        let last = br#""success":true,"type":"result","id":2}"#;
        assert!(matches!(gallery.chunk(last, false, true, 3), Ok(StreamEvent::Finished(2))));
        assert_eq!(cache::load_for_source(&store, source).unwrap(), Some(old));
        assert!(gallery.start_sensors(8, 4).is_ok());
    }

    #[test]
    fn late_unrelated_result_with_reordered_fields_does_not_replace_cache() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let other = br#"{"result":[{"entity_id":"sensor.stale"}],"id":99,"type":"result","success":true}"#;
        assert!(matches!(gallery.chunk(other, true, true, 1), Ok(StreamEvent::Pending)));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Scanning));
        assert!(!store.0.borrow().contains_key("manifest.json"));
        let expected = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.current"}]}"#;
        assert!(matches!(gallery.chunk(expected, true, true, 2), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_entity_name(8, token, 0, &mut [0; 4096]).unwrap(), "sensor.current");
    }

    #[test]
    fn unidentified_unrelated_result_errors_do_not_fail_discovery() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));

        assert!(matches!(gallery.chunk(br#"{"result":{"not":"a state array"},"#, true, false, 1), Ok(StreamEvent::Pending)));
        assert!(matches!(gallery.chunk(br#""id":99,"type":"result","success":true}"#, false, true, 1), Ok(StreamEvent::Pending)));
        let oversized = format!(r#"{{"result":[{{"entity_id":"sensor.{}"}}"#, "x".repeat(512));
        assert!(matches!(gallery.chunk(oversized.as_bytes(), true, false, 2), Ok(StreamEvent::Pending)));
        assert!(matches!(gallery.chunk(br#"],"id":99,"type":"result","success":true}"#, false, true, 2), Ok(StreamEvent::Pending)));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Scanning));

        let expected = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.current"}]}"#;
        assert!(matches!(gallery.chunk(expected, true, true, 3), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_entity_name(8, token, 0, &mut [0; 4096]).unwrap(), "sensor.current");
    }

    #[test]
    fn unidentified_expected_result_error_is_reported_after_identity_arrives() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let oversized = format!(r#"{{"result":[{{"entity_id":"sensor.{}"}}"#, "x".repeat(512));
        assert!(matches!(gallery.chunk(oversized.as_bytes(), true, false, 1), Ok(StreamEvent::Pending)));
        assert!(matches!(gallery.chunk(br#"],"id":2,"type":"result","success":true}"#, false, true, 2), Ok(StreamEvent::Finished(2))));
        assert!(matches!(gallery.catalog_status(8, token), Ok(Status::Failed(_))));
        assert!(gallery.take_cache_failure().is_some());
        assert!(!store.0.borrow().contains_key("manifest.json"));
    }

    #[test]
    fn unidentified_quota_failure_is_attributed_to_the_matching_response() {
        let store = CacheStore::default();
        let mut initial = cache::RestRefresh::new_for_source(&store, [1; 32]).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let old = initial.finish(&store).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));

        store.1.set(true);
        assert!(matches!(gallery.chunk(br#"{"result":[{"entity_id":"sensor.other"}]"#, true, false, 1), Ok(StreamEvent::Pending)));
        assert!(matches!(gallery.chunk(br#","type":"result","id":99,"success":true}"#, false, true, 2), Ok(StreamEvent::Pending)));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Scanning));

        assert!(matches!(gallery.chunk(br#"{"result":["#, true, false, 3), Ok(StreamEvent::Pending)));
        store.1.set(true);
        assert!(matches!(gallery.chunk(br#"{"entity_id":"sensor.current"}]"#, false, false, 3), Ok(StreamEvent::Pending)));
        assert!(matches!(gallery.chunk(br#","type":"result","id":2,"success":true}"#, false, true, 4), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Failed(Error::MEDIA_TOO_LARGE)));
        assert_eq!(gallery.take_cache_failure(), Some(Error::MEDIA_TOO_LARGE.0));
        assert_eq!(cache::load_for_source(&store, [1; 32]).unwrap(), Some(old));
    }

    #[test]
    fn websocket_failed_refresh_reports_error_without_replacing_cache() {
        let store = CacheStore::default();
        let source = [1; 32];
        let mut initial = cache::RestRefresh::new_for_source(&store, source).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let old = initial.finish(&store).unwrap();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, source));
        let failure = br#"{"type":"result","id":2,"success":false,"error":{"code":"failed"}}"#;
        assert!(matches!(gallery.chunk(failure, true, true, 1), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Failed(Error::IO)));
        assert_eq!(gallery.take_cache_failure(), Some(Error::IO.0));
        assert_eq!(cache::load_for_source(&store, source).unwrap(), Some(old));
    }

    #[test]
    fn malformed_websocket_result_is_drained_before_releasing_request() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let invalid = br#"{"id":2,"type":"result","success":true,"result":[1"#;
        assert!(matches!(gallery.chunk(invalid, true, false, 1), Ok(StreamEvent::Pending)));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Scanning));
        assert!(matches!(gallery.chunk(b"ignored", false, false, 2), Ok(StreamEvent::Pending)));
        assert!(matches!(gallery.chunk(b"]}", false, true, 3), Ok(StreamEvent::Finished(2))));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Failed(Error::INVALID)));
        assert_eq!(gallery.take_cache_failure(), Some(Error::INVALID.0));
    }

    #[test]
    fn large_response_is_cached_once_and_reused_across_leases() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_sensors(8, 1).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let padding = "x".repeat(90);
        let mut states: Vec<_> = (0..951)
            .map(|index| format!(r#"{{"entity_id":"sensor.item_{index}","attributes":{{"friendly_name":"Item {index} {padding}"}}}}"#))
            .collect();
        states.push(r#"{"entity_id":"switch.lamp"}"#.into());
        let bytes = format!(r#"{{"id":2,"type":"result","success":true,"result":[{}]}}"#, states.join(",")).into_bytes();
        let chunks = bytes.chunks(4096);
        let total = chunks.len();
        for (index, chunk) in chunks.enumerate() {
            let result = gallery.chunk(chunk, index == 0, index + 1 == total, 2).unwrap();
            if index + 1 == total { assert!(matches!(result, StreamEvent::Finished(2))); }
            else { assert!(matches!(result, StreamEvent::Pending)); }
        }
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(951)));
        assert_eq!(gallery.catalog_image_title(8, token, 950, &mut [0; 4096]).unwrap(), "sensor.item_950");
        assert_eq!(gallery.catalog_entity_name(8, token, 950, &mut [0; 4096]).unwrap(), format!("Item 950 {padding}"));
        let mut streamed = Vec::new();
        let mut chunk = [0; 1024];
        assert_eq!(gallery.catalog_bytes(9, token, 0, &mut chunk), Err(Error::NO_PEER.0));
        assert_eq!(gallery.start_sensors(8, 3), Err(Error::BUSY.0));
        assert_eq!(gallery.acquire(9), Err(LeaseError::Busy));
        loop {
            let (length, count) = gallery.catalog_bytes(8, token, streamed.len() as u32, &mut chunk).unwrap();
            streamed.extend_from_slice(&chunk[..count]);
            if count == 0 { assert_eq!(streamed.len(), length as usize); break; }
        }
        assert!(streamed.len() > 64 * 1024);
        assert_eq!(streamed, *store.0.borrow().get("g0-c3.json").unwrap());
        assert!(streamed.windows(b"sensor.item_950".len()).any(|part| part == b"sensor.item_950"));
        gallery.release(8).unwrap();
        gallery.acquire(9).unwrap();
        let switches = gallery.start_switches(9, 3).unwrap();
        assert_eq!(gallery.catalog_status(9, switches), Ok(Status::Ready(1)));
        assert_eq!(gallery.catalog_image_title(9, switches, 0, &mut [0; 4096]).unwrap(), "switch.lamp");
        gallery.stop_catalog(9, switches).unwrap();
        let expired = gallery.start_sensors(9, 60_000_000_002).unwrap();
        assert_eq!(gallery.catalog_status(9, expired), Ok(Status::Scanning));
        gallery.stop_catalog(9, expired).unwrap();
        gallery.invalidate_cache();
        let sensors = gallery.start_sensors(9, 4).unwrap();
        assert_eq!(gallery.catalog_status(9, sensors), Ok(Status::Scanning));
    }

    #[test]
    fn cancelling_received_cache_job_drains_its_reply() {
        let store = CacheStore::default();
        let mut gallery = Gallery::default();
        gallery.configure_cache(&store);
        gallery.acquire(8).unwrap();
        let token = gallery.start_sensors(8, 0).unwrap();
        gallery.websocket_cache_job = Some(websocket_job(&store, [1; 32]));
        let response = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.a"}"#;
        assert!(matches!(gallery.chunk(response, true, false, 1), Ok(StreamEvent::Pending)));
        gallery.stop_catalog(8, token).unwrap();
        assert_eq!(gallery.start_switches(8, 1), Err(Error::BUSY.0));
        assert!(matches!(gallery.chunk(b"]}", false, true, 2), Ok(StreamEvent::Finished(2))));
        assert!(gallery.start_switches(8, 1).is_ok());
    }

    #[test]
    fn energy_catalog_uses_configured_sources_not_all_sensors() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_energy(8, 0).unwrap();
        gallery.catalog.as_mut().unwrap().1.advance(|request| {
            assert_eq!(request, Request::Energy);
            Ok(2)
        });
        let response = br#"{"id":2,"type":"result","success":true,"result":{"energy_sources":[{"type":"grid","flow_from":[{"stat_energy_from":"utility:import"}]},{"type":"gas","stat_energy_from":"sensor.gas"}]}}"#;
        assert_eq!(gallery.route(response.to_vec()), Ok(None));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Ready(3)));
        assert_eq!(gallery.catalog_image_title(8, token, 0, &mut [0; 4096]).unwrap(), "consumption_total");
        assert_eq!(gallery.catalog_entity_name(8, token, 0, &mut [0; 4096]).unwrap(), "House consumed");
        assert_eq!(gallery.catalog_image_title(8, token, 1, &mut [0; 4096]).unwrap(), "utility:import");
        assert_eq!(gallery.catalog_image_title(8, token, 2, &mut [0; 4096]).unwrap(), "sensor.gas");
    }

    #[test]
    fn folder_selection_is_owner_scoped_and_keeps_media_ids_private() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_catalog(8, "media-source://private-root").unwrap();
        assert_eq!(gallery.catalog_location(8, token), Err(Error::INVALID.0));
        assert_eq!(gallery.catalog_child(8, token, 0, 0), Err(Error::BUSY.0));
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        let root = br#"{"type":"result","id":2,"success":true,"result":{"children":[{"media_content_id":"media-source://private-folder","title":"Family","can_expand":true}]}}"#;
        assert_eq!(gallery.route(root.to_vec()), Ok(None));
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(3));
        let child = br#"{"type":"result","id":3,"success":true,"result":{"children":[]}}"#;
        assert_eq!(gallery.route(child.to_vec()), Ok(None));
        gallery.catalog.as_mut().unwrap().1.advance(|_| panic!("scan is complete"));

        assert_eq!(gallery.catalog_location(8, token), Err(Error::INVALID.0));
        assert_eq!(gallery.catalog_child(8, token, 0, 0), Ok(Some((1, "Family"))));
        assert_eq!(gallery.catalog_child(8, token, 0, 1), Ok(None));
        assert_eq!(gallery.catalog_child(9, token, 0, 0), Err(Error::NO_PEER.0));
        assert_eq!(gallery.catalog_child(8, token, 2, 0), Err(Error::INVALID.0));
        assert_eq!(gallery.rebase_catalog(9, token, 1), Err(Error::NO_PEER.0));
        assert_eq!(gallery.rebase_catalog(8, token, 1), Ok(()));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Scanning));
        gallery.catalog.as_mut().unwrap().1.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://private-folder"));
            Ok(4)
        });
    }

    #[test]
    fn browser_navigation_remains_owner_scoped() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_browser(8, "media-source://private-root").unwrap();
        assert_eq!(gallery.catalog_location(8, token), Err(Error::BUSY.0));
        assert_eq!(gallery.catalog_location(9, token), Err(Error::NO_PEER.0));
        assert_eq!(gallery.catalog_location(8, token + 1), Err(Error::NO_PEER.0));
        assert_eq!(gallery.navigate_catalog(8, token, Some(1)), Err(Error::BUSY.0));
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        let root = br#"{"type":"result","id":2,"success":true,"result":{"children":[{"media_content_id":"media-source://private-folder","title":"Family","can_expand":true}]}}"#;
        assert_eq!(gallery.route(root.to_vec()), Ok(None));
        assert_eq!(gallery.catalog_location(8, token), Ok("media-source://private-root"));
        assert_eq!(gallery.catalog_child(8, token, 0, 0), Ok(Some((1, "Family"))));
        assert_eq!(gallery.navigate_catalog(9, token, Some(1)), Err(Error::NO_PEER.0));
        assert_eq!(gallery.navigate_catalog(8, token + 1, Some(1)), Err(Error::NO_PEER.0));
        assert_eq!(gallery.navigate_catalog(8, token, Some(1)), Ok(()));
        assert_eq!(gallery.catalog_location(8, token), Err(Error::BUSY.0));
        gallery.catalog.as_mut().unwrap().1.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://private-folder"));
            Ok(3)
        });
        assert_eq!(gallery.navigate_catalog(8, token, None), Err(Error::BUSY.0));
        assert_eq!(
            gallery.route(br#"{"type":"result","id":3,"success":true,"result":{"children":[]}}"#.to_vec()),
            Ok(None)
        );
        assert_eq!(gallery.catalog_location(8, token), Ok("media-source://private-folder"));
        assert_eq!(gallery.navigate_catalog(8, token, None), Ok(()));
        gallery.catalog.as_mut().unwrap().1.advance(|id| {
            assert_eq!(id, Request::Browse("media-source://private-root"));
            Ok(4)
        });
    }

    #[test]
    fn entity_and_catalog_operations_do_not_overlap() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_catalog(8, "media-source://root").unwrap();
        assert_eq!(
            gallery.open_entity_fetch(8, "camera.garden", || panic!("must not start transfer")),
            Err(Error::BUSY.0)
        );
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        gallery.stop_catalog(8, token).unwrap();
        assert_eq!(
            gallery.open_entity_fetch(8, "camera.garden", || panic!("must not start transfer")),
            Err(Error::BUSY.0)
        );
        gallery.route(br#"{"type":"result","id":2,"success":true,"result":{"children":[]}}"#.to_vec()).unwrap();

        gallery.fetch = Some((1, Fetch::new(3).unwrap()));
        assert_eq!(gallery.start_catalog(8, "media-source://root"), Err(Error::BUSY.0));
        assert_eq!(
            gallery.open_entity_fetch(8, "camera.garden", || panic!("must not start transfer")),
            Err(Error::BUSY.0)
        );
        gallery.stop_fetch(8, 1).unwrap();
        assert_eq!(gallery.start_catalog(8, "media-source://root"), Err(Error::BUSY.0));
        gallery.route(br#"{"type":"result","id":3,"success":true,"result":{"url":"/image"}}"#.to_vec()).unwrap();
        assert!(gallery.start_catalog(8, "media-source://root").is_ok());
    }

    #[test]
    fn routes_only_owner_results_and_drops_orphaned_replies() {
        let mut gallery = Gallery::default();
        gallery.reset().unwrap();
        assert_eq!(gallery.acquire(8), Ok(true));
        let slot = gallery.slot(8).unwrap();
        gallery.track(slot, 8, 2);
        assert_eq!(gallery.slot(8), Err(Error::BUSY.0));
        let unrelated = br#"{"type":"result","id":3,"success":true}"#.to_vec();
        assert_eq!(gallery.route(unrelated.clone()), Ok(Some(unrelated)));
        let reply = br#"{"type":"result","id":2,"success":true,"result":{}}"#.to_vec();
        assert_eq!(gallery.route(reply), Ok(None));
        assert_eq!(gallery.slot(8), Err(Error::BUSY.0));
        let mut output = [0; document_wire::MAX_FRAME];
        let length = gallery
            .dispatch(9, Connection::Ready, &[1, gallery::MEDIA_STATUS], &mut output, &mut MissingSocket)
            .unwrap();
        assert_eq!(
            document_wire::decode_response(&output[..length], gallery::MEDIA_STATUS).unwrap().0,
            Error::NO_PEER.0
        );
        let length = gallery
            .dispatch(8, Connection::Ready, &[1, gallery::MEDIA_STATUS], &mut output, &mut MissingSocket)
            .unwrap();
        let (_, body) = document_wire::decode_response(&output[..length], gallery::MEDIA_STATUS).unwrap();
        assert_eq!(u32::from_le_bytes(body[9..13].try_into().unwrap()), 1);
        let mut ack = vec![1, gallery::MEDIA_ACK];
        ack.extend_from_slice(&1u32.to_le_bytes());
        assert!(gallery.dispatch(8, Connection::Ready, &ack, &mut output, &mut MissingSocket).is_some());
        let slot = gallery.slot(8).unwrap();
        gallery.track(slot, 8, 4);
        gallery.peer_exit(8).unwrap();
        assert_eq!(gallery.acquire(9), Ok(true));
        let orphan = br#"{"type":"result","id":4,"success":true}"#.to_vec();
        assert_eq!(gallery.route(orphan), Ok(None));
        assert!(gallery.slot(9).is_ok());
    }

    #[test]
    fn cancelled_catalog_reply_is_discarded_before_next_owner_can_start() {
        let mut gallery = Gallery::default();
        assert_eq!(gallery.acquire(8), Ok(true));
        let token = gallery.start_catalog(8, "media-source://root").unwrap();
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        assert_eq!(gallery.catalog_status(9, token), Err(Error::NO_PEER.0));
        assert_eq!(gallery.stop_catalog(8, token), Ok(()));
        gallery.release(8).unwrap();
        gallery.acquire(9).unwrap();
        assert_eq!(gallery.start_catalog(9, "media-source://root"), Err(Error::BUSY.0));
        let reply =
            br#"{"type":"result","id":2,"success":true,"result":{"url":"https://example.test/?secret=signed"}}"#
                .to_vec();
        assert_eq!(gallery.route(reply), Ok(None));
        let next = gallery.start_catalog(9, "media-source://root").unwrap();
        assert_ne!(token, next);
        assert_eq!(gallery.catalog_status(9, token), Err(Error::NO_PEER.0));
    }

    #[test]
    fn malformed_catalog_result_is_private_and_reports_failure() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_catalog(8, "media-source://root").unwrap();
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        let reply =
            br#"{"type":"result","id":2,"success":true,"result":{"children":"media-source://private"}}"#.to_vec();
        assert_eq!(gallery.route(reply), Ok(None));
        assert_eq!(gallery.catalog_status(8, token), Ok(Status::Failed(Error::INVALID)));
        gallery.stop_catalog(8, token).unwrap();
        assert_eq!(gallery.catalog_status(8, token), Err(Error::NO_PEER.0));
    }

    #[test]
    fn failed_browser_never_returns_location() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_browser(8, "media-source://root").unwrap();
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        assert_eq!(gallery.route(br#"{"type":"result","id":2,"success":false}"#.to_vec()), Ok(None));
        assert_eq!(gallery.catalog_location(8, token), Err(Error::IO.0));
        gallery.release(8).unwrap();
        gallery.acquire(9).unwrap();
        assert_eq!(gallery.catalog_location(9, token), Err(Error::NO_PEER.0));
    }

    #[test]
    fn cancelled_resolve_is_private_after_owner_exit() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        gallery.fetch = Some((1, Fetch::new(3).unwrap()));
        gallery.peer_exit(8).unwrap();
        gallery.acquire(9).unwrap();
        assert_eq!(gallery.start_catalog(9, "media-source://root"), Err(Error::BUSY.0));
        let reply =
            br#"{"type":"result","id":3,"success":true,"result":{"url":"https://example.test/?signature=secret"}}"#
                .to_vec();
        assert_eq!(gallery.route(reply), Ok(None));
        assert!(gallery.start_catalog(9, "media-source://root").is_ok());
    }

    #[test]
    fn reset_invalidates_a_catalog_and_its_late_reply_tracking() {
        let mut gallery = Gallery::default();
        gallery.acquire(8).unwrap();
        let token = gallery.start_catalog(8, "media-source://root").unwrap();
        gallery.catalog.as_mut().unwrap().1.advance(|_| Ok(2));
        gallery.stop_catalog(8, token).unwrap();
        assert!(gallery.catalog_owns(2));
        gallery.reset().unwrap();
        assert!(!gallery.catalog_owns(2));
        assert_eq!(gallery.catalog_status(8, token), Err(Error::NO_PEER.0));
        assert_ne!(gallery.start_catalog(8, "media-source://root").unwrap(), token);
    }
}
