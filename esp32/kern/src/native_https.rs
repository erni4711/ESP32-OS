//! Bounded request/reply broker for an OS-owned HTTPS listener.
//!
//! The transport adapter serializes metadata using the shared HTTP wire format.
//! The public broker interface validates it; the broker never stores an
//! app pointer or invokes app code from a transport callback. The adapter
//! must bound its own concurrent callbacks and any responses it retains after
//! `PendingRequest::wait` returns. This module is not an HTTPS listener.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_LISTENERS: usize = 2;
const MAX_REQUESTS: usize = 4;
const MAX_REQUESTS_PER_LISTENER: usize = 2;
pub const MAX_REQUEST_BYTES: usize = 72 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;
pub const MAX_RESPONSE_METADATA: usize = 4096;
pub const MAX_CHUNK: usize = 8192;
pub const MAX_STREAM_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const STREAM_LENGTH_UNKNOWN: usize = u32::MAX as usize;
pub const CANCELLED: i32 = -43;
const MAX_TIMEOUT_MS: u32 = 120_000;

/// Firmware callbacks own the TLS server and must never retain eapp pointers.
/// A failed start must prevent a replacement until any old server has exited.
/// Start must copy the supplied header names before returning; stop must not
/// hold a broker lock.
pub struct Transport {
    pub start: fn(u32, &[u8]) -> Result<(), i32>,
    pub stop: fn(u32) -> Result<(), i32>,
}

static TRANSPORT: OnceLock<(Transport, bool)> = OnceLock::new();

pub fn set_transport(transport: Transport) -> bool {
    TRANSPORT.set((transport, false)).is_ok()
}

/// Streaming transports must enqueue heads and honor `wait_input` before
/// reading a body. They are never exposed through the version 1 interface.
pub fn set_streaming_transport(transport: Transport) -> bool {
    TRANSPORT.set((transport, true)).is_ok()
}

pub fn available() -> bool { matches!(TRANSPORT.get(), Some((_, false))) }
pub fn streaming_available() -> bool { matches!(TRANSPORT.get(), Some((_, true))) }

struct RunningTransport {
    listener: u32,
    stop: mpsc::Sender<()>,
    thread: JoinHandle<()>,
}

enum TransportState {
    Idle,
    Starting,
    Running(RunningTransport),
    Stopping,
    Retiring(RunningTransport),
}

/// Keeps a timed-out listener thread reserved until it actually exits.
pub struct TransportLifecycle {
    state: Mutex<TransportState>,
}

impl TransportLifecycle {
    pub const fn new() -> Self { Self { state: Mutex::new(TransportState::Idle) } }

    fn wait_thread(running: RunningTransport, timeout: Duration) -> Result<bool, RunningTransport> {
        let deadline = Instant::now() + timeout;
        while !running.thread.is_finished() {
            if Instant::now() >= deadline { return Err(running); }
            std::thread::sleep(Duration::from_millis(10).min(deadline.saturating_duration_since(Instant::now())));
        }
        Ok(running.thread.join().is_ok())
    }

    fn reap_finished(state: &mut TransportState) {
        if matches!(state, TransportState::Retiring(running) if running.thread.is_finished()) {
            let TransportState::Retiring(running) = std::mem::replace(state, TransportState::Idle) else { return };
            if running.thread.join().is_err() { crate::sys::debug_text("HTTPS transport thread failed"); }
        }
    }

    pub fn start(
        &self, listener: u32,
        worker: impl FnOnce(mpsc::SyncSender<Result<(), i32>>, mpsc::Receiver<()>) + Send + 'static,
    ) -> Result<(), i32> {
        self.start_with_timeout(listener, worker, Duration::from_secs(5), Duration::from_secs(3))
    }

    fn start_with_timeout(
        &self, listener: u32,
        worker: impl FnOnce(mpsc::SyncSender<Result<(), i32>>, mpsc::Receiver<()>) + Send + 'static,
        start_wait: Duration, stop_wait: Duration,
    ) -> Result<(), i32> {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            Self::reap_finished(&mut state);
            if !matches!(*state, TransportState::Idle) { return Err(crate::native_ipc::BUSY); }
            *state = TransportState::Starting;
        }
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (stop_tx, stop_rx) = mpsc::channel();
        let thread = match std::thread::Builder::new().name("eapp_https".into()).stack_size(12 * 1024)
            .spawn(move || worker(ready_tx, stop_rx))
        {
            Ok(thread) => thread,
            Err(error) => {
                crate::sys::debug_text(&format!("HTTPS transport thread start failed: {error}"));
                *self.state.lock().unwrap_or_else(|error| error.into_inner()) = TransportState::Idle;
                return Err(crate::native_ipc::NO_MEMORY);
            }
        };
        let running = RunningTransport { listener, stop: stop_tx, thread };
        match ready_rx.recv_timeout(start_wait) {
            Ok(Ok(())) => {
                *self.state.lock().unwrap_or_else(|error| error.into_inner()) = TransportState::Running(running);
                Ok(())
            }
            result => {
                let _ = running.stop.send(());
                let next = match Self::wait_thread(running, stop_wait) {
                    Ok(joined) => {
                        if !joined { crate::sys::debug_text("HTTPS transport thread failed"); }
                        TransportState::Idle
                    }
                    Err(running) => {
                        crate::sys::debug_text("HTTPS transport did not stop after failed start");
                        TransportState::Retiring(running)
                    }
                };
                *self.state.lock().unwrap_or_else(|error| error.into_inner()) = next;
                match result {
                    Ok(Err(code)) if code < 0 => Err(code),
                    Err(mpsc::RecvTimeoutError::Timeout) => Err(crate::native_ipc::TIMEOUT),
                    _ => Err(-(crate::datei::FS_FEHLER as i32)),
                }
            }
        }
    }

    pub fn stop(&self, listener: u32) -> Result<(), i32> {
        self.stop_with_timeout(listener, Duration::from_secs(3))
    }

    fn stop_with_timeout(&self, listener: u32, timeout: Duration) -> Result<(), i32> {
        let running = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            match std::mem::replace(&mut *state, TransportState::Stopping) {
                TransportState::Running(running) if running.listener == listener => running,
                previous => {
                    *state = previous;
                    return Err(crate::native_ipc::NO_PEER);
                }
            }
        };
        let signalled = running.stop.send(()).is_ok();
        match Self::wait_thread(running, timeout) {
            Ok(joined) => {
                *self.state.lock().unwrap_or_else(|error| error.into_inner()) = TransportState::Idle;
                if !signalled || !joined {
                    crate::sys::debug_text("HTTPS transport stopped unexpectedly");
                    return Err(-(crate::datei::FS_FEHLER as i32));
                }
                Ok(())
            }
            Err(running) => {
                crate::sys::debug_text("HTTPS transport stop timed out");
                *self.state.lock().unwrap_or_else(|error| error.into_inner()) = TransportState::Retiring(running);
                Err(crate::native_ipc::TIMEOUT)
            }
        }
    }
}

const _: () = {
    assert!(MAX_REQUEST_BYTES >= esp32os_http_wire::MAX_REQUEST);
    assert!(MAX_RESPONSE_BYTES >= esp32os_http_wire::MAX_BODY);
    assert!(MAX_RESPONSE_METADATA >= esp32os_http_wire::MAX_HEADER_BLOCK);
};

struct Listener {
    owner: u32,
    handle: u32,
}

