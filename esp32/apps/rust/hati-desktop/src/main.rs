#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

extern crate alloc;
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use esp32os_app::{
    App, BUTTON_CLOSE, DeviceProperty, EVENT_BUTTON, EVENT_IPC_READY, EVENT_POINTER, EVENT_REDRAW, EVENT_TIMEOUT, Error, Event,
    Ipc, IpcMessage, ProcessState, Result, WAIT_FOREVER,
};
use hati_core::layout::layout_tiles;
use hati_core::{
    desktop_lease::Client as LeaseClient,
    document_client::{Client, Transport},
    document_service::Document,
    folders::FolderList,
    gallery,
    gallery_worker::{self, AppKind, Message as GalleryMessage},
    grid::{Grid, MAX_TILES},
    ha::{Command, EntityState, LightCommand},
    ha_commands,
    ha_entity_driver::{EntityDriver, Error as EntityDriverError},
    ha_entity_set::QueueError,
    ha_events::{self, Connection},
    ha_subscriptions::ClientError as SubscriptionClientError,
    layout::{PositionedTile, TileRect},
    tile::{
        TILE_CAMERA, TILE_CLIMATE, TILE_CLOCK, TILE_DART, TILE_ENERGY, TILE_MEDIA, TILE_SCENE, TILE_SETTINGS, TILE_SWITCH,
        TILE_WEATHER, TILE_WLED, navigation_target, tile_entity, visible_entities, wled_preset_entity,
    },
};
use hati_ipc::{DocumentTransport, Events, LvglScene};

#[cfg(not(test))]
#[global_allocator]
static ALLOCATOR: esp32os_app::AppAllocator = esp32os_app::AppAllocator::new();

esp32os_app::entry!(run);

mod datetime;
mod climate;
mod energy;
mod energy_popup;
mod gallery_preview;
mod media;
mod render;
mod settings;
mod wled;
#[cfg(test)]
mod tests;
mod visual;

const CLOSE_BUTTON: u32 = 2;
const TILE_BUTTON_BASE: u32 = 0x100;
const STATUS_DURATION_NS: u64 = 10_000_000_000;

struct StatusOverlay<'a> {
    text: &'a str,
    deadline: Option<u64>,
    remaining_ms: u32,
    visible: bool,
}

impl<'a> StatusOverlay<'a> {
    fn new(text: &'a str, now: Option<u64>) -> Self {
        Self {
            text,
            deadline: now.map(|now| now.saturating_add(STATUS_DURATION_NS)),
            remaining_ms: 10_000,
            visible: true,
        }
    }

    fn set(&mut self, text: &'a str, now: Option<u64>) -> bool {
        if self.text == text {
            return false;
        }
        *self = Self::new(text, now);
        true
    }

    fn advance(&mut self, now: Option<u64>, elapsed_ms: u32) -> bool {
        if !self.visible {
            return false;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(elapsed_ms);
        if self.deadline.zip(now).is_some_and(|(deadline, now)| now >= deadline)
            || (self.deadline.is_none() && self.remaining_ms == 0)
        {
            self.visible = false;
            return true;
        }
        false
    }

    fn text(&self) -> &str {
        if self.visible { self.text } else { "" }
    }
}

fn close_event(event: Event) -> bool {
    event.kind == EVENT_BUTTON && matches!(event.value, BUTTON_CLOSE | CLOSE_BUTTON)
}

struct PendingEvents<'a> {
    close: bool,
    ui: VecDeque<Event>,
    service_peer: u32,
    lvgl_peer: Option<u32>,
    popup_scene: Option<(u32, LvglScene)>,
    live_changed: bool,
    wake_enabled: bool,
    previews: gallery_preview::Previews<'a>,
    preview_changed: bool,
    worker: Option<gallery_preview::Worker>,
    camera_worker: Option<gallery_preview::Worker>,
    gallery_notice: Option<(u32, AppKind, u64, i32, bool)>,
    worker_exited: Option<u32>,
    selection: Option<(u32, u64, u32)>,
    fullscreen: Option<Fullscreen>,
}

struct Fullscreen {
    pid: u32,
    worker_pid: u32,
    generation: u64,
    index: u32,
    ready: bool,
    watched: bool,
    started: bool,
    acknowledge: bool,
    exited: bool,
    failed: bool,
    status_error: bool,
}

impl PendingEvents<'_> {
    fn configure_worker(&mut self, app: &App<'_>, kind: AppKind, grid: &Grid, width: i32, height: i32) -> Result<()> {
        let has_tiles = gallery_preview::has_tiles(kind, grid, width, height);
        let slot = match kind {
            AppKind::Gallery => &mut self.worker,
            AppKind::Camera => &mut self.camera_worker,
        };
        if slot.is_none() && has_tiles {
            match app.process().and_then(|process| process.launch(kind.path(), "--preview-worker")) {
                Ok(pid) => *slot = Some(gallery_preview::Worker::for_kind(pid, kind)),
                Err(error) => {
                    app.log(&format!("HATi Panel: {} worker launch failed ({})", kind.title(), error.0))?;
                    self.previews.unavailable_tiles(grid, kind, error.0);
                    return Ok(());
                }
            }
        }
        if let Some(worker) = slot.as_mut()
            && let Err(error) = worker.configure_append(&mut self.previews, grid, width, height)
        {
            app.log(&format!("HATi Panel: {} configuration failed: {error:?}", kind.title()))?;
            self.previews.unavailable_tiles(
                grid,
                kind,
                match error {
                    gallery_preview::Error::NoMemory => -30,
                    _ => Error::INVALID.0,
                },
            );
        }
        Ok(())
    }

    fn worker_for(&self, pid: u32) -> Option<&gallery_preview::Worker> {
        match self.worker.as_ref() {
            Some(worker) if worker.pid == pid => Some(worker),
            _ => self.camera_worker.as_ref().filter(|worker| worker.pid == pid),
        }
    }

    fn worker_for_mut(&mut self, pid: u32) -> Option<&mut gallery_preview::Worker> {
        match self.worker.as_mut() {
            Some(worker) if worker.pid == pid => Some(worker),
            _ => self.camera_worker.as_mut().filter(|worker| worker.pid == pid),
        }
    }
}

impl Events for PendingEvents<'_> {
    fn ui(&mut self, event: Event) -> Result<()> {
        if close_event(event) {
            self.close = true;
            return Err(Error::CANCELLED);
        }
        if event.kind == EVENT_IPC_READY {
            return Ok(());
        }
        if event.kind == EVENT_REDRAW && self.ui.iter().any(|queued| queued.kind == EVENT_REDRAW) {
            return Ok(());
        }
        if event.kind == EVENT_POINTER && event.value == hati_ipc::PointerPhase::Move as u32
            && let Some(last) = self.ui.back_mut()
            && last.kind == event.kind && last.value == event.value
        {
            *last = event;
            return Ok(());
        }
        if self.ui.len() == 32 {
            return Err(Error::BUSY);
        }
        self.ui.try_reserve(1).map_err(|_| Error(-30))?;
        self.ui.push_back(event);
        Ok(())
    }

    fn ipc(&mut self, message: IpcMessage, data: &[u8]) -> Result<()> {
        if let Some(peer) = self.lvgl_peer && message.peer == peer {
            if let Some(event) = hati_ipc::lvgl_event(peer, message, data)? {
                self.ui(event)?;
            }
            return Ok(());
        }
        match message.kind {
            esp32os_app::IPC_EVENT => {
                if message.peer == self.service_peer && data == ha_events::NOTIFY {
                    self.live_changed = true;
                    return Ok(());
                }
                if self.worker_for(message.peer).is_none()
                    && !self.fullscreen.as_ref().is_some_and(|full| full.pid == message.peer)
                {
                    return Ok(());
                }
                if let Some(message_body) = gallery_worker::decode(data) {
                    if let Some(worker) = self
                        .worker
                        .iter_mut()
                        .chain(self.camera_worker.iter_mut())
                        .find(|worker| worker.pid == message.peer)
                    {
                        match message_body {
                            GalleryMessage::Ready => worker.ready = true,
                            GalleryMessage::Failure { generation, error }
                            | GalleryMessage::OpenFailure { generation, error } => {
                                let open = matches!(message_body, GalleryMessage::OpenFailure { .. });
                                if open {
                                    worker.open_failed(generation);
                                }
                                if self.previews.fail(message.peer, generation, error).map_err(|_| Error::INVALID)? {
                                    self.gallery_notice = Some((message.peer, worker.kind, generation, error, open));
                                    self.preview_changed = true;
                                }
                            }
                            GalleryMessage::Selection { generation, index }
                                if worker.opening(generation) && self.fullscreen.is_none() =>
                            {
                                self.selection = Some((message.peer, generation, index));
                            }
                            GalleryMessage::Selection { .. } => {}
                            _ => return Err(Error::INVALID),
                        }
                    } else if let Some(fullscreen) = self.fullscreen.as_mut().filter(|full| full.pid == message.peer) {
                        match message_body {
                            GalleryMessage::Ready => fullscreen.ready = true,
                            GalleryMessage::Selection { generation, index }
                                if fullscreen.started && generation == fullscreen.generation =>
                            {
                                fullscreen.index = index;
                                fullscreen.acknowledge = true;
                            }
                            GalleryMessage::Selection { .. } => {}
                            _ => return Err(Error::INVALID),
                        }
                    }
                    return Ok(());
                }
                self.preview_changed |= self.previews.receive(message.peer, data).map_err(|_| Error::INVALID)?;
                Ok(())
            }
            esp32os_app::IPC_PEER_EXIT => {
                self.previews.unavailable_owner(message.peer, Error::IO.0);
                self.preview_changed |= self.previews.remove(message.peer);
                if self.worker.as_ref().is_some_and(|worker| worker.pid == message.peer) {
                    self.worker = None;
                    self.worker_exited = Some(message.peer);
                    self.preview_changed = true;
                }
                if self.camera_worker.as_ref().is_some_and(|worker| worker.pid == message.peer) {
                    self.camera_worker = None;
                    self.worker_exited = Some(message.peer);
                    self.preview_changed = true;
                }
                if let Some(fullscreen) = self.fullscreen.as_mut().filter(|full| full.pid == message.peer) {
                    fullscreen.exited = true;
                }
                Ok(())
            }
            _ => Err(Error::INVALID),
        }
    }
}

trait DesktopTransport: Transport {
    fn restore_cached_panel(&mut self, renderer: &mut render::Renderer, _: (u32, u32)) {
        renderer.invalidate();
    }
    fn draw_media(
        &mut self, app: &App<'_>, popup: &mut media::Popup, size: (u32, u32), fonts: &visual::Fonts<'_>,
        state: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        popup.draw(app, fonts, size, state, base, self.previews())
    }
    fn draw_climate(
        &mut self, app: &App<'_>, popup: &mut climate::Popup, size: (u32, u32), fonts: &visual::Fonts<'_>,
        state: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        popup.draw(app, fonts, size, state, base)
    }
    fn draw_wled(
        &mut self, app: &App<'_>, popup: &mut wled::Popup, size: (u32, u32), fonts: &visual::Fonts<'_>,
        light: Option<&EntityState>, preset: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        if !popup.needs_draw(size, base, light, preset) { return Ok(()); }
        popup.draw(app, fonts, size, base, light, preset)?;
        popup.mark_drawn(size, base, light, preset);
        Ok(())
    }
    fn preview_climate(&mut self, app: &App<'_>, _: u8, layout: climate::Layout, value: f64, _: i16) -> Result<()> {
        let (x, y) = layout.target();
        app.rectangle(x, y, (layout.rect.width - 16) as u32, 20, visual::BACKGROUND)?;
        app.text(x, y, 0xA7B2BD, &climate::preview_text(value))
    }
    fn preview_media(&mut self, _: &App<'_>, _: u8, _: TileRect, _: u8) -> Result<()> {
        Err(Error::UNSUPPORTED)
    }
    fn draw_panel(
        &mut self, renderer: &mut render::Renderer, app: &App<'_>, grid: Option<&Grid>, status: &str,
        generation: u32, live: Option<&EntityDriver>, fonts: &visual::Fonts<'_>, battery: Option<i32>,
        energy: Option<&energy::Energy>, minute: Option<i64>,
    ) -> Result<()> {
        renderer.draw(app, grid, status, generation, live, fonts, battery, self.previews(), energy, minute)
    }
    fn blank_panel(&mut self, renderer: &mut render::Renderer, app: &App<'_>, width: u32, height: u32) -> Result<()> {
        renderer.blank(app, width, height)
    }
    fn draw_settings(&mut self, app: &App<'_>, popup: &mut settings::Popup, _: (u32, u32), status: &str, base: u32) -> Result<()> {
        popup.draw(app, status, base)
    }
    fn draw_energy(&mut self, app: &App<'_>, popup: &energy_popup::Popup, _: (u32, u32), fonts: &visual::Fonts<'_>, base: u32) -> Result<()> {
        popup.draw(app, fonts, base)
    }
    fn close_popup_scene(&mut self, _: &App<'_>) -> Result<()> {
        Ok(())
    }
    fn next_ui_event(&mut self, app: &App<'_>, timeout: u32) -> Result<Event> {
        app.event(timeout)
    }
    fn has_pending_ui(&self) -> bool {
        false
    }
    fn event_driven_live(&self) -> bool {
        false
    }
    fn take_live_notification(&mut self) -> bool {
        false
    }
    fn configure_previews(&mut self, _: &App<'_>, _: &Grid, _: i32, _: i32) -> Result<()> {
        Ok(())
    }
    fn poll_previews(&mut self, _: &App<'_>) -> Result<bool> {
        Ok(false)
    }
    fn previews(&self) -> Option<&dyn gallery_preview::PreviewAccess> {
        None
    }
    fn open_preview(&mut self, _: usize) -> Result<()> {
        Ok(())
    }
    fn fullscreen_active(&self) -> bool {
        false
    }
}

