//! Experimental Home Assistant WebSocket handshake and bounded message intake.

use alloc::{collections::VecDeque, string::String, vec::Vec};
use esp32os_app::{AsyncTextWebSocket, AsyncWebSocketObservation, AsyncWebSocketSend, AsyncWebSocketStatus, Error};
#[cfg(feature = "experimental-gallery")]
use hati_core::gallery;
#[cfg(feature = "experimental-gallery")]
use hati_core::{gallery_media_json, ha_events::ExternalMessage};
use hati_core::{
    ha, ha_energy, ha_entities,
    ha_handshake::{Handshake, HandshakeError},
};

const HANDSHAKE_TIMEOUT_NS: u64 = 20_000_000_000;
const SEND_TIMEOUT_MS: u32 = 10_000;
const COMMAND_TIMEOUT_NS: u64 = 15_000_000_000;
#[cfg(feature = "experimental-gallery")]
const MEDIA_TIMEOUT_NS: u64 = 75_000_000_000;
const MAX_QUEUED_COMMANDS: usize = 8;
const MAX_ENTITY_SUBSCRIPTIONS: usize = hati_core::ha_entity_set::MAX_SUBSCRIPTIONS;

pub trait Socket {
    fn poll(&self) -> Result<AsyncWebSocketObservation, Error>;
    fn send(&self, message: &str, timeout_ms: u32) -> Result<(), Error>;
    fn take_send_result(&self) -> Result<(), Error>;
    fn receive(&self, output: &mut [u8]) -> Result<usize, Error>;
    fn close(&self) -> Result<(), Error>;
    #[cfg(feature = "experimental-gallery")]
    fn receive_part(&self, _: u32, _: &mut [u8]) -> Result<usize, Error> {
        Err(Error::UNSUPPORTED)
    }
    #[cfg(feature = "experimental-gallery")]
    fn acknowledge(&self) -> Result<(), Error> {
        Err(Error::UNSUPPORTED)
    }
    #[cfg(feature = "experimental-gallery")]
    fn resize_receive(&self, _: u32) -> Result<(), Error> {
        Err(Error::UNSUPPORTED)
    }
}

#[cfg(feature = "experimental-gallery")]
impl Socket for esp32os_app::BoundedAsyncTextWebSocket<'_> {
    fn poll(&self) -> Result<AsyncWebSocketObservation, Error> {
        self.poll()
    }
    fn send(&self, message: &str, timeout_ms: u32) -> Result<(), Error> {
        self.send(message, timeout_ms)
    }
    fn take_send_result(&self) -> Result<(), Error> {
        self.take_send_result()
    }
    fn receive(&self, output: &mut [u8]) -> Result<usize, Error> {
        let count = self.receive_part(0, output)?;
        if count != output.len() {
            return Err(Error::INVALID);
        }
        self.acknowledge()?;
        Ok(count)
    }
    fn close(&self) -> Result<(), Error> {
        self.close()
    }
    fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize, Error> {
        self.receive_part(offset, output)
    }
    fn acknowledge(&self) -> Result<(), Error> {
        self.acknowledge()
    }
    fn resize_receive(&self, capacity: u32) -> Result<(), Error> {
        self.resize_receive(capacity)
    }
}

