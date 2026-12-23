//! Owner-scoped, bounded Energy cycle using the shared HA command queue.
use crate::ha_session::{Session, Socket};
use alloc::{
    string::{String, ToString},
    vec,
};
use esp32os_app::Error;
use hati_core::{energy, ha_energy};

trait Queue {
    fn queue(&mut self, request: &ha_energy::Request<'_>) -> Result<u64, i32>;
}

impl<S: Socket> Queue for Session<S> {
    fn queue(&mut self, request: &ha_energy::Request<'_>) -> Result<u64, i32> {
        self.queue_energy(request)
    }
}

enum Phase {
    Preferences,
    Statistics(energy::Cycle),
    Complete(Result<f64, i32>),
}

struct Active {
    epoch: u64,
    token: u32,
    target: String,
    start: String,
    end: String,
    phase: Phase,
    pending: Option<u64>,
}

#[derive(Default)]
pub struct Cycles {
    active: Option<Active>,
    next_token: u32,
    last_release: Option<(u64, u32)>,
}

fn copy(value: &str) -> Result<String, i32> {
    let mut result = String::new();
    result.try_reserve_exact(value.len()).map_err(|_| -30)?;
    result.push_str(value);
    Ok(result)
}

impl Cycles {
    pub fn clear(&mut self) {
        self.active = None;
        self.last_release = None;
    }

    pub fn start(&mut self, epoch: u64, target: &str, start: &str, end: &str) -> Result<u32, i32> {
        let request = ha_energy::Request::Statistics { statistic: target, start, end };
        let mut frame = [0; hati_core::document_wire::MAX_FRAME];
        ha_energy::encode(epoch, &request, &mut frame).ok_or(Error::INVALID.0)?;
        if let Some(active) = &self.active {
            return if active.epoch == epoch && active.target == target && active.start == start && active.end == end {
                Ok(active.token)
            } else {
                Err(Error::BUSY.0)
            };
        }
        let token = self.next_token.checked_add(1).ok_or(-30)?;
        let active = Active {
            epoch,
            token,
            target: copy(target)?,
            start: copy(start)?,
            end: copy(end)?,
            phase: Phase::Preferences,
            pending: None,
        };
        self.next_token = token;
        self.active = Some(active);
        self.last_release = None;
        Ok(token)
    }

    pub fn status(&self, epoch: u64, token: u32) -> Result<[u8; 13], i32> {
        let active = self.active.as_ref().filter(|a| a.epoch == epoch && a.token == token).ok_or(Error::NO_PEER.0)?;
        let mut body = [0; 13];
        match active.phase {
            Phase::Preferences | Phase::Statistics(_) => body[0] = 1,
            Phase::Complete(Ok(value)) => {
                body[0] = 2;
                body[5..].copy_from_slice(&value.to_le_bytes());
            }
            Phase::Complete(Err(code)) => {
                body[0] = 3;
                body[1..5].copy_from_slice(&code.to_le_bytes());
            }
        }
        Ok(body)
    }

    pub fn release(&mut self, epoch: u64, token: u32) -> Result<(), i32> {
        if self.active.as_ref().is_some_and(|a| a.epoch == epoch && a.token == token) {
            self.active = None;
            self.last_release = Some((epoch, token));
            Ok(())
        } else if self.last_release == Some((epoch, token)) {
            Ok(())
        } else {
            Err(Error::NO_PEER.0)
        }
    }

    pub fn tick<S: Socket>(&mut self, session: &mut Session<S>) {
        self.schedule(session);
    }

    #[inline(never)]
    fn schedule(&mut self, queue: &mut impl Queue) {
        let Some(active) = &mut self.active else { return };
        if active.pending.is_some() {
            return;
        }
        let result = match &mut active.phase {
            Phase::Preferences => queue.queue(&ha_energy::Request::Preferences),
            Phase::Statistics(cycle) => {
                if cycle.pending_source().is_none() {
                    if cycle.next().is_err() {
                        active.phase = Phase::Complete(Err(Error::INVALID.0));
                        return;
                    }
                }
                if let Some(source) = cycle.pending_source() {
                    queue.queue(&ha_energy::Request::Statistics {
                        statistic: &source.id,
                        start: &active.start,
                        end: &active.end,
                    })
                } else {
                    let phase = core::mem::replace(&mut active.phase, Phase::Complete(Err(Error::INVALID.0)));
                    if let Phase::Statistics(cycle) = phase {
                        let result = cycle
                            .finish()
                            .ok()
                            .and_then(|entries| entries.into_iter().next())
                            .and_then(|entry| entry.total)
                            .ok_or(-9);
                        active.phase = Phase::Complete(result);
                    }
                    return;
                }
            }
            Phase::Complete(_) => return,
        };
        match result {
            Ok(id) => active.pending = Some(id),
            Err(code) if code == Error::BUSY.0 => {}
            Err(code) => active.phase = Phase::Complete(Err(code)),
        }
    }

