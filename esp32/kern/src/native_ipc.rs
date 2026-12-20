//! Bounded, process-owned local messages for trusted native apps.

use std::sync::Mutex;

pub const MAX_NAME: usize = 32;
pub const MAX_PAYLOAD: usize = 2048;
const MAX_ENDPOINTS: usize = 8;
const MAX_QUEUED: usize = 8;
const MAX_PENDING: usize = 32;
const MAX_PENDING_PER_CLIENT: usize = 8;
const MAX_WATCHES_PER_ENDPOINT: usize = MAX_ENDPOINTS - 1;
const MAX_WATCHES: usize = MAX_ENDPOINTS * MAX_WATCHES_PER_ENDPOINT;

pub const INVALID: i32 = -33;
pub const UNSUPPORTED: i32 = -34;
pub const BUSY: i32 = -35;
pub const NO_PEER: i32 = -36;
pub const TOO_SMALL: i32 = -37;
pub const TIMEOUT: i32 = -38;
pub const PEER_GONE: i32 = -39;
pub const NO_MEMORY: i32 = -30;
pub const EMPTY: i32 = -40;

pub const REQUEST: u32 = 1;
pub const REPLY: u32 = 2;
pub const EVENT: u32 = 3;
pub const FAILURE: u32 = 4;
pub const PEER_EXIT: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct MessageInfo {
    pub kind: u32,
    pub peer: u32,
    pub request_id: u32,
    pub status: i32,
    pub length: u32,
}

struct Message {
    info: MessageInfo,
    data: Vec<u8>,
}

struct Endpoint {
    pid: u32,
    name: [u8; MAX_NAME],
    name_len: usize,
    version: u32,
    queue: Vec<Message>,
    event_wake: bool,
    owner_notification: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingState {
    Waiting,
    Delivered,
    Replied,
    Failed(i32),
}

struct Pending {
    client: u32,
    server: u32,
    id: u32,
    deadline: u64,
    state: PendingState,
}

struct Watch {
    watcher: u32,
    peer: u32,
    exited: bool,
}

struct State {
    endpoints: Vec<Endpoint>,
    pending: Vec<Pending>,
    watches: Vec<Watch>,
}

fn has_internal_room(bytes: usize) -> bool {
    crate::prozess::intern_frei().saturating_sub(bytes.saturating_add(512)) >= crate::netz::NETZ_RESERVE_INTERN
}

impl State {
    const fn new() -> Self {
        Self { endpoints: Vec::new(), pending: Vec::new(), watches: Vec::new() }
    }

    fn endpoint(&self, pid: u32) -> Result<usize, i32> {
        self.endpoints.iter().position(|e| e.pid == pid).ok_or(NO_PEER)
    }

    fn publish(&mut self, pid: u32, name: &str, version: u32) -> Result<(), i32> {
        if pid == 0 || version == 0 || name.is_empty() || name.len() > MAX_NAME
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        {
            return Err(INVALID);
        }
        if self.endpoints.iter().any(|e| e.pid == pid || &e.name[..e.name_len] == name.as_bytes()) {
            return Err(BUSY);
        }
        if self.endpoints.len() == MAX_ENDPOINTS { return Err(BUSY); }
        if !has_internal_room(MAX_ENDPOINTS * core::mem::size_of::<Endpoint>()) { return Err(NO_MEMORY); }
        self.endpoints.try_reserve_exact(1).map_err(|_| NO_MEMORY)?;
        let mut stored = [0; MAX_NAME];
        stored[..name.len()].copy_from_slice(name.as_bytes());
        self.endpoints.push(Endpoint {
            pid, name: stored, name_len: name.len(), version, queue: Vec::new(),
            event_wake: false, owner_notification: false,
        });
        Ok(())
    }

