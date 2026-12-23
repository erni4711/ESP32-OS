use esp32os_app::{App, ClockWithSleep, Error, IPC_EVENT, IPC_PEER_EXIT, Ipc, Result};
use hati_core::{
    gallery::{OwnedSource, Source},
    gallery_worker::{self, Message},
};

const DESKTOP: &str = "hati.desktop.preview";
const TIMEOUT_NS: u64 = 5_000_000_000;

pub struct Config {
    pub source: OwnedSource,
    pub index: u32,
    pub interval: u32,
}

pub struct Link<'a> {
    ipc: Ipc<'a>,
    clock: ClockWithSleep<'a>,
    desktop: u32,
    generation: u64,
}

impl<'a> Link<'a> {
    pub fn connect_for(app: &'a App<'a>, kind: hati_core::gallery_worker::AppKind) -> Result<(Self, Config)> {
        let ipc = app.ipc_with_peer_watch()?;
        let clock = app.clock_with_sleep()?;
        ipc.publish(kind.fullscreen_endpoint(), 1)?;
        let desktop = ipc.discover(DESKTOP, 1)?;
        ipc.watch_peer(desktop)?;
        let mut link = Self { ipc, clock, desktop, generation: 0 };
        link.send(Message::Ready)?;
        let deadline = link.clock.monotonic_ns().saturating_add(TIMEOUT_NS);
        loop {
            if link.clock.monotonic_ns() >= deadline {
                return Err(Error::TIMEOUT);
            }
            let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
            match link.ipc.receive(&mut bytes) {
                Ok(message) if message.peer != desktop => continue,
                Ok(message) if message.peer == desktop && message.kind == IPC_PEER_EXIT => {
                    return Err(Error::CANCELLED);
                }
                Ok(message) if message.peer == desktop && message.kind == IPC_EVENT => {
                    let (generation, index, interval, source) =
                        match gallery_worker::decode(&bytes[..message.length as usize]) {
                            Some(Message::FullscreenStart { generation, index, interval, folder }) => {
                                (generation, index, interval, Source::SdFolder(folder))
                            }
                            Some(Message::FullscreenHa { generation, index, interval, source }) => {
                                (generation, index, interval, source)
                            }
                            _ => return Err(Error::INVALID),
                        };
                    if !kind.accepts(source) || (kind == hati_core::gallery_worker::AppKind::Camera && interval != 2) {
                        return Err(Error::INVALID);
                    }
                    let source = OwnedSource::new(source).map_err(|_| Error(-30))?;
                    link.generation = generation;
                    return Ok((link, Config { source, index, interval }));
                }
                Ok(_) => return Err(Error::INVALID),
                Err(Error::EMPTY) if link.clock.monotonic_ns() < deadline => link.clock.sleep_ms(10)?,
                Err(Error::EMPTY) => return Err(Error::TIMEOUT),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn peer(&self) -> u32 {
        self.desktop
    }

    fn send(&self, message: Message<'_>) -> Result<()> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        let size = gallery_worker::encode(message, &mut bytes).ok_or(Error::INVALID)?;
        let deadline = self.clock.monotonic_ns().saturating_add(TIMEOUT_NS);
        loop {
            match self.ipc.event(self.desktop, &bytes[..size]) {
                Ok(()) => return Ok(()),
                Err(Error::BUSY) if self.clock.monotonic_ns() < deadline => self.clock.sleep_ms(10)?,
                Err(error) => return Err(error),
            }
        }
    }

    pub fn check(&self) -> Result<()> {
        let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
        match self.ipc.receive(&mut bytes) {
            Err(Error::EMPTY) => Ok(()),
            Ok(message) if message.peer != self.desktop => Ok(()),
            Ok(message) if message.peer == self.desktop && message.kind == IPC_PEER_EXIT => Err(Error::CANCELLED),
            Ok(_) => Err(Error::INVALID),
            Err(error) => Err(error),
        }
    }

    pub fn finish(&self, index: u32) -> Result<()> {
        self.send(Message::Selection { generation: self.generation, index })?;
        let deadline = self.clock.monotonic_ns().saturating_add(TIMEOUT_NS);
        loop {
            if self.clock.monotonic_ns() >= deadline {
                return Err(Error::TIMEOUT);
            }
            let mut bytes = [0; esp32os_app::IPC_MAX_PAYLOAD];
            match self.ipc.receive(&mut bytes) {
                Ok(message) if message.peer != self.desktop => continue,
                Ok(message) if message.peer == self.desktop && message.kind == IPC_PEER_EXIT => {
                    return Err(Error::CANCELLED);
                }
                Ok(message)
                    if message.peer == self.desktop
                        && message.kind == IPC_EVENT
                        && gallery_worker::decode(&bytes[..message.length as usize])
                            == Some(Message::Acknowledge { generation: self.generation }) =>
                {
                    return Ok(());
                }
                Ok(_) => return Err(Error::INVALID),
                Err(Error::EMPTY) if self.clock.monotonic_ns() < deadline => self.clock.sleep_ms(10)?,
                Err(Error::EMPTY) => return Err(Error::TIMEOUT),
                Err(error) => return Err(error),
            }
        }
    }
}
