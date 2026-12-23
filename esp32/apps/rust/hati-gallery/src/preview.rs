use alloc::{rc::Rc, string::String, vec::Vec};
use esp32os_app::{App, Error, IPC_EVENT, IPC_PEER_EXIT, Ipc, Result, SdMediaFolder, TempMedia};
use hati_core::{
    gallery::{self, ImageFormat, Slideshow},
    gallery_frame::{Frame, Sender},
    gallery_gif::{self, CanvasError, Decoder, OwnedCanvasError, OwnedScaledCanvas},
    gallery_png,
    gallery_worker::{self, Message},
};

const DESKTOP: &str = "hati.desktop.preview";
const MAX_PIXELS: usize = gallery_worker::MAX_PREVIEW_PIXELS;
const RETRY_MS: u64 = 5_000;

struct SdInput<'a> {
    app: &'a App<'a>,
    path: String,
    folder: Option<SdMediaFolder<'a>>,
    index: u32,
    offset: u32,
    buffer: Vec<u8>,
    position: usize,
    length: usize,
}

impl<'a> SdInput<'a> {
    fn new(app: &'a App<'a>, folder: SdMediaFolder<'a>, path: &str, index: u32) -> Result<Self> {
        let mut owned_path = String::new();
        owned_path.try_reserve_exact(path.len()).map_err(|_| Error(-30))?;
        owned_path.push_str(path);
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(1024).map_err(|_| Error(-30))?;
        buffer.resize(1024, 0);
        Ok(Self { app, path: owned_path, folder: Some(folder), index, offset: 0, buffer, position: 0, length: 0 })
    }

    fn close(&mut self) {
        self.folder = None;
    }
}

impl gallery_gif::Input for SdInput<'_> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        if self.position == self.length {
            if self.folder.is_none() {
                self.folder = Some(self.app.open_sd_media(&self.path)?);
            }
            self.length =
                self.folder.as_ref().ok_or(Error::INVALID)?.read(self.index, self.offset, &mut self.buffer)?;
            self.offset = self.offset.checked_add(self.length as u32).ok_or(Error::INVALID)?;
            self.position = 0;
        }
        let count = output.len().min(self.length - self.position);
        output[..count].copy_from_slice(&self.buffer[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

enum Input<'a> {
    Sd(SdInput<'a>),
    Remote { scratch: Rc<TempMedia<'a>>, offset: u32 },
}

impl<'a> Input<'a> {
    fn new(app: &'a App<'a>, folder: SdMediaFolder<'a>, path: &str, index: u32) -> Result<Self> {
        SdInput::new(app, folder, path, index).map(Self::Sd)
    }

    fn close(&mut self) {
        if let Self::Sd(input) = self {
            input.close();
        }
    }

    fn rewind(&mut self) {
        match self {
            Self::Sd(input) => {
                input.offset = 0;
                input.position = 0;
                input.length = 0;
            }
            Self::Remote { offset, .. } => *offset = 0,
        }
    }

    fn restart(&self, app: &'a App<'a>, index: u32) -> Result<Self> {
        match self {
            Self::Sd(input) => Self::new(app, app.open_sd_media(&input.path)?, &input.path, index),
            Self::Remote { scratch, .. } => Ok(Self::Remote { scratch: Rc::clone(scratch), offset: 0 }),
        }
    }
}

impl gallery_gif::Input for Input<'_> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        match self {
            Self::Sd(input) => gallery_gif::Input::read(input, output),
            Self::Remote { scratch, offset } => {
                let count = scratch.read(*offset, output)?;
                *offset = offset
                    .checked_add(u32::try_from(count).map_err(|_| Error::INVALID)?)
                    .ok_or(Error::MEDIA_TOO_LARGE)?;
                Ok(count)
            }
        }
    }
}

impl hati_jpeg::Input for Input<'_> {
    type Error = Error;

    fn read(&mut self, output: &mut [u8]) -> Result<usize> {
        gallery_gif::Input::read(self, output)
    }
}

enum Image<'a> {
    Still(OwnedScaledCanvas<super::Pixels<'a>>),
    DecodedStill(super::Still<'a>),
    Animation {
        decoder: Decoder<Input<'a>>,
        canvas: OwnedScaledCanvas<super::Pixels<'a>>,
        due: u64,
        repeat: Option<u16>,
        completed: u32,
    },
}

impl Image<'_> {
    fn pixels(&self) -> &[u32] {
        match self {
            Self::Still(canvas) | Self::Animation { canvas, .. } => canvas.pixels(),
            Self::DecodedStill(still) => &still.pixels,
        }
    }
}

