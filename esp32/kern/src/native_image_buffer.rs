//! Bounded, process-owned storage for large native image buffers.

use core::sync::atomic::Ordering;
use std::sync::Mutex;

const MAX_BUFFERS: usize = 72;
const MAX_BYTES: usize = 8 * 1024 * 1024;

struct Buffer {
    owner: u32,
    address: usize,
    length: usize,
}

static BUFFERS: Mutex<Vec<Buffer>> = Mutex::new(Vec::new());

pub(crate) fn allocate(owner: u32, length: usize) -> *mut u8 {
    if owner == 0 || length == 0 || length > MAX_BYTES {
        return core::ptr::null_mut();
    }
    crate::prozess::kern_abschnitt(|| {
        let mut buffers = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
        let owned = buffers.iter().filter(|buffer| buffer.owner == owner);
        if owned.clone().count() >= MAX_BUFFERS
            || owned.map(|buffer| buffer.length).sum::<usize>() > MAX_BYTES - length
            || buffers.try_reserve(1).is_err()
        {
            return core::ptr::null_mut();
        }
        let platform = crate::alloc::PL.load(Ordering::Acquire);
        if platform.is_null() {
            return core::ptr::null_mut();
        }
        // SAFETY: the installed platform remains valid for the kernel lifetime.
        let pointer = unsafe { ((*platform).bereich_holen)(length) };
        if !pointer.is_null() {
            // SAFETY: the platform returned an exclusive region of `length` bytes.
            unsafe { pointer.write_bytes(0, length) };
            buffers.push(Buffer { owner, address: pointer as usize, length });
        }
        pointer
    })
}

pub(crate) fn release(owner: u32, pointer: *mut u8) -> bool {
    if owner == 0 || pointer.is_null() {
        return false;
    }
    crate::prozess::kern_abschnitt(|| {
        let mut buffers = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(index) = buffers.iter().position(|buffer| buffer.owner == owner && buffer.address == pointer as usize) else {
            return false;
        };
        let buffer = buffers.swap_remove(index);
        let platform = crate::alloc::PL.load(Ordering::Acquire);
        // SAFETY: this block was returned by the installed platform and is no longer registered.
        unsafe { ((*platform).bereich_frei)(buffer.address as *mut u8, buffer.length) };
        true
    })
}

pub(crate) fn owns(owner: u32, pointer: *const u8, length: usize) -> bool {
    let buffers = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
    buffers.iter().any(|buffer|
        buffer.owner == owner && buffer.address == pointer as usize && buffer.length == length)
}

pub(crate) fn bytes(owner: u32) -> usize {
    BUFFERS.lock().unwrap_or_else(|e| e.into_inner()).iter()
        .filter(|buffer| buffer.owner == owner).map(|buffer| buffer.length).sum()
}

pub(crate) fn process_end(owner: u32) {
    loop {
        let address = {
            let buffers = BUFFERS.lock().unwrap_or_else(|e| e.into_inner());
            buffers.iter().find(|buffer| buffer.owner == owner).map(|buffer| buffer.address)
        };
        match address {
            Some(address) if release(owner, address as *mut u8) => {}
            _ => break,
        }

    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_are_bounded_owned_and_reclaimed() {
        crate::init(&crate::PC, &[]);
        assert!(allocate(0, 4).is_null());
        assert!(allocate(1, 0).is_null());
        assert!(allocate(1, MAX_BYTES + 1).is_null());
        let first = allocate(1, 1024);
        assert!(!first.is_null());
        assert_eq!(first as usize % core::mem::align_of::<u32>(), 0);
        assert!(unsafe { core::slice::from_raw_parts(first, 1024) }.iter().all(|byte| *byte == 0));
        let second = allocate(1, 1024);
        assert!(!second.is_null());
        assert!(!release(2, first));
        assert!(release(1, first));
        assert!(!release(1, first));
        process_end(1);
        assert!(!release(1, second));
        let maximum = allocate(2, MAX_BYTES);
        assert!(!maximum.is_null());
        assert!(allocate(2, 1).is_null());
        assert!(release(2, maximum));
        let buffers: Vec<_> = (0..MAX_BUFFERS).map(|_| allocate(3, 4)).collect();
        assert!(buffers.iter().all(|pointer| !pointer.is_null()));
        assert!(allocate(3, 4).is_null());
        process_end(3);
        assert!(!release(3, buffers[0]));
    }
}
