//! Process-owned text WebSockets for trusted native apps.
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicUsize, Ordering};

// A 255-byte Home Assistant base URL plus "/api/websocket".
pub const MAX_URL: usize = 269;
pub const MAX_CA: usize = 8192;
pub const MAX_SEND: usize = 8192;
pub const MAX_RECEIVE: usize = 32 * 1024;
pub(crate) const MAX_SOCKETS: usize = 4;

pub(crate) struct SocketPool(AtomicUsize);

impl SocketPool {
    pub(crate) const fn new() -> Self { Self(AtomicUsize::new(0)) }

    pub(crate) fn reserve(&'static self) -> Result<SocketPermit, i32> {
        let mut used = self.0.load(Ordering::Acquire);
        loop {
            if used >= MAX_SOCKETS { return Err(crate::native_ipc::BUSY); }
            match self.0.compare_exchange_weak(used, used + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Ok(SocketPermit(self)),
                Err(current) => used = current,
            }
        }
    }
}

pub(crate) struct SocketPermit(&'static SocketPool);

impl Drop for SocketPermit {
    fn drop(&mut self) { self.0.0.fetch_sub(1, Ordering::AcqRel); }
}

pub(crate) static SOCKET_POOL: SocketPool = SocketPool::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiveChunk {
    pub length: usize,
    pub start: bool,
    pub end: bool,
}

/// Adapters own all connection data and must not retain caller buffers.
pub trait Socket: Send {
    fn send(&mut self, data: &[u8]) -> Result<(), i32>;
    /// Returns zero when no message is ready.
    fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32>;
    fn send_controlled(&mut self, data: &[u8], active: &dyn Fn() -> bool) -> Result<(), i32> {
        if !active() { return Err(crate::native_https::CANCELLED); }
        self.send(data)
    }
    fn receive_controlled(&mut self, output: &mut [u8], active: &dyn Fn() -> bool) -> Result<usize, i32> {
        if !active() { return Err(crate::native_https::CANCELLED); }
        self.receive(output)
    }
    fn receive_chunk_controlled(
        &mut self, _output: &mut [u8], _active: &dyn Fn() -> bool,
    ) -> Result<Option<ReceiveChunk>, i32> {
        Err(crate::native_ipc::UNSUPPORTED)
    }
    fn set_streaming(&mut self, _enabled: bool) -> Result<(), i32> {
        Err(crate::native_ipc::UNSUPPORTED)
    }
}

pub type Connector = fn(&str, Option<&[u8]>) -> Result<Box<dyn Socket>, i32>;
pub type ControlledConnector = fn(&str, Option<&[u8]>, &dyn Fn() -> bool) -> Result<Box<dyn Socket>, i32>;
static CONNECTOR: OnceLock<Connector> = OnceLock::new();
static CONTROLLED_CONNECTOR: OnceLock<ControlledConnector> = OnceLock::new();

struct Entry {
    _permit: SocketPermit,
    pid: u32,
    handle: u32,
    slot: usize,
    state: EntryState,
    retry_at: Option<std::time::Instant>,
    cleanup_error_logged: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryState {
    Connecting,
    Active,
    Closing,
    Orphaned,
    Reaping,
}

struct Slot {
    pid: u32,
    handle: u32,
    socket: Option<Box<dyn Socket>>,
}

struct State {
    sockets: Vec<Entry>,
    next_handle: u32,
}

static STATE: Mutex<State> = Mutex::new(State { sockets: Vec::new(), next_handle: 1 });
// Never wait for a slot while holding STATE; slot cleanup also updates STATE.
static SLOTS: [Mutex<Slot>; MAX_SOCKETS] =
    [const { Mutex::new(Slot { pid: 0, handle: 0, socket: None }) }; MAX_SOCKETS];

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        f(&mut STATE.lock().unwrap_or_else(|error| error.into_inner()))
    }))
}