    fn ready(&mut self, pid: u32, now: u64) -> bool {
        let Ok(index) = self.endpoint(pid) else { return false };
        if !self.endpoints[index].event_wake { return false; }
        // A waiter must not create failures for another sleeping process
        // without notifying it.
        self.expire_for(now, Some(pid));
        let notified = core::mem::take(&mut self.endpoints[index].owner_notification);
        notified || !self.endpoints[index].queue.is_empty()
            || self.pending.iter().any(|p| p.client == pid && matches!(p.state, PendingState::Failed(_)))
            || self.watches.iter().any(|w| w.watcher == pid && w.exited)
    }

    fn notify_owner(&mut self, pid: u32) -> Result<(), i32> {
        let index = self.endpoint(pid)?;
        self.endpoints[index].owner_notification = true;
        Ok(())
    }

    fn discover(&self, name: &str, version: u32) -> Result<u32, i32> {
        if name.is_empty() || name.len() > MAX_NAME || version == 0
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        {
            return Err(INVALID);
        }
        let endpoint = self.endpoints.iter().find(|e| &e.name[..e.name_len] == name.as_bytes()).ok_or(NO_PEER)?;
        if endpoint.version != version { return Err(UNSUPPORTED); }
        Ok(endpoint.pid)
    }

    fn expire(&mut self, now: u64) {
        self.expire_for(now, None);
    }

    fn expire_for(&mut self, now: u64, client: Option<u32>) {
        for pending in &mut self.pending {
            if client.is_none_or(|pid| pid == pending.client)
                && matches!(pending.state, PendingState::Waiting | PendingState::Delivered) && now >= pending.deadline {
                pending.state = PendingState::Failed(TIMEOUT);
                if let Some(server) = self.endpoints.iter_mut().find(|e| e.pid == pending.server) {
                    server.queue.retain(|m| !(m.info.kind == REQUEST && m.info.peer == pending.client
                        && m.info.request_id == pending.id));
                }
            }
        }
    }

    fn queue(&mut self, target: usize, info: MessageInfo, payload: &[u8]) -> Result<(), i32> {
        if payload.len() > MAX_PAYLOAD { return Err(INVALID); }
        if !has_internal_room(payload.len() + MAX_QUEUED * core::mem::size_of::<Message>()) {
            return Err(NO_MEMORY);
        }
        let queue = &mut self.endpoints[target].queue;
        if queue.len() == MAX_QUEUED { return Err(BUSY); }
        queue.try_reserve_exact(1).map_err(|_| NO_MEMORY)?;
        let mut data = crate::prozess::system_puffer(payload.len()).ok_or(NO_MEMORY)?;
        data.copy_from_slice(payload);
        queue.push(Message { info, data });
        Ok(())
    }

    fn request(&mut self, client: u32, server: u32, id: u32, timeout_ms: u32, now: u64, payload: &[u8]) -> Result<(), i32> {
        self.expire(now);
        self.endpoint(client)?;
        let target = self.endpoint(server)?;
        if id == 0 || timeout_ms == 0 || client == server || payload.len() > MAX_PAYLOAD {
            return Err(INVALID);
        }
        if self.pending.len() == MAX_PENDING
            || self.pending.iter().filter(|p| p.client == client).count() >= MAX_PENDING_PER_CLIENT
            || self.pending.iter().any(|p| p.client == client && p.id == id)
        {
            return Err(BUSY);
        }
        if !has_internal_room(MAX_PENDING * core::mem::size_of::<Pending>()) { return Err(NO_MEMORY); }
        self.pending.try_reserve_exact(1).map_err(|_| NO_MEMORY)?;
        let deadline = now.saturating_add(u64::from(timeout_ms) * 1_000_000);
        self.queue(target, MessageInfo { kind: REQUEST, peer: client, request_id: id, status: 0, length: payload.len() as u32 }, payload)?;
        self.pending.push(Pending { client, server, id, deadline, state: PendingState::Waiting });
        Ok(())
    }

    fn reply(&mut self, server: u32, client: u32, id: u32, now: u64, payload: &[u8]) -> Result<(), i32> {
        self.expire(now);
        self.endpoint(server)?;
        let target = self.endpoint(client)?;
        let index = self.pending.iter().position(|p| p.client == client && p.server == server && p.id == id
            && p.state == PendingState::Delivered).ok_or(NO_PEER)?;
        self.queue(target, MessageInfo { kind: REPLY, peer: server, request_id: id, status: 0, length: payload.len() as u32 }, payload)?;
        self.pending[index].state = PendingState::Replied;
        Ok(())
    }