fn open_popup_scene(transport: &mut DocumentTransport<'_, PendingEvents<'_>>, app: &App<'_>, title: &str) -> Result<()> {
    if transport.events().popup_scene.is_some() {
        return Ok(());
    }
    let peer = transport.watch_lvgl_service()?;
    transport.events_mut().lvgl_peer = Some(peer);
    let opened = LvglScene::open(transport, peer, title).and_then(|scene| {
        if let Err(error) = scene.pointer_events(transport, true) {
            if let Err(cleanup) = scene.close(transport) {
                app.log(&format!("HATi Panel: pointer subscription failed ({}), cleanup failed ({})",
                    error.cause.0, cleanup.cause.0))
                    .map_err(|cause| hati_ipc::ExchangeError { cause, cancellation: Some(cleanup.cause) })?;
                return Err(cleanup);
            }
            return Err(error);
        }
        Ok(scene)
    });
    match opened {
        Ok(scene) => {
            transport.events_mut().popup_scene = Some((peer, scene));
            Ok(())
        }
        Err(error) => {
            transport.events_mut().lvgl_peer = None;
            if let Err(cleanup) = transport.unwatch_lvgl_service(peer) {
                app.log(&format!("HATi Panel: {title} scene open failed ({}), unwatch failed ({})", error.cause.0, cleanup.0))?;
                return Err(cleanup);
            }
            Err(error.cause)
        }
    }
}

fn render_popup_frame(
    app: &App<'_>,
    transport: &mut DocumentTransport<'_, PendingEvents<'_>>,
    scene: &LvglScene,
    draw: impl FnOnce(&mut DocumentTransport<'_, PendingEvents<'_>>, &LvglScene) -> Result<()>,
) -> Result<()> {
    scene.begin_frame(transport).map_err(|error| {
        let cause = error.cause;
        let _ = app.log(&format!(
            "HATi Panel: popup frame begin failed ({}: {})",
            cause.0,
            cause.description(),
        ));
        cause
    })?;
    let result = draw(transport, scene).map_err(|error| {
        let _ = app.log(&format!(
            "HATi Panel: popup frame draw failed ({}: {})",
            error.0,
            error.description(),
        ));
        error
    }).and_then(|()| scene.present_frame(transport).map_err(|error| {
        let cause = error.cause;
        let _ = app.log(&format!(
            "HATi Panel: popup frame present failed ({}: {})",
            cause.0,
            cause.description(),
        ));
        cause
    }));
    if let Err(error) = result {
        if error == Error::CANCELLED && transport.events().close {
            return Ok(());
        }
        if let Err(cleanup) = scene.abort_frame(transport) {
            app.log(&format!(
                "HATi Panel: popup frame failed ({}), abort failed ({}: {})",
                error.0,
                cleanup.cause.0,
                cleanup.cause.description(),
            ))?;
            return Err(cleanup.cause);
        }
        return Err(error);
    }
    Ok(())
}

fn draw_loading_splash(
    app: &App<'_>,
    transport: &mut DocumentTransport<'_, PendingEvents<'_>>,
) -> Result<(u32, u32)> {
    open_popup_scene(transport, app, "HATi Panel")?;
    let (peer, scene) = transport.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
    let result = (|| {
        let size = scene.dimensions(transport).map_err(|error| error.cause)?;
        scene.clear(transport).map_err(|error| error.cause)?;
        draw_loading_contents(transport, &scene, size)?;
        Ok(size)
    })();
    transport.events_mut().popup_scene = Some((peer, scene));
    result
}

fn draw_loading_contents(
    transport: &mut DocumentTransport<'_, PendingEvents<'_>>,
    scene: &LvglScene,
    size: (u32, u32),
) -> Result<()> {
    if size.0 < 160 || size.1 <= 48 { return Err(Error::INVALID); }
    let width = u16::try_from(size.0).map_err(|_| Error::INVALID)?;
    let height = u16::try_from(size.1).map_err(|_| Error::INVALID)?;
    let center = i16::try_from(size.1 / 2).map_err(|_| Error::INVALID)?;
    scene.rect(transport, 0, 0, width, height, 0, visual::BACKGROUND).map_err(|error| error.cause)?;
    scene.label_box(transport, hati_ipc::LvglLabelBox {
        x: 0, y: center - 40, width, height: 40, color: 0xFFFFFF,
        font_size: 28, alignment: 1, center_y: true,
    }, "HATi Panel").map_err(|error| error.cause)?;
    scene.label_box(transport, hati_ipc::LvglLabelBox {
        x: 0, y: center + 4, width, height: 24, color: 0xA7B2BD,
        font_size: 14, alignment: 1, center_y: true,
    }, "Loading...").map_err(|error| error.cause)
}