struct Slot<'a> {
    generation: u64,
    viewport: (u16, u16),
    source: gallery::OwnedSource,
    slideshow: Slideshow,
    image: Option<Image<'a>>,
    dimensions: (u16, u16),
    sequence: u64,
    sender: Option<Sender>,
    refresh_at: Option<u64>,
}

fn canvas<'a>(
    app: &'a App<'a>,
    source: (u16, u16),
    viewport: (u16, u16),
) -> Result<((u16, u16), OwnedScaledCanvas<super::Pixels<'a>>)> {
    let output = super::canvas_size(source, (u32::from(viewport.0), u32::from(viewport.1)))?;
    let count = usize::from(output.0) * usize::from(output.1);
    let canvas = OwnedScaledCanvas::with_buffers(
        source,
        output,
        MAX_PIXELS,
        super::pixels(Some(app), count)?,
        super::pixels(Some(app), count)?,
    )
    .map_err(|error| match error {
        OwnedCanvasError::Invalid => Error::INVALID,
        OwnedCanvasError::NoMemory => Error(-30),
    })?;
    Ok((output, canvas))
}

impl<'a> Slot<'a> {
    #[inline(never)]
    fn start(
        app: &'a App<'a>,
        generation: u64,
        viewport: (u16, u16),
        interval: u32,
        source: gallery::Source<'_>,
        now: u64,
        sequence: u64,
        index: usize,
        remote: &mut super::ha_preview::Remote,
        peer: u32,
    ) -> Result<Self> {
        let mut slot = Self {
            generation,
            viewport,
            source: gallery::OwnedSource::new(source).map_err(|_| Error(-30))?,
            slideshow: Slideshow::new(interval),
            image: None,
            dimensions: (0, 0),
            sequence,
            sender: None,
            refresh_at: None,
        };
        match source {
            gallery::Source::SdFolder(folder) => {
                let sd = app.open_sd_media(folder)?;
                let count = sd.count()?;
                if slot.slideshow.replace(count, now).is_none() {
                    return Err(Error::NOT_FOUND);
                }
                for _ in 0..index.min(count - 1) {
                    slot.slideshow.next(now);
                }
                slot.load(app, sd, now)?;
            }
            _ => slot.load_remote(app, remote, peer, now, index, interval)?,
        }
        Ok(slot)
    }

