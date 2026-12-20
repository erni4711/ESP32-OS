//! Authentication and online guessing limits for the HATi admin API.

use core::ops::Add;
use core::time::Duration;

const MAX_FAILURES: u8 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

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

pub struct Auth<T> {
    pin: Option<Option<u32>>,
    failures: u8,
    locked_until: Option<T>,
}

impl<T> Default for Auth<T> {
    fn default() -> Self {
        Self { pin: None, failures: 0, locked_until: None }
    }
}

impl<T: Copy + Ord + Add<Duration, Output = T>> Auth<T> {
    pub fn check(&mut self, pin: Option<u32>, header: Option<&str>, now: T) -> Access {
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
        let candidate = header.and_then(|value| value.strip_prefix("Bearer ")).and_then(pin_code);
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
}
