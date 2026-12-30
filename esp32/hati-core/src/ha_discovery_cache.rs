//! Bounded, transactional Home Assistant discovery files.

use alloc::{format, string::String, vec::Vec};
use crate::{gallery, gallery_media_json::{self, EntityChoice, Input}, ha, ha_state_stream};

pub const PAGE_SIZE: usize = 8;
const MAX_PAGE_BYTES: usize = 8192;
const MAX_TRANSFER_BYTES: usize = 4096;
const MANIFEST: &str = "manifest.json";
const MAX_MANIFEST_BYTES: usize = 16384;
const LEGACY_LIMITS: [usize; 6] = [
    gallery::MAX_CAMERAS,
    gallery::MAX_SWITCHES,
    gallery::MAX_CLIMATES,
    gallery::MAX_SENSORS,
    gallery::MAX_MEDIA_PLAYERS,
    512,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Category {
    Cameras,
    Switches,
    Climates,
    Sensors,
    MediaPlayers,
    OtherEntities,
}

pub trait Store {
    type Error;
    fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error>;
    fn reset(&self, name: &str) -> Result<(), Self::Error>;
    fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<(), Self::Error>;
    fn publish(&self, data: &[u8]) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<I, S> {
    Input(I),
    Storage(S),
    Invalid,
    TooLarge,
    NoMemory,
    RemoteFailure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    generation: u8,
    source: Option<[u8; 32]>,
    counts: [usize; 6],
    overflow: u8,
    indexed: bool,
    lengths: [u32; 6],
    offsets: [Vec<u32>; 6],
}

impl Manifest {
    pub fn belongs_to(&self, source: [u8; 32]) -> bool {
        self.source == Some(source)
    }

    pub fn count(&self, category: Category) -> usize {
        self.counts[category as usize]
    }

    pub fn overflowed(&self, category: Category) -> bool {
        self.overflow & (1 << category as usize) != 0
    }

    pub fn read_category<S: Store + ?Sized>(
        &self, store: &S, category: Category, offset: u32, output: &mut [u8],
    ) -> Result<(u32, usize), Error<(), S::Error>> {
        let length = self.lengths[category as usize];
        if length < 2 { return Err(Error::Invalid); }
        if offset > length { return Err(Error::Invalid); }
        let limit = output.len().min(MAX_TRANSFER_BYTES).min((length - offset) as usize);
        if limit == 0 { return Ok((length, 0)); }
        let count = store.read(&self.file_name(category as usize), offset, &mut output[..limit])
            .map_err(Error::Storage)?.ok_or(Error::Invalid)?;
        if count == 0 || count > limit { return Err(Error::Invalid); }
        Ok((length, count))
    }

    fn matches_category(category: Category, id: &str) -> bool {
        let domain = id.split_once('.').map(|(domain, _)| domain).unwrap_or("");
        match category {
            Category::Cameras => domain == "camera",
            Category::Switches => matches!(domain, "switch" | "light" | "input_boolean"),
            Category::Climates => domain == "climate",
            Category::Sensors => matches!(domain, "sensor" | "binary_sensor"),
            Category::MediaPlayers => domain == "media_player",
            Category::OtherEntities => matches!(
                domain, "scene" | "script" | "weather" | "cover" | "image" | "camera" | "select" | "button"
            ),
        }
    }

    fn file_name(&self, category: usize) -> String {
        format!("g{}-c{}.json", self.generation, category)
    }

    fn index_name(&self, category: usize) -> String {
        format!("g{}-c{}.idx", self.generation, category)
    }
}

fn read_bounded<S: Store + ?Sized>(
    store: &S, name: &str, limit: usize, chunk: &mut [u8],
) -> Result<Option<Vec<u8>>, Error<(), S::Error>> {
    let mut bytes = Vec::new();
    if chunk.is_empty() { return Err(Error::Invalid); }
    loop {
        let capacity = chunk.len().min(limit.saturating_sub(bytes.len()));
        let requested = capacity.max(1);
        let Some(count) = store.read(name, bytes.len() as u32, &mut chunk[..requested]).map_err(Error::Storage)?
        else { return if bytes.is_empty() { Ok(None) } else { Err(Error::Invalid) } };
        if count > requested { return Err(Error::Invalid); }
        if capacity == 0 { return if count == 0 { Ok(Some(bytes)) } else { Err(Error::TooLarge) }; }
        bytes.try_reserve(count).map_err(|_| Error::NoMemory)?;
        bytes.extend_from_slice(&chunk[..count]);
        if count == 0 { return Ok(Some(bytes)); }
    }
}

fn read_exact<S: Store + ?Sized>(
    store: &S, name: &str, offset: u32, output: &mut [u8],
) -> Result<(), Error<(), S::Error>> {
    let mut read = 0;
    while read < output.len() {
        let at = offset.checked_add(read as u32).ok_or(Error::Invalid)?;
        let count = store.read(name, at, &mut output[read..]).map_err(Error::Storage)?.ok_or(Error::Invalid)?;
        if count == 0 || count > output.len() - read { return Err(Error::Invalid); }
        read += count;
    }
    Ok(())
}

fn previous<S: Store + ?Sized>(store: &S) -> Result<Option<Manifest>, Error<(), S::Error>> {
    previous_with_buffer(store, &mut [0; 512])
}

fn previous_with_buffer<S: Store + ?Sized>(store: &S, scratch: &mut [u8]) -> Result<Option<Manifest>, Error<(), S::Error>> {
    let Some(bytes) = read_bounded(store, MANIFEST, MAX_MANIFEST_BYTES, scratch)? else { return Ok(None) };
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    let version = value.get("version").and_then(|v| v.as_u64()).filter(|v| (1..=4).contains(v)).ok_or(Error::Invalid)?;
    let generation = value.get("generation").and_then(|v| v.as_u64()).filter(|v| *v <= 1).ok_or(Error::Invalid)? as u8;
    let source = if version == 3 || (version == 4 && !value.get("source").ok_or(Error::Invalid)?.is_null()) {
        let bytes = value.get("source").and_then(|v| v.as_array()).filter(|v| v.len() == 32).ok_or(Error::Invalid)?;
        let mut source = [0; 32];
        for (target, value) in source.iter_mut().zip(bytes) {
            *target = value.as_u64().and_then(|value| u8::try_from(value).ok()).ok_or(Error::Invalid)?;
        }
        Some(source)
    } else {
        None
    };
    let values = value.get("counts").and_then(|v| v.as_array()).filter(|v| v.len() == LEGACY_LIMITS.len()).ok_or(Error::Invalid)?;
    let mut counts = [0; 6];
    for (index, value) in values.iter().enumerate() {
        counts[index] = value.as_u64().and_then(|v| usize::try_from(v).ok())
            .filter(|v| *v <= if version == 4 { gallery::MAX_DISCOVERY_CACHE_BYTES } else { LEGACY_LIMITS[index] })
            .ok_or(Error::Invalid)?;
    }
    let overflow = match value.get("overflow") {
        None => 0,
        Some(value) => value.as_u64().filter(|value| *value < (1 << LEGACY_LIMITS.len()))
            .ok_or(Error::Invalid)? as u8,
    };
    let mut offsets: [Vec<u32>; 6] = core::array::from_fn(|_| Vec::new());
    let mut lengths = [0; 6];
    if version == 4 {
        let values = value.get("lengths").and_then(|v| v.as_array()).filter(|v| v.len() == 6).ok_or(Error::Invalid)?;
        for (index, value) in values.iter().enumerate() {
            lengths[index] = value.as_u64().and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v >= 2 && *v as usize <= gallery::MAX_DISCOVERY_CACHE_BYTES)
                .ok_or(Error::Invalid)?;
            if counts[index] > lengths[index] as usize { return Err(Error::Invalid); }
        }
    } else if version >= 2 {
        let rows = value.get("offsets").and_then(|v| v.as_array()).filter(|v| v.len() == 6).ok_or(Error::Invalid)?;
        for (category, row) in rows.iter().enumerate() {
            let entries = row.as_array().ok_or(Error::Invalid)?;
            if entries.len() != counts[category].div_ceil(PAGE_SIZE) + 1 { return Err(Error::Invalid); }
            offsets[category].try_reserve_exact(entries.len()).map_err(|_| Error::NoMemory)?;
            for entry in entries {
                let offset = entry.as_u64().and_then(|v| u32::try_from(v).ok()).filter(|v| *v <= 1024 * 1024)
                    .ok_or(Error::Invalid)?;
                if offsets[category].last().is_some_and(|last| offset <= *last) { return Err(Error::Invalid); }
                offsets[category].push(offset);
            }
            if offsets[category].first() != Some(&1) { return Err(Error::Invalid); }
            lengths[category] = offsets[category].last().and_then(|v| v.checked_add(1)).ok_or(Error::Invalid)?;
        }
    }
    Ok(Some(Manifest { generation, source, counts, overflow, indexed: version == 4, lengths, offsets }))
}

/// Load a complete cache without retaining its entity lists in memory.
pub fn load<S: Store + ?Sized>(store: &S) -> Result<Option<Manifest>, Error<(), S::Error>> {
    let Some(manifest) = previous(store)? else { return Ok(None) };
    validate(store, manifest).map(Some)
}

/// Ignore caches created for another Home Assistant configuration.
pub fn load_for_source<S: Store + ?Sized>(store: &S, source: [u8; 32]) -> Result<Option<Manifest>, Error<(), S::Error>> {
    let Some(mut validator) = Validator::for_source(store, source)? else { return Ok(None) };
    while !validator.step(store)? {}
    Ok(Some(validator.into_manifest().ok_or(Error::Invalid)?))
}

fn validate<S: Store + ?Sized>(store: &S, manifest: Manifest) -> Result<Manifest, Error<(), S::Error>> {
    let mut validator = Validator { manifest, category: 0, index: 0, boundaries_checked: false };
    while !validator.step(store)? {}
    validator.into_manifest().ok_or(Error::Invalid)
}

/// Validate a persisted generation in small steps so the service can handle live events.
pub struct Validator {
    manifest: Manifest,
    category: usize,
    index: usize,
    boundaries_checked: bool,
}

impl Validator {
    pub fn for_source<S: Store + ?Sized>(store: &S, source: [u8; 32]) -> Result<Option<Self>, Error<(), S::Error>> {
        Self::for_source_with_buffer(store, source, &mut [0; MAX_TRANSFER_BYTES])
    }

    pub fn for_source_with_buffer<S: Store + ?Sized>(
        store: &S, source: [u8; 32], scratch: &mut [u8],
    ) -> Result<Option<Self>, Error<(), S::Error>> {
        let Some(manifest) = previous_with_buffer(store, scratch)? else { return Ok(None) };
        if !manifest.belongs_to(source) { return Ok(None); }
        Ok(Some(Self { manifest, category: 0, index: 0, boundaries_checked: false }))
    }

    pub fn step<S: Store + ?Sized>(&mut self, store: &S) -> Result<bool, Error<(), S::Error>> {
        self.step_with_buffer(store, &mut [0; MAX_TRANSFER_BYTES])
    }

    pub fn step_with_buffer<S: Store + ?Sized>(&mut self, store: &S, scratch: &mut [u8]) -> Result<bool, Error<(), S::Error>> {
        const CATEGORIES: [Category; 6] = [
            Category::Cameras, Category::Switches, Category::Climates,
            Category::Sensors, Category::MediaPlayers, Category::OtherEntities,
        ];
        if scratch.len() < 8 { return Err(Error::Invalid); }
        let Some(&category) = CATEGORIES.get(self.category) else { return Ok(true) };
        if !self.boundaries_checked {
            if self.manifest.overflowed(category) { return Err(Error::Invalid); }
            let length = self.manifest.lengths[self.category];
            if length < 2 { return Err(Error::Invalid); }
            let name = self.manifest.file_name(self.category);
            for (offset, expected) in [(0, b'['), (length - 1, b']')] {
                if store.read(&name, offset, &mut scratch[..1]).map_err(Error::Storage)? != Some(1) || scratch[0] != expected {
                    return Err(Error::Invalid);
                }
            }
            if store.read(&name, length, &mut scratch[..1]).map_err(Error::Storage)? != Some(0) {
                return Err(Error::Invalid);
            }
            if self.manifest.indexed {
                let pages = self.manifest.count(category).div_ceil(PAGE_SIZE);
                let index_len = u32::try_from((pages + 1).checked_mul(4).ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
                let index = self.manifest.index_name(self.category);
                read_exact(store, &index, 0, &mut scratch[..4])?;
                if u32::from_le_bytes(scratch[..4].try_into().map_err(|_| Error::Invalid)?) != 1 { return Err(Error::Invalid); }
                read_exact(store, &index, index_len - 4, &mut scratch[..4])?;
                if u32::from_le_bytes(scratch[..4].try_into().map_err(|_| Error::Invalid)?) != length - 1
                    || store.read(&index, index_len, &mut scratch[..1]).map_err(Error::Storage)? != Some(0) {
                    return Err(Error::Invalid);
                }
            }
            self.boundaries_checked = true;
        }
        if self.index < self.manifest.count(category) {
            page_with_buffer(store, &self.manifest, category, self.index, scratch)?;
            self.index += PAGE_SIZE;
        } else {
            self.category += 1;
            self.index = 0;
            self.boundaries_checked = false;
        }
        Ok(self.category == CATEGORIES.len())
    }

    pub fn into_manifest(self) -> Option<Manifest> {
        (self.category == LEGACY_LIMITS.len()).then_some(self.manifest)
    }
}

fn append<I, S>(buffer: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Error<I, S>> {
    if buffer.len().checked_add(bytes.len()).is_none_or(|length| length > MAX_PAGE_BYTES) {
        return Err(Error::TooLarge);
    }
    buffer.try_reserve(bytes.len()).map_err(|_| Error::NoMemory)?;
    buffer.extend_from_slice(bytes);
    Ok(())
}

fn quoted<I, S>(buffer: &mut Vec<u8>, value: &str) -> Result<(), Error<I, S>> {
    append(buffer, b"\"")?;
    for byte in value.bytes() {
        match byte {
            b'"' | b'\\' => { append(buffer, b"\\")?; append(buffer, &[byte])?; }
            0..=0x1f => return Err(Error::Invalid),
            _ => append(buffer, &[byte])?,
        }
    }
    append(buffer, b"\"")
}

struct Writer {
    manifest: Manifest,
    buffer: Vec<u8>,
    buffer_category: Option<usize>,
    initialized: bool,
    initialize_step: u8,
    finish_step: u8,
    written: [u32; 6],
    page_start: [u32; 6],
    index_written: [u32; 6],
}

fn entity_categories(id: &str) -> (Option<usize>, bool) {
    let domain = id.split_once('.').map(|(domain, _)| domain).unwrap_or("");
    let primary = match domain {
        "camera" => Some(0),
        "switch" | "light" | "input_boolean" => Some(1),
        "climate" => Some(2),
        "sensor" | "binary_sensor" => Some(3),
        "media_player" => Some(4),
        _ => None,
    };
    (primary, matches!(
        domain, "scene" | "script" | "weather" | "cover" | "image" | "camera" | "select" | "button"
    ))
}

impl Writer {
    fn empty(generation: u8, source: Option<[u8; 32]>) -> Self {
        let manifest = Manifest {
            generation, source, counts: [0; 6], overflow: 0, indexed: true, lengths: [0; 6],
            offsets: core::array::from_fn(|_| Vec::new()),
        };
        Self { manifest, buffer: Vec::new(), buffer_category: None, initialized: false, initialize_step: 0, finish_step: 0, written: [1; 6],
            page_start: [1; 6], index_written: [4; 6] }
    }

    fn new<S: Store + ?Sized>(store: &S, generation: u8, source: Option<[u8; 32]>) -> Result<Self, Error<(), S::Error>> {
        let mut writer = Self::empty(generation, source);
        writer.initialize(store, &mut [0; 4])?;
        Ok(writer)
    }

    fn initialize<S: Store + ?Sized>(&mut self, store: &S, scratch: &mut [u8]) -> Result<(), Error<(), S::Error>> {
        while !self.initialize_next(store, scratch)? {}
        Ok(())
    }

    fn initialize_next<S: Store + ?Sized>(&mut self, store: &S, scratch: &mut [u8]) -> Result<bool, Error<(), S::Error>> {
        if self.initialized { return Ok(true); }
        if scratch.len() < 4 { return Err(Error::Invalid); }
        let category = usize::from(self.initialize_step / 4);
        match self.initialize_step % 4 {
            0 => store.reset(&self.manifest.file_name(category)).map_err(Error::Storage)?,
            1 => {
                scratch[0] = b'[';
                store.append(&self.manifest.file_name(category), 0, &scratch[..1]).map_err(Error::Storage)?;
            }
            2 => store.reset(&self.manifest.index_name(category)).map_err(Error::Storage)?,
            _ => {
                scratch[..4].copy_from_slice(&1u32.to_le_bytes());
                store.append(&self.manifest.index_name(category), 0, &scratch[..4]).map_err(Error::Storage)?;
            }
        }
        self.initialize_step += 1;
        self.initialized = usize::from(self.initialize_step) == LEGACY_LIMITS.len() * 4;
        Ok(self.initialized)
    }

    fn add<S: Store + ?Sized>(&mut self, store: &S, category: usize, id: &str, name: &str) -> Result<(), Error<(), S::Error>> {
        let count = self.manifest.counts[category];
        if let Some(previous) = self.buffer_category.filter(|previous| *previous != category) {
            self.flush(store, previous, false)?;
        }
        self.buffer_category = Some(category);
        let buffer = &mut self.buffer;
        if count != 0 { append(buffer, b",")?; }
        append(buffer, b"[")?;
        quoted(buffer, id)?;
        append(buffer, b",")?;
        quoted(buffer, name)?;
        append(buffer, b"]")?;
        self.manifest.counts[category] = count.checked_add(1).ok_or(Error::TooLarge)?;
        if self.manifest.counts[category] % PAGE_SIZE == 0 {
            self.flush(store, category, true)?;
        }
        Ok(())
    }

    fn flush<S: Store + ?Sized>(&mut self, store: &S, category: usize, checkpoint: bool) -> Result<(), Error<(), S::Error>> {
        let offset = self.written[category];
        let owns_buffer = self.buffer_category == Some(category);
        let bytes = if owns_buffer { self.buffer.as_slice() } else { &[] };
        let end = offset.checked_add(bytes.len() as u32).ok_or(Error::TooLarge)?;
        let page_start = self.page_start[category];
        if end.checked_sub(page_start).ok_or(Error::Invalid)? as usize > MAX_PAGE_BYTES {
            return Err(Error::TooLarge);
        }
        for (index, chunk) in bytes.chunks(MAX_TRANSFER_BYTES).enumerate() {
            let at = offset.checked_add((index * MAX_TRANSFER_BYTES) as u32).ok_or(Error::TooLarge)?;
            store.append(&self.manifest.file_name(category), at, chunk).map_err(Error::Storage)?;
        }
        if checkpoint {
            let index_end = self.index_written[category].checked_add(4).ok_or(Error::TooLarge)?;
            store.append(&self.manifest.index_name(category), self.index_written[category], &end.to_le_bytes())
                .map_err(Error::Storage)?;
            self.index_written[category] = index_end;
            self.page_start[category] = end;
        }
        self.written[category] = end;
        if owns_buffer {
            self.buffer.clear();
            self.buffer_category = None;
        }
        Ok(())
    }

    fn entity<S: Store + ?Sized>(&mut self, store: &S, id: String, name: String) -> Result<(), Error<(), S::Error>> {
        let (primary, other) = entity_categories(&id);
        if primary.is_none() && !other { return Ok(()); }
        if !ha::valid_entity_id(&id) { return Err(Error::Invalid); }
        let name = if name.trim().is_empty() { id.as_str() } else { name.trim() };
        if let Some(category) = primary { self.add(store, category, &id, name)?; }
        if other { self.add(store, 5, &id, name)?; }
        Ok(())
    }

    fn finish<S: Store + ?Sized>(mut self, store: &S) -> Result<Manifest, Error<(), S::Error>> {
        for category in 0..LEGACY_LIMITS.len() {
            self.flush(store, category, self.manifest.counts[category] % PAGE_SIZE != 0)?;
            store.append(&self.manifest.file_name(category), self.written[category], b"]").map_err(Error::Storage)?;
            self.manifest.lengths[category] = self.written[category].checked_add(1).ok_or(Error::TooLarge)?;
        }
        let manifest = &self.manifest;
        let data = serde_json::to_vec(&serde_json::json!({
            "version": 4, "generation": manifest.generation,
            "source": manifest.source, "counts": manifest.counts, "overflow": manifest.overflow, "lengths": manifest.lengths,
        })).map_err(|_| Error::Invalid)?;
        if data.len() > MAX_MANIFEST_BYTES { return Err(Error::TooLarge); }
        store.publish(&data).map_err(Error::Storage)?;
        Ok(self.manifest)
    }

    fn finish_with_buffer<S: Store + ?Sized>(mut self, store: &S, scratch: &mut [u8]) -> Result<Manifest, Error<(), S::Error>> {
        if scratch.len() < MAX_TRANSFER_BYTES || !self.initialized || self.buffer_category.is_some() {
            return Err(Error::Invalid);
        }
        for category in 0..LEGACY_LIMITS.len() {
            if self.manifest.counts[category] % PAGE_SIZE != 0 {
                scratch[..4].copy_from_slice(&self.written[category].to_le_bytes());
                store.append(&self.manifest.index_name(category), self.index_written[category], &scratch[..4])
                    .map_err(Error::Storage)?;
            }
            scratch[0] = b']';
            store.append(&self.manifest.file_name(category), self.written[category], &scratch[..1])
                .map_err(Error::Storage)?;
            self.manifest.lengths[category] = self.written[category].checked_add(1).ok_or(Error::TooLarge)?;
        }
        let manifest = &self.manifest;
        let data = serde_json::to_vec(&serde_json::json!({
            "version": 4, "generation": manifest.generation,
            "source": manifest.source, "counts": manifest.counts, "overflow": manifest.overflow, "lengths": manifest.lengths,
        })).map_err(|_| Error::Invalid)?;
        if data.len() > scratch.len() { return Err(Error::TooLarge); }
        scratch[..data.len()].copy_from_slice(&data);
        store.publish(&scratch[..data.len()]).map_err(Error::Storage)?;
        Ok(self.manifest)
    }

    fn finish_next<S: Store + ?Sized>(&mut self, store: &S, scratch: &mut [u8]) -> Result<Option<Manifest>, Error<(), S::Error>> {
        if scratch.len() < MAX_TRANSFER_BYTES || !self.initialized || self.buffer_category.is_some() {
            return Err(Error::Invalid);
        }
        let step = usize::from(self.finish_step);
        if step < LEGACY_LIMITS.len() * 2 {
            let category = step / 2;
            if step % 2 == 0 {
                if self.manifest.counts[category] % PAGE_SIZE != 0 {
                    scratch[..4].copy_from_slice(&self.written[category].to_le_bytes());
                    store.append(&self.manifest.index_name(category), self.index_written[category], &scratch[..4])
                        .map_err(Error::Storage)?;
                }
            } else {
                scratch[0] = b']';
                store.append(&self.manifest.file_name(category), self.written[category], &scratch[..1])
                    .map_err(Error::Storage)?;
                self.manifest.lengths[category] = self.written[category].checked_add(1).ok_or(Error::TooLarge)?;
            }
            self.finish_step += 1;
            return Ok(None);
        }
        if step != LEGACY_LIMITS.len() * 2 { return Err(Error::Invalid); }
        let manifest = &self.manifest;
        let data = serde_json::to_vec(&serde_json::json!({
            "version": 4, "generation": manifest.generation,
            "source": manifest.source, "counts": manifest.counts, "overflow": manifest.overflow, "lengths": manifest.lengths,
        })).map_err(|_| Error::Invalid)?;
        if data.len() > scratch.len() { return Err(Error::TooLarge); }
        scratch[..data.len()].copy_from_slice(&data);
        store.publish(&scratch[..data.len()]).map_err(Error::Storage)?;
        self.finish_step += 1;
        Ok(Some(self.manifest.clone()))
    }
}

struct ScratchWriter<'a, S: Store + ?Sized> {
    writer: &'a mut Writer,
    store: &'a S,
    buffer: &'a mut [u8],
    category: Option<usize>,
    used: usize,
}

impl<S: Store + ?Sized> ScratchWriter<'_, S> {
    fn flush(&mut self, checkpoint: bool) -> Result<(), Error<(), S::Error>> {
        let Some(category) = self.category else {
            return if checkpoint { Err(Error::Invalid) } else { Ok(()) };
        };
        let offset = self.writer.written[category];
        let end = offset.checked_add(self.used as u32).ok_or(Error::TooLarge)?;
        if end.checked_sub(self.writer.page_start[category]).ok_or(Error::Invalid)? as usize > MAX_PAGE_BYTES {
            return Err(Error::TooLarge);
        }
        if self.used != 0 {
            self.store.append(&self.writer.manifest.file_name(category), offset, &self.buffer[..self.used])
                .map_err(Error::Storage)?;
        }
        if checkpoint {
            let index_end = self.writer.index_written[category].checked_add(4).ok_or(Error::TooLarge)?;
            self.buffer[..4].copy_from_slice(&end.to_le_bytes());
            self.store.append(&self.writer.manifest.index_name(category), self.writer.index_written[category], &self.buffer[..4])
                .map_err(Error::Storage)?;
            self.writer.index_written[category] = index_end;
            self.writer.page_start[category] = end;
        }
        self.writer.written[category] = end;
        self.used = 0;
        self.category = None;
        Ok(())
    }

    fn quoted_length(value: &str) -> Result<usize, Error<(), S::Error>> {
        let mut length = 2usize;
        for byte in value.bytes() {
            if byte < 0x20 { return Err(Error::Invalid); }
            length = length.checked_add(if matches!(byte, b'"' | b'\\') { 2 } else { 1 }).ok_or(Error::TooLarge)?;
        }
        Ok(length)
    }

    fn quoted(&mut self, value: &str) {
        self.buffer[self.used] = b'"';
        self.used += 1;
        for byte in value.bytes() {
            if matches!(byte, b'"' | b'\\') {
                self.buffer[self.used] = b'\\';
                self.used += 1;
            }
            self.buffer[self.used] = byte;
            self.used += 1;
        }
        self.buffer[self.used] = b'"';
        self.used += 1;
    }

    fn add(&mut self, category: usize, id: &str, name: &str) -> Result<(), Error<(), S::Error>> {
        if self.category.is_some_and(|current| current != category) { self.flush(false)?; }
        let count = self.writer.manifest.counts[category];
        let length = Self::quoted_length(id)?.checked_add(Self::quoted_length(name)?)
            .and_then(|length| length.checked_add(3 + usize::from(count != 0))).ok_or(Error::TooLarge)?;
        if length > self.buffer.len() { return Err(Error::TooLarge); }
        if self.used + length > self.buffer.len() { self.flush(false)?; }
        self.category = Some(category);
        let projected = self.writer.written[category].checked_add((self.used + length) as u32).ok_or(Error::TooLarge)?;
        if projected.checked_sub(self.writer.page_start[category]).ok_or(Error::Invalid)? as usize > MAX_PAGE_BYTES {
            return Err(Error::TooLarge);
        }
        if count != 0 { self.buffer[self.used] = b','; self.used += 1; }
        self.buffer[self.used] = b'['; self.used += 1;
        self.quoted(id);
        self.buffer[self.used] = b','; self.used += 1;
        self.quoted(name);
        self.buffer[self.used] = b']'; self.used += 1;
        self.writer.manifest.counts[category] = count.checked_add(1).ok_or(Error::TooLarge)?;
        if self.writer.manifest.counts[category] % PAGE_SIZE == 0 { self.flush(true)?; }
        Ok(())
    }

    fn entity(&mut self, choice: EntityChoice) -> Result<(), Error<(), S::Error>> {
        let (primary, other) = entity_categories(&choice.id);
        if primary.is_none() && !other { return Ok(()); }
        if !ha::valid_entity_id(&choice.id) { return Err(Error::Invalid); }
        let name = if choice.name.trim().is_empty() { choice.id.as_str() } else { choice.name.trim() };
        if let Some(category) = primary { self.add(category, &choice.id, name)?; }
        if other { self.add(5, &choice.id, name)?; }
        Ok(())
    }
}

pub struct Refresh {
    reader: gallery_media_json::EntityReader,
    writer: Option<Writer>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrayStage {
    Open,
    First,
    Entity,
    Separator,
    Done,
}

/// Incrementally parse a REST `/api/states` array without retaining its response.
pub struct RestRefresh {
    writer: Writer,
    stage: ArrayStage,
    state: Option<ha_state_stream::StateReader>,
    failed: bool,
    recovered_corrupt_manifest: bool,
    flush_category: usize,
    flush_position: usize,
}

impl RestRefresh {
    pub fn new<S: Store + ?Sized>(store: &S) -> Result<Self, Error<(), S::Error>> {
        Self::new_with_source(store, None)
    }

    pub fn new_for_source<S: Store + ?Sized>(store: &S, source: [u8; 32]) -> Result<Self, Error<(), S::Error>> {
        Self::new_with_source(store, Some(source))
    }

    fn new_with_source<S: Store + ?Sized>(store: &S, source: Option<[u8; 32]>) -> Result<Self, Error<(), S::Error>> {
        let (old, recovered_corrupt_manifest) = match previous(store) {
            Ok(old) => (old, false),
            Err(Error::Invalid | Error::TooLarge) => (None, true),
            Err(error) => return Err(error),
        };
        Self::new_in_generation(store, source, old.map_or(0, |old| 1 - old.generation), recovered_corrupt_manifest)
    }

    fn new_in_generation<S: Store + ?Sized>(
        store: &S, source: Option<[u8; 32]>, generation: u8, recovered_corrupt_manifest: bool,
    ) -> Result<Self, Error<(), S::Error>> {
        Ok(Self {
            writer: Writer::new(store, generation, source)?,
            stage: ArrayStage::Open,
            state: None,
            failed: false,
            recovered_corrupt_manifest,
            flush_category: 0,
            flush_position: 0,
        })
    }

    fn new_deferred(source: Option<[u8; 32]>, generation: u8, recovered_corrupt_manifest: bool) -> Self {
        Self {
            writer: Writer::empty(generation, source),
            stage: ArrayStage::Open,
            state: None,
            failed: false,
            recovered_corrupt_manifest,
            flush_category: 0,
            flush_position: 0,
        }
    }

    pub fn recovered_corrupt_manifest(&self) -> bool { self.recovered_corrupt_manifest }

    pub fn feed<S: Store + ?Sized>(&mut self, store: &S, bytes: &[u8]) -> Result<(), Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        let result = self.feed_inner(store, bytes, None).and_then(|()| {
            if let Some(category) = self.writer.buffer_category {
                self.writer.flush(store, category, false)?;
            }
            Ok(())
        });
        if result.is_err() { self.failed = true; }
        result
    }

    fn flush_pending<S: Store + ?Sized>(
        &mut self, store: &S, pending: &mut Vec<EntityChoice>, scratch: &mut [u8],
    ) -> Result<(), Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        let result = (|| {
            if self.writer.buffer_category.is_some() || scratch.len() < MAX_TRANSFER_BYTES {
                return Err(Error::Invalid);
            }
            self.writer.initialize(store, scratch)?;
            let mut writer = ScratchWriter {
                writer: &mut self.writer, store, buffer: &mut scratch[..MAX_TRANSFER_BYTES], category: None, used: 0,
            };
            for choice in pending.drain(..) { writer.entity(choice)?; }
            writer.flush(false)
        })();
        if result.is_err() { self.failed = true; }
        result
    }

    fn flush_pending_next<S: Store + ?Sized>(
        &mut self, store: &S, pending: &mut Vec<EntityChoice>, scratch: &mut [u8],
    ) -> Result<bool, Error<(), S::Error>> {
        if self.failed || self.writer.buffer_category.is_some() || scratch.len() < MAX_TRANSFER_BYTES {
            return Err(Error::Invalid);
        }
        let result = (|| {
            if !self.writer.initialized {
                self.writer.initialize_next(store, scratch)?;
                return Ok(false);
            }
            while self.flush_category < LEGACY_LIMITS.len() {
                let category = self.flush_category;
                let mut writer = ScratchWriter {
                    writer: &mut self.writer, store, buffer: &mut scratch[..MAX_TRANSFER_BYTES], category: None, used: 0,
                };
                let mut added = 0;
                while self.flush_position < pending.len() && added < PAGE_SIZE {
                    let choice = &pending[self.flush_position];
                    self.flush_position += 1;
                    let (primary, other) = entity_categories(&choice.id);
                    if primary != Some(category) && !(category == 5 && other) { continue; }
                    if !ha::valid_entity_id(&choice.id) { return Err(Error::Invalid); }
                    let name = if choice.name.trim().is_empty() { choice.id.as_str() } else { choice.name.trim() };
                    writer.add(category, &choice.id, name)?;
                    added += 1;
                }
                writer.flush(false)?;
                if self.flush_position == pending.len() {
                    self.flush_category += 1;
                    self.flush_position = 0;
                }
                if added != 0 { return Ok(false); }
            }
            pending.clear();
            self.flush_category = 0;
            self.flush_position = 0;
            Ok(true)
        })();
        if result.is_err() { self.failed = true; }
        result
    }

    pub fn read_visible<S: Store + ?Sized>(
        &self, store: &S, category: Category, offset: u32, output: &mut [u8],
    ) -> Result<usize, Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        let length = self.writer.written[category as usize];
        if offset > length { return Err(Error::Invalid); }
        let limit = output.len().min(MAX_TRANSFER_BYTES).min((length - offset) as usize);
        if limit == 0 { return Ok(0); }
        let count = store.read(&self.writer.manifest.file_name(category as usize), offset, &mut output[..limit])
            .map_err(Error::Storage)?.ok_or(Error::Invalid)?;
        if count == 0 || count > limit { return Err(Error::Invalid); }
        Ok(count)
    }

    fn feed_inner<S: Store + ?Sized>(
        &mut self, store: &S, bytes: &[u8], mut pending: Option<&mut Vec<EntityChoice>>,
    ) -> Result<(), Error<(), S::Error>> {
        for &byte in bytes {
            if let Some(state) = &mut self.state {
                if let Some(choice) = state.feed(byte).map_err(|error| match error {
                    ha_state_stream::Error::TooLarge => Error::TooLarge,
                    ha_state_stream::Error::NoMemory => Error::NoMemory,
                    ha_state_stream::Error::Invalid => Error::Invalid,
                })? {
                    if let Some(pending) = pending.as_deref_mut() {
                        pending.try_reserve(1).map_err(|_| Error::NoMemory)?;
                        pending.push(choice);
                    } else {
                        self.writer.entity(store, choice.id, choice.name)?;
                    }
                    self.state = None;
                    self.stage = ArrayStage::Separator;
                }
                continue;
            }
            if matches!(byte, b' ' | b'\n' | b'\r' | b'\t') { continue; }
            match (self.stage, byte) {
                (ArrayStage::Open, b'[') => self.stage = ArrayStage::First,
                (ArrayStage::First, b']') | (ArrayStage::Separator, b']') => self.stage = ArrayStage::Done,
                (ArrayStage::Separator, b',') => self.stage = ArrayStage::Entity,
                (ArrayStage::First | ArrayStage::Entity, b'{') => {
                    self.state = Some(ha_state_stream::StateReader::new());
                }
                _ => return Err(Error::Invalid),
            }
        }
        Ok(())
    }

    pub fn finish<S: Store + ?Sized>(self, store: &S) -> Result<Manifest, Error<(), S::Error>> {
        if self.failed || self.stage != ArrayStage::Done || self.state.is_some() { return Err(Error::Invalid); }
        self.writer.finish(store)
    }

    fn finish_with_buffer<S: Store + ?Sized>(self, store: &S, scratch: &mut [u8]) -> Result<Manifest, Error<(), S::Error>> {
        if self.failed || self.stage != ArrayStage::Done || self.state.is_some() { return Err(Error::Invalid); }
        self.writer.finish_with_buffer(store, scratch)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvelopeStage { Open, FirstKey, Key, KeyToken, Colon, Value, Scalar, Skip, Array, Separator, Done }

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvelopeField { Id, Kind, Success, Result, Other }

struct EnvelopeToken {
    bytes: [u8; 256],
    len: usize,
    quoted: bool,
    escaped: bool,
}

impl EnvelopeToken {
    fn new(first: u8) -> Self {
        let mut bytes = [0; 256];
        bytes[0] = first;
        Self { bytes, len: 1, quoted: first == b'"', escaped: false }
    }

    fn push(&mut self, byte: u8) -> Result<bool, ()> {
        if self.len == self.bytes.len() { return Err(()); }
        self.bytes[self.len] = byte;
        self.len += 1;
        if !self.quoted { return Ok(false); }
        if self.escaped {
            self.escaped = false;
        } else if byte == b'\\' {
            self.escaped = true;
        } else if byte == b'"' {
            return Ok(true);
        }
        Ok(false)
    }

    fn bytes(&self) -> &[u8] { &self.bytes[..self.len] }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebSocketMatch { Pending, Expected, Other }

#[derive(Clone, Copy)]
pub struct WebSocketPlan {
    generation: u8,
    recovered_corrupt_manifest: bool,
}

/// Consume a REST state array while reusing the input buffer for cache writes.
pub struct DeferredRestRefresh {
    inner: RestRefresh,
    pending: Vec<EntityChoice>,
}

impl DeferredRestRefresh {
    pub fn new(source: [u8; 32], plan: WebSocketPlan) -> Self {
        Self {
            inner: RestRefresh::new_deferred(Some(source), plan.generation, plan.recovered_corrupt_manifest),
            pending: Vec::new(),
        }
    }

    pub fn feed<S: Store + ?Sized>(&mut self, store: &S, bytes: &[u8]) -> Result<(), Error<(), S::Error>> {
        if self.inner.failed { return Err(Error::Invalid); }
        let result = self.inner.feed_inner(store, bytes, Some(&mut self.pending));
        if result.is_err() { self.inner.failed = true; }
        result
    }

    pub fn flush<S: Store + ?Sized>(&mut self, store: &S, scratch: &mut [u8]) -> Result<(), Error<(), S::Error>> {
        self.inner.flush_pending(store, &mut self.pending, scratch)
    }

    pub fn read_visible<S: Store + ?Sized>(
        &self, store: &S, category: Category, offset: u32, output: &mut [u8],
    ) -> Result<usize, Error<(), S::Error>> {
        self.inner.read_visible(store, category, offset, output)
    }

    pub fn finish<S: Store + ?Sized>(self, store: &S, scratch: &mut [u8]) -> Result<Manifest, Error<(), S::Error>> {
        if !self.pending.is_empty() { return Err(Error::Invalid); }
        self.inner.finish_with_buffer(store, scratch)
    }
}

pub fn prepare_websocket<S: Store + ?Sized>(store: &S, scratch: &mut [u8]) -> Result<WebSocketPlan, Error<(), S::Error>> {
    let (old, recovered_corrupt_manifest) = match previous_with_buffer(store, scratch) {
        Ok(old) => (old, false),
        Err(Error::Invalid | Error::TooLarge) => (None, true),
        Err(error) => return Err(error),
    };
    Ok(WebSocketPlan { generation: old.map_or(0, |old| 1 - old.generation), recovered_corrupt_manifest })
}

/// Parse a WebSocket `get_states` result without buffering its entity array.
pub struct WebSocketRefresh {
    inner: Option<RestRefresh>,
    pending: Vec<EntityChoice>,
    plan: Option<WebSocketPlan>,
    source: [u8; 32],
    expected_id: u64,
    stage: EnvelopeStage,
    field: EnvelopeField,
    token: Option<EnvelopeToken>,
    skip: Option<ha_state_stream::ValueSkipper>,
    id: Option<u64>,
    kind: Option<bool>,
    success: Option<bool>,
    result: bool,
    failed: bool,
    probe: bool,
}

impl WebSocketRefresh {
    pub fn new_for_source<S: Store + ?Sized>(
        _store: &S, source: [u8; 32], expected_id: u64,
    ) -> Result<Self, Error<(), S::Error>> {
        if expected_id == 0 { return Err(Error::Invalid); }
        Ok(Self {
            inner: None, pending: Vec::new(), plan: None, source, expected_id,
            stage: EnvelopeStage::Open, field: EnvelopeField::Other, token: None, skip: None,
            id: None, kind: None, success: None, result: false, failed: false, probe: false,
        })
    }

    /// Track an envelope's identity without interpreting its result value.
    pub fn new_probe<S: Store + ?Sized>(store: &S, expected_id: u64) -> Result<Self, Error<(), S::Error>> {
        let mut refresh = Self::new_for_source(store, [0; 32], expected_id)?;
        refresh.probe = true;
        Ok(refresh)
    }

    pub fn new_prepared<S: Store + ?Sized>(
        store: &S, source: [u8; 32], expected_id: u64, plan: WebSocketPlan,
    ) -> Result<Self, Error<(), S::Error>> {
        let mut refresh = Self::new_for_source(store, source, expected_id)?;
        refresh.plan = Some(plan);
        Ok(refresh)
    }

    fn identity_verified(&self) -> bool {
        self.result && self.id == Some(self.expected_id) && self.kind == Some(true) && self.success == Some(true)
    }

    pub fn message_match(&self) -> WebSocketMatch {
        if self.id.is_some_and(|id| id != self.expected_id) || self.kind == Some(false) {
            WebSocketMatch::Other
        } else if self.id == Some(self.expected_id) && self.kind == Some(true) {
            WebSocketMatch::Expected
        } else {
            WebSocketMatch::Pending
        }
    }

    pub fn saw_result(&self) -> bool { self.result }

    pub fn is_non_result_message(&self) -> bool { self.kind == Some(false) }

    pub fn is_known_unrelated_result(&self) -> bool {
        self.kind == Some(true) && self.id.is_some_and(|id| id != self.expected_id)
    }

    pub fn is_complete_unrelated_result(&self) -> bool {
        !self.failed && self.stage == EnvelopeStage::Done
            && self.id.is_some_and(|id| id != self.expected_id)
            && self.kind == Some(true) && self.success.is_some()
    }

    /// Validate a completed probe without creating category records.
    pub fn finish_probe<S>(&self) -> Result<(), Error<(), S>> {
        if !self.probe || self.failed || self.stage != EnvelopeStage::Done
            || self.id != Some(self.expected_id) || self.kind != Some(true)
            || self.success.is_none() {
            return Err(Error::Invalid);
        }
        if self.success == Some(false) { return Err(Error::RemoteFailure); }
        if !self.result { return Err(Error::Invalid); }
        Ok(())
    }

    pub fn recovered_corrupt_manifest(&self) -> bool {
        self.inner.as_ref().is_some_and(RestRefresh::recovered_corrupt_manifest)
    }

    /// Returns `None` until the envelope identifies the expected successful response.
    pub fn read_visible<S: Store + ?Sized>(
        &self, store: &S, category: Category, offset: u32, output: &mut [u8],
    ) -> Result<Option<usize>, Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        if !self.identity_verified() { return Ok(None); }
        let inner = self.inner.as_ref().ok_or(Error::Invalid)?;
        if !inner.writer.initialized { return Ok(None); }
        inner.read_visible(store, category, offset, output).map(Some)
    }

    fn scalar<S>(&mut self) -> Result<(), Error<(), S>> {
        let token = self.token.take().ok_or(Error::Invalid)?;
        match self.field {
            EnvelopeField::Id => {
                if self.id.is_some() { return Err(Error::Invalid); }
                self.id = Some(serde_json::from_slice(token.bytes()).map_err(|_| Error::Invalid)?);
            }
            EnvelopeField::Kind => {
                if self.kind.is_some() { return Err(Error::Invalid); }
                let kind: String = serde_json::from_slice(token.bytes()).map_err(|_| Error::Invalid)?;
                self.kind = Some(kind == "result");
            }
            EnvelopeField::Success => {
                if self.success.is_some() { return Err(Error::Invalid); }
                self.success = Some(serde_json::from_slice(token.bytes()).map_err(|_| Error::Invalid)?);
            }
            _ => return Err(Error::Invalid),
        }
        self.stage = EnvelopeStage::Separator;
        Ok(())
    }

    pub fn feed<S: Store + ?Sized>(&mut self, store: &S, bytes: &[u8]) -> Result<(), Error<(), S::Error>> {
        if self.failed || !self.pending.is_empty() { return Err(Error::Invalid); }
        let result = self.feed_inner(store, bytes, false, false).and_then(|_| {
            if let Some(inner) = &mut self.inner {
                if let Some(category) = inner.writer.buffer_category {
                    inner.writer.flush(store, category, false)?;
                }
            }
            Ok(())
        });
        if result.is_err() { self.failed = true; }
        result
    }

    /// Consume only the prefix needed to identify the response, leaving the rest
    /// for the caller to route without interpreting unrelated message bodies.
    pub fn feed_until_match<S: Store + ?Sized>(
        &mut self, store: &S, bytes: &[u8],
    ) -> Result<usize, Error<(), S::Error>> {
        if self.failed || !self.pending.is_empty() { return Err(Error::Invalid); }
        let result = self.feed_inner(store, bytes, true, false).and_then(|consumed| {
            if let Some(inner) = &mut self.inner {
                if let Some(category) = inner.writer.buffer_category {
                    inner.writer.flush(store, category, false)?;
                }
            }
            Ok(consumed)
        });
        if result.is_err() { self.failed = true; }
        result
    }

    /// Parse without writing completed records until the caller reuses the input buffer.
    pub fn feed_deferred<S: Store + ?Sized>(
        &mut self, store: &S, bytes: &[u8], stop_at_match: bool,
    ) -> Result<usize, Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        let result = self.feed_inner(store, bytes, stop_at_match, true);
        if result.is_err() { self.failed = true; }
        result
    }

    /// Copy an envelope while replacing its top-level result value with null.
    /// This lets an unidentified event be routed without retaining a catalog.
    pub fn feed_probe_filtered<S: Store + ?Sized>(
        &mut self, store: &S, bytes: &[u8], mut emit: impl FnMut(&[u8]),
    ) -> Result<usize, Error<(), S::Error>> {
        if !self.probe || self.failed { return Err(Error::Invalid); }
        let mut copy_from = if self.stage == EnvelopeStage::Skip && self.field == EnvelopeField::Result && self.result {
            None
        } else {
            Some(0)
        };
        for (index, &byte) in bytes.iter().enumerate() {
            let starts_result = self.stage == EnvelopeStage::Value && self.field == EnvelopeField::Result
                && !self.result && !matches!(byte, b' ' | b'\n' | b'\r' | b'\t');
            let skipping_result = self.stage == EnvelopeStage::Skip && self.field == EnvelopeField::Result
                && self.result;
            if let Err(error) = self.feed_inner(store, core::slice::from_ref(&byte), false, true) {
                self.failed = true;
                return Err(error);
            }
            if starts_result {
                if let Some(start) = copy_from.take() { emit(&bytes[start..index]); }
                emit(b"null");
            } else if skipping_result && self.stage != EnvelopeStage::Skip {
                copy_from = Some(index);
            }
            if self.is_non_result_message() || self.is_known_unrelated_result()
                || self.message_match() == WebSocketMatch::Expected {
                if let Some(start) = copy_from { emit(&bytes[start..=index]); }
                return Ok(index + 1);
            }
        }
        if let Some(start) = copy_from { emit(&bytes[start..]); }
        Ok(bytes.len())
    }

    pub fn flush_deferred<S: Store + ?Sized>(
        &mut self, store: &S, scratch: &mut [u8],
    ) -> Result<(), Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        if self.inner.is_none() && self.pending.is_empty() { return Ok(()); }
        let result = self.inner.as_mut().ok_or(Error::Invalid)
            .and_then(|inner| inner.flush_pending(store, &mut self.pending, scratch));
        if result.is_err() { self.failed = true; }
        result
    }

    pub fn flush_deferred_next<S: Store + ?Sized>(
        &mut self, store: &S, scratch: &mut [u8],
    ) -> Result<bool, Error<(), S::Error>> {
        if self.failed { return Err(Error::Invalid); }
        let Some(inner) = &mut self.inner else {
            return if self.pending.is_empty() { Ok(true) } else { Err(Error::Invalid) };
        };
        let result = inner.flush_pending_next(store, &mut self.pending, scratch);
        if result.is_err() { self.failed = true; }
        result
    }

    pub fn finish_deferred_next<S: Store + ?Sized>(
        &mut self, store: &S, scratch: &mut [u8],
    ) -> Result<Option<Manifest>, Error<(), S::Error>> {
        if self.failed || !self.pending.is_empty() || self.stage != EnvelopeStage::Done
            || self.id != Some(self.expected_id) || self.kind != Some(true) || self.success.is_none() {
            return Err(Error::Invalid);
        }
        if self.success == Some(false) { return Err(Error::RemoteFailure); }
        if !self.result { return Err(Error::Invalid); }
        let result = self.inner.as_mut().ok_or(Error::Invalid)?.writer.finish_next(store, scratch);
        if result.is_err() { self.failed = true; }
        result
    }

    fn feed_inner<S: Store + ?Sized>(
        &mut self, store: &S, bytes: &[u8], stop_at_match: bool, deferred: bool,
    ) -> Result<usize, Error<(), S::Error>> {
        let mut index = 0;
        while let Some(&byte) = bytes.get(index) {
            if stop_at_match && self.message_match() != WebSocketMatch::Pending { break; }
            match self.stage {
                EnvelopeStage::Array => {
                    let inner = self.inner.as_mut().ok_or(Error::Invalid)?;
                    inner.feed_inner(store, core::slice::from_ref(&byte), deferred.then_some(&mut self.pending))?;
                    if inner.stage == ArrayStage::Done { self.stage = EnvelopeStage::Separator; }
                }
                EnvelopeStage::Skip => {
                    let done = self.skip.as_mut().ok_or(Error::Invalid)?.before(byte).map_err(|error| match error {
                        ha_state_stream::Error::Invalid => Error::Invalid,
                        ha_state_stream::Error::TooLarge => Error::TooLarge,
                        ha_state_stream::Error::NoMemory => Error::NoMemory,
                    })?;
                    if done {
                        self.skip = None;
                        self.stage = EnvelopeStage::Separator;
                        continue;
                    }
                }
                EnvelopeStage::KeyToken | EnvelopeStage::Scalar => {
                    let token = self.token.as_mut().ok_or(Error::Invalid)?;
                    if !token.quoted && matches!(byte, b',' | b'}' | b' ' | b'\n' | b'\r' | b'\t') {
                        self.scalar()?;
                        continue;
                    }
                    if token.push(byte).map_err(|_| Error::TooLarge)? {
                        if self.stage == EnvelopeStage::KeyToken {
                            let token = self.token.take().ok_or(Error::Invalid)?;
                            let key: String = serde_json::from_slice(token.bytes()).map_err(|_| Error::Invalid)?;
                            self.field = match key.as_str() {
                                "id" => EnvelopeField::Id,
                                "type" => EnvelopeField::Kind,
                                "success" => EnvelopeField::Success,
                                "result" => EnvelopeField::Result,
                                _ => EnvelopeField::Other,
                            };
                            self.stage = EnvelopeStage::Colon;
                        } else {
                            self.scalar()?;
                        }
                    }
                }
                _ if matches!(byte, b' ' | b'\n' | b'\r' | b'\t') => {}
                EnvelopeStage::Open if byte == b'{' => self.stage = EnvelopeStage::FirstKey,
                EnvelopeStage::FirstKey | EnvelopeStage::Key if byte == b'"' => {
                    self.token = Some(EnvelopeToken::new(byte));
                    self.stage = EnvelopeStage::KeyToken;
                }
                EnvelopeStage::Colon if byte == b':' => self.stage = EnvelopeStage::Value,
                EnvelopeStage::Value => match self.field {
                    EnvelopeField::Result if self.probe && !self.result => {
                        self.result = true;
                        self.skip = Some(ha_state_stream::ValueSkipper::new());
                        self.stage = EnvelopeStage::Skip;
                        continue;
                    }
                    EnvelopeField::Result if byte == b'[' && !self.result => {
                        self.result = true;
                        let mut inner = match self.plan {
                            Some(plan) if deferred => RestRefresh::new_deferred(
                                Some(self.source), plan.generation, plan.recovered_corrupt_manifest,
                            ),
                            Some(plan) => RestRefresh::new_in_generation(
                                store, Some(self.source), plan.generation, plan.recovered_corrupt_manifest,
                            )?,
                            None => RestRefresh::new_for_source(store, self.source)?,
                        };
                        inner.feed_inner(store, core::slice::from_ref(&byte), deferred.then_some(&mut self.pending))?;
                        self.inner = Some(inner);
                        self.stage = EnvelopeStage::Array;
                    }
                    field if (field == EnvelopeField::Id && byte.is_ascii_digit())
                        || (field == EnvelopeField::Kind && byte == b'"')
                        || (field == EnvelopeField::Success && matches!(byte, b't' | b'f')) => {
                        self.token = Some(EnvelopeToken::new(byte));
                        self.stage = EnvelopeStage::Scalar;
                    }
                    EnvelopeField::Other => {
                        self.skip = Some(ha_state_stream::ValueSkipper::new());
                        self.stage = EnvelopeStage::Skip;
                        continue;
                    }
                    _ => return Err(Error::Invalid),
                },
                EnvelopeStage::Separator if byte == b',' => self.stage = EnvelopeStage::Key,
                EnvelopeStage::Separator if byte == b'}' => self.stage = EnvelopeStage::Done,
                _ => return Err(Error::Invalid),
            }
            index += 1;
        }
        Ok(index)
    }

    pub fn finish<S: Store + ?Sized>(self, store: &S) -> Result<Manifest, Error<(), S::Error>> {
        if self.failed || !self.pending.is_empty() || self.stage != EnvelopeStage::Done || self.id != Some(self.expected_id)
            || self.kind != Some(true) || self.success.is_none() {
            return Err(Error::Invalid);
        }
        if self.success == Some(false) { return Err(Error::RemoteFailure); }
        if !self.result { return Err(Error::Invalid); }
        self.inner.ok_or(Error::Invalid)?.finish(store)
    }

    pub fn finish_with_buffer<S: Store + ?Sized>(
        self, store: &S, scratch: &mut [u8],
    ) -> Result<Manifest, Error<(), S::Error>> {
        if self.failed || !self.pending.is_empty() || self.stage != EnvelopeStage::Done || self.id != Some(self.expected_id)
            || self.kind != Some(true) || self.success.is_none() {
            return Err(Error::Invalid);
        }
        if self.success == Some(false) { return Err(Error::RemoteFailure); }
        if !self.result { return Err(Error::Invalid); }
        self.inner.ok_or(Error::Invalid)?.finish_with_buffer(store, scratch)
    }
}

