use alloc::{string::String, vec::Vec};
use esp32os_app::{Error, StreamingAuthenticatedGet, StreamingHttpObservation, StreamingHttpStatus};
use hati_core::{document_wire, ha, ha_events, ha_snapshot};

pub(crate) trait Transfer {
    fn poll(&self) -> Result<StreamingHttpObservation, Error>;
    fn read(&self, output: &mut [u8]) -> Result<usize, Error>;
    fn release(self) -> Result<(), Error>;
}

impl Transfer for StreamingAuthenticatedGet<'_> {
    fn poll(&self) -> Result<StreamingHttpObservation, Error> {
        StreamingAuthenticatedGet::poll(self)
    }
    fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
        StreamingAuthenticatedGet::read(self, output)
    }
    fn release(self) -> Result<(), Error> {
        StreamingAuthenticatedGet::release(self)
    }
}

enum Phase {
    Pending,
    Ready,
    Failed(i32),
}

struct Active<T> {
    id: u32,
    entity: String,
    transfer: Option<T>,
    phase: Phase,
    http_status: Option<u16>,
    bytes: Vec<u8>,
}

pub struct Snapshots<T> {
    next_id: u64,
    active: Option<Active<T>>,
    last_released: Option<u32>,
    epoch: u64,
}

impl<T> Default for Snapshots<T> {
    fn default() -> Self {
        Self { next_id: 1, active: None, last_released: None, epoch: 0 }
    }
}

impl<T: Transfer> Snapshots<T> {
    #[cfg(feature = "experimental-gallery")]
    pub fn transfer_active(&self) -> bool {
        self.active.as_ref().is_some_and(|active| active.transfer.is_some())
    }

    fn dispose(active: &mut Active<T>) -> Result<(), Error> {
        if let Some(transfer) = active.transfer.take() { transfer.release() } else { Ok(()) }
    }

