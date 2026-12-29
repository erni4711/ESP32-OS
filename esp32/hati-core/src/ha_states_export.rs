//! Bounded incremental validation for a complete Home Assistant states array.

use crate::ha_state_stream;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    TooLarge,
    NoMemory,
}

pub struct Validator {
    value: ha_state_stream::ValueSkipper,
    started: bool,
    complete: bool,
}

impl Validator {
    pub fn new() -> Self {
        Self { value: ha_state_stream::ValueSkipper::new(), started: false, complete: false }
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<(), Error> {
        for &byte in data {
            let whitespace = matches!(byte, b' ' | b'\n' | b'\r' | b'\t');
            if !self.started {
                if whitespace { continue; }
                if byte != b'[' { return Err(Error::Invalid); }
                self.started = true;
            }
            if !self.complete {
                self.complete = self.value.before(byte).map_err(|error| match error {
                    ha_state_stream::Error::Invalid => Error::Invalid,
                    ha_state_stream::Error::TooLarge => Error::TooLarge,
                    ha_state_stream::Error::NoMemory => Error::NoMemory,
                })?;
                if !self.complete { continue; }
            }
            if !whitespace { return Err(Error::Invalid); }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), Error> {
        if self.started && (self.complete || self.value.before(b' ').map_err(|error| match error {
            ha_state_stream::Error::Invalid => Error::Invalid,
            ha_state_stream::Error::TooLarge => Error::TooLarge,
            ha_state_stream::Error::NoMemory => Error::NoMemory,
        })?) {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

impl Default for Validator {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_fragmented_arrays_and_rejects_truncated_or_extra_data() {
        for input in [
            &b"[]"[..],
            br#" [{"entity_id":"sensor.test","attributes":{"x":[1,2],"s":"x]y"}}] "#,
        ] {
            let mut validator = Validator::new();
            for chunk in input.chunks(3) { validator.feed(chunk).unwrap(); }
            assert_eq!(validator.finish(), Ok(()));
        }
        for input in [&b""[..], b"{}", b"[", b"[1,]", b"[]x", b"[] {}"] {
            let mut validator = Validator::new();
            let result = validator.feed(input).and_then(|_| validator.finish());
            assert_eq!(result, Err(Error::Invalid));
        }
    }
}
