use alloc::vec::Vec;
use hati_core::gallery_frame::{self, Image, MemoryAllocator, MemoryError, MemoryStage, Receiver, Request};
use hati_core::{
    gallery,
    gallery_worker::{self, AppKind, Message},
    grid::Grid,
    layout::{TileRect, layout_tiles},
};

fn settings(kind: AppKind, tile: &serde_json::Value) -> Result<gallery::Settings<'_>, gallery::Error> {
    if kind == AppKind::Gallery
        && tile.get("type").and_then(serde_json::Value::as_i64) == Some(hati_core::tile::TILE_MEDIA)
    {
        let entity = hati_core::tile::tile_entity(tile)
            .filter(|entity| entity.starts_with("media_player.") && hati_core::ha::valid_entity_id(entity))
            .ok_or(gallery::Error::InvalidImageEntity)?;
        return Ok(gallery::Settings {
            source: gallery::Source::ImageEntity(entity),
            interval_seconds: gallery::DEFAULT_INTERVAL_SECONDS,
        });
    }
    kind.settings(tile)
}

fn viewport(tile: &serde_json::Value, rect: TileRect, width: i32, height: i32) -> Option<TileRect> {
    if tile.get("type").and_then(serde_json::Value::as_i64) == Some(hati_core::tile::TILE_MEDIA) {
        let art = crate::media::artwork(rect)?;
        let popup = crate::media::artwork(crate::media::Popup::layout((
            u32::try_from(width).ok()?, u32::try_from(height).ok()?,
        )))?;
        let side = art.width.min(popup.width);
        Some(TileRect { width: side, height: side, ..art })
    } else {
        Some(rect)
    }
}

pub fn has_tiles(kind: AppKind, grid: &Grid, width: i32, height: i32) -> bool {
    layout_tiles(grid, width, height).into_iter()
        .any(|tile| settings(kind, tile.data).is_ok() && viewport(tile.data, tile.rect, width, height).is_some())
}

pub enum PreviewBuffer<'a> {
    Heap(Vec<u8>),
    Image { buffer: esp32os_app::ImageBuffer<'a>, length: usize },
}

impl core::ops::Deref for PreviewBuffer<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Heap(bytes) => bytes,
            // SAFETY: the initialized image buffer owns at least `length` bytes.
            Self::Image { buffer, length } => unsafe { core::slice::from_raw_parts(buffer.as_ptr().cast(), *length) },
        }
    }
}

impl core::ops::DerefMut for PreviewBuffer<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Heap(bytes) => bytes,
            // SAFETY: this exclusive borrow covers the initialized allocation.
            Self::Image { buffer, length } => unsafe {
                core::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), *length)
            },
        }
    }
}

#[derive(Clone, Copy)]
struct PreviewAllocator<'a>(Option<&'a esp32os_app::App<'a>>);

impl<'a> MemoryAllocator for PreviewAllocator<'a> {
    type Buffer = PreviewBuffer<'a>;
    fn allocate(&self, length: usize) -> Result<Self::Buffer, MemoryError> {
        if let Some(app) = self.0 {
            let words = length.checked_add(3).ok_or(MemoryError::Invalid)? / 4;
            let buffer = app.image_buffer(words).map_err(|error| MemoryError::Allocation(error.0))?;
            Ok(PreviewBuffer::Image { buffer, length })
        } else {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(length).map_err(|_| MemoryError::NoMemory)?;
            bytes.resize(length, 0);
            Ok(PreviewBuffer::Heap(bytes))
        }
    }

    fn allocated_bytes(&self, buffer: &Self::Buffer) -> usize {
        match buffer {
            PreviewBuffer::Heap(bytes) => bytes.capacity(),
            PreviewBuffer::Image { buffer, .. } => buffer.len() * 4,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NoMemory,
    Frame(gallery_frame::Error<MemoryError>),
}

struct Entry<'a> {
    owner: u32,
    tile: usize,
    generation: u64,
    budget: usize,
    receiver: Receiver<MemoryStage<PreviewAllocator<'a>>>,
    error: Option<i32>,
    memory_error: bool,
    rejected: Option<gallery_frame::Frame>,
}

pub struct Previews<'a> {
    entries: Vec<Entry<'a>>,
    budget: usize,
    reserved: usize,
    allocator: PreviewAllocator<'a>,
    global_error: Option<i32>,
    tile_errors: [Option<i32>; hati_core::grid::MAX_TILES],
}

