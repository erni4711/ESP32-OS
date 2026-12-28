//! PIN verification owned by HATiServices; replies never contain the PIN.

use core::time::Duration;
use crate::admin::{self, Access, Auth};
use crate::document_client::Transport;
use crate::document_wire::{self, MAX_FRAME, RESPONSE_HEADER, VERSION};

pub const VERIFY: u8 = 34;
pub const PIN_REQUIRED: u8 = 35;
pub const FINGERPRINT: u8 = 36;
pub const MAX_AUTHORIZATION: usize = 1024;
pub const FINGERPRINT_BYTES: usize = 64;
pub const MAX_STORED_PIN: usize = 128;
const REQUEST_HEADER: usize = 5;

pub trait Store {
    type Error;
    fn read_pin(&self, output: &mut [u8]) -> Result<Option<usize>, Self::Error>;
    fn read_fingerprint(&self, output: &mut [u8]) -> Result<Option<usize>, Self::Error>;
}

#[derive(Debug)]
pub enum ServiceError<E> {
    Malformed,
    InvalidStored,
    Storage(E),
    OutputTooSmall,
}

pub struct Service {
    auth: Auth<Duration>,
}

impl Default for Service {
    fn default() -> Self { Self { auth: Auth::default() } }
}

impl Service {
    pub fn dispatch<S: Store>(
        &mut self, store: &S, input: &[u8], now_ns: u64, output: &mut [u8],
    ) -> Result<usize, ServiceError<S::Error>> {
        if input.len() < 2 || input.len() > MAX_FRAME || input[0] != VERSION {
            return Err(ServiceError::Malformed);
        }
        let op = input[1];
        if op == FINGERPRINT {
            if input.len() != 2 { return Err(ServiceError::Malformed); }
            if output.len() < RESPONSE_HEADER + FINGERPRINT_BYTES { return Err(ServiceError::OutputTooSmall); }
            let mut fingerprint = [0; FINGERPRINT_BYTES];
            let length = store.read_fingerprint(&mut fingerprint).map_err(ServiceError::Storage)?
                .ok_or(ServiceError::InvalidStored)?;
            if length != FINGERPRINT_BYTES || !fingerprint.iter().all(u8::is_ascii_hexdigit) {
                return Err(ServiceError::InvalidStored);
            }
            return document_wire::encode_response(output, op, 0, &fingerprint).ok_or(ServiceError::OutputTooSmall);
        }
        let authorization = match op {
            PIN_REQUIRED if input.len() == 2 => None,
            VERIFY if input.len() >= REQUEST_HEADER => {
                let length = u16::from_le_bytes([input[3], input[4]]) as usize;
                if length > MAX_AUTHORIZATION || input.len() != REQUEST_HEADER + length {
                    return Err(ServiceError::Malformed);
                }
                match input[2] {
                    0 if length == 0 => None,
                    1 => Some(core::str::from_utf8(&input[REQUEST_HEADER..]).map_err(|_| ServiceError::Malformed)?),
                    _ => return Err(ServiceError::Malformed),
                }
            }
            _ => return Err(ServiceError::Malformed),
        };
        if output.len() < RESPONSE_HEADER + 1 { return Err(ServiceError::OutputTooSmall); }
        let mut stored = [0; MAX_STORED_PIN];
        let pin = match store.read_pin(&mut stored).map_err(ServiceError::Storage)? {
            None => None,
            Some(size) => {
                let bytes = stored.get(..size).ok_or(ServiceError::InvalidStored)?;
                if bytes == b"off" {
                    None
                } else {
                    let text = core::str::from_utf8(bytes).map_err(|_| ServiceError::InvalidStored)?;
                    Some(admin::stored_pin(text).ok_or(ServiceError::InvalidStored)?)
                }
            }
        };
        let value = match op {
            PIN_REQUIRED => u8::from(pin.is_some()),
            VERIFY => match self.auth.check_stored(pin, authorization, Duration::from_nanos(now_ns)) {
                Access::Allowed => 0,
                Access::Unauthorized => 1,
                Access::Locked => 2,
            },
            _ => return Err(ServiceError::Malformed),
        };
        document_wire::encode_response(output, op, 0, &[value]).ok_or(ServiceError::OutputTooSmall)
    }
}

