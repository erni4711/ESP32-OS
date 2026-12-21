//! PID-owned allocations from the shared system heap, without a private arena.

use core::alloc::Layout;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const RESERVE: usize = 512 * 1024;
const BUCKETS: usize = 32;
static HEADS: [Mutex<usize>; BUCKETS] = [const { Mutex::new(0) }; BUCKETS];
static ALLOCATION: Mutex<()> = Mutex::new(());

pub(crate) struct Owned {
    heap: Arc<Shared>,
}

pub(crate) struct Shared {
    used: AtomicUsize,
    peak: AtomicUsize,
}

#[derive(Clone, Copy)]
struct Block {
    next: usize,
    owner: usize,
    payload: usize,
    layout: Layout,
}

fn bucket(pointer: usize) -> usize { ((pointer >> 4) ^ (pointer >> 11)) % BUCKETS }

fn alloc_raw(platform: &crate::Plattform, layout: Layout) -> *mut u8 {
    let _guard = ALLOCATION.lock().unwrap_or_else(|e| e.into_inner());
    if layout.size().checked_add(RESERVE).is_none_or(|needed| (platform.system_frei_gesamt)() < needed)
        || (platform.system_frei)() < layout.size()
    { return ptr::null_mut(); }
    let base = (platform.native_heap_alloc)(layout);
    // Include the platform allocator's own overhead, not just our block header.
    if !base.is_null() && (platform.system_frei_gesamt)() < RESERVE {
        unsafe { (platform.native_heap_free)(base, layout); }
        return ptr::null_mut();
    }
    base
}

impl Owned {
    pub(crate) fn new() -> Self {
        Self { heap: Arc::new(Shared { used: AtomicUsize::new(0), peak: AtomicUsize::new(0) }) }
    }
}

impl core::ops::Deref for Owned {
    type Target = Arc<Shared>;
    fn deref(&self) -> &Arc<Shared> { &self.heap }
}

impl Shared {
    pub(crate) fn used(&self) -> usize { self.used.load(Ordering::Relaxed) }
    pub(crate) fn peak(&self) -> usize { self.peak.load(Ordering::Relaxed) }

    pub(crate) fn alloc(self: &Arc<Self>, payload: Layout) -> *mut u8 {
        crate::prozess::kern_abschnitt(|| {
            let Ok((layout, offset)) = Layout::new::<Block>().extend(payload) else { return ptr::null_mut() };
            let layout = layout.pad_to_align();
            let platform = crate::alloc::PL.load(Ordering::Acquire);
            if platform.is_null() { return ptr::null_mut(); }
            // SAFETY: the installed platform lives for the lifetime of the kernel.
            let platform = unsafe { &*platform };
            let base = alloc_raw(platform, layout);
            if base.is_null() { return base; }
            // Each block keeps accounting alive if its free races process cleanup.
            let owner = Arc::into_raw(Arc::clone(self)) as usize;
            // No allocations or callbacks while a bucket lock is held.
            let pointer = unsafe { base.add(offset) };
            let mut head = HEADS[bucket(pointer as usize)].lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: aligned, exclusive storage for the header and payload.
            unsafe {
                base.cast::<Block>().write(Block {
                    next: *head, owner, payload: pointer as usize, layout,
                });
            }
            let used = self.used.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            self.peak.fetch_max(used, Ordering::Relaxed);
            *head = base as usize;
            drop(head);
            crate::alloc::system_zaehlen(base, layout.size());
            pointer
        })
    }

    pub(crate) fn free(&self, pointer: *mut u8) -> bool {
        free(pointer, Some(self as *const Self as usize))
    }
}

fn take(head: &mut usize, pointer: Option<usize>, owner: Option<usize>) -> Option<(usize, Block)> {
    let mut link = head as *mut usize;
    // SAFETY: callers hold the bucket lock; every linked header is live.
    unsafe {
        while *link != 0 {
            let address = *link;
            let block = &mut *(address as *mut Block);
            if pointer.is_none_or(|p| p == block.payload) && owner.is_none_or(|o| o == block.owner) {
                let saved = *block;
                *link = saved.next;
                // Update before unlocking: process cleanup may then drop the owner.
                let owner = &*(saved.owner as *const Shared);
                owner.used.fetch_sub(saved.layout.size(), Ordering::Relaxed);
                return Some((address, saved));
            }
            link = &mut block.next;
        }
    }
    None
}

fn release(address: usize, block: Block) {
    let platform = crate::alloc::PL.load(Ordering::Acquire);
    // SAFETY: the platform outlives all owned allocations; block was unlinked once.
    crate::alloc::system_frei_zaehlen(address as *mut u8, block.layout.size());
    unsafe { ((*platform).native_heap_free)(address as *mut u8, block.layout); }
    // SAFETY: balances the strong reference taken before linking this block.
    unsafe { drop(Arc::from_raw(block.owner as *const Shared)); }
}

pub(crate) fn free(pointer: *mut u8, owner: Option<usize>) -> bool {
    crate::prozess::kern_abschnitt(|| {
        let block = {
            let mut head = HEADS[bucket(pointer as usize)].lock().unwrap_or_else(|e| e.into_inner());
            take(&mut head, Some(pointer as usize), owner)
        };
        if let Some((address, block)) = block {
            release(address, block);
            true
        } else { false }
    })
}

impl Drop for Owned {
    fn drop(&mut self) {
        for bucket in &HEADS {
            loop {
                let block = {
                    let mut head = bucket.lock().unwrap_or_else(|e| e.into_inner());
                    take(&mut head, None, Some(Arc::as_ptr(&self.heap) as usize))
                };
                let Some((address, block)) = block else { break };
                release(address, block);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, System};

    #[test]
    fn reserve_rejects_platform_overhead_and_returns_the_block() {
        static FREE: AtomicUsize = AtomicUsize::new(0);
        static FREED: AtomicUsize = AtomicUsize::new(0);
        let platform = crate::Plattform {
            system_frei: || FREE.load(Ordering::SeqCst),
            system_frei_gesamt: || FREE.load(Ordering::SeqCst),
            native_heap_alloc: |layout| {
                FREE.fetch_sub(layout.size() + 64, Ordering::SeqCst);
                unsafe { System.alloc(layout) }
            },
            native_heap_free: |pointer, layout| {
                FREE.fetch_add(layout.size() + 64, Ordering::SeqCst);
                FREED.fetch_add(1, Ordering::SeqCst);
                unsafe { System.dealloc(pointer, layout) };
            },
            ..crate::PC
        };
        let layout = Layout::from_size_align(4096, 16).unwrap();
        FREE.store(RESERVE + layout.size(), Ordering::SeqCst);
        assert!(alloc_raw(&platform, layout).is_null());
        assert_eq!(FREED.load(Ordering::SeqCst), 1);
        assert_eq!(FREE.load(Ordering::SeqCst), RESERVE + layout.size());
    }
}