enum Stage {
    Queued,
    Claimed,
    Writing { status: u16, metadata: Vec<u8>, body: Vec<u8>, written: usize },
    Streaming {
        status: u16, metadata: Option<Vec<u8>>, body: VecDeque<u8>,
        length: usize, written: usize, finished: bool,
    },
    Ready(Response),
    Failed(i32),
}

struct Request {
    listener: u32,
    id: u32,
    deadline: Instant,
    data: Vec<u8>,
    incoming: Option<IncomingBody>,
    stage: Stage,
}

struct IncomingBody {
    length: usize,
    produced: usize,
    consumed: usize,
    accepted: bool,
    bytes: VecDeque<u8>,
}

struct State {
    listeners: Vec<Listener>,
    requests: Vec<Request>,
    next_listener: u32,
    next_request: u32,
}

impl State {
    const fn new() -> Self {
        Self { listeners: Vec::new(), requests: Vec::new(), next_listener: 1, next_request: 1 }
    }

    fn owns(&self, owner: u32, listener: u32) -> bool {
        owner != 0 && self.listeners.iter().any(|entry| entry.owner == owner && entry.handle == listener)
    }

    fn expire(&mut self, now: Instant) {
        for request in &mut self.requests {
            if now >= request.deadline && !matches!(request.stage, Stage::Ready(_) | Stage::Failed(_)) {
                request.stage = Stage::Failed(crate::native_ipc::TIMEOUT);
            }
        }
    }
}

/// Values are owned by the broker and remain valid after the request is removed.
pub struct Response {
    pub status: u16,
    pub metadata: Vec<u8>,
    pub body: Vec<u8>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestInfo {
    pub id: u32,
    pub length: u32,
}

pub struct Broker {
    state: Mutex<State>,
    changed: Condvar,
}

/// An OS-owned callback's pending request. Dropping it reclaims its slot.
pub struct PendingRequest<'a> {
    broker: &'a Broker,
    listener: u32,
    id: u32,
}

/// The transport may read at most `capacity` further body bytes, or take an
/// already completed response by calling `wait`.
#[derive(Debug, PartialEq, Eq)]
pub enum InputAction {
    ReadBody { capacity: usize },
    Response,
    Stream,
}

impl PendingRequest<'_> {
    pub fn id(&self) -> u32 { self.id }

    /// Once returned, the response belongs to the adapter and cannot be revoked.
    pub fn wait(self) -> Result<Response, i32> {
        self.wait_inner(None)
    }

    /// Periodically check the transport outside the broker lock. A false result
    /// abandons the request and prevents subsequent replies.
    pub fn wait_checked(self, check: &mut dyn FnMut() -> Result<bool, i32>) -> Result<Response, i32> {
        self.wait_inner(Some(check))
    }

    /// Wait for explicit body acceptance, available buffer space, or a reply.
    /// The connection check runs outside the broker lock.
    pub fn wait_input(&self, check: &mut dyn FnMut() -> Result<bool, i32>) -> Result<InputAction, i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            loop {
                if !check()? { return Err(CANCELLED); }
                let mut state = self.broker.state.lock().unwrap_or_else(|error| error.into_inner());
                state.expire(Instant::now());
                let request = state.requests.iter().find(|request|
                    request.listener == self.listener && request.id == self.id)
                    .ok_or(crate::native_ipc::NO_PEER)?;
                match request.stage {
                    Stage::Ready(_) => return Ok(InputAction::Response),
                    Stage::Streaming { .. } => return Ok(InputAction::Stream),
                    Stage::Failed(code) => return Err(code),
                    _ => {}
                }
                let body = request.incoming.as_ref().ok_or(crate::native_ipc::INVALID)?;
                if matches!(request.stage, Stage::Claimed) && body.accepted && body.produced < body.length {
                    let capacity = MAX_CHUNK.min(body.length - body.produced)
                        .min(MAX_CHUNK - body.bytes.len());
                    if capacity != 0 { return Ok(InputAction::ReadBody { capacity }); }
                }
                let remaining = request.deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() { continue; }
                drop(self.broker.changed.wait_timeout(state, remaining.min(Duration::from_millis(100)))
                    .unwrap_or_else(|error| error.into_inner()).0);
            }
        }))
    }

    pub fn stream_head(&self) -> Result<(u16, Vec<u8>, usize), i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.broker.state.lock().unwrap_or_else(|error| error.into_inner());
            state.expire(Instant::now());
            let request = state.requests.iter_mut().find(|request|
                request.listener == self.listener && request.id == self.id)
                .ok_or(crate::native_ipc::NO_PEER)?;
            match &mut request.stage {
                Stage::Streaming { status, metadata, length, .. } =>
                    Ok((*status, metadata.take().ok_or(crate::native_ipc::INVALID)?, *length)),
                Stage::Failed(code) => Err(*code),
                _ => Err(crate::native_ipc::INVALID),
            }
        }))
    }

    pub fn read_stream(&self, output: &mut [u8], check: &mut dyn FnMut() -> Result<bool, i32>) -> Result<usize, i32> {
        if output.is_empty() || output.len() > MAX_CHUNK { return Err(crate::native_ipc::INVALID); }
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| loop {
            if !check()? { return Err(CANCELLED); }
            let mut state = self.broker.state.lock().unwrap_or_else(|error| error.into_inner());
            state.expire(Instant::now());
            let request = state.requests.iter_mut().find(|request|
                request.listener == self.listener && request.id == self.id)
                .ok_or(crate::native_ipc::NO_PEER)?;
            match &mut request.stage {
                Stage::Streaming { metadata: None, body, finished, .. } => {
                    if !body.is_empty() {
                        let count = output.len().min(body.len());
                        for item in &mut output[..count] {
                            *item = body.pop_front().ok_or(crate::native_ipc::INVALID)?;
                        }
                        self.broker.changed.notify_all();
                        return Ok(count);
                    }
                    if *finished { return Ok(0); }
                }
                Stage::Failed(code) => return Err(*code),
                _ => return Err(crate::native_ipc::INVALID),
            }
            let remaining = request.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() { continue; }
            drop(self.broker.changed.wait_timeout(state, remaining.min(Duration::from_millis(100)))
                .unwrap_or_else(|error| error.into_inner()).0);
        }))
    }

    /// Append bytes just read from the connection; never retains the slice.
    pub fn push_body(&self, bytes: &[u8]) -> Result<(), i32> {
        if bytes.is_empty() || bytes.len() > MAX_CHUNK { return Err(crate::native_ipc::INVALID); }
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.broker.state.lock().unwrap_or_else(|error| error.into_inner());
            state.expire(Instant::now());
            let request = state.requests.iter_mut().find(|request|
                request.listener == self.listener && request.id == self.id)
                .ok_or(crate::native_ipc::NO_PEER)?;
            if let Stage::Failed(code) = request.stage { return Err(code); }
            if !matches!(request.stage, Stage::Claimed) { return Err(crate::native_ipc::BUSY); }
            let body = request.incoming.as_mut().ok_or(crate::native_ipc::INVALID)?;
            if !body.accepted || bytes.len() > body.length - body.produced
                || bytes.len() > MAX_CHUNK - body.bytes.len()
            {
                return Err(crate::native_ipc::INVALID);
            }
            body.bytes.extend(bytes.iter().copied());
            body.produced += bytes.len();
            self.broker.changed.notify_all();
            Ok(())
        }))
    }

    fn wait_inner(self, mut check: Option<&mut dyn FnMut() -> Result<bool, i32>>) -> Result<Response, i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            loop {
                if let Some(check) = check.as_mut() {
                    if !check()? { return Err(CANCELLED); }
                }
                let mut state = self.broker.state.lock().unwrap_or_else(|error| error.into_inner());
                state.expire(Instant::now());
                let index = state.requests.iter().position(|request|
                    request.listener == self.listener && request.id == self.id)
                    .ok_or(crate::native_ipc::NO_PEER)?;
                match &state.requests[index].stage {
                    Stage::Ready(_) | Stage::Failed(_) => {
                        let request = state.requests.remove(index);
                        return match request.stage {
                            Stage::Ready(response) => Ok(response),
                            Stage::Failed(code) => Err(code),
                            _ => Err(crate::native_ipc::INVALID),
                        };
                    }
                    _ => {}
                }
                let remaining = state.requests[index].deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() { continue; }
                let wait = if check.is_some() { remaining.min(Duration::from_millis(100)) } else { remaining };
                drop(self.broker.changed.wait_timeout(state, wait)
                    .unwrap_or_else(|error| error.into_inner()).0);
            }
        }))
    }
}

