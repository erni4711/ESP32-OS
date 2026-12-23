#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
use esp32os_app::{App, Error, IPC_FAILURE, IPC_REPLY, IPC_REQUEST, Result};

#[cfg(target_os = "none")]
esp32os_app::entry!(run);

#[cfg(target_os = "none")]
fn run(app: &App<'_>, arguments: &str) -> Result<()> {
    let ipc = app.ipc()?;
    let clock = app.clock()?;
    let server = match arguments {
        "server" => true,
        "client" => false,
        _ => return Err(Error::INVALID),
    };
    ipc.publish(if server { "ipc-example-server" } else { "ipc-example-client" }, 1)?;
    let deadline = clock.monotonic_ns().saturating_add(10_000_000_000);
    if !server {
        let peer = loop {
            match ipc.discover("ipc-example-server", 1) {
                Ok(peer) => break peer,
                Err(Error::NO_PEER) if clock.monotonic_ns() < deadline => {
                    app.event(20)?;
                }
                Err(error) => return Err(error),
            }
        };
        ipc.request(peer, 1, 5_000, b"ping")?;
    }
    let mut buffer = [0u8; 16];
    loop {
        match ipc.receive(&mut buffer) {
            Ok(message) if server && message.kind == IPC_REQUEST && &buffer[..message.length as usize] == b"ping" => {
                ipc.reply(message.peer, message.request_id, b"pong")?;
                break;
            }
            Ok(message) if !server && message.kind == IPC_REPLY && &buffer[..message.length as usize] == b"pong" => {
                break;
            }
            Ok(message) if message.kind == IPC_FAILURE => return Err(Error(message.status)),
            Ok(_) => return Err(Error::INVALID),
            Err(Error::EMPTY) if clock.monotonic_ns() < deadline => {
                app.event(20)?;
            }
            Err(Error::EMPTY) => return Err(Error::TIMEOUT),
            Err(error) => return Err(error),
        }
    }
    ipc.unpublish()?;
    app.log("IPC example completed")
}

#[cfg(not(target_os = "none"))]
fn main() {}
