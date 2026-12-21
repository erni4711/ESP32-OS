use alloc::vec::Vec;
use hati_core::gallery_frame::{self, Image, MemoryError, MemoryStage, Receiver, Request};
use hati_core::{gallery, gallery_worker::{self, Message}, grid::Grid, layout::layout_tiles};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NoMemory,
    Frame(gallery_frame::Error<MemoryError>),
}

struct Entry {
    owner: u32,
    tile: usize,
    generation: u64,
    budget: usize,
    receiver: Receiver<MemoryStage>,
    error: Option<i32>,
}

pub struct Previews {
    entries: Vec<Entry>,
    budget: usize,
    reserved: usize,
    global_error: Option<i32>,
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
    pub fn new(pid: u32) -> Self {
        Self { pid, ready: false, watched: false, next_generation: 1, starts: Vec::new(), stops: Vec::new(),
            opening: None, open_sent: false, resume: None }
    }

    pub fn configure(&mut self, previews: &mut Previews, grid: &Grid, width: i32, height: i32) -> Result<(), Error> {
        let count = layout_tiles(grid, width, height).into_iter().filter(|tile| {
            gallery::settings(tile.data).is_ok()
        }).count();
        let mut starts = Vec::new();
        starts.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        let mut generation = self.next_generation;
        if count != 0 {
            let budget = gallery_worker::MAX_PREVIEW_PIXELS / count;
            if budget == 0 { return Err(Error::NoMemory); }
            for tile in layout_tiles(grid, width, height) {
                let Ok(gallery::Settings { source, interval_seconds }) =
                    gallery::settings(tile.data) else { continue };
                let w = u32::try_from(tile.rect.width).map_err(|_| Error::Invalid)?;
                let h = u32::try_from(tile.rect.height).map_err(|_| Error::Invalid)?;
                if w == 0 || h == 0 { return Err(Error::Invalid); }
                let mut divisor = 1u32;
                while u64::from(w.div_ceil(divisor)) * u64::from(h.div_ceil(divisor)) > budget as u64 {
                    divisor = divisor.checked_add(1).ok_or(Error::Invalid)?;
                }
                let viewport = (
                    u16::try_from(w.div_ceil(divisor)).map_err(|_| Error::Invalid)?,
                    u16::try_from(h.div_ceil(divisor)).map_err(|_| Error::Invalid)?,
                );
                let source = gallery::OwnedSource::new(source).map_err(|_| Error::NoMemory)?;
                let message = Self::start_message(generation, viewport, interval_seconds, source.as_source());
                if gallery_worker::encode(message, &mut [0; esp32os_app::IPC_MAX_PAYLOAD]).is_none() {
                    return Err(Error::Invalid);
                }
                starts.push(Start { tile: tile.index, generation, viewport, interval: interval_seconds, source, sent: false });
                generation = generation.checked_add(1).ok_or(Error::Invalid)?;
            }
        }
        let mut next_previews = Previews::new(previews.budget);
        for start in &starts {
            let budget = usize::from(start.viewport.0) * usize::from(start.viewport.1) * 4;
            next_previews.register(self.pid, start.tile, start.generation, start.viewport, budget)?;
        }
        self.stops.try_reserve(self.starts.iter().filter(|start| start.sent).count()).map_err(|_| Error::NoMemory)?;
        self.stops.extend(self.starts.iter().filter(|start| start.sent).map(|start| start.generation));
        *previews = next_previews;
        self.starts = starts;
        self.next_generation = generation;
        self.opening = None;
        self.open_sent = false;
        self.resume = None;
        Ok(())
    }

    pub fn open(&mut self, tile: usize) -> Result<(), Error> {
        if self.opening.is_some() || self.resume.is_some() { return Err(Error::Invalid); }
        let start = self.starts.iter().find(|start| start.tile == tile && start.sent).ok_or(Error::Invalid)?;
        self.opening = Some(start.generation);
        self.open_sent = false;
        Ok(())
    }

    pub fn opening(&self, generation: u64) -> bool {
        self.opening == Some(generation) && self.open_sent
    }

    pub fn fullscreen_start(&self, generation: u64, index: u32, bytes: &mut [u8]) -> Result<usize, Error> {
        if !self.opening(generation) { return Err(Error::Invalid); }
        let start = self.starts.iter().find(|start| start.generation == generation).ok_or(Error::Invalid)?;
        let message = match start.source.as_source() {
            gallery::Source::SdFolder(folder) => Message::FullscreenStart { generation, index, interval: start.interval, folder },
            source => Message::FullscreenHa { generation, index, interval: start.interval, source },
        };
        gallery_worker::encode(message, bytes).ok_or(Error::Invalid)
    }

