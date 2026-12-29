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
    Energy,
    MediaPlayers,
    OtherEntities,
}

struct Session {
    epoch: u64,
    token: u32,
    catalog: u32,
    expires: u64,
    source: Source,
    cache: bool,
    refresh: bool,
}

impl Source {
    fn category(self) -> Option<u8> {
        match self {
            Self::Cameras => Some(0), Self::Switches => Some(1), Self::Climates => Some(2),
            Self::Sensors => Some(3), Self::MediaPlayers => Some(4), Self::OtherEntities => Some(5),
            Self::Media | Self::Energy => None,
        }
    }
}

#[derive(Default)]
pub struct Browser {
    session: Option<Session>,
    next_token: u32,
    sensor_log_phase: Option<SensorLogPhase>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SensorLogPhase {
    Started,
    Connecting,
    Scanning,
    Streaming,
    Complete,
    Failed,
    Closed,
}

impl SensorLogPhase {
    fn message(self) -> &'static str {
        match self {
            Self::Started => "HATi Admin: sensor discovery started",
            Self::Connecting => "HATi Admin: sensor discovery waiting for Home Assistant connection",
            Self::Scanning => "HATi Admin: sensor discovery waiting for Home Assistant response",
            Self::Streaming => "HATi Admin: sensor discovery streaming",
            Self::Complete => "HATi Admin: sensor discovery complete",
            Self::Failed => "HATi Admin: sensor discovery request failed",
            Self::Closed => "HATi Admin: sensor discovery closed",
        }
    }
}

