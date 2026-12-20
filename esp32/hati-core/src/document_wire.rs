//! Versioned byte frames for bounded HATi document transfers.

use crate::document_service::{Document, MAX_CHUNK_BYTES};

pub const VERSION: u8 = 1;
pub const MAX_FRAME: usize = 2048;
pub const RESPONSE_HEADER: usize = 6;
pub const NOT_FOUND: i32 = -5;

#[derive(Debug, PartialEq, Eq)]
pub enum Request<'a> {
    BeginRead(Document),
    BeginWrite(Document, u32),
    Read { token: u32, offset: u32, capacity: u16 },
    Write { token: u32, offset: u32, data: &'a [u8] },
    Commit(u32),
    FinishRead(u32),
    Cancel(u32),
}

/// Encode one request, rejecting invalid documents and frames before sending.
pub fn encode(request: &Request<'_>, output: &mut [u8]) -> Option<usize> {
    let (op, length) = match request {
        Request::BeginRead(_) => (1, 4),
        Request::BeginWrite(_, _) => (2, 8),
        Request::Read { capacity, .. } if usize::from(*capacity) <= MAX_CHUNK_BYTES => (3, 12),
        Request::Write { data, .. } if !data.is_empty() && data.len() <= MAX_CHUNK_BYTES => (4, 10 + data.len()),
        Request::Commit(_) => (5, 6),
        Request::FinishRead(_) => (6, 6),
        Request::Cancel(_) => (7, 6),
        _ => return None,
    };
    let output = output.get_mut(..length)?;
    output[0] = VERSION;
    output[1] = op;
    match request {
        Request::BeginRead(document) | Request::BeginWrite(document, _) => {
            let (kind, id) = match document {
                Document::Grid(id @ 0..=9) => (0, *id),
                Document::Folders => (1, 0),
                _ => return None,
            };
            output[2] = kind;
            output[3] = id;
            if let Request::BeginWrite(_, length) = request {
                output[4..8].copy_from_slice(&length.to_le_bytes());
            }
        }
        Request::Read { token, offset, capacity } => {
            output[2..6].copy_from_slice(&token.to_le_bytes());
            output[6..10].copy_from_slice(&offset.to_le_bytes());
            output[10..12].copy_from_slice(&capacity.to_le_bytes());
        }
        Request::Write { token, offset, data } => {
            output[2..6].copy_from_slice(&token.to_le_bytes());
            output[6..10].copy_from_slice(&offset.to_le_bytes());
            output[10..].copy_from_slice(data);
        }
        Request::Commit(token) | Request::FinishRead(token) | Request::Cancel(token) => {
            output[2..6].copy_from_slice(&token.to_le_bytes());
        }
    }
    Some(length)
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?))
}

fn document(kind: u8, id: u8) -> Option<Document> {
    match (kind, id) {
        (0, id @ 0..=9) => Some(Document::Grid(id)),
        (1, 0) => Some(Document::Folders),
        _ => None,
    }
}

/// Returns the operation and decoded request; no unknown trailing bytes are accepted.
pub fn decode(frame: &[u8]) -> Option<(u8, Request<'_>)> {
    if frame.len() < 2 || frame.len() > MAX_FRAME || frame[0] != VERSION { return None; }
    let op = frame[1];
    let request = match op {
        1 if frame.len() == 4 => Request::BeginRead(document(frame[2], frame[3])?),
        2 if frame.len() == 8 => Request::BeginWrite(document(frame[2], frame[3])?, u32_at(frame, 4)?),
        3 if frame.len() == 12 => {
            let capacity = u16::from_le_bytes(frame[10..12].try_into().ok()?);
            if capacity as usize > MAX_CHUNK_BYTES { return None; }
            Request::Read { token: u32_at(frame, 2)?, offset: u32_at(frame, 6)?, capacity }
        }
        4 if frame.len() > 10 && frame.len() <= 10 + MAX_CHUNK_BYTES =>
            Request::Write { token: u32_at(frame, 2)?, offset: u32_at(frame, 6)?, data: &frame[10..] },
        5 if frame.len() == 6 => Request::Commit(u32_at(frame, 2)?),
        6 if frame.len() == 6 => Request::FinishRead(u32_at(frame, 2)?),
        7 if frame.len() == 6 => Request::Cancel(u32_at(frame, 2)?),
        _ => return None,
    };
    Some((op, request))
}

pub fn encode_response(output: &mut [u8], op: u8, status: i32, body: &[u8]) -> Option<usize> {
    if body.len() > MAX_FRAME - RESPONSE_HEADER || output.len() < RESPONSE_HEADER + body.len() { return None; }
    output[0] = VERSION;
    output[1] = op;
    output[2..6].copy_from_slice(&status.to_le_bytes());
    output[6..6 + body.len()].copy_from_slice(body);
    Some(RESPONSE_HEADER + body.len())
}

pub fn decode_response(frame: &[u8], expected_op: u8) -> Option<(i32, &[u8])> {
    if frame.len() < RESPONSE_HEADER || frame.len() > MAX_FRAME || frame[0] != VERSION || frame[1] != expected_op {
        return None;
    }
    Some((i32::from_le_bytes(frame[2..6].try_into().ok()?), &frame[6..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn frames_enforce_version_lengths_and_document_ids() {
        assert_eq!(decode(&[1, 1, 0, 9]), Some((1, Request::BeginRead(Document::Grid(9)))));
        assert!(decode(&[2, 1, 0, 9]).is_none());
        assert!(decode(&[1, 1, 0, 10]).is_none());
        assert!(decode(&[1, 1, 1, 1]).is_none());
        assert!(decode(&[1, 1, 1, 0, 0]).is_none());
        assert!(decode(&[1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff]).is_none());
        assert!(decode(&vec![0; MAX_FRAME + 1]).is_none());
        let mut reply = [0; MAX_FRAME];
        let length = encode_response(&mut reply, 2, -35, b"busy").unwrap();
        assert_eq!(decode_response(&reply[..length], 2), Some((-35, b"busy".as_slice())));
        assert!(decode_response(&reply[..length], 1).is_none());
    }

    #[test]
    fn requests_round_trip_and_reject_invalid_values() {
        let requests = [
            Request::BeginRead(Document::Grid(9)),
            Request::BeginWrite(Document::Folders, 2000),
            Request::Read { token: 7, offset: 19, capacity: 123 },
            Request::Write { token: 7, offset: 19, data: b"chunk" },
            Request::Commit(7),
            Request::FinishRead(7),
            Request::Cancel(7),
        ];
        let mut frame = [0; MAX_FRAME];
        for request in &requests {
            let len = encode(request, &mut frame).unwrap();
            assert_eq!(decode(&frame[..len]).unwrap().1, *request);
            assert!(encode(request, &mut frame[..len - 1]).is_none());
        }
        assert!(encode(&Request::BeginRead(Document::Grid(10)), &mut frame).is_none());
        assert!(encode(&Request::Write { token: 1, offset: 0, data: &[] }, &mut frame).is_none());
    }
}
