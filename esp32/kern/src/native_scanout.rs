//! Optional exclusive physical display leases for the shared native LVGL service.

use std::sync::{Arc, OnceLock};

pub const CAPABILITY: u32 = 22;
pub const ENTER: u32 = 1;
pub const ACQUIRE: u32 = 2;
pub const PRESENT: u32 = 3;
pub const CANCEL: u32 = 4;
pub const LEAVE: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub physical_width: u32,
    pub physical_height: u32,
    pub stride: u32,
    pub bytes: u32,
    pub alignment: u32,
    pub buffers: u32,
    pub format: u32,
    pub orientation: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Lease {
    pub address: usize,
    pub id: u32,
    pub generation: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    pub cache_us: u32,
    pub submit_us: u32,
    pub confirmed_us: u32,
}

#[derive(Clone, Copy, Default)]
pub struct Reply {
    pub lease: Lease,
    pub metrics: Metrics,
}

#[derive(Default)]
pub struct Session {
    owner: Option<u32>,
    generation: u32,
    next_id: u32,
    lease: Option<Lease>,
}

impl Session {
    pub fn owner(&self) -> Option<u32> { self.owner }

    pub fn enter(&mut self, pid: u32) -> Result<(), i32> {
        if pid == 0 { return Err(crate::native::INVALID_APP); }
        if self.owner.is_some() { return Err(-35); }
        self.generation = self.generation.checked_add(1).ok_or(crate::native::INVALID_APP)?;
        self.owner = Some(pid);
        Ok(())
    }

    pub fn check_owner(&self, pid: u32) -> Result<(), i32> {
        if self.owner == Some(pid) { Ok(()) } else { Err(crate::native::INVALID_APP) }
    }

    pub fn acquire(&mut self, pid: u32, address: usize) -> Result<Lease, i32> {
        self.check_owner(pid)?;
        if address == 0 || !address.is_multiple_of(2) { return Err(crate::native::INVALID_APP); }
        if self.lease.is_some() { return Err(-35); }
        self.next_id = self.next_id.checked_add(1).ok_or(crate::native::INVALID_APP)?;
        let lease = Lease { address, id: self.next_id, generation: self.generation };
        self.lease = Some(lease);
        Ok(lease)
    }

    pub fn validate(&self, pid: u32, lease: Lease) -> Result<(), i32> {
        self.check_owner(pid)?;
        if !self.lease.is_some_and(|live| live.id == lease.id && live.generation == lease.generation) {
            return Err(crate::native::INVALID_APP);
        }
        Ok(())
    }

    pub fn complete(&mut self, pid: u32, lease: Lease) -> Result<(), i32> {
        self.validate(pid, lease)?;
        self.lease = None;
        Ok(())
    }

    pub fn leave(&mut self, pid: u32) -> Result<(), i32> {
        self.check_owner(pid)?;
        if self.lease.is_some() { return Err(-35); }
        self.owner = None;
        Ok(())
    }

    pub fn writer_stopped(&mut self, pid: u32) {
        if self.owner == Some(pid) { self.lease = None; }
    }
}

pub trait Provider: Send + Sync {
    fn query(&self) -> Result<Info, i32>;
    fn command(&self, pid: u32, operation: u32, lease: Lease) -> Result<Reply, i32>;
    fn owns(&self, pid: u32) -> bool;
    fn pointer(&self, pid: u32, output: &mut crate::native::Event) -> Result<(), i32>;
    /// Called by the process reaper only after every application task has stopped.
    fn process_end(&self, pid: u32);
    fn snapshot(&self) -> Result<Option<(Info, Box<dyn crate::sys::DirektFoto>)>, String>;
}

static PROVIDER: OnceLock<Arc<dyn Provider>> = OnceLock::new();

pub fn register(provider: Arc<dyn Provider>) -> Result<(), Arc<dyn Provider>> {
    PROVIDER.set(provider)
}

pub(crate) fn available() -> bool { PROVIDER.get().is_some() }

pub(crate) fn owns_current() -> bool {
    crate::prozess::geschuetzt(|| {
        crate::prozess::eigene_pid().is_some_and(|pid| PROVIDER.get().is_some_and(|p| p.owns(pid)))
    })
}

pub(crate) fn process_end(pid: u32) {
    if let Some(provider) = PROVIDER.get() { provider.process_end(pid); }
}

