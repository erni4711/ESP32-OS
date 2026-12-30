//! Shared kernel-owned bitmap payloads behind process-owned opaque font handles.

use crate::bitmap_font::Font;
use crate::native_ipc::{BUSY, INVALID, NO_MEMORY};
use std::sync::Mutex;

const IDLE_NS: u64 = 10_000_000_000;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;
const MAX_HANDLES: usize = 128;
const MAX_NAME: usize = 64;

struct Entry {
    name: [u8; MAX_NAME],
    len: usize,
    font: Option<Font>,
    last_used: u64,
}

impl Entry {
    fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len]).expect("validated font name")
    }
}

struct Handle {
    id: u32,
    pid: u32,
    entry: usize,
}

trait Source {
    fn size(&mut self, name: &str) -> Result<usize, i32>;
    fn load(&mut self, name: &str, size: usize) -> Result<Font, i32>;
    fn has_room(&self, bytes: usize) -> bool;
}

struct Storage;

fn with_path<R>(name: &str, f: impl FnOnce(&str) -> R) -> R {
    let mut path = [0; 75];
    let prefix = b"/sys/fonts/";
    path[..prefix.len()].copy_from_slice(prefix);
    path[prefix.len()..prefix.len() + name.len()].copy_from_slice(name.as_bytes());
    f(core::str::from_utf8(&path[..prefix.len() + name.len()]).expect("validated font path"))
}

impl Source for Storage {
    fn size(&mut self, name: &str) -> Result<usize, i32> {
        with_path(name, Font::file_size)
    }

    fn load(&mut self, name: &str, size: usize) -> Result<Font, i32> {
        with_path(name, |path| Font::load(path, size))
    }

    fn has_room(&self, bytes: usize) -> bool {
        crate::sys::system_belegung_moeglich(bytes.saturating_add(1024))
    }
}

struct Cache {
    entries: [Option<Entry>; MAX_ENTRIES],
    handles: [Option<Handle>; MAX_HANDLES],
    next_id: u32,
    bytes: usize,
}

impl Cache {
    const fn new() -> Self {
        Self {
            entries: [const { None }; MAX_ENTRIES],
            handles: [const { None }; MAX_HANDLES],
            next_id: 1,
            bytes: 0,
        }
    }

    fn referenced(&self, index: usize) -> bool {
        self.handles.iter().flatten().any(|handle| handle.entry == index)
    }

    fn evict(&mut self, index: usize) {
        if let Some(entry) = self.entries[index].as_mut() {
            if let Some(font) = entry.font.take() {
                self.bytes -= font.byte_len();
            }
        }
        if !self.referenced(index) { self.entries[index] = None; }
    }

    fn oldest(&self, exclude: Option<usize>) -> Option<usize> {
        self.entries.iter().enumerate()
            .filter(|(index, entry)| Some(*index) != exclude && entry.as_ref().is_some_and(|entry| entry.font.is_some()))
            .min_by_key(|(_, entry)| entry.as_ref().unwrap().last_used)
            .map(|(index, _)| index)
    }

    fn maintain(&mut self, now: u64, source: &impl Source) {
        for index in 0..MAX_ENTRIES {
            if self.entries[index].as_ref().is_some_and(|entry| now.saturating_sub(entry.last_used) >= IDLE_NS) {
                self.evict(index);
            }
        }
        while !source.has_room(0) {
            let Some(index) = self.oldest(None) else { break };
            self.evict(index);
        }
    }

    fn ensure_loaded(&mut self, index: usize, now: u64, source: &mut impl Source) -> Result<(), i32> {
        let entry = self.entries[index].as_ref().ok_or(INVALID)?;
        if entry.font.is_some() {
            self.entries[index].as_mut().unwrap().last_used = now;
            return Ok(());
        }
        let size = source.size(entry.name())?;
        if size > MAX_BYTES { return Err(NO_MEMORY); }
        while self.bytes.saturating_add(size) > MAX_BYTES || !source.has_room(size) {
            let oldest = self.oldest(Some(index)).ok_or(NO_MEMORY)?;
            self.evict(oldest);
        }
        let entry = self.entries[index].as_mut().unwrap();
        let font = source.load(entry.name(), size)?;
        // A file replaced between metadata lookup and loading must not bypass the cap.
        if font.byte_len() != size { return Err(INVALID); }
        self.bytes += font.byte_len();
        entry.font = Some(font);
        entry.last_used = now;
        Ok(())
    }