impl Socket for AsyncTextWebSocket<'_> {
    fn poll(&self) -> Result<AsyncWebSocketObservation, Error> {
        self.poll()
    }
    fn send(&self, message: &str, timeout_ms: u32) -> Result<(), Error> {
        self.send(message, timeout_ms)
    }
    fn take_send_result(&self) -> Result<(), Error> {
        self.take_send_result()
    }
    fn receive(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.receive(output)
    }
    fn close(&self) -> Result<(), Error> {
        self.close()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SessionError {
    Transport(Error),
    Timeout,
    Protocol,
    NoMemory,
    #[cfg(feature = "experimental-gallery")]
    Large(usize),
}

#[derive(Clone, Copy)]
enum WorkKind {
    Command,
    #[cfg(feature = "experimental-gallery")]
    Media,
    Subscribe(u64),
    Unsubscribe(u64),
}

struct Work {
    id: u64,
    message: String,
    kind: WorkKind,
}

#[derive(Clone, Copy)]
enum SubscriptionPhase {
    Pending,
    Active,
    Closing(u64),
}

struct Subscription {
    id: u64,
    entity: String,
    phase: SubscriptionPhase,
}

pub struct Session<S> {
    socket: S,
    token: String,
    handshake: Handshake,
    deadline: u64,
    next_command: u64,
    commands: VecDeque<Work>,
    in_flight: Option<(u64, u64, WorkKind)>,
    subscriptions: Vec<Subscription>,
    last_unsubscribe: Option<(u64, u64)>,
    #[cfg(feature = "experimental-gallery")]
    receive_capacity: u32,
    #[cfg(feature = "experimental-gallery")]
    resize_target: Option<u32>,
}

impl<S: Socket> Session<S> {
    pub fn new(socket: S, token: String, now: u64) -> Self {
        Self {
            socket,
            token,
            handshake: Handshake::default(),
            deadline: now.saturating_add(HANDSHAKE_TIMEOUT_NS),
            next_command: 2,
            commands: VecDeque::new(),
            in_flight: None,
            subscriptions: Vec::new(),
            last_unsubscribe: None,
            #[cfg(feature = "experimental-gallery")]
            receive_capacity: ha::MAX_MESSAGE_BYTES as u32,
            #[cfg(feature = "experimental-gallery")]
            resize_target: None,
        }
    }

    pub fn close(&self) -> Result<(), Error> {
        self.socket.close()
    }

    pub fn into_socket(self) -> S {
        self.socket
    }

    pub fn ready(&self) -> bool {
        self.handshake.ready()
    }

    #[cfg(feature = "experimental-gallery")]
    pub fn large_header(&mut self, length: usize) -> Result<(u64, bool), SessionError> {
        struct Input<'a, S> {
            socket: &'a S,
            offset: usize,
            length: usize,
        }
        impl<S: Socket> gallery_media_json::Input for Input<'_, S> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                if self.offset == self.length {
                    return Ok(0);
                }
                let count = output.len().min(self.length - self.offset);
                let read = self.socket.receive_part(self.offset as u32, &mut output[..count])?;
                if read != count {
                    return Err(Error::INVALID);
                }
                self.offset += read;
                Ok(read)
            }
        }
        if !self.ready() || length <= ha::MAX_MESSAGE_BYTES || length > gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES {
            return Err(SessionError::Protocol);
        }
        let mut input = Input { socket: &self.socket, offset: 0, length };
        let (id, success) = gallery_media_json::result_header(&mut input).map_err(|error| match error {
            gallery_media_json::Error::Input(error) => SessionError::Transport(error),
            gallery_media_json::Error::NoMemory => SessionError::NoMemory,
            _ => SessionError::Protocol,
        })?;
        if self.in_flight.is_some_and(|(pending, _, _)| pending == id) {
            if let Some((_, _, kind)) = self.in_flight.take() {
                self.finish_work(kind, id, success);
            }
        }
        Ok((id, success))
    }

    pub fn queue_command(&mut self, entity: &str, command: ha::Command) -> Result<u64, i32> {
        if !self.ready() {
            return Err(Error::NO_PEER.0);
        }
        if self.commands.len() >= MAX_QUEUED_COMMANDS {
            return Err(Error::BUSY.0);
        }
        let next = self.next_command.checked_add(1).ok_or(-30)?;
        let message = ha::service_message(self.next_command, entity, command).map_err(|error| match error {
            ha::ProtocolError::NoMemory => -30,
            _ => Error::INVALID.0,
        })?;
        self.commands.try_reserve(1).map_err(|_| -30)?;
        let id = self.next_command;
        self.next_command = next;
        self.commands.push_back(Work { id, message, kind: WorkKind::Command });
        Ok(id)
    }

    pub fn queue_energy(&mut self, request: &ha_energy::Request<'_>) -> Result<u64, i32> {
        if !self.ready() {
            return Err(Error::NO_PEER.0);
        }
        if self.commands.len() >= MAX_QUEUED_COMMANDS {
            return Err(Error::BUSY.0);
        }
        let id = self.next_command;
        let next = id.checked_add(1).ok_or(-30)?;
        let message = ha_energy::message(id, request).map_err(|error| match error {
            ha_energy::MessageError::NoMemory => -30,
            ha_energy::MessageError::Invalid => Error::INVALID.0,
        })?;
        self.commands.try_reserve(1).map_err(|_| -30)?;
        self.next_command = next;
        self.commands.push_back(Work { id, message, kind: WorkKind::Command });
        Ok(id)
    }

    #[cfg(feature = "experimental-gallery")]
    pub fn queue_media(&mut self, request: gallery::MediaRequest, content_id: &str) -> Result<u64, i32> {
        self.queue_media_work(|id| gallery::media_request(id, request, content_id))
    }

    #[cfg(feature = "experimental-gallery")]
    pub fn queue_camera_states(&mut self) -> Result<u64, i32> {
        self.queue_media_work(gallery::camera_states_request)
    }

    #[cfg(feature = "experimental-gallery")]
    fn queue_media_work(
        &mut self,
        build: impl FnOnce(u64) -> Result<alloc::string::String, gallery::Error>,
    ) -> Result<u64, i32> {
        if !self.ready() {
            return Err(Error::NO_PEER.0);
        }
        if self.commands.len() >= MAX_QUEUED_COMMANDS {
            return Err(Error::BUSY.0);
        }
        let id = self.next_command;
        let next = id.checked_add(1).ok_or(-30)?;
        let message = build(id).map_err(|error| match error {
            gallery::Error::NoMemory => -30,
            _ => Error::INVALID.0,
        })?;
        self.commands.try_reserve(1).map_err(|_| -30)?;
        self.next_command = next;
        self.commands.push_back(Work { id, message, kind: WorkKind::Media });
        Ok(id)
    }

    pub fn subscribe_entity(&mut self, entity: &str) -> Result<u64, i32> {
        if !self.ready() {
            return Err(Error::NO_PEER.0);
        }
        if !ha::valid_entity_id(entity) {
            return Err(Error::INVALID.0);
        }
        if let Some(subscription) = self.subscriptions.iter().find(|item| item.entity == entity) {
            return match subscription.phase {
                SubscriptionPhase::Pending | SubscriptionPhase::Active => Ok(subscription.id),
                SubscriptionPhase::Closing(_) => Err(Error::BUSY.0),
            };
        }
        if self.commands.len() >= MAX_QUEUED_COMMANDS || self.subscriptions.len() >= MAX_ENTITY_SUBSCRIPTIONS {
            return Err(Error::BUSY.0);
        }
        let next = self.next_command.checked_add(1).ok_or(-30)?;
        let id = self.next_command;
        let message = ha_entities::subscribe_message(id, entity).map_err(|error| match error {
            ha_entities::Error::NoMemory => -30,
            _ => Error::INVALID.0,
        })?;
        let mut name = String::new();
        name.try_reserve_exact(entity.len()).map_err(|_| -30)?;
        name.push_str(entity);
        self.commands.try_reserve(1).map_err(|_| -30)?;
        self.subscriptions.try_reserve(1).map_err(|_| -30)?;
        self.next_command = next;
        self.commands.push_back(Work { id, message, kind: WorkKind::Subscribe(id) });
        self.subscriptions.push(Subscription { id, entity: name, phase: SubscriptionPhase::Pending });
        Ok(id)
    }

    pub fn subscribe_entity_fresh(&mut self, entity: &str) -> Result<u64, i32> {
        if self.subscriptions.iter().any(|item| item.entity == entity) {
            return Err(Error::INVALID.0);
        }
        self.subscribe_entity(entity)
    }

    pub fn unsubscribe_entity(&mut self, subscription_id: u64) -> Result<u64, i32> {
        if !self.ready() {
            return Err(Error::NO_PEER.0);
        }
        let Some(index) = self.subscriptions.iter().position(|item| item.id == subscription_id) else {
            return self
                .last_unsubscribe
                .filter(|(id, _)| *id == subscription_id)
                .map(|(_, request)| request)
                .ok_or(Error::NO_PEER.0);
        };
        match self.subscriptions[index].phase {
            SubscriptionPhase::Pending => return Err(Error::BUSY.0),
            SubscriptionPhase::Closing(id) => return Ok(id),
            SubscriptionPhase::Active => {}
        }
        if self.commands.len() >= MAX_QUEUED_COMMANDS {
            return Err(Error::BUSY.0);
        }
        let next = self.next_command.checked_add(1).ok_or(-30)?;
        let id = self.next_command;
        let message = ha_entities::unsubscribe_message(id, subscription_id).map_err(|error| match error {
            ha_entities::Error::NoMemory => -30,
            _ => Error::INVALID.0,
        })?;
        self.commands.try_reserve(1).map_err(|_| -30)?;
        self.next_command = next;
        self.commands.push_back(Work { id, message, kind: WorkKind::Unsubscribe(subscription_id) });
        self.subscriptions[index].phase = SubscriptionPhase::Closing(id);
        Ok(id)
    }

    fn finish_work(&mut self, kind: WorkKind, id: u64, success: bool) {
        match kind {
            WorkKind::Command => {}
            #[cfg(feature = "experimental-gallery")]
            WorkKind::Media => {}
            WorkKind::Subscribe(subscription) => {
                if let Some(index) = self.subscriptions.iter().position(|item| item.id == subscription) {
                    if success {
                        self.subscriptions[index].phase = SubscriptionPhase::Active;
                    } else {
                        self.subscriptions.remove(index);
                    }
                }
            }
            WorkKind::Unsubscribe(subscription) => {
                if let Some(index) = self.subscriptions.iter().position(|item| item.id == subscription) {
                    if success {
                        self.subscriptions.remove(index);
                        self.last_unsubscribe = Some((subscription, id));
                    } else {
                        self.subscriptions[index].phase = SubscriptionPhase::Active;
                    }
                }
            }
        }
    }

    #[cfg(feature = "experimental-gallery")]
    fn prepare_receive(&mut self, desired: u32) -> Result<bool, SessionError> {
        loop {
            let target = self.resize_target.unwrap_or(desired);
            if self.receive_capacity == target {
                self.resize_target = None;
                if target == desired {
                    return Ok(true);
                }
                continue;
            }
            match self.socket.resize_receive(target) {
                Ok(()) => {
                    self.receive_capacity = target;
                    self.resize_target = None;
                }
                Err(Error::BUSY) => {
                    self.resize_target = Some(target);
                    return Ok(false);
                }
                Err(error) => return Err(SessionError::Transport(error)),
            }
        }
    }

    pub fn tick(&mut self, now: u64, can_receive: bool) -> Result<Option<Vec<u8>>, SessionError> {
        if !self.handshake.ready() && now >= self.deadline {
            return Err(SessionError::Timeout);
        }
        if self.in_flight.is_some_and(|(_, deadline, _)| now >= deadline) {
            return Err(SessionError::Timeout);
        }
        let observation = self.socket.poll().map_err(SessionError::Transport)?;
        match observation.status {
            AsyncWebSocketStatus::Connecting => return Ok(None),
            AsyncWebSocketStatus::Connected => {}
            AsyncWebSocketStatus::Failed(error) => return Err(SessionError::Transport(error)),
            AsyncWebSocketStatus::TimedOut => return Err(SessionError::Timeout),
            AsyncWebSocketStatus::Closed => return Err(SessionError::Transport(Error::NO_PEER)),
        }
        match observation.send {
            AsyncWebSocketSend::Pending => return Ok(None),
            AsyncWebSocketSend::Complete(_) => self.socket.take_send_result().map_err(SessionError::Transport)?,
            AsyncWebSocketSend::Idle => {}
        }
        if self.handshake.ready() && self.in_flight.is_none() {
            #[cfg(feature = "experimental-gallery")]
            let ready = {
                let desired = if self.commands.front().is_some_and(|work| matches!(work.kind, WorkKind::Media)) {
                    gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES as u32
                } else {
                    ha::MAX_MESSAGE_BYTES as u32
                };
                self.prepare_receive(desired)?
            };
            #[cfg(not(feature = "experimental-gallery"))]
            let ready = true;
            if ready {
                if let Some(work) = self.commands.pop_front() {
                    self.socket.send(&work.message, SEND_TIMEOUT_MS).map_err(SessionError::Transport)?;
                    let timeout = match work.kind {
                        #[cfg(feature = "experimental-gallery")]
                        WorkKind::Media => MEDIA_TIMEOUT_NS,
                        _ => COMMAND_TIMEOUT_NS,
                    };
                    self.in_flight = Some((work.id, now.saturating_add(timeout), work.kind));
                }
            }
        }
        if (self.handshake.ready() && !can_receive) || observation.receive_length == 0 {
            return Ok(None);
        }
        let length = observation.receive_length as usize;
        if length > ha::MAX_MESSAGE_BYTES {
            #[cfg(feature = "experimental-gallery")]
            if self.handshake.ready() && length <= gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES {
                return Err(SessionError::Large(length));
            }
            return Err(SessionError::Protocol);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(|_| SessionError::NoMemory)?;
        bytes.resize(length, 0);
        if self.socket.receive(&mut bytes).map_err(SessionError::Transport)? != length {
            return Err(SessionError::Protocol);
        }
        if self.handshake.ready() {
            let message = ha::parse_message_header(&bytes).map_err(|_| SessionError::Protocol)?;
            if let Some(ha::MessageHeader::Result { id, success }) = message {
                #[cfg(feature = "experimental-gallery")]
                if self.in_flight.is_some_and(|(pending, _, kind)| matches!(kind, WorkKind::Media) && pending != id) {
                    return Ok(None);
                }
                if self.in_flight.is_some_and(|(pending, _, _)| pending == id) {
                    if let Some((_, _, kind)) = self.in_flight.take() {
                        self.finish_work(kind, id, success);
                    }
                }
            }
            return Ok(Some(bytes));
        }
        if let Some(message) = ha::parse_message_header(&bytes).map_err(|_| SessionError::Protocol)? {
            if let Some(reply) = self.handshake.accept(&message, &self.token).map_err(|error| match error {
                HandshakeError::NoMemory => SessionError::NoMemory,
                HandshakeError::Protocol(_) => SessionError::Protocol,
            })? {
                self.socket.send(&reply, SEND_TIMEOUT_MS).map_err(SessionError::Transport)?;
            }
        }
        Ok(None)
    }
}

