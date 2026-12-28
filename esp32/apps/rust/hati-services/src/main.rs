#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]

extern crate alloc;
mod energy_cycle;
#[cfg(feature = "experimental-gallery")]
mod gallery_catalog;
#[cfg(feature = "experimental-gallery")]
mod gallery_client;
#[cfg(feature = "experimental-gallery")]
mod gallery_fetch;
mod ha_session;
#[cfg(feature = "experimental-rest-snapshot")]
mod ha_snapshot;

#[cfg(feature = "experimental-rest-snapshot")]
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};
#[cfg(not(feature = "experimental-gallery"))]
use esp32os_app::AsyncTextWebSocket as SharedSocket;
#[cfg(feature = "experimental-gallery")]
use esp32os_app::BoundedAsyncTextWebSocket as SharedSocket;
use esp32os_app::{App, Error, IPC_PEER_EXIT, IPC_REQUEST, Ipc, NamedSettings, NamedStorage, Result};
use hati_core::admin_security;
use hati_core::desktop_lease::{self, Lease, LeaseError};
use hati_core::document_dispatch::{self, Fault};
use hati_core::document_service::{self, Service};
use hati_core::document_wire;
use hati_core::documents::{DocumentError, Storage};
use hati_core::folders::FolderListError;
use hati_core::gallery;
use hati_core::grid::GridError;
use hati_core::ha_commands;
use hati_core::ha_energy;
#[cfg(feature = "experimental-gallery")]
use hati_core::ha_events::ExternalMessage;
use hati_core::ha_events::{self, Connection};
use hati_core::ha_snapshot as snapshot_wire;
use hati_core::ha_subscriptions;
use hati_core::service_settings::{self, Store};

#[cfg(not(test))]
#[global_allocator]
static ALLOCATOR: esp32os_app::AppAllocator = esp32os_app::AppAllocator::new();

esp32os_app::entry!(run);

#[derive(Debug)]
enum StorageError {
    Host(Error),
    TooLarge,
    NoMemory,
}

trait Namespace {
    fn read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize>;
    fn replace(&self, name: &str, data: &[u8]) -> Result<()>;
}

impl Namespace for NamedStorage<'_> {
    fn read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize> {
        NamedStorage::read(self, name, offset, buffer)
    }

    fn replace(&self, name: &str, data: &[u8]) -> Result<()> {
        NamedStorage::replace(self, name, data)
    }
}

impl<T: Namespace + ?Sized> Namespace for &T {
    fn read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize> {
        (**self).read(name, offset, buffer)
    }

    fn replace(&self, name: &str, data: &[u8]) -> Result<()> {
        (**self).replace(name, data)
    }
}

struct AppSettings<'a>(NamedSettings<'a>);

