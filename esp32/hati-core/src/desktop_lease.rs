//! Experimental single-Desktop ownership for the future HA session.

use crate::document_client::Transport;
use crate::document_wire::{self, MAX_FRAME, VERSION};

pub const ACQUIRE: u8 = 40;
pub const RELEASE: u8 = 41;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseError {
    Invalid,
    Busy,
    NotOwner,
}

#[derive(Default)]
pub struct Lease {
    owner: Option<u32>,
}

impl Lease {
    pub fn owner(&self) -> Option<u32> { self.owner }

    /// Returns true only when this call acquired a previously vacant lease.
    pub fn acquire(&mut self, peer: u32) -> Result<bool, LeaseError> {
        if peer == 0 { return Err(LeaseError::Invalid); }
        match self.owner {
            None => { self.owner = Some(peer); Ok(true) }
            Some(owner) if owner == peer => Ok(false),
            Some(_) => Err(LeaseError::Busy),
        }
    }

    /// Releasing an already vacant lease is idempotent.
    pub fn release(&mut self, peer: u32) -> Result<(), LeaseError> {
        if peer == 0 { return Err(LeaseError::Invalid); }
        match self.owner {
            None => Ok(()),
            Some(owner) if owner == peer => { self.owner = None; Ok(()) }
            Some(_) => Err(LeaseError::NotOwner),
        }
    }

    pub fn peer_exit(&mut self, peer: u32) {
        if self.owner == Some(peer) { self.owner = None; }
    }
}

#[derive(Debug)]
pub enum ClientError<E> {
    Transport(E),
    Remote(i32),
    Protocol,
}

/// Coordinates session ownership only; success does not imply HA is connected.
pub struct Client<T> {
    transport: T,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self { Self { transport } }
    pub fn into_transport(self) -> T { self.transport }
    pub fn acquire(&mut self) -> Result<(), ClientError<T::Error>> { self.exchange(ACQUIRE) }
    pub fn release(&mut self) -> Result<(), ClientError<T::Error>> { self.exchange(RELEASE) }

    fn exchange(&mut self, op: u8) -> Result<(), ClientError<T::Error>> {
        let mut output = [0; MAX_FRAME];
        let size = self.transport.exchange(&[VERSION, op], &mut output).map_err(ClientError::Transport)?;
        let frame = output.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(frame, op).ok_or(ClientError::Protocol)?;
        match (status, body.is_empty()) {
            (0, true) => Ok(()),
            (status, true) if status < 0 => Err(ClientError::Remote(status)),
            _ => Err(ClientError::Protocol),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Reply {
        status: i32,
        body: &'static [u8],
        op: u8,
    }

    impl Transport for Reply {
        type Error = ();

        fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, ()> {
            assert_eq!(request, &[VERSION, self.op]);
            Ok(document_wire::encode_response(output, self.op, self.status, self.body).unwrap())
        }
    }

    #[test]
    fn ownership_survives_reacquire_and_releases_only_for_the_owner() {
        let mut lease = Lease::default();
        assert_eq!(lease.acquire(0), Err(LeaseError::Invalid));
        assert_eq!(lease.acquire(5), Ok(true));
        assert_eq!(lease.acquire(5), Ok(false));
        assert_eq!(lease.acquire(6), Err(LeaseError::Busy));
        assert_eq!(lease.release(6), Err(LeaseError::NotOwner));
        lease.peer_exit(6);
        assert_eq!(lease.owner(), Some(5));
        lease.peer_exit(5);
        assert_eq!(lease.owner(), None);
        assert_eq!(lease.release(5), Ok(()));
        assert_eq!(lease.acquire(6), Ok(true));
        assert_eq!(lease.release(6), Ok(()));
    }

    #[test]
    fn client_distinguishes_ownership_errors_from_invalid_replies() {
        let mut client = Client::new(Reply { status: 0, body: &[], op: ACQUIRE });
        assert!(client.acquire().is_ok());
        let mut client = Client::new(Reply { status: -35, body: &[], op: ACQUIRE });
        assert!(matches!(client.acquire(), Err(ClientError::Remote(-35))));
        let mut client = Client::new(Reply { status: 0, body: &[1], op: RELEASE });
        assert!(matches!(client.release(), Err(ClientError::Protocol)));
    }
}