    fn event(&mut self, source: u32, target: u32, payload: &[u8]) -> Result<(), i32> {
        self.endpoint(source)?;
        let index = self.endpoint(target)?;
        self.queue(index, MessageInfo { kind: EVENT, peer: source, request_id: 0, status: 0, length: payload.len() as u32 }, payload)
    }

    fn watch(&mut self, watcher: u32, peer: u32) -> Result<(), i32> {
        self.endpoint(watcher)?;
        if watcher == peer { return Err(INVALID); }
        self.endpoint(peer)?;
        if self.watches.len() >= MAX_WATCHES
            || self.watches.iter().filter(|watch| watch.watcher == watcher).count() >= MAX_WATCHES_PER_ENDPOINT
            || self.watches.iter().any(|watch| watch.watcher == watcher && watch.peer == peer)
        {
            return Err(BUSY);
        }
        if !has_internal_room(MAX_WATCHES * core::mem::size_of::<Watch>()) { return Err(NO_MEMORY); }
        self.watches.try_reserve_exact(1).map_err(|_| NO_MEMORY)?;
        self.watches.push(Watch { watcher, peer, exited: false });
        Ok(())
    }

    fn unwatch(&mut self, watcher: u32, peer: u32) -> Result<(), i32> {
        self.endpoint(watcher)?;
        let index = self.watches.iter().position(|watch| watch.watcher == watcher && watch.peer == peer).ok_or(NO_PEER)?;
        self.watches.remove(index);
        Ok(())
    }

    fn cancel(&mut self, client: u32, id: u32) -> Result<(), i32> {
        self.endpoint(client)?;
        let index = self.pending.iter().position(|p| p.client == client && p.id == id).ok_or(NO_PEER)?;
        let pending = self.pending.remove(index);
        for endpoint in &mut self.endpoints {
            if endpoint.pid == pending.server {
                endpoint.queue.retain(|m| !(m.info.kind == REQUEST && m.info.peer == client && m.info.request_id == id));
            } else if endpoint.pid == client {
                endpoint.queue.retain(|m| !(m.info.kind == REPLY && m.info.peer == pending.server && m.info.request_id == id));
            }
        }
        Ok(())
    }

    fn receive(&mut self, pid: u32, now: u64, output: &mut [u8]) -> Result<MessageInfo, i32> {
        self.expire(now);
        let index = self.endpoint(pid)?;
        if let Some(p) = self.pending.iter().position(|p| p.client == pid && matches!(p.state, PendingState::Failed(_))) {
            let pending = self.pending.remove(p);
            let PendingState::Failed(status) = pending.state else { unreachable!() };
            return Ok(MessageInfo { kind: FAILURE, peer: pending.server, request_id: pending.id, status, length: 0 });
        }
        if let Some(index) = self.watches.iter().position(|watch| watch.watcher == pid && watch.exited) {
            let watch = self.watches.remove(index);
            return Ok(MessageInfo { kind: PEER_EXIT, peer: watch.peer, request_id: 0, status: PEER_GONE, length: 0 });
        }
        let Some(message) = self.endpoints[index].queue.first() else { return Err(EMPTY) };
        if message.data.len() > output.len() { return Err(TOO_SMALL); }
        output[..message.data.len()].copy_from_slice(&message.data);
        let message = self.endpoints[index].queue.remove(0);
        if message.info.kind == REQUEST {
            if let Some(pending) = self.pending.iter_mut().find(|p| p.client == message.info.peer
                && p.server == pid && p.id == message.info.request_id && p.state == PendingState::Waiting)
            {
                pending.state = PendingState::Delivered;
            }
        } else if message.info.kind == REPLY {
            self.pending.retain(|p| !(p.client == pid && p.server == message.info.peer
                && p.id == message.info.request_id && p.state == PendingState::Replied));
        }
        Ok(message.info)
    }