#[cfg(feature = "experimental-gallery")]
impl<S: Socket> ExternalMessage for Session<S> {
    fn read(&mut self, offset: u32, output: &mut [u8]) -> Result<usize, i32> {
        self.socket.receive_part(offset, output).map_err(|error| error.0)
    }
    fn acknowledge(&mut self) -> Result<(), i32> {
        self.socket.acknowledge().map_err(|error| error.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::VecDeque, rc::Rc, string::ToString};
    use core::cell::RefCell;
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
    };

    std::thread_local! {
        static FAIL_NEXT_ALLOCATION: Cell<bool> = const { Cell::new(false) };
        static FAIL_ALLOCATION_SIZE: Cell<Option<usize>> = const { Cell::new(None) };
    }

    struct FailOnce;

    unsafe impl GlobalAlloc for FailOnce {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let fail_size = FAIL_ALLOCATION_SIZE
                .try_with(|size| {
                    if size.get() == Some(layout.size()) && layout.align() == 1 {
                        size.set(None);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if fail_size || FAIL_NEXT_ALLOCATION.try_with(|fail| fail.replace(false)).unwrap_or(false) {
                core::ptr::null_mut()
            } else {
                unsafe { System.alloc(layout) }
            }
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) }
        }
    }

    #[global_allocator]
    static TEST_ALLOCATOR: FailOnce = FailOnce;

