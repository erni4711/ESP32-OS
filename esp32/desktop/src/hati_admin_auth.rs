//! Authentication and online guessing limits for the HATi admin API.

pub use hati_core::admin::{Access, RequestAccess, valid_request};
pub type Auth = hati_core::admin::Auth<std::time::Instant>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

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
        assert_eq!(auth.check(pin, Some("Bearer 1234"), now + Duration::from_secs(60)), Access::Allowed);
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