impl Drop for PendingRequest<'_> {
    fn drop(&mut self) {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.broker.state.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(index) = state.requests.iter().position(|request|
                request.listener == self.listener && request.id == self.id)
            {
                state.requests.remove(index);
                self.broker.changed.notify_all();
            }
        }));
    }
}

impl Broker {
    pub const fn new() -> Self {
        Self { state: Mutex::new(State::new()), changed: Condvar::new() }
    }

    /// Reserve a listener for a process. Starting the transport is separate.
    pub fn open(&self, owner: u32) -> Result<u32, i32> {
        if owner == 0 { return Err(crate::native_ipc::INVALID); }
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.listeners.len() >= MAX_LISTENERS || state.next_listener > i32::MAX as u32 {
                return Err(crate::native_ipc::BUSY);
            }
            state.listeners.try_reserve_exact(1).map_err(|_| crate::native_ipc::NO_MEMORY)?;
            let handle = state.next_listener;
            state.next_listener += 1;
            state.listeners.push(Listener { owner, handle });
            Ok(handle)
        }))
    }

    pub fn close(&self, owner: u32, listener: u32) -> Result<(), i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.owns(owner, listener) { return Err(crate::native_ipc::NO_PEER); }
            state.listeners.retain(|entry| entry.handle != listener);
            for request in &mut state.requests {
                if request.listener == listener && !matches!(request.stage, Stage::Failed(_)) {
                    request.stage = Stage::Failed(crate::native_ipc::PEER_GONE);
                }
            }
            self.changed.notify_all();
            Ok(())
        }))
    }

    fn remove_owner(&self, owner: u32) -> ([u32; MAX_LISTENERS], usize) {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let mut handles = [0; MAX_LISTENERS];
            let mut count = 0;
            state.listeners.retain(|entry| {
                if entry.owner == owner {
                    handles[count] = entry.handle;
                    count += 1;
                    false
                } else {
                    true
                }
            });
            for request in &mut state.requests {
                if handles[..count].contains(&request.listener)
                    && !matches!(request.stage, Stage::Failed(_))
                {
                    request.stage = Stage::Failed(crate::native_ipc::PEER_GONE);
                }
            }
            self.changed.notify_all();
            (handles, count)
        }))
    }

    #[cfg(test)]
    fn process_end(&self, owner: u32) {
        self.remove_owner(owner);
    }

    /// Called by an OS-owned transport callback, never by an eapp.
    pub fn enqueue_request(&self, listener: u32, data: &[u8], timeout_ms: u32) -> Result<PendingRequest<'_>, i32> {
        esp32os_http_wire::decode_request(data).map_err(|_| crate::native_ipc::INVALID)?;
        self.enqueue_inner(listener, data, timeout_ms, None)
    }

    /// Queue a validated head without reading or allocating its declared body.
    pub fn enqueue_request_head(
        &self, listener: u32, data: &[u8], total: usize, timeout_ms: u32,
    ) -> Result<PendingRequest<'_>, i32> {
        let head = esp32os_http_wire::decode_request_head(data, total).map_err(|_| crate::native_ipc::INVALID)?;
        if data.len() != head.body_offset { return Err(crate::native_ipc::INVALID); }
        let incoming = IncomingBody {
            length: head.body_length, produced: 0, consumed: 0, accepted: false, bytes: VecDeque::new(),
        };
        self.enqueue_inner(listener, data, timeout_ms, Some(incoming))
    }

    #[cfg(test)]
    fn enqueue(&self, listener: u32, data: &[u8], timeout_ms: u32) -> Result<PendingRequest<'_>, i32> {
        self.enqueue_inner(listener, data, timeout_ms, None)
    }

    fn enqueue_inner(
        &self, listener: u32, data: &[u8], timeout_ms: u32, incoming: Option<IncomingBody>,
    ) -> Result<PendingRequest<'_>, i32> {
        if data.is_empty() || data.len() > MAX_REQUEST_BYTES || !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms) {
            return Err(crate::native_ipc::INVALID);
        }
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let deadline = Instant::now().checked_add(Duration::from_millis(u64::from(timeout_ms)))
                .ok_or(crate::native_ipc::INVALID)?;
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.listeners.iter().any(|entry| entry.handle == listener) {
                return Err(crate::native_ipc::NO_PEER);
            }
            if state.requests.len() >= MAX_REQUESTS
                || state.requests.iter().filter(|request| request.listener == listener).count() >= MAX_REQUESTS_PER_LISTENER
                || state.next_request > i32::MAX as u32
            {
                return Err(crate::native_ipc::BUSY);
            }
            state.requests.try_reserve_exact(1).map_err(|_| crate::native_ipc::NO_MEMORY)?;
            let mut copy = crate::prozess::system_puffer(data.len()).ok_or(crate::native_ipc::NO_MEMORY)?;
            copy.copy_from_slice(data);
            let id = state.next_request;
            state.next_request += 1;
            state.requests.push(Request { listener, id, deadline, data: copy, incoming, stage: Stage::Queued });
            self.changed.notify_all();
            Ok(PendingRequest { broker: self, listener, id })
        }))
    }

    /// Waits at most `timeout_ms` for an app response, close, or owner exit.
    #[cfg(test)]
    fn submit(&self, listener: u32, data: &[u8], timeout_ms: u32) -> Result<Response, i32> {
        self.enqueue(listener, data, timeout_ms)?.wait()
    }

    /// Cancel an OS transport request, including a response not yet delivered.
    pub fn cancel(&self, listener: u32, id: u32) -> Result<(), i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.expire(Instant::now());
            self.changed.notify_all();
            let request = state.requests.iter_mut().find(|request|
                request.listener == listener && request.id == id)
                .ok_or(crate::native_ipc::NO_PEER)?;
            if let Stage::Failed(code) = request.stage { return Err(code); }
            request.stage = Stage::Failed(CANCELLED);
            Ok(())
        }))
    }

    /// Claims one request. The caller must poll; this never blocks on a client.
    pub fn claim(&self, owner: u32, listener: u32) -> Result<RequestInfo, i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.owns(owner, listener) { return Err(crate::native_ipc::NO_PEER); }
            state.expire(Instant::now());
            self.changed.notify_all();
            let request = state.requests.iter_mut().find(|request|
                request.listener == listener && matches!(request.stage, Stage::Queued))
                .ok_or(crate::native_ipc::EMPTY)?;
            request.stage = Stage::Claimed;
            let body = request.incoming.as_ref().map_or(0, |body| body.length);
            Ok(RequestInfo { id: request.id, length: (request.data.len() + body) as u32 })
        }))
    }

    pub fn read(&self, owner: u32, listener: u32, id: u32, offset: usize, output: &mut [u8]) -> Result<usize, i32> {
        if output.len() > MAX_CHUNK { return Err(crate::native_ipc::INVALID); }
        self.request(owner, listener, id, |request| {
            if matches!(request.stage, Stage::Queued | Stage::Ready(_) | Stage::Failed(_)) {
                return Err(crate::native_ipc::INVALID);
            }
            if let Some(body) = request.incoming.as_mut() {
                if offset < request.data.len() {
                    let length = output.len().min(request.data.len() - offset);
                    output[..length].copy_from_slice(&request.data[offset..offset + length]);
                    return Ok(length);
                }
                if !body.accepted || offset != request.data.len() + body.consumed {
                    return Err(crate::native_ipc::INVALID);
                }
                if output.is_empty() { return Ok(0); }
                if body.bytes.is_empty() && body.consumed < body.length {
                    return Err(crate::native_ipc::EMPTY);
                }
                let length = output.len().min(body.bytes.len());
                for byte in &mut output[..length] {
                    *byte = body.bytes.pop_front().ok_or(crate::native_ipc::INVALID)?;
                }
                body.consumed += length;
                return Ok(length);
            }
            if offset > request.data.len() { return Err(crate::native_ipc::INVALID); }
            let length = output.len().min(request.data.len() - offset);
            output[..length].copy_from_slice(&request.data[offset..offset + length]);
            Ok(length)
        })
    }

    /// Explicitly permit the transport to receive this request's body.
    pub fn accept_body(&self, owner: u32, listener: u32, id: u32) -> Result<(), i32> {
        self.request(owner, listener, id, |request| {
            if !matches!(request.stage, Stage::Claimed) { return Err(crate::native_ipc::BUSY); }
            let body = request.incoming.as_mut().ok_or(crate::native_ipc::INVALID)?;
            if body.accepted { return Err(crate::native_ipc::BUSY); }
            body.bytes.try_reserve_exact(body.length.min(MAX_CHUNK)).map_err(|_| crate::native_ipc::NO_MEMORY)?;
            body.accepted = true;
            Ok(())
        })
    }

    pub fn begin_http_response(
        &self, owner: u32, listener: u32, id: u32, status: u16, metadata: &[u8], length: usize,
    ) -> Result<(), i32> {
        self.begin_response_inner(owner, listener, id, status, metadata, length, true)
    }

    #[cfg(test)]
    fn begin_response(
        &self, owner: u32, listener: u32, id: u32, status: u16, metadata: &[u8], length: usize,
    ) -> Result<(), i32> {
        self.begin_response_inner(owner, listener, id, status, metadata, length, false)
    }

    fn begin_response_inner(
        &self, owner: u32, listener: u32, id: u32, status: u16, metadata: &[u8], length: usize, validate: bool,
    ) -> Result<(), i32> {
        if !(200..=599).contains(&status) || matches!(status, 204 | 205 | 304) && length != 0
            || metadata.len() > MAX_RESPONSE_METADATA || length > MAX_RESPONSE_BYTES
        {
            return Err(crate::native_ipc::INVALID);
        }
        self.request(owner, listener, id, |request| {
            if !matches!(request.stage, Stage::Claimed) { return Err(crate::native_ipc::BUSY); }
            let mut copied_metadata = crate::prozess::system_puffer(metadata.len()).ok_or(crate::native_ipc::NO_MEMORY)?;
            copied_metadata.copy_from_slice(metadata);
            if validate {
                esp32os_http_wire::decode_response_headers(&copied_metadata).map_err(|_| crate::native_ipc::INVALID)?;
            }
            let body = crate::prozess::system_puffer(length).ok_or(crate::native_ipc::NO_MEMORY)?;
            request.stage = Stage::Writing { status, metadata: copied_metadata, body, written: 0 };
            Ok(())
        })
    }

    pub fn write_response(
        &self, owner: u32, listener: u32, id: u32, offset: usize, data: &[u8],
    ) -> Result<(), i32> {
        if data.len() > MAX_CHUNK { return Err(crate::native_ipc::INVALID); }
        self.request(owner, listener, id, |request| {
            let Stage::Writing { body, written, .. } = &mut request.stage else {
                return Err(crate::native_ipc::INVALID);
            };
            if offset != *written || data.len() > body.len().saturating_sub(*written) {
                return Err(crate::native_ipc::INVALID);
            }
            body[*written..*written + data.len()].copy_from_slice(data);
            *written += data.len();
            Ok(())
        })
    }

    pub fn finish_response(&self, owner: u32, listener: u32, id: u32) -> Result<(), i32> {
        self.request(owner, listener, id, |request| {
            if !matches!(&request.stage, Stage::Writing { body, written, .. } if body.len() == *written) {
                return Err(crate::native_ipc::INVALID);
            }
            let Stage::Writing { status, metadata, body, .. } =
                std::mem::replace(&mut request.stage, Stage::Claimed)
            else { return Err(crate::native_ipc::INVALID) };
            request.stage = Stage::Ready(Response { status, metadata, body });
            Ok(())
        })
    }

    pub fn begin_stream(&self, owner: u32, listener: u32, id: u32, status: u16, metadata: &[u8], length: usize) -> Result<(), i32> {
        if !(200..=599).contains(&status) || matches!(status, 204 | 205 | 304)
            || metadata.len() > MAX_RESPONSE_METADATA
            || (length != STREAM_LENGTH_UNKNOWN && length > MAX_STREAM_RESPONSE_BYTES)
        { return Err(crate::native_ipc::INVALID); }
        self.request(owner, listener, id, |request| {
            if !matches!(request.stage, Stage::Claimed) || request.incoming.is_none() {
                return Err(crate::native_ipc::BUSY);
            }
            let mut copied = crate::prozess::system_puffer(metadata.len()).ok_or(crate::native_ipc::NO_MEMORY)?;
            copied.copy_from_slice(metadata);
            esp32os_http_wire::decode_response_headers(&copied).map_err(|_| crate::native_ipc::INVALID)?;
            let mut body = VecDeque::new();
            body.try_reserve_exact(MAX_CHUNK).map_err(|_| crate::native_ipc::NO_MEMORY)?;
            request.stage = Stage::Streaming { status, metadata: Some(copied), body, length, written: 0, finished: false };
            Ok(())
        })
    }

    pub fn write_stream(&self, owner: u32, listener: u32, id: u32, offset: usize, data: &[u8]) -> Result<(), i32> {
        if data.is_empty() || data.len() > MAX_CHUNK { return Err(crate::native_ipc::INVALID); }
        self.request(owner, listener, id, |request| {
            let Stage::Streaming { body, length, written, finished, .. } = &mut request.stage
                else { return Err(crate::native_ipc::INVALID) };
            let limit = if *length == STREAM_LENGTH_UNKNOWN { MAX_STREAM_RESPONSE_BYTES } else { *length };
            if *finished || offset != *written || data.len() > limit.saturating_sub(*written) {
                return Err(crate::native_ipc::INVALID);
            }
            if data.len() > MAX_CHUNK - body.len() { return Err(crate::native_ipc::BUSY); }
            body.extend(data.iter().copied());
            *written += data.len();
            Ok(())
        })
    }

    pub fn finish_stream(&self, owner: u32, listener: u32, id: u32) -> Result<(), i32> {
        self.request(owner, listener, id, |request| {
            let Stage::Streaming { length, written, finished, .. } = &mut request.stage
                else { return Err(crate::native_ipc::INVALID) };
            if *finished || (*length != STREAM_LENGTH_UNKNOWN && *written != *length) { return Err(crate::native_ipc::INVALID); }
            *finished = true;
            Ok(())
        })
    }

    pub fn abort_stream(&self, owner: u32, listener: u32, id: u32) -> Result<(), i32> {
        self.request(owner, listener, id, |request| {
            if !matches!(request.stage, Stage::Streaming { .. }) { return Err(crate::native_ipc::INVALID); }
            request.stage = Stage::Failed(CANCELLED);
            Ok(())
        })
    }

    fn request<T>(&self, owner: u32, listener: u32, id: u32, f: impl FnOnce(&mut Request) -> Result<T, i32>) -> Result<T, i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.owns(owner, listener) { return Err(crate::native_ipc::NO_PEER); }
            state.expire(Instant::now());
            let request = state.requests.iter_mut().find(|request| request.listener == listener && request.id == id)
                .ok_or(crate::native_ipc::NO_PEER)?;
            let result = if let Stage::Failed(code) = request.stage { Err(code) } else { f(request) };
            self.changed.notify_all();
            result
        }))
    }
}