    struct State {
        status: AsyncWebSocketStatus,
        send: AsyncWebSocketSend,
        incoming: VecDeque<Vec<u8>>,
        sent: Vec<String>,
        #[cfg(feature = "experimental-gallery")]
        resize_busy: usize,
        #[cfg(feature = "experimental-gallery")]
        resized: Vec<u32>,
        #[cfg(feature = "experimental-gallery")]
        resize_failure: Option<Error>,
    }

    struct Mock(Rc<RefCell<State>>);

    impl Socket for Mock {
        fn poll(&self) -> Result<AsyncWebSocketObservation, Error> {
            let state = self.0.borrow();
            Ok(AsyncWebSocketObservation {
                status: state.status,
                send: state.send,
                receive_length: state.incoming.front().map_or(0, |bytes| bytes.len() as u32),
                worker_running: true,
            })
        }
        fn send(&self, message: &str, _: u32) -> Result<(), Error> {
            let mut state = self.0.borrow_mut();
            state.sent.push(message.to_string());
            state.send = AsyncWebSocketSend::Pending;
            Ok(())
        }
        fn take_send_result(&self) -> Result<(), Error> {
            let mut state = self.0.borrow_mut();
            let result = match state.send {
                AsyncWebSocketSend::Complete(result) => result,
                _ => return Err(Error::INVALID),
            };
            state.send = AsyncWebSocketSend::Idle;
            result
        }
        fn receive(&self, output: &mut [u8]) -> Result<usize, Error> {
            let bytes = self.0.borrow_mut().incoming.pop_front().ok_or(Error::EMPTY)?;
            output.copy_from_slice(&bytes);
            Ok(bytes.len())
        }
        fn close(&self) -> Result<(), Error> {
            Ok(())
        }
        #[cfg(feature = "experimental-gallery")]
        fn resize_receive(&self, capacity: u32) -> Result<(), Error> {
            let mut state = self.0.borrow_mut();
            if let Some(error) = state.resize_failure.take() {
                return Err(error);
            }
            if state.resize_busy > 0 {
                state.resize_busy -= 1;
                return Err(Error::BUSY);
            }
            state.resized.push(capacity);
            Ok(())
        }
    }