pub fn snapshot_frame() -> Result<Option<(Info, Box<dyn crate::sys::DirektFoto>)>, String> {
    crate::kern_abschnitt(|| match PROVIDER.get() {
        Some(provider) => provider.snapshot(),
        None => Ok(None),
    })
}

fn failure(operation: &str, code: i32) -> i32 {
    crate::sys::debug_text(&format!("Native scanout {operation} failed: {code}"));
    code
}

#[repr(C)]
pub(crate) struct Interface {
    version: u32,
    struct_size: u32,
    query: unsafe extern "C" fn(*mut Info) -> i32,
    enter: extern "C" fn() -> i32,
    acquire: unsafe extern "C" fn(*mut Lease) -> i32,
    present: unsafe extern "C" fn(u32, u32, *mut Metrics) -> i32,
    cancel: extern "C" fn(u32, u32) -> i32,
    leave: extern "C" fn() -> i32,
    pointer: unsafe extern "C" fn(*mut crate::native::Event) -> i32,
}

pub(crate) static INTERFACE: Interface = Interface {
    version: 1, struct_size: core::mem::size_of::<Interface>() as u32,
    query, enter, acquire, present, cancel, leave, pointer,
};

unsafe extern "C" fn query(output: *mut Info) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return failure("query", crate::native::INVALID_APP);
    }
    let result = crate::prozess::geschuetzt(|| {
        PROVIDER.get().ok_or(crate::native::UNSUPPORTED).and_then(|p| p.query())
    });
    match result {
        Ok(info) => { unsafe { output.write(info) }; 0 }
        Err(code) => failure("query", code),
    }
}

fn command(operation: u32, id: u32, generation: u32) -> Result<Reply, i32> {
    crate::prozess::geschuetzt(|| {
        let pid = crate::prozess::eigene_pid().ok_or(crate::native::INVALID_APP)?;
        if matches!(operation, ENTER | ACQUIRE) && crate::prozess::ende_angefordert() {
            return Err(-43);
        }
        let provider = PROVIDER.get().ok_or(crate::native::UNSUPPORTED)?;
        if operation == ENTER {
            let arguments = crate::prozess::argumente();
            let path = arguments.split('\0').next().unwrap_or("");
            if path.rsplit('/').next() != Some("lvgl-service.eapp") {
                return Err(crate::native::INVALID_APP);
            }
        }
        provider.command(pid, operation, Lease { address: 0, id, generation })
    })
}

extern "C" fn enter() -> i32 {
    command(ENTER, 0, 0).map_or_else(|e| failure("enter", e), |_| 0)
}

unsafe extern "C" fn acquire(output: *mut Lease) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return failure("acquire", crate::native::INVALID_APP);
    }
    match command(ACQUIRE, 0, 0) {
        Ok(reply) => { unsafe { output.write(reply.lease) }; 0 }
        Err(code) => failure("acquire", code),
    }
}

unsafe extern "C" fn present(id: u32, generation: u32, output: *mut Metrics) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return failure("present metrics", crate::native::INVALID_APP);
    }
    match command(PRESENT, id, generation) {
        Ok(reply) => { unsafe { output.write(reply.metrics) }; 0 }
        Err(code) => failure("present", code),
    }
}

extern "C" fn cancel(id: u32, generation: u32) -> i32 {
    command(CANCEL, id, generation).map_or_else(|e| failure("cancel", e), |_| 0)
}

extern "C" fn leave() -> i32 {
    command(LEAVE, 0, 0).map_or_else(|e| failure("leave", e), |_| 0)
}

unsafe extern "C" fn pointer(output: *mut crate::native::Event) -> i32 {
    if output.is_null() || !output.is_aligned() {
        return failure("pointer", crate::native::INVALID_APP);
    }

    let mut event = crate::native::Event::default();
    let result = crate::prozess::geschuetzt(|| {
        crate::prozess::eigene_pid().ok_or(crate::native::INVALID_APP)
            .and_then(|pid| PROVIDER.get().ok_or(crate::native::UNSUPPORTED)?.pointer(pid, &mut event))
    });
    match result {
        Ok(()) => { unsafe { output.write(event) }; 0 }
        Err(code) => failure("pointer", code),
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn exhausted_leases_do_not_publish_storage() {
            let mut session = Session::default();
            session.enter(2).unwrap();
            session.next_id = u32::MAX;
            assert!(session.acquire(2, 0x1000).is_err());
            session.leave(2).unwrap();
            session.generation = u32::MAX;
            assert!(session.enter(2).is_err());
            assert_eq!(session.owner(), None);
        }
    }
}
