use super::{button_base, draw_tile, energy, fit_text, gallery_preview, replace_preview, tile_aux_entity, visual};
use alloc::string::String;
use esp32os_app::{App, Error, Result};
use hati_core::{
    gallery_frame::Frame,
    grid::{Grid, MAX_TILES},
    ha_entity_driver::EntityDriver,
    layout::{PositionedTile, TileRect, layout_tiles},
    tile::{TILE_CLOCK, TILE_ENERGY, TILE_MEDIA, TILE_SETTINGS, TILE_WEATHER, tile_entity},
};

#[derive(Clone, Copy, PartialEq)]
struct TileVersion {
    entity: Option<(u64, u64, u32)>,
    auxiliary: Option<(u64, u64, u32)>,
    hourly: Option<(u64, u64, u32)>,
    preview: Option<Frame>,
    preview_error: Option<i32>,
    energy: Option<energy::Display>,
    battery: Option<i32>,
    minute: Option<i64>,
}

fn tile_version(
    tile: PositionedTile<'_>,
    live: Option<&EntityDriver>,
    previews: Option<&dyn gallery_preview::PreviewAccess>,
    energy: Option<&energy::Energy>,
    battery: Option<i32>,
    minute: Option<i64>,
) -> TileVersion {
    let version = |entity: &str| {
        live.and_then(|live| live.get(entity).ok().flatten())
            .filter(|subscription| subscription.ready())
            .map(|subscription| subscription.state_version())
    };
    let kind = tile.data.get("type").and_then(serde_json::Value::as_i64);
    let auxiliary = tile_aux_entity(tile.data);
    TileVersion {
        entity: tile_entity(tile.data).and_then(&version),
        auxiliary: auxiliary.as_deref().and_then(&version),
        hourly: if kind == Some(TILE_WEATHER) { version("sensor.owm_onecall_hourly") } else { None },
        preview: previews.and_then(|previews| previews.image(tile.index)).map(|image| image.frame),
        preview_error: if matches!(kind, Some(hati_core::gallery::TILE_GALLERY | hati_core::tile::TILE_CAMERA | TILE_MEDIA)) {
            previews.and_then(|previews| previews.error(tile.index))
        } else {
            None
        },
        energy: if kind == Some(TILE_ENERGY) { energy.and_then(|energy| energy.get(tile.data)) } else { None },
        battery: if matches!(kind, Some(TILE_CLOCK | TILE_SETTINGS)) { battery } else { None },
        minute: if kind == Some(TILE_CLOCK) { minute } else { None },
    }
}

struct Timings {
    start: u64,
    blank_end: u64,
    prepare_us: Option<u64>,
    first_paint_us: Option<u64>,
    frame_us: u64,
    tile_us: u64,
    draws: u32,
    tiles: [Option<(i64, u64)>; MAX_TILES],
}

