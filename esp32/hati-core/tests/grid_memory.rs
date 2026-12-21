#![cfg(not(target_os = "none"))]

use hati_core::grid::Grid;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static DENY_OUTPUT_BUFFER: Cell<bool> = const { Cell::new(false) };
}

struct Constrained;

unsafe impl GlobalAlloc for Constrained {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let denied = layout.align() == 1 && layout.size() >= 4096
            && DENY_OUTPUT_BUFFER.try_with(Cell::get).unwrap_or(false);
        if denied { core::ptr::null_mut() } else { unsafe { System.alloc(layout) } }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: Constrained = Constrained;

#[test]
fn loading_a_grid_does_not_require_a_second_serialized_document() {
    let tiles: Vec<_> = (0..35).map(|index| serde_json::json!({
        "type": 10, "col": index % 7, "row": index / 7,
        "title": "Room", "custom": (0..128).collect::<Vec<_>>(),
    })).collect();
    let input = serde_json::to_vec(&tiles).unwrap();
    assert!(input.len() > 4096);
    DENY_OUTPUT_BUFFER.with(|deny| deny.set(true));
    let result = Grid::from_json(&input);
    DENY_OUTPUT_BUFFER.with(|deny| deny.set(false));
    let grid = result.expect("reading must not allocate a second document-sized byte buffer");
    assert_eq!(grid.tiles().len(), 35);
    assert_eq!(grid.to_json().unwrap(), input);
}
