use core::cell::{Cell, RefCell};

use esp32os_app::{
    App, Clock, EVENT_BUTTON, EVENT_POINTER, EVENT_REDRAW, EVENT_TIMEOUT, Error, Event, IPC_PEER_EXIT, IpcMessage,
    Result, TempMedia,
};
use hati_core::{
    gallery::{self, MediaClient, MediaClientError},
    gallery_gif::{self, CanvasError, Decoder, ScaledCanvas},
    ha_events::{ClientError, Connection},
};
use hati_ipc::{DocumentTransport, Events, ExchangeError};

use crate::{
    Action, Slideshow,
    media::{self, CatalogError, FetchError, Wait},
};

mod lvgl_media;

const ENDPOINT: &str = "hati.gallery.media";
const SERVICES: &str = "hati.documents.experimental";
pub const MEDIA_ROOT: &str = "media-source://";
const MAX_PENDING: usize = 16;

#[derive(Clone, Copy)]
pub enum Source<'a> {
    Media(&'a str),
    BrowseMedia(&'a str),
    Entity(&'a str),
    Camera(&'a str),
    ChooseCamera,
}

fn camera_names<T: hati_core::document_client::Transport<Error = ExchangeError>>(
    app: &App<'_>,
    client: &mut MediaClient<T>,
    wait: &mut UiWait<'_, '_>,
    epoch: u64,
) -> Result<alloc::vec::Vec<alloc::string::String>> {
    let token = client.start_cameras(epoch).map_err(|error| client_error(wait, error))?;
    let result = (|| {
        let count = wait_catalog(client, wait, epoch, token)?;
        if count > gallery::MAX_CAMERAS {
            return Err(Error::MEDIA_TOO_LARGE);
        }
        let mut names = alloc::vec::Vec::new();
        names.try_reserve_exact(count).map_err(|_| Error(-30))?;
        let mut buffer = [0; 255];
        for index in 0..count {
            wait.progress()?;
            let name = client
                .catalog_image_title(epoch, token, index as u32, &mut buffer)
                .map_err(|error| client_error(wait, error))?;
            if !hati_core::gallery_worker::valid_camera(name) {
                return Err(Error::INVALID);
            }
            let mut stored = alloc::string::String::new();
            stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
            stored.push_str(name);
            names.push(stored);
        }
        Ok(names)
    })();
    let cleanup = client.stop_catalog(epoch, token).map_err(|error| client_error(wait, error));
    match (result, cleanup) {
        (result, Ok(())) => result,
        (result, Err(error)) => {
            app.log(&alloc::format!(
                "HATi Camera: discovery error {:?}, stop {}",
                result.err().map(|e: Error| e.0),
                error.0
            ))?;
            Err(error)
        }
    }
}

fn draw_cameras(
    app: &App<'_>,
    size: (u32, u32),
    names: &[alloc::string::String],
    page: usize,
    rows: usize,
) -> Result<()> {
    use crate::sd_browser::{ENTRY, PAGE_NEXT, PAGE_PREVIOUS};
    crate::begin_page(app, size)?;
    app.text(8, 10, 0xffffff, "Home Assistant cameras")?;
    app.button(size.0 as i32 - 56, 4, 48, 32, crate::CLOSE, 0x7d3030)?;
    app.text(size.0 as i32 - 42, 12, 0xffffff, "X")?;
    if names.is_empty() {
        app.text(16, 54, 0xffffff, "No cameras found")?;
    }
    for (row, name) in names.iter().skip(page * rows).take(rows).enumerate() {
        let y = 44 + row as i32 * 36;
        app.button(8, y, size.0 - 16, 32, ENTRY + row as u32, 0x263345)?;
        app.text(16, y + 8, 0xffffff, name)?;
    }
    let y = size.1 as i32 - 48;
    for (id, x, label) in [(PAGE_PREVIOUS, 8, "<"), (PAGE_NEXT, 76, ">")] {
        app.button(x, y, 60, 40, id, 0x263345)?;
        app.text(x + 10, y + 12, 0xffffff, label)?;
    }
    app.redraw(false)
}

fn choose_camera<'a, T: hati_core::document_client::Transport<Error = ExchangeError>>(
    app: &'a App<'a>,
    client: &mut MediaClient<T>,
    wait: &mut UiWait<'a, '_>,
    epoch: u64,
    size: (u32, u32),
) -> Result<()> {
    use crate::sd_browser::{ENTRY, PAGE_NEXT, PAGE_PREVIOUS};
    let names = match camera_names(app, client, wait, epoch) {
        Err(Error::CANCELLED) if wait.pending.borrow().has_close() => return Ok(()),
        result => result?,
    };
    let rows = crate::sd_browser::rows(size);
    let mut page = 0usize;
    loop {
        draw_cameras(app, size, &names, page, rows)?;
        loop {
            let event = wait.next(u32::MAX)?;
            if event.kind == EVENT_REDRAW {
                draw_cameras(app, size, &names, page, rows)?;
            } else if event.kind == EVENT_BUTTON {
                match event.value {
                    esp32os_app::BUTTON_CLOSE | crate::CLOSE => return Ok(()),
                    PAGE_PREVIOUS if page > 0 => {
                        page -= 1;
                        break;
                    }
                    PAGE_NEXT if (page + 1) * rows < names.len() => {
                        page += 1;
                        break;
                    }
                    id if id >= ENTRY && id - ENTRY < rows as u32 => {
                        if let Some(name) = names.get(page * rows + (id - ENTRY) as usize) {
                            playback_entity(app, client, wait, epoch, size, name, true)?;
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn wait_catalog<T: hati_core::document_client::Transport<Error = ExchangeError>>(
    client: &mut MediaClient<T>,
    wait: &mut UiWait<'_, '_>,
    epoch: u64,
    catalog: u32,
) -> Result<usize> {
    loop {
        wait.progress()?;
        match client.catalog_status(epoch, catalog) {
            Ok(gallery::CatalogStatus::Ready(count)) => return Ok(count),
            Ok(gallery::CatalogStatus::Scanning) => {}
            Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => {}
            Err(error) => return Err(client_error(wait, error)),
        }
        wait.busy()?;
    }
}

fn browse_media<T: hati_core::document_client::Transport<Error = ExchangeError>>(
    app: &App<'_>,
    client: &mut MediaClient<T>,
    wait: &mut UiWait<'_, '_>,
    epoch: u64,
    catalog: u32,
    size: (u32, u32),
) -> Result<Option<(u32, alloc::string::String)>> {
    use crate::sd_browser::{self, BACK, ENTRY, PAGE_NEXT, PAGE_PREVIOUS, SELECT};
    let rows = sd_browser::rows(size);
    let mut ancestors = alloc::vec::Vec::new();
    ancestors.try_reserve_exact(gallery::MAX_MEDIA_DIRECTORIES).map_err(|_| Error(-30))?;
    ancestors.push((0u32, alloc::string::String::new()));
    let mut page = 0usize;
    loop {
        let current = 0;
        let mut names = alloc::vec::Vec::new();
        let mut ids = alloc::vec::Vec::new();
        let mut buffer = [0; 128];
        for index in 0..gallery::MAX_MEDIA_DIRECTORIES {
            if !wait.pending.borrow().has_button() {
                match wait.progress() {
                    Ok(()) | Err(Error::CANCELLED) => {}
                    Err(error) => return Err(error),
                }
            }
            if wait.pending.borrow().has_close() {
                return Ok(None);
            }
            let Some((id, name)) = client
                .catalog_child(epoch, catalog, current, index as u32, &mut buffer)
                .map_err(|error| client_error(wait, error))?
            else {
                break;
            };
            let mut stored = alloc::string::String::new();
            stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
            stored.push_str(name);
            names.try_reserve(1).map_err(|_| Error(-30))?;
            ids.try_reserve(1).map_err(|_| Error(-30))?;
            names.push(stored);
            ids.push(id);
        }
        page = page.min(names.len().saturating_sub(1) / rows);
        sd_browser::draw(app, size, "HA media folders", &names, page, rows)?;
        loop {
            let event = wait.next(u32::MAX)?;
            if event.kind == EVENT_REDRAW {
                sd_browser::draw(app, size, "HA media folders", &names, page, rows)?;
            } else if event.kind == EVENT_BUTTON {
                match event.value {
                    esp32os_app::BUTTON_CLOSE | crate::CLOSE => return Ok(None),
                    BACK if ancestors.len() > 1 => {
                        loading(app, size)?;
                        client.up_catalog(epoch, catalog).map_err(|error| client_error(wait, error))?;
                        wait_catalog(client, wait, epoch, catalog)?;
                        ancestors.pop();
                        page = 0;
                        break;
                    }
                    BACK => return Ok(None),
                    PAGE_PREVIOUS if page > 0 => {
                        page -= 1;
                        break;
                    }
                    PAGE_NEXT if (page + 1) * rows < names.len() => {
                        page += 1;
                        break;
                    }
                    SELECT => {
                        let mut title = alloc::string::String::from("HA media: /");
                        for (_, name) in ancestors.iter().skip(1) {
                            let separator = !title.ends_with('/');
                            title.try_reserve(name.len() + usize::from(separator)).map_err(|_| Error(-30))?;
                            if separator {
                                title.push('/');
                            }
                            title.push_str(name);
                        }
                        return Ok(Some((current, title)));
                    }
                    id if id >= ENTRY && id - ENTRY < rows as u32 => {
                        let selected = page * rows + (id - ENTRY) as usize;
                        if let (Some(&child), Some(name)) = (ids.get(selected), names.get(selected)) {
                            if ancestors.len() == gallery::MAX_MEDIA_DIRECTORIES {
                                return Err(Error::MEDIA_TOO_LARGE);
                            }
                            let mut stored = alloc::string::String::new();
                            stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
                            stored.push_str(name);
                            loading(app, size)?;
                            client.enter_catalog(epoch, catalog, child).map_err(|error| client_error(wait, error))?;
                            wait_catalog(client, wait, epoch, catalog)?;
                            ancestors.push((child, stored));
                            page = 0;
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

struct Pending {
    events: [Event; MAX_PENDING],
    length: usize,
    lvgl_peer: Option<u32>,
    lvgl_closed: bool,
}

impl Pending {
    fn new() -> Self {
        Self { events: [Event::default(); MAX_PENDING], length: 0, lvgl_peer: None, lvgl_closed: false }
    }

    fn push(&mut self, event: Event) -> Result<()> {
        if !matches!(event.kind, EVENT_BUTTON | EVENT_POINTER | EVENT_REDRAW) {
            return Ok(());
        }
        if event.kind == EVENT_POINTER {
            if let Some(previous) = self.events[..self.length].iter_mut().find(|e| e.kind == EVENT_POINTER) {
                *previous = event;
                return Ok(());
            }
        }
        if event.kind == EVENT_REDRAW && self.events[..self.length].iter().any(|e| e.kind == EVENT_REDRAW) {
            return Ok(());
        }
        if self.length == self.events.len() {
            return Err(Error::BUSY);
        }
        self.events[self.length] = event;
        self.length += 1;
        Ok(())
    }

    fn pop(&mut self) -> Option<Event> {
        if self.length == 0 {
            return None;
        }
        let event = self.events[0];
        self.events.copy_within(1..self.length, 0);
        self.length -= 1;
        Some(event)
    }

    fn has_button(&self) -> bool {
        self.events[..self.length].iter().any(|event| event.kind == EVENT_BUTTON)
    }

    fn has_close(&self) -> bool {
        self.events[..self.length]
            .iter()
            .any(|event| event.kind == EVENT_BUTTON && matches!(event.value, esp32os_app::BUTTON_CLOSE | crate::CLOSE))
    }
}

struct EventHandler<'a> {
    pending: &'a RefCell<Pending>,
    peer: u32,
    desktop: Option<u32>,
}

impl Events for EventHandler<'_> {
    fn ui(&mut self, event: Event) -> Result<()> {
        self.pending.borrow_mut().push(event)
    }

    fn ipc(&mut self, message: IpcMessage, data: &[u8]) -> Result<()> {
        let lvgl_peer = self.pending.borrow().lvgl_peer;
        if let Some(peer) = lvgl_peer && message.peer == peer {
            if let Some(event) = hati_ipc::lvgl_event(peer, message, data)? {
                if esp32os_lvgl_protocol::decode_event(data) == Ok(esp32os_lvgl_protocol::ServiceEvent::Closed) {
                    self.pending.borrow_mut().lvgl_closed = true;
                }
                self.pending.borrow_mut().push(event)?;
            }
            return Ok(());
        }
        if self.desktop == Some(message.peer) && message.kind == IPC_PEER_EXIT {
            Err(Error::CANCELLED)
        } else if message.peer == self.peer && message.kind == IPC_PEER_EXIT {
            Err(Error::NO_PEER)
        } else {
            Err(Error::INVALID)
        }
    }
}

struct UiWait<'a, 'b> {
    app: &'a App<'a>,
    pending: &'b RefCell<Pending>,
    playback: Option<&'b Playback<'a, 'b>>,
}

struct Playback<'a, 'b> {
    index: Cell<u32>,
    interval: u32,
    link: Option<&'b crate::fullscreen::Link<'a>>,
}

impl UiWait<'_, '_> {
    fn interval(&self) -> u32 {
        self.playback.map_or(gallery::DEFAULT_INTERVAL_SECONDS, |p| p.interval)
    }

    fn remember(&self, slideshow: &Slideshow) {
        if let (Some(playback), Some(current)) = (self.playback, slideshow.current()) {
            playback.index.set(current.index as u32);
        }
    }

    fn poll(&mut self, timeout: u32) -> Result<()> {
        if self.pending.borrow().has_button() {
            return Err(Error::CANCELLED);
        }
        let event = self.app.event(timeout)?;
        if event.kind != EVENT_TIMEOUT {
            self.pending.borrow_mut().push(event)?;
        }
        if self.pending.borrow().has_button() { Err(Error::CANCELLED) } else { Ok(()) }
    }

    fn next(&mut self, timeout: u32) -> Result<Event> {
        if let Some(link) = self.playback.and_then(|p| p.link) {
            link.check()?;
        }
        if let Some(event) = self.pending.borrow_mut().pop() {
            return Ok(event);
        }
        self.app.event(timeout)
    }

    fn exchange_error(&self, error: ExchangeError) -> Error {
        if let Some(cancellation) = error.cancellation {
            if let Err(log_error) = self.app.log(&alloc::format!(
                "HATi Gallery: IPC error {}, cancellation {}",
                error.cause.0,
                cancellation.0,
            )) {
                return log_error;
            }
        }
        error.cause
    }
}

impl Wait<ExchangeError> for UiWait<'_, '_> {
    fn busy(&mut self) -> Result<()> {
        self.poll(50)
    }
    fn progress(&mut self) -> Result<()> {
        self.poll(0)
    }
    fn transport_error(&mut self, error: ExchangeError) -> Error {
        self.exchange_error(error)
    }
}

fn client_error(wait: &mut UiWait<'_, '_>, error: MediaClientError<ExchangeError>) -> Error {
    match error {
        MediaClientError::Transport(error) => wait.exchange_error(error),
        MediaClientError::Remote(code) => Error(code),
        MediaClientError::Protocol => Error::INVALID,
    }
}

fn status_error(wait: &mut UiWait<'_, '_>, error: ClientError<ExchangeError>) -> Error {
    match error {
        ClientError::Transport(error) => wait.exchange_error(error),
        ClientError::Remote(code) => Error(code),
        ClientError::Protocol => Error::INVALID,
    }
}

fn loading(app: &App<'_>, size: (u32, u32)) -> Result<()> {
    loading_message(app, size, "HATi Gallery - HA media", "Connecting and scanning media...")
}

fn loading_message(app: &App<'_>, size: (u32, u32), title: &str, message: &str) -> Result<()> {
    crate::begin_page(app, size)?;
    app.text(8, 10, 0xffffff, title)?;
    app.button(size.0 as i32 - 56, 4, 48, 32, crate::CLOSE, 0x7d3030)?;
    app.text(size.0 as i32 - 42, 12, 0xffffff, "X")?;
    app.text(8, crate::HEADER as i32 + 16, 0xffffff, message)?;
    app.redraw(false)
}

fn wait_error(
    app: &App<'_>,
    wait: &mut UiWait<'_, '_>,
    clock: &Clock<'_>,
    size: (u32, u32),
    slideshow: &mut Slideshow,
    error: Error,
    title: &str,
    name: &str,
    overlay: &mut crate::Controls,
) -> Result<bool> {
    let message = if error == Error::UNSUPPORTED {
        alloc::format!("Unsupported image format ({})", error.0)
    } else {
        alloc::format!("Cannot display image ({})", error.0)
    };
    app.log(&alloc::format!("HATi Gallery: {message}"))?;
    crate::draw_playback_error(app, size, title, name, &message, overlay.visible)?;
    loop {
        let event = wait.next(250)?;
        let now = crate::now_ms(clock);
        let changed = overlay.update(event, now);
        match crate::action(event, slideshow, now) {
            Action::Exit => return Ok(false),
            Action::Change => return Ok(true),
            Action::Continue if event.kind == EVENT_REDRAW || changed => {
                crate::draw_playback_error(app, size, title, name, &message, overlay.visible)?
            }
            Action::Continue => {}
        }
    }
}

fn pending_action(wait: &mut UiWait<'_, '_>, slideshow: &mut Slideshow, clock: &Clock<'_>) -> Result<Action> {
    while let Some(event) = wait.pending.borrow_mut().pop() {
        match crate::action(event, slideshow, crate::now_ms(clock)) {
            Action::Continue => {}
            action => return Ok(action),
        }
    }
    Err(Error::CANCELLED)
}

fn show(
    app: &App<'_>,
    wait: &mut UiWait<'_, '_>,
    clock: &Clock<'_>,
    size: (u32, u32),
    still: &crate::Still,
    title: &str,
    label: &str,
    slideshow: &mut Slideshow,
    refresh_at: Option<u64>,
    overlay: &mut crate::Controls,
) -> Result<bool> {
    crate::draw_image(app, size, still.size, &still.pixels, title, label, overlay.visible)?;
    loop {
        let event = wait.next(250)?;
        let now = crate::now_ms(clock);
        let changed = overlay.update(event, now);
        match crate::action(event, slideshow, now) {
            Action::Exit => return Ok(false),
            Action::Change => return Ok(true),
            Action::Continue if event.kind == EVENT_REDRAW || changed => {
                crate::draw_image(app, size, still.size, &still.pixels, title, label, overlay.visible)?
            }
            Action::Continue => {}
        }
        if refresh_at.is_some_and(|deadline| crate::now_ms(clock) >= deadline) {
            return Ok(true);
        }
    }
}

struct ScratchInput<'s, 'a, 'b> {
    scratch: &'s TempMedia<'a>,
    app: &'a App<'a>,
    pending: &'b RefCell<Pending>,
    offset: u32,
}

impl gallery_gif::Input for ScratchInput<'_, '_, '_> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        UiWait { app: self.app, pending: self.pending, playback: None }.progress()?;
        let count = self.scratch.read(self.offset, output)?;
        self.offset =
            self.offset.checked_add(u32::try_from(count).map_err(|_| Error::INVALID)?).ok_or(Error::MEDIA_TOO_LARGE)?;
        Ok(count)
    }
}

fn show_gif<'a>(
    app: &'a App<'a>,
    wait: &mut UiWait<'a, '_>,
    clock: &Clock<'_>,
    size: (u32, u32),
    scratch: &TempMedia<'a>,
    title: &str,
    label: &str,
    slideshow: &mut Slideshow,
    refresh_at: Option<u64>,
    overlay: &mut crate::Controls,
) -> Result<bool> {
    let input = || ScratchInput { scratch, app, pending: wait.pending, offset: 0 };
    let mut decoder =
        Decoder::new::<CanvasError>(input(), gallery::MAX_IMAGE_ENTITY_PIXELS as u32).map_err(crate::gif_error)?;
    let dimensions = decoder.dimensions();
    let output = crate::canvas_size(dimensions, size)?;
    let count = usize::from(output.0) * usize::from(output.1);
    let mut pixels = crate::pixels(Some(app), count)?;
    let mut backup = crate::pixels(Some(app), count)?;
    let mut canvas = ScaledCanvas::new(dimensions, output, &mut pixels, &mut backup).ok_or(Error::INVALID)?;
    while decoder.next(&mut canvas).map_err(crate::gif_error)?.is_some() {}
    decoder =
        Decoder::new::<CanvasError>(input(), gallery::MAX_IMAGE_ENTITY_PIXELS as u32).map_err(crate::gif_error)?;
    let mut due = 0u64;
    let mut has_frame = false;
    let mut repeat = None;
    let mut completed = 0u32;
    loop {
        let now = crate::now_ms(clock);
        if refresh_at.is_some_and(|deadline| now >= deadline) || slideshow.tick(now).is_some() {
            return Ok(true);
        }
        if now >= due {
            match decoder.next(&mut canvas).map_err(crate::gif_error)? {
                Some(frame) => {
                    repeat = frame.repeat;
                    has_frame = true;
                    crate::draw_image(app, size, output, canvas.pixels(), title, label, overlay.visible)?;
                    due = crate::now_ms(clock).saturating_add(u64::from(frame.delay_ms));
                }
                None => {
                    completed = completed.saturating_add(1);
                    if repeat.is_some_and(|count| count == 0 || completed <= u32::from(count)) {
                        decoder = Decoder::new::<CanvasError>(input(), gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
                            .map_err(crate::gif_error)?;
                        due = 0;
                    } else {
                        due = u64::MAX;
                    }
                }
            }
        }
        let event = wait.next(due.saturating_sub(crate::now_ms(clock)).min(250) as u32)?;
        let now = crate::now_ms(clock);
        let changed = overlay.update(event, now);
        match crate::action(event, slideshow, now) {
            Action::Exit => return Ok(false),
            Action::Change => return Ok(true),
            Action::Continue if (event.kind == EVENT_REDRAW || changed) && has_frame => {
                crate::draw_image(app, size, output, canvas.pixels(), title, label, overlay.visible)?
            }
            Action::Continue => {}
        }
    }
}

fn show_picture<'a>(
    app: &'a App<'a>,
    wait: &mut UiWait<'a, '_>,
    clock: &Clock<'_>,
    size: (u32, u32),
    picture: media::Picture<'a>,
    title: &str,
    label: &str,
    slideshow: &mut Slideshow,
    refresh_at: Option<u64>,
    overlay: &mut crate::Controls,
) -> Result<bool> {
    match picture {
        media::Picture::Still(still) => {
            show(app, wait, clock, size, &still, title, label, slideshow, refresh_at, overlay)
        }
        media::Picture::Gif(scratch) => {
            let result = show_gif(app, wait, clock, size, &scratch, title, label, slideshow, refresh_at, overlay);
            match scratch.close() {
                Ok(()) => result,
                Err(cleanup) => {
                    app.log(&alloc::format!(
                        "HATi Gallery: GIF playback error {:?}, cleanup {}",
                        result.err().map(|error| error.0),
                        cleanup.0
                    ))?;
                    Err(cleanup)
                }
            }
        }
    }
}

pub(crate) fn log_fetch_error(app: &App<'_>, error: FetchError) -> Result<Error> {
    match error {
        FetchError::Operation(error) => Ok(error),
        FetchError::Cleanup { operation, cleanup } => {
            app.log(&alloc::format!("HATi Gallery: fetch error {:?}, cleanup {}", operation.map(|e| e.0), cleanup.0))?;
            Ok(cleanup)
        }
    }
}

pub(crate) fn log_catalog_error(app: &App<'_>, error: CatalogError) -> Result<Error> {
    match error {
        CatalogError::Operation(error) => log_fetch_error(app, error),
        CatalogError::Cleanup { operation, cleanup } => {
            app.log(&alloc::format!("HATi Gallery: catalog error {:?}, cleanup {}", operation, cleanup.0))?;
            Ok(cleanup)
        }
    }
}

fn playback<'a, T>(
    app: &'a App<'a>,
    client: &mut MediaClient<T>,
    wait: &mut UiWait<'a, '_>,
    epoch: u64,
    size: (u32, u32),
    root: &str,
    browse: bool,
) -> Result<()>
where
    T: hati_core::document_client::Transport<Error = ExchangeError>,
{
    let clock = app.clock()?;
    let result = media::with_catalog_mode(client, wait, epoch, root, browse, |client, wait, catalog, count| {
        let (count, title) = if browse {
            let Some((directory, title)) =
                browse_media(app, client, wait, epoch, catalog, size).map_err(FetchError::Operation)?
            else {
                return Ok(());
            };
            loading(app, size).map_err(FetchError::Operation)?;
            client
                .rebase_catalog(epoch, catalog, directory)
                .map_err(|error| FetchError::Operation(client_error(wait, error)))?;
            (wait_catalog(client, wait, epoch, catalog).map_err(FetchError::Operation)?, title)
        } else {
            (count, alloc::format!("HA media: {root}"))
        };
        let mut overlay = crate::Controls::new(crate::now_ms(&clock));
        let mut slideshow = Slideshow::new(wait.interval());
        if slideshow.replace(count, crate::now_ms(&clock)).is_none() {
            if wait_error(app, wait, &clock, size, &mut slideshow, Error::NOT_FOUND, &title, "", &mut overlay)
                .map_err(FetchError::Operation)?
            {
                return Err(FetchError::Operation(Error::NOT_FOUND));
            }
            return Ok(());
        }
        let initial = wait.playback.map_or(0, |p| p.index.get() as usize).min(count - 1);
        for _ in 0..initial {
            slideshow.next(crate::now_ms(&clock));
        }
        let mut displayed = false;
        loop {
            wait.remember(&slideshow);
            let current = slideshow.current().ok_or(FetchError::Operation(Error::INVALID))?;
            let mut name = [0; 128];
            let name = client
                .catalog_image_title(epoch, catalog, current.index as u32, &mut name)
                .map_err(|error| FetchError::Operation(client_error(wait, error)))?;
            if !displayed {
                crate::draw_loading_image(app, size, &title, name, overlay.visible).map_err(FetchError::Operation)?;
            }
            match media::fetch_picture(app, client, wait, epoch, catalog, current.index as u32, size) {
                Ok(picture) => {
                    match show_picture(
                        app,
                        wait,
                        &clock,
                        size,
                        picture,
                        &title,
                        name,
                        &mut slideshow,
                        None,
                        &mut overlay,
                    ) {
                        Ok(false) => return Ok(()),
                        Ok(true) => displayed = true,
                        Err(Error::CANCELLED) => {
                            match pending_action(wait, &mut slideshow, &clock).map_err(FetchError::Operation)? {
                                Action::Exit => return Ok(()),
                                Action::Change => {}
                                Action::Continue => return Err(FetchError::Operation(Error::INVALID)),
                            }
                        }
                        Err(error) => {
                            displayed = false;
                            if !wait_error(app, wait, &clock, size, &mut slideshow, error, &title, name, &mut overlay)
                                .map_err(FetchError::Operation)?
                            {
                                return Ok(());
                            }
                        }
                    }
                }
                Err(FetchError::Operation(Error::CANCELLED)) => {
                    match pending_action(wait, &mut slideshow, &clock).map_err(FetchError::Operation)? {
                        Action::Exit => return Ok(()),
                        Action::Change => {}
                        Action::Continue => return Err(FetchError::Operation(Error::INVALID)),
                    }
                }
                Err(FetchError::Operation(error)) => {
                    displayed = false;
                    if !wait_error(app, wait, &clock, size, &mut slideshow, error, &title, name, &mut overlay)
                        .map_err(FetchError::Operation)?
                    {
                        return Ok(());
                    }
                }
                Err(error) => return Err(error),
            }
        }
    });
    match result {
        Ok(()) => Ok(()),
        Err(CatalogError::Operation(FetchError::Operation(Error::CANCELLED))) => {
            let mut slideshow = Slideshow::new(wait.interval());
            match pending_action(wait, &mut slideshow, &clock)? {
                Action::Exit => Ok(()),
                _ => Err(Error::CANCELLED),
            }
        }
        Err(error) => Err(log_catalog_error(app, error)?),
    }
}

fn playback_entity<'a, T>(
    app: &'a App<'a>,
    client: &mut MediaClient<T>,
    wait: &mut UiWait<'a, '_>,
    epoch: u64,
    size: (u32, u32),
    entity: &str,
    camera: bool,
) -> Result<()>
where
    T: hati_core::document_client::Transport<Error = ExchangeError>,
{
    let clock = app.clock()?;
    let mut slideshow = Slideshow::new(gallery::DEFAULT_INTERVAL_SECONDS);
    let mut overlay = crate::Controls::new(crate::now_ms(&clock));
    slideshow.replace(1, crate::now_ms(&clock)).ok_or(Error::INVALID)?;
    let title = if camera { "HATi Camera" } else { "HA image" };
    let mut displayed = false;
    loop {
        if !displayed {
            crate::draw_loading_image(app, size, title, entity, overlay.visible)?;
        }
        let viewport = size;
        let picture = if camera {
            media::fetch_camera_picture(app, client, wait, epoch, entity, viewport)
        } else {
            media::fetch_entity_picture(app, client, wait, epoch, entity, viewport)
        };
        match picture {
            Ok(picture) => {
                displayed = true;
                let refresh_at = crate::now_ms(&clock).saturating_add(u64::from(wait.interval()) * 1_000);
                match show_picture(
                    app,
                    wait,
                    &clock,
                    size,
                    picture,
                    title,
                    entity,
                    &mut slideshow,
                    Some(refresh_at),
                    &mut overlay,
                ) {
                    Ok(false) => return Ok(()),
                    Ok(true) => {}
                    Err(Error::CANCELLED) => match pending_action(wait, &mut slideshow, &clock)? {
                        Action::Exit => return Ok(()),
                        Action::Change => {}
                        Action::Continue => return Err(Error::INVALID),
                    },
                    Err(error) => {
                        displayed = false;
                        if !wait_error(
                            app,
                            wait,
                            &clock,
                            size,
                            &mut slideshow,
                            error,
                            "HA image",
                            entity,
                            &mut overlay,
                        )? {
                            return Ok(());
                        }
                    }
                }
            }
            Err(FetchError::Operation(Error::CANCELLED)) => match pending_action(wait, &mut slideshow, &clock)? {
                Action::Exit => return Ok(()),
                Action::Change => {}
                Action::Continue => return Err(Error::INVALID),
            },
            Err(FetchError::Operation(error)) => {
                displayed = false;
                if !wait_error(app, wait, &clock, size, &mut slideshow, error, "HA image", entity, &mut overlay)? {
                    return Ok(());
                }
            }
            Err(error) => return Err(log_fetch_error(app, error)?),
        }
    }
}

fn session<'a>(
    app: &'a App<'a>,
    peer: u32,
    size: (u32, u32),
    source: Source<'_>,
    config: &Playback<'a, '_>,
    lvgl: bool,
) -> Result<()> {
    let pending = RefCell::new(Pending::new());
    let mut wait = UiWait { app, pending: &pending, playback: Some(config) };
    let mut transport = DocumentTransport::new(
        app,
        peer,
        1,
        5_000,
        EventHandler { pending: &pending, peer, desktop: config.link.map(|l| l.peer()) },
    )?;
    MediaClient::new(&mut transport).acquire().map_err(|error| client_error(&mut wait, error))?;
    let result = (|| {
        let clock = app.clock()?;
        let deadline = crate::now_ms(&clock).saturating_add(30_000);
        let epoch = loop {
            match wait.progress() {
                Err(Error::CANCELLED) => {
                    let mut slideshow = Slideshow::new(gallery::DEFAULT_INTERVAL_SECONDS);
                    return match pending_action(&mut wait, &mut slideshow, &clock)? {
                        Action::Exit => Ok(()),
                        _ => Err(Error::CANCELLED),
                    };
                }
                Err(error) => return Err(error),
                Ok(()) => {}
            }
            let status =
                gallery::media_events(&mut transport).status().map_err(|error| status_error(&mut wait, error))?;
            if status.connection == Connection::Ready && status.epoch != 0 {
                break status.epoch;
            }
            if crate::now_ms(&clock) >= deadline {
                return Err(Error::TIMEOUT);
            }
            match wait.busy() {
                Err(Error::CANCELLED) => {
                    let mut slideshow = Slideshow::new(gallery::DEFAULT_INTERVAL_SECONDS);
                    return match pending_action(&mut wait, &mut slideshow, &clock)? {
                        Action::Exit => Ok(()),
                        _ => Err(Error::CANCELLED),
                    };
                }
                Err(error) => return Err(error),
                Ok(()) => {}
            }
        };
        if lvgl {
            return lvgl_media::run(app, &mut transport, &mut wait, epoch, size, source);
        }
        let mut client = MediaClient::new(&mut transport);
        match source {
            Source::Media(root) => playback(app, &mut client, &mut wait, epoch, size, root, false),
            Source::BrowseMedia(root) => playback(app, &mut client, &mut wait, epoch, size, root, true),
            Source::Entity(entity) => playback_entity(app, &mut client, &mut wait, epoch, size, entity, false),
            Source::Camera(entity) => playback_entity(app, &mut client, &mut wait, epoch, size, entity, true),
            Source::ChooseCamera => choose_camera(app, &mut client, &mut wait, epoch, size),
        }
    })();
    let cleanup = MediaClient::new(&mut transport).release().map_err(|error| client_error(&mut wait, error));
    match (result, cleanup) {
        (result, Ok(())) => result,
        (result, Err(error)) => {
            app.log(&alloc::format!(
                "HATi Gallery: session error {:?}, release {}",
                result.err().map(|e| e.0),
                error.0
            ))?;
            Err(error)
        }
    }
}

pub fn run<'a>(app: &'a App<'a>, size: (u32, u32), source: Source<'_>) -> Result<()> {
    run_mode(app, size, source, 0, gallery::DEFAULT_INTERVAL_SECONDS, None, false).map(|_| ())
}

pub fn run_camera<'a>(app: &'a App<'a>, size: (u32, u32), entity: &str) -> Result<()> {
    run_mode(app, size, Source::Camera(entity), 0, 2, None, false).map(|_| ())
}

pub fn run_camera_picker<'a>(app: &'a App<'a>, size: (u32, u32)) -> Result<()> {
    run_mode(app, size, Source::ChooseCamera, 0, 2, None, false).map(|_| ())
}

pub fn run_camera_lvgl<'a>(app: &'a App<'a>, size: (u32, u32), entity: Option<&str>) -> Result<()> {
    let source = entity.map_or(Source::ChooseCamera, Source::Camera);
    run_mode(app, size, source, 0, 2, None, true).map(|_| ())
}

pub fn run_lvgl<'a>(app: &'a App<'a>, size: (u32, u32), source: Source<'_>) -> Result<()> {
    run_mode(app, size, source, 0, gallery::DEFAULT_INTERVAL_SECONDS, None, true).map(|_| ())
}

pub fn run_lvgl_sd<'a>(app: &'a App<'a>, size: (u32, u32), path: Option<&str>) -> Result<()> {
    lvgl_media::run_sd(app, size, path, 0, gallery::DEFAULT_INTERVAL_SECONDS, None).map(|_| ())
}

pub fn run_lvgl_sd_linked<'a>(
    app: &'a App<'a>, size: (u32, u32), path: &str, index: u32, interval: u32,
    link: &crate::fullscreen::Link<'a>,
) -> Result<u32> {
    lvgl_media::run_sd(app, size, Some(path), index, interval, Some(link))
}

