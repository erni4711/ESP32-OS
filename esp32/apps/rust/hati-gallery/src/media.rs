use alloc::vec::Vec;
use esp32os_app::{App, Error, TempMedia};
use hati_core::{
    document_client::Transport,
    gallery::{self, ImageFormat, MediaClient, MediaClientError},
    gallery_gif,
};

pub trait Wait<E> {
    fn busy(&mut self) -> Result<(), Error>;
    fn progress(&mut self) -> Result<(), Error> {
        Ok(())
    }
    fn transport_error(&mut self, error: E) -> Error;
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    Operation(Error),
    Cleanup { operation: Option<Error>, cleanup: Error },
}

#[derive(Debug, PartialEq, Eq)]
pub enum CatalogError {
    Operation(FetchError),
    Cleanup { operation: Option<FetchError>, cleanup: Error },
}

/// Keep catalog ownership scoped, including when scanning or the consumer fails.
pub fn with_catalog<T, W, R>(
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    root: &str,
    consume: impl FnOnce(&mut MediaClient<T>, &mut W, u32, usize) -> Result<R, FetchError>,
) -> Result<R, CatalogError>
where
    T: Transport,
    W: Wait<T::Error>,
{
    with_catalog_mode(client, wait, epoch, root, false, consume)
}

pub fn with_catalog_mode<T, W, R>(
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    root: &str,
    browsing: bool,
    consume: impl FnOnce(&mut MediaClient<T>, &mut W, u32, usize) -> Result<R, FetchError>,
) -> Result<R, CatalogError>
where
    T: Transport,
    W: Wait<T::Error>,
{
    let token = loop {
        let result = if browsing { client.start_browser(epoch, root) } else { client.start_catalog(epoch, root) };
        match result {
            Ok(token) => break token,
            Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => {
                wait.busy().map_err(|error| CatalogError::Operation(FetchError::Operation(error)))?
            }
            Err(error) => return Err(CatalogError::Operation(FetchError::Operation(client_error(wait, error)))),
        }
    };

    let ready = loop {
        if let Err(error) = wait.progress() {
            break Err(FetchError::Operation(error));
        }
        match client.catalog_status(epoch, token) {
            Ok(gallery::CatalogStatus::Ready(count)) => break Ok(count),
            Ok(gallery::CatalogStatus::Scanning) => {}
            Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => {}
            Err(error) => break Err(FetchError::Operation(client_error(wait, error))),
        }
        if let Err(error) = wait.busy() {
            break Err(FetchError::Operation(error));
        }
    };
    let result = ready.and_then(|count| consume(client, wait, token, count));
    let cleanup = client.stop_catalog(epoch, token).map_err(|error| client_error(wait, error));
    match (result, cleanup) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) => Err(CatalogError::Operation(error)),
        (result, Err(cleanup)) => Err(CatalogError::Cleanup { operation: result.err(), cleanup }),
    }
}

fn client_error<E>(wait: &mut impl Wait<E>, error: MediaClientError<E>) -> Error {
    match error {
        MediaClientError::Transport(error) => wait.transport_error(error),
        MediaClientError::Remote(code) => Error(code),
        MediaClientError::Protocol => Error::INVALID,
    }
}

/// Decode into private storage and return it only after the transport has
/// confirmed EOF. The caller must report both errors if cleanup also fails.
#[cfg(test)]
pub fn fetch_still<T: Transport, W: Wait<T::Error>>(
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    catalog: u32,
    index: u32,
    viewport: (u32, u32),
) -> Result<super::Still<'static>, FetchError> {
    match fetch_source(client, wait, epoch, viewport, FetchSource::Catalog(catalog, index), None)? {
        Picture::Still(still) => Ok(still),
        Picture::Gif(_) => Err(FetchError::Operation(Error::INVALID)),
    }
}

pub enum Picture<'a> {
    Still(super::Still<'a>),
    Gif(TempMedia<'a>),
}

pub fn fetch_picture<'a, T: Transport, W: Wait<T::Error>>(
    app: &'a App<'a>,
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    catalog: u32,
    index: u32,
    viewport: (u32, u32),
) -> Result<Picture<'a>, FetchError> {
    fetch_source(client, wait, epoch, viewport, FetchSource::Catalog(catalog, index), Some(app))
}