    #[inline(never)]
    pub fn ingest(&mut self, bytes: &[u8]) -> Result<(), i32> {
        let Some(active) = &mut self.active else { return Ok(()) };
        let Some(id) = active.pending else { return Ok(()) };
        let Some((success, value)) = ha_energy::result(bytes, id).map_err(|_| Error::INVALID.0)? else { return Ok(()) };
        active.pending = None;
        match &mut active.phase {
            Phase::Preferences => {
                if success {
                    active.phase = match energy::Cycle::from_preferences(vec![active.target.to_string()], &value) {
                        Ok(cycle) => Phase::Statistics(cycle),
                        Err(_) => Phase::Complete(Err(Error::INVALID.0)),
                    };
                } else {
                    active.phase = Phase::Complete(Err(-9));
                }
            }
            Phase::Statistics(cycle) => {
                if cycle.record(success, &value).is_err() {
                    active.phase = Phase::Complete(Err(Error::INVALID.0));
                }
            }
            Phase::Complete(_) => return Err(Error::INVALID.0),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[derive(Default)]
    struct Mock {
        sent: Vec<String>,
        busy: bool,
    }
    impl Queue for Mock {
        fn queue(&mut self, request: &ha_energy::Request<'_>) -> Result<u64, i32> {
            if self.busy {
                return Err(Error::BUSY.0);
            }
            let id = self.sent.len() as u64 + 2;
            self.sent.push(ha_energy::message(id, request).unwrap());
            Ok(id)
        }
    }

    #[test]
    fn cycle_retries_backpressure_aggregates_and_cleans_up() {
        let mut cycles = Cycles::default();
        let mut queue = Mock::default();
        let token = cycles.start(1, "consumption_total", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z").unwrap();
        assert_eq!(cycles.start(1, "consumption_total", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z"), Ok(token));
        assert_eq!(cycles.start(1, "sensor.other", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z"), Err(Error::BUSY.0));
        queue.busy = true;
        cycles.schedule(&mut queue);
        assert!(queue.sent.is_empty());
        queue.busy = false;
        cycles.schedule(&mut queue);
        cycles.ingest(br#"{"type":"result","id":9,"success":true}"#).unwrap();
        cycles.ingest(br#"{"type":"result","id":2,"success":true,"result":{"energy_sources":[{"type":"grid","flow_from":[{"stat_energy_from":"sensor.in"}],"flow_to":[{"stat_energy_to":"sensor.out"}]}]}}"#).unwrap();
        queue.busy = true;
        cycles.schedule(&mut queue);
        queue.busy = false;
        cycles.schedule(&mut queue);
        cycles
            .ingest(br#"{"type":"result","id":3,"success":true,"result":{"sensor.in":[{"start":1,"change":4}]}}"#)
            .unwrap();
        cycles.schedule(&mut queue);
        cycles
            .ingest(br#"{"type":"result","id":4,"success":true,"result":{"sensor.out":[{"start":1,"change":1.5}]}}"#)
            .unwrap();
        cycles.schedule(&mut queue);
        let status = cycles.status(1, token).unwrap();
        assert_eq!(status[0], 2);
        assert_eq!(f64::from_le_bytes(status[5..].try_into().unwrap()), 2.5);
        assert_eq!(cycles.status(2, token), Err(Error::NO_PEER.0));
        assert_eq!(cycles.release(1, token), Ok(()));
        assert_eq!(cycles.release(1, token), Ok(()));
        assert_eq!(cycles.status(1, token), Err(Error::NO_PEER.0));
    }

    #[test]
    fn failed_and_missing_statistics_are_explicit() {
        let mut cycles = Cycles::default();
        let mut queue = Mock::default();
        let token = cycles.start(1, "sensor.a", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z").unwrap();
        cycles.schedule(&mut queue);
        cycles.ingest(br#"{"type":"result","id":2,"success":false}"#).unwrap();
        let status = cycles.status(1, token).unwrap();
        assert_eq!(status[0], 3);
        assert!(i32::from_le_bytes(status[1..5].try_into().unwrap()) < 0);
        cycles.clear();
        assert_eq!(cycles.status(1, token), Err(Error::NO_PEER.0));
    }

    #[test]
    fn cancelled_cycle_cannot_consume_a_late_result() {
        let mut cycles = Cycles::default();
        let mut queue = Mock::default();
        let first = cycles.start(1, "sensor.a", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z").unwrap();
        cycles.schedule(&mut queue);
        cycles.release(1, first).unwrap();
        let second = cycles.start(1, "sensor.b", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z").unwrap();
        assert_ne!(first, second);
        cycles.schedule(&mut queue);
        cycles.ingest(br#"{"type":"result","id":2,"success":false}"#).unwrap();
        assert_eq!(cycles.status(1, second).unwrap()[0], 1);
        cycles.ingest(br#"{"type":"result","id":3,"success":true,"result":{"energy_sources":[]}}"#).unwrap();
        cycles.schedule(&mut queue);
        assert_eq!(cycles.status(1, second).unwrap()[0], 3);
    }

    #[test]
    fn aggregate_does_not_publish_partial_results() {
        let mut cycles = Cycles::default();
        let mut queue = Mock::default();
        let token = cycles.start(1, "consumption_total", "2024-01-01T00:00:00Z", "2024-01-02T00:00:00Z").unwrap();
        cycles.schedule(&mut queue);
        cycles.ingest(br#"{"type":"result","id":2,"success":true,"result":{"energy_sources":[{"type":"solar","stat_energy_from":"sensor.a"},{"type":"solar","stat_energy_from":"sensor.b"}]}}"#).unwrap();
        cycles.schedule(&mut queue);
        cycles
            .ingest(br#"{"type":"result","id":3,"success":true,"result":{"sensor.a":[{"start":1,"change":1}]}}"#)
            .unwrap();
        cycles.schedule(&mut queue);
        cycles.ingest(br#"{"type":"result","id":4,"success":false}"#).unwrap();
        cycles.schedule(&mut queue);
        assert_eq!(cycles.status(1, token).unwrap()[0], 3);
    }
}