/// The firmware registers a connector once. It must validate TLS certificates.
pub fn set_connector(connector: Connector) -> bool {
    CONNECTOR.set(connector).is_ok()
}

/// Controlled connectors may use the callback only during the call.
pub fn set_controlled_connector(connector: ControlledConnector) -> bool {
    CONTROLLED_CONNECTOR.set(connector).is_ok()
}

fn error(code: i32) -> i32 {
    if code < 0 { code } else { -(crate::datei::FS_FEHLER as i32) }
}

fn close_slot(pid: u32, handle: u32, index: usize) {
    let mut slot = SLOTS[index].lock().unwrap_or_else(|error| error.into_inner());
    if slot.pid == pid && slot.handle == handle {
        slot.socket.take();
        slot.pid = 0;
        slot.handle = 0;
    }
    with_state(|state| state.sockets.retain(|entry| entry.pid != pid || entry.handle != handle));
}

fn active_slot(pid: u32, handle: u32) -> Result<usize, i32> {
    with_state(|state| state.sockets.iter()
        .find(|entry| entry.pid == pid && entry.handle == handle && entry.state == EntryState::Active && pid != 0)
        .map(|entry| entry.slot)
        .ok_or(crate::native_ipc::NO_PEER))
}

fn with_active_socket(
    pid: u32, handle: u32, index: usize, operation: impl FnOnce(&mut dyn Socket) -> i32,
) -> i32 {
    let mut slot = SLOTS[index].lock().unwrap_or_else(|error| error.into_inner());
    if slot.pid != pid || slot.handle != handle || active_slot(pid, handle) != Ok(index) {
        return crate::native_ipc::NO_PEER;
    }
    match slot.socket.as_deref_mut() {
        Some(socket) => operation(socket),
        None => crate::native_ipc::NO_PEER,
    }
}

pub(crate) fn validate(pid: u32, url: &str, ca: &[u8]) -> Result<(), i32> {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("wss://")).or_else(|| url.strip_prefix("ws://"))
    else { return Err(crate::native_ipc::INVALID) };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if pid == 0 || url.len() > MAX_URL || ca.len() > MAX_CA
        || authority.is_empty() || authority.contains('@') || url.contains('#')
        || !url.bytes().all(|byte| byte.is_ascii_graphic())
        || ca.contains(&0)
    {
        return Err(crate::native_ipc::INVALID);
    }
    if !ca.is_empty() && (url.starts_with("http://") || url.starts_with("ws://")) {
        return Err(crate::native_ipc::INVALID);
    }
    Ok(())
}

pub(crate) fn connector() -> Option<Connector> { CONNECTOR.get().copied() }
pub(crate) fn controlled_connector() -> Option<ControlledConnector> { CONTROLLED_CONNECTOR.get().copied() }