pub struct Renderer {
    versions: [Option<TileVersion>; MAX_TILES],
    size: (u32, u32),
    generation: Option<u32>,
    status: String,
    full: bool,
    partial: Option<bool>,
    dirty: [bool; MAX_TILES],
    progressive: bool,
    next_tile: usize,
    timings: Option<Timings>,
    lvgl_status_dirty: bool,
    lvgl_busy: bool,
    lvgl_staging: bool,
    lvgl_loading_needs_clear: bool,
    initial_panel_pending: bool,
    atomic_restore: bool,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            versions: [None; MAX_TILES],
            size: (0, 0),
            generation: None,
            status: String::new(),
            full: true,
            partial: None,
            dirty: [false; MAX_TILES],
            progressive: false,
            next_tile: 0,
            timings: None,
            lvgl_status_dirty: false,
            lvgl_busy: false,
            lvgl_staging: false,
            lvgl_loading_needs_clear: false,
            initial_panel_pending: false,
            atomic_restore: false,
        }
    }

    pub fn start_initial_panel(&mut self, size: (u32, u32)) {
        self.size = size;
        self.initial_panel_pending = true;
    }

    pub fn restore_cached_panel(&mut self, size: (u32, u32)) {
        self.size = size;
        self.invalidate();
        self.dirty = [true; MAX_TILES];
        self.versions = [None; MAX_TILES];
        self.initial_panel_pending = true;
        self.atomic_restore = true;
        self.lvgl_loading_needs_clear = false;
    }

    pub fn with_size(size: (u32, u32)) -> Self {
        let mut renderer = Self::new();
        renderer.size = size;
        renderer
    }

    pub fn initial_panel_pending(&self) -> bool {
        self.initial_panel_pending
    }

    pub fn tile_visible(&self, generation: u32, index: usize) -> bool {
        !self.full && !self.lvgl_staging && self.generation == Some(generation)
            && self.versions.get(index).is_some_and(Option::is_some)
    }

    pub fn invalidate(&mut self) {
        self.full = true;
        self.timings = None;
    }

    pub fn invalidate_tile(&mut self, index: usize) {
        if index < MAX_TILES {
            self.versions[index] = None;
            self.dirty[index] = true;
        }
    }

    pub fn has_pending(&self) -> bool {
        self.initial_panel_pending || self.lvgl_status_dirty || self.dirty.iter().any(|dirty| *dirty)
    }

    pub fn pending_wait_ms(&self) -> u32 {
        if self.lvgl_busy { 50 } else { 0 }
    }

    pub fn blank(&mut self, app: &App<'_>, width: u32, height: u32) -> Result<()> {
        self.full = true;
        self.progressive = true;
        self.next_tile = 0;
        self.dirty = [true; MAX_TILES];
        self.versions = [None; MAX_TILES];
        let clock = match app.clock() {
            Ok(clock) => Some(clock),
            Err(Error::UNSUPPORTED) => {
                app.log("HATi timing: monotonic clock unavailable; measurements disabled")?;
                None
            }
            Err(error) => return Err(error),
        };
        self.timings = clock.as_ref().map(|clock| Timings {
            start: clock.monotonic_ns(),
            blank_end: 0,
            prepare_us: None,
            first_paint_us: None,
            frame_us: 0,
            tile_us: 0,
            draws: 0,
            tiles: [None; MAX_TILES],
        });
        app.redraw(true)?;
        finish(app, app.rectangle(0, 0, width, height, visual::BACKGROUND))?;
        if let (Some(timings), Some(clock)) = (self.timings.as_mut(), clock.as_ref()) {
            timings.blank_end = clock.monotonic_ns();
        }
        Ok(())
    }

    pub fn blank_lvgl(
        &mut self,
        app: &App<'_>,
        transport: &mut hati_ipc::DocumentTransport<'_, super::PendingEvents<'_>>,
    ) -> Result<()> {
        self.invalidate();
        self.dirty = [true; MAX_TILES];
        self.versions = [None; MAX_TILES];
        self.initial_panel_pending = true;
        self.lvgl_loading_needs_clear = true;
        super::open_popup_scene(transport, app, "HATi Panel")?;
        let (peer, scene) = transport.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = super::draw_loading_contents(transport, &scene, self.size);
        transport.events_mut().popup_scene = Some((peer, scene));
        result
    }

    pub fn draw_lvgl(
        &mut self,
        app: &App<'_>,
        transport: &mut hati_ipc::DocumentTransport<'_, super::PendingEvents<'_>>,
        grid: Option<&Grid>,
        status: &str,
        generation: u32,
        live: Option<&EntityDriver>,
        fonts: &visual::Fonts<'_>,
        battery: Option<i32>,
        energy: Option<&energy::Energy>,
        minute: Option<i64>,
    ) -> Result<()> {
        if self.size == (0, 0) {
            self.size = app.fullscreen("HATi Panel")?;
        }
        super::open_popup_scene(transport, app, "HATi Panel")?;
        let (peer, scene) = transport.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = (|| {
            self.draw_scene(app, transport, &scene, grid, status, generation, live, fonts, battery, energy, minute)?;
            if self.initial_panel_pending
                && !transport.events().close
                && transport.events().ui.is_empty()
                && !self.lvgl_status_dirty
                && !self.dirty.iter().any(|dirty| *dirty)
            {
                if self.lvgl_staging {
                    match scene.present_frame(transport) {
                        Ok(()) => self.lvgl_staging = false,
                        Err(error) if error.cause == Error::BUSY => {
                            self.lvgl_busy = true;
                            return Ok(());
                        }
                        Err(error) => return Err(error.cause),
                    }
                }
                let atomic_restore = self.atomic_restore;
                self.initial_panel_pending = false;
                self.atomic_restore = false;
                if !atomic_restore {
                    transport.events_mut().ui.retain(|event| !matches!(
                        event.kind, esp32os_app::EVENT_POINTER | esp32os_app::EVENT_BUTTON
                    ));
                }
            }
            Ok(())
        })();
        if result.is_err() && self.lvgl_staging && !transport.events().close {
            if let Err(cleanup) = scene.abort_frame(transport) {
                transport.events_mut().popup_scene = Some((peer, scene));
                app.log(&alloc::format!("HATi Panel: folder frame abort failed ({})", cleanup.cause.0))?;
                return Err(cleanup.cause);
            }
            self.lvgl_staging = false;
        }
        transport.events_mut().popup_scene = Some((peer, scene));
        result
    }

    fn draw_scene(
        &mut self,
        app: &App<'_>,
        transport: &mut hati_ipc::DocumentTransport<'_, super::PendingEvents<'_>>,
        scene: &hati_ipc::LvglScene,
        grid: Option<&Grid>,
        status: &str,
        generation: u32,
        live: Option<&EntityDriver>,
        fonts: &visual::Fonts<'_>,
        battery: Option<i32>,
        energy: Option<&energy::Energy>,
        minute: Option<i64>,
    ) -> Result<()> {
        let full = self.full || self.generation != Some(generation);
        self.lvgl_busy = false;
        let (width, height) = self.size;
        if width < 160 || height <= 48 {
            return Err(Error::INVALID);
        }
        let tiles = grid.map(|grid| layout_tiles(grid, width as i32, height as i32)).unwrap_or_default();
        if full {
            if self.lvgl_staging {
                scene.abort_frame(transport).map_err(|error| error.cause)?;
                self.lvgl_staging = false;
            }
            if self.initial_panel_pending {
                if self.lvgl_loading_needs_clear {
                    match scene.clear_released(transport) {
                        Ok(()) => {}
                        Err(error) if error.cause == Error::BUSY => {
                            self.lvgl_busy = true;
                            self.dirty[0] = true;
                            return Ok(());
                        }
                        Err(error) => return Err(error.cause),
                    }
                    super::draw_loading_contents(transport, scene, self.size)?;
                    self.lvgl_loading_needs_clear = false;
                }
                scene.begin_frame(transport).map_err(|error| error.cause)?;
                self.lvgl_staging = true;
            } else {
                match scene.clear_released(transport) {
                    Ok(()) => {}
                    Err(error) if error.cause == Error::BUSY => {
                        self.lvgl_busy = true;
                        self.dirty[0] = true;
                        return Ok(());
                    }
                    Err(error) => return Err(error.cause),
                }
            }
            scene
                .rect(
                    transport,
                    0,
                    0,
                    u16::try_from(width).map_err(|_| Error::INVALID)?,
                    u16::try_from(height).map_err(|_| Error::INVALID)?,
                    0,
                    visual::BACKGROUND,
                )
                .map_err(|error| error.cause)?;
            self.versions = [None; MAX_TILES];
            self.dirty = [false; MAX_TILES];
            self.status.clear();
            self.lvgl_status_dirty = true;
            self.size = (width, height);
            self.generation = Some(generation);
            self.full = false;
        }
        let previews = &transport.events().previews;
        let mut versions = [None; MAX_TILES];
        for tile in &tiles {
            let next = tile_version(*tile, live, Some(previews), energy, battery, minute);
            self.dirty[tile.index] |= self.versions[tile.index] != Some(next);
            versions[tile.index] = Some(next);
        }
        for (index, version) in versions.iter().enumerate() {
            if version.is_none() {
                self.dirty[index] = false;
            }
        }
        let status = fit_text(status, width as i32 - 16);
        self.lvgl_status_dirty |= self.status != status;
        let base = button_base(generation)?;
        for tile in &tiles {
            if !self.dirty[tile.index] {
                continue;
            }
            let preview = PreviewSnapshot::copy(app, &transport.events().previews, tile.index)?;
            let rect = tile.rect;
            scene
                .begin_group(
                    transport,
                    u8::try_from(tile.index).map_err(|_| Error::INVALID)?,
                    i16::try_from(rect.x).map_err(|_| Error::INVALID)?,
                    i16::try_from(rect.y).map_err(|_| Error::INVALID)?,
                    u16::try_from(rect.width).map_err(|_| Error::INVALID)?,
                    u16::try_from(rect.height).map_err(|_| Error::INVALID)?,
                )
                .map_err(|error| error.cause)?;
            let result = {
                let surface = visual::LvglSurface::at(app, scene, transport, rect.x, rect.y);
                draw_tile(&surface, *tile, Some(base + tile.index as u32), live, fonts, battery, Some(&preview), energy)
                    .and_then(|()| surface.finish())
            }
            .and_then(|()| scene.present_group(transport).map_err(|error| error.cause));
            if let Err(error) = result {
                if error == Error::CANCELLED && transport.events().close {
                    return Ok(());
                }
                if let Err(cleanup) = scene.abort_group(transport) {
                    app.log(&alloc::format!(
                        "HATi Panel: tile group failed ({}), abort failed ({})",
                        error.0,
                        cleanup.cause.0
                    ))?;
                    return Err(cleanup.cause);
                }
                if error == Error::BUSY {
                    self.lvgl_busy = true;
                    return Ok(());
                }
                return Err(error);
            }
            self.versions[tile.index] = versions[tile.index];
            self.dirty[tile.index] = false;
            if self.initial_panel_pending && !self.atomic_restore || !transport.events().ui.is_empty() {
                return Ok(());
            }
        }
        if self.lvgl_status_dirty {
            let y = height as i32 - 24;
            scene
                .begin_group(
                    transport,
                    MAX_TILES as u8,
                    8,
                    i16::try_from(y).map_err(|_| Error::INVALID)?,
                    u16::try_from(width - 16).map_err(|_| Error::INVALID)?,
                    16,
                )
                .map_err(|error| error.cause)?;
            let result = if status.is_empty() {
                Ok(())
            } else {
                scene.label(transport, 0, 0, 0xE2B96E, &status).map_err(|error| error.cause)
            }
            .and_then(|()| scene.present_group(transport).map_err(|error| error.cause));
            if let Err(error) = result {
                if error == Error::CANCELLED && transport.events().close {
                    return Ok(());
                }
                if let Err(cleanup) = scene.abort_group(transport) {
                    app.log(&alloc::format!(
                        "HATi Panel: status group failed ({}), abort failed ({})",
                        error.0,
                        cleanup.cause.0
                    ))?;
                    return Err(cleanup.cause);
                }
                if error == Error::BUSY {
                    self.lvgl_busy = true;
                    return Ok(());
                }
                return Err(error);
            }
            self.status = status;
            self.lvgl_status_dirty = false;
        }
        Ok(())
    }
    pub fn draw(
        &mut self,
        app: &App<'_>,
        grid: Option<&Grid>,
        status: &str,
        generation: u32,
        live: Option<&EntityDriver>,
        fonts: &visual::Fonts<'_>,
        battery: Option<i32>,
        previews: Option<&dyn gallery_preview::PreviewAccess>,
        energy: Option<&energy::Energy>,
        minute: Option<i64>,
    ) -> Result<()> {
        let mut full = self.full || self.generation != Some(generation);
        let (width, height) = if full { app.fullscreen("HATi Panel")? } else { self.size };
        if width < 160 || height <= 48 {
            return Err(Error::INVALID);
        }
        let tiles = grid.map(|grid| layout_tiles(grid, width as i32, height as i32)).unwrap_or_default();
        let mut versions = [None; MAX_TILES];
        let mut dirty = self.dirty;
        for tile in &tiles {
            let next = tile_version(*tile, live, previews, energy, battery, minute);
            dirty[tile.index] |= full || self.versions[tile.index] != Some(next);
            versions[tile.index] = Some(next);
        }
        for index in 0..MAX_TILES {
            if versions[index].is_none() {
                dirty[index] = false;
            }
        }
        let status = fit_text(status, width as i32 - 16);
        let status_changed = self.status != status;
        let overlay = TileRect {
            x: 8,
            y: height as i32 - 24,
            width: (self.status.chars().count().max(status.chars().count()) * 8) as i32,
            height: 16,
        };
        if status_changed {
            for tile in &tiles {
                dirty[tile.index] |= intersects(tile.rect, overlay);
            }
        }
        self.dirty = dirty;
        if !full && !status_changed && !dirty.iter().any(|dirty| *dirty) {
            return Ok(());
        }
        let clock = if self.timings.is_some() { Some(app.clock()?) } else { None };
        let frame_start = clock.as_ref().map(|clock| clock.monotonic_ns());
        if let (Some(timings), Some(start)) = (self.timings.as_mut(), frame_start) {
            if timings.prepare_us.is_none() {
                timings.prepare_us = Some(elapsed_us(timings.blank_end, start)?);
            }
        }
        let base = button_base(generation)?;
        if !full {
            if self.partial == Some(false) {
                full = true;
            } else {
                match app.redraw_partial() {
                    Ok(()) => self.partial = Some(true),
                    Err(Error::UNSUPPORTED) => {
                        app.log("HATi Panel: partial redraw unavailable; using full redraws")?;
                        self.partial = Some(false);
                        full = true;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if full {
            app.redraw(true)?;
        }
        let progressive = self.progressive && self.partial != Some(false);
        let start = if full { 0 } else { self.next_tile };
        let selected = if progressive {
            (0..MAX_TILES).map(|offset| (start + offset) % MAX_TILES).find(|index| dirty[*index])
        } else {
            None
        };
        let painted: [bool; MAX_TILES] =
            core::array::from_fn(|index| (full || dirty[index]) && (!progressive || selected == Some(index)));
        let mut tile_us = [0; MAX_TILES];
        let overlay_touched = tiles.iter().any(|tile| painted[tile.index] && intersects(tile.rect, overlay));
        let paint: Result<()> = (|| {
            if full {
                app.rectangle(0, 0, width, height, visual::BACKGROUND)?;
            } else if status_changed && overlay.width > 0 {
                app.rectangle(overlay.x, overlay.y, overlay.width as u32, overlay.height as u32, visual::BACKGROUND)?;
            }
            for tile in &tiles {
                if painted[tile.index] {
                    let button = (full || self.versions[tile.index].is_none()).then_some(base + tile.index as u32);
                    let start = clock.as_ref().map(|clock| clock.monotonic_ns());
                    let preview_update = if !full && tile.data.get("type").and_then(serde_json::Value::as_i64) != Some(TILE_MEDIA)
                        && !(status_changed && intersects(tile.rect, overlay)) {
                        self.versions[tile.index].zip(versions[tile.index]).and_then(|(old, mut next)| {
                            let previous = old.preview?;
                            let current = next.preview?;
                            next.preview = old.preview;
                            (old == next && previous != current).then_some(previous)
                        })
                    } else {
                        None
                    };
                    if let Some((old, image)) = preview_update.zip(previews.and_then(|p| p.image(tile.index))) {
                        replace_preview(app, *tile, old, &image)?;
                    } else {
                        draw_tile(app, *tile, button, live, fonts, battery, previews, energy)?;
                    }
                    if let (Some(start), Some(clock)) = (start, clock.as_ref()) {
                        tile_us[tile.index] = elapsed_us(start, clock.monotonic_ns())?;
                    }
                }
            }
            if !status.is_empty() && (full || status_changed || overlay_touched) {
                app.text(8, height as i32 - 24, 0xE2B96E, &status)?;
            }
            Ok(())
        })();
        finish(app, paint)?;
        let frame_end = clock.as_ref().map(|clock| clock.monotonic_ns());
        if let (Some(timings), Some(start), Some(end)) = (self.timings.as_mut(), frame_start, frame_end) {
            timings.frame_us += elapsed_us(start, end)?;
            if timings.first_paint_us.is_none() && painted.iter().any(|painted| *painted) {
                timings.first_paint_us = Some(elapsed_us(timings.start, end)?);
            }
            for tile in &tiles {
                if painted[tile.index] {
                    timings.draws += 1;
                    timings.tile_us += tile_us[tile.index];
                    if self.versions[tile.index].is_none() {
                        timings.tiles[tile.index] = Some((
                            tile.data.get("type").and_then(serde_json::Value::as_i64).unwrap_or(0),
                            tile_us[tile.index],
                        ));
                    }
                }
            }
        }
        if full {
            self.versions = [None; MAX_TILES];
        }
        for tile in &tiles {
            if painted[tile.index] {
                self.versions[tile.index] = versions[tile.index];
                dirty[tile.index] = false;
            }
        }
        self.dirty = dirty;
        if let Some(index) = selected {
            self.next_tile = (index + 1) % MAX_TILES;
        }
        self.size = (width, height);
        self.generation = Some(generation);
        self.status = status;
        self.full = false;
        if tiles.iter().all(|tile| self.versions[tile.index].is_some())
            && let (Some(timings), Some(end)) = (self.timings.take(), frame_end)
        {
            app.log(&alloc::format!(
                "HATi timing: gen={generation} tiles={} draws={} blank_us={} prepare_us={:?} first_paint_us={:?} tile_us={} frame_us={} total_us={}",
                tiles.len(), timings.draws, elapsed_us(timings.start, timings.blank_end)?, timings.prepare_us,
                timings.first_paint_us, timings.tile_us, timings.frame_us, elapsed_us(timings.start, end)?,
            ))?;
            for (chunk, values) in timings.tiles.chunks(7).enumerate() {
                if values.iter().any(Option::is_some) {
                    app.log(&alloc::format!(
                        "HATi timing: tiles {}..{} (type, first_draw_us)={values:?}",
                        chunk * 7,
                        chunk * 7 + values.len()
                    ))?;
                }
            }
        }
        Ok(())
    }
}

pub(super) struct PreviewSnapshot<'a> {
    tile: usize,
    image: Option<hati_core::gallery_frame::Image<gallery_preview::PreviewBuffer<'a>>>,
    error: Option<i32>,
    memory_error: bool,
}

impl<'a> PreviewSnapshot<'a> {
    pub(super) fn copy(app: &'a App<'_>, previews: &dyn gallery_preview::PreviewAccess, tile: usize) -> Result<Self> {
        let image = if let Some(image) = previews.image(tile) {
            let length = image.pixels.len();
            let mut buffer = match app.image_buffer(length.checked_add(3).ok_or(Error::INVALID)? / 4) {
                Ok(buffer) => gallery_preview::PreviewBuffer::Image { buffer, length },
                Err(Error::UNSUPPORTED) => {
                    app.log("HATi Panel: preview snapshots use heap; image buffer unavailable")?;
                    let mut bytes = alloc::vec::Vec::new();
                    bytes.try_reserve_exact(length).map_err(|_| Error(-30))?;
                    bytes.resize(length, 0);
                    gallery_preview::PreviewBuffer::Heap(bytes)
                }
                Err(error) => return Err(error),
            };
            buffer.copy_from_slice(image.pixels);
            Some(hati_core::gallery_frame::Image { frame: image.frame, pixels: buffer })
        } else {
            None
        };
        Ok(Self { tile, image, error: previews.error(tile), memory_error: previews.memory_error(tile) })
    }
}

impl gallery_preview::PreviewAccess for PreviewSnapshot<'_> {
    fn image(&self, tile: usize) -> Option<hati_core::gallery_frame::Image<&[u8]>> {
        let image = (tile == self.tile).then_some(self.image.as_ref()).flatten()?;
        Some(hati_core::gallery_frame::Image { frame: image.frame, pixels: &image.pixels })
    }

    fn error(&self, tile: usize) -> Option<i32> {
        (tile == self.tile).then_some(self.error).flatten()
    }

    fn memory_error(&self, tile: usize) -> bool {
        tile == self.tile && self.memory_error
    }
}

fn elapsed_us(start: u64, end: u64) -> Result<u64> {
    end.checked_sub(start).map(|elapsed| elapsed / 1000).ok_or(Error::INVALID)
}

pub(super) fn finish(app: &App<'_>, paint: Result<()>) -> Result<()> {
    let end = app.redraw(false);
    if let Err(error) = paint {
        if let Err(end) = end {
            app.log(&alloc::format!("HATi Panel: redraw cleanup failed ({})", end.0))?;
        }
        return Err(error);
    }
    end
}

fn intersects(a: TileRect, b: TileRect) -> bool {
    b.width > 0
        && b.height > 0
        && a.x < b.x + b.width
        && b.x < a.x + a.width
        && a.y < b.y + b.height
        && b.y < a.y + a.height
}