    fn open(&mut self, pid: u32, name: &str, now: u64, source: &mut impl Source) -> Result<u32, i32> {
        if pid == 0 || name.is_empty() || name.len() > MAX_NAME { return Err(INVALID); }
        if self.next_id > i32::MAX as u32 { return Err(BUSY); }
        let handle_slot = self.handles.iter().position(Option::is_none).ok_or(BUSY)?;
        self.maintain(now, source);
        let index = if let Some(index) = self.entries.iter().position(|entry|
            entry.as_ref().is_some_and(|entry| entry.name() == name))
        {
            index
        } else {
            let index = self.entries.iter().position(Option::is_none).or_else(||
                self.entries.iter().enumerate().filter(|(index, _)| !self.referenced(*index))
                    .min_by_key(|(_, entry)| entry.as_ref().unwrap().last_used).map(|(index, _)| index)
            ).ok_or(BUSY)?;
            self.evict(index);
            let mut stored = [0; MAX_NAME];
            stored[..name.len()].copy_from_slice(name.as_bytes());
            self.entries[index] = Some(Entry { name: stored, len: name.len(), font: None, last_used: now });
            index
        };
        if let Err(error) = self.ensure_loaded(index, now, source) {
            if !self.referenced(index) && self.entries[index].as_ref().is_some_and(|entry| entry.font.is_none()) {
                self.entries[index] = None;
            }
            return Err(error);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.handles[handle_slot] = Some(Handle { id, pid, entry: index });
        Ok(id)
    }

    fn entry(&self, pid: u32, id: u32) -> Result<usize, i32> {
        self.handles.iter().flatten().find(|handle| pid != 0 && handle.pid == pid && handle.id == id)
            .map(|handle| handle.entry).ok_or(INVALID)
    }

    fn with_font<R>(&mut self, pid: u32, id: u32, now: u64, source: &mut impl Source,
        f: impl FnOnce(&Font) -> Result<R, i32>) -> Result<R, i32>
    {
        let index = self.entry(pid, id)?;
        self.maintain(now, source);
        self.ensure_loaded(index, now, source)?;
        f(self.entries[index].as_ref().unwrap().font.as_ref().unwrap())
    }

    fn close(&mut self, pid: u32, id: u32) -> Result<(), i32> {
        let index = self.handles.iter().position(|handle|
            handle.as_ref().is_some_and(|handle| pid != 0 && handle.pid == pid && handle.id == id)
        ).ok_or(INVALID)?;
        let entry = self.handles[index].take().unwrap().entry;
        if !self.referenced(entry) && self.entries[entry].as_ref().is_some_and(|entry| entry.font.is_none()) {
            self.entries[entry] = None;
        }
        Ok(())
    }

    fn process_end(&mut self, pid: u32) {
        for handle in &mut self.handles {
            if handle.as_ref().is_some_and(|handle| handle.pid == pid) { *handle = None; }
        }
        for index in 0..MAX_ENTRIES {
            if !self.referenced(index) && self.entries[index].as_ref().is_some_and(|entry| entry.font.is_none()) {
                self.entries[index] = None;
            }
        }
    }
}

static CACHE: Mutex<Cache> = Mutex::new(Cache::new());

fn with_cache<R>(f: impl FnOnce(&mut Cache) -> R) -> R {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(||
        f(&mut CACHE.lock().unwrap_or_else(|error| error.into_inner()))))
}

pub(crate) fn open(pid: u32, name: &str) -> Result<u32, i32> {
    with_cache(|cache| cache.open(pid, name, crate::sys::zeit_ns(), &mut Storage))
}

pub(crate) fn with_font<R>(pid: u32, id: u32, f: impl FnOnce(&Font) -> Result<R, i32>) -> Result<R, i32> {
    // Keep the cache locked through drawing: no bitmap can be evicted in flight.
    with_cache(|cache| cache.with_font(pid, id, crate::sys::zeit_ns(), &mut Storage, f))
}

pub(crate) fn name(pid: u32, id: u32) -> Option<String> {
    with_cache(|cache| {
        let index = cache.entry(pid, id).ok()?;
        cache.entries[index].as_ref().map(|entry| entry.name().into())
    })
}

