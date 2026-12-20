//! Decode and dispatch one document IPC request without retaining its bytes.

use crate::document_service::{Error, Service};
use crate::document_wire::{self, RESPONSE_HEADER, Request, VERSION};
use crate::documents::Storage;

#[derive(Debug)]
pub enum Fault<E> {
    Malformed(u8),
    Service { op: u8, error: Error<E> },
    OutputTooSmall,
}

pub fn dispatch<S: Storage>(
    service: &mut Service<S>, peer: u32, now: u64, input: &[u8], output: &mut [u8],
) -> Result<usize, Fault<S::Error>> {
    let op_hint = if input.first() == Some(&VERSION) { input.get(1).copied().unwrap_or(0) } else { 0 };
    let (op, request) = document_wire::decode(input).ok_or(Fault::Malformed(op_hint))?;
    if output.len() < RESPONSE_HEADER + 8 { return Err(Fault::OutputTooSmall); }
    let map_error = |error| Fault::Service { op, error };
    let length = match request {
        Request::BeginRead(document) => {
            let (token, length) = service.begin_read(peer, document, now).map_err(map_error)?;
            output[6..10].copy_from_slice(&token.to_le_bytes());
            output[10..14].copy_from_slice(&(length as u32).to_le_bytes());
            14
        }
        Request::BeginWrite(document, length) => {
            let token = service.begin_write(peer, document, length as usize, now).map_err(map_error)?;
            output[6..10].copy_from_slice(&token.to_le_bytes());
            10
        }
        Request::Read { token, offset, capacity } => {
            if output.len() < RESPONSE_HEADER + 1 + capacity as usize { return Err(Fault::OutputTooSmall); }
            let (count, done) = service.read_chunk(peer, token, offset as usize, &mut output[7..7 + capacity as usize], now)
                .map_err(map_error)?;
            output[6] = u8::from(done);
            7 + count
        }
        Request::Write { token, offset, data } => {
            service.write_chunk(peer, token, offset as usize, data, now).map_err(map_error)?;
            RESPONSE_HEADER
        }
        Request::Commit(token) => {
            service.commit(peer, token, now).map_err(map_error)?;
            RESPONSE_HEADER
        }
        Request::FinishRead(token) => {
            service.finish_read(peer, token, now).map_err(map_error)?;
            RESPONSE_HEADER
        }
        Request::Cancel(token) => {
            service.cancel(peer, token, now).map_err(map_error)?;
            RESPONSE_HEADER
        }
    };
    output[0] = VERSION;
    output[1] = op;
    output[2..6].copy_from_slice(&0i32.to_le_bytes());
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use core::cell::RefCell;

    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<String, Vec<u8>>>);
    impl Storage for Memory {
        type Error = &'static str;
        fn read_bounded(&self, name: &str, _: usize) -> Result<Option<Vec<u8>>, Self::Error> {
            Ok(self.0.borrow().get(name).cloned())
        }
        fn replace(&self, name: &str, data: &[u8]) -> Result<(), Self::Error> {
            self.0.borrow_mut().insert(name.to_string(), data.to_vec());
            Ok(())
        }
    }

    #[test]
    fn wire_dispatches_real_write_and_read() {
        let mut service = Service::new(Memory::default());
        let mut output = [0; 2048];
        let body = br#"[{"type":99}]"#;
        let mut begin = [1, 2, 0, 0, 0, 0, 0, 0];
        begin[4..8].copy_from_slice(&(body.len() as u32).to_le_bytes());
        let len = dispatch(&mut service, 1, 0, &begin, &mut output).unwrap();
        let (status, data) = document_wire::decode_response(&output[..len], 2).unwrap();
        assert_eq!(status, 0);
        let token = u32::from_le_bytes(data.try_into().unwrap());
        let mut write = Vec::from([1, 4]);
        write.extend_from_slice(&token.to_le_bytes());
        write.extend_from_slice(&0u32.to_le_bytes());
        write.extend_from_slice(body);
        dispatch(&mut service, 1, 1, &write, &mut output).unwrap();
        let mut commit = Vec::from([1, 5]);
        commit.extend_from_slice(&token.to_le_bytes());
        dispatch(&mut service, 1, 2, &commit, &mut output).unwrap();
        let len = dispatch(&mut service, 2, 3, &[1, 1, 0, 0], &mut output).unwrap();
        let (_, data) = document_wire::decode_response(&output[..len], 1).unwrap();
        let token = u32::from_le_bytes(data[..4].try_into().unwrap());
        let mut read = Vec::from([1, 3]);
        read.extend_from_slice(&token.to_le_bytes());
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        let len = dispatch(&mut service, 2, 4, &read, &mut output).unwrap();
        let (_, data) = document_wire::decode_response(&output[..len], 3).unwrap();
        assert_eq!(data[0], 1);
        assert_eq!(&data[1..], body);
        assert!(matches!(dispatch(&mut service, 2, 5, &[1, 255], &mut output), Err(Fault::Malformed(255))));
    }
}
