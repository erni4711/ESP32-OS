//! Read and acknowledge the ordered HA inbox for an entity set.
use alloc::vec::Vec;
use crate::{
    document_client::Transport,
    ha_entities,
    ha_entity_set::EntitySet,
    ha_events::{self, Connection, MAX_CHUNK},
};

#[derive(Debug)]
pub enum Error<E> {
    Inbox(ha_events::ClientError<E>),
    Cache(ha_entities::Error),
    NoMemory,
    ChangedDuringRead,
    Disconnected,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub id: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub connection: Connection,
    pub epoch: u64,
    pub changed: bool,
    pub message: Option<Message>,
}

/// Read at most one complete message. Any failure invalidates the whole set;
/// the caller must discard it and recreate subscriptions. The caller must
/// dispatch the returned message to other consumers, including command and
/// unsubscribe tracking. If that dispatch fails, reset the session because
/// the message has already been acknowledged.
pub fn poll<T: Transport>(set: &mut EntitySet, transport: &mut T) -> Result<Outcome, Error<T::Error>> {
    let result = poll_inner(set, transport);
    if result.is_err() { set.invalidate(); }
    result
}

fn poll_inner<T: Transport>(set: &mut EntitySet, transport: &mut T) -> Result<Outcome, Error<T::Error>> {
    let mut inbox = ha_events::Client::new(transport);
    let before = inbox.status().map_err(Error::Inbox)?;
    set.check_epoch(before.epoch).map_err(Error::Cache)?;
    if before.connection != Connection::Ready && set.has_live_state() { return Err(Error::Disconnected); }
    let Some((id, length)) = before.message else {
        return Ok(Outcome { connection: before.connection, epoch: before.epoch, changed: false, message: None });
    };
    let mut data = Vec::new();
    data.try_reserve_exact(length as usize).map_err(|_| Error::NoMemory)?;
    data.resize(length as usize, 0);
    let mut offset = 0;
    while offset < data.len() {
        let end = (offset + MAX_CHUNK).min(data.len());
        let (total, count) = inbox.read(id, offset as u32, &mut data[offset..end]).map_err(Error::Inbox)?;
        if total != length || count != end - offset { return Err(Error::ChangedDuringRead); }
        offset = end;
    }
    let after = inbox.status().map_err(Error::Inbox)?;
    if after.epoch != before.epoch || after.message != before.message { return Err(Error::ChangedDuringRead); }
    if after.connection != Connection::Ready && set.has_live_state() { return Err(Error::Disconnected); }
    let changed = set.ingest(after.epoch, id, &data).map_err(Error::Cache)?;
    if after.connection != Connection::Ready && set.has_live_state() { return Err(Error::Disconnected); }
    inbox.ack(id).map_err(Error::Inbox)?;
    Ok(Outcome { connection: after.connection, epoch: after.epoch, changed, message: Some(Message { id, data }) })
}

#[cfg(test)]
#[path = "ha_entity_pump_tests.rs"]
mod tests;
