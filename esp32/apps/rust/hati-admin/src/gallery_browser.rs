use alloc::{string::String, vec::Vec};
use esp32os_app::{App, Error};
use hati_core::{document_client::Transport, gallery::{self, CatalogStatus, MediaClient, MediaClientError}, ha_events::Connection};
use serde_json::{json, Value};

use super::{error, Body, Response, JSON};

const IDLE_NS: u64 = 120_000_000_000;
const MAX_REPLY: usize = 60_000;

struct Session {
    epoch: u64,
    token: u32,
    expires: u64,
}

#[derive(Default)]
pub struct Browser {
    session: Option<Session>,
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
            error(503, br#"{"error":"Home Assistant Media browsing is unavailable in HATi Services"}"#),
        MediaClientError::Remote(code) if code == Error::NO_PEER.0 =>
            error(409, br#"{"error":"Gallery browsing session expired or disconnected"}"#),
        _ => error(503, br#"{"error":"Home Assistant Media browsing failed"}"#),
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
            calls: Vec<u8>,
        }

        impl Transport for Service {
            type Error = i32;
            fn exchange(&mut self, input: &[u8], output: &mut [u8]) -> Result<usize, i32> {
                let op = input[1];
                self.calls.push(op);
                let mut status = 0;
                let body: &[u8] = match op {
                    gallery::MEDIA_ACQUIRE => {
                        if self.acquired { status = Error::BUSY.0; }
                        else { self.acquired = true; }
                        if self.lose_acquire_reply { return Err(-9); }
                        &[]
                    }
                    gallery::MEDIA_RELEASE => {
                        if self.fail_release { return Err(-9); }
                        self.acquired = false;
                        &[]
                    }
                    gallery::MEDIA_STATUS => &[2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                    gallery::CATALOG_BROWSE_START => &1u32.to_le_bytes(),
                    gallery::CATALOG_STATUS => &[1, 0, 0, 0, 0],
                    gallery::CATALOG_CHILD if input[18..22] == [0, 0, 0, 0] => b"\x01\x00\x00\x00Photos",
                    gallery::CATALOG_CHILD => &[],
                    gallery::CATALOG_ENTER => { self.depth += 1; &[] }
                    gallery::CATALOG_UP => { self.depth -= 1; &[] }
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
        fn media_session_navigates_selects_and_releases() {
            let mut browser = Browser::default();
            let mut service = Service::default();
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#).status, 200);
            assert!(service.acquired);
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"start"}"#).status, 409);
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":2}"#).status, 409);
            let listing = request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#);
            let json = serde_json::from_slice::<Value>(listing.body.bytes()).unwrap();
            assert_eq!(json["children"][0]["name"], "Photos");
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"select","token":1}"#).status, 400);
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"enter","token":1,"directory":1}"#).status, 200);
            let selected = request(&mut browser, &mut service, br#"{"source":"media","action":"select","token":1}"#);
            assert_eq!(serde_json::from_slice::<Value>(selected.body.bytes()).unwrap()["path"], "media-source://provider/photos");
            assert!(!service.acquired);
            assert_eq!(request(&mut browser, &mut service, br#"{"source":"media","action":"status","token":1}"#).status, 409);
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
        if self.session.is_none() { return Ok(()); }
        match MediaClient::new(transport).release() {
            Ok(()) => { self.session = None; Ok(()) }
            Err(MediaClientError::Remote(code)) if code == Error::NO_PEER.0 => { self.session = None; Ok(()) }
            Err(err) => Err(err),
        }
    }

    pub fn request<T: Transport>(
        &mut self, app: &App<'_>, transport: &mut T, now: u64, body: &[u8],
    ) -> Response {
        self.request_with(app, transport, now, body)
    }

    fn request_with<D: Directories, T: Transport>(
        &mut self, directories: &D, transport: &mut T, now: u64, body: &[u8],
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
                    Err(Error::UNSUPPORTED) => error(503, br#"{"error":"SD folder browsing requires SD Media capability version 2"}"#),
                    Err(_) => error(503, br#"{"error":"Cannot list SD folders; check the SD card and folder"}"#),
                }
            }
            Some("media") => self.media(transport, now, &input),
            _ => error(400, br#"{"error":"Invalid gallery source"}"#),
        }
    }

    fn media<T: Transport>(&mut self, transport: &mut T, now: u64, input: &Value) -> Response {
        let Some(action) = input.get("action").and_then(Value::as_str) else {
            return error(400, br#"{"error":"Missing browser action"}"#);
        };
        if action == "start" {
            if self.session.is_some() {
                return error(409, br#"{"error":"Another admin Gallery browser is open"}"#);
            }
            if let Err(err) = MediaClient::new(&mut *transport).acquire() {
                if !matches!(err, MediaClientError::Remote(_)) {
                    // A timed-out acquire may already have granted the lease.
                    self.session = Some(Session { epoch: 0, token: 0, expires: now.saturating_add(IDLE_NS) });
                    if self.release(transport).is_err() {
                        return error(503, br#"{"error":"Gallery lease status is uncertain; release failed"}"#);
                    }
                }
                return failure(err);
            }
            // Record the lease before any further operation so an error can never orphan it.
            self.session = Some(Session { epoch: 0, token: 0, expires: now.saturating_add(IDLE_NS) });
            let status = gallery::media_events(&mut *transport).status();
            let status = match status {
                Ok(status) if status.connection == Connection::Ready && status.epoch != 0 => status,
                _ => {
                    if self.release(transport).is_err() {
                        return error(503, br#"{"error":"Home Assistant is unavailable; Gallery lease release failed"}"#);
                    }
                    return error(503, br#"{"error":"Home Assistant Media is not connected"}"#);
                }
            };
            let token = match MediaClient::new(&mut *transport).start_browser(status.epoch, "media-source://") {
                Ok(token) => token,
                Err(err) => {
                    if self.release(transport).is_err() {
                        return error(503, br#"{"error":"Gallery browser start and lease release failed"}"#);
                    }
                    return failure(err);
                }
            };
            self.session = Some(Session { epoch: status.epoch, token, expires: now.saturating_add(IDLE_NS) });
            return reply(json!({ "token": token }));
        }
        let Some(token) = input.get("token").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
            return error(400, br#"{"error":"Missing browser session"}"#);
        };
        let Some(session) = self.session.as_mut().filter(|s| s.token == token && s.token != 0) else {
            return error(409, br#"{"error":"Gallery browsing session expired"}"#);
        };
        let epoch = session.epoch;
        session.expires = now.saturating_add(IDLE_NS);
        if action == "close" {
            return match self.release(transport) {
                Ok(()) => reply(json!({ "closed": true })),
                Err(err) => failure(err),
            };
        }
        let mut client = MediaClient::new(&mut *transport);
        match action {
            "status" => {
                match client.catalog_status(epoch, token) {
                    Ok(CatalogStatus::Scanning) => reply(json!({ "pending": true })),
                    Err(MediaClientError::Remote(code)) if code == Error::BUSY.0 => reply(json!({ "pending": true })),
                    Ok(CatalogStatus::Ready(_)) => {
                        let mut children = Vec::new();
                        let mut name = [0; 128];
                        for index in 0..gallery::MAX_MEDIA_DIRECTORIES {
                            match client.catalog_child(epoch, token, 0, index as u32, &mut name) {
                                Ok(Some((id, title))) => children.push(json!({ "id": id, "name": title })),
                                Ok(None) => break,
                                Err(err) => return failure(err),
                            }
                        }
                        reply(json!({ "pending": false, "children": children }))
                    }
                    Err(err) => failure(err),
                }
            }
            "enter" => {
                let Some(id) = input.get("directory").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
                    return error(400, br#"{"error":"Missing folder index"}"#);
                };
                match client.enter_catalog(epoch, token, id) {
                    Ok(()) => reply(json!({ "pending": true })),
                    Err(err) => failure(err),
                }
            }
            "up" => match client.up_catalog(epoch, token) {
                Ok(()) => reply(json!({ "pending": true })),
                Err(err) => failure(err),
            },
            "select" => {
                let mut id = [0; gallery::MAX_MEDIA_ID_BYTES];
                let location = match client.catalog_location(epoch, token, &mut id) {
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
