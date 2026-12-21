//! Deadline-bound coordination of the ordered entity cache and inbox.
use alloc::string::String;
use crate::{
    document_client::Transport,
    ha_entities::{self, EntitySubscription},
    ha_entity_pump::{self, Outcome},
    ha_entity_set::{EntitySet, QueueError, Reconcile, BUSY},
};

#[derive(Debug)]
pub enum Error<E> {
    Cache(ha_entities::Error),
    Queue(QueueError<E>),
    Inbox(ha_entity_pump::Error<E>),
    Timeout,
    Clock,
}

#[derive(Clone, Copy)]
enum Pending {
    Backpressure(u64),
    Queued(u64),
}

impl Pending {
    fn deadline(self) -> u64 {
        match self {
            Self::Backpressure(deadline) | Self::Queued(deadline) => deadline,
        }
    }
}

/// Owns the cache and allows only one subscription change at a time.
///
/// The clock must be monotonic nanoseconds and is sampled around each exchange.
/// Call both methods regularly, including while waiting for initial state.
/// Any timeout, clock error, or inbox failure requires resetting the Services
/// session. A returned message has already been acknowledged and must be
/// dispatched to other consumers; reset the session if dispatch fails.
/// A retryable busy response starts the same deadline as a queued operation.
pub struct EntityDriver {
    set: EntitySet,
    timeout_ns: u64,
    pending: Option<Pending>,
    last_now: Option<u64>,
    refreshing: bool,
}

impl EntityDriver {
    pub fn new(epoch: u64, timeout_ns: u64) -> Result<Self, ha_entities::Error> {
        if timeout_ns == 0 { return Err(ha_entities::Error::Invalid); }
        Ok(Self { set: EntitySet::new(epoch)?, timeout_ns, pending: None, last_now: None, refreshing: false })
    }

    fn check_time<E>(&mut self, now: u64) -> Result<(), Error<E>> {
        self.set.check_epoch(self.set.epoch()).map_err(Error::Cache)?;
        if self.last_now.is_some_and(|last| now < last) {
            self.set.invalidate();
            return Err(Error::Clock);
        }
        self.last_now = Some(now);
        if self.pending.is_some_and(|pending| now >= pending.deadline()) {
            self.set.invalidate();
            return Err(Error::Timeout);
        }
        Ok(())
    }

    pub fn get(&self, entity: &str) -> Result<Option<&EntitySubscription>, ha_entities::Error> {
        let entry = self.set.get(entity)?;
        Ok(if self.refreshing { None } else { entry })
    }

    /// Hide old state immediately, then asynchronously retire all subscriptions.
    /// Reconciliation requests fresh IDs even for entities shared with the old view.
    /// Continue polling to acknowledge old messages and ordered unsubscribe results.
    pub fn refresh(&mut self) {
        self.refreshing = true;
        if matches!(self.pending, Some(Pending::Backpressure(_))) {
            self.pending = None;
        }
    }

    /// Queue at most one change, then wait for its ordered completion.
    pub fn reconcile<T: Transport>(
        &mut self, transport: &mut T, desired: &[String], clock: &mut impl FnMut() -> u64,
    ) -> Result<Reconcile, Error<T::Error>> {
        let now = clock();
        self.check_time(now)?;
        EntitySet::validate_desired(desired).map_err(Error::Cache)?;
        if self.refreshing && !self.set.has_unconfirmed_operations()
            && matches!(self.pending, Some(Pending::Queued(_)))
        {
            self.pending = None;
        }
        let deadline = match self.pending {
            Some(Pending::Backpressure(deadline)) => deadline,
            Some(Pending::Queued(_)) => return Ok(Reconcile::Waiting),
            None => match now.checked_add(self.timeout_ns) {
                Some(deadline) => deadline,
                None => {
                    self.set.invalidate();
                    return Err(Error::Clock);
                }
            },
        };
        let result = if self.refreshing {
            match self.set.reconcile(transport, &[]) {
                Ok(Reconcile::Ready) => {
                    self.refreshing = false;
                    self.set.reconcile(transport, desired)
                }
                result => result,
            }
        } else {
            self.set.reconcile(transport, desired)
        };
        let result = match result {
            Ok(result) => result,
            Err(error @ QueueError::Request(crate::ha_subscriptions::ClientError::Remote(BUSY))) => {
                self.pending = Some(Pending::Backpressure(deadline));
                self.check_time(clock())?;
                return Err(Error::Queue(error));
            }
            Err(error) => return Err(Error::Queue(error)),
        };
        match result {
            Reconcile::Queued => self.pending = Some(Pending::Queued(deadline)),
            Reconcile::Ready => self.pending = None,
            Reconcile::Waiting => {}
        }
        self.check_time(clock())?;
        Ok(result)
    }

    /// Read and acknowledge at most one inbox message.
    pub fn poll<T: Transport>(
        &mut self, transport: &mut T, clock: &mut impl FnMut() -> u64,
    ) -> Result<Outcome, Error<T::Error>> {
        self.check_time(clock())?;
        let mut outcome = ha_entity_pump::poll(&mut self.set, transport).map_err(Error::Inbox)?;
        self.check_time(clock())?;
        let pending = if self.refreshing { self.set.has_unconfirmed_operations() } else { self.set.has_pending_operations() };
        if matches!(self.pending, Some(Pending::Queued(_))) && !pending {
            self.pending = None;
        }
        if self.refreshing { outcome.changed = false; }
        Ok(outcome)
    }
}