    fn setup() -> (Rc<RefCell<State>>, Session<Mock>) {
        let state = Rc::new(RefCell::new(State {
            status: AsyncWebSocketStatus::Connected,
            send: AsyncWebSocketSend::Idle,
            incoming: VecDeque::new(),
            sent: Vec::new(),
            #[cfg(feature = "experimental-gallery")]
            resize_busy: 0,
            #[cfg(feature = "experimental-gallery")]
            resized: Vec::new(),
            #[cfg(feature = "experimental-gallery")]
            resize_failure: None,
        }));
        let session = Session::new(Mock(state.clone()), "secret".to_string(), 0);
        (state, session)
    }

    fn incoming(state: &Rc<RefCell<State>>, bytes: &[u8]) {
        state.borrow_mut().incoming.push_back(bytes.into());
    }

    #[test]
    fn handshake_waits_for_each_send_and_preserves_later_events() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        assert!(state.borrow().sent[0].contains("\"access_token\":\"secret\""));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        assert_eq!(state.borrow().incoming.len(), 1);
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        session.tick(3, true).unwrap();
        assert!(state.borrow().sent[1].contains("\"subscribe_events\""));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(4, true).unwrap();
        assert!(session.handshake.ready());
        incoming(&state, br#"{"type":"pong","id":9}"#);
        session.tick(HANDSHAKE_TIMEOUT_NS + 1, false).unwrap();
        assert_eq!(state.borrow().incoming.len(), 1);
        assert_eq!(session.tick(HANDSHAKE_TIMEOUT_NS + 2, true).unwrap(), Some(br#"{"type":"pong","id":9}"#.to_vec()));
    }

    #[test]
    fn authentication_errors_send_failures_and_deadlines_are_explicit() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_invalid"}"#);
        assert_eq!(session.tick(1, true), Err(SessionError::Protocol));
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Err(Error::IO));
        assert_eq!(session.tick(2, true), Err(SessionError::Transport(Error::IO)));
        let (_, mut session) = setup();
        assert_eq!(session.tick(HANDSHAKE_TIMEOUT_NS, true), Err(SessionError::Timeout));
    }