pub(crate) fn connect(pid: u32, url: &str, ca: &[u8]) -> i32 {
    if let Err(code) = validate(pid, url, ca) { return code; }
    let Some(connector) = CONNECTOR.get() else { return crate::native_ipc::UNSUPPORTED };
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        let reservation = with_state(|state| {
            if state.sockets.len() >= MAX_SOCKETS || state.next_handle > i32::MAX as u32 {
                return Err(crate::native_ipc::BUSY);
            }
            let overhead = ca.len().saturating_add(url.len()).saturating_add(4096);
            if crate::prozess::intern_frei().saturating_sub(overhead) < crate::netz::NETZ_RESERVE_INTERN {
                return Err(crate::native_ipc::NO_MEMORY);
            }
            let permit = SOCKET_POOL.reserve()?;
            state.sockets.try_reserve_exact(1).map_err(|_| crate::native_ipc::NO_MEMORY)?;
            let index = (0..MAX_SOCKETS).find(|index| !state.sockets.iter().any(|entry| entry.slot == *index))
                .ok_or(crate::native_ipc::BUSY)?;
            let handle = state.next_handle;
            state.next_handle += 1;
            state.sockets.push(Entry {
                _permit: permit,
                pid, handle, slot: index, state: EntryState::Connecting,
                retry_at: None, cleanup_error_logged: false,
            });
            Ok((handle, index))
        });
        let (handle, index) = match reservation { Ok(value) => value, Err(code) => return code };
        let mut slot = SLOTS[index].lock().unwrap_or_else(|error| error.into_inner());
        let reserved = with_state(|state| state.sockets.iter().any(|entry|
            entry.pid == pid && entry.handle == handle && entry.state == EntryState::Connecting));
        if !reserved { return crate::native_ipc::NO_PEER; }
        let socket = match connector(url, (!ca.is_empty()).then_some(ca)) {
            Ok(socket) => socket,
            Err(code) => {
                with_state(|state| state.sockets.retain(|entry| entry.pid != pid || entry.handle != handle));
                return error(code);
            }
        };
        let active = with_state(|state| {
            let Some(entry) = state.sockets.iter_mut().find(|entry|
                entry.pid == pid && entry.handle == handle && entry.state == EntryState::Connecting)
            else { return false };
            entry.state = EntryState::Active;
            true
        });
        if active {
            slot.pid = pid;
            slot.handle = handle;
            slot.socket = Some(socket);
            handle as i32
        } else {
            drop(socket);
            crate::native_ipc::NO_PEER
        }
    }))
}

pub(crate) fn send(pid: u32, handle: u32, data: &[u8]) -> i32 {
    if data.is_empty() || data.len() > MAX_SEND || core::str::from_utf8(data).is_err() {
        return crate::native_ipc::INVALID;
    }
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        let index = match active_slot(pid, handle) { Ok(index) => index, Err(code) => return code };
        with_active_socket(pid, handle, index, |socket| socket.send(data).map_or_else(error, |()| 0))
    }))
}

pub(crate) fn receive(pid: u32, handle: u32, output: &mut [u8]) -> i32 {
    if output.is_empty() || output.len() > MAX_RECEIVE { return crate::native_ipc::INVALID; }
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        let index = match active_slot(pid, handle) { Ok(index) => index, Err(code) => return code };
        with_active_socket(pid, handle, index, |socket| match socket.receive(output) {
            Ok(length) if length <= output.len() && core::str::from_utf8(&output[..length]).is_ok() => length as i32,
            Ok(_) => crate::native_ipc::INVALID,
            Err(code) => error(code),
        })
    }))
}

pub(crate) fn close(pid: u32, handle: u32) -> i32 {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        let index = with_state(|state| {
            let entry = state.sockets.iter_mut().find(|entry|
                entry.pid == pid && entry.handle == handle && entry.state == EntryState::Active && pid != 0)?;
            entry.state = EntryState::Closing;
            Some(entry.slot)
        });
        let Some(index) = index else { return crate::native_ipc::NO_PEER };
        close_slot(pid, handle, index);
        0
    }))
}

fn retire_owner(pid: u32) {
    with_state(|state| {
        for entry in &mut state.sockets {
            if entry.pid == pid && matches!(entry.state, EntryState::Connecting | EntryState::Active) {
                entry.state = EntryState::Orphaned;
            }
        }
    });
}