    fn load_remote(
        &mut self,
        app: &'a App<'a>,
        remote: &mut super::ha_preview::Remote,
        peer: u32,
        now: u64,
        index: usize,
        interval: u32,
    ) -> Result<()> {
        let (count, picture) = remote.fetch(app, peer, self.source.as_source(), index, self.viewport)?;
        if self.slideshow.replace(count, now).is_none() {
            return Err(Error::NOT_FOUND);
        }
        for _ in 0..index.min(count - 1) {
            self.slideshow.next(now);
        }
        let (dimensions, image) = match picture {
            super::media::Picture::Still(still) => (still.size, Image::DecodedStill(still)),
            super::media::Picture::Gif(scratch) => {
                let input = Input::Remote { scratch: Rc::new(scratch), offset: 0 };
                let mut decoder = Decoder::new::<CanvasError>(input, gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
                    .map_err(super::gif_error)?;
                let (dimensions, mut canvas) = canvas(app, decoder.dimensions(), self.viewport)?;
                let frame = decoder.next(&mut canvas).map_err(super::gif_error)?.ok_or(Error::INVALID)?;
                let due = now.saturating_add(u64::from(frame.delay_ms));
                (dimensions, Image::Animation { decoder, canvas, due, repeat: frame.repeat, completed: 0 })
            }
        };
        self.dimensions = dimensions;
        self.image = Some(image);
        let refreshed = if matches!(self.source.as_source(), gallery::Source::ImageEntity(entity) if gallery_worker::valid_camera(entity))
        {
            app.clock()?.monotonic_ns() / 1_000_000
        } else {
            now
        };
        self.refresh_at = matches!(self.source.as_source(), gallery::Source::ImageEntity(_))
            .then_some(refreshed.saturating_add(u64::from(interval) * 1_000));
        self.prepare()
    }

    #[inline(never)]
    fn load(&mut self, app: &'a App<'a>, folder: SdMediaFolder<'a>, now: u64) -> Result<()> {
        let index = self.slideshow.current().ok_or(Error::INVALID)?.index as u32;
        let mut signature = [0; 8];
        let gallery::Source::SdFolder(path) = self.source.as_source() else {
            return Err(Error::INVALID);
        };
        let mut input = Input::new(app, folder, path, index)?;
        let mut size = 0;
        while size < signature.len() {
            let count = gallery_gif::Input::read(&mut input, &mut signature[size..])?;
            if count == 0 {
                break;
            }
            size += count;
        }
        input.rewind();
        let (dimensions, image) = match gallery::image_format(&signature[..size]) {
            Some(ImageFormat::Gif) => {
                let mut decoder = Decoder::new::<CanvasError>(input, gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
                    .map_err(super::gif_error)?;
                let (dimensions, mut canvas) = canvas(app, decoder.dimensions(), self.viewport)?;
                let frame = decoder.next(&mut canvas).map_err(super::gif_error)?.ok_or(Error::INVALID)?;
                decoder.input_mut().close();
                let due = now.saturating_add(u64::from(frame.delay_ms));
                (dimensions, Image::Animation { decoder, canvas, due, repeat: frame.repeat, completed: 0 })
            }
            Some(ImageFormat::Png) => {
                let mut decoder = gallery_png::Decoder::new::<CanvasError>(input).map_err(super::png_error)?;
                let (dimensions, mut canvas) = canvas(app, decoder.dimensions(), self.viewport)?;
                decoder.decode(&mut canvas).map_err(super::png_error)?;
                (dimensions, Image::Still(canvas))
            }
            Some(ImageFormat::Jpeg) => {
                let limit = gallery::image_limit(self.source.as_source(), ImageFormat::Jpeg);
                let viewport = (u32::from(self.viewport.0), u32::from(self.viewport.1));
                let still = super::decode_jpeg(Some(app), input, viewport, limit, super::MAX_SD_JPEG_PIXELS)?;
                (still.size, Image::DecodedStill(still))
            }
            None => return Err(Error::INVALID),
        };
        self.dimensions = dimensions;
        self.image = Some(image);
        self.prepare()
    }

    fn prepare(&mut self) -> Result<()> {
        self.sequence = self.sequence.checked_add(1).ok_or(Error::INVALID)?;
        self.sender = Some(
            Sender::new(Frame {
                generation: self.generation,
                sequence: self.sequence,
                width: self.dimensions.0,
                height: self.dimensions.1,
            })
            .ok_or(Error::INVALID)?,
        );
        Ok(())
    }

    #[inline(never)]
    fn send_frame(&mut self, ipc: &Ipc<'_>, peer: u32) -> Result<bool> {
        let sender = self.sender.as_mut().ok_or(Error::INVALID)?;
        let pixels = self.image.as_ref().ok_or(Error::INVALID)?.pixels();
        let mut wire = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = sender.next(pixels, &mut wire).ok_or(Error::INVALID)?;
        match ipc.event(peer, &wire[..size]) {
            Ok(()) => {
                if !sender.accepted(pixels) {
                    return Err(Error::INVALID);
                }
                if sender.done() {
                    self.sender = None;
                }
                Ok(true)
            }
            Err(Error::BUSY) => Ok(false),
            Err(error) => Err(error),
        }
    }

    #[inline(never)]
    fn tick(
        &mut self,
        app: &'a App<'a>,
        ipc: &Ipc<'_>,
        peer: u32,
        now: u64,
        interval: u32,
        remote: &mut super::ha_preview::Remote,
    ) -> Result<()> {
        if self.sender.is_some() {
            for _ in 0..16 {
                if self.sender.is_none() || !self.send_frame(ipc, peer)? {
                    break;
                }
            }
            return Ok(());
        }
        if self.slideshow.tick(now).is_some() || self.refresh_at.is_some_and(|at| now >= at) {
            self.image = None;
            return match self.source.as_source() {
                gallery::Source::SdFolder(path) => self.load(app, app.open_sd_media(path)?, now),
                _ => self.load_remote(
                    app,
                    remote,
                    peer,
                    now,
                    self.slideshow.current().ok_or(Error::INVALID)?.index,
                    interval,
                ),
            };
        }
        self.advance_animation(app, now)
    }

    #[inline(never)]
    fn advance_animation(&mut self, app: &'a App<'a>, now: u64) -> Result<()> {
        let image = self.image.as_mut().ok_or(Error::INVALID)?;
        let Image::Animation { decoder, canvas, due, repeat, completed } = image else {
            return Ok(());
        };
        if now < *due {
            return Ok(());
        }
        let frame = decoder.next(canvas).map_err(super::gif_error)?;
        decoder.input_mut().close();
        match frame {
            Some(frame) => {
                *repeat = frame.repeat;
                *due = now.saturating_add(u64::from(frame.delay_ms));
                self.prepare()
            }
            None => {
                *completed = completed.saturating_add(1);
                if repeat.is_some_and(|count| count == 0 || *completed <= u32::from(count)) {
                    let index = self.slideshow.current().ok_or(Error::INVALID)?.index as u32;
                    let input = decoder.input_mut().restart(app, index)?;
                    *decoder = Decoder::new::<CanvasError>(input, gallery::MAX_IMAGE_ENTITY_PIXELS as u32)
                        .map_err(super::gif_error)?;
                    decoder.input_mut().close();
                    *due = now;
                } else {
                    *due = u64::MAX;
                }
                Ok(())
            }
        }
    }
}

struct ManagedSlot<'a> {
    generation: u64,
    viewport: (u16, u16),
    interval: u32,
    source: gallery::OwnedSource,
    sequence: u64,
    index: usize,
    next_retry: u64,
    error: Option<Error>,
    active: Option<Slot<'a>>,
    opening: bool,
    paused: bool,
}

impl<'a> ManagedSlot<'a> {
    fn new(generation: u64, viewport: (u16, u16), interval: u32, source: gallery::Source<'_>) -> Result<Self> {
        Ok(Self {
            generation,
            viewport,
            interval,
            source: gallery::OwnedSource::new(source).map_err(|_| Error(-30))?,
            sequence: 0,
            index: 0,
            next_retry: 0,
            error: None,
            active: None,
            opening: false,
            paused: false,
        })
    }

