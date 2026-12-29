//! Experimental owner-scoped asynchronous WebSocket worker.
//!
//! Closing or timing out invalidates operations immediately, but a blocked
//! backend retains its slot until the worker and socket destructor finish.
//! The experimental capability is disabled until explicitly enabled.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "hati-memory-stats")]
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use crate::native_ipc::{BUSY, EMPTY, INVALID, NO_MEMORY, NO_PEER, TIMEOUT};
use crate::native_websocket::{self, Connector, ControlledConnector, ReceiveChunk, Socket, SocketPermit, SocketPool, MAX_RECEIVE, MAX_SEND, MAX_SOCKETS};

const MAX_TIMEOUT_MS: u32 = 120_000;
const WORKER_STACK: usize = 16 * 1024;
pub const MAX_EXCLUSIVE_KEY: usize = 48;
pub const MAX_LARGE_RECEIVE: usize = 1024 * 1024;
const STREAM_RECEIVE: usize = 4096;
const CANCELLED: i32 = crate::native_https::CANCELLED;
static ENABLED: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "hati-memory-stats")]
static RECEIVE_CURRENT: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "hati-memory-stats")]
static RECEIVE_PEAK: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "hati-memory-stats")]
struct ReceiveBuffer(Vec<u8>);

#[cfg(feature = "hati-memory-stats")]
impl core::ops::Deref for ReceiveBuffer {
    type Target = [u8];
    fn deref(&self) -> &Self::Target { &self.0 }
}

#[cfg(feature = "hati-memory-stats")]
impl core::ops::DerefMut for ReceiveBuffer {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}

#[cfg(feature = "hati-memory-stats")]
impl Drop for ReceiveBuffer {
    fn drop(&mut self) {
        let capacity = self.0.capacity();
        drop(core::mem::take(&mut self.0));
        RECEIVE_CURRENT.fetch_sub(capacity, Ordering::Relaxed);
    }
}

#[cfg(not(feature = "hati-memory-stats"))]
type ReceiveBuffer = Vec<u8>;

fn receive_buffer(capacity: usize) -> Option<ReceiveBuffer> {
    let buffer = crate::prozess::system_puffer(capacity)?;
    #[cfg(feature = "hati-memory-stats")]
    {
        let current = RECEIVE_CURRENT.fetch_add(buffer.capacity(), Ordering::Relaxed) + buffer.capacity();
        RECEIVE_PEAK.fetch_max(current, Ordering::Relaxed);
        Some(ReceiveBuffer(buffer))
    }
    #[cfg(not(feature = "hati-memory-stats"))]
    Some(buffer)
}

#[cfg(feature = "hati-memory-stats")]
pub(crate) fn receive_buffer_stats() -> (usize, usize) {
    let current = RECEIVE_CURRENT.load(Ordering::Relaxed);
    (current, RECEIVE_PEAK.load(Ordering::Relaxed).max(current))
}