pub(crate) fn close(pid: u32, id: u32) -> Result<(), i32> {
    with_cache(|cache| cache.close(pid, id))
}

pub(crate) fn process_end(pid: u32) {
    with_cache(|cache| cache.process_end(pid));
}

pub(crate) fn maintain() {
    with_cache(|cache| cache.maintain(crate::sys::zeit_ns(), &Storage));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory {
        loads: usize,
        error: Option<i32>,
        pressure: bool,
        large: bool,
        reported_size: Option<usize>,
    }

    impl Memory {
        fn new() -> Self {
            Self { loads: 0, error: None, pressure: false, large: false, reported_size: None }
        }

        fn data(&self) -> Vec<u8> {
            let (count, dimension) = if self.large { (96u32, 128u8) } else { (1, 1) };
            let glyph_bytes = (usize::from(dimension) * usize::from(dimension)).div_ceil(2);
            let mut data = b"HATIFNT2".to_vec();
            data.extend(16u16.to_le_bytes());
            data.extend(18u16.to_le_bytes());
            data.extend(count.to_le_bytes());
            for index in 0..count {
                let code = if count == 1 { u32::from('?') } else { 32 + index };
                data.extend(code.to_le_bytes());
                data.extend((index * glyph_bytes as u32).to_le_bytes());
                data.extend(6u16.to_le_bytes());
                data.extend([dimension, dimension]);
                data.extend([0; 8]);
            }
            data.resize(data.len() + count as usize * glyph_bytes, 0xff);
            data
        }
    }

    impl Source for Memory {
        fn size(&mut self, _: &str) -> Result<usize, i32> {
            Ok(self.reported_size.unwrap_or_else(|| self.data().len()))
        }
        fn load(&mut self, _: &str, _: usize) -> Result<Font, i32> {
            if let Some(error) = self.error { return Err(error); }
            self.loads += 1;
            Font::parse(self.data())
        }
        fn has_room(&self, _: usize) -> bool { !self.pressure }
    }

    #[test]
    fn shares_payloads_but_owns_and_retires_handles_per_process() {
        let mut cache = Cache::new();
        let mut source = Memory::new();
        let first = cache.open(1, "inter.hbf", 0, &mut source).unwrap();
        let second = cache.open(2, "inter.hbf", 1, &mut source).unwrap();
        assert_ne!(first, second);
        assert_eq!(source.loads, 1);
        assert_eq!(cache.bytes, source.data().len());
        assert_eq!(cache.with_font(2, first, 2, &mut source, |font| font.measure("x")), Err(INVALID));
        assert_eq!(cache.close(2, first), Err(INVALID));
        cache.process_end(1);
        assert_eq!(cache.entry(1, first), Err(INVALID));
        assert_eq!(cache.with_font(2, second, 3, &mut source, |font| font.measure("x")), Ok(6));
        cache.close(2, second).unwrap();
        cache.maintain(IDLE_NS + 3, &source);
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.iter().all(Option::is_none));
        let third = cache.open(1, "inter.hbf", IDLE_NS + 4, &mut source).unwrap();
        assert_ne!(first, third);
        assert_eq!(cache.entry(1, first), Err(INVALID));
    }

    #[test]
    fn evicts_at_ten_seconds_after_last_use_and_reloads_live_handles() {
        let mut cache = Cache::new();
        let mut source = Memory::new();
        let handle = cache.open(1, "inter.hbf", 0, &mut source).unwrap();
        cache.maintain(IDLE_NS - 1, &source);
        assert!(cache.bytes > 0);
        cache.with_font(1, handle, IDLE_NS - 1, &mut source, |font| font.measure("x")).unwrap();
        cache.maintain(2 * IDLE_NS - 2, &source);
        assert!(cache.bytes > 0);
        cache.maintain(2 * IDLE_NS - 1, &source);
        assert_eq!(cache.bytes, 0);
        assert_eq!(cache.with_font(1, handle, 2 * IDLE_NS, &mut source, |font| font.measure("x")), Ok(6));
        assert_eq!(source.loads, 2);
    }

    #[test]
    fn pressure_evicts_payloads_without_releasing_handles_and_reload_errors_recover() {
        let mut cache = Cache::new();
        let mut source = Memory::new();
        let handle = cache.open(1, "inter.hbf", 0, &mut source).unwrap();
        source.pressure = true;
        cache.maintain(1, &source);
        assert_eq!(cache.bytes, 0);
        assert_eq!(cache.with_font(1, handle, 2, &mut source, |font| font.measure("x")), Err(NO_MEMORY));
        source.pressure = false;
        for error in [-5, -9, INVALID, NO_MEMORY] {
            source.error = Some(error);
            assert_eq!(cache.with_font(1, handle, 3, &mut source, |font| font.measure("x")), Err(error));
            assert_eq!(cache.bytes, 0);
        }
        source.error = None;
        assert_eq!(cache.with_font(1, handle, 4, &mut source, |font| font.measure("x")), Ok(6));
    }

    #[test]
    fn byte_cap_evicts_least_recently_used_payload_even_with_an_open_handle() {
        let mut cache = Cache::new();
        let mut source = Memory { large: true, ..Memory::new() };
        let first = cache.open(1, "a.hbf", 0, &mut source).unwrap();
        let second = cache.open(1, "b.hbf", 1, &mut source).unwrap();
        cache.with_font(1, first, 2, &mut source, |font| font.measure("x")).unwrap();
        cache.open(1, "c.hbf", 3, &mut source).unwrap();
        assert!(cache.entries[cache.entry(1, first).unwrap()].as_ref().unwrap().font.is_some());
        assert!(cache.entries[cache.entry(1, second).unwrap()].as_ref().unwrap().font.is_none());
        assert!(cache.bytes <= MAX_BYTES);
        assert_eq!(cache.with_font(1, second, 4, &mut source, |font| font.measure("x")), Ok(6));
        assert_eq!(source.loads, 4);
    }

    #[test]
    fn bounds_handle_table_and_does_not_consume_a_handle_on_failed_open() {
        let mut cache = Cache::new();
        let mut source = Memory { error: Some(-5), ..Memory::new() };
        assert_eq!(cache.open(1, "missing.hbf", 0, &mut source), Err(-5));
        assert!(cache.entries.iter().all(Option::is_none));
        source.error = None;
        for _ in 0..MAX_HANDLES { cache.open(1, "inter.hbf", 0, &mut source).unwrap(); }
        assert_eq!(cache.open(2, "inter.hbf", 0, &mut source), Err(BUSY));
        cache.process_end(1);
        assert!(cache.open(2, "inter.hbf", 0, &mut source).is_ok());
        assert_eq!(source.loads, 1);
    }

    #[test]
    fn full_entry_table_reuses_only_an_unreferenced_entry() {
        let mut cache = Cache::new();
        let mut source = Memory::new();
        let mut first = 0;
        for index in 0..MAX_ENTRIES {
            let handle = cache.open(1, &format!("{index}.hbf"), index as u64, &mut source).unwrap();
            if index == 0 { first = handle; }
        }
        assert_eq!(cache.open(1, "extra.hbf", 32, &mut source), Err(BUSY));
        cache.close(1, first).unwrap();
        let replacement = cache.open(2, "extra.hbf", 33, &mut source).unwrap();
        assert_eq!(cache.entry(1, first), Err(INVALID));
        assert_eq!(cache.with_font(2, replacement, 34, &mut source, |font| font.measure("x")), Ok(6));
        cache.process_end(1);
        cache.process_end(2);
        cache.maintain(IDLE_NS + 34, &source);
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.iter().all(Option::is_none));
    }

    #[test]
    fn file_size_changes_reject_payloads_without_losing_live_handles() {
        let mut cache = Cache::new();
        let mut source = Memory::new();
        let size = source.data().len();
        source.reported_size = Some(size + 1);
        assert_eq!(cache.open(1, "inter.hbf", 0, &mut source), Err(INVALID));
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.iter().all(Option::is_none));
        source.reported_size = None;
        let handle = cache.open(1, "inter.hbf", 1, &mut source).unwrap();
        cache.maintain(IDLE_NS + 1, &source);
        source.reported_size = Some(size + 1);
        assert_eq!(cache.with_font(1, handle, IDLE_NS + 2, &mut source, |font| font.measure("x")), Err(INVALID));
        assert_eq!(cache.bytes, 0);
        source.reported_size = None;
        assert_eq!(cache.with_font(1, handle, IDLE_NS + 3, &mut source, |font| font.measure("x")), Ok(6));
    }
}
