//! Private resolve and bounded streaming state for a Gallery image.

use alloc::{string::String, vec::Vec};
use esp32os_app::{Error, StreamingGet, StreamingHttpObservation, StreamingHttpStatus};
use hati_core::{
    gallery::{self, ImageFormat, MediaUrl},
    gallery_media_json::{self, Input},
};

pub trait Transfer {
    fn poll(&self) -> Result<StreamingHttpObservation, Error>;
    fn read(&self, output: &mut [u8]) -> Result<usize, Error>;
    fn release(self) -> Result<(), Error>;
}

impl Transfer for StreamingGet<'_> {
    fn poll(&self) -> Result<StreamingHttpObservation, Error> {
        StreamingGet::poll(self)
    }
    fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
        StreamingGet::read(self, output)
    }
    fn release(self) -> Result<(), Error> {
        StreamingGet::release(self)
    }
}

enum Phase<T> {
    Resolving(u64),
    EntityMetadata { entity: String, transfer: T, bytes: Vec<u8> },
    Resolved(gallery_media_json::Resolved),
    Streaming(T),
    Complete,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Complete,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailureDetail {
    pub phase: &'static str,
    pub code: i32,
    pub http_status: Option<u16>,
    pub bytes: usize,
}

pub struct Fetch<T> {
    phase: Phase<T>,
    header: [u8; 8],
    header_len: usize,
    bytes: usize,
    format: Option<ImageFormat>,
    entity: bool,
    http_status: Option<u16>,
    failure: Option<FailureDetail>,
}

impl<T: Transfer> Fetch<T> {
    pub fn new(request: u64) -> Result<Self, Error> {
        if request < 2 {
            return Err(Error::INVALID);
        }
        Ok(Self {
            phase: Phase::Resolving(request),
            header: [0; 8],
            header_len: 0,
            bytes: 0,
            format: None,
            entity: false,
            http_status: None,
            failure: None,
        })
    }