    #[test]
    fn handshake_allocation_failure_is_reported_without_sending() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        let size = r#"{"access_token":""#.len() + "secret".len() * 2 + r#"","type":"auth"}"#.len();
        FAIL_ALLOCATION_SIZE.with(|fail| fail.set(Some(size)));
        let result = session.tick(1, true);
        let triggered = FAIL_ALLOCATION_SIZE.with(|fail| fail.replace(None).is_none());
        assert!(triggered);
        assert_eq!(result, Err(SessionError::NoMemory));
        assert!(state.borrow().sent.is_empty());
    }

    #[test]
    fn commands_are_bounded_serialized_and_correlated_with_results() {
        let (state, mut session) = setup();
        let command = ha::Command::Light(ha::LightCommand::TurnOn);
        assert_eq!(session.queue_command("light.room", command.clone()), Err(Error::NO_PEER.0));
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        FAIL_NEXT_ALLOCATION.with(|fail| fail.set(true));
        let result = session.queue_command("light.room", command.clone());
        let triggered = FAIL_NEXT_ALLOCATION.with(|fail| !fail.replace(false));
        assert!(triggered);
        assert_eq!(result, Err(-30));
        assert!(session.commands.is_empty());
        for id in 2..10 {
            assert_eq!(session.queue_command("light.room", command.clone()), Ok(id));
        }
        assert_eq!(session.queue_command("light.room", command.clone()), Err(Error::BUSY.0));
        session.tick(4, true).unwrap();
        assert_eq!(state.borrow().sent.len(), 3);
        assert!(state.borrow().sent[2].contains("\"id\":2"));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":99,"success":true}"#);
        session.tick(5, true).unwrap();
        assert_eq!(state.borrow().sent.len(), 3);
        incoming(&state, br#"{"type":"result","id":2,"success":false}"#);
        session.tick(6, true).unwrap();
        session.tick(7, true).unwrap();
        assert_eq!(state.borrow().sent.len(), 4);
        assert!(state.borrow().sent[3].contains("\"id\":3"));
        assert_eq!(session.tick(7 + COMMAND_TIMEOUT_NS, true), Err(SessionError::Timeout));
    }

    #[test]
    fn energy_shares_the_command_slot_and_preserves_results() {
        let (state, mut session) = setup();
        assert_eq!(session.queue_energy(&ha_energy::Request::Preferences), Err(Error::NO_PEER.0));
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        FAIL_NEXT_ALLOCATION.with(|fail| fail.set(true));
        let result = session.queue_energy(&ha_energy::Request::Preferences);
        let triggered = FAIL_NEXT_ALLOCATION.with(|fail| !fail.replace(false));
        assert!(triggered);
        assert_eq!(result, Err(-30));
        assert!(session.commands.is_empty());
        let statistics = ha_energy::Request::Statistics {
            statistic: "sensor.energy",
            start: "2024-01-01T00:00:00Z",
            end: "2024-01-02T00:00:00Z",
        };
        FAIL_NEXT_ALLOCATION.with(|fail| fail.set(true));
        let result = session.queue_energy(&statistics);
        let triggered = FAIL_NEXT_ALLOCATION.with(|fail| !fail.replace(false));
        assert!(triggered);
        assert_eq!(result, Err(-30));
        assert!(session.commands.is_empty());
        assert_eq!(session.queue_energy(&ha_energy::Request::Preferences), Ok(2));
        assert_eq!(session.queue_command("light.room", ha::Command::Light(ha::LightCommand::TurnOn)), Ok(3));
        session.tick(4, true).unwrap();
        assert!(state.borrow().sent[2].contains("energy/get_prefs"));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":99,"success":true}"#);
        session.tick(5, true).unwrap();
        assert_eq!(state.borrow().sent.len(), 3);
        let result = br#"{"type":"result","id":2,"success":true,"result":{"energy_sources":[]}}"#;
        incoming(&state, result);
        assert_eq!(session.tick(6, true).unwrap(), Some(result.to_vec()));
        session.tick(7, true).unwrap();
        assert!(state.borrow().sent[3].contains("call_service"));
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn media_shares_the_command_slot_and_preserves_results() {
        let (state, mut session) = setup();
        let id = "media-source://media_source/local/photos";
        assert_eq!(session.queue_media(gallery::MediaRequest::Browse, id), Err(Error::NO_PEER.0));
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        assert_eq!(session.queue_media(gallery::MediaRequest::Resolve, ""), Err(Error::INVALID.0));
        FAIL_NEXT_ALLOCATION.with(|fail| fail.set(true));
        let result = session.queue_media(gallery::MediaRequest::Browse, id);
        let triggered = FAIL_NEXT_ALLOCATION.with(|fail| !fail.replace(false));
        assert!(triggered);
        assert_eq!(result, Err(-30));
        assert!(session.commands.is_empty());
        assert_eq!(session.queue_media(gallery::MediaRequest::Browse, id), Ok(2));
        assert_eq!(session.queue_energy(&ha_energy::Request::Preferences), Ok(3));
        session.tick(4, true).unwrap();
        assert!(state.borrow().sent[2].contains("media_source/browse_media"));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        let delayed = 4 + COMMAND_TIMEOUT_NS;
        assert_eq!(session.tick(delayed, true), Ok(None));
        incoming(
            &state,
            br#"{"type":"result","id":99,"success":true,"result":{"url":"https://private.test/?signature=secret"}}"#,
        );
        assert_eq!(session.tick(delayed + 1, true), Ok(None));
        assert_eq!(state.borrow().sent.len(), 3);
        let result = br#"{"type":"result","id":2,"success":true,"result":{"children":[]}}"#;
        incoming(&state, result);
        assert_eq!(session.tick(delayed + 2, true).unwrap(), Some(result.to_vec()));
        session.tick(delayed + 3, true).unwrap();
        assert!(state.borrow().sent[3].contains("energy/get_prefs"));
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn media_waits_for_receive_resize_without_blocking_other_messages() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        session.queue_media(gallery::MediaRequest::Browse, "media-source://photos").unwrap();
        session.queue_energy(&ha_energy::Request::Preferences).unwrap();
        state.borrow_mut().resize_busy = 2;
        let unrelated = br#"{"type":"pong","id":99}"#;
        incoming(&state, unrelated);
        assert_eq!(session.tick(4, true).unwrap(), Some(unrelated.to_vec()));
        assert_eq!(session.tick(5, true).unwrap(), None);
        assert_eq!(state.borrow().sent.len(), 2);
        session.tick(6, true).unwrap();
        assert!(state.borrow().sent[2].contains("media_source/browse_media"));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":2,"success":true,"result":{"children":[]}}"#);
        session.tick(7, true).unwrap();
        session.tick(8, true).unwrap();
        assert!(state.borrow().sent[3].contains("energy/get_prefs"));
        assert_eq!(
            state.borrow().resized,
            [gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES as u32, ha::MAX_MESSAGE_BYTES as u32,]
        );
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn media_resize_allocation_failure_prevents_sending() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        session.queue_media(gallery::MediaRequest::Browse, "media-source://photos").unwrap();
        state.borrow_mut().resize_failure = Some(Error(-30));
        assert_eq!(session.tick(4, true), Err(SessionError::Transport(Error(-30))));
        assert_eq!(state.borrow().sent.len(), 2);
    }

    #[test]
    fn subscription_message_allocation_failure_does_not_queue_work() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();

        FAIL_NEXT_ALLOCATION.with(|fail| fail.set(true));
        let result = session.subscribe_entity("light.room");
        let triggered = FAIL_NEXT_ALLOCATION.with(|fail| !fail.replace(false));
        assert!(triggered);
        assert_eq!(result, Err(-30));
        assert!(session.commands.is_empty() && session.subscriptions.is_empty());
        assert_eq!(session.subscribe_entity("light.room"), Ok(2));
    }

    #[test]
    fn entity_subscriptions_are_serialized_idempotent_and_recover_from_rejection() {
        let (state, mut session) = setup();
        assert_eq!(session.subscribe_entity("light.room"), Err(Error::NO_PEER.0));
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        assert_eq!(session.subscribe_entity("light/room"), Err(Error::INVALID.0));
        assert_eq!(session.subscribe_entity("light.room"), Ok(2));
        assert_eq!(session.subscribe_entity("light.room"), Ok(2));
        assert_eq!(session.subscribe_entity_fresh("light.room"), Err(Error::INVALID.0));
        assert_eq!(session.unsubscribe_entity(2), Err(Error::BUSY.0));
        session.tick(4, true).unwrap();
        assert!(state.borrow().sent[2].contains("\"subscribe_entities\""));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"id":2,"type":"result","success":true}"#);
        session.tick(5, true).unwrap();
        assert_eq!(session.subscribe_entity_fresh("light.room"), Err(Error::INVALID.0));
        let initial = br#"{"id":2,"type":"event","event":{"a":{"light.room":{"s":"on"}}}}"#;
        incoming(&state, initial);
        assert_eq!(session.tick(6, true).unwrap(), Some(initial.to_vec()));
        FAIL_NEXT_ALLOCATION.with(|fail| fail.set(true));
        let result = session.unsubscribe_entity(2);
        let triggered = FAIL_NEXT_ALLOCATION.with(|fail| !fail.replace(false));
        assert!(triggered);
        assert_eq!(result, Err(-30));
        assert!(session.commands.is_empty());
        assert_eq!(session.subscribe_entity("light.room"), Ok(2));
        assert_eq!(session.unsubscribe_entity(2), Ok(3));
        assert_eq!(session.unsubscribe_entity(2), Ok(3));
        assert_eq!(session.subscribe_entity("light.room"), Err(Error::BUSY.0));
        assert_eq!(session.subscribe_entity_fresh("light.room"), Err(Error::INVALID.0));
        session.tick(7, true).unwrap();
        assert!(state.borrow().sent[3].contains("\"unsubscribe_events\""));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"id":3,"type":"result","success":false}"#);
        session.tick(8, true).unwrap();
        assert_eq!(session.subscribe_entity("light.room"), Ok(2));
        assert_eq!(session.unsubscribe_entity(2), Ok(4));
        session.tick(9, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"id":4,"type":"result","success":true}"#);
        session.tick(10, true).unwrap();
        assert_eq!(session.unsubscribe_entity(2), Ok(4));
        assert_eq!(session.subscribe_entity_fresh("light.room"), Ok(5));
        session.tick(11, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"id":5,"type":"result","success":false}"#);
        session.tick(12, true).unwrap();
        assert_eq!(session.subscribe_entity("light.room"), Ok(6));
    }

    #[test]
    fn entity_subscriptions_share_the_bounded_command_queue_and_limit() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        for n in 0..MAX_QUEUED_COMMANDS {
            assert_eq!(session.subscribe_entity(&alloc::format!("sensor.room_{n}")), Ok(n as u64 + 2));
        }
        assert_eq!(session.subscribe_entity("sensor.extra"), Err(Error::BUSY.0));
        for n in 0..MAX_ENTITY_SUBSCRIPTIONS {
            let entity = alloc::format!("sensor.room_{n}");
            let id = session.subscribe_entity(&entity).unwrap();
            session.tick(4, true).unwrap();
            state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
            let result = alloc::format!("{{\"id\":{id},\"type\":\"result\",\"success\":true}}");
            incoming(&state, result.as_bytes());
            session.tick(5, true).unwrap();
        }
        assert_eq!(session.subscribe_entity("sensor.extra"), Err(Error::BUSY.0));
        assert_eq!(session.subscribe_entity("sensor.room_0"), Ok(2));
    }
}
