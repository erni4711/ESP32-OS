//! Native IPC adapter for the experimental HATi document client.
#![no_std]

use esp32os_app::{App, ClockWithSleep, Error, Event, IPC_FAILURE, IPC_REPLY, Ipc, IpcMessage};
pub use esp32os_lvgl_protocol::LabelBox as LvglLabelBox;
pub use esp32os_lvgl_protocol::{MAX_RECT_BATCH as LVGL_MAX_RECT_BATCH, PointerPhase, Rect as LvglRect};
pub use esp32os_lvgl_protocol::SCENE_ROOT as LVGL_SCENE_ROOT;
pub use esp32os_lvgl_protocol::{CONTROL_ARC, CONTROL_SLIDER, ControlPreview, ValueControl};
pub use esp32os_lvgl_protocol::{FEEDBACK_ARC, FEEDBACK_IGNORE, FEEDBACK_RECT, FEEDBACK_SLIDER};
use hati_core::document_client::Transport;

/// Dispatch other events while a document exchange is pending. Implementations
/// must not recursively receive IPC or start another exchange on this endpoint.
pub trait Events {
    fn ui(&mut self, event: Event) -> Result<(), Error>;
    fn ipc(&mut self, message: IpcMessage, data: &[u8]) -> Result<(), Error>;
}

#[derive(Debug)]
pub struct ExchangeError {
    pub cause: Error,
    /// Cancellation can fail if the request has already finished or the
    /// endpoint has gone away. It must not be hidden from the caller.
    pub cancellation: Option<Error>,
}

/// Owns the request-ID sequence for one published endpoint. No other request
/// producer may use IDs from this sequence or receive its messages.
pub struct DocumentTransport<'a, E> {
    app: &'a App<'a>,
    ipc: Ipc<'a>,
    fast_wait: Option<Ipc<'a>>,
    clock: ClockWithSleep<'a>,
    peer: u32,
    next_id: u32,
    timeout_ms: u32,
    lvgl_timeout_ms: u32,
    events: E,
}

impl<'a, E: Events> DocumentTransport<'a, E> {
    /// The caller must publish an endpoint before constructing this adapter.
    pub fn new(app: &'a App<'a>, peer: u32, first_id: u32, timeout_ms: u32, events: E) -> Result<Self, Error> {
        if peer == 0 || first_id == 0 || !(1..=60_000).contains(&timeout_ms) {
            return Err(Error::INVALID);
        }
        Ok(Self {
            app,
            ipc: app.ipc()?,
            fast_wait: None,
            clock: app.clock_with_sleep()?,
            peer,
            next_id: first_id,
            timeout_ms,
            lvgl_timeout_ms: timeout_ms,
            events,
        })
    }

    /// Set a separate bounded deadline for shared-LVGL scene requests.
    pub fn set_lvgl_timeout(&mut self, timeout_ms: u32) -> Result<(), Error> {
        if !(1..=60_000).contains(&timeout_ms) {
            return Err(Error::INVALID);
        }
        self.lvgl_timeout_ms = timeout_ms;
        Ok(())
    }

    /// Wake promptly for IPC replies while still checking UI events at least
    /// every 10 ms. The caller must already have published its endpoint.
    pub fn enable_fast_wait(&mut self) -> Result<(), Error> {
        if self.fast_wait.is_none() {
            let ipc = self.app.ipc_with_headless_wait()?;
            ipc.enable_event_wake()?;
            self.fast_wait = Some(ipc);
        }
        Ok(())
    }

    /// Discover or launch LVGL and watch it on this already-published endpoint.
    /// Install the returned peer in the event handler before opening a scene.
    pub fn watch_lvgl_service(&self) -> Result<u32, Error> {
        let ipc = self.app.ipc_with_headless_wait()?;
        let peer = esp32os_lvgl_remote::SharedLvgl::find_or_start_service(self.app, &ipc)?;
        ipc.watch_peer(peer)?;
        Ok(peer)
    }

    pub fn unwatch_lvgl_service(&self, peer: u32) -> Result<(), Error> {
        match self.app.ipc_with_headless_wait()?.unwatch_peer(peer) {
            Err(Error::NO_PEER) => Ok(()),
            result => result,
        }
    }

    pub fn into_events(self) -> E {
        self.events
    }

    pub fn events(&self) -> &E {
        &self.events
    }

    pub fn events_mut(&mut self) -> &mut E {
        &mut self.events
    }