fn retry_cleanup_with(now: std::time::Instant, mut spawn: impl FnMut(u32, u32, usize) -> std::io::Result<()>) {
    let mut pending = [(0, 0, 0); MAX_SOCKETS];
    let count = with_state(|state| {
        let mut count = 0;
        for entry in &mut state.sockets {
            if entry.state == EntryState::Orphaned && entry.retry_at.is_none_or(|retry| now >= retry) {
                entry.state = EntryState::Reaping;
                pending[count] = (entry.pid, entry.handle, entry.slot);
                count += 1;
            }
        }
        count
    });
    for &(pid, handle, index) in &pending[..count] {
        if let Err(error) = spawn(pid, handle, index) {
            let should_log = with_state(|state| {
                if let Some(entry) = state.sockets.iter_mut().find(|entry|
                    entry.pid == pid && entry.handle == handle && entry.state == EntryState::Reaping)
                {
                    entry.state = EntryState::Orphaned;
                    entry.retry_at = Some(now + std::time::Duration::from_secs(1));
                    let should_log = !entry.cleanup_error_logged;
                    entry.cleanup_error_logged = true;
                    should_log
                } else {
                    false
                }
            });
            if should_log {
                crate::sys::debug_text(&format!("WebSocket cleanup worker for pid {pid} failed: {error}"));
            }
        }
    }
}

pub(crate) fn retry_cleanup() {
    crate::prozess::kern_abschnitt(|| retry_cleanup_with(std::time::Instant::now(), spawn_cleanup));
}

fn spawn_cleanup(pid: u32, handle: u32, index: usize) -> std::io::Result<()> {
    std::thread::Builder::new().name("eapp_ws_reap".into()).stack_size(16 * 1024)
        .spawn(move || close_slot(pid, handle, index))
        .map(|_| ())
}