pub static BROKER: Broker = Broker::new();

pub fn start_listener(owner: u32, headers: &[u8]) -> Result<u32, i32> {
    crate::prozess::geschuetzt(|| {
        let (transport, _) = TRANSPORT.get().ok_or(crate::native_ipc::UNSUPPORTED)?;
        if headers.len() > MAX_RESPONSE_METADATA { return Err(crate::native_ipc::INVALID); }
        crate::prozess::kern_abschnitt(|| {
            let mut copied = crate::prozess::system_puffer(headers.len()).ok_or(crate::native_ipc::NO_MEMORY)?;
            copied.copy_from_slice(headers);
            let names = esp32os_http_wire::decode_response_headers(&copied).map_err(|_| crate::native_ipc::INVALID)?;
            for (index, header) in names.enumerate() {
                if !header.value.is_empty() || names.take(index).any(|other| other.name.eq_ignore_ascii_case(header.name)) {
                    return Err(crate::native_ipc::INVALID);
                }
            }
            let listener = BROKER.open(owner)?;
            if let Err(error) = (transport.start)(listener, &copied) {
                BROKER.close(owner, listener)?;
                return Err(if error < 0 { error } else { crate::native_ipc::INVALID });
            }
            Ok(listener)
        })
    })
}

pub fn stop_listener(owner: u32, listener: u32) -> Result<(), i32> {
    crate::prozess::geschuetzt(|| {
        let (transport, _) = TRANSPORT.get().ok_or(crate::native_ipc::UNSUPPORTED)?;
        BROKER.close(owner, listener)?;
        crate::prozess::kern_abschnitt(|| (transport.stop)(listener)).map_err(|error|
            if error < 0 { error } else { crate::native_ipc::INVALID })
    })
}