fn sensor_log_phase(input: &Value, response: &Response) -> Option<SensorLogPhase> {
    if input.get("source")?.as_str()? != "sensors" { return None; }
    if response.status != 200 { return Some(SensorLogPhase::Failed); }
    match input.get("action")?.as_str()? {
        "start" => Some(SensorLogPhase::Started),
        "close" => Some(SensorLogPhase::Closed),
        "status" => {
            if matches!(&response.body, Body::Stream { .. } | Body::LiveStream { .. }) {
                return Some(SensorLogPhase::Streaming);
            }
            let bytes = response.body.bytes();
            let has = |needle: &[u8]| bytes.windows(needle.len()).any(|part| part == needle);
            if has(br#""phase":"connecting""#) { Some(SensorLogPhase::Connecting) }
            else if has(br#""pending":true"#) { Some(SensorLogPhase::Scanning) }
            else { Some(SensorLogPhase::Complete) }
        }
        _ => None,
    }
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

    #[test]
    fn sensor_discovery_log_phases_follow_responses_without_exposing_entities() {
        let status = json!({"source":"sensors","action":"status","token":1});
        let response = |status, body| Response { status, content_type: JSON, body: Body::Static(body) };
        assert_eq!(
            sensor_log_phase(&json!({"source":"sensors","action":"start"}), &response(200, b"{}")),
            Some(SensorLogPhase::Started)
        );
        assert_eq!(
            sensor_log_phase(&status, &response(200, br#"{"pending":true,"phase":"connecting"}"#)),
            Some(SensorLogPhase::Connecting)
        );
        assert_eq!(sensor_log_phase(&status, &response(200, br#"{"pending":true}"#)), Some(SensorLogPhase::Scanning));
        let streaming = Response { status: 200, content_type: JSON, body: Body::LiveStream { epoch: 1, catalog: 1 } };
        assert_eq!(sensor_log_phase(&status, &streaming), Some(SensorLogPhase::Streaming));
        assert_eq!(
            sensor_log_phase(&status, &response(200, br#"{"pending":false,"entities":["sensor.private"]}"#)),
            Some(SensorLogPhase::Complete)
        );
        assert_eq!(sensor_log_phase(&status, &response(503, b"{}")), Some(SensorLogPhase::Failed));
        assert_eq!(sensor_log_phase(&json!({"source":"cameras","action":"status"}), &response(200, b"{}")), None);
    }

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
        cache_mode: u8,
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
                gallery::CATALOG_CACHE_OPEN if self.cache_mode == 2 => {
                    self.cache_mode = 1;
                    status = Error::BUSY.0;
                    &[]
                }
                gallery::CATALOG_CACHE_OPEN if self.cache_mode == 1 => b"\x01\x00\x00\x00\x01\x00\x00\x00\x19\x00\x00\x00",
                gallery::CATALOG_CACHE_OPEN => {
                    status = Error::NOT_FOUND.0;
                    &[]
                }
                gallery::CATALOG_REFRESH_START => {
                    self.camera_mode = true;
                    &1u32.to_le_bytes()
                }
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
                gallery::CATALOG_CAMERA_START | gallery::CATALOG_SWITCH_START | gallery::CATALOG_CLIMATE_START | gallery::CATALOG_SENSOR_START | gallery::CATALOG_MEDIA_PLAYER_START | gallery::CATALOG_OTHER_ENTITIES_START | gallery::CATALOG_ENERGY_START => {
                    self.camera_mode = true;
                    &1u32.to_le_bytes()
                }
                gallery::CATALOG_STATUS if self.pending_once => {
                    self.pending_once = false;
                    &[0; 5]
                }
                gallery::CATALOG_STATUS if self.camera_mode => &camera_status,
                gallery::CATALOG_STATUS => &[1, 0, 0, 0, 0],
                gallery::CATALOG_BYTES => b"\x19\x00\x00\x00[[\"sensor.x\",\"Sensor X\"]]",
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

    #[test]
    fn category_stream_keeps_the_scoped_lease_until_delivery_finishes() {
        let mut browser = Browser::default();
        let mut service = Service { camera_count: 5000, ..Service::default() };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"sensors","action":"start"}"#).status, 200);
        let response = request(&mut browser, &mut service, br#"{"source":"sensors","action":"status","token":1,"stream":true}"#);
        assert!(matches!(response.body, Body::Stream { epoch: 1, catalog: 1, length: 25, cached: false }));
        assert!(!service.calls.contains(&gallery::CATALOG_IMAGE_TITLE));
        assert!(!service.calls.contains(&gallery::CATALOG_ENTITY_NAME));
        assert!(service.acquired);
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1,"stream":true}"#).status, 409);
        browser.release(&mut service).unwrap();
        assert!(!service.acquired);
    }

    #[test]
    fn offline_cache_stream_waits_for_validation_without_checking_connection() {
        let mut browser = Browser::default();
        let mut service = Service { cache_mode: 2, connecting_once: true, ..Service::default() };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"sensors","action":"start","cache":true}"#).status, 200);
        let first = request(&mut browser, &mut service, br#"{"source":"sensors","action":"status","token":1,"stream":true}"#);
        assert_eq!(serde_json::from_slice::<Value>(first.body.bytes()).unwrap()["phase"], "cache-validating");
        let ready = request(&mut browser, &mut service, br#"{"source":"sensors","action":"status","token":1,"stream":true}"#);
        assert!(matches!(ready.body, Body::Stream { epoch: 0, catalog: 1, length: 25, cached: true }));
        assert!(!service.calls.contains(&gallery::MEDIA_STATUS));
        browser.release(&mut service).unwrap();
    }

    #[test]
    fn missing_cache_and_explicit_refresh_start_a_new_scan() {
        for start in [
            br#"{"source":"sensors","action":"start","cache":true}"#.as_slice(),
            br#"{"source":"sensors","action":"start","refresh":true}"#.as_slice(),
        ] {
            let mut browser = Browser::default();
            let mut service = Service { camera_count: 1, ..Service::default() };
            assert_eq!(request(&mut browser, &mut service, start).status, 200);
            let response = request(&mut browser, &mut service, br#"{"source":"sensors","action":"status","token":1,"stream":true}"#);
            assert!(matches!(response.body, Body::Stream { cached: false, .. }));
            assert!(service.calls.contains(&gallery::CATALOG_REFRESH_START));
            browser.release(&mut service).unwrap();
        }
    }

    #[test]
    fn new_discovery_starts_streaming_while_the_scan_is_pending() {
        let mut browser = Browser::default();
        let mut service = Service { pending_once: true, ..Service::default() };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"sensors","action":"start","refresh":true}"#).status, 200);
        let response = request(&mut browser, &mut service, br#"{"source":"sensors","action":"status","token":1,"stream":true}"#);
        assert!(matches!(response.body, Body::LiveStream { epoch: 1, catalog: 1 }));
        assert!(service.acquired);
        browser.release(&mut service).unwrap();
    }

    #[test]
    fn entity_categories_require_streaming_and_leave_cleanup_available() {
        for source in ["cameras", "switches", "climates", "sensors", "media_players", "entities"] {
            let mut browser = Browser::default();
            let mut service = Service::default();
            let start = alloc::format!(r#"{{"source":"{source}","action":"start"}}"#);
            assert_eq!(request(&mut browser, &mut service, start.as_bytes()).status, 200);
            let status = alloc::format!(r#"{{"source":"{source}","action":"status","token":1}}"#);
            let response = request(&mut browser, &mut service, status.as_bytes());
            assert_eq!(response.status, 400);
            assert!(!service.calls.contains(&gallery::MEDIA_STATUS));
            let close = alloc::format!(r#"{{"source":"{source}","action":"close","token":1}}"#);
            assert_eq!(request(&mut browser, &mut service, close.as_bytes()).status, 200);
            assert!(!service.acquired);
        }
    }

    #[test]
    fn entity_categories_start_a_live_refresh_when_no_cache_exists() {
        for source in ["cameras", "switches", "climates", "sensors", "media_players", "entities"] {
            let mut browser = Browser::default();
            let mut service = Service { pending_once: true, ..Service::default() };
            let start = alloc::format!(r#"{{"source":"{source}","action":"start"}}"#);
            assert_eq!(request(&mut browser, &mut service, start.as_bytes()).status, 200);
            let status = alloc::format!(r#"{{"source":"{source}","action":"status","token":1,"stream":true}}"#);
            assert!(matches!(request(&mut browser, &mut service, status.as_bytes()).body, Body::LiveStream { .. }));
            assert!(service.calls.contains(&gallery::CATALOG_CACHE_OPEN));
            assert!(service.calls.contains(&gallery::CATALOG_REFRESH_START));
            browser.release(&mut service).unwrap();
        }
    }

    fn request(browser: &mut Browser, service: &mut Service, body: &[u8]) -> Response {
        browser.request_with(&Sd, service, 10, body)
    }

    #[test]
    fn energy_discovery_accepts_configured_statistic_ids() {
        let mut browser = Browser::default();
        let mut service = Service { camera_count: 1, camera_title: Some(b"utility:import"), ..Service::default() };
        assert_eq!(request(&mut browser, &mut service, br#"{"source":"energy","action":"start"}"#).status, 200);
        let response = request(&mut browser, &mut service, br#"{"source":"energy","action":"status","token":1}"#);
        assert_eq!(response.status, 200);
        assert_eq!(serde_json::from_slice::<Value>(response.body.bytes()).unwrap()["entities"][0], "utility:import");
        assert!(service.calls.contains(&gallery::CATALOG_ENERGY_START));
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
    fn switch_discovery_reports_services_error_codes_and_keeps_cleanup_available() {
        for code in [Error::MEDIA_TOO_LARGE.0, Error::INVALID.0, Error::TIMEOUT.0] {
            let mut browser = Browser::default();
            let mut service = Service { catalog_error: code, ..Service::default() };
            request(&mut browser, &mut service, br#"{"source":"switches","action":"start"}"#);
            let response = request(&mut browser, &mut service, br#"{"source":"switches","action":"status","token":1,"stream":true}"#);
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

    pub fn request<T: Transport>(&mut self, app: &App<'_>, transport: &mut T, now: u64, body: &[u8]) -> Result<Response, Error> {
        let Ok(input) = serde_json::from_slice::<Value>(body) else {
            return Ok(error(400, br#"{"error":"Invalid folder browser request"}"#));
        };
        let response = self.dispatch(app, transport, now, &input);
        if let Some(phase) = sensor_log_phase(&input, &response) {
            if self.sensor_log_phase != Some(phase) {
                app.log(phase.message())?;
                self.sensor_log_phase = Some(phase);
            }
        }
        Ok(response)
    }

    #[cfg(test)]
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
        self.dispatch(directories, transport, now, &input)
    }

    fn dispatch<D: Directories, T: Transport>(
        &mut self,
        directories: &D,
        transport: &mut T,
        now: u64,
        input: &Value,
    ) -> Response {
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
            Some("media") => self.media(transport, now, input, Source::Media),
            Some("cameras") => self.media(transport, now, input, Source::Cameras),
            Some("switches") => self.media(transport, now, input, Source::Switches),
            Some("climates") => self.media(transport, now, input, Source::Climates),
            Some("sensors") => self.media(transport, now, input, Source::Sensors),
            Some("energy") => self.media(transport, now, input, Source::Energy),
            Some("media_players") => self.media(transport, now, input, Source::MediaPlayers),
            Some("entities") => self.media(transport, now, input, Source::OtherEntities),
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
                        Some(Session { epoch: 0, token: 0, catalog: 0, expires: now.saturating_add(IDLE_NS), source, cache: false, refresh: false });
                    if self.release(transport).is_err() {
                        return error(503, br#"{"error":"Gallery lease status is uncertain; release failed"}"#);
                    }
                }
                return failure(err);
            }
            // Keep the lease recorded while waiting for Home Assistant.
            self.next_token += 1;
            let token = self.next_token;
            let refresh = input.get("refresh").and_then(Value::as_bool) == Some(true)
                || (source.category().is_some() && input.get("cache").and_then(Value::as_bool) == Some(false));
            let cache = source.category().is_some() && !refresh;
            self.session = Some(Session { epoch: 0, token, catalog: 0, expires: now.saturating_add(IDLE_NS), source, cache, refresh });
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
        if source.category().is_some() && input.get("stream").and_then(Value::as_bool) != Some(true) {
            return error(400, br#"{"error":"Entity discovery requires streaming"}"#);
        }
        if session.catalog == 0 {
            if action != "status" {
                return error(409, br#"{"error":"Home Assistant browser is still connecting"}"#);
            }
            if session.cache && input.get("stream").and_then(Value::as_bool) == Some(true) {
                let category = source.category().expect("cache applies only to discovery categories");
                match MediaClient::new(&mut *transport).open_cached(category) {
                    Ok((catalog, _, length)) => {
                        session.catalog = catalog;
                        return Response { status: 200, content_type: JSON,
                            body: Body::Stream { epoch: 0, catalog, length, cached: true } };
                    }
                    Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 =>
                        return reply(json!({ "pending": true, "phase": "cache-validating" })),
                    Err(MediaClientError::Remote(code)) if code == Error::NOT_FOUND.0
                        || code == Error::INVALID.0 || code == Error::MEDIA_TOO_LARGE.0 => {
                        session.cache = false;
                        session.refresh = true;
                    }
                    Err(err) => return failure(err),
                }
            }
            let status = match gallery::media_events(&mut *transport).status() {
                Ok(status) => status,
                Err(_) => return error(503, br#"{"error":"Cannot read Home Assistant connection status"}"#),
            };
            if status.connection != Connection::Ready || status.epoch == 0 {
                return reply(json!({ "pending": true, "phase": "connecting" }));
            }
            let mut client = MediaClient::new(&mut *transport);
            let started = if session.refresh && source.category().is_some() {
                client.start_refresh(status.epoch, source.category().expect("checked above"))
            } else { match source {
                Source::Cameras => client.start_cameras(status.epoch),
                Source::Switches => client.start_switches(status.epoch),
                Source::Climates => client.start_climates(status.epoch),
                Source::Sensors => client.start_sensors(status.epoch),
                Source::Energy => client.start_energy(status.epoch),
                Source::MediaPlayers => client.start_media_players(status.epoch),
                Source::OtherEntities => client.start_other_entities(status.epoch),
                Source::Media => client.start_browser(status.epoch, "media-source://"),
            }};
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
            "status" => match if source.category().is_some() && input.get("stream").and_then(Value::as_bool) == Some(true) {
                client.discovery_status(epoch, catalog)
            } else {
                client.catalog_status(epoch, catalog)
            } {
                Ok(CatalogStatus::Scanning) if session.refresh && source.category().is_some()
                    && input.get("stream").and_then(Value::as_bool) == Some(true) =>
                    Response { status: 200, content_type: JSON, body: Body::LiveStream { epoch, catalog } },
                Ok(CatalogStatus::Scanning) => reply(json!({ "pending": true })),
                Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => reply(json!({ "pending": true })),
                Ok(CatalogStatus::Ready(count)) if source != Source::Media => {
                    if source.category().is_some() {
                        let mut first = [0; 1024];
                        return match client.catalog_bytes(epoch, catalog, 0, &mut first) {
                            Ok((length, _)) => Response { status: 200, content_type: JSON,
                                body: Body::Stream { epoch, catalog, length, cached: false } },
                            Err(err) => {
                                let response = failure(err);
                                if let Err(err) = self.release(transport) { return failure(err); }
                                response
                            }
                        };
                    }
                    let result = (|| {
                        if count > hati_core::energy::MAX_SOURCES + 1 {
                            return Err(MediaClientError::Protocol);
                        }
                        let mut entities = Vec::new();
                        let mut names = Vec::new();
                        let mut name = [0; 255];
                        for index in 0..count {
                            let entity = client.catalog_image_title(epoch, catalog, index as u32, &mut name)?;
                            if !hati_core::energy::valid_id(entity) {
                                return Err(MediaClientError::Protocol);
                            }
                            entities.push(json!(entity));
                            names.push(json!(client.catalog_entity_name(epoch, catalog, index as u32, &mut name)?));
                        }
                        Ok(json!({ "pending": false, "entities": entities, "names": names }))
                    })();
                    let response = match result {
                        Ok(value) => reply(value),
                        Err(err) => failure(err),
                    };
                    if let Err(err) = self.release(transport) {
                        return failure(err);
                    }
                    response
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
