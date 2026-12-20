//! Experimental bounded initial-state snapshot protocol.
use crate::document_client::Transport;
use crate::document_wire::{self, MAX_FRAME, VERSION};
use crate::ha::{self, MAX_MESSAGE_BYTES};
use crate::ha_events::MAX_CHUNK;

pub const START: u8 = 46;
pub const STATUS: u8 = 47;
pub const READ: u8 = 48;
pub const RELEASE: u8 = 49;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Pending,
    Ready,
    Failed(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    pub epoch: u64,
    pub id: u32,
    pub length: u32,
    pub http_status: Option<u16>,
}

#[derive(Debug)]
pub enum ClientError<E> {
    Transport(E),
    Remote(i32),
    Protocol,
}

pub struct Client<T> {
    transport: T,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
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

    /// A lost reply is uncertain; inspect status before starting another request.
    pub fn start(&mut self, epoch: u64, entity: &str) -> Result<u32, ClientError<T::Error>> {
        if epoch == 0 || !ha::valid_entity_id(entity) {
            return Err(ClientError::Protocol);
        }
        let mut frame = [0; MAX_FRAME];
        frame[..2].copy_from_slice(&[VERSION, START]);
        frame[2..10].copy_from_slice(&epoch.to_le_bytes());
        frame[10] = entity.len() as u8;
        frame[11..11 + entity.len()].copy_from_slice(entity.as_bytes());
        let mut output = [0; MAX_FRAME];
        if self.exchange(&frame[..11 + entity.len()], &mut output)? != 4 {
            return Err(ClientError::Protocol);
        }
        let id = u32::from_le_bytes(
            output[document_wire::RESPONSE_HEADER..document_wire::RESPONSE_HEADER + 4]
                .try_into()
                .map_err(|_| ClientError::Protocol)?,
        );
        if id == 0 {
            return Err(ClientError::Protocol);
        }
        Ok(id)
    }

    pub fn status(&mut self) -> Result<Status, ClientError<T::Error>> {
        let mut output = [0; MAX_FRAME];
        if self.exchange(&[VERSION, STATUS], &mut output)? != 23 {
            return Err(ClientError::Protocol);
        }
        let body = &output[document_wire::RESPONSE_HEADER..document_wire::RESPONSE_HEADER + 23];
        let epoch = u64::from_le_bytes(body[1..9].try_into().map_err(|_| ClientError::Protocol)?);
        let id = u32::from_le_bytes(body[9..13].try_into().map_err(|_| ClientError::Protocol)?);
        let length = u32::from_le_bytes(body[13..17].try_into().map_err(|_| ClientError::Protocol)?);
        let http = u16::from_le_bytes(body[17..19].try_into().map_err(|_| ClientError::Protocol)?);
        let error = i32::from_le_bytes(body[19..23].try_into().map_err(|_| ClientError::Protocol)?);
        if id != 0 && epoch == 0 {
            return Err(ClientError::Protocol);
        }
        let http_status = match http {
            0 => None,
            100..=599 => Some(http),
            _ => return Err(ClientError::Protocol),
        };
        let phase = match body[0] {
            0 if id == 0 && length == 0 && http == 0 && error == 0 => Phase::Idle,
            1 if id != 0 && length == 0 && error == 0 => Phase::Pending,
            2 if id != 0 && (1..=MAX_MESSAGE_BYTES as u32).contains(&length) && http == 200 && error == 0 => {
                Phase::Ready
            }
            3 if id != 0 && length == 0 && error < 0 => Phase::Failed(error),
            _ => return Err(ClientError::Protocol),
        };
        Ok(Status { phase, epoch, id, length, http_status })
    }

    pub fn read(&mut self, id: u32, offset: u32, output: &mut [u8]) -> Result<(u32, usize), ClientError<T::Error>> {
        if id == 0 || output.is_empty() || output.len() > MAX_CHUNK {
            return Err(ClientError::Protocol);
        }
        let mut request = [0; 12];
        request[..2].copy_from_slice(&[VERSION, READ]);
        request[2..6].copy_from_slice(&id.to_le_bytes());
        request[6..10].copy_from_slice(&offset.to_le_bytes());
        request[10..].copy_from_slice(&(output.len() as u16).to_le_bytes());
        let mut response = [0; MAX_FRAME];
        let size = self.exchange(&request, &mut response)?;
        if size < 4 || size - 4 > output.len() {
            return Err(ClientError::Protocol);
        }
        let body = &response[document_wire::RESPONSE_HEADER..document_wire::RESPONSE_HEADER + size];
        let total = u32::from_le_bytes(body[..4].try_into().map_err(|_| ClientError::Protocol)?);
        let count = size - 4;
        if total == 0
            || total as usize > MAX_MESSAGE_BYTES
            || offset > total
            || count != output.len().min((total - offset) as usize)
        {
            return Err(ClientError::Protocol);
        }
        output[..count].copy_from_slice(&body[4..]);
        Ok((total, count))
    }

    pub fn release(&mut self, id: u32) -> Result<(), ClientError<T::Error>> {
        if id == 0 {
            return Err(ClientError::Protocol);
        }
        let mut request = [0; 6];
        request[..2].copy_from_slice(&[VERSION, RELEASE]);
        request[2..].copy_from_slice(&id.to_le_bytes());
        let mut response = [0; MAX_FRAME];
        if self.exchange(&request, &mut response)? != 0 {
            return Err(ClientError::Protocol);
        }
        Ok(())
    }
}