    pub fn resume(&mut self, generation: u64, index: u32) -> Result<(), Error> {
        if !self.opening(generation) { return Err(Error::Invalid); }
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
        if !self.ready { return Ok(None); }
        let message = if let Some(&generation) = self.stops.first() {
            Message::Stop { generation }
        } else if let Some((generation, index)) = self.resume {
            Message::Resume { generation, index }
        } else if let Some(start) = self.starts.iter().find(|start| !start.sent) {
            Self::start_message(start.generation, start.viewport, start.interval, start.source.as_source())
        } else if let Some(generation) = self.opening.filter(|_| !self.open_sent) {
            Message::Open { generation }
        } else { return Ok(None); };
        Ok(Some(gallery_worker::encode(message, bytes).ok_or(Error::Invalid)?))
    }

    fn start_message(generation: u64, viewport: (u16, u16), interval: u32, source: gallery::Source<'_>) -> Message<'_> {
        match source {
            gallery::Source::SdFolder(folder) => Message::StartSd { generation, width: viewport.0, height: viewport.1, interval, folder },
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

impl Previews {
    pub fn new(budget: usize) -> Self {
        Self { entries: Vec::new(), budget, reserved: 0, global_error: None }
    }

    pub fn register(
        &mut self, owner: u32, tile: usize, generation: u64, viewport: (u16, u16), budget: usize,
    ) -> Result<(), Error> {
        if budget == 0 || tile >= hati_core::grid::MAX_TILES
            || self.entries.iter().any(|entry| entry.tile == tile || (entry.owner == owner && entry.generation == generation))
        {
            return Err(Error::Invalid);
        }
        let total = self.reserved.checked_add(budget).ok_or(Error::NoMemory)?;
        if total > self.budget { return Err(Error::NoMemory); }
        let receiver = Receiver::new(MemoryStage::new(budget), owner, generation, viewport).ok_or(Error::Invalid)?;
        self.entries.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.entries.push(Entry { owner, tile, generation, budget, receiver, error: None });
        self.reserved = total;
        Ok(())
    }

    pub fn receive(&mut self, owner: u32, bytes: &[u8]) -> Result<bool, Error> {
        let request = gallery_frame::decode(bytes).ok_or(Error::Invalid)?;
        let frame = match request {
            Request::Begin(frame) | Request::Publish(frame) | Request::Cancel(frame) | Request::Write { frame, .. } => frame,
        };
        let Some(entry) = self.entries.iter_mut()
            .find(|entry| entry.owner == owner && entry.generation == frame.generation) else {
            return Ok(false);
        };
        entry.receiver.receive(owner, bytes).map_err(Error::Frame)?;
        if matches!(request, Request::Publish(_)) { entry.error = None; }
        Ok(matches!(request, Request::Publish(_)))
    }

    pub fn fail(&mut self, owner: u32, generation: u64, error: i32) -> Result<bool, Error> {
        let Some(entry) = self.entries.iter_mut()
            .find(|entry| entry.owner == owner && entry.generation == generation) else { return Ok(false); };
        if error >= 0 { return Err(Error::Invalid); }
        entry.receiver.discard_pending(owner).map_err(Error::Frame)?;
        entry.error = Some(error);
        Ok(true)
    }

    pub fn error(&self, tile: usize) -> Option<i32> {
        self.entries.iter().find(|entry| entry.tile == tile).and_then(|entry| entry.error).or(self.global_error)
    }

    pub fn unavailable(&mut self, error: i32) {
        self.global_error = Some(error);
    }

    pub fn image(&self, tile: usize) -> Option<&Image> {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hati_core::gallery_frame::Frame;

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
        assert_eq!(previews.image(0).unwrap().pixels, [1, 2, 3, 4]);
        assert_eq!(previews.image(1).unwrap().pixels, [5, 6, 7, 8]);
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
        let grid = Grid::from_json(br#"[
            {"type":22,"gallery_path":"photos","col":0,"row":0},
            {"type":22,"gallery_source":1,"entity_id":"camera.garden","col":1,"row":0},
            {"type":22,"gallery_source":2,"gallery_media_folder":"media-source://photos","col":2,"row":0}
        ]"#).unwrap();
        let mut previews = Previews::new(256 * 1024);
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
        assert!(matches!(gallery_worker::decode(&bytes[..len]), Some(Message::StartSd { generation: next, .. }) if next > generation));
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
        assert_eq!(previews.image(0).unwrap().pixels, [1, 2, 3, 4]);
        let retry = Frame { sequence: 3, ..first };
        send(&mut previews, 7, Request::Begin(retry)).unwrap();
        send(&mut previews, 7, Request::Write { frame: retry, offset: 0, data: &[5, 6, 7, 8] }).unwrap();
        send(&mut previews, 7, Request::Publish(retry)).unwrap();
        assert_eq!(previews.error(0), None);
        assert_eq!(previews.image(0).unwrap().pixels, [5, 6, 7, 8]);
    }
}
