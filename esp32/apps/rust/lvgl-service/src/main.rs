#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

use core::ffi::c_void;
use core::ptr::NonNull;
use esp32os_app::{
    App, BUTTON_CLOSE, EVENT_BUTTON, EVENT_POINTER, Error, IPC_MAX_PAYLOAD, IPC_PEER_EXIT, IPC_REQUEST, Ipc,
    IpcMessage, Result, WAIT_FOREVER,
};
use esp32os_lvgl::{Label, Lvgl, SceneImage, Screen};
use esp32os_lvgl_protocol::{self as wire, DartState, Request, SERVICE_ENDPOINT, ServiceEvent};

esp32os_app::entry!(run);

const INVALID: i32 = -33;
const NO_MEMORY: i32 = -12;
const MAX_SESSIONS: usize = 4;

#[cfg(test)]
mod tests;

#[repr(C)]
struct DartViewState {
    scores: [u16; 6],
    players: u8,
    current: u8,
    multiplier: u8,
    dart_count: u8,
    double_out: u8,
    over: u8,
    darts: [u8; 3],
    doubles: [u8; 3],
    choosing: u8,
    notice: *const u8,
    warning: *const u8,
}

unsafe extern "C" {
    fn hatidart_ui_create(output: *mut *mut c_void) -> i32;
    fn hatidart_ui_destroy(ui: *mut c_void);
    fn hatidart_ui_update(ui: *mut c_void, state: *const DartViewState) -> i32;
    fn hatidart_ui_take_click(ui: *mut c_void, id: *mut u32) -> i32;
}

fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let ipc = app.ipc_with_headless_wait()?;
    ipc.publish(SERVICE_ENDPOINT, 1)?;
    ipc.enable_event_wake()?;

    loop {
        if !ipc.wait_ready(WAIT_FOREVER)? {
            continue;
        }
        let mut data = [0; IPC_MAX_PAYLOAD];
        let message = match ipc.receive(&mut data) {
            Ok(message) => message,
            Err(Error::EMPTY) => continue,
            Err(error) => return Err(error),
        };
        if message.kind != IPC_REQUEST {
            continue;
        }
        let request = match wire::decode_request(&data[..message.length as usize]) {
            Ok(request) => request,
            Err(_) => {
                if reply_status(&ipc, message.peer, message.request_id, INVALID).is_err() {
                    app.log("LVGL service: unable to reply to invalid request")?;
                }
                continue;
            }
        };
        let (kind, title) = match request {
            Request::OpenDart { title } => (UiKind::Dart, title),
            Request::OpenDemo { title } => (UiKind::Demo, title),
            Request::OpenScene { title } => (UiKind::Scene, title),
            _ => {
                if reply_status(&ipc, message.peer, message.request_id, INVALID).is_err() {
                    app.log("LVGL service: unable to reply to unopened client")?;
                }
                continue;
            }
        };

        serve_sessions(app, &ipc, message, kind, title)?;
    }
}

enum Ui<'a> {
    Demo(Label<'a>),
    Dart(DartUi),
    Scene(Scene<'a>),
}

struct Scene<'a> {
    images: SceneImages<'a>,
    frame: Option<SceneImages<'a>>,
}

struct SceneImages<'a> {
    displayed: [Option<SceneImage<'a>>; wire::MAX_SCENE_IMAGES as usize],
    staging: Option<(SceneImage<'a>, i16, i16, u8)>,
    group_slot: Option<u8>,
    group_image: Option<SceneImage<'a>>,
}

impl<'a> SceneImages<'a> {
    fn new() -> Self {
        Self { displayed: core::array::from_fn(|_| None), staging: None, group_slot: None, group_image: None }
    }
}

impl<'a> Scene<'a> {
    fn target(&mut self, staged: bool) -> Option<&mut SceneImages<'a>> {
        if staged { self.frame.as_mut() } else { Some(&mut self.images) }
    }
}

#[derive(Clone, Copy)]
enum UiKind {
    Demo,
    Dart,
    Scene,
}

struct Session<'a> {
    peer: u32,
    touch: bool,
    ui: Ui<'a>,
    screen: Screen<'a>,
    frame: Option<Screen<'a>>,
}