pub trait PreviewAccess {
    fn image(&self, tile: usize) -> Option<Image<&[u8]>>;
    fn error(&self, tile: usize) -> Option<i32>;
    fn memory_error(&self, tile: usize) -> bool;
}

impl PreviewAccess for Previews<'_> {
    fn image(&self, tile: usize) -> Option<Image<&[u8]>> {
        let image = Previews::image(self, tile)?;
        Some(Image { frame: image.frame, pixels: &image.pixels })
    }

    fn error(&self, tile: usize) -> Option<i32> {
        Previews::error(self, tile)
    }
    fn memory_error(&self, tile: usize) -> bool {
        self.entries.iter().find(|entry| entry.tile == tile).is_some_and(|entry| entry.memory_error)
    }
}

struct Start {
    tile: usize,
    generation: u64,
    viewport: (u16, u16),
    interval: u32,
    source: gallery::OwnedSource,
    sent: bool,
}

pub struct Worker {
    pub pid: u32,
    pub kind: AppKind,
    pub ready: bool,
    pub watched: bool,
    next_generation: u64,
    starts: Vec<Start>,
    stops: Vec<u64>,
    opening: Option<u64>,
    open_sent: bool,
    resume: Option<(u64, u32)>,
}

impl Worker {
    #[cfg(test)]
    pub fn new(pid: u32) -> Self {
        Self::for_kind(pid, AppKind::Gallery)
    }

    pub fn for_kind(pid: u32, kind: AppKind) -> Self {
        Self {
            pid,
            kind,
            ready: false,
            watched: false,
            next_generation: 1,
            starts: Vec::new(),
            stops: Vec::new(),
            opening: None,
            open_sent: false,
            resume: None,
        }
    }

    #[cfg(test)]
    pub fn configure(&mut self, previews: &mut Previews, grid: &Grid, width: i32, height: i32) -> Result<(), Error> {
        previews.clear();
        self.configure_append(previews, grid, width, height)
    }

    pub fn configure_append(
        &mut self,
        previews: &mut Previews<'_>,
        grid: &Grid,
        width: i32,
        height: i32,
    ) -> Result<(), Error> {
        let count = layout_tiles(grid, width, height).into_iter()
            .filter(|tile| settings(self.kind, tile.data).is_ok()
                && viewport(tile.data, tile.rect, width, height).is_some()).count();
        let mut starts = Vec::new();
        starts.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        let mut generation = self.next_generation;
        if count != 0 {
            let mut pixels = 0usize;
            for tile in layout_tiles(grid, width, height) {
                let Ok(gallery::Settings { source, interval_seconds }) = settings(self.kind, tile.data) else {
                    continue;
                };
                let Some(rect) = viewport(tile.data, tile.rect, width, height) else { continue };
                let w = u32::try_from(rect.width).map_err(|_| Error::Invalid)?;
                let h = u32::try_from(rect.height).map_err(|_| Error::Invalid)?;
                if w == 0 || h == 0 {
                    return Err(Error::Invalid);
                }
                pixels = pixels
                    .checked_add(usize::try_from(u64::from(w) * u64::from(h)).map_err(|_| Error::Invalid)?)
                    .ok_or(Error::NoMemory)?;
                if pixels > gallery_worker::MAX_PREVIEW_PIXELS {
                    return Err(Error::NoMemory);
                }
                let viewport =
                    (u16::try_from(w).map_err(|_| Error::Invalid)?, u16::try_from(h).map_err(|_| Error::Invalid)?);
                let source = gallery::OwnedSource::new(source).map_err(|_| Error::NoMemory)?;
                let message = Self::start_message(generation, viewport, interval_seconds, source.as_source());
                if gallery_worker::encode(message, &mut [0; esp32os_app::IPC_MAX_PAYLOAD]).is_none() {
                    return Err(Error::Invalid);
                }
                starts.push(Start {
                    tile: tile.index,
                    generation,
                    viewport,
                    interval: interval_seconds,
                    source,
                    sent: false,
                });
                generation = generation.checked_add(1).ok_or(Error::Invalid)?;
            }
        }
        let mut next_previews = Previews::with_allocator(previews.budget, previews.allocator);
        for start in &starts {
            let bytes = usize::from(start.viewport.0) * usize::from(start.viewport.1) * 2;
            let budget = bytes.div_ceil(4) * 8;
            next_previews.register(self.pid, start.tile, start.generation, start.viewport, budget)?;
        }
        self.stops.try_reserve(self.starts.iter().filter(|start| start.sent).count()).map_err(|_| Error::NoMemory)?;
        if previews.reserved.checked_add(next_previews.reserved).ok_or(Error::NoMemory)? > previews.budget {
            return Err(Error::NoMemory);
        }
        previews.entries.try_reserve(next_previews.entries.len()).map_err(|_| Error::NoMemory)?;
        self.stops.extend(self.starts.iter().filter(|start| start.sent).map(|start| start.generation));
        previews.reserved += next_previews.reserved;
        previews.entries.append(&mut next_previews.entries);
        self.starts = starts;
        self.next_generation = generation;
        self.opening = None;
        self.open_sent = false;
        self.resume = None;
        Ok(())
    }