pub fn run_linked_lvgl<'a>(
    app: &'a App<'a>, size: (u32, u32), source: Source<'_>, index: u32, interval: u32,
    link: &crate::fullscreen::Link<'a>,
) -> Result<u32> {
    run_mode(app, size, source, index, interval, Some(link), true)
}

pub fn run_linked<'a>(
    app: &'a App<'a>,
    size: (u32, u32),
    source: Source<'_>,
    index: u32,
    interval: u32,
    link: &crate::fullscreen::Link<'a>,
) -> Result<u32> {
    run_mode(app, size, source, index, interval, Some(link), false)
}

fn run_mode<'a>(
    app: &'a App<'a>,
    size: (u32, u32),
    source: Source<'_>,
    index: u32,
    interval: u32,
    link: Option<&crate::fullscreen::Link<'a>>,
    lvgl: bool,
) -> Result<u32> {
    if matches!(source, Source::ChooseCamera) {
        loading_message(app, size, "HATi Camera", "Connecting and discovering cameras...")?;
    } else {
        loading(app, size)?;
    }

    let ipc = app.ipc_with_peer_watch()?;
    if link.is_none() {
        let endpoint =
            if matches!(source, Source::Camera(_) | Source::ChooseCamera) { "hati.camera.media" } else { ENDPOINT };
        ipc.publish(endpoint, 1)?;
    }

    let playback = Playback { index: Cell::new(index), interval, link };
    let result = (|| {
        let peer = ipc.discover(SERVICES, 1)?;
        ipc.watch_peer(peer)?;
        session(app, peer, size, source, &playback, lvgl).map(|_| playback.index.get())
    })();
    let cleanup = if link.is_none() { ipc.unpublish() } else { Ok(()) };
    match (result, cleanup) {
        (result, Ok(())) => result,
        (result, Err(error)) => {
            app.log(&alloc::format!(
                "HATi Gallery: media error {:?}, unpublish {}",
                result.err().map(|e| e.0),
                error.0
            ))?;
            Err(error)
        }
    }
}

#[cfg(test)]
mod lvgl_event_tests {
    use super::*;

    #[test]
    fn shared_endpoint_routes_lvgl_clicks_and_peer_exit() {
        let pending = RefCell::new(Pending::new());
        pending.borrow_mut().lvgl_peer = Some(73);
        let mut handler = EventHandler { pending: &pending, peer: 42, desktop: None };
        let click = [1, 4, 0, 0, 0];
        let message = IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 73, length: 5, ..IpcMessage::default() };
        handler.ipc(message, &click).unwrap();
        assert_eq!(pending.borrow_mut().pop().unwrap().value, 4);
        let exit = IpcMessage { kind: IPC_PEER_EXIT, peer: 73, ..IpcMessage::default() };
        assert_eq!(handler.ipc(exit, &[]), Err(Error::PEER_GONE));
    }
}
