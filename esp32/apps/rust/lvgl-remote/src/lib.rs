#![no_std]

use esp32os_app::{
    App, Error, Ipc, IpcMessage, ProcessState, IPC_EVENT, IPC_FAILURE, IPC_MAX_PAYLOAD, IPC_PEER_EXIT, IPC_REPLY,
};
use esp32os_lvgl_protocol::{
    self as wire, ServiceEvent, CLIENT_ENDPOINT, REQUEST_TIMEOUT_MS, SERVICE_APP, SERVICE_ENDPOINT,
};

const EVENT_QUEUE_SIZE: usize = 8;
const SERVICE_START_TIMEOUT_MS: u32 = 10_000;
const CLIENT_ENDPOINTS: [&str; 7] = [
    CLIENT_ENDPOINT,
    "esp32os.lvgl.client.1",
    "esp32os.lvgl.client.2",
    "esp32os.lvgl.client.3",
    "esp32os.lvgl.client.4",
    "esp32os.lvgl.client.5",
    "esp32os.lvgl.client.6",
];

pub struct SharedLvgl<'a> {
    ipc: Ipc<'a>,
    peer: u32,
    next_request: u32,
    events: [Option<ServiceEvent>; EVENT_QUEUE_SIZE],
    event_head: usize,
    event_count: usize,
    session_open: bool,
    endpoint_published: bool,
    watching_service: bool,
}

impl<'a> SharedLvgl<'a> {
    pub fn connect(app: &'a App<'_>) -> Result<Self, Error> {
        let ipc = app.ipc_with_headless_wait()?;
        let mut published = false;
        for endpoint in CLIENT_ENDPOINTS {
            match ipc.publish(endpoint, 1) {
                Ok(()) => {
                    published = true;
                    break;
                }
                Err(Error::BUSY) => {}
                Err(error) => return Err(error),
            }
        }
        if !published {
            return Err(Error::BUSY);
        }
        if let Err(error) = ipc.enable_event_wake() {
            ipc.unpublish()?;
            return Err(error);
        }
        let mut client = Self {
            ipc,
            peer: 0,
            next_request: 1,
            events: [None; EVENT_QUEUE_SIZE],
            event_head: 0,
            event_count: 0,
            session_open: false,
            endpoint_published: true,
            watching_service: false,
        };
        client.peer = match Self::find_or_start_service(app, &client.ipc) {
            Ok(peer) => peer,
            Err(error) => {
                client.close()?;
                return Err(error);
            }
        };
        if let Err(error) = client.ipc.watch_peer(client.peer) {
            client.close()?;
            return Err(error);
        }
        client.watching_service = true;
        Ok(client)
    }

    /// Discover or start the shared service using an already published endpoint.
    pub fn find_or_start_service(app: &App<'_>, ipc: &Ipc<'_>) -> Result<u32, Error> {
        match ipc.discover(SERVICE_ENDPOINT, 1) {
            Ok(peer) => return Ok(peer),
            Err(error) if error == Error::NO_PEER => {}
            Err(error) => return Err(error),
        }

        let process = app.process()?;
        let launched = process.launch(SERVICE_APP, "")?;
        let clock = app.clock_with_sleep()?;
        let deadline = clock.monotonic_ns().saturating_add(u64::from(SERVICE_START_TIMEOUT_MS) * 1_000_000);
        loop {
            match ipc.discover(SERVICE_ENDPOINT, 1) {
                Ok(peer) => return Ok(peer),
                Err(error) if error == Error::NO_PEER => {}
                Err(error) => return Err(error),
            }
            if clock.monotonic_ns() >= deadline {
                return match process.status(launched)? {
                    ProcessState::Running => Err(Error::TIMEOUT),
                    _ => Err(Error::PEER_GONE),
                };
            }
            clock.sleep_ms(20)?;
        }
    }

    pub fn open_demo(&mut self, title: &str) -> Result<(), Error> {
        self.open(title, false)
    }

    pub fn open_dart(&mut self, title: &str) -> Result<(), Error> {
        self.open(title, true)
    }

    fn open(&mut self, title: &str, dart: bool) -> Result<(), Error> {
        if self.session_open {
            return Err(Error::BUSY);
        }
        let mut request = [0; IPC_MAX_PAYLOAD];
        let request = wire::encode_open(&mut request, dart, title).map_err(|_| Error::INVALID)?;
        self.transact(request)?;
        self.session_open = true;
        Ok(())
    }

    pub fn set_demo_count(&mut self, count: u32) -> Result<(), Error> {
        let mut request = [0; 5];
        let request = wire::encode_demo_count(&mut request, count).map_err(|_| Error::INVALID)?;
        self.transact(request)
    }