pub fn fetch_entity_picture<'a, T: Transport, W: Wait<T::Error>>(
    app: &'a App<'a>,
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    entity: &str,
    viewport: (u32, u32),
) -> Result<Picture<'a>, FetchError> {
    fetch_source(client, wait, epoch, viewport, FetchSource::Entity(entity), Some(app))
}

pub fn fetch_camera_picture<'a, T: Transport, W: Wait<T::Error>>(
    app: &'a App<'a>,
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    entity: &str,
    viewport: (u32, u32),
) -> Result<Picture<'a>, FetchError> {
    if !hati_core::gallery_worker::valid_camera(entity) {
        return Err(FetchError::Operation(Error::INVALID));
    }
    fetch_source(client, wait, epoch, viewport, FetchSource::Camera(entity), Some(app))
}

#[derive(Clone, Copy)]
enum FetchSource<'a> {
    Catalog(u32, u32),
    Entity(&'a str),
    Camera(&'a str),
}

fn fetch_source<'a, T: Transport, W: Wait<T::Error>>(
    client: &mut MediaClient<T>,
    wait: &mut W,
    epoch: u64,
    viewport: (u32, u32),
    source: FetchSource<'_>,
    app: Option<&'a App<'a>>,
) -> Result<Picture<'a>, FetchError> {
    let token = loop {
        let opened = match source {
            FetchSource::Catalog(catalog, index) => client.open_fetch(epoch, catalog, index),
            FetchSource::Entity(entity) | FetchSource::Camera(entity) => client.open_entity_fetch(epoch, entity),
        };
        match opened {
            Ok(token) => break token,
            Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => {
                wait.busy().map_err(FetchError::Operation)?
            }
            Err(error) => return Err(FetchError::Operation(client_error(wait, error))),
        }
    };

    let result = (|| {
        let limit = match source {
            FetchSource::Catalog(..) => gallery::MAX_STREAMED_JPEG_BYTES,
            FetchSource::Entity(_) | FetchSource::Camera(_) => gallery::MAX_IMAGE_ENTITY_BYTES,
        };
        let mut input = Input::new_bounded(client, wait, epoch, token, limit)?;
        let format = input.format()?;
        if matches!(source, FetchSource::Camera(_)) && format != Some(ImageFormat::Jpeg) {
            return Err(Error::UNSUPPORTED);
        }
        match format {
            Some(ImageFormat::Png) => super::decode_png(
                app,
                input,
                viewport,
                match source {
                    FetchSource::Catalog(..) => u64::MAX,
                    FetchSource::Entity(_) | FetchSource::Camera(_) => gallery::MAX_IMAGE_ENTITY_PIXELS as u64,
                },
            )
            .map(Picture::Still),
            Some(ImageFormat::Jpeg) => {
                let (bytes, pixels) = match source {
                    FetchSource::Catalog(..) => (gallery::MAX_STREAMED_JPEG_BYTES, super::MAX_SD_JPEG_PIXELS),
                    FetchSource::Entity(_) | FetchSource::Camera(_) => {
                        (gallery::MAX_IMAGE_ENTITY_BYTES, gallery::MAX_IMAGE_ENTITY_PIXELS as u64)
                    }
                };
                super::decode_jpeg(app, input, viewport, bytes, pixels).map(Picture::Still)
            }
            Some(ImageFormat::Gif) => {
                let app = app.ok_or(Error::UNSUPPORTED)?;
                let max = match source {
                    FetchSource::Catalog(..) => gallery::MAX_IMAGE_BYTES,
                    FetchSource::Entity(_) | FetchSource::Camera(_) => gallery::MAX_IMAGE_ENTITY_BYTES,
                };
                let mut scratch = app.create_temp_media(u32::try_from(max).map_err(|_| Error::INVALID)?)?;
                let result = (|| {
                    let mut buffer = [0; 1024];
                    loop {
                        let count = gallery_gif::Input::read(&mut input, &mut buffer)?;
                        if count == 0 {
                            break;
                        }
                        scratch.append(&buffer[..count])?;
                    }
                    scratch.seal()
                })();
                if let Err(error) = result {
                    return match scratch.close() {
                        Ok(()) => Err(error),
                        Err(cleanup) => {
                            app.log(&alloc::format!(
                                "HATi Gallery: GIF staging error {}, cleanup {}",
                                error.0,
                                cleanup.0
                            ))?;
                            Err(cleanup)
                        }
                    };
                }
                Ok(Picture::Gif(scratch))
            }
            None => Err(Error::INVALID),
        }
    })();

    let cleanup = client.stop_fetch(epoch, token).map_err(|error| client_error(wait, error));
    match (result, cleanup) {
        (Ok(picture), Ok(())) => Ok(picture),
        (Err(error), Ok(())) => Err(FetchError::Operation(error)),
        (Ok(Picture::Gif(scratch)), Err(cleanup)) => {
            Err(FetchError::Cleanup { operation: scratch.close().err(), cleanup })
        }
        (result, Err(cleanup)) => Err(FetchError::Cleanup { operation: result.err(), cleanup }),
    }
}