    /// Dispatch one unsolicited message when no exchange is in progress.
    pub fn dispatch_one(&mut self) -> Result<bool, Error> {
        let mut data = [0; esp32os_app::IPC_MAX_PAYLOAD];
        match self.ipc.receive(&mut data) {
            Ok(message) => {
                self.events.ipc(message, &data[..message.length as usize])?;
                Ok(true)
            }
            Err(Error::EMPTY) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Preserve this sequence when replacing the peer transport on one endpoint.
    pub fn next_request_id(&self) -> u32 {
        self.next_id
    }

    fn fail(&self, cause: Error, id: u32) -> ExchangeError {
        ExchangeError { cause, cancellation: self.ipc.cancel(id).err() }
    }

    /// Exchange with another peer while retaining this endpoint's request-ID
    /// sequence and dispatching unrelated messages through the same handler.
    pub fn exchange_with_peer(
        &mut self,
        peer: u32,
        request: &[u8],
        response: &mut [u8],
    ) -> Result<usize, ExchangeError> {
        self.exchange_with_peer_timeout(peer, request, response, self.timeout_ms)
    }

    fn exchange_with_peer_timeout(
        &mut self,
        peer: u32,
        request: &[u8],
        response: &mut [u8],
        timeout_ms: u32,
    ) -> Result<usize, ExchangeError> {
        let id = self.next_id;
        let result = self.exchange_inner(peer, request, response, timeout_ms);
        // [DEBUG-26touch] Temporary device probe; no request payload is persisted.
        if let Err(error) = &result
            && error.cause == Error::TIMEOUT
        {
            let words = [
                peer, id, request.first().copied().map_or(u32::MAX, u32::from),
                error.cause.0 as u32, error.cancellation.map_or(0, |error| error.0 as u32),
            ];
            let mut record = [0; 24];
            record[..4].copy_from_slice(b"IPT1");
            for (chunk, word) in record[4..].chunks_exact_mut(4).zip(words) {
                chunk.copy_from_slice(&word.to_le_bytes());
            }
            self.app.log("[DEBUG-26touch] IPC timeout; writing ipc-diagnostic.bin")
                .map_err(|cause| ExchangeError { cause, cancellation: None })?;
            if self.app.file_write("ipc-diagnostic.bin", &record) != Ok(record.len()) {
                self.app.log("[DEBUG-26touch] Failed to save timeout diagnostic; retaining original timeout")
                    .map_err(|cause| ExchangeError { cause, cancellation: None })?;
            }
        }
        result
    }

    fn exchange_inner(
        &mut self,
        peer: u32,
        request: &[u8],
        response: &mut [u8],
        timeout_ms: u32,
    ) -> Result<usize, ExchangeError> {
        if peer == 0 || response.len() < esp32os_app::IPC_MAX_PAYLOAD || self.next_id == 0 {
            return Err(ExchangeError { cause: Error::INVALID, cancellation: None });
        }

        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        let deadline = self.clock.monotonic_ns().saturating_add(u64::from(timeout_ms) * 1_000_000);
        self.ipc
            .request(peer, id, timeout_ms, request)
            .map_err(|cause| ExchangeError { cause, cancellation: None })?;

        loop {
            match self.ipc.receive(&mut response[..esp32os_app::IPC_MAX_PAYLOAD]) {
                Ok(message)
                    if message.peer == peer
                        && message.request_id == id
                        && matches!(message.kind, IPC_REPLY | IPC_FAILURE) =>
                {
                    if message.kind == IPC_FAILURE {
                        return Err(ExchangeError {
                            cause: if message.status < 0 && message.length == 0 {
                                Error(message.status)
                            } else {
                                Error::INVALID
                            },
                            cancellation: None,
                        });
                    }
                    return if message.status == 0 {
                        Ok(message.length as usize)
                    } else {
                        Err(ExchangeError { cause: Error::INVALID, cancellation: None })
                    };
                }
                Ok(message) => {
                    if let Err(cause) = self.events.ipc(message, &response[..message.length as usize]) {
                        return Err(self.fail(cause, id));
                    }
                }
                Err(Error::EMPTY) => {}
                Err(cause) => return Err(self.fail(cause, id)),
            }
            if self.clock.monotonic_ns() >= deadline {
                return Err(self.fail(Error::TIMEOUT, id));
            }
            let event = self.app.event(0).map_err(|cause| self.fail(cause, id))?;
            if event.kind != esp32os_app::EVENT_TIMEOUT {
                self.events.ui(event).map_err(|cause| self.fail(cause, id))?;
            }
            if let Some(ipc) = self.fast_wait.as_ref() {
                ipc.wait_ready(10).map_err(|cause| self.fail(cause, id))?;
            } else {
                self.clock.sleep_ms(10).map_err(|cause| self.fail(cause, id))?;
            }
        }
    }
}

impl<E: Events> Transport for DocumentTransport<'_, E> {
    type Error = ExchangeError;

    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> Result<usize, Self::Error> {
        self.exchange_with_peer(self.peer, request, response)
    }
}

/// An LVGL scene sharing the published endpoint owned by `DocumentTransport`.
/// The transport's event handler remains responsible for LVGL events and
/// peer-exit notifications; it must not start a nested exchange.
pub struct LvglScene {
    peer: u32,
}

/// Convert an unsolicited message from the watched LVGL service into an app
/// button or pointer event. Returns `None` for messages from other peers.
pub fn lvgl_event(peer: u32, message: IpcMessage, data: &[u8]) -> Result<Option<Event>, Error> {
    if peer == 0 {
        return Err(Error::INVALID);
    }
    if message.peer != peer {
        return Ok(None);
    }
    if message.kind == esp32os_app::IPC_PEER_EXIT {
        return Err(Error::PEER_GONE);
    }
    if message.kind != esp32os_app::IPC_EVENT || message.status != 0 || message.length as usize != data.len() {
        return Err(Error::INVALID);
    }
    let event = match esp32os_lvgl_protocol::decode_event(data).map_err(|_| Error::INVALID)? {
        esp32os_lvgl_protocol::ServiceEvent::Click(value) => {
            Event { kind: esp32os_app::EVENT_BUTTON, value, ..Event::default() }
        }
        esp32os_lvgl_protocol::ServiceEvent::Closed => {
            Event { kind: esp32os_app::EVENT_BUTTON, value: esp32os_app::BUTTON_CLOSE, ..Event::default() }
        }
        esp32os_lvgl_protocol::ServiceEvent::Touch => {
            Event { kind: esp32os_app::EVENT_POINTER, buttons: 1, ..Event::default() }
        }
        esp32os_lvgl_protocol::ServiceEvent::Pointer { phase, x, y, buttons } => {
            Event { kind: esp32os_app::EVENT_POINTER, value: phase as u32, x, y, buttons }
        }
    };
    Ok(Some(event))
}

impl LvglScene {
    /// The caller discovers and watches the service before opening the scene.
    pub fn open<E: Events>(
        transport: &mut DocumentTransport<'_, E>,
        peer: u32,
        title: &str,
    ) -> Result<Self, ExchangeError> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let request = esp32os_lvgl_protocol::encode_open_scene(&mut bytes, title).map_err(|_| invalid_exchange())?;
        transport.enable_fast_wait().map_err(|cause| ExchangeError { cause, cancellation: None })?;
        lvgl_exchange(transport, peer, request)?;
        Ok(Self { peer })
    }