/// This prototype must not be enabled as a production networking interface.
pub fn enable_experimental() -> bool {
    ENABLED.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

pub fn available() -> bool {
    ENABLED.load(Ordering::Acquire)
        && (native_websocket::controlled_connector().is_some() || native_websocket::connector().is_some())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Connected,
    Closed,
    TimedOut,
    Failed(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendStatus {
    Idle,
    Pending,
    Complete(Result<(), i32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub status: Status,
    pub send: SendStatus,
    pub receive_length: usize,
    pub receive_chunk: Option<ReceiveChunk>,
    pub worker_running: bool,
}

enum Send {
    Idle,
    Queued(Vec<u8>, Instant),
    InFlight(Instant),
    Complete(Result<(), i32>),
}

struct Entry {
    _permit: SocketPermit,
    owner: u32,
    handle: u32,
    status: Status,
    connect_deadline: Instant,
    send: Send,
    receive: Option<ReceiveBuffer>,
    receive_length: usize,
    receive_ready: bool,
    receive_chunk: Option<ReceiveChunk>,
    streaming: bool,
    in_message: bool,
    utf8_tail: [u8; 4],
    utf8_tail_len: usize,
    receive_capacity: usize,
    resize_pending: Option<usize>,
    resize_error: Option<(usize, i32)>,
    mode_pending: Option<bool>,
    mode_error: Option<i32>,
    worker_running: bool,
    released: bool,
    exclusive_key: Option<String>,
}

impl Entry {
    fn validate_chunk(&mut self, chunk: ReceiveChunk, data: &[u8]) -> Result<(), i32> {
        if chunk.length != data.len() || chunk.start == self.in_message { return Err(INVALID); }
        for &byte in data {
            if self.utf8_tail_len == 0 && byte.is_ascii() { continue; }
            if self.utf8_tail_len == self.utf8_tail.len() { return Err(INVALID); }
            self.utf8_tail[self.utf8_tail_len] = byte;
            self.utf8_tail_len += 1;
            match core::str::from_utf8(&self.utf8_tail[..self.utf8_tail_len]) {
                Ok(_) => self.utf8_tail_len = 0,
                Err(error) if error.error_len().is_none() => {}
                Err(_) => return Err(INVALID),
            }
        }
        if chunk.end && self.utf8_tail_len != 0 { return Err(INVALID); }
        self.in_message = !chunk.end;
        Ok(())
    }

    fn expire(&mut self, now: Instant) {
        let timed_out = self.status == Status::Connecting && now >= self.connect_deadline
            || matches!(&self.send, Send::Queued(_, deadline) | Send::InFlight(deadline) if now >= *deadline);
        if timed_out && matches!(self.status, Status::Connecting | Status::Connected) {
            self.stop(Status::TimedOut, TIMEOUT);
        }
    }

    fn stop(&mut self, status: Status, code: i32) {
        self.status = status;
        if matches!(self.send, Send::Queued(..) | Send::InFlight(..)) {
            self.send = Send::Complete(Err(code));
        }
        self.receive_length = 0;
        self.receive_ready = false;
        self.receive_chunk = None;
    }

    fn observation(&self) -> Observation {
        let send = match &self.send {
            Send::Idle => SendStatus::Idle,
            Send::Queued(..) | Send::InFlight(..) => SendStatus::Pending,
            Send::Complete(result) => SendStatus::Complete(*result),
        };
        Observation { status: self.status, send, receive_length: self.receive_length,
            receive_chunk: self.receive_chunk, worker_running: self.worker_running }
    }
}

struct State {
    entries: Vec<Entry>,
    next_handle: u32,
}

pub struct Broker {
    pool: &'static SocketPool,
    state: Mutex<State>,
}

struct Completion {
    broker: &'static Broker,
    handle: u32,
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.broker.finish(self.handle);
    }
}

enum Work {
    Stop,
    Send(Vec<u8>),
    Receive(ReceiveBuffer, bool),
    Resize(ReceiveBuffer, usize),
    ChangeMode(ReceiveBuffer, bool),
    Wait,
}

#[derive(Clone, Copy)]
enum Connect {
    Ordinary(Connector),
    Controlled(ControlledConnector),
}

fn error(code: i32) -> i32 {
    if code < 0 { code } else { -9 }
}

// A missing endpoint or an owner that has already exited is harmless. Hints
// are process-scoped and coalesced by native IPC, not a WebSocket message.
fn notify_owner(owner: u32) {
    let _ = crate::native_ipc::notify_owner(owner);
}

impl Broker {
    pub const fn new() -> Self {
        Self::with_pool(&native_websocket::SOCKET_POOL)
    }

    const fn with_pool(pool: &'static SocketPool) -> Self {
        Self { pool, state: Mutex::new(State { entries: Vec::new(), next_handle: 1 }) }
    }

    #[cfg(test)]
    fn start_with(&'static self, owner: u32, url: &str, ca: &[u8], timeout_ms: u32, connector: Connector) -> Result<u32, i32> {
        self.start_impl(owner, url, ca, timeout_ms, None, Connect::Ordinary(connector))
    }

    fn start_impl(&'static self, owner: u32, url: &str, ca: &[u8], timeout_ms: u32, key: Option<&str>, connector: Connect) -> Result<u32, i32> {
        self.start_bounded(owner, url, ca, timeout_ms, key, MAX_RECEIVE, connector)
    }

    fn start_bounded(&'static self, owner: u32, url: &str, ca: &[u8], timeout_ms: u32, key: Option<&str>, capacity: usize, connector: Connect) -> Result<u32, i32> {
        self.start_internal(owner, url, ca, timeout_ms, key, capacity, connector, false)
    }

    fn start_internal(&'static self, owner: u32, url: &str, ca: &[u8], timeout_ms: u32, key: Option<&str>, capacity: usize, connector: Connect, streaming: bool) -> Result<u32, i32> {
        native_websocket::validate(owner, url, ca)?;
        if !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms) ||
            if streaming { capacity != STREAM_RECEIVE } else { !(MAX_RECEIVE..=MAX_LARGE_RECEIVE).contains(&capacity) } {
            return Err(INVALID);
        }
        if key.is_some_and(|key| key.is_empty() || key.len() > MAX_EXCLUSIVE_KEY
            || !key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')))
        { return Err(INVALID); }
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let handle = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if state.entries.len() >= MAX_SOCKETS || state.next_handle > i32::MAX as u32 { return Err(BUSY); }
                if key.is_some_and(|key| state.entries.iter().any(|entry| entry.worker_running && entry.exclusive_key.as_deref() == Some(key))) {
                    return Err(BUSY);
                }
                let overhead = url.len().saturating_add(ca.len())
                    .saturating_add(key.map_or(0, str::len))
                    .saturating_add(if crate::prozess::hilfsfaden_hat_externen_stapel() { 0 } else { WORKER_STACK })
                    .saturating_add(4096);
                if crate::prozess::intern_frei().saturating_sub(overhead) < crate::netz::NETZ_RESERVE_INTERN {
                    return Err(NO_MEMORY);
                }
                if crate::prozess::hilfsfaden_hat_externen_stapel()
                    && WORKER_STACK.saturating_add(crate::grafik::RESERVE) > crate::prozess::system_frei() {
                    return Err(NO_MEMORY);
                }
                let permit = self.pool.reserve()?;
                let receive = receive_buffer(capacity).ok_or(NO_MEMORY)?;
                state.entries.try_reserve_exact(1).map_err(|_| NO_MEMORY)?;
                let exclusive_key = if let Some(key) = key {
                    let mut copy = String::new();
                    copy.try_reserve_exact(key.len()).map_err(|_| NO_MEMORY)?;
                    copy.push_str(key);
                    Some(copy)
                } else { None };
                let handle = state.next_handle;
                state.next_handle += 1;
                state.entries.push(Entry {
                    _permit: permit,
                    owner, handle, status: Status::Connecting,
                    connect_deadline: Instant::now() + Duration::from_millis(u64::from(timeout_ms)),
                    send: Send::Idle, receive: Some(receive), receive_length: 0,
                    receive_ready: false, receive_chunk: None, streaming, in_message: false,
                    utf8_tail: [0; 4], utf8_tail_len: 0,
                    receive_capacity: capacity, resize_pending: None, resize_error: None,
                    mode_pending: None, mode_error: None,
                    worker_running: true, released: false, exclusive_key,
                });
                handle
            };
            let spawned = (|| {
                let mut url_copy = String::new();
                url_copy.try_reserve_exact(url.len()).map_err(|_| NO_MEMORY)?;
                url_copy.push_str(url);
                let mut ca_copy = crate::prozess::system_puffer(ca.len()).ok_or(NO_MEMORY)?;
                ca_copy.copy_from_slice(ca);
                if !crate::prozess::hilfsfaden(c"eapp_ws", WORKER_STACK, move || {
                    let _completion = Completion { broker: self, handle };
                    if !self.connecting(handle) { return; }
                    let ca = (!ca_copy.is_empty()).then_some(ca_copy.as_slice());
                    let socket = match connector {
                        Connect::Ordinary(connector) => connector(&url_copy, ca),
                        Connect::Controlled(connector) =>
                            connector(&url_copy, ca, &|| self.connecting(handle)),
                    };
                    match socket {
                        Ok(mut socket) => {
                            if self.connected(handle) { self.run(handle, socket.as_mut()); }
                            drop(socket);
                        }
                        Err(code) => self.fail(handle, error(code)),
                    }
                }) { return Err(NO_MEMORY); }
                Ok::<(), i32>(())
            })();
            if let Err(code) = spawned {
                self.state.lock().unwrap_or_else(|e| e.into_inner()).entries.retain(|entry| entry.handle != handle);
                return Err(code);
            }
            Ok(handle)
        }))
    }

    pub fn start(&'static self, owner: u32, url: &str, ca: &[u8], timeout_ms: u32) -> Result<u32, i32> {
        let connector = native_websocket::controlled_connector().map(Connect::Controlled)
            .or_else(|| native_websocket::connector().map(Connect::Ordinary))
            .ok_or(crate::native_ipc::UNSUPPORTED)?;
        self.start_impl(owner, url, ca, timeout_ms, None, connector)
    }

    pub fn start_exclusive(&'static self, owner: u32, key: &str, url: &str, ca: &[u8], timeout_ms: u32) -> Result<u32, i32> {
        let connector = native_websocket::controlled_connector().map(Connect::Controlled)
            .or_else(|| native_websocket::connector().map(Connect::Ordinary))
            .ok_or(crate::native_ipc::UNSUPPORTED)?;
        self.start_impl(owner, url, ca, timeout_ms, Some(key), connector)
    }

    pub fn start_exclusive_bounded(&'static self, owner: u32, key: &str, url: &str, ca: &[u8], timeout_ms: u32, capacity: usize) -> Result<u32, i32> {
        let connector = native_websocket::controlled_connector().map(Connect::Controlled)
            .or_else(|| native_websocket::connector().map(Connect::Ordinary))
            .ok_or(crate::native_ipc::UNSUPPORTED)?;
        self.start_bounded(owner, url, ca, timeout_ms, Some(key), capacity, connector)
    }

    pub fn start_exclusive_stream(&'static self, owner: u32, key: &str, url: &str, ca: &[u8], timeout_ms: u32) -> Result<u32, i32> {
        let connector = native_websocket::controlled_connector().map(Connect::Controlled)
            .or_else(|| native_websocket::connector().map(Connect::Ordinary))
            .ok_or(crate::native_ipc::UNSUPPORTED)?;
        self.start_internal(owner, url, ca, timeout_ms, Some(key), STREAM_RECEIVE, connector, true)
    }

    fn with_entry<T>(&self, owner: u32, handle: u32, f: impl FnOnce(&mut Entry) -> Result<T, i32>) -> Result<T, i32> {
        self.with_entry_notifying(owner, handle, false, f)
    }

    fn with_entry_notifying<T>(&self, owner: u32, handle: u32, notify_changes: bool, f: impl FnOnce(&mut Entry) -> Result<T, i32>) -> Result<T, i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let (result, notify) = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let entry = state.entries.iter_mut().find(|entry|
                    owner != 0 && entry.owner == owner && entry.handle == handle && !entry.released).ok_or(NO_PEER)?;
                let before = entry.observation();
                entry.expire(Instant::now());
                let expired = entry.observation() != before;
                let result = f(entry);
                (result, expired || (notify_changes && entry.observation() != before))
            };
            if notify { notify_owner(owner); }
            result
        }))
    }

    // The event waiter can take the window and IPC locks. Never notify while
    // holding this broker's lock, even on a timeout or an early return.
    fn with_worker_entry<T>(&self, handle: u32, f: impl FnOnce(&mut Entry) -> (T, bool)) -> Option<T> {
        let (result, owner) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let entry = state.entries.iter_mut().find(|entry| entry.handle == handle)?;
            let before = entry.observation();
            let (result, extra_change) = f(entry);
            let changed = !entry.released && (extra_change || entry.observation() != before);
            (result, changed.then_some(entry.owner))
        };
        if let Some(owner) = owner { notify_owner(owner); }
        Some(result)
    }

    pub fn poll(&self, owner: u32, handle: u32) -> Result<Observation, i32> {
        self.with_entry(owner, handle, |entry| Ok(entry.observation()))
    }

    pub fn send(&self, owner: u32, handle: u32, data: &[u8], timeout_ms: u32) -> Result<(), i32> {
        if data.is_empty() || data.len() > MAX_SEND || core::str::from_utf8(data).is_err()
            || !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms) { return Err(INVALID); }
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if !matches!(entry.send, Send::Idle) || entry.resize_pending.is_some() || entry.mode_pending.is_some() { return Err(BUSY); }
            let mut copy = crate::prozess::system_puffer(data.len()).ok_or(NO_MEMORY)?;
            copy.copy_from_slice(data);
            entry.send = Send::Queued(copy, Instant::now() + Duration::from_millis(u64::from(timeout_ms)));
            Ok(())
        })
    }

    pub fn take_send_result(&self, owner: u32, handle: u32) -> Result<Result<(), i32>, i32> {
        self.with_entry(owner, handle, |entry| {
            if !matches!(entry.send, Send::Complete(_)) { return Err(EMPTY); }
            let Send::Complete(result) = core::mem::replace(&mut entry.send, Send::Idle) else { unreachable!() };
            Ok(result)
        })
    }

    pub fn receive(&self, owner: u32, handle: u32, output: &mut [u8]) -> Result<usize, i32> {
        if output.is_empty() || output.len() > MAX_RECEIVE { return Err(INVALID); }
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if entry.streaming { return Err(INVALID); }
            if !entry.receive_ready { return Err(EMPTY); }
            if output.len() < entry.receive_length { return Err(crate::native_ipc::TOO_SMALL); }
            let size = entry.receive_length;
            let buffer = entry.receive.as_ref().ok_or(-9)?;
            output[..size].copy_from_slice(&buffer[..size]);
            entry.receive_length = 0;
            entry.receive_ready = false;
            Ok(size)
        })
    }

    /// Read a range without consuming the message. Acknowledgement explicitly
    /// releases the buffer and allows the worker to receive the next message.
    pub fn receive_part(&self, owner: u32, handle: u32, offset: usize, output: &mut [u8]) -> Result<usize, i32> {
        if output.is_empty() || output.len() > MAX_RECEIVE { return Err(INVALID); }
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if entry.streaming { return Err(INVALID); }
            if !entry.receive_ready { return Err(EMPTY); }
            if offset > entry.receive_length { return Err(INVALID); }
            let size = output.len().min(entry.receive_length - offset);
            let buffer = entry.receive.as_ref().ok_or(-9)?;
            output[..size].copy_from_slice(&buffer[offset..offset + size]);
            Ok(size)
        })
    }

    pub fn acknowledge(&self, owner: u32, handle: u32) -> Result<(), i32> {
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if entry.streaming { return Err(INVALID); }
            if !entry.receive_ready { return Err(EMPTY); }
            entry.receive_length = 0;
            entry.receive_ready = false;
            Ok(())
        })
    }

    pub fn receive_chunk(&self, owner: u32, handle: u32, output: &mut [u8]) -> Result<ReceiveChunk, i32> {
        if output.len() > STREAM_RECEIVE { return Err(INVALID); }
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if !entry.streaming { return Err(INVALID); }
            let chunk = entry.receive_chunk.ok_or(EMPTY)?;
            if output.len() < chunk.length { return Err(crate::native_ipc::TOO_SMALL); }
            let buffer = entry.receive.as_ref().ok_or(-9)?;
            output[..chunk.length].copy_from_slice(&buffer[..chunk.length]);
            entry.receive_length = 0;
            entry.receive_ready = false;
            entry.receive_chunk = None;
            Ok(chunk)
        })
    }

    /// Request a receive-buffer size and retry while BUSY. Any held message
    /// must be consumed before the worker can complete a pending resize.
    pub fn resize_receive(&self, owner: u32, handle: u32, capacity: usize) -> Result<(), i32> {
        if !(MAX_RECEIVE..=MAX_LARGE_RECEIVE).contains(&capacity) { return Err(INVALID); }
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if entry.streaming { return Err(INVALID); }
            if entry.mode_pending.is_some() { return Err(BUSY); }
            if !matches!(entry.send, Send::Idle) { return Err(BUSY); }
            if let Some((_, code)) = entry.resize_error.take() { return Err(code); }
            if entry.resize_pending.is_some() { return Err(BUSY); }
            if entry.receive_capacity == capacity { return Ok(()); }
            entry.resize_pending = Some(capacity);
            Err(BUSY)
        })
    }

    /// Retry after BUSY and drain all held messages before changing modes.
    pub fn set_streaming(&self, owner: u32, handle: u32, enabled: bool) -> Result<(), i32> {
        self.with_entry(owner, handle, |entry| {
            if entry.status != Status::Connected { return Err(NO_PEER); }
            if let Some(code) = entry.mode_error.take() { return Err(code); }
            if entry.mode_pending.is_some() || entry.resize_pending.is_some() { return Err(BUSY); }
            if entry.streaming == enabled { return Ok(()); }
            if entry.receive_ready || entry.in_message || !matches!(entry.send, Send::Idle) {
                return Err(BUSY);
            }
            entry.mode_pending = Some(enabled);
            Err(BUSY)
        })
    }

    pub fn close(&self, owner: u32, handle: u32) -> Result<(), i32> {
        self.with_entry_notifying(owner, handle, true, |entry| {
            if matches!(entry.status, Status::Connecting | Status::Connected) {
                entry.stop(Status::Closed, CANCELLED);
            }
            Ok(())
        })
    }

    pub fn release(&self, owner: u32, handle: u32) -> Result<(), i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let index = state.entries.iter().position(|entry|
                owner != 0 && entry.owner == owner && entry.handle == handle && !entry.released).ok_or(NO_PEER)?;
            if state.entries[index].worker_running {
                let entry = &mut state.entries[index];
                entry.released = true;
                entry.stop(Status::Closed, CANCELLED);
            } else {
                state.entries.remove(index);
            }
            Ok(())
        }))
    }

    pub fn process_end(&self, owner: u32) {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            for entry in state.entries.iter_mut().filter(|entry| entry.owner == owner && entry.worker_running) {
                entry.released = true;
                entry.stop(Status::Closed, CANCELLED);
            }
            state.entries.retain(|entry| entry.owner != owner || entry.worker_running);
        }));
    }

    fn connecting(&self, handle: u32) -> bool {
        self.with_worker_entry(handle, |entry| {
            entry.expire(Instant::now());
            (entry.status == Status::Connecting && !entry.released, false)
        }).unwrap_or(false)
    }

    fn active(&self, handle: u32) -> bool {
        self.with_worker_entry(handle, |entry| {
            entry.expire(Instant::now());
            (entry.status == Status::Connected && !entry.released, false)
        }).unwrap_or(false)
    }

    fn connected(&self, handle: u32) -> bool {
        self.with_worker_entry(handle, |entry| {
            entry.expire(Instant::now());
            if entry.status != Status::Connecting || entry.released { return (false, false); }
            entry.status = Status::Connected;
            (true, false)
        }).unwrap_or(false)
    }

    fn fail(&self, handle: u32, code: i32) {
        self.with_worker_entry(handle, |entry| {
            entry.expire(Instant::now());
            if matches!(entry.status, Status::Connecting | Status::Connected) {
                entry.stop(Status::Failed(code), code);
            }
            ((), false)
        });
    }

    fn next(&self, handle: u32) -> Work {
        self.with_worker_entry(handle, |entry| {
            entry.expire(Instant::now());
            if entry.released || entry.status != Status::Connected { return (Work::Stop, false); }
            if matches!(entry.send, Send::Queued(..)) {
                let Send::Queued(data, deadline) = core::mem::replace(&mut entry.send, Send::Idle) else { unreachable!() };
                entry.send = Send::InFlight(deadline);
                return (Work::Send(data), false);
            }
            if !entry.receive_ready {
                if let Some(buffer) = entry.receive.take() {
                    return (match entry.resize_pending {
                        Some(capacity) => Work::Resize(buffer, capacity),
                        None => match entry.mode_pending {
                            Some(_) if entry.in_message => Work::Receive(buffer, entry.streaming),
                            Some(enabled) => Work::ChangeMode(buffer, enabled),
                            None => Work::Receive(buffer, entry.streaming),
                        },
                    }, false);
                }
            }
            (Work::Wait, false)
        }).unwrap_or(Work::Stop)
    }

    fn run(&self, handle: u32, socket: &mut dyn Socket) {
        loop {
            match self.next(handle) {
                Work::Stop => break,
                Work::Wait => std::thread::sleep(Duration::from_millis(10)),
                Work::Resize(buffer, capacity) => {
                    let replacement = crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(||
                        receive_buffer(capacity)));
                    if self.with_worker_entry(handle, |entry| {
                        entry.resize_pending = None;
                        match replacement {
                            Some(replacement) => {
                                entry.receive_capacity = capacity;
                                entry.receive = Some(replacement);
                            }
                            None => {
                                entry.resize_error = Some((capacity, NO_MEMORY));
                                entry.receive = Some(buffer);
                            }
                        }
                        ((), true)
                    }).is_none() { break; }
                }
                Work::ChangeMode(buffer, enabled) => {
                    let capacity = if enabled { STREAM_RECEIVE } else { MAX_RECEIVE };
                    let replacement = crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(||
                        receive_buffer(capacity)));
                    let result = if replacement.is_some() { socket.set_streaming(enabled).map_err(error) }
                        else { Err(NO_MEMORY) };
                    if self.with_worker_entry(handle, |entry| {
                        entry.mode_pending = None;
                        match (result, replacement) {
                            (Ok(()), Some(replacement)) => {
                                entry.streaming = enabled;
                                entry.receive_capacity = capacity;
                                entry.receive = Some(replacement);
                            }
                            (Err(code), _) => {
                                entry.mode_error = Some(code);
                                entry.receive = Some(buffer);
                            }
                            _ => unreachable!(),
                        }
                        ((), true)
                    }).is_none() { break; }
                }
                Work::Send(data) => {
                    let result = socket.send_controlled(&data, &|| self.active(handle)).map_err(error);
                    if self.with_worker_entry(handle, |entry| {
                        entry.expire(Instant::now());
                        if entry.status == Status::Connected && matches!(entry.send, Send::InFlight(_)) {
                            entry.send = Send::Complete(result);
                            if let Err(code) = result { entry.stop(Status::Failed(code), code); }
                        }
                        ((), false)
                    }).is_none() { break; }
                }
                Work::Receive(mut buffer, streaming) => {
                    let result = if streaming {
                        socket.receive_chunk_controlled(&mut buffer, &|| self.active(handle)).map_err(error)
                    } else {
                        socket.receive_controlled(&mut buffer, &|| self.active(handle)).map_err(error).and_then(|length| {
                            if length > buffer.len() || core::str::from_utf8(&buffer[..length]).is_err() { Err(INVALID) }
                            else if length == 0 { Ok(None) }
                            else { Ok(Some(ReceiveChunk { length, start: true, end: true })) }
                        })
                    };
                    let idle = matches!(result, Ok(None));
                    if self.with_worker_entry(handle, |entry| {
                        entry.expire(Instant::now());
                        if entry.status == Status::Connected {
                            match result {
                                Ok(Some(chunk)) => {
                                    let valid = chunk.length <= buffer.len() &&
                                        (!streaming || entry.validate_chunk(chunk, &buffer[..chunk.length]).is_ok());
                                    if valid {
                                        entry.receive_length = chunk.length;
                                        entry.receive_ready = true;
                                        entry.receive_chunk = streaming.then_some(chunk);
                                    } else {
                                        entry.stop(Status::Failed(INVALID), INVALID);
                                    }
                                }
                                Ok(None) => {}
                                Err(code) => entry.stop(Status::Failed(code), code),
                            }
                        }
                        entry.receive = Some(buffer);
                        ((), false)
                    }).is_none() { break; }
                    if idle { std::thread::sleep(Duration::from_millis(10)); }
                }
            }
        }
    }

    fn finish(&self, handle: u32) {
        crate::prozess::kern_abschnitt(|| {
            let owner = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let Some(index) = state.entries.iter().position(|entry| entry.handle == handle) else { return };
                if state.entries[index].released {
                    state.entries.remove(index);
                    None
                } else {
                    let entry = &mut state.entries[index];
                    entry.expire(Instant::now());
                    entry.worker_running = false;
                    if matches!(entry.status, Status::Connecting | Status::Connected) {
                        entry.stop(Status::Failed(-9), -9);
                    }
                    Some(entry.owner)
                }
            };
            if let Some(owner) = owner { notify_owner(owner); }
        });
    }
}

