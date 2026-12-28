//! Authentication and online guessing limits for the HATi admin API.

use core::ops::Add;
use core::time::Duration;
use alloc::format;
use sha2::{Digest, Sha256};

const MAX_FAILURES: u8 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);
pub const PIN_VERIFIER_ROUNDS: u32 = 10_000;
pub const PIN_VERIFIER_LENGTH: usize = 106;

#[derive(Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    Unauthorized,
    Locked,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RequestAccess {
    Allowed,
    Unauthorized,
    Locked,
    MissingAdminHeader,
}

pub fn valid_request(method: &str, header: Option<&str>) -> bool {
    method != "PUT" || header == Some("1")
}

pub fn pin_code(pin: &str) -> Option<u32> {
    if !(4..=8).contains(&pin.len()) || !pin.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(((pin.len() as u32) << 27) | pin.parse::<u32>().ok()?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredPin {
    Legacy(u32),
    Verifier { rounds: u32, salt: [u8; 16], hash: [u8; 32] },
}

impl StoredPin {
    pub fn verify(&self, pin: &str) -> bool {
        match *self {
            Self::Legacy(expected) => pin_code(pin) == Some(expected),
            Self::Verifier { rounds, salt, hash } =>
                constant_time_eq(&pbkdf2_sha256(pin.as_bytes(), &salt, rounds), &hash),
        }
    }

    pub fn marker(&self) -> [u8; 32] {
        match *self {
            Self::Legacy(code) => {
                let mut input = [0u8; 10];
                input[..4].copy_from_slice(&code.to_be_bytes());
                Sha256::digest(input).into()
            }
            Self::Verifier { hash, .. } => hash,
        }
    }
}

pub fn stored_pin(value: &str) -> Option<StoredPin> {
    if value == "off" { return None; }
    if let Some(code) = pin_code(value) { return Some(StoredPin::Legacy(code)); }
    let mut parts = value.split(':');
    if parts.next()? != "v1" { return None; }
    let rounds = parts.next()?.parse::<u32>().ok()?;
    if !(1_000..=100_000).contains(&rounds) { return None; }
    let mut salt = [0; 16];
    hex_decode(parts.next()?, &mut salt)?;
    let mut hash = [0; 32];
    hex_decode(parts.next()?, &mut hash)?;
    if parts.next().is_some() { return None; }
    Some(StoredPin::Verifier { rounds, salt, hash })
}

pub fn pin_verifier(pin: &str, salt: [u8; 16], rounds: u32) -> Option<alloc::string::String> {
    pin_code(pin)?;
    if !(1_000..=100_000).contains(&rounds) { return None; }
    let hash = pbkdf2_sha256(pin.as_bytes(), &salt, rounds);
    Some(format!("v1:{rounds}:{}:{}", hex_encode(&salt), hex_encode(&hash)))
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() <= block.len() {
        block[..key.len()].copy_from_slice(key);
    } else {
        let digest: [u8; 32] = Sha256::digest(key).into();
        block[..digest.len()].copy_from_slice(&digest);
    }
    let mut inner = Sha256::new();
    let mut outer = Sha256::new();
    for &byte in &block { inner.update(&[byte ^ 0x36]); outer.update(&[byte ^ 0x5c]); }
    inner.update(message);
    let inner_result: [u8; 32] = inner.finalize().into();
    outer.update(inner_result);
    outer.finalize().into()
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut first = [0u8; 20];
    first[..salt.len()].copy_from_slice(salt);
    first[salt.len()..].copy_from_slice(&1u32.to_be_bytes());
    let mut current = hmac_sha256(password, &first);
    let mut result = current;
    for _ in 1..rounds {
        current = hmac_sha256(password, &current);
        for (output, byte) in result.iter_mut().zip(current) { *output ^= byte; }
    }
    result
}

fn hex_decode(input: &str, output: &mut [u8]) -> Option<()> {
    if input.len() != output.len() * 2 { return None; }
    let mut chars = input.bytes();
    for byte in output {
        *byte = nibble(chars.next()?)? << 4 | nibble(chars.next()?)?;
    }
    Some(())
}

fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn hex_encode(bytes: &[u8]) -> alloc::string::String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = alloc::string::String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        output.push(HEX[usize::from(byte >> 4)] as char);
        output.push(HEX[usize::from(byte & 15)] as char);
    }
    output
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() { return false; }
    let mut difference = 0;
    for (&a, &b) in left.iter().zip(right) { difference |= a ^ b; }
    difference == 0
}

pub struct Auth<T> {
    pin: Option<Option<[u8; 32]>>,
    failures: u8,
    locked_until: Option<T>,
}

impl<T> Default for Auth<T> {
    fn default() -> Self {
        Self { pin: None, failures: 0, locked_until: None }
    }
}

