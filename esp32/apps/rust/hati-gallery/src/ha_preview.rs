use alloc::{collections::VecDeque, vec::Vec};
use core::cell::RefCell;
use esp32os_app::{App, Error, IPC_EVENT, IPC_PEER_EXIT, IpcMessage, Result};
use hati_core::{
    gallery::{self, MediaClient, MediaClientError, Source},
    ha_events::{ClientError, Connection},
};
use hati_ipc::{DocumentTransport, Events, ExchangeError};

use crate::media::{self, FetchError, Picture, Wait};

pub struct Queued {
    pub message: IpcMessage,
    pub data: Vec<u8>,
}

pub struct Remote {
    pub queue: RefCell<VecDeque<Queued>>,
    next_id: u32,
    watched_peer: Option<u32>,
    camera: bool,
}

struct Handler<'a> {
    queue: &'a RefCell<VecDeque<Queued>>,
    desktop: u32,
}

fn exchange_error(app: &App<'_>, error: ExchangeError) -> Error {
    if let Some(cancellation) = error.cancellation {
        if let Err(log_error) = app.log(&alloc::format!(
            "HATi Gallery: preview IPC error {}, cancellation {}",
            error.cause.0,
            cancellation.0,
        )) {
            return log_error;
        }
    }
    error.cause
}

impl Events for Handler<'_> {
    fn ui(&mut self, _: esp32os_app::Event) -> Result<()> {
        Ok(())
    }

    fn ipc(&mut self, message: IpcMessage, data: &[u8]) -> Result<()> {
        if message.peer != self.desktop {
            return Err(Error::NO_PEER);
        }
        if !matches!(message.kind, IPC_EVENT | IPC_PEER_EXIT) {
            return Err(Error::INVALID);
        }
        let mut queue = self.queue.borrow_mut();
        if queue.len() == 8 {
            return Err(Error::BUSY);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(data.len()).map_err(|_| Error(-30))?;
        bytes.extend_from_slice(data);
        queue.try_reserve(1).map_err(|_| Error(-30))?;
        let exited = message.kind == IPC_PEER_EXIT;
        queue.push_back(Queued { message, data: bytes });
        if exited { Err(Error::CANCELLED) } else { Ok(()) }
    }
}

struct Waiting<'a> {
    app: &'a App<'a>,
    deadline: u64,
}

impl Wait<ExchangeError> for Waiting<'_> {
    fn progress(&mut self) -> Result<()> {
        if self.app.clock()?.monotonic_ns() >= self.deadline { Err(Error::TIMEOUT) } else { Ok(()) }
    }
    fn busy(&mut self) -> Result<()> {
        self.progress()?;
        self.app.clock_with_sleep()?.sleep_ms(10)
    }
    fn transport_error(&mut self, error: ExchangeError) -> Error {
        exchange_error(self.app, error)
    }
}

fn client_error(app: &App<'_>, error: MediaClientError<ExchangeError>) -> Error {
    match error {
        MediaClientError::Transport(error) => exchange_error(app, error),
        MediaClientError::Remote(code) => Error(code),
        MediaClientError::Protocol => Error::INVALID,
    }
}

impl Remote {
    pub fn new(kind: hati_core::gallery_worker::AppKind) -> Self {
        Self {
            queue: RefCell::new(VecDeque::new()),
            next_id: 1,
            watched_peer: None,
            camera: kind == hati_core::gallery_worker::AppKind::Camera,
        }
    }

    pub fn fetch<'a>(
        &mut self,
        app: &'a App<'a>,
        desktop: u32,
        source: Source<'_>,
        index: usize,
        viewport: (u16, u16),
    ) -> Result<(usize, Picture<'a>)> {
        let ipc = app.ipc_with_peer_watch()?;
        let peer = ipc.discover("hati.documents.experimental", 1)?;
        if self.watched_peer != Some(peer) {
            if let Some(previous) = self.watched_peer {
                match ipc.unwatch_peer(previous) {
                    Ok(()) | Err(Error::NO_PEER) => self.watched_peer = None,
                    Err(error) => return Err(error),
                }
            }
            ipc.watch_peer(peer)?;
            self.watched_peer = Some(peer);
        }
        let mut transport =
            DocumentTransport::new(app, peer, self.next_id, 5_000, Handler { queue: &self.queue, desktop })?;
        let mut wait = Waiting { app, deadline: app.clock()?.monotonic_ns().saturating_add(30_000_000_000) };
        let acquired = MediaClient::new(&mut transport).acquire().map_err(|error| client_error(app, error));
        if let Err(error) = acquired {
            self.next_id = transport.next_request_id();
            return Err(error);
        }
        let result = (|| {
            let status = gallery::media_events(&mut transport).status().map_err(|error| match error {
                ClientError::Transport(error) => exchange_error(app, error),
                ClientError::Remote(code) => Error(code),
                ClientError::Protocol => Error::INVALID,
            })?;
            if status.connection != Connection::Ready || status.epoch == 0 {
                return Err(Error::BUSY);
            }
            let epoch = status.epoch;
            let mut client = MediaClient::new(&mut transport);
            let viewport = (u32::from(viewport.0), u32::from(viewport.1));
            match source {
                Source::MediaFolder(root) => {
                    match media::with_catalog(&mut client, &mut wait, epoch, root, |client, wait, catalog, count| {
                        if count == 0 {
                            return Err(FetchError::Operation(Error::NOT_FOUND));
                        }
                        media::fetch_picture(app, client, wait, epoch, catalog, index.min(count - 1) as u32, viewport)
                            .map(|picture| (count, picture))
                    }) {
                        Ok(picture) => Ok(picture),
                        Err(error) => Err(crate::media_ui::log_catalog_error(app, error)?),
                    }
                }
                Source::ImageEntity(entity) => {
                    let result = if self.camera {
                        media::fetch_camera_picture(app, &mut client, &mut wait, epoch, entity, viewport)
                    } else {
                        media::fetch_entity_picture(app, &mut client, &mut wait, epoch, entity, viewport)
                    };
                    match result {
                        Ok(picture) => Ok((1, picture)),
                        Err(error) => Err(crate::media_ui::log_fetch_error(app, error)?),
                    }
                }
                Source::SdFolder(_) => return Err(Error::INVALID),
            }
        })();
        let cleanup = MediaClient::new(&mut transport).release().map_err(|error| client_error(app, error));
        self.next_id = transport.next_request_id();
        match (result, cleanup) {
            (result, Ok(())) => result,
            (result, Err(error)) => {
                app.log(&alloc::format!(
                    "HATi Gallery: preview error {:?}, release {}",
                    result.err().map(|e| e.0),
                    error.0
                ))?;
                Err(error)
            }
        }
    }
}