impl Refresh {
    pub fn new<S: Store + ?Sized>(store: &S, expected_id: u64) -> Result<Self, Error<(), S::Error>> {
        let old = previous(store)?;
        let reader = gallery_media_json::EntityReader::new(expected_id).map_err(|_| Error::Invalid)?;
        Ok(Self { reader, writer: Some(Writer::new(store, old.map_or(0, |old| 1 - old.generation), None)?) })
    }

    pub fn offset(&self) -> usize {
        self.reader.offset()
    }

    /// Process one bounded parser step. Input starts at `offset()`.
    pub fn step<I: Input, S: Store + ?Sized>(
        &mut self,
        store: &S,
        input: &mut I,
    ) -> Result<Option<Manifest>, Error<I::Error, S::Error>> {
        if self.writer.is_none() { return Err(Error::Invalid); }
        let result = self.step_inner(store, input);
        if result.is_err() { self.writer = None; }
        result
    }

    fn step_inner<I: Input, S: Store + ?Sized>(
        &mut self,
        store: &S,
        input: &mut I,
    ) -> Result<Option<Manifest>, Error<I::Error, S::Error>> {
        let step = self.reader.step(input).map_err(|error| match error {
            gallery_media_json::Error::Input(error) => Error::Input(error),
            gallery_media_json::Error::TooLarge => Error::TooLarge,
            gallery_media_json::Error::NoMemory => Error::NoMemory,
            gallery_media_json::Error::RemoteFailure => Error::RemoteFailure,
            _ => Error::Invalid,
        })?;
        let writer = self.writer.as_mut().ok_or(Error::Invalid)?;
        match step {
            gallery_media_json::EntityStep::Progress => Ok(None),
            gallery_media_json::EntityStep::Choice(choice) => {
                writer.entity(store, choice.id, choice.name).map_err(convert_writer_error)?;
                Ok(None)
            }
            gallery_media_json::EntityStep::Complete => {
                let writer = self.writer.take().ok_or(Error::Invalid)?;
                writer.finish(store).map(Some).map_err(convert_writer_error)
            }
        }
    }
}