impl<T: Copy + Ord + Add<Duration, Output = T>> Auth<T> {
    fn check_result(&mut self, pin: Option<[u8; 32]>, matches: bool, now: T) -> Access {
        if self.pin != Some(pin) {
            self.pin = Some(pin);
            self.failures = 0;
            self.locked_until = None;
        }

        if pin.is_none() { return Access::Allowed; }
        if self.locked_until.is_some_and(|until| now < until) {
            return Access::Locked;
        }
        if self.locked_until.take().is_some() {
            self.failures = 0;
        }
        if matches {
            self.failures = 0;
            return Access::Allowed;
        }
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.locked_until = Some(now + LOCKOUT);
        }
        Access::Unauthorized
    }

    pub fn check(&mut self, pin: Option<u32>, header: Option<&str>, now: T) -> Access {
        let marker = pin.map(|code| Sha256::digest(code.to_be_bytes()).into());
        let candidate = header.and_then(|value| value.strip_prefix("Bearer ")).and_then(pin_code);
        self.check_result(marker, candidate.is_some() && candidate == pin, now)
    }

    pub fn check_stored(&mut self, pin: Option<StoredPin>, header: Option<&str>, now: T) -> Access {
        let marker = pin.map(|secret| secret.marker());
        let candidate = header.and_then(|value| value.strip_prefix("Bearer "));
        let matches = pin.is_some_and(|secret| candidate.is_some_and(|candidate| secret.verify(candidate)));
        self.check_result(marker, matches, now)
    }

    pub fn authorize(
        &mut self, pin: Option<u32>, authorization: Option<&str>, method: &str,
        admin_header: Option<&str>, now: T,
    ) -> RequestAccess {
        match self.check(pin, authorization, now) {
            Access::Unauthorized => RequestAccess::Unauthorized,
            Access::Locked => RequestAccess::Locked,
            Access::Allowed if !valid_request(method, admin_header) => RequestAccess::MissingAdminHeader,
            Access::Allowed => RequestAccess::Allowed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_and_lockout_work_with_no_std_time() {
        let mut auth = Auth::default();
        let now = Duration::from_secs(1);
        let pin = pin_code("0123");
        assert_eq!(auth.check(None, None, now), Access::Allowed);
        assert_eq!(auth.check(pin, Some("Bearer 123"), now), Access::Unauthorized);
        assert_eq!(auth.check(pin, Some("Bearer 0123"), now), Access::Allowed);
        for _ in 0..5 {
            assert_eq!(auth.check(pin, None, now), Access::Unauthorized);
        }
        assert_eq!(auth.check(pin, Some("Bearer 0123"), now), Access::Locked);
        assert_eq!(auth.check(pin, Some("Bearer 0123"), now + LOCKOUT), Access::Allowed);
        assert_eq!(auth.check(None, None, now), Access::Allowed);
        assert!(pin_code("123456789").is_none());
        assert!(pin_code("12a4").is_none());
        assert!(!valid_request("PUT", None));
        assert!(valid_request("PUT", Some("1")));
    }

    #[test]
    fn authorization_precedes_required_write_header() {
        let mut auth = Auth::default();
        let now = Duration::from_secs(1);
        let pin = pin_code("1234");
        assert_eq!(auth.authorize(pin, None, "PUT", None, now), RequestAccess::Unauthorized);
        assert_eq!(auth.authorize(pin, Some("Bearer 1234"), "PUT", None, now), RequestAccess::MissingAdminHeader);
        assert_eq!(auth.authorize(pin, Some("Bearer 1234"), "PUT", Some("1"), now), RequestAccess::Allowed);
        for _ in 0..5 { auth.authorize(pin, None, "GET", None, now); }
        assert_eq!(auth.authorize(pin, Some("Bearer 1234"), "PUT", None, now), RequestAccess::Locked);
    }

    #[test]
    fn pin_verifier_is_salted_and_never_contains_plaintext() {
        let encoded = pin_verifier("0123", [0x5a; 16], PIN_VERIFIER_ROUNDS).unwrap();
        assert_eq!(encoded.len(), PIN_VERIFIER_LENGTH);
        assert!(encoded.starts_with("v1:10000:"));
        assert!(encoded.ends_with("63a630d595b897bbaa845f4667ea3fbaee565216900e06a47d24b9a39a169330"));
        assert!(!encoded.contains("0123"));
        let stored = stored_pin(&encoded).unwrap();
        assert!(stored.verify("0123"));
        assert!(!stored.verify("0124"));
        let other = pin_verifier("0123", [0xa5; 16], PIN_VERIFIER_ROUNDS).unwrap();
        assert_ne!(encoded, other);
        assert_eq!(stored_pin("invalid"), None);
        assert!(stored_pin("v1:1:00:00").is_none());
    }
}
