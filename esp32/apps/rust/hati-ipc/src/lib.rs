//! Native IPC adapter for the experimental HATi document client.
#![no_std]

use esp32os_app::{App, ClockWithSleep, Error, Event, Ipc, IpcMessage, IPC_FAILURE, IPC_REPLY};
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
    clock: ClockWithSleep<'a>,
    peer: u32,
    next_id: u32,
    timeout_ms: u32,
    events: E,
}

impl<'a, E: Events> DocumentTransport<'a, E> {
    /// The caller must publish an endpoint before constructing this adapter.
    pub fn new(app: &'a App<'a>, peer: u32, first_id: u32, timeout_ms: u32, events: E) -> Result<Self, Error> {
        if peer == 0 || first_id == 0 || !(1..=60_000).contains(&timeout_ms) {
            return Err(Error::INVALID);
        }
        Ok(Self {
            app, ipc: app.ipc()?, clock: app.clock_with_sleep()?, peer, next_id: first_id, timeout_ms, events,
        })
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
}

impl<E: Events> Transport for DocumentTransport<'_, E> {
    type Error = ExchangeError;

    fn exchange(&mut self, request: &[u8], response: &mut [u8]) -> Result<usize, Self::Error> {
        if response.len() < esp32os_app::IPC_MAX_PAYLOAD || self.next_id == 0 {
            return Err(ExchangeError { cause: Error::INVALID, cancellation: None });
        }

        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        let deadline = self.clock.monotonic_ns().saturating_add(u64::from(self.timeout_ms) * 1_000_000);
        self.ipc.request(self.peer, id, self.timeout_ms, request)
            .map_err(|cause| ExchangeError { cause, cancellation: None })?;

        loop {
            match self.ipc.receive(&mut response[..esp32os_app::IPC_MAX_PAYLOAD]) {
                Ok(message) if message.peer == self.peer && message.request_id == id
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
            self.clock.sleep_ms(10).map_err(|cause| self.fail(cause, id))?;
        }
    }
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
            if value.len() > out.len() { return Err(()); }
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
    }
    static MOCK: Mutex<Option<Mock>> = Mutex::new(None);

    unsafe extern "C" fn request(peer: u32, id: u32, _: u32, data: *const u8, len: u32) -> i32 {
        let frame = unsafe { core::slice::from_raw_parts(data, len as usize) };
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        let mut output = [0; 2048];
        let size = if matches!(frame.get(1), Some(&32 | &33)) {
            match hati_core::service_settings::dispatch(&state.settings, frame, &mut output) {
                Ok(size) => size,
                Err(hati_core::service_settings::Error::Invalid(detail)) =>
                    document_wire::encode_response(&mut output, frame[1], -33, detail.as_bytes()).unwrap(),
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
            state.queue.push_back((IpcMessage { kind: IPC_REPLY, peer, request_id: id, status: 0, length: size as u32 },
                output[..size].to_vec()));
        }
        0
    }
    unsafe extern "C" fn receive(info: *mut IpcMessage, out: *mut u8, cap: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        let Some((message, data)) = state.queue.pop_front() else { return -40 };
        if data.len() > cap as usize { return -37; }
        unsafe {
            info.write(message);
            core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
        }
        if message.kind == IPC_REPLY { state.pending = 0; }
        0
    }
    unsafe extern "C" fn cancel(id: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        if state.pending != id { return -36; }
        state.pending = 0;
        state.cancelled += 1;
        0
    }
    unsafe extern "C" fn unsupported_publish(_: *const u8, _: u32, _: u32) -> i32 { -34 }
    unsafe extern "C" fn unsupported_unpublish() -> i32 { -34 }
    unsafe extern "C" fn unsupported_discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 { -34 }
    unsafe extern "C" fn unsupported_reply(_: u32, _: u32, _: *const u8, _: u32) -> i32 { -34 }
    unsafe extern "C" fn unsupported_event(_: u32, _: *const u8, _: u32) -> i32 { -34 }
    static IPC: raw::IpcV1 = raw::IpcV1 {
        version: 1, struct_size: core::mem::size_of::<raw::IpcV1>() as u32,
        publish: unsupported_publish, unpublish: unsupported_unpublish, discover: unsupported_discover,
        request, reply: unsupported_reply, event: unsupported_event, receive, cancel,
    };
    unsafe extern "C" fn monotonic_ns() -> u64 { MOCK.lock().unwrap().as_ref().unwrap().now }
    unsafe extern "C" fn sleep_ms(ms: u32) -> i32 {
        MOCK.lock().unwrap().as_mut().unwrap().now += u64::from(ms) * 1_000_000;
        0
    }
    static CLOCK: raw::ClockV2 = raw::ClockV2 {
        version: 2, struct_size: core::mem::size_of::<raw::ClockV2>() as u32, monotonic_ns, sleep_ms,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        let pointer = match (id, version) {
            (esp32os_app::CAP_IPC, 1) => core::ptr::from_ref(&IPC).cast(),
            (esp32os_app::CAP_CLOCK, 2) => core::ptr::from_ref(&CLOCK).cast(),
            _ => return -34,
        };
        unsafe { out.write(pointer); }
        0
    }
    unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 { -34 }
    unsafe extern "C" fn redraw(_: u32) -> i32 { -34 }
    unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 { -34 }
    unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 { -34 }
    unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 { -34 }
    unsafe extern "C" fn event(_: u32, out: *mut Event) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let state = state.as_mut().unwrap();
        let kind = if core::mem::take(&mut state.ui_pending) { 3 } else { 0 };
        unsafe { out.write(Event { kind, ..Event::default() }); }
        0
    }
    unsafe extern "C" fn file_read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 { -34 }
    unsafe extern "C" fn file_write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 { -34 }
    unsafe extern "C" fn alloc(_: u32) -> *mut c_void { core::ptr::null_mut() }
    unsafe extern "C" fn free(_: *mut c_void) -> i32 { -34 }
    unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 { 0 }
    unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 { -34 }
    unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 { -34 }
    unsafe extern "C" fn font_free(_: *mut c_void) {}