fn convert_writer_error<I, S>(error: Error<(), S>) -> Error<I, S> {
    match error {
        Error::Storage(error) => Error::Storage(error),
        Error::TooLarge => Error::TooLarge,
        Error::NoMemory => Error::NoMemory,
        Error::RemoteFailure => Error::RemoteFailure,
        _ => Error::Invalid,
    }
}

/// Publish a new generation only after the complete response is validated.
pub fn refresh<I: Input, S: Store + ?Sized>(
    store: &S,
    input: &mut I,
    expected_id: u64,
) -> Result<Manifest, Error<I::Error, S::Error>> {
    let old = previous(store).map_err(|error| match error {
        Error::Storage(error) => Error::Storage(error),
        Error::TooLarge => Error::TooLarge,
        Error::NoMemory => Error::NoMemory,
        _ => Error::Invalid,
    })?;
    let mut writer = Writer::new(store, old.map_or(0, |old| 1 - old.generation), None).map_err(convert_writer_error)?;
    let mut output_error = None;
    let result = gallery_media_json::visit_entities(input, expected_id, |id, name| {
        match writer.entity(store, id, name) {
            Ok(()) => Ok(()),
            Err(error) => {
                output_error = Some(error);
                Err(gallery_media_json::Error::Invalid)
            }
        }
    });
    if let Some(error) = output_error {
        return Err(match error {
            Error::Storage(error) => Error::Storage(error),
            Error::TooLarge => Error::TooLarge,
            Error::NoMemory => Error::NoMemory,
            _ => Error::Invalid,
        });
    }
    result.map_err(|error| match error {
        gallery_media_json::Error::Input(error) => Error::Input(error),
        gallery_media_json::Error::TooLarge => Error::TooLarge,
        gallery_media_json::Error::NoMemory => Error::NoMemory,
        gallery_media_json::Error::RemoteFailure => Error::RemoteFailure,
        _ => Error::Invalid,
    })?;
    writer.finish(store).map_err(convert_writer_error)
}

