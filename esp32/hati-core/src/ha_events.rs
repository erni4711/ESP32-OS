//! Experimental owner-scoped, bounded Home Assistant message delivery.

use crate::document_client::Transport;
use crate::document_wire::{self, MAX_FRAME, VERSION};
use crate::ha::MAX_MESSAGE_BYTES;
use alloc::vec::Vec;

pub const STATUS: u8 = 42;
pub const READ: u8 = 43;
pub const ACK: u8 = 44;
pub const WATCH: u8 = 100;
pub const MAX_CHUNK: usize = 1984;
pub const NOTIFY: &[u8] = b"hati.ha.changed.v1";
const INVALID: i32 = -33;
const NO_PEER: i32 = -36;
const EMPTY: i32 = -40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Offline,
    Connecting,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub connection: Connection,
    pub epoch: u64,
    pub message: Option<(u32, u32)>,
}

pub struct Inbox {
    next_id: u64,
    pending: Option<(u32, Message)>,
    last_ack: Option<u32>,
    epoch: u64,
}

enum Message {
    Owned(Vec<u8>),
    External(u32),
}

impl Message {
    fn len(&self) -> usize {
        match self { Self::Owned(data) => data.len(), Self::External(length) => *length as usize }
    }
}

pub trait ExternalMessage {
    fn read(&mut self, offset: u32, output: &mut [u8]) -> Result<usize, i32>;
    fn acknowledge(&mut self) -> Result<(), i32>;
}

struct NoExternal;
impl ExternalMessage for NoExternal {
    fn read(&mut self, _: u32, _: &mut [u8]) -> Result<usize, i32> { Err(NO_PEER) }
    fn acknowledge(&mut self) -> Result<(), i32> { Err(NO_PEER) }
}

impl Default for Inbox {
    fn default() -> Self {
        Self { next_id: 1, pending: None, last_ack: None, epoch: 0 }
    }
}

