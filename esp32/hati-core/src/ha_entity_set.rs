//! Ordered state for a group of filtered Home Assistant subscriptions.
use alloc::{string::String, vec::Vec};
use crate::ha_entity_json::{self, Value};
use crate::{document_client::Transport, ha::{self, MAX_MESSAGE_BYTES}, ha_subscriptions};
use crate::ha_entities::{EntitySubscription, Error, Update};

/// Matches the experimental Services subscription limit.
pub const MAX_SUBSCRIPTIONS: usize = 70;

/// Maximum combined serialized size of the retained raw entity states.
pub const MAX_CACHED_JSON_BYTES: usize = 64 * 1024;
pub(crate) const BUSY: i32 = -35;

#[derive(Debug)]
pub enum QueueError<E> {
    Cache(Error),
    Request(ha_subscriptions::ClientError<E>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconcile {
    Queued,
    Waiting,
    Ready,
}

/// Every inbox message must be ingested, including unrelated messages.
/// A failed set must be discarded and subscriptions recreated.
///
/// The serialized cache bound does not include allocator overhead, parsed
/// states, incoming messages, or temporary values.
pub struct EntitySet {
    epoch: u64,
    last_message: u32,
    entries: Vec<EntitySubscription>,
    unsubscribes: Vec<(u64, u64)>,
    failed: bool,
}

impl EntitySet {
    pub fn new(epoch: u64) -> Result<Self, Error> {
        if epoch == 0 { return Err(Error::Invalid); }
        Ok(Self { epoch, last_message: 0, entries: Vec::new(), unsubscribes: Vec::new(), failed: false })
    }

    /// Only register a newly queued subscription, before its inbox result is consumed.
    /// Reusing an already active Services subscription cannot recreate its initial event.
    pub fn add(&mut self, id: u64, entity: &str) -> Result<(), Error> {
        if self.failed { return Err(Error::Desynchronized); }
        if id < 2 || self.entries.iter().any(|entry| entry.id() == id || entry.entity() == entity)
            || self.unsubscribes.iter().any(|(_, request)| *request == id) {
            return Err(Error::Invalid);
        }
        if self.entries.len() >= MAX_SUBSCRIPTIONS { return Err(Error::TooLarge); }
        let entry = EntitySubscription::new(self.epoch, id, entity)?;
        self.entries.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.entries.push(entry);
        Ok(())
    }

    /// Queue a new subscription and register it before reading the inbox.
    /// Services rejects existing subscriptions instead of reusing their IDs.
    /// A remote busy response can be retried. Other request or
    /// post-queue registration errors invalidate the set; reset the Services
    /// session before retrying.
    pub fn subscribe<T: Transport>(&mut self, transport: &mut T, entity: &str) -> Result<u64, QueueError<T::Error>> {
        if self.failed { return Err(QueueError::Cache(Error::Desynchronized)); }
        if !ha::valid_entity_id(entity) || self.entries.iter().any(|entry| entry.entity() == entity) {
            return Err(QueueError::Cache(Error::Invalid));
        }
        if self.entries.len() >= MAX_SUBSCRIPTIONS { return Err(QueueError::Cache(Error::TooLarge)); }
        let id = match ha_subscriptions::Client::new(transport).subscribe_fresh(self.epoch, entity) {
            Ok(id) => id,
            Err(error @ ha_subscriptions::ClientError::Remote(BUSY)) => return Err(QueueError::Request(error)),
            Err(error) => {
                self.invalidate();
                return Err(QueueError::Request(error));
            }
        };
        if let Err(error) = self.add(id, entity) {
            self.invalidate();
            return Err(QueueError::Cache(error));
        }
        Ok(id)
    }

    /// Queue and track an unsubscribe. A remote busy response can be retried.
    /// Other request or post-queue tracking failures require a session reset.
    pub fn unsubscribe<T: Transport>(&mut self, transport: &mut T, subscription: u64) -> Result<u64, QueueError<T::Error>> {
        if self.failed { return Err(QueueError::Cache(Error::Desynchronized)); }
        if !self.entries.iter().any(|entry| entry.id() == subscription)
            || self.unsubscribes.iter().any(|(id, _)| *id == subscription) {
            return Err(QueueError::Cache(Error::Invalid));
        }
        let request = match ha_subscriptions::Client::new(transport).unsubscribe(self.epoch, subscription) {
            Ok(request) => request,
            Err(error @ ha_subscriptions::ClientError::Remote(BUSY)) => return Err(QueueError::Request(error)),
            Err(error) => {
                self.invalidate();
                return Err(QueueError::Request(error));
            }
        };
        if let Err(error) = self.track_unsubscribe(subscription, request) {
            self.invalidate();
            return Err(QueueError::Cache(error));
        }
        Ok(request)
    }

    /// Move toward the desired entity set, queueing at most one operation.
    /// Pump every inbox message between calls. Do not retry a failed request
    /// except for an explicit Services busy response.
    pub fn reconcile<T: Transport>(&mut self, transport: &mut T, desired: &[String]) -> Result<Reconcile, QueueError<T::Error>> {
        if self.failed { return Err(QueueError::Cache(Error::Desynchronized)); }
        Self::validate_desired(desired).map_err(QueueError::Cache)?;
        let stale = self.entries.iter().find(|entry| {
            !desired.iter().any(|entity| entity == entry.entity())
                && !self.unsubscribes.iter().any(|(subscription, _)| *subscription == entry.id())
        });
        if let Some(entry) = stale {
            if !entry.accepted() { return Ok(Reconcile::Waiting); }
            let id = entry.id();
            self.unsubscribe(transport, id)?;
            return Ok(Reconcile::Queued);
        }
        if !self.unsubscribes.is_empty() { return Ok(Reconcile::Waiting); }
        if let Some(entity) = desired.iter().find(|entity| !self.entries.iter().any(|entry| entry.entity() == entity.as_str())) {
            self.subscribe(transport, entity)?;
            return Ok(Reconcile::Queued);
        }
        if self.entries.iter().all(EntitySubscription::ready) { Ok(Reconcile::Ready) } else { Ok(Reconcile::Waiting) }
    }

    pub fn get(&self, entity: &str) -> Result<Option<&EntitySubscription>, Error> {
        if self.failed { return Err(Error::Desynchronized); }
        Ok(self.entries.iter().find(|entry| entry.entity() == entity))
    }

    pub fn epoch(&self) -> u64 { self.epoch }

    pub(crate) fn check_epoch(&self, epoch: u64) -> Result<(), Error> {
        if self.failed { return Err(Error::Desynchronized); }
        if epoch != self.epoch { return Err(Error::StaleEpoch); }
        Ok(())
    }

    pub(crate) fn has_live_state(&self) -> bool {
        self.entries.iter().any(EntitySubscription::ready)
    }

    pub(crate) fn has_pending_operations(&self) -> bool {
        !self.unsubscribes.is_empty() || self.entries.iter().any(|entry| !entry.ready())
    }

    pub(crate) fn has_unconfirmed_operations(&self) -> bool {
        !self.unsubscribes.is_empty() || self.entries.iter().any(|entry| !entry.accepted())
    }

    pub(crate) fn invalidate(&mut self) {
        self.entries.clear();
        self.unsubscribes.clear();
        self.failed = true;
    }

    pub(crate) fn validate_desired(desired: &[String]) -> Result<(), Error> {
        if desired.len() > MAX_SUBSCRIPTIONS { return Err(Error::TooLarge); }
        if desired.iter().enumerate().any(|(index, entity)| {
            !ha::valid_entity_id(entity) || desired[..index].contains(entity)
        }) {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    /// Track a successfully queued unsubscribe before consuming its result.
    /// If this fails after queueing, reset the session: the outcome is uncertain.
    /// A successful ordered result removes the subscription; a rejection
    /// invalidates the entire set.
    pub fn track_unsubscribe(&mut self, subscription: u64, request: u64) -> Result<(), Error> {
        if self.failed { return Err(Error::Desynchronized); }
        if request < 2 || !self.entries.iter().any(|entry| entry.id() == subscription)
            || self.entries.iter().any(|entry| entry.id() == request)
            || self.unsubscribes.iter().any(|(id, pending)| *id == subscription || *pending == request) {
            return Err(Error::Invalid);
        }
        self.unsubscribes.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.unsubscribes.push((subscription, request));
        Ok(())
    }

    /// Returns true if an entity became ready, changed or was unsubscribed.
    pub fn ingest(&mut self, epoch: u64, message_id: u32, message: &[u8]) -> Result<bool, Error> {
        if self.failed { return Err(Error::Desynchronized); }
        let result = self.ingest_inner(epoch, message_id, message);
        if result.is_err() {
            self.invalidate();
        }
        result
    }

    fn ingest_inner(&mut self, epoch: u64, message_id: u32, message: &[u8]) -> Result<bool, Error> {
        if epoch != self.epoch { return Err(Error::StaleEpoch); }
        if message_id == 0 || message_id < self.last_message { return Err(Error::OutOfOrder); }
        if message_id == self.last_message { return Ok(false); }
        if self.last_message != 0 && self.last_message.checked_add(1) != Some(message_id) {
            return Err(Error::OutOfOrder);
        }
        if message.len() > MAX_MESSAGE_BYTES { return Err(Error::TooLarge); }
        let id = crate::ha_entity_envelope::message_id(message).map_err(|error| match error {
            crate::ha_entity_envelope::Error::Invalid => Error::Invalid,
            crate::ha_entity_envelope::Error::NoMemory => Error::NoMemory,
        })?;
        let tracked = id.is_some_and(|id| {
            self.entries.iter().any(|entry| entry.id() == id)
                || self.unsubscribes.iter().any(|(_, request)| *request == id)
        });
        if !tracked {
            for entry in &mut self.entries {
                entry.ingest_unrelated(epoch, message_id)?;
            }
            self.last_message = message_id;
            return Ok(false);
        }
        if !crate::ha_entity_complexity::message_within_limit(message) { return Err(Error::TooLarge); }
        if let Some((id, success)) = crate::ha_entity_envelope::simple_result(message) {
            for entry in &mut self.entries {
                entry.ingest_simple_result(epoch, message_id, id, success)?;
            }
            let mut changed = false;
            if let Some(index) = self.unsubscribes.iter().position(|(_, request)| *request == id) {
                if !success { return Err(Error::Rejected); }
                let (subscription, _) = self.unsubscribes.swap_remove(index);
                let entry = self.entries.iter().position(|entry| entry.id() == subscription).ok_or(Error::Invalid)?;
                self.entries.remove(entry);
                changed = true;
            }
            self.last_message = message_id;
            return Ok(changed);
        }
        if let Some(index) = id.and_then(|id| self.entries.iter().position(|entry| entry.id() == id)) {
            if let Some(state) = crate::ha_entity_envelope::simple_initial_state(
                message,
                self.entries[index].id(),
                self.entries[index].entity(),
            ).map_err(|error| match error {
                crate::ha_entity_envelope::Error::Invalid => Error::Invalid,
                crate::ha_entity_envelope::Error::NoMemory => Error::NoMemory,
            })? {
                let subscription = self.entries[index].id();
                let changed = matches!(
                    self.entries[index].ingest_simple_initial_state(epoch, message_id, subscription, state)?,
                    Update::Initial | Update::Changed
                );
                for (entry_index, entry) in self.entries.iter_mut().enumerate() {
                    if entry_index != index {
                        entry.ingest_unrelated(epoch, message_id)?;
                    }
                }
                let total = self.entries.iter().try_fold(0usize, |total, entry| total.checked_add(entry.raw_bytes()))
                    .ok_or(Error::TooLarge)?;
                if total > MAX_CACHED_JSON_BYTES { return Err(Error::TooLarge); }
                let structure = self.entries.iter().try_fold(0usize, |total, entry| total.checked_add(entry.raw_structure()))
                    .ok_or(Error::TooLarge)?;
                if structure > crate::ha_entity_complexity::MAX_JSON_STRUCTURE { return Err(Error::TooLarge); }
                self.last_message = message_id;
                return Ok(changed);
            }
        }
        let mut value = ha_entity_json::from_slice(message).map_err(|error| match error {
            ha_entity_json::Error::Invalid => Error::Invalid,
            ha_entity_json::Error::TooLarge => Error::TooLarge,
            ha_entity_json::Error::NoMemory => Error::NoMemory,
        })?;
        if value.get("type").and_then(Value::as_str).is_none() { return Err(Error::Invalid); }
        let mut changed = false;
        for entry in &mut self.entries {
            changed |= matches!(entry.ingest_parsed(epoch, message_id, &mut value)?, Update::Initial | Update::Changed);
        }
        if let Some(index) = self.unsubscribes.iter().position(|(_, request)| {
            value.get("id").and_then(Value::as_u64) == Some(*request)
        }) {
            if value.get("type").and_then(Value::as_str) != Some("result") { return Err(Error::Invalid); }
            match value.get("success").and_then(Value::as_bool) {
                Some(true) => {}
                Some(false) => return Err(Error::Rejected),
                None => return Err(Error::Invalid),
            }
            let (subscription, _) = self.unsubscribes.swap_remove(index);
            let entry = self.entries.iter().position(|entry| entry.id() == subscription).ok_or(Error::Invalid)?;
            self.entries.remove(entry);
            changed = true;
        }
        let total = self.entries.iter().try_fold(0usize, |total, entry| total.checked_add(entry.raw_bytes()))
            .ok_or(Error::TooLarge)?;
        if total > MAX_CACHED_JSON_BYTES { return Err(Error::TooLarge); }
        let structure = self.entries.iter().try_fold(0usize, |total, entry| total.checked_add(entry.raw_structure()))
            .ok_or(Error::TooLarge)?;
        if structure > crate::ha_entity_complexity::MAX_JSON_STRUCTURE { return Err(Error::TooLarge); }
        self.last_message = message_id;
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "ha_entity_set_tests.rs"]
mod tests;