impl Store for AppSettings<'_> {
    type Error = Error;

    fn read_home_assistant(&self, output: &mut [u8]) -> Result<Option<usize>> {
        match self.0.read("hati_home_assistant", output) {
            Ok(size) => Ok(Some(size)),
            Err(Error::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write_home_assistant(&self, value: &[u8]) -> Result<()> {
        self.0.write("hati_home_assistant", value)
    }
}

impl admin_security::Store for AppSettings<'_> {
    type Error = Error;

    fn read_pin(&self, output: &mut [u8]) -> Result<Option<usize>> {
        match self.0.read("hati_admin_pin", output) {
            Ok(size) => Ok(Some(size)),
            Err(Error::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read_fingerprint(&self, output: &mut [u8]) -> Result<Option<usize>> {
        match self.0.read("hati_admin_fingerprint", output) {
            Ok(size) => Ok(Some(size)),
            Err(Error::NOT_FOUND) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

struct NamedDocuments<N: Namespace> {
    storage: N,
}

impl<N: Namespace> Storage for NamedDocuments<N> {
    type Error = StorageError;

    fn read_bounded(&self, name: &str, limit: usize) -> core::result::Result<Option<Vec<u8>>, Self::Error> {
        let mut bytes = Vec::new();
        let mut chunk = [0; 2048];
        loop {
            let capacity = chunk.len().min(limit.saturating_sub(bytes.len()));
            let read_len = if capacity == 0 { 1 } else { capacity };
            let count = match self.storage.read(name, bytes.len() as u32, &mut chunk[..read_len]) {
                Ok(count) => count,
                Err(Error::NOT_FOUND) if bytes.is_empty() => return Ok(None),
                Err(error) => return Err(StorageError::Host(error)),
            };
            if capacity == 0 {
                return if count == 0 { Ok(Some(bytes)) } else { Err(StorageError::TooLarge) };
            }

            bytes.try_reserve_exact(count).map_err(|_| StorageError::NoMemory)?;
            bytes.extend_from_slice(&chunk[..count]);
            if count == 0 {
                return Ok(Some(bytes));
            }
        }
    }

    fn replace(&self, name: &str, data: &[u8]) -> core::result::Result<(), Self::Error> {
        self.storage.replace(name, data).map_err(StorageError::Host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::ffi::c_void;
    use esp32os_app::raw::{self, DiscoveryExtension, FontExtension, IpcMessage};
    use std::sync::Mutex;

    #[test]
    fn live_notifications_are_deduplicated_and_retry_backpressure() {
        let mut notifications = LiveNotifications::default();
        let mut inbox = ha_events::Inbox::default();
        inbox.clear().unwrap();
        let ready = inbox.status(Connection::Ready);
        let mut sent = Vec::new();
        notifications
            .update(Some(7), ready, |peer, data| {
                sent.push((peer, data.to_vec()));
                Ok(())
            })
            .unwrap();
        notifications.update(Some(7), ready, |_, _| panic!("duplicate notification")).unwrap();
        inbox.push(b"{}".to_vec()).unwrap();
        let pending = inbox.status(Connection::Ready);
        assert_eq!(notifications.update(Some(7), pending, |_, _| Err(Error::BUSY)), Err(Error::BUSY));
        notifications
            .update(Some(7), pending, |peer, data| {
                sent.push((peer, data.to_vec()));
                Ok(())
            })
            .unwrap();
        notifications.update(None, pending, |_, _| panic!("no owner")).unwrap();
        notifications
            .update(Some(8), pending, |peer, data| {
                sent.push((peer, data.to_vec()));
                Ok(())
            })
            .unwrap();
        assert_eq!(
            sent,
            [(7, ha_events::NOTIFY.to_vec()), (7, ha_events::NOTIFY.to_vec()), (8, ha_events::NOTIFY.to_vec())]
        );
    }

    struct ShortReads {
        bytes: Vec<u8>,
    }
    impl Namespace for ShortReads {
        fn read(&self, name: &str, offset: u32, buffer: &mut [u8]) -> Result<usize> {
            if name == "missing" {
                return Err(Error::NOT_FOUND);
            }
            let offset = offset as usize;
            let remaining = self.bytes.len().saturating_sub(offset);
            let count = remaining.min(buffer.len()).min(13);
            buffer[..count].copy_from_slice(&self.bytes[offset..offset + count]);
            Ok(count)
        }
        fn replace(&self, _: &str, _: &[u8]) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn bounded_read_handles_short_reads_and_exact_limits() {
        let storage = NamedDocuments { storage: ShortReads { bytes: vec![42; 65536] } };
        assert_eq!(storage.read_bounded("missing", 65536).unwrap(), None);
        assert_eq!(storage.read_bounded("grid", 65536).unwrap().unwrap().len(), 65536);
        assert!(matches!(storage.read_bounded("grid", 65535), Err(StorageError::TooLarge)));
        assert!(matches!(storage.read_bounded("grid", 0), Err(StorageError::TooLarge)));
    }

    #[test]
    fn connection_settings_read_the_ca_through_the_services_storage_adapter() {
        struct Settings;
        impl Store for Settings {
            type Error = Error;

            fn read_home_assistant(&self, output: &mut [u8]) -> Result<Option<usize>> {
                let data = br#"["https://ha.example","private-token"]"#;
                output[..data.len()].copy_from_slice(data);
                Ok(Some(data.len()))
            }

            fn write_home_assistant(&self, _: &[u8]) -> Result<()> {
                unreachable!()
            }
        }
        let certificate = b"-----BEGIN CERTIFICATE-----\nvalid\n-----END CERTIFICATE-----\n";
        let storage = NamedDocuments { storage: ShortReads { bytes: certificate.to_vec() } };
        let config = match service_settings::connection_config(&Settings, &storage) {
            Ok(Some(config)) => config,
            _ => panic!("connection configuration failed"),
        };
        assert_eq!(config.websocket_url, "https://ha.example/api/websocket");
        assert_eq!(config.ca.as_deref(), Some(&certificate[..]));

        let storage = NamedDocuments { storage: ShortReads { bytes: vec![b'x'; 8193] } };
        assert!(matches!(
            service_settings::connection_config(&Settings, &storage),
            Err(service_settings::ConnectionError::CertificateStorage(StorageError::TooLarge))
        ));
    }

    struct Mock {
        requests: Vec<Vec<u8>>,
        peers: Vec<u32>,
        replies: Vec<Vec<u8>>,
        next: usize,
        file: Option<Vec<u8>>,
        setting: Option<Vec<u8>>,
        released: bool,
        slept: bool,
        watched: Vec<u32>,
        watch_count: usize,
        unwatch_count: usize,
        watch_fail_at: Option<usize>,
        reply_fail_at: Option<usize>,
    }

    static MOCK: Mutex<Mock> = Mutex::new(Mock {
        requests: Vec::new(),
        peers: Vec::new(),
        replies: Vec::new(),
        next: 0,
        file: None,
        setting: None,
        released: false,
        slept: false,
        watched: Vec::new(),
        watch_count: 0,
        unwatch_count: 0,
        watch_fail_at: None,
        reply_fail_at: None,
    });
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static LIVE_NOTICES: Mutex<Vec<(u32, Vec<u8>)>> = Mutex::new(Vec::new());
    static HEADLESS_WAIT: Mutex<(bool, usize)> = Mutex::new((false, 0));
    struct WebSocketMock {
        enabled: bool,
        urls: Vec<Vec<u8>>,
        closes: usize,
        releases: usize,
        closed: bool,
        running: bool,
        stall_close: bool,
        poll_failure: bool,
    }
    static WEBSOCKET_MOCK: Mutex<WebSocketMock> = Mutex::new(WebSocketMock {
        enabled: false,
        urls: Vec::new(),
        closes: 0,
        releases: 0,
        closed: false,
        running: false,
        stall_close: false,
        poll_failure: false,
    });
    struct WebSocketScript {
        enabled: bool,
        incoming: alloc::collections::VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
        send_complete: bool,
        reply_commands: bool,
    }
    static WEBSOCKET_SCRIPT: Mutex<WebSocketScript> = Mutex::new(WebSocketScript {
        enabled: false,
        incoming: alloc::collections::VecDeque::new(),
        sent: Vec::new(),
        send_complete: false,
        reply_commands: false,
    });
    #[cfg(feature = "experimental-gallery")]
    static LARGE_GALLERY_REPLY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    #[cfg(feature = "experimental-gallery")]
    static BROWSE_FOLDER_REPLY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    #[cfg(feature = "experimental-gallery")]
    static EXTERNAL_GALLERY_URL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

    unsafe extern "C" fn ws_start(url: *const u8, len: u32, _: *const u8, ca_len: u32, _: u32) -> i32 {
        if ca_len != 0 {
            return -33;
        }
        let url = unsafe { core::slice::from_raw_parts(url, len as usize) };
        let mut state = WEBSOCKET_MOCK.lock().unwrap();
        state.urls.push(url.to_vec());
        state.closed = false;
        state.running = true;
        1
    }
    unsafe extern "C" fn ws_poll(_: u32, output: *mut raw::AsyncWebSocketInfo) -> i32 {
        let state = WEBSOCKET_MOCK.lock().unwrap();
        if state.poll_failure {
            return -9;
        }
        let script = WEBSOCKET_SCRIPT.lock().unwrap();
        unsafe {
            output.write(raw::AsyncWebSocketInfo {
                phase: if state.closed {
                    2
                } else if script.enabled {
                    1
                } else {
                    0
                },
                worker_running: u32::from(state.running),
                receive_length: if state.closed {
                    0
                } else {
                    script.incoming.front().map_or(0, |bytes| bytes.len() as u32)
                },
                send_phase: if script.send_complete { 2 } else { 0 },
                ..Default::default()
            });
        }
        0
    }
    unsafe extern "C" fn ws_send(_: u32, bytes: *const u8, len: u32, _: u32) -> i32 {
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        if !script.enabled || script.send_complete {
            return -33;
        }
        let payload = unsafe { core::slice::from_raw_parts(bytes, len as usize) };
        if script.reply_commands && payload.windows(b"\"call_service\"".len()).any(|part| part == b"\"call_service\"") {
            script.incoming.push_back(br#"{"type":"result","id":2,"success":true}"#.to_vec());
        }
        if script.reply_commands
            && payload.windows(b"\"energy/get_prefs\"".len()).any(|part| part == b"\"energy/get_prefs\"")
        {
            script.incoming.push_back(br#"{"type":"result","id":2,"success":true,"result":{"energy_sources":[{"type":"solar","stat_energy_from":"sensor.energy"}]}}"#.to_vec());
        }
        #[cfg(feature = "experimental-gallery")]
        if script.reply_commands
            && payload
                .windows(b"\"media_source/browse_media\"".len())
                .any(|part| part == b"\"media_source/browse_media\"")
        {
            if BROWSE_FOLDER_REPLY.load(core::sync::atomic::Ordering::SeqCst) {
                let text = core::str::from_utf8(payload).unwrap();
                let id: u64 = text
                    .split("\"id\":")
                    .nth(1)
                    .unwrap()
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                let children = if text.contains(r#""media_content_id":"""#) {
                    r#"{"media_content_id":"media-source://private-child","title":"Family","can_expand":true}"#
                } else {
                    ""
                };
                script.incoming.push_back(
                    alloc::format!(
                        r#"{{"type":"result","id":{id},"success":true,"result":{{"children":[{children}]}}}}"#
                    )
                    .into_bytes(),
                );
            } else if LARGE_GALLERY_REPLY.load(core::sync::atomic::Ordering::SeqCst) {
                let prefix = br#"{"type":"result","id":2,"success":true,"padding":""#;
                let suffix = br#"","result":{"children":[{"media_content_id":"media-source://private-image","title":"private.jpg","media_content_type":"image/jpeg","can_play":true}]}}"#;
                let mut reply = vec![b'x'; gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES];
                reply[..prefix.len()].copy_from_slice(prefix);
                let end = reply.len();
                reply[end - suffix.len()..].copy_from_slice(suffix);
                script.incoming.push_back(reply);
                script.incoming.push_back(br#"{"type":"event","id":9,"event":{"a":{}}}"#.to_vec());
            } else {
                script
                    .incoming
                    .push_back(br#"{"type":"result","id":2,"success":true,"result":{"children":[]}}"#.to_vec());
            }
        }
        #[cfg(feature = "experimental-gallery")]
        if script.reply_commands && payload.windows(b"\"get_states\"".len()).any(|part| part == b"\"get_states\"") {
            let text = core::str::from_utf8(payload).unwrap();
            let id: u64 = text
                .split("\"id\":")
                .nth(1)
                .unwrap()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let padding = "x".repeat(hati_core::ha::MAX_MESSAGE_BYTES + 100);
            script.incoming.push_back(alloc::format!(
                r#"{{"type":"result","id":{id},"success":true,"result":[{{"entity_id":"sensor.private","state":"secret","attributes":{{"padding":"{padding}"}}}},{{"entity_id":"binary_sensor.door","attributes":{{"friendly_name":"Door"}}}},{{"entity_id":"media_player.lounge","attributes":{{"friendly_name":"Lounge"}}}},{{"entity_id":"media_player.office"}},{{"entity_id":"camera.front","attributes":{{"friendly_name":"Front door"}}}},{{"entity_id":"camera.back"}},{{"entity_id":"switch.fan","attributes":{{"friendly_name":"Fan"}}}},{{"entity_id":"light.kitchen","attributes":{{"friendly_name":"Kitchen light"}}}},{{"entity_id":"climate.office","attributes":{{"friendly_name":"Office"}}}},{{"entity_id":"climate.bedroom"}}]}}"#
            ).into_bytes());
        }
        #[cfg(feature = "experimental-gallery")]
        if script.reply_commands
            && payload
                .windows(b"\"media_source/resolve_media\"".len())
                .any(|part| part == b"\"media_source/resolve_media\"")
        {
            let text = core::str::from_utf8(payload).unwrap();
            let id: u64 = text
                .split("\"id\":")
                .nth(1)
                .unwrap()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse()
                .unwrap();
            let url = if EXTERNAL_GALLERY_URL.load(core::sync::atomic::Ordering::SeqCst) {
                "https://cdn.example/media?signature=private"
            } else {
                "/media?signature=private"
            };
            script.incoming.push_back(
                alloc::format!(r#"{{"type":"result","id":{id},"success":true,"result":{{"url":"{url}"}}}}"#)
                    .into_bytes(),
            );
        }
        if script.reply_commands
            && payload
                .windows(b"\"recorder/statistics_during_period\"".len())
                .any(|part| part == b"\"recorder/statistics_during_period\"")
        {
            let text = core::str::from_utf8(payload).unwrap();
            let id: u64 = text
                .split("\"id\":")
                .nth(1)
                .unwrap()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse()
                .unwrap();
            script.incoming.push_back(alloc::format!(r#"{{"type":"result","id":{id},"success":true,"result":{{"sensor.energy":[{{"start":1704067200000,"change":1.5}}]}}}}"#).into_bytes());
        }
        if script.reply_commands
            && payload.windows(b"\"subscribe_entities\"".len()).any(|part| part == b"\"subscribe_entities\"")
        {
            script.incoming.push_back(br#"{"type":"result","id":2,"success":true}"#.to_vec());
            script
                .incoming
                .push_back(br#"{"type":"event","id":2,"event":{"a":{"sensor.room":{"s":"23","a":{}}}}}"#.to_vec());
        }
        if script.reply_commands
            && payload.windows(b"\"unsubscribe_events\"".len()).any(|part| part == b"\"unsubscribe_events\"")
        {
            script.incoming.push_back(br#"{"type":"result","id":3,"success":true}"#.to_vec());
        }
        script.sent.push(payload.to_vec());
        script.send_complete = true;
        0
    }
    unsafe extern "C" fn ws_take(_: u32) -> i32 {
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        if !script.send_complete {
            return -40;
        }
        script.send_complete = false;
        0
    }
    unsafe extern "C" fn ws_receive(_: u32, output: *mut u8, cap: u32) -> i32 {
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        let Some(bytes) = script.incoming.front() else { return -40 };
        if bytes.len() > cap as usize {
            return -37;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len());
        }
        let len = bytes.len() as i32;
        script.incoming.pop_front();
        len
    }
    unsafe extern "C" fn ws_close(_: u32) -> i32 {
        let mut state = WEBSOCKET_MOCK.lock().unwrap();
        state.closes += 1;
        state.closed = true;
        if !state.stall_close {
            state.running = false;
        }
        0
    }
    unsafe extern "C" fn ws_release(_: u32) -> i32 {
        WEBSOCKET_MOCK.lock().unwrap().releases += 1;
        0
    }
    static WEBSOCKET: raw::TextWebSocketV2 = raw::TextWebSocketV2 {
        version: 2,
        struct_size: core::mem::size_of::<raw::TextWebSocketV2>() as u32,
        start: ws_start,
        poll: ws_poll,
        send: ws_send,
        take_send_result: ws_take,
        receive: ws_receive,
        close: ws_close,
        release: ws_release,
    };
    unsafe extern "C" fn ws_start_exclusive(
        key: *const u8,
        key_len: u32,
        url: *const u8,
        len: u32,
        ca: *const u8,
        ca_len: u32,
        timeout: u32,
    ) -> i32 {
        if unsafe { core::slice::from_raw_parts(key, key_len as usize) } != b"hati.ha" {
            return -33;
        }
        unsafe { ws_start(url, len, ca, ca_len, timeout) }
    }
    static EXCLUSIVE_WEBSOCKET: raw::TextWebSocketV3 = raw::TextWebSocketV3 {
        base: raw::TextWebSocketV2 {
            version: 3,
            struct_size: core::mem::size_of::<raw::TextWebSocketV3>() as u32,
            start: ws_start,
            poll: ws_poll,
            send: ws_send,
            take_send_result: ws_take,
            receive: ws_receive,
            close: ws_close,
            release: ws_release,
        },
        start_exclusive: ws_start_exclusive,
    };
    #[cfg(feature = "experimental-gallery")]
    unsafe extern "C" fn ws_start_bounded(
        key: *const u8,
        key_len: u32,
        url: *const u8,
        len: u32,
        ca: *const u8,
        ca_len: u32,
        timeout: u32,
        capacity: u32,
    ) -> i32 {
        if capacity != hati_core::ha::MAX_MESSAGE_BYTES as u32 {
            return -33;
        }
        unsafe { ws_start_exclusive(key, key_len, url, len, ca, ca_len, timeout) }
    }
    #[cfg(feature = "experimental-gallery")]
    unsafe extern "C" fn ws_read_part(_: u32, offset: u32, output: *mut u8, cap: u32) -> i32 {
        let script = WEBSOCKET_SCRIPT.lock().unwrap();
        let Some(bytes) = script.incoming.front() else { return -40 };
        let Some(source) = bytes.get(offset as usize..) else { return -33 };
        let count = source.len().min(cap as usize);
        unsafe {
            core::ptr::copy_nonoverlapping(source.as_ptr(), output, count);
        }
        count as i32
    }
    #[cfg(feature = "experimental-gallery")]
    unsafe extern "C" fn ws_ack(_: u32) -> i32 {
        if WEBSOCKET_SCRIPT.lock().unwrap().incoming.pop_front().is_some() { 0 } else { -40 }
    }
    #[cfg(feature = "experimental-gallery")]
    unsafe extern "C" fn ws_resize(_: u32, _: u32) -> i32 {
        0
    }
    #[cfg(feature = "experimental-gallery")]
    static BOUNDED_WEBSOCKET: raw::TextWebSocketV5 = raw::TextWebSocketV5 {
        base: raw::TextWebSocketV4 {
            base: raw::TextWebSocketV3 {
                base: raw::TextWebSocketV2 {
                    version: 5,
                    struct_size: core::mem::size_of::<raw::TextWebSocketV5>() as u32,
                    start: ws_start,
                    poll: ws_poll,
                    send: ws_send,
                    take_send_result: ws_take,
                    receive: ws_receive,
                    close: ws_close,
                    release: ws_release,
                },
                start_exclusive: ws_start_exclusive,
            },
            start_bounded: ws_start_bounded,
            receive_part: ws_read_part,
            acknowledge: ws_ack,
        },
        resize_receive: ws_resize,
    };

    struct StreamMock {
        enabled: bool,
        url: Vec<u8>,
        offset: usize,
        releases: usize,
        gallery: bool,
        external: bool,
    }
    static STREAM_MOCK: Mutex<StreamMock> = Mutex::new(StreamMock {
        enabled: false,
        url: Vec::new(),
        offset: 0,
        releases: 0,
        gallery: false,
        external: false,
    });
    const SNAPSHOT_DATA: &[u8] = br#"{"entity_id":"sensor.room","state":"23","attributes":{}}"#;
    const GALLERY_DATA: &[u8] = b"\x89PNG\r\n\x1a\nmock";
    #[cfg(feature = "experimental-gallery")]
    static ENTITY_MOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    #[cfg(feature = "experimental-gallery")]
    static ENTITY_STARTS: Mutex<Vec<(bool, Vec<u8>, u32)>> = Mutex::new(Vec::new());
    #[cfg(feature = "experimental-gallery")]
    const ENTITY_EXTERNAL_DATA: &[u8] = br#"{"entity_id":"sensor.room","state":"23","attributes":{"entity_picture":"https://cdn.example/picture?signature=private"}}"#;

    unsafe extern "C" fn stream_start(
        url: *const u8,
        len: u32,
        token: *const u8,
        token_len: u32,
        _: *const u8,
        ca_len: u32,
        image: u32,
        limit: u32,
        timeout: u32,
    ) -> i32 {
        let mut state = STREAM_MOCK.lock().unwrap();
        #[cfg(feature = "experimental-gallery")]
        if ENTITY_MOCK.load(core::sync::atomic::Ordering::SeqCst) {
            let expected = if image == 0 { (32768, 30_000) } else { (gallery::MAX_IMAGE_ENTITY_BYTES as u32, 120_000) };
            if unsafe { core::slice::from_raw_parts(token, token_len as usize) } != b"token"
                || ca_len != 0
                || (limit, timeout) != expected
                || image > 1
                || (image == 1 && state.external)
            {
                return -33;
            }
            state.url = unsafe { core::slice::from_raw_parts(url, len as usize) }.to_vec();
            state.gallery = image == 1;
            state.offset = 0;
            ENTITY_STARTS.lock().unwrap().push((true, state.url.clone(), limit));
            return 1;
        }
        let expected =
            if state.gallery { (1, gallery::MAX_STREAMED_JPEG_BYTES as u32, 120_000) } else { (0, 32768, 30_000) };
        if state.external
            || unsafe { core::slice::from_raw_parts(token, token_len as usize) } != b"token"
            || ca_len != 0
            || (image, limit, timeout) != expected
        {
            return -33;
        }
        state.url = unsafe { core::slice::from_raw_parts(url, len as usize) }.to_vec();
        state.offset = 0;
        1
    }
    unsafe extern "C" fn stream_start_public(
        url: *const u8,
        len: u32,
        _: *const u8,
        ca_len: u32,
        image: u32,
        limit: u32,
        timeout: u32,
    ) -> i32 {
        let mut state = STREAM_MOCK.lock().unwrap();
        #[cfg(feature = "experimental-gallery")]
        if ENTITY_MOCK.load(core::sync::atomic::Ordering::SeqCst) {
            if !state.external
                || ca_len != 0
                || (image, limit, timeout) != (1, gallery::MAX_IMAGE_ENTITY_BYTES as u32, 120_000)
            {
                return -33;
            }
            state.url = unsafe { core::slice::from_raw_parts(url, len as usize) }.to_vec();
            state.gallery = true;
            state.offset = 0;
            ENTITY_STARTS.lock().unwrap().push((false, state.url.clone(), limit));
            return 1;
        }
        if !state.external
            || !state.gallery
            || ca_len != 0
            || (image, limit, timeout) != (1, gallery::MAX_STREAMED_JPEG_BYTES as u32, 120_000)
        {
            return -33;
        }
        state.url = unsafe { core::slice::from_raw_parts(url, len as usize) }.to_vec();
        state.offset = 0;
        1
    }
    unsafe extern "C" fn stream_poll(_: u32, output: *mut raw::StreamHttpInfo) -> i32 {
        let state = STREAM_MOCK.lock().unwrap();
        #[cfg(feature = "experimental-gallery")]
        let data = if ENTITY_MOCK.load(core::sync::atomic::Ordering::SeqCst) && !state.gallery && state.external {
            ENTITY_EXTERNAL_DATA
        } else if state.gallery {
            GALLERY_DATA
        } else {
            SNAPSHOT_DATA
        };
        #[cfg(not(feature = "experimental-gallery"))]
        let data = if state.gallery { GALLERY_DATA } else { SNAPSHOT_DATA };
        let remaining = data.len() - state.offset;
        unsafe {
            output.write(raw::StreamHttpInfo {
                phase: u32::from(remaining == 0),
                http_status: 200,
                available: remaining as u32,
                error: 0,
                worker_running: u32::from(remaining != 0),
            });
        }
        0
    }
    unsafe extern "C" fn stream_read(_: u32, output: *mut u8, cap: u32) -> i32 {
        let mut state = STREAM_MOCK.lock().unwrap();
        #[cfg(feature = "experimental-gallery")]
        let data = if ENTITY_MOCK.load(core::sync::atomic::Ordering::SeqCst) && !state.gallery && state.external {
            ENTITY_EXTERNAL_DATA
        } else if state.gallery {
            GALLERY_DATA
        } else {
            SNAPSHOT_DATA
        };
        #[cfg(not(feature = "experimental-gallery"))]
        let data = if state.gallery { GALLERY_DATA } else { SNAPSHOT_DATA };
        let count = (data.len() - state.offset).min(cap as usize);
        unsafe {
            core::ptr::copy_nonoverlapping(data.as_ptr().add(state.offset), output, count);
        }
        state.offset += count;
        count as i32
    }
    unsafe extern "C" fn stream_cancel(_: u32) -> i32 {
        0
    }
    unsafe extern "C" fn stream_release(_: u32) -> i32 {
        STREAM_MOCK.lock().unwrap().releases += 1;
        0
    }
    static STREAM_HTTP: raw::AuthenticatedGetV3 = raw::AuthenticatedGetV3 {
        version: 3,
        struct_size: core::mem::size_of::<raw::AuthenticatedGetV3>() as u32,
        start: stream_start,
        poll: stream_poll,
        read: stream_read,
        cancel: stream_cancel,
        release: stream_release,
    };
    static STREAM_PUBLIC_HTTP: raw::AuthenticatedGetV4 = raw::AuthenticatedGetV4 {
        base: raw::AuthenticatedGetV3 {
            version: 4,
            struct_size: core::mem::size_of::<raw::AuthenticatedGetV4>() as u32,
            start: stream_start,
            poll: stream_poll,
            read: stream_read,
            cancel: stream_cancel,
            release: stream_release,
        },
        start_public: stream_start_public,
    };

    unsafe extern "C" fn claim(_: *const u8, len: u32) -> i32 {
        if len == 4 { 17 } else { -33 }
    }
    unsafe extern "C" fn release(handle: u32) -> i32 {
        if handle != 17 {
            return -33;
        }
        MOCK.lock().unwrap().released = true;
        0
    }
    unsafe extern "C" fn read(handle: u32, _: *const u8, _: u32, offset: u32, out: *mut u8, cap: u32) -> i32 {
        if handle != 17 {
            return -33;
        }
        let state = MOCK.lock().unwrap();
        let Some(file) = &state.file else { return -5 };
        let offset = offset as usize;
        if offset > file.len() {
            return -33;
        }
        let count = (file.len() - offset).min(cap as usize).min(7);
        unsafe { core::ptr::copy_nonoverlapping(file.as_ptr().add(offset), out, count) };
        count as i32
    }
    unsafe extern "C" fn replace(handle: u32, _: *const u8, _: u32, data: *const u8, len: u32) -> i32 {
        if handle != 17 {
            return -33;
        }
        MOCK.lock().unwrap().file = Some(unsafe { core::slice::from_raw_parts(data, len as usize) }.to_vec());
        0
    }
    static STORAGE: raw::NamedStorageV1 = raw::NamedStorageV1 {
        version: 1,
        struct_size: core::mem::size_of::<raw::NamedStorageV1>() as u32,
        claim,
        release,
        read,
        replace,
    };
    unsafe extern "C" fn setting_read(handle: u32, name: *const u8, len: u32, out: *mut u8, cap: u32) -> i32 {
        if handle != 17 {
            return -33;
        }
        if unsafe { core::slice::from_raw_parts(name, len as usize) } == b"hati_admin_pin" {
            if cap < 4 {
                return -37;
            }
            unsafe { core::ptr::copy_nonoverlapping(b"0123".as_ptr(), out, 4) };
            return 4;
        }
        if unsafe { core::slice::from_raw_parts(name, len as usize) } == b"hati_admin_fingerprint" {
            if cap < 64 {
                return -37;
            }
            unsafe { core::ptr::write_bytes(out, b'a', 64) };
            return 64;
        }
        if len != 19 {
            return -33;
        }
        let state = MOCK.lock().unwrap();
        let Some(value) = &state.setting else { return -5 };
        if value.len() > cap as usize {
            return -37;
        }
        unsafe { core::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len()) };
        value.len() as i32
    }
    unsafe extern "C" fn setting_write(handle: u32, _: *const u8, len: u32, value: *const u8, value_len: u32) -> i32 {
        if handle != 17 || len != 19 {
            return -33;
        }
        MOCK.lock().unwrap().setting = Some(unsafe { core::slice::from_raw_parts(value, value_len as usize) }.to_vec());
        0
    }
    static SETTINGS: raw::NamedSettingsV1 = raw::NamedSettingsV1 {
        version: 1,
        struct_size: core::mem::size_of::<raw::NamedSettingsV1>() as u32,
        read: setting_read,
        write: setting_write,
    };
    unsafe extern "C" fn monotonic_ns() -> u64 {
        0
    }
    unsafe extern "C" fn sleep_ms(ms: u32) -> i32 {
        assert_eq!(ms, 30);
        MOCK.lock().unwrap().slept = true;
        -9
    }
    static CLOCK: raw::ClockV2 =
        raw::ClockV2 { version: 2, struct_size: core::mem::size_of::<raw::ClockV2>() as u32, monotonic_ns, sleep_ms };
    unsafe extern "C" fn publish(_: *const u8, len: u32, version: u32) -> i32 {
        if len == 27 && version == 1 { 0 } else { -33 }
    }
    unsafe extern "C" fn unpublish() -> i32 {
        0
    }
    unsafe extern "C" fn discover(_: *const u8, _: u32, _: u32, _: *mut u32) -> i32 {
        -36
    }
    unsafe extern "C" fn request(_: u32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn reply(_: u32, _: u32, data: *const u8, len: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        if state.reply_fail_at == Some(state.next) {
            return -36;
        }
        state.replies.push(unsafe { core::slice::from_raw_parts(data, len as usize) }.to_vec());
        0
    }
    unsafe extern "C" fn event(peer: u32, data: *const u8, length: u32) -> i32 {
        let data = unsafe { core::slice::from_raw_parts(data, length as usize) };
        LIVE_NOTICES.lock().unwrap().push((peer, data.to_vec()));
        0
    }
    unsafe extern "C" fn receive(info: *mut IpcMessage, data: *mut u8, cap: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        if state.next >= state.requests.len() {
            return -40;
        }
        let peer = state.peers.get(state.next).copied().unwrap_or(5);
        let frame = &state.requests[state.next];
        if frame.is_empty() {
            let Some(index) = state.watched.iter().position(|watched| *watched == peer) else { return -33 };
            state.watched.remove(index);
            unsafe {
                info.write(IpcMessage { kind: IPC_PEER_EXIT, peer, request_id: 0, status: -39, length: 0 });
            }
            state.next += 1;
            return 0;
        }
        if frame.len() > cap as usize {
            return -37;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(frame.as_ptr(), data, frame.len());
            info.write(IpcMessage {
                kind: IPC_REQUEST,
                peer,
                request_id: state.next as u32 + 1,
                status: 0,
                length: frame.len() as u32,
            });
        }
        state.next += 1;
        0
    }
    unsafe extern "C" fn cancel(_: u32) -> i32 {
        0
    }
    unsafe extern "C" fn watch(peer: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        if state.watch_fail_at == Some(state.next) {
            return -35;
        }
        if state.watched.contains(&peer) {
            return -35;
        }
        state.watched.push(peer);
        state.watch_count += 1;
        0
    }
    unsafe extern "C" fn unwatch(peer: u32) -> i32 {
        let mut state = MOCK.lock().unwrap();
        let Some(index) = state.watched.iter().position(|watched| *watched == peer) else { return -36 };
        state.watched.remove(index);
        state.unwatch_count += 1;
        0
    }
    static IPC: raw::IpcV2 = raw::IpcV2 {
        base: raw::IpcV1 {
            version: 2,
            struct_size: core::mem::size_of::<raw::IpcV2>() as u32,
            publish,
            unpublish,
            discover,
            request,
            reply,
            event,
            receive,
            cancel,
        },
        watch,
        unwatch,
    };
    unsafe extern "C" fn enable_event_wake() -> i32 {
        0
    }
    unsafe extern "C" fn wait_ready(timeout: u32) -> i32 {
        assert_eq!(timeout, 30);
        HEADLESS_WAIT.lock().unwrap().1 += 1;
        -9
    }
    static IPC_HEADLESS: raw::IpcV4 = raw::IpcV4 {
        base: raw::IpcV3 {
            base: raw::IpcV2 {
                base: raw::IpcV1 {
                    version: 4,
                    struct_size: core::mem::size_of::<raw::IpcV4>() as u32,
                    publish,
                    unpublish,
                    discover,
                    request,
                    reply,
                    event,
                    receive,
                    cancel,
                },
                watch,
                unwatch,
            },
            enable_event_wake,
        },
        wait_ready,
    };
    unsafe extern "C" fn interface(id: u32, version: u32, out: *mut *const c_void) -> i32 {
        if id == esp32os_app::CAP_AUTHENTICATED_GET && version == 4 && STREAM_MOCK.lock().unwrap().enabled {
            unsafe {
                out.write(core::ptr::from_ref(&STREAM_PUBLIC_HTTP).cast());
            }
            return 0;
        }
        if id == esp32os_app::CAP_AUTHENTICATED_GET && version == 3 && STREAM_MOCK.lock().unwrap().enabled {
            unsafe {
                out.write(core::ptr::from_ref(&STREAM_HTTP).cast());
            }
            return 0;
        }
        #[cfg(feature = "experimental-gallery")]
        if id == esp32os_app::CAP_TEXT_WEBSOCKET && version == 5 && WEBSOCKET_MOCK.lock().unwrap().enabled {
            unsafe {
                out.write(core::ptr::from_ref(&BOUNDED_WEBSOCKET).cast());
            }
            return 0;
        }
        if id == esp32os_app::CAP_TEXT_WEBSOCKET && matches!(version, 2 | 3) && WEBSOCKET_MOCK.lock().unwrap().enabled {
            let pointer = if version == 2 {
                core::ptr::from_ref(&WEBSOCKET).cast()
            } else {
                core::ptr::from_ref(&EXCLUSIVE_WEBSOCKET).cast()
            };
            unsafe {
                out.write(pointer);
            }
            return 0;
        }
        if id == esp32os_app::CAP_CLOCK && version == 2 {
            unsafe {
                out.write(core::ptr::from_ref(&CLOCK).cast());
            }
            return 0;
        }
        if id == esp32os_app::CAP_IPC && version == 4 && HEADLESS_WAIT.lock().unwrap().0 {
            unsafe {
                out.write(core::ptr::from_ref(&IPC_HEADLESS).cast());
            }
            return 0;
        }
        if id == esp32os_app::CAP_IPC && version == 2 {
            unsafe {
                out.write(core::ptr::from_ref(&IPC).cast());
            }
            return 0;
        }
        if version != 1 {
            return -34;
        }
        let pointer = match id {
            esp32os_app::CAP_NAMED_STORAGE => core::ptr::from_ref(&STORAGE).cast(),
            esp32os_app::CAP_NAMED_SETTINGS => core::ptr::from_ref(&SETTINGS).cast(),
            _ => return -34,
        };
        unsafe {
            out.write(pointer);
        }
        0
    }
    unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn redraw(_: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn app_event(_: u32, _: *mut raw::Event) -> i32 {
        -33
    }
    unsafe extern "C" fn file_read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn file_write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn alloc(_: u32) -> *mut c_void {
        core::ptr::null_mut()
    }
    unsafe extern "C" fn free(_: *mut c_void) -> i32 {
        0
    }
    unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 {
        0
    }
    unsafe extern "C" fn font_load(_: *const u8, _: u32, _: *mut *mut c_void) -> i32 {
        -33
    }
    unsafe extern "C" fn font_draw(_: *const c_void, _: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
        -33
    }
    unsafe extern "C" fn font_free(_: *mut c_void) {}

    fn token_frame(op: u8, token: u32) -> Vec<u8> {
        let mut frame = vec![1, op];
        frame.extend_from_slice(&token.to_le_bytes());
        frame
    }

    fn api() -> DiscoveryExtension {
        DiscoveryExtension {
            font: FontExtension {
                base: raw::Api {
                    abi_version: 1,
                    struct_size: core::mem::size_of::<DiscoveryExtension>() as u32,
                    window,
                    redraw,
                    rectangle,
                    text,
                    button,
                    event: app_event,
                    file_read,
                    file_write,
                    alloc,
                    free,
                    log,
                },
                font_load,
                font_draw,
                font_free,
            },
            get_interface: interface,
        }
    }

    #[cfg(not(feature = "experimental-rest-snapshot"))]
    #[test]
    fn disabled_snapshot_operations_return_unsupported() {
        let _test = TEST_LOCK.lock().unwrap();
        let mut start = vec![1, snapshot_wire::START];
        start.extend_from_slice(&1u64.to_le_bytes());
        start.push(11);
        start.extend_from_slice(b"sensor.room");
        let mut read = token_frame(snapshot_wire::READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                vec![1, desktop_lease::ACQUIRE],
                start,
                vec![1, snapshot_wire::STATUS],
                read,
                token_frame(snapshot_wire::RELEASE, 1),
            ],
            peers: Vec::new(),
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[0], desktop_lease::ACQUIRE).unwrap().0, 0);
        for (reply, op) in state.replies.iter().skip(1).zip([
            snapshot_wire::START,
            snapshot_wire::STATUS,
            snapshot_wire::READ,
            snapshot_wire::RELEASE,
        ]) {
            assert_eq!(document_wire::decode_response(reply, op), Some((Error::UNSUPPORTED.0, &[][..])));
        }
        assert_eq!(state.replies.len(), 5);
    }

    #[test]
    fn actual_app_handles_ipc_through_sdk_and_storage() {
        let _test = TEST_LOCK.lock().unwrap();
        let body = br#"[{"type":99}]"#;
        let mut begin = vec![1, 2, 0, 0];
        begin.extend_from_slice(&(body.len() as u32).to_le_bytes());
        let mut write = token_frame(4, 1);
        write.extend_from_slice(&0u32.to_le_bytes());
        write.extend_from_slice(body);
        let mut read = token_frame(3, 2);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        let mut set = vec![1, service_settings::SET_HOME_ASSISTANT];
        set.extend_from_slice(br#"{"home_assistant_url":"https://ha.test","home_assistant_token":"private-token"}"#);
        let mut update = vec![1, service_settings::SET_HOME_ASSISTANT];
        update.extend_from_slice(br#"{"home_assistant_url":"https://new.test"}"#);
        let mut verify = vec![1, admin_security::VERIFY, 1, 11, 0];
        verify.extend_from_slice(b"Bearer 0123");
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                begin,
                write,
                token_frame(5, 1),
                vec![1, 1, 0, 0],
                read,
                token_frame(6, 2),
                set,
                update,
                vec![1, service_settings::GET_HOME_ASSISTANT],
                vec![1, 2, 0, 0, 1, 0, 0, 0],
                vec![],
                vec![1, 2, 0, 0, 1, 0, 0, 0],
                token_frame(7, 4),
                vec![1, 2, 0, 0, 1, 0, 0, 0],
                vec![1, 2, 0, 0, 1, 0, 0, 0],
                token_frame(7, 6),
                vec![1, admin_security::PIN_REQUIRED],
                verify,
                vec![1, admin_security::FINGERPRINT],
            ],
            peers: Vec::new(),
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: Some(14),
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert!(state.released);
        assert!(state.slept);
        assert_eq!((state.watch_count, state.unwatch_count), (5, 4));
        assert!(state.watched.is_empty());
        assert_eq!(state.file.as_deref(), Some(body.as_slice()));
        assert_eq!(state.setting.as_deref(), Some(&br#"["https://new.test","private-token"]"#[..]));
        assert_eq!(state.replies.len(), 18);
        for (index, (reply, op)) in
            state.replies.iter().zip([2, 4, 5, 1, 3, 6, 33, 33, 32, 2, 2, 7, 2, 2, 7, 35, 34, 36]).enumerate()
        {
            let expected = if index == 12 { -35 } else { 0 };
            assert_eq!(document_wire::decode_response(reply, op).unwrap().0, expected);
        }
        assert_eq!(&document_wire::decode_response(&state.replies[4], 3).unwrap().1[1..], body);
        let response = document_wire::decode_response(&state.replies[8], 32).unwrap().1;
        assert!(!response.windows(b"private-token".len()).any(|part| part == b"private-token"));
        assert!(response.windows(b"https://new.test".len()).any(|part| part == b"https://new.test"));
        assert_eq!(document_wire::decode_response(&state.replies[15], 35).unwrap().1, &[1]);
        assert_eq!(document_wire::decode_response(&state.replies[16], 34).unwrap().1, &[0]);
        assert!(!state.replies[16].windows(4).any(|part| part == b"0123"));
        assert_eq!(document_wire::decode_response(&state.replies[17], 36).unwrap().1, &[b'a'; 64]);
    }

    #[test]
    fn desktop_lease_coexists_with_document_watches_and_recovers_from_failures() {
        let _test = TEST_LOCK.lock().unwrap();
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let release = vec![1, desktop_lease::RELEASE];
        let mut begin = vec![1, 2, 0, 0];
        begin.extend_from_slice(&1u32.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                begin.clone(),
                token_frame(7, 1),
                begin,
                acquire.clone(),
                vec![],
                acquire.clone(),
                release.clone(),
                vec![1, desktop_lease::ACQUIRE, 0],
                vec![],
                acquire.clone(),
                release.clone(),
                acquire.clone(),
                acquire.clone(),
                release.clone(),
                acquire.clone(),
                acquire.clone(),
                release.clone(),
            ],
            peers: vec![5, 5, 5, 5, 6, 6, 6, 6, 6, 5, 5, 6, 6, 5, 6, 6, 5, 6, 6],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: Some(17),
            reply_fail_at: Some(14),
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert!(state.released && state.watched.is_empty());
        assert_eq!((state.watch_count, state.unwatch_count), (6, 4));
        let expected = [
            (40, 0),
            (40, 0),
            (2, 0),
            (7, 0),
            (2, 0),
            (40, -35),
            (40, -35),
            (41, -36),
            (40, -33),
            (40, 0),
            (41, 0),
            (40, 0),
            (41, 0),
            (40, -35),
            (40, 0),
            (41, 0),
        ];
        assert_eq!(state.replies.len(), expected.len());
        for (frame, (op, code)) in state.replies.iter().zip(expected) {
            assert_eq!(document_wire::decode_response(frame, op).unwrap().0, code);
        }
    }

    #[test]
    fn live_watch_notifies_only_the_current_desktop_owner() {
        let _test = TEST_LOCK.lock().unwrap();
        LIVE_NOTICES.lock().unwrap().clear();
        let watch = vec![1, ha_events::WATCH];
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                watch.clone(),
                vec![1, desktop_lease::ACQUIRE],
                watch.clone(),
                watch.clone(),
                vec![1, desktop_lease::RELEASE],
                vec![1, desktop_lease::ACQUIRE],
                watch,
            ],
            peers: vec![5, 5, 6, 5, 5, 6, 6],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        let expected = [
            (ha_events::WATCH, Error::NO_PEER.0),
            (desktop_lease::ACQUIRE, 0),
            (ha_events::WATCH, Error::NO_PEER.0),
            (ha_events::WATCH, 0),
            (desktop_lease::RELEASE, 0),
            (desktop_lease::ACQUIRE, 0),
            (ha_events::WATCH, 0),
        ];
        assert_eq!(state.replies.len(), expected.len());
        for (frame, (op, code)) in state.replies.iter().zip(expected) {
            assert_eq!(document_wire::decode_response(frame, op).unwrap().0, code);
        }
        let notices = LIVE_NOTICES.lock().unwrap();
        assert_eq!(&*notices, &[(5, ha_events::NOTIFY.to_vec()), (6, ha_events::NOTIFY.to_vec())]);
    }

    #[test]
    fn services_uses_headless_wait_when_supported() {
        let _test = TEST_LOCK.lock().unwrap();
        *HEADLESS_WAIT.lock().unwrap() = (true, 0);
        LIVE_NOTICES.lock().unwrap().clear();
        *MOCK.lock().unwrap() = Mock {
            requests: vec![vec![1, desktop_lease::ACQUIRE], vec![1, ha_events::WATCH]],
            peers: vec![5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        assert_eq!(*HEADLESS_WAIT.lock().unwrap(), (true, 1));
        assert!(!MOCK.lock().unwrap().slept);
        assert_eq!(&*LIVE_NOTICES.lock().unwrap(), &[(5, ha_events::NOTIFY.to_vec())]);
        *HEADLESS_WAIT.lock().unwrap() = (false, 0);
    }

    #[test]
    fn failed_reacquire_reply_does_not_release_existing_lease() {
        let _test = TEST_LOCK.lock().unwrap();
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let release = vec![1, desktop_lease::RELEASE];
        *MOCK.lock().unwrap() = Mock {
            requests: vec![acquire.clone(), acquire.clone(), acquire.clone(), vec![], acquire, release],
            peers: vec![5, 5, 6, 5, 6, 6],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: Some(2),
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        let expected = [(40, 0), (40, -35), (40, 0), (41, 0)];
        assert_eq!(state.replies.len(), expected.len());
        for (frame, (op, code)) in state.replies.iter().zip(expected) {
            assert_eq!(document_wire::decode_response(frame, op).unwrap().0, code);
        }
        assert_eq!((state.watch_count, state.unwatch_count), (2, 1));
        assert!(state.released && state.watched.is_empty());
    }

    #[test]
    fn desktop_lease_drives_one_experimental_socket_and_restarts_on_settings_change() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let release = vec![1, desktop_lease::RELEASE];
        let mut settings = vec![1, service_settings::SET_HOME_ASSISTANT];
        settings.extend_from_slice(br#"{"home_assistant_url":"http://new.example","home_assistant_token":"token"}"#);
        *MOCK.lock().unwrap() = Mock {
            requests: vec![acquire.clone(), acquire.clone(), settings, vec![], acquire, release],
            peers: vec![5, 5, 6, 5, 6, 6],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://old.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let mut state = WEBSOCKET_MOCK.lock().unwrap();
        assert_eq!(
            state.urls,
            vec![
                b"http://old.example/api/websocket".to_vec(),
                b"http://new.example/api/websocket".to_vec(),
                b"http://new.example/api/websocket".to_vec(),
            ]
        );
        assert_eq!((state.closes, state.releases), (3, 3));
        state.enabled = false;
    }

    #[test]
    fn stalled_socket_cleanup_blocks_replacement_until_worker_exits() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: true,
            poll_failure: false,
        };
        *MOCK.lock().unwrap() = Mock {
            requests: Vec::new(),
            peers: Vec::new(),
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        let storage = app.claim_storage("hati").unwrap();
        let settings = AppSettings(storage.settings().unwrap());
        let documents = NamedDocuments { storage: &storage };
        let mut ha = HomeAssistant::default();
        ha.reconcile(&app, &settings, &documents, Some(5), 0).unwrap();
        ha.reconcile(&app, &settings, &documents, Some(6), 1).unwrap();
        ha.reconcile(&app, &settings, &documents, Some(6), 6_000_000_000).unwrap();
        {
            let mut socket = WEBSOCKET_MOCK.lock().unwrap();
            assert_eq!(socket.urls.len(), 1);
            assert_eq!(socket.releases, 0);
            socket.running = false;
            socket.stall_close = false;
        }
        ha.reconcile(&app, &settings, &documents, Some(6), 6_000_000_001).unwrap();
        ha.reconcile(&app, &settings, &documents, None, 6_000_000_002).unwrap();
        let mut socket = WEBSOCKET_MOCK.lock().unwrap();
        assert_eq!(socket.urls.len(), 2);
        assert_eq!(socket.releases, 2);
        socket.enabled = false;
    }

    #[test]
    fn failed_session_retries_after_delay_without_overlapping_sockets() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *MOCK.lock().unwrap() = Mock {
            requests: Vec::new(),
            peers: Vec::new(),
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        let storage = app.claim_storage("hati").unwrap();
        let settings = AppSettings(storage.settings().unwrap());
        let documents = NamedDocuments { storage: &storage };
        let mut ha = HomeAssistant::default();
        ha.reconcile(&app, &settings, &documents, Some(5), 0).unwrap();
        WEBSOCKET_MOCK.lock().unwrap().poll_failure = true;
        ha.reconcile(&app, &settings, &documents, Some(5), 1).unwrap();
        WEBSOCKET_MOCK.lock().unwrap().poll_failure = false;
        ha.reconcile(&app, &settings, &documents, Some(5), 2).unwrap();
        assert_eq!(WEBSOCKET_MOCK.lock().unwrap().urls.len(), 1);
        ha.reconcile(&app, &settings, &documents, Some(5), 5_000_000_001).unwrap();
        ha.reconcile(&app, &settings, &documents, None, 5_000_000_002).unwrap();
        let mut socket = WEBSOCKET_MOCK.lock().unwrap();
        assert_eq!(socket.urls.len(), 2);
        assert_eq!((socket.closes, socket.releases), (2, 2));
        socket.enabled = false;
    }

    #[test]
    fn services_delivers_handshake_messages_to_only_the_desktop_owner() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        let event = br#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"sensor.room","new_state":null}}}"#;
        let next_event = br#"{"type":"pong","id":9}"#;
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
                event.to_vec(),
                next_event.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: false,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let status = vec![1, ha_events::STATUS];
        let mut read = vec![1, ha_events::READ];
        read.extend_from_slice(&1u32.to_le_bytes());
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&(ha_events::MAX_CHUNK as u16).to_le_bytes());
        let mut ack = vec![1, ha_events::ACK];
        ack.extend_from_slice(&1u32.to_le_bytes());
        let mut next_read = vec![1, ha_events::READ];
        next_read.extend_from_slice(&2u32.to_le_bytes());
        next_read.extend_from_slice(&0u32.to_le_bytes());
        next_read.extend_from_slice(&(ha_events::MAX_CHUNK as u16).to_le_bytes());
        let mut next_ack = vec![1, ha_events::ACK];
        next_ack.extend_from_slice(&2u32.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                status.clone(),
                status.clone(),
                read,
                ack,
                status.clone(),
                next_read,
                next_ack,
                status,
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], ha_events::STATUS).unwrap().0, -36);
        let (code, body) = document_wire::decode_response(&state.replies[6], ha_events::STATUS).unwrap();
        assert_eq!(code, 0);
        assert_eq!(body[0], 2);
        assert_eq!(u64::from_le_bytes(body[1..9].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(body[9..13].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(body[13..17].try_into().unwrap()) as usize, event.len());
        let (code, body) = document_wire::decode_response(&state.replies[7], ha_events::READ).unwrap();
        assert_eq!(code, 0);
        assert_eq!(u32::from_le_bytes(body[..4].try_into().unwrap()) as usize, event.len());
        assert_eq!(&body[4..], event);
        assert_eq!(document_wire::decode_response(&state.replies[8], ha_events::ACK).unwrap().0, 0);
        let (_, body) = document_wire::decode_response(&state.replies[9], ha_events::STATUS).unwrap();
        assert_eq!(u32::from_le_bytes(body[9..13].try_into().unwrap()), 2);
        let (code, body) = document_wire::decode_response(&state.replies[10], ha_events::READ).unwrap();
        assert_eq!(code, 0);
        assert_eq!(&body[4..], next_event);
        assert_eq!(document_wire::decode_response(&state.replies[11], ha_events::ACK).unwrap().0, 0);
        let (_, body) = document_wire::decode_response(&state.replies[12], ha_events::STATUS).unwrap();
        assert_eq!(&body[9..17], &[0; 8]);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 2);
        assert!(script.incoming.is_empty());
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[test]
    fn services_queues_owner_commands_and_delivers_the_ha_result() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = ha_commands::encode(
            1,
            "light.room",
            &hati_core::ha::Command::Light(hati_core::ha::LightCommand::TurnOn),
            &mut frame,
        )
        .unwrap();
        let command = frame[..size].to_vec();
        let mut stale_command = command.clone();
        stale_command[4..12].copy_from_slice(&2u64.to_le_bytes());
        let status = vec![1, ha_events::STATUS];
        let mut read = vec![1, ha_events::READ];
        read.extend_from_slice(&1u32.to_le_bytes());
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&(ha_events::MAX_CHUNK as u16).to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                command.clone(),
                stale_command,
                command,
                status.clone(),
                status,
                read,
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], ha_commands::SEND).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[6], ha_commands::SEND).unwrap().0, -36);
        let (code, body) = document_wire::decode_response(&state.replies[7], ha_commands::SEND).unwrap();
        assert_eq!(code, 0);
        assert_eq!(u64::from_le_bytes(body.try_into().unwrap()), 2);
        let (_, body) = document_wire::decode_response(&state.replies[10], ha_events::READ).unwrap();
        assert_eq!(&body[4..], br#"{"type":"result","id":2,"success":true}"#);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 3);
        assert!(script.sent[2].windows(b"\"call_service\"".len()).any(|part| part == b"\"call_service\""));
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[test]
    fn services_queues_owner_energy_preferences_for_current_epoch() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = ha_energy::encode(1, &ha_energy::Request::Preferences, &mut frame).unwrap();
        let request = frame[..size].to_vec();
        let mut stale = request.clone();
        stale[2..10].copy_from_slice(&2u64.to_le_bytes());
        let size = ha_energy::encode(
            1,
            &ha_energy::Request::Statistics {
                statistic: "sensor.energy",
                start: "2024-01-01T00:00:00Z",
                end: "2024-01-02T00:00:00Z",
            },
            &mut frame,
        )
        .unwrap();
        let mut invalid = frame[..size].to_vec();
        invalid[10] = 2;
        let mut read = token_frame(ha_events::READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                request.clone(),
                stale,
                invalid,
                request,
                vec![1, ha_events::STATUS],
                vec![1, ha_events::STATUS],
                read,
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], ha_energy::SEND).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[6], ha_energy::SEND).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[7], ha_energy::SEND).unwrap().0, -33);
        let (code, body) = document_wire::decode_response(&state.replies[8], ha_energy::SEND).unwrap();
        assert_eq!((code, body), (0, &2u64.to_le_bytes()[..]));
        let (code, body) = document_wire::decode_response(&state.replies[11], ha_events::READ).unwrap();
        assert_eq!(code, 0);
        assert_eq!(&body[4..], br#"{"type":"result","id":2,"success":true,"result":{"energy_sources":[{"type":"solar","stat_energy_from":"sensor.energy"}]}}"#);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 3);
        assert!(script.sent[2].windows(b"energy/get_prefs".len()).any(|part| part == b"energy/get_prefs"));
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(not(feature = "experimental-gallery"))]
    #[test]
    fn media_requests_are_disabled_by_default() {
        let _test = TEST_LOCK.lock().unwrap();
        let mut frame = [0; document_wire::MAX_FRAME];
        let size =
            hati_core::gallery::encode_media(1, hati_core::gallery::MediaRequest::Browse, "", &mut frame).unwrap();
        *MOCK.lock().unwrap() = Mock {
            requests: vec![frame[..size].to_vec()],
            peers: vec![5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: None,
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(
            document_wire::decode_response(&state.replies[0], hati_core::gallery::MEDIA_SEND),
            Some((Error::UNSUPPORTED.0, &[][..]))
        );
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn services_rejects_raw_media_requests_from_desktop() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size =
            gallery::encode_media(1, gallery::MediaRequest::Browse, "media-source://media_source/local", &mut frame)
                .unwrap();
        let request = frame[..size].to_vec();
        let mut stale = request.clone();
        stale[2..10].copy_from_slice(&2u64.to_le_bytes());
        let mut invalid = request.clone();
        invalid[10] = 2;
        let mut read = token_frame(ha_events::READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                request.clone(),
                stale,
                invalid,
                request,
                vec![1, ha_events::STATUS],
                vec![1, ha_events::STATUS],
                read,
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], gallery::MEDIA_SEND).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[6], gallery::MEDIA_SEND).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[7], gallery::MEDIA_SEND).unwrap().0, -33);
        assert_eq!(
            document_wire::decode_response(&state.replies[8], gallery::MEDIA_SEND).unwrap(),
            (Error::UNSUPPORTED.0, &[][..])
        );
        assert_ne!(document_wire::decode_response(&state.replies[11], ha_events::READ).unwrap().0, 0);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 2);
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn gallery_cannot_read_raw_media_responses() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = gallery::encode_media(1, gallery::MediaRequest::Browse, "", &mut frame).unwrap();
        let request = frame[..size].to_vec();
        let mut read = token_frame(gallery::MEDIA_READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                vec![1, gallery::MEDIA_ACQUIRE],
                request,
                vec![1, gallery::MEDIA_STATUS],
                vec![1, gallery::MEDIA_STATUS],
                read,
                vec![1, ha_events::STATUS],
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], gallery::MEDIA_ACQUIRE).unwrap().0, 0);
        assert_eq!(
            document_wire::decode_response(&state.replies[6], gallery::MEDIA_SEND).unwrap().0,
            Error::UNSUPPORTED.0
        );
        assert_ne!(document_wire::decode_response(&state.replies[9], gallery::MEDIA_READ).unwrap().0, 0);
        let (code, body) = document_wire::decode_response(&state.replies[10], ha_events::STATUS).unwrap();
        assert_eq!(code, 0);
        assert_eq!(&body[9..17], &[0; 8]);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 2);
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn disabled_media_requests_cannot_expose_large_raw_responses() {
        let _test = TEST_LOCK.lock().unwrap();
        LARGE_GALLERY_REPLY.store(true, core::sync::atomic::Ordering::SeqCst);
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = gallery::encode_media(1, gallery::MediaRequest::Browse, "", &mut frame).unwrap();
        let mut read = token_frame(gallery::MEDIA_READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        let mut tail = token_frame(gallery::MEDIA_READ, 1);
        tail.extend_from_slice(&((gallery::MAX_MEDIA_BROWSE_MESSAGE_BYTES - 4) as u32).to_le_bytes());
        tail.extend_from_slice(&8u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                vec![1, gallery::MEDIA_ACQUIRE],
                frame[..size].to_vec(),
                vec![1, gallery::MEDIA_STATUS],
                vec![1, gallery::MEDIA_STATUS],
                read,
                tail,
                vec![1, ha_events::STATUS],
                token_frame(gallery::MEDIA_ACK, 1),
                vec![1, ha_events::STATUS],
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 5, 6, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        let (_, status) = document_wire::decode_response(&state.replies[8], gallery::MEDIA_STATUS).unwrap();
        assert_eq!(u32::from_le_bytes(status[13..17].try_into().unwrap()), 0);
        assert_eq!(
            document_wire::decode_response(&state.replies[6], gallery::MEDIA_SEND).unwrap().0,
            Error::UNSUPPORTED.0
        );
        assert_ne!(document_wire::decode_response(&state.replies[9], gallery::MEDIA_READ).unwrap().0, 0);
        assert_ne!(document_wire::decode_response(&state.replies[10], gallery::MEDIA_READ).unwrap().0, 0);
        let (_, desktop_before) = document_wire::decode_response(&state.replies[11], ha_events::STATUS).unwrap();
        assert_eq!(&desktop_before[9..17], &[0; 8]);
        assert_ne!(document_wire::decode_response(&state.replies[12], gallery::MEDIA_ACK).unwrap().0, 0);
        let (_, desktop_after) = document_wire::decode_response(&state.replies[13], ha_events::STATUS).unwrap();
        assert_eq!(&desktop_after[9..17], &[0; 8]);
        drop(state);
        LARGE_GALLERY_REPLY.store(false, core::sync::atomic::Ordering::SeqCst);
        WEBSOCKET_SCRIPT.lock().unwrap().enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn standalone_gallery_session_does_not_expose_raw_media() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, gallery::MEDIA_ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = gallery::encode_media(1, gallery::MediaRequest::Browse, "", &mut frame).unwrap();
        let browse = frame[..size].to_vec();
        let size =
            gallery::encode_media(1, gallery::MediaRequest::Resolve, "media-source://photo", &mut frame).unwrap();
        let mut read = token_frame(gallery::MEDIA_READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                browse,
                frame[..size].to_vec(),
                vec![1, gallery::MEDIA_STATUS],
                vec![1, gallery::MEDIA_STATUS],
                read,
                vec![],
            ],
            peers: vec![6; 11],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(
            document_wire::decode_response(&state.replies[5], gallery::MEDIA_SEND).unwrap().0,
            Error::UNSUPPORTED.0
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[6], gallery::MEDIA_SEND).unwrap().0,
            Error::UNSUPPORTED.0
        );
        assert_ne!(document_wire::decode_response(&state.replies[9], gallery::MEDIA_READ).unwrap().0, 0);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 2);
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn catalog_consumes_large_browse_inside_services_and_exposes_only_count() {
        let _test = TEST_LOCK.lock().unwrap();
        LARGE_GALLERY_REPLY.store(true, core::sync::atomic::Ordering::SeqCst);
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, gallery::MEDIA_ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = gallery::encode_catalog_start(1, "media-source://private", &mut frame).unwrap();
        let start = frame[..size].to_vec();
        let size = gallery::encode_catalog_start(2, "media-source://private", &mut frame).unwrap();
        let stale_start = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STATUS, 1, 1, &mut frame).unwrap();
        let status = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STOP, 1, 1, &mut frame).unwrap();
        let stop = frame[..size].to_vec();
        let size = gallery::encode_catalog_directory(gallery::CATALOG_CHILD, 1, 1, 0, 0, &mut frame).unwrap();
        let child = frame[..size].to_vec();
        let malformed_child = frame[..size - 1].to_vec();
        let size = gallery::encode_catalog_directory(gallery::CATALOG_CHILD, 2, 1, 0, 0, &mut frame).unwrap();
        let stale_child = frame[..size].to_vec();
        let size = gallery::encode_catalog_directory(gallery::CATALOG_REBASE, 1, 1, 1, 0, &mut frame).unwrap();
        let invalid_rebase = frame[..size].to_vec();
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                stale_start,
                start.clone(),
                start,
                status.clone(),
                status.clone(),
                status.clone(),
                status.clone(),
                status.clone(),
                child.clone(),
                child,
                stale_child,
                malformed_child,
                invalid_rebase,
                stop,
                status,
                vec![],
            ],
            peers: vec![6, 6, 6, 6, 6, 6, 7, 6, 7, 6, 6, 6, 6, 6, 7, 6, 6, 6, 6, 6, 6],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(
            document_wire::decode_response(&state.replies[5], gallery::CATALOG_START).unwrap().0,
            Error::NO_PEER.0
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[6], gallery::CATALOG_START).unwrap().0,
            Error::NO_PEER.0
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[7], gallery::CATALOG_START).unwrap(),
            (0, &1u32.to_le_bytes()[..])
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[8], gallery::CATALOG_STATUS).unwrap().0,
            Error::NO_PEER.0
        );
        assert!(
            state.replies[9..13].iter().any(|reply| document_wire::decode_response(reply, gallery::CATALOG_STATUS)
                == Some((0, &[1, 1, 0, 0, 0][..])))
        );
        assert_eq!(document_wire::decode_response(&state.replies[13], gallery::CATALOG_CHILD), Some((0, &[][..])));
        assert_eq!(
            document_wire::decode_response(&state.replies[14], gallery::CATALOG_CHILD),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[15], gallery::CATALOG_CHILD),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[16], gallery::CATALOG_CHILD),
            Some((Error::INVALID.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[17], gallery::CATALOG_REBASE),
            Some((Error::INVALID.0, &[][..]))
        );
        assert_eq!(document_wire::decode_response(&state.replies[18], gallery::CATALOG_STOP).unwrap().0, 0);
        assert_eq!(
            document_wire::decode_response(&state.replies[19], gallery::CATALOG_STATUS).unwrap().0,
            Error::NO_PEER.0
        );
        assert!(state.replies.iter().all(|reply| {
            !reply.windows(b"media-source://private".len()).any(|part| part == b"media-source://private")
        }));
        drop(state);
        LARGE_GALLERY_REPLY.store(false, core::sync::atomic::Ordering::SeqCst);
        WEBSOCKET_SCRIPT.lock().unwrap().enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn camera_catalog_uses_shared_socket_and_exposes_only_owner_camera_ids() {
        check_entity_catalog(
            gallery::CATALOG_CAMERA_START,
            [b"camera.front", b"camera.back"],
            [b"Front door", b"camera.back"],
        );
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn switch_catalog_uses_shared_socket_and_exposes_only_owner_switch_and_light_ids() {
        check_entity_catalog(
            gallery::CATALOG_SWITCH_START,
            [b"switch.fan", b"light.kitchen"],
            [b"Fan", b"Kitchen light"],
        );
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn climate_catalog_uses_shared_socket_and_scopes_names_and_ids_to_the_owner() {
        check_entity_catalog(
            gallery::CATALOG_CLIMATE_START,
            [b"climate.office", b"climate.bedroom"],
            [b"Office", b"climate.bedroom"],
        );
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn sensor_catalog_uses_shared_socket_and_scopes_names_and_ids_to_the_owner() {
        check_entity_catalog(
            gallery::CATALOG_SENSOR_START,
            [b"sensor.private", b"binary_sensor.door"],
            [b"sensor.private", b"Door"],
        );
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn media_player_catalog_uses_shared_socket_and_scopes_names_and_ids_to_the_owner() {
        check_entity_catalog(
            gallery::CATALOG_MEDIA_PLAYER_START,
            [b"media_player.lounge", b"media_player.office"],
            [b"Lounge", b"media_player.office"],
        );
    }

    #[cfg(feature = "experimental-gallery")]
    fn check_entity_catalog(op: u8, expected: [&[u8]; 2], names: [&[u8]; 2]) {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, gallery::MEDIA_ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = gallery::encode_catalog_start_op(op, 1, "", &mut frame).unwrap();
        let start = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STATUS, 1, 1, &mut frame).unwrap();
        let status = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_IMAGE_TITLE, 1, 1, 0, &mut frame).unwrap();
        let first = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_IMAGE_TITLE, 1, 1, 1, &mut frame).unwrap();
        let second = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_ENTITY_NAME, 1, 1, 0, &mut frame).unwrap();
        let first_name = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_ENTITY_NAME, 1, 1, 1, &mut frame).unwrap();
        let second_name = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_ENTITY_NAME, 2, 1, 0, &mut frame).unwrap();
        let stale_name = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STOP, 1, 1, &mut frame).unwrap();
        let stop = frame[..size].to_vec();
        let mut requests =
            vec![acquire.clone(), acquire.clone(), acquire.clone(), acquire.clone(), acquire, start.clone(), start];
        requests.extend(core::iter::repeat(status).take(16));
        requests.extend([
            first.clone(),
            first,
            second,
            first_name.clone(),
            first_name,
            second_name,
            stale_name,
            stop,
            vec![],
        ]);
        let mut peers = vec![6, 6, 6, 6, 6, 7, 6];
        peers.extend(core::iter::repeat(6).take(16));
        peers.extend([7, 6, 6, 7, 6, 6, 6, 6, 6]);
        *MOCK.lock().unwrap() = Mock {
            requests,
            peers,
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], op).unwrap().0, Error::NO_PEER.0);
        assert_eq!(document_wire::decode_response(&state.replies[6], op).unwrap(), (0, &1u32.to_le_bytes()[..]));
        assert!(
            state.replies[7..23].iter().any(|reply| document_wire::decode_response(reply, gallery::CATALOG_STATUS)
                == Some((0, &[1, 2, 0, 0, 0][..]))),
            "statuses: {:?}, queued lengths: {:?}",
            state.replies[7..23]
                .iter()
                .map(|reply| document_wire::decode_response(reply, gallery::CATALOG_STATUS))
                .collect::<Vec<_>>(),
            WEBSOCKET_SCRIPT.lock().unwrap().incoming.iter().map(Vec::len).collect::<Vec<_>>()
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[23], gallery::CATALOG_IMAGE_TITLE),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[24], gallery::CATALOG_IMAGE_TITLE),
            Some((0, expected[0]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[25], gallery::CATALOG_IMAGE_TITLE),
            Some((0, expected[1]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[26], gallery::CATALOG_ENTITY_NAME),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[27], gallery::CATALOG_ENTITY_NAME),
            Some((0, names[0]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[28], gallery::CATALOG_ENTITY_NAME),
            Some((0, names[1]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[29], gallery::CATALOG_ENTITY_NAME),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(document_wire::decode_response(&state.replies[30], gallery::CATALOG_STOP).unwrap().0, 0);
        assert!(state.replies.iter().all(|reply| !reply.windows(b"secret".len()).any(|part| part == b"secret")));
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(
            script
                .sent
                .iter()
                .filter(|message| message.windows(b"get_states".len()).any(|part| part == b"get_states"))
                .count(),
            1
        );
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn browser_ipc_loads_only_requested_folders_and_keeps_ids_private() {
        let _test = TEST_LOCK.lock().unwrap();
        BROWSE_FOLDER_REPLY.store(true, core::sync::atomic::Ordering::SeqCst);
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let mut frame = [0; document_wire::MAX_FRAME];
        let size =
            gallery::encode_catalog_start_op(gallery::CATALOG_BROWSE_START, 1, "media-source://", &mut frame).unwrap();
        let start = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STATUS, 1, 1, &mut frame).unwrap();
        let status = frame[..size].to_vec();
        let size = gallery::encode_catalog_directory(gallery::CATALOG_CHILD, 1, 1, 0, 0, &mut frame).unwrap();
        let child = frame[..size].to_vec();
        let size = gallery::encode_catalog_directory(gallery::CATALOG_ENTER, 1, 1, 1, 0, &mut frame).unwrap();
        let enter = frame[..size].to_vec();
        let size = gallery::encode_catalog_directory(gallery::CATALOG_UP, 1, 1, 0, 0, &mut frame).unwrap();
        let up = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STOP, 1, 1, &mut frame).unwrap();
        let stop = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_LOCATION, 1, 1, &mut frame).unwrap();
        let location = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_LOCATION, 2, 1, &mut frame).unwrap();
        let stale_location = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_LOCATION, 1, 2, &mut frame).unwrap();
        let invalid_location = frame[..size].to_vec();
        let mut requests = vec![vec![1, gallery::MEDIA_ACQUIRE]; 5];
        requests.push(start);
        requests.extend(vec![status.clone(); 8]);
        let root_location = requests.len();
        requests.push(location.clone());
        let foreign_location = requests.len();
        requests.push(location.clone());
        let stale_location_index = requests.len();
        requests.push(stale_location);
        let invalid_location_index = requests.len();
        requests.push(invalid_location);
        let malformed_location = requests.len();
        requests.push(location[..location.len() - 1].to_vec());
        let root_child = requests.len();
        requests.push(child.clone());
        let foreign_enter = requests.len();
        requests.push(enter.clone());
        let owner_enter = requests.len();
        requests.push(enter);
        requests.extend(vec![status.clone(); 8]);
        let child_location = requests.len();
        requests.push(location.clone());
        let empty_child = requests.len();
        requests.push(child.clone());
        let owner_up = requests.len();
        requests.push(up);
        requests.extend(vec![status; 8]);
        let restored_location = requests.len();
        requests.push(location.clone());
        let restored_child = requests.len();
        requests.push(child);
        requests.push(stop);
        let stopped_location = requests.len();
        requests.push(location);
        requests.push(vec![]);
        let mut peers = vec![6; requests.len()];
        peers[foreign_enter] = 7;
        peers[foreign_location] = 7;
        *MOCK.lock().unwrap() = Mock {
            requests,
            peers,
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(
            document_wire::decode_response(&state.replies[root_location], gallery::CATALOG_LOCATION),
            Some((0, &b"media-source://"[..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[foreign_location], gallery::CATALOG_LOCATION),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[stale_location_index], gallery::CATALOG_LOCATION),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[invalid_location_index], gallery::CATALOG_LOCATION),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[malformed_location], gallery::CATALOG_LOCATION),
            Some((Error::INVALID.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[child_location], gallery::CATALOG_LOCATION),
            Some((0, &b"media-source://private-child"[..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[restored_location], gallery::CATALOG_LOCATION),
            Some((0, &b"media-source://"[..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[stopped_location], gallery::CATALOG_LOCATION),
            Some((Error::NO_PEER.0, &[][..]))
        );
        let expected = &[1, 0, 0, 0, b'F', b'a', b'm', b'i', b'l', b'y'][..];
        assert_eq!(
            document_wire::decode_response(&state.replies[root_child], gallery::CATALOG_CHILD),
            Some((0, expected))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[foreign_enter], gallery::CATALOG_ENTER),
            Some((Error::NO_PEER.0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[owner_enter], gallery::CATALOG_ENTER),
            Some((0, &[][..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[empty_child], gallery::CATALOG_CHILD),
            Some((0, &[][..]))
        );
        assert_eq!(document_wire::decode_response(&state.replies[owner_up], gallery::CATALOG_UP), Some((0, &[][..])));
        assert_eq!(
            document_wire::decode_response(&state.replies[restored_child], gallery::CATALOG_CHILD),
            Some((0, expected))
        );
        assert!(
            state
                .replies
                .iter()
                .enumerate()
                .filter(|(index, _)| ![root_location, child_location, restored_location].contains(index))
                .all(|(_, reply)| !reply
                    .windows(b"media-source://private".len())
                    .any(|part| part == b"media-source://private"))
        );
        drop(state);
        let script = WEBSOCKET_SCRIPT.lock().unwrap();
        let requests: Vec<_> = script
            .sent
            .iter()
            .filter_map(|bytes| {
                let text = core::str::from_utf8(bytes).ok()?;
                text.contains(r#""media_source/browse_media""#).then_some(text)
            })
            .collect();
        assert_eq!(requests.len(), 3);
        assert!(requests[0].contains(r#""media_content_id":"""#));
        assert!(requests[1].contains(r#""media_content_id":"media-source://private-child""#));
        assert!(requests[2].contains(r#""media_content_id":"""#));
        drop(script);
        BROWSE_FOLDER_REPLY.store(false, core::sync::atomic::Ordering::SeqCst);
        WEBSOCKET_SCRIPT.lock().unwrap().enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn catalog_fetch_resolves_and_streams_without_exposing_private_url() {
        let _test = TEST_LOCK.lock().unwrap();
        for external in [false, true] {
            run_gallery_fetch(external);
        }
    }

    #[cfg(feature = "experimental-gallery")]
    #[test]
    fn entity_fetch_authenticates_only_same_origin_and_hides_metadata() {
        let _test = TEST_LOCK.lock().unwrap();
        for external in [false, true] {
            ENTITY_MOCK.store(true, core::sync::atomic::Ordering::SeqCst);
            ENTITY_STARTS.lock().unwrap().clear();
            *STREAM_MOCK.lock().unwrap() =
                StreamMock { enabled: true, url: Vec::new(), offset: 0, releases: 0, gallery: false, external };
            *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
                enabled: true,
                urls: Vec::new(),
                closes: 0,
                releases: 0,
                closed: false,
                running: false,
                stall_close: false,
                poll_failure: false,
            };
            *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
                enabled: true,
                incoming: alloc::collections::VecDeque::from(vec![
                    br#"{"type":"auth_required"}"#.to_vec(),
                    br#"{"type":"auth_ok"}"#.to_vec(),
                    br#"{"type":"result","id":1,"success":true}"#.to_vec(),
                ]),
                sent: Vec::new(),
                send_complete: false,
                reply_commands: true,
            };
            let mut frame = [0; document_wire::MAX_FRAME];
            let size = gallery::encode_entity_fetch_open(1, "sensor.room", &mut frame).unwrap();
            let open = frame[..size].to_vec();
            let size = gallery::encode_entity_fetch_open(2, "sensor.room", &mut frame).unwrap();
            let stale = frame[..size].to_vec();
            let size = gallery::encode_fetch_request(gallery::FETCH_READ, 1, 1, 0, 64, &mut frame).unwrap();
            let read = frame[..size].to_vec();
            let size =
                gallery::encode_fetch_request(gallery::FETCH_READ, 1, 1, GALLERY_DATA.len() as u32, 64, &mut frame)
                    .unwrap();
            let eof = frame[..size].to_vec();
            let size = gallery::encode_fetch_request(gallery::FETCH_STOP, 1, 1, 0, 0, &mut frame).unwrap();
            let stop = frame[..size].to_vec();
            let acquire = vec![1, gallery::MEDIA_ACQUIRE];
            *MOCK.lock().unwrap() = Mock {
                requests: vec![
                    acquire.clone(),
                    acquire.clone(),
                    acquire.clone(),
                    acquire.clone(),
                    acquire.clone(),
                    open.clone(),
                    stale,
                    open,
                    acquire.clone(),
                    acquire.clone(),
                    acquire.clone(),
                    acquire.clone(),
                    acquire,
                    read.clone(),
                    read,
                    eof,
                    stop,
                    vec![],
                ],
                peers: vec![6, 6, 6, 6, 6, 7, 6, 6, 6, 6, 6, 6, 6, 7, 6, 6, 6, 6],
                replies: Vec::new(),
                next: 0,
                file: None,
                setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
                released: false,
                slept: false,
                watched: Vec::new(),
                watch_count: 0,
                unwatch_count: 0,
                watch_fail_at: None,
                reply_fail_at: None,
            };
            let api = api();
            let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
            assert_eq!(run(&app, ""), Err(Error::IO));
            let state = MOCK.lock().unwrap();
            assert_eq!(
                document_wire::decode_response(&state.replies[5], gallery::ENTITY_FETCH_OPEN).unwrap().0,
                Error::NO_PEER.0
            );
            assert_eq!(
                document_wire::decode_response(&state.replies[6], gallery::ENTITY_FETCH_OPEN).unwrap().0,
                Error::NO_PEER.0
            );
            assert_eq!(
                document_wire::decode_response(&state.replies[7], gallery::ENTITY_FETCH_OPEN),
                Some((0, &1u32.to_le_bytes()[..]))
            );
            assert_eq!(
                document_wire::decode_response(&state.replies[13], gallery::FETCH_READ).unwrap().0,
                Error::NO_PEER.0
            );
            assert_eq!(
                document_wire::decode_response(&state.replies[14], gallery::FETCH_READ),
                Some((0, GALLERY_DATA))
            );
            assert_eq!(document_wire::decode_response(&state.replies[15], gallery::FETCH_READ), Some((0, &[][..])));
            assert_eq!(document_wire::decode_response(&state.replies[16], gallery::FETCH_STOP).unwrap().0, 0);
            assert!(
                state
                    .replies
                    .iter()
                    .all(|reply| !reply.windows(b"signature=private".len()).any(|part| part == b"signature=private"))
            );
            drop(state);
            let starts = ENTITY_STARTS.lock().unwrap();
            assert_eq!(starts.len(), 2);
            assert_eq!(starts[0], (true, b"http://ha.example/api/states/sensor.room".to_vec(), 32768));
            let url = if external {
                &b"https://cdn.example/picture?signature=private"[..]
            } else {
                &b"http://ha.example/api/image_proxy/sensor.room"[..]
            };
            assert_eq!(starts[1], (!external, url.to_vec(), gallery::MAX_IMAGE_ENTITY_BYTES as u32));
            drop(starts);
            let mut stream = STREAM_MOCK.lock().unwrap();
            assert_eq!(stream.releases, 2);
            stream.enabled = false;
            drop(stream);
            WEBSOCKET_SCRIPT.lock().unwrap().enabled = false;
            WEBSOCKET_MOCK.lock().unwrap().enabled = false;
            ENTITY_MOCK.store(false, core::sync::atomic::Ordering::SeqCst);
        }
    }

    #[cfg(feature = "experimental-gallery")]
    fn run_gallery_fetch(external: bool) {
        EXTERNAL_GALLERY_URL.store(external, core::sync::atomic::Ordering::SeqCst);
        LARGE_GALLERY_REPLY.store(true, core::sync::atomic::Ordering::SeqCst);
        *STREAM_MOCK.lock().unwrap() =
            StreamMock { enabled: true, url: Vec::new(), offset: 0, releases: 0, gallery: true, external };
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = gallery::encode_catalog_start(1, "media-source://private", &mut frame).unwrap();
        let catalog = frame[..size].to_vec();
        let size = gallery::encode_catalog_token(gallery::CATALOG_STATUS, 1, 1, &mut frame).unwrap();
        let status = frame[..size].to_vec();
        let size = gallery::encode_fetch_open(1, 1, 0, &mut frame).unwrap();
        let open = frame[..size].to_vec();
        let size = gallery::encode_fetch_request(gallery::FETCH_READ, 1, 1, 0, 64, &mut frame).unwrap();
        let read = frame[..size].to_vec();
        let size = gallery::encode_fetch_request(gallery::FETCH_READ, 2, 1, 0, 64, &mut frame).unwrap();
        let stale = frame[..size].to_vec();
        let size = gallery::encode_fetch_request(gallery::FETCH_READ, 1, 1, GALLERY_DATA.len() as u32, 64, &mut frame)
            .unwrap();
        let eof = frame[..size].to_vec();
        let size = gallery::encode_fetch_request(gallery::FETCH_STOP, 1, 1, 0, 0, &mut frame).unwrap();
        let stop = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_IMAGE_TITLE, 1, 1, 0, &mut frame).unwrap();
        let title = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_IMAGE_TITLE, 2, 1, 0, &mut frame).unwrap();
        let stale_title = frame[..size].to_vec();
        let size = gallery::encode_catalog_image_request(gallery::CATALOG_IMAGE_TITLE, 1, 1, 1, &mut frame).unwrap();
        let missing_title = frame[..size].to_vec();
        let acquire = vec![1, gallery::MEDIA_ACQUIRE];
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                catalog,
                status.clone(),
                status.clone(),
                status.clone(),
                status.clone(),
                open,
                status.clone(),
                status.clone(),
                status.clone(),
                status,
                read.clone(),
                stale,
                read.clone(),
                read,
                eof,
                stop,
                title.clone(),
                title,
                stale_title,
                missing_title,
                vec![],
            ],
            peers: vec![6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 6, 6, 6, 6, 6, 7, 6, 6, 6, 6],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(
            document_wire::decode_response(&state.replies[10], gallery::FETCH_OPEN),
            Some((0, &1u32.to_le_bytes()[..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[15], gallery::FETCH_READ).unwrap().0,
            Error::NO_PEER.0
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[16], gallery::FETCH_READ).unwrap().0,
            Error::NO_PEER.0
        );
        assert_eq!(document_wire::decode_response(&state.replies[17], gallery::FETCH_READ), Some((0, GALLERY_DATA)));
        assert_eq!(
            document_wire::decode_response(&state.replies[18], gallery::FETCH_READ).unwrap().0,
            Error::INVALID.0
        );
        assert_eq!(document_wire::decode_response(&state.replies[19], gallery::FETCH_READ), Some((0, &[][..])));
        assert_eq!(document_wire::decode_response(&state.replies[20], gallery::FETCH_STOP).unwrap().0, 0);
        assert_eq!(
            document_wire::decode_response(&state.replies[21], gallery::CATALOG_IMAGE_TITLE).unwrap().0,
            Error::NO_PEER.0
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[22], gallery::CATALOG_IMAGE_TITLE),
            Some((0, &b"private.jpg"[..]))
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[23], gallery::CATALOG_IMAGE_TITLE).unwrap().0,
            Error::NO_PEER.0
        );
        assert_eq!(
            document_wire::decode_response(&state.replies[24], gallery::CATALOG_IMAGE_TITLE).unwrap().0,
            Error::INVALID.0
        );
        assert!(
            state
                .replies
                .iter()
                .all(|reply| !reply.windows(b"signature=private".len()).any(|part| part == b"signature=private"))
        );
        drop(state);
        let mut stream = STREAM_MOCK.lock().unwrap();
        let expected_url = if external {
            &b"https://cdn.example/media?signature=private"[..]
        } else {
            &b"http://ha.example/media?signature=private"[..]
        };
        assert_eq!(stream.url, expected_url);
        assert_eq!(stream.releases, 1);
        stream.enabled = false;
        drop(stream);
        LARGE_GALLERY_REPLY.store(false, core::sync::atomic::Ordering::SeqCst);
        WEBSOCKET_SCRIPT.lock().unwrap().enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
        EXTERNAL_GALLERY_URL.store(false, core::sync::atomic::Ordering::SeqCst);
    }

    #[test]
    fn services_queues_bounded_energy_statistics_and_forwards_the_result() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let size = ha_energy::encode(
            1,
            &ha_energy::Request::Statistics {
                statistic: "sensor.energy",
                start: "2024-01-01T00:00:00Z",
                end: "2024-01-02T00:00:00Z",
            },
            &mut frame,
        )
        .unwrap();
        let request = frame[..size].to_vec();
        let mut stale = request.clone();
        stale[2..10].copy_from_slice(&2u64.to_le_bytes());
        let mut read = token_frame(ha_events::READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                request.clone(),
                stale,
                request,
                vec![1, ha_events::STATUS],
                vec![1, ha_events::STATUS],
                read,
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], ha_energy::SEND).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[6], ha_energy::SEND).unwrap().0, -36);
        let (code, body) = document_wire::decode_response(&state.replies[7], ha_energy::SEND).unwrap();
        assert_eq!((code, body), (0, &2u64.to_le_bytes()[..]));
        let (code, body) = document_wire::decode_response(&state.replies[10], ha_events::READ).unwrap();
        assert_eq!(code, 0);
        assert_eq!(&body[4..], br#"{"type":"result","id":2,"success":true,"result":{"sensor.energy":[{"start":1704067200000,"change":1.5}]}}"#);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 3);
        assert!(
            script.sent[2]
                .windows(b"recorder/statistics_during_period".len())
                .any(|part| part == b"recorder/statistics_during_period")
        );
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[test]
    fn services_runs_owner_energy_cycle_through_ipc_and_inbox() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut frame = [0; document_wire::MAX_FRAME];
        let len = ha_energy::encode(
            1,
            &ha_energy::Request::Statistics {
                statistic: "sensor.energy",
                start: "2024-01-01T00:00:00Z",
                end: "2024-01-02T00:00:00Z",
            },
            &mut frame,
        )
        .unwrap();
        frame[1] = ha_energy::START_CYCLE;
        let start = frame[..len].to_vec();
        let mut stale = start.clone();
        stale[2..10].copy_from_slice(&2u64.to_le_bytes());
        let status = ha_energy::cycle_token(ha_energy::CYCLE_STATUS, 1, 1).unwrap().to_vec();
        let release = ha_energy::cycle_token(ha_energy::RELEASE_CYCLE, 1, 1).unwrap().to_vec();
        let mut read1 = token_frame(ha_events::READ, 1);
        read1.extend_from_slice(&0u32.to_le_bytes());
        read1.extend_from_slice(&(ha_events::MAX_CHUNK as u16).to_le_bytes());
        let mut read2 = token_frame(ha_events::READ, 2);
        read2.extend_from_slice(&0u32.to_le_bytes());
        read2.extend_from_slice(&(ha_events::MAX_CHUNK as u16).to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                start.clone(),
                stale,
                start.clone(),
                start,
                status.clone(),
                read1,
                token_frame(ha_events::ACK, 1),
                status.clone(),
                read2,
                token_frame(ha_events::ACK, 2),
                status.clone(),
                release.clone(),
                release,
                status,
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], ha_energy::START_CYCLE).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[6], ha_energy::START_CYCLE).unwrap().0, -36);
        for index in [7, 8] {
            let (code, body) = document_wire::decode_response(&state.replies[index], ha_energy::START_CYCLE).unwrap();
            assert_eq!((code, body), (0, &1u32.to_le_bytes()[..]));
        }
        assert_eq!(document_wire::decode_response(&state.replies[9], ha_energy::CYCLE_STATUS).unwrap().0, -36);
        let (code, body) = document_wire::decode_response(&state.replies[15], ha_energy::CYCLE_STATUS).unwrap();
        assert_eq!(code, 0);
        assert_eq!(body[0], 2);
        assert_eq!(f64::from_le_bytes(body[5..13].try_into().unwrap()), 1.5);
        assert_eq!(document_wire::decode_response(&state.replies[16], ha_energy::RELEASE_CYCLE).unwrap().0, 0);
        assert_eq!(document_wire::decode_response(&state.replies[17], ha_energy::RELEASE_CYCLE).unwrap().0, 0);
        assert_eq!(document_wire::decode_response(&state.replies[18], ha_energy::CYCLE_STATUS).unwrap().0, -36);
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 4);
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[test]
    #[cfg(feature = "experimental-rest-snapshot")]
    fn services_fetches_validated_initial_state_through_streaming_sdk() {
        let _test = TEST_LOCK.lock().unwrap();
        *STREAM_MOCK.lock().unwrap() =
            StreamMock { enabled: true, url: Vec::new(), offset: 0, releases: 0, gallery: false, external: false };
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: false,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut start = vec![1, snapshot_wire::START];
        start.extend_from_slice(&1u64.to_le_bytes());
        start.push(11);
        start.extend_from_slice(b"sensor.room");
        let mut read = token_frame(snapshot_wire::READ, 1);
        read.extend_from_slice(&0u32.to_le_bytes());
        read.extend_from_slice(&128u16.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                start.clone(),
                start,
                vec![1, snapshot_wire::STATUS],
                read,
                token_frame(snapshot_wire::RELEASE, 1),
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example/base","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], snapshot_wire::START).unwrap().0, -36);
        let (code, body) = document_wire::decode_response(&state.replies[6], snapshot_wire::START).unwrap();
        assert_eq!((code, body), (0, &1u32.to_le_bytes()[..]));
        let (_, body) = document_wire::decode_response(&state.replies[7], snapshot_wire::STATUS).unwrap();
        assert_eq!(body[0], 1);
        let (code, body) = document_wire::decode_response(&state.replies[8], snapshot_wire::READ).unwrap();
        assert_eq!(code, 0);
        assert_eq!(&body[4..], SNAPSHOT_DATA);
        drop(state);
        let mut stream = STREAM_MOCK.lock().unwrap();
        assert_eq!(stream.url, b"http://ha.example/base/api/states/sensor.room");
        assert_eq!(stream.releases, 1);
        stream.enabled = false;
        WEBSOCKET_SCRIPT.lock().unwrap().enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }

    #[test]
    fn services_delivers_ordered_entity_subscription_over_existing_socket() {
        let _test = TEST_LOCK.lock().unwrap();
        *WEBSOCKET_MOCK.lock().unwrap() = WebSocketMock {
            enabled: true,
            urls: Vec::new(),
            closes: 0,
            releases: 0,
            closed: false,
            running: false,
            stall_close: false,
            poll_failure: false,
        };
        *WEBSOCKET_SCRIPT.lock().unwrap() = WebSocketScript {
            enabled: true,
            incoming: alloc::collections::VecDeque::from(vec![
                br#"{"type":"auth_required"}"#.to_vec(),
                br#"{"type":"auth_ok"}"#.to_vec(),
                br#"{"type":"result","id":1,"success":true}"#.to_vec(),
            ]),
            sent: Vec::new(),
            send_complete: false,
            reply_commands: true,
        };
        let acquire = vec![1, desktop_lease::ACQUIRE];
        let mut subscribe = vec![1, ha_subscriptions::SUBSCRIBE];
        subscribe.extend_from_slice(&1u64.to_le_bytes());
        subscribe.push(11);
        subscribe.extend_from_slice(b"sensor.room");
        let mut fresh = subscribe.clone();
        fresh[1] = ha_subscriptions::SUBSCRIBE_FRESH;
        let mut stale = subscribe.clone();
        stale[2..10].copy_from_slice(&2u64.to_le_bytes());
        let mut read1 = token_frame(ha_events::READ, 1);
        read1.extend_from_slice(&0u32.to_le_bytes());
        read1.extend_from_slice(&128u16.to_le_bytes());
        let mut read2 = token_frame(ha_events::READ, 2);
        read2.extend_from_slice(&0u32.to_le_bytes());
        read2.extend_from_slice(&128u16.to_le_bytes());
        let mut unsubscribe = vec![1, ha_subscriptions::UNSUBSCRIBE];
        unsubscribe.extend_from_slice(&1u64.to_le_bytes());
        unsubscribe.extend_from_slice(&2u64.to_le_bytes());
        *MOCK.lock().unwrap() = Mock {
            requests: vec![
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire.clone(),
                acquire,
                subscribe.clone(),
                stale,
                fresh.clone(),
                subscribe,
                fresh,
                vec![1, ha_events::STATUS],
                vec![1, ha_events::STATUS],
                read1,
                token_frame(ha_events::ACK, 1),
                vec![1, ha_events::STATUS],
                read2,
                token_frame(ha_events::ACK, 2),
                unsubscribe,
                vec![1, ha_events::STATUS],
                vec![1, ha_events::STATUS],
                vec![],
            ],
            peers: vec![5, 5, 5, 5, 5, 6, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5],
            replies: Vec::new(),
            next: 0,
            file: None,
            setting: Some(br#"["http://ha.example","token"]"#.to_vec()),
            released: false,
            slept: false,
            watched: Vec::new(),
            watch_count: 0,
            unwatch_count: 0,
            watch_fail_at: None,
            reply_fail_at: None,
        };
        let api = api();
        let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
        assert_eq!(run(&app, ""), Err(Error::IO));
        let state = MOCK.lock().unwrap();
        assert_eq!(document_wire::decode_response(&state.replies[5], ha_subscriptions::SUBSCRIBE).unwrap().0, -36);
        assert_eq!(document_wire::decode_response(&state.replies[6], ha_subscriptions::SUBSCRIBE).unwrap().0, -36);
        let (code, body) =
            document_wire::decode_response(&state.replies[7], ha_subscriptions::SUBSCRIBE_FRESH).unwrap();
        assert_eq!((code, body), (0, &2u64.to_le_bytes()[..]));
        let (code, body) = document_wire::decode_response(&state.replies[8], ha_subscriptions::SUBSCRIBE).unwrap();
        assert_eq!((code, body), (0, &2u64.to_le_bytes()[..]));
        let (code, body) =
            document_wire::decode_response(&state.replies[9], ha_subscriptions::SUBSCRIBE_FRESH).unwrap();
        assert_eq!((code, body), (Error::INVALID.0, &[][..]));
        let mut cache = hati_core::ha_entities::EntitySubscription::new(1, 2, "sensor.room").unwrap();
        let (_, first) = document_wire::decode_response(&state.replies[12], ha_events::READ).unwrap();
        assert_eq!(cache.ingest(1, 1, &first[4..]), Ok(hati_core::ha_entities::Update::Subscribed));
        let (_, second) = document_wire::decode_response(&state.replies[15], ha_events::READ).unwrap();
        assert_eq!(cache.ingest(1, 2, &second[4..]), Ok(hati_core::ha_entities::Update::Initial));
        assert_eq!(cache.state().unwrap().state, "23");
        let mut set = hati_core::ha_entity_set::EntitySet::new(1).unwrap();
        set.add(2, "sensor.room").unwrap();
        assert_eq!(set.ingest(1, 1, &first[4..]), Ok(false));
        assert_eq!(set.ingest(1, 2, &second[4..]), Ok(true));
        assert_eq!(set.get("sensor.room").unwrap().unwrap().state().unwrap().state, "23");
        let (code, body) = document_wire::decode_response(&state.replies[17], ha_subscriptions::UNSUBSCRIBE).unwrap();
        assert_eq!((code, body), (0, &3u64.to_le_bytes()[..]));
        drop(state);
        let mut script = WEBSOCKET_SCRIPT.lock().unwrap();
        assert_eq!(script.sent.len(), 4);
        script.enabled = false;
        WEBSOCKET_MOCK.lock().unwrap().enabled = false;
    }
}

