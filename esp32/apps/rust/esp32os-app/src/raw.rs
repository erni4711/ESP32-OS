//! ABI-1 layout, matching `include/esp32os_app.h`.

use core::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub kind: u32,
    pub value: u32,
    pub x: i32,
    pub y: i32,
    pub buttons: u32,
}

#[repr(C)]
pub struct Api {
    pub abi_version: u32,
    pub struct_size: u32,
    pub window: unsafe extern "C" fn(i32, i32, u32, u32, *const u8, u32) -> i32,
    pub redraw: unsafe extern "C" fn(u32) -> i32,
    pub rectangle: unsafe extern "C" fn(i32, i32, u32, u32, u32) -> i32,
    pub text: unsafe extern "C" fn(i32, i32, u32, *const u8, u32) -> i32,
    pub button: unsafe extern "C" fn(i32, i32, u32, u32, u32, u32) -> i32,
    pub event: unsafe extern "C" fn(u32, *mut Event) -> i32,
    pub file_read: unsafe extern "C" fn(*const u8, u32, u32, *mut u8, u32) -> i32,
    pub file_write: unsafe extern "C" fn(*const u8, u32, *const u8, u32) -> i32,
    pub alloc: unsafe extern "C" fn(u32) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void) -> i32,
    pub log: unsafe extern "C" fn(*const u8, u32) -> i32,
}

#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(core::mem::size_of::<Api>() == 52);
    assert!(core::mem::size_of::<Event>() == 20);
};