    fn process_end(&mut self, pid: u32) {
        self.endpoints.retain(|e| e.pid != pid);
        self.watches.retain(|watch| watch.watcher != pid);
        for watch in &mut self.watches {
            if watch.peer == pid { watch.exited = true; }
        }
        for endpoint in &mut self.endpoints {
            endpoint.queue.retain(|m| m.info.peer != pid || m.info.kind == REPLY);
        }
        self.pending.retain(|p| p.client != pid);
        for p in &mut self.pending {
            if p.server == pid && matches!(p.state, PendingState::Waiting | PendingState::Delivered) {
                p.state = PendingState::Failed(PEER_GONE);
            }
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    crate::prozess::kern_abschnitt(|| f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner())))
}

// Never take the window lock while holding STATE: the event waiter takes them
// in the opposite order to make its readiness check and sleep atomic.
fn with_notification<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let (result, notify) = with_state(|s| {
        let result = f(s);
        (result, s.endpoints.iter().any(|e| e.event_wake))
    });
    if notify {
        crate::prozess::kern_abschnitt(|| {
            let _guard = crate::fenster::welt();
            crate::fenster::wecken();
        });
    }
    result
}

pub(crate) fn enable_event_wake(pid: u32) -> Result<(), i32> {
    with_notification(|s| {
        let index = s.endpoint(pid)?;
        s.endpoints[index].event_wake = true;
        Ok(())
    })
}

/// Latch a coalesced native-event hint for a published owner, including before
/// it opts in. Returns NO_PEER if the endpoint no longer exists. No pointers
/// or work items are retained; process cleanup discards the latch. A worker
/// must call this after releasing its own locks and without the window lock.
pub(crate) fn notify_owner(pid: u32) -> Result<(), i32> {
    with_notification(|s| s.notify_owner(pid))
}

// Called only with the window lock held; it must not notify or take that lock.
pub(crate) fn event_ready(pid: u32, now: u64) -> bool {
    with_state(|s| s.ready(pid, now))
}

// Like event_ready, but the explicit wait reports a missing or disabled
// endpoint instead of silently sleeping forever.
pub(crate) fn wait_ready(pid: u32, now: u64) -> Result<bool, i32> {
    with_state(|s| {
        let index = s.endpoint(pid)?;
        if !s.endpoints[index].event_wake { return Err(INVALID); }
        Ok(s.ready(pid, now))
    })
}

pub(crate) fn publish(pid: u32, name: &str, version: u32) -> Result<(), i32> {
    with_notification(|s| s.publish(pid, name, version))
}

/// Find a published endpoint without claiming it.
pub fn discover(name: &str, version: u32) -> Result<u32, i32> {
    with_state(|s| s.discover(name, version))
}

pub(crate) fn request(pid: u32, peer: u32, id: u32, timeout_ms: u32, now: u64, data: &[u8]) -> Result<(), i32> {
    with_notification(|s| s.request(pid, peer, id, timeout_ms, now, data))
}

pub(crate) fn reply(pid: u32, peer: u32, id: u32, now: u64, data: &[u8]) -> Result<(), i32> {
    with_notification(|s| s.reply(pid, peer, id, now, data))
}

pub(crate) fn event(pid: u32, peer: u32, data: &[u8]) -> Result<(), i32> {
    with_notification(|s| s.event(pid, peer, data))
}

pub(crate) fn receive(pid: u32, now: u64, output: &mut [u8]) -> Result<MessageInfo, i32> {
    with_notification(|s| s.receive(pid, now, output))
}

pub(crate) fn cancel(pid: u32, id: u32) -> Result<(), i32> {
    with_notification(|s| s.cancel(pid, id))
}

pub(crate) fn watch(pid: u32, peer: u32) -> Result<(), i32> {
    with_notification(|s| s.watch(pid, peer))
}

pub(crate) fn unwatch(pid: u32, peer: u32) -> Result<(), i32> {
    with_notification(|s| s.unwatch(pid, peer))
}

pub(crate) fn process_end(pid: u32) {
    with_notification(|s| s.process_end(pid));
}

