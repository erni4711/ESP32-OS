//! Experimental owner-scoped asynchronous HTTP GET lifecycle.
//!
//! A logical cancellation or timeout does not imply that the blocking backend
//! has stopped. Its slot remains occupied until the worker actually exits.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MAX_OPERATIONS: usize = 2;
const MAX_TIMEOUT_MS: u32 = 120_000;
const WORKER_STACK: usize = 16 * 1024;
pub const MAX_CHUNK: usize = 8192;
static ENABLED: AtomicBool = AtomicBool::new(false);

/// This prototype must not be enabled as a production networking interface.
pub fn enable_experimental() -> bool {
    ENABLED.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

pub fn available() -> bool {
    ENABLED.load(Ordering::Acquire) && crate::native_http::controlled_available()
}

type Worker = fn(&str, &str, &[u8], bool, &mut [u8], &dyn Fn() -> bool) -> Result<(u16, usize), i32>;

fn enough_internal_memory(free: usize, url: usize, token: usize, ca: usize) -> bool {
    let overhead = url.saturating_add(token).saturating_add(ca).saturating_add(WORKER_STACK + 4096);
    free.saturating_sub(overhead) >= crate::netz::NETZ_RESERVE_INTERN
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Ready { http_status: u16, length: usize },
    Failed(i32),
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub status: Status,
    pub worker_running: bool,
}

enum Outcome {
    Pending,
    Ready { status: u16, body: Vec<u8> },
    Failed(i32),
    Cancelled,
    TimedOut,
}

struct Entry {
    owner: u32,
    handle: u32,
    deadline: Instant,
    outcome: Outcome,
    worker_running: bool,
    released: bool,
}

impl Entry {
    fn expire(&mut self, now: Instant) {
        if matches!(self.outcome, Outcome::Pending) && now >= self.deadline {
            self.outcome = Outcome::TimedOut;
        }
    }

    fn observation(&self) -> Observation {
        let status = match &self.outcome {
            Outcome::Pending => Status::Pending,
            Outcome::Ready { status, body } => Status::Ready { http_status: *status, length: body.len() },
            Outcome::Failed(code) => Status::Failed(*code),
            Outcome::Cancelled => Status::Cancelled,
            Outcome::TimedOut => Status::TimedOut,
        };
        Observation { status, worker_running: self.worker_running }
    }
}

struct State {
    entries: Vec<Entry>,
    next_handle: u32,
}

pub struct Broker {
    state: Mutex<State>,
}

struct Completion {
    broker: &'static Broker,
    handle: u32,
}

impl Completion {
    fn finish(mut self, result: Result<(u16, Vec<u8>), i32>) {
        self.broker.finish(self.handle, result);
        self.handle = 0;
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        if self.handle != 0 {
            self.broker.finish(self.handle, Err(-9));
        }
    }
}

impl Broker {
    pub const fn new() -> Self {
        Self { state: Mutex::new(State { entries: Vec::new(), next_handle: 1 }) }
    }

    /// Copies all inputs into OS-owned memory before returning. The worker must
    /// enforce certificate validation and must not forward credentials on redirects.
    fn start_with(
        &'static self, owner: u32, url: &str, token: &str, ca: &[u8], image: bool,
        max_bytes: usize, timeout_ms: u32, worker: Worker,
    ) -> Result<u32, i32> {
        if owner == 0 || !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms)
            || max_bytes == 0 || max_bytes > crate::native_http::MAX_RESPONSE
        {
            return Err(crate::native_ipc::INVALID);
        }
        crate::native_http::validate(url, token, ca, max_bytes + 1)?;
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let handle = {
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if state.entries.len() >= MAX_OPERATIONS || state.next_handle > i32::MAX as u32 {
                    return Err(crate::native_ipc::BUSY);
                }
                if !enough_internal_memory(crate::prozess::intern_frei(), url.len(), token.len(), ca.len()) {
                    return Err(crate::native_ipc::NO_MEMORY);
                }
                state.entries.try_reserve_exact(1).map_err(|_| crate::native_ipc::NO_MEMORY)?;
                let handle = state.next_handle;
                state.next_handle += 1;
                state.entries.push(Entry {
                    owner, handle, deadline: Instant::now() + Duration::from_millis(u64::from(timeout_ms)),
                    outcome: Outcome::Pending, worker_running: true, released: false,
                });
                handle
            };
            let spawned = (|| {
                let mut url_copy = String::new();
                url_copy.try_reserve_exact(url.len()).map_err(|_| crate::native_ipc::NO_MEMORY)?;
                url_copy.push_str(url);
                let mut token_copy = String::new();
                token_copy.try_reserve_exact(token.len()).map_err(|_| crate::native_ipc::NO_MEMORY)?;
                token_copy.push_str(token);
                let mut ca_copy = crate::prozess::system_puffer(ca.len()).ok_or(crate::native_ipc::NO_MEMORY)?;
                ca_copy.copy_from_slice(ca);
                let mut output = crate::prozess::system_puffer(max_bytes + 1).ok_or(crate::native_ipc::NO_MEMORY)?;
                std::thread::Builder::new().name("eapp_http".into()).stack_size(WORKER_STACK).spawn(move || {
                    let completion = Completion { broker: self, handle };
                    if !self.pending(handle) {
                        completion.finish(Err(crate::native_https::CANCELLED));
                        return;
                    }
                    let active = || self.pending(handle);
                    let result = worker(&url_copy, &token_copy, &ca_copy, image, &mut output, &active)
                        .and_then(|(status, size)| {
                        if !(100..=599).contains(&status) || size >= output.len() {
                            return Err(crate::native_ipc::INVALID);
                        }
                        output.truncate(size);
                        Ok((status, output))
                        });
                    completion.finish(result);
                }).map_err(|_| crate::native_ipc::NO_MEMORY)?;
                Ok::<(), i32>(())
            })();
            if let Err(code) = spawned {
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                state.entries.retain(|entry| entry.handle != handle);
                return Err(code);
            }
            Ok(handle)
        }))
    }

    pub fn start(
        &'static self, owner: u32, url: &str, token: &str, ca: &[u8], image: bool,
        max_bytes: usize, timeout_ms: u32,
    ) -> Result<u32, i32> {
        self.start_with(owner, url, token, ca, image, max_bytes, timeout_ms, crate::native_http::get_controlled)
    }

    fn with_entry<T>(
        &self, owner: u32, handle: u32, f: impl FnOnce(&mut Entry) -> Result<T, i32>,
    ) -> Result<T, i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let entry = state.entries.iter_mut().find(|entry|
                owner != 0 && entry.owner == owner && entry.handle == handle && !entry.released)
                .ok_or(crate::native_ipc::NO_PEER)?;
            entry.expire(Instant::now());
            f(entry)
        }))
    }

    pub fn poll(&self, owner: u32, handle: u32) -> Result<Observation, i32> {
        self.with_entry(owner, handle, |entry| Ok(entry.observation()))
    }

    pub fn read(&self, owner: u32, handle: u32, offset: usize, output: &mut [u8]) -> Result<usize, i32> {
        if output.len() > MAX_CHUNK { return Err(crate::native_ipc::INVALID); }
        self.with_entry(owner, handle, |entry| match &entry.outcome {
            Outcome::Ready { body, .. } if offset <= body.len() => {
                let count = output.len().min(body.len() - offset);
                output[..count].copy_from_slice(&body[offset..offset + count]);
                Ok(count)
            }
            Outcome::Ready { .. } => Err(crate::native_ipc::INVALID),
            Outcome::Pending => Err(crate::native_ipc::BUSY),
            Outcome::Failed(code) => Err(*code),
            Outcome::Cancelled => Err(crate::native_https::CANCELLED),
            Outcome::TimedOut => Err(crate::native_ipc::TIMEOUT),
        })
    }

    pub fn cancel(&self, owner: u32, handle: u32) -> Result<(), i32> {
        self.with_entry(owner, handle, |entry| match entry.outcome {
            Outcome::Pending => { entry.outcome = Outcome::Cancelled; Ok(()) }
            _ => Err(crate::native_ipc::BUSY),
        })
    }

    pub fn release(&self, owner: u32, handle: u32) -> Result<(), i32> {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let index = state.entries.iter().position(|entry|
                owner != 0 && entry.owner == owner && entry.handle == handle && !entry.released)
                .ok_or(crate::native_ipc::NO_PEER)?;
            if state.entries[index].worker_running {
                state.entries[index].released = true;
                state.entries[index].outcome = Outcome::Cancelled;
            } else {
                state.entries.remove(index);
            }
            Ok(())
        }))
    }

    pub fn process_end(&self, owner: u32) {
        crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            for entry in state.entries.iter_mut().filter(|entry| entry.owner == owner && entry.worker_running) {
                entry.released = true;
                entry.outcome = Outcome::Cancelled;
            }
            state.entries.retain(|entry| entry.owner != owner || entry.worker_running);
        }));
    }

    fn pending(&self, handle: u32) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = state.entries.iter_mut().find(|entry| entry.handle == handle) else { return false };
        entry.expire(Instant::now());
        !entry.released && matches!(entry.outcome, Outcome::Pending)
    }

    fn finish(&self, handle: u32, result: Result<(u16, Vec<u8>), i32>) {
        crate::prozess::kern_abschnitt(|| {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let Some(index) = state.entries.iter().position(|entry| entry.handle == handle) else { return };
            let entry = &mut state.entries[index];
            entry.expire(Instant::now());
            entry.worker_running = false;
            if entry.released {
                state.entries.remove(index);
            } else if matches!(entry.outcome, Outcome::Pending) {
                entry.outcome = match result {
                    Ok((status, body)) => Outcome::Ready { status, body },
                    Err(code) if code < 0 => Outcome::Failed(code),
                    Err(_) => Outcome::Failed(-9),
                };
            }
        });
    }
}