pub static BROKER: Broker = Broker::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    static MESSAGES_POOL: SocketPool = SocketPool::new();
    static BLOCKED_POOL: SocketPool = SocketPool::new();
    static READ_BLOCKED_POOL: SocketPool = SocketPool::new();
    static SHARED_POOL: SocketPool = SocketPool::new();
    static CONTROLLED_POOL: SocketPool = SocketPool::new();
    static CONTROLLED_IO_POOL: SocketPool = SocketPool::new();
    static LARGE_POOL: SocketPool = SocketPool::new();
    static RESIZE_POOL: SocketPool = SocketPool::new();
    static MESSAGES: Broker = Broker::with_pool(&MESSAGES_POOL);
    static BLOCKED: Broker = Broker::with_pool(&BLOCKED_POOL);
    static READ_BLOCKED: Broker = Broker::with_pool(&READ_BLOCKED_POOL);
    static SHARED: Broker = Broker::with_pool(&SHARED_POOL);
    static CONTROLLED: Broker = Broker::with_pool(&CONTROLLED_POOL);
    static CONTROLLED_IO: Broker = Broker::with_pool(&CONTROLLED_IO_POOL);
    static LARGE: Broker = Broker::with_pool(&LARGE_POOL);
    static RESIZE: Broker = Broker::with_pool(&RESIZE_POOL);
    static RX_READY: AtomicBool = AtomicBool::new(false);
    static SEND_ENTERED: AtomicBool = AtomicBool::new(false);
    static SEND_RELEASE: AtomicBool = AtomicBool::new(false);
    static CONNECT_ENTERED: AtomicBool = AtomicBool::new(false);
    static CONNECT_RELEASE: AtomicBool = AtomicBool::new(false);
    static DROP_ENTERED: AtomicBool = AtomicBool::new(false);
    static DROP_RELEASE: AtomicBool = AtomicBool::new(false);
    static READ_ENTERED: AtomicBool = AtomicBool::new(false);
    static READ_RELEASE: AtomicBool = AtomicBool::new(false);
    static CONTROLLED_ENTERED: AtomicUsize = AtomicUsize::new(0);
    static CONTROLLED_EXITED: AtomicUsize = AtomicUsize::new(0);
    static CONTROLLED_IO_ENTERED: AtomicBool = AtomicBool::new(false);
    static CONTROLLED_IO_EXITED: AtomicBool = AtomicBool::new(false);
    static LARGE_READY: AtomicBool = AtomicBool::new(false);
    static RESIZE_ENTERED: AtomicBool = AtomicBool::new(false);
    static RESIZE_RELEASE: AtomicBool = AtomicBool::new(false);
    static RESIZE_READY: AtomicBool = AtomicBool::new(false);

    fn wait(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !condition() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(condition());
    }

    fn wait_for(release: &AtomicBool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !release.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    struct MockSocket { slow_drop: bool, messages: bool, slow_read: bool, invalid_read: bool }
    impl Socket for MockSocket {
        fn send(&mut self, data: &[u8]) -> Result<(), i32> {
            if data == b"blocked" {
                SEND_ENTERED.store(true, Ordering::Release);
                wait_for(&SEND_RELEASE);
            }
            if data == b"panic" { panic!("simulated backend failure"); }
            if data == b"fail" { Err(-9) } else { Ok(()) }
        }
        fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
            if self.invalid_read {
                output[0] = 0xff;
                return Ok(1);
            }
            if self.slow_read {
                READ_ENTERED.store(true, Ordering::Release);
                wait_for(&READ_RELEASE);
            }
            if self.messages && RX_READY.swap(false, Ordering::AcqRel) {
                output[..4].copy_from_slice(b"data");
                Ok(4)
            } else {
                Ok(0)
            }
        }
    }
    impl Drop for MockSocket {
        fn drop(&mut self) {
            if self.slow_drop {
                DROP_ENTERED.store(true, Ordering::Release);
                wait_for(&DROP_RELEASE);
            }
        }
    }

    fn connector(url: &str, ca: Option<&[u8]>) -> Result<Box<dyn Socket>, i32> {
        if url.ends_with("/blocked") {
            CONNECT_ENTERED.store(true, Ordering::Release);
            wait_for(&CONNECT_RELEASE);
            if ca != Some(b"original".as_slice()) { return Err(-9); }
            Ok(Box::new(MockSocket { slow_drop: true, messages: false, slow_read: false, invalid_read: false }))
        } else if url.ends_with("/error") {
            Err(-9)
        } else {
            Ok(Box::new(MockSocket {
                slow_drop: false, messages: url.ends_with("/messages"), slow_read: url.ends_with("/blocked-read"),
                invalid_read: url.ends_with("/invalid-read"),
            }))
        }
    }

    fn controlled_connector(_: &str, _: Option<&[u8]>, active: &dyn Fn() -> bool) -> Result<Box<dyn Socket>, i32> {
        CONTROLLED_ENTERED.fetch_add(1, Ordering::Release);
        while active() { std::thread::sleep(Duration::from_millis(1)); }
        CONTROLLED_EXITED.fetch_add(1, Ordering::Release);
        Err(CANCELLED)
    }

    struct CooperativeSocket;
    impl Socket for CooperativeSocket {
        fn send(&mut self, _: &[u8]) -> Result<(), i32> { Ok(()) }
        fn receive(&mut self, _: &mut [u8]) -> Result<usize, i32> { panic!("controlled read expected") }
        fn receive_controlled(&mut self, _: &mut [u8], active: &dyn Fn() -> bool) -> Result<usize, i32> {
            CONTROLLED_IO_ENTERED.store(true, Ordering::Release);
            while active() { std::thread::sleep(Duration::from_millis(1)); }
            CONTROLLED_IO_EXITED.store(true, Ordering::Release);
            Err(CANCELLED)
        }
    }

    fn cooperative_connector(_: &str, _: Option<&[u8]>) -> Result<Box<dyn Socket>, i32> {
        Ok(Box::new(CooperativeSocket))
    }

    struct LargeSocket;
    impl Socket for LargeSocket {
        fn send(&mut self, _: &[u8]) -> Result<(), i32> { Ok(()) }
        fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
            if !LARGE_READY.swap(false, Ordering::AcqRel) { return Ok(0); }
            output.fill(b'x');
            Ok(output.len())
        }
    }

    fn large_connector(_: &str, _: Option<&[u8]>) -> Result<Box<dyn Socket>, i32> {
        Ok(Box::new(LargeSocket))
    }

    struct ResizeSocket { first: bool }
    impl Socket for ResizeSocket {
        fn send(&mut self, _: &[u8]) -> Result<(), i32> { Ok(()) }
        fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
            if self.first {
                self.first = false;
                RESIZE_ENTERED.store(true, Ordering::Release);
                wait_for(&RESIZE_RELEASE);
                output[..4].copy_from_slice(b"held");
                return Ok(4);
            }
            if !RESIZE_READY.swap(false, Ordering::AcqRel) { return Ok(0); }
            output.fill(b'x');
            Ok(output.len())
        }
    }

    fn resize_connector(_: &str, _: Option<&[u8]>) -> Result<Box<dyn Socket>, i32> {
        Ok(Box::new(ResizeSocket { first: true }))
    }

    #[test]
    fn resize_waits_for_inflight_reads_and_held_messages() {
        let handle = RESIZE.start_bounded(1, "wss://example.test", &[], 1000, Some("resize"), MAX_RECEIVE, Connect::Ordinary(resize_connector)).unwrap();
        wait(|| RESIZE_ENTERED.load(Ordering::Acquire));
        assert_eq!(RESIZE.resize_receive(2, handle, 65536), Err(NO_PEER));
        assert_eq!(RESIZE.resize_receive(1, handle, MAX_RECEIVE - 1), Err(INVALID));
        assert_eq!(RESIZE.resize_receive(1, handle, 65536), Err(BUSY));
        assert_eq!(RESIZE.send(1, handle, b"request", 1000), Err(BUSY));
        RESIZE_RELEASE.store(true, Ordering::Release);
        wait(|| RESIZE.poll(1, handle).unwrap().receive_length == 4);
        assert_eq!(RESIZE.resize_receive(1, handle, 65536), Err(BUSY));
        let mut bytes = [0; 4];
        assert_eq!(RESIZE.receive_part(1, handle, 0, &mut bytes), Ok(4));
        assert_eq!(&bytes, b"held");
        RESIZE.acknowledge(1, handle).unwrap();
        wait(|| RESIZE.resize_receive(1, handle, 65536) == Ok(()));
        RESIZE_READY.store(true, Ordering::Release);
        wait(|| RESIZE.poll(1, handle).unwrap().receive_length == 65536);
        RESIZE.acknowledge(1, handle).unwrap();
        assert_eq!(RESIZE.resize_receive(1, handle, MAX_RECEIVE), Err(BUSY));
        wait(|| RESIZE.resize_receive(1, handle, MAX_RECEIVE) == Ok(()));
        RESIZE.release(1, handle).unwrap();
        wait(|| RESIZE.state.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn large_messages_are_bounded_owner_scoped_and_explicitly_acknowledged() {
        assert_eq!(LARGE.start_bounded(1, "wss://example.test", &[], 1000, Some("large"), MAX_LARGE_RECEIVE + 1, Connect::Ordinary(large_connector)), Err(INVALID));
        let handle = LARGE.start_bounded(1, "wss://example.test", &[], 1000, Some("large"), MAX_LARGE_RECEIVE, Connect::Ordinary(large_connector)).unwrap();
        wait(|| LARGE.poll(1, handle).unwrap().status == Status::Connected);
        LARGE_READY.store(true, Ordering::Release);
        wait(|| LARGE.poll(1, handle).unwrap().receive_length == MAX_LARGE_RECEIVE);
        let mut bytes = [0; 8];
        assert_eq!(LARGE.receive_part(2, handle, 0, &mut bytes), Err(NO_PEER));
        assert_eq!(LARGE.acknowledge(2, handle), Err(NO_PEER));
        assert_eq!(LARGE.receive(1, handle, &mut bytes), Err(crate::native_ipc::TOO_SMALL));
        assert_eq!(LARGE.receive_part(1, handle, MAX_LARGE_RECEIVE - 3, &mut bytes), Ok(3));
        assert_eq!(&bytes[..3], b"xxx");
        assert_eq!(LARGE.receive_part(1, handle, MAX_LARGE_RECEIVE, &mut bytes), Ok(0));
        assert_eq!(LARGE.receive_part(1, handle, MAX_LARGE_RECEIVE + 1, &mut bytes), Err(INVALID));
        assert_eq!(LARGE.poll(1, handle).unwrap().receive_length, MAX_LARGE_RECEIVE);
        LARGE.acknowledge(1, handle).unwrap();
        assert_eq!(LARGE.acknowledge(1, handle), Err(EMPTY));
        LARGE.release(1, handle).unwrap();
        wait(|| LARGE.state.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn messages_are_bounded_owner_scoped_and_timeout_is_uncertain() {
        assert_eq!(MESSAGES.start_with(0, "wss://example.test", &[], 10, connector), Err(INVALID));
        assert_eq!(MESSAGES.start_with(1, "ws://example.test", b"ca", 10, connector), Err(INVALID));
        let handle = MESSAGES.start_with(1, "wss://example.test/messages", &[], 1000, connector).unwrap();
        wait(|| MESSAGES.poll(1, handle).unwrap().status == Status::Connected);
        assert_eq!(MESSAGES.poll(2, handle), Err(NO_PEER));
        assert_eq!(MESSAGES.send(1, handle, b"", 10), Err(INVALID));
        assert_eq!(MESSAGES.send(1, handle, &[0xff], 10), Err(INVALID));
        assert_eq!(MESSAGES.send(1, handle, &[b'x'; MAX_SEND + 1], 10), Err(INVALID));
        assert_eq!(MESSAGES.send(1, handle, b"hello", 0), Err(INVALID));

        RX_READY.store(true, Ordering::Release);
        wait(|| MESSAGES.poll(1, handle).unwrap().receive_length == 4);
        assert_eq!(MESSAGES.receive(1, handle, &mut [0; 3]), Err(crate::native_ipc::TOO_SMALL));
        let mut output = [0; 4];
        assert_eq!(MESSAGES.receive(1, handle, &mut output), Ok(4));
        assert_eq!(&output, b"data");
        assert_eq!(MESSAGES.receive(1, handle, &mut output), Err(EMPTY));

        MESSAGES.send(1, handle, b"hello", 1000).unwrap();
        wait(|| MESSAGES.poll(1, handle).unwrap().send == SendStatus::Complete(Ok(())));
        assert_eq!(MESSAGES.send(1, handle, b"again", 1000), Err(BUSY));
        assert_eq!(MESSAGES.take_send_result(1, handle), Ok(Ok(())));
        assert_eq!(MESSAGES.take_send_result(1, handle), Err(EMPTY));

        let mut sent = b"blocked".to_vec();
        MESSAGES.send(1, handle, &sent, 100).unwrap();
        sent.fill(0);
        wait(|| SEND_ENTERED.load(Ordering::Acquire));
        wait(|| MESSAGES.poll(1, handle).unwrap().status == Status::TimedOut);
        let observation = MESSAGES.poll(1, handle).unwrap();
        assert!(observation.worker_running);
        assert_eq!(observation.send, SendStatus::Complete(Err(TIMEOUT)));
        assert_eq!(MESSAGES.take_send_result(1, handle), Ok(Err(TIMEOUT)));
        MESSAGES.release(1, handle).unwrap();
        assert_eq!(MESSAGES.poll(1, handle), Err(NO_PEER));
        let other: Vec<_> = (0..MAX_SOCKETS - 1).map(|_| {
            MESSAGES.start_with(2, "wss://example.test/normal", &[], 1000, connector).unwrap()
        }).collect();
        assert_eq!(MESSAGES.start_with(2, "wss://example.test/normal", &[], 1000, connector), Err(BUSY));
        SEND_RELEASE.store(true, Ordering::Release);
        wait(|| MESSAGES.state.lock().unwrap().entries.len() == MAX_SOCKETS - 1);
        for handle in other { MESSAGES.release(2, handle).unwrap(); }
        wait(|| MESSAGES.state.lock().unwrap().entries.is_empty());

        let failed = MESSAGES.start_with(1, "wss://example.test/error", &[], 1000, connector).unwrap();
        wait(|| !MESSAGES.poll(1, failed).unwrap().worker_running);
        assert_eq!(MESSAGES.poll(1, failed).unwrap().status, Status::Failed(-9));
        MESSAGES.release(1, failed).unwrap();

        let invalid = MESSAGES.start_with(1, "wss://example.test/invalid-read", &[], 1000, connector).unwrap();
        wait(|| !MESSAGES.poll(1, invalid).unwrap().worker_running);
        assert_eq!(MESSAGES.poll(1, invalid).unwrap().status, Status::Failed(INVALID));
        MESSAGES.release(1, invalid).unwrap();

        for data in [b"fail".as_slice(), b"panic"] {
            let failed = MESSAGES.start_with(1, "wss://example.test/normal", &[], 1000, connector).unwrap();
            wait(|| MESSAGES.poll(1, failed).unwrap().status == Status::Connected);
            MESSAGES.send(1, failed, data, 1000).unwrap();
            wait(|| !MESSAGES.poll(1, failed).unwrap().worker_running);
            assert_eq!(MESSAGES.poll(1, failed).unwrap().status, Status::Failed(-9));
            assert_eq!(MESSAGES.take_send_result(1, failed), Ok(Err(-9)));
            MESSAGES.release(1, failed).unwrap();
        }
    }

    #[test]
    fn owner_exit_and_stalled_cleanup_keep_the_slot_reserved() {
        let mut ca = b"original".to_vec();
        let blocked = BLOCKED.start_impl(1, "wss://example.test/blocked", &ca, 1000, Some("hati.ha"), Connect::Ordinary(connector)).unwrap();
        wait(|| CONNECT_ENTERED.load(Ordering::Acquire));
        ca.fill(0);
        BLOCKED.process_end(1);
        assert_eq!(BLOCKED.poll(1, blocked), Err(NO_PEER));
        assert_eq!(BLOCKED.start_impl(2, "wss://example.test/normal", &[], 1000, Some("hati.ha"), Connect::Ordinary(connector)), Err(BUSY));

        let mut handles: Vec<_> = (0..MAX_SOCKETS - 2).map(|_| {
            BLOCKED.start_with(2, "wss://example.test/normal", &[], 1000, connector).unwrap()
        }).collect();
        CONNECT_RELEASE.store(true, Ordering::Release);
        wait(|| DROP_ENTERED.load(Ordering::Acquire));
        assert_eq!(BLOCKED.start_impl(2, "wss://example.test/normal", &[], 1000, Some("hati.ha"), Connect::Ordinary(connector)), Err(BUSY));
        handles.push(BLOCKED.start_with(2, "wss://example.test/normal", &[], 1000, connector).unwrap());
        assert_eq!(BLOCKED.start_with(3, "wss://example.test/normal", &[], 1000, connector), Err(BUSY));
        DROP_RELEASE.store(true, Ordering::Release);
        wait(|| BLOCKED.state.lock().unwrap().entries.len() == MAX_SOCKETS - 1);
        let replacement = BLOCKED.start_impl(2, "wss://example.test/normal", &[], 1000, Some("hati.ha"), Connect::Ordinary(connector)).unwrap();
        handles.push(replacement);
        for handle in handles { BLOCKED.release(2, handle).unwrap(); }
        wait(|| BLOCKED.state.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn close_does_not_wait_for_a_stalled_receive() {
        let handle = READ_BLOCKED.start_with(1, "wss://example.test/blocked-read", &[], 1000, connector).unwrap();
        wait(|| READ_ENTERED.load(Ordering::Acquire));
        READ_BLOCKED.close(1, handle).unwrap();
        assert_eq!(READ_BLOCKED.poll(1, handle).unwrap().status, Status::Closed);
        assert!(READ_BLOCKED.poll(1, handle).unwrap().worker_running);
        READ_RELEASE.store(true, Ordering::Release);
        wait(|| !READ_BLOCKED.poll(1, handle).unwrap().worker_running);
        READ_BLOCKED.release(1, handle).unwrap();
    }

    #[test]
    fn synchronous_reservations_share_the_async_socket_limit() {
        let first = SHARED_POOL.reserve().unwrap();
        let second = SHARED_POOL.reserve().unwrap();
        let a = SHARED.start_with(1, "wss://example.test/normal", &[], 1000, connector).unwrap();
        let b = SHARED.start_with(1, "wss://example.test/normal", &[], 1000, connector).unwrap();
        assert_eq!(SHARED.start_with(1, "wss://example.test/normal", &[], 1000, connector), Err(BUSY));
        assert!(matches!(SHARED_POOL.reserve(), Err(BUSY)));
        drop(first);
        let c = SHARED.start_with(1, "wss://example.test/normal", &[], 1000, connector).unwrap();
        SHARED.release(1, a).unwrap();
        SHARED.release(1, b).unwrap();
        SHARED.release(1, c).unwrap();
        wait(|| SHARED.state.lock().unwrap().entries.is_empty());
        drop(second);
        let permits: Vec<_> = (0..MAX_SOCKETS).map(|_| SHARED_POOL.reserve().unwrap()).collect();
        assert!(matches!(SHARED_POOL.reserve(), Err(BUSY)));
        drop(permits);
    }

    #[test]
    fn controlled_connector_observes_close_timeout_and_process_exit() {
        let start = |owner, timeout| CONTROLLED.start_impl(
            owner, "wss://example.test", &[], timeout, None, Connect::Controlled(controlled_connector),
        ).unwrap();
        let first = start(1, 1000);
        wait(|| CONTROLLED_ENTERED.load(Ordering::Acquire) == 1);
        CONTROLLED.close(1, first).unwrap();
        wait(|| CONTROLLED_EXITED.load(Ordering::Acquire) == 1);
        wait(|| !CONTROLLED.poll(1, first).unwrap().worker_running);
        assert_eq!(CONTROLLED.poll(1, first).unwrap().status, Status::Closed);
        CONTROLLED.release(1, first).unwrap();

        let second = start(1, 50);
        wait(|| CONTROLLED_ENTERED.load(Ordering::Acquire) == 2);
        wait(|| CONTROLLED_EXITED.load(Ordering::Acquire) == 2);
        wait(|| !CONTROLLED.poll(1, second).unwrap().worker_running);
        assert_eq!(CONTROLLED.poll(1, second).unwrap().status, Status::TimedOut);
        CONTROLLED.release(1, second).unwrap();

        let third = start(2, 1000);
        wait(|| CONTROLLED_ENTERED.load(Ordering::Acquire) == 3);
        CONTROLLED.process_end(2);
        assert_eq!(CONTROLLED.poll(2, third), Err(NO_PEER));
        wait(|| CONTROLLED_EXITED.load(Ordering::Acquire) == 3);
        wait(|| CONTROLLED.state.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn controlled_receive_observes_owner_exit() {
        let handle = CONTROLLED_IO.start_with(1, "wss://example.test", &[], 1000, cooperative_connector).unwrap();
        wait(|| CONTROLLED_IO_ENTERED.load(Ordering::Acquire));
        CONTROLLED_IO.process_end(1);
        assert_eq!(CONTROLLED_IO.poll(1, handle), Err(NO_PEER));
        wait(|| CONTROLLED_IO_EXITED.load(Ordering::Acquire));
        wait(|| CONTROLLED_IO.state.lock().unwrap().entries.is_empty());
    }
}