impl Inbox {
    pub fn is_empty(&self) -> bool {
        self.pending.is_none()
    }
    pub fn has_external(&self) -> bool {
        self.pending.as_ref().is_some_and(|(_, message)| matches!(message, Message::External(_)))
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn status(&self, connection: Connection) -> Status {
        Status {
            connection,
            epoch: self.epoch,
            message: self.pending.as_ref().map(|(id, data)| (*id, data.len() as u32)),
        }
    }

    pub fn clear(&mut self) -> Result<(), i32> {
        self.epoch = self.epoch.checked_add(1).ok_or(-30)?;
        self.discard();
        Ok(())
    }

    pub fn discard(&mut self) {
        self.pending = None;
        self.last_ack = None;
    }

    /// The caller retains the message until it has reserved an inbox slot.
    pub fn push(&mut self, message: Vec<u8>) -> Result<(), i32> {
        if self.pending.is_some() {
            return Err(-35);
        }
        if message.is_empty() || message.len() > MAX_MESSAGE_BYTES || core::str::from_utf8(&message).is_err() {
            return Err(INVALID);
        }
        let id = u32::try_from(self.next_id).map_err(|_| -30)?;
        self.next_id += 1;
        self.pending = Some((id, Message::Owned(message)));
        Ok(())
    }

    pub fn push_external(&mut self, length: u32) -> Result<(), i32> {
        if self.pending.is_some() { return Err(-35); }
        if length == 0 || length as usize > crate::gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES { return Err(INVALID); }
        let id = u32::try_from(self.next_id).map_err(|_| -30)?;
        self.next_id += 1;
        self.pending = Some((id, Message::External(length)));
        Ok(())
    }

    pub fn dispatch(
        &mut self,
        owner: Option<u32>,
        peer: u32,
        connection: Connection,
        request: &[u8],
        output: &mut [u8],
    ) -> Option<usize> {
        self.dispatch_external(owner, peer, connection, request, output, &mut NoExternal)
    }

    pub fn dispatch_external(
        &mut self,
        owner: Option<u32>,
        peer: u32,
        connection: Connection,
        request: &[u8],
        output: &mut [u8],
        external: &mut (impl ExternalMessage + ?Sized),
    ) -> Option<usize> {
        if output.len() < MAX_FRAME {
            return None;
        }
        let op = *request.get(1)?;
        let mut body = [0; MAX_CHUNK + 4];
        let mut body_len = 0;
        let code = if peer == 0 || owner != Some(peer) {
            NO_PEER
        } else if request.first() != Some(&VERSION) || request.len() > MAX_FRAME {
            INVALID
        } else {
            match op {
                STATUS if request.len() == 2 => {
                    body[0] = match connection {
                        Connection::Offline => 0,
                        Connection::Connecting => 1,
                        Connection::Ready => 2,
                    };
                    body[1..9].copy_from_slice(&self.epoch.to_le_bytes());
                    if let Some((id, data)) = &self.pending {
                        body[9..13].copy_from_slice(&id.to_le_bytes());
                        body[13..17].copy_from_slice(&(data.len() as u32).to_le_bytes());
                    }
                    body_len = 17;
                    0
                }
                READ if request.len() == 12 => {
                    let id = u32::from_le_bytes(request[2..6].try_into().ok()?);
                    let offset = u32::from_le_bytes(request[6..10].try_into().ok()?) as usize;
                    let capacity = u16::from_le_bytes(request[10..12].try_into().ok()?) as usize;
                    if id == 0 || !(1..=MAX_CHUNK).contains(&capacity) {
                        INVALID
                    } else {
                        match &self.pending {
                            Some((current, data)) if *current == id && offset <= data.len() => {
                                let count = capacity.min(data.len() - offset);
                                let result = match data {
                                    Message::Owned(data) => {
                                        body[4..4 + count].copy_from_slice(&data[offset..offset + count]);
                                        Ok(count)
                                    }
                                    Message::External(_) if count == 0 => Ok(0),
                                    Message::External(_) => external.read(offset as u32, &mut body[4..4 + count]),
                                };
                                match result {
                                    Ok(actual) if actual == count => {
                                        body[..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
                                        body_len = 4 + count;
                                        0
                                    }
                                    Ok(_) => INVALID,
                                    Err(code) if code < 0 => code,
                                    Err(_) => INVALID,
                                }
                            }
                            Some((current, _)) if *current != id => NO_PEER,
                            None => EMPTY,
                            _ => INVALID,
                        }
                    }
                }
                ACK if request.len() == 6 => {
                    let id = u32::from_le_bytes(request[2..6].try_into().ok()?);
                    if self.pending.as_ref().is_some_and(|(current, _)| *current == id) {
                        let result = if self.has_external() { external.acknowledge() } else { Ok(()) };
                        match result {
                            Ok(()) => {
                                self.pending = None;
                                self.last_ack = Some(id);
                                0
                            }
                            Err(code) if code < 0 => code,
                            Err(_) => INVALID,
                        }
                    } else if self.last_ack == Some(id) {
                        0
                    } else {
                        NO_PEER
                    }
                }
                _ => INVALID,
            }
        };
        document_wire::encode_response(output, op, code, &body[..body_len])
    }
}

#[derive(Debug)]
pub enum ClientError<E> {
    Transport(E),
    Remote(i32),
    Protocol,
}

pub struct Client<T> {
    transport: T,
    codes: [u8; 3],
    max_message: usize,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self { transport, codes: [STATUS, READ, ACK], max_message: MAX_MESSAGE_BYTES }
    }

    pub(crate) fn with_codes(transport: T, codes: [u8; 3], max_message: usize) -> Self {
        Self { transport, codes, max_message }
    }
    pub fn into_transport(self) -> T {
        self.transport
    }

    fn exchange(&mut self, request: &[u8], output: &mut [u8; MAX_FRAME]) -> Result<usize, ClientError<T::Error>> {
        let size = self.transport.exchange(request, output).map_err(ClientError::Transport)?;
        let frame = output.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(frame, request[1]).ok_or(ClientError::Protocol)?;
        if status < 0 && body.is_empty() {
            return Err(ClientError::Remote(status));
        }
        if status != 0 {
            return Err(ClientError::Protocol);
        }
        Ok(body.len())
    }

    pub fn status(&mut self) -> Result<Status, ClientError<T::Error>> {
        let mut response = [0; MAX_FRAME];
        if self.exchange(&[VERSION, self.codes[0]], &mut response)? != 17 {
            return Err(ClientError::Protocol);
        }
        let body = &response[document_wire::RESPONSE_HEADER..];
        let connection = match body[0] {
            0 => Connection::Offline,
            1 => Connection::Connecting,
            2 => Connection::Ready,
            _ => return Err(ClientError::Protocol),
        };
        let epoch = u64::from_le_bytes(body[1..9].try_into().map_err(|_| ClientError::Protocol)?);
        let id = u32::from_le_bytes(body[9..13].try_into().map_err(|_| ClientError::Protocol)?);
        let length = u32::from_le_bytes(body[13..17].try_into().map_err(|_| ClientError::Protocol)?);
        let message = match (id, length) {
            (0, 0) => None,
            (id, length) if id != 0 && (1..=self.max_message as u32).contains(&length) => Some((id, length)),
            _ => return Err(ClientError::Protocol),
        };
        Ok(Status { connection, epoch, message })
    }

    pub fn watch(&mut self) -> Result<(), ClientError<T::Error>> {
        let mut response = [0; MAX_FRAME];
        if self.exchange(&[VERSION, WATCH], &mut response)? != 0 {
            return Err(ClientError::Protocol);
        }
        Ok(())
    }

    pub fn read(&mut self, id: u32, offset: u32, output: &mut [u8]) -> Result<(u32, usize), ClientError<T::Error>> {
        if id == 0 || output.is_empty() || output.len() > MAX_CHUNK {
            return Err(ClientError::Protocol);
        }
        let mut request = [0; 12];
        request[..2].copy_from_slice(&[VERSION, self.codes[1]]);
        request[2..6].copy_from_slice(&id.to_le_bytes());
        request[6..10].copy_from_slice(&offset.to_le_bytes());
        request[10..12].copy_from_slice(&(output.len() as u16).to_le_bytes());
        let mut response = [0; MAX_FRAME];
        let size = self.exchange(&request, &mut response)?;
        if size < 4 || size - 4 > output.len() {
            return Err(ClientError::Protocol);
        }
        let body = &response[document_wire::RESPONSE_HEADER..document_wire::RESPONSE_HEADER + size];
        let total = u32::from_le_bytes(body[..4].try_into().map_err(|_| ClientError::Protocol)?);
        let count = size - 4;
        if total == 0
            || total as usize > self.max_message
            || offset > total
            || count != output.len().min((total - offset) as usize)
        {
            return Err(ClientError::Protocol);
        }
        output[..count].copy_from_slice(&body[4..]);
        Ok((total, count))
    }

    pub fn ack(&mut self, id: u32) -> Result<(), ClientError<T::Error>> {
        if id == 0 {
            return Err(ClientError::Protocol);
        }
        let mut request = [0; 6];
        request[..2].copy_from_slice(&[VERSION, self.codes[2]]);
        request[2..].copy_from_slice(&id.to_le_bytes());
        let mut response = [0; MAX_FRAME];
        if self.exchange(&request, &mut response)? != 0 {
            return Err(ClientError::Protocol);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "ha_events_tests.rs"]
mod tests;