pub(crate) fn unpublish(pid: u32) -> Result<(), i32> {
    with_notification(|s| {
        s.endpoint(pid)?;
        s.process_end(pid);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_hints_coalesce_are_opt_in_and_are_discarded_on_unpublish() {
        let mut s = State::new();
        s.publish(1, "first", 1).unwrap();
        s.publish(2, "second", 1).unwrap();
        s.notify_owner(1).unwrap();
        s.notify_owner(1).unwrap();
        assert!(!s.ready(1, 0));
        s.endpoints[0].event_wake = true;
        s.endpoints[1].event_wake = true;
        assert!(!s.ready(2, 0));
        assert!(s.ready(1, 0));
        assert!(!s.ready(1, 0));
        s.notify_owner(1).unwrap();
        s.process_end(1);
        assert_eq!(s.notify_owner(1), Err(NO_PEER));
        s.publish(1, "again", 1).unwrap();
        let index = s.endpoint(1).unwrap();
        s.endpoints[index].event_wake = true;
        assert!(!s.ready(1, 0));
    }

    #[test]
    fn request_reply_backpressure_and_timeout() {
        let mut s = State::new();
        s.publish(1, "client", 1).unwrap();
        s.publish(2, "server", 2).unwrap();
        assert_eq!(s.discover("server", 1), Err(UNSUPPORTED));
        assert_eq!(s.discover("server", 2), Ok(2));
        s.request(1, 2, 9, 1, 0, b"hello").unwrap();
        assert_eq!(s.request(1, 2, 9, 1, 0, b""), Err(BUSY));
        assert_eq!(s.receive(2, 0, &mut [0; 2]), Err(TOO_SMALL));
        let mut bytes = [0; 8];
        let message = s.receive(2, 0, &mut bytes).unwrap();
        assert_eq!((message.kind, message.peer, message.request_id, &bytes[..5]), (REQUEST, 1, 9, b"hello".as_slice()));
        s.reply(2, 1, 9, 1, b"ok").unwrap();
        assert_eq!(s.receive(1, 1, &mut bytes).unwrap().kind, REPLY);
        assert_eq!(&bytes[..2], b"ok");
        s.request(1, 2, 9, 1, 0, b"later").unwrap();
        assert_eq!(s.receive(1, 1_000_000, &mut bytes).unwrap().status, TIMEOUT);
        assert_eq!(s.receive(2, 1_000_000, &mut bytes), Err(EMPTY));
        assert_eq!(s.reply(2, 1, 9, 1_000_000, b"late"), Err(NO_PEER));
    }

    #[test]
    fn peer_exit_reclaims_requests_without_losing_completed_replies() {
        let mut s = State::new();
        s.publish(1, "client", 1).unwrap();
        s.publish(2, "server", 1).unwrap();
        s.request(1, 2, 1, 100, 0, b"").unwrap();
        s.request(1, 2, 2, 100, 0, b"").unwrap();
        assert_eq!(s.reply(2, 1, 1, 0, b"early"), Err(NO_PEER));
        s.receive(2, 0, &mut []).unwrap();
        s.reply(2, 1, 1, 0, b"done").unwrap();
        s.process_end(2);
        let mut output = [0; 8];
        let failed = s.receive(1, 0, &mut output).unwrap();
        assert_eq!((failed.kind, failed.request_id, failed.status), (FAILURE, 2, PEER_GONE));
        let reply = s.receive(1, 0, &mut output).unwrap();
        assert_eq!((reply.kind, reply.request_id, &output[..4]), (REPLY, 1, b"done".as_slice()));
        assert!(s.pending.is_empty());
        assert!(s.endpoints[0].queue.is_empty());
    }

    #[test]
    fn peer_watches_survive_full_queues_and_are_reclaimed() {
        let mut s = State::new();
        s.publish(1, "watcher", 1).unwrap();
        s.publish(2, "peer", 1).unwrap();
        s.publish(3, "sender", 1).unwrap();
        assert_eq!(s.watch(1, 1), Err(INVALID));
        assert_eq!(s.watch(1, 4), Err(NO_PEER));
        s.watch(1, 2).unwrap();
        assert_eq!(s.watch(1, 2), Err(BUSY));
        for _ in 0..MAX_QUEUED { s.event(3, 1, b"x").unwrap(); }
        s.process_end(2);
        assert_eq!(s.receive(1, 0, &mut []).unwrap(),
            MessageInfo { kind: PEER_EXIT, peer: 2, request_id: 0, status: PEER_GONE, length: 0 });
        assert!(s.watches.is_empty());
        assert_eq!(s.unwatch(1, 2), Err(NO_PEER));
        s.watch(1, 3).unwrap();
        s.unwatch(1, 3).unwrap();
        s.watch(1, 3).unwrap();
        s.process_end(1);
        assert!(s.watches.is_empty());
    }

    #[test]
    fn pending_peer_exits_cannot_consume_other_watchers_slots() {
        let mut s = State::new();
        s.publish(1, "watcher", 1).unwrap();
        for peer in 2..=8 {
            s.publish(peer, "temporary", 1).unwrap();
            s.watch(1, peer).unwrap();
            s.process_end(peer);
        }
        s.publish(9, "new-peer", 1).unwrap();
        assert_eq!(s.watch(1, 9), Err(BUSY));
        s.publish(10, "other-watcher", 1).unwrap();
        assert_eq!(s.watch(10, 9), Ok(()));
        assert_eq!(s.receive(1, 0, &mut []).unwrap().kind, PEER_EXIT);
        assert_eq!(s.watch(1, 9), Ok(()));
    }

    #[test]
    fn full_queues_and_client_exit_are_bounded() {
        let mut s = State::new();
        s.publish(1, "client", 1).unwrap();
        s.publish(2, "server", 1).unwrap();
        for _ in 0..MAX_QUEUED { s.event(1, 2, b"x").unwrap(); }
        assert_eq!(s.event(1, 2, b"x"), Err(BUSY));
        assert_eq!(s.request(1, 2, 1, 10, 0, b"x"), Err(BUSY));
        assert!(s.pending.is_empty());
        s.process_end(1);
        assert!(s.endpoints[0].queue.is_empty());
        assert_eq!(s.event(1, 2, b"x"), Err(NO_PEER));
    }

    #[test]
    fn cancellation_removes_queued_requests_and_replies_and_rejects_late_reply() {
        let mut s = State::new();
        s.publish(1, "client", 1).unwrap();
        s.publish(2, "server", 1).unwrap();
        s.request(1, 2, 1, 100, 0, b"").unwrap();
        s.cancel(1, 1).unwrap();
        assert_eq!(s.receive(2, 0, &mut []), Err(EMPTY));
        s.request(1, 2, 2, 100, 0, b"").unwrap();
        s.receive(2, 0, &mut []).unwrap();
        s.cancel(1, 2).unwrap();
        assert_eq!(s.reply(2, 1, 2, 0, b""), Err(NO_PEER));
        s.request(1, 2, 3, 100, 0, b"").unwrap();
        s.receive(2, 0, &mut []).unwrap();
        s.reply(2, 1, 3, 0, b"").unwrap();
        s.cancel(1, 3).unwrap();
        assert_eq!(s.receive(1, 0, &mut []), Err(EMPTY));
        assert_eq!(s.cancel(1, 3), Err(NO_PEER));
    }

    #[test]
    fn a_client_cannot_consume_all_pending_slots() {
        let mut s = State::new();
        s.publish(1, "client", 1).unwrap();
        s.publish(2, "server", 1).unwrap();
        for id in 1..=MAX_PENDING_PER_CLIENT as u32 {
            s.request(1, 2, id, 100, 0, b"").unwrap();
            s.receive(2, 0, &mut []).unwrap();
        }
        assert_eq!(s.request(1, 2, 9, 100, 0, b""), Err(BUSY));
        s.cancel(1, 1).unwrap();
        assert_eq!(s.request(1, 2, 9, 100, 0, b""), Ok(()));
    }
}
