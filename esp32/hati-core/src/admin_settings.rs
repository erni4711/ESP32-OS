//! Admin settings routes backed by the Services settings client.

use alloc::vec::Vec;
use crate::admin_documents::{self, Response};
use crate::document_client::Transport;
use crate::settings_client::{self, Client, Failure};

#[derive(Debug)]
pub enum Fault<E> {
    Service(settings_client::Error<E>),
    Serialization(serde_json::Error),
}

/// Authenticate and validate the admin request headers before calling.
pub fn request<T: Transport>(
    client: &mut Client<T>, method: &str, path: &str, body: &[u8],
) -> Option<Result<Response, Fault<T::Error>>> {
    if path != "/admin/settings" { return None; }
    Some(handle(client, method, body))
}

pub fn handle<T: Transport>(
    client: &mut Client<T>, method: &str, body: &[u8],
) -> Result<Response, Fault<T::Error>> {
    match method {
        "GET" => match client.home_assistant() {
            Ok(status) => {
                let result = serde_json::to_vec(&serde_json::json!({
                    "home_assistant_url": status.url,
                    "home_assistant_token_configured": status.token_configured,
                }));
                result.map(|body| admin_documents::response(200, body)).map_err(Fault::Serialization)
            }
            Err(error) => Err(Fault::Service(error)),
        },
        "PUT" => match client.update_home_assistant(body) {
            Ok(()) => Ok(admin_documents::response(200, Vec::from(&b"{\"success\":true}"[..]))),
            Err(settings_client::Error { failure: Failure::Invalid(message), .. }) =>
                Ok(admin_documents::error(400, message)),
            Err(settings_client::Error { failure: Failure::TooLarge, .. }) =>
                Ok(admin_documents::error(413, "Home Assistant settings are too large")),
            Err(error) => Err(Fault::Service(error)),
        },
        _ => Ok(admin_documents::error(405, "method not allowed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Unavailable;
    impl Transport for Unavailable {
        type Error = i32;
        fn exchange(&mut self, _: &[u8], _: &mut [u8]) -> Result<usize, i32> { Err(-9) }
    }

    #[test]
    fn settings_routes_do_not_hide_unavailable_services() {
        let mut client = Client::new(Unavailable);
        assert!(matches!(
            request(&mut client, "GET", "/admin/settings", b"").unwrap(),
            Err(Fault::Service(settings_client::Error { failure: Failure::Transport(-9), .. }))
        ));
        let invalid = request(&mut client, "PUT", "/admin/settings", b"invalid").unwrap().unwrap();
        assert_eq!(invalid.status, 400);
        let large = alloc::vec![b' '; crate::settings::MAX_ADMIN_SETTINGS_BYTES + 1];
        let oversized = request(&mut client, "PUT", "/admin/settings", &large).unwrap().unwrap();
        assert_eq!(oversized.status, 413);
        let failed = request(&mut client, "PUT", "/admin/settings", br#"{"clear":true}"#).unwrap();
        assert!(matches!(
            failed,
            Err(Fault::Service(settings_client::Error {
                failure: Failure::Transport(-9), commit_uncertain: true
            }))
        ));
    }
}
