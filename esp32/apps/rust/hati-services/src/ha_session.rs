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
#[cfg(feature = "experimental-gallery")]
const DISCOVERY_TIMEOUT_NS: u64 = 120_000_000_000;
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
    #[cfg(feature = "experimental-gallery")]
    fn set_streaming(&self, _: bool) -> Result<(), Error> {
        Err(Error::UNSUPPORTED)
    }
    #[cfg(feature = "experimental-gallery")]
    fn receive_chunk(&self, _: &mut [u8]) -> Result<esp32os_app::WebSocketChunk, Error> {
        Err(Error::UNSUPPORTED)
    }
    #[cfg(feature = "experimental-gallery")]
    fn supports_streaming(&self) -> bool { false }
}

#[cfg(feature = "experimental-gallery")]
impl Socket for esp32os_app::SwitchableAsyncTextWebSocket<'_> {
    fn poll(&self) -> Result<AsyncWebSocketObservation, Error> { self.poll() }
    fn send(&self, message: &str, timeout_ms: u32) -> Result<(), Error> { self.send(message, timeout_ms) }
    fn take_send_result(&self) -> Result<(), Error> { self.take_send_result() }
    fn receive(&self, output: &mut [u8]) -> Result<usize, Error> {
        let count = self.receive_part(0, output)?;
        if count != output.len() { return Err(Error::INVALID); }
        self.acknowledge()?;
        Ok(count)
    }
    fn close(&self) -> Result<(), Error> { self.close() }
    fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize, Error> {
        self.receive_part(offset, output)
    }
    fn acknowledge(&self) -> Result<(), Error> { self.acknowledge() }
    fn resize_receive(&self, capacity: u32) -> Result<(), Error> { self.resize_receive(capacity) }
    fn set_streaming(&self, enabled: bool) -> Result<(), Error> { self.set_streaming(enabled) }
    fn receive_chunk(&self, output: &mut [u8]) -> Result<esp32os_app::WebSocketChunk, Error> {
        self.receive_chunk(output)
    }
    fn supports_streaming(&self) -> bool { true }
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

#[cfg(feature = "experimental-gallery")]
pub enum SharedSocket<'a> {
    Switchable(esp32os_app::SwitchableAsyncTextWebSocket<'a>),
    Legacy(esp32os_app::BoundedAsyncTextWebSocket<'a>),
}

#[cfg(feature = "experimental-gallery")]
impl SharedSocket<'_> {
    pub fn release(self) -> Result<(), Error> {
        match self {
            Self::Switchable(socket) => socket.release(),
            Self::Legacy(socket) => socket.release(),
        }
    }
}

#[cfg(feature = "experimental-gallery")]
impl Socket for SharedSocket<'_> {
    fn poll(&self) -> Result<AsyncWebSocketObservation, Error> {
        match self { Self::Switchable(socket) => Socket::poll(socket), Self::Legacy(socket) => Socket::poll(socket) }
    }
    fn send(&self, message: &str, timeout_ms: u32) -> Result<(), Error> {
        match self { Self::Switchable(socket) => Socket::send(socket, message, timeout_ms), Self::Legacy(socket) => Socket::send(socket, message, timeout_ms) }
    }
    fn take_send_result(&self) -> Result<(), Error> {
        match self { Self::Switchable(socket) => Socket::take_send_result(socket), Self::Legacy(socket) => Socket::take_send_result(socket) }
    }
    fn receive(&self, output: &mut [u8]) -> Result<usize, Error> {
        match self { Self::Switchable(socket) => Socket::receive(socket, output), Self::Legacy(socket) => Socket::receive(socket, output) }
    }
    fn close(&self) -> Result<(), Error> {
        match self { Self::Switchable(socket) => Socket::close(socket), Self::Legacy(socket) => Socket::close(socket) }
    }
    fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize, Error> {
        match self { Self::Switchable(socket) => Socket::receive_part(socket, offset, output), Self::Legacy(socket) => Socket::receive_part(socket, offset, output) }
    }
    fn acknowledge(&self) -> Result<(), Error> {
        match self { Self::Switchable(socket) => Socket::acknowledge(socket), Self::Legacy(socket) => Socket::acknowledge(socket) }
    }
    fn resize_receive(&self, capacity: u32) -> Result<(), Error> {
        match self { Self::Switchable(socket) => Socket::resize_receive(socket, capacity), Self::Legacy(socket) => Socket::resize_receive(socket, capacity) }
    }
    fn set_streaming(&self, enabled: bool) -> Result<(), Error> {
        match self { Self::Switchable(socket) => Socket::set_streaming(socket, enabled), Self::Legacy(socket) => Socket::set_streaming(socket, enabled) }
    }
    fn receive_chunk(&self, output: &mut [u8]) -> Result<esp32os_app::WebSocketChunk, Error> {
        match self { Self::Switchable(socket) => Socket::receive_chunk(socket, output), Self::Legacy(socket) => Socket::receive_chunk(socket, output) }
    }
    fn supports_streaming(&self) -> bool { matches!(self, Self::Switchable(_)) }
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
    #[cfg(feature = "experimental-gallery")]
    ReceiveResize(Error),
    Timeout,
    Protocol,
    NoMemory,
    #[cfg(feature = "experimental-gallery")]
    Large(usize),
    #[cfg(feature = "experimental-gallery")]
    Discovery(i32),
    #[cfg(feature = "experimental-gallery")]
    DiscoveryUnsupported(u64),
    #[cfg(feature = "experimental-gallery")]
    DiscoveryQueueTimeout(u64),
}