pub struct Input<'a, T: Transport, W> {
    client: &'a mut MediaClient<T>,
    wait: &'a mut W,
    epoch: u64,
    token: u32,
    offset: u32,
    max_bytes: usize,
    buffer: Vec<u8>,
    position: usize,
    length: usize,
    prefix: [u8; 8],
    prefix_len: usize,
    prefix_position: usize,
    detected: bool,
    eof: bool,
}

impl<'a, T: Transport, W: Wait<T::Error>> Input<'a, T, W> {
    #[cfg(test)]
    pub fn new(client: &'a mut MediaClient<T>, wait: &'a mut W, epoch: u64, token: u32) -> Result<Self, Error> {
        Self::new_bounded(client, wait, epoch, token, gallery::MAX_STREAMED_JPEG_BYTES)
    }

    fn new_bounded(
        client: &'a mut MediaClient<T>,
        wait: &'a mut W,
        epoch: u64,
        token: u32,
        max_bytes: usize,
    ) -> Result<Self, Error> {
        if epoch == 0 || token == 0 {
            return Err(Error::INVALID);
        }
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(1024).map_err(|_| Error(-30))?;
        buffer.resize(1024, 0);
        Ok(Self {
            client,
            wait,
            epoch,
            token,
            offset: 0,
            max_bytes,
            buffer,
            position: 0,
            length: 0,
            prefix: [0; 8],
            prefix_len: 0,
            prefix_position: 0,
            detected: false,
            eof: false,
        })
    }

    fn raw_read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
        if output.is_empty() || self.eof {
            return Ok(0);
        }
        if self.position == self.length {
            loop {
                self.wait.progress()?;
                match self.client.read_fetch(self.epoch, self.token, self.offset, &mut self.buffer) {
                    Ok(0) => {
                        self.eof = true;
                        return Ok(0);
                    }
                    Ok(length) => {
                        self.offset = self
                            .offset
                            .checked_add(u32::try_from(length).map_err(|_| Error::INVALID)?)
                            .ok_or(Error::MEDIA_TOO_LARGE)?;
                        if self.offset as usize > self.max_bytes {
                            return Err(Error::MEDIA_TOO_LARGE);
                        }
                        self.position = 0;
                        self.length = length;
                        break;
                    }
                    Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => self.wait.busy()?,
                    Err(MediaClientError::Remote(code)) => return Err(Error(code)),
                    Err(MediaClientError::Transport(error)) => return Err(self.wait.transport_error(error)),
                    Err(MediaClientError::Protocol) => return Err(Error::INVALID),
                }
            }
        }
        let count = output.len().min(self.length - self.position);
        output[..count].copy_from_slice(&self.buffer[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }

    /// Detect the format without losing the bytes consumed from the stream.
    pub fn format(&mut self) -> Result<Option<ImageFormat>, Error> {
        if self.detected {
            return Err(Error::INVALID);
        }
        self.detected = true;
        let mut prefix = [0; 8];
        let mut length = 0;
        while length < prefix.len() {
            let count = self.raw_read(&mut prefix[length..])?;
            if count == 0 {
                break;
            }
            length += count;
        }
        self.prefix = prefix;
        self.prefix_len = length;
        Ok(gallery::image_format(&prefix[..length]))
    }
}

impl<T: Transport, W: Wait<T::Error>> gallery_gif::Input for Input<'_, T, W> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
        if self.prefix_position < self.prefix_len {
            let count = output.len().min(self.prefix_len - self.prefix_position);
            output[..count].copy_from_slice(&self.prefix[self.prefix_position..self.prefix_position + count]);
            self.prefix_position += count;
            Ok(count)
        } else {
            self.raw_read(output)
        }
    }
}

