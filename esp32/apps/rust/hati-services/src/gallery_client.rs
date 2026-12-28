//! Independent Gallery lease and result inbox on the shared HA session.

use crate::{
    gallery_catalog::{Catalog, Request, Status},
    gallery_fetch::Fetch,
    ha_session::{Session, Socket},
};
use alloc::vec::Vec;
use esp32os_app::{Error, StreamingGet};
use hati_core::{
    desktop_lease::{Lease, LeaseError},
    document_wire, gallery, gallery_media_json, ha,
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

#[derive(Default)]
pub struct Gallery<'a> {
    lease: Lease,
    inbox: Inbox,
    pending: [Option<Pending>; 8],
    external_deadline: u64,
    catalog: Option<(u32, Catalog)>,
    catalog_orphan: Option<u64>,
    next_catalog: u32,
    fetch: Option<(u32, Fetch<StreamingGet<'a>>)>,
    fetch_orphan: Option<u64>,
    next_fetch: u32,
}

impl<'a> Gallery<'a> {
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
        self.inbox.clear()?;
        let cleanup = self.discard_fetch();
        self.pending = [None; 8];
        self.catalog = None;
        self.catalog_orphan = None;
        self.fetch_orphan = None;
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
        if let Some((_, catalog)) = self.catalog.take() {
            self.catalog_orphan = catalog.pending();
        }
        result
    }

    pub fn start_catalog(&mut self, peer: u32, root: &str) -> Result<u32, i32> {
        self.start_catalog_mode(peer, root, false)
    }

    pub fn start_browser(&mut self, peer: u32, root: &str) -> Result<u32, i32> {
        self.start_catalog_mode(peer, root, true)
    }

    pub fn start_cameras(&mut self, peer: u32) -> Result<u32, i32> {
        self.start_entities(peer, Catalog::cameras)
    }

    pub fn start_switches(&mut self, peer: u32) -> Result<u32, i32> {
        self.start_entities(peer, Catalog::switches)
    }

    pub fn start_climates(&mut self, peer: u32) -> Result<u32, i32> {
        self.start_entities(peer, Catalog::climates)
    }

    pub fn start_sensors(&mut self, peer: u32) -> Result<u32, i32> {
        self.start_entities(peer, Catalog::sensors)
    }

    pub fn start_media_players(&mut self, peer: u32) -> Result<u32, i32> {
        self.start_entities(peer, Catalog::media_players)
    }

    pub fn start_other_entities(&mut self, peer: u32) -> Result<u32, i32> {
        self.start_entities(peer, Catalog::other_entities)
    }

    fn start_entities(&mut self, peer: u32, create: fn() -> Result<Catalog, Error>) -> Result<u32, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.catalog.is_some()
            || self.catalog_orphan.is_some()
            || self.fetch.is_some()
            || self.fetch_orphan.is_some()
        {
            return Err(Error::BUSY.0);
        }
        let token = self.next_catalog.checked_add(1).ok_or(Error::INVALID.0)?;
        let catalog = create().map_err(|error| error.0)?;
        self.next_catalog = token;
        self.catalog = Some((token, catalog));
        Ok(token)
    }

    fn start_catalog_mode(&mut self, peer: u32, root: &str, browsing: bool) -> Result<u32, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        if self.catalog.is_some()
            || self.catalog_orphan.is_some()
            || self.fetch.is_some()
            || self.fetch_orphan.is_some()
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

    pub fn catalog_image_title(&self, peer: u32, token: u32, index: usize) -> Result<&str, i32> {
        self.catalog_text(peer, token, index, false)
    }

    pub fn catalog_entity_name(&self, peer: u32, token: u32, index: usize) -> Result<&str, i32> {
        self.catalog_text(peer, token, index, true)
    }

    fn catalog_text(&self, peer: u32, token: u32, index: usize, friendly_name: bool) -> Result<&str, i32> {
        if peer == 0 || self.owner() != Some(peer) {
            return Err(Error::NO_PEER.0);
        }
        let (_, catalog) = self.catalog.as_ref().filter(|(current, _)| *current == token).ok_or(Error::NO_PEER.0)?;
        if friendly_name { catalog.entity_name(index) } else { catalog.image_title(index) }.map_err(|error| error.0)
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
            catalog.advance(|request| match request {
                Request::Browse(directory) => session.queue_media(gallery::MediaRequest::Browse, directory),
                Request::Cameras => session.queue_camera_states(),
            });
        }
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
        {
            return Err(Error::BUSY.0);
        }
        let next = self.next_fetch.checked_add(1).ok_or(Error::INVALID.0)?;
        let fetch = Fetch::new_entity(entity, start).map_err(|error| error.0)?;
        self.next_fetch = next;
        self.fetch = Some((next, fetch));
        Ok(next)
    }

    pub fn advance_entity_fetch(&mut self) -> Result<(), i32> {
        if let Some((_, fetch)) = &mut self.fetch {
            if fetch.entity_metadata_pending() {
                return fetch.advance_entity().map_err(|error| error.0);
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
    pub fn consume_large<S: Socket>(&mut self, id: u64, length: usize, session: &mut Session<S>) -> Result<(), i32> {
        struct Input<'a, S> {
            session: &'a mut Session<S>,
            offset: usize,
            length: usize,
        }
        impl<S: Socket> gallery_media_json::Input for Input<'_, S> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                if self.offset == self.length {
                    return Ok(0);
                }
                let count = output.len().min(self.length - self.offset);
                let read = self.session.read(self.offset as u32, &mut output[..count]).map_err(Error)?;
                if read != count {
                    return Err(Error::INVALID);
                }
                self.offset += read;
                Ok(read)
            }
        }
        let result = self.consume_catalog(id, &mut Input { session, offset: 0, length });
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
        let header = ha::parse_message_header(&message).map_err(|_| Error::INVALID.0)?;
        let Some(ha::MessageHeader::Result { id, .. }) = header else { return Ok(Some(message)) };
        if self.catalog_owns(id) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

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