impl DesktopTransport for DocumentTransport<'_, PendingEvents<'_>> {
    fn restore_cached_panel(&mut self, renderer: &mut render::Renderer, size: (u32, u32)) {
        renderer.restore_cached_panel(size);
    }
    fn draw_media(
        &mut self, app: &App<'_>, popup: &mut media::Popup, size: (u32, u32), fonts: &visual::Fonts<'_>,
        state: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        if self.events().popup_scene.is_some()
            && !popup.needs_lvgl_draw(size, state, base, Some(&self.events().previews)) { return Ok(()); }
        open_popup_scene(self, app, "Media")?;
        let preview = render::PreviewSnapshot::copy(app, &self.events().previews, popup.index)?;
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = if popup.needs_full_draw(size, base) {
            render_popup_frame(app, self, &scene, |transport, scene| {
                popup.draw_lvgl(app, transport, scene, size, fonts, state, base, Some(&preview))
            })
        } else {
            popup.draw_lvgl(app, self, &scene, size, fonts, state, base, Some(&preview))
        };
        if result.is_ok() { popup.mark_drawn(size, state, base, Some(&preview)); }
        self.events_mut().popup_scene = Some((peer, scene));
        match result {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }

    fn draw_climate(
        &mut self, app: &App<'_>, popup: &mut climate::Popup, size: (u32, u32), fonts: &visual::Fonts<'_>,
        state: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        if self.events().popup_scene.is_some() && !popup.needs_lvgl_draw(size, state, base) {
            return Ok(());
        }
        open_popup_scene(self, app, "Climate")?;
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = if popup.needs_full_draw(size, base) {
            render_popup_frame(app, self, &scene, |transport, scene| {
                popup.draw_lvgl(app, transport, scene, size, fonts, state, base)
            })
        } else {
            popup.draw_lvgl(app, self, &scene, size, fonts, state, base)
        };
        if result.is_ok() {
            popup.mark_drawn(size, state, base);
        }
        self.events_mut().popup_scene = Some((peer, scene));
        match result {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }
    fn draw_wled(
        &mut self, app: &App<'_>, popup: &mut wled::Popup, size: (u32, u32), fonts: &visual::Fonts<'_>,
        light: Option<&EntityState>, preset: Option<&EntityState>, base: u32,
    ) -> Result<()> {
        if self.events().popup_scene.is_some() && !popup.needs_draw(size, base, light, preset) {
            return Ok(());
        }
        open_popup_scene(self, app, "WLED")?;
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = render_popup_frame(app, self, &scene, |transport, scene| {
            popup.draw_lvgl(app, transport, scene, size, fonts, base, light, preset)
        });
        if result.is_ok() { popup.mark_drawn(size, base, light, preset); }
        self.events_mut().popup_scene = Some((peer, scene));
        match result {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }

    fn preview_climate(&mut self, _: &App<'_>, slot: u8, layout: climate::Layout, value: f64, ratio: i16) -> Result<()> {
        let arc = layout.arc();
        let (label_x, label_y) = layout.target();
        let text = climate::preview_text(value);
        let preview = hati_ipc::ControlPreview {
            slot, x: i16::try_from(arc.x - layout.rect.x).map_err(|_| Error::INVALID)?,
            y: i16::try_from(arc.y - layout.rect.y).map_err(|_| Error::INVALID)?, value: ratio,
            label_x: i16::try_from(label_x - layout.rect.x).map_err(|_| Error::INVALID)?,
            label_y: i16::try_from(label_y - layout.rect.y).map_err(|_| Error::INVALID)?,
            text: &text,
        };
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = scene.control_preview(self, preview);
        self.events_mut().popup_scene = Some((peer, scene));
        result.map_err(|error| error.cause)
    }

    fn preview_media(&mut self, _: &App<'_>, slot: u8, rect: TileRect, value: u8) -> Result<()> {
        let track = media::track(rect);
        let label = media::label(rect);
        let text = format!("{value}%");
        let preview = hati_ipc::ControlPreview {
            slot, x: i16::try_from(track.x - rect.x).map_err(|_| Error::INVALID)?,
            y: i16::try_from(track.y - rect.y).map_err(|_| Error::INVALID)?, value: i16::from(value) * 10,
            label_x: i16::try_from(label.x - rect.x).map_err(|_| Error::INVALID)?,
            label_y: i16::try_from(label.y - rect.y).map_err(|_| Error::INVALID)?, text: &text,
        };
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = scene.control_preview(self, preview);
        self.events_mut().popup_scene = Some((peer, scene));
        result.map_err(|error| error.cause)
    }

    fn draw_panel(
        &mut self, renderer: &mut render::Renderer, app: &App<'_>, grid: Option<&Grid>, status: &str,
        generation: u32, live: Option<&EntityDriver>, fonts: &visual::Fonts<'_>, battery: Option<i32>,
        energy: Option<&energy::Energy>, minute: Option<i64>,
    ) -> Result<()> {
        match renderer.draw_lvgl(app, self, grid, status, generation, live, fonts, battery, energy, minute) {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }

    fn blank_panel(&mut self, renderer: &mut render::Renderer, app: &App<'_>, _: u32, _: u32) -> Result<()> {
        match renderer.blank_lvgl(app, self) {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }

    fn draw_settings(&mut self, app: &App<'_>, popup: &mut settings::Popup, size: (u32, u32), status: &str, base: u32) -> Result<()> {
        if self.events().popup_scene.is_some() && !popup.needs_lvgl_draw(size, status, base) {
            return Ok(());
        }
        open_popup_scene(self, app, "Settings")?;
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = render_popup_frame(app, self, &scene, |transport, scene| {
            popup.draw_lvgl(transport, scene, size, status, base)
        });
        if result.is_err() { popup.invalidate(); }
        self.events_mut().popup_scene = Some((peer, scene));
        match result {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }

    fn draw_energy(&mut self, app: &App<'_>, popup: &energy_popup::Popup, size: (u32, u32), _: &visual::Fonts<'_>, base: u32) -> Result<()> {
        open_popup_scene(self, app, "Energy")?;
        let (peer, scene) = self.events_mut().popup_scene.take().ok_or(Error::INVALID)?;
        let result = render_popup_frame(app, self, &scene, |transport, scene| popup.draw_lvgl(transport, scene, size, base));
        self.events_mut().popup_scene = Some((peer, scene));
        match result {
            Err(Error::CANCELLED) if self.events().close => Ok(()),
            result => result,
        }
    }

    fn close_popup_scene(&mut self, app: &App<'_>) -> Result<()> {
        let Some((peer, scene)) = self.events_mut().popup_scene.take() else { return Ok(()) };
        let result = if self.events().close { Ok(()) } else { scene.close(self).map_err(|error| error.cause) };
        self.events_mut().lvgl_peer = None;
        let unwatch = self.unwatch_lvgl_service(peer);
        if let Err(error) = unwatch {
            app.log(&format!("HATi Panel: popup scene unwatch failed ({})", error.0))?;
        }
        result?;
        unwatch
    }

    fn has_pending_ui(&self) -> bool {
        !self.events().ui.is_empty()
    }

    fn next_ui_event(&mut self, app: &App<'_>, timeout: u32) -> Result<Event> {
        match self.events_mut().ui.pop_front() {
            Some(event) => Ok(event),
            None => app.event(timeout),
        }
    }

    fn event_driven_live(&self) -> bool {
        self.events().wake_enabled
    }

    fn take_live_notification(&mut self) -> bool {
        core::mem::take(&mut self.events_mut().live_changed)
    }

    fn configure_previews(&mut self, app: &App<'_>, grid: &Grid, width: i32, height: i32) -> Result<()> {
        self.events_mut().previews.clear();
        for kind in [AppKind::Gallery, AppKind::Camera] {
            self.events_mut().configure_worker(app, kind, grid, width, height)?;
        }
        Ok(())
    }

    fn poll_previews(&mut self, app: &App<'_>) -> Result<bool> {
        for _ in 0..8 {
            match self.dispatch_one() {
                Ok(true) => {}
                Ok(false) => break,
                Err(Error::CANCELLED) if self.events().close => return Ok(false),
                Err(error) => return Err(error),
            }
        }
        if let Some((worker_pid, kind, generation, error, open)) = self.events_mut().gallery_notice.take() {
            let phase = if open { "open" } else { "fetch/decode/publish" };
            app.log(&format!(
                "HATi Panel: {:?} media preview failed at poll_previews: worker_pid={worker_pid} generation={generation} phase={phase}: {} ({error}); retrying",
                kind,
                Error(error).description(),
            ))?;
        }
        if let Some(pid) = self.events_mut().worker_exited.take() {
            app.log(&format!("HATi Panel: media worker {pid} exited"))?;
        }
        if let Some((worker_pid, generation, index)) = self.events_mut().selection.take()
            && self.events().worker_for(worker_pid).is_some_and(|worker| worker.opening(generation))
        {
            let kind = self.events().worker_for(worker_pid).ok_or(Error::NO_PEER)?.kind;
            let result = app.process().and_then(|process| {
                process.window_layer(false)?;
                process.launch(kind.path(), "--lvgl-fullscreen-worker")
            });
            match result {
                Ok(pid) => {
                    self.events_mut().fullscreen = Some(Fullscreen {
                        pid,
                        worker_pid,
                        generation,
                        index,
                        ready: false,
                        watched: false,
                        started: false,
                        acknowledge: false,
                        exited: false,
                        failed: false,
                        status_error: false,
                    })
                }
                Err(error) => {
                    app.log(&format!("HATi Panel: {} fullscreen launch failed ({})", kind.title(), error.0))?;
                    app.process()?.window_layer(true)?;
                    if let Some(worker) = self.events_mut().worker_for_mut(worker_pid) {
                        worker.resume(generation, index).map_err(|_| Error::INVALID)?;
                    }
                    self.events_mut().previews.unavailable_owner(worker_pid, error.0);
                    self.events_mut().preview_changed = true;
                }
            }
        }
        let full_pid = self.events().fullscreen.as_ref().map(|full| full.pid);
        if let Some(pid) = full_pid {
            match app.process().and_then(|process| process.status(pid)) {
                Ok(ProcessState::Running) => {
                    if let Some(full) = self.events_mut().fullscreen.as_mut() {
                        full.status_error = false;
                    }
                }
                Ok(_) => {
                    if let Some(full) = self.events_mut().fullscreen.as_mut() {
                        full.exited = true;
                    }
                }
                Err(error) if !self.events().fullscreen.as_ref().is_some_and(|full| full.status_error) => {
                    app.log(&format!("HATi Panel: media fullscreen status failed ({})", error.0))?;
                    if let Some(full) = self.events_mut().fullscreen.as_mut() {
                        full.status_error = true;
                    }
                }
                Err(_) => {}
            }
        }
        let exited = self.events().fullscreen.as_ref().is_some_and(|full| full.exited);
        if exited {
            let full = self.events_mut().fullscreen.take().ok_or(Error::INVALID)?;
            app.process()?.window_layer(true)?;
            if let Some(worker) = self.events_mut().worker_for_mut(full.worker_pid) {
                worker.resume(full.generation, full.index).map_err(|_| Error::INVALID)?;
            }
            self.events_mut().preview_changed = true;
        } else {
            let action = self.events().fullscreen.as_ref().and_then(|full| {
                if !full.ready || full.failed {
                    None
                } else if !full.watched {
                    Some((full.pid, 0))
                } else if !full.started {
                    Some((full.pid, 1))
                } else if full.acknowledge {
                    Some((full.pid, 2))
                } else {
                    None
                }
            });
            if let Some((pid, action)) = action {
                let result = (|| -> Result<()> {
                    if action == 0 {
                        app.ipc_with_peer_watch().and_then(|ipc| ipc.watch_peer(pid))
                    } else {
                        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
                        let full = self.events().fullscreen.as_ref().ok_or(Error::INVALID)?;
                        let length = if action == 1 {
                            self.events()
                                .worker_for(full.worker_pid)
                                .ok_or(Error::NO_PEER)?
                                .fullscreen_start(full.generation, full.index, &mut bytes)
                                .map_err(|_| Error::INVALID)?
                        } else {
                            gallery_worker::encode(
                                GalleryMessage::Acknowledge { generation: full.generation },
                                &mut bytes,
                            )
                            .ok_or(Error::INVALID)?
                        };
                        app.ipc()?.event(pid, &bytes[..length])
                    }
                })();
                match result {
                    Ok(()) => {
                        if let Some(full) = self.events_mut().fullscreen.as_mut() {
                            match action {
                                0 => full.watched = true,
                                1 => full.started = true,
                                _ => full.acknowledge = false,
                            }
                        }
                    }
                    Err(Error::BUSY) => {}
                    Err(error) => {
                        app.log(&format!("HATi Panel: media fullscreen IPC failed ({})", error.0))?;
                        if let Some(full) = self.events_mut().fullscreen.as_mut() {
                            full.failed = true;
                        }
                    }
                }
            }
        }
        for kind in [AppKind::Gallery, AppKind::Camera] {
            let events = self.events_mut();
            let slot = match kind {
                AppKind::Gallery => &mut events.worker,
                AppKind::Camera => &mut events.camera_worker,
            };
            let result = slot.as_mut().map_or(Ok(()), |worker| worker.poll(app));
            if let Err(error) = result {
                app.log(&format!("HATi Panel: {} worker unavailable ({})", kind.title(), error.0))?;
                let events = self.events_mut();
                let slot = match kind {
                    AppKind::Gallery => &mut events.worker,
                    AppKind::Camera => &mut events.camera_worker,
                };
                if let Some(worker) = slot.take() {
                    events.previews.unavailable_owner(worker.pid, error.0);
                    events.previews.remove(worker.pid);
                }
                events.preview_changed = true;
            }
        }
        Ok(core::mem::take(&mut self.events_mut().preview_changed))
    }

    fn previews(&self) -> Option<&dyn gallery_preview::PreviewAccess> {
        Some(&self.events().previews)
    }

    fn open_preview(&mut self, tile: usize) -> Result<()> {
        let events = self.events_mut();
        if events.fullscreen.is_some()
            || events.worker.iter().chain(events.camera_worker.iter()).any(|worker| worker.busy())
        {
            return Err(Error::BUSY);
        }
        events
            .worker
            .iter_mut()
            .chain(events.camera_worker.iter_mut())
            .find(|worker| worker.has_tile(tile))
            .ok_or(Error::NO_PEER)?
            .open(tile)
            .map_err(|_| Error::INVALID)
    }

    fn fullscreen_active(&self) -> bool {
        self.events().fullscreen.is_some()
    }
}

#[derive(Debug)]
enum LoadError<E> {
    Transfer(hati_core::document_client::Error<E>),
    InvalidGrid(hati_core::grid::GridError),
    InvalidFolders(hati_core::folders::FolderListError),
}

fn load_grid<T: Transport>(transport: &mut T, folder: u8) -> core::result::Result<Option<Grid>, LoadError<T::Error>> {
    let Some(data) = Client::new(transport).read_optional(Document::Grid(folder)).map_err(LoadError::Transfer)? else {
        return Ok(None);
    };
    Grid::from_json(&data).map(Some).map_err(LoadError::InvalidGrid)
}

fn load_folders<T: Transport>(transport: &mut T) -> core::result::Result<Option<FolderList>, LoadError<T::Error>> {
    let Some(data) = Client::new(transport).read_optional(Document::Folders).map_err(LoadError::Transfer)? else {
        return Ok(None);
    };
    FolderList::from_json(&data).map(Some).map_err(LoadError::InvalidFolders)
}

fn log_load_error<E: core::fmt::Debug>(app: &App<'_>, error: &LoadError<E>) -> Result<()> {
    match error {
        LoadError::Transfer(error) => app.log(&format!("HATi Panel preview: document transfer failed: {error:?}")),
        LoadError::InvalidGrid(error) => app.log(&format!("HATi Panel preview: invalid grid: {error}")),
        LoadError::InvalidFolders(error) => app.log(&format!("HATi Panel preview: invalid folders: {error}")),
    }
}

fn is_unprotected(value: Option<&serde_json::Value>) -> bool {
    value.is_none_or(|value| value.as_bool() == Some(false))
}

fn navigation_allowed(tile: &serde_json::Value, target: u8, folders: Option<&FolderList>) -> bool {
    if !is_unprotected(tile.get("folder_pin_enabled")) {
        return false;
    }
    if target == 0 {
        return true;
    }
    folders
        .and_then(|folders| {
            folders
                .entries()
                .iter()
                .find(|folder| folder.get("id").and_then(serde_json::Value::as_u64) == Some(u64::from(target)))
        })
        .is_some_and(|folder| is_unprotected(folder.get("pin_enabled")))
}

fn fit_text(value: &str, width: i32) -> String {
    let mut result = String::new();
    for character in value.chars().take(width.saturating_sub(16).max(0) as usize / 8) {
        if result.len() + character.len_utf8() > 4096 {
            break;
        }
        result.push(character);
    }
    result
}

fn tile_state<'a>(tile: &serde_json::Value, live: &'a EntityDriver) -> Option<&'a EntityState> {
    let entity = tile_entity(tile)?;
    live.get(entity).ok()??.state()
}

fn tile_command(tile: &serde_json::Value, state: Option<&EntityState>) -> Option<Command> {
    let kind = tile.get("type").and_then(serde_json::Value::as_i64)?;
    match kind {
        TILE_SCENE => Some(Command::SceneRun),
        TILE_SWITCH | TILE_WLED => Some(Command::Light(if state.is_some_and(|state| state.state == "on") {
            LightCommand::TurnOff
        } else {
            LightCommand::TurnOn
        })),
        _ => None,
    }
}

fn tile_aux_entity(tile: &serde_json::Value) -> Option<String> {
    Some(match tile.get("type").and_then(serde_json::Value::as_i64)? {
        TILE_WEATHER => String::from("sensor.owm_onecall_daily"),
        TILE_WLED => wled_preset_entity(tile)?,
        TILE_CLIMATE => {
            let climate = tile_entity(tile).filter(|id| hati_core::ha::valid_entity_id(id))?;
            format!("sensor.{}_battery", climate.strip_prefix("climate.")?)
        }
        _ => return None,
    })
}

fn tile_aux_state<'a>(tile: &serde_json::Value, live: &'a EntityDriver) -> Option<&'a EntityState> {
    let entity = tile_aux_entity(tile)?;
    live.get(&entity).ok()??.state()
}

fn draw(app: &App<'_>, grid: Option<&Grid>, status: &str, generation: u32) -> Result<()> {
    draw_live(app, grid, status, generation, None, &visual::fallback(), None, None, None)
}

fn button_base(generation: u32) -> Result<u32> {
    let stride = MAX_TILES as u32 + settings::BUTTON_COUNT;
    let base =
        generation.checked_mul(stride).and_then(|offset| TILE_BUTTON_BASE.checked_add(offset)).ok_or(Error::INVALID)?;
    if base.checked_add(stride - 1).is_none_or(|last| last > 0xFFFFFF) {
        return Err(Error::INVALID);
    }
    Ok(base)
}

fn settings_button_base(generation: u32) -> Result<u32> {
    Ok(button_base(generation)? + MAX_TILES as u32)
}

fn draw_live(
    app: &App<'_>,
    grid: Option<&Grid>,
    status: &str,
    generation: u32,
    live: Option<&EntityDriver>,
    fonts: &visual::Fonts<'_>,
    battery: Option<i32>,
    previews: Option<&dyn gallery_preview::PreviewAccess>,
    energy: Option<&energy::Energy>,
) -> Result<()> {
    render::Renderer::new().draw(app, grid, status, generation, live, fonts, battery, previews, energy, None)
}

fn draw_tile(
    app: &dyn visual::Surface,
    tile: PositionedTile<'_>,
    button: Option<u32>,
    live: Option<&EntityDriver>,
    fonts: &visual::Fonts<'_>,
    battery: Option<i32>,
    previews: Option<&dyn gallery_preview::PreviewAccess>,
    energy: Option<&energy::Energy>,
) -> Result<()> {
    let rect = tile.rect;
    let is_settings = tile.data.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_SETTINGS);
    let state = live.and_then(|live| tile_state(tile.data, live));
    let auxiliary = live.and_then(|live| tile_aux_state(tile.data, live));
    let hourly = if tile.data.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_WEATHER) {
        live.and_then(|live| live.get("sensor.owm_onecall_hourly").ok()??.state())
    } else {
        None
    };
    visual::tile_live(
        app,
        fonts,
        rect,
        tile.data,
        button,
        state,
        auxiliary,
        hourly,
        energy.and_then(|energy| energy.get(tile.data)),
    )?;
    let kind = tile.data.get("type").and_then(serde_json::Value::as_i64);
    if !matches!(kind, Some(TILE_DART | TILE_MEDIA | TILE_CLIMATE | TILE_ENERGY | TILE_SETTINGS
        | TILE_SCENE | TILE_SWITCH | TILE_WLED | gallery::TILE_GALLERY | TILE_CAMERA))
        && navigation_target(tile.data).is_none()
    {
        app.feedback(hati_ipc::FEEDBACK_IGNORE, rect)?;
    }
    if kind == Some(TILE_CLIMATE) && rect.width >= 220 && rect.height >= 220 && !climate::range(state) {
        let layout = climate::Layout { rect };
        app.feedback(hati_ipc::FEEDBACK_ARC, layout.arc())?;
        for id in [climate::MODE, climate::MINUS, climate::PLUS, climate::PRESET16, climate::PRESET21] {
            app.feedback(hati_ipc::FEEDBACK_RECT, layout.button(id))?;
        }
    }
    if tile.data.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_CLOCK) {
        visual::clock(app, fonts, rect, tile.data, battery)?;
    }
    if kind == Some(TILE_MEDIA) {
        if let Some(art) = media::artwork(rect) {
            if let Some(error) = previews.and_then(|previews| previews.error(tile.index)) {
                app.text(art.x, art.y + 32, 0xA7B2BD, &fit_text(&format!("Art unavailable ({error})"), art.width))?;
            } else if let Some(image) = previews.and_then(|previews| previews.image(tile.index)) {
                app.image(art, tile.index, &image)?;
            }
        }
    } else if let Some(image) = previews.and_then(|previews| previews.image(tile.index)) {
        app.image(rect, tile.index, &image)?;
    }
    if is_settings {
        visual::settings_battery(app, fonts, rect, tile.data, battery)?;
    }
    if matches!(kind, Some(gallery::TILE_GALLERY | TILE_CAMERA)) {
        let app_kind = if kind == Some(TILE_CAMERA) { AppKind::Camera } else { AppKind::Gallery };
        let name = if app_kind == AppKind::Camera { "Camera" } else { "Gallery" };
        let error = previews.and_then(|previews| previews.error(tile.index));
        let parsed = app_kind.settings(tile.data);
        let label = if let Some(error) = error {
            if previews.is_some_and(|previews| previews.memory_error(tile.index)) {
                Some(format!("Preview memory error ({error})"))
            } else if error == Error::UNSUPPORTED.0 {
                Some(String::from("Unsupported image"))
            } else {
                Some(format!("{name} error ({error})"))
            }
        } else if parsed.is_err() {
            Some(String::from(if app_kind == AppKind::Camera {
                "Invalid camera settings"
            } else {
                "Invalid gallery settings"
            }))
        } else if app_kind == AppKind::Camera && previews.and_then(|previews| previews.image(tile.index)).is_none() {
            Some(String::from("Loading camera"))
        } else {
            None
        };
        if let Some(label) = label.filter(|_| rect.width >= 24 && rect.height >= 20) {
            let label = fit_text(&label, rect.width);
            app.text(rect.x + 4, rect.y + 4, 0xFFB0A0, &label)?;
        }
    }
    Ok(())
}