fn header_error(error: ha::ProtocolError) -> SessionError {
    match error {
        ha::ProtocolError::NoMemory => SessionError::NoMemory,
        _ => SessionError::Protocol,
    }
}

#[derive(Clone, Copy)]
enum WorkKind {
    Command,
    #[cfg(feature = "experimental-gallery")]
    Media,
    #[cfg(feature = "experimental-gallery")]
    Discovery,
    Subscribe(u64),
    Unsubscribe(u64),
}

#[cfg(feature = "experimental-gallery")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaWorkState {
    Queued,
    Resizing,
    Sent,
}

#[cfg(feature = "experimental-gallery")]
pub enum StreamEvent {
    Pending,
    Message(Vec<u8>),
    Finished(u64),
}

#[cfg(feature = "experimental-gallery")]
pub trait DiscoveryStream {
    fn chunk(&mut self, buffer: &mut [u8; 4096], length: usize, start: bool, end: bool, now: u64) -> Result<StreamEvent, i32>;
    fn pending(&mut self, _: &mut [u8; 4096], _: u64) -> Result<Option<StreamEvent>, i32> { Ok(None) }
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
    #[cfg(feature = "experimental-gallery")]
    streaming: bool,
    #[cfg(feature = "experimental-gallery")]
    mode_target: Option<bool>,
    #[cfg(feature = "experimental-gallery")]
    discovery_queued_deadline: Option<(u64, u64)>,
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
            #[cfg(feature = "experimental-gallery")]
            streaming: false,
            #[cfg(feature = "experimental-gallery")]
            mode_target: None,
            #[cfg(feature = "experimental-gallery")]
            discovery_queued_deadline: None,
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
    pub fn media_work_state(&self, id: u64) -> Option<MediaWorkState> {
        if self.in_flight.is_some_and(|(current, _, kind)| current == id && matches!(kind, WorkKind::Media)) {
            return Some(MediaWorkState::Sent);
        }
        if self.commands.iter().any(|work| work.id == id && matches!(work.kind, WorkKind::Media)) {
            if self.resize_target.is_some() && self.commands.front().is_some_and(|work| work.id == id) {
                return Some(MediaWorkState::Resizing);
            }
            return Some(MediaWorkState::Queued);
        }
        None
    }