    pub fn open(&mut self, tile: usize) -> Result<(), Error> {
        if self.opening.is_some() || self.resume.is_some() {
            return Err(Error::Invalid);
        }
        let start = self.starts.iter().find(|start| start.tile == tile && start.sent).ok_or(Error::Invalid)?;
        self.opening = Some(start.generation);
        self.open_sent = false;
        Ok(())
    }

    pub fn has_tile(&self, tile: usize) -> bool {
        self.starts.iter().any(|start| start.tile == tile)
    }
    pub fn busy(&self) -> bool {
        self.opening.is_some() || self.resume.is_some()
    }

    pub fn poll(&mut self, app: &esp32os_app::App<'_>) -> esp32os_app::Result<()> {
        use esp32os_app::{Error as AppError, ProcessState};
        if !self.ready {
            return match app.process()?.status(self.pid)? {
                ProcessState::Running => Ok(()),
                _ => Err(AppError::IO),
            };
        }
        if !self.watched {
            app.ipc_with_peer_watch()?.watch_peer(self.pid)?;
            self.watched = true;
        }
        let ipc = app.ipc()?;
        for _ in 0..8 {
            let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
            let Some(length) = self.next(&mut bytes).map_err(|_| AppError::INVALID)? else { break };
            match ipc.event(self.pid, &bytes[..length]) {
                Ok(()) => self.accepted(),
                Err(AppError::BUSY) => break,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn opening(&self, generation: u64) -> bool {
        self.opening == Some(generation) && self.open_sent
    }

    pub fn fullscreen_start(&self, generation: u64, index: u32, bytes: &mut [u8]) -> Result<usize, Error> {
        if !self.opening(generation) {
            return Err(Error::Invalid);
        }
        let start = self.starts.iter().find(|start| start.generation == generation).ok_or(Error::Invalid)?;
        let message = match start.source.as_source() {
            gallery::Source::SdFolder(folder) => {
                Message::FullscreenStart { generation, index, interval: start.interval, folder }
            }
            source => Message::FullscreenHa { generation, index, interval: start.interval, source },
        };
        gallery_worker::encode(message, bytes).ok_or(Error::Invalid)
    }

    pub fn resume(&mut self, generation: u64, index: u32) -> Result<(), Error> {
        if !self.opening(generation) {
            return Err(Error::Invalid);
        }
        self.resume = Some((generation, index));
        Ok(())
    }

    pub fn open_failed(&mut self, generation: u64) {
        if self.opening == Some(generation) {
            self.opening = None;
            self.open_sent = false;
        }
    }

    pub fn next(&self, bytes: &mut [u8]) -> Result<Option<usize>, Error> {
        if !self.ready {
            return Ok(None);
        }
        let message = if let Some(&generation) = self.stops.first() {
            Message::Stop { generation }
        } else if let Some((generation, index)) = self.resume {
            Message::Resume { generation, index }
        } else if let Some(start) = self.starts.iter().find(|start| !start.sent) {
            Self::start_message(start.generation, start.viewport, start.interval, start.source.as_source())
        } else if let Some(generation) = self.opening.filter(|_| !self.open_sent) {
            Message::Open { generation }
        } else {
            return Ok(None);
        };
        Ok(Some(gallery_worker::encode(message, bytes).ok_or(Error::Invalid)?))
    }

    fn start_message(generation: u64, viewport: (u16, u16), interval: u32, source: gallery::Source<'_>) -> Message<'_> {
        match source {
            gallery::Source::SdFolder(folder) => {
                Message::StartSd { generation, width: viewport.0, height: viewport.1, interval, folder }
            }
            source => Message::StartHa { generation, width: viewport.0, height: viewport.1, interval, source },
        }
    }

    pub fn accepted(&mut self) {
        if !self.stops.is_empty() {
            self.stops.remove(0);
        } else if self.resume.take().is_some() {
            self.opening = None;
            self.open_sent = false;
        } else if let Some(start) = self.starts.iter_mut().find(|start| !start.sent) {
            start.sent = true;
        } else if self.opening.is_some() {
            self.open_sent = true;
        }
    }
}

impl<'a> Previews<'a> {
    #[cfg(test)]
    pub fn new(budget: usize) -> Self {
        Self::with_allocator(budget, PreviewAllocator(None))
    }

    pub fn with_app(budget: usize, app: &'a esp32os_app::App<'a>) -> Self {
        Self::with_allocator(budget, PreviewAllocator(Some(app)))
    }

    fn with_allocator(budget: usize, allocator: PreviewAllocator<'a>) -> Self {
        Self {
            entries: Vec::new(),
            budget,
            reserved: 0,
            allocator,
            global_error: None,
            tile_errors: [None; hati_core::grid::MAX_TILES],
        }
    }

    pub fn register(
        &mut self,
        owner: u32,
        tile: usize,
        generation: u64,
        viewport: (u16, u16),
        budget: usize,
    ) -> Result<(), Error> {
        if budget == 0
            || tile >= hati_core::grid::MAX_TILES
            || self
                .entries
                .iter()
                .any(|entry| entry.tile == tile || (entry.owner == owner && entry.generation == generation))
        {
            return Err(Error::Invalid);
        }
        let total = self.reserved.checked_add(budget).ok_or(Error::NoMemory)?;
        if total > self.budget {
            return Err(Error::NoMemory);
        }
        let receiver = Receiver::new(MemoryStage::with_allocator(budget, self.allocator), owner, generation, viewport)
            .ok_or(Error::Invalid)?;
        self.entries.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.entries.push(Entry {
            owner,
            tile,
            generation,
            budget,
            receiver,
            error: None,
            memory_error: false,
            rejected: None,
        });
        self.reserved = total;
        Ok(())
    }

    pub fn receive(&mut self, owner: u32, bytes: &[u8]) -> Result<bool, Error> {
        let request = gallery_frame::decode(bytes).ok_or(Error::Invalid)?;
        let frame = match request {
            Request::Begin(frame) | Request::Publish(frame) | Request::Cancel(frame) | Request::Write { frame, .. } => {
                frame
            }
        };
        let Some(entry) =
            self.entries.iter_mut().find(|entry| entry.owner == owner && entry.generation == frame.generation)
        else {
            return Ok(false);
        };
        if entry.rejected == Some(frame) {
            if matches!(request, Request::Publish(_) | Request::Cancel(_)) {
                entry.rejected = None;
            }
            return Ok(false);
        }
        match entry.receiver.receive(owner, bytes) {
            Err(gallery_frame::Error::Stage(error @ (MemoryError::NoMemory | MemoryError::Allocation(_))))
                if matches!(request, Request::Begin(_)) =>
            {
                entry.error = Some(match error {
                    MemoryError::NoMemory => -30,
                    MemoryError::Allocation(code) => code,
                    _ => unreachable!(),
                });
                entry.memory_error = true;
                entry.rejected = Some(frame);
                return Ok(true);
            }
            Err(error) => return Err(Error::Frame(error)),
            Ok(()) => {}
        }
        if matches!(request, Request::Publish(_)) {
            entry.error = None;
            entry.memory_error = false;
        }
        Ok(matches!(request, Request::Publish(_)))
    }

    pub fn fail(&mut self, owner: u32, generation: u64, error: i32) -> Result<bool, Error> {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.owner == owner && entry.generation == generation)
        else {
            return Ok(false);
        };
        if error >= 0 {
            return Err(Error::Invalid);
        }
        entry.receiver.discard_pending(owner).map_err(Error::Frame)?;
        entry.error = Some(error);
        entry.memory_error = false;
        Ok(true)
    }

    pub fn error(&self, tile: usize) -> Option<i32> {
        self.entries
            .iter()
            .find(|entry| entry.tile == tile)
            .and_then(|entry| entry.error)
            .or_else(|| self.tile_errors.get(tile).copied().flatten())
            .or(self.global_error)
    }

    pub fn unavailable_tiles(&mut self, grid: &Grid, kind: AppKind, error: i32) {
        for (index, tile) in grid.tiles().iter().enumerate() {
            if settings(kind, tile).is_ok() {
                self.tile_errors[index] = Some(error);
            }
        }
    }

    pub fn unavailable_owner(&mut self, owner: u32, error: i32) {
        for entry in self.entries.iter().filter(|entry| entry.owner == owner) {
            self.tile_errors[entry.tile] = Some(error);
        }
    }

    #[cfg(test)]
    pub fn unavailable(&mut self, error: i32) {
        self.global_error = Some(error);
    }

    pub fn image(&self, tile: usize) -> Option<&Image<PreviewBuffer<'a>>> {
        self.entries.iter().find(|entry| entry.tile == tile)?.receiver.stage().visible()
    }

    pub fn remove(&mut self, owner: u32) -> bool {
        let mut removed = false;
        self.entries.retain(|entry| {
            if entry.owner == owner {
                self.reserved -= entry.budget;
                removed = true;
                false
            } else {
                true
            }
        });
        removed
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.reserved = 0;
        self.global_error = None;
        self.tile_errors.fill(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hati_core::gallery_frame::Frame;

    #[test]
    fn gallery_preview_requests_the_full_tile_resolution() {
        let grid =
            Grid::from_json(br#"[{"type":22,"gallery_path":"photos","col":0,"row":0,"span_w":6,"span_h":5}]"#).unwrap();
        let rect = layout_tiles(&grid, 1280, 800)[0].rect;
        let mut previews = Previews::new(4 * 1280 * 800 + 4);
        let mut worker = Worker::new(7);
        worker.configure(&mut previews, &grid, 1280, 800).unwrap();
        worker.ready = true;
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = worker.next(&mut bytes).unwrap().unwrap();
        let Some(Message::StartSd { width, height, .. }) = gallery_worker::decode(&bytes[..size]) else {
            panic!("missing start")
        };
        assert_eq!((i32::from(width), i32::from(height)), (rect.width, rect.height));
    }

    #[test]
    fn media_artwork_uses_entity_picture_with_a_bounded_viewport() {
        let grid = Grid::from_json(br#"[
            {"type":15,"entity_id":"media_player.room","col":0,"row":0,"span_w":3,"span_h":3},
            {"type":15,"entity_id":"sensor.room","col":4,"row":0}
        ]"#).unwrap();
        let rect = layout_tiles(&grid, 1280, 800)[0].rect;
        let art = crate::media::artwork(rect).unwrap();
        let popup = crate::media::artwork(crate::media::Popup::layout((1280, 800))).unwrap();
        let mut previews = Previews::new(4 * 1280 * 800);
        let mut worker = Worker::new(7);
        worker.configure(&mut previews, &grid, 1280, 800).unwrap();
        worker.ready = true;
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = worker.next(&mut bytes).unwrap().unwrap();
        assert_eq!(gallery_worker::decode(&bytes[..size]), Some(Message::StartHa {
            generation: 1, width: art.width.min(popup.width) as u16, height: art.height.min(popup.height) as u16,
            interval: gallery::DEFAULT_INTERVAL_SECONDS, source: gallery::Source::ImageEntity("media_player.room"),
        }));
        worker.accepted();
        assert_eq!(worker.next(&mut bytes), Ok(None));
        assert!(previews.reserved <= 150 * 150 * 4);
        assert!(!has_tiles(AppKind::Gallery, &grid, 320, 460),
            "compact media tiles must not start an unused artwork worker");
    }

    #[test]
    fn rejected_preview_merge_keeps_the_running_camera_generation() {
        let grid = Grid::from_json(br#"[{"type":18,"entity_id":"camera.front","col":0,"row":0}]"#).unwrap();
        let mut previews = Previews::new(120_000);
        let mut worker = Worker::for_kind(8, AppKind::Camera);
        worker.configure_append(&mut previews, &grid, 1280, 800).unwrap();
        worker.ready = true;
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        assert!(worker.next(&mut bytes).unwrap().is_some());
        worker.accepted();
        let generation = worker.next_generation;
        let reserved = previews.reserved;
        assert_eq!(worker.configure_append(&mut previews, &grid, 1280, 800), Err(Error::NoMemory));
        assert_eq!(worker.next(&mut bytes), Ok(None));
        assert_eq!(worker.next_generation, generation);
        assert_eq!(previews.reserved, reserved);
        worker.open(0).unwrap();
    }

    #[test]
    fn camera_and_gallery_workers_keep_independent_tiles_owners_and_fullscreen_sources() {
        let grid = Grid::from_json(
            br#"[
            {"type":22,"gallery_path":"photos","col":0,"row":0},
            {"type":18,"camera_entity":"camera.front","col":1,"row":0},
            {"type":18,"entity_id":"camera.back","col":2,"row":0},
            {"type":18,"entity_id":"sensor.invalid","col":3,"row":0}
        ]"#,
        )
        .unwrap();
        let mut previews = Previews::new(4 * 1280 * 800);
        let mut gallery = Worker::for_kind(7, AppKind::Gallery);
        let mut camera = Worker::for_kind(8, AppKind::Camera);
        gallery.configure_append(&mut previews, &grid, 1280, 800).unwrap();
        camera.configure_append(&mut previews, &grid, 1280, 800).unwrap();
        assert_eq!(previews.entries.len(), 3);
        assert!(gallery.has_tile(0) && !gallery.has_tile(1));
        assert!(!camera.has_tile(0) && camera.has_tile(1) && camera.has_tile(2) && !camera.has_tile(3));
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        camera.ready = true;
        let size = camera.next(&mut bytes).unwrap().unwrap();
        assert!(matches!(
            gallery_worker::decode(&bytes[..size]),
            Some(Message::StartHa { interval: 2, source: gallery::Source::ImageEntity("camera.front"), .. })
        ));
        camera.accepted();
        camera.open(1).unwrap();
        camera.accepted();
        camera.accepted();
        let size = camera.fullscreen_start(1, 0, &mut bytes).unwrap();
        assert!(matches!(
            gallery_worker::decode(&bytes[..size]),
            Some(Message::FullscreenHa { interval: 2, source: gallery::Source::ImageEntity("camera.front"), .. })
        ));
        previews.unavailable_owner(8, -9);
        assert_eq!(previews.error(0), None);
        assert_eq!(previews.error(1), Some(-9));
        previews.remove(8);
        assert_eq!(previews.entries.len(), 1);
        assert_eq!(previews.entries[0].owner, 7);
    }

    fn send(previews: &mut Previews, owner: u32, request: Request<'_>) -> Result<bool, Error> {
        let mut bytes = [0; hati_core::document_wire::MAX_FRAME];
        let length = gallery_frame::encode(&request, &mut bytes).unwrap();
        previews.receive(owner, &bytes[..length])
    }

    #[test]
    fn isolates_publishers_and_reserves_memory_until_removed() {
        let mut previews = Previews::new(16);
        previews.register(7, 0, 3, (2, 2), 8).unwrap();
        previews.register(7, 1, 4, (2, 2), 8).unwrap();
        assert_eq!(previews.register(9, 2, 3, (2, 2), 1), Err(Error::NoMemory));
        assert_eq!(previews.register(7, 2, 3, (2, 2), 1), Err(Error::Invalid));
        let frame = Frame { generation: 3, sequence: 1, width: 2, height: 1 };
        assert_eq!(send(&mut previews, 7, Request::Begin(frame)), Ok(false));
        assert_eq!(send(&mut previews, 7, Request::Write { frame, offset: 0, data: &[1, 2, 3, 4] }), Ok(false));
        assert_eq!(send(&mut previews, 8, Request::Publish(frame)), Ok(false));
        let other = Frame { generation: 4, ..frame };
        assert_eq!(send(&mut previews, 7, Request::Begin(other)), Ok(false));
        assert_eq!(send(&mut previews, 7, Request::Write { frame: other, offset: 0, data: &[5, 6, 7, 8] }), Ok(false));
        assert_eq!(send(&mut previews, 7, Request::Publish(other)), Ok(true));
        assert_eq!(send(&mut previews, 7, Request::Publish(frame)), Ok(true));
        assert_eq!(&*previews.image(0).unwrap().pixels, &[1, 2, 3, 4]);
        assert_eq!(&*previews.image(1).unwrap().pixels, &[5, 6, 7, 8]);
        assert!(previews.remove(7));
        assert!(previews.image(0).is_none());
        assert!(previews.image(1).is_none());
        previews.register(9, 2, 4, (2, 2), 8).unwrap();
        assert_eq!(send(&mut previews, 9, Request::Begin(frame)), Ok(false));
        previews.clear();
        previews.register(10, 0, 5, (2, 2), 16).unwrap();
    }

    #[test]
    fn worker_configures_sd_entity_and_media_tiles_with_one_shared_pixel_budget() {
        let grid = Grid::from_json(
            br#"[
            {"type":22,"gallery_path":"photos","col":0,"row":0},
            {"type":22,"gallery_source":1,"entity_id":"camera.garden","col":1,"row":0},
            {"type":22,"gallery_source":2,"gallery_media_folder":"media-source://photos","col":2,"row":0}
        ]"#,
        )
        .unwrap();
        let mut previews = Previews::new(4 * 1280 * 800);
        let mut worker = Worker::new(7);
        worker.configure(&mut previews, &grid, 1280, 800).unwrap();
        worker.ready = true;
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        for _ in 0..3 {
            assert!(worker.next(&mut bytes).unwrap().is_some(), "every Gallery source needs a preview");
            worker.accepted();
        }
        assert_eq!(worker.next(&mut bytes), Ok(None));
        assert!(previews.reserved <= gallery_worker::MAX_PREVIEW_PIXELS * 4);
    }

    #[test]
    fn worker_sends_stops_before_new_generations_and_retries_busy_commands() {
        let grid = Grid::from_json(br#"[{"type":22,"gallery_path":"photos","col":0,"row":0}]"#).unwrap();
        let mut previews = Previews::new(256 * 1024);
        let mut worker = Worker::new(7);
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        worker.configure(&mut previews, &grid, 1280, 728).unwrap();
        assert_eq!(worker.next(&mut bytes), Ok(None));
        worker.ready = true;
        let len = worker.next(&mut bytes).unwrap().unwrap();
        let first = gallery_worker::decode(&bytes[..len]).unwrap();
        let Message::StartSd { generation, width, height, folder, .. } = first else { panic!("missing start") };
        assert_eq!(folder, "photos");
        assert!(usize::from(width) * usize::from(height) <= gallery_worker::MAX_PREVIEW_PIXELS);
        assert_eq!(worker.next(&mut bytes).unwrap(), Some(len));
        worker.accepted();
        worker.configure(&mut previews, &grid, 1280, 728).unwrap();
        let len = worker.next(&mut bytes).unwrap().unwrap();
        assert_eq!(gallery_worker::decode(&bytes[..len]), Some(Message::Stop { generation }));
        worker.accepted();
        let len = worker.next(&mut bytes).unwrap().unwrap();
        assert!(
            matches!(gallery_worker::decode(&bytes[..len]), Some(Message::StartSd { generation: next, .. }) if next > generation)
        );
    }

    #[test]
    fn failed_preview_discards_only_staging_and_recovers_on_a_new_frame() {
        let mut previews = Previews::new(8);
        previews.register(7, 0, 1, (2, 1), 8).unwrap();
        let first = Frame { generation: 1, sequence: 1, width: 2, height: 1 };
        send(&mut previews, 7, Request::Begin(first)).unwrap();
        send(&mut previews, 7, Request::Write { frame: first, offset: 0, data: &[1, 2, 3, 4] }).unwrap();
        send(&mut previews, 7, Request::Publish(first)).unwrap();
        let next = Frame { sequence: 2, ..first };
        send(&mut previews, 7, Request::Begin(next)).unwrap();
        assert_eq!(previews.fail(8, 1, -3), Ok(false));
        assert_eq!(previews.fail(7, 1, -3), Ok(true));
        assert_eq!(previews.error(0), Some(-3));
        assert_eq!(&*previews.image(0).unwrap().pixels, &[1, 2, 3, 4]);
        let retry = Frame { sequence: 3, ..first };
        send(&mut previews, 7, Request::Begin(retry)).unwrap();
        send(&mut previews, 7, Request::Write { frame: retry, offset: 0, data: &[5, 6, 7, 8] }).unwrap();
        send(&mut previews, 7, Request::Publish(retry)).unwrap();
        assert_eq!(previews.error(0), None);
        assert_eq!(&*previews.image(0).unwrap().pixels, &[5, 6, 7, 8]);
    }
}
