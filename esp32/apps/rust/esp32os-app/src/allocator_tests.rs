extern crate std;

use super::*;
use core::ffi::c_void;
use std::alloc::{alloc, dealloc};

unsafe extern "C" fn host_alloc(size: u32) -> *mut c_void {
    let header = core::mem::size_of::<usize>();
    let layout = Layout::from_size_align(size as usize + header, core::mem::align_of::<usize>()).unwrap();
    let base = unsafe { alloc(layout) };
    if base.is_null() {
        return null_mut();
    }
    unsafe {
        base.cast::<usize>().write(layout.size());
        base.add(header).cast()
    }
}

unsafe extern "C" fn host_free(pointer: *mut c_void) -> i32 {
    let header = core::mem::size_of::<usize>();
    let base = unsafe { pointer.cast::<u8>().sub(header) };
    let size = unsafe { base.cast::<usize>().read() };
    let layout = Layout::from_size_align(size, core::mem::align_of::<usize>()).unwrap();
    unsafe { dealloc(base, layout) };
    0
}

unsafe extern "C" fn window(_: i32, _: i32, _: u32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn redraw(_: u32) -> i32 {
    0
}
unsafe extern "C" fn rectangle(_: i32, _: i32, _: u32, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn text(_: i32, _: i32, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn button(_: i32, _: i32, _: u32, _: u32, _: u32, _: u32) -> i32 {
    0
}
unsafe extern "C" fn event(_: u32, _: *mut raw::Event) -> i32 {
    0
}
unsafe extern "C" fn read(_: *const u8, _: u32, _: u32, _: *mut u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn write(_: *const u8, _: u32, _: *const u8, _: u32) -> i32 {
    0
}
unsafe extern "C" fn log(_: *const u8, _: u32) -> i32 {
    0
}

fn api() -> raw::Api {
    raw::Api {
        abi_version: crate::ABI_VERSION,
        struct_size: core::mem::size_of::<raw::Api>() as u32,
        window,
        redraw,
        rectangle,
        text,
        button,
        event,
        file_read: read,
        file_write: write,
        alloc: host_alloc,
        free: host_free,
        log,
    }
}

#[test]
fn stats_count_live_and_peak_requests_including_alignment_overhead() {
    let api = api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
    let allocator = AppAllocator::new();
    let first = Layout::from_size_align(13, 16).unwrap();
    let second = Layout::from_size_align(5, 8).unwrap();
    assert!(unsafe { allocator.alloc(first) }.is_null());
    assert_eq!(allocator.stats(), AllocationStats { current_bytes: 0, peak_bytes: 0 });
    unsafe { allocator.initialize(&app).unwrap() };
    let first_size = 13 + core::mem::size_of::<*mut u8>() + 15;
    let second_size = 5 + core::mem::size_of::<*mut u8>() + 7;
    let a = unsafe { allocator.alloc(first) };
    let b = unsafe { allocator.alloc(second) };
    assert!(!a.is_null() && (a as usize) % 16 == 0);
    assert!(!b.is_null() && (b as usize) % 8 == 0);
    assert_eq!(
        allocator.stats(),
        AllocationStats { current_bytes: first_size + second_size, peak_bytes: first_size + second_size }
    );
    unsafe { allocator.dealloc(a, first) };
    assert_eq!(allocator.stats(), AllocationStats { current_bytes: second_size, peak_bytes: first_size + second_size });
    unsafe { allocator.dealloc(b, second) };
    assert_eq!(allocator.stats(), AllocationStats { current_bytes: 0, peak_bytes: first_size + second_size });

    let old = Layout::from_size_align(8, 8).unwrap();
    let new = Layout::from_size_align(64, 8).unwrap();
    let old_size = 8 + core::mem::size_of::<*mut u8>() + 7;
    let new_size = 64 + core::mem::size_of::<*mut u8>() + 7;
    let pointer = unsafe { allocator.alloc(old) };
    assert!(!pointer.is_null());
    let pointer = unsafe { allocator.realloc(pointer, old, new.size()) };
    assert!(!pointer.is_null());
    assert_eq!(allocator.stats(), AllocationStats { current_bytes: new_size, peak_bytes: old_size + new_size });
    unsafe { allocator.dealloc(pointer, new) };
    assert_eq!(allocator.stats().current_bytes, 0);
}

#[test]
#[cfg(feature = "allocation-limit")]
fn allocation_limit_counts_alignment_and_recovers_after_free() {
    let api = api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
    let layout = Layout::from_size_align(32, 16).unwrap();
    let size = 32 + core::mem::size_of::<*mut u8>() + 15;
    let allocator = AppAllocator::with_limit(size * 2);
    unsafe { allocator.initialize(&app).unwrap() };
    let first = unsafe { allocator.alloc(layout) };
    let second = unsafe { allocator.alloc(layout) };
    assert!(!first.is_null() && !second.is_null());
    assert!(unsafe { allocator.alloc(layout) }.is_null());
    assert_eq!(allocator.stats().current_bytes, size * 2);
    unsafe { allocator.dealloc(first, layout) };
    let replacement = unsafe { allocator.alloc(layout) };
    assert!(!replacement.is_null());
    assert_eq!(allocator.stats().peak_bytes, size * 2);
    unsafe { allocator.dealloc(second, layout); allocator.dealloc(replacement, layout); }
    assert_eq!(allocator.stats().current_bytes, 0);
}

#[test]
#[cfg(feature = "allocation-limit")]
fn allocation_limit_rolls_back_host_failure_and_preserves_failed_reallocation() {
    unsafe extern "C" fn fail_alloc(_: u32) -> *mut c_void { null_mut() }
    let mut failing_api = api();
    failing_api.alloc = fail_alloc;
    let failing_app = unsafe { App::from_raw(core::ptr::from_ref(&failing_api).cast()) }.unwrap();
    let failing_allocator = AppAllocator::with_limit(1024);
    unsafe { failing_allocator.initialize(&failing_app).unwrap() };
    let layout = Layout::from_size_align(32, 16).unwrap();
    assert!(unsafe { failing_allocator.alloc(layout) }.is_null());
    assert_eq!(failing_allocator.stats().current_bytes, 0);

    let api = api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
    let size = 32 + core::mem::size_of::<*mut u8>() + 15;
    let allocator = AppAllocator::with_limit(size);
    unsafe { allocator.initialize(&app).unwrap() };
    let pointer = unsafe { allocator.alloc(layout) };
    assert!(!pointer.is_null());
    unsafe { pointer.write(42) };
    assert!(unsafe { allocator.realloc(pointer, layout, 64) }.is_null());
    assert_eq!(unsafe { pointer.read() }, 42);
    assert_eq!(allocator.stats().current_bytes, size);
    unsafe { allocator.dealloc(pointer, layout) };
    assert_eq!(allocator.stats().current_bytes, 0);
}

#[test]
#[cfg(feature = "allocation-limit")]
fn allocation_limit_reserves_atomically_across_threads() {
    let api = api();
    let app = unsafe { App::from_raw(core::ptr::from_ref(&api).cast()) }.unwrap();
    let layout = Layout::from_size_align(32, 16).unwrap();
    let size = 32 + core::mem::size_of::<*mut u8>() + 15;
    let allocator = AppAllocator::with_limit(size);
    unsafe { allocator.initialize(&app).unwrap() };
    let barrier = std::sync::Barrier::new(8);
    let successes = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let pointer = unsafe { allocator.alloc(layout) };
                if !pointer.is_null() {
                    successes.fetch_add(1, Ordering::Relaxed);
                }
                barrier.wait();
                if !pointer.is_null() {
                    unsafe { allocator.dealloc(pointer, layout) };
                }
            });
        }
    });
    assert_eq!(successes.load(Ordering::Relaxed), 1);
    assert_eq!(allocator.stats(), AllocationStats { current_bytes: 0, peak_bytes: size });
}
