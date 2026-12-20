//! Bounded authenticated GET adapter for trusted native apps.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const MAX_RESPONSE: usize = 256 * 1024;
pub const MAX_STREAMED_RESPONSE: usize = 32 * 1024 * 1024;
// Maximum HATi base URL, camera endpoint and entity ID.
pub const MAX_URL: usize = 528;
const MAX_ACTIVE: usize = 2;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// The adapter must not retain buffers and must verify HTTPS certificates.
/// The output includes one extra byte for a terminator; the returned count
/// excludes it. Implementations must not follow authenticated redirects.
pub type Getter = fn(&str, &str, Option<&[u8]>, bool, &mut [u8]) -> Result<(u16, usize), i32>;
static GETTER: OnceLock<Getter> = OnceLock::new();
/// As for `Getter`, but the backend checks `active` synchronously between
/// blocking stages and must not retain it. Individual stages may still block.
pub type ControlledGetter = fn(&str, &str, Option<&[u8]>, bool, &mut [u8], &dyn Fn() -> bool)
    -> Result<(u16, usize), i32>;
static CONTROLLED_GETTER: OnceLock<ControlledGetter> = OnceLock::new();
static STREAMER: OnceLock<crate::native_stream_http::Worker> = OnceLock::new();
/// A separate backend for requests with no Authorization header.
pub type PublicStreamer = fn(
    &str, &[u8], bool, usize, &dyn Fn() -> bool,
    &mut dyn FnMut(crate::native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32>;
static PUBLIC_STREAMER: OnceLock<PublicStreamer> = OnceLock::new();

pub fn set_getter(getter: Getter) -> bool {
    GETTER.set(getter).is_ok()
}

pub fn set_controlled_getter(getter: ControlledGetter) -> bool {
    CONTROLLED_GETTER.set(getter).is_ok()
}

pub fn set_streamer(streamer: crate::native_stream_http::Worker) -> bool {
    STREAMER.set(streamer).is_ok()
}

pub fn set_public_streamer(streamer: PublicStreamer) -> bool {
    PUBLIC_STREAMER.set(streamer).is_ok()
}

pub(crate) fn controlled_available() -> bool { CONTROLLED_GETTER.get().is_some() }
pub(crate) fn streamer_available() -> bool { STREAMER.get().is_some() }
pub(crate) fn public_streamer_available() -> bool { PUBLIC_STREAMER.get().is_some() }

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) { ACTIVE.fetch_sub(1, Ordering::Release); }
}

pub(crate) fn validate(url: &str, token: &str, ca: &[u8], capacity: usize) -> Result<(), i32> {
    if !(2..=MAX_RESPONSE + 1).contains(&capacity) {
        return Err(crate::native_ipc::INVALID);
    }
    validate_request(url, token, ca)
}

pub(crate) fn validate_request(url: &str, token: &str, ca: &[u8]) -> Result<(), i32> {
    validate_public_request(url, ca)?;
    if token.is_empty() || token.len() > 255 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(crate::native_ipc::INVALID);
    }
    Ok(())
}

pub(crate) fn validate_public_request(url: &str, ca: &[u8]) -> Result<(), i32> {
    let secure = url.starts_with("https://");
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return Err(crate::native_ipc::INVALID);
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if url.len() > MAX_URL || authority.is_empty() || authority.len() > 255 || authority.contains('@') || url.contains(['#', '\\'])
        || !url.bytes().all(|byte| byte.is_ascii_graphic())
        || ca.len() > crate::native_websocket::MAX_CA || ca.contains(&0) || (!secure && !ca.is_empty())
    {
        return Err(crate::native_ipc::INVALID);
    }
    Ok(())
}