pub fn choice<S: Store + ?Sized>(
    store: &S,
    manifest: &Manifest,
    category: Category,
    index: usize,
) -> Result<EntityChoice, Error<(), S::Error>> {
    let rows = page(store, manifest, category, index)?;
    rows.into_iter().nth(index % PAGE_SIZE).ok_or(Error::Invalid)
}

pub fn page<S: Store + ?Sized>(
    store: &S,
    manifest: &Manifest,
    category: Category,
    index: usize,
) -> Result<Vec<EntityChoice>, Error<(), S::Error>> {
    page_with_buffer(store, manifest, category, index, &mut [0; MAX_TRANSFER_BYTES])
}

pub fn page_with_buffer<S: Store + ?Sized>(
    store: &S,
    manifest: &Manifest,
    category: Category,
    index: usize,
    scratch: &mut [u8],
) -> Result<Vec<EntityChoice>, Error<(), S::Error>> {
    if scratch.len() < 8 { return Err(Error::Invalid); }
    if manifest.overflowed(category) { return Err(Error::TooLarge); }
    if index >= manifest.count(category) { return Err(Error::Invalid); }
    let page = index / PAGE_SIZE;
    let (start, end) = if manifest.indexed {
        let offset = u32::try_from(page.checked_mul(4).ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
        read_exact(store, &manifest.index_name(category as usize), offset, &mut scratch[..8])?;
        (u32::from_le_bytes(scratch[..4].try_into().map_err(|_| Error::Invalid)?),
         u32::from_le_bytes(scratch[4..8].try_into().map_err(|_| Error::Invalid)?))
    } else {
        let offsets = &manifest.offsets[category as usize];
        (*offsets.get(page).ok_or(Error::Invalid)?, *offsets.get(page + 1).ok_or(Error::Invalid)?)
    };
    if start < 1 || end >= manifest.lengths[category as usize] || end <= start { return Err(Error::Invalid); }
    let length = usize::try_from(end.checked_sub(start).ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)?;
    if length > MAX_PAGE_BYTES { return Err(Error::TooLarge); }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length + 2).map_err(|_| Error::NoMemory)?;
    bytes.push(b'[');
    let mut read = 0;
    while read < length {
        let capacity = (length - read).min(MAX_TRANSFER_BYTES).min(scratch.len());
        let count = store.read(&manifest.file_name(category as usize), start + read as u32,
            &mut scratch[..capacity])
            .map_err(Error::Storage)?.ok_or(Error::Invalid)?;
        if count == 0 || count > capacity { return Err(Error::Invalid); }
        bytes.extend_from_slice(&scratch[..count]);
        read += count;
    }
    if page != 0 {
        if bytes.get(1) != Some(&b',') { return Err(Error::Invalid); }
        bytes.remove(1);
    }
    bytes.push(b']');
    let rows: Vec<(String, String)> = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    let expected = PAGE_SIZE.min(manifest.count(category) - index / PAGE_SIZE * PAGE_SIZE);
    if rows.len() != expected { return Err(Error::Invalid); }
    let mut choices = Vec::new();
    choices.try_reserve_exact(rows.len()).map_err(|_| Error::NoMemory)?;
    for (id, name) in rows {
        if !ha::valid_entity_id(&id) || !Manifest::matches_category(category, &id)
            || name.len() > 255 || name.chars().any(char::is_control)
        {
            return Err(Error::Invalid);
        }
        choices.push(EntityChoice { id, name });
    }
    Ok(choices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{collections::BTreeMap, format, vec};
    use core::cell::{Cell, RefCell};

    #[test]
    fn wled_companions_are_other_entities() {
        for entity in ["select.desk_preset", "button.desk_restart"] {
            assert_eq!(entity_categories(entity), (None, true));
            assert!(Manifest::matches_category(Category::OtherEntities, entity));
        }
    }

    #[derive(Default)]
    struct Memory {
        files: RefCell<BTreeMap<String, Vec<u8>>>,
        fail_manifest: Cell<bool>,
        fail_index_append: Cell<bool>,
        read_limit: Cell<usize>,
    }

    impl Store for Memory {
        type Error = &'static str;
        fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error> {
            if output.len() > MAX_TRANSFER_BYTES { return Err("read exceeds transfer limit"); }
            let files = self.files.borrow();
            let Some(bytes) = files.get(name) else { return Ok(None) };
            let bytes = bytes.get(offset as usize..).ok_or("offset")?;
            let limit = match self.read_limit.get() { 0 => 13, limit => limit };
            let count = bytes.len().min(output.len()).min(limit);
            output[..count].copy_from_slice(&bytes[..count]);
            Ok(Some(count))
        }
        fn reset(&self, name: &str) -> Result<(), Self::Error> {
            self.files.borrow_mut().insert(name.into(), Vec::new());
            Ok(())
        }
        fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
            if data.len() > MAX_TRANSFER_BYTES { return Err("write exceeds transfer limit"); }
            if self.fail_index_append.get() && name.ends_with(".idx") && offset != 0 {
                return Err("quota");
            }
            let mut files = self.files.borrow_mut();
            let bytes = files.get_mut(name).ok_or("missing")?;
            if bytes.len() != offset as usize { return Err("offset"); }
            bytes.extend_from_slice(data);
            Ok(())
        }
        fn publish(&self, data: &[u8]) -> Result<(), Self::Error> {
            if self.fail_manifest.get() { return Err("write failed"); }
            self.files.borrow_mut().insert(MANIFEST.into(), data.into());
            Ok(())
        }
    }

    struct Bytes<'a>(&'a [u8]);
    impl Input for Bytes<'_> {
        type Error = ();
        fn read(&mut self, output: &mut [u8]) -> Result<usize, ()> {
            let count = self.0.len().min(output.len()).min(13);
            output[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    #[test]
    fn category_reads_allow_short_reads_and_detect_truncation() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new(&store).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example","attributes":{"friendly_name":"Example"}}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 32];
        loop {
            let (length, count) = manifest.read_category(&store, Category::Sensors, bytes.len() as u32, &mut chunk).unwrap();
            bytes.extend_from_slice(&chunk[..count]);
            if count == 0 { assert_eq!(bytes.len(), length as usize); break; }
        }
        assert_eq!(bytes, br#"[["sensor.example","Example"]]"#);
        store.files.borrow_mut().get_mut(&manifest.file_name(Category::Sensors as usize)).unwrap().truncate(3);
        assert_eq!(manifest.read_category(&store, Category::Sensors, 3, &mut chunk), Err(Error::Invalid));
    }

    #[test]
    fn loading_validates_cache_files_without_collecting_the_catalog() {
        let store = Memory::default();
        assert_eq!(load(&store), Ok(None));
        let mut refresh = RestRefresh::new(&store).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"},{"entity_id":"camera.front"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(load(&store), Ok(Some(manifest.clone())));

        let name = manifest.file_name(Category::Sensors as usize);
        let original = store.files.borrow().get(&name).unwrap().clone();
        store.files.borrow_mut().get_mut(&name).unwrap().extend_from_slice(b"garbage");
        assert_eq!(load(&store), Err(Error::Invalid));
        store.files.borrow_mut().insert(name.clone(), original);
        store.files.borrow_mut().get_mut(&name).unwrap()[2] = b'!';
        assert_eq!(load(&store), Err(Error::Invalid));
    }

    #[test]
    fn indexed_cache_rejects_truncated_or_corrupt_index() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new_for_source(&store, [7; 32]).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        let name = manifest.index_name(Category::Sensors as usize);
        let original = store.files.borrow().get(&name).unwrap().clone();
        store.read_limit.set(1);
        assert_eq!(load_for_source(&store, [7; 32]), Ok(Some(manifest)));
        store.read_limit.set(0);
        store.files.borrow_mut().get_mut(&name).unwrap().truncate(4);
        assert!(load_for_source(&store, [7; 32]).is_err());
        store.files.borrow_mut().insert(name.clone(), original.clone());
        store.files.borrow_mut().get_mut(&name).unwrap().push(0);
        assert_eq!(load_for_source(&store, [7; 32]), Err(Error::Invalid));
        store.files.borrow_mut().insert(name.clone(), original);
        store.files.borrow_mut().get_mut(&name).unwrap()[0] = 2;
        assert_eq!(load_for_source(&store, [7; 32]), Err(Error::Invalid));
    }

    #[test]
    fn index_write_failure_preserves_the_published_generation() {
        let store = Memory::default();
        let source = [7; 32];
        let mut initial = RestRefresh::new_for_source(&store, source).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let manifest = initial.finish(&store).unwrap();
        let original = store.files.borrow().get(MANIFEST).unwrap().clone();
        let mut replacement = RestRefresh::new_for_source(&store, source).unwrap();
        store.fail_index_append.set(true);
        replacement.feed(&store, b"[").unwrap();
        for index in 0..7 {
            let entity = format!(r#"{}{{"entity_id":"sensor.item_{index}"}}"#, if index == 0 { "" } else { "," });
            replacement.feed(&store, entity.as_bytes()).unwrap();
        }
        assert_eq!(replacement.feed(&store, br#",{"entity_id":"sensor.last"}"#), Err(Error::Storage("quota")));
        assert!(replacement.finish(&store).is_err());
        assert_eq!(store.files.borrow().get(MANIFEST).unwrap(), &original);
        assert_eq!(load_for_source(&store, source), Ok(Some(manifest)));
    }

    #[test]
    fn source_bound_legacy_manifests_remain_readable() {
        let store = Memory::default();
        let source = [7; 32];
        let mut refresh = RestRefresh::new_for_source(&store, source).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        let files = store.files.borrow();
        let offsets: Vec<Vec<u32>> = (0..6).map(|category| {
            files.get(&manifest.index_name(category)).unwrap().chunks_exact(4)
                .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap())).collect()
        }).collect();
        drop(files);
        let legacy = serde_json::to_vec(&serde_json::json!({
            "version": 3, "generation": manifest.generation, "source": source,
            "counts": manifest.counts, "overflow": 0, "offsets": offsets,
        })).unwrap();
        store.files.borrow_mut().insert(MANIFEST.into(), legacy);
        let loaded = load_for_source(&store, source).unwrap().unwrap();
        assert_eq!(choice(&store, &loaded, Category::Sensors, 0).unwrap().id, "sensor.example");
    }

    #[test]
    fn persisted_cache_is_bound_to_its_home_assistant_configuration() {
        let store = Memory::default();
        let source = [7; 32];
        let mut refresh = RestRefresh::new_for_source(&store, source).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(load_for_source(&store, source), Ok(Some(manifest)));
        assert_eq!(load_for_source(&store, [8; 32]), Ok(None));

        let mut legacy = RestRefresh::new(&store).unwrap();
        legacy.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        legacy.finish(&store).unwrap();
        assert_eq!(load_for_source(&store, source), Ok(None));
    }

    #[test]
    fn refresh_recovers_from_a_corrupt_manifest_only_after_complete_input() {
        let store = Memory::default();
        store.files.borrow_mut().insert("manifest.json".into(), b"broken".to_vec());
        let mut refresh = RestRefresh::new_for_source(&store, [3; 32]).unwrap();
        assert!(refresh.recovered_corrupt_manifest());
        assert!(refresh.feed(&store, b"[invalid]").is_err());
        assert!(refresh.finish(&store).is_err());
        assert_eq!(store.files.borrow().get("manifest.json").unwrap(), b"broken");
        let mut refresh = RestRefresh::new_for_source(&store, [3; 32]).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.example"}]"#).unwrap();
        refresh.finish(&store).unwrap();
        assert!(load_for_source(&store, [3; 32]).unwrap().is_some());
    }

    #[test]
    fn rest_refresh_exposes_completed_records_before_the_generation_is_committed() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new_for_source(&store, [4; 32]).unwrap();
        refresh.feed(&store, br#"[{"entity_id":"sensor.one"},"#).unwrap();
        let mut bytes = [0; 128];
        let mut count = 0;
        loop {
            let read = refresh.read_visible(&store, Category::Sensors, count as u32, &mut bytes[count..]).unwrap();
            if read == 0 { break; }
            count += read;
        }
        assert_eq!(&bytes[..count], br#"[["sensor.one","sensor.one"]"#);
        assert!(load_for_source(&store, [4; 32]).unwrap().is_none());
        refresh.feed(&store, br#"{"entity_id":"sensor.two"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(page(&store, &manifest, Category::Sensors, 0).unwrap().len(), 2);
        assert_eq!(load_for_source(&store, [4; 32]), Ok(Some(manifest)));
    }

    #[test]
    fn interleaved_categories_share_serialization_buffer_and_keep_page_indexes() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new_for_source(&store, [4; 32]).unwrap();
        let mut input = String::from("[");
        for index in 0..17 {
            if index != 0 { input.push(','); }
            input.push_str(&format!(r#"{{"entity_id":"sensor.s{index}"}},{{"entity_id":"camera.c{index}"}}"#));
        }
        input.push(']');
        refresh.feed(&store, input.as_bytes()).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        for (category, domain) in [(Category::Sensors, "sensor.s"), (Category::Cameras, "camera.c"),
            (Category::OtherEntities, "camera.c")] {
            assert_eq!(manifest.count(category), 17);
            for index in [0, 7, 8, 15, 16] {
                assert_eq!(choice(&store, &manifest, category, index).unwrap().id, format!("{domain}{index}"));
            }
        }
        assert_eq!(load_for_source(&store, [4; 32]), Ok(Some(manifest)));
    }

    #[test]
    fn websocket_refresh_parses_fragmented_reordered_envelopes_and_delays_visibility() {
        let store = Memory::default();
        let mut refresh = WebSocketRefresh::new_for_source(&store, [9; 32], 42).unwrap();
        assert_eq!(refresh.message_match(), WebSocketMatch::Pending);
        refresh.feed(&store, br#"{"unknown":{"nested":[true,null,123,"ignored"]},"#).unwrap();
        assert!(store.files.borrow().is_empty());
        let first = br#""result":[{"entity_id":"sensor.one"}],"#;
        for byte in first { refresh.feed(&store, core::slice::from_ref(byte)).unwrap(); }
        assert_eq!(refresh.read_visible(&store, Category::Sensors, 0, &mut [0; 128]), Ok(None));
        let rest = br#""success":true,"ty\u0070e":"result","id":42}"#;
        for byte in rest { refresh.feed(&store, core::slice::from_ref(byte)).unwrap(); }
        assert_eq!(refresh.message_match(), WebSocketMatch::Expected);
        let mut output = [0; 128];
        assert!(refresh.read_visible(&store, Category::Sensors, 0, &mut output).unwrap().unwrap() > 0);
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(choice(&store, &manifest, Category::Sensors, 0).unwrap().id, "sensor.one");
        assert_eq!(load_for_source(&store, [9; 32]), Ok(Some(manifest)));
    }

    #[test]
    fn websocket_deferred_records_use_the_input_buffer_for_cache_writes() {
        #[derive(Default)]
        struct Tracked {
            memory: Memory,
            scratch: Cell<usize>,
            writes: Cell<usize>,
            reads: Cell<usize>,
            check_reads: Cell<bool>,
        }
        impl Store for Tracked {
            type Error = &'static str;
            fn read(&self, name: &str, offset: u32, output: &mut [u8]) -> Result<Option<usize>, Self::Error> {
                self.reads.set(self.reads.get() + 1);
                if self.check_reads.get() {
                    let start = self.scratch.get();
                    let pointer = output.as_ptr() as usize;
                    assert!(pointer >= start && pointer + output.len() <= start + MAX_TRANSFER_BYTES);
                }
                self.memory.read(name, offset, output)
            }
            fn reset(&self, name: &str) -> Result<(), Self::Error> { self.memory.reset(name) }
            fn append(&self, name: &str, offset: u32, data: &[u8]) -> Result<(), Self::Error> {
                let start = self.scratch.get();
                let pointer = data.as_ptr() as usize;
                assert!(pointer >= start && pointer + data.len() <= start + MAX_TRANSFER_BYTES);
                self.writes.set(self.writes.get() + 1);
                self.memory.append(name, offset, data)
            }
            fn publish(&self, data: &[u8]) -> Result<(), Self::Error> {
                let start = self.scratch.get();
                let pointer = data.as_ptr() as usize;
                assert!(pointer >= start && pointer + data.len() <= start + MAX_TRANSFER_BYTES);
                self.memory.publish(data)
            }
        }
        let store = Tracked::default();
        let states = (0..10).map(|index| format!(
            r#"{{"entity_id":"sensor.item_{index}","attributes":{{"friendly_name":"quoted \"name\""}}}}"#
        )).collect::<Vec<_>>().join(",");
        let response = format!(r#"{{"result":[{states},{{"entity_id":"camera.front"}}],"id":42,"type":"result","success":true}}"#);
        let mut buffer = [0; MAX_TRANSFER_BYTES];
        let plan = prepare_websocket(&store, &mut buffer).unwrap();
        let initial_reads = store.reads.get();
        buffer[..response.len()].copy_from_slice(response.as_bytes());
        store.scratch.set(buffer.as_ptr() as usize);
        let mut refresh = WebSocketRefresh::new_prepared(&store, [9; 32], 42, plan).unwrap();
        let consumed = refresh.feed_deferred(&store, &buffer[..response.len()], true).unwrap();
        assert_eq!(refresh.message_match(), WebSocketMatch::Expected);
        refresh.feed_deferred(&store, &buffer[consumed..response.len()], false).unwrap();
        assert!(!refresh.pending.is_empty());
        assert_eq!(store.writes.get(), 0);
        assert_eq!(refresh.inner.as_ref().unwrap().writer.buffer.capacity(), 0);
        refresh.flush_deferred(&store, &mut buffer).unwrap();
        assert!(store.writes.get() > 0);
        assert_eq!(store.reads.get(), initial_reads);
        let manifest = refresh.finish_with_buffer(&store, &mut buffer).unwrap();
        assert_eq!(manifest.count(Category::Sensors), 10);
        assert_eq!(manifest.count(Category::Cameras), 1);
        assert_eq!(manifest.count(Category::OtherEntities), 1);
        store.check_reads.set(true);
        let mut validator = Validator::for_source_with_buffer(&store, [9; 32], &mut buffer).unwrap().unwrap();
        while !validator.step_with_buffer(&store, &mut buffer).unwrap() {}
        assert_eq!(validator.into_manifest(), Some(manifest.clone()));
        let rows = page_with_buffer(&store, &manifest, Category::Sensors, 9, &mut buffer).unwrap();
        assert_eq!(rows[1].name, "quoted \"name\"");

        let plan = prepare_websocket(&store, &mut buffer).unwrap();
        let empty = br#"{"id":43,"type":"result","success":true,"result":[]}"#;
        buffer[..empty.len()].copy_from_slice(empty);
        let mut refresh = WebSocketRefresh::new_prepared(&store, [9; 32], 43, plan).unwrap();
        refresh.feed_deferred(&store, &buffer[..empty.len()], false).unwrap();
        refresh.flush_deferred(&store, &mut buffer).unwrap();
        let empty_manifest = refresh.finish_with_buffer(&store, &mut buffer).unwrap();
        assert_eq!(empty_manifest.count(Category::Sensors), 0);
        let mut validator = Validator::for_source_with_buffer(&store, [9; 32], &mut buffer).unwrap().unwrap();
        while !validator.step_with_buffer(&store, &mut buffer).unwrap() {}
        assert_eq!(validator.into_manifest(), Some(empty_manifest));
    }

    #[test]
    fn deferred_cache_finalization_failures_preserve_the_old_generation() {
        let store = Memory::default();
        let source = [7; 32];
        let mut initial = RestRefresh::new_for_source(&store, source).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let old = initial.finish(&store).unwrap();
        let mut buffer = [0; MAX_TRANSFER_BYTES];
        for fail_index in [true, false] {
            let plan = prepare_websocket(&store, &mut buffer).unwrap();
            let response = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.new"}]}"#;
            buffer[..response.len()].copy_from_slice(response);
            let mut refresh = WebSocketRefresh::new_prepared(&store, source, 2, plan).unwrap();
            refresh.feed_deferred(&store, &buffer[..response.len()], false).unwrap();
            refresh.flush_deferred(&store, &mut buffer).unwrap();
            store.fail_index_append.set(fail_index);
            store.fail_manifest.set(!fail_index);
            let expected = if fail_index { "quota" } else { "write failed" };
            assert_eq!(refresh.finish_with_buffer(&store, &mut buffer), Err(Error::Storage(expected)));
            store.fail_index_append.set(false);
            store.fail_manifest.set(false);
            assert_eq!(load_for_source(&store, source), Ok(Some(old.clone())));
        }
    }

    #[test]
    fn websocket_matching_stops_before_unrelated_bodies_and_resumes_expected_results() {
        let store = Memory::default();
        let mut unrelated = WebSocketRefresh::new_for_source(&store, [9; 32], 42).unwrap();
        let event = br#"{"id":7,"type":"event","result":[{"entity_id":"sensor.other"}]}"#;
        let consumed = unrelated.feed_until_match(&store, event).unwrap();
        assert_eq!(unrelated.message_match(), WebSocketMatch::Other);
        assert_eq!(&event[consumed..], br#","type":"event","result":[{"entity_id":"sensor.other"}]}"#);
        assert!(store.files.borrow().is_empty());

        let mut expected = WebSocketRefresh::new_for_source(&store, [9; 32], 42).unwrap();
        assert_eq!(expected.feed_until_match(&store, br#"{"type":"result","id":4"#).unwrap(), 23);
        assert_eq!(expected.message_match(), WebSocketMatch::Pending);
        let rest = br#"2,"success":true,"result":[{"entity_id":"sensor.ok"}]}"#;
        let consumed = expected.feed_until_match(&store, rest).unwrap();
        assert_eq!(expected.message_match(), WebSocketMatch::Expected);
        assert_eq!(&rest[consumed..], br#","success":true,"result":[{"entity_id":"sensor.ok"}]}"#);
        expected.feed(&store, &rest[consumed..]).unwrap();
        let manifest = expected.finish(&store).unwrap();
        assert_eq!(choice(&store, &manifest, Category::Sensors, 0).unwrap().id, "sensor.ok");
    }

    #[test]
    fn websocket_refresh_rejects_bad_envelopes_without_replacing_cache() {
        let store = Memory::default();
        let mut initial = RestRefresh::new_for_source(&store, [9; 32]).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let old = initial.finish(&store).unwrap();
        let cases: &[(&[u8], Error<(), &str>)] = &[
            (br#"{"id":41,"type":"result","success":true,"result":[]}"#, Error::Invalid),
            (br#"{"id":42,"type":"event","success":true,"result":[]}"#, Error::Invalid),
            (br#"{"id":42,"type":"result","success":false,"error":{"code":"failed"}}"#, Error::RemoteFailure),
            (br#"{"id":42,"id":42,"type":"result","success":true,"result":[]}"#, Error::Invalid),
            (br#"{"id":42,"type":"result","success":true,"result":[],"extra":[1,]}"#, Error::Invalid),
            (br#"{"id":42,"type":"result","success":true,"result":[],}"#, Error::Invalid),
        ];
        for (input, expected) in cases {
            let mut refresh = WebSocketRefresh::new_for_source(&store, [9; 32], 42).unwrap();
            let result = refresh.feed(&store, input).and_then(|()| refresh.finish(&store));
            assert_eq!(&result.err().unwrap(), expected);
            assert_eq!(load_for_source(&store, [9; 32]), Ok(Some(old.clone())));
        }
    }

    #[test]
    fn websocket_refresh_skips_large_unwanted_values_in_bounded_chunks() {
        let store = Memory::default();
        let mut refresh = WebSocketRefresh::new_for_source(&store, [1; 32], 7).unwrap();
        refresh.feed(&store, br#"{"id":7,"type":"result","success":true,"other":""#).unwrap();
        let chunk = [b'x'; 4096];
        for _ in 0..256 { refresh.feed(&store, &chunk).unwrap(); }
        refresh.feed(&store, br#"","result":[{"entity_id":"sensor.ok","attributes":{"huge":""#).unwrap();
        for _ in 0..256 { refresh.feed(&store, &chunk).unwrap(); }
        refresh.feed(&store, br#""}}]}"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(choice(&store, &manifest, Category::Sensors, 0).unwrap().id, "sensor.ok");
    }

    #[test]
    fn rest_streams_fragmented_states_and_never_publishes_invalid_input() {
        let store = Memory::default();
        let data = br#" [ {"entity_id":"sensor.first","attributes":{"friendly_name":"A \"quoted\" name","nested":{"value":"}"}}}, {"entity_id":"camera.front"} ] "#;
        let mut refresh = RestRefresh::new(&store).unwrap();
        for chunk in data.chunks(3) { refresh.feed(&store, chunk).unwrap(); }
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(manifest.count(Category::Sensors), 1);
        assert_eq!(choice(&store, &manifest, Category::Sensors, 0).unwrap().name, "A \"quoted\" name");
        assert_eq!(manifest.count(Category::Cameras), 1);
        let original = store.files.borrow().get(MANIFEST).unwrap().clone();
        for invalid in [
            b"[{\"entity_id\":\"sensor.x\"},]".as_slice(),
            b"[{\"entity_id\":\"sensor.x\"}".as_slice(),
            b"[] trailing".as_slice(),
        ] {
            let mut refresh = RestRefresh::new(&store).unwrap();
            if refresh.feed(&store, invalid).is_ok() { assert_eq!(refresh.finish(&store), Err(Error::Invalid)); }
            assert_eq!(store.files.borrow().get(MANIFEST).unwrap(), &original);
        }
    }

    #[test]
    fn a_failed_refresh_cannot_later_publish() {
        let store = Memory::default();
        let mut rest = RestRefresh::new(&store).unwrap();
        assert_eq!(rest.feed(&store, br#"[{"entity_id":"sensor.bad","x":[1,]}]"#), Err(Error::Invalid));
        assert_eq!(rest.feed(&store, b"]"), Err(Error::Invalid));
        assert_eq!(rest.finish(&store), Err(Error::Invalid));
        assert!(!store.files.borrow().contains_key(MANIFEST));

        let mut websocket = Refresh::new(&store, 3).unwrap();
        let malformed = br#"{"id":3,"type":"result","success":true,"result":[{"entity_id":"sensor.bad","x":[1,]}]}"#;
        let mut input = Bytes(malformed);
        let error = loop {
            match websocket.step(&store, &mut input) {
                Err(error) => break error,
                Ok(None) => {}
                Ok(Some(_)) => panic!("invalid response was published"),
            }
        };
        assert_eq!(error, Error::Invalid);
        assert_eq!(websocket.step(&store, &mut Bytes(b"")), Err(Error::Invalid));
        assert!(!store.files.borrow().contains_key(MANIFEST));
    }

    #[test]
    fn rest_stream_handles_more_than_a_megabyte_without_retaining_the_response() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new(&store).unwrap();
        refresh.feed(&store, b"[").unwrap();
        let padding = "x".repeat(1500);
        let mut total = 0;
        for index in 0..951 {
            let state = format!(
                r#"{}{{"entity_id":"sensor.item_{index}","attributes":{{"private":"{padding}"}}}}"#,
                if index == 0 { "" } else { "," },
            );
            total += state.len();
            for chunk in state.as_bytes().chunks(97) { refresh.feed(&store, chunk).unwrap(); }
        }
        assert!(total > 1024 * 1024);
        refresh.feed(&store, b"]").unwrap();
        let manifest = refresh.finish(&store).unwrap();
        assert_eq!(manifest.count(Category::Sensors), 951);
        assert_eq!(choice(&store, &manifest, Category::Sensors, 950).unwrap().id, "sensor.item_950");
    }

    #[test]
    fn rest_skips_a_single_large_attribute_without_buffering_the_state() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new(&store).unwrap();
        refresh.feed(&store, br#"[{"attributes":{"unneeded":""#).unwrap();
        let chunk = [b'x'; 4096];
        for _ in 0..512 { refresh.feed(&store, &chunk).unwrap(); }
        refresh.feed(&store, br#"","friendly_name":"Power"},"entity_id":"sensor.power"}]"#).unwrap();
        let manifest = refresh.finish(&store).unwrap();
        let choice = choice(&store, &manifest, Category::Sensors, 0).unwrap();
        assert_eq!((choice.id.as_str(), choice.name.as_str()), ("sensor.power", "Power"));
        assert!(store.files.borrow().values().all(|bytes| !bytes.windows(20).any(|s| s == [b'x'; 20])));
    }

    #[test]
    fn stores_filtered_pages_and_preserves_old_generation_on_failure() {
        let store = Memory::default();
        let mut states = Vec::new();
        for index in 0..951 {
            states.push(format!(r#"{{"entity_id":"sensor.item_{index}","attributes":{{"friendly_name":"Item {index}"}}}}"#));
        }
        states.extend(vec![
            r#"{"entity_id":"camera.front","attributes":{"friendly_name":"Front \"Door\""},"state":"secret"}"#.into(),
            r#"{"entity_id":"switch.lamp","attributes":{}}"#.into(),
        ]);
        let message = format!(r#"{{"id":7,"type":"result","success":true,"result":[{}]}}"#, states.join(","));
        let first = refresh(&store, &mut Bytes(message.as_bytes()), 7).unwrap();
        assert_eq!(first.count(Category::Sensors), 951);
        assert_eq!(first.count(Category::Cameras), 1);
        assert_eq!(first.count(Category::OtherEntities), 1);
        assert_eq!(choice(&store, &first, Category::Sensors, 950).unwrap().name, "Item 950");
        assert_eq!(choice(&store, &first, Category::Cameras, 0).unwrap().name, "Front \"Door\"");
        assert_eq!(choice(&store, &first, Category::Switches, 0).unwrap().name, "switch.lamp");
        assert!(store.files.borrow().values().all(|bytes| !bytes.windows(6).any(|s| s == b"secret")));
        assert_eq!(store.files.borrow().len(), 13);
        for category in 0..6 {
            let files = store.files.borrow();
            let rows: serde_json::Value = serde_json::from_slice(files.get(&first.file_name(category)).unwrap()).unwrap();
            assert_eq!(rows.as_array().unwrap().len(), first.counts[category]);
        }

        let original_manifest = store.files.borrow().get(MANIFEST).unwrap().clone();
        let truncated = &message.as_bytes()[..message.len() - 1];
        assert_eq!(refresh(&store, &mut Bytes(truncated), 7), Err(Error::Invalid));
        assert_eq!(store.files.borrow().get(MANIFEST).unwrap(), &original_manifest);
        assert_eq!(choice(&store, &first, Category::Sensors, 950).unwrap().name, "Item 950");

        store.fail_manifest.set(true);
        assert_eq!(refresh(&store, &mut Bytes(message.as_bytes()), 7), Err(Error::Storage("write failed")));
        assert_eq!(store.files.borrow().get(MANIFEST).unwrap(), &original_manifest);
        assert_eq!(choice(&store, &first, Category::Cameras, 0).unwrap().id, "camera.front");

        store.fail_manifest.set(false);
        let next = br#"{"id":8,"type":"result","success":true,"result":[{"entity_id":"sensor.new"}]}"#;
        let second = refresh(&store, &mut Bytes(next), 8).unwrap();
        assert_eq!(second.count(Category::Sensors), 1);
        assert_eq!(choice(&store, &second, Category::Sensors, 0).unwrap().id, "sensor.new");
        assert_eq!(choice(&store, &second, Category::Sensors, 1), Err(Error::Invalid));
        assert_eq!(choice(&store, &first, Category::Sensors, 950).unwrap().name, "Item 950");
    }

    #[test]
    fn refresh_can_yield_between_entities_without_publishing_partial_pages() {
        let store = Memory::default();
        let states: Vec<_> = (0..70)
            .map(|index| format!(r#"{{"entity_id":"sensor.item_{index}"}}"#))
            .collect();
        let body = format!(r#"{{"id":3,"type":"result","success":true,"result":[{}]}}"#, states.join(","));
        let mut refresh = Refresh::new(&store, 3).unwrap();
        let manifest = loop {
            let mut input = Bytes(&body.as_bytes()[refresh.offset()..]);
            match refresh.step(&store, &mut input).unwrap() {
                Some(manifest) => break manifest,
                None => assert!(!store.files.borrow().contains_key(MANIFEST)),
            }
        };
        assert_eq!(manifest.count(Category::Sensors), 70);
        assert_eq!(choice(&store, &manifest, Category::Sensors, 69).unwrap().id, "sensor.item_69");
    }

    #[test]
    fn category_can_exceed_legacy_count_limits_without_growing_the_manifest() {
        let store = Memory::default();
        let original = br#"{"id":2,"type":"result","success":true,"result":[{"entity_id":"sensor.old"}]}"#;
        let previous = refresh(&store, &mut Bytes(original), 2).unwrap();
        let mut states: Vec<_> = (0..5000)
            .map(|index| format!(r#"{{"entity_id":"switch.item_{index}"}}"#)).collect();
        states.push(r#"{"entity_id":"sensor.power"}"#.into());
        let body = format!(r#"{{"id":3,"type":"result","success":true,"result":[{}]}}"#, states.join(","));
        let manifest = refresh(&store, &mut Bytes(body.as_bytes()), 3).unwrap();
        assert_eq!(manifest.count(Category::Switches), 5000);
        assert_eq!(choice(&store, &manifest, Category::Switches, 4999).unwrap().id, "switch.item_4999");
        assert_eq!(load(&store), Ok(Some(manifest)));
        assert!(store.files.borrow().get(MANIFEST).unwrap().len() < 1024);
        assert_eq!(choice(&store, &previous, Category::Sensors, 0).unwrap().id, "sensor.old");
    }

    #[test]
    fn a_category_can_exceed_one_megabyte_without_an_in_memory_index() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new_for_source(&store, [9; 32]).unwrap();
        refresh.feed(&store, b"[").unwrap();
        let name = "n".repeat(128);
        for index in 0..8000 {
            let state = format!(r#"{}{{"entity_id":"sensor.item_{index}","attributes":{{"friendly_name":"{name}"}}}}"#,
                if index == 0 { "" } else { "," });
            refresh.feed(&store, state.as_bytes()).unwrap();
        }
        refresh.feed(&store, b"]").unwrap();
        let manifest = refresh.finish(&store).unwrap();
        assert!(manifest.lengths[Category::Sensors as usize] > 1024 * 1024);
        assert!(manifest.offsets.iter().all(Vec::is_empty));
        assert_eq!(choice(&store, &manifest, Category::Sensors, 7999).unwrap().name, name);
        assert_eq!(load_for_source(&store, [9; 32]), Ok(Some(manifest)));
    }

    #[test]
    fn large_pages_use_bounded_cache_transfers() {
        let store = Memory::default();
        let mut refresh = RestRefresh::new_for_source(&store, [9; 32]).unwrap();
        refresh.feed(&store, b"[").unwrap();
        let name = "\"".repeat(128);
        for index in 0..8 {
            let id = format!("sensor.{}{}", "a".repeat(247), index);
            let state = serde_json::json!({"entity_id": id, "attributes": {"friendly_name": name}});
            if index != 0 { refresh.feed(&store, b",").unwrap(); }
            refresh.feed(&store, serde_json::to_string(&state).unwrap().as_bytes()).unwrap();
        }
        refresh.feed(&store, b"]").unwrap();
        store.read_limit.set(8192);
        let mut output = [0; 8192];
        assert_eq!(refresh.read_visible(&store, Category::Sensors, 0, &mut output).unwrap(), MAX_TRANSFER_BYTES);
        let manifest = refresh.finish(&store).unwrap();
        assert!(manifest.lengths[Category::Sensors as usize] > MAX_TRANSFER_BYTES as u32);
        assert_eq!(page(&store, &manifest, Category::Sensors, 0).unwrap().len(), 8);
        assert_eq!(manifest.read_category(&store, Category::Sensors, 0, &mut output).unwrap().1, MAX_TRANSFER_BYTES);
    }

    #[test]
    fn oversized_rest_refresh_preserves_previous_complete_cache() {
        let store = Memory::default();
        let mut initial = RestRefresh::new(&store).unwrap();
        initial.feed(&store, br#"[{"entity_id":"sensor.old"}]"#).unwrap();
        let previous = initial.finish(&store).unwrap();
        let original_manifest = store.files.borrow().get(MANIFEST).unwrap().clone();

        let mut refresh = RestRefresh::new(&store).unwrap();
        refresh.feed(&store, b"[").unwrap();
        for index in 0..LEGACY_LIMITS[Category::Switches as usize] {
            let state = format!(
                r#"{}{{"entity_id":"switch.item_{index}"}}"#,
                if index == 0 { "" } else { "," },
            );
            refresh.feed(&store, state.as_bytes()).unwrap();
        }
        let oversized = format!(r#",{{"entity_id":"switch.{}"}}"#, "x".repeat(256));
        assert_eq!(refresh.feed(&store, oversized.as_bytes()), Err(Error::Invalid));
        assert_eq!(store.files.borrow().get(MANIFEST).unwrap(), &original_manifest);
        assert_eq!(choice(&store, &previous, Category::Sensors, 0).unwrap().id, "sensor.old");
    }
}