pub fn process_end(owner: u32) {
    let (listeners, count) = BROKER.remove_owner(owner);
    if let Some((transport, _)) = TRANSPORT.get() {
        for &listener in &listeners[..count] {
            if let Err(error) = crate::prozess::kern_abschnitt(|| (transport.stop)(listener)) {
                crate::sys::debug_text(&format!("HTTPS listener cleanup failed ({error})"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    static FAIL_START: AtomicBool = AtomicBool::new(false);
    static STOPS: AtomicUsize = AtomicUsize::new(0);

    fn test_start(_: u32, _: &[u8]) -> Result<(), i32> {
        if FAIL_START.load(Ordering::Acquire) { Err(crate::native_ipc::BUSY) } else { Ok(()) }
    }

    fn test_stop(listener: u32) -> Result<(), i32> {
        assert!(matches!(BROKER.enqueue(listener, b"closed", 100), Err(crate::native_ipc::NO_PEER)));
        STOPS.fetch_add(1, Ordering::Release);
        Ok(())
    }

    fn claim_wait(broker: &Broker, owner: u32, listener: u32) -> RequestInfo {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match broker.claim(owner, listener) {
                Ok(info) => return info,
                Err(crate::native_ipc::EMPTY) if Instant::now() < deadline =>
                    std::thread::sleep(Duration::from_millis(1)),
                Err(error) => panic!("request was not available ({error})"),
            }
        }
    }

    fn ready_worker(ready: mpsc::SyncSender<Result<(), i32>>, stop: mpsc::Receiver<()>) {
        ready.send(Ok(())).unwrap();
        let _ = stop.recv();
    }

    fn start_after_retirement(lifecycle: &TransportLifecycle) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match lifecycle.start_with_timeout(2, ready_worker, Duration::from_secs(1), Duration::from_secs(1)) {
                Ok(()) => break,
                Err(crate::native_ipc::BUSY) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
                other => panic!("replacement listener failed: {other:?}"),
            }
        }
        assert_eq!(lifecycle.stop_with_timeout(2, Duration::from_secs(1)), Ok(()));
    }

    #[test]
    fn timed_out_start_keeps_transport_reserved_until_thread_exits() {
        let lifecycle = TransportLifecycle::new();
        let (release_tx, release_rx) = mpsc::channel();
        let result = lifecycle.start_with_timeout(1, move |ready, stop| {
            release_rx.recv().unwrap();
            let _ = ready.send(Ok(()));
            let _ = stop.recv();
        }, Duration::from_millis(20), Duration::from_millis(20));
        assert_eq!(result, Err(crate::native_ipc::TIMEOUT));
        assert_eq!(lifecycle.start_with_timeout(2, ready_worker, Duration::from_secs(1), Duration::from_secs(1)),
            Err(crate::native_ipc::BUSY));
        release_tx.send(()).unwrap();
        start_after_retirement(&lifecycle);
    }

    #[test]
    fn timed_out_stop_blocks_replacement_until_shutdown_finishes() {
        let lifecycle = TransportLifecycle::new();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        lifecycle.start_with_timeout(1, move |ready, stop| {
            ready.send(Ok(())).unwrap();
            stop.recv().unwrap();
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        }, Duration::from_secs(1), Duration::from_secs(1)).unwrap();
        assert_eq!(lifecycle.stop_with_timeout(9, Duration::from_millis(20)), Err(crate::native_ipc::NO_PEER));
        std::thread::scope(|scope| {
            let stop = scope.spawn(|| lifecycle.stop_with_timeout(1, Duration::from_millis(50)));
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(lifecycle.start_with_timeout(2, ready_worker, Duration::from_secs(1), Duration::from_secs(1)),
                Err(crate::native_ipc::BUSY));
            assert_eq!(stop.join().unwrap(), Err(crate::native_ipc::TIMEOUT));
        });
        assert_eq!(lifecycle.start_with_timeout(2, ready_worker, Duration::from_secs(1), Duration::from_secs(1)),
            Err(crate::native_ipc::BUSY));
        release_tx.send(()).unwrap();
        start_after_retirement(&lifecycle);
    }

    #[test]
    fn transport_start_failure_and_worker_panic_are_reported() {
        let lifecycle = TransportLifecycle::new();
        assert_eq!(lifecycle.start_with_timeout(1, |ready, _| {
            ready.send(Err(-9)).unwrap();
        }, Duration::from_secs(1), Duration::from_secs(1)), Err(-9));
        lifecycle.start_with_timeout(1, |ready, _| {
            ready.send(Ok(())).unwrap();
            panic!("simulated transport failure");
        }, Duration::from_secs(1), Duration::from_secs(1)).unwrap();
        assert_eq!(lifecycle.stop_with_timeout(1, Duration::from_secs(1)), Err(-9));
        start_after_retirement(&lifecycle);
    }

    #[test]
    fn deferred_body_requires_acceptance_and_applies_bounded_backpressure() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        let body_len = MAX_CHUNK + 3;
        let mut head = [0; 128];
        let length = esp32os_http_wire::encode_request_head("PUT", "/admin/settings", &[], body_len, &mut head).unwrap();
        let pending = broker.enqueue_request_head(listener, &head[..length], length + body_len, 3_000).unwrap();
        let request = broker.claim(1, listener).unwrap();
        assert_eq!(request.length as usize, length + body_len);
        assert_eq!(pending.push_body(b"x"), Err(crate::native_ipc::INVALID));
        assert_eq!(broker.read(1, listener, request.id, length, &mut [0; 1]), Err(crate::native_ipc::INVALID));
        assert_eq!(broker.accept_body(2, listener, request.id), Err(crate::native_ipc::NO_PEER));
        broker.accept_body(1, listener, request.id).unwrap();
        assert_eq!(broker.accept_body(1, listener, request.id), Err(crate::native_ipc::BUSY));
        assert_eq!(broker.read(1, listener, request.id, length, &mut [0; 1]), Err(crate::native_ipc::EMPTY));
        assert_eq!(pending.wait_input(&mut || Ok(true)), Ok(InputAction::ReadBody { capacity: MAX_CHUNK }));
        pending.push_body(&vec![7; MAX_CHUNK]).unwrap();
        assert_eq!(pending.push_body(b"x"), Err(crate::native_ipc::INVALID));
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let pending = &pending;
            scope.spawn(move || { tx.send(pending.wait_input(&mut || Ok(true))).unwrap(); });
            assert!(matches!(rx.recv_timeout(Duration::from_millis(30)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)));
            let mut first = [0; 4];
            assert_eq!(broker.read(1, listener, request.id, length, &mut first), Ok(4));
            assert_eq!(first, [7; 4]);
            assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), Ok(InputAction::ReadBody { capacity: 3 }));
        });
        pending.push_body(b"end").unwrap();
        let mut rest = vec![0; MAX_CHUNK];
        assert_eq!(broker.read(1, listener, request.id, length + 4, &mut rest), Ok(MAX_CHUNK - 1));
        assert_eq!(&rest[MAX_CHUNK - 4..MAX_CHUNK - 1], b"end");
        assert_eq!(broker.read(1, listener, request.id, length + body_len, &mut [0; 1]), Ok(0));
        assert_eq!(broker.read(1, listener, request.id, length, &mut [0; 1]), Err(crate::native_ipc::INVALID));
        broker.begin_response(1, listener, request.id, 200, b"", 0).unwrap();
        broker.finish_response(1, listener, request.id).unwrap();
        assert_eq!(pending.wait_input(&mut || Ok(true)), Ok(InputAction::Response));
        assert_eq!(pending.wait().unwrap().status, 200);
    }

    #[test]
    fn deferred_body_can_be_rejected_or_cancelled_without_receiving_it() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        let mut head = [0; 128];
        let size = esp32os_http_wire::encode_request_head("PUT", "/admin", &[], 32, &mut head).unwrap();
        assert!(matches!(broker.enqueue_request_head(listener, &head[..size - 1], size + 32, 1_000),
            Err(crate::native_ipc::INVALID)));
        let pending = broker.enqueue_request_head(listener, &head[..size], size + 32, 1_000).unwrap();
        let request = broker.claim(1, listener).unwrap();
        broker.begin_response(1, listener, request.id, 401, b"", 0).unwrap();
        broker.finish_response(1, listener, request.id).unwrap();
        assert_eq!(pending.wait_input(&mut || Ok(true)), Ok(InputAction::Response));
        assert_eq!(pending.wait().unwrap().status, 401);

        let pending = broker.enqueue_request_head(listener, &head[..size], size + 32, 1_000).unwrap();
        let request = broker.claim(1, listener).unwrap();
        broker.cancel(listener, request.id).unwrap();
        assert_eq!(pending.wait_input(&mut || Ok(true)), Err(CANCELLED));
        assert_eq!(broker.accept_body(1, listener, request.id), Err(CANCELLED));
        drop(pending);

        let timed = broker.enqueue_request_head(listener, &head[..size], size + 32, 20).unwrap();
        let request = broker.claim(1, listener).unwrap();
        assert_eq!(timed.wait_input(&mut || Ok(true)), Err(crate::native_ipc::TIMEOUT));
        assert_eq!(broker.accept_body(1, listener, request.id), Err(crate::native_ipc::TIMEOUT));
        drop(timed);

        let raced = broker.enqueue_request_head(listener, &head[..size], size + 32, 1_000).unwrap();
        let request = broker.claim(1, listener).unwrap();
        broker.accept_body(1, listener, request.id).unwrap();
        assert_eq!(raced.wait_input(&mut || Ok(true)), Ok(InputAction::ReadBody { capacity: 32 }));
        broker.begin_response(1, listener, request.id, 403, b"", 0).unwrap();
        assert_eq!(raced.push_body(b"late"), Err(crate::native_ipc::BUSY));
        broker.finish_response(1, listener, request.id).unwrap();
        assert_eq!(raced.wait_input(&mut || Ok(true)), Ok(InputAction::Response));
        assert_eq!(raced.wait().unwrap().status, 403);

        let exited = broker.enqueue_request_head(listener, &head[..size], size + 32, 1_000).unwrap();
        broker.process_end(1);
        assert_eq!(exited.wait_input(&mut || Ok(true)), Err(crate::native_ipc::PEER_GONE));
    }

    #[test]
    fn deferred_body_accepts_exact_wire_limit_without_exceeding_chunk_capacity() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        let mut head = [0; 128];
        let body_len = esp32os_http_wire::MAX_BODY;
        let size = esp32os_http_wire::encode_request_head("PUT", "/admin", &[], body_len, &mut head).unwrap();
        assert_eq!(esp32os_http_wire::encode_request_head("PUT", "/admin", &[], body_len + 1, &mut head),
            Err(esp32os_http_wire::Error::TooLarge));
        let pending = broker.enqueue_request_head(listener, &head[..size], size + body_len, 3_000).unwrap();
        let request = broker.claim(1, listener).unwrap();
        broker.accept_body(1, listener, request.id).unwrap();
        assert_eq!(pending.push_body(&vec![0; MAX_CHUNK + 1]), Err(crate::native_ipc::INVALID));
        let mut output = vec![0; MAX_CHUNK];
        for offset in (0..body_len).step_by(MAX_CHUNK) {
            assert_eq!(pending.wait_input(&mut || Ok(true)), Ok(InputAction::ReadBody { capacity: MAX_CHUNK }));
            pending.push_body(&vec![42; MAX_CHUNK]).unwrap();
            assert_eq!(broker.read(1, listener, request.id, size + offset, &mut output), Ok(MAX_CHUNK));
            assert!(output.iter().all(|byte| *byte == 42));
        }
        assert_eq!(broker.read(1, listener, request.id, size + body_len, &mut output), Ok(0));
        broker.begin_response(1, listener, request.id, 200, b"", 0).unwrap();
        broker.finish_response(1, listener, request.id).unwrap();
        assert_eq!(pending.wait().unwrap().status, 200);
    }

    #[test]
    fn owner_reads_and_replies_in_bounded_chunks() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        std::thread::scope(|scope| {
            let pending = scope.spawn(|| broker.submit(listener, b"request-data", 3000));
            let request = claim_wait(&broker, 1, listener);
            assert_eq!(request.length, 12);
            let mut chunk = [0; 7];
            assert_eq!(broker.read(2, listener, request.id, 0, &mut chunk), Err(crate::native_ipc::NO_PEER));
            assert_eq!(broker.read(1, listener, request.id, 0, &mut chunk), Ok(7));
            assert_eq!(&chunk, b"request");
            assert_eq!(broker.read(1, listener, request.id, 7, &mut chunk), Ok(5));
            assert_eq!(&chunk[..5], b"-data");
            assert_eq!(broker.read(1, listener, request.id, 13, &mut chunk), Err(crate::native_ipc::INVALID));
            assert_eq!(broker.begin_response(1, listener, request.id, 99, &[], 5), Err(crate::native_ipc::INVALID));
            assert_eq!(broker.begin_response(1, listener, request.id, 200, b"headers", 5), Ok(()));
            assert_eq!(broker.write_response(1, listener, request.id, 1, b"x"), Err(crate::native_ipc::INVALID));
            assert_eq!(broker.write_response(1, listener, request.id, 0, b"he"), Ok(()));
            assert_eq!(broker.finish_response(1, listener, request.id), Err(crate::native_ipc::INVALID));
            assert_eq!(broker.write_response(1, listener, request.id, 2, b"llo"), Ok(()));
            assert_eq!(broker.finish_response(1, listener, request.id), Ok(()));
            let response = pending.join().unwrap().unwrap();
            assert_eq!((response.status, response.metadata.as_slice(), response.body.as_slice()),
                (200, b"headers".as_slice(), b"hello".as_slice()));
            assert_eq!(broker.finish_response(1, listener, request.id), Err(crate::native_ipc::NO_PEER));
        });
        assert_eq!(broker.close(2, listener), Err(crate::native_ipc::NO_PEER));
        assert_eq!(broker.close(1, listener), Ok(()));
    }

    #[test]
    fn timeouts_close_and_backpressure_are_explicit() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        assert!(matches!(broker.submit(listener, &[], 100), Err(crate::native_ipc::INVALID)));
        assert!(matches!(broker.submit(listener, b"request", 0), Err(crate::native_ipc::INVALID)));
        assert!(matches!(broker.submit(listener, b"request", 20), Err(crate::native_ipc::TIMEOUT)));
        assert_eq!(broker.claim(1, listener), Err(crate::native_ipc::EMPTY));
        std::thread::scope(|scope| {
            let first = scope.spawn(|| broker.submit(listener, b"first", 3000));
            let second = scope.spawn(|| broker.submit(listener, b"second", 3000));
            let one = claim_wait(&broker, 1, listener);
            let two = claim_wait(&broker, 1, listener);
            assert_ne!(one.id, two.id);
            assert!(matches!(broker.submit(listener, b"third", 3000), Err(crate::native_ipc::BUSY)));
            assert_eq!(broker.begin_response(1, listener, one.id, 200, &[], MAX_RESPONSE_BYTES + 1),
                Err(crate::native_ipc::INVALID));
            broker.process_end(1);
            assert!(matches!(first.join().unwrap(), Err(crate::native_ipc::PEER_GONE)));
            assert!(matches!(second.join().unwrap(), Err(crate::native_ipc::PEER_GONE)));
            assert_eq!(broker.write_response(1, listener, one.id, 0, b""), Err(crate::native_ipc::NO_PEER));
        });
        assert!(matches!(broker.submit(listener, b"closed", 100), Err(crate::native_ipc::NO_PEER)));
        let again = broker.open(1).unwrap();
        assert_ne!(again, listener);
        assert_eq!(broker.close(1, again), Ok(()));
    }

    #[test]
    fn exact_limits_are_accepted_and_late_replies_are_rejected() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        let input = vec![b'a'; MAX_REQUEST_BYTES];
        let headers = vec![b'h'; MAX_RESPONSE_METADATA];
        std::thread::scope(|scope| {
            let pending = scope.spawn(|| broker.submit(listener, &input, 3000));
            let request = claim_wait(&broker, 1, listener);
            assert_eq!(request.length as usize, MAX_REQUEST_BYTES);
            assert_eq!(broker.read(1, listener, request.id, 0, &mut vec![0; MAX_CHUNK + 1]),
                Err(crate::native_ipc::INVALID));
            assert_eq!(broker.begin_response(1, listener, request.id, 200, &vec![0; MAX_RESPONSE_METADATA + 1], 0),
                Err(crate::native_ipc::INVALID));
            assert_eq!(broker.begin_response(1, listener, request.id, 200, &headers, MAX_RESPONSE_BYTES), Ok(()));
            for offset in (0..MAX_RESPONSE_BYTES).step_by(MAX_CHUNK) {
                assert_eq!(broker.write_response(1, listener, request.id, offset, &input[..MAX_CHUNK]), Ok(()));
            }
            assert_eq!(broker.finish_response(1, listener, request.id), Ok(()));
            let response = pending.join().unwrap().unwrap();
            assert_eq!(response.metadata, headers);
            assert_eq!(response.body, input[..MAX_RESPONSE_BYTES]);
        });
        std::thread::scope(|scope| {
            let pending = scope.spawn(|| broker.submit(listener, b"late", 30));
            let request = claim_wait(&broker, 1, listener);
            assert_eq!(broker.begin_response(1, listener, request.id, 200, &[], 0), Ok(()));
            std::thread::sleep(Duration::from_millis(50));
            assert!(matches!(broker.finish_response(1, listener, request.id),
                Err(crate::native_ipc::TIMEOUT | crate::native_ipc::NO_PEER)));
            assert!(matches!(pending.join().unwrap(), Err(crate::native_ipc::TIMEOUT)));
        });
        assert_eq!(broker.close(1, listener), Ok(()));
    }

    #[test]
    fn cancellation_and_dropped_callbacks_reclaim_requests() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        let queued = broker.enqueue(listener, b"queued", 3000).unwrap();
        assert_eq!(broker.cancel(listener, queued.id()), Ok(()));
        assert!(matches!(queued.wait(), Err(CANCELLED)));
        assert_eq!(broker.claim(1, listener), Err(crate::native_ipc::EMPTY));

        let writing = broker.enqueue(listener, b"writing", 3000).unwrap();
        let id = writing.id();
        let claimed = broker.claim(1, listener).unwrap();
        assert_eq!(claimed.id, id);
        assert_eq!(broker.begin_response(1, listener, id, 200, &[], 2), Ok(()));
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| writing.wait());
            assert_eq!(broker.cancel(listener, id), Ok(()));
            assert!(matches!(waiter.join().unwrap(), Err(CANCELLED)));
        });
        assert_eq!(broker.finish_response(1, listener, id), Err(crate::native_ipc::NO_PEER));

        let ready = broker.enqueue(listener, b"ready", 3000).unwrap();
        let id = ready.id();
        assert_eq!(broker.claim(1, listener).unwrap().id, id);
        assert_eq!(broker.begin_response(1, listener, id, 200, &[], 0), Ok(()));
        assert_eq!(broker.finish_response(1, listener, id), Ok(()));
        assert_eq!(broker.cancel(listener, id), Ok(()));
        assert!(matches!(ready.wait(), Err(CANCELLED)));

        let abandoned = broker.enqueue(listener, b"abandoned", 3000).unwrap();
        let id = abandoned.id();
        assert_eq!(broker.claim(1, listener).unwrap().id, id);
        drop(abandoned);
        assert_eq!(broker.finish_response(1, listener, id), Err(crate::native_ipc::NO_PEER));
        assert!(matches!(broker.enqueue(listener, b"new", 3000), Ok(_)));
        assert_eq!(broker.close(1, listener), Ok(()));
    }

    #[test]
    fn checked_wait_cancels_without_holding_the_broker_lock() {
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        let pending = broker.enqueue(listener, b"request", 3_000).unwrap();
        let id = pending.id();
        assert_eq!(broker.claim(1, listener).unwrap().id, id);
        let mut check = || {
            assert_eq!(broker.cancel(listener, id), Ok(()));
            Ok(false)
        };
        assert!(matches!(pending.wait_checked(&mut check), Err(CANCELLED)));
        assert_eq!(broker.finish_response(1, listener, id), Err(crate::native_ipc::NO_PEER));
        let pending = broker.enqueue(listener, b"next", 3_000).unwrap();
        assert!(matches!(pending.wait_checked(&mut || Err(-9)), Err(-9)));
        let pending = broker.enqueue(listener, b"periodic", 3_000).unwrap();
        let mut checks = 0;
        assert!(matches!(pending.wait_checked(&mut || {
            checks += 1;
            Ok(checks < 2)
        }), Err(CANCELLED)));
        assert_eq!(checks, 2);
        assert_eq!(broker.close(1, listener), Ok(()));
    }

    #[test]
    fn closing_or_exiting_discards_responses_not_yet_delivered() {
        let broker = Broker::new();
        let first = broker.open(1).unwrap();
        let second = broker.open(2).unwrap();
        assert_eq!(broker.open(3), Err(crate::native_ipc::BUSY));
        let closed = broker.enqueue(first, b"close", 3000).unwrap();
        let exited = broker.enqueue(second, b"exit", 3000).unwrap();
        let first_id = broker.claim(1, first).unwrap().id;
        let second_id = broker.claim(2, second).unwrap().id;
        for (owner, listener, id) in [(1, first, first_id), (2, second, second_id)] {
            assert_eq!(broker.begin_response(owner, listener, id, 200, &[], 0), Ok(()));
            assert_eq!(broker.finish_response(owner, listener, id), Ok(()));
        }
        assert_eq!(broker.close(1, first), Ok(()));
        broker.process_end(2);
        assert!(matches!(closed.wait(), Err(crate::native_ipc::PEER_GONE)));
        assert!(matches!(exited.wait(), Err(crate::native_ipc::PEER_GONE)));
        let replacement = broker.open(3).unwrap();
        assert_eq!(broker.close(3, replacement), Ok(()));
    }

    #[test]
    fn request_capacity_is_bounded_per_listener_and_globally() {
        let broker = Broker::new();
        let first = broker.open(1).unwrap();
        let second = broker.open(2).unwrap();
        let a = broker.enqueue(first, b"a", 3000).unwrap();
        let b = broker.enqueue(first, b"b", 3000).unwrap();
        assert!(matches!(broker.enqueue(first, b"full", 3000), Err(crate::native_ipc::BUSY)));
        let c = broker.enqueue(second, b"c", 3000).unwrap();
        let d = broker.enqueue(second, b"d", 3000).unwrap();
        assert!(matches!(broker.enqueue(second, b"full", 3000), Err(crate::native_ipc::BUSY)));
        drop((a, b, c, d));
        let freed = broker.enqueue(first, b"freed", 3000).unwrap();
        drop(freed);
        assert_eq!(broker.close(1, first), Ok(()));
        assert_eq!(broker.close(2, second), Ok(()));
    }

    #[test]
    fn public_interface_validates_http_framing_before_delivery() {
        use esp32os_http_wire::{Header, decode_request, encode_request, encode_response_headers};
        let broker = Broker::new();
        let listener = broker.open(1).unwrap();
        assert!(matches!(broker.enqueue_request(listener, b"not a frame", 100), Err(crate::native_ipc::INVALID)));
        let mut frame = [0; 128];
        let length = encode_request("PUT", "/admin/tiles", &[], b"{}", &mut frame).unwrap();
        let pending = broker.enqueue_request(listener, &frame[..length], 3000).unwrap();
        let request = broker.claim(1, listener).unwrap();
        let mut received = [0; 128];
        let read = broker.read(1, listener, request.id, 0, &mut received).unwrap();
        let decoded = decode_request(&received[..read]).unwrap();
        assert_eq!((decoded.method, decoded.uri, decoded.body), ("PUT", "/admin/tiles", b"{}".as_slice()));
        assert_eq!(broker.begin_http_response(1, listener, request.id, 200, b"invalid", 0),
            Err(crate::native_ipc::INVALID));
        let mut metadata = [0; 128];
        let size = encode_response_headers(&[Header { name: "Content-Type", value: "application/json" }], &mut metadata).unwrap();
        for status in [204, 205, 304] {
            assert_eq!(broker.begin_http_response(1, listener, request.id, status, &metadata[..size], 1),
                Err(crate::native_ipc::INVALID));
        }
        assert_eq!(broker.begin_http_response(1, listener, request.id, 200, &metadata[..size], 0), Ok(()));
        assert_eq!(broker.finish_response(1, listener, request.id), Ok(()));
        assert_eq!(pending.wait().unwrap().metadata, metadata[..size]);
        for status in [204, 205, 304] {
            let pending = broker.enqueue_request(listener, &frame[..length], 3000).unwrap();
            let request = broker.claim(1, listener).unwrap();
            assert_eq!(broker.begin_http_response(1, listener, request.id, status, &metadata[..size], 0), Ok(()));
            assert_eq!(broker.finish_response(1, listener, request.id), Ok(()));
            assert_eq!(pending.wait().unwrap().status, status);
        }
        assert_eq!(broker.close(1, listener), Ok(()));
    }

    #[test]
    fn transport_is_gated_and_stopped_after_broker_shutdown() {
        assert!(!available());
        assert_eq!(start_listener(8001, &[0, 0]), Err(crate::native_ipc::UNSUPPORTED));
        assert!(set_transport(Transport { start: test_start, stop: test_stop }));
        assert_eq!(start_listener(8001, b"invalid"), Err(crate::native_ipc::INVALID));
        FAIL_START.store(true, Ordering::Release);
        assert_eq!(start_listener(8001, &[0, 0]), Err(crate::native_ipc::BUSY));
        FAIL_START.store(false, Ordering::Release);
        let listener = start_listener(8001, &[0, 0]).unwrap();
        let pending = BROKER.enqueue(listener, b"pending", 3000).unwrap();
        assert_eq!(stop_listener(8002, listener), Err(crate::native_ipc::NO_PEER));
        assert_eq!(stop_listener(8001, listener), Ok(()));
        assert!(matches!(pending.wait(), Err(crate::native_ipc::PEER_GONE)));
        assert_eq!(STOPS.load(Ordering::Acquire), 1);
        let next = start_listener(8001, &[0, 0]).unwrap();
        let pending = BROKER.enqueue(next, b"pending", 3000).unwrap();
        process_end(8001);
        assert!(matches!(pending.wait(), Err(crate::native_ipc::PEER_GONE)));
        assert_eq!(STOPS.load(Ordering::Acquire), 2);
    }
}
