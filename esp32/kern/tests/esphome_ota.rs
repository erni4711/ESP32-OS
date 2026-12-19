#![cfg(feature = "esphome-ota")]

use kern::esphome_ota::{self, UpdateSink};
use md5::{Digest, Md5};
use sha2::Sha256;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const PASSWORD: &str = "correct-horse-battery";

#[derive(Default)]
struct State {
    data: Vec<u8>,
    begun: bool,
    committed: bool,
    aborted: bool,
    fail_write: bool,
    fail_finish: bool,
}

struct Sink(Arc<Mutex<State>>);

impl UpdateSink for Sink {
    fn begin(&mut self, size: usize) -> Result<(), ()> {
        if size == 0 || size > 100_000 {
            return Err(());
        }
        self.0.lock().unwrap().begun = true;
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> Result<(), ()> {
        let mut state = self.0.lock().unwrap();
        if state.fail_write {
            return Err(());
        }
        state.data.extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), ()> {
        let mut state = self.0.lock().unwrap();
        if state.fail_finish {
            return Err(());
        }
        state.committed = true;
        Ok(())
    }

    fn abort(&mut self) {
        self.0.lock().unwrap().aborted = true;
    }
}

fn server() -> (TcpStream, Arc<Mutex<State>>, thread::JoinHandle<Result<(), esphome_ota::Error>>) {
    server_with(State::default(), false)
}

struct TestStream {
    stream: TcpStream,
    fail_final_response: bool,
}

impl Read for TestStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl Write for TestStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.fail_final_response && buffer == [0x45] {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "test disconnect"));
        }
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn server_with(initial: State, fail_final_response: bool) -> (TcpStream, Arc<Mutex<State>>, thread::JoinHandle<Result<(), esphome_ota::Error>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(initial));
    let remote = Arc::clone(&state);
    let task = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        esphome_ota::receive(&mut TestStream { stream, fail_final_response }, PASSWORD, [7; 32], &mut Sink(remote))
    });
    (TcpStream::connect(address).unwrap(), state, task)
}

fn read<const N: usize>(stream: &mut TcpStream) -> [u8; N] {
    let mut result = [0; N];
    stream.read_exact(&mut result).unwrap();
    result
}

fn authenticate(stream: &mut TcpStream, password: &str) -> u8 {
    stream.write_all(&[0x6c, 0x26, 0xf7, 0x5c, 0x45]).unwrap();
    assert_eq!(read::<2>(stream), [0, 2]);
    stream.write_all(&[0x02]).unwrap();
    assert_eq!(read::<1>(stream), [0x40]);
    assert_eq!(read::<1>(stream), [0x02]);
    let nonce = read::<64>(stream);
    let client_nonce = [b'a'; 64];
    let mut hasher = Sha256::new();
    hasher.update(password.as_bytes());
    hasher.update(nonce);
    hasher.update(client_nonce);
    let response = format!("{:x}", hasher.finalize());
    stream.write_all(&client_nonce).unwrap();
    stream.write_all(response.as_bytes()).unwrap();
    read::<1>(stream)[0]
}

fn prepare(stream: &mut TcpStream, data: &[u8], checksum: &str) {
    stream.write_all(&(data.len() as u32).to_be_bytes()).unwrap();
    assert_eq!(read::<1>(stream), [0x42]);
    stream.write_all(checksum.as_bytes()).unwrap();
    assert_eq!(read::<1>(stream), [0x43]);
}

#[test]
fn authenticated_upload_commits_only_after_checksum() {
    let (mut stream, state, task) = server();
    assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
    let data = vec![0x5a; 9000];
    let md5 = format!("{:x}", Md5::digest(&data));
    prepare(&mut stream, &data, &md5);
    stream.write_all(&data[..8192]).unwrap();
    assert_eq!(read::<1>(&mut stream), [0x47]);
    stream.write_all(&data[8192..]).unwrap();
    assert_eq!(read::<1>(&mut stream), [0x47]);
    assert_eq!(read::<2>(&mut stream), [0x44, 0x45]);
    task.join().unwrap().unwrap();
    let state = state.lock().unwrap();
    assert_eq!(state.data, data);
    assert!(state.committed);
    assert!(!state.aborted);
}

#[test]
fn wrong_password_does_not_begin_flash() {
    let (mut stream, state, task) = server();
    assert_eq!(authenticate(&mut stream, "wrong-password"), 0x82);
    assert!(task.join().unwrap().is_err());
    assert!(!state.lock().unwrap().begun);
}

#[test]
fn checksum_mismatch_aborts_without_committing() {
    let (mut stream, state, task) = server();
    assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
    let data = b"corrupted image";
    prepare(&mut stream, data, "00000000000000000000000000000000");
    stream.write_all(data).unwrap();
    assert_eq!(read::<1>(&mut stream), [0x47]);
    assert_eq!(read::<1>(&mut stream), [0x8b]);
    assert!(task.join().unwrap().is_err());
    let state = state.lock().unwrap();
    assert!(state.aborted);
    assert!(!state.committed);
}

#[test]
fn interrupted_upload_aborts_without_committing() {
    let (mut stream, state, task) = server();
    assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
    let data = vec![42; 9000];
    let md5 = format!("{:x}", Md5::digest(&data));
    prepare(&mut stream, &data, &md5);
    stream.write_all(&data[..100]).unwrap();
    stream.shutdown(Shutdown::Both).unwrap();
    assert!(task.join().unwrap().is_err());
    let state = state.lock().unwrap();
    assert!(state.aborted);
    assert!(!state.committed);
}