fn preview_bounds(rect: TileRect, frame: hati_core::gallery_frame::Frame) -> Result<TileRect> {
    let width = u32::from(frame.width);
    let height = u32::from(frame.height);
    if rect.width <= 0
        || rect.height <= 0
        || width == 0
        || height == 0
        || width > rect.width as u32
        || height > rect.height as u32
    {
        return Err(Error::INVALID);
    }
    let (target_width, target_height) =
        if u64::from(rect.width as u32) * u64::from(height) <= u64::from(rect.height as u32) * u64::from(width) {
            (rect.width as u32, (u64::from(height) * rect.width as u64 / u64::from(width)).max(1) as u32)
        } else {
            ((u64::from(width) * rect.height as u64 / u64::from(height)).max(1) as u32, rect.height as u32)
        };
    Ok(TileRect {
        x: rect.x + (rect.width - target_width as i32) / 2,
        y: rect.y + (rect.height - target_height as i32) / 2,
        width: target_width as i32,
        height: target_height as i32,
    })
}

fn replace_preview<B: core::ops::Deref<Target = [u8]>>(
    app: &App<'_>,
    tile: PositionedTile<'_>,
    old: hati_core::gallery_frame::Frame,
    image: &hati_core::gallery_frame::Image<B>,
) -> Result<()> {
    let before = preview_bounds(tile.rect, old)?;
    let after = preview_bounds(tile.rect, image.frame)?;
    let top = after.y.clamp(before.y, before.y + before.height);
    let bottom = (after.y + after.height).clamp(before.y, before.y + before.height);
    let left = after.x.clamp(before.x, before.x + before.width);
    let right = (after.x + after.width).clamp(before.x, before.x + before.width);
    for area in [
        TileRect { x: before.x, y: before.y, width: before.width, height: top - before.y },
        TileRect { x: before.x, y: bottom, width: before.width, height: before.y + before.height - bottom },
        TileRect { x: before.x, y: top, width: left - before.x, height: bottom - top },
        TileRect { x: right, y: top, width: before.x + before.width - right, height: bottom - top },
    ] {
        visual::restore_preview_area(app, tile.rect, area, tile.data)?;
    }
    draw_preview(app, tile.rect, image)
}

fn draw_preview<B: core::ops::Deref<Target = [u8]>>(
    app: &App<'_>,
    rect: TileRect,
    image: &hati_core::gallery_frame::Image<B>,
) -> Result<()> {
    let width = u32::from(image.frame.width);
    let height = u32::from(image.frame.height);
    let target = preview_bounds(rect, image.frame)?;
    let (target_width, target_height) = (target.width as u32, target.height as u32);
    let source_row_bytes = width as usize * 2;
    if source_row_bytes.checked_mul(height as usize) != Some(image.pixels.len()) {
        return Err(Error::INVALID);
    }
    let row_bytes = target_width as usize * 2;
    if row_bytes > 65536 {
        return Err(Error::INVALID);
    }
    let rows = (65536 / row_bytes).max(1);
    let (x, y) = (target.x, target.y);
    if (target_width, target_height) == (width, height) {
        for (index, chunk) in image.pixels.chunks(row_bytes * rows).enumerate() {
            app.draw_rgb565(x, y + (index * rows) as i32, width, (chunk.len() / row_bytes) as u32, chunk)?;
        }
        return Ok(());
    }
    let mut batch = Vec::new();
    batch.try_reserve_exact(row_bytes * rows.min(target_height as usize)).map_err(|_| Error(-30))?;
    for output_y in 0..target_height {
        let source_y = (u64::from(output_y) * u64::from(height) / u64::from(target_height)) as usize;
        let source = &image.pixels[source_y * source_row_bytes..(source_y + 1) * source_row_bytes];
        let mut source_x = 0usize;
        let mut remainder = 0u32;
        for _ in 0..target_width {
            batch.extend_from_slice(&source[source_x * 2..source_x * 2 + 2]);
            remainder += width;
            if remainder >= target_width {
                remainder -= target_width;
                source_x += 1;
            }
        }
        if batch.len() == row_bytes * rows || output_y + 1 == target_height {
            let batch_rows = batch.len() / row_bytes;
            app.draw_rgb565(x, y + (output_y + 1 - batch_rows as u32) as i32, target_width, batch_rows as u32, &batch)?;
            batch.clear();
        }
    }
    Ok(())
}