#[derive(Debug)]
pub enum ClientError<E> {
    Invalid,
    Transport(E),
    Remote(i32),
    Protocol,
}

pub struct Client<T> {
    transport: T,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T) -> Self { Self { transport } }
    pub fn into_transport(self) -> T { self.transport }

    fn exchange(&mut self, frame: &[u8]) -> Result<u8, ClientError<T::Error>> {
        let mut output = [0; MAX_FRAME];
        let size = self.transport.exchange(frame, &mut output).map_err(ClientError::Transport)?;
        let response = output.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(response, frame[1]).ok_or(ClientError::Protocol)?;
        if status < 0 { return Err(ClientError::Remote(status)); }
        if status != 0 || body.len() != 1 { return Err(ClientError::Protocol); }
        Ok(body[0])
    }

    pub fn pin_required(&mut self) -> Result<bool, ClientError<T::Error>> {
        match self.exchange(&[VERSION, PIN_REQUIRED])? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn fingerprint(&mut self) -> Result<[u8; FINGERPRINT_BYTES], ClientError<T::Error>> {
        let frame = [VERSION, FINGERPRINT];
        let mut output = [0; MAX_FRAME];
        let size = self.transport.exchange(&frame, &mut output).map_err(ClientError::Transport)?;
        let bytes = output.get(..size).ok_or(ClientError::Protocol)?;
        let (status, body) = document_wire::decode_response(bytes, FINGERPRINT).ok_or(ClientError::Protocol)?;
        if status < 0 { return Err(ClientError::Remote(status)); }
        if status != 0 || body.len() != FINGERPRINT_BYTES || !body.iter().all(u8::is_ascii_hexdigit) {
            return Err(ClientError::Protocol);
        }
        let mut fingerprint = [0; FINGERPRINT_BYTES];
        fingerprint.copy_from_slice(body);
        Ok(fingerprint)
    }

    pub fn verify(&mut self, authorization: Option<&str>) -> Result<Access, ClientError<T::Error>> {
        let bytes = authorization.unwrap_or("").as_bytes();
        if bytes.len() > MAX_AUTHORIZATION { return Err(ClientError::Invalid); }
        let mut frame = [0; REQUEST_HEADER + MAX_AUTHORIZATION];
        frame[0] = VERSION;
        frame[1] = VERIFY;
        frame[2] = u8::from(authorization.is_some());
        frame[3..5].copy_from_slice(&(bytes.len() as u16).to_le_bytes());
        frame[REQUEST_HEADER..REQUEST_HEADER + bytes.len()].copy_from_slice(bytes);
        match self.exchange(&frame[..REQUEST_HEADER + bytes.len()])? {
            0 => Ok(Access::Allowed),
            1 => Ok(Access::Unauthorized),
            2 => Ok(Access::Locked),
            _ => Err(ClientError::Protocol),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::{Cell, RefCell};
    use alloc::vec::Vec;

    struct Loopback {
        pin: RefCell<Option<Vec<u8>>>,
        fail: Cell<bool>,
        now: Cell<u64>,
        service: RefCell<Service>,
    }

    impl Store for Loopback {
        type Error = i32;
        fn read_pin(&self, output: &mut [u8]) -> Result<Option<usize>, i32> {
            if self.fail.get() { return Err(-9); }
            let pin = self.pin.borrow();
            let Some(pin) = pin.as_ref() else { return Ok(None) };
            if pin.len() > output.len() { return Err(-37); }
            output[..pin.len()].copy_from_slice(pin);
            Ok(Some(pin.len()))
        }
        fn read_fingerprint(&self, output: &mut [u8]) -> Result<Option<usize>, i32> {
            if self.fail.get() { return Err(-9); }
            output.fill(b'a');
            Ok(Some(FINGERPRINT_BYTES))
        }
    }

    impl Transport for &Loopback {
        type Error = i32;
        fn exchange(&mut self, input: &[u8], output: &mut [u8]) -> Result<usize, i32> {
            match self.service.borrow_mut().dispatch(*self, input, self.now.get(), output) {
                Ok(size) => Ok(size),
                Err(ServiceError::Storage(code)) =>
                    Ok(document_wire::encode_response(output, input[1], code, &[]).unwrap()),
                Err(ServiceError::InvalidStored) =>
                    Ok(document_wire::encode_response(output, input[1], -9, &[]).unwrap()),
                Err(_) => Err(-33),
            }
        }
    }

    #[test]
    fn pin_verification_locks_out_resets_and_fails_closed() {
        let store = Loopback {
            pin: RefCell::new(Some(Vec::from(&b"0123"[..]))), fail: Cell::new(false),
            now: Cell::new(0), service: RefCell::new(Service::default()),
        };
        let mut client = Client::new(&store);
        assert_eq!(client.fingerprint().unwrap(), [b'a'; FINGERPRINT_BYTES]);
        assert!(client.pin_required().unwrap());
        assert_eq!(client.verify(Some("Bearer 0123")).unwrap(), Access::Allowed);
        for _ in 0..5 { assert_eq!(client.verify(None).unwrap(), Access::Unauthorized); }
        assert_eq!(client.verify(Some("Bearer 0123")).unwrap(), Access::Locked);
        *store.pin.borrow_mut() = Some(Vec::from(&b"4567"[..]));
        assert_eq!(client.verify(Some("Bearer 4567")).unwrap(), Access::Allowed);
        for _ in 0..5 { assert_eq!(client.verify(None).unwrap(), Access::Unauthorized); }
        assert_eq!(client.verify(Some("Bearer 4567")).unwrap(), Access::Locked);
        store.now.set(60_000_000_000);
        assert_eq!(client.verify(Some("Bearer 4567")).unwrap(), Access::Allowed);
        *store.pin.borrow_mut() = Some(Vec::from(&b"off"[..]));
        assert!(!client.pin_required().unwrap());
        assert_eq!(client.verify(None).unwrap(), Access::Allowed);
        *store.pin.borrow_mut() = Some(Vec::from(&b"invalid"[..]));
        assert!(matches!(client.verify(None), Err(ClientError::Remote(-9))));
        store.fail.set(true);
        assert!(matches!(client.pin_required(), Err(ClientError::Remote(-9))));
    }

    #[test]
    fn malformed_requests_do_not_change_lockout_or_leak_pin() {
        let store = Loopback {
            pin: RefCell::new(Some(Vec::from(&b"1234"[..]))), fail: Cell::new(false),
            now: Cell::new(0), service: RefCell::new(Service::default()),
        };
        let mut output = [0; MAX_FRAME];
        assert!(matches!(store.service.borrow_mut().dispatch(&store, &[VERSION, VERIFY, 0, 1, 0, b'x'], 0, &mut output),
            Err(ServiceError::Malformed)));
        assert!(matches!(store.service.borrow_mut().dispatch(&store, &[VERSION, VERIFY, 0, 0, 0], 0, &mut [0; 2]),
            Err(ServiceError::OutputTooSmall)));
        let mut client = Client::new(&store);
        assert_eq!(client.verify(Some("Bearer 1234")).unwrap(), Access::Allowed);
        let size = store.service.borrow_mut().dispatch(&store, &[VERSION, PIN_REQUIRED], 0, &mut output).unwrap();
        assert!(!output[..size].windows(4).any(|window| window == b"1234"));
    }

    #[test]
    fn verifier_storage_authenticates_without_plaintext_pin() {
        let encoded = admin::pin_verifier("1234", [0x33; 16], admin::PIN_VERIFIER_ROUNDS).unwrap();
        let store = Loopback {
            pin: RefCell::new(Some(encoded.into_bytes())), fail: Cell::new(false),
            now: Cell::new(0), service: RefCell::new(Service::default()),
        };
        let mut client = Client::new(&store);
        assert!(client.pin_required().unwrap());
        assert_eq!(client.verify(Some("Bearer 1234")).unwrap(), Access::Allowed);
        assert_eq!(client.verify(Some("Bearer 1235")).unwrap(), Access::Unauthorized);
        let stored = store.pin.borrow();
        assert!(!stored.as_ref().unwrap().windows(4).any(|window| window == b"1234"));
    }
}