pub(crate) fn stream_public_controlled(
    url: &str, token: &str, ca: &[u8], image: bool, limit: usize, active: &dyn Fn() -> bool,
    event: &mut dyn FnMut(crate::native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32> {
    if !token.is_empty() || !(1..=MAX_STREAMED_RESPONSE).contains(&limit) { return Err(crate::native_ipc::INVALID); }
    validate_public_request(url, ca)?;
    let Some(streamer) = PUBLIC_STREAMER.get() else { return Err(crate::native_ipc::UNSUPPORTED) };
    if !active() { return Err(crate::native_https::CANCELLED); }
    perform(url, "", ca, || streamer(url, ca, image, limit, active, event))
}

pub(crate) fn get(url: &str, token: &str, ca: &[u8], image: bool, output: &mut [u8]) -> Result<(u16, usize), i32> {
    validate(url, token, ca, output.len())?;
    let Some(getter) = GETTER.get() else { return Err(crate::native_ipc::UNSUPPORTED) };
    let result = perform(url, token, ca, || getter(url, token, (!ca.is_empty()).then_some(ca), image, output));
    validate_result(result, output.len())
}

pub(crate) fn get_controlled(
    url: &str, token: &str, ca: &[u8], image: bool, output: &mut [u8], active: &dyn Fn() -> bool,
) -> Result<(u16, usize), i32> {
    validate(url, token, ca, output.len())?;
    let Some(getter) = CONTROLLED_GETTER.get() else { return Err(crate::native_ipc::UNSUPPORTED) };
    if !active() { return Err(crate::native_https::CANCELLED); }
    let result = perform(url, token, ca,
        || getter(url, token, (!ca.is_empty()).then_some(ca), image, output, active));
    validate_result(result, output.len())
}

pub(crate) fn stream_controlled(
    url: &str, token: &str, ca: &[u8], image: bool, limit: usize, active: &dyn Fn() -> bool,
    event: &mut dyn FnMut(crate::native_stream_http::Event<'_>) -> Result<(), i32>,
) -> Result<(), i32> {
    if !(1..=MAX_STREAMED_RESPONSE).contains(&limit) { return Err(crate::native_ipc::INVALID); }
    validate_request(url, token, ca)?;
    let Some(streamer) = STREAMER.get() else { return Err(crate::native_ipc::UNSUPPORTED) };
    if !active() { return Err(crate::native_https::CANCELLED); }
    perform(url, token, ca, || streamer(url, token, ca, image, limit, active, event))
}

fn validate_result(result: Result<(u16, usize), i32>, capacity: usize) -> Result<(u16, usize), i32> {
    match result {
        Ok((status, size)) if (100..=599).contains(&status) && size < capacity => Ok((status, size)),
        Ok(_) => Err(crate::native_ipc::INVALID),
        Err(error) if error < 0 => Err(error),
        Err(_) => Err(-(crate::datei::FS_FEHLER as i32)),
    }
}

fn perform<T>(
    url: &str, token: &str, ca: &[u8], operation: impl FnOnce() -> Result<T, i32>,
) -> Result<T, i32> {
    crate::prozess::geschuetzt(|| {
        let overhead = ca.len().saturating_add(url.len()).saturating_add(token.len()).saturating_add(4096);
        if crate::prozess::intern_frei().saturating_sub(overhead) < crate::netz::NETZ_RESERVE_INTERN {
            return Err(crate::native_ipc::NO_MEMORY);
        }
        let mut active = ACTIVE.load(Ordering::Acquire);
        loop {
            if active >= MAX_ACTIVE { return Err(crate::native_ipc::BUSY); }
            match ACTIVE.compare_exchange_weak(active, active + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => break,
                Err(current) => active = current,
            }
        }
        let _guard = Guard;
        match operation() {
            Ok(value) => Ok(value),
            Err(error) if error < 0 => Err(error),
            Err(_) => Err(-(crate::datei::FS_FEHLER as i32)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    static ENTERED: AtomicUsize = AtomicUsize::new(0);
    static RELEASE: AtomicBool = AtomicBool::new(false);

    fn blocking_get(url: &str, token: &str, ca: Option<&[u8]>, image: bool, output: &mut [u8]) -> Result<(u16, usize), i32> {
        match url {
            "https://example.test/error" => return Err(-9),
            "https://example.test/status" => return Ok((0, 0)),
            "https://example.test/length" => return Ok((200, output.len())),
            "http://example.test/image" => {
                assert_eq!(token, "token");
                assert_eq!(ca, None);
                assert!(image);
                return Ok((404, 0));
            }
            _ => {}
        }
        ENTERED.fetch_add(1, Ordering::Release);
        while !RELEASE.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        output[0] = 42;
        Ok((200, 1))
    }

    fn streaming_get(
        _: &str, _: &str, _: &[u8], _: bool, _: usize, _: &dyn Fn() -> bool,
        event: &mut dyn FnMut(crate::native_stream_http::Event<'_>) -> Result<(), i32>,
    ) -> Result<(), i32> {
        event(crate::native_stream_http::Event::Headers(200))?;
        event(crate::native_stream_http::Event::Data(b"stream"))
    }

    fn public_streaming_get(
        url: &str, ca: &[u8], image: bool, limit: usize, _: &dyn Fn() -> bool,
        event: &mut dyn FnMut(crate::native_stream_http::Event<'_>) -> Result<(), i32>,
    ) -> Result<(), i32> {
        assert_eq!(url, "https://media.example/image?sig=private");
        assert!(ca.is_empty());
        assert!(image);
        assert_eq!(limit, 16);
        event(crate::native_stream_http::Event::Headers(200))?;
        event(crate::native_stream_http::Event::Data(b"public"))
    }

    #[test]
    fn concurrency_is_bounded_and_slots_are_released() {
        let mut output = [0; 8];
        let base = format!("https://ha.example/{}", "x".repeat(236));
        let entity = format!("camera.{}", "a".repeat(248));
        let url = format!("{base}/api/camera_proxy/{entity}");
        assert_eq!(url.len(), MAX_URL);
        assert_eq!(validate(&url, "token", &[], 2), Ok(()));
        assert_eq!(validate(&(url + "x"), "token", &[], 2), Err(crate::native_ipc::INVALID));
        assert_eq!(get("https://example.test", "token", &[], false, &mut output), Err(crate::native_ipc::UNSUPPORTED));
        for (url, token, ca) in [
            ("https://user@example.test", "token", &[][..]),
            ("https://example.test/#fragment", "token", &[][..]),
            ("http://example.test", "token", &b"certificate"[..]),
            ("https://example.test", "bad\ntoken", &[][..]),
            ("https://example.test", "", &[][..]),
        ] {
            assert_eq!(get(url, token, ca, false, &mut output), Err(crate::native_ipc::INVALID));
        }
        assert!(set_getter(blocking_get));
        assert!(set_streamer(streaming_get));
        let mut streamed = Vec::new();
        let mut event = |item: crate::native_stream_http::Event<'_>| {
            match item {
                crate::native_stream_http::Event::Headers(status) => assert_eq!(status, 200),
                crate::native_stream_http::Event::Data(bytes) => streamed.extend_from_slice(bytes),
            }
            Ok(())
        };
        assert_eq!(stream_controlled("https://example.test", "token", &[], false, 16, &|| true, &mut event), Ok(()));
        assert_eq!(streamed, b"stream");
        assert_eq!(
            stream_controlled("https://example.test", "token", &[], true, MAX_STREAMED_RESPONSE, &|| true, &mut |_| Ok(())),
            Ok(())
        );
        assert_eq!(
            stream_controlled("https://example.test", "token", &[], true, MAX_STREAMED_RESPONSE + 1, &|| true, &mut |_| Ok(())),
            Err(crate::native_ipc::INVALID)
        );
        assert_eq!(validate("https://example.test", "token", &[], MAX_RESPONSE + 2), Err(crate::native_ipc::INVALID));
        let request = crate::native_stream_http::BROKER.start(
            77, "https://example.test", "token", &[], false, 16, 1_000,
        ).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while crate::native_stream_http::BROKER.poll(77, request).unwrap().worker_running && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let observation = crate::native_stream_http::BROKER.poll(77, request).unwrap();
        assert_eq!(observation.status, crate::native_stream_http::Status::Complete);
        assert_eq!(observation.http_status, Some(200));
        let mut bytes = [0; 6];
        assert_eq!(crate::native_stream_http::BROKER.read(77, request, &mut bytes), Ok(6));
        assert_eq!(&bytes, b"stream");
        crate::native_stream_http::BROKER.release(77, request).unwrap();
        assert!(set_public_streamer(public_streaming_get));
        let public_url = "https://media.example/image?sig=private";
        assert_eq!(stream_public_controlled(public_url, "token", &[], true, 16, &|| true, &mut |_| Ok(())), Err(crate::native_ipc::INVALID));
        assert_eq!(stream_controlled(public_url, "", &[], true, 16, &|| true, &mut |_| Ok(())), Err(crate::native_ipc::INVALID));
        for invalid in ["https://user@media.example/image", "https://media.example\\@other/image", "https://media.example/#fragment"] {
            assert_eq!(validate_public_request(invalid, &[]), Err(crate::native_ipc::INVALID));
        }
        let request = crate::native_stream_http::BROKER.start_public(77, public_url, &[], true, 16, 1_000).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while crate::native_stream_http::BROKER.poll(77, request).unwrap().worker_running && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        let observation = crate::native_stream_http::BROKER.poll(77, request).unwrap();
        assert_eq!(observation.status, crate::native_stream_http::Status::Complete);
        assert_eq!(observation.http_status, Some(200));
        assert_eq!(crate::native_stream_http::BROKER.read(77, request, &mut bytes), Ok(6));
        assert_eq!(&bytes, b"public");
        crate::native_stream_http::BROKER.release(77, request).unwrap();
        assert_eq!(get("http://example.test/image", "token", &[], true, &mut output), Ok((404, 0)));
        assert_eq!(get("https://example.test/error", "token", &[], false, &mut output), Err(-9));
        assert_eq!(get("https://example.test/status", "token", &[], false, &mut output), Err(crate::native_ipc::INVALID));
        assert_eq!(get("https://example.test/length", "token", &[], false, &mut output), Err(crate::native_ipc::INVALID));
        assert_eq!(get("https://example.test", "token", &[], false, &mut [0; 1]), Err(crate::native_ipc::INVALID));
        let workers: Vec<_> = (0..2).map(|_| std::thread::spawn(|| {
            get("https://example.test", "token", &[], false, &mut [0; 8])
        })).collect();
        let start = Instant::now();
        while ENTERED.load(Ordering::Acquire) < 2 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let entered = ENTERED.load(Ordering::Acquire);
        let third = if entered == 2 {
            Some(get("https://example.test", "token", &[], false, &mut [0; 8]))
        } else {
            None
        };
        let streaming_busy = if entered == 2 {
            Some(stream_controlled("https://example.test", "token", &[], false, 16, &|| true, &mut |_| Ok(())))
        } else { None };
        RELEASE.store(true, Ordering::Release);
        for worker in workers {
            assert_eq!(worker.join().unwrap(), Ok((200, 1)));
        }
        assert_eq!(entered, 2);
        assert_eq!(third, Some(Err(crate::native_ipc::BUSY)));
        assert_eq!(streaming_busy, Some(Err(crate::native_ipc::BUSY)));
        assert_eq!(get("https://example.test", "token", &[], false, &mut [0; 8]), Ok((200, 1)));
        assert_eq!(ACTIVE.load(Ordering::Acquire), 0);
    }
}