fn release_live_lease<T: Transport>(app: &App<'_>, transport: &mut T) -> Result<()>
where
    T::Error: core::fmt::Debug,
{
    if let Err(error) = LeaseClient::new(transport).release() {
        app.log(&format!("HATi Panel preview: live session lease release failed: {error:?}"))?;
    }
    Ok(())
}

fn cancel_energy<T: Transport>(app: &App<'_>, energy: &mut energy::Energy, transport: &mut T) -> Result<()>
where
    T::Error: core::fmt::Debug,
{
    if let Err(error) = energy.cancel(transport) {
        app.log(&format!("HATi Panel: energy cancellation failed: {error:?}"))?;
        return Err(Error::IO);
    }
    Ok(())
}

fn restore_dart_panel_window(app: &App<'_>) -> Result<()> {
    app.process()?.window_layer(true)?;
    // Acknowledge the layer-change redraw before reopening the LVGL scene,
    // which must remain above this window.
    app.fullscreen("HATi Panel")?;
    Ok(())
}

fn launch_dart(app: &App<'_>) -> Result<u32> {
    let process = app.process()?;
    process.window_layer(false)?;
    let result = process.launch("/sys/apps/HATi-Dart.eapp", "");
    if let Err(error) = result {
        app.log(&format!("HATi Panel: Dart launch failed ({})", error.0))?;
        restore_dart_panel_window(app)?;
    }
    result
}

#[cfg(test)]
fn browse<T: DesktopTransport>(
    app: &App<'_>,
    transport: &mut T,
    grid: Grid,
    live_enabled: bool,
    close_requested: impl Fn(&T) -> bool,
) -> Result<()>
where
    T::Error: core::fmt::Debug,
{
    let size = app.fullscreen("HATi Panel")?;
    browse_with_size(app, transport, grid, live_enabled, close_requested, size, false)
}

fn browse_with_size<T: DesktopTransport>(
    app: &App<'_>,
    transport: &mut T,
    grid: Grid,
    live_enabled: bool,
    close_requested: impl Fn(&T) -> bool,
    size: (u32, u32),
    startup_splash: bool,
) -> Result<()>
where
    T::Error: core::fmt::Debug,
{
    let (width, height) = size;
    if width < 160 || height <= 48 {
        return Err(Error::INVALID);
    }
    let mut energy = energy::Energy::new(&grid, width as i32, height as i32);
    if !live_enabled {
        energy.disable();
    }
    let result = browse_inner(app, transport, grid, live_enabled, close_requested, &mut energy, size, startup_splash);
    let scene_cleanup = transport.close_popup_scene(app);
    if let Err(error) = scene_cleanup {
        app.log(&format!("HATi Panel: popup scene cleanup failed ({})", error.0))?;
    }
    let cleanup = cancel_energy(app, &mut energy, transport);
    if result.is_ok() {
        scene_cleanup?;
        cleanup?;
    }
    result
}

fn browse_inner<T: DesktopTransport>(
    app: &App<'_>,
    transport: &mut T,
    mut grid: Grid,
    live_enabled: bool,
    close_requested: impl Fn(&T) -> bool,
    energy: &mut energy::Energy,
    size: (u32, u32),
    startup_splash: bool,
) -> Result<()>
where
    T::Error: core::fmt::Debug,
{
    let fonts = visual::Fonts::load(app)?;
    let mut live_enabled = live_enabled;
    let mut folder = 0;
    let mut generation = 0;
    let (screen_width, screen_height) = if startup_splash { size } else { app.fullscreen("HATi Panel")? };
    if screen_width < 160 || screen_height <= 48 {
        return Err(Error::INVALID);
    }
    let mut desired_entities = if live_enabled {
        visible_entities(Some(&grid), screen_width as i32, screen_height as i32)
    } else {
        Vec::new()
    };
    let mut status =
        if live_enabled { "Waiting for Home Assistant" } else { "Live integration unavailable; navigation only" };
    let mut live_driver: Option<EntityDriver> = None;
    let mut live_dirty = true;
    let mut live_pending = false;
    let mut live_epoch = None;
    let mut disabled_epoch = None;
    let mut was_ready = false;
    let audio = match app.audio() {
        Ok(audio) => Some(audio),
        Err(error) => {
            app.log(&format!("HATi Panel: tile sound unavailable ({})", error.0))?;
            None
        }
    };
    let device = match app.device() {
        Ok(device) => Some(device),
        Err(error) => {
            app.log(&format!("HATi Panel: device settings unavailable ({})", error.0))?;
            None
        }
    };
    let mut battery_unsupported = false;
    let mut battery = if let Some(device) = device.as_ref() {
        match device.read(DeviceProperty::BatteryPercent) {
            Ok(value) => Some(value),
            Err(error) => {
                app.log(&format!("HATi Panel: battery unavailable ({})", error.0))?;
                battery_unsupported = matches!(error, Error::INVALID | Error::UNSUPPORTED);
                None
            }
        }
    } else {
        None
    };
    let mut popup: Option<settings::Popup> = None;
    let mut energy_popup: Option<energy_popup::Popup> = None;
    let mut climate_popup: Option<climate::Popup> = None;
    let mut media_popup: Option<media::Popup> = None;
    let mut wled_popup: Option<wled::Popup> = None;
    let mut inline_climate: Option<(usize, climate::Controls)> = None;
    let mut inline_media: Option<(usize, media::Controls)> = None;
    let mut climate_click = None;
    let mut media_click = None;
    let mut climate_commands = climate::Commands::default();
    let mut dart: Option<(u32, bool)> = None;
    let mut refresh_ticks = 0u8;
    let wall_clock = app.wall_clock().ok();
    let mut displayed_minute = None;
    let clock = match app.clock() {
        Ok(clock) => Some(clock),
        Err(error) => {
            app.log(&format!("HATi Panel: monotonic clock unavailable ({}); status timing uses idle waits", error.0))?;
            if live_enabled {
                live_enabled = false;
                status = "Live clock unavailable; see log";
            }
            None
        }
    };
    if !live_enabled {
        energy.disable();
    }
    let now = || clock.as_ref().map(|clock| clock.monotonic_ns());
    let mut overlay = StatusOverlay::new(status, now());
    let mut renderer = render::Renderer::new();
    if startup_splash {
        renderer.start_initial_panel(size);
    }
    transport.configure_previews(app, &grid, screen_width as i32, screen_height as i32)?;
    transport.draw_panel(
        &mut renderer, app,
        Some(&grid),
        overlay.text(),
        generation,
        live_driver.as_ref(),
        &fonts,
        battery,
        Some(energy),
        displayed_minute,
    )?;
    let mut pending_redraw = false;
    loop {
        if close_requested(transport) { return Ok(()); }
        live_dirty |= transport.take_live_notification();
        let folder_pending = popup.is_none() && energy_popup.is_none() && climate_popup.is_none() && media_popup.is_none()
            && wled_popup.is_none()
            && dart.is_none() && renderer.has_pending();
        let timeout = if transport.fullscreen_active() {
            250
        } else if live_enabled && live_dirty {
            0
        } else if folder_pending {
            renderer.pending_wait_ms()
        } else {
            250
        };
        let mut event = transport.next_ui_event(app, timeout)?;
        let overlay_expired = overlay.advance(now(), if event.kind == EVENT_TIMEOUT { timeout } else { 0 });
        if event.kind == EVENT_TIMEOUT && timeout != 0 && live_pending {
            live_dirty = true;
        }
        if transport.fullscreen_active() {
            transport.poll_previews(app)?;
            if close_requested(transport) { return Ok(()); }
            live_dirty |= transport.take_live_notification();
            if !transport.fullscreen_active() {
                renderer.invalidate();
                transport.draw_panel(
                    &mut renderer, app,
                    Some(&grid),
                    overlay.text(),
                    generation,
                    live_driver.as_ref(),
                    &fonts,
                    battery,
                    Some(energy),
                    displayed_minute,
                )?;
            }
            continue;
        }
        if close_event(event) {
            return Ok(());
        }
        if renderer.initial_panel_pending() && matches!(event.kind, EVENT_BUTTON | EVENT_POINTER) {
            let visible_navigation = event.kind == EVENT_BUTTON
                && event.value.checked_sub(button_base(generation)?)
                    .and_then(|index| usize::try_from(index).ok())
                    .filter(|&index| renderer.tile_visible(generation, index))
                    .and_then(|index| grid.tiles().get(index))
                    .and_then(navigation_target)
                    .is_some();
            if !visible_navigation {
                event.kind = EVENT_TIMEOUT;
            }
        }
        let mut dart_notice = None;
        let mut climate_notice = None;
        if let Some((pid, status_error)) = dart {
            match app.process().and_then(|process| process.status(pid)) {
                Ok(ProcessState::Running) => dart = Some((pid, false)),
                Ok(exit) => {
                    restore_dart_panel_window(app)?;
                    dart = None;
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    renderer.invalidate();
                    pending_redraw = true;
                    if exit != ProcessState::Normal {
                        app.log(&format!("HATi Panel: Dart exited: {exit:?}"))?;
                        dart_notice = Some("HATi Dart stopped unexpectedly; see log");
                    }
                }
                Err(error) => {
                    if !status_error {
                        app.log(&format!("HATi Panel: Dart status failed ({})", error.0))?;
                    }
                    dart = Some((pid, true));
                }
            }
        }
        if event.kind == EVENT_REDRAW {
            renderer.invalidate();
            inline_climate = None;
            inline_media = None;
            if let Some(open) = climate_popup.as_mut() { open.controls.cancel(); }
            if let Some(open) = media_popup.as_mut() { open.controls.cancel(); open.invalidate(); }
            if let Some(open) = wled_popup.as_mut() { open.controls.cancel(); open.invalidate(); }
            if let Some(open) = popup.as_mut() {
                open.invalidate();
            }
        }
        let previous_status = status;
        let mut redraw = pending_redraw || folder_pending || event.kind == EVENT_REDRAW || overlay_expired;
        if popup.is_none()
            && energy_popup.is_none()
            && climate_popup.is_none()
            && media_popup.is_none()
            && wled_popup.is_none()
            && grid.tiles().iter().any(|tile| tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_CLOCK))
        {
            let minute = wall_clock
                .as_ref()
                .and_then(|clock| clock.local_seconds(clock.unix_seconds()).ok())
                .map(|seconds| seconds.div_euclid(60));
            if displayed_minute != minute {
                displayed_minute = minute;
                redraw = true;
            }
        } else {
            displayed_minute = None;
        }
        pending_redraw = redraw;
        let climate_ready = live_enabled && was_ready && disabled_epoch != live_epoch;
        let mut climate_action = None;
        let mut media_action = None;
        let mut wled_action = None;
        if event.kind == EVENT_POINTER && dart.is_none() {
            if event.value == hati_ipc::PointerPhase::Press as u32 {
                climate_click = None;
                media_click = None;
            }
            if let Some(open) = media_popup.as_mut() {
                let state = climate_ready.then(|| grid.tiles().get(open.index)
                    .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_state(tile, driver)))).flatten();
                if let Some(action) = open.controls.pointer(event, media::Popup::layout((screen_width, screen_height)), state) {
                    media_action = Some((open.index, action));
                }
            } else if let Some(open) = wled_popup.as_mut() {
                let light = climate_ready.then(|| grid.tiles().get(open.index)
                    .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_state(tile, driver)))).flatten();
                let preset = climate_ready.then(|| grid.tiles().get(open.index)
                    .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_aux_state(tile, driver)))).flatten();
                if let Some(action) = open.controls.pointer(event, wled::layout((screen_width, screen_height)), light, preset) {
                    wled_action = Some((open.index, action));
                }
            } else if let Some(open) = climate_popup.as_mut() {
                let state = climate_ready.then(|| grid.tiles().get(open.index)
                    .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_state(tile, driver)))).flatten();
                if climate::Layout::inline(climate::Popup::layout((screen_width, screen_height)).rect)
                    && let Some(action) = open.controls.pointer(event,
                        climate::Popup::layout((screen_width, screen_height)), state, false)
                {
                    climate_action = Some((open.index, action));
                }
            } else if popup.is_none() && energy_popup.is_none() && wled_popup.is_none() {
                let tiles = layout_tiles(&grid, screen_width as i32, screen_height as i32);
                if event.value == hati_ipc::PointerPhase::Press as u32 {
                    inline_media = tiles.iter().find(|tile| {
                        tile.data.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_MEDIA)
                            && event.x >= tile.rect.x && event.y >= tile.rect.y
                            && event.x < tile.rect.x + tile.rect.width && event.y < tile.rect.y + tile.rect.height
                    }).map(|tile| (tile.index, media::Controls::default()));
                    inline_climate = tiles.iter().find(|tile| {
                        tile.data.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_CLIMATE)
                            && climate::Layout::inline(tile.rect)
                            && event.x >= tile.rect.x && event.y >= tile.rect.y
                            && event.x < tile.rect.x + tile.rect.width && event.y < tile.rect.y + tile.rect.height
                            && !climate::range(live_driver.as_ref().and_then(|driver| tile_state(tile.data, driver)))
                    }).map(|tile| (tile.index, climate::Controls::default()));
                }
                if let Some((index, controls)) = inline_climate.as_mut()
                    && let Some(tile) = tiles.iter().find(|tile| tile.index == *index)
                {
                    let state = climate_ready.then(|| live_driver.as_ref()
                        .and_then(|driver| tile_state(tile.data, driver))).flatten();
                    if let Some(action) = controls.pointer(event, climate::Layout { rect: tile.rect }, state, true) {
                        climate_click = Some((generation, *index));
                        climate_action = Some((*index, action));
                    }
                }
                if event.value == hati_ipc::PointerPhase::Release as u32 {
                    inline_climate = None;
                }
                if let Some((index, controls)) = inline_media.as_mut()
                    && let Some(tile) = tiles.iter().find(|tile| tile.index == *index)
                {
                    let state = climate_ready.then(|| live_driver.as_ref()
                        .and_then(|driver| tile_state(tile.data, driver))).flatten();
                    if let Some(action) = controls.pointer(event, tile.rect, state) {
                        media_click = Some((generation, *index));
                        media_action = Some((*index, action));
                    }
                }
                if event.value == hati_ipc::PointerPhase::Release as u32 { inline_media = None; }
            }
        }
        if event.kind == EVENT_BUTTON && dart.is_none() {
            if media_popup.is_some() {
                if event.value.checked_sub(button_base(generation)?) == Some(media::CLOSE) {
                    transport.close_popup_scene(app)?;
                    media_popup = None;
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    transport.restore_cached_panel(&mut renderer, (screen_width, screen_height));
                    redraw = true;
                }
            } else if let Some(open) = wled_popup.as_mut() {
                if let Some(id) = event.value.checked_sub(button_base(generation)?) {
                    if id == wled::CLOSE {
                        transport.close_popup_scene(app)?;
                        wled_popup = None;
                        generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                        button_base(generation)?;
                        transport.restore_cached_panel(&mut renderer, (screen_width, screen_height));
                        redraw = true;
                    } else if wled::valid_action_id(id) {
                        let light = grid.tiles().get(open.index)
                            .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_state(tile, driver)));
                        let preset = grid.tiles().get(open.index)
                            .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_aux_state(tile, driver)));
                        wled_action = Some((open.index, open.action(id, light, preset)));
                    }
                }
            } else if let Some(open) = climate_popup.as_mut() {
                if let Some(action) = event.value.checked_sub(button_base(generation)?)
                    .filter(|&id| id < climate::BUTTON_COUNT)
                {
                    let state = climate_ready.then(|| grid.tiles().get(open.index)
                        .and_then(|tile| live_driver.as_ref().and_then(|driver| tile_state(tile, driver)))).flatten();
                    climate_action = Some((open.index, open.controls.action(action, state)));
                }
            } else if let Some(open) = energy_popup.as_mut() {
                let Some(action) =
                    event.value.checked_sub(button_base(generation)?).filter(|&offset| offset < MAX_TILES as u32)
                else {
                    continue;
                };
                match open.action(action) {
                    energy_popup::Action::Stay => {}
                    energy_popup::Action::Close => {
                        transport.close_popup_scene(app)?;
                        energy_popup = None;
                        generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                        button_base(generation)?;
                        transport.restore_cached_panel(&mut renderer, (screen_width, screen_height));
                    }
                    energy_popup::Action::Reload => {
                        generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    }
                }
                redraw = true;
            } else if let Some(open) = popup.as_mut() {
                let action = event
                    .value
                    .checked_sub(settings_button_base(generation)?)
                    .filter(|offset| *offset < settings::BUTTON_COUNT)
                    .map(|offset| settings::BACK + offset);
                if let Some(action) = action {
                    match open.action(app, device.as_ref(), action)? {
                        settings::Action::Stay => {}
                        settings::Action::Exit => return Ok(()),
                        settings::Action::Back => {
                            transport.close_popup_scene(app)?;
                            popup = None;
                            generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                            button_base(generation)?;
                            transport.restore_cached_panel(&mut renderer, (screen_width, screen_height));
                        }
                    }
                }
                redraw = true;
            } else {
                let Some(index) = event.value.checked_sub(button_base(generation)?).map(|id| id as usize) else {
                    continue;
                };
                if index >= MAX_TILES {
                    continue;
                }
                if climate_click == Some((generation, index)) {
                    climate_click = None;
                    continue;
                }
                if media_click == Some((generation, index)) {
                    media_click = None;
                    continue;
                }
                let Some(tile) = grid.tiles().get(index) else { continue };
                if let Some(audio) = audio.as_ref() {
                    let sound = if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_SWITCH) {
                        match audio.switch_click() {
                            Err(Error::UNSUPPORTED) => {
                                app.log("HATi Panel: switch sound unavailable; using tile click")?;
                                audio.click()
                            }
                            result => result,
                        }
                    } else if (navigation_target(tile).is_some()
                        && tile.get("type").and_then(serde_json::Value::as_i64) != Some(gallery::TILE_GALLERY))
                        || tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_ENERGY)
                    {
                        match audio.knock() {
                            Err(Error::UNSUPPORTED) => {
                                app.log(
                                    if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_ENERGY) {
                                        "HATi Panel: energy knock unavailable; using tile click"
                                    } else {
                                        "HATi Panel: navigation knock unavailable; using tile click"
                                    },
                                )?;
                                audio.click()
                            }
                            result => result,
                        }
                    } else {
                        audio.click()
                    };
                    if let Err(error) = sound {
                        app.log(&format!("HATi Panel: tile sound failed ({})", error.0))?;
                    }
                }
                if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_DART) {
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    renderer.invalidate();
                    transport.close_popup_scene(app)?;
                    match launch_dart(app) {
                        Ok(pid) => dart = Some((pid, false)),
                        Err(error) => {
                            app.log(&format!("HATi Panel: Dart unavailable ({})", error.0))?;
                            dart_notice = Some("Could not launch HATi Dart; see log");
                        }
                    }
                    redraw = true;
                } else if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_MEDIA) {
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    media_popup = Some(media::Popup::new(index, tile));
                    inline_media = None;
                    renderer.invalidate();
                    redraw = true;
                } else if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_CLIMATE) {
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    climate_popup = Some(climate::Popup::new(index, tile));
                    inline_climate = None;
                    renderer.invalidate();
                    redraw = true;
                } else if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_WLED) {
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    wled_popup = Some(wled::Popup::new(index, tile));
                    renderer.invalidate();
                    redraw = true;
                } else if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_ENERGY) {
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    let open = energy_popup::Popup::new(tile);
                    if let Some(error) = open.error() {
                        app.log(&format!("HATi Panel: energy popup: {error}"))?;
                    }
                    energy_popup = Some(open);
                    renderer.invalidate();
                    cancel_energy(app, energy, transport)?;
                    redraw = true;
                } else if tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_SETTINGS) {
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    popup = Some(settings::Popup::new(app, device.as_ref())?);
                    renderer.invalidate();
                    refresh_ticks = 0;
                    redraw = true;
                } else if matches!(
                    tile.get("type").and_then(serde_json::Value::as_i64),
                    Some(TILE_SCENE) | Some(TILE_SWITCH)
                ) {
                    let state = live_driver.as_ref().and_then(|live| tile_state(tile, live));
                    let command = tile_command(tile, state);
                    match (live_epoch.filter(|epoch| *epoch != 0), tile_entity(tile), command) {
                        (Some(epoch), Some(entity), Some(command)) => {
                            match ha_commands::Client::new(&mut *transport).send(epoch, entity, &command) {
                                Ok(_) => {
                                    status = match tile.get("type").and_then(serde_json::Value::as_i64) {
                                        Some(TILE_SCENE) => "Scene or script queued",
                                        Some(TILE_WLED) => "WLED command queued",
                                        _ => "Switch command queued",
                                    };
                                    overlay.set(status, now());
                                    redraw = true;
                                }
                                Err(error) => {
                                    app.log(&format!("HATi Panel: tile command failed: {error:?}"))?;
                                    status = "Tile command failed; see log";
                                    overlay.set(status, now());
                                    redraw = true;
                                }
                            }
                        }
                        _ => {
                            status = "Tile command unavailable while Home Assistant is offline";
                            overlay.set(status, now());
                            redraw = true;
                        }
                    }
                } else if matches!(
                    tile.get("type").and_then(serde_json::Value::as_i64),
                    Some(gallery::TILE_GALLERY | TILE_CAMERA)
                ) {
                    let camera = tile.get("type").and_then(serde_json::Value::as_i64) == Some(TILE_CAMERA);
                    if let Err(error) = transport.open_preview(index) {
                        app.log(&format!(
                            "HATi Panel: {} fullscreen unavailable ({})",
                            if camera { "Camera" } else { "Gallery" },
                            error.0
                        ))?;
                        status = if camera {
                            "Camera fullscreen unavailable; see log"
                        } else {
                            "Gallery fullscreen unavailable; see log"
                        };
                    } else {
                        status = if camera { "Opening Camera" } else { "Opening Gallery" };
                    }
                    redraw = true;
                } else {
                    let Some(target) = navigation_target(tile) else { continue };
                    if target == folder {
                        continue;
                    }
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    if let Some(driver) = live_driver.as_mut() {
                        driver.refresh();
                    }
                    live_dirty = true;
                    live_pending = live_enabled;
                    transport.blank_panel(&mut renderer, app, screen_width, screen_height)?;
                    cancel_energy(app, energy, transport)?;
                    *energy = energy::Energy::new(&grid, screen_width as i32, screen_height as i32);
                    if !live_enabled {
                        energy.disable();
                    }
                    let folders = if target == 0 { Ok(None) } else { load_folders(transport) };
                    if close_requested(transport) {
                        if let Err(error) = folders {
                            log_load_error(app, &error)?;
                        }
                        return Ok(());
                    }
                    let folders = match folders {
                        Ok(folders) => folders,
                        Err(error) => {
                            log_load_error(app, &error)?;
                            status = "Could not check folder access; see log";
                            overlay.set(status, now());
                            transport.draw_panel(
                                &mut renderer, app,
                                Some(&grid),
                                overlay.text(),
                                generation,
                                live_driver.as_ref(),
                                &fonts,
                                battery,
                                Some(energy),
                                displayed_minute,
                            )?;
                            continue;
                        }
                    };
                    if !navigation_allowed(tile, target, folders.as_ref()) {
                        status = "Protected or unknown folder; navigation unavailable";
                        overlay.set(status, now());
                        transport.draw_panel(
                            &mut renderer, app,
                            Some(&grid),
                            overlay.text(),
                            generation,
                            live_driver.as_ref(),
                            &fonts,
                            battery,
                            Some(energy),
                            displayed_minute,
                        )?;
                        continue;
                    }
                    let next = load_grid(transport, target);
                    if close_requested(transport) {
                        if let Err(error) = next {
                            log_load_error(app, &error)?;
                        }
                        return Ok(());
                    }
                    match next {
                        Ok(Some(next)) => {
                            *energy = energy::Energy::new(&next, screen_width as i32, screen_height as i32);
                            if !live_enabled {
                                energy.disable();
                            }
                            grid = next;
                            transport.configure_previews(app, &grid, screen_width as i32, screen_height as i32)?;
                            folder = target;
                            desired_entities = if live_enabled {
                                visible_entities(Some(&grid), screen_width as i32, screen_height as i32)
                            } else {
                                Vec::new()
                            };
                            live_dirty = true;
                            status = if live_enabled {
                                "Live state follows the visible folder"
                            } else {
                                "Live integration unavailable; navigation only"
                            };
                        }
                        Ok(None) => status = "Folder has no saved grid",
                        Err(error) => {
                            log_load_error(app, &error)?;
                            status = "Could not load folder; see log";
                        }
                    }
                    redraw = true;
                }
            }
        }

        if let Some((index, action)) = climate_action {
            let mut notice = None;
            match action {
                climate::Action::Stay => {}
                climate::Action::Close => {
                    transport.close_popup_scene(app)?;
                    climate_popup = None;
                    generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                    button_base(generation)?;
                    transport.restore_cached_panel(&mut renderer, (screen_width, screen_height));
                    redraw = true;
                }
                climate::Action::Redraw => redraw = true,
                climate::Action::Message(message) => {
                    app.log(&format!("HATi Panel: climate control: {message}"))?;
                    notice = Some(message);
                    redraw = true;
                }
                climate::Action::Preview(value) => {
                    let (slot, rect, ratio) = if let Some(open) = climate_popup.as_mut() {
                        open.invalidate_preview();
                        (climate::BODY_SLOT, climate::Popup::layout((screen_width, screen_height)).rect,
                            open.controls.preview_ratio(value).ok_or(Error::INVALID)?)
                    } else {
                        let tile = layout_tiles(&grid, screen_width as i32, screen_height as i32)
                            .into_iter().find(|tile| tile.index == index).ok_or(Error::INVALID)?;
                        (u8::try_from(index).map_err(|_| Error::INVALID)?, tile.rect,
                            inline_climate.as_ref().and_then(|(_, controls)| controls.preview_ratio(value))
                                .ok_or(Error::INVALID)?)
                    };
                    if let Err(error) = transport.preview_climate(app, slot, climate::Layout { rect }, value, ratio)
                    {
                        app.log(&format!("HATi Panel: climate preview failed ({}); gesture cancelled", error.0))?;
                        if let Some(open) = climate_popup.as_mut() { open.controls.cancel(); }
                        inline_climate = None;
                        notice = Some("Climate preview unavailable; gesture cancelled");
                        redraw = true;
                    }
                }
                climate::Action::Command(command) => {
                    if let Some(audio) = audio.as_ref() && let Err(error) = audio.click() {
                        app.log(&format!("HATi Panel: climate sound failed ({})", error.0))?;
                    }
                    notice = Some(climate_commands.send(app, transport,
                        live_epoch.filter(|_| climate_ready),
                        grid.tiles().get(index).and_then(tile_entity), &command, now())?);
                    renderer.invalidate_tile(index);
                    redraw = true;
                }
            }
            if let Some(message) = notice {
                if let Some(open) = climate_popup.as_mut() { open.message(message); }
                status = message;
                overlay.set(status, now());
                climate_notice = Some(message);
            }
            if event.value == hati_ipc::PointerPhase::Release as u32 && event.kind == EVENT_POINTER {
                redraw = true;
                renderer.invalidate_tile(index);
            }
        }

        if let Some((index, action)) = wled_action {
            let tile = grid.tiles().get(index);
            let light_entity = tile.and_then(tile_entity);
            let preset_entity = tile.and_then(wled_preset_entity);
            let notice = match action {
                wled::Action::Stay => None,
                wled::Action::Message(message) => {
                    app.log(&format!("HATi Panel: WLED control: {message}"))?;
                    Some(message)
                }
                wled::Action::Command(command) => {
                    let notice = climate_commands.send(
                        app,
                        transport,
                        live_epoch.filter(|_| climate_ready),
                        light_entity,
                        &command,
                        now(),
                    )?;
                    Some(notice)
                }
                wled::Action::Preset(option) => {
                    let command = Command::SelectOption(option);
                    Some(climate_commands.send(
                        app,
                        transport,
                        live_epoch.filter(|_| climate_ready),
                        preset_entity.as_deref(),
                        &command,
                        now(),
                    )?)
                }
            };
            if let Some(message) = notice {
                if let Some(open) = wled_popup.as_mut() { open.message(message); }
                status = message;
                overlay.set(status, now());
                redraw = true;
            }
            if event.kind == EVENT_POINTER
                && (event.value == hati_ipc::PointerPhase::Release as u32
                    || wled_popup.as_ref().is_some_and(|open| open.controls.dragging()))
            {
                redraw = true;
            }
        }

        if let Some((index, action)) = media_action {
            let mut notice = None;
            match action {
                media::Action::Stay => {}
                media::Action::Preview(value) => {
                    let (slot, rect) = if let Some(open) = media_popup.as_mut() {
                        open.invalidate_preview();
                        (0, media::Popup::layout((screen_width, screen_height)))
                    } else {
                        let tile = layout_tiles(&grid, screen_width as i32, screen_height as i32)
                            .into_iter().find(|tile| tile.index == index).ok_or(Error::INVALID)?;
                        (u8::try_from(index).map_err(|_| Error::INVALID)?, tile.rect)
                    };
                    if let Err(error) = transport.preview_media(app, slot, rect, value)
                    {
                        app.log(&format!("HATi Panel: volume preview failed ({}); gesture cancelled", error.0))?;
                        if let Some(open) = media_popup.as_mut() { open.controls.cancel(); }
                        inline_media = None;
                        notice = Some("Volume preview unavailable; gesture cancelled");
                        renderer.invalidate_tile(index);
                        redraw = true;
                    }
                }
                media::Action::Command(command) => {
                    notice = Some(climate_commands.send(app, transport, live_epoch.filter(|_| climate_ready),
                        grid.tiles().get(index).and_then(tile_entity), &command, now())?);
                }
                media::Action::Message(message) => {
                    app.log(&format!("HATi Panel: media control: {message}"))?;
                    notice = Some(message);
                }
            }
            if let Some(message) = notice {
                if let Some(open) = media_popup.as_mut() { open.message(message); }
                status = message;
                overlay.set(status, now());
                redraw = true;
            }
            if event.kind == EVENT_POINTER && event.value == hati_ipc::PointerPhase::Release as u32 {
                renderer.invalidate_tile(index);
                redraw = true;
            }
        }

        if dart.is_none() && !renderer.initial_panel_pending() && !transport.has_pending_ui() {
            redraw |= transport.poll_previews(app)?;
            if close_requested(transport) { return Ok(()); }
            live_dirty |= transport.take_live_notification();
        }
        if transport.fullscreen_active() {
            continue;
        }

        if live_enabled && !renderer.initial_panel_pending()
            && !transport.has_pending_ui() && (live_dirty || !transport.event_driven_live()) {
            live_dirty = false;
            let live_status = ha_events::Client::new(&mut *transport).status();
            if close_requested(transport) {
                return Ok(());
            }
            match live_status {
                Err(error) => {
                    app.log(&format!("HATi Panel preview: Home Assistant status failed: {error:?}"))?;
                    live_driver = None;
                    disabled_epoch = live_epoch;
                    status = "Live status unavailable; see log";
                    cancel_energy(app, energy, transport)?;
                    energy.disable();
                    release_live_lease(app, transport)?;
                    live_enabled = false;
                    redraw = true;
                }
                Ok(live_status) => {
                    if live_epoch != Some(live_status.epoch) {
                        live_epoch = Some(live_status.epoch);
                        energy.epoch(live_status.epoch);
                        live_pending = false;
                        disabled_epoch = None;
                        was_ready = false;
                        live_driver = if live_status.epoch == 0 {
                            None
                        } else {
                            match EntityDriver::new(live_status.epoch, 30_000_000_000) {
                                Ok(driver) => Some(driver),
                                Err(error) => {
                                    app.log(&format!(
                                        "HATi Panel preview: entity driver initialization failed: {error:?}"
                                    ))?;
                                    disabled_epoch = Some(live_status.epoch);
                                    status = "Live state unavailable; see log";
                                    None
                                }
                            }
                        };
                        redraw = true;
                    }

                    if live_status.connection != Connection::Ready && was_ready {
                        live_driver = None;
                        live_pending = false;
                        disabled_epoch = Some(live_status.epoch);
                        was_ready = false;
                        status = "Home Assistant disconnected; waiting for a new session";
                        redraw = true;
                    }

                    match live_status.connection {
                        Connection::Offline if !was_ready => status = "Home Assistant offline",
                        Connection::Connecting if !was_ready => status = "Connecting to Home Assistant",
                        Connection::Ready if disabled_epoch == Some(live_status.epoch) => {}
                        Connection::Ready => {
                            was_ready = true;
                            if !transport.has_pending_ui()
                                && let Some(driver) = live_driver.as_mut()
                            {
                                let mut now = || clock.as_ref().map_or(0, |clock| clock.monotonic_ns());
                                let reconciliation = driver.reconcile(transport, &desired_entities, &mut now);
                                if close_requested(transport) {
                                    return Ok(());
                                }
                                match reconciliation {
                                    Ok(hati_core::ha_entity_set::Reconcile::Ready) => {
                                        live_pending = false;
                                        status = "Home Assistant live state connected";
                                    }
                                    Ok(_) => {
                                        live_pending = true;
                                        status = "Subscribing to visible entities";
                                    }
                                    Err(EntityDriverError::Queue(QueueError::Request(
                                        SubscriptionClientError::Remote(code),
                                    ))) if code == Error::BUSY.0 => {
                                        live_pending = true;
                                        status = "Waiting for the Home Assistant subscription queue";
                                    }
                                    Err(error) => {
                                        app.log(&format!("HATi Panel preview: entity subscription failed: {error:?}"))?;
                                        live_driver = None;
                                        disabled_epoch = Some(live_status.epoch);
                                        status = "Live subscriptions stopped; see log";
                                        cancel_energy(app, energy, transport)?;
                                        energy.disable();
                                        release_live_lease(app, transport)?;
                                        live_enabled = false;
                                        redraw = true;
                                    }
                                }
                                if !transport.has_pending_ui()
                                    && let Some(driver) = live_driver.as_mut()
                                {
                                    let mut now = || clock.as_ref().map_or(0, |clock| clock.monotonic_ns());
                                    let outcome = driver.poll(transport, &mut now);
                                    if close_requested(transport) {
                                        return Ok(());
                                    }
                                    match outcome {
                                        Ok(outcome) => {
                                            if option_env!("ESP32OS_TOUCH_EVENTS").is_some()
                                                && let Some(message) = outcome.message.as_ref()
                                            {
                                                if let Some(clock) = clock.as_ref() {
                                                    app.log(&format!(
                                                        "[DEBUG-touch] stage=panel-update kernel_us={} message={} changed={}",
                                                        clock.monotonic_ns() / 1000, message.id, outcome.changed
                                                    ))?;
                                                } else {
                                                    app.log("[DEBUG-touch] stage=panel-update clock unavailable")?;
                                                }
                                            }
                                            redraw |= outcome.changed;
                                            live_dirty |= outcome.message.is_some();
                                            if let Some(message) = outcome.message.as_ref() {
                                                let notice = match climate_commands.ingest(&message.data) {
                                                    Ok(notice) => notice,
                                                    Err(error) => {
                                                        app.log(&format!("HATi Panel: invalid climate command result ({})", error.0))?;
                                                        return Err(error);
                                                    }
                                                };
                                                if let Some(notice) = notice {
                                                    app.log(&format!("HATi Panel: {notice}"))?;
                                                    if let Some(open) = climate_popup.as_mut() { open.message(notice); }
                                                    if let Some(open) = media_popup.as_mut() { open.message(notice); }
                                                    status = notice;
                                                    overlay.set(status, Some(now()));
                                                    climate_notice = Some(notice);
                                                    redraw = true;
                                                }
                                            }
                                            if let (Some(open), Some(message)) =
                                                (energy_popup.as_mut(), outcome.message.as_ref())
                                            {
                                                match open.ingest(&message.data, wall_clock.as_ref()) {
                                                    Ok(changed) => redraw |= changed,
                                                    Err(error) => {
                                                        app.log(&format!(
                                                            "HATi Panel: energy popup result failed ({})",
                                                            error.0
                                                        ))?;
                                                        redraw |= open.fail("Energy statistics unavailable; see log");
                                                    }
                                                }
                                            }
                                        }
                                        Err(error) => {
                                            app.log(&format!("HATi Panel preview: entity inbox failed: {error:?}"))?;
                                            live_driver = None;
                                            disabled_epoch = Some(live_status.epoch);
                                            status = "Live updates stopped; see log";
                                            cancel_energy(app, energy, transport)?;
                                            energy.disable();
                                            release_live_lease(app, transport)?;
                                            live_enabled = false;
                                            redraw = true;
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        if let Some(notice) = climate_commands.tick(
            live_epoch.filter(|_| live_enabled && was_ready && disabled_epoch != live_epoch), now(),
        ) {
            app.log(&format!("HATi Panel: {notice}"))?;
            if let Some(open) = climate_popup.as_mut() { open.message(notice); }
            if let Some(open) = media_popup.as_mut() { open.message(notice); }
            status = notice;
            overlay.set(status, now());
            climate_notice = Some(notice);
            redraw = true;
        }

        if let Some(open) = energy_popup.as_mut() {
            if !live_enabled || !was_ready || disabled_epoch == live_epoch {
                if open.fail("Home Assistant unavailable; reopen to retry") {
                    app.log("HATi Panel: energy popup requires a live Home Assistant session")?;
                    redraw = true;
                }
            } else if !transport.has_pending_ui()
                && let (Some(epoch), Some(clock)) = (live_epoch.filter(|epoch| *epoch != 0), clock.as_ref())
            {
                match open.tick(transport, epoch, clock.monotonic_ns(), wall_clock.as_ref()) {
                    Ok(changed) => redraw |= changed,
                    Err(error) => {
                        app.log(&format!("HATi Panel: energy popup request failed: {error:?}"))?;
                        redraw |= open.fail("Energy statistics unavailable; see log");
                    }
                }
                if close_requested(transport) {
                    return Ok(());
                }
            }
        }

        if energy_popup.is_none()
            && !renderer.initial_panel_pending()
            && live_enabled
            && was_ready
            && !transport.has_pending_ui()
            && let (Some(epoch), Some(clock)) = (live_epoch.filter(|epoch| *epoch != 0), clock.as_ref())
        {
            match energy.tick(transport, epoch, clock.monotonic_ns(), wall_clock.as_ref()) {
                Ok(changed) => redraw |= changed,
                Err(error) => {
                    app.log(&format!("HATi Panel: energy statistics failed: {error:?}"))?;
                    cancel_energy(app, energy, transport)?;
                    energy.disable();
                    redraw = true;
                }
            }
            if close_requested(transport) {
                return Ok(());
            }
        }

        if event.kind == EVENT_TIMEOUT && timeout != 0 {
            refresh_ticks = refresh_ticks.saturating_add(1);
        }
        if refresh_ticks >= 8 && !transport.has_pending_ui() {
            refresh_ticks = 0;
            if let Some(open) = popup.as_mut() {
                open.refresh(app, device.as_ref())?;
                redraw = true;
            }
            if let Some(device) = device.as_ref().filter(|_| !battery_unsupported) {
                match device.read(DeviceProperty::BatteryPercent) {
                    Ok(value) if battery != Some(value) => {
                        battery = Some(value);
                        redraw = true;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        app.log(&format!("HATi Panel: battery refresh failed ({})", error.0))?;
                        battery_unsupported = matches!(error, Error::INVALID | Error::UNSUPPORTED);
                        if battery.take().is_some() {
                            redraw = true;
                        }
                    }
                }
            }
        }
        let mut status_changed = status != previous_status && overlay.set(status, now());
        if let Some(message) = dart_notice {
            status_changed |= overlay.set(message, now());
        }
        if let Some(message) = climate_notice {
            status_changed |= overlay.set(message, now());
        }
        if transport.has_pending_ui() {
            live_dirty |= live_enabled;
            pending_redraw |= redraw || status_changed;
            continue;
        }
        if dart.is_some() {
            pending_redraw |= redraw || status_changed;
            continue;
        }
        if climate_popup.as_ref().is_some_and(|open| open.controls.dragging())
            || media_popup.as_ref().is_some_and(|open| open.controls.dragging())
            || inline_climate.as_ref().is_some_and(|(_, controls)| controls.dragging())
            || inline_media.as_ref().is_some_and(|(_, controls)| controls.dragging())
        {
            pending_redraw |= redraw || status_changed;
            continue;
        }
        if redraw || status_changed {
            if let Some(open) = media_popup.as_mut() {
                let state = (live_enabled && was_ready && disabled_epoch != live_epoch)
                    .then(|| grid.tiles().get(open.index).and_then(|tile| live_driver.as_ref()
                        .and_then(|driver| tile_state(tile, driver)))).flatten();
                match transport.draw_media(app, open, (screen_width, screen_height), &fonts, state, button_base(generation)?) {
                    Ok(()) => {}
                    Err(Error::BUSY) => { pending_redraw = true; continue; }
                    Err(error) => {
                        app.log(&format!("HATi Panel: media rendering failed ({})", error.0))?;
                        return Err(error);
                    }
                }
            } else if let Some(open) = climate_popup.as_mut() {
                let state = (live_enabled && was_ready && disabled_epoch != live_epoch)
                    .then(|| grid.tiles().get(open.index).and_then(|tile| live_driver.as_ref()
                        .and_then(|driver| tile_state(tile, driver)))).flatten();
                match transport.draw_climate(app, open, (screen_width, screen_height), &fonts, state, button_base(generation)?) {
                    Ok(()) => {}
                    Err(Error::BUSY) => {
                        pending_redraw = true;
                        continue;
                    }
                    Err(error) => {
                        app.log(&format!("HATi Panel: climate rendering failed ({})", error.0))?;
                        return Err(error);
                    }
                }
            } else if let Some(open) = wled_popup.as_mut() {
                let light = (live_enabled && was_ready && disabled_epoch != live_epoch)
                    .then(|| grid.tiles().get(open.index).and_then(|tile| live_driver.as_ref()
                        .and_then(|driver| tile_state(tile, driver)))).flatten();
                let preset = (live_enabled && was_ready && disabled_epoch != live_epoch)
                    .then(|| grid.tiles().get(open.index).and_then(|tile| live_driver.as_ref()
                        .and_then(|driver| tile_aux_state(tile, driver)))).flatten();
                match transport.draw_wled(app, open, (screen_width, screen_height), &fonts, light, preset,
                    button_base(generation)?) {
                    Ok(()) => {}
                    Err(Error::BUSY) => {
                        pending_redraw = true;
                        continue;
                    }
                    Err(error) => {
                        app.log(&format!(
                            "HATi Panel: WLED rendering failed ({}: {}); closing popup",
                            error.0,
                            error.description(),
                        ))?;
                        if let Err(cleanup) = transport.close_popup_scene(app) {
                            app.log(&format!("HATi Panel: WLED render cleanup failed ({})", cleanup.0))?;
                        }
                        wled_popup = None;
                        generation = generation.checked_add(1).ok_or(Error::INVALID)?;
                        button_base(generation)?;
                        status = "WLED controls unavailable; see log";
                        overlay.set(status, now());
                        transport.restore_cached_panel(&mut renderer, (screen_width, screen_height));
                        pending_redraw = true;
                        continue;
                    }
                }
            } else if let Some(open) = energy_popup.as_ref() {
                match transport.draw_energy(app, open, (screen_width, screen_height), &fonts, button_base(generation)?) {
                    Ok(()) => {}
                    Err(Error::BUSY) => {
                        pending_redraw = true;
                        continue;
                    }
                    Err(error) => {
                        app.log(&format!("HATi Panel: Energy LVGL rendering failed ({})", error.0))?;
                        return Err(error);
                    }
                }
            } else if let Some(open) = popup.as_mut() {
                match transport.draw_settings(app, open, (screen_width, screen_height), status, settings_button_base(generation)?) {
                    Ok(()) => {}
                    Err(Error::BUSY) => {
                        pending_redraw = true;
                        continue;
                    }
                    Err(error) => {
                        app.log(&format!("HATi Panel: Settings LVGL rendering failed ({})", error.0))?;
                        return Err(error);
                    }
                }
            } else {
                transport.draw_panel(
                    &mut renderer, app,
                    Some(&grid),
                    overlay.text(),
                    generation,
                    live_driver.as_ref(),
                    &fonts,
                    battery,
                    Some(energy),
                    displayed_minute,
                )?;
            }
            pending_redraw = false;
        }
    }
}

fn wait_for_close(app: &App<'_>, grid: Option<&Grid>, status: &str) -> Result<()> {
    let clock = match app.clock() {
        Ok(clock) => Some(clock),
        Err(error) => {
            app.log(&format!("HATi Panel: monotonic clock unavailable ({}); status timing uses idle waits", error.0))?;
            None
        }
    };
    let mut overlay = StatusOverlay::new(status, clock.as_ref().map(|clock| clock.monotonic_ns()));
    draw(app, grid, overlay.text(), 0)?;
    loop {
        let event = app.event(if overlay.visible { 250 } else { WAIT_FOREVER })?;
        if close_event(event) {
            return Ok(());
        }
        let expired = overlay.advance(
            clock.as_ref().map(|clock| clock.monotonic_ns()),
            if event.kind == EVENT_TIMEOUT { 250 } else { 0 },
        );
        if event.kind == EVENT_REDRAW || expired {
            draw(app, grid, overlay.text(), 0)?;
        }
    }
}

fn wait_for_close_scene(
    app: &App<'_>, transport: &mut DocumentTransport<'_, PendingEvents<'_>>,
    renderer: &mut render::Renderer, status: &str,
) -> Result<()> {
    let clock = match app.clock() {
        Ok(clock) => Some(clock),
        Err(error) => {
            app.log(&format!("HATi Panel: monotonic clock unavailable ({}); status timing uses idle waits", error.0))?;
            None
        }
    };
    let mut overlay = StatusOverlay::new(status, clock.as_ref().map(|clock| clock.monotonic_ns()));
    transport.draw_panel(renderer, app, None, overlay.text(), 0, None, &visual::fallback(), None, None, None)?;
    loop {
        if transport.events().close { return Ok(()); }
        let event = transport.next_ui_event(app, 250)?;
        if close_event(event) { return Ok(()); }
        transport.poll_previews(app)?;
        if transport.events().close { return Ok(()); }
        let expired = overlay.advance(clock.as_ref().map(|clock| clock.monotonic_ns()),
                                      if event.kind == EVENT_TIMEOUT { 250 } else { 0 });
        if event.kind == EVENT_REDRAW { renderer.invalidate(); }
        if event.kind == EVENT_REDRAW || expired || renderer.has_pending() {
            transport.draw_panel(renderer, app, None, overlay.text(), 0, None, &visual::fallback(), None, None, None)?;
        }
    }
}

fn draw_native_splash(app: &App<'_>) -> Result<(u32, u32)> {
    let size = app.fullscreen("HATi Panel")?;
    if size.0 < 160 || size.1 <= 48 {
        return Err(Error::INVALID);
    }
    // Raising a new fullscreen window requests a redraw; acknowledge it before
    // the LVGL service takes focus so it cannot interrupt every tile group.
    let size = app.fullscreen("HATi Panel")?;
    if size.0 < 160 || size.1 <= 48 {
        return Err(Error::INVALID);
    }
    app.redraw(true)?;
    let splash = app.rectangle(0, 0, size.0, size.1, visual::BACKGROUND)
        .and_then(|()| app.text((size.0 as i32 / 2) - 40, (size.1 as i32 / 2) - 12, 0xFFFFFF, "HATi Panel"))
        .and_then(|()| app.text((size.0 as i32 / 2) - 40, (size.1 as i32 / 2) + 8, 0xA7B2BD, "Loading..."));
    render::finish(app, splash)?;
    Ok(size)
}

fn autostart_admin(app: &App<'_>, ipc: &Ipc<'_>) -> Result<()> {
    let Ok(device) = app.device() else {
        return Ok(());
    };
    match device.read(DeviceProperty::HatiAdminAutostart) {
        Ok(0) | Err(Error::UNSUPPORTED) => return Ok(()),
        Ok(1) => {}
        Ok(_) => return Err(Error::INVALID),
        Err(error) => {
            app.log(&format!("HATi Panel: Admin autostart setting unavailable ({}); skipping", error.0))?;
            return Ok(());
        }
    }
    match ipc.discover("hati.admin.experimental", 1) {
        Ok(_) => return Ok(()),
        Err(Error::NO_PEER) => {}
        Err(error) => {
            app.log(&format!("HATi Panel: Admin status unavailable ({}); skipping autostart", error.0))?;
            return Ok(());
        }
    }
    let process = app.process()?;
    for path in [
        "/sys/apps/hati-admin.eapp",
        "/sd0/1/ESP32-OS/apps/hati-admin.eapp",
    ] {
        match process.launch(path, "") {
            Ok(pid) => {
                app.log(&format!("HATi Panel: Admin autostart launched pid={pid}"))?;
                return Ok(());
            }
            Err(Error::NOT_FOUND | Error::INVALID) => {}
            Err(error) => {
                app.log(&format!("HATi Panel: Admin autostart failed ({})", error.0))?;
                return Ok(());
            }
        }
    }
    app.log("HATi Panel: Admin autostart enabled, but hati-admin.eapp was not found")?;
    Ok(())
}

fn run(app: &App<'_>, arguments: &str) -> Result<()> {
    if !arguments.is_empty() {
        return Err(Error::INVALID);
    }
    #[cfg(not(test))]
    unsafe {
        ALLOCATOR.initialize(app)?;
    }
    draw_native_splash(app)?;
    let ipc = match app.ipc() {
        Ok(ipc) => ipc,
        Err(error) => {
            app.log(&format!("HATi Panel preview: IPC unavailable ({})", error.0))?;
            return wait_for_close(app, None, "IPC unavailable");
        }
    };
    if let Err(error) = ipc.publish("hati.desktop.preview", 1) {
        app.log(&format!("HATi Panel preview: endpoint publication failed ({})", error.0))?;
        return wait_for_close(app, None, "Cannot start preview endpoint");
    }
    let wake_available = match app.ipc_with_event_wake().and_then(|ipc| ipc.enable_event_wake()) {
        Ok(()) => true,
        Err(error) => {
            app.log(&format!("HATi Panel: IPC wake unavailable ({}); using polling", error.0))?;
            false
        }
    };
    let peer = match ipc.discover("hati.documents.experimental", 1) {
        Ok(peer) => peer,
        Err(error) => {
            app.log(&format!("HATi Panel preview: Services unavailable ({})", error.0))?;
            return wait_for_close(app, None, "HATiServices unavailable");
        }
    };
    autostart_admin(app, &ipc)?;
    let mut transport = match DocumentTransport::new(
        app,
        peer,
        1,
        5_000,
        PendingEvents {
            close: false,
            ui: VecDeque::new(),
            service_peer: peer,
            lvgl_peer: None,
            popup_scene: None,
            live_changed: false,
            wake_enabled: false,
            previews: gallery_preview::Previews::with_app(
                gallery_worker::MAX_PREVIEW_PIXELS * 4 + 4 * hati_core::grid::MAX_TILES,
                app,
            ),
            preview_changed: false,
            worker: None,
            camera_worker: None,
            gallery_notice: None,
            worker_exited: None,
            selection: None,
            fullscreen: None,
        },
    ) {
        Ok(transport) => transport,
        Err(error) => {
            app.log(&format!("HATi Panel preview: transport unavailable ({})", error.0))?;
            return wait_for_close(app, None, "HATiServices transport unavailable");
        }
    };
    transport.set_lvgl_timeout(60_000)?;
    let size = match draw_loading_splash(app, &mut transport) {
        Ok(size) => size,
        Err(error) => {
            if error == Error::CANCELLED && transport.events().close {
                transport.close_popup_scene(app)?;
                return Ok(());
            }
            app.log(&format!("HATi Panel: LVGL service unavailable ({})", error.0))?;
            transport.close_popup_scene(app)?;
            return Err(error);
        }
    };
    let mut loading_renderer = render::Renderer::with_size(size);
    let loaded = load_grid(&mut transport, 0);
    let mut live_enabled = false;
    let result = if transport.events().close {
        if let Err(error) = loaded {
            log_load_error(app, &error)?;
        }
        Ok(())
    } else {
        match loaded {
            Ok(Some(grid)) => {
                live_enabled = match LeaseClient::new(&mut transport).acquire() {
                    Ok(()) => true,
                    Err(error) => {
                        app.log(&format!("HATi Panel preview: live session lease unavailable: {error:?}"))?;
                        false
                    }
                };
                if live_enabled && wake_available {
                    match ha_events::Client::new(&mut transport).watch() {
                        Ok(()) => transport.events_mut().wake_enabled = true,
                        Err(error) => {
                            app.log(&format!("HATi Panel: Services live watch unavailable: {error:?}; using polling"))?
                        }
                    }
                }
                browse_with_size(app, &mut transport, grid, live_enabled, |transport| transport.events().close, size, true)
            }
            Ok(None) => wait_for_close_scene(app, &mut transport, &mut loading_renderer, "No root grid has been configured"),
            Err(error) => {
                log_load_error(app, &error)?;
                wait_for_close_scene(app, &mut transport, &mut loading_renderer, "Could not load root grid; see log")
            }
        }
    };
    if live_enabled
        && let Err(error) = release_live_lease(app, &mut transport)
    {
        app.log(&format!("HATi Panel preview: live session lease cleanup failed: {error:?}"))?;
    }
    if let Err(error) = transport.close_popup_scene(app) {
        app.log(&format!("HATi Panel: LVGL cleanup failed: {error:?}"))?;
    }
    match result {
        Err(error @ (Error::NO_PEER | Error::PEER_GONE)) => {
            app.log(&format!("HATi Panel: required service exited ({}); closing cleanly", error.0))?;
            Ok(())
        }
        result => result,
    }
}
