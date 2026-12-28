use alloc::{string::String, vec::Vec};
use esp32os_app::{App, Error};
use hati_core::{
    document_client::Transport,
    gallery::{self, CatalogStatus, MediaClient, MediaClientError},
    ha_events::Connection,
};
use serde_json::{Value, json};

use super::{Body, JSON, Response, error};

const IDLE_NS: u64 = 120_000_000_000;
const MAX_REPLY: usize = 60_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Media,
    Cameras,
    Switches,
    Climates,
    Sensors,
    MediaPlayers,
    OtherEntities,
}

struct Session {
    epoch: u64,
    token: u32,
    catalog: u32,
    expires: u64,
    source: Source,
}

#[derive(Default)]
pub struct Browser {
    session: Option<Session>,
    next_token: u32,
}

trait Directories {
    fn list(&self, path: &str) -> Result<Vec<String>, Error>;
}

impl Directories for App<'_> {
    fn list(&self, path: &str) -> Result<Vec<String>, Error> {
        let folder = self.open_sd_directories(path)?;
        let names = (|| {
            let count = folder.count()?;
            let mut names = Vec::new();
            names.try_reserve_exact(count).map_err(|_| Error(-30))?;
            let mut buffer = [0; 1024];
            for index in 0..count {
                let name = folder.name(index as u32, &mut buffer)?;
                let mut stored = String::new();
                stored.try_reserve_exact(name.len()).map_err(|_| Error(-30))?;
                stored.push_str(name);
                names.push(stored);
            }
            Ok(names)
        })();
        folder.close()?;
        names
    }
}

