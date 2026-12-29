//! Experimental bounded streaming GET broker. Not exposed as an eapp capability.
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub const MAX_CHUNK: usize = 8192;
const CAPACITY: usize = MAX_CHUNK;
pub const LARGE_CHUNK: usize = 32 * 1024;
const WORKER_STACK: usize = 16 * 1024;
const MAX_TIMEOUT_MS: u32 = 120_000;
const MAX_OPERATIONS: usize = 2;
static ENABLED: AtomicBool = AtomicBool::new(false);

/// This prototype must not be enabled as a production networking interface.
pub fn enable_experimental() -> bool {
    ENABLED.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

pub fn available() -> bool {
    ENABLED.load(Ordering::Acquire) && crate::native_http::streamer_available()
}

pub fn public_available() -> bool {
    available() && crate::native_http::public_streamer_available()
}

fn diagnostic_no_memory(stage: &str) -> i32 {
    let mut bytes = [0; 256];
    let mut output = std::io::Cursor::new(bytes.as_mut_slice());
    let result = write!(
        &mut output,
        "[DEBUG-ha-rest] stage={stage} internal_free={} network_reserve={} system_largest={} system_reserve={}",
        crate::prozess::intern_frei(),
        crate::netz::NETZ_RESERVE_INTERN,
        crate::prozess::system_frei(),
        crate::grafik::RESERVE,
    );
    let length = output.position() as usize;
    if result.is_ok() {
        match std::str::from_utf8(&bytes[..length]) {
            Ok(message) => crate::sys::debug_text(message),
            Err(_) => crate::sys::debug_text("[DEBUG-ha-rest] invalid diagnostic output"),
        }
    } else {
        crate::sys::debug_text("[DEBUG-ha-rest] diagnostic output too large");
    }
    crate::native_ipc::NO_MEMORY
}

pub enum Event<'a> {
    Headers(u16),
    Data(&'a [u8]),
}

pub type Worker = fn(
    &str,
    &str,
    &[u8],
    bool,
    usize,
    &dyn Fn() -> bool,
    &mut dyn FnMut(Event<'_>) -> Result<(), i32>,
) -> Result<(), i32>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Complete,
    Failed(i32),
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub status: Status,
    pub http_status: Option<u16>,
    pub available: usize,
    pub worker_running: bool,
}

struct Entry {
    owner: u32,
    handle: u32,
    deadline: Instant,
    status: Status,
    http_status: Option<u16>,
    buffer: VecDeque<u8>,
    capacity: usize,
    total: usize,
    limit: usize,
    worker_running: bool,
    released: bool,
}

impl Entry {
    fn expire(&mut self) {
        if self.status == Status::Pending && Instant::now() >= self.deadline {
            self.status = Status::TimedOut;
            self.buffer.clear();
        }
    }

    fn error(&self) -> i32 {
        match self.status {
            Status::Failed(code) => code,
            Status::TimedOut => crate::native_ipc::TIMEOUT,
            Status::Cancelled => crate::native_https::CANCELLED,
            _ => crate::native_ipc::BUSY,
        }
    }
}

struct State {
    entries: Vec<Entry>,
    next_handle: u32,
}

pub struct Broker {
    state: Mutex<State>,
    changed: Condvar,
}

impl Broker {
    pub const fn new() -> Self {
        Self { state: Mutex::new(State { entries: Vec::new(), next_handle: 1 }), changed: Condvar::new() }
    }

    /// The worker and callbacks operate only on OS-owned copies, synchronously.
    fn start_with(
        &'static self,
        owner: u32,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        limit: usize,
        timeout_ms: u32,
        worker: Worker,
    ) -> Result<u32, i32> {
        self.start_with_mode(owner, url, token, ca, image, limit, timeout_ms, false, CAPACITY, worker)
    }

    fn start_with_mode(
        &'static self,
        owner: u32,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        limit: usize,
        timeout_ms: u32,
        public: bool,
        capacity: usize,
        worker: Worker,
    ) -> Result<u32, i32> {
        if owner == 0
            || limit == 0
            || limit > crate::native_http::MAX_STREAMED_RESPONSE
            || !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms)
        {
            return Err(crate::native_ipc::INVALID);
        }
        if public {
            if !token.is_empty() { return Err(crate::native_ipc::INVALID); }
            crate::native_http::validate_public_request(url, ca)?;
        } else {
            crate::native_http::validate_request(url, token, ca)?;
        }
        crate::prozess::geschuetzt(|| {
            crate::prozess::kern_abschnitt(|| {
                {
                    let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if state.entries.len() >= MAX_OPERATIONS || state.next_handle > i32::MAX as u32 {
                        return Err(crate::native_ipc::BUSY);
                    }
                }
                let overhead = url
                    .len()
                    .saturating_add(token.len())
                    .saturating_add(ca.len())
                    .saturating_add(if crate::prozess::hilfsfaden_hat_externen_stapel() { 0 } else { WORKER_STACK })
                    .saturating_add(capacity + 4096);
                if crate::prozess::intern_frei().saturating_sub(overhead) < crate::netz::NETZ_RESERVE_INTERN {
                    return Err(diagnostic_no_memory("internal-reserve"));
                }
                let external_stack = if crate::prozess::hilfsfaden_hat_externen_stapel() { WORKER_STACK } else { 0 };
                if capacity.saturating_add(external_stack).saturating_add(crate::grafik::RESERVE)
                    > crate::prozess::system_frei() {
                    return Err(diagnostic_no_memory("system-reserve"));
                }
                let mut url_copy = String::new();
                url_copy.try_reserve_exact(url.len()).map_err(|_| diagnostic_no_memory("url-allocation"))?;
                url_copy.push_str(url);
                let mut token_copy = String::new();
                token_copy.try_reserve_exact(token.len()).map_err(|_| diagnostic_no_memory("token-allocation"))?;
                token_copy.push_str(token);
                let mut ca_copy = crate::prozess::system_puffer(ca.len()).ok_or_else(|| diagnostic_no_memory("ca-allocation"))?;
                ca_copy.copy_from_slice(ca);
                let mut buffer = VecDeque::new();
                buffer.try_reserve_exact(capacity).map_err(|_| diagnostic_no_memory("buffer-allocation"))?;
                let handle = {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if state.entries.len() >= MAX_OPERATIONS || state.next_handle > i32::MAX as u32 {
                        return Err(crate::native_ipc::BUSY);
                    }
                    state.entries.try_reserve_exact(1).map_err(|_| diagnostic_no_memory("entry-allocation"))?;
                    let handle = state.next_handle;
                    state.next_handle += 1;
                    state.entries.push(Entry {
                        owner,
                        handle,
                        deadline: Instant::now() + Duration::from_millis(timeout_ms.into()),
                        status: Status::Pending,
                        http_status: None,
                        buffer,
                        capacity,
                        total: 0,
                        limit,
                        worker_running: true,
                        released: false,
                    });
                    handle
                };
                let spawn = crate::prozess::hilfsfaden(c"eapp_http_stream", WORKER_STACK,
                    move || {
                        struct Finish {
                            broker: &'static Broker,
                            handle: u32,
                        }
                        impl Drop for Finish {
                            fn drop(&mut self) {
                                if self.handle != 0 {
                                    self.broker.finish(self.handle, Err(-9));
                                }
                            }
                        }
                        let mut finish = Finish { broker: self, handle };
                        let active = || self.active(handle);
                        let mut event = |event: Event<'_>| self.accept(handle, event);
                        let result = if active() {
                            worker(&url_copy, &token_copy, &ca_copy, image, limit, &active, &mut event)
                        } else {
                            Err(crate::native_https::CANCELLED)
                        };
                        self.finish(handle, result);
                        finish.handle = 0;
                    },
                );
                if !spawn {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.entries.retain(|entry| entry.handle != handle);
                    return Err(diagnostic_no_memory("worker-spawn"));
                }
                Ok(handle)
            })
        })
    }

    pub fn start(
        &'static self,
        owner: u32,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        limit: usize,
        timeout_ms: u32,
    ) -> Result<u32, i32> {
        self.start_with(owner, url, token, ca, image, limit, timeout_ms, crate::native_http::stream_controlled)
    }

    pub fn start_public(
        &'static self,
        owner: u32,
        url: &str,
        ca: &[u8],
        image: bool,
        limit: usize,
        timeout_ms: u32,
    ) -> Result<u32, i32> {
        self.start_with_mode(owner, url, "", ca, image, limit, timeout_ms, true, CAPACITY, crate::native_http::stream_public_controlled)
    }

    pub fn start_large(
        &'static self,
        owner: u32,
        url: &str,
        token: &str,
        ca: &[u8],
        image: bool,
        limit: usize,
        timeout_ms: u32,
    ) -> Result<u32, i32> {
        self.start_with_mode(owner, url, token, ca, image, limit, timeout_ms, false, LARGE_CHUNK, crate::native_http::stream_controlled)
    }

    fn active(&self, handle: u32) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = state.entries.iter_mut().find(|e| e.handle == handle) else { return false };
        entry.expire();
        !entry.released && entry.status == Status::Pending
    }

    fn accept(&self, handle: u32, event: Event<'_>) -> Result<(), i32> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match event {
            Event::Headers(status) => {
                let entry = state.entries.iter_mut().find(|e| e.handle == handle).ok_or(crate::native_ipc::NO_PEER)?;
                entry.expire();
                if entry.released || entry.status != Status::Pending {
                    return Err(entry.error());
                }
                if entry.http_status.is_some() || !(100..=599).contains(&status) {
                    entry.status = Status::Failed(crate::native_ipc::INVALID);
                    entry.buffer.clear();
                    self.changed.notify_all();
                    return Err(crate::native_ipc::INVALID);
                }
                entry.http_status = Some(status);
            }
            Event::Data(mut bytes) => {
                let entry = state.entries.iter_mut().find(|e| e.handle == handle).ok_or(crate::native_ipc::NO_PEER)?;
                entry.expire();
                if entry.released || entry.status != Status::Pending {
                    return Err(entry.error());
                }
                if entry.http_status.is_none() || bytes.len() > entry.limit.saturating_sub(entry.total) {
                    entry.status = Status::Failed(crate::native_ipc::INVALID);
                    entry.buffer.clear();
                    self.changed.notify_all();
                    return Err(crate::native_ipc::INVALID);
                }
                while !bytes.is_empty() {
                    let entry =
                        state.entries.iter_mut().find(|e| e.handle == handle).ok_or(crate::native_ipc::NO_PEER)?;
                    entry.expire();
                    if entry.released || entry.status != Status::Pending {
                        return Err(entry.error());
                    }
                    let count = bytes.len().min(entry.capacity - entry.buffer.len());
                    entry.buffer.extend(&bytes[..count]);
                    entry.total += count;
                    bytes = &bytes[count..];
                    if !bytes.is_empty() {
                        state = self
                            .changed
                            .wait_timeout(state, Duration::from_millis(100))
                            .unwrap_or_else(|e| e.into_inner())
                            .0;
                    }
                }
            }
        }
        Ok(())
    }

    fn finish(&self, handle: u32, result: Result<(), i32>) {
        crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(index) = state.entries.iter().position(|e| e.handle == handle) else { return };
            let entry = &mut state.entries[index];
            entry.expire();
            entry.worker_running = false;
            if entry.released {
                state.entries.remove(index);
            } else if entry.status == Status::Pending {
                entry.status = match result {
                    Ok(()) if entry.http_status.is_some() => Status::Complete,
                    Err(code) if code < 0 => Status::Failed(code),
                    _ => Status::Failed(crate::native_ipc::INVALID),
                };
                if entry.status != Status::Complete {
                    entry.buffer.clear();
                }
            }
            self.changed.notify_all();
        });
    }

    fn with_entry<T>(
        &self,
        owner: u32,
        handle: u32,
        action: impl FnOnce(&mut Entry) -> Result<T, i32>,
    ) -> Result<T, i32> {
        crate::prozess::geschuetzt(|| {
            crate::prozess::kern_abschnitt(|| {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let entry = state
                    .entries
                    .iter_mut()
                    .find(|e| owner != 0 && e.owner == owner && e.handle == handle && !e.released)
                    .ok_or(crate::native_ipc::NO_PEER)?;
                entry.expire();
                let result = action(entry);
                self.changed.notify_all();
                result
            })
        })
    }

    pub fn poll(&self, owner: u32, handle: u32) -> Result<Observation, i32> {
        self.with_entry(owner, handle, |e| {
            Ok(Observation {
                status: e.status,
                http_status: e.http_status,
                available: e.buffer.len(),
                worker_running: e.worker_running,
            })
        })
    }

    pub fn read(&self, owner: u32, handle: u32, output: &mut [u8]) -> Result<usize, i32> {
        if output.is_empty() || output.len() > LARGE_CHUNK {
            return Err(crate::native_ipc::INVALID);
        }
        self.with_entry(owner, handle, |e| {
            if !matches!(e.status, Status::Pending | Status::Complete) {
                return Err(e.error());
            }
            if e.buffer.is_empty() && e.status == Status::Pending {
                return Err(crate::native_ipc::BUSY);
            }
            let count = output.len().min(e.buffer.len());
            for byte in &mut output[..count] {
                *byte = e.buffer.pop_front().unwrap();
            }
            Ok(count)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    static BROKER: Broker = Broker::new();
    static INVALID_EVENTS: Broker = Broker::new();
    static LARGE: Broker = Broker::new();
    static UNBLOCK: AtomicBool = AtomicBool::new(false);

    fn invalid_events(
        url: &str,
        _: &str,
        _: &[u8],
        _: bool,
        _: usize,
        _: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(Event<'_>) -> Result<(), i32>,
    ) -> Result<(), i32> {
        if url.ends_with("/before-headers") || url.ends_with("/bad-status") {
            let invalid = if url.ends_with("/before-headers") { Event::Data(b"x") } else { Event::Headers(99) };
            assert_eq!(emit(invalid), Err(crate::native_ipc::INVALID));
        } else {
            emit(Event::Headers(200))?;
            emit(Event::Data(b"ok"))?;
            let invalid = if url.ends_with("/duplicate-headers") {
                Event::Headers(200)
            } else {
                Event::Data(b"1234567")
            };
            assert_eq!(emit(invalid), Err(crate::native_ipc::INVALID));
        }
        Ok(())
    }

    fn source(
        url: &str,
        _: &str,
        _: &[u8],
        _: bool,
        _: usize,
        _: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(Event<'_>) -> Result<(), i32>,
    ) -> Result<(), i32> {
        emit(Event::Headers(200))?;
        if url.ends_with("/fail") {
            emit(Event::Data(b"partial"))?;
            return Err(-9);
        }
        if url.ends_with("/stall") {
            while !UNBLOCK.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            return Ok(());
        }
        let data: Vec<u8> = (0..CAPACITY * 3).map(|i| (i % 251) as u8).collect();
        emit(Event::Data(&data))?;
        Ok(())
    }

    fn large_source(
        _: &str, _: &str, _: &[u8], _: bool, limit: usize, _: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(Event<'_>) -> Result<(), i32>,
    ) -> Result<(), i32> {
        emit(Event::Headers(200))?;
        let chunk = [0x5a; CAPACITY];
        let mut sent = 0;
        while sent < limit {
            let count = (limit - sent).min(chunk.len());
            emit(Event::Data(&chunk[..count]))?;
            sent += count;
        }
        Ok(())
    }

    fn wait(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(condition());
    }

    fn start(suffix: &str, timeout: u32) -> u32 {
        BROKER
            .start_with(
                1,
                &format!("https://example.test/{suffix}"),
                "token",
                &[],
                false,
                CAPACITY * 3,
                timeout,
                source,
            )
            .unwrap()
    }

    #[test]
    fn streaming_backpressure_cancellation_and_failure_are_bounded() {
        let handle = start("data", 10_000);
        wait(|| BROKER.poll(1, handle).unwrap().available == CAPACITY);
        let first = BROKER.poll(1, handle).unwrap();
        assert_eq!(first.status, Status::Pending);
        assert_eq!(first.http_status, Some(200));
        assert!(first.worker_running);
        assert_eq!(BROKER.poll(2, handle), Err(crate::native_ipc::NO_PEER));
        assert_eq!(BROKER.read(1, handle, &mut []), Err(crate::native_ipc::INVALID));
        let mut output = [0; 1024];
        let mut total = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while total < CAPACITY * 3 && Instant::now() < deadline {
            match BROKER.read(1, handle, &mut output) {
                Ok(n) => {
                    assert!(output[..n].iter().enumerate().all(|(i, &b)| b == ((total + i) % 251) as u8));
                    total += n;
                }
                Err(code) if code == crate::native_ipc::BUSY => std::thread::sleep(Duration::from_millis(1)),
                other => panic!("unexpected read: {other:?}"),
            }
        }
        assert_eq!(total, CAPACITY * 3);
        wait(|| BROKER.poll(1, handle).unwrap().status == Status::Complete);
        assert_eq!(BROKER.read(1, handle, &mut output), Ok(0));
        BROKER.release(1, handle).unwrap();

        let cancelled = start("data", 10_000);
        wait(|| BROKER.poll(1, cancelled).unwrap().available == CAPACITY);
        BROKER.cancel(1, cancelled).unwrap();
        wait(|| !BROKER.poll(1, cancelled).unwrap().worker_running);
        assert_eq!(BROKER.read(1, cancelled, &mut output), Err(crate::native_https::CANCELLED));
        BROKER.release(1, cancelled).unwrap();

        let timed_out = start("data", 50);
        wait(|| BROKER.poll(1, timed_out).unwrap().status == Status::TimedOut);
        wait(|| !BROKER.poll(1, timed_out).unwrap().worker_running);
        assert_eq!(BROKER.read(1, timed_out, &mut output), Err(crate::native_ipc::TIMEOUT));
        BROKER.release(1, timed_out).unwrap();

        let failed = start("fail", 10_000);
        wait(|| !BROKER.poll(1, failed).unwrap().worker_running);
        assert_eq!(BROKER.poll(1, failed).unwrap().status, Status::Failed(-9));
        assert_eq!(BROKER.read(1, failed, &mut output), Err(-9));
        BROKER.release(1, failed).unwrap();

        let exited = start("data", 10_000);
        wait(|| BROKER.poll(1, exited).unwrap().available == CAPACITY);
        BROKER.process_end(1);
        wait(|| BROKER.poll(1, exited) == Err(crate::native_ipc::NO_PEER));
        wait(|| BROKER.state.lock().unwrap().entries.is_empty());

        UNBLOCK.store(false, Ordering::Release);
        let first = start("stall", 10_000);
        let second = start("stall", 10_000);
        wait(|| BROKER.poll(1, first).unwrap().http_status.is_some());
        wait(|| BROKER.poll(1, second).unwrap().http_status.is_some());
        BROKER.release(1, first).unwrap();
        BROKER.process_end(1);
        assert_eq!(
            BROKER.start_with(2, "https://example.test/data", "token", &[], false, CAPACITY * 3, 10_000, source),
            Err(crate::native_ipc::BUSY)
        );
        UNBLOCK.store(true, Ordering::Release);
        wait(|| BROKER.state.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn invalid_worker_events_cannot_be_reported_as_success() {
        for suffix in ["before-headers", "bad-status", "duplicate-headers", "over-limit"] {
            let handle = INVALID_EVENTS.start_with(
                7, &format!("https://example.test/{suffix}"), "token", &[], false, 8, 10_000, invalid_events,
            ).unwrap();
            wait(|| !INVALID_EVENTS.poll(7, handle).unwrap().worker_running);
            let observation = INVALID_EVENTS.poll(7, handle).unwrap();
            assert_eq!(observation.status, Status::Failed(crate::native_ipc::INVALID));
            assert_eq!(observation.available, 0);
            assert_eq!(INVALID_EVENTS.read(7, handle, &mut [0; 8]), Err(crate::native_ipc::INVALID));
            INVALID_EVENTS.release(7, handle).unwrap();
        }
    }

    #[test]
    fn streams_exactly_32_mib_without_a_full_response_buffer() {
        let maximum = crate::native_http::MAX_STREAMED_RESPONSE;
        assert_eq!(
            LARGE.start_with(10, "https://example.test/image", "token", &[], true, maximum + 1, 30_000, large_source),
            Err(crate::native_ipc::INVALID)
        );
        let handle = LARGE.start_with(
            10, "https://example.test/image", "token", &[], true, maximum, 30_000, large_source,
        ).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut buffer = [0; CAPACITY];
        let mut total = 0;
        while Instant::now() < deadline {
            match LARGE.read(10, handle, &mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    assert!(buffer[..n].iter().all(|&byte| byte == 0x5a));
                    total += n;
                }
                Err(code) if code == crate::native_ipc::BUSY => std::thread::yield_now(),
                other => panic!("unexpected read: {other:?}"),
            }
        }
        assert_eq!(total, maximum);
        assert_eq!(LARGE.poll(10, handle).unwrap().status, Status::Complete);
        LARGE.release(10, handle).unwrap();
    }
}

impl Broker {
    pub fn cancel(&self, owner: u32, handle: u32) -> Result<(), i32> {
        self.with_entry(owner, handle, |e| {
            if e.status != Status::Pending {
                return Err(crate::native_ipc::BUSY);
            }
            e.status = Status::Cancelled;
            e.buffer.clear();
            Ok(())
        })
    }

    pub fn release(&self, owner: u32, handle: u32) -> Result<(), i32> {
        crate::prozess::geschuetzt(|| {
            crate::prozess::kern_abschnitt(|| {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let index = state
                    .entries
                    .iter()
                    .position(|e| owner != 0 && e.owner == owner && e.handle == handle && !e.released)
                    .ok_or(crate::native_ipc::NO_PEER)?;
                if state.entries[index].worker_running {
                    state.entries[index].released = true;
                    state.entries[index].status = Status::Cancelled;
                    state.entries[index].buffer.clear();
                } else {
                    state.entries.remove(index);
                }
                self.changed.notify_all();
                Ok(())
            })
        })
    }

    pub fn process_end(&self, owner: u32) {
        crate::prozess::geschuetzt(|| {
            crate::prozess::kern_abschnitt(|| {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                for entry in state.entries.iter_mut().filter(|e| e.owner == owner && e.worker_running) {
                    entry.released = true;
                    entry.status = Status::Cancelled;
                    entry.buffer.clear();
                }
                state.entries.retain(|e| e.owner != owner || e.worker_running);
                self.changed.notify_all();
            })
        });
    }
}

pub static BROKER: Broker = Broker::new();