struct Sessions<'a> {
    items: [Option<Session<'a>>; MAX_SESSIONS],
    len: usize,
}

impl<'a> Sessions<'a> {
    fn new() -> Self {
        Self { items: core::array::from_fn(|_| None), len: 0 }
    }

    fn find(&self, peer: u32) -> Option<usize> {
        self.items[..self.len].iter().position(|item| item.as_ref().is_some_and(|session| session.peer == peer))
    }

    fn active(&self) -> Option<&Session<'a>> {
        self.len.checked_sub(1).and_then(|index| self.items[index].as_ref())
    }

    fn open(
        &mut self,
        lvgl: &'a Lvgl<'_>,
        ipc: &Ipc<'_>,
        process: &esp32os_app::Process<'_>,
        peer: u32,
        kind: UiKind,
    ) -> Result<()> {
        if self.len == MAX_SESSIONS || self.find(peer).is_some() {
            return Err(Error::BUSY);
        }
        if lvgl.largest_free() < if matches!(kind, UiKind::Dart) { 80 * 1024 } else { 24 * 1024 } {
            return Err(Error(NO_MEMORY));
        }
        ipc.watch_peer(peer)?;
        let result = self.create(lvgl, peer, kind).and_then(|()| process.window_layer(true));
        if result.is_err() {
            if let Some(index) = self.find(peer) {
                self.remove(ipc, index, false)?;
            } else {
                ipc.unwatch_peer(peer)?;
            }
        }
        result
    }

    fn create(&mut self, lvgl: &'a Lvgl<'_>, peer: u32, kind: UiKind) -> Result<()> {
        let screen = lvgl.screen()?;
        screen.show()?;
        let ui = if matches!(kind, UiKind::Dart) {
            let mut raw = core::ptr::null_mut();
            let status = unsafe { hatidart_ui_create(&mut raw) };
            if status != 0 || raw.is_null() {
                Err(Error(if status != 0 { status } else { NO_MEMORY }))
            } else {
                Ok(Ui::Dart(DartUi(NonNull::new(raw).ok_or(Error::INVALID)?)))
            }
        } else if matches!(kind, UiKind::Demo) {
            lvgl.label(32, 32, "Count: 0").and_then(|label| {
                lvgl.button(32, 84, 220, 60, 2, "Increment")?;
                lvgl.button(32, 156, 220, 60, 1, "Close")?;
                Ok(Ui::Demo(label))
            })
        } else {
            screen.clear_scene().map(|()| Ui::Scene(Scene { images: SceneImages::new(), frame: None }))
        };
        match ui {
            Ok(ui) => {
                self.items[self.len] = Some(Session { peer, touch: false, ui, screen, frame: None });
                self.len += 1;
                Ok(())
            }
            Err(error) => {
                if let Some(previous) = self.active() {
                    previous.screen.show()?;
                }
                Err(error)
            }
        }
    }

    fn remove(&mut self, ipc: &Ipc<'_>, index: usize, exited: bool) -> Result<()> {
        if index + 1 == self.len && index != 0 {
            self.items[index - 1].as_ref().ok_or(Error::INVALID)?.screen.show()?;
        }
        let session = self.items[index].take().ok_or(Error::INVALID)?;
        let peer = session.peer;
        drop(session);
        for i in index..self.len - 1 {
            self.items[i] = self.items[i + 1].take();
        }
        self.len -= 1;
        if !exited {
            match ipc.unwatch_peer(peer) {
                Ok(()) | Err(Error::NO_PEER) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

fn serve_sessions(app: &App<'_>, ipc: &Ipc<'_>, first: IpcMessage, kind: UiKind, title: &str) -> Result<()> {
    let process = match app.process() {
        Ok(process) => process,
        Err(error) => {
            reply_status(ipc, first.peer, first.request_id, error.0)?;
            return Ok(());
        }
    };
    let lvgl = match Lvgl::new(app, title, 0) {
        Ok(lvgl) => lvgl,
        Err(error) => {
            if process.window_layer(false).is_err() {
                app.log("LVGL service: unable to background window after initialization failed")?;
            }
            reply_status(ipc, first.peer, first.request_id, error.0)?;
            return Ok(());
        }
    };
    let outcome = serve_attached(app, ipc, &lvgl, &process, first, kind);
    match (outcome, process.window_layer(false)) {
        (result, Ok(())) => result,
        (result, Err(error)) => {
            app.log("LVGL service: unable to background its window")?;
            Err(result.err().unwrap_or(error))
        }
    }
}

fn serve_attached(
    app: &App<'_>,
    ipc: &Ipc<'_>,
    lvgl: &Lvgl<'_>,
    process: &esp32os_app::Process<'_>,
    first: IpcMessage,
    kind: UiKind,
) -> Result<()> {
    let mut sessions = Sessions::new();
    let result = sessions.open(lvgl, ipc, process, first.peer, kind);
    if reply_status(ipc, first.peer, first.request_id, result.as_ref().err().map_or(0, |error| error.0)).is_err() {
        app.log("LVGL service: failed to reply to opening client")?;
        if let Some(index) = sessions.find(first.peer) {
            sessions.remove(ipc, index, false)?;
        }
        return Ok(());
    }
    if result.is_err() {
        return Ok(());
    }

    let mut pointer_down = false;
    while sessions.len != 0 {
        let event = lvgl.run_once(20)?;
        let touch = event.kind == EVENT_POINTER && event.buttons == 0 && pointer_down;
        if event.kind == EVENT_POINTER {
            pointer_down = event.buttons != 0;
        }
        if event.kind == EVENT_BUTTON && event.value == BUTTON_CLOSE {
            let peer = sessions.active().ok_or(Error::INVALID)?.peer;
            if send_event(ipc, peer, ServiceEvent::Closed).is_err() {
                app.log("LVGL service: failed to notify closing client")?;
            }
            let active = sessions.len - 1;
            sessions.remove(ipc, active, false)?;
            pointer_down = false;
            continue;
        }
        if let Some(active) = sessions.active() {
            let peer = active.peer;
            let event_result = match &active.ui {
                Ui::Demo(_) | Ui::Scene(_) => loop {
                    match lvgl.take_click()? {
                        Some(id) => {
                            if let Err(error) = send_event(ipc, peer, ServiceEvent::Click(id)) {
                                break Err(error);
                            }
                        }
                        None => break Ok(()),
                    }
                },
                Ui::Dart(ui) => loop {
                    let mut id = 0;
                    match unsafe { hatidart_ui_take_click(ui.0.as_ptr(), &mut id) } {
                        0 => break Ok(()),
                        1 => {
                            if let Err(error) = send_event(ipc, peer, ServiceEvent::Click(id)) {
                                break Err(error);
                            }
                        }
                        code => return Err(Error(code)),
                    }
                },
            }
            .and_then(|()| if touch && active.touch { send_event(ipc, peer, ServiceEvent::Touch) } else { Ok(()) });
            if event_result.is_err() {
                app.log("LVGL service: client event delivery failed; closing its session")?;
                if let Some(index) = sessions.find(peer) {
                    sessions.remove(ipc, index, false)?;
                }
                pointer_down = false;
                continue;
            }
        }
        let mut data = [0; IPC_MAX_PAYLOAD];
        let message = match ipc.receive(&mut data) {
            Ok(message) => message,
            Err(Error::EMPTY) => continue,
            Err(error) => return Err(error),
        };
        if message.kind == IPC_PEER_EXIT {
            if let Some(index) = sessions.find(message.peer) {
                sessions.remove(ipc, index, true)?;
                pointer_down = false;
            }
            continue;
        }
        if message.kind != IPC_REQUEST {
            continue;
        }
        let request = match wire::decode_request(&data[..message.length as usize]) {
            Ok(request) => request,
            Err(_) => {
                if reply_status(ipc, message.peer, message.request_id, INVALID).is_err() {
                    app.log("LVGL service: unable to reply to invalid request")?;
                }
                continue;
            }
        };
        let index = sessions.find(message.peer);
        let status = match request {
            Request::OpenDemo { .. } | Request::OpenDart { .. } | Request::OpenScene { .. } => {
                pointer_down = false;
                let kind = match request {
                    Request::OpenDart { .. } => UiKind::Dart,
                    Request::OpenScene { .. } => UiKind::Scene,
                    _ => UiKind::Demo,
                };
                sessions.open(lvgl, ipc, process, message.peer, kind).err().map_or(0, |error| error.0)
            }
            Request::SetDemoCount(count) => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Demo(label), .. }) => {
                    let mut text = [0; 10];
                    label.set_text(count_text(count, &mut text)?).err().map_or(0, |error| error.0)
                }
                _ => INVALID,
            },
            Request::UpdateDart(state) => match index.and_then(|i| sessions.items[i].as_ref()) {
                Some(Session { ui: Ui::Dart(ui), .. }) => apply_dart_state(ui.0, &state),
                _ => INVALID,
            },
            Request::SceneBeginFrame => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), frame, .. })
                    if frame.is_none() && scene.images.staging.is_none() && scene.images.group_slot.is_none() =>
                {
                    if lvgl.largest_free() < 24 * 1024 {
                        NO_MEMORY
                    } else {
                        match lvgl.screen().and_then(|screen| {
                            screen.clear_scene()?;
                            Ok(screen)
                        }) {
                            Ok(screen) => {
                                scene.frame = Some(SceneImages::new());
                                *frame = Some(screen);
                                0
                            }
                            Err(error) => error.0,
                        }
                    }
                }
                _ => INVALID,
            },
            Request::ScenePresentFrame => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), screen, frame, .. })
                    if frame.is_some()
                        && scene
                            .frame
                            .as_ref()
                            .is_some_and(|images| images.staging.is_none() && images.group_slot.is_none()) =>
                {
                    if pointer_down && index == sessions.len.checked_sub(1) {
                        Error::BUSY.0
                    } else {
                        let show = if index == sessions.len.checked_sub(1) {
                            frame.as_ref().ok_or(Error::INVALID)?.show()
                        } else {
                            Ok(())
                        };
                        match show {
                            Ok(()) => {
                                scene.images = scene.frame.take().ok_or(Error::INVALID)?;
                                *screen = frame.take().ok_or(Error::INVALID)?;
                                0
                            }
                            Err(error) => error.0,
                        }
                    }
                }
                _ => INVALID,
            },
            Request::SceneAbortFrame => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), frame, .. }) if frame.is_some() => {
                    scene.frame = None;
                    *frame = None;
                    0
                }
                _ => INVALID,
            },
            Request::SceneClear | Request::SceneClearReleased => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), screen, frame, .. }) => {
                    if frame.is_none()
                        && matches!(request, Request::SceneClearReleased)
                        && pointer_down
                        && index == sessions.len.checked_sub(1)
                    {
                        Error::BUSY.0
                    } else {
                        match scene.target(frame.is_some()) {
                            Some(images) => {
                                *images = SceneImages::new();
                                frame.as_ref().unwrap_or(screen).clear_scene().err().map_or(0, |e| e.0)
                            }
                            None => INVALID,
                        }
                    }
                }
                _ => INVALID,
            },
            Request::SceneClearWidgets => match index.and_then(|i| sessions.items[i].as_ref()) {
                Some(Session { ui: Ui::Scene(_), screen, frame, .. }) => {
                    frame.as_ref().unwrap_or(screen).clear_scene_widgets().err().map_or(0, |e| e.0)
                }
                _ => INVALID,
            },
            Request::SceneEnableTouch => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(_), touch, .. }) => {
                    *touch = true;
                    0
                }
                _ => INVALID,
            },
            Request::SceneGroupBegin { slot, x, y, width, height } => {
                match index.and_then(|i| sessions.items[i].as_mut()) {
                    Some(Session { ui: Ui::Scene(scene), screen, frame, .. }) => match scene.target(frame.is_some()) {
                        Some(images) if images.group_slot.is_none() && images.staging.is_none() => {
                            match frame.as_ref().unwrap_or(screen).begin_group(slot, x, y, width, height) {
                                Ok(()) => {
                                    images.group_slot = Some(slot);
                                    0
                                }
                                Err(error) => error.0,
                            }
                        }
                        _ => INVALID,
                    },
                    _ => INVALID,
                }
            }
            Request::SceneGroupPresent => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), screen, frame, .. }) => match scene.target(frame.is_some()) {
                    Some(images) if images.group_slot.is_some() && images.staging.is_none() => {
                        if frame.is_none() && pointer_down && index == sessions.len.checked_sub(1) {
                            Error::BUSY.0
                        } else {
                            let slot = usize::from(images.group_slot.ok_or(Error::INVALID)?);
                            if slot < images.displayed.len() {
                                images.displayed[slot] = None;
                            }
                            match frame.as_ref().unwrap_or(screen).present_group() {
                                Ok(()) => {
                                    if slot < images.displayed.len() {
                                        images.displayed[slot] = images.group_image.take();
                                    }
                                    images.group_slot = None;
                                    0
                                }
                                Err(error) => error.0,
                            }
                        }
                    }
                    _ => INVALID,
                },
                _ => INVALID,
            },
            Request::SceneGroupAbort => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), screen, frame, .. }) => match scene.target(frame.is_some()) {
                    Some(images) if images.group_slot.is_some() => {
                        images.staging = None;
                        images.group_image = None;
                        match frame.as_ref().unwrap_or(screen).abort_group() {
                            Ok(()) => {
                                images.group_slot = None;
                                0
                            }
                            Err(error) => error.0,
                        }
                    }
                    _ => INVALID,
                },
                _ => INVALID,
            },
            Request::SceneRect { x, y, width, height, radius, color } => {
                match index.and_then(|i| sessions.items[i].as_ref()) {
                    Some(Session { ui: Ui::Scene(_), screen, frame, .. }) => frame
                        .as_ref()
                        .unwrap_or(screen)
                        .scene_rect(x, y, width, height, radius, color)
                        .err()
                        .map_or(0, |e| e.0),
                    _ => INVALID,
                }
            }
            Request::SceneRectBatch(rects) => match index.and_then(|i| sessions.items[i].as_ref()) {
                Some(Session { ui: Ui::Scene(_), screen, frame, .. }) => {
                    frame.as_ref().unwrap_or(screen).scene_rect_batch(rects).err().map_or(0, |e| e.0)
                }
                _ => INVALID,
            },
            Request::SceneLabel { x, y, color, text } => match index.and_then(|i| sessions.items[i].as_ref()) {
                Some(Session { ui: Ui::Scene(_), screen, frame, .. }) => {
                    frame.as_ref().unwrap_or(screen).scene_label(x, y, color, text).err().map_or(0, |e| e.0)
                }
                _ => INVALID,
            },
            Request::SceneLabelBox { bounds, text } => match index.and_then(|i| sessions.items[i].as_ref()) {
                Some(Session { ui: Ui::Scene(_), screen, frame, .. }) => {
                    let bounds = esp32os_lvgl::LabelBox {
                        x: bounds.x,
                        y: bounds.y,
                        width: bounds.width,
                        height: bounds.height,
                        color: bounds.color,
                        font_size: bounds.font_size,
                        alignment: bounds.alignment,
                        center_y: bounds.center_y,
                    };
                    frame.as_ref().unwrap_or(screen).scene_label_box(bounds, text).err().map_or(0, |e| e.0)
                }
                _ => INVALID,
            },
            Request::SceneButton { x, y, width, height, id, color, text } => {
                match index.and_then(|i| sessions.items[i].as_ref()) {
                    Some(Session { ui: Ui::Scene(_), screen, frame, .. }) => frame
                        .as_ref()
                        .unwrap_or(screen)
                        .scene_button(x, y, width, height, id, color, text)
                        .err()
                        .map_or(0, |e| e.0),
                    _ => INVALID,
                }
            }
            Request::ImageBegin { x, y, width, height } | Request::ImageBeginSlot { x, y, width, height, .. } => {
                match index.and_then(|i| sessions.items[i].as_mut()) {
                    Some(Session { ui: Ui::Scene(scene), frame, .. }) => match lvgl.image(width, height) {
                        Ok(image) => {
                            let slot = if let Request::ImageBeginSlot { slot, .. } = request { slot } else { 0 };
                            match scene.target(frame.is_some()) {
                                Some(images) if images.group_slot.is_none() || images.group_slot == Some(slot) => {
                                    images.staging = Some((image, x, y, slot));
                                    0
                                }
                                _ => INVALID,
                            }
                        }
                        Err(error) => error.0,
                    },
                    _ => INVALID,
                }
            }
            Request::ImageWrite { offset, bytes } => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), frame, .. }) => {
                    match scene.target(frame.is_some()).and_then(|images| images.staging.as_mut()) {
                        Some((image, _, _, _)) => image.write(offset, bytes).err().map_or(0, |e| e.0),
                        None => INVALID,
                    }
                }
                _ => INVALID,
            },
            Request::ImageCommit => match index.and_then(|i| sessions.items[i].as_mut()) {
                Some(Session { ui: Ui::Scene(scene), screen, frame, .. }) => match scene.target(frame.is_some()) {
                    Some(images) => match images.staging.as_mut() {
                        Some((image, x, y, _)) => match image.show(frame.as_ref().unwrap_or(screen), *x, *y) {
                            Ok(()) => {
                                let (image, _, _, slot) = images.staging.take().ok_or(Error::INVALID)?;
                                if images.group_slot.is_some() {
                                    images.group_image = Some(image);
                                } else {
                                    images.displayed[usize::from(slot)] = Some(image);
                                }
                                0
                            }
                            Err(error) => error.0,
                        },
                        None => INVALID,
                    },
                    None => INVALID,
                },
                _ => INVALID,
            },
            Request::Close if index.is_some() => {
                if reply_status(ipc, message.peer, message.request_id, 0).is_err() {
                    app.log("LVGL service: unable to acknowledge client close")?;
                }
                sessions.remove(ipc, index.ok_or(Error::INVALID)?, false)?;
                pointer_down = false;
                continue;
            }
            Request::Close => INVALID,
        };
        if reply_status(ipc, message.peer, message.request_id, status).is_err() {
            app.log("LVGL service: client reply failed; closing its session")?;
            if let Some(index) = sessions.find(message.peer) {
                sessions.remove(ipc, index, false)?;
                pointer_down = false;
            }
        }
    }
    Ok(())
}