    pub fn new_entity(entity: &str, start: impl FnOnce() -> Result<T, Error>) -> Result<Self, Error> {
        if !hati_core::ha::valid_entity_id(entity) {
            return Err(Error::INVALID);
        }
        let mut stored = String::new();
        stored.try_reserve_exact(entity.len()).map_err(|_| Error(-30))?;
        stored.push_str(entity);
        let transfer = start()?;
        Ok(Self {
            phase: Phase::EntityMetadata { entity: stored, transfer, bytes: Vec::new() },
            header: [0; 8],
            header_len: 0,
            bytes: 0,
            format: None,
            entity: true,
            http_status: None,
            failure: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{rc::Rc, vec, vec::Vec};
    use core::cell::RefCell;

    struct Bytes<'a>(&'a [u8]);
    impl Input for Bytes<'_> {
        type Error = Error;
        fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
            let count = output.len().min(self.0.len()).min(5);
            output[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    struct State {
        bytes: Vec<u8>,
        offset: usize,
        status: StreamingHttpStatus,
        http_status: Option<u16>,
        released: bool,
        buffer: Option<usize>,
    }
    struct Mock(Rc<RefCell<State>>);
    impl Transfer for Mock {
        fn poll(&self) -> Result<StreamingHttpObservation, Error> {
            let state = self.0.borrow();
            Ok(StreamingHttpObservation {
                status: state.status,
                http_status: state.http_status,
                available: (state.bytes.len() - state.offset) as u32,
                worker_running: state.status == StreamingHttpStatus::Pending,
            })
        }
        fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
            let mut state = self.0.borrow_mut();
            if let Some(buffer) = state.buffer {
                let pointer = output.as_ptr() as usize;
                assert!(pointer >= buffer && pointer + output.len() <= buffer + 4096);
            }
            let count = output.len().min(state.bytes.len() - state.offset);
            output[..count].copy_from_slice(&state.bytes[state.offset..state.offset + count]);
            state.offset += count;
            Ok(count)
        }
        fn release(self) -> Result<(), Error> {
            self.0.borrow_mut().released = true;
            Ok(())
        }
    }

    fn make_transfer(bytes: &[u8]) -> (Rc<RefCell<State>>, Mock) {
        let state = Rc::new(RefCell::new(State {
            bytes: bytes.to_vec(),
            offset: 0,
            status: StreamingHttpStatus::Complete,
            http_status: Some(200),
            released: false,
            buffer: None,
        }));
        (state.clone(), Mock(state))
    }

    fn resolved(url: &str) -> Fetch<Mock> {
        let mut fetch = Fetch::new(2).unwrap();
        let json = alloc::format!(r#"{{"type":"result","id":2,"success":true,"result":{{"url":"{url}"}}}}"#);
        fetch.ingest(2, &mut Bytes(json.as_bytes())).unwrap();
        fetch
    }

    #[test]
    fn validates_origin_and_completes_only_after_all_bytes() {
        let (state, transfer) = make_transfer(b"\x89PNG\r\n\x1a\nbytes");
        let mut fetch = resolved("/api/image?secret=private");
        fetch
            .start_stream("https://ha.example", |url| {
                assert!(matches!(url, MediaUrl::HomeAssistant(_)));
                Ok(transfer)
            })
            .unwrap();
        let mut output = [0; 8];
        assert_eq!(fetch.read(&mut output), Ok(8));
        assert_eq!(fetch.status(), Status::Pending);
        assert_eq!(fetch.read(&mut output), Ok(5));
        assert_eq!(fetch.read(&mut output), Ok(0));
        assert_eq!(fetch.status(), Status::Complete);
        assert!(state.borrow().released);

        let (_, transfer) = make_transfer(b"\xff\xd8jpeg");
        let mut fetch = resolved("https://cdn.example/image?signature=secret");
        fetch
            .start_stream("https://ha.example", |url| {
                assert!(matches!(url, MediaUrl::External(_)));
                Ok(transfer)
            })
            .unwrap();
    }

    #[test]
    fn rejects_redirects_failures_unknown_images_and_excess_bytes() {
        let (state, transfer) = make_transfer(b"\xff\xd8jpeg");
        state.borrow_mut().http_status = Some(302);
        let mut fetch = resolved("/image");
        fetch.start_stream("https://ha.example", |_| Ok(transfer)).unwrap();
        assert_eq!(fetch.read(&mut [0; 8]), Err(Error::IO));
        assert!(state.borrow().released);
        assert_eq!(fetch.take_failure(), Some(FailureDetail {
            phase: "image_transfer", code: Error::IO.0, http_status: Some(302), bytes: 0,
        }));
        assert_eq!(fetch.take_failure(), None);

        let (state, transfer) = make_transfer(b"nonsense");
        let mut fetch = resolved("/image");
        fetch.start_stream("https://ha.example", |_| Ok(transfer)).unwrap();
        assert_eq!(fetch.read(&mut [0; 8]), Err(Error::UNSUPPORTED));
        assert!(state.borrow().released);

        let (state, transfer) = make_transfer(b"\x89PNG\r\n\x1a\n");
        let mut fetch = resolved("/image");
        fetch.start_stream("https://ha.example", |_| Ok(transfer)).unwrap();
        fetch.bytes = gallery::MAX_IMAGE_BYTES - 7;
        assert_eq!(fetch.read(&mut [0; 8]), Err(Error::MEDIA_TOO_LARGE));
        assert!(state.borrow().released);
    }

    #[test]
    fn rejects_malformed_and_stale_resolve_replies() {
        let mut fetch = Fetch::<Mock>::new(2).unwrap();
        assert_eq!(fetch.ingest(3, &mut Bytes(b"{}")), Err(Error::INVALID));
        assert_eq!(fetch.pending(), Some(2));
        assert_eq!(fetch.ingest(2, &mut Bytes(br#"{"id":2}"#)), Err(Error::INVALID));
        assert_eq!(fetch.status(), Status::Failed(Error::INVALID));
        assert!(matches!(Fetch::<Mock>::new(1), Err(Error::INVALID)));
        let (_, transfer) = make_transfer(&vec![0xff, 0xd8]);
        let mut fetch = resolved("//evil.example/image");
        assert_eq!(fetch.start_stream("https://ha.example", |_| Ok(transfer)), Err(Error::INVALID));
    }

    #[test]
    fn entity_metadata_is_private_and_external_artwork_is_unauthenticated() {
        let metadata = br#"{"entity_id":"image.front","state":"ok","attributes":{"entity_picture":"https://cdn.example/image?secret=private"}}"#;
        let (metadata_state, transfer) = make_transfer(metadata);
        let mut fetch = Fetch::new_entity("image.front", || Ok(transfer)).unwrap();
        assert_eq!(fetch.stream_limit(), gallery::MAX_IMAGE_ENTITY_BYTES);
        let mut transfer_buffer = [0; 4096];
        metadata_state.borrow_mut().buffer = Some(transfer_buffer.as_ptr() as usize);
        while fetch.entity_metadata_pending() {
            fetch.advance_entity(&mut transfer_buffer).unwrap();
        }
        assert!(metadata_state.borrow().released);
        assert!(fetch.resolved());
        let (image_state, image) = make_transfer(b"\xff\xd8jpeg");
        image_state.borrow_mut().buffer = Some(transfer_buffer.as_ptr() as usize);
        fetch
            .start_stream("https://ha.example", |url| {
                assert!(matches!(url, MediaUrl::External(_)));
                Ok(image)
            })
            .unwrap();
        fetch.bytes = gallery::MAX_IMAGE_ENTITY_BYTES - 1;
        assert_eq!(fetch.read(&mut transfer_buffer[..8]), Err(Error::MEDIA_TOO_LARGE));
    }

    #[test]
    fn media_player_artwork_uses_the_correct_authentication_origin() {
        for (metadata, external) in [
            (br#"{"entity_id":"media_player.room","state":"playing","attributes":{"entity_picture":"/api/media_player_proxy/room"}}"#.as_slice(), false),
            (br#"{"entity_id":"media_player.room","state":"playing","attributes":{"entity_picture":"https://cdn.example/cover"}}"#.as_slice(), true),
        ] {
            let (metadata_state, transfer) = make_transfer(metadata);
            let mut fetch = Fetch::new_entity("media_player.room", || Ok(transfer)).unwrap();
            while fetch.entity_metadata_pending() { fetch.advance_entity(&mut [0; 4096]).unwrap(); }
            assert!(metadata_state.borrow().released);
            let (_, image) = make_transfer(b"\xff\xd8jpeg");
            fetch.start_stream("https://ha.example", |url| {
                assert_eq!(matches!(url, MediaUrl::External(_)), external);
                Ok(image)
            }).unwrap();
        }
    }

    #[test]
    fn entity_fallback_and_metadata_failures_release_the_transfer() {
        let (state, transfer) = make_transfer(br#"{"entity_id":"image.front","state":"ok","attributes":{}}"#);
        let mut fetch = Fetch::new_entity("image.front", || Ok(transfer)).unwrap();
        while fetch.entity_metadata_pending() {
            fetch.advance_entity(&mut [0; 4096]).unwrap();
        }
        assert!(state.borrow().released);
        let (_, image) = make_transfer(b"\xff\xd8jpeg");
        fetch.start_stream("https://ha.example", |url| {
                assert!(matches!(url, MediaUrl::HomeAssistant(ref value) if value == "https://ha.example/api/image_proxy/image.front"));
                Ok(image)
            }).unwrap();

        for bytes in [
            br#"{"entity_id":"image.other","state":"ok"}"#.as_slice(),
            br#"{"entity_id":"image.front","state":"ok""#.as_slice(),
        ] {
            let (state, transfer) = make_transfer(bytes);
            let mut fetch = Fetch::new_entity("image.front", || Ok(transfer)).unwrap();
            while fetch.entity_metadata_pending() {
                if fetch.advance_entity(&mut [0; 4096]).is_err() {
                    break;
                }
            }
            assert_eq!(fetch.status(), Status::Failed(Error::INVALID));
            assert!(state.borrow().released);
        }
        assert!(matches!(
            Fetch::<Mock>::new_entity("invalid", || panic!("invalid entity started a request")),
            Err(Error::INVALID)
        ));
    }

    #[test]
    fn entity_http_failure_retains_safe_diagnostics() {
        let (state, transfer) = make_transfer(b"private response body");
        state.borrow_mut().http_status = Some(401);
        let mut fetch = Fetch::new_entity("camera.front", || Ok(transfer)).unwrap();
        assert_eq!(fetch.advance_entity(&mut [0; 4096]), Err(Error::IO));
        assert_eq!(fetch.take_failure(), Some(FailureDetail {
            phase: "entity_metadata", code: Error::IO.0, http_status: Some(401), bytes: 0,
        }));
        assert!(state.borrow().released);
    }

    #[test]
    fn camera_snapshots_use_the_authenticated_ha_proxy_not_external_artwork() {
        let metadata = br#"{"entity_id":"camera.front","state":"idle","attributes":{"entity_picture":"https://external.example/image?private=token"}}"#;
        let (state, transfer) = make_transfer(metadata);
        let mut fetch = Fetch::new_entity("camera.front", || Ok(transfer)).unwrap();
        while fetch.entity_metadata_pending() {
            fetch.advance_entity(&mut [0; 4096]).unwrap();
        }
        assert!(state.borrow().released);
        let (_, image) = make_transfer(b"\xff\xd8jpeg");
        fetch
            .start_stream("https://ha.example", |url| {
                assert!(matches!(url, MediaUrl::HomeAssistant(ref value)
                    if value == "https://ha.example/api/camera_proxy/camera.front"));
                Ok(image)
            })
            .unwrap();
    }

    #[test]
    fn entity_metadata_enforces_its_limit_and_releases_on_cancel() {
        let bytes = vec![b' '; hati_core::ha::MAX_MESSAGE_BYTES + 1];
        let (state, transfer) = make_transfer(&bytes);
        let mut fetch = Fetch::new_entity("image.front", || Ok(transfer)).unwrap();
        while fetch.entity_metadata_pending() {
            if fetch.advance_entity(&mut [0; 4096]).is_err() {
                break;
            }
        }
        assert_eq!(fetch.status(), Status::Failed(Error::MEDIA_TOO_LARGE));
        assert!(state.borrow().released);

        let (state, transfer) = make_transfer(b"metadata");
        let fetch = Fetch::new_entity("image.front", || Ok(transfer)).unwrap();
        fetch.release().unwrap();
        assert!(state.borrow().released);
    }
}

impl<T: Transfer> Fetch<T> {
    pub fn pending(&self) -> Option<u64> {
        match self.phase {
            Phase::Resolving(id) => Some(id),
            _ => None,
        }
    }

    pub fn status(&self) -> Status {
        match self.phase {
            Phase::Complete => Status::Complete,
            Phase::Failed(error) => Status::Failed(error),
            _ => Status::Pending,
        }
    }

    pub fn ingest<I: Input<Error = Error>>(&mut self, id: u64, input: &mut I) -> Result<(), Error> {
        if self.pending() != Some(id) {
            return Err(Error::INVALID);
        }
        match gallery_media_json::resolve(input, id) {
            Ok(resolved) => {
                self.phase = Phase::Resolved(resolved);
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
                self.phase = Phase::Failed(error);
                Err(error)
            }
        }
    }

    /// Progress an entity state request without exposing its metadata to IPC.
    pub fn advance_entity(&mut self, buffer: &mut [u8; 4096]) -> Result<(), Error> {
        if !self.entity_metadata_pending() {
            return Err(Error::INVALID);
        }
        struct Bytes<'a>(&'a [u8]);
        impl Input for Bytes<'_> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                let count = output.len().min(self.0.len());
                output[..count].copy_from_slice(&self.0[..count]);
                self.0 = &self.0[count..];
                Ok(count)
            }
        }

        let mut http_status = None;
        let result = (|| {
            let Phase::EntityMetadata { entity, transfer, bytes } = &mut self.phase else {
                return Err(Error::INVALID);
            };
            let observation = transfer.poll()?;
            http_status = observation.http_status;
            if observation.http_status.is_some_and(|status| status != 200) {
                return Err(Error::IO);
            }
            match observation.status {
                StreamingHttpStatus::Failed(error) => return Err(error),
                StreamingHttpStatus::Cancelled => return Err(Error::IO),
                StreamingHttpStatus::TimedOut => return Err(Error::TIMEOUT),
                _ => {}
            }
            if observation.available != 0 {
                if observation.http_status != Some(200) {
                    return Err(Error::INVALID);
                }
                let remaining = hati_core::ha::MAX_MESSAGE_BYTES.saturating_sub(bytes.len());
                let capacity = 1024.min(observation.available as usize).min(remaining.saturating_add(1));
                let count = match transfer.read(&mut buffer[..capacity]) {
                    Ok(count) if count > 0 && count <= capacity => count,
                    Ok(_) => return Err(Error::INVALID),
                    Err(Error::BUSY) => return Ok(None),
                    Err(error) => return Err(error),
                };
                if count > remaining {
                    return Err(Error::MEDIA_TOO_LARGE);
                }
                bytes.try_reserve_exact(count).map_err(|_| Error(-30))?;
                bytes.extend_from_slice(&buffer[..count]);
                return Ok(None);
            }
            if observation.status != StreamingHttpStatus::Complete {
                return Ok(None);
            }
            if observation.http_status != Some(200) {
                return Err(Error::INVALID);
            }
            let picture =
                gallery_media_json::entity_picture(&mut Bytes(bytes), entity).map_err(|error| match error {
                    gallery_media_json::Error::Input(error) => error,
                    gallery_media_json::Error::TooLarge => Error::MEDIA_TOO_LARGE,
                    gallery_media_json::Error::NoMemory => Error(-30),
                    _ => Error::INVALID,
                })?;
            let picture = if hati_core::gallery_worker::valid_camera(entity) { None } else { picture };
            let url = match picture {
                Some(url) => url,
                None => gallery::image_entity_path(entity).map_err(|error| match error {
                    gallery::Error::NoMemory => Error(-30),
                    _ => Error::INVALID,
                })?,
            };
            Ok(Some(gallery_media_json::Resolved { url, mime_type: None }))
        })();
        self.http_status = http_status.or(self.http_status);
        match result {
            Ok(None) => Ok(()),
            Ok(Some(resolved)) => {
                let old = core::mem::replace(&mut self.phase, Phase::Failed(Error::INVALID));
                if let Phase::EntityMetadata { transfer, .. } = old {
                    if let Err(error) = transfer.release() {
                        self.phase = Phase::Failed(error);
                        return Err(error);
                    }
                }
                self.phase = Phase::Resolved(resolved);
                self.http_status = None;
                Ok(())
            }
            Err(error) => self.fail(error).map(|_| ()),
        }
    }

    pub fn entity_metadata_pending(&self) -> bool {
        matches!(self.phase, Phase::EntityMetadata { .. })
    }

    pub fn stream_limit(&self) -> usize {
        if self.entity { gallery::MAX_IMAGE_ENTITY_BYTES } else { gallery::MAX_STREAMED_JPEG_BYTES }
    }

    /// The callback is private to Services; neither URL nor credentials are
    /// returned to the Gallery process.
    pub fn start_stream(&mut self, base: &str, start: impl FnOnce(MediaUrl) -> Result<T, Error>) -> Result<(), Error> {
        let Phase::Resolved(resolved) = &self.phase else { return Err(Error::INVALID) };
        let result = gallery::classify_media_url(base, &resolved.url)
            .map_err(|error| match error {
                gallery::Error::NoMemory => Error(-30),
                _ => Error::INVALID,
            })
            .and_then(start);
        match result {
            Ok(transfer) => {
                self.phase = Phase::Streaming(transfer);
                self.http_status = None;
                Ok(())
            }
            Err(error) => {
                self.phase = Phase::Failed(error);
                Err(error)
            }
        }
    }

    pub fn resolved(&self) -> bool {
        matches!(self.phase, Phase::Resolved(_))
    }
    pub fn offset(&self) -> usize {
        self.bytes
    }
    pub fn take_failure(&mut self) -> Option<FailureDetail> {
        self.failure.take()
    }
    pub fn reject(&mut self, error: Error) {
        if self.resolved() {
            self.phase = Phase::Failed(error);
        }
    }

    fn fail(&mut self, error: Error) -> Result<usize, Error> {
        let (phase, bytes) = match &self.phase {
            Phase::EntityMetadata { bytes, .. } => ("entity_metadata", bytes.len()),
            Phase::Streaming(_) => ("image_transfer", self.bytes),
            _ => ("resolve", self.bytes),
        };
        self.failure = Some(FailureDetail { phase, code: error.0, http_status: self.http_status, bytes });
        let old = core::mem::replace(&mut self.phase, Phase::Failed(error));
        match old {
            Phase::Streaming(transfer) | Phase::EntityMetadata { transfer, .. } => transfer.release()?,
            _ => {}
        }
        Err(error)
    }

    /// Read bytes sequentially. BUSY means retry; zero is a validated EOF.
    /// Consumers must discard every staged byte on any subsequent failure.
    pub fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
        if output.is_empty() || output.len() > hati_core::ha_events::MAX_CHUNK {
            return Err(Error::INVALID);
        }
        let Phase::Streaming(transfer) = &self.phase else {
            return match self.phase {
                Phase::Complete => Ok(0),
                Phase::Failed(error) => Err(error),
                _ => Err(Error::BUSY),
            };
        };
        let observation = match transfer.poll() {
            Ok(observation) => observation,
            Err(error) => return self.fail(error),
        };
        self.http_status = observation.http_status.or(self.http_status);
        if observation.http_status.is_some_and(|status| status != 200) {
            return self.fail(Error::IO);
        }
        match observation.status {
            StreamingHttpStatus::Failed(error) => return self.fail(error),
            StreamingHttpStatus::Cancelled => return self.fail(Error::IO),
            StreamingHttpStatus::TimedOut => return self.fail(Error::TIMEOUT),
            _ => {}
        }
        if observation.available == 0 {
            if observation.status != StreamingHttpStatus::Complete {
                return Err(Error::BUSY);
            }
            if observation.http_status != Some(200) || self.format.is_none() {
                return self.fail(Error::INVALID);
            }
            let old = core::mem::replace(&mut self.phase, Phase::Failed(Error::INVALID));
            if let Phase::Streaming(transfer) = old {
                if let Err(error) = transfer.release() {
                    self.phase = Phase::Failed(error);
                    return Err(error);
                }
            }
            self.phase = Phase::Complete;
            return Ok(0);
        }
        if observation.http_status != Some(200) {
            return self.fail(Error::INVALID);
        }
        let capacity = output.len().min(observation.available as usize);
        let count = match transfer.read(&mut output[..capacity]) {
            Ok(count) if count > 0 && count <= capacity => count,
            Ok(_) => return self.fail(Error::INVALID),
            Err(Error::BUSY) => return Err(Error::BUSY),
            Err(error) => return self.fail(error),
        };
        self.bytes = match self.bytes.checked_add(count) {
            Some(bytes) => bytes,
            None => return self.fail(Error::MEDIA_TOO_LARGE),
        };
        let header_count = count.min(self.header.len() - self.header_len);
        self.header[self.header_len..self.header_len + header_count].copy_from_slice(&output[..header_count]);
        self.header_len += header_count;
        if self.format.is_none() {
            self.format = gallery::image_format(&self.header[..self.header_len]);
            if self.format.is_none() && self.header_len == self.header.len() {
                return self.fail(Error::UNSUPPORTED);
            }
        }
        let limit = match (self.entity, self.format) {
            (true, _) => gallery::MAX_IMAGE_ENTITY_BYTES,
            (false, Some(ImageFormat::Jpeg) | None) => gallery::MAX_STREAMED_JPEG_BYTES,
            (false, Some(_)) => gallery::MAX_IMAGE_BYTES,
        };
        if self.bytes > limit {
            return self.fail(Error::MEDIA_TOO_LARGE);
        }
        Ok(count)
    }

    pub fn release(self) -> Result<(), Error> {
        match self.phase {
            Phase::Streaming(transfer) | Phase::EntityMetadata { transfer, .. } => transfer.release()?,
            _ => {}
        }
        Ok(())
    }
}