fn storage_status(error: StorageError) -> i32 {
    match error {
        StorageError::Host(error) => error.0,
        StorageError::TooLarge => -37,
        StorageError::NoMemory => -30,
    }
}

fn grid_status(error: GridError) -> i32 {
    match error {
        GridError::NoMemory => -30,
        GridError::TooLarge => -37,
        GridError::Serialization => -9,
        _ => -33,
    }
}

fn folder_status(error: FolderListError) -> i32 {
    match error {
        FolderListError::NoMemory => -30,
        FolderListError::TooLarge => -37,
        FolderListError::Serialization => -9,
        _ => -33,
    }
}

fn status(error: document_service::Error<StorageError>) -> i32 {
    use document_service::Error as E;
    match error {
        E::Invalid => -33,
        E::Busy | E::TokensExhausted => -35,
        E::NotFound => document_wire::NOT_FOUND,
        E::TooLarge => -37,
        E::NoMemory => -30,
        E::InvalidGrid(error) => grid_status(error),
        E::InvalidFolders(error) => folder_status(error),
        E::Storage(error) => match error {
            DocumentError::InvalidGridId(_) => -33,
            DocumentError::Grid(error) => grid_status(error),
            DocumentError::FolderList(error) => folder_status(error),
            DocumentError::TooLarge { .. } => -37,
            DocumentError::Storage(error) => storage_status(error),
        },
    }
}

