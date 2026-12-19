//! Bounded Home Assistant state and command workers for the HATi preview.

use crate::hati_energy::{self, Source};
use crate::hati_camera::{self, Frame};
use crate::hati_ha::{self, Command, EntityState, Message};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_ENTITIES: usize = 70;
const MAX_COMMANDS: usize = 8;
const SUBSCRIPTION: u64 = 1;

#[derive(Clone, Debug)]
pub struct Entry {
    pub entity: String,
    pub state: Option<EntityState>,
    pub error: Option<String>,
    revision: u64,
}

#[derive(Clone, Debug)]
pub struct EnergyEntry {
    pub id: String,
    pub total: Option<f64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CameraEntry {
    pub entity: String,
    pub frame: Option<Arc<Frame>>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub connected: bool,
    pub error: Option<String>,
    pub entries: Vec<Entry>,
    pub energy: Vec<EnergyEntry>,
    pub cameras: Vec<CameraEntry>,
    pub revision: u64,
    pub command_error_revision: u64,
}

#[cfg(test)]
pub(crate) fn test_view(state: EntityState) -> View {
    View {
        connected: true,
        entries: vec![Entry { entity: state.entity_id.clone(), state: Some(state), error: None, revision: 0 }],
        ..View::default()
    }
}

struct Shared {
    view: View,
    config: Option<(String, String)>,
    generation: u64,
    epoch: u64,
    seed_round: u64,
    commands: VecDeque<(String, Command)>,
    command_in_flight: bool,
}

pub struct Client {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
}

fn lock<T>(shared: &Mutex<Shared>, f: impl FnOnce(&mut Shared) -> T) -> T {
    kern::geschuetzt(|| f(&mut shared.lock().unwrap_or_else(|error| error.into_inner())))
}

fn stopped(stop: &AtomicBool) -> bool {
    stop.load(Ordering::Acquire) || kern::prozess::ende_angefordert()
}

fn sleep(stop: &AtomicBool, duration: Duration) {
    let until = Instant::now() + duration;
    while !stopped(stop) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Client {
    pub fn start() -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(Shared {
            view: View::default(),
            config: None,
            generation: 0,
            epoch: 0,
            seed_round: 0,
            commands: VecDeque::new(),
            command_in_flight: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        for worker in [websocket_worker as fn(Arc<Mutex<Shared>>, Arc<AtomicBool>), seed_worker] {
            let data = Arc::clone(&shared);
            let cancelled = Arc::clone(&stop);
            if kern::sys::faden(32, Box::new(move || kern::geschuetzt(|| worker(data, cancelled)))) < 0 {
                stop.store(true, Ordering::Release);
                return Err("Could not start Home Assistant worker".into());
            }
        }
        let data = Arc::clone(&shared);
        let cancelled = Arc::clone(&stop);
        if kern::sys::faden(96, Box::new(move || kern::geschuetzt(|| camera_worker(data, cancelled)))) < 0 {
            stop.store(true, Ordering::Release);
            return Err("Could not start camera worker".into());
        }
        Ok(Self { shared, stop })
    }

    pub fn configure(&self, config: Option<(String, String)>, entities: &[String], energy: &[String], cameras: &[String]) -> Result<(), String> {
        if entities.len() > MAX_ENTITIES || entities.iter().any(|entity| !hati_ha::valid_entity_id(entity))
            || energy.len() > hati_energy::MAX_SOURCES || energy.iter().any(|id| !hati_energy::valid_id(id))
            || cameras.len() > hati_camera::MAX_CAMERAS
            || cameras.iter().any(|entity| !entity.starts_with("camera.") || !hati_ha::valid_entity_id(entity))
        {
            return Err("Invalid Home Assistant entity list".into());
        }
        lock(&self.shared, |shared| {
            if shared.config == config && shared.view.entries.iter().map(|entry| &entry.entity).eq(entities.iter())
                && shared.view.energy.iter().map(|entry| &entry.id).eq(energy.iter())
                && shared.view.cameras.iter().map(|entry| &entry.entity).eq(cameras.iter())
            {
                return;
            }
            shared.generation = shared.generation.wrapping_add(1);
            shared.epoch = shared.epoch.wrapping_add(1);
            shared.config = config;
            shared.view.connected = false;
            shared.view.error = None;
            shared.view.entries = entities
                .iter()
                .map(|entity| Entry { entity: entity.clone(), state: None, error: None, revision: 0 })
                .collect();
            shared.view.energy = energy.iter().map(|id| EnergyEntry { id: id.clone(), total: None, error: None }).collect();
            shared.view.cameras = cameras.iter().map(|entity| CameraEntry { entity: entity.clone(), frame: None, error: None }).collect();
            if shared.command_in_flight || !shared.commands.is_empty() {
                shared.view.command_error_revision = shared.view.command_error_revision.wrapping_add(1);
            }
            shared.commands.clear();
            shared.command_in_flight = false;
            shared.view.revision = shared.view.revision.wrapping_add(1);
        });
        Ok(())
    }

    pub fn view(&self) -> View {
        lock(&self.shared, |shared| shared.view.clone())
    }

    pub fn command(&self, entity: &str, command: impl Into<Command>) -> Result<(), String> {
        let command = command.into();
        hati_ha::service_message(2, entity, command.clone()).map_err(|_| "Invalid Home Assistant command")?;
        lock(&self.shared, |shared| {
            if !shared.view.connected {
                return Err("Home Assistant is not connected".into());
            }
            if !shared.view.entries.iter().any(|entry| entry.entity == entity) {
                return Err("Entity is not in this folder".into());
            }
            if shared.commands.len() == MAX_COMMANDS {
                return Err("Home Assistant command queue is full".into());
            }
            shared.commands.push_back((entity.to_owned(), command));
            Ok(())
        })
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn active(shared: &Mutex<Shared>, stop: &AtomicBool, generation: u64) -> bool {
    !stopped(stop) && lock(shared, |shared| shared.generation == generation)
}

fn receive_until(
    socket: &mut dyn hati_ha::Connection,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
    generation: u64,
    deadline: Instant,
) -> Result<Message, String> {
    while active(shared, stop, generation) && Instant::now() < deadline {
        if let Some(raw) = socket.receive()? {
            match hati_ha::parse_message(&raw).map_err(|error| format!("Invalid Home Assistant message: {error:?}"))? {
                Some(message) => return Ok(message),
                None => continue,
            }
        }
    }
    Err("Home Assistant connection timed out or was cancelled".into())
}

fn websocket_session(
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
    generation: u64,
    config: &(String, String),
) -> Result<(), String> {
    let mut socket = hati_ha::connect(&config.0)?;
    run_session(socket.as_mut(), shared, stop, generation, &config.1)
}

enum EnergyRequest {
    Preferences,
    Statistic(Source),
}

struct EnergyCycle {
    ids: Vec<String>,
    now: i64,
    sources: Vec<Source>,
    queue: VecDeque<Source>,
    values: Vec<(String, Result<f64, String>)>,
}

fn energy_error(shared: &Mutex<Shared>, generation: u64, message: &str) {
    lock(shared, |shared| {
        if shared.generation == generation {
            for entry in &mut shared.view.energy {
                entry.total = None;
                entry.error = Some(message.into());
            }
            shared.view.revision = shared.view.revision.wrapping_add(1);
        }
    });
}

fn energy_publish(shared: &Mutex<Shared>, generation: u64, cycle: EnergyCycle) {
    lock(shared, |shared| {
        if shared.generation != generation { return; }
        for entry in &mut shared.view.energy {
            let sources: Vec<_> = cycle.sources.iter().filter(|source| {
                if entry.id == "consumption_total" { source.electricity } else { source.id == entry.id }
            }).collect();
            let mut total = 0.0;
            let mut valid = !sources.is_empty();
            for source in sources {
                match cycle.values.iter().find(|(id, _)| id == &source.id).map(|(_, value)| value) {
                    Some(Ok(value)) => total += value,
                    _ => valid = false,
                }
            }
            entry.total = valid.then_some(total);
            entry.error = (!valid).then(|| "Energy statistic unavailable".into());
        }
        shared.view.revision = shared.view.revision.wrapping_add(1);
    });
}

fn run_session(
    socket: &mut dyn hati_ha::Connection,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
    generation: u64,
    token: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    if receive_until(socket, shared, stop, generation, deadline)? != Message::AuthRequired {
        return Err("Home Assistant did not request authentication".into());
    }
    socket.send(&hati_ha::auth_message(token).map_err(|_| "Invalid Home Assistant token")?)?;
    if receive_until(socket, shared, stop, generation, deadline)? != Message::AuthOk {
        return Err("Home Assistant authentication failed".into());
    }
    socket.send(&hati_ha::subscribe_message(SUBSCRIPTION).map_err(|_| "Invalid subscription")?)?;
    if receive_until(socket, shared, stop, generation, deadline)?
        != (Message::Result { id: SUBSCRIPTION, success: true })
    {
        return Err("Home Assistant subscription failed".into());
    }
    lock(shared, |shared| {
        if shared.generation == generation {
            shared.view.connected = true;
            shared.view.error = None;
            shared.epoch = shared.epoch.wrapping_add(1);
            shared.seed_round = shared.seed_round.wrapping_add(1);
            shared.view.revision = shared.view.revision.wrapping_add(1);
        }
    });

    let mut next_id = 2u64;
    let mut pending: Option<(u64, Instant)> = None;
    let mut energy_pending: Option<(u64, Instant, EnergyRequest)> = None;
    let mut energy_cycle: Option<EnergyCycle> = None;
    let mut last_energy: Option<Instant> = None;
    let mut ping: Option<(u64, Instant)> = None;
    let mut last_ping = Instant::now();
    while active(shared, stop, generation) {
        if pending.is_some_and(|(_, sent)| sent.elapsed() >= Duration::from_secs(15)) {
            return Err("Home Assistant command timed out".into());
        }
        if energy_pending.as_ref().is_some_and(|(_, sent, _)| sent.elapsed() >= Duration::from_secs(15)) {
            return Err("Home Assistant energy request timed out".into());
        }
        if ping.is_some_and(|(_, sent)| sent.elapsed() >= Duration::from_secs(15)) {
            return Err("Home Assistant connection timed out".into());
        }
        if pending.is_none() && energy_pending.is_none() {
            let command = lock(shared, |shared| {
                if shared.generation == generation && shared.view.connected {
                    let command = shared.commands.pop_front();
                    shared.command_in_flight = command.is_some();
                    command
                } else {
                    None
                }
            });
            if let Some((entity, command)) = command {
                let id = next_id;
                next_id = next_id.checked_add(1).ok_or("Home Assistant message ID exhausted")?;
                let message = hati_ha::service_message(id, &entity, command).map_err(|_| "Invalid command")?;
                socket.send(&message)?;
                pending = Some((id, Instant::now()));
            }
        }
        if pending.is_none() && energy_pending.is_none() {
            if let Some(cycle) = energy_cycle.as_mut() {
                if let Some(source) = cycle.queue.pop_front() {
                    let id = next_id;
                    next_id = next_id.checked_add(1).ok_or("Home Assistant message ID exhausted")?;
                    socket.send(&hati_energy::request(id, &source.id, cycle.now)?)?;
                    energy_pending = Some((id, Instant::now(), EnergyRequest::Statistic(source)));
                } else {
                    energy_publish(shared, generation, energy_cycle.take().expect("energy cycle exists"));
                }
            } else if last_energy.is_none_or(|last| last.elapsed() >= Duration::from_secs(60)) {
                let ids = lock(shared, |shared| shared.view.energy.iter().map(|entry| entry.id.clone()).collect::<Vec<_>>());
                if !ids.is_empty() {
                    let now = kern::zeit::unix();
                    last_energy = Some(Instant::now());
                    if now < 1_700_000_000 {
                        energy_error(shared, generation, "Energy statistics require a valid clock");
                    } else {
                        let id = next_id;
                        next_id = next_id.checked_add(1).ok_or("Home Assistant message ID exhausted")?;
                        socket.send(&serde_json::json!({"id": id, "type": "energy/get_prefs"}).to_string())?;
                        energy_cycle = Some(EnergyCycle { ids, now, sources: Vec::new(), queue: VecDeque::new(), values: Vec::new() });
                        energy_pending = Some((id, Instant::now(), EnergyRequest::Preferences));
                    }
                }
            }
        }
        if ping.is_none() && last_ping.elapsed() >= Duration::from_secs(30) {
            let id = next_id;
            next_id = next_id.checked_add(1).ok_or("Home Assistant message ID exhausted")?;
            socket.send(&serde_json::json!({"id": id, "type": "ping"}).to_string())?;
            ping = Some((id, Instant::now()));
            last_ping = Instant::now();
        }
        let Some(raw) = socket.receive()? else { continue };
        if raw.len() > hati_ha::MAX_MESSAGE_BYTES {
            return Err("Home Assistant message too large".into());
        }
        if let Some((expected, _, _)) = energy_pending.as_ref() {
            let value: serde_json::Value = serde_json::from_slice(&raw).map_err(|_| "Invalid Home Assistant message")?;
            if value.get("type").and_then(serde_json::Value::as_str) == Some("result")
                && value.get("id").and_then(serde_json::Value::as_u64) == Some(*expected)
            {
                let (_, _, request) = energy_pending.take().expect("energy request exists");
                let success = value.get("success").and_then(serde_json::Value::as_bool) == Some(true);
                let result = value.get("result").unwrap_or(&serde_json::Value::Null);
                match request {
                    EnergyRequest::Preferences => {
                        let sources = if success { hati_energy::sources(result) } else { Err("Energy preferences unavailable".into()) };
                        match sources {
                            Ok(sources) => {
                                let cycle = energy_cycle.as_mut().expect("energy cycle exists");
                                cycle.queue = sources.iter().filter(|source| cycle.ids.iter().any(|id| {
                                    id == &source.id || id == "consumption_total" && source.electricity
                                })).cloned().collect();
                                cycle.sources = sources;
                            }
                            Err(error) => {
                                energy_error(shared, generation, &error);
                                energy_cycle = None;
                            }
                        }
                    }
                    EnergyRequest::Statistic(source) => {
                        let total = if success { hati_energy::total(result, &source) } else { Err("Energy statistic request failed".into()) };
                        energy_cycle.as_mut().expect("energy cycle exists").values.push((source.id, total));
                    }
                }
                continue;
            }
        }
        match hati_ha::parse_message(&raw).map_err(|error| format!("Invalid Home Assistant message: {error:?}"))? {
            Some(Message::StateChanged { subscription, entity_id, state }) if subscription == SUBSCRIPTION => {
                lock(shared, |shared| {
                    if shared.generation == generation
                        && let Some(entry) = shared.view.entries.iter_mut().find(|entry| entry.entity == entity_id)
                    {
                        entry.state = state;
                        entry.error = None;
                        entry.revision = entry.revision.wrapping_add(1);
                        shared.view.revision = shared.view.revision.wrapping_add(1);
                    }
                });
            }
            Some(Message::Result { id, success }) if pending.is_some_and(|(expected, _)| id == expected) => {
                pending = None;
                lock(shared, |shared| {
                    if shared.generation == generation {
                        shared.command_in_flight = false;
                        shared.view.error = (!success).then(|| "Home Assistant rejected the command".into());
                        if !success {
                            shared.view.command_error_revision = shared.view.command_error_revision.wrapping_add(1);
                        }
                        shared.seed_round = shared.seed_round.wrapping_add(1);
                        shared.view.revision = shared.view.revision.wrapping_add(1);
                    }
                });
            }
            Some(Message::Pong { id }) if ping.is_some_and(|(expected, _)| id == expected) => ping = None,
            _ => {}
        }
    }
    Ok(())
}

fn websocket_worker(shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    let mut retry = 1;
    while !stopped(&stop) {
        let (config, generation) = lock(&shared, |shared| (shared.config.clone(), shared.generation));
        let Some(config) = config else {
            sleep(&stop, Duration::from_millis(250));
            continue;
        };
        let result = websocket_session(&shared, &stop, generation, &config);
        lock(&shared, |shared| {
            finish_session(shared, generation, &result);
        });
        if active(&shared, &stop, generation) {
            sleep(&stop, Duration::from_secs(retry));
            retry = (retry * 2).min(30);
        } else {
            retry = 1;
        }
    }
}

fn finish_session(shared: &mut Shared, generation: u64, result: &Result<(), String>) {
    if shared.generation != generation {
        return;
    }
    shared.view.connected = false;
    shared.epoch = shared.epoch.wrapping_add(1);
    if shared.command_in_flight || !shared.commands.is_empty() {
        shared.view.command_error_revision = shared.view.command_error_revision.wrapping_add(1);
    }
    shared.command_in_flight = false;
    shared.commands.clear();
    for entry in &mut shared.view.entries {
        entry.state = None;
        entry.revision = entry.revision.wrapping_add(1);
    }
    for entry in &mut shared.view.energy {
        entry.total = None;
        entry.error = Some("Home Assistant disconnected".into());
    }
    for entry in &mut shared.view.cameras {
        entry.frame = None;
        entry.error = Some("Home Assistant disconnected".into());
    }
    if let Err(error) = result {
        shared.view.error = Some(error.clone());
        kern::sys::debug_text(&format!("HATi: {error}"));
    }
    shared.view.revision = shared.view.revision.wrapping_add(1);
}

fn seed_worker(shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    let mut last = (u64::MAX, u64::MAX);
    let mut last_refresh = Instant::now();
    while !stopped(&stop) {
        let snapshot = lock(&shared, |shared| {
            if !shared.view.connected {
                return None;
            }
            let config = shared.config.clone()?;
            Some((config, shared.generation, shared.epoch, shared.seed_round, shared.view.entries.clone()))
        });
        let Some((config, generation, epoch, round, entries)) = snapshot else {
            sleep(&stop, Duration::from_millis(250));
            continue;
        };
        if last == (epoch, round) && last_refresh.elapsed() < Duration::from_secs(60) {
            sleep(&stop, Duration::from_millis(250));
            continue;
        }
        last = (epoch, round);
        last_refresh = Instant::now();
        for entry in entries {
            if stopped(&stop) || !lock(&shared, |shared| seed_current(shared, generation, epoch, round)) {
                break;
            }
            let url = format!("{}/api/states/{}", config.0.trim_end_matches('/'), entry.entity);
            let result =
                kern::abruf::hati_bearer_text(&url, &config.1, hati_ha::MAX_MESSAGE_BYTES).and_then(|(status, body)| {
                    if status != 200 {
                        return Err(format!("Home Assistant state request failed ({status})"));
                    }
                    hati_ha::parse_initial_state(body.as_bytes(), &entry.entity)
                        .map_err(|error| format!("Invalid Home Assistant state: {error:?}"))
                });
            lock(&shared, |shared| apply_seed(shared, generation, epoch, round, &entry, result));
        }
    }
}

fn camera_worker(shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    let mut index = 0usize;
    while !stopped(&stop) {
        let next = lock(&shared, |shared| {
            if !shared.view.connected || shared.view.cameras.is_empty() { return None; }
            let config = shared.config.clone()?;
            index %= shared.view.cameras.len();
            let entity = shared.view.cameras[index].entity.clone();
            index += 1;
            Some((config, shared.generation, shared.epoch, entity))
        });
        if let Some((config, generation, epoch, entity)) = next {
            let url = format!("{}/api/camera_proxy/{entity}", config.0.trim_end_matches('/'));
            let frame = kern::abruf::hati_bearer_bytes(&url, &config.1, kern::abruf::MAX_HATI_IMAGE_BYTES)
                .and_then(|(status, bytes)| {
                    if status != 200 { return Err(format!("Camera request failed ({status})")); }
                    if stopped(&stop) || !lock(&shared, |shared| shared.generation == generation && shared.epoch == epoch && shared.view.connected) {
                        return Err("Camera request superseded".into());
                    }
                    hati_camera::decode(&bytes).map(Arc::new)
                });
            lock(&shared, |shared| apply_camera(shared, generation, epoch, &entity, frame));
        }
        sleep(&stop, Duration::from_secs(2));
    }
}

fn apply_camera(shared: &mut Shared, generation: u64, epoch: u64, entity: &str, frame: Result<Arc<Frame>, String>) {
    if shared.generation != generation || shared.epoch != epoch || !shared.view.connected { return; }
    if let Some(entry) = shared.view.cameras.iter_mut().find(|entry| entry.entity == entity) {
        match frame {
            Ok(frame) => { entry.frame = Some(frame); entry.error = None; }
            Err(error) => { entry.frame = None; entry.error = Some(error); }
        }
        shared.view.revision = shared.view.revision.wrapping_add(1);
    }
}

fn seed_current(shared: &Shared, generation: u64, epoch: u64, round: u64) -> bool {
    shared.generation == generation && shared.epoch == epoch && shared.seed_round == round && shared.view.connected
}

fn apply_seed(
    shared: &mut Shared,
    generation: u64,
    epoch: u64,
    round: u64,
    entry: &Entry,
    result: Result<EntityState, String>,
) {
    if !seed_current(shared, generation, epoch, round) {
        return;
    }
    if let Some(current) = shared.view.entries.iter_mut().find(|current| current.entity == entry.entity)
        && current.revision == entry.revision
    {
        match result {
            Ok(state) => {
                current.state = Some(state);
                current.error = None;
            }
            Err(error) => {
                current.state = None;
                current.error = Some(error);
            }
        }
        current.revision = current.revision.wrapping_add(1);
        shared.view.revision = shared.view.revision.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hati_ha::LightCommand;

    fn shared() -> Arc<Mutex<Shared>> {
        Arc::new(Mutex::new(Shared {
            view: View {
                entries: vec![Entry { entity: "light.room".into(), state: None, error: None, revision: 0 }],
                ..View::default()
            },
            config: Some(("https://example.test".into(), "test-token".into())),
            generation: 1,
            epoch: 0,
            seed_round: 0,
            commands: VecDeque::new(),
            command_in_flight: false,
        }))
    }

    fn state(value: &str) -> EntityState {
        EntityState {
            entity_id: "light.room".into(),
            state: value.into(),
            unit: None,
            brightness: None,
            color_temperature: None,
            rgb: None,
            climate: None,
            detail: None,
        }
    }

    #[test]
    fn camera_results_cannot_survive_folder_change_or_disconnect() {
        let shared = shared();
        lock(&shared, |shared| {
            shared.view.connected = true;
            shared.view.cameras.push(CameraEntry { entity: "camera.front".into(), frame: None, error: None });
            let frame = || Arc::new(Frame { width: 1, height: 1, pixels: vec![0, 0] });
            let generation = shared.generation;
            let epoch = shared.epoch;
            apply_camera(shared, generation, epoch, "camera.front", Ok(frame()));
            assert!(shared.view.cameras[0].frame.is_some());
            shared.generation += 1;
            shared.view.cameras[0].frame = None;
            apply_camera(shared, generation, epoch, "camera.front", Ok(frame()));
            assert!(shared.view.cameras[0].frame.is_none());
            let current = shared.generation;
            finish_session(shared, current, &Ok(()));
            apply_camera(shared, current, epoch, "camera.front", Ok(frame()));
            assert!(shared.view.cameras[0].frame.is_none());
            assert_eq!(shared.view.cameras[0].error.as_deref(), Some("Home Assistant disconnected"));
        });
    }

    #[test]
    fn camera_configuration_accepts_only_four_valid_camera_entities() {
        let client = Client { shared: shared(), stop: Arc::new(AtomicBool::new(false)) };
        let mut cameras: Vec<_> = (0..4).map(|i| format!("camera.room_{i}")).collect();
        assert!(client.configure(None, &[], &[], &cameras).is_ok());
        cameras.push("camera.extra".into());
        assert!(client.configure(None, &[], &[], &cameras).is_err());
        cameras[0] = "camera.front/other-host".into();
        cameras.pop();
        assert!(client.configure(None, &[], &[], &cameras).is_err());
    }

    enum Step {
        Frame(&'static str),
        QueueCommand,
        QueueClimateCommand,
        Reconfigure,
        ReconfigureResult,
        Stop,
    }

    struct MockSocket {
        shared: Arc<Mutex<Shared>>,
        stop: Arc<AtomicBool>,
        steps: VecDeque<Step>,
        sent: Vec<String>,
    }

    impl hati_ha::Connection for MockSocket {
        fn send(&mut self, message: &str) -> Result<(), String> {
            self.sent.push(message.to_owned());
            Ok(())
        }

        fn receive(&mut self) -> Result<Option<Vec<u8>>, String> {
            let frame = match self.steps.pop_front().expect("unexpected receive") {
                Step::Frame(frame) => frame,
                Step::QueueCommand => {
                    lock(&self.shared, |shared| {
                        shared.commands.push_back(("light.room".into(), LightCommand::TurnOn.into()));
                    });
                    r#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":{"entity_id":"light.room","state":"off"}}}}"#
                }
                Step::QueueClimateCommand => {
                    lock(&self.shared, |shared| {
                        shared.commands.push_back(("climate.room".into(), Command::ClimateTemperature(21.5)));
                    });
                    r#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"climate.room","new_state":{"entity_id":"climate.room","state":"heat","attributes":{"current_temperature":19.2,"temperature":20}}}}}"#
                }
                Step::Reconfigure => {
                    lock(&self.shared, |shared| {
                        shared.generation += 1;
                        shared.view.entries[0].state = Some(state("new"));
                        shared.view.connected = false;
                        shared.commands.push_back(("light.room".into(), LightCommand::TurnOff.into()));
                    });
                    r#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.room","new_state":{"entity_id":"light.room","state":"old"}}}}"#
                }
                Step::ReconfigureResult => {
                    lock(&self.shared, |shared| {
                        shared.generation += 1;
                        shared.view.error = Some("new connection error".into());
                        shared.view.connected = false;
                    });
                    r#"{"type":"result","id":2,"success":false}"#
                }
                Step::Stop => {
                    self.stop.store(true, Ordering::Release);
                    return Ok(None);
                }
            };
            Ok(Some(frame.as_bytes().to_vec()))
        }
    }

    fn mock(shared: &Arc<Mutex<Shared>>, stop: &Arc<AtomicBool>, steps: Vec<Step>) -> MockSocket {
        MockSocket { shared: Arc::clone(shared), stop: Arc::clone(stop), steps: steps.into(), sent: Vec::new() }
    }

    #[test]
    fn session_authenticates_subscribes_updates_state_and_reports_rejected_commands() {
        let shared = shared();
        let stop = Arc::new(AtomicBool::new(false));
        let mut socket = mock(
            &shared,
            &stop,
            vec![
                Step::Frame(r#"{"type":"auth_required"}"#),
                Step::Frame(r#"{"type":"auth_ok"}"#),
                Step::Frame(r#"{"type":"result","id":1,"success":true}"#),
                Step::QueueCommand,
                Step::Frame(r#"{"type":"result","id":99,"success":true}"#),
                Step::Frame(r#"{"type":"result","id":2,"success":false}"#),
                Step::Stop,
            ],
        );
        run_session(&mut socket, &shared, &stop, 1, "test-token").unwrap();
        let messages: Vec<serde_json::Value> =
            socket.sent.iter().map(|message| serde_json::from_str(message).unwrap()).collect();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["type"], "auth");
        assert_eq!(messages[1]["type"], "subscribe_events");
        assert_eq!(messages[2]["service"], "turn_on");
        lock(&shared, |shared| {
            assert_eq!(shared.view.entries[0].state, Some(state("off")));
            assert_eq!(shared.view.error.as_deref(), Some("Home Assistant rejected the command"));
            assert_eq!(shared.view.command_error_revision, 1);
            assert_eq!(shared.seed_round, 2);
        });
    }

    #[test]
    fn energy_statistics_share_the_authenticated_session() {
        let shared = shared();
        lock(&shared, |shared| {
            shared.view.energy = ["sensor.import", "sensor.export", "consumption_total"].into_iter()
                .map(|id| EnergyEntry { id: id.into(), total: None, error: None }).collect();
        });
        let stop = Arc::new(AtomicBool::new(false));
        let mut socket = mock(&shared, &stop, vec![
            Step::Frame(r#"{"type":"auth_required"}"#),
            Step::Frame(r#"{"type":"auth_ok"}"#),
            Step::Frame(r#"{"type":"result","id":1,"success":true}"#),
            Step::Frame(r#"{"type":"result","id":2,"success":true,"result":{"energy_sources":[{"type":"grid","flow_from":[{"stat_energy_from":"sensor.import"}],"flow_to":[{"stat_energy_to":"sensor.export"}]}]}}"#),
            Step::Frame(r#"{"type":"result","id":3,"success":true,"result":{"sensor.import":[{"start":1800000000000,"change":3.0}]}}"#),
            Step::Frame(r#"{"type":"result","id":4,"success":true,"result":{"sensor.export":[{"start":1800000000000,"change":1.0}]}}"#),
            Step::Stop,
        ]);
        run_session(&mut socket, &shared, &stop, 1, "test-token").unwrap();
        let messages: Vec<serde_json::Value> = socket.sent.iter().map(|message| serde_json::from_str(message).unwrap()).collect();
        assert_eq!(messages[2]["type"], "energy/get_prefs");
        assert_eq!(messages[3]["statistic_ids"][0], "sensor.import");
        lock(&shared, |shared| {
            assert_eq!(shared.view.energy.iter().map(|entry| entry.total).collect::<Vec<_>>(), [Some(3.0), Some(-1.0), Some(2.0)]);
        });
    }

    #[test]
    fn old_session_cannot_apply_events_after_reconfiguration() {
        let shared = shared();
        let stop = Arc::new(AtomicBool::new(false));
        let mut socket = mock(
            &shared,
            &stop,
            vec![
                Step::Frame(r#"{"type":"auth_required"}"#),
                Step::Frame(r#"{"type":"auth_ok"}"#),
                Step::Frame(r#"{"type":"result","id":1,"success":true}"#),
                Step::Reconfigure,
            ],
        );
        run_session(&mut socket, &shared, &stop, 1, "test-token").unwrap();
        lock(&shared, |shared| {
            assert_eq!(shared.view.entries[0].state, Some(state("new")));
            assert_eq!(shared.commands.len(), 1);
        });
    }

    #[test]
    fn climate_updates_and_commands_use_the_shared_session() {
        let shared = shared();
        lock(&shared, |shared| shared.view.entries[0].entity = "climate.room".into());
        let stop = Arc::new(AtomicBool::new(false));
        let mut socket = mock(
            &shared,
            &stop,
            vec![
                Step::Frame(r#"{"type":"auth_required"}"#),
                Step::Frame(r#"{"type":"auth_ok"}"#),
                Step::Frame(r#"{"type":"result","id":1,"success":true}"#),
                Step::QueueClimateCommand,
                Step::Frame(r#"{"type":"result","id":2,"success":true}"#),
                Step::Stop,
            ],
        );
        run_session(&mut socket, &shared, &stop, 1, "test-token").unwrap();
        let command: serde_json::Value = serde_json::from_str(&socket.sent[2]).unwrap();
        assert_eq!(command["service"], "set_temperature");
        assert_eq!(command["service_data"]["temperature"], 21.5);
        lock(&shared, |shared| {
            let climate = shared.view.entries[0].state.as_ref().unwrap().climate.as_ref().unwrap();
            assert_eq!(climate.current_temperature, Some(19.2));
            assert_eq!(climate.temperature, Some(20.0));
        });
    }

    #[test]
    fn old_command_result_cannot_overwrite_reconfigured_view() {
        let shared = shared();
        let stop = Arc::new(AtomicBool::new(false));
        let mut socket = mock(
            &shared,
            &stop,
            vec![
                Step::Frame(r#"{"type":"auth_required"}"#),
                Step::Frame(r#"{"type":"auth_ok"}"#),
                Step::Frame(r#"{"type":"result","id":1,"success":true}"#),
                Step::QueueCommand,
                Step::ReconfigureResult,
            ],
        );
        run_session(&mut socket, &shared, &stop, 1, "test-token").unwrap();
        lock(&shared, |shared| {
            assert_eq!(shared.view.error.as_deref(), Some("new connection error"));
            assert_eq!(shared.view.command_error_revision, 0);
            assert_eq!(shared.seed_round, 1);
        });
    }

    #[test]
    fn stale_seed_cannot_overwrite_newer_event_or_refresh() {
        let shared = shared();
        lock(&shared, |shared| {
            shared.view.connected = true;
            shared.epoch = 3;
            shared.seed_round = 4;
            let entry = shared.view.entries[0].clone();

            shared.view.entries[0].state = Some(state("event"));
            shared.view.entries[0].revision += 1;
            apply_seed(shared, 1, 3, 4, &entry, Ok(state("stale")));
            assert_eq!(shared.view.entries[0].state, Some(state("event")));

            let entry = shared.view.entries[0].clone();
            shared.seed_round += 1;
            apply_seed(shared, 1, 3, 4, &entry, Ok(state("stale")));
            assert_eq!(shared.view.entries[0].state, Some(state("event")));

            apply_seed(shared, 1, 3, 5, &entry, Ok(state("fresh")));
            assert_eq!(shared.view.entries[0].state, Some(state("fresh")));
        });
    }

    #[test]
    fn command_queue_rejects_disconnected_unknown_and_excess_commands() {
        let shared = shared();
        let client = Client { shared: Arc::clone(&shared), stop: Arc::new(AtomicBool::new(false)) };
        assert!(client.command("light.room", LightCommand::TurnOn).is_err());
        lock(&shared, |shared| shared.view.connected = true);
        assert!(client.command("light.other", LightCommand::TurnOn).is_err());
        for _ in 0..MAX_COMMANDS {
            client.command("light.room", LightCommand::TurnOn).unwrap();
        }
        assert_eq!(
            client.command("light.room", LightCommand::TurnOn).unwrap_err(),
            "Home Assistant command queue is full"
        );
    }

    #[test]
    fn disconnect_reports_unconfirmed_commands_and_clears_stale_state() {
        let shared = shared();
        lock(&shared, |shared| {
            shared.view.connected = true;
            shared.view.entries[0].state = Some(state("on"));
            shared.command_in_flight = true;
            shared.commands.push_back(("light.room".into(), LightCommand::TurnOff.into()));
            finish_session(shared, 1, &Err("connection lost".into()));
            assert!(!shared.view.connected);
            assert_eq!(shared.view.entries[0].state, None);
            assert_eq!(shared.view.command_error_revision, 1);
            assert!(!shared.command_in_flight);
            assert!(shared.commands.is_empty());
        });
    }

    #[test]
    fn reconfiguration_reports_discarded_commands() {
        let shared = shared();
        let client = Client { shared: Arc::clone(&shared), stop: Arc::new(AtomicBool::new(false)) };
        lock(&shared, |shared| {
            shared.view.connected = true;
            shared.commands.push_back(("light.room".into(), LightCommand::TurnOn.into()));
        });
        client.configure(None, &[], &[], &[]).unwrap();
        lock(&shared, |shared| {
            assert_eq!(shared.view.command_error_revision, 1);
            assert!(shared.commands.is_empty());
        });
    }

    #[test]
    fn climate_and_battery_entities_fit_the_bounded_list() {
        let client = Client { shared: shared(), stop: Arc::new(AtomicBool::new(false)) };
        let mut entities: Vec<_> = (0..35).flat_map(|i| [format!("climate.room_{i}"), format!("sensor.room_{i}_battery")]).collect();
        assert!(client.configure(None, &entities, &[], &[]).is_ok());
        entities.push("sensor.extra".into());
        assert!(client.configure(None, &entities, &[], &[]).is_err());
    }
}
