//! Exclusive, bounded file access for HATi discovery cache data.

use std::sync::Mutex;

const ROOT: &str = "/sys/hati/ha.cache";
const FILE_LIMIT: u32 = 4 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 4 * 1024 * 1024;
const MAX_ENTRIES: usize = 64;
const INVALID: i32 = crate::native_ipc::INVALID;
const NO_PEER: i32 = crate::native_ipc::NO_PEER;
const BUSY: i32 = crate::native_ipc::BUSY;
const TOO_LARGE: i32 = -44;

struct State {
    owner: u32,
    handle: u32,
    next: u32,
    offsets: [Option<u32>; 24],
}

impl State {
    const fn new() -> Self {
        Self { owner: 0, handle: 0, next: 1, offsets: [None; 24] }
    }

    fn check(&self, owner: u32, handle: u32) -> Result<(), i32> {
        if owner == 0 || self.owner != owner || self.handle != handle { Err(NO_PEER) } else { Ok(()) }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    crate::prozess::geschuetzt(|| crate::prozess::kern_abschnitt(|| {
        f(&mut STATE.lock().unwrap_or_else(|error| error.into_inner()))
    }))
}

fn file_index(name: &str) -> Option<usize> {
    let bytes = name.as_bytes();
    if bytes.len() < 5 || bytes[0] != b'g' || bytes[2..4] != *b"-c"
        || !matches!(bytes[1], b'0' | b'1')
        || !(b'0'..=b'5').contains(&bytes[4])
    {
        return None;
    }
    let kind = match &bytes[5..] {
        b".json" => 0,
        b".idx" => 1,
        _ => return None,
    };
    Some(usize::from(bytes[1] - b'0') * 12 + usize::from(bytes[4] - b'0') * 2 + kind)
}

fn path(name: &str) -> String {
    format!("{ROOT}/{name}")
}

fn result(code: u32, count: u32, expected: usize) -> i32 {
    if code == crate::datei::OK && count as usize == expected { 0 }
    else { -(if code == crate::datei::OK { crate::datei::FS_FEHLER } else { code } as i32) }
}

fn check_capacity(additional: usize) -> Result<(), i32> {
    let entries = match crate::datei::ordner_namen_begrenzt(ROOT, MAX_ENTRIES) {
        Ok(entries) => entries,
        Err(crate::datei::NICHT_GEFUNDEN) => return if additional as u64 <= TOTAL_LIMIT { Ok(()) } else { Err(TOO_LARGE) },
        Err(code) => return Err(-(code as i32)),
    };
    let mut total = 0u64;
    for (name, directory) in entries {
        if directory { return Err(INVALID); }
        let mut info = [0; 40];
        let code = crate::datei::info(&path(&name), &mut info);
        if code != crate::datei::OK { return Err(-(code as i32)); }
        let size = u64::from_le_bytes(info[32..40].try_into().map_err(|_| INVALID)?);
        total = total.checked_add(size).ok_or(TOO_LARGE)?;
    }
    let additional = u64::try_from(additional).map_err(|_| TOO_LARGE)?;
    if total.checked_add(additional).is_none_or(|size| size > TOTAL_LIMIT) {
        Err(TOO_LARGE)
    } else {
        Ok(())
    }
}

/// Named storage and the cache capability share the same quota and lock.
pub(crate) fn replace_named(name: &str, data: &[u8]) -> i32 {
    with_state(|_| {
        if !crate::native_storage::valid_file_name(name) { return INVALID; }
        if let Err(code) = check_capacity(data.len()) { return code; }
        crate::datei::atomar_ersetzen(&path(name), data)
    })
}

pub(crate) fn claim(owner: u32) -> Result<u32, i32> {
    with_state(|state| {
        if owner == 0 { return Err(INVALID); }
        if state.owner != 0 { return Err(BUSY); }
        let handle = state.next;
        state.next = state.next.checked_add(1).filter(|next| *next <= i32::MAX as u32).ok_or(INVALID)?;
        state.owner = owner;
        state.handle = handle;
        state.offsets = [None; 24];
        Ok(handle)
    })
}

pub(crate) fn release(owner: u32, handle: u32) -> Result<(), i32> {
    with_state(|state| {
        state.check(owner, handle)?;
        state.owner = 0;
        state.handle = 0;
        state.offsets = [None; 24];
        Ok(())
    })
}

pub(crate) fn process_end(owner: u32) {
    with_state(|state| {
        if owner != 0 && state.owner == owner {
            state.owner = 0;
            state.handle = 0;
            state.offsets = [None; 24];
        }
    });
}

pub(crate) fn read(owner: u32, handle: u32, name: &str, offset: u32, output: &mut [u8]) -> i32 {
    with_state(|state| {
        if let Err(code) = state.check(owner, handle) { return code; }
        if name == "manifest.json" {
            return crate::datei::atomar_lesen(&path(name), u64::from(offset), output);
        }
        if file_index(name).is_none() { return INVALID; }
        let (code, count) = crate::datei::lesen(&path(name), u64::from(offset), output);
        if code == crate::datei::OK || code == crate::datei::EOF { count as i32 } else { -(code as i32) }
    })
}

pub(crate) fn reset(owner: u32, handle: u32, name: &str) -> i32 {
    with_state(|state| {
        if let Err(code) = state.check(owner, handle) { return code; }
        let Some(index) = file_index(name) else { return INVALID };
        state.offsets[index] = None;
        for dir in ["/sys/hati", ROOT] {
            let code = crate::datei::ordner_erstellen(dir);
            if code != crate::datei::OK { return -(code as i32); }
        }
        let (code, count) = crate::datei::erstellen(&path(name), &[]);
        let status = result(code, count, 0);
        if status == 0 { state.offsets[index] = Some(0); }
        status
    })
}

pub(crate) fn append(owner: u32, handle: u32, name: &str, offset: u32, data: &[u8]) -> i32 {
    with_state(|state| {
        if let Err(code) = state.check(owner, handle) { return code; }
        let Some(index) = file_index(name) else { return INVALID };
        if state.offsets[index] != Some(offset) { return INVALID; }
        let Ok(length) = u32::try_from(data.len()) else { return -44 };
        let Some(end) = offset.checked_add(length).filter(|end| *end <= FILE_LIMIT) else { return -44 };
        if let Err(code) = check_capacity(data.len()) { return code; }
        let (code, count) = crate::datei::schreiben(&path(name), u64::from(offset), data);
        let status = result(code, count, data.len());
        state.offsets[index] = if status == 0 { Some(end) } else { None };
        status
    })
}

pub(crate) fn manifest(owner: u32, handle: u32, data: &[u8]) -> i32 {
    with_state(|state| {
        if let Err(code) = state.check(owner, handle) { return code; }
        if let Err(code) = check_capacity(data.len()) { return code; }
        crate::datei::atomar_ersetzen(&path("manifest.json"), data)
    })
}