fn log_code(app: &App<'_>, message: &str, code: i32) -> Result<()> {
    struct Buffer {
        bytes: [u8; 128],
        length: usize,
    }
    impl Write for Buffer {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            let end = self.length.checked_add(text.len()).ok_or(fmt::Error)?;
            self.bytes.get_mut(self.length..end).ok_or(fmt::Error)?.copy_from_slice(text.as_bytes());
            self.length = end;
            Ok(())
        }
    }
    let mut buffer = Buffer { bytes: [0; 128], length: 0 };
    write!(&mut buffer, "HATi Services: {message} ({code})").map_err(|_| Error::INVALID)?;
    app.log(core::str::from_utf8(&buffer.bytes[..buffer.length]).map_err(|_| Error::INVALID)?)
}

#[cfg(feature = "experimental-gallery")]
fn log_gallery_failure(app: &App<'_>, gallery: &mut gallery_client::Gallery<'_>) -> Result<()> {
    if let Some(detail) = gallery.take_fetch_failure() {
        app.log(&alloc::format!(
            "HATi Services: image fetch phase={} code={} http_status={:?} received_bytes={}",
            detail.phase, detail.code, detail.http_status, detail.bytes
        ))?;
    }
    Ok(())
}

#[derive(Default)]
struct Watches {
    peers: [Option<u32>; 3],
}

