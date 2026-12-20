//! Anonymous FTP access to internal storage and the SD card. Disabled by default.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

pub static ENABLED: AtomicBool = AtomicBool::new(false);
pub static STATUS: AtomicU8 = AtomicU8::new(0);
pub const OFF: u8 = 0;
pub const WAITING: u8 = 1;
pub const READY: u8 = 2;
pub const NO_STORAGE: u8 = 3;
pub const ERROR: u8 = 4;

const TICK: Duration = Duration::from_millis(250);

/// Start once from the firmware after mounting storage.
pub fn start(root: &'static str, sd_root: &'static str, card_available: fn() -> bool) {
    lade_einstellung();
    if let Err(e) = std::thread::Builder::new().name("ftp".into()).stack_size(8192).spawn(move || {
        loop {
            if !ENABLED.load(Ordering::Acquire) {
                STATUS.store(OFF, Ordering::Release);
            } else if !Path::new(root).is_dir() {
                STATUS.store(NO_STORAGE, Ordering::Release);
            } else if !kern::wlan::zustand().verbunden {
                STATUS.store(WAITING, Ordering::Release);
            } else {
                match TcpListener::bind((Ipv4Addr::UNSPECIFIED, 21)) {
                    Ok(listener) => {
                        STATUS.store(READY, Ordering::Release);
                        if let Err(e) = serve(&listener, Path::new(root), Path::new(sd_root), &ENABLED,
                            || kern::wlan::zustand().verbunden && Path::new(root).is_dir(), card_available) {
                            log_error(&format!("FTP: {e}"));
                            STATUS.store(ERROR, Ordering::Release);
                        }
                    }
                    Err(e) => {
                        log_error(&format!("FTP: bind: {e}"));
                        STATUS.store(ERROR, Ordering::Release);
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }) {
        log_error(&format!("FTP: thread: {e}"));
        STATUS.store(ERROR, Ordering::Release);
    }
}

fn lade_einstellung() {
    ENABLED.store(crate::konfig::ftp_aktiv(), Ordering::Release);
}

fn log_error(message: &str) {
    kern::sys::debug_text(message);
}

fn serve(listener: &TcpListener, root: &Path, sd_root: &Path, enabled: &AtomicBool,
    available: impl Fn() -> bool, card_available: impl Fn() -> bool) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    while enabled.load(Ordering::Acquire) && available() {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(e) = session(stream, root, sd_root, enabled, &card_available) {
                    log_error(&format!("FTP session: {e}"));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(TICK),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn reply(s: &mut TcpStream, text: &str) -> io::Result<()> {
    write!(s, "{text}\r\n")
}

// Reject traversal above root, platform-specific separators, and symlinks.
fn resolve(root: &Path, sd_root: &Path, cwd: &str, input: &str, card_available: bool) -> io::Result<(String, PathBuf)> {
    let mut parts = Vec::new();
    let combined = if input.starts_with('/') { input.to_string() } else { format!("{cwd}/{input}") };
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "outside FTP root"));
                }
            }
            p if p.contains(['\\', ':', '\0', '\r', '\n']) => return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid path")),
            p => parts.push(p),
        }
    }
    let is_sd = parts.first().is_some_and(|part| part.eq_ignore_ascii_case("sdcard"));
    if is_sd && !card_available {
        return Err(io::Error::new(io::ErrorKind::NotFound, "SD card unavailable"));
    }
    if is_sd {
        parts[0] = "sdcard";
    }
    let mut path = if is_sd { sd_root.to_path_buf() } else { root.to_path_buf() };
    for part in parts.iter().skip(usize::from(is_sd)) {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => return Err(io::Error::new(io::ErrorKind::PermissionDenied, "symlink")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok((format!("/{}", parts.join("/")), path))
}

enum DataEndpoint {
    Passive(TcpListener),
    Active(SocketAddr),
}

fn data_connection(endpoint: Option<DataEndpoint>, peer: IpAddr, enabled: &AtomicBool) -> io::Result<TcpStream> {
    let endpoint = endpoint.ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no data endpoint"))?;
    let listener = match endpoint {
        DataEndpoint::Active(addr) => {
            let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
            return Ok(stream);
        }
        DataEndpoint::Passive(listener) => listener,
    };
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    while enabled.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(15) {
        match listener.accept() {
            Ok((stream, addr)) if addr.ip() == peer => {
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                return Ok(stream);
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(TICK),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "data connection"))
}

fn transfer(mut source: impl Read, mut target: impl Write, enabled: &AtomicBool) -> io::Result<()> {
    let mut buffer = vec![0u8; 4096];
    let mut last = Instant::now();
    while enabled.load(Ordering::Acquire) {
        match source.read(&mut buffer) {
            Ok(0) => return target.flush(),
            Ok(n) => { target.write_all(&buffer[..n])?; last = Instant::now(); }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) && last.elapsed() < Duration::from_secs(30) => continue,
            Err(e) => return Err(e),
        }

    }
    Err(io::Error::new(io::ErrorKind::Interrupted, "server disabled"))
}

fn session(mut control: TcpStream, root: &Path, sd_root: &Path, enabled: &AtomicBool,
    card_available: &impl Fn() -> bool) -> io::Result<()> {
    control.set_read_timeout(Some(Duration::from_secs(1)))?;
    control.set_write_timeout(Some(Duration::from_secs(2)))?;
    let peer = control.peer_addr()?.ip();
    let local = control.local_addr()?;
    let mut endpoint: Option<DataEndpoint> = None;
    let mut cwd = "/".to_string();
    let mut rename_from: Option<String> = None;
    let mut logged_in = false;
    let mut user_ok = false;
    let mut line = Vec::new();
    let mut last = Instant::now();
    reply(&mut control, "220 ESP32-OS FTP")?;
    while enabled.load(Ordering::Acquire) && last.elapsed() < Duration::from_secs(300) {
        let mut b = [0u8; 1];
        match control.read(&mut b) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e),
        }
        last = Instant::now();
        if b[0] != b'\n' {
            if line.len() >= 1024 {
                reply(&mut control, "500 Command too long")?;
                break;
            }
            line.push(b[0]);
            continue;
        }
        let text = match std::str::from_utf8(&line) {
            Ok(s) => s.trim_end_matches('\r'),
            Err(_) => {
                reply(&mut control, "500 Invalid UTF-8")?;
                line.clear();
                continue;
            }
        };
        let (cmd, arg) = text.split_once(' ').unwrap_or((text, ""));
        let cmd = cmd.to_ascii_uppercase();
        let arg = arg.trim_start();
        match cmd.as_str() {
            "USER" => {
                logged_in = false;
                user_ok = arg.eq_ignore_ascii_case("anonymous") || arg.eq_ignore_ascii_case("ftp");
                reply(&mut control, if user_ok { "331 Anonymous password" } else { "530 Anonymous login only" })?;
            }
            "PASS" if user_ok => { logged_in = true; reply(&mut control, "230 Logged in")?; }
            "QUIT" => { reply(&mut control, "221 Goodbye")?; break; }
            _ if !logged_in => reply(&mut control, "530 Please login")?,
            "SYST" => reply(&mut control, "215 UNIX Type: L8")?,
            "FEAT" => control.write_all(b"211-Features\r\n EPSV\r\n UTF8\r\n SIZE\r\n211 End\r\n")?,
            "OPTS" if arg.eq_ignore_ascii_case("UTF8 ON") => reply(&mut control, "200 UTF8 enabled")?,
            "TYPE" if matches!(arg, "I" | "A" | "L 8") => reply(&mut control, "200 Type set")?,
            "NOOP" => reply(&mut control, "200 OK")?,
            "PWD" | "XPWD" => reply(&mut control, &format!("257 \"{}\"", cwd.replace('"', "\"\"")))?,
            "CWD" | "CDUP" => {
                let path = if cmd == "CDUP" { ".." } else { arg };
                match resolve(root, sd_root, &cwd, path, card_available()) {
                    Ok((name, p)) if p.is_dir() => { cwd = name; reply(&mut control, "250 Directory changed")?; }
                    _ => reply(&mut control, "550 Directory unavailable")?,
                }
            }
            "PASV" | "EPSV" => {
                endpoint = None;
                match (local, TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))) {
                    (SocketAddr::V4(addr), Ok(listener)) => {
                        let port = listener.local_addr()?.port();
                        let [a,b,c,d] = addr.ip().octets();
                        if cmd == "EPSV" {
                            reply(&mut control, &format!("229 Entering Extended Passive Mode (|||{port}|)"))?;
                        } else {
                            reply(&mut control, &format!("227 Entering Passive Mode ({a},{b},{c},{d},{},{})", port / 256, port % 256))?;
                        }
                        endpoint = Some(DataEndpoint::Passive(listener));
                    }
                    _ => reply(&mut control, "425 Cannot open passive socket")?,
                }
            }
            "PORT" => {
                endpoint = None;
                let values: Option<Vec<u8>> = arg.split(',').map(|part| part.parse::<u8>().ok()).collect();
                if let Some(v) = values.filter(|v| v.len() == 6) {
                    let ip = Ipv4Addr::new(v[0], v[1], v[2], v[3]);
                    let port = u16::from(v[4]) * 256 + u16::from(v[5]);
                    if IpAddr::V4(ip) == peer && port >= 1024 {
                        endpoint = Some(DataEndpoint::Active(SocketAddr::from((ip, port))));
                        reply(&mut control, "200 Active data connection set")?;
                    } else {
                        reply(&mut control, "501 Invalid data address")?;
                    }
                } else {
                    reply(&mut control, "501 Invalid data address")?;
                }
            }
            "SIZE" => match resolve(root, sd_root, &cwd, arg, card_available()).and_then(|(_, p)| fs::metadata(p)) {
                Ok(m) if m.is_file() => reply(&mut control, &format!("213 {}", m.len()))?,
                _ => reply(&mut control, "550 File unavailable")?,
            },
            "RNFR" => match resolve(root, sd_root, &cwd, arg, card_available()) {
                Ok((name, path)) if name != "/" && name != "/sdcard" && path.exists() => {
                    rename_from = Some(name);
                    reply(&mut control, "350 Send RNTO")?;
                }
                _ => { rename_from = None; reply(&mut control, "550 File unavailable")?; }
            },
            "RNTO" => {
                let result = rename_from.take().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing RNFR"))
                    .and_then(|from| {
                        let (_, source) = resolve(root, sd_root, "/", &from, card_available())?;
                        let (name, target) = resolve(root, sd_root, &cwd, arg, card_available())?;
                        if name == "/" || name == "/sdcard" {
                            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "storage root"));
                        }
                        if from.starts_with("/sdcard/") != name.starts_with("/sdcard/") {
                            return Err(io::Error::new(io::ErrorKind::InvalidInput, "cross-storage rename"));
                        }
                        fs::rename(source, target)
                    });
                reply(&mut control, if result.is_ok() { "250 Renamed" } else { "550 Rename failed" })?;
            }
            "LIST" | "NLST" | "RETR" | "STOR" => {
                let name = if matches!(cmd.as_str(), "LIST" | "NLST") && (arg.is_empty() || arg.starts_with('-')) { "." } else { arg };
                match resolve(root, sd_root, &cwd, name, card_available()) {
                    Ok((virtual_path, path)) => {
                        if endpoint.is_none() {
                            reply(&mut control, "425 Set a data connection")?;
                        } else {
                            reply(&mut control, "150 Opening data connection")?;
                            let result = data_connection(endpoint.take(), peer, enabled).and_then(|mut data| {
                                match cmd.as_str() {
                                    "RETR" => transfer(File::open(path)?, &mut data, enabled),
                                    "STOR" => transfer(&mut data, File::create(path)?, enabled),
                                    _ => {
                                        for entry in fs::read_dir(path)? {
                                            let entry = entry?;
                                            let name = entry.file_name().to_string_lossy().into_owned();
                                            if name.contains(['\r', '\n']) { continue; }
                                            if virtual_path == "/" && name.eq_ignore_ascii_case("sdcard") { continue; }
                                            if entry.file_type()?.is_symlink() { continue; }
                                            let m = entry.metadata()?;
                                            if cmd == "NLST" {
                                                write!(data, "{name}\r\n")?;
                                            } else {
                                                write!(data, "{}rw-rw-rw- 1 ftp ftp {} Jan 01 00:00 {name}\r\n", if m.is_dir() { 'd' } else { '-' }, m.len())?;
                                            }
                                        }
                                        if virtual_path == "/" && card_available() {
                                            if cmd == "NLST" {
                                                write!(data, "sdcard\r\n")?;
                                            } else {
                                                write!(data, "drw-rw-rw- 1 ftp ftp 0 Jan 01 00:00 sdcard\r\n")?;
                                            }
                                        }
                                        data.flush()
                                    }
                                }
                            });
                            reply(&mut control, if result.is_ok() { "226 Transfer complete" } else { "451 Transfer failed" })?;
                        }
                    }
                    Err(_) => reply(&mut control, "550 Invalid path")?,
                }
            }
            "DELE" | "MKD" | "RMD" => {
                let result = resolve(root, sd_root, &cwd, arg, card_available()).and_then(|(name, p)| {
                    if name == "/" || name == "/sdcard" {
                        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "storage root"));
                    }
                    match cmd.as_str() { "DELE" => fs::remove_file(p), "MKD" => fs::create_dir(p), _ => fs::remove_dir(p) }?;
                    Ok(name)
                });
                match result {
                    Ok(name) if cmd == "MKD" => reply(&mut control, &format!("257 \"{}\" created", name.replace('"', "\"\"")))?,
                    Ok(_) => reply(&mut control, "250 Done")?,
                    Err(_) => reply(&mut control, "550 Operation failed")?,
                }
            }
            _ => reply(&mut control, "502 Command not supported")?,
        }
        line.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::sync::Arc;

    #[test]
    fn enabled_state_is_restored_from_settings() {
        let root = std::env::temp_dir().join(format!("esp32os-ftp-settings-{}", std::process::id()));
        fs::create_dir_all(root.join("settings")).unwrap();
        kern::init(&kern::PC, crate::PROGRAMME);
        kern::datei::einhaengen("/sys", &root);
        assert!(crate::konfig::ftp_aktiv_setzen(true));
        ENABLED.store(false, Ordering::Release);

        lade_einstellung();

        assert!(ENABLED.load(Ordering::Acquire));
        fs::remove_dir_all(root).unwrap();
    }

    fn response(reader: &mut BufReader<TcpStream>, code: &str) -> String {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with(code), "expected {code}: {line}");
        line
    }

    fn command(reader: &mut BufReader<TcpStream>, command: &str, code: &str) -> String {
        write!(reader.get_mut(), "{command}\r\n").unwrap();
        response(reader, code)
    }

    fn passive(reader: &mut BufReader<TcpStream>) -> TcpStream {
        let response = command(reader, "EPSV", "229");
        let port = response.split("|||").nth(1).unwrap().split('|').next().unwrap().parse::<u16>().unwrap();
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap()
    }

    #[test]
    fn anonymous_read_write_and_storage_boundaries() {
        let base = std::env::temp_dir().join(format!("esp32os-ftp-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let root = base.join("internal");
        let sd_root = base.join("card");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&sd_root).unwrap();
        fs::create_dir(root.join("sdcard")).unwrap();
        fs::write(root.join("sdcard").join("hidden.txt"), b"internal").unwrap();
        let enabled = Arc::new(AtomicBool::new(true));
        let card = Arc::new(AtomicBool::new(true));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let root_thread = root.clone();
        let sd_thread = sd_root.clone();
        let enabled_thread = enabled.clone();
        let card_thread = card.clone();
        let thread = std::thread::spawn(move || {
            serve(&listener, &root_thread, &sd_thread, &enabled_thread, || true,
                || card_thread.load(Ordering::Acquire)).unwrap()
        });
        let stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(stream);
        response(&mut reader, "220");
        command(&mut reader, "USER anonymous", "331");
        command(&mut reader, "PASS test", "230");
        command(&mut reader, "CWD ..", "550");
        command(&mut reader, "STOR ../escape", "550");
        command(&mut reader, "RMD /sdcard", "550");
        command(&mut reader, "RNFR /SDCARD", "550");
        command(&mut reader, "MKD /SdCaRd", "550");
        command(&mut reader, "MKD folder", "257");
        command(&mut reader, "CWD folder", "250");
        command(&mut reader, "CDUP", "250");
        command(&mut reader, "RMD folder", "250");
        let mut data = passive(&mut reader);
        command(&mut reader, "STOR example.txt", "150");
        data.write_all(b"hello").unwrap();
        drop(data);
        response(&mut reader, "226");
        assert_eq!(fs::read(root.join("example.txt")).unwrap(), b"hello");
        let mut data = passive(&mut reader);
        command(&mut reader, "STOR /SDCARD/card.txt", "150");
        data.write_all(b"card").unwrap();
        drop(data);
        response(&mut reader, "226");
        assert_eq!(fs::read(sd_root.join("card.txt")).unwrap(), b"card");
        command(&mut reader, "CWD /sdcard", "250");
        assert!(command(&mut reader, "PWD", "257").contains("\"/sdcard\""));
        command(&mut reader, "CDUP", "250");
        command(&mut reader, "RNFR /sdcard/card.txt", "350");
        command(&mut reader, "RNTO /card.txt", "550");
        command(&mut reader, "PORT 127,0,0,2,20,1", "501");
        command(&mut reader, "PORT 127,0,0,1,0,21", "501");
        let active = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = active.local_addr().unwrap().port();
        command(&mut reader, &format!("PORT 127,0,0,1,{},{}", port / 256, port % 256), "200");
        command(&mut reader, "LIST", "150");
        let (mut data, _) = active.accept().unwrap();
        let mut listing = String::new();
        data.read_to_string(&mut listing).unwrap();
        assert!(listing.contains("example.txt"));
        assert!(listing.contains("sdcard"));
        assert_eq!(listing.lines().filter(|line| line.ends_with(" sdcard")).count(), 1);
        response(&mut reader, "226");
        command(&mut reader, "SIZE example.txt", "213 5");
        let mut data = passive(&mut reader);
        command(&mut reader, "RETR example.txt", "150");
        let mut content = String::new();
        data.read_to_string(&mut content).unwrap();
        assert_eq!(content, "hello");
        response(&mut reader, "226");
        command(&mut reader, "RNFR example.txt", "350");
        command(&mut reader, "RNTO renamed.txt", "250");
        command(&mut reader, "DELE renamed.txt", "250");
        card.store(false, Ordering::Release);
        command(&mut reader, "CWD /sdcard", "550");
        let mut data = passive(&mut reader);
        command(&mut reader, "NLST", "150");
        let mut listing = String::new();
        data.read_to_string(&mut listing).unwrap();
        response(&mut reader, "226");
        assert!(!listing.lines().any(|entry| entry == "sdcard"));
        command(&mut reader, "DELE /sdcard/card.txt", "550");
        card.store(true, Ordering::Release);
        command(&mut reader, "DELE /sdcard/card.txt", "250");
        assert_eq!(fs::read(root.join("sdcard").join("hidden.txt")).unwrap(), b"internal");
        command(&mut reader, "QUIT", "221");
        enabled.store(false, Ordering::Release);
        thread.join().unwrap();
        fs::remove_dir(sd_root).unwrap();
        fs::remove_file(root.join("sdcard").join("hidden.txt")).unwrap();
        fs::remove_dir(root.join("sdcard")).unwrap();
        fs::remove_dir(root).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
