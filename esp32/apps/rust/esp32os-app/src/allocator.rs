use crate::{App, Error, Result, raw};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::{self, null_mut};
#[cfg(any(feature = "allocation-stats", feature = "allocation-limit"))]
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Requested ABI heap bytes, including this allocator's alignment overhead.
#[cfg(feature = "allocation-stats")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocationStats {
    pub current_bytes: usize,
    pub peak_bytes: usize,
}

/// Opt-in global allocator backed by the current app's ABI-1 heap.
pub struct AppAllocator {
    api: AtomicPtr<raw::Api>,
    #[cfg(any(feature = "allocation-stats", feature = "allocation-limit"))]
    current: AtomicUsize,
    #[cfg(feature = "allocation-stats")]
    peak: AtomicUsize,
    #[cfg(feature = "allocation-limit")]
    limit: usize,
}

impl AppAllocator {
    pub const fn new() -> Self {
        Self {
            api: AtomicPtr::new(null_mut()),
            #[cfg(any(feature = "allocation-stats", feature = "allocation-limit"))]
            current: AtomicUsize::new(0),
            #[cfg(feature = "allocation-stats")]
            peak: AtomicUsize::new(0),
            #[cfg(feature = "allocation-limit")]
            limit: usize::MAX,
        }
    }

    /// Limit live ABI allocation requests, including alignment overhead.
    #[cfg(feature = "allocation-limit")]
    pub const fn with_limit(limit: usize) -> Self {
        Self { limit, ..Self::new() }
    }

    /// Bind the allocator to the host before using `alloc` collections.
    ///
    /// # Safety
    /// The app's interface must remain valid until all allocations have been
    /// freed and no further allocator calls can occur. All calls must run in
    /// the owning app process, whose host callbacks use its process heap.
    pub unsafe fn initialize(&self, app: &App<'_>) -> Result<()> {
        let api = ptr::from_ref(app.api).cast_mut();
        match self.api.compare_exchange(null_mut(), api, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Ok(()),
            Err(existing) if existing == api => Ok(()),
            Err(_) => Err(Error::INVALID),
        }
    }

    /// Excludes host metadata, other heap users, stack, and executable memory.
    /// With allocation limits enabled, peak includes in-flight requests. The
    /// two values are not an atomic snapshot during concurrent allocations.
    #[cfg(feature = "allocation-stats")]
    pub fn stats(&self) -> AllocationStats {
        AllocationStats {
            current_bytes: self.current.load(Ordering::Relaxed),
            peak_bytes: self.peak.load(Ordering::Relaxed),
        }
    }
}

impl Default for AppAllocator {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl GlobalAlloc for AppAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let api = self.api.load(Ordering::Acquire);
        if api.is_null() {
            return null_mut();
        }
        let header = core::mem::size_of::<*mut u8>();
        let Some(size) = layout.size().max(1).checked_add(header).and_then(|n| n.checked_add(layout.align() - 1))
        else {
            return null_mut();
        };
        if size > isize::MAX as usize {
            return null_mut();
        }
        let Ok(size) = u32::try_from(size) else {
            return null_mut();
        };
        #[cfg(feature = "allocation-limit")]
        {
            let mut current = self.current.load(Ordering::Acquire);
            loop {
                let Some(next) = current.checked_add(size as usize).filter(|total| *total <= self.limit) else {
                    return null_mut();
                };
                match self.current.compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire) {
                    Ok(_) => {
                        #[cfg(feature = "allocation-stats")]
                        self.peak.fetch_max(next, Ordering::Relaxed);
                        break;
                    }
                    Err(observed) => current = observed,
                }
            }
        }
        // SAFETY: initialization guarantees the interface is live.
        let base = unsafe { ((*api).alloc)(size) }.cast::<u8>();
        if base.is_null() {
            #[cfg(feature = "allocation-limit")]
            self.current.fetch_sub(size as usize, Ordering::AcqRel);
            return null_mut();
        }
        // The extra bytes cover the saved base pointer and alignment padding.
        let start = unsafe { base.add(header) };
        let padding = start.align_offset(layout.align());
        if padding == usize::MAX {
            let status = unsafe { ((*api).free)(base.cast()) };
            #[cfg(feature = "allocation-limit")]
            if status == 0 { self.current.fetch_sub(size as usize, Ordering::AcqRel); }
            #[cfg(not(feature = "allocation-limit"))]
            let _ = status;
            return null_mut();
        }
        let aligned = unsafe { start.add(padding) };
        unsafe { aligned.sub(header).cast::<*mut u8>().write_unaligned(base) };
        #[cfg(all(feature = "allocation-stats", not(feature = "allocation-limit")))]
        {
            let current = self.current.fetch_add(size as usize, Ordering::Relaxed) + size as usize;
            self.peak.fetch_max(current, Ordering::Relaxed);
        }
        aligned
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        let api = self.api.load(Ordering::Acquire);
        let header = core::mem::size_of::<*mut u8>();
        // SAFETY: GlobalAlloc requires a live allocation from this allocator.
        let base = unsafe { pointer.sub(header).cast::<*mut u8>().read_unaligned() };
        let status = unsafe { ((*api).free)(base.cast()) };
        #[cfg(any(feature = "allocation-stats", feature = "allocation-limit"))]
        if status == 0 {
            let size = layout.size().max(1) + header + (layout.align() - 1);
            self.current.fetch_sub(size, Ordering::Relaxed);
        }

        #[cfg(not(any(feature = "allocation-stats", feature = "allocation-limit")))]
        let _ = (layout, status);
    }
}

#[cfg(all(test, feature = "allocation-stats"))]
#[path = "allocator_tests.rs"]
mod tests;
