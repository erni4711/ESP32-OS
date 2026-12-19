//! Password-protected ESPHome-compatible OTA on the experimental LCD-X build.

use core::ffi::{c_int, c_void};
use kern::esphome_ota::{self, UpdateSink};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

const PORT: u16 = 3232;
const SESSION_LIMIT: Duration = Duration::from_secs(600);
const IO_TIMEOUT: Duration = Duration::from_secs(30);

unsafe extern "C" {
    fn esp_fill_random(buffer: *mut c_void, length: usize);
    fn esp32os_ota_push_begin(size: usize) -> *mut c_void;
    fn esp32os_ota_push_write(handle: *mut c_void, data: *const c_void, size: usize) -> c_int;
    fn esp32os_ota_push_finish(handle: *mut c_void) -> c_int;
    fn esp32os_ota_push_abort(handle: *mut c_void);
}

struct Flash<'a> {
    handle: Option<NonNull<c_void>>,
    password: &'a str,
}

impl UpdateSink for Flash<'_> {
    fn begin(&mut self, size: usize) -> Result<(), ()> {
        // SAFETY: the C writer owns and validates the returned session.
        self.handle = desktop::konfig::ota_password_ausfuehren(self.password, || {
            NonNull::new(unsafe { esp32os_ota_push_begin(size) })
        }).flatten();
        self.handle.map(|_| ()).ok_or(())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), ()> {
        let handle = self.handle.ok_or(())?;
        // SAFETY: the session is live and the buffer remains valid for the call.
        let result = unsafe { esp32os_ota_push_write(handle.as_ptr(), bytes.as_ptr().cast(), bytes.len()) };
        if result == 0 { Ok(()) } else { Err(()) }
    }

    fn finish(&mut self) -> Result<(), ()> {
        let handle = self.handle.ok_or(())?;
        let result = desktop::konfig::ota_password_ausfuehren(self.password, || {
            // SAFETY: finish consumes the live session on success or failure.
            unsafe { esp32os_ota_push_finish(handle.as_ptr()) }
        }).ok_or(())?;
        self.handle = None;
        if result == 0 { Ok(()) } else { Err(()) }
    }

    fn abort(&mut self) {
        if let Some(handle) = self.handle.take() {
            // SAFETY: abort consumes the live session.
            unsafe { esp32os_ota_push_abort(handle.as_ptr()) };
        }
    }
}

impl Drop for Flash<'_> {
    fn drop(&mut self) {
        self.abort();
    }
}

struct TimedStream {
    stream: TcpStream,
    deadline: Instant,
}

impl TimedStream {
    fn timeout(&self) -> io::Result<Duration> {
        self.deadline.checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .map(|remaining| remaining.min(IO_TIMEOUT))
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "OTA session timed out"))
    }
}

impl Read for TimedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.timeout()?))?;
        self.stream.read(buffer)
    }
}

impl Write for TimedStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.timeout()?))?;
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

pub fn start() {
    if !crate::update::psram_faden(c"ota_push", 32 * 1024, service) {
        log::error!("OTA push: could not start service");
    }
}

fn service() {
    loop {
        let state = kern::wlan::zustand();
        if !state.verbunden || state.ip == [0; 4] {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        }
        match desktop::konfig::ota_password() {
            Ok(Some(_)) => {}
            Ok(None) => {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            Err(error) => {
                log::error!("OTA push: {error}");
                std::thread::sleep(Duration::from_secs(30));
                continue;
            }
        }
        if let Err(error) = serve(state.ip) {
            log::error!("OTA push: {error}");
            std::thread::sleep(Duration::from_secs(10));
        }
    }
}

fn serve(ip: [u8; 4]) -> io::Result<()> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, PORT))?;
    listener.set_nonblocking(true)?;
    log::warn!("OTA push: password authentication enabled on port {PORT}; transfer is not encrypted");
    let mut failures = 0u8;
    let mut locked_until = None;
    loop {
        let state = kern::wlan::zustand();
        if !state.verbunden || state.ip != ip {
            return Ok(());
        }
        let password = match desktop::konfig::ota_password() {
            Ok(Some(password)) => password,
            Ok(None) => return Ok(()),
            Err(error) => return Err(io::Error::other(error)),
        };
        match listener.accept() {
            Ok((socket, _)) => {
                if locked_until.is_some_and(|until| Instant::now() < until) {
                    continue;
                }
                socket.set_nodelay(true)?;
                let mut nonce = [0; 32];
                // SAFETY: ESP-IDF fills the valid output buffer using its hardware RNG.
                unsafe { esp_fill_random(nonce.as_mut_ptr().cast(), nonce.len()) };
                let mut stream = TimedStream { stream: socket, deadline: Instant::now() + SESSION_LIMIT };
                let result = esphome_ota::receive(&mut stream, &password, nonce, &mut Flash { handle: None, password: &password });
                match result {
                    Ok(()) | Err(esphome_ota::Error::CommittedResponseLost(_)) => {
                        log::info!("OTA push: image verified and boot slot selected; restarting");
                        std::thread::sleep(Duration::from_secs(2));
                        // SAFETY: a verified update has selected the inactive OS slot.
                        unsafe { esp_idf_svc::sys::esp_restart() };
                    }
                    Err(error) => {
                        failures = failures.saturating_add(1);
                        if failures >= 5 {
                            locked_until = Some(Instant::now() + Duration::from_secs(60));
                            failures = 0;
                        }
                        log::warn!("OTA push: upload failed: {error:?}");
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(250)),
            Err(error) => return Err(error),
        }
    }
}