pub static BROKER: Broker = Broker::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    static TEST_BROKER: Broker = Broker::new();
    static COOPERATIVE_BROKER: Broker = Broker::new();
    static RELEASE: AtomicBool = AtomicBool::new(false);
    static ENTERED: AtomicUsize = AtomicUsize::new(0);
    static COOPERATIVE_STARTED: AtomicUsize = AtomicUsize::new(0);
    static COOPERATIVE_STOPPED: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn worker_stack_and_connection_inputs_preserve_internal_network_reserve() {
        let minimum = crate::netz::NETZ_RESERVE_INTERN + WORKER_STACK + 4096 + 30 + 40 + 50;
        assert!(enough_internal_memory(minimum, 30, 40, 50));
        assert!(!enough_internal_memory(minimum - 1, 30, 40, 50));
        assert!(!enough_internal_memory(usize::MAX, usize::MAX, 1, 0));
    }

    fn worker(
        url: &str, token: &str, ca: &[u8], _: bool, output: &mut [u8], active: &dyn Fn() -> bool,
    ) -> Result<(u16, usize), i32> {
        if url.ends_with("/cooperative") {
            COOPERATIVE_STARTED.fetch_add(1, Ordering::Release);
            while active() { std::thread::sleep(Duration::from_millis(1)); }
            COOPERATIVE_STOPPED.fetch_add(1, Ordering::Release);
            return Err(crate::native_https::CANCELLED);
        }
        if url.ends_with("/blocked") || url.ends_with("/copy") {
            ENTERED.fetch_add(1, Ordering::Release);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !RELEASE.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        if url.ends_with("/copy") && (token != "original" || ca != b"original-ca") { return Err(-9); }
        if url.ends_with("/panic") { panic!("simulated backend failure"); }
        if url.ends_with("/invalid") { return Ok((200, output.len())); }
        if url.ends_with("/failure") { return Err(-9); }
        if url.ends_with("/max") {
            let size = output.len() - 1;
            output[..size].fill(b'x');
            return Ok((206, size));
        }
        output[..4].copy_from_slice(b"data");
        Ok((200, 4))
    }

    fn start(owner: u32, suffix: &str, timeout: u32) -> Result<u32, i32> {
        TEST_BROKER.start_with(owner, &format!("https://example.test/{suffix}"), "token", &[], false, 16, timeout, worker)
    }

    fn wait(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !condition() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(condition());
    }

    #[test]
    fn cooperative_worker_observes_cancellation_deadline_and_owner_exit() {
        let start = |owner, timeout| COOPERATIVE_BROKER.start_with(
            owner, "https://example.test/cooperative", "token", &[], false, 16, timeout, worker,
        ).unwrap();
        let cancelled = start(1, 1_000);
        wait(|| COOPERATIVE_STARTED.load(Ordering::Acquire) == 1);
        COOPERATIVE_BROKER.cancel(1, cancelled).unwrap();
        wait(|| COOPERATIVE_STOPPED.load(Ordering::Acquire) == 1);
        wait(|| !COOPERATIVE_BROKER.poll(1, cancelled).unwrap().worker_running);
        assert_eq!(COOPERATIVE_BROKER.poll(1, cancelled).unwrap().status, Status::Cancelled);
        COOPERATIVE_BROKER.release(1, cancelled).unwrap();

        let timed_out = start(1, 50);
        wait(|| COOPERATIVE_STARTED.load(Ordering::Acquire) == 2);
        wait(|| COOPERATIVE_STOPPED.load(Ordering::Acquire) == 2);
        wait(|| !COOPERATIVE_BROKER.poll(1, timed_out).unwrap().worker_running);
        assert_eq!(COOPERATIVE_BROKER.poll(1, timed_out).unwrap().status, Status::TimedOut);
        COOPERATIVE_BROKER.release(1, timed_out).unwrap();

        let exited = start(2, 1_000);
        wait(|| COOPERATIVE_STARTED.load(Ordering::Acquire) == 3);
        COOPERATIVE_BROKER.process_end(2);
        wait(|| COOPERATIVE_STOPPED.load(Ordering::Acquire) == 3);
        wait(|| COOPERATIVE_BROKER.poll(2, exited) == Err(crate::native_ipc::NO_PEER));
    }

    #[test]
    fn requests_own_their_memory_and_retain_slots_until_workers_stop() {
        assert_eq!(TEST_BROKER.start_with(0, "https://example.test", "token", &[], false, 16, 10, worker),
            Err(crate::native_ipc::INVALID));
        assert_eq!(TEST_BROKER.start_with(1, "https://example.test", "token", &[], false, 0, 10, worker),
            Err(crate::native_ipc::INVALID));
        assert_eq!(TEST_BROKER.start_with(
            1, "https://example.test", "token", &[], false, crate::native_http::MAX_RESPONSE + 1, 10, worker,
        ), Err(crate::native_ipc::INVALID));
        assert_eq!(TEST_BROKER.start_with(1, "https://example.test", "token", &[], false, 16, 0, worker),
            Err(crate::native_ipc::INVALID));
        assert_eq!(TEST_BROKER.start_with(1, "https://user@example.test", "token", &[], false, 16, 10, worker),
            Err(crate::native_ipc::INVALID));
        RELEASE.store(false, Ordering::Release);
        ENTERED.store(0, Ordering::Release);
        let mut url = String::from("https://example.test/copy");
        let mut token = String::from("original");
        let mut ca = Vec::from(&b"original-ca"[..]);
        let copied = TEST_BROKER.start_with(1, &url, &token, &ca, false, 16, 1_000, worker).unwrap();
        wait(|| ENTERED.load(Ordering::Acquire) == 1);
        url.clear();
        token.clear();
        ca.fill(0);
        RELEASE.store(true, Ordering::Release);
        wait(|| !TEST_BROKER.poll(1, copied).unwrap().worker_running);
        assert_eq!(TEST_BROKER.poll(1, copied).unwrap().status, Status::Ready { http_status: 200, length: 4 });
        TEST_BROKER.release(1, copied).unwrap();
        let handle = start(1, "ok", 1_000).unwrap();
        wait(|| !TEST_BROKER.poll(1, handle).unwrap().worker_running);
        assert_eq!(TEST_BROKER.poll(2, handle), Err(crate::native_ipc::NO_PEER));
        assert_eq!(TEST_BROKER.poll(1, handle).unwrap().status, Status::Ready { http_status: 200, length: 4 });
        let mut bytes = [0; 3];
        assert_eq!(TEST_BROKER.read(1, handle, 1, &mut bytes), Ok(3));
        assert_eq!(&bytes, b"ata");
        assert_eq!(TEST_BROKER.read(1, handle, 4, &mut bytes), Ok(0));
        assert_eq!(TEST_BROKER.read(1, handle, 5, &mut bytes), Err(crate::native_ipc::INVALID));
        assert_eq!(TEST_BROKER.read(1, handle, 0, &mut [0; MAX_CHUNK + 1]), Err(crate::native_ipc::INVALID));
        assert_eq!(TEST_BROKER.cancel(1, handle), Err(crate::native_ipc::BUSY));
        TEST_BROKER.release(1, handle).unwrap();
        assert_eq!(TEST_BROKER.poll(1, handle), Err(crate::native_ipc::NO_PEER));
        let max = TEST_BROKER.start_with(1, "https://example.test/max", "token", &[], false,
            crate::native_http::MAX_RESPONSE, 1_000, worker).unwrap();
        wait(|| !TEST_BROKER.poll(1, max).unwrap().worker_running);
        assert_eq!(TEST_BROKER.poll(1, max).unwrap().status,
            Status::Ready { http_status: 206, length: crate::native_http::MAX_RESPONSE });
        let mut last = [0; MAX_CHUNK];
        assert_eq!(TEST_BROKER.read(1, max, crate::native_http::MAX_RESPONSE - MAX_CHUNK, &mut last),
            Ok(MAX_CHUNK));
        assert!(last.iter().all(|byte| *byte == b'x'));
        TEST_BROKER.release(1, max).unwrap();

        RELEASE.store(false, Ordering::Release);
        ENTERED.store(0, Ordering::Release);
        let barrier = std::sync::Barrier::new(8);
        let results = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8).map(|_| scope.spawn(|| {
                barrier.wait();
                start(1, "blocked", 3_000)
            })).collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).collect::<Vec<_>>()
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), MAX_OPERATIONS);
        assert_eq!(results.iter().filter(|result| **result == Err(crate::native_ipc::BUSY)).count(), 6);
        wait(|| ENTERED.load(Ordering::Acquire) == MAX_OPERATIONS);
        for handle in results.into_iter().flatten() {
            TEST_BROKER.release(1, handle).unwrap();
        }
        RELEASE.store(true, Ordering::Release);
        wait(|| TEST_BROKER.state.lock().unwrap().entries.is_empty());

        RELEASE.store(false, Ordering::Release);
        ENTERED.store(0, Ordering::Release);
        let first = start(1, "blocked", 1_000).unwrap();
        let second = start(2, "blocked", 1_000).unwrap();
        wait(|| ENTERED.load(Ordering::Acquire) == 2);
        assert_eq!(start(3, "ok", 1_000), Err(crate::native_ipc::BUSY));
        TEST_BROKER.cancel(1, first).unwrap();
        assert_eq!(TEST_BROKER.poll(1, first).unwrap(),
            Observation { status: Status::Cancelled, worker_running: true });
        assert_eq!(TEST_BROKER.read(1, first, 0, &mut bytes), Err(crate::native_https::CANCELLED));
        TEST_BROKER.release(1, first).unwrap();
        TEST_BROKER.process_end(2);
        assert_eq!(TEST_BROKER.poll(2, second), Err(crate::native_ipc::NO_PEER));
        assert_eq!(start(3, "ok", 1_000), Err(crate::native_ipc::BUSY));
        RELEASE.store(true, Ordering::Release);
        wait(|| TEST_BROKER.state.lock().unwrap().entries.is_empty());

        RELEASE.store(false, Ordering::Release);
        let timeout = start(1, "blocked", 200).unwrap();
        wait(|| ENTERED.load(Ordering::Acquire) == 3);
        wait(|| matches!(TEST_BROKER.poll(1, timeout).unwrap().status, Status::TimedOut));
        assert!(TEST_BROKER.poll(1, timeout).unwrap().worker_running);
        assert_eq!(TEST_BROKER.read(1, timeout, 0, &mut bytes), Err(crate::native_ipc::TIMEOUT));
        RELEASE.store(true, Ordering::Release);
        wait(|| !TEST_BROKER.poll(1, timeout).unwrap().worker_running);
        assert_eq!(TEST_BROKER.poll(1, timeout).unwrap().status, Status::TimedOut);
        TEST_BROKER.release(1, timeout).unwrap();

        for (suffix, status) in [("invalid", crate::native_ipc::INVALID), ("failure", -9), ("panic", -9)] {
            let handle = start(1, suffix, 1_000).unwrap();
            wait(|| !TEST_BROKER.poll(1, handle).unwrap().worker_running);
            assert_eq!(TEST_BROKER.poll(1, handle).unwrap().status, Status::Failed(status));
            TEST_BROKER.release(1, handle).unwrap();
        }
        assert!(TEST_BROKER.state.lock().unwrap().entries.is_empty());
    }
}