impl Watches {
    fn ensure(&mut self, ipc: &Ipc<'_>, peer: u32) -> Result<()> {
        if self.peers.contains(&Some(peer)) {
            return Ok(());
        }
        let slot = self.peers.iter_mut().find(|slot| slot.is_none()).ok_or(Error::BUSY)?;
        ipc.watch_peer(peer)?;
        *slot = Some(peer);
        Ok(())
    }

    fn reconcile(
        &mut self,
        ipc: &Ipc<'_>,
        document: Option<u32>,
        desktop: Option<u32>,
        gallery: Option<u32>,
    ) -> Result<()> {
        for slot in &mut self.peers {
            if let Some(peer) = *slot {
                if Some(peer) != document && Some(peer) != desktop && Some(peer) != gallery {
                    ipc.unwatch_peer(peer)?;
                    *slot = None;
                }
            }
        }
        Ok(())
    }

    fn exited(&mut self, peer: u32) -> bool {
        if let Some(slot) = self.peers.iter_mut().find(|slot| **slot == Some(peer)) {
            *slot = None;
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
struct LiveNotifications(Option<(u32, ha_events::Status)>);

impl LiveNotifications {
    fn update(
        &mut self,
        owner: Option<u32>,
        status: ha_events::Status,
        mut send: impl FnMut(u32, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let Some(peer) = owner else {
            self.0 = None;
            return Ok(());
        };
        if self.0 != Some((peer, status)) {
            send(peer, ha_events::NOTIFY)?;
            self.0 = Some((peer, status));
        }
        Ok(())
    }
}

#[derive(Default)]
struct HomeAssistant<'a> {
    owner: Option<u32>,
    session: Option<ha_session::Session<SharedSocket<'a>>>,
    closing: Option<SharedSocket<'a>>,
    inbox: ha_events::Inbox,
    #[cfg(feature = "experimental-gallery")]
    gallery: gallery_client::Gallery<'a>,
    #[cfg(feature = "experimental-gallery")]
    desktop_absent: bool,
    energy: energy_cycle::Cycles,
    retry_at: u64,
    close_retry_at: u64,
}

impl<'a> HomeAssistant<'a> {
    fn reset(&mut self, app: &App<'_>) -> Result<()> {
        self.inbox.clear().map_err(Error)?;
        #[cfg(feature = "experimental-gallery")]
        let gallery_cleanup = self.gallery.reset().map_err(Error);
        self.energy.clear();
        if let Some(session) = self.session.take() {
            if let Err(error) = session.close() {
                log_code(app, "HA socket close failed", error.0)?;
            }
            self.closing = Some(session.into_socket());
        }
        self.retry_at = 0;
        self.close_retry_at = 0;
        #[cfg(feature = "experimental-gallery")]
        gallery_cleanup?;
        Ok(())
    }

    fn connection(&self) -> Connection {
        match &self.session {
            Some(session) if session.ready() => Connection::Ready,
            Some(_) => Connection::Connecting,
            None => Connection::Offline,
        }
    }

    #[cfg(feature = "experimental-gallery")]
    fn discard_gallery_message(&mut self, peer: u32) -> Result<()> {
        if self.gallery.owner() == Some(peer) && self.gallery.has_external() {
            let session = self.session.as_mut().ok_or(Error::NO_PEER)?;
            session.acknowledge().map_err(Error)?;
        }
        Ok(())
    }

    fn reconcile(
        &mut self,
        app: &'a App<'_>,
        settings: &AppSettings<'_>,
        storage: &impl Storage<Error = StorageError>,
        owner: Option<u32>,
        now: u64,
    ) -> Result<()> {
        const RETRY_NS: u64 = 5_000_000_000;
        if self.owner != owner {
            self.reset(app)?;
            self.owner = owner;
        }
        if let Some(socket) = &self.closing {
            match socket.poll() {
                Ok(observation) if !observation.worker_running => {
                    if let Some(socket) = self.closing.take() {
                        if let Err(error) = socket.release() {
                            log_code(app, "HA socket release failed", error.0)?;
                        }
                    }
                }
                result => {
                    if now >= self.close_retry_at {
                        self.close_retry_at = now.saturating_add(RETRY_NS);
                        if let Err(error) = result {
                            log_code(app, "HA socket cleanup status failed", error.0)?;
                        }
                        if let Err(error) = socket.close() {
                            log_code(app, "HA socket close failed", error.0)?;
                        }
                    }
                    return Ok(());
                }
            }
        }
        if owner.is_none() {
            return Ok(());
        }
        #[cfg(feature = "experimental-gallery")]
        if self.gallery.has_external() {
            if self.gallery.external_expired(now) {
                log_code(app, "HA Gallery message timed out", Error::TIMEOUT.0)?;
                self.reset(app)?;
                self.retry_at = now.saturating_add(RETRY_NS);
            }
            return Ok(());
        }
        if let Some(session) = &mut self.session {
            if session.ready() {
                self.energy.tick(session);
            }
            #[cfg(feature = "experimental-gallery")]
            if session.ready() {
                self.gallery.advance_catalog(session);
            }
            let result = match session.tick(now, self.inbox.is_empty()) {
                #[cfg(feature = "experimental-gallery")]
                Ok(Some(message)) => self.gallery.route(message).and_then(|message| match message {
                    Some(message) if !self.desktop_absent => {
                        self.energy.ingest(&message).and_then(|_| self.inbox.push(message))
                    }
                    _ => Ok(()),
                }),
                #[cfg(not(feature = "experimental-gallery"))]
                Ok(Some(message)) => self.energy.ingest(&message).and_then(|_| self.inbox.push(message)),
                Ok(None) => Ok(()),
                #[cfg(feature = "experimental-gallery")]
                Err(ha_session::SessionError::Large(length)) => session
                    .large_header(length)
                    .map_err(|error| match error {
                        ha_session::SessionError::Transport(error) => error.0,
                        ha_session::SessionError::NoMemory => -30,
                        _ => Error::INVALID.0,
                    })
                    .and_then(|(id, _)| {
                        if self.gallery.catalog_owns(id) {
                            self.gallery.consume_large(id, length, session)
                        } else if self.gallery.route_large(id, length as u32, now)? {
                            Ok(())
                        } else {
                            session.acknowledge()
                        }
                    }),
                Err(error) => Err(match error {
                    ha_session::SessionError::Transport(error) => error.0,
                    ha_session::SessionError::Timeout => -38,
                    ha_session::SessionError::Protocol => Error::INVALID.0,
                    ha_session::SessionError::NoMemory => -30,
                    #[cfg(feature = "experimental-gallery")]
                    ha_session::SessionError::Large(_) => Error::INVALID.0,
                }),
            };
            if let Err(code) = result {
                log_code(app, "HA session failed", code)?;
                self.reset(app)?;
                self.retry_at = now.saturating_add(RETRY_NS);
            }
            #[cfg(feature = "experimental-gallery")]
            if let Err(code) = self.gallery.advance_entity_fetch() {
                log_code(app, "Gallery entity metadata failed", code)?;
                log_gallery_failure(app, &mut self.gallery)?;
            }
            #[cfg(feature = "experimental-gallery")]
            if self.gallery.fetch_resolved() {
                let config = match service_settings::connection_config(settings, storage) {
                    Ok(Some(config)) => Ok(config),
                    Ok(None) => Err(Error::NO_PEER),
                    Err(error) => Err(match error {
                        service_settings::ConnectionError::Settings(service_settings::Error::Storage(error)) => error,
                        service_settings::ConnectionError::CertificateStorage(error) => Error(storage_status(error)),
                        service_settings::ConnectionError::NoMemory => Error(-30),
                        _ => Error::INVALID,
                    }),
                };
                match config {
                    Ok(config) => {
                        let limit = self.gallery.fetch_stream_limit().map_err(Error)?;
                        let result = match config.websocket_url.strip_suffix("/api/websocket") {
                            Some(base) => self.gallery.start_fetch_stream(base, |url| match url {
                                gallery::MediaUrl::HomeAssistant(url) => app.streaming_authenticated_get(
                                    &url,
                                    &config.token,
                                    config.ca.as_deref().unwrap_or(&[]),
                                    true,
                                    limit,
                                    120_000,
                                ),
                                gallery::MediaUrl::External(url) => {
                                    app.streaming_public_get(&url, &[], true, limit, 120_000)
                                }
                            }),
                            None => {
                                self.gallery.fail_fetch(Error::INVALID);
                                Err(Error::INVALID.0)
                            }
                        };
                        if let Err(code) = result {
                            log_code(app, "Gallery media start failed", code)?;
                        }
                    }
                    Err(error) => {
                        self.gallery.fail_fetch(error);
                        log_code(app, "Gallery media settings failed", error.0)?;
                    }
                }
            }
            return Ok(());
        }
        if now < self.retry_at {
            return Ok(());
        }
        self.retry_at = now.saturating_add(RETRY_NS);
        let config = match service_settings::connection_config(settings, storage) {
            Ok(Some(config)) => config,
            Ok(None) => return Ok(()),
            Err(error) => {
                let code = match error {
                    service_settings::ConnectionError::Settings(service_settings::Error::Storage(error)) => error.0,
                    service_settings::ConnectionError::CertificateStorage(error) => storage_status(error),
                    service_settings::ConnectionError::NoMemory => -30,
                    _ => Error::INVALID.0,
                };
                log_code(app, "cannot load HA connection settings", code)?;
                return Ok(());
            }
        };
        #[cfg(not(feature = "experimental-gallery"))]
        let socket = app.exclusive_async_text_websocket(
            "hati.ha",
            &config.websocket_url,
            config.ca.as_deref().unwrap_or(&[]),
            10_000,
        );
        #[cfg(feature = "experimental-gallery")]
        let socket = app.resizable_async_text_websocket(
            "hati.ha",
            &config.websocket_url,
            config.ca.as_deref().unwrap_or(&[]),
            10_000,
            hati_core::ha::MAX_MESSAGE_BYTES as u32,
        );
        match socket {
            Ok(socket) => self.session = Some(ha_session::Session::new(socket, config.token, now)),
            Err(error) => log_code(app, "HA connection start failed", error.0)?,
        }
        Ok(())
    }
}

fn run(app: &App<'_>, arguments: &str) -> Result<()> {
    if !arguments.is_empty() {
        return Err(Error::INVALID);
    }
    #[cfg(not(test))]
    unsafe {
        ALLOCATOR.initialize(app)?;
    }
    let storage = app.claim_storage("hati")?;
    let settings = AppSettings(storage.settings()?);
    let ipc = match app.ipc_with_headless_wait() {
        Ok(ipc) => ipc,
        Err(Error::UNSUPPORTED) => app.ipc_with_peer_watch()?,
        Err(error) => return Err(error),
    };
    let clock = app.clock_with_sleep()?;
    let mut service = Service::new(NamedDocuments { storage: &storage });
    let mut security = admin_security::Service::default();
    let mut desktop = Lease::default();
    let mut ha = HomeAssistant::default();
    #[cfg(feature = "experimental-rest-snapshot")]
    let mut snapshots = ha_snapshot::Snapshots::default();
    ipc.publish("hati.documents.experimental", 1)?;
    let wake_enabled = match ipc.enable_event_wake() {
        Ok(()) => true,
        Err(error) => {
            log_code(app, "IPC wake unavailable; using timed polling", error.0)?;
            false
        }
    };
    app.log("HATi document service ready (experimental)")?;
    let mut input = [0; document_wire::MAX_FRAME];
    let mut output = [0; document_wire::MAX_FRAME];
    let mut watches = Watches::default();
    let mut live_notifications = LiveNotifications::default();
    let mut live_watcher = None;
    loop {
        let now = clock.monotonic_ns();
        service.expire(now);
        #[cfg(feature = "experimental-gallery")]
        let gallery_owner = ha.gallery.owner();
        #[cfg(not(feature = "experimental-gallery"))]
        let gallery_owner = None;
        watches.reconcile(&ipc, service.active_peer(), desktop.owner(), gallery_owner)?;
        #[cfg(feature = "experimental-gallery")]
        {
            ha.desktop_absent = desktop.owner().is_none();
        }
        ha.reconcile(app, &settings, &NamedDocuments { storage: &storage }, desktop.owner().or(gallery_owner), now)?;
        if live_watcher != desktop.owner() {
            live_watcher = None;
        }
        match live_notifications
            .update(live_watcher, ha.inbox.status(ha.connection()), |peer, data| ipc.event(peer, data))
        {
            Ok(()) | Err(Error::BUSY) => {}
            Err(error) => log_code(app, "HA live notification failed", error.0)?,
        }
        #[cfg(feature = "experimental-rest-snapshot")]
        if let Err(error) = snapshots.invalidate(ha.inbox.epoch()) {
            log_code(app, "HA snapshot cleanup failed", error.0)?;
        }
        #[cfg(feature = "experimental-rest-snapshot")]
        if let Err(error) = snapshots.tick() {
            log_code(app, "HA snapshot failed", error.0)?;
        }
        match ipc.receive(&mut input) {
            Ok(message) if message.kind == IPC_REQUEST => {
                let request = &input[..message.length as usize];
                let mut acquired = false;
                let mut enable_live_watch = false;
                #[cfg(feature = "experimental-gallery")]
                let mut gallery_acquired = false;
                #[cfg(feature = "experimental-gallery")]
                let mut fetch_started = None;
                let mut length = if matches!(request.get(1), Some(&desktop_lease::ACQUIRE | &desktop_lease::RELEASE)) {
                    let op = request[1];
                    let code = if request.len() != 2 || request[0] != document_wire::VERSION {
                        Error::INVALID.0
                    } else if op == desktop_lease::ACQUIRE {
                        match desktop.acquire(message.peer) {
                            Ok(is_new) => {
                                acquired = is_new;
                                match watches.ensure(&ipc, message.peer) {
                                    Ok(()) => 0,
                                    Err(error) => {
                                        if acquired {
                                            desktop.peer_exit(message.peer);
                                            acquired = false;
                                        }
                                        log_code(app, "desktop peer watch failed", error.0)?;
                                        error.0
                                    }
                                }
                            }
                            Err(LeaseError::Busy) => Error::BUSY.0,
                            Err(_) => Error::INVALID.0,
                        }
                    } else {
                        match desktop.release(message.peer) {
                            Ok(()) => 0,
                            Err(LeaseError::NotOwner) => Error::NO_PEER.0,
                            Err(_) => Error::INVALID.0,
                        }
                    };
                    document_wire::encode_response(&mut output, op, code, &[]).ok_or(Error::INVALID)?
                } else if matches!(request.get(1), Some(&gallery::MEDIA_ACQUIRE | &gallery::MEDIA_RELEASE)) {
                    let op = request[1];
                    #[cfg(feature = "experimental-gallery")]
                    let code = if request.len() != 2 || request[0] != document_wire::VERSION {
                        Error::INVALID.0
                    } else if op == gallery::MEDIA_ACQUIRE {
                        match ha.gallery.acquire(message.peer) {
                            Ok(is_new) => {
                                gallery_acquired = is_new;
                                match watches.ensure(&ipc, message.peer) {
                                    Ok(()) => 0,
                                    Err(error) => {
                                        if gallery_acquired {
                                            ha.gallery.peer_exit(message.peer).map_err(Error)?;
                                            gallery_acquired = false;
                                        }
                                        log_code(app, "Gallery peer watch failed", error.0)?;
                                        error.0
                                    }
                                }
                            }
                            Err(LeaseError::Busy) => Error::BUSY.0,
                            Err(_) => Error::INVALID.0,
                        }
                    } else {
                        match ha.discard_gallery_message(message.peer) {
                            Ok(()) => match ha.gallery.release(message.peer) {
                                Ok(()) => 0,
                                Err(code) => code,
                            },
                            Err(error) => {
                                log_code(app, "Gallery message release failed", error.0)?;
                                ha.reset(app)?;
                                error.0
                            }
                        }
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let code = Error::UNSUPPORTED.0;
                    document_wire::encode_response(&mut output, op, code, &[]).ok_or(Error::INVALID)?
                } else if matches!(
                    request.get(1),
                    Some(&gallery::MEDIA_STATUS | &gallery::MEDIA_READ | &gallery::MEDIA_ACK)
                ) {
                    #[cfg(feature = "experimental-gallery")]
                    let length = {
                        let connection = ha.connection();
                        let external: &mut dyn ExternalMessage = match ha.session.as_mut() {
                            Some(session) => session,
                            None => &mut gallery_client::MissingSocket,
                        };
                        ha.gallery
                            .dispatch(message.peer, connection, request, &mut output, external)
                            .ok_or(Error::INVALID)?
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let length = document_wire::encode_response(&mut output, request[1], Error::UNSUPPORTED.0, &[])
                        .ok_or(Error::INVALID)?;
                    length
                } else if request.get(1) == Some(&ha_events::WATCH) {
                    let code = if request != [document_wire::VERSION, ha_events::WATCH] {
                        Error::INVALID.0
                    } else if desktop.owner() != Some(message.peer) || message.peer == 0 {
                        Error::NO_PEER.0
                    } else {
                        enable_live_watch = true;
                        0
                    };
                    document_wire::encode_response(&mut output, ha_events::WATCH, code, &[]).ok_or(Error::INVALID)?
                } else if matches!(request.get(1), Some(&ha_events::STATUS | &ha_events::READ | &ha_events::ACK)) {
                    let connection = ha.connection();
                    ha.inbox
                        .dispatch(desktop.owner(), message.peer, connection, request, &mut output)
                        .ok_or(Error::INVALID)?
                } else if request.get(1) == Some(&ha_commands::SEND) {
                    let result = if desktop.owner() != Some(message.peer) || message.peer == 0 {
                        Err(Error::NO_PEER.0)
                    } else {
                        match ha_commands::decode(request) {
                            Ok((epoch, _, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                            Ok((_, entity, command)) => match &mut ha.session {
                                Some(session) => session.queue_command(entity, command),
                                None => Err(Error::NO_PEER.0),
                            },
                            Err(ha_commands::DecodeError::NoMemory) => Err(-30),
                            Err(ha_commands::DecodeError::Invalid) => Err(Error::INVALID.0),
                        }
                    };
                    let (code, id) = match result {
                        Ok(id) => (0, Some(id.to_le_bytes())),
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(
                        &mut output,
                        ha_commands::SEND,
                        code,
                        id.as_ref().map_or(&[], |id| id.as_slice()),
                    )
                    .ok_or(Error::INVALID)?
                } else if matches!(
                    request.get(1),
                    Some(&ha_energy::START_CYCLE | &ha_energy::CYCLE_STATUS | &ha_energy::RELEASE_CYCLE)
                ) {
                    let op = request[1];
                    let mut body = [0; 13];
                    let mut body_len = 0;
                    let code = if desktop.owner() != Some(message.peer) || message.peer == 0 {
                        Error::NO_PEER.0
                    } else if op == ha_energy::START_CYCLE {
                        match ha_energy::decode_cycle_start(request) {
                            Some((epoch, _, _, _)) if epoch != ha.inbox.epoch() => Error::NO_PEER.0,
                            Some((epoch, target, start, end)) if ha.connection() == Connection::Ready => {
                                match ha.energy.start(epoch, target, start, end) {
                                    Ok(token) => {
                                        body[..4].copy_from_slice(&token.to_le_bytes());
                                        body_len = 4;
                                        0
                                    }
                                    Err(code) => code,
                                }
                            }
                            Some(_) => Error::NO_PEER.0,
                            None => Error::INVALID.0,
                        }
                    } else if request.len() == 14 && request[0] == document_wire::VERSION {
                        let epoch = u64::from_le_bytes(request[2..10].try_into().map_err(|_| Error::INVALID)?);
                        let token = u32::from_le_bytes(request[10..14].try_into().map_err(|_| Error::INVALID)?);
                        if epoch != ha.inbox.epoch() || epoch == 0 || token == 0 {
                            Error::NO_PEER.0
                        } else if op == ha_energy::CYCLE_STATUS {
                            match ha.energy.status(epoch, token) {
                                Ok(status) => {
                                    body.copy_from_slice(&status);
                                    body_len = body.len();
                                    0
                                }
                                Err(code) => code,
                            }
                        } else {
                            match ha.energy.release(epoch, token) {
                                Ok(()) => 0,
                                Err(code) => code,
                            }
                        }
                    } else {
                        Error::INVALID.0
                    };
                    document_wire::encode_response(&mut output, op, code, &body[..body_len]).ok_or(Error::INVALID)?
                } else if matches!(
                    request.get(1),
                    Some(
                        &gallery::CATALOG_START
                            | &gallery::CATALOG_BROWSE_START
                            | &gallery::CATALOG_CAMERA_START
                            | &gallery::CATALOG_SWITCH_START
                            | &gallery::CATALOG_CLIMATE_START
                            | &gallery::CATALOG_SENSOR_START
                            | &gallery::CATALOG_MEDIA_PLAYER_START
                            | &gallery::CATALOG_OTHER_ENTITIES_START
                    )
                ) {
                    let op = request[1];
                    #[cfg(feature = "experimental-gallery")]
                    let result = match gallery::decode_catalog_start_op(request) {
                        Some((_, epoch, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                        Some((gallery::CATALOG_CAMERA_START, _, _)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_cameras(message.peer)
                        }
                        Some((gallery::CATALOG_SWITCH_START, _, _)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_switches(message.peer)
                        }
                        Some((gallery::CATALOG_CLIMATE_START, _, _)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_climates(message.peer)
                        }
                        Some((gallery::CATALOG_SENSOR_START, _, _)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_sensors(message.peer)
                        }
                        Some((gallery::CATALOG_MEDIA_PLAYER_START, _, _)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_media_players(message.peer)
                        }
                        Some((gallery::CATALOG_OTHER_ENTITIES_START, _, _)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_other_entities(message.peer)
                        }
                        Some((gallery::CATALOG_BROWSE_START, _, root)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_browser(message.peer, root)
                        }
                        Some((_, _, root)) if ha.connection() == Connection::Ready => {
                            ha.gallery.start_catalog(message.peer, root)
                        }
                        Some(_) => Err(Error::NO_PEER.0),
                        None => Err(Error::INVALID.0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<u32, i32> = Err(Error::UNSUPPORTED.0);
                    let (code, token) = match result {
                        Ok(token) => (0, Some(token.to_le_bytes())),
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(
                        &mut output,
                        op,
                        code,
                        token.as_ref().map_or(&[], |token| token.as_slice()),
                    )
                    .ok_or(Error::INVALID)?
                } else if matches!(
                    request.get(1),
                    Some(
                        &gallery::CATALOG_CHILD
                            | &gallery::CATALOG_REBASE
                            | &gallery::CATALOG_ENTER
                            | &gallery::CATALOG_UP
                    )
                ) {
                    let op = request[1];
                    #[cfg(feature = "experimental-gallery")]
                    let mut body = [0; 132];
                    #[cfg(not(feature = "experimental-gallery"))]
                    let body = [0; 132];
                    #[cfg(feature = "experimental-gallery")]
                    let (code, length) = match gallery::decode_catalog_directory(request) {
                        Some((_, epoch, _, _, _)) if epoch != ha.inbox.epoch() => (Error::NO_PEER.0, 0),
                        Some((_, _, token, directory, _)) if op == gallery::CATALOG_REBASE => {
                            (ha.gallery.rebase_catalog(message.peer, token, directory as usize).err().unwrap_or(0), 0)
                        }
                        Some((_, _, token, directory, _)) if op == gallery::CATALOG_ENTER => (
                            ha.gallery
                                .navigate_catalog(message.peer, token, Some(directory as usize))
                                .err()
                                .unwrap_or(0),
                            0,
                        ),
                        Some((_, _, token, _, _)) if op == gallery::CATALOG_UP => {
                            (ha.gallery.navigate_catalog(message.peer, token, None).err().unwrap_or(0), 0)
                        }
                        Some((_, _, token, directory, index)) => {
                            match ha.gallery.catalog_child(message.peer, token, directory as usize, index as usize) {
                                Ok(Some((id, title))) if title.len() <= body.len() - 4 => {
                                    body[..4].copy_from_slice(&(id as u32).to_le_bytes());
                                    body[4..4 + title.len()].copy_from_slice(title.as_bytes());
                                    (0, 4 + title.len())
                                }
                                Ok(None) => (0, 0),
                                Ok(Some(_)) => (Error::INVALID.0, 0),
                                Err(error) => (error, 0),
                            }
                        }
                        None => (Error::INVALID.0, 0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let (code, length) = (Error::UNSUPPORTED.0, 0);
                    document_wire::encode_response(&mut output, op, code, &body[..length]).ok_or(Error::INVALID)?
                } else if matches!(request.get(1), Some(&gallery::CATALOG_IMAGE_TITLE | &gallery::CATALOG_ENTITY_NAME))
                {
                    let op = request[1];
                    #[cfg(feature = "experimental-gallery")]
                    let result = match gallery::decode_catalog_image_request(request) {
                        Some((_, epoch, _, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                        Some((_, _, token, index)) => {
                            if op == gallery::CATALOG_ENTITY_NAME {
                                ha.gallery.catalog_entity_name(message.peer, token, index as usize)
                            } else {
                                ha.gallery.catalog_image_title(message.peer, token, index as usize)
                            }
                        }
                        None => Err(Error::INVALID.0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<&str, i32> = Err(Error::UNSUPPORTED.0);
                    let (code, body) = match result {
                        Ok(title) => (0, title.as_bytes()),
                        Err(code) => (code, &[][..]),
                    };
                    document_wire::encode_response(&mut output, op, code, body).ok_or(Error::INVALID)?
                } else if request.get(1) == Some(&gallery::CATALOG_LOCATION) {
                    #[cfg(feature = "experimental-gallery")]
                    let result = match gallery::decode_catalog_token(request) {
                        Some((_, epoch, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                        Some((_, _, token)) => ha.gallery.catalog_location(message.peer, token),
                        None => Err(Error::INVALID.0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<&str, i32> = Err(Error::UNSUPPORTED.0);
                    let (code, body) = match result {
                        Ok(id) => (0, id.as_bytes()),
                        Err(code) => (code, &[][..]),
                    };
                    document_wire::encode_response(&mut output, gallery::CATALOG_LOCATION, code, body)
                        .ok_or(Error::INVALID)?
                } else if matches!(request.get(1), Some(&gallery::CATALOG_STATUS | &gallery::CATALOG_STOP)) {
                    let op = request[1];
                    #[cfg(feature = "experimental-gallery")]
                    let mut body = [0; 5];
                    #[cfg(not(feature = "experimental-gallery"))]
                    let body = [0; 5];
                    #[cfg(feature = "experimental-gallery")]
                    let (code, length) = match gallery::decode_catalog_token(request) {
                        Some((_, epoch, _)) if epoch != ha.inbox.epoch() => (Error::NO_PEER.0, 0),
                        Some((_, _, token)) if op == gallery::CATALOG_STOP => {
                            (ha.gallery.stop_catalog(message.peer, token).err().unwrap_or(0), 0)
                        }
                        Some((_, _, token)) => match ha.gallery.catalog_status(message.peer, token) {
                            Ok(gallery_catalog::Status::Scanning) => (0, 5),
                            Ok(gallery_catalog::Status::Ready(count)) => {
                                body[0] = 1;
                                body[1..5].copy_from_slice(&(count as u32).to_le_bytes());
                                (0, 5)
                            }
                            Ok(gallery_catalog::Status::Failed(error)) => (error.0, 0),
                            Err(error) => (error, 0),
                        },
                        None => (Error::INVALID.0, 0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let (code, length) = (Error::UNSUPPORTED.0, 0);
                    document_wire::encode_response(&mut output, op, code, &body[..length]).ok_or(Error::INVALID)?
                } else if request.get(1) == Some(&gallery::ENTITY_FETCH_OPEN) {
                    #[cfg(feature = "experimental-gallery")]
                    let result = match gallery::decode_entity_fetch_open(request) {
                        Some((epoch, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                        Some((_, _)) if ha.connection() != Connection::Ready => Err(Error::NO_PEER.0),
                        Some((_, entity)) => ha.gallery.open_entity_fetch(message.peer, entity, || {
                            let config = match service_settings::connection_config(
                                &settings,
                                &NamedDocuments { storage: &storage },
                            ) {
                                Ok(Some(config)) => config,
                                Ok(None) => return Err(Error::NO_PEER),
                                Err(error) => {
                                    return Err(match error {
                                        service_settings::ConnectionError::Settings(
                                            service_settings::Error::Storage(error),
                                        ) => error,
                                        service_settings::ConnectionError::CertificateStorage(error) => {
                                            Error(storage_status(error))
                                        }
                                        service_settings::ConnectionError::NoMemory => Error(-30),
                                        _ => Error::INVALID,
                                    });
                                }
                            };
                            let base = config.websocket_url.strip_suffix("/api/websocket").ok_or(Error::INVALID)?;
                            let mut url = String::new();
                            url.try_reserve_exact(base.len() + "/api/states/".len() + entity.len())
                                .map_err(|_| Error(-30))?;
                            url.push_str(base);
                            url.push_str("/api/states/");
                            url.push_str(entity);
                            app.streaming_authenticated_get(
                                &url,
                                &config.token,
                                config.ca.as_deref().unwrap_or(&[]),
                                false,
                                hati_core::ha::MAX_MESSAGE_BYTES as u32,
                                30_000,
                            )
                        }),
                        None => Err(Error::INVALID.0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<u32, i32> = Err(Error::UNSUPPORTED.0);
                    let (code, token) = match result {
                        Ok(token) => {
                            #[cfg(feature = "experimental-gallery")]
                            {
                                fetch_started = Some(token);
                            }
                            (0, Some(token.to_le_bytes()))
                        }
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(
                        &mut output,
                        gallery::ENTITY_FETCH_OPEN,
                        code,
                        token.as_ref().map_or(&[], |token| token.as_slice()),
                    )
                    .ok_or(Error::INVALID)?
                } else if request.get(1) == Some(&gallery::FETCH_OPEN) {
                    #[cfg(feature = "experimental-gallery")]
                    let result = match gallery::decode_fetch_open(request) {
                        Some((epoch, _, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                        Some((_, catalog, index)) => {
                            let HomeAssistant { gallery, session, .. } = &mut ha;
                            session
                                .as_mut()
                                .ok_or(Error::NO_PEER.0)
                                .and_then(|session| gallery.open_fetch(message.peer, catalog, index as usize, session))
                        }
                        None => Err(Error::INVALID.0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<u32, i32> = Err(Error::UNSUPPORTED.0);
                    let (code, token) = match result {
                        Ok(token) => {
                            #[cfg(feature = "experimental-gallery")]
                            {
                                fetch_started = Some(token);
                            }
                            (0, Some(token.to_le_bytes()))
                        }
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(
                        &mut output,
                        gallery::FETCH_OPEN,
                        code,
                        token.as_ref().map_or(&[], |token| token.as_slice()),
                    )
                    .ok_or(Error::INVALID)?
                } else if matches!(request.get(1), Some(&gallery::FETCH_READ | &gallery::FETCH_STOP)) {
                    let op = request[1];
                    #[cfg(feature = "experimental-gallery")]
                    let result = match gallery::decode_fetch_request(request) {
                        Some((_, epoch, _, _, _)) if epoch != ha.inbox.epoch() => Err(Error::NO_PEER.0),
                        Some((gallery::FETCH_STOP, _, token, _, _)) => {
                            ha.gallery.stop_fetch(message.peer, token).map(|()| 0)
                        }
                        Some((gallery::FETCH_READ, _, token, offset, capacity)) => ha.gallery.read_fetch(
                            message.peer,
                            token,
                            offset as usize,
                            &mut output[document_wire::RESPONSE_HEADER
                                ..document_wire::RESPONSE_HEADER + usize::from(capacity)],
                        ),
                        _ => Err(Error::INVALID.0),
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<usize, i32> = Err(Error::UNSUPPORTED.0);
                    #[cfg(feature = "experimental-gallery")]
                    if result.is_err() {
                        log_gallery_failure(app, &mut ha.gallery)?;
                    }
                    let (code, count) = match result {
                        Ok(count) => (0, count),
                        Err(code) => (code, 0),
                    };
                    document_wire::encode_response(&mut output[..document_wire::RESPONSE_HEADER], op, code, &[])
                        .ok_or(Error::INVALID)?;
                    document_wire::RESPONSE_HEADER + count
                } else if request.get(1) == Some(&hati_core::gallery::MEDIA_SEND) {
                    #[cfg(feature = "experimental-gallery")]
                    let result: core::result::Result<u64, i32> = if message.peer == 0
                        || (desktop.owner() != Some(message.peer) && ha.gallery.owner() != Some(message.peer))
                    {
                        Err(Error::NO_PEER.0)
                    } else {
                        match gallery::decode_media(request) {
                            Some((epoch, _, _)) if epoch == ha.inbox.epoch() => Err(Error::UNSUPPORTED.0),
                            Some(_) => Err(Error::NO_PEER.0),
                            None => Err(Error::INVALID.0),
                        }
                    };
                    #[cfg(not(feature = "experimental-gallery"))]
                    let result: core::result::Result<u64, i32> = Err(Error::UNSUPPORTED.0);
                    let (code, id) = match result {
                        Ok(id) => (0, Some(id.to_le_bytes())),
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(
                        &mut output,
                        hati_core::gallery::MEDIA_SEND,
                        code,
                        id.as_ref().map_or(&[], |id| id.as_slice()),
                    )
                    .ok_or(Error::INVALID)?
                } else if request.get(1) == Some(&ha_energy::SEND) {
                    let result = if desktop.owner() != Some(message.peer) || message.peer == 0 {
                        Err(Error::NO_PEER.0)
                    } else {
                        match ha_energy::decode(request) {
                            Some((epoch, energy)) if epoch == ha.inbox.epoch() => ha
                                .session
                                .as_mut()
                                .ok_or(Error::NO_PEER.0)
                                .and_then(|session| session.queue_energy(&energy)),
                            Some(_) => Err(Error::NO_PEER.0),
                            None => Err(Error::INVALID.0),
                        }
                    };
                    let (code, id) = match result {
                        Ok(id) => (0, Some(id.to_le_bytes())),
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(
                        &mut output,
                        ha_energy::SEND,
                        code,
                        id.as_ref().map_or(&[], |id| id.as_slice()),
                    )
                    .ok_or(Error::INVALID)?
                } else if matches!(
                    request.get(1),
                    Some(
                        &ha_subscriptions::SUBSCRIBE
                            | &ha_subscriptions::UNSUBSCRIBE
                            | &ha_subscriptions::SUBSCRIBE_FRESH
                    )
                ) {
                    let op = request[1];
                    let result = if desktop.owner() != Some(message.peer) || message.peer == 0 {
                        Err(Error::NO_PEER.0)
                    } else {
                        match ha_subscriptions::decode(request) {
                            Some(ha_subscriptions::Request::Subscribe { epoch, entity })
                                if epoch == ha.inbox.epoch() =>
                            {
                                ha.session
                                    .as_mut()
                                    .ok_or(Error::NO_PEER.0)
                                    .and_then(|session| session.subscribe_entity(entity))
                            }
                            Some(ha_subscriptions::Request::SubscribeFresh { epoch, entity })
                                if epoch == ha.inbox.epoch() =>
                            {
                                ha.session
                                    .as_mut()
                                    .ok_or(Error::NO_PEER.0)
                                    .and_then(|session| session.subscribe_entity_fresh(entity))
                            }
                            Some(ha_subscriptions::Request::Unsubscribe { epoch, subscription })
                                if epoch == ha.inbox.epoch() =>
                            {
                                ha.session
                                    .as_mut()
                                    .ok_or(Error::NO_PEER.0)
                                    .and_then(|session| session.unsubscribe_entity(subscription))
                            }
                            Some(_) => Err(Error::NO_PEER.0),
                            None => Err(Error::INVALID.0),
                        }
                    };
                    let (code, id) = match result {
                        Ok(id) => (0, Some(id.to_le_bytes())),
                        Err(code) => (code, None),
                    };
                    document_wire::encode_response(&mut output, op, code, id.as_ref().map_or(&[], |id| id.as_slice()))
                        .ok_or(Error::INVALID)?
                } else if matches!(
                    request.get(1),
                    Some(
                        &snapshot_wire::START | &snapshot_wire::STATUS | &snapshot_wire::READ | &snapshot_wire::RELEASE
                    )
                ) {
                    #[cfg(feature = "experimental-rest-snapshot")]
                    {
                        snapshots
                            .dispatch(desktop.owner(), message.peer, ha.inbox.epoch(), request, &mut output, |entity| {
                                if ha.connection() != Connection::Ready {
                                    return Err(Error::NO_PEER);
                                }
                                let config = match service_settings::connection_config(
                                    &settings,
                                    &NamedDocuments { storage: &storage },
                                ) {
                                    Ok(Some(config)) => config,
                                    Ok(None) => return Err(Error::NO_PEER),
                                    Err(error) => {
                                        return Err(match error {
                                            service_settings::ConnectionError::Settings(
                                                service_settings::Error::Storage(error),
                                            ) => error,
                                            service_settings::ConnectionError::CertificateStorage(error) => {
                                                Error(storage_status(error))
                                            }
                                            service_settings::ConnectionError::NoMemory => Error(-30),
                                            _ => Error::INVALID,
                                        });
                                    }
                                };
                                let base = config.websocket_url.strip_suffix("/api/websocket").ok_or(Error::INVALID)?;
                                let mut url = String::new();
                                url.try_reserve_exact(base.len() + "/api/states/".len() + entity.len())
                                    .map_err(|_| Error(-30))?;
                                url.push_str(base);
                                url.push_str("/api/states/");
                                url.push_str(entity);
                                app.streaming_authenticated_get(
                                    &url,
                                    &config.token,
                                    config.ca.as_deref().unwrap_or(&[]),
                                    false,
                                    hati_core::ha::MAX_MESSAGE_BYTES as u32,
                                    30_000,
                                )
                            })
                            .ok_or(Error::INVALID)?
                    }
                    #[cfg(not(feature = "experimental-rest-snapshot"))]
                    {
                        document_wire::encode_response(&mut output, request[1], Error::UNSUPPORTED.0, &[])
                            .ok_or(Error::INVALID)?
                    }
                } else if matches!(
                    request.get(1),
                    Some(&admin_security::VERIFY | &admin_security::PIN_REQUIRED | &admin_security::FINGERPRINT)
                ) {
                    match security.dispatch(&settings, request, now, &mut output) {
                        Ok(length) => length,
                        Err(error) => {
                            let code = match error {
                                admin_security::ServiceError::Malformed => Error::INVALID.0,
                                admin_security::ServiceError::InvalidStored => Error::IO.0,
                                admin_security::ServiceError::Storage(error) => error.0,
                                admin_security::ServiceError::OutputTooSmall => return Err(Error::INVALID),
                            };
                            log_code(app, "admin authentication failed", code)?;
                            document_wire::encode_response(&mut output, request[1], code, &[]).ok_or(Error::INVALID)?
                        }
                    }
                } else if matches!(
                    request.get(1),
                    Some(&service_settings::GET_HOME_ASSISTANT | &service_settings::SET_HOME_ASSISTANT)
                ) {
                    match service_settings::dispatch(&settings, request, &mut output) {
                        Ok(length) => {
                            if request[1] == service_settings::SET_HOME_ASSISTANT {
                                ha.reset(app)?;
                            }
                            length
                        }
                        Err(error) => {
                            let (code, detail) = match error {
                                service_settings::Error::Malformed => (Error::INVALID.0, ""),
                                service_settings::Error::Invalid(detail) => (Error::INVALID.0, detail),
                                service_settings::Error::TooLarge => (Error::TOO_SMALL.0, ""),
                                service_settings::Error::Storage(error) => (error.0, ""),
                                service_settings::Error::InvalidStored | service_settings::Error::Serialization => {
                                    (Error::IO.0, "")
                                }
                                service_settings::Error::OutputTooSmall => return Err(Error::INVALID),
                            };
                            log_code(app, "settings request rejected", code)?;
                            document_wire::encode_response(&mut output, request[1], code, detail.as_bytes())
                                .ok_or(Error::INVALID)?
                        }
                    }
                } else {
                    let result = document_dispatch::dispatch(&mut service, message.peer, now, request, &mut output);
                    match result {
                        Ok(length) => length,
                        Err(Fault::Malformed(op)) => {
                            app.log("HATi Services: malformed document request")?;
                            document_wire::encode_response(&mut output, op, Error::INVALID.0, &[])
                                .ok_or(Error::INVALID)?
                        }
                        Err(Fault::Service { op, error }) => {
                            let code = status(error);
                            log_code(app, "document request rejected", code)?;
                            document_wire::encode_response(&mut output, op, code, &[]).ok_or(Error::INVALID)?
                        }
                        Err(Fault::OutputTooSmall) => return Err(Error::INVALID),
                    }
                };
                if let Some(peer) = service.active_peer() {
                    if let Err(error) = watches.ensure(&ipc, peer) {
                        service.cancel_peer(peer);
                        log_code(app, "peer watch failed", error.0)?;
                        length = document_wire::encode_response(
                            &mut output,
                            request.get(1).copied().unwrap_or(0),
                            error.0,
                            &[],
                        )
                        .ok_or(Error::INVALID)?;
                    }
                }
                if let Err(error) = ipc.reply(message.peer, message.request_id, &output[..length]) {
                    service.cancel_peer(message.peer);
                    if acquired {
                        desktop.peer_exit(message.peer);
                    }
                    #[cfg(feature = "experimental-gallery")]
                    {
                        if let Some(token) = fetch_started.or_else(|| {
                            gallery::decode_fetch_request(request)
                                .filter(|(op, _, _, _, _)| *op == gallery::FETCH_READ)
                                .map(|(_, _, token, _, _)| token)
                        }) {
                            if let Err(code) = ha.gallery.stop_fetch(message.peer, token) {
                                log_code(app, "Gallery fetch cleanup failed", code)?;
                            }
                        }
                        if gallery_acquired {
                            ha.gallery.peer_exit(message.peer).map_err(Error)?;
                        }
                    }
                    log_code(app, "reply failed", error.0)?;
                } else if enable_live_watch {
                    live_watcher = Some(message.peer);
                }
            }
            Ok(message) if message.kind == IPC_PEER_EXIT => {
                if watches.exited(message.peer) {
                    service.cancel_peer(message.peer);
                    desktop.peer_exit(message.peer);
                    #[cfg(feature = "experimental-gallery")]
                    {
                        if let Err(error) = ha.discard_gallery_message(message.peer) {
                            log_code(app, "Gallery peer cleanup failed", error.0)?;
                            ha.reset(app)?;
                        }
                        if let Err(code) = ha.gallery.peer_exit(message.peer) {
                            log_code(app, "Gallery peer cleanup failed", code)?;
                        }
                    }
                } else {
                    app.log("HATi Services: unexpected peer exit notification")?;
                }
            }
            Ok(_) => app.log("HATi Services: unexpected IPC message")?,
            Err(Error::EMPTY) => {
                if wake_enabled {
                    ipc.wait_ready(30)?;
                } else {
                    clock.sleep_ms(30)?;
                }
            }
            Err(error) => return Err(error),
        }
    }
}