struct DartUi(NonNull<c_void>);

impl Drop for DartUi {
    fn drop(&mut self) {
        unsafe { hatidart_ui_destroy(self.0.as_ptr()) };
    }
}

fn apply_dart_state(ui: NonNull<c_void>, state: &DartState<'_>) -> i32 {
    let mut notice = [0; wire::MAX_STATUS_TEXT_BYTES + 1];
    let mut warning = [0; wire::MAX_STATUS_TEXT_BYTES + 1];
    notice[..state.notice.len()].copy_from_slice(state.notice.as_bytes());
    warning[..state.warning.len()].copy_from_slice(state.warning.as_bytes());
    let view = DartViewState {
        scores: state.scores,
        players: state.players,
        current: state.current,
        multiplier: state.multiplier,
        dart_count: state.dart_count,
        double_out: u8::from(state.double_out),
        over: u8::from(state.over),
        darts: state.darts,
        doubles: state.doubles.map(u8::from),
        choosing: u8::from(state.choosing),
        notice: notice.as_ptr(),
        warning: warning.as_ptr(),
    };
    unsafe { hatidart_ui_update(ui.as_ptr(), &view) }
}

fn reply_status(ipc: &Ipc<'_>, peer: u32, request_id: u32, status: i32) -> Result<()> {
    let mut data = [0; 4];
    let reply = wire::encode_reply(&mut data, status).map_err(|_| Error::INVALID)?;
    ipc.reply(peer, request_id, reply)
}

fn send_event(ipc: &Ipc<'_>, peer: u32, event: ServiceEvent) -> Result<()> {
    let mut data = [0; 5];
    let event = wire::encode_event(&mut data, event).map_err(|_| Error::INVALID)?;
    ipc.event(peer, event)
}

fn count_text(count: u32, buffer: &mut [u8; 10]) -> Result<&str> {
    let mut offset = buffer.len();
    let mut value = count;
    loop {
        offset -= 1;
        buffer[offset] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    core::str::from_utf8(&buffer[offset..]).map_err(|_| Error::INVALID)
}