    #[derive(Default)]
    struct Seen { ui: usize, ipc: usize }
    impl Events for Seen {
        fn ui(&mut self, _: Event) -> Result<(), Error> { self.ui += 1; Ok(()) }
        fn ipc(&mut self, message: IpcMessage, data: &[u8]) -> Result<(), Error> {
            assert_eq!(message.kind, esp32os_app::IPC_EVENT);
            assert_eq!(data, b"event");
            self.ipc += 1;
            Ok(())
        }
    }

    #[test]
    fn client_uses_sdk_ipc_and_handles_events_and_lost_commit() {
        let memory = Memory::default();
        let mut queue = VecDeque::new();
        queue.push_back((IpcMessage { kind: esp32os_app::IPC_EVENT, peer: 91, request_id: 0, status: 0, length: 5 },
            b"event".to_vec()));
        *MOCK.lock().unwrap() = Some(Mock {
            service: Service::new(memory), settings: Settings::default(), queue, pending: 0, now: 0,
            drop_commit: false, ui_pending: true, cancelled: 0,
        });
        let api = DiscoveryExtension {
            font: FontExtension {
                base: raw::Api { abi_version: 1, struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
                    window, redraw, rectangle, text, button, event, file_read, file_write, alloc, free, log },
                font_load, font_draw, font_free,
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
        assert!(matches!(failure.failure, Failure::Transport(ExchangeError { cause: Error::TIMEOUT, cancellation: None })));
        assert_eq!(MOCK.lock().unwrap().as_ref().unwrap().cancelled, 1);
        MOCK.lock().unwrap().as_mut().unwrap().drop_commit = false;
        assert_eq!(client.read(Document::Grid(0)).unwrap(), br#"[{"type":4}]"#);
        let mut transport = client.into_transport();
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
            settings.update_home_assistant(br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"private-token"}"#).unwrap();
            assert_eq!(settings.home_assistant().unwrap().url, "https://ha.test");
            let get = hati_core::admin_settings::request(&mut settings, "GET", "/admin/settings", b"").unwrap().unwrap();
            assert_eq!(get.status, 200);
            assert!(!get.body.windows(b"private-token".len()).any(|part| part == b"private-token"));
            assert!(core::str::from_utf8(&get.body).unwrap().contains("\"home_assistant_token_configured\":true"));
            let clear = hati_core::admin_settings::request(&mut settings, "PUT", "/admin/settings", br#"{"clear":true}"#).unwrap().unwrap();
            assert_eq!(clear.status, 200);
            let invalid = hati_core::admin_settings::request(&mut settings, "PUT", "/admin/settings",
                br#"{"home_assistant_url":"https://ha.test"}"#).unwrap().unwrap();
            assert_eq!(invalid.status, 400);
            assert_eq!(invalid.body, br#"{"error":"Home Assistant token is required"}"#);
            assert_eq!(hati_core::admin_settings::request(&mut settings, "POST", "/admin/settings", b"").unwrap().unwrap().status, 405);
            assert!(hati_core::admin_settings::request(&mut settings, "GET", "/other", b"").is_none());
        }
        let grid = hati_core::admin_api::request(&mut transport, "GET", "/admin/tiles?folder=0", b"").unwrap();
        assert_eq!((grid.status, grid.body.as_slice()), (200, &br#"[{"type":4}]"#[..]));
        let settings = hati_core::admin_api::request(&mut transport, "GET", "/admin/settings", b"").unwrap();
        assert_eq!(settings.status, 200);
        assert!(core::str::from_utf8(&settings.body).unwrap().contains("\"home_assistant_token_configured\":false"));
        assert_eq!(hati_core::admin_api::request(&mut transport, "POST", "/other", b"").unwrap().status, 404);
        let seen = transport.into_events();
        assert_eq!((seen.ui, seen.ipc), (1, 2));

        let transport = DocumentTransport::new(&app, 42, 1000, 25, Seen::default()).unwrap();
        let storage = hati_core::remote_documents::RemoteDocuments::new(Client::new(transport));
        let missing = hati_core::admin_documents::request(&storage, "GET", "/admin/tiles", "folder=2", b"")
            .unwrap().unwrap();
        assert_eq!((missing.status, missing.body.as_slice()), (200, b"[]".as_slice()));
        let put = hati_core::admin_documents::request(
            &storage, "PUT", "/admin/tiles", "folder=2", br#"{"future":1,"tiles":[{"type":99}]}"#,
        ).unwrap().unwrap();
        assert_eq!(put.status, 200);
        let get = hati_core::admin_documents::request(&storage, "GET", "/admin/tiles", "folder=2&document=1", b"")
            .unwrap().unwrap();
        assert_eq!(get.body, br#"{"future":1,"tiles":[{"type":99}]}"#);
        assert!(matches!(storage.read_bounded("unknown", 10), Err(hati_core::remote_documents::Error::InvalidName)));
        assert!(matches!(storage.read_bounded("t_f2.json", 1), Err(hati_core::remote_documents::Error::TooLarge)));
    }
}