impl<T: Transport, W: Wait<T::Error>> hati_jpeg::Input for Input<'_, T, W> {
    type Error = Error;
    fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
        gallery_gif::Input::read(self, output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::RefCell;
    use hati_core::{
        document_wire,
        gallery::{CATALOG_START, CATALOG_STATUS, CATALOG_STOP, FETCH_OPEN, FETCH_READ, FETCH_STOP},
    };

    #[test]
    fn entity_stream_accepts_exact_byte_limit_and_rejects_one_more() {
        struct Stream(usize);
        impl Transport for Stream {
            type Error = Error;
            fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Error> {
                let (_, _, _, _, capacity) = gallery::decode_fetch_request(request).ok_or(Error::INVALID)?;
                let count = self.0.min(usize::from(capacity));
                self.0 -= count;
                let bytes = [0u8; 1024];
                document_wire::encode_response(output, FETCH_READ, 0, &bytes[..count]).ok_or(Error::INVALID)
            }
        }
        for extra in [0, 1] {
            let mut client = MediaClient::new(Stream(gallery::MAX_IMAGE_ENTITY_BYTES + extra));
            let mut wait = Waiter::default();
            let mut input = Input::new_bounded(&mut client, &mut wait, 1, 2, gallery::MAX_IMAGE_ENTITY_BYTES).unwrap();
            let mut buffer = [0; 1024];
            let result = loop {
                match gallery_gif::Input::read(&mut input, &mut buffer) {
                    Ok(0) => break Ok(()),
                    Ok(_) => {}
                    Err(error) => break Err(error),
                }
            };
            assert_eq!(result, if extra == 0 { Ok(()) } else { Err(Error::MEDIA_TOO_LARGE) });
        }
    }

    struct Mock {
        bytes: Vec<u8>,
        offset: usize,
        busy: bool,
        fail_at: Option<usize>,
    }
    impl Transport for Mock {
        type Error = Error;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Error> {
            let (_, epoch, token, offset, capacity) = gallery::decode_fetch_request(request).ok_or(Error::INVALID)?;
            assert_eq!((epoch, token, offset as usize), (1, 2, self.offset));
            if self.busy {
                self.busy = false;
                return document_wire::encode_response(output, FETCH_READ, Error::BUSY.0, &[]).ok_or(Error::INVALID);
            }
            if self.fail_at.is_some_and(|at| self.offset >= at) {
                return document_wire::encode_response(output, FETCH_READ, Error::IO.0, &[]).ok_or(Error::INVALID);
            }
            let count = (self.bytes.len() - self.offset).min(usize::from(capacity)).min(3);
            let frame =
                document_wire::encode_response(output, FETCH_READ, 0, &self.bytes[self.offset..self.offset + count])
                    .ok_or(Error::INVALID)?;
            self.offset += count;
            Ok(frame)
        }
    }

    #[derive(Default)]
    struct Waiter(usize);
    impl Wait<Error> for Waiter {
        fn busy(&mut self) -> Result<(), Error> {
            self.0 += 1;
            Ok(())
        }
        fn transport_error(&mut self, error: Error) -> Error {
            error
        }
    }

    #[derive(Default)]
    struct Lifecycle {
        opens: usize,
        stops: usize,
    }

    struct FetchMock {
        stream: Mock,
        lifecycle: Rc<RefCell<Lifecycle>>,
        busy_open: bool,
        fail_stop: bool,
    }

    impl Transport for FetchMock {
        type Error = Error;

        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Error> {
            match request.get(1) {
                Some(&FETCH_OPEN) => {
                    assert_eq!(gallery::decode_fetch_open(request), Some((1, 3, 0)));
                    self.lifecycle.borrow_mut().opens += 1;
                    if core::mem::take(&mut self.busy_open) {
                        document_wire::encode_response(output, FETCH_OPEN, Error::BUSY.0, &[]).ok_or(Error::INVALID)
                    } else {
                        document_wire::encode_response(output, FETCH_OPEN, 0, &2u32.to_le_bytes()).ok_or(Error::INVALID)
                    }
                }
                Some(&FETCH_STOP) => {
                    assert_eq!(gallery::decode_fetch_request(request), Some((FETCH_STOP, 1, 2, 0, 0)));
                    self.lifecycle.borrow_mut().stops += 1;
                    let status = if self.fail_stop { Error::NO_PEER.0 } else { 0 };
                    document_wire::encode_response(output, FETCH_STOP, status, &[]).ok_or(Error::INVALID)
                }
                _ => self.stream.exchange(request, output),
            }
        }
    }

    fn fetch_client(
        bytes: &[u8],
        fail_at: Option<usize>,
        fail_stop: bool,
    ) -> (MediaClient<FetchMock>, Rc<RefCell<Lifecycle>>) {
        let lifecycle = Rc::new(RefCell::new(Lifecycle::default()));
        let client = MediaClient::new(FetchMock {
            stream: Mock { bytes: bytes.to_vec(), offset: 0, busy: true, fail_at },
            lifecycle: lifecycle.clone(),
            busy_open: true,
            fail_stop,
        });
        (client, lifecycle)
    }

    #[derive(Default)]
    struct CatalogLifecycle {
        starts: usize,
        scans: usize,
        stops: usize,
    }

    struct CatalogMock {
        fetch: FetchMock,
        lifecycle: Rc<RefCell<CatalogLifecycle>>,
        fail_stop: bool,
    }

    impl Transport for CatalogMock {
        type Error = Error;

        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Error> {
            match request.get(1) {
                Some(&CATALOG_START) => {
                    assert_eq!(gallery::decode_catalog_start(request), Some((1, "media-source://photos")));
                    let mut state = self.lifecycle.borrow_mut();
                    state.starts += 1;
                    if state.starts == 1 {
                        document_wire::encode_response(output, CATALOG_START, Error::BUSY.0, &[]).ok_or(Error::INVALID)
                    } else {
                        document_wire::encode_response(output, CATALOG_START, 0, &3u32.to_le_bytes())
                            .ok_or(Error::INVALID)
                    }
                }
                Some(&CATALOG_STATUS) => {
                    assert_eq!(gallery::decode_catalog_token(request), Some((CATALOG_STATUS, 1, 3)));
                    let mut state = self.lifecycle.borrow_mut();
                    state.scans += 1;
                    let body = if state.scans == 1 { [0, 0, 0, 0, 0] } else { [1, 1, 0, 0, 0] };
                    document_wire::encode_response(output, CATALOG_STATUS, 0, &body).ok_or(Error::INVALID)
                }
                Some(&CATALOG_STOP) => {
                    assert_eq!(gallery::decode_catalog_token(request), Some((CATALOG_STOP, 1, 3)));
                    self.lifecycle.borrow_mut().stops += 1;
                    let status = if self.fail_stop { Error::NO_PEER.0 } else { 0 };
                    document_wire::encode_response(output, CATALOG_STOP, status, &[]).ok_or(Error::INVALID)
                }
                _ => self.fetch.exchange(request, output),
            }
        }
    }

    fn catalog_client(
        bytes: &[u8],
        fail_fetch: bool,
        fail_stop: bool,
    ) -> (MediaClient<CatalogMock>, Rc<RefCell<CatalogLifecycle>>, Rc<RefCell<Lifecycle>>) {
        let lifecycle = Rc::new(RefCell::new(CatalogLifecycle::default()));
        let (fetch, fetch_lifecycle) = fetch_client(bytes, fail_fetch.then_some(bytes.len()), false);
        let client =
            MediaClient::new(CatalogMock { fetch: fetch.into_transport(), lifecycle: lifecycle.clone(), fail_stop });
        (client, lifecycle, fetch_lifecycle)
    }

    #[test]
    fn catalog_scans_fetches_and_releases_both_resources() {
        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        let (mut client, lifecycle, fetch_lifecycle) = catalog_client(png, false, false);
        let mut wait = Waiter::default();
        let result = with_catalog(&mut client, &mut wait, 1, "media-source://photos", |client, wait, token, count| {
            assert_eq!(count, 1);
            fetch_still(client, wait, 1, token, 0, (100, 100))
        })
        .unwrap();
        assert!(!result.pixels.is_empty());
        assert_eq!((lifecycle.borrow().starts, lifecycle.borrow().scans, lifecycle.borrow().stops), (2, 2, 1));
        assert_eq!(fetch_lifecycle.borrow().stops, 1);
        assert_eq!(wait.0, 4);
    }

    #[test]
    fn catalog_preserves_fetch_error_when_catalog_cleanup_also_fails() {
        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        let (mut client, lifecycle, fetch_lifecycle) = catalog_client(png, true, true);
        let mut wait = Waiter::default();
        let result = with_catalog(&mut client, &mut wait, 1, "media-source://photos", |client, wait, token, _| {
            fetch_still(client, wait, 1, token, 0, (100, 100))
        });
        assert!(matches!(
            result,
            Err(CatalogError::Cleanup { operation: Some(FetchError::Operation(Error::IO)), cleanup: Error::NO_PEER })
        ));
        assert_eq!(lifecycle.borrow().stops, 1);
        assert_eq!(fetch_lifecycle.borrow().stops, 1);
    }

    #[test]
    fn catalog_cancellation_during_scan_still_releases_catalog() {
        struct CancelOnScan(usize);
        impl Wait<Error> for CancelOnScan {
            fn busy(&mut self) -> Result<(), Error> {
                self.0 += 1;
                if self.0 == 2 { Err(Error::CANCELLED) } else { Ok(()) }
            }
            fn transport_error(&mut self, error: Error) -> Error {
                error
            }
        }
        let (mut client, lifecycle, _) = catalog_client(b"", false, false);
        let mut wait = CancelOnScan(0);
        let result =
            with_catalog(&mut client, &mut wait, 1, "media-source://photos", |_, _, _, _| -> Result<(), FetchError> {
                panic!("cancelled catalog must not reach consumer")
            });
        assert_eq!(result, Err(CatalogError::Operation(FetchError::Operation(Error::CANCELLED))));
        assert_eq!(lifecycle.borrow().stops, 1);
    }

    #[test]
    fn fetch_still_releases_stream_after_decoding_and_retries_busy() {
        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        let jpeg = include_bytes!("../../../../kolibri/tests/bilder/jpg_420.jpg");
        for bytes in [png.as_slice(), jpeg.as_slice()] {
            let (mut client, lifecycle) = fetch_client(bytes, None, false);
            let mut wait = Waiter::default();
            let still = fetch_still(&mut client, &mut wait, 1, 3, 0, (100, 100)).unwrap();
            assert!(still.size.0 > 0 && still.size.1 > 0);
            assert_eq!(still.pixels.len(), usize::from(still.size.0) * usize::from(still.size.1));
            assert_eq!(wait.0, 2);
            assert_eq!((lifecycle.borrow().opens, lifecycle.borrow().stops), (2, 1));
        }
    }

    #[test]
    fn streamed_images_match_the_same_decoder_on_direct_input() {
        struct Direct<'a>(&'a [u8]);
        impl gallery_gif::Input for Direct<'_> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                let count = output.len().min(self.0.len());
                output[..count].copy_from_slice(&self.0[..count]);
                self.0 = &self.0[count..];
                Ok(count)
            }
        }
        impl hati_jpeg::Input for Direct<'_> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                gallery_gif::Input::read(self, output)
            }
        }

        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        let jpeg = include_bytes!("../../../../kolibri/tests/bilder/jpg_420.jpg");
        let mut rotated = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34, b'E', b'x', b'i', b'f', 0, 0];
        rotated.extend_from_slice(&[
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ]);
        rotated.extend_from_slice(&jpeg[2..]);
        for (bytes, format) in [
            (png.as_slice(), ImageFormat::Png),
            (jpeg.as_slice(), ImageFormat::Jpeg),
            (rotated.as_slice(), ImageFormat::Jpeg),
        ] {
            let (mut client, _) = fetch_client(bytes, None, false);
            let mut wait = Waiter::default();
            let actual = fetch_still(&mut client, &mut wait, 1, 3, 0, (100, 100)).unwrap();
            let expected = match format {
                ImageFormat::Png => super::super::decode_png(None, Direct(bytes), (100, 100), u64::MAX).unwrap(),
                ImageFormat::Jpeg => super::super::decode_jpeg(
                    None,
                    Direct(bytes),
                    (100, 100),
                    gallery::MAX_STREAMED_JPEG_BYTES,
                    super::super::MAX_SD_JPEG_PIXELS,
                )
                .unwrap(),
                ImageFormat::Gif => unreachable!(),
            };
            assert_eq!(actual.size, expected.size);
            assert_eq!(&*actual.pixels, &*expected.pixels);
        }
    }

    #[test]
    fn cancelling_a_busy_fetch_stops_the_open_stream() {
        struct Cancel;
        impl Wait<Error> for Cancel {
            fn busy(&mut self) -> Result<(), Error> {
                Err(Error::CANCELLED)
            }
            fn transport_error(&mut self, error: Error) -> Error {
                error
            }
        }
        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        let (client, lifecycle) = fetch_client(png, None, false);
        let mut transport = client.into_transport();
        transport.busy_open = false;
        let mut client = MediaClient::new(transport);
        assert!(matches!(
            fetch_still(&mut client, &mut Cancel, 1, 3, 0, (100, 100)),
            Err(FetchError::Operation(Error::CANCELLED))
        ));
        assert_eq!(lifecycle.borrow().stops, 1);
    }

    #[test]
    fn fetch_still_discards_data_and_reports_operation_and_cleanup_failures() {
        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        for (fail_at, fail_stop, expected) in [
            (Some(png.len()), false, FetchError::Operation(Error::IO)),
            (Some(png.len()), true, FetchError::Cleanup { operation: Some(Error::IO), cleanup: Error::NO_PEER }),
            (None, true, FetchError::Cleanup { operation: None, cleanup: Error::NO_PEER }),
        ] {
            let (mut client, lifecycle) = fetch_client(png, fail_at, fail_stop);
            let mut wait = Waiter::default();
            match fetch_still(&mut client, &mut wait, 1, 3, 0, (100, 100)) {
                Err(error) => assert_eq!(error, expected),
                Ok(_) => panic!("a failed fetch must not publish pixels"),
            }
            assert_eq!(lifecycle.borrow().stops, 1);
        }
    }

    #[test]
    fn fetch_still_stops_unsupported_gif_without_publishing() {
        let gif = include_bytes!("../../../../kolibri/tests/bilder/gif_anim.gif");
        let (mut client, lifecycle) = fetch_client(gif, None, false);
        let mut wait = Waiter::default();
        assert!(matches!(
            fetch_still(&mut client, &mut wait, 1, 3, 0, (100, 100)),
            Err(FetchError::Operation(Error::UNSUPPORTED))
        ));
        assert_eq!(lifecycle.borrow().stops, 1);
    }

    #[test]
    fn fragmented_stream_replays_its_signature_and_waits_for_backpressure() {
        let bytes = b"\x89PNG\r\n\x1a\nmore".to_vec();
        let mut client = MediaClient::new(Mock { bytes: bytes.clone(), offset: 0, busy: true, fail_at: None });
        let mut wait = Waiter::default();
        let mut input = Input::new(&mut client, &mut wait, 1, 2).unwrap();
        assert_eq!(input.format(), Ok(Some(ImageFormat::Png)));
        let mut actual = Vec::new();
        let mut chunk = [0; 2];
        loop {
            let count = gallery_gif::Input::read(&mut input, &mut chunk).unwrap();
            if count == 0 {
                break;
            }
            actual.extend_from_slice(&chunk[..count]);
        }
        assert_eq!(actual, bytes);
        assert_eq!(wait.0, 1);
    }

    #[test]
    fn late_failure_is_not_reported_as_eof() {
        let mut client =
            MediaClient::new(Mock { bytes: vec![0xff, 0xd8, 1, 2, 3, 4], offset: 0, busy: false, fail_at: Some(3) });
        let mut wait = Waiter::default();
        let mut input = Input::new(&mut client, &mut wait, 1, 2).unwrap();
        assert_eq!(input.format(), Err(Error::IO));
    }

    #[test]
    fn format_detection_cannot_be_retried_after_empty_or_failed_stream() {
        for fail_at in [None, Some(0)] {
            let mut client = MediaClient::new(Mock { bytes: vec![], offset: 0, busy: false, fail_at });
            let mut wait = Waiter::default();
            let mut input = Input::new(&mut client, &mut wait, 1, 2).unwrap();
            if fail_at.is_some() {
                assert_eq!(input.format(), Err(Error::IO));
            } else {
                assert_eq!(input.format(), Ok(None));
            }
            assert_eq!(input.format(), Err(Error::INVALID));
        }
    }

    #[test]
    fn real_decoders_require_successful_transport_eof() {
        use hati_core::{
            gallery_gif::{Canvas, CanvasError, ScaledCanvas},
            gallery_png,
        };

        let png = include_bytes!("../../../../kolibri/tests/bilder/png_rgb8.png");
        let jpeg = include_bytes!("../../../../kolibri/tests/bilder/jpg_420.jpg");
        for (bytes, format) in [(png.as_slice(), ImageFormat::Png), (jpeg.as_slice(), ImageFormat::Jpeg)] {
            for fail_eof in [false, true] {
                let mut client = MediaClient::new(Mock {
                    bytes: bytes.to_vec(),
                    offset: 0,
                    busy: true,
                    fail_at: fail_eof.then_some(bytes.len()),
                });
                let mut wait = Waiter::default();
                let mut input = Input::new(&mut client, &mut wait, 1, 2).unwrap();
                assert_eq!(input.format(), Ok(Some(format)));
                let mut frame = vec![0; 100];
                let result = match format {
                    ImageFormat::Png => {
                        let mut decoder = gallery_png::Decoder::new::<CanvasError>(input).unwrap();
                        let dimensions = decoder.dimensions();
                        let mut canvas = ScaledCanvas::new(dimensions, (10, 10), &mut frame, &mut []).unwrap();
                        decoder.decode(&mut canvas).map_err(super::super::png_error)
                    }
                    ImageFormat::Jpeg => {
                        let mut decoder = hati_jpeg::Decoder::new::<CanvasError>(
                            input,
                            gallery::MAX_STREAMED_JPEG_BYTES,
                            32 * 1024 * 1024,
                        )
                        .unwrap();
                        let dimensions = decoder.dimensions();
                        let mut canvas = ScaledCanvas::new(dimensions, (10, 10), &mut frame, &mut []).unwrap();
                        canvas.initialize(dimensions.0, dimensions.1, None).unwrap();
                        decoder.decode(|x, y, pixels| canvas.write(x, y, pixels)).map_err(super::super::jpeg_error)
                    }
                    ImageFormat::Gif => unreachable!(),
                };
                assert_eq!(result, if fail_eof { Err(Error::IO) } else { Ok(()) });
            }
        }
    }
}
