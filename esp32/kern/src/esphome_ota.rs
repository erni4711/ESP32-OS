//! ESPHome-compatible application uploads with SHA-256 password authentication.

use md5::{Digest, Md5};
use sha2::Sha256;
use std::io::{self, Read, Write};
use subtle::ConstantTimeEq;

const MAGIC: [u8; 5] = [0x6c, 0x26, 0xf7, 0x5c, 0x45];
const BLOCK_SIZE: usize = 8192;

pub trait UpdateSink {
    fn begin(&mut self, size: usize) -> Result<(), ()>;
    fn write(&mut self, bytes: &[u8]) -> Result<(), ()>;
    fn finish(&mut self) -> Result<(), ()>;
    fn abort(&mut self);
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    InvalidMagic,
    Authentication,
    UnsupportedClient,
    Prepare,
    Write,
    Checksum,
    Finish,
    CommittedResponseLost(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn hex(bytes: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut result = Vec::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        result.push(DIGITS[usize::from(byte >> 4)]);
        result.push(DIGITS[usize::from(byte & 15)]);
    }
    result
}

fn reject<S: Write>(stream: &mut S, code: u8, error: Error) -> Result<(), Error> {
    stream.write_all(&[code])?;
    Err(error)
}

/// Receive exactly one upload. The caller must enforce connection timeouts and
/// supply a fresh cryptographically random nonce for every connection.
pub fn receive<S: Read + Write>(
    stream: &mut S,
    password: &str,
    nonce: [u8; 32],
    sink: &mut impl UpdateSink,
) -> Result<(), Error> {
    let mut magic = [0; 5];
    stream.read_exact(&mut magic)?;
    if magic != MAGIC {
        return reject(stream, 0x80, Error::InvalidMagic);
    }
    stream.write_all(&[0x00, 0x02])?;
    let mut features = [0; 1];
    stream.read_exact(&mut features)?;
    if features[0] & 0x02 == 0 || password.is_empty() {
        return reject(stream, 0x82, Error::UnsupportedClient);
    }
    // Advertise the standard protocol without compression or partition access.
    stream.write_all(&[0x40, 0x02])?;
    let nonce = hex(&nonce);
    stream.write_all(&nonce)?;
    let mut client_nonce = [0; 64];
    let mut response = [0; 64];
    stream.read_exact(&mut client_nonce)?;
    stream.read_exact(&mut response)?;
    let mut hasher = Sha256::new();
    hasher.update(password.as_bytes());
    hasher.update(&nonce);
    hasher.update(client_nonce);
    let expected = hex(&hasher.finalize());
    if !bool::from(response.as_slice().ct_eq(expected.as_slice())) {
        return reject(stream, 0x82, Error::Authentication);
    }
    stream.write_all(&[0x41])?;
    let mut size = [0; 4];
    stream.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if sink.begin(size).is_err() {
        return reject(stream, 0x81, Error::Prepare);
    }
    let result = transfer(stream, size, sink);
    if result.is_err() && !matches!(result, Err(Error::CommittedResponseLost(_))) {
        sink.abort();
    }
    result
}

fn transfer<S: Read + Write>(stream: &mut S, size: usize, sink: &mut impl UpdateSink) -> Result<(), Error> {
    stream.write_all(&[0x42])?;
    let mut expected = [0; 32];
    stream.read_exact(&mut expected)?;
    if !expected.iter().all(u8::is_ascii_hexdigit) {
        return reject(stream, 0x8b, Error::Checksum);
    }
    stream.write_all(&[0x43])?;
    let mut digest = Md5::new();
    let mut buffer = vec![0; BLOCK_SIZE];
    let mut remaining = size;
    while remaining > 0 {
        let length = remaining.min(buffer.len());
        stream.read_exact(&mut buffer[..length])?;
        if sink.write(&buffer[..length]).is_err() {
            return reject(stream, 0x83, Error::Write);
        }
        digest.update(&buffer[..length]);
        remaining -= length;
        stream.write_all(&[0x47])?;
    }
    if !bool::from(expected.as_slice().ct_eq(hex(&digest.finalize()).as_slice())) {
        return reject(stream, 0x8b, Error::Checksum);
    }
    stream.write_all(&[0x44])?;
    if sink.finish().is_err() {
        return reject(stream, 0x84, Error::Finish);
    }
    stream.write_all(&[0x45]).map_err(Error::CommittedResponseLost)
}
