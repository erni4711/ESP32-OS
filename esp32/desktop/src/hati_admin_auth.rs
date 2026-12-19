//! Authentication and online guessing limits for the HATi admin API.

use std::time::{Duration, Instant};

const MAX_FAILURES: u8 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    Unauthorized,
    Locked,
}

pub fn valid_request(method: &str, header: Option<&str>) -> bool {
    method != "PUT" || header == Some("1")
}

#[derive(Default)]
pub struct Auth {
    pin: Option<Option<u32>>,
    failures: u8,
    locked_until: Option<Instant>,
}

impl Auth {
    pub fn check(&mut self, pin: Option<u32>, header: Option<&str>, now: Instant) -> Access {
        if self.pin != Some(pin) {
            self.pin = Some(pin);
            self.failures = 0;
            self.locked_until = None;
        }
        let Some(expected) = pin else { return Access::Allowed };
        if self.locked_until.is_some_and(|until| now < until) {
            return Access::Locked;
        }
        if self.locked_until.take().is_some() {
            self.failures = 0;
        }
        let candidate = header.and_then(|value| value.strip_prefix("Bearer "))
            .and_then(crate::konfig::hati_admin_pin_code);
        if candidate == Some(expected) {
            self.failures = 0;
            return Access::Allowed;
        }
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.locked_until = Some(now + LOCKOUT);
        }
        Access::Unauthorized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_pin_validates_digits_and_leading_zeroes() {
        let mut auth = Auth::default();
        let now = Instant::now();
        let pin = crate::konfig::hati_admin_pin_code("0123").unwrap();
        assert_eq!(auth.check(None, None, now), Access::Allowed);
        assert_eq!(auth.check(Some(pin), None, now), Access::Unauthorized);
        assert_eq!(auth.check(Some(pin), Some("Bearer 123"), now), Access::Unauthorized);
        assert_eq!(auth.check(Some(pin), Some("Bearer 0123"), now), Access::Allowed);
        assert!(crate::konfig::hati_admin_pin_code("123456789").is_none());
        assert!(crate::konfig::hati_admin_pin_code("12a4").is_none());
    }

    #[test]
    fn failures_are_throttled_and_changing_pin_resets_lockout() {
        let mut auth = Auth::default();
        let now = Instant::now();
        let pin = crate::konfig::hati_admin_pin_code("1234");
        for _ in 0..5 {
            assert_eq!(auth.check(pin, Some("Bearer 0000"), now), Access::Unauthorized);
        }
        assert_eq!(auth.check(pin, Some("Bearer 1234"), now), Access::Locked);
        assert_eq!(auth.check(pin, Some("Bearer 1234"), now + LOCKOUT), Access::Allowed);
        for _ in 0..5 {
            assert_eq!(auth.check(pin, None, now), Access::Unauthorized);
        }
        assert_eq!(auth.check(None, None, now), Access::Allowed);
    }

    #[test]
    fn writes_require_the_admin_header_even_without_a_pin() {
        assert!(valid_request("GET", None));
        assert!(!valid_request("PUT", None));
        assert!(!valid_request("PUT", Some("0")));
        assert!(valid_request("PUT", Some("1")));
    }
}