    pub fn dimensions<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(u32, u32), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_size(&mut bytes).map_err(|_| invalid_exchange())?;
        let status = lvgl_exchange_status(transport, self.peer, request)?;
        if status < 0 {
            return Err(ExchangeError { cause: Error(status), cancellation: None });
        }
        let width = (status as u32) >> 16;
        let height = (status as u32) & 0xFFFF;
        if width == 0 || height == 0 || height > 32767 { return Err(invalid_exchange()); }
        Ok((width, height))
    }

    pub fn clear<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_clear(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn clear_released<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_clear_released(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn begin_frame<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_begin_frame(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn present_frame<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_present_frame(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn abort_frame<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_abort_frame(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn clear_widgets<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_clear_widgets(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn enable_touch<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_enable_touch(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    /// Subscribe to screen-coordinate pointer events. `Event::value` carries
    /// [`PointerPhase`]; clicks and legacy touch are unchanged.
    pub fn pointer_events<E: Events>(
        &self, transport: &mut DocumentTransport<'_, E>, enabled: bool,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 2];
        let request =
            esp32os_lvgl_protocol::encode_scene_pointer_events(&mut bytes, enabled).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn value_control<E: Events>(
        &self, transport: &mut DocumentTransport<'_, E>, control: ValueControl,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 20];
        let request = esp32os_lvgl_protocol::encode_scene_value_control(&mut bytes, control)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn feedback<E: Events>(
        &self, transport: &mut DocumentTransport<'_, E>, kind: u8, x: i16, y: i16, width: u16, height: u16,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 10];
        let request = esp32os_lvgl_protocol::encode_scene_feedback(&mut bytes, kind, x, y, width, height)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn control_preview<E: Events>(
        &self, transport: &mut DocumentTransport<'_, E>, preview: ControlPreview<'_>,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 268];
        let request = esp32os_lvgl_protocol::encode_scene_control_preview(&mut bytes, preview)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    /// Change one existing label without replacing objects during a held touch.
    pub fn label_text<E: Events>(
        &self, transport: &mut DocumentTransport<'_, E>, slot: u8, x: i16, y: i16, text: &str,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 262];
        let request = esp32os_lvgl_protocol::encode_scene_label_text(&mut bytes, slot, x, y, text)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn rect<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
        radius: u16,
        color: u32,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 15];
        let request = esp32os_lvgl_protocol::encode_scene_rect(&mut bytes, x, y, width, height, radius, color)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn rect_batch<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        rects: &[esp32os_lvgl_protocol::Rect],
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1 + esp32os_lvgl_protocol::MAX_RECT_BATCH * esp32os_lvgl_protocol::RECT_BYTES];
        let request =
            esp32os_lvgl_protocol::encode_scene_rect_batch(&mut bytes, rects).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn begin_group<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        slot: u8,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 10];
        let request = esp32os_lvgl_protocol::encode_scene_group_begin(&mut bytes, slot, x, y, width, height)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn present_group<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_group_present(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn abort_group<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_scene_group_abort(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn label<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        x: i16,
        y: i16,
        color: u32,
        text: &str,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let request =
            esp32os_lvgl_protocol::encode_scene_label(&mut bytes, x, y, color, text).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn label_box<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        bounds: LvglLabelBox,
        text: &str,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let request =
            esp32os_lvgl_protocol::encode_scene_label_box(&mut bytes, bounds, text).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn button<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
        id: u32,
        color: u32,
        text: &str,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let request = esp32os_lvgl_protocol::encode_scene_button(&mut bytes, x, y, width, height, id, color, text)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn image_begin<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 9];
        let request = esp32os_lvgl_protocol::encode_image_begin(&mut bytes, x, y, width, height)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn image_write<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        offset: u32,
        pixels: &[u8],
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let request =
            esp32os_lvgl_protocol::encode_image_write(&mut bytes, offset, pixels).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn image_begin_slot<E: Events>(
        &self,
        transport: &mut DocumentTransport<'_, E>,
        slot: u8,
        x: i16,
        y: i16,
        width: u16,
        height: u16,
    ) -> Result<(), ExchangeError> {
        let mut bytes = [0; 10];
        let request = esp32os_lvgl_protocol::encode_image_begin_slot(&mut bytes, slot, x, y, width, height)
            .map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn image_commit<E: Events>(&self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_image_commit(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }

    pub fn close<E: Events>(self, transport: &mut DocumentTransport<'_, E>) -> Result<(), ExchangeError> {
        let mut bytes = [0; 1];
        let request = esp32os_lvgl_protocol::encode_close(&mut bytes).map_err(|_| invalid_exchange())?;
        lvgl_exchange(transport, self.peer, request)
    }
}

fn invalid_exchange() -> ExchangeError {
    ExchangeError { cause: Error::INVALID, cancellation: None }
}

fn lvgl_exchange<E: Events>(
    transport: &mut DocumentTransport<'_, E>,
    peer: u32,
    request: &[u8],
) -> Result<(), ExchangeError> {
    let status = lvgl_exchange_status(transport, peer, request)?;
    if status == 0 { Ok(()) } else { Err(ExchangeError { cause: Error(status), cancellation: None }) }
}

fn lvgl_exchange_status<E: Events>(
    transport: &mut DocumentTransport<'_, E>,
    peer: u32,
    request: &[u8],
) -> Result<i32, ExchangeError> {
    let mut response = [0; esp32os_app::IPC_MAX_PAYLOAD];
    let length = transport.exchange_with_peer_timeout(peer, request, &mut response, transport.lvgl_timeout_ms)?;
    esp32os_lvgl_protocol::decode_reply(&response[..length]).map_err(|_| invalid_exchange())
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    extern crate std;

    use super::*;
    use alloc::collections::{BTreeMap, VecDeque};
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use core::ffi::c_void;
    use esp32os_app::raw::{self, DiscoveryExtension, FontExtension};
    use hati_core::document_client::{Client, Failure};
    use hati_core::document_dispatch::{self, Fault};
    use hati_core::document_service::{Document, Service};
    use hati_core::document_wire;
    use hati_core::documents::Storage;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);
    impl Storage for Memory {
        type Error = ();
        fn read_bounded(&self, name: &str, _: usize) -> Result<Option<Vec<u8>>, ()> {
            Ok(self.0.lock().unwrap().get(name).cloned())
        }
        fn replace(&self, name: &str, data: &[u8]) -> Result<(), ()> {
            self.0.lock().unwrap().insert(name.to_string(), data.to_vec());
            Ok(())
        }
    }

    #[derive(Default)]
    struct Settings(Mutex<Option<Vec<u8>>>);
    impl hati_core::service_settings::Store for Settings {
        type Error = ();
        fn read_home_assistant(&self, out: &mut [u8]) -> Result<Option<usize>, ()> {
            let value = self.0.lock().unwrap();
            let Some(value) = value.as_ref() else { return Ok(None) };
            if value.len() > out.len() {
                return Err(());
            }
            out[..value.len()].copy_from_slice(value);
            Ok(Some(value.len()))
        }
        fn write_home_assistant(&self, value: &[u8]) -> Result<(), ()> {
            *self.0.lock().unwrap() = Some(value.to_vec());
            Ok(())
        }
    }

    struct Mock {
        service: Service<Memory>,
        settings: Settings,
        queue: VecDeque<(IpcMessage, Vec<u8>)>,
        pending: u32,
        now: u64,
        drop_commit: bool,
        ui_pending: bool,
        cancelled: u32,
        scene_requests: Vec<Vec<u8>>,
        defer_next: bool,
        defer_delay_ms: u32,
        deferred_ready: u64,
        deferred: Option<(IpcMessage, Vec<u8>)>,
        last_scene_timeout: u32,
        fail_scene_peer: bool,
        fast_waits: usize,
        sleep_calls: usize,
        watched_lvgl: bool,
    }
    static MOCK: Mutex<Option<Mock>> = Mutex::new(None);

    unsafe extern "C" fn request(peer: u32, id: u32, timeout_ms: u32, data: *const u8, len: u32) -> i32 {
        let frame = unsafe { core::slice::from_raw_parts(data, len as usize) };
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        if peer == 73 {
            assert!(esp32os_lvgl_protocol::decode_request(frame).is_ok());
            state.scene_requests.push(frame.to_vec());
            state.last_scene_timeout = timeout_ms;
            state.pending = id;
            if core::mem::take(&mut state.fail_scene_peer) {
                state.queue.push_back((
                    IpcMessage { kind: IPC_FAILURE, peer, request_id: id, status: Error::PEER_GONE.0, length: 0 },
                    Vec::new(),
                ));
                return 0;
            }
            let mut response = [0; 4];
            let reply = esp32os_lvgl_protocol::encode_reply(&mut response, 0).unwrap();
            let reply = (
                IpcMessage { kind: IPC_REPLY, peer, request_id: id, status: 0, length: reply.len() as u32 },
                reply.to_vec(),
            );
            if core::mem::take(&mut state.defer_next) {
                state.deferred_ready = state.now + u64::from(state.defer_delay_ms) * 1_000_000;
                state.deferred = Some(reply);
            } else {
                state.queue.push_back(reply);
            }
            return 0;
        }
        let mut output = [0; 2048];
        let size = if matches!(frame.get(1), Some(&32 | &33)) {
            match hati_core::service_settings::dispatch(&state.settings, frame, &mut output) {
                Ok(size) => size,
                Err(hati_core::service_settings::Error::Invalid(detail)) => {
                    document_wire::encode_response(&mut output, frame[1], -33, detail.as_bytes()).unwrap()
                }
                Err(_) => return -33,
            }
        } else {
            match document_dispatch::dispatch(&mut state.service, 17, state.now, frame, &mut output) {
                Ok(size) => size,
                Err(Fault::Service { op, error }) => {
                    let status = if matches!(error, hati_core::document_service::Error::NotFound) { -5 } else { -33 };
                    document_wire::encode_response(&mut output, op, status, &[]).unwrap()
                }
                Err(_) => return -33,
            }
        };
        state.pending = id;
        if !(state.drop_commit && frame[1] == 5) {
            state.queue.push_back((
                IpcMessage { kind: IPC_REPLY, peer, request_id: id, status: 0, length: size as u32 },
                output[..size].to_vec(),
            ));
        }
        0
    }
    unsafe extern "C" fn receive(info: *mut IpcMessage, out: *mut u8, cap: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        let Some((message, data)) = state.queue.pop_front() else { return -40 };
        if data.len() > cap as usize {
            return -37;
        }
        unsafe {
            info.write(message);
            core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
        }
        if matches!(message.kind, IPC_REPLY | IPC_FAILURE) {
            state.pending = 0;
        }
        0
    }
    unsafe extern "C" fn cancel(id: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        if state.pending != id {
            return -36;
        }
        state.pending = 0;
        state.deferred = None;
        state.cancelled += 1;
        0
    }
    unsafe extern "C" fn unsupported_publish(_: *const u8, _: u32, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn unsupported_unpublish() -> i32 {
        -34
    }
    unsafe extern "C" fn unsupported_discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 {
        -34
    }
    unsafe extern "C" fn unsupported_reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn unsupported_event(_: u32, _: *const u8, _: u32) -> i32 {
        -34
    }
    static IPC: raw::IpcV1 = raw::IpcV1 {
        version: 1,
        struct_size: core::mem::size_of::<raw::IpcV1>() as u32,
        publish: unsupported_publish,
        unpublish: unsupported_unpublish,
        discover: unsupported_discover,
        request,
        reply: unsupported_reply,
        event: unsupported_event,
        receive,
        cancel,
    };
    unsafe extern "C" fn discover_v4(name: *const u8, len: u32, version: u32, peer: *mut u32) -> i32 {
        let name = unsafe { core::slice::from_raw_parts(name, len as usize) };
        if name != esp32os_lvgl_protocol::SERVICE_ENDPOINT.as_bytes() || version != 1 {
            return -36;
        }
        unsafe { peer.write(73) };
        0
    }
    unsafe extern "C" fn watch_v4(peer: u32) -> i32 {
        if peer != 73 {
            return -36;
        }
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        if state.watched_lvgl {
            return Error::BUSY.0;
        }
        state.watched_lvgl = true;
        0
    }
    unsafe extern "C" fn unwatch_v4(peer: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        if peer != 73 || !state.watched_lvgl {
            return Error::NO_PEER.0;
        }
        state.watched_lvgl = false;
        0
    }
    unsafe extern "C" fn enable_wake() -> i32 {
        0
    }
    unsafe extern "C" fn wait_ready(timeout_ms: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        state.fast_waits += 1;
        if state.deferred.is_some() && state.defer_delay_ms == 0 {
            let reply = state.deferred.take().unwrap();
            state.now += 1_000_000;
            state.queue.push_back(reply);
            1
        } else {
            state.now += u64::from(timeout_ms) * 1_000_000;
            if state.deferred.is_some() && state.now >= state.deferred_ready {
                state.queue.push_back(state.deferred.take().unwrap());
                1
            } else {
                0
            }
        }
    }
    static IPC_V4: raw::IpcV4 = raw::IpcV4 {
        base: raw::IpcV3 {
            base: raw::IpcV2 {
                base: raw::IpcV1 {
                    version: 4,
                    struct_size: core::mem::size_of::<raw::IpcV4>() as u32,
                    publish: unsupported_publish,
                    unpublish: unsupported_unpublish,
                    discover: discover_v4,
                    request,
                    reply: unsupported_reply,
                    event: unsupported_event,
                    receive,
                    cancel,
                },
                watch: watch_v4,
                unwatch: unwatch_v4,
            },
            enable_event_wake: enable_wake,
        },
        wait_ready,
    };
    unsafe extern "C" fn monotonic_ns() -> u64 {
        MOCK.lock().unwrap().as_ref().unwrap().now
    }
    unsafe extern "C" fn sleep_ms(ms: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        state.now += u64::from(ms) * 1_000_000;
        state.sleep_calls += 1;
        if state.deferred.is_some() && state.now >= state.deferred_ready {
            state.queue.push_back(state.deferred.take().unwrap());
        }
        0
    }
    static CLOCK: raw::ClockV2 =
        raw::ClockV2 { version: 2, struct_size: core::mem::size_of::<raw::ClockV2>() as u32, monotonic_ns, sleep_ms };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let pointer = match (id, version) {
            (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC).cast(),
            (esp32os_app::CAP_IPC, 4) => core::ptr::from_ref(&IPC_V4).cast(),
            (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK).cast(),
            _ => return -34,
        };
        unsafe {
            out.write(pointer);
        }
        0
    }
    unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn redraw(_: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn event(_: u32, out: *mut Event) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        let kind = if core::mem::take(&mut state.ui_pending) { 3 } else { 0 };
        unsafe {
            out.write(Event { kind, ..Event::default() });
        }
        0
    }
    unsafe extern "C" fn file_read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn file_write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
        core::ptr::null_mut()
    }
    unsafe extern "C" fn free(_: *mut c_void) -> i32 {
        -34
    }
    unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
        -34
    }
    unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
        -34
    }
    unsafe extern "C" fn font_free(_: *mut c_void) {}

    #[derive(Default)]
    struct Seen {
        ui: usize,
        ipc: usize,
    }
    impl Events for Seen {
        fn ui(&mut self, _: Event) -> Result<(), Error> {
            self.ui += 1;
            Ok(())
        }
        fn ipc(&mut self, message: IpcMessage, data: &[u8]) -> Result<(), Error> {
            assert_eq!(message.kind, esp32os_app::IPC_EVENT);
            assert_eq!(data, b"event");
            self.ipc += 1;
            Ok(())
        }
    }

    struct CancelOnUi;
    impl Events for CancelOnUi {
        fn ui(&mut self, _: Event) -> Result<(), Error> {
            Err(Error::CANCELLED)
        }
        fn ipc(&mut self, _: IpcMessage, _: &[u8]) -> Result<(), Error> {
            Ok(())
        }
    }

    #[test]
    fn client_uses_sdk_ipc_and_handles_events_and_lost_commit() {
        let memory = Memory::default();
        let mut queue = VecDeque::new();
        queue.push_back((
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 91, request_id: 0, status: 0, length: 5 },
            b"event".to_vec(),
        ));
        *MOCK.lock().unwrap() = Some(Mock {
            service: Service::new(memory),
            settings: Settings::default(),
            queue,
            pending: 0,
            now: 0,
            drop_commit: false,
            ui_pending: true,
            cancelled: 0,
            scene_requests: Vec::new(),
            defer_next: false,
            defer_delay_ms: 0,
            deferred_ready: 0,
            deferred: None,
            last_scene_timeout: 0,
            fail_scene_peer: false,
            fast_waits: 0,
            sleep_calls: 0,
            watched_lvgl: false,
        });
        let api = DiscoveryExtension {
            font: FontExtension {
                base: raw::Api {
                    abi_version: 1,
                    struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
                    window,
                    redraw,
                    rectangle,
                    text,
                    button,
                    event,
                    file_read,
                    file_write,
                    alloc,
                    free,
                    log,
                },
                font_load,
                font_draw,
                font_free,
            },
            get_interface: interface,
        };
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        let transport = DocumentTransport::new(&app, 42, 1, 25, Seen::default()).unwrap();
        let mut client = Client::new(transport);
        client.write(Document::Grid(0), br#"[{"type":3}]"#).unwrap();
        assert_eq!(client.read(Document::Grid(0)).unwrap(), br#"[{"type":3}]"#);
        MOCK.lock().unwrap().as_mut().unwrap().drop_commit = true;
        let failure = client.write(Document::Grid(0), br#"[{"type":4}]"#).unwrap_err();
        assert!(failure.commit_uncertain);
        assert!(matches!(
            failure.failure,
            Failure::Transport(ExchangeError { cause: Error::TIMEOUT, cancellation: None })
        ));
        assert_eq!(MOCK.lock().unwrap().as_ref().unwrap().cancelled, 1);
        MOCK.lock().unwrap().as_mut().unwrap().drop_commit = false;
        assert_eq!(client.read(Document::Grid(0)).unwrap(), br#"[{"type":4}]"#);
        let mut transport = client.into_transport();
        let next_id = transport.next_request_id();
        MOCK.lock().unwrap().as_mut().unwrap().queue.push_back((
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 91, request_id: 0, status: 0, length: 5 },
            b"event".to_vec(),
        ));
        let mut response = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let mut request = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let request = esp32os_lvgl_protocol::encode_open(&mut request, false, "Panel").unwrap();
        let length = transport.exchange_with_peer(73, request, &mut response).unwrap();
        assert_eq!(esp32os_lvgl_protocol::decode_reply(&response[..length]), Ok(0));
        assert_eq!(transport.next_request_id(), next_id + 1);
        let (before, sleep_calls) = {
            let mut state = MOCK.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.defer_next = true;
            (state.now, state.sleep_calls)
        };
        let lvgl_peer = transport.watch_lvgl_service().unwrap();
        assert_eq!(lvgl_peer, 73);
        assert_eq!(transport.watch_lvgl_service(), Err(Error::BUSY));
        let scene = LvglScene::open(&mut transport, lvgl_peer, "Panel").unwrap();
        {
            let state = MOCK.lock().unwrap();
            let state = state.as_ref().unwrap();
            assert_eq!(state.fast_waits, 1);
            assert_eq!(state.sleep_calls, sleep_calls);
            assert_eq!(state.now - before, 1_000_000);
        }
        scene.label(&mut transport, 10, 20, 0xffffff, "Kitchen").unwrap();
        scene.button(&mut transport, 10, 40, 80, 32, 7, 0x112233, "Light").unwrap();
        scene.image_begin(&mut transport, 0, 0, 2, 1).unwrap();
        scene.image_write(&mut transport, 0, &[0, 0xf8, 0xe0, 7]).unwrap();
        scene.image_commit(&mut transport).unwrap();
        scene.clear(&mut transport).unwrap();
        scene.rect(&mut transport, -2, 4, 80, 40, 8, 0x123456).unwrap();
        scene.pointer_events(&mut transport, true).unwrap();
        scene.pointer_events(&mut transport, false).unwrap();
        scene.close(&mut transport).unwrap();
        transport.unwatch_lvgl_service(lvgl_peer).unwrap();
        assert!(!MOCK.lock().unwrap().as_ref().unwrap().watched_lvgl);
        let mut event_bytes = [0; 5];
        let event =
            esp32os_lvgl_protocol::encode_event(&mut event_bytes, esp32os_lvgl_protocol::ServiceEvent::Click(7))
                .unwrap();
        let message = IpcMessage {
            kind: esp32os_app::IPC_EVENT,
            peer: lvgl_peer,
            length: event.len() as u32,
            ..IpcMessage::default()
        };
        assert_eq!(lvgl_event(lvgl_peer, message, event).unwrap().unwrap().value, 7);
        assert_eq!(lvgl_event(42, message, event).unwrap(), None);
        let exited = IpcMessage { kind: esp32os_app::IPC_PEER_EXIT, peer: lvgl_peer, ..IpcMessage::default() };
        assert_eq!(lvgl_event(lvgl_peer, exited, &[]), Err(Error::PEER_GONE));
        for (phase, buttons) in [
            (esp32os_lvgl_protocol::PointerPhase::Press, 1),
            (esp32os_lvgl_protocol::PointerPhase::Move, 1),
            (esp32os_lvgl_protocol::PointerPhase::Release, 0),
        ] {
            let mut bytes = [0; esp32os_lvgl_protocol::MAX_EVENT_BYTES];
            let event = esp32os_lvgl_protocol::ServiceEvent::Pointer { phase, x: -12, y: 799, buttons };
            let bytes = esp32os_lvgl_protocol::encode_event(&mut bytes, event).unwrap();
            let message = IpcMessage { length: bytes.len() as u32, ..message };
            assert_eq!(
                lvgl_event(lvgl_peer, message, bytes),
                Ok(Some(Event { kind: esp32os_app::EVENT_POINTER, value: phase as u32, x: -12, y: 799, buttons })),
            );
            assert_eq!(lvgl_event(42, message, bytes), Ok(None));
        }
        {
            use esp32os_lvgl_protocol::{Request, decode_request};
            let state = MOCK.lock().unwrap();
            let requests = &state.as_ref().unwrap().scene_requests;
            assert_eq!(decode_request(&requests[1]), Ok(Request::OpenScene { title: "Panel" }));
            assert_eq!(
                decode_request(&requests[2]),
                Ok(Request::SceneLabel { x: 10, y: 20, color: 0xffffff, text: "Kitchen" })
            );
            assert_eq!(
                decode_request(&requests[3]),
                Ok(Request::SceneButton { x: 10, y: 40, width: 80, height: 32, id: 7, color: 0x112233, text: "Light" })
            );
            assert_eq!(decode_request(&requests[4]), Ok(Request::ImageBegin { x: 0, y: 0, width: 2, height: 1 }));
            assert_eq!(decode_request(&requests[5]), Ok(Request::ImageWrite { offset: 0, bytes: &[0, 0xf8, 0xe0, 7] }));
            assert_eq!(decode_request(&requests[6]), Ok(Request::ImageCommit));
            assert_eq!(decode_request(&requests[7]), Ok(Request::SceneClear));
            assert_eq!(
                decode_request(&requests[8]),
                Ok(Request::SceneRect { x: -2, y: 4, width: 80, height: 40, radius: 8, color: 0x123456 })
            );
            assert_eq!(decode_request(&requests[9]), Ok(Request::ScenePointerEvents { enabled: true }));
            assert_eq!(decode_request(&requests[10]), Ok(Request::ScenePointerEvents { enabled: false }));
            assert_eq!(decode_request(&requests[11]), Ok(Request::Close));
        }
        assert!(matches!(
            transport.exchange_with_peer(0, b"invalid", &mut response),
            Err(ExchangeError { cause: Error::INVALID, .. })
        ));
        assert_eq!(transport.dispatch_one(), Ok(false));
        MOCK.lock().unwrap().as_mut().unwrap().queue.push_back((
            IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 91, request_id: 0, status: 0, length: 5 },
            b"event".to_vec(),
        ));
        assert_eq!(transport.dispatch_one(), Ok(true));
        assert_eq!(transport.dispatch_one(), Ok(false));
        {
            let mut settings = hati_core::settings_client::Client::new(&mut transport);
            assert!(!settings.home_assistant().unwrap().token_configured);
            settings
                .update_home_assistant(
                    br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"private-token"}"#,
                )
                .unwrap();
            assert_eq!(settings.home_assistant().unwrap().url, "https://ha.test");
            let get =
                hati_core::admin_settings::request(&mut settings, "GET", "/admin/settings", b"").unwrap().unwrap();
            assert_eq!(get.status, 200);
            assert!(!get.body.windows(b"private-token".len()).any(|part| part == b"private-token"));
            assert!(core::str::from_utf8(&get.body).unwrap().contains("\"home_assistant_token_configured\":true"));
            let clear =
                hati_core::admin_settings::request(&mut settings, "PUT", "/admin/settings", br#"{"clear":true}"#)
                    .unwrap()
                    .unwrap();
            assert_eq!(clear.status, 200);
            let invalid = hati_core::admin_settings::request(
                &mut settings,
                "PUT",
                "/admin/settings",
                br#"{"home_assistant_url":"https://ha.test"}"#,
            )
            .unwrap()
            .unwrap();
            assert_eq!(invalid.status, 400);
            assert_eq!(invalid.body, br#"{"error":"Home Assistant token is required"}"#);
            assert_eq!(
                hati_core::admin_settings::request(&mut settings, "POST", "/admin/settings", b"")
                    .unwrap()
                    .unwrap()
                    .status,
                405
            );
            assert!(hati_core::admin_settings::request(&mut settings, "GET", "/other", b"").is_none());
        }
        let grid = hati_core::admin_api::request(&mut transport, "GET", "/admin/tiles?folder=0", b"").unwrap();
        assert_eq!((grid.status, grid.body.as_slice()), (200, &br#"[{"type":4}]"#[..]));
        let settings = hati_core::admin_api::request(&mut transport, "GET", "/admin/settings", b"").unwrap();
        assert_eq!(settings.status, 200);
        assert!(core::str::from_utf8(&settings.body).unwrap().contains("\"home_assistant_token_configured\":false"));
        assert_eq!(hati_core::admin_api::request(&mut transport, "POST", "/other", b"").unwrap().status, 404);
        let seen = transport.into_events();
        assert_eq!((seen.ui, seen.ipc), (1, 3));

        let transport = DocumentTransport::new(&app, 42, 1000, 25, Seen::default()).unwrap();
        let storage = hati_core::remote_documents::RemoteDocuments::new(Client::new(transport));
        let missing =
            hati_core::admin_documents::request(&storage, "GET", "/admin/tiles", "folder=2", b"").unwrap().unwrap();
        assert_eq!((missing.status, missing.body.as_slice()), (200, b"[]".as_slice()));
        let put = hati_core::admin_documents::request(
            &storage,
            "PUT",
            "/admin/tiles",
            "folder=2",
            br#"{"future":1,"tiles":[{"type":99}]}"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(put.status, 200);
        let get = hati_core::admin_documents::request(&storage, "GET", "/admin/tiles", "folder=2&document=1", b"")
            .unwrap()
            .unwrap();
        assert_eq!(get.body, br#"{"future":1,"tiles":[{"type":99}]}"#);
        assert!(matches!(storage.read_bounded("unknown", 10), Err(hati_core::remote_documents::Error::InvalidName)));
        assert!(matches!(storage.read_bounded("t_f2.json", 1), Err(hati_core::remote_documents::Error::TooLarge)));

        let mut transport = DocumentTransport::new(&app, 42, 2000, 5_000, Seen::default()).unwrap();
        assert_eq!(transport.set_lvgl_timeout(0), Err(Error::INVALID));
        assert_eq!(transport.set_lvgl_timeout(60_001), Err(Error::INVALID));
        transport.set_lvgl_timeout(60_000).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "HATi Panel").unwrap();
        scene.begin_frame(&mut transport).unwrap();
        scene.present_frame(&mut transport).unwrap();
        {
            let mut state = MOCK.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.defer_next = true;
            state.defer_delay_ms = 16_756;
            state.ui_pending = true;
        }
        scene.begin_frame(&mut transport).unwrap();
        scene.label(&mut transport, 10, 20, 0xffffff, "Kitchen").unwrap();
        scene.present_frame(&mut transport).unwrap();
        {
            let state = MOCK.lock().unwrap();
            let state = state.as_ref().unwrap();
            assert!(state.last_scene_timeout > 16_756);
        }
        assert_eq!(transport.events().ui, 1);
        let (before, cancelled) = {
            let mut state = MOCK.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.defer_next = true;
            state.defer_delay_ms = 60_010;
            (state.now, state.cancelled)
        };
        assert!(matches!(
            scene.close(&mut transport),
            Err(ExchangeError { cause: Error::TIMEOUT, cancellation: None })
        ));
        {
            let mut state = MOCK.lock().unwrap();
            let state = state.as_mut().unwrap();
            assert_eq!(state.now - before, 60_000_000_000);
            assert_eq!(state.cancelled, cancelled + 1);
        }
        let scene = LvglScene::open(&mut transport, 73, "HATi Panel").unwrap();
        MOCK.lock().unwrap().as_mut().unwrap().fail_scene_peer = true;
        assert!(matches!(
            scene.close(&mut transport),
            Err(ExchangeError { cause: Error::PEER_GONE, cancellation: None })
        ));
        {
            let mut state = MOCK.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.drop_commit = true;
        }
        let mut document_request = [0; 6];
        let length = document_wire::encode(&document_wire::Request::Commit(1), &mut document_request).unwrap();
        let before = MOCK.lock().unwrap().as_ref().unwrap().now;
        assert!(matches!(
            transport.exchange(&document_request[..length], &mut response),
            Err(ExchangeError { cause: Error::TIMEOUT, cancellation: None })
        ));
        assert_eq!(MOCK.lock().unwrap().as_ref().unwrap().now - before, 5_000_000_000);

        let mut transport = DocumentTransport::new(&app, 42, 3000, 5_000, CancelOnUi).unwrap();
        transport.set_lvgl_timeout(60_000).unwrap();
        let scene = LvglScene::open(&mut transport, 73, "HATi Panel").unwrap();
        let cancelled = {
            let mut state = MOCK.lock().unwrap();
            let state = state.as_mut().unwrap();
            state.defer_next = true;
            state.defer_delay_ms = 16_756;
            state.ui_pending = true;
            state.cancelled
        };
        assert!(matches!(
            scene.label(&mut transport, 10, 20, 0xffffff, "Kitchen"),
            Err(ExchangeError { cause: Error::CANCELLED, cancellation: None })
        ));
        assert_eq!(MOCK.lock().unwrap().as_ref().unwrap().cancelled, cancelled + 1);
    }
}