fn reply(value: Value) -> Response {
    match serde_json::to_vec(&value) {
        Ok(body) if body.len() <= MAX_REPLY => Response { status: 200, content_type: JSON, body: Body::Owned(body) },
        _ => error(503, br#"{"error":"Folder listing is too large"}"#),
    }
}

fn failure<E>(err: MediaClientError<E>) -> Response {
    match err {
        MediaClientError::Remote(code) if code == Error::BUSY.0 =>
            error(409, br#"{"error":"Gallery is busy; close other Gallery sessions and retry"}"#),
        MediaClientError::Remote(code) if code == Error::UNSUPPORTED.0 =>
            error(503, br#"{"error":"Home Assistant browsing and entity discovery require updated Gallery-enabled HATi Services"}"#),
        MediaClientError::Remote(code) if code == Error::NO_PEER.0 =>
            error(409, br#"{"error":"Gallery browsing session expired or disconnected"}"#),
        MediaClientError::Remote(code) => {
            let reason = match code {
                code if code == Error::MEDIA_TOO_LARGE.0 => "Home Assistant response or listing exceeds supported limits",
                code if code == Error::INVALID.0 => "Home Assistant discovery data or request is invalid",
                code if code == Error::TIMEOUT.0 => "Home Assistant discovery timed out",
                -30 => "Not enough memory for Home Assistant discovery",
                _ => "Home Assistant browsing or entity discovery failed",
            };
            Response { status: 503, content_type: JSON, body: Body::Owned(alloc::format!(
                r#"{{"error":"{reason} (Services error {code})","code":{code}}}"#
            ).into_bytes()) }
        }
        MediaClientError::Protocol =>
            error(503, br#"{"error":"Home Assistant discovery returned invalid protocol data"}"#),
        MediaClientError::Transport(_) =>
            error(503, br#"{"error":"Cannot communicate with HATi Services during Home Assistant discovery"}"#),
    }
}

impl Browser {
    pub fn expired(&self, now: u64) -> bool {
        self.session.as_ref().is_some_and(|session| now >= session.expires)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use hati_core::document_wire;

    struct Sd;
    impl Directories for Sd {
        fn list(&self, path: &str) -> Result<Vec<String>, Error> {
            match path {
                "" => Ok(vec![String::from("Photos")]),
                "Photos" => Ok(vec![String::from("Family")]),
                "unsupported" => Err(Error::UNSUPPORTED),
                _ => Err(Error::INVALID),
            }
        }
    }

    #[derive(Default)]
    struct Service {
        acquired: bool,
        depth: u8,
        lose_acquire_reply: bool,
        fail_release: bool,
        camera_mode: bool,
        camera_count: u32,
        camera_title: Option<&'static [u8]>,
        entity_name: Option<&'static [u8]>,
        pending_once: bool,
        connecting_once: bool,
        unsupported_browser: bool,
        catalog_error: i32,
        calls: Vec<u8>,
    }

    impl Transport for Service {
        type Error = i32;
        fn exchange(&mut self, input: &[u8], output: &mut [u8]) -> Result<usize, i32> {
            let op = input[1];
            self.calls.push(op);
            let mut status = 0;
            let mut camera_status = [1, 0, 0, 0, 0];
            camera_status[1..].copy_from_slice(&self.camera_count.to_le_bytes());
            let body: &[u8] = match op {
                gallery::MEDIA_ACQUIRE => {
                    if self.acquired {
                        status = Error::BUSY.0;
                    } else {
                        self.acquired = true;
                    }
                    if self.lose_acquire_reply {
                        return Err(-9);
                    }
                    &[]
                }
                gallery::MEDIA_RELEASE => {
                    if self.fail_release {
                        return Err(-9);
                    }
                    self.acquired = false;
                    &[]
                }
                gallery::MEDIA_STATUS if self.connecting_once => {
                    self.connecting_once = false;
                    &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
                }
                gallery::MEDIA_STATUS => &[2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                gallery::CATALOG_STATUS if self.catalog_error != 0 => {
                    status = self.catalog_error;
                    &[]
                }
                gallery::CATALOG_BROWSE_START if self.unsupported_browser => {
                    status = Error::UNSUPPORTED.0;
                    &[]
                }
                gallery::CATALOG_BROWSE_START => &1u32.to_le_bytes(),
                gallery::CATALOG_CAMERA_START | gallery::CATALOG_SWITCH_START | gallery::CATALOG_CLIMATE_START | gallery::CATALOG_SENSOR_START | gallery::CATALOG_MEDIA_PLAYER_START => {
                    self.camera_mode = true;
                    &1u32.to_le_bytes()
                }
                gallery::CATALOG_STATUS if self.pending_once => {
                    self.pending_once = false;
                    &[0; 5]
                }
                gallery::CATALOG_STATUS if self.camera_mode => &camera_status,
                gallery::CATALOG_STATUS => &[1, 0, 0, 0, 0],
                gallery::CATALOG_IMAGE_TITLE if self.camera_mode => self.camera_title.unwrap_or(b"camera.front"),
                gallery::CATALOG_ENTITY_NAME => self.entity_name.unwrap_or(b"Friendly name"),
                gallery::CATALOG_CHILD if input[18..22] == [0, 0, 0, 0] => b"\x01\x00\x00\x00Photos",
                gallery::CATALOG_CHILD => &[],
                gallery::CATALOG_ENTER => {
                    self.depth += 1;
                    &[]
                }
                gallery::CATALOG_UP => {
                    self.depth -= 1;
                    &[]
                }
                gallery::CATALOG_LOCATION if self.depth == 0 => b"media-source://",
                gallery::CATALOG_LOCATION => b"media-source://provider/photos",
                _ => return Err(-33),
            };
            document_wire::encode_response(output, op, status, body).ok_or(-37)
        }
    }

    fn request(browser: &mut Browser, service: &mut Service, body: &[u8]) -> Response {
        browser.request_with(&Sd, service, 10, body)
    }

    #[test]
    fn sd_browse_validates_paths_and_reports_capability_errors() {
        let mut browser = Browser::default();
        let mut service = Service::default();
        let response = request(&mut browser, &mut service, br#"{"source":"sd","path":"Photos"}"#);
        assert_eq!(response.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(response.body.bytes()).unwrap()["children"][0], "Family");
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"sd","path":"../secret"}"#).status, 400);
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"sd"}"#).status, 400);
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"sd","path":"unsupported"}"#).status, 503);
        assert!(service.calls.is_empty());
    }

    #[test]
    fn switch_discovery_waits_for_connection_is_scoped_and_releases_the_lease() {
        let mut browser = Browser::default();
        let mut service = Service {
            connecting_once: true,
            camera_count: 512,
            camera_title: Some(b"light.kitchen"),
            ..Service::default()
        };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"switches","action":"start"}"#).status, 200);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":1}"#).status,
            409
        );
        let pending = request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1}"#);
        assert_eq!(serde_json::from_slice::<Value>(pending.body.bytes()).unwrap()["pending"], true);
        assert!(service.acquired);
        assert!(!service.calls.contains(&gallery::CATALOG_SWITCH_START));
        let ready = request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1}"#);
        assert_eq!(ready.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(ready.body.bytes()).unwrap()["entities"][0], "light.kitchen");
        assert_eq!(serde_json::from_slice::<Value>(ready.body.bytes()).unwrap()["names"][0], "Friendly name");
        assert_eq!(
            serde_json::from_slice::<Value>(ready.body.bytes()).unwrap()["entities"].as_array().unwrap().len(),
            512
        );
        assert!(service.calls.contains(&gallery::CATALOG_SWITCH_START));
        assert!(!service.acquired);
    }

    #[test]
    fn switch_discovery_accepts_boolean_helpers() {
        let mut browser = Browser::default();
        let mut service = Service {
            camera_count: 1,
            camera_title: Some(b"input_boolean.guest_mode"),
            ..Service::default()
        };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"switches","action":"start"}"#).status, 200);
        let ready = request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1}"#);
        assert_eq!(ready.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(ready.body.bytes()).unwrap()["entities"][0], "input_boolean.guest_mode");
        assert!(!service.acquired);
    }

    #[test]
    fn climate_discovery_validates_domains_limits_and_source_then_releases() {
        for (count, title, status) in [
            (1, &b"climate.office"[..], 200),
            (1, &b"light.office"[..], 503),
            (1, &b"climate.bad name"[..], 503),
            (513, &b"climate.office"[..], 503),
        ] {
            let mut browser = Browser::default();
            let mut service = Service {
                camera_count: count,
                camera_title: Some(title),
                entity_name: Some(b"Office"),
                ..Service::default()
            };
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"climates","action":"start"}"#).status, 200);
            assert_eq!(
                request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1}"#).status,
                409
            );
            let ready = request(&mut browser, &mut service, br#"{"source":"climates","action":"status","token":1}"#);
            assert_eq!(ready.status, status);
            if status == 200 {
                let body: Value = serde_json::from_slice(ready.body.bytes()).unwrap();
                assert_eq!(body["entities"], json!(["climate.office"]));
                assert_eq!(body["names"], json!(["Office"]));
            }
            assert!(service.calls.contains(&gallery::CATALOG_CLIMATE_START));
            assert!(!service.acquired);
        }
    }

    #[test]
    fn media_player_discovery_validates_domains_and_releases_the_lease() {
        for (title, status) in [
            (&b"media_player.lounge"[..], 200),
            (&b"sensor.room"[..], 503),
        ] {
            let mut browser = Browser::default();
            let mut service = Service { camera_count: 1, camera_title: Some(title), ..Service::default() };
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media_players","action":"start"}"#).status, 200);
            let response = request(&mut browser, &mut service, br#"{"source":"media_players","action":"status","token":1}"#);
            assert_eq!(response.status, status);
            if status == 200 {
                let body: Value = serde_json::from_slice(response.body.bytes()).unwrap();
                assert_eq!(body["entities"][0], "media_player.lounge");
                assert_eq!(body["names"][0], "Friendly name");
            }
            assert!(service.calls.contains(&gallery::CATALOG_MEDIA_PLAYER_START));
            assert!(!service.acquired);
        }
    }

    #[test]
    fn sensor_discovery_validates_domains_and_releases_the_lease() {
        for (title, status) in [
            (&b"sensor.room"[..], 200),
            (&b"binary_sensor.door"[..], 200),
            (&b"light.room"[..], 503),
        ] {
            let mut browser = Browser::default();
            let mut service = Service { camera_count: 1, camera_title: Some(title), ..Service::default() };
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"sensors","action":"start"}"#).status, 200);
            let response = request(&mut browser, &mut service, br#"{"source":"sensors","action":"status","token":1}"#);
            assert_eq!(response.status, status);
            if status == 200 {
                let body: Value = serde_json::from_slice(response.body.bytes()).unwrap();
                assert_eq!(body["entities"][0], core::str::from_utf8(title).unwrap());
                assert_eq!(body["names"][0], "Friendly name");
            }
            assert!(service.calls.contains(&gallery::CATALOG_SENSOR_START));
            assert!(!service.acquired);
        }
    }

    #[test]
    fn switch_discovery_reports_services_error_codes_and_keeps_cleanup_available() {
        for code in [Error::MEDIA_TOO_LARGE.0, Error::INVALID.0, Error::TIMEOUT.0] {
            let mut browser = Browser::default();
            let mut service = Service { catalog_error: code, ..Service::default() };
            request(&mut browser, &mut service, br#"{"source":"switches","action":"start"}"#);
            let response = request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1}"#);
            assert_eq!(response.status, 503);
            let body = serde_json::from_slice::<Value>(response.body.bytes()).unwrap();
            assert_eq!(body["code"], code);
            assert!(body["error"].as_str().unwrap().contains(&alloc::format!("Services error {code}")));
            assert_eq!(
                request(&mut browser, &mut service, br#"{"source":"switches","action":"close","token":1}"#).status,
                200
            );
            assert!(!service.acquired);
        }
    }

    #[test]
    fn switch_discovery_rejects_wrong_domains_and_excess_results() {
        for (count, title) in [(1, &b"camera.front"[..]), (1, &b"switch.bad name"[..]), (513, &b"switch.fan"[..])] {
            let mut browser = Browser::default();
            let mut service = Service { camera_count: count, camera_title: Some(title), ..Service::default() };
            request(&mut browser, &mut service, br#"{"source":"switches","action":"start"}"#);
            assert_eq!(
                request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1}"#).status,
                503
            );
            assert!(!service.acquired);
        }
    }

    #[test]
    fn media_session_navigates_selects_and_releases() {
        let mut browser = Browser::default();
        let mut service = Service::default();
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#).status, 200);
        assert!(service.acquired);
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#).status, 409);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":2}"#).status,
            409
        );
        let listing = request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#);
        let json = serde_json::from_slice::<Value>(listing.body.bytes()).unwrap();
        assert_eq!(json["children"][0]["name"], "Photos");
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"select","token":1}"#).status,
            400
        );
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"enter","token":1,"directory":1}"#)
                .status,
            200
        );
        let selected = request(&mut browser, &mut service, br#"{"source":"media","action":"select","token":1}"#);
        assert_eq!(
            serde_json::from_slice::<Value>(selected.body.bytes()).unwrap()["path"],
            "media-source://provider/photos"
        );
        assert!(!service.acquired);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#).status,
            409
        );
    }

    #[test]
    fn media_browser_waits_for_home_assistant_connection() {
        let mut browser = Browser::default();
        let mut service = Service { connecting_once: true, ..Service::default() };
        let started = request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#);
        assert_eq!(started.status, 200, "{}", core::str::from_utf8(started.body.bytes()).unwrap());
        let pending = request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#);
        assert_eq!(pending.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(pending.body.bytes()).unwrap()["pending"], true);
        assert!(service.acquired, "connection startup must not release the Gallery lease");
        assert!(!service.calls.contains(&gallery::CATALOG_BROWSE_START));
        let ready = request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#);
        assert_eq!(ready.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(ready.body.bytes()).unwrap()["children"][0]["name"], "Photos");
        assert_eq!(service.calls.iter().filter(|&&op| op == gallery::MEDIA_ACQUIRE).count(), 1);
    }

    #[test]
    fn media_browser_can_close_during_startup_and_rejects_stale_sessions() {
        let mut browser = Browser::default();
        let mut service = Service { connecting_once: true, ..Service::default() };
        request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"enter","token":1,"directory":1}"#)
                .status,
            409
        );
        request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"close","token":1}"#).status,
            200
        );
        assert!(!service.acquired);
        assert!(!service.calls.contains(&gallery::CATALOG_BROWSE_START));
        request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"close","token":1}"#).status,
            409
        );
        assert!(service.acquired);
        let ready = request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":2}"#);
        assert_eq!(ready.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(ready.body.bytes()).unwrap()["children"][0]["name"], "Photos");
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"close","token":2}"#).status,
            200
        );
        assert!(!service.acquired);
    }

    #[test]
    fn unsupported_media_browser_is_an_explicit_failure() {
        let mut browser = Browser::default();
        let mut service = Service { unsupported_browser: true, ..Service::default() };
        request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#);
        let response = request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#);
        assert_eq!(response.status, 503);
        assert!(core::str::from_utf8(response.body.bytes()).unwrap().contains("Gallery-enabled HATi Services"));
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"close","token":1}"#).status,
            200
        );
        assert!(!service.acquired);
    }

    #[test]
    fn abandoned_session_expires_and_failed_release_can_be_retried() {
        let mut browser = Browser::default();
        let mut service = Service::default();
        request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#);
        assert!(!browser.expired(10 + IDLE_NS - 1));
        assert!(browser.expired(10 + IDLE_NS));
        service.fail_release = true;
        assert!(browser.release(&mut service).is_err());
        assert!(browser.expired(10 + IDLE_NS));
        service.fail_release = false;
        assert!(browser.release(&mut service).is_ok());
        assert!(!browser.expired(u64::MAX));
        assert!(!service.acquired);
    }

    #[test]
    fn lost_acquire_reply_still_releases_the_lease() {
        let mut browser = Browser::default();
        let mut service = Service { lose_acquire_reply: true, ..Service::default() };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#).status, 503);
        assert!(!service.acquired);
        assert_eq!(service.calls, [gallery::MEDIA_ACQUIRE, gallery::MEDIA_RELEASE]);
    }

    #[test]
    fn camera_discovery_reuses_camera_catalog_and_releases_when_ready() {
        let mut browser = Browser::default();
        let mut service = Service { camera_count: 1, pending_once: true, ..Service::default() };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"cameras","action":"start"}"#).status, 200);
        assert!(!service.calls.contains(&gallery::CATALOG_BROWSE_START));
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#).status,
            409
        );
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":2}"#).status,
            409
        );
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"cameras","action":"enter","token":1,"directory":1}"#)
                .status,
            400
        );
        let pending = request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":1}"#);
        assert!(service.calls.contains(&gallery::CATALOG_CAMERA_START));
        assert_eq!(serde_json::from_slice::<Value>(pending.body.bytes()).unwrap()["pending"], true);
        assert!(service.acquired);
        let response = request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":1}"#);
        assert_eq!(response.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(response.body.bytes()).unwrap()["cameras"], json!(["camera.front"]));
        assert!(!service.acquired);
        assert!(browser.session.is_none());
    }

    #[test]
    fn camera_results_are_bounded_validated_and_always_released() {
        for (count, title, expected) in
            [(0, None, 200), (128, None, 200), (129, None, 503), (1, Some(&b"sensor.private"[..]), 503)]
        {
            let mut browser = Browser::default();
            let mut service = Service { camera_count: count, camera_title: title, ..Service::default() };
            request(&mut browser, &mut service, br#"{"source":"cameras","action":"start"}"#);
            let response = request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":1}"#);
            assert_eq!(response.status, expected);
            assert!(!service.acquired);
            assert!(!response.body.bytes().windows(b"sensor.private".len()).any(|part| part == b"sensor.private"));
        }
    }

    #[test]
    fn camera_discovery_waits_for_connection_and_rejects_previous_sessions() {
        let mut browser = Browser::default();
        let mut service = Service { connecting_once: true, ..Service::default() };
        request(&mut browser, &mut service, br#"{"source":"cameras","action":"start"}"#);
        let response = request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":1}"#);
        assert_eq!(serde_json::from_slice::<Value>(response.body.bytes()).unwrap()["pending"], true);
        assert!(service.acquired);
        assert!(!service.calls.contains(&gallery::CATALOG_CAMERA_START));
        let response = request(&mut browser, &mut service, br#"{"source":"cameras","action":"status","token":1}"#);
        assert_eq!(response.status, 200);
        assert!(!service.acquired);
        request(&mut browser, &mut service, br#"{"source":"cameras","action":"start"}"#);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"cameras","action":"close","token":1}"#).status,
            409
        );
        assert!(service.acquired);
        assert_eq!(
            request(&mut browser, &mut service, br#"{"source":"cameras","action":"close","token":2}"#).status,
            200
        );
        assert!(!service.acquired);
    }
}

impl Browser {
    pub fn release<T: Transport>(&mut self, transport: &mut T) -> Result<(), MediaClientError<T::Error>> {
        if self.session.is_none() {
            return Ok(());
        }
        match MediaClient::new(transport).release() {
            Ok(()) => {
                self.session = None;
                Ok(())
            }
            Err(MediaClientError::Remote(code)) if code == Error::NO_PEER.0 => {
                self.session = None;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    pub fn request<T: Transport>(&mut self, app: &App<'_>, transport: &mut T, now: u64, body: &[u8]) -> Response {
        self.request_with(app, transport, now, body)
    }

    fn request_with<D: Directories, T: Transport>(
        &mut self,
        directories: &D,
        transport: &mut T,
        now: u64,
        body: &[u8],
    ) -> Response {
        let Ok(input) = serde_json::from_slice::<Value>(body) else {
            return error(400, br#"{"error":"Invalid folder browser request"}"#);
        };
        match input.get("source").and_then(Value::as_str) {
            Some("sd") => {
                let Some(path) = input.get("path").and_then(Value::as_str) else {
                    return error(400, br#"{"error":"Missing SD folder path"}"#);
                };
                match directories.list(path) {
                    Ok(names) => reply(json!({ "path": path, "children": names })),
                    Err(Error::INVALID) => error(400, br#"{"error":"Invalid SD folder path"}"#),
                    Err(Error::UNSUPPORTED) => {
                        error(503, br#"{"error":"SD folder browsing requires SD Media capability version 2"}"#)
                    }
                    Err(_) => error(503, br#"{"error":"Cannot list SD folders; check the SD card and folder"}"#),
                }
            }
            Some("media") => self.media(transport, now, &input, Source::Media),
            Some("cameras") => self.media(transport, now, &input, Source::Cameras),
            Some("switches") => self.media(transport, now, &input, Source::Switches),
            Some("climates") => self.media(transport, now, &input, Source::Climates),
            Some("sensors") => self.media(transport, now, &input, Source::Sensors),
            Some("media_players") => self.media(transport, now, &input, Source::MediaPlayers),
            Some("entities") => self.media(transport, now, &input, Source::OtherEntities),
            _ => error(400, br#"{"error":"Invalid gallery source"}"#),
        }
    }

    fn media<T: Transport>(&mut self, transport: &mut T, now: u64, input: &Value, source: Source) -> Response {
        let Some(action) = input.get("action").and_then(Value::as_str) else {
            return error(400, br#"{"error":"Missing browser action"}"#);
        };
        if action == "start" {
            if self.session.is_some() {
                return error(409, br#"{"error":"Another admin Gallery browser is open"}"#);
            }
            if self.next_token == u32::MAX {
                return error(503, br#"{"error":"Browser session limit reached; restart Admin"}"#);
            }
            if let Err(err) = MediaClient::new(&mut *transport).acquire() {
                if !matches!(err, MediaClientError::Remote(_)) {
                    // A timed-out acquire may already have granted the lease.
                    self.session =
                        Some(Session { epoch: 0, token: 0, catalog: 0, expires: now.saturating_add(IDLE_NS), source });
                    if self.release(transport).is_err() {
                        return error(503, br#"{"error":"Gallery lease status is uncertain; release failed"}"#);
                    }
                }
                return failure(err);
            }
            // Keep the lease recorded while waiting for Home Assistant.
            self.next_token += 1;
            let token = self.next_token;
            self.session = Some(Session { epoch: 0, token, catalog: 0, expires: now.saturating_add(IDLE_NS), source });
            return reply(json!({ "token": token }));
        }
        let Some(token) = input.get("token").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
            return error(400, br#"{"error":"Missing browser session"}"#);
        };
        let Some(session) = self.session.as_mut().filter(|s| s.token == token && s.token != 0 && s.source == source)
        else {
            return error(409, br#"{"error":"Gallery browsing session expired"}"#);
        };
        session.expires = now.saturating_add(IDLE_NS);
        if action == "close" {
            return match self.release(transport) {
                Ok(()) => reply(json!({ "closed": true })),
                Err(err) => failure(err),
            };
        }
        if source != Source::Media && action != "status" {
            return error(400, br#"{"error":"Invalid entity discovery action"}"#);
        }
        if session.catalog == 0 {
            if action != "status" {
                return error(409, br#"{"error":"Home Assistant browser is still connecting"}"#);
            }
            let status = match gallery::media_events(&mut *transport).status() {
                Ok(status) => status,
                Err(_) => return error(503, br#"{"error":"Cannot read Home Assistant connection status"}"#),
            };
            if status.connection != Connection::Ready || status.epoch == 0 {
                return reply(json!({ "pending": true, "phase": "connecting" }));
            }
            let mut client = MediaClient::new(&mut *transport);
            let started = match source {
                Source::Cameras => client.start_cameras(status.epoch),
                Source::Switches => client.start_switches(status.epoch),
                Source::Climates => client.start_climates(status.epoch),
                Source::Sensors => client.start_sensors(status.epoch),
                Source::MediaPlayers => client.start_media_players(status.epoch),
                Source::OtherEntities => client.start_other_entities(status.epoch),
                Source::Media => client.start_browser(status.epoch, "media-source://"),
            };
            session.catalog = match started {
                Ok(catalog) => catalog,
                Err(err) => return failure(err),
            };
            session.epoch = status.epoch;
        }
        let epoch = session.epoch;
        let catalog = session.catalog;
        let mut client = MediaClient::new(&mut *transport);
        match action {
            "status" => match client.catalog_status(epoch, catalog) {
                Ok(CatalogStatus::Scanning) => reply(json!({ "pending": true })),
                Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => reply(json!({ "pending": true })),
                Ok(CatalogStatus::Ready(count)) if source != Source::Media => {
                    let result = (|| {
                        let limit = match source {
                            Source::Cameras => gallery::MAX_CAMERAS,
                            Source::Climates => gallery::MAX_CLIMATES,
                            Source::Sensors => gallery::MAX_SENSORS,
                            Source::MediaPlayers => gallery::MAX_MEDIA_PLAYERS,
                            _ => gallery::MAX_SWITCHES,
                        };
                        if count > limit {
                            return Err(MediaClientError::Protocol);
                        }
                        let mut entities = Vec::new();
                        let mut names = Vec::new();
                        let mut name = [0; 255];
                        for index in 0..count {
                            let entity = client.catalog_image_title(epoch, catalog, index as u32, &mut name)?;
                            let valid = match source {
                                Source::Cameras => hati_core::gallery_worker::valid_camera(entity),
                                Source::Switches => {
                                    hati_core::ha::valid_entity_id(entity)
                                        && (entity.starts_with("switch.")
                                            || entity.starts_with("light.")
                                            || entity.starts_with("input_boolean."))
                                }
                                Source::Climates => {
                                    hati_core::ha::valid_entity_id(entity) && entity.starts_with("climate.")
                                }
                                Source::Sensors => {
                                    hati_core::ha::valid_entity_id(entity)
                                        && (entity.starts_with("sensor.") || entity.starts_with("binary_sensor."))
                                }
                                Source::MediaPlayers => {
                                    hati_core::ha::valid_entity_id(entity) && entity.starts_with("media_player.")
                                }
                                Source::OtherEntities => {
                                    hati_core::ha::valid_entity_id(entity)
                                        && ["scene.", "script.", "weather.", "cover.", "image.", "camera."]
                                            .iter().any(|prefix| entity.starts_with(prefix))
                                }
                                Source::Media => false,
                            };
                            if !valid {
                                return Err(MediaClientError::Protocol);
                            }
                            entities.push(json!(entity));
                            names.push(json!(client.catalog_entity_name(epoch, catalog, index as u32, &mut name)?));
                        }
                        Ok(if source == Source::Cameras {
                            json!({ "pending": false, "cameras": entities, "names": names })
                        } else {
                            json!({ "pending": false, "entities": entities, "names": names })
                        })
                    })();
                    if let Err(err) = self.release(transport) {
                        return failure(err);
                    }
                    match result {
                        Ok(value) => reply(value),
                        Err(err) => failure(err),
                    }
                }
                Ok(CatalogStatus::Ready(_)) => {
                    let mut children = Vec::new();
                    let mut name = [0; 128];
                    for index in 0..gallery::MAX_MEDIA_DIRECTORIES {
                        match client.catalog_child(epoch, catalog, 0, index as u32, &mut name) {
                            Ok(Some((id, title))) => children.push(json!({ "id": id, "name": title })),
                            Ok(None) => break,
                            Err(err) => return failure(err),
                        }
                    }
                    reply(json!({ "pending": false, "children": children }))
                }
                Err(err) => failure(err),
            },
            "enter" => {
                let Some(id) = input.get("directory").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok())
                else {
                    return error(400, br#"{"error":"Missing folder index"}"#);
                };
                match client.enter_catalog(epoch, catalog, id) {
                    Ok(()) => reply(json!({ "pending": true })),
                    Err(err) => failure(err),
                }
            }
            "up" => match client.up_catalog(epoch, catalog) {
                Ok(()) => reply(json!({ "pending": true })),
                Err(err) => failure(err),
            },
            "select" => {
                let mut id = [0; gallery::MAX_MEDIA_ID_BYTES];
                let location = match client.catalog_location(epoch, catalog, &mut id) {
                    Ok(location) if location != "media-source://" => location,
                    Ok(_) => return error(400, br#"{"error":"Select a Media source or folder"}"#),
                    Err(err) => return failure(err),
                };
                let value = json!({ "path": location });
                match self.release(transport) {
                    Ok(()) => reply(value),
                    Err(err) => failure(err),
                }
            }
            _ => error(400, br#"{"error":"Invalid browser action"}"#),
        }
    }
}