    #[inline(never)]
    fn tick(
        &mut self,
        app: &'a App<'a>,
        ipc: &Ipc<'_>,
        peer: u32,
        now: u64,
        remote: &mut super::ha_preview::Remote,
    ) -> Option<Error> {
        if self.paused || (self.opening && self.active.is_none()) {
            return None;
        }
        if self.active.is_none() {
            if now < self.next_retry {
                return None;
            }
            match Slot::start(
                app,
                self.generation,
                self.viewport,
                self.interval,
                self.source.as_source(),
                now,
                self.sequence,
                self.index,
                remote,
                peer,
            ) {
                Ok(slot) => {
                    self.active = Some(slot);
                    self.error = None;
                }
                Err(error) => return self.failed(error, now),
            }
        }
        let Some(active) = self.active.as_mut() else {
            return Some(Error::INVALID);
        };
        let result = active.tick(app, ipc, peer, now, self.interval, remote);
        if let Err(error) = result {
            if let Some(slot) = self.active.as_ref() {
                self.sequence = slot.sequence;
                if let Some(selection) = slot.slideshow.current() {
                    self.index = selection.index;
                }
            }
            self.active = None;
            return self.failed(error, now);
        }
        None
    }

    fn failed(&mut self, error: Error, now: u64) -> Option<Error> {
        let opening = self.opening;
        self.opening = false;
        self.next_retry = now.saturating_add(RETRY_MS);
        if self.error == Some(error) && !opening {
            return None;
        }
        self.error = Some(error);
        Some(error)
    }

    fn open(&mut self) -> Result<()> {
        if self.paused || self.opening {
            return Err(Error::BUSY);
        }
        self.opening = true;
        Ok(())
    }

    fn selection(&mut self) -> Option<u32> {
        if !self.opening {
            return None;
        }
        let index = if let Some(slot) = self.active.as_ref() {
            if slot.sender.is_some() {
                return None;
            }
            slot.slideshow.current()?.index
        } else {
            self.index
        };
        let index = u32::try_from(index).ok()?;
        self.opening = false;
        self.paused = true;
        Some(index)
    }

    fn resume(&mut self, index: u32) -> Result<()> {
        if !self.paused {
            return Err(Error::INVALID);
        }
        if let Some(slot) = self.active.as_ref() {
            self.sequence = slot.sequence;
        }
        self.active = None;
        self.index = index as usize;
        self.next_retry = 0;
        self.error = None;
        self.paused = false;
        Ok(())
    }
}

fn notify(ipc: &Ipc<'_>, peer: u32, message: Message<'_>) -> Result<bool> {
    let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let size = gallery_worker::encode(message, &mut bytes).ok_or(Error::INVALID)?;
    match ipc.event(peer, &bytes[..size]) {
        Ok(()) => Ok(true),
        Err(Error::BUSY) => Ok(false),
        Err(error) => Err(error),
    }
}

#[inline(never)]
fn add_slot<'a>(
    slots: &mut Vec<ManagedSlot<'a>>,
    generation: u64,
    viewport: (u16, u16),
    interval: u32,
    source: gallery::Source<'_>,
) -> Result<()> {
    let pixels = usize::from(viewport.0) * usize::from(viewport.1);
    let used = slots
        .iter()
        .try_fold(0usize, |total, slot| total.checked_add(usize::from(slot.viewport.0) * usize::from(slot.viewport.1)))
        .ok_or(Error::INVALID)?;
    if slots.iter().any(|slot| slot.generation == generation) {
        return Err(Error::INVALID);
    }
    if used.checked_add(pixels).is_none_or(|total| total > MAX_PIXELS) {
        return Err(Error(-30));
    }
    let slot = ManagedSlot::new(generation, viewport, interval, source)?;
    slots.try_reserve(1).map_err(|_| Error(-30))?;
    slots.push(slot);
    Ok(())
}