pub(crate) fn process_end(pid: u32) {
    retire_owner(pid);
    retry_cleanup();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    #[test]
    fn websocket_url_accepts_full_hati_base_plus_endpoint() {
        let url = format!("https://ha.example/{}{}", "x".repeat(236), "/api/websocket");
        assert_eq!(url.len(), 269);
        assert_eq!(validate(1, &url, &[]), Ok(()));
        assert_eq!(validate(1, &(url + "x"), &[]), Err(crate::native_ipc::INVALID));
    }
    use std::time::{Duration, Instant};

    static ENTERED: AtomicBool = AtomicBool::new(false);
    static RELEASE: AtomicBool = AtomicBool::new(false);
    static DROP_ENTERED: AtomicBool = AtomicBool::new(false);
    static DROP_RELEASE: AtomicBool = AtomicBool::new(false);
    static TEST_POOL: SocketPool = SocketPool::new();

    struct MockSocket { block: bool, block_drop: bool }
    impl Drop for MockSocket {
        fn drop(&mut self) {
            if self.block_drop {
                DROP_ENTERED.store(true, Ordering::Release);
                while !DROP_RELEASE.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
    impl Socket for MockSocket {
        fn send(&mut self, _: &[u8]) -> Result<(), i32> {
            if self.block {
                ENTERED.store(true, Ordering::Release);
                while !RELEASE.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            Ok(())
        }
        fn receive(&mut self, output: &mut [u8]) -> Result<usize, i32> {
            output[0] = b'x';
            Ok(1)
        }
    }

    fn connector(url: &str, _: Option<&[u8]>) -> Result<Box<dyn Socket>, i32> {
        if url.ends_with("/connect-error") { return Err(-9); }
        if url.ends_with("/slow-connect") {
            ENTERED.store(true, Ordering::Release);
            while !RELEASE.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(Box::new(MockSocket {
            block: url.ends_with("/blocked"),
            block_drop: url.ends_with("/slow-connect") || url.ends_with("/slow-drop"),
        }))
    }

    #[test]
    fn shared_socket_reservations_are_bounded_under_contention() {
        let start = std::sync::Barrier::new(8);
        let reserved = std::sync::Barrier::new(8);
        let results = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8).map(|_| scope.spawn(|| {
                start.wait();
                let result = TEST_POOL.reserve();
                reserved.wait();
                result
            })).collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).collect::<Vec<_>>()
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), MAX_SOCKETS);
        assert_eq!(results.iter().filter(|result| matches!(result, Err(crate::native_ipc::BUSY))).count(), 4);
        drop(results);
        let permits: Vec<_> = (0..MAX_SOCKETS).map(|_| TEST_POOL.reserve().unwrap()).collect();
        drop(permits);
    }

    #[test]
    fn blocked_socket_does_not_block_others_and_close_waits_for_its_operation() {
        assert!(set_connector(connector));
        for url in ["wss://", "wss:///path", "wss://user@example.test", "wss://example.test/#secret"] {
            assert_eq!(connect(1, url, &[]), crate::native_ipc::INVALID);
        }
        assert_eq!(connect(1, "wss://example.test/connect-error", &[]), -9);
        let blocked = connect(1, "wss://example.test/blocked", &[]);
        let other = connect(2, "wss://example.test/other", &[]);
        assert!(blocked > 0 && other > 0);
        let blocked = blocked as u32;
        let other = other as u32;
        let worker = std::thread::spawn(move || send(1, blocked, b"request"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ENTERED.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let entered = ENTERED.load(Ordering::Acquire);
        let (done, completed) = mpsc::channel();
        let independent = std::thread::spawn(move || {
            let mut output = [0];
            let result = (send(2, other, b"ping"), receive(2, other, &mut output), output[0], close(2, other));
            done.send(result).unwrap();
        });
        let (closed, close_result) = mpsc::channel();
        let closer = std::thread::spawn(move || { closed.send(close(1, blocked)).unwrap(); });
        let independent_result = completed.recv_timeout(Duration::from_secs(2));
        let early_close = close_result.recv_timeout(Duration::from_millis(50));
        RELEASE.store(true, Ordering::Release);
        assert_eq!(worker.join().unwrap(), 0);
        independent.join().unwrap();
        closer.join().unwrap();
        assert!(entered);
        assert_eq!(independent_result.unwrap(), (0, 1, b'x', 0));
        assert!(matches!(early_close, Err(mpsc::RecvTimeoutError::Timeout)));
        assert_eq!(close_result.recv_timeout(Duration::from_secs(1)).unwrap(), 0);
        assert_eq!(send(1, blocked, b"late"), crate::native_ipc::NO_PEER);
        assert!(with_state(|state| state.sockets.is_empty()));

        ENTERED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        let connecting = std::thread::spawn(|| connect(3, "wss://example.test/slow-connect", &[]));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ENTERED.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let entered = ENTERED.load(Ordering::Acquire);
        let (cleanup_done, cleanup_result) = mpsc::channel();
        let cleanup = std::thread::spawn(move || {
            process_end(3);
            cleanup_done.send(()).unwrap();
        });
        let cleaned_without_connect = cleanup_result.recv_timeout(Duration::from_secs(2));
        let closing = with_state(|state| state.sockets.iter().any(|entry|
            entry.pid == 3 && matches!(entry.state, EntryState::Orphaned | EntryState::Reaping)));
        let (done, completed) = mpsc::channel();
        let independent = std::thread::spawn(move || {
            let handle = connect(4, "wss://example.test/other", &[]);
            let result = if handle > 0 { close(4, handle as u32) } else { handle };
            done.send(result).unwrap();
        });
        let result = completed.recv_timeout(Duration::from_secs(2));
        RELEASE.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !DROP_ENTERED.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let drop_entered = DROP_ENTERED.load(Ordering::Acquire);
        let (done, completed) = mpsc::channel();
        let during_drop = std::thread::spawn(move || {
            let handle = connect(4, "wss://example.test/other", &[]);
            let result = if handle > 0 { close(4, handle as u32) } else { handle };
            done.send(result).unwrap();
        });
        let drop_result = completed.recv_timeout(Duration::from_secs(2));
        DROP_RELEASE.store(true, Ordering::Release);
        let cancelled = connecting.join().unwrap();
        cleanup.join().unwrap();
        independent.join().unwrap();
        during_drop.join().unwrap();
        assert!(entered && closing && drop_entered);
        assert!(cleaned_without_connect.is_ok());
        assert_eq!(result.unwrap(), 0);
        assert_eq!(drop_result.unwrap(), 0);
        assert_eq!(cancelled, crate::native_ipc::NO_PEER);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !with_state(|state| state.sockets.is_empty()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(with_state(|state| state.sockets.is_empty()));

        DROP_ENTERED.store(false, Ordering::Release);
        DROP_RELEASE.store(false, Ordering::Release);
        let retiring = connect(6, "wss://example.test/slow-drop", &[]);
        assert!(retiring > 0);
        let (done, completed) = mpsc::channel();
        let cleanup = std::thread::spawn(move || {
            process_end(6);
            done.send(()).unwrap();
        });
        let cleanup_result = completed.recv_timeout(Duration::from_secs(2));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !DROP_ENTERED.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let dropping = DROP_ENTERED.load(Ordering::Acquire);
        let invalid = send(6, retiring as u32, b"late");
        let others: Vec<_> = (0..MAX_SOCKETS - 1)
            .map(|_| connect(7, "wss://example.test/other", &[])).collect();
        let full = connect(7, "wss://example.test/other", &[]);
        DROP_RELEASE.store(true, Ordering::Release);
        cleanup.join().unwrap();
        assert!(cleanup_result.is_ok() && dropping);
        assert_eq!(invalid, crate::native_ipc::NO_PEER);
        assert!(others.iter().all(|handle| *handle > 0));
        assert_eq!(full, crate::native_ipc::BUSY);
        for handle in others { assert_eq!(close(7, handle as u32), 0); }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !with_state(|state| state.sockets.is_empty()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(with_state(|state| state.sockets.is_empty()));

        let handles: Vec<_> = (0..MAX_SOCKETS).map(|_| connect(5, "wss://example.test/other", &[])).collect();
        assert!(handles.iter().all(|handle| *handle > 0));
        assert_eq!(connect(5, "wss://example.test/other", &[]), crate::native_ipc::BUSY);
        let stale_handle = handles[0] as u32;
        let stale_slot = active_slot(5, stale_handle).unwrap();
        retire_owner(5);
        assert_eq!(
            with_active_socket(5, stale_handle, stale_slot, |_| panic!("retired socket was used")),
            crate::native_ipc::NO_PEER,
        );
        let now = Instant::now();
        retry_cleanup_with(now, |_, _, _| Err(std::io::Error::other("simulated worker failure")));
        assert!(with_state(|state| state.sockets.iter().all(|entry| entry.state == EntryState::Orphaned)));
        assert_eq!(connect(5, "wss://example.test/other", &[]), crate::native_ipc::BUSY);
        retry_cleanup_with(now + Duration::from_millis(999), |_, _, _| panic!("retry was not delayed"));
        assert!(with_state(|state| state.sockets.len() == MAX_SOCKETS));
        retry_cleanup_with(now + Duration::from_secs(1), spawn_cleanup);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !with_state(|state| state.sockets.is_empty()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(with_state(|state| state.sockets.is_empty()));

        let synchronous: Vec<_> = (0..2).map(|_| connect(8, "wss://example.test/other", &[])).collect();
        assert!(synchronous.iter().all(|handle| *handle > 0));
        let broker = &crate::native_async_websocket::BROKER;
        let asynchronous: Vec<_> = (0..2).map(|_| broker.start(9, "wss://example.test/other", &[], 1000).unwrap()).collect();
        assert_eq!(connect(8, "wss://example.test/other", &[]), crate::native_ipc::BUSY);
        assert_eq!(broker.start(9, "wss://example.test/other", &[], 1000), Err(crate::native_ipc::BUSY));
        for handle in synchronous { assert_eq!(close(8, handle as u32), 0); }
        for handle in asynchronous { broker.release(9, handle).unwrap(); }
        let deadline = Instant::now() + Duration::from_secs(5);
        while SOCKET_POOL.0.load(Ordering::Acquire) != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(SOCKET_POOL.0.load(Ordering::Acquire), 0);
    }
}
