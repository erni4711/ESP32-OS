//! Owner-scoped requests for ordered, filtered HA entity subscriptions.
use crate::{
    document_client::Transport,
    document_wire::{self, MAX_FRAME, VERSION},
    ha,
};

pub const SUBSCRIBE: u8 = 50;
pub const UNSUBSCRIBE: u8 = 51;
pub const SUBSCRIBE_FRESH: u8 = 56;

pub enum Request<'a> {
    Subscribe { epoch: u64, entity: &'a str },
    SubscribeFresh { epoch: u64, entity: &'a str },
    Unsubscribe { epoch: u64, subscription: u64 },
}

pub fn decode(frame: &[u8]) -> Option<Request<'_>> {
    if frame.len() < 10 || frame.len() > MAX_FRAME || frame[0] != VERSION {
        return None;
    }
    let epoch = u64::from_le_bytes(frame[2..10].try_into().ok()?);
    if epoch == 0 {
        return None;
    }
    match frame[1] {
        SUBSCRIBE | SUBSCRIBE_FRESH if frame.len() >= 11 && frame[10] as usize == frame.len() - 11 => {
            let entity = core::str::from_utf8(&frame[11..]).ok()?;
            if !ha::valid_entity_id(entity) { return None; }
            if frame[1] == SUBSCRIBE {
                Some(Request::Subscribe { epoch, entity })
            } else {
                Some(Request::SubscribeFresh { epoch, entity })
            }
        }
        UNSUBSCRIBE if frame.len() == 18 => {
            let subscription = u64::from_le_bytes(frame[10..18].try_into().ok()?);
            (subscription != 0).then_some(Request::Unsubscribe { epoch, subscription })
        }
        _ => None,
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
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }
    pub fn into_transport(self) -> T {
        self.transport
    }

    fn exchange(&mut self, request: &[u8]) -> Result<u64, ClientError<T::Error>> {
        let mut output = [0; MAX_FRAME];
        let size = self.transport.exchange(request, &mut output).map_err(ClientError::Transport)?;
        let frame = output.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(frame, request[1]).ok_or(ClientError::Protocol)?;
        if status < 0 && body.is_empty() {
            return Err(ClientError::Remote(status));
        }
        if status != 0 || body.len() != 8 {
            return Err(ClientError::Protocol);
        }
        let id = u64::from_le_bytes(body.try_into().map_err(|_| ClientError::Protocol)?);
        if id < 2 {
            return Err(ClientError::Protocol);
        }
        Ok(id)
    }

    /// Success means queued, not accepted by Home Assistant.
    pub fn subscribe(&mut self, epoch: u64, entity: &str) -> Result<u64, ClientError<T::Error>> {
        self.subscribe_with_op(epoch, entity, SUBSCRIBE)
    }

    /// Queue a new subscription or fail if one already exists for the entity.
    pub fn subscribe_fresh(&mut self, epoch: u64, entity: &str) -> Result<u64, ClientError<T::Error>> {
        self.subscribe_with_op(epoch, entity, SUBSCRIBE_FRESH)
    }

    fn subscribe_with_op(&mut self, epoch: u64, entity: &str, op: u8) -> Result<u64, ClientError<T::Error>> {
        if epoch == 0 || !ha::valid_entity_id(entity) {
            return Err(ClientError::Protocol);
        }
        let mut request = [0; MAX_FRAME];
        request[..2].copy_from_slice(&[VERSION, op]);
        request[2..10].copy_from_slice(&epoch.to_le_bytes());
        request[10] = entity.len() as u8;
        request[11..11 + entity.len()].copy_from_slice(entity.as_bytes());
        self.exchange(&request[..11 + entity.len()])
    }

    /// Returns the queued HA request ID, not confirmation of unsubscription.
    pub fn unsubscribe(&mut self, epoch: u64, subscription: u64) -> Result<u64, ClientError<T::Error>> {
        if epoch == 0 || subscription < 2 {
            return Err(ClientError::Protocol);
        }
        let mut request = [0; 18];
        request[..2].copy_from_slice(&[VERSION, UNSUBSCRIBE]);
        request[2..10].copy_from_slice(&epoch.to_le_bytes());
        request[10..].copy_from_slice(&subscription.to_le_bytes());
        self.exchange(&request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use core::convert::Infallible;

    struct Mock {
        requests: Vec<Vec<u8>>,
        status: i32,
    }

    impl Transport for Mock {
        type Error = Infallible;
        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Self::Error> {
            self.requests.push(request.into());
            let id = 2u64.to_le_bytes();
            let body = if self.status == 0 { &id[..] } else { &[] };
            Ok(document_wire::encode_response(output, request[1], self.status, body).unwrap())
        }
    }

    #[test]
    fn client_encodes_and_validates_subscription_requests() {
        let mut client = Client::new(Mock { requests: Vec::new(), status: 0 });
        assert_eq!(client.subscribe(7, "light.room").unwrap(), 2);
        assert_eq!(client.unsubscribe(7, 2).unwrap(), 2);
        assert_eq!(client.subscribe_fresh(7, "sensor.temp").unwrap(), 2);
        assert!(matches!(client.subscribe(0, "light.room"), Err(ClientError::Protocol)));
        assert!(matches!(client.subscribe(7, "light/room"), Err(ClientError::Protocol)));
        assert!(matches!(client.unsubscribe(7, 1), Err(ClientError::Protocol)));
        let transport = client.into_transport();
        assert!(matches!(decode(&transport.requests[0]), Some(Request::Subscribe { epoch: 7, entity: "light.room" })));
        assert!(matches!(decode(&transport.requests[1]), Some(Request::Unsubscribe { epoch: 7, subscription: 2 })));
        assert!(matches!(decode(&transport.requests[2]), Some(Request::SubscribeFresh { epoch: 7, entity: "sensor.temp" })));
        let mut malformed = transport.requests[0].clone();
        malformed[10] += 1;
        assert!(decode(&malformed).is_none());
        let mut client = Client::new(Mock { requests: Vec::new(), status: -35 });
        assert!(matches!(client.subscribe(7, "light.room"), Err(ClientError::Remote(-35))));
    }
}
