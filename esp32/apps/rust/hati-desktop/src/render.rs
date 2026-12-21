use alloc::string::String;
use esp32os_app::{App, Error, Result};
use hati_core::{
    gallery_frame::Frame,
    grid::{Grid, MAX_TILES},
    ha_entity_driver::EntityDriver,
    layout::{layout_tiles, TileRect},
    tile::{tile_entity, TILE_CLOCK, TILE_ENERGY, TILE_SETTINGS, TILE_WEATHER},
};
use super::{button_base, draw_tile, energy, fit_text, gallery_preview, tile_aux_entity, visual};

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
}

impl Renderer {
    pub fn new() -> Self {
        Self { versions: [None; MAX_TILES], size: (0, 0), generation: None,
            status: String::new(), full: true, partial: None,
            dirty: [false; MAX_TILES], progressive: false, next_tile: 0, timings: None }
    }

    pub fn invalidate(&mut self) {
        self.full = true;
        self.timings = None;
    }

    pub fn has_pending(&self) -> bool {
        self.dirty.iter().any(|dirty| *dirty)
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
            start: clock.monotonic_ns(), blank_end: 0, prepare_us: None, first_paint_us: None,
            frame_us: 0, tile_us: 0, draws: 0, tiles: [None; MAX_TILES],
        });
        app.redraw(true)?;
        finish(app, app.rectangle(0, 0, width, height, visual::BACKGROUND))?;
        if let (Some(timings), Some(clock)) = (self.timings.as_mut(), clock.as_ref()) {
            timings.blank_end = clock.monotonic_ns();
        }
        Ok(())
    }

    pub fn draw(
        &mut self, app: &App<'_>, grid: Option<&Grid>, status: &str, generation: u32,
        live: Option<&EntityDriver>, fonts: &visual::Fonts<'_>, battery: Option<i32>,
        previews: Option<&gallery_preview::Previews>, energy: Option<&energy::Energy>, minute: Option<i64>,
    ) -> Result<()> {
        let mut full = self.full || self.generation != Some(generation);
        let (width, height) = if full { app.fullscreen("HATi Desktop preview")? } else { self.size };
        if width < 160 || height <= 48 { return Err(Error::INVALID); }
        let tiles = grid.map(|grid| layout_tiles(grid, width as i32, height as i32)).unwrap_or_default();
        let mut versions = [None; MAX_TILES];
        let mut dirty = self.dirty;
        let version = |entity: &str| live.and_then(|live| live.get(entity).ok().flatten())
            .filter(|subscription| subscription.ready())
            .map(|subscription| subscription.state_version());
        for tile in &tiles {
            let kind = tile.data.get("type").and_then(serde_json::Value::as_i64);
            let auxiliary = tile_aux_entity(tile.data);
            let next = TileVersion {
                entity: tile_entity(tile.data).and_then(&version),
                auxiliary: auxiliary.as_deref().and_then(&version),
                hourly: if kind == Some(TILE_WEATHER) { version("sensor.owm_onecall_hourly") } else { None },
                preview: previews.and_then(|previews| previews.image(tile.index)).map(|image| image.frame),
                preview_error: if matches!(kind, Some(hati_core::gallery::TILE_GALLERY | hati_core::tile::TILE_CAMERA)) {
                    previews.and_then(|previews| previews.error(tile.index))
                } else { None },
                energy: if kind == Some(TILE_ENERGY) { energy.and_then(|energy| energy.get(tile.data)) } else { None },
                battery: if matches!(kind, Some(TILE_CLOCK | TILE_SETTINGS)) { battery } else { None },
                minute: if kind == Some(TILE_CLOCK) { minute } else { None },
            };
            dirty[tile.index] |= full || self.versions[tile.index] != Some(next);
            versions[tile.index] = Some(next);
        }
        for index in 0..MAX_TILES {
            if versions[index].is_none() { dirty[index] = false; }
        }
        let status = fit_text(status, width as i32 - 16);
        let status_changed = self.status != status;
        let overlay = TileRect { x: 8, y: height as i32 - 24,
            width: (self.status.chars().count().max(status.chars().count()) * 8) as i32, height: 16 };
        if status_changed {
            for tile in &tiles {
                dirty[tile.index] |= intersects(tile.rect, overlay);
            }
        }
        self.dirty = dirty;
        if !full && !status_changed && !dirty.iter().any(|dirty| *dirty) { return Ok(()); }
        let clock = if self.timings.is_some() { Some(app.clock()?) } else { None };
        let frame_start = clock.as_ref().map(|clock| clock.monotonic_ns());
        if let (Some(timings), Some(start)) = (self.timings.as_mut(), frame_start) {
            if timings.prepare_us.is_none() { timings.prepare_us = Some(elapsed_us(timings.blank_end, start)?); }
        }
        let base = button_base(generation)?;
        if !full {
            if self.partial == Some(false) {
                full = true;
            } else {
                match app.redraw_partial() {
                    Ok(()) => self.partial = Some(true),
                    Err(Error::UNSUPPORTED) => {
                        app.log("HATi Desktop: partial redraw unavailable; using full redraws")?;
                        self.partial = Some(false);
                        full = true;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if full { app.redraw(true)?; }
        let progressive = self.progressive && self.partial != Some(false);
        let start = if full { 0 } else { self.next_tile };
        let selected = if progressive {
            (0..MAX_TILES).map(|offset| (start + offset) % MAX_TILES).find(|index| dirty[*index])
        } else { None };
        let painted: [bool; MAX_TILES] = core::array::from_fn(|index|
            (full || dirty[index]) && (!progressive || selected == Some(index)));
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
                    draw_tile(app, *tile, button, live, fonts, battery, previews, energy)?;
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
                            tile.data.get("type").and_then(serde_json::Value::as_i64).unwrap_or(0), tile_us[tile.index],
                        ));
                    }
                }
            }
        }
        if full { self.versions = [None; MAX_TILES]; }
        for tile in &tiles {
            if painted[tile.index] {
                self.versions[tile.index] = versions[tile.index];
                dirty[tile.index] = false;
            }
        }
        self.dirty = dirty;
        if let Some(index) = selected { self.next_tile = (index + 1) % MAX_TILES; }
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
                    app.log(&alloc::format!("HATi timing: tiles {}..{} (type, first_draw_us)={values:?}", chunk * 7, chunk * 7 + values.len()))?;
                }
            }
        }
        Ok(())
    }
}

fn elapsed_us(start: u64, end: u64) -> Result<u64> {
    end.checked_sub(start).map(|elapsed| elapsed / 1000).ok_or(Error::INVALID)
}

fn finish(app: &App<'_>, paint: Result<()>) -> Result<()> {
    let end = app.redraw(false);
    if let Err(error) = paint {
        if let Err(end) = end { app.log(&alloc::format!("HATi Desktop: redraw cleanup failed ({})", end.0))?; }
        return Err(error);
    }
    end
}

fn intersects(a: TileRect, b: TileRect) -> bool {
    b.width > 0 && b.height > 0 && a.x < b.x + b.width && b.x < a.x + a.width
        && a.y < b.y + b.height && b.y < a.y + a.height
}