    #[cfg(feature = "experimental-gallery")]
    pub fn large_header(&mut self, length: usize, buffer: &mut [u8; 4096]) -> Result<(u64, bool), SessionError> {
        struct Input<'a, S> {
            socket: &'a S,
            buffer: &'a mut [u8; 4096],
            offset: usize,
            length: usize,
        }
        impl<S: Socket> gallery_media_json::Input for Input<'_, S> {
            type Error = Error;
            fn read(&mut self, output: &mut [u8]) -> Result<usize, Error> {
                if self.offset == self.length {
                    return Ok(0);
                }
                let count = output.len().min(self.buffer.len()).min(self.length - self.offset);
                let read = self.socket.receive_part(self.offset as u32, &mut self.buffer[..count])?;
                if read != count {
                    return Err(Error::INVALID);
                }
                output[..count].copy_from_slice(&self.buffer[..count]);
                self.offset += read;
                Ok(read)
            }
        }
        if !self.ready() || length <= ha::MAX_MESSAGE_BYTES || length > gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES {
            return Err(SessionError::Protocol);
        }
        let mut input = Input { socket: &self.socket, buffer, offset: 0, length };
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
    pub fn queue_discovery(&mut self, now: u64) -> Result<u64, i32> {
        if !self.socket.supports_streaming() { return Err(Error::UNSUPPORTED.0); }
        if !self.ready() { return Err(Error::NO_PEER.0); }
        if self.discovery_queued_deadline.is_some()
            || self.in_flight.is_some_and(|(_, _, kind)| matches!(kind, WorkKind::Discovery)) {
            return Err(Error::BUSY.0);
        }
        if self.commands.len() >= MAX_QUEUED_COMMANDS { return Err(Error::BUSY.0); }
        let id = self.next_command;
        let next = id.checked_add(1).ok_or(-30)?;
        let message = gallery::camera_states_request(id).map_err(|error| match error {
            gallery::Error::NoMemory => -30,
            _ => Error::INVALID.0,
        })?;
        self.commands.try_reserve(1).map_err(|_| -30)?;
        self.next_command = next;
        self.commands.push_back(Work { id, message, kind: WorkKind::Discovery });
        self.discovery_queued_deadline = Some((id, now.saturating_add(DISCOVERY_TIMEOUT_NS)));
        Ok(id)
    }

    #[cfg(feature = "experimental-gallery")]
    pub fn cancel_queued_discovery(&mut self, id: u64) -> Result<bool, i32> {
        if !self.discovery_queued_deadline.is_some_and(|(queued, _)| queued == id) { return Ok(false); }
        let index = self.commands.iter().position(|work| work.id == id && matches!(work.kind, WorkKind::Discovery))
            .ok_or(Error::INVALID.0)?;
        self.commands.remove(index);
        self.discovery_queued_deadline = None;
        Ok(true)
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
            #[cfg(feature = "experimental-gallery")]
            WorkKind::Discovery => {}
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
                Err(error) => return Err(SessionError::ReceiveResize(error)),
            }
        }
    }

    pub fn tick(&mut self, now: u64, can_receive: bool) -> Result<Option<Vec<u8>>, SessionError> {
        self.tick_inner(now, can_receive, #[cfg(feature = "experimental-gallery")] None)
    }

    #[cfg(feature = "experimental-gallery")]
    pub fn tick_with_discovery(
        &mut self, now: u64, can_receive: bool, buffer: &mut [u8; 4096], router: &mut dyn DiscoveryStream,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        self.tick_inner(now, can_receive, Some((buffer, router)))
    }

    fn tick_inner(
        &mut self, now: u64, can_receive: bool,
        #[cfg(feature = "experimental-gallery")]
        stream: Option<(&mut [u8; 4096], &mut dyn DiscoveryStream)>,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        if !self.handshake.ready() && now >= self.deadline {
            return Err(SessionError::Timeout);
        }
        if self.in_flight.is_some_and(|(_, deadline, _)| now >= deadline) {
            return Err(SessionError::Timeout);
        }
        #[cfg(feature = "experimental-gallery")]
        if let Some((id, deadline)) = self.discovery_queued_deadline {
            if now >= deadline {
                let index = self.commands.iter().position(|work| work.id == id && matches!(work.kind, WorkKind::Discovery))
                    .ok_or(SessionError::Protocol)?;
                self.commands.remove(index);
                self.discovery_queued_deadline = None;
                return Err(SessionError::DiscoveryQueueTimeout(id));
            }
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
        #[cfg(feature = "experimental-gallery")]
        let mut mode_transition_busy = false;
        if self.handshake.ready() && self.in_flight.is_none() {
            #[cfg(feature = "experimental-gallery")]
            let ready = {
                let wants_streaming = self.commands.front().is_some_and(|work| matches!(work.kind, WorkKind::Discovery));
                let target = self.mode_target.unwrap_or(wants_streaming);
                let mode_ready = if self.streaming == target {
                    self.mode_target = None;
                    true
                } else {
                    match self.socket.set_streaming(target) {
                        Ok(()) => {
                            self.streaming = target;
                            self.mode_target = None;
                            if !target { self.receive_capacity = ha::MAX_MESSAGE_BYTES as u32; }
                            true
                        }
                        Err(Error::BUSY) => { self.mode_target = Some(target); mode_transition_busy = true; false }
                        Err(Error::UNSUPPORTED) if target => {
                            self.mode_target = None;
                            if self.commands.front().is_some_and(|work| matches!(work.kind, WorkKind::Discovery)) {
                                let work = self.commands.pop_front().ok_or(SessionError::Protocol)?;
                                self.discovery_queued_deadline = None;
                                return Err(SessionError::DiscoveryUnsupported(work.id));
                            }
                            false
                        }
                        Err(error) => return Err(SessionError::Transport(error)),
                    }
                };
                if !mode_ready || self.streaming != wants_streaming { false }
                else if wants_streaming { true }
                else {
                    let desired = if self.commands.front().is_some_and(|work| matches!(work.kind, WorkKind::Media)) {
                        gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES as u32
                    } else {
                        ha::MAX_MESSAGE_BYTES as u32
                    };
                    self.prepare_receive(desired)?
                }
            };
            #[cfg(not(feature = "experimental-gallery"))]
            let ready = true;
            if ready {
                if let Some(work) = self.commands.pop_front() {
                    #[cfg(feature = "experimental-gallery")]
                    if matches!(work.kind, WorkKind::Discovery) { self.discovery_queued_deadline = None; }
                    self.socket.send(&work.message, SEND_TIMEOUT_MS).map_err(SessionError::Transport)?;
                    let timeout = match work.kind {
                        #[cfg(feature = "experimental-gallery")]
                        WorkKind::Media => MEDIA_TIMEOUT_NS,
                        #[cfg(feature = "experimental-gallery")]
                        WorkKind::Discovery => DISCOVERY_TIMEOUT_NS,
                        _ => COMMAND_TIMEOUT_NS,
                    };
                    self.in_flight = Some((work.id, now.saturating_add(timeout), work.kind));
                }
            }
        }
        #[cfg(feature = "experimental-gallery")]
        if self.streaming {
            if !can_receive { return Ok(None); }
            let (buffer, router) = stream.ok_or(SessionError::Protocol)?;
            if let Some(event) = router.pending(buffer, now).map_err(SessionError::Discovery)? {
                if let Some((_, deadline, WorkKind::Discovery)) = &mut self.in_flight {
                    *deadline = now.saturating_add(DISCOVERY_TIMEOUT_NS);
                }
                return match event {
                    StreamEvent::Pending => Ok(None),
                    StreamEvent::Message(message) => Ok(Some(message)),
                    StreamEvent::Finished(id) => {
                        if !self.in_flight.is_some_and(|(current, _, kind)| current == id && matches!(kind, WorkKind::Discovery)) {
                            return Err(SessionError::Protocol);
                        }
                        self.in_flight = None;
                        Ok(None)
                    }
                };
            }
            let chunk = match self.socket.receive_chunk(buffer) {
                Ok(chunk) => chunk,
                Err(Error::EMPTY | Error::BUSY) => return Ok(None),
                Err(Error::INVALID) if mode_transition_busy => return Ok(None),
                Err(error) => return Err(SessionError::Transport(error)),
            };
            if chunk.length > buffer.len() { return Err(SessionError::Protocol); }
            let event = router.chunk(buffer, chunk.length, chunk.start, chunk.end, now)
                .map_err(SessionError::Discovery)?;
            if matches!(event, StreamEvent::Pending) {
                if let Some((_, deadline, WorkKind::Discovery)) = &mut self.in_flight {
                    *deadline = now.saturating_add(DISCOVERY_TIMEOUT_NS);
                }
            }
            return match event {
                StreamEvent::Pending => Ok(None),
                StreamEvent::Message(message) => Ok(Some(message)),
                StreamEvent::Finished(id) => {
                    if !self.in_flight.is_some_and(|(current, _, kind)| current == id && matches!(kind, WorkKind::Discovery)) {
                        return Err(SessionError::Protocol);
                    }
                    self.in_flight = None;
                    Ok(None)
                }
            };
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
        #[cfg(feature = "experimental-gallery")]
        if let Some((buffer, _)) = stream {
            for (index, chunk) in bytes.chunks_mut(buffer.len()).enumerate() {
                let offset = index.checked_mul(buffer.len()).and_then(|offset| u32::try_from(offset).ok())
                    .ok_or(SessionError::Protocol)?;
                let count = self.socket.receive_part(offset, &mut buffer[..chunk.len()])
                    .map_err(SessionError::Transport)?;
                if count != chunk.len() { return Err(SessionError::Protocol); }
                chunk.copy_from_slice(&buffer[..count]);
            }
            self.socket.acknowledge().map_err(SessionError::Transport)?;
        } else if self.socket.receive(&mut bytes).map_err(SessionError::Transport)? != length {
            return Err(SessionError::Protocol);
        }
        #[cfg(not(feature = "experimental-gallery"))]
        if self.socket.receive(&mut bytes).map_err(SessionError::Transport)? != length {
            return Err(SessionError::Protocol);
        }
        if self.handshake.ready() {
            let message = ha::parse_message_header(&bytes).map_err(header_error)?;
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
        if let Some(message) = ha::parse_message_header(&bytes).map_err(header_error)? {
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

#[cfg(feature = "experimental-gallery")]
pub struct BufferedExternal<'a, S> {
    pub session: &'a mut Session<S>,
    pub buffer: &'a mut [u8; 4096],
}

#[cfg(feature = "experimental-gallery")]
impl<S: Socket> ExternalMessage for BufferedExternal<'_, S> {
    fn read(&mut self, offset: u32, output: &mut [u8]) -> Result<usize, i32> {
        let count = output.len().min(self.buffer.len());
        let read = self.session.read(offset, &mut self.buffer[..count])?;
        if read > count { return Err(Error::INVALID.0); }
        output[..read].copy_from_slice(&self.buffer[..read]);
        Ok(read)
    }

    fn acknowledge(&mut self) -> Result<(), i32> {
        self.session.acknowledge()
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
        #[cfg(feature = "experimental-gallery")]
        streaming_supported: bool,
        #[cfg(feature = "experimental-gallery")]
        streaming: bool,
        #[cfg(feature = "experimental-gallery")]
        mode_failure: Option<Error>,
        #[cfg(feature = "experimental-gallery")]
        chunks: VecDeque<(Vec<u8>, bool, bool)>,
        #[cfg(feature = "experimental-gallery")]
        part_reads: Vec<(usize, usize, usize)>,
        #[cfg(feature = "experimental-gallery")]
        acknowledgements: usize,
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
        fn receive_part(&self, offset: u32, output: &mut [u8]) -> Result<usize, Error> {
            let mut state = self.0.borrow_mut();
            let bytes = state.incoming.front().ok_or(Error::EMPTY)?;
            let bytes = bytes.get(offset as usize..).ok_or(Error::INVALID)?;
            let count = bytes.len().min(output.len());
            output[..count].copy_from_slice(&bytes[..count]);
            state.part_reads.push((offset as usize, output.len(), output.as_ptr() as usize));
            Ok(count)
        }
        #[cfg(feature = "experimental-gallery")]
        fn acknowledge(&self) -> Result<(), Error> {
            let mut state = self.0.borrow_mut();
            state.incoming.pop_front().ok_or(Error::EMPTY)?;
            state.acknowledgements += 1;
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
        #[cfg(feature = "experimental-gallery")]
        fn supports_streaming(&self) -> bool { self.0.borrow().streaming_supported }
        #[cfg(feature = "experimental-gallery")]
        fn set_streaming(&self, enabled: bool) -> Result<(), Error> {
            let mut state = self.0.borrow_mut();
            if !state.streaming_supported { return Err(Error::UNSUPPORTED); }
            if let Some(error) = state.mode_failure.take() { return Err(error); }
            if (!state.streaming && !state.incoming.is_empty())
                || (state.streaming && !state.chunks.is_empty()) {
                return Err(Error::BUSY);
            }
            state.streaming = enabled;
            Ok(())
        }
        #[cfg(feature = "experimental-gallery")]
        fn receive_chunk(&self, output: &mut [u8]) -> Result<esp32os_app::WebSocketChunk, Error> {
            let mut state = self.0.borrow_mut();
            if !state.streaming { return Err(Error::INVALID); }
            let (bytes, start, end) = state.chunks.pop_front().ok_or(Error::EMPTY)?;
            if bytes.len() > output.len() { return Err(Error::INVALID); }
            output[..bytes.len()].copy_from_slice(&bytes);
            Ok(esp32os_app::WebSocketChunk { length: bytes.len(), start, end })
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
            #[cfg(feature = "experimental-gallery")]
            streaming_supported: false,
            #[cfg(feature = "experimental-gallery")]
            streaming: false,
            #[cfg(feature = "experimental-gallery")]
            mode_failure: None,
            #[cfg(feature = "experimental-gallery")]
            chunks: VecDeque::new(),
            #[cfg(feature = "experimental-gallery")]
            part_reads: Vec::new(),
            #[cfg(feature = "experimental-gallery")]
            acknowledgements: 0,
        }));
        let session = Session::new(Mock(state.clone()), "secret".to_string(), 0);
        (state, session)
    }

    fn incoming(state: &Rc<RefCell<State>>, bytes: &[u8]) {
        state.borrow_mut().incoming.push_back(bytes.into());
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn normal_messages_use_the_shared_transfer_buffer() {
        struct Router;
        impl DiscoveryStream for Router {
            fn chunk(&mut self, _: &mut [u8; 4096], _: usize, _: bool, _: bool, _: u64) -> Result<StreamEvent, i32> {
                panic!("normal messages do not use the discovery router")
            }
        }
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();

        let message = alloc::format!(r#"{{"type":"pong","id":9,"padding":"{}"}}"#, "x".repeat(9000));
        incoming(&state, message.as_bytes());
        let mut buffer = [0; 4096];
        let address = buffer.as_ptr() as usize;
        assert_eq!(session.tick_with_discovery(4, true, &mut buffer, &mut Router).unwrap(), Some(message.into_bytes()));
        let state = state.borrow();
        assert_eq!(state.acknowledgements, 1);
        assert_eq!(state.part_reads.len(), 3);
        assert_eq!(state.part_reads[0], (0, 4096, address));
        assert_eq!(state.part_reads[1], (4096, 4096, address));
        assert_eq!(state.part_reads[2].0, 8192);
        assert!(state.part_reads[2].1 < 4096);
        assert_eq!(state.part_reads[2].2, address);
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn large_result_header_reads_only_through_the_shared_buffer() {
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();

        let message = alloc::format!(
            r#"{{"type":"result","id":2,"success":true,"result":{{"padding":"{}"}}}}"#,
            "x".repeat(ha::MAX_MESSAGE_BYTES),
        );
        incoming(&state, message.as_bytes());
        let mut buffer = [0; 4096];
        let address = buffer.as_ptr() as usize;
        assert_eq!(session.large_header(message.len(), &mut buffer), Ok((2, true)));
        let state = state.borrow();
        assert!(state.part_reads.len() > 1);
        assert!(state.part_reads.iter().all(|(_, size, pointer)| *size <= 4096 && *pointer == address));
        assert_eq!(state.acknowledgements, 0);
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn external_message_reads_use_the_shared_buffer_and_acknowledge() {
        let (state, mut session) = setup();
        incoming(&state, b"abcdef");
        let mut buffer = [0; 4096];
        let address = buffer.as_ptr() as usize;
        let mut external = BufferedExternal { session: &mut session, buffer: &mut buffer };
        let mut output = [0; 3];
        assert_eq!(external.read(2, &mut output), Ok(3));
        assert_eq!(&output, b"cde");
        assert_eq!(external.acknowledge(), Ok(()));
        let state = state.borrow();
        assert_eq!(state.part_reads.as_slice(), &[(2, 3, address)]);
        assert_eq!(state.acknowledgements, 1);
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn discovery_serializes_commands_and_routes_live_events_while_streaming() {
        struct Router(u64);
        impl DiscoveryStream for Router {
            fn chunk(&mut self, buffer: &mut [u8; 4096], length: usize, start: bool, end: bool, _: u64) -> Result<StreamEvent, i32> {
                let data = &buffer[..length];
                assert!(start && end);
                if data == b"done" { Ok(StreamEvent::Finished(self.0)) }
                else { Ok(StreamEvent::Message(data.to_vec())) }
            }
        }
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        assert_eq!(session.queue_discovery(3), Err(Error::UNSUPPORTED.0));
        state.borrow_mut().streaming_supported = true;
        let id = session.queue_discovery(3).unwrap();
        let mut router = Router(id);
        let mut buffer = [0; 4096];

        let event = br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#;
        incoming(&state, event);
        assert_eq!(session.tick_with_discovery(4, true, &mut buffer, &mut router).unwrap(), Some(event.to_vec()));
        assert!(!state.borrow().streaming);
        session.tick_with_discovery(5, true, &mut buffer, &mut router).unwrap();
        assert!(state.borrow().streaming);
        assert!(state.borrow().sent.last().unwrap().contains("\"get_states\""));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        state.borrow_mut().chunks.push_back((event.to_vec(), true, true));
        assert_eq!(session.tick_with_discovery(6, false, &mut buffer, &mut router).unwrap(), None);
        assert_eq!(session.tick_with_discovery(7, true, &mut buffer, &mut router).unwrap(), Some(event.to_vec()));
        state.borrow_mut().chunks.push_back((b"done".to_vec(), true, true));
        session.tick_with_discovery(8, true, &mut buffer, &mut router).unwrap();
        assert!(session.in_flight.is_none());
        state.borrow_mut().chunks.push_back((event.to_vec(), true, true));
        assert_eq!(session.tick_with_discovery(9, true, &mut buffer, &mut router).unwrap(), Some(event.to_vec()));
        assert!(state.borrow().streaming);
        session.tick_with_discovery(10, true, &mut buffer, &mut router).unwrap();
        assert!(!state.borrow().streaming);
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn discovery_progress_extends_deadline_but_silence_still_times_out() {
        struct Router { pending: bool }
        impl DiscoveryStream for Router {
            fn pending(&mut self, _: &mut [u8; 4096], _: u64) -> Result<Option<StreamEvent>, i32> {
                if core::mem::take(&mut self.pending) { Ok(Some(StreamEvent::Pending)) } else { Ok(None) }
            }
            fn chunk(&mut self, _: &mut [u8; 4096], _: usize, _: bool, _: bool, _: u64) -> Result<StreamEvent, i32> {
                Ok(StreamEvent::Pending)
            }
        }
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        state.borrow_mut().streaming_supported = true;
        session.queue_discovery(3).unwrap();
        let mut router = Router { pending: false };
        let mut buffer = [0; 4096];
        session.tick_with_discovery(4, true, &mut buffer, &mut router).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        state.borrow_mut().chunks.push_back((b"chunk".to_vec(), true, false));
        let first = DISCOVERY_TIMEOUT_NS - 1;
        session.tick_with_discovery(first, true, &mut buffer, &mut router).unwrap();
        router.pending = true;
        let second = first + DISCOVERY_TIMEOUT_NS - 1;
        session.tick_with_discovery(second, true, &mut buffer, &mut router).unwrap();
        assert_eq!(session.tick_with_discovery(second + DISCOVERY_TIMEOUT_NS - 1, true, &mut buffer, &mut router), Ok(None));
        assert_eq!(session.tick_with_discovery(second + DISCOVERY_TIMEOUT_NS, true, &mut buffer, &mut router), Err(SessionError::Timeout));
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn shared_session_streams_discovery_and_preserves_panel_events_end_to_end() {
        use alloc::collections::BTreeMap;
        use hati_core::ha_discovery_cache::{self as cache, Store};

        #[derive(Default)]
        struct Files(RefCell<BTreeMap<String, Vec<u8>>>);
        impl Store for Files {
            type Error = crate::StorageError;
            fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error> {
                let files = self.0.borrow();
                let Some(bytes) = files.get(name) else { return Ok(None) };
                let bytes = bytes.get(offset as usize..).ok_or(crate::StorageError::Host(Error::INVALID))?;
                let count = bytes.len().min(output.len());
                output[..count].copy_from_slice(&bytes[..count]);
                Ok(Some(count))
            }
            fn reset(&self, name: &str) -> Result<(), Self::Error> {
                self.0.borrow_mut().insert(name.into(), Vec::new());
                Ok(())
            }
            fn append(&self, name: &str, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
                let mut files = self.0.borrow_mut();
                let file = files.get_mut(name).ok_or(crate::StorageError::Host(Error::NOT_FOUND))?;
                if file.len() != offset as usize { return Err(crate::StorageError::Host(Error::INVALID)); }
                file.extend_from_slice(bytes);
                Ok(())
            }
            fn publish(&self, data: &[u8]) -> Result<(), Self::Error> {
                self.0.borrow_mut().insert("manifest.json".into(), data.into());
                Ok(())
            }
        }

        let files = Files::default();
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        state.borrow_mut().streaming_supported = true;
        let mut gallery = crate::gallery_client::Gallery::default();
        gallery.configure_cache(&files);
        gallery.acquire(8).unwrap();
        let token = gallery.start_refresh(8, 0, 3).unwrap();
        assert!(!gallery.take_states_export_request());
        assert!(gallery.needs_websocket_cache());
        let mut buffer = [0; 4096];
        gallery.start_websocket_cache([6; 32], &mut session, 3, &mut buffer).unwrap();
        session.tick_with_discovery(4, true, &mut buffer, &mut gallery).unwrap();
        assert!(state.borrow().sent.last().unwrap().contains("\"get_states\""));
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        let event = br#"{"type":"event","id":1,"event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":null}}}"#;
        state.borrow_mut().chunks.push_back((event.to_vec(), true, true));
        let received = session.tick_with_discovery(5, true, &mut buffer, &mut gallery).unwrap().unwrap();
        assert_eq!(gallery.route(received).unwrap().unwrap(), event);
        let first = br#"{"type":"result","id":2,"success":true,"result":[{"entity_id":"sensor.first"},"#;
        state.borrow_mut().chunks.push_back((first.to_vec(), true, false));
        session.tick_with_discovery(6, true, &mut buffer, &mut gallery).unwrap();
        assert_eq!(gallery.read_live(8, token, 0, &mut buffer), Err(Error::BUSY.0));
        for _ in 0..100 {
            session.tick_with_discovery(6, true, &mut buffer, &mut gallery).unwrap();
            if gallery.read_live(8, token, 0, &mut buffer).is_ok() { break; }
        }
        let (done, length) = gallery.read_live(8, token, 0, &mut buffer).unwrap();
        assert!(!done && length > 0);
        state.borrow_mut().chunks.push_back((br#"{"entity_id":"switch.second"}]}"#.to_vec(), false, true));
        for _ in 0..100 {
            session.tick_with_discovery(7, true, &mut buffer, &mut gallery).unwrap();
            if cache::load_for_source(&files, [6; 32]).unwrap().is_some() { break; }
        }
        let manifest = cache::load_for_source(&files, [6; 32]).unwrap().unwrap();
        assert_eq!(manifest.count(cache::Category::Sensors), 1);
        assert_eq!(manifest.count(cache::Category::Switches), 1);
        state.borrow_mut().chunks.push_back((event.to_vec(), true, true));
        let received = session.tick_with_discovery(8, true, &mut buffer, &mut gallery).unwrap().unwrap();
        assert_eq!(gallery.route(received).unwrap().unwrap(), event);
        session.tick_with_discovery(9, true, &mut buffer, &mut gallery).unwrap();
        assert!(!state.borrow().streaming);
        gallery.stop_catalog(8, token).unwrap();
        let next = gallery.start_refresh(8, 10, 3).unwrap();
        gallery.start_websocket_cache([6; 32], &mut session, 10, &mut buffer).unwrap();
        gallery.stop_catalog(8, next).unwrap();
        gallery.cancel_queued_websocket(&mut session).unwrap();
        assert!(gallery.start_refresh(8, 11, 3).is_ok());
        assert!(session.commands.is_empty());
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn unsupported_streaming_fails_discovery_without_closing_session() {
        struct Router;
        impl DiscoveryStream for Router {
            fn chunk(&mut self, _: &mut [u8; 4096], _: usize, _: bool, _: bool, _: u64) -> Result<StreamEvent, i32> {
                panic!("streaming was not enabled")
            }
        }
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        state.borrow_mut().streaming_supported = true;
        let id = session.queue_discovery(3).unwrap();
        state.borrow_mut().mode_failure = Some(Error::UNSUPPORTED);
        assert_eq!(session.tick_with_discovery(4, true, &mut [0; 4096], &mut Router), Err(SessionError::DiscoveryUnsupported(id)));
        assert!(session.ready());
        assert!(session.in_flight.is_none());
        let pong = br#"{"type":"pong","id":9}"#;
        incoming(&state, pong);
        assert_eq!(session.tick(5, true).unwrap(), Some(pong.to_vec()));
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn queued_discovery_times_out_without_abandoning_a_pending_mode_change() {
        struct Router;
        impl DiscoveryStream for Router {
            fn chunk(&mut self, _: &mut [u8; 4096], _: usize, _: bool, _: bool, _: u64) -> Result<StreamEvent, i32> {
                Err(Error::INVALID.0)
            }
        }
        let (state, mut session) = setup();
        incoming(&state, br#"{"type":"auth_required"}"#);
        session.tick(1, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"auth_ok"}"#);
        session.tick(2, true).unwrap();
        state.borrow_mut().send = AsyncWebSocketSend::Complete(Ok(()));
        incoming(&state, br#"{"type":"result","id":1,"success":true}"#);
        session.tick(3, true).unwrap();
        state.borrow_mut().streaming_supported = true;
        let id = session.queue_discovery(3).unwrap();
        let pong = br#"{"type":"pong","id":9}"#;
        incoming(&state, pong);
        let mut buffer = [0; 4096];
        assert_eq!(session.tick_with_discovery(4, true, &mut buffer, &mut Router).unwrap(), Some(pong.to_vec()));
        assert_eq!(session.mode_target, Some(true));
        assert_eq!(session.tick_with_discovery(3 + DISCOVERY_TIMEOUT_NS, true, &mut buffer, &mut Router),
            Err(SessionError::DiscoveryQueueTimeout(id)));
        session.tick_with_discovery(4 + DISCOVERY_TIMEOUT_NS, true, &mut buffer, &mut Router).unwrap();
        assert!(state.borrow().streaming);
        session.tick_with_discovery(5 + DISCOVERY_TIMEOUT_NS, true, &mut buffer, &mut Router).unwrap();
        assert!(!state.borrow().streaming);
        assert!(session.ready());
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
        let media_id = session.queue_media(gallery::MediaRequest::Browse, "media-source://photos").unwrap();
        assert_eq!(session.media_work_state(media_id), Some(MediaWorkState::Queued));
        session.queue_energy(&ha_energy::Request::Preferences).unwrap();
        state.borrow_mut().resize_busy = 2;
        let unrelated = br#"{"type":"pong","id":99}"#;
        incoming(&state, unrelated);
        assert_eq!(session.tick(4, true).unwrap(), Some(unrelated.to_vec()));
        assert_eq!(session.media_work_state(media_id), Some(MediaWorkState::Resizing));
        assert_eq!(session.tick(5, true).unwrap(), None);
        assert_eq!(state.borrow().sent.len(), 2);
        session.tick(6, true).unwrap();
        assert_eq!(session.media_work_state(media_id), Some(MediaWorkState::Sent));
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
        assert_eq!(session.tick(4, true), Err(SessionError::ReceiveResize(Error(-30))));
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