    pub fn invalidate(&mut self, epoch: u64) -> Result<(), Error> {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.last_released = None;
            if let Some(mut active) = self.active.take() {
                Self::dispose(&mut active)?;
            }
        }
        Ok(())
    }

    pub fn tick(&mut self, buffer: &mut [u8; 4096]) -> Result<(), Error> {
        let Some(active) = &mut self.active else { return Ok(()) };
        if !matches!(active.phase, Phase::Pending) {
            return Ok(());
        }
        let result = Self::advance(active, buffer);
        if let Err(error) = result {
            active.bytes.clear();
            active.phase = Phase::Failed(error.0);
            Self::dispose(active)?;
            return Err(error);
        }
        Ok(())
    }

    fn advance(active: &mut Active<T>, buffer: &mut [u8; 4096]) -> Result<(), Error> {
        let transfer = active.transfer.as_ref().ok_or(Error::INVALID)?;
        let observation = transfer.poll()?;
        active.http_status = observation.http_status;
        if observation.http_status.is_some_and(|status| status != 200) {
            return Err(Error::IO);
        }
        match observation.status {
            StreamingHttpStatus::Failed(error) => return Err(error),
            StreamingHttpStatus::Cancelled => return Err(Error::IO),
            StreamingHttpStatus::TimedOut => return Err(Error(-38)),
            _ => {}
        }
        if observation.available != 0 {
            let count = transfer.read(&mut buffer[..(observation.available as usize).min(ha_events::MAX_CHUNK)])?;
            if count == 0 || count > ha::MAX_MESSAGE_BYTES.saturating_sub(active.bytes.len()) {
                return Err(Error::INVALID);
            }
            active.bytes.try_reserve_exact(count).map_err(|_| Error(-30))?;
            active.bytes.extend_from_slice(&buffer[..count]);
            return Ok(());
        }
        if observation.status == StreamingHttpStatus::Complete {
            if observation.http_status != Some(200)
                || ha::validate_initial_state(&active.bytes, &active.entity).is_err()
            {
                return Err(Error::INVALID);
            }
            Self::dispose(active)?;
            active.phase = Phase::Ready;
        }
        Ok(())
    }

    pub fn dispatch(
        &mut self,
        owner: Option<u32>,
        peer: u32,
        epoch: u64,
        request: &[u8],
        output: &mut [u8],
        mut start: impl FnMut(&str) -> Result<T, Error>,
    ) -> Option<usize> {
        if output.len() < document_wire::MAX_FRAME {
            return None;
        }
        let op = *request.get(1)?;
        let mut body = [0; ha_events::MAX_CHUNK + 4];
        let mut body_len = 0;
        let code = if peer == 0 || owner != Some(peer) {
            Error::NO_PEER.0
        } else if request.first() != Some(&document_wire::VERSION) || request.len() > document_wire::MAX_FRAME {
            Error::INVALID.0
        } else {
            match op {
                ha_snapshot::START if request.len() >= 11 => {
                    let requested_epoch = u64::from_le_bytes(request[2..10].try_into().ok()?);
                    let entity = core::str::from_utf8(&request[11..]).ok();
                    if requested_epoch == 0 || requested_epoch != epoch {
                        Error::NO_PEER.0
                    } else if request[10] as usize != request.len() - 11 || !entity.is_some_and(ha::valid_entity_id) {
                        Error::INVALID.0
                    } else if self.active.is_some() {
                        Error::BUSY.0
                    } else if let Ok(id) = u32::try_from(self.next_id) {
                        let entity = entity?;
                        let mut name = String::new();
                        if name.try_reserve_exact(entity.len()).is_err() {
                            -30
                        } else {
                            name.push_str(entity);
                            match start(entity) {
                                Ok(transfer) => {
                                    self.next_id += 1;
                                    self.last_released = None;
                                    self.active = Some(Active {
                                        id,
                                        entity: name,
                                        transfer: Some(transfer),
                                        phase: Phase::Pending,
                                        http_status: None,
                                        bytes: Vec::new(),
                                    });
                                    body[..4].copy_from_slice(&id.to_le_bytes());
                                    body_len = 4;
                                    0
                                }
                                Err(error) => error.0,
                            }
                        }
                    } else {
                        -30
                    }
                }
                ha_snapshot::STATUS if request.len() == 2 => {
                    body[1..9].copy_from_slice(&epoch.to_le_bytes());
                    if let Some(active) = &self.active {
                        body[0] = match active.phase {
                            Phase::Pending => 1,
                            Phase::Ready => 2,
                            Phase::Failed(error) => {
                                body[19..23].copy_from_slice(&error.to_le_bytes());
                                3
                            }
                        };
                        body[9..13].copy_from_slice(&active.id.to_le_bytes());
                        if matches!(active.phase, Phase::Ready) {
                            body[13..17].copy_from_slice(&(active.bytes.len() as u32).to_le_bytes());
                        }
                        body[17..19].copy_from_slice(&active.http_status.unwrap_or(0).to_le_bytes());
                    }
                    body_len = 23;
                    0
                }
                ha_snapshot::READ if request.len() == 12 => {
                    let id = u32::from_le_bytes(request[2..6].try_into().ok()?);
                    let offset = u32::from_le_bytes(request[6..10].try_into().ok()?) as usize;
                    let capacity = u16::from_le_bytes(request[10..12].try_into().ok()?) as usize;
                    match &self.active {
                        _ if id == 0 || !(1..=ha_events::MAX_CHUNK).contains(&capacity) => Error::INVALID.0,
                        Some(active) if active.id != id => Error::NO_PEER.0,
                        Some(active) if matches!(active.phase, Phase::Ready) && offset <= active.bytes.len() => {
                            let count = capacity.min(active.bytes.len() - offset);
                            body[..4].copy_from_slice(&(active.bytes.len() as u32).to_le_bytes());
                            body[4..4 + count].copy_from_slice(&active.bytes[offset..offset + count]);
                            body_len = 4 + count;
                            0
                        }
                        Some(active) if matches!(active.phase, Phase::Ready) => Error::INVALID.0,
                        _ => Error::BUSY.0,
                    }
                }
                ha_snapshot::RELEASE if request.len() == 6 => {
                    let id = u32::from_le_bytes(request[2..6].try_into().ok()?);
                    if id == 0 {
                        Error::INVALID.0
                    } else if self.active.as_ref().is_some_and(|active| active.id == id) {
                        let mut active = self.active.take()?;
                        match Self::dispose(&mut active) {
                            Ok(()) => {
                                self.last_released = Some(id);
                                0
                            }
                            Err(error) => error.0,
                        }
                    } else if self.last_released == Some(id) {
                        0
                    } else {
                        Error::NO_PEER.0
                    }
                }
                _ => Error::INVALID.0,
            }
        };
        document_wire::encode_response(output, op, code, &body[..body_len])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{rc::Rc, vec};
    use core::{cell::RefCell, convert::Infallible};
    use hati_core::document_client::Transport;

    struct State {
        data: Vec<u8>,
        offset: usize,
        failed: bool,
        http_status: u16,
        released: usize,
        buffer: Option<usize>,
    }

    #[derive(Clone)]
    struct Fake(Rc<RefCell<State>>);
    impl Transfer for Fake {
        fn poll(&self) -> Result<StreamingHttpObservation, Error> {
            let state = self.0.borrow();
            Ok(StreamingHttpObservation {
                status: if state.failed {
                    StreamingHttpStatus::Failed(Error::IO)
                } else if state.offset == state.data.len() {
                    StreamingHttpStatus::Complete
                } else {
                    StreamingHttpStatus::Pending
                },
                http_status: Some(state.http_status),
                available: if state.failed { 0 } else { (state.data.len() - state.offset).min(8192) as u32 },
                worker_running: !state.failed && state.offset != state.data.len(),
            })
        }
        fn read(&self, output: &mut [u8]) -> Result<usize, Error> {
            let mut state = self.0.borrow_mut();
            if let Some(buffer) = state.buffer {
                let pointer = output.as_ptr() as usize;
                assert!(pointer >= buffer && pointer + output.len() <= buffer + 4096);
            }
            let count = output.len().min(state.data.len() - state.offset);
            output[..count].copy_from_slice(&state.data[state.offset..state.offset + count]);
            state.offset += count;
            Ok(count)
        }
        fn release(self) -> Result<(), Error> {
            self.0.borrow_mut().released += 1;
            Ok(())
        }
    }

    struct Adapter {
        snapshots: Rc<RefCell<Snapshots<Fake>>>,
        transfer: Fake,
        peer: u32,
        epoch: u64,
    }
    impl Transport for Adapter {
        type Error = Infallible;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            Ok(self
                .snapshots
                .borrow_mut()
                .dispatch(Some(7), self.peer, self.epoch, request, output, |_| Ok(self.transfer.clone()))
                .unwrap())
        }
    }

    fn setup(data: Vec<u8>) -> (Rc<RefCell<Snapshots<Fake>>>, Rc<RefCell<State>>, ha_snapshot::Client<Adapter>) {
        let snapshots = Rc::new(RefCell::new(Snapshots::default()));
        snapshots.borrow_mut().invalidate(1).unwrap();
        let state = Rc::new(RefCell::new(State { data, offset: 0, failed: false, http_status: 200, released: 0, buffer: None }));
        let client = ha_snapshot::Client::new(Adapter {
            snapshots: snapshots.clone(),
            transfer: Fake(state.clone()),
            peer: 7,
            epoch: 1,
        });
        (snapshots, state, client)
    }

    #[test]
    fn snapshots_are_complete_validated_owner_scoped_and_chunked() {
        let mut data = br#"{"entity_id":"sensor.room","state":""#.to_vec();
        data.extend_from_slice(&vec![b'a'; 5000]);
        data.extend_from_slice(br#"","attributes":{}}"#);
        let (snapshots, state, mut client) = setup(data.clone());
        let id = client.start(1, "sensor.room").unwrap();
        assert!(matches!(client.start(1, "sensor.room"), Err(ha_snapshot::ClientError::Remote(-35))));
        assert_eq!(client.status().unwrap().phase, ha_snapshot::Phase::Pending);
        assert!(matches!(client.read(id, 0, &mut [0; 8]), Err(ha_snapshot::ClientError::Remote(-35))));
        let mut other = ha_snapshot::Client::new(Adapter {
            snapshots: snapshots.clone(),
            transfer: Fake(state.clone()),
            peer: 8,
            epoch: 1,
        });
        assert!(matches!(other.status(), Err(ha_snapshot::ClientError::Remote(-36))));
        assert!(matches!(other.release(id), Err(ha_snapshot::ClientError::Remote(-36))));
        let mut transfer_buffer = [0; 4096];
        state.borrow_mut().buffer = Some(transfer_buffer.as_ptr() as usize);
        while client.status().unwrap().phase == ha_snapshot::Phase::Pending {
            snapshots.borrow_mut().tick(&mut transfer_buffer).unwrap();
        }
        let status = client.status().unwrap();
        assert_eq!(
            (status.phase, status.length, status.http_status),
            (ha_snapshot::Phase::Ready, data.len() as u32, Some(200))
        );
        let mut reconstructed = Vec::new();
        let mut chunk = [0; ha_events::MAX_CHUNK];
        while reconstructed.len() < data.len() {
            let (total, count) = client.read(id, reconstructed.len() as u32, &mut chunk).unwrap();
            assert_eq!(total as usize, data.len());
            reconstructed.extend_from_slice(&chunk[..count]);
        }
        assert_eq!(reconstructed, data);
        assert_eq!(client.read(id, 0, &mut chunk).unwrap().1, ha_events::MAX_CHUNK);
        client.release(id).unwrap();
        client.release(id).unwrap();
        assert_eq!(client.status().unwrap().phase, ha_snapshot::Phase::Idle);
        assert_eq!(state.borrow().released, 1);
    }

    #[test]
    fn failed_partial_wrong_identity_and_epoch_change_never_expose_data() {
        let (snapshots, state, mut client) = setup(br#"{"entity_id":"sensor.other","state":"ok"}"#.to_vec());
        let id = client.start(1, "sensor.room").unwrap();
        snapshots.borrow_mut().tick(&mut [0; 4096]).unwrap();
        assert_eq!(snapshots.borrow_mut().tick(&mut [0; 4096]), Err(Error::INVALID));
        assert_eq!(client.status().unwrap().phase, ha_snapshot::Phase::Failed(-33));
        assert!(client.read(id, 0, &mut [0; 8]).is_err());
        client.release(id).unwrap();
        {
            let mut state = state.borrow_mut();
            state.offset = 0;
            state.failed = false;
        }
        let id = client.start(1, "sensor.room").unwrap();
        snapshots.borrow_mut().tick(&mut [0; 4096]).unwrap();
        state.borrow_mut().failed = true;
        assert_eq!(snapshots.borrow_mut().tick(&mut [0; 4096]), Err(Error::IO));
        assert_eq!(client.status().unwrap().phase, ha_snapshot::Phase::Failed(-9));
        assert!(client.read(id, 0, &mut [0; 8]).is_err());
        snapshots.borrow_mut().invalidate(2).unwrap();
        assert_eq!(client.status().unwrap().phase, ha_snapshot::Phase::Idle);
        assert!(matches!(client.release(id), Err(ha_snapshot::ClientError::Remote(-36))));
        assert_eq!(state.borrow().released, 2);
    }

    #[test]
    fn size_limit_http_failure_and_invalidation_are_explicit() {
        let prefix = br#"{"entity_id":"sensor.room","state":""#;
        let suffix = br#"","attributes":{}}"#;
        let mut data = prefix.to_vec();
        data.extend_from_slice(&vec![b'x'; ha::MAX_MESSAGE_BYTES - prefix.len() - suffix.len()]);
        data.extend_from_slice(suffix);
        let (snapshots, state, mut client) = setup(data);
        let id = client.start(1, "sensor.room").unwrap();
        while client.status().unwrap().phase == ha_snapshot::Phase::Pending {
            snapshots.borrow_mut().tick(&mut [0; 4096]).unwrap();
        }
        assert_eq!(client.status().unwrap().length as usize, ha::MAX_MESSAGE_BYTES);
        client.release(id).unwrap();
        {
            let mut state = state.borrow_mut();
            state.data.insert(prefix.len(), b'x');
            state.offset = 0;
        }
        let id = client.start(1, "sensor.room").unwrap();
        let mut failed = false;
        for _ in 0..=(ha::MAX_MESSAGE_BYTES / ha_events::MAX_CHUNK + 2) {
            if snapshots.borrow_mut().tick(&mut [0; 4096]).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
        assert_eq!(client.status().unwrap().phase, ha_snapshot::Phase::Failed(-33));
        assert!(client.read(id, 0, &mut [0; 8]).is_err());
        client.release(id).unwrap();
        {
            let mut state = state.borrow_mut();
            state.offset = 0;
            state.http_status = 401;
        }
        let id = client.start(1, "sensor.room").unwrap();
        assert_eq!(snapshots.borrow_mut().tick(&mut [0; 4096]), Err(Error::IO));
        let status = client.status().unwrap();
        assert_eq!((status.phase, status.http_status), (ha_snapshot::Phase::Failed(-9), Some(401)));
        assert!(client.read(id, 0, &mut [0; 8]).is_err());
        client.release(id).unwrap();
        state.borrow_mut().http_status = 200;
        let id = client.start(1, "sensor.room").unwrap();
        snapshots.borrow_mut().invalidate(2).unwrap();
        assert!(matches!(client.release(id), Err(ha_snapshot::ClientError::Remote(-36))));
        assert_eq!(state.borrow().released, 4);
    }
}