#[inline(never)]
pub fn run<'a>(app: &'a App<'a>, kind: gallery_worker::AppKind) -> Result<()> {
    let ipc = app.ipc_with_peer_watch()?;
    let clock = app.clock_with_sleep()?;
    ipc.publish(kind.preview_endpoint(), 1)?;
    let desktop = ipc.discover(DESKTOP, 1)?;
    ipc.watch_peer(desktop)?;
    let mut pending = Some(Message::Ready);
    let mut slots: Vec<ManagedSlot<'a>> = Vec::new();
    let mut remote = super::ha_preview::Remote::new(kind);
    loop {
        if let Some(message) = pending {
            if notify(&ipc, desktop, message)? {
                pending = None;
            }
            if pending.is_some() {
                clock.sleep_ms(10)?;
                continue;
            }
        }
        let mut data = [0; esp32os_app::IPC_MAX_PAYLOAD];
        for _ in 0..8 {
            let queued = remote.queue.borrow_mut().pop_front();
            let message = if let Some(queued) = queued {
                data[..queued.data.len()].copy_from_slice(&queued.data);
                queued.message
            } else {
                match ipc.receive(&mut data) {
                    Ok(message) => message,
                    Err(Error::EMPTY) => break,
                    Err(error) => return Err(error),
                }
            };
            if message.peer != desktop {
                continue;
            }
            if message.kind == IPC_PEER_EXIT {
                return Ok(());
            }
            if message.kind != IPC_EVENT {
                return Err(Error::INVALID);
            }
            match gallery_worker::decode(&data[..message.length as usize]).ok_or(Error::INVALID)? {
                Message::StartSd { generation, width, height, interval, folder } => {
                    if !kind.accepts(gallery::Source::SdFolder(folder)) {
                        return Err(Error::INVALID);
                    }
                    if let Err(error) =
                        add_slot(&mut slots, generation, (width, height), interval, gallery::Source::SdFolder(folder))
                    {
                        pending = Some(Message::Failure { generation, error: error.0 });
                        break;
                    }
                }
                Message::StartHa { generation, width, height, interval, source } => {
                    if !kind.accepts(source) || (kind == gallery_worker::AppKind::Camera && interval != 2) {
                        return Err(Error::INVALID);
                    }
                    if let Err(error) = add_slot(&mut slots, generation, (width, height), interval, source) {
                        pending = Some(Message::Failure { generation, error: error.0 });
                        break;
                    }
                }
                Message::Stop { generation } => slots.retain(|slot| slot.generation != generation),
                Message::StopAll => return Ok(()),
                Message::Open { generation } => {
                    let result = slots
                        .iter_mut()
                        .find(|slot| slot.generation == generation)
                        .ok_or(Error::NOT_FOUND)
                        .and_then(ManagedSlot::open);
                    if let Err(error) = result {
                        pending = Some(Message::OpenFailure { generation, error: error.0 });
                        break;
                    }
                }
                Message::Resume { generation, index } => {
                    let result = slots
                        .iter_mut()
                        .find(|slot| slot.generation == generation)
                        .ok_or(Error::NOT_FOUND)
                        .and_then(|slot| slot.resume(index));
                    if let Err(error) = result {
                        pending = Some(Message::Failure { generation, error: error.0 });
                        break;
                    }
                }
                _ => return Err(Error::UNSUPPORTED),
            }
        }
        if pending.is_some() {
            continue;
        }
        let now = clock.monotonic_ns() / 1_000_000;
        for slot in &mut slots {
            let opening = slot.opening;
            if let Some(error) = slot.tick(app, &ipc, desktop, now, &mut remote) {
                pending = Some(if opening {
                    Message::OpenFailure { generation: slot.generation, error: error.0 }
                } else {
                    Message::Failure { generation: slot.generation, error: error.0 }
                });
                break;
            }
            if let Some(index) = slot.selection() {
                pending = Some(Message::Selection { generation: slot.generation, index });
                break;
            }
        }
        clock.sleep_ms(10)?;
    }
}