    pub fn update_dart(&mut self, state: &wire::DartState<'_>) -> Result<(), Error> {
        let mut request = [0; IPC_MAX_PAYLOAD];
        let request = wire::encode_dart_state(&mut request, state).map_err(|_| Error::INVALID)?;
        self.transact(request)
    }

    fn transact(&mut self, request: &[u8]) -> Result<(), Error> {
        if self.peer == 0 || !self.endpoint_published {
            return Err(Error::NO_PEER);
        }
        let id = self.next_request;
        self.next_request = id.wrapping_add(1).max(1);
        self.ipc.request(self.peer, id, REQUEST_TIMEOUT_MS, request)?;

        loop {
            if !self.ipc.wait_ready(REQUEST_TIMEOUT_MS)? {
                return Err(Error::TIMEOUT);
            }
            let mut data = [0; IPC_MAX_PAYLOAD];
            let message = self.ipc.receive(&mut data)?;
            match message.kind {
                IPC_REPLY if message.peer == self.peer && message.request_id == id => {
                    let status = wire::decode_reply(&data[..message.length as usize]).map_err(|_| Error::INVALID)?;
                    return if status == 0 { Ok(()) } else { Err(Error(status)) };
                }
                IPC_FAILURE if message.peer == self.peer && message.request_id == id => {
                    return Err(Error(message.status));
                }
                IPC_EVENT if message.peer == self.peer => {
                    self.queue_event(decode_service_event(&data, message)?)?;
                }
                IPC_PEER_EXIT if message.peer == self.peer => return Err(Error::PEER_GONE),
                _ => return Err(Error::INVALID),
            }
        }
    }

    pub fn wait_event(&mut self, timeout_ms: u32) -> Result<Option<ServiceEvent>, Error> {
        if let Some(event) = self.pop_event() {
            return Ok(Some(event));
        }
        if self.peer == 0 || !self.endpoint_published {
            return Err(Error::NO_PEER);
        }
        if !self.ipc.wait_ready(timeout_ms)? {
            return Ok(None);
        }
        let mut data = [0; IPC_MAX_PAYLOAD];
        let message = self.ipc.receive(&mut data)?;
        match message.kind {
            IPC_EVENT if message.peer == self.peer => {
                let event = decode_service_event(&data, message)?;
                if event == ServiceEvent::Closed {
                    self.session_open = false;
                }
                Ok(Some(event))
            }
            IPC_PEER_EXIT if message.peer == self.peer => Err(Error::PEER_GONE),
            _ => Err(Error::INVALID),
        }
    }

    fn queue_event(&mut self, event: ServiceEvent) -> Result<(), Error> {
        if self.event_count == self.events.len() {
            return Err(Error::BUSY);
        }
        let index = (self.event_head + self.event_count) % self.events.len();
        self.events[index] = Some(event);
        self.event_count += 1;
        Ok(())
    }

    fn pop_event(&mut self) -> Option<ServiceEvent> {
        if self.event_count == 0 {
            return None;
        }
        let event = self.events[self.event_head].take();
        self.event_head = (self.event_head + 1) % self.events.len();
        self.event_count -= 1;
        if event == Some(ServiceEvent::Closed) {
            self.session_open = false;
        }
        event
    }

    pub fn close(&mut self) -> Result<(), Error> {
        let close_result = if self.session_open {
            let mut request = [0; 1];
            match wire::encode_close(&mut request) {
                Ok(request) => self.transact(request),
                Err(_) => Err(Error::INVALID),
            }
        } else {
            Ok(())
        };
        self.session_open = false;
        let unwatch_result = if self.watching_service {
            self.watching_service = false;
            match self.ipc.unwatch_peer(self.peer) {
                Err(Error::NO_PEER) => Ok(()),
                result => result,
            }
        } else {
            Ok(())
        };
        let unpublish_result = if self.endpoint_published {
            let result = self.ipc.unpublish();
            if result.is_ok() {
                self.endpoint_published = false;
            }
            result
        } else {
            Ok(())
        };
        close_result?;
        unwatch_result?;
        unpublish_result
    }
}

fn decode_service_event(data: &[u8], message: IpcMessage) -> Result<ServiceEvent, Error> {
    if message.length as usize > IPC_MAX_PAYLOAD {
        return Err(Error::INVALID);
    }
    wire::decode_event(&data[..message.length as usize]).map_err(|_| Error::INVALID)
}

pub use wire::DartState;
pub use wire::ServiceEvent as Event;