#[test]
fn invalid_image_sizes_do_not_begin_flash() {
    for size in [0u32, 100_001] {
        let (mut stream, state, task) = server();
        assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
        stream.write_all(&size.to_be_bytes()).unwrap();
        assert_eq!(read::<1>(&mut stream), [0x81]);
        assert!(matches!(task.join().unwrap(), Err(esphome_ota::Error::Prepare)));
        assert!(!state.lock().unwrap().begun);
    }
}

#[test]
fn unsupported_client_never_begins_flash() {
    let (mut stream, state, task) = server();
    stream.write_all(&[0x6c, 0x26, 0xf7, 0x5c, 0x45]).unwrap();
    assert_eq!(read::<2>(&mut stream), [0, 2]);
    stream.write_all(&[0]).unwrap();
    assert_eq!(read::<1>(&mut stream), [0x82]);
    assert!(matches!(task.join().unwrap(), Err(esphome_ota::Error::UnsupportedClient)));
    assert!(!state.lock().unwrap().begun);
}

#[test]
fn writer_failure_aborts_without_committing() {
    let (mut stream, state, task) = server_with(State { fail_write: true, ..State::default() }, false);
    assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
    let data = b"firmware";
    prepare(&mut stream, data, &format!("{:x}", Md5::digest(data)));
    stream.write_all(data).unwrap();
    assert_eq!(read::<1>(&mut stream), [0x83]);
    assert!(matches!(task.join().unwrap(), Err(esphome_ota::Error::Write)));
    let state = state.lock().unwrap();
    assert!(state.aborted);
    assert!(!state.committed);
}

#[test]
fn finish_failure_aborts_without_committing() {
    let (mut stream, state, task) = server_with(State { fail_finish: true, ..State::default() }, false);
    assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
    let data = b"firmware";
    prepare(&mut stream, data, &format!("{:x}", Md5::digest(data)));
    stream.write_all(data).unwrap();
    assert_eq!(read::<3>(&mut stream), [0x47, 0x44, 0x84]);
    assert!(matches!(task.join().unwrap(), Err(esphome_ota::Error::Finish)));
    let state = state.lock().unwrap();
    assert!(state.aborted);
    assert!(!state.committed);
}

#[test]
fn lost_final_response_reports_commit_without_aborting() {
    let (mut stream, state, task) = server_with(State::default(), true);
    assert_eq!(authenticate(&mut stream, PASSWORD), 0x41);
    let data = b"firmware";
    prepare(&mut stream, data, &format!("{:x}", Md5::digest(data)));
    stream.write_all(data).unwrap();
    assert_eq!(read::<2>(&mut stream), [0x47, 0x44]);
    assert!(matches!(task.join().unwrap(), Err(esphome_ota::Error::CommittedResponseLost(_))));
    let state = state.lock().unwrap();
    assert!(state.committed);
    assert!(!state.aborted);
}

#[test]
#[ignore = "requires the ESPHome Python package"]
fn installed_esphome_client_uploads() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(State::default()));
    let remote = Arc::clone(&state);
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        esphome_ota::receive(&mut stream, PASSWORD, [7; 32], &mut Sink(remote))
    });
    let code = r#"
import io, socket, sys
from pathlib import Path
from esphome.espota2 import perform_ota
with socket.create_connection(('127.0.0.1', int(sys.argv[1])), timeout=10) as sock:
    perform_ota(sock, 'correct-horse-battery', io.BytesIO(b'\x5a' * 9000), Path('test.bin'))
"#;
    let status = std::process::Command::new("python").args(["-c", code, &address.port().to_string()]).status().unwrap();
    assert!(status.success(), "ESPHome client failed: {status}");
    task.join().unwrap().unwrap();
    let state = state.lock().unwrap();
    assert_eq!(state.data, vec![0x5a; 9000]);
    assert!(state.committed);
}

#[test]
#[ignore = "requires the ESPHome Python package"]
fn esphome_cli_uploads_with_secrets_yaml() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(State::default()));
    let remote = Arc::clone(&state);
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        esphome_ota::receive(&mut stream, PASSWORD, [7; 32], &mut Sink(remote))
    });
    let dir = std::env::temp_dir().join(format!("esp32os-ota-cli-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let config = include_str!("../../firmware/esphome-ota.yaml")
        .replace("port: 3232", &format!("port: {}", address.port()));
    std::fs::write(dir.join("esphome-ota.yaml"), config).unwrap();
    std::fs::write(dir.join("secrets.yaml"), format!("esp32os_ota_password: {PASSWORD}\n")).unwrap();
    std::fs::write(dir.join("test.bin"), vec![0x5a; 9000]).unwrap();
    let status = std::process::Command::new("python")
        .current_dir(&dir)
        .args(["-m", "esphome", "upload", "esphome-ota.yaml", "--device", "127.0.0.1", "--file", "test.bin"])
        .status()
        .unwrap();
    assert!(status.success(), "ESPHome client failed: {status}");
    task.join().unwrap().unwrap();
    let state = state.lock().unwrap();
    assert_eq!(state.data, vec![0x5a; 9000]);
    assert!(state.committed);
    std::fs::remove_dir_all(dir).unwrap();
}
